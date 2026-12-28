// SPDX-License-Identifier: AGPL-3.0-or-later
//! Box tree construction: styled DOM -> `LayoutBox` tree.

use crate::values::Len;
use std::sync::Arc;

use crate::dom::{Document, NodeData, NodeId};
use crate::font::{FaceStyle, FontContext};
use crate::layout::*;
use crate::style::*;
use crate::values::Color;

enum Item {
    Block(LayoutBox),
    Text(String, Arc<ComputedStyle>, NodeId),
    Start(Arc<ComputedStyle>, Option<NodeId>),
    End,
    Atomic(LayoutBox),
    Float(LayoutBox),
    Abs(LayoutBox),
    Br,
}

impl Item {
    fn is_meaningful(&self) -> bool {
        match self {
            Item::Text(t, s, _) => {
                if s.white_space.collapses_spaces() {
                    t.chars().any(|c| !matches!(c, ' ' | '\t' | '\n' | '\r' | '\x0c'))
                } else {
                    !t.is_empty()
                }
            }
            Item::Start(..) | Item::End => false,
            _ => true,
        }
    }
}

pub struct Builder<'a> {
    pub doc: &'a Document,
    pub styles: &'a Styles,
    pub fonts: &'a mut FontContext,
    pub resolve_url: &'a dyn Fn(&str) -> Option<String>,
    /// Inline `<svg>` elements rendered as images.
    pub svg_urls: &'a std::collections::HashMap<NodeId, String>,
    /// Caption text shown over `<video>` elements.
    pub captions: &'a std::collections::HashMap<NodeId, String>,
    /// The text field being edited: (field, anchor, focus) in chars.
    pub edit: Option<(NodeId, usize, usize)>,
}

fn anon_style(parent: &ComputedStyle, display: Display) -> Arc<ComputedStyle> {
    let mut s = ComputedStyle::inherit_from(parent);
    s.display = display;
    s.text_decoration = parent.text_decoration;
    Arc::new(s)
}

/// Attribute the browser puts on a playing `<video>` or a `<canvas>`: the
/// image key of its current frame.
pub const MEDIA_FRAME_ATTR: &str = "data-raccoon-frame";

fn is_replaced_element(name: &str) -> bool {
    matches!(name, "img" | "video" | "canvas" | "iframe" | "embed" | "object" | "svg" | "audio" | "math")
}

fn is_form_control(name: &str) -> bool {
    matches!(name, "input" | "select" | "textarea" | "progress" | "meter")
}

/// Browsers' default accent colour for checked boxes, sliders and bars.
const ACCENT: Color = Color::rgb(0x00, 0x75, 0xff);

/// `#rgb` / `#rrggbb` (the value format of `<input type=color>`).
fn parse_hex_color(v: &str) -> Option<Color> {
    let h = v.trim().strip_prefix('#')?;
    let d = |i: usize, n: usize| u8::from_str_radix(h.get(i..i + n)?, 16).ok();
    match h.len() {
        6 => Some(Color::rgb(d(0, 2)?, d(2, 2)?, d(4, 2)?)),
        3 => Some(Color::rgb(d(0, 1)? * 17, d(1, 1)? * 17, d(2, 1)? * 17)),
        _ => None,
    }
}

fn to_roman(mut n: u32, upper: bool) -> String {
    const T: [(u32, &str); 13] = [
        (1000, "m"), (900, "cm"), (500, "d"), (400, "cd"), (100, "c"), (90, "xc"), (50, "l"),
        (40, "xl"), (10, "x"), (9, "ix"), (5, "v"), (4, "iv"), (1, "i"),
    ];
    let mut s = String::new();
    if n == 0 || n > 3999 {
        return n.to_string();
    }
    for (v, r) in T {
        while n >= v {
            s.push_str(r);
            n -= v;
        }
    }
    if upper {
        s.to_uppercase()
    } else {
        s
    }
}

fn to_alpha(n: u32, upper: bool, greek: bool) -> String {
    if n == 0 {
        return "0".into();
    }
    let (base, first) = if greek { (24u32, 'α' as u32) } else { (26u32, if upper { 'A' as u32 } else { 'a' as u32 }) };
    let mut n = n;
    let mut v = Vec::new();
    while n > 0 {
        n -= 1;
        let mut c = first + n % base;
        if greek && c >= 'ς' as u32 {
            c += 1; // skip final sigma
        }
        v.push(char::from_u32(c).unwrap_or('?'));
        n /= base;
    }
    v.iter().rev().collect()
}

pub fn marker_text(ls: ListStyle, n: u32) -> Option<String> {
    Some(match ls {
        ListStyle::None | ListStyle::Disc | ListStyle::Circle | ListStyle::Square => return None,
        ListStyle::Decimal => format!("{n}."),
        ListStyle::DecimalLeadingZero => format!("{n:02}."),
        ListStyle::LowerAlpha => format!("{}.", to_alpha(n, false, false)),
        ListStyle::UpperAlpha => format!("{}.", to_alpha(n, true, false)),
        ListStyle::LowerGreek => format!("{}.", to_alpha(n, false, true)),
        ListStyle::LowerRoman => format!("{}.", to_roman(n, false)),
        ListStyle::UpperRoman => format!("{}.", to_roman(n, true)),
        ListStyle::DisclosureOpen => "▾".into(),
        ListStyle::DisclosureClosed => "▸".into(),
    })
}

impl<'a> Builder<'a> {
    pub fn build_root(&mut self) -> Option<LayoutBox> {
        let html = self.doc.html_element()?;
        let style = self.styles.get(html)?.clone();
        Some(self.build_box(html, style))
    }

    fn propagates_overflow(&self, node: NodeId) -> bool {
        let Some(html) = self.doc.html_element() else { return false };
        if node == html {
            return true;
        }
        self.doc.tag_name(node) == Some("body")
            && self.doc.parent_element(node) == Some(html)
            && self.styles.get(html).map_or(true, |s| s.overflow == Overflow::Visible)
    }

    /// A checkbox or radio button.
    fn is_tick(&self, node: NodeId) -> bool {
        let ty = self.doc.element(node).and_then(|e| e.attr("type")).unwrap_or("");
        ty.eq_ignore_ascii_case("checkbox") || ty.eq_ignore_ascii_case("radio")
    }

    fn kind_for(&self, node: NodeId, style: &ComputedStyle) -> BoxKind {
        let name = self.doc.tag_name(node).unwrap_or("");
        if name == "img" || (name == "input" && self.doc.element(node).and_then(|e| e.attr("type")).map_or(false, |t| t.eq_ignore_ascii_case("image"))) {
            let src = self.doc.element(node).and_then(|e| e.attr("src")).and_then(|s| (self.resolve_url)(s.trim()));
            return BoxKind::Image { url: src };
        }
        if name == "video" {
            // The current frame while playing (set by the browser), else the poster.
            let e = self.doc.element(node);
            if let Some(frame) = e.and_then(|e| e.attr(MEDIA_FRAME_ATTR)) {
                return BoxKind::Image { url: Some(frame.to_owned()) };
            }
            if let Some(p) = e.and_then(|e| e.attr("poster")).and_then(|s| (self.resolve_url)(s.trim())) {
                return BoxKind::Image { url: Some(p) };
            }
            return BoxKind::Replaced;
        }
        if name == "canvas" {
            // Drawn on (the browser names the image), or still empty.
            return match self.doc.element(node).and_then(|e| e.attr(MEDIA_FRAME_ATTR)) {
                Some(f) => BoxKind::Image { url: Some(f.to_owned()) },
                None => BoxKind::Replaced,
            };
        }
        if is_replaced_element(name) {
            if name == "svg" {
                return BoxKind::Image { url: self.svg_urls.get(&node).cloned() };
            }
            if name == "object" || name == "embed" {
                return BoxKind::Replaced;
            }
            return BoxKind::Replaced;
        }
        match style.display {
            // The text of a form control is not a flex item, whatever the
            // display (Google's search box is a `display: flex` textarea).
            Display::Flex | Display::InlineFlex | Display::Grid | Display::InlineGrid if is_form_control(name) && !(name == "input" && style.appearance_none && self.is_tick(node)) => BoxKind::Block,
            Display::Flex | Display::InlineFlex => BoxKind::Flex,
            Display::Grid | Display::InlineGrid => BoxKind::Grid,
            Display::Table | Display::InlineTable => BoxKind::Table,
            Display::TableRow => BoxKind::TableRow,
            Display::TableCell => {
                let e = self.doc.element(node);
                let get = |n: &str| e.and_then(|e| e.attr(n)).and_then(|v| v.trim().parse::<u32>().ok()).unwrap_or(1).max(1);
                BoxKind::TableCell { colspan: get("colspan"), rowspan: get("rowspan") }
            }
            Display::TableCaption => BoxKind::Caption,
            _ => BoxKind::Block,
        }
    }

