// SPDX-License-Identifier: AGPL-3.0-or-later
//! TLS connections, and what is known about them: protocol, cipher and the
//! certificates the server proved itself with. Certificates are checked by
//! rustls against Mozilla's root list; there is no way around a failed
//! check. The small DER reader here only describes certificates to people.

use std::collections::HashMap;
use std::io::{self, Read, Write};
use std::net::TcpStream;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

use sha2::{Digest, Sha256};
use url::Url;

/// A certificate, as shown to the user.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Certificate {
    /// Common name, or the organisation without one.
    pub subject: String,
    pub organization: String,
    pub issuer: String,
    pub issuer_organization: String,
    /// Unix time.
    pub not_before: i64,
    pub not_after: i64,
    /// Host names it is good for.
    pub names: Vec<String>,
    pub serial: String,
    pub key: String,
    pub signature: String,
    pub sha256: String,
}

/// How a connection is protected.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Connection {
    pub protocol: &'static str,
    pub cipher: String,
    pub key_exchange: String,
    /// The site's own certificate first.
    pub chain: Vec<Certificate>,
    /// The trusted root the chain ends in.
    pub root: String,
}

fn known() -> MutexGuard<'static, HashMap<String, Arc<Connection>>> {
    static K: OnceLock<Mutex<HashMap<String, Arc<Connection>>>> = OnceLock::new();
    K.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner())
}

/// The latest connection to the host of `url`, if it was a secure one.
pub fn connection(url: &Url) -> Option<Arc<Connection>> {
    if !matches!(url.scheme(), "https" | "wss") {
        return None;
    }
    known().get(url.host_str()?.trim_matches(['[', ']'])).cloned()
}

pub(crate) fn config() -> Arc<rustls::ClientConfig> {
    static C: OnceLock<Arc<rustls::ClientConfig>> = OnceLock::new();
    C.get_or_init(|| {
        let roots = rustls::RootCertStore { roots: webpki_roots::TLS_SERVER_ROOTS.to_vec() };
        // ring is the provider ureq already links in (no second crypto library).
        #[allow(deprecated)]
        let provider = Arc::new(rustls::crypto::ring::default_provider());
        let mut cfg = rustls::ClientConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .expect("TLS versions")
            .with_root_certificates(roots)
            .with_no_client_auth();
        cfg.alpn_protocols = vec![b"http/1.1".to_vec()];
        Arc::new(cfg)
    })
    .clone()
}

/// The same, but it offers HTTP/2.
fn config_h2() -> Arc<rustls::ClientConfig> {
    static C: OnceLock<Arc<rustls::ClientConfig>> = OnceLock::new();
    C.get_or_init(|| {
        let mut cfg = (*config()).clone();
        cfg.alpn_protocols.insert(0, b"h2".to_vec());
        Arc::new(cfg)
    })
    .clone()
}

/// Start a connection that may speak HTTP/2.
pub(crate) fn handshake(host: &str, io: &mut TcpStream) -> io::Result<rustls::ClientConnection> {
    let host = host.trim_matches(['[', ']']);
    let name = rustls::pki_types::ServerName::try_from(host.to_owned()).map_err(|e| io::Error::other(e.to_string()))?;
    let mut conn = rustls::ClientConnection::new(config_h2(), name).map_err(io::Error::other)?;
    conn.complete_io(io).map_err(|e| explain(host, e))?;
    note(host, &conn);
    Ok(conn)
}

/// Is this [`explain`]'s?
pub(crate) fn is_untrusted(e: &io::Error) -> bool {
    e.to_string().starts_with("The connection to ")
}

