// SPDX-License-Identifier: AGPL-3.0-or-later
//! Forgiving HTML tokenizer and tree builder.
//!
//! This implements the parts of the WHATWG parsing algorithm that matter for
//! real pages: implied `html`/`head`/`body`, void elements, raw-text
//! elements, character references, and the common implicit end tag rules
//! (`p`, `li`, `dd`/`dt`, `option`, table parts, headings).

use crate::dom::{Attr, Document, ElementData, NodeData, NodeId};

#[derive(Debug, Clone, PartialEq)]
pub enum Token {
    Doctype(String),
    StartTag { name: String, attrs: Vec<Attr>, self_closing: bool },
    EndTag { name: String },
    Text(String),
    Comment(String),
}

pub const VOID_ELEMENTS: &[&str] = &[
    "area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "param", "source",
    "track", "wbr", "keygen",
];

const RAW_TEXT: &[&str] = &["script", "style", "xmp", "iframe", "noembed", "noframes"];
const RCDATA: &[&str] = &["textarea", "title"];

const HEAD_ELEMENTS: &[&str] =
    &["base", "basefont", "bgsound", "link", "meta", "noframes", "script", "style", "template", "title"];

/// Start tags that close an open `<p>`.
const CLOSES_P: &[&str] = &[
    "address", "article", "aside", "blockquote", "center", "details", "dialog", "dir", "div", "dl",
    "fieldset", "figcaption", "figure", "footer", "form", "h1", "h2", "h3", "h4", "h5", "h6",
    "header", "hgroup", "hr", "main", "menu", "nav", "ol", "p", "pre", "section", "summary",
    "table", "ul", "li", "dd", "dt", "listing", "plaintext", "search",
];

// ---------------------------------------------------------------------------
// Tokenizer
// ---------------------------------------------------------------------------

pub struct Tokenizer<'a> {
    src: &'a str,
    pos: usize,
    /// When set, we are inside a raw text / RCDATA element with this name.
    raw: Option<(String, bool)>,
}

impl<'a> Tokenizer<'a> {
    pub fn new(src: &'a str) -> Self {
        Tokenizer { src, pos: 0, raw: None }
    }

