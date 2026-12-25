// SPDX-License-Identifier: AGPL-3.0-or-later
//! Canvases of a page: their rasters by element, the images and text drawn
//! on them, and what is sent to the screen.

use std::collections::HashMap;
use std::rc::Rc;
use std::sync::{Arc, Weak};

use raccoon_engine::font::{FaceStyle, FontContext, ShapedGlyph};
use raccoon_gfx::canvas::{self, Canvas, CanvasImage, State, Style};
use raccoon_gfx::RgbaImage;

/// Most pixels all canvases of a page may have together (4 bytes each).
const TOTAL_AREA: u64 = 48 << 20;
/// Converted images kept for the next frame.
const MAX_SOURCES: usize = 64;

#[derive(Default)]
pub struct CanvasHost {
    /// A WebGL picture is still on its way (see `WebGl::present`).
    pub waiting: bool,
    /// By element id, or by a number from the page for offscreen ones.
    canvases: HashMap<i64, Entry>,
    /// Decoded images of the page (owned by the window).
    images: HashMap<String, Weak<RgbaImage>>,
    /// Images of other sites that anyone may read.
    pub shared: std::collections::HashSet<String>,
    /// Images converted for drawing: full size and halved versions.
    sources: HashMap<String, Vec<Rc<CanvasImage>>>,
    /// Glyph outlines in ems.
    glyphs: HashMap<(u16, u16), Rc<Vec<f32>>>,
    /// WebGL contexts, by the same numbers as `canvases`.
    #[cfg(feature = "gl")]
    pub gl: HashMap<i64, raccoon_gfx::webgl::WebGl>,
    #[cfg(feature = "webgpu")]
    pub gpu: raccoon_gfx::webgpu::Gpu,
}

/// Most WebGL contexts one page may have.
#[cfg(feature = "gl")]
const MAX_GL: usize = 16;

struct Entry {
    canvas: Canvas,
    /// Shows data the page may not read (images of other sites).
    tainted: bool,
}

/// A `font` value of a context.
pub struct Font {
    pub families: Vec<String>,
    pub style: FaceStyle,
    pub size: f32,
}

/// `italic 600 12px/1.5 "Some Font", serif`
pub fn parse_font(s: &str) -> Option<Font> {
    let mut style = FaceStyle::new(false, false);
    style.weight = 400;
    let mut rest = s.trim();
    loop {
        let end = rest.find(char::is_whitespace)?;
        let (w, r) = (rest[..end].to_ascii_lowercase(), rest[end..].trim_start());
        rest = r;
        match w.as_str() {
            "italic" | "oblique" => style.italic = true,
            "bold" | "bolder" => style.weight = 700,
            "lighter" => style.weight = 300,
            "normal" | "small-caps" => {}
            _ => {
                if let Ok(n) = w.parse::<u16>() {
                    style.weight = n.clamp(1, 1000);
                    continue;
                }
                let n = w.split('/').next()?;
                let unit = n.find(|c: char| c.is_ascii_alphabetic() || c == '%');
                let Some((num, unit)) = unit.map(|i| n.split_at(i)) else { continue };
                let Ok(num) = num.parse::<f32>() else { continue };
                let k = match unit {
                    "pt" => 96.0 / 72.0,
                    "pc" => 16.0,
                    "em" | "rem" => 16.0,
                    "%" => 0.16,
                    "in" => 96.0,
                    "cm" => 96.0 / 2.54,
                    "mm" => 96.0 / 25.4,
                    _ => 1.0,
                };
                style.bold = style.weight >= 600;
                let families = rest.split(',').map(|f| f.trim().trim_matches(['"', '\'']).to_owned()).filter(|f| !f.is_empty()).collect::<Vec<_>>();
                return (num >= 0.0 && !families.is_empty()).then_some(Font { families, style, size: num * k });
            }
        }
    }
}

impl CanvasHost {
    pub fn add_image(&mut self, url: &str, img: &Arc<RgbaImage>, shared: bool) {
        if shared {
            self.shared.insert(url.to_owned());
        } else {
            self.shared.remove(url);
        }
        self.images.retain(|_, w| w.strong_count() > 0);
        self.images.insert(url.to_owned(), Arc::downgrade(img));
        self.sources.remove(url);
    }

    /// Create or resize (and clear) a canvas.
    pub fn size(&mut self, id: i64, w: u32, h: u32) {
        self.canvases.remove(&id);
        let used: u64 = self.canvases.values().map(|e| e.canvas.size()).map(|(w, h)| w as u64 * h as u64).sum();
        if used + w as u64 * h as u64 > TOTAL_AREA {
            return;
        }
        if let Some(canvas) = Canvas::new(w, h) {
            self.canvases.insert(id, Entry { canvas, tainted: false });
        }
    }

