// SPDX-License-Identifier: AGPL-3.0-or-later
//! Content-Security-Policy: what a document lets itself load and run.
//!
//! A document's policies are made once ([`Csp`]) and noted for the threads
//! that work for it ([`enter`]); [`crate::request`] asks them about every
//! address, redirects included. Inline code, `eval` and forms ask directly.

use std::cell::RefCell;
use std::collections::HashSet;
use std::sync::{Arc, Mutex};

use base64::Engine;
use sha2::Digest;
use url::Url;

use crate::Dest;

/// What is about to be loaded or run.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Kind {
    Script,
    ScriptAttr,
    Style,
    StyleAttr,
    Image,
    Font,
    Media,
    Connect,
    Frame,
    Worker,
    Form,
    Base,
}

impl Kind {
    /// The directives that decide, the first one present alone.
    fn directives(self) -> &'static [&'static str] {
        match self {
            Kind::Script => &["script-src-elem", "script-src", "default-src"],
            Kind::ScriptAttr => &["script-src-attr", "script-src", "default-src"],
            Kind::Style => &["style-src-elem", "style-src", "default-src"],
            Kind::StyleAttr => &["style-src-attr", "style-src", "default-src"],
            Kind::Image => &["img-src", "default-src"],
            Kind::Font => &["font-src", "default-src"],
            Kind::Media => &["media-src", "default-src"],
            Kind::Connect => &["connect-src", "default-src"],
            Kind::Frame => &["frame-src", "child-src", "default-src"],
            Kind::Worker => &["worker-src", "child-src", "script-src", "default-src"],
            Kind::Form => &["form-action"],
            Kind::Base => &["base-uri"],
        }
    }

    pub(crate) fn of(dest: Dest) -> Option<Kind> {
        Some(match dest {
            Dest::Document => return None,
            Dest::Frame => Kind::Frame,
            Dest::Style => Kind::Style,
            Dest::Image => Kind::Image,
            Dest::Script => Kind::Script,
            Dest::Font => Kind::Font,
            Dest::Media => Kind::Media,
            Dest::Empty => Kind::Connect,
        })
    }
}

/// The element that wants something; what its policy may go by.
#[derive(Debug, Clone, Default)]
pub struct Element {
    pub nonce: String,
    /// The hashes in `integrity`.
    pub integrity: String,
    /// Not made by the page's own scripts ('strict-dynamic' trusts those).
    pub parser: bool,
    /// Its place in the document, 0 if unknown.
    pub node: usize,
}

/// Something a policy does not allow.
#[derive(Debug, Clone, Default)]
pub struct Violation {
    /// The directive it falls under, and the one that decided.
    pub effective: &'static str,
    pub violated: String,
    /// An address, "inline" or "eval".
    pub blocked: String,
    pub sample: String,
    pub policy: String,
    /// Only to be reported.
    pub report_only: bool,
    /// `report-uri` addresses, and the group `report-to` names.
    pub report_uri: Vec<String>,
    pub report_to: String,
}

pub type Reporter = Arc<dyn Fn(Violation) + Send + Sync>;

#[derive(Debug, Clone)]
struct Policy {
    text: String,
    directives: Vec<(String, Vec<String>)>,
    report_only: bool,
    /// From a `<meta>`: elements before it are not concerned.
    since: usize,
}

impl Policy {
    fn parse(text: &str, report_only: bool, since: usize) -> Option<Policy> {
        let mut directives: Vec<(String, Vec<String>)> = Vec::new();
        for d in text.split(';') {
            let mut words = d.split_ascii_whitespace();
            let Some(name) = words.next().map(str::to_ascii_lowercase) else { continue };
            // Of directives given twice, the first counts.
            if directives.iter().all(|(n, _)| *n != name) {
                directives.push((name, words.map(str::to_owned).collect()));
            }
        }
        (!directives.is_empty()).then(|| Policy { text: text.trim().to_owned(), directives, report_only, since })
    }

