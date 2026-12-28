// SPDX-License-Identifier: AGPL-3.0-or-later
//! Box tree types and layout algorithms: block, inline (line breaking),
//! floats, flexbox, a simple grid, tables and positioning.
//!
//! Layout works in absolute document coordinates. Boxes whose final position
//! is only known after measuring (flex items, table cells, inline-blocks) are
//! laid out at a provisional position and then moved with `translate`.

use std::sync::Arc;

use crate::dom::NodeId;
use crate::font::{FaceId, FontContext, LineMetrics, ShapedGlyph};
use crate::style::*;
use crate::values::{Color, Len};

mod grid_layout;

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub fn new(x: f32, y: f32, w: f32, h: f32) -> Rect {
        Rect { x, y, w, h }
    }

    pub fn union(&self, o: &Rect) -> Rect {
        let x = self.x.min(o.x);
        let y = self.y.min(o.y);
        Rect::new(x, y, (self.x + self.w).max(o.x + o.w) - x, (self.y + self.h).max(o.y + o.h) - y)
    }
    pub fn right(&self) -> f32 {
        self.x + self.w
    }
    pub fn bottom(&self) -> f32 {
        self.y + self.h
    }
    pub fn contains(&self, x: f32, y: f32) -> bool {
        x >= self.x && x < self.right() && y >= self.y && y < self.bottom()
    }
    pub fn intersect(&self, o: &Rect) -> Rect {
        let x = self.x.max(o.x);
        let y = self.y.max(o.y);
        let r = self.right().min(o.right());
        let b = self.bottom().min(o.bottom());
        Rect { x, y, w: (r - x).max(0.0), h: (b - y).max(0.0) }
    }
    pub fn expand(&self, e: &Edges) -> Rect {
        Rect { x: self.x - e.l, y: self.y - e.t, w: self.w + e.l + e.r, h: self.h + e.t + e.b }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Edges {
    pub t: f32,
    pub r: f32,
    pub b: f32,
    pub l: f32,
}

impl Edges {
    pub fn h(&self) -> f32 {
        self.l + self.r
    }
    pub fn v(&self) -> f32 {
        self.t + self.b
    }
}

/// Supplies intrinsic image sizes to layout.
pub trait ImageSizes {
    fn image_size(&self, url: &str) -> Option<(f32, f32)>;
}

pub struct NoImages;
impl ImageSizes for NoImages {
    fn image_size(&self, _: &str) -> Option<(f32, f32)> {
        None
    }
}

pub struct LayoutCtx<'a> {
    pub fonts: &'a mut FontContext,
    pub images: &'a dyn ImageSizes,
    pub viewport: (f32, f32),
}

#[derive(Debug, Clone, PartialEq)]
pub enum BoxKind {
    Block,
    Anonymous,
    Flex,
    Grid,
    Table,
    TableRow,
    TableCell { colspan: u32, rowspan: u32 },
    Caption,
    Image { url: Option<String> },
    /// A replaced element we cannot render (iframe, video, canvas, svg...).
    Replaced,
}

#[derive(Debug, Clone)]
pub enum MarkerKind {
    Text(String),
    Disc,
    Circle,
    Square,
    Image(String),
}

#[derive(Debug, Clone)]
pub struct Marker {
    pub kind: MarkerKind,
    pub style: Arc<ComputedStyle>,
    /// Text markers shaped at layout (with font fallback): glyphs, width.
    pub glyphs: Option<(Arc<[ShapedGlyph]>, f32)>,
}

/// Style data for a run of text inside an inline formatting context.
#[derive(Debug, Clone)]
pub struct TextStyle {
    pub style: Arc<ComputedStyle>,
    pub face: FaceId,
    pub metrics: LineMetrics,
}

#[derive(Debug, Clone)]
pub struct Span {
    pub style: Arc<ComputedStyle>,
    pub node: Option<NodeId>,
    pub ts: u32,
}

#[derive(Debug, Clone)]
pub enum Atom {
    Word { glyphs: Vec<ShapedGlyph>, width: f32, ts: u32, node: NodeId, break_before: bool, bidi: crate::font::BidiClass, text: Arc<str> },
    Space { width: f32 },
    SpanStart(u32),
    SpanEnd(u32),
    /// An atomic inline (inline-block, image...): index into `children`.
    Box(u32),
    Float(u32),
    Abs(u32),
    Break,
}

/// The smallest width that breaks `atoms` into as many lines as `width`
/// does. Long texts and those with floats or forced breaks are left alone.
fn balanced_width(atoms: &[Atom], width: f32, w: impl Fn(&Atom) -> f32) -> f32 {
    // Unbreakable pieces and the space before each.
    let mut pieces: Vec<(f32, f32)> = Vec::new();
    let (mut gap, mut open) = (0.0, false);
    for (i, a) in atoms.iter().enumerate() {
        match a {
            Atom::Break | Atom::Float(_) => return width,
            Atom::Space { .. } => {
                gap += w(a);
                open = false;
                continue;
            }
            Atom::Word { break_before: true, .. } => open = false,
            _ if i > 0 && atomic_break(atoms, 0, i) => open = false,
            _ => {}
        }
        match pieces.last_mut() {
            Some(p) if open => p.1 += w(a),
            _ => pieces.push((std::mem::take(&mut gap), w(a))),
        }
        open = true;
    }
    let lines = |max: f32| {
        let (mut n, mut x) = (1, 0.0);
        for (i, (gap, w)) in pieces.iter().enumerate() {
            if i > 0 && x + gap + w > max + 0.01 {
                n += 1;
                x = *w;
            } else {
                x += if i > 0 { gap + w } else { *w };
            }
        }
        n
    };
    let count = lines(width);
    if !(2..=10).contains(&count) {
        return width;
    }
    let mut lo = pieces.iter().map(|p| p.1).fold(0.0, f32::max).min(width);
    let mut hi = width;
    while hi - lo > 0.5 {
        let mid = (lo + hi) / 2.0;
        if lines(mid) <= count {
            hi = mid;
        } else {
            lo = mid;
        }
    }
    hi
}

#[derive(Debug, Clone, Default)]
pub struct Ifc {
    pub atoms: Vec<Atom>,
    pub spans: Vec<Span>,
    pub text_styles: Vec<TextStyle>,
}

#[derive(Debug, Clone)]
pub enum Frag {
    Text { x: f32, baseline: f32, w: f32, glyphs: Vec<ShapedGlyph>, ts: u32, node: NodeId, text: Arc<str> },
    /// Background/border of an inline element on one line.
    Span { rect: Rect, span: u32, first: bool, last: bool },
}

#[derive(Debug, Clone)]
pub struct LineBox {
    pub rect: Rect,
    pub baseline: f32,
    pub frags: Vec<Frag>,
    pub ellipsis: Option<Box<Ellipsis>>,
}

/// The end of a line that does not fit (`text-overflow: ellipsis`) or is
/// the last one shown (`-webkit-line-clamp`). Only painting differs: the
/// text is all there for selecting, searching and scripts.
#[derive(Debug, Clone)]
pub struct Ellipsis {
    /// What of the line is shown.
    pub from: f32,
    pub to: f32,
    /// Where the "…" goes.
    pub x: f32,
    pub glyphs: Arc<[ShapedGlyph]>,
    /// Text style (in the box's `ifc`).
    pub ts: u32,
}

impl Ellipsis {
    /// The visible part of a text: its glyphs, and where they start and
    /// end from `x`.
    pub fn cut(&self, x: f32, w: f32, glyphs: &[ShapedGlyph]) -> (Vec<ShapedGlyph>, f32, f32) {
        let mut out = Vec::new();
        let (mut a, mut b) = (w, 0.0f32);
        for (g, start, end) in extents(glyphs, w) {
            if x + start >= self.from - 0.01 && x + end <= self.to + 0.01 {
                out.push(*g);
                a = a.min(start);
                b = b.max(end);
            }
        }
        (out, a.min(b), b)
    }
}

/// Each glyph of a text `w` wide with where it starts and ends.
fn extents(glyphs: &[ShapedGlyph], w: f32) -> impl Iterator<Item = (&ShapedGlyph, f32, f32)> {
    glyphs.iter().enumerate().map(move |(i, g)| {
        let next = glyphs[i + 1..].iter().map(|n| n.x).find(|n| *n > g.x + 0.01).unwrap_or(w);
        (g, g.x, next)
    })
}

/// Small native icons of form controls.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ControlIcon {
    #[default]
    None,
    /// The calendar button of date inputs.
    Calendar,
    /// The clock of time inputs.
    Clock,
    /// A textarea's resize grip.
    Grip,
}

/// The native part of a form control that paint draws itself.
#[derive(Debug, Clone, PartialEq)]
pub enum Widget {
    /// Captions over a `<video>`: lines shaped at 100px (scaled to the
    /// video's size when painted), with their widths.
    Captions(Vec<(std::sync::Arc<[crate::font::ShapedGlyph]>, f32)>),
    /// The drop-down arrow of a `<select>`, in the right padding.
    SelectArrow,
    /// The dot of a checked radio button.
    RadioDot(Color),
    /// The tick of a checked checkbox.
    CheckMark(Color),
    /// `<progress>`/`<meter>`: filled fraction (None: indeterminate).
    Bar { frac: Option<f32>, color: Color },
    /// `<input type=range>`: thumb position.
    Range { frac: f32, color: Color },
    /// `<input type=color>`: the chosen colour.
    Swatch(Color),
    /// A `<select size>` list box: highlighted rows (line indices).
    ListBox { selected: Vec<usize> },
    /// A `<fieldset>` whose child `legend` sits on its top border; layout
    /// fills in where the border line runs (`line_y`) and the gap in it.
    Fieldset { legend: usize, line_y: f32, gap: (f32, f32) },
    /// A text field being edited: the caret (line, x from the line's text
    /// start) and selected spans (line, x0, x1).
    Edit { caret: (usize, f32), sel: Vec<(usize, f32, f32)>, single_line: bool },
}

/// A `position: sticky` box (vertical stickiness): where it sits in flow
/// and how far it may move. Positions are in page coordinates.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Sticky {
    /// Border box top and height, unshifted.
    pub y: f32,
    pub h: f32,
    pub top: Option<f32>,
    pub bottom: Option<f32>,
    /// Shift limits that keep the margin box inside its containing block.
    pub lo: f32,
    pub hi: f32,
}

impl Sticky {
    /// The shift for a scrollport at `port_top` (page scroll position, or a
    /// scroll container's padding box top) of height `port_h`.
    pub fn shift(&self, port_top: f32, port_h: f32) -> f32 {
        let mut s: f32 = 0.0;
        if let Some(t) = self.top {
            s = s.max(port_top + t - self.y);
        }
        if let Some(b) = self.bottom {
            let up = port_top + port_h - b - (self.y + self.h);
            if up < 0.0 && s == 0.0 {
                s = up;
            }
        }
        s.min(self.hi.max(0.0)).max(self.lo.min(0.0))
    }
}

#[derive(Debug, Clone)]
pub struct LayoutBox {
    pub kind: BoxKind,
    /// Natively drawn control parts (see [`Widget`]).
    pub widget: Option<Widget>,
    /// An `<iframe>`.
    pub frame: bool,
    /// Buttons: content is centred vertically in a taller box.
    pub center_v: bool,
    /// Buttons: `width: auto` means as wide as the content, even as a block.
    pub shrinks: bool,
    /// Form controls: their baseline is their text's, even though they
    /// clip it (overflow would otherwise put it at the bottom edge).
    pub text_baseline: bool,
    /// Baseline this far above the border box bottom (native checkboxes
    /// and radios, as in Firefox).
    pub baseline_from_bottom: Option<f32>,
    /// `<input type=number>`: up/down arrows in the right padding.
    pub spinner: bool,
    /// A native icon drawn in a control's right padding / corner.
    pub icon: ControlIcon,
    pub node: Option<NodeId>,
    pub style: Arc<ComputedStyle>,
    pub children: Vec<LayoutBox>,
    pub ifc: Option<Box<Ifc>>,
    pub lines: Vec<LineBox>,
    pub marker: Option<Marker>,
    /// Tables: the widths `<col>` elements give the columns.
    pub cols: Vec<Option<Len>>,
    /// True for atomic inline-level boxes.
    pub inline_level: bool,
    // Geometry.
    pub content: Rect,
    pub padding: Edges,
    pub border: Edges,
    pub margin: Edges,
    pub first_baseline: Option<f32>,
    pub last_baseline: Option<f32>,
    /// A grid in a grid: the tracks it may use for `subgrid`.
    sub: Option<Box<grid_layout::Subgrid>>,
    intrinsic_cache: Option<(f32, f32)>,
    /// Scroll offset the content of this scroll container has been moved
    /// by (see `scroll::apply`).
    pub scroll_applied: (f32, f32),
    /// position: sticky inside a scroll container: how far `scroll::apply`
    /// has moved this box.
    pub sticky_applied: f32,
    /// position: sticky against the viewport: the renderer, hit testing
    /// and geometry shift the box by the page scroll.
    pub vsticky: Option<Sticky>,
    /// Behind the "…" of the line it is in: not painted.
    pub elided: bool,
    /// A cover is painted in its place (see `Page::cover`).
    pub covered: Option<crate::font::FaceId>,
    /// Scroll overflow extent, for `content_height`.
    pub fixed: bool,
    /// Set by the parent's block layout: this box sits in normal block flow,
    /// so its margins may collapse with its children's (CSS 2.1 §8.3.1).
    in_block_flow: bool,
    collapse_top: bool,
    collapse_bottom: bool,
    absorbed_top: Option<f32>,
    absorbed_bottom: Option<f32>,
}

/// Collapse two adjoining margins.
fn collapse_margins(a: f32, b: f32) -> f32 {
    if a >= 0.0 && b >= 0.0 {
        a.max(b)
    } else if a < 0.0 && b < 0.0 {
        a.min(b)
    } else {
        a + b
    }
}