    fn rest(&self) -> &'a str {
        &self.src[self.pos..]
    }

    fn starts_with_ci(&self, s: &str) -> bool {
        let r = self.rest().as_bytes();
        r.len() >= s.len() && r[..s.len()].eq_ignore_ascii_case(s.as_bytes())
    }

    pub fn next_token(&mut self) -> Option<Token> {
        if self.pos >= self.src.len() {
            return None;
        }
        if let Some((name, rcdata)) = self.raw.take() {
            return Some(self.raw_text(&name, rcdata));
        }
        let rest = self.rest();
        if rest.starts_with('<') {
            if let Some(t) = self.markup() {
                return Some(t);
            }
            // Not a tag: emit '<' as text.
            self.pos += 1;
            return Some(Token::Text("<".into()));
        }
        let end = rest.find('<').unwrap_or(rest.len());
        let text = &rest[..end];
        self.pos += end;
        Some(Token::Text(decode_entities(text, false)))
    }

    fn raw_text(&mut self, name: &str, rcdata: bool) -> Token {
        let rest = self.rest();
        let bytes = rest.as_bytes();
        let close = format!("</{name}");
        let mut i = 0;
        let end = loop {
            match rest[i..].find("</") {
                Some(off) => {
                    let at = i + off;
                    let cand = &bytes[at..];
                    if cand.len() >= close.len()
                        && cand[..close.len()].eq_ignore_ascii_case(close.as_bytes())
                        && cand
                            .get(close.len())
                            .map_or(true, |c| c.is_ascii_whitespace() || *c == b'>' || *c == b'/')
                    {
                        break at;
                    }
                    i = at + 2;
                }
                None => break rest.len(),
            }
        };
        let text = &rest[..end];
        self.pos += end;
        if rcdata {
            Token::Text(decode_entities(text, false))
        } else {
            Token::Text(text.to_owned())
        }
    }

    fn markup(&mut self) -> Option<Token> {
        let rest = self.rest();
        if rest.starts_with("<!--") {
            let body = &rest[4..];
            let (content, consumed) = match body.find("-->") {
                Some(e) => (&body[..e], 4 + e + 3),
                None => (body, rest.len()),
            };
            self.pos += consumed;
            return Some(Token::Comment(content.to_owned()));
        }
        if self.starts_with_ci("<!doctype") {
            let end = rest.find('>').map(|e| e + 1).unwrap_or(rest.len());
            let inner = rest[9..end.saturating_sub(1).max(9)].trim().to_owned();
            self.pos += end;
            return Some(Token::Doctype(inner));
        }
        if rest.starts_with("<![CDATA[") {
            let body = &rest[9..];
            let (content, consumed) = match body.find("]]>") {
                Some(e) => (&body[..e], 9 + e + 3),
                None => (body, rest.len()),
            };
            self.pos += consumed;
            return Some(Token::Text(content.to_owned()));
        }
        if rest.starts_with("<!") || rest.starts_with("<?") {
            // Bogus comment.
            let end = rest.find('>').map(|e| e + 1).unwrap_or(rest.len());
            // `<?x>` keeps its question mark (HTML §13.2.5.6).
            let from = if rest.starts_with("<?") { 1 } else { 2 };
            let c = rest[from..end.saturating_sub(1).max(from)].to_owned();
            self.pos += end;
            return Some(Token::Comment(c));
        }
        let b = rest.as_bytes();
        if rest.starts_with("</") {
            if b.len() > 2 && b[2].is_ascii_alphabetic() {
                let end = rest.find('>').map(|e| e + 1).unwrap_or(rest.len());
                let inner = &rest[2..end.saturating_sub(1).max(2)];
                let name: String = inner
                    .chars()
                    .take_while(|c| !c.is_ascii_whitespace() && *c != '/')
                    .collect::<String>()
                    .to_ascii_lowercase();
                self.pos += end;
                return Some(Token::EndTag { name });
            }
            if b.len() > 2 && b[2] == b'>' {
                self.pos += 3;
                return Some(Token::Comment(String::new()));
            }
            // `</` followed by junk is a bogus comment.
            let end = rest.find('>').map(|e| e + 1).unwrap_or(rest.len());
            self.pos += end;
            return Some(Token::Comment(String::new()));
        }
        if b.len() > 1 && b[1].is_ascii_alphabetic() {
            return Some(self.start_tag());
        }
        None
    }

    fn start_tag(&mut self) -> Token {
        let bytes = self.src.as_bytes();
        let mut i = self.pos + 1;
        let name_start = i;
        while i < bytes.len() && !bytes[i].is_ascii_whitespace() && bytes[i] != b'>' && bytes[i] != b'/' {
            i += 1;
        }
        let name = self.src[name_start..i].to_ascii_lowercase();
        let mut attrs: Vec<Attr> = Vec::new();
        let mut self_closing = false;
        loop {
            while i < bytes.len() && (bytes[i].is_ascii_whitespace() || (bytes[i] == b'/' && bytes.get(i + 1) != Some(&b'>'))) {
                i += 1;
            }
            if i >= bytes.len() {
                break;
            }
            if bytes[i] == b'>' {
                i += 1;
                break;
            }
            if bytes[i] == b'/' && bytes.get(i + 1) == Some(&b'>') {
                self_closing = true;
                i += 2;
                break;
            }
            // Attribute name.
            let an_start = i;
            i += 1; // first char may be anything (even '=')
            while i < bytes.len()
                && !bytes[i].is_ascii_whitespace()
                && bytes[i] != b'='
                && bytes[i] != b'>'
                && bytes[i] != b'/'
            {
                i += 1;
            }
            let aname = self.src[an_start..i].to_ascii_lowercase();
            while i < bytes.len() && bytes[i].is_ascii_whitespace() {
                i += 1;
            }
            let mut value = String::new();
            if i < bytes.len() && bytes[i] == b'=' {
                i += 1;
                while i < bytes.len() && bytes[i].is_ascii_whitespace() {
                    i += 1;
                }
                if i < bytes.len() && (bytes[i] == b'"' || bytes[i] == b'\'') {
                    let q = bytes[i];
                    i += 1;
                    let vs = i;
                    while i < bytes.len() && bytes[i] != q {
                        i += 1;
                    }
                    value = decode_entities(&self.src[vs..i], true);
                    if i < bytes.len() {
                        i += 1;
                    }
                } else {
                    let vs = i;
                    while i < bytes.len() && !bytes[i].is_ascii_whitespace() && bytes[i] != b'>' {
                        i += 1;
                    }
                    value = decode_entities(&self.src[vs..i], true);
                }
            }
            if !attrs.iter().any(|a| a.name == aname) {
                attrs.push(Attr { name: aname, value });
            }
        }
        self.pos = i.min(self.src.len());
        if RAW_TEXT.contains(&name.as_str()) {
            self.raw = Some((name.clone(), false));
        } else if RCDATA.contains(&name.as_str()) {
            self.raw = Some((name.clone(), true));
        }
        Token::StartTag { name, attrs, self_closing }
    }
}