    fn build_box(&mut self, node: NodeId, style: Arc<ComputedStyle>) -> LayoutBox {
        // CSS Overflow §3.3: the root's `overflow` (or body's, when the
        // root's is `visible`) applies to the viewport, not to the element
        // itself, so neither box clips its (often absolutely positioned)
        // content.
        let style = if style.overflow != Overflow::Visible && self.propagates_overflow(node) {
            let mut s2 = (*style).clone();
            s2.overflow = Overflow::Visible;
            Arc::new(s2)
        } else {
            style
        };
        let kind = self.kind_for(node, &style);
        let mut b = LayoutBox::new(kind.clone(), Some(node), style.clone());
        b.inline_level = style.display.is_inline_level();
        let name = self.doc.tag_name(node).unwrap_or("").to_owned();
        match kind {
            BoxKind::Image { .. } | BoxKind::Replaced => {
                b.frame = name == "iframe";
                if style.display == Display::Inline {
                    b.inline_level = true;
                }
                if name == "video" {
                    if let Some(text) = self.captions.get(&node).filter(|t| !t.trim().is_empty()) {
                        let face = self.fonts.resolve(&["sans-serif".to_owned()], crate::font::FaceStyle::new(false, false));
                        let lines = text
                            .lines()
                            .filter(|l| !l.trim().is_empty())
                            .map(|l| {
                                let mut g = Vec::new();
                                let w = self.fonts.shape(face, 100.0, l.trim(), &mut g);
                                (std::sync::Arc::from(g), w)
                            })
                            .collect();
                        b.widget = Some(Widget::Captions(lines));
                    }
                }
                return b;
            }
            BoxKind::Table => {
                self.build_table(&mut b, node);
                return b;
            }
            BoxKind::TableRow => {
                self.build_row(&mut b, node);
                return b;
            }
            _ => {}
        }
        // An `appearance: none` checkbox or radio is an ordinary empty box,
        // so its ::before/::after (custom ticks, switch knobs) render.
        let plain_input = name == "input" && style.appearance_none && self.is_tick(node);
        if is_form_control(&name) && !plain_input {
            self.build_form_control(&mut b, node, &name);
            b.text_baseline = name != "textarea";
            if name == "input" {
                let ty = self.doc.element(node).and_then(|e| e.attr("type")).unwrap_or("").to_ascii_lowercase();
                b.center_v = matches!(ty.as_str(), "submit" | "button" | "reset" | "file" | "color");
                if matches!(ty.as_str(), "checkbox" | "radio") {
                    b.baseline_from_bottom = Some(1.0);
                }
            }
            return b;
        }
        b.center_v = name == "button";
        b.shrinks = b.center_v;
        if matches!(kind, BoxKind::Flex | BoxKind::Grid) {
            self.build_flex_items(&mut b, node);
            return b;
        }
        let mut items = Vec::new();
        if style.display == Display::ListItem {
            self.add_marker(&mut b, node, &mut items);
        }
        self.pseudo(node, true, &mut items);
        self.collect_children(node, &mut items);
        self.pseudo(node, false, &mut items);
        self.finish(&mut b, items);
        if name == "fieldset" {
            let k = b.children.iter().position(|c| c.node.map_or(false, |n| self.doc.tag_name(n) == Some("legend")) && !c.style.is_out_of_flow() && !c.inline_level);
            if let Some(k) = k {
                b.widget = Some(Widget::Fieldset { legend: k, line_y: 0.0, gap: (0.0, 0.0) });
            }
        }
        b
    }

    fn has_pseudos(&self, n: NodeId) -> bool {
        self.styles.before.contains_key(&n) || self.styles.after.contains_key(&n)
    }

    /// Children of flex/grid containers: every element child is a blockified
    /// item, and contiguous inline content is wrapped in anonymous items.
    fn build_flex_items(&mut self, b: &mut LayoutBox, node: NodeId) {
        let parent = b.style.clone();
        let mut run: Vec<Item> = Vec::new();
        let mut out: Vec<LayoutBox> = Vec::new();
        let flush = |this: &mut Self, run: &mut Vec<Item>, out: &mut Vec<LayoutBox>| {
            if run.iter().any(|i| i.is_meaningful()) {
                let mut anon = LayoutBox::new(BoxKind::Anonymous, None, anon_style(&parent, Display::Block));
                let items = std::mem::take(run);
                this.finish(&mut anon, items);
                out.push(anon);
            }
            run.clear();
        };
        let mut items = Vec::new();
        self.pseudo_ex(node, true, &mut items, true);
        let before = std::mem::take(&mut items);
        let push_items = |this: &mut Self, items: Vec<Item>, run: &mut Vec<Item>, out: &mut Vec<LayoutBox>| {
            for it in items {
                match it {
                    Item::Block(mut x) | Item::Atomic(mut x) | Item::Float(mut x) => {
                        flush(this, run, out);
                        x.inline_level = false;
                        out.push(x);
                    }
                    Item::Abs(x) => out.push(x),
                    other => run.push(other),
                }
            }
        };
        push_items(self, before, &mut run, &mut out);
        // Children of `display: contents` elements are items as well.
        let mut children: Vec<NodeId> = self.doc.flat_children(node);
        children.reverse();
        while let Some(c) = children.pop() {
            match &self.doc.node(c).data {
                NodeData::Text(t) => run.push(Item::Text(t.clone(), parent.clone(), node)),
                NodeData::Element(_) => {
                    let Some(style) = self.styles.get(c).cloned() else { continue };
                    if style.display == Display::None || self.styles.veiled.contains(&c) {
                        continue;
                    }
                    if let Some(bd) = self.backdrop_box(c) {
                        push_items(self, vec![Item::Abs(bd)], &mut run, &mut out);
                    }
                    if style.display == Display::Contents && !self.has_pseudos(c) {
                        children.extend(self.doc.flat_children(c).into_iter().rev());
                        continue;
                    }
                    if style.display == Display::Contents {
                        let mut tmp = Vec::new();
                        self.collect_children(c, &mut tmp);
                        push_items(self, tmp, &mut run, &mut out);
                        continue;
                    }
                    flush(self, &mut run, &mut out);
                    let bs = if style.display.blockify() == style.display {
                        style
                    } else {
                        let mut bs = (*style).clone();
                        bs.display = bs.display.blockify();
                        Arc::new(bs)
                    };
                    let mut x = self.build_box(c, bs);
                    x.inline_level = false;
                    out.push(x);
                }
                _ => {}
            }
        }
        let mut after = Vec::new();
        self.pseudo_ex(node, false, &mut after, true);
        push_items(self, after, &mut run, &mut out);
        flush(self, &mut run, &mut out);
        b.children = out;
    }

