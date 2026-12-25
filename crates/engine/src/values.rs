// SPDX-License-Identifier: AGPL-3.0-or-later
//! CSS value types and parsing helpers (lengths, colours, calc()).

use crate::css::{Cv, Token};

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Color {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

impl Color {
    pub const BLACK: Color = Color { r: 0, g: 0, b: 0, a: 255 };
    pub const WHITE: Color = Color { r: 255, g: 255, b: 255, a: 255 };
    pub const TRANSPARENT: Color = Color { r: 0, g: 0, b: 0, a: 0 };

    pub const fn rgb(r: u8, g: u8, b: u8) -> Color {
        Color { r, g, b, a: 255 }
    }
    pub const fn rgba(r: u8, g: u8, b: u8, a: u8) -> Color {
        Color { r, g, b, a }
    }
    pub fn is_transparent(&self) -> bool {
        self.a == 0
    }
    pub fn with_alpha_mul(self, f: f32) -> Color {
        Color { a: (self.a as f32 * f).round().clamp(0.0, 255.0) as u8, ..self }
    }
    pub fn to_f32(self) -> [f32; 4] {
        [self.r as f32 / 255.0, self.g as f32 / 255.0, self.b as f32 / 255.0, self.a as f32 / 255.0]
    }
}

/// A length that may contain a percentage part: `px + pct% of base`.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Len {
    pub px: f32,
    pub pct: f32,
}

impl Len {
    pub const ZERO: Len = Len { px: 0.0, pct: 0.0 };
    pub const fn px(px: f32) -> Len {
        Len { px, pct: 0.0 }
    }
    pub const fn pct(pct: f32) -> Len {
        Len { px: 0.0, pct }
    }
    pub fn resolve(&self, base: f32) -> f32 {
        self.px + self.pct * base / 100.0
    }
    /// Resolve against a possibly indefinite base (percentages become 0 / auto).
    pub fn resolve_opt(&self, base: Option<f32>) -> Option<f32> {
        if self.pct != 0.0 {
            base.map(|b| self.resolve(b))
        } else {
            Some(self.px)
        }
    }
    pub fn has_pct(&self) -> bool {
        self.pct != 0.0
    }
}

/// Context needed to turn relative units into pixels.
#[derive(Debug, Clone, Copy)]
pub struct LenCtx {
    pub font_size: f32,
    pub root_font_size: f32,
    pub vw: f32,
    pub vh: f32,
}

pub fn unit_to_px(v: f32, unit: &str, ctx: &LenCtx) -> Option<f32> {
    Some(match unit {
        "px" => v,
        "em" => v * ctx.font_size,
        "rem" => v * ctx.root_font_size,
        "ex" => v * ctx.font_size * 0.5,
        "ch" => v * ctx.font_size * 0.55,
        "cap" => v * ctx.font_size * 0.7,
        "ic" => v * ctx.font_size,
        "lh" => v * ctx.font_size * 1.2,
        "rlh" => v * ctx.root_font_size * 1.2,
        "pt" => v * 96.0 / 72.0,
        "pc" => v * 16.0,
        "in" => v * 96.0,
        "cm" => v * 96.0 / 2.54,
        "mm" => v * 96.0 / 25.4,
        "q" => v * 96.0 / 101.6,
        "vw" | "svw" | "lvw" | "dvw" | "cqw" | "vi" => v * ctx.vw / 100.0,
        "vh" | "svh" | "lvh" | "dvh" | "cqh" | "vb" => v * ctx.vh / 100.0,
        "vmin" | "svmin" | "dvmin" | "lvmin" => v * ctx.vw.min(ctx.vh) / 100.0,
        "vmax" | "svmax" | "dvmax" | "lvmax" => v * ctx.vw.max(ctx.vh) / 100.0,
        _ => return None,
    })
}

/// Non-whitespace component values.
pub fn words(v: &[Cv]) -> Vec<&Cv> {
    v.iter().filter(|c| !c.is_ws()).collect()
}

/// Split on top-level commas.
pub fn comma_split(v: &[Cv]) -> Vec<&[Cv]> {
    v.split(|c| matches!(c, Cv::T(Token::Comma))).collect()
}

#[derive(Debug, Clone, Copy)]
enum CalcVal {
    Num(f32),
    Len(Len),
}

impl CalcVal {
    fn as_len(self) -> Len {
        match self {
            CalcVal::Num(n) => Len::px(n),
            CalcVal::Len(l) => l,
        }
    }
}

