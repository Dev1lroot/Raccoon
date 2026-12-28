// SPDX-License-Identifier: AGPL-3.0-or-later
//! Host names to addresses: by the system, or encrypted, by a server of the
//! user's choice over HTTPS (DoH, RFC 8484) or TLS (DoT, RFC 7858).
//!
//! There is no way back from encrypted to plain: if the server does not
//! answer, the name is not found, and the error says so.

use std::collections::HashMap;
use std::io::{self, Read, Write};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, TcpStream, ToSocketAddrs, UdpSocket};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use url::{Host, Url};

const TIMEOUT: Duration = Duration::from_secs(6);
const MAX_CACHED: usize = 1000;
/// "No such name" is believed this long.
const FAILED: Duration = Duration::from_secs(30);

/// The servers offered by name: (key, name, address, its IP addresses).
pub const SERVERS: &[(&str, &str, &str, &[&str])] = &[
    ("cloudflare", "Cloudflare", "https://cloudflare-dns.com/dns-query", &["1.1.1.1", "1.0.0.1", "2606:4700:4700::1111"]),
    // Quad9 answers DoH only over HTTP/2, which is not spoken here yet.
    ("quad9", "Quad9", "tls://dns.quad9.net", &["9.9.9.9", "149.112.112.112", "2620:fe::fe"]),
    // The one that blocks nothing.
    ("adguard", "AdGuard", "tls://unfiltered.adguard-dns.com", &["94.140.14.140", "94.140.14.141"]),
    ("google", "Google", "https://dns.google/dns-query", &["8.8.8.8", "8.8.4.4", "2001:4860:4860::8888"]),
];

type Tls = rustls::StreamOwned<rustls::ClientConnection, TcpStream>;

enum Kind {
    Https { url: String, agent: ureq::Agent },
    /// Connections are kept for the next question.
    Tls { host: String, port: u16, idle: Mutex<Vec<Tls>> },
}

struct Server {
    kind: Kind,
    /// Where it is, if that is known without asking.
    at: Vec<IpAddr>,
}

/// Finds addresses the way the settings say.
pub(crate) struct Dns {
    server: Option<Arc<Server>>,
    known: Mutex<HashMap<String, (Vec<IpAddr>, Instant)>>,
}

fn bad(s: impl Into<String>) -> io::Error {
    io::Error::other(s.into())
}

impl Dns {
    /// `setting`: "" (the system), a key of [`SERVERS`], or an address.
    pub fn new(setting: &str) -> Result<Dns, String> {
        let s = setting.trim();
        if s.is_empty() || s == "system" {
            return Ok(Dns { server: None, known: Default::default() });
        }
        let (addr, ips) = SERVERS.iter().find(|x| x.0 == s).map_or((s, &[][..]), |x| (x.2, x.3));
        let url = Url::parse(addr).map_err(|_| format!("\"{s}\" is not the address of a DNS server"))?;
        let host = url.host_str().ok_or("the DNS server has no name")?.trim_matches(['[', ']']).to_owned();
        let mut at: Vec<IpAddr> = ips.iter().filter_map(|i| i.parse().ok()).collect();
        at.extend(host.parse::<IpAddr>().ok());
        let kind = match url.scheme() {
            "https" => {
                let (ips, name) = (at.clone(), host.clone());
                let agent = ureq::AgentBuilder::new()
                    .timeout_connect(TIMEOUT)
                    .timeout(TIMEOUT)
                    .redirects(0)
                    .user_agent("raccoon")
                    .resolver(move |n: &str| places(&ips, &name, port_of(n)))
                    .tls_connector(Arc::new(crate::tls::Connector))
                    .build();
                Kind::Https { url: url.to_string(), agent }
            }
            "tls" => Kind::Tls { host, port: url.port().unwrap_or(853), idle: Default::default() },
            _ => return Err("a DNS server's address starts with https:// or tls://".into()),
        };
        Ok(Dns { server: Some(Arc::new(Server { kind, at })), known: Default::default() })
    }