/// Remember what the finished handshake of `conn` agreed on.
pub(crate) fn note(host: &str, conn: &rustls::ClientConnection) {
    let Some(certs) = conn.peer_certificates() else { return };
    let mut all = known();
    let leaf = certs.first().map(|c| hex(&Sha256::digest(c), ":")).unwrap_or_default();
    let protocol = match conn.protocol_version() {
        Some(rustls::ProtocolVersion::TLSv1_3) => "TLS 1.3",
        Some(rustls::ProtocolVersion::TLSv1_2) => "TLS 1.2",
        _ => "TLS",
    };
    if all.get(host).is_some_and(|c| c.protocol == protocol && c.chain.first().is_some_and(|c| c.sha256 == leaf)) {
        return;
    }
    if all.len() >= 512 {
        all.clear();
    }
    let cipher = conn.negotiated_cipher_suite().map(|c| format!("{:?}", c.suite())).unwrap_or_default();
    let key_exchange = conn.negotiated_key_exchange_group().map(|g| format!("{:?}", g.name())).unwrap_or_default();
    let chain: Vec<Certificate> = certs.iter().take(8).filter_map(|c| describe(c)).collect();
    // Servers leave the root out: it is the one that issued the last.
    let root = certs.last().and_then(|c| issuer_der(c)).filter(|i| webpki_roots::TLS_SERVER_ROOTS.iter().any(|r| r.subject.as_ref() == *i));
    let root = root.map(|i| best_name(&name(i))).or_else(|| chain.last().map(|c| c.issuer.clone())).unwrap_or_default();
    all.insert(host.to_owned(), Arc::new(Connection { protocol, cipher: cipher.replace("TLS13_", "").replace("TLS_", ""), key_exchange, chain, root }));
}

/// What went wrong with a connection, for people.
fn explain(host: &str, e: io::Error) -> io::Error {
    use rustls::CertificateError as C;
    let tls = e.get_ref().and_then(|e| e.downcast_ref::<rustls::Error>());
    let why = match tls {
        Some(rustls::Error::InvalidCertificate(c)) => match c {
            C::Expired | C::ExpiredContext { .. } => "its certificate has expired",
            C::NotValidYet | C::NotValidYetContext { .. } => "its certificate is not valid yet (is this computer's clock right?)",
            C::Revoked => "its certificate was revoked",
            C::NotValidForName | C::NotValidForNameContext { .. } => "its certificate belongs to another site",
            C::UnknownIssuer => "its certificate was not issued by an authority Raccoon trusts",
            _ => "its certificate is not valid",
        },
        _ => return e,
    };
    io::Error::new(e.kind(), format!("The connection to {host} is not safe: {why}. Someone may be pretending to be this site, so nothing was sent to it."))
}

pub(crate) struct Connector;

#[derive(Debug)]
struct TlsStream(Box<rustls::StreamOwned<rustls::ClientConnection, Box<dyn ureq::ReadWrite>>>);

impl ureq::ReadWrite for TlsStream {
    fn socket(&self) -> Option<&TcpStream> {
        self.0.get_ref().socket()
    }
}

impl Read for TlsStream {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.0.read(buf)
    }
}

impl Write for TlsStream {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.0.write(buf)
    }
    fn flush(&mut self) -> io::Result<()> {
        self.0.flush()
    }
}

impl ureq::TlsConnector for Connector {
    fn connect(&self, host: &str, mut io: Box<dyn ureq::ReadWrite>) -> Result<Box<dyn ureq::ReadWrite>, ureq::Error> {
        let host = host.trim_matches(['[', ']']);
        let name = rustls::pki_types::ServerName::try_from(host.to_owned()).map_err(|e| io::Error::other(e.to_string()))?;
        let mut conn = rustls::ClientConnection::new(config(), name).map_err(io::Error::other)?;
        conn.complete_io(&mut io).map_err(|e| explain(host, e))?;
        note(host, &conn);
        Ok(Box::new(TlsStream(Box::new(rustls::StreamOwned::new(conn, io)))))
    }
}

// ---------------------------------------------------------------------------
// DER
// ---------------------------------------------------------------------------

/// The next element: tag, contents, what follows.
fn tlv(b: &[u8]) -> Option<(u8, &[u8], &[u8])> {
    let (&tag, rest) = b.split_first()?;
    let (&l, rest) = rest.split_first()?;
    let (len, rest) = if l < 0x80 {
        (l as usize, rest)
    } else {
        let n = (l & 0x7f) as usize;
        if n == 0 || n > 4 || rest.len() < n {
            return None;
        }
        (rest[..n].iter().fold(0usize, |a, &b| a << 8 | b as usize), &rest[n..])
    };
    (rest.len() >= len).then(|| (tag, &rest[..len], &rest[len..]))
}

/// The elements in `b`, one after the other.
fn items(mut b: &[u8]) -> Vec<(u8, &[u8])> {
    let mut out = Vec::new();
    while let Some((t, c, rest)) = tlv(b) {
        out.push((t, c));
        b = rest;
    }
    out
}

