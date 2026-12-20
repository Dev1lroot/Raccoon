// SPDX-License-Identifier: AGPL-3.0-or-later
//! Display list generation (CSS 2.1 Appendix E painting order, simplified).

use std::sync::Arc;

use crate::font::{FaceId, ShapedGlyph};
use crate::layout::*;
use crate::style::*;
use crate::values::Color;

#[derive(Debug, Clone)]
pub enum DisplayItem {
    /// A filled (optionally rounded) rectangle. `blur` softens the edge (shadows).
    Rect { rect: Rect, color: Color, radii: [f32; 4], blur: f32 },
    /// An outer box-shadow: a blurred rounded rect with `hole` (the element's
    /// border box) cut out.
    Shadow { rect: Rect, color: Color, radii: [f32; 4], blur: f32, hole: Rect },
    /// A uniform rounded border ring.
    Ring { rect: Rect, color: Color, radii: [f32; 4], width: f32 },
    Glyphs { x: f32, y: f32, size: f32, color: Color, glyphs: Arc<[ShapedGlyph]>, synthetic_bold: bool, synthetic_italic: bool },
    Image { rect: Rect, url: Arc<str>, radii: [f32; 4] },
    /// `color` shaped by the alpha of image `url` (CSS mask-image icons).
    MaskImage { rect: Rect, url: Arc<str>, color: Color },
    Gradient { rect: Rect, angle_deg: f32, stops: Arc<[(Color, f32)]>, radii: [f32; 4] },
    PushClip(Rect),
    PopClip,
    /// Items until `EndFixed` do not scroll.
    BeginFixed,
    EndFixed,
    /// Items until `EndSticky` move by the sticky shift for the current
    /// page scroll (position: sticky against the viewport).
    BeginSticky(crate::layout::Sticky),
    EndSticky,
    /// Items until `PopRotate` are turned `deg` clockwise about (cx, cy).
    PushRotate { deg: f32, cx: f32, cy: f32 },
    PopRotate,
}

#[derive(Debug, Clone, Default)]
pub struct DisplayList {
    pub items: Vec<DisplayItem>,
    pub background: Color,
}

/// Selected text to highlight: frag address → (x0, x1, background, text colour).
pub type SelPaint = std::collections::HashMap<usize, (f32, f32, Color, Option<Color>)>;

struct Painter<'a> {
    sel: &'a SelPaint,
    out: Vec<DisplayItem>,
    images: &'a dyn ImageSizes,
    fonts: &'a crate::font::FontContext,
    #[allow(dead_code)]
    viewport: (f32, f32),
    /// The element whose background is painted as the canvas (root, or
    /// body): it does not paint it again on its own box.
    canvas_src: Option<crate::dom::NodeId>,
}

struct Deferred<'a> {
    z: i32,
    order: usize,
    b: &'a LayoutBox,
    opacity: f32,
    clips: Vec<Rect>,
    /// For a positioned box that does not form a stacking context
    /// (`z-index: auto`): its own content, already painted. Its positioned
    /// descendants were added to the enclosing context's list instead.
    painted: Option<DisplayList_>,
}

type DisplayList_ = Vec<DisplayItem>;

/// Whether a box forms its own stacking context (CSS 2.1 §9.9.1 plus the
/// common modern triggers): positioned with a z-index, fixed or sticky,
/// or translucent.
fn forms_stacking_context(b: &LayoutBox) -> bool {
    let s = &b.style;
    (s.is_positioned() && s.z_index.is_some()) || matches!(s.position, Position::Fixed | Position::Sticky) || s.opacity < 1.0 || b.fixed || s.rotation() != 0.0 || s.scale().is_some()
}

/// Length of the gradient line of a `angle`-degree linear gradient over
/// a w×h box (CSS Images: corners reach 0% and 100%).
fn gradient_length(angle_deg: f32, w: f32, h: f32) -> f32 {
    let a = angle_deg.to_radians();
    (w * a.sin()).abs() + (h * a.cos()).abs()
}

/// Colour stops as fractions of the gradient line (CSS Images §3.5.3):
/// missing positions are spread evenly between known ones, the first and
/// last default to 0% and 100%, and no stop is before an earlier one.
/// Repeating gradients are unrolled over 0..1.
fn resolve_stops(stops: &[(Color, Option<crate::values::Len>)], len: f32, repeating: bool) -> Vec<(Color, f32)> {
    let n = stops.len();
    if n == 0 {
        return Vec::new();
    }
    let len = len.max(1e-3);
    let mut pos: Vec<Option<f32>> = stops.iter().map(|(_, p)| p.map(|l| l.px / len + l.pct / 100.0)).collect();
    if pos[0].is_none() {
        pos[0] = Some(0.0);
    }
    if pos[n - 1].is_none() {
        pos[n - 1] = Some(1.0);
    }
    let mut max = f32::NEG_INFINITY;
    for p in pos.iter_mut().flatten() {
        max = max.max(*p);
        *p = max;
    }
    let mut i = 0;
    while i < n {
        if pos[i].is_some() {
            i += 1;
            continue;
        }
        let start = i - 1;
        let mut end = i;
        while pos[end].is_none() {
            end += 1;
        }
        let (a, b) = (pos[start].unwrap(), pos[end].unwrap());
        for k in start + 1..end {
            pos[k] = Some(a + (b - a) * (k - start) as f32 / (end - start) as f32);
        }
        i = end;
    }
    let out: Vec<(Color, f32)> = stops.iter().zip(&pos).map(|((c, _), p)| (*c, p.unwrap())).collect();
    if !repeating {
        return out;
    }
    let (first, last) = (out[0].1, out[n - 1].1);
    let period = last - first;
    if period <= 1e-4 {
        // A zero-length repeat is the average colour.
        let c = out[n - 1].0;
        return vec![(c, 0.0), (c, 1.0)];
    }
    // Too many repeats to draw: the average colour.
    let copies = (1.0 / period).ceil() as i32 + 2;
    if copies > 128 {
        let k = out.len() as u32;
        let sum = out.iter().fold([0u32; 4], |a, (c, _)| [a[0] + c.r as u32, a[1] + c.g as u32, a[2] + c.b as u32, a[3] + c.a as u32]);
        let avg = Color::rgba((sum[0] / k) as u8, (sum[1] / k) as u8, (sum[2] / k) as u8, (sum[3] / k) as u8);
        return vec![(avg, 0.0), (avg, 1.0)];
    }
    let k0 = ((0.0 - first) / period).floor() as i32;
    let mut rep = Vec::new();
    for k in k0..k0 + copies {
        let off = first + k as f32 * period - first;
        for &(c, p) in &out {
            rep.push((c, p + off));
        }
    }
    rep
}

/// Gradients interpolate in premultiplied colour: a transparent stop has
/// no colour of its own, so it takes its neighbours' (split in two when
/// they differ). Without this, fading to `transparent` (transparent
/// black) darkens the middle.
fn premultiplied_stops(stops: Vec<(Color, f32)>) -> Vec<(Color, f32)> {
    if !stops.iter().any(|(c, _)| c.a == 0) {
        return stops;
    }
    let opaque = |i: usize, dir: isize| -> Option<Color> {
        let mut j = i as isize + dir;
        while j >= 0 && (j as usize) < stops.len() {
            if stops[j as usize].0.a != 0 {
                return Some(stops[j as usize].0);
            }
            j += dir;
        }
        None
    };
    let mut out = Vec::with_capacity(stops.len() + 2);
    for (i, &(c, p)) in stops.iter().enumerate() {
        if c.a != 0 {
            out.push((c, p));
            continue;
        }
        let clear = |n: Color| Color::rgba(n.r, n.g, n.b, 0);
        match (opaque(i, -1), opaque(i, 1)) {
            (Some(l), Some(r)) if (l.r, l.g, l.b) != (r.r, r.g, r.b) => {
                out.push((clear(l), p));
                out.push((clear(r), p));
            }
            (Some(n), _) | (None, Some(n)) => out.push((clear(n), p)),
            (None, None) => out.push((c, p)),
        }
    }
    out
}

/// `transform: scale()` (and the scale property): factors and origin.
fn scale_of(b: &LayoutBox) -> Option<(f32, f32, f32, f32)> {
    let (sx, sy) = b.style.scale()?;
    let bb = b.border_box();
    let (ox, oy) = b.style.transform_origin;
    Some((sx, sy, bb.x + ox.resolve(bb.w), bb.y + oy.resolve(bb.h)))
}