// ---------------------------------------------------------------------------
// Character references
// ---------------------------------------------------------------------------

const ENTITIES: &[(&str, &str)] = &[
    ("amp", "&"), ("lt", "<"), ("gt", ">"), ("quot", "\""), ("apos", "'"), ("nbsp", "\u{a0}"),
    ("copy", "©"), ("reg", "®"), ("trade", "™"), ("hellip", "…"), ("mdash", "—"), ("ndash", "–"),
    ("lsquo", "‘"), ("rsquo", "’"), ("ldquo", "“"), ("rdquo", "”"), ("sbquo", "‚"), ("bdquo", "„"),
    ("laquo", "«"), ("raquo", "»"), ("lsaquo", "‹"), ("rsaquo", "›"), ("bull", "•"), ("middot", "·"),
    ("deg", "°"), ("plusmn", "±"), ("times", "×"), ("divide", "÷"), ("minus", "−"), ("para", "¶"),
    ("sect", "§"), ("cent", "¢"), ("pound", "£"), ("euro", "€"), ("yen", "¥"), ("curren", "¤"),
    ("iexcl", "¡"), ("iquest", "¿"), ("shy", "\u{ad}"), ("ensp", "\u{2002}"), ("emsp", "\u{2003}"),
    ("thinsp", "\u{2009}"), ("zwnj", "\u{200c}"), ("zwj", "\u{200d}"), ("lrm", "\u{200e}"),
    ("rlm", "\u{200f}"), ("larr", "←"), ("rarr", "→"), ("uarr", "↑"), ("darr", "↓"), ("harr", "↔"),
    ("lArr", "⇐"), ("rArr", "⇒"), ("hArr", "⇔"), ("dagger", "†"), ("Dagger", "‡"), ("permil", "‰"),
    ("prime", "′"), ("Prime", "″"), ("frac12", "½"), ("frac14", "¼"), ("frac34", "¾"), ("sup1", "¹"),
    ("sup2", "²"), ("sup3", "³"), ("micro", "µ"), ("ordf", "ª"), ("ordm", "º"), ("not", "¬"),
    ("macr", "¯"), ("acute", "´"), ("cedil", "¸"), ("uml", "¨"), ("brvbar", "¦"), ("infin", "∞"),
    ("ne", "≠"), ("le", "≤"), ("ge", "≥"), ("asymp", "≈"), ("equiv", "≡"), ("sum", "∑"),
    ("prod", "∏"), ("radic", "√"), ("part", "∂"), ("nabla", "∇"), ("isin", "∈"), ("forall", "∀"),
    ("exist", "∃"), ("empty", "∅"), ("and", "∧"), ("or", "∨"), ("cap", "∩"), ("cup", "∪"),
    ("int", "∫"), ("there4", "∴"), ("sim", "∼"), ("sub", "⊂"), ("sup", "⊃"), ("loz", "◊"),
    ("spades", "♠"), ("clubs", "♣"), ("hearts", "♥"), ("diams", "♦"), ("check", "✓"),
    ("star", "☆"), ("starf", "★"), ("Alpha", "Α"), ("Beta", "Β"), ("Gamma", "Γ"), ("Delta", "Δ"),
    ("Theta", "Θ"), ("Lambda", "Λ"), ("Pi", "Π"), ("Sigma", "Σ"), ("Phi", "Φ"), ("Psi", "Ψ"),
    ("Omega", "Ω"), ("alpha", "α"), ("beta", "β"), ("gamma", "γ"), ("delta", "δ"),
    ("epsilon", "ε"), ("zeta", "ζ"), ("eta", "η"), ("theta", "θ"), ("iota", "ι"), ("kappa", "κ"),
    ("lambda", "λ"), ("mu", "μ"), ("nu", "ν"), ("xi", "ξ"), ("omicron", "ο"), ("pi", "π"),
    ("rho", "ρ"), ("sigma", "σ"), ("tau", "τ"), ("upsilon", "υ"), ("phi", "φ"), ("chi", "χ"),
    ("psi", "ψ"), ("omega", "ω"), ("Agrave", "À"), ("Aacute", "Á"), ("Acirc", "Â"),
    ("Atilde", "Ã"), ("Auml", "Ä"), ("Aring", "Å"), ("AElig", "Æ"), ("Ccedil", "Ç"),
    ("Egrave", "È"), ("Eacute", "É"), ("Ecirc", "Ê"), ("Euml", "Ë"), ("Igrave", "Ì"),
    ("Iacute", "Í"), ("Icirc", "Î"), ("Iuml", "Ï"), ("Ntilde", "Ñ"), ("Ograve", "Ò"),
    ("Oacute", "Ó"), ("Ocirc", "Ô"), ("Otilde", "Õ"), ("Ouml", "Ö"), ("Oslash", "Ø"),
    ("Ugrave", "Ù"), ("Uacute", "Ú"), ("Ucirc", "Û"), ("Uuml", "Ü"), ("Yacute", "Ý"),
    ("szlig", "ß"), ("agrave", "à"), ("aacute", "á"), ("acirc", "â"), ("atilde", "ã"),
    ("auml", "ä"), ("aring", "å"), ("aelig", "æ"), ("ccedil", "ç"), ("egrave", "è"),
    ("eacute", "é"), ("ecirc", "ê"), ("euml", "ë"), ("igrave", "ì"), ("iacute", "í"),
    ("icirc", "î"), ("iuml", "ï"), ("ntilde", "ñ"), ("ograve", "ò"), ("oacute", "ó"),
    ("ocirc", "ô"), ("otilde", "õ"), ("ouml", "ö"), ("oslash", "ø"), ("ugrave", "ù"),
    ("uacute", "ú"), ("ucirc", "û"), ("uuml", "ü"), ("yacute", "ý"), ("yuml", "ÿ"),
    ("OElig", "Œ"), ("oelig", "œ"), ("Scaron", "Š"), ("scaron", "š"), ("Yuml", "Ÿ"),
    ("fnof", "ƒ"), ("circ", "ˆ"), ("tilde", "˜"), ("eth", "ð"), ("ETH", "Ð"), ("thorn", "þ"),
    ("THORN", "Þ"), ("NewLine", "\n"), ("Tab", "\t"), ("colon", ":"), ("comma", ","),
    ("period", "."), ("excl", "!"), ("quest", "?"), ("num", "#"), ("dollar", "$"),
    ("percnt", "%"), ("lpar", "("), ("rpar", ")"), ("ast", "*"), ("plus", "+"), ("sol", "/"),
    ("semi", ";"), ("equals", "="), ("lsqb", "["), ("rsqb", "]"), ("lowbar", "_"),
    ("lcub", "{"), ("rcub", "}"), ("verbar", "|"), ("grave", "`"), ("Hat", "^"), ("bsol", "\\"),
];

