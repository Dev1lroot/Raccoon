// SPDX-License-Identifier: AGPL-3.0-or-later
//! What keeps sites apart: the same-origin policy with CORS, which cookies
//! go along with a request, and which may be stored. All of it is decided
//! here, before a page's scripts see anything of a response.

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use cookie_store::{CookieStore, RawCookie};
use url::{Host, Origin, Url};

use crate::{privacy, Dest, Request};

/// How a request may cross origins.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Mode {
    /// Allowed, but scripts get nothing of the response (images, classic
    /// scripts, media).
    #[default]
    NoCors,
    /// The other server must agree.
    Cors,
    SameOrigin,
}

/// Whether cookies are sent and stored.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Credentials {
    Omit,
    SameOrigin,
    #[default]
    Include,
}

// --- sites --------------------------------------------------------------------

/// The registrable domain of a host ("example.co.uk"), or the host itself
/// if it has none.
pub(crate) fn registrable(host: &str) -> &str {
    if host.starts_with('[') || host.parse::<std::net::Ipv4Addr>().is_ok() {
        return host;
    }
    psl::domain_str(host).unwrap_or(host)
}

fn is_public_suffix(host: &str) -> bool {
    psl::suffix_str(host).is_some_and(|s| s.eq_ignore_ascii_case(host)) && host.parse::<std::net::Ipv4Addr>().is_err()
}

/// Same scheme and registrable domain.
pub(crate) fn same_site(a: &Url, b: &Url) -> bool {
    match (a.host_str(), b.host_str()) {
        (Some(x), Some(y)) => a.scheme() == b.scheme() && registrable(x) == registrable(y),
        _ => false,
    }
}

pub fn is_loopback(url: &Url) -> bool {
    match url.host() {
        Some(Host::Ipv4(a)) => a.is_loopback(),
        Some(Host::Ipv6(a)) => a.is_loopback(),
        Some(Host::Domain(d)) => d == "localhost" || d.ends_with(".localhost"),
        None => false,
    }
}

/// Plain HTTP that would undermine a page loaded over HTTPS.
pub(crate) fn is_mixed(page: &Url, url: &Url) -> bool {
    page.scheme() == "https" && matches!(url.scheme(), "http" | "ws") && !is_loopback(url)
}

// --- frames ---------------------------------------------------------------------