/// Scale display items painted for a transformed subtree about (ox, oy).
fn scale_items(items: &mut Vec<DisplayItem>, start: usize, (sx, sy, ox, oy): (f32, f32, f32, f32)) {
    if sx.abs() < 1e-4 || sy.abs() < 1e-4 {
        // scale(0): nothing visible; keep the push/pop items balanced.
        let mut kept = Vec::new();
        for it in items.drain(start..) {
            if matches!(it, DisplayItem::PushClip(_) | DisplayItem::PopClip | DisplayItem::BeginFixed | DisplayItem::EndFixed | DisplayItem::BeginSticky(_) | DisplayItem::EndSticky | DisplayItem::PushRotate { .. } | DisplayItem::PopRotate) {
                kept.push(it);
            }
        }
        items.extend(kept);
        return;
    }
    let (ax, ay) = (sx.abs(), sy.abs());
    let k = (ax * ay).sqrt();
    let rect = |r: &mut Rect| {
        let (x0, x1) = (ox + (r.x - ox) * sx, ox + (r.x + r.w - ox) * sx);
        let (y0, y1) = (oy + (r.y - oy) * sy, oy + (r.y + r.h - oy) * sy);
        *r = Rect { x: x0.min(x1), y: y0.min(y1), w: (x1 - x0).abs(), h: (y1 - y0).abs() };
    };
    for it in &mut items[start..] {
        match it {
            DisplayItem::Rect { rect: r, radii, blur, .. } => {
                rect(r);
                *radii = radii.map(|v| v * k);
                *blur *= k;
            }
            DisplayItem::Shadow { rect: r, radii, blur, hole, .. } => {
                rect(r);
                rect(hole);
                *radii = radii.map(|v| v * k);
                *blur *= k;
            }
            DisplayItem::Ring { rect: r, radii, width, .. } => {
                rect(r);
                *radii = radii.map(|v| v * k);
                *width *= k;
            }
            DisplayItem::Image { rect: r, radii, .. } | DisplayItem::Gradient { rect: r, radii, .. } => {
                rect(r);
                *radii = radii.map(|v| v * k);
            }
            DisplayItem::MaskImage { rect: r, .. } => rect(r),
            DisplayItem::PushClip(r) => rect(r),
            DisplayItem::Glyphs { x, y, size, glyphs, .. } => {
                // Text keeps its shape: scaled by the vertical factor.
                *x = ox + (*x - ox) * sx;
                *y = oy + (*y - oy) * sy;
                *size *= ay;
                *glyphs = glyphs.iter().map(|g| ShapedGlyph { x: g.x * sx, y: g.y * sy, ..*g }).collect();
            }
            DisplayItem::PushRotate { cx, cy, .. } => {
                *cx = ox + (*cx - ox) * sx;
                *cy = oy + (*cy - oy) * sy;
            }
            DisplayItem::PopClip | DisplayItem::BeginFixed | DisplayItem::EndFixed | DisplayItem::BeginSticky(_) | DisplayItem::EndSticky | DisplayItem::PopRotate => {}
        }
    }
}

/// `transform: rotate()` about the transform origin, if any.
fn rotation_of(b: &LayoutBox) -> Option<DisplayItem> {
    let deg = b.style.rotation();
    if deg == 0.0 {
        return None;
    }
    let bb = b.border_box();
    let (ox, oy) = b.style.transform_origin;
    Some(DisplayItem::PushRotate { deg, cx: bb.x + ox.resolve(bb.w), cy: bb.y + oy.resolve(bb.h) })
}

fn radii_of(b: &LayoutBox, rect: &Rect) -> [f32; 4] {
    let s = &b.style;
    let base = rect.w.min(rect.h);
    let mut r = [0.0; 4];
    for i in 0..4 {
        r[i] = s.border_radius[i].resolve(base).max(0.0).min(base / 2.0);
    }
    r
}

impl<'a> Painter<'a> {
    fn paint_background(&mut self, b: &LayoutBox, opacity: f32) {
        let s = &b.style;
        if s.visibility_hidden {
            return;
        }
        if b.node.is_some() && b.node == self.canvas_src {
            let bb = b.border_box();
            self.paint_border(b, &bb, radii_of(b, &bb), opacity);
            return;
        }
        if s.masked {
            // A gradient mask over a plain colour is a gradient of that
            // colour's alpha; over anything else it is not applied.
            if let Some(BackgroundImage::LinearGradient { angle_deg, stops, repeating }) = &s.mask_gradient {
                let has_image = s.background_layers().next().is_some();
                if !has_image && s.box_shadow.is_none() {
                    let base = s.background_color.with_alpha_mul(opacity);
                    if !base.is_transparent() {
                        let bb = b.border_box();
                        let stops: Arc<[(Color, f32)]> = resolve_stops(stops, gradient_length(*angle_deg, bb.w, bb.h), *repeating)
                            .into_iter()
                            .map(|(c, p)| (base.with_alpha_mul(c.a as f32 / 255.0), p))
                            .collect::<Vec<_>>()
                            .into();
                        self.out.push(DisplayItem::Gradient { rect: bb, angle_deg: *angle_deg, stops, radii: radii_of(b, &bb) });
                    }
                    self.paint_border(b, &b.border_box(), radii_of(b, &b.border_box()), opacity);
                    return;
                }
                // Unsupported combination: paint normally.
            } else {
                // The background colour, cut out by the mask image.
                if let Some(url) = &s.mask_image {
                    let color = s.background_color.with_alpha_mul(opacity);
                    if !color.is_transparent() {
                        self.paint_mask(b, url, color);
                    }
                }
                return;
            }
        }
        let mut bb = b.border_box();
        if let Some(Widget::Fieldset { line_y, .. }) = &b.widget {
            bb = Rect::new(bb.x, *line_y, bb.w, (bb.bottom() - line_y).max(0.0));
        }
        if bb.w <= 0.0 && bb.h <= 0.0 {
            return;
        }
        let radii = radii_of(b, &bb);
        if let Some((col, dx, dy, blur)) = s.box_shadow {
            if !col.is_transparent() {
                self.out.push(DisplayItem::Shadow {
                    rect: Rect::new(bb.x + dx, bb.y + dy, bb.w, bb.h),
                    color: col.with_alpha_mul(opacity),
                    radii,
                    blur: blur.max(0.0),
                    hole: bb,
                });
            }
        }
        if !s.background_color.is_transparent() {
            self.out.push(DisplayItem::Rect { rect: bb, color: s.background_color.with_alpha_mul(opacity), radii, blur: 0.0 });
        }
        for layer in s.background_layers() {
            match layer.image {
                BackgroundImage::Url(u) => self.paint_bg_image(b, u, &layer, &bb, radii),
                BackgroundImage::LinearGradient { angle_deg, stops, repeating } => {
                    if stops.iter().all(|(c, _)| c.a == 0) {
                        continue;
                    }
                    let angle = *angle_deg;
                    let pb = b.padding_box();
                    let prep = |w: f32, h: f32| -> Arc<[(Color, f32)]> {
                        let resolved = resolve_stops(stops, gradient_length(angle, w, h), *repeating).into_iter().map(|(c, p)| (c.with_alpha_mul(opacity), p)).collect();
                        premultiplied_stops(resolved).into()
                    };
                    match layer.size {
                        BackgroundSize::Explicit(w, h) => {
                            // A sized gradient behaves like an image with that natural size.
                            let (tw, th) = (w.map_or(pb.w, |l| l.resolve(pb.w)), h.map_or(pb.h, |l| l.resolve(pb.h)));
                            let stops = prep(tw, th);
                            self.tile(b, &layer, &bb, tw, th, &mut |r| DisplayItem::Gradient { rect: r, angle_deg: angle, stops: stops.clone(), radii: [0.0; 4] });
                        }
                        _ => self.out.push(DisplayItem::Gradient { rect: bb, angle_deg: angle, stops: prep(bb.w, bb.h), radii }),
                    }
                }
                BackgroundImage::None => {}
            }
        }
        if let Some(Widget::Fieldset { line_y, gap, .. }) = &b.widget {
            // The border runs through the legend's middle, with a gap.
            let r = Rect::new(bb.x, *line_y, bb.w, bb.bottom() - line_y);
            let w = [b.border.t, b.border.r, b.border.b, b.border.l];
            let col = |i: usize| {
                let c = s.border_color[i].unwrap_or(s.color);
                let c = if matches!(s.border_style[i], BorderStyle::Groove | BorderStyle::Ridge | BorderStyle::Inset | BorderStyle::Outset) { shade(c, 0.75) } else { c };
                c.with_alpha_mul(opacity)
            };
            let mut push = |rect: Rect, c: Color| {
                if rect.w > 0.0 && rect.h > 0.0 && !matches!(s.border_style[0], BorderStyle::None | BorderStyle::Hidden) {
                    self.out.push(DisplayItem::Rect { rect, color: c, radii: [0.0; 4], blur: 0.0 });
                }
            };
            let (g0, g1) = (gap.0.max(r.x), gap.1.min(r.right()));
            push(Rect::new(r.x, r.y, (g0 - r.x).max(0.0), w[0]), col(0));
            push(Rect::new(g1, r.y, (r.right() - g1).max(0.0), w[0]), col(0));
            push(Rect::new(r.right() - w[1], r.y, w[1], r.h), col(1));
            push(Rect::new(r.x, r.bottom() - w[2], r.w, w[2]), col(2));
            push(Rect::new(r.x, r.y, w[3], r.h), col(3));
            return;
        }
        self.paint_border(b, &bb, radii, opacity);
    }

