// SPDX-License-Identifier: AGPL-3.0-or-later
//! System font discovery, family matching, glyph fallback and text shaping.
//!
//! Fonts are found by scanning the platform font directories and matching
//! CSS family names against file names. This needs no fontconfig or
//! DirectWrite, so it behaves the same on Linux, Windows and Android.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

pub type FaceId = u16;

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Hash)]
pub struct FaceStyle {
    pub bold: bool,
    pub italic: bool,
    /// Numeric weight, for web fonts with more than two (0: from `bold`).
    pub weight: u16,
    /// `font-variation-settings` (see [`intern_variations`]; 0: none).
    pub vars: u16,
    /// `font-feature-settings`, interned the same way.
    pub feats: u16,
    /// Size in px for fonts with an optical size axis (0: not wanted).
    pub opsz: u16,
}

impl FaceStyle {
    pub fn new(bold: bool, italic: bool) -> FaceStyle {
        FaceStyle { bold, italic, weight: 0, vars: 0, feats: 0, opsz: 0 }
    }
    pub fn of(s: &crate::style::ComputedStyle) -> FaceStyle {
        FaceStyle { bold: s.bold(), italic: s.font_italic, weight: s.font_weight as u16, vars: s.font_variations, feats: s.font_features, opsz: if s.optical_sizing { s.font_size.round().clamp(1.0, 2000.0) as u16 } else { 0 } }
    }
    /// What matters to system fonts, which come in regular and bold.
    fn basic(self) -> FaceStyle {
        FaceStyle::new(self.bold, self.italic)
    }
    fn wanted_weight(self) -> i32 {
        match (self.weight, self.bold) {
            (0, true) => 700,
            (0, false) => 400,
            (w, _) => w as i32,
        }
    }
}

/// A variable font's axis tag and value.
pub type Variation = ([u8; 4], f32);

fn variation_sets() -> &'static std::sync::Mutex<Vec<Vec<Variation>>> {
    static SETS: std::sync::OnceLock<std::sync::Mutex<Vec<Vec<Variation>>>> = std::sync::OnceLock::new();
    SETS.get_or_init(|| std::sync::Mutex::new(vec![Vec::new()]))
}

/// A small number standing for a set of axis values; equal sets share it.
pub fn intern_variations(v: Vec<Variation>) -> u16 {
    let mut sets = variation_sets().lock().unwrap_or_else(|e| e.into_inner());
    if let Some(i) = sets.iter().position(|s| *s == v) {
        return i as u16;
    }
    // Scripts animating an axis must not grow this without bound.
    if sets.len() >= 4096 {
        return 0;
    }
    sets.push(v);
    (sets.len() - 1) as u16
}

fn variations(id: u16) -> Vec<Variation> {
    variation_sets().lock().unwrap_or_else(|e| e.into_inner()).get(id as usize).cloned().unwrap_or_default()
}

#[derive(Debug, Clone)]
struct FontFile {
    path: PathBuf,
    /// Normalised stem: lower-case with spaces, `-` and `_` removed.
    norm: String,
}

pub struct Face {
    glyphs: Glyphs,
    pub path: PathBuf,
    /// The face is a regular weight used for bold text, so it should be emboldened.
    pub synthetic_bold: bool,
    pub synthetic_italic: bool,
    /// OpenType features asked for by the page.
    features: Vec<Variation>,
    /// Range of the optical size axis.
    opsz: Option<(f32, f32)>,
    /// Shaped with OpenType ligatures even in simple scripts.
    ligatures: bool,
}

/// Where a face's glyphs come from.
enum Glyphs {
    /// Static outlines, parsed once.
    Static(fontdue::Font),
    /// Variable fonts (read at the chosen axis values when needed) and
    /// colour bitmap fonts.
    Raw { data: Arc<Vec<u8>>, vars: Vec<Variation>, color: bool },
}

/// Glyph coverage: size, and the offset of its bottom left corner.
pub struct Raster {
    pub width: usize,
    pub height: usize,
    pub xmin: i32,
    pub ymin: i32,
    pub coverage: Vec<u8>,
}

/// An embedded PNG of a colour glyph and its place, in ems.
pub struct ColorGlyph {
    pub png: Vec<u8>,
    pub x: f32,
    /// Bottom edge above the baseline.
    pub y: f32,
    /// Ems per image pixel.
    pub scale: f32,
}

impl Face {
    fn raw<'a>(data: &'a [u8], vars: &[Variation]) -> Option<rustybuzz::ttf_parser::Face<'a>> {
        let mut f = rustybuzz::ttf_parser::Face::parse(data, 0).ok()?;
        for (tag, v) in vars {
            f.set_variation(rustybuzz::ttf_parser::Tag::from_bytes(tag), *v);
        }
        Some(f)
    }

    pub fn glyph_index(&self, c: char) -> u16 {
        match &self.glyphs {
            Glyphs::Static(f) => f.lookup_glyph_index(c),
            Glyphs::Raw { data, vars, .. } => Face::raw(data, vars).and_then(|f| f.glyph_index(c)).map_or(0, |g| g.0),
        }
    }

    pub fn advance(&self, gid: u16, size: f32) -> f32 {
        match &self.glyphs {
            Glyphs::Static(f) => f.metrics_indexed(gid, size).advance_width,
            Glyphs::Raw { data, vars, .. } => Face::raw(data, vars)
                .and_then(|f| Some(f.glyph_hor_advance(rustybuzz::ttf_parser::GlyphId(gid))? as f32 * size / f.units_per_em().max(1) as f32))
                .unwrap_or(0.0),
        }
    }

    fn line_metrics(&self, size: f32) -> Option<LineMetrics> {
        match &self.glyphs {
            Glyphs::Static(f) => f.horizontal_line_metrics(size).map(|m| LineMetrics { ascent: m.ascent, descent: -m.descent, line_gap: m.line_gap }),
            Glyphs::Raw { data, vars, .. } => Face::raw(data, vars).map(|f| {
                let k = size / f.units_per_em().max(1) as f32;
                LineMetrics { ascent: f.ascender() as f32 * k, descent: -(f.descender() as f32) * k, line_gap: f.line_gap() as f32 * k }
            }),
        }
    }

    /// Whether glyphs are colour images ([`Face::color_glyph`]).
    pub fn is_color(&self) -> bool {
        matches!(self.glyphs, Glyphs::Raw { color: true, .. })
    }

    pub fn color_glyph(&self, gid: u16) -> Option<ColorGlyph> {
        let Glyphs::Raw { data, .. } = &self.glyphs else { return None };
        let f = rustybuzz::ttf_parser::Face::parse(data, 0).ok()?;
        let i = f.glyph_raster_image(rustybuzz::ttf_parser::GlyphId(gid), u16::MAX)?;
        if i.format != rustybuzz::ttf_parser::RasterImageFormat::PNG {
            return None;
        }
        let k = 1.0 / i.pixels_per_em.max(1) as f32;
        Some(ColorGlyph { png: i.data.to_vec(), x: i.x as f32 * k, y: i.y as f32 * k, scale: k })
    }

    pub fn rasterize(&self, gid: u16, size: f32) -> Raster {
        let empty = Raster { width: 0, height: 0, xmin: 0, ymin: 0, coverage: Vec::new() };
        match &self.glyphs {
            Glyphs::Static(f) => {
                let (m, coverage) = f.rasterize_indexed(gid, size);
                Raster { width: m.width, height: m.height, xmin: m.xmin, ymin: m.ymin, coverage }
            }
            Glyphs::Raw { data, vars, .. } => {
                let Some(f) = Face::raw(data, vars) else { return empty };
                let mut o = Outline { k: size / f.units_per_em().max(1) as f32, ..Default::default() };
                f.outline_glyph(rustybuzz::ttf_parser::GlyphId(gid), &mut o);
                o.fill().unwrap_or(empty)
            }
        }
    }
}

/// A glyph outline flattened to line segments in pixels (y up).
#[derive(Default)]
struct Outline {
    k: f32,
    start: (f32, f32),
    at: (f32, f32),
    lines: Vec<((f32, f32), (f32, f32))>,
}

impl Outline {
    fn to(&mut self, x: f32, y: f32) {
        self.lines.push((self.at, (x, y)));
        self.at = (x, y);
    }

