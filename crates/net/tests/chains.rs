// SPDX-License-Identifier: AGPL-3.0-or-later
//! Chains and pools of proxies. The proxies here find every name under
//! .example on this computer; nobody else finds them.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use raccoon_net::route::{self, State};
use raccoon_net::{Credentials, Dest, Mode, Request, Url};

type Log = Arc<Mutex<Vec<String>>>;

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

fn join(a: TcpStream, b: TcpStream) {
    let (mut a2, mut b2) = (a.try_clone().unwrap(), b.try_clone().unwrap());
    std::thread::spawn(move || {
        let _ = std::io::copy(&mut a2, &mut b2);
        let _ = b2.shutdown(std::net::Shutdown::Both);
    });
    let (mut a, mut b) = (a, b);
    let _ = std::io::copy(&mut b, &mut a);
    let _ = a.shutdown(std::net::Shutdown::Both);
}

/// Where a name leads; example.com is whom checks ask for.
fn far(log: &Log, who: &str, host: &str, port: u16) -> Option<TcpStream> {
    log.lock().unwrap().push(format!("{who}>{host}"));
    if host == "example.com" {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        return TcpStream::connect(l.local_addr().unwrap()).ok();
    }
    host.ends_with(".example").then(|| TcpStream::connect(("127.0.0.1", port)).ok())?
}

fn bytes(s: &mut TcpStream, n: usize) -> Vec<u8> {
    let mut b = vec![0; n];
    let _ = s.read_exact(&mut b);
    b
}

fn text0(s: &mut TcpStream) -> String {
    let mut v = Vec::new();
    loop {
        match bytes(s, 1)[0] {
            0 => return String::from_utf8(v).unwrap(),
            b => v.push(b),
        }
    }
}

fn socks5(who: &'static str, log: &Log) -> u16 {
    let log = log.clone();
    listen(move |mut s| {
        let n = bytes(&mut s, 2)[1];
        bytes(&mut s, n as usize);
        let _ = s.write_all(&[5, 0]);
        if bytes(&mut s, 4)[3] != 3 {
            return;
        }
        let n = bytes(&mut s, 1)[0];
        let host = String::from_utf8(bytes(&mut s, n as usize)).unwrap();
        let p = bytes(&mut s, 2);
        match far(&log, who, &host, u16::from_be_bytes([p[0], p[1]])) {
            Some(t) => {
                let _ = s.write_all(&[5, 0, 0, 1, 0, 0, 0, 0, 0, 0]);
                join(s, t);
            }
            None => drop(s.write_all(&[5, 4, 0, 1, 0, 0, 0, 0, 0, 0])),
        }
    })
}

fn socks4(who: &'static str, log: &Log) -> u16 {
    let log = log.clone();
    listen(move |mut s| {
        let h = bytes(&mut s, 8);
        assert_eq!(h[4..], [0, 0, 0, 1], "names go to the proxy");
        text0(&mut s);
        let host = text0(&mut s);
        match far(&log, who, &host, u16::from_be_bytes([h[2], h[3]])) {
            Some(t) => {
                let _ = s.write_all(&[0, 90, 0, 0, 0, 0, 0, 0]);
                join(s, t);
            }
            None => drop(s.write_all(&[0, 91, 0, 0, 0, 0, 0, 0])),
        }
    })
}

/// With a password; tunnels only to where it is told HTTPS is.
fn http(who: &'static str, log: &Log) -> u16 {
    let log = log.clone();
    listen(move |s| {
        let mut r = BufReader::new(s);
        let mut head = Vec::new();
        loop {
            let mut l = String::new();
            if r.read_line(&mut l).unwrap_or(0) < 3 {
                break;
            }
            head.push(l);
        }
        let mut s = r.into_inner();
        if !head.iter().any(|l| l.trim() == "Proxy-Authorization: Basic bWU6cEBzcw==") {
            return drop(s.write_all(b"HTTP/1.1 407 Who are you\r\nContent-Length: 0\r\n\r\n"));
        }
        assert!(!head.iter().any(|l| l.contains("raccoon")), "the relay's own password stays here");
        let target = head[0].split(' ').nth(1).unwrap();
        if head[0].starts_with("CONNECT") {
            let (h, p) = target.rsplit_once(':').unwrap();
            match far(&log, who, h, p.parse().unwrap()) {
                Some(t) => {
                    let _ = s.write_all(b"HTTP/1.1 200 Yes\r\n\r\n");
                    join(s, t);
                }
                None => drop(s.write_all(b"HTTP/1.1 502 No\r\n\r\n")),
            }
        } else {
            let u = Url::parse(target).unwrap();
            log.lock().unwrap().push(format!("{who}={}", u.path()));
            let _ = s.write_all(b"HTTP/1.1 200 OK\r\nCache-Control: no-store\r\nContent-Length: 5\r\nConnection: close\r\n\r\nasked");
        }
    })
}