    fn paint_bg_image(&mut self, b: &LayoutBox, url: &str, layer: &BgLayer, bb: &Rect, radii: [f32; 4]) {
        let Some((iw, ih)) = self.images.image_size(url) else { return };
        if iw <= 0.0 || ih <= 0.0 {
            return;
        }
        let pb = b.padding_box();
        let (tw, th) = match layer.size {
            BackgroundSize::Auto => (iw, ih),
            BackgroundSize::Cover => {
                let k = (pb.w / iw).max(pb.h / ih);
                (iw * k, ih * k)
            }
            BackgroundSize::Contain => {
                let k = (pb.w / iw).min(pb.h / ih);
                (iw * k, ih * k)
            }
            BackgroundSize::Explicit(w, h) => {
                let w = w.map(|l| l.resolve(pb.w));
                let h = h.map(|l| l.resolve(pb.h));
                match (w, h) {
                    (Some(w), Some(h)) => (w, h),
                    (Some(w), None) => (w, w * ih / iw),
                    (None, Some(h)) => (h * iw / ih, h),
                    (None, None) => (iw, ih),
                }
            }
        };
        let url: Arc<str> = Arc::from(url);
        let single = layer.repeat == BackgroundRepeat::NoRepeat;
        self.tile(b, layer, bb, tw, th, &mut |r| DisplayItem::Image { rect: r, url: url.clone(), radii: if single { radii } else { [0.0; 4] } });
    }

    fn paint_mask(&mut self, b: &LayoutBox, url: &str, color: Color) {
        let Some((iw, ih)) = self.images.image_size(url) else { return };
        if iw <= 0.0 || ih <= 0.0 {
            return;
        }
        let s = &b.style;
        let bb = b.border_box();
        // mask-origin defaults to border-box.
        let (tw, th) = match s.mask_size {
            BackgroundSize::Auto => (iw, ih),
            BackgroundSize::Cover => {
                let k = (bb.w / iw).max(bb.h / ih);
                (iw * k, ih * k)
            }
            BackgroundSize::Contain => {
                let k = (bb.w / iw).min(bb.h / ih);
                (iw * k, ih * k)
            }
            BackgroundSize::Explicit(w, h) => {
                let w = w.map(|l| l.resolve(bb.w));
                let h = h.map(|l| l.resolve(bb.h));
                match (w, h) {
                    (Some(w), Some(h)) => (w, h),
                    (Some(w), None) => (w, w * ih / iw),
                    (None, Some(h)) => (h * iw / ih, h),
                    (None, None) => (iw, ih),
                }
            }
        };
        if tw < 0.5 || th < 0.5 {
            return;
        }
        let x0 = bb.x + s.mask_position.0.resolve(bb.w - tw);
        let y0 = bb.y + s.mask_position.1.resolve(bb.h - th);
        let url: Arc<str> = Arc::from(url);
        let (rx, ry) = match s.mask_repeat {
            BackgroundRepeat::NoRepeat => (false, false),
            BackgroundRepeat::RepeatX => (true, false),
            BackgroundRepeat::RepeatY => (false, true),
            _ => (true, true),
        };
        // Tiles covering the border box, clipped to it.
        let start = |p0: f32, edge: f32, t: f32, rep: bool| if rep { p0 - ((p0 - edge) / t).ceil().max(0.0) * t } else { p0 };
        let (sx, sy) = (start(x0, bb.x, tw, rx), start(y0, bb.y, th, ry));
        self.out.push(DisplayItem::PushClip(bb));
        let mut n = 0;
        let mut y = sy;
        while y < bb.bottom() && n < 400 {
            let mut x = sx;
            while x < bb.right() && n < 400 {
                self.out.push(DisplayItem::MaskImage { rect: Rect::new(x, y, tw, th), url: url.clone(), color });
                n += 1;
                if !rx {
                    break;
                }
                x += tw;
            }
            if !ry {
                break;
            }
            y += th;
        }
        self.out.push(DisplayItem::PopClip);
    }

    /// Emit background tiles of size `tw`x`th` per background-position/repeat.
    fn tile(&mut self, b: &LayoutBox, layer: &BgLayer, bb: &Rect, tw: f32, th: f32, make: &mut dyn FnMut(Rect) -> DisplayItem) {
        if tw < 0.5 || th < 0.5 {
            return;
        }
        let pb = b.padding_box();
        let ox = pb.x + layer.position.0.resolve(pb.w - tw);
        let oy = pb.y + layer.position.1.resolve(pb.h - th);
        let (rx, ry) = match layer.repeat {
            BackgroundRepeat::Repeat => (true, true),
            BackgroundRepeat::RepeatX => (true, false),
            BackgroundRepeat::RepeatY => (false, true),
            BackgroundRepeat::NoRepeat => (false, false),
        };
        self.out.push(DisplayItem::PushClip(*bb));
        let x_start = if rx { ox - ((ox - pb.x) / tw).ceil() * tw } else { ox };
        let y_start = if ry { oy - ((oy - pb.y) / th).ceil() * th } else { oy };
        let x_end = if rx { pb.right() } else { ox + 0.1 };
        let y_end = if ry { pb.bottom() } else { oy + 0.1 };
        let mut count = 0;
        let mut y = y_start;
        while y < y_end && count < 4000 {
            let mut x = x_start;
            while x < x_end && count < 4000 {
                self.out.push(make(Rect::new(x, y, tw, th)));
                count += 1;
                x += tw;
                if !rx {
                    break;
                }
            }
            y += th;
            if !ry {
                break;
            }
        }
        self.out.push(DisplayItem::PopClip);
    }