/// Entities that are recognised even without a trailing `;` (legacy).
const LEGACY_NO_SEMI: &[&str] = &["amp", "lt", "gt", "quot", "nbsp", "copy", "reg"];

fn lookup_entity(name: &str) -> Option<&'static str> {
    ENTITIES.iter().find(|(n, _)| *n == name).map(|(_, v)| *v)
}

fn numeric_char(n: u32) -> char {
    // Windows-1252 remapping for C1 range, per spec.
    const C1: [u32; 32] = [
        0x20AC, 0x81, 0x201A, 0x0192, 0x201E, 0x2026, 0x2020, 0x2021, 0x02C6, 0x2030, 0x0160,
        0x2039, 0x0152, 0x8D, 0x017D, 0x8F, 0x90, 0x2018, 0x2019, 0x201C, 0x201D, 0x2022, 0x2013,
        0x2014, 0x02DC, 0x2122, 0x0161, 0x203A, 0x0153, 0x9D, 0x017E, 0x0178,
    ];
    let n = if (0x80..0xA0).contains(&n) { C1[(n - 0x80) as usize] } else { n };
    if n == 0 {
        return '\u{FFFD}';
    }
    char::from_u32(n).unwrap_or('\u{FFFD}')
}

pub fn decode_entities(s: &str, in_attr: bool) -> String {
    if !s.contains('&') {
        return s.to_owned();
    }
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(amp) = rest.find('&') {
        out.push_str(&rest[..amp]);
        rest = &rest[amp..];
        let b = rest.as_bytes();
        if b.len() > 2 && b[1] == b'#' {
            let (hex, start) = if b[2] == b'x' || b[2] == b'X' { (true, 3) } else { (false, 2) };
            let mut end = start;
            while end < b.len() && (if hex { b[end].is_ascii_hexdigit() } else { b[end].is_ascii_digit() }) {
                end += 1;
            }
            if end > start {
                let digits = &rest[start..end.min(start + 8)];
                let n = u32::from_str_radix(digits, if hex { 16 } else { 10 }).unwrap_or(0xFFFD);
                out.push(numeric_char(n));
                if end < b.len() && b[end] == b';' {
                    end += 1;
                }
                rest = &rest[end..];
                continue;
            }
        } else {
            let mut end = 1;
            while end < b.len() && b[end].is_ascii_alphanumeric() && end < 40 {
                end += 1;
            }
            let name = &rest[1..end];
            if end < b.len() && b[end] == b';' {
                if let Some(v) = lookup_entity(name) {
                    out.push_str(v);
                    rest = &rest[end + 1..];
                    continue;
                }
            } else {
                // Legacy: longest prefix match without semicolon.
                let next_is_alnum_or_eq = |len: usize| {
                    b.get(1 + len).map_or(false, |c| c.is_ascii_alphanumeric() || *c == b'=')
                };
                if let Some(l) = LEGACY_NO_SEMI
                    .iter()
                    .find(|l| name.starts_with(**l))
                    .filter(|l| !(in_attr && next_is_alnum_or_eq(l.len())))
                {
                    out.push_str(lookup_entity(l).unwrap());
                    rest = &rest[1 + l.len()..];
                    continue;
                }
            }
        }
        out.push('&');
        rest = &rest[1..];
    }
    out.push_str(rest);
    out
}

