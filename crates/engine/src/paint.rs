// SPDX-License-Identifier: AGPL-3.0-or-later
//! Display list generation (CSS 2.1 Appendix E painting order, simplified).

use std::sync::Arc;

use crate::font::{FaceId, ShapedGlyph};
use crate::layout::*;
use crate::style::*;
use crate::values::Color;

/// Corner radii everywhere: a positive value is a circle's radius, a
/// negative one packs an ellipse (see [`pack_radius`]).
pub type Radii = [f32; 4];

/// The shape of a gradient, relative to the top left of its rectangle.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum GradShape {
    /// Direction in degrees (0 = up, clockwise).
    Linear(f32),
    /// Centre and radii at stop position 1.
    Radial { cx: f32, cy: f32, rx: f32, ry: f32 },
    /// Centre and start angle in degrees.
    Conic { cx: f32, cy: f32, from: f32 },
}

/// A gradient that fills text (`background-clip: text`).
#[derive(Debug, Clone, PartialEq)]
pub struct GradFill {
    pub rect: Rect,
    pub shape: GradShape,
    pub stops: Arc<[(Color, f32)]>,
}

#[derive(Debug, Clone)]
pub enum DisplayItem {
    /// A filled (optionally rounded) rectangle. `blur` softens the edge (shadows).
    Rect { rect: Rect, color: Color, radii: Radii, blur: f32 },
    /// A box-shadow. Outer: a blurred rounded rect with `hole` (the
    /// element's border box) cut out. Inset: `rect` (the padding box)
    /// except the blurred `hole`.
    Shadow { rect: Rect, color: Color, radii: Radii, blur: f32, hole: Rect, hole_radii: Radii, inset: bool },
    /// A uniform rounded border ring.
    Ring { rect: Rect, color: Color, radii: Radii, width: f32 },
    /// `blur` is for text shadows. `fill` replaces the colour.
    Glyphs { x: f32, y: f32, size: f32, color: Color, glyphs: Arc<[ShapedGlyph]>, synthetic_bold: bool, synthetic_italic: bool, blur: f32, fill: Option<Arc<GradFill>> },
    /// The URL may carry effects (see [`fx_url`]).
    Image { rect: Rect, url: Arc<str>, radii: Radii, opacity: f32 },
    /// `color` shaped by the alpha of image `url` (CSS mask-image icons).
    MaskImage { rect: Rect, url: Arc<str>, color: Color },
    Gradient { rect: Rect, shape: GradShape, stops: Arc<[(Color, f32)]>, radii: Radii, blur: f32 },
    PushClip(Rect),
    /// Clip to a rounded box, or with `ring` > 0 to its border of that width.
    PushRoundClip { rect: Rect, radii: Radii, ring: f32 },
    /// Ends either kind of clip.
    PopClip,
    /// Items until `PopMask` are multiplied by the alpha of image `url`
    /// drawn at `rect` (an image, or `raccoon-svg:` + SVG source).
    PushMask { rect: Rect, url: Arc<str> },
    PopMask,
    /// Items until `EndFixed` do not scroll.
    BeginFixed,
    EndFixed,
    /// Items until `EndSticky` move by the sticky shift for the current
    /// page scroll (position: sticky against the viewport).
    BeginSticky(crate::layout::Sticky),
    EndSticky,
    /// Items until `PopTransform` go through the matrix (a b c d e f).
    PushTransform([f32; 6]),
    PopTransform,
    /// The document of `<iframe>` `node` goes here. The browser replaces it
    /// with the frame's own items (see [`embed`]) before drawing.
    Frame { rect: Rect, node: u32 },
}

/// Append the items of a framed document, scrolled by `scroll_y`, to `out`
/// so that they show in `rect`.
pub fn embed(out: &mut Vec<DisplayItem>, rect: Rect, list: &DisplayList, scroll_y: f32) {
    let shift = |dx: f32, dy: f32| DisplayItem::PushTransform([1.0, 0.0, 0.0, 1.0, dx, dy]);
    out.push(DisplayItem::PushClip(rect));
    if !list.clear {
        out.push(DisplayItem::Rect { rect, color: list.background, radii: [0.0; 4], blur: 0.0 });
    }
    out.push(shift(rect.x, rect.y - scroll_y));
    for it in &list.items {
        out.push(match it {
            // Fixed and sticky are relative to the frame, not to the page
            // it is in, so they become plain shifts.
            DisplayItem::BeginFixed => shift(0.0, scroll_y),
            DisplayItem::BeginSticky(st) => shift(0.0, st.shift(scroll_y, rect.h)),
            DisplayItem::EndFixed | DisplayItem::EndSticky => DisplayItem::PopTransform,
            it => it.clone(),
        });
    }
    out.push(DisplayItem::PopTransform);
    out.push(DisplayItem::PopClip);
}

/// Prefix of images described by their SVG source.
pub const SVG_SCHEME: &str = "raccoon-svg:";
/// Prefix of images with filters applied: `raccoon-fx:BLUR,M1,..,M12|URL`
/// (BLUR relative to the natural size's width; the matrix may be missing).
pub const FX_SCHEME: &str = "raccoon-fx:";

/// The key of image `url` blurred by `blur` (a fraction of its width) and
/// passed through a colour matrix.
pub fn fx_url(url: &str, blur: f32, matrix: Option<&[f32; 12]>) -> Arc<str> {
    let mut o = format!("{FX_SCHEME}{blur:.5}");
    for v in matrix.into_iter().flatten() {
        o.push_str(&format!(",{v:.4}"));
    }
    o.push('|');
    o.push_str(url);
    o.into()
}

/// The parts of an [`fx_url`].
pub fn parse_fx_url(url: &str) -> Option<(f32, Option<[f32; 12]>, &str)> {
    let (head, inner) = url.strip_prefix(FX_SCHEME)?.split_once('|')?;
    let v: Vec<f32> = head.split(',').filter_map(|x| x.parse().ok()).collect();
    let m = v.get(1..13).and_then(|m| <[f32; 12]>::try_from(m).ok());
    Some((*v.first()?, m, inner))
}

/// One number for a corner's two radii, as the shaders expect: the radius
/// if they are equal, else -(4 rx * 4096 + 4 ry).
pub fn pack_radius(rx: f32, ry: f32) -> f32 {
    if rx <= 0.0 || ry <= 0.0 {
        return 0.0;
    }
    if (rx - ry).abs() < 0.25 {
        return (rx + ry) / 2.0;
    }
    let q = |v: f32| (v * 4.0).round().clamp(1.0, 4095.0);
    -(q(rx) * 4096.0 + q(ry))
}

pub fn unpack_radius(r: f32) -> (f32, f32) {
    if r >= 0.0 {
        return (r, r);
    }
    let k = (-r / 4096.0).floor();
    (k / 4.0, (-r - k * 4096.0) / 4.0)
}

fn paint_radius(r: f32) -> f32 {
    let (x, y) = unpack_radius(r);
    x.max(y)
}

/// Multiply (possibly packed) radii.
pub fn scale_radii(r: Radii, k: f32) -> Radii {
    r.map(|r| {
        if r >= 0.0 {
            return r * k;
        }
        let (x, y) = unpack_radius(r);
        pack_radius(x * k, y * k)
    })
}

/// Radii of a box grown (or shrunk, d < 0) by `d` on every side.
fn grow_radii(r: Radii, d: [f32; 4]) -> Radii {
    // d: top, right, bottom, left.
    let side = [(d[3], d[0]), (d[1], d[0]), (d[1], d[2]), (d[3], d[2])];
    std::array::from_fn(|i| {
        let (x, y) = unpack_radius(r[i]);
        if x <= 0.0 || y <= 0.0 { 0.0 } else { pack_radius(x + side[i].0, y + side[i].1) }
    })
}

