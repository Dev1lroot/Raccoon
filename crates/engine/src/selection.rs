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
    fn walk<'a>(b: &'a LayoutBox, block: &mut usize, out: &mut Vec<Run<'a>>) {
        if b.style.user_select_none {
            return;
        }
        if let Some(ifc) = &b.ifc {
            let id = *block;
            *block += 1;
            for line in &b.lines {
                for f in &line.frags {
                    if let Frag::Text { x, w, glyphs, ts, node, text, .. } = f {
                        let st = &ifc.text_styles[*ts as usize].style;
                        if st.user_select_none || st.visibility_hidden || text.is_empty() {
                            continue;
                        }
                        out.push(Run { frag: f, line: line.rect, block: id, x: *x, w: *w, glyphs, text, node: *node });
                    }
                }
            }
        }
        for c in &b.children {
            walk(c, block, out);
        }
    }
    let mut out = Vec::new();
    let mut block = 0;
    walk(root, &mut block, &mut out);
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
        // Cover the space to the next word on the same line.
        if i != e.0 {
            if let Some(n) = runs.get(i + 1) {
                if n.line == r.line && n.x > x1 {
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
