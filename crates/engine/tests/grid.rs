// SPDX-License-Identifier: AGPL-3.0-or-later
//! Grid layout: subgrids, baselines, absolute children.

use raccoon_engine::paint::DisplayItem;
use raccoon_engine::{FontContext, Page, Url};

/// Where the `<b>`s are: x, y, width, height.
fn boxes(html: &str) -> Vec<[i32; 4]> {
    let mut fonts = FontContext::new();
    let css = "body{margin:0;font:10px/10px monospace}.g{display:grid;width:400px}b{background:rgb(1,2,3)}p{margin:0}";
    let mut page = Page::new(Url::parse("about:t").unwrap(), &format!("<!DOCTYPE html><style>{css}</style>{html}"));
    page.layout(&mut fonts, 800.0, 600.0);
    let list = page.display_list(&fonts).unwrap();
    list.items.iter().filter_map(|i| if let DisplayItem::Rect { rect: r, color, .. } = i { (color.r == 1).then_some([r.x, r.y, r.w, r.h].map(|v| v.round() as i32)) } else { None }).collect()
}

#[test]
fn subgrid_columns() {
    let t = |outer: &str, inner: &str, items: &str| boxes(&format!("<div class=g style='grid-template-columns:{outer}'><div style='grid-column:1/-1;display:grid;grid-template-columns:subgrid;{inner}'>{items}</div></div>"));
    assert_eq!(t("100px 300px", "", "<b>a</b><b>b</b>"), [[0, 0, 100, 10], [100, 0, 300, 10]]);
    // Its edges are taken from the first and the last track, gaps are shared.
    assert_eq!(t("100px 280px;gap:20px", "padding:5px", "<b>a</b><b>b</b>"), [[5, 5, 95, 10], [120, 5, 275, 10]]);
    // A gap of its own is centred on the outer one.
    assert_eq!(t("100px 280px;gap:20px", "column-gap:10px", "<b>a</b><b>b</b>"), [[0, 0, 105, 10], [115, 0, 285, 10]]);
    // What is in it sizes the outer tracks.
    assert_eq!(t("auto 1fr", "", "<b><p style='width:70px'>a</p></b><b>b</b>"), [[0, 0, 70, 10], [70, 0, 330, 10]]);
    // Names of the outer grid and its own.
    assert_eq!(t("[x] 100px [y] 300px", "grid-template-columns:subgrid [] [k]", "<b style='grid-column:y'>a</b><b style='grid-column:1/k'>b</b>"), [[100, 0, 300, 10], [0, 10, 100, 10]]);
}

#[test]
fn subgrid_rows_line_up_cards() {
    let card = |h: i32| format!("<div style='grid-row:span 2;display:grid;grid-template-rows:subgrid'><b><p style='height:{h}px'></p></b><b>x</b></div>");
    let b = boxes(&format!("<div class=g style='grid-template-columns:200px 200px'>{}{}</div>", card(30), card(50)));
    assert_eq!(b, [[0, 0, 200, 50], [0, 50, 200, 10], [200, 0, 200, 50], [200, 50, 200, 10]]);
}

#[test]
fn without_an_outer_grid_subgrid_is_none() {
    assert_eq!(boxes("<div class=g style='grid-template-columns:subgrid'><b>a</b><b>b</b></div>"), [[0, 0, 400, 10], [0, 10, 400, 10]]);
}

#[test]
fn absolute_children_use_their_area() {
    let t = |s: &str| boxes(&format!("<div class=g style='position:relative;padding:5px;grid-template:20px 30px/100px 100px 1fr;gap:10px'><b style='position:absolute;{s}'></b></div>"))[0];
    assert_eq!(t("grid-area:2/2/3/3;inset:0"), [115, 35, 100, 30]);
    // An end that is auto is the edge of the container.
    assert_eq!(t("grid-column:2;inset:0"), [115, 0, 295, 70]);
    assert_eq!(t("grid-column:2/3;inset:0"), [115, 0, 100, 70]);
    assert_eq!(t("grid-column:2/span 2;top:0;bottom:0;right:1px;width:7px"), [397, 0, 7, 70]);
    assert_eq!(t("inset:0"), [0, 0, 410, 70]);
}

#[test]
fn baselines() {
    let b = boxes("<div class=g style='grid-template-columns:50px 50px;align-items:baseline'><b style='padding-top:25px'>A</b><b>b</b></div><b style='display:block'>n</b>");
    assert_eq!(b, [[0, 0, 50, 35], [50, 25, 50, 10], [0, 35, 800, 10]]);
}