fn calc_term(c: &Cv, ctx: &LenCtx) -> Option<CalcVal> {
    match c {
        Cv::T(Token::Number(n)) => Some(CalcVal::Num(*n)),
        // Large enough for any use ("as round as possible"), and finite.
        Cv::T(Token::Ident(i)) if i.eq_ignore_ascii_case("infinity") => Some(CalcVal::Num(1e6)),
        Cv::T(Token::Ident(i)) if i.eq_ignore_ascii_case("-infinity") => Some(CalcVal::Num(-1e6)),
        Cv::T(Token::Ident(i)) if i.eq_ignore_ascii_case("pi") => Some(CalcVal::Num(std::f32::consts::PI)),
        Cv::T(Token::Ident(i)) if i.eq_ignore_ascii_case("e") => Some(CalcVal::Num(std::f32::consts::E)),
        Cv::T(Token::Percentage(p)) => Some(CalcVal::Len(Len::pct(*p))),
        Cv::T(Token::Dimension(v, u)) => Some(CalcVal::Len(Len::px(unit_to_px(*v, u, ctx)?))),
        Cv::Block('(', inner) => calc_sum(inner, ctx),
        Cv::Func(name, args) => match name.as_str() {
            "calc" | "-webkit-calc" => calc_sum(args, ctx),
            "min" | "max" | "clamp" => {
                let vals: Vec<CalcVal> =
                    comma_split(args).into_iter().filter_map(|a| calc_sum(a, ctx)).collect();
                if vals.is_empty() {
                    return None;
                }
                let all_num = vals.iter().all(|v| matches!(v, CalcVal::Num(_)));
                let lens: Vec<Len> = vals.iter().map(|v| v.as_len()).collect();
                let pure = lens.iter().all(|l| !l.has_pct());
                let pick = if name == "clamp" && lens.len() == 3 {
                    if pure {
                        Len::px(lens[1].px.clamp(lens[0].px, lens[2].px.max(lens[0].px)))
                    } else {
                        lens[1]
                    }
                } else if pure {
                    let f = if name == "min" { f32::min } else { f32::max };
                    Len::px(lens.iter().map(|l| l.px).fold(lens[0].px, f))
                } else {
                    // Mixed percentages cannot be resolved yet: prefer the
                    // percentage-based value, which adapts to the container.
                    *lens.iter().find(|l| l.has_pct()).unwrap()
                };
                if all_num {
                    Some(CalcVal::Num(pick.px))
                } else {
                    Some(CalcVal::Len(pick))
                }
            }
            _ => None,
        },
        _ => None,
    }
}

fn calc_product(items: &[&Cv], ctx: &LenCtx) -> Option<CalcVal> {
    let mut acc = calc_term(items.first()?, ctx)?;
    let mut i = 1;
    while i + 1 < items.len() + 1 && i < items.len() {
        let op = items[i];
        let rhs = calc_term(items.get(i + 1)?, ctx)?;
        acc = match (op, acc, rhs) {
            (Cv::T(Token::Delim('*')), CalcVal::Num(a), CalcVal::Num(b)) => CalcVal::Num(a * b),
            (Cv::T(Token::Delim('*')), CalcVal::Len(l), CalcVal::Num(b))
            | (Cv::T(Token::Delim('*')), CalcVal::Num(b), CalcVal::Len(l)) => {
                CalcVal::Len(Len { px: l.px * b, pct: l.pct * b })
            }
            (Cv::T(Token::Delim('/')), CalcVal::Num(a), CalcVal::Num(b)) if b != 0.0 => CalcVal::Num(a / b),
            (Cv::T(Token::Delim('/')), CalcVal::Len(l), CalcVal::Num(b)) if b != 0.0 => {
                CalcVal::Len(Len { px: l.px / b, pct: l.pct / b })
            }
            _ => return None,
        };
        i += 2;
    }
    Some(acc)
}

