// SPDX-License-Identifier: AGPL-3.0-or-later
//! Pug templates (<https://pugjs.org>), an indentation-based way to write
//! HTML. A template is compiled to pieces of ready HTML and, where it has
//! code, JavaScript that adds to the output; the caller runs that. Without
//! any code the HTML is complete.

use std::fmt::Write;

#[derive(Debug, Clone, PartialEq)]
pub struct Error {
    pub file: String,
    pub line: usize,
    pub message: String,
}

type Res<T> = Result<T, Error>;

/// Reads a file that a template names: (the template's own name, the path
/// as written) to (the file's name, its text).
pub type Load<'a> = &'a mut dyn FnMut(&str, &str) -> Result<(String, String), String>;

#[derive(Debug, PartialEq)]
pub enum Output {
    Html(String),
    /// The body of a function. It uses the names in [`RUNTIME`].
    Script(String),
}

/// JavaScript that [`Output::Script`] needs: an expression whose value
/// has the output in `$$.out`.
pub const RUNTIME: &str = r#"(() => {
  const esc = v => String(v).replace(/[&<>"]/g, c => c === "&" ? "&amp;" : c === "<" ? "&lt;" : c === ">" ? "&gt;" : "&quot;");
  const classes = v => Array.isArray(v) ? v.map(classes).filter(Boolean).join(" ") : v && typeof v === "object" ? Object.keys(v).filter(k => v[k]).join(" ") : v || "";
  const style = v => v && typeof v === "object" ? Object.keys(v).map(k => k + ":" + v[k] + ";").join("") : v ? String(v) : "";
  const raws = Symbol();
  const $$ = {
    out: "", line: 0, file: "", mixins: Object.create(null), limit: 33554432,
    put(s) { if (($$.out += s).length > $$.limit) throw new RangeError("the page is too large"); },
    text(v, raw) { if (v !== null && v !== undefined) $$.put(raw ? String(v) : esc(v)); },
    // Attributes: [name, value, unescaped], and objects of more (&attributes).
    attrs(list, more, terse) {
      const m = new Map(), cls = [];
      const add = (k, v, raw) => { if (k === "class") { v = classes(v); if (v) cls.push(raw ? v : esc(v)); } else m.set(k, [v, raw]); };
      for (const [k, v, raw] of list) add(k, v, raw);
      for (const o of more) if (o) for (const k of Object.keys(o)) add(k, o[k], !!(o[raws] && o[raws][k]));
      let s = cls.length ? ' class="' + cls.join(" ") + '"' : "";
      for (let [k, [v, raw]] of m) {
        if (/[\s"'<>\/=]/.test(k)) continue;
        if (k === "style") v = style(v);
        if (v === false || v === null || v === undefined || ((k === "id" || k === "style") && v === "")) continue;
        if (v === true) { s += " " + (terse ? k : k + '="' + k + '"'); continue; }
        if (v && typeof v.toJSON === "function") v = v.toJSON();
        if (typeof v !== "string") v = JSON.stringify(v);
        s += " " + k + '="' + (raw ? v : esc(v)) + '"';
      }
      $$.put(s);
    },
    tag(v) { v = String(v); if (!/^[A-Za-z][^\s<>\/="']*$/.test(v)) throw new TypeError("bad tag name " + JSON.stringify(v)); return v; },
    call(name, self, args) { const f = $$.mixins[name]; if (!f) throw new ReferenceError("there is no mixin " + name); f.apply(self, args); },
    bag(list, more) { const o = {}, cls = [], r = Object.create(null); Object.defineProperty(o, raws, { value: r }); for (const [k, v, raw] of list) if (k === "class") cls.push(v); else { o[k] = v; r[k] = raw; } for (const m of more) for (const k of Object.keys(m || {})) if (k === "class") cls.push(m[k]); else { o[k] = m[k]; r[k] = !!(m[raws] && m[raws][k]); } const c = classes(cls); if (c) o.class = c; return o; },
    each(v) { if (v === null || v === undefined) return []; return typeof v.length === "number" ? Array.from(v, (x, i) => [x, i]) : Object.keys(v).map(k => [v[k], k]); },
  };
  return $$;
})()"#;

// --- tree -------------------------------------------------------------------------

#[derive(Debug, Clone)]
struct Attr {
    name: String,
    /// JavaScript; none for a bare name.
    value: Option<String>,
    raw: bool,
}

#[derive(Debug, Clone)]
struct Pos {
    file: std::rc::Rc<str>,
    line: usize,
}

#[derive(Debug, Clone, Default)]
struct Tag {
    name: String,
    /// The name is JavaScript.
    computed: bool,
    attrs: Vec<Attr>,
    more: Vec<String>,
    closed: bool,
    /// Its content is a block of text.
    text_only: bool,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum How {
    Replace,
    Append,
    Prepend,
}

#[derive(Debug, Clone)]
enum Kind {
    Html(String),
    /// Part of a run of text lines, joined by newlines.
    Line,
    Doctype(String),
    Tag(Tag),
    /// `= x`, `!= x` and `#{x}`.
    Value { js: String, raw: bool },
    Code(String),
    Comment(String),
    /// `if` with its `else` branches; the last may have no condition.
    If(Vec<(Option<String>, Vec<Node>)>),
    Each { names: String, of: bool, list: String, other: Option<Vec<Node>> },
    While(String),
    Case(String, Vec<(Option<String>, Option<Vec<Node>>)>),
    Mixin { name: String, params: String },
    Call { tag: Tag, args: String },
    /// `block` in a mixin.
    Content,
    Block(String, How),
    Extends(String),
    Include,
    /// Where an included file wants the block below `include`.
    Yield,
}

#[derive(Debug, Clone)]
struct Node {
    kind: Kind,
    pos: Pos,
    children: Vec<Node>,
}

// --- parsing ------------------------------------------------------------------------

/// What a page has used of its limits.
#[derive(Default)]
struct Used {
    files: usize,
    copies: usize,
}

impl Used {
    /// May these nodes be copied once more?
    fn copy(&mut self, nodes: &[Node]) -> bool {
        self.copies += nodes.iter().map(count).sum::<usize>();
        self.copies <= MAX_COPIES
    }
}

struct Parser<'a, 'b> {
    s: &'a str,
    i: usize,
    file: std::rc::Rc<str>,
    load: &'a mut (dyn FnMut(&str, &str) -> Result<(String, String), String> + 'b),
    depth: usize,
    used: &'a mut Used,
    in_mixin: bool,
    /// A position and the line it is on.
    counted: std::cell::Cell<(usize, usize)>,
}

/// How deep things may be in each other.
const MAX_DEPTH: usize = 200;
/// How many nodes blocks used in several places may add.
const MAX_COPIES: usize = 200_000;

const VOID: &[&str] = &["area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "param", "source", "track", "wbr"];

fn is_word(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c == b'_' || c == b'-' || c >= 0x80
}

/// The end of a JavaScript string, template or bracket that starts at `i`.
fn skip_js(b: &[u8], i: usize) -> Option<usize> {
    skip_nested(b, i, 0)
}

fn skip_nested(b: &[u8], i: usize, depth: usize) -> Option<usize> {
    if depth > MAX_DEPTH {
        return None;
    }
    let open = b[i];
    let mut j = i + 1;
    match open {
        b'"' | b'\'' | b'`' => {
            while j < b.len() {
                match b[j] {
                    b'\\' => j += 1,
                    b'$' if open == b'`' && b.get(j + 1) == Some(&b'{') => j = skip_nested(b, j + 1, depth + 1)? - 1,
                    c if c == open => return Some(j + 1),
                    _ => {}
                }
                j += 1;
            }
            None
        }
        _ => {
            let close = match open {
                b'(' => b')',
                b'[' => b']',
                _ => b'}',
            };
            while j < b.len() {
                match b[j] {
                    b'"' | b'\'' | b'`' | b'(' | b'[' | b'{' => j = skip_nested(b, j, depth + 1)?,
                    b'/' if b.get(j + 1) == Some(&b'/') && b[j - 1] != b':' => {
                        while j < b.len() && b[j] != b'\n' {
                            j += 1;
                        }
                    }
                    b'/' if b.get(j + 1) == Some(&b'*') => {
                        while j < b.len() && !b[j..].starts_with(b"*/") {
                            j += 1;
                        }
                        j += 2;
                    }
                    c if c == close => return Some(j + 1),
                    b')' | b']' | b'}' => return None,
                    _ => j += 1,
                }
            }
            None
        }
    }
}

/// The word at the start of `s`, and the rest without its leading spaces.
fn word(s: &str) -> (&str, &str) {
    let n = s.bytes().position(|c| !is_word(c)).unwrap_or(s.len());
    (&s[..n], s[n..].trim_start())
}

impl<'a, 'b> Parser<'a, 'b> {
    fn pos(&self) -> Pos {
        let i = self.i.min(self.s.len());
        let (from, line) = self.counted.get();
        let (from, line) = if from <= i { (from, line) } else { (0, 1) };
        let line = line + self.s.as_bytes()[from..i].iter().filter(|c| **c == b'\n').count();
        self.counted.set((i, line));
        Pos { file: self.file.clone(), line }
    }

    fn err<T>(&self, m: impl Into<String>) -> Res<T> {
        let p = self.pos();
        Err(Error { file: p.file.to_string(), line: p.line, message: m.into() })
    }

    fn peek(&self) -> u8 {
        self.s.as_bytes().get(self.i).copied().unwrap_or(b'\n')
    }

    fn rest(&self) -> &'a str {
        let s = &self.s[self.i..];
        &s[..s.find('\n').unwrap_or(s.len())]
    }

    fn take_line(&mut self) -> &'a str {
        let r = self.rest();
        self.i += r.len();
        r
    }

    fn spaces(&mut self) {
        while matches!(self.peek(), b' ' | b'\t') {
            self.i += 1;
        }
    }

    fn node(&self, kind: Kind) -> Node {
        Node { kind, pos: self.pos(), children: Vec::new() }
    }

    /// Go to the next line with something on it; its indentation.
    fn next_indent(&mut self) -> Option<usize> {
        loop {
            let line = self.rest();
            if self.i >= self.s.len() {
                return None;
            }
            let text = line.trim_start_matches([' ', '\t']);
            if !text.trim().is_empty() {
                return Some(line.len() - text.len());
            }
            self.i = (self.i + line.len() + 1).min(self.s.len());
        }
    }

    /// The lines at `indent` and what is below them. `self.i` is at the
    /// start of a line.
    fn block(&mut self, indent: usize) -> Res<Vec<Node>> {
        self.depth += 1;
        if self.depth > MAX_DEPTH {
            return self.err("nested too deeply");
        }
        let mut out: Vec<Node> = Vec::new();
        while let Some(n) = self.next_indent() {
            if n < indent {
                break;
            }
            if n > indent {
                return self.err("inconsistent indentation");
            }
            let lead = &self.rest()[..n];
            if lead.contains(' ') && lead.contains('\t') {
                return self.err("indent with either tabs or spaces, not both");
            }
            self.i += n;
            self.statement(indent, &mut out)?;
            if self.i < self.s.len() {
                if !self.rest().trim().is_empty() {
                    let r = self.rest().trim().chars().take(20).collect::<String>();
                    return self.err(format!("unexpected text \"{r}\""));
                }
                self.take_line();
                self.i = (self.i + 1).min(self.s.len());
            }
        }
        self.depth -= 1;
        Ok(out)
    }

    /// The block below the current line, if it is indented more.
    fn children(&mut self, indent: usize) -> Res<Vec<Node>> {
        if self.i < self.s.len() && !self.rest().trim().is_empty() {
            return Ok(Vec::new());
        }
        let back = self.i;
        self.take_line();
        self.i = (self.i + 1).min(self.s.len());
        match self.next_indent() {
            Some(n) if n > indent => {
                let v = self.block(n)?;
                // Leave the line end for the caller.
                if self.i > 0 && self.i < self.s.len() {
                    self.i -= 1;
                }
                Ok(v)
            }
            _ => {
                self.i = back;
                Ok(Vec::new())
            }
        }
    }

    /// The lines below the current one as they are, without the first
    /// one's indentation.
    fn raw_lines(&mut self, indent: usize) -> Vec<&'a str> {
        self.take_line();
        let (mut lines, mut strip, mut end) = (Vec::new(), usize::MAX, self.i);
        while self.i < self.s.len() {
            self.i += 1;
            let line = self.rest();
            let text = line.trim_start_matches([' ', '\t']);
            if !text.is_empty() {
                let n = line.len() - text.len();
                if n <= indent {
                    break;
                }
                strip = strip.min(n);
            }
            lines.push(line);
            self.i += line.len();
            if !text.is_empty() {
                end = self.i;
            }
        }
        if self.i >= self.s.len() {
            while lines.last().is_some_and(|l| l.trim().is_empty()) {
                lines.pop();
            }
        }
        self.i = end;
        lines.into_iter().map(|l| l.get(strip..).unwrap_or("")).collect()
    }

    fn text_block(&mut self, indent: usize) -> Res<Vec<Node>> {
        let text = self.raw_lines(indent).join("\n");
        self.text(&text)
    }

    /// Text with `#{}`, `!{}` and `#[]` in it.
    fn text(&mut self, s: &str) -> Res<Vec<Node>> {
        let b = s.as_bytes();
        let (mut out, mut plain, mut i) = (Vec::new(), String::new(), 0);
        while i < b.len() {
            let two = &b[i..(i + 2).min(b.len())];
            if b[i] == b'\\' && matches!(&b[i + 1..(i + 3).min(b.len())], b"#{" | b"!{" | b"#[") {
                plain.push_str(&s[i + 1..i + 3]);
                i += 3;
                continue;
            }
            if matches!(two, b"#{" | b"!{" | b"#[") {
                let Some(end) = (if two == b"#[" { tag_end(b, i + 1, 0) } else { skip_js(b, i + 1) }) else {
                    return self.err("an interpolation has no end");
                };
                let inner = &s[i + 2..end - 1];
                out.push(self.node(Kind::Html(std::mem::take(&mut plain))));
                if two == b"#[" {
                    let mut p = Parser { s: inner, i: 0, file: self.file.clone(), load: &mut *self.load, depth: self.depth + 1, used: &mut *self.used, in_mixin: self.in_mixin, counted: std::cell::Cell::new((0, 1)) };
                    if p.depth > MAX_DEPTH {
                        return self.err("nested too deeply");
                    }
                    let r = p.statement(0, &mut out);
                    let done = p.i >= p.s.len();
                    if let Err(e) = r {
                        return self.err(e.message);
                    }
                    if !done {
                        return self.err("unexpected text after an inline tag");
                    }
                } else {
                    out.push(self.node(Kind::Value { js: inner.trim().into(), raw: two == b"!{" }));
                }
                i = end;
                continue;
            }
            let c = s[i..].chars().next().unwrap();
            plain.push(c);
            i += c.len_utf8();
        }
        out.push(self.node(Kind::Html(plain)));
        out.retain(|n| !matches!(&n.kind, Kind::Html(t) if t.is_empty()));
        Ok(out)
    }

    /// Text in brackets, from the `(` at the cursor.
    fn brackets(&mut self) -> Res<&'a str> {
        match skip_js(self.s.as_bytes(), self.i) {
            Some(e) => {
                let r = &self.s[self.i + 1..e - 1];
                self.i = e;
                Ok(r)
            }
            None => self.err("a bracket is not closed"),
        }
    }

    fn line_of_text(&mut self, text: &str, indent: usize, out: &mut Vec<Node>) -> Res<()> {
        let mut n = self.node(Kind::Line);
        n.children = self.text(text)?;
        out.push(n);
        let below = self.children(indent)?;
        out.extend(below);
        Ok(())
    }

    /// One statement with the block that belongs to it.
    fn statement(&mut self, indent: usize, out: &mut Vec<Node>) -> Res<()> {
        self.depth += 1;
        if self.depth > MAX_DEPTH {
            return self.err("nested too deeply");
        }
        self.statement_at(indent, out)?;
        self.depth -= 1;
        Ok(())
    }

    fn statement_at(&mut self, indent: usize, out: &mut Vec<Node>) -> Res<()> {
        let line = self.rest();
        let mut node = self.node(Kind::Line);
        let (key, after) = word(line);
        let keyword = |k: &str| key == k && matches!(line.as_bytes().get(k.len()), None | Some(b' ' | b'\t' | b'(' | b'\r'));
        // Comments.
        if let Some(t) = line.strip_prefix("//") {
            let hidden = t.starts_with('-');
            let first = t.trim_start_matches('-').to_owned();
            let lines = self.raw_lines(indent);
            if !hidden {
                node.kind = Kind::Comment(first + &lines.join("\n"));
                out.push(node);
            }
            return Ok(());
        }
        if let Some(t) = line.strip_prefix('|') {
            self.i += line.len();
            return self.line_of_text(t.strip_prefix(' ').unwrap_or(t), indent, out);
        }
        if line.starts_with('<') {
            self.i += line.len();
            return self.line_of_text(line, indent, out);
        }
        if line.trim_end() == "." {
            out.extend(self.text_block(indent)?);
            return Ok(());
        }
        if keyword("doctype") {
            self.i += line.len();
            node.kind = Kind::Doctype(after.trim().into());
            out.push(node);
            return Ok(());
        }
        if keyword("extends") || keyword("extend") {
            if !out.is_empty() || indent > 0 {
                return self.err("extends must come first, and only once");
            }
            self.i += line.len();
            node.kind = Kind::Extends(after.trim().into());
            out.push(node);
            return Ok(());
        }
        if key == "yield" && line.trim() == "yield" {
            self.i += line.len();
            node.kind = Kind::Yield;
            out.push(node);
            return Ok(());
        }
        if key == "include" && matches!(line.as_bytes().get(7), Some(b' ' | b'\t' | b':')) {
            return self.include(indent, node, out);
        }
        let how = match key {
            "block" => Some(How::Replace),
            "append" => Some(How::Append),
            "prepend" => Some(How::Prepend),
            _ => None,
        };
        if let Some(mut how) = how.filter(|h| keyword(key) && (*h == How::Replace || !after.trim().is_empty())) {
            self.i += line.len();
            let (mut name, more) = word(after);
            if key == "block" && !more.is_empty() && (name == "append" || name == "prepend") {
                how = if name == "append" { How::Append } else { How::Prepend };
                name = word(more).0;
            }
            if name.is_empty() {
                if !self.in_mixin {
                    return self.err("a block needs a name outside of mixins");
                }
                node.kind = Kind::Content;
            } else {
                node.kind = Kind::Block(name.into(), how);
                node.children = self.children(indent)?;
            }
            out.push(node);
            return Ok(());
        }
        if keyword("mixin") {
            self.i += line.len() - after.len();
            let name = word(after).0;
            self.i += name.len();
            self.spaces();
            let params = if self.peek() == b'(' { self.brackets()?.to_owned() } else { String::new() };
            node.kind = Kind::Mixin { name: name.into(), params };
            let was = std::mem::replace(&mut self.in_mixin, true);
            node.children = self.children(indent)?;
            self.in_mixin = was;
            out.push(node);
            return Ok(());
        }
        // Conditions and loops.
        if keyword("if") || keyword("unless") {
            self.i += line.len();
            let c = if key == "if" { format!("{}", after.trim()) } else { format!("!({})", after.trim()) };
            if after.trim().is_empty() {
                return self.err("a condition is missing");
            }
            node.kind = Kind::If(vec![(Some(c), self.children(indent)?)]);
            out.push(node);
            return Ok(());
        }
        if keyword("else") {
            self.i += line.len();
            let (k, c) = word(after);
            let cond = match k {
                "if" => Some(c.trim().to_owned()),
                "" => None,
                _ => return self.err("unexpected text after else"),
            };
            let below = self.children(indent)?;
            return match out.last_mut().map(|n| &mut n.kind) {
                Some(Kind::If(v)) if v.last().is_some_and(|b| b.0.is_some()) => {
                    v.push((cond, below));
                    Ok(())
                }
                Some(Kind::Each { other, .. }) if other.is_none() && cond.is_none() => {
                    *other = Some(below);
                    Ok(())
                }
                _ => self.err("else without if"),
            };
        }
        if keyword("each") || keyword("for") {
            self.i += line.len();
            let b = after.as_bytes();
            let (mut at, mut i) = (None, 0);
            while i < b.len() && at.is_none() {
                match b[i] {
                    b'[' | b'{' | b'(' => i = skip_js(b, i).unwrap_or(b.len()),
                    b' ' | b'\t' if after[i..].trim_start().starts_with("in ") => at = Some((i, false)),
                    b' ' | b'\t' if after[i..].trim_start().starts_with("of ") => at = Some((i, true)),
                    _ => i += 1,
                }
            }
            let Some((n, of)) = at else { return self.err("a loop is written \"each name in list\"") };
            node.kind = Kind::Each { names: after[..n].trim().into(), of, list: after[n..].trim_start()[3..].trim().into(), other: None };
            node.children = self.children(indent)?;
            out.push(node);
            return Ok(());
        }
        if keyword("while") {
            self.i += line.len();
            node.kind = Kind::While(after.trim().into());
            node.children = self.children(indent)?;
            out.push(node);
            return Ok(());
        }
        if keyword("case") {
            self.i += line.len();
            let mut whens = Vec::new();
            for n in self.children(indent)? {
                match n.kind {
                    Kind::Case(c, _) => whens.push((Some(c), (!n.children.is_empty()).then_some(n.children))),
                    Kind::Content => whens.push((None, Some(n.children))),
                    _ => return self.err("only when and default can be in a case"),
                }
            }
            node.kind = Kind::Case(after.trim().into(), whens);
            out.push(node);
            return Ok(());
        }
        if keyword("when") || key == "default" && matches!(line[7..].trim_start().as_bytes().first(), None | Some(b':')) {
            // Up to the end, or a colon that is not part of the value.
            self.i += key.len();
            let from = self.i;
            let b = self.s.as_bytes();
            let mut ternary = 0;
            while self.peek() != b'\n' {
                match b[self.i] {
                    b'"' | b'\'' | b'`' | b'(' | b'[' | b'{' => match skip_js(b, self.i) {
                        Some(e) => self.i = e,
                        None => return self.err("a string or bracket is not closed"),
                    },
                    b'?' => {
                        ternary += 1;
                        self.i += 1;
                    }
                    b':' if ternary == 0 => break,
                    b':' => {
                        ternary -= 1;
                        self.i += 1;
                    }
                    _ => self.i += 1,
                }
            }
            let value = self.s[from..self.i].trim().to_owned();
            // Content stands for `default` until the case takes it.
            node.kind = if key == "when" { Kind::Case(value, Vec::new()) } else { Kind::Content };
            node.children = if self.peek() == b':' {
                self.i += 1;
                self.spaces();
                let mut v = Vec::new();
                self.statement(indent, &mut v)?;
                v
            } else {
                self.children(indent)?
            };
            out.push(node);
            return Ok(());
        }
        // Code.
        if let Some(t) = line.strip_prefix('-') {
            if t.trim().is_empty() {
                node.kind = Kind::Code(self.raw_lines(indent).join("\n"));
            } else {
                self.i += line.len();
                node.kind = Kind::Code(t.trim().into());
                node.children = self.children(indent)?;
            }
            out.push(node);
            return Ok(());
        }
        if line.starts_with('=') || line.starts_with("!=") {
            self.value(&mut node);
            out.push(node);
            let below = self.children(indent)?;
            out.extend(below);
            return Ok(());
        }
        if line.starts_with(':') {
            node.kind = Kind::Html(self.filter(indent)?);
            out.push(node);
            return Ok(());
        }
        if line.starts_with("#[") || line.starts_with("!{") || line.starts_with("\\") {
            self.i += line.len();
            return self.line_of_text(line, indent, out);
        }
        self.tag(indent, node, out)
    }

    fn value(&mut self, node: &mut Node) {
        let raw = self.peek() == b'!';
        self.i += 1 + raw as usize;
        node.kind = Kind::Value { js: self.take_line().trim().into(), raw };
    }

    /// `:name(options) text` or a block; the result as HTML.
    fn filter(&mut self, indent: usize) -> Res<String> {
        self.i += 1;
        let name = word(self.rest()).0.to_owned();
        self.i += name.len();
        if self.peek() == b'(' {
            self.brackets()?;
        }
        let inline = self.rest().trim().to_owned();
        let below = self.raw_lines(indent).join("\n");
        filter(&name, &if inline.is_empty() { below } else { inline }).or_else(|m| self.err(m))
    }

    fn include(&mut self, indent: usize, mut node: Node, out: &mut Vec<Node>) -> Res<()> {
        self.i += 7;
        let mut filters = Vec::new();
        while self.peek() == b':' {
            self.i += 1;
            let name = word(self.rest()).0;
            self.i += name.len();
            if self.peek() == b'(' {
                self.brackets()?;
            }
            filters.push(name);
        }
        let path = self.take_line().trim().to_owned();
        let (name, text) = self.open(&path)?;
        node.kind = Kind::Include;
        if !filters.is_empty() {
            let mut t = text;
            for f in filters.iter().rev() {
                t = filter(f, &t).or_else(|m| self.err(m))?;
            }
            node.children = vec![self.node(Kind::Html(t))];
        } else if is_template(&name) {
            node.children = self.sub(&name, &text)?;
        } else {
            node.children = vec![self.node(Kind::Html(text.replace("\r\n", "\n")))];
        }
        let below = self.children(indent)?;
        if !below.is_empty() && !put_yield(&mut node.children, &below, self.used) {
            default_place(&mut node.children).extend(below);
        }
        if self.used.copies > MAX_COPIES {
            return self.err("the page is too large");
        }
        out.push(node);
        Ok(())
    }

    /// Read another file; `.pug` may be left out.
    fn open(&mut self, path: &str) -> Res<(String, String)> {
        self.used.files += 1;
        if self.used.files > 100 || self.depth > 100 {
            return self.err("too many files (does a template include itself?)");
        }
        let last = path.rsplit('/').next().unwrap_or("");
        let full = if last.contains('.') { path.to_owned() } else { format!("{path}.pug") };
        (self.load)(&self.file, &full).or_else(|e| self.err(format!("cannot read {full}: {e}")))
    }

    /// The nodes of another template.
    fn sub(&mut self, name: &str, text: &str) -> Res<Vec<Node>> {
        parse(name, text, &mut *self.load, self.depth + 10, &mut *self.used, self.in_mixin)
    }

    fn tag(&mut self, indent: usize, mut node: Node, out: &mut Vec<Node>) -> Res<()> {
        let mut tag = Tag { name: "div".into(), ..Tag::default() };
        let (mut call, mut args) = (false, String::new());
        let b = self.s.as_bytes();
        let start = self.i;
        if self.peek() == b'+' {
            call = true;
            self.i += 1;
            self.spaces();
        }
        if self.rest().starts_with("#{") {
            self.i += 1;
            tag.name = self.brackets()?.trim().into();
            tag.computed = true;
        } else if is_word(self.peek()) {
            let from = self.i;
            while is_word(self.peek()) || (self.peek() == b':' && b.get(self.i + 1).copied().is_some_and(is_word)) {
                self.i += 1;
            }
            tag.name = self.s[from..self.i].into();
        } else if call || !matches!(self.peek(), b'.' | b'#') {
            let c: String = self.rest().chars().take(10).collect();
            return self.err(format!("unexpected \"{c}\""));
        }
        if call {
            self.spaces_before(b'(');
            // `+name(a, b)` are arguments, `+name(a=b)` attributes.
            if self.peek() == b'(' {
                let inner = self.s[self.i + 1..].trim_start();
                let n = word(inner);
                if n.0.is_empty() || !n.1.starts_with('=') || n.1.starts_with("==") || n.1.starts_with("=>") {
                    args = self.brackets()?.trim().to_owned();
                }
            }
        }
        // Classes, id and attributes, in any order.
        loop {
            match self.peek() {
                c @ (b'.' | b'#') if b.get(self.i + 1).copied().is_some_and(is_word) => {
                    let from = self.i + 1;
                    self.i = from;
                    while is_word(self.peek()) {
                        self.i += 1;
                    }
                    let name = if c == b'.' { "class" } else { "id" };
                    tag.attrs.push(Attr { name: name.into(), value: Some(format!("'{}'", &self.s[from..self.i])), raw: false });
                }
                b'(' => self.attributes(&mut tag.attrs)?,
                b'&' if self.rest().starts_with("&attributes(") => {
                    self.i += 11;
                    tag.more.push(self.brackets()?.trim().to_owned());
                }
                _ => break,
            }
        }
        if self.i == start {
            return self.err("a tag was expected");
        }
        if tag.attrs.iter().filter(|a| a.name == "id").count() > 1 {
            return self.err("a tag can have only one id");
        }
        // What follows on the line.
        let line = self.rest();
        let mut inner = Vec::new();
        match self.peek() {
            b'/' => {
                self.i += 1;
                tag.closed = true;
            }
            b'=' | b'!' if line.starts_with('=') || line.starts_with("!=") => {
                let mut n = self.node(Kind::Line);
                self.value(&mut n);
                inner.push(n);
            }
            b':' => {
                self.i += 1;
                self.spaces();
                if self.peek() == b'\n' {
                    return self.err("a tag was expected after the colon");
                }
                self.statement(indent, &mut inner)?;
                node.children = inner;
                node.kind = if call { Kind::Call { tag, args } } else { Kind::Tag(tag) };
                out.push(node);
                return Ok(());
            }
            b'.' if line.trim_end() == "." => {
                inner = self.text_block(indent)?;
                tag.text_only = true;
                node.children = inner;
                node.kind = if call { Kind::Call { tag, args } } else { Kind::Tag(tag) };
                out.push(node);
                return Ok(());
            }
            b' ' | b'\t' => {
                self.i += line.len();
                if line.len() > 1 && !(line.trim().is_empty() && VOID.contains(&tag.name.as_str())) {
                    inner = self.text(&line[1..])?;
                }
            }
            b'\n' | b'\r' => {}
            _ => {
                let c: String = line.chars().take(10).collect();
                return self.err(format!("unexpected \"{c}\" after a tag"));
            }
        }
        inner.extend(self.children(indent)?);
        if !call && !tag.computed && (tag.closed || (VOID.contains(&tag.name.as_str()) && !self.s.starts_with("doctype xml"))) && !inner.is_empty() {
            return self.err(format!("{} cannot have content", tag.name));
        }
        node.children = inner;
        node.kind = if call { Kind::Call { tag, args } } else { Kind::Tag(tag) };
        out.push(node);
        Ok(())
    }

    fn spaces_before(&mut self, c: u8) {
        if self.rest().trim_start().as_bytes().first() == Some(&c) {
            self.spaces();
        }
    }

    /// `(name=value, name name!=value)`, over any number of lines.
    fn attributes(&mut self, out: &mut Vec<Attr>) -> Res<()> {
        let b = self.s.as_bytes();
        self.i += 1;
        loop {
            while self.i < b.len() && (b[self.i].is_ascii_whitespace() || b[self.i] == b',') {
                self.i += 1;
            }
            let Some(&c) = b.get(self.i) else { return self.err("the attributes are not closed") };
            if c == b')' {
                self.i += 1;
                return Ok(());
            }
            // Comments between attributes.
            if self.s[self.i..].starts_with("//") {
                self.take_line();
                continue;
            }
            let name = if c == b'"' || c == b'\'' {
                let Some(e) = skip_js(b, self.i) else { return self.err("a string is not closed") };
                let n = &self.s[self.i + 1..e - 1];
                self.i = e;
                n
            } else {
                let (from, mut depth) = (self.i, 0);
                while let Some(&c) = b.get(self.i) {
                    match c {
                        b'(' | b'[' | b'{' => depth += 1,
                        b')' | b']' | b'}' if depth > 0 => depth -= 1,
                        b')' | b',' | b'=' => break,
                        b'!' if b.get(self.i + 1) == Some(&b'=') => break,
                        c if c.is_ascii_whitespace() => break,
                        _ => {}
                    }
                    self.i += 1;
                }
                &self.s[from..self.i]
            };
            if name.is_empty() || name.contains(['<', '>', '"', '\'', '/']) {
                return self.err("an attribute name was expected");
            }
            let back = self.i;
            while self.i < b.len() && b[self.i].is_ascii_whitespace() {
                self.i += 1;
            }
            let raw = b.get(self.i) == Some(&b'!') && b.get(self.i + 1) == Some(&b'=');
            if !raw && b.get(self.i) != Some(&b'=') {
                self.i = back;
                out.push(Attr { name: name.into(), value: None, raw: false });
                continue;
            }
            self.i += 1 + raw as usize;
            let value = self.attr_value()?;
            if value.is_empty() {
                return self.err(format!("attribute {name} has no value"));
            }
            out.push(Attr { name: name.into(), value: Some(value), raw });
        }
    }

    /// A JavaScript expression that ends at a comma, the closing bracket, or
    /// white space after which another attribute begins.
    fn attr_value(&mut self) -> Res<String> {
        let b = self.s.as_bytes();
        while self.i < b.len() && b[self.i].is_ascii_whitespace() {
            self.i += 1;
        }
        let from = self.i;
        let mut ternary = 0;
        while let Some(&c) = b.get(self.i) {
            match c {
                b')' | b',' => break,
                b'"' | b'\'' | b'`' | b'(' | b'[' | b'{' => match skip_js(b, self.i) {
                    Some(e) => self.i = e,
                    None => return self.err("a string or bracket is not closed"),
                },
                b'?' if matches!(b.get(self.i + 1), Some(b'.' | b'?')) => self.i += 2,
                b'?' => {
                    ternary += 1;
                    self.i += 1;
                }
                b':' => {
                    ternary -= 1;
                    self.i += 1;
                }
                c if c.is_ascii_whitespace() => {
                    let done = self.s[from..self.i].trim_end();
                    let mut j = self.i;
                    while j < b.len() && b[j].is_ascii_whitespace() {
                        j += 1;
                    }
                    let next = &self.s[j..];
                    let n = next.as_bytes();
                    let spaced = |i: usize| n.get(i).map_or(true, |c| c.is_ascii_whitespace());
                    let last_word = done.rsplit(|c: char| !c.is_alphanumeric()).next().unwrap_or("");
                    let open = done.ends_with(|c: char| "+-*/%?:&|=<>!~^.".contains(c)) || matches!(last_word, "typeof" | "new" | "void" | "in" | "instanceof" | "await" | "delete");
                    let goes_on = match n.first() {
                        None => false,
                        Some(b'?' | b'=' | b'<' | b'>' | b'|' | b'^' | b'.' | b'%') => true,
                        Some(b'&') => n.get(1) == Some(&b'&') || spaced(1),
                        Some(b'+' | b'-' | b'*' | b'/') => spaced(1),
                        Some(b'!') => n.get(1) == Some(&b'='),
                        Some(b':') => ternary > 0,
                        _ => next.starts_with("in ") || next.starts_with("instanceof "),
                    };
                    if !open && !goes_on {
                        break;
                    }
                    self.i = j;
                }
                _ => self.i += 1,
            }
        }
        Ok(self.s[from..self.i].trim().into())
    }
}

/// The `]` that ends the `[` of an inline tag at `i`.
fn tag_end(b: &[u8], i: usize, depth: usize) -> Option<usize> {
    if depth > MAX_DEPTH {
        return None;
    }
    let mut j = i + 1;
    // The tag with its attributes; quotes in text need not be closed.
    let mut code = b.get(j) == Some(&b'-');
    while !code && j < b.len() {
        match b[j] {
            b'(' => j = skip_js(b, j)?,
            b'#' if matches!(b.get(j + 1), Some(b'{')) => j = skip_js(b, j + 1)?,
            b':' if b.get(j + 1) == Some(&b' ') => j += 2,
            b'&' | b'.' | b'#' | b'+' | b':' | b'/' => j += 1,
            b'!' if b.get(j + 1) == Some(&b'=') => code = true,
            b'=' => code = true,
            c if is_word(c) => j += 1,
            _ => break,
        }
    }
    while j < b.len() {
        match b[j] {
            b']' => return Some(j + 1),
            b'"' | b'\'' | b'`' | b'(' | b'[' | b'{' if code => j = skip_js(b, j)?,
            b'\\' if !code => j += 2,
            b'#' if !code && b.get(j + 1) == Some(&b'[') => j = tag_end(b, j + 1, depth + 1)?,
            b'#' | b'!' if !code && b.get(j + 1) == Some(&b'{') => j = skip_js(b, j + 1)?,
            _ => j += 1,
        }
    }
    None
}

fn is_template(name: &str) -> bool {
    let n = name.split(['?', '#']).next().unwrap_or("").to_ascii_lowercase();
    n.ends_with(".pug") || n.ends_with(".jade")
}

fn filter(name: &str, text: &str) -> Result<String, String> {
    match name {
        "cdata" => Ok(format!("<![CDATA[{text}]]>")),
        "verbatim" | "plain" => Ok(text.into()),
        "escape" => Ok(escape(text)),
        "markdown" | "markdown-it" | "marked" => {
            let mut out = String::new();
            pulldown_cmark::html::push_html(&mut out, pulldown_cmark::Parser::new(text));
            Ok(out)
        }
        _ => Err(format!("there is no filter \"{name}\"")),
    }
}

fn parse(name: &str, text: &str, load: &mut dyn FnMut(&str, &str) -> Result<(String, String), String>, depth: usize, used: &mut Used, in_mixin: bool) -> Res<Vec<Node>> {
    let text = text.trim_start_matches('\u{feff}').replace("\r\n", "\n").replace('\r', "\n");
    let mut p = Parser { s: &text, i: 0, file: name.into(), load, depth, used, in_mixin, counted: std::cell::Cell::new((0, 1)) };
    let first = p.next_indent().unwrap_or(0);
    let mut nodes = p.block(first)?;
    // A template that extends another fills in the other's blocks.
    let Some(at) = nodes.iter().position(|n| matches!(n.kind, Kind::Extends(_))) else { return Ok(nodes) };
    let base = nodes.remove(at);
    let fail = |n: &Node, m: &str| Error { file: n.pos.file.to_string(), line: n.pos.line, message: m.into() };
    if at > 0 {
        return Err(fail(&base, "extends must come first"));
    }
    let Kind::Extends(path) = &base.kind else { unreachable!() };
    let (name, text) = p.open(path).map_err(|e| Error { line: base.pos.line, ..e })?;
    let mut page = p.sub(&name, &text)?;
    let (mut front, mut fills) = (Vec::new(), Vec::new());
    sort_parts(nodes, &mut front, &mut fills).map_err(|n| fail(&n, "a template that extends another can only have blocks and mixins at the top"))?;
    for f in fills {
        // A block the layout does not have is not shown.
        fill(&mut page, &f, p.used);
    }
    if p.used.copies > MAX_COPIES {
        return Err(fail(&base, "the page is too large"));
    }
    front.extend(page);
    Ok(front)
}

/// Part a child template into definitions and blocks.
fn sort_parts(nodes: Vec<Node>, front: &mut Vec<Node>, fills: &mut Vec<Node>) -> Result<(), Node> {
    for n in nodes {
        match &n.kind {
            Kind::Mixin { .. } | Kind::Code(_) => front.push(n),
            Kind::Block(..) => fills.push(n),
            Kind::Include => sort_parts(n.children, front, fills)?,
            Kind::Comment(_) => {}
            _ => return Err(n),
        }
    }
    Ok(())
}

fn fill(nodes: &mut [Node], f: &Node, used: &mut Used) {
    let Kind::Block(name, how) = &f.kind else { return };
    for n in nodes {
        if matches!(&n.kind, Kind::Block(m, _) if m == name) {
            if !used.copy(&f.children) {
                return;
            }
            match how {
                How::Replace => n.children = f.children.clone(),
                // The empty piece keeps the texts from being joined as lines.
                How::Append => {
                    n.children.push(Node { kind: Kind::Html(String::new()), pos: f.pos.clone(), children: Vec::new() });
                    n.children.extend(f.children.iter().cloned());
                }
                How::Prepend => {
                    let gap = Node { kind: Kind::Html(String::new()), pos: f.pos.clone(), children: Vec::new() };
                    n.children.splice(0..0, f.children.iter().cloned().chain([gap]));
                }
            }
            continue;
        }
        for v in lists(n) {
            fill(v, f, used);
        }
    }
}

fn count(n: &Node) -> usize {
    let sum = |v: &[Node]| v.iter().map(count).sum::<usize>();
    1 + sum(&n.children)
        + match &n.kind {
            Kind::If(v) => v.iter().map(|b| sum(&b.1)).sum(),
            Kind::Each { other: Some(v), .. } => sum(v),
            Kind::Case(_, v) => v.iter().filter_map(|w| w.1.as_deref()).map(sum).sum(),
            _ => 0,
        }
}

/// All the lists of nodes in a node.
fn lists(n: &mut Node) -> Vec<&mut Vec<Node>> {
    let mut out = vec![&mut n.children];
    match &mut n.kind {
        Kind::If(v) => out.extend(v.iter_mut().map(|b| &mut b.1)),
        Kind::Each { other: Some(v), .. } => out.push(v),
        Kind::Case(_, v) => out.extend(v.iter_mut().filter_map(|w| w.1.as_mut())),
        _ => {}
    }
    out
}

fn put_yield(nodes: &mut [Node], block: &[Node], used: &mut Used) -> bool {
    let mut done = false;
    for n in nodes {
        if matches!(n.kind, Kind::Yield) && n.children.is_empty() {
            if used.copy(block) {
                n.children = block.to_vec();
            }
            done = true;
        } else {
            for v in lists(n) {
                done |= put_yield(v, block, used);
            }
        }
    }
    done
}

/// Without a `yield`: in the last tag that has content.
fn default_place(nodes: &mut Vec<Node>) -> &mut Vec<Node> {
    let last = nodes.iter().rposition(|n| match &n.kind {
        Kind::Include | Kind::Block(..) => true,
        Kind::Tag(t) | Kind::Call { tag: t, .. } => !t.text_only && !n.children.is_empty(),
        Kind::Each { .. } | Kind::While(_) | Kind::Mixin { .. } | Kind::Code(_) => !n.children.is_empty(),
        _ => false,
    });
    match last {
        Some(i) => default_place(&mut nodes[i].children),
        None => nodes,
    }
}

// --- output ---------------------------------------------------------------------------

fn escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

fn quote(s: &str) -> String {
    let mut o = String::with_capacity(s.len() + 2);
    o.push('"');
    for c in s.chars() {
        match c {
            '"' => o.push_str("\\\""),
            '\\' => o.push_str("\\\\"),
            '\n' => o.push_str("\\n"),
            '\r' => o.push_str("\\r"),
            '\u{2028}' => o.push_str("\\u2028"),
            '\u{2029}' => o.push_str("\\u2029"),
            c => o.push(c),
        }
    }
    o.push('"');
    o
}

/// The text of a string literal or number, if `js` is just that.
fn literal(js: &str) -> Option<String> {
    let b = js.as_bytes();
    if matches!(b.first(), Some(b'"' | b'\'' | b'`')) {
        let whole = skip_js(b, 0) == Some(b.len());
        let inner = whole.then(|| &js[1..js.len() - 1])?;
        return (!inner.contains(['\\', '\n']) && !(b[0] == b'`' && inner.contains("${"))).then(|| inner.to_owned());
    }
    (!js.is_empty() && js.len() < 10 && js.bytes().all(|c| c.is_ascii_digit()) && (js == "0" || !js.starts_with('0'))).then(|| js.to_owned())
}

struct Writer {
    code: String,
    html: String,
    scripted: bool,
    terse: bool,
    xml: bool,
    line: (std::rc::Rc<str>, usize),
}

impl Writer {
    /// Turn waiting HTML into code.
    fn flush(&mut self) {
        if !self.html.is_empty() {
            let _ = writeln!(self.code, "$$.put({});", quote(&std::mem::take(&mut self.html)));
        }
    }

    fn js(&mut self, s: &str) {
        self.flush();
        self.scripted = true;
        self.code.push_str(s);
        self.code.push('\n');
    }

    /// Note the place for errors in what follows.
    fn at(&mut self, p: &Pos) {
        if self.line.1 == p.line && self.line.0 == p.file {
            return;
        }
        let file = if self.line.0 == p.file { String::new() } else { format!("$$.file = {};", quote(&p.file)) };
        self.line = (p.file.clone(), p.line);
        self.js(&format!("$$.line = {}; {file}", p.line));
    }

    /// Forget it, where code may be reached in another way.
    fn anywhere(&mut self) {
        self.line = ("".into(), 0);
    }

    fn nodes(&mut self, v: &[Node]) {
        let mut text = false;
        for n in v {
            let line = matches!(n.kind, Kind::Line);
            if line && text {
                self.html.push('\n');
            }
            text = line;
            self.node(n);
        }
    }

    fn body(&mut self, v: &[Node]) {
        self.anywhere();
        self.nodes(v);
        self.flush();
        self.anywhere();
    }

    fn list(attrs: &[Attr]) -> String {
        let one = |a: &Attr| match &a.value {
            Some(v) => format!("[{}, ({v}\n), {}]", quote(&a.name), a.raw),
            None => format!("[{}, true, false]", quote(&a.name)),
        };
        attrs.iter().map(one).collect::<Vec<_>>().join(", ")
    }

    fn more(v: &[String]) -> String {
        v.iter().map(|m| format!("({m}\n)")).collect::<Vec<_>>().join(", ")
    }

    fn attrs(&mut self, t: &Tag, pos: &Pos) {
        // All known already?
        let fixed: Option<Vec<(&str, Option<String>, bool)>> = t.attrs.iter().map(|a| match a.value.as_deref() {
            None | Some("true") => Some((a.name.as_str(), None, false)),
            Some(v) => literal(v).map(|v| (a.name.as_str(), Some(v), a.raw)),
        }).collect();
        let Some(fixed) = fixed.filter(|_| t.more.is_empty()) else {
            self.at(pos);
            let s = format!("$$.attrs([{}], [{}], {});", Self::list(&t.attrs), Self::more(&t.more), self.terse);
            return self.js(&s);
        };
        let text = |v: &str, raw: bool| if raw { v.to_owned() } else { escape(v) };
        let classes: Vec<String> = fixed.iter().filter(|a| a.0 == "class").filter_map(|a| a.1.as_ref().map(|v| text(v, a.2))).filter(|v| !v.is_empty()).collect();
        if !classes.is_empty() {
            let _ = write!(self.html, " class=\"{}\"", classes.join(" "));
        }
        for (i, (k, v, raw)) in fixed.iter().enumerate() {
            // The last of a name counts, at the first one's place.
            if *k == "class" || fixed[..i].iter().any(|a| a.0 == *k) {
                continue;
            }
            let (v, raw) = fixed.iter().rev().find(|a| a.0 == *k).map_or((v, raw), |a| (&a.1, &a.2));
            let _ = match v {
                Some(v) if v.is_empty() && matches!(*k, "id" | "style") => Ok(()),
                Some(v) => write!(self.html, " {k}=\"{}\"", text(v, *raw)),
                None if self.terse => write!(self.html, " {k}"),
                None => write!(self.html, " {k}=\"{k}\""),
            };
        }
    }

    fn node(&mut self, n: &Node) {
        match &n.kind {
            Kind::Html(t) => self.html.push_str(t),
            Kind::Line | Kind::Include | Kind::Yield | Kind::Block(..) => self.nodes(&n.children),
            Kind::Doctype(d) => {
                let known = match d.to_ascii_lowercase().as_str() {
                    "" | "html" | "5" => "<!DOCTYPE html>",
                    "xml" => "<?xml version=\"1.0\" encoding=\"utf-8\" ?>",
                    "transitional" => "<!DOCTYPE html PUBLIC \"-//W3C//DTD XHTML 1.0 Transitional//EN\" \"http://www.w3.org/TR/xhtml1/DTD/xhtml1-transitional.dtd\">",
                    "strict" => "<!DOCTYPE html PUBLIC \"-//W3C//DTD XHTML 1.0 Strict//EN\" \"http://www.w3.org/TR/xhtml1/DTD/xhtml1-strict.dtd\">",
                    "frameset" => "<!DOCTYPE html PUBLIC \"-//W3C//DTD XHTML 1.0 Frameset//EN\" \"http://www.w3.org/TR/xhtml1/DTD/xhtml1-frameset.dtd\">",
                    "1.1" => "<!DOCTYPE html PUBLIC \"-//W3C//DTD XHTML 1.1//EN\" \"http://www.w3.org/TR/xhtml11/DTD/xhtml11.dtd\">",
                    "basic" => "<!DOCTYPE html PUBLIC \"-//W3C//DTD XHTML Basic 1.1//EN\" \"http://www.w3.org/TR/xhtml-basic/xhtml-basic11.dtd\">",
                    "mobile" => "<!DOCTYPE html PUBLIC \"-//WAPFORUM//DTD XHTML Mobile 1.2//EN\" \"http://www.openmobilealliance.org/tech/DTD/xhtml-mobile12.dtd\">",
                    "plist" => "<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">",
                    _ => {
                        let _ = write!(self.html, "<!DOCTYPE {d}>");
                        ""
                    }
                };
                self.html.push_str(known);
            }
            Kind::Comment(t) => {
                let _ = write!(self.html, "<!--{t}-->");
            }
            Kind::Tag(t) => self.tag(t, n),
            Kind::Value { js, raw } => {
                if let Some(v) = literal(js) {
                    self.html.push_str(&if *raw { v } else { escape(&v) });
                } else {
                    self.at(&n.pos);
                    self.js(&format!("$$.text(({js}\n), {raw});"));
                }
            }
            Kind::Code(js) => {
                // `else` must directly follow its `if`.
                if !js.starts_with("else") && !js.starts_with('}') {
                    self.at(&n.pos);
                }
                if n.children.is_empty() {
                    self.js(js);
                } else {
                    self.js(&format!("{js}\n{{"));
                    self.body(&n.children);
                    self.js("}");
                }
            }
            Kind::If(v) => {
                self.at(&n.pos);
                for (i, (c, body)) in v.iter().enumerate() {
                    let open = match c {
                        Some(c) => format!("{}if ({c}\n) {{", if i > 0 { "else " } else { "" }),
                        None => "else {".into(),
                    };
                    self.js(&open);
                    self.body(body);
                    self.js("}");
                }
            }
            Kind::Each { names, of, list, other } => {
                self.at(&n.pos);
                let (names, list) = match of {
                    true => (names.clone(), format!("({list}\n)")),
                    false => (format!("[{names}]"), format!("$$.each({list}\n)")),
                };
                self.js("{ let $$n = 0;");
                self.js(&format!("for (let {names} of {list}) {{ $$n++; {{"));
                self.body(&n.children);
                self.js("} }");
                if let Some(o) = other {
                    self.js("if (!$$n) {");
                    self.body(o);
                    self.js("}");
                }
                self.js("}");
            }
            Kind::While(c) => {
                self.at(&n.pos);
                self.js(&format!("while ({c}\n) {{"));
                self.body(&n.children);
                self.js("}");
            }
            Kind::Case(v, whens) => {
                self.at(&n.pos);
                self.js(&format!("switch ({v}\n) {{"));
                for (w, body) in whens {
                    self.js(&w.as_ref().map_or("default:".into(), |w| format!("case ({w}\n):")));
                    if let Some(b) = body {
                        self.js("{");
                        self.body(b);
                        self.js("break; }");
                    }
                }
                self.js("}");
            }
            Kind::Mixin { name, params } => {
                self.js(&format!("$$.mixins[{}] = function ({params}) {{ const block = this.block, attributes = this.attributes; {{", quote(name)));
                self.body(&n.children);
                self.js("} };");
            }
            Kind::Content => {
                self.js("if (block) block();");
                self.anywhere();
            }
            Kind::Call { tag, args } => {
                self.at(&n.pos);
                let name = if tag.computed { format!("({}\n)", tag.name) } else { quote(&tag.name) };
                self.js(&format!("$$.call({name}, {{ attributes: $$.bag([{}], [{}]), block: ", Self::list(&tag.attrs), Self::more(&tag.more)));
                if n.children.is_empty() {
                    self.js("undefined");
                } else {
                    self.js("() => {");
                    self.body(&n.children);
                    self.js("}");
                }
                self.js(&format!("}}, [{args}\n]);"));
                self.anywhere();
            }
            Kind::Extends(_) => {}
        }
    }

    fn tag(&mut self, t: &Tag, n: &Node) {
        let void = !t.computed && !self.xml && VOID.contains(&t.name.as_str());
        if t.computed {
            self.at(&n.pos);
            self.js(&format!("{{ const $$t = $$.tag({}\n);", t.name));
            self.js("$$.put('<' + $$t);");
        } else {
            let _ = write!(self.html, "<{}", t.name);
        }
        self.attrs(t, &n.pos);
        if t.closed || void {
            self.html.push_str(if void && !t.closed && self.terse { ">" } else { "/>" });
        } else {
            self.html.push('>');
            self.nodes(&n.children);
            if t.computed {
                self.js("$$.put('</' + $$t + '>');");
            } else {
                let _ = write!(self.html, "</{}>", t.name);
            }
        }
        if t.computed {
            self.js("}");
        }
    }
}

fn doctype(nodes: &[Node]) -> Option<&str> {
    nodes.iter().find_map(|n| match &n.kind {
        Kind::Doctype(d) => Some(d.as_str()),
        Kind::Include | Kind::Block(..) => doctype(&n.children),
        _ => None,
    })
}

/// Compile the template `text`; `name` is what `load` gets for paths in it.
pub fn compile(name: &str, text: &str, load: Load) -> Res<Output> {
    let mut used = Used::default();
    let nodes = parse(name, text, load, 0, &mut used, false)?;
    let terse = doctype(&nodes).is_some_and(|d| matches!(d.to_ascii_lowercase().as_str(), "" | "html" | "5"));
    let xml = doctype(&nodes).is_some_and(|d| d.eq_ignore_ascii_case("xml"));
    let mut w = Writer { code: String::new(), html: String::new(), scripted: false, terse, xml, line: ("".into(), 0) };
    w.nodes(&nodes);
    if !w.scripted {
        return Ok(Output::Html(w.html));
    }
    w.flush();
    Ok(Output::Script(w.code))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn with(files: &[(&str, &str)], text: &str) -> Res<Output> {
        compile("main.pug", text, &mut |_, p| files.iter().find(|f| f.0 == p).map(|f| (p.to_owned(), f.1.to_owned())).ok_or("missing".into()))
    }

    fn html(text: &str) -> String {
        match with(&[], text) {
            Ok(Output::Html(h)) => h,
            o => panic!("{o:?}"),
        }
    }

    #[test]
    fn tags() {
        assert_eq!(html("doctype html\nhtml\n  body\n    h1.a.b#c Hi\n    img(src='x')\n    br"), "<!DOCTYPE html><html><body><h1 class=\"a b\" id=\"c\">Hi</h1><img src=\"x\"><br></body></html>");
        assert_eq!(html("ul\n\tli: a(href=\"/?a&b\" title='q'\n\t  data-x) #[b.c x] y\n\t.z"), "<ul><li><a href=\"/?a&amp;b\" title=\"q\" data-x=\"data-x\"><b class=\"c\">x</b> y</a></li><div class=\"z\"></div></ul>");
    }

    #[test]
    fn text() {
        assert_eq!(html("p\n  | a\n  | b\n  <i>c</i>\nscript.\n  if (a < 1)\n    b()\n\n//- no\n   no\n// yes"), "<p>a\nb\n<i>c</i></p><script>if (a < 1)\n  b()\n</script><!-- yes-->");
        assert_eq!(html("p \\#{a} #{'<'} !{'<'}"), "<p>#{a} &lt; <</p>");
    }

    #[test]
    fn files() {
        let layout = ("layout.pug", "html\n  block head\n    title T\n  body\n    block content\n    block foot\n      | f");
        let out = with(&[layout, ("part.pug", "p part\nyield")], "extends layout\nblock content\n  include part\n    b in\nappend foot\n  | g");
        assert_eq!(out, Ok(Output::Html("<html><title>T</title><body><p>part</p><b>in</b>fg</body></html>".into())));
        assert!(with(&[("a.pug", "include a")], "include a").unwrap_err().message.contains("too many"));
        assert_eq!(with(&[("a.pug", "p\n  p\n +")], "\ninclude a").unwrap_err().file, "a.pug");
        assert_eq!(with(&[], "p\n\ninclude b").unwrap_err().line, 3);
    }

    #[test]
    fn hostile() {
        for s in ["(", "[", "#[", "`${", "a: ", "#[a: "] {
            for start in ["", "p= ", "p ", "p(a=", "- "] {
                let _ = with(&[], &(start.to_owned() + &s.repeat(100_000)));
            }
        }
        let deep: String = (0..3000).map(|i| " ".repeat(i) + "a\n").collect();
        assert!(with(&[], &deep).is_err());
        let bomb: String = (0..40).map(|i| " ".repeat(i) + "include y\n").collect();
        assert!(with(&[("y.pug", &"yield\n".repeat(20))], &bomb).unwrap_err().message.contains("too large"));
        let long = "p a\n".repeat(100_000);
        assert!(with(&[], &long).is_ok());
    }
}
