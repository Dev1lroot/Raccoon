// SPDX-License-Identifier: AGPL-3.0-or-later
//! Arena-backed DOM.
//!
//! Nodes live in a single `Vec` and refer to each other by `NodeId` index, so
//! the tree has no reference cycles and is freed in one go when the
//! `Document` is dropped.

use std::fmt;

#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct NodeId(pub u32);

impl NodeId {
    pub const ROOT: NodeId = NodeId(0);
    #[inline]
    pub fn idx(self) -> usize {
        self.0 as usize
    }
}

impl fmt::Debug for NodeId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "#{}", self.0)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Attr {
    pub name: String,
    pub value: String,
}

#[derive(Debug, Clone)]
pub struct ElementData {
    /// Lower-case local name.
    pub name: String,
    pub attrs: Vec<Attr>,
    /// Cached `class` attribute split on whitespace.
    pub classes: Vec<String>,
    pub id: Option<String>,
}

impl ElementData {
    pub fn new(name: String, attrs: Vec<Attr>) -> Self {
        let mut e = ElementData { name, attrs, classes: Vec::new(), id: None };
        e.refresh_cache();
        e
    }

    pub fn refresh_cache(&mut self) {
        self.classes = self
            .attr("class")
            .map(|c| c.split_ascii_whitespace().map(str::to_owned).collect())
            .unwrap_or_default();
        self.id = self.attr("id").map(str::to_owned);
    }

    pub fn attr(&self, name: &str) -> Option<&str> {
        self.attrs.iter().find(|a| a.name == name).map(|a| a.value.as_str())
    }

    pub fn has_class(&self, c: &str) -> bool {
        self.classes.iter().any(|x| x == c)
    }
}

#[derive(Debug, Clone)]
pub enum NodeData {
    Document,
    Doctype(String),
    Element(ElementData),
    Text(String),
    Comment(String),
}

#[derive(Debug, Clone)]
pub struct Node {
    pub parent: Option<NodeId>,
    pub children: Vec<NodeId>,
    pub data: NodeData,
}

#[derive(Debug, Clone)]
pub struct Document {
    pub nodes: Vec<Node>,
}

impl Default for Document {
    fn default() -> Self {
        Self::new()
    }
}

impl Document {
    /// Quirks mode (HTML §13.2.6.4.1): no doctype, or a legacy one.
    /// Limited-quirks doctypes count as standards mode here.
    pub fn quirks(&self) -> bool {
        let dt = self.nodes[0].children.iter().find_map(|&c| match &self.nodes[c.idx()].data {
            NodeData::Doctype(d) => Some(d.to_ascii_lowercase()),
            _ => None,
        });
        let Some(d) = dt else { return true };
        let d = d.trim();
        let name = d.split_whitespace().next().unwrap_or("");
        if name != "html" {
            return true;
        }
        let quoted: Vec<&str> = d.split(|c| c == '"' || c == '\'').skip(1).step_by(2).collect();
        let (public, system) = if d.contains(" public") { (quoted.first().copied(), quoted.get(1).copied()) } else { (None, quoted.first().copied()) };
        if system == Some("http://www.ibm.com/data/dtd/v11/ibmxhtml1-transitional.dtd") {
            return true;
        }
        let Some(p) = public else { return false };
        const LEGACY: &[&str] = &[
            "+//silmaril//dtd html pro v0r11 19970101//", "-//as//dtd html 3.0 aswedit + extensions//",
            "-//advasoft ltd//dtd html 3.0 aswedit + extensions//", "-//ietf//dtd html 2.0", "-//ietf//dtd html 3",
            "-//ietf//dtd html level ", "-//ietf//dtd html strict", "-//ietf//dtd html//", "-//metrius//dtd metrius presentational//",
            "-//microsoft//dtd internet explorer ", "-//netscape comm. corp.//dtd html//", "-//netscape comm. corp.//dtd strict html//",
            "-//o'reilly and associates//dtd html ", "-//sq//dtd html 2.0 hotmetal + extensions//",
            "-//softquad software//dtd hotmetal pro ", "-//softquad//dtd hotmetal pro ", "-//spyglass//dtd html 2.0 extended//",
            "-//sun microsystems corp.//dtd hotjava html//", "-//sun microsystems corp.//dtd hotjava strict html//",
            "-//w3c//dtd html 3 1995-03-24//", "-//w3c//dtd html 3.2", "-//w3c//dtd html 4.0 frameset//",
            "-//w3c//dtd html 4.0 transitional//", "-//w3c//dtd html experimental 19960712//", "-//w3c//dtd html experimental 970421//",
            "-//w3c//dtd w3 html//", "-//w3o//dtd w3 html 3.0//", "-//webtechs//dtd mozilla html 2.0//", "-//webtechs//dtd mozilla html//",
        ];
        if matches!(p, "-//w3o//dtd w3 html strict 3.0//en//" | "-/w3c/dtd html 4.0 transitional/en" | "html") || LEGACY.iter().any(|l| p.starts_with(l)) {
            return true;
        }
        system.is_none() && (p.starts_with("-//w3c//dtd html 4.01 frameset//") || p.starts_with("-//w3c//dtd html 4.01 transitional//"))
    }