impl LayoutBox {
    pub fn new(kind: BoxKind, node: Option<NodeId>, style: Arc<ComputedStyle>) -> LayoutBox {
        LayoutBox {
            kind,
            widget: None,
            frame: false,
            center_v: false,
            shrinks: false,
            text_baseline: false,
            baseline_from_bottom: None,
            spinner: false,
            icon: ControlIcon::None,
            node,
            style,
            children: Vec::new(),
            ifc: None,
            lines: Vec::new(),
            marker: None,
            inline_level: false,
            content: Rect::default(),
            padding: Edges::default(),
            border: Edges::default(),
            margin: Edges::default(),
            first_baseline: None,
            last_baseline: None,
            intrinsic_cache: None,
            sub: None,
            scroll_applied: (0.0, 0.0),
            sticky_applied: 0.0,
            vsticky: None,
            elided: false,
            covered: None,
            cols: Vec::new(),
            fixed: false,
            in_block_flow: false,
            collapse_top: false,
            collapse_bottom: false,
            absorbed_top: None,
            absorbed_bottom: None,
        }
    }

    pub fn padding_box(&self) -> Rect {
        self.content.expand(&self.padding)
    }
    pub fn border_box(&self) -> Rect {
        self.padding_box().expand(&self.border)
    }
    pub fn margin_box(&self) -> Rect {
        self.border_box().expand(&self.margin)
    }

    /// Whether `position: absolute` descendants are placed against this box.
    pub fn holds_absolute(&self) -> bool {
        self.style.is_positioned() || self.style.transform_fns.is_some()
    }

    pub fn translate(&mut self, dx: f32, dy: f32) {
        if dx == 0.0 && dy == 0.0 {
            return;
        }
        self.content.x += dx;
        self.content.y += dy;
        self.first_baseline = self.first_baseline.map(|b| b + dy);
        self.last_baseline = self.last_baseline.map(|b| b + dy);
        for l in &mut self.lines {
            l.rect.x += dx;
            l.rect.y += dy;
            l.baseline += dy;
            if let Some(e) = &mut l.ellipsis {
                e.x += dx;
                e.from += dx;
                e.to += dx;
            }
            for f in &mut l.frags {
                match f {
                    Frag::Text { x, baseline, .. } => {
                        *x += dx;
                        *baseline += dy;
                    }
                    Frag::Span { rect, .. } => {
                        rect.x += dx;
                        rect.y += dy;
                    }
                }
            }
        }
        for c in &mut self.children {
            if c.fixed {
                // Placed against the viewport: an inset pins the axis; only
                // a static position follows the ancestors.
                let i = &c.style.inset;
                let cx = if i[1].is_some() || i[3].is_some() { 0.0 } else { dx };
                let cy = if i[0].is_some() || i[2].is_some() { 0.0 } else { dy };
                c.translate(cx, cy);
            } else {
                c.translate(dx, dy);
            }
        }
    }

    fn is_bfc_root(&self) -> bool {
        let s = &self.style;
        self.inline_level
            || s.float != Float::None
            || s.is_out_of_flow()
            || s.overflow != Overflow::Visible
            || matches!(self.kind, BoxKind::Flex | BoxKind::Grid | BoxKind::Table | BoxKind::TableCell { .. } | BoxKind::Caption)
            || matches!(s.display, Display::InlineBlock | Display::Flex | Display::InlineFlex)
    }

    fn is_replaced(&self) -> bool {
        matches!(self.kind, BoxKind::Image { .. } | BoxKind::Replaced)
    }
}

// ---------------------------------------------------------------------------
// Floats
// ---------------------------------------------------------------------------

#[derive(Default, Debug)]
pub struct FloatCtx {
    left: Vec<Rect>,
    right: Vec<Rect>,
}

impl FloatCtx {
    /// Available horizontal band `[l, r)` at `y..y+h` within `[x0, x1)`.
    fn band(&self, y: f32, h: f32, x0: f32, x1: f32) -> (f32, f32) {
        let h = h.max(0.01);
        let mut l = x0;
        let mut r = x1;
        for f in &self.left {
            if f.y < y + h && f.bottom() > y && f.right() > l {
                l = f.right();
            }
        }
        for f in &self.right {
            if f.y < y + h && f.bottom() > y && f.x < r {
                r = f.x;
            }
        }
        (l, r.max(l))
    }

    fn next_bottom_after(&self, y: f32) -> Option<f32> {
        self.left
            .iter()
            .chain(self.right.iter())
            .map(|f| f.bottom())
            .filter(|b| *b > y)
            .fold(None, |a: Option<f32>, b| Some(a.map_or(b, |a| a.min(b))))
    }

    fn clear_y(&self, y: f32) -> f32 {
        self.left.iter().chain(self.right.iter()).map(|f| f.bottom()).fold(y, f32::max)
    }

    fn max_bottom(&self) -> Option<f32> {
        self.left.iter().chain(self.right.iter()).map(|f| f.bottom()).reduce(f32::max)
    }

    /// Find a position for a float of outer size `w`x`h`, at or below `y`.
    fn place(&mut self, left: bool, w: f32, h: f32, y: f32, x0: f32, x1: f32) -> (f32, f32) {
        let mut y = y;
        for _ in 0..200 {
            let (l, r) = self.band(y, h, x0, x1);
            if r - l >= w - 0.01 || (l <= x0 + 0.01 && r >= x1 - 0.01) {
                let x = if left { l } else { r - w };
                let rect = Rect::new(x, y, w, h);
                if left {
                    self.left.push(rect);
                } else {
                    self.right.push(rect);
                }
                return (x, y);
            }
            match self.next_bottom_after(y) {
                Some(b) => y = b,
                None => break,
            }
        }
        let x = if left { x0 } else { x1 - w };
        let rect = Rect::new(x, y, w, h);
        if left {
            self.left.push(rect);
        } else {
            self.right.push(rect);
        }
        (x, y)
    }
}

// ---------------------------------------------------------------------------
// Layout entry points
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum WidthMode {
    /// Fill the containing block (normal-flow blocks).
    Fill,
    /// A normal-flow block as wide as its content (buttons).
    Fit,
    /// Shrink-to-fit (floats, inline-blocks, absolutely positioned boxes).
    Shrink,
    /// Use this exact border-box width.
    Exact(f32),
}

#[derive(Debug, Clone, Copy)]
pub struct AbsCb {
    pub rect: Rect,
    pub definite_h: bool,
}

#[derive(Debug, Clone, Copy)]
pub struct Constraint {
    pub x: f32,
    pub y: f32,
    pub cb_w: f32,
    pub cb_h: Option<f32>,
    pub width: WidthMode,
    /// Exact border-box height (stretched flex items, table cells).
    pub height: Option<f32>,
}

fn sum_px(l: Len, base: f32) -> f32 {
    l.resolve(base)
}

impl LayoutBox {
    fn compute_edges(&mut self, cb_w: f32) {
        let s = &self.style;
        self.padding = Edges {
            t: sum_px(s.padding[0], cb_w),
            r: sum_px(s.padding[1], cb_w),
            b: sum_px(s.padding[2], cb_w),
            l: sum_px(s.padding[3], cb_w),
        };
        self.border = Edges { t: s.border_px(0), r: s.border_px(1), b: s.border_px(2), l: s.border_px(3) };
        let m = |i: usize| s.margin[i].map_or(0.0, |l| l.resolve(cb_w));
        self.margin = Edges { t: m(0), r: m(1), b: m(2), l: m(3) };
        if matches!(self.kind, BoxKind::TableCell { .. } | BoxKind::TableRow) {
            self.margin = Edges::default();
        }
    }

    /// Convert a specified width/height to a content-box size.
    fn content_size(&self, l: Len, base: f32, horizontal: bool) -> f32 {
        let v = l.resolve(base);
        if self.style.box_sizing_border {
            let e = if horizontal { self.padding.h() + self.border.h() } else { self.padding.v() + self.border.v() };
            (v - e).max(0.0)
        } else {
            v.max(0.0)
        }
    }

    /// Apply min/max-width. A NaN `cb_w` means the containing block is
    /// not known (intrinsic sizing): percentages then do not apply.
    fn clamp_width(&self, w: f32, cb_w: f32) -> f32 {
        let s = &self.style;
        let mut w = w;
        let known = |l: Len| !(cb_w.is_nan() && l.has_pct());
        let cb = if cb_w.is_nan() { 0.0 } else { cb_w };
        if let Some(mx) = s.max_width.filter(|&m| known(m)) {
            w = w.min(self.content_size(mx, cb, true));
        }
        if known(s.min_width) {
            w = w.max(self.content_size(s.min_width, cb, true));
        }
        w
    }

    fn clamp_height(&self, h: f32, cb_h: Option<f32>) -> f32 {
        let s = &self.style;
        let mut h = h;
        if let Some(mx) = s.max_height {
            if let Some(v) = mx.resolve_opt(cb_h) {
                let v = if s.box_sizing_border { v - self.padding.v() - self.border.v() } else { v };
                h = h.min(v.max(0.0));
            }
        }
        if let Some(v) = s.min_height.resolve_opt(cb_h) {
            let v = if s.box_sizing_border { v - self.padding.v() - self.border.v() } else { v };
            h = h.max(v);
        }
        h
    }

    fn specified_height(&self, cb_h: Option<f32>) -> Option<f32> {
        let h = self.style.height?;
        let v = h.resolve_opt(cb_h)?;
        Some(if self.style.box_sizing_border { (v - self.padding.v() - self.border.v()).max(0.0) } else { v.max(0.0) })
    }

    /// Intrinsic replaced size (content box), honouring specified sizes and aspect ratio.
    fn replaced_size(&self, ctx: &LayoutCtx, cb_w: f32, cb_h: Option<f32>) -> (f32, f32) {
        let natural = match &self.kind {
            BoxKind::Image { url: Some(u) } => ctx.images.image_size(u),
            _ => None,
        };
        // An inline `<svg>` has no size of its own: `width` and `height`
        // are styles, and `viewBox` only gives the proportions.
        let svg = matches!(&self.kind, BoxKind::Image { url: Some(u) } if u.starts_with(crate::page::INLINE_SVG));
        let natural = natural.filter(|_| !svg);
        let ratio = self.style.aspect_ratio.or(natural.map(|(w, h)| if h > 0.0 { w / h } else { 1.0 }));
        // NaN cb_w: unknown (intrinsic sizing); clamp_width needs to know.
        let unknown_cb = cb_w;
        let cb_w = if cb_w.is_nan() { 0.0 } else { cb_w };
        let sw = self.style.width.filter(|l| !l.has_pct() || cb_w > 0.0).map(|l| self.content_size(l, cb_w, true));
        let sh = self.specified_height(cb_h);
        let (dw, dh) = match self.kind {
            BoxKind::Replaced => (300.0, 150.0),
            _ if svg => (300.0, 150.0),
            _ => (0.0, 0.0),
        };
        let (w, h) = match (sw, sh) {
            (None, None) if svg && ratio.map_or(false, |r| r > 0.0) => {
                let w = if cb_w > 0.0 { (cb_w - self.margin.h() - self.padding.h() - self.border.h()).max(0.0) } else { dw };
                (w, w / ratio.unwrap())
            }
            (Some(w), Some(h)) => (w, h),
            (Some(w), None) => (w, ratio.map_or(natural.map_or(dh, |n| n.1), |r| if r > 0.0 { w / r } else { 0.0 })),
            (None, Some(h)) => (ratio.map_or(natural.map_or(dw, |n| n.0), |r| h * r), h),
            (None, None) => natural.unwrap_or((dw, dh)),
        };
        // max-width: 100% etc.
        let cw = self.clamp_width(w, unknown_cb);
        if cw != w && sh.is_none() {
            let h2 = ratio.map_or(h, |r| if r > 0.0 { cw / r } else { h });
            return (cw, self.clamp_height(h2, cb_h));
        }
        let ch = self.clamp_height(h, cb_h);
        if ch != h && sw.is_none() {
            let w2 = ratio.map_or(cw, |r| ch * r);
            return (w2, ch);
        }
        (cw, ch)
    }

