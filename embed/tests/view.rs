// SPDX-License-Identifier: AGPL-3.0-or-later
//! A page as another program embeds it: see-through where it is empty, talking both ways, taking input.

use std::sync::Arc;
use std::time::{Duration, Instant};

use raccoon_app::content::Mods;
use raccoon_app::embed::{self, Input, Options, View};

const PAGE: &str = r#"<!DOCTYPE html><html><head><link rel="stylesheet" href="css/look.css"></head><body>
<div id="bar"></div><button id="b">x</button><input id="i">
<script type="module">
import { twice } from "./lib.js";
hud.on = t => { document.getElementById("bar").style.width = twice(+t) + "px"; hud.post("bar " + t); };
document.getElementById("b").addEventListener("click", () => { hud.post("clicked"); });
document.getElementById("i").addEventListener("input", e => hud.post("typed " + e.target.value));
fetch("data.json").then(r => r.json()).then(d => { localStorage.setItem("kept", "a\tb\n" + d.n); hud.post("ready " + localStorage.getItem("before")); });
</script></body></html>"#;
const CSS: &str = "html,body{margin:0} #bar{position:absolute;left:10px;top:10px;height:20px;width:40px;background:rgba(255,0,0,.5)}
#b{position:absolute;left:10px;top:60px;width:60px;height:30px} #i{position:absolute;left:10px;top:120px;width:100px;height:24px}";
const BRIDGE: &str = "(function (post) { const h = { post, on: null }; globalThis.hud = h; return t => { if (h.on) h.on(t); }; })";

struct Seen {
    serial: u64,
    w: usize,
    px: Vec<u8>,
}
impl Seen {
    fn at(&self, x: usize, y: usize) -> [u8; 4] {
        self.px[(y * self.w + x) * 4..][..4].try_into().unwrap()
    }
}

fn wait(v: &View, what: &str) {
    let end = Instant::now() + Duration::from_secs(20);
    while Instant::now() < end {
        match v.message() {
            Some(m) if m == what => return,
            Some(m) => eprintln!("(also: {m})"),
            None => std::thread::sleep(Duration::from_millis(5)),
        }
    }
    panic!("the page never said {what:?}");
}

fn picture(v: &View, s: &mut Seen, ok: impl Fn(&Seen) -> bool) {
    let end = Instant::now() + Duration::from_secs(20);
    while Instant::now() < end {
        v.picture(s.serial, |p| *s = Seen { serial: p.serial, w: p.width as usize, px: p.pixels.clone() });
        if s.serial > 0 && ok(s) {
            return;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    panic!("the picture never came to look right");
}

#[test]
fn a_page_as_a_layer() {
    embed::set_storage([("before".to_owned(), "here".to_owned())].into());
    let files = Arc::new(|p: &str| -> Option<Vec<u8>> {
        Some(match p {
            "ui/index.html" => PAGE,
            "ui/css/look.css" => CSS,
            "ui/lib.js" => "export const twice = n => n * 2;",
            "ui/data.json" => "{\"n\": 7}",
            _ => return None,
        }.as_bytes().to_vec())
    });
    let v = View::open(Options { width: 200, height: 160, scale: 1.0, page: "ui/index.html".into(), bridge: BRIDGE.into(), files });
    wait(&v, "ready here");
    let mut s = Seen { serial: 0, w: 0, px: vec![] };
    picture(&v, &mut s, |s| s.at(20, 20)[3] > 0);
    assert_eq!(s.at(190, 150), [0, 0, 0, 0], "empty: see-through");
    let [r, g, b, a] = s.at(20, 20);
    assert!((126..=129).contains(&r) && g == 0 && b == 0 && (126..=129).contains(&a), "half red, premultiplied: {:?}", [r, g, b, a]);
    assert_eq!(s.at(100, 20)[3], 0);
    v.send("60");
    wait(&v, "bar 60");
    picture(&v, &mut s, |s| s.at(100, 20)[3] > 0);
    let press = |x: f32, y: f32| {
        v.input(Input::PointerMove { x, y });
        v.input(Input::MouseDown { button: 0, mods: Mods::default() });
        v.input(Input::MouseUp { button: 0, mods: Mods::default() });
    };
    press(30.0, 75.0);
    wait(&v, "clicked");
    press(50.0, 132.0);
    v.input(Input::Key { key: "q".into(), code: "KeyQ".into(), mods: Mods::default(), text: Some("q".into()) });
    wait(&v, "typed q");
    assert!(v.editing(), "the field has the keyboard");
    // Twice as many pixels a CSS pixel.
    v.input(Input::Resize { width: 400, height: 320, scale: 2.0 });
    picture(&v, &mut s, |s| s.w == 400 && s.at(200, 40)[3] > 0 && s.at(300, 40)[3] == 0);
    assert_eq!(embed::storage().get("kept").map(String::as_str), Some("a\tb\n7"));
}
