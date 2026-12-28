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
{ "use strict";
  // Frameworks set these; one that throws takes the whole page down.
  const c = document.createElement("input"); c.type = "checkbox"; c.defaultChecked = true; ok("defaultChecked", c.checked && c.hasAttribute("checked"));
  const l = document.createElement("a"); l.href = "https://a.example/x?y#z"; l.pathname = "/p"; l.search = ""; l.hash = "h"; l.host = "b.example:81"; ok("link parts " + l.href, l.href === "https://b.example:81/p#h");
  const u = new URL("http://u:p@a.example:8080/x?a=1&b=2#h"), q = u.searchParams; u.port = ""; u.protocol = "https"; u.password = ""; q.set("a", "3 4"); ok("URL " + u, u.href === "https://u@a.example/x?a=3+4&b=2#h");
  u.pathname = "é"; u.search = "?z=1"; ok("URL 2 " + u, u.pathname === "/%C3%A9" && q.get("z") === "1" && !q.has("a") && u.host === "a.example"); u.port = "99"; ok("URL port", u.host === "a.example:99" && u.origin === "https://a.example:99");
  const o = document.createElement("option"); o.text = "hi"; ok("option.text", o.textContent === "hi");
  const t = document.createElement("textarea"); ok("maxLength", t.maxLength === -1); t.maxLength = 3; t.value = "abc"; t.setSelectionRange(1, 2); t.selectionDirection = "backward"; ok("textarea", t.maxLength === 3 && t.selectionStart === 1);
  l.accessKey = "k"; ok("accessKey", l.getAttribute("accesskey") === "k"); }
{ const d = document.createElement("div"), s = d.style, is = (n, a, b) => ok(n + " " + a, a === b);
  ok("in style", "transform" in s && "WebkitTransform" in s && "webkitTransform" in s && "margin-top" in s && "cssText" in s && !("fooBar" in s) && !("MozTransform" in s) && !("backdropFilter" in s));
  ok("unknown", s.fooBar === undefined && s.color === ""); s.fooBar = 1; ok("expando", s.fooBar === 1 && !d.hasAttribute("style"));
  s.cssText = "background: url(data:image/png;base64,AA;BB) red; color: blue /* ; */; --My: 'a;b'"; s.width = "5px";
  is("data url", s.background, "url(data:image/png;base64,AA;BB) red"); is("after a comment", s.color, "blue"); is("custom", s.getPropertyValue("--My"), "'a;b'"); is("kept", d.getAttribute("style").includes("base64,AA;BB"), true);
  s.width = "NaNpx"; s.width = 7; s.width = "undefined"; is("bad values", s.width, "5px"); s.width = 0; is("zero", s.width, "0");
  s.cssText = "margin: 1px 2px"; is("longhand", s.marginLeft, "2px"); s.marginTop = "9px"; is("then longhand", s.marginTop, "9px"); is("order", d.getAttribute("style"), "margin: 1px 2px; margin-top: 9px;");
  s.margin = "3px"; is("then shorthand", d.getAttribute("style"), "margin: 3px;"); s.marginTop = ""; is("part removed", s.margin + "|" + s.marginLeft, "|3px"); s.marginTop = "4px"; is("put together", s.margin, "4px 3px 3px"); s.margin = ""; is("all removed", d.getAttribute("style"), "");
  s.WebkitTransform = "none"; is("alias", d.getAttribute("style"), "transform: none;"); s.setProperty("color", "red", "important"); is("priority", s.getPropertyPriority("color") + s.color, "importantred"); is("length", s.length + s[1], "2color"); is("removeProperty", s.removeProperty("color"), "red");
  s.cssText = "padding:1px 2px;border:3px solid red"; document.body.append(d); const c = getComputedStyle(d); is("computed", [c.padding, c.borderWidth, c.borderTopWidth, c.getPropertyValue("padding-left")].join(), "1px 2px,3px,3px,2px");
  ok("computed names", "transform" in c && c.fooBar === undefined && c.length > 300 && [...c].includes("color") && c instanceof CSSStyleDeclaration); let no = 0; try { c.color = "red"; } catch (e) { no = e.name; } is("read only", no, "NoModificationAllowedError"); d.remove();
  ok("supports", CSS.supports("display", "grid") && CSS.supports("(display: grid) and (not (foo: bar))") && !CSS.supports("foo", "bar") && !CSS.supports("width", "blue") && CSS.supports("selector(a:hover)")); }
{ const t = document.doctype; ok("doctype", t instanceof DocumentType && t instanceof Node && t.name === "html" && t.nodeType === 10 && t === document.doctype && document.implementation.createDocumentType("a", "b", "c").systemId === "c");
  ok("measure since navigation", performance.measure("m", "navigationStart").startTime === 0); }
{ const s = document.createElement("script"), code = "window.ran = 0; for (var t = 3, r = 0; r<t;r++) ran += '</b>&amp;'.length;"; s.innerHTML = code; ok("script.innerHTML", s.text === code && s.childNodes.length === 1); document.head.append(s); ok("script ran", window.ran === 27);
  const y = document.createElement("style"); y.innerHTML = "a>b{content:'<i>'}"; ok("style.innerHTML", y.textContent === "a>b{content:'<i>'}" && y.children.length === 0); s.innerHTML = ""; ok("emptied", !s.firstChild);
  const a = document.createElement("textarea"); a.innerHTML = "\n<b>&lt;"; ok("textarea.innerHTML " + JSON.stringify(a.value), a.value === "\n<b><"); }
