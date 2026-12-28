// SPDX-License-Identifier: AGPL-3.0-or-later
//! Content-Security-Policy, by pages that break their own.

use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::mpsc::{channel, Receiver};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use raccoon_app::content::{Cmd, ContentHandle, Update};
use raccoon_app::loader::{LoadEvent, Loader};
use raccoon_app::settings::Settings;
use raccoon_net::Url;

const START: &str = r##"
const out = [], ok = (n, c) => { if (!c) out.push(n); }, seen = [];
document.addEventListener("securitypolicyviolation", e => seen.push(e.effectiveDirective + " " + e.blockedURI + " " + e.disposition));
const wait = ms => new Promise(r => setTimeout(r, ms));
const within = (p, what) => Promise.race([p, wait(4000).then(() => { throw new Error(what + ": timeout"); })]);
const event = (t, ...names) => within(new Promise(r => names.forEach(n => t.addEventListener(n, () => r(n)))), names.join());
const throws = f => { try { f(); return false; } catch (e) { return e.name === "EvalError"; } };
const run = f => f().catch(e => out.push(String(e))).then(() => document.title = out.length ? "failed: " + out.join("; ") + " | " + seen.join(", ") : "ready");
"##;

const STRICT: &str = r##"<!DOCTYPE html><base href="http://OTHER/"><title>start</title>
<style nonce=n1>#a{width:11px}</style><style>#a{height:99px}</style>
<div id=a style="color:rgb(9, 9, 9)" onclick="window.clicked=1"></div><div id=b style="width:33px;height:44px"></div>
<script>window.plain = 1</script><script src="/own.js"></script><script src="http://OTHER/other.js" onerror="0"></script>
<script nonce=n1 src="http://OTHER/trusted.js"></script><script src="/hop.js"></script>
<form id=f action="http://OTHER/form" method=post></form>
<iframe id=in srcdoc="<script nonce=n1>let r;try{eval('1');r='ran'}catch(e){r=e.name}parent.postMessage(r+(window.x||''),'*')</script><script>window.x='inline'</script>"></iframe>
<iframe id=out src="http://OTHER/frame"></iframe>
<script nonce=n1>START
run(async () => {
  ok("inline without nonce", window.plain === undefined); ok("own script", window.own === 1);
  ok("other script", window.other === undefined); ok("nonce on other script", window.trusted === 1); ok("redirect", window.hopped === undefined);
  ok("base", document.baseURI.startsWith(location.origin));
  const a = document.getElementById("a"), b = document.getElementById("b"), cs = getComputedStyle;
  ok("style with nonce", cs(a).width === "11px"); ok("style without", cs(a).height !== "99px"); ok("style attribute", cs(a).color !== "rgb(9, 9, 9)" && cs(b).width !== "33px");
  b.style.height = "55px"; ok("style by script", cs(b).height === "55px" && cs(b).width !== "33px");
  const c = b.cloneNode(); document.body.append(c); ok("cloned style", cs(c).height === "55px");
  b.setAttribute("style", "height:66px"); ok("setAttribute", cs(b).height !== "66px");
  c.innerHTML = "<p style='height:77px'>x</p>"; ok("innerHTML", cs(c.firstChild).height !== "77px");
  a.click(); ok("handler", window.clicked === undefined);
  ok("eval", throws(() => eval("1")) && throws(() => (0, eval)("1")) && eval(5) === 5);
  ok("Function", throws(() => new Function("return 1")) && throws(() => Function("1")) && throws(() => (() => {}).constructor("1")));
  ok("other functions", throws(() => (async () => {}).constructor("1")) && throws(() => (function* () {}).constructor("1")));
  ok("still a function", (() => {}) instanceof Function && Function.name === "Function" && String(Function).includes("[native code]"));
  setTimeout("window.late = 1", 0); await wait(30); ok("setTimeout", window.late === undefined);
  const im = new Image(); im.src = "http://OTHER/i.png"; ok("image", await event(im, "load", "error") === "error");
  ok("fetch", await fetch("http://OTHER/data").then(() => false, () => true)); ok("own fetch", (await fetch("/data")).ok);
  const ws = new WebSocket("ws://OTHER/"); ok("socket", await event(ws, "open", "error") === "error");
  const s = document.createElement("script"); s.textContent = "window.made = 1"; document.body.append(s); ok("made script", window.made === undefined);
  const t = document.createElement("script"); t.nonce = "n1"; t.textContent = "window.made2 = 1"; document.body.append(t); ok("made with nonce", window.made2 === 1);
  const w = new Worker(URL.createObjectURL(new Blob(["let r; try { eval('1'); r = 'ran'; } catch (e) { r = e.name; } postMessage(r)"])));
  ok("worker", (await within(new Promise(r => w.onmessage = e => r(e.data)), "worker")) === "EvalError");
  const w2 = new Worker("data:text/javascript,postMessage(1)"); ok("data worker", await event(w2, "message", "error") === "error");
  document.getElementById("f").submit();
  await wait(100);
  const has = v => ok("reported " + v, seen.includes(v));
  has("script-src-elem inline enforce"); has("script-src-elem http://OTHER/other.js enforce"); has("script-src-elem " + location.origin + "/hop.js enforce");
  has("script-src-attr inline enforce"); has("script-src eval enforce"); has("style-src-elem inline enforce"); has("style-src-attr inline enforce");
  has("img-src http://OTHER/i.png enforce"); has("connect-src http://OTHER/data enforce"); has("worker-src data enforce"); has("form-action http://OTHER/form enforce"); has("base-uri http://OTHER/ enforce");
  has("frame-src http://OTHER/frame enforce");
  ok("srcdoc " + window.fromFrame, window.fromFrame === "EvalError");
});
addEventListener("message", e => window.fromFrame = e.data);
</script>"##;
const STRICT_POLICY: &str = "default-src 'none'; script-src 'self' 'nonce-n1' 'report-sample'; style-src 'nonce-n1'; img-src 'self'; connect-src 'self'; frame-src 'self'; worker-src blob:; form-action 'self'; base-uri 'self'; report-uri /report";