thread_local! {
    /// The pages around the framed document this thread works for: its
    /// parent first, the page in the tab last. Empty outside frames.
    static EMBEDDING: std::cell::RefCell<Vec<Url>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// Say which pages surround the document this thread now works for.
pub fn set_embedding(ancestors: Vec<Url>) {
    EMBEDDING.with(|e| *e.borrow_mut() = ancestors);
}

pub fn embedding() -> Vec<Url> {
    EMBEDDING.with(|e| e.borrow().clone())
}

/// Is `url` of another site than a page around the current document?
pub fn third_party(url: &Url) -> bool {
    EMBEDDING.with(|e| e.borrow().iter().any(|a| !same_site(a, url)))
}

/// Does a `frame-ancestors` source cover `page`? `own` is the framed URL.
fn ancestor_matches(source: &str, page: &Url, own: &Url) -> bool {
    let s = source.to_ascii_lowercase();
    match s.as_str() {
        "*" => return matches!(page.scheme(), "http" | "https") || page.scheme() == own.scheme(),
        "'self'" => return page.origin() == own.origin(),
        "'none'" => return false,
        _ => {}
    }
    if let Some(scheme) = s.strip_suffix(':') {
        return page.scheme() == scheme;
    }
    let (scheme, rest) = s.split_once("://").map_or((None, s.as_str()), |(a, b)| (Some(a), b));
    let scheme_ok = match scheme {
        Some("http") => matches!(page.scheme(), "http" | "https"),
        Some(x) => page.scheme() == x,
        None => page.scheme() == own.scheme() || page.scheme() == "https",
    };
    let host = rest.split('/').next().unwrap_or("");
    let (host, port) = match host.rsplit_once(':') {
        Some((h, p)) if p == "*" || p.bytes().all(|b| b.is_ascii_digit()) => (h, Some(p)),
        _ => (host, None),
    };
    let have = page.host_str().unwrap_or("").to_ascii_lowercase();
    let host_ok = match host.strip_prefix("*.") {
        Some(base) => have.strip_suffix(base).is_some_and(|h| h.ends_with('.')),
        None => host == "*" || have == host,
    };
    let port_ok = match port {
        Some("*") => true,
        Some(p) => page.port_or_known_default().map(|v| v.to_string()).as_deref() == Some(p),
        None => page.port().is_none(),
    };
    scheme_ok && host_ok && port_ok
}

/// May `url` be shown in a frame of `ancestors`? A page that says no is
/// protected from being overlaid and clicked through (clickjacking).
pub(crate) fn may_frame(url: &Url, ancestors: &[Url], csp: &[&str], xfo: &[&str]) -> bool {
    let mut said = false;
    for policy in csp.iter().flat_map(|p| p.split(',')) {
        for d in policy.split(';') {
            let mut w = d.split_ascii_whitespace();
            if !w.next().is_some_and(|n| n.eq_ignore_ascii_case("frame-ancestors")) {
                continue;
            }
            said = true;
            let sources: Vec<&str> = w.collect();
            if !ancestors.iter().all(|a| sources.iter().any(|s| ancestor_matches(s, a, url))) {
                return false;
            }
            break;
        }
    }
    // The newer header replaces the older one.
    said || xfo.iter().flat_map(|v| v.split(',')).all(|v| match v.trim().to_ascii_lowercase().as_str() {
        "deny" => false,
        "sameorigin" => ancestors.iter().all(|a| a.origin() == url.origin()),
        _ => true,
    })
}

#[cfg(test)]
mod frame_tests {
    use super::*;

    fn u(s: &str) -> Url {
        Url::parse(s).unwrap()
    }

    #[test]
    fn who_may_frame() {
        let own = u("https://bank.example/login");
        let evil = [u("https://evil.example/")];
        let me = [u("https://bank.example/")];
        assert!(may_frame(&own, &evil, &[], &[]));
        assert!(!may_frame(&own, &evil, &[], &["DENY"]));
        assert!(!may_frame(&own, &me, &[], &["deny"]));
        assert!(!may_frame(&own, &evil, &[], &["SAMEORIGIN"]));
        assert!(may_frame(&own, &me, &[], &["SAMEORIGIN"]));
        assert!(!may_frame(&own, &evil, &["default-src 'self'; frame-ancestors 'self'"], &[]));
        assert!(may_frame(&own, &evil, &["frame-ancestors https://*.example https://evil.example"], &["DENY"]));
        assert!(may_frame(&own, &[u("https://a.b.shop.com/")], &["frame-ancestors *.shop.com"], &[]));
        assert!(!may_frame(&own, &[u("https://notshop.com/")], &["frame-ancestors *.shop.com"], &[]));
        // Every page around it counts.
        assert!(!may_frame(&own, &[me[0].clone(), evil[0].clone()], &["frame-ancestors 'self'"], &[]));
    }

    #[test]
    fn framed_sites_are_guests() {
        set_embedding(vec![u("https://shop.example/")]);
        let bank = u("https://bank.example/");
        // A framed bank asking its own server still gets no Lax cookies.
        assert_eq!(Context::of(Some(&bank), &bank, false, "GET"), Context::CrossSite);
        set_embedding(vec![u("https://www.bank.example/")]);
        assert_eq!(Context::of(Some(&bank), &bank, false, "GET"), Context::SameSite);
        set_embedding(Vec::new());
    }
}

// --- cookies --------------------------------------------------------------------

/// How a request relates to the site that caused it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Context {
    SameSite,
    /// A link followed from another site.
    Link,
    CrossSite,
}