    /// The `::backdrop` box painted under a modal dialog / open popover.
    fn backdrop_box(&self, node: NodeId) -> Option<LayoutBox> {
        if self.styles.backdrop.is_empty() {
            return None;
        }
        let s = self.styles.backdrop.get(&node)?.clone();
        Some(LayoutBox::new(BoxKind::Block, None, s))
    }

    fn add_marker(&mut self, b: &mut LayoutBox, node: NodeId, items: &mut Vec<Item>) {
        let style = b.style.clone();
        let marker_style = self.styles.marker.get(&node).cloned().unwrap_or_else(|| style.clone());
        // Ordinal: count preceding list-item siblings.
        let mut n: i64 = 1;
        if let Some(parent) = self.doc.parent_element(node) {
            let start = self
                .doc
                .element(parent)
                .filter(|e| e.name == "ol")
                .and_then(|e| e.attr("start"))
                .and_then(|v| v.trim().parse::<i64>().ok())
                .unwrap_or(1);
            n = start;
            for &sib in &self.doc.node(parent).children {
                if sib == node {
                    break;
                }
                if let Some(s) = self.styles.get(sib) {
                    if s.display == Display::ListItem {
                        n += 1;
                        if let Some(v) = self.doc.element(sib).and_then(|e| e.attr("value")).and_then(|v| v.trim().parse::<i64>().ok()) {
                            n = v + 1;
                        }
                    }
                }
            }
        }
        if let Some(v) = self.doc.element(node).and_then(|e| e.attr("value")).and_then(|v| v.trim().parse::<i64>().ok()) {
            n = v;
        }
        let n = n.max(0) as u32;
        let kind = if let Some(img) = style.list_style_image.as_ref().and_then(|u| (self.resolve_url)(u)) {
            Some(MarkerKind::Image(img))
        } else if let Some(ContentItem::Text(t)) = marker_style.content.as_ref().and_then(|c| c.first()) {
            Some(MarkerKind::Text(t.clone()))
        } else {
            match style.list_style {
                ListStyle::None => None,
                ListStyle::Disc => Some(MarkerKind::Disc),
                ListStyle::Circle => Some(MarkerKind::Circle),
                ListStyle::Square => Some(MarkerKind::Square),
                ls => marker_text(ls, n).map(MarkerKind::Text),
            }
        };
        let Some(kind) = kind else { return };
        if style.list_style_inside {
            let text = match &kind {
                MarkerKind::Text(t) => format!("{t} "),
                MarkerKind::Disc | MarkerKind::Image(_) => "• ".into(),
                MarkerKind::Circle => "◦ ".into(),
                MarkerKind::Square => "▪ ".into(),
            };
            let mut ms = (*style).clone();
            ms.white_space = WhiteSpace::Pre;
            items.push(Item::Text(text, Arc::new(ms), node));
        } else {
            b.marker = Some(Marker { kind, style: marker_style, glyphs: None });
        }
    }

    fn pseudo(&mut self, node: NodeId, before: bool, items: &mut Vec<Item>) {
        self.pseudo_ex(node, before, items, false)
    }

    /// `blockify`: the pseudo-element is a flex/grid item, so it is its
    /// own block-level box rather than inline content.
    fn pseudo_ex(&mut self, node: NodeId, before: bool, items: &mut Vec<Item>, blockify: bool) {
        let map = if before { &self.styles.before } else { &self.styles.after };
        let Some(mut ps) = map.get(&node).cloned() else { return };
        if blockify && !ps.is_out_of_flow() && ps.display != Display::None && ps.display != Display::Contents && ps.display != ps.display.blockify() {
            let mut s = (*ps).clone();
            s.display = s.display.blockify();
            ps = Arc::new(s);
        }
        let Some(content) = ps.content.clone() else { return };
        let el = self.doc.element(node);
        let mut text = String::new();
        let mut image = None;
        for c in &content {
            match c {
                ContentItem::Text(t) => text.push_str(t),
                ContentItem::Attr(a) => text.push_str(el.and_then(|e| e.attr(a)).unwrap_or("")),
                ContentItem::OpenQuote => text.push('“'),
                ContentItem::CloseQuote => text.push('”'),
                ContentItem::Counter => {}
                ContentItem::Url(u) => image = (self.resolve_url)(u),
            }
        }
        let mut inner = Vec::new();
        if let Some(url) = image {
            let mut is = (*ps).clone();
            is.display = Display::InlineBlock;
            is.width = None;
            is.height = None;
            let mut ib = LayoutBox::new(BoxKind::Image { url: Some(url) }, Some(node), Arc::new(is));
            ib.inline_level = true;
            inner.push(Item::Atomic(ib));
        }
        if !text.is_empty() {
            inner.push(Item::Text(text, ps.clone(), node));
        }
        self.push_element_items(None, ps, inner, items);
    }

    /// Wrap pre-built items for an element/pseudo of the given style.
    fn push_element_items(&mut self, node: Option<NodeId>, style: Arc<ComputedStyle>, inner: Vec<Item>, out: &mut Vec<Item>) {
        let d = style.display;
        if d == Display::None {
            return;
        }
        if d == Display::Inline || d == Display::Contents {
            out.push(Item::Start(style, node));
            out.extend(inner);
            out.push(Item::End);
            return;
        }
        let kind = match d {
            Display::Flex | Display::InlineFlex => BoxKind::Flex,
            Display::Grid | Display::InlineGrid => BoxKind::Grid,
            _ => BoxKind::Block,
        };
        let mut b = LayoutBox::new(kind, node, style.clone());
        b.inline_level = d.is_inline_level();
        self.finish(&mut b, inner);
        if style.float != Float::None {
            out.push(Item::Float(b));
        } else if style.is_out_of_flow() {
            out.push(Item::Abs(b));
        } else if b.inline_level {
            out.push(Item::Atomic(b));
        } else {
            out.push(Item::Block(b));
        }
    }

    fn collect_children(&mut self, node: NodeId, out: &mut Vec<Item>) {
        let parent_style = self.styles.get(node).cloned();
        let children = self.doc.flat_children(node);
        for c in children {
            match &self.doc.node(c).data {
                NodeData::Text(t) => {
                    if let Some(ps) = &parent_style {
                        out.push(Item::Text(t.clone(), ps.clone(), node));
                    }
                }
                NodeData::Element(e) => {
                    let Some(style) = self.styles.get(c).cloned() else { continue };
                    let name = e.name.clone();
                    if style.display == Display::None || self.styles.veiled.contains(&c) {
                        continue;
                    }
                    if let Some(bd) = self.backdrop_box(c) {
                        out.push(Item::Abs(bd));
                    }
                    if style.display == Display::Contents {
                        self.pseudo(c, true, out);
                        self.collect_children(c, out);
                        self.pseudo(c, false, out);
                        continue;
                    }
                    if name == "br" {
                        out.push(Item::Br);
                        continue;
                    }
                    if name == "wbr" {
                        continue;
                    }
                    if style.float != Float::None {
                        let b = self.build_box(c, style);
                        out.push(Item::Float(b));
                    } else if style.is_out_of_flow() {
                        let b = self.build_box(c, style);
                        out.push(Item::Abs(b));
                    } else if style.display == Display::Inline && !is_replaced_element(&name) && !is_form_control(&name) {
                        // An inline element containing blocks is split around them
                        // by `finish`, which also wraps runs in anonymous blocks.
                        out.push(Item::Start(style.clone(), Some(c)));
                        self.pseudo(c, true, out);
                        self.collect_children(c, out);
                        self.pseudo(c, false, out);
                        out.push(Item::End);
                    } else {
                        let b = self.build_box(c, style.clone());
                        if b.inline_level || style.display == Display::Inline {
                            let mut b = b;
                            b.inline_level = true;
                            out.push(Item::Atomic(b));
                        } else {
                            out.push(Item::Block(b));
                        }
                    }
                }
                _ => {}
            }
        }
    }

