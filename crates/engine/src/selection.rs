// SPDX-License-Identifier: AGPL-3.0-or-later
//! Text selection on the page. Its ends are points in layout coordinates,
//! resolved to characters of the laid-out text each time it is used, so a
//! selection survives relayout and scrolling without tracking DOM ranges.

use crate::dom::NodeId;
use crate::font::ShapedGlyph;
use crate::layout::{Frag, LayoutBox, Rect};

/// How far the ends extend: double-click selects words, triple-click
/// paragraphs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Granularity {
    Char,
    Word,
    Block,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Selection {
    pub anchor: (f32, f32),
    pub focus: (f32, f32),
    pub mode: Granularity,
}

/// One laid-out word, in tree order.
pub struct Run<'a> {
    pub frag: &'a Frag,
    pub line: Rect,
    /// Which box (paragraph) the run's line belongs to.
    pub block: usize,
    pub x: f32,
    pub w: f32,
    pub glyphs: &'a [ShapedGlyph],
    pub text: &'a str,
    pub node: NodeId,
    /// Light text, so on a dark background.
    light: bool,
}

impl Run<'_> {
    fn chars(&self) -> usize {
        self.text.chars().count()
    }

    /// x of the boundary before char `c`.
    pub fn x_of(&self, c: usize) -> f32 {
        let n = self.chars();
        if c == 0 || n == 0 {
            return self.x;
        }
        if c >= n {
            return self.x + self.w;
        }
        let g = self.glyphs.len();
        let gi = if g == n { c } else { (c * g / n).min(g.saturating_sub(1)) };
        self.x + self.glyphs.get(gi).map_or(self.w, |gl| gl.x)
    }

    /// The char boundary nearest `x`.
    fn char_at(&self, x: f32) -> usize {
        let n = self.chars();
        if x <= self.x {
            return 0;
        }
        if x >= self.x + self.w {
            return n;
        }
        (0..n).find(|&c| x < (self.x_of(c) + self.x_of(c + 1)) / 2.0).unwrap_or(n)
    }
}

/// Text runs of `root` in tree order (selectable text only).
pub fn runs(root: &LayoutBox) -> Vec<Run<'_>> {
    collect(root, false)
}

/// All text of `root` in tree order, also what cannot be selected.
fn collect(root: &LayoutBox, all: bool) -> Vec<Run<'_>> {
    fn walk<'a>(b: &'a LayoutBox, all: bool, block: &mut usize, out: &mut Vec<Run<'a>>) {
        if b.style.user_select_none && !all {
            return;
        }
        if let Some(ifc) = &b.ifc {
            let id = *block;
            *block += 1;
            for line in &b.lines {
                for f in &line.frags {
                    if let Frag::Text { x, w, glyphs, ts, node, text, .. } = f {
                        let st = &ifc.text_styles[*ts as usize].style;
                        if (st.user_select_none && !all) || st.visibility_hidden || text.is_empty() {
                            continue;
                        }
                        out.push(Run { frag: f, line: line.rect, block: id, x: *x, w: *w, glyphs, text, node: *node, light: st.color.r as u32 + st.color.g as u32 + st.color.b as u32 > 3 * 150 });
                    }
                }
            }
        }
        for c in &b.children {
            walk(c, all, block, out);
        }
    }
    let mut out = Vec::new();
    let mut block = 0;
    walk(root, all, &mut block, &mut out);
    out
}

/// One piece of a match of the text searched for: a match that spans words
/// has one for each.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Found {
    /// Which match, from 0 in reading order.
    pub nth: usize,
    /// Address of the `Frag` it lies in.
    pub frag: usize,
    pub line: Rect,
    pub x0: f32,
    pub x1: f32,
    /// Its text is light.
    pub light: bool,
}

