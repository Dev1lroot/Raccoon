// SPDX-License-Identifier: AGPL-3.0-or-later
//! Built-in viewers for documents that are not HTML: JSON as a collapsible
//! tree and Markdown rendered, each with a switch to the raw text. The
//! pages are plain HTML and CSS (no script), so they work with JavaScript
//! turned off.

use std::fmt::Write;

/// Which viewer a response gets, from its type and URL.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Json,
    Markdown,
}

pub fn kind_for(mime: &str, path: &str) -> Option<Kind> {
    let mime = mime.trim().to_ascii_lowercase();
    let path = path.to_ascii_lowercase();
    if mime == "application/json" || mime == "text/json" || mime.ends_with("+json") || mime == "application/x-json" {
        return Some(Kind::Json);
    }
    if mime == "text/markdown" || mime == "text/x-markdown" {
        return Some(Kind::Markdown);
    }
    let generic = mime.is_empty() || mime == "text/plain" || mime == "application/octet-stream";
    if generic && (path.ends_with(".json") || path.ends_with(".geojson") || path.ends_with(".webmanifest")) {
        return Some(Kind::Json);
    }
    if generic && (path.ends_with(".md") || path.ends_with(".markdown") || path.ends_with(".mdown")) {
        return Some(Kind::Markdown);
    }
    None
}

fn esc(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => o.push_str("&amp;"),
            '<' => o.push_str("&lt;"),
            '>' => o.push_str("&gt;"),
            '"' => o.push_str("&quot;"),
            c => o.push(c),
        }
    }
    o
}

