// SPDX-License-Identifier: AGPL-3.0-or-later
//! Raccoon graphics: turns engine display lists into instanced quads and
//! draws them with Vulkan, OpenGL/GLES or a CPU software rasterizer.
//!
//! Every backend consumes the same `Frame` (instances + scissor batches) and
//! the same RGBA `Atlas`, and implements the same per-pixel math (see
//! `shaders/common.frag.glsl` and `soft.rs`).

use std::collections::HashMap;
use std::sync::Arc;

use raccoon_engine::font::FontContext;
use raccoon_engine::paint::{self, scale_radii, DisplayItem, GradShape};
use raccoon_engine::{Color, Rect};

pub mod canvas;
pub mod soft;
#[cfg(feature = "gl")]
mod glctx;
#[cfg(feature = "gl")]
pub mod webgl;
#[cfg(feature = "webgpu")]
pub mod webgpu;
#[cfg(feature = "gl")]
pub mod gl;
#[cfg(feature = "vulkan")]
pub mod vk;

pub const ATLAS_SIZE: u32 = 2048;
/// Image keys of video frames start with this.
pub const MEDIA_SCHEME: &str = "raccoon-media:";
/// Largest image edge stored in the atlas; bigger images are downscaled.
pub const MAX_IMAGE_EDGE: u32 = 1024;

/// Process-wide render quality, set from the settings page.
pub mod quality {
    use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

    /// Concrete knobs behind a quality preset.
    #[derive(Debug, Clone, Copy, PartialEq)]
    pub struct Quality {
        /// Decoded images are downscaled so their longer edge is at most this.
        pub max_image_edge: u32,
        /// Largest image edge copied into the atlas.
        pub atlas_image_edge: u32,
        /// Glyph/image atlas edge (RGBA, so 1024 = 4 MiB, 2048 = 16 MiB).
        pub atlas_size: u32,
        /// Draw box-shadows and blurred shapes.
        pub shadows: bool,
        /// Draw gradients (otherwise a solid average color).
        pub gradients: bool,
        /// Raster density of SVG images.
        pub svg_density: f32,
        /// Load images at all.
        pub images: bool,
        /// Web font files (@font-face) a page may load; 0 = system fonts only.
        pub web_fonts: u32,
    }

    static MAX_EDGE: AtomicU32 = AtomicU32::new(2048);
    static ATLAS_EDGE: AtomicU32 = AtomicU32::new(super::MAX_IMAGE_EDGE);
    static SHADOWS: AtomicBool = AtomicBool::new(true);
    static GRADIENTS: AtomicBool = AtomicBool::new(true);
    static SVG_X100: AtomicU32 = AtomicU32::new(200);
    static IMAGES: AtomicBool = AtomicBool::new(true);
    static ATLAS: AtomicU32 = AtomicU32::new(super::ATLAS_SIZE);
    static WEB_FONTS: AtomicU32 = AtomicU32::new(12);

    pub fn set(q: &Quality) {
        MAX_EDGE.store(q.max_image_edge.max(16), Ordering::Relaxed);
        ATLAS_EDGE.store(q.atlas_image_edge.max(16), Ordering::Relaxed);
        SHADOWS.store(q.shadows, Ordering::Relaxed);
        GRADIENTS.store(q.gradients, Ordering::Relaxed);
        SVG_X100.store((q.svg_density * 100.0) as u32, Ordering::Relaxed);
        IMAGES.store(q.images, Ordering::Relaxed);
        ATLAS.store(q.atlas_size.max(256), Ordering::Relaxed);
        WEB_FONTS.store(q.web_fonts, Ordering::Relaxed);
    }

    pub fn web_fonts() -> u32 {
        WEB_FONTS.load(Ordering::Relaxed)
    }

    pub fn max_image_edge() -> u32 {
        MAX_EDGE.load(Ordering::Relaxed)
    }
    pub fn atlas_image_edge() -> u32 {
        ATLAS_EDGE.load(Ordering::Relaxed)
    }
    pub fn shadows() -> bool {
        SHADOWS.load(Ordering::Relaxed)
    }
    pub fn gradients() -> bool {
        GRADIENTS.load(Ordering::Relaxed)
    }
    pub fn svg_density() -> f32 {
        SVG_X100.load(Ordering::Relaxed) as f32 / 100.0
    }
    pub fn images() -> bool {
        IMAGES.load(Ordering::Relaxed)
    }
    pub fn atlas_size() -> u32 {
        ATLAS.load(Ordering::Relaxed)
    }
}

pub const MODE_SOLID: f32 = 0.0;
pub const MODE_RING: f32 = 1.0;
pub const MODE_GLYPH: f32 = 2.0;
pub const MODE_IMAGE: f32 = 3.0;
pub const MODE_GRADIENT: f32 = 4.0;
pub const MODE_RADIAL: f32 = 5.0;
pub const MODE_CONIC: f32 = 6.0;
/// Number of vec4 vertex attributes in [`Instance`].
pub const ATTRS: u32 = 13;

/// One quad. Layout matches the vertex attributes of every backend.
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, bytemuck::Pod, bytemuck::Zeroable)]
pub struct Instance {
    pub rect: [f32; 4],
    pub uv: [f32; 4],
    pub color: [f32; 4],
    pub color2: [f32; 4],
    pub radii: [f32; 4],
    /// mode, width/blur, t0, t1
    pub params: [f32; 4],
    /// Gradients: direction or radii, blur, end position of the second
    /// colour. Glyphs: italic skew in z. Shadows: hole centre, blur, kind.
    pub extra: [f32; 4],
    /// Transform minus the identity (a - 1, b, c, d - 1), device pixels.
    pub xf: [f32; 4],
    /// Translation x, y; clip ring width; 1 if the clip and the mask are in
    /// the space before the transform.
    pub xf2: [f32; 4],
    /// Rounded clip box (no clip if its width is 0) and its radii.
    pub clip: [f32; 4],
    pub clip_radii: [f32; 4],
    /// Alpha mask box (none if its width is 0) and its atlas coordinates.
    pub mask: [f32; 4],
    pub mask_uv: [f32; 4],
}

/// A run of instances sharing one scissor rectangle (device pixels).
#[derive(Debug, Clone, Copy)]
pub struct Batch {
    pub scissor: [i32; 4],
    pub start: u32,
    pub count: u32,
    /// The picture with a texture of its own in this run (`Media::id`), or 0.
    pub media: u64,
}

#[derive(Default)]
pub struct Frame {
    pub width: u32,
    pub height: u32,
    pub clear: [f32; 4],
    pub instances: Vec<Instance>,
    pub batches: Vec<Batch>,
}

/// Decoded straight-alpha RGBA image.
#[derive(Debug)]
pub struct RgbaImage {
    /// Raster size in pixels.
    pub width: u32,
    pub height: u32,
    /// Natural size in CSS pixels (differs from the raster for SVG, which
    /// is rasterized at a higher density to stay sharp on HiDPI screens).
    pub natural: (f32, f32),
    pub pixels: Vec<u8>,
}


/// Decode an image, using the content type and URL to recognise SVG.
pub fn decode_image_typed(bytes: &[u8], content_type: &str, url: &str) -> Option<RgbaImage> {
    let head = &bytes[..bytes.len().min(512)];
    let looks_svg = content_type.contains("svg")
        || url.split(['?', '#']).next().map_or(false, |p| p.ends_with(".svg"))
        || (head.windows(4).any(|w| w == b"<svg") && !head.starts_with(b"\x89PNG"));
    if looks_svg {
        decode_svg(bytes)
    } else {
        decode_image(bytes)
    }
}

fn svg_options() -> &'static resvg::usvg::Options<'static> {
    static OPTS: std::sync::OnceLock<resvg::usvg::Options<'static>> = std::sync::OnceLock::new();
    OPTS.get_or_init(|| {
        let mut o = resvg::usvg::Options::default();
        // Text in SVG uses the system fonts (loaded once, lazily).
        o.fontdb_mut().load_system_fonts();
        o.fontdb_mut().set_sans_serif_family("DejaVu Sans");
        o
    })
}

/// Rasterize an SVG document.
pub fn decode_svg(bytes: &[u8]) -> Option<RgbaImage> {
    render_svg(bytes, svg_options(), quality::max_image_edge() as f32)
}

