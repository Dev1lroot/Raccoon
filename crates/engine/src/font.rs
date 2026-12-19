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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct FaceStyle {
    pub bold: bool,
    pub italic: bool,
}

#[derive(Debug, Clone)]
struct FontFile {
    path: PathBuf,
    /// Normalised stem: lower-case with spaces, `-` and `_` removed.
    norm: String,
}

pub struct Face {
    pub font: fontdue::Font,
    pub path: PathBuf,
    /// The face is a regular weight used for bold text, so it should be emboldened.
    pub synthetic_bold: bool,
    pub synthetic_italic: bool,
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
fn needs_shaping(c: char) -> bool {
    let u = c as u32;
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

/// One `@font-face` the page has loaded, for [`FontContext::set_web_fonts`].
#[derive(Debug, Clone, PartialEq)]
pub struct WebFont {
    /// Lower-case family name.
    pub family: String,
    pub weight: u16,
    pub italic: bool,
    /// The loaded face (registered with [`FontContext::load_web_font`]).
    pub face: FaceId,
}

/// Scanned font files, shared by all contexts (scanning is slow).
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
    Some((FaceStyle { bold, italic }, rank))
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
        }
    }

    /// Register a decoded web font (see [`decode_web_font`]) under `key`
    /// (its URL); loading the same key again reuses the face.
    pub fn load_web_font(&mut self, key: &str, data: Vec<u8>) -> Option<FaceId> {
        let path = PathBuf::from(format!("web:{key}"));
        let id = {
            let mut reg = registry().lock().unwrap_or_else(|e| e.into_inner());
            let plain = FaceStyle { bold: false, italic: false };
            match reg.by_key.get(&(path.clone(), plain)) {
                Some(&id) => id,
                None => {
                    if reg.faces.len() >= FaceId::MAX as usize {
                        return None;
                    }
                    let settings = fontdue::FontSettings { collection_index: 0, scale: 40.0, load_substitutions: false };
                    let font = fontdue::Font::from_bytes(data.as_slice(), settings).ok()?;
                    let id = reg.faces.len() as FaceId;
                    reg.faces.push(Arc::new(Face { font, path: path.clone(), synthetic_bold: false, synthetic_italic: false }));
                    reg.by_key.insert((path.clone(), plain), id);
                    reg.web_data.insert(path, Arc::new(data));
                    id
                }
            }
        };
        self.sync();
        Some(id)
    }

    /// A web font face with synthetic bold/italic added.
    fn web_variant(&mut self, base: FaceId, synthetic: FaceStyle) -> Option<FaceId> {
        let path = self.face(base).path.clone();
        let id = {
            let mut reg = registry().lock().unwrap_or_else(|e| e.into_inner());
            if let Some(&id) = reg.by_key.get(&(path.clone(), synthetic)) {
                id
            } else {
                let data = reg.web_data.get(&path)?.clone();
                let settings = fontdue::FontSettings { collection_index: 0, scale: 40.0, load_substitutions: false };
                let font = fontdue::Font::from_bytes(data.as_slice(), settings).ok()?;
                let id = reg.faces.len() as FaceId;
                reg.faces.push(Arc::new(Face { font, path: path.clone(), synthetic_bold: synthetic.bold, synthetic_italic: synthetic.italic }));
                reg.by_key.insert((path, synthetic), id);
                id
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
        }
    }

    /// The best web face of `family` for `style` (CSS font matching,
    /// simplified to weight distance and italic).
    fn web_face(&mut self, family: &str, style: FaceStyle) -> Option<FaceId> {
        let want = if style.bold { 700 } else { 400 };
        let best = self
            .web
            .iter()
            .filter(|w| w.family == family)
            .min_by_key(|w| ((w.italic != style.italic) as u32) * 10_000 + (w.weight as i32 - want).unsigned_abs())?
            .clone();
        // Missing bold or italic is synthesized, as browsers do.
        let synth = FaceStyle { bold: style.bold && best.weight < 600, italic: style.italic && !best.italic };
        if synth.bold || synth.italic {
            return self.web_variant(best.face, synth).or(Some(best.face));
        }
        Some(best.face)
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
                    if reg.faces.len() >= FaceId::MAX as usize {
                        return None;
                    }
                    let data = std::fs::read(path).ok()?;
                    let settings = fontdue::FontSettings { collection_index: 0, scale: 40.0, load_substitutions: false };
                    let font = fontdue::Font::from_bytes(data, settings).ok()?;
                    let id = reg.faces.len() as FaceId;
                    reg.faces.push(Arc::new(Face { font, path: path.clone(), synthetic_bold: synthetic.bold, synthetic_italic: synthetic.italic }));
                    reg.by_key.insert((path.clone(), synthetic), id);
                    id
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
            let synthetic = FaceStyle {
                bold: style.bold && !found.bold,
                italic: style.italic && !found.italic,
            };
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
                if let Some(id) = self.find_family(f, style) {
                    return id;
                }
            }
        }
        for f in SERIF.iter().chain(SANS).chain(FALLBACK) {
            if let Some(id) = self.find_family(f, style) {
                return id;
            }
        }
        // Last resort: any font at all.
        let paths: Vec<PathBuf> = self.files.iter().map(|f| f.path.clone()).collect();
        for p in paths {
            if let Some(id) = self.load(&p, FaceStyle { bold: false, italic: false }) {
                return id;
            }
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
        let r = self.find_family(FALLBACK[i], FaceStyle { bold: false, italic: false });
        self.fallbacks[i] = Some(r);
        r
    }

    /// Pick a face that has a glyph for `c`, starting with `face`.
    pub fn glyph_for(&mut self, face: FaceId, c: char) -> (FaceId, u16) {
        if let Some(r) = self.char_cache.get(&(face, c)) {
            if let Some(r) = r {
                return *r;
            }
            return (face, 0);
        }
        let gid = self.face(face).font.lookup_glyph_index(c);
        let res = if gid != 0 || c.is_whitespace() || c.is_control() {
            Some((face, gid))
        } else {
            let mut found = None;
            // Script-specific fonts first: generic fallbacks often have
            // partial coverage (e.g. isolated Arabic forms only).
            for name in script_fonts(c) {
                if let Some(fb) = self.find_family(name, FaceStyle { bold: false, italic: false }) {
                    let g = self.face(fb).font.lookup_glyph_index(c);
                    if g != 0 {
                        found = Some((fb, g));
                        break;
                    }
                }
            }
            if found.is_none() {
                for i in 0..FALLBACK.len() {
                    let Some(fb) = self.fallback_face(i) else { continue };
                    let g = self.face(fb).font.lookup_glyph_index(c);
                    if g != 0 {
                        found = Some((fb, g));
                        break;
                    }
                }
            }
            found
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
        let mut a = f.font.metrics_indexed(gid, size).advance_width;
        if f.synthetic_bold {
            a += (size / 24.0).max(0.5);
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
        match self.face(face).font.horizontal_line_metrics(size) {
            Some(m) => LineMetrics { ascent: m.ascent, descent: -m.descent, line_gap: m.line_gap },
            None => LineMetrics { ascent: size * 0.8, descent: size * 0.2, line_gap: 0.0 },
        }
    }

    fn blob(&mut self, face: FaceId) -> Option<Arc<Vec<u8>>> {
        if let Some(b) = self.blobs.get(&face) {
            return b.clone();
        }
        let path = self.face(face).path.clone();
        let web = registry().lock().unwrap_or_else(|e| e.into_inner()).web_data.get(&path).cloned();
        let b = web.or_else(|| std::fs::read(&path).ok().map(Arc::new));
        self.blobs.insert(face, b.clone());
        b
    }

    /// Shape text containing complex scripts with the OpenType shaper.
    /// Glyphs come out in visual order.
    fn shape_complex(&mut self, face: FaceId, size: f32, text: &str, out: &mut Vec<ShapedGlyph>) -> f32 {
        // Split into runs that use one face; marks and joiners stay with
        // their base character's face.
        let mut runs: Vec<(FaceId, String)> = Vec::new();
        for c in text.chars() {
            let c = if c == '\u{a0}' { ' ' } else { c };
            let attach = matches!(c as u32, 0x300..=0x36F | 0x200C | 0x200D) || (needs_shaping(c) && !c.is_alphabetic() && !c.is_numeric());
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
            let Some(hb) = rustybuzz::Face::from_slice(&blob, 0) else { continue };
            let upem = hb.units_per_em().max(1) as f32;
            let k = size / upem;
            let mut buf = rustybuzz::UnicodeBuffer::new();
            buf.push_str(&run);
            buf.guess_segment_properties();
            // Numbers stay left-to-right even in Arabic script.
            buf.set_direction(if rtl { rustybuzz::Direction::RightToLeft } else { rustybuzz::Direction::LeftToRight });
            let shaped = rustybuzz::shape(&hb, &[], buf);
            let bold = self.face(f).synthetic_bold;
            for (info, pos) in shaped.glyph_infos().iter().zip(shaped.glyph_positions()) {
                let gid = info.glyph_id as u16;
                out.push(ShapedGlyph { face: f, gid, x: x + pos.x_offset as f32 * k, y: -pos.y_offset as f32 * k });
                x += pos.x_advance as f32 * k;
                if bold && pos.x_advance != 0 {
                    x += (size / 24.0).max(0.5);
                }
            }
        }
        x
    }

    /// Shape `text` into positioned glyphs and return the total advance.
    pub fn shape(&mut self, face: FaceId, size: f32, text: &str, out: &mut Vec<ShapedGlyph>) -> f32 {
        if text.chars().any(needs_shaping) {
            return self.shape_complex(face, size, text, out);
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
            let fnt = &self.face(f).font;
            fnt.horizontal_kern_indexed(a, b, 1000.0).map_or(0.0, |k| k / 1000.0)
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
        let f = fc.resolve(&["sans-serif".into()], FaceStyle { bold: false, italic: false });
        let w = fc.measure(f, 16.0, "Hello");
        assert!(w > 20.0 && w < 80.0, "width {w}");
    }
}
