// SPDX-License-Identifier: AGPL-3.0-or-later
//! The way out: which DNS server finds hosts, and the proxies (Tor, for one)
//! connections go through. With a proxy, names are looked up at its end.
//!
//! A way has one or more hops, passed one after the other (a chain). A hop
//! is a proxy, or a pool of them: one is used for as long as it works, then
//! another takes its place.
//!
//! Nothing goes around a chosen server or proxy, also not if the setting
//! makes no sense: then nothing is loaded.

use std::collections::{HashMap, VecDeque};
use std::io::{self, Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, RwLock};
use std::time::{Duration, Instant};

use base64::Engine;
use url::Url;

use crate::dns::{self, Dns};

const CONNECT: Duration = Duration::from_secs(15);
/// How many members of pools are tried for one connection, and how long.
const TRIES: usize = 5;
const TRY_FOR: Duration = Duration::from_secs(40);
/// Checks ask a proxy for a connection to this host; nothing is sent there.
const CHECK_HOST: (&str, u16) = ("example.com", 443);

/// Proxies offered by name: (key, name, address).
pub const PROXIES: &[(&str, &str, &str)] = &[("tor", "Tor", "socks5://127.0.0.1:9050"), ("tor-browser", "Tor Browser", "socks5://127.0.0.1:9150")];

/// The kinds of proxies: (scheme, name).
pub const KINDS: &[(&str, &str)] = &[("socks5", "SOCKS5"), ("socks4", "SOCKS4"), ("http", "HTTP")];

struct Way {
    hops: Vec<Vec<Url>>,
    /// The member of each hop in use, once there was a connection.
    at: Mutex<Vec<Option<usize>>>,
}

struct Route {
    dns: Arc<Dns>,
    direct: ureq::Agent,
    /// The proxies, and the agent that uses them (through [`relay`]).
    proxy: Option<(Arc<Way>, ureq::Agent)>,
}

/// The address of a proxy: `socks5://`, `socks4://` or `http://`, with
/// `user:password@` if it wants that. Lists often leave the scheme out, for
/// which `kind` is used: `host:port`, `user:password@host:port`,
/// `host:port:user:password` and `user:password:host:port`.
pub fn parse(text: &str, kind: Option<&str>) -> Result<Url, String> {
    let text = text.trim();
    let wrong = || format!("\"{text}\" is not the address of a proxy (socks5://host:port or http://host:port)");
    let port = |p: &str| p.parse::<u16>().is_ok_and(|p| p > 0);
    let (scheme, rest) = match (text.split_once("://"), kind) {
        (Some((s, r)), _) => (s.to_ascii_lowercase(), r),
        (None, Some(k)) => (k.to_owned(), text),
        (None, None) => return Err(wrong()),
    };
    let scheme = match scheme.as_str() {
        "socks" | "socks5" | "socks5h" => "socks5",
        // Names always go to the proxy (4a): looking them up here would
        // tell the network which sites are visited.
        "socks4" | "socks4a" => "socks4",
        "http" => "http",
        "https" => return Err(format!("\"{text}\": proxies that are themselves reached by HTTPS are not supported")),
        _ => return Err(wrong()),
    };
    let rest = rest.trim_end_matches('/');
    let parts: Vec<&str> = rest.split(':').collect();
    let (at, login) = match parts[..] {
        [h, p, user, pass] if !rest.contains(['@', '[']) && port(p) => (format!("{h}:{p}"), Some((user, pass))),
        [user, pass, h, p] if !rest.contains(['@', '[']) && port(p) => (format!("{h}:{p}"), Some((user, pass))),
        _ if text.contains("://") || rest.rsplit(':').next().is_some_and(port) => (rest.to_owned(), None),
        _ => return Err(wrong()),
    };
    let mut url = Url::parse(&format!("{scheme}://{at}")).map_err(|_| wrong())?;
    if url.host_str().is_none_or(|h| h.is_empty() || h.contains(['%', '|', '>', ',', ';'])) || !matches!(url.path(), "" | "/") || url.query().is_some() || url.fragment().is_some() || url.port() == Some(0) {
        return Err(wrong());
    }
    if let Some((user, pass)) = login {
        url.set_username(user).and_then(|()| url.set_password(Some(pass))).map_err(|()| wrong())?;
    }
    Ok(url)
}