    pub fn drop_canvas(&mut self, id: i64) {
        #[cfg(feature = "gl")]
        self.gl.remove(&id);
        self.canvases.remove(&id);
    }

    pub fn get(&mut self, id: i64) -> Option<&mut Canvas> {
        self.canvases.get_mut(&id).map(|e| &mut e.canvas)
    }

    /// Whether scripts may read the canvas.
    pub fn readable(&self, id: i64) -> bool {
        self.canvases.get(&id).map_or(true, |e| !e.tainted)
    }

    pub fn fill(&mut self, id: i64, path: &[f32], even_odd: bool, style: &[f32], st: &[f32]) {
        let (Some(p), Some(style), Some(st)) = (canvas::path_from_numbers(path), self.style(id, style), State::from_numbers(st)) else { return };
        if let Some(c) = self.get(id) {
            c.fill(&p, even_odd, &style, &st);
        }
    }

    pub fn stroke(&mut self, id: i64, path: &[f32], style: &[f32], st: &[f32]) {
        let (Some(p), Some(style), Some(st)) = (canvas::path_from_numbers(path), self.style(id, style), State::from_numbers(st)) else { return };
        if let Some(c) = self.get(id) {
            c.stroke(&p, &style, &st);
        }
    }

    pub fn clip(&mut self, id: i64, path: &[f32], even_odd: bool) {
        let p = canvas::path_from_numbers(path);
        if let Some(c) = self.get(id) {
            c.clip(p.as_ref(), even_odd);
        }
    }

    /// Patterns are `4, source canvas, a b c d e f`; the rest are numbers
    /// only. A pattern's taint moves with it.
    fn style(&mut self, id: i64, v: &[f32]) -> Option<Style> {
        if v.first() != Some(&4.0) {
            return Style::from_numbers(v);
        }
        let e = self.canvases.get(&(v.get(1).copied()? as i64))?;
        let (img, tainted) = (Rc::new(e.canvas.image().clone()), e.tainted);
        self.canvases.get_mut(&id)?.tainted |= tainted;
        Some(Style::Pattern(img, v.get(2..8)?.try_into().ok()?))
    }

    /// Draw from another canvas (`Ok(id)`) or an image of the page
    /// (`Err(url, natural size, readable)`). `r` is sx sy sw sh dx dy dw dh.
    pub fn draw(&mut self, id: i64, src: Result<i64, (String, (f32, f32), bool)>, r: &[f32], st: &[f32]) {
        let (Some(st), Some(mut s), Some(d)) = (State::from_numbers(st), r.get(..4).and_then(|v| <[f32; 4]>::try_from(v).ok()), r.get(4..8).and_then(|v| <[f32; 4]>::try_from(v).ok())) else { return };
        if r.iter().any(|v| !v.is_finite()) {
            return;
        }
        let (img, taint) = match src {
            Ok(from) if from != id => {
                // Taken out while its pixels are read.
                let Some(e) = self.canvases.remove(&from) else { return };
                if let Some(to) = self.canvases.get_mut(&id) {
                    to.tainted |= e.tainted;
                    to.canvas.draw(e.canvas.image(), s, d, &st);
                }
                self.canvases.insert(from, e);
                return;
            }
            Ok(from) => {
                let Some(e) = self.canvases.get(&from) else { return };
                (Rc::new(e.canvas.image().clone()), e.tainted)
            }
            Err((url, natural, readable)) => {
                let Some(levels) = self.source(&url) else { return };
                // The version closest to the drawn size, but not smaller.
                let zoom = st.ctm.sx.hypot(st.ctm.ky).max(st.ctm.kx.hypot(st.ctm.sy));
                let full = levels[0].width() as f32 / natural.0.max(1.0);
                let need = (d[2] / s[2]).abs().max((d[3] / s[3]).abs()) * zoom / full;
                let level = if need > 0.0 && need < 1.0 { (-need.log2()).floor().max(0.0) as usize } else { 0 };
                while levels.len() <= level.min(6) {
                    match canvas::halve(&levels[levels.len() - 1]) {
                        Some(h) => levels.push(Rc::new(h)),
                        None => break,
                    }
                }
                let img = levels[level.min(levels.len() - 1)].clone();
                let (kx, ky) = (img.width() as f32 / natural.0.max(1.0), img.height() as f32 / natural.1.max(1.0));
                s = [s[0] * kx, s[1] * ky, s[2] * kx, s[3] * ky];
                (img, !readable)
            }
        };
        if let Some(e) = self.canvases.get_mut(&id) {
            e.tainted |= taint;
            e.canvas.draw(&img, s, d, &st);
        }
    }

