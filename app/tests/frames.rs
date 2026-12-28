// SPDX-License-Identifier: AGPL-3.0-or-later
//! Frames of another origin: messages, ports, input, scrolling, isolation.

use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::mpsc::{channel, Receiver};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use raccoon_app::content::{Cmd, ContentHandle, Mods, Update};
use raccoon_app::loader::{LoadEvent, Loader};
use raccoon_app::settings::Settings;
use raccoon_engine::DisplayItem;
use raccoon_net::Url;

/// `localhost` and `127.0.0.1` are two origins (and two sites) here.
fn serve(pages: &'static [(&'static str, &'static str)]) -> (u16, Arc<Mutex<Vec<String>>>) {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    let seen = Arc::new(Mutex::new(Vec::new()));
    let log = seen.clone();
    std::thread::spawn(move || {
        for mut s in l.incoming().flatten() {
            let mut buf = [0u8; 4096];
            let n = s.read(&mut buf).unwrap_or(0);
            let req = String::from_utf8_lossy(&buf[..n]).into_owned();
            let path = req.split(' ').nth(1).unwrap_or("/").to_owned();
            log.lock().unwrap().push(path.clone());
            let page = pages.iter().find(|p| path.starts_with(p.0)).map_or("", |p| p.1).replace("PORT", &port.to_string());
            let extra = if path.starts_with("/deny") { "X-Frame-Options: DENY\r\n" } else { "" };
            let _ = write!(s, "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\n{extra}Content-Length: {}\r\nConnection: close\r\n\r\n{}", page.len(), page);
        }
    });
    (port, seen)
}

enum Ev {
    Load(LoadEvent),
    Up(Update),
}

struct Page {
    content: ContentHandle,
    rx: Receiver<Ev>,
    seen: Vec<Update>,
}

impl Page {
    fn open(url: &str) -> Page {
        let (tx, rx) = channel();
        let tx2 = tx.clone();
        let loader = Arc::new(Loader::new(2, Arc::new(move |e| {
            let _ = tx.send(Ev::Load(e));
        })));
        let settings = Settings { javascript: true, ..Settings::default() };
        let sink = Arc::new(move |_, u| {
            let _ = tx2.send(Ev::Up(u));
        });
        let content = ContentHandle::spawn(1, loader, settings, sink, true, false);
        content.send(Cmd::Viewport { w: 800.0, h: 600.0 });
        content.send(Cmd::Navigate { nav: 1, url: Url::parse(url).unwrap(), referrer: None, post: None });
        Page { content, rx, seen: Vec::new() }
    }

    fn title(&self) -> String {
        self.seen.iter().rev().find_map(|u| if let Update::Title(t) = u { Some(t.clone()) } else { None }).unwrap_or_default()
    }

    /// Run until the title (where the pages report) has `what` in it.
    fn until(&mut self, what: &str) {
        let end = Instant::now() + Duration::from_secs(10);
        while !self.title().contains(what) {
            let left = end.checked_duration_since(Instant::now()).unwrap_or_else(|| panic!("no {what:?} in title {:?}", self.title()));
            match self.rx.recv_timeout(left) {
                Ok(Ev::Load(e)) => self.content.send(Cmd::Load(e)),
                Ok(Ev::Up(u)) => self.seen.push(u),
                Err(_) => {}
            }
        }
    }

    /// Run for a while.
    fn settle(&mut self, time: Duration) {
        let end = Instant::now() + time;
        while let Some(left) = end.checked_duration_since(Instant::now()) {
            match self.rx.recv_timeout(left) {
                Ok(Ev::Load(e)) => self.content.send(Cmd::Load(e)),
                Ok(Ev::Up(u)) => self.seen.push(u),
                Err(_) => {}
            }
        }
    }

    fn click(&self, x: f32, y: f32) {
        self.content.send(Cmd::PointerMove { x, y });
        self.content.send(Cmd::MouseDown { x, y, button: 0, mods: Mods::default() });
        self.content.send(Cmd::Click { x, y, button: 0, mods: Mods::default() });
    }
}