fn build(dns: &str, proxy: &str) -> Result<Route, String> {
    let dns = Arc::new(Dns::new(dns)?);
    let agent = |p: Option<ureq::Proxy>| {
        let d = dns.clone();
        let b = ureq::AgentBuilder::new()
            .timeout_connect(CONNECT)
            // Tor takes its time.
            .timeout_read(Duration::from_secs(if p.is_some() { 60 } else { 30 }))
            .redirects(0)
            .resolver(move |n: &str| dns::split(n).and_then(|(h, p)| d.resolve(&h, p)))
            .tls_connector(Arc::new(crate::tls::Connector));
        p.into_iter().fold(b, |b, p| b.proxy(p)).build()
    };
    let p = proxy.trim();
    let p = PROXIES.iter().find(|x| x.0 == p).map_or(p, |x| x.2);
    let proxy = if p.is_empty() || p == "none" {
        None
    } else {
        let hops = p.split_whitespace().map(|h| h.split('|').map(|m| parse(m, None)).collect()).collect::<Result<Vec<Vec<Url>>, _>>()?;
        if let Some(u) = hops.iter().skip(1).flatten().find(|u| !beyond(u.host_str())) {
            return Err(format!("{} is on this computer, so it can only be the first of a chain", name(u)));
        }
        let (port, key) = relay()?;
        let own = ureq::Proxy::new(format!("http://raccoon:{key}@127.0.0.1:{port}")).map_err(|e| e.to_string())?;
        let at = Mutex::new(vec![None; hops.len()]);
        Some((Arc::new(Way { hops, at }), agent(Some(own))))
    };
    Ok(Route { direct: agent(None), dns, proxy })
}

fn route() -> &'static RwLock<Arc<Result<Route, String>>> {
    static R: OnceLock<RwLock<Arc<Result<Route, String>>>> = OnceLock::new();
    R.get_or_init(|| RwLock::new(Arc::new(build("", ""))))
}

fn now() -> Arc<Result<Route, String>> {
    route().read().unwrap_or_else(|e| e.into_inner()).clone()
}

fn change(dns: &str, proxy: &str, make: impl FnOnce() -> Result<Route, String>) {
    static LAST: OnceLock<Mutex<(String, String)>> = OnceLock::new();
    let mut last = lock(LAST.get_or_init(Default::default));
    if last.0 != dns || last.1 != proxy {
        *last = (dns.to_owned(), proxy.to_owned());
        *route().write().unwrap_or_else(|e| e.into_inner()) = Arc::new(make());
        crate::h2::forget();
    }
}

/// Use this DNS server ("": the system's; a key of [`dns::SERVERS`];
/// https://... or tls://...) and this proxy ("": none; a key of
/// [`PROXIES`]; or addresses as [`parse`] takes them, with spaces between
/// the hops of a chain and "|" between the members of a pool). Old
/// connections are not reused.
pub fn set(dns: &str, proxy: &str) -> Result<(), String> {
    change(dns, proxy, || build(dns, proxy));
    now().as_ref().as_ref().map(drop).map_err(Clone::clone)
}

/// Load nothing, for this reason, until [`set`] is called.
pub fn block(why: &str) {
    change("", &format!("\n{why}"), || Err(why.to_owned()));
}

/// Why nothing can be loaded, if the settings make no sense.
pub fn error() -> Option<String> {
    now().as_ref().as_ref().err().cloned()
}

