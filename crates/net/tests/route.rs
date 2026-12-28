// SPDX-License-Identifier: AGPL-3.0-or-later
//! Proxies and encrypted DNS. Names under .example exist only at the
//! proxy's end, so an answer proves the way it came.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};

use raccoon_net::{route, Credentials, Dest, Mode, Request, Url};

fn get(url: &str) -> Result<String, String> {
    raccoon_net::cache::enter(raccoon_net::cache::Use::NoStore);
    let url = Url::parse(url).unwrap();
    let r = Request { referrer: Some(url.clone()), url, method: "GET".into(), headers: vec![], body: None, dest: Dest::Empty, mode: Mode::Cors, credentials: Credentials::SameOrigin };
    raccoon_net::request(&r).map(|r| String::from_utf8_lossy(&r.body).into_owned())
}

fn listen(f: impl Fn(TcpStream) + Send + Sync + 'static) -> u16 {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    let f = Arc::new(f);
    std::thread::spawn(move || {
        for s in l.incoming().flatten() {
            let f = f.clone();
            std::thread::spawn(move || f(s));
        }
    });
    port
}

fn head(r: &mut impl BufRead) -> String {
    let mut h = String::new();
    while r.read_line(&mut h).unwrap_or(0) > 2 {}
    h
}

fn site(s: TcpStream) {
    let mut r = BufReader::new(s);
    head(&mut r);
    let _ = r.get_mut().write_all(b"HTTP/1.1 200 OK\r\nCache-Control: no-store\r\nContent-Length: 4\r\nConnection: close\r\n\r\nsite");
}

/// SOCKS5 with a login; tells what it was asked for.
fn socks(mut s: TcpStream, asked: &Mutex<Vec<String>>) -> Option<()> {
    let mut take = |s: &mut TcpStream, n: usize| {
        let mut b = vec![0; n];
        s.read_exact(&mut b).ok().map(|()| b)
    };
    let n = take(&mut s, 2)?[1];
    take(&mut s, n as usize)?;
    s.write_all(&[5, 2]).ok()?;
    let n = take(&mut s, 2)?[1];
    let user = take(&mut s, n as usize)?;
    let n = take(&mut s, 1)?[0];
    let good = user == b"me" && take(&mut s, n as usize)? == b"p@ss";
    s.write_all(&[1, !good as u8]).ok()?;
    let kind = take(&mut s, 4)?[3];
    assert_eq!(kind, 3, "names go to the proxy");
    let n = take(&mut s, 1)?[0];
    let name = String::from_utf8(take(&mut s, n as usize)?).ok()?;
    take(&mut s, 2)?;
    asked.lock().unwrap().push(name);
    s.write_all(&[5, 0, 0, 1, 0, 0, 0, 0, 0, 0]).ok()?;
    site(s);
    Some(())
}

/// One test: the way out is the program's.
#[test]
fn proxies() {
    let web = listen(site);
    let asked = Arc::new(Mutex::new(Vec::new()));
    let a = asked.clone();
    let port = listen(move |s| drop(socks(s, &a)));

    route::set("", &format!("socks5://me:p%40ss@127.0.0.1:{port}")).unwrap();
    assert_eq!(get("http://one.example/").unwrap(), "site");
    assert_eq!(get("http://hidden.onion/").unwrap(), "site");
    assert_eq!(*asked.lock().unwrap(), ["one.example", "hidden.onion"]);
    // This machine is reached directly.
    assert_eq!(get(&format!("http://127.0.0.1:{web}/")).unwrap(), "site");
    assert_eq!(asked.lock().unwrap().len(), 2);

    // An HTTP proxy.
    let lines = Arc::new(Mutex::new(Vec::new()));
    let l = lines.clone();
    let port = listen(move |s| {
        let mut r = BufReader::new(s);
        l.lock().unwrap().push(head(&mut r).lines().next().unwrap_or("").to_owned());
        let _ = r.get_mut().write_all(b"HTTP/1.1 200 OK\r\nCache-Control: no-store\r\nContent-Length: 4\r\nConnection: close\r\n\r\nsite");
    });
    route::set("", &format!("http://127.0.0.1:{port}")).unwrap();
    assert_eq!(get("http://two.example/x").unwrap(), "site");
    assert!(lines.lock().unwrap()[0].contains("two.example"));

    // Nothing goes around a proxy that is not there, or a wrong setting.
    route::set("", "socks5://127.0.0.1:1").unwrap();
    assert!(get("http://example.com/").is_err());
    assert!(route::set("", "nonsense").is_err() && route::error().is_some());
    assert!(get(&format!("http://127.0.0.1:{web}/")).is_err());
    route::set("", "").unwrap();
    assert_eq!(get(&format!("http://localhost:{web}/")).unwrap(), "site");
    assert!(get("http://hidden.onion/").unwrap_err().contains("Tor"));
}

/// Needs the internet: cargo test -p raccoon-net --test route -- --ignored
#[test]
#[ignore]
fn encrypted_dns() {
    let mut good = 0;
    for (key, ..) in raccoon_net::dns::SERVERS {
        route::set(key, "").unwrap();
        match get("https://example.com/") {
            Ok(t) => assert!(t.contains("Example Domain"), "{key}"),
            // Some networks are not served by some of them.
            Err(e) if e.contains("it refused") => {
                println!("{key} refuses this network");
                continue;
            }
            Err(e) => panic!("{key}: {e}"),
        }
        let e = get("https://no-such-name-here.example.com/").unwrap_err();
        assert!(e.contains("there is no"), "{key}: {e}");
        good += 1;
    }
    println!("{good} work");
    assert!(good > 1);
}