    pub fn resolve(&self, host: &str, port: u16) -> io::Result<Vec<SocketAddr>> {
        let to = |l: Vec<IpAddr>| l.into_iter().map(|a| SocketAddr::new(a, port)).collect::<Vec<_>>();
        let host = host.trim_matches(['[', ']']).trim_end_matches('.').to_ascii_lowercase();
        if let Ok(ip) = host.parse::<IpAddr>() {
            return Ok(to(vec![ip]));
        }
        if host == "localhost" || host.ends_with(".localhost") {
            return Ok(to(vec![Ipv4Addr::LOCALHOST.into(), Ipv6Addr::LOCALHOST.into()]));
        }
        if host.ends_with(".onion") {
            return Err(bad("this is a Tor address: choose Tor as the proxy in the settings"));
        }
        let Some(server) = self.server.as_ref().filter(|_| !is_local(&host)) else {
            return Ok((host.as_str(), port).to_socket_addrs()?.collect());
        };
        let lock = || self.known.lock().unwrap_or_else(|e| e.into_inner());
        let known = lock().get(&host).filter(|k| k.1 > Instant::now()).map(|k| k.0.clone());
        let found = match known {
            Some(k) => k,
            None => {
                let (list, ttl) = server.ask(&host).map_err(|e| bad(format!("the DNS server chosen in the settings did not help: {e}")))?;
                let mut k = lock();
                if k.len() >= MAX_CACHED {
                    k.clear();
                }
                k.insert(host.clone(), (list.clone(), Instant::now() + ttl));
                list
            }
        };
        if found.is_empty() {
            return Err(bad(format!("there is no {host}")));
        }
        Ok(to(found))
    }
}

/// Names only the local network knows are not told to others.
fn is_local(host: &str) -> bool {
    !host.contains('.') || [".local", ".lan", ".home", ".internal", ".intranet", ".home.arpa", ".test"].iter().any(|s| host.ends_with(s))
}

fn port_of(netloc: &str) -> u16 {
    netloc.rsplit_once(':').and_then(|(_, p)| p.parse().ok()).unwrap_or(443)
}

/// Is there a way to IPv6 addresses? (Nothing is sent.)
fn has_v6() -> bool {
    UdpSocket::bind("[::]:0").and_then(|s| s.connect("[2001:4860:4860::8888]:53").and_then(|()| s.local_addr())).is_ok_and(|a| match a.ip() {
        IpAddr::V6(a) => a.segments()[0] & 0xe000 == 0x2000,
        IpAddr::V4(_) => false,
    })
}

/// The server itself; one named by the user is found by the system.
fn places(at: &[IpAddr], name: &str, port: u16) -> io::Result<Vec<SocketAddr>> {
    if at.is_empty() {
        return Ok((name, port).to_socket_addrs()?.collect());
    }
    let v6 = has_v6();
    Ok(at.iter().filter(|a| a.is_ipv4() || v6).map(|a| SocketAddr::new(*a, port)).collect())
}

impl Server {
    /// The addresses of `host` and how long they hold.
    fn ask(&self, host: &str) -> Result<(Vec<IpAddr>, Duration), String> {
        let one = |v6: bool| self.exchange(&question(host, v6)?).and_then(|a| answers(&a, v6));
        let (v4, v6) = if has_v6() {
            std::thread::scope(|s| {
                let six = s.spawn(|| one(true));
                (one(false), six.join().unwrap_or_else(|_| Err("stopped".into())))
            })
        } else {
            (one(false), Ok((Vec::new(), None)))
        };
        // One kind of address is enough.
        let (mut list, ttl) = match (v4, v6) {
            (Ok(a), Ok(b)) => (a.0.into_iter().chain(b.0).collect::<Vec<_>>(), a.1.into_iter().chain(b.1).min()),
            (Ok(a), Err(_)) | (Err(_), Ok(a)) if !a.0.is_empty() => a,
            (Err(e), _) | (_, Err(e)) => return Err(e),
        };
        list.dedup();
        Ok((list, ttl.map_or(FAILED, |t| Duration::from_secs(t.clamp(30, 3600) as u64))))
    }

    fn exchange(&self, q: &[u8]) -> Result<Vec<u8>, String> {
        match &self.kind {
            Kind::Https { url, agent } => {
                let r = agent.post(url).set("Content-Type", "application/dns-message").set("Accept", "application/dns-message").send_bytes(q).map_err(|e| e.to_string())?;
                let mut out = Vec::new();
                r.into_reader().take(65_535).read_to_end(&mut out).map_err(|e| e.to_string())?;
                Ok(out)
            }
            Kind::Tls { host, port, idle } => {
                let lock = || idle.lock().unwrap_or_else(|e| e.into_inner());
                // The server may have closed a kept one meanwhile.
                while let Some(mut c) = { let c = lock().pop(); c } {
                    if let Ok(a) = talk(&mut c, q) {
                        lock().push(c);
                        return Ok(a);
                    }
                }
                let mut c = self.connect(host, *port)?;
                let a = talk(&mut c, q).map_err(|e| e.to_string())?;
                let mut idle = lock();
                if idle.len() < 4 {
                    idle.push(c);
                }
                Ok(a)
            }
        }
    }