    fn get(&self, name: &str) -> Option<&[String]> {
        self.directives.iter().find(|(n, _)| n == name).map(|(_, v)| v.as_slice())
    }

    /// The directive that decides about `kind`.
    fn deciding(&self, kind: Kind) -> Option<(&'static str, &[String])> {
        kind.directives().iter().find_map(|d| Some((*d, self.get(d)?)))
    }
}

fn has(list: &[String], word: &str) -> bool {
    list.iter().any(|w| w.eq_ignore_ascii_case(word))
}

fn nonce_listed(list: &[String], nonce: &str) -> bool {
    !nonce.is_empty() && list.iter().any(|w| inner(w, "nonce-") == Some(nonce))
}

/// `'nonce-abc'` → `abc`
fn inner<'a>(word: &'a str, prefix: &str) -> Option<&'a str> {
    let w = word.strip_prefix('\'')?.strip_suffix('\'')?;
    w.get(..prefix.len()).filter(|p| p.eq_ignore_ascii_case(prefix))?;
    w.get(prefix.len()..)
}

fn is_hash(word: &str) -> bool {
    ["sha256-", "sha384-", "sha512-"].iter().any(|p| inner(word, p).is_some())
}

fn hash_listed(list: &[String], text: &str) -> bool {
    let b64 = |b: &[u8]| base64::engine::general_purpose::STANDARD_NO_PAD.encode(b);
    let same = |want: &str, have: String| want.trim_end_matches('=').replace('-', "+").replace('_', "/") == have;
    list.iter().any(|w| {
        let t = text.as_bytes();
        inner(w, "sha256-").is_some_and(|h| same(h, b64(&sha2::Sha256::digest(t))))
            || inner(w, "sha384-").is_some_and(|h| same(h, b64(&sha2::Sha384::digest(t))))
            || inner(w, "sha512-").is_some_and(|h| same(h, b64(&sha2::Sha512::digest(t))))
    })
}

/// Does a policy's scheme cover an address's? Secure versions do count.
fn scheme_covers(a: &str, b: &str) -> bool {
    a == b
        || match a {
            "http" => matches!(b, "https" | "ws" | "wss"),
            "https" => b == "wss",
            "ws" => matches!(b, "wss" | "http" | "https"),
            "wss" => b == "https",
            _ => false,
        }
}

/// Does the source expression `source` cover `url`? `own` is what 'self'
/// means; after a redirect paths are not compared, as they would tell the
/// page where it went.
pub(crate) fn covers(source: &str, url: &Url, own: &Url, redirected: bool) -> bool {
    let s = source.to_ascii_lowercase();
    let scheme = url.scheme();
    if s == "*" {
        return matches!(scheme, "http" | "https" | "ws" | "wss") || scheme == own.scheme();
    }
    if s == "'self'" {
        return url.origin() == own.origin()
            || (url.host_str().is_some()
                && url.host_str() == own.host_str()
                && scheme_covers(own.scheme(), scheme)
                && (url.port() == own.port() || (url.port().is_none() && own.port().is_none())));
    }
    if s.starts_with('\'') {
        return false;
    }
    if let Some(p) = s.strip_suffix(':').filter(|p| !p.contains(['/', '.'])) {
        return scheme_covers(p, scheme);
    }
    let (want, rest) = s.split_once("://").map_or((None, s.as_str()), |(a, b)| (Some(a), b));
    if !scheme_covers(want.unwrap_or(own.scheme()), scheme) {
        return false;
    }
    let (host, _) = rest.split_once('/').unwrap_or((rest, ""));
    // Paths mind their case.
    let path = source.split_once("://").map_or(source, |(_, r)| r);
    let path = path.find('/').map(|i| &path[i..]);
    let (host, port) = match host.rsplit_once(':') {
        Some((h, p)) if p == "*" || (!p.is_empty() && p.bytes().all(|b| b.is_ascii_digit())) => (h, Some(p)),
        _ => (host, None),
    };
    let have = url.host_str().unwrap_or("").to_ascii_lowercase();
    let host_ok = match host.strip_prefix("*.") {
        Some(base) => have.strip_suffix(base).is_some_and(|h| h.ends_with('.')),
        None => host == "*" || have == host,
    };
    let at = url.port_or_known_default();
    let port_ok = match port {
        Some("*") => true,
        // Port 80 may have been upgraded.
        Some(p) => at.is_some_and(|a| a.to_string() == p || (p == "80" && a == 443)),
        None => url.port().is_none(),
    };
    let path_ok = match path.filter(|p| *p != "/" && !redirected) {
        None => true,
        Some(p) => {
            let p = p.split(['?', '#']).next().unwrap_or(p);
            let clean = |s: &str| Url::parse("http://x/").and_then(|u| u.join(s)).map(|u| u.path().to_owned()).unwrap_or_else(|_| s.to_owned());
            let (p, u) = (clean(p), url.path());
            if p.ends_with('/') { u.starts_with(&p) } else { u == p }
        }
    };
    host_ok && port_ok && path_ok
}