    /// Exact area coverage by accumulating signed trapezoids.
    fn fill(&self) -> Option<Raster> {
        let mut b = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
        for (p, q) in &self.lines {
            for (x, y) in [p, q] {
                b = (b.0.min(*x), b.1.min(*y), b.2.max(*x), b.3.max(*y));
            }
        }
        if self.lines.is_empty() || !(b.2 - b.0 < 4096.0 && b.3 - b.1 < 4096.0) {
            return None;
        }
        let (x0, y0, y1) = (b.0.floor(), b.1.floor(), b.3.ceil());
        let (w, h) = ((b.2.ceil() - x0) as usize, (y1 - y0) as usize);
        if w == 0 || h == 0 {
            return None;
        }
        let mut acc = vec![0.0f32; (w + 2) * h];
        for (p, q) in &self.lines {
            // Into the bitmap: y down.
            let (p, q) = ((p.0 - x0, y1 - p.1), (q.0 - x0, y1 - q.1));
            if p.1 == q.1 {
                continue;
            }
            let (dir, a, c) = if p.1 < q.1 { (1.0, p, q) } else { (-1.0, q, p) };
            let slope = (c.0 - a.0) / (c.1 - a.1);
            for row in a.1 as usize..(c.1.ceil() as usize).min(h) {
                let (ya, yb) = (a.1.max(row as f32), c.1.min(row as f32 + 1.0));
                let d = (yb - ya) * dir;
                if yb <= ya {
                    continue;
                }
                let (xa, xb) = (a.0 + (ya - a.1) * slope, a.0 + (yb - a.1) * slope);
                let (xl, xr) = (xa.min(xb).max(0.0), xa.max(xb).min(w as f32));
                let line = &mut acc[row * (w + 2)..(row + 1) * (w + 2)];
                let (il, ir) = (xl.floor() as usize, (xr.ceil() as usize).max(xl.floor() as usize + 1));
                if ir - il == 1 {
                    let mid = (xl + xr) * 0.5 - il as f32;
                    line[il] += d * (1.0 - mid);
                    line[il + 1] += d * mid;
                } else {
                    // Coverage of each column from the area left of the edge.
                    let inv = 1.0 / (xr - xl);
                    let mut before = 0.0;
                    for i in il..ir {
                        let (l, r) = (xl.max(i as f32), xr.min(i as f32 + 1.0));
                        let part = (r - l) * inv;
                        let right = i as f32 + 1.0;
                        // Height already crossed counts for the whole
                        // column, this column's part from its middle on.
                        let cover = before + part * (right - (l + r) * 0.5);
                        let prev = if i == il { 0.0 } else { before_sum(il, i, xl, xr, inv) };
                        line[i] += d * (cover - prev);
                        before += part;
                    }
                    line[ir] += d * (1.0 - before_sum(il, ir, xl, xr, inv));
                }
            }
        }
        let mut coverage = vec![0u8; w * h];
        for row in 0..h {
            let mut sum = 0.0f32;
            for x in 0..w {
                sum += acc[row * (w + 2) + x];
                coverage[row * w + x] = (sum.abs().min(1.0) * 255.0 + 0.5) as u8;
            }
        }
        Some(Raster { width: w, height: h, xmin: x0 as i32, ymin: y0 as i32, coverage })
    }
}

/// Coverage of column `i - 1` by an edge running from xl to xr.
fn before_sum(il: usize, i: usize, xl: f32, xr: f32, inv: f32) -> f32 {
    let c = i - 1;
    let (l, r) = (xl.max(c as f32), xr.min(c as f32 + 1.0));
    let before = if c == il { 0.0 } else { (c as f32 - xl) * inv };
    before + (r - l) * inv * (c as f32 + 1.0 - (l + r) * 0.5)
}

impl rustybuzz::ttf_parser::OutlineBuilder for Outline {
    fn move_to(&mut self, x: f32, y: f32) {
        self.close();
        self.start = (x * self.k, y * self.k);
        self.at = self.start;
    }
    fn line_to(&mut self, x: f32, y: f32) {
        self.to(x * self.k, y * self.k);
    }
    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        let (p0, k) = (self.at, self.k);
        let (p1, p2) = ((x1 * k, y1 * k), (x * k, y * k));
        let bend = (p0.0 - 2.0 * p1.0 + p2.0).hypot(p0.1 - 2.0 * p1.1 + p2.1);
        let n = ((bend * 2.0).sqrt().ceil() as usize).clamp(1, 32);
        for i in 1..=n {
            let t = i as f32 / n as f32;
            let u = 1.0 - t;
            self.to(u * u * p0.0 + 2.0 * u * t * p1.0 + t * t * p2.0, u * u * p0.1 + 2.0 * u * t * p1.1 + t * t * p2.1);
        }
    }
    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        let (p0, k) = (self.at, self.k);
        let (p1, p2, p3) = ((x1 * k, y1 * k), (x2 * k, y2 * k), (x * k, y * k));
        let bend = (p0.0 - 2.0 * p1.0 + p2.0).hypot(p0.1 - 2.0 * p1.1 + p2.1).max((p1.0 - 2.0 * p2.0 + p3.0).hypot(p1.1 - 2.0 * p2.1 + p3.1));
        let n = ((bend * 6.0).sqrt().ceil() as usize).clamp(1, 48);
        for i in 1..=n {
            let t = i as f32 / n as f32;
            let u = 1.0 - t;
            let (a, b, c, d) = (u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t);
            self.to(a * p0.0 + b * p1.0 + c * p2.0 + d * p3.0, a * p0.1 + b * p1.1 + c * p2.1 + d * p3.1);
        }
    }
    fn close(&mut self) {
        if self.at != self.start {
            self.to(self.start.0, self.start.1);
        }
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub struct LineMetrics {
    pub ascent: f32,
    pub descent: f32,
    pub line_gap: f32,
}

impl LineMetrics {
    pub fn height(&self) -> f32 {
        self.ascent + self.descent + self.line_gap
    }
}

/// A glyph positioned relative to the start of its run.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ShapedGlyph {
    pub face: FaceId,
    pub gid: u16,
    pub x: f32,
    /// Vertical offset (down is positive), e.g. for Arabic marks.
    pub y: f32,
}

/// Bidi class of a word, enough for line-level reordering.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BidiClass {
    Ltr,
    Rtl,
    /// Digits and punctuation: take the direction of their surroundings.
    Neutral,
}

/// Characters from right-to-left scripts.
pub fn is_rtl_char(c: char) -> bool {
    let u = c as u32;
    // Arabic-Indic digits are weak (numbers) even though the script is RTL.
    if (0x660..=0x66C).contains(&u) || (0x6F0..=0x6F9).contains(&u) {
        return false;
    }
    (0x590..=0x8FF).contains(&u)
        || (0xFB1D..=0xFDFF).contains(&u)
        || (0xFE70..=0xFEFF).contains(&u)
        || (0x10800..=0x10FFF).contains(&u)
        || (0x1E800..=0x1EFFF).contains(&u)
}

pub fn bidi_class(text: &str) -> BidiClass {
    for c in text.chars() {
        if is_rtl_char(c) {
            return BidiClass::Rtl;
        }
        if c.is_alphabetic() {
            return BidiClass::Ltr;
        }
    }
    BidiClass::Neutral
}

/// Scripts whose glyphs depend on context (joining, reordering, marks):
/// these go through the full OpenType shaper.
/// Characters shown as colour pictures by default (Emoji_Presentation),
/// and the regional indicators and skin tones that combine with them.
/// How far synthetic bold widens glyphs, in pixels (as in Firefox).
pub fn faux_bold(size: f32) -> f32 {
    if size < 48.0 { 0.25 + 0.75 * size / 48.0 } else { size / 48.0 }
}