impl Context {
    pub fn of(page: Option<&Url>, url: &Url, top_level: bool, method: &str) -> Context {
        match page {
            // Typed, or from one of the browser's own pages.
            None => Context::SameSite,
            Some(p) if p.scheme() == "about" => Context::SameSite,
            // Inside a frame, a site is at home only if every page around
            // it is of the same site.
            _ if !top_level && third_party(url) => Context::CrossSite,
            Some(p) if same_site(p, url) => Context::SameSite,
            _ if top_level && matches!(method, "GET" | "HEAD") => Context::Link,
            _ => Context::CrossSite,
        }
    }

    fn allows(self, c: &RawCookie) -> bool {
        // No attribute means Lax.
        let (strict, none) = match c.same_site() {
            Some(s) => (s.is_strict(), s.is_none()),
            None => (false, false),
        };
        match self {
            Context::SameSite => true,
            Context::Link => !strict,
            Context::CrossSite => none && c.secure().unwrap_or(false),
        }
    }
}

pub(crate) fn jar() -> std::sync::MutexGuard<'static, CookieStore> {
    static JAR: OnceLock<Mutex<CookieStore>> = OnceLock::new();
    JAR.get_or_init(|| Mutex::new(CookieStore::default())).lock().unwrap_or_else(|e| e.into_inner())
}

/// The `Cookie` header for `url`.
pub(crate) fn cookie_header(jar: &CookieStore, url: &Url, http_only: bool, ctx: Context) -> String {
    jar.matches(url)
        .into_iter()
        .filter(|c| (http_only || !c.http_only().unwrap_or(false)) && ctx.allows(c))
        .map(|c| format!("{}={}", c.name(), c.value()))
        .collect::<Vec<_>>()
        .join("; ")
}

/// Store a cookie that `url` set, unless a rule forbids it.
pub(crate) fn store_cookie(jar: &mut CookieStore, text: &str, url: &Url, ctx: Context, script: bool) -> bool {
    if text.len() > 8192 {
        return false;
    }
    let Ok(mut c) = RawCookie::parse(text.to_owned()) else { return false };
    let host = url.host_str().unwrap_or("");
    let secure = c.secure().unwrap_or(false);
    let trusted = url.scheme() == "https" || is_loopback(url);
    if secure && !trusted {
        return false;
    }
    if script && c.http_only().unwrap_or(false) {
        return false;
    }
    let none = c.same_site().is_some_and(|s| s.is_none());
    if (none && !secure) || (ctx == Context::CrossSite && !none) {
        return false;
    }
    let name = c.name().to_ascii_lowercase();
    if name.starts_with("__secure-") && !secure {
        return false;
    }
    if name.starts_with("__host-") && !(secure && c.domain().is_none() && c.path() == Some("/")) {
        return false;
    }
    // A cookie for all of "co.uk" would reach every site there.
    if let Some(d) = c.domain().map(|d| d.trim_start_matches('.').to_ascii_lowercase()) {
        if is_public_suffix(&d) {
            if d != host {
                return false;
            }
            c.unset_domain();
        }
    }
    let site = registrable(host);
    let hides = |old: &cookie_store::Cookie| {
        old.name() == c.name()
            && ((script && old.http_only().unwrap_or(false) && old.matches(url))
                // Plain HTTP may not replace what HTTPS set.
                || (!trusted && old.secure().unwrap_or(false) && old.domain.as_cow().is_some_and(|d| registrable(&d) == site)))
    };
    if jar.iter_unexpired().any(hides) {
        return false;
    }
    let done = jar.insert_raw(&c, url).is_ok();
    if done {
        if let Some(f) = CHANGED.get() {
            f();
        }
    }
    done
}

static CHANGED: OnceLock<fn()> = OnceLock::new();

/// `f` is called whenever a cookie is set (with the jar locked).
pub fn on_cookies_changed(f: fn()) {
    let _ = CHANGED.set(f);
}

/// Cookies that outlive the session, as JSON.
pub fn save_cookies() -> String {
    let mut out = Vec::new();
    let _ = cookie_store::serde::json::save(&jar(), &mut out);
    String::from_utf8(out).unwrap_or_default()
}

