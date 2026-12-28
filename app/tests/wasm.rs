// SPDX-License-Identifier: AGPL-3.0-or-later
//! WebAssembly, used by a real page.

use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::mpsc::channel;
use std::sync::Arc;
use std::time::{Duration, Instant};

use raccoon_app::content::{Cmd, ContentHandle, Update};
use raccoon_app::loader::{LoadEvent, Loader};
use raccoon_app::settings::Settings;
use raccoon_net::Url;

const WAT: &str = r#"(module
  (import "env" "log" (func $log (param i32 f64)))
  (import "env" "back" (func $back (param i32) (result i32)))
  (import "env" "base" (global $base i32))
  (memory (export "mem") 1 10)
  (table (export "tab") 4 funcref)
  (table (export "refs") 2 externref)
  (global (export "count") (mut i64) (i64.const 7))
  (elem (i32.const 1) $add)
  (data (i32.const 8) "raccoon")
  (func $add (export "add") (param i32 i32) (result i32) local.get 0 local.get 1 i32.add global.get $base i32.add)
  (func (export "neg") (param i64) (result i64) i64.const 0 local.get 0 i64.sub)
  (func (export "say") i32.const 5 f64.const 1.5 call $log)
  (func (export "grow") (result i32) i32.const 1 memory.grow drop i32.const 3 call $back)
  (func (export "two") (result i32 f32) i32.const 1 f32.const 0.5)
  (func (export "id") (param externref) (result externref) local.get 0)
  (func (export "trap") unreachable)
  (func (export "div") (param i32) (result i32) i32.const 1 local.get 0 i32.div_s)
  (func (export "deep") (param i32) (result i32) local.get 0 call $back)
  (func (export "sum") (param i32) (result i32) (local i32)
    (loop local.get 1 local.get 0 i32.add local.set 1 local.get 0 i32.const 1 i32.sub local.tee 0 br_if 0) local.get 1)
  (func (export "forever") (loop br 0)))"#;

const PAGE: &str = r##"<!DOCTYPE html><title>start</title><script>
const out = [], ok = (n, c) => { if (!c) out.push(n); };
const throws = (f, C, t) => { try { f(); return false; } catch (e) { if (e instanceof C && String(e).includes(t || "")) return true; out.push("got " + e); return false; } };
(async () => {
  const log = []; let back = x => x * 2;
  const env = { log: (...a) => { log.push(a); }, back: x => back(x), base: 100 };
  const { module, instance } = await WebAssembly.instantiateStreaming(fetch("/m.wasm"), { env }), e = instance.exports;
  ok("add", e.add(1, 2) === 103 && e.add("4", 4294967295) === 103 && e.add() === 100 && e.add.length === 2 && String(e.add).includes("[native code]"));
  ok("i64", e.neg(5n) === -5n && throws(() => e.neg(5), TypeError)); ok("two", String(e.two()) === "1,0.5");
  e.say(); ok("import", String(log) === "5,1.5");
  const b = e.mem.buffer, u = new Uint8Array(b); ok("data", String.fromCharCode(...u.subarray(8, 15)) === "raccoon" && e.mem.buffer === b);
  ok("transfer", throws(() => b.transfer(), TypeError) && throws(() => b.transfer(0), TypeError));
  let seen; back = x => { seen = [b.byteLength, u.length, u[8], e.mem.buffer.byteLength]; return x; };
  ok("grow", e.grow() === 3 && String(seen) === "0,0,,131072" && b.detached !== false);
  ok("grow by script", e.mem.grow(2) === 2 && e.mem.buffer.byteLength === 262144 && throws(() => e.mem.grow(100), RangeError)); new Uint8Array(e.mem.buffer)[262143] = 9;
  ok("table", e.tab.length === 4 && e.tab.get(1) === e.add && e.tab.get(0) === null && throws(() => e.tab.get(9), RangeError)); e.tab.set(0, e.neg); ok("table set", e.tab.get(0)(1n) === -1n && throws(() => e.tab.set(0, () => 1), TypeError));
  const o = {}; ok("externref", e.id(o) === o && e.id(null) === null && e.id(undefined) === undefined && e.id("s") === "s"); e.refs.set(1, o); ok("refs", e.refs.get(1) === o && e.refs.get(0) === undefined || e.refs.get(0) === null);
  ok("global", e.count.value === 7n); e.count.value = 9n; ok("global set", e.count.value === 9n);
  ok("traps", throws(() => e.trap(), WebAssembly.RuntimeError, "unreachable") && throws(() => e.div(0), WebAssembly.RuntimeError, "divide by zero"));
  const mine = new Error("mine"); back = () => { throw mine; }; let got; try { e.deep(1); } catch (x) { got = x; } ok("throws through", got === mine);
  back = x => x ? e.deep(x - 1) + 1 : 0; ok("nested", e.deep(40) === 40); back = x => e.deep(x); ok("endless nesting", throws(() => e.deep(1), RangeError));
  ok("loop", e.sum(3000000) === (4500001500000 | 0));
  ok("describe", WebAssembly.Module.imports(module).map(i => i.kind).join() === "function,function,global" && WebAssembly.Module.exports(module).some(x => x.name === "mem" && x.kind === "memory"));
  ok("link", throws(() => new WebAssembly.Instance(module, { env: {} }), WebAssembly.LinkError) && throws(() => new WebAssembly.Instance(module), TypeError));
  ok("bad", !WebAssembly.validate(new Uint8Array([0, 97])) && throws(() => new WebAssembly.Module(new Uint8Array([0, 97])), WebAssembly.CompileError) && new WebAssembly.CompileError("x") instanceof Error);
  ok("type", await WebAssembly.compileStreaming(fetch("/page")).then(() => false, x => x instanceof TypeError));
  const m = new WebAssembly.Memory({ initial: 1 }); ok("memory", m.buffer.byteLength === 65536 && String(m) === "[object WebAssembly.Memory]" && throws(() => new WebAssembly.Memory({ initial: 60000 }), RangeError));
  setTimeout(() => { document.title = out.length ? "failed: " + out.join("; ") : "ready"; }, 0); setTimeout(() => { document.title = "stopped"; }, 50);
  e.forever(); out.push("forever ended");
})().catch(e => document.title = "failed: " + e + " " + e.stack + " " + out.join("; "));
</script>"##;