const META: &str = r##"<!DOCTYPE html><html><head><title>start</title><script>window.before = 1</script>
<meta http-equiv="Content-Security-Policy" content="script-src 'strict-dynamic' 'nonce-z' 'unsafe-eval'; style-src 'self' 'unsafe-inline'">
<script>window.after = 1</script><script src="/own.js"></script></head><body><p id=p style="width:12px">x</p><script nonce=z>START
run(async () => {
  ok("before the meta", window.before === 1); ok("after it", window.after === undefined); ok("strict-dynamic, parsed", window.own === undefined);
  const s = document.createElement("script"); s.src = "http://OTHER/other.js"; document.head.append(s); ok("strict-dynamic, made", await event(s, "load", "error") === "load" && window.other === 1);
  ok("eval", eval("1+1") === 2 && new Function("return 3")() === 3); ok("style", getComputedStyle(document.getElementById("p")).width === "12px");
  const im = new Image(); im.src = "http://OTHER/i.png"; await event(im, "load", "error"); await wait(50);
  ok("report only", seen.includes("img-src http://OTHER/i.png report"));
});
</script></body></html>"##;

const SANDBOX: &str = r##"<!DOCTYPE html><title>start</title><script>
let r = self.origin; try { localStorage.x = 1; r += localStorage.length === 1 ? " stored" : " shared"; } catch (e) { r += " " + e.name; } document.title = r;</script>"##;

type Log = Arc<Mutex<Vec<String>>>;