    fn source(&mut self, url: &str) -> Option<&mut Vec<Rc<CanvasImage>>> {
        if !self.sources.contains_key(url) {
            let img = canvas::to_canvas_image(&*self.images.get(url)?.upgrade()?)?;
            if self.sources.len() >= MAX_SOURCES {
                self.sources.clear();
            }
            self.sources.insert(url.to_owned(), vec![Rc::new(img)]);
        }
        self.sources.get_mut(url)
    }

    /// Draw text with its baseline starting at (x, y) in user space.
    /// `squeeze` narrows it to fit a maximum width.
    #[allow(clippy::too_many_arguments)]
    pub fn text(&mut self, fonts: &mut FontContext, id: i64, text: &str, font: &str, x: f32, y: f32, squeeze: f32, outline: bool, style: &[f32], st: &[f32]) {
        let Some(font) = parse_font(font) else { return };
        let Some(state) = State::from_numbers(st) else { return };
        let face = fonts.resolve(&font.families, font.style);
        let mut run: Vec<ShapedGlyph> = Vec::new();
        fonts.shape(face, font.size, text, &mut run);
        let (bold, italic) = (fonts.face(face).synthetic_bold, fonts.face(face).synthetic_italic);
        let m = state.ctm;
        let mut path: Vec<f32> = Vec::new();
        for g in &run {
            let (gx, gy) = (x + g.x * squeeze, y + g.y);
            if fonts.face(g.face).is_color() {
                self.emoji(fonts, id, g, font.size, [gx, gy], squeeze, &state);
                continue;
            }
            let lines = self.glyphs.entry((g.face, g.gid)).or_insert_with(|| Rc::new(fonts.outline(g.face, g.gid))).clone();
            let mut i = 0;
            while i < lines.len() {
                let op = lines[i];
                path.push(op);
                i += 1;
                if op < 2.0 {
                    let (ex, ey) = (lines[i], lines[i + 1]);
                    let ux = gx + (ex + if italic { ey * 0.2 } else { 0.0 }) * font.size * squeeze;
                    let uy = gy - ey * font.size;
                    path.extend([m.sx * ux + m.kx * uy + m.tx, m.ky * ux + m.sy * uy + m.ty]);
                    i += 2;
                }
            }
        }
        if self.glyphs.len() > 4000 {
            self.glyphs.clear();
        }
        if outline {
            self.stroke(id, &path, style, st);
        } else {
            self.fill(id, &path, false, style, st);
            if bold {
                let mut v = st.to_vec();
                v[8] = raccoon_engine::font::faux_bold(font.size);
                v.truncate(21);
                self.stroke(id, &path, style, &v);
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn emoji(&mut self, fonts: &FontContext, id: i64, g: &ShapedGlyph, size: f32, at: [f32; 2], squeeze: f32, st: &State) {
        let key = format!("glyph:{}:{}", g.face, g.gid);
        let Some(c) = fonts.face(g.face).color_glyph(g.gid) else { return };
        if !self.sources.contains_key(&key) {
            let Some(p) = raccoon_gfx::decode_image(&c.png).and_then(|i| canvas::to_canvas_image(&i)) else { return };
            self.sources.insert(key.clone(), vec![Rc::new(p)]);
        }
        let img = self.sources[&key][0].clone();
        let (w, h) = (img.width() as f32, img.height() as f32);
        let k = c.scale * size;
        if let Some(e) = self.canvases.get_mut(&id) {
            e.canvas.draw(&img, [0.0, 0.0, w, h], [at[0] + c.x * size * squeeze, at[1] - c.y * size - h * k, w * k * squeeze, h * k], st);
        }
    }

    /// Canvases drawn on since they were last asked for and got.
    pub fn changed(&mut self, shown: &dyn Fn(i64) -> bool) -> Vec<(i64, RgbaImage)> {
        #[allow(unused_mut)]
        let mut waiting = false;
        #[allow(unused_mut)]
        let mut out: Vec<(i64, RgbaImage)> =
            self.canvases.iter_mut().filter(|(id, e)| **id < OFFSCREEN && e.canvas.dirty && shown(**id)).filter_map(|(id, e)| e.canvas.snapshot().map(|i| (*id, i))).collect();
        #[cfg(feature = "gl")]
        out.extend(self.gl.iter_mut().filter(|(id, _)| **id < OFFSCREEN && shown(**id)).filter_map(|(id, g)| {
            let i = g.present();
            waiting |= g.waiting();
            i.map(|i| (*id, i))
        }));
        #[cfg(feature = "webgpu")]
        for id in self.gpu.canvases() {
            if shown(id) {
                out.extend(self.gpu.present(id).map(|i| (id, i)));
                waiting |= self.gpu.waiting(id);
            }
        }
        self.waiting = waiting;
        out
    }
}

#[cfg(feature = "gl")]
impl CanvasHost {
    /// Create a WebGL context; the error is for the page's developer.
    pub fn gl_new(&mut self, id: i64, w: u32, h: u32, opt: raccoon_gfx::webgl::Options) -> Result<(), String> {
        self.gl.remove(&id);
        if self.gl.len() >= MAX_GL {
            return Err("too many WebGL contexts".into());
        }
        self.gl.insert(id, raccoon_gfx::webgl::WebGl::new(w, h, opt)?);
        Ok(())
    }

    /// Copy a WebGL canvas' pixels to where 2D drawing reads them.
    pub fn gl_copy(&mut self, id: i64) {
        let img = self.gl.get_mut(&id).and_then(|g| g.pixels());
        #[cfg(feature = "webgpu")]
        let img = img.or_else(|| self.gpu.pixels(id));
        let Some(img) = img else { return };
        self.size(id, img.width, img.height);
        if let Some(c) = self.get(id) {
            c.put(&img.pixels, img.width, img.height, 0, 0, [0, 0, img.width as i32, img.height as i32]);
            c.dirty = false;
        }
    }

    /// `w` x `h` straight RGBA pixels of a canvas or an image of the page,
    /// scaled if it was decoded at another size.
    pub fn rgba(&mut self, src: Result<i64, String>, w: u32, h: u32) -> Option<Vec<u8>> {
        let c = match src {
            Ok(id) => self.get(id)?,
            Err(url) => {
                let img = self.images.get(&url)?.upgrade()?;
                if (img.width, img.height) == (w, h) {
                    return Some(img.pixels.clone());
                }
                const TEMP: i64 = -1;
                self.size(TEMP, w, h);
                let r = [0.0, 0.0, w as f32, h as f32, 0.0, 0.0, w as f32, h as f32];
                let st = [1.0, 0.0, 1.0, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 0.0, 0.0, 10.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0];
                self.draw(TEMP, Err((url, (w as f32, h as f32), true)), &r, &st);
                let v = self.get(TEMP).map(|c| c.get(0, 0, w, h));
                self.canvases.remove(&TEMP);
                return v;
            }
        };
        Some(c.get(0, 0, w, h))
    }
}

/// Offscreen canvases are numbered from here.
pub const OFFSCREEN: i64 = 1 << 22;

/// Width, ascent and descent of the text and of the font, and the ink's
/// left and right edges.
/// Width and extents of `text`; those of its ink only if asked for.
pub fn measure(fonts: &mut FontContext, font: &str, text: &str, ink: bool) -> Vec<f64> {
    let Some(f) = parse_font(font) else { return vec![0.0; 7] };
    let face = fonts.resolve(&f.families, f.style);
    let mut run = Vec::new();
    let w = fonts.shape(face, f.size, text, &mut run);
    let m = fonts.line_metrics(face, f.size);
    let mut b = [f32::MAX, f32::MAX, f32::MIN, f32::MIN];
    for g in run.iter().filter(|_| ink) {
        for p in fonts.outline(g.face, g.gid).split(|v| *v == 4.0).flat_map(|c| c.chunks_exact(3)) {
            let (x, y) = (g.x + p[1] * f.size, p[2] * f.size - g.y);
            b = [b[0].min(x), b[1].min(y), b[2].max(x), b[3].max(y)];
        }
    }
    if b[0] > b[2] {
        b = [0.0, 0.0, w, 0.0];
    }
    [w, b[3], -b[1], m.ascent, m.descent, -b[0], b[2]].iter().map(|v| *v as f64).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fonts_parse() {
        let f = parse_font("italic 800 14px/1.2 \"Sniglet\", system-ui").unwrap();
        assert_eq!((f.size, f.style.weight, f.style.italic, f.style.bold), (14.0, 800, true, true));
        assert_eq!(f.families, ["Sniglet", "system-ui"]);
        assert!(parse_font("nonsense").is_none());
    }
}