/// Three box blurs, which come close to a Gaussian, over `ch` channels.
fn blur_channels(px: &mut [u8], w: usize, h: usize, ch: usize, sigma: f32) {
    let r = ((sigma * 3.0 * std::f32::consts::TAU.sqrt() / 4.0 + 0.5).floor() as usize / 2).max(1);
    let mut line = vec![0u32; w.max(h)];
    let mut pass = |px: &mut [u8], start: usize, step: usize, n: usize| {
        for (i, l) in line[..n].iter_mut().enumerate() {
            *l = px[start + i * step] as u32;
        }
        let mut sum: u32 = line[..r.min(n)].iter().sum();
        let d = 2 * r as u32 + 1;
        for i in 0..n {
            if i + r < n {
                sum += line[i + r];
            }
            px[start + i * step] = ((sum + d / 2) / d) as u8;
            if i >= r {
                sum -= line[i - r];
            }
        }
    };
    for _ in 0..3 {
        for c in 0..ch {
            for y in 0..h {
                pass(px, y * w * ch + c, ch, w);
            }
            for x in 0..w {
                pass(px, x * ch + c, w * ch, h);
            }
        }
    }
}

/// Blur a straight-alpha image (in premultiplied colour).
fn blur_rgba(img: &mut RgbaImage, sigma: f32) {
    for p in img.pixels.chunks_exact_mut(4) {
        for i in 0..3 {
            p[i] = (p[i] as u32 * p[3] as u32 / 255) as u8;
        }
    }
    blur_channels(&mut img.pixels, img.width as usize, img.height as usize, 4, sigma);
    for p in img.pixels.chunks_exact_mut(4) {
        for i in 0..3 {
            p[i] = (p[i] as u32 * 255 / (p[3] as u32).max(1)).min(255) as u8;
        }
    }
}

fn render_svg(bytes: &[u8], options: &resvg::usvg::Options, edge: f32) -> Option<RgbaImage> {
    let tree = resvg::usvg::Tree::from_data(bytes, options).ok()?;
    let size = tree.size();
    let (nw, nh) = (size.width(), size.height());
    if !(nw > 0.0 && nh > 0.0) {
        return None;
    }
    let scale = quality::svg_density().min(edge / nw.max(nh)).max(0.01);
    let w = ((nw * scale).ceil() as u32).clamp(1, 4096);
    let h = ((nh * scale).ceil() as u32).clamp(1, 4096);
    let mut pixmap = resvg::tiny_skia::Pixmap::new(w, h)?;
    resvg::render(&tree, resvg::tiny_skia::Transform::from_scale(w as f32 / nw, h as f32 / nh), &mut pixmap.as_mut());
    // tiny-skia stores premultiplied alpha; the atlas expects straight alpha.
    let mut pixels = pixmap.take();
    for px in pixels.chunks_exact_mut(4) {
        let a = px[3];
        if a != 0 && a != 255 {
            for c in &mut px[..3] {
                *c = ((*c as u32 * 255 + a as u32 / 2) / a as u32).min(255) as u8;
            }
        }
    }
    Some(RgbaImage { width: w, height: h, natural: (nw, nh), pixels })
}

/// Decode an image file (PNG, JPEG, GIF, WebP, BMP, ICO), limiting its size.
pub fn decode_image(bytes: &[u8]) -> Option<RgbaImage> {
    let img = image::load_from_memory(bytes).ok()?;
    let (w, h) = (img.width(), img.height());
    if w == 0 || h == 0 || w > 16384 || h > 16384 {
        return None;
    }
    let edge = quality::max_image_edge();
    let img = if w.max(h) > edge {
        img.resize(edge, edge, image::imageops::FilterType::Triangle)
    } else {
        img
    };
    let rgba = img.to_rgba8();
    Some(RgbaImage { width: rgba.width(), height: rgba.height(), natural: (w as f32, h as f32), pixels: rgba.into_raw() })
}

/// Lookup of decoded images by absolute URL.
pub trait ImageSource {
    fn image(&self, url: &str) -> Option<&RgbaImage>;
    /// The same to keep, if the source can share it.
    fn shared(&self, _url: &str) -> Option<Arc<RgbaImage>> {
        None
    }
}

impl ImageSource for HashMap<String, Arc<RgbaImage>> {
    fn image(&self, url: &str) -> Option<&RgbaImage> {
        self.get(url).map(|a| a.as_ref())
    }

    fn shared(&self, url: &str) -> Option<Arc<RgbaImage>> {
        self.get(url).cloned()
    }
}

// ---------------------------------------------------------------------------
// Atlas
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct GlyphKey {
    face: u16,
    gid: u16,
    size_q: u16,
    bold: bool,
    /// Blur (sigma) in quarter pixels.
    blur_q: u8,
}

#[derive(Debug, Clone, Copy)]
struct GlyphEntry {
    x: u32,
    y: u32,
    w: u32,
    h: u32,
    left: f32,
    top: f32,
    /// A colour picture: drawn as an image, not tinted.
    color: bool,
}

#[derive(Debug, Clone, Copy)]
struct ImageEntry {
    x: u32,
    y: u32,
    w: u32,
    h: u32,
}

struct Shelf {
    y: u32,
    h: u32,
    x: u32,
    end: u32,
}

/// An area without shelves yet.
struct Free {
    x: u32,
    y: u32,
    end: u32,
    bottom: u32,
}

/// Images taller than this do not share a shelf.
const BIG: u32 = 200;

/// RGBA atlas holding glyph coverage (as white + alpha) and images.
/// A video or canvas with a texture of its own: it changes all the time and
/// may be larger than the atlas has room for.
pub struct Media {
    pub id: u64,
    pub image: Arc<RgbaImage>,
    /// Goes up with every new picture.
    pub version: u64,
    used: bool,
}

/// Textures of their own at once; more videos and canvases use the atlas.
pub const MAX_MEDIA: usize = 32;
/// Every graphics card can do this edge length.
const MEDIA_EDGE: u32 = 4096;

pub struct Atlas {
    /// The renderer can draw `media`.
    pub separate: bool,
    pub media: HashMap<Arc<str>, Media>,
    media_id: u64,
    pub size: u32,
    pub pixels: Vec<u8>,
    /// Region modified since the last upload: (x0, y0, x1, y1).
    pub dirty: Option<(u32, u32, u32, u32)>,
    /// Bumped when the atlas is cleared (backends re-upload everything).
    pub generation: u64,
    shelves: Vec<Shelf>,
    free: Vec<Free>,
    glyphs: HashMap<GlyphKey, Option<GlyphEntry>>,
    images: HashMap<Arc<str>, ImageEntry>,
    /// Longest edge of video frames and canvases; shrinks if they do not
    /// fit together.
    media_edge: u32,
    /// Longest edge the image being looked up is drawn at, in pixels.
    want: u32,
    /// Large pictures in the atlas (source size and `want`), and the
    /// places kept for them when it was last cleared.
    live: HashMap<Arc<str>, (u32, u32, u32)>,
    kept: HashMap<Arc<str>, ImageEntry>,
    /// Images are stored no larger than drawn: there is little room.
    tight: bool,
    /// Large still pictures are reduced by this if even that is too much
    /// for all of them to fit.
    shrink: f32,
    /// Counts down the frames begun since it was cleared.
    retry: u8,
    overflowed: bool,
}

impl Atlas {
    pub fn new(size: u32) -> Atlas {
        Atlas {
            separate: false,
            media: HashMap::new(),
            media_id: 0,
            size,
            pixels: vec![0; (size * size * 4) as usize],
            dirty: Some((0, 0, size, size)),
            generation: 1,
            shelves: Vec::new(),
            free: vec![Free { x: 0, y: 0, end: size, bottom: size }],
            glyphs: HashMap::new(),
            images: HashMap::new(),
            media_edge: size * 2 / 3,
            want: size,
            live: HashMap::new(),
            kept: HashMap::new(),
            tight: false,
            shrink: 1.0,
            retry: 0,
            overflowed: false,
        }
    }

    /// Change the atlas edge (dropping its contents).
    pub fn resize(&mut self, size: u32) {
        if size == self.size {
            return;
        }
        self.size = size;
        self.media_edge = size * 2 / 3;
        self.overflowed = false;
        self.pixels = vec![0; (size * size * 4) as usize];
        self.pixels.shrink_to_fit();
        self.clear();
    }