fn calc_sum(v: &[Cv], ctx: &LenCtx) -> Option<CalcVal> {
    // Split into terms on whitespace-surrounded + and -.
    let items = words(v);
    let mut terms: Vec<(f32, Vec<&Cv>)> = vec![(1.0, Vec::new())];
    for c in items {
        match c {
            Cv::T(Token::Delim('+')) => terms.push((1.0, Vec::new())),
            Cv::T(Token::Delim('-')) => terms.push((-1.0, Vec::new())),
            // A signed number following a term ("10px -5px") is a tokenizer artifact; treat as sum.
            Cv::T(Token::Number(n)) if *n < 0.0 && !terms.last().unwrap().1.is_empty()
                && !matches!(terms.last().unwrap().1.last(), Some(Cv::T(Token::Delim(_)))) =>
            {
                terms.push((1.0, vec![c]));
            }
            other => terms.last_mut().unwrap().1.push(other),
        }
    }
    let mut num: Option<f32> = None;
    let mut len: Option<Len> = None;
    for (sign, t) in terms {
        if t.is_empty() {
            return None;
        }
        match calc_product(&t, ctx)? {
            CalcVal::Num(n) => *num.get_or_insert(0.0) += sign * n,
            CalcVal::Len(l) => {
                let e = len.get_or_insert(Len::ZERO);
                e.px += sign * l.px;
                e.pct += sign * l.pct;
            }
        }
    }
    match (num, len) {
        (Some(n), None) => Some(CalcVal::Num(n)),
        (None, Some(l)) => Some(CalcVal::Len(l)),
        // Unitless zero mixed with lengths.
        (Some(n), Some(l)) => Some(CalcVal::Len(Len { px: l.px + n, pct: l.pct })),
        _ => None,
    }
}

/// Parse a single length-percentage value.
pub fn parse_len(c: &Cv, ctx: &LenCtx) -> Option<Len> {
    match c {
        Cv::T(Token::Number(n)) if *n == 0.0 => Some(Len::ZERO),
        Cv::T(Token::Number(_)) => None,
        Cv::T(Token::Percentage(p)) => Some(Len::pct(*p)),
        Cv::T(Token::Dimension(v, u)) => unit_to_px(*v, u, ctx).map(Len::px),
        Cv::Func(..) => match calc_term(c, ctx)? {
            CalcVal::Len(l) => Some(l),
            CalcVal::Num(n) if n == 0.0 => Some(Len::ZERO),
            CalcVal::Num(_) => None,
        },
        _ => None,
    }
}

/// Parse a plain number (accepting calc()).
pub fn parse_number(c: &Cv, ctx: &LenCtx) -> Option<f32> {
    match c {
        Cv::T(Token::Number(n)) => Some(*n),
        Cv::Func(..) => match calc_term(c, ctx)? {
            CalcVal::Num(n) => Some(n),
            _ => None,
        },
        _ => None,
    }
}

// ---------------------------------------------------------------------------
// Colours
// ---------------------------------------------------------------------------

