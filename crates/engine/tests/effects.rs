// SPDX-License-Identifier: AGPL-3.0-or-later
//! Display items of CSS effects: layered shadows, gradients, clips, masks,
//! transforms and gradient text.

use raccoon_engine::paint::{unpack_radius, DisplayItem, GradShape};
use raccoon_engine::{FontContext, Page, Url};

fn items(body: &str) -> Vec<DisplayItem> {
    let html = format!("<style>body{{margin:0}}div{{width:100px;height:50px}}</style>{body}");
    let mut fonts = FontContext::new();
    let mut page = Page::new(Url::parse("about:effects").unwrap(), &html);
    page.layout(&mut fonts, 800.0, 600.0);
    page.display_list(&fonts).unwrap().items.clone()
}

#[test]
fn shadows_paint_bottom_layer_first_and_inset_last() {
    let l = items("<div style='box-shadow:0 0 0 4px rgb(1,0,0),0 8px 16px rgb(2,0,0),inset 0 0 5px rgb(3,0,0)'></div>");
    let got: Vec<(u8, bool, f32)> = l.iter().filter_map(|i| if let DisplayItem::Shadow { color, inset, rect, .. } = i { Some((color.r, *inset, rect.w)) } else { None }).collect();
    assert_eq!(got, vec![(2, false, 100.0), (1, false, 108.0), (3, true, 100.0)]);
}

#[test]
fn radial_and_conic_gradients() {
    let l = items("<div style='background:radial-gradient(circle 20px at 30px 10px,red,blue)'></div><div style='background:conic-gradient(from 90deg,red,blue)'></div>");
    let shapes: Vec<GradShape> = l.iter().filter_map(|i| if let DisplayItem::Gradient { shape, .. } = i { Some(*shape) } else { None }).collect();
    assert!(matches!(shapes[0], GradShape::Radial { cx, cy, rx, ry } if cx == 30.0 && cy == 10.0 && rx == ry));
    assert_eq!(shapes[1], GradShape::Conic { cx: 50.0, cy: 25.0, from: 90.0 });
}

#[test]
fn rounded_overflow_clips_and_ellipses() {
    let l = items("<div style='overflow:hidden;border-radius:50%'>x</div>");
    let r = l.iter().find_map(|i| if let DisplayItem::PushRoundClip { radii, .. } = i { Some(radii[0]) } else { None }).unwrap();
    assert_eq!(unpack_radius(r), (50.0, 25.0));
}

#[test]
fn gradient_text_and_text_shadow() {
    let l = items("<div style='background:linear-gradient(red,blue);background-clip:text;color:transparent;text-shadow:1px 1px 2px red'>x</div>");
    assert!(!l.iter().any(|i| matches!(i, DisplayItem::Gradient { .. })), "the box itself is not painted");
    let g: Vec<(bool, f32)> = l.iter().filter_map(|i| if let DisplayItem::Glyphs { fill, blur, .. } = i { Some((fill.is_some(), *blur)) } else { None }).collect();
    assert_eq!(g, vec![(false, 2.0), (true, 0.0)]);
}

#[test]
fn transforms_wrap_positioned_descendants() {
    let l = items("<div style='transform:rotate(90deg)'><div style='position:absolute;background:rgb(9,0,0)'></div></div>");
    let at = |f: &dyn Fn(&DisplayItem) -> bool| l.iter().position(|i| f(i)).unwrap();
    let push = at(&|i| matches!(i, DisplayItem::PushTransform(_)));
    let child = at(&|i| matches!(i, DisplayItem::Rect { color, .. } if color.r == 9));
    let pop = at(&|i| matches!(i, DisplayItem::PopTransform));
    assert!(push < child && child < pop);
}

#[test]
fn clip_path_and_mask_are_balanced() {
    let l = items("<div style='clip-path:polygon(0 0,100% 0,50% 100%);mask:linear-gradient(#000,transparent);background:red'>x</div>");
    let n = |f: &dyn Fn(&DisplayItem) -> bool| l.iter().filter(|i| f(i)).count();
    assert_eq!(n(&|i| matches!(i, DisplayItem::PushMask { .. })), 2);
    assert_eq!(n(&|i| matches!(i, DisplayItem::PopMask)), 2);
}

