// SPDX-License-Identifier: AGPL-3.0-or-later
//! `overflow` on <html>/<body> applies to the viewport: those boxes must not
//! clip their absolutely positioned content (YouTube's app shell is an
//! absolute box inside a short body with `overflow: scroll`).

use raccoon_engine::paint::DisplayItem;
use raccoon_engine::{FontContext, Page, Url};

fn clips(html: &str) -> Vec<f32> {
    let mut fonts = FontContext::new();
    let mut page = Page::new(Url::parse("about:overflow").unwrap(), html);
    page.layout(&mut fonts, 800.0, 600.0);
    let list = page.display_list(&fonts).unwrap();
    list.items.iter().filter_map(|i| if let DisplayItem::PushClip(r) = i { Some(r.h) } else { None }).collect()
}

#[test]
fn body_overflow_goes_to_viewport() {
    let page = "<style>body{margin:0;overflow:scroll} #a{position:absolute;top:0;width:100px;height:900px;background:red}</style>\
                <body><div style='height:50px'></div><div id=a></div></body>";
    assert!(clips(page).is_empty(), "body must not clip: {:?}", clips(page));
}

#[test]
fn ordinary_overflow_still_clips() {
    let page = "<div style='overflow:hidden;height:40px'><div style='height:90px;background:blue'></div></div>";
    assert_eq!(clips(page), vec![40.0]);
}

#[test]
fn translate_moves_box() {
    let mut fonts = FontContext::new();
    let html = "<style>body{margin:0}#h{position:relative;width:200px;height:100px}\
                #c{position:absolute;top:50%;left:0;width:100%;height:100%;transform:translateY(-50%);background:rgb(1,2,3)}</style>\
                <div id=h><div id=c></div></div>";
    let mut page = Page::new(Url::parse("about:t").unwrap(), html);
    page.layout(&mut fonts, 800.0, 600.0);
    let list = page.display_list(&fonts).unwrap();
    let r = list.items.iter().find_map(|i| match i {
        DisplayItem::Rect { rect, color, .. } if color.r == 1 && color.g == 2 => Some(*rect),
        _ => None,
    });
    let r = r.expect("child painted");
    assert_eq!((r.y, r.h), (0.0, 100.0));
}