/// The proxies the latest connection went through, first hop first.
pub fn current() -> Vec<String> {
    let r = now();
    let Some((way, _)) = r.as_ref().as_ref().ok().and_then(|r| r.proxy.as_ref()) else { return Vec::new() };
    let at = lock(&way.at);
    way.hops.iter().zip(at.iter()).filter_map(|(h, i)| Some(h[(*i)?].to_string())).collect()
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

fn beyond(host: Option<&str>) -> bool {
    // This machine is not reached through a proxy.
    !host.is_some_and(|h| h == "localhost" || h.ends_with(".localhost") || h.trim_matches(['[', ']']).parse::<std::net::IpAddr>().is_ok_and(|a| a.is_loopback()))
}

/// What requests to `url` are made with, and the `Proxy-Authorization` to
/// send along with it, if any.
pub(crate) fn agent(url: &Url) -> Result<(ureq::Agent, Option<String>), String> {
    let r = now();
    let r = r.as_ref().as_ref().map_err(Clone::clone)?;
    Ok(match &r.proxy {
        // (for https it is in the CONNECT that ureq sends)
        Some((_, a)) if beyond(url.host_str()) => (a.clone(), (url.scheme() == "http").then(relay).transpose()?.map(|(_, key)| basic("raccoon", &key))),
        _ => (r.direct.clone(), None),
    })
}

/// How long to wait for an answer from `host`; Tor takes its time.
pub(crate) fn patience(host: &str) -> Duration {
    let proxy = now().as_ref().as_ref().is_ok_and(|r| r.proxy.is_some());
    Duration::from_secs(if proxy && beyond(Some(host)) { 60 } else { 30 })
}

/// A plain connection to `host`, for what does not speak HTTP.
pub(crate) fn connect(host: &str, port: u16) -> Result<TcpStream, String> {
    let r = now();
    let r = r.as_ref().as_ref().map_err(Clone::clone)?;
    match r.proxy.as_ref().filter(|_| beyond(Some(host))) {
        Some((way, _)) => dial(&r.dns, way, Some((host, port)), CONNECT * 4).map(|t| t.0).map_err(|e| e.why),
        None => direct(&r.dns, host, port, CONNECT),
    }
}

fn direct(dns: &Dns, host: &str, port: u16, wait: Duration) -> Result<TcpStream, String> {
    let mut last = "host not found".to_owned();
    for a in dns.resolve(host, port).map_err(|e| e.to_string())? {
        match TcpStream::connect_timeout(&a, wait) {
            Ok(t) => return Ok(t),
            Err(e) => last = e.to_string(),
        }
    }
    Err(last)
}

// ----------------------------------------------------------------------
// Through the proxies
// ----------------------------------------------------------------------

/// Why a connection was not made.
struct Fail {
    /// Whose fault it is: the hop, or the number of hops for the site.
    hop: usize,
    /// The proxy itself is well, but does not want to do this.
    refused: bool,
    why: String,
}

/// What a proxy answered: whose fault it is that there is no connection.
enum No {
    /// The proxy does not work.
    Proxy(String),
    Refused(String),
    /// It works, but what is behind it was not reached.
    Behind(String),
}

/// Connect through one member of every hop to `to`, or only to the last
/// proxy. Members that do not work are replaced.
fn dial(dns: &Dns, way: &Way, to: Option<(&str, u16)>, wait: Duration) -> Result<(TcpStream, Url), Fail> {
    let start = Instant::now();
    let mut bad: Vec<Vec<usize>> = vec![Vec::new(); way.hops.len()];
    let mut at: Vec<usize> = way.hops.iter().zip(lock(&way.at).iter()).map(|(h, i)| i.filter(|i| !is_offline(&h[*i])).or_else(|| choose(h, &[])).unwrap_or(0)).collect();
    // With others to try, none is waited for that long.
    let first = if way.hops[0].len() > 1 { wait.min(CONNECT / 2) } else { wait.min(CONNECT) };
    for n in 1.. {
        let hops: Vec<&Url> = way.hops.iter().zip(&at).map(|(h, i)| &h[*i]).collect();
        let fail = match walk(dns, &hops, to, first, wait) {
            Ok(t) => {
                for u in &hops {
                    if !health(u.as_str()).is_some_and(|h| matches!(h.state, Some(State::Online(_)))) {
                        note(u.as_str(), State::Online(start.elapsed()));
                    }
                }
                let last = (*hops[hops.len() - 1]).clone();
                *lock(&way.at) = at.into_iter().map(Some).collect();
                return Ok((t, last));
            }
            Err(f) => f,
        };
        let Some(u) = hops.get(fail.hop) else { return Err(fail) };
        if !fail.refused {
            note(u.as_str(), State::Offline(fail.why.clone()));
        }
        bad[fail.hop].push(at[fail.hop]);
        match choose(&way.hops[fail.hop], &bad[fail.hop]) {
            Some(i) if n < TRIES && start.elapsed() < TRY_FOR => at[fail.hop] = i,
            _ => return Err(Fail { why: format!("the proxy {}: {}", name(u), fail.why), ..fail }),
        }
    }
    unreachable!()
}

/// The member of a pool to try next: the fastest that is known to work,
/// else one that nothing is known about.
fn choose(pool: &[Url], not: &[usize]) -> Option<usize> {
    let rank = |u: &Url| match health(u.as_str()).and_then(|h| h.state) {
        Some(State::Online(t)) => (0, t),
        None => (1, Duration::ZERO),
        Some(State::Offline(_)) => (2, Duration::ZERO),
    };
    (0..pool.len()).filter(|i| !not.contains(i)).min_by_key(|i| (rank(&pool[*i]), *i))
}

fn walk(dns: &Dns, hops: &[&Url], to: Option<(&str, u16)>, first: Duration, wait: Duration) -> Result<TcpStream, Fail> {
    let place = |u: &Url| (u.host_str().unwrap_or("").to_owned(), proxy_port(u));
    let (host, port) = place(hops[0]);
    let mut t = direct(dns, &host, port, first).map_err(|why| Fail { hop: 0, refused: false, why })?;
    let _ = t.set_nodelay(true);
    let _ = t.set_read_timeout(Some(wait));
    let _ = t.set_write_timeout(Some(wait));
    for (i, p) in hops.iter().enumerate() {
        let Some((host, port)) = hops.get(i + 1).map(|u| place(u)).or(to.map(|(h, p)| (h.to_owned(), p))) else { break };
        let login = login(p);
        match p.scheme() {
            "http" => http_connect(&mut t, &host, port, login),
            "socks4" => socks4(&mut t, &host, port, login),
            _ => socks5(&mut t, &host, port, login),
        }
        .map_err(|no| match no {
            No::Proxy(why) => Fail { hop: i, refused: false, why },
            No::Refused(why) => Fail { hop: i, refused: true, why },
            No::Behind(why) if i + 1 < hops.len() => Fail { hop: i + 1, refused: false, why },
            No::Behind(why) => Fail { hop: i + 1, refused: false, why: format!("{host}: {why} (says the proxy {})", name(p)) },
        })?;
    }
    let _ = t.set_read_timeout(None);
    let _ = t.set_write_timeout(None);
    Ok(t)
}

type Login = Option<(String, String)>;

fn login(p: &Url) -> Login {
    let unescape = |s: &str| url::form_urlencoded::parse(format!("x={}", s.replace('+', "%2B").replace('&', "%26")).as_bytes()).next().map_or(String::new(), |(_, v)| v.into_owned());
    (!p.username().is_empty()).then(|| (unescape(p.username()), unescape(p.password().unwrap_or(""))))
}

fn proxy_port(p: &Url) -> u16 {
    p.port().unwrap_or(if p.scheme() == "http" { 80 } else { 1080 })
}

/// host:port, to show: without the password.
fn name(p: &Url) -> String {
    format!("{}:{}", p.host_str().unwrap_or(""), proxy_port(p))
}

fn basic(user: &str, password: &str) -> String {
    format!("Basic {}", base64::engine::general_purpose::STANDARD.encode(format!("{user}:{password}")))
}

fn broken(e: io::Error) -> No {
    match e.kind() {
        io::ErrorKind::UnexpectedEof => No::Proxy("it hung up".into()),
        _ => No::Proxy(e.to_string()),
    }
}

/// While the proxy is busy connecting: silence is not its own.
fn waiting(e: io::Error) -> No {
    match e.kind() {
        io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut => No::Behind("no answer".into()),
        _ => broken(e),
    }
}

/// The head of an HTTP message, with the empty line.
fn read_head(t: &mut TcpStream, most: usize) -> io::Result<Vec<u8>> {
    // Byte by byte: what follows is not ours.
    let (mut head, mut b) = (Vec::new(), [0]);
    while !head.ends_with(b"\r\n\r\n") {
        if head.len() > most {
            return Err(io::Error::other("its answer is too long"));
        }
        t.read_exact(&mut b)?;
        head.push(b[0]);
    }
    Ok(head)
}

fn http_connect(t: &mut TcpStream, host: &str, port: u16, login: Login) -> Result<(), No> {
    let at = if host.contains(':') { format!("[{}]:{port}", host.trim_matches(['[', ']'])) } else { format!("{host}:{port}") };
    let auth = login.map_or(String::new(), |(u, p)| format!("Proxy-Authorization: {}\r\n", basic(&u, &p)));
    t.write_all(format!("CONNECT {at} HTTP/1.1\r\nHost: {at}\r\n{auth}\r\n").as_bytes()).map_err(broken)?;
    let head = read_head(t, 16_384).map_err(waiting)?;
    let line = String::from_utf8_lossy(&head).lines().next().unwrap_or("").to_owned();
    if !line.starts_with("HTTP/") {
        return Err(No::Proxy("it does not speak HTTP".into()));
    }
    let status = line.split(' ').nth(1).unwrap_or("");
    match status.as_bytes().first() {
        Some(b'2') => Ok(()),
        Some(b'5') => Err(No::Behind(line)),
        _ if status == "407" => Err(No::Proxy("wrong user name or password".into())),
        _ => Err(No::Refused(line)),
    }
}

/// SOCKS4a. The name goes to the proxy as it is.
fn socks4(t: &mut TcpStream, host: &str, port: u16, login: Login) -> Result<(), No> {
    let mut m = vec![4, 1];
    m.extend_from_slice(&port.to_be_bytes());
    let ip = host.trim_matches(['[', ']']).parse();
    match ip {
        Ok(std::net::IpAddr::V4(a)) => m.extend_from_slice(&a.octets()),
        Ok(_) => return Err(No::Refused("SOCKS4 cannot reach IPv6 addresses".into())),
        Err(_) => m.extend_from_slice(&[0, 0, 0, 1]),
    }
    m.extend(login.map_or(String::new(), |l| l.0).bytes().filter(|b| *b != 0));
    m.push(0);
    if ip.is_err() {
        m.extend_from_slice(host.as_bytes());
        m.push(0);
    }
    t.write_all(&m).map_err(broken)?;
    let mut r = [0; 8];
    t.read_exact(&mut r).map_err(waiting)?;
    match r[..2] {
        [0, 90] => Ok(()),
        [0, 91] => Err(No::Behind("not reached".into())),
        [0, 92 | 93] => Err(No::Proxy("it does not accept the user name".into())),
        _ => Err(No::Proxy("it does not speak SOCKS4".into())),
    }
}

/// RFC 1928, 1929. The name goes to the proxy as it is.
fn socks5(t: &mut TcpStream, host: &str, port: u16, login: Login) -> Result<(), No> {
    t.write_all(if login.is_some() { &[5, 2, 0, 2] } else { &[5, 1, 0] }).map_err(broken)?;
    let mut two = [0; 2];
    t.read_exact(&mut two).map_err(broken)?;
    match (two, login) {
        ([5, 0], _) => {}
        ([5, 2], Some((u, p))) if u.len() < 256 && p.len() < 256 => {
            let mut m = vec![1, u.len() as u8];
            m.extend_from_slice(u.as_bytes());
            m.push(p.len() as u8);
            m.extend_from_slice(p.as_bytes());
            t.write_all(&m).map_err(broken)?;
            t.read_exact(&mut two).map_err(broken)?;
            if two[1] != 0 {
                return Err(No::Proxy("wrong user name or password".into()));
            }
        }
        ([5, _], _) => return Err(No::Proxy("it wants a user name and password".into())),
        _ => return Err(No::Proxy("it does not speak SOCKS5".into())),
    }
    let mut m = vec![5, 1, 0];
    match host.trim_matches(['[', ']']).parse() {
        Ok(std::net::IpAddr::V4(a)) => {
            m.push(1);
            m.extend_from_slice(&a.octets());
        }
        Ok(std::net::IpAddr::V6(a)) => {
            m.push(4);
            m.extend_from_slice(&a.octets());
        }
        Err(_) => {
            m.extend_from_slice(&[3, u8::try_from(host.len()).map_err(|_| No::Refused("the name is too long".into()))?]);
            m.extend_from_slice(host.as_bytes());
        }
    }
    m.extend_from_slice(&port.to_be_bytes());
    t.write_all(&m).map_err(broken)?;
    let mut head = [0; 4];
    t.read_exact(&mut head).map_err(waiting)?;
    if head[1] != 0 {
        let why = ["", "it failed", "not allowed", "network unreachable", "host unreachable", "connection refused", "timed out", "not supported", "not supported"];
        let why = why.get(head[1] as usize).unwrap_or(&"it failed").to_string();
        return Err(if matches!(head[1], 2 | 7 | 8) { No::Refused(why) } else { No::Behind(why) });
    }
    let mut len = [0];
    let rest = match head[3] {
        1 => 4,
        4 => 16,
        _ => {
            t.read_exact(&mut len).map_err(broken)?;
            len[0] as usize
        }
    };
    t.read_exact(&mut vec![0; rest + 2]).map_err(broken)
}

// ----------------------------------------------------------------------
// The relay
// ----------------------------------------------------------------------

/// ureq (for servers without HTTP/2) knows one proxy at most, so it is given
/// one on this computer that passes everything on through [`dial`]. A
/// password keeps other programs from using it. Returns port and password.
fn relay() -> Result<(u16, String), String> {
    static R: OnceLock<Result<(u16, String), String>> = OnceLock::new();
    R.get_or_init(|| {
        let mut key = [0; 24];
        getrandom::getrandom(&mut key).map_err(|e| e.to_string())?;
        let key: String = key.iter().map(|b| format!("{b:02x}")).collect();
        let l = TcpListener::bind("127.0.0.1:0").map_err(|e| e.to_string())?;
        let port = l.local_addr().map_err(|e| e.to_string())?.port();
        let want = basic("raccoon", &key);
        let serve = move || {
            for t in l.incoming().flatten() {
                let want = want.clone();
                let _ = std::thread::Builder::new().name("raccoon-relay".into()).spawn(move || drop(pass_on(t, &want)));
            }
        };
        std::thread::Builder::new().name("raccoon-relay".into()).spawn(serve).map_err(|e| e.to_string())?;
        Ok((port, key))
    })
    .clone()
}

/// The latest failure in the relay, by host.
fn failures() -> MutexGuard<'static, HashMap<String, String>> {
    static F: OnceLock<Mutex<HashMap<String, String>>> = OnceLock::new();
    lock(F.get_or_init(Default::default))
}