/// Replaces the cookies with saved ones.
pub fn load_cookies(json: &str) {
    match cookie_store::serde::json::load(json.as_bytes()) {
        Ok(j) => *jar() = j,
        Err(e) => eprintln!("raccoon: cannot read saved cookies: {e}"),
    }
}

pub fn clear_cookies() {
    jar().clear();
}

// --- CORS -------------------------------------------------------------------------

/// Methods and headers any page could send without scripts.
fn simple_method(m: &str) -> bool {
    matches!(m, "GET" | "HEAD" | "POST")
}

fn simple_header(name: &str, value: &str) -> bool {
    if value.len() > 128 {
        return false;
    }
    let odd = |b: u8| (b < 0x20 && b != b'\t') || b == 0x7f || b"\"():<>?@[\\]{}".contains(&b);
    match name.to_ascii_lowercase().as_str() {
        "accept" => !value.bytes().any(odd),
        "accept-language" | "content-language" => value.bytes().all(|b| b.is_ascii_alphanumeric() || b" *,-.;=".contains(&b)),
        "content-type" => {
            let essence = value.split(';').next().unwrap_or("").trim().to_ascii_lowercase();
            !value.bytes().any(odd) && matches!(essence.as_str(), "application/x-www-form-urlencoded" | "multipart/form-data" | "text/plain")
        }
        "range" => value.strip_prefix("bytes=").and_then(|v| v.split_once('-')).is_some_and(|(a, b)| {
            !a.is_empty() && a.bytes().chain(b.bytes()).all(|c| c.is_ascii_digit())
        }),
        _ => false,
    }
}

pub(crate) fn is_simple(name: &str, value: &str) -> bool {
    simple_header(name, value)
}

/// Does the server let `origin` read this response?
pub(crate) fn allows_origin(resp: &ureq::Response, origin: &str, credentials: bool) -> Result<(), String> {
    let v = resp.all("access-control-allow-origin");
    let ok = match v.as_slice() {
        [o] if o.trim() == "*" => !credentials,
        [o] => o.trim() == origin && (!credentials || resp.header("access-control-allow-credentials").map(str::trim) == Some("true")),
        _ => false,
    };
    if ok { Ok(()) } else { Err(format!("blocked by CORS: {} does not allow {origin}", resp.get_url())) }
}

fn names(resp: &ureq::Response, header: &str) -> Vec<String> {
    resp.all(header).iter().flat_map(|v| v.split(',')).map(|v| v.trim().to_ascii_lowercase()).filter(|v| !v.is_empty()).collect()
}

/// Ask the server whether the real request may be sent, if any page could
/// not have sent it anyway.
pub(crate) fn preflight(agent: &ureq::Agent, url: &Url, method: &str, headers: &[(String, String)], origin: &str, credentials: bool) -> Result<(), String> {
    static CACHE: OnceLock<Mutex<HashMap<String, Instant>>> = OnceLock::new();
    let mut unusual: Vec<String> = headers.iter().filter(|(k, v)| !simple_header(k, v)).map(|(k, _)| k.to_ascii_lowercase()).collect();
    unusual.sort();
    unusual.dedup();
    if simple_method(method) && unusual.is_empty() {
        return Ok(());
    }
    let key = format!("{origin} {credentials} {method} {} {url}", unusual.join(","));
    let cache = || CACHE.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner());
    if cache().get(&key).is_some_and(|t| *t > Instant::now()) {
        return Ok(());
    }
    let mut req = agent
        .request("OPTIONS", url.as_str())
        .set("User-Agent", privacy::user_agent())
        .set("Accept", "*/*")
        .set("Accept-Language", privacy::accept_language())
        .set("Origin", origin)
        .set("Sec-Fetch-Dest", "empty")
        .set("Sec-Fetch-Mode", "cors")
        .set("Access-Control-Request-Method", method);
    if !unusual.is_empty() {
        req = req.set("Access-Control-Request-Headers", &unusual.join(","));
    }
    let resp = match req.call() {
        Ok(r) | Err(ureq::Error::Status(_, r)) => r,
        Err(e) => return Err(e.to_string()),
    };
    allows_origin(&resp, origin, credentials)?;
    if !(200..300).contains(&resp.status()) {
        return Err(format!("blocked by CORS: the preflight request got status {}", resp.status()));
    }
    let methods = resp.all("access-control-allow-methods").iter().flat_map(|v| v.split(',')).map(|v| v.trim().to_owned()).collect::<Vec<_>>();
    let any = |l: &[String]| !credentials && l.iter().any(|v| v == "*");
    if !simple_method(method) && !any(&methods) && !methods.iter().any(|m| m == method) {
        return Err(format!("blocked by CORS: method {method} is not allowed"));
    }
    let allowed = names(&resp, "access-control-allow-headers");
    for h in &unusual {
        // A wildcard does not cover Authorization.
        if !allowed.contains(h) && !(any(&allowed) && h != "authorization") {
            return Err(format!("blocked by CORS: header {h} is not allowed"));
        }
    }
    let age = resp.header("access-control-max-age").and_then(|v| v.trim().parse::<u64>().ok()).unwrap_or(5).min(7200);
    let mut c = cache();
    if c.len() > 500 {
        c.clear();
    }
    c.insert(key, Instant::now() + Duration::from_secs(age));
    Ok(())
}

