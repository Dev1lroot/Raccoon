// SPDX-License-Identifier: AGPL-3.0-or-later
//! `position: relative` with offsets. reCAPTCHA cuts one picture into tiles
//! with `top: -N00%; left: -N00%`.

use raccoon_engine::dom::NodeId;
use raccoon_engine::{FontContext, Page, Url};

/// Where `#x` is, from the corner of `#p`.
fn offset(html: &str) -> (f32, f32) {
    let mut fonts = FontContext::new();
    let mut page = Page::new(Url::parse("about:relative").unwrap(), &format!("<style>body{{margin:0}}#p{{height:50px;width:80px}}#x{{position:relative}}</style>{html}"));
    page.layout(&mut fonts, 400.0, 400.0);
    let mut rect = |id: &str| {
        let n = page.doc.descendants(NodeId::ROOT).into_iter().find(|n| page.doc.element(*n).is_some_and(|e| e.id.as_deref() == Some(id))).unwrap();
        page.element_rect(n).unwrap()
    };
    let (p, x) = (rect("p"), rect("x"));
    (x.x - p.x, x.y - p.y)
}

#[test]
fn percentages() {
    let img = "width=320 height=200 style='vertical-align:top;top:-200%;left:-100%'";
    assert_eq!(offset(&format!("<table><tr><td><div id=p><img id=x {img}></div></table>")), (-80.0, -100.0));
    assert_eq!(offset("<div id=p><div id=x style='top:50%;height:9px'></div></div>"), (0.0, 25.0));
    assert_eq!(offset("<div id=p><div id=x style='bottom:50%;height:9px'></div></div>"), (0.0, -25.0));
    assert_eq!(offset("<div id=p style='display:flex'><div id=x style='top:calc(10% + 1px);height:9px'></div></div>"), (0.0, 6.0));
    // The height of the parent comes from its content: `auto`.
    assert_eq!(offset("<div id=p style='height:auto'><div id=x style='top:50%;height:10px'></div></div>"), (0.0, 0.0));
    assert_eq!(offset("<div id=p style='height:auto'><div id=x style='top:50%;bottom:4px;height:10px'></div></div>"), (0.0, -4.0));
}

#[test]
fn everywhere() {
    assert_eq!(offset("<div id=p style='display:grid'><div id=x style='top:10%;left:3px'></div></div>"), (3.0, 5.0));
    assert_eq!(offset("<div id=p><div id=x style='float:left;top:10%;left:3px;width:9px;height:9px'></div></div>"), (3.0, 5.0));
    assert_eq!(offset("<div id=p>text<div id=x style='float:left;top:10%;left:3px;width:9px;height:9px'></div></div>"), (3.0, 5.0));
}