fn is_emoji(c: char) -> bool {
    let u = c as u32;
    matches!(u, 0x1F300..=0x1F320 | 0x1F32D..=0x1F335 | 0x1F337..=0x1F37C | 0x1F37E..=0x1F393 | 0x1F3A0..=0x1F3CA | 0x1F3CF..=0x1F3D3
        | 0x1F3E0..=0x1F3F0 | 0x1F3F4 | 0x1F3F8..=0x1F43E | 0x1F440 | 0x1F442..=0x1F4FC | 0x1F4FF..=0x1F53D | 0x1F54B..=0x1F54E
        | 0x1F550..=0x1F567 | 0x1F57A | 0x1F595 | 0x1F596 | 0x1F5A4 | 0x1F5FB..=0x1F64F | 0x1F680..=0x1F6C5 | 0x1F6CC
        | 0x1F6D0..=0x1F6D2 | 0x1F6D5..=0x1F6D7 | 0x1F6DC..=0x1F6DF | 0x1F6EB | 0x1F6EC | 0x1F6F4..=0x1F6FC | 0x1F7E0..=0x1F7EB
        | 0x1F7F0 | 0x1F90C..=0x1F93A | 0x1F93C..=0x1F945 | 0x1F947..=0x1F9FF | 0x1FA70..=0x1FAFF | 0x1F1E6..=0x1F1FF
        | 0x1F004 | 0x1F0CF | 0x1F18E | 0x1F191..=0x1F19A | 0x231A | 0x231B | 0x23E9..=0x23EC | 0x23F0 | 0x23F3 | 0x25FD | 0x25FE
        | 0x2614 | 0x2615 | 0x2648..=0x2653 | 0x267F | 0x2693 | 0x26A1 | 0x26AA | 0x26AB | 0x26BD | 0x26BE | 0x26C4 | 0x26C5
        | 0x26CE | 0x26D4 | 0x26EA | 0x26F2 | 0x26F3 | 0x26F5 | 0x26FA | 0x26FD | 0x2705 | 0x270A | 0x270B | 0x2728 | 0x274C
        | 0x274E | 0x2753..=0x2755 | 0x2757 | 0x2795..=0x2797 | 0x27B0 | 0x27BF | 0x2B1B | 0x2B1C | 0x2B50 | 0x2B55)
}

fn needs_shaping(c: char) -> bool {
    let u = c as u32;
    if is_emoji(c) || u == 0xFE0F {
        return true;
    }
    (0x300..=0x36F).contains(&u)
        || (0x590..=0x8FF).contains(&u)
        || (0x900..=0xDFF).contains(&u)
        || (0xE00..=0xEFF).contains(&u)
        || (0xF00..=0x10FF).contains(&u)
        || (0x1780..=0x18AF).contains(&u)
        || (0x1A00..=0x1AFF).contains(&u)
        || (0x1B00..=0x1BFF).contains(&u)
        || (0xA800..=0xABFF).contains(&u)
        || (0xFB1D..=0xFDFF).contains(&u)
        || (0xFE70..=0xFEFF).contains(&u)
        || (0x10800..=0x10FFF).contains(&u)
        || (0x11000..=0x11FFF).contains(&u)
}

/// Fonts that cover a script, tried when the generic fallbacks miss a
/// character (Noto names on Linux/Android, system fonts on Windows).
fn script_fonts(c: char) -> &'static [&'static str] {
    let u = c as u32;
    match u {
        0x0530..=0x058F => &["Noto Sans Armenian", "Sylfaen"],
        0x0590..=0x05FF => &["Noto Sans Hebrew", "Segoe UI", "Arial"],
        0x0600..=0x06FF | 0x0750..=0x077F | 0x08A0..=0x08FF | 0xFB50..=0xFDFF | 0xFE70..=0xFEFF => {
            &["Noto Sans Arabic", "Noto Naskh Arabic", "Segoe UI", "Arial", "Tahoma"]
        }
        0x0700..=0x074F => &["Noto Sans Syriac", "Estrangelo Edessa"],
        0x0780..=0x07BF => &["Noto Sans Thaana", "MV Boli"],
        0x07C0..=0x07FF => &["Noto Sans NKo", "Ebrima"],
        0x0900..=0x097F => &["Noto Sans Devanagari", "Nirmala UI", "Mangal"],
        0x0980..=0x09FF => &["Noto Sans Bengali", "Nirmala UI", "Vrinda"],
        0x0A00..=0x0A7F => &["Noto Sans Gurmukhi", "Nirmala UI", "Raavi"],
        0x0A80..=0x0AFF => &["Noto Sans Gujarati", "Nirmala UI", "Shruti"],
        0x0B00..=0x0B7F => &["Noto Sans Oriya", "Nirmala UI", "Kalinga"],
        0x0B80..=0x0BFF => &["Noto Sans Tamil", "Nirmala UI", "Latha"],
        0x0C00..=0x0C7F => &["Noto Sans Telugu", "Nirmala UI", "Gautami"],
        0x0C80..=0x0CFF => &["Noto Sans Kannada", "Nirmala UI", "Tunga"],
        0x0D00..=0x0D7F => &["Noto Sans Malayalam", "Nirmala UI", "Kartika"],
        0x0D80..=0x0DFF => &["Noto Sans Sinhala", "Nirmala UI", "Iskoola Pota"],
        0x0E00..=0x0E7F => &["Noto Sans Thai", "Leelawadee UI", "Tahoma"],
        0x0E80..=0x0EFF => &["Noto Sans Lao", "Leelawadee UI", "Lao UI"],
        0x0F00..=0x0FFF => &["Noto Serif Tibetan", "Noto Sans Tibetan", "Microsoft Himalaya"],
        0x1000..=0x109F => &["Noto Sans Myanmar", "Myanmar Text"],
        0x10A0..=0x10FF | 0x2D00..=0x2D2F => &["Noto Sans Georgian", "Sylfaen"],
        0x1100..=0x11FF | 0x3130..=0x318F | 0xAC00..=0xD7AF => &["Noto Sans CJK KR", "Noto Sans KR", "Malgun Gothic"],
        0x1200..=0x139F => &["Noto Sans Ethiopic", "Nyala", "Ebrima"],
        0x13A0..=0x13FF => &["Noto Sans Cherokee", "Gadugi"],
        0x1400..=0x167F => &["Noto Sans Canadian Aboriginal", "Gadugi"],
        0x1780..=0x17FF => &["Noto Sans Khmer", "Leelawadee UI", "Khmer UI"],
        0x1800..=0x18AF => &["Noto Sans Mongolian", "Mongolian Baiti"],
        0x1C50..=0x1C7F => &["Noto Sans Ol Chiki", "Nirmala UI"],
        0x2C00..=0x2C5F => &["Noto Sans Glagolitic"],
        0x2D30..=0x2D7F => &["Noto Sans Tifinagh", "Ebrima"],
        0x3040..=0x30FF | 0x31F0..=0x31FF => &["Noto Sans CJK JP", "Noto Sans JP", "Yu Gothic", "MS Gothic"],
        0x2E80..=0x2FFF | 0x3000..=0x303F | 0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xF900..=0xFAFF | 0x20000..=0x3134F => {
            &["Noto Sans CJK SC", "Noto Sans CJK", "Noto Sans SC", "Droid Sans Fallback", "Microsoft YaHei", "SimSun"]
        }
        0xA500..=0xA63F => &["Noto Sans Vai", "Ebrima"],
        0x1F000..=0x1FAFF | 0x2600..=0x27BF => &["Noto Color Emoji", "Noto Emoji", "Segoe UI Emoji", "Symbola"],
        _ => &[],
    }
}

struct Registry {
    faces: Vec<Arc<Face>>,
    by_key: HashMap<(PathBuf, FaceStyle), FaceId>,
    /// Font bytes of web fonts (keyed by their pseudo path "web:<url>"),
    /// which have no file to read back for shaping.
    web_data: HashMap<PathBuf, Arc<Vec<u8>>>,
}

fn registry() -> &'static std::sync::Mutex<Registry> {
    static REG: std::sync::OnceLock<std::sync::Mutex<Registry>> = std::sync::OnceLock::new();
    REG.get_or_init(|| std::sync::Mutex::new(Registry { faces: Vec::new(), by_key: HashMap::new(), web_data: HashMap::new() }))
}

/// Turn a downloaded web font (WOFF, WOFF2, TrueType or OpenType) into
/// plain sfnt bytes. Call off the UI thread: WOFF2 decoding is slow-ish.
pub fn decode_web_font(data: &[u8]) -> Option<Vec<u8>> {
    match data.get(..4)? {
        b"wOF2" => wuff::decompress_woff2(data).ok(),
        b"wOFF" => wuff::decompress_woff1(data).ok(),
        [0, 1, 0, 0] | b"OTTO" | b"true" => Some(data.to_vec()),
        _ => None,
    }
}