const TOP: &str = "<!DOCTYPE html><title>-</title><style>body{margin:0}iframe{display:block;border:10px solid;margin:0}</style>\
<iframe id=f name=kid src='http://localhost:PORT/kid' width=300 height=100></iframe>\
<script>
const got=[]; const say=x=>{got.push(x);document.title=got.join(' ')};
onmessage=e=>say((e.source===f.contentWindow&&e.origin==='http://localhost:PORT'?'':'WRONG')+e.data);
let refused=0; for (const k of ['document','localStorage','foo']) try{f.contentWindow[k]}catch(e){refused+=e.name==='SecurityError'}
say('refused'+refused+(f.contentDocument===null)+(window[0]===kid&&length===1));
f.onload=()=>{ const c=new MessageChannel; c.port1.onmessage=e=>say('port:'+e.data.get('n'));
 f.contentWindow.postMessage('no','http://127.0.0.1:1'); f.contentWindow.postMessage(null,'http://localhost:PORT',[c.port2]); c.port1.postMessage({n:20n}); };
</script>";
const KID: &str = "<!DOCTYPE html><style>body{margin:0}button,input{display:block;width:100px;height:30px;border:0;padding:0;margin:0}</style>\
<button onclick=\"send('click'+event.clientX+','+event.clientY+event.isTrusted)\">x</button><input oninput='send(\"typed:\"+value)'><div style='height:900px;background:red'></div>\
<script>const send=x=>parent.postMessage(x,'*');
onscroll=()=>send('scrolled'+scrollY);
onmessage=e=>{ if(e.data!==null) return send('LEAK'); const p=e.ports[0]; p.onmessage=m=>p.postMessage(new Map([['n',m.data.n+1n]])); };
send('hello'+innerWidth+'x'+innerHeight+(parent===top)+(parent!==window));</script>";

#[test]
fn a_frame_of_another_origin() {
    let (port, _) = serve(&[("/kid", KID), ("/", TOP)]);
    let mut p = Page::open(&format!("http://127.0.0.1:{port}/"));
    p.until("refused3truetrue");
    p.until("hello300x100truetrue");
    p.until("port:21");
    // The border is 10 wide, so this is 40, 5 in the frame.
    p.click(50.0, 15.0);
    p.until("click40,5true");
    p.click(50.0, 55.0);
    for c in ["o", "k"] {
        p.content.send(Cmd::Key { key: c.into(), code: String::new(), mods: Mods::default(), text: Some(c.into()) });
    }
    p.until("typed:ok");
    let region = p.seen.iter().rev().find_map(|u| if let Update::Scrollers(r) = u { r.first().copied() } else { None }).expect("the frame can scroll");
    assert_eq!((region.rect.x, region.rect.w), (10.0, 300.0));
    p.content.send(Cmd::ScrollBox { node: region.node.0 as i64, dx: 0.0, dy: 50.0 });
    p.until("scrolled50");
    assert!(!p.title().contains("LEAK") && !p.title().contains("WRONG"), "{}", p.title());
    // What the frame paints is in the page's list.
    let red = p.seen.iter().any(|u| matches!(u, Update::Frame { list, .. } if list.items.iter().any(|i| matches!(i, DisplayItem::Rect { color, .. } if (color.r, color.g, color.b) == (255, 0, 0)))));
    assert!(red, "frame contents not painted");
}

#[test]
fn frames_that_may_not_be_shown_or_run() {
    const PAGES: &[(&str, &str)] = &[
        ("/deny", "<script>parent.postMessage('DENIED RAN','*')</script>"),
        ("/", "<!DOCTYPE html><title>-</title><script>const got=[];onmessage=e=>{got.push(e.data+e.origin);document.title=got.join(' ')};localStorage.k='secret';document.cookie='c=1'</script>\
<iframe src='http://localhost:PORT/deny'></iframe>\
<iframe sandbox srcdoc=\"<script>parent.postMessage('SCRIPT RAN','*')</script>\"></iframe>\
<iframe sandbox=allow-scripts srcdoc=\"<script>parent.postMessage('opaque:'+(localStorage.k||'')+document.cookie+origin+':','*')</script>\"></iframe>\
<script>onload=()=>{got.push('loaded');document.title=got.join(' ')}</script>"),
    ];
    let (port, seen) = serve(PAGES);
    let mut p = Page::open(&format!("http://127.0.0.1:{port}/"));
    p.until("loaded");
    p.until("opaque:null:null");
    assert!(!p.title().contains("RAN"), "{}", p.title());
    assert!(seen.lock().unwrap().iter().any(|r| r == "/deny"));
}