const NAMED_COLORS: &[(&str, u32)] = &[
    ("aliceblue", 0xf0f8ff), ("antiquewhite", 0xfaebd7), ("aqua", 0x00ffff), ("aquamarine", 0x7fffd4),
    ("azure", 0xf0ffff), ("beige", 0xf5f5dc), ("bisque", 0xffe4c4), ("black", 0x000000),
    ("blanchedalmond", 0xffebcd), ("blue", 0x0000ff), ("blueviolet", 0x8a2be2), ("brown", 0xa52a2a),
    ("burlywood", 0xdeb887), ("cadetblue", 0x5f9ea0), ("chartreuse", 0x7fff00), ("chocolate", 0xd2691e),
    ("coral", 0xff7f50), ("cornflowerblue", 0x6495ed), ("cornsilk", 0xfff8dc), ("crimson", 0xdc143c),
    ("cyan", 0x00ffff), ("darkblue", 0x00008b), ("darkcyan", 0x008b8b), ("darkgoldenrod", 0xb8860b),
    ("darkgray", 0xa9a9a9), ("darkgreen", 0x006400), ("darkgrey", 0xa9a9a9), ("darkkhaki", 0xbdb76b),
    ("darkmagenta", 0x8b008b), ("darkolivegreen", 0x556b2f), ("darkorange", 0xff8c00),
    ("darkorchid", 0x9932cc), ("darkred", 0x8b0000), ("darksalmon", 0xe9967a),
    ("darkseagreen", 0x8fbc8f), ("darkslateblue", 0x483d8b), ("darkslategray", 0x2f4f4f),
    ("darkslategrey", 0x2f4f4f), ("darkturquoise", 0x00ced1), ("darkviolet", 0x9400d3),
    ("deeppink", 0xff1493), ("deepskyblue", 0x00bfff), ("dimgray", 0x696969), ("dimgrey", 0x696969),
    ("dodgerblue", 0x1e90ff), ("firebrick", 0xb22222), ("floralwhite", 0xfffaf0),
    ("forestgreen", 0x228b22), ("fuchsia", 0xff00ff), ("gainsboro", 0xdcdcdc), ("ghostwhite", 0xf8f8ff),
    ("gold", 0xffd700), ("goldenrod", 0xdaa520), ("gray", 0x808080), ("grey", 0x808080),
    ("green", 0x008000), ("greenyellow", 0xadff2f), ("honeydew", 0xf0fff0), ("hotpink", 0xff69b4),
    ("indianred", 0xcd5c5c), ("indigo", 0x4b0082), ("ivory", 0xfffff0), ("khaki", 0xf0e68c),
    ("lavender", 0xe6e6fa), ("lavenderblush", 0xfff0f5), ("lawngreen", 0x7cfc00),
    ("lemonchiffon", 0xfffacd), ("lightblue", 0xadd8e6), ("lightcoral", 0xf08080),
    ("lightcyan", 0xe0ffff), ("lightgoldenrodyellow", 0xfafad2), ("lightgray", 0xd3d3d3),
    ("lightgreen", 0x90ee90), ("lightgrey", 0xd3d3d3), ("lightpink", 0xffb6c1),
    ("lightsalmon", 0xffa07a), ("lightseagreen", 0x20b2aa), ("lightskyblue", 0x87cefa),
    ("lightslategray", 0x778899), ("lightslategrey", 0x778899), ("lightsteelblue", 0xb0c4de),
    ("lightyellow", 0xffffe0), ("lime", 0x00ff00), ("limegreen", 0x32cd32), ("linen", 0xfaf0e6),
    ("magenta", 0xff00ff), ("maroon", 0x800000), ("mediumaquamarine", 0x66cdaa),
    ("mediumblue", 0x0000cd), ("mediumorchid", 0xba55d3), ("mediumpurple", 0x9370db),
    ("mediumseagreen", 0x3cb371), ("mediumslateblue", 0x7b68ee), ("mediumspringgreen", 0x00fa9a),
    ("mediumturquoise", 0x48d1cc), ("mediumvioletred", 0xc71585), ("midnightblue", 0x191970),
    ("mintcream", 0xf5fffa), ("mistyrose", 0xffe4e1), ("moccasin", 0xffe4b5),
    ("navajowhite", 0xffdead), ("navy", 0x000080), ("oldlace", 0xfdf5e6), ("olive", 0x808000),
    ("olivedrab", 0x6b8e23), ("orange", 0xffa500), ("orangered", 0xff4500), ("orchid", 0xda70d6),
    ("palegoldenrod", 0xeee8aa), ("palegreen", 0x98fb98), ("paleturquoise", 0xafeeee),
    ("palevioletred", 0xdb7093), ("papayawhip", 0xffefd5), ("peachpuff", 0xffdab9), ("peru", 0xcd853f),
    ("pink", 0xffc0cb), ("plum", 0xdda0dd), ("powderblue", 0xb0e0e6), ("purple", 0x800080),
    ("rebeccapurple", 0x663399), ("red", 0xff0000), ("rosybrown", 0xbc8f8f), ("royalblue", 0x4169e1),
    ("saddlebrown", 0x8b4513), ("salmon", 0xfa8072), ("sandybrown", 0xf4a460), ("seagreen", 0x2e8b57),
    ("seashell", 0xfff5ee), ("sienna", 0xa0522d), ("silver", 0xc0c0c0), ("skyblue", 0x87ceeb),
    ("slateblue", 0x6a5acd), ("slategray", 0x708090), ("slategrey", 0x708090), ("snow", 0xfffafa),
    ("springgreen", 0x00ff7f), ("steelblue", 0x4682b4), ("tan", 0xd2b48c), ("teal", 0x008080),
    ("thistle", 0xd8bfd8), ("tomato", 0xff6347), ("turquoise", 0x40e0d0), ("violet", 0xee82ee),
    ("wheat", 0xf5deb3), ("white", 0xffffff), ("whitesmoke", 0xf5f5f5), ("yellow", 0xffff00),
    ("yellowgreen", 0x9acd32),
    // System colours (light theme).
    ("canvas", 0xffffff), ("canvastext", 0x000000), ("linktext", 0x0000ee), ("buttonface", 0xefefef),
    ("buttontext", 0x000000), ("field", 0xffffff), ("fieldtext", 0x000000), ("graytext", 0x6d6d6d),
    ("highlight", 0x3390ff), ("highlighttext", 0xffffff), ("visitedtext", 0x551a8b),
];

