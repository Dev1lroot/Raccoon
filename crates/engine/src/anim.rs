// SPDX-License-Identifier: AGPL-3.0-or-later
//! CSS animations, CSS transitions and script animations
//! (`element.animate()`).
//!
//! The style engine computes an element's style without animations (its
//! base) and hands it to the [`Animator`], which starts, keeps or drops what
//! runs on the element and returns the style to show. Between restyles
//! [`Animator::tick`] samples the running animations again; those that only
//! touch paint properties need neither a restyle nor a layout.

use std::collections::HashMap;
use std::sync::Arc;

use crate::css::{self, Cv, Declaration, Token};
use crate::dom::NodeId;
use crate::style::{copy_property, BackgroundSize, BoxShadow, ClipPath, ComputedStyle, CustomProps, Filter, LineHeight, TransformFn};
use crate::values::{comma_split, parse_color, parse_len, parse_number, words, Color, Len, LenCtx};

// ---------------------------------------------------------------------------
// Property values
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq)]
pub enum Easing {
    Linear,
    Cubic(f32, f32, f32, f32),
    /// Number of steps; jump at the start, at the end.
    Steps(u32, bool, bool),
    /// `linear()`: (input, output) points.
    Points(Vec<(f32, f32)>),
}

const EASE: Easing = Easing::Cubic(0.25, 0.1, 0.25, 1.0);

impl Easing {
    pub fn parse(c: &Cv) -> Option<Easing> {
        if let Some(i) = c.ident() {
            return Some(match i.to_ascii_lowercase().as_str() {
                "linear" => Easing::Linear,
                "ease" => EASE,
                "ease-in" => Easing::Cubic(0.42, 0.0, 1.0, 1.0),
                "ease-out" => Easing::Cubic(0.0, 0.0, 0.58, 1.0),
                "ease-in-out" => Easing::Cubic(0.42, 0.0, 0.58, 1.0),
                "step-start" => Easing::Steps(1, true, false),
                "step-end" => Easing::Steps(1, false, true),
                _ => return None,
            });
        }
        let Cv::Func(name, args) = c else { return None };
        match name.to_ascii_lowercase().as_str() {
            "cubic-bezier" => {
                let n: Vec<f32> = args.iter().filter_map(|c| parse_number(c, &NO_CTX)).collect();
                (n.len() == 4).then(|| Easing::Cubic(n[0].clamp(0.0, 1.0), n[1], n[2].clamp(0.0, 1.0), n[3]))
            }
            "steps" => {
                let n = args.iter().find_map(|c| parse_number(c, &NO_CTX))?.max(1.0) as u32;
                let (start, end) = match args.iter().find_map(|c| c.ident()).map(str::to_ascii_lowercase).as_deref() {
                    Some("start") | Some("jump-start") => (true, false),
                    Some("jump-both") => (true, true),
                    Some("jump-none") => (false, false),
                    _ => (false, true),
                };
                Some(Easing::Steps(n, start, end))
            }
            "linear" => {
                let mut pts: Vec<(Option<f32>, f32)> = Vec::new();
                for part in comma_split(args) {
                    let mut out = None;
                    let mut at = Vec::new();
                    for c in part {
                        match c {
                            Cv::T(Token::Percentage(p)) => at.push(p / 100.0),
                            c => out = parse_number(c, &NO_CTX).or(out),
                        }
                    }
                    let out = out?;
                    pts.push((at.first().copied(), out));
                    if let Some(b) = at.get(1) {
                        pts.push((Some(*b), out));
                    }
                }
                let n = pts.len();
                if n < 2 {
                    return None;
                }
                pts[0].0.get_or_insert(0.0);
                pts[n - 1].0.get_or_insert(1.0);
                let mut res = vec![(pts[0].0?, pts[0].1)];
                let mut i = 1;
                while i < n {
                    let j = (i..n).find(|&j| pts[j].0.is_some())?;
                    let (x0, x1) = (res.last()?.0, pts[j].0?.max(res.last()?.0));
                    for k in i..=j {
                        res.push((x0 + (x1 - x0) * (k + 1 - i) as f32 / (j + 1 - i) as f32, pts[k].1));
                    }
                    i = j + 1;
                }
                Some(Easing::Points(res))
            }
            _ => None,
        }
    }

    pub fn at(&self, x: f32) -> f32 {
        match self {
            Easing::Linear => x,
            Easing::Cubic(x1, y1, x2, y2) => {
                if x <= 0.0 || x >= 1.0 {
                    return x.clamp(0.0, 1.0);
                }
                let b = |a: f32, b: f32, t: f32| ((1.0 - 3.0 * b + 3.0 * a) * t + (3.0 * b - 6.0 * a)) * t * t + 3.0 * a * t;
                // x(t) only grows: halve the interval.
                let (mut lo, mut hi) = (0.0f32, 1.0f32);
                for _ in 0..20 {
                    let mid = (lo + hi) / 2.0;
                    if b(*x1, *x2, mid) < x {
                        lo = mid;
                    } else {
                        hi = mid;
                    }
                }
                b(*y1, *y2, (lo + hi) / 2.0)
            }
            Easing::Steps(n, start, end) => {
                let n = *n as f32;
                let jumps = match (start, end) {
                    (true, true) => n + 1.0,
                    (false, false) => (n - 1.0).max(1.0),
                    _ => n,
                };
                let k = (x * n + 1e-4).floor() + if *start { 1.0 } else { 0.0 };
                (k / jumps).clamp(0.0, 1.0)
            }
            Easing::Points(p) => {
                let i = p.iter().position(|q| q.0 > x).unwrap_or(p.len() - 1).max(1);
                let (a, b) = (p[i - 1], p[i]);
                if b.0 <= a.0 { b.1 } else { a.1 + (b.1 - a.1) * (x - a.0) / (b.0 - a.0) }
            }
        }
    }
}

const NO_CTX: LenCtx = LenCtx { font_size: 16.0, root_font_size: 16.0, vw: 0.0, vh: 0.0 };