/// The policies of one document.
pub struct Csp {
    policies: Vec<Policy>,
    own: Url,
    report: Reporter,
    /// Elements already complained about: styles are looked at again and again.
    told: Mutex<HashSet<(Kind, usize)>>,
}

impl std::fmt::Debug for Csp {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Csp").field("policies", &self.policies).finish()
    }
}

impl Csp {
    /// From the values of the two headers.
    pub fn new(own: &Url, enforced: &[&str], report_only: &[&str], report: Reporter) -> Csp {
        let all = |headers: &[&str], only: bool| headers.iter().flat_map(|h| h.split(',')).filter_map(|p| Policy::parse(p, only, 0)).collect::<Vec<_>>();
        let mut policies = all(enforced, false);
        policies.extend(all(report_only, true));
        Csp { policies, own: own.clone(), report, told: Default::default() }
    }

    /// For a document without an address of its own (srcdoc, blob:, data:):
    /// what holds for the one that made it.
    pub fn inherit(&self, report: Reporter) -> Csp {
        let policies = self.policies.iter().map(|p| Policy { since: 0, ..p.clone() }).collect();
        Csp { policies, own: self.own.clone(), report, told: Default::default() }
    }

    /// `<meta http-equiv=content-security-policy>`, at `node`.
    pub fn add_meta(&mut self, text: &str, node: usize) {
        for mut p in text.split(',').filter_map(|p| Policy::parse(p, false, node)) {
            p.directives.retain(|(n, _)| !matches!(n.as_str(), "report-uri" | "frame-ancestors" | "sandbox"));
            self.policies.push(p);
        }
    }

    pub fn is_empty(&self) -> bool {
        self.policies.is_empty()
    }

    /// The `sandbox` directives, each as the attribute of an `<iframe>`.
    pub fn sandboxes(&self) -> Vec<String> {
        self.policies.iter().filter(|p| !p.report_only).filter_map(|p| Some(p.get("sandbox")?.join(" "))).collect()
    }

    /// `upgrade-insecure-requests`
    pub fn upgrades(&self) -> bool {
        self.policies.iter().any(|p| !p.report_only && p.get("upgrade-insecure-requests").is_some())
    }

    /// Goes through the policies; false if one that is enforced says no.
    fn ask(&self, kind: Kind, node: usize, blocked: &str, sample: &str, allows: impl Fn(&[String]) -> bool) -> bool {
        let mut yes = true;
        for p in &self.policies {
            if node != 0 && node < p.since {
                continue;
            }
            let Some((name, list)) = p.deciding(kind) else { continue };
            if allows(list) {
                continue;
            }
            yes &= p.report_only;
            let once = matches!(blocked, "inline") && node != 0;
            if once && !self.told.lock().unwrap_or_else(|e| e.into_inner()).insert((kind, node)) {
                continue;
            }
            self.tell(p, kind.directives()[0], name, blocked, sample);
        }
        yes
    }