/// Result of parsing a colour: `None` for `currentColor`.
pub fn parse_color(c: &Cv) -> Option<Option<Color>> {
    match c {
        Cv::T(Token::Ident(name)) => {
            let n = name.to_ascii_lowercase();
            if n == "transparent" {
                return Some(Some(Color::TRANSPARENT));
            }
            if n == "currentcolor" {
                return Some(None);
            }
            NAMED_COLORS
                .iter()
                .find(|(k, _)| *k == n)
                .map(|(_, v)| Some(Color::rgb((v >> 16) as u8, (v >> 8) as u8, *v as u8)))
        }
        Cv::T(Token::Hash(h)) => parse_hex(h).map(Some),
        Cv::Func(name, args) => {
            let parts: Vec<&Cv> = args
                .iter()
                .filter(|c| !c.is_ws() && !matches!(c, Cv::T(Token::Comma)) && !matches!(c, Cv::T(Token::Delim('/'))))
                .collect();
            let num = |c: &Cv, scale: f32| -> Option<f32> {
                match c {
                    Cv::T(Token::Number(n)) => Some(*n),
                    Cv::T(Token::Percentage(p)) => Some(p / 100.0 * scale),
                    Cv::T(Token::Ident(i)) if i.eq_ignore_ascii_case("none") => Some(0.0),
                    _ => None,
                }
            };
            let alpha = |c: Option<&&Cv>| -> Option<f32> {
                match c {
                    None => Some(1.0),
                    Some(c) => num(c, 1.0),
                }
            };
            match name.as_str() {
                "rgb" | "rgba" => {
                    if parts.len() < 3 {
                        return None;
                    }
                    let r = num(parts[0], 255.0)?;
                    let g = num(parts[1], 255.0)?;
                    let b = num(parts[2], 255.0)?;
                    let a = alpha(parts.get(3))?;
                    Some(Some(Color::rgba(
                        r.round().clamp(0.0, 255.0) as u8,
                        g.round().clamp(0.0, 255.0) as u8,
                        b.round().clamp(0.0, 255.0) as u8,
                        (a * 255.0).round().clamp(0.0, 255.0) as u8,
                    )))
                }
                "hsl" | "hsla" | "hwb" => {
                    if parts.len() < 3 {
                        return None;
                    }
                    let h = match parts[0] {
                        Cv::T(Token::Number(n)) => *n,
                        Cv::T(Token::Dimension(n, u)) => match u.as_str() {
                            "deg" => *n,
                            "rad" => n.to_degrees(),
                            "turn" => n * 360.0,
                            "grad" => n * 0.9,
                            _ => return None,
                        },
                        _ => return None,
                    };
                    let s = num(parts[1], 1.0)?;
                    let l = num(parts[2], 1.0)?;
                    let s = if s > 1.0 { s / 100.0 } else { s };
                    let l = if l > 1.0 { l / 100.0 } else { l };
                    let a = alpha(parts.get(3))?;
                    let (r, g, b) = if name == "hwb" { hwb_to_rgb(h, s, l) } else { hsl_to_rgb(h, s, l) };
                    Some(Some(Color::rgba(
                        (r * 255.0).round() as u8,
                        (g * 255.0).round() as u8,
                        (b * 255.0).round() as u8,
                        (a * 255.0).round().clamp(0.0, 255.0) as u8,
                    )))
                }
                "light-dark" => {
                    // The light theme's colour.
                    let first = args.split(|c| matches!(c, Cv::T(Token::Comma))).next()?;
                    let c = first.iter().find(|c| !c.is_ws())?;
                    parse_color(c)
                }
                "oklab" | "oklch" | "lab" | "lch" => {
                    if parts.len() < 3 {
                        return None;
                    }
                    let polar = name.ends_with("ch");
                    let ok = name.starts_with("ok");
                    // Lightness: oklab 0..1 (100% = 1), lab 0..100 (100% = 100).
                    let l = num(parts[0], if ok { 1.0 } else { 100.0 })?;
                    // Chroma/axis percentages: 100% = 0.4 (ok) / 125 (lab a,b) / 150 (lch C).
                    let ab_scale = if ok { 0.4 } else if polar { 150.0 } else { 125.0 };
                    let (a, b) = if polar {
                        let c = num(parts[1], ab_scale)?;
                        let h = hue(parts[2])?.to_radians();
                        (c * h.cos(), c * h.sin())
                    } else {
                        (num(parts[1], ab_scale)?, num(parts[2], ab_scale)?)
                    };
                    let al = alpha(parts.get(3))?;
                    let (r, g, bl) = if ok { oklab_to_srgb(l, a, b) } else { lab_to_srgb(l, a, b) };
                    Some(Some(rgba_f(r, g, bl, al)))
                }
                "color" => {
                    // color(<space> r g b [/ a]); wide gamuts are clamped to sRGB.
                    let space = parts.first()?.ident()?.to_ascii_lowercase();
                    let v: Vec<f32> = parts[1..].iter().take(3).map(|c| num(c, 1.0)).collect::<Option<Vec<_>>>()?;
                    if v.len() < 3 {
                        return None;
                    }
                    let al = alpha(parts.get(4))?;
                    let (r, g, b) = match space.as_str() {
                        "srgb-linear" => (gamma(v[0]), gamma(v[1]), gamma(v[2])),
                        _ => (v[0], v[1], v[2]),
                    };
                    Some(Some(rgba_f(r, g, b, al)))
                }
                "color-mix" => color_mix(args),
                _ => None,
            }
        }
        _ => None,
    }
}