    pub fn new() -> Self {
        Document {
            nodes: vec![Node { parent: None, children: Vec::new(), data: NodeData::Document }],
        }
    }

    pub fn node(&self, id: NodeId) -> &Node {
        &self.nodes[id.idx()]
    }

    pub fn node_mut(&mut self, id: NodeId) -> &mut Node {
        &mut self.nodes[id.idx()]
    }

    pub fn create(&mut self, data: NodeData) -> NodeId {
        let id = NodeId(self.nodes.len() as u32);
        self.nodes.push(Node { parent: None, children: Vec::new(), data });
        id
    }

    pub fn append(&mut self, parent: NodeId, child: NodeId) {
        if let Some(old) = self.nodes[child.idx()].parent {
            self.nodes[old.idx()].children.retain(|c| *c != child);
        }
        self.nodes[child.idx()].parent = Some(parent);
        self.nodes[parent.idx()].children.push(child);
    }

    /// Append text, merging with a preceding text node.
    pub fn append_text(&mut self, parent: NodeId, text: &str) {
        if let Some(&last) = self.nodes[parent.idx()].children.last() {
            if let NodeData::Text(t) = &mut self.nodes[last.idx()].data {
                t.push_str(text);
                return;
            }
        }
        let id = self.create(NodeData::Text(text.to_owned()));
        self.append(parent, id);
    }

    pub fn element(&self, id: NodeId) -> Option<&ElementData> {
        match &self.nodes[id.idx()].data {
            NodeData::Element(e) => Some(e),
            _ => None,
        }
    }

    pub fn tag_name(&self, id: NodeId) -> Option<&str> {
        self.element(id).map(|e| e.name.as_str())
    }

    pub fn parent_element(&self, id: NodeId) -> Option<NodeId> {
        let p = self.nodes[id.idx()].parent?;
        self.element(p).map(|_| p)
    }