// ---------------------------------------------------------------------------
// Tree builder
// ---------------------------------------------------------------------------

struct Builder {
    doc: Document,
    stack: Vec<NodeId>,
    html: Option<NodeId>,
    head: Option<NodeId>,
    body: Option<NodeId>,
    in_head_done: bool,
}

impl Builder {
    fn current(&self) -> NodeId {
        *self.stack.last().unwrap_or(&NodeId::ROOT)
    }

    fn current_name(&self) -> &str {
        self.doc.tag_name(self.current()).unwrap_or("")
    }

    fn ensure_html(&mut self) -> NodeId {
        if let Some(h) = self.html {
            return h;
        }
        let h = self.doc.create(NodeData::Element(ElementData::new("html".into(), vec![])));
        self.doc.append(NodeId::ROOT, h);
        self.html = Some(h);
        self.stack = vec![h];
        h
    }

    fn ensure_head(&mut self) -> NodeId {
        if let Some(h) = self.head {
            return h;
        }
        let html = self.ensure_html();
        let h = self.doc.create(NodeData::Element(ElementData::new("head".into(), vec![])));
        self.doc.append(html, h);
        self.head = Some(h);
        h
    }

    fn ensure_body(&mut self) -> NodeId {
        if let Some(b) = self.body {
            return b;
        }
        self.ensure_head();
        let html = self.ensure_html();
        let b = self.doc.create(NodeData::Element(ElementData::new("body".into(), vec![])));
        self.doc.append(html, b);
        self.body = Some(b);
        self.in_head_done = true;
        self.stack = vec![html, b];
        b
    }

    fn has_in_scope(&self, name: &str, boundaries: &[&str]) -> Option<usize> {
        for (i, &n) in self.stack.iter().enumerate().rev() {
            let t = self.doc.tag_name(n).unwrap_or("");
            if t == name {
                return Some(i);
            }
            if boundaries.contains(&t) {
                return None;
            }
        }
        None
    }

    fn close_to(&mut self, idx: usize) {
        self.stack.truncate(idx.max(1));
    }