impl Registry {
    fn add(&mut self, face: Face, key: (PathBuf, FaceStyle)) -> Option<FaceId> {
        if self.faces.len() >= FaceId::MAX as usize {
            return None;
        }
        let id = self.faces.len() as FaceId;
        self.faces.push(Arc::new(face));
        self.by_key.insert(key, id);
        Some(id)
    }
}

/// A face of a downloaded font for `style`. Variable fonts move along
/// their axes; what they cannot do, and static fonts, is synthesized.
fn web_face_of(data: &Arc<Vec<u8>>, path: &PathBuf, style: FaceStyle, real_bold: bool) -> Option<Face> {
    let parsed = rustybuzz::ttf_parser::Face::parse(data, 0).ok()?;
    let ligatures = parsed.tables().gsub.is_some_and(|g| g.features.into_iter().any(|f| matches!(&f.tag.to_bytes(), b"liga" | b"rlig" | b"clig" | b"calt" | b"ccmp")));
    let axes: Vec<(rustybuzz::ttf_parser::Tag, f32, f32)> = parsed.variation_axes().into_iter().map(|a| (a.tag, a.min_value, a.max_value)).collect();
    let features = variations(style.feats);
    let ligatures = ligatures || !features.is_empty();
    let opsz = axes.iter().find(|a| a.0.to_bytes() == *b"opsz").map(|a| (a.1, a.2));
    if axes.is_empty() && !features.is_empty() {
        // Substituted glyphs have no character of their own, and those are
        // all that the other form keeps.
        let glyphs = Glyphs::Raw { data: data.clone(), vars: Vec::new(), color: false };
        return Some(Face { glyphs, path: path.clone(), synthetic_bold: style.bold, synthetic_italic: style.italic, features, opsz: None, ligatures });
    }
    if axes.is_empty() {
        // Ligatures ("fi") have no character either.
        let settings = fontdue::FontSettings { collection_index: 0, scale: 40.0, load_substitutions: ligatures };
        let font = fontdue::Font::from_bytes(&data[..], settings).ok()?;
        return Some(Face { glyphs: Glyphs::Static(font), path: path.clone(), synthetic_bold: style.bold, synthetic_italic: style.italic, features, opsz: None, ligatures });
    }
    let given = variations(style.vars);
    let mut vars = Vec::new();
    let (mut bold, mut italic) = (style.bold && !real_bold, style.italic);
    for (tag, lo, hi) in axes {
        let tag = tag.to_bytes();
        let v = match &tag {
            b"wght" => {
                bold = false;
                Some(style.wanted_weight() as f32)
            }
            b"opsz" if style.opsz > 0 => Some(style.opsz as f32),
            b"slnt" if style.italic => {
                italic = false;
                Some(-14.0)
            }
            b"ital" if style.italic => {
                italic = false;
                Some(1.0)
            }
            _ => None,
        };
        let v = given.iter().find(|g| g.0 == tag).map(|g| g.1).or(v);
        vars.extend(v.map(|v| (tag, v.clamp(lo, hi))));
    }
    Some(Face { glyphs: Glyphs::Raw { data: data.clone(), vars, color: false }, path: path.clone(), synthetic_bold: bold, synthetic_italic: italic, features, opsz, ligatures })
}

/// The `face` of a [`WebFont`] that is still loading or failed to.
pub const NO_FACE: FaceId = FaceId::MAX;

/// One `@font-face` the page uses, for [`FontContext::set_web_fonts`].
#[derive(Debug, Clone, PartialEq)]
pub struct WebFont {
    /// Lower-case family name.
    pub family: String,
    /// Weight range (variable fonts), or one weight twice.
    pub weight: (u16, u16),
    pub italic: bool,
    /// `unicode-range` (empty: everything).
    pub ranges: Arc<[(u32, u32)]>,
    /// The loaded face (registered with [`FontContext::load_web_font`]).
    pub face: FaceId,
}

pub fn in_ranges(r: &[(u32, u32)], c: char) -> bool {
    r.is_empty() || r.iter().any(|&(lo, hi)| (lo..=hi).contains(&(c as u32)))
}

/// Scanned font files, shared by all contexts (scanning is slow).
/// The path of the built-in font, which no file has.
const BUILT_IN: &str = "raccoon:built-in.ttf";
static BUILT_IN_FONT: std::sync::OnceLock<&'static [u8]> = std::sync::OnceLock::new();

/// A font inside the program, for a system without any usable one.
pub fn set_built_in(font: &'static [u8]) {
    let _ = BUILT_IN_FONT.set(font);
}

fn read_font(path: &std::path::Path) -> std::io::Result<Vec<u8>> {
    match BUILT_IN_FONT.get() {
        Some(font) if path.as_os_str() == BUILT_IN => Ok(font.to_vec()),
        _ => std::fs::read(path),
    }
}

fn font_files() -> Arc<Vec<FontFile>> {
    static FILES: std::sync::OnceLock<Arc<Vec<FontFile>>> = std::sync::OnceLock::new();
    FILES
        .get_or_init(|| {
            let mut files = Vec::new();
            for d in font_dirs() {
                scan(&d, &mut files, 0);
            }
            files.sort_by(|a, b| a.path.cmp(&b.path));
            Arc::new(files)
        })
        .clone()
}

/// Glyphs (index, x, y) and the total advance.
type ShapedWord = (Vec<(u16, f32, f32)>, f32);

pub struct FontContext {
    files: Arc<Vec<FontFile>>,
    faces: Vec<Arc<Face>>,
    by_path: HashMap<(PathBuf, FaceStyle), FaceId>,
    resolved: HashMap<(String, FaceStyle), Option<FaceId>>,
    /// Fallback faces by FALLBACK index, resolved one at a time.
    fallbacks: Vec<Option<Option<FaceId>>>,
    advance_cache: HashMap<(FaceId, u16, u32), f32>,
    /// Pair kerning in ems (GPOS `kern`, else the legacy table).
    kern_cache: HashMap<(FaceId, u16, u16), f32>,
    /// Whether a face has GPOS kerning (looked up once per face).
    gpos_kern: HashMap<FaceId, bool>,
    char_cache: HashMap<(FaceId, char), Option<(FaceId, u16)>>,
    /// Raw font bytes for faces used with the OpenType shaper.
    blobs: HashMap<FaceId, Option<Arc<Vec<u8>>>>,
    /// Web fonts of the page being laid out.
    web: Vec<WebFont>,
    /// Faces to ask before the general fallbacks, by the face a style
    /// resolved to: the other `unicode-range` parts of its family.
    parts: HashMap<FaceId, Vec<(Arc<[(u32, u32)]>, FaceId)>>,
    /// Words shaped with ligatures, in ems.
    words: HashMap<FaceId, HashMap<Box<str>, ShapedWord>>,
    emoji: Option<Option<FaceId>>,
}

/// The system's preferred family for sans-serif (0), serif (1) and
/// monospace (2), asked of fontconfig once.
fn system_generic(i: usize) -> Option<&'static str> {
    static FAMS: std::sync::OnceLock<[Option<String>; 3]> = std::sync::OnceLock::new();
    let fams = FAMS.get_or_init(|| {
        let ask = |g: &str| -> Option<String> {
            if !cfg!(unix) || cfg!(target_os = "macos") || cfg!(target_os = "android") {
                return None;
            }
            let out = std::process::Command::new("fc-match").args(["-f", "%{family[0]}", g]).stderr(std::process::Stdio::null()).output().ok()?;
            let f = String::from_utf8(out.stdout).ok()?.trim().to_owned();
            (!f.is_empty()).then_some(f)
        };
        [ask("sans-serif"), ask("serif"), ask("monospace")]
    });
    fams[i].as_deref()
}