    /// Lay out this box. `c.x`/`c.y` are the top-left of its margin box.
    pub fn layout(&mut self, ctx: &mut LayoutCtx, c: Constraint, floats: Option<&mut FloatCtx>, abs: AbsCb) {
        self.compute_edges(c.cb_w);
        self.lines.clear();
        self.first_baseline = None;
        self.last_baseline = None;
        let s = self.style.clone();
        let edges_h = self.padding.h() + self.border.h();

        // --- Width -----------------------------------------------------
        let content_w = if self.is_replaced() {
            match c.width {
                // The size a flex container decided on.
                WidthMode::Exact(bw) => (bw - edges_h).max(0.0),
                _ => self.replaced_size(ctx, c.cb_w, c.cb_h).0,
            }
        } else {
            match c.width {
                WidthMode::Exact(bw) => (bw - edges_h).max(0.0),
                _ => match s.width {
                    Some(w) if !(w.has_pct() && c.cb_w <= 0.0 && c.width == WidthMode::Shrink) => {
                        self.clamp_width(self.content_size(w, c.cb_w, true), c.cb_w)
                    }
                    _ => {
                        let avail = (c.cb_w - self.margin.h() - edges_h).max(0.0);
                        let w = if matches!(c.width, WidthMode::Shrink | WidthMode::Fit) || self.kind == BoxKind::Table || s.width_kw != 0 {
                            let (mn, mx) = self.intrinsic(ctx);
                            let outer_extra = self.margin.h() + edges_h;
                            let mn = (mn - outer_extra).max(0.0);
                            let mx = (mx - outer_extra).max(0.0);
                            if s.width_kw == 2 {
                                mx
                            } else if s.width_kw == 3 {
                                mn
                            } else if self.kind == BoxKind::Table && c.width != WidthMode::Shrink {
                                mx.min(avail).max(mn)
                            } else {
                                mx.min(avail.max(mn))
                            }
                        } else {
                            avail
                        };
                        self.clamp_width(w, c.cb_w)
                    }
                },
            }
        };

        // Auto margins (centering) for normal-flow blocks with a definite width.
        if matches!(c.width, WidthMode::Fill | WidthMode::Fit) && !self.inline_level {
            let free = c.cb_w - content_w - edges_h - self.margin.h();
            let (ml_auto, mr_auto) = (s.margin[3].is_none(), s.margin[1].is_none());
            if free > 0.0 {
                match (ml_auto, mr_auto) {
                    (true, true) => {
                        self.margin.l = free / 2.0;
                        self.margin.r = free / 2.0;
                    }
                    (true, false) => self.margin.l += free,
                    _ => {}
                }
            } else if s.text_align == TextAlign::Center && false {
                // no-op
            }
        }

        self.content.x = c.x + self.margin.l + self.border.l + self.padding.l;
        self.content.y = c.y + self.margin.t + self.border.t + self.padding.t;
        self.content.w = content_w;

        let collapse_ok = std::mem::take(&mut self.in_block_flow)
            && !self.is_bfc_root()
            && matches!(self.kind, BoxKind::Block | BoxKind::Anonymous)
            && self.ifc.is_none();
        self.collapse_top = collapse_ok && self.border.t == 0.0 && self.padding.t == 0.0;
        self.collapse_bottom = collapse_ok
            && self.border.b == 0.0
            && self.padding.b == 0.0
            && s.height.is_none()
            && c.height.is_none()
            && s.min_height.px <= 0.0
            && s.min_height.pct <= 0.0;
        self.absorbed_top = None;
        self.absorbed_bottom = None;

        // --- Children ----------------------------------------------------
        let specified_h = if let Some(bh) = c.height {
            Some((bh - self.padding.v() - self.border.v()).max(0.0))
        } else if self.is_replaced() {
            let (w, h) = self.replaced_size(ctx, c.cb_w, c.cb_h);
            // Made wider or narrower with an automatic height: the
            // proportions stay.
            let ratio = s.aspect_ratio.or(match &self.kind {
                BoxKind::Image { url: Some(u) } => ctx.images.image_size(u).filter(|n| n.0 > 0.0 && n.1 > 0.0).map(|n| n.0 / n.1),
                _ => None,
            });
            match ratio {
                Some(r) if r > 0.0 && (w - content_w).abs() > 0.01 && self.specified_height(c.cb_h).is_none() => Some(self.clamp_height(content_w / r, c.cb_h)),
                _ => Some(h),
            }
        } else {
            self.specified_height(c.cb_h).or_else(|| {
                // aspect-ratio with a definite width
                s.aspect_ratio.map(|r| if r > 0.0 { content_w / r } else { 0.0 })
            })
        };
        let definite_h = specified_h.map(|h| self.clamp_height(h, c.cb_h));

        let child_abs = if s.is_positioned() {
            AbsCb { rect: self.padding_box_with_h(definite_h.unwrap_or(0.0)), definite_h: definite_h.is_some() }
        } else {
            abs
        };

        let mut own_floats = FloatCtx::default();
        let bfc = self.is_bfc_root();
        let floats: &mut FloatCtx = match floats {
            Some(f) if !bfc => f,
            _ => &mut own_floats,
        };

        let content_h = match self.kind {
            BoxKind::Image { .. } | BoxKind::Replaced => 0.0,
            BoxKind::Flex => self.layout_flex(ctx, definite_h, child_abs, c.cb_h),
            BoxKind::Grid => self.layout_grid(ctx, child_abs, definite_h),
            BoxKind::Table => self.layout_table(ctx, child_abs, definite_h),
            BoxKind::TableRow => 0.0,
            _ => {
                if self.ifc.is_some() {
                    self.layout_inline(ctx, floats, child_abs, definite_h)
                } else {
                    match self.widget {
                        Some(Widget::Fieldset { legend, .. }) if legend < self.children.len() => self.layout_fieldset(ctx, floats, child_abs, definite_h, legend),
                        _ => self.layout_block_children(ctx, floats, child_abs, definite_h),
                    }
                }
            }
        };

        let content_h = match s.line_clamp as usize {
            n if s.clamps_lines() && self.count_lines() > n => self.clamp_lines(ctx, n).map_or(content_h, |b| b - self.content.y),
            _ => content_h,
        };

        // Shape a text marker now: painting cannot load fallback fonts.
        if let Some(m) = &mut self.marker {
            if let (MarkerKind::Text(t), None) = (&m.kind, &m.glyphs) {
                fn face_of(b: &LayoutBox) -> Option<FaceId> {
                    if let Some(i) = &b.ifc {
                        return i.text_styles.first().map(|t| t.face);
                    }
                    b.children.iter().find_map(face_of)
                }
                let face = self.ifc.as_ref().and_then(|i| i.text_styles.first().map(|t| t.face)).or_else(|| self.children.iter().find_map(face_of)).unwrap_or(0);
                let mut g = Vec::new();
                let w = ctx.fonts.shape(face, m.style.font_size, t, &mut g);
                m.glyphs = Some((g.into(), w));
            }
        }
        let mut h = definite_h.unwrap_or(content_h);
        if bfc && definite_h.is_none() {
            if let Some(fb) = own_floats.max_bottom() {
                h = h.max(fb - self.content.y);
            }
        }
        h = self.clamp_height(h, c.cb_h);
        if let Some(bh) = c.height {
            h = (bh - self.padding.v() - self.border.v()).max(0.0);
        }
        self.content.h = h.max(0.0);
        if self.center_v && self.content.h > content_h + 0.5 && !matches!(self.kind, BoxKind::Flex | BoxKind::Grid) {
            let dy = ((self.content.h - content_h) / 2.0).floor();
            crate::scroll::shift_content(self, 0.0, dy);
            // What is placed against an edge of the box stays there.
            fn stay(b: &mut LayoutBox, dy: f32) {
                for ch in &mut b.children {
                    match ch.style.position {
                        Position::Absolute | Position::Fixed if ch.style.inset[0].is_some() || ch.style.inset[2].is_some() => ch.translate(0.0, -dy),
                        Position::Static => stay(ch, dy),
                        _ => {}
                    }
                }
            }
            stay(self, dy);
            self.first_baseline = self.first_baseline.map(|b| b + dy);
            self.last_baseline = self.last_baseline.map(|b| b + dy);
        }
        // Absolutely positioned descendants laid out before this box's
        // height was known: redo those that depend on it (top + bottom,
        // bottom alone, percentages of the height).
        if s.is_positioned() && s.position != Position::Fixed && definite_h.is_none() {
            let cb = AbsCb { rect: self.padding_box_with_h(self.content.h), definite_h: true };
            fn fix(b: &mut LayoutBox, ctx: &mut LayoutCtx, cb: AbsCb, own: bool) {
                let grid = own && b.kind == BoxKind::Grid;
                for ch in &mut b.children {
                    match ch.style.position {
                        // Placed on the grid, and done.
                        Position::Absolute if grid && ch.in_grid_area() => {}
                        Position::Absolute => {
                            let st = &ch.style;
                            let needs = st.inset[2].is_some()
                                || st.inset[0].map_or(false, |l| l.has_pct())
                                || st.height.map_or(false, |l| l.has_pct())
                                || st.min_height.has_pct()
                                || st.max_height.map_or(false, |l| l.has_pct());
                            if needs {
                                let mb = ch.margin_box();
                                ch.layout_abs(ctx, mb.x, mb.y, cb);
                            }
                        }
                        Position::Static => fix(ch, ctx, cb, false),
                        _ => {}
                    }
                }
            }
            fix(self, ctx, cb, true);
        }

        // Margins collapsed through from the first/last child.
        if let Some(a) = self.absorbed_top.take() {
            let m = collapse_margins(self.margin.t, a);
            let d = m - self.margin.t;
            self.margin.t = m;
            self.translate(0.0, d);
        }
        if let Some(a) = self.absorbed_bottom.take() {
            self.margin.b = collapse_margins(self.margin.b, a);
        }

        if self.first_baseline.is_none() {
            for ch in &self.children {
                if !ch.style.is_out_of_flow() && ch.style.float == Float::None {
                    if let Some(b) = ch.first_baseline {
                        self.first_baseline = Some(b);
                        break;
                    }
                }
            }
        }
        if self.last_baseline.is_none() {
            self.last_baseline = self.children.iter().rev().find_map(|c| c.last_baseline).or(self.first_baseline);
        }
    }

    fn padding_box_with_h(&self, h: f32) -> Rect {
        Rect::new(
            self.content.x - self.padding.l,
            self.content.y - self.padding.t,
            self.content.w + self.padding.h(),
            h + self.padding.v(),
        )
    }

    /// Lay out an absolutely positioned child against `abs`.
    fn layout_abs(&mut self, ctx: &mut LayoutCtx, static_x: f32, static_y: f32, abs: AbsCb) {
        let s = self.style.clone();
        let cb = if s.position == Position::Fixed {
            AbsCb { rect: Rect::new(0.0, 0.0, ctx.viewport.0, ctx.viewport.1), definite_h: true }
        } else {
            abs
        };
        self.fixed = s.position == Position::Fixed;
        let cbw = cb.rect.w;
        let cbh = if cb.definite_h { Some(cb.rect.h) } else { None };
        let left = s.inset[3].map(|l| l.resolve(cbw));
        let right = s.inset[1].map(|l| l.resolve(cbw));
        let top = s.inset[0].and_then(|l| l.resolve_opt(cbh));
        let bottom = s.inset[2].and_then(|l| l.resolve_opt(cbh));
        let width = match (left, right, s.width) {
            (Some(l), Some(r), None) if !s.width_fit => WidthMode::Exact({
                self.compute_edges(cbw);
                (cbw - l - r - self.margin.h()).max(0.0)
            }),
            _ => WidthMode::Shrink,
        };
        let height = match (top, bottom, s.height) {
            (Some(t), Some(b), None) if cb.definite_h && !s.height_fit => {
                self.compute_edges(cbw);
                Some((cb.rect.h - t - b - self.margin.v()).max(0.0))
            }
            _ => None,
        };
        // Shrinking between two insets: fit in the space they leave.
        let avail_w = match (left, right) {
            (Some(l), Some(r)) if matches!(width, WidthMode::Shrink) && s.width.is_none() => (cbw - l - r).max(0.0),
            _ => cbw,
        };
        self.layout(ctx, Constraint { x: 0.0, y: 0.0, cb_w: avail_w, cb_h: cbh, width, height }, None, cb);
        let mb = self.margin_box();
        // Auto margins between two insets centre the box (CSS 2.1 §10.3.7,
        // §10.6.4), or push it to one side when only one is auto.
        let auto_offset = |free: f32, start_auto: bool, end_auto: bool| -> f32 {
            if free <= 0.0 {
                0.0
            } else if start_auto && end_auto {
                free / 2.0
            } else if start_auto {
                free
            } else {
                0.0
            }
        };
        let x = match (left, right) {
            (Some(l), Some(r)) => cb.rect.x + l + auto_offset(cbw - l - r - mb.w, s.margin[3].is_none(), s.margin[1].is_none()),
            (Some(l), _) => cb.rect.x + l,
            (None, Some(r)) => cb.rect.right() - r - mb.w,
            _ => static_x,
        };
        let y = match (top, bottom) {
            (Some(t), Some(b)) if cb.definite_h => cb.rect.y + t + auto_offset(cb.rect.h - t - b - mb.h, s.margin[0].is_none(), s.margin[2].is_none()),
            (Some(t), _) => cb.rect.y + t,
            (None, Some(b)) if cb.definite_h => cb.rect.bottom() - b - mb.h,
            _ => static_y,
        };
        self.translate(x - mb.x, y - mb.y);
    }

    /// Apply `transform: translate(...)` after layout: the box and its
    /// descendants move by the offset (percentages of its border box).
    pub fn apply_transforms(&mut self) {
        if let Some((x, y)) = self.style.translate {
            let bb = self.border_box();
            let dx = x.resolve(bb.w);
            let dy = y.resolve(bb.h);
            if dx != 0.0 || dy != 0.0 {
                self.translate(dx, dy);
            }
        }
        for c in &mut self.children {
            c.apply_transforms();
        }
    }

    /// `cb_h`: the height of the parent, if it does not depend on what is
    /// in it; without one, percentages count as `auto`.
    fn apply_relative(&mut self, cb_w: f32, cb_h: Option<f32>) {
        if self.style.position != Position::Relative && self.style.position != Position::Sticky {
            return;
        }
        if self.style.position == Position::Sticky {
            return;
        }
        let s = &self.style;
        let dx = match (s.inset[3], s.inset[1]) {
            (Some(l), _) => l.resolve(cb_w),
            (None, Some(r)) => -r.resolve(cb_w),
            _ => 0.0,
        };
        let len = |i: usize| s.inset[i].and_then(|l| l.resolve_opt(cb_h));
        let dy = len(0).or_else(|| len(2).map(|b| -b)).unwrap_or(0.0);
        self.translate(dx, dy);
    }

    // -----------------------------------------------------------------
    // Block formatting
    // -----------------------------------------------------------------