    fn connect(&self, host: &str, port: u16) -> Result<Tls, String> {
        let mut last = "it has no address".to_owned();
        for a in places(&self.at, host, port).map_err(|e| e.to_string())? {
            match TcpStream::connect_timeout(&a, TIMEOUT / 2) {
                Ok(t) => {
                    let _ = (t.set_nodelay(true), t.set_read_timeout(Some(TIMEOUT)), t.set_write_timeout(Some(TIMEOUT)));
                    let name = rustls::pki_types::ServerName::try_from(host.to_owned()).map_err(|e| e.to_string())?;
                    let mut cfg = (*crate::tls::config()).clone();
                    cfg.alpn_protocols = vec![b"dot".to_vec()];
                    let conn = rustls::ClientConnection::new(Arc::new(cfg), name).map_err(|e| e.to_string())?;
                    return Ok(rustls::StreamOwned::new(conn, t));
                }
                Err(e) => last = format!("{a}: {e}"),
            }
        }
        Err(last)
    }
}

/// One question and its answer over a stream, with their lengths.
fn talk(s: &mut Tls, q: &[u8]) -> io::Result<Vec<u8>> {
    let mut out = (q.len() as u16).to_be_bytes().to_vec();
    out.extend_from_slice(q);
    s.write_all(&out)?;
    s.flush()?;
    let mut len = [0; 2];
    s.read_exact(&mut len)?;
    let mut a = vec![0; u16::from_be_bytes(len) as usize];
    s.read_exact(&mut a)?;
    Ok(a)
}

/// The message that asks for the A or AAAA records of `host`, padded so that
/// its size does not tell the length of the name (RFC 8467).
fn question(host: &str, v6: bool) -> Result<Vec<u8>, String> {
    let mut m = vec![0, 0, 1, 0, 0, 1, 0, 0, 0, 0, 0, 1];
    for label in host.split('.') {
        if label.is_empty() || label.len() > 63 || host.len() > 253 {
            return Err(format!("{host} is not a host name"));
        }
        m.push(label.len() as u8);
        m.extend_from_slice(label.as_bytes());
    }
    m.extend_from_slice(&[0, 0, if v6 { 28 } else { 1 }, 0, 1]);
    // EDNS: 1232 bytes will do; padding (option 12) up to a multiple of 128.
    let pad = (128 - (m.len() + 15) % 128) % 128;
    m.extend_from_slice(&[0, 0, 41, 4, 208, 0, 0, 0, 0]);
    m.extend_from_slice(&(pad as u16 + 4).to_be_bytes());
    m.extend_from_slice(&[0, 12]);
    m.extend_from_slice(&(pad as u16).to_be_bytes());
    m.resize(m.len() + pad, 0);
    Ok(m)
}