const SANS: &[&str] = &[
    "Liberation Sans", "Arial", "DejaVu Sans", "Noto Sans", "Roboto", "Segoe UI", "Ubuntu",
    "Droid Sans", "FreeSans",
];
const SERIF: &[&str] = &[
    "Liberation Serif", "Times New Roman", "Times", "Noto Serif", "DejaVu Serif", "Droid Serif",
    "FreeSerif",
];
const MONO: &[&str] = &[
    "Liberation Mono", "DejaVu Sans Mono", "Noto Sans Mono", "Consolas", "Courier New",
    "Droid Sans Mono", "Hack", "FreeMono", "Cousine",
];
const FALLBACK: &[&str] = &[
    "DejaVu Sans", "Noto Sans", "Noto Sans Symbols", "Noto Sans Symbols2", "Noto Sans CJK",
    "Noto Sans CJK SC", "Droid Sans Fallback", "Noto Sans Arabic", "Noto Sans Hebrew",
    "Noto Sans Devanagari", "Noto Sans Thai", "FreeSerif", "Symbola", "Segoe UI Symbol",
    "Segoe UI Emoji", "Microsoft YaHei", "MS Gothic", "Malgun Gothic",
];

fn normalize(name: &str) -> String {
    name.chars()
        .filter(|c| !matches!(c, ' ' | '-' | '_' | '"' | '\''))
        .flat_map(|c| c.to_lowercase())
        .collect()
}

/// Classify the suffix after the family part of a font file name.
fn classify_suffix(rest: &str) -> Option<(FaceStyle, u8)> {
    // The second value is a preference rank; lower is better.
    let s = rest.trim_start_matches(|c| c == '-' || c == '_');
    let (bold, italic, rank) = match s {
        "" | "regular" | "book" | "roman" | "normal" | "r" | "rg" => (false, false, 0),
        "medium" => (false, false, 2),
        "bold" | "bd" | "b" => (true, false, 0),
        "semibold" | "sb" | "demibold" => (true, false, 2),
        "italic" | "i" | "it" | "oblique" | "ri" => (false, true, 0),
        "bolditalic" | "boldoblique" | "bi" | "z" | "bdit" | "bdi" => (true, true, 0),
        "semibolditalic" | "mediumitalic" => (true, true, 2),
        _ => return None,
    };
    Some((FaceStyle::new(bold, italic), rank))
}

fn font_dirs() -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = Vec::new();
    if cfg!(target_os = "windows") {
        let windir = std::env::var("WINDIR").unwrap_or_else(|_| "C:\\Windows".into());
        v.push(PathBuf::from(windir).join("Fonts"));
        if let Ok(local) = std::env::var("LOCALAPPDATA") {
            v.push(PathBuf::from(local).join("Microsoft\\Windows\\Fonts"));
        }
    } else if cfg!(target_os = "android") {
        v.push("/system/fonts".into());
        v.push("/product/fonts".into());
    } else if cfg!(target_os = "macos") {
        v.push("/System/Library/Fonts".into());
        v.push("/Library/Fonts".into());
    } else {
        v.push("/usr/share/fonts".into());
        v.push("/usr/local/share/fonts".into());
        if let Ok(home) = std::env::var("HOME") {
            v.push(PathBuf::from(&home).join(".local/share/fonts"));
            v.push(PathBuf::from(&home).join(".fonts"));
        }
    }
    if let Ok(extra) = std::env::var("RACCOON_FONT_DIR") {
        v.insert(0, extra.into());
    }
    v
}

fn scan(dir: &std::path::Path, out: &mut Vec<FontFile>, depth: u32) {
    if depth > 6 {
        return;
    }
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let p = e.path();
        let Ok(ft) = e.file_type() else { continue };
        if ft.is_dir() || (ft.is_symlink() && p.is_dir()) {
            scan(&p, out, depth + 1);
        } else {
            let ext = p.extension().and_then(|e| e.to_str()).map(|e| e.to_ascii_lowercase());
            if matches!(ext.as_deref(), Some("ttf") | Some("otf") | Some("ttc")) {
                let stem = p.file_stem().and_then(|s| s.to_str()).unwrap_or("");
                out.push(FontFile { norm: normalize(stem), path: p });
            }
        }
    }
}

impl Default for FontContext {
    fn default() -> Self {
        Self::new()
    }
}

impl FontContext {
    pub fn new() -> Self {
        FontContext {
            files: font_files(),
            faces: Vec::new(),
            by_path: HashMap::new(),
            resolved: HashMap::new(),
            fallbacks: Vec::new(),
            advance_cache: HashMap::new(),
            kern_cache: HashMap::new(),
            gpos_kern: HashMap::new(),
            char_cache: HashMap::new(),
            blobs: HashMap::new(),
            web: Vec::new(),
            parts: HashMap::new(),
            words: HashMap::new(),
            emoji: None,
        }
    }

    /// Register a decoded web font (see [`decode_web_font`]) under `key`
    /// (its URL); loading the same key again reuses the face.
    pub fn load_web_font(&mut self, key: &str, data: Vec<u8>) -> Option<FaceId> {
        let path = PathBuf::from(format!("web:{key}"));
        let id = {
            let mut reg = registry().lock().unwrap_or_else(|e| e.into_inner());
            let plain = FaceStyle::new(false, false);
            match reg.by_key.get(&(path.clone(), plain)) {
                Some(&id) => id,
                None => {
                    let data = Arc::new(data);
                    let face = web_face_of(&data, &path, FaceStyle::new(false, false), false)?;
                    let id = reg.add(face, (path.clone(), plain))?;
                    reg.web_data.insert(path, data);
                    id
                }
            }
        };
        self.sync();
        Some(id)
    }

    /// A web font face at another weight, slant or axis values: the font's
    /// own variation if it has one, else synthetic bold and italics.
    fn web_variant(&mut self, base: FaceId, style: FaceStyle, real_bold: bool) -> Option<FaceId> {
        let path = self.face(base).path.clone();
        let variable = matches!(self.face(base).glyphs, Glyphs::Raw { .. });
        let mut key = if variable { style } else { FaceStyle { feats: style.feats, ..FaceStyle::new(style.bold && !real_bold, style.italic) } };
        // Sizes past the ends of the axis look the same.
        key.opsz = match self.face(base).opsz {
            Some((lo, hi)) if variable && key.opsz > 0 => (key.opsz as f32).clamp(lo, hi) as u16,
            _ => 0,
        };
        if !variable && !key.bold && !key.italic && key.feats == 0 {
            return Some(base);
        }
        let id = {
            let mut reg = registry().lock().unwrap_or_else(|e| e.into_inner());
            if let Some(&id) = reg.by_key.get(&(path.clone(), key)) {
                id
            } else {
                let data = reg.web_data.get(&path)?.clone();
                let face = web_face_of(&data, &path, key, real_bold)?;
                reg.add(face, (path, key))?
            }
        };
        self.sync();
        Some(id)
    }

    /// The page's loaded web fonts; families named here win over system
    /// fonts of the same name.
    pub fn set_web_fonts(&mut self, fonts: &[WebFont]) {
        if self.web != fonts {
            self.web = fonts.to_vec();
            self.resolved.clear();
            self.parts.clear();
            self.char_cache.clear();
        }
    }

    /// The best web face of `family` for `style` (CSS font matching,
    /// simplified to weight distance and italic). Other parts of the same
    /// family (by `unicode-range`) are remembered for [`Self::glyph_for`].
    fn web_face(&mut self, family: &str, style: FaceStyle) -> Option<FaceId> {
        let want = style.wanted_weight();
        let dist = |w: &WebFont| {
            let off = want.clamp(w.weight.0 as i32, w.weight.1 as i32) - want;
            ((w.italic != style.italic) as i32) * 10_000 + off.abs() * 2 + (off > 0) as i32
        };
        let best = self.web.iter().filter(|w| w.family == family).map(|w| dist(w)).min()?;
        let faces: Vec<WebFont> = self.web.iter().filter(|w| w.family == family && dist(w) == best).cloned().collect();
        let mut out: Vec<(Arc<[(u32, u32)]>, FaceId)> = Vec::new();
        // Not here (yet): the next family in the list, not another weight.
        for w in faces.into_iter().filter(|w| w.face != NO_FACE) {
            // Missing bold or italic is synthesized, as browsers do.
            let wanted = FaceStyle { bold: style.bold, italic: style.italic && !w.italic, ..style };
            let id = self.web_variant(w.face, wanted, w.weight.1 >= 600).unwrap_or(w.face);
            out.push((w.ranges, id));
        }
        if out.is_empty() {
            return None;
        }
        // The part with basic Latin gives the metrics.
        let main = out.iter().position(|(r, _)| in_ranges(r, 'a')).unwrap_or(0);
        out.swap(0, main);
        let id = out[0].1;
        if out.len() > 1 || !out[0].0.is_empty() {
            self.parts.insert(id, out);
        }
        Some(id)
    }