    fn layout_block_children(&mut self, ctx: &mut LayoutCtx, floats: &mut FloatCtx, abs: AbsCb, definite_h: Option<f32>) -> f32 {
        let x0 = self.content.x;
        let w = self.content.w;
        let top = self.content.y;
        let mut y = top;
        let mut prev_margin: f32 = 0.0;
        let mut first = true;
        let mut children = std::mem::take(&mut self.children);
        let row_gap = self.style.row_gap.resolve(w);
        let grid_gap = self.kind == BoxKind::Grid;
        for child in children.iter_mut() {
            let cs = child.style.clone();
            if cs.is_out_of_flow() {
                child.layout_abs(ctx, x0, y + prev_margin.max(0.0), abs);
                continue;
            }
            if cs.float != Float::None {
                child.layout(ctx, Constraint { x: 0.0, y: 0.0, cb_w: w, cb_h: definite_h, width: WidthMode::Shrink, height: None }, None, abs);
                let mb = child.margin_box();
                let fy = if cs.clear { floats.clear_y(y + prev_margin) } else { y + prev_margin.max(0.0) };
                let (fx, fy) = floats.place(cs.float == Float::Left, mb.w, mb.h, fy, x0, x0 + w);
                child.translate(fx - mb.x, fy - mb.y);
                child.apply_relative(w, definite_h);
                continue;
            }
            if cs.clear {
                let cy = floats.clear_y(y + prev_margin);
                if cy > y + prev_margin {
                    y = cy;
                    prev_margin = 0.0;
                }
            }
            if grid_gap && !first {
                y += row_gap;
            }
            child.compute_edges(w);
            let mt = child.margin.t;
            // The first child's top margin collapses through this box when
            // nothing separates them.
            let through_top = first && self.collapse_top && y == top && prev_margin == 0.0;
            let collapsed = if through_top { mt } else { collapse_margins(prev_margin, mt) };
            let child_y = if through_top { top - mt } else { y + collapsed - mt };
            // BFC roots next to floats are narrowed to avoid them.
            let (bx, bw) = if child.is_bfc_root() && (!floats.left.is_empty() || !floats.right.is_empty()) {
                let (l, r) = floats.band(child_y + mt, 1.0, x0, x0 + w);
                (l, r - l)
            } else {
                (x0, w)
            };
            child.in_block_flow = true;
            let mode = if child.shrinks { WidthMode::Fit } else { WidthMode::Fill };
            child.layout(ctx, Constraint { x: bx, y: child_y, cb_w: bw, cb_h: definite_h, width: mode, height: None }, Some(floats), abs);
            // The child may have absorbed its own first child's margin.
            let new_mt = child.margin.t;
            let bb = child.border_box();
            let empty = bb.h == 0.0 && child.lines.is_empty() && child.children.is_empty();
            let collapsed = if through_top { new_mt } else { collapse_margins(prev_margin, new_mt) };
            let want_top = if through_top && !empty { top } else { y + collapsed };
            if (want_top - bb.y).abs() > 0.001 {
                child.translate(0.0, want_top - bb.y);
            }
            // <center> (text-align: -webkit-center) centres narrower blocks.
            if self.style.center_blocks && !child.inline_level {
                let mb = child.margin_box();
                let free = bx + bw - (mb.x + mb.w);
                if free > 0.5 && (mb.x - bx).abs() < 0.5 {
                    child.translate(free / 2.0, 0.0);
                }
            }
            if through_top && !empty {
                self.absorbed_top = Some(new_mt);
            }
            let bb = child.border_box();
            // Empty blocks let margins collapse through them.
            if empty {
                // `y` stays put; the collapsed margin remains pending.
                prev_margin = collapsed.max(child.margin.b);
            } else {
                y = bb.bottom();
                prev_margin = child.margin.b;
            }
            child.apply_relative(w, definite_h);
            first = false;
        }
        if self.collapse_bottom && !first {
            // The last margin collapses through this box's bottom edge.
            self.absorbed_bottom = Some(prev_margin);
        } else {
            y += prev_margin;
        }
        self.children = children;
        (y - top).max(0.0)
    }

    // -----------------------------------------------------------------
    // Inline formatting
    // -----------------------------------------------------------------

    /// A flex container's baseline is its first item's; an item without
    /// one has it at the bottom of its box.
    fn set_flex_baseline(&mut self, item: &LayoutBox) {
        self.first_baseline = item.first_baseline.or_else(|| Some(item.border_box().bottom()));
        self.last_baseline = self.first_baseline;
    }

    fn layout_inline(&mut self, ctx: &mut LayoutCtx, floats: &mut FloatCtx, abs: AbsCb, definite_h: Option<f32>) -> f32 {
        let ifc = self.ifc.take().unwrap();
        let x0 = self.content.x;
        let width = self.content.w;
        let top = self.content.y;
        let s = self.style.clone();
        let wraps = s.white_space.wraps();

        // Root inline strut.
        let root_ts = &ifc.text_styles[0];
        let (strut_a, strut_d) = half_leading(root_ts);

        // Pre-layout atomic boxes to know their sizes.
        let mut box_size: Vec<(f32, f32, f32)> = vec![(0.0, 0.0, 0.0); self.children.len()]; // (w, h, baseline-from-top)
        for a in &ifc.atoms {
            if let Atom::Box(ci) = a {
                let child = &mut self.children[*ci as usize];
                child.layout(ctx, Constraint { x: 0.0, y: 0.0, cb_w: width, cb_h: definite_h, width: WidthMode::Shrink, height: None }, None, abs);
                let mb = child.margin_box();
                let base = if child.is_replaced() || (child.style.overflow != Overflow::Visible && !child.text_baseline) {
                    mb.h
                } else if let Some(o) = child.baseline_from_bottom {
                    child.border_box().bottom() - o - mb.y
                } else if matches!(child.widget, Some(Widget::ListBox { .. })) {
                    // A list box: the last row it shows.
                    let pb = child.padding_box();
                    child.lines.iter().rev().find(|l| l.rect.bottom() <= pb.bottom() + 0.5).map_or(mb.h, |l| l.baseline - mb.y)
                } else {
                    child.last_baseline.map(|b| b - mb.y).unwrap_or(mb.h)
                };
                box_size[*ci as usize] = (mb.w, mb.h, base);
            }
        }

        let atom_w = |a: &Atom, ifc: &Ifc, box_size: &[(f32, f32, f32)]| -> f32 {
            match a {
                Atom::Word { width, .. } => *width,
                Atom::Space { width } => *width,
                Atom::SpanStart(i) => {
                    let st = &ifc.spans[*i as usize].style;
                    st.margin[3].map_or(0.0, |l| l.px) + st.border_px(3) + st.padding[3].px
                }
                Atom::SpanEnd(i) => {
                    let st = &ifc.spans[*i as usize].style;
                    st.margin[1].map_or(0.0, |l| l.px) + st.border_px(1) + st.padding[1].px
                }
                Atom::Box(ci) => box_size[*ci as usize].0,
                _ => 0.0,
            }
        };

        let n = ifc.atoms.len();
        let mut float_done = vec![false; self.children.len()];
        let mut y = top;
        let mut i = 0;
        let mut lines: Vec<LineBox> = Vec::new();
        let mut first_line = true;
        // Spans open at the start of the current line (for decoration continuation).
        let mut open_spans: Vec<u32> = Vec::new();
        let indent = s.text_indent.resolve(width);
        let est_h = strut_a + strut_d;
        // `text-wrap: balance`: break as if the box were narrower.
        let spare = if s.text_balance && wraps && indent == 0.0 { width - balanced_width(&ifc.atoms, width, |a| atom_w(a, &ifc, &box_size)) } else { 0.0 };

        while i < n {
            // Skip leading collapsible spaces.
            while i < n && matches!(ifc.atoms[i], Atom::Space { .. }) && s.white_space.collapses_spaces() {
                i += 1;
            }
            if i >= n {
                break;
            }
            let (mut l, mut r) = floats.band(y, est_h, x0, x0 + width);
            let line_indent = if first_line { indent } else { 0.0 };
            let mut avail = r - l - line_indent;

            // Find the end of this line.
            let mut j = i;
            let mut w = 0.0;
            let mut last_opp: Option<usize> = None;
            let mut forced = false;
            let mut has_content = false;
            while j < n {
                let a = &ifc.atoms[j];
                match a {
                    Atom::Break => {
                        forced = true;
                        break;
                    }
                    Atom::Float(ci) if float_done[*ci as usize] => {
                        j += 1;
                        continue;
                    }
                    Atom::Float(ci) => {
                        float_done[*ci as usize] = true;
                        let child = &mut self.children[*ci as usize];
                        child.layout(ctx, Constraint { x: 0.0, y: 0.0, cb_w: width, cb_h: definite_h, width: WidthMode::Shrink, height: None }, None, abs);
                        let mb = child.margin_box();
                        let left = child.style.float == Float::Left;
                        let fy = if child.style.clear { floats.clear_y(y) } else { y };
                        // Place on this line if it fits, otherwise below.
                        let fy = if mb.w <= avail - w || !has_content { fy } else { fy + est_h };
                        let (fx, fy) = floats.place(left, mb.w, mb.h, fy, x0, x0 + width);
                        child.translate(fx - mb.x, fy - mb.y);
                        child.apply_relative(width, definite_h);
                        let band = floats.band(y, est_h, x0, x0 + width);
                        l = band.0;
                        r = band.1;
                        avail = r - l - line_indent;
                        j += 1;
                        continue;
                    }
                    _ => {}
                }
                let is_opp = wraps
                    && j > i
                    && (matches!(ifc.atoms[j - 1], Atom::Space { .. })
                        || matches!(a, Atom::Word { break_before: true, .. })
                        || atomic_break(&ifc.atoms, i, j));
                if is_opp && has_content {
                    last_opp = Some(j);
                }
                let aw = atom_w(a, &ifc, &box_size);
                let is_space = matches!(a, Atom::Space { .. });
                if !is_space && w + aw > avail - spare + 0.01 && has_content && wraps {
                    if let Some(p) = last_opp {
                        j = p;
                        break;
                    }
                    // No break opportunity: if the line is empty of floats-shrunk space, try moving below floats.
                }
                w += aw;
                if matches!(a, Atom::Word { .. } | Atom::Box(_)) {
                    has_content = true;
                }
                j += 1;
            }
            if !has_content && !forced && j >= n {
                // Only spans/floats remain.
            }
            // If nothing fits next to floats, move down and retry.
            // Trailing spaces hang, so they never count against the band.
            if has_content && w > avail + 0.01 && (l > x0 + 0.01 || r < x0 + width - 0.01) {
                let mut seg_end = j;
                while seg_end > i && matches!(ifc.atoms[seg_end - 1], Atom::Space { .. }) {
                    seg_end -= 1;
                }
                let segment_w: f32 = ifc.atoms[i..seg_end].iter().map(|a| atom_w(a, &ifc, &box_size)).sum();
                if segment_w > avail + 0.01 {
                    if let Some(nb) = floats.next_bottom_after(y) {
                        y = nb;
                        continue;
                    }
                }
            }
            let end = j;
            let next = if forced { j + 1 } else { j };

            // Trailing spaces hang.
            let mut content_end = end;
            while content_end > i && matches!(ifc.atoms[content_end - 1], Atom::Space { .. }) && s.white_space.collapses_spaces() {
                content_end -= 1;
            }
            let mut content_w = 0.0;
            let mut n_spaces = 0;
            for a in &ifc.atoms[i..content_end] {
                content_w += atom_w(a, &ifc, &box_size);
                if matches!(a, Atom::Space { .. }) {
                    n_spaces += 1;
                }
            }
            let free = (avail - content_w).max(0.0);
            let last_line = next >= n || forced;
            let align = match (s.text_align, s.rtl) {
                (TextAlign::Start, false) | (TextAlign::End, true) => TextAlign::Left,
                (TextAlign::Start, true) | (TextAlign::End, false) => TextAlign::Right,
                (a, _) => a,
            };
            let (offset, extra_space) = match align {
                TextAlign::Start | TextAlign::End | TextAlign::Left => (0.0, 0.0),
                TextAlign::Right => (free, 0.0),
                TextAlign::Center => (free / 2.0, 0.0),
                TextAlign::Justify => {
                    if !last_line && n_spaces > 0 {
                        (0.0, free / n_spaces as f32)
                    } else {
                        (0.0, 0.0)
                    }
                }
            };

            // Place atoms horizontally and collect vertical metrics.
            let mut x = l + line_indent + offset;
            let mut max_a = strut_a;
            let mut max_d = strut_d;
            let mut placed: Vec<Placed> = Vec::new();
            let mut span_starts: Vec<(u32, f32, bool)> = open_spans.iter().map(|s| (*s, x, false)).collect();
            let mut span_rects: Vec<(u32, f32, f32, bool, bool)> = Vec::new();
            let mut top_aligned: Vec<usize> = Vec::new();
            for k in i..content_end {
                let a = &ifc.atoms[k];
                let aw = atom_w(a, &ifc, &box_size);
                match a {
                    Atom::Word { ts, .. } => {
                        let tsd = &ifc.text_styles[*ts as usize];
                        let (aa, dd) = half_leading(tsd);
                        let shift = match tsd.style.vertical_align {
                            VerticalAlign::Sub => tsd.style.font_size * 0.3,
                            VerticalAlign::Super => -tsd.style.font_size * 0.45,
                            v => -v.raise(),
                        };
                        max_a = max_a.max(aa - shift);
                        max_d = max_d.max(dd + shift);
                        placed.push(Placed { kind: 0, idx: k, x, w: aw, a: aa, d: dd, shift });
                        x += aw;
                    }
                    Atom::Space { .. } => {
                        x += aw + extra_space;
                    }
                    Atom::SpanStart(si) => {
                        let st = &ifc.spans[*si as usize].style;
                        let ml = st.margin[3].map_or(0.0, |l| l.px);
                        span_starts.push((*si, x + ml, true));
                        x += aw;
                        // Include the span's own strut.
                        let tsd = &ifc.text_styles[ifc.spans[*si as usize].ts as usize];
                        let (aa, dd) = half_leading(tsd);
                        if st.line_height != LineHeight::Normal || true {
                            max_a = max_a.max(aa.min(tsd.metrics.ascent + 1000.0));
                            max_d = max_d.max(dd);
                        }
                    }
                    Atom::SpanEnd(si) => {
                        let st = &ifc.spans[*si as usize].style;
                        let mr = st.margin[1].map_or(0.0, |l| l.px);
                        if let Some(pos) = span_starts.iter().rposition(|(s, _, _)| s == si) {
                            let (sid, sx, first) = span_starts.remove(pos);
                            span_rects.push((sid, sx, x + aw - mr, first, true));
                        }
                        x += aw;
                    }
                    Atom::Box(ci) => {
                        let (bw, bh, base) = box_size[*ci as usize];
                        let child = &self.children[*ci as usize];
                        let (aa, dd) = match child.style.vertical_align {
                            VerticalAlign::Middle => {
                                let xh = s.font_size * 0.25;
                                (bh / 2.0 + xh, bh / 2.0 - xh)
                            }
                            // Against the parent's font: text-top puts the box
                            // top at the ascent, text-bottom its bottom at the
                            // descent.
                            VerticalAlign::TextTop => (root_ts.metrics.ascent, bh - root_ts.metrics.ascent),
                            VerticalAlign::TextBottom => (bh - root_ts.metrics.descent, root_ts.metrics.descent),
                            VerticalAlign::Top | VerticalAlign::Bottom => {
                                top_aligned.push(placed.len());
                                (0.0, 0.0)
                            }
                            v => (base + v.raise(), bh - base - v.raise()),
                        };
                        max_a = max_a.max(aa);
                        max_d = max_d.max(dd);
                        placed.push(Placed { kind: 1, idx: *ci as usize, x, w: bw, a: aa, d: dd, shift: 0.0 });
                        x += aw;
                    }
                    Atom::Abs(ci) => {
                        placed.push(Placed { kind: 2, idx: *ci as usize, x, w: 0.0, a: 0.0, d: 0.0, shift: 0.0 });
                    }
                    _ => {}
                }
            }
            // Bidi: mirror runs of right-to-left items within the line.
            reorder_bidi(&mut placed, &ifc, s.rtl, l + line_indent + offset, x);
            // Spans still open at the end of the line continue on the next.
            for (sid, sx, first) in &span_starts {
                span_rects.push((*sid, *sx, x, *first, false));
            }
            open_spans = span_starts.iter().map(|(s, _, _)| *s).collect();
            // Also handle spans closed by atoms after content_end (trailing).
            for k in content_end..end {
                if let Atom::SpanEnd(si) = ifc.atoms[k] {
                    if let Some(pos) = open_spans.iter().rposition(|s| *s == si) {
                        open_spans.remove(pos);
                        if let Some(r) = span_rects.iter_mut().rev().find(|r| r.0 == si) {
                            r.4 = true;
                        }
                    }
                }
                if let Atom::SpanStart(si) = ifc.atoms[k] {
                    open_spans.push(si);
                }
            }
            let mut line_h = max_a + max_d;
            for &pi in &top_aligned {
                let p = &placed[pi];
                let (_, bh, _) = box_size[p.idx];
                line_h = line_h.max(bh);
            }
            // An empty line (only spans/floats) collapses unless forced.
            // Lines holding only out-of-flow items are treated as zero-height
            // (CSS 2.1 §9.4.2).
            let only_ws = placed.iter().all(|p| p.kind == 2);
            let spans_matter = span_rects.iter().any(|r| {
                let st = &ifc.spans[r.0 as usize].style;
                (0..4).any(|i| st.border_px(i) > 0.0 || st.padding[i].px > 0.0) || [1, 3].iter().any(|&i| st.margin[i].map_or(false, |m| m.px != 0.0))
            });
            if only_ws && !forced && !spans_matter {
                line_h = 0.0;
            }
            let baseline = y + max_a;
            let mut frags = Vec::new();
            for (sid, sx, ex, first, last) in &span_rects {
                let sp = &ifc.spans[*sid as usize];
                let tsd = &ifc.text_styles[sp.ts as usize];
                let st = &sp.style;
                let top_y = baseline - tsd.metrics.ascent - st.padding[0].px - st.border_px(0);
                let bot_y = baseline + tsd.metrics.descent + st.padding[2].px + st.border_px(2);
                frags.push(Frag::Span { rect: Rect::new(*sx, top_y, (ex - sx).max(0.0), bot_y - top_y), span: *sid, first: *first, last: *last });
            }
            // Where a box out of the flow would have been: after what comes
            // before it, or for a block on the next line.
            let own_line = |this: &LayoutBox, ci: usize, x: f32, after: bool| match this.children[ci].style.static_block && !s.rtl {
                true => (x0, if after { y + line_h } else { y }),
                false => (x, y),
            };
            for (pi, p) in placed.iter().enumerate() {
                match p.kind {
                    0 => {
                        if let Atom::Word { glyphs, ts, node, width, text, .. } = &ifc.atoms[p.idx] {
                            frags.push(Frag::Text { x: p.x, baseline: baseline + p.shift, w: *width, glyphs: glyphs.clone(), ts: *ts, node: *node, text: text.clone() });
                        }
                    }
                    1 => {
                        let child = &mut self.children[p.idx];
                        let mb = child.margin_box();
                        let ty = match child.style.vertical_align {
                            VerticalAlign::Top => y,
                            VerticalAlign::Bottom => y + line_h - mb.h,
                            _ => baseline - p.a,
                        };
                        child.translate(p.x - mb.x, ty - mb.y);
                    }
                    _ => {
                        let (x, y) = own_line(self, p.idx, p.x, placed[..pi].iter().any(|q| q.kind != 2));
                        self.children[p.idx].layout_abs(ctx, x, y, abs);
                    }
                }
            }
            // Absolutely positioned atoms past the content end.
            for k in content_end..end {
                if let Atom::Abs(ci) = ifc.atoms[k] {
                    let (x, y) = own_line(self, ci as usize, x, !only_ws);
                    self.children[ci as usize].layout_abs(ctx, x, y, abs);
                }
            }
            if line_h > 0.0 || forced {
                if self.first_baseline.is_none() && !only_ws {
                    self.first_baseline = Some(baseline);
                }
                if !only_ws {
                    self.last_baseline = Some(baseline);
                }
                lines.push(LineBox { rect: Rect::new(l, y, r - l, line_h), baseline, frags, ellipsis: None });
                y += line_h;
            }
            first_line = false;
            let prev_i = i;
            i = next;
            if i <= prev_i {
                i = prev_i + 1; // always make progress
            }
        }
        // Relative positioning for atomic children.
        for a in &ifc.atoms {
            if let Atom::Box(ci) = a {
                self.children[*ci as usize].apply_relative(width, definite_h);
            }
        }
        self.lines = lines;
        self.ifc = Some(ifc);
        for ch in &mut self.children {
            ch.elided = false;
        }
        let shortens = s.text_overflow_ellipsis && (s.overflow != Overflow::Visible || self.kind == BoxKind::Anonymous);
        if shortens && !matches!(self.widget, Some(Widget::Edit { .. })) {
            for i in 0..self.lines.len() {
                self.end_line(ctx, i, false);
            }
        }
        if self.first_baseline.is_none() && self.lines.is_empty() {
            // Abs/float-only content.
        }
        y - top
    }