/// A hue: number (degrees) or angle.
fn hue(c: &Cv) -> Option<f32> {
    match c {
        Cv::T(Token::Number(n)) => Some(*n),
        Cv::T(Token::Ident(i)) if i.eq_ignore_ascii_case("none") => Some(0.0),
        Cv::T(Token::Dimension(n, u)) => match u.to_ascii_lowercase().as_str() {
            "deg" => Some(*n),
            "rad" => Some(n.to_degrees()),
            "turn" => Some(n * 360.0),
            "grad" => Some(n * 0.9),
            _ => None,
        },
        _ => None,
    }
}

fn rgba_f(r: f32, g: f32, b: f32, a: f32) -> Color {
    let q = |v: f32| (v * 255.0).round().clamp(0.0, 255.0) as u8;
    Color::rgba(q(r), q(g), q(b), q(a))
}

/// Linear-light to sRGB-encoded.
fn gamma(v: f32) -> f32 {
    let s = v.signum();
    let v = v.abs();
    s * if v <= 0.0031308 { 12.92 * v } else { 1.055 * v.powf(1.0 / 2.4) - 0.055 }
}

fn linear(v: f32) -> f32 {
    let s = v.signum();
    let v = v.abs();
    s * if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
}

fn oklab_to_srgb(l: f32, a: f32, b: f32) -> (f32, f32, f32) {
    let l_ = l + 0.396_337_78 * a + 0.215_803_76 * b;
    let m_ = l - 0.105_561_346 * a - 0.063_854_17 * b;
    let s_ = l - 0.089_484_18 * a - 1.291_485_5 * b;
    let (l3, m3, s3) = (l_ * l_ * l_, m_ * m_ * m_, s_ * s_ * s_);
    let r = 4.076_741_7 * l3 - 3.307_711_6 * m3 + 0.230_969_94 * s3;
    let g = -1.268_438 * l3 + 2.609_757_4 * m3 - 0.341_319_38 * s3;
    let bl = -0.004_196_086_3 * l3 - 0.703_418_6 * m3 + 1.707_614_7 * s3;
    (gamma(r), gamma(g), gamma(bl))
}

fn srgb_to_oklab(r: f32, g: f32, b: f32) -> (f32, f32, f32) {
    let (r, g, b) = (linear(r), linear(g), linear(b));
    let l = (0.412_221_46 * r + 0.536_332_55 * g + 0.051_445_995 * b).cbrt();
    let m = (0.211_903_5 * r + 0.680_699_5 * g + 0.107_396_96 * b).cbrt();
    let s = (0.088_302_46 * r + 0.281_718_85 * g + 0.629_978_7 * b).cbrt();
    (
        0.210_454_26 * l + 0.793_617_8 * m - 0.004_072_047 * s,
        1.977_998_5 * l - 2.428_592_2 * m + 0.450_593_7 * s,
        0.025_904_037 * l + 0.782_771_77 * m - 0.808_675_77 * s,
    )
}