    pub fn face(&self, id: FaceId) -> &Face {
        // Faces from other contexts appear after `sync()`; until then fall
        // back to the first face rather than panic.
        self.faces.get(id as usize).unwrap_or(&self.faces[0])
    }

    pub fn face_count(&self) -> usize {
        self.faces.len()
    }

    fn load(&mut self, path: &PathBuf, synthetic: FaceStyle) -> Option<FaceId> {
        if let Some(&id) = self.by_path.get(&(path.clone(), synthetic)) {
            return Some(id);
        }
        // Faces live in a process-wide registry so that every FontContext
        // (one per content thread, one for the UI) agrees on FaceIds, and
        // font data is loaded once.
        let id = {
            let mut reg = registry().lock().unwrap_or_else(|e| e.into_inner());
            match reg.by_key.get(&(path.clone(), synthetic)) {
                Some(&id) => id,
                None => {
                    let mapped = read_font(path).ok()?;
                    let color = rustybuzz::ttf_parser::Face::parse(&mapped, 0).is_ok_and(|f| f.tables().cbdt.is_some() || f.tables().sbix.is_some());
                    let glyphs = if color {
                        Glyphs::Raw { data: Arc::new(mapped), vars: Vec::new(), color: true }
                    } else {
                        let settings = fontdue::FontSettings { collection_index: 0, scale: 40.0, load_substitutions: false };
                        Glyphs::Static(fontdue::Font::from_bytes(&mapped[..], settings).ok()?)
                    };
                    let face = Face { glyphs, path: path.clone(), synthetic_bold: synthetic.bold, synthetic_italic: synthetic.italic, features: Vec::new(), opsz: None, ligatures: false };
                    reg.add(face, (path.clone(), synthetic))?
                }
            }
        };
        self.by_path.insert((path.clone(), synthetic), id);
        self.sync();
        Some(id)
    }

    /// Pick up faces loaded by other contexts (needed before drawing
    /// display lists produced on another thread).
    pub fn sync(&mut self) {
        let reg = registry().lock().unwrap_or_else(|e| e.into_inner());
        if reg.faces.len() > self.faces.len() {
            let start = self.faces.len();
            self.faces.extend(reg.faces[start..].iter().cloned());
        }
    }

    /// Find the font file for one concrete family name.
    fn find_family(&mut self, family: &str, style: FaceStyle) -> Option<FaceId> {
        let key = (normalize(family), style);
        if let Some(r) = self.resolved.get(&key) {
            return *r;
        }
        let fam = &key.0;
        let mut best: Option<(u32, PathBuf, FaceStyle)> = None;
        for f in self.files.iter() {
            let Some(rest) = f.norm.strip_prefix(fam.as_str()) else { continue };
            let Some((fs, rank)) = classify_suffix(rest) else { continue };
            let mut score = rank as u32;
            if fs.bold != style.bold {
                score += 20;
            }
            if fs.italic != style.italic {
                score += 10;
            }
            // Prefer TrueType/OpenType over collections.
            if f.path.extension().map_or(false, |e| e.eq_ignore_ascii_case("ttc")) {
                score += 1;
            }
            if best.as_ref().map_or(true, |b| score < b.0) {
                best = Some((score, f.path.clone(), fs));
            }
        }
        let result = best.and_then(|(_, path, found)| {
            let synthetic = FaceStyle::new(style.bold && !found.bold, style.italic && !found.italic);
            self.load(&path, synthetic)
        });
        self.resolved.insert(key, result);
        result
    }

    /// Resolve a CSS `font-family` list to a face.
    pub fn resolve(&mut self, families: &[String], style: FaceStyle) -> FaceId {
        for fam in families {
            let lower = fam.to_ascii_lowercase();
            if !self.web.is_empty() {
                if let Some(id) = self.web_face(&lower, style) {
                    return id;
                }
            }
            let list: Vec<&str> = match lower.as_str() {
                // Generic families: the system's choice (fontconfig), as
                // other browsers on Linux use.
                "sans-serif" | "system-ui" | "-apple-system" | "blinkmacsystemfont" | "ui-sans-serif" => {
                    let mut l: Vec<&str> = system_generic(0).into_iter().collect();
                    l.extend_from_slice(SANS);
                    l
                }
                "serif" | "ui-serif" => {
                    let mut l: Vec<&str> = system_generic(1).into_iter().collect();
                    l.extend_from_slice(SERIF);
                    l
                }
                "monospace" | "ui-monospace" => {
                    let mut l: Vec<&str> = system_generic(2).into_iter().collect();
                    l.extend_from_slice(MONO);
                    l
                }
                // Named fonts: metric-compatible substitutes first.
                "helvetica" | "helvetica neue" | "arial" | "verdana" | "tahoma" | "segoe ui" | "roboto" => {
                    let mut l = vec![fam.as_str()];
                    l.extend_from_slice(SANS);
                    l
                }
                "times" | "times new roman" | "georgia" => {
                    let mut l = vec![fam.as_str()];
                    l.extend_from_slice(SERIF);
                    l
                }
                "courier" | "courier new" | "menlo" | "monaco" | "consolas" | "sfmono-regular" => {
                    let mut l = vec![fam.as_str()];
                    l.extend_from_slice(MONO);
                    l
                }
                _ => vec![fam.as_str()],
            };
            for f in list {
                if let Some(id) = self.find_family(f, style.basic()) {
                    return id;
                }
            }
        }
        for f in SERIF.iter().chain(SANS).chain(FALLBACK) {
            if let Some(id) = self.find_family(f, style.basic()) {
                return id;
            }
        }
        // Last resort: any font at all.
        let paths: Vec<PathBuf> = self.files.iter().map(|f| f.path.clone()).collect();
        for p in paths {
            if let Some(id) = self.load(&p, FaceStyle::new(false, false)) {
                return id;
            }
        }
        if let Some(id) = self.load(&PathBuf::from(BUILT_IN), style.basic()) {
            return id;
        }
        panic!("raccoon: no usable fonts found; set RACCOON_FONT_DIR");
    }

    /// The `i`th fallback face. Loaded only when reached: a large font
    /// (CJK faces expand to hundreds of MB) must not be loaded because a
    /// symbol is missing that an earlier, smaller font has.
    fn fallback_face(&mut self, i: usize) -> Option<FaceId> {
        if self.fallbacks.len() < FALLBACK.len() {
            self.fallbacks.resize(FALLBACK.len(), None);
        }
        if let Some(r) = self.fallbacks[i] {
            return r;
        }
        let r = self.find_family(FALLBACK[i], FaceStyle::new(false, false));
        self.fallbacks[i] = Some(r);
        r
    }

    /// `c` in the system's colour emoji font.
    fn emoji_glyph(&mut self, c: char) -> Option<(FaceId, u16)> {
        let face = match self.emoji {
            Some(f) => f,
            None => {
                let f = ["Noto Color Emoji", "NotoColorEmoji-Regular", "NotoColorEmojiLegacy", "Apple Color Emoji"].iter().find_map(|n| self.find_family(n, FaceStyle::new(false, false)));
                let f = f.filter(|f| self.face(*f).is_color());
                self.emoji = Some(f);
                f
            }
        }?;
        let g = self.face(face).glyph_index(c);
        (g != 0).then_some((face, g))
    }