/// Every place where the page shows `query`, without regard to case or how
/// lines are broken. Matches do not reach from one paragraph into the next.
pub fn find(root: &LayoutBox, query: &str) -> Vec<Found> {
    // (character, run, index of the character in it)
    type C = (char, usize, usize);
    let fold = |t: &str| -> Vec<char> { t.chars().flat_map(char::to_lowercase).map(|c| if c.is_whitespace() { ' ' } else { c }).collect() };
    let mut q = fold(&query.split_whitespace().collect::<Vec<_>>().join(" "));
    // Spaces at the ends count: "a " does not find "ab".
    if !q.is_empty() && query.ends_with(char::is_whitespace) {
        q.push(' ');
    }
    if q.is_empty() {
        return Vec::new();
    }
    let runs = collect(root, true);
    let mut text: Vec<C> = Vec::new();
    for (i, r) in runs.iter().enumerate() {
        if let Some(p) = i.checked_sub(1).map(|p| &runs[p]) {
            if p.block != r.block {
                text.push(('\n', usize::MAX, 0));
            } else if p.line != r.line || r.x > p.x + p.w + 0.5 {
                text.push((' ', usize::MAX, 0));
            }
        }
        for (k, c) in r.text.chars().enumerate() {
            text.extend(c.to_lowercase().map(|c| (if c.is_whitespace() { ' ' } else { c }, i, k)));
        }
    }
    let mut out = Vec::new();
    let (mut at, mut nth) = (0, 0);
    while at + q.len() <= text.len() {
        let hit = &text[at..at + q.len()];
        if !hit.iter().zip(&q).all(|(t, c)| t.0 == *c) {
            at += 1;
            continue;
        }
        let mut k = 0;
        while k < hit.len() {
            let (_, run, first) = hit[k];
            let mut last = first;
            while k < hit.len() && hit[k].1 == run {
                last = hit[k].2;
                k += 1;
            }
            if let Some(r) = runs.get(run) {
                out.push(Found { nth, frag: r.frag as *const Frag as usize, line: r.line, x0: r.x_of(first), x1: r.x_of(last + 1), light: r.light });
            }
        }
        nth += 1;
        at += q.len();
    }
    out
}

/// The (run, char) a point falls on: the nearest run on the line under the
/// point, else the start of the next line, else the end of the text.
pub fn position_at(runs: &[Run], x: f32, y: f32) -> Option<(usize, usize)> {
    if runs.is_empty() {
        return None;
    }
    let mut best: Option<(usize, f32)> = None;
    for (i, r) in runs.iter().enumerate() {
        if y >= r.line.y && y < r.line.bottom() {
            let d = if x < r.x { r.x - x } else if x > r.x + r.w { x - r.x - r.w } else { 0.0 };
            if best.map_or(true, |(_, bd)| d < bd) {
                best = Some((i, d));
            }
        }
    }
    if let Some((i, _)) = best {
        return Some((i, runs[i].char_at(x)));
    }
    match runs.iter().position(|r| r.line.y > y) {
        Some(i) => Some((i, 0)),
        None => Some((runs.len() - 1, runs[runs.len() - 1].chars())),
    }
}

/// The selected range as ((run, char), (run, char)), start before end.
pub fn resolve(runs: &[Run], sel: &Selection) -> Option<((usize, usize), (usize, usize))> {
    let a = position_at(runs, sel.anchor.0, sel.anchor.1)?;
    let f = position_at(runs, sel.focus.0, sel.focus.1)?;
    let (mut s, mut e) = if a <= f { (a, f) } else { (f, a) };
    match sel.mode {
        Granularity::Char => {}
        Granularity::Word => {
            s.1 = 0;
            e.1 = runs[e.0].chars();
        }
        Granularity::Block => {
            let (bs, be) = (runs[s.0].block, runs[e.0].block);
            s = (runs.iter().position(|r| r.block == bs).unwrap_or(s.0), 0);
            let last = runs.iter().rposition(|r| r.block == be).unwrap_or(e.0);
            e = (last, runs[last].chars());
        }
    }
    (s != e).then_some((s, e))
}

/// Selected spans: (run index, x0, x1).
pub fn spans(runs: &[Run], sel: &Selection) -> Vec<(usize, f32, f32)> {
    let Some((s, e)) = resolve(runs, sel) else { return Vec::new() };
    let mut out = Vec::new();
    for i in s.0..=e.0 {
        let r = &runs[i];
        let c0 = if i == s.0 { s.1 } else { 0 };
        let c1 = if i == e.0 { e.1 } else { r.chars() };
        let mut x1 = r.x_of(c1);
        // Cover the space to the next word on the same line (not a wider
        // gap: text left out of the selection, user-select: none, lies there).
        if i != e.0 {
            if let Some(n) = runs.get(i + 1) {
                if n.line == r.line && n.x > x1 && n.x - x1 <= r.line.h * 0.75 {
                    x1 = n.x;
                }
            }
        }
        if x1 > r.x_of(c0) {
            out.push((i, r.x_of(c0), x1));
        }
    }
    out
}