/// Why the relay did not reach `host`, if it just failed to.
pub(crate) fn why(host: &str) -> Option<String> {
    failures().remove(host)
}

fn pass_on(mut client: TcpStream, want: &str) -> io::Result<()> {
    let _ = client.set_nodelay(true);
    client.set_read_timeout(Some(CONNECT))?;
    let head = read_head(&mut client, 1 << 20)?;
    client.set_read_timeout(None)?;
    // Header values may be anything.
    let mut lines = head.split(|b| *b == b'\n').map(|l| l.strip_suffix(b"\r").unwrap_or(l));
    let first = String::from_utf8_lossy(lines.next().unwrap_or(&[])).into_owned();
    let lines: Vec<&[u8]> = lines.filter(|l| !l.is_empty()).collect();
    let field = |l: &[u8]| l.iter().position(|b| *b == b':').map(|i| (String::from_utf8_lossy(&l[..i]).to_ascii_lowercase(), String::from_utf8_lossy(&l[i + 1..]).trim().to_owned()));
    let known = lines.iter().filter_map(|l| field(l)).any(|(k, v)| k == "proxy-authorization" && v.split_once(' ').zip(want.split_once(' ')).is_some_and(|(a, b)| a.1 == b.1));
    if !known {
        return client.write_all(b"HTTP/1.1 407 Proxy Authentication Required\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
    }
    let mut words = first.split(' ');
    let (method, target) = (words.next().unwrap_or(""), words.next().unwrap_or(""));
    let tunnel = method == "CONNECT";
    let bad = || io::Error::other("not a request");
    let url = Url::parse(&if tunnel { format!("https://{target}") } else { target.to_owned() }).map_err(|_| bad())?;
    let host = url.host_str().ok_or_else(bad)?;
    let port = url.port_or_known_default().ok_or_else(bad)?;
    let r = now();
    // Never directly: the settings may have changed since this was sent.
    let way = r.as_ref().as_ref().ok().and_then(|r| r.proxy.as_ref().map(|p| (&r.dns, &p.0)));
    let made = way.ok_or_else(|| "the proxy was changed".to_owned()).and_then(|(dns, way)| {
        // HTTP proxies often allow tunnels only for HTTPS, so what is not
        // encrypted is asked of the last one.
        let asks = !tunnel && way.hops[way.hops.len() - 1].iter().all(|p| p.scheme() == "http");
        dial(dns, way, (!asks).then_some((host, port)), CONNECT * 4).map(|(t, last)| (t, last, asks)).map_err(|e| e.why)
    });
    let (mut server, last, asks) = match made {
        Ok(m) => m,
        Err(e) => {
            let mut f = failures();
            if f.len() > 64 {
                f.clear();
            }
            f.insert(host.to_owned(), e);
            // An answer would look like the site's.
            return if tunnel { client.write_all(b"HTTP/1.1 502 Bad Gateway\r\nContent-Length: 0\r\nConnection: close\r\n\r\n") } else { Ok(()) };
        }
    };
    if tunnel {
        client.write_all(b"HTTP/1.1 200 OK\r\n\r\n")?;
    } else {
        let mut out = if asks {
            first.into_bytes()
        } else {
            let path = target.split_once("://").and_then(|(_, r)| r.find(['/', '?']).map(|i| &r[i..])).unwrap_or("/");
            format!("{method} {}{path} HTTP/1.1", if path.starts_with('?') { "/" } else { "" }).into_bytes()
        };
        for l in &lines {
            // One request for each connection: the next needs its own head.
            if !field(l).is_some_and(|(k, _)| matches!(k.as_str(), "proxy-authorization" | "proxy-connection" | "connection")) {
                out.extend_from_slice(b"\r\n");
                out.extend_from_slice(l);
            }
        }
        out.extend_from_slice(b"\r\nConnection: close\r\n");
        if let (true, Some((u, p))) = (asks, login(&last)) {
            out.extend_from_slice(format!("Proxy-Authorization: {}\r\n", basic(&u, &p)).as_bytes());
        }
        out.extend_from_slice(b"\r\n");
        server.write_all(&out)?;
    }
    let (mut from, mut to) = (client.try_clone()?, server.try_clone()?);
    std::thread::Builder::new().name("raccoon-relay".into()).spawn(move || {
        let _ = io::copy(&mut from, &mut to);
        // ureq is done with it.
        let _ = to.shutdown(Shutdown::Both);
    })?;
    let _ = io::copy(&mut server, &mut client);
    client.shutdown(Shutdown::Write)
}

// ----------------------------------------------------------------------
// Which proxies work
// ----------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq)]
pub enum State {
    /// And how long it took to connect through it.
    Online(Duration),
    /// And why.
    Offline(String),
}

#[derive(Debug, Clone, Default)]
pub struct Health {
    pub state: Option<State>,
    pub checking: bool,
    pub since: Option<Instant>,
}

fn all_health() -> MutexGuard<'static, HashMap<String, Health>> {
    static H: OnceLock<Mutex<HashMap<String, Health>>> = OnceLock::new();
    lock(H.get_or_init(Default::default))
}

