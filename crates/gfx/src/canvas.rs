// SPDX-License-Identifier: AGPL-3.0-or-later
//! The raster behind `<canvas>` 2D contexts. Scripts keep the drawing state
//! and build paths in canvas pixels; this draws them.

use std::rc::Rc;

use resvg::tiny_skia::{
    BlendMode, Color, FillRule, FilterQuality, GradientStop, LineCap, LineJoin, LinearGradient, Mask, Paint, Path, PathBuilder, PathSegment, Pattern, Pixmap,
    PixmapPaint, Point, RadialGradient, Rect, Shader, SpreadMode, Stroke, StrokeDash, Transform,
};

pub use resvg::tiny_skia::Pixmap as CanvasImage;

/// Longest canvas side, and most pixels, that get a raster.
pub const MAX_SIDE: u32 = 8192;
pub const MAX_AREA: u64 = 16 << 20;

/// What to fill or stroke with.
pub enum Style {
    Solid([f32; 4]),
    /// x0, y0, x1, y1
    Linear([f32; 4], Vec<(f32, [f32; 4])>),
    /// x0, y0, r0, x1, y1, r1
    Radial([f32; 6], Vec<(f32, [f32; 4])>),
    /// angle (radians), x, y
    Conic([f32; 3], Vec<(f32, [f32; 4])>),
    Pattern(Rc<Pixmap>, [f32; 6]),
}

impl Style {
    /// From the numbers scripts pass: a kind, geometry, then stops of five
    /// numbers each. Patterns are resolved by the caller.
    pub fn from_numbers(v: &[f32]) -> Option<Style> {
        let stops = |v: &[f32]| -> Vec<(f32, [f32; 4])> { v.chunks_exact(5).map(|c| (c[0].clamp(0.0, 1.0), [c[1], c[2], c[3], c[4]])).collect() };
        match *v.first()? as i32 {
            0 => Some(Style::Solid(v.get(1..5)?.try_into().ok()?)),
            1 => Some(Style::Linear(v.get(1..5)?.try_into().ok()?, stops(&v[5..]))),
            2 => Some(Style::Radial(v.get(1..7)?.try_into().ok()?, stops(&v[7..]))),
            3 => Some(Style::Conic(v.get(1..4)?.try_into().ok()?, stops(&v[4..]))),
            _ => None,
        }
    }
}

/// The rest of the drawing state.
#[derive(Clone)]
pub struct State {
    pub alpha: f32,
    pub blend: BlendMode,
    pub ctm: Transform,
    pub stroke: Stroke,
    pub shadow: Option<Shadow>,
    pub smooth: bool,
}

#[derive(Clone, Copy)]
pub struct Shadow {
    pub color: [f32; 4],
    pub dx: f32,
    pub dy: f32,
    pub blur: f32,
}

/// `globalCompositeOperation` names, in the order scripts number them.
const BLENDS: [BlendMode; 27] = [
    BlendMode::SourceOver, BlendMode::SourceIn, BlendMode::SourceOut, BlendMode::SourceAtop, BlendMode::DestinationOver, BlendMode::DestinationIn,
    BlendMode::DestinationOut, BlendMode::DestinationAtop, BlendMode::Plus, BlendMode::Source, BlendMode::Xor, BlendMode::Multiply,
    BlendMode::Screen, BlendMode::Overlay, BlendMode::Darken, BlendMode::Lighten, BlendMode::ColorDodge, BlendMode::ColorBurn,
    BlendMode::HardLight, BlendMode::SoftLight, BlendMode::Difference, BlendMode::Exclusion, BlendMode::Hue, BlendMode::Saturation,
    BlendMode::Color, BlendMode::Luminosity, BlendMode::Clear,
];