    fn tell(&self, p: &Policy, effective: &'static str, violated: &str, blocked: &str, sample: &str) {
        let sampled = p.get(violated).is_some_and(|l| has(l, "'report-sample'"));
        (self.report)(Violation {
            effective,
            violated: violated.to_owned(),
            blocked: blocked.to_owned(),
            sample: if sampled { sample.chars().take(40).collect() } else { String::new() },
            policy: p.text.clone(),
            report_only: p.report_only,
            report_uri: p.get("report-uri").unwrap_or_default().to_vec(),
            report_to: p.get("report-to").and_then(|v| v.first().cloned()).unwrap_or_default(),
        });
    }

    /// May `url` be used? `first` is the address before any redirect, the
    /// only one the page may learn of.
    pub fn allows_url(&self, kind: Kind, url: &Url, first: &Url, el: &Element) -> bool {
        let mut shown = first.clone();
        shown.set_fragment(None);
        let _ = shown.set_username("");
        let _ = shown.set_password(None);
        let shown = if matches!(first.scheme(), "data" | "blob") { first.scheme().to_owned() } else { shown.to_string() };
        self.ask(kind, el.node, &shown, "", |list| {
            if matches!(kind, Kind::Script | Kind::Style) && nonce_listed(list, &el.nonce) {
                return true;
            }
            if kind == Kind::Script {
                let mut hashes = el.integrity.split_ascii_whitespace().map(|h| h.split('?').next().unwrap_or(h)).peekable();
                if hashes.peek().is_some() && hashes.all(|h| list.iter().any(|w| is_hash(w) && w.trim_matches('\'') == h)) {
                    return true;
                }
            }
            if matches!(kind, Kind::Script | Kind::Worker) && has(list, "'strict-dynamic'") {
                return !el.parser;
            }
            list.iter().any(|s| covers(s, url, &self.own, url != first))
        })
    }

    /// May this script, style sheet, handler or `style=` in the page be used?
    pub fn allows_inline(&self, kind: Kind, el: &Element, text: &str) -> bool {
        let attr = matches!(kind, Kind::ScriptAttr | Kind::StyleAttr);
        self.ask(kind, el.node, "inline", text, |list| {
            let strict = list.iter().any(|w| is_hash(w) || inner(w, "nonce-").is_some()) || (matches!(kind, Kind::Script | Kind::ScriptAttr) && has(list, "'strict-dynamic'"));
            (has(list, "'unsafe-inline'") && !strict) || (!attr && nonce_listed(list, &el.nonce)) || ((!attr || has(list, "'unsafe-hashes'")) && hash_listed(list, text))
        })
    }

    /// May the page turn `text` into code (`eval`, `new Function`)?
    pub fn allows_eval(&self, text: &str) -> bool {
        let mut yes = true;
        for p in self.policies.iter().filter(|p| forbids_eval(p)) {
            yes &= p.report_only;
            self.tell(p, "script-src", if p.get("script-src").is_some() { "script-src" } else { "default-src" }, "eval", text);
        }
        yes
    }

    /// May the page compile WebAssembly?
    pub fn allows_wasm(&self) -> bool {
        let mut yes = true;
        for p in self.policies.iter().filter(|p| forbids_eval(p)) {
            if p.get("script-src").or_else(|| p.get("default-src")).is_some_and(|l| has(l, "'wasm-unsafe-eval'")) {
                continue;
            }
            yes &= p.report_only;
            self.tell(p, "script-src", if p.get("script-src").is_some() { "script-src" } else { "default-src" }, "wasm-eval", "");
        }
        yes
    }

    pub fn forbids_eval(&self) -> bool {
        self.policies.iter().any(|p| !p.report_only && forbids_eval(p))
    }

    /// Some `style=` attributes may not count.
    pub fn limits_style_attributes(&self) -> bool {
        let el = Element::default();
        let quiet = Csp { policies: self.policies.clone(), own: self.own.clone(), report: Arc::new(|_| {}), told: Default::default() };
        !quiet.allows_inline(Kind::StyleAttr, &el, "")
    }
}