    fn close_if_open(&mut self, name: &str, boundaries: &[&str]) {
        if let Some(i) = self.has_in_scope(name, boundaries) {
            self.close_to(i);
        }
    }

    fn insert_element(&mut self, name: String, attrs: Vec<Attr>, void: bool) {
        let el = self.doc.create(NodeData::Element(ElementData::new(name, attrs)));
        let parent = self.current();
        self.doc.append(parent, el);
        if !void {
            self.stack.push(el);
        }
    }

    fn start_tag(&mut self, name: String, attrs: Vec<Attr>, self_closing: bool) {
        let void = VOID_ELEMENTS.contains(&name.as_str());
        match name.as_str() {
            "html" => {
                let h = self.ensure_html();
                if let NodeData::Element(e) = &mut self.doc.node_mut(h).data {
                    for a in attrs {
                        if e.attr(&a.name).is_none() {
                            e.attrs.push(a);
                        }
                    }
                    e.refresh_cache();
                }
                return;
            }
            "head" => {
                if self.head.is_none() {
                    let h = self.ensure_head();
                    if let NodeData::Element(e) = &mut self.doc.node_mut(h).data {
                        e.attrs = attrs;
                        e.refresh_cache();
                    }
                }
                return;
            }
            "body" => {
                let existed = self.body.is_some();
                let b = self.ensure_body();
                if let NodeData::Element(e) = &mut self.doc.node_mut(b).data {
                    for a in attrs {
                        if e.attr(&a.name).is_none() {
                            e.attrs.push(a);
                        }
                    }
                    e.refresh_cache();
                }
                let _ = existed;
                return;
            }
            _ => {}
        }

        if !self.in_head_done && HEAD_ELEMENTS.contains(&name.as_str()) {
            let head = self.ensure_head();
            let el = self.doc.create(NodeData::Element(ElementData::new(name, attrs)));
            self.doc.append(head, el);
            if !void {
                // Raw text content will follow; push so it lands inside.
                self.stack.push(el);
            }
            return;
        }

        self.ensure_body();

        const BUTTON_SCOPE: &[&str] = &[
            "applet", "caption", "html", "table", "td", "th", "marquee", "object", "template",
            "button",
        ];
        const LIST_SCOPE: &[&str] = &["ul", "ol", "html", "table", "td", "th"];
        const TABLE_SCOPE: &[&str] = &["html", "table", "template"];

        if CLOSES_P.contains(&name.as_str()) {
            self.close_if_open("p", BUTTON_SCOPE);
        }
        match name.as_str() {
            "li" => self.close_if_open("li", LIST_SCOPE),
            "dd" | "dt" => {
                self.close_if_open("dd", &["dl", "html", "table"]);
                self.close_if_open("dt", &["dl", "html", "table"]);
            }
            "option" => {
                if self.current_name() == "option" {
                    self.stack.pop();
                }
            }
            "optgroup" => {
                if self.current_name() == "option" {
                    self.stack.pop();
                }
                if self.current_name() == "optgroup" {
                    self.stack.pop();
                }
            }
            "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
                if matches!(self.current_name(), "h1" | "h2" | "h3" | "h4" | "h5" | "h6") {
                    self.stack.pop();
                }
            }
            "a" => self.close_if_open("a", BUTTON_SCOPE),
            "tr" => {
                self.close_if_open("td", TABLE_SCOPE);
                self.close_if_open("th", TABLE_SCOPE);
                self.close_if_open("tr", TABLE_SCOPE);
            }
            "td" | "th" => {
                self.close_if_open("td", &["tr", "table", "html"]);
                self.close_if_open("th", &["tr", "table", "html"]);
                if self.has_in_scope("tr", TABLE_SCOPE).is_none() {
                    self.insert_element("tr".into(), vec![], false);
                }
            }
            "thead" | "tbody" | "tfoot" => {
                for t in ["td", "th", "tr", "thead", "tbody", "tfoot"] {
                    self.close_if_open(t, TABLE_SCOPE);
                }
            }
            "caption" | "colgroup" => {
                for t in ["td", "th", "tr", "thead", "tbody", "tfoot"] {
                    self.close_if_open(t, TABLE_SCOPE);
                }
            }
            "table" => {}
            "button" => self.close_if_open("button", &["html", "table"]),
            "form" => {}
            _ => {}
        }
        // Self-closing syntax is honoured for foreign content (svg/math) only;
        // for HTML elements it only matters on void elements.
        let foreign_self_closing = self_closing && !void && self.in_foreign();
        self.insert_element(name, attrs, void || foreign_self_closing);
    }

    fn in_foreign(&self) -> bool {
        self.stack.iter().any(|&n| matches!(self.doc.tag_name(n), Some("svg") | Some("math")))
    }

    fn end_tag(&mut self, name: &str) {
        match name {
            "html" | "body" => {
                // Ignore: content after </body> still goes to body.
                return;
            }
            "head" => {
                self.in_head_done = true;
                if let Some(h) = self.head {
                    if let Some(i) = self.stack.iter().position(|&n| n == h) {
                        self.stack.truncate(i);
                    }
                }
                return;
            }
            "br" => {
                self.ensure_body();
                self.insert_element("br".into(), vec![], true);
                return;
            }
            "p" => {
                if self.has_in_scope("p", &["html", "table", "td", "th", "button"]).is_none() {
                    // `</p>` with no open p: insert an empty one.
                    self.ensure_body();
                    self.insert_element("p".into(), vec![], true);
                    return;
                }
            }
            _ => {}
        }
        let boundaries: &[&str] = match name {
            "td" | "th" | "tr" | "tbody" | "thead" | "tfoot" | "table" | "caption" => &["html"],
            _ => &["html", "table", "td", "th", "caption"],
        };
        if let Some(i) = self.has_in_scope(name, boundaries) {
            // Never pop the html element itself.
            if i > 0 {
                self.close_to(i);
            }
        }
        // Leaving a head child: once we close the last head-level element we stay in head.
    }

    fn text(&mut self, t: String) {
        let cur = self.current();
        let in_head_child = self.head.map_or(false, |h| self.stack.contains(&h) || self.doc.node(cur).parent == Some(h));
        if self.body.is_none() {
            if in_head_child && cur != self.head.unwrap() {
                self.doc.append_text(cur, &t);
                return;
            }
            let trimmed = t.trim_start_matches(|c: char| c.is_ascii_whitespace());
            if trimmed.is_empty() {
                return;
            }
            let b = self.ensure_body();
            self.doc.append_text(b, trimmed);
            return;
        }
        // Text inside a table but outside cells is foster-parented; we simply
        // drop whitespace there and append other text in place.
        if matches!(self.current_name(), "table" | "tbody" | "thead" | "tfoot" | "tr")
            && t.trim().is_empty()
        {
            return;
        }
        self.doc.append_text(cur, &t);
    }
}

