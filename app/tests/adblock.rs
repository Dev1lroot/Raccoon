// SPDX-License-Identifier: AGPL-3.0-or-later
//! AdBlock in a page: nothing for the page to notice, covers, the picker.

use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::mpsc::{channel, Receiver};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use raccoon_app::adblock;
use raccoon_app::content::{Cmd, ContentHandle, Mods, Pick, PickState, Update};
use raccoon_app::loader::{LoadEvent, Loader};
use raccoon_app::settings::Settings;
use raccoon_engine::DisplayItem;
use raccoon_net::Url;

const PAGE: &str = r##"<!DOCTYPE html><title>start</title><style>body{margin:0}body>*{position:absolute;margin:0}</style>
<div id=bait class="zz-bait" style="left:500px;top:0;width:100px;height:50px;background:rgb(1,0,0)">x</div>
<a href="http://localhost:PORT/go?utm_campaign=1" rel=sponsored style="left:0;top:0"><img id=cover width=300 height=250 src="http://localhost:PORT/pic.png"></a>
<img id=listed style="left:0;top:400px" width=100 height=100 src="http://localhost:PORT/listed.png">
<iframe id=frame style="left:320px;top:0;border:0" width=160 height=600 class="xq-ad" src="http://localhost:PORT/frame"></iframe>
<div class=outer style="left:500px;top:100px"><div class="promo-box" style="width:200px;height:100px;background:rgb(2,0,0)"><b>Buy</b></div></div>
<div style="left:500px;top:100px;width:200px;height:100px;background:rgb(3,0,0)" class="promo-under">More</div>
<div style="left:500px;top:300px;width:100px;height:100px;background:rgb(4,0,0)" id=stays>Text</div>
<script>window.adsAllowed = true; window.ranText = "keep-me";</script>
<script>
const out = [], ok = (n, c) => { if (!c) out.push(n); }, wait = ms => new Promise(r => setTimeout(r, ms));
let coverLoaded = 0; document.getElementById("cover").addEventListener("load", () => coverLoaded++);
ok("constant", window.adsAllowed === false); ok("script text", window.ranText === "chanmeged");
try { window.adTrap.x; ok("trap", false); } catch (e) { ok("trap error " + e, e instanceof ReferenceError); }
(async () => {
  let fired = 0; setTimeout(function () { fired = "checkForAds"; }, 5); await wait(60); ok("timer", fired === 0);
  const el = document.createElement("div"); el.className = "zz-bait"; el.style.cssText = "width:40px;height:30px"; el.textContent = "x"; document.body.append(el);
  for (const e of [document.getElementById("bait"), el]) {
    const r = e.getBoundingClientRect(), cs = getComputedStyle(e);
    ok("bait", r.height > 0 && r.width > 0 && e.offsetHeight > 0 && e.clientHeight > 0 && e.offsetParent !== null && cs.display === "block" && cs.visibility === "visible" && cs.opacity === "1");
  }
  ok("no traces", !document.body.outerHTML.match(/blocked (by)|racc(oon)/i) && document.querySelectorAll("style").length === 1 && document.adoptedStyleSheets.length === 0);
  for (const f of [setTimeout, fetch, addEventListener, XMLHttpRequest, XMLHttpRequest.prototype.open]) ok("native " + f.name, Function.prototype.toString.call(f).includes("[native code]"));
  const r = await fetch("http://localhost:PORT/listed.json").catch(e => ({ status: String(e) })); ok("answer " + r.status, r.status === 200);
  const x = new XMLHttpRequest(); let states = 0; x.onreadystatechange = () => { if (x.readyState === 4) states++; };
  x.open("GET", "/quiet-xhr"); await new Promise(r => { x.onloadend = r; x.send(); }); ok("fake request " + x.status + " " + states, x.status === 200 && states === 1);
  ok("pruned", (JSON.parse('{"ads":[1],"video":2}')).ads === undefined);
  await wait(500);
  const c = document.getElementById("cover"); ok("cover " + coverLoaded, coverLoaded === 1 && c.complete && c.naturalWidth === 300);
  document.title = out.length ? "failed: " + out.join("; ") : "ready";
})();
</script>"##;