fn forbids_eval(p: &Policy) -> bool {
    p.get("script-src").or_else(|| p.get("default-src")).is_some_and(|l| !has(l, "'unsafe-eval'"))
}

// --- the thread's document -----------------------------------------------------

/// The policies requests of this thread are made under.
#[derive(Debug, Clone)]
pub struct Pass {
    pub csp: Arc<Csp>,
    pub el: Element,
    /// If not what the request itself says.
    pub kind: Option<Kind>,
}

thread_local! {
    static PASS: RefCell<Option<Pass>> = const { RefCell::new(None) };
}

/// Make this thread's requests under `p`. Returns what held before.
pub fn enter(p: Option<Pass>) -> Option<Pass> {
    PASS.with(|c| c.replace(p))
}

pub fn current() -> Option<Pass> {
    PASS.with(|c| c.borrow().clone())
}

/// The error for `url` if the thread's document may not load it.
pub(crate) fn check(dest: Dest, url: &Url, first: &Url) -> Result<(), String> {
    let Some(kind) = Kind::of(dest) else { return Ok(()) };
    let Some(p) = current() else { return Ok(()) };
    let kind = p.kind.unwrap_or(kind);
    if p.csp.allows_url(kind, url, first, &p.el) {
        return Ok(());
    }
    Err(format!("blocked by the page's Content-Security-Policy ({}): {}", kind.directives()[0], first.as_str().chars().take(200).collect::<String>()))
}