    pub fn clear(&mut self) {
        // Full again right after it was cleared: pictures have to get
        // smaller, first those with pixels to spare, then live ones. Two of
        // half the atlas size fit side by side.
        if self.live.is_empty() {
            self.media_edge = self.size * 2 / 3;
            self.tight = false;
            self.shrink = 1.0;
        } else if self.overflowed && self.retry > 0 {
            let half = self.size / 2 - 4;
            let media = self.live.keys().filter(|u| u.starts_with(MEDIA_SCHEME)).count();
            if !self.tight {
                self.tight = true;
            } else if media > 0 && self.media_edge > half {
                self.media_edge = half;
            } else {
                if media > 0 {
                    self.media_edge = (self.media_edge * 3 / 4).max(self.size / 8);
                }
                if media < self.live.len() {
                    self.shrink = (self.shrink * 0.75).max(0.2);
                }
            }
        } else {
            // Other pictures by now, perhaps fewer.
            self.shrink = (self.shrink / 0.75).min(1.0);
        }
        self.retry = 2;
        self.shelves.clear();
        self.free = vec![Free { x: 0, y: 0, end: self.size, bottom: self.size }];
        self.glyphs.clear();
        self.images.clear();
        self.dirty = Some((0, 0, self.size, self.size));
        self.generation += 1;
        // Give the large ones their places first.
        self.kept.clear();
        self.overflowed = false;
        let mut live: Vec<(Arc<str>, u32, u32)> = std::mem::take(&mut self.live)
            .into_iter()
            .map(|(url, (sw, sh, want))| {
                self.want = want;
                let (w, h) = self.fitted_size(&url, sw, sh);
                (url, w, h)
            })
            .collect();
        live.sort_by_key(|(_, w, h)| std::cmp::Reverse(w * h));
        for (url, w, h) in live {
            if let Some((x, y)) = self.alloc(w, h) {
                self.kept.insert(url, ImageEntry { x, y, w, h });
            }
        }
        self.overflowed = false;
    }

    fn alloc(&mut self, w: u32, h: u32) -> Option<(u32, u32)> {
        let (w, h) = (w + 2, h + 2); // 1px padding against bleeding
        if w > self.size || h > self.size {
            return None;
        }
        let mut best: Option<usize> = None;
        for (i, s) in self.shelves.iter().enumerate() {
            if s.h >= h && s.h <= h + h / 3 + 4 && s.end - s.x >= w {
                if best.map_or(true, |b| self.shelves[b].h > s.h) {
                    best = Some(i);
                }
            }
        }
        if let Some(i) = best {
            let s = &mut self.shelves[i];
            let pos = (s.x + 1, s.y + 1);
            s.x += w;
            return Some(pos);
        }
        // A new shelf, in the narrowest free area it fits in.
        let fits = |f: &&mut Free| f.end - f.x >= w && f.bottom - f.y >= h;
        let Some(f) = self.free.iter_mut().filter(fits).min_by_key(|f| f.end - f.x) else {
            self.overflowed = true;
            return None;
        };
        let (x, y, end) = (f.x, f.y, f.end);
        f.y += h;
        if h > BIG {
            // Nothing else may be this tall: the rest is an area of its own.
            self.free.push(Free { x: x + w, y, end, bottom: y + h });
        } else {
            self.shelves.push(Shelf { y, h, x: x + w, end });
        }
        Some((x + 1, y + 1))
    }

    fn mark_dirty(&mut self, x: u32, y: u32, w: u32, h: u32) {
        let r = (x.saturating_sub(1), y.saturating_sub(1), (x + w + 1).min(self.size), (y + h + 1).min(self.size));
        self.dirty = Some(match self.dirty {
            Some(d) => (d.0.min(r.0), d.1.min(r.1), d.2.max(r.2), d.3.max(r.3)),
            None => r,
        });
    }

    fn glyph(&mut self, fonts: &FontContext, key: GlyphKey) -> Option<GlyphEntry> {
        if let Some(e) = self.glyphs.get(&key) {
            return *e;
        }
        let face = fonts.face(key.face);
        let size = key.size_q as f32 / 4.0;
        if face.is_color() {
            let e = self.color_glyph(face, key, size);
            // Not remembered if the atlas is full: it is cleared and redrawn.
            if e.is_some() || !self.overflowed {
                self.glyphs.insert(key, e);
            }
            return e;
        }
        let m = face.rasterize(key.gid, size);
        let mut cov = m.coverage;
        let mut w = m.width as u32;
        let h = m.height as u32;
        if w == 0 || h == 0 {
            self.glyphs.insert(key, None);
            return None;
        }
        if key.bold {
            // Synthetic bold: smear to the right.
            let by = raccoon_engine::font::faux_bold(size);
            let (whole, part) = (by as u32, by.fract());
            let w2 = w + whole + 1;
            let mut out = vec![0u8; (w2 * h) as usize];
            for y in 0..h {
                let at = |x: i64| if x >= 0 && x < w as i64 { cov[(y * w) as usize + x as usize] } else { 0 };
                for x in 0..w2 as i64 {
                    let full = (0..=whole as i64).map(|k| at(x - k)).max().unwrap_or(0);
                    let edge = at(x - whole as i64) as f32 * (1.0 - part) + at(x - whole as i64 - 1) as f32 * part;
                    out[(y * w2) as usize + x as usize] = full.max(edge as u8);
                }
            }
            cov = out;
            w = w2;
        }
        let e = self.store_coverage(cov, w, h, key.blur_q)?;
        let pad = (e.w - w) as f32 / 2.0;
        let e = GlyphEntry { left: m.xmin as f32 - pad, top: -(m.ymin as f32 + m.height as f32) - pad, ..e };
        self.glyphs.insert(key, Some(e));
        Some(e)
    }

    /// Put the coverage of a shape into the atlas, blurred (with room
    /// around it for that). The position is left to the caller.
    fn store_coverage(&mut self, mut cov: Vec<u8>, mut w: u32, mut h: u32, blur_q: u8) -> Option<GlyphEntry> {
        if blur_q > 0 {
            let sigma = blur_q as f32 / 4.0;
            let pad = (sigma * 3.0).ceil() as u32;
            let (w2, h2) = (w + 2 * pad, h + 2 * pad);
            let mut out = vec![0u8; (w2 * h2) as usize];
            for y in 0..h {
                let (s, d) = ((y * w) as usize, ((y + pad) * w2 + pad) as usize);
                out[d..d + w as usize].copy_from_slice(&cov[s..s + w as usize]);
            }
            blur_channels(&mut out, w2 as usize, h2 as usize, 1, sigma);
            (cov, w, h) = (out, w2, h2);
        }
        let (ax, ay) = self.alloc(w, h)?;
        for y in 0..h {
            for x in 0..w {
                let a = cov[(y * w + x) as usize];
                let i = (((ay + y) * self.size + ax + x) * 4) as usize;
                self.pixels[i..i + 4].copy_from_slice(&[255, 255, 255, a]);
            }
        }
        self.mark_dirty(ax, ay, w, h);
        Some(GlyphEntry { x: ax, y: ay, w, h, left: 0.0, top: 0.0, color: false })
    }

    /// A glyph of a colour emoji font, scaled to `size`; blurred (for a
    /// shadow), only its shape.
    fn color_glyph(&mut self, face: &raccoon_engine::font::Face, key: GlyphKey, size: f32) -> Option<GlyphEntry> {
        let g = face.color_glyph(key.gid)?;
        let img = image::load_from_memory(&g.png).ok()?.to_rgba8();
        let k = g.scale * size;
        let (w, h) = (((img.width() as f32 * k).round() as u32).max(1), ((img.height() as f32 * k).round() as u32).max(1));
        if key.blur_q > 0 {
            let mut cov = Vec::with_capacity((w * h) as usize);
            for y in 0..h {
                for x in 0..w {
                    let at = |i: u32, n: u32, of: u32| ((i as f32 + 0.5) * of as f32 / n as f32) as u32;
                    cov.push(img.get_pixel(at(x, w, img.width()).min(img.width() - 1), at(y, h, img.height()).min(img.height() - 1))[3]);
                }
            }
            let e = self.store_coverage(cov, w, h, key.blur_q)?;
            let pad = (e.w - w) as f32 / 2.0;
            return Some(GlyphEntry { left: g.x * size - pad, top: -(g.y * size) - h as f32 - pad, ..e });
        }
        let src = RgbaImage { width: img.width(), height: img.height(), natural: (0.0, 0.0), pixels: img.into_raw() };
        let e = self.store(&src, w, h)?;
        Some(GlyphEntry { x: e.x, y: e.y, w, h, left: g.x * size, top: -(g.y * size) - h as f32, color: true })
    }