/// Answers for both origins; notes the requests.
fn serve(l: TcpListener, other: u16, log: Log) {
    std::thread::spawn(move || {
        for mut s in l.incoming().flatten() {
            let log = log.clone();
            std::thread::spawn(move || {
                let _ = s.set_read_timeout(Some(Duration::from_secs(2)));
                let (mut data, mut buf) = (Vec::new(), [0u8; 4096]);
                while let Ok(n @ 1..) = s.read(&mut buf) {
                    data.extend_from_slice(&buf[..n]);
                    let t = String::from_utf8_lossy(&data).into_owned();
                    let Some(end) = t.find("\r\n\r\n") else { continue };
                    let want = t.to_lowercase().split("content-length: ").nth(1).and_then(|x| x.split("\r\n").next()?.parse().ok()).unwrap_or(0);
                    if data.len() >= end + 4 + want {
                        break;
                    }
                }
                let req = String::from_utf8_lossy(&data).into_owned();
                let path = req.split(' ').nth(1).unwrap_or("").to_owned();
                let me = l_port(&s);
                log.lock().unwrap().push(format!("{me} {req}"));
                let page = |p: &str| ("text/html", p.replace("START", START).replace("OTHER", &format!("127.0.0.1:{other}")));
                let (mut head, mut status) = (String::new(), "200 OK");
                let (ty, body) = match path.as_str() {
                    "/strict" => {
                        head = format!("Content-Security-Policy: {STRICT_POLICY}\r\n");
                        page(STRICT)
                    }
                    "/meta" => {
                        head = "Content-Security-Policy-Report-Only: img-src 'self'\r\n".into();
                        page(META)
                    }
                    "/sandbox" => {
                        head = "Content-Security-Policy: sandbox allow-scripts\r\n".into();
                        page(SANDBOX)
                    }
                    "/hop.js" => {
                        (head, status) = (format!("Location: http://127.0.0.1:{other}/hopped.js\r\n"), "302 Found");
                        ("text/plain", String::new())
                    }
                    p if p.ends_with(".js") => ("text/javascript", format!("window.{} = 1", p.trim_matches('/').trim_end_matches(".js"))),
                    _ => ("text/plain", "data".into()),
                };
                let _ = s.write_all(format!("HTTP/1.1 {status}\r\n{head}Access-Control-Allow-Origin: *\r\nContent-Type: {ty}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).as_bytes());
            });
        }
    });
}

fn l_port(s: &std::net::TcpStream) -> u16 {
    s.local_addr().map_or(0, |a| a.port())
}

/// The last title of the page at `path`, and the requests made.
fn show(path: &str) -> (String, Vec<String>, u16) {
    let (own, other) = (TcpListener::bind("127.0.0.1:0").unwrap(), TcpListener::bind("127.0.0.1:0").unwrap());
    let (p, o) = (own.local_addr().unwrap().port(), other.local_addr().unwrap().port());
    let log = Log::default();
    serve(own, o, log.clone());
    serve(other, o, log.clone());
    enum Ev {
        Load(LoadEvent),
        Up(Update),
    }
    let (tx, rx): (_, Receiver<Ev>) = channel();
    let tx2 = tx.clone();
    let loader = Arc::new(Loader::new(3, Arc::new(move |e| drop(tx.send(Ev::Load(e))))));
    let content = ContentHandle::spawn(1, loader.clone(), Settings::default(), Arc::new(move |_, u| drop(tx2.send(Ev::Up(u)))), true, false);
    content.send(Cmd::Viewport { w: 800.0, h: 600.0 });
    content.send(Cmd::Navigate { nav: 1, url: Url::parse(&format!("http://127.0.0.1:{p}{path}")).unwrap(), referrer: None, post: None });
    let mut last = String::new();
    let mut end = Instant::now() + Duration::from_secs(20);
    while let Some(left) = end.checked_duration_since(Instant::now()) {
        match rx.recv_timeout(left) {
            Ok(Ev::Load(e)) => content.send(Cmd::Load(e)),
            Ok(Ev::Up(Update::Title(t))) => {
                last = t;
                if last != "start" {
                    // Reports may still be on their way.
                    end = end.min(Instant::now() + Duration::from_millis(400));
                }
            }
            Ok(_) => {}
            Err(_) => break,
        }
    }
    let log = log.lock().unwrap().clone();
    (last, log, o)
}

#[test]
fn enforced() {
    let (title, log, other) = show("/strict");
    assert_eq!(title, "ready");
    let elsewhere: Vec<&str> = log.iter().filter(|r| r.starts_with(&other.to_string())).filter_map(|r| r.split(' ').nth(2)).collect();
    assert_eq!(elsewhere, ["/trusted.js"], "nothing else may leave");
    let report = log.iter().find(|r| r.contains("POST /report") && r.contains("script-src-elem") && r.contains("other.js")).expect("a report");
    assert!(report.contains("application/csp-report") && report.contains("\"csp-report\"") && report.contains("\"disposition\":\"enforce\""), "{report}");
    assert!(log.iter().any(|r| r.contains("POST /report") && r.contains("\"script-sample\":\"window.plain = 1\"")));
}

#[test]
fn meta_strict_dynamic_and_report_only() {
    assert_eq!(show("/meta").0, "ready");
}

#[test]
fn sandboxed() {
    // Storage works, but is the document's own and ends with it.
    assert_eq!(show("/sandbox").0, "null stored");
}