    /// Turn a mixed list of items into either an inline formatting context or
    /// block children (wrapping inline runs in anonymous blocks).
    fn finish(&mut self, b: &mut LayoutBox, items: Vec<Item>) {
        let has_block = items.iter().any(|i| matches!(i, Item::Block(_)));
        if !has_block {
            if items.iter().any(|i| i.is_meaningful()) {
                let ifc = self.build_ifc(&b.style, items, &mut b.children);
                b.ifc = Some(Box::new(ifc));
            } else {
                // Keep out-of-flow boxes even without inline content.
                for i in items {
                    if let Item::Abs(x) | Item::Float(x) = i {
                        b.children.push(x);
                    }
                }
            }
            return;
        }
        let mut run: Vec<Item> = Vec::new();
        let mut open: Vec<(Arc<ComputedStyle>, Option<NodeId>)> = Vec::new();
        let mut blocks: Vec<LayoutBox> = Vec::new();
        let flush = |this: &mut Self, run: &mut Vec<Item>, open: &[(Arc<ComputedStyle>, Option<NodeId>)], blocks: &mut Vec<LayoutBox>, parent: &Arc<ComputedStyle>| {
            if run.iter().any(|i| i.is_meaningful()) {
                for _ in open {
                    run.push(Item::End);
                }
                let mut anon = LayoutBox::new(BoxKind::Anonymous, None, anon_style(parent, Display::Block));
                if parent.text_overflow_ellipsis && parent.overflow != crate::style::Overflow::Visible {
                    // The parent's lines are in here.
                    Arc::make_mut(&mut anon.style).text_overflow_ellipsis = true;
                }
                let items = std::mem::take(run);
                let ifc = this.build_ifc(&anon.style, items, &mut anon.children);
                anon.ifc = Some(Box::new(ifc));
                blocks.push(anon);
            } else {
                for i in run.drain(..) {
                    if let Item::Abs(x) | Item::Float(x) = i {
                        blocks.push(x);
                    }
                }
            }
            run.clear();
            for (s, n) in open {
                run.push(Item::Start(s.clone(), *n));
            }
        };
        let parent_style = b.style.clone();
        for item in items {
            match item {
                Item::Block(x) => {
                    flush(self, &mut run, &open, &mut blocks, &parent_style);
                    blocks.push(x);
                }
                Item::Start(s, n) => {
                    open.push((s.clone(), n));
                    run.push(Item::Start(s, n));
                }
                Item::End => {
                    open.pop();
                    run.push(Item::End);
                }
                other => run.push(other),
            }
        }
        open.clear();
        flush(self, &mut run, &open, &mut blocks, &parent_style);
        // Wrap stray table cells/rows in anonymous tables.
        let mut out: Vec<LayoutBox> = Vec::new();
        let mut table: Option<LayoutBox> = None;
        for x in blocks {
            let is_cell = matches!(x.kind, BoxKind::TableCell { .. });
            let is_row = x.kind == BoxKind::TableRow;
            if is_cell || is_row {
                let t = table.get_or_insert_with(|| LayoutBox::new(BoxKind::Table, None, anon_style(&parent_style, Display::Table)));
                if is_row {
                    t.children.push(x);
                } else {
                    let need_row = t.children.last().map_or(true, |r| r.node.is_some());
                    if need_row {
                        t.children.push(LayoutBox::new(BoxKind::TableRow, None, anon_style(&parent_style, Display::TableRow)));
                    }
                    t.children.last_mut().unwrap().children.push(x);
                }
            } else {
                if let Some(t) = table.take() {
                    out.push(t);
                }
                out.push(x);
            }
        }
        if let Some(t) = table.take() {
            out.push(t);
        }
        b.children = out;
    }

    /// A `<col>`, or a `<colgroup>` without any; `width` is its group's.
    fn column(&self, node: NodeId, width: Option<Len>, cols: &mut Vec<Option<Len>>) {
        let span = self.doc.element(node).and_then(|e| e.attr("span")).and_then(|v| v.trim().parse::<usize>().ok()).unwrap_or(1).clamp(1, 1000);
        let width = self.styles.get(node).and_then(|s| s.width).or(width);
        cols.extend(std::iter::repeat_n(width, span));
    }

    fn build_table(&mut self, b: &mut LayoutBox, node: NodeId) {
        let mut header = Vec::new();
        let mut body = Vec::new();
        let mut footer = Vec::new();
        let mut captions = Vec::new();
        let mut cols = Vec::new();
        let mut stray: Vec<NodeId> = Vec::new();
        let table_style = b.style.clone();
        let children = self.doc.flat_children(node);
        let flush_stray = |this: &mut Self, stray: &mut Vec<NodeId>, body: &mut Vec<LayoutBox>| {
            if stray.is_empty() {
                return;
            }
            let mut items = Vec::new();
            for &s in stray.iter() {
                this.collect_one(s, node, &mut items);
            }
            stray.clear();
            if items.iter().any(|i| i.is_meaningful() || matches!(i, Item::Block(_))) {
                let mut cell = LayoutBox::new(BoxKind::TableCell { colspan: 1, rowspan: 1 }, None, anon_style(&table_style, Display::TableCell));
                this.finish(&mut cell, items);
                let mut row = LayoutBox::new(BoxKind::TableRow, None, anon_style(&table_style, Display::TableRow));
                row.children.push(cell);
                body.push(row);
            }
        };
        for c in children {
            let Some(style) = self.styles.get(c).cloned() else {
                if matches!(self.doc.node(c).data, NodeData::Text(_)) {
                    stray.push(c);
                }
                continue;
            };
            match style.display {
                Display::TableRowGroup | Display::TableHeaderGroup | Display::TableFooterGroup => {
                    flush_stray(self, &mut stray, &mut body);
                    let target = match style.display {
                        Display::TableHeaderGroup => &mut header,
                        Display::TableFooterGroup => &mut footer,
                        _ => &mut body,
                    };
                    let mut rows = Vec::new();
                    for gc in self.doc.flat_children(c) {
                        let Some(gs) = self.styles.get(gc).cloned() else { continue };
                        if gs.display == Display::TableRow {
                            let mut r = self.build_box(gc, gs);
                            r.kind = BoxKind::TableRow;
                            rows.push(r);
                        } else if gs.display == Display::TableCell {
                            let cell = self.build_box(gc, gs);
                            if rows.last().map_or(true, |r: &LayoutBox| r.node.is_some()) {
                                rows.push(LayoutBox::new(BoxKind::TableRow, None, anon_style(&style, Display::TableRow)));
                            }
                            rows.last_mut().unwrap().children.push(cell);
                        }
                    }
                    target.extend(rows);
                }
                Display::TableRow => {
                    flush_stray(self, &mut stray, &mut body);
                    let r = self.build_box(c, style);
                    body.push(r);
                }
                Display::TableCaption => {
                    flush_stray(self, &mut stray, &mut body);
                    let cap = self.build_box(c, style);
                    captions.push(cap);
                }
                Display::TableCell => {
                    flush_stray(self, &mut stray, &mut body);
                    let cell = self.build_box(c, style.clone());
                    if body.last().map_or(true, |r: &LayoutBox| r.node.is_some()) {
                        body.push(LayoutBox::new(BoxKind::TableRow, None, anon_style(&table_style, Display::TableRow)));
                    }
                    body.last_mut().unwrap().children.push(cell);
                }
                Display::TableColumn => self.column(c, None, &mut cols),
                Display::TableColumnGroup => {
                    let own: Vec<NodeId> = self.doc.node(c).children.iter().copied().filter(|&n| self.styles.get(n).is_some_and(|s| s.display == Display::TableColumn)).collect();
                    let width = style.width;
                    if own.is_empty() {
                        self.column(c, width, &mut cols);
                    }
                    for n in own {
                        self.column(n, width, &mut cols);
                    }
                }
                _ => stray.push(c),
            }
        }
        flush_stray(self, &mut stray, &mut body);
        b.cols = cols;
        b.children = captions;
        b.children.extend(header);
        b.children.extend(body);
        b.children.extend(footer);
    }