fn checked(list: Vec<(String, String)>) {
    let names: Vec<String> = list.iter().map(|l| l.0.clone()).collect();
    route::check(list, 4, || {});
    let end = Instant::now() + Duration::from_secs(20);
    while names.iter().any(|n| route::health(n).is_none_or(|h| h.checking)) {
        assert!(Instant::now() < end, "checks end");
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn online(p: &str) -> bool {
    matches!(route::health(p).and_then(|h| h.state), Some(State::Online(_)))
}

/// One test: the way out is the program's.
#[test]
fn chains_and_pools() {
    let log = Log::default();
    let taken = || std::mem::take(&mut *log.lock().unwrap());
    // The site shows what it was asked.
    let web = listen(|s| {
        let mut r = BufReader::new(s);
        let mut all = String::new();
        while r.read_line(&mut all).unwrap_or(0) > 2 {}
        let first = all.lines().next().unwrap_or("").to_owned();
        assert!(!all.to_ascii_lowercase().contains("proxy-"), "{all}");
        let _ = r.get_mut().write_all(format!("HTTP/1.1 200 OK\r\nCache-Control: no-store\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{first}", first.len()).as_bytes());
    });
    let (a, b, c) = (socks5("a", &log), socks4("b", &log), http("c", &log));
    let site = format!("http://site.example:{web}/x?y=1");

    // Three hops: each knows only the next.
    route::set("", &format!("socks5://127.0.0.1:{a} socks4://b.example:{b} socks5://a2.example:{a}")).unwrap();
    assert_eq!(get(&site).unwrap(), "GET /x?y=1 HTTP/1.1");
    assert_eq!(taken(), ["a>b.example", "b>a2.example", "a>site.example"]);
    assert_eq!(route::current().len(), 3);

    // An HTTP proxy at the end is asked, not tunnelled through; one in the
    // middle is a tunnel. Both want a password.
    route::set("", &format!("socks5://127.0.0.1:{a} http://me:p%40ss@c.example:{c}")).unwrap();
    assert_eq!(get(&site).unwrap(), "asked");
    assert_eq!(taken(), ["a>c.example", "c=/x"]);
    route::set("", &format!("http://me:p%40ss@127.0.0.1:{c} socks4://b.example:{b}")).unwrap();
    assert_eq!(get(&site).unwrap(), "GET /x?y=1 HTTP/1.1");
    assert_eq!(taken(), ["c>b.example", "b>site.example"]);
    route::set("", &format!("http://me:wrong@127.0.0.1:{c} socks4://b.example:{b}")).unwrap();
    assert!(get(&site).unwrap_err().contains("password"));

    // A pool: what does not work is passed over, what works is kept.
    let hangs_up = listen(drop);
    let (dead, sick, good) = ("socks5://127.0.0.1:1".to_owned(), format!("socks5://127.0.0.1:{hangs_up}"), format!("socks5://127.0.0.1:{a}/"));
    let good = route::parse(&good, None).unwrap().to_string();
    route::set("", &format!("{dead}|{sick}|{good}|socks4://127.0.0.1:{b}")).unwrap();
    taken();
    for _ in 0..3 {
        assert_eq!(get(&site).unwrap(), "GET /x?y=1 HTTP/1.1");
    }
    assert_eq!(taken(), ["a>site.example"; 3]);
    assert_eq!(route::current(), [good.clone()]);
    assert!(online(&good) && !online(&dead) && !online(&sick));

    // A site that is not there is not the proxies' fault.
    assert!(get("http://no.such.host/").unwrap_err().contains("unreachable"));
    assert_eq!(taken(), ["a>no.such.host"]);
    assert!(online(&good));

    // Nothing goes around a pool in which nothing works, or a wrong chain.
    route::set("", &format!("{dead}|{sick}")).unwrap();
    assert!(get(&site).is_err());
    route::block("the pool is gone");
    assert_eq!(route::error().unwrap(), "the pool is gone");
    assert!(get(&format!("http://127.0.0.1:{web}/")).is_err());
    assert!(taken().is_empty());

    // Checks go the way that is asked for, whatever is set.
    let far_b = format!("socks4://b.example:{b}");
    checked(vec![(far_b.clone(), good.clone()), (dead.clone(), String::new()), (good.clone(), String::new())]);
    assert!(online(&far_b) && online(&good) && !online(&dead));
    let mut seen = taken();
    seen.sort();
    assert_eq!(seen, ["a>b.example", "a>example.com", "b>example.com"]);
    route::set("", "").unwrap();
}