/// The fields of a certificate's signed part, from the serial number on.
fn fields(der: &[u8]) -> Option<Vec<(u8, &[u8])>> {
    let (_, cert, _) = tlv(der)?;
    let (_, tbs, _) = tlv(cert)?;
    let mut f = items(tbs);
    if f.first()?.0 == 0xa0 {
        f.remove(0);
    }
    (f.len() >= 6).then_some(f)
}

fn issuer_der(der: &[u8]) -> Option<&[u8]> {
    Some(fields(der)?[2].1)
}

fn hex(b: &[u8], sep: &str) -> String {
    b.iter().map(|b| format!("{b:02X}")).collect::<Vec<_>>().join(sep)
}

fn text(tag: u8, b: &[u8]) -> String {
    let s = match tag {
        // BMPString
        0x1e => String::from_utf16_lossy(&b.chunks_exact(2).map(|c| u16::from_be_bytes([c[0], c[1]])).collect::<Vec<_>>()),
        _ => String::from_utf8_lossy(b).into_owned(),
    };
    s.chars().filter(|c| !c.is_control()).take(200).collect()
}

/// (common name, organisation) of a Name.
fn name(b: &[u8]) -> (String, String) {
    let (mut cn, mut o) = (String::new(), String::new());
    for (_, set) in items(b) {
        for (_, attr) in items(set) {
            let a = items(attr);
            if let [(6, oid), (t, v), ..] = a[..] {
                match oid {
                    [0x55, 4, 3] => cn = text(t, v),
                    [0x55, 4, 10] => o = text(t, v),
                    _ => {}
                }
            }
        }
    }
    (cn, o)
}

fn best_name((cn, o): &(String, String)) -> String {
    if cn.is_empty() { o.clone() } else { cn.clone() }
}

/// Days since 1970 of a date (proleptic Gregorian).
fn days(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (m + if m > 2 { -3 } else { 9 }) + 2) / 5 + d - 1;
    era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468
}

/// "3 Mar 2026" of a unix time.
pub fn date(t: i64) -> String {
    let z = t.div_euclid(86_400) + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let (d, m) = (doy - (153 * mp + 2) / 5 + 1, if mp < 10 { mp + 3 } else { mp - 9 });
    let y = yoe + era * 400 + (m <= 2) as i64;
    let names = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    format!("{d} {} {y}", names[(m - 1) as usize])
}

pub fn now() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}

fn time(tag: u8, b: &[u8]) -> i64 {
    let s = String::from_utf8_lossy(b);
    let n = |a: usize, b: usize| s.get(a..b).and_then(|x| x.parse::<i64>().ok()).unwrap_or(0);
    let (y, i) = if tag == 0x17 { (n(0, 2) + if n(0, 2) < 50 { 2000 } else { 1900 }, 2) } else { (n(0, 4), 4) };
    days(y, n(i, i + 2).max(1), n(i + 2, i + 4).max(1)) * 86_400 + n(i + 4, i + 6) * 3600 + n(i + 6, i + 8) * 60 + n(i + 8, i + 10)
}

fn key_name(spki: &[u8]) -> String {
    let parts = items(spki);
    let (Some((_, alg)), Some((_, bits))) = (parts.first(), parts.get(1)) else { return String::new() };
    let alg = items(alg);
    match alg.first().map(|a| a.1) {
        Some([0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 1, 1, 1]) => {
            // RSAPublicKey: the modulus, after a leading zero.
            let n = tlv(bits.get(1..).unwrap_or(&[])).map(|(_, k, _)| items(k)).and_then(|k| k.first().map(|m| m.1.iter().skip_while(|b| **b == 0).count() * 8));
            format!("RSA {} bits", n.unwrap_or(0))
        }
        Some([0x2a, 0x86, 0x48, 0xce, 0x3d, 2, 1]) => match alg.get(1).map(|a| a.1) {
            Some([0x2a, 0x86, 0x48, 0xce, 0x3d, 3, 1, 7]) => "ECDSA P-256".into(),
            Some([0x2b, 0x81, 4, 0, 0x22]) => "ECDSA P-384".into(),
            Some([0x2b, 0x81, 4, 0, 0x23]) => "ECDSA P-521".into(),
            _ => "ECDSA".into(),
        },
        Some([0x2b, 0x65, 0x70]) => "Ed25519".into(),
        _ => "unknown".into(),
    }
}

