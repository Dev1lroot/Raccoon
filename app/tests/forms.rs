// SPDX-License-Identifier: AGPL-3.0-or-later
//! Typing into page text fields, POST forms and login capture.

use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::mpsc::{channel, Receiver};
use std::sync::Arc;
use std::time::{Duration, Instant};

use raccoon_app::content::{Cmd, ContentHandle, Mods, Update};
use raccoon_app::loader::{LoadEvent, Loader};
use raccoon_app::settings::Settings;
use raccoon_net::Url;

const PAGE: &str = "<!DOCTYPE html><style>body{margin:0}input{display:block;width:200px;height:30px;margin:0;border:0;padding:0}</style>\
<form method=post action=/login><input name=user><input type=password name=pw><button>Go</button></form>";

/// A one-page HTTP server on localhost.
fn serve(page: &'static str) -> u16 {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for s in l.incoming().flatten() {
            let mut s = s;
            let mut buf = [0u8; 4096];
            let _ = s.read(&mut buf);
            let resp = format!("HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}", page.len(), page);
            let _ = s.write_all(resp.as_bytes());
        }
    });
    port
}

enum Ev {
    Load(LoadEvent),
    Up(Update),
}

fn run(javascript: bool) -> Vec<Update> {
    let port = serve(PAGE);
    let (tx, rx): (_, Receiver<Ev>) = channel();
    let tx2 = tx.clone();
    let loader = Arc::new(Loader::new(2, Arc::new(move |e| {
        let _ = tx.send(Ev::Load(e));
    })));
    let settings = Settings { javascript, save_form_data: true, ..Settings::default() };
    let content = ContentHandle::spawn(1, loader.clone(), settings, Arc::new(move |_, u| {
        let _ = tx2.send(Ev::Up(u));
    }), true, false);
    content.send(Cmd::Viewport { w: 800.0, h: 600.0 });
    let url = Url::parse(&format!("http://127.0.0.1:{port}/")).unwrap();
    content.send(Cmd::Navigate { nav: 1, url, referrer: None, post: None });
    let mut out = Vec::new();
    let pump = |d: Duration, out: &mut Vec<Update>| {
        let end = Instant::now() + d;
        while let Some(left) = end.checked_duration_since(Instant::now()) {
            match rx.recv_timeout(left) {
                Ok(Ev::Load(e)) => content.send(Cmd::Load(e)),
                Ok(Ev::Up(u)) => out.push(u),
                Err(_) => break,
            }
        }
    };
    pump(Duration::from_millis(1200), &mut out);
    let typ = |s: &str| {
        for c in s.chars() {
            content.send(Cmd::Key { key: c.to_string(), code: String::new(), mods: Mods::default(), text: Some(c.to_string()) });
        }
    };
    content.send(Cmd::Click { x: 50.0, y: 15.0, button: 0, mods: Mods::default() });
    pump(Duration::from_millis(200), &mut out);
    typ("alicx");
    content.send(Cmd::Key { key: "Backspace".into(), code: String::new(), mods: Mods::default(), text: None });
    typ("e");
    content.send(Cmd::Key { key: "Tab".into(), code: String::new(), mods: Mods::default(), text: None });
    pump(Duration::from_millis(200), &mut out);
    typ("pw 12345");
    content.send(Cmd::Key { key: "Enter".into(), code: String::new(), mods: Mods::default(), text: None });
    pump(Duration::from_millis(800), &mut out);
    drop(content);
    out
}

fn check(out: &[Update]) {
    assert!(out.iter().any(|u| matches!(u, Update::Editing(true))), "field never got focus");
    let login = out.iter().find_map(|u| match u {
        Update::FormSubmitted { site, login, .. } => Some((site.clone(), login.clone())),
        _ => None,
    });
    let (site, login) = login.expect("no FormSubmitted");
    assert!(site.starts_with("http://127.0.0.1:"), "{site}");
    assert_eq!(login, Some(("alice".to_string(), "pw 12345".to_string())));
    let post = out.iter().find_map(|u| match u {
        Update::Navigate { url, post, .. } => Some((url.clone(), post.clone())),
        _ => None,
    });
    let (url, post) = post.expect("form did not navigate");
    assert_eq!(url.path(), "/login");
    assert_eq!(String::from_utf8(post.expect("not a POST").body).unwrap(), "user=alice&pw=pw+12345");
}

#[test]
fn login_form_without_javascript() {
    check(&run(false));
}

#[test]
fn login_form_with_javascript() {
    check(&run(true));
}