/// What is known about the proxy with this address (as [`parse`] gives it).
pub fn health(proxy: &str) -> Option<Health> {
    all_health().get(proxy).cloned()
}

fn is_offline(p: &Url) -> bool {
    health(p.as_str()).is_some_and(|h| matches!(h.state, Some(State::Offline(_))))
}

fn note(proxy: &str, state: State) {
    let mut all = all_health();
    let h = all.entry(proxy.to_owned()).or_default();
    h.state = Some(state);
    h.since = Some(Instant::now());
}

/// Find out which of these work, `most` at a time, and call `told` after
/// each. Every proxy comes with the hops before it, as [`set`] takes them:
/// it is reached through those, or directly if there are none.
pub fn check(list: Vec<(String, String)>, most: usize, told: impl Fn() + Send + Sync + 'static) {
    let list: VecDeque<_> = {
        let mut all = all_health();
        list.into_iter().filter(|(p, _)| !std::mem::replace(&mut all.entry(p.clone()).or_default().checking, true)).collect()
    };
    let n = list.len().min(most.max(1));
    let work = Arc::new((Mutex::new(list), told));
    for _ in 0..n {
        let w = work.clone();
        let run = move || loop {
            let Some((proxy, before)) = lock(&w.0).pop_front() else { break };
            let state = try_out(&proxy, &before);
            note(&proxy, state);
            if let Some(h) = all_health().get_mut(&proxy) {
                h.checking = false;
            }
            (w.1)();
        };
        if std::thread::Builder::new().name("raccoon-proxies".into()).spawn(run).is_err() {
            break;
        }
    }
    // No thread at all: nobody will answer.
    if Arc::strong_count(&work) == 1 {
        for (p, _) in lock(&work.0).drain(..) {
            all_health().entry(p).or_default().checking = false;
        }
    }
}

