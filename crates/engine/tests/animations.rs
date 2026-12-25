// SPDX-License-Identifier: AGPL-3.0-or-later
//! CSS animations, transitions and script animations.

use raccoon_engine::anim::script_timing;
use raccoon_engine::dom::NodeId;
use raccoon_engine::paint::DisplayItem;
use raccoon_engine::{FontContext, Page, Url};

struct T {
    page: Page,
    fonts: FontContext,
}

fn load(html: &str) -> T {
    let mut t = T { page: Page::new(Url::parse("about:anim").unwrap(), &format!("<!doctype html><style>body{{margin:0}}</style>{html}")), fonts: FontContext::new() };
    t.page.set_time(0.0);
    t.page.layout(&mut t.fonts, 800.0, 600.0);
    t.page.display_list(&t.fonts);
    t
}

impl T {
    fn at(&mut self, ms: f64) {
        self.page.set_time(ms);
        self.page.animate(0.0);
        self.page.layout(&mut self.fonts, 800.0, 600.0);
        self.page.display_list(&self.fonts);
    }
    fn id(&self, id: &str) -> NodeId {
        self.page.doc.descendants(NodeId::ROOT).into_iter().find(|&n| self.page.doc.element(n).is_some_and(|e| e.id.as_deref() == Some(id))).unwrap()
    }
    fn opacity(&self, id: &str) -> f32 {
        self.page.computed_style(self.id(id)).unwrap().opacity
    }
    fn x(&mut self, id: &str) -> f32 {
        let n = self.id(id);
        self.page.element_rect(n).unwrap().x
    }
    fn width(&mut self, id: &str) -> f32 {
        let n = self.id(id);
        self.page.element_rect(n).unwrap().w
    }
    fn set(&mut self, id: &str, name: &str, value: &str) {
        let n = self.id(id);
        self.page.doc.set_attr(n, name, value);
        self.page.note_attr(n, name);
        self.page.layout(&mut self.fonts, 800.0, 600.0);
    }
    fn events(&mut self) -> Vec<(&'static str, String)> {
        self.page.take_animation_events().into_iter().map(|e| (e.kind, e.name)).collect()
    }
}

fn near(a: f32, b: f32) {
    assert!((a - b).abs() < 0.02 * b.abs().max(1.0), "{a} is not {b}");
}

#[test]
fn keyframes_iterate_alternate_and_fill() {
    let mut t = load(
        "<style>@keyframes f{from{opacity:0}to{opacity:1}}\
         #a{animation:f 1s linear 500ms 2 alternate both}#b{animation:f 1s linear}#c{animation:f 1s steps(2) infinite}</style><p id=a>a<p id=b>b<p id=c>c",
    );
    near(t.opacity("a"), 0.0);
    t.at(1000.0);
    near(t.opacity("a"), 0.5);
    t.at(1100.0);
    near(t.opacity("a"), 0.6);
    near(t.opacity("b"), 1.0); // over, no fill
    near(t.opacity("c"), 0.0);
    t.at(1700.0);
    near(t.opacity("a"), 0.8); // coming back
    near(t.opacity("c"), 0.5);
    t.at(5000.0);
    near(t.opacity("a"), 0.0);
}

#[test]
fn transforms_move_boxes_without_a_layout_and_orbit() {
    let mut t = load(
        "<style>@keyframes m{to{transform:translateX(200px)}}@keyframes o{from{transform:rotate(0deg) translateX(100px)}to{transform:rotate(360deg) translateX(100px)}}\
         #a,#o{width:50px;height:10px}#a{animation:m 1s linear infinite}#o{animation:o 1s linear infinite}</style><div id=a><b id=k>x</b></div><div id=o></div>",
    );
    assert_eq!(t.x("a"), 0.0);
    t.page.set_time(500.0);
    t.page.animate(0.0);
    assert!(!t.page.needs_layout(), "only looks change");
    assert!(t.page.needs_paint());
    near(t.x("a"), 100.0);
    near(t.x("k"), 100.0); // children come along
    near(t.x("o"), -100.0); // half way round
    t.at(250.0 + 1000.0);
    near(t.x("a"), 50.0);
    near(t.x("o"), 0.0);
}

#[test]
fn what_is_outside_the_viewport_is_not_repainted() {
    let mut t = load("<style>@keyframes f{to{opacity:0}}div{height:2000px}#a{height:20px;animation:f 1s linear infinite}</style><div></div><p id=a>a");
    t.page.set_time(300.0);
    t.page.animate(0.0);
    assert!(!t.page.needs_paint() && !t.page.needs_layout());
    near(t.opacity("a"), 0.7);
    // Scrolled into view it must be right.
    t.page.set_time(400.0);
    t.page.animate(1800.0);
    assert!(t.page.needs_paint());
}

#[test]
fn layout_properties_and_inherited_ones() {
    let mut t = load(
        "<style>@keyframes w{from{width:100px;color:rgb(0,0,0)}to{width:300px;color:rgb(200,0,0)}}#a{animation:w 1s linear infinite}\
         @keyframes c{to{color:rgb(0,100,0)}}#c{color:#000;animation:c 1s linear infinite}</style><div id=a><i id=k>x</i></div><p id=c><u id=u>text</u>",
    );
    near(t.width("a"), 100.0);
    t.at(500.0);
    near(t.width("a"), 200.0);
    assert_eq!(t.page.computed_style(t.id("k")).unwrap().color.r, 100);
    assert_eq!(t.page.computed_style(t.id("u")).unwrap().color.g, 50);
    let greens = t.page.display_list(&t.fonts).unwrap().items.iter().filter(|i| matches!(i, DisplayItem::Glyphs { color, .. } if color.g == 50)).count();
    assert!(greens > 0, "the text is painted in the new colour");
}

