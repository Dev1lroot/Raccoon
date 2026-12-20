// SPDX-License-Identifier: AGPL-3.0-or-later
//! Data the developer tools show: console messages, network requests and
//! DOM nodes. Each tab's content thread keeps the last few hundred console
//! messages and requests (so a panel opened after the page loaded still
//! sees them) and streams new ones while a panel is attached. The panel
//! itself is drawn by the browser (`browser/devtools_ui.rs`).

/// How many console messages and requests a tab keeps.
pub const MAX_ENTRIES: usize = 500;
/// Longest console message kept, in bytes.
pub const MAX_TEXT: usize = 8 << 10;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConsoleLevel {
    Log,
    Warn,
    Error,
    /// Code typed into the console.
    Input,
    /// The value it evaluated to.
    Result,
}

#[derive(Debug, Clone)]
pub struct ConsoleEntry {
    pub level: ConsoleLevel,
    pub text: String,
}

impl ConsoleEntry {
    pub fn new(level: ConsoleLevel, text: impl Into<String>) -> Self {
        let mut text: String = text.into();
        // Stacks end with a newline; the panel shows no empty last line.
        let trimmed = text.trim_end().len();
        text.truncate(trimmed);
        if text.len() > MAX_TEXT {
            let mut cut = MAX_TEXT;
            while !text.is_char_boundary(cut) {
                cut -= 1;
            }
            text.truncate(cut);
            text.push('…');
        }
        ConsoleEntry { level, text }
    }
}

#[derive(Debug, Clone)]
pub struct NetEntry {
    pub method: String,
    pub url: String,
    /// document, stylesheet, script, img, font, fetch
    pub kind: &'static str,
    /// 0 when the request failed.
    pub status: u16,
    pub mime: String,
    pub size: usize,
    pub ms: u32,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DomKind {
    Element,
    Text,
    Comment,
    Doctype,
    ShadowRoot,
}

/// One node of the DOM as the inspector shows it.
#[derive(Debug, Clone)]
pub struct DomLine {
    pub id: i64,
    pub kind: DomKind,
    /// Element name, or the text of other nodes (shortened).
    pub name: String,
    pub attrs: Vec<(String, String)>,
    pub has_children: bool,
    /// An element whose only content is a short text: that text, shown on
    /// the element's own line (as Firefox does).
    pub inline_text: Option<String>,
}

/// Elements whose end tag is never written.
pub fn is_void(name: &str) -> bool {
    matches!(name, "area" | "base" | "br" | "col" | "embed" | "hr" | "img" | "input" | "link" | "meta" | "source" | "track" | "wbr")
}

/// Shortens `s` to at most `max` characters (with an ellipsis).
pub fn shorten(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        return s.to_owned();
    }
    let mut o: String = s.chars().take(max).collect();
    o.push('…');
    o
}

/// The children of `parent` (`None`: the document) for the inspector.
/// Whitespace-only text is left out, as in Firefox.
pub fn dom_children(doc: &raccoon_engine::dom::Document, parent: Option<raccoon_engine::dom::NodeId>) -> Vec<DomLine> {
    use raccoon_engine::dom::{NodeData, NodeId};
    let p = parent.unwrap_or(NodeId::ROOT);
    if p.0 as usize >= doc.nodes.len() {
        return Vec::new();
    }
    let visible = |c: NodeId| match &doc.node(c).data {
        NodeData::Text(t) => !t.trim().is_empty(),
        _ => true,
    };
    let mut out = Vec::new();
    if let Some(&root) = doc.shadow.get(&p) {
        out.push(DomLine { id: root.0 as i64, kind: DomKind::ShadowRoot, name: "#shadow-root".into(), attrs: Vec::new(), has_children: doc.node(root).children.iter().any(|&c| visible(c)), inline_text: None });
    }
    for &c in &doc.node(p).children {
        let n = doc.node(c);
        let line = match &n.data {
            NodeData::Element(e) => {
                let kids: Vec<NodeId> = n.children.iter().copied().filter(|&x| visible(x)).collect();
                let shadow = doc.shadow.contains_key(&c);
                let inline_text = match (kids.as_slice(), shadow) {
                    ([only], false) => match &doc.node(*only).data {
                        NodeData::Text(t) => Some(collapse(t)).filter(|t| t.chars().count() <= 80),
                        _ => None,
                    },
                    _ => None,
                };
                DomLine {
                    id: c.0 as i64,
                    kind: DomKind::Element,
                    name: e.name.clone(),
                    attrs: e.attrs.iter().take(32).map(|a| (a.name.clone(), shorten(&a.value, 300))).collect(),
                    has_children: (!kids.is_empty() && inline_text.is_none()) || shadow,
                    inline_text,
                }
            }
            NodeData::Text(t) if !t.trim().is_empty() => DomLine { id: c.0 as i64, kind: DomKind::Text, name: shorten(&collapse(t), 400), attrs: Vec::new(), has_children: false, inline_text: None },
            NodeData::Comment(t) => DomLine { id: c.0 as i64, kind: DomKind::Comment, name: shorten(&t.replace(['\n', '\r', '\t'], " "), 300), attrs: Vec::new(), has_children: false, inline_text: None },
            NodeData::Doctype(d) => DomLine { id: c.0 as i64, kind: DomKind::Doctype, name: d.clone(), attrs: Vec::new(), has_children: false, inline_text: None },
            _ => continue,
        };
        out.push(line);
        if out.len() >= 2000 {
            break;
        }
    }
    out
}

/// Text with runs of whitespace collapsed to one space (and trimmed).
fn collapse(t: &str) -> String {
    t.split_whitespace().collect::<Vec<_>>().join(" ")
}