fn signature_name(alg: &[u8]) -> &'static str {
    match items(alg).first().map(|a| a.1) {
        Some([0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 1, 1, n]) => match n {
            5 => "RSA with SHA-1",
            10 => "RSA-PSS",
            11 => "RSA with SHA-256",
            12 => "RSA with SHA-384",
            13 => "RSA with SHA-512",
            _ => "RSA",
        },
        Some([0x2a, 0x86, 0x48, 0xce, 0x3d, 4, 3, n]) => match n {
            2 => "ECDSA with SHA-256",
            3 => "ECDSA with SHA-384",
            4 => "ECDSA with SHA-512",
            _ => "ECDSA",
        },
        Some([0x2b, 0x65, 0x70]) => "Ed25519",
        _ => "unknown",
    }
}

/// The subjectAltName entries.
fn alt_names(f: &[(u8, &[u8])]) -> Vec<String> {
    let Some((_, ext)) = f.iter().find(|x| x.0 == 0xa3) else { return Vec::new() };
    let Some((_, list, _)) = tlv(ext) else { return Vec::new() };
    let mut out = Vec::new();
    for (_, e) in items(list) {
        let p = items(e);
        if p.first().map(|x| x.1) != Some(&[0x55, 0x1d, 0x11]) {
            continue;
        }
        let Some((_, names, _)) = p.last().and_then(|x| tlv(x.1)) else { continue };
        for (t, v) in items(names) {
            match (t, v.len()) {
                (0x82, _) => out.push(text(0x16, v)),
                (0x87, 4) => out.push(std::net::Ipv4Addr::new(v[0], v[1], v[2], v[3]).to_string()),
                (0x87, 16) => out.push(std::net::Ipv6Addr::from(<[u8; 16]>::try_from(v).unwrap()).to_string()),
                _ => {}
            }
        }
    }
    out
}

/// Read a certificate.
pub fn describe(der: &[u8]) -> Option<Certificate> {
    let f = fields(der)?;
    let validity = items(f[3].1);
    let (issuer, subject) = (name(f[2].1), name(f[4].1));
    let [from, to] = [validity.first()?, validity.get(1)?].map(|(t, v)| time(*t, v));
    let names = alt_names(&f);
    let mut own = best_name(&subject);
    if own.is_empty() {
        own = names.first().cloned().unwrap_or_default();
    }
    Some(Certificate {
        subject: own,
        organization: subject.1,
        issuer: best_name(&issuer),
        issuer_organization: issuer.1,
        not_before: from,
        not_after: to,
        names,
        serial: hex(f[0].1, ":"),
        key: key_name(f[5].1),
        signature: signature_name(f[1].1).into(),
        sha256: hex(&Sha256::digest(der), ":"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use base64::Engine;

    #[test]
    fn dates() {
        assert_eq!((days(1970, 1, 1), days(2000, 3, 1), days(2026, 12, 25)), (0, 11_017, 20_812));
        for t in [0, 951_782_400, 1_798_156_800, 4_102_444_800] {
            let _ = date(t);
        }
        assert_eq!(date(951_782_400), "29 Feb 2000");
        assert_eq!(time(0x17, b"261225101112Z"), 20_812 * 86_400 + 10 * 3600 + 11 * 60 + 12);
        assert_eq!(time(0x18, b"20500101000000Z"), days(2050, 1, 1) * 86_400);
    }

    #[test]
    fn a_certificate() {
        let der = base64::engine::general_purpose::STANDARD.decode(include_str!("../testdata/cert.b64").replace('\n', "")).unwrap();
        let c = describe(&der).unwrap();
        assert_eq!((c.subject.as_str(), c.organization.as_str(), c.issuer.as_str()), ("shop.example", "Example Ltd", "shop.example"));
        assert_eq!(c.names, ["shop.example", "*.shop.example", "10.1.2.3"]);
        assert_eq!((c.key.as_str(), c.signature.as_str()), ("ECDSA P-256", "ECDSA with SHA-256"));
        assert_eq!((date(c.not_before), date(c.not_after)), ("1 Jan 2026".into(), "1 Jan 2027".into()));
        // Cut short anywhere, it is refused or read, never a crash.
        for n in 0..der.len() {
            let _ = describe(&der[..n]);
        }
    }
}
