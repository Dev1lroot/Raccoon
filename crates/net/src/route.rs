// SPDX-License-Identifier: AGPL-3.0-or-later
//! The way out: which DNS server finds hosts, and the proxy (Tor, for one)
//! connections go through. With a proxy, names are looked up at its end.
//!
//! Nothing goes around a chosen server or proxy, also not if the setting
//! makes no sense: then nothing is loaded.

use std::io::{Read, Write};
use std::net::TcpStream;
use std::sync::{Arc, OnceLock, RwLock};
use std::time::Duration;

use base64::Engine;
use url::Url;

use crate::dns::{self, Dns};

const CONNECT: Duration = Duration::from_secs(15);

/// Proxies offered by name: (key, name, address).
pub const PROXIES: &[(&str, &str, &str)] = &[("tor", "Tor", "socks5://127.0.0.1:9050"), ("tor-browser", "Tor Browser", "socks5://127.0.0.1:9150")];

struct Route {
    dns: Arc<Dns>,
    direct: ureq::Agent,
    /// The proxy's address and the agent that uses it.
    proxy: Option<(Url, ureq::Agent)>,
}

fn build(dns: &str, proxy: &str) -> Result<Route, String> {
    let dns = Arc::new(Dns::new(dns)?);
    let agent = |p: Option<ureq::Proxy>| {
        let d = dns.clone();
        let b = ureq::AgentBuilder::new()
            // Tor takes its time.
            .timeout_connect(if p.is_some() { CONNECT * 4 } else { CONNECT })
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
        let wrong = || format!("\"{p}\" is not the address of a proxy (socks5://host:port or http://host:port)");
        let url = Url::parse(p).ok().filter(|u| matches!(u.scheme(), "socks5" | "http") && u.host_str().is_some()).ok_or_else(wrong)?;
        let login = login(&url).map_or(String::new(), |(u, p)| format!("{u}:{p}@"));
        let own = ureq::Proxy::new(format!("{}://{login}{}:{}", url.scheme(), url.host_str().unwrap_or(""), proxy_port(&url))).map_err(|_| wrong())?;
        Some((url, agent(Some(own))))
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

/// Use this DNS server ("": the system's; a key of [`dns::SERVERS`];
/// https://... or tls://...) and this proxy ("": none; a key of
/// [`PROXIES`]; socks5://... or http://...). Old connections are not reused.
pub fn set(dns: &str, proxy: &str) -> Result<(), String> {
    static LAST: OnceLock<RwLock<(String, String)>> = OnceLock::new();
    let mut last = LAST.get_or_init(Default::default).write().unwrap_or_else(|e| e.into_inner());
    if last.0 != dns || last.1 != proxy {
        *last = (dns.to_owned(), proxy.to_owned());
        *route().write().unwrap_or_else(|e| e.into_inner()) = Arc::new(build(dns, proxy));
        crate::h2::forget();
    }
    now().as_ref().as_ref().map(drop).map_err(Clone::clone)
}

/// Why nothing can be loaded, if the settings make no sense.
pub fn error() -> Option<String> {
    now().as_ref().as_ref().err().cloned()
}

fn beyond(host: Option<&str>) -> bool {
    // This machine is not reached through a proxy.
    !host.is_some_and(|h| h == "localhost" || h.ends_with(".localhost") || h.trim_matches(['[', ']']).parse::<std::net::IpAddr>().is_ok_and(|a| a.is_loopback()))
}

/// What requests to `url` are made with.
pub(crate) fn agent(url: &Url) -> Result<ureq::Agent, String> {
    let r = now();
    let r = r.as_ref().as_ref().map_err(Clone::clone)?;
    Ok(match &r.proxy {
        Some((_, a)) if beyond(url.host_str()) => a.clone(),
        _ => r.direct.clone(),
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
    let direct = |host: &str, port: u16| {
        let mut last = "host not found".to_owned();
        for a in r.dns.resolve(host, port).map_err(|e| e.to_string())? {
            match TcpStream::connect_timeout(&a, CONNECT) {
                Ok(t) => return Ok(t),
                Err(e) => last = e.to_string(),
            }
        }
        Err(last)
    };
    let Some((p, _)) = r.proxy.as_ref().filter(|_| beyond(Some(host))) else { return direct(host, port) };
    let mut t = direct(p.host_str().unwrap_or(""), proxy_port(p))?;
    let _ = t.set_read_timeout(Some(CONNECT * 4));
    let login = login(p);
    let done = if p.scheme() == "http" { http_connect(&mut t, host, port, login) } else { socks5(&mut t, host, port, login) };
    done.map_err(|e| format!("the proxy: {e}"))?;
    let _ = t.set_read_timeout(None);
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

fn http_connect(t: &mut TcpStream, host: &str, port: u16, login: Login) -> Result<(), String> {
    let at = if host.contains(':') { format!("[{}]:{port}", host.trim_matches(['[', ']'])) } else { format!("{host}:{port}") };
    let auth = login.map_or(String::new(), |(u, p)| format!("Proxy-Authorization: Basic {}\r\n", base64::engine::general_purpose::STANDARD.encode(format!("{u}:{p}"))));
    t.write_all(format!("CONNECT {at} HTTP/1.1\r\nHost: {at}\r\n{auth}\r\n").as_bytes()).map_err(|e| e.to_string())?;
    let (mut head, mut b) = (Vec::new(), [0]);
    while !head.ends_with(b"\r\n\r\n") {
        if head.len() > 16_384 {
            return Err("its answer is too long".into());
        }
        t.read_exact(&mut b).map_err(|e| e.to_string())?;
        head.push(b[0]);
    }
    let line = String::from_utf8_lossy(&head).lines().next().unwrap_or("").to_owned();
    if line.split(' ').nth(1).is_some_and(|s| s.starts_with('2')) { Ok(()) } else { Err(line) }
}

/// RFC 1928, 1929. The name goes to the proxy as it is.
fn socks5(t: &mut TcpStream, host: &str, port: u16, login: Login) -> Result<(), String> {
    let io = |e: std::io::Error| e.to_string();
    t.write_all(if login.is_some() { &[5, 2, 0, 2] } else { &[5, 1, 0] }).map_err(io)?;
    let mut two = [0; 2];
    t.read_exact(&mut two).map_err(io)?;
    match (two, login) {
        ([5, 0], _) => {}
        ([5, 2], Some((u, p))) if u.len() < 256 && p.len() < 256 => {
            let mut m = vec![1, u.len() as u8];
            m.extend_from_slice(u.as_bytes());
            m.push(p.len() as u8);
            m.extend_from_slice(p.as_bytes());
            t.write_all(&m).map_err(io)?;
            t.read_exact(&mut two).map_err(io)?;
            if two[1] != 0 {
                return Err("wrong user name or password".into());
            }
        }
        ([5, _], _) => return Err("it wants a user name and password".into()),
        _ => return Err("it does not speak SOCKS5".into()),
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
            m.extend_from_slice(&[3, u8::try_from(host.len()).map_err(|_| "the name is too long")?]);
            m.extend_from_slice(host.as_bytes());
        }
    }
    m.extend_from_slice(&port.to_be_bytes());
    t.write_all(&m).map_err(io)?;
    let mut head = [0; 4];
    t.read_exact(&mut head).map_err(io)?;
    if head[1] != 0 {
        let why = ["", "it failed", "not allowed", "network unreachable", "host unreachable", "connection refused", "timed out", "not supported", "not supported"];
        return Err(why.get(head[1] as usize).unwrap_or(&"it failed").to_string());
    }
    let mut len = [0];
    let rest = match head[3] {
        1 => 4,
        4 => 16,
        _ => {
            t.read_exact(&mut len).map_err(io)?;
            len[0] as usize
        }
    };
    t.read_exact(&mut vec![0; rest + 2]).map_err(io)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings() {
        assert!(build("", "").unwrap().proxy.is_none());
        assert_eq!(build("", "tor").unwrap().proxy.unwrap().0.port(), Some(9050));
        assert!(build("", "ftp://x").is_err() && build("", "127.0.0.1").is_err() && build("nonsense", "").is_err());
        assert!(!beyond(Some("[::1]")) && !beyond(Some("127.0.0.1")) && beyond(Some("a.example")) && beyond(Some("10.0.0.1")));
    }
}