    /// Element siblings before `id`, nearest first.
    pub fn prev_element_siblings(&self, id: NodeId) -> impl Iterator<Item = NodeId> + '_ {
        let siblings: &[NodeId] = match self.nodes[id.idx()].parent {
            Some(p) => &self.nodes[p.idx()].children,
            None => &[],
        };
        let pos = siblings.iter().position(|c| *c == id).unwrap_or(0);
        siblings[..pos].iter().rev().copied().filter(move |c| self.element(*c).is_some())
    }

    pub fn next_element_siblings(&self, id: NodeId) -> impl Iterator<Item = NodeId> + '_ {
        let siblings: &[NodeId] = match self.nodes[id.idx()].parent {
            Some(p) => &self.nodes[p.idx()].children,
            None => &[],
        };
        let pos = siblings.iter().position(|c| *c == id).map(|p| p + 1).unwrap_or(siblings.len());
        siblings[pos..].iter().copied().filter(move |c| self.element(*c).is_some())
    }

    /// Depth-first pre-order traversal starting at `root`.
    pub fn descendants(&self, root: NodeId) -> Vec<NodeId> {
        let mut out = Vec::new();
        let mut stack = vec![root];
        while let Some(n) = stack.pop() {
            out.push(n);
            for &c in self.nodes[n.idx()].children.iter().rev() {
                stack.push(c);
            }
        }
        out
    }

    pub fn find_element(&self, name: &str) -> Option<NodeId> {
        self.descendants(NodeId::ROOT)
            .into_iter()
            .find(|&n| self.tag_name(n) == Some(name))
    }

    pub fn elements_by_tag(&self, name: &str) -> Vec<NodeId> {
        self.descendants(NodeId::ROOT)
            .into_iter()
            .filter(|&n| self.tag_name(n) == Some(name))
            .collect()
    }

    pub fn text_content(&self, id: NodeId) -> String {
        let mut s = String::new();
        for n in self.descendants(id) {
            if let NodeData::Text(t) = &self.nodes[n.idx()].data {
                s.push_str(t);
            }
        }
        s
    }

    pub fn title(&self) -> Option<String> {
        let t = self.find_element("title")?;
        let s = self.text_content(t);
        let s = s.split_whitespace().collect::<Vec<_>>().join(" ");
        if s.is_empty() {
            None
        } else {
            Some(s)
        }
    }

    pub fn html_element(&self) -> Option<NodeId> {
        self.nodes[0].children.iter().copied().find(|&c| self.tag_name(c) == Some("html"))
    }

    // ------------------------------------------------------------------
    // Mutation (used by scripts). Detached nodes stay in the arena until the
    // document is dropped, so a NodeId held by script never dangles.
    // ------------------------------------------------------------------

    /// Detach `child` from its parent.
    pub fn remove(&mut self, child: NodeId) {
        if let Some(p) = self.nodes[child.idx()].parent.take() {
            self.nodes[p.idx()].children.retain(|c| *c != child);
        }
    }

    /// Whether `a` is `b` or one of its ancestors.
    pub fn is_inclusive_ancestor(&self, a: NodeId, b: NodeId) -> bool {
        let mut cur = Some(b);
        while let Some(n) = cur {
            if n == a {
                return true;
            }
            cur = self.nodes[n.idx()].parent;
        }
        false
    }

    /// Insert `child` into `parent` before `reference` (append when `None`
    /// or not a child). Refuses to create cycles.
    pub fn insert_before(&mut self, parent: NodeId, child: NodeId, reference: Option<NodeId>) -> bool {
        if self.is_inclusive_ancestor(child, parent) {
            return false;
        }
        self.remove(child);
        self.nodes[child.idx()].parent = Some(parent);
        let kids = &mut self.nodes[parent.idx()].children;
        match reference.and_then(|r| kids.iter().position(|c| *c == r)) {
            Some(pos) => kids.insert(pos, child),
            None => kids.push(child),
        }
        true
    }

    pub fn set_attr(&mut self, id: NodeId, name: &str, value: &str) {
        if let NodeData::Element(e) = &mut self.nodes[id.idx()].data {
            match e.attrs.iter_mut().find(|a| a.name == name) {
                Some(a) => a.value = value.to_owned(),
                None => e.attrs.push(Attr { name: name.to_owned(), value: value.to_owned() }),
            }
            if name == "class" || name == "id" {
                e.refresh_cache();
            }
        }
    }

    pub fn remove_attr(&mut self, id: NodeId, name: &str) {
        if let NodeData::Element(e) = &mut self.nodes[id.idx()].data {
            e.attrs.retain(|a| a.name != name);
            if name == "class" || name == "id" {
                e.refresh_cache();
            }
        }
    }

    /// Replace all children of `id` with a single text node (textContent setter).
    pub fn set_text_content(&mut self, id: NodeId, text: &str) {
        match &mut self.nodes[id.idx()].data {
            NodeData::Text(t) | NodeData::Comment(t) => {
                *t = text.to_owned();
                return;
            }
            _ => {}
        }
        for c in std::mem::take(&mut self.nodes[id.idx()].children) {
            self.nodes[c.idx()].parent = None;
        }
        if !text.is_empty() {
            let t = self.create(NodeData::Text(text.to_owned()));
            self.append(id, t);
        }
    }

    /// Deep or shallow copy of `id` (detached).
    pub fn clone_node(&mut self, id: NodeId, deep: bool) -> NodeId {
        let data = self.nodes[id.idx()].data.clone();
        let copy = self.create(data);
        if deep {
            for c in self.nodes[id.idx()].children.clone() {
                let cc = self.clone_node(c, true);
                self.append(copy, cc);
            }
        }
        copy
    }

    /// Move every child of `src`'s fragment into `parent` before `reference`.
    pub fn adopt_children(&mut self, src: NodeId, parent: NodeId, reference: Option<NodeId>) {
        for c in self.nodes[src.idx()].children.clone() {
            self.insert_before(parent, c, reference);
        }
    }

    /// Deep-copy `node` from another document into this one (detached).
    pub fn import(&mut self, other: &Document, node: NodeId) -> NodeId {
        let copy = self.create(other.node(node).data.clone());
        for &c in &other.node(node).children {
            let cc = self.import(other, c);
            self.append(copy, cc);
        }
        copy
    }

    /// Serialize `id` (outerHTML) or its children (innerHTML).
    pub fn serialize(&self, id: NodeId, include_self: bool) -> String {
        let mut out = String::new();
        if include_self {
            self.serialize_into(id, &mut out, false);
        } else {
            let svg = self.in_svg(id);
            for &c in &self.nodes[id.idx()].children {
                self.serialize_into(c, &mut out, svg);
            }
        }
        out
    }

    fn in_svg(&self, id: NodeId) -> bool {
        let mut cur = Some(id);
        while let Some(n) = cur {
            if self.tag_name(n) == Some("svg") {
                return true;
            }
            cur = self.parent_element(n);
        }
        false
    }

    fn serialize_into(&self, id: NodeId, out: &mut String, svg: bool) {
        match &self.nodes[id.idx()].data {
            NodeData::Document => {
                for &c in &self.nodes[id.idx()].children {
                    self.serialize_into(c, out, false);
                }
            }
            NodeData::Doctype(d) => {
                out.push_str("<!DOCTYPE ");
                out.push_str(d);
                out.push('>');
            }
            NodeData::Comment(c) => {
                out.push_str("<!--");
                out.push_str(c);
                out.push_str("-->");
            }
            NodeData::Text(t) => {
                let raw = self
                    .parent_element(id)
                    .and_then(|p| self.tag_name(p))
                    .map_or(false, |n| matches!(n, "style" | "script" | "xmp" | "iframe" | "noembed" | "noframes" | "plaintext" | "noscript"));
                if raw && !svg {
                    out.push_str(t);
                } else {
                    escape(t, false, out);
                }
            }
            NodeData::Element(e) => {
                let svg = svg || e.name == "svg";
                let name = if svg { svg_tag_case(&e.name) } else { &e.name };
                out.push('<');
                out.push_str(name);
                for a in &e.attrs {
                    out.push(' ');
                    out.push_str(if svg { svg_attr_case(&a.name) } else { &a.name });
                    out.push_str("=\"");
                    escape(&a.value, true, out);
                    out.push('"');
                }
                let kids = &self.nodes[id.idx()].children;
                if svg && kids.is_empty() {
                    out.push_str("/>");
                    return;
                }
                out.push('>');
                if !svg && is_void(&e.name) {
                    return;
                }
                for &c in kids {
                    self.serialize_into(c, out, svg);
                }
                out.push_str("</");
                out.push_str(name);
                out.push('>');
            }
        }
    }

    /// Debug dump of the tree.
    pub fn dump(&self) -> String {
        let mut out = String::new();
        self.dump_into(NodeId::ROOT, 0, &mut out);
        out
    }

    fn dump_into(&self, id: NodeId, depth: usize, out: &mut String) {
        let pad = "  ".repeat(depth);
        match &self.node(id).data {
            NodeData::Document => out.push_str("#document\n"),
            NodeData::Doctype(d) => out.push_str(&format!("{pad}<!DOCTYPE {d}>\n")),
            NodeData::Element(e) => {
                out.push_str(&format!("{pad}<{}", e.name));
                for a in &e.attrs {
                    out.push_str(&format!(" {}=\"{}\"", a.name, a.value));
                }
                out.push_str(">\n");
            }
            NodeData::Text(t) => out.push_str(&format!("{pad}{:?}\n", t)),
            NodeData::Comment(c) => out.push_str(&format!("{pad}<!--{c}-->\n")),
        }
        for &c in &self.node(id).children {
            self.dump_into(c, depth + 1, out);
        }
    }
}

