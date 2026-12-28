// SPDX-License-Identifier: AGPL-3.0-or-later
//! `text-overflow: ellipsis`, `-webkit-line-clamp`, proportions of inline
//! SVGs and the corners of bordered boxes (Google's results page).

use raccoon_engine::paint::DisplayItem;
use raccoon_engine::{FontContext, Page, Rect, Url};

fn items(html: &str) -> Vec<DisplayItem> {
    let mut fonts = FontContext::new();
    let mut page = Page::new(Url::parse("about:e").unwrap(), &format!("<!doctype html><style>body{{margin:0;font:16px sans-serif}}</style>{html}"));
    page.layout(&mut fonts, 800.0, 600.0);
    for u in page.take_image_requests() {
        page.set_image_size(&u, 24.0, 24.0);
    }
    page.layout(&mut fonts, 800.0, 600.0);
    page.display_list(&fonts).unwrap().items.clone()
}

/// Texts: x, y, number of glyphs.
fn texts(l: &[DisplayItem]) -> Vec<(f32, f32, usize)> {
    l.iter().filter_map(|i| if let DisplayItem::Glyphs { x, y, glyphs, .. } = i { Some((*x, *y, glyphs.len())) } else { None }).collect()
}

fn shown(l: &[DisplayItem]) -> usize {
    texts(l).iter().map(|t| t.2).sum()
}

fn rect_of(l: &[DisplayItem], blue: u8) -> Rect {
    l.iter().find_map(|i| if let DisplayItem::Rect { rect, color, .. } = i { (color.b == blue && color.r == 1).then_some(*rect) } else { None }).expect("painted")
}

const CUT: &str = "width:80px;overflow:hidden;text-overflow:ellipsis;white-space:nowrap";

#[test]
fn long_lines_end_with_an_ellipsis() {
    let all = shown(&items("<div style='white-space:nowrap'>Vase with Fifteen Sunflowers</div>"));
    let l = items(&format!("<div style='{CUT}'>Vase with Fifteen Sunflowers</div>"));
    assert!(shown(&l) < all, "text is cut");
    assert!(texts(&l).iter().all(|t| t.0 < 80.0));
    // Text that fits, and boxes that do not clip, are left alone.
    assert_eq!(shown(&items(&format!("<div style='{CUT}'>Vase</div>"))), 4);
    assert_eq!(shown(&items(&format!("<div style='{CUT};overflow:visible'>Vase with Fifteen Sunflowers</div>"))), all);
}

#[test]
fn inline_boxes_behind_the_ellipsis_are_hidden() {
    let l = items(&format!("<div style='{CUT}'>Vase <i style='display:inline-block;width:70px;height:9px;background:rgb(1,2,3)'></i></div>"));
    assert!(!l.iter().any(|i| matches!(i, DisplayItem::Rect { color, .. } if color.b == 3)));
    assert_eq!(shown(&l), 5, "Vase and the ellipsis");
}

#[test]
fn right_to_left_lines_are_cut_on_the_left() {
    let l = items(&format!("<div dir=rtl style='{CUT}'>שלום עולם שלום עולם שלום עולם</div>"));
    assert!(texts(&l).iter().all(|t| t.0 >= -0.5), "{:?}", texts(&l));
}

fn clamped(style: &str, n: u32) -> (usize, f32) {
    let l = items(&format!(
        "<div style='width:120px;line-height:20px;overflow:hidden;display:-webkit-box;-webkit-box-orient:vertical;-webkit-line-clamp:{n};{style}'>\
         Vincent van Gogh paintings: from Starry Night to Sunflowers and many more</div><p style='margin:0;height:5px;background:rgb(1,2,9)'></p>"
    ));
    (shown(&l), rect_of(&l, 9).y)
}

#[test]
fn line_clamp_limits_the_height() {
    assert_eq!(clamped("", 1).1, 20.0);
    assert_eq!(clamped("", 2).1, 40.0);
    assert_eq!(clamped("word-break:break-all", 1).1, 20.0);
    // Not clamped: fewer lines than allowed.
    assert!(clamped("", 50).1 < 200.0);
}

#[test]
fn line_clamp_counts_lines_of_nested_blocks() {
    let l = items(
        "<div style='width:90px;line-height:20px;overflow:hidden;display:-webkit-box;-webkit-box-orient:vertical;-webkit-line-clamp:3'>\
         <div>one</div><div>two two two two two two two two two two</div></div><p style='margin:0;height:5px;background:rgb(1,2,9)'></p>",
    );
    assert_eq!(rect_of(&l, 9).y, 60.0);
}

#[test]
fn inline_svgs_keep_their_proportions() {
    let image = |attr: &str| {
        let l = items(&format!("<svg viewBox='0 0 24 24' {attr} style='display:block;width:24px;height:48px'><path d='M0 0h24v24z'/></svg>"));
        l.iter().find_map(|i| if let DisplayItem::Image { rect, .. } = i { Some(*rect) } else { None }).unwrap()
    };
    let r = image("");
    assert_eq!((r.y, r.w, r.h), (12.0, 24.0, 24.0));
    assert_eq!(image("preserveAspectRatio='xMidYMin meet'").y, 0.0);
    assert_eq!(image("preserveAspectRatio='none'").h, 48.0);
}

#[test]
fn background_does_not_reach_the_edge_of_an_opaque_round_border() {
    let bg = |border: &str| rect_of(&items(&format!("<div style='width:96px;height:36px;border:2px solid {border};border-radius:20px;background:rgb(1,2,3)'></div>")), 3);
    assert_eq!(bg("white"), Rect::new(1.0, 1.0, 98.0, 38.0));
    assert_eq!(bg("rgba(0,0,0,.2)"), Rect::new(0.0, 0.0, 100.0, 40.0));
}

#[test]
fn absolute_blocks_without_insets_start_their_own_line() {
    let at = |display: &str| rect_of(&items(&format!("<div style='line-height:20px'>Collection<span style='display:{display};position:absolute;width:9px;height:9px;background:rgb(1,2,3)'></span></div>")), 3);
    assert_eq!((at("block").x, at("block").y), (0.0, 20.0));
    assert!(at("inline-block").x > 20.0 && at("inline").y == 0.0);
}

#[test]
fn a_web_font_shows_as_soon_as_it_arrives() {
    // Nothing else changes when it does; another weight never stands in.
    let mut fonts = FontContext::new();
    let html = "<style>@font-face{font-family:W;font-weight:400;src:url(http://t/a)}@font-face{font-family:W;font-weight:700;src:url(http://t/b)}\
                p{font-family:W,serif}</style><p>text<p><b>bold</b>";
    let mut page = Page::new(Url::parse("http://t/").unwrap(), html);
    page.layout(&mut fonts, 800.0, 600.0);
    let urls = page.take_font_requests(9);
    assert_eq!(urls.len(), 2);
    let faces = |page: &mut Page, fonts: &FontContext| -> Vec<_> {
        page.display_list(fonts).unwrap().items.iter().filter_map(|i| if let DisplayItem::Glyphs { glyphs, .. } = i { Some(glyphs[0].face) } else { None }).collect()
    };
    let before = faces(&mut page, &fonts);
    let web = fonts.resolve(&["monospace".into()], raccoon_engine::font::FaceStyle::new(false, false));
    page.add_font(&urls.iter().find(|u| u.path() == "/b").unwrap(), Some(web));
    page.layout(&mut fonts, 800.0, 600.0);
    let after = faces(&mut page, &fonts);
    assert_eq!(after[0], before[0], "the regular text waits for its own file");
    assert_ne!(after[1], before[1], "the bold text uses the new font");
}