/// The selected text, with spaces between words and newlines between lines.
pub fn text(runs: &[Run], sel: &Selection) -> String {
    let Some((s, e)) = resolve(runs, sel) else { return String::new() };
    let mut out = String::new();
    for i in s.0..=e.0 {
        let r = &runs[i];
        if i > s.0 {
            let p = &runs[i - 1];
            if p.line != r.line {
                out.push('\n');
                if p.block != r.block {
                    out.push('\n');
                }
            } else if r.x > p.x + p.w + 0.5 {
                out.push(' ');
            }
        }
        let c0 = if i == s.0 { s.1 } else { 0 };
        let c1 = if i == e.0 { e.1 } else { r.chars() };
        out.extend(r.text.chars().skip(c0).take(c1.saturating_sub(c0)));
    }
    out
}

// --- DOM positions -------------------------------------------------------
//
// Scripts see the selection as DOM boundary points (node, offset). Each run
// is matched against its text node's data to find where it starts, so run
// positions and DOM offsets (in chars) convert both ways.

/// Maps run characters to DOM text positions. Runs carry the element
/// whose text they show; that element's child text nodes, concatenated,
/// are matched against the runs in order to find where each run starts.
pub struct DomMap {
    /// Start of each run in its element's concatenated text (chars).
    starts: Vec<usize>,
    /// Per element: (text node, start in the concatenation, length).
    segs: std::collections::HashMap<NodeId, Vec<(NodeId, usize, usize)>>,
    /// Tree-order index of every node.
    pub idx: std::collections::HashMap<NodeId, usize>,
}

impl DomMap {
    pub fn new(runs: &[Run], doc: &crate::dom::Document) -> DomMap {
        use std::collections::HashMap;
        let idx: HashMap<NodeId, usize> = doc.descendants(NodeId::ROOT).into_iter().enumerate().map(|(i, n)| (n, i)).collect();
        let mut segs: HashMap<NodeId, Vec<(NodeId, usize, usize)>> = HashMap::new();
        let mut text: HashMap<NodeId, Vec<char>> = HashMap::new();
        let mut cursor: HashMap<NodeId, usize> = HashMap::new();
        let mut starts = Vec::with_capacity(runs.len());
        for r in runs {
            if !text.contains_key(&r.node) {
                let mut all = Vec::new();
                let mut sg = Vec::new();
                let kids: Vec<NodeId> = match &doc.node(r.node).data {
                    crate::dom::NodeData::Text(_) => vec![r.node],
                    _ => doc.node(r.node).children.clone(),
                };
                for c in kids {
                    if let crate::dom::NodeData::Text(t) = &doc.node(c).data {
                        let n = t.chars().count();
                        sg.push((c, all.len(), n));
                        all.extend(t.chars());
                    }
                }
                segs.insert(r.node, sg);
                text.insert(r.node, all);
            }
            let d = &text[&r.node];
            let cur = cursor.entry(r.node).or_insert(0);
            let rt: Vec<char> = r.text.chars().collect();
            let eq = |a: char, b: char| a == b || a.to_lowercase().eq(b.to_lowercase()) || (a.is_whitespace() && b.is_whitespace());
            let found = if rt.len() <= d.len() { (*cur..=d.len() - rt.len()).find(|&p| rt.iter().zip(&d[p..]).all(|(a, b)| eq(*a, *b))) } else { None };
            let at = found.unwrap_or((*cur).min(d.len()));
            *cur = (at + rt.len()).min(d.len());
            starts.push(at);
        }
        DomMap { starts, segs, idx }
    }