#[derive(Debug, Clone, Default)]
pub struct DisplayList {
    pub items: Vec<DisplayItem>,
    pub background: Color,
    /// The page has no background of its own (a frame then shows what is
    /// behind it).
    pub clear: bool,
}

/// Text to highlight (selected or found): frag address → (x0, x1,
/// background, text colour) of each part.
pub type SelPaint = std::collections::HashMap<usize, Vec<(f32, f32, Color, Option<Color>)>>;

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
    /// Backgrounds of the enclosing `background-clip: text` element, which
    /// fill its text: bottom layer first.
    text_layers: Vec<TextLayer>,
}

#[derive(Clone)]
enum TextLayer {
    Color(Color),
    Grad(Arc<GradFill>),
}

/// An overflow clip: the padding box and its corner radii.
#[derive(Clone, Copy)]
struct Clip {
    rect: Rect,
    radii: Radii,
    /// Applies to `position: absolute` boxes below, too: the clipping box
    /// is, or is around, their containing block.
    abs: bool,
}

/// The clips that apply to `c`, of those that its parent is under. What is
/// placed against a box further out is not clipped by the boxes between
/// (CSS 2.1 §11.1.1); fixed boxes only by the viewport.
fn clips_for(c: &LayoutBox, clips: &[Clip]) -> Vec<Clip> {
    match c.style.position {
        Position::Fixed => Vec::new(),
        Position::Absolute => clips.iter().filter(|k| k.abs).copied().collect(),
        _ => clips.to_vec(),
    }
}

impl Clip {
    fn item(&self) -> DisplayItem {
        if self.radii.iter().all(|r| *r == 0.0) {
            DisplayItem::PushClip(self.rect)
        } else {
            DisplayItem::PushRoundClip { rect: self.rect, radii: self.radii, ring: 0.0 }
        }
    }
}

/// The boxes backgrounds are placed in.
struct BgArea {
    border: Rect,
    padding: Rect,
    content: Rect,
    radii: Radii,
}

impl BgArea {
    fn of(b: &LayoutBox) -> BgArea {
        let bb = b.border_box();
        BgArea { border: bb, padding: b.padding_box(), content: b.content, radii: radii_of(b, &bb) }
    }
    fn pick(&self, which: BgBox) -> Rect {
        match which {
            BgBox::Border | BgBox::Text => self.border,
            BgBox::Padding => self.padding,
            BgBox::Content => self.content,
        }
    }
    fn radii_for(&self, r: &Rect) -> Radii {
        let bb = &self.border;
        grow_radii(self.radii, [bb.y - r.y, r.right() - bb.right(), r.bottom() - bb.bottom(), bb.x - r.x])
    }
}

struct Deferred<'a> {
    z: i32,
    order: usize,
    b: &'a LayoutBox,
    opacity: f32,
    clips: Vec<Clip>,
    /// For a positioned box that does not form a stacking context
    /// (`z-index: auto`): its own content, already painted. Its positioned
    /// descendants were added to the enclosing context's list instead.
    painted: Option<DisplayList_>,
}

type DisplayList_ = Vec<DisplayItem>;

/// The `clip` property, where it applies.
fn clip_rect_of(s: &ComputedStyle) -> Option<&ClipPath> {
    s.clip_rect.as_deref().filter(|_| matches!(s.position, Position::Absolute | Position::Fixed))
}

/// Whether a box forms its own stacking context (CSS 2.1 §9.9.1 plus the
/// common modern triggers): positioned with a z-index, fixed or sticky,
/// translucent, transformed, filtered, clipped or masked.
fn forms_stacking_context(b: &LayoutBox) -> bool {
    let s = &b.style;
    (s.is_positioned() && s.z_index.is_some())
        || matches!(s.position, Position::Fixed | Position::Sticky)
        || s.opacity < 1.0
        || b.fixed
        || s.translate.is_some()
        || matrix_of(b).is_some()
        || s.clip_path.is_some()
        || clip_rect_of(s).is_some()
        || s.filter.is_some()
        || s.masked
        || s.isolate
}

/// Whether a box is painted in its stacking context's z-order pass
/// instead of in the normal flow.
fn paints_deferred(b: &LayoutBox) -> bool {
    b.style.is_positioned() || forms_stacking_context(b)
}