    // -----------------------------------------------------------------
    // Flexbox
    // -----------------------------------------------------------------

    /// Ends line `i` with "…" if it does not fit, or in any case (`always`).
    fn end_line(&mut self, ctx: &mut LayoutCtx, i: usize, always: bool) {
        let Some(ifc) = self.ifc.as_deref() else { return };
        let (from, to) = (self.content.x, self.content.right());
        let line = &self.lines[i];
        // Atomic inlines of this line.
        let boxes: Vec<(usize, Rect)> = ifc
            .atoms
            .iter()
            .filter_map(|a| if let Atom::Box(c) = a { Some((*c as usize, self.children[*c as usize].margin_box())) } else { None })
            .filter(|(_, m)| m.y < line.rect.bottom() && m.bottom() > line.rect.y)
            .collect();
        let texts = || line.frags.iter().filter_map(|f| if let Frag::Text { x, w, glyphs, .. } = f { Some((*x, *w, glyphs)) } else { None });
        let ends = texts().map(|t| (t.0, t.0 + t.1)).chain(boxes.iter().map(|b| (b.1.x, b.1.right())));
        let (first, last) = ends.fold((f32::MAX, f32::MIN), |a, b| (a.0.min(b.0), a.1.max(b.1)));
        if first > last {
            return;
        }
        let rtl = self.style.rtl;
        let fits = if rtl { first >= from - 0.5 } else { last <= to + 0.5 };
        if fits && !always {
            return;
        }
        let t = &ifc.text_styles[0];
        let mut glyphs = Vec::new();
        let w = ctx.fonts.shape(t.face, t.style.font_size, "…", &mut glyphs);
        let (lo, hi) = if rtl { ((from + w).min(to), f32::MAX) } else { (f32::MIN, (to - w).max(from)) };
        // The first thing that does not fit hides what comes after it.
        let pieces: Vec<(f32, f32)> = texts()
            .flat_map(|(x, w, g)| extents(g, w).map(move |(_, a, b)| (x + a, x + b)))
            .chain(boxes.iter().map(|b| (b.1.x, b.1.right())))
            .collect();
        let mut edge = if rtl { last.min(to) } else { first.max(from) };
        let mut stop = if rtl { f32::MIN } else { f32::MAX };
        for &(a, b) in &pieces {
            if rtl && a < lo - 0.01 {
                stop = stop.max(b);
            } else if !rtl && b > hi + 0.01 {
                stop = stop.min(a);
            }
        }
        for (a, b) in pieces {
            if rtl && a >= stop - 0.01 {
                edge = edge.min(a);
            } else if !rtl && b <= stop + 0.01 {
                edge = edge.max(b);
            }
        }
        let e = if rtl {
            Ellipsis { from: edge, to: f32::MAX, x: edge - w, glyphs: glyphs.into(), ts: 0 }
        } else {
            Ellipsis { from: f32::MIN, to: edge, x: edge, glyphs: glyphs.into(), ts: 0 }
        };
        for (c, m) in boxes {
            self.children[c].elided = m.x < e.from - 0.01 || m.right() > e.to + 0.01;
        }
        self.lines[i].ellipsis = Some(Box::new(e));
    }

    /// How many lines the blocks in here have.
    fn count_lines(&self) -> usize {
        self.lines.len() + self.flow_blocks().map(|c| c.count_lines()).sum::<usize>()
    }

    fn flow_blocks(&self) -> impl Iterator<Item = &LayoutBox> {
        let none = self.ifc.is_some();
        self.children.iter().filter(move |c| !none && c.holds_lines())
    }

    fn holds_lines(&self) -> bool {
        matches!(self.kind, BoxKind::Block | BoxKind::Anonymous) && !self.style.is_out_of_flow() && self.style.float == Float::None
    }

    /// `-webkit-line-clamp`: ends the text at line `n` (from 1), if there
    /// are more. Returns the bottom of that line.
    fn clamp_lines(&mut self, ctx: &mut LayoutCtx, mut n: usize) -> Option<f32> {
        if self.ifc.is_some() {
            let l = self.lines.get(n - 1)?;
            let (bottom, baseline) = (l.rect.bottom(), l.baseline);
            self.last_baseline = Some(baseline);
            self.end_line(ctx, n - 1, true);
            return Some(bottom);
        }
        for c in self.children.iter_mut().filter(|c| c.holds_lines()) {
            let has = c.count_lines();
            if n <= has {
                return c.clamp_lines(ctx, n);
            }
            n -= has;
        }
        None
    }

    /// A fieldset's rendered legend straddles the top border; the content
    /// starts below whichever is taller (HTML §15.3.13).
    fn layout_fieldset(&mut self, ctx: &mut LayoutCtx, floats: &mut FloatCtx, abs: AbsCb, definite_h: Option<f32>, k: usize) -> f32 {
        let mut lg = self.children.remove(k);
        let top = self.content.y - self.padding.t - self.border.t;
        lg.layout(ctx, Constraint { x: self.content.x, y: top, cb_w: self.content.w, cb_h: None, width: WidthMode::Shrink, height: None }, None, abs);
        let mb = lg.margin_box();
        lg.translate(self.content.x - mb.x, top - mb.y);
        let lh = mb.h;
        let bt = self.border.t;
        let extra = (lh - bt).max(0.0);
        self.padding.t += extra;
        self.content.y += extra;
        let line_y = top + extra / 2.0;
        let mb = lg.margin_box();
        let h = self.layout_block_children(ctx, floats, abs, definite_h.map(|h| (h - extra).max(0.0)));
        self.children.insert(k, lg);
        self.widget = Some(Widget::Fieldset { legend: k, line_y, gap: (mb.x, mb.right()) });
        h
    }