    fn paint_border(&mut self, b: &LayoutBox, bb: &Rect, radii: [f32; 4], opacity: f32) {
        let s = &b.style;
        let w = [b.border.t, b.border.r, b.border.b, b.border.l];
        if w.iter().all(|x| *x <= 0.0) {
            return;
        }
        // Native form control frames are drawn 1px wide at the outer edge.
        let w: [f32; 4] = std::array::from_fn(|i| if s.border_style[i] == BorderStyle::Native { w[i].min(1.0) } else { w[i] });
        let colors: Vec<Color> = (0..4)
            .map(|i| {
                let c = s.border_color[i].unwrap_or(s.color);
                let c = match (s.border_style[i], i) {
                    (BorderStyle::Inset, 0 | 3) | (BorderStyle::Outset, 1 | 2) | (BorderStyle::Groove, 0 | 3) | (BorderStyle::Ridge, 1 | 2) => shade(c, 0.6),
                    (BorderStyle::Inset, _) | (BorderStyle::Outset, _) | (BorderStyle::Groove, _) | (BorderStyle::Ridge, _) => shade(c, 1.1),
                    _ => c,
                };
                c.with_alpha_mul(opacity)
            })
            .collect();
        let uniform = w.iter().all(|x| (*x - w[0]).abs() < 0.01)
            && colors.iter().all(|c| *c == colors[0])
            && s.border_style.iter().all(|st| matches!(st, BorderStyle::Solid | BorderStyle::Double) || *st == s.border_style[0]);
        if uniform && radii.iter().any(|r| *r > 0.0) {
            if !colors[0].is_transparent() {
                self.out.push(DisplayItem::Ring { rect: *bb, color: colors[0], radii, width: w[0] });
            }
            return;
        }
        let sides = [
            Rect::new(bb.x, bb.y, bb.w, w[0]),
            Rect::new(bb.right() - w[1], bb.y, w[1], bb.h),
            Rect::new(bb.x, bb.bottom() - w[2], bb.w, w[2]),
            Rect::new(bb.x, bb.y, w[3], bb.h),
        ];
        // Sides of different colours meet on a diagonal at the corners
        // (what CSS triangles and arrows are made of).
        let mitre = (0..4).any(|i| w[i] > 0.0 && w[(i + 1) % 4] > 0.0 && colors[i] != colors[(i + 1) % 4]);
        for i in 0..4 {
            if w[i] <= 0.0 || colors[i].is_transparent() {
                continue;
            }
            let r = sides[i];
            let solid = !matches!(s.border_style[i], BorderStyle::Dashed | BorderStyle::Dotted) && !(s.border_style[i] == BorderStyle::Double && w[i] >= 3.0);
            if mitre && solid {
                self.mitred_side(bb, w, i, colors[i]);
                continue;
            }
            match s.border_style[i] {
                BorderStyle::Dashed | BorderStyle::Dotted => {
                    let horizontal = i % 2 == 0;
                    let dot = s.border_style[i] == BorderStyle::Dotted;
                    let seg = if dot { w[i] } else { (w[i] * 3.0).max(3.0) };
                    let len = if horizontal { r.w } else { r.h };
                    let mut p = 0.0;
                    let mut n = 0;
                    while p < len && n < 2000 {
                        let l = seg.min(len - p);
                        let rr = if horizontal { Rect::new(r.x + p, r.y, l, r.h) } else { Rect::new(r.x, r.y + p, r.w, l) };
                        let rad = if dot { w[i] / 2.0 } else { 0.0 };
                        self.out.push(DisplayItem::Rect { rect: rr, color: colors[i], radii: [rad; 4], blur: 0.0 });
                        p += seg * 2.0;
                        n += 1;
                    }
                }
                BorderStyle::Double if w[i] >= 3.0 => {
                    let t = w[i] / 3.0;
                    let (a, bb2) = if i % 2 == 0 {
                        (Rect::new(r.x, r.y, r.w, t), Rect::new(r.x, r.bottom() - t, r.w, t))
                    } else {
                        (Rect::new(r.x, r.y, t, r.h), Rect::new(r.right() - t, r.y, t, r.h))
                    };
                    self.out.push(DisplayItem::Rect { rect: a, color: colors[i], radii: [0.0; 4], blur: 0.0 });
                    self.out.push(DisplayItem::Rect { rect: bb2, color: colors[i], radii: [0.0; 4], blur: 0.0 });
                }
                _ => self.out.push(DisplayItem::Rect { rect: r, color: colors[i], radii: [0.0; 4], blur: 0.0 }),
            }
        }
    }

    /// One border side as a trapezoid whose ends slant to the corners
    /// shared with its neighbours, drawn as thin strips.
    fn mitred_side(&mut self, bb: &Rect, w: [f32; 4], i: usize, color: Color) {
        let depth = w[i];
        // Neighbours before and after along the side (top: left, right).
        let (wa, wb) = match i {
            0 => (w[3], w[1]),
            1 => (w[0], w[2]),
            2 => (w[3], w[1]),
            _ => (w[0], w[2]),
        };
        let steps = depth.ceil().clamp(1.0, 64.0) as usize;
        let step = depth / steps as f32;
        let mut push = |r: Rect| {
            if r.w > 0.0 && r.h > 0.0 {
                self.out.push(DisplayItem::Rect { rect: r, color, radii: [0.0; 4], blur: 0.0 });
            }
        };
        // Strip edges on whole pixels, so neighbouring strips do not
        // leave half-covered seams.
        let span = |from: f32, d0: f32, d1: f32, sign: f32| -> (f32, f32) {
            let (a, b) = ((from + sign * d0).round(), (from + sign * d1).round());
            (a.min(b), (a - b).abs())
        };
        for k in 0..steps {
            // Depth into the border at this strip's middle, 0..1.
            let t = (k as f32 + 0.5) / steps as f32;
            let (d0, d1) = (k as f32 * step, (k + 1) as f32 * step);
            match i {
                0 => {
                    let (y, h) = span(bb.y, d0, d1, 1.0);
                    push(Rect::new(bb.x + t * wa, y, bb.w - t * (wa + wb), h))
                }
                2 => {
                    let (y, h) = span(bb.bottom(), d0, d1, -1.0);
                    push(Rect::new(bb.x + t * wa, y, bb.w - t * (wa + wb), h))
                }
                1 => {
                    let (x, w) = span(bb.right(), d0, d1, -1.0);
                    push(Rect::new(x, bb.y + t * wa, w, bb.h - t * (wa + wb)))
                }
                _ => {
                    let (x, w) = span(bb.x, d0, d1, 1.0);
                    push(Rect::new(x, bb.y + t * wa, w, bb.h - t * (wa + wb)))
                }
            }
        }
    }

    fn paint_marker(&mut self, b: &LayoutBox, opacity: f32) {
        let Some(m) = &b.marker else { return };
        if b.style.visibility_hidden {
            return;
        }
        let Some(baseline) = b.first_baseline else { return };
        let s = &m.style;
        let fs = s.font_size;
        let color = s.color.with_alpha_mul(opacity);
        let x_end = b.content.x - fs * 0.5;
        match &m.kind {
            MarkerKind::Disc | MarkerKind::Circle | MarkerKind::Square => {
                let size = (fs * 0.35).max(3.0);
                let x = b.content.x - fs * 0.5 - size - fs * 0.25;
                let y = baseline - fs * 0.33 - size / 2.0;
                let rect = Rect::new(x, y, size, size);
                match m.kind {
                    MarkerKind::Disc => self.out.push(DisplayItem::Rect { rect, color, radii: [size / 2.0; 4], blur: 0.0 }),
                    MarkerKind::Circle => self.out.push(DisplayItem::Ring { rect, color, radii: [size / 2.0; 4], width: (fs / 16.0).max(1.0) }),
                    _ => self.out.push(DisplayItem::Rect { rect, color, radii: [0.0; 4], blur: 0.0 }),
                }
            }
            MarkerKind::Image(url) => {
                if let Some((w, h)) = self.images.image_size(url) {
                    let rect = Rect::new(x_end - w, baseline - h, w, h);
                    self.out.push(DisplayItem::Image { rect, url: Arc::from(url.as_str()), radii: [0.0; 4] });
                }
            }
            MarkerKind::Text(_) if m.glyphs.is_some() => {
                let (glyphs, w) = m.glyphs.clone().unwrap();
                self.out.push(DisplayItem::Glyphs {
                    x: x_end - w,
                    y: baseline,
                    size: fs,
                    color,
                    glyphs,
                    synthetic_bold: false,
                    synthetic_italic: false,
                });
            }
            MarkerKind::Text(t) => {
                // Not shaped at layout: approximate with per-char advances.
                let face = marker_face(b);
                let mut glyphs = Vec::new();
                let mut x = 0.0;
                let f = &self.fonts.face(face).font;
                for c in t.chars() {
                    let gid = f.lookup_glyph_index(c);
                    glyphs.push(ShapedGlyph { face, gid, x, y: 0.0 });
                    x += f.metrics_indexed(gid, fs).advance_width;
                }
                let start = x_end - x;
                self.out.push(DisplayItem::Glyphs {
                    x: start,
                    y: baseline,
                    size: fs,
                    color,
                    glyphs: glyphs.into(),
                    synthetic_bold: false,
                    synthetic_italic: false,
                });
            }
        }
    }