pub fn is_void(name: &str) -> bool {
    matches!(
        name,
        "area" | "base" | "br" | "col" | "embed" | "hr" | "img" | "input" | "link" | "meta" | "source" | "track" | "wbr" | "param" | "keygen"
    )
}

fn escape(s: &str, attr: bool, out: &mut String) {
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' if !attr => out.push_str("&lt;"),
            '>' if !attr => out.push_str("&gt;"),
            '"' if attr => out.push_str("&quot;"),
            '\u{a0}' => out.push_str("&nbsp;"),
            c => out.push(c),
        }
    }
}

/// The HTML parser lower-cases names; SVG is case-sensitive.
pub fn svg_tag_case(name: &str) -> &str {
    const TAGS: &[&str] = &[
        "altGlyph", "altGlyphDef", "altGlyphItem", "animateColor", "animateMotion", "animateTransform", "clipPath", "feBlend",
        "feColorMatrix", "feComponentTransfer", "feComposite", "feConvolveMatrix", "feDiffuseLighting", "feDisplacementMap",
        "feDistantLight", "feDropShadow", "feFlood", "feFuncA", "feFuncB", "feFuncG", "feFuncR", "feGaussianBlur", "feImage",
        "feMerge", "feMergeNode", "feMorphology", "feOffset", "fePointLight", "feSpecularLighting", "feSpotLight", "feTile",
        "feTurbulence", "foreignObject", "glyphRef", "linearGradient", "radialGradient", "textPath",
    ];
    TAGS.iter().find(|t| t.eq_ignore_ascii_case(name)).copied().unwrap_or(name)
}