    fn build_row(&mut self, b: &mut LayoutBox, node: NodeId) {
        let row_style = b.style.clone();
        let mut stray = Vec::new();
        for c in self.doc.flat_children(node) {
            let style = self.styles.get(c).cloned();
            if let Some(st) = style.as_ref().filter(|s| s.display == Display::TableCell) {
                if !stray.is_empty() {
                    let mut items = Vec::new();
                    for &s in &stray {
                        self.collect_one(s, node, &mut items);
                    }
                    stray.clear();
                    if items.iter().any(|i| i.is_meaningful() || matches!(i, Item::Block(_))) {
                        let mut cell = LayoutBox::new(BoxKind::TableCell { colspan: 1, rowspan: 1 }, None, anon_style(&row_style, Display::TableCell));
                        self.finish(&mut cell, items);
                        b.children.push(cell);
                    }
                }
                let cell = self.build_box(c, st.clone());
                b.children.push(cell);
            } else if style.is_some() || matches!(self.doc.node(c).data, NodeData::Text(_)) {
                stray.push(c);
            }
        }
        if !stray.is_empty() {
            let mut items = Vec::new();
            for &s in &stray {
                self.collect_one(s, node, &mut items);
            }
            if items.iter().any(|i| i.is_meaningful() || matches!(i, Item::Block(_))) {
                let mut cell = LayoutBox::new(BoxKind::TableCell { colspan: 1, rowspan: 1 }, None, anon_style(&row_style, Display::TableCell));
                self.finish(&mut cell, items);
                b.children.push(cell);
            }
        }
    }

    /// Collect a single child node as items (used for table fix-ups).
    fn collect_one(&mut self, child: NodeId, parent: NodeId, out: &mut Vec<Item>) {
        match &self.doc.node(child).data {
            NodeData::Text(t) => {
                if let Some(ps) = self.styles.get(parent).cloned() {
                    out.push(Item::Text(t.clone(), ps, parent));
                }
            }
            NodeData::Element(_) => {
                let Some(style) = self.styles.get(child).cloned() else { return };
                let mut tmp = Vec::new();
                // Reuse collect_children's element logic via a one-off.
                let b = self.build_box(child, style.clone());
                if style.display == Display::Inline || b.inline_level {
                    let mut b = b;
                    b.inline_level = true;
                    tmp.push(Item::Atomic(b));
                } else {
                    tmp.push(Item::Block(b));
                }
                out.extend(tmp);
            }
            _ => {}
        }
    }

