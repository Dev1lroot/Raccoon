// SPDX-License-Identifier: AGPL-3.0-or-later
//! CSS Syntax Level 3 tokenizer and parser, selectors and media queries.

use std::fmt;

#[derive(Debug, Clone, PartialEq)]
pub enum Token {
    Ident(String),
    Function(String),
    AtKeyword(String),
    Hash(String),
    Str(String),
    Url(String),
    Delim(char),
    Number(f32),
    Percentage(f32),
    Dimension(f32, String),
    Whitespace,
    Colon,
    Semicolon,
    Comma,
    LBracket,
    RBracket,
    LParen,
    RParen,
    LBrace,
    RBrace,
    Cdo,
    Cdc,
}

/// A component value: a token, a function with arguments, or a simple block.
#[derive(Debug, Clone, PartialEq)]
pub enum Cv {
    T(Token),
    Func(String, Vec<Cv>),
    Block(char, Vec<Cv>),
}

impl Cv {
    pub fn is_ws(&self) -> bool {
        matches!(self, Cv::T(Token::Whitespace))
    }
    pub fn ident(&self) -> Option<&str> {
        match self {
            Cv::T(Token::Ident(s)) => Some(s),
            _ => None,
        }
    }
}

impl fmt::Display for Cv {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Cv::T(t) => match t {
                Token::Ident(s) => write!(f, "{s}"),
                Token::Function(s) => write!(f, "{s}("),
                Token::AtKeyword(s) => write!(f, "@{s}"),
                Token::Hash(s) => write!(f, "#{s}"),
                Token::Str(s) => write!(f, "{s:?}"),
                Token::Url(s) => write!(f, "url({s})"),
                Token::Delim(c) => write!(f, "{c}"),
                Token::Number(n) => write!(f, "{n}"),
                Token::Percentage(n) => write!(f, "{n}%"),
                Token::Dimension(n, u) => write!(f, "{n}{u}"),
                Token::Whitespace => write!(f, " "),
                Token::Colon => write!(f, ":"),
                Token::Semicolon => write!(f, ";"),
                Token::Comma => write!(f, ","),
                Token::LBracket => write!(f, "["),
                Token::RBracket => write!(f, "]"),
                Token::LParen => write!(f, "("),
                Token::RParen => write!(f, ")"),
                Token::LBrace => write!(f, "{{"),
                Token::RBrace => write!(f, "}}"),
                Token::Cdo => write!(f, "<!--"),
                Token::Cdc => write!(f, "-->"),
            },
            Cv::Func(n, a) => {
                write!(f, "{n}(")?;
                for c in a {
                    write!(f, "{c}")?;
                }
                write!(f, ")")
            }
            Cv::Block(c, a) => {
                let close = match c {
                    '(' => ')',
                    '[' => ']',
                    _ => '}',
                };
                write!(f, "{c}")?;
                for x in a {
                    write!(f, "{x}")?;
                }
                write!(f, "{close}")
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Tokenizer
// ---------------------------------------------------------------------------

pub fn tokenize(src: &str) -> Vec<Token> {
    let chars: Vec<char> = src.chars().collect();
    let mut t = Vec::new();
    let mut i = 0;
    let n = chars.len();
    let is_name_start = |c: char| c.is_ascii_alphabetic() || c == '_' || !c.is_ascii();
    let is_name = |c: char| is_name_start(c) || c.is_ascii_digit() || c == '-';

    fn valid_escape(chars: &[char], i: usize) -> bool {
        chars.get(i) == Some(&'\\') && chars.get(i + 1).map_or(false, |c| *c != '\n')
    }
    fn consume_escape(chars: &[char], i: &mut usize) -> char {
        // *i points after the backslash.
        let mut hex = String::new();
        while *i < chars.len() && hex.len() < 6 && chars[*i].is_ascii_hexdigit() {
            hex.push(chars[*i]);
            *i += 1;
        }
        if !hex.is_empty() {
            if *i < chars.len() && chars[*i].is_whitespace() {
                *i += 1;
            }
            let v = u32::from_str_radix(&hex, 16).unwrap_or(0xFFFD);
            return char::from_u32(v).filter(|c| *c != '\0').unwrap_or('\u{FFFD}');
        }
        let c = chars.get(*i).copied().unwrap_or('\u{FFFD}');
        *i += 1;
        c
    }
    let starts_ident = |i: usize| -> bool {
        let c0 = chars.get(i).copied();
        match c0 {
            Some('-') => {
                let c1 = chars.get(i + 1).copied();
                c1.map_or(false, |c| is_name_start(c) || c == '-') || valid_escape(&chars, i + 1)
            }
            Some(c) if is_name_start(c) => true,
            Some('\\') => valid_escape(&chars, i),
            _ => false,
        }
    };
    let consume_name = |i: &mut usize| -> String {
        let mut s = String::new();
        while *i < n {
            let c = chars[*i];
            if is_name(c) {
                s.push(c);
                *i += 1;
            } else if valid_escape(&chars, *i) {
                *i += 1;
                s.push(consume_escape(&chars, i));
            } else {
                break;
            }
        }
        s
    };
    let starts_number = |i: usize| -> bool {
        let c = chars.get(i).copied();
        let c1 = chars.get(i + 1).copied();
        let c2 = chars.get(i + 2).copied();
        match c {
            Some(d) if d.is_ascii_digit() => true,
            Some('.') => c1.map_or(false, |c| c.is_ascii_digit()),
            Some('+') | Some('-') => {
                c1.map_or(false, |c| c.is_ascii_digit())
                    || (c1 == Some('.') && c2.map_or(false, |c| c.is_ascii_digit()))
            }
            _ => false,
        }
    };

    while i < n {
        let c = chars[i];
        // Comments.
        if c == '/' && chars.get(i + 1) == Some(&'*') {
            i += 2;
            while i < n && !(chars[i] == '*' && chars.get(i + 1) == Some(&'/')) {
                i += 1;
            }
            i = (i + 2).min(n);
            continue;
        }
        if c.is_whitespace() {
            while i < n && chars[i].is_whitespace() {
                i += 1;
            }
            t.push(Token::Whitespace);
            continue;
        }
        if c == '"' || c == '\'' {
            i += 1;
            let mut s = String::new();
            while i < n && chars[i] != c {
                if chars[i] == '\\' {
                    i += 1;
                    if i < n && chars[i] == '\n' {
                        i += 1;
                    } else if i < n {
                        s.push(consume_escape(&chars, &mut i));
                    }
                    continue;
                }
                if chars[i] == '\n' {
                    break;
                }
                s.push(chars[i]);
                i += 1;
            }
            i += 1;
            t.push(Token::Str(s));
            continue;
        }
        if starts_number(i) {
            let start = i;
            if chars[i] == '+' || chars[i] == '-' {
                i += 1;
            }
            while i < n && chars[i].is_ascii_digit() {
                i += 1;
            }
            if i + 1 < n && chars[i] == '.' && chars[i + 1].is_ascii_digit() {
                i += 1;
                while i < n && chars[i].is_ascii_digit() {
                    i += 1;
                }
            }
            if i < n && (chars[i] == 'e' || chars[i] == 'E') {
                let j = i + 1;
                let j = if j < n && (chars[j] == '+' || chars[j] == '-') { j + 1 } else { j };
                if j < n && chars[j].is_ascii_digit() {
                    i = j;
                    while i < n && chars[i].is_ascii_digit() {
                        i += 1;
                    }
                }
            }
            let num: String = chars[start..i].iter().collect();
            let v: f32 = num.parse().unwrap_or(0.0);
            if starts_ident(i) {
                let unit = consume_name(&mut i);
                t.push(Token::Dimension(v, unit.to_ascii_lowercase()));
            } else if i < n && chars[i] == '%' {
                i += 1;
                t.push(Token::Percentage(v));
            } else {
                t.push(Token::Number(v));
            }
            continue;
        }
        // U+0-7F is a range only in `unicode-range` (`u+a` is a selector).
        if matches!(c, 'u' | 'U') && chars.get(i + 1) == Some(&'+') {
            let mut decl = t.iter().rev().take_while(|k| !matches!(k, Token::Semicolon | Token::LBrace | Token::RBrace)).collect::<Vec<_>>().into_iter().rev();
            let named = decl.find(|k| **k != Token::Whitespace).is_some_and(|k| matches!(k, Token::Ident(i) if i.eq_ignore_ascii_case("unicode-range")));
            if named {
                let start = i;
                i += 2;
                while i < n && (chars[i].is_ascii_hexdigit() || matches!(chars[i], '?' | '-')) {
                    i += 1;
                }
                t.push(Token::Ident(chars[start..i].iter().collect()));
                continue;
            }
        }
        if starts_ident(i) {
            let name = consume_name(&mut i);
            if i < n && chars[i] == '(' {
                i += 1;
                if name.eq_ignore_ascii_case("url") {
                    let mut j = i;
                    while j < n && chars[j].is_whitespace() {
                        j += 1;
                    }
                    if j < n && (chars[j] == '"' || chars[j] == '\'') {
                        t.push(Token::Function("url".into()));
                        i = j;
                        continue;
                    }
                    i = j;
                    let mut s = String::new();
                    while i < n && chars[i] != ')' {
                        if chars[i] == '\\' {
                            i += 1;
                            s.push(consume_escape(&chars, &mut i));
                            continue;
                        }
                        s.push(chars[i]);
                        i += 1;
                    }
                    i += 1;
                    t.push(Token::Url(s.trim().to_owned()));
                    continue;
                }
                t.push(Token::Function(name.to_ascii_lowercase()));
            } else {
                t.push(Token::Ident(name));
            }
            continue;
        }
        i += 1;
        let tok = match c {
            '#' => {
                if i < n && (is_name(chars[i]) || valid_escape(&chars, i)) {
                    Token::Hash(consume_name(&mut i))
                } else {
                    Token::Delim('#')
                }
            }
            '@' => {
                if starts_ident(i) {
                    Token::AtKeyword(consume_name(&mut i).to_ascii_lowercase())
                } else {
                    Token::Delim('@')
                }
            }
            '(' => Token::LParen,
            ')' => Token::RParen,
            '[' => Token::LBracket,
            ']' => Token::RBracket,
            '{' => Token::LBrace,
            '}' => Token::RBrace,
            ',' => Token::Comma,
            ':' => Token::Colon,
            ';' => Token::Semicolon,
            '<' if chars.get(i..i + 3) == Some(&['!', '-', '-']) => {
                i += 3;
                Token::Cdo
            }
            '-' if chars.get(i..i + 2) == Some(&['-', '>']) => {
                i += 2;
                Token::Cdc
            }
            '\\' => {
                // Invalid escape at top level.
                Token::Delim('\\')
            }
            other => Token::Delim(other),
        };
        t.push(tok);
    }
    t
}

// ---------------------------------------------------------------------------
// Component value parsing
// ---------------------------------------------------------------------------

struct Parser {
    toks: Vec<Token>,
    pos: usize,
}

impl Parser {
    fn next(&mut self) -> Option<Token> {
        let t = self.toks.get(self.pos).cloned();
        self.pos += 1;
        t
    }
    #[allow(dead_code)]
    fn peek(&self) -> Option<&Token> {
        self.toks.get(self.pos)
    }

    fn component(&mut self, t: Token) -> Cv {
        match t {
            Token::Function(name) => Cv::Func(name, self.until(Token::RParen)),
            Token::LParen => Cv::Block('(', self.until(Token::RParen)),
            Token::LBracket => Cv::Block('[', self.until(Token::RBracket)),
            Token::LBrace => Cv::Block('{', self.until(Token::RBrace)),
            other => Cv::T(other),
        }
    }

    fn until(&mut self, end: Token) -> Vec<Cv> {
        let mut v = Vec::new();
        while let Some(t) = self.next() {
            if t == end {
                break;
            }
            let c = self.component(t);
            v.push(c);
        }
        v
    }
}

pub fn parse_component_values(src: &str) -> Vec<Cv> {
    let mut p = Parser { toks: tokenize(src), pos: 0 };
    let mut v = Vec::new();
    while let Some(t) = p.next() {
        let c = p.component(t);
        v.push(c);
    }
    v
}

// ---------------------------------------------------------------------------
// Stylesheet model
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
pub struct Declaration {
    pub name: String,
    pub value: Vec<Cv>,
    pub important: bool,
}

#[derive(Debug, Clone)]
pub struct StyleRule {
    pub selectors: Vec<Selector>,
    pub declarations: Vec<Declaration>,
    /// All of these media query lists must match.
    pub media: Vec<MediaQueryList>,
    /// The cascade layer it is in: an index into `Stylesheet::layers`.
    pub layer: Option<u32>,
}

#[derive(Debug, Clone)]
pub struct Import {
    /// Unresolved until absolutized.
    pub url: String,
    pub media: Vec<MediaQueryList>,
    pub layer: Option<u32>,
}

#[derive(Debug, Clone, Default)]
pub struct Stylesheet {
    pub rules: Vec<StyleRule>,
    pub imports: Vec<Import>,
    /// Full names of the cascade layers (`a.b`), in order of appearance.
    /// Unnamed ones are called `#n`.
    pub layers: Vec<String>,
    /// How many of `layers` come before what the first `@import` brings in.
    pub first_layers: usize,
    pub font_faces: Vec<FontFaceRule>,
    /// `@property` rules.
    pub properties: Vec<PropertyRule>,
    pub keyframes: Vec<KeyframesRule>,
}

impl Stylesheet {
    /// The index of layer `name` (None: a new unnamed one) inside `parent`.
    fn layer(&mut self, parent: Option<u32>, name: Option<&str>) -> u32 {
        let own = name.map_or_else(|| format!("#{}", self.layers.len()), str::to_owned);
        let full = match parent {
            Some(p) => format!("{}.{own}", self.layers[p as usize]),
            None => own,
        };
        let i = self.layers.iter().position(|l| *l == full).unwrap_or_else(|| {
            self.layers.push(full);
            self.layers.len() - 1
        });
        i as u32
    }
}

/// An `@keyframes` rule.
#[derive(Debug, Clone)]
pub struct KeyframesRule {
    pub name: String,
    pub media: Vec<MediaQueryList>,
    /// (offset 0 to 1, declarations), by offset.
    pub frames: crate::anim::Keyframes,
}

fn parse_keyframes(prelude: &[Cv], block: &[Cv], media: &[MediaQueryList]) -> Option<KeyframesRule> {
    let name = prelude.iter().find_map(|c| match c {
        Cv::T(Token::Str(s)) => Some(s.clone()),
        c => c.ident().map(str::to_owned),
    })?;
    let mut frames: Vec<(f32, Vec<Declaration>)> = Vec::new();
    let mut at: Vec<f32> = Vec::new();
    for c in block {
        match c {
            Cv::T(Token::Percentage(p)) if (0.0..=100.0).contains(p) => at.push(p / 100.0),
            Cv::Block('{', b) => {
                // `!important` declarations do not count in keyframes.
                let decls: Vec<Declaration> = parse_declarations(b).into_iter().filter(|d| !d.important).collect();
                for o in at.drain(..) {
                    match frames.iter_mut().find(|f| f.0 == o) {
                        Some(f) => f.1.extend(decls.iter().cloned()),
                        None => frames.push((o, decls.clone())),
                    }
                }
            }
            c => match c.ident().map(str::to_ascii_lowercase).as_deref() {
                Some("from") => at.push(0.0),
                Some("to") => at.push(1.0),
                _ => {}
            },
        }
    }
    frames.sort_by(|a, b| a.0.total_cmp(&b.0));
    Some(KeyframesRule { name, media: media.to_vec(), frames: std::sync::Arc::new(frames) })
}

/// An `@property` rule: a custom property with a starting value.
#[derive(Debug, Clone, PartialEq)]
pub struct PropertyRule {
    pub name: String,
    pub inherits: bool,
    pub initial: Option<Vec<Cv>>,
}

/// An `@font-face` rule.
#[derive(Debug, Clone, PartialEq)]
pub struct FontFaceRule {
    /// Lower-case family name.
    pub family: String,
    /// Usable sources in order (URLs as written until absolutized).
    pub src: Vec<String>,
    /// Weight range (a single weight is lo == hi).
    pub weight: (u16, u16),
    pub italic: bool,
    /// `unicode-range` (empty: everything).
    pub ranges: std::sync::Arc<[(u32, u32)]>,
    pub media: Vec<MediaQueryList>,
}

/// `U+26`, `U+0-7F` or `U+4??`.
fn parse_unicode_range(r: &str) -> Option<(u32, u32)> {
    let r = r.get(2..)?;
    let hex = |s: &str| u32::from_str_radix(s, 16).ok();
    match r.split_once('-') {
        Some((a, b)) => Some((hex(a)?, hex(b)?)),
        None => Some((hex(&r.replace('?', "0"))?, hex(&r.replace('?', "F"))?)),
    }
}

fn parse_font_face(decls: &[Declaration], media: &[MediaQueryList]) -> Option<FontFaceRule> {
    let mut family = None;
    let mut src = Vec::new();
    let mut weight = (400u16, 400u16);
    let mut italic = false;
    let mut ranges = Vec::new();
    for d in decls {
        let toks: Vec<&Cv> = d.value.iter().filter(|c| !c.is_ws()).collect();
        match d.name.as_str() {
            "font-family" => {
                family = match toks.first() {
                    Some(Cv::T(Token::Str(s))) => Some(s.trim().to_ascii_lowercase()),
                    _ => {
                        let words: Vec<&str> = toks.iter().filter_map(|c| c.ident()).collect();
                        (!words.is_empty()).then(|| words.join(" ").to_ascii_lowercase())
                    }
                };
            }
            "src" => {
                // url(...) [format(...)] [tech(...)], ...  local() is skipped:
                // we do not search system fonts by full name.
                for part in d.value.split(|c| matches!(c, Cv::T(Token::Comma))) {
                    let mut url = None;
                    let mut ok = true;
                    for c in part {
                        match c {
                            Cv::T(Token::Url(u)) => url = Some(u.clone()),
                            Cv::Func(f, args) if f.eq_ignore_ascii_case("url") => {
                                if let Some(Cv::T(Token::Str(s))) = args.iter().find(|a| !a.is_ws()) {
                                    url = Some(s.clone());
                                }
                            }
                            Cv::Func(f, args) if f.eq_ignore_ascii_case("format") => {
                                let fmt = args.iter().find_map(|a| match a {
                                    Cv::T(Token::Str(s)) => Some(s.to_ascii_lowercase()),
                                    Cv::T(Token::Ident(s)) => Some(s.to_ascii_lowercase()),
                                    _ => None,
                                });
                                if let Some(f) = fmt {
                                    ok = matches!(f.as_str(), "woff2" | "woff" | "truetype" | "opentype" | "woff2-variations" | "woff-variations" | "truetype-variations" | "opentype-variations");
                                }
                            }
                            _ => {}
                        }
                    }
                    if let Some(u) = url.filter(|u| ok && !u.ends_with(".eot") && !u.contains(".svg")) {
                        src.push(u);
                    }
                }
            }
            "font-weight" => {
                let w = |c: &&Cv| match c {
                    Cv::T(Token::Number(n)) => Some(n.clamp(1.0, 1000.0) as u16),
                    Cv::T(Token::Ident(i)) if i.eq_ignore_ascii_case("bold") => Some(700),
                    Cv::T(Token::Ident(i)) if i.eq_ignore_ascii_case("normal") => Some(400),
                    _ => None,
                };
                let ws: Vec<u16> = toks.iter().filter_map(w).collect();
                if let Some(&lo) = ws.first() {
                    weight = (lo, *ws.get(1).unwrap_or(&lo));
                }
            }
            "unicode-range" => ranges = toks.iter().filter_map(|c| parse_unicode_range(c.ident()?)).collect(),
            "font-style" => {
                italic = toks.first().and_then(|c| c.ident()).map_or(false, |s| s.eq_ignore_ascii_case("italic") || s.eq_ignore_ascii_case("oblique"));
            }
            _ => {}
        }
    }
    let family = family?;
    (!src.is_empty()).then(|| FontFaceRule { family, src, weight, italic, ranges: ranges.into(), media: media.to_vec() })
}

pub fn parse_stylesheet(src: &str) -> Stylesheet {
    let cvs = parse_component_values(src);
    let mut sheet = Stylesheet::default();
    parse_rule_list(&cvs, &Scope { media: &[], layer: None, top: true }, &mut sheet);
    sheet
}

/// Where a rule stands: the conditions and the cascade layer around it.
#[derive(Clone, Copy)]
struct Scope<'a> {
    media: &'a [MediaQueryList],
    /// Index into `Stylesheet::layers`.
    layer: Option<u32>,
    top: bool,
}

/// Take an at-rule's prelude and block, from after its name.
fn take_at_rule<'a>(cvs: &'a [Cv], i: &mut usize) -> (Vec<Cv>, Option<&'a [Cv]>) {
    let mut prelude = Vec::new();
    while *i < cvs.len() {
        *i += 1;
        match &cvs[*i - 1] {
            Cv::T(Token::Semicolon) => return (prelude, None),
            Cv::Block('{', b) => return (prelude, Some(b)),
            other => prelude.push(other.clone()),
        }
    }
    (prelude, None)
}