    fn paint_lines(&mut self, b: &LayoutBox, opacity: f32) {
        let Some(ifc) = &b.ifc else { return };
        // Inline element backgrounds/borders first.
        for line in &b.lines {
            for f in &line.frags {
                if let Frag::Span { rect, span, first, last } = f {
                    let sp = &ifc.spans[*span as usize];
                    let s = &sp.style;
                    if s.visibility_hidden {
                        continue;
                    }
                    if !s.background_color.is_transparent() {
                        self.out.push(DisplayItem::Rect { rect: *rect, color: s.background_color.with_alpha_mul(opacity * s.opacity), radii: [s.border_radius[0].px; 4], blur: 0.0 });
                    }
                    let bt = s.border_px(0);
                    let bbm = s.border_px(2);
                    let bl = if *first { s.border_px(3) } else { 0.0 };
                    let br = if *last { s.border_px(1) } else { 0.0 };
                    let col = |i: usize| s.border_color[i].unwrap_or(s.color).with_alpha_mul(opacity);
                    if bt > 0.0 {
                        self.out.push(DisplayItem::Rect { rect: Rect::new(rect.x, rect.y, rect.w, bt), color: col(0), radii: [0.0; 4], blur: 0.0 });
                    }
                    if bbm > 0.0 {
                        self.out.push(DisplayItem::Rect { rect: Rect::new(rect.x, rect.bottom() - bbm, rect.w, bbm), color: col(2), radii: [0.0; 4], blur: 0.0 });
                    }
                    if bl > 0.0 {
                        self.out.push(DisplayItem::Rect { rect: Rect::new(rect.x, rect.y, bl, rect.h), color: col(3), radii: [0.0; 4], blur: 0.0 });
                    }
                    if br > 0.0 {
                        self.out.push(DisplayItem::Rect { rect: Rect::new(rect.right() - br, rect.y, br, rect.h), color: col(1), radii: [0.0; 4], blur: 0.0 });
                    }
                }
            }
        }
        for line in &b.lines {
            for (fi, f) in line.frags.iter().enumerate() {
                if let Frag::Text { x, baseline, w, glyphs, ts, .. } = f {
                    let tsd = &ifc.text_styles[*ts as usize];
                    let s = &tsd.style;
                    if s.visibility_hidden || glyphs.is_empty() {
                        continue;
                    }
                    let mut color = s.color.with_alpha_mul(opacity);
                    if let Some(&(x0, x1, bg, fg)) = self.sel.get(&(f as *const Frag as usize)) {
                        let m = tsd.metrics;
                        let top = baseline - m.ascent;
                        self.out.push(DisplayItem::Rect { rect: Rect::new(x0, top, x1 - x0, m.ascent + m.descent), color: bg.with_alpha_mul(opacity), radii: [0.0; 4], blur: 0.0 });
                        if let Some(fg) = fg {
                            color = fg.with_alpha_mul(opacity);
                        }
                    }
                    if color.is_transparent() {
                        continue;
                    }
                    let face = self.fonts.face(tsd.face);
                    self.out.push(DisplayItem::Glyphs {
                        x: *x,
                        y: *baseline,
                        size: s.font_size,
                        color,
                        glyphs: glyphs.as_slice().into(),
                        synthetic_bold: face.synthetic_bold,
                        synthetic_italic: face.synthetic_italic,
                    });
                    let d = s.text_decoration;
                    if d.underline || d.overline || d.line_through {
                        // Decorations run on across the space to the next
                        // word with the same decoration on this line.
                        let mut w = *w;
                        let next = line.frags[fi + 1..].iter().find_map(|g| if let Frag::Text { x: nx, ts: nts, .. } = g { Some((*nx, *nts)) } else { None });
                        if let Some((nx, nts)) = next {
                            let ns = &ifc.text_styles[nts as usize].style;
                            let gap = nx - (x + w);
                            if gap > 0.0 && gap < s.font_size && ns.text_decoration == d && ns.text_decoration_color == s.text_decoration_color && ns.color == s.color {
                                w = nx - x;
                            }
                        }
                        let w = &w;
                        let thick = (s.font_size / 14.0).max(1.0);
                        let dc = s.text_decoration_color.unwrap_or(s.color).with_alpha_mul(opacity);
                        let m = tsd.metrics;
                        let mut lines = Vec::new();
                        if d.underline {
                            lines.push(baseline + (m.descent * 0.4).max(1.0));
                        }
                        if d.overline {
                            lines.push(baseline - m.ascent);
                        }
                        if d.line_through {
                            lines.push(baseline - s.font_size * 0.3);
                        }
                        for ly in lines {
                            self.out.push(DisplayItem::Rect { rect: Rect::new(*x, ly.round(), *w, thick), color: dc, radii: [0.0; 4], blur: 0.0 });
                        }
                    }
                }
            }
        }
    }

    fn paint_replaced(&mut self, b: &LayoutBox, opacity: f32) {
        if let BoxKind::Image { url: Some(u) } = &b.kind {
            if b.style.visibility_hidden || opacity <= 0.0 {
                return;
            }
            let cr = b.content;
            if self.images.image_size(u).is_some() {
                let radii = radii_of(b, &b.border_box());
                if b.style.object_fit_contain {
                    if let Some((iw, ih)) = self.images.image_size(u).filter(|(w, h)| *w > 0.0 && *h > 0.0) {
                        let k = (cr.w / iw).min(cr.h / ih);
                        let (w, h) = (iw * k, ih * k);
                        self.out.push(DisplayItem::Image { rect: Rect::new(cr.x + (cr.w - w) / 2.0, cr.y + (cr.h - h) / 2.0, w, h), url: Arc::from(u.as_str()), radii: [0.0; 4] });
                        return;
                    }
                }
                if b.style.object_fit_cover {
                    if let Some((iw, ih)) = self.images.image_size(u) {
                        let k = (cr.w / iw).max(cr.h / ih);
                        let (w, h) = (iw * k, ih * k);
                        self.out.push(DisplayItem::PushClip(cr));
                        self.out.push(DisplayItem::Image { rect: Rect::new(cr.x + (cr.w - w) / 2.0, cr.y + (cr.h - h) / 2.0, w, h), url: Arc::from(u.as_str()), radii: [0.0; 4] });
                        self.out.push(DisplayItem::PopClip);
                        return;
                    }
                }
                self.out.push(DisplayItem::Image { rect: cr, url: Arc::from(u.as_str()), radii });
            }
        }
    }