/// The transform of a box without its translation (which layout applied),
/// as a matrix in page coordinates.
fn matrix_of(b: &LayoutBox) -> Option<[f32; 6]> {
    let s = &b.style;
    let (deg, scale, skew) = (s.rotation(), s.scale(), s.transform_skew);
    if deg == 0.0 && scale.is_none() && skew == (0.0, 0.0) {
        return None;
    }
    let (sn, cs) = deg.to_radians().sin_cos();
    let (sx, sy) = scale.unwrap_or((1.0, 1.0));
    let (kx, ky) = (skew.0.to_radians().tan(), skew.1.to_radians().tan());
    // rotate * skew * scale
    let m = [(cs - sn * ky) * sx, (sn + cs * ky) * sx, (cs * kx - sn) * sy, (sn * kx + cs) * sy];
    let bb = b.border_box();
    let (ox, oy) = (bb.x + s.transform_origin.0.resolve(bb.w), bb.y + s.transform_origin.1.resolve(bb.h));
    Some([m[0], m[1], m[2], m[3], ox - m[0] * ox - m[2] * oy, oy - m[1] * ox - m[3] * oy])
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
/// Repeating gradients are unrolled over 0..`end`.
fn resolve_stops(stops: &[(Color, Option<crate::values::Len>)], len: f32, repeating: bool, end: f32) -> Vec<(Color, f32)> {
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
    let copies = (end / period).ceil() as i32 + 2;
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

/// A gradient over a w x h box: its shape and stops.
fn resolve_gradient(kind: &GradientKind, stops: &[(Color, Option<crate::values::Len>)], repeating: bool, w: f32, h: f32) -> (GradShape, Vec<(Color, f32)>) {
    match *kind {
        GradientKind::Linear { angle_deg, corner } => {
            // `to <corner>`: the 50% line runs through the other corners.
            let angle = corner.map_or(angle_deg, |(dx, dy)| (dx * h).atan2(-dy * w).to_degrees());
            (GradShape::Linear(angle), resolve_stops(stops, gradient_length(angle, w, h), repeating, 1.0))
        }
        GradientKind::Conic { from_deg, pos } => {
            let shape = GradShape::Conic { cx: pos.0.resolve(w), cy: pos.1.resolve(h), from: from_deg };
            (shape, resolve_stops(stops, 1.0, repeating, 1.0))
        }
        GradientKind::Radial { circle, size, pos } => {
            let (cx, cy) = (pos.0.resolve(w), pos.1.resolve(h));
            let (l, r, t, b) = (cx.abs(), (w - cx).abs(), cy.abs(), (h - cy).abs());
            let near = (l.min(r), t.min(b));
            let far = (l.max(r), t.max(b));
            let (rx, ry) = match (size, circle) {
                (RadialSize::Explicit(x, y), false) => (x.resolve(w), y.resolve(h)),
                (RadialSize::Explicit(x, _), true) => (x.resolve(w), x.resolve(w)),
                (RadialSize::ClosestSide, false) => near,
                (RadialSize::ClosestSide, true) => (near.0.min(near.1), near.0.min(near.1)),
                (RadialSize::FarthestSide, false) => far,
                (RadialSize::FarthestSide, true) => (far.0.max(far.1), far.0.max(far.1)),
                // The ellipse through the corner with the sides' ratio.
                (RadialSize::ClosestCorner, false) => (near.0 * std::f32::consts::SQRT_2, near.1 * std::f32::consts::SQRT_2),
                (RadialSize::FarthestCorner, false) => (far.0 * std::f32::consts::SQRT_2, far.1 * std::f32::consts::SQRT_2),
                (RadialSize::ClosestCorner, true) => (near.0.hypot(near.1), near.0.hypot(near.1)),
                (RadialSize::FarthestCorner, true) => (far.0.hypot(far.1), far.0.hypot(far.1)),
            };
            let (rx, ry) = (rx.max(0.01), ry.max(0.01));
            // Positions are scaled so that 1 is the box's farthest corner:
            // the renderer treats stops past 1.5 as endless.
            let end = (far.0 / rx).hypot(far.1 / ry).max(1.0);
            let st = resolve_stops(stops, rx, repeating, end).into_iter().map(|(c, p)| (c, p / end)).collect();
            (GradShape::Radial { cx, cy, rx: rx * end, ry: ry * end }, st)
        }
    }
}

/// Corner radii of a border box: percentages of its sides, reduced
/// together when neighbours overlap (CSS Backgrounds §5.5).
fn style_radii(s: &ComputedStyle, rect: &Rect) -> Radii {
    let mut r: [(f32, f32); 4] = std::array::from_fn(|i| {
        let (x, y) = (s.border_radius[i].resolve(rect.w).clamp(0.0, 1e6), s.border_radius_y[i].resolve(rect.h).clamp(0.0, 1e6));
        if x <= 0.0 || y <= 0.0 { (0.0, 0.0) } else { (x, y) }
    });
    let mut f = 1.0f32;
    for (sum, len) in [(r[0].0 + r[1].0, rect.w), (r[3].0 + r[2].0, rect.w), (r[0].1 + r[3].1, rect.h), (r[1].1 + r[2].1, rect.h)] {
        if sum > len {
            f = f.min(len.max(0.0) / sum);
        }
    }
    for v in &mut r {
        *v = (v.0 * f, v.1 * f);
    }
    r.map(|(x, y)| pack_radius(x, y))
}

fn radii_of(b: &LayoutBox, rect: &Rect) -> Radii {
    style_radii(&b.style, rect)
}

/// SVG source (as an image URL) of a w x h mask with `body` in white.
fn svg_mask(w: f32, h: f32, body: &str) -> Arc<str> {
    format!("{SVG_SCHEME}<svg xmlns='http://www.w3.org/2000/svg' width='{w:.2}' height='{h:.2}'>{body}</svg>").into()
}

/// A gradient mask as SVG (conic gradients cannot be expressed).
fn svg_gradient_mask(shape: GradShape, stops: &[(Color, f32)], w: f32, h: f32) -> Option<Arc<str>> {
    let mut st = String::new();
    for (c, p) in stops {
        st.push_str(&format!("<stop offset='{p:.4}' stop-color='#fff' stop-opacity='{:.4}'/>", c.a as f32 / 255.0));
    }
    let def = match shape {
        GradShape::Linear(deg) => {
            let (sn, cs) = deg.to_radians().sin_cos();
            let l = gradient_length(deg, w, h) / 2.0;
            let (cx, cy) = (w / 2.0, h / 2.0);
            format!("<linearGradient id='g' gradientUnits='userSpaceOnUse' x1='{:.3}' y1='{:.3}' x2='{:.3}' y2='{:.3}'>{st}</linearGradient>", cx - sn * l, cy + cs * l, cx + sn * l, cy - cs * l)
        }
        GradShape::Radial { cx, cy, rx, ry } => {
            format!("<radialGradient id='g' gradientUnits='userSpaceOnUse' cx='0' cy='0' r='1' gradientTransform='matrix({rx:.3} 0 0 {ry:.3} {cx:.3} {cy:.3})'>{st}</radialGradient>")
        }
        GradShape::Conic { .. } => return None,
    };
    Some(svg_mask(w, h, &format!("{def}<rect width='{w:.2}' height='{h:.2}' fill='url(#g)'/>")))
}

fn matrix_color(c: Color, m: &[f32; 12]) -> Color {
    let v = [c.r as f32 / 255.0, c.g as f32 / 255.0, c.b as f32 / 255.0];
    let f = |i: usize| ((m[i] * v[0] + m[i + 1] * v[1] + m[i + 2] * v[2] + m[i + 3]) * 255.0).round().clamp(0.0, 255.0) as u8;
    Color::rgba(f(0), f(4), f(8), c.a)
}

/// Apply CSS filters to the painted items of a subtree. Blurs are applied
/// to each item by itself, which is exact for a single shape.
/// A linear gradient larger than the box it is clipped to becomes one of
/// the box's size, so that a blur is not cut off at the box.
fn uncrop_gradients(items: &mut Vec<DisplayItem>, start: usize) {
    let mut i = start;
    while i + 2 < items.len() {
        let clip = match &items[i] {
            DisplayItem::PushClip(r) => Some((*r, [0.0; 4])),
            DisplayItem::PushRoundClip { rect, radii, ring } if *ring <= 0.0 => Some((*rect, *radii)),
            _ => None,
        };
        if let (Some((to, radii)), DisplayItem::Gradient { rect, shape: GradShape::Linear(deg), stops, blur, .. }, DisplayItem::PopClip) = (clip, &items[i + 1], &items[i + 2]) {
            let covers = rect.x <= to.x + 0.1 && rect.y <= to.y + 0.1 && rect.right() >= to.right() - 0.1 && rect.bottom() >= to.bottom() - 0.1;
            let (sn, cs) = deg.to_radians().sin_cos();
            let len = |r: &Rect| (r.w * sn).abs() + (r.h * cs).abs();
            let (a, b) = (len(rect), len(&to));
            if covers && a > 0.0 && b > 0.0 {
                let mid = |r: &Rect| (r.x + r.w / 2.0) * sn - (r.y + r.h / 2.0) * cs;
                let shift = (mid(&to) - mid(rect)) / a;
                let stops = stops.iter().map(|(c, p)| (*c, (p - 0.5 - shift) * a / b + 0.5)).collect();
                let g = DisplayItem::Gradient { rect: to, shape: GradShape::Linear(*deg), stops, radii, blur: *blur };
                items.splice(i..i + 3, [g]);
            }
        }
        i += 1;
    }
}

fn apply_filters(items: &mut Vec<DisplayItem>, start: usize, filters: &[Filter]) {
    for f in filters {
        match f {
            Filter::Blur(r) if *r > 0.0 => {
                uncrop_gradients(items, start);
                for it in &mut items[start..] {
                    match it {
                        // An edge blur of 2 sigma, as in box-shadow.
                        DisplayItem::Rect { blur, .. } | DisplayItem::Gradient { blur, .. } | DisplayItem::Shadow { blur, .. } | DisplayItem::Glyphs { blur, .. } => *blur += r * 2.0,
                        DisplayItem::Image { rect, url, .. } | DisplayItem::MaskImage { rect, url, .. } => *url = fx_url(url, r / rect.w.max(1.0), None),
                        _ => {}
                    }
                }
            }
            Filter::Blur(_) => {}
            Filter::Opacity(o) => {
                for it in &mut items[start..] {
                    map_colors(it, &|c| c.with_alpha_mul(*o));
                    if let DisplayItem::Image { opacity, .. } = it {
                        *opacity *= o;
                    }
                }
            }
            Filter::Matrix(_) | Filter::Hue(_) => {
                let m = &match f {
                    Filter::Matrix(m) => *m,
                    // Images are filtered once per matrix: whole degrees do.
                    Filter::Hue(d) => crate::style::hue_matrix(d.round()),
                    _ => unreachable!(),
                };
                for it in &mut items[start..] {
                    map_colors(it, &|c| matrix_color(c, m));
                    if let DisplayItem::Image { url, .. } = it {
                        *url = fx_url(url, 0.0, Some(m));
                    }
                }
            }
            Filter::DropShadow(color, dx, dy, sigma) => {
                // A standard deviation: half of what box-shadow calls blur.
                let blur = &(sigma * 2.0);
                let a = |c: Color| color.with_alpha_mul(c.a as f32 / 255.0);
                let mut sh: Vec<DisplayItem> = Vec::with_capacity(items.len() - start + 2);
                sh.push(DisplayItem::PushTransform([1.0, 0.0, 0.0, 1.0, *dx, *dy]));
                for it in &items[start..] {
                    let mut it = it.clone();
                    map_colors(&mut it, &a);
                    match &mut it {
                        DisplayItem::Rect { blur: b, .. } | DisplayItem::Gradient { blur: b, .. } | DisplayItem::Shadow { blur: b, .. } | DisplayItem::Glyphs { blur: b, .. } => *b += blur,
                        DisplayItem::Image { rect, url, opacity, .. } => {
                            let url = if *blur > 0.0 { fx_url(url, blur / 2.0 / rect.w.max(1.0), None) } else { url.clone() };
                            it = DisplayItem::MaskImage { rect: *rect, url, color: color.with_alpha_mul(*opacity) };
                        }
                        DisplayItem::MaskImage { rect, url, .. } if *blur > 0.0 => *url = fx_url(url, blur / 2.0 / rect.w.max(1.0), None),
                        _ => {}
                    }
                    sh.push(it);
                }
                sh.push(DisplayItem::PopTransform);
                items.splice(start..start, sh);
            }
        }
    }
}

fn map_colors(it: &mut DisplayItem, f: &dyn Fn(Color) -> Color) {
    match it {
        DisplayItem::Rect { color, .. } | DisplayItem::Shadow { color, .. } | DisplayItem::Ring { color, .. } | DisplayItem::MaskImage { color, .. } => *color = f(*color),
        DisplayItem::Glyphs { color, fill, .. } => {
            *color = f(*color);
            if let Some(g) = fill {
                *g = Arc::new(GradFill { stops: g.stops.iter().map(|(c, p)| (f(*c), *p)).collect(), ..(**g).clone() });
            }
        }
        DisplayItem::Gradient { stops, .. } => *stops = stops.iter().map(|(c, p)| (f(*c), *p)).collect(),
        _ => {}
    }
}

/// The size of a background (or mask) image with natural size `nat`.
fn sized(size: BackgroundSize, (iw, ih): (f32, f32), o: &Rect) -> (f32, f32) {
    match size {
        BackgroundSize::Auto => (iw, ih),
        BackgroundSize::Cover => {
            let k = (o.w / iw).max(o.h / ih);
            (iw * k, ih * k)
        }
        BackgroundSize::Contain => {
            let k = (o.w / iw).min(o.h / ih);
            (iw * k, ih * k)
        }
        BackgroundSize::Explicit(w, h) => match (w.map(|l| l.resolve(o.w)), h.map(|l| l.resolve(o.h))) {
            (Some(w), Some(h)) => (w, h),
            (Some(w), None) => (w, w * ih / iw),
            (None, Some(h)) => (h * iw / ih, h),
            (None, None) => (iw, ih),
        },
    }
}

/// Gradients have no natural size: they fill the box unless sized.
fn gradient_tile(size: BackgroundSize, o: &Rect) -> (f32, f32) {
    match size {
        BackgroundSize::Explicit(w, h) => (w.map_or(o.w, |l| l.resolve(o.w)), h.map_or(o.h, |l| l.resolve(o.h))),
        _ => (o.w, o.h),
    }
}

/// An icon drawn as a plain colour through a mask image: painted directly,
/// with no mask around the subtree.
fn mask_is_icon(b: &LayoutBox) -> bool {
    let s = &b.style;
    s.masked && s.mask_image.is_some() && !s.mask_ring && b.children.is_empty() && b.lines.is_empty() && !s.has_background_image() && matches!(b.kind, BoxKind::Block) && s.border_width.iter().all(|w| *w == 0.0)
}

impl<'a> Painter<'a> {
    fn paint_background(&mut self, b: &LayoutBox, opacity: f32) {
        let s = &b.style;
        if s.visibility_hidden {
            return;
        }
        let mut area = BgArea::of(b);
        if b.node.is_some() && b.node == self.canvas_src {
            self.paint_border(b, &area.border, area.radii, opacity);
            return;
        }
        if let Some(Widget::Fieldset { line_y, .. }) = &b.widget {
            let bb = &mut area.border;
            *bb = Rect::new(bb.x, *line_y, bb.w, (bb.bottom() - line_y).max(0.0));
        }
        let bb = area.border;
        if bb.w <= 0.0 && bb.h <= 0.0 {
            return;
        }
        let radii = area.radii;
        if mask_is_icon(b) {
            if let Some(url) = &s.mask_image {
                let color = s.background_color.with_alpha_mul(opacity);
                if !color.is_transparent() {
                    self.paint_mask(b, url, color);
                }
            }
            return;
        }
        self.paint_box_layers(s, &area, opacity);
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

    /// Shadows, background colour and background images of a box.
    fn paint_box_layers(&mut self, s: &ComputedStyle, area: &BgArea, opacity: f32) {
        let (bb, radii) = (area.border, area.radii);
        for sh in s.box_shadow.iter().rev().filter(|sh| !sh.inset) {
            let r = Rect::new(bb.x + sh.x - sh.spread, bb.y + sh.y - sh.spread, bb.w + 2.0 * sh.spread, bb.h + 2.0 * sh.spread);
            if r.w <= 0.0 || r.h <= 0.0 {
                continue;
            }
            self.out.push(DisplayItem::Shadow {
                rect: r,
                color: sh.color.with_alpha_mul(opacity),
                radii: grow_radii(radii, [sh.spread; 4]),
                blur: sh.blur,
                hole: bb,
                hole_radii: radii,
                inset: false,
            });
        }
        let last = s.background_clip.last().copied().unwrap_or(BgBox::Border);
        if !s.background_color.is_transparent() && last != BgBox::Text {
            let mut r = area.pick(last);
            let hides = |i: usize| s.border_style[i] == BorderStyle::Solid && s.border_px(i) >= 1.0 && s.border_color[i].unwrap_or(s.color).a == 255;
            if last == BgBox::Border && radii.iter().any(|r| *r != 0.0) && (0..4).all(hides) {
                // Under an opaque border the colour would shine through the
                // soft edge of the round corners.
                let w: [f32; 4] = std::array::from_fn(|i| s.border_px(i) / 2.0);
                r = Rect::new(r.x + w[3], r.y + w[0], (r.w - w[1] - w[3]).max(0.0), (r.h - w[0] - w[2]).max(0.0));
            }
            self.out.push(DisplayItem::Rect { rect: r, color: s.background_color.with_alpha_mul(opacity), radii: area.radii_for(&r), blur: 0.0 });
        }
        for layer in s.background_layers() {
            if layer.clip == BgBox::Text {
                continue;
            }
            let origin = area.pick(layer.origin);
            match layer.image {
                BackgroundImage::Url(u) => {
                    let Some(nat) = self.images.image_size(u).filter(|(w, h)| *w > 0.0 && *h > 0.0) else { continue };
                    let (tw, th) = sized(layer.size, nat, &origin);
                    let url: Arc<str> = Arc::from(u.as_str());
                    self.tile(&layer, area, tw, th, &mut |rect, radii| DisplayItem::Image { rect, url: url.clone(), radii, opacity });
                }
                BackgroundImage::Gradient { kind, stops, repeating } => {
                    if stops.iter().all(|(c, _)| c.a == 0) {
                        continue;
                    }
                    let (tw, th) = gradient_tile(layer.size, &origin);
                    let (shape, stops) = resolve_gradient(kind, stops, *repeating, tw, th);
                    let stops: Arc<[(Color, f32)]> = stops.into_iter().map(|(c, p)| (c.with_alpha_mul(opacity), p)).collect();
                    self.tile(&layer, area, tw, th, &mut |rect, radii| DisplayItem::Gradient { rect, shape, stops: stops.clone(), radii, blur: 0.0 });
                }
                BackgroundImage::None => {}
            }
        }
        let pb = area.padding;
        for sh in s.box_shadow.iter().rev().filter(|sh| sh.inset) {
            let hole = Rect::new(pb.x + sh.x + sh.spread, pb.y + sh.y + sh.spread, (pb.w - 2.0 * sh.spread).max(0.0), (pb.h - 2.0 * sh.spread).max(0.0));
            let inner = area.radii_for(&pb);
            self.out.push(DisplayItem::Shadow {
                rect: pb,
                color: sh.color.with_alpha_mul(opacity),
                radii: inner,
                blur: sh.blur,
                hole,
                hole_radii: grow_radii(inner, [-sh.spread; 4]),
                inset: true,
            });
        }
    }

    /// What fills the text of a `background-clip: text` element (bottom
    /// layer first); empty for other elements.
    fn text_layers_of(&self, s: &ComputedStyle, area: &BgArea, opacity: f32) -> Vec<TextLayer> {
        let mut out = Vec::new();
        if !s.background_clip.contains(&BgBox::Text) {
            return out;
        }
        if s.background_clip.last() == Some(&BgBox::Text) && !s.background_color.is_transparent() {
            out.push(TextLayer::Color(s.background_color.with_alpha_mul(opacity)));
        }
        for layer in s.background_layers().filter(|l| l.clip == BgBox::Text) {
            if let BackgroundImage::Gradient { kind, stops, repeating } = layer.image {
                let o = area.pick(layer.origin);
                let (tw, th) = gradient_tile(layer.size, &o);
                if tw < 0.5 || th < 0.5 {
                    continue;
                }
                let (shape, stops) = resolve_gradient(kind, stops, *repeating, tw, th);
                let rect = Rect::new(o.x + layer.position.0.resolve(o.w - tw), o.y + layer.position.1.resolve(o.h - th), tw, th);
                out.push(TextLayer::Grad(Arc::new(GradFill { rect, shape, stops: stops.into_iter().map(|(c, p)| (c.with_alpha_mul(opacity), p)).collect() })));
            }
        }
        out
    }

    /// Start the clips and masks of a box's `clip-path` and `mask`.
    /// Returns the items that end them.
    fn begin_clips(&mut self, b: &LayoutBox) -> Vec<DisplayItem> {
        let s = &b.style;
        let bb = b.border_box();
        let mut ends = Vec::new();
        for cp in [s.clip_path.as_deref(), clip_rect_of(s)].into_iter().flatten() {
            let at = |p: &(crate::values::Len, crate::values::Len)| (p.0.resolve(bb.w), p.1.resolve(bb.h));
            let oval = |(cx, cy): (f32, f32), rx: f32, ry: f32| {
                let r = pack_radius(rx, ry);
                DisplayItem::PushRoundClip { rect: Rect::new(bb.x + cx - rx, bb.y + cy - ry, rx * 2.0, ry * 2.0), radii: [r; 4], ring: 0.0 }
            };
            let near = |(cx, cy): (f32, f32)| (cx.min(bb.w - cx).max(0.0), cy.min(bb.h - cy).max(0.0));
            let mask = |body: String| DisplayItem::PushMask { rect: bb, url: svg_mask(bb.w, bb.h, &body) };
            let item = match cp {
                ClipPath::Rect(e) => {
                    let at = |i: usize, own: f32| e[i].map_or(own, |l| l.resolve(0.0));
                    let (t, r, b, l) = (at(0, 0.0), at(1, bb.w), at(2, bb.h), at(3, 0.0));
                    DisplayItem::PushClip(Rect::new(bb.x + l, bb.y + t, (r - l).max(0.0), (b - t).max(0.0)))
                }
                ClipPath::Inset(i, r) => {
                    let (t, rt, bt, l) = (i[0].resolve(bb.h), i[1].resolve(bb.w), i[2].resolve(bb.h), i[3].resolve(bb.w));
                    let rect = Rect::new(bb.x + l, bb.y + t, (bb.w - l - rt).max(0.0), (bb.h - t - bt).max(0.0));
                    let lim = rect.w.min(rect.h) / 2.0;
                    Clip { rect, radii: r.map(|x| x.resolve(bb.w).clamp(0.0, lim)), abs: false }.item()
                }
                ClipPath::Circle(r, p) => {
                    let c = at(p);
                    let r = r.map_or(near(c).0.min(near(c).1), |r| r.resolve((bb.w * bb.w + bb.h * bb.h).sqrt() / std::f32::consts::SQRT_2));
                    oval(c, r, r)
                }
                ClipPath::Ellipse(r, p) => {
                    let c = at(p);
                    let (rx, ry) = r.map_or(near(c), |r| (r.0.resolve(bb.w), r.1.resolve(bb.h)));
                    oval(c, rx, ry)
                }
                ClipPath::Polygon(pts) => {
                    let pts: Vec<String> = pts.iter().map(|p| at(p)).map(|(x, y)| format!("{x:.2},{y:.2}")).collect();
                    mask(format!("<polygon fill='#fff' points='{}'/>", pts.join(" ")))
                }
                ClipPath::Path(d) => {
                    // Only path data characters reach the SVG source.
                    let d: String = d.chars().filter(|c| c.is_ascii_alphanumeric() || " ,.+-".contains(*c)).collect();
                    mask(format!("<path fill='#fff' d='{d}'/>"))
                }
            };
            ends.push(if matches!(item, DisplayItem::PushMask { .. }) { DisplayItem::PopMask } else { DisplayItem::PopClip });
            self.out.push(item);
        }
        if s.mask_ring {
            // Only the ring between the two mask boxes shows.
            let area = BgArea::of(b);
            let (outer, inner) = (area.pick(s.mask_clip[1]), area.pick(s.mask_clip[0]));
            let (outer, inner) = if outer.w >= inner.w { (outer, inner) } else { (inner, outer) };
            let ring = (outer.w - inner.w).max(outer.h - inner.h) / 2.0;
            self.out.push(DisplayItem::PushRoundClip { rect: outer, radii: area.radii_for(&outer), ring });
            ends.push(DisplayItem::PopClip);
        } else if s.masked && !mask_is_icon(b) {
            let mask = match (&s.mask_gradient, &s.mask_image) {
                (Some(BackgroundImage::Gradient { kind, stops, repeating }), _) => {
                    let (shape, stops) = resolve_gradient(kind, stops, *repeating, bb.w, bb.h);
                    if stops.iter().all(|(c, _)| c.a == 255) { None } else { svg_gradient_mask(shape, &stops, bb.w, bb.h).map(|u| (bb, u)) }
                }
                (_, Some(url)) => self.images.image_size(url).filter(|(w, h)| *w > 0.0 && *h > 0.0).map(|nat| {
                    let (tw, th) = sized(s.mask_size, nat, &bb);
                    (Rect::new(bb.x + s.mask_position.0.resolve(bb.w - tw), bb.y + s.mask_position.1.resolve(bb.h - th), tw, th), Arc::from(url.as_str()))
                }),
                _ => None,
            };
            if mask.is_none() && s.mask_image.is_some() {
                // Not loaded (yet): nothing shows.
                self.out.push(DisplayItem::PushClip(Rect::new(bb.x, bb.y, 0.0, 0.0)));
                ends.push(DisplayItem::PopClip);
            }
            if let Some((rect, url)) = mask.filter(|(r, _)| r.w >= 0.5 && r.h >= 0.5) {
                self.out.push(DisplayItem::PushMask { rect, url });
                ends.push(DisplayItem::PopMask);
            }
        }
        ends.reverse();
        ends
    }

    fn paint_mask(&mut self, b: &LayoutBox, url: &str, color: Color) {
        let Some((iw, ih)) = self.images.image_size(url) else { return };
        if iw <= 0.0 || ih <= 0.0 {
            return;
        }
        let s = &b.style;
        let bb = b.border_box();
        // mask-origin defaults to border-box.
        let (tw, th) = sized(s.mask_size, (iw, ih), &bb);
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
    fn tile(&mut self, layer: &BgLayer, area: &BgArea, tw: f32, th: f32, make: &mut dyn FnMut(Rect, Radii) -> DisplayItem) {
        if tw < 0.5 || th < 0.5 {
            return;
        }
        let o = area.pick(layer.origin);
        let clip = area.pick(layer.clip);
        if clip.w <= 0.0 || clip.h <= 0.0 {
            return;
        }
        let radii = area.radii_for(&clip);
        let ox = o.x + layer.position.0.resolve(o.w - tw);
        let oy = o.y + layer.position.1.resolve(o.h - th);
        let (rx, ry) = match layer.repeat {
            BackgroundRepeat::Repeat => (true, true),
            BackgroundRepeat::RepeatX => (true, false),
            BackgroundRepeat::RepeatY => (false, true),
            BackgroundRepeat::NoRepeat => (false, false),
        };
        let near = |a: f32, b: f32| (a - b).abs() < 0.02;
        if near(ox, clip.x) && near(oy, clip.y) && near(tw, clip.w) && near(th, clip.h) {
            self.out.push(make(clip, radii));
            return;
        }
        self.out.push(Clip { rect: clip, radii, abs: false }.item());
        // The first tile touching the clip box, and where to stop.
        let range = |p: f32, lo: f32, hi: f32, t: f32, rep: bool| if rep { (p - ((p - lo) / t).ceil() * t, hi - 0.01) } else { (p, p + 0.1) };
        let (x_start, x_end) = range(ox, clip.x, clip.right(), tw, rx);
        let (y_start, y_end) = range(oy, clip.y, clip.bottom(), th, ry);
        let mut count = 0;
        let mut y = y_start;
        while y < y_end && count < 4000 {
            let mut x = x_start;
            while x < x_end && count < 4000 {
                self.out.push(make(Rect::new(x, y, tw, th), [0.0; 4]));
                count += 1;
                x += tw;
            }
            y += th;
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
        // Translucent sides must not overlap at the corners.
        let see_through = colors[0].a < 255 && s.border_style.iter().all(|st| *st == BorderStyle::Solid);
        if uniform && see_through {
            if !colors[0].is_transparent() {
                self.out.push(DisplayItem::Ring { rect: *bb, color: colors[0], radii, width: w[0] });
            }
            return;
        }
        if uniform && radii.iter().any(|r| *r != 0.0) {
            if !colors[0].is_transparent() {
                self.out.push(DisplayItem::Ring { rect: *bb, color: colors[0], radii, width: w[0] });
            }
            return;
        }
        if radii.iter().any(|r| *r != 0.0) {
            // Sides that differ: square ones, cut by the rounded shape.
            let even = w.iter().all(|x| (*x - w[0]).abs() < 0.01);
            let shown: Vec<usize> = (0..4).filter(|i| w[*i] > 0.0).collect();
            if !even && shown.iter().all(|&i| colors[i] == colors[shown[0]] && s.border_style[i] == BorderStyle::Solid) {
                // One colour, uneven widths: the area between the outer
                // and the inner rounded shape.
                if !colors[shown[0]].is_transparent() {
                    self.out.push(DisplayItem::Shadow {
                        rect: *bb,
                        color: colors[shown[0]],
                        radii,
                        blur: 0.0,
                        hole: Rect::new(bb.x + w[3], bb.y + w[0], (bb.w - w[1] - w[3]).max(0.0), (bb.h - w[0] - w[2]).max(0.0)),
                        hole_radii: grow_radii(radii, w.map(|x| -x)),
                        inset: true,
                    });
                }
                return;
            }
            self.out.push(DisplayItem::PushRoundClip { rect: *bb, radii, ring: if even { w[0] } else { 0.0 } });
            if even {
                // Deep enough to fill the inner curve of the corners too.
                let deep = radii.iter().map(|r| paint_radius(*r)).fold(w[0], f32::max).min(bb.w.min(bb.h) / 2.0);
                for i in (0..4).filter(|i| !colors[*i].is_transparent()) {
                    self.mitred_side(bb, [deep; 4], i, colors[i]);
                }
            } else {
                self.paint_border(b, bb, [0.0; 4], opacity);
            }
            self.out.push(DisplayItem::PopClip);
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
                    self.out.push(DisplayItem::Image { rect, url: Arc::from(url.as_str()), radii: [0.0; 4], opacity });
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
                    blur: 0.0,
                    fill: None,
                });
            }
            MarkerKind::Text(t) => {
                // Not shaped at layout: approximate with per-char advances.
                let face = marker_face(b);
                let mut glyphs = Vec::new();
                let mut x = 0.0;
                let f = self.fonts.face(face);
                for c in t.chars() {
                    let gid = f.glyph_index(c);
                    glyphs.push(ShapedGlyph { face, gid, x, y: 0.0 });
                    x += f.advance(gid, fs);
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
                    blur: 0.0,
                    fill: None,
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
                    let bt = s.border_px(0);
                    let bbm = s.border_px(2);
                    let bl = if *first { s.border_px(3) } else { 0.0 };
                    let br = if *last { s.border_px(1) } else { 0.0 };
                    let op = opacity * s.opacity;
                    let mut radii = style_radii(s, rect);
                    if !first {
                        (radii[0], radii[3]) = (0.0, 0.0);
                    }
                    if !last {
                        (radii[1], radii[2]) = (0.0, 0.0);
                    }
                    let inner = Rect::new(rect.x + bl, rect.y + bt, (rect.w - bl - br).max(0.0), (rect.h - bt - bbm).max(0.0));
                    self.paint_box_layers(s, &BgArea { border: *rect, padding: inner, content: inner, radii }, op);
                    let col = |i: usize| s.border_color[i].unwrap_or(s.color).with_alpha_mul(op);
                    let even = bt > 0.0 && [bbm, bl, br].iter().all(|w| (w - bt).abs() < 0.01) && (1..4).all(|i| col(i) == col(0));
                    if even && radii.iter().any(|r| *r != 0.0) {
                        self.out.push(DisplayItem::Ring { rect: *rect, color: col(0), radii, width: bt });
                        continue;
                    }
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
            if let Some(e) = &line.ellipsis {
                let tsd = &ifc.text_styles[e.ts as usize];
                let s = &tsd.style;
                let color = s.text_fill.unwrap_or(s.color).with_alpha_mul(opacity);
                if !s.visibility_hidden && !color.is_transparent() {
                    let face = self.fonts.face(tsd.face);
                    self.out.push(DisplayItem::Glyphs {
                        x: e.x,
                        y: line.baseline,
                        size: s.font_size,
                        color,
                        glyphs: e.glyphs.clone(),
                        synthetic_bold: face.synthetic_bold,
                        synthetic_italic: face.synthetic_italic,
                        blur: 0.0,
                        fill: None,
                    });
                }
            }
            for (fi, f) in line.frags.iter().enumerate() {
                if let Frag::Text { x, baseline, w, glyphs, ts, .. } = f {
                    let tsd = &ifc.text_styles[*ts as usize];
                    let s = &tsd.style;
                    let cut = line.ellipsis.as_ref().map(|e| e.cut(*x, *w, glyphs));
                    let (glyphs, end) = cut.as_ref().map_or((glyphs, *w), |c| (&c.0, c.2));
                    if s.visibility_hidden || glyphs.is_empty() {
                        continue;
                    }
                    let mut color = s.text_fill.unwrap_or(s.color).with_alpha_mul(opacity);
                    for &(x0, x1, bg, fg) in self.sel.get(&(f as *const Frag as usize)).into_iter().flatten() {
                        let m = tsd.metrics;
                        let top = baseline - m.ascent;
                        let (x0, x1) = line.ellipsis.as_ref().map_or((x0, x1), |e| (x0.max(e.from), x1.min(e.to)));
                        if x1 <= x0 {
                            continue;
                        }
                        self.out.push(DisplayItem::Rect { rect: Rect::new(x0, top, x1 - x0, m.ascent + m.descent), color: bg.with_alpha_mul(opacity), radii: [0.0; 4], blur: 0.0 });
                        if let Some(fg) = fg {
                            color = fg.with_alpha_mul(opacity);
                        }
                    }
                    let face = self.fonts.face(tsd.face);
                    let (synthetic_bold, synthetic_italic) = (face.synthetic_bold, face.synthetic_italic);
                    let glyphs: Arc<[ShapedGlyph]> = glyphs.as_slice().into();
                    let run = |dx: f32, dy: f32, color: Color, blur: f32, fill: Option<Arc<GradFill>>| DisplayItem::Glyphs {
                        x: *x + dx,
                        y: *baseline + dy,
                        size: s.font_size,
                        color,
                        glyphs: glyphs.clone(),
                        synthetic_bold,
                        synthetic_italic,
                        blur,
                        fill,
                    };
                    for &(c, dx, dy, blur) in s.text_shadow.iter().flat_map(|v| v.iter()).rev() {
                        if !c.is_transparent() {
                            self.out.push(run(dx, dy, c.with_alpha_mul(opacity), blur, None));
                        }
                    }
                    // background-clip: text, on this inline or an ancestor.
                    let own = if s.background_clip.contains(&BgBox::Text) {
                        line.frags[..fi].iter().rev().find_map(|g| match g {
                            Frag::Span { rect, span, .. } if Arc::ptr_eq(&ifc.spans[*span as usize].style, s) => {
                                Some(self.text_layers_of(s, &BgArea { border: *rect, padding: *rect, content: *rect, radii: [0.0; 4] }, opacity))
                            }
                            _ => None,
                        })
                    } else {
                        None
                    };
                    for l in own.as_ref().unwrap_or(&self.text_layers).clone() {
                        self.out.push(match l {
                            TextLayer::Color(c) => run(0.0, 0.0, c, 0.0, None),
                            TextLayer::Grad(g) => run(0.0, 0.0, Color::BLACK, 0.0, Some(g)),
                        });
                    }
                    if !color.is_transparent() {
                        self.out.push(run(0.0, 0.0, color, 0.0, None));
                    }
                    let d = s.text_decoration;
                    if d.underline || d.overline || d.line_through {
                        // Decorations run on across the space to the next
                        // word with the same decoration on this line.
                        let mut w = end;
                        let next = line.frags[fi + 1..].iter().find_map(|g| if let Frag::Text { x: nx, ts: nts, .. } = g { Some((*nx, *nts)) } else { None });
                        if let Some((nx, nts)) = next.filter(|n| line.ellipsis.as_ref().is_none_or(|e| n.0 < e.to - 0.01)) {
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

    /// Stands in the place of what looks like an advertisement.
    fn paint_cover(&mut self, b: &LayoutBox, face: FaceId) {
        let r = b.border_box();
        if b.style.visibility_hidden || r.w < 8.0 || r.h < 8.0 {
            return;
        }
        self.out.push(DisplayItem::Rect { rect: r, color: Color::rgb(0xe9, 0xea, 0xee), radii: [4.0; 4], blur: 0.0 });
        self.out.push(DisplayItem::Ring { rect: r, color: Color::rgb(0xc4, 0xc7, 0xd0), radii: [4.0; 4], width: 1.0 });
        let size = 13.0;
        let line = |t: &str| {
            let f = self.fonts.face(face);
            let mut x = 0.0;
            let mut glyphs = Vec::new();
            for c in t.chars() {
                let gid = f.glyph_index(c);
                glyphs.push(ShapedGlyph { face, gid, x, y: 0.0 });
                x += f.advance(gid, size);
            }
            (glyphs, x)
        };
        // As much of it as there is room for.
        let whole = ["Blocked by AdBlock ", "(Show)"].map(|t| line(t));
        let (gray, blue) = (Color::rgb(0x55, 0x59, 0x66), Color::rgb(0x1a, 0x5f, 0xc4));
        let mut put = |(glyphs, _): (Vec<ShapedGlyph>, f32), x: f32, y: f32, color: Color| {
            self.out.push(DisplayItem::Glyphs { x, y, size, color, glyphs: glyphs.into(), synthetic_bold: false, synthetic_italic: false, blur: 0.0, fill: None });
        };
        let [a, s] = whole;
        let (mx, my) = (r.x + r.w / 2.0, r.y + r.h / 2.0 + size * 0.36);
        if a.1 + s.1 + 12.0 <= r.w && r.h >= 18.0 {
            let x = mx - (a.1 + s.1) / 2.0;
            let next = x + a.1;
            put(a, x, my, gray);
            put(s, next, my, blue);
        } else if a.1 + 8.0 <= r.w && r.h >= 40.0 {
            let (xa, xs) = (mx - a.1 / 2.0, mx - s.1 / 2.0);
            put(a, xa, my - 9.0, gray);
            put(s, xs, my + 9.0, blue);
        } else if s.1 + 4.0 <= r.w && r.h >= 14.0 {
            let x = mx - s.1 / 2.0;
            put(s, x, my, blue);
        }
    }

    fn paint_replaced(&mut self, b: &LayoutBox, opacity: f32) {
        if let (true, Some(n)) = (b.frame, b.node) {
            if !b.style.visibility_hidden && b.content.w > 0.0 && b.content.h > 0.0 {
                self.out.push(DisplayItem::Frame { rect: b.content, node: n.0 });
            }
            return;
        }
        if let BoxKind::Image { url: Some(u) } = &b.kind {
            if b.style.visibility_hidden || opacity <= 0.0 {
                return;
            }
            let cr = b.content;
            if let Some((iw, ih)) = self.images.image_size(u) {
                let area = BgArea::of(b);
                let radii = area.radii_for(&cr);
                let url: Arc<str> = Arc::from(u.as_str());
                let (mut contain, mut cover) = (b.style.object_fit_contain, b.style.object_fit_cover);
                let mut position = b.style.object_position;
                if u.starts_with(crate::page::INLINE_SVG) {
                    // A drawing with a viewBox keeps its proportions.
                    let at = |s: &str| crate::values::Len { px: 0.0, pct: if s.contains("Min") { 0.0 } else if s.contains("Max") { 100.0 } else { 50.0 } };
                    let root = &u[..u.find('>').unwrap_or(u.len())];
                    let keep = root.split("preserveAspectRatio=%22").nth(1).and_then(|s| s.split("%22").next()).unwrap_or("xMidYMid");
                    (contain, cover) = match root.contains("viewBox=") && !keep.starts_with("none") {
                        true => (!keep.contains("slice"), keep.contains("slice")),
                        false => (false, false),
                    };
                    let (x, y) = keep.split_at(keep.find('Y').unwrap_or(keep.len()));
                    position = (at(x), at(y));
                }
                if (contain || cover) && iw > 0.0 && ih > 0.0 {
                    let (kx, ky) = (cr.w / iw, cr.h / ih);
                    let k = if contain { kx.min(ky) } else { kx.max(ky) };
                    let (w, h) = (iw * k, ih * k);
                    let (px, py) = position;
                    let r = Rect::new(cr.x + px.resolve(cr.w - w), cr.y + py.resolve(cr.h - h), w, h);
                    let clip = cover || radii.iter().any(|r| *r != 0.0);
                    if clip {
                        self.out.push(Clip { rect: cr, radii, abs: false }.item());
                    }
                    self.out.push(DisplayItem::Image { rect: r, url, radii: [0.0; 4], opacity });
                    if clip {
                        self.out.push(DisplayItem::PopClip);
                    }
                    return;
                }
                self.out.push(DisplayItem::Image { rect: cr, url, radii, opacity });
            }
        }
    }

    /// Paint a box and its in-flow descendants; positioned descendants are deferred.
    fn paint_flow<'b>(&mut self, b: &'b LayoutBox, opacity: f32, deferred: &mut Vec<Deferred<'b>>, clips: &mut Vec<Clip>, skip_bg: bool) {
        let opacity = opacity * b.style.opacity;
        if opacity <= 0.003 {
            return;
        }
        if let Some(face) = b.covered {
            self.paint_cover(b, face);
            return;
        }
        if !skip_bg {
            self.paint_background(b, opacity);
        }
        let layers = self.text_layers_of(&b.style, &BgArea::of(b), opacity);
        let outer_layers = if layers.is_empty() { None } else { Some(std::mem::replace(&mut self.text_layers, layers)) };
        self.paint_marker(b, opacity);
        self.paint_replaced(b, opacity);
        let clip = b.style.overflow != Overflow::Visible && !matches!(b.kind, BoxKind::Image { .. });
        if clip {
            let pb = b.padding_box();
            let c = Clip { rect: pb, radii: BgArea::of(b).radii_for(&pb), abs: b.holds_absolute() };
            self.out.push(c.item());
            clips.push(c);
        }
        // Floats, then in-flow blocks, then inline content (approximation of Appendix E).
        let inline_children: Vec<usize> = match &b.ifc {
            Some(ifc) => ifc.atoms.iter().filter_map(|a| if let Atom::Box(i) = a { Some(*i as usize) } else { None }).collect(),
            None => Vec::new(),
        };
        for (i, c) in b.children.iter().enumerate() {
            if c.elided {
                continue;
            }
            if paints_deferred(c) {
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
            if c.elided || paints_deferred(c) {
                continue;
            }
            self.paint_flow(c, opacity, deferred, clips, false);
        }
        if clip {
            self.out.push(DisplayItem::PopClip);
            clips.pop();
        }
        if let Some(l) = outer_layers {
            self.text_layers = l;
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
        let radii = grow_radii(radii_of(b, &bb), [grow; 4]);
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
                self.out.push(DisplayItem::Glyphs { x, y: y + size * 1.0, size, color: Color::WHITE.with_alpha_mul(opacity), glyphs: scaled, synthetic_bold: false, synthetic_italic: false, blur: 0.0, fill: None });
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
    fn defer_positioned<'b>(&mut self, c: &'b LayoutBox, opacity: f32, deferred: &mut Vec<Deferred<'b>>, clips: &mut Vec<Clip>) {
        let order = deferred.len();
        let mut inner = clips_for(c, clips);
        if forms_stacking_context(c) {
            deferred.push(Deferred { z: c.style.z_index.unwrap_or(0), order, b: c, opacity, clips: inner, painted: None });
            return;
        }
        // z-index: auto paints at layer 0 in tree order like a stacking
        // context would, but its positioned descendants take part in the
        // enclosing context (so they can rise above later siblings).
        deferred.push(Deferred { z: 0, order, b: c, opacity, clips: inner.clone(), painted: None });
        inner.iter_mut().for_each(|k| k.abs = true);
        let mut buf = Vec::new();
        std::mem::swap(&mut buf, &mut self.out);
        self.paint_flow(c, opacity, deferred, &mut inner, false);
        std::mem::swap(&mut buf, &mut self.out);
        deferred[order].painted = Some(buf);
    }

    fn paint_deferred(&mut self, d: &mut Deferred) {
        match d.painted.take() {
            Some(mut items) => {
                for c in &d.clips {
                    self.out.push(c.item());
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
            let (sn, cs) = deg.to_radians().sin_cos();
            self.out.push(DisplayItem::PushTransform([cs, sn, -sn, cs, cx - cs * cx + sn * cy, cy - sn * cx - cs * cy]));
        }
        self.out.push(DisplayItem::Rect { rect: r, color: c, radii: [w / 2.0; 4], blur: 0.0 });
        if deg.abs() > 0.01 {
            self.out.push(DisplayItem::PopTransform);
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
    fn paint_context(&mut self, b: &LayoutBox, opacity: f32, clips: &[Clip], skip_bg: bool) {
        if b.fixed {
            self.out.push(DisplayItem::BeginFixed);
        }
        for c in clips {
            self.out.push(c.item());
        }
        if let Some(st) = b.vsticky {
            self.out.push(DisplayItem::BeginSticky(st));
        }
        let matrix = matrix_of(b);
        if let Some(m) = matrix {
            self.out.push(DisplayItem::PushTransform(m));
        }
        let ends = self.begin_clips(b);
        let filter_start = self.out.len();
        let mut deferred: Vec<Deferred> = Vec::new();
        let mut cl = Vec::new();
        let b_op = opacity * b.style.opacity;
        // Negative z-index children paint above the background but below content.
        if !skip_bg && b.covered.is_none() && b_op > 0.003 {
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
        if let Some(f) = &b.style.filter {
            apply_filters(&mut self.out, filter_start, f);
        }
        self.out.extend(ends);
        if matrix.is_some() {
            self.out.push(DisplayItem::PopTransform);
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
    let mut p = Painter { sel, out: Vec::new(), images, fonts, viewport, canvas_src: None, text_layers: Vec::new() };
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
        st.border_radius_y = Default::default();
        st.box_shadow = Vec::new();
        st.filter = None;
        st.clip_path = None;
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
    DisplayList { items: p.out, background: bg, clear: src.is_none() }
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
    clips: Vec<Clip>,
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
    clips: Vec<Clip>,
    /// Entries of a `z-index: auto` positioned box, collected in place.
    collected: Option<Vec<HitEntry<'a>>>,
}

/// Boxes in the order `build_display_list` paints them (same stacking rules).
fn hit_flow<'a>(b: &'a LayoutBox, fixed: bool, sdy: f32, port: HitPort, clips: &mut Vec<Clip>, out: &mut Vec<HitEntry<'a>>, deferred: &mut Vec<HitDeferred<'a>>) {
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
        clips.push(Clip { rect: pb, radii: [0.0; 4], abs: b.holds_absolute() });
    }
    let inline_children: Vec<usize> = match &b.ifc {
        Some(ifc) => ifc.atoms.iter().filter_map(|a| if let Atom::Box(i) = a { Some(*i as usize) } else { None }).collect(),
        None => Vec::new(),
    };
    let mut later = Vec::new();
    for (i, c) in b.children.iter().enumerate() {
        if paints_deferred(c) {
            let order = deferred.len();
            let ctx = forms_stacking_context(c);
            let mut inner_clips = clips_for(c, clips);
            deferred.push(HitDeferred { z: if ctx { c.style.z_index.unwrap_or(0) } else { 0 }, order, b: c, fixed, sdy, clips: inner_clips.clone(), collected: None });
            if !ctx {
                let mut inner_out = Vec::new();
                inner_clips.iter_mut().for_each(|k| k.abs = true);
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

fn hit_context<'a>(b: &'a LayoutBox, fixed: bool, sdy: f32, port: HitPort, clips: &[Clip], out: &mut Vec<HitEntry<'a>>) {
    let mut deferred = Vec::new();
    let mut flow = Vec::new();
    // The box is a containing block for all below, or handled its own.
    let mut cl: Vec<Clip> = clips.iter().map(|k| Clip { abs: k.abs || b.holds_absolute(), ..*k }).collect();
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
        if !e.clips.iter().all(|c| c.rect.contains(px, py)) {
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