#[test]
fn font_faces_are_picked_by_unicode_range() {
    let html = "<style>@font-face{font-family:F;src:url(cyr.woff2);unicode-range:U+400-45F,U+1E00-1E9F}\
        @font-face{font-family:F;src:url(lat.woff2);unicode-range:U+??,U+131}\
        body{font-family:F}</style>";
    let wanted = |text: &str| {
        let mut fonts = FontContext::new();
        let mut page = Page::new(Url::parse("https://t.example/").unwrap(), &format!("{html}{text}"));
        page.layout(&mut fonts, 800.0, 600.0);
        page.take_font_requests(9).iter().map(|u| u.path().to_owned()).collect::<Vec<_>>()
    };
    assert_eq!(wanted("abc"), ["/lat.woff2"]);
    assert_eq!(wanted("abc \u{1E01}"), ["/lat.woff2", "/cyr.woff2"]);
}

/// Colours of the backgrounds painted for `css` applied to `body`.
fn backgrounds(html: &str) -> Vec<(u8, u8, u8)> {
    items(html).iter().filter_map(|i| if let DisplayItem::Rect { color, .. } = i { Some((color.r, color.g, color.b)) } else { None }).collect()
}

#[test]
fn cascade_layers() {
    let one = |css: &str| backgrounds(&format!("<style>{css}</style><div id=i class=c></div>")).pop().unwrap();
    // Later layers win whatever the specificity; no layer beats all.
    assert_eq!(one("@layer a, b; @layer b { div { background: rgb(1,0,0) } } @layer a { #i { background: rgb(2,0,0) } }"), (1, 0, 0));
    assert_eq!(one("div { background: rgb(1,0,0) } @layer a { #i { background: rgb(2,0,0) } }"), (1, 0, 0));
    // A layer's own rules beat those of layers inside it.
    assert_eq!(one("@layer u { @layer c { .c { background: rgb(1,0,0) } } .c { background: rgb(2,0,0) } @layer d { .c { background: rgb(3,0,0) } } }"), (2, 0, 0));
    // For !important it is the other way round.
    assert_eq!(one("@layer a { div { background: rgb(1,0,0) !important } } @layer b { #i { background: rgb(2,0,0) !important } } #i { background: rgb(3,0,0) !important }"), (1, 0, 0));
}

#[test]
fn blurred_gradients_are_not_cut_at_the_box() {
    let l = items("<div style='background:linear-gradient(90deg,red,blue) 0 0/200% auto;filter:blur(12px)'></div>");
    let g = l.iter().position(|i| matches!(i, DisplayItem::Gradient { blur, .. } if *blur > 0.0)).unwrap();
    assert!(!l[..g].iter().any(|i| matches!(i, DisplayItem::PushClip(_) | DisplayItem::PushRoundClip { .. })));
}

#[test]
fn cjk_punctuation_does_not_begin_a_line() {
    let l = items("<p style='width:60px;font-size:20px;margin:0'>ああに！あ</p>");
    let mut rows: Vec<(i32, usize)> = Vec::new();
    for i in &l {
        if let DisplayItem::Glyphs { y, glyphs, .. } = i {
            match rows.last_mut() {
                Some(r) if r.0 == *y as i32 => r.1 += glyphs.len(),
                _ => rows.push((*y as i32, glyphs.len())),
            }
        }
    }
    // Three fit, but "！" takes the character before it along.
    assert_eq!(rows.iter().map(|r| r.1).collect::<Vec<_>>(), [2, 3]);
}

#[test]
fn size_containment_hides_the_content_width() {
    let width = |css: &str| {
        let l = items(&format!("<div style='float:left;width:auto;height:auto;background:rgb(7,0,0)'><div style='width:auto;{css}'><p style='width:300px;height:9px'></p></div></div>"));
        l.iter().find_map(|i| if let DisplayItem::Rect { rect, color, .. } = i { (color.r == 7).then_some(rect.w) } else { None }).unwrap_or(0.0)
    };
    assert_eq!(width(""), 300.0);
    assert_eq!(width("container: card / inline-size;padding:0 5px"), 10.0);
}