impl State {
    /// alpha, blend, a b c d e f, line width, cap, join, miter limit,
    /// shadow (blur, dx, dy, r g b a), smoothing, dash offset, dashes...
    pub fn from_numbers(v: &[f32]) -> Option<State> {
        if v.len() < 21 {
            return None;
        }
        let shadow = Shadow { blur: v[12], dx: v[13], dy: v[14], color: [v[15], v[16], v[17], v[18]] };
        let shows = shadow.color[3] > 0.0 && (shadow.blur > 0.0 || shadow.dx != 0.0 || shadow.dy != 0.0);
        Some(State {
            alpha: v[0].clamp(0.0, 1.0),
            blend: *BLENDS.get(v[1] as usize)?,
            ctm: Transform::from_row(v[2], v[3], v[4], v[5], v[6], v[7]),
            stroke: Stroke {
                width: v[8],
                line_cap: [LineCap::Butt, LineCap::Round, LineCap::Square][(v[9] as usize).min(2)],
                line_join: [LineJoin::Miter, LineJoin::Round, LineJoin::Bevel][(v[10] as usize).min(2)],
                miter_limit: v[11],
                dash: if v.len() > 21 { StrokeDash::new(v[21..].to_vec(), v[20]) } else { None },
            },
            shadow: shows.then_some(shadow),
            smooth: v[19] > 0.5,
        })
    }
}

/// A path from numbers: 0 x y (move), 1 x y (line), 2 (quad), 3 (cubic),
/// 4 (close).
pub fn path_from_numbers(v: &[f32]) -> Option<Path> {
    let mut p = PathBuilder::new();
    let mut i = 0;
    while i < v.len() {
        let n = match v[i] as i32 {
            0 | 1 => 2,
            2 => 4,
            3 => 6,
            _ => 0,
        };
        let a = v.get(i + 1..i + 1 + n)?;
        if a.iter().any(|x| !x.is_finite() || x.abs() > 1e7) {
            return None;
        }
        match v[i] as i32 {
            0 => p.move_to(a[0], a[1]),
            1 => p.line_to(a[0], a[1]),
            2 => p.quad_to(a[0], a[1], a[2], a[3]),
            3 => p.cubic_to(a[0], a[1], a[2], a[3], a[4], a[5]),
            _ => p.close(),
        }
        i += 1 + n;
    }
    p.finish()
}

fn color([r, g, b, a]: [f32; 4], alpha: f32) -> Color {
    let f = |v: f32| if v.is_finite() { v.clamp(0.0, 1.0) } else { 0.0 };
    Color::from_rgba(f(r), f(g), f(b), f(a * alpha)).unwrap_or(Color::TRANSPARENT)
}

/// A conic gradient has no shader of its own: it is drawn into an image.
fn conic(w: u32, h: u32, [start, x, y]: [f32; 3], stops: &[(f32, [f32; 4])], alpha: f32, tf: Transform) -> Option<Pixmap> {
    let mut p = Pixmap::new(w, h)?;
    let inv = tf.invert()?;
    for (i, px) in p.pixels_mut().iter_mut().enumerate() {
        let mut pt = Point::from_xy((i as u32 % w) as f32 + 0.5, (i as u32 / w) as f32 + 0.5);
        inv.map_point(&mut pt);
        let t = ((pt.y - y).atan2(pt.x - x) - start).rem_euclid(std::f32::consts::TAU) / std::f32::consts::TAU;
        let k = stops.iter().position(|s| s.0 > t).unwrap_or(stops.len());
        let c = match (k.checked_sub(1).map(|k| stops[k]), stops.get(k)) {
            (Some(a), Some(b)) => {
                let f = (t - a.0) / (b.0 - a.0).max(1e-6);
                std::array::from_fn(|i| a.1[i] + (b.1[i] - a.1[i]) * f)
            }
            (Some(a), None) => a.1,
            (None, Some(b)) => b.1,
            (None, None) => return None,
        };
        *px = color(c, alpha).premultiply().to_color_u8();
    }
    Some(p)
}