fn parse_rule_list(cvs: &[Cv], at: &Scope, sheet: &mut Stylesheet) {
    let mut i = 0;
    while i < cvs.len() {
        match &cvs[i] {
            Cv::T(Token::Whitespace) | Cv::T(Token::Cdo) | Cv::T(Token::Cdc) => {
                i += 1;
            }
            Cv::T(Token::AtKeyword(name)) => {
                i += 1;
                let (prelude, block) = take_at_rule(cvs, &mut i);
                at_rule(name, &prelude, block, at, sheet, &mut |b, at, sheet| parse_rule_list(b, at, sheet));
            }
            _ => {
                let mut prelude = Vec::new();
                let mut block = None;
                while i < cvs.len() {
                    match &cvs[i] {
                        Cv::Block('{', b) => {
                            block = Some(b);
                            i += 1;
                            break;
                        }
                        other => prelude.push(other.clone()),
                    }
                    i += 1;
                }
                if let Some(b) = block {
                    if let Some(selectors) = parse_selector_list(&prelude) {
                        style_rule(&selectors, b, at, sheet, 0);
                    }
                }
            }
        }
    }
}

/// A style rule's block: its declarations, then the rules nested in it
/// (`&`, implied descendants, and conditional at-rules).
fn style_rule(selectors: &[Selector], block: &[Cv], at: &Scope, sheet: &mut Stylesheet, depth: u32) {
    let (declarations, nested) = parse_declarations_and_nested(block);
    if !declarations.is_empty() {
        sheet.rules.push(StyleRule { selectors: selectors.to_vec(), declarations, media: at.media.to_vec(), layer: at.layer });
    }
    if depth > 16 {
        return;
    }
    for (prelude, block) in nested {
        let start = prelude.iter().position(|c| !c.is_ws()).unwrap_or(0);
        if let Some(Cv::T(Token::AtKeyword(name))) = prelude.get(start) {
            if matches!(name.as_str(), "media" | "supports" | "layer" | "container" | "scope") {
                at_rule(name, &prelude[start + 1..], Some(&block), at, sheet, &mut |b, at, sheet| style_rule(selectors, b, at, sheet, depth + 1));
            }
        } else if let Some(ns) = nest_selectors(selectors, &prelude) {
            style_rule(&ns, &block, at, sheet, depth + 1);
        }
    }
}

