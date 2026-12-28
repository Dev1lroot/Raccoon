// SPDX-License-Identifier: AGPL-3.0-or-later
//! Computed style, the cascade, inheritance and selector matching.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use crate::css::{
    self, AttrOp, Combinator, Compound, Cv, Declaration, MediaEnv, PseudoClass, PseudoElement,
    Selector, Stylesheet, Token,
};
use crate::dom::{Document, ElementData, NodeData, NodeId};
use crate::values::*;

// ---------------------------------------------------------------------------
// Computed style
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Display {
    None,
    Contents,
    Block,
    Inline,
    InlineBlock,
    ListItem,
    Flex,
    InlineFlex,
    Grid,
    InlineGrid,
    Table,
    InlineTable,
    TableRowGroup,
    TableHeaderGroup,
    TableFooterGroup,
    TableRow,
    TableCell,
    TableCaption,
    TableColumn,
    TableColumnGroup,
}

impl Display {
    pub fn is_inline_level(self) -> bool {
        matches!(self, Display::Inline | Display::InlineBlock | Display::InlineFlex | Display::InlineTable | Display::InlineGrid)
    }
    pub fn blockify(self) -> Display {
        match self {
            Display::Inline | Display::InlineBlock => Display::Block,
            Display::InlineFlex => Display::Flex,
            Display::InlineTable => Display::Table,
            Display::InlineGrid => Display::Grid,
            Display::TableRowGroup | Display::TableHeaderGroup | Display::TableFooterGroup
            | Display::TableRow | Display::TableCell | Display::TableCaption
            | Display::TableColumn | Display::TableColumnGroup => Display::Block,
            d => d,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Position {
    Static,
    Relative,
    Absolute,
    Fixed,
    Sticky,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Float {
    None,
    Left,
    Right,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextAlign {
    /// `start`: left in LTR, right in RTL (the initial value).
    Start,
    End,
    Left,
    Right,
    Center,
    Justify,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WhiteSpace {
    Normal,
    Pre,
    NoWrap,
    PreWrap,
    PreLine,
}

impl WhiteSpace {
    pub fn collapses_spaces(self) -> bool {
        matches!(self, WhiteSpace::Normal | WhiteSpace::NoWrap | WhiteSpace::PreLine)
    }
    pub fn preserves_newlines(self) -> bool {
        !matches!(self, WhiteSpace::Normal | WhiteSpace::NoWrap)
    }
    pub fn wraps(self) -> bool {
        !matches!(self, WhiteSpace::Pre | WhiteSpace::NoWrap)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BorderStyle {
    None,
    Hidden,
    Solid,
    Dashed,
    Dotted,
    Double,
    Groove,
    Ridge,
    Inset,
    Outset,
    /// The UA style of unstyled form controls: laid out like a 2px border
    /// (as in other browsers) but drawn as a thin native frame.
    Native,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ListStyle {
    None,
    Disc,
    Circle,
    Square,
    Decimal,
    DecimalLeadingZero,
    LowerAlpha,
    UpperAlpha,
    LowerRoman,
    UpperRoman,
    LowerGreek,
    DisclosureOpen,
    DisclosureClosed,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum LineHeight {
    Normal,
    Number(f32),
    Px(f32),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FlexDirection {
    Row,
    RowReverse,
    Column,
    ColumnReverse,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Align {
    Auto,
    Start,
    End,
    Center,
    Stretch,
    Baseline,
    SpaceBetween,
    SpaceAround,
    SpaceEvenly,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VerticalAlign {
    Baseline,
    Top,
    Middle,
    Bottom,
    TextTop,
    TextBottom,
    Sub,
    Super,
    /// A length or percentage (of the line height): raise by this many
    /// 1/64 px (negative lowers).
    Length(i32),
}

impl VerticalAlign {
    /// How far up a `Length` value raises the box, in px.
    pub fn raise(self) -> f32 {
        match self {
            VerticalAlign::Length(v) => v as f32 / 64.0,
            _ => 0.0,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Overflow {
    Visible,
    Hidden,
    Scroll,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextTransform {
    None,
    Uppercase,
    Lowercase,
    Capitalize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct TextDecoration {
    pub underline: bool,
    pub overline: bool,
    pub line_through: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub enum BackgroundImage {
    None,
    Url(String),
    /// Stop positions are lengths along the gradient line (percentages of
    /// its length; for conic gradients, of a turn); missing ones are spread
    /// out when painting.
    Gradient { kind: GradientKind, stops: Vec<(Color, Option<Len>)>, repeating: bool },
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum GradientKind {
    /// Angle in degrees. `corner` (x, y: -1, 1) is set for `to top left`
    /// and friends, whose angle depends on the box.
    Linear { angle_deg: f32, corner: Option<(f32, f32)> },
    Radial { circle: bool, size: RadialSize, pos: (Len, Len) },
    Conic { from_deg: f32, pos: (Len, Len) },
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum RadialSize {
    ClosestSide,
    ClosestCorner,
    FarthestSide,
    FarthestCorner,
    Explicit(Len, Len),
}

/// The box a background layer is positioned in or clipped to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BgBox {
    Border,
    Padding,
    Content,
    /// `background-clip: text`.
    Text,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BoxShadow {
    pub color: Color,
    pub x: f32,
    pub y: f32,
    pub blur: f32,
    pub spread: f32,
    pub inset: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub enum ClipPath {
    /// The old `clip: rect()`: distances of the edges (top, right, bottom,
    /// left) from the box's top left corner; None: its own edge.
    Rect([Option<Len>; 4]),
    /// Insets (top, right, bottom, left) and corner radii.
    Inset([Len; 4], [Len; 4]),
    /// Radii (None: closest-side) and centre.
    Circle(Option<Len>, (Len, Len)),
    Ellipse(Option<(Len, Len)>, (Len, Len)),
    Polygon(Vec<(Len, Len)>),
    /// SVG path data in px from the box's top left corner.
    Path(String),
}

#[derive(Debug, Clone, PartialEq)]
pub enum Filter {
    Blur(f32),
    DropShadow(Color, f32, f32, f32),
    /// A colour matrix: 3 rows of (r, g, b, offset).
    Matrix([f32; 12]),
    Opacity(f32),
    /// `hue-rotate()` in degrees (kept as such so that it can turn).
    Hue(f32),
}

/// The colour matrix of `hue-rotate(deg)`.
pub fn hue_matrix(deg: f32) -> [f32; 12] {
    let (s, c) = deg.to_radians().sin_cos();
    [
        0.213 + c * 0.787 - s * 0.213, 0.715 - c * 0.715 - s * 0.715, 0.072 - c * 0.072 + s * 0.928, 0.0,
        0.213 - c * 0.213 + s * 0.143, 0.715 + c * 0.285 + s * 0.140, 0.072 - c * 0.072 - s * 0.283, 0.0,
        0.213 - c * 0.213 - s * 0.787, 0.715 - c * 0.715 + s * 0.715, 0.072 + c * 0.928 + s * 0.072, 0.0,
    ]
}

/// One function of `transform`, angles in degrees.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum TransformFn {
    Translate(Len, Len),
    Rotate(f32),
    /// Turned about an axis in the plane: seen edge-on.
    RotateX(f32),
    RotateY(f32),
    Scale(f32, f32),
    Skew(f32, f32),
    Matrix([f32; 6]),
}

/// A transform as translation * rotation * skew * scale.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TransformParts {
    pub translate: (Len, Len),
    pub moved: bool,
    pub rotate: f32,
    pub scale: (f32, f32),
    pub skew: (f32, f32),
}

impl TransformFn {
    /// The function of the same kind that does nothing.
    pub fn identity(self) -> TransformFn {
        match self {
            TransformFn::Translate(..) => TransformFn::Translate(Len::ZERO, Len::ZERO),
            TransformFn::Rotate(_) => TransformFn::Rotate(0.0),
            TransformFn::RotateX(_) => TransformFn::RotateX(0.0),
            TransformFn::RotateY(_) => TransformFn::RotateY(0.0),
            TransformFn::Scale(..) => TransformFn::Scale(1.0, 1.0),
            TransformFn::Skew(..) => TransformFn::Skew(0.0, 0.0),
            TransformFn::Matrix(_) => TransformFn::Matrix([1.0, 0.0, 0.0, 1.0, 0.0, 0.0]),
        }
    }

    /// The product of `fns`, left to right.
    pub fn parts(fns: &[TransformFn]) -> TransformParts {
        let mut m = [1.0f32, 0.0, 0.0, 1.0]; // a b c d
        let (mut tx, mut ty) = (Len::ZERO, Len::ZERO);
        let mut moved = false;
        let (mut rot, mut scale, mut skew) = (0.0f32, (1.0f32, 1.0f32), (0.0f32, 0.0f32));
        let mut general = false;
        for f in fns {
            let mut by = (Len::ZERO, Len::ZERO);
            let mut n = [1.0f32, 0.0, 0.0, 1.0];
            match *f {
                TransformFn::Translate(x, y) => by = (x, y),
                TransformFn::Rotate(a) => {
                    rot += a;
                    let (sn, cs) = a.to_radians().sin_cos();
                    n = [cs, sn, -sn, cs];
                }
                TransformFn::RotateX(a) => n[3] = a.to_radians().cos(),
                TransformFn::RotateY(a) => n[0] = a.to_radians().cos(),
                TransformFn::Scale(x, y) => n = [x, 0.0, 0.0, y],
                TransformFn::Skew(x, y) => {
                    n = [1.0, y.to_radians().tan(), x.to_radians().tan(), 1.0];
                    general |= x != 0.0 || y != 0.0;
                }
                TransformFn::Matrix(p) => {
                    n = [p[0], p[1], p[2], p[3]];
                    by = (Len::px(p[4]), Len::px(p[5]));
                    general = true;
                }
            }
            if by != (Len::ZERO, Len::ZERO) {
                // Percentages keep their own axis (exact unless a
                // rotated box is not square).
                let add = |t: Len, k0: f32, k1: f32| Len { px: t.px + k0 * by.0.px + k1 * by.1.px, pct: t.pct + k0 * by.0.pct + k1 * by.1.pct };
                tx = add(tx, m[0], m[2]);
                ty = add(ty, m[1], m[3]);
                moved = true;
            }
            if !matches!(f, TransformFn::Rotate(_)) {
                if (n[0] - n[3]).abs() > 1e-6 && m[1].abs().max(m[2].abs()) > 1e-6 {
                    general = true;
                }
                scale = (scale.0 * n[0], scale.1 * n[3]);
            } else if (scale.0 - scale.1).abs() > 1e-6 && n[1].abs() > 1e-6 {
                // Rotated inside an uneven scale: a skew.
                general = true;
            }
            m = [m[0] * n[0] + m[2] * n[1], m[1] * n[0] + m[3] * n[1], m[0] * n[2] + m[2] * n[3], m[1] * n[2] + m[3] * n[3]];
        }
        if general {
            // M = R(rot) * skewX * scale.
            let sx = (m[0] * m[0] + m[1] * m[1]).sqrt();
            let det = m[0] * m[3] - m[1] * m[2];
            rot = if sx > 1e-6 { m[1].atan2(m[0]).to_degrees() } else { 0.0 };
            let sy = if sx > 1e-6 { det / sx } else { 0.0 };
            let sh = if sy.abs() > 1e-6 { (m[0] * m[2] + m[1] * m[3]) / sx / sy } else { 0.0 };
            scale = (sx, sy);
            skew = (sh.atan().to_degrees(), 0.0);
        }
        TransformParts { translate: (tx, ty), moved, rotate: rot, scale, skew }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BackgroundRepeat {
    Repeat,
    RepeatX,
    RepeatY,
    NoRepeat,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum BackgroundSize {
    Auto,
    Cover,
    Contain,
    Explicit(Option<Len>, Option<Len>),
}

#[derive(Debug, Clone, PartialEq)]
pub enum ContentItem {
    Text(String),
    Url(String),
    OpenQuote,
    CloseQuote,
    Attr(String),
    Counter,
}

pub type CustomProps = Arc<HashMap<String, Vec<Cv>>>;

#[derive(Debug, Clone, PartialEq)]
pub struct ComputedStyle {
    pub display: Display,
    pub position: Position,
    pub float: Float,
    pub clear: bool,
    pub inset: [Option<Len>; 4], // top right bottom left
    pub z_index: Option<i32>,
    pub box_sizing_border: bool,
    pub width: Option<Len>,
    pub height: Option<Len>,
    pub min_width: Len,
    /// `min-width: auto` (the initial value): flex items then get a
    /// content-based minimum; an explicit `min-width: 0` does not.
    pub min_width_auto: bool,
    pub min_height: Len,
    pub max_width: Option<Len>,
    pub max_height: Option<Len>,
    pub aspect_ratio: Option<f32>,
    pub margin: [Option<Len>; 4],
    pub padding: [Len; 4],
    pub border_width: [f32; 4],
    pub border_style: [BorderStyle; 4],
    pub border_color: [Option<Color>; 4],
    pub border_radius: [Len; 4], // tl tr br bl
    /// Vertical radii (percentages of the height).
    pub border_radius_y: [Len; 4],
    pub color: Color,
    pub background_color: Color,
    /// Background layers, top-most first. The repeat/size/position lists
    /// cycle over the layers (CSS Backgrounds 3).
    pub background_image: Vec<BackgroundImage>,
    pub background_repeat: Vec<BackgroundRepeat>,
    pub background_size: Vec<BackgroundSize>,
    pub background_position: Vec<(Len, Len)>,
    pub background_clip: Vec<BgBox>,
    pub background_origin: Vec<BgBox>,
    pub opacity: f32,
    /// SVG painting properties set by CSS here or on an ancestor, for
    /// drawing `<svg>`; `true`: set on this very element.
    pub svg_props: Arc<Vec<(&'static str, String, bool)>>,
    /// Whether `svg_props` has any of this element's own.
    pub svg_own: bool,
    pub visibility_hidden: bool,
    /// `pointer-events: none`: the box is not a target for the mouse.
    pub pointer_events_none: bool,
    /// `resize: none` (hides a textarea's resize grip).
    pub resize_none: bool,
    /// text-align: -webkit-center / -moz-center (also centres child blocks).
    pub center_blocks: bool,
    /// Combined overflow of both axes: Scroll if either scrolls, else
    /// Hidden if either clips (from overflow_x/overflow_y).
    pub overflow: Overflow,
    pub overflow_x: Overflow,
    pub overflow_y: Overflow,
    pub font_family: Arc<Vec<String>>,
    pub font_size: f32,
    pub font_weight: u16,
    pub font_italic: bool,
    /// `font-variation-settings` ([`crate::font::intern_variations`]).
    pub font_variations: u16,
    /// `font-feature-settings`, interned the same way.
    pub font_features: u16,
    /// `font-optical-sizing: auto`.
    pub optical_sizing: bool,
    /// `text-wrap: balance`.
    pub text_balance: bool,
    pub line_height: LineHeight,
    pub text_align: TextAlign,
    /// `direction: rtl` (inherited).
    pub rtl: bool,
    pub text_indent: Len,
    pub text_decoration: TextDecoration,
    pub text_decoration_color: Option<Color>,
    pub text_transform: TextTransform,
    pub letter_spacing: f32,
    pub word_spacing: f32,
    pub white_space: WhiteSpace,
    /// `word-break: break-all`: a line may break between any two characters.
    pub break_all: bool,
    /// `overflow-wrap: anywhere | break-word` (and `word-break: break-word`):
    /// a word too long for its line may be broken.
    pub wrap_anywhere: bool,
    pub vertical_align: VerticalAlign,
    pub list_style: ListStyle,
    pub list_style_inside: bool,
    pub list_style_image: Option<String>,
    pub flex_direction: FlexDirection,
    pub flex_wrap: bool,
    pub justify_content: Align,
    pub align_items: Align,
    pub align_self: Align,
    pub align_content: Align,
    pub flex_grow: f32,
    pub flex_shrink: f32,
    pub flex_basis: Option<Len>,
    pub order: i32,
    pub row_gap: Len,
    pub column_gap: Len,
    pub border_spacing: f32,
    pub border_collapse: bool,
    /// `table-layout: fixed`.
    pub table_fixed: bool,
    pub content: Option<Vec<ContentItem>>,
    pub cursor_pointer: bool,
    pub custom: CustomProps,
    pub text_overflow_ellipsis: bool,
    /// `display: -webkit-box` (or its inline form), `-webkit-box-orient:
    /// vertical` and `-webkit-line-clamp` (0: none): together they show
    /// the first lines of a text only.
    pub webkit_box: bool,
    /// Out of flow, and a block by itself: without insets it starts on a
    /// line of its own.
    pub static_block: bool,
    pub box_vertical: bool,
    pub line_clamp: u32,
    pub object_fit_cover: bool,
    pub object_fit_contain: bool,
    pub object_position: (Len, Len),
    /// `outline`: width, style (`auto` paints as solid), colour (None =
    /// currentColor) and offset.
    pub outline_width: f32,
    pub outline_style: BorderStyle,
    pub outline_auto: bool,
    pub outline_color: Option<Color>,
    pub outline_offset: f32,
    /// `appearance: none` (also the -webkit-/-moz- forms): form controls
    /// drop their native look (select arrow, check marks).
    pub appearance_none: bool,
    /// `user-select: none` (inherited here, as its `auto` resolves so).
    pub user_select_none: bool,
    /// `accent-color` (None: auto, the UA's blue; Some(None): currentColor).
    pub accent_color: Option<Option<Color>>,
    /// The translation part of `transform` / `translate` (x, y); percentages
    /// refer to the box's own border box. Other transform functions are
    /// not applied.
    pub translate: Option<(Len, Len)>,
    /// Rotation from `transform` (rotate(), matrix()) in degrees, clockwise.
    pub transform_rotate: f32,
    /// The `rotate` property, in degrees.
    pub rotate_prop: f32,
    /// `transform` scale factors (x, y).
    pub transform_scale: (f32, f32),
    /// The `scale` property (x, y).
    pub scale_prop: (f32, f32),
    /// `transform-origin` (x, y) against the border box.
    pub transform_origin: (Len, Len),
    /// Top-most first.
    pub box_shadow: Vec<BoxShadow>,
    /// (colour, x, y, blur), top-most first; inherited.
    /// `-webkit-text-fill-color` (None: the text colour); inherited.
    pub text_fill: Option<Color>,
    pub text_shadow: Option<Arc<Vec<(Color, f32, f32, f32)>>>,
    /// `isolation: isolate` and other reasons for a stacking context.
    pub isolate: bool,
    /// Inline-size containment (`contain`, `container-type`): the contents
    /// do not count for the intrinsic width.
    pub contain_inline: bool,
    pub clip_path: Option<Arc<ClipPath>>,
    /// `clip` (only for absolutely positioned boxes; see `clip_shape`).
    pub clip_rect: Option<Arc<ClipPath>>,
    pub filter: Option<Arc<Vec<Filter>>>,
    /// skewX / skewY of `transform`, in degrees.
    pub transform_skew: (f32, f32),
    /// Translation from `transform` and from the `translate` property;
    /// combined into `translate`.
    pub transform_translate: Option<(Len, Len)>,
    pub translate_prop: Option<(Len, Len)>,
    /// Grid container template (None: all initial values).
    pub grid: Option<Arc<crate::grid::GridTemplate>>,
    /// Grid item placement (None: auto everywhere).
    pub grid_place: Option<Arc<crate::grid::GridPlace>>,
    /// justify-items / justify-self (Auto = normal).
    pub justify_items: Align,
    pub justify_self: Align,
    /// justify-content is `normal` or `stretch` (grid stretches auto tracks).
    pub justify_content_normal: bool,
    /// width/height is fit-content (or min-/max-content): positioned boxes
    /// shrink to fit instead of stretching between their insets.
    pub width_fit: bool,
    /// Which content keyword `width` was: 1 fit-content, 2 max-content, 3 min-content.
    pub width_kw: u8,
    pub height_fit: bool,
    /// `mask-image` is set; we cannot apply masks, so the box's own
    /// background (typically an icon colour) is not painted.
    pub masked: bool,
    /// The first `mask-image` layer when it is an image: painted as the
    /// background colour shaped by the image's alpha (the icon idiom).
    pub mask_image: Option<String>,
    /// A linear-gradient first mask layer (fade-outs).
    pub mask_gradient: Option<BackgroundImage>,
    pub mask_size: BackgroundSize,
    pub mask_position: (Len, Len),
    pub mask_repeat: BackgroundRepeat,
    /// Two mask layers that differ only in their box, combined with
    /// `exclude`: only the padding ring stays (gradient borders).
    pub mask_ring: bool,
    pub mask_clip: Vec<BgBox>,
    pub mask_exclude: bool,
    /// The functions of `transform`, from which its parts above come.
    pub transform_fns: Option<Arc<Vec<TransformFn>>>,
    /// `animation-*` and `transition-*` (None: all initial).
    pub anim: Option<Arc<crate::anim::AnimProps>>,
}

impl Default for ComputedStyle {
    fn default() -> Self {
        ComputedStyle {
            display: Display::Inline,
            position: Position::Static,
            float: Float::None,
            clear: false,
            inset: [None; 4],
            z_index: None,
            box_sizing_border: false,
            width: None,
            height: None,
            min_width: Len::ZERO,
            min_width_auto: true,
            min_height: Len::ZERO,
            max_width: None,
            max_height: None,
            aspect_ratio: None,
            margin: [Some(Len::ZERO); 4],
            padding: [Len::ZERO; 4],
            border_width: [0.0; 4],
            border_style: [BorderStyle::None; 4],
            border_color: [None; 4],
            border_radius: [Len::ZERO; 4],
            border_radius_y: [Len::ZERO; 4],
            color: Color::BLACK,
            background_color: Color::TRANSPARENT,
            background_image: Vec::new(),
            background_repeat: vec![BackgroundRepeat::Repeat],
            background_size: vec![BackgroundSize::Auto],
            background_position: vec![(Len::ZERO, Len::ZERO)],
            background_clip: vec![BgBox::Border],
            background_origin: vec![BgBox::Padding],
            opacity: 1.0,
            visibility_hidden: false,
            pointer_events_none: false,
            resize_none: false,
            center_blocks: false,
            overflow: Overflow::Visible,
            overflow_x: Overflow::Visible,
            overflow_y: Overflow::Visible,
            font_family: Arc::new(vec!["serif".into()]),
            font_size: 16.0,
            font_weight: 400,
            font_italic: false,
            font_variations: 0,
            font_features: 0,
            optical_sizing: true,
            text_balance: false,
            line_height: LineHeight::Normal,
            text_align: TextAlign::Start,
            rtl: false,
            text_indent: Len::ZERO,
            text_decoration: TextDecoration::default(),
            text_decoration_color: None,
            text_transform: TextTransform::None,
            letter_spacing: 0.0,
            word_spacing: 0.0,
            white_space: WhiteSpace::Normal,
            break_all: false,
            wrap_anywhere: false,
            vertical_align: VerticalAlign::Baseline,
            list_style: ListStyle::Disc,
            list_style_inside: false,
            list_style_image: None,
            flex_direction: FlexDirection::Row,
            flex_wrap: false,
            justify_content: Align::Start,
            align_items: Align::Stretch,
            align_self: Align::Auto,
            align_content: Align::Stretch,
            flex_grow: 0.0,
            flex_shrink: 1.0,
            flex_basis: None,
            order: 0,
            row_gap: Len::ZERO,
            column_gap: Len::ZERO,
            border_spacing: 0.0,
            border_collapse: false,
            table_fixed: false,
            content: None,
            cursor_pointer: false,
            custom: Arc::new(HashMap::new()),
            text_overflow_ellipsis: false,
            webkit_box: false,
            static_block: false,
            box_vertical: false,
            line_clamp: 0,
            object_fit_cover: false,
            object_fit_contain: false,
            object_position: (Len { px: 0.0, pct: 50.0 }, Len { px: 0.0, pct: 50.0 }),
            outline_width: 3.0,
            outline_style: BorderStyle::None,
            outline_auto: false,
            outline_color: None,
            outline_offset: 0.0,
            appearance_none: false,
            user_select_none: false,
            accent_color: None,
            transform_rotate: 0.0,
            rotate_prop: 0.0,
            transform_scale: (1.0, 1.0),
            scale_prop: (1.0, 1.0),
            transform_origin: (Len { px: 0.0, pct: 50.0 }, Len { px: 0.0, pct: 50.0 }),
            translate: None,
            box_shadow: Vec::new(),
            text_shadow: None,
            text_fill: None,
            isolate: false,
            svg_props: Arc::new(Vec::new()),
            svg_own: false,
            contain_inline: false,
            clip_path: None,
            clip_rect: None,
            filter: None,
            transform_skew: (0.0, 0.0),
            transform_translate: None,
            translate_prop: None,
            grid: None,
            grid_place: None,
            justify_items: Align::Auto,
            justify_self: Align::Auto,
            justify_content_normal: true,
            width_fit: false,
            width_kw: 0,
            height_fit: false,
            masked: false,
            mask_image: None,
            mask_gradient: None,
            mask_size: BackgroundSize::Auto,
            mask_position: (Len::ZERO, Len::ZERO),
            mask_repeat: BackgroundRepeat::Repeat,
            mask_ring: false,
            mask_clip: vec![BgBox::Border],
            mask_exclude: false,
            transform_fns: None,
            anim: None,
        }
    }
}

/// One resolved background layer.
pub struct BgLayer<'a> {
    pub image: &'a BackgroundImage,
    pub repeat: BackgroundRepeat,
    pub size: BackgroundSize,
    pub position: (Len, Len),
    pub clip: BgBox,
    pub origin: BgBox,
}

impl ComputedStyle {
    /// The computed value of a custom property (`--name`), as
    /// getComputedStyle reports it: its tokens with var() substituted and
    /// surrounding whitespace trimmed. None when it is not set.
    pub fn custom_value(&self, name: &str) -> Option<String> {
        let raw = self.custom.get(name)?;
        let v = substitute_vars(raw, &self.custom, 0)?;
        let text: String = v.iter().map(|c| c.to_string()).collect();
        Some(text.trim().to_string())
    }
    pub fn has_background_image(&self) -> bool {
        self.background_image.iter().any(|b| *b != BackgroundImage::None)
    }

    /// Background layers from bottom-most to top-most (painting order).
    pub fn background_layers(&self) -> impl Iterator<Item = BgLayer<'_>> + '_ {
        let n = self.background_image.len();
        (0..n).rev().filter_map(move |i| {
            let image = &self.background_image[i];
            if *image == BackgroundImage::None {
                return None;
            }
            let pick = |len: usize| i % len.max(1);
            Some(BgLayer {
                image,
                repeat: self.background_repeat.get(pick(self.background_repeat.len())).copied().unwrap_or(BackgroundRepeat::Repeat),
                size: self.background_size.get(pick(self.background_size.len())).copied().unwrap_or(BackgroundSize::Auto),
                position: self.background_position.get(pick(self.background_position.len())).copied().unwrap_or((Len::ZERO, Len::ZERO)),
                clip: self.background_clip.get(pick(self.background_clip.len())).copied().unwrap_or(BgBox::Border),
                origin: self.background_origin.get(pick(self.background_origin.len())).copied().unwrap_or(BgBox::Padding),
            })
        })
    }

    /// A fresh style inheriting the inherited properties of `parent`.
    pub fn inherit_from(parent: &ComputedStyle) -> ComputedStyle {
        ComputedStyle {
            color: parent.color,
            font_family: parent.font_family.clone(),
            font_size: parent.font_size,
            font_weight: parent.font_weight,
            font_italic: parent.font_italic,
            font_variations: parent.font_variations,
            font_features: parent.font_features,
            optical_sizing: parent.optical_sizing,
            text_balance: parent.text_balance,
            line_height: parent.line_height,
            text_align: parent.text_align,
            svg_props: parent.svg_props.clone(),
            center_blocks: parent.center_blocks,
            rtl: parent.rtl,
            text_indent: parent.text_indent,
            text_transform: parent.text_transform,
            letter_spacing: parent.letter_spacing,
            word_spacing: parent.word_spacing,
            white_space: parent.white_space,
            break_all: parent.break_all,
            wrap_anywhere: parent.wrap_anywhere,
            list_style: parent.list_style,
            list_style_inside: parent.list_style_inside,
            list_style_image: parent.list_style_image.clone(),
            visibility_hidden: parent.visibility_hidden,
            pointer_events_none: parent.pointer_events_none,
            border_spacing: parent.border_spacing,
            border_collapse: parent.border_collapse,
            cursor_pointer: parent.cursor_pointer,
            user_select_none: parent.user_select_none,
            accent_color: parent.accent_color,
            custom: parent.custom.clone(),
            text_shadow: parent.text_shadow.clone(),
            text_fill: parent.text_fill,
            // text-decoration propagates to descendants' text.
            text_decoration: parent.text_decoration,
            text_decoration_color: parent.text_decoration_color,
            ..ComputedStyle::default()
        }
    }

    pub fn line_height_px(&self, normal: f32) -> f32 {
        match self.line_height {
            LineHeight::Normal => normal,
            LineHeight::Number(n) => n * self.font_size,
            LineHeight::Px(p) => p,
        }
    }

    /// Set `transform` to the product of `fns`.
    pub fn set_transform(&mut self, fns: Vec<TransformFn>) {
        let p = TransformFn::parts(&fns);
        self.transform_rotate = p.rotate;
        self.transform_scale = p.scale;
        self.transform_skew = p.skew;
        // Even a transform that does nothing makes a stacking context.
        self.transform_translate = (p.moved || !fns.is_empty()).then_some(p.translate);
        self.transform_fns = (!fns.is_empty()).then(|| Arc::new(fns));
    }

    /// Combine the individual transform properties, which apply outside
    /// `transform`, with it into `translate`.
    /// Only the first `line_clamp` lines of this box are shown.
    pub fn clamps_lines(&self) -> bool {
        self.line_clamp > 0 && self.webkit_box && self.box_vertical
    }

    pub fn finish_transform(&mut self) {
        self.translate = match (self.translate_prop, self.transform_translate) {
            (None, None) => None,
            (Some(a), None) => Some(a),
            (a, Some((x, y))) => {
                let (sn, cs) = self.rotate_prop.to_radians().sin_cos();
                let mix = |k0: f32, k1: f32, o: Len| Len { px: o.px + k0 * x.px + k1 * y.px, pct: o.pct + k0 * x.pct + k1 * y.pct };
                let o = a.unwrap_or((Len::ZERO, Len::ZERO));
                Some((mix(cs * self.scale_prop.0, -sn * self.scale_prop.1, o.0), mix(sn * self.scale_prop.0, cs * self.scale_prop.1, o.1)))
            }
        };
    }

    /// Take over from `src` everything that only matters when painting: a
    /// style that differs in nothing else needs no new layout.
    pub fn copy_paint(&mut self, src: &ComputedStyle) {
        macro_rules! take {
            ($($f:ident),* $(,)?) => { $(if self.$f != src.$f { self.$f = src.$f.clone(); })* };
        }
        take!(
            opacity, translate, transform_rotate, rotate_prop, transform_scale, scale_prop, transform_origin, transform_skew, transform_translate, translate_prop, transform_fns,
            filter, clip_path, clip_rect, box_shadow, z_index, isolate, border_color, border_radius, border_radius_y, outline_width, outline_style, outline_auto, outline_color, outline_offset,
            background_color, background_image, background_repeat, background_size, background_position, background_clip, background_origin,
            masked, mask_image, mask_gradient, mask_size, mask_position, mask_repeat, mask_ring, mask_clip, mask_exclude, object_position,
            color, text_shadow, text_fill, text_decoration, text_decoration_color, visibility_hidden, pointer_events_none, cursor_pointer, user_select_none, accent_color,
            anim, custom,
        );
    }

    /// Like [`ComputedStyle::copy_paint`] for the inherited properties, but
    /// only where `self` still has the value of `old`: brings a style made
    /// from an ancestor's (an anonymous box's, a marker's) up to date.
    pub fn follow_paint(&mut self, old: &ComputedStyle, new: &ComputedStyle) {
        macro_rules! follow {
            ($($f:ident),* $(,)?) => { $(if self.$f == old.$f && old.$f != new.$f { self.$f = new.$f.clone(); })* };
        }
        follow!(color, text_shadow, text_fill, text_decoration, text_decoration_color, visibility_hidden, pointer_events_none, cursor_pointer, user_select_none, accent_color);
    }

    pub fn is_positioned(&self) -> bool {
        self.position != Position::Static
    }

    pub fn is_out_of_flow(&self) -> bool {
        matches!(self.position, Position::Absolute | Position::Fixed)
    }

    pub fn border_px(&self, side: usize) -> f32 {
        match self.border_style[side] {
            BorderStyle::None | BorderStyle::Hidden => 0.0,
            _ => self.border_width[side],
        }
    }

    pub fn bold(&self) -> bool {
        self.font_weight >= 600
    }
}

// ---------------------------------------------------------------------------
// Rule index and matching
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Origin {
    UserAgent = 0,
    Author = 1,
}

struct IndexedRule {
    selector: Selector,
    /// Index into `Cascade::decl_blocks`.
    block: usize,
    origin: Origin,
    /// Place of its cascade layer; rules in no layer have `NO_LAYER`.
    layer: u32,
    order: u32,
}

const NO_LAYER: u32 = u32::MAX;

/// A sheet of the cascade. `prefix` is the layer it was imported into.
pub struct SheetUse<'a> {
    pub origin: Origin,
    pub sheet: &'a Stylesheet,
    pub prefix: String,
    /// Only to declare its first layers (what follows are its imports).
    pub names_only: bool,
}

/// The order of all layers: by first appearance, those inside a layer
/// before the layer's own rules.
fn layer_order(sheets: &[SheetUse]) -> Vec<Vec<u32>> {
    let mut seen: HashMap<String, (u32, u32)> = HashMap::new(); // name -> (place among siblings, children)
    let mut top = 0;
    let mut paths: Vec<Vec<Vec<u32>>> = Vec::new();
    for (si, s) in sheets.iter().enumerate() {
        let n = if s.names_only { s.sheet.first_layers } else { s.sheet.layers.len() };
        let mut mine = Vec::new();
        for name in s.sheet.layers.iter().take(n).map(String::as_str).chain([""]) {
            let mut path = Vec::new();
            let mut full = String::new();
            let own = name.split('.').map(|p| if p.starts_with('#') { format!("{p}@{si}") } else { p.to_owned() });
            for seg in s.prefix.split('.').map(str::to_owned).chain(own).filter(|p| !p.is_empty()) {
                let parent = full.clone();
                full = format!("{full}.{seg}");
                let place = match seen.get(&full) {
                    Some(p) => p.0,
                    None => {
                        let count = if parent.is_empty() { &mut top } else { &mut seen.get_mut(&parent).unwrap().1 };
                        *count += 1;
                        let p = *count;
                        seen.insert(full.clone(), (p, 0));
                        p
                    }
                };
                path.push(place);
            }
            path.push(NO_LAYER);
            mine.push(path);
        }
        paths.push(mine);
    }
    let mut all: Vec<Vec<u32>> = paths.iter().flatten().cloned().collect();
    all.sort();
    all.dedup();
    // The last entry of each list is for rules in no layer of the sheet.
    let rank = |p: &Vec<u32>| if p.len() == 1 { NO_LAYER } else { all.binary_search(p).unwrap() as u32 };
    paths.iter().map(|m| m.iter().map(rank).collect()).collect()
}

pub struct Cascade {
    rules: Vec<IndexedRule>,
    decl_blocks: Vec<Arc<Vec<Declaration>>>,
    by_id: HashMap<String, Vec<usize>>,
    by_class: HashMap<String, Vec<usize>>,
    by_tag: HashMap<String, Vec<usize>>,
    pub(crate) universal: Vec<usize>,
    pub has_hover_rules: bool,
    pub has_selection_rules: bool,
    /// Some selector uses `:has()`: a change can restyle ancestors.
    pub has_has_rules: bool,
    /// Some selector depends on siblings (`+`, `~`, `:nth-child`, `:empty`…),
    /// so a change can restyle elements next to it.
    pub has_sibling_rules: bool,
    /// Registered custom properties (`@property`).
    properties: Vec<css::PropertyRule>,
    keyframes: HashMap<String, crate::anim::Keyframes>,
    /// An author rule says `inherit` for a property that normally does not
    /// (a parent's change then matters to children in any case).
    has_inherit: bool,
}

/// Dynamic element state used for :hover and friends.
#[derive(Debug, Default, Clone)]
pub struct ElementState {
    pub hover: Vec<NodeId>,
    pub focus: Option<NodeId>,
    /// The focus is shown (:focus-visible): not after a mouse press on a
    /// button or link.
    pub focus_visible: bool,
    pub active: Option<NodeId>,
    pub fullscreen: Option<NodeId>,
    /// Open popovers and modal dialogs (top layer), oldest first.
    pub popover_open: Vec<NodeId>,
    pub modal: Vec<NodeId>,
    /// The text field being edited: (field, anchor, focus) in chars.
    pub edit: Option<(NodeId, usize, usize)>,
}

impl Cascade {
    pub fn new(sheets: &[(Origin, &Stylesheet)], env: &MediaEnv) -> Cascade {
        let uses: Vec<SheetUse> = sheets.iter().map(|(o, s)| SheetUse { origin: *o, sheet: s, prefix: String::new(), names_only: false }).collect();
        Cascade::from_uses(&uses, env)
    }

    pub fn from_uses(sheets: &[SheetUse], env: &MediaEnv) -> Cascade {
        let layers = layer_order(sheets);
        let mut c = Cascade {
            rules: Vec::new(),
            decl_blocks: Vec::new(),
            by_id: HashMap::new(),
            by_class: HashMap::new(),
            by_tag: HashMap::new(),
            universal: Vec::new(),
            has_hover_rules: false,
            has_selection_rules: false,
            has_has_rules: false,
            has_sibling_rules: false,
            properties: Vec::new(),
            keyframes: HashMap::new(),
            has_inherit: false,
        };
        let mut order = 0u32;
        for (use_, layers) in sheets.iter().zip(&layers) {
            if use_.names_only {
                continue;
            }
            for p in &use_.sheet.properties {
                // The last rule for a name counts.
                c.properties.retain(|q| q.name != p.name);
                c.properties.push(p.clone());
            }
            for k in use_.sheet.keyframes.iter().filter(|k| k.media.iter().all(|m| m.matches(env))) {
                c.keyframes.insert(k.name.clone(), k.frames.clone());
            }
            for rule in &use_.sheet.rules {
                if !rule.media.iter().all(|m| m.matches(env)) {
                    continue;
                }
                c.has_inherit |= rule.declarations.iter().any(|d| !is_inherited(&d.name) && d.value.iter().any(|v| v.ident().is_some_and(|i| i.eq_ignore_ascii_case("inherit"))));
                let layer = rule.layer.map_or(*layers.last().unwrap(), |l| layers[l as usize]);
                let block = c.decl_blocks.len();
                c.decl_blocks.push(Arc::new(rule.declarations.clone()));
                for sel in &rule.selectors {
                    if sel.pseudo_element == Some(PseudoElement::Unsupported) {
                        continue;
                    }
                    if sel.pseudo_element == Some(PseudoElement::Selection) {
                        c.has_selection_rules = true;
                    }
                    if sel.compounds.iter().any(|cp| cp.pseudos.iter().any(|p| matches!(p, PseudoClass::Hover))) {
                        c.has_hover_rules = true;
                    }
                    if sel.source.contains(":has(") {
                        c.has_has_rules = true;
                    }
                    if !c.has_sibling_rules {
                        let src = &sel.source;
                        c.has_sibling_rules = src.contains('+')
                            || src.contains('~')
                            || src.contains("-child")
                            || src.contains("-of-type")
                            || src.contains(":empty");
                    }
                    let idx = c.rules.len();
                    let rm = sel.rightmost();
                    if let Some(id) = &rm.id {
                        c.by_id.entry(id.clone()).or_default().push(idx);
                    } else if let Some(cl) = rm.classes.first() {
                        c.by_class.entry(cl.clone()).or_default().push(idx);
                    } else if let Some(t) = &rm.tag {
                        c.by_tag.entry(t.clone()).or_default().push(idx);
                    } else {
                        c.universal.push(idx);
                    }
                    c.rules.push(IndexedRule { selector: sel.clone(), block, origin: use_.origin, layer, order });
                    order += 1;
                }
            }
        }
        c
    }

    fn candidates(&self, el: &ElementData, out: &mut Vec<usize>) {
        out.clear();
        if let Some(id) = &el.id {
            if let Some(v) = self.by_id.get(id) {
                out.extend_from_slice(v);
            }
        }
        for cl in &el.classes {
            if let Some(v) = self.by_class.get(cl) {
                out.extend_from_slice(v);
            }
        }
        if let Some(v) = self.by_tag.get(&el.name) {
            out.extend_from_slice(v);
        }
        out.extend_from_slice(&self.universal);
        out.sort_unstable();
        out.dedup();
    }
}

struct Matcher<'a> {
    doc: &'a Document,
    state: &'a ElementState,
    /// The shadow root whose rules are being matched (None: the
    /// document's). Ancestor walks step from its top to the host, which
    /// only `:host` compounds match.
    scope: Option<NodeId>,
}

/// A parsed selector list for scripting APIs (`querySelector`, `matches`).
pub struct SelectorQuery(Vec<crate::css::Selector>);

impl SelectorQuery {
    pub fn parse(src: &str) -> Option<SelectorQuery> {
        let cv = crate::css::parse_component_values(src);
        crate::css::parse_selector_list(&cv).map(SelectorQuery)
    }

    pub fn matches(&self, doc: &Document, state: &ElementState, el: NodeId) -> bool {
        if doc.element(el).is_none() {
            return false;
        }
        let m = Matcher { doc, state, scope: doc.containing_shadow_root(el) };
        self.0.iter().any(|s| s.pseudo_element.is_none() && s.slotted.is_none() && m.matches(s, el))
    }

    /// Matching descendants of `root` in document order (`root` excluded).
    pub fn query(&self, doc: &Document, state: &ElementState, root: NodeId, first_only: bool) -> Vec<NodeId> {
        let mut out = Vec::new();
        let mut stack: Vec<NodeId> = doc.node(root).children.iter().rev().copied().collect();
        while let Some(n) = stack.pop() {
            if self.matches(doc, state, n) {
                out.push(n);
                if first_only {
                    break;
                }
            }
            stack.extend(doc.node(n).children.iter().rev().copied());
        }
        out
    }
}

impl<'a> Matcher<'a> {
    fn matches(&self, sel: &Selector, el: NodeId) -> bool {
        self.match_from(sel, 0, el, false)
    }

    /// `sel` against the shadow host `host` from inside its shadow tree
    /// (the host is featureless there: only `:host` matches it).
    fn matches_host(&self, sel: &Selector, host: NodeId) -> bool {
        self.match_from(sel, 0, host, true)
    }

    /// The parent for combinators; `true` when it is the scope's host.
    fn parent_of(&self, el: NodeId, featureless: bool) -> Option<(NodeId, bool)> {
        if featureless {
            return None;
        }
        if let Some(p) = self.doc.parent_element(el) {
            return Some((p, false));
        }
        let root = self.scope?;
        if self.doc.node(el).parent == Some(root) {
            return self.doc.shadow_host.get(&root).map(|&h| (h, true));
        }
        None
    }

    fn match_from(&self, sel: &Selector, k: usize, el: NodeId, featureless: bool) -> bool {
        let ok = if featureless { self.host_compound(&sel.compounds[k], el) } else { self.compound(&sel.compounds[k], el) };
        if !ok {
            return false;
        }
        if k + 1 == sel.compounds.len() {
            return true;
        }
        match sel.combinators[k] {
            Combinator::Child => match self.parent_of(el, featureless) {
                Some((p, f)) => self.match_from(sel, k + 1, p, f),
                None => false,
            },
            Combinator::Descendant => {
                let mut cur = self.parent_of(el, featureless);
                while let Some((p, f)) = cur {
                    if self.match_from(sel, k + 1, p, f) {
                        return true;
                    }
                    cur = self.parent_of(p, f);
                }
                false
            }
            _ if featureless => false,
            Combinator::NextSibling => match self.doc.prev_element_siblings(el).next() {
                Some(s) => self.match_from(sel, k + 1, s, false),
                None => false,
            },
            Combinator::SubsequentSibling => {
                self.doc.prev_element_siblings(el).any(|s| self.match_from(sel, k + 1, s, false))
            }
        }
    }

    /// A compound against a featureless host: `:host`, `:host(...)` and
    /// `:host-context(...)` only.
    fn host_compound(&self, c: &Compound, host: NodeId) -> bool {
        if c.tag.is_some() || c.id.is_some() || !c.classes.is_empty() || !c.attrs.is_empty() || c.pseudos.is_empty() {
            return false;
        }
        let outer = Matcher { doc: self.doc, state: self.state, scope: self.doc.containing_shadow_root(host) };
        c.pseudos.iter().all(|p| match p {
            PseudoClass::Host(None) => true,
            PseudoClass::Host(Some(l)) => l.iter().any(|s| outer.matches(s, host)),
            PseudoClass::HostContext(l) => {
                let mut cur = Some(host);
                while let Some(n) = cur {
                    if self.doc.element(n).map_or(false, |e| !e.name.starts_with('#')) && l.iter().any(|s| outer.matches(s, n)) {
                        return true;
                    }
                    cur = self.doc.composed_parent(n);
                }
                false
            }
            _ => false,
        })
    }

    fn compound(&self, c: &Compound, id: NodeId) -> bool {
        let Some(el) = self.doc.element(id) else { return false };
        if let Some(t) = &c.tag {
            if *t != el.name {
                return false;
            }
        }
        if let Some(i) = &c.id {
            if el.id.as_deref() != Some(i.as_str()) {
                return false;
            }
        }
        for cl in &c.classes {
            if !el.has_class(cl) {
                return false;
            }
        }
        for a in &c.attrs {
            if el.attr(&a.name).is_none() {
                return false;
            }
            let (v, cmp): (String, String);
            let ok = {
                let lower = |s: &str| if a.case_insensitive { s.to_ascii_lowercase() } else { s.to_owned() };
                v = lower(el.attr(&a.name).unwrap_or(""));
                match &a.op {
                    AttrOp::Exists => true,
                    AttrOp::Eq(x) => {
                        cmp = lower(x);
                        v == cmp
                    }
                    AttrOp::Includes(x) => {
                        cmp = lower(x);
                        v.split_ascii_whitespace().any(|w| w == cmp)
                    }
                    AttrOp::DashMatch(x) => {
                        cmp = lower(x);
                        v == cmp || v.starts_with(&format!("{cmp}-"))
                    }
                    AttrOp::Prefix(x) => !x.is_empty() && v.starts_with(&lower(x)),
                    AttrOp::Suffix(x) => !x.is_empty() && v.ends_with(&lower(x)),
                    AttrOp::Substring(x) => !x.is_empty() && v.contains(&lower(x)),
                }
            };
            let _ = &v;
            if !ok {
                return false;
            }
        }
        for p in &c.pseudos {
            if !self.pseudo(p, id, el) {
                return false;
            }
        }
        true
    }

    /// One `:has()` argument relative to `id`.
    fn has_match(&self, comb: Combinator, sel: &Selector, id: NodeId) -> bool {
        let deep = sel.compounds.len() > 1;
        match comb {
            Combinator::NextSibling => self.doc.next_element_siblings(id).next().map_or(false, |s| self.matches(sel, s) || (deep && self.any_descendant(s, sel))),
            Combinator::SubsequentSibling => self.doc.next_element_siblings(id).any(|s| self.matches(sel, s) || (deep && self.any_descendant(s, sel))),
            Combinator::Child if !deep => self.doc.node(id).children.iter().any(|&c| self.doc.element(c).is_some() && self.matches(sel, c)),
            _ => self.any_descendant(id, sel),
        }
    }

    fn any_descendant(&self, id: NodeId, sel: &Selector) -> bool {
        let mut stack: Vec<NodeId> = self.doc.node(id).children.clone();
        let mut budget = 20_000;
        while let Some(n) = stack.pop() {
            budget -= 1;
            if budget == 0 {
                return false;
            }
            if self.doc.element(n).is_none() {
                continue;
            }
            if self.matches(sel, n) {
                return true;
            }
            stack.extend(self.doc.node(n).children.iter().copied());
        }
        false
    }

    fn index_info(&self, id: NodeId, of_type: bool, from_end: bool) -> i32 {
        let name = self.doc.tag_name(id).unwrap_or("");
        let count = if from_end {
            self.doc.next_element_siblings(id).filter(|s| !of_type || self.doc.tag_name(*s) == Some(name)).count()
        } else {
            self.doc.prev_element_siblings(id).filter(|s| !of_type || self.doc.tag_name(*s) == Some(name)).count()
        };
        count as i32 + 1
    }

    fn nth(a: i32, b: i32, idx: i32) -> bool {
        if a == 0 {
            return idx == b;
        }
        let n = (idx - b) / a;
        n >= 0 && (idx - b) % a == 0
    }

    fn pseudo(&self, p: &PseudoClass, id: NodeId, el: &ElementData) -> bool {
        match p {
            PseudoClass::FirstChild => self.doc.prev_element_siblings(id).next().is_none(),
            PseudoClass::LastChild => self.doc.next_element_siblings(id).next().is_none(),
            PseudoClass::OnlyChild => {
                self.doc.prev_element_siblings(id).next().is_none() && self.doc.next_element_siblings(id).next().is_none()
            }
            PseudoClass::FirstOfType => self.index_info(id, true, false) == 1,
            PseudoClass::LastOfType => self.index_info(id, true, true) == 1,
            PseudoClass::OnlyOfType => self.index_info(id, true, false) == 1 && self.index_info(id, true, true) == 1,
            PseudoClass::NthChild(a, b) => Self::nth(*a, *b, self.index_info(id, false, false)),
            PseudoClass::NthLastChild(a, b) => Self::nth(*a, *b, self.index_info(id, false, true)),
            PseudoClass::NthOfType(a, b) => Self::nth(*a, *b, self.index_info(id, true, false)),
            PseudoClass::NthLastOfType(a, b) => Self::nth(*a, *b, self.index_info(id, true, true)),
            PseudoClass::Link => matches!(el.name.as_str(), "a" | "area") && el.attr("href").is_some(),
            PseudoClass::Visited => false,
            PseudoClass::Hover => self.state.hover.contains(&id),
            PseudoClass::Fullscreen => self.state.fullscreen == Some(id),
            PseudoClass::FocusWithin => {
                let mut n = self.state.focus;
                while let Some(x) = n {
                    if x == id {
                        return true;
                    }
                    n = self.doc.composed_parent(x);
                }
                false
            }
            PseudoClass::PlaceholderShown => {
                matches!(el.name.as_str(), "input" | "textarea")
                    && el.attr("placeholder").is_some()
                    && if el.name == "textarea" { self.doc.node(id).children.is_empty() } else { el.attr("value").map_or(true, str::is_empty) }
            }
            PseudoClass::ReadOnly | PseudoClass::ReadWrite => {
                let rw = match el.name.as_str() {
                    "textarea" => el.attr("readonly").is_none() && el.attr("disabled").is_none(),
                    "input" => {
                        matches!(
                            el.attr("type").unwrap_or("text").to_ascii_lowercase().as_str(),
                            "text" | "search" | "url" | "tel" | "email" | "password" | "number" | "date" | "time" | "datetime-local" | "month" | "week" | ""
                        ) && el.attr("readonly").is_none() && el.attr("disabled").is_none()
                    }
                    _ => el.attr("contenteditable").map_or(false, |v| !v.eq_ignore_ascii_case("false")),
                };
                rw == matches!(p, PseudoClass::ReadWrite)
            }
            PseudoClass::Required | PseudoClass::Optional => {
                let form = matches!(el.name.as_str(), "input" | "select" | "textarea");
                form && (el.attr("required").is_some() == matches!(p, PseudoClass::Required))
            }
            PseudoClass::Valid | PseudoClass::Invalid => {
                field_valid(self.doc, id, el).is_some_and(|ok| ok == matches!(p, PseudoClass::Valid))
            }
            PseudoClass::Active => self.state.active == Some(id),
            PseudoClass::Focus => self.state.focus == Some(id),
            PseudoClass::FocusVisible => self.state.focus == Some(id) && self.state.focus_visible,
            PseudoClass::Root => self.doc.parent_element(id).is_none(),
            PseudoClass::Empty => self.doc.node(id).children.iter().all(|c| match &self.doc.node(*c).data {
                NodeData::Comment(_) => true,
                NodeData::Text(t) => t.is_empty(),
                _ => false,
            }),
            PseudoClass::Checked => el.attr("checked").is_some() || el.attr("selected").is_some(),
            PseudoClass::Disabled => el.attr("disabled").is_some(),
            PseudoClass::Enabled => {
                matches!(el.name.as_str(), "input" | "button" | "select" | "textarea") && el.attr("disabled").is_none()
            }
            PseudoClass::Not(list) => !list.iter().any(|s| s.pseudo_element.is_none() && self.matches(s, id)),
            PseudoClass::Is(list) | PseudoClass::Where(list) => list.iter().any(|s| self.matches(s, id)),
            PseudoClass::Host(_) | PseudoClass::HostContext(_) => false,
            PseudoClass::Never => false,
            PseudoClass::State(n) => el.states.as_ref().map_or(false, |s| s.iter().any(|x| x == n)),
            PseudoClass::PopoverOpen => self.state.popover_open.contains(&id),
            PseudoClass::Modal => self.state.modal.contains(&id),
            PseudoClass::Open => matches!(el.name.as_str(), "details" | "dialog") && el.attr("open").is_some(),
            PseudoClass::Has(list) => list.iter().any(|(comb, sel)| self.has_match(*comb, sel, id)),
        }
    }
}

// ---------------------------------------------------------------------------
// Style computation
// ---------------------------------------------------------------------------

pub struct StyleContext {
    pub root_font_size: f32,
    pub viewport: (f32, f32),
}

pub struct Styles {
    /// Indexed by `NodeId`; `None` for non-elements and `display: none` subtrees.
    pub nodes: Vec<Option<Arc<ComputedStyle>>>,
    pub before: HashMap<NodeId, Arc<ComputedStyle>>,
    pub after: HashMap<NodeId, Arc<ComputedStyle>>,
    pub marker: HashMap<NodeId, Arc<ComputedStyle>>,
    /// `::placeholder` of inputs and textareas with a placeholder.
    pub placeholder: HashMap<NodeId, Arc<ComputedStyle>>,
    /// `::selection` colours (background, text) of elements a rule sets
    /// them on; descendants inherit them.
    pub selection: HashMap<NodeId, (Color, Option<Color>)>,
    /// `::backdrop` of modal dialogs and open popovers.
    pub backdrop: HashMap<NodeId, Arc<ComputedStyle>>,
    /// Elements the user does not want to see: they have a style (which is
    /// what scripts are told) but get no boxes.
    pub veiled: HashSet<NodeId>,
    /// Those of them a simple rule matches (the others are found anew after
    /// each pass).
    pub veiled_simple: HashSet<NodeId>,
}

impl Styles {
    pub fn get(&self, id: NodeId) -> Option<&Arc<ComputedStyle>> {
        self.nodes.get(id.idx()).and_then(|s| s.as_ref())
    }
}

/// Inline `style=""` declarations are parsed once per element.
fn inline_decls(doc: &Document, id: NodeId, el: &ElementData) -> Option<Vec<Declaration>> {
    if doc.own_styles.as_ref().is_some_and(|o| !o.contains(&id)) {
        return None;
    }
    el.attr("style").map(css::parse_style_attribute)
}

/// Presentational HTML attributes mapped to CSS.
fn presentational_hints(doc: &Document, id: NodeId, el: &ElementData) -> Vec<Declaration> {
    let mut out = Vec::new();
    let mut push = |name: &str, value: &str| {
        let value = css::parse_component_values(value);
        out.push(Declaration { name: name.to_owned(), value, important: false });
    };
    let dim = |v: &str| -> Option<String> {
        let v = v.trim();
        if let Some(p) = v.strip_suffix('%') {
            p.trim().parse::<f32>().ok().map(|n| format!("{n}%"))
        } else {
            let num: String = v.chars().take_while(|c| c.is_ascii_digit() || *c == '.').collect();
            num.parse::<f32>().ok().map(|n| format!("{n}px"))
        }
    };
    if let Some(d) = el.attr("dir") {
        match d.trim().to_ascii_lowercase().as_str() {
            "rtl" => push("direction", "rtl"),
            "ltr" => push("direction", "ltr"),
            _ => {}
        }
    }
    let name = el.name.as_str();
    if let Some(c) = el.attr("bgcolor").and_then(parse_legacy_color) {
        push("background-color", &format!("rgba({},{},{},{})", c.r, c.g, c.b, c.a as f32 / 255.0));
    }
    if matches!(name, "font") {
        if let Some(c) = el.attr("color").and_then(parse_legacy_color) {
            push("color", &format!("rgb({},{},{})", c.r, c.g, c.b));
        }
        if let Some(f) = el.attr("face") {
            push("font-family", f);
        }
        if let Some(s) = el.attr("size") {
            let s = s.trim();
            let n: i32 = if let Some(r) = s.strip_prefix('+') {
                3 + r.parse::<i32>().unwrap_or(0)
            } else if let Some(r) = s.strip_prefix('-') {
                3 - r.parse::<i32>().unwrap_or(0)
            } else {
                s.parse().unwrap_or(3)
            };
            let px = match n.clamp(1, 7) {
                1 => 10,
                2 => 13,
                3 => 16,
                4 => 18,
                5 => 24,
                6 => 32,
                _ => 48,
            };
            push("font-size", &format!("{px}px"));
        }
    }
    if name == "body" {
        if let Some(c) = el.attr("text").and_then(parse_legacy_color) {
            push("color", &format!("rgb({},{},{})", c.r, c.g, c.b));
        }
    }
    if matches!(name, "img" | "table" | "td" | "th" | "iframe" | "video" | "canvas" | "embed" | "object" | "hr" | "col" | "svg" | "input") {
        if let Some(w) = el.attr("width").and_then(dim) {
            push("width", &w);
        }
        if let Some(h) = el.attr("height").and_then(dim) {
            if name != "hr" {
                push("height", &h);
            }
        }
    }
    if name == "iframe" && el.attr("frameborder").is_some_and(|b| matches!(b.trim(), "0" | "no")) {
        push("border-width", "0");
    }
    if name == "svg" {
        // The proportions are known before the drawing is decoded.
        let vb: Vec<f32> = el.attr("viewbox").or(el.attr("viewBox")).unwrap_or("").split([' ', ',']).filter_map(|n| n.trim().parse().ok()).collect();
        if let [_, _, w, h] = vb[..] {
            if w > 0.0 && h > 0.0 {
                push("aspect-ratio", &format!("{w} / {h}"));
            }
        }
    }
    if name == "img" || name == "video" {
        // Intrinsic aspect ratio from attributes.
        if let (Some(w), Some(h)) = (
            el.attr("width").and_then(|w| w.trim().parse::<f32>().ok()),
            el.attr("height").and_then(|h| h.trim().parse::<f32>().ok()),
        ) {
            if w > 0.0 && h > 0.0 {
                push("aspect-ratio", &format!("{w} / {h}"));
            }
        }
    }
    if let Some(a) = el.attr("align") {
        let a = a.trim().to_ascii_lowercase();
        match name {
            "img" | "table" if a == "left" || a == "right" => push("float", &a),
            "table" if a == "center" => {
                push("margin-left", "auto");
                push("margin-right", "auto");
            }
            "div" | "p" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "td" | "th" | "tr" | "tbody" | "thead" => {
                if a == "center" || a == "middle" {
                    push("text-align", "-webkit-center");
                } else if matches!(a.as_str(), "left" | "right" | "justify") {
                    push("text-align", &a);
                }
            }
            _ => {}
        }
    }
    if matches!(name, "td" | "th" | "tr") {
        if let Some(v) = el.attr("valign") {
            push("vertical-align", v);
        }
        if el.attr("nowrap").is_some() {
            push("white-space", "nowrap");
        }
    }
    if name == "table" {
        if let Some(b) = el.attr("border") {
            let w = b.trim().parse::<f32>().unwrap_or(1.0);
            if w > 0.0 {
                push("border", &format!("{w}px outset #808080"));
            }
        }
        if let Some(cs) = el.attr("cellspacing").and_then(dim) {
            push("border-spacing", &cs);
        }
    }
    if matches!(name, "td" | "th") {
        // Inherit cellpadding / border from the table.
        let mut t = doc.parent_element(id);
        while let Some(p) = t {
            if doc.tag_name(p) == Some("table") {
                break;
            }
            t = doc.parent_element(p);
        }
        if let Some(te) = t.and_then(|t| doc.element(t)) {
            if let Some(cp) = te.attr("cellpadding").and_then(dim) {
                push("padding", &cp);
            }
            if te.attr("border").map_or(false, |b| b.trim().parse::<f32>().unwrap_or(1.0) > 0.0) {
                push("border", "1px inset #808080");
            }
        }
    }
    if name == "ol" {
        if let Some(t) = el.attr("type") {
            let v = match t {
                "a" => "lower-alpha",
                "A" => "upper-alpha",
                "i" => "lower-roman",
                "I" => "upper-roman",
                _ => "decimal",
            };
            push("list-style-type", v);
        }
    }
    if name == "hr" {
        if el.attr("noshade").is_some() {
            push("border-style", "solid");
            push("background-color", "gray");
        }
        if let Some(c) = el.attr("color").and_then(parse_legacy_color) {
            push("border-color", &format!("rgb({},{},{})", c.r, c.g, c.b));
        }
    }
    out
}

fn substitute_vars(v: &[Cv], custom: &HashMap<String, Vec<Cv>>, depth: u32) -> Option<Vec<Cv>> {
    if depth > 16 {
        return None;
    }
    let mut out = Vec::with_capacity(v.len());
    for c in v {
        match c {
            Cv::Func(name, args) if name == "var" => {
                let parts = comma_split(args);
                let var_name = parts.first().and_then(|p| words(p).first().and_then(|w| w.ident()).map(str::to_owned))?;
                let fallback: Option<Vec<Cv>> = if parts.len() > 1 {
                    // Everything after the first comma, commas included.
                    let first_comma = args.iter().position(|c| matches!(c, Cv::T(Token::Comma))).unwrap();
                    Some(args[first_comma + 1..].to_vec())
                } else {
                    None
                };
                // A custom property in a reference cycle is invalid at
                // computed-value time (CSS Variables §2.3), like a missing one.
                let val = custom.get(&var_name).filter(|_| !in_var_cycle(&var_name, custom));
                let resolved = match val {
                    Some(val) => substitute_vars(val, custom, depth + 1),
                    None => None,
                };
                match resolved {
                    Some(r) => out.extend(r),
                    None => out.extend(substitute_vars(&fallback?, custom, depth + 1)?),
                }
            }
            Cv::Func(name, args) => out.push(Cv::Func(name.clone(), substitute_vars(args, custom, depth + 1)?)),
            Cv::Block(ch, inner) => out.push(Cv::Block(*ch, substitute_vars(inner, custom, depth + 1)?)),
            other => out.push(other.clone()),
        }
    }
    Some(out)
}

/// Whether custom property `name` depends on itself through var()
/// references (fallbacks included).
fn in_var_cycle(name: &str, custom: &HashMap<String, Vec<Cv>>) -> bool {
    fn refs(v: &[Cv], out: &mut Vec<String>) {
        for c in v {
            match c {
                Cv::Func(n, args) => {
                    if n == "var" {
                        if let Some(id) = args.iter().find(|a| !a.is_ws()).and_then(|a| a.ident()) {
                            out.push(id.to_owned());
                        }
                    }
                    refs(args, out);
                }
                Cv::Block(_, inner) => refs(inner, out),
                _ => {}
            }
        }
    }
    let mut stack: Vec<String> = Vec::new();
    let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
    if let Some(v) = custom.get(name) {
        refs(v, &mut stack);
    }
    while let Some(n) = stack.pop() {
        if n == name {
            return true;
        }
        if seen.len() > 256 {
            return true; // pathological: treat as invalid
        }
        if seen.insert(n.clone()) {
            if let Some(v) = custom.get(&n) {
                refs(v, &mut stack);
            }
        }
    }
    false
}

/// The end line a one-value grid-row/-column/-area gets: the same name
/// when the start is a bare identifier, else auto.
fn grid_line_default_end(start: &[Cv]) -> Vec<Cv> {
    let toks: Vec<&Cv> = start.iter().filter(|c| !c.is_ws()).collect();
    match toks.as_slice() {
        [c] if c.ident().map_or(false, |i| !i.eq_ignore_ascii_case("auto") && !i.eq_ignore_ascii_case("span")) => vec![(*c).clone()],
        _ => vec![Cv::T(Token::Ident("auto".into()))],
    }
}

pub(crate) fn contains_var(v: &[Cv]) -> bool {
    v.iter().any(|c| match c {
        Cv::Func(n, args) => n == "var" || contains_var(args),
        Cv::Block(_, inner) => contains_var(inner),
        _ => false,
    })
}

/// Expand shorthands into longhand (name, value) pairs.
pub(crate) fn expand(name: &str, v: &[Cv], out: &mut Vec<(String, Vec<Cv>)>) {
    let w = words(v);
    let four = |w: &[&Cv]| -> Option<[Cv; 4]> {
        let w: Vec<Cv> = w.iter().map(|c| (*c).clone()).collect();
        match w.len() {
            1 => Some([w[0].clone(), w[0].clone(), w[0].clone(), w[0].clone()]),
            2 => Some([w[0].clone(), w[1].clone(), w[0].clone(), w[1].clone()]),
            3 => Some([w[0].clone(), w[1].clone(), w[2].clone(), w[1].clone()]),
            4 => Some([w[0].clone(), w[1].clone(), w[2].clone(), w[3].clone()]),
            _ => None,
        }
    };
    const SIDES: [&str; 4] = ["top", "right", "bottom", "left"];
    let is_global = w.len() == 1 && w[0].ident().map_or(false, |i| matches!(i.to_ascii_lowercase().as_str(), "inherit" | "initial" | "unset" | "revert" | "revert-layer"));
    match name {
        "margin" | "padding" => {
            if is_global {
                for s in SIDES {
                    out.push((format!("{name}-{s}"), vec![w[0].clone()]));
                }
            } else if let Some(vals) = four(&w) {
                for (i, s) in SIDES.iter().enumerate() {
                    out.push((format!("{name}-{s}"), vec![vals[i].clone()]));
                }
            }
        }
        "inset" => {
            if let Some(vals) = four(&w) {
                for (i, s) in SIDES.iter().enumerate() {
                    out.push((s.to_string(), vec![vals[i].clone()]));
                }
            }
        }
        "margin-block" | "padding-block" | "margin-inline" | "padding-inline" | "inset-block" | "inset-inline" => {
            let base = name.split('-').next().unwrap();
            let (a, b) = if name.ends_with("block") { ("top", "bottom") } else { ("left", "right") };
            let first = w.first().map(|c| (*c).clone());
            let second = w.get(1).or(w.first()).map(|c| (*c).clone());
            if let (Some(f), Some(s)) = (first, second) {
                let pref = |side: &str| if base == "inset" { side.to_string() } else { format!("{base}-{side}") };
                out.push((pref(a), vec![f]));
                out.push((pref(b), vec![s]));
            }
        }
        "margin-block-start" => out.push(("margin-top".into(), v.to_vec())),
        "margin-block-end" => out.push(("margin-bottom".into(), v.to_vec())),
        "margin-inline-start" => out.push(("margin-left".into(), v.to_vec())),
        "margin-inline-end" => out.push(("margin-right".into(), v.to_vec())),
        "padding-block-start" => out.push(("padding-top".into(), v.to_vec())),
        "padding-block-end" => out.push(("padding-bottom".into(), v.to_vec())),
        "padding-inline-start" => out.push(("padding-left".into(), v.to_vec())),
        "padding-inline-end" => out.push(("padding-right".into(), v.to_vec())),
        "inline-size" => out.push(("width".into(), v.to_vec())),
        "block-size" => out.push(("height".into(), v.to_vec())),
        "min-inline-size" => out.push(("min-width".into(), v.to_vec())),
        "max-inline-size" => out.push(("max-width".into(), v.to_vec())),
        "min-block-size" => out.push(("min-height".into(), v.to_vec())),
        "max-block-size" => out.push(("max-height".into(), v.to_vec())),
        "border-width" | "border-style" | "border-color" => {
            let prop = &name[7..];
            if let Some(vals) = four(&w) {
                for (i, s) in SIDES.iter().enumerate() {
                    out.push((format!("border-{s}-{prop}"), vec![vals[i].clone()]));
                }
            }
        }
        "outline" => {
            let mut width = Cv::T(Token::Ident("medium".into()));
            let mut style = Cv::T(Token::Ident("none".into()));
            let mut color = Cv::T(Token::Ident("currentcolor".into()));
            if w.len() == 1 && w[0].ident().map_or(false, |i| matches!(i.to_ascii_lowercase().as_str(), "inherit" | "initial" | "unset" | "revert")) {
                width = w[0].clone();
                style = w[0].clone();
                color = w[0].clone();
            } else {
                for c in &w {
                    if let Some(id) = c.ident() {
                        let l = id.to_ascii_lowercase();
                        if l == "auto" || parse_border_style(&l).is_some() {
                            style = (*c).clone();
                            continue;
                        }
                        if matches!(l.as_str(), "thin" | "medium" | "thick") {
                            width = (*c).clone();
                            continue;
                        }
                    }
                    if parse_color(c).is_some() {
                        color = (*c).clone();
                    } else {
                        width = (*c).clone();
                    }
                }
            }
            out.push(("outline-width".into(), vec![width]));
            out.push(("outline-style".into(), vec![style]));
            out.push(("outline-color".into(), vec![color]));
        }
        "border" | "border-top" | "border-right" | "border-bottom" | "border-left" | "border-block"
        | "border-inline" | "border-block-start" | "border-block-end" | "border-inline-start"
        | "border-inline-end" => {
            let sides: Vec<&str> = match name {
                "border" => SIDES.to_vec(),
                "border-block" => vec!["top", "bottom"],
                "border-inline" => vec!["left", "right"],
                "border-block-start" => vec!["top"],
                "border-block-end" => vec!["bottom"],
                "border-inline-start" => vec!["left"],
                "border-inline-end" => vec!["right"],
                n => vec![&n[7..]],
            };
            let mut width = Cv::T(Token::Ident("medium".into()));
            let mut style = Cv::T(Token::Ident("none".into()));
            let mut color = Cv::T(Token::Ident("currentcolor".into()));
            if is_global {
                width = w[0].clone();
                style = w[0].clone();
                color = w[0].clone();
            } else {
                for c in &w {
                    if let Some(id) = c.ident() {
                        let l = id.to_ascii_lowercase();
                        if parse_border_style(&l).is_some() {
                            style = (*c).clone();
                            continue;
                        }
                        if matches!(l.as_str(), "thin" | "medium" | "thick") {
                            width = (*c).clone();
                            continue;
                        }
                    }
                    if parse_color(c).is_some() {
                        color = (*c).clone();
                    } else {
                        width = (*c).clone();
                    }
                }
            }
            for s in sides {
                out.push((format!("border-{s}-width"), vec![width.clone()]));
                out.push((format!("border-{s}-style"), vec![style.clone()]));
                out.push((format!("border-{s}-color"), vec![color.clone()]));
            }
        }
        "border-radius" => {
            let slash = w.iter().position(|c| matches!(c, Cv::T(Token::Delim('/'))));
            let x = four(&w[..slash.unwrap_or(w.len())]);
            let y = slash.and_then(|k| four(&w[k + 1..]));
            if let Some(x) = x {
                for (i, c) in ["top-left", "top-right", "bottom-right", "bottom-left"].iter().enumerate() {
                    let mut val = vec![x[i].clone()];
                    if let Some(y) = &y {
                        val.push(Cv::T(Token::Whitespace));
                        val.push(y[i].clone());
                    }
                    out.push((format!("border-{c}-radius"), val));
                }
            }
        }
        "border-start-start-radius" => out.push(("border-top-left-radius".into(), v.to_vec())),
        "border-start-end-radius" => out.push(("border-top-right-radius".into(), v.to_vec())),
        "border-end-end-radius" => out.push(("border-bottom-right-radius".into(), v.to_vec())),
        "border-end-start-radius" => out.push(("border-bottom-left-radius".into(), v.to_vec())),
        "inset-block-start" => out.push(("top".into(), v.to_vec())),
        "inset-block-end" => out.push(("bottom".into(), v.to_vec())),
        "inset-inline-start" => out.push(("left".into(), v.to_vec())),
        "inset-inline-end" => out.push(("right".into(), v.to_vec())),
        "overflow-inline" => out.push(("overflow-x".into(), v.to_vec())),
        "overflow-block" => out.push(("overflow-y".into(), v.to_vec())),
        "border-block-width" | "border-block-style" | "border-block-color" | "border-inline-width" | "border-inline-style" | "border-inline-color" => {
            let (a, b) = if name.starts_with("border-block") { ("top", "bottom") } else { ("left", "right") };
            let prop = name.rsplit('-').next().unwrap_or("");
            if let Some(f) = w.first() {
                out.push((format!("border-{a}-{prop}"), vec![(*f).clone()]));
                out.push((format!("border-{b}-{prop}"), vec![(*w.get(1).unwrap_or(f)).clone()]));
            }
        }
        "border-block-start-width" | "border-block-start-style" | "border-block-start-color" | "border-block-end-width" | "border-block-end-style"
        | "border-block-end-color" | "border-inline-start-width" | "border-inline-start-style" | "border-inline-start-color"
        | "border-inline-end-width" | "border-inline-end-style" | "border-inline-end-color" => {
            let side = match (name.contains("block"), name.contains("-start-")) {
                (true, true) => "top",
                (true, false) => "bottom",
                (false, true) => "left",
                (false, false) => "right",
            };
            out.push((format!("border-{side}-{}", name.rsplit('-').next().unwrap_or("")), v.to_vec()));
        }
        "mask" | "-webkit-mask" => {
            // Same grammar as background (minus colour): expand as one and
            // rename the longhands.
            let mut tmp = Vec::new();
            expand("background", v, &mut tmp);
            for (n, val) in tmp {
                if let Some(rest) = n.strip_prefix("background-") {
                    if rest != "color" {
                        out.push((format!("mask-{rest}"), val));
                    }
                }
            }
        }
        "background" => {
            // Expand each comma-separated layer; colour comes from the last.
            let layers = comma_split(v);
            let mut color = Cv::T(Token::Ident("transparent".into()));
            if is_global {
                for p in ["background-color", "background-image", "background-repeat", "background-size", "background-position", "background-clip", "background-origin"] {
                    out.push((p.into(), vec![w[0].clone()]));
                }
                return;
            }
            let (mut images, mut repeats, mut sizes, mut positions): (Vec<Cv>, Vec<Cv>, Vec<Cv>, Vec<Cv>) = Default::default();
            let (mut clips, mut origins): (Vec<Cv>, Vec<Cv>) = Default::default();
            let ws = || Cv::T(Token::Whitespace);
            for (li, layer) in layers.iter().enumerate() {
                if li > 0 {
                    for list in [&mut images, &mut repeats, &mut sizes, &mut positions, &mut clips, &mut origins] {
                        list.push(Cv::T(Token::Comma));
                    }
                }
                let lw = words(layer);
                let mut image = Cv::T(Token::Ident("none".into()));
                let mut repeat: Vec<Cv> = Vec::new();
                let mut size: Vec<Cv> = Vec::new();
                let mut position: Vec<Cv> = Vec::new();
                let mut after_slash = false;
                let mut boxes: Vec<String> = Vec::new();
                for c in &lw {
                    match c {
                        Cv::T(Token::Url(_)) => image = (*c).clone(),
                        Cv::Func(f, _) if f == "url" || f.contains("gradient") || f == "image-set" || f == "-webkit-image-set" => image = (*c).clone(),
                        Cv::T(Token::Delim('/')) => after_slash = true,
                        _ => {
                            if let Some(id) = c.ident() {
                                let l = id.to_ascii_lowercase();
                                if matches!(l.as_str(), "repeat" | "repeat-x" | "repeat-y" | "no-repeat" | "space" | "round") {
                                    repeat.push((*c).clone());
                                    repeat.push(ws());
                                    continue;
                                }
                                if matches!(l.as_str(), "cover" | "contain") || (after_slash && l == "auto") {
                                    size.push((*c).clone());
                                    size.push(ws());
                                    continue;
                                }
                                if matches!(l.as_str(), "left" | "right" | "top" | "bottom" | "center") {
                                    position.push((*c).clone());
                                    position.push(ws());
                                    continue;
                                }
                                if matches!(l.as_str(), "border-box" | "padding-box" | "content-box" | "text") {
                                    boxes.push(l);
                                    continue;
                                }
                                if matches!(l.as_str(), "scroll" | "fixed" | "local") {
                                    continue;
                                }
                            }
                            if li == layers.len() - 1 && parse_color(c).is_some() {
                                color = (*c).clone();
                            } else if after_slash {
                                size.push((*c).clone());
                                size.push(ws());
                            } else if matches!(c, Cv::T(Token::Dimension(..)) | Cv::T(Token::Percentage(_)) | Cv::T(Token::Number(_)) | Cv::Func(..)) {
                                position.push((*c).clone());
                                position.push(ws());
                            }
                        }
                    }
                }
                images.push(image);
                // One box sets the origin and the clip; two, each in turn.
                let is_text = |b: &String| b == "text";
                let word = |s: &str| Cv::T(Token::Ident(s.into()));
                let origin = boxes.iter().find(|b| !is_text(b)).map_or(if name == "background" { "padding-box" } else { "border-box" }, |b| b.as_str());
                let clip = if boxes.iter().any(is_text) { "text" } else { boxes.get(1).or(boxes.first()).map_or("border-box", |b| b.as_str()) };
                origins.push(word(origin));
                clips.push(word(clip));
                repeats.extend(if repeat.is_empty() { vec![Cv::T(Token::Ident("repeat".into()))] } else { repeat });
                sizes.extend(if size.is_empty() { vec![Cv::T(Token::Ident("auto".into()))] } else { size });
                positions.extend(if position.is_empty() { vec![Cv::T(Token::Number(0.0)), ws(), Cv::T(Token::Number(0.0))] } else { position });
            }
            out.push(("background-color".into(), vec![color]));
            out.push(("background-image".into(), images));
            out.push(("background-repeat".into(), repeats));
            out.push(("background-size".into(), sizes));
            out.push(("background-position".into(), positions));
            out.push(("background-clip".into(), clips));
            out.push(("background-origin".into(), origins));
        }
        "font" => {
            if is_global {
                for p in ["font-style", "font-weight", "font-size", "line-height", "font-family"] {
                    out.push((p.into(), vec![w[0].clone()]));
                }
                return;
            }
            // [style] [variant] [weight] [stretch] size[/line-height] family
            let mut i = 0;
            let mut style = Cv::T(Token::Ident("normal".into()));
            let mut weight = Cv::T(Token::Ident("normal".into()));
            let mut found_size = false;
            // Find the index of the size token in `v` (not words) to keep the family raw.
            let items: Vec<(usize, &Cv)> = v.iter().enumerate().filter(|(_, c)| !c.is_ws()).collect();
            while i < items.len() {
                let c = items[i].1;
                if let Some(id) = c.ident() {
                    let l = id.to_ascii_lowercase();
                    match l.as_str() {
                        "italic" | "oblique" => style = c.clone(),
                        "bold" | "bolder" | "lighter" => weight = c.clone(),
                        "normal" | "small-caps" | "condensed" | "expanded" | "semi-condensed" | "ultra-condensed" => {}
                        "caption" | "icon" | "menu" | "message-box" | "small-caption" | "status-bar" => {
                            out.push(("font-family".into(), vec![Cv::T(Token::Ident("sans-serif".into()))]));
                            return;
                        }
                        _ => {
                            found_size = true;
                        }
                    }
                } else if let Cv::T(Token::Number(n)) = c {
                    weight = Cv::T(Token::Number(*n));
                } else {
                    found_size = true;
                }
                if found_size {
                    break;
                }
                i += 1;
            }
            if !found_size || i >= items.len() {
                return;
            }
            let size = items[i].1.clone();
            let mut lh = Cv::T(Token::Ident("normal".into()));
            let mut j = i + 1;
            if matches!(items.get(j).map(|x| x.1), Some(Cv::T(Token::Delim('/')))) {
                if let Some(x) = items.get(j + 1) {
                    lh = x.1.clone();
                }
                j += 2;
            }
            let family: Vec<Cv> = match items.get(j) {
                Some((idx, _)) => v[*idx..].to_vec(),
                None => return,
            };
            out.push(("font-style".into(), vec![style]));
            out.push(("font-weight".into(), vec![weight]));
            out.push(("font-size".into(), vec![size]));
            out.push(("line-height".into(), vec![lh]));
            out.push(("font-family".into(), family));
        }
        "flex" => {
            if w.len() == 1 {
                match w[0] {
                    Cv::T(Token::Ident(i)) if i.eq_ignore_ascii_case("none") => {
                        out.push(("flex-grow".into(), vec![Cv::T(Token::Number(0.0))]));
                        out.push(("flex-shrink".into(), vec![Cv::T(Token::Number(0.0))]));
                        out.push(("flex-basis".into(), vec![Cv::T(Token::Ident("auto".into()))]));
                    }
                    Cv::T(Token::Ident(i)) if i.eq_ignore_ascii_case("auto") => {
                        out.push(("flex-grow".into(), vec![Cv::T(Token::Number(1.0))]));
                        out.push(("flex-shrink".into(), vec![Cv::T(Token::Number(1.0))]));
                        out.push(("flex-basis".into(), vec![Cv::T(Token::Ident("auto".into()))]));
                    }
                    Cv::T(Token::Number(n)) => {
                        out.push(("flex-grow".into(), vec![Cv::T(Token::Number(*n))]));
                        out.push(("flex-shrink".into(), vec![Cv::T(Token::Number(1.0))]));
                        out.push(("flex-basis".into(), vec![Cv::T(Token::Percentage(0.0))]));
                    }
                    other if is_global => {
                        for p in ["flex-grow", "flex-shrink", "flex-basis"] {
                            out.push((p.into(), vec![other.clone()]));
                        }
                    }
                    other => {
                        out.push(("flex-grow".into(), vec![Cv::T(Token::Number(1.0))]));
                        out.push(("flex-shrink".into(), vec![Cv::T(Token::Number(1.0))]));
                        out.push(("flex-basis".into(), vec![other.clone()]));
                    }
                }
            } else {
                let mut nums = Vec::new();
                let mut basis = Cv::T(Token::Percentage(0.0));
                for c in &w {
                    if let Cv::T(Token::Number(n)) = c {
                        if nums.len() < 2 {
                            nums.push(*n);
                            continue;
                        }
                    }
                    basis = (*c).clone();
                }
                out.push(("flex-grow".into(), vec![Cv::T(Token::Number(*nums.first().unwrap_or(&1.0)))]));
                out.push(("flex-shrink".into(), vec![Cv::T(Token::Number(*nums.get(1).unwrap_or(&1.0)))]));
                out.push(("flex-basis".into(), vec![basis]));
            }
        }
        "flex-flow" => {
            for c in &w {
                let l = c.ident().unwrap_or("").to_ascii_lowercase();
                if l.contains("wrap") {
                    out.push(("flex-wrap".into(), vec![(*c).clone()]));
                } else {
                    out.push(("flex-direction".into(), vec![(*c).clone()]));
                }
            }
        }
        "gap" | "grid-gap" => {
            if let Some(f) = w.first() {
                out.push(("row-gap".into(), vec![(*f).clone()]));
                out.push(("column-gap".into(), vec![(*w.get(1).unwrap_or(f)).clone()]));
            }
        }
        "grid-row-gap" => out.push(("row-gap".into(), v.to_vec())),
        "grid-column-gap" => out.push(("column-gap".into(), v.to_vec())),
        "place-items" | "place-self" => {
            if let Some(f) = w.first() {
                let (a, j) = if name == "place-items" { ("align-items", "justify-items") } else { ("align-self", "justify-self") };
                out.push((a.into(), vec![(*f).clone()]));
                out.push((j.into(), vec![(*w.get(1).unwrap_or(f)).clone()]));
            }
        }
        "grid-row" | "grid-column" => {
            let parts = crate::grid::split_slashes(v);
            let start = parts[0].clone();
            let end = match parts.get(1) {
                Some(e) => e.clone(),
                None => grid_line_default_end(&start),
            };
            out.push((format!("{name}-start"), start));
            out.push((format!("{name}-end"), end));
        }
        "grid-area" => {
            let parts = crate::grid::split_slashes(v);
            let rs = parts[0].clone();
            let cs = parts.get(1).cloned().unwrap_or_else(|| grid_line_default_end(&rs));
            let re = parts.get(2).cloned().unwrap_or_else(|| grid_line_default_end(&rs));
            let ce = parts.get(3).cloned().unwrap_or_else(|| grid_line_default_end(&cs));
            out.push(("grid-row-start".into(), rs));
            out.push(("grid-column-start".into(), cs));
            out.push(("grid-row-end".into(), re));
            out.push(("grid-column-end".into(), ce));
        }
        "grid-template" | "grid" => {
            let none = || vec![Cv::T(Token::Ident("none".into()))];
            let auto = || vec![Cv::T(Token::Ident("auto".into()))];
            let is_none = w.len() == 1 && w[0].ident().map_or(false, |i| i.eq_ignore_ascii_case("none"));
            let parts = crate::grid::split_slashes(v);
            let has_flow = |p: &[Cv]| p.iter().any(|c| c.ident().map_or(false, |i| i.eq_ignore_ascii_case("auto-flow")));
            let strip_flow = |p: &[Cv]| -> (Vec<Cv>, bool) {
                let dense = p.iter().any(|c| c.ident().map_or(false, |i| i.eq_ignore_ascii_case("dense")));
                (p.iter().filter(|c| !c.ident().map_or(false, |i| i.eq_ignore_ascii_case("auto-flow") || i.eq_ignore_ascii_case("dense"))).cloned().collect(), dense)
            };
            let push_flow = |out: &mut Vec<(String, Vec<Cv>)>, col: bool, dense: bool| {
                let mut f = vec![Cv::T(Token::Ident(if col { "column" } else { "row" }.into()))];
                if dense {
                    f.push(Cv::T(Token::Whitespace));
                    f.push(Cv::T(Token::Ident("dense".into())));
                }
                out.push(("grid-auto-flow".into(), f));
            };
            if is_none {
                out.push(("grid-template-rows".into(), none()));
                out.push(("grid-template-columns".into(), none()));
                out.push(("grid-template-areas".into(), none()));
            } else if name == "grid" && parts.len() == 2 && has_flow(&parts[0]) {
                // auto-flow [dense] <auto-rows>? / <template-columns>
                let (rows, dense) = strip_flow(&parts[0]);
                push_flow(out, false, dense);
                out.push(("grid-auto-rows".into(), if words(&rows).is_empty() { auto() } else { rows }));
                out.push(("grid-template-columns".into(), parts[1].clone()));
                out.push(("grid-template-rows".into(), none()));
                out.push(("grid-template-areas".into(), none()));
            } else if name == "grid" && parts.len() == 2 && has_flow(&parts[1]) {
                // <template-rows> / auto-flow [dense] <auto-columns>?
                let (cols, dense) = strip_flow(&parts[1]);
                push_flow(out, true, dense);
                out.push(("grid-auto-columns".into(), if words(&cols).is_empty() { auto() } else { cols }));
                out.push(("grid-template-rows".into(), parts[0].clone()));
                out.push(("grid-template-columns".into(), none()));
                out.push(("grid-template-areas".into(), none()));
            } else if let Some((areas, rows, cols)) = crate::grid::split_template_with_areas(v) {
                out.push(("grid-template-areas".into(), areas));
                out.push(("grid-template-rows".into(), rows));
                out.push(("grid-template-columns".into(), if cols.is_empty() { none() } else { cols }));
            } else if parts.len() == 2 {
                out.push(("grid-template-rows".into(), parts[0].clone()));
                out.push(("grid-template-columns".into(), parts[1].clone()));
                out.push(("grid-template-areas".into(), none()));
            }
            if name == "grid" && !(parts.len() == 2 && (has_flow(&parts[0]) || has_flow(&parts[1]))) {
                // The grid shorthand resets the implicit grid too.
                out.push(("grid-auto-flow".into(), vec![Cv::T(Token::Ident("row".into()))]));
                out.push(("grid-auto-rows".into(), auto()));
                out.push(("grid-auto-columns".into(), auto()));
            }
        }
        "place-content" => {
            if let Some(f) = w.first() {
                out.push(("align-content".into(), vec![(*f).clone()]));
                out.push(("justify-content".into(), vec![(*w.get(1).unwrap_or(f)).clone()]));
            }
        }
        "list-style" => {
            for c in &w {
                match c {
                    Cv::T(Token::Url(_)) | Cv::Func(..) => out.push(("list-style-image".into(), vec![(*c).clone()])),
                    _ => {
                        let l = c.ident().unwrap_or("").to_ascii_lowercase();
                        if l == "inside" || l == "outside" {
                            out.push(("list-style-position".into(), vec![(*c).clone()]));
                        } else {
                            out.push(("list-style-type".into(), vec![(*c).clone()]));
                        }
                    }
                }
            }
        }
        "overflow" => {
            if let Some(f) = w.first() {
                out.push(("overflow-x".into(), vec![(*f).clone()]));
                out.push(("overflow-y".into(), vec![(*w.get(1).unwrap_or(f)).clone()]));
            }
        }
        "text-decoration" => out.push(("text-decoration-line".into(), v.to_vec())),
        "animation" | "transition" if !is_global => crate::anim::expand_shorthand(name, v, out),
        "animation" | "transition" => out.push((name.to_owned(), v.to_vec())),
        "white-space-collapse" => out.push(("white-space".into(), v.to_vec())),
        "-webkit-box-flex" => out.push(("flex-grow".into(), v.to_vec())),
        _ => out.push((name.to_owned(), v.to_vec())),
    }
}

/// One axis visible and the other not makes the visible one auto (CSS
/// Overflow 3 §3.1), so either axis scrolling makes the box scrollable.
fn combine_overflow(x: Overflow, y: Overflow) -> Overflow {
    if x == Overflow::Scroll || y == Overflow::Scroll {
        Overflow::Scroll
    } else if x == Overflow::Hidden || y == Overflow::Hidden {
        Overflow::Hidden
    } else {
        Overflow::Visible
    }
}

fn parse_border_style(s: &str) -> Option<BorderStyle> {
    Some(match s {
        "none" => BorderStyle::None,
        "hidden" => BorderStyle::Hidden,
        "solid" => BorderStyle::Solid,
        "dashed" => BorderStyle::Dashed,
        "dotted" => BorderStyle::Dotted,
        "double" => BorderStyle::Double,
        "groove" => BorderStyle::Groove,
        "ridge" => BorderStyle::Ridge,
        "inset" => BorderStyle::Inset,
        "outset" => BorderStyle::Outset,
        "-raccoon-native" => BorderStyle::Native,
        _ => return None,
    })
}

fn parse_align(s: &str) -> Option<Align> {
    Some(match s {
        "auto" | "normal" => Align::Auto,
        "flex-start" | "start" | "self-start" | "left" => Align::Start,
        "flex-end" | "end" | "self-end" | "right" => Align::End,
        "center" => Align::Center,
        "stretch" => Align::Stretch,
        "baseline" | "first" | "last" => Align::Baseline,
        "space-between" => Align::SpaceBetween,
        "space-around" => Align::SpaceAround,
        "space-evenly" => Align::SpaceEvenly,
        _ => return None,
    })
}

fn parse_list_style(s: &str) -> Option<ListStyle> {
    Some(match s {
        "none" => ListStyle::None,
        "disc" => ListStyle::Disc,
        "circle" => ListStyle::Circle,
        "square" => ListStyle::Square,
        "decimal" => ListStyle::Decimal,
        "decimal-leading-zero" => ListStyle::DecimalLeadingZero,
        "lower-alpha" | "lower-latin" => ListStyle::LowerAlpha,
        "upper-alpha" | "upper-latin" => ListStyle::UpperAlpha,
        "lower-roman" => ListStyle::LowerRoman,
        "upper-roman" => ListStyle::UpperRoman,
        "lower-greek" => ListStyle::LowerGreek,
        "disclosure-open" => ListStyle::DisclosureOpen,
        "disclosure-closed" => ListStyle::DisclosureClosed,
        _ => ListStyle::Decimal,
    })
}

fn url_of(c: &Cv) -> Option<String> {
    match c {
        Cv::T(Token::Url(u)) => Some(u.clone()),
        Cv::Func(f, args) if f == "url" => args.iter().find_map(|a| match a {
            Cv::T(Token::Str(s)) => Some(s.clone()),
            _ => None,
        }),
        _ => None,
    }
}

fn is_gradient(name: &str) -> bool {
    name.contains("linear-gradient") || name.contains("radial-gradient") || name.contains("conic-gradient")
}

/// `<position>` as (x, y): keywords, lengths, and edge offsets
/// ("right 10px bottom 20%").
fn parse_position(lw: &[&Cv], lctx: &LenCtx) -> (Len, Len) {
    let kw = |c: &Cv| -> Option<(Option<bool>, Len)> {
        // (is_horizontal?, value)
        match c.ident().map(|s| s.to_ascii_lowercase()).as_deref() {
            Some("left") => Some((Some(true), Len::pct(0.0))),
            Some("right") => Some((Some(true), Len::pct(100.0))),
            Some("top") => Some((Some(false), Len::pct(0.0))),
            Some("bottom") => Some((Some(false), Len::pct(100.0))),
            Some("center") => Some((None, Len::pct(50.0))),
            _ => parse_len(c, lctx).map(|l| (None, l)),
        }
    };
    let mut vals: Vec<(Option<bool>, Len)> = Vec::new();
    let mut k = 0;
    while k < lw.len() {
        let Some((h, l)) = kw(lw[k]) else {
            k += 1;
            continue;
        };
        let edge = lw[k].ident().map(|s| s.to_ascii_lowercase());
        if let (Some(e), Some(off)) = (edge.as_deref(), lw.get(k + 1).and_then(|c| if c.ident().is_none() { parse_len(c, lctx) } else { None })) {
            if lw.len() >= 3 {
                let v = match e {
                    "right" | "bottom" => Len { px: -off.px, pct: 100.0 - off.pct },
                    _ => off,
                };
                vals.push((h, v));
                k += 2;
                continue;
            }
        }
        vals.push((h, l));
        k += 1;
    }
    let (mut x, mut y) = (Len::pct(50.0), Len::pct(50.0));
    match vals.as_slice() {
        [(h, a)] => {
            if *h == Some(false) {
                y = *a;
            } else {
                x = *a;
            }
        }
        [(h1, a), (h2, b), ..] => {
            if *h1 == Some(false) || *h2 == Some(true) {
                x = *b;
                y = *a;
            } else {
                x = *a;
                y = *b;
            }
        }
        _ => {}
    }
    (x, y)
}

fn parse_gradient(name: &str, args: &[Cv], current: Color, lctx: &LenCtx) -> Option<BackgroundImage> {
    if !is_gradient(name) {
        return None;
    }
    let (radial, conic) = (name.contains("radial"), name.contains("conic"));
    let parts = comma_split(args);
    let center = (Len::pct(50.0), Len::pct(50.0));
    let mut kind = if radial {
        GradientKind::Radial { circle: false, size: RadialSize::FarthestCorner, pos: center }
    } else if conic {
        GradientKind::Conic { from_deg: 0.0, pos: center }
    } else {
        GradientKind::Linear { angle_deg: 180.0, corner: None }
    };
    let mut stops: Vec<(Color, Option<Len>)> = Vec::new();
    // Interpolation hints: (index of the stop after the hint, position).
    let mut hints: Vec<(usize, Len)> = Vec::new();
    for (i, p) in parts.iter().enumerate() {
        let mut w = words(p);
        if i == 0 {
            // `in <colour space> [<hue> hue]` is accepted and ignored.
            if let Some(k) = w.iter().position(|c| c.ident().map_or(false, |i| i.eq_ignore_ascii_case("in"))) {
                let hue = w.iter().position(|c| c.ident().map_or(false, |i| i.eq_ignore_ascii_case("hue")));
                w.drain(k..hue.map_or(k + 2, |h| h + 1).min(w.len()));
                if w.is_empty() {
                    continue;
                }
            }
        }
        if w.is_empty() {
            continue;
        }
        if i == 0 && !w.iter().any(|c| parse_color(c).is_some()) {
            match &mut kind {
                GradientKind::Linear { angle_deg: angle, corner } => {
                    if let Some(a) = angle_deg(w[0]) {
                        *angle = a;
                        continue;
                    }
                    if w[0].ident().map_or(false, |t| t.eq_ignore_ascii_case("to")) || name.starts_with('-') {
                        let dirs: Vec<String> = w.iter().filter_map(|c| c.ident()).map(|s| s.to_ascii_lowercase()).collect();
                        let has = |d: &str| dirs.iter().any(|x| x == d);
                        let (mut dx, mut dy) = (has("right") as i32 - has("left") as i32, has("bottom") as i32 - has("top") as i32);
                        if !has("to") {
                            // -webkit-linear-gradient names the start side.
                            dx = -dx;
                            dy = -dy;
                        }
                        *angle = match (dx, dy) {
                            (0, -1) => 0.0,
                            (1, 0) => 90.0,
                            (-1, 0) => 270.0,
                            (1, -1) => 45.0,
                            (1, 1) => 135.0,
                            (-1, 1) => 225.0,
                            (-1, -1) => 315.0,
                            _ => 180.0,
                        };
                        if dx != 0 && dy != 0 {
                            *corner = Some((dx as f32, dy as f32));
                        }
                        continue;
                    }
                }
                GradientKind::Radial { circle, size, pos } => {
                    let at = w.iter().position(|c| c.ident().map_or(false, |i| i.eq_ignore_ascii_case("at")));
                    if let Some(k) = at {
                        *pos = parse_position(&w[k + 1..], lctx);
                    }
                    let mut lens = Vec::new();
                    let mut named = false;
                    for c in &w[..at.unwrap_or(w.len())] {
                        match c.ident().map(|s| s.to_ascii_lowercase()).as_deref() {
                            Some("circle") => {
                                *circle = true;
                                named = true;
                            }
                            Some("ellipse") => named = true,
                            Some("closest-side") | Some("contain") => *size = RadialSize::ClosestSide,
                            Some("closest-corner") => *size = RadialSize::ClosestCorner,
                            Some("farthest-side") => *size = RadialSize::FarthestSide,
                            Some("farthest-corner") | Some("cover") => *size = RadialSize::FarthestCorner,
                            _ => lens.extend(parse_len(c, lctx)),
                        }
                    }
                    if let Some(&a) = lens.first() {
                        *size = RadialSize::Explicit(a, lens.get(1).copied().unwrap_or(a));
                        if lens.len() == 1 && !named {
                            *circle = true;
                        }
                    }
                    continue;
                }
                GradientKind::Conic { from_deg, pos } => {
                    let word = |t: &str| w.iter().position(|c| c.ident().map_or(false, |i| i.eq_ignore_ascii_case(t)));
                    if let Some(a) = word("from").and_then(|k| w.get(k + 1)).and_then(|c| angle_deg(c)) {
                        *from_deg = a;
                    }
                    if let Some(k) = word("at") {
                        *pos = parse_position(&w[k + 1..], lctx);
                    }
                    continue;
                }
            }
        }
        // <color> <length-percentage>{0,2}, in either order.
        let mut color = None;
        let mut pos = Vec::new();
        for c in &w {
            if color.is_none() {
                if let Some(col) = parse_color(c) {
                    color = Some(col.unwrap_or(current));
                    continue;
                }
            }
            if let Some(a) = angle_deg(c).filter(|_| conic) {
                pos.push(Len::pct(a / 3.6));
            } else if let Some(l) = parse_len(c, lctx) {
                pos.push(l);
            }
        }
        match (color, pos.as_slice()) {
            (Some(c), []) => stops.push((c, None)),
            (Some(c), [a]) => stops.push((c, Some(*a))),
            (Some(c), [a, b, ..]) => {
                stops.push((c, Some(*a)));
                stops.push((c, Some(*b)));
            }
            (None, [a, ..]) => hints.push((stops.len(), *a)),
            _ => {}
        }
    }
    if stops.is_empty() {
        return None;
    }
    // A hint is where the colour is halfway: a stop with the mean colour.
    for (k, l) in hints.into_iter().rev() {
        if k > 0 && k < stops.len() {
            let mid = mix_premultiplied(stops[k - 1].0, stops[k].0);
            stops.insert(k, (mid, Some(l)));
        }
    }
    if stops.len() == 1 {
        stops.push(stops[0]);
    }
    Some(BackgroundImage::Gradient { kind, stops, repeating: name.contains("repeating") })
}

fn mix_premultiplied(a: Color, b: Color) -> Color {
    let (aa, ba) = (a.a as f32, b.a as f32);
    let f = |x: u8, y: u8| ((x as f32 * aa + y as f32 * ba) / (aa + ba).max(1.0)).round() as u8;
    Color::rgba(f(a.r, b.r), f(a.g, b.g), f(a.b, b.b), ((aa + ba) / 2.0).round() as u8)
}

/// Offsets, blur and colour of one shadow layer: (lengths, colour, inset).
fn parse_shadow(layer: &[&Cv], lctx: &LenCtx, current: Color) -> Option<(Vec<f32>, Color, bool)> {
    let (mut lens, mut color, mut inset) = (Vec::new(), None, false);
    for c in layer {
        if c.ident().map_or(false, |i| i.eq_ignore_ascii_case("inset")) {
            inset = true;
        } else if let Some(col) = parse_color(c) {
            color = Some(col.unwrap_or(current));
        } else {
            lens.push(parse_len(c, lctx)?.px);
        }
    }
    (lens.len() >= 2).then(|| (lens, color.unwrap_or(current), inset))
}

fn parse_clip_path(c: &Cv, lctx: &LenCtx) -> Option<ClipPath> {
    let Cv::Func(name, args) = c else { return None };
    let w = words(args);
    let len = |c: &Cv| parse_len(c, lctx);
    let word = |t: &str| w.iter().position(|c| c.ident().map_or(false, |i| i.eq_ignore_ascii_case(t)));
    let four = |v: &[Len]| -> Option<[Len; 4]> {
        Some(match *v {
            [a] => [a; 4],
            [a, b] => [a, b, a, b],
            [a, b, c] => [a, b, c, b],
            [a, b, c, d, ..] => [a, b, c, d],
            [] => return None,
        })
    };
    let at = word("at");
    let pos = at.map_or((Len::pct(50.0), Len::pct(50.0)), |k| parse_position(&w[k + 1..], lctx));
    let head = &w[..at.unwrap_or(w.len())];
    match name.to_ascii_lowercase().as_str() {
        "inset" => {
            let round = word("round");
            let sides: Vec<Len> = w[..round.unwrap_or(w.len())].iter().filter_map(|c| len(c)).collect();
            let radii: Vec<Len> = round.map_or(Vec::new(), |k| w[k + 1..].iter().take_while(|c| !matches!(c, Cv::T(Token::Delim('/')))).filter_map(|c| len(c)).collect());
            Some(ClipPath::Inset(four(&sides)?, four(&radii).unwrap_or([Len::ZERO; 4])))
        }
        "circle" => Some(ClipPath::Circle(head.first().and_then(|c| len(c)), pos)),
        "ellipse" => {
            let r: Vec<Len> = head.iter().filter_map(|c| len(c)).collect();
            Some(ClipPath::Ellipse((r.len() >= 2).then(|| (r[0], r[1])), pos))
        }
        "polygon" => {
            let pts: Vec<(Len, Len)> = comma_split(args)
                .into_iter()
                .filter_map(|p| {
                    let l: Vec<Len> = words(p).iter().filter_map(|c| len(c)).collect();
                    (l.len() == 2).then(|| (l[0], l[1]))
                })
                .collect();
            (pts.len() >= 3).then(|| ClipPath::Polygon(pts))
        }
        "path" => args.iter().find_map(|a| if let Cv::T(Token::Str(s)) = a { Some(ClipPath::Path(s.clone())) } else { None }),
        _ => None,
    }
}

fn parse_filters(v: &[Cv], lctx: &LenCtx, current: Color) -> Vec<Filter> {
    let mut out = Vec::new();
    for c in v {
        let Cv::Func(name, args) = c else { continue };
        let w = words(args);
        let amount = |d: f32| w.first().and_then(|c| scale_factor(c).or_else(|| parse_number(c, lctx))).unwrap_or(d);
        // Luminance-preserving matrices of the Filter Effects spec.
        let sat = |s: f32| {
            [
                0.213 + 0.787 * s, 0.715 - 0.715 * s, 0.072 - 0.072 * s, 0.0,
                0.213 - 0.213 * s, 0.715 + 0.285 * s, 0.072 - 0.072 * s, 0.0,
                0.213 - 0.213 * s, 0.715 - 0.715 * s, 0.072 + 0.928 * s, 0.0,
            ]
        };
        let linear = |k: f32, o: f32| [k, 0.0, 0.0, o, 0.0, k, 0.0, o, 0.0, 0.0, k, o];
        out.push(match name.to_ascii_lowercase().as_str() {
            "blur" => Filter::Blur(w.first().and_then(|c| parse_len(c, lctx)).map_or(0.0, |l| l.px.max(0.0))),
            "drop-shadow" => match parse_shadow(&w, lctx, current) {
                Some((l, c, _)) => Filter::DropShadow(c, l[0], l[1], l.get(2).copied().unwrap_or(0.0).max(0.0)),
                None => continue,
            },
            "opacity" => Filter::Opacity(amount(1.0).clamp(0.0, 1.0)),
            "brightness" => Filter::Matrix(linear(amount(1.0).max(0.0), 0.0)),
            "contrast" => {
                let k = amount(1.0).max(0.0);
                Filter::Matrix(linear(k, 0.5 - 0.5 * k))
            }
            "invert" => {
                let k = amount(1.0).clamp(0.0, 1.0);
                Filter::Matrix(linear(1.0 - 2.0 * k, k))
            }
            "saturate" => Filter::Matrix(sat(amount(1.0).max(0.0))),
            "grayscale" => {
                let k = 1.0 - amount(1.0).clamp(0.0, 1.0);
                Filter::Matrix([
                    0.2126 + 0.7874 * k, 0.7152 - 0.7152 * k, 0.0722 - 0.0722 * k, 0.0,
                    0.2126 - 0.2126 * k, 0.7152 + 0.2848 * k, 0.0722 - 0.0722 * k, 0.0,
                    0.2126 - 0.2126 * k, 0.7152 - 0.7152 * k, 0.0722 + 0.9278 * k, 0.0,
                ])
            }
            "sepia" => {
                let k = 1.0 - amount(1.0).clamp(0.0, 1.0);
                Filter::Matrix([
                    0.393 + 0.607 * k, 0.769 - 0.769 * k, 0.189 - 0.189 * k, 0.0,
                    0.349 - 0.349 * k, 0.686 + 0.314 * k, 0.168 - 0.168 * k, 0.0,
                    0.272 - 0.272 * k, 0.534 - 0.534 * k, 0.131 + 0.869 * k, 0.0,
                ])
            }
            "hue-rotate" => Filter::Hue(w.first().and_then(|c| angle_deg(c)).unwrap_or(0.0)),
            _ => continue,
        });
    }
    out
}

struct Applier<'a> {
    parent: &'a ComputedStyle,
    ctx: &'a StyleContext,
    is_root: bool,
}

impl<'a> Applier<'a> {
    fn lctx(&self, s: &ComputedStyle) -> LenCtx {
        LenCtx {
            font_size: s.font_size,
            root_font_size: if self.is_root { s.font_size } else { self.ctx.root_font_size },
            vw: self.ctx.viewport.0,
            vh: self.ctx.viewport.1,
        }
    }

    /// Apply font-size first since em units depend on it.
    /// `pf` is the inherited size, `k` scales the keyword sizes.
    fn font_size(&self, s: &mut ComputedStyle, v: &[Cv], pf: f32, k: f32) {
        let w = words(v);
        let Some(c) = w.first() else { return };
        let lctx = LenCtx {
            font_size: pf,
            root_font_size: if self.is_root { 16.0 } else { self.ctx.root_font_size },
            vw: self.ctx.viewport.0,
            vh: self.ctx.viewport.1,
        };
        let size = match c.ident().map(|s| s.to_ascii_lowercase()).as_deref() {
            Some("xx-small") => 9.0 * k,
            Some("x-small") => 10.0 * k,
            Some("small") => 13.0 * k,
            Some("medium") => 16.0 * k,
            Some("large") => 18.0 * k,
            Some("x-large") => 24.0 * k,
            Some("xx-large") => 32.0 * k,
            Some("xxx-large") => 48.0 * k,
            Some("smaller") => pf / 1.2,
            Some("larger") => pf * 1.2,
            Some("inherit") | Some("unset") => pf,
            Some("initial") => 16.0 * k,
            _ => match parse_len(c, &lctx) {
                Some(l) => l.resolve(pf),
                None => return,
            },
        };
        s.font_size = size.clamp(0.0, 2000.0);
    }

    fn apply(&self, s: &mut ComputedStyle, name: &str, v: &[Cv]) {
        let w = words(v);
        let Some(first) = w.first().copied() else { return };
        let ident = first.ident().map(|s| s.to_ascii_lowercase());
        let id = ident.as_deref().unwrap_or("");
        let lctx = self.lctx(s);
        let p = self.parent;

        // Global keywords.
        if matches!(id, "inherit" | "initial" | "unset" | "revert" | "revert-layer") {
            let d = ComputedStyle::default();
            let inherit = id == "inherit" || (matches!(id, "unset" | "revert" | "revert-layer") && is_inherited(name));
            let src = if inherit { p } else { &d };
            copy_property(s, src, name);
            return;
        }

        let len = |c: &Cv| parse_len(c, &lctx);
        let len_auto = |c: &Cv| -> Option<Option<Len>> {
            match c.ident().map(|s| s.to_ascii_lowercase()).as_deref() {
                Some("auto") | Some("none") | Some("max-content") | Some("min-content")
                | Some("fit-content") | Some("-webkit-fill-available") | Some("stretch") | Some("-moz-available") => Some(None),
                _ => len(c).map(Some),
            }
        };
        let side = |n: &str| -> usize {
            if n.contains("top") {
                0
            } else if n.contains("right") {
                1
            } else if n.contains("bottom") {
                2
            } else {
                3
            }
        };

        match name {
            "display" => {
                let d = match (id, w.get(1).and_then(|c| c.ident()).map(|s| s.to_ascii_lowercase()).as_deref()) {
                    ("none", _) => Display::None,
                    ("contents", _) => Display::Contents,
                    ("block", Some("flex")) | ("flex", _) | ("-webkit-flex", _) | ("-webkit-box", _) | ("-ms-flexbox", _) => Display::Flex,
                    ("inline", Some("flex")) | ("inline-flex", _) | ("-webkit-inline-flex", _) | ("-webkit-inline-box", _) => Display::InlineFlex,
                    ("block", Some("grid")) | ("grid", _) | ("-ms-grid", _) => Display::Grid,
                    ("inline", Some("grid")) | ("inline-grid", _) => Display::InlineGrid,
                    ("inline", Some("flow-root")) | ("inline-block", _) => Display::InlineBlock,
                    ("block", _) | ("flow-root", _) | ("flow", _) | ("run-in", _) => Display::Block,
                    ("inline", _) | ("ruby", _) | ("ruby-text", _) | ("ruby-base", _) => Display::Inline,
                    ("list-item", _) => Display::ListItem,
                    ("table", _) => Display::Table,
                    ("inline-table", _) => Display::InlineTable,
                    ("table-row-group", _) => Display::TableRowGroup,
                    ("table-header-group", _) => Display::TableHeaderGroup,
                    ("table-footer-group", _) => Display::TableFooterGroup,
                    ("table-row", _) => Display::TableRow,
                    ("table-cell", _) => Display::TableCell,
                    ("table-caption", _) => Display::TableCaption,
                    ("table-column", _) => Display::TableColumn,
                    ("table-column-group", _) => Display::TableColumnGroup,
                    _ => return,
                };
                s.display = d;
                s.webkit_box = matches!(id, "-webkit-box" | "-webkit-inline-box");
            }
            "position" => {
                s.position = match id {
                    "static" => Position::Static,
                    "relative" => Position::Relative,
                    "absolute" => Position::Absolute,
                    "fixed" => Position::Fixed,
                    "sticky" | "-webkit-sticky" => Position::Sticky,
                    _ => return,
                }
            }
            "float" => {
                s.float = match id {
                    "left" | "inline-start" => Float::Left,
                    "right" | "inline-end" => Float::Right,
                    "none" => Float::None,
                    _ => return,
                }
            }
            "clear" => s.clear = id != "none",
            "top" | "right" | "bottom" | "left" => {
                if let Some(l) = len_auto(first) {
                    s.inset[side(name)] = l;
                }
            }
            "rotate" => {
                s.rotate_prop = if id == "none" { 0.0 } else { v.iter().find_map(angle_deg).unwrap_or(0.0) };
            }
            "scale" => {
                let n: Vec<f32> = v.iter().filter_map(scale_factor).collect();
                s.scale_prop = if id == "none" || n.is_empty() { (1.0, 1.0) } else { (n[0], *n.get(1).unwrap_or(&n[0])) };
            }
            "transform-origin" | "-webkit-transform-origin" => {
                let parts: Vec<&Cv> = v.iter().filter(|c| !c.is_ws()).collect();
                let mut o = (Len { px: 0.0, pct: 50.0 }, Len { px: 0.0, pct: 50.0 });
                let pct = |p: f32| Len { px: 0.0, pct: p };
                for (k, c) in parts.iter().take(2).enumerate() {
                    match c.ident().map(|i| i.to_ascii_lowercase()).as_deref() {
                        Some("left") => o.0 = pct(0.0),
                        Some("right") => o.0 = pct(100.0),
                        Some("top") => o.1 = pct(0.0),
                        Some("bottom") => o.1 = pct(100.0),
                        Some("center") => {}
                        _ => {
                            if let Some(l) = len(c) {
                                if k == 0 {
                                    o.0 = l;
                                } else {
                                    o.1 = l;
                                }
                            }
                        }
                    }
                }
                s.transform_origin = o;
            }
            "translate" => {
                let l: Vec<Len> = w.iter().filter_map(|c| len(c)).collect();
                s.translate_prop = if id == "none" { None } else { l.first().map(|x| (*x, l.get(1).copied().unwrap_or(Len::ZERO))) };
            }
            "transform" | "-webkit-transform" => {
                let mut fns = Vec::new();
                for c in v {
                    let Cv::Func(f, args) = c else { continue };
                    let aw: Vec<&Cv> = args.iter().filter(|c| !c.is_ws() && !matches!(c, Cv::T(Token::Comma))).collect();
                    let num = |k: usize| aw.get(k).and_then(|c| scale_factor(c).or_else(|| parse_number(c, &lctx)));
                    let ang = |k: usize| aw.get(k).and_then(|c| angle_deg(c)).unwrap_or(0.0);
                    let lens = |k: usize| aw.get(k).and_then(|c| len(c)).unwrap_or(Len::ZERO);
                    let one = |k: usize| num(k).unwrap_or(1.0);
                    let all = |n: usize| -> Option<Vec<f32>> { (0..n).map(num).collect() };
                    fns.push(match f.to_ascii_lowercase().as_str() {
                        "translate" | "translate3d" => TransformFn::Translate(lens(0), lens(1)),
                        "translatex" => TransformFn::Translate(lens(0), Len::ZERO),
                        "translatey" => TransformFn::Translate(Len::ZERO, lens(0)),
                        "translatez" => TransformFn::Translate(Len::ZERO, Len::ZERO),
                        "rotate" | "rotatez" => TransformFn::Rotate(ang(0)),
                        "rotatex" => TransformFn::RotateX(ang(0)),
                        "rotatey" => TransformFn::RotateY(ang(0)),
                        "rotate3d" => match (num(0).unwrap_or(0.0), num(1).unwrap_or(0.0), num(2).unwrap_or(0.0)) {
                            (x, y, z) if z.abs() >= x.abs().max(y.abs()) => TransformFn::Rotate(ang(3) * z.signum()),
                            (x, y, _) if x.abs() > y.abs() => TransformFn::RotateX(ang(3)),
                            _ => TransformFn::RotateY(ang(3)),
                        },
                        "scale" => TransformFn::Scale(one(0), num(1).unwrap_or(one(0))),
                        "scale3d" => TransformFn::Scale(one(0), one(1)),
                        "scalex" => TransformFn::Scale(one(0), 1.0),
                        "scaley" => TransformFn::Scale(1.0, one(0)),
                        "skew" => TransformFn::Skew(ang(0), ang(1)),
                        "skewx" => TransformFn::Skew(ang(0), 0.0),
                        "skewy" => TransformFn::Skew(0.0, ang(0)),
                        "matrix" => match all(6) {
                            Some(p) => TransformFn::Matrix([p[0], p[1], p[2], p[3], p[4], p[5]]),
                            None => continue,
                        },
                        "matrix3d" => match all(16) {
                            Some(p) => TransformFn::Matrix([p[0], p[1], p[4], p[5], p[12], p[13]]),
                            None => continue,
                        },
                        _ => continue,
                    });
                }
                s.set_transform(fns);
            }
            "z-index" => {
                s.z_index = match first {
                    Cv::T(Token::Number(n)) => Some(*n as i32),
                    _ => None,
                }
            }
            "box-sizing" => s.box_sizing_border = id == "border-box",
            "width" => {
                if let Some(l) = len_auto(first) {
                    s.width = l;
                    s.width_kw = match id {
                        "fit-content" | "-moz-fit-content" => 1,
                        "max-content" | "-moz-max-content" => 2,
                        "min-content" | "-moz-min-content" => 3,
                        _ => 0,
                    };
                    s.width_fit = s.width_kw != 0;
                }
            }
            "height" => {
                if let Some(l) = len_auto(first) {
                    s.height = l;
                    s.height_fit = matches!(id, "fit-content" | "max-content" | "min-content" | "-moz-fit-content");
                }
            }
            "min-width" => {
                if let Some(l) = len_auto(first) {
                    s.min_width_auto = l.is_none();
                    s.min_width = l.unwrap_or(Len::ZERO);
                }
            }
            "min-height" => {
                if let Some(l) = len_auto(first) {
                    s.min_height = l.unwrap_or(Len::ZERO);
                }
            }
            "max-width" => {
                if let Some(l) = len_auto(first) {
                    s.max_width = l;
                }
            }
            "max-height" => {
                if let Some(l) = len_auto(first) {
                    s.max_height = l;
                }
            }
            "aspect-ratio" => {
                let nums: Vec<f32> = w.iter().filter_map(|c| parse_number(c, &lctx)).collect();
                s.aspect_ratio = match nums.as_slice() {
                    [a, b] if *b > 0.0 => Some(a / b),
                    [a] if *a > 0.0 => Some(*a),
                    _ => None,
                };
            }
            "margin-top" | "margin-right" | "margin-bottom" | "margin-left" => {
                if id == "auto" {
                    s.margin[side(name)] = None;
                } else if let Some(l) = len(first) {
                    s.margin[side(name)] = Some(l);
                }
            }
            "padding-top" | "padding-right" | "padding-bottom" | "padding-left" => {
                if let Some(l) = len(first) {
                    s.padding[side(name)] = Len { px: l.px.max(0.0), pct: l.pct.max(0.0) };
                }
            }
            "border-top-width" | "border-right-width" | "border-bottom-width" | "border-left-width" => {
                let px = match id {
                    "thin" => 1.0,
                    "medium" => 3.0,
                    "thick" => 5.0,
                    _ => match len(first) {
                        Some(l) => l.px,
                        None => return,
                    },
                };
                let px = if px > 0.0 && px < 1.0 { 1.0 } else { px };
                s.border_width[side(name)] = px.max(0.0);
            }
            "border-top-style" | "border-right-style" | "border-bottom-style" | "border-left-style" => {
                if let Some(bs) = parse_border_style(id) {
                    s.border_style[side(name)] = bs;
                }
            }
            "border-top-color" | "border-right-color" | "border-bottom-color" | "border-left-color" => {
                if let Some(c) = parse_color(first) {
                    s.border_color[side(name)] = c;
                }
            }
            "border-top-left-radius" | "border-top-right-radius" | "border-bottom-right-radius" | "border-bottom-left-radius" => {
                if let Some(l) = len(first) {
                    let y = w.get(1).and_then(|c| len(c)).unwrap_or(l);
                    let i = match name {
                        "border-top-left-radius" => 0,
                        "border-top-right-radius" => 1,
                        "border-bottom-right-radius" => 2,
                        _ => 3,
                    };
                    s.border_radius[i] = l;
                    s.border_radius_y[i] = y;
                }
            }
            "color" => {
                if let Some(c) = parse_color(first) {
                    s.color = c.unwrap_or(p.color);
                }
            }
            "background-color" => {
                if let Some(c) = parse_color(first) {
                    s.background_color = c.unwrap_or(s.color);
                }
            }
            "background-image" => {
                s.background_image = comma_split(v)
                    .into_iter()
                    .map(|layer| match words(layer).first() {
                        Some(c) => {
                            if let Some(u) = url_of(c) {
                                BackgroundImage::Url(u)
                            } else if let Cv::Func(f, args) = c {
                                parse_gradient(f, args, s.color, &self.lctx(s)).unwrap_or(BackgroundImage::None)
                            } else {
                                BackgroundImage::None
                            }
                        }
                        None => BackgroundImage::None,
                    })
                    .collect();
                if s.background_image.iter().all(|b| *b == BackgroundImage::None) {
                    s.background_image.clear();
                }
            }
            "background-repeat" => {
                s.background_repeat = comma_split(v)
                    .into_iter()
                    .map(|layer| {
                        let lw = words(layer);
                        let ids: Vec<String> = lw.iter().filter_map(|c| c.ident()).map(|i| i.to_ascii_lowercase()).collect();
                        match ids.iter().map(String::as_str).collect::<Vec<_>>().as_slice() {
                            ["repeat-x"] | ["repeat", "no-repeat"] => BackgroundRepeat::RepeatX,
                            ["repeat-y"] | ["no-repeat", "repeat"] => BackgroundRepeat::RepeatY,
                            ["no-repeat"] | ["no-repeat", "no-repeat"] => BackgroundRepeat::NoRepeat,
                            _ => BackgroundRepeat::Repeat,
                        }
                    })
                    .collect();
            }
            "background-size" => {
                s.background_size = comma_split(v)
                    .into_iter()
                    .map(|layer| {
                        let lw = words(layer);
                        let Some(f) = lw.first().copied() else { return BackgroundSize::Auto };
                        match f.ident().map(|i| i.to_ascii_lowercase()).as_deref() {
                            Some("cover") => BackgroundSize::Cover,
                            Some("contain") => BackgroundSize::Contain,
                            _ => {
                                let a = len_auto(f).flatten();
                                let b = lw.get(1).and_then(|c| len_auto(c)).flatten();
                                if a.is_none() && b.is_none() {
                                    BackgroundSize::Auto
                                } else {
                                    BackgroundSize::Explicit(a, b)
                                }
                            }
                        }
                    })
                    .collect();
            }
            "background-position" => {
                s.background_position = comma_split(v).into_iter().map(|layer| parse_position(&words(layer), &lctx)).collect();
            }
            "background-position-x" | "background-position-y" => {
                let l = parse_position(&w[..1], &lctx);
                for p in &mut s.background_position {
                    if name.ends_with('x') {
                        p.0 = l.0;
                    } else {
                        p.1 = if first.ident().is_some() { l.1 } else { l.0 };
                    }
                }
            }
            "background-clip" | "-webkit-background-clip" | "background-origin" | "-webkit-background-origin" | "mask-clip" | "-webkit-mask-clip" => {
                let list: Vec<BgBox> = comma_split(v)
                    .into_iter()
                    .filter_map(|l| {
                        let l = words(l);
                        Some(match l.first()?.ident()?.to_ascii_lowercase().as_str() {
                            "padding-box" | "padding" => BgBox::Padding,
                            "content-box" | "content" => BgBox::Content,
                            "text" => BgBox::Text,
                            _ => BgBox::Border,
                        })
                    })
                    .collect();
                if !list.is_empty() {
                    match name {
                        n if n.contains("origin") => s.background_origin = list,
                        n if n.contains("mask") => s.mask_clip = list,
                        _ => s.background_clip = list,
                    }
                }
            }
            "mask-composite" | "-webkit-mask-composite" => s.mask_exclude = matches!(id, "exclude" | "xor"),
            "clip" => s.clip_rect = w.iter().find_map(|c| match c {
                Cv::Func(n, args) if n.eq_ignore_ascii_case("rect") => {
                    let e: Vec<Option<Len>> = args.iter().filter(|c| !matches!(c, Cv::T(Token::Comma) | Cv::T(Token::Whitespace))).map(|c| parse_len(c, &lctx)).collect();
                    <[Option<Len>; 4]>::try_from(e).ok().map(|e| Arc::new(ClipPath::Rect(e)))
                }
                _ => None,
            }),
            "clip-path" | "-webkit-clip-path" => s.clip_path = w.iter().find_map(|c| parse_clip_path(c, &lctx)).map(Arc::new),
            n if n.starts_with("animation-") || n.starts_with("transition-") => {
                let mut a = s.anim.as_deref().cloned().unwrap_or_default();
                if a.set(n, v) {
                    s.anim = (a != Default::default()).then(|| Arc::new(a));
                }
            }
            _ if svg_prop(name).is_some() => {
                let prop = svg_prop(name).unwrap();
                if matches!(id, "inherit" | "unset" | "currentcolor") && prop != "fill" && prop != "stroke" {
                    return;
                }
                let value = if id.eq_ignore_ascii_case("currentcolor") {
                    // Resolved when drawn: `color` may still change.
                    "currentColor".to_owned()
                } else if matches!(id, "inherit" | "unset" | "revert" | "revert-layer") {
                    return;
                } else if let Some(Some(c)) = parse_color(first).filter(|_| prop.ends_with("color") || prop == "fill" || prop == "stroke") {
                    format!("rgba({},{},{},{:.3})", c.r, c.g, c.b, c.a as f32 / 255.0)
                } else if let Some(l) = len(first).filter(|l| !l.has_pct() && w.len() == 1) {
                    format!("{}", l.px)
                } else if let Some(n) = parse_number(first, &lctx).filter(|_| w.len() == 1) {
                    format!("{n}")
                } else {
                    v.iter().map(|c| c.to_string()).collect::<String>().trim().to_owned()
                };
                let own = std::mem::replace(&mut s.svg_own, true);
                let list = Arc::make_mut(&mut s.svg_props);
                if !own {
                    list.iter_mut().for_each(|p| p.2 = false);
                }
                list.retain(|p| p.0 != prop);
                list.push((prop, value, true));
            }
            "isolation" => s.isolate = id == "isolate",
            "container-type" | "contain" | "container" => {
                // `container: name / type`
                let from = if name == "container" { w.iter().position(|c| matches!(c, Cv::T(Token::Delim('/')))).map_or(w.len(), |i| i + 1) } else { 0 };
                s.contain_inline = w[from..].iter().filter_map(|c| c.ident()).any(|i| matches!(i.to_ascii_lowercase().as_str(), "inline-size" | "size" | "strict"));
            }
            "filter" | "-webkit-filter" => {
                let f = parse_filters(v, &lctx, s.color);
                s.filter = (!f.is_empty()).then(|| Arc::new(f));
            }
            "object-position" => s.object_position = parse_position(&w, &lctx),
            "text-shadow" => {
                let l: Vec<(Color, f32, f32, f32)> = comma_split(v)
                    .into_iter()
                    .filter_map(|l| parse_shadow(&words(l), &lctx, s.color))
                    .map(|(l, c, _)| (c, l[0], l[1], l.get(2).copied().unwrap_or(0.0).max(0.0)))
                    .collect();
                s.text_shadow = (!l.is_empty()).then(|| Arc::new(l));
            }
            "-webkit-text-fill-color" => {
                if let Some(c) = parse_color(first) {
                    s.text_fill = c;
                }
            }
            "opacity" => {
                let o = match first {
                    Cv::T(Token::Percentage(p)) => p / 100.0,
                    c => parse_number(c, &lctx).unwrap_or(1.0),
                };
                s.opacity = o.clamp(0.0, 1.0);
            }
            "visibility" => s.visibility_hidden = matches!(id, "hidden" | "collapse"),
            "pointer-events" => s.pointer_events_none = id == "none",
            "resize" => s.resize_none = id == "none",
            "overflow-x" | "overflow-y" => {
                let o = match id {
                    "hidden" | "clip" => Overflow::Hidden,
                    "scroll" | "auto" | "overlay" => Overflow::Scroll,
                    _ => Overflow::Visible,
                };
                if name == "overflow-x" {
                    s.overflow_x = o;
                } else {
                    s.overflow_y = o;
                }
                s.overflow = combine_overflow(s.overflow_x, s.overflow_y);
            }
            "font-size" => {}
            "font-family" => {
                let fams: Vec<String> = comma_split(v)
                    .into_iter()
                    .filter_map(|part| {
                        let w = words(part);
                        match w.first() {
                            Some(Cv::T(Token::Str(s))) => Some(s.clone()),
                            Some(Cv::T(Token::Ident(_))) => Some(
                                w.iter().filter_map(|c| c.ident()).collect::<Vec<_>>().join(" "),
                            ),
                            _ => None,
                        }
                    })
                    .collect();
                if !fams.is_empty() {
                    s.font_family = Arc::new(fams);
                }
            }
            "font-variation-settings" => {
                let v: Vec<crate::font::Variation> = comma_split(v)
                    .into_iter()
                    .filter_map(|l| match words(l).as_slice() {
                        [Cv::T(Token::Str(t)), n, ..] => Some((<[u8; 4]>::try_from(t.as_bytes()).ok()?, parse_number(n, &lctx)?)),
                        _ => None,
                    })
                    .collect();
                s.font_variations = if v.is_empty() { 0 } else { crate::font::intern_variations(v) };
            }
            "font-feature-settings" => {
                let v: Vec<crate::font::Variation> = comma_split(v)
                    .into_iter()
                    .filter_map(|l| {
                        let w = words(l);
                        let Some(Cv::T(Token::Str(t))) = w.first() else { return None };
                        let on = match w.get(1) {
                            None => 1.0,
                            Some(c) => match c.ident() {
                                Some("on") => 1.0,
                                Some("off") => 0.0,
                                _ => parse_number(c, &lctx)?,
                            },
                        };
                        Some((<[u8; 4]>::try_from(t.as_bytes()).ok()?, on))
                    })
                    .collect();
                s.font_features = if v.is_empty() { 0 } else { crate::font::intern_variations(v) };
            }
            "font-optical-sizing" => s.optical_sizing = id != "none",
            "font-weight" => {
                s.font_weight = match id {
                    "normal" => 400,
                    "bold" => 700,
                    "bolder" => if p.font_weight < 400 { 400 } else if p.font_weight < 600 { 700 } else { 900 },
                    "lighter" => if p.font_weight < 600 { 100 } else { 400 },
                    _ => match parse_number(first, &lctx) {
                        Some(n) => n.clamp(1.0, 1000.0) as u16,
                        None => return,
                    },
                }
            }
            "font-style" => s.font_italic = matches!(id, "italic" | "oblique"),
            "line-height" => {
                s.line_height = match first {
                    Cv::T(Token::Ident(i)) if i.eq_ignore_ascii_case("normal") => LineHeight::Normal,
                    Cv::T(Token::Number(n)) => LineHeight::Number(*n),
                    Cv::T(Token::Percentage(pc)) => LineHeight::Px(pc / 100.0 * s.font_size),
                    c => match parse_number(c, &lctx) {
                        Some(n) => LineHeight::Number(n),
                        None => match len(c) {
                            Some(l) => LineHeight::Px(l.resolve(s.font_size)),
                            None => return,
                        },
                    },
                }
            }
            "text-align" => {
                let cb = matches!(id, "-webkit-center" | "-moz-center");
                s.text_align = match id {
                    "start" => TextAlign::Start,
                    "end" => TextAlign::End,
                    "left" | "-webkit-left" => TextAlign::Left,
                    "right" | "-webkit-right" => TextAlign::Right,
                    "center" | "-webkit-center" | "-moz-center" => TextAlign::Center,
                    "justify" => TextAlign::Justify,
                    _ => return,
                };
                s.center_blocks = cb;
            }
            "direction" => match id {
                "rtl" => s.rtl = true,
                "ltr" => s.rtl = false,
                _ => {}
            },
            "text-indent" => {
                if let Some(l) = len(first) {
                    s.text_indent = l;
                }
            }
            "text-decoration-line" => {
                let mut d = TextDecoration::default();
                for c in &w {
                    match c.ident().map(|s| s.to_ascii_lowercase()).as_deref() {
                        Some("underline") => d.underline = true,
                        Some("overline") => d.overline = true,
                        Some("line-through") => d.line_through = true,
                        _ => {}
                    }
                }
                for c in &w {
                    if let Some(Some(col)) = parse_color(c) {
                        if c.ident().map_or(true, |i| !matches!(i, "underline" | "overline" | "none")) {
                            s.text_decoration_color = Some(col);
                        }
                    }
                }
                s.text_decoration = d;
            }
            "text-decoration-color" => {
                if let Some(c) = parse_color(first) {
                    s.text_decoration_color = c;
                }
            }
            "text-transform" => {
                s.text_transform = match id {
                    "uppercase" => TextTransform::Uppercase,
                    "lowercase" => TextTransform::Lowercase,
                    "capitalize" => TextTransform::Capitalize,
                    _ => TextTransform::None,
                }
            }
            "letter-spacing" => s.letter_spacing = if id == "normal" { 0.0 } else { len(first).map_or(0.0, |l| l.px) },
            "word-spacing" => s.word_spacing = if id == "normal" { 0.0 } else { len(first).map_or(0.0, |l| l.px) },
            "white-space" => {
                s.white_space = match id {
                    "normal" | "collapse" => WhiteSpace::Normal,
                    "pre" | "preserve" => WhiteSpace::Pre,
                    "nowrap" => WhiteSpace::NoWrap,
                    "pre-wrap" | "break-spaces" => WhiteSpace::PreWrap,
                    "pre-line" | "preserve-breaks" => WhiteSpace::PreLine,
                    _ => return,
                }
            }
            "word-break" => {
                s.break_all = id == "break-all";
                s.wrap_anywhere = id == "break-word" || (s.wrap_anywhere && id != "normal" && id != "keep-all");
            }
            "overflow-wrap" | "word-wrap" => s.wrap_anywhere = matches!(id, "anywhere" | "break-word"),
            "text-wrap" | "text-wrap-mode" | "text-wrap-style" => {
                if name != "text-wrap-mode" {
                    s.text_balance = w.iter().any(|c| c.ident() == Some("balance"));
                }
                if id == "nowrap" {
                    s.white_space = WhiteSpace::NoWrap;
                }
            }
            "vertical-align" => {
                s.vertical_align = match id {
                    "top" => VerticalAlign::Top,
                    "middle" => VerticalAlign::Middle,
                    "bottom" => VerticalAlign::Bottom,
                    "text-top" => VerticalAlign::TextTop,
                    "text-bottom" => VerticalAlign::TextBottom,
                    "sub" => VerticalAlign::Sub,
                    "super" => VerticalAlign::Super,
                    "baseline" => VerticalAlign::Baseline,
                    _ => {
                        let lctx = self.lctx(s);
                        match crate::values::parse_len(first, &lctx) {
                            Some(l) => {
                                let lh = match s.line_height {
                                    LineHeight::Px(p) => p,
                                    LineHeight::Number(n) => n * s.font_size,
                                    _ => s.font_size * 1.2,
                                };
                                VerticalAlign::Length(((l.px + l.pct / 100.0 * lh) * 64.0).round() as i32)
                            }
                            None => return,
                        }
                    }
                }
            }
            "list-style-type" => {
                if let Cv::T(Token::Str(_)) = first {
                    s.list_style = ListStyle::None;
                } else if let Some(l) = parse_list_style(id) {
                    s.list_style = l;
                }
            }
            "list-style-position" => s.list_style_inside = id == "inside",
            "list-style-image" => s.list_style_image = url_of(first),
            "flex-direction" | "-webkit-flex-direction" => {
                s.flex_direction = match id {
                    "row" => FlexDirection::Row,
                    "row-reverse" => FlexDirection::RowReverse,
                    "column" => FlexDirection::Column,
                    "column-reverse" => FlexDirection::ColumnReverse,
                    _ => return,
                }
            }
            "-webkit-line-clamp" => {
                s.line_clamp = match first {
                    Cv::T(Token::Number(n)) if *n >= 1.0 => *n as u32,
                    _ if id == "none" => 0,
                    _ => return,
                }
            }
            "-webkit-box-orient" => {
                s.box_vertical = matches!(id, "vertical" | "block-axis");
                s.flex_direction = if id == "vertical" { FlexDirection::Column } else { FlexDirection::Row }
            }
            "flex-wrap" => s.flex_wrap = matches!(id, "wrap" | "wrap-reverse"),
            "justify-content" | "-webkit-box-pack" => {
                if let Some(a) = parse_align(id) {
                    s.justify_content_normal = a == Align::Auto || a == Align::Stretch;
                    s.justify_content = if s.justify_content_normal { Align::Start } else { a };
                }
            }
            "align-items" | "-webkit-box-align" => {
                if let Some(a) = parse_align(id) {
                    s.align_items = if a == Align::Auto { Align::Stretch } else { a };
                }
            }
            "align-self" => {
                if let Some(a) = parse_align(id) {
                    s.align_self = a;
                }
            }
            "align-content" => {
                if let Some(a) = parse_align(id) {
                    s.align_content = a;
                }
            }
            "flex-grow" => {
                if let Some(n) = parse_number(first, &lctx) {
                    s.flex_grow = n.max(0.0);
                }
            }
            "flex-shrink" => {
                if let Some(n) = parse_number(first, &lctx) {
                    s.flex_shrink = n.max(0.0);
                }
            }
            "flex-basis" => {
                if id == "content" {
                    s.flex_basis = None;
                } else if let Some(l) = len_auto(first) {
                    s.flex_basis = l;
                }
            }
            "order" => {
                if let Cv::T(Token::Number(n)) = first {
                    s.order = *n as i32;
                }
            }
            "row-gap" => {
                if let Some(l) = len(first) {
                    s.row_gap = l;
                }
            }
            "column-gap" => {
                if let Some(l) = len(first) {
                    s.column_gap = l;
                }
            }
            "border-spacing" => {
                if let Some(l) = len(first) {
                    s.border_spacing = l.px;
                }
            }
            "border-collapse" => s.border_collapse = id == "collapse",
            "table-layout" => s.table_fixed = id == "fixed",
            "content" => {
                if matches!(id, "none" | "normal") {
                    s.content = None;
                    return;
                }
                let mut items = Vec::new();
                for c in &w {
                    match c {
                        Cv::T(Token::Str(t)) => items.push(ContentItem::Text(t.clone())),
                        Cv::T(Token::Ident(i)) => match i.to_ascii_lowercase().as_str() {
                            "open-quote" => items.push(ContentItem::OpenQuote),
                            "close-quote" => items.push(ContentItem::CloseQuote),
                            _ => {}
                        },
                        Cv::Func(f, args) if f == "attr" => {
                            if let Some(n) = words(args).first().and_then(|c| c.ident()) {
                                items.push(ContentItem::Attr(n.to_ascii_lowercase()));
                            }
                        }
                        Cv::Func(f, _) if f == "counter" || f == "counters" => items.push(ContentItem::Counter),
                        Cv::T(Token::Delim('/')) => break, // alt text follows
                        c => {
                            if let Some(u) = url_of(c) {
                                items.push(ContentItem::Url(u));
                            }
                        }
                    }
                }
                s.content = Some(items);
            }
            // Masks reuse the background parsers on a scratch style.
            "mask-image" | "-webkit-mask-image" => {
                let mut t = ComputedStyle::default();
                self.apply(&mut t, "background-image", v);
                s.mask_image = t.background_image.first().and_then(|b| if let BackgroundImage::Url(u) = b { Some(u.clone()) } else { None });
                s.mask_gradient = t.background_image.first().filter(|b| matches!(b, BackgroundImage::Gradient { .. })).cloned();
                s.masked = s.mask_image.is_some() || s.mask_gradient.is_some();
            }
            "mask-size" | "-webkit-mask-size" => {
                let mut t = ComputedStyle::default();
                self.apply(&mut t, "background-size", v);
                s.mask_size = t.background_size.first().copied().unwrap_or(BackgroundSize::Auto);
            }
            "mask-position" | "-webkit-mask-position" => {
                let mut t = ComputedStyle::default();
                self.apply(&mut t, "background-position", v);
                s.mask_position = t.background_position.first().copied().unwrap_or((Len::ZERO, Len::ZERO));
            }
            "mask-repeat" | "-webkit-mask-repeat" => {
                let mut t = ComputedStyle::default();
                self.apply(&mut t, "background-repeat", v);
                s.mask_repeat = t.background_repeat.first().copied().unwrap_or(BackgroundRepeat::Repeat);
            }
            "cursor" => s.cursor_pointer = id == "pointer",
            "appearance" | "-webkit-appearance" | "-moz-appearance" => s.appearance_none = id == "none",
            "user-select" | "-webkit-user-select" | "-moz-user-select" => s.user_select_none = id == "none",
            "accent-color" => {
                if id == "auto" {
                    s.accent_color = None;
                } else if let Some(c) = parse_color(first) {
                    s.accent_color = Some(c);
                }
            }
            "outline-width" => {
                s.outline_width = match id {
                    "thin" => 1.0,
                    "medium" => 3.0,
                    "thick" => 5.0,
                    _ => match len(first) {
                        Some(l) => l.px.max(0.0),
                        None => return,
                    },
                };
            }
            "outline-style" => {
                if id == "auto" {
                    s.outline_auto = true;
                    s.outline_style = BorderStyle::Solid;
                } else if let Some(bs) = parse_border_style(id) {
                    s.outline_auto = false;
                    s.outline_style = bs;
                }
            }
            "outline-color" => {
                if id == "invert" {
                    s.outline_color = None;
                } else if let Some(c) = parse_color(first) {
                    s.outline_color = c;
                }
            }
            "outline-offset" => {
                if let Some(l) = len(first) {
                    s.outline_offset = l.px;
                }
            }
            "text-overflow" => s.text_overflow_ellipsis = id == "ellipsis",
            "object-fit" => {
                s.object_fit_cover = id == "cover";
                s.object_fit_contain = id == "contain";
            }
            "box-shadow" | "-webkit-box-shadow" => {
                s.box_shadow = comma_split(v)
                    .into_iter()
                    .filter_map(|l| parse_shadow(&words(l), &lctx, s.color))
                    .map(|(l, color, inset)| BoxShadow { color, x: l[0], y: l[1], blur: l.get(2).copied().unwrap_or(0.0).max(0.0), spread: l.get(3).copied().unwrap_or(0.0), inset })
                    .filter(|b| !b.color.is_transparent())
                    .collect();
            }
            "grid-template-columns" | "grid-template-rows" => {
                let tl = crate::grid::parse_track_list(v, &|c| parse_len(c, &lctx));
                let g = Arc::make_mut(s.grid.get_or_insert_with(Default::default));
                if name == "grid-template-columns" { g.columns = tl } else { g.rows = tl }
            }
            "grid-template-areas" => {
                let a = crate::grid::parse_areas(v);
                Arc::make_mut(s.grid.get_or_insert_with(Default::default)).areas = a;
            }
            "grid-auto-columns" | "grid-auto-rows" => {
                let t = crate::grid::parse_auto_tracks(v, &|c| parse_len(c, &lctx)).unwrap_or_default();
                let g = Arc::make_mut(s.grid.get_or_insert_with(Default::default));
                if name == "grid-auto-columns" { g.auto_columns = t } else { g.auto_rows = t }
            }
            "grid-auto-flow" => {
                let ids: Vec<String> = w.iter().filter_map(|c| c.ident()).map(|i| i.to_ascii_lowercase()).collect();
                let g = Arc::make_mut(s.grid.get_or_insert_with(Default::default));
                g.flow_column = ids.iter().any(|i| i == "column");
                g.dense = ids.iter().any(|i| i == "dense");
            }
            "grid-row-start" | "grid-row-end" | "grid-column-start" | "grid-column-end" => {
                let l = crate::grid::parse_line(v);
                let p = Arc::make_mut(s.grid_place.get_or_insert_with(Default::default));
                match name {
                    "grid-row-start" => p.row.0 = l,
                    "grid-row-end" => p.row.1 = l,
                    "grid-column-start" => p.col.0 = l,
                    _ => p.col.1 = l,
                }
            }
            "justify-items" => {
                // `legacy` and friends: the alignment keyword in them.
                if let Some(a) = w.iter().filter_map(|c| c.ident()).find_map(|i| parse_align(&i.to_ascii_lowercase()).filter(|_| i != "legacy")) {
                    s.justify_items = a;
                }
            }
            "justify-self" => {
                if let Some(a) = parse_align(id) {
                    s.justify_self = a;
                }
            }
            _ => {}
        }
    }
}

fn is_inherited(name: &str) -> bool {
    matches!(
        name,
        "color" | "font-family" | "font-size" | "font-weight" | "font-style" | "font-variation-settings" | "font-feature-settings" | "font-optical-sizing"
            | "text-wrap" | "text-wrap-style" | "line-height" | "text-align" | "direction"
            | "text-indent" | "text-transform" | "letter-spacing" | "word-spacing" | "white-space"
            | "word-break" | "overflow-wrap" | "word-wrap"
            | "list-style-type" | "list-style-position" | "list-style-image" | "visibility" | "pointer-events"
            | "border-spacing" | "border-collapse" | "cursor" | "text-decoration-line" | "text-shadow" | "-webkit-text-fill-color"
            | "user-select" | "-webkit-user-select" | "-moz-user-select" | "accent-color"
    )
}

/// Properties that only matter to drawing SVG.
fn svg_prop(name: &str) -> Option<&'static str> {
    const PROPS: &[&str] = &[
        "fill", "stroke", "stroke-width", "stroke-linecap", "stroke-linejoin", "stroke-dasharray", "stroke-dashoffset",
        "stroke-miterlimit", "fill-opacity", "stroke-opacity", "fill-rule", "clip-rule", "paint-order", "stop-color", "stop-opacity",
    ];
    PROPS.iter().find(|p| **p == name).copied()
}

pub(crate) fn copy_property(s: &mut ComputedStyle, src: &ComputedStyle, name: &str) {
    let side = |n: &str| -> usize {
        if n.contains("top") { 0 } else if n.contains("right") { 1 } else if n.contains("bottom") { 2 } else { 3 }
    };
    match name {
        "grid-template-columns" | "grid-template-rows" | "grid-template-areas" | "grid-auto-columns" | "grid-auto-rows" | "grid-auto-flow" => {
            let from = src.grid.as_deref().cloned().unwrap_or_default();
            let g = Arc::make_mut(s.grid.get_or_insert_with(Default::default));
            match name {
                "grid-template-columns" => g.columns = from.columns,
                "grid-template-rows" => g.rows = from.rows,
                "grid-template-areas" => g.areas = from.areas,
                "grid-auto-columns" => g.auto_columns = from.auto_columns,
                "grid-auto-rows" => g.auto_rows = from.auto_rows,
                _ => {
                    g.flow_column = from.flow_column;
                    g.dense = from.dense;
                }
            }
        }
        "grid-row-start" | "grid-row-end" | "grid-column-start" | "grid-column-end" => {
            let from = src.grid_place.as_deref().cloned().unwrap_or_default();
            let p = Arc::make_mut(s.grid_place.get_or_insert_with(Default::default));
            match name {
                "grid-row-start" => p.row.0 = from.row.0,
                "grid-row-end" => p.row.1 = from.row.1,
                "grid-column-start" => p.col.0 = from.col.0,
                _ => p.col.1 = from.col.1,
            }
        }
        "justify-items" => s.justify_items = src.justify_items,
        "justify-self" => s.justify_self = src.justify_self,
        "display" => {
            s.display = src.display;
            s.webkit_box = src.webkit_box;
        }
        "position" => s.position = src.position,
        "float" => s.float = src.float,
        "top" | "right" | "bottom" | "left" => s.inset[side(name)] = src.inset[side(name)],
        "width" => {
            s.width = src.width;
            s.width_fit = src.width_fit;
            s.width_kw = src.width_kw;
        }
        "height" => {
            s.height = src.height;
            s.height_fit = src.height_fit;
        }
        "min-width" => {
            s.min_width = src.min_width;
            s.min_width_auto = src.min_width_auto;
        }
        "min-height" => s.min_height = src.min_height,
        "max-width" => s.max_width = src.max_width,
        "max-height" => s.max_height = src.max_height,
        n if n.starts_with("margin-") => s.margin[side(n)] = src.margin[side(n)],
        n if n.starts_with("padding-") => s.padding[side(n)] = src.padding[side(n)],
        "border-top-left-radius" | "border-top-right-radius" | "border-bottom-right-radius" | "border-bottom-left-radius" => {
            let i = match name {
                "border-top-left-radius" => 0,
                "border-top-right-radius" => 1,
                "border-bottom-right-radius" => 2,
                _ => 3,
            };
            s.border_radius[i] = src.border_radius[i];
            s.border_radius_y[i] = src.border_radius_y[i];
        }
        n if n.starts_with("border-") && n.ends_with("-width") => s.border_width[side(n)] = src.border_width[side(n)],
        n if n.starts_with("border-") && n.ends_with("-style") => s.border_style[side(n)] = src.border_style[side(n)],
        n if n.starts_with("border-") && n.ends_with("-color") => s.border_color[side(n)] = src.border_color[side(n)],
        "color" => s.color = src.color,
        "background-color" => s.background_color = src.background_color,
        "background-image" => s.background_image = src.background_image.clone(),
        "background-repeat" => s.background_repeat = src.background_repeat.clone(),
        "mask-image" | "-webkit-mask-image" => {
            s.mask_image = src.mask_image.clone();
            s.mask_gradient = src.mask_gradient.clone();
            s.masked = src.masked;
        }
        "mask-size" | "-webkit-mask-size" => s.mask_size = src.mask_size,
        "mask-position" | "-webkit-mask-position" => s.mask_position = src.mask_position,
        "mask-repeat" | "-webkit-mask-repeat" => s.mask_repeat = src.mask_repeat,
        "background-size" => s.background_size = src.background_size.clone(),
        "background-position" => s.background_position = src.background_position.clone(),
        "font-family" => s.font_family = src.font_family.clone(),
        "font-weight" => s.font_weight = src.font_weight,
        "font-variation-settings" => s.font_variations = src.font_variations,
        "font-feature-settings" => s.font_features = src.font_features,
        "font-optical-sizing" => s.optical_sizing = src.optical_sizing,
        "text-wrap" | "text-wrap-style" => s.text_balance = src.text_balance,
        "font-style" => s.font_italic = src.font_italic,
        "line-height" => s.line_height = src.line_height,
        "text-align" => {
            s.text_align = src.text_align;
            s.center_blocks = src.center_blocks;
        }
        "direction" => s.rtl = src.rtl,
        "text-decoration-line" => s.text_decoration = src.text_decoration,
        "white-space" => s.white_space = src.white_space,
        "word-break" => {
            s.break_all = src.break_all;
            s.wrap_anywhere = src.wrap_anywhere;
        }
        "overflow-wrap" | "word-wrap" => s.wrap_anywhere = src.wrap_anywhere,
        "list-style-type" => s.list_style = src.list_style,
        "visibility" => s.visibility_hidden = src.visibility_hidden,
        "pointer-events" => s.pointer_events_none = src.pointer_events_none,
        "resize" => s.resize_none = src.resize_none,
        "opacity" => s.opacity = src.opacity,
        "translate" => s.translate_prop = src.translate_prop,
        "transform" | "-webkit-transform" => {
            s.transform_translate = src.transform_translate;
            s.transform_rotate = src.transform_rotate;
            s.transform_scale = src.transform_scale;
            s.transform_skew = src.transform_skew;
            s.transform_fns = src.transform_fns.clone();
        }
        "background-clip" | "-webkit-background-clip" => s.background_clip = src.background_clip.clone(),
        "background-origin" | "-webkit-background-origin" => s.background_origin = src.background_origin.clone(),
        "mask-clip" | "-webkit-mask-clip" => s.mask_clip = src.mask_clip.clone(),
        "mask-composite" | "-webkit-mask-composite" => s.mask_exclude = src.mask_exclude,
        "clip" => s.clip_rect = src.clip_rect.clone(),
        "clip-path" | "-webkit-clip-path" => s.clip_path = src.clip_path.clone(),
        "filter" | "-webkit-filter" => s.filter = src.filter.clone(),
        "object-position" => s.object_position = src.object_position,
        "text-shadow" => s.text_shadow = src.text_shadow.clone(),
        "-webkit-text-fill-color" => s.text_fill = src.text_fill,
        "box-shadow" | "-webkit-box-shadow" => s.box_shadow = src.box_shadow.clone(),
        "z-index" => s.z_index = src.z_index,
        "box-sizing" => s.box_sizing_border = src.box_sizing_border,
        "aspect-ratio" => s.aspect_ratio = src.aspect_ratio,
        "object-fit" => {
            s.object_fit_cover = src.object_fit_cover;
            s.object_fit_contain = src.object_fit_contain;
        }
        "row-gap" => s.row_gap = src.row_gap,
        "column-gap" => s.column_gap = src.column_gap,
        "flex-direction" => s.flex_direction = src.flex_direction,
        "flex-wrap" => s.flex_wrap = src.flex_wrap,
        "order" => s.order = src.order,
        "align-items" => s.align_items = src.align_items,
        "align-self" => s.align_self = src.align_self,
        "align-content" => s.align_content = src.align_content,
        "justify-content" => {
            s.justify_content = src.justify_content;
            s.justify_content_normal = src.justify_content_normal;
        }
        "text-transform" => s.text_transform = src.text_transform,
        "text-indent" => s.text_indent = src.text_indent,
        "letter-spacing" => s.letter_spacing = src.letter_spacing,
        "word-spacing" => s.word_spacing = src.word_spacing,
        "text-overflow" => s.text_overflow_ellipsis = src.text_overflow_ellipsis,
        "-webkit-line-clamp" => s.line_clamp = src.line_clamp,
        "border-spacing" => s.border_spacing = src.border_spacing,
        "border-collapse" => s.border_collapse = src.border_collapse,
        "table-layout" => s.table_fixed = src.table_fixed,
        "list-style-position" => s.list_style_inside = src.list_style_inside,
        "list-style-image" => s.list_style_image = src.list_style_image.clone(),
        "cursor" => s.cursor_pointer = src.cursor_pointer,
        "rotate" => s.rotate_prop = src.rotate_prop,
        "scale" => s.scale_prop = src.scale_prop,
        "transform-origin" | "-webkit-transform-origin" => s.transform_origin = src.transform_origin,
        "content" => s.content = src.content.clone(),
        "flex-grow" => s.flex_grow = src.flex_grow,
        "flex-shrink" => s.flex_shrink = src.flex_shrink,
        "flex-basis" => s.flex_basis = src.flex_basis,
        "overflow-x" | "overflow-y" => {
            s.overflow_x = src.overflow_x;
            s.overflow_y = src.overflow_y;
            s.overflow = src.overflow;
        }
        "vertical-align" => s.vertical_align = src.vertical_align,
        "outline-width" => s.outline_width = src.outline_width,
        "outline-style" => {
            s.outline_style = src.outline_style;
            s.outline_auto = src.outline_auto;
        }
        "outline-color" => s.outline_color = src.outline_color,
        "outline-offset" => s.outline_offset = src.outline_offset,
        "appearance" | "-webkit-appearance" | "-moz-appearance" => s.appearance_none = src.appearance_none,
        "user-select" | "-webkit-user-select" | "-moz-user-select" => s.user_select_none = src.user_select_none,
        "accent-color" => s.accent_color = src.accent_color,
        "text-decoration-color" => s.text_decoration_color = src.text_decoration_color,
        "background-position-x" | "background-position-y" => s.background_position = src.background_position.clone(),
        n if n.starts_with("animation") || n.starts_with("transition") => s.anim = src.anim.clone(),
        _ => {}
    }
}

/// One matched declaration block, with its cascade priority: origin,
/// layer, specificity, order.
struct Matched {
    key: (u8, u32, u32, u32),
    decls: Arc<Vec<Declaration>>,
    important_pass: bool,
}

/// Restyle marks for [`StyleEngine::compute_incremental`].
pub const RESTYLE_SELF: u8 = 1;
pub const RESTYLE_SUBTREE: u8 = 2;

pub struct StyleEngine<'a> {
    pub doc: &'a Document,
    pub cascade: &'a Cascade,
    /// Each shadow root's own rules (from the `<style>`s in its tree).
    pub shadow: &'a HashMap<NodeId, Arc<Cascade>>,
    pub state: &'a ElementState,
    pub ctx: StyleContext,
    /// Scripting enabled: `<noscript>` is not rendered.
    pub scripting: bool,
    /// What runs on elements: animations and transitions.
    pub anims: crate::anim::Animator,
    /// Elements that match are not shown (see `Styles::veiled`).
    pub veil: Option<&'a Cascade>,
}

/// What the animator needs to know about the element being styled.
struct Resolve<'e, 'a> {
    engine: &'e StyleEngine<'a>,
    parent: &'e ComputedStyle,
    is_root: bool,
    scope: Option<NodeId>,
    host: NodeId,
}

impl crate::anim::Resolver for Resolve<'_, '_> {
    fn keyframes(&self, name: &str) -> Option<crate::anim::Keyframes> {
        let own = self.engine.doc.shadow_root(self.host);
        let in_shadow = [self.scope, own].into_iter().flatten().filter_map(|r| self.engine.shadow.get(&r)).find_map(|c| c.keyframes.get(name));
        in_shadow.or_else(|| self.engine.cascade.keyframes.get(name)).cloned()
    }

    fn apply(&self, base: &ComputedStyle, decls: &[Declaration]) -> (ComputedStyle, Vec<String>, Vec<(String, Vec<Cv>)>) {
        let mut s = base.clone();
        let mut custom = Vec::new();
        let mut long = Vec::new();
        for d in decls {
            let value = if contains_var(&d.value) {
                match substitute_vars(&d.value, &base.custom, 0) {
                    Some(v) => v,
                    None => continue,
                }
            } else {
                d.value.clone()
            };
            if d.name.starts_with("--") {
                custom.push((d.name.clone(), value));
            } else {
                expand(&d.name, &value, &mut long);
            }
        }
        let applier = Applier { parent: self.parent, ctx: &self.engine.ctx, is_root: self.is_root };
        for (n, v) in &long {
            if n == "font-size" {
                applier.font_size(&mut s, v, self.parent.font_size, 1.0);
            } else if n == "color" {
                applier.apply(&mut s, n, v);
            }
        }
        for (n, v) in &long {
            if n != "font-size" && n != "color" {
                applier.apply(&mut s, n, v);
            }
        }
        for i in 0..4 {
            if s.border_color[i].is_none() {
                s.border_color[i] = Some(s.color);
            }
        }
        (s, long.into_iter().map(|l| l.0).collect(), custom)
    }

    fn env(&self) -> (f32, f32, f32) {
        (self.engine.ctx.viewport.0, self.engine.ctx.viewport.1, self.engine.ctx.root_font_size)
    }
}

fn has_pseudo(s: &Styles, id: NodeId) -> bool {
    s.before.contains_key(&id) || s.after.contains_key(&id) || s.marker.contains_key(&id) || s.placeholder.contains_key(&id)
}

fn is_flex_or_grid(d: Display) -> bool {
    matches!(d, Display::Flex | Display::InlineFlex | Display::Grid | Display::InlineGrid)
}

/// How a parent's new style matters to its children.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum ParentChange {
    None,
    /// Only for children that say `inherit`.
    Own,
    Inherited,
}

impl<'a> StyleEngine<'a> {
    /// Style everything. `old`: the styles shown before, if transitions may
    /// start from them.
    pub fn compute_all(&mut self, old: Option<&Styles>) -> Styles {
        self.anims.begin_pass();
        let s = self.compute_from(None, old);
        self.anims.end_pass();
        s
    }

    /// Restyle only what changed since `old`. `marks[node]` is
    /// [`RESTYLE_SELF`] (this element's own selectors may match differently)
    /// or [`RESTYLE_SUBTREE`] (so may every descendant's). Elements left
    /// alone keep their old style unless their parent's style changed.
    pub fn compute_incremental(&mut self, old: &Styles, marks: &[u8]) -> Styles {
        self.anims.begin_pass();
        let s = self.compute_from(Some((old, marks)), Some(old));
        self.anims.end_pass();
        s
    }

    /// Style an element or pseudo-element, with whatever runs on it.
    #[allow(clippy::too_many_arguments)]
    fn styled(
        &mut self,
        id: NodeId,
        el: &ElementData,
        parent: &ComputedStyle,
        is_root: bool,
        pseudo: Option<PseudoElement>,
        cand: &mut Vec<usize>,
        scope: Option<NodeId>,
        prev: Option<&ComputedStyle>,
    ) -> ComputedStyle {
        let key = (id, match pseudo {
            None => 0,
            Some(PseudoElement::Before) => 1,
            Some(PseudoElement::After) => 2,
            // The others do not animate.
            _ => return self.compute(id, el, parent, is_root, pseudo, cand, scope, &[]),
        });
        let over = self.anims.custom_overrides(key);
        let base = self.compute(id, el, parent, is_root, pseudo, cand, scope, &over);
        // The insides of inline SVG are drawn as one picture; moving parts
        // would mean a new picture for every frame.
        if base.display == Display::None || !self.anims.concerns(key, &base) || self.in_svg(id) {
            return base;
        }
        let plain = if over.is_empty() { base.custom.clone() } else { self.compute(id, el, parent, is_root, pseudo, cand, scope, &[]).custom };
        let mut anims = std::mem::take(&mut self.anims);
        let r = Resolve { engine: self, parent, is_root, scope, host: id };
        let mut s = anims.update(key, base, plain.clone(), prev, &r);
        let now_over = anims.custom_overrides(key);
        if now_over != over {
            // An animation of custom properties began or ended.
            let base = self.compute(id, el, parent, is_root, pseudo, cand, scope, &now_over);
            s = anims.update(key, base, plain, None, &r);
        }
        self.anims = anims;
        s
    }

    /// The styles of an animated element, its `::before` and its `::after`,
    /// if nothing about them but the time has changed. None: they have to
    /// be computed.
    fn resample(&mut self, id: NodeId, prev: &Arc<ComputedStyle>, old: &Styles) -> Option<[Option<Arc<ComputedStyle>>; 3]> {
        let mut out = [Some(prev), old.before.get(&id), old.after.get(&id)].map(|s| s.cloned());
        for (k, slot) in out.iter_mut().enumerate() {
            if !self.anims.has((id, k as u8)) {
                continue;
            }
            let was = slot.clone()?;
            let mut s = self.anims.resample((id, k as u8))?;
            s.display = was.display;
            // The font size of the root or of an element with an animated
            // pseudo-element reaches further.
            if s.font_size != was.font_size && (k == 0 && (has_pseudo(old, id) || Some(id) == self.doc.html_element())) {
                return None;
            }
            if s != *was {
                *slot = Some(Arc::new(s));
            }
        }
        // Pseudo-elements inherit from the element.
        let own = out[0].as_ref()?;
        if !Arc::ptr_eq(own, prev) && has_pseudo(old, id) && ComputedStyle::inherit_from(prev) != ComputedStyle::inherit_from(own) {
            return None;
        }
        Some(out)
    }

    /// Below an `<svg>` element (which itself is an ordinary box).
    fn in_svg(&self, id: NodeId) -> bool {
        let mut n = self.doc.node(id).parent;
        while let Some(p) = n {
            match self.doc.tag_name(p) {
                Some("svg") => return true,
                Some("foreignobject") => return false,
                _ => n = self.doc.node(p).parent,
            }
        }
        false
    }

    fn compute_from(&mut self, old: Option<(&Styles, &[u8])>, shown: Option<&Styles>) -> Styles {
        let mut styles = Styles {
            nodes: vec![None; self.doc.nodes.len()],
            before: HashMap::new(),
            after: HashMap::new(),
            marker: HashMap::new(),
            placeholder: HashMap::new(),
            backdrop: HashMap::new(),
            selection: HashMap::new(),
            veiled: HashSet::new(),
            veiled_simple: HashSet::new(),
        };
        let root_parent = ComputedStyle::default();
        let mut cand = Vec::new();
        // Iterative DFS: (node, parent style, parent's style changed, inside a dirty subtree).
        let mut stack: Vec<(NodeId, Arc<ComputedStyle>, ParentChange, bool, Option<NodeId>)> = Vec::new();
        let has_inherit = self.cascade.has_inherit || self.shadow.values().any(|c| c.has_inherit);
        let html = self.doc.html_element();
        if let Some(html) = html {
            stack.push((html, Arc::new(root_parent), ParentChange::None, false, None));
        }
        let mut kids: Vec<(NodeId, Option<NodeId>)> = Vec::new();
        while let Some((id, parent_style, parent_changed, in_subtree, scope)) = stack.pop() {
            let Some(el) = self.doc.element(id) else { continue };
            let is_root = Some(id) == html;
            let mark = old.and_then(|(_, m)| m.get(id.idx()).copied()).unwrap_or(0);
            let subtree = in_subtree || mark == RESTYLE_SUBTREE;
            let prev = old.and_then(|(o, _)| o.nodes.get(id.idx()).cloned().flatten());
            if let (Some(prev), Some((o, _))) = (&prev, old) {
                let parent_matters = match parent_changed {
                    ParentChange::None => false,
                    ParentChange::Own => has_inherit || el.attr("style").is_some_and(|s| s.contains("inherit")),
                    ParentChange::Inherited => true,
                };
                // What runs on the element or its pseudo-elements only has
                // to be sampled again, if that is all.
                let still = !subtree && mark == 0 && !parent_matters;
                let sampled = if still && self.anims.has_node(id) { self.resample(id, prev, o) } else { None };
                if still && (sampled.is_some() || !self.anims.has_node(id)) {
                    let (now, change) = match sampled {
                        None => {
                            if let Some(p) = o.before.get(&id) {
                                styles.before.insert(id, p.clone());
                            }
                            if let Some(p) = o.after.get(&id) {
                                styles.after.insert(id, p.clone());
                            }
                            (prev.clone(), ParentChange::None)
                        }
                        Some([own, before, after]) => {
                            styles.before.extend(before.map(|s| (id, s)));
                            styles.after.extend(after.map(|s| (id, s)));
                            let own = own.unwrap_or_else(|| prev.clone());
                            let change = if Arc::ptr_eq(&own, prev) {
                                ParentChange::None
                            } else if ComputedStyle::inherit_from(prev) == ComputedStyle::inherit_from(&own) {
                                ParentChange::Own
                            } else {
                                ParentChange::Inherited
                            };
                            (own, change)
                        }
                    };
                    if is_root {
                        self.ctx.root_font_size = prev.font_size;
                    }
                    if o.veiled_simple.contains(&id) {
                        styles.veiled_simple.insert(id);
                    }
                    if let Some(p) = o.marker.get(&id) {
                        styles.marker.insert(id, p.clone());
                    }
                    if let Some(p) = o.placeholder.get(&id) {
                        styles.placeholder.insert(id, p.clone());
                    }
                    if let Some(p) = o.selection.get(&id) {
                        styles.selection.insert(id, *p);
                    }
                    if let Some(p) = o.backdrop.get(&id) {
                        styles.backdrop.insert(id, p.clone());
                    }
                    styles.nodes[id.idx()] = Some(now.clone());
                    self.flat_element_children(id, scope, &mut kids);
                    for &(c, sc) in kids.iter().rev() {
                        stack.push((c, now.clone(), change, false, sc));
                    }
                    continue;
                }
            }
            let was = shown.and_then(|o| o.nodes.get(id.idx()).cloned().flatten());
            let mut style = self.styled(id, el, &parent_style, is_root, None, &mut cand, scope, was.as_deref());
            if is_flex_or_grid(parent_style.display) {
                // Flex and grid items are block-level.
                style.display = style.display.blockify();
            }
            if self.scripting && el.name == "noscript" {
                style.display = Display::None;
            }
            if is_root {
                if prev.as_ref().map_or(false, |p| p.font_size != style.font_size) {
                    // `rem` changed: everything below is stale.
                    return self.compute_from(None, shown);
                }
                self.ctx.root_font_size = style.font_size;
            }
            if style.display == Display::None {
                continue;
            }
            if let Some(v) = self.veil.filter(|_| scope.is_none() && !is_root) {
                v.candidates(el, &mut cand);
                let m = Matcher { doc: self.doc, state: self.state, scope: None };
                if cand.iter().any(|&r| v.rules[r].selector.pseudo_element.is_none() && m.matches(&v.rules[r].selector, id)) {
                    styles.veiled_simple.insert(id);
                }
            }
            let (style, changed) = match prev {
                Some(p) if *p == style => (p, ParentChange::None),
                Some(p) => {
                    let same = is_flex_or_grid(p.display) == is_flex_or_grid(style.display) && ComputedStyle::inherit_from(&p) == ComputedStyle::inherit_from(&style);
                    (Arc::new(style), if same { ParentChange::Own } else { ParentChange::Inherited })
                }
                _ => (Arc::new(style), ParentChange::Inherited),
            };
            for pe in [PseudoElement::Before, PseudoElement::After, PseudoElement::Marker] {
                let was = shown.and_then(|o| match pe {
                    PseudoElement::Before => o.before.get(&id),
                    PseudoElement::After => o.after.get(&id),
                    _ => None,
                });
                let mut ps = self.styled(id, el, &style, false, Some(pe), &mut cand, scope, was.map(|a| &**a));
                if is_flex_or_grid(style.display) && !ps.is_out_of_flow() && pe != PseudoElement::Marker {
                    ps.display = ps.display.blockify();
                }
                if pe == PseudoElement::Marker {
                    if ps.content.is_some() {
                        styles.marker.insert(id, Arc::new(ps));
                    }
                    continue;
                }
                if ps.content.as_ref().map_or(false, |c| !c.is_empty()) && ps.display != Display::None {
                    // Keep what did not change, so that it can be told apart.
                    let kept = old.and_then(|(o, _)| if pe == PseudoElement::Before { o.before.get(&id) } else { o.after.get(&id) }).filter(|o| ***o == ps).cloned();
                    let map = if pe == PseudoElement::Before { &mut styles.before } else { &mut styles.after };
                    map.insert(id, kept.unwrap_or_else(|| Arc::new(ps)));
                }
            }
            if !self.state.modal.is_empty() || !self.state.popover_open.is_empty() {
                if self.state.modal.contains(&id) || self.state.popover_open.contains(&id) {
                    let ps = self.compute(id, el, &style, false, Some(PseudoElement::Backdrop), &mut cand, scope, &[]);
                    if ps.display != Display::None {
                        styles.backdrop.insert(id, Arc::new(ps));
                    }
                }
            }
            if matches!(el.name.as_str(), "input" | "textarea") && el.attr("placeholder").is_some() {
                let ps = self.compute(id, el, &style, false, Some(PseudoElement::Placeholder), &mut cand, scope, &[]);
                styles.placeholder.insert(id, Arc::new(ps));
            }
            if self.cascade.has_selection_rules {
                let ps = self.compute(id, el, &style, false, Some(PseudoElement::Selection), &mut cand, scope, &[]);
                if !ps.background_color.is_transparent() || ps.color != style.color {
                    let fg = (ps.color != style.color).then_some(ps.color);
                    styles.selection.insert(id, (ps.background_color, fg));
                }
            }
            styles.nodes[id.idx()] = Some(style.clone());
            self.flat_element_children(id, scope, &mut kids);
            for &(c, sc) in kids.iter().rev() {
                stack.push((c, style.clone(), changed, subtree, sc));
            }
        }
        styles
    }

    /// Element children of `id` in the flat tree, each with the shadow root
    /// it belongs to: a host's shadow tree, a slot's assigned light nodes
    /// (or its fallback children), else the ordinary children.
    fn flat_element_children(&self, id: NodeId, scope: Option<NodeId>, out: &mut Vec<(NodeId, Option<NodeId>)>) {
        out.clear();
        let doc = self.doc;
        if !doc.shadow.is_empty() {
            if let Some(root) = doc.shadow_root(id) {
                out.extend(doc.node(root).children.iter().filter(|&&c| doc.element(c).is_some()).map(|&c| (c, Some(root))));
                return;
            }
            if scope.is_some() && doc.tag_name(id) == Some("slot") {
                let assigned = doc.assigned_nodes(id);
                if !assigned.is_empty() {
                    let host = scope.and_then(|r| doc.shadow_host.get(&r).copied());
                    let host_scope = host.and_then(|h| doc.containing_shadow_root(h));
                    out.extend(assigned.into_iter().filter(|&c| doc.element(c).is_some()).map(|c| (c, host_scope)));
                    return;
                }
            }
        }
        out.extend(doc.node(id).children.iter().filter(|&&c| doc.element(c).is_some()).map(|&c| (c, scope)));
    }

    fn compute(
        &self,
        id: NodeId,
        el: &ElementData,
        parent: &ComputedStyle,
        is_root: bool,
        pseudo: Option<PseudoElement>,
        cand: &mut Vec<usize>,
        scope: Option<NodeId>,
        // Values that animations give custom properties.
        over: &[(String, Vec<Cv>)],
    ) -> ComputedStyle {
        // Cascade ranks: 0 UA, 1 presentational hints, 2 shadow rules
        // reaching out (:host, ::slotted), 3 author, 4 inline; important:
        // 5 author (inline highest within), 6 shadow, 7 UA.
        let matcher = Matcher { doc: self.doc, state: self.state, scope };
        let mut matched: Vec<Matched> = Vec::new();
        let push = |matched: &mut Vec<Matched>, c: &Cascade, r: &IndexedRule, inner: bool| {
            let decls = c.decl_blocks[r.block].clone();
            let has_important = decls.iter().any(|d| d.important);
            let ua = r.origin == Origin::UserAgent;
            let normal_rank = if ua { 0 } else if inner { 2 } else { 3 };
            matched.push(Matched { key: (normal_rank, r.layer, r.selector.specificity, r.order), decls: decls.clone(), important_pass: false });
            if has_important {
                let imp_rank = if ua { 7 } else if inner { 6 } else { 5 };
                // Among important rules the first layer wins.
                matched.push(Matched { key: (imp_rank, NO_LAYER - r.layer, r.selector.specificity, r.order), decls, important_pass: true });
            }
        };
        // Document rules; inside a shadow tree only the UA's apply.
        self.cascade.candidates(el, cand);
        for &ri in cand.iter() {
            let r = &self.cascade.rules[ri];
            if r.selector.pseudo_element != pseudo || r.selector.slotted.is_some() {
                continue;
            }
            if scope.is_some() && r.origin != Origin::UserAgent {
                continue;
            }
            if !matcher.matches(&r.selector, id) {
                continue;
            }
            push(&mut matched, self.cascade, r, false);
        }
        if !self.shadow.is_empty() {
            // The rules of the shadow tree this element is in.
            if let Some(c) = scope.and_then(|r| self.shadow.get(&r)) {
                let mut sc = Vec::new();
                c.candidates(el, &mut sc);
                for &ri in sc.iter() {
                    let r = &c.rules[ri];
                    if r.selector.pseudo_element != pseudo || r.selector.slotted.is_some() {
                        continue;
                    }
                    if matcher.matches(&r.selector, id) {
                        push(&mut matched, c, r, false);
                    }
                }
            }
            // :host rules of this element's own shadow tree.
            if let Some(root) = self.doc.shadow_root(id) {
                if let Some(c) = self.shadow.get(&root) {
                    let inner = Matcher { doc: self.doc, state: self.state, scope: Some(root) };
                    for &ri in &c.universal {
                        let r = &c.rules[ri];
                        if r.selector.pseudo_element != pseudo || r.selector.slotted.is_some() {
                            continue;
                        }
                        if inner.matches_host(&r.selector, id) {
                            push(&mut matched, c, r, true);
                        }
                    }
                }
            }
            // ::slotted rules of the shadow tree this element is slotted into.
            if let Some(slot) = self.doc.assigned_slot(id) {
                let root = self.doc.node(id).parent.and_then(|h| self.doc.shadow_root(h));
                if let Some((root, c)) = root.and_then(|r| self.shadow.get(&r).map(|c| (r, c))) {
                    let inner = Matcher { doc: self.doc, state: self.state, scope: Some(root) };
                    for r in &c.rules {
                        let Some(args) = &r.selector.slotted else { continue };
                        if r.selector.pseudo_element != pseudo {
                            continue;
                        }
                        if args.iter().any(|a| matcher.matches(a, id)) && inner.matches(&r.selector, slot) {
                            push(&mut matched, c, r, true);
                        }
                    }
                }
            }
        }
        if pseudo.is_none() {
            let hints = presentational_hints(self.doc, id, el);
            if !hints.is_empty() {
                matched.push(Matched { key: (1, 0, 0, 0), decls: Arc::new(hints), important_pass: false });
            }
            if let Some(inline) = inline_decls(self.doc, id, el) {
                let inline = Arc::new(inline);
                matched.push(Matched { key: (4, 0, u32::MAX, 0), decls: inline.clone(), important_pass: false });
                if inline.iter().any(|d| d.important) {
                    matched.push(Matched { key: (5, u32::MAX, u32::MAX, u32::MAX), decls: inline, important_pass: true });
                }
            }
        }
        if pseudo.is_some() && matched.is_empty() {
            return ComputedStyle { display: Display::None, ..ComputedStyle::default() };
        }
        // Normal author rules sit at rank 2, presentational hints at 1,
        // inline styles at 3 (above any selector specificity).
        matched.sort_by(|a, b| a.key.cmp(&b.key));
        if pseudo.is_none() {
            if let Some(want) = std::env::var_os("RACCOON_STYLE_WHY") {
                if want.to_str() == Some(el.name.as_str()) {
                    for &ri in cand.iter() {
                        let r = &self.cascade.rules[ri];
                        if r.selector.pseudo_element.is_none() && matcher.matches(&r.selector, id) {
                            let decls = &self.cascade.decl_blocks[r.block];
                            for d in decls.iter().filter(|d| d.name == "display" || d.name == "visibility") {
                                eprintln!("raccoon[style-why] <{}> {} {{ {}: {:?} }} spec={} order={}", el.name, r.selector.source, d.name, d.value, r.selector.specificity, r.order);
                            }
                        }
                    }
                }
            }
        }

        let mut s = ComputedStyle::inherit_from(parent);

        // Custom properties first.
        let mut custom: Option<HashMap<String, Vec<Cv>>> = None;
        // Registered ones start from their initial value unless inherited.
        for p in &self.cascade.properties {
            let old = parent.custom.get(&p.name);
            if (p.inherits && old.is_some()) || old == p.initial.as_ref() {
                continue;
            }
            let map = custom.get_or_insert_with(|| (*parent.custom).clone());
            match &p.initial {
                Some(v) => map.insert(p.name.clone(), v.clone()),
                None => map.remove(&p.name),
            };
        }
        for m in &matched {
            for d in m.decls.iter() {
                if d.important != m.important_pass || !d.name.starts_with("--") {
                    continue;
                }
                let map = custom.get_or_insert_with(|| (*parent.custom).clone());
                let keyword = match words(&d.value).as_slice() {
                    [c] => c.ident().map(str::to_ascii_lowercase),
                    _ => None,
                };
                let reg = self.cascade.properties.iter().find(|p| p.name == d.name);
                let value = match keyword.as_deref() {
                    Some("initial") => reg.and_then(|p| p.initial.clone()),
                    Some("unset") if reg.map_or(false, |p| !p.inherits) => reg.and_then(|p| p.initial.clone()),
                    Some("inherit") | Some("unset") => parent.custom.get(&d.name).cloned(),
                    _ => Some(d.value.clone()),
                };
                match value {
                    Some(v) => map.insert(d.name.clone(), v),
                    None => map.remove(&d.name),
                };
            }
        }
        for (n, v) in over {
            custom.get_or_insert_with(|| (*parent.custom).clone()).insert(n.clone(), v.clone());
        }
        if let Some(map) = custom {
            // The same as the parent's is shared with it.
            s.custom = if map == *parent.custom { parent.custom.clone() } else { Arc::new(map) };
        }

        // Collect longhands in cascade order (later wins).
        let mut longhands: Vec<(String, Vec<Cv>)> = Vec::new();
        let mut expanded = Vec::new();
        for m in &matched {
            for d in m.decls.iter() {
                if d.important != m.important_pass || d.name.starts_with("--") {
                    continue;
                }
                let value: std::borrow::Cow<[Cv]> = if contains_var(&d.value) {
                    match substitute_vars(&d.value, &s.custom, 0) {
                        Some(v) => std::borrow::Cow::Owned(v),
                        None => continue,
                    }
                } else {
                    std::borrow::Cow::Borrowed(&d.value)
                };
                expanded.clear();
                let moving = |n: &&str| n.starts_with("animation") || n.starts_with("transition");
                let name = d.name.strip_prefix("-moz-").filter(moving).or_else(|| d.name.strip_prefix("-webkit-").filter(moving)).or_else(|| d.name.strip_prefix("-webkit-").filter(|n| {
                    matches!(*n, "flex" | "flex-direction" | "flex-wrap" | "flex-grow" | "flex-shrink" | "flex-basis" | "justify-content" | "align-items" | "align-self" | "box-sizing" | "border-radius")
                })).unwrap_or(&d.name);
                expand(name, &value, &mut expanded);
                longhands.append(&mut expanded);
            }
        }

        let applier = Applier { parent, ctx: &self.ctx, is_root };
        // font-size first, then color (for currentColor), then the rest.
        // The default size of `monospace` alone is 13px instead of 16px.
        let is_mono = |f: &[String]| f.len() == 1 && f[0].eq_ignore_ascii_case("monospace");
        let was_mono = is_mono(&parent.font_family);
        let mono = match longhands.iter().rev().find(|(n, _)| n == "font-family") {
            Some((_, v)) => match words(v).as_slice() {
                [c] if c.ident().is_some_and(|i| i.eq_ignore_ascii_case("inherit")) => was_mono,
                [c] => c.ident().is_some_and(|i| i.eq_ignore_ascii_case("monospace")),
                _ => false,
            },
            None => was_mono,
        };
        const MONO: f32 = 13.0 / 16.0;
        let inherited = match (was_mono, mono) {
            (false, true) => parent.font_size * MONO,
            (true, false) => parent.font_size / MONO,
            _ => parent.font_size,
        };
        s.font_size = inherited;
        if let Some((_, v)) = longhands.iter().rev().find(|(n, _)| n == "font-size") {
            let v = v.clone();
            applier.font_size(&mut s, &v, inherited, if mono { MONO } else { 1.0 });
        }
        if let Some((_, v)) = longhands.iter().rev().find(|(n, _)| n == "color") {
            let v = v.clone();
            applier.apply(&mut s, "color", &v);
        }
        for (n, v) in &longhands {
            if n == "font-size" || n == "color" {
                continue;
            }
            applier.apply(&mut s, n, v);
        }

        // Fix-ups.
        s.finish_transform();
        if s.clamps_lines() {
            // Its text is laid out as in a block (CSS Overflow 4).
            s.display = match s.display {
                Display::Flex => Display::Block,
                Display::InlineFlex => Display::InlineBlock,
                d => d,
            };
        }
        s.mask_ring = s.mask_exclude && s.masked && s.mask_clip.len() >= 2 && s.mask_clip[0] != s.mask_clip[1];
        for i in 0..4 {
            if s.border_color[i].is_none() {
                s.border_color[i] = Some(s.color);
            }
        }
        s.static_block = s.is_out_of_flow() && !s.display.is_inline_level();
        if s.float != Float::None || s.is_out_of_flow() || is_root {
            s.display = s.display.blockify();
        }
        if s.is_out_of_flow() {
            s.float = Float::None;
        }
        // ::before/::after without `content` generate no box (::backdrop
        // always does).
        if pseudo.is_some() && pseudo != Some(PseudoElement::Backdrop) && s.content.is_none() {
            s.display = Display::None;
        }
        if s.flex_direction == FlexDirection::Row && el.name == "html" {
            // nothing
        }
        s
    }
}

/// An angle token in degrees (0 may be unitless).
/// A scale factor: a number or a percentage.
fn scale_factor(c: &Cv) -> Option<f32> {
    match c {
        Cv::T(Token::Number(n)) => Some(*n),
        Cv::T(Token::Percentage(p)) => Some(*p / 100.0),
        _ => None,
    }
}

fn angle_deg(c: &Cv) -> Option<f32> {
    match c {
        Cv::T(Token::Dimension(v, u)) => match u.to_ascii_lowercase().as_str() {
            "deg" => Some(*v),
            "rad" => Some(v.to_degrees()),
            "turn" => Some(v * 360.0),
            "grad" => Some(v * 0.9),
            _ => None,
        },
        Cv::T(Token::Number(n)) if *n == 0.0 => Some(0.0),
        _ => None,
    }
}

impl ComputedStyle {
    /// Total rotation in degrees (transform plus the rotate property).
    pub fn rotation(&self) -> f32 {
        let r = (self.transform_rotate + self.rotate_prop) % 360.0;
        if r.abs() < 0.01 { 0.0 } else { r }
    }

    /// Total scale (transform times the scale property), if not identity.
    pub fn scale(&self) -> Option<(f32, f32)> {
        let (x, y) = (self.transform_scale.0 * self.scale_prop.0, self.transform_scale.1 * self.scale_prop.1);
        if (x - 1.0).abs() < 1e-4 && (y - 1.0).abs() < 1e-4 { None } else { Some((x, y)) }
    }
}

/// Extra UA rules for quirks-mode documents.
pub fn quirks_stylesheet() -> &'static Stylesheet {
    static Q: std::sync::OnceLock<Stylesheet> = std::sync::OnceLock::new();
    Q.get_or_init(|| {
        css::parse_stylesheet(
            "table { font-size: medium; font-weight: normal; font-style: normal; font-variant: normal; line-height: normal; white-space: normal; text-align: start; }\n\
             form { margin-bottom: 1em; }\n",
        )
    })
}

/// Extra UA rules when the page uses a dark colour scheme
/// (`color-scheme: dark`): light text, dark form controls and links.
pub fn dark_ua_stylesheet() -> &'static Stylesheet {
    static D: std::sync::OnceLock<Stylesheet> = std::sync::OnceLock::new();
    D.get_or_init(|| {
        css::parse_stylesheet(
            "html { color: #fbfbfe; }\n\
             a:link { color: #8c8cff; } a:visited { color: #ffadff; } a:active { color: #ff6666; }\n\
             input, textarea, select { background-color: #2b2a33; color: #fbfbfe; border-color: #8f8f9d; }\n\
             button, input[type=submit], input[type=button], input[type=reset], input[type=color] { background-color: #2b2a33; color: #fbfbfe; border-color: #8f8f9d; }\n\
             input:disabled, textarea:disabled, select:disabled, button:disabled { color: #8f8f9d; background-color: rgba(43,42,51,0.5); }\n\
             mark { background-color: #ff0; color: #000; }\n",
        )
    })
}

/// Whether `sel` matches element `el` (for page-level checks such as the
/// root's `color-scheme`).
pub fn selector_matches(doc: &Document, state: &ElementState, sel: &css::Selector, el: NodeId) -> bool {
    let m = Matcher { doc, state, scope: None };
    sel.pseudo_element.is_none() && m.matches(sel, el)
}

pub fn ua_stylesheet() -> &'static Stylesheet {
    static UA: std::sync::OnceLock<Stylesheet> = std::sync::OnceLock::new();
    UA.get_or_init(|| css::parse_stylesheet(include_str!("ua.css")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::html;

    fn style_of(src: &str, tag: &str) -> Arc<ComputedStyle> {
        let doc = html::parse(src);
        let mut sheets = vec![(Origin::UserAgent, ua_stylesheet().clone())];
        for s in doc.elements_by_tag("style") {
            sheets.push((Origin::Author, css::parse_stylesheet(&doc.text_content(s))));
        }
        let refs: Vec<(Origin, &Stylesheet)> = sheets.iter().map(|(o, s)| (*o, s)).collect();
        let env = MediaEnv { width: 1000.0, height: 800.0, touch: false, dark: false, print: false };
        let cascade = Cascade::new(&refs, &env);
        let state = ElementState::default();
        let shadow = HashMap::new();
        let mut eng = StyleEngine { doc: &doc, cascade: &cascade, shadow: &shadow, state: &state, ctx: StyleContext { root_font_size: 16.0, viewport: (1000.0, 800.0) }, scripting: false, anims: Default::default(), veil: None };
        let styles = eng.compute_all(None);
        let n = doc.find_element(tag).unwrap();
        styles.get(n).unwrap().clone()
    }

    #[test]
    fn cascade_basics() {
        let s = style_of("<style>p { color: red } .x { color: blue } #y { color: green }</style><p class=x id=y>t", "p");
        assert_eq!(s.color, Color::rgb(0, 128, 0));
        let s = style_of("<style>p { color: red !important } #y { color: green }</style><p id=y>t", "p");
        assert_eq!(s.color, Color::rgb(255, 0, 0));
        let s = style_of("<style>#y { color: green }</style><p id=y style='color: blue'>t", "p");
        assert_eq!(s.color, Color::rgb(0, 0, 255));
    }

    #[test]
    fn inheritance_and_em() {
        let s = style_of("<style>body { font-size: 20px } p { margin: 1em 2em; padding: 10% }</style><p>t", "p");
        assert_eq!(s.font_size, 20.0);
        assert_eq!(s.margin[0], Some(Len::px(20.0)));
        assert_eq!(s.margin[1], Some(Len::px(40.0)));
        assert_eq!(s.padding[0], Len::pct(10.0));
        let h1 = style_of("<h1>x</h1>", "h1");
        assert_eq!(h1.font_size, 32.0);
        assert_eq!(h1.font_weight, 700);
    }

    #[test]
    fn custom_props() {
        let s = style_of(":root{--c: #00f; --pad: 4px} p { color: var(--c); padding: var(--pad) var(--missing, 8px) }".replace(":root", "<style>:root").as_str().to_owned().replace("8px) }", "8px) }</style><p>t").as_str(), "p");
        assert_eq!(s.color, Color::rgb(0, 0, 255));
        assert_eq!(s.padding[0], Len::px(4.0));
        assert_eq!(s.padding[1], Len::px(8.0));
    }

    #[test]
    fn display_and_shorthands() {
        let s = style_of("<style>div { display: flex; flex: 1; border: 2px solid red; background: url(x.png) no-repeat #eee }</style><div>t</div>", "div");
        assert_eq!(s.display, Display::Flex);
        assert_eq!(s.flex_grow, 1.0);
        assert_eq!(s.border_width, [2.0; 4]);
        assert_eq!(s.border_color[0], Some(Color::rgb(255, 0, 0)));
        assert_eq!(s.background_color, Color::rgb(0xee, 0xee, 0xee));
        assert_eq!(s.background_image, vec![BackgroundImage::Url("x.png".into())]);
        let s = style_of("<style>span { font: italic bold 12px/1.5 Georgia, serif }</style><span>t</span>", "span");
        assert!(s.font_italic);
        assert_eq!(s.font_weight, 700);
        assert_eq!(s.font_size, 12.0);
        assert_eq!(s.line_height, LineHeight::Number(1.5));
        assert_eq!(s.font_family[0], "Georgia");
    }
}

/// Whether a text field or checkbox passes the checks that need no script
/// (`required` and the form of an email address); None: not a field that is
/// checked.
fn field_valid(doc: &crate::dom::Document, id: NodeId, el: &crate::dom::ElementData) -> Option<bool> {
    if el.attr("disabled").is_some() || el.attr("readonly").is_some() {
        return None;
    }
    let required = el.attr("required").is_some();
    if el.name == "textarea" {
        return Some(!required || !doc.text_content(id).is_empty());
    }
    if el.name != "input" {
        return None;
    }
    let ty = el.attr("type").unwrap_or("text").to_ascii_lowercase();
    let value = el.attr("value").unwrap_or("");
    Some(match ty.as_str() {
        "hidden" | "reset" | "button" => return None,
        "checkbox" => !required || el.attr("checked").is_some(),
        "submit" | "image" | "radio" | "range" | "color" => true,
        "file" => !required || doc.chosen_files.contains_key(&id),
        _ if value.is_empty() => !required,
        "email" => {
            let one = |a: &str| {
                a.trim().split_once('@').is_some_and(|(user, host)| {
                    !user.is_empty()
                        && !user.contains(|c: char| c.is_whitespace() || c == ',')
                        && host.split('.').all(|l| !l.is_empty() && !l.starts_with('-') && !l.ends_with('-') && l.chars().all(|c| c.is_ascii_alphanumeric() || c == '-'))
                })
            };
            if el.attr("multiple").is_some() { value.split(',').all(one) } else { one(value) }
        }
        _ => true,
    })
}