/// Run `f` with a paint for `style` drawn under `tf`.
fn with_paint(style: &Style, alpha: f32, blend: BlendMode, tf: Transform, size: (u32, u32), f: &mut dyn FnMut(&Paint)) {
    let stops = |s: &[(f32, [f32; 4])]| -> Vec<GradientStop> {
        let mut v: Vec<_> = s.to_vec();
        v.sort_by(|a, b| a.0.total_cmp(&b.0));
        v.into_iter().map(|(p, c)| GradientStop::new(p, color(c, alpha))).collect()
    };
    let sorted = |s: &[(f32, [f32; 4])]| {
        let mut v = s.to_vec();
        v.sort_by(|a, b| a.0.total_cmp(&b.0));
        v
    };
    let mut image = None;
    let shader = match style {
        Style::Solid(c) => Some(Shader::SolidColor(color(*c, alpha))),
        Style::Linear([x0, y0, x1, y1], s) => LinearGradient::new(Point::from_xy(*x0, *y0), Point::from_xy(*x1, *y1), stops(s), SpreadMode::Pad, tf),
        Style::Radial([x0, y0, r0, x1, y1, r1], s) => {
            // One circle is a point here: a start radius moves the stops.
            let swap = r0 > r1;
            let (a, b) = if swap { ((*x1, *y1, *r1), (*x0, *y0, *r0)) } else { ((*x0, *y0, *r0), (*x1, *y1, *r1)) };
            let k = a.2 / b.2.max(1e-6);
            let s: Vec<_> = sorted(s).into_iter().map(|(p, c)| (k + (if swap { 1.0 - p } else { p }) * (1.0 - k), c)).collect();
            RadialGradient::new(Point::from_xy(a.0, a.1), Point::from_xy(b.0, b.1), b.2, stops(&s), SpreadMode::Pad, tf)
        }
        Style::Conic(g, s) => {
            image = conic(size.0, size.1, *g, &sorted(s), alpha, tf);
            None
        }
        Style::Pattern(p, m) => {
            let m = Transform::from_row(m[0], m[1], m[2], m[3], m[4], m[5]);
            Some(Pattern::new(p.as_ref().as_ref(), SpreadMode::Repeat, FilterQuality::Bilinear, alpha, tf.pre_concat(m)))
        }
    };
    let shader = match (&image, shader) {
        (Some(p), _) => Pattern::new(p.as_ref(), SpreadMode::Pad, FilterQuality::Nearest, 1.0, Transform::identity()),
        (None, Some(s)) => s,
        _ => return,
    };
    f(&Paint { shader, blend_mode: blend, anti_alias: true, force_hq_pipeline: false });
}

/// The rectangle a path is, if it is an upright one.
fn as_rect(path: &Path) -> Option<Rect> {
    let p = path.points();
    if p.len() != 4 || path.segments().take(4).skip(1).any(|v| !matches!(v, PathSegment::LineTo(_))) {
        return None;
    }
    let across = p[0].y == p[1].y && p[1].x == p[2].x && p[2].y == p[3].y && p[3].x == p[0].x;
    let down = p[0].x == p[1].x && p[1].y == p[2].y && p[2].x == p[3].x && p[3].y == p[0].y;
    (across || down).then(|| path.bounds())
}

/// Draw the pixels of `img`, placed at `off`, over the rectangle `at`
/// (left, top, right, bottom), which the image covers.
fn copy_over(pix: &mut Pixmap, img: &Pixmap, at: [i32; 4], off: [i32; 2]) {
    let (w, iw) = (pix.width() as i32, img.width() as i32);
    let (x0, y0, x1, y1) = (at[0].max(0), at[1].max(0), at[2].min(w), at[3].min(pix.height() as i32));
    if x0 >= x1 {
        return;
    }
    let (to, from) = (pix.data_mut(), img.data());
    for y in y0..y1 {
        let d = &mut to[((y * w + x0) * 4) as usize..((y * w + x1) * 4) as usize];
        let i = ((y - off[1]) * iw + x0 - off[0]) * 4;
        let s = &from[i as usize..][..d.len()];
        // Four pixels at a time, in 16-bit steps compilers have SIMD for.
        let over = |d: &mut [u8], s: &[u8]| {
            let mut k = [0u16; 16];
            for i in 0..16 {
                k[i] = 255 - s[i | 3] as u16;
            }
            for i in 0..16 {
                let v = d[i] as u16 * k[i] + 128;
                d[i] = s[i].wrapping_add((v.wrapping_add(v >> 8) >> 8) as u8);
            }
        };
        let (mut to, mut from) = (d.chunks_exact_mut(16), s.chunks_exact(16));
        for (d, s) in (&mut to).zip(&mut from) {
            let (d, s): (&mut [u8; 16], &[u8; 16]) = (d.try_into().unwrap(), s.try_into().unwrap());
            over(d, s);
        }
        let (d, s) = (to.into_remainder(), from.remainder());
        let (mut a, mut b) = ([0; 16], [0; 16]);
        a[..d.len()].copy_from_slice(d);
        b[..s.len()].copy_from_slice(s);
        over(&mut a, &b);
        d.copy_from_slice(&a[..d.len()]);
    }
}