/// The names in an `@layer` prelude: `a, b.c`.
fn layer_names(prelude: &[Cv]) -> Vec<String> {
    let text: String = prelude.iter().filter(|c| !c.is_ws()).map(|c| c.to_string()).collect();
    text.split(',').filter(|n| !n.is_empty()).map(str::to_owned).collect()
}

fn nest_selectors(parents: &[Selector], prelude: &[Cv]) -> Option<Vec<Selector>> {
    let text: String = prelude.iter().map(|c| c.to_string()).collect();
    if text.trim_start().starts_with('@') {
        return None;
    }
    let parent_text: Vec<String> = parents.iter().map(|p| p.source.clone()).collect();
    let mut out = Vec::new();
    for part in text.split(',') {
        let part = part.trim();
        for p in &parent_text {
            let s = if part.contains('&') { part.replace('&', p) } else { format!("{p} {part}") };
            let cvs = parse_component_values(&s);
            if let Some(mut sels) = parse_selector_list(&cvs) {
                out.append(&mut sels);
            }
        }
    }
    if out.is_empty() {
        None
    } else {
        Some(out)
    }
}

/// `inner` parses the contents of a conditional group.
fn at_rule(name: &str, prelude: &[Cv], block: Option<&[Cv]>, at: &Scope, sheet: &mut Stylesheet, inner: &mut dyn FnMut(&[Cv], &Scope, &mut Stylesheet)) {
    let media = at.media;
    let nested = Scope { top: false, ..*at };
    match name {
        "media" => {
            if let Some(b) = block {
                let mut m = media.to_vec();
                m.push(parse_media_query_list(prelude));
                inner(b, &Scope { media: &m, ..nested }, sheet);
            }
        }
        "supports" => {
            if let Some(b) = block {
                if eval_supports(prelude) {
                    inner(b, &nested, sheet);
                }
            }
        }
        "layer" => {
            let names = layer_names(prelude);
            match block {
                Some(b) => {
                    let id = sheet.layer(at.layer, names.first().map(String::as_str));
                    inner(b, &Scope { layer: Some(id), ..nested }, sheet);
                }
                None => {
                    for n in names {
                        sheet.layer(at.layer, Some(&n));
                    }
                }
            }
        }
        "property" => {
            let name = prelude.iter().find_map(|c| c.ident()).filter(|n| n.starts_with("--"));
            if let (Some(name), Some(b)) = (name, block) {
                let decls = parse_declarations(b);
                let get = |n: &str| decls.iter().find(|d| d.name == n).map(|d| &d.value);
                sheet.properties.push(PropertyRule {
                    name: name.to_owned(),
                    inherits: get("inherits").map_or(false, |v| v.iter().any(|c| c.ident() == Some("true"))),
                    initial: get("initial-value").cloned(),
                });
            }
        }
        "keyframes" | "-webkit-keyframes" | "-moz-keyframes" => {
            if let Some(k) = block.and_then(|b| parse_keyframes(prelude, b, media)) {
                sheet.keyframes.push(k);
            }
        }
        "font-face" => {
            if let Some(b) = block {
                if let Some(f) = parse_font_face(&parse_declarations(b), media) {
                    sheet.font_faces.push(f);
                }
            }
        }
        "container" | "scope" | "document" | "-moz-document" => {
            if let Some(b) = block {
                inner(b, &nested, sheet);
            }
        }
        "import" if at.top => {
            let mut url = None;
            let mut rest = Vec::new();
            for c in prelude {
                match c {
                    Cv::T(Token::Url(u)) | Cv::T(Token::Str(u)) if url.is_none() => url = Some(u.clone()),
                    Cv::Func(f, args) if f == "url" && url.is_none() => {
                        if let Some(Cv::T(Token::Str(s))) = args.iter().find(|a| !a.is_ws()) {
                            url = Some(s.clone());
                        }
                    }
                    other => rest.push(other.clone()),
                }
            }
            // `layer`, `layer(name)` and `supports(..)` come before the media.
            let mut layer = None;
            rest.retain(|c| match c {
                Cv::T(Token::Ident(i)) if i.eq_ignore_ascii_case("layer") => {
                    layer = Some(None);
                    false
                }
                Cv::Func(f, args) if f.eq_ignore_ascii_case("layer") => {
                    layer = Some(layer_names(args).into_iter().next());
                    false
                }
                Cv::Func(f, args) if f.eq_ignore_ascii_case("supports") => {
                    if !eval_supports(args) && !eval_supports(&[Cv::Block('(', args.clone())]) {
                        url = None;
                    }
                    false
                }
                _ => true,
            });
            if let Some(u) = url {
                let layer = layer.map(|n| sheet.layer(None, n.as_deref()));
                if sheet.imports.is_empty() {
                    sheet.first_layers = sheet.layers.len();
                }
                let mut m = media.to_vec();
                if rest.iter().any(|c| !c.is_ws()) {
                    m.push(parse_media_query_list(&rest));
                }
                sheet.imports.push(Import { url: u, media: m, layer });
            }
        }
        _ => {}
    }
}