    fn layout_flex(&mut self, ctx: &mut LayoutCtx, definite_h: Option<f32>, abs: AbsCb, cb_h: Option<f32>) -> f32 {
        let s = self.style.clone();
        let row = matches!(s.flex_direction, FlexDirection::Row | FlexDirection::RowReverse);
        let reverse = matches!(s.flex_direction, FlexDirection::RowReverse | FlexDirection::ColumnReverse);
        let cw = self.content.w;
        let x0 = self.content.x;
        let y0 = self.content.y;
        let col_gap = s.column_gap.resolve(cw);
        let row_gap = s.row_gap.resolve(cw);
        let mut children = std::mem::take(&mut self.children);

        let mut order: Vec<usize> = (0..children.len()).filter(|&i| !children[i].style.is_out_of_flow()).collect();
        order.sort_by_key(|&i| children[i].style.order);
        for i in 0..children.len() {
            if children[i].style.is_out_of_flow() {
                children[i].layout_abs(ctx, x0, y0, abs);
            }
        }

        let content_h;
        if row {
            // Hypothetical main sizes (outer, border-box + margins).
            struct Item {
                idx: usize,
                base: f32,  // content-box main size
                extra: f32, // padding+border+margin (main)
                min: f32,
                max: f32,
                grow: f32,
                shrink: f32,
                auto_margins: u32,
            }
            let mut items: Vec<Item> = Vec::new();
            for &i in &order {
                let ch = &mut children[i];
                ch.compute_edges(cw);
                let cs = ch.style.clone();
                let extra = ch.padding.h() + ch.border.h() + ch.margin.h();
                let base = match cs.flex_basis.filter(|b| !(b.has_pct() && cw <= 0.0)) {
                    Some(b) => ch.content_size(b, cw, true),
                    None => match cs.width {
                        Some(w) => ch.content_size(w, cw, true),
                        None => {
                            if ch.is_replaced() {
                                ch.replaced_size(ctx, cw, definite_h).0
                            } else {
                                (ch.intrinsic(ctx).1 - extra).max(0.0)
                            }
                        }
                    },
                };
                let min_auto = if cs.overflow != Overflow::Visible {
                    0.0
                } else if ch.is_replaced() {
                    0.0
                } else if let Some(w) = cs.width {
                    ch.content_size(w, cw, true).min((ch.intrinsic(ctx).0 - extra).max(0.0))
                } else {
                    (ch.intrinsic(ctx).0 - extra).max(0.0)
                };
                let min = if !cs.min_width_auto { ch.content_size(cs.min_width, cw, true) } else { min_auto };
                let max = cs.max_width.map_or(f32::INFINITY, |m| ch.content_size(m, cw, true));
                let auto_margins = cs.margin[1].is_none() as u32 + cs.margin[3].is_none() as u32;
                items.push(Item { idx: i, base, extra, min, max: max.max(min), grow: cs.flex_grow, shrink: cs.flex_shrink, auto_margins });
            }
            // Break into lines.
            let mut lines: Vec<Vec<usize>> = Vec::new();
            let mut cur: Vec<usize> = Vec::new();
            let mut used = 0.0;
            for (k, it) in items.iter().enumerate() {
                let outer = it.base.clamp(it.min, it.max) + it.extra;
                if s.flex_wrap && !cur.is_empty() && used + col_gap + outer > cw + 0.01 {
                    lines.push(std::mem::take(&mut cur));
                    used = 0.0;
                }
                if !cur.is_empty() {
                    used += col_gap;
                }
                used += outer;
                cur.push(k);
            }
            if !cur.is_empty() {
                lines.push(cur);
            }
            let mut y = y0;
            let n_lines = lines.len();
            let mut line_results: Vec<(f32, f32)> = Vec::new(); // (y, cross)
            for line in &lines {
                // Resolve flexible lengths.
                let mut sizes: Vec<f32> = line.iter().map(|&k| items[k].base.clamp(items[k].min, items[k].max)).collect();
                let gaps = col_gap * (line.len().saturating_sub(1)) as f32;
                let mut frozen = vec![false; line.len()];
                for _ in 0..4 {
                    let total: f32 = line.iter().enumerate().map(|(n, &k)| sizes[n] + items[k].extra).sum::<f32>() + gaps;
                    let free = cw - total;
                    if free.abs() < 0.01 {
                        break;
                    }
                    let mut changed = false;
                    if free > 0.0 {
                        let sum_g: f32 = line.iter().enumerate().filter(|(n, _)| !frozen[*n]).map(|(_, &k)| items[k].grow).sum();
                        if sum_g <= 0.0 {
                            break;
                        }
                        let share = if sum_g < 1.0 { free * sum_g } else { free };
                        for (n, &k) in line.iter().enumerate() {
                            if frozen[n] || items[k].grow <= 0.0 {
                                continue;
                            }
                            let ns = sizes[n] + share * items[k].grow / sum_g;
                            let cl = ns.clamp(items[k].min, items[k].max);
                            if cl != ns {
                                frozen[n] = true;
                            }
                            sizes[n] = cl;
                            changed = true;
                        }
                    } else {
                        let sum_s: f32 = line.iter().enumerate().filter(|(n, _)| !frozen[*n]).map(|(n, &k)| items[k].shrink * sizes[n].max(1.0)).sum();
                        if sum_s <= 0.0 {
                            break;
                        }
                        for (n, &k) in line.iter().enumerate() {
                            if frozen[n] || items[k].shrink <= 0.0 {
                                continue;
                            }
                            let ns = sizes[n] + free * items[k].shrink * sizes[n].max(1.0) / sum_s;
                            let cl = ns.clamp(items[k].min, items[k].max);
                            if cl != ns {
                                frozen[n] = true;
                            }
                            sizes[n] = cl;
                            changed = true;
                        }
                    }
                    if !changed {
                        break;
                    }
                }
                // Lay out items at their final widths.
                let mut cross: f32 = 0.0;
                for (n, &k) in line.iter().enumerate() {
                    let it = &items[k];
                    let ch = &mut children[it.idx];
                    let bw = sizes[n] + ch.padding.h() + ch.border.h();
                    ch.layout(ctx, Constraint { x: 0.0, y: 0.0, cb_w: cw, cb_h: definite_h, width: WidthMode::Exact(bw), height: None }, None, abs);
                    cross = cross.max(ch.margin_box().h);
                }
                if n_lines == 1 {
                    match definite_h {
                        Some(h) => cross = h,
                        // min/max-height bound the line before items are aligned.
                        None => cross = self.clamp_height(cross, cb_h),
                    }
                }
                // Main-axis placement.
                let used: f32 = line.iter().enumerate().map(|(n, &k)| sizes[n] + items[k].extra).sum::<f32>() + gaps;
                let free = cw - used;
                let n_auto: u32 = line.iter().map(|&k| items[k].auto_margins).sum();
                let (mut start, between) = if n_auto > 0 && free > 0.0 {
                    (0.0, 0.0)
                } else {
                    let free = free.max(if matches!(s.justify_content, Align::Start | Align::SpaceBetween) { free } else { free });
                    let cnt = line.len() as f32;
                    match s.justify_content {
                        Align::End => (free, 0.0),
                        Align::Center => (free / 2.0, 0.0),
                        Align::SpaceBetween if cnt > 1.0 && free > 0.0 => (0.0, free / (cnt - 1.0)),
                        Align::SpaceAround if free > 0.0 => (free / cnt / 2.0, free / cnt),
                        Align::SpaceEvenly if free > 0.0 => (free / (cnt + 1.0), free / (cnt + 1.0)),
                        _ => (0.0, 0.0),
                    }
                };
                let auto_share = if n_auto > 0 && free > 0.0 { free / n_auto as f32 } else { 0.0 };
                if reverse {
                    start = cw - start;
                }
                let mut x = start;
                for &k in line.iter() {
                    let it = &items[k];
                    let ch = &mut children[it.idx];
                    let cs = ch.style.clone();
                    let ml_auto = if cs.margin[3].is_none() { auto_share } else { 0.0 };
                    let mr_auto = if cs.margin[1].is_none() { auto_share } else { 0.0 };
                    let mb = ch.margin_box();
                    let align = if cs.align_self == Align::Auto { s.align_items } else { cs.align_self };
                    // Stretch
                    if align == Align::Stretch && cs.height.is_none() && cs.margin[0].is_some() && cs.margin[2].is_some() {
                        let edges = ch.padding.v() + ch.border.v();
                        let target = ch.clamp_height((cross - ch.margin.v() - edges).max(0.0), Some(cross)) + edges;
                        if target > ch.border_box().h + 0.01 {
                            let bw = ch.border_box().w;
                            ch.layout(ctx, Constraint { x: 0.0, y: 0.0, cb_w: cw, cb_h: Some(target), width: WidthMode::Exact(bw), height: Some(target) }, None, abs);
                        }
                    }
                    let mb2 = ch.margin_box();
                    let cy = match align {
                        Align::End => cross - mb2.h,
                        Align::Center => (cross - mb2.h) / 2.0,
                        _ => 0.0,
                    };
                    let cy = if cs.margin[0].is_none() && cs.margin[2].is_none() {
                        (cross - mb2.h) / 2.0
                    } else if cs.margin[0].is_none() {
                        cross - mb2.h
                    } else {
                        cy
                    };
                    let _ = mb;
                    let item_x = if reverse { x - mr_auto - mb2.w } else { x + ml_auto };
                    ch.translate(x0 + item_x - mb2.x, y + cy - mb2.y);
                    ch.apply_relative(cw, definite_h);
                    let adv = ml_auto + mb2.w + mr_auto + col_gap + between;
                    if reverse {
                        x -= adv;
                    } else {
                        x += adv;
                    }
                }
                line_results.push((y, cross));
                y += cross + row_gap;
            }
            if n_lines > 0 {
                y -= row_gap;
            }
            content_h = y - y0;
            if let Some(first) = order.first() {
                self.set_flex_baseline(&children[*first]);
            }
        } else {
            // Column direction.
            let mut y = 0.0;
            let mut placed: Vec<(usize, f32)> = Vec::new();
            for &i in &order {
                let ch = &mut children[i];
                ch.compute_edges(cw);
                let cs = ch.style.clone();
                let align = if cs.align_self == Align::Auto { s.align_items } else { cs.align_self };
                let width = if align == Align::Stretch && cs.width.is_none() && cs.margin[1].is_some() && cs.margin[3].is_some() {
                    WidthMode::Fill
                } else {
                    WidthMode::Shrink
                };
                let height = cs.flex_basis.and_then(|b| b.resolve_opt(definite_h)).filter(|_| cs.height.is_none() || true).filter(|b| *b > 0.0);
                ch.layout(ctx, Constraint { x: 0.0, y: 0.0, cb_w: cw, cb_h: definite_h, width, height: height.map(|h| h + 0.0) }, None, abs);
                placed.push((i, y));
                y += ch.margin_box().h + row_gap;
            }
            if !placed.is_empty() {
                y -= row_gap;
            }
            let total = y;
            // Grow / shrink with a definite height.
            if let Some(h) = definite_h {
                let free = h - total;
                let sum_g: f32 = order.iter().map(|&i| children[i].style.flex_grow).sum();
                if free > 0.0 && sum_g > 0.0 {
                    let mut acc = 0.0;
                    for (i, py) in placed.iter_mut() {
                        *py += acc;
                        let g = children[*i].style.flex_grow;
                        if g > 0.0 {
                            let add = free * g / sum_g;
                            let ch = &mut children[*i];
                            let bb = ch.border_box();
                            let bw = bb.w;
                            ch.layout(ctx, Constraint { x: 0.0, y: 0.0, cb_w: cw, cb_h: definite_h, width: WidthMode::Exact(bw), height: Some(bb.h + add) }, None, abs);
                            acc += add;
                        }
                    }
                    y = h;
                }
            }
            // Shrink when the items overflow the definite height or, with
            // an auto height, the max-height that will clamp it (flex
            // lengths are resolved against the clamped size). An item's
            // floor is its min-height, or 0 for a scroll container whose
            // min-height is auto; other items keep their content height.
            let limit = definite_h.or_else(|| {
                let c = self.clamp_height(total, cb_h);
                (c < total - 0.5).then_some(c)
            });
            if let Some(limit) = limit.filter(|l| total > l + 0.5) {
                let mut sizes: Vec<f32> = placed.iter().map(|(i, _)| children[*i].border_box().h).collect();
                let floors: Vec<f32> = placed
                    .iter()
                    .map(|(i, _)| {
                        let ch = &children[*i];
                        let st = &ch.style;
                        let edges = ch.padding.v() + ch.border.v();
                        let bh = ch.border_box().h;
                        if st.flex_shrink <= 0.0 {
                            return bh;
                        }
                        match st.min_height.resolve_opt(definite_h).filter(|v| *v > 0.0) {
                            Some(v) => (if st.box_sizing_border { v } else { v + edges }).min(bh),
                            None if st.overflow != Overflow::Visible => edges.min(bh),
                            None => bh,
                        }
                    })
                    .collect();
                let mut frozen: Vec<bool> = sizes.iter().zip(&floors).map(|(s, f)| s <= f).collect();
                let mut over = total - limit;
                for _ in 0..4 {
                    let weight: f32 = placed.iter().enumerate().filter(|(n, _)| !frozen[*n]).map(|(n, (i, _))| children[*i].style.flex_shrink * sizes[n]).sum();
                    if over <= 0.01 || weight <= 0.0 {
                        break;
                    }
                    let mut taken = 0.0;
                    for (n, (i, _)) in placed.iter().enumerate() {
                        if frozen[n] {
                            continue;
                        }
                        let want = over * children[*i].style.flex_shrink * sizes[n] / weight;
                        let new = (sizes[n] - want).max(floors[n]);
                        if new <= floors[n] {
                            frozen[n] = true;
                        }
                        taken += sizes[n] - new;
                        sizes[n] = new;
                    }
                    over -= taken;
                }
                let mut acc = 0.0;
                for (n, (i, py)) in placed.iter_mut().enumerate() {
                    let ch = &mut children[*i];
                    let bb = ch.border_box();
                    if sizes[n] < bb.h - 0.01 {
                        let bw = bb.w;
                        ch.layout(ctx, Constraint { x: 0.0, y: 0.0, cb_w: cw, cb_h: definite_h, width: WidthMode::Exact(bw), height: Some(sizes[n]) }, None, abs);
                    }
                    *py = acc;
                    acc += ch.margin_box().h + row_gap;
                }
                y = if placed.is_empty() { 0.0 } else { acc - row_gap };
            }
            let used = placed.last().map_or(0.0, |(i, py)| py + children[*i].margin_box().h);
            let free = definite_h.map_or(0.0, |h| h - used);
            let cnt = placed.len() as f32;
            let (start, between) = if free > 0.0 {
                match s.justify_content {
                    Align::End => (free, 0.0),
                    Align::Center => (free / 2.0, 0.0),
                    Align::SpaceBetween if cnt > 1.0 => (0.0, free / (cnt - 1.0)),
                    Align::SpaceAround => (free / cnt / 2.0, free / cnt),
                    Align::SpaceEvenly => (free / (cnt + 1.0), free / (cnt + 1.0)),
                    _ => (0.0, 0.0),
                }
            } else {
                (0.0, 0.0)
            };
            let total_h = definite_h.unwrap_or(used);
            // Auto margins on the main axis take the free space first
            // (CSS Flexbox §8.1); justify-content then has none left.
            let n_auto: usize = placed.iter().map(|(i, _)| children[*i].style.margin[0].is_none() as usize + children[*i].style.margin[2].is_none() as usize).sum();
            let (start, between) = if free > 0.0 && n_auto > 0 { (0.0, 0.0) } else { (start, between) };
            let auto_share = if free > 0.0 && n_auto > 0 { free / n_auto as f32 } else { 0.0 };
            let mut auto_acc = 0.0;
            for (n, (i, py)) in placed.iter().enumerate() {
                let ch = &mut children[*i];
                let cs = ch.style.clone();
                if cs.margin[0].is_none() {
                    auto_acc += auto_share;
                }
                let py = &(py + auto_acc);
                if cs.margin[2].is_none() {
                    auto_acc += auto_share;
                }
                let mb = ch.margin_box();
                let align = if cs.align_self == Align::Auto { s.align_items } else { cs.align_self };
                let cx = if cs.margin[1].is_none() && cs.margin[3].is_none() {
                    (cw - mb.w) / 2.0
                } else if cs.margin[3].is_none() {
                    cw - mb.w
                } else {
                    match align {
                        Align::End => cw - mb.w,
                        Align::Center => (cw - mb.w) / 2.0,
                        _ => 0.0,
                    }
                };
                let iy = if reverse { total_h - (py + start + between * n as f32) - mb.h } else { py + start + between * n as f32 };
                ch.translate(x0 + cx - mb.x, y0 + iy - mb.y);
                ch.apply_relative(cw, definite_h);
            }
            content_h = y.max(used);
            if let Some((i, _)) = placed.first() {
                self.set_flex_baseline(&children[*i]);
            }
        }
        self.children = children;
        content_h
    }