    /// Replace the pixels of a video frame in place. Frames of one video
    /// keep their size, so they reuse their atlas slot instead of
    /// allocating a new one every frame.
    pub fn update_image(&mut self, url: &str, src: &Arc<RgbaImage>) {
        if let Some(m) = self.media.get_mut(url) {
            m.image = src.clone();
            m.version += 1;
        }
        let Some(e) = self.images.get(url).copied() else { return };
        if self.fitted(url, src) != (e.w, e.h) {
            // Size changed: drop the entry; it is re-added on the next draw.
            self.images.remove(url);
            return;
        }
        if (e.w, e.h) != (src.width, src.height) {
            self.blit(src, e.x, e.y, e.w, e.h);
            return;
        }
        let row = (src.width * 4) as usize;
        for y in 0..src.height {
            let s = (y as usize) * row;
            let d = (((e.y + y) * self.size + e.x) * 4) as usize;
            self.pixels[d..d + row].copy_from_slice(&src.pixels[s..s + row]);
        }
        self.mark_dirty(e.x, e.y, e.w, e.h);
    }

    /// The texture of a video or canvas drawn `want` pixels long, if it gets
    /// one of its own.
    fn own_texture(&mut self, url: &Arc<str>, images: &dyn ImageSource) -> Option<u64> {
        if !self.separate || !url.starts_with(MEDIA_SCHEME) {
            return None;
        }
        // Much smaller on the screen: the atlas reduces it better.
        let fits = |i: &RgbaImage, want: u32| {
            let edge = i.width.max(i.height);
            i.width > 0 && i.height > 0 && edge <= MEDIA_EDGE && edge as f32 <= want as f32 * 2.5
        };
        if let Some(m) = self.media.get_mut(url) {
            if !fits(&m.image, self.want) {
                return None;
            }
            m.used = true;
            return Some(m.id);
        }
        if self.media.len() >= MAX_MEDIA {
            return None;
        }
        let image = images.shared(url).filter(|i| fits(i, self.want))?;
        self.media_id += 1;
        self.media.insert(url.clone(), Media { id: self.media_id, image, version: 1, used: true });
        // Its place in the atlas is not needed any more.
        self.live.remove(url);
        Some(self.media_id)
    }

    /// The atlas entry of an image by URL, which may be a generated SVG or
    /// name effects to apply to another image. Also returns how far the
    /// entry reaches past the image, as a fraction of its width and height.
    fn image_by_url(&mut self, url: &Arc<str>, images: &dyn ImageSource) -> Option<(ImageEntry, (f32, f32))> {
        if let Some(src) = url.strip_prefix(paint::SVG_SCHEME) {
            if let Some(e) = self.images.get(url) {
                return Some((*e, (0.0, 0.0)));
            }
            // Shapes only: no fonts are loaded for these.
            let img = render_svg(src.as_bytes(), &resvg::usvg::Options::default(), 512.0)?;
            return Some((self.image(url, &img)?, (0.0, 0.0)));
        }
        let Some((blur, matrix, inner)) = paint::parse_fx_url(url) else {
            return Some((self.image(url, images.image(url)?)?, (0.0, 0.0)));
        };
        // Reduce first: a blurred copy needs little detail.
        let want = self.want.max(32).next_power_of_two();
        let edge = if blur > 0.0 { 256 } else { quality::atlas_image_edge().min(want) };
        let (w, h, pad) = {
            let (iw, ih) = self.fx_size(inner, images)?;
            let k = (edge as f32 / iw.max(ih) as f32).min(1.0);
            let (w, h) = (((iw as f32 * k) as u32).max(1), ((ih as f32 * k) as u32).max(1));
            (w, h, (blur * w as f32 * 3.0).ceil().min(256.0) as u32)
        };
        let ext = (pad as f32 / w as f32, pad as f32 / h as f32);
        if let Some(e) = self.images.get(url).filter(|e| blur > 0.0 || e.w >= w) {
            return Some((*e, ext));
        }
        let inner: Arc<str> = Arc::from(inner);
        self.want = w.max(h);
        let (base, inner_ext) = self.image_by_url(&inner, images)?;
        self.want = want.max(w + 2 * pad).max(h + 2 * pad);
        let mut img = self.copy_out(&base, w, h, pad);
        if let Some(m) = matrix {
            for p in img.pixels.chunks_exact_mut(4) {
                let v = [p[0] as f32 / 255.0, p[1] as f32 / 255.0, p[2] as f32 / 255.0];
                for i in 0..3 {
                    let r = &m[i * 4..i * 4 + 4];
                    p[i] = ((r[0] * v[0] + r[1] * v[1] + r[2] * v[2] + r[3]) * 255.0).round().clamp(0.0, 255.0) as u8;
                }
            }
        }
        if blur > 0.0 {
            blur_rgba(&mut img, blur * w as f32);
        }
        let e = self.image(url, &img)?;
        Some((e, (ext.0 + inner_ext.0, ext.1 + inner_ext.1)))
    }

    /// Pixel size of the image under any effects.
    fn fx_size(&self, url: &str, images: &dyn ImageSource) -> Option<(u32, u32)> {
        if let Some((_, _, inner)) = paint::parse_fx_url(url) {
            return self.fx_size(inner, images);
        }
        images.image(url).map(|i| (i.width, i.height)).or(Some((256, 256)))
    }

    /// Copy an entry out of the atlas at w x h with a transparent margin.
    fn copy_out(&self, e: &ImageEntry, w: u32, h: u32, pad: u32) -> RgbaImage {
        let (w2, h2) = (w + 2 * pad, h + 2 * pad);
        let mut pixels = vec![0u8; (w2 * h2 * 4) as usize];
        for y in 0..h {
            for x in 0..w {
                let sx = e.x + (((x as f32 + 0.5) * e.w as f32 / w as f32) as u32).min(e.w - 1);
                let sy = e.y + (((y as f32 + 0.5) * e.h as f32 / h as f32) as u32).min(e.h - 1);
                let d = (((y + pad) * w2 + x + pad) * 4) as usize;
                pixels[d..d + 4].copy_from_slice(&self.texel(sx as i32, sy as i32));
            }
        }
        RgbaImage { width: w2, height: h2, natural: (w2 as f32, h2 as f32), pixels }
    }

    fn image(&mut self, url: &Arc<str>, src: &RgbaImage) -> Option<ImageEntry> {
        let (w, h) = self.fitted(url, src);
        let old = self.images.get(url).copied();
        if let Some(e) = old.filter(|e| e.w >= w || url.starts_with(MEDIA_SCHEME)) {
            return Some(e);
        }
        // New, or drawn larger than before.
        if h > BIG {
            self.live.insert(url.clone(), (src.width, src.height, self.want));
        }
        let e = match self.kept.remove(url).filter(|k| (k.w, k.h) == (w, h)) {
            Some(k) => {
                self.blit(src, k.x, k.y, w, h);
                k
            }
            None => match self.store(src, w, h) {
                Some(e) => e,
                None => return old,
            },
        };
        self.images.insert(url.clone(), e);
        Some(e)
    }

    /// The size an image is stored at.
    fn fitted(&self, url: &str, src: &RgbaImage) -> (u32, u32) {
        self.fitted_size(url, src.width, src.height)
    }

    fn fitted_size(&self, url: &str, sw: u32, sh: u32) -> (u32, u32) {
        let edge = if url.starts_with(MEDIA_SCHEME) {
            self.media_edge
        } else {
            // Up to twice the drawn size, so that most size changes fit.
            let want = if self.tight { self.want.max(32) } else { self.want.max(32).next_power_of_two() };
            let edge = quality::atlas_image_edge().min(self.size / 2).min(want);
            if edge > BIG && !url.starts_with(paint::FX_SCHEME) {
                ((edge as f32 * self.shrink) as u32).max(BIG)
            } else {
                edge
            }
        };
        let scale = (edge as f32 / sw.max(sh) as f32).min(1.0);
        (((sw as f32 * scale).round() as u32).max(1), ((sh as f32 * scale).round() as u32).max(1))
    }