// Analytics scripts listen again for each load they see before the page is done.
{ const seen = []; addEventListener("load", e => seen.push("window"), true); document.addEventListener("load", e => seen.push("document"), true);
  const i = document.createElement("img"); i.dispatchEvent(new Event("load")); document.body.append(i); i.dispatchEvent(new Event("load")); i.dispatchEvent(new Event("error", { bubbles: true })); i.remove();
  ok("load of an image " + seen, seen.join() === "document"); let err = 0; addEventListener("error", () => err++, { capture: true, once: true }); document.body.dispatchEvent(new Event("error")); ok("error reaches the window", err === 1); }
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

const CRYPTO: &str = r##"<!DOCTYPE html><title>start</title>
<script src="data:text/javascript,window.good=1" integrity="sha256-GOOD"></script>
<script src="data:text/javascript,window.bad=1" integrity="sha256-AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA="></script>
<link rel=stylesheet href="data:text/css,html{opacity:.5}" integrity="sha256-AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=">
<script>
const out = [], ok = (n, c) => { if (!c) out.push(n); }, enc = t => new TextEncoder().encode(t), dec = b => new TextDecoder().decode(b), S = crypto.subtle;
const hex = b => [...new Uint8Array(b)].map(x => x.toString(16).padStart(2, "0")).join("");
const fails = (p, name) => p.then(() => false, e => e.name === name);
(async () => {
  ok("integrity match", window.good === 1); ok("integrity mismatch", window.bad === undefined);
  ok("integrity css", getComputedStyle(document.documentElement).opacity === "1");
  ok("sha1", hex(await S.digest("SHA-1", enc("abc"))) === "a9993e364706816aba3e25717850c26c9cd0d89d");
  const k = await S.generateKey({ name: "AES-GCM", length: 256 }, true, ["decrypt", "encrypt"]), iv = crypto.getRandomValues(new Uint8Array(12));
  ok("key", k instanceof CryptoKey && k.type === "secret" && k.algorithm.length === 256 && k.usages.join() === "encrypt,decrypt" && String(k) === "[object CryptoKey]");
  const c = await S.encrypt({ name: "AES-GCM", iv }, k, enc("héllo")); ok("gcm size", c.byteLength === 22);
  ok("gcm", dec(await S.decrypt({ name: "aes-gcm", iv }, k, c)) === "héllo");
  const j = await S.exportKey("jwk", k), k2 = await S.importKey("jwk", j, "AES-GCM", false, ["decrypt"]);
  ok("jwk", j.kty === "oct" && j.alg === "A256GCM" && dec(await S.decrypt({ name: "AES-GCM", iv }, k2, c)) === "héllo");
  ok("not extractable", await fails(S.exportKey("raw", k2), "InvalidAccessError"));
  ok("wrong usage", await fails(S.encrypt({ name: "AES-GCM", iv }, k2, enc("x")), "InvalidAccessError"));
  new Uint8Array(c)[0] ^= 1; ok("tampered", await fails(S.decrypt({ name: "AES-GCM", iv }, k, c), "OperationError"));
  const h = await S.importKey("raw", enc("Jefe"), { name: "HMAC", hash: "SHA-256" }, false, ["sign", "verify"]), text = enc("what do ya want for nothing?");
  const mac = await S.sign("HMAC", h, text); ok("hmac", hex(mac).startsWith("5bdcc146bf60754e"));
  ok("hmac verify", await S.verify("HMAC", h, mac, text) && !(await S.verify("HMAC", h, mac, enc("x"))));
  const pw = await S.importKey("raw", enc("password"), "PBKDF2", false, ["deriveKey", "deriveBits"]);
  ok("pbkdf2", hex(await S.deriveBits({ name: "PBKDF2", hash: "SHA-1", salt: enc("salt"), iterations: 2 }, pw, 160)) === "ea6c014dc72d6f8ccd1ed92ace1d41f0d8de8957");
  const dk = await S.deriveKey({ name: "PBKDF2", hash: "SHA-256", salt: enc("salt"), iterations: 1000 }, pw, { name: "AES-CBC", length: 128 }, false, ["encrypt", "decrypt"]), iv16 = new Uint8Array(16);
  ok("cbc", dec(await S.decrypt({ name: "AES-CBC", iv: iv16 }, dk, await S.encrypt({ name: "AES-CBC", iv: iv16 }, dk, enc("block")))) === "block");
  for (const namedCurve of ["P-256", "P-384"]) {
    const s = await S.generateKey({ name: "ECDSA", namedCurve }, true, ["sign", "verify"]), alg = { name: "ECDSA", hash: "SHA-256" }, sig = await S.sign(alg, s.privateKey, text);
    const spki = await S.importKey("spki", await S.exportKey("spki", s.publicKey), { name: "ECDSA", namedCurve }, true, ["verify"]);
    ok("ecdsa " + namedCurve, await S.verify(alg, spki, sig, text) && !(await S.verify(alg, spki, sig, enc("x"))));
    const pk = await S.importKey("jwk", await S.exportKey("jwk", s.privateKey), { name: "ECDSA", namedCurve }, true, ["sign"]);
    ok("ec jwk " + namedCurve, hex(await S.exportKey("pkcs8", pk)) === hex(await S.exportKey("pkcs8", s.privateKey)));
    const e = { name: "ECDH", namedCurve }, a = await S.generateKey(e, false, ["deriveBits"]), b = await S.generateKey(e, false, ["deriveBits"]);
    ok("ecdh " + namedCurve, hex(await S.deriveBits({ name: "ECDH", public: b.publicKey }, a.privateKey, 256)) === hex(await S.deriveBits({ name: "ECDH", public: a.publicKey }, b.privateKey, 256)));
  }
  const rsa = (name, hash, uses) => S.generateKey({ name, hash, modulusLength: 1024, publicExponent: new Uint8Array([1, 0, 1]) }, true, uses);
  for (const [name, extra] of [["RSASSA-PKCS1-v1_5", {}], ["RSA-PSS", { saltLength: 20 }]]) {
    const s = await rsa(name, "SHA-256", ["sign", "verify"]), a = { name, ...extra }, sig = await S.sign(a, s.privateKey, text);
    ok("rsa key " + name, s.publicKey.algorithm.modulusLength === 1024 && s.publicKey.algorithm.publicExponent.join() === "1,0,1" && s.privateKey.usages.join() === "sign");
    const how = { name, hash: "SHA-256" }, spki = await S.importKey("spki", await S.exportKey("spki", s.publicKey), how, true, ["verify"]);
    ok("rsa " + name, sig.byteLength === 128 && await S.verify(a, spki, sig, text) && !(await S.verify(a, spki, sig, enc("x"))));
    const j = await S.exportKey("jwk", s.privateKey), k = await S.importKey("jwk", j, how, true, ["sign"]);
    ok("rsa jwk " + name, j.alg === (name === "RSA-PSS" ? "PS256" : "RS256") && j.e === "AQAB" && hex(await S.exportKey("pkcs8", k)) === hex(await S.exportKey("pkcs8", s.privateKey)));
  }
  { const s = await rsa("RSA-OAEP", "SHA-256", ["encrypt", "decrypt", "wrapKey", "unwrapKey"]), a = { name: "RSA-OAEP" };
    ok("oaep", dec(await S.decrypt(a, s.privateKey, await S.encrypt(a, s.publicKey, enc("héllo")))) === "héllo");
    const w = await S.wrapKey("raw", k, s.publicKey, a), u = await S.unwrapKey("raw", w, s.privateKey, a, "AES-GCM", true, ["decrypt"]); ok("oaep wrap", hex(await S.exportKey("raw", u)) === hex(await S.exportKey("raw", k)));
    ok("oaep too long", await fails(S.encrypt(a, s.publicKey, new Uint8Array(100)), "OperationError")); ok("rsa damaged", await fails(S.importKey("spki", new Uint8Array(9), { ...a, hash: "SHA-1" }, true, []), "DataError")); }
})().catch(e => out.push("threw " + e)).then(() => document.title = out.length ? "failed: " + out.join("; ") : "ready");
</script>"##;

