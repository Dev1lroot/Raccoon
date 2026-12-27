// SPDX-License-Identifier: AGPL-3.0-or-later
//! Web APIs around forms, files, messages and dialogs, run by a real page.

use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::mpsc::{channel, Receiver};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use raccoon_app::content::{Cmd, ContentHandle, Mods, Update};
use raccoon_app::loader::{LoadEvent, Loader};
use raccoon_app::permissions::{DialogKind, Tell};
use raccoon_app::settings::Settings;
use raccoon_net::Url;

const PAGE: &str = r##"<!DOCTYPE html><title>start</title><style>body{margin:0}input{display:block;width:200px;height:30px;border:0;padding:0}</style>
<input type=file id=f name=up multiple><p id=t>one<br>two</p><p style="display:none">no</p>
<form id=v><input name=a required value=""><input name=b type=email value="nope"><input name=n type=number min=2 max=9 step=2 value=5><input type=hidden name=h value="1"></form>
<script>
const out = [], ok = (n, c) => { if (!c) out.push(n); };
const v = document.getElementById("v"), [a, b, n] = v.elements;
ok("valueMissing", a.validity.valueMissing && !a.validity.valid && a.matches(":invalid"));
ok("typeMismatch", b.validity.typeMismatch);
ok("stepMismatch", n.validity.stepMismatch); n.value = 11; ok("rangeOverflow", n.validity.rangeOverflow); n.value = 4; ok("number valid", n.validity.valid);
ok("prototype", Object.getPrototypeOf(HTMLInputElement.prototype) === HTMLElement.prototype && "validity" in HTMLTextAreaElement.prototype);
let bad = 0; v.addEventListener("invalid", () => bad++, true);
ok("checkValidity", !v.checkValidity() && bad === 2);
a.value = "x"; b.value = "a@b.example"; ok("form valid", v.checkValidity());
a.setCustomValidity("no!"); ok("custom", !v.checkValidity() && a.validationMessage === "no!"); a.setCustomValidity("");
ok("innerText", document.getElementById("t").innerText === "one\ntwo");
document.getElementById("t").innerText = "x\ny"; ok("innerText set", document.getElementById("t").innerHTML === "x<br>y");
const fd = new FormData(v); ok("FormData", [...fd.keys()].join() === "a,b,n,h" && fd.get("b") === "a@b.example");
ok("confirm", confirm("sure?") === true); ok("prompt", prompt("name", "dflt") === "typed"); ok("cancel", prompt("again") === null); alert("bye");
const late = ms => new Promise((r, j) => setTimeout(() => j(new Error("timeout")), ms));
(async () => {
  try {
    const one = new BroadcastChannel("c"), two = new BroadcastChannel("c");
    const got = new Promise(r => two.onmessage = e => r(e.data)); let self = false; one.onmessage = () => self = true;
    one.postMessage({ m: new Map([[1, 2]]) });
    ok("BroadcastChannel", (await Promise.race([got, late(3000)])).m.get(1) === 2 && !self); one.close(); two.close();
  } catch (e) { out.push("BroadcastChannel " + e); }
  try {
    performance.mark("early");
    const got = new Promise(r => new PerformanceObserver(l => r(l.getEntries().map(e => e.name))).observe({ type: "mark", buffered: true }));
    ok("PerformanceObserver", (await Promise.race([got, late(3000)])).includes("early"));
  } catch (e) { out.push("PerformanceObserver " + e); }
  document.title = out.length ? "failed: " + out.join("; ") : "ready";
})();
document.getElementById("f").onchange = async e => {
  const f = e.target.files; const text = await f[0].text();
  const body = new FormData(); body.append("up", f[0]); body.append("k", "v");
  const r = await (await fetch("/upload", { method: "POST", body })).text();
  document.title = "files " + f.length + " " + f[0].name + " " + f[0].size + " " + text + " " + e.target.value + " " + r;
};
</script>"##;

/// Serves the page; what is posted is kept in the list.
fn serve(posted: Arc<Mutex<Vec<String>>>) -> u16 {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for mut s in l.incoming().flatten() {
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
            let body = if req.starts_with("POST") {
                posted.lock().unwrap().push(req);
                "stored"
            } else {
                PAGE
            };
            let _ = s.write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).as_bytes());
        }
    });
    port
}

enum Ev {
    Load(LoadEvent),
    Up(Update),
}

#[test]
fn forms_files_messages_and_dialogs() {
    let posted = Arc::new(Mutex::new(Vec::new()));
    let port = serve(posted.clone());
    let (tx, rx): (_, Receiver<Ev>) = channel();
    let tx2 = tx.clone();
    let loader = Arc::new(Loader::new(2, Arc::new(move |e| drop(tx.send(Ev::Load(e))))));
    let content = ContentHandle::spawn(1, loader.clone(), Settings::default(), Arc::new(move |_, u| drop(tx2.send(Ev::Up(u)))), true, false);
    content.send(Cmd::Viewport { w: 800.0, h: 600.0 });
    content.send(Cmd::Navigate { nav: 1, url: Url::parse(&format!("http://127.0.0.1:{port}/")).unwrap(), referrer: None, post: None });

    let dir = std::env::temp_dir().join(format!("raccoon-platform-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("a b.txt");
    std::fs::write(&file, "héllo").unwrap();

    let mut asked = Vec::new();
    let mut last = String::new();
    let end = Instant::now() + Duration::from_secs(15);
    while let Some(left) = end.checked_duration_since(Instant::now()) {
        match rx.recv_timeout(left) {
            Ok(Ev::Load(e)) => content.send(Cmd::Load(e)),
            Ok(Ev::Up(Update::Tell(Tell::Dialog(d)))) => {
                asked.push((d.kind, d.text.clone(), d.value.clone()));
                let answer = match (d.kind, asked.len()) {
                    (DialogKind::Prompt, 2) => Some("typed".to_string()),
                    (DialogKind::Prompt, _) => None,
                    _ => Some(String::new()),
                };
                d.answer.send(answer).unwrap();
            }
            Ok(Ev::Up(Update::PickFiles { nav, node, multiple, .. })) => {
                assert!(multiple);
                content.send(Cmd::Files { nav, node, paths: vec![file.clone()] });
            }
            Ok(Ev::Up(Update::Title(t))) => {
                last = t;
                if last == "ready" {
                    content.send(Cmd::MouseDown { x: 20.0, y: 15.0, button: 0, mods: Mods::default() });
                    content.send(Cmd::Click { x: 20.0, y: 15.0, button: 0, mods: Mods::default() });
                } else if last.starts_with("fail") || last.starts_with("files") {
                    break;
                }
            }
            Ok(_) => {}
            Err(_) => break,
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(asked.iter().map(|a| a.1.as_str()).collect::<Vec<_>>(), ["sure?", "name", "again", "bye"]);
    assert_eq!(asked[1].2, "dflt");
    assert_eq!(last, r"files 1 a b.txt 6 héllo C:\fakepath\a b.txt stored");
    let p = posted.lock().unwrap();
    assert!(p[0].contains("name=\"up\"; filename=\"a b.txt\"\r\nContent-Type: text/plain\r\n\r\nhéllo\r\n"), "{}", p[0]);
}