    /// Copy an image into the atlas at w x h.
    fn store(&mut self, src: &RgbaImage, w: u32, h: u32) -> Option<ImageEntry> {
        let (ax, ay) = self.alloc(w, h)?;
        self.blit(src, ax, ay, w, h);
        Some(ImageEntry { x: ax, y: ay, w, h })
    }

    fn blit(&mut self, src: &RgbaImage, ax: u32, ay: u32, w: u32, h: u32) {
        let (kx, ky) = (w as f32 / src.width as f32, h as f32 / src.height as f32);
        for y in 0..h {
            for x in 0..w {
                // Box-filter downscale (or plain copy when scale == 1).
                let sx0 = ((x as f32 / kx) as u32).min(src.width - 1);
                let sy0 = ((y as f32 / ky) as u32).min(src.height - 1);
                let sx1 = (((x + 1) as f32 / kx) as u32).max(sx0 + 1).min(src.width);
                let sy1 = (((y + 1) as f32 / ky) as u32).max(sy0 + 1).min(src.height);
                let mut acc = [0u32; 4];
                let mut n = 0;
                for sy in sy0..sy1 {
                    for sx in sx0..sx1 {
                        let i = ((sy * src.width + sx) * 4) as usize;
                        let a = src.pixels[i + 3] as u32;
                        acc[0] += src.pixels[i] as u32 * a;
                        acc[1] += src.pixels[i + 1] as u32 * a;
                        acc[2] += src.pixels[i + 2] as u32 * a;
                        acc[3] += a;
                        n += 1;
                    }
                }
                let o = (((ay + y) * self.size + ax + x) * 4) as usize;
                if acc[3] > 0 {
                    self.pixels[o] = (acc[0] / acc[3]) as u8;
                    self.pixels[o + 1] = (acc[1] / acc[3]) as u8;
                    self.pixels[o + 2] = (acc[2] / acc[3]) as u8;
                    self.pixels[o + 3] = (acc[3] / n.max(1)) as u8;
                } else {
                    self.pixels[o..o + 4].copy_from_slice(&[0, 0, 0, 0]);
                }
            }
        }
        // Replicate edges into the padding so linear filtering doesn't bleed.
        for y in 0..h {
            for (dst, srcx) in [(ax - 1, ax), (ax + w, ax + w - 1)] {
                let s = (((ay + y) * self.size + srcx) * 4) as usize;
                let d = (((ay + y) * self.size + dst) * 4) as usize;
                let px: [u8; 4] = self.pixels[s..s + 4].try_into().unwrap();
                self.pixels[d..d + 4].copy_from_slice(&px);
            }
        }
        for (dsty, srcy) in [(ay - 1, ay), (ay + h, ay + h - 1)] {
            let s = ((srcy * self.size + ax - 1) * 4) as usize;
            let d = ((dsty * self.size + ax - 1) * 4) as usize;
            let row: Vec<u8> = self.pixels[s..s + ((w + 2) * 4) as usize].to_vec();
            self.pixels[d..d + row.len()].copy_from_slice(&row);
        }
        self.mark_dirty(ax, ay, w, h);
    }

    /// Fetch an RGBA texel (used by the software renderer).
    #[inline]
    pub fn texel(&self, x: i32, y: i32) -> [u8; 4] {
        let x = x.clamp(0, self.size as i32 - 1) as u32;
        let y = y.clamp(0, self.size as i32 - 1) as u32;
        let i = ((y * self.size + x) * 4) as usize;
        [self.pixels[i], self.pixels[i + 1], self.pixels[i + 2], self.pixels[i + 3]]
    }
}

// ---------------------------------------------------------------------------
// Scene building
// ---------------------------------------------------------------------------

fn col(c: Color) -> [f32; 4] {
    c.to_f32()
}

/// An affine transform (a b c d e f), as in CSS `matrix()`.
type Mat = [f32; 6];

/// `m` applied after `n`.
fn mat_mul(m: &Mat, n: &Mat) -> Mat {
    [
        m[0] * n[0] + m[2] * n[1],
        m[1] * n[0] + m[3] * n[1],
        m[0] * n[2] + m[2] * n[3],
        m[1] * n[2] + m[3] * n[3],
        m[0] * n[4] + m[2] * n[5] + m[4],
        m[1] * n[4] + m[3] * n[5] + m[5],
    ]
}

/// Bounding box of a transformed rectangle.
fn mat_bounds(m: &Mat, r: &[f32; 4]) -> [f32; 4] {
    let mut b = [f32::MAX, f32::MAX, f32::MIN, f32::MIN];
    for (x, y) in [(r[0], r[1]), (r[0] + r[2], r[1]), (r[0], r[1] + r[3]), (r[0] + r[2], r[1] + r[3])] {
        let (px, py) = (m[0] * x + m[2] * y + m[4], m[1] * x + m[3] * y + m[5]);
        b = [b[0].min(px), b[1].min(py), b[2].max(px), b[3].max(py)];
    }
    [b[0], b[1], b[2] - b[0], b[3] - b[1]]
}

#[derive(Debug, Clone, Copy)]
struct ClipEntry {
    /// Intersection of all clips so far (bounding boxes).
    rect: [f32; 4],
    /// The clip's own shape, when it is not just `rect`.
    shape: Option<ClipShape>,
}

#[derive(Debug, Clone, Copy)]
struct ClipShape {
    rect: [f32; 4],
    radii: [f32; 4],
    ring: f32,
    /// The transform it was made under.
    xf: Option<Mat>,
}

impl ClipShape {
    /// Whether a rectangle in the same space is not cut by the shape.
    fn contains(&self, r: &[f32; 4]) -> bool {
        let c = &self.rect;
        let (x0, y0, x1, y1) = (r[0] - c[0], r[1] - c[1], c[0] + c[2] - r[0] - r[2], c[1] + c[3] - r[1] - r[3]);
        let e = -0.01;
        if self.ring > 0.0 || x0 < e || y0 < e || x1 < e || y1 < e {
            return false;
        }
        [(x0, y0), (x1, y0), (x1, y1), (x0, y1)].iter().zip(self.radii).all(|(&(dx, dy), r)| {
            let (rx, ry) = paint::unpack_radius(r);
            rx <= 0.0 || ry <= 0.0 || dx >= rx || dy >= ry || {
                let (nx, ny) = (1.0 - dx / rx, 1.0 - dy / ry);
                nx * nx + ny * ny <= 1.0
            }
        })
    }
}

/// Builds a `Frame` from one or more display lists.
pub struct SceneBuilder {
    pub atlas: Atlas,
    pub frame: Frame,
    clip_stack: Vec<ClipEntry>,
    scale: f32,
    /// Transform for instances pushed now, in device pixels.
    xf: Option<Mat>,
    /// Active alpha masks: box, atlas coordinates and their space.
    masks: Vec<([f32; 4], [f32; 4], Option<Mat>)>,
}

/// Where and how to draw a display list.
#[derive(Debug, Clone, Copy)]
pub struct Placement {
    /// Device-pixel origin of the list's coordinate space.
    pub origin: (f32, f32),
    /// Device-pixel clip of the area the list may draw into.
    pub clip: Rect,
    /// Vertical scroll in CSS pixels (not applied inside fixed sections).
    pub scroll_y: f32,
    pub scale: f32,
}

impl Default for SceneBuilder {
    fn default() -> Self {
        Self::new()
    }
}

impl SceneBuilder {
    pub fn new() -> SceneBuilder {
        SceneBuilder { atlas: Atlas::new(ATLAS_SIZE), frame: Frame::default(), clip_stack: Vec::new(), scale: 1.0, xf: None, masks: Vec::new() }
    }

    pub fn begin(&mut self, width: u32, height: u32, clear: Color) {
        self.frame.width = width;
        self.frame.height = height;
        self.frame.clear = col(clear);
        self.frame.instances.clear();
        self.frame.batches.clear();
        self.clip_stack.clear();
        self.masks.clear();
        self.xf = None;
        self.clip_stack.push(ClipEntry { rect: [0.0, 0.0, width as f32, height as f32], shape: None });
        if !self.atlas.overflowed {
            self.atlas.retry = self.atlas.retry.saturating_sub(1);
        }
        self.atlas.overflowed = false;
        // Forget videos and canvases that the last frame did not show.
        self.atlas.media.retain(|_, m| std::mem::take(&mut m.used));
        self.new_batch();
    }