/// A time in milliseconds; calc() works as well.
pub fn parse_time(c: &Cv) -> Option<f32> {
    // calc() knows lengths: let 1px stand for 1ms.
    fn to_px(c: &Cv) -> Cv {
        match c {
            Cv::T(Token::Dimension(v, u)) if u.eq_ignore_ascii_case("s") => Cv::T(Token::Dimension(v * 1000.0, "px".into())),
            Cv::T(Token::Dimension(v, u)) if u.eq_ignore_ascii_case("ms") => Cv::T(Token::Dimension(*v, "px".into())),
            Cv::Func(n, a) => Cv::Func(n.clone(), a.iter().map(to_px).collect()),
            Cv::Block(b, a) => Cv::Block(*b, a.iter().map(to_px).collect()),
            c => c.clone(),
        }
    }
    match c {
        Cv::T(Token::Dimension(_, u)) if u.eq_ignore_ascii_case("s") || u.eq_ignore_ascii_case("ms") => {}
        Cv::Func(..) => {}
        _ => return None,
    }
    parse_len(&to_px(c), &NO_CTX).map(|l| l.px)
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Direction {
    Normal,
    Reverse,
    Alternate,
    AlternateReverse,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Fill {
    pub before: bool,
    pub after: bool,
}

fn parse_direction(s: &str) -> Option<Direction> {
    Some(match s {
        "normal" => Direction::Normal,
        "reverse" => Direction::Reverse,
        "alternate" => Direction::Alternate,
        "alternate-reverse" => Direction::AlternateReverse,
        _ => return None,
    })
}

fn parse_fill(s: &str) -> Option<Fill> {
    let f = |before, after| Some(Fill { before, after });
    match s {
        "none" => f(false, false),
        "forwards" => f(false, true),
        "backwards" => f(true, false),
        "both" => f(true, true),
        _ => None,
    }
}

/// The `animation-*` and `transition-*` lists of a style. Shorter lists
/// repeat to the length of the names.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct AnimProps {
    names: Vec<String>,
    durations: Vec<f32>,
    delays: Vec<f32>,
    timings: Vec<Easing>,
    iterations: Vec<f32>,
    directions: Vec<Direction>,
    fills: Vec<Fill>,
    paused: Vec<bool>,
    t_props: Vec<String>,
    t_durations: Vec<f32>,
    t_delays: Vec<f32>,
    t_timings: Vec<Easing>,
}

fn cycle<T: Clone>(v: &[T], i: usize, d: T) -> T {
    if v.is_empty() { d } else { v[i % v.len()].clone() }
}

/// Timing of one animation.
#[derive(Debug, Clone, PartialEq)]
pub struct Timing {
    pub duration: f32,
    pub delay: f32,
    pub easing: Easing,
    pub iterations: f32,
    pub direction: Direction,
    pub fill: Fill,
}

impl AnimProps {
    /// Set a longhand from its value. Returns whether `name` is one.
    pub fn set(&mut self, name: &str, v: &[Cv]) -> bool {
        let parts = comma_split(v);
        let first = |p: &&[Cv]| words(p).first().map(|c| (*c).clone());
        let low = |c: &Cv| c.ident().map(str::to_ascii_lowercase);
        let times = |min: f32| parts.iter().filter_map(first).filter_map(|c| parse_time(&c)).map(|t| t.max(min)).collect::<Vec<f32>>();
        let easings = || parts.iter().filter_map(first).filter_map(|c| Easing::parse(&c)).collect::<Vec<_>>();
        match name {
            "animation-name" => {
                self.names = parts
                    .iter()
                    .filter_map(first)
                    .filter_map(|c| match &c {
                        Cv::T(Token::Str(s)) => Some(s.clone()),
                        c => c.ident().map(str::to_owned),
                    })
                    .collect()
            }
            "animation-duration" => self.durations = times(0.0),
            "animation-delay" => self.delays = times(f32::MIN),
            "animation-timing-function" => self.timings = easings(),
            "animation-iteration-count" => {
                self.iterations = parts
                    .iter()
                    .filter_map(first)
                    .filter_map(|c| if low(&c).as_deref() == Some("infinite") { Some(f32::INFINITY) } else { parse_number(&c, &NO_CTX).map(|n| n.max(0.0)) })
                    .collect()
            }
            "animation-direction" => self.directions = parts.iter().filter_map(first).filter_map(|c| parse_direction(&low(&c)?)).collect(),
            "animation-fill-mode" => self.fills = parts.iter().filter_map(first).filter_map(|c| parse_fill(&low(&c)?)).collect(),
            "animation-play-state" => self.paused = parts.iter().filter_map(first).map(|c| low(&c).as_deref() == Some("paused")).collect(),
            "transition-property" => self.t_props = parts.iter().filter_map(first).filter_map(|c| c.ident().map(|i| if i.starts_with("--") { i.to_owned() } else { i.to_ascii_lowercase() })).collect(),
            "transition-duration" => self.t_durations = times(0.0),
            "transition-delay" => self.t_delays = times(f32::MIN),
            "transition-timing-function" => self.t_timings = easings(),
            "transition-behavior" | "animation-composition" | "animation-timeline" | "animation-range" | "animation-range-start" | "animation-range-end" => {}
            _ => return false,
        }
        true
    }

    fn animations(&self) -> Vec<(String, Timing, bool)> {
        let at = |i| Timing {
            duration: cycle(&self.durations, i, 0.0),
            delay: cycle(&self.delays, i, 0.0),
            easing: cycle(&self.timings, i, EASE),
            iterations: cycle(&self.iterations, i, 1.0),
            direction: cycle(&self.directions, i, Direction::Normal),
            fill: cycle(&self.fills, i, Fill { before: false, after: false }),
        };
        self.names.iter().enumerate().filter(|(_, n)| *n != "none").map(|(i, n)| (n.clone(), at(i), cycle(&self.paused, i, false))).collect()
    }

    pub fn has_animations(&self) -> bool {
        self.names.iter().any(|n| n != "none")
    }

    pub fn has_transitions(&self) -> bool {
        let n = self.t_props.len().max(1);
        (0..n).any(|i| cycle(&self.t_durations, i, 0.0) + cycle(&self.t_delays, i, 0.0) > 0.0)
    }

    /// Duration, delay and easing with which `prop` changes (the last
    /// match counts); None if it does not transition.
    fn transition(&self, prop: &str) -> Option<(f32, f32, Easing)> {
        let covers = |p: &str| p == "all" || p == prop || (!prop.starts_with("--") && ((prop.starts_with(p) && shorthand_covers(p, prop)) || covers_group(p, prop)));
        let i = if self.t_props.is_empty() { 0 } else { self.t_props.iter().rposition(|p| covers(p.strip_prefix("-webkit-").unwrap_or(p)))? };
        let (dur, delay) = (cycle(&self.t_durations, i, 0.0), cycle(&self.t_delays, i, 0.0));
        (dur + delay > 0.0).then(|| (dur, delay, cycle(&self.t_timings, i, EASE)))
    }

    /// The value for getComputedStyle.
    pub fn serialize(&self, prop: &str) -> Option<String> {
        fn list<T>(v: &[T], d: &str, f: impl Fn(&T) -> String) -> String {
            if v.is_empty() { d.to_owned() } else { v.iter().map(f).collect::<Vec<_>>().join(", ") }
        }
        let secs = |t: &f32| format!("{}s", t / 1000.0);
        let easing = |e: &Easing| match e {
            Easing::Linear => "linear".into(),
            e if *e == EASE => "ease".into(),
            Easing::Cubic(a, b, c, d) => format!("cubic-bezier({a}, {b}, {c}, {d})"),
            Easing::Steps(n, s, e) => format!("steps({n}{})", match (s, e) { (true, true) => ", jump-both", (true, false) => ", start", (false, false) => ", jump-none", _ => "" }),
            Easing::Points(p) => format!("linear({})", p.iter().map(|(x, y)| format!("{y} {}%", x * 100.0)).collect::<Vec<_>>().join(", ")),
        };
        Some(match prop {
            "animation-name" => list(&self.names, "none", |n| n.clone()),
            "animation-duration" => list(&self.durations, "0s", secs),
            "animation-delay" => list(&self.delays, "0s", secs),
            "animation-timing-function" => list(&self.timings, "ease", easing),
            "animation-iteration-count" => list(&self.iterations, "1", |n| if n.is_infinite() { "infinite".into() } else { n.to_string() }),
            "animation-direction" => list(&self.directions, "normal", |d| {
                match d {
                    Direction::Normal => "normal",
                    Direction::Reverse => "reverse",
                    Direction::Alternate => "alternate",
                    Direction::AlternateReverse => "alternate-reverse",
                }
                .into()
            }),
            "animation-fill-mode" => list(&self.fills, "none", |f| match (f.before, f.after) { (true, true) => "both", (true, _) => "backwards", (_, true) => "forwards", _ => "none" }.into()),
            "animation-play-state" => list(&self.paused, "running", |p| if *p { "paused" } else { "running" }.into()),
            "transition-property" => list(&self.t_props, "all", |n| n.clone()),
            "transition-duration" => list(&self.t_durations, "0s", secs),
            "transition-delay" => list(&self.t_delays, "0s", secs),
            "transition-timing-function" => list(&self.t_timings, "ease", easing),
            _ => return None,
        })
    }
}

fn shorthand_covers(p: &str, prop: &str) -> bool {
    match p {
        "margin" | "padding" | "background" | "font" | "outline" | "overflow" | "mask" => prop[p.len()..].starts_with('-'),
        "border" => prop.starts_with("border-") && !prop.contains("spacing") && !prop.contains("collapse") && !prop.contains("radius"),
        "border-top" | "border-right" | "border-bottom" | "border-left" => prop[p.len()..].starts_with('-') && !prop.contains("radius"),
        _ => false,
    }
}

fn covers_group(p: &str, prop: &str) -> bool {
    match p {
        "border-color" | "border-width" | "border-style" => prop.starts_with("border-") && prop.ends_with(&p[6..]),
        "border-radius" => prop.ends_with("-radius"),
        "inset" => matches!(prop, "top" | "right" | "bottom" | "left"),
        "gap" => matches!(prop, "row-gap" | "column-gap"),
        "flex" => matches!(prop, "flex-grow" | "flex-shrink" | "flex-basis"),
        "text-decoration" => prop == "text-decoration-color",
        _ => false,
    }
}

/// Expand the `animation` and `transition` shorthands into their longhands.
pub fn expand_shorthand(name: &str, v: &[Cv], out: &mut Vec<(String, Vec<Cv>)>) {
    let is_anim = name == "animation";
    let keys: &[&str] = if is_anim { &["duration", "delay", "timing-function", "iteration-count", "direction", "fill-mode", "play-state", "name"] } else { &["duration", "delay", "timing-function", "property"] };
    let word = |s: &str| Cv::T(Token::Ident(s.into()));
    let zero = || Cv::T(Token::Dimension(0.0, "s".into()));
    let mut lists: Vec<Vec<Cv>> = vec![Vec::new(); keys.len()];
    for part in comma_split(v) {
        let mut vals: Vec<Option<Cv>> = vec![None; keys.len()];
        for c in words(part) {
            let low = c.ident().map(str::to_ascii_lowercase);
            let id = low.as_deref().unwrap_or("");
            let slot = if parse_time(c).is_some() {
                if vals[0].is_none() { 0 } else { 1 }
            } else if vals[2].is_none() && Easing::parse(c).is_some() {
                2
            } else if is_anim && vals[3].is_none() && (id == "infinite" || parse_number(c, &NO_CTX).is_some()) {
                3
            } else if is_anim && vals[4].is_none() && parse_direction(id).is_some() {
                4
            } else if is_anim && vals[5].is_none() && parse_fill(id).is_some() {
                5
            } else if is_anim && vals[6].is_none() && matches!(id, "running" | "paused") {
                6
            } else {
                keys.len() - 1
            };
            vals[slot] = Some(c.clone());
        }
        // `none` is both a fill mode and "no animation".
        for (i, val) in vals.into_iter().enumerate() {
            let val = val.unwrap_or_else(|| match (is_anim, i) {
                (_, 0 | 1) => zero(),
                (_, 2) => word("ease"),
                (true, 3) => Cv::T(Token::Number(1.0)),
                (true, 4) => word("normal"),
                (true, 5) => word("none"),
                (true, 6) => word("running"),
                (true, _) => word("none"),
                (false, _) => word("all"),
            });
            if !lists[i].is_empty() {
                lists[i].push(Cv::T(Token::Comma));
            }
            lists[i].push(val);
        }
    }
    for (k, l) in keys.iter().zip(lists) {
        out.push((format!("{name}-{k}"), l));
    }
}

// ---------------------------------------------------------------------------
// Interpolation
// ---------------------------------------------------------------------------

/// Properties that change smoothly, for `transition: all`.
const SMOOTH: &[&str] = &[
    "opacity", "transform", "translate", "rotate", "scale", "transform-origin", "filter", "color", "background-color", "background-position", "background-size",
    "border-top-color", "border-right-color", "border-bottom-color", "border-left-color", "border-top-width", "border-right-width", "border-bottom-width", "border-left-width",
    "border-top-left-radius", "border-top-right-radius", "border-bottom-right-radius", "border-bottom-left-radius",
    "box-shadow", "text-shadow", "clip-path", "outline-color", "outline-width", "outline-offset", "visibility", "z-index", "-webkit-text-fill-color", "text-decoration-color",
    "width", "height", "min-width", "min-height", "max-width", "max-height", "top", "right", "bottom", "left",
    "margin-top", "margin-right", "margin-bottom", "margin-left", "padding-top", "padding-right", "padding-bottom", "padding-left",
    "font-size", "font-weight", "line-height", "letter-spacing", "word-spacing", "text-indent", "row-gap", "column-gap",
    "flex-grow", "flex-shrink", "flex-basis", "object-position",
];

/// Changing these needs no layout and does not reach descendants through
/// inheritance: the boxes can be patched directly.
fn is_direct(p: &str) -> bool {
    matches!(
        p,
        "opacity" | "transform" | "translate" | "rotate" | "scale" | "transform-origin" | "filter" | "background-color" | "background-position" | "background-size" | "background-image"
            | "background-repeat" | "background-clip" | "background-origin" | "box-shadow" | "clip-path" | "outline-color" | "outline-width" | "outline-offset" | "z-index" | "object-position"
            | "mask-image" | "mask-size" | "mask-position"
    ) || (p.starts_with("border-") && (p.ends_with("-color") || p.ends_with("-radius")))
}

#[derive(Debug, Clone, PartialEq)]
enum Val {
    Num(f32),
    Lens(Vec<Len>),
    Auto,
    Pairs(Vec<(Len, Len)>),
    Col(Color),
    Shadows(Vec<BoxShadow>),
    Texts(Vec<(Color, f32, f32, f32)>),
    Filters(Vec<Filter>),
    Clip(Option<Arc<ClipPath>>),
    Transform(Vec<TransformFn>),
    /// Shown or hidden: shown during the whole change.
    Vis(bool),
    Size(Vec<BackgroundSize>),
    Line(LineHeight),
}

fn side(n: &str) -> usize {
    if n.contains("top") { 0 } else if n.contains("right") { 1 } else if n.contains("bottom") { 2 } else { 3 }
}

fn corner(n: &str) -> usize {
    match n {
        "border-top-left-radius" => 0,
        "border-top-right-radius" => 1,
        "border-bottom-right-radius" => 2,
        _ => 3,
    }
}

/// The value of a property that can change smoothly.
fn get(s: &ComputedStyle, p: &str) -> Option<Val> {
    let olen = |l: Option<Len>| l.map_or(Val::Auto, |l| Val::Lens(vec![l]));
    let sized = |l: Option<Len>, keyword: bool| if keyword { Val::Auto } else { olen(l) };
    let pair = |p: (Len, Len)| Val::Pairs(vec![p]);
    Some(match p {
        "opacity" => Val::Num(s.opacity),
        "transform" => Val::Transform(s.transform_fns.as_deref().cloned().unwrap_or_default()),
        "translate" => pair(s.translate_prop.unwrap_or_default()),
        "rotate" => Val::Num(s.rotate_prop),
        "scale" => pair((Len::px(s.scale_prop.0), Len::px(s.scale_prop.1))),
        "transform-origin" => pair(s.transform_origin),
        "object-position" => pair(s.object_position),
        "filter" => Val::Filters(s.filter.as_deref().cloned().unwrap_or_default()),
        "color" => Val::Col(s.color),
        "background-color" => Val::Col(s.background_color),
        "outline-color" => Val::Col(s.outline_color.unwrap_or(s.color)),
        "text-decoration-color" => Val::Col(s.text_decoration_color.unwrap_or(s.color)),
        "-webkit-text-fill-color" => Val::Col(s.text_fill.unwrap_or(s.color)),
        "background-position" => Val::Pairs(s.background_position.clone()),
        "background-size" => Val::Size(s.background_size.clone()),
        "box-shadow" => Val::Shadows(s.box_shadow.clone()),
        "text-shadow" => Val::Texts(s.text_shadow.as_deref().cloned().unwrap_or_default()),
        "clip-path" => Val::Clip(s.clip_path.clone()),
        "visibility" => Val::Vis(!s.visibility_hidden),
        "z-index" => s.z_index.map_or(Val::Auto, |z| Val::Num(z as f32)),
        "width" => sized(s.width, s.width_fit || s.width_kw != 0),
        "height" => sized(s.height, s.height_fit),
        "min-width" => Val::Lens(vec![s.min_width]),
        "min-height" => Val::Lens(vec![s.min_height]),
        "max-width" => olen(s.max_width),
        "max-height" => olen(s.max_height),
        "flex-basis" => olen(s.flex_basis),
        "top" | "right" | "bottom" | "left" => olen(s.inset[side(p)]),
        "row-gap" => Val::Lens(vec![s.row_gap]),
        "column-gap" => Val::Lens(vec![s.column_gap]),
        "text-indent" => Val::Lens(vec![s.text_indent]),
        "font-size" => Val::Num(s.font_size),
        "font-weight" => Val::Num(s.font_weight as f32),
        "letter-spacing" => Val::Num(s.letter_spacing),
        "word-spacing" => Val::Num(s.word_spacing),
        "line-height" => Val::Line(s.line_height),
        "flex-grow" => Val::Num(s.flex_grow),
        "flex-shrink" => Val::Num(s.flex_shrink),
        "outline-width" => Val::Num(s.outline_width),
        "outline-offset" => Val::Num(s.outline_offset),
        _ if p.starts_with("margin-") => olen(s.margin[side(p)]),
        _ if p.starts_with("padding-") => Val::Lens(vec![s.padding[side(p)]]),
        _ if p.starts_with("border-") && p.ends_with("-color") => Val::Col(s.border_color[side(p)].unwrap_or(s.color)),
        _ if p.starts_with("border-") && p.ends_with("-width") => Val::Num(s.border_width[side(p)]),
        _ if p.starts_with("border-") && p.ends_with("-radius") => Val::Pairs(vec![(s.border_radius[corner(p)], s.border_radius_y[corner(p)])]),
        _ => return None,
    })
}

fn set(s: &mut ComputedStyle, p: &str, v: Val) {
    match (p, v) {
        ("opacity", Val::Num(n)) => s.opacity = n.clamp(0.0, 1.0),
        ("transform", Val::Transform(f)) => s.set_transform(f),
        ("translate", Val::Pairs(l)) => s.translate_prop = (l[0] != (Len::ZERO, Len::ZERO)).then_some(l[0]),
        ("rotate", Val::Num(n)) => s.rotate_prop = n,
        ("scale", Val::Pairs(l)) => s.scale_prop = (l[0].0.px, l[0].1.px),
        ("transform-origin", Val::Pairs(l)) => s.transform_origin = l[0],
        ("object-position", Val::Pairs(l)) => s.object_position = l[0],
        ("filter", Val::Filters(f)) => s.filter = (!f.is_empty()).then(|| Arc::new(f)),
        ("color", Val::Col(c)) => s.color = c,
        ("background-color", Val::Col(c)) => s.background_color = c,
        ("outline-color", Val::Col(c)) => s.outline_color = Some(c),
        ("text-decoration-color", Val::Col(c)) => s.text_decoration_color = Some(c),
        ("-webkit-text-fill-color", Val::Col(c)) => s.text_fill = Some(c),
        ("background-position", Val::Pairs(l)) => s.background_position = l,
        ("background-size", Val::Size(l)) => s.background_size = l,
        ("box-shadow", Val::Shadows(l)) => s.box_shadow = l,
        ("text-shadow", Val::Texts(l)) => s.text_shadow = (!l.is_empty()).then(|| Arc::new(l)),
        ("clip-path", Val::Clip(c)) => s.clip_path = c,
        ("visibility", Val::Vis(v)) => s.visibility_hidden = !v,
        ("z-index", Val::Num(n)) => s.z_index = Some(n.round() as i32),
        ("width", Val::Lens(l)) => {
            s.width = Some(l[0]);
            s.width_fit = false;
            s.width_kw = 0;
        }
        ("height", Val::Lens(l)) => {
            s.height = Some(l[0]);
            s.height_fit = false;
        }
        ("min-width", Val::Lens(l)) => {
            s.min_width = l[0];
            s.min_width_auto = false;
        }
        ("min-height", Val::Lens(l)) => s.min_height = l[0],
        ("max-width", Val::Lens(l)) => s.max_width = Some(l[0]),
        ("max-height", Val::Lens(l)) => s.max_height = Some(l[0]),
        ("flex-basis", Val::Lens(l)) => s.flex_basis = Some(l[0]),
        ("top" | "right" | "bottom" | "left", Val::Lens(l)) => s.inset[side(p)] = Some(l[0]),
        ("row-gap", Val::Lens(l)) => s.row_gap = l[0],
        ("column-gap", Val::Lens(l)) => s.column_gap = l[0],
        ("text-indent", Val::Lens(l)) => s.text_indent = l[0],
        ("font-size", Val::Num(n)) => s.font_size = n.max(0.0),
        ("font-weight", Val::Num(n)) => s.font_weight = n.round().clamp(1.0, 1000.0) as u16,
        ("letter-spacing", Val::Num(n)) => s.letter_spacing = n,
        ("word-spacing", Val::Num(n)) => s.word_spacing = n,
        ("line-height", Val::Line(l)) => s.line_height = l,
        ("flex-grow", Val::Num(n)) => s.flex_grow = n.max(0.0),
        ("flex-shrink", Val::Num(n)) => s.flex_shrink = n.max(0.0),
        ("outline-width", Val::Num(n)) => s.outline_width = n.max(0.0),
        ("outline-offset", Val::Num(n)) => s.outline_offset = n,
        (_, Val::Lens(l)) if p.starts_with("margin-") => s.margin[side(p)] = Some(l[0]),
        (_, Val::Lens(l)) if p.starts_with("padding-") => s.padding[side(p)] = Len { px: l[0].px.max(0.0), pct: l[0].pct.max(0.0) },
        (_, Val::Col(c)) if p.starts_with("border-") => s.border_color[side(p)] = Some(c),
        (_, Val::Num(n)) if p.starts_with("border-") => s.border_width[side(p)] = n.max(0.0),
        (_, Val::Pairs(l)) if p.ends_with("-radius") => {
            s.border_radius[corner(p)] = l[0].0;
            s.border_radius_y[corner(p)] = l[0].1;
        }
        _ => {}
    }
}

fn num(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

fn len(a: Len, b: Len, t: f32) -> Len {
    Len { px: num(a.px, b.px, t), pct: num(a.pct, b.pct, t) }
}

fn pair(a: (Len, Len), b: (Len, Len), t: f32) -> (Len, Len) {
    (len(a.0, b.0, t), len(a.1, b.1, t))
}

/// Colours mix with premultiplied alpha.
fn color(a: Color, b: Color, t: f32) -> Color {
    let al = num(a.a as f32, b.a as f32, t).clamp(0.0, 255.0);
    if al < 0.5 {
        return Color::TRANSPARENT;
    }
    let ch = |x: u8, y: u8| (num(x as f32 * a.a as f32, y as f32 * b.a as f32, t) / al).round().clamp(0.0, 255.0) as u8;
    Color { r: ch(a.r, b.r), g: ch(a.g, b.g), b: ch(a.b, b.b), a: al.round() as u8 }
}

/// Mix two lists item by item; the shorter one is filled up with `none`
/// items made from the other's.
fn lists<T: Clone>(a: &[T], b: &[T], none: impl Fn(&T) -> T, f: impl Fn(&T, &T) -> Option<T>) -> Option<Vec<T>> {
    (0..a.len().max(b.len()))
        .map(|i| match (a.get(i), b.get(i)) {
            (Some(x), Some(y)) => f(x, y),
            (Some(x), None) => f(x, &none(x)),
            (None, Some(y)) => f(&none(y), y),
            _ => None,
        })
        .collect()
}

/// Images are filtered on the CPU and kept per filter value, so values in
/// between go in steps: a pulsing image then needs a few copies, not one
/// for every frame.
fn mix_filter(a: &Filter, b: &Filter, t: f32) -> Option<Filter> {
    let half = |v: f32| (v * 2.0).round() / 2.0;
    Some(match (a, b) {
        (Filter::Blur(x), Filter::Blur(y)) => Filter::Blur(half(num(*x, *y, t)).max(0.0)),
        (Filter::Opacity(x), Filter::Opacity(y)) => Filter::Opacity(num(*x, *y, t).clamp(0.0, 1.0)),
        (Filter::Hue(x), Filter::Hue(y)) => Filter::Hue((num(*x, *y, t) / 6.0).round() * 6.0),
        (Filter::Matrix(x), Filter::Matrix(y)) => {
            let t = (t * 16.0).round() / 16.0;
            let mut m = [0.0; 12];
            for i in 0..12 {
                m[i] = num(x[i], y[i], t);
            }
            Filter::Matrix(m)
        }
        (Filter::DropShadow(c, x, y, r), Filter::DropShadow(c2, x2, y2, r2)) => Filter::DropShadow(color(*c, *c2, t), num(*x, *x2, t), num(*y, *y2, t), half(num(*r, *r2, t)).max(0.0)),
        _ => return None,
    })
}

fn no_filter(f: &Filter) -> Filter {
    match f {
        Filter::Blur(_) => Filter::Blur(0.0),
        Filter::Opacity(_) => Filter::Opacity(1.0),
        Filter::Hue(_) => Filter::Hue(0.0),
        Filter::Matrix(_) => Filter::Matrix([1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0]),
        Filter::DropShadow(..) => Filter::DropShadow(Color::TRANSPARENT, 0.0, 0.0, 0.0),
    }
}

fn mix_transform(a: &[TransformFn], b: &[TransformFn], t: f32) -> Vec<TransformFn> {
    use TransformFn::*;
    let mut out = Vec::new();
    let n = a.len().max(b.len());
    for i in 0..n {
        let x = a.get(i).copied().unwrap_or_else(|| b[i].identity());
        let y = b.get(i).copied().unwrap_or_else(|| a[i].identity());
        out.push(match (x, y) {
            (Translate(x0, y0), Translate(x1, y1)) => Translate(len(x0, x1, t), len(y0, y1, t)),
            (Rotate(x), Rotate(y)) => Rotate(num(x, y, t)),
            (RotateX(x), RotateX(y)) => RotateX(num(x, y, t)),
            (RotateY(x), RotateY(y)) => RotateY(num(x, y, t)),
            (Scale(x0, y0), Scale(x1, y1)) => Scale(num(x0, x1, t), num(y0, y1, t)),
            (Skew(x0, y0), Skew(x1, y1)) => Skew(num(x0, x1, t), num(y0, y1, t)),
            _ => {
                // Different functions: mix what the rest of each comes to.
                let (p, q) = (TransformFn::parts(&a[i.min(a.len())..]), TransformFn::parts(&b[i.min(b.len())..]));
                let mut turn = q.rotate - p.rotate;
                if turn.abs() > 180.0 {
                    turn -= 360.0 * (turn / 360.0).round();
                }
                let sk = (num(p.skew.0, q.skew.0, t), num(p.skew.1, q.skew.1, t));
                let at = pair(p.translate, q.translate, t);
                out.push(Translate(at.0, at.1));
                out.push(Rotate(p.rotate + turn * t));
                out.push(Skew(sk.0, sk.1));
                out.push(Scale(num(p.scale.0, q.scale.0, t), num(p.scale.1, q.scale.1, t)));
                return out;
            }
        });
    }
    out
}

fn mix_clip(a: &ClipPath, b: &ClipPath, t: f32) -> Option<ClipPath> {
    let four = |a: &[Len; 4], b: &[Len; 4]| [len(a[0], b[0], t), len(a[1], b[1], t), len(a[2], b[2], t), len(a[3], b[3], t)];
    Some(match (a, b) {
        (ClipPath::Inset(a, ra), ClipPath::Inset(b, rb)) => ClipPath::Inset(four(a, b), four(ra, rb)),
        (ClipPath::Circle(Some(r), c), ClipPath::Circle(Some(r2), c2)) => ClipPath::Circle(Some(len(*r, *r2, t)), pair(*c, *c2, t)),
        (ClipPath::Circle(None, c), ClipPath::Circle(None, c2)) => ClipPath::Circle(None, pair(*c, *c2, t)),
        (ClipPath::Ellipse(Some(r), c), ClipPath::Ellipse(Some(r2), c2)) => ClipPath::Ellipse(Some(pair(*r, *r2, t)), pair(*c, *c2, t)),
        (ClipPath::Polygon(p), ClipPath::Polygon(q)) if p.len() == q.len() => ClipPath::Polygon(p.iter().zip(q).map(|(a, b)| pair(*a, *b, t)).collect()),
        _ => return None,
    })
}

fn mix(a: &Val, b: &Val, t: f32) -> Option<Val> {
    Some(match (a, b) {
        (Val::Num(a), Val::Num(b)) => Val::Num(num(*a, *b, t)),
        (Val::Lens(a), Val::Lens(b)) => Val::Lens(a.iter().zip(b).map(|(a, b)| len(*a, *b, t)).collect()),
        (Val::Pairs(a), Val::Pairs(b)) => {
            // Layer lists repeat.
            let n = a.len().max(b.len());
            if a.is_empty() || b.is_empty() {
                return None;
            }
            Val::Pairs((0..n).map(|i| pair(a[i % a.len()], b[i % b.len()], t)).collect())
        }
        (Val::Col(a), Val::Col(b)) => Val::Col(color(*a, *b, t)),
        (Val::Vis(a), Val::Vis(b)) => Val::Vis(if t <= 0.0 { *a } else if t >= 1.0 { *b } else { *a || *b }),
        (Val::Shadows(a), Val::Shadows(b)) => Val::Shadows(lists(
            a,
            b,
            |s| BoxShadow { color: Color::TRANSPARENT, x: 0.0, y: 0.0, blur: 0.0, spread: 0.0, inset: s.inset },
            |a, b| {
                (a.inset == b.inset).then(|| BoxShadow {
                    color: color(a.color, b.color, t),
                    x: num(a.x, b.x, t),
                    y: num(a.y, b.y, t),
                    blur: num(a.blur, b.blur, t).max(0.0),
                    spread: num(a.spread, b.spread, t),
                    inset: a.inset,
                })
            },
        )?),
        (Val::Texts(a), Val::Texts(b)) => Val::Texts(lists(a, b, |_| (Color::TRANSPARENT, 0.0, 0.0, 0.0), |a, b| Some((color(a.0, b.0, t), num(a.1, b.1, t), num(a.2, b.2, t), num(a.3, b.3, t).max(0.0))))?),
        (Val::Filters(a), Val::Filters(b)) => Val::Filters(lists(a, b, no_filter, |a, b| mix_filter(a, b, t))?),
        (Val::Clip(Some(a)), Val::Clip(Some(b))) => Val::Clip(Some(Arc::new(mix_clip(a, b, t)?))),
        (Val::Transform(a), Val::Transform(b)) => Val::Transform(mix_transform(a, b, t)),
        (Val::Size(a), Val::Size(b)) if a.len() == b.len() => {
            let one = |a: &BackgroundSize, b: &BackgroundSize| match (a, b) {
                (BackgroundSize::Explicit(x, y), BackgroundSize::Explicit(x2, y2)) => {
                    let o = |p: Option<Len>, q: Option<Len>| match (p, q) {
                        (Some(p), Some(q)) => Some(Some(len(p, q, t))),
                        (None, None) => Some(None),
                        _ => None,
                    };
                    Some(BackgroundSize::Explicit(o(*x, *x2)?, o(*y, *y2)?))
                }
                _ => (a == b).then_some(*a),
            };
            Val::Size(a.iter().zip(b).map(|(a, b)| one(a, b)).collect::<Option<_>>()?)
        }
        (Val::Line(LineHeight::Number(a)), Val::Line(LineHeight::Number(b))) => Val::Line(LineHeight::Number(num(*a, *b, t))),
        (Val::Line(LineHeight::Px(a)), Val::Line(LineHeight::Px(b))) => Val::Line(LineHeight::Px(num(*a, *b, t))),
        _ => return None,
    })
}

/// Put `prop` of `out` at `t` between its values in `a` and `b`.
fn mix_prop(out: &mut ComputedStyle, a: &ComputedStyle, b: &ComputedStyle, prop: &str, t: f32) {
    match (get(a, prop), get(b, prop)) {
        (Some(x), Some(y)) => {
            if let Some(v) = mix(&x, &y, t) {
                set(out, prop, v);
                return;
            }
        }
        _ => {}
    }
    copy_property(out, if t < 0.5 { a } else { b }, prop);
}

/// Mix two custom property values, if both are one number, length,
/// percentage or colour (as registered properties do).
fn mix_custom(a: &[Cv], b: &[Cv], t: f32) -> Vec<Cv> {
    let one = |v: &[Cv]| match words(v).as_slice() {
        [c] => Some((*c).clone()),
        _ => None,
    };
    if let (Some(x), Some(y)) = (one(a), one(b)) {
        match (&x, &y) {
            (Cv::T(Token::Number(p)), Cv::T(Token::Number(q))) => return vec![Cv::T(Token::Number(num(*p, *q, t)))],
            (Cv::T(Token::Percentage(p)), Cv::T(Token::Percentage(q))) => return vec![Cv::T(Token::Percentage(num(*p, *q, t)))],
            (Cv::T(Token::Dimension(p, u)), Cv::T(Token::Dimension(q, w))) if u.eq_ignore_ascii_case(w) => return vec![Cv::T(Token::Dimension(num(*p, *q, t), u.clone()))],
            _ => {
                if let (Some(Some(p)), Some(Some(q))) = (parse_color(&x), parse_color(&y)) {
                    let c = color(p, q, t);
                    return css::parse_component_values(&format!("rgba({},{},{},{})", c.r, c.g, c.b, c.a as f32 / 255.0));
                }
            }
        }
    }
    if t < 0.5 { a.to_vec() } else { b.to_vec() }
}

// ---------------------------------------------------------------------------
// Running animations
// ---------------------------------------------------------------------------

/// An element (0), its `::before` (1) or its `::after` (2).
pub type Key = (NodeId, u8);

/// `@keyframes`: (offset, declarations), sorted.
pub type Keyframes = Arc<Vec<(f32, Vec<Declaration>)>>;

/// A keyframe applied to an element.
struct Frame {
    offset: f32,
    easing: Option<Easing>,
    style: ComputedStyle,
    custom: Vec<(String, Vec<Cv>)>,
}

struct Running {
    name: String,
    /// Script animations: their number.
    id: Option<u32>,
    timing: Timing,
    start: f64,
    /// Paused at this local time.
    held: Option<f32>,
    source: Keyframes,
    frames: Vec<Frame>,
    /// Each property and the keyframes that set it.
    tracks: Vec<(String, Vec<usize>)>,
    /// Last iteration reported (None: not begun; u64::MAX: ended).
    told: Option<u64>,
}

struct Transition {
    prop: String,
    from: Arc<ComputedStyle>,
    to: Arc<ComputedStyle>,
    from_custom: Option<(Vec<Cv>, Vec<Cv>)>,
    start: f64,
    duration: f32,
    delay: f32,
    easing: Easing,
    told: u8,
}

struct Entry {
    base: Arc<ComputedStyle>,
    /// Custom properties without what animations make of them.
    plain: CustomProps,
    env: (f32, f32, f32),
    running: Vec<Running>,
    transitions: Vec<Transition>,
    shown: ComputedStyle,
    direct: bool,
    seen: u64,
}

/// Something scripts can listen for.
#[derive(Debug, Clone, PartialEq)]
pub struct AnimEvent {
    pub key: Key,
    /// `animationstart`, `transitionend`, ... or `finish` for script
    /// animations.
    pub kind: &'static str,
    /// Animation or property name.
    pub name: String,
    pub elapsed: f32,
    pub id: Option<u32>,
}

/// An animation made by `element.animate()`.
struct Script {
    id: u32,
    key: Key,
    timing: Timing,
    frames: Keyframes,
    start: f64,
    held: Option<f32>,
    done: bool,
}

/// How an element's keyframes and styles are worked out; the style engine
/// provides it.
pub trait Resolver {
    fn keyframes(&self, name: &str) -> Option<Keyframes>;
    /// `base` with `decls` applied, and the longhands and custom properties
    /// they set.
    fn apply(&self, base: &ComputedStyle, decls: &[Declaration]) -> (ComputedStyle, Vec<String>, Vec<(String, Vec<Cv>)>);
    /// What lengths depend on besides the style: viewport and root font size.
    fn env(&self) -> (f32, f32, f32);
}

/// Progress of an animation at `local` ms after its start: the position in
/// the keyframes (None: no effect now), and the iteration (None: not
/// begun, u64::MAX: over).
fn progress(t: &Timing, local: f32) -> (Option<f32>, Option<u64>) {
    let active = if t.duration == 0.0 || t.iterations == 0.0 { 0.0 } else { t.duration * t.iterations };
    let x = local - t.delay;
    let at = |it: f32, frac: f32| {
        let back = match t.direction {
            Direction::Normal => false,
            Direction::Reverse => true,
            Direction::Alternate => it as u64 % 2 == 1,
            Direction::AlternateReverse => it as u64 % 2 == 0,
        };
        if back { 1.0 - frac } else { frac }
    };
    if x < 0.0 {
        return (t.fill.before.then(|| at(0.0, 0.0)), None);
    }
    if x >= active {
        let (it, frac) = if t.iterations.is_infinite() || t.iterations.fract() == 0.0 { ((t.iterations - 1.0).max(0.0), if t.iterations == 0.0 { 0.0 } else { 1.0 }) } else { (t.iterations.floor(), t.iterations.fract()) };
        return (t.fill.after.then(|| at(it, frac)), Some(u64::MAX));
    }
    let it = (x / t.duration).floor();
    (Some(at(it, (x / t.duration - it).clamp(0.0, 1.0))), Some(it as u64))
}

impl Running {
    fn local(&self, now: f64) -> f32 {
        self.held.unwrap_or((now - self.start) as f32)
    }

    fn resolve(&mut self, base: &ComputedStyle, r: &dyn Resolver) {
        self.frames.clear();
        self.tracks.clear();
        for (offset, decls) in self.source.iter() {
            let (style, props, custom) = r.apply(base, decls);
            let easing = decls.iter().rev().find(|d| d.name.ends_with("animation-timing-function")).and_then(|d| d.value.iter().find_map(Easing::parse));
            let i = self.frames.len();
            for p in props.into_iter().chain(custom.iter().map(|c| c.0.clone())) {
                // Longhands our styles keep together.
                let p = match p.as_str() {
                    "background-position-x" | "background-position-y" => "background-position".to_owned(),
                    s if s.starts_with("-webkit-") && s != "-webkit-text-fill-color" => s[8..].to_owned(),
                    s if s.starts_with("animation") || s.starts_with("transition") => continue,
                    _ => p,
                };
                match self.tracks.iter_mut().find(|t| t.0 == p) {
                    Some(t) => {
                        if t.1.last() != Some(&i) {
                            t.1.push(i);
                        }
                    }
                    None => self.tracks.push((p, vec![i])),
                }
            }
            self.frames.push(Frame { offset: *offset, easing, style, custom });
        }
    }

    fn sample(&self, base: &ComputedStyle, plain: &CustomProps, out: &mut ComputedStyle, custom: &mut Vec<(String, Vec<Cv>)>, now: f64) {
        let Some(mut p) = progress(&self.timing, self.local(now)).0 else { return };
        if self.id.is_some() {
            // Script animations ease the whole iteration.
            p = self.timing.easing.at(p);
        }
        for (prop, idx) in &self.tracks {
            // The keyframes around p; without one at 0% or 100% the
            // element's own style stands in.
            let k = idx.iter().rposition(|&i| self.frames[i].offset <= p);
            let (a, b) = match k {
                Some(k) if p >= 1.0 && self.frames[idx[k]].offset >= 1.0 => (Some(idx[k]), Some(idx[k])),
                Some(k) => (Some(idx[k]), idx.get(k + 1).copied()),
                None => (None, idx.first().copied()),
            };
            let (oa, ob) = (a.map_or(0.0, |i| self.frames[i].offset), b.map_or(1.0, |i| self.frames[i].offset));
            let x = if ob > oa { (p - oa) / (ob - oa) } else { 1.0 };
            let easing = a.and_then(|i| self.frames[i].easing.as_ref()).unwrap_or(if self.id.is_some() { &Easing::Linear } else { &self.timing.easing });
            let t = easing.at(x);
            if prop.starts_with("--") {
                let get = |i: Option<usize>| i.and_then(|i| self.frames[i].custom.iter().find(|c| c.0 == *prop)).map(|c| c.1.clone()).or_else(|| plain.get(prop).cloned()).unwrap_or_default();
                custom.push((prop.clone(), mix_custom(&get(a), &get(b), t)));
            } else {
                mix_prop(out, a.map_or(base, |i| &self.frames[i].style), b.map_or(base, |i| &self.frames[i].style), prop, t);
            }
        }
    }
}

impl Transition {
    /// None when over.
    fn at(&self, now: f64) -> Option<f32> {
        let x = (now - self.start) as f32 - self.delay;
        if x >= self.duration {
            return None;
        }
        Some(if x <= 0.0 { 0.0 } else { self.easing.at(x / self.duration) })
    }
}

impl Entry {
    fn sample(&self, now: f64) -> (ComputedStyle, Vec<(String, Vec<Cv>)>) {
        let mut out = (*self.base).clone();
        let mut custom = Vec::new();
        for r in &self.running {
            r.sample(&self.base, &self.plain, &mut out, &mut custom, now);
        }
        for t in &self.transitions {
            if let Some(x) = t.at(now) {
                match &t.from_custom {
                    Some((a, b)) => custom.push((t.prop.clone(), mix_custom(a, b, x))),
                    None => mix_prop(&mut out, &t.from, &t.to, &t.prop, x),
                }
            }
        }
        out.finish_transform();
        (out, custom)
    }

    /// Whether anything still moves, and when (ms) it next can.
    fn next(&self, now: f64) -> Option<f64> {
        let mut at: Option<f64> = None;
        let mut add = |t: f64| at = Some(at.map_or(t, |a: f64| a.min(t)));
        for r in &self.running {
            if r.held.is_some() || r.frames.is_empty() {
                continue;
            }
            match progress(&r.timing, r.local(now)).1 {
                None => add(r.start + r.timing.delay as f64),
                Some(u64::MAX) if r.told == Some(u64::MAX) => {}
                Some(_) => add(now),
            }
        }
        for t in &self.transitions {
            add(if now < t.start + t.delay as f64 { t.start + t.delay as f64 } else { now });
        }
        at
    }

    fn update_direct(&mut self) {
        self.direct = self.running.iter().all(|r| r.tracks.iter().all(|t| is_direct(&t.0))) && self.transitions.iter().all(|t| is_direct(&t.prop));
    }
}

/// A sample that differs from the last one.
pub struct Changed {
    pub key: Key,
    /// The new style, or None if the element must be restyled (inherited,
    /// custom or layout properties changed).
    pub style: Option<ComputedStyle>,
    /// Custom properties changed, so the cascade has to run again.
    pub cascade: bool,
}

#[derive(Default)]
pub struct Animator {
    entries: HashMap<Key, Entry>,
    scripts: Vec<Script>,
    next_id: u32,
    /// Milliseconds on the page's clock.
    now: f64,
    pass: u64,
    events: Vec<AnimEvent>,
}

impl Animator {
    pub fn set_now(&mut self, now: f64) {
        self.now = self.now.max(now);
    }

    pub fn now(&self) -> f64 {
        self.now
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty() && self.scripts.is_empty()
    }

    /// The animations and properties at work on an element, for the log.
    pub fn describe(&self, key: Key) -> String {
        let Some(e) = self.entries.get(&key) else { return String::new() };
        let mut out: Vec<String> = e.running.iter().map(|r| format!("{}: {}", r.name, r.tracks.iter().map(|t| t.0.as_str()).collect::<Vec<_>>().join(" "))).collect();
        out.extend(e.transitions.iter().map(|t| format!("-> {}", t.prop)));
        out.join("; ")
    }

    /// Whether anything runs on the element or its pseudo-elements.
    pub fn has_node(&self, n: NodeId) -> bool {
        !self.is_empty() && ((0..3).any(|k| self.entries.contains_key(&(n, k))) || self.scripts.iter().any(|s| s.key.0 == n))
    }

    /// A restyle pass begins; [`Animator::end_pass`] drops what was not
    /// styled in it (removed or `display: none`).
    pub fn begin_pass(&mut self) {
        self.pass += 1;
    }

    pub fn end_pass(&mut self) {
        let pass = self.pass;
        self.entries.retain(|_, e| e.seen == pass);
    }

    /// The style to show now for an element whose cascade has not changed.
    /// None: it has to be computed (nothing runs here, or custom
    /// properties do).
    pub fn resample(&mut self, key: Key) -> Option<ComputedStyle> {
        let now = self.now;
        let e = self.entries.get_mut(&key)?;
        let (s, custom) = e.sample(now);
        if !custom.is_empty() {
            return None;
        }
        e.seen = self.pass;
        e.shown = s.clone();
        Some(s)
    }

    pub fn has(&self, key: Key) -> bool {
        self.entries.contains_key(&key)
    }

    /// Current values of animated custom properties, which take part in
    /// computing the base style.
    pub fn custom_overrides(&self, key: Key) -> Vec<(String, Vec<Cv>)> {
        match self.entries.get(&key) {
            Some(e) if !e.direct => e.sample(self.now).1,
            _ => Vec::new(),
        }
    }

    /// Whether `style` can start something or something runs already.
    pub fn concerns(&self, key: Key, base: &ComputedStyle) -> bool {
        base.anim.as_ref().is_some_and(|a| a.has_animations() || a.has_transitions()) || self.entries.contains_key(&key) || self.scripts.iter().any(|s| s.key == key)
    }

    /// Take a freshly computed style (without animations) and return the
    /// one to show. `prev`: the style shown before, if transitions may
    /// start from it; `plain`: the custom properties without
    /// [`Animator::custom_overrides`].
    pub fn update(&mut self, key: Key, base: ComputedStyle, plain: CustomProps, prev: Option<&ComputedStyle>, r: &dyn Resolver) -> ComputedStyle {
        let now = self.now;
        let props = base.anim.clone();
        let mut entry = self.entries.remove(&key);
        let env = r.env();
        let old_base = entry.as_ref().map(|e| e.base.clone());
        let old_plain = entry.as_ref().map(|e| e.plain.clone());
        let base_same = entry.as_ref().is_some_and(|e| *e.base == base && e.env == env);
        let base = if base_same { entry.as_ref().unwrap().base.clone() } else { Arc::new(base) };

        // Transitions.
        let mut transitions = entry.as_mut().map(|e| std::mem::take(&mut e.transitions)).unwrap_or_default();
        transitions.retain(|t| t.at(now).is_some());
        let before: Option<&ComputedStyle> = if prev.is_some() { old_base.as_deref().or(prev) } else { None };
        if let (false, Some(before)) = (base_same, before) {
            let spec = props.as_deref();
            let spec = spec.filter(|p| p.has_transitions());
            let mut from: Option<Arc<ComputedStyle>> = None;
            for prop in SMOOTH {
                let (Some(old), Some(new)) = (get(before, prop), get(&base, prop)) else { continue };
                let running = transitions.iter().position(|t| t.prop == *prop);
                if old == new && running.is_none() {
                    continue;
                }
                if running.is_some_and(|i| get(&transitions[i].to, prop).as_ref() == Some(&new)) {
                    continue; // on its way there already
                }
                let Some((mut dur, delay, easing)) = spec.and_then(|s| s.transition(prop)) else {
                    if let Some(i) = running {
                        transitions.remove(i);
                    }
                    continue;
                };
                let mut start_style = None;
                if let Some(i) = running {
                    let t = transitions.remove(i);
                    let x = t.at(now).unwrap_or(1.0);
                    // Going back takes only as long as was spent going.
                    if get(&t.from, prop).as_ref() == Some(&new) {
                        dur *= x.abs().clamp(0.0, 1.0);
                    }
                    let mut s = (*t.to).clone();
                    mix_prop(&mut s, &t.from, &t.to, prop, x);
                    start_style = Some(Arc::new(s));
                }
                let start_style = start_style.unwrap_or_else(|| from.get_or_insert_with(|| Arc::new(before.clone())).clone());
                let (Some(a), Some(b)) = (get(&start_style, prop), get(&base, prop)) else { continue };
                if a == b || mix(&a, &b, 0.5).is_none() {
                    continue;
                }
                transitions.push(Transition { prop: (*prop).into(), from: start_style, to: base.clone(), from_custom: None, start: now, duration: dur, delay, easing, told: 0 });
            }
            // Custom properties named in the list.
            if let Some(s) = spec {
                for p in s.t_props.iter().filter(|p| p.starts_with("--")) {
                    let (Some(a), Some(b)) = (old_plain.as_ref().unwrap_or(&before.custom).get(p), plain.get(p)) else { continue };
                    if a != b && !transitions.iter().any(|t| t.prop == *p) {
                        if let Some((duration, delay, easing)) = s.transition(p) {
                            transitions.push(Transition { prop: p.clone(), from: base.clone(), to: base.clone(), from_custom: Some((a.clone(), b.clone())), start: now, duration, delay, easing, told: 0 });
                        }
                    }
                }
            }
        }

        // CSS animations: those that keep their name go on.
        let mut old = entry.as_mut().map(|e| std::mem::take(&mut e.running)).unwrap_or_default();
        let mut running: Vec<Running> = Vec::new();
        for (name, timing, paused) in props.as_deref().map(|p| p.animations()).unwrap_or_default() {
            let Some(source) = r.keyframes(&name) else { continue };
            let mut run = match old.iter().position(|o| o.id.is_none() && o.name == name) {
                Some(i) => old.remove(i),
                None => Running { name, id: None, timing: timing.clone(), start: now, held: None, source: source.clone(), frames: Vec::new(), tracks: Vec::new(), told: None },
            };
            run.timing = timing;
            match (paused, run.held) {
                (true, None) => run.held = Some((now - run.start) as f32),
                (false, Some(h)) => {
                    run.start = now - h as f64;
                    run.held = None;
                }
                _ => {}
            }
            if !Arc::ptr_eq(&run.source, &source) {
                run.source = source;
                run.frames.clear();
            }
            running.push(run);
        }
        for s in self.scripts.iter().filter(|s| s.key == key) {
            let mut run = match old.iter().position(|o| o.id == Some(s.id)) {
                Some(i) => old.remove(i),
                None => Running { name: String::new(), id: Some(s.id), timing: s.timing.clone(), start: s.start, held: s.held, source: s.frames.clone(), frames: Vec::new(), tracks: Vec::new(), told: None },
            };
            run.start = s.start;
            run.held = s.held;
            run.timing = s.timing.clone();
            running.push(run);
        }
        for run in &mut running {
            if run.frames.is_empty() || !base_same {
                run.resolve(&base, r);
            }
        }
        if running.is_empty() && transitions.is_empty() {
            return Arc::try_unwrap(base).unwrap_or_else(|b| (*b).clone());
        }
        let mut e = Entry { shown: (*base).clone(), base, plain, env, running, transitions, direct: false, seen: self.pass };
        e.update_direct();
        let (shown, _) = e.sample(now);
        e.shown = shown.clone();
        self.entries.insert(key, e);
        shown
    }

    /// Advance to the current time: what now looks different.
    pub fn tick(&mut self) -> Vec<Changed> {
        let now = self.now;
        self.collect_events();
        let mut out = Vec::new();
        for (key, e) in &mut self.entries {
            let over = e.transitions.iter().any(|t| t.at(now).is_none());
            if over {
                let n = e.transitions.len();
                e.transitions.retain(|t| t.at(now).is_some());
                debug_assert!(e.transitions.len() < n);
            }
            let (style, custom) = e.sample(now);
            if !custom.is_empty() {
                out.push(Changed { key: *key, style: None, cascade: true });
            } else if style != e.shown {
                let direct = e.direct;
                e.shown = style.clone();
                out.push(Changed { key: *key, style: direct.then_some(style), cascade: false });
            }
            if over {
                e.update_direct();
            }
        }
        // One that ended and awaits a restyle stays until then: it knows
        // the style that the element arrived at.
        let waiting: Vec<Key> = out.iter().filter(|c| c.style.is_none()).map(|c| c.key).collect();
        self.entries.retain(|k, e| !e.running.is_empty() || !e.transitions.is_empty() || waiting.contains(k));
        out
    }

    fn collect_events(&mut self) {
        let now = self.now;
        for (key, e) in &mut self.entries {
            let mut tell = |kind, name: &str, elapsed: f32| self.events.push(AnimEvent { key: *key, kind, name: name.to_owned(), elapsed: elapsed / 1000.0, id: None });
            for r in e.running.iter_mut().filter(|r| r.id.is_none()) {
                let it = progress(&r.timing, r.local(now)).1;
                if it == r.told {
                    continue;
                }
                let d = r.timing.duration;
                if r.told.is_none() {
                    tell("animationstart", &r.name, (-r.timing.delay).clamp(0.0, d * r.timing.iterations.min(1e9)));
                }
                match it {
                    Some(u64::MAX) => tell("animationend", &r.name, d * r.timing.iterations),
                    Some(n) if n > 0 && r.told.is_some() => tell("animationiteration", &r.name, d * n as f32),
                    _ => {}
                }
                r.told = it;
            }
            for t in &mut e.transitions {
                let started = now >= t.start + t.delay as f64;
                if t.told == 0 {
                    tell("transitionrun", &t.prop, 0.0);
                    t.told = 1;
                }
                if t.told == 1 && started {
                    tell("transitionstart", &t.prop, 0.0);
                    t.told = 2;
                }
                if t.at(now).is_none() {
                    tell("transitionend", &t.prop, t.duration);
                }
            }
        }
        // Script animations finish by the clock, shown or not.
        for s in &mut self.scripts {
            if !s.done && s.held.is_none() && progress(&s.timing, (now - s.start) as f32).1 == Some(u64::MAX) {
                s.done = true;
                self.events.push(AnimEvent { key: s.key, kind: "finish", name: String::new(), elapsed: 0.0, id: Some(s.id) });
            }
        }
        // Without a forwards fill they are over; others stay in effect.
        self.scripts.retain(|s| !s.done || s.timing.fill.after);
        for e in self.entries.values_mut() {
            for r in e.running.iter_mut().filter(|r| r.id.is_some()) {
                r.told = progress(&r.timing, r.local(now)).1;
            }
        }
    }

    pub fn take_events(&mut self) -> Vec<AnimEvent> {
        std::mem::take(&mut self.events)
    }

    /// When [`Animator::tick`] is next worth calling (None: nothing moves).
    pub fn next(&self) -> Option<f64> {
        let mut at: Option<f64> = None;
        for t in self.entries.values().filter_map(|e| e.next(self.now)).chain(self.scripts.iter().filter(|s| !s.done && s.held.is_none()).map(|s| {
            let end = s.start + (s.timing.delay + s.timing.duration * s.timing.iterations) as f64;
            if end.is_finite() { end.max(self.now) } else { f64::MAX }
        })) {
            at = Some(at.map_or(t, |a| a.min(t)));
        }
        at.filter(|t| *t < f64::MAX)
    }

    // ------------------------------------------------------------------
    // element.animate()
    // ------------------------------------------------------------------

    /// Start a script animation; the element must be restyled after this.
    pub fn start(&mut self, key: Key, keyframes: &str, timing: Timing) -> u32 {
        let sheet = css::parse_stylesheet(&format!("@keyframes a{{{keyframes}}}"));
        let frames = sheet.keyframes.into_iter().next().map(|k| k.frames).unwrap_or_default();
        self.next_id += 1;
        self.scripts.push(Script { id: self.next_id, key, timing, frames, start: self.now, held: None, done: false });
        self.next_id
    }

    /// `op`: "cancel", "pause", "play", "finish" or "seek" (to `value` ms).
    /// Returns the element, which must be restyled.
    pub fn control(&mut self, id: u32, op: &str, value: f32) -> Option<NodeId> {
        let now = self.now;
        let i = self.scripts.iter().position(|s| s.id == id)?;
        let s = &mut self.scripts[i];
        let node = s.key.0;
        let end = s.timing.delay + s.timing.duration * s.timing.iterations;
        let local = s.held.unwrap_or((now - s.start) as f32);
        match op {
            "cancel" => {
                self.scripts.remove(i);
            }
            "pause" => s.held = Some(local.min(end)),
            "play" => {
                let from = if local >= end { 0.0 } else { local };
                s.held = None;
                s.done = false;
                s.start = now - from as f64;
            }
            "finish" if end.is_finite() => {
                s.held = None;
                s.start = now - end as f64;
            }
            "seek" => {
                s.done = false;
                if s.held.is_some() {
                    s.held = Some(value);
                } else {
                    s.start = now - value as f64;
                }
            }
            _ => {}
        }
        Some(node)
    }

    /// Local time of a script animation in ms.
    pub fn current_time(&self, id: u32) -> Option<f32> {
        let s = self.scripts.iter().find(|s| s.id == id)?;
        Some(s.held.unwrap_or((self.now - s.start) as f32).min(s.timing.delay + s.timing.duration * s.timing.iterations))
    }
}

/// Timing of `element.animate()`, from its options as strings and numbers.
pub fn script_timing(duration: f32, delay: f32, iterations: f32, easing: &str, direction: &str, fill: &str) -> Timing {
    Timing {
        duration: duration.max(0.0),
        delay,
        easing: css::parse_component_values(easing).iter().find_map(Easing::parse).unwrap_or(Easing::Linear),
        iterations: if iterations.is_nan() { 1.0 } else { iterations.max(0.0) },
        direction: parse_direction(direction).unwrap_or(Direction::Normal),
        fill: parse_fill(fill).unwrap_or(Fill { before: false, after: false }),
    }
}