#[test]
fn page_uses_webassembly() {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    let wasm = wat::parse_str(WAT).unwrap();
    std::thread::spawn(move || {
        for mut s in l.incoming().flatten() {
            let mut buf = [0u8; 8192];
            let n = s.read(&mut buf).unwrap_or(0);
            let (ty, body) = if buf[..n].starts_with(b"GET /m.wasm") { ("application/wasm", &wasm[..]) } else { ("text/html", PAGE.as_bytes()) };
            let _ = s.write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: {ty}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len()).as_bytes());
            let _ = s.write_all(body);
        }
    });
    enum Ev {
        Load(LoadEvent),
        Up(Update),
    }
    let (tx, rx) = channel();
    let tx2 = tx.clone();
    let loader = Arc::new(Loader::new(3, Arc::new(move |e| drop(tx.send(Ev::Load(e))))));
    let settings = Settings { js_time_limit_s: 2, js_memory_mb: 256, ..Settings::default() };
    let content = ContentHandle::spawn(1, loader.clone(), settings, Arc::new(move |_, u| drop(tx2.send(Ev::Up(u)))), true, false);
    content.send(Cmd::Viewport { w: 800.0, h: 600.0 });
    content.send(Cmd::Navigate { nav: 1, url: Url::parse(&format!("http://127.0.0.1:{port}/page")).unwrap(), referrer: None, post: None });
    let end = Instant::now() + Duration::from_secs(20);
    let mut titles = Vec::new();
    while let Some(left) = end.checked_duration_since(Instant::now()) {
        match rx.recv_timeout(left) {
            Ok(Ev::Load(e)) => content.send(Cmd::Load(e)),
            Ok(Ev::Up(Update::Title(t))) => {
                let last = t == "stopped" || t.starts_with("failed");
                titles.push(t);
                if last {
                    break;
                }
            }
            Ok(_) => {}
            Err(_) => break,
        }
    }
    assert!(titles.iter().any(|t| t == "ready"), "{titles:?}");
}