fn try_out(proxy: &str, before: &str) -> State {
    let r = now();
    // (also when the present way makes no sense)
    let own;
    let dns = match r.as_ref() {
        Ok(r) => &r.dns,
        Err(_) => match Dns::new("") {
            Ok(d) => {
                own = Arc::new(d);
                &own
            }
            Err(e) => return State::Offline(e),
        },
    };
    let hops = before.split_whitespace().chain([proxy]).map(|h| h.split('|').map(|m| parse(m, None)).collect()).collect::<Result<Vec<Vec<Url>>, _>>();
    let hops = match hops {
        Ok(h) => h,
        Err(e) => return State::Offline(e),
    };
    let last = hops.len() - 1;
    let way = Way { at: Mutex::new(vec![None; hops.len()]), hops };
    let start = Instant::now();
    match dial(dns, &way, Some(CHECK_HOST), CONNECT * 2) {
        Ok(_) => State::Online(start.elapsed()),
        Err(f) if f.refused && f.hop == last => State::Online(start.elapsed()),
        Err(f) => State::Offline(f.why),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings() {
        assert!(build("", "").unwrap().proxy.is_none());
        assert_eq!(build("", "tor").unwrap().proxy.unwrap().0.hops[0][0].port(), Some(9050));
        assert!(build("", "ftp://x").is_err() && build("", "127.0.0.1").is_err() && build("nonsense", "").is_err());
        assert!(!beyond(Some("[::1]")) && !beyond(Some("127.0.0.1")) && beyond(Some("a.example")) && beyond(Some("10.0.0.1")));
        let way = build("", "socks5://127.0.0.1:9050 http://a.example:80|socks4://b.example").unwrap().proxy.unwrap().0;
        assert_eq!(way.hops.iter().map(Vec::len).collect::<Vec<_>>(), [1, 2]);
        // At the other end of a proxy, "this computer" is another one.
        assert!(build("", "socks5://a.example:1 socks5://127.0.0.1:9050").is_err());
    }

    #[test]
    fn addresses() {
        let p = |s: &str| parse(s, Some("socks5")).map(|u| u.to_string());
        assert_eq!(p("a.example:1080").unwrap(), "socks5://a.example:1080");
        assert!(p("1.2.3.4:99:me:p@ss").is_err());
        assert_eq!(p("1.2.3.4:99:me:pass").unwrap(), "socks5://me:pass@1.2.3.4:99");
        assert_eq!(p("me:pass:1.2.3.4:99").unwrap(), "socks5://me:pass@1.2.3.4:99");
        assert_eq!(p("me:p|s@1.2.3.4:99").unwrap(), "socks5://me:p%7Cs@1.2.3.4:99");
        assert_eq!(p("[2001:db8::1]:99").unwrap(), "socks5://[2001:db8::1]:99");
        assert_eq!(p("SOCKS5H://a:1/").unwrap(), "socks5://a:1");
        assert_eq!(p("http://a:80").unwrap(), "http://a/");
        for s in ["", "a", "a:b", "a:0", "a:70000", "https://a:1", "ftp://a:1", "http://a/x", "1.2.3.4", "#x:1", "a|b:1"] {
            assert!(p(s).is_err(), "{s}: {:?}", p(s));
        }
        // What was parsed is parsed to the same.
        for s in ["me:p%40:s@h:1", "http://a:80", "socks4://x:5"] {
            assert_eq!(p(&p(s).unwrap()), p(s));
        }
    }
}