    fn build_form_control(&mut self, b: &mut LayoutBox, node: NodeId, name: &str) {
        let el = self.doc.element(node).unwrap();
        let ty = el.attr("type").unwrap_or("text").to_ascii_lowercase();
        let style = b.style.clone();
        let native = !style.appearance_none;
        // accent-color, or the UA blue.
        let accent = match style.accent_color {
            Some(Some(c)) => c,
            Some(None) => style.color,
            None => ACCENT,
        };
        b.inline_level = b.style.display.is_inline_level() || b.style.display == Display::Inline;
        let mut ts = (*style).clone();
        ts.display = Display::Inline;
        ts.white_space = if name == "textarea" { WhiteSpace::PreWrap } else { WhiteSpace::Pre };
        ts.text_decoration = Default::default();
        let mut text = String::new();
        let mut placeholder = false;
        let mut extra: Vec<Item> = Vec::new();
        let num = |n: &str| el.attr(n).and_then(|v| v.trim().parse::<f32>().ok()).filter(|v| v.is_finite());
        match name {
            "progress" | "meter" => {
                let (min, max) = if name == "meter" { (num("min").unwrap_or(0.0), num("max").unwrap_or(1.0)) } else { (0.0, num("max").filter(|m| *m > 0.0).unwrap_or(1.0)) };
                let frac = num("value").map(|v| ((v - min) / (max - min).max(f32::EPSILON)).clamp(0.0, 1.0));
                let frac = if name == "meter" { Some(frac.unwrap_or(0.0)) } else { frac };
                let color = if name == "meter" { Color::rgb(0x00, 0xa5, 0x5a) } else { accent };
                if native {
                    b.widget = Some(Widget::Bar { frac, color });
                }
                text = "\u{200b}".into();
                ts.font_size = 1.0;
                ts.line_height = LineHeight::Px(1.0);
            }
            "input" => match ty.as_str() {
                "checkbox" | "radio" => {
                    let checked = el.attr("checked").is_some();
                    if native && checked {
                        let mut s2 = (*style).clone();
                        if ty == "checkbox" {
                            s2.background_color = accent;
                            s2.border_color = [Some(accent); 4];
                            b.widget = Some(Widget::CheckMark(Color::WHITE));
                        } else {
                            s2.border_color = [Some(accent); 4];
                            b.widget = Some(Widget::RadioDot(accent));
                        }
                        let s2 = Arc::new(s2);
                        b.style = s2.clone();
                        ts = (*s2).clone();
                        ts.display = Display::Inline;
                        ts.white_space = WhiteSpace::Pre;
                    }
                }
                "submit" | "button" | "reset" => {
                    text = el.attr("value").map(str::to_owned).unwrap_or_else(|| match ty.as_str() {
                        "submit" => "Submit Query".into(),
                        "reset" => "Reset".into(),
                        _ => String::new(),
                    });
                    let mut s2 = (*style).clone();
                    s2.text_align = TextAlign::Center;
                    b.style = Arc::new(s2);
                }
                "range" => {
                    let (min, max) = (num("min").unwrap_or(0.0), num("max").unwrap_or(100.0));
                    let v = num("value").unwrap_or((min + max) / 2.0);
                    let frac = if max > min { ((v - min) / (max - min)).clamp(0.0, 1.0) } else { 0.0 };
                    if native {
                        b.widget = Some(Widget::Range { frac, color: accent });
                    }
                }
                "color" => {
                    let c = el.attr("value").and_then(parse_hex_color).unwrap_or(Color::BLACK);
                    b.widget = Some(Widget::Swatch(c));
                }
                "file" => {
                    // A "Browse…" button followed by the file name.
                    let mut bs = ComputedStyle::inherit_from(&style);
                    bs.display = Display::InlineBlock;
                    bs.padding = [Len::px(1.0), Len::px(6.0), Len::px(1.0), Len::px(6.0)];
                    bs.margin[1] = Some(Len::px(5.0));
                    bs.border_width = [1.0; 4];
                    bs.border_style = [BorderStyle::Solid; 4];
                    bs.border_color = [Some(Color::rgb(0x76, 0x76, 0x76)); 4];
                    bs.border_radius = [Len::px(3.0); 4];
                    bs.border_radius_y = [Len::px(3.0); 4];
                    bs.background_color = Color::rgb(0xef, 0xef, 0xef);
                    bs.white_space = WhiteSpace::Pre;
                    let bs = Arc::new(bs);
                    let mut btn = LayoutBox::new(BoxKind::Block, Some(node), bs.clone());
                    btn.inline_level = true;
                    let mut bts = (*bs).clone();
                    bts.display = Display::Inline;
                    let bitems = vec![Item::Text(if el.attr("multiple").is_some() { "Browse…".into() } else { "Browse…".into() }, Arc::new(bts), node)];
                    let ifc = self.build_ifc(&bs, bitems, &mut btn.children);
                    btn.ifc = Some(Box::new(ifc));
                    extra.push(Item::Atomic(btn));
                    text = match self.doc.chosen_files.get(&node) {
                        Some(names) => names.clone(),
                        None => if el.attr("multiple").is_some() { "No files selected." } else { "No file selected." }.into(),
                    };
                    let mut s2 = (*style).clone();
                    s2.border_width = [0.0; 4];
                    s2.background_color = Color::TRANSPARENT;
                    s2.padding = [Len::px(0.0); 4];
                    s2.width = None;
                    b.style = Arc::new(s2);
                }
                "image" => {}
                _ => {
                    if let Some(v) = el.attr("value").filter(|v| !v.is_empty()) {
                        text = if ty == "password" { "•".repeat(v.chars().count()) } else { v.to_owned() };
                    } else if let Some(p) = el.attr("placeholder") {
                        text = p.replace(['\n', '\r'], "");
                        placeholder = true;
                    }
                    // Date and time fields show the value the way the
                    // user reads it (en-US, like the default locale), or
                    // the format as a hint, with a picker icon.
                    let date_like = matches!(ty.as_str(), "date" | "time" | "datetime-local" | "month" | "week");
                    let editing = self.edit.map_or(false, |e| e.0 == node);
                    if date_like && !editing {
                        let raw = el.attr("value").unwrap_or("");
                        match format_date_value(&ty, raw) {
                            Some(t) => {
                                text = t;
                                placeholder = false;
                            }
                            None => {
                                text = date_hint(&ty).into();
                                placeholder = false;
                            }
                        }
                    }
                    let mut s2 = (*b.style).clone();
                    s2.overflow = Overflow::Hidden;
                    if date_like && native {
                        b.icon = if ty == "time" { ControlIcon::Clock } else { ControlIcon::Calendar };
                        s2.padding[1] = Len::px(s2.padding[1].px + 18.0);
                    }
                    if ty == "number" && native {
                        b.spinner = true;
                        s2.padding[1] = Len::px(s2.padding[1].px + 14.0);
                    }
                    if s2.width.is_none() && date_like {
                        // As wide as its longest rendering, like other browsers.
                        let face = self.fonts.resolve(&s2.font_family, crate::font::FaceStyle::of(&s2));
                        let sample = match ty.as_str() {
                            "date" => "00 / 00 / 0000",
                            "time" => "00:00 MM",
                            "datetime-local" => "00 / 00 / 0000, 00:00 MM",
                            "month" => "September 0000",
                            _ => "Week 00, 0000",
                        };
                        let mw = self.fonts.measure(face, s2.font_size, sample).max(self.fonts.measure(face, s2.font_size, date_hint(&ty)));
                        let mut w = (mw + 2.0).ceil();
                        if s2.box_sizing_border {
                            w += [1, 3].iter().map(|&k| s2.padding[k].px + s2.border_px(k)).sum::<f32>();
                        }
                        s2.width = Some(Len::px(w));
                    }
                    if s2.width.is_none() {
                        // `size` characters wide (default 20), plus room
                        // for wide glyphs.
                        let n = el.attr("size").and_then(|v| v.trim().parse::<u32>().ok()).filter(|&n| n > 0).unwrap_or(20) as f32;
                        let face = self.fonts.resolve(&s2.font_family, crate::font::FaceStyle::of(&s2));
                        let avg = self.fonts.avg_char_width(face, s2.font_size);
                        let mut w = (n * avg + s2.font_size).round();
                        if s2.box_sizing_border {
                            w += [1, 3].iter().map(|&k| s2.padding[k].px + s2.border_px(k)).sum::<f32>();
                        }
                        s2.width = Some(Len::px(w));
                    }
                    b.style = Arc::new(s2);
                }
            },
            "select" => {
                let mine: Vec<NodeId> = self.doc.descendants(node).into_iter().filter(|&o| self.doc.tag_name(o) == Some("option")).collect();
                let label = |o: NodeId| {
                    let e = self.doc.element(o);
                    let t = self.doc.text_content(o).split_whitespace().collect::<Vec<_>>().join(" ");
                    if t.is_empty() { e.and_then(|e| e.attr("label")).unwrap_or("").to_owned() } else { t }
                };
                let is_sel = |o: &NodeId| self.doc.element(*o).map_or(false, |e| e.attr("selected").is_some());
                let multiple = el.attr("multiple").is_some();
                let size = el.attr("size").and_then(|v| v.trim().parse::<usize>().ok()).unwrap_or(if multiple { 4 } else { 1 });
                if size > 1 || multiple {
                    // A list box: every option on its own line.
                    text = mine.iter().map(|&o| label(o)).collect::<Vec<_>>().join("\n");
                    // Whole rows: a fixed line height the box height is made of.
                    ts.line_height = LineHeight::Px((ts.font_size * 1.6).round());
                    let selected: Vec<usize> = mine.iter().enumerate().filter(|(_, o)| is_sel(o)).map(|(i, _)| i).collect();
                    b.widget = Some(Widget::ListBox { selected });
                    let mut s2 = (*style).clone();
                    s2.overflow = Overflow::Hidden;
                    s2.overflow_y = Overflow::Hidden;
                    s2.line_height = ts.line_height;
                    if s2.height.is_none() {
                        let lh = match ts.line_height { LineHeight::Px(p) => p, LineHeight::Number(n) => n * ts.font_size, _ => ts.font_size * 1.2 };
                        let pad = s2.padding[0].px + s2.padding[2].px + s2.border_width[0] + s2.border_width[2];
                        s2.height = Some(Len::px((size as f32 * lh + pad).round()));
                        s2.box_sizing_border = true;
                    }
                    b.style = Arc::new(s2);
                } else {
                    let sel = mine.iter().rev().find(|o| is_sel(o)).or(mine.first());
                    if let Some(&o) = sel {
                        text = label(o);
                    }
                    let mut s2 = (*style).clone();
                    s2.overflow = Overflow::Hidden;
                    // As wide as the widest option, like other browsers.
                    if s2.width.is_none() && s2.min_width_auto {
                        let face = self.fonts.resolve(&ts.font_family, crate::font::FaceStyle::of(&ts));
                        let widest = mine.iter().map(|&o| label(o)).map(|l| self.fonts.measure(face, ts.font_size, &l)).fold(0.0f32, f32::max);
                        let outer = if s2.box_sizing_border { s2.padding[1].px + s2.padding[3].px + s2.border_width[1] + s2.border_width[3] + if native { 16.0 } else { 0.0 } } else { 0.0 };
                        s2.min_width = Len::px((widest + outer).ceil());
                        s2.min_width_auto = false;
                    }
                    if native {
                        b.widget = Some(Widget::SelectArrow);
                        s2.padding[1].px += 16.0;
                    }
                    b.style = Arc::new(s2);
                }
            }
            "textarea" => {
                text = self.doc.text_content(node);
                if text.is_empty() {
                    if let Some(p) = el.attr("placeholder") {
                        text = p.to_owned();
                        placeholder = true;
                    }
                }
                let mut s2 = (*b.style).clone();
                s2.overflow = Overflow::Hidden;
                // Default size from cols/rows (HTML §4.10.11).
                let num = |a: &str, d: f32| el.attr(a).and_then(|v| v.trim().parse::<u32>().ok()).filter(|&n| n > 0).map_or(d, |n| n as f32);
                let (cols, rows) = (num("cols", 20.0), num("rows", 2.0));
                let face = self.fonts.resolve(&s2.font_family, crate::font::FaceStyle::of(&s2));
                let fs = s2.font_size;
                let m = self.fonts.line_metrics(face, fs);
                let lh = s2.line_height_px((m.ascent + m.descent + m.line_gap).ceil());
                let ch = self.fonts.measure(face, fs, "0");
                let extra = |i: [usize; 2]| if s2.box_sizing_border { i.iter().map(|&k| s2.padding[k].px + s2.border_px(k)).sum::<f32>() } else { 0.0 };
                let (ex_w, ex_h) = (extra([1, 3]), extra([0, 2]));
                if s2.width.is_none() {
                    s2.width = Some(Len::px((cols * ch).ceil() + ex_w));
                }
                if s2.height.is_none() {
                    s2.height = Some(Len::px((rows * lh).ceil() + ex_h));
                }
                if native && !s2.resize_none {
                    b.icon = ControlIcon::Grip;
                }
                b.style = Arc::new(s2);
            }
            _ => {}
        }
        // The field being edited: caret and selection positions.
        if let Some((en, a, f)) = self.edit.filter(|e| e.0 == node) {
            let _ = en;
            let shown: String = if placeholder { String::new() } else { text.clone() };
            let face = self.fonts.resolve(&ts.font_family, crate::font::FaceStyle::of(&ts));
            let size = ts.font_size;
            // (line, column) of a char offset, and x of a column.
            let lines: Vec<&str> = if name == "textarea" { shown.split('\n').collect() } else { vec![shown.as_str()] };
            let locate = |off: usize| -> (usize, usize) {
                let mut left = off;
                for (i, l) in lines.iter().enumerate() {
                    let n = l.chars().count();
                    if left <= n || i + 1 == lines.len() {
                        return (i, left.min(n));
                    }
                    left -= n + 1;
                }
                (0, 0)
            };
            let mut x_of = |line: usize, col: usize| -> f32 {
                let prefix: String = lines.get(line).map_or(String::new(), |l| l.chars().take(col).collect());
                self.fonts.measure(face, size, &prefix)
            };
            let (cl, cc) = locate(f);
            let caret = (cl, x_of(cl, cc));
            let mut sel = Vec::new();
            if a != f {
                let (s0, s1) = (a.min(f), a.max(f));
                let (l0, c0) = locate(s0);
                let (l1, c1) = locate(s1);
                for l in l0..=l1 {
                    let from = if l == l0 { c0 } else { 0 };
                    let to = if l == l1 { c1 } else { lines.get(l).map_or(0, |x| x.chars().count()) };
                    let (x0, mut x1) = (x_of(l, from), x_of(l, to));
                    if l != l1 {
                        x1 += size * 0.3; // the newline
                    }
                    sel.push((l, x0, x1));
                }
            }
            if matches!(b.widget, None) {
                b.widget = Some(Widget::Edit { caret, sel, single_line: name != "textarea" });
            }
        }
        if placeholder {
            if let Some(ps) = self.styles.placeholder.get(&node) {
                let ws = ts.white_space;
                ts = (**ps).clone();
                ts.display = Display::Inline;
                ts.white_space = ws;
            } else {
                ts.color = Color::rgb(0x75, 0x75, 0x75);
            }
        }
        // Height for single-line controls: one line of text.
        if text.is_empty() && extra.is_empty() {
            text = "\u{200b}".into();
        }
        let mut items = extra;
        if !text.is_empty() {
            items.push(Item::Text(text, Arc::new(ts), node));
        }
        let ifc = self.build_ifc(&b.style.clone(), items, &mut b.children);
        b.ifc = Some(Box::new(ifc));
    }