    /// Paint a box and its in-flow descendants; positioned descendants are deferred.
    fn paint_flow<'b>(&mut self, b: &'b LayoutBox, opacity: f32, deferred: &mut Vec<Deferred<'b>>, clips: &mut Vec<Rect>, skip_bg: bool) {
        // paint_context (skip_bg) has already applied the box's rotation.
        let rot = if skip_bg { None } else { rotation_of(b) };
        let scale = if skip_bg { None } else { scale_of(b) };
        let start = self.out.len();
        let rotated = rot.is_some();
        if let Some(r) = rot {
            self.out.push(r);
        }
        self.paint_flow_inner(b, opacity, deferred, clips, skip_bg);
        if rotated {
            self.out.push(DisplayItem::PopRotate);
        }
        if let Some(sc) = scale {
            scale_items(&mut self.out, start, sc);
        }
    }

    fn paint_flow_inner<'b>(&mut self, b: &'b LayoutBox, opacity: f32, deferred: &mut Vec<Deferred<'b>>, clips: &mut Vec<Rect>, skip_bg: bool) {
        let opacity = opacity * b.style.opacity;
        if opacity <= 0.003 {
            return;
        }
        if !skip_bg {
            self.paint_background(b, opacity);
        }
        self.paint_marker(b, opacity);
        self.paint_replaced(b, opacity);
        let clip = b.style.overflow != Overflow::Visible && !matches!(b.kind, BoxKind::Image { .. });
        if clip {
            let pb = b.padding_box();
            self.out.push(DisplayItem::PushClip(pb));
            clips.push(pb);
        }
        // Floats, then in-flow blocks, then inline content (approximation of Appendix E).
        let inline_children: Vec<usize> = match &b.ifc {
            Some(ifc) => ifc.atoms.iter().filter_map(|a| if let Atom::Box(i) = a { Some(*i as usize) } else { None }).collect(),
            None => Vec::new(),
        };
        for (i, c) in b.children.iter().enumerate() {
            if c.style.is_positioned() {
                self.defer_positioned(c, opacity, deferred, clips);
                continue;
            }
            if inline_children.contains(&i) {
                continue;
            }
            self.paint_flow(c, opacity, deferred, clips, false);
        }
        if b.widget.is_some() || b.spinner || b.icon != ControlIcon::None {
            self.paint_widget(b, opacity);
        }
        let mark = self.out.len();
        self.paint_lines(b, opacity);
        if let Some(Widget::Edit { caret, single_line: true, .. }) = &b.widget {
            // Scroll a long single-line value so the caret stays in view.
            let start = line_text_x(b, 0);
            let dx = (start + caret.1 - (b.content.right() - 1.0)).max(0.0);
            if dx > 0.0 {
                for it in &mut self.out[mark..] {
                    shift_item(it, -dx);
                }
                // The widget (selection, caret) was painted before the text.
                for it in self.out[..mark].iter_mut().rev().take_while(|it| matches!(it, DisplayItem::Rect { .. })) {
                    shift_item(it, -dx);
                }
            }
        }
        for &i in &inline_children {
            let c = &b.children[i];
            if c.style.is_positioned() {
                continue;
            }
            self.paint_flow(c, opacity, deferred, clips, false);
        }
        if clip {
            self.out.push(DisplayItem::PopClip);
            clips.pop();
        }
        self.paint_outline(b, opacity);
    }

    fn paint_outline(&mut self, b: &LayoutBox, opacity: f32) {
        let s = &b.style;
        if matches!(s.outline_style, BorderStyle::None | BorderStyle::Hidden) || s.visibility_hidden {
            return;
        }
        let w = if s.outline_auto { 2.0 } else { s.outline_width };
        if w <= 0.0 {
            return;
        }
        let color = if s.outline_auto && s.outline_color.is_none() { Color::rgb(0x00, 0x5f, 0xcc) } else { s.outline_color.unwrap_or(s.color) };
        let color = color.with_alpha_mul(opacity);
        if color.a == 0 {
            return;
        }
        let bb = b.border_box();
        let grow = s.outline_offset + w;
        let rect = Rect::new(bb.x - grow, bb.y - grow, bb.w + 2.0 * grow, bb.h + 2.0 * grow);
        if rect.w <= 0.0 || rect.h <= 0.0 {
            return;
        }
        let radii = radii_of(b, &bb).map(|r| if r > 0.0 { (r + grow).max(0.0) } else { 0.0 });
        self.out.push(DisplayItem::Ring { rect, color, radii, width: w });
    }

    /// Native parts of form controls.
    fn paint_widget(&mut self, b: &LayoutBox, opacity: f32) {
        if b.spinner && !b.style.visibility_hidden {
            // Up and down arrows stacked in the right padding.
            let pb = b.padding_box();
            let c = b.style.color.with_alpha_mul(opacity * 0.8);
            let cx = (pb.right() - 9.0).round();
            let mid = pb.y + pb.h / 2.0;
            for i in 0..3 {
                let half = 0.5 + i as f32;
                let up = Rect::new(cx - half, (mid - 5.0).round() + i as f32, half * 2.0, 1.0);
                let down = Rect::new(cx - half, (mid + 4.0).round() - i as f32, half * 2.0, 1.0);
                self.out.push(DisplayItem::Rect { rect: up, color: c, radii: [0.0; 4], blur: 0.0 });
                self.out.push(DisplayItem::Rect { rect: down, color: c, radii: [0.0; 4], blur: 0.0 });
            }
        }
        if b.icon != ControlIcon::None && !b.style.visibility_hidden {
            self.paint_control_icon(b, opacity);
        }
        let Some(w) = &b.widget else { return };
        if b.style.visibility_hidden {
            return;
        }
        let cb = b.content;
        let pb = b.padding_box();
        let rect = |out: &mut Vec<DisplayItem>, r: Rect, c: Color, rad: f32| {
            out.push(DisplayItem::Rect { rect: r, color: c.with_alpha_mul(opacity), radii: [rad; 4], blur: 0.0 });
        };
        if let Widget::Captions(lines) = w {
            // White text on a translucent black band near the bottom,
            // sized to the video like browsers do (5% of its height).
            let size = (cb.h * 0.05).clamp(10.0, 48.0);
            let widest = lines.iter().map(|l| l.1).fold(0.0f32, f32::max) * size / 100.0;
            let size = if widest > cb.w * 0.9 && widest > 0.0 { size * cb.w * 0.9 / widest } else { size };
            let k = size / 100.0;
            let lh = size * 1.25;
            let mut y = cb.bottom() - cb.h * 0.06 - lh * lines.len() as f32;
            for (glyphs, w) in lines {
                let w = w * k;
                let x = cb.x + (cb.w - w) / 2.0;
                rect(&mut self.out, Rect::new(x - size * 0.3, y, w + size * 0.6, lh), Color::rgba(0, 0, 0, 204), 0.0);
                let scaled: std::sync::Arc<[crate::font::ShapedGlyph]> = glyphs.iter().map(|g| crate::font::ShapedGlyph { x: g.x * k, y: g.y * k, ..*g }).collect();
                self.out.push(DisplayItem::Glyphs { x, y: y + size * 1.0, size, color: Color::WHITE.with_alpha_mul(opacity), glyphs: scaled, synthetic_bold: false, synthetic_italic: false });
                y += lh;
            }
            return;
        }
        match w {
            Widget::SelectArrow => {
                // A chevron centred in the last 16px.
                let cx = pb.right() - 10.0;
                let cy = pb.y + pb.h / 2.0 + 1.0;
                let c = b.style.color.with_alpha_mul(opacity);
                self.stroke(cx - 4.0, cy - 2.5, cx, cy + 1.5, 1.5, c);
                self.stroke(cx, cy + 1.5, cx + 4.0, cy - 2.5, 1.5, c);
            }
            Widget::CheckMark(c) => {
                // A tick scaled to the box.
                let bb = b.border_box();
                let u = bb.w.min(bb.h) / 13.0;
                let (x, y) = (bb.x, bb.y);
                let c = c.with_alpha_mul(opacity);
                let t = (1.6 * u).max(1.2);
                self.stroke(x + 3.2 * u, y + 6.6 * u, x + 5.4 * u, y + 9.0 * u, t, c);
                self.stroke(x + 5.4 * u, y + 9.0 * u, x + 9.9 * u, y + 3.9 * u, t, c);
            }
            Widget::RadioDot(c) => {
                let bb = b.border_box();
                let d = (bb.w.min(bb.h) * 0.5).max(3.0);
                rect(&mut self.out, Rect::new(bb.x + (bb.w - d) / 2.0, bb.y + (bb.h - d) / 2.0, d, d), *c, d / 2.0);
            }
            Widget::Bar { frac, color } => {
                let h = cb.h;
                rect(&mut self.out, cb, Color::rgb(0xe3, 0xe3, 0xe6), h / 2.0);
                let f = frac.unwrap_or(0.3).clamp(0.0, 1.0);
                if f > 0.0 {
                    rect(&mut self.out, Rect::new(cb.x, cb.y, (cb.w * f).max(h.min(cb.w * f * 4.0)), h), *color, h / 2.0);
                }
            }
            Widget::Range { frac, color } => {
                let th = 4.0;
                let ty = cb.y + (cb.h - th) / 2.0;
                let d = cb.h.min(16.0).max(8.0);
                let span = (cb.w - d).max(0.0);
                let tx = cb.x + d / 2.0 + span * frac.clamp(0.0, 1.0);
                rect(&mut self.out, Rect::new(cb.x, ty, cb.w, th), Color::rgb(0xcf, 0xcf, 0xd8), th / 2.0);
                rect(&mut self.out, Rect::new(cb.x, ty, tx - cb.x, th), *color, th / 2.0);
                rect(&mut self.out, Rect::new(tx - d / 2.0, cb.y + (cb.h - d) / 2.0, d, d), *color, d / 2.0);
            }
            Widget::Swatch(c) => {
                rect(&mut self.out, cb, *c, 0.0);
            }
            Widget::Captions(_) => {}
            Widget::Edit { caret, sel, .. } => {
                let sel_color = Color::rgb(0xb4, 0xd5, 0xfe);
                for &(l, x0, x1) in sel {
                    if let Some(line) = b.lines.get(l) {
                        let sx = line_text_x(b, l);
                        rect(&mut self.out, Rect::new(sx + x0, line.rect.y, (x1 - x0).max(1.0), line.rect.h), sel_color, 0.0);
                    }
                }
                if let Some(line) = b.lines.get(caret.0) {
                    let sx = line_text_x(b, caret.0);
                    let h = line.rect.h;
                    rect(&mut self.out, Rect::new((sx + caret.1).round(), line.rect.y, 1.0, h), b.style.color, 0.0);
                }
            }
            Widget::Fieldset { .. } => {}
            Widget::ListBox { selected } => {
                for &i in selected {
                    if let Some(l) = b.lines.get(i) {
                        rect(&mut self.out, Rect::new(pb.x, l.rect.y, pb.w, l.rect.h), Color::rgb(0xce, 0xce, 0xce), 0.0);
                    }
                }
            }
        }
    }

    /// Queue a positioned child for its stacking context's z-order pass.
    fn defer_positioned<'b>(&mut self, c: &'b LayoutBox, opacity: f32, deferred: &mut Vec<Deferred<'b>>, clips: &mut Vec<Rect>) {
        let order = deferred.len();
        if forms_stacking_context(c) {
            deferred.push(Deferred { z: c.style.z_index.unwrap_or(0), order, b: c, opacity, clips: clips.clone(), painted: None });
            return;
        }
        // z-index: auto paints at layer 0 in tree order like a stacking
        // context would, but its positioned descendants take part in the
        // enclosing context (so they can rise above later siblings).
        deferred.push(Deferred { z: 0, order, b: c, opacity, clips: clips.clone(), painted: None });
        let mut buf = Vec::new();
        std::mem::swap(&mut buf, &mut self.out);
        let mut inner = clips.clone();
        self.paint_flow(c, opacity, deferred, &mut inner, false);
        std::mem::swap(&mut buf, &mut self.out);
        deferred[order].painted = Some(buf);
    }

    fn paint_deferred(&mut self, d: &mut Deferred) {
        match d.painted.take() {
            Some(mut items) => {
                for c in &d.clips {
                    self.out.push(DisplayItem::PushClip(*c));
                }
                self.out.append(&mut items);
                for _ in &d.clips {
                    self.out.push(DisplayItem::PopClip);
                }
            }
            None => self.paint_context(d.b, d.opacity, &d.clips, false),
        }
    }

    /// A straight line from (x0, y0) to (x1, y1), `w` thick.
    fn stroke(&mut self, x0: f32, y0: f32, x1: f32, y1: f32, w: f32, c: Color) {
        let (dx, dy) = (x1 - x0, y1 - y0);
        let len = (dx * dx + dy * dy).sqrt();
        let (cx, cy) = ((x0 + x1) / 2.0, (y0 + y1) / 2.0);
        let deg = dy.atan2(dx).to_degrees();
        let r = Rect::new(cx - len / 2.0, cy - w / 2.0, len, w);
        if deg.abs() > 0.01 {
            self.out.push(DisplayItem::PushRotate { deg, cx, cy });
        }
        self.out.push(DisplayItem::Rect { rect: r, color: c, radii: [w / 2.0; 4], blur: 0.0 });
        if deg.abs() > 0.01 {
            self.out.push(DisplayItem::PopRotate);
        }
    }

    /// The calendar / clock button of date inputs and a textarea's grip.
    fn paint_control_icon(&mut self, b: &LayoutBox, opacity: f32) {
        let pb = b.padding_box();
        let c = b.style.color.with_alpha_mul(opacity * 0.85);
        match b.icon {
            ControlIcon::Calendar => {
                let (x, y) = ((pb.right() - 17.0).round(), (pb.y + pb.h / 2.0 - 6.0).round());
                let r = Rect::new(x, y, 13.0, 12.0);
                self.out.push(DisplayItem::Ring { rect: r, color: c, radii: [2.0; 4], width: 1.2 });
                self.out.push(DisplayItem::Rect { rect: Rect::new(x, y + 3.0, 13.0, 1.2), color: c, radii: [0.0; 4], blur: 0.0 });
                for k in 0..2 {
                    let kx = x + 3.5 + k as f32 * 5.0;
                    self.out.push(DisplayItem::Rect { rect: Rect::new(kx, y - 1.5, 1.2, 3.0), color: c, radii: [0.5; 4], blur: 0.0 });
                }
            }
            ControlIcon::Clock => {
                let (cx, cy) = ((pb.right() - 10.5).round(), (pb.y + pb.h / 2.0).round());
                self.out.push(DisplayItem::Ring { rect: Rect::new(cx - 6.0, cy - 6.0, 12.0, 12.0), color: c, radii: [6.0; 4], width: 1.2 });
                self.stroke(cx, cy - 3.5, cx, cy, 1.2, c);
                self.stroke(cx, cy, cx + 2.5, cy + 1.5, 1.2, c);
            }
            ControlIcon::Grip => {
                // Two diagonal lines in the bottom-right corner, inside the border.
                let (r, bt) = (pb.right(), pb.bottom());
                let g = c.with_alpha_mul(0.6);
                self.stroke(r - 9.0, bt - 1.5, r - 1.5, bt - 9.0, 1.0, g);
                self.stroke(r - 5.0, bt - 1.5, r - 1.5, bt - 5.0, 1.0, g);
            }
            ControlIcon::None => {}
        }
    }

    /// Paint a stacking context: the root or a positioned box.
    fn paint_context(&mut self, b: &LayoutBox, opacity: f32, clips: &[Rect], skip_bg: bool) {
        if b.fixed {
            self.out.push(DisplayItem::BeginFixed);
        }
        for c in clips {
            self.out.push(DisplayItem::PushClip(*c));
        }
        if let Some(st) = b.vsticky {
            self.out.push(DisplayItem::BeginSticky(st));
        }
        let scale_start = self.out.len();
        let rot = rotation_of(b);
        let rotated = rot.is_some();
        if let Some(r) = rot {
            self.out.push(r);
        }
        let mut deferred: Vec<Deferred> = Vec::new();
        let mut cl = Vec::new();
        let b_op = opacity * b.style.opacity;
        // Negative z-index children paint above the background but below content.
        let own_opacity = b.style.opacity;
        if !skip_bg && b_op > 0.003 {
            self.paint_background(b, b_op);
        }
        let mut flow = Vec::new();
        std::mem::swap(&mut flow, &mut self.out);
        self.paint_flow(b, opacity, &mut deferred, &mut cl, true);
        std::mem::swap(&mut flow, &mut self.out);
        deferred.sort_by(|a, b| a.z.cmp(&b.z).then(a.order.cmp(&b.order)));
        for d in deferred.iter_mut().filter(|d| d.z < 0) {
            self.paint_deferred(d);
        }
        self.out.append(&mut flow);
        for d in deferred.iter_mut().filter(|d| d.z >= 0) {
            self.paint_deferred(d);
        }
        let _ = own_opacity;
        if rotated {
            self.out.push(DisplayItem::PopRotate);
        }
        if let Some(sc) = scale_of(b) {
            scale_items(&mut self.out, scale_start, sc);
        }
        if b.vsticky.is_some() {
            self.out.push(DisplayItem::EndSticky);
        }
        for _ in clips {
            self.out.push(DisplayItem::PopClip);
        }
        if b.fixed {
            self.out.push(DisplayItem::EndFixed);
        }
    }
}