    /// The DOM position (text node, char offset) of char `c` of run `i`.
    pub fn to_dom(&self, runs: &[Run], i: usize, c: usize) -> (NodeId, usize) {
        let node = runs[i].node;
        let g = self.starts[i] + c;
        let Some(sg) = self.segs.get(&node).filter(|s| !s.is_empty()) else { return (node, 0) };
        // The segment holding g; at a boundary, the earlier one.
        for &(t, st, n) in sg {
            if g <= st + n {
                return (t, g.saturating_sub(st));
            }
        }
        let &(t, _, n) = sg.last().unwrap();
        (t, n)
    }

    fn key(&self, p: (NodeId, usize)) -> (usize, usize) {
        (self.idx.get(&p.0).copied().unwrap_or(usize::MAX), p.1)
    }

    /// Sortable key of the DOM point before char `c` of run `i`.
    fn run_key(&self, runs: &[Run], i: usize, c: usize) -> (usize, usize) {
        self.key(self.to_dom(runs, i, c))
    }

    /// The run position at a boundary key: `start` picks the first
    /// position at or after it, else the last one at or before it.
    pub fn run_pos_of(&self, runs: &[Run], key: (usize, usize), start: bool) -> Option<(usize, usize)> {
        if runs.is_empty() {
            return None;
        }
        let n = |i: usize| runs[i].chars();
        if start {
            for i in 0..runs.len() {
                if self.run_key(runs, i, n(i)) >= key {
                    let c = (0..=n(i)).find(|&c| self.run_key(runs, i, c) >= key).unwrap_or(0);
                    return Some((i, c));
                }
            }
            Some((runs.len() - 1, n(runs.len() - 1)))
        } else {
            for i in (0..runs.len()).rev() {
                if self.run_key(runs, i, 0) <= key {
                    let c = (0..=n(i)).rev().find(|&c| self.run_key(runs, i, c) <= key).unwrap_or(n(i));
                    return Some((i, c));
                }
            }
            Some((0, 0))
        }
    }
}

/// A boundary point as a sortable key: (tree index, char offset).
pub fn boundary_key(doc: &crate::dom::Document, idx: &std::collections::HashMap<NodeId, usize>, node: NodeId, off: usize) -> Option<(usize, usize)> {
    let n = doc.node(node);
    match &n.data {
        crate::dom::NodeData::Text(_) | crate::dom::NodeData::Comment(_) => Some((*idx.get(&node)?, off)),
        _ => match n.children.get(off) {
            Some(&c) => Some((*idx.get(&c)?, 0)),
            None => {
                // After the last descendant.
                let mut last = node;
                while let Some(&c) = doc.node(last).children.last() {
                    last = c;
                }
                Some((*idx.get(&last)?, usize::MAX))
            }
        },
    }
}

/// A layout point that resolves back to run position `p`.
pub fn point_of(runs: &[Run], p: (usize, usize)) -> (f32, f32) {
    let r = &runs[p.0];
    (r.x_of(p.1), r.line.y + r.line.h / 2.0)
}

/// Anchor and focus of `sel` as run positions (unsorted).
pub fn ends(runs: &[Run], sel: &Selection) -> Option<((usize, usize), (usize, usize))> {
    let (s, e) = resolve(runs, sel)?;
    let a = position_at(runs, sel.anchor.0, sel.anchor.1)?;
    let f = position_at(runs, sel.focus.0, sel.focus.1)?;
    Some(if a <= f { (s, e) } else { (e, s) })
}

/// Rectangles covering the text between two run positions.
pub fn rects_between(runs: &[Run], s: (usize, usize), e: (usize, usize)) -> Vec<Rect> {
    let mut out: Vec<Rect> = Vec::new();
    if runs.is_empty() || s > e {
        return out;
    }
    for i in s.0..=e.0.min(runs.len() - 1) {
        let r = &runs[i];
        let c0 = if i == s.0 { s.1 } else { 0 };
        let c1 = if i == e.0 { e.1 } else { r.chars() };
        let (x0, x1) = (r.x_of(c0), r.x_of(c1));
        // One rect per line: merge with the previous run's on the same line.
        match out.last_mut() {
            Some(l) if i > s.0 && runs[i - 1].line == r.line => {
                let right = x1.max(l.x + l.w);
                l.w = right - l.x;
            }
            _ => out.push(Rect::new(x0, r.line.y, (x1 - x0).max(0.0), r.line.h)),
        }
    }
    out
}
