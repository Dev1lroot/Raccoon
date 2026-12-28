// SPDX-License-Identifier: AGPL-3.0-or-later
//! Elements hidden or covered for the user (AdBlock) and what scripts see.

use raccoon_engine::dom::NodeId;
use raccoon_engine::paint::DisplayItem;
use raccoon_engine::{FontContext, Page, Url};

const HTML: &str = "<style>body{margin:0}div{width:50px;height:50px}</style>\
    <div id=a class=x style='background:rgb(1,0,0)'></div><div id=b data-ad=1 style='background:rgb(2,0,0)'></div>\
    <div id=c style='background:rgb(3,0,0)'><i style='display:block;height:9px;background:rgb(4,0,0)'></i></div><div id=d style='background:rgb(5,0,0)'></div>";

struct T(Page, FontContext);

impl T {
    fn reds(&mut self) -> Vec<u8> {
        self.0.layout(&mut self.1, 400.0, 400.0);
        let red = |i: &DisplayItem| match i {
            DisplayItem::Rect { color, .. } if color.g == 0 && color.b == 0 && color.r > 0 => Some(color.r),
            _ => None,
        };
        self.0.display_list(&self.1).unwrap().items.iter().filter_map(red).collect()
    }

    fn id(&self, id: &str) -> NodeId {
        self.0.doc.descendants(NodeId::ROOT).into_iter().find(|n| self.0.doc.element(*n).is_some_and(|e| e.id.as_deref() == Some(id))).unwrap()
    }
}

#[test]
fn hidden_and_back() {
    let mut t = T(Page::new(Url::parse("about:veil").unwrap(), HTML), FontContext::new());
    assert_eq!(t.reds(), [1, 2, 3, 4, 5]);
    t.0.veil(&[".x".into(), "div:has(+ #c)".into()]);
    assert_eq!(t.reds(), [3, 4, 5]);
    let (a, c, d) = (t.id("a"), t.id("c"), t.id("d"));
    // The style says it is there, and so does its size.
    assert!(t.0.veiled(a) && t.0.computed_style(a).is_some());
    let r = t.0.veiled_rect(a).unwrap();
    assert_eq!((r.w, r.h), (50.0, 50.0));
    t.0.veil_node(c, true);
    t.0.veil_node(d, true);
    assert!(t.reds().is_empty());
    // Passes in between must not make it stay hidden.
    t.0.doc.set_attr(a, "title", "x");
    t.0.layout_changed();
    assert!(t.reds().is_empty());
    t.0.veil_node(c, false);
    assert_eq!(t.reds(), [3, 4]);
    t.0.veil_node(d, false);
    assert_eq!(t.reds(), [3, 4, 5]);
}

#[test]
fn covers() {
    let mut t = T(Page::new(Url::parse("about:veil").unwrap(), HTML), FontContext::new());
    t.reds();
    let c = t.id("c");
    t.0.cover(c, true, &mut t.1);
    assert_eq!(t.reds(), [1, 2, 5]);
    assert!(t.0.element_rect(c).is_some_and(|r| r.h == 50.0));
    t.0.cover(c, false, &mut t.1);
    assert_eq!(t.reds(), [1, 2, 3, 4, 5]);
}