    // -----------------------------------------------------------------
    // Tables
    // -----------------------------------------------------------------

    fn layout_table(&mut self, ctx: &mut LayoutCtx, abs: AbsCb, definite_h: Option<f32>) -> f32 {
        let s = self.style.clone();
        let spacing = if s.border_collapse { 0.0 } else { s.border_spacing };
        let tw = self.content.w;
        let x0 = self.content.x;
        let y0 = self.content.y;
        let mut children = std::mem::take(&mut self.children);

        // Build the cell grid.
        let mut grid: Vec<Vec<Option<(usize, usize)>>> = Vec::new(); // [row][col] -> (row child, cell child)
        let mut cells: Vec<(usize, usize, usize, usize, u32, u32)> = Vec::new(); // (row idx, cell idx, r, c, colspan, rowspan)
        let row_ids: Vec<usize> = (0..children.len()).filter(|&i| children[i].kind == BoxKind::TableRow).collect();
        for (r, &ri) in row_ids.iter().enumerate() {
            if grid.len() <= r {
                grid.push(Vec::new());
            }
            let mut c = 0;
            for (ci, cell) in children[ri].children.iter().enumerate() {
                let (cs, rs) = match cell.kind {
                    BoxKind::TableCell { colspan, rowspan } => (colspan.clamp(1, 1000), rowspan.clamp(1, 1000)),
                    _ => (1, 1),
                };
                while grid[r].get(c).map_or(false, |x| x.is_some()) {
                    c += 1;
                }
                for dr in 0..rs as usize {
                    let rr = r + dr;
                    if rr >= row_ids.len() {
                        break;
                    }
                    while grid.len() <= rr {
                        grid.push(Vec::new());
                    }
                    for dc in 0..cs as usize {
                        let cc = c + dc;
                        if grid[rr].len() <= cc {
                            grid[rr].resize(cc + 1, None);
                        }
                        grid[rr][cc] = Some((ri, ci));
                    }
                }
                cells.push((ri, ci, r, c, cs, rs));
                c += cs as usize;
            }
        }
        let ncols = grid.iter().map(|r| r.len()).max().unwrap_or(0);
        let nrows = row_ids.len();

        // Column min/max widths.
        let mut cmin = vec![0.0f32; ncols];
        let mut cmax = vec![0.0f32; ncols];
        let mut cfixed: Vec<Option<f32>> = vec![None; ncols];
        let mut multi: Vec<(usize, usize, f32, f32)> = Vec::new();
        for (k, w) in self.cols.iter().take(ncols).enumerate() {
            if let Some(w) = w {
                let f = w.resolve(tw).max(0.0);
                cfixed[k] = Some(f);
                cmax[k] = f;
            }
        }
        let from_cols: Vec<bool> = cfixed.iter().map(Option::is_some).collect();
        // `table-layout: fixed`: the first row alone sets the columns, whatever
        // is in the cells.
        let by_first_row = s.table_fixed && (s.width.is_some() || s.width_kw != 0);
        for &(ri, ci, r, c, cs, _) in &cells {
            let cell = &mut children[ri].children[ci];
            if by_first_row {
                if let Some(w) = cell.style.width.filter(|_| r == 0) {
                    cell.compute_edges(tw);
                    let f = if w.has_pct() { w.resolve(tw) } else { cell.content_size(w, tw, true) + cell.padding.h() + cell.border.h() };
                    let end = (c + cs as usize).min(ncols);
                    for k in (c..end).filter(|&k| !from_cols[k]) {
                        cfixed[k] = Some(((f - spacing * (cs - 1) as f32) / cs as f32).max(0.0));
                    }
                }
                continue;
            }
            let (mn, mx) = cell.intrinsic(ctx);
            let fixed = cell.style.width.filter(|w| !w.has_pct()).map(|w| {
                cell.compute_edges(tw);
                cell.content_size(w, tw, true) + cell.padding.h() + cell.border.h()
            });
            let pct = cell.style.width.filter(|w| w.has_pct()).map(|w| w.resolve(tw));
            let (mn, mx) = match fixed.or(pct) {
                Some(f) => (mn.max(f.min(mn.max(f))), f.max(mn)),
                // A column's own width goes before what its cells would like.
                None if cs == 1 && from_cols.get(c) == Some(&true) => (mn, mn),
                None => (mn, mx),
            };
            if cs == 1 && c < ncols {
                cmin[c] = cmin[c].max(mn);
                cmax[c] = cmax[c].max(mx);
                if let Some(f) = fixed.or(pct) {
                    cfixed[c] = Some(cfixed[c].map_or(f, |x: f32| x.max(f)));
                }
            } else {
                multi.push((c, cs as usize, mn, mx));
            }
        }
        for (c, span, mn, mx) in multi {
            let end = (c + span).min(ncols);
            if end <= c {
                continue;
            }
            let gaps = spacing * (end - c - 1) as f32;
            let cur_min: f32 = cmin[c..end].iter().sum::<f32>() + gaps;
            let cur_max: f32 = cmax[c..end].iter().sum::<f32>() + gaps;
            let n = (end - c) as f32;
            if mn > cur_min {
                for k in c..end {
                    cmin[k] += (mn - cur_min) / n;
                }
            }
            if mx > cur_max {
                for k in c..end {
                    cmax[k] += (mx - cur_max) / n;
                }
            }
        }
        for k in 0..ncols {
            cmax[k] = cmax[k].max(cmin[k]);
        }
        let spacing_total = spacing * (ncols as f32 + 1.0);
        let sum_min: f32 = cmin.iter().sum();
        let sum_max: f32 = cmax.iter().sum();
        let avail = (tw - spacing_total).max(0.0);
        let mut widths = vec![0.0f32; ncols];
        if by_first_row {
            let set: f32 = cfixed.iter().flatten().sum();
            let open = cfixed.iter().filter(|f| f.is_none()).count();
            let rest = (avail - set).max(0.0);
            for k in 0..ncols {
                widths[k] = match cfixed[k] {
                    None => rest / open as f32,
                    Some(f) if open == 0 && set > 0.0 => f + rest * f / set,
                    Some(f) => f,
                };
            }
        } else if sum_max <= avail {
            let auto_width = s.width.is_none();
            let extra = if auto_width { 0.0 } else { avail - sum_max };
            // Distribute extra to non-fixed columns first.
            let flex_cols: Vec<usize> = (0..ncols).filter(|&k| cfixed[k].is_none()).collect();
            let flex_sum: f32 = flex_cols.iter().map(|&k| cmax[k]).sum();
            for k in 0..ncols {
                widths[k] = cmax[k];
            }
            if extra > 0.0 {
                if !flex_cols.is_empty() {
                    for &k in &flex_cols {
                        widths[k] += if flex_sum > 0.0 { extra * cmax[k] / flex_sum } else { extra / flex_cols.len() as f32 };
                    }
                } else if sum_max > 0.0 {
                    for k in 0..ncols {
                        widths[k] += extra * cmax[k] / sum_max;
                    }
                }
            }
        } else if sum_min >= avail {
            widths = cmin.clone();
        } else {
            let range = sum_max - sum_min;
            let free = avail - sum_min;
            for k in 0..ncols {
                widths[k] = cmin[k] + if range > 0.0 { free * (cmax[k] - cmin[k]) / range } else { 0.0 };
            }
        }
        let table_inner_w = widths.iter().sum::<f32>() + spacing_total;
        if (s.width.is_none() && table_inner_w < tw) || table_inner_w > tw {
            // Auto tables shrink to their content; no table is narrower than
            // its minimum content width.
            self.content.w = table_inner_w.max(0.0);
        }
        let mut col_x = vec![0.0f32; ncols + 1];
        col_x[0] = spacing;
        for k in 0..ncols {
            col_x[k + 1] = col_x[k] + widths[k] + spacing;
        }

        // Captions first.
        let mut y = y0;
        for ch in children.iter_mut() {
            if ch.kind == BoxKind::Caption {
                ch.layout(ctx, Constraint { x: x0, y, cb_w: self.content.w, cb_h: None, width: WidthMode::Fill, height: None }, None, abs);
                y = ch.margin_box().bottom();
            }
        }
        y += spacing;

        // Lay out cells to find row heights.
        let mut row_h = vec![0.0f32; nrows];
        for &(ri, ci, r, c, cs, rs) in &cells {
            let end = (c + cs as usize).min(ncols);
            let w = col_x[end] - col_x[c] - spacing;
            let cell = &mut children[ri].children[ci];
            cell.layout(ctx, Constraint { x: 0.0, y: 0.0, cb_w: w, cb_h: None, width: WidthMode::Exact(w), height: None }, None, abs);
            let h = cell.border_box().h;
            if rs == 1 {
                row_h[r] = row_h[r].max(h);
            }
        }
        for (r, &ri) in row_ids.iter().enumerate() {
            if let Some(h) = children[ri].style.height.and_then(|h| h.resolve_opt(None)) {
                row_h[r] = row_h[r].max(h);
            }
        }
        for &(ri, ci, r, _c, _cs, rs) in &cells {
            if rs > 1 {
                let end = (r + rs as usize).min(nrows);
                let h = children[ri].children[ci].border_box().h;
                let cur: f32 = row_h[r..end].iter().sum::<f32>() + spacing * (end - r - 1) as f32;
                if h > cur {
                    row_h[end - 1] += h - cur;
                }
            }
        }
        // A table taller than its rows stretches those without a height.
        if let Some(h) = definite_h {
            let extra = h - (y - y0) - row_h.iter().sum::<f32>() - spacing * nrows as f32;
            let auto: Vec<usize> = (0..nrows).filter(|&r| children[row_ids[r]].style.height.is_none()).collect();
            let grow = if auto.is_empty() { (0..nrows).collect() } else { auto };
            let sum: f32 = grow.iter().map(|&r| row_h[r]).sum();
            if extra > 0.0 {
                for &r in &grow {
                    row_h[r] += if sum > 0.0 { extra * row_h[r] / sum } else { extra / grow.len() as f32 };
                }
            }
        }
        let mut row_y = vec![0.0f32; nrows + 1];
        row_y[0] = y;
        for r in 0..nrows {
            row_y[r + 1] = row_y[r] + row_h[r] + spacing;
        }
        // Position rows and cells.
        for (r, &ri) in row_ids.iter().enumerate() {
            let row = &mut children[ri];
            row.compute_edges(tw);
            row.content = Rect::new(x0 + spacing, row_y[r], (col_x[ncols] - 2.0 * spacing).max(0.0), row_h[r]);
            row.border = Edges::default();
            row.padding = Edges::default();
            row.margin = Edges::default();
        }
        for &(ri, ci, r, c, cs, rs) in &cells {
            let end_c = (c + cs as usize).min(ncols);
            let end_r = (r + rs as usize).min(nrows);
            let w = col_x[end_c] - col_x[c] - spacing;
            let h = row_y[end_r] - row_y[r] - spacing;
            let cell = &mut children[ri].children[ci];
            let content_h = cell.border_box().h;
            let va = cell.style.vertical_align;
            cell.layout(ctx, Constraint { x: 0.0, y: 0.0, cb_w: w, cb_h: Some(h), width: WidthMode::Exact(w), height: Some(h) }, None, abs);
            // Vertical alignment of the cell's content.
            let shift = match va {
                VerticalAlign::Top => 0.0,
                VerticalAlign::Bottom => h - content_h,
                VerticalAlign::Baseline => 0.0,
                _ => (h - content_h) / 2.0,
            }
            .max(0.0);
            let bb = cell.border_box();
            cell.translate(x0 + col_x[c] - bb.x, row_y[r] - bb.y);
            if shift > 0.0 {
                let content_rect = cell.content;
                for k in &mut cell.children {
                    k.translate(0.0, shift);
                }
                for l in &mut cell.lines {
                    l.rect.y += shift;
                    l.baseline += shift;
                    for f in &mut l.frags {
                        match f {
                            Frag::Text { baseline, .. } => *baseline += shift,
                            Frag::Span { rect, .. } => rect.y += shift,
                        }
                    }
                }
                cell.content = content_rect;
            }
        }
        let mut bottom = row_y[nrows];
        if nrows == 0 {
            bottom = y;
        }
        self.children = children;
        bottom - y0
    }

    // -----------------------------------------------------------------
    // Intrinsic sizes
    // -----------------------------------------------------------------