    /// True if the atlas ran out of space this frame; clear it and rebuild.
    pub fn overflowed(&self) -> bool {
        self.atlas.overflowed
    }

    fn current_clip(&self) -> [f32; 4] {
        self.clip_stack.last().unwrap().rect
    }

    fn new_batch(&mut self) {
        let c = self.current_clip();
        let x0 = c[0].floor().max(0.0) as i32;
        let y0 = c[1].floor().max(0.0) as i32;
        let x1 = (c[0] + c[2]).ceil().min(self.frame.width as f32) as i32;
        let y1 = (c[1] + c[3]).ceil().min(self.frame.height as f32) as i32;
        let scissor = [x0, y0, (x1 - x0).max(0), (y1 - y0).max(0)];
        let start = self.frame.instances.len() as u32;
        if let Some(last) = self.frame.batches.last_mut() {
            if last.count == 0 {
                last.scissor = scissor;
                last.start = start;
                last.media = 0;
                return;
            }
        }
        self.frame.batches.push(Batch { scissor, start, count: 0, media: 0 });
    }

    fn push_clip(&mut self, r: [f32; 4]) {
        self.push_shape(r, [0.0; 4], 0.0);
    }

    /// Clip to a box in the current transform's space.
    fn push_shape(&mut self, r: [f32; 4], radii: [f32; 4], ring: f32) {
        let turned = self.xf.is_some();
        let b = self.xf.map_or(r, |m| mat_bounds(&m, &r));
        let c = self.current_clip();
        let x0 = b[0].max(c[0]);
        let y0 = b[1].max(c[1]);
        let x1 = (b[0] + b[2]).min(c[0] + c[2]);
        let y1 = (b[1] + b[3]).min(c[1] + c[3]);
        let rounded = ring > 0.0 || radii.iter().any(|r| *r != 0.0);
        let mut shape = (turned || rounded).then_some(ClipShape { rect: r, radii, ring, xf: self.xf });
        // Only the innermost shape is applied. Keep the outer one if this
        // one would cut nothing more off (a ring around clipped content).
        if let Some(o) = self.clip_stack.iter().rev().find_map(|c| c.shape).filter(|o| o.xf == self.xf && ring <= 0.0) {
            let inside = o.rect[0] > r[0] - 0.1 && o.rect[1] > r[1] - 0.1 && o.rect[0] + o.rect[2] < r[0] + r[2] + 0.1 && o.rect[1] + o.rect[3] < r[1] + r[3] + 0.1;
            if inside && radii.iter().zip(o.radii).all(|(n, o)| *n <= o + 0.1) {
                shape = Some(o);
            }
        }
        self.clip_stack.push(ClipEntry { rect: [x0, y0, (x1 - x0).max(0.0), (y1 - y0).max(0.0)], shape });
        self.new_batch();
    }

    fn pop_clip(&mut self) {
        if self.clip_stack.len() > 1 {
            self.clip_stack.pop();
            self.new_batch();
        }
    }

    #[inline]
    fn visible(&self, r: &[f32; 4]) -> bool {
        let c = self.current_clip();
        r[0] < c[0] + c[2] && r[0] + r[2] > c[0] && r[1] < c[1] + c[3] && r[1] + r[3] > c[1] && c[2] > 0.0 && c[3] > 0.0
    }

    pub fn push(&mut self, mut inst: Instance) {
        let bounds = self.xf.map_or(inst.rect, |m| mat_bounds(&m, &inst.rect));
        if !self.visible(&bounds) {
            return;
        }
        if let Some(m) = self.xf {
            inst.xf = [m[0] - 1.0, m[1], m[2], m[3] - 1.0];
            inst.xf2[0] = m[4];
            inst.xf2[1] = m[5];
        }
        // One mask and one shaped clip per quad, both in the quad's own
        // space or both on the screen: the innermost ones that matter.
        let mut local = None;
        if let Some((rect, uv, xf)) = self.masks.last() {
            let same = *xf == self.xf;
            if same || xf.is_none() {
                inst.mask = *rect;
                inst.mask_uv = *uv;
                local = Some(same);
            }
        }
        for e in self.clip_stack.iter().rev() {
            let Some(c) = &e.shape else { continue };
            let same = c.xf == self.xf;
            if !same && c.xf.is_some() {
                continue;
            }
            if c.contains(if same { &inst.rect } else { &bounds }) || local.is_some_and(|l| l != same) {
                continue;
            }
            inst.clip = [c.rect[0], c.rect[1], c.rect[2].max(0.001), c.rect[3]];
            inst.clip_radii = c.radii;
            inst.xf2[2] = c.ring;
            local = Some(same);
            break;
        }
        inst.xf2[3] = if local == Some(true) { 1.0 } else { 0.0 };
        self.frame.instances.push(inst);
        self.frame.batches.last_mut().unwrap().count += 1;
    }

    /// Solid rectangle in device pixels (for UI chrome).
    pub fn rect(&mut self, r: Rect, c: Color, radius: f32) {
        self.push(Instance {
            rect: [r.x, r.y, r.w, r.h],
            color: col(c),
            radii: [radius; 4],
            params: [MODE_SOLID, 0.0, 0.0, 0.0],
            ..Default::default()
        });
    }

    /// Solid rectangle rotated by `deg` around (cx, cy), device pixels.
    pub fn rect_rotated(&mut self, r: Rect, c: Color, radius: f32, deg: f32, cx: f32, cy: f32) {
        let saved = self.xf;
        let (sn, cs) = deg.to_radians().sin_cos();
        self.xf = Some([cs, sn, -sn, cs, cx - cs * cx + sn * cy, cy - sn * cx - cs * cy]);
        self.rect(r, c, radius);
        self.xf = saved;
    }