/// http: → https: where the document asks for it.
pub(crate) fn upgrade(dest: Dest, url: &mut Url) {
    let to = match url.scheme() {
        "http" => "https",
        "ws" => "wss",
        _ => return,
    };
    if dest != Dest::Document && !crate::is_loopback(url) && current().is_some_and(|p| p.csp.upgrades()) {
        let _ = url.set_scheme(to);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn u(s: &str) -> Url {
        Url::parse(s).unwrap()
    }

    fn csp(p: &str) -> (Csp, Arc<Mutex<Vec<Violation>>>) {
        let log = Arc::new(Mutex::new(Vec::new()));
        let l = log.clone();
        (Csp::new(&u("https://shop.example/a"), &[p], &[], Arc::new(move |v| l.lock().unwrap().push(v))), log)
    }

    #[test]
    fn sources() {
        let own = u("https://shop.example/x");
        let c = |s: &str, url: &str| covers(s, &u(url), &own, false);
        assert!(c("'self'", "https://shop.example/y") && c("'self'", "wss://shop.example/y") && !c("'self'", "http://shop.example/") && !c("'self'", "https://shop.example:8443/"));
        assert!(c("*", "http://any.where/") && !c("*", "data:,x") && !c("*", "blob:https://shop.example/1") && c("data:", "data:,x"));
        assert!(c("https:", "https://any.where/") && !c("https:", "http://any.where/") && c("http:", "https://any.where/"));
        assert!(c("*.cdn.example", "https://a.b.cdn.example/") && !c("*.cdn.example", "https://cdn.example/") && !c("cdn.example", "https://evilcdn.example/"));
        assert!(!c("cdn.example", "http://cdn.example/") && c("http://cdn.example", "https://cdn.example/"));
        assert!(c("cdn.example/js/", "https://cdn.example/js/a.js") && !c("cdn.example/js/", "https://cdn.example/css/a") && c("cdn.example/A.js", "https://cdn.example/A.js?v=1") && !c("cdn.example/A.js", "https://cdn.example/a.js"));
        assert!(covers("cdn.example/js/", &u("https://cdn.example/other"), &own, true));
        assert!(c("cdn.example:*", "https://cdn.example:99/") && !c("cdn.example:443", "https://cdn.example:99/") && c("http://localhost:80", "https://localhost/"));
        assert!(!c("'none'", "https://shop.example/"));
    }

    #[test]
    fn scripts() {
        let el = |nonce: &str, parser| Element { nonce: nonce.into(), parser, ..Element::default() };
        let other = u("https://other.example/a.js");
        let (c, log) = csp("script-src 'self' 'nonce-r4nd' 'report-sample'; report-uri /r");
        assert!(c.allows_url(Kind::Script, &u("https://shop.example/a.js"), &u("https://shop.example/a.js"), &el("", true)));
        assert!(c.allows_url(Kind::Script, &other, &other, &el("r4nd", true)));
        assert!(log.lock().unwrap().is_empty());
        assert!(!c.allows_url(Kind::Script, &other, &other, &el("", true)));
        assert!(c.allows_inline(Kind::Script, &el("r4nd", true), "x()") && !c.allows_inline(Kind::Script, &el("R4ND", true), "alert(1)"));
        assert!(!c.allows_inline(Kind::ScriptAttr, &el("r4nd", true), "x()") && !c.allows_eval("1+1") && c.forbids_eval());
        let v = log.lock().unwrap();
        assert_eq!((v.len(), v[0].effective, v[0].violated.as_str(), v[0].blocked.as_str()), (4, "script-src-elem", "script-src", "https://other.example/a.js"));
        assert_eq!((v[1].sample.as_str(), v[1].blocked.as_str(), v[1].report_uri[0].as_str()), ("alert(1)", "inline", "/r"));
        assert_eq!((v[3].blocked.as_str(), v[3].effective), ("eval", "script-src"));
        // Images have no directive here.
        assert!(c.allows_url(Kind::Image, &other, &other, &Element::default()));

        let (c, _) = csp("script-src 'strict-dynamic' 'nonce-a' https: 'unsafe-inline'");
        assert!(!c.allows_url(Kind::Script, &other, &other, &el("", true)) && c.allows_url(Kind::Script, &other, &other, &el("", false)));
        assert!(!c.allows_inline(Kind::Script, &el("", true), "x"));
    }

    #[test]
    fn inline() {
        let el = Element::default();
        let (c, _) = csp("default-src 'unsafe-inline'");
        assert!(c.allows_inline(Kind::Style, &el, "a{}") && c.allows_inline(Kind::ScriptAttr, &el, "x") && !c.limits_style_attributes());
        // sha256 of "abc"
        let (c, _) = csp("style-src 'sha256-ungWv48Bz+pBQUDeXa4iI7ADYaOWF3qctBD/YfIAFa0=' 'unsafe-inline'");
        assert!(c.allows_inline(Kind::Style, &el, "abc") && !c.allows_inline(Kind::Style, &el, "abd") && !c.allows_inline(Kind::StyleAttr, &el, "abc") && c.limits_style_attributes());
        assert!(c.allows_inline(Kind::Script, &el, "anything") && !c.forbids_eval());
    }

    #[test]
    fn several() {
        let seen = Arc::new(Mutex::new(0));
        let s = seen.clone();
        let mut c = Csp::new(&u("https://a.example/"), &["img-src 'self' b.example, img-src b.example c.example"], &["img-src 'none'"], Arc::new(move |_| *s.lock().unwrap() += 1));
        let el = Element::default();
        let ok = |c: &Csp, x: &str| c.allows_url(Kind::Image, &u(x), &u(x), &el);
        assert!(ok(&c, "https://b.example/") && *seen.lock().unwrap() == 1);
        assert!(!ok(&c, "https://c.example/") && !ok(&c, "https://a.example/"));
        c.add_meta("script-src 'none'; sandbox; report-uri /x", 9);
        assert!(c.sandboxes().is_empty());
        assert!(c.allows_inline(Kind::Script, &Element { node: 8, ..Element::default() }, "x") && !c.allows_inline(Kind::Script, &Element { node: 10, ..Element::default() }, "x"));
        assert!(!c.inherit(Arc::new(|_| {})).allows_inline(Kind::Script, &Element { node: 8, ..Element::default() }, "x"));
    }
}
