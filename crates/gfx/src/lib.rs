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
use raccoon_engine::paint::DisplayItem;
use raccoon_engine::{Color, Rect};

pub mod soft;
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
    /// gradient dir x, dir y, italic skew, unused
    pub extra: [f32; 4],
}

/// A run of instances sharing one scissor rectangle (device pixels).
#[derive(Debug, Clone, Copy)]
pub struct Batch {
    pub scissor: [i32; 4],
    pub start: u32,
    pub count: u32,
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
    let tree = resvg::usvg::Tree::from_data(bytes, svg_options()).ok()?;
    let size = tree.size();
    let (nw, nh) = (size.width(), size.height());
    if !(nw > 0.0 && nh > 0.0) {
        return None;
    }
    let edge = quality::max_image_edge() as f32;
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
}

impl ImageSource for HashMap<String, Arc<RgbaImage>> {
    fn image(&self, url: &str) -> Option<&RgbaImage> {
        self.get(url).map(|a| a.as_ref())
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
}

#[derive(Debug, Clone, Copy)]
struct GlyphEntry {
    x: u32,
    y: u32,
    w: u32,
    h: u32,
    left: f32,
    top: f32,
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
}

/// RGBA atlas holding glyph coverage (as white + alpha) and images.
pub struct Atlas {
    pub size: u32,
    pub pixels: Vec<u8>,
    /// Region modified since the last upload: (x0, y0, x1, y1).
    pub dirty: Option<(u32, u32, u32, u32)>,
    /// Bumped when the atlas is cleared (backends re-upload everything).
    pub generation: u64,
    shelves: Vec<Shelf>,
    glyphs: HashMap<GlyphKey, Option<GlyphEntry>>,
    images: HashMap<Arc<str>, ImageEntry>,
    overflowed: bool,
}

impl Atlas {
    pub fn new(size: u32) -> Atlas {
        Atlas {
            size,
            pixels: vec![0; (size * size * 4) as usize],
            dirty: Some((0, 0, size, size)),
            generation: 1,
            shelves: Vec::new(),
            glyphs: HashMap::new(),
            images: HashMap::new(),
            overflowed: false,
        }
    }

    /// Change the atlas edge (dropping its contents).
    pub fn resize(&mut self, size: u32) {
        if size == self.size {
            return;
        }
        self.size = size;
        self.pixels = vec![0; (size * size * 4) as usize];
        self.pixels.shrink_to_fit();
        self.clear();
    }

    pub fn clear(&mut self) {
        self.pixels.fill(0);
        self.shelves.clear();
        self.glyphs.clear();
        self.images.clear();
        self.dirty = Some((0, 0, self.size, self.size));
        self.generation += 1;
    }