fn eval_supports(prelude: &[Cv]) -> bool {
    let toks: Vec<&Cv> = prelude.iter().filter(|c| !c.is_ws()).collect();
    supports_cond(&toks)
}

/// `@supports` condition: `not X`, `X and Y…`, `X or Y…`.
fn supports_cond(toks: &[&Cv]) -> bool {
    if toks.is_empty() {
        return false;
    }
    if toks[0].ident().map_or(false, |i| i.eq_ignore_ascii_case("not")) {
        return toks.get(1).map_or(false, |t| !supports_term(t));
    }
    let mut result = supports_term(toks[0]);
    let mut k = 1;
    while k + 1 < toks.len() {
        let op = toks[k].ident().map(|i| i.to_ascii_lowercase());
        let v = supports_term(toks[k + 1]);
        match op.as_deref() {
            Some("and") => result = result && v,
            Some("or") => result = result || v,
            _ => return false,
        }
        k += 2;
    }
    result
}

fn supports_term(t: &Cv) -> bool {
    match t {
        Cv::Block('(', inner) => {
            let toks: Vec<&Cv> = inner.iter().filter(|c| !c.is_ws()).collect();
            match (toks.first(), toks.get(1)) {
                (Some(Cv::T(Token::Ident(name))), Some(Cv::T(Token::Colon))) => {
                    let colon = inner.iter().position(|c| matches!(c, Cv::T(Token::Colon))).unwrap();
                    supports_decl(&name.to_ascii_lowercase(), &inner[colon + 1..])
                }
                _ => supports_cond(&toks),
            }
        }
        Cv::Func(f, args) => match f.to_ascii_lowercase().as_str() {
            "selector" => parse_selector_list(args).map_or(false, |l| l.iter().all(selector_supported)),
            "font-format" => args.iter().filter_map(|a| a.ident()).all(|i| matches!(i.to_ascii_lowercase().as_str(), "woff" | "woff2" | "truetype" | "opentype")),
            _ => false,
        },
        _ => false,
    }
}

fn selector_supported(s: &Selector) -> bool {
    if s.pseudo_element == Some(PseudoElement::Unsupported) {
        return false;
    }
    fn compound_ok(c: &Compound) -> bool {
        c.pseudos.iter().all(|p| match p {
            PseudoClass::Never => false,
            PseudoClass::Has(l) => !l.is_empty() && l.iter().all(|(_, s)| selector_supported(s)),
            PseudoClass::Not(l) | PseudoClass::Is(l) | PseudoClass::Where(l) => l.iter().all(selector_supported),
            _ => true,
        })
    }
    s.compounds.iter().all(compound_ok)
}

/// Whether we would apply `name: value`.
fn supports_decl(name: &str, value: &[Cv]) -> bool {
    const NO_PROPS: &[&str] = &[
        "backdrop-filter", "container", "container-type", "container-name", "anchor-name", "position-anchor",
        "position-area", "position-try", "field-sizing", "view-transition-name", "view-transition-class",
        "scroll-timeline", "view-timeline", "animation-timeline", "animation-range", "interpolate-size",
        "reading-flow", "text-box", "text-box-trim", "initial-letter", "math-depth", "hyphenate-limit-chars",
    ];
    if NO_PROPS.contains(&name) {
        return false;
    }
    if name.starts_with("-webkit-") || name.starts_with("-moz-") {
        let ok = name.contains("mask") || name.contains("appearance") || name.contains("box-") || name.contains("user-select") || name.contains("line-clamp");
        if !ok {
            return false;
        }
    }
    let text: String = value.iter().map(|c| c.to_string()).collect::<String>().to_ascii_lowercase();
    const NO_VALUES: &[&str] = &[
        "anchor(", "anchor-size(", "(from ", "subgrid", "masonry", "if(", "attr(", "round(", "mod(", "rem(",
        "sibling-", "progress(", "calc-size(", "contrast-color(",
    ];
    if NO_VALUES.iter().any(|v| text.contains(v)) {
        return false;
    }
    if name == "text-wrap" || name == "text-wrap-style" {
        return matches!(text.trim(), "wrap" | "nowrap" | "balance");
    }
    true
}

/// Parse the body of a style rule or a `style` attribute.
pub fn parse_declarations(cvs: &[Cv]) -> Vec<Declaration> {
    parse_declarations_and_nested(cvs).0
}

fn parse_declarations_and_nested(cvs: &[Cv]) -> (Vec<Declaration>, Vec<(Vec<Cv>, Vec<Cv>)>) {
    let mut out = Vec::new();
    let mut nested = Vec::new();
    let mut i = 0;
    while i < cvs.len() {
        // Collect up to the next top-level ';' or a `{}` block (nested rule).
        let start = i;
        let mut nested_block = None;
        while i < cvs.len() {
            match &cvs[i] {
                Cv::T(Token::Semicolon) => break,
                Cv::Block('{', b) => {
                    nested_block = Some(b.clone());
                    break;
                }
                _ => i += 1,
            }
        }
        let item = &cvs[start..i.min(cvs.len())];
        i += 1;
        if let Some(b) = nested_block {
            nested.push((item.to_vec(), b));
            continue;
        }
        let mut j = 0;
        while j < item.len() && item[j].is_ws() {
            j += 1;
        }
        let Some(Cv::T(Token::Ident(name))) = item.get(j) else { continue };
        j += 1;
        while j < item.len() && item[j].is_ws() {
            j += 1;
        }
        if !matches!(item.get(j), Some(Cv::T(Token::Colon))) {
            continue;
        }
        j += 1;
        let mut value: Vec<Cv> = item[j..].to_vec();
        // Trim whitespace and detect !important.
        while value.last().map_or(false, |c| c.is_ws()) {
            value.pop();
        }
        let mut important = false;
        let len = value.len();
        if len >= 2 {
            if let (Cv::T(Token::Delim('!')), Some(id)) = (&value[len - 2], value[len - 1].ident()) {
                if id.eq_ignore_ascii_case("important") {
                    important = true;
                    value.truncate(len - 2);
                }
            } else if len >= 3 {
                if let (Cv::T(Token::Delim('!')), true, Some(id)) =
                    (&value[len - 3], value[len - 2].is_ws(), value[len - 1].ident())
                {
                    if id.eq_ignore_ascii_case("important") {
                        important = true;
                        value.truncate(len - 3);
                    }
                }
            }
        }
        while value.first().map_or(false, |c| c.is_ws()) {
            value.remove(0);
        }
        while value.last().map_or(false, |c| c.is_ws()) {
            value.pop();
        }
        let name = if name.starts_with("--") { name.clone() } else { name.to_ascii_lowercase() };
        out.push(Declaration { name, value, important });
    }
    (out, nested)
}