#[test]
fn workers() {
    const PAGES: &[(&str, &str)] = &[
        ("/w.js", "importScripts('/lib.js');const x=new XMLHttpRequest;x.open('GET','/lib.js',false);x.send();\
onmessage=e=>{postMessage([typeof document,typeof window,lib,x.responseText.length,e.data.byteLength].join());setTimeout(()=>{throw new Error('late')},0)}"),
        ("/lib.js", "var lib=5"),
        ("/shared.js", "let n=0;onconnect=e=>e.ports[0].onmessage=m=>e.ports[0].postMessage(m.data+ ++n)"),
        ("/", "<!DOCTYPE html><title>-</title><script>const got=[];const say=x=>{got.push(x);document.title=got.join(' ')};\
const w=new Worker('/w.js');w.onmessage=e=>say('w:'+e.data);w.onerror=e=>{say('error:'+e.message.includes('late'));e.preventDefault()};\
const b=new ArrayBuffer(9);w.postMessage(b,[b]);say('left:'+b.byteLength);\
try{new Worker('http://localhost:PORT/w.js')}catch(e){say(e.name)}\
const s=new SharedWorker('/shared.js');s.port.onmessage=e=>say('s:'+e.data);s.port.postMessage('a');\
const spin=new Worker(URL.createObjectURL(new Blob(['postMessage(1);for(;;);'])));spin.onmessage=()=>{spin.terminate();say('ended')}</script>"),
    ];
    let (port, _) = serve(PAGES);
    let mut p = Page::open(&format!("http://127.0.0.1:{port}/"));
    for what in ["left:0", "SecurityError", "w:undefined,undefined,5,9,9", "error:true", "s:a1", "ended"] {
        p.until(what);
    }
}

#[test]
fn find_goes_through_frames() {
    let (port, _) = serve(&[
        ("/find", "<!DOCTYPE html><body style='margin:0'><p>needle one</p>\
            <iframe src='http://localhost:PORT/outer' width=500 height=300></iframe><div style='height:2000px'></div><p>needle last</p>"),
        ("/outer", "<!DOCTYPE html><body style='margin:0'><p>a needle</p><iframe src='http://127.0.0.1:PORT/inner' width=400 height=100></iframe>\
            <div style='height:1500px'></div><p>needle far down</p>"),
        ("/inner", "<!DOCTYPE html><p>needle and needle</p>"),
        ("/only", "<!DOCTYPE html><div style='height:1500px'></div><iframe src='http://localhost:PORT/inner' width=400 height=100></iframe>"),
    ]);
    let mut p = Page::open(&format!("http://127.0.0.1:{port}/find"));
    p.settle(Duration::from_millis(1500));
    // The last answer to a search, and how far the page is scrolled.
    fn find(p: &mut Page, q: Option<&str>, step: i32) -> (usize, usize, f32) {
        p.content.send(Cmd::Find { query: q.map(str::to_owned), step });
        p.settle(Duration::from_millis(400));
        let (at, total) = p.seen.iter().rev().find_map(|u| if let Update::Found { at, total, .. } = u { Some((*at, *total)) } else { None }).unwrap();
        (at, total, p.seen.iter().rev().find_map(|u| if let Update::ScrollTo(y) = u { Some(*y) } else { None }).unwrap_or(0.0))
    }
    assert_eq!(find(&mut p, Some("needle"), 0), (0, 6, 0.0));
    for at in 1..=4 {
        // All in the frame, which is in view.
        assert_eq!(find(&mut p, Some("needle"), 1), (at, 6, 0.0));
    }
    let last = find(&mut p, Some("needle"), 1);
    assert!(last.0 == 5 && last.2 > 1000.0, "{last:?}");
    assert_eq!(find(&mut p, Some("needle"), 1).0, 0);
    find(&mut p, Some("needle"), -1);
    // Back into the frame, which has to come into view again.
    let back = find(&mut p, Some("needle"), -1);
    assert!(back.0 == 4 && back.2 < 400.0, "{back:?}");
    assert_eq!(find(&mut p, Some("far down"), 0).1, 1);
    assert_eq!(find(&mut p, None, 0).1, 0);

    // Only a frame has it: the page scrolls there by itself.
    let mut p = Page::open(&format!("http://127.0.0.1:{port}/only"));
    p.settle(Duration::from_millis(1500));
    let r = find(&mut p, Some("needle"), 0);
    assert!(r.0 == 0 && r.1 == 2 && r.2 > 900.0, "{r:?}");
}