const STYLE: &str = r#"
:root { color-scheme: light dark; }
body { margin: 0; font: 14px/1.5 sans-serif; background: #fff; color: #15141a; }
#bar { position: sticky; top: 0; display: flex; gap: 2px; padding: 0 8px; background: #f0f0f4; border-bottom: 1px solid #cfcfd8; }
#bar label { padding: 6px 12px; cursor: pointer; border-bottom: 2px solid transparent; color: #5b5b66; }
#bar .info { margin-left: auto; padding: 6px 4px; color: #5b5b66; }
#raw { display: none; }
#raw:not(:checked) ~ #bar .t-pretty, #raw:checked ~ #bar .t-raw { color: #0061e0; border-bottom-color: #0061e0; }
#raw:checked ~ #pretty, #raw:not(:checked) ~ #rawtext { display: none; }
#pretty, #rawtext { padding: 8px 16px; }
#rawtext pre { margin: 0; white-space: pre-wrap; word-break: break-all; font: 13px/1.45 monospace; }
.tree, .tree ul { list-style: none; margin: 0; padding: 0; font: 13px/1.6 monospace; }
.tree ul { padding-left: 20px; border-left: 1px dotted #cfcfd8; margin-left: 4px; }
.tree summary { cursor: pointer; }
.tree details:not([open]) > summary::after { content: " …"; color: #8f8f9d; }
.k { color: #0061e0; } .s { color: #058b00; } .n { color: #7c3aed; } .b { color: #c50042; } .z { color: #8f8f9d; }
.c { color: #8f8f9d; font-size: 12px; }
.md { max-width: 860px; margin: 0 auto; padding: 8px 16px 48px; font: 16px/1.6 sans-serif; }
.md pre { background: #f0f0f4; padding: 10px 12px; border-radius: 6px; overflow: auto; font: 13px/1.45 monospace; }
.md code { background: #f0f0f4; padding: 1px 4px; border-radius: 4px; font: 0.9em monospace; }
.md pre code { background: none; padding: 0; }
.md blockquote { margin: 0; padding: 0 1em; color: #5b5b66; border-left: 4px solid #cfcfd8; }
.md table { border-collapse: collapse; } .md th, .md td { border: 1px solid #cfcfd8; padding: 4px 10px; }
.md img { max-width: 100%; } .md h1, .md h2 { border-bottom: 1px solid #e0e0e6; padding-bottom: 4px; }
@media (prefers-color-scheme: dark) {
  body { background: #1c1b22; color: #fbfbfe; }
  #bar { background: #2b2a33; border-color: #52525e; } #bar label, #bar .info { color: #bfbfc9; }
  #raw:not(:checked) ~ #bar .t-pretty, #raw:checked ~ #bar .t-raw { color: #00ddff; border-bottom-color: #00ddff; }
  .k { color: #75baff; } .s { color: #86de74; } .n { color: #b98eff; } .b { color: #ff7de9; }
  .md pre, .md code { background: #2b2a33; } .md blockquote { color: #bfbfc9; border-color: #52525e; }
  .md th, .md td { border-color: #52525e; } .md h1, .md h2 { border-color: #3a3944; } .tree ul { border-color: #52525e; }
  .md a { color: #00ddff; }
}
"#;

/// The page around a viewer's content: a Pretty/Raw switch over both views.
fn page(title: &str, pretty_label: &str, pretty: &str, raw: &str, info: &str) -> String {
    format!(
        "<!DOCTYPE html><html><head><meta charset=utf-8><meta name=color-scheme content='light dark'><title>{t}</title><style>{STYLE}</style></head><body>\
         <input type=checkbox id=raw>\
         <div id=bar><label for=raw class=t-pretty>{pl}</label><label for=raw class=t-raw>Raw</label><span class=info>{info}</span></div>\
         <div id=pretty>{pretty}</div><div id=rawtext><pre>{raw}</pre></div></body></html>",
        t = esc(title),
        pl = pretty_label,
        info = esc(info),
        raw = esc(raw),
    )
}

/// The title for a URL: its last path segment, or the host.
pub fn title_for(url: &url::Url) -> String {
    url.path_segments()
        .and_then(|s| s.filter(|p| !p.is_empty()).last().map(|s| s.to_owned()))
        .or_else(|| url.host_str().map(|h| h.to_owned()))
        .unwrap_or_else(|| url.to_string())
}

/// A JSON viewer page, or None when `text` is not JSON.
pub fn json_page(text: &str, title: &str) -> Option<String> {
    let text = text.trim_start_matches('\u{feff}');
    // Very large documents only get the raw view (the tree costs memory).
    if text.len() > 2 << 20 {
        return None;
    }
    let mut p = Parser { s: text.as_bytes(), i: 0, depth: 0 };
    let v = p.value()?;
    p.ws();
    if p.i != p.s.len() {
        return None;
    }
    let mut tree = String::with_capacity(text.len() * 3);
    tree.push_str("<ul class=tree>");
    render(&v, None, &mut tree, 0);
    tree.push_str("</ul>");
    let info = format!("{} bytes", text.len());
    Some(page(title, "JSON", &tree, text, &info))
}

/// A Markdown viewer page.
pub fn markdown_page(text: &str, title: &str) -> String {
    use pulldown_cmark::{html, Options, Parser};
    let opts = Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TASKLISTS | Options::ENABLE_FOOTNOTES;
    let mut body = String::with_capacity(text.len() * 2);
    html::push_html(&mut body, Parser::new_ext(text, opts));
    let rendered = format!("<article class=md>{body}</article>");
    page(title, "Markdown", &rendered, text, &format!("{} bytes", text.len()))
}

// --- JSON -------------------------------------------------------------------

enum J {
    Null,
    Bool(bool),
    Num(String),
    Str(String),
    Arr(Vec<J>),
    Obj(Vec<(String, J)>),
}

struct Parser<'a> {
    s: &'a [u8],
    i: usize,
    depth: usize,
}

impl Parser<'_> {
    fn ws(&mut self) {
        while self.i < self.s.len() && matches!(self.s[self.i], b' ' | b'\t' | b'\n' | b'\r') {
            self.i += 1;
        }
    }
    fn eat(&mut self, c: u8) -> bool {
        self.ws();
        if self.s.get(self.i) == Some(&c) {
            self.i += 1;
            true
        } else {
            false
        }
    }
    fn value(&mut self) -> Option<J> {
        self.ws();
        self.depth += 1;
        if self.depth > 512 {
            return None;
        }
        let v = match *self.s.get(self.i)? {
            b'{' => {
                self.i += 1;
                let mut m = Vec::new();
                if !self.eat(b'}') {
                    loop {
                        self.ws();
                        let k = self.string()?;
                        if !self.eat(b':') {
                            return None;
                        }
                        m.push((k, self.value()?));
                        if self.eat(b',') {
                            continue;
                        }
                        if self.eat(b'}') {
                            break;
                        }
                        return None;
                    }
                }
                J::Obj(m)
            }
            b'[' => {
                self.i += 1;
                let mut a = Vec::new();
                if !self.eat(b']') {
                    loop {
                        a.push(self.value()?);
                        if self.eat(b',') {
                            continue;
                        }
                        if self.eat(b']') {
                            break;
                        }
                        return None;
                    }
                }
                J::Arr(a)
            }
            b'"' => J::Str(self.string()?),
            b't' if self.s[self.i..].starts_with(b"true") => {
                self.i += 4;
                J::Bool(true)
            }
            b'f' if self.s[self.i..].starts_with(b"false") => {
                self.i += 5;
                J::Bool(false)
            }
            b'n' if self.s[self.i..].starts_with(b"null") => {
                self.i += 4;
                J::Null
            }
            b'-' | b'0'..=b'9' => {
                let st = self.i;
                self.i += 1;
                while self.i < self.s.len() && matches!(self.s[self.i], b'0'..=b'9' | b'.' | b'e' | b'E' | b'+' | b'-') {
                    self.i += 1;
                }
                let n = std::str::from_utf8(&self.s[st..self.i]).ok()?;
                n.parse::<f64>().ok()?;
                J::Num(n.to_owned())
            }
            _ => return None,
        };
        self.depth -= 1;
        Some(v)
    }
    fn string(&mut self) -> Option<String> {
        if self.s.get(self.i) != Some(&b'"') {
            return None;
        }
        self.i += 1;
        let mut out = String::new();
        loop {
            let st = self.i;
            while self.i < self.s.len() && self.s[self.i] != b'"' && self.s[self.i] != b'\\' {
                self.i += 1;
            }
            out.push_str(std::str::from_utf8(&self.s[st..self.i]).ok()?);
            match *self.s.get(self.i)? {
                b'"' => {
                    self.i += 1;
                    return Some(out);
                }
                _ => {
                    self.i += 1;
                    let c = *self.s.get(self.i)?;
                    self.i += 1;
                    match c {
                        b'"' => out.push('"'),
                        b'\\' => out.push('\\'),
                        b'/' => out.push('/'),
                        b'b' => out.push('\u{8}'),
                        b'f' => out.push('\u{c}'),
                        b'n' => out.push('\n'),
                        b'r' => out.push('\r'),
                        b't' => out.push('\t'),
                        b'u' => {
                            let hex = |p: &mut Self| -> Option<u32> {
                                let h = std::str::from_utf8(p.s.get(p.i..p.i + 4)?).ok()?;
                                p.i += 4;
                                u32::from_str_radix(h, 16).ok()
                            };
                            let mut cp = hex(self)?;
                            if (0xd800..0xdc00).contains(&cp) && self.s[self.i..].starts_with(b"\\u") {
                                self.i += 2;
                                let lo = hex(self)?;
                                cp = 0x10000 + ((cp - 0xd800) << 10) + (lo.wrapping_sub(0xdc00) & 0x3ff);
                            }
                            out.push(char::from_u32(cp).unwrap_or('\u{fffd}'));
                        }
                        _ => return None,
                    }
                }
            }
        }
    }
}

fn scalar(v: &J, out: &mut String) {
    match v {
        J::Null => out.push_str("<span class=z>null</span>"),
        J::Bool(b) => {
            let _ = write!(out, "<span class=b>{b}</span>");
        }
        J::Num(n) => {
            let _ = write!(out, "<span class=n>{}</span>", esc(n));
        }
        J::Str(s) => {
            // Links stay clickable.
            if (s.starts_with("http://") || s.starts_with("https://")) && !s.contains(char::is_whitespace) {
                let _ = write!(out, "<span class=s>\"<a href=\"{0}\">{0}</a>\"</span>", esc(s));
            } else {
                let _ = write!(out, "<span class=s>\"{}\"</span>", esc(s));
            }
        }
        _ => {}
    }
}

fn render(v: &J, key: Option<&str>, out: &mut String, depth: usize) {
    let label = |out: &mut String| {
        if let Some(k) = key {
            let _ = write!(out, "<span class=k>{}</span>: ", esc(k));
        }
    };
    match v {
        J::Arr(items) if !items.is_empty() => {
            // The first levels start open, deeper ones closed (like Firefox).
            let _ = write!(out, "<li><details{}><summary>", if depth < 3 { " open" } else { "" });
            label(out);
            let _ = write!(out, "<span class=c>[{}]</span></summary><ul>", items.len());
            for (i, x) in items.iter().enumerate() {
                render(x, Some(&i.to_string()), out, depth + 1);
            }
            out.push_str("</ul></details></li>");
        }
        J::Obj(m) if !m.is_empty() => {
            let _ = write!(out, "<li><details{}><summary>", if depth < 3 { " open" } else { "" });
            label(out);
            let _ = write!(out, "<span class=c>{{{}}}</span></summary><ul>", m.len());
            for (k, x) in m {
                render(x, Some(k), out, depth + 1);
            }
            out.push_str("</ul></details></li>");
        }
        J::Arr(_) => {
            out.push_str("<li>");
            label(out);
            out.push_str("<span class=c>[]</span></li>");
        }
        J::Obj(_) => {
            out.push_str("<li>");
            label(out);
            out.push_str("<span class=c>{}</span></li>");
        }
        _ => {
            out.push_str("<li>");
            label(out);
            scalar(v, out);
            out.push_str("</li>");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_kinds() {
        assert_eq!(kind_for("application/json", "/x"), Some(Kind::Json));
        assert_eq!(kind_for("application/ld+json", "/x"), Some(Kind::Json));
        assert_eq!(kind_for("text/plain", "/data.JSON"), Some(Kind::Json));
        assert_eq!(kind_for("text/markdown", "/x"), Some(Kind::Markdown));
        assert_eq!(kind_for("text/plain", "/README.md"), Some(Kind::Markdown));
        assert_eq!(kind_for("text/html", "/README.md"), None);
    }

    #[test]
    fn json_tree_and_pretty() {
        let p = json_page(r#"{"a":[1,2.5,"x<y"],"b":{"c":null,"d":true},"e":"https://example.com/"}"#, "t").unwrap();
        assert!(p.contains("<span class=k>a</span>"));
        assert!(p.contains("x&lt;y"));
        assert!(p.contains("<a href=\"https://example.com/\">"));
        assert!(p.contains("{&quot;a&quot;:[1,2.5"));
        assert!(json_page("{oops}", "t").is_none());
        assert!(json_page("[1,2] x", "t").is_none());
        assert!(json_page(r#""😀""#, "t").unwrap().contains('😀'));
    }

    #[test]
    fn markdown_renders() {
        let p = markdown_page("# Hi\n\n*a* `b`\n\n| x | y |\n|---|---|\n| 1 | 2 |\n", "t");
        assert!(p.contains("<h1>Hi</h1>"));
        assert!(p.contains("<em>a</em>"));
        assert!(p.contains("<table>"));
        assert!(p.contains("# Hi"));
    }
}