    fn alloc(&mut self, w: u32, h: u32) -> Option<(u32, u32)> {
        let (w, h) = (w + 2, h + 2); // 1px padding against bleeding
        if w > self.size || h > self.size {
            return None;
        }
        let mut best: Option<usize> = None;
        for (i, s) in self.shelves.iter().enumerate() {
            if s.h >= h && s.h <= h + h / 3 + 4 && self.size - s.x >= w {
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
        let y = self.shelves.last().map_or(0, |s| s.y + s.h);
        if y + h > self.size {
            self.overflowed = true;
            return None;
        }
        self.shelves.push(Shelf { y, h, x: w });
        Some((1, y + 1))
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
        let (m, mut cov) = face.font.rasterize_indexed(key.gid, size);
        let mut w = m.width as u32;
        let h = m.height as u32;
        if w == 0 || h == 0 {
            self.glyphs.insert(key, None);
            return None;
        }
        if key.bold {
            // Synthetic bold: dilate horizontally by one pixel.
            let mut out = vec![0u8; ((w + 1) * h) as usize];
            for y in 0..h {
                for x in 0..=w {
                    let a = if x < w { cov[(y * w + x) as usize] } else { 0 };
                    let b = if x > 0 { cov[(y * w + x - 1) as usize] } else { 0 };
                    out[(y * (w + 1) + x) as usize] = a.max(b);
                }
            }
            cov = out;
            w += 1;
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
        let e = GlyphEntry { x: ax, y: ay, w, h, left: m.xmin as f32, top: -(m.ymin as f32 + h as f32) };
        self.glyphs.insert(key, Some(e));
        Some(e)
    }

    /// Replace the pixels of a video frame in place. Frames of one video
    /// keep their size, so they reuse their atlas slot instead of
    /// allocating a new one every frame.
    pub fn update_image(&mut self, url: &str, src: &RgbaImage) {
        let Some(e) = self.images.get(url).copied() else { return };
        if e.w != src.width || e.h != src.height {
            // Size changed: drop the entry; it is re-added on the next draw.
            self.images.remove(url);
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

    fn image(&mut self, url: &Arc<str>, src: &RgbaImage) -> Option<ImageEntry> {
        if let Some(e) = self.images.get(url) {
            return Some(*e);
        }
        // Video frames are sized by the player to fit half the atlas.
        let edge = if url.starts_with(MEDIA_SCHEME) { self.size / 2 } else { quality::atlas_image_edge().min(self.size / 2) };
        let scale = (edge as f32 / src.width.max(src.height) as f32).min(1.0);
        let w = ((src.width as f32 * scale).round() as u32).max(1);
        let h = ((src.height as f32 * scale).round() as u32).max(1);
        let (ax, ay) = self.alloc(w, h)?;
        for y in 0..h {
            for x in 0..w {
                // Box-filter downscale (or plain copy when scale == 1).
                let sx0 = (x as f32 / scale) as u32;
                let sy0 = (y as f32 / scale) as u32;
                let sx1 = (((x + 1) as f32 / scale) as u32).max(sx0 + 1).min(src.width);
                let sy1 = (((y + 1) as f32 / scale) as u32).max(sy0 + 1).min(src.height);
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
        let e = ImageEntry { x: ax, y: ay, w, h };
        self.images.insert(url.clone(), e);
        Some(e)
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

/// Builds a `Frame` from one or more display lists.
pub struct SceneBuilder {
    pub atlas: Atlas,
    pub frame: Frame,
    clip_stack: Vec<[f32; 4]>,
    scale: f32,
    /// Rotation for instances pushed now: (sin, cos - 1, pivot x, pivot y)
    /// in device pixels, carried in `color2` (all zero: none).
    rot: Option<[f32; 4]>,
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
        SceneBuilder { atlas: Atlas::new(ATLAS_SIZE), frame: Frame::default(), clip_stack: Vec::new(), scale: 1.0, rot: None }
    }

    pub fn begin(&mut self, width: u32, height: u32, clear: Color) {
        self.frame.width = width;
        self.frame.height = height;
        self.frame.clear = col(clear);
        self.frame.instances.clear();
        self.frame.batches.clear();
        self.clip_stack.clear();
        self.clip_stack.push([0.0, 0.0, width as f32, height as f32]);
        self.atlas.overflowed = false;
        self.new_batch();
    }

    /// True if the atlas ran out of space this frame; clear it and rebuild.
    pub fn overflowed(&self) -> bool {
        self.atlas.overflowed
    }

    fn current_clip(&self) -> [f32; 4] {
        *self.clip_stack.last().unwrap()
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
                return;
            }
        }
        self.frame.batches.push(Batch { scissor, start, count: 0 });
    }

    fn push_clip(&mut self, r: [f32; 4]) {
        let c = self.current_clip();
        let x0 = r[0].max(c[0]);
        let y0 = r[1].max(c[1]);
        let x1 = (r[0] + r[2]).min(c[0] + c[2]);
        let y1 = (r[1] + r[3]).min(c[1] + c[3]);
        self.clip_stack.push([x0, y0, (x1 - x0).max(0.0), (y1 - y0).max(0.0)]);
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
        match self.rot {
            // Gradients use color2 for their second colour: drawn unrotated.
            Some(r) if inst.params[0] != MODE_GRADIENT => {
                inst.color2 = r;
                // Cull by the rotated quad's bounding circle.
                let [x, y, w, h] = inst.rect;
                let (cx, cy) = (x + w / 2.0, y + h / 2.0);
                let (s, c) = (r[0], r[1] + 1.0);
                let (rx, ry) = (r[2] + c * (cx - r[2]) - s * (cy - r[3]), r[3] + s * (cx - r[2]) + c * (cy - r[3]));
                let rad = (w * w + h * h).sqrt() / 2.0;
                if !self.visible(&[rx - rad, ry - rad, rad * 2.0, rad * 2.0]) {
                    return;
                }
            }
            _ => {
                if !self.visible(&inst.rect) {
                    return;
                }
            }
        }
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
        let saved = self.rot;
        let a = deg.to_radians();
        self.rot = Some([a.sin(), a.cos() - 1.0, cx, cy]);
        self.rect(r, c, radius);
        self.rot = saved;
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
        // Active rotations: (degrees, pivot) in device pixels.
        let mut rots: Vec<(f32, f32, f32)> = Vec::new();
        let saved_rot = self.rot.take();
        let shadows = quality::shadows();
        let gradients = quality::gradients();
        for item in items {
            let dy = if fixed > 0 { 0.0 } else { sticky_dy - p.scroll_y };
            let tr = |r: &Rect| -> [f32; 4] { [p.origin.0 + r.x * s, p.origin.1 + (r.y + dy) * s, r.w * s, r.h * s] };
            match item {
                DisplayItem::Rect { blur, .. } if *blur > 0.0 && !shadows => {}
                DisplayItem::Shadow { .. } if !shadows => {}
                DisplayItem::Gradient { rect, stops, radii, .. } if !gradients => {
                    // One flat quad in the middle color.
                    if let Some(&(c, _)) = stops.get(stops.len() / 2) {
                        self.push(Instance {
                            rect: tr(rect),
                            color: col(c),
                            radii: radii.map(|x| x * s),
                            params: [MODE_SOLID, 0.0, 0.0, 0.0],
                            ..Default::default()
                        });
                    }
                }
                DisplayItem::Rect { rect, color, radii, blur } => {
                    let mut r = tr(rect);
                    // A blurred shape is drawn on a quad grown by 2*blur; the
                    // shader shrinks the SDF back to the real shape.
                    let b = blur * s * 0.5;
                    if b > 0.0 {
                        r = [r[0] - 2.0 * b, r[1] - 2.0 * b, r[2] + 4.0 * b, r[3] + 4.0 * b];
                    }
                    self.push(Instance {
                        rect: r,
                        color: col(*color),
                        radii: radii.map(|x| x * s),
                        params: [MODE_SOLID, b, 0.0, 0.0],
                        ..Default::default()
                    });
                }
                DisplayItem::Shadow { rect, color, radii, blur, hole } => {
                    let mut r = tr(rect);
                    let b = blur * s * 0.5;
                    if b > 0.0 {
                        r = [r[0] - 2.0 * b, r[1] - 2.0 * b, r[2] + 4.0 * b, r[3] + 4.0 * b];
                    }
                    let h = tr(hole);
                    let (hcx, hcy) = (h[0] + h[2] / 2.0, h[1] + h[3] / 2.0);
                    let (qcx, qcy) = (r[0] + r[2] / 2.0, r[1] + r[3] / 2.0);
                    let (hw, hh) = (h[2] / 2.0, h[3] / 2.0);
                    self.push(Instance {
                        rect: r,
                        uv: [hw, hh, hw, hh],
                        color: col(*color),
                        radii: radii.map(|x| x * s),
                        params: [MODE_SOLID, b, 0.0, 0.0],
                        extra: [hcx - qcx, hcy - qcy, 0.0, 1.0],
                        ..Default::default()
                    });
                }
                DisplayItem::Ring { rect, color, radii, width } => {
                    self.push(Instance {
                        rect: tr(rect),
                        color: col(*color),
                        radii: radii.map(|x| x * s),
                        params: [MODE_RING, width * s, 0.0, 0.0],
                        ..Default::default()
                    });
                }
                DisplayItem::Glyphs { x, y, size, color, glyphs, synthetic_bold, synthetic_italic } => {
                    let px = size * s;
                    if px < 1.0 || px > 1000.0 {
                        continue;
                    }
                    let size_q = ((px * 4.0).round() as u32).min(u16::MAX as u32) as u16;
                    let bx = p.origin.0 + x * s;
                    let by = p.origin.1 + (y + dy) * s;
                    // Cull whole runs vertically.
                    let c = self.current_clip();
                    if by + px < c[1] || by - px * 1.5 > c[1] + c[3] {
                        continue;
                    }
                    let skew = if *synthetic_italic { 0.2 } else { 0.0 };
                    for g in glyphs.iter() {
                        let key = GlyphKey { face: g.face, gid: g.gid, size_q, bold: *synthetic_bold };
                        let Some(e) = self.atlas.glyph(fonts, key) else { continue };
                        let gx = (bx + g.x * s + e.left).round();
                        let gy = (by + g.y * s + e.top).round();
                        let a = self.atlas.size as f32;
                        self.push(Instance {
                            rect: [gx, gy, e.w as f32, e.h as f32],
                            uv: [e.x as f32 / a, e.y as f32 / a, (e.x + e.w) as f32 / a, (e.y + e.h) as f32 / a],
                            color: col(*color),
                            params: [MODE_GLYPH, 0.0, 0.0, 0.0],
                            extra: [0.0, 0.0, skew, 0.0],
                            ..Default::default()
                        });
                    }
                }
                DisplayItem::Image { rect, url, radii } => {
                    let r = tr(rect);
                    if !self.visible(&r) {
                        continue;
                    }
                    let Some(src) = images.image(url) else { continue };
                    let Some(e) = self.atlas.image(url, src) else { continue };
                    let a = self.atlas.size as f32;
                    self.push(Instance {
                        rect: r,
                        uv: [e.x as f32 / a, e.y as f32 / a, (e.x + e.w) as f32 / a, (e.y + e.h) as f32 / a],
                        color: [1.0, 1.0, 1.0, 1.0],
                        radii: radii.map(|x| x * s),
                        params: [MODE_IMAGE, 0.0, 0.0, 0.0],
                        ..Default::default()
                    });
                }
                DisplayItem::MaskImage { rect, url, color } => {
                    let r = tr(rect);
                    if !self.visible(&r) {
                        continue;
                    }
                    let Some(src) = images.image(url) else { continue };
                    let Some(e) = self.atlas.image(url, src) else { continue };
                    let a = self.atlas.size as f32;
                    // Glyph mode: the colour times the texture's alpha.
                    self.push(Instance {
                        rect: r,
                        uv: [e.x as f32 / a, e.y as f32 / a, (e.x + e.w) as f32 / a, (e.y + e.h) as f32 / a],
                        color: col(*color),
                        params: [MODE_GLYPH, 0.0, 0.0, 0.0],
                        ..Default::default()
                    });
                }
                DisplayItem::Gradient { rect, angle_deg, stops, radii } => {
                    let r = tr(rect);
                    let a = angle_deg.to_radians();
                    let dir = [a.sin(), -a.cos()];
                    let n = stops.len();
                    for i in 0..n.saturating_sub(1) {
                        let (c0, p0) = stops[i];
                        let (c1, p1) = stops[i + 1];
                        let t0 = if i == 0 { -1.0 } else { p0 };
                        let t1 = if i + 2 == n { 2.0 } else { p1 };
                        self.push(Instance {
                            rect: r,
                            color: col(c0),
                            color2: col(c1),
                            radii: radii.map(|x| x * s),
                            params: [MODE_GRADIENT, p0, t0, t1],
                            extra: [dir[0], dir[1], 0.0, p1.max(p0 + 0.0001)],
                            uv: [0.0; 4],
                        });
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
                DisplayItem::PushRotate { deg, cx, cy } => {
                    // Nested rotations add up about the innermost pivot.
                    let total = rots.last().map_or(0.0, |r| r.0) + deg;
                    let (px, py) = (p.origin.0 + cx * s, p.origin.1 + (cy + dy) * s);
                    rots.push((total, px, py));
                    let a = total.to_radians();
                    self.rot = Some([a.sin(), a.cos() - 1.0, px, py]);
                }
                DisplayItem::PopRotate => {
                    rots.pop();
                    self.rot = rots.last().map(|&(d, px, py)| {
                        let a = d.to_radians();
                        [a.sin(), a.cos() - 1.0, px, py]
                    });
                }
            }
        }
        self.rot = saved_rot;
        while self.clip_stack.len() >= base_depth {
            self.pop_clip();
            if self.clip_stack.len() == 1 {
                break;
            }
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