/// CIE Lab (D50) to sRGB.
fn lab_to_srgb(l: f32, a: f32, b: f32) -> (f32, f32, f32) {
    let fy = (l + 16.0) / 116.0;
    let fx = fy + a / 500.0;
    let fz = fy - b / 200.0;
    let e = 216.0 / 24389.0;
    let k = 24389.0 / 27.0;
    let inv = |f: f32| if f * f * f > e { f * f * f } else { (116.0 * f - 16.0) / k };
    let x = inv(fx) * 0.964_22;
    let y = if l > k * e { fy * fy * fy } else { l / k };
    let z = inv(fz) * 0.825_21;
    // D50 → linear sRGB (Bradford-adapted).
    let r = 3.134_136_9 * x - 1.617_386_3 * y - 0.490_662_2 * z;
    let g = -0.978_795_47 * x + 1.916_254_6 * y + 0.033_443_99 * z;
    let bl = 0.071_955_39 * x - 0.228_976_74 * y + 1.405_386_1 * z;
    (gamma(r), gamma(g), gamma(bl))
}

/// `color-mix(in <space>, <color> [p%], <color> [p%])`, mixed in Oklab
/// for the oklab/oklch spaces and in sRGB otherwise.
fn color_mix(args: &[Cv]) -> Option<Option<Color>> {
    let parts: Vec<&[Cv]> = args.split(|c| matches!(c, Cv::T(Token::Comma))).collect();
    if parts.len() != 3 {
        return None;
    }
    let space: String = parts[0].iter().filter_map(|c| c.ident()).skip(1).next().unwrap_or("srgb").to_ascii_lowercase();
    let item = |p: &[Cv]| -> Option<(Color, Option<f32>)> {
        let mut col = None;
        let mut pct = None;
        for c in p.iter().filter(|c| !c.is_ws()) {
            match c {
                Cv::T(Token::Percentage(v)) => pct = Some(v / 100.0),
                _ => col = Some(parse_color(c)?.unwrap_or(Color::rgb(0, 0, 0))),
            }
        }
        Some((col?, pct))
    };
    let (c1, p1) = item(parts[1])?;
    let (c2, p2) = item(parts[2])?;
    let (w1, w2) = match (p1, p2) {
        (Some(a), Some(b)) => (a, b),
        (Some(a), None) => (a, 1.0 - a),
        (None, Some(b)) => (1.0 - b, b),
        (None, None) => (0.5, 0.5),
    };
    let sum = w1 + w2;
    if sum <= 0.0 {
        return None;
    }
    let (t, alpha_mult) = (w2 / sum, sum.min(1.0));
    let f = |c: Color| (c.r as f32 / 255.0, c.g as f32 / 255.0, c.b as f32 / 255.0, c.a as f32 / 255.0);
    let (r1, g1, b1, a1) = f(c1);
    let (r2, g2, b2, a2) = f(c2);
    let a = a1 * (1.0 - t) + a2 * t;
    // Premultiplied interpolation.
    let mix = |x: f32, y: f32| if a > 0.0 { (x * a1 * (1.0 - t) + y * a2 * t) / a } else { 0.0 };
    let (r, g, b) = if space.starts_with("ok") {
        let (l1, aa1, bb1) = srgb_to_oklab(r1, g1, b1);
        let (l2, aa2, bb2) = srgb_to_oklab(r2, g2, b2);
        oklab_to_srgb(mix(l1, l2), mix(aa1, aa2), mix(bb1, bb2))
    } else if space == "srgb-linear" {
        (gamma(mix(linear(r1), linear(r2))), gamma(mix(linear(g1), linear(g2))), gamma(mix(linear(b1), linear(b2))))
    } else {
        (mix(r1, r2), mix(g1, g2), mix(b1, b2))
    };
    Some(Some(rgba_f(r, g, b, a * alpha_mult)))
}

fn hsl_to_rgb(h: f32, s: f32, l: f32) -> (f32, f32, f32) {
    let h = h.rem_euclid(360.0) / 360.0;
    let s = s.clamp(0.0, 1.0);
    let l = l.clamp(0.0, 1.0);
    let q = if l < 0.5 { l * (1.0 + s) } else { l + s - l * s };
    let p = 2.0 * l - q;
    let f = |t: f32| {
        let t = t.rem_euclid(1.0);
        if t < 1.0 / 6.0 {
            p + (q - p) * 6.0 * t
        } else if t < 0.5 {
            q
        } else if t < 2.0 / 3.0 {
            p + (q - p) * (2.0 / 3.0 - t) * 6.0
        } else {
            p
        }
    };
    (f(h + 1.0 / 3.0), f(h), f(h - 1.0 / 3.0))
}

