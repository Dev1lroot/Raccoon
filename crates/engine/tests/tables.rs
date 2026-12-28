// SPDX-License-Identifier: AGPL-3.0-or-later
//! The widths of table columns.

use raccoon_engine::paint::DisplayItem;
use raccoon_engine::{FontContext, Page, Url};

/// The widths of the coloured cells, in order.
fn widths(html: &str) -> Vec<f32> {
    let mut fonts = FontContext::new();
    let mut page = Page::new(Url::parse("about:t").unwrap(), &format!("<style>body{{margin:0}}table{{border-spacing:0}}td{{padding:0;background:rgb(1,2,3)}}p{{margin:0;width:500px}}</style>{html}"));
    page.layout(&mut fonts, 800.0, 600.0);
    let list = page.display_list(&fonts).unwrap();
    list.items.iter().filter_map(|i| if let DisplayItem::Rect { rect, color, .. } = i { (color.r == 1).then_some(rect.w.round()) } else { None }).collect()
}

#[test]
fn fixed_layout() {
    let t = |style: &str, cells: &str| widths(&format!("<table style='table-layout:fixed;{style}'>{cells}</table>"));
    // Content does not count, nor do later rows.
    assert_eq!(t("width:400px", "<tr><td style='width:100px'>a<td><p>b</p><td>c<tr><td style='width:300px'>a<td>b<td>c"), [100.0, 150.0, 150.0, 100.0, 150.0, 150.0]);
    assert_eq!(t("width:400px", "<tr><td colspan=2 style='width:50%'>a<td>c<tr><td>a<td>b<td>c"), [200.0, 200.0, 100.0, 100.0, 200.0]);
    assert_eq!(t("width:400px", "<tr><td style='width:50px'>a<td style='width:150px'>b"), [100.0, 300.0]);
    // Without a width it is an ordinary table.
    assert_eq!(t("", "<tr><td><p>b</p>"), [500.0]);
}

#[test]
fn columns() {
    let t = |cells: &str| widths(&format!("<table style='width:400px'>{cells}</table>"));
    assert_eq!(t("<col style='width:300px'><col><tr><td>a<td>b"), [300.0, 100.0]);
    assert_eq!(t("<colgroup width=0 style='width:25%'><col span=2></colgroup><tr><td>a<td>b<td>c"), [100.0, 100.0, 200.0]);
    assert_eq!(t("<colgroup><col width=80></colgroup><tr><td>a<td>b"), [80.0, 320.0]);
}