const SVG: &[u8] = b"<svg xmlns='http://www.w3.org/2000/svg' width='300' height='250'><rect width='9' height='9'/></svg>";

type Log = Arc<Mutex<Vec<String>>>;

fn serve(l: TcpListener, log: Log) {
    let port = l.local_addr().unwrap().port().to_string();
    std::thread::spawn(move || {
        for mut s in l.incoming().flatten() {
            let (log, port) = (log.clone(), port.clone());
            std::thread::spawn(move || {
                let _ = s.set_read_timeout(Some(Duration::from_secs(2)));
                let (mut data, mut buf) = (Vec::new(), [0u8; 4096]);
                while let Ok(n @ 1..) = s.read(&mut buf) {
                    data.extend_from_slice(&buf[..n]);
                    if data.windows(4).any(|w| w == b"\r\n\r\n") {
                        break;
                    }
                }
                let path = String::from_utf8_lossy(&data).split(' ').nth(1).unwrap_or("").to_owned();
                log.lock().unwrap().push(path.clone());
                let (kind, body) = match path.as_str() {
                    "/page" => ("text/html", PAGE.replace("PORT", &port).into_bytes()),
                    "/frame" => ("text/html", b"<body style='background:rgb(5,0,0)'>frame".to_vec()),
                    _ => ("image/svg+xml", SVG.to_vec()),
                };
                let head = format!("HTTP/1.1 200 OK\r\nContent-Type: {kind}\r\nAccess-Control-Allow-Origin: *\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
                let _ = s.write_all(head.as_bytes()).and_then(|_| s.write_all(&body));
            });
        }
    });
}

enum Ev {
    Load(LoadEvent),
    Up(Update),
}

struct Tab {
    rx: Receiver<Ev>,
    content: ContentHandle,
    title: String,
    /// Red channels of the plain rectangles in the last picture.
    reds: Vec<u8>,
    pick: Option<PickState>,
    rules: Vec<String>,
    go: Option<Url>,
}

impl Tab {
    fn until(&mut self, what: &str, mut done: impl FnMut(&Tab) -> bool) {
        let end = Instant::now() + Duration::from_secs(8);
        while !done(self) {
            let left = end.checked_duration_since(Instant::now());
            let Some(e) = left.and_then(|l| self.rx.recv_timeout(l).ok()) else { panic!("{what}: title {:?}, reds {:?}, pick {:?}", self.title, self.reds, self.pick) };
            match e {
                Ev::Load(e) => self.content.send(Cmd::Load(e)),
                Ev::Up(Update::Title(t)) => self.title = t,
                Ev::Up(Update::Navigate { url, .. }) => self.go = Some(url),
                Ev::Up(Update::Picker(p)) => self.pick = p,
                Ev::Up(Update::PickerRules(r)) => self.rules = r,
                Ev::Up(Update::Frame { list, .. }) => {
                    self.reds = list.items.iter().filter_map(|i| match i {
                        DisplayItem::Rect { color, .. } if color.g == 0 && color.b == 0 && color.r > 0 => Some(color.r),
                        _ => None,
                    }).collect();
                }
                Ev::Up(_) => {}
            }
        }
    }

    fn click(&self, x: f32, y: f32) {
        self.content.send(Cmd::MouseDown { x, y, button: 0, mods: Mods::default() });
        self.content.send(Cmd::Click { x, y, button: 0, mods: Mods::default() });
    }
}

#[test]
fn page_cover_and_picker() {
    let dir = std::env::temp_dir().join(format!("raccoon-ads-{}", std::process::id()));
    std::env::set_var("RACCOON_CONFIG_DIR", &dir);
    adblock::set_enabled(true, true);
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    let log = Log::default();
    serve(l, log.clone());
    let own = ["127.0.0.1##.zz-bait", "/listed.", "127.0.0.1##+js(set, adsAllowed, false)", "127.0.0.1##+js(aopr, adTrap)", "127.0.0.1##+js(nostif, checkForAds)", "127.0.0.1##+js(trusted-rpnt, script, /keep-(me)/, chan$1ged, excludes, adTrap, sedCount, 1)", "127.0.0.1##+js(no-xhr-if, quiet-xhr)", "127.0.0.1##+js(json-prune, ads)"];
    adblock::set_user_rules(own.iter().map(|s| s.to_string()).collect());

    let (tx, rx) = channel();
    let t2 = tx.clone();
    let loader = Arc::new(Loader::new(4, Arc::new(move |e| drop(tx.send(Ev::Load(e))))));
    let content = ContentHandle::spawn(1, loader.clone(), Settings::default(), Arc::new(move |_, u| drop(t2.send(Ev::Up(u)))), true, false);
    content.send(Cmd::Viewport { w: 800.0, h: 700.0 });
    let mut t = Tab { rx, content, title: String::new(), reds: Vec::new(), pick: None, rules: Vec::new(), go: None };
    let url = Url::parse(&format!("http://127.0.0.1:{port}/page")).unwrap();
    let open = |t: &mut Tab, nav| {
        t.title.clear();
        t.content.send(Cmd::Navigate { nav, url: url.clone(), referrer: None, post: None });
        t.until("page", |t| t.title == "ready" || t.title.starts_with("failed"));
        assert_eq!(t.title, "ready");
    };
    open(&mut t, 1);
    t.until("only what may be seen", |t| t.reds == [2, 3, 4]);
    let asked = |p: &str| log.lock().unwrap().iter().filter(|l| *l == p).count();
    assert_eq!((asked("/pic.png"), asked("/listed.png"), asked("/listed.json"), asked("/frame"), asked("/quiet-xhr")), (0, 0, 0, 0, 0));

    // "Show" fetches it after all.
    t.click(150.0, 125.0);
    t.click(400.0, 300.0);
    t.until("shown", |t| asked("/pic.png") == 1 && t.reds.contains(&5));

    // One click takes both layers, not what is beside them.
    t.content.send(Cmd::Pick(Pick::Start(None)));
    t.until("picker", |t| t.pick.is_some());
    t.click(600.0, 180.0);
    t.until("picked", |t| t.pick.as_ref().is_some_and(|p| p.picked) && !t.reds.contains(&2) && !t.reds.contains(&3) && t.reds.contains(&4));
    t.content.send(Cmd::Pick(Pick::Cancel));
    t.until("back again", |t| t.pick.is_none() && t.reds.contains(&2) && t.reds.contains(&3));
    t.content.send(Cmd::Pick(Pick::Start(Some((600.0, 180.0)))));
    t.until("picked", |t| t.pick.as_ref().is_some_and(|p| p.picked) && !t.reds.contains(&2) && !t.reds.contains(&3));
    t.content.send(Cmd::Pick(Pick::Done));
    t.until("rules", |t| !t.rules.is_empty());
    assert_eq!(t.rules, ["127.0.0.1##div.promo-under", "127.0.0.1##div.outer"]);
    t.rules.iter().for_each(|r| adblock::add_user_rule(r));
    open(&mut t, 2);
    t.until("stays away", |t| t.reds == [4]);

    // A site that is not to be opened, and the way past the warning.
    adblock::add_user_rule(&format!("||127.0.0.1:{port}^$document"));
    t.content.send(Cmd::Navigate { nav: 3, url: url.clone(), referrer: None, post: None });
    t.until("warning", |t| t.title == "Dangerous site");
    t.until("warning shown", |t| t.reds.is_empty());
    std::thread::sleep(Duration::from_millis(200));
    t.click(376.0, 243.0);
    t.until("way past it", |t| t.go.is_some());
    assert_eq!(t.go.take().unwrap(), url);
    open(&mut t, 4);

    adblock::pause(&url, true);
    t.title.clear();
    t.content.send(Cmd::Navigate { nav: 5, url: url.clone(), referrer: None, post: None });
    t.until("paused", |t| [1, 2, 3, 4, 5].iter().all(|r| t.reds.contains(r)));
    let _ = std::fs::remove_dir_all(&dir);
}