pub struct Canvas {
    pix: Pixmap,
    clip: Option<Rc<Mask>>,
    saved: Vec<Option<Rc<Mask>>>,
    /// Drawn on since [`Canvas::snapshot`].
    pub dirty: bool,
}

impl Canvas {
    pub fn new(w: u32, h: u32) -> Option<Canvas> {
        if w == 0 || h == 0 || w > MAX_SIDE || h > MAX_SIDE || w as u64 * h as u64 > MAX_AREA {
            return None;
        }
        Some(Canvas { pix: Pixmap::new(w, h)?, clip: None, saved: Vec::new(), dirty: true })
    }

    pub fn size(&self) -> (u32, u32) {
        (self.pix.width(), self.pix.height())
    }

    pub fn image(&self) -> &Pixmap {
        &self.pix
    }

    pub fn save(&mut self) {
        if self.saved.len() < 4096 {
            self.saved.push(self.clip.clone());
        }
    }

    pub fn restore(&mut self) {
        if let Some(c) = self.saved.pop() {
            self.clip = c;
        }
    }

    pub fn clip(&mut self, path: Option<&Path>, even_odd: bool) {
        let rule = if even_odd { FillRule::EvenOdd } else { FillRule::Winding };
        let mut m = match &self.clip {
            Some(c) => (**c).clone(),
            None => match Mask::new(self.pix.width(), self.pix.height()) {
                Some(m) => m,
                None => return,
            },
        };
        match (path, self.clip.is_some()) {
            (Some(p), true) => m.intersect_path(p, rule, true, Transform::identity()),
            (Some(p), false) => m.fill_path(p, rule, true, Transform::identity()),
            // An empty path clips everything away.
            (None, _) => m.clear(),
        }
        self.clip = Some(Rc::new(m));
    }

    /// Draw a shape with bounds `b`, and its shadow below it.
    fn shape(&mut self, b: Option<Rect>, st: &State, draw: &mut dyn FnMut(&mut Pixmap, Transform, Option<&Mask>, BlendMode)) {
        self.dirty = true;
        if st.blend == BlendMode::Source {
            // `copy` also clears what the shape does not cover.
            if self.clip.is_none() {
                self.pix.fill(Color::TRANSPARENT);
            }
        }
        if let (Some(s), Some(b)) = (st.shadow, b) {
            let sigma = s.blur / 2.0;
            let pad = (sigma * 3.0).ceil() + 1.0;
            // Only the part whose shadow can be on the canvas.
            let (cw, ch) = (self.pix.width() as f32, self.pix.height() as f32);
            let x0 = (b.left() - pad).max(-pad - s.dx).floor();
            let y0 = (b.top() - pad).max(-pad - s.dy).floor();
            let (w, h) = ((b.right() + pad).min(cw + pad - s.dx) - x0, (b.bottom() + pad).min(ch + pad - s.dy) - y0);
            if w >= 1.0 && h >= 1.0 {
                if let Some(mut t) = Pixmap::new(w.ceil() as u32, h.ceil() as u32) {
                    draw(&mut t, Transform::from_translate(-x0, -y0), None, BlendMode::SourceOver);
                    let (tw, th) = (t.width() as usize, t.height() as usize);
                    let mut a: Vec<u8> = t.pixels().iter().map(|p| p.alpha()).collect();
                    if sigma > 0.0 {
                        crate::blur_channels(&mut a, tw, th, 1, sigma);
                    }
                    for (p, a) in t.pixels_mut().iter_mut().zip(a) {
                        *p = color(s.color, a as f32 / 255.0).premultiply().to_color_u8();
                    }
                    let paint = PixmapPaint { opacity: 1.0, blend_mode: st.blend, quality: FilterQuality::Bilinear };
                    self.pix.draw_pixmap(0, 0, t.as_ref(), &paint, Transform::from_translate(x0 + s.dx, y0 + s.dy), self.clip.as_deref());
                }
            }
        }
        draw(&mut self.pix, Transform::identity(), self.clip.as_deref(), st.blend);
    }