    /// Draw a display list.
    pub fn draw_list(&mut self, items: &[DisplayItem], p: Placement, fonts: &FontContext, images: &dyn ImageSource) {
        self.scale = p.scale;
        let s = p.scale;
        self.push_clip([p.clip.x, p.clip.y, p.clip.w, p.clip.h]);
        let base_depth = self.clip_stack.len();
        let mut fixed = 0u32;
        // Shifts of the position: sticky boxes being drawn.
        let mut sticky: Vec<f32> = Vec::new();
        let mut sticky_dy = 0.0f32;
        let port_h = if s > 0.0 { p.clip.h / s } else { p.clip.h };
        // Active transforms: the matrix, and the uniform scale and offset
        // already contained in the coordinates when there is no turning.
        let outer = (self.xf.take(), self.masks.len());
        let mut stack: Vec<([f32; 3], Option<Mat>)> = Vec::new();
        let mut flat = [1.0f32, 0.0, 0.0];
        let shadows = quality::shadows();
        let gradients = quality::gradients();
        for item in items {
            let dy = if fixed > 0 { 0.0 } else { sticky_dy - p.scroll_y };
            let [k, kx, ky] = flat;
            // CSS pixels to device pixels, with the flat part of transforms.
            let px_ = |x: f32| (p.origin.0 + x * p.scale) * k + kx;
            let py_ = |y: f32| (p.origin.1 + (y + dy) * p.scale) * k + ky;
            let s = p.scale * k;
            let tr = |r: &Rect| -> [f32; 4] { [px_(r.x), py_(r.y), r.w * s, r.h * s] };
            match item {
                DisplayItem::Rect { blur, .. } if *blur > 0.0 && !shadows => {}
                DisplayItem::Shadow { blur, .. } if *blur > 0.0 && !shadows => {}
                DisplayItem::Gradient { rect, stops, radii, .. } if !gradients => {
                    // One flat quad in the middle color.
                    if let Some(&(c, _)) = stops.get(stops.len() / 2) {
                        self.push(Instance {
                            rect: tr(rect),
                            color: col(c),
                            radii: scale_radii(*radii, s),
                            params: [MODE_SOLID, 0.0, 0.0, 0.0],
                            ..Default::default()
                        });
                    }
                }
                DisplayItem::Rect { rect, color, radii, blur } => {
                    let mut r = tr(rect);
                    // A blurred shape is drawn on a quad grown by 2*blur; the
                    // shader shrinks the SDF back to the real shape.
                    let b = blur * s;
                    if b > 0.0 {
                        r = [r[0] - 2.0 * b, r[1] - 2.0 * b, r[2] + 4.0 * b, r[3] + 4.0 * b];
                    }
                    self.push(Instance {
                        rect: r,
                        color: col(*color),
                        radii: scale_radii(*radii, s),
                        params: [MODE_SOLID, b, 0.0, 0.0],
                        ..Default::default()
                    });
                }
                DisplayItem::Shadow { rect, color, radii, blur, hole, hole_radii, inset } => {
                    let mut r = tr(rect);
                    let b = blur * s;
                    if b > 0.0 && !inset {
                        r = [r[0] - 2.0 * b, r[1] - 2.0 * b, r[2] + 4.0 * b, r[3] + 4.0 * b];
                    }
                    let h = tr(hole);
                    let (hw, hh) = (h[2] / 2.0, h[3] / 2.0);
                    let (cx, cy) = (h[0] + hw - r[0] - r[2] / 2.0, h[1] + hh - r[1] - r[3] / 2.0);
                    self.push(Instance {
                        rect: r,
                        uv: [hw, hh, hw, hh],
                        color: col(*color),
                        color2: scale_radii(*hole_radii, s),
                        radii: scale_radii(*radii, s),
                        params: [MODE_SOLID, if *inset { 0.0 } else { b }, 0.0, 0.0],
                        extra: [cx, cy, if *inset { b } else { 0.0 }, if *inset { 2.0 } else { 1.0 }],
                        ..Default::default()
                    });
                }
                DisplayItem::Ring { rect, color, radii, width } => {
                    self.push(Instance {
                        rect: tr(rect),
                        color: col(*color),
                        radii: scale_radii(*radii, s),
                        params: [MODE_RING, width * s, 0.0, 0.0],
                        ..Default::default()
                    });
                }
                DisplayItem::Glyphs { x, y, size, color, glyphs, synthetic_bold, synthetic_italic, blur, fill } => {
                    // Under a transform glyphs are rasterized at their final
                    // size and the quads scaled back.
                    let up = self.xf.map_or(1.0, |m| (m[0] * m[3] - m[1] * m[2]).abs().sqrt().clamp(0.1, 8.0));
                    let px = size * s * up;
                    if px < 1.0 || px > 1000.0 || (*blur > 0.0 && !shadows) {
                        continue;
                    }
                    let size_q = ((px * 4.0).round() as u32).min(u16::MAX as u32) as u16;
                    let blur_q = (blur * s * up * 2.0).round().clamp(if *blur > 0.0 { 1.0 } else { 0.0 }, 255.0) as u8;
                    let (bx, by) = (px_(*x), py_(*y));
                    // Cull whole runs vertically.
                    let c = self.current_clip();
                    if self.xf.is_none() && (by + px + blur * s * 2.0 < c[1] || by - px * 1.5 - blur * s * 2.0 > c[1] + c[3]) {
                        continue;
                    }
                    let skew = if *synthetic_italic { 0.2 } else { 0.0 };
                    let a = self.atlas.size as f32;
                    let mut quads: Vec<([f32; 4], [f32; 4], bool)> = Vec::with_capacity(glyphs.len());
                    for g in glyphs.iter() {
                        let picture = fonts.face(g.face).is_color();
                        let key = GlyphKey { face: g.face, gid: g.gid, size_q, bold: *synthetic_bold && !picture, blur_q };
                        let Some(e) = self.atlas.glyph(fonts, key) else { continue };
                        let (gx, gy) = (bx + g.x * s, by + g.y * s);
                        let rect = if self.xf.is_none() {
                            [(gx + e.left).round(), (gy + e.top).round(), e.w as f32, e.h as f32]
                        } else {
                            [gx + e.left / up, gy + e.top / up, e.w as f32 / up, e.h as f32 / up]
                        };
                        quads.push((rect, [e.x as f32 / a, e.y as f32 / a, (e.x + e.w) as f32 / a, (e.y + e.h) as f32 / a], e.color));
                    }
                    let Some(fill) = fill.as_deref() else {
                        for (rect, uv, picture) in quads {
                            if picture {
                                self.push(Instance { rect, uv, color: [1.0, 1.0, 1.0, color.a as f32 / 255.0], params: [MODE_IMAGE, 0.0, 0.0, 0.0], ..Default::default() });
                                continue;
                            }
                            self.push(Instance { rect, uv, color: col(*color), params: [MODE_GLYPH, 0.0, 0.0, 0.0], extra: [0.0, 0.0, skew, 0.0], ..Default::default() });
                        }
                        continue;
                    };
                    // Gradient text: the gradient seen through each glyph.
                    let r = tr(&fill.rect);
                    for (rect, uv, _) in quads {
                        self.push_clip(rect);
                        self.masks.push((rect, uv, self.xf));
                        self.gradient(r, fill.shape, &fill.stops, [0.0; 4], 0.0, s);
                        self.masks.pop();
                        self.pop_clip();
                    }
                }
                DisplayItem::Image { rect, url, radii, opacity } => {
                    let r = tr(rect);
                    let own = self.place_media(r, url, images);
                    let Some((r, uv)) = (if own { Some((r, [0.0, 0.0, 1.0, 1.0])) } else { self.place_image(r, url, images) }) else { continue };
                    self.push(Instance {
                        rect: r,
                        uv,
                        color: [1.0, 1.0, 1.0, *opacity],
                        radii: scale_radii(*radii, s),
                        params: [MODE_IMAGE, own as u32 as f32, 0.0, 0.0],
                        ..Default::default()
                    });
                }
                DisplayItem::MaskImage { rect, url, color } => {
                    let r = tr(rect);
                    let Some((r, uv)) = self.place_image(r, url, images) else { continue };
                    // Glyph mode: the colour times the texture's alpha.
                    self.push(Instance { rect: r, uv, color: col(*color), params: [MODE_GLYPH, 0.0, 0.0, 0.0], ..Default::default() });
                }
                DisplayItem::Gradient { rect, shape, stops, radii, blur } => {
                    let r = tr(rect);
                    self.gradient(r, *shape, stops, scale_radii(*radii, s), blur * s, s);
                }
                DisplayItem::PushRoundClip { rect, radii, ring } => {
                    let r = tr(rect);
                    self.push_shape(r, scale_radii(*radii, s), ring * s);
                }
                DisplayItem::PushMask { rect, url } => {
                    let r = tr(rect);
                    // Nothing outside the mask image shows.
                    self.push_clip(r);
                    match self.place_image(r, url, images) {
                        Some((r, uv)) => self.masks.push((r, uv, self.xf)),
                        // Off screen or failed.
                        None => self.masks.push((r, [0.0; 4], self.xf)),
                    }
                }
                DisplayItem::PopMask => {
                    if self.masks.len() > outer.1 {
                        self.masks.pop();
                    }
                    if self.clip_stack.len() > base_depth {
                        self.pop_clip();
                    }
                }
                DisplayItem::PushClip(r) => {
                    let r = tr(r);
                    self.push_clip(r);
                }
                DisplayItem::PopClip => {
                    if self.clip_stack.len() > base_depth {
                        self.pop_clip();
                    }
                }
                DisplayItem::BeginFixed => fixed += 1,
                DisplayItem::EndFixed => fixed = fixed.saturating_sub(1),
                DisplayItem::BeginSticky(st) => {
                    let d = if fixed > 0 { 0.0 } else { st.shift(p.scroll_y, port_h) };
                    sticky.push(d);
                    sticky_dy += d;
                }
                DisplayItem::EndSticky => {
                    sticky_dy -= sticky.pop().unwrap_or(0.0);
                }
                DisplayItem::PushTransform(m) => {
                    stack.push((flat, self.xf));
                    // The matrix in device pixels: D m D^-1.
                    let (dx, dy) = (p.origin.0, p.origin.1 + dy * p.scale);
                    let m = [m[0], m[1], m[2], m[3], m[4] * p.scale + dx - m[0] * dx - m[2] * dy, m[5] * p.scale + dy - m[1] * dx - m[3] * dy];
                    let plain = m[1].abs() < 1e-5 && m[2].abs() < 1e-5 && m[0] > 0.0 && (m[0] - m[3]).abs() < 1e-3 * m[0];
                    if plain && self.xf.is_none() {
                        // Only scaled and moved: folded into coordinates,
                        // which keeps text crisp.
                        flat = [m[0] * k, m[0] * kx + m[4], m[0] * ky + m[5]];
                        // Points go through `flat` after the inner matrix.
                        if k != 1.0 || kx != 0.0 || ky != 0.0 {
                            flat = [k * m[0], k * m[4] + kx, k * m[5] + ky];
                        }
                    } else {
                        // Quads already include `flat`: undo it, apply the
                        // matrix, and redo it.
                        let f = [k, 0.0, 0.0, k, kx, ky];
                        let inv = [1.0 / k, 0.0, 0.0, 1.0 / k, -kx / k, -ky / k];
                        let m = mat_mul(&mat_mul(&f, &m), &inv);
                        self.xf = Some(self.xf.map_or(m, |o| mat_mul(&o, &m)));
                    }
                }
                DisplayItem::Frame { .. } => {}
                DisplayItem::PopTransform => {
                    if let Some((f, x)) = stack.pop() {
                        flat = f;
                        self.xf = x;
                    }
                }
            }
        }
        self.xf = outer.0;
        self.masks.truncate(outer.1);
        while self.clip_stack.len() >= base_depth {
            self.pop_clip();
            if self.clip_stack.len() == 1 {
                break;
            }
        }
    }