#[test]
fn custom_property_initial_values() {
    let one = |css: &str, body: &str| backgrounds(&format!("<style>{css}</style>{body}")).pop().unwrap();
    let div = "<div class=o><div class=c></div></div>";
    // `initial` makes a custom property invalid: the fallback is used.
    assert_eq!(one(".o { --c: rgb(1,0,0) } .c { --c: initial; background: var(--c, rgb(2,0,0)) }", div), (2, 0, 0));
    // Registered: not inherited, starts at its initial value.
    let reg = "@property --c { syntax: '*'; inherits: false; initial-value: rgb(3,0,0) }";
    assert_eq!(one(&format!("{reg} .o {{ --c: rgb(1,0,0) }} .c {{ background: var(--c) }}"), div), (3, 0, 0));
}

#[test]
fn balanced_text_has_even_lines() {
    let ends = |css: &str| {
        let l = items(&format!("<p style='width:200px;height:auto;margin:0;font-size:20px;{css}'>aaaa aaaa aaaa aaaa aaaa</p>"));
        let mut rows: Vec<(i32, f32)> = Vec::new();
        for i in &l {
            if let DisplayItem::Glyphs { x, y, .. } = i {
                match rows.last_mut() {
                    Some(r) if r.0 == *y as i32 => r.1 = *x,
                    _ => rows.push((*y as i32, *x)),
                }
            }
        }
        rows
    };
    let (plain, balanced) = (ends(""), ends("text-wrap:balance"));
    assert_eq!(plain.len(), balanced.len());
    assert!(balanced[0].1 < plain[0].1, "{plain:?} {balanced:?}");
}

#[test]
fn svg_proportions_come_from_the_view_box() {
    let l = items("<div style='float:left;width:auto;height:auto;background:rgb(7,0,0)'><svg viewBox='0 0 80 20' style='display:block;height:10px;max-width:100%'></svg></div>");
    let w = l.iter().find_map(|i| if let DisplayItem::Rect { rect, color, .. } = i { (color.r == 7).then_some(rect.w) } else { None });
    assert_eq!(w, Some(40.0));
}

#[test]
fn flex_sizes_images_and_leaves_form_controls_alone() {
    let html = "<style>body{margin:0}.f{display:flex;width:500px}img{flex:0 1 200px;height:auto;min-width:0}textarea{display:flex;padding:0;border:0}\
        button{position:relative;display:block;height:60px;padding:0;border:0}button div{position:absolute;inset:0;background:rgb(7,0,0)}</style>\
        <div class=f><img src='x.png'></div><textarea>typed</textarea><button>b<div></div></button>";
    let mut fonts = FontContext::new();
    let mut page = Page::new(Url::parse("https://e.test/").unwrap(), html);
    page.layout(&mut fonts, 800.0, 600.0);
    page.set_image_size(&Url::parse("https://e.test/x.png").unwrap(), 400.0, 100.0);
    page.layout(&mut fonts, 800.0, 600.0);
    let node = |p: &Page, tag: &str| p.doc.elements_by_tag(tag)[0];
    let (img, button) = (node(&page, "img"), node(&page, "button"));
    let r = page.element_rect(img).unwrap();
    assert_eq!((r.w, r.h), (200.0, 50.0));
    let b = page.element_rect(button).unwrap();
    let l = page.display_list(&fonts).unwrap();
    // The box behind a button's text covers the button.
    let back = l.items.iter().find_map(|i| if let DisplayItem::Rect { rect, color, .. } = i { (color.r == 7).then_some(*rect) } else { None }).unwrap();
    assert_eq!((back.y, back.h), (b.y, b.h));
    let glyphs = l.items.iter().filter(|i| matches!(i, DisplayItem::Glyphs { .. })).count();
    assert!(glyphs >= 2, "the text of the textarea and of the button");
}