    pub fn fill(&mut self, path: &Path, even_odd: bool, style: &Style, st: &State) {
        let rule = if even_odd { FillRule::EvenOdd } else { FillRule::Winding };
        self.shape(Some(path.bounds()), st, &mut |pix, tf, clip, blend| {
            let size = (pix.width(), pix.height());
            with_paint(style, st.alpha, blend, tf.pre_concat(st.ctm), size, &mut |paint| {
                if let Some(r) = as_rect(path) {
                    if let Some(r) = r.transform(tf) {
                        pix.fill_rect(r, paint, Transform::identity(), clip);
                    }
                    return;
                }
                let Some(p) = path.clone().transform(tf) else { return };
                pix.fill_path(&p, paint, rule, Transform::identity(), clip);
            });
        });
    }

    pub fn stroke(&mut self, path: &Path, style: &Style, st: &State) {
        // The pen is in user space: take the path there.
        let Some(user) = st.ctm.invert().and_then(|i| path.clone().transform(i)) else { return };
        let grow = st.stroke.width * st.stroke.miter_limit.clamp(1.0, 10.0) * st.ctm.sx.hypot(st.ctm.ky).max(st.ctm.kx.hypot(st.ctm.sy));
        let bounds = path.bounds().outset(grow.max(0.01), grow.max(0.01));
        self.shape(bounds, st, &mut |pix, tf, clip, blend| {
            let size = (pix.width(), pix.height());
            let tf = tf.pre_concat(st.ctm);
            // The paint's own transform is applied together with the path's.
            let conic = matches!(style, Style::Conic(..));
            with_paint(style, st.alpha, blend, if conic { tf } else { Transform::identity() }, size, &mut |paint| {
                pix.stroke_path(&user, paint, &st.stroke, tf, clip);
            });
        });
    }

    /// Draw the part `s` (x, y, w, h) of an image into `d`, in user space.
    pub fn draw(&mut self, img: &Pixmap, s: [f32; 4], d: [f32; 4], st: &State) {
        let Some(rect) = Rect::from_xywh(d[0].min(d[0] + d[2]), d[1].min(d[1] + d[3]), d[2].abs(), d[3].abs()) else { return };
        if s[2] == 0.0 || s[3] == 0.0 {
            return;
        }
        let path = PathBuilder::from_rect(rect);
        let bounds = path.clone().transform(st.ctm).map(|p| p.bounds());
        let (kx, ky) = (d[2] / s[2], d[3] / s[3]);
        let m = Transform::from_row(kx, 0.0, 0.0, ky, d[0] - s[0] * kx, d[1] - s[1] * ky);
        self.shape(bounds, st, &mut |pix, tf, clip, blend| {
            let all = tf.pre_concat(st.ctm);
            // Unscaled images on whole pixels are copied.
            let whole = |v: f32| (v - v.round()).abs() < 1e-3;
            let to = all.pre_concat(m);
            if all.kx == 0.0 && all.ky == 0.0 && (to.sx - 1.0).abs() < 1e-5 && (to.sy - 1.0).abs() < 1e-5 && whole(to.tx) && whole(to.ty) {
                if let Some(r) = rect.transform(all).filter(|r| [r.left(), r.top(), r.right(), r.bottom()].into_iter().all(whole)) {
                    let at = [r.left(), r.top(), r.right(), r.bottom()].map(|v| v.round() as i32);
                    let off = [to.tx.round() as i32, to.ty.round() as i32];
                    let inside = at[0] >= off[0] && at[1] >= off[1] && at[2] <= off[0] + img.width() as i32 && at[3] <= off[1] + img.height() as i32;
                    if inside && clip.is_none() && blend == BlendMode::SourceOver && st.alpha == 1.0 {
                        return copy_over(pix, img, at, off);
                    }
                    let paint = Paint { shader: Pattern::new(img.as_ref(), SpreadMode::Pad, FilterQuality::Nearest, st.alpha, Transform::from_translate(off[0] as f32, off[1] as f32)), blend_mode: blend, anti_alias: false, force_hq_pipeline: false };
                    return pix.fill_rect(r, &paint, Transform::identity(), clip);
                }
            }
            let q = if st.smooth { FilterQuality::Bilinear } else { FilterQuality::Nearest };
            let paint = Paint { shader: Pattern::new(img.as_ref(), SpreadMode::Pad, q, st.alpha, m), blend_mode: blend, anti_alias: true, force_hq_pipeline: false };
            pix.fill_path(&path, &paint, FillRule::Winding, all, clip);
        });
    }

