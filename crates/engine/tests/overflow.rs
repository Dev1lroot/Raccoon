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

mod escaping {
    use raccoon_engine::dom::NodeId;
    use raccoon_engine::paint::DisplayItem;
    use raccoon_engine::{FontContext, Page, Url};

    fn page(html: &str) -> (Page, FontContext) {
        let mut fonts = FontContext::new();
        let mut p = Page::new(Url::parse("about:clip").unwrap(), &format!("<!doctype html><style>body{{margin:0}}</style>{html}"));
        p.layout(&mut fonts, 400.0, 300.0);
        p.display_list(&fonts);
        (p, fonts)
    }

    fn id(p: &Page, id: &str) -> NodeId {
        p.doc.descendants(NodeId::ROOT).into_iter().find(|&n| p.doc.element(n).is_some_and(|e| e.id.as_deref() == Some(id))).unwrap()
    }

    /// The clips around the rectangle painted in rgb(red, 0, 0).
    fn clips((p, fonts): (&mut Page, &FontContext), red: u8) -> usize {
        let mut depth = 0;
        for i in &p.display_list(fonts).unwrap().items {
            match i {
                DisplayItem::PushClip(_) | DisplayItem::PushRoundClip { .. } => depth += 1,
                DisplayItem::PopClip => depth -= 1,
                DisplayItem::Rect { color, .. } if color.r == red => return depth,
                _ => {}
            }
        }
        panic!("not painted");
    }

    /// Google's consent dialog: `position: fixed` in a parent of no height
    /// that hides its overflow.
    #[test]
    fn positioned_boxes_escape_clips_inside_their_containing_block() {
        let (mut p, f) = page(
            "<style>.w{overflow:hidden;height:0}div div{width:20px;height:20px}</style><div class=w>\
             <div id=f style='position:fixed;top:50px;left:10px;background:rgb(1,0,0)'></div>\
             <div id=a style='position:absolute;top:90px;left:10px;background:rgb(2,0,0)'></div>\
             <div id=r style='position:relative;top:130px;left:10px;background:rgb(3,0,0)'></div></div>",
        );
        assert_eq!((clips((&mut p, &f), 1), clips((&mut p, &f), 2), clips((&mut p, &f), 3)), (0, 0, 1));
        assert_eq!(p.hit_test(15.0, 55.0, 0.0), Some(id(&p, "f")));
        assert_eq!(p.hit_test(15.0, 95.0, 0.0), Some(id(&p, "a")));
        assert_ne!(p.hit_test(15.0, 135.0, 0.0), Some(id(&p, "r")));
        // The clipping box is the containing block, or inside it is one.
        let (mut p, f) = page(
            "<style>.w{overflow:hidden;height:9px}i{position:absolute;top:0;width:5px;height:5px}</style>\
             <div class=w style='position:relative'><i style='background:rgb(1,0,0)'></i></div>\
             <div class=w><div style='position:relative'><i style='background:rgb(2,0,0)'></i></div></div>",
        );
        assert_eq!((clips((&mut p, &f), 1), clips((&mut p, &f), 2)), (1, 1));
    }

    #[test]
    fn padding_alone_does_not_scroll() {
        let (mut p, _) = page("<div id=a style='overflow:auto;padding:20px;border:5px solid;width:50px;height:50px'>x</div>");
        assert!(p.scroll_regions.is_empty());
        let a = id(&p, "a");
        assert_eq!(p.client_size(a), Some((90.0, 90.0)));
        let (p, _) = page("<div style='overflow:auto;padding:20px;width:50px;height:50px'><p style='margin:0;height:80px'></div>");
        assert_eq!(p.scroll_regions[0].max_y, 30.0);
    }

    #[test]
    fn old_clip_property() {
        let (mut p, f) = page("<b style='position:absolute;clip:rect(1px,1px,1px,1px);width:9px;height:9px;background:rgb(1,0,0)'></b><b style='display:block;clip:rect(0 0 0 0);width:9px;height:9px;background:rgb(2,0,0)'></b>");
        assert_eq!((clips((&mut p, &f), 1), clips((&mut p, &f), 2)), (1, 0));
    }

    #[test]
    fn block_buttons_fit_their_text() {
        let (mut p, _) = page("<style>button{display:block;padding:0;border:0}</style><button id=a>x</button><button id=b style='width:200px'>x</button><button id=c style='margin:0 auto'>x</button><div style='display:flex;flex-direction:column;width:300px'><button id=d>x</button></div>");
        let mut r = |n| {
            let i = id(&p, n);
            p.client_size(i).unwrap().0
        };
        let (ra, rb, rc, rd) = (r("a"), r("b"), r("c"), r("d"));
        assert!(ra < 40.0 && rc < 40.0, "{ra} {rc}");
        assert_eq!((rb, rd), (200.0, 300.0));
    }
}
