// SPDX-License-Identifier: AGPL-3.0-or-later
//! Text as the user sees it: find in page and `innerText`.

use raccoon_engine::dom::NodeId;
use raccoon_engine::paint::DisplayItem;
use raccoon_engine::{FontContext, Page, Url};

fn page(html: &str) -> (Page, FontContext) {
    let mut fonts = FontContext::new();
    let mut page = Page::new(Url::parse("about:find").unwrap(), html);
    page.layout(&mut fonts, 300.0, 600.0);
    (page, fonts)
}

fn count(html: &str, q: &str) -> usize {
    let (mut p, _) = page(html);
    p.set_find(Some((q.into(), 0)));
    p.found().len()
}

#[test]
fn finds_what_is_shown() {
    let html = "<!DOCTYPE html><p>Banana bread and <b>ban</b>ANAS</p><p>bread</p><p style='display:none'>banana</p><p style='user-select:none'>Banana</p>";
    // Inside of words, in any case, across elements; not what is hidden.
    assert_eq!(count(html, "banana"), 3);
    assert_eq!(count(html, "an"), 6 + 1);
    assert_eq!(count(html, "bread  and"), 1);
    assert_eq!(count(html, "nanas bread"), 0, "matches stay in their paragraph");
    assert_eq!(count(html, ""), 0);
    assert_eq!(count(html, "zebra"), 0);
    // However the lines are broken.
    let long = "<!DOCTYPE html><div style='width:60px'>one two three four five six</div>";
    assert_eq!(count(long, "two three four"), 1);
}

#[test]
fn matches_are_marked() {
    let (mut p, fonts) = page("<!DOCTYPE html><p>raccoon raccoon</p>");
    let marks = |p: &mut Page| p.display_list(&fonts).unwrap().items.iter().filter(|i| matches!(i, DisplayItem::Rect { color, .. } if color.r == 0xff && color.b < 0x60)).count();
    assert_eq!(marks(&mut p), 0);
    p.set_find(Some(("cc".into(), 1)));
    assert_eq!(marks(&mut p), 2);
    assert!(p.found()[0].x < p.found()[1].x);
    p.set_find(None);
    assert_eq!(marks(&mut p), 0);
}

#[test]
fn inner_text() {
    let text = |html: &str| {
        let (p, _) = page(html);
        let body = p.doc.descendants(NodeId::ROOT).into_iter().find(|&n| p.doc.tag_name(n) == Some("body")).unwrap();
        p.inner_text(body).unwrap()
    };
    assert_eq!(text("<!DOCTYPE html><body>a <br> b<p>c   d</p><div>e<span> f</span></div>g"), "a\nb\n\nc d\n\ne f\ng");
    assert_eq!(text("<!DOCTYPE html><body><script>x</script>a<i style='display:none'>b</i><i style='visibility:hidden'>c</i><pre>1  2\n3</pre>"), "a\n1  2\n3");
    assert_eq!(text("<!DOCTYPE html><body><table><tr><td>1<td>2<tr><td>3<td>4</table>"), "1\t2\n3\t4");
}

#[test]
fn valid_and_invalid() {
    let html = "<!DOCTYPE html><style>:invalid{background:rgb(1,0,0)}:valid{background:rgb(2,0,0)}</style>\
        <input required><input required value=x><input type=email value=a@b.c><input type=email value='a b'><input type=hidden required><p>x";
    let (mut p, fonts) = page(html);
    let c: Vec<u8> = p.display_list(&fonts).unwrap().items.iter().filter_map(|i| match i {
        DisplayItem::Rect { color, .. } if color.g == 0 && color.b == 0 && (1..3).contains(&color.r) => Some(color.r),
        _ => None,
    }).collect();
    assert_eq!(c, [1, 2, 2, 1]);
}