    /// Straight-alpha pixels of a rectangle (transparent outside).
    pub fn get(&self, x: i32, y: i32, w: u32, h: u32) -> Vec<u8> {
        let (cw, ch) = (self.pix.width() as i32, self.pix.height() as i32);
        let mut out = vec![0; w as usize * h as usize * 4];
        for (row, o) in out.chunks_exact_mut((w as usize * 4).max(1)).enumerate() {
            let sy = y + row as i32;
            if !(0..ch).contains(&sy) {
                continue;
            }
            for (col, o) in o.chunks_exact_mut(4).enumerate() {
                let sx = x + col as i32;
                if (0..cw).contains(&sx) {
                    let c = self.pix.pixels()[(sy * cw + sx) as usize].demultiply();
                    o.copy_from_slice(&[c.red(), c.green(), c.blue(), c.alpha()]);
                }
            }
        }
        out
    }

    /// Replace pixels, ignoring clips and blending.
    pub fn put(&mut self, data: &[u8], w: u32, h: u32, x: i32, y: i32, part: [i32; 4]) {
        self.dirty = true;
        let (cw, ch) = (self.pix.width() as i32, self.pix.height() as i32);
        let px = self.pix.pixels_mut();
        for sy in part[1].max(0)..(part[1] + part[3]).min(h as i32) {
            for sx in part[0].max(0)..(part[0] + part[2]).min(w as i32) {
                let (dx, dy) = (x + sx, y + sy);
                let i = (sy as usize * w as usize + sx as usize) * 4;
                if !(0..cw).contains(&dx) || !(0..ch).contains(&dy) || i + 4 > data.len() {
                    continue;
                }
                px[(dy * cw + dx) as usize] = resvg::tiny_skia::ColorU8::from_rgba(data[i], data[i + 1], data[i + 2], data[i + 3]).premultiply();
            }
        }
    }

    /// The canvas as an image for the page, or None if nothing changed.
    pub fn snapshot(&mut self) -> Option<crate::RgbaImage> {
        if !std::mem::take(&mut self.dirty) {
            return None;
        }
        let (w, h) = self.size();
        Some(crate::RgbaImage { width: w, height: h, natural: (w as f32, h as f32), pixels: straight(&self.pix) })
    }

    pub fn png(&self) -> Vec<u8> {
        self.pix.encode_png().unwrap_or_default()
    }
}

/// Straight-alpha bytes of a premultiplied image.
fn straight(p: &Pixmap) -> Vec<u8> {
    let mut v = p.data().to_vec();
    for px in v.chunks_exact_mut(4) {
        let a = px[3] as u32;
        if a != 0 && a != 255 {
            for c in &mut px[..3] {
                *c = ((*c as u32 * 255 + a / 2) / a).min(255) as u8;
            }
        }
    }
    v
}