    /// The quad and atlas coordinates of an image drawn at `r`, or None if
    /// it is off screen or not available.
    /// Have the next quad draw from the texture of a video or canvas; false
    /// if that is off screen or in the atlas.
    fn place_media(&mut self, r: [f32; 4], url: &Arc<str>, images: &dyn ImageSource) -> bool {
        if !self.atlas.separate || !url.starts_with(MEDIA_SCHEME) || !self.visible(&self.xf.map_or(r, |m| mat_bounds(&m, &r))) {
            return false;
        }
        self.atlas.want = self.wanted(r);
        let Some(id) = self.atlas.own_texture(url, images) else { return false };
        let last = self.frame.batches.last().map_or(0, |b| b.media);
        if last != id {
            if last != 0 {
                self.new_batch();
            }
            if let Some(b) = self.frame.batches.last_mut() {
                b.media = id;
            }
        }
        true
    }

    /// The longest edge of a box on the screen.
    fn wanted(&self, r: [f32; 4]) -> u32 {
        let zoom = self.xf.map_or(1.0, |m| m[0].hypot(m[1]).max(m[2].hypot(m[3])));
        (r[2].max(r[3]) * zoom).clamp(1.0, self.atlas.size as f32).ceil() as u32
    }

    fn place_image(&mut self, r: [f32; 4], url: &Arc<str>, images: &dyn ImageSource) -> Option<([f32; 4], [f32; 4])> {
        // Blurs reach out by up to three sigma.
        let grow = paint::parse_fx_url(url).map_or(0.0, |f| f.0 * 3.0 * r[2] + 2.0);
        let b = [r[0] - grow, r[1] - grow, r[2] + 2.0 * grow, r[3] + 2.0 * grow];
        if !self.visible(&self.xf.map_or(b, |m| mat_bounds(&m, &b))) {
            return None;
        }
        self.atlas.want = self.wanted(r);
        let (e, (ex, ey)) = self.atlas.image_by_url(url, images)?;
        let a = self.atlas.size as f32;
        let r = [r[0] - ex * r[2], r[1] - ey * r[3], r[2] * (1.0 + 2.0 * ex), r[3] * (1.0 + 2.0 * ey)];
        Some((r, [e.x as f32 / a, e.y as f32 / a, (e.x + e.w) as f32 / a, (e.y + e.h) as f32 / a]))
    }

    /// One quad per pair of colour stops. `s` scales CSS pixels.
    fn gradient(&mut self, r: [f32; 4], shape: GradShape, stops: &[(Color, f32)], radii: [f32; 4], blur: f32, s: f32) {
        // Centres are relative to the middle of the quad.
        let at = |cx: f32, cy: f32| {
            let (x, y) = (cx * s - r[2] / 2.0, cy * s - r[3] / 2.0);
            [x, y, x, y]
        };
        let (mode, uv, e) = match shape {
            GradShape::Linear(deg) => {
                let (sn, cs) = deg.to_radians().sin_cos();
                (MODE_GRADIENT, [0.0; 4], [sn, -cs])
            }
            GradShape::Radial { cx, cy, rx, ry } => (MODE_RADIAL, at(cx, cy), [rx * s, ry * s]),
            GradShape::Conic { cx, cy, from } => (MODE_CONIC, at(cx, cy), [(from / 360.0).rem_euclid(1.0), 0.0]),
        };
        let g = 2.0 * blur;
        let rect = [r[0] - g, r[1] - g, r[2] + 2.0 * g, r[3] + 2.0 * g];
        let n = stops.len();
        for i in 0..n.saturating_sub(1) {
            let ((c0, p0), (c1, p1)) = (stops[i], stops[i + 1]);
            let t0 = if i == 0 { -1.0 } else { p0 };
            let t1 = if i + 2 == n { 2.0 } else { p1 };
            if t1 <= t0 || (c0.a == 0 && c1.a == 0) {
                continue;
            }
            self.push(Instance {
                rect,
                uv,
                color: col(c0),
                color2: col(c1),
                radii,
                params: [mode, p0, t0, t1],
                extra: [e[0], e[1], blur, p1.max(p0 + 0.0001)],
                ..Default::default()
            });
        }
    }

    /// Draw a text run in device pixels (UI chrome). Returns the advance.
    pub fn text(&mut self, fonts: &mut FontContext, face: u16, size: f32, x: f32, baseline: f32, color: Color, text: &str) -> f32 {
        let mut glyphs = Vec::new();
        let w = fonts.shape(face, size, text, &mut glyphs);
        let item = DisplayItem::Glyphs {
            x,
            y: baseline,
            size,
            color,
            glyphs: glyphs.into(),
            synthetic_bold: false,
            synthetic_italic: false,
            blur: 0.0,
            fill: None,
        };
        let full = Rect::new(0.0, 0.0, self.frame.width as f32, self.frame.height as f32);
        let p = Placement { origin: (0.0, 0.0), clip: full, scroll_y: 0.0, scale: 1.0 };
        let c = self.current_clip();
        let p = Placement { clip: Rect::new(c[0], c[1], c[2], c[3]), ..p };
        let imgs: HashMap<String, Arc<RgbaImage>> = HashMap::new();
        self.draw_list(std::slice::from_ref(&item), p, fonts, &imgs);
        w
    }

    pub fn push_clip_rect(&mut self, r: Rect) {
        self.push_clip([r.x, r.y, r.w, r.h]);
    }

    pub fn pop_clip_rect(&mut self) {
        self.pop_clip();
    }
}

/// A GPU (or CPU) backend that can present frames.
pub trait Renderer {
    fn name(&self) -> &'static str;
    fn resize(&mut self, width: u32, height: u32);
    /// Draw `frame`, uploading the dirty part of `atlas` first.
    fn render(&mut self, frame: &Frame, atlas: &mut Atlas) -> Result<(), String>;
}

#[cfg(test)]
mod atlas_tests {
    use super::*;

    #[test]
    fn many_large_pictures_get_smaller_rather_than_lost() {
        let img = RgbaImage { width: 900, height: 900, natural: (900.0, 900.0), pixels: vec![9; 900 * 900 * 4] };
        let urls: Vec<Arc<str>> = (0..9).map(|i| Arc::from(format!("https://x/{i}.png"))).collect();
        let mut a = Atlas::new(2048);
        let mut draw = |a: &mut Atlas| {
            a.overflowed = false;
            a.want = 900;
            urls.iter().filter(|u| a.image(u, &img).is_some()).count()
        };
        assert!(draw(&mut a) < 9);
        // As often as the browser tries for one frame.
        for _ in 0..4 {
            if !a.overflowed {
                break;
            }
            a.clear();
            draw(&mut a);
        }
        assert!(!a.overflowed);
        assert_eq!(draw(&mut a), 9);
    }
}