/// Parse an HTML document.
pub fn parse(src: &str) -> Document {
    let mut b = Builder {
        doc: Document::new(),
        stack: Vec::new(),
        html: None,
        head: None,
        body: None,
        in_head_done: false,
    };
    let src = src.strip_prefix('\u{feff}').unwrap_or(src);
    let mut tok = Tokenizer::new(src);
    let mut first_text = true;
    while let Some(t) = tok.next_token() {
        match t {
            Token::Doctype(d) => {
                if b.html.is_none() {
                    let id = b.doc.create(NodeData::Doctype(d));
                    b.doc.append(NodeId::ROOT, id);
                }
            }
            Token::Comment(c) => {
                let id = b.doc.create(NodeData::Comment(c));
                let p = if b.stack.is_empty() { NodeId::ROOT } else { b.current() };
                b.doc.append(p, id);
            }
            Token::StartTag { name, attrs, self_closing } => {
                b.ensure_html();
                // A newline directly after <pre>/<textarea>/<listing> is ignored.
                let strip_nl = matches!(name.as_str(), "pre" | "textarea" | "listing");
                b.start_tag(name, attrs, self_closing);
                first_text = strip_nl;
                continue;
            }
            Token::EndTag { name } => {
                b.ensure_html();
                b.end_tag(&name);
            }
            Token::Text(mut s) => {
                if first_text {
                    if s.starts_with("\r\n") {
                        s.drain(..2);
                    } else if s.starts_with('\n') {
                        s.drain(..1);
                    }
                }
                if s.contains('\r') {
                    s = s.replace("\r\n", "\n").replace('\r', "\n");
                }
                if s.contains('\0') {
                    s = s.replace('\0', "");
                }
                if !s.is_empty() {
                    b.ensure_html();
                    b.text(s);
                }
            }
        }
        first_text = false;
    }
    b.ensure_body();
    let mut doc = b.doc;
    doc.attach_declarative_shadow_roots();
    doc
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn implied_structure() {
        let d = parse("<title>Hi</title><p>One<p>Two");
        assert_eq!(d.title().as_deref(), Some("Hi"));
        let ps = d.elements_by_tag("p");
        assert_eq!(ps.len(), 2);
        let body = d.find_element("body").unwrap();
        assert_eq!(d.node(ps[0]).parent, Some(body));
        assert_eq!(d.node(ps[1]).parent, Some(body));
    }

    #[test]
    fn entities() {
        assert_eq!(decode_entities("a &amp; b &lt;c&gt; &#65;&#x42; &copy &nbsp;", false), "a & b <c> AB © \u{a0}");
        assert_eq!(decode_entities("?a=1&copy=2", true), "?a=1&copy=2");
        assert_eq!(decode_entities("&unknown; &", false), "&unknown; &");
    }

    #[test]
    fn raw_text() {
        let d = parse("<style>p > a { color: red }</style><script>if (a<b) {}</script><p>x");
        let s = d.find_element("style").unwrap();
        assert_eq!(d.text_content(s), "p > a { color: red }");
        let sc = d.find_element("script").unwrap();
        assert_eq!(d.text_content(sc), "if (a<b) {}");
    }

    #[test]
    fn lists_and_tables() {
        let d = parse("<ul><li>a<li>b</ul><table><tr><td>1<td>2<tr><td>3</table>");
        assert_eq!(d.elements_by_tag("li").len(), 2);
        assert_eq!(d.elements_by_tag("tr").len(), 2);
        assert_eq!(d.elements_by_tag("td").len(), 3);
        let td3 = d.elements_by_tag("td")[2];
        let tr2 = d.elements_by_tag("tr")[1];
        assert_eq!(d.node(td3).parent, Some(tr2));
    }

    #[test]
    fn attributes() {
        let d = parse(r#"<a href="/x?a=1&amp;b=2" class='big red' data-x=3 disabled>t</a>"#);
        let a = d.find_element("a").unwrap();
        let e = d.element(a).unwrap();
        assert_eq!(e.attr("href"), Some("/x?a=1&b=2"));
        assert!(e.has_class("red"));
        assert_eq!(e.attr("data-x"), Some("3"));
        assert_eq!(e.attr("disabled"), Some(""));
    }
}

/// Parse an HTML fragment (innerHTML) as children of an element named
/// `context`. Returns a document whose node `result.1` holds the parsed
/// children.
pub fn parse_fragment(context: &str, src: &str) -> (crate::dom::Document, crate::dom::NodeId) {
    // In these there are no tags: `a<b` in a script is just that.
    if matches!(context, "script" | "style" | "xmp" | "iframe" | "noembed" | "noframes") {
        let mut doc = parse("<!DOCTYPE html><html><head></head><body></body></html>");
        let body = doc.find_element("body").unwrap_or(crate::dom::NodeId::ROOT);
        if !src.is_empty() {
            let t = doc.create(crate::dom::NodeData::Text(src.into()));
            doc.append(body, t);
        }
        return (doc, body);
    }
    let (pre, post, path): (&str, &str, &[&str]) = match context {
        // Entities, but no tags. (A first line break would be dropped.)
        "textarea" => ("<textarea>\n", "</textarea>", &["textarea"]),
        "table" => ("<table>", "</table>", &["table"]),
        "tbody" | "thead" | "tfoot" => ("<table><tbody>", "</tbody></table>", &["table", "tbody"]),
        "tr" => ("<table><tbody><tr>", "</tr></tbody></table>", &["table", "tbody", "tr"]),
        "select" => ("<select>", "</select>", &["select"]),
        "head" => ("", "", &[]),
        _ => ("", "", &[]),
    };
    let full = format!("<!DOCTYPE html><html><head></head><body>{pre}{src}{post}</body></html>");
    let doc = parse(&full);
    let mut cur = doc.find_element("body").unwrap_or(crate::dom::NodeId::ROOT);
    for name in path {
        if let Some(&c) = doc.node(cur).children.iter().find(|&&c| doc.tag_name(c) == Some(*name)) {
            cur = c;
        }
    }
    (doc, cur)
}