#[test]
fn transitions_start_reverse_and_report() {
    let mut t = load("<style>#a{width:50px;height:9px;opacity:0;transition:opacity 1s linear, transform .5s linear .5s}#a.on{opacity:1;transform:translateX(100px)}</style><div id=a></div>");
    t.at(100.0);
    assert!(t.events().is_empty(), "nothing runs at first");
    t.set("a", "class", "on");
    near(t.opacity("a"), 0.0);
    t.at(600.0);
    near(t.opacity("a"), 0.5);
    near(t.x("a"), 0.0);
    t.at(850.0);
    near(t.x("a"), 50.0);
    t.at(1200.0);
    near(t.opacity("a"), 1.0);
    near(t.x("a"), 100.0);
    let ev = t.events();
    assert!(ev.contains(&("transitionrun", "opacity".into())) && ev.contains(&("transitionend", "opacity".into())) && ev.contains(&("transitionend", "transform".into())), "{ev:?}");
    // Turned round after 40%, it is back after another 40%.
    t.set("a", "class", "");
    t.at(1600.0);
    near(t.opacity("a"), 0.6);
    t.set("a", "class", "on");
    t.at(1800.0);
    near(t.opacity("a"), 0.8);
    t.at(2010.0);
    near(t.opacity("a"), 1.0);
}

#[test]
fn events_pause_and_restart() {
    let mut t = load("<style>@keyframes f{from{opacity:0}}#a{animation:f 100ms linear 2}.p{animation-play-state:paused!important}.n{display:none}</style><p id=a>a");
    t.at(50.0);
    t.set("a", "class", "p");
    t.at(5000.0);
    near(t.opacity("a"), 0.5);
    assert_eq!(t.page.next_animation(), None, "a paused animation needs no frames");
    t.set("a", "class", "");
    t.at(5060.0);
    t.at(5200.0);
    assert_eq!(t.events(), [("animationstart", "f".to_owned()), ("animationiteration", "f".to_owned()), ("animationend", "f".to_owned())]);
    // Hidden and shown again, it starts over.
    t.set("a", "class", "n");
    t.set("a", "class", "");
    t.at(5250.0);
    near(t.opacity("a"), 0.5);
}

#[test]
fn pseudo_elements_in_flex_and_custom_properties() {
    let mut t = load(
        "<style>@property --n{syntax:'<number>';inherits:false;initial-value:0}@keyframes p{to{transform:translateX(100px)}}@keyframes n{to{--n:1}}\
         #a{display:flex}#a::before{content:'';width:10px;height:10px;background:rgb(7,0,0);animation:p 1s linear infinite}#n{opacity:var(--n);animation:n 1s linear infinite}</style><div id=a>x</div><p id=n>n",
    );
    t.page.set_time(500.0);
    t.page.animate(0.0);
    t.page.layout(&mut t.fonts, 800.0, 600.0);
    let x = t.page.display_list(&t.fonts).unwrap().items.iter().find_map(|i| if let DisplayItem::Rect { rect, color, .. } = i { (color.r == 7).then_some(rect.x) } else { None }).unwrap();
    near(x, 50.0);
    near(t.opacity("n"), 0.5);
}

#[test]
fn a_finished_layout_transition_stays_finished() {
    let mut t = load("<style>#a{width:50px;height:9px;transition:width .2s linear}#a.on{width:150px}</style><div id=a></div><p id=b>b");
    t.set("a", "class", "on");
    for ms in [100.0, 190.0, 210.0, 230.0] {
        t.at(ms);
    }
    near(t.width("a"), 150.0);
    t.set("b", "class", "x");
    t.at(300.0);
    near(t.width("a"), 150.0);
    assert_eq!(t.events().iter().filter(|e| e.0 == "transitionend").count(), 1);
    assert_eq!(t.page.next_animation(), None);
}

#[test]
fn script_animations() {
    let mut t = load("<p id=a>a");
    let n = t.id("a");
    let id = t.page.start_animation(n, 0, "0%{opacity:0}100%{opacity:1}", script_timing(1000.0, 0.0, 1.0, "linear", "normal", "none"));
    t.at(250.0);
    near(t.opacity("a"), 0.25);
    t.page.control_animation(id, "pause", 0.0);
    t.at(900.0);
    near(t.opacity("a"), 0.25);
    near(t.page.animation_time(id).unwrap(), 250.0);
    t.page.control_animation(id, "play", 0.0);
    t.at(1400.0);
    near(t.opacity("a"), 0.75);
    t.at(2000.0);
    near(t.opacity("a"), 1.0);
    assert_eq!(t.events(), [("finish", String::new())]);
    assert_eq!(t.page.next_animation(), None);
}

#[test]
fn hovering_a_colour_needs_no_layout() {
    let mut t = load("<style>a{color:rgb(1,1,1)}a:hover{color:rgb(9,9,9)}a:hover b{opacity:.5}</style><p><a id=a href=x>link <b id=b>b</b></a>");
    let n = t.id("a");
    let before = t.page.element_rect(n);
    t.page.set_hover(Some(n));
    t.page.layout(&mut t.fonts, 800.0, 600.0);
    assert_eq!(t.page.computed_style(n).unwrap().color.r, 9);
    assert_eq!(t.opacity("b"), 0.5);
    assert_eq!(t.page.element_rect(n), before);
    let l = t.page.display_list(&t.fonts).unwrap();
    assert!(l.items.iter().all(|i| !matches!(i, DisplayItem::Glyphs { color, .. } if color.r == 1)));
}
