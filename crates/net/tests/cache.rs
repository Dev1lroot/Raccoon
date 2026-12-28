// SPDX-License-Identifier: AGPL-3.0-or-later
//! The HTTP cache against a real server. One test: the cache is the program's.

use std::io::{BufRead, BufReader, Write};
use std::sync::{Arc, Mutex};

use raccoon_net::cache::{self, Disk, Use};
use raccoon_net::{Credentials, Dest, Mode, Request, Response, Url};

type Log = Arc<Mutex<Vec<String>>>;

fn serve() -> (u16, Log) {
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    let log = Log::default();
    let seen = log.clone();
    std::thread::spawn(move || {
        for (n, s) in l.incoming().flatten().enumerate() {
            let mut r = BufReader::new(s);
            let mut head = String::new();
            while r.read_line(&mut head).unwrap_or(0) > 2 {}
            let path = head.split(' ').nth(1).unwrap_or("").to_owned();
            seen.lock().unwrap().push(head.clone());
            let fresh = "Cache-Control: max-age=60\r\n";
            let known = head.contains("If-None-Match: \"v1\"");
            let (status, extra) = match path.split('?').next().unwrap() {
                "/tag" if known => ("304 Not Modified", "ETag: \"v1\"\r\nX-New: yes\r\n".to_owned()),
                "/tag" => ("200 OK", "ETag: \"v1\"\r\nCache-Control: no-cache\r\n".to_owned()),
                "/never" => ("200 OK", "Cache-Control: no-store, max-age=60\r\n".to_owned()),
                "/vary" => ("200 OK", format!("{fresh}Vary: Accept-Encoding, X-Kind\r\n")),
                "/moved" => ("301 Moved Permanently", "Location: /page\r\n".to_owned()),
                "/cookie" => ("200 OK", format!("{fresh}Set-Cookie: c={n}\r\n")),
                "/plain" => ("200 OK", String::new()),
                "/open" => ("200 OK", format!("{fresh}Access-Control-Allow-Origin: *\r\n")),
                _ => ("200 OK", fresh.to_owned()),
            };
            let body = if status.starts_with("304") { String::new() } else if path.starts_with("/big") { "x".repeat(40_000) } else { format!("answer {n}") };
            let _ = r.get_mut().write_all(format!("HTTP/1.1 {status}\r\n{extra}Content-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).as_bytes());
        }
    });
    (port, log)
}

#[test]
fn cache_over_http() {
    let (port, log) = serve();
    let count = || log.lock().unwrap().len();
    let page = |host: &str| Url::parse(&format!("http://{host}:{port}/")).unwrap();
    let req = |path: &str, from: &str, headers: &[(&str, &str)], method: &str, mode: Mode| Request {
        url: page("127.0.0.1").join(path).unwrap(),
        method: method.into(),
        headers: headers.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect(),
        body: None,
        dest: Dest::Empty,
        referrer: Some(page(from)),
        mode,
        credentials: Credentials::SameOrigin,
    };
    let ask = |path: &str, headers: &[(&str, &str)]| raccoon_net::request(&req(path, "127.0.0.1", headers, "GET", Mode::Cors)).unwrap();
    let with = |u: Use, path: &str| {
        let before = cache::enter(u);
        let r = raccoon_net::request(&req(path, "127.0.0.1", &[], "GET", Mode::Cors));
        cache::enter(before);
        r
    };
    // Is the second answer the first one?
    let twice = |path: &str| ask(path, &[]).body == ask(path, &[]).body;
    let has = |r: &Response, k: &str| r.headers.iter().any(|h| h.0 == k);

    assert!(twice("/page") && count() == 1);
    assert!(!twice("/never") && !twice("/plain"));
    let a = with(Use::Reload, "/page").unwrap().body;
    assert!(a != b"answer 0" && ask("/page", &[]).body == a);

    // Asked again, not sent again.
    let n = count();
    let (one, two) = (ask("/tag", &[]), ask("/tag", &[]));
    assert!(one.body == two.body && two.status == 200 && count() == n + 2 && has(&two, "x-new") && !has(&one, "x-new"));
    // A page that asks by itself gets the 304.
    assert_eq!(ask("/tag", &[("If-None-Match", "\"v1\"")]).status, 304);
    let n = count();
    assert!(with(Use::Force, "/tag").unwrap().body == one.body && count() == n);
    assert!(with(Use::NoCache, "/page").unwrap().body != a && count() == n + 1);
    assert!(with(Use::Only, "/unknown").is_err() && count() == n + 1);
    let b = ask("/page", &[]).body;
    assert!(with(Use::NoStore, "/page").unwrap().body != b && ask("/page", &[]).body == b);

    // Vary
    let v = ask("/vary", &[("X-Kind", "a")]).body;
    assert!(ask("/vary", &[("X-Kind", "a")]).body == v && ask("/vary", &[("X-Kind", "b")]).body != v);

    // Redirects, and an answer that brings a cookie.
    let n = count();
    assert!(ask("/moved", &[]).body == b && ask("/moved", &[]).url.path() == "/page" && count() == n + 1);
    assert!(twice("/cookie") && !has(&ask("/cookie", &[]), "set-cookie"));

    // Changing something at an address makes it old.
    raccoon_net::request(&req("/page", "127.0.0.1", &[], "POST", Mode::Cors)).unwrap();
    assert!(ask("/page", &[]).body != b);

    // Another site has its own; what it may not read stays unread.
    let c = ask("/open", &[]).body;
    let other = |path: &str, mode| raccoon_net::request(&req(path, "localhost", &[], "GET", mode));
    assert!(other("/open", Mode::Cors).unwrap().body != c);
    assert!(other("/page", Mode::Cors).is_err() && other("/page", Mode::Cors).is_err());
    assert!(other("/page", Mode::NoCors).unwrap().opaque && other("/page", Mode::NoCors).unwrap().opaque && other("/page", Mode::Cors).is_err());

    // On the disk: readable by us alone, there after a restart, and limited.
    let dir = std::env::temp_dir().join(format!("raccoon-cache-{}", std::process::id()));
    let disk = |key: u8| {
        let flip = move |_: &str, b: &[u8]| Some(b.iter().map(|x| x ^ key).collect::<Vec<u8>>());
        Disk { dir: dir.clone(), limit: 200_000, name: Box::new(|k| format!("{:016x}", k.bytes().fold(7u64, |h, b| h.wrapping_mul(31).wrapping_add(b as u64)))), seal: Box::new(flip), open: Box::new(flip) }
    };
    cache::set_disk(Some(disk(9)));
    let (d, big) = (ask("/page?disk", &[]).body, ask("/big", &[]).body.len());
    cache::set_disk(None);
    let n = count();
    assert!(ask("/page?disk", &[]).body != d && count() == n + 1, "in memory only");
    cache::set_disk(Some(disk(9)));
    assert!(ask("/page?disk", &[]).body == d && ask("/big", &[]).body.len() == big && count() == n + 1);
    for i in 0..12 {
        ask(&format!("/big?{i}"), &[]);
    }
    cache::flush();
    let used = || std::fs::read_dir(&dir).unwrap().flatten().map(|f| f.metadata().unwrap().len()).sum::<u64>();
    assert!(used() > 80_000 && used() <= 200_000, "{}", used());
    cache::clear();
    assert_eq!(used(), 0);
    cache::set_disk(None);
    let _ = std::fs::remove_dir_all(&dir);
}