/// The addresses in an answer and the shortest time one holds. A name that
/// does not exist has none.
fn answers(m: &[u8], v6: bool) -> Result<(Vec<IpAddr>, Option<u32>), String> {
    fn skip_name(m: &[u8], mut i: usize) -> Option<usize> {
        loop {
            match *m.get(i)? {
                0 => return Some(i + 1),
                n if n & 0xc0 == 0xc0 => return Some(i + 2),
                n if n & 0xc0 == 0 => i += 1 + n as usize,
                _ => return None,
            }
        }
    }
    let read = || -> Option<Result<(Vec<IpAddr>, Option<u32>), String>> {
        let u16_at = |i: usize| Some(u16::from_be_bytes(m.get(i..i + 2)?.try_into().ok()?));
        if m.get(2)? & 0x80 == 0 {
            return None;
        }
        match m.get(3)? & 15 {
            0 | 3 => {}
            2 => return Some(Err("it could not find out".into())),
            5 => return Some(Err("it refused".into())),
            n => return Some(Err(format!("it reported error {n}"))),
        }
        let mut i = 12;
        for _ in 0..u16_at(4)? {
            i = skip_name(m, i)? + 4;
        }
        let (mut out, mut ttl) = (Vec::new(), None);
        for _ in 0..u16_at(6)? {
            i = skip_name(m, i)?;
            let (ty, class, len) = (u16_at(i)?, u16_at(i + 2)?, u16_at(i + 8)? as usize);
            let secs = u32::from_be_bytes(m.get(i + 4..i + 8)?.try_into().ok()?);
            let data = m.get(i + 10..i + 10 + len)?;
            i += 10 + len;
            let ip = match (ty, class, v6) {
                (1, 1, false) => <[u8; 4]>::try_from(data).ok().map(IpAddr::from),
                (28, 1, true) => <[u8; 16]>::try_from(data).ok().map(IpAddr::from),
                _ => None,
            };
            if let Some(ip) = ip {
                out.push(ip);
                ttl = Some(ttl.map_or(secs, |t: u32| t.min(secs)));
            }
        }
        Some(Ok((out, ttl)))
    };
    read().unwrap_or_else(|| Err("its answer makes no sense".into()))
}

/// Split "host:port" as the HTTP library gives it.
pub(crate) fn split(netloc: &str) -> io::Result<(String, u16)> {
    let u = Url::parse(&format!("x://{netloc}")).map_err(|e| bad(e.to_string()))?;
    let host = match u.host() {
        Some(Host::Ipv6(a)) => a.to_string(),
        Some(h) => h.to_string(),
        None => return Err(bad("no host")),
    };
    Ok((host, u.port().unwrap_or(443)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn questions_are_padded() {
        let (a, b) = (question("a.example", false).unwrap(), question("a-much-longer-name.of.some.example", true).unwrap());
        assert_eq!((a.len(), b.len()), (128, 128));
        assert_eq!(&a[12..27], b"\x01a\x07example\0\0\x01\0\x01");
        assert!(question("a..b", false).is_err() && question(&"x".repeat(64), false).is_err());
        assert_eq!(question(&format!("{0}.{0}.example", "x".repeat(60)), false).unwrap().len(), 256);
    }

    #[test]
    fn answers_are_read() {
        // www.a -> CNAME a, A 1.2.3.4 (ttl 60), A 5.6.7.8 (ttl 30)
        let mut m = b"\0\0\x81\x80\0\x01\0\x03\0\0\0\0\x03www\x01a\0\0\x01\0\x01".to_vec();
        m.extend_from_slice(b"\xc0\x0c\0\x05\0\x01\0\0\0\x05\0\x02\xc0\x10");
        m.extend_from_slice(b"\xc0\x10\0\x01\0\x01\0\0\0\x3c\0\x04\x01\x02\x03\x04");
        m.extend_from_slice(b"\xc0\x10\0\x01\0\x01\0\0\0\x1e\0\x04\x05\x06\x07\x08");
        assert_eq!(answers(&m, false).unwrap(), (vec!["1.2.3.4".parse().unwrap(), "5.6.7.8".parse().unwrap()], Some(30)));
        for n in 0..m.len() {
            assert!(answers(&m[..n], false).is_err(), "cut at {n}");
        }
        assert_eq!(answers(b"\0\0\x81\x83\0\0\0\0\0\0\0\0", false).unwrap(), (vec![], None));
        assert!(answers(b"\0\0\x81\x82\0\0\0\0\0\0\0\0", false).is_err());
    }

    #[test]
    fn some_names_stay_here() {
        let d = Dns::new("https://127.0.0.1:1/dns-query").unwrap();
        assert_eq!(d.resolve("[::1]", 80).unwrap()[0].to_string(), "[::1]:80");
        assert_eq!(d.resolve("x.localhost", 80).unwrap()[0].to_string(), "127.0.0.1:80");
        assert!(d.resolve("abc.onion", 80).unwrap_err().to_string().contains("Tor"));
        assert!(d.resolve("a.example", 80).unwrap_err().to_string().contains("DNS server chosen"));
        assert!(is_local("printer") && is_local("nas.local") && !is_local("a.example"));
        assert!(Dns::new("9.9.9.9").is_err() && Dns::new("http://a.example/").is_err() && Dns::new("tls://9.9.9.9").is_ok());
        assert_eq!(split("[::1]:8080").unwrap(), ("::1".into(), 8080));
    }
}