pub fn svg_attr_case(name: &str) -> &str {
    const ATTRS: &[&str] = &[
        "attributeName", "attributeType", "baseFrequency", "baseProfile", "calcMode", "clipPathUnits", "diffuseConstant",
        "edgeMode", "filterUnits", "glyphRef", "gradientTransform", "gradientUnits", "kernelMatrix", "kernelUnitLength",
        "keyPoints", "keySplines", "keyTimes", "lengthAdjust", "limitingConeAngle", "markerHeight", "markerUnits", "markerWidth",
        "maskContentUnits", "maskUnits", "numOctaves", "pathLength", "patternContentUnits", "patternTransform", "patternUnits",
        "pointsAtX", "pointsAtY", "pointsAtZ", "preserveAlpha", "preserveAspectRatio", "primitiveUnits", "refX", "refY",
        "repeatCount", "repeatDur", "requiredExtensions", "requiredFeatures", "specularConstant", "specularExponent",
        "spreadMethod", "startOffset", "stdDeviation", "stitchTiles", "surfaceScale", "systemLanguage", "tableValues",
        "targetX", "targetY", "textLength", "viewBox", "viewTarget", "xChannelSelector", "yChannelSelector", "zoomAndPan",
    ];
    ATTRS.iter().find(|t| t.eq_ignore_ascii_case(name)).copied().unwrap_or(name)
}