fn hwb_to_rgb(h: f32, w: f32, b: f32) -> (f32, f32, f32) {
    if w + b >= 1.0 {
        let g = w / (w + b);
        return (g, g, g);
    }
    let (r, g, bl) = hsl_to_rgb(h, 1.0, 0.5);
    let f = |c: f32| c * (1.0 - w - b) + w;
    (f(r), f(g), f(bl))
}

pub fn parse_hex(h: &str) -> Option<Color> {
    let d: Vec<u8> = h
        .chars()
        .map(|c| c.to_digit(16).map(|v| v as u8))
        .collect::<Option<Vec<u8>>>()?;
    Some(match d.len() {
        3 => Color::rgb(d[0] * 17, d[1] * 17, d[2] * 17),
        4 => Color::rgba(d[0] * 17, d[1] * 17, d[2] * 17, d[3] * 17),
        6 => Color::rgb(d[0] * 16 + d[1], d[2] * 16 + d[3], d[4] * 16 + d[5]),
        8 => Color::rgba(d[0] * 16 + d[1], d[2] * 16 + d[3], d[4] * 16 + d[5], d[6] * 16 + d[7]),
        _ => return None,
    })
}

/// Legacy HTML colour attribute parsing (`bgcolor`, `color`).
pub fn parse_legacy_color(s: &str) -> Option<Color> {
    let s = s.trim();
    if let Some(h) = s.strip_prefix('#') {
        return parse_hex(h);
    }
    if let Some(c) = parse_hex(s).filter(|_| s.len() == 6) {
        return Some(c);
    }
    match parse_color(&Cv::T(Token::Ident(s.to_owned()))) {
        Some(Some(c)) => Some(c),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::css::parse_component_values;

    fn ctx() -> LenCtx {
        LenCtx { font_size: 16.0, root_font_size: 16.0, vw: 1000.0, vh: 800.0 }
    }

    #[test]
    fn calc_works() {
        let v = parse_component_values("calc(100% - 2 * 10px)");
        assert_eq!(parse_len(&v[0], &ctx()), Some(Len { px: -20.0, pct: 100.0 }));
        let v = parse_component_values("clamp(1rem, 2vw, 3rem)");
        assert_eq!(parse_len(&v[0], &ctx()), Some(Len::px(20.0)));
        let v = parse_component_values("min(10px, 2em)");
        assert_eq!(parse_len(&v[0], &ctx()), Some(Len::px(10.0)));
    }

    #[test]
    fn colors() {
        let v = parse_component_values("rgb(255 0 0 / 50%)");
        assert_eq!(parse_color(&v[0]), Some(Some(Color::rgba(255, 0, 0, 128))));
        let v = parse_component_values("#0f08");
        assert_eq!(parse_color(&v[0]), Some(Some(Color::rgba(0, 255, 0, 136))));
        let v = parse_component_values("hsl(120, 100%, 50%)");
        assert_eq!(parse_color(&v[0]), Some(Some(Color::rgb(0, 255, 0))));
    }
}

#[cfg(test)]
mod color_fn_tests {
    use super::*;

    fn col(src: &str) -> Color {
        let cv = crate::css::parse_component_values(src);
        let c = cv.iter().find(|c| !c.is_ws()).unwrap();
        parse_color(c).expect(src).expect(src)
    }

    fn near(c: Color, r: u8, g: u8, b: u8) -> bool {
        (c.r as i32 - r as i32).abs() <= 2 && (c.g as i32 - g as i32).abs() <= 2 && (c.b as i32 - b as i32).abs() <= 2
    }

    #[test]
    fn modern_color_functions() {
        assert!(near(col("oklch(62.8% 0.2577 29.23)"), 255, 0, 0), "{:?}", col("oklch(62.8% 0.2577 29.23)"));
        assert!(near(col("oklab(0.628 0.2249 0.1258)"), 255, 0, 0));
        assert!(near(col("lab(54.29 80.8 69.89)"), 255, 0, 0), "{:?}", col("lab(54.29 80.8 69.89)"));
        assert!(near(col("lch(54.29 106.84 40.85)"), 255, 0, 0));
        assert!(near(col("oklch(100% 0 0)"), 255, 255, 255));
        assert!(near(col("light-dark(#123456, white)"), 0x12, 0x34, 0x56));
        assert!(near(col("color-mix(in srgb, red 50%, blue)"), 128, 0, 128));
        assert!(near(col("color(srgb 1 0.5 0)"), 255, 128, 0));
        assert_eq!(col("oklch(0% 0 0deg/6%)").a, 15);
    }
}