    // -----------------------------------------------------------------
    // Inline formatting context construction
    // -----------------------------------------------------------------

    fn text_style(&mut self, ifc: &mut Ifc, style: &Arc<ComputedStyle>) -> u32 {
        for (i, ts) in ifc.text_styles.iter().enumerate().rev().take(8) {
            if Arc::ptr_eq(&ts.style, style) {
                return i as u32;
            }
        }
        let face = self.fonts.resolve(&style.font_family, FaceStyle::of(&style));
        let metrics = self.fonts.line_metrics(face, style.font_size);
        ifc.text_styles.push(TextStyle { style: style.clone(), face, metrics });
        (ifc.text_styles.len() - 1) as u32
    }

    fn build_ifc(&mut self, root: &Arc<ComputedStyle>, items: Vec<Item>, children: &mut Vec<LayoutBox>) -> Ifc {
        let mut ifc = Ifc::default();
        self.text_style(&mut ifc, root);
        let mut span_stack: Vec<u32> = Vec::new();
        let mut last_space = true;
        for item in items {
            match item {
                Item::Text(t, style, node) => {
                    let ts = self.text_style(&mut ifc, &style);
                    self.push_text(&mut ifc, &t, ts, node, &mut last_space);
                }
                Item::Start(style, node) => {
                    let ts = self.text_style(&mut ifc, &style);
                    let id = ifc.spans.len() as u32;
                    ifc.spans.push(Span { style, node, ts });
                    ifc.atoms.push(Atom::SpanStart(id));
                    span_stack.push(id);
                }
                Item::End => {
                    if let Some(id) = span_stack.pop() {
                        ifc.atoms.push(Atom::SpanEnd(id));
                    }
                }
                Item::Atomic(b) => {
                    children.push(b);
                    ifc.atoms.push(Atom::Box((children.len() - 1) as u32));
                    last_space = false;
                }
                Item::Float(b) => {
                    children.push(b);
                    ifc.atoms.push(Atom::Float((children.len() - 1) as u32));
                }
                Item::Abs(b) => {
                    children.push(b);
                    ifc.atoms.push(Atom::Abs((children.len() - 1) as u32));
                }
                Item::Br => {
                    // Drop a collapsible space right before a forced break.
                    drop_trailing_space(&mut ifc.atoms);
                    ifc.atoms.push(Atom::Break);
                    last_space = true;
                }
                Item::Block(b) => {
                    // Should not happen; treat as atomic.
                    children.push(b);
                    ifc.atoms.push(Atom::Box((children.len() - 1) as u32));
                }
            }
        }
        // A collapsible space that ends the block (out-of-flow boxes
        // after it take no room) hangs: drop it.
        if root.white_space.collapses_spaces() {
            drop_trailing_space(&mut ifc.atoms);
        }
        while let Some(id) = span_stack.pop() {
            ifc.atoms.push(Atom::SpanEnd(id));
        }
        ifc
    }