    /// (min-content, max-content) outer widths including margins.
    pub fn intrinsic(&mut self, ctx: &mut LayoutCtx) -> (f32, f32) {
        if let Some(c) = self.intrinsic_cache {
            return c;
        }
        let s = self.style.clone();
        let pad = s.padding[1].px + s.padding[3].px;
        let border = s.border_px(1) + s.border_px(3);
        let margin = s.margin[1].map_or(0.0, |l| l.px) + s.margin[3].map_or(0.0, |l| l.px);
        let edges = pad + border;
        let res = if self.is_replaced() {
            let (w, _) = self.replaced_size(ctx, f32::NAN, None);
            let w = w + edges + margin;
            let min = if s.max_width.map_or(false, |m| m.has_pct()) || s.width.map_or(false, |w| w.has_pct()) { 0.0 } else { w };
            (min, w)
        } else if s.contain_inline && s.width.map_or(true, |w| w.has_pct()) {
            let w = edges + margin + if s.min_width.has_pct() { 0.0 } else { s.min_width.px };
            (w, w)
        } else if let Some(w) = s.width.filter(|w| !w.has_pct()) {
            let mut cw = if s.box_sizing_border { (w.px - edges).max(0.0) } else { w.px };
            if let Some(m) = s.max_width.filter(|m| !m.has_pct()) {
                cw = cw.min(if s.box_sizing_border { (m.px - edges).max(0.0) } else { m.px });
            }
            if !s.min_width.has_pct() {
                cw = cw.max(if s.box_sizing_border { (s.min_width.px - edges).max(0.0) } else { s.min_width.px });
            }
            let cw = cw + edges + margin;
            (cw, cw)
        } else {
            let (mn, mx) = match self.kind {
                BoxKind::Flex => {
                    let row = matches!(s.flex_direction, FlexDirection::Row | FlexDirection::RowReverse);
                    let gap = s.column_gap.px;
                    let mut mn: f32 = 0.0;
                    let mut mx: f32 = 0.0;
                    let mut n = 0;
                    for c in self.children.iter_mut().filter(|c| !c.style.is_out_of_flow()) {
                        let (mut a, b) = c.intrinsic(ctx);
                        // A shrinkable item with a fixed width can shrink
                        // to its content-based minimum (min-width wins),
                        // so that is its min-content contribution.
                        if row && c.style.flex_shrink > 0.0 && c.style.width.map_or(false, |w| !w.has_pct()) {
                            a = a.min(c.content_min(ctx));
                        }
                        n += 1;
                        if row {
                            if s.flex_wrap {
                                mn = mn.max(a);
                            } else {
                                mn += a;
                            }
                            mx += b;
                        } else {
                            mn = mn.max(a);
                            mx = mx.max(b);
                        }
                    }
                    if row && n > 1 {
                        mx += gap * (n - 1) as f32;
                        if !s.flex_wrap {
                            mn += gap * (n - 1) as f32;
                        }
                    }
                    (mn, mx)
                }
                BoxKind::Grid => self.grid_intrinsic(ctx),
                BoxKind::Table => {
                    // Columns are as wide as their widest cell, so the
                    // table's widths are sums of per-column maxima (cells
                    // spanning columns count towards the row totals).
                    let spacing = if s.border_collapse { 0.0 } else { s.border_spacing };
                    let mut cmin: Vec<f32> = Vec::new();
                    let mut cmax: Vec<f32> = Vec::new();
                    let mut mn: f32 = 0.0;
                    let mut mx: f32 = 0.0;
                    for r in self.children.iter_mut() {
                        if r.kind == BoxKind::TableRow {
                            let (a, b) = r.intrinsic(ctx);
                            let n = r.children.len() as f32;
                            mn = mn.max(a + spacing * (n + 1.0));
                            mx = mx.max(b + spacing * (n + 1.0));
                            let mut c = 0usize;
                            for cell in r.children.iter_mut() {
                                let span = match cell.kind {
                                    BoxKind::TableCell { colspan, .. } => colspan.clamp(1, 1000) as usize,
                                    _ => 1,
                                };
                                if span == 1 {
                                    let (ca, cb) = cell.intrinsic(ctx);
                                    if cmin.len() <= c {
                                        cmin.resize(c + 1, 0.0);
                                        cmax.resize(c + 1, 0.0);
                                    }
                                    cmin[c] = cmin[c].max(ca);
                                    cmax[c] = cmax[c].max(cb);
                                }
                                c += span;
                            }
                        } else {
                            let (a, _) = r.intrinsic(ctx);
                            mn = mn.max(a);
                        }
                    }
                    let gaps = spacing * (cmin.len() as f32 + 1.0);
                    mn = mn.max(cmin.iter().sum::<f32>() + gaps);
                    mx = mx.max(cmax.iter().sum::<f32>() + gaps);
                    (mn, mx)
                }
                BoxKind::TableRow => {
                    let mut mn = 0.0;
                    let mut mx = 0.0;
                    for c in self.children.iter_mut() {
                        let (a, b) = c.intrinsic(ctx);
                        mn += a;
                        mx += b;
                    }
                    (mn, mx)
                }
                _ => {
                    if let Some(ifc) = self.ifc.take() {
                        let r = self.inline_intrinsic(&ifc, ctx);
                        self.ifc = Some(ifc);
                        r
                    } else {
                        let mut mn: f32 = 0.0;
                        let mut mx: f32 = 0.0;
                        let mut float_run: f32 = 0.0;
                        for c in self.children.iter_mut().filter(|c| !c.style.is_out_of_flow()) {
                            let (a, b) = c.intrinsic(ctx);
                            mn = mn.max(a);
                            if c.style.float != Float::None {
                                float_run += b;
                                mx = mx.max(float_run);
                            } else {
                                float_run = 0.0;
                                mx = mx.max(b);
                            }
                        }
                        (mn, mx)
                    }
                }
            };
            let mut mn = mn;
            let mut mx = mx;
            if let Some(m) = s.max_width.filter(|m| !m.has_pct()) {
                let m = if s.box_sizing_border { (m.px - edges).max(0.0) } else { m.px };
                mx = mx.min(m);
                mn = mn.min(m);
            }
            if !s.min_width.has_pct() && s.min_width.px > 0.0 {
                let m = if s.box_sizing_border { (s.min_width.px - edges).max(0.0) } else { s.min_width.px };
                mx = mx.max(m);
                mn = mn.max(m);
            }
            (mn + edges + margin, mx.max(mn) + edges + margin)
        };
        self.intrinsic_cache = Some(res);
        res
    }

    /// Min-content contribution as if `width` were auto: what a
    /// shrinkable flex item with a fixed width can shrink down to.
    fn content_min(&mut self, ctx: &mut LayoutCtx) -> f32 {
        let saved_style = self.style.clone();
        let saved_cache = self.intrinsic_cache.take();
        let mut st = (*saved_style).clone();
        st.width = None;
        self.style = Arc::new(st);
        let (mn, _) = self.intrinsic(ctx);
        self.style = saved_style;
        self.intrinsic_cache = saved_cache;
        mn
    }

    fn inline_intrinsic(&mut self, ifc: &Ifc, ctx: &mut LayoutCtx) -> (f32, f32) {
        // (Breaks after an atomic box before closing punctuation are
        // ignored here; the min-content width only gets slightly smaller.)
        let mut mn: f32 = 0.0;
        let mut mx: f32 = 0.0;
        let mut line: f32 = 0.0;
        let mut word: f32 = 0.0;
        let wraps = self.style.white_space.wraps();
        for a in &ifc.atoms {
            match a {
                Atom::Word { width, break_before, .. } => {
                    if *break_before && wraps {
                        mn = mn.max(word);
                        word = 0.0;
                    }
                    word += width;
                    line += width;
                }
                Atom::Space { width } => {
                    if wraps {
                        mn = mn.max(word);
                        word = 0.0;
                    } else {
                        word += width;
                    }
                    line += width;
                }
                Atom::SpanStart(i) | Atom::SpanEnd(i) => {
                    let st = &ifc.spans[*i as usize].style;
                    let e = if matches!(a, Atom::SpanStart(_)) {
                        st.margin[3].map_or(0.0, |l| l.px) + st.border_px(3) + st.padding[3].px
                    } else {
                        st.margin[1].map_or(0.0, |l| l.px) + st.border_px(1) + st.padding[1].px
                    };
                    word += e;
                    line += e;
                }
                Atom::Box(ci) => {
                    let (a, b) = self.children[*ci as usize].intrinsic(ctx);
                    // Atomic inlines break like U+FFFC: on both sides.
                    if wraps {
                        mn = mn.max(word).max(a);
                        word = 0.0;
                    } else {
                        word += a;
                    }
                    line += b;
                }
                Atom::Float(ci) => {
                    let (a, b) = self.children[*ci as usize].intrinsic(ctx);
                    mn = mn.max(a);
                    line += b;
                }
                Atom::Break => {
                    mn = mn.max(word);
                    mx = mx.max(line);
                    word = 0.0;
                    line = 0.0;
                }
                Atom::Abs(_) => {}
            }
        }
        mn = mn.max(word);
        mx = mx.max(line);
        let indent = self.style.text_indent.px.max(0.0);
        (mn, mx + indent)
    }
}

fn half_leading(ts: &TextStyle) -> (f32, f32) {
    let m = ts.metrics;
    let content = m.ascent + m.descent;
    let lh = ts.style.line_height_px(m.height());
    let half = (lh - content) / 2.0;
    (m.ascent + half, m.descent + half)
}

/// Lay out the root box for a viewport.
#[allow(dead_code)]
struct Placed {
    kind: u8, // 0 text, 1 box, 2 abs
    idx: usize,
    x: f32,
    w: f32,
    a: f32,
    d: f32,
    shift: f32,
}

/// Simplified Unicode bidi (rules W/N resolved per word, then L2): each word
/// is LTR, RTL or neutral; neutrals between equal directions take that
/// direction, others take the paragraph's. Runs at an odd level are mirrored
/// within the span they occupy; an RTL paragraph mirrors the whole line first.
fn reorder_bidi(placed: &mut [Placed], ifc: &Ifc, base_rtl: bool, line_start: f32, line_end: f32) {
    use crate::font::BidiClass;
    let class = |p: &Placed| -> BidiClass {
        match (&p.kind, &ifc.atoms[p.idx]) {
            (0, Atom::Word { bidi, .. }) => *bidi,
            _ => BidiClass::Neutral,
        }
    };
    let classes: Vec<BidiClass> = placed.iter().map(class).collect();
    if !base_rtl && !classes.contains(&BidiClass::Rtl) {
        return;
    }
    let base = if base_rtl { BidiClass::Rtl } else { BidiClass::Ltr };
    // Resolve neutrals.
    let mut rtl: Vec<bool> = Vec::with_capacity(classes.len());
    for i in 0..classes.len() {
        let d = match classes[i] {
            BidiClass::Neutral => {
                let prev = classes[..i].iter().rev().find(|c| **c != BidiClass::Neutral).copied().unwrap_or(base);
                let next = classes[i + 1..].iter().find(|c| **c != BidiClass::Neutral).copied().unwrap_or(base);
                if prev == next { prev } else { base }
            }
            c => c,
        };
        rtl.push(d == BidiClass::Rtl);
    }
    let mirror = |p: &mut Placed, a: f32, b: f32| p.x = a + (b - (p.x + p.w));
    if base_rtl {
        // Whole line reverses; then LTR runs inside are flipped back.
        for p in placed.iter_mut() {
            mirror(p, line_start, line_end);
        }
        for r in rtl.iter_mut() {
            *r = !*r;
        }
    }
    let mut i = 0;
    while i < placed.len() {
        if !rtl[i] {
            i += 1;
            continue;
        }
        let mut j = i;
        while j + 1 < placed.len() && rtl[j + 1] {
            j += 1;
        }
        let a = placed[i..=j].iter().map(|p| p.x).fold(f32::MAX, f32::min);
        let b = placed[i..=j].iter().map(|p| p.x + p.w).fold(f32::MIN, f32::max);
        for p in &mut placed[i..=j] {
            mirror(p, a, b);
        }
        i = j + 1;
    }
}

pub fn layout_root(root: &mut LayoutBox, ctx: &mut LayoutCtx) {
    let (vw, vh) = ctx.viewport;
    let abs = AbsCb { rect: Rect::new(0.0, 0.0, vw, vh), definite_h: true };
    let mut floats = FloatCtx::default();
    root.layout(ctx, Constraint { x: 0.0, y: 0.0, cb_w: vw, cb_h: Some(vh), width: WidthMode::Fill, height: None }, Some(&mut floats), abs);
}

/// Total scrollable height of the document.
pub fn document_height(b: &LayoutBox) -> f32 {
    fn walk(b: &LayoutBox, max: &mut f32) {
        if b.fixed {
            return;
        }
        let mb = b.margin_box();
        if mb.h > 0.0 || mb.w > 0.0 {
            *max = max.max(mb.bottom());
        }
        for l in &b.lines {
            *max = max.max(l.rect.bottom());
        }
        if b.style.overflow != Overflow::Visible {
            return;
        }
        for c in &b.children {
            walk(c, max);
        }
    }
    let mut m = 0.0;
    walk(b, &mut m);
    m
}

/// Debug dump of the layout tree.
pub fn dump(b: &LayoutBox, doc: &crate::dom::Document, depth: usize, out: &mut String) {
    let bb = b.border_box();
    let name = b.node.and_then(|n| doc.element(n)).map(|e| {
        let mut s = e.name.clone();
        if let Some(id) = &e.id {
            s.push('#');
            s.push_str(id);
        }
        for c in e.classes.iter().take(3) {
            s.push('.');
            s.push_str(c);
        }
        s
    });
    out.push_str(&format!(
        "{}{:?} {} [{:.0},{:.0} {:.0}x{:.0}] lines={} bg={:?}\n",
        "  ".repeat(depth),
        b.kind,
        name.unwrap_or_else(|| "-".into()),
        bb.x, bb.y, bb.w, bb.h,
        b.lines.len(),
        b.style.background_color
    ));
    if let Some(ifc) = &b.ifc {
        if !b.lines.is_empty() && ifc.atoms.len() <= 24 {
            let kinds: Vec<String> = ifc
                .atoms
                .iter()
                .map(|a| match a {
                    Atom::Word { .. } => "W".into(),
                    Atom::Space { .. } => "_".into(),
                    Atom::SpanStart(_) => "<".into(),
                    Atom::SpanEnd(_) => ">".into(),
                    Atom::Box(_) => "B".into(),
                    Atom::Float(_) => "F".into(),
                    Atom::Abs(_) => "A".into(),
                    Atom::Break => "|".into(),
                })
                .collect();
            out.push_str(&format!("{}  atoms: {}\n", "  ".repeat(depth), kinds.join(" ")));
        }
    }
    for c in &b.children {
        dump(c, doc, depth + 1, out);
    }
}

/// A line break opportunity before atom `j` next to an atomic inline
/// (UAX #14 LB20: break before and after U+FFFC), looking through span
/// edges. No break before closing punctuation (LB13) or between an
/// atomic box and the word it is glued to by a no-break space.
fn atomic_break(atoms: &[Atom], start: usize, j: usize) -> bool {
    let mut k = j;
    while k > start {
        k -= 1;
        match &atoms[k] {
            Atom::SpanStart(_) | Atom::SpanEnd(_) => continue,
            prev => {
                return match (prev, &atoms[j]) {
                    (Atom::Box(_), Atom::Box(_)) | (Atom::Word { .. }, Atom::Box(_)) => true,
                    (Atom::Box(_), Atom::Word { text, .. }) => !text.starts_with(|c: char| matches!(c, ',' | '.' | ';' | ':' | '!' | '?' | ')' | ']' | '}' | '\u{a0}' | '%' | '\'' | '"' | '»' | '”' | '’')),
                    _ => false,
                };
            }
        }
    }
    false
}
