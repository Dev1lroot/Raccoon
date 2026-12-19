// SPDX-License-Identifier: AGPL-3.0-or-later
//! Stacking contexts: a positioned box with `z-index: auto` does not form
//! one, so a z-indexed descendant competes with the box's later siblings
//! (YouTube's consent dialog must paint above the video player).

use raccoon_engine::paint::DisplayItem;
use raccoon_engine::{FontContext, Page, Url};

/// Background colours (by red channel) in paint order.
fn order(html: &str) -> Vec<u8> {
    let mut fonts = FontContext::new();
    let mut page = Page::new(Url::parse("about:stacking").unwrap(), html);
    page.layout(&mut fonts, 800.0, 600.0);
    let list = page.display_list(&fonts).unwrap();
    list.items
        .iter()
        .filter_map(|i| match i {
            DisplayItem::Rect { color, .. } if color.g == 0 && color.b == 0 && color.r > 0 => Some(color.r),
            _ => None,
        })
        .collect()
}

#[test]
fn z_index_escapes_auto_parent() {
    let html = "<style>div{width:50px;height:50px}</style>\
                <div style='position:relative'><div style='position:absolute;z-index:5;background:rgb(1,0,0)'></div></div>\
                <div style='position:relative;background:rgb(2,0,0)'></div>";
    assert_eq!(order(html), vec![2, 1]);
}

#[test]
fn z_index_parent_contains_children() {
    // The parent has its own z-index, so the child's z-index only counts inside it.
    let html = "<style>div{width:50px;height:50px}</style>\
                <div style='position:relative;z-index:0'><div style='position:absolute;z-index:5;background:rgb(1,0,0)'></div></div>\
                <div style='position:relative;z-index:0;background:rgb(2,0,0)'></div>";
    assert_eq!(order(html), vec![1, 2]);
}

#[test]
fn auto_boxes_keep_tree_order() {
    let html = "<style>div{width:50px;height:50px}</style>\
                <div style='position:relative;background:rgb(1,0,0)'><div style='position:absolute;background:rgb(2,0,0)'></div></div>\
                <div style='position:relative;background:rgb(3,0,0)'></div>";
    assert_eq!(order(html), vec![1, 2, 3]);
}

#[test]
fn hit_test_follows_stacking_order() {
    let mut fonts = FontContext::new();
    let html = "<style>body{margin:0}div{width:50px;height:50px}</style>\
                <div style='position:relative'><div id=top style='position:absolute;top:0;left:0;z-index:5'></div></div>\
                <div id=video style='position:relative;top:-50px'></div>";
    let mut page = Page::new(Url::parse("about:hit").unwrap(), html);
    page.layout(&mut fonts, 800.0, 600.0);
    let hit = page.hit_test(10.0, 10.0, 0.0).expect("something is hit");
    let id = page.doc.element(hit).and_then(|e| e.attr("id")).map(str::to_owned);
    assert_eq!(id.as_deref(), Some("top"));
}