    /// Pick a face that has a glyph for `c`, starting with `face`.
    pub fn glyph_for(&mut self, face: FaceId, c: char) -> (FaceId, u16) {
        if let Some(r) = self.char_cache.get(&(face, c)) {
            if let Some(r) = r {
                return *r;
            }
            return (face, 0);
        }
        if is_emoji(c) {
            if let Some(r) = self.emoji_glyph(c) {
                self.char_cache.insert((face, c), Some(r));
                return r;
            }
        }
        let part = self.parts.get(&face).and_then(|p| {
            p.iter().filter(|(r, _)| in_ranges(r, c)).find_map(|(_, f)| {
                let g = self.face(*f).glyph_index(c);
                (g != 0).then_some((*f, g))
            })
        });
        if part.is_some() {
            self.char_cache.insert((face, c), part);
            return part.unwrap();
        }
        let gid = self.face(face).glyph_index(c);
        let res = if gid != 0 || c.is_whitespace() || c.is_control() {
            Some((face, gid))
        } else {
            let mut found = None;
            // Script-specific fonts first: generic fallbacks often have
            // partial coverage (e.g. isolated Arabic forms only).
            for name in script_fonts(c) {
                if let Some(fb) = self.find_family(name, FaceStyle::new(false, false)) {
                    let g = self.face(fb).glyph_index(c);
                    if g != 0 {
                        found = Some((fb, g));
                        break;
                    }
                }
            }
            if found.is_none() {
                for i in 0..FALLBACK.len() {
                    let Some(fb) = self.fallback_face(i) else { continue };
                    let g = self.face(fb).glyph_index(c);
                    if g != 0 {
                        found = Some((fb, g));
                        break;
                    }
                }
            }
            found.or_else(|| self.emoji_glyph(c))
        };
        self.char_cache.insert((face, c), res);
        res.unwrap_or((face, 0))
    }

    pub fn advance(&mut self, face: FaceId, gid: u16, size: f32) -> f32 {
        let key = (face, gid, (size * 64.0) as u32);
        if let Some(&a) = self.advance_cache.get(&key) {
            return a;
        }
        let f = self.face(face);
        let mut a = f.advance(gid, size);
        if f.synthetic_bold {
            a += faux_bold(size);
        }
        self.advance_cache.insert(key, a);
        a
    }

    /// The font's average character width (OS/2 xAvgCharWidth), which
    /// sizes text fields by their `size` attribute; '0' if missing.
    pub fn avg_char_width(&mut self, face: FaceId, size: f32) -> f32 {
        let avg = self.blob(face).and_then(|blob| {
            let raw = rustybuzz::ttf_parser::RawFace::parse(&blob, 0).ok()?;
            let os2 = raw.table(rustybuzz::ttf_parser::Tag::from_bytes(b"OS/2"))?;
            let upem = raw.table(rustybuzz::ttf_parser::Tag::from_bytes(b"head")).filter(|h| h.len() >= 20).map(|h| u16::from_be_bytes([h[18], h[19]]))?;
            let v = i16::from_be_bytes([*os2.get(2)?, *os2.get(3)?]);
            (v > 0 && upem > 0).then(|| v as f32 / upem as f32)
        });
        match avg {
            Some(a) => a * size,
            None => self.measure(face, size, "0"),
        }
    }

    pub fn line_metrics(&self, face: FaceId, size: f32) -> LineMetrics {
        self.face(face).line_metrics(size).unwrap_or(LineMetrics { ascent: size * 0.8, descent: size * 0.2, line_gap: 0.0 })
    }

    /// A glyph's outline in ems, y up: 0 x y (move), 1 x y (line), 4
    /// (close), with curves already flattened.
    pub fn outline(&mut self, face: FaceId, gid: u16) -> Vec<f32> {
        const EM: f32 = 256.0;
        let Some(blob) = self.blob(face) else { return Vec::new() };
        let vars: &[Variation] = match &self.face(face).glyphs {
            Glyphs::Raw { vars, .. } => vars,
            Glyphs::Static(_) => &[],
        };
        let Some(f) = Face::raw(&blob, vars) else { return Vec::new() };
        let mut o = Outline { k: EM / f.units_per_em().max(1) as f32, ..Default::default() };
        f.outline_glyph(rustybuzz::ttf_parser::GlyphId(gid), &mut o);
        let mut out = Vec::with_capacity(o.lines.len() * 3);
        let mut at = None;
        for (p, q) in &o.lines {
            if at != Some(*p) {
                if at.is_some() {
                    out.push(4.0);
                }
                out.extend([0.0, p.0 / EM, p.1 / EM]);
            }
            out.extend([1.0, q.0 / EM, q.1 / EM]);
            at = Some(*q);
        }
        if at.is_some() {
            out.push(4.0);
        }
        out
    }

    /// A character for each glyph of a face that has one.
    pub fn characters(&mut self, face: FaceId) -> HashMap<u16, char> {
        let mut out = HashMap::new();
        let Some(blob) = self.blob(face) else { return out };
        let Some(f) = Face::raw(&blob, &[]) else { return out };
        for t in f.tables().cmap.iter().flat_map(|c| c.subtables).filter(|t| t.is_unicode()) {
            t.codepoints(|c| {
                if let (Some(g), Some(c)) = (t.glyph_index(c), char::from_u32(c)) {
                    // The plain space rather than a no-break one, and so on.
                    let e = out.entry(g.0).or_insert(c);
                    *e = (*e).min(c);
                }
            });
        }
        out
    }

    fn blob(&mut self, face: FaceId) -> Option<Arc<Vec<u8>>> {
        if let Some(b) = self.blobs.get(&face) {
            return b.clone();
        }
        let path = self.face(face).path.clone();
        let web = registry().lock().unwrap_or_else(|e| e.into_inner()).web_data.get(&path).cloned();
        let b = web.or_else(|| read_font(&path).ok().map(Arc::new));
        self.blobs.insert(face, b.clone());
        b
    }

    /// Shape text containing complex scripts with the OpenType shaper.
    /// Glyphs come out in visual order.
    fn shape_complex(&mut self, face: FaceId, size: f32, text: &str, out: &mut Vec<ShapedGlyph>) -> f32 {
        // Split into runs that use one face; marks and joiners stay with
        // their base character's face.
        let mut runs: Vec<(FaceId, String)> = Vec::new();
        let mut chars = text.chars().peekable();
        let mut joined = false;
        while let Some(c) = chars.next() {
            let c = if c == '\u{a0}' { ' ' } else { c };
            // U+FE0F asks for the colour form of the character before it.
            if chars.peek() == Some(&'\u{fe0f}') {
                if let Some((f, _)) = self.emoji_glyph(c) {
                    match runs.last_mut() {
                        Some((rf, s)) if *rf == f => s.push(c),
                        _ => runs.push((f, c.to_string())),
                    }
                    joined = false;
                    continue;
                }
            }
            // Joiners and what they join, variation selectors, skin tones.
            let sequence = joined || matches!(c as u32, 0xFE0E | 0xFE0F | 0x1F3FB..=0x1F3FF | 0x20E3);
            joined = c == '\u{200d}';
            let attach = sequence || matches!(c as u32, 0x300..=0x36F | 0x200C | 0x200D) || (needs_shaping(c) && !is_emoji(c) && !c.is_alphabetic() && !c.is_numeric());
            let f = match runs.last() {
                Some((f, _)) if attach => *f,
                _ => self.glyph_for(face, c).0,
            };
            match runs.last_mut() {
                Some((rf, s)) if *rf == f => s.push(c),
                _ => runs.push((f, c.to_string())),
            }
        }
        let rtl = bidi_class(text) == BidiClass::Rtl;
        if rtl {
            runs.reverse();
        }
        let mut x = 0.0;
        for (f, run) in runs {
            let Some(blob) = self.blob(f) else { continue };
            let Some(mut hb) = rustybuzz::Face::from_slice(&blob, 0) else { continue };
            if let Glyphs::Raw { vars, .. } = &self.face(f).glyphs {
                for (tag, v) in vars {
                    hb.set_variation(rustybuzz::ttf_parser::Tag::from_bytes(tag), *v);
                }
            }
            let upem = hb.units_per_em().max(1) as f32;
            let k = size / upem;
            let mut buf = rustybuzz::UnicodeBuffer::new();
            buf.push_str(&run);
            buf.guess_segment_properties();
            // Numbers stay left-to-right even in Arabic script.
            buf.set_direction(if rtl { rustybuzz::Direction::RightToLeft } else { rustybuzz::Direction::LeftToRight });
            let features: Vec<rustybuzz::Feature> =
                self.face(f).features.iter().map(|(t, v)| rustybuzz::Feature::new(rustybuzz::ttf_parser::Tag::from_bytes(t), *v as u32, ..)).collect();
            let shaped = rustybuzz::shape(&hb, &features, buf);
            let bold = self.face(f).synthetic_bold;
            for (info, pos) in shaped.glyph_infos().iter().zip(shaped.glyph_positions()) {
                let gid = info.glyph_id as u16;
                out.push(ShapedGlyph { face: f, gid, x: x + pos.x_offset as f32 * k, y: -pos.y_offset as f32 * k });
                x += pos.x_advance as f32 * k;
                if bold && pos.x_advance != 0 {
                    x += faux_bold(size);
                }
            }
        }
        x
    }