/// A decoded image as a drawing source.
pub fn to_canvas_image(img: &crate::RgbaImage) -> Option<Pixmap> {
    let mut p = Pixmap::new(img.width, img.height)?;
    for (d, s) in p.pixels_mut().iter_mut().zip(img.pixels.chunks_exact(4)) {
        *d = resvg::tiny_skia::ColorU8::from_rgba(s[0], s[1], s[2], s[3]).premultiply();
    }
    Some(p)
}

/// Half-size copy, for drawing images much smaller than they are.
pub fn halve(p: &Pixmap) -> Option<Pixmap> {
    let (w, h) = ((p.width() / 2).max(1), (p.height() / 2).max(1));
    let mut o = Pixmap::new(w, h)?;
    let (sw, src) = (p.width() as usize, p.data());
    let sh = p.height() as usize;
    for (i, d) in o.data_mut().chunks_exact_mut(4).enumerate() {
        let (x, y) = (i % w as usize * 2, i / w as usize * 2);
        for (c, d) in d.iter_mut().enumerate() {
            let at = |x: usize, y: usize| src[(y.min(sh - 1) * sw + x.min(sw - 1)) * 4 + c] as u32;
            *d = ((at(x, y) + at(x + 1, y) + at(x, y + 1) + at(x + 1, y + 1) + 2) / 4) as u8;
        }
    }
    Some(o)
}