/// The response headers scripts may read.
pub(crate) fn visible_headers(resp: &ureq::Response, cors: bool, credentials: bool) -> Vec<(String, String)> {
    let exposed = names(resp, "access-control-expose-headers");
    let all = !credentials && exposed.iter().any(|v| v == "*");
    let mut out: Vec<(String, String)> = Vec::new();
    for n in resp.headers_names() {
        let n = n.to_ascii_lowercase();
        let safe = matches!(n.as_str(), "cache-control" | "content-language" | "content-length" | "content-type" | "expires" | "last-modified" | "pragma");
        if n == "set-cookie" || n == "set-cookie2" || (cors && !safe && !all && !exposed.contains(&n)) || out.iter().any(|(k, _)| *k == n) {
            continue;
        }
        out.push((n.clone(), resp.all(&n).join(", ")));
    }
    out
}

// --- one request -------------------------------------------------------------------

/// Where a request stands with the origin that made it, over its redirects.
pub(crate) struct Gate {
    origin: Option<Origin>,
    mode: Mode,
    credentials: Credentials,
    dest: Dest,
    page: Option<Url>,
    /// Some hop was at another origin.
    pub crossed: bool,
    /// Redirected on by another origin: the page's is no longer named.
    hidden: bool,
}

impl Gate {
    pub fn new(r: &Request) -> Gate {
        let page = r.referrer.clone().filter(|_| !r.dest.navigates());
        Gate { origin: page.as_ref().map(Url::origin), mode: r.mode, credentials: r.credentials, dest: r.dest, page, crossed: false, hidden: false }
    }

    /// Before each hop.
    pub fn enter(&mut self, url: &Url) -> Result<(), String> {
        let (Some(o), Some(page)) = (&self.origin, &self.page) else { return Ok(()) };
        self.crossed |= *o != url.origin();
        if self.crossed && self.mode == Mode::SameOrigin {
            return Err(format!("blocked: {url} is at another origin"));
        }
        if is_mixed(page, url) && !matches!(self.dest, Dest::Image | Dest::Media) {
            return Err(format!("blocked: insecure {url} on a secure page"));
        }
        if self.crossed && self.mode == Mode::Cors && (!url.username().is_empty() || url.password().is_some()) {
            return Err("blocked by CORS: the address has a password".into());
        }
        Ok(())
    }

    pub fn redirect(&mut self, from: &Url, to: &Url) {
        if self.crossed && from.origin() != to.origin() {
            self.hidden = true;
        }
    }

    pub fn asks(&self) -> bool {
        self.crossed && self.mode == Mode::Cors
    }

    pub fn origin(&self) -> Option<String> {
        self.origin.as_ref().map(|o| if self.hidden { "null".into() } else { o.ascii_serialization() })
    }