    fn push_text(&mut self, ifc: &mut Ifc, text: &str, ts: u32, node: NodeId, last_space: &mut bool) {
        let tsd = ifc.text_styles[ts as usize].clone();
        let style = &tsd.style;
        let face = tsd.face;
        let size = style.font_size;
        let text = match style.text_transform {
            TextTransform::None => std::borrow::Cow::Borrowed(text),
            TextTransform::Uppercase => std::borrow::Cow::Owned(text.to_uppercase()),
            TextTransform::Lowercase => std::borrow::Cow::Owned(text.to_lowercase()),
            TextTransform::Capitalize => {
                let mut out = String::with_capacity(text.len());
                let mut prev_ws = *last_space;
                for c in text.chars() {
                    if prev_ws && c.is_alphabetic() {
                        out.extend(c.to_uppercase());
                    } else {
                        out.push(c);
                    }
                    prev_ws = c.is_whitespace();
                }
                std::borrow::Cow::Owned(out)
            }
        };
        let ws = style.white_space;
        let space_w = self.fonts.measure(face, size, " ") + style.word_spacing + style.letter_spacing;
        let mut word = String::new();
        let mut break_before = false;
        let mut after_open = false;

        let flush = |this: &mut Self, ifc: &mut Ifc, word: &mut String, break_before: &mut bool| {
            if word.is_empty() {
                return;
            }
            // break-all, or a long word that may wrap anywhere: one atom per
            // character, each a break opportunity. (Long runs only, so
            // ordinary words keep their kerning; that also matches where
            // overflow-wrap actually breaks in practice: URLs, hashes,
            // minified text.)
            let split = ws.wraps() && word.chars().nth(1).is_some() && (style.break_all || (style.wrap_anywhere && word.chars().nth(24).is_some()));
            if split {
                let w = std::mem::take(word);
                let chars: Vec<char> = w.chars().collect();
                // Very long runs (minified files) break every few characters,
                // which keeps the atom count, and memory, down.
                let step = if chars.len() > 4096 { 8 } else { 1 };
                let mut first = true;
                for part in chars.chunks(step) {
                    let s: String = part.iter().collect();
                    let mut g = Vec::new();
                    let mut cw = this.fonts.shape(face, size, &s, &mut g);
                    if style.letter_spacing != 0.0 {
                        for (i, gl) in g.iter_mut().enumerate() {
                            gl.x += style.letter_spacing * i as f32;
                        }
                        cw += style.letter_spacing * g.len() as f32;
                    }
                    let bidi = crate::font::bidi_class(&s);
                    ifc.atoms.push(Atom::Word { glyphs: g, width: cw, ts, node, break_before: if first { *break_before } else { true }, bidi, text: Arc::from(s.as_str()) });
                    first = false;
                }
                *break_before = false;
                return;
            }
            // UBA W5/N1: terminators (+, %, …) next to Arabic-Indic numbers
            // take the RTL embedding direction, so they move to the far side.
            if style.rtl && word.chars().any(|c| matches!(c as u32, 0x660..=0x669 | 0x6F0..=0x6F9)) && crate::font::bidi_class(word) == crate::font::BidiClass::Neutral {
                let is_term = |c: char| matches!(c, '+' | '-' | '%' | '#' | '$' | '\u{066A}');
                let lead: String = word.chars().take_while(|c| is_term(*c)).collect();
                let trail: String = word.chars().rev().take_while(|c| is_term(*c)).collect::<Vec<_>>().into_iter().rev().collect();
                if lead.len() < word.len() && (!lead.is_empty() || !trail.is_empty()) {
                    let core = word[lead.len()..word.len() - trail.len()].to_string();
                    *word = format!("{trail}{core}{lead}");
                }
            }
            let mut glyphs = Vec::new();
            let mut width = this.fonts.shape(face, size, word, &mut glyphs);
            if style.letter_spacing != 0.0 {
                for (i, g) in glyphs.iter_mut().enumerate() {
                    g.x += style.letter_spacing * i as f32;
                }
                width += style.letter_spacing * glyphs.len() as f32;
            }
            let bidi = crate::font::bidi_class(word);
            ifc.atoms.push(Atom::Word { glyphs, width, ts, node, break_before: *break_before, bidi, text: Arc::from(word.as_str()) });
            word.clear();
            *break_before = false;
        };

        if ws.collapses_spaces() {
            for c in text.chars() {
                let is_ws = matches!(c, ' ' | '\t' | '\n' | '\r' | '\x0c');
                if is_ws {
                    flush(self, ifc, &mut word, &mut break_before);
                    if c == '\n' && ws == WhiteSpace::PreLine {
                        ifc.atoms.push(Atom::Break);
                        *last_space = true;
                        continue;
                    }
                    if !*last_space {
                        ifc.atoms.push(Atom::Space { width: space_w });
                        *last_space = true;
                    }
                    continue;
                }
                *last_space = false;
                if !is_cjk(c) {
                    after_open = false;
                }
                if is_cjk(c) {
                    flush(self, ifc, &mut word, &mut break_before);
                    // Closing punctuation stays with what is before it,
                    // opening punctuation with what follows.
                    break_before = !no_line_start(c) && !after_open;
                    word.push(c);
                    flush(self, ifc, &mut word, &mut break_before);
                    after_open = matches!(c, '（' | '「' | '『' | '【' | '〔' | '《' | '〈' | '［' | '｛' | '〝');
                    break_before = !after_open;
                    continue;
                }
                if break_before && !word.is_empty() {
                    flush(self, ifc, &mut word, &mut break_before);
                }
                word.push(c);
                if c == '-' || c == '/' || c == '\u{2014}' || c == '\u{200b}' {
                    // Break opportunity after hyphens and slashes (long URLs).
                    flush(self, ifc, &mut word, &mut break_before);
                    break_before = true;
                }
            }
            flush(self, ifc, &mut word, &mut break_before);
        } else {
            // pre / pre-wrap: preserve spaces and newlines.
            let mut col = 0usize;
            let wraps = ws.wraps();
            for c in text.chars() {
                match c {
                    '\n' => {
                        flush(self, ifc, &mut word, &mut break_before);
                        ifc.atoms.push(Atom::Break);
                        col = 0;
                    }
                    '\r' => {}
                    '\t' => {
                        let n = 8 - (col % 8);
                        for _ in 0..n {
                            word.push(' ');
                        }
                        col += n;
                    }
                    ' ' if wraps => {
                        word.push(' ');
                        flush(self, ifc, &mut word, &mut break_before);
                        break_before = true;
                        col += 1;
                    }
                    c => {
                        word.push(c);
                        col += 1;
                    }
                }
            }
            flush(self, ifc, &mut word, &mut break_before);
            *last_space = false;
        }
    }
}

/// CJK punctuation and small kana that may not begin a line.
fn no_line_start(c: char) -> bool {
    "、。，．・：；？！）」』】〕》〉］｝〟ーぁぃぅぇぉっゃゅょゎァィゥェォッャュョヮヵヶ々〻ゝゞヽヾ｡､｣ｰ".contains(c)
}

fn is_cjk(c: char) -> bool {
    matches!(c as u32,
        0x3040..=0x30FF | 0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xF900..=0xFAFF | 0xAC00..=0xD7AF
        | 0xFF00..=0xFFEF | 0x3000..=0x303F | 0x20000..=0x2FFFF)
}

/// A date/time input value as shown (en-US): `None` when empty or invalid.
fn format_date_value(ty: &str, v: &str) -> Option<String> {
    let v = v.trim();
    let num = |s: &str| s.parse::<u32>().ok();
    let date = |d: &str| -> Option<String> {
        let mut it = d.split('-');
        let (y, m, dd) = (it.next()?, num(it.next()?)?, num(it.next()?)?);
        (y.len() >= 4 && (1..=12).contains(&m) && (1..=31).contains(&dd)).then(|| format!("{m:02} / {dd:02} / {y}"))
    };
    let time = |t: &str| -> Option<String> {
        let mut it = t.split(':');
        let (h, mi) = (num(it.next()?)?, num(it.next()?.get(..2)?)?);
        if h > 23 || mi > 59 {
            return None;
        }
        let (h12, ap) = (if h % 12 == 0 { 12 } else { h % 12 }, if h < 12 { "AM" } else { "PM" });
        Some(format!("{h12:02}:{mi:02} {ap}"))
    };
    match ty {
        "date" => date(v),
        "time" => time(v),
        "datetime-local" => {
            let (d, t) = v.split_once(['T', ' '])?;
            Some(format!("{}, {}", date(d)?, time(t)?))
        }
        "month" => {
            let (y, m) = v.split_once('-')?;
            let m = num(m).filter(|m| (1..=12).contains(m))?;
            const N: [&str; 12] = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
            Some(format!("{} {y}", N[m as usize - 1]))
        }
        "week" => {
            let (y, w) = v.split_once("-W")?;
            Some(format!("Week {}, {y}", num(w)?))
        }
        _ => None,
    }
}

/// The format hint an empty date/time input shows.
fn date_hint(ty: &str) -> &'static str {
    match ty {
        "date" => "mm / dd / yyyy",
        "time" => "--:-- --",
        "datetime-local" => "mm / dd / yyyy, --:-- --",
        "month" => "-------- ----",
        _ => "Week --, ----",
    }
}

/// Remove the last collapsible space when only span ends and out-of-flow
/// boxes follow it.
fn drop_trailing_space(atoms: &mut Vec<Atom>) {
    if let Some(pos) = atoms.iter().rposition(|a| !matches!(a, Atom::SpanStart(_) | Atom::SpanEnd(_) | Atom::Abs(_) | Atom::Float(_))) {
        if matches!(atoms[pos], Atom::Space { .. }) {
            atoms.remove(pos);
        }
    }
}