    /// Words in web fonts with substitutions, such as icon fonts where the
    /// name of an icon turns into its glyph. Results are cached: pages
    /// repeat words, and layout measures them again and again.
    fn shape_ligatures(&mut self, face: FaceId, size: f32, text: &str, out: &mut Vec<ShapedGlyph>) -> f32 {
        const EM: f32 = 1000.0;
        if self.words.get(&face).and_then(|w| w.get(text)).is_none() {
            let mut g = Vec::new();
            let a = self.shape_complex(face, EM, text, &mut g);
            // Characters from other faces: fall back to the plain path's
            // result, which `shape_complex` has just produced.
            if g.iter().any(|g| g.face != face) {
                let k = size / EM;
                out.extend(g.iter().map(|g| ShapedGlyph { x: g.x * k, y: g.y * k, ..*g }));
                return a * k;
            }
            let words = self.words.entry(face).or_default();
            if words.len() > 20_000 {
                words.clear();
            }
            words.insert(text.into(), (g.iter().map(|g| (g.gid, g.x / EM, g.y / EM)).collect(), a / EM));
        }
        let (glyphs, a) = &self.words[&face][text];
        out.extend(glyphs.iter().map(|&(gid, x, y)| ShapedGlyph { face, gid, x: x * size, y: y * size }));
        a * size
    }

    /// Shape `text` into positioned glyphs and return the total advance.
    pub fn shape(&mut self, face: FaceId, size: f32, text: &str, out: &mut Vec<ShapedGlyph>) -> f32 {
        if text.chars().any(needs_shaping) {
            return self.shape_complex(face, size, text, out);
        }
        if self.face(face).ligatures && text.is_ascii() && (text.len() > 1 || !self.face(face).features.is_empty()) {
            return self.shape_ligatures(face, size, text, out);
        }
        let mut x = 0.0;
        let mut prev: Option<(FaceId, u16)> = None;
        for c in text.chars() {
            let c = if c == '\u{a0}' { ' ' } else { c };
            if c == '\u{ad}' || c == '\u{200b}' || c == '\u{200c}' || c == '\u{200d}' || c == '\u{feff}' {
                continue;
            }
            let (f, gid) = self.glyph_for(face, c);
            if let Some((pf, pg)) = prev {
                if pf == f {
                    x += self.kern(f, pg, gid, size);
                }
            }
            out.push(ShapedGlyph { face: f, gid, x, y: 0.0 });
            x += self.advance(f, gid, size);
            prev = Some((f, gid));
        }
        x
    }

    /// Kerning between two glyphs of a face, in pixels at `size`.
    pub fn kern(&mut self, f: FaceId, a: u16, b: u16, size: f32) -> f32 {
        if let Some(&k) = self.kern_cache.get(&(f, a, b)) {
            return k * size;
        }
        let em = self.gpos_pair_kern(f, a, b).unwrap_or_else(|| {
            match &self.face(f).glyphs {
                Glyphs::Static(fnt) => fnt.horizontal_kern_indexed(a, b, 1000.0).map_or(0.0, |k| k / 1000.0),
                Glyphs::Raw { .. } => 0.0,
            }
        });
        self.kern_cache.insert((f, a, b), em);
        em * size
    }

    /// GPOS pair adjustment (`kern` feature) of glyphs a, b in ems.
    fn gpos_pair_kern(&mut self, f: FaceId, a: u16, b: u16) -> Option<f32> {
        use rustybuzz::ttf_parser::{gpos::{PairAdjustment, PositioningSubtable}, GlyphId, Tag};
        if self.gpos_kern.get(&f) == Some(&false) {
            return None;
        }
        // Huge fonts (CJK collections) are not read just for kerning.
        if !self.blobs.contains_key(&f) {
            let path = self.face(f).path.clone();
            let web = registry().lock().unwrap_or_else(|e| e.into_inner()).web_data.contains_key(&path);
            if !web && std::fs::metadata(&path).map_or(true, |m| m.len() > 4 << 20) {
                self.gpos_kern.insert(f, false);
                return None;
            }
        }
        let blob = self.blob(f)?;
        let face = rustybuzz::ttf_parser::Face::parse(&blob, 0).ok()?;
        let Some(gpos) = face.tables().gpos else {
            self.gpos_kern.insert(f, false);
            return None;
        };
        let kern_tag = Tag::from_bytes(b"kern");
        let mut any = false;
        let upem = face.units_per_em().max(1) as f32;
        let (ga, gb) = (GlyphId(a), GlyphId(b));
        let mut seen: Vec<u16> = Vec::new();
        for feat in gpos.features {
            if feat.tag != kern_tag {
                continue;
            }
            any = true;
            for li in feat.lookup_indices {
                if seen.contains(&li) {
                    continue;
                }
                seen.push(li);
                let Some(lookup) = gpos.lookups.get(li) else { continue };
                for si in 0..lookup.subtables.len() {
                    let Some(PositioningSubtable::Pair(p)) = lookup.subtables.get::<PositioningSubtable>(si) else { continue };
                    let hit = match p {
                        PairAdjustment::Format1 { coverage, sets } => coverage.get(ga).and_then(|ci| sets.get(ci)).and_then(|set| set.get(gb)).map(|(v, _)| v.x_advance),
                        PairAdjustment::Format2 { coverage, classes, matrix } => {
                            if coverage.contains(ga) { matrix.get((classes.0.get(ga), classes.1.get(gb))).map(|(v, _)| v.x_advance) } else { None }
                        }
                    };
                    if let Some(v) = hit {
                        // The first subtable covering the pair decides.
                        self.gpos_kern.insert(f, true);
                        return Some(v as f32 / upem);
                    }
                }
            }
        }
        self.gpos_kern.insert(f, any);
        if any { Some(0.0) } else { None }
    }

    pub fn measure(&mut self, face: FaceId, size: f32, text: &str) -> f32 {
        if text.chars().any(needs_shaping) {
            let mut tmp = Vec::new();
            return self.shape_complex(face, size, text, &mut tmp);
        }
        if self.face(face).ligatures && text.is_ascii() && text.len() > 1 {
            return self.shape_ligatures(face, size, text, &mut Vec::new());
        }
        let mut x = 0.0;
        let mut prev: Option<(FaceId, u16)> = None;
        for c in text.chars() {
            let c = if c == '\u{a0}' { ' ' } else { c };
            if c == '\u{ad}' || c == '\u{200b}' {
                continue;
            }
            let (f, gid) = self.glyph_for(face, c);
            if let Some((pf, pg)) = prev {
                if pf == f {
                    x += self.kern(f, pg, gid, size);
                }
            }
            x += self.advance(f, gid, size);
            prev = Some((f, gid));
        }
        x
    }

    /// Bounded caches: call between page loads to release memory.
    pub fn trim_caches(&mut self) {
        if self.advance_cache.len() > 200_000 {
            self.advance_cache.clear();
        }
        if self.kern_cache.len() > 200_000 {
            self.kern_cache.clear();
        }
        self.words.clear();
        if self.char_cache.len() > 100_000 {
            self.char_cache.clear();
        }
        // Shaper font bytes are only kept while in use by the current pages.
        if self.blobs.len() > 16 {
            self.blobs.clear();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn suffixes() {
        assert!(classify_suffix("").is_some());
        assert!(classify_suffix("-bold").unwrap().0.bold);
        assert!(classify_suffix("mono").is_none());
        assert!(classify_suffix("bi").unwrap().0.italic);
    }

    #[test]
    fn resolves_some_font() {
        let mut fc = FontContext::new();
        let f = fc.resolve(&["sans-serif".into()], FaceStyle::new(false, false));
        let w = fc.measure(f, 16.0, "Hello");
        assert!(w > 20.0 && w < 80.0, "width {w}");
    }
}