    /// Are cookies part of this hop?
    pub fn credentials(&self) -> bool {
        match self.credentials {
            Credentials::Omit => false,
            Credentials::SameOrigin => !self.crossed,
            Credentials::Include => true,
        }
    }

    pub fn opaque(&self) -> bool {
        self.crossed && self.mode == Mode::NoCors
    }

    /// After the last hop: may the response be used for what it was wanted?
    pub fn check(&self, resp: &ureq::Response) -> Result<(), String> {
        let head = |n: &str| resp.header(n).unwrap_or("").trim().to_ascii_lowercase();
        if let (true, Some(page), Ok(url)) = (self.opaque(), &self.page, Url::parse(resp.get_url())) {
            let refused = match head("cross-origin-resource-policy").as_str() {
                "same-origin" => true,
                "same-site" => !same_site(page, &url),
                _ => false,
            };
            if refused {
                return Err(format!("blocked: {url} may not be used by other sites"));
            }
        }
        let ty = head("content-type");
        let ty = ty.split(';').next().unwrap_or("").trim();
        let strict = head("x-content-type-options").split(',').next().is_some_and(|v| v.trim() == "nosniff");
        let script = ty.ends_with("javascript") || ty.ends_with("ecmascript") || matches!(ty, "text/jscript" | "text/livescript");
        let wrong = match self.dest {
            Dest::Script => (strict && !script) || ["image/", "audio/", "video/"].iter().any(|p| ty.starts_with(p)) || ty == "text/csv",
            Dest::Style => strict && ty != "text/css",
            _ => false,
        };
        if wrong && resp.status() < 400 {
            return Err(format!("blocked: \"{ty}\" is not the right type for a {}", self.dest.name()));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{request, Credentials, Response};
    use std::io::{BufRead, BufReader, Write};
    use std::sync::Arc;

    fn url(s: &str) -> Url {
        Url::parse(s).unwrap()
    }

    /// A server that answers with `f(request line and headers, own port)`
    /// and notes what it was asked.
    fn serve(f: impl Fn(&str, u16) -> String + Send + 'static) -> (u16, Arc<Mutex<Vec<String>>>) {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        let log = Arc::new(Mutex::new(Vec::new()));
        let seen = log.clone();
        std::thread::spawn(move || {
            for s in l.incoming().flatten() {
                let mut r = BufReader::new(s);
                let (mut head, mut line) = (String::new(), String::new());
                while r.read_line(&mut line).unwrap_or(0) > 2 {
                    head += &line;
                    line.clear();
                }
                let answer = f(&head, port);
                seen.lock().unwrap().push(head);
                let (h, b) = answer.split_once("\n\n").unwrap_or((&answer, ""));
                let _ = write!(r.get_mut(), "HTTP/1.1 {}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{b}", h.trim().replace('\n', "\r\n"), b.len());
            }
        });
        (port, log)
    }

    /// A script on http://`page`/ asks for `to`.
    fn ask(page: &str, to: &str, mode: Mode, credentials: Credentials, method: &str, headers: &[(&str, &str)]) -> Result<Response, String> {
        request(&Request {
            url: url(to),
            method: method.into(),
            headers: headers.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect(),
            body: None,
            dest: Dest::Empty,
            referrer: Some(url(page)),
            mode,
            credentials,
        })
    }

    #[test]
    fn reading_other_origins_needs_consent() {
        let (p, _) = serve(|head, _| {
            let extra = match head.split_whitespace().nth(1).unwrap() {
                "/star" => "Access-Control-Allow-Origin: *",
                "/named" => "Access-Control-Allow-Origin: http://a.test\nAccess-Control-Allow-Credentials: true\nX-A: 1\nX-B: 2\nAccess-Control-Expose-Headers: x-a",
                "/other" => "Access-Control-Allow-Origin: http://b.test",
                "/twice" => "Access-Control-Allow-Origin: *\nAccess-Control-Allow-Origin: http://a.test",
                _ => "X-None: 1",
            };
            format!("200 OK\nContent-Type: text/plain\nSet-Cookie: s=1\n{extra}\n\nsecret")
        });
        let to = |path: &str| format!("http://127.0.0.1:{p}/{path}");
        let get = |path: &str, c| ask("http://a.test/", &to(path), Mode::Cors, c, "GET", &[]);
        use Credentials::*;
        assert!(get("none", SameOrigin).unwrap_err().contains("CORS"));
        assert!(get("other", SameOrigin).is_err());
        assert!(get("twice", SameOrigin).is_err());
        assert_eq!(get("star", SameOrigin).unwrap().body, b"secret");
        assert!(get("star", Include).is_err(), "* is not enough with cookies");
        let r = get("named", Include).unwrap();
        let names: Vec<_> = r.headers.iter().map(|h| h.0.as_str()).collect();
        assert!(names.contains(&"x-a") && names.contains(&"content-type"));
        assert!(!names.contains(&"x-b") && !names.contains(&"set-cookie"));
        // Same origin needs nothing; other modes.
        let r = ask(&to("page"), &to("none"), Mode::Cors, SameOrigin, "PUT", &[("X-Y", "1")]).unwrap();
        assert!(!r.opaque && r.headers.iter().any(|h| h.0 == "x-none") && !r.headers.iter().any(|h| h.0 == "set-cookie"));
        assert!(ask("http://a.test/", &to("star"), Mode::SameOrigin, SameOrigin, "GET", &[]).is_err());
        let r = ask("http://a.test/", &to("none"), Mode::NoCors, Include, "GET", &[]).unwrap();
        assert!(r.opaque && r.headers.is_empty());
        assert!(ask("http://a.test/", &to("none"), Mode::NoCors, Include, "DELETE", &[]).is_err());
        // Another port is another origin.
        assert!(ask("http://127.0.0.1:1/", &to("none"), Mode::Cors, SameOrigin, "GET", &[]).is_err());
    }

    #[test]
    fn unusual_requests_are_announced() {
        let (p, log) = serve(|head, _| match head.starts_with("OPTIONS /yes") {
            true => "204 No Content\nAccess-Control-Allow-Origin: http://a.test\nAccess-Control-Allow-Methods: PUT\nAccess-Control-Allow-Headers: X-Key".into(),
            false => "200 OK\nAccess-Control-Allow-Origin: http://a.test\n\nok".into(),
        });
        let go = |path: &str, m: &str, h: &[(&str, &str)]| ask("http://a.test/", &format!("http://127.0.0.1:{p}/{path}"), Mode::Cors, Credentials::SameOrigin, m, h);
        assert_eq!(go("yes", "PUT", &[("X-Key", "1")]).unwrap().body, b"ok");
        assert!(go("yes", "DELETE", &[]).is_err());
        assert!(go("yes", "GET", &[("X-Other", "1")]).is_err());
        assert!(go("no", "PUT", &[]).is_err());
        assert!(go("no", "POST", &[("Content-Type", "text/plain")]).is_ok());
        assert!(go("no", "POST", &[("Content-Type", "application/json")]).is_err());
        // What was refused never reached the server.
        let log = log.lock().unwrap();
        assert!(!log.iter().any(|h| h.starts_with("DELETE") || h.starts_with("PUT /no") || h.contains("application/json")));
    }

    #[test]
    fn redirects_stay_checked() {
        let (b, seen) = serve(|head, _| match head.contains("Origin: null") {
            true => "200 OK\nAccess-Control-Allow-Origin: http://a.test\n\nx".into(),
            false => "200 OK\n\nx".into(),
        });
        let (a, _) = serve(move |head, port| match head.split_whitespace().nth(1).unwrap() {
            "/out" => format!("302 Found\nAccess-Control-Allow-Origin: *\nLocation: http://127.0.0.1:{b}/"),
            "/file" => "302 Found\nLocation: file:///etc/passwd".into(),
            _ => format!("302 Found\nLocation: http://127.0.0.1:{port}/out"),
        });
        let go = |page: &str, path: &str, h: &[(&str, &str)]| ask(page, &format!("http://127.0.0.1:{a}{path}"), Mode::Cors, Credentials::SameOrigin, "GET", h);
        // A server that only trusts a.test is asked as "null".
        assert!(go("http://a.test/", "/out", &[]).is_err());
        assert!(seen.lock().unwrap()[0].contains("Origin: null"));
        // Same-origin first, then elsewhere.
        let own = format!("http://127.0.0.1:{a}/");
        assert!(go(&own, "/in", &[("Authorization", "k")]).is_err());
        assert!(seen.lock().unwrap().iter().all(|h| !h.to_lowercase().contains("authorization")));
        assert!(go(&own, "/file", &[]).unwrap_err().contains("redirect"));
    }

    #[test]
    fn sites() {
        assert_eq!(registrable("www.example.co.uk"), "example.co.uk");
        assert_eq!(registrable("alice.github.io"), "alice.github.io");
        assert_eq!(registrable("10.1.2.3"), "10.1.2.3");
        assert_eq!(registrable("localhost"), "localhost");
        assert!(same_site(&url("https://a.example.com"), &url("https://example.com")));
        assert!(!same_site(&url("http://example.com"), &url("https://example.com")));
        assert!(!same_site(&url("https://one.co.uk"), &url("https://two.co.uk")));
        assert!(is_mixed(&url("https://a.com"), &url("http://b.com")) && !is_mixed(&url("https://a.com"), &url("http://localhost:3000")));
    }

    #[test]
    fn cookies_keep_to_their_site() {
        use Context::*;
        let u = url("https://www.shop.co.uk/a");
        let mut j = CookieStore::default();
        for (c, ok) in [
            ("a=1; Domain=co.uk", false),
            ("a=1; Domain=other.co.uk", false),
            ("plain=1; Secure", true),
            ("strict=1; SameSite=Strict", true),
            ("none=1; SameSite=None; Secure", true),
            ("bad=1; SameSite=None", false),
            ("__Host-x=1; Secure; Path=/; Domain=shop.co.uk", false),
            ("__Host-x=1; Secure; Path=/", true),
            ("__Secure-y=1", false),
            ("hid=1; HttpOnly", true),
        ] {
            assert_eq!(store_cookie(&mut j, c, &u, SameSite, false), ok, "{c}");
        }
        let has = |j: &CookieStore, to: &str, ctx| {
            let mut v: Vec<_> = cookie_header(j, &url(to), true, ctx).split("; ").map(|c| c.split('=').next().unwrap().to_owned()).collect();
            v.sort();
            v.join(" ")
        };
        assert_eq!(has(&j, "https://www.shop.co.uk/", SameSite), "__Host-x hid none plain strict");
        assert_eq!(has(&j, "https://www.shop.co.uk/", Link), "__Host-x hid none plain");
        assert_eq!(has(&j, "https://www.shop.co.uk/", CrossSite), "none");
        assert_eq!(has(&j, "http://www.shop.co.uk/", SameSite), "hid strict");
        assert_eq!(has(&j, "https://other.co.uk/", SameSite), "");
        // Scripts and plain HTTP cannot replace what they may not see.
        assert!(!store_cookie(&mut j, "hid=2", &u, SameSite, true));
        assert!(!cookie_header(&j, &u, false, SameSite).contains("hid"));
        assert!(!store_cookie(&mut j, "x=2; HttpOnly", &u, SameSite, true));
        assert!(!store_cookie(&mut j, "plain=2", &url("http://www.shop.co.uk/a"), SameSite, false));
        // A request from elsewhere sets third-party cookies only if marked.
        assert!(!store_cookie(&mut j, "t=1", &u, CrossSite, false));
        assert!(store_cookie(&mut j, "t=1; SameSite=None; Secure", &u, CrossSite, false));
        let page = url("https://evil.test/");
        assert_eq!(Context::of(Some(&page), &u, true, "GET"), Link);
        assert_eq!(Context::of(Some(&page), &u, true, "POST"), CrossSite);
        assert_eq!(Context::of(Some(&page), &u, false, "GET"), CrossSite);
        assert_eq!(Context::of(None, &u, true, "GET"), SameSite);
    }
}