/// Serves the page; what is posted is kept in the list.
fn serve(page: String, posted: Arc<Mutex<Vec<String>>>) -> u16 {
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
                page.as_str()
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
    let port = serve(PAGE.into(), posted.clone());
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

#[test]
fn crypto_and_integrity() {
    let good = "29JvUI4NDyzIs6bLsbuZCIc7EpVLUZi2pkqykxl3R0A=";
    let port = serve(CRYPTO.replace("GOOD", good), Default::default());
    let (tx, rx): (_, Receiver<Ev>) = channel();
    let tx2 = tx.clone();
    let loader = Arc::new(Loader::new(2, Arc::new(move |e| drop(tx.send(Ev::Load(e))))));
    let content = ContentHandle::spawn(1, loader.clone(), Settings::default(), Arc::new(move |_, u| drop(tx2.send(Ev::Up(u)))), true, false);
    content.send(Cmd::Viewport { w: 800.0, h: 600.0 });
    content.send(Cmd::Navigate { nav: 1, url: Url::parse(&format!("http://127.0.0.1:{port}/")).unwrap(), referrer: None, post: None });
    let mut last = String::new();
    let end = Instant::now() + Duration::from_secs(15);
    while let Some(left) = end.checked_duration_since(Instant::now()) {
        match rx.recv_timeout(left) {
            Ok(Ev::Load(e)) => content.send(Cmd::Load(e)),
            Ok(Ev::Up(Update::Title(t))) => {
                last = t;
                if last != "start" {
                    break;
                }
            }
            Ok(_) => {}
            Err(_) => break,
        }
    }
    assert_eq!(last, "ready");
}
