//! Scroll containers: boxes whose overflow is not `visible` can have their
//! content scrolled, by the user (overflow auto/scroll) or by scripts
//! (also overflow hidden).
//!
//! Offsets live in the page, keyed by element. After layout, and whenever
//! an offset changes, [`apply`] moves each container's content by its
//! offset in the layout tree itself, so painting, hit testing and
//! element geometry need no further knowledge of scrolling. Moving content
//! does not need a new layout.

use std::collections::HashMap;

use crate::dom::NodeId;
use crate::layout::{BoxKind, Frag, LayoutBox, Rect, Sticky};
use crate::style::{Overflow, Position};

/// A scroll container whose content overflows it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ScrollRegion {
    pub node: NodeId,
    /// Padding box: viewport coordinates if `fixed`, else page coordinates.
    pub rect: Rect,
    pub fixed: bool,
    /// Scrollable by the user (overflow auto/scroll), not only by scripts.
    pub user: bool,
    pub x: f32,
    pub y: f32,
    pub max_x: f32,
    pub max_y: f32,
}

impl ScrollRegion {
    /// Can this region take a scroll of (dx, dy)?
    pub fn can_scroll(&self, dx: f32, dy: f32) -> bool {
        (dy > 0.0 && self.y < self.max_y - 0.5)
            || (dy < 0.0 && self.y > 0.5)
            || (dx > 0.0 && self.x < self.max_x - 0.5)
            || (dx < 0.0 && self.x > 0.5)
    }
}

fn is_container(b: &LayoutBox) -> bool {
    b.style.overflow != Overflow::Visible && b.node.is_some() && !matches!(b.kind, BoxKind::Image { .. } | BoxKind::Replaced)
}

/// Right and bottom edges of what `b` holds in its scrollable area.
/// Nested scroll containers count with their own box only.
/// `holds`: absolutely positioned boxes in `b` belong to the container.
fn extent(b: &LayoutBox, holds: bool, right: &mut f32, bottom: &mut f32) {
    for l in &b.lines {
        *right = right.max(l.rect.right());
        *bottom = bottom.max(l.rect.bottom());
        for f in &l.frags {
            match f {
                Frag::Text { x, w, .. } => *right = right.max(x + w),
                Frag::Span { rect, .. } => {
                    *right = right.max(rect.right());
                    *bottom = bottom.max(rect.bottom());
                }
            }
        }
    }
    for c in &b.children {
        if c.fixed || (c.style.position == Position::Absolute && !holds) {
            continue;
        }
        let mb = c.margin_box();
        if mb.w > 0.0 || mb.h > 0.0 {
            *right = right.max(mb.right());
            *bottom = bottom.max(mb.bottom());
        }
        if !is_container(c) {
            extent(c, holds || c.holds_absolute(), right, bottom);
        }
    }
}

/// The absolutely positioned boxes in `b` that belong to a box around it:
/// they do not scroll with the content of `b`.
fn outsiders(b: &mut LayoutBox, f: &mut dyn FnMut(&mut LayoutBox)) {
    for c in &mut b.children {
        if c.style.position == Position::Absolute {
            f(c);
        } else if !c.holds_absolute() {
            outsiders(c, f);
        }
    }
}

/// Move the content of `b` (not its own box) by (dx, dy).
pub(crate) fn shift_content(b: &mut LayoutBox, dx: f32, dy: f32) {
    for l in &mut b.lines {
        l.rect.x += dx;
        l.rect.y += dy;
        l.baseline += dy;
        for f in &mut l.frags {
            match f {
                Frag::Text { x, baseline, .. } => {
                    *x += dx;
                    *baseline += dy;
                }
                Frag::Span { rect, .. } => {
                    rect.x += dx;
                    rect.y += dy;
                }
            }
        }
    }
    for c in &mut b.children {
        c.translate(dx, dy);
    }
}

/// Bring every container's content to its requested offset (clamped to
/// what overflows; the clamped value is stored back), and list the
/// containers that overflow. `fresh` is set right after layout, when no
/// offset has been applied to the new boxes yet.
pub fn apply(root: &mut LayoutBox, offsets: &mut HashMap<NodeId, (f32, f32)>, fresh: bool) -> Vec<ScrollRegion> {
    /// `port`: the nearest scroll container's padding box (None: the
    /// viewport). `cb`: the parent's content box.
    fn walk(b: &mut LayoutBox, offsets: &mut HashMap<NodeId, (f32, f32)>, fresh: bool, fixed: bool, port: Option<Rect>, cb: Rect, out: &mut Vec<ScrollRegion>) {
        let fixed = fixed || b.fixed;
        if fresh {
            b.scroll_applied = (0.0, 0.0);
            b.sticky_applied = 0.0;
            b.vsticky = None;
        }
        if b.style.position == Position::Sticky && !fixed {
            if b.sticky_applied != 0.0 {
                b.translate(0.0, -b.sticky_applied);
                b.sticky_applied = 0.0;
            }
            let s = &b.style;
            let ph = port.map_or(cb.h, |p| p.h);
            let top = s.inset[0].map(|l| l.resolve(ph));
            let bottom = s.inset[2].map(|l| l.resolve(ph));
            b.vsticky = None;
            if top.is_some() || bottom.is_some() {
                let bb = b.border_box();
                let mb = b.margin_box();
                let st = Sticky { y: bb.y, h: bb.h, top, bottom, lo: cb.y - mb.y, hi: cb.bottom() - mb.bottom() };
                match port {
                    Some(p) => {
                        let d = st.shift(p.y, p.h);
                        if d != 0.0 {
                            b.translate(0.0, d);
                            b.sticky_applied = d;
                        }
                    }
                    None => b.vsticky = Some(st),
                }
            }
        }
        if is_container(b) {
            let node = b.node.unwrap();
            let pb = b.padding_box();
            let (ax, ay) = b.scroll_applied;
            // Extent of the content, in unscrolled positions.
            let (mut right, mut bottom) = (f32::NEG_INFINITY, f32::NEG_INFINITY);
            extent(b, b.holds_absolute(), &mut right, &mut bottom);
            let max_x = (right + ax + b.padding.r - pb.right()).max(0.0);
            let max_y = (bottom + ay + b.padding.b - pb.bottom()).max(0.0);
            let want = offsets.get(&node).copied().unwrap_or((0.0, 0.0));
            let (x, y) = (want.0.clamp(0.0, max_x), want.1.clamp(0.0, max_y));
            if offsets.contains_key(&node) {
                offsets.insert(node, (x, y));
            }
            if (x, y) != (ax, ay) {
                shift_content(b, ax - x, ay - y);
                if !b.holds_absolute() {
                    outsiders(b, &mut |c| c.translate(x - ax, y - ay));
                }
                b.scroll_applied = (x, y);
            }
            if max_x > 0.5 || max_y > 0.5 {
                out.push(ScrollRegion { node, rect: pb, fixed, user: b.style.overflow == Overflow::Scroll, x, y, max_x, max_y });
            }
        }
        let port = if is_container(b) { Some(b.padding_box()) } else { port };
        let cb = b.content;
        for c in &mut b.children {
            walk(c, offsets, fresh, fixed, port, cb, out);
        }
    }
    let mut out = Vec::new();
    let cb = root.content;
    walk(root, offsets, fresh, false, None, cb, &mut out);
    out
}