pub fn parse_style_attribute(src: &str) -> Vec<Declaration> {
    parse_declarations(&parse_component_values(src))
}

// ---------------------------------------------------------------------------
// Selectors
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Combinator {
    Descendant,
    Child,
    NextSibling,
    SubsequentSibling,
}

#[derive(Debug, Clone, PartialEq)]
pub enum AttrOp {
    Exists,
    Eq(String),
    Includes(String),
    DashMatch(String),
    Prefix(String),
    Suffix(String),
    Substring(String),
}

#[derive(Debug, Clone, PartialEq)]
pub struct AttrSel {
    pub name: String,
    pub op: AttrOp,
    pub case_insensitive: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub enum PseudoClass {
    /// Focused, and the focus should be shown (text fields, keyboard focus).
    FocusVisible,
    /// The element shown fullscreen (Fullscreen API).
    Fullscreen,
    FocusWithin,
    PlaceholderShown,
    ReadOnly,
    ReadWrite,
    Required,
    Optional,
    /// The value a field has is one its form accepts.
    Valid,
    Invalid,
    FirstChild,
    LastChild,
    OnlyChild,
    FirstOfType,
    LastOfType,
    OnlyOfType,
    NthChild(i32, i32),
    NthLastChild(i32, i32),
    NthOfType(i32, i32),
    NthLastOfType(i32, i32),
    Link,
    Visited,
    Hover,
    Active,
    Focus,
    Root,
    Empty,
    Checked,
    Disabled,
    Enabled,
    Not(Vec<Selector>),
    Is(Vec<Selector>),
    Where(Vec<Selector>),
    /// `:has(<relative selector list>)`: (leading combinator, selector).
    Has(Vec<(Combinator, Selector)>),
    /// An open popover (Popover API).
    PopoverOpen,
    /// A dialog opened with showModal().
    Modal,
    /// `:open`: details/dialog with the open attribute.
    Open,
    /// `:state(name)`: a custom state of a custom element.
    State(String),
    Never,
    /// `:host` / `:host(<compound>)`: matches only the shadow host, seen
    /// from inside its shadow tree.
    Host(Option<Vec<Selector>>),
    /// `:host-context(<compound>)`: the host, if it or an ancestor matches.
    HostContext(Vec<Selector>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PseudoElement {
    Before,
    After,
    Marker,
    Placeholder,
    Selection,
    /// The layer behind a modal dialog or open popover.
    Backdrop,
    Unsupported,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Compound {
    pub tag: Option<String>,
    pub id: Option<String>,
    pub classes: Vec<String>,
    pub attrs: Vec<AttrSel>,
    pub pseudos: Vec<PseudoClass>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Selector {
    /// Compounds from right to left; `combinators[i]` joins `compounds[i]`
    /// to `compounds[i + 1]`.
    pub compounds: Vec<Compound>,
    pub combinators: Vec<Combinator>,
    pub pseudo_element: Option<PseudoElement>,
    /// `::slotted(<compound>)`: the compounds match a slot, and this the
    /// light-DOM element assigned to it.
    pub slotted: Option<Vec<Selector>>,
    pub specificity: u32,
    pub source: String,
}

impl Selector {
    pub fn rightmost(&self) -> &Compound {
        &self.compounds[0]
    }
}

fn spec_of_compound(c: &Compound) -> (u32, u32, u32) {
    let mut a = c.id.is_some() as u32;
    let mut b = (c.classes.len() + c.attrs.len()) as u32;
    let mut cc = c.tag.is_some() as u32;
    for p in &c.pseudos {
        match p {
            PseudoClass::Where(_) => {}
            PseudoClass::Has(l) => {
                let m = l.iter().map(|(_, s)| s.specificity).max().unwrap_or(0);
                a += m >> 20;
                b += (m >> 10) & 0x3ff;
                cc += m & 0x3ff;
            }
            PseudoClass::Not(l) | PseudoClass::Is(l) | PseudoClass::HostContext(l) | PseudoClass::Host(Some(l)) => {
                if matches!(p, PseudoClass::Host(_) | PseudoClass::HostContext(_)) {
                    b += 1;
                }
                let m = l.iter().map(|s| s.specificity).max().unwrap_or(0);
                a += m >> 20;
                b += (m >> 10) & 0x3ff;
                cc += m & 0x3ff;
            }
            _ => b += 1,
        }
    }
    (a, b, cc)
}

/// `:has()` arguments: selectors that may start with `>`, `+` or `~`.
fn parse_relative_list(args: &[Cv]) -> Vec<(Combinator, Selector)> {
    let mut out = Vec::new();
    for part in args.split(|c| matches!(c, Cv::T(Token::Comma))) {
        let mut k = 0;
        while k < part.len() && part[k].is_ws() {
            k += 1;
        }
        let comb = match part.get(k) {
            Some(Cv::T(Token::Delim('>'))) => Combinator::Child,
            Some(Cv::T(Token::Delim('+'))) => Combinator::NextSibling,
            Some(Cv::T(Token::Delim('~'))) => Combinator::SubsequentSibling,
            _ => Combinator::Descendant,
        };
        let rest = if comb == Combinator::Descendant { &part[k..] } else { &part[k + 1..] };
        if let Some(sel) = parse_selector(rest) {
            out.push((comb, sel));
        }
    }
    out
}

pub fn parse_selector_list(prelude: &[Cv]) -> Option<Vec<Selector>> {
    let mut out = Vec::new();
    for part in prelude.split(|c| matches!(c, Cv::T(Token::Comma))) {
        // Invalid selectors in a list invalidate the whole rule (spec), but
        // being lenient renders more real pages correctly.
        if let Some(s) = parse_selector(part) {
            out.push(s);
        }
    }
    if out.is_empty() {
        None
    } else {
        Some(out)
    }
}

fn parse_nth(args: &[Cv]) -> Option<(i32, i32)> {
    let s: String = args
        .iter()
        .map(|c| c.to_string())
        .collect::<String>()
        .to_ascii_lowercase();
    // Strip an `of S` clause (unsupported; treat as plain nth-child).
    let s = s.split(" of ").next().unwrap_or("").replace(' ', "");
    match s.as_str() {
        "odd" => return Some((2, 1)),
        "even" => return Some((2, 0)),
        _ => {}
    }
    if let Some(npos) = s.find('n') {
        let a_part = &s[..npos];
        let a = match a_part {
            "" | "+" => 1,
            "-" => -1,
            x => x.parse().ok()?,
        };
        let b_part = &s[npos + 1..];
        let b = if b_part.is_empty() { 0 } else { b_part.trim_start_matches('+').parse().ok()? };
        Some((a, b))
    } else {
        Some((0, s.parse().ok()?))
    }
}

fn parse_selector(cvs: &[Cv]) -> Option<Selector> {
    let source: String = cvs.iter().map(|c| c.to_string()).collect::<String>().trim().to_owned();
    let mut compounds: Vec<Compound> = Vec::new();
    let mut combinators: Vec<Combinator> = Vec::new();
    let mut cur = Compound::default();
    let mut cur_empty = true;
    let mut pending: Option<Combinator> = None;
    let mut pseudo_element = None;
    let mut slotted: Option<Vec<Selector>> = None;
    let mut i = 0;

    let flush = |cur: &mut Compound, cur_empty: &mut bool, compounds: &mut Vec<Compound>| {
        if !*cur_empty {
            compounds.push(std::mem::take(cur));
            *cur_empty = true;
        }
    };

    while i < cvs.len() {
        let c = &cvs[i];
        let starts_compound = !matches!(
            c,
            Cv::T(Token::Whitespace) | Cv::T(Token::Delim('>')) | Cv::T(Token::Delim('+')) | Cv::T(Token::Delim('~'))
        );
        if starts_compound && cur_empty && !compounds.is_empty() {
            combinators.push(pending.take().unwrap_or(Combinator::Descendant));
        }
        if starts_compound && pseudo_element.is_some() {
            // Only pseudo-classes may follow a pseudo-element (e.g. ::before:hover).
            if !matches!(c, Cv::T(Token::Colon)) {
                return None;
            }
        }
        match c {
            Cv::T(Token::Whitespace) => {
                flush(&mut cur, &mut cur_empty, &mut compounds);
                if pending.is_none() && !compounds.is_empty() {
                    pending = Some(Combinator::Descendant);
                }
            }
            Cv::T(Token::Delim(d @ ('>' | '+' | '~'))) => {
                flush(&mut cur, &mut cur_empty, &mut compounds);
                if compounds.is_empty() {
                    return None;
                }
                pending = Some(match d {
                    '>' => Combinator::Child,
                    '+' => Combinator::NextSibling,
                    _ => Combinator::SubsequentSibling,
                });
            }
            Cv::T(Token::Ident(name)) => {
                if !cur_empty {
                    return None;
                }
                cur.tag = Some(name.to_ascii_lowercase());
                cur_empty = false;
            }
            Cv::T(Token::Delim('*')) => {
                cur_empty = false;
            }
            Cv::T(Token::Delim('|')) => {
                // Namespace prefixes: ignore.
            }
            Cv::T(Token::Hash(h)) => {
                cur.id = Some(h.clone());
                cur_empty = false;
            }
            Cv::T(Token::Delim('.')) => {
                i += 1;
                match cvs.get(i) {
                    Some(Cv::T(Token::Ident(c))) => cur.classes.push(c.clone()),
                    _ => return None,
                }
                cur_empty = false;
            }
            Cv::Block('[', inner) => {
                cur.attrs.push(parse_attr_sel(inner)?);
                cur_empty = false;
            }
            Cv::T(Token::Colon) => {
                i += 1;
                let is_element = matches!(cvs.get(i), Some(Cv::T(Token::Colon)));
                if is_element {
                    i += 1;
                }
                match cvs.get(i) {
                    Some(Cv::T(Token::Ident(name))) => {
                        let lname = name.to_ascii_lowercase();
                        let pe = match lname.as_str() {
                            "before" => Some(PseudoElement::Before),
                            "after" => Some(PseudoElement::After),
                            "marker" => Some(PseudoElement::Marker),
                            "placeholder" | "-webkit-input-placeholder" | "-moz-placeholder" => Some(PseudoElement::Placeholder),
                            "selection" | "-moz-selection" => Some(PseudoElement::Selection),
                            "backdrop" => Some(PseudoElement::Backdrop),
                            "first-line" | "first-letter" | "file-selector-button" => Some(PseudoElement::Unsupported),
                            _ if is_element => Some(PseudoElement::Unsupported),
                            _ => None,
                        };
                        if let Some(pe) = pe {
                            pseudo_element = Some(pe);
                        } else {
                            let pc = match lname.as_str() {
                                "first-child" => PseudoClass::FirstChild,
                                "last-child" => PseudoClass::LastChild,
                                "only-child" => PseudoClass::OnlyChild,
                                "first-of-type" => PseudoClass::FirstOfType,
                                "last-of-type" => PseudoClass::LastOfType,
                                "only-of-type" => PseudoClass::OnlyOfType,
                                "link" | "any-link" => PseudoClass::Link,
                                "visited" => PseudoClass::Visited,
                                "hover" => PseudoClass::Hover,
                                "fullscreen" | "-webkit-full-screen" | "-moz-full-screen" | "-webkit-full-screen-ancestor" => PseudoClass::Fullscreen,
                                "active" => PseudoClass::Active,
                                "focus" => PseudoClass::Focus,
                                "focus-visible" | "-moz-focusring" => PseudoClass::FocusVisible,
                                "focus-within" => PseudoClass::FocusWithin,
                                "placeholder-shown" | "-moz-placeholder-shown" => PseudoClass::PlaceholderShown,
                                "read-only" | "-moz-read-only" => PseudoClass::ReadOnly,
                                "read-write" | "-moz-read-write" => PseudoClass::ReadWrite,
                                "required" => PseudoClass::Required,
                                "optional" => PseudoClass::Optional,
                                "valid" => PseudoClass::Valid,
                                "invalid" => PseudoClass::Invalid,
                                "root" => PseudoClass::Root,
                                "empty" => PseudoClass::Empty,
                                "checked" => PseudoClass::Checked,
                                "disabled" => PseudoClass::Disabled,
                                "enabled" => PseudoClass::Enabled,
                                "host" => PseudoClass::Host(None),
                                "popover-open" => PseudoClass::PopoverOpen,
                                "modal" => PseudoClass::Modal,
                                "open" => PseudoClass::Open,
                                _ => PseudoClass::Never,
                            };
                            cur.pseudos.push(pc);
                        }
                        cur_empty = false;
                    }
                    Some(Cv::Func(name, args)) if is_element => {
                        if name.eq_ignore_ascii_case("slotted") {
                            slotted = Some(parse_selector_list(args)?);
                        } else {
                            pseudo_element = Some(PseudoElement::Unsupported);
                        }
                        cur_empty = false;
                    }
                    Some(Cv::Func(name, args)) => {
                        let pc = match name.to_ascii_lowercase().as_str() {
                            "host" => PseudoClass::Host(Some(parse_selector_list(args).unwrap_or_default())),
                            "host-context" => PseudoClass::HostContext(parse_selector_list(args).unwrap_or_default()),
                            "not" => PseudoClass::Not(parse_selector_list(args).unwrap_or_default()),
                            "is" | "matches" | "-webkit-any" | "-moz-any" => {
                                PseudoClass::Is(parse_selector_list(args).unwrap_or_default())
                            }
                            "where" => PseudoClass::Where(parse_selector_list(args).unwrap_or_default()),
                            "nth-child" => parse_nth(args).map(|(a, b)| PseudoClass::NthChild(a, b)).unwrap_or(PseudoClass::Never),
                            "nth-last-child" => parse_nth(args).map(|(a, b)| PseudoClass::NthLastChild(a, b)).unwrap_or(PseudoClass::Never),
                            "nth-of-type" => parse_nth(args).map(|(a, b)| PseudoClass::NthOfType(a, b)).unwrap_or(PseudoClass::Never),
                            "nth-last-of-type" => parse_nth(args).map(|(a, b)| PseudoClass::NthLastOfType(a, b)).unwrap_or(PseudoClass::Never),
                            "state" => args.iter().find_map(|a| a.ident()).map_or(PseudoClass::Never, |i| PseudoClass::State(i.to_owned())),
                            "has" => PseudoClass::Has(parse_relative_list(args)),
                            _ => PseudoClass::Never,
                        };
                        cur.pseudos.push(pc);
                        cur_empty = false;
                    }
                    _ => return None,
                }
            }
            _ => return None,
        }
        i += 1;
    }
    flush(&mut cur, &mut cur_empty, &mut compounds);
    if compounds.is_empty() {
        if pseudo_element.is_some() {
            compounds.push(Compound::default());
        } else {
            return None;
        }
    }
    if combinators.len() + 1 != compounds.len() {
        return None;
    }
    compounds.reverse();
    combinators.reverse();
    let mut spec = (0, 0, 0);
    for c in &compounds {
        let s = spec_of_compound(c);
        spec.0 += s.0;
        spec.1 += s.1;
        spec.2 += s.2;
    }
    if pseudo_element.is_some() {
        spec.2 += 1;
    }
    if let Some(l) = &slotted {
        let m = l.iter().map(|s| s.specificity).max().unwrap_or(0);
        spec.0 += m >> 20;
        spec.1 += (m >> 10) & 0x3ff;
        spec.2 += (m & 0x3ff) + 1;
    }
    let specificity = (spec.0.min(1023) << 20) | (spec.1.min(1023) << 10) | spec.2.min(1023);
    Some(Selector { compounds, combinators, pseudo_element, slotted, specificity, source })
}

fn parse_attr_sel(inner: &[Cv]) -> Option<AttrSel> {
    let toks: Vec<&Cv> = inner.iter().filter(|c| !c.is_ws()).collect();
    let name = match toks.first()? {
        Cv::T(Token::Ident(n)) => n.to_ascii_lowercase(),
        _ => return None,
    };
    if toks.len() == 1 {
        return Some(AttrSel { name, op: AttrOp::Exists, case_insensitive: false });
    }
    let (opch, vi) = match (toks.get(1)?, toks.get(2)) {
        (Cv::T(Token::Delim('=')), _) => ('=', 2),
        (Cv::T(Token::Delim(c)), Some(Cv::T(Token::Delim('=')))) => (*c, 3),
        _ => return None,
    };
    let value = match toks.get(vi)? {
        Cv::T(Token::Ident(v)) | Cv::T(Token::Str(v)) => v.clone(),
        Cv::T(Token::Number(n)) => n.to_string(),
        _ => return None,
    };
    let case_insensitive = matches!(toks.get(vi + 1), Some(Cv::T(Token::Ident(f))) if f.eq_ignore_ascii_case("i"));
    let op = match opch {
        '=' => AttrOp::Eq(value),
        '~' => AttrOp::Includes(value),
        '|' => AttrOp::DashMatch(value),
        '^' => AttrOp::Prefix(value),
        '$' => AttrOp::Suffix(value),
        '*' => AttrOp::Substring(value),
        _ => return None,
    };
    Some(AttrSel { name, op, case_insensitive })
}

// ---------------------------------------------------------------------------
// Media queries
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq)]
pub enum MediaFeature {
    MinWidth(f32),
    MaxWidth(f32),
    MinHeight(f32),
    MaxHeight(f32),
    Orientation(bool), // true = portrait
    PrefersDark(bool),
    Hover(bool),
    PointerFine(bool),
    ReducedMotion(bool),
    Always(bool),
}

/// A media condition (Media Queries 4): features combined with not,
/// and, or.
#[derive(Debug, Clone, PartialEq)]
pub enum MediaCond {
    /// A feature test; range syntax may expand to several (all must hold).
    Features(Vec<MediaFeature>),
    Not(Box<MediaCond>),
    And(Vec<MediaCond>),
    Or(Vec<MediaCond>),
}

#[derive(Debug, Clone, PartialEq)]
pub struct MediaQuery {
    pub negated: bool,
    /// `None` = all / screen.
    pub matches_type: bool,
    /// The same on paper: `None` = all / print.
    pub matches_print: bool,
    /// The condition after the media type (None: no condition).
    pub cond: Option<MediaCond>,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct MediaQueryList(pub Vec<MediaQuery>);

static UI_DARK: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static WEB_DARK: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Set the preferred colour scheme: `ui` for the browser's own pages,
/// `web` for what sites see (`prefers-color-scheme`); privacy settings may
/// keep sites on light.
pub fn set_prefers_dark(ui: bool, web: bool) {
    UI_DARK.store(ui, std::sync::atomic::Ordering::Relaxed);
    WEB_DARK.store(web, std::sync::atomic::Ordering::Relaxed);
}

/// Whether a page at `url` is told the user prefers a dark scheme.
pub fn prefers_dark_for(url: &url::Url) -> bool {
    let a = if url.scheme() == "about" || url.scheme() == "view-source" { &UI_DARK } else { &WEB_DARK };
    a.load(std::sync::atomic::Ordering::Relaxed)
}

#[derive(Debug, Clone, Copy)]
pub struct MediaEnv {
    pub width: f32,
    pub height: f32,
    pub touch: bool,
    pub dark: bool,
    /// On paper rather than on a screen.
    pub print: bool,
}

fn media_len(c: &Cv) -> Option<f32> {
    match c {
        Cv::T(Token::Dimension(v, u)) => Some(match u.as_str() {
            "px" => *v,
            "em" | "rem" => v * 16.0,
            "pt" => v * 4.0 / 3.0,
            "cm" => v * 96.0 / 2.54,
            "mm" => v * 96.0 / 25.4,
            "in" => v * 96.0,
            _ => *v,
        }),
        Cv::T(Token::Number(v)) => Some(*v),
        // calc() and friends: em/rem are the initial font size (16px).
        Cv::Func(..) => {
            let ctx = crate::values::LenCtx { font_size: 16.0, root_font_size: 16.0, vw: 0.0, vh: 0.0 };
            crate::values::parse_len(c, &ctx).filter(|l| l.pct == 0.0).map(|l| l.px).or_else(|| crate::values::parse_number(c, &ctx))
        }
        _ => None,
    }
}

fn parse_feature(inner: &[Cv]) -> Vec<MediaFeature> {
    let toks: Vec<&Cv> = inner.iter().filter(|c| !c.is_ws()).collect();
    // Range syntax: (width >= 600px), (400px <= width <= 700px)
    let has_cmp = toks.iter().any(|c| matches!(c, Cv::T(Token::Delim('<')) | Cv::T(Token::Delim('>'))));
    if has_cmp {
        return parse_range_feature(&toks);
    }
    vec![parse_plain_feature(&toks)]
}

fn parse_plain_feature(toks: &[&Cv]) -> MediaFeature {
    let name = toks.first().and_then(|c| c.ident()).unwrap_or("").to_ascii_lowercase();
    let value = toks.get(2).copied();
    let ident_val = value.and_then(|v| v.ident()).map(|s| s.to_ascii_lowercase());
    match name.as_str() {
        "min-width" => value.and_then(media_len).map(MediaFeature::MinWidth),
        "max-width" => value.and_then(media_len).map(MediaFeature::MaxWidth),
        "min-height" => value.and_then(media_len).map(MediaFeature::MinHeight),
        "max-height" => value.and_then(media_len).map(MediaFeature::MaxHeight),
        "min-device-width" => value.and_then(media_len).map(MediaFeature::MinWidth),
        "max-device-width" => value.and_then(media_len).map(MediaFeature::MaxWidth),
        "orientation" => ident_val.map(|v| MediaFeature::Orientation(v == "portrait")),
        "prefers-color-scheme" => ident_val.map(|v| MediaFeature::PrefersDark(v == "dark")),
        "hover" => Some(MediaFeature::Hover(ident_val.as_deref() != Some("none"))),
        "any-hover" => Some(MediaFeature::Hover(ident_val.as_deref() != Some("none"))),
        "pointer" | "any-pointer" => Some(MediaFeature::PointerFine(ident_val.as_deref() == Some("fine"))),
        "prefers-reduced-motion" => Some(MediaFeature::ReducedMotion(ident_val.as_deref() == Some("reduce"))),
        "min-resolution" | "-webkit-min-device-pixel-ratio" | "min--moz-device-pixel-ratio" => {
            Some(MediaFeature::Always(false))
        }
        "color" | "monochrome" | "grid" => Some(MediaFeature::Always(name == "color")),
        // Preferences we do not have: only "none"/"no-preference" match.
        "prefers-contrast" | "prefers-reduced-transparency" | "prefers-reduced-data" => {
            Some(MediaFeature::Always(ident_val.as_deref().map_or(false, |v| v == "no-preference")))
        }
        "forced-colors" | "inverted-colors" => Some(MediaFeature::Always(ident_val.as_deref().map_or(false, |v| v == "none"))),
        "display-mode" => Some(MediaFeature::Always(ident_val.as_deref() == Some("browser"))),
        "scripting" => Some(MediaFeature::Always(ident_val.as_deref() != Some("none"))),
        "update" => Some(MediaFeature::Always(ident_val.as_deref() != Some("none"))),
        "color-gamut" => Some(MediaFeature::Always(ident_val.as_deref() == Some("srgb"))),
        "dynamic-range" | "video-dynamic-range" => Some(MediaFeature::Always(ident_val.as_deref() == Some("standard"))),
        _ => Some(MediaFeature::Always(false)),
    }
    .unwrap_or(MediaFeature::Always(false))
}

fn parse_range_feature(toks: &[&Cv]) -> Vec<MediaFeature> {
    // Supports `(width op len)` and `(len op width)`; two-sided ranges are
    // reduced to their first comparison combined with the second.
    let mut name = None;
    let mut parts: Vec<(bool, bool, f32)> = Vec::new(); // (is_less, inclusive, value) relative to feature
    let mut i = 0;
    let mut last_len: Option<f32> = None;
    while i < toks.len() {
        if let Some(id) = toks[i].ident() {
            name = Some(id.to_ascii_lowercase());
            i += 1;
            continue;
        }
        if let Some(l) = media_len(toks[i]) {
            last_len = Some(l);
            i += 1;
            continue;
        }
        if let Cv::T(Token::Delim(op @ ('<' | '>'))) = toks[i] {
            let inclusive = matches!(toks.get(i + 1), Some(Cv::T(Token::Delim('='))));
            let skip = if inclusive { 2 } else { 1 };
            if name.is_some() {
                // feature op value
                if let Some(v) = toks.get(i + skip).and_then(|c| media_len(c)) {
                    parts.push((*op == '<', inclusive, v));
                }
            } else if let Some(v) = last_len {
                // value op feature  => feature (reverse op) value
                parts.push((*op == '>', inclusive, v));
            }
            i += skip;
            continue;
        }
        i += 1;
    }
    let is_width = name.as_deref() != Some("height");
    let feats: Vec<MediaFeature> = parts
        .into_iter()
        .map(|(less, incl, v)| {
            let v = if incl { v } else if less { v - 0.01 } else { v + 0.01 };
            match (is_width, less) {
                (true, true) => MediaFeature::MaxWidth(v),
                (true, false) => MediaFeature::MinWidth(v),
                (false, true) => MediaFeature::MaxHeight(v),
                (false, false) => MediaFeature::MinHeight(v),
            }
        })
        .collect();
    if feats.is_empty() {
        vec![MediaFeature::Always(false)]
    } else {
        feats
    }
}

/// Parse a condition: `not <in-parens>`, or in-parens joined by `and`
/// or `or`. Each in-parens is a nested condition or a feature.
fn parse_media_cond(toks: &[&Cv]) -> Option<MediaCond> {
    let in_parens = |c: &Cv| -> Option<MediaCond> {
        match c {
            Cv::Block('(', inner) => {
                let inner: Vec<&Cv> = inner.iter().filter(|c| !c.is_ws()).collect();
                let nested = inner.iter().any(|c| matches!(c, Cv::Block('(', _)))
                    || inner.first().and_then(|c| c.ident()).map_or(false, |i| i.eq_ignore_ascii_case("not"));
                if nested {
                    parse_media_cond(&inner)
                } else {
                    let owned: Vec<Cv> = inner.into_iter().cloned().collect();
                    Some(MediaCond::Features(parse_feature(&owned)))
                }
            }
            // Unknown general-enclosed syntax is false.
            _ => Some(MediaCond::Features(vec![MediaFeature::Always(false)])),
        }
    };
    let first = toks.first()?;
    if first.ident().map_or(false, |i| i.eq_ignore_ascii_case("not")) {
        return Some(MediaCond::Not(Box::new(in_parens(toks.get(1)?)?)));
    }
    let mut parts = vec![in_parens(first)?];
    let mut op: Option<bool> = None; // Some(true) = and, Some(false) = or
    let mut i = 1;
    while i + 1 < toks.len() {
        let kw = toks[i].ident().map(|s| s.to_ascii_lowercase());
        let is_and = match kw.as_deref() {
            Some("and") => true,
            Some("or") => false,
            _ => return None,
        };
        if op.map_or(false, |o| o != is_and) {
            return None; // mixing and/or without parens is invalid
        }
        op = Some(is_and);
        parts.push(in_parens(toks[i + 1])?);
        i += 2;
    }
    Some(match op {
        None => parts.pop().unwrap(),
        Some(true) => MediaCond::And(parts),
        Some(false) => MediaCond::Or(parts),
    })
}

pub fn parse_media_query_list(cvs: &[Cv]) -> MediaQueryList {
    let mut list = Vec::new();
    for part in cvs.split(|c| matches!(c, Cv::T(Token::Comma))) {
        let toks: Vec<&Cv> = part.iter().filter(|c| !c.is_ws()).collect();
        if toks.is_empty() {
            continue;
        }
        let mut q = MediaQuery { negated: false, matches_type: true, matches_print: true, cond: None };
        // [not|only]? type [and condition]?  |  condition
        let mut i = 0;
        let lead = toks[0].ident().map(|s| s.to_ascii_lowercase());
        let typed = match lead.as_deref() {
            Some("not") | Some("only") => toks.get(1).and_then(|c| c.ident()).is_some(),
            Some(_) => true,
            None => false,
        };
        if typed {
            if matches!(lead.as_deref(), Some("not") | Some("only")) {
                q.negated = lead.as_deref() == Some("not");
                i += 1;
            }
            let ty = toks[i].ident().unwrap_or("").to_ascii_lowercase();
            q.matches_type = matches!(ty.as_str(), "all" | "screen");
            q.matches_print = matches!(ty.as_str(), "all" | "print");
            i += 1;
            if toks.get(i).and_then(|c| c.ident()).map_or(false, |k| k.eq_ignore_ascii_case("and")) {
                i += 1;
            }
        }
        if i < toks.len() {
            match parse_media_cond(&toks[i..]) {
                Some(c) => q.cond = Some(c),
                // An invalid query never matches ("not all").
                None => {
                    q.negated = false;
                    q.matches_type = false;
                    q.matches_print = false;
                }
            }
        }
        list.push(q);
    }
    MediaQueryList(list)
}

impl MediaCond {
    fn eval(&self, env: &MediaEnv) -> bool {
        match self {
            MediaCond::Features(fs) => fs.iter().all(|f| match *f {
                MediaFeature::MinWidth(v) => env.width >= v,
                MediaFeature::MaxWidth(v) => env.width <= v,
                MediaFeature::MinHeight(v) => env.height >= v,
                MediaFeature::MaxHeight(v) => env.height <= v,
                MediaFeature::Orientation(p) => (env.height >= env.width) == p,
                MediaFeature::PrefersDark(d) => env.dark == d,
                MediaFeature::Hover(h) => h != env.touch,
                MediaFeature::PointerFine(f) => f != env.touch,
                MediaFeature::ReducedMotion(r) => !r,
                MediaFeature::Always(b) => b,
            }),
            MediaCond::Not(c) => !c.eval(env),
            MediaCond::And(cs) => cs.iter().all(|c| c.eval(env)),
            MediaCond::Or(cs) => cs.iter().any(|c| c.eval(env)),
        }
    }
}

impl MediaQueryList {
    pub fn matches(&self, env: &MediaEnv) -> bool {
        if self.0.is_empty() {
            return true;
        }
        self.0.iter().any(|q| {
            let m = if env.print { q.matches_print } else { q.matches_type } && q.cond.as_ref().map_or(true, |c| c.eval(env));
            m != q.negated
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nested_conditions_and_layers() {
        let s = parse_stylesheet("@layer a, b; @import 'x.css' layer(a) print; .a { x: y; @media print { x: z; .b & { x: w } } @layer c { x: v } }");
        assert_eq!(s.layers, ["a", "b", "c"]);
        assert_eq!((s.first_layers, s.imports[0].layer, s.imports[0].media.len()), (2, Some(0), 1));
        let r: Vec<_> = s.rules.iter().map(|r| (r.selectors[0].source.trim().to_owned(), r.media.len(), r.layer)).collect();
        assert_eq!(r, [(".a".to_owned(), 0, None), (".a".to_owned(), 1, None), (".b .a".to_owned(), 1, None), (".a".to_owned(), 0, Some(2))]);
    }

    #[test]
    fn media_without_space() {
        let env = MediaEnv { width: 1000.0, height: 800.0, touch: false, dark: false, print: false };
        let s = parse_stylesheet("@media(min-width:640px){.a .b{float:right;width:22em}}.c{x:y}");
        assert_eq!(s.rules.len(), 2, "{:?}", s.rules);
        assert!(s.rules[0].media.iter().all(|m| m.matches(&env)));
        let s = parse_stylesheet("@media screen and (max-width:639px){.a{float:none}}");
        assert!(!s.rules[0].media.iter().all(|m| m.matches(&env)));
    }

    #[test]
    fn media_conditions() {
        let env = MediaEnv { width: 1000.0, height: 800.0, touch: false, dark: false, print: false };
        let q = |src: &str| {
            let s = parse_stylesheet(&format!("@media {src} {{ p {{ color: red }} }}"));
            s.rules.first().map_or(false, |r| r.media.iter().all(|m| m.matches(&env)))
        };
        assert!(q("(not (prefers-color-scheme: dark)) and (not (prefers-contrast: more))"));
        assert!(!q("(prefers-color-scheme: dark) and (not (prefers-contrast: more))"));
        assert!(!q("(not (prefers-color-scheme: dark)) and (prefers-contrast: more)"));
        assert!(q("(max-width: 500px) or (min-width: 900px)"));
        assert!(!q("not all and (min-width: 900px)"));
        assert!(q("screen and (min-width: 900px)"));
        assert!(!q("print"));
        assert!(q("not print"));
        let paper = |s: &str| parse_media_query_list(&parse_component_values(s)).matches(&MediaEnv { print: true, ..env });
        assert!(paper("print") && paper("all") && paper("print and (min-width: 500px)") && !paper("screen") && !paper("not print"));
        assert!(!q("(max-width: 500px) and (min-width: 900px) or (color)"));
    }

    #[test]
    fn basic_sheet() {
        let s = parse_stylesheet("a.x > b#y, p { color: red !important; margin: 0 auto } @media (max-width: 600px) { p { color: blue } } @import url(foo.css);");
        assert_eq!(s.rules.len(), 2);
        assert_eq!(s.rules[0].selectors.len(), 2);
        assert!(s.rules[0].declarations[0].important);
        assert_eq!(s.rules[0].declarations[1].name, "margin");
        let env = MediaEnv { width: 500.0, height: 800.0, touch: false, dark: false, print: false };
        assert!(s.rules[1].media[0].matches(&env));
        let env2 = MediaEnv { width: 900.0, ..env };
        assert!(!s.rules[1].media[0].matches(&env2));
        assert_eq!(s.imports.len(), 1);
    }

    #[test]
    fn selector_parse() {
        let cv = parse_component_values("div.a > p:nth-child(2n+1)::before");
        let s = parse_selector_list(&cv).unwrap();
        assert_eq!(s[0].compounds.len(), 2);
        assert_eq!(s[0].combinators, vec![Combinator::Child]);
        assert_eq!(s[0].pseudo_element, Some(PseudoElement::Before));
        assert_eq!(s[0].compounds[0].pseudos, vec![PseudoClass::NthChild(2, 1)]);
    }

    #[test]
    fn nesting() {
        let s = parse_stylesheet(".a { color: red; &:hover { color: blue } .b { color: green } }");
        assert_eq!(s.rules.len(), 3);
        assert_eq!(s.rules[2].selectors[0].compounds.len(), 2);
    }

    #[test]
    fn range_media() {
        let s = parse_stylesheet("@media (width >= 600px) { p { color: blue } }");
        let env = MediaEnv { width: 700.0, height: 800.0, touch: false, dark: false, print: false };
        assert!(s.rules[0].media[0].matches(&env));
        assert!(!s.rules[0].media[0].matches(&MediaEnv { width: 500.0, ..env }));
    }
}