/// Whether a point is inside a path, or on its stroke.
pub fn hit(path: &Path, even_odd: bool, x: f32, y: f32, stroke: Option<&State>) -> bool {
    let Some(mut m) = Pixmap::new(1, 1) else { return false };
    let paint = Paint { anti_alias: false, ..Default::default() };
    let to = Transform::from_translate(0.5 - x, 0.5 - y);
    match stroke {
        None => m.fill_path(path, &paint, if even_odd { FillRule::EvenOdd } else { FillRule::Winding }, to, None),
        Some(st) => {
            let Some(user) = st.ctm.invert().and_then(|i| path.clone().transform(i)) else { return false };
            m.stroke_path(&user, &paint, &st.stroke, to.pre_concat(st.ctm), None);
        }
    }
    m.pixels()[0].alpha() > 0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state() -> Vec<f32> {
        let mut v = vec![1.0, 0.0, 1.0, 0.0, 0.0, 1.0, 0.0, 0.0, 2.0, 0.0, 0.0, 10.0];
        v.extend([0.0; 7]);
        v.extend([1.0, 0.0]);
        v
    }
    fn square(x: f32, y: f32, s: f32) -> Path {
        path_from_numbers(&[0.0, x, y, 1.0, x + s, y, 1.0, x + s, y + s, 1.0, x, y + s, 4.0]).unwrap()
    }
    const RED: Style = Style::Solid([1.0, 0.0, 0.0, 1.0]);

    #[test]
    fn fills_clips_and_restores() {
        let mut c = Canvas::new(20, 20).unwrap();
        let st = State::from_numbers(&state()).unwrap();
        c.save();
        c.clip(Some(&square(0.0, 0.0, 5.0)), false);
        c.fill(&square(0.0, 0.0, 20.0), false, &RED, &st);
        assert_eq!(c.get(2, 2, 1, 1), [255, 0, 0, 255]);
        assert_eq!(c.get(10, 10, 1, 1), [0, 0, 0, 0]);
        c.restore();
        c.fill(&square(0.0, 0.0, 20.0), false, &RED, &st);
        assert_eq!(c.get(10, 10, 1, 1), [255, 0, 0, 255]);
        assert!(c.snapshot().is_some() && c.snapshot().is_none());
    }

    #[test]
    fn shadows_fall_beside_the_shape() {
        let mut v = state();
        (v[13], v[17], v[18]) = (8.0, 1.0, 1.0);
        let mut c = Canvas::new(20, 20).unwrap();
        c.fill(&square(2.0, 2.0, 5.0), false, &RED, &State::from_numbers(&v).unwrap());
        assert_eq!(c.get(4, 4, 1, 1), [255, 0, 0, 255]);
        assert_eq!(c.get(12, 4, 1, 1), [0, 0, 255, 255]);
    }

    #[test]
    fn radial_gradient_with_inner_radius() {
        let mut c = Canvas::new(40, 40).unwrap();
        let s = Style::from_numbers(&[2.0, 20.0, 20.0, 10.0, 20.0, 20.0, 20.0, 0.0, 1.0, 0.0, 0.0, 1.0, 1.0, 0.0, 0.0, 1.0, 1.0]).unwrap();
        c.fill(&square(0.0, 0.0, 40.0), false, &s, &State::from_numbers(&state()).unwrap());
        assert_eq!(c.get(20, 20, 1, 1), [255, 0, 0, 255]);
        assert!(c.get(39, 20, 1, 1)[2] > 230);
    }

    /// The short ways draw what the general one does.
    #[test]
    fn fast_paths_match() {
        let img = {
            let mut c = Canvas::new(16, 16).unwrap();
            for i in 0..8 {
                let p = square(i as f32 * 2.0, i as f32, 5.0);
                c.fill(&p, false, &Style::Solid([i as f32 / 8.0, 0.5, 1.0 - i as f32 / 8.0, 0.6]), &State::from_numbers(&state()).unwrap());
            }
            c.image().clone()
        };
        for (x, y) in [(3.0, 4.0), (-5.0, 30.0), (30.0, -2.0)] {
            // A turn too small to see takes the general way.
            let draw = |turn: f32| {
                let mut c = Canvas::new(40, 40).unwrap();
                let at = |x, y| {
                    let mut v = state();
                    (v[3], v[4], v[6], v[7]) = (turn, -turn, x, y);
                    State::from_numbers(&v).unwrap()
                };
                c.fill(&square(1.0, 2.0, 30.0), false, &Style::Solid([0.2, 0.7, 0.3, 0.8]), &at(0.0, 0.0));
                c.draw(&img, [0.0, 0.0, 16.0, 16.0], [0.0, 0.0, 16.0, 16.0], &at(x, y));
                c.pix.data().to_vec()
            };
            let off = draw(0.0).iter().zip(draw(1e-7)).map(|(a, b)| a.abs_diff(b)).max().unwrap();
            assert!(off <= 2, "{x} {y}: off by {off}");
        }
        // A square as such, and with a corner a hair away from upright.
        for at in [4.0, 4.25, 4.5, 4.7] {
            let draw = |skew: f32| {
                let mut c = Canvas::new(40, 40).unwrap();
                let p = path_from_numbers(&[0.0, at, at, 1.0, at + 20.0, at + skew, 1.0, at + 20.0, at + 20.0, 1.0, at, at + 20.0, 4.0]).unwrap();
                c.fill(&p, false, &Style::Solid([1.0; 4]), &State::from_numbers(&state()).unwrap());
                c.pix.data().to_vec()
            };
            let (a, b) = (draw(0.0), draw(1e-5));
            let off = a.iter().zip(&b).map(|(a, b)| a.abs_diff(*b)).max().unwrap();
            // The general way counts coverage in quarters.
            assert!(off <= 40, "{at}: off by {off}");
        }
    }

    #[test]
    fn put_get_roundtrip_and_hits() {
        let mut c = Canvas::new(4, 4).unwrap();
        c.put(&[10, 20, 30, 255], 1, 1, 1, 2, [0, 0, 1, 1]);
        assert_eq!(c.get(1, 2, 1, 1), [10, 20, 30, 255]);
        let p = square(1.0, 1.0, 10.0);
        assert!(hit(&p, false, 5.0, 5.0, None) && !hit(&p, false, 15.0, 5.0, None));
        let st = State::from_numbers(&state()).unwrap();
        assert!(hit(&p, false, 1.0, 5.0, Some(&st)) && !hit(&p, false, 5.0, 5.0, Some(&st)));
    }
}