/// Where the text of line `l` of a box starts (after text-align).
fn line_text_x(b: &LayoutBox, l: usize) -> f32 {
    b.lines.get(l).map_or(b.content.x, |line| {
        line.frags.iter().find_map(|f| if let Frag::Text { x, .. } = f { Some(*x) } else { None }).unwrap_or(line.rect.x)
    })
}

fn shift_item(it: &mut DisplayItem, dx: f32) {
    match it {
        DisplayItem::Rect { rect, .. } | DisplayItem::Ring { rect, .. } | DisplayItem::Image { rect, .. } | DisplayItem::Gradient { rect, .. } | DisplayItem::MaskImage { rect, .. } => rect.x += dx,
        DisplayItem::Shadow { rect, hole, .. } => {
            rect.x += dx;
            hole.x += dx;
        }
        DisplayItem::Glyphs { x, .. } => *x += dx,
        _ => {}
    }
}

fn marker_face(b: &LayoutBox) -> FaceId {
    b.ifc.as_ref().map(|i| i.text_styles[0].face).unwrap_or_else(|| {
        // Fall back to the first descendant with text.
        fn find(b: &LayoutBox) -> Option<FaceId> {
            if let Some(i) = &b.ifc {
                return Some(i.text_styles[0].face);
            }
            b.children.iter().find_map(find)
        }
        find(b).unwrap_or(0)
    })
}

fn shade(c: Color, k: f32) -> Color {
    let f = |v: u8| ((v as f32 * k).clamp(0.0, 255.0)) as u8;
    if c.r == 0 && c.g == 0 && c.b == 0 && k > 1.0 {
        return Color::rgba(64, 64, 64, c.a);
    }
    Color::rgba(f(c.r), f(c.g), f(c.b), c.a)
}

/// The canvas background: `html`'s, or `body`'s if `html` has none.
/// The canvas background (CSS Backgrounds §2.11.2): the root element's,
/// or if it has none, the body's. Returns the colour and the box.
fn canvas_background(root: &LayoutBox) -> (Color, Option<&LayoutBox>) {
    if !root.style.background_color.is_transparent() || root.style.has_background_image() {
        return (root.style.background_color, Some(root));
    }
    for c in &root.children {
        if c.node.is_some() && c.kind == BoxKind::Block {
            if !c.style.background_color.is_transparent() || c.style.has_background_image() {
                return (c.style.background_color, Some(c));
            }
            break;
        }
    }
    (Color::WHITE, None)
}

pub fn build_display_list(root: &LayoutBox, fonts: &crate::font::FontContext, images: &dyn ImageSizes, viewport: (f32, f32), sel: &SelPaint) -> DisplayList {
    let mut p = Painter { sel, out: Vec::new(), images, fonts, viewport, canvas_src: None };
    let (bg, src) = canvas_background(root);
    if let Some(src) = src.filter(|s| s.style.has_background_image()) {
        // Background images cover the whole canvas: the page, and at
        // least the viewport.
        let mb = root.margin_box();
        let w = viewport.0.max(mb.right());
        let h = viewport.1.max(mb.bottom());
        let mut st = (*src.style).clone();
        st.border_width = Default::default();
        st.border_radius = Default::default();
        st.box_shadow = None;
        st.background_color = Color::TRANSPARENT;
        st.masked = false;
        let mut canvas = LayoutBox::new(BoxKind::Block, None, Arc::new(st));
        canvas.content = Rect::new(0.0, 0.0, w, h);
        p.paint_background(&canvas, 1.0);
    }
    p.canvas_src = src.and_then(|s| s.node);
    // The canvas background is drawn by the list's background colour and
    // the items above, so skip it on the element.
    p.paint_context(root, 1.0, &[], src.map_or(false, |s| s.node == root.node));
    let bg = if bg.is_transparent() { Color::WHITE } else { Color { a: 255, ..bg } };
    DisplayList { items: p.out, background: bg }
}

// ---------------------------------------------------------------------------
// Hit testing
// ---------------------------------------------------------------------------

/// One box in paint order, for hit testing: whether it is inside a fixed
/// box (viewport coordinates) and the overflow clips that apply to it.
struct HitEntry<'a> {
    b: &'a LayoutBox,
    fixed: bool,
    /// Sticky shift of this box for the current page scroll.
    sdy: f32,
    /// In page coordinates as shown (sticky shifts included).
    clips: Vec<Rect>,
}

/// Page scroll and viewport height, for sticky shifts.
#[derive(Clone, Copy)]
struct HitPort {
    scroll_y: f32,
    h: f32,
}

struct HitDeferred<'a> {
    z: i32,
    order: usize,
    b: &'a LayoutBox,
    fixed: bool,
    sdy: f32,
    clips: Vec<Rect>,
    /// Entries of a `z-index: auto` positioned box, collected in place.
    collected: Option<Vec<HitEntry<'a>>>,
}

/// Boxes in the order `build_display_list` paints them (same stacking rules).
fn hit_flow<'a>(b: &'a LayoutBox, fixed: bool, sdy: f32, port: HitPort, clips: &mut Vec<Rect>, out: &mut Vec<HitEntry<'a>>, deferred: &mut Vec<HitDeferred<'a>>) {
    let fixed = fixed || b.fixed;
    let sdy = match b.vsticky {
        Some(st) if !fixed => sdy + st.shift(port.scroll_y, port.h),
        _ => sdy,
    };
    out.push(HitEntry { b, fixed, sdy, clips: clips.clone() });
    let clip = b.style.overflow != Overflow::Visible && !matches!(b.kind, BoxKind::Image { .. });
    if clip {
        let mut pb = b.padding_box();
        pb.y += sdy;
        clips.push(pb);
    }
    let inline_children: Vec<usize> = match &b.ifc {
        Some(ifc) => ifc.atoms.iter().filter_map(|a| if let Atom::Box(i) = a { Some(*i as usize) } else { None }).collect(),
        None => Vec::new(),
    };
    let mut later = Vec::new();
    for (i, c) in b.children.iter().enumerate() {
        if c.style.is_positioned() {
            let order = deferred.len();
            let ctx = forms_stacking_context(c);
            deferred.push(HitDeferred { z: if ctx { c.style.z_index.unwrap_or(0) } else { 0 }, order, b: c, fixed, sdy, clips: clips.clone(), collected: None });
            if !ctx {
                let mut inner_out = Vec::new();
                let mut inner_clips = clips.clone();
                hit_flow(c, fixed, sdy, port, &mut inner_clips, &mut inner_out, deferred);
                deferred[order].collected = Some(inner_out);
            }
        } else if inline_children.contains(&i) {
            later.push(c);
        } else {
            hit_flow(c, fixed, sdy, port, clips, out, deferred);
        }
    }
    for c in later {
        hit_flow(c, fixed, sdy, port, clips, out, deferred);
    }
    if clip {
        clips.pop();
    }
}

fn hit_context<'a>(b: &'a LayoutBox, fixed: bool, sdy: f32, port: HitPort, clips: &[Rect], out: &mut Vec<HitEntry<'a>>) {
    let mut deferred = Vec::new();
    let mut flow = Vec::new();
    let mut cl = clips.to_vec();
    hit_flow(b, fixed, sdy, port, &mut cl, &mut flow, &mut deferred);
    deferred.sort_by(|a, b| a.z.cmp(&b.z).then(a.order.cmp(&b.order)));
    let (neg, pos): (Vec<_>, Vec<_>) = deferred.into_iter().partition(|d| d.z < 0);
    let emit = |d: HitDeferred<'a>, out: &mut Vec<HitEntry<'a>>| match d.collected {
        Some(mut items) => out.append(&mut items),
        None => hit_context(d.b, d.fixed, d.sdy, port, &d.clips, out),
    };
    // The context box itself is the first flow entry: it paints below
    // negative z-index children.
    let mut flow = flow.into_iter();
    if let Some(first) = flow.next() {
        out.push(first);
    }
    for d in neg {
        emit(d, out);
    }
    out.extend(flow);
    for d in pos {
        emit(d, out);
    }
}

/// Find the deepest node under a document-space point.
pub fn hit_test(root: &LayoutBox, x: f32, y: f32, scroll_y: f32, viewport_h: f32) -> Option<crate::dom::NodeId> {
    let mut entries = Vec::new();
    hit_context(root, false, 0.0, HitPort { scroll_y, h: viewport_h }, &[], &mut entries);
    for e in entries.iter().rev() {
        let b = e.b;
        // Fixed boxes are laid out in viewport space.
        let (px, py) = if e.fixed { (x, y) } else { (x, y + scroll_y) };
        if !e.clips.iter().all(|c| c.contains(px, py)) {
            continue;
        }
        // Sticky boxes are drawn shifted from where they were laid out.
        let py = py - e.sdy;
        // Hidden and pointer-events: none boxes let the mouse through to what is below.
        if b.style.visibility_hidden || b.style.pointer_events_none {
            continue;
        }
        if let Some(ifc) = &b.ifc {
            for l in &b.lines {
                for f in &l.frags {
                    if let Frag::Text { x: fx, baseline, w, ts, node, .. } = f {
                        let m = ifc.text_styles[*ts as usize].metrics;
                        let r = Rect::new(*fx, baseline - m.ascent, *w, m.ascent + m.descent);
                        if r.contains(px, py) {
                            return Some(*node);
                        }
                    }
                    if let Frag::Span { rect, span, .. } = f {
                        if rect.contains(px, py) {
                            if let Some(n) = ifc.spans[*span as usize].node {
                                return Some(n);
                            }
                        }
                    }
                }
            }
        }
        if b.node.is_some() && b.border_box().contains(px, py) {
            return b.node;
        }
    }
    None
}
