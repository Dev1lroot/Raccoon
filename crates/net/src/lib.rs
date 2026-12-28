// SPDX-License-Identifier: AGPL-3.0-or-later
//! Raccoon resource loading: `http(s):`, `file:`, `data:` and `about:` URLs.
//!
//! TLS is provided by rustls (no OpenSSL), so the same code works on Linux,
//! Windows and Android.

#![forbid(unsafe_code)]

use std::io::Read;
use std::sync::OnceLock;
use std::time::Duration;

pub use isolation::{embedding, is_loopback, set_embedding, third_party, Credentials, Mode};
use isolation::{Context, Gate, Head};
pub use url::Url;

pub mod app_files;
pub mod cache;
pub mod csp;
pub mod download;
mod isolation;
pub use isolation::{clear_cookies, load_cookies, on_cookies_changed, save_cookies};
pub mod privacy;
pub mod tls;
pub mod ws;

/// The User-Agent sent right now (depends on the privacy level).
pub fn user_agent() -> &'static str {
    privacy::user_agent()
}

const MAX_BODY: u64 = 64 * 1024 * 1024;

#[derive(Debug, Clone)]
pub struct Response {
    /// Final URL after redirects.
    pub url: Url,
    pub status: u16,
    pub content_type: String,
    pub body: Vec<u8>,
    /// Every server on the way lets all sites read this (`*`), and none
    /// was told who is asking.
    pub shared: bool,
    /// From another site that was not asked: scripts may know nothing of it.
    pub opaque: bool,
    /// The headers scripts may read.
    pub headers: Vec<(String, String)>,
    /// A document whose scripts must not run.
    pub inert: bool,
    /// Not shown but being saved: the number of the download.
    pub download: Option<u64>,
}

impl Default for Response {
    fn default() -> Response {
        Response { url: Url::parse("about:blank").unwrap(), status: 200, content_type: String::new(), body: Vec::new(), shared: false, opaque: false, headers: Vec::new(), inert: false, download: None }
    }
}

impl Response {
    pub fn mime(&self) -> String {
        self.content_type.split(';').next().unwrap_or("").trim().to_ascii_lowercase()
    }

    pub fn is_html(&self) -> bool {
        let m = self.mime();
        m.is_empty() || m == "text/html" || m == "application/xhtml+xml"
    }

    pub fn is_image(&self) -> bool {
        self.mime().starts_with("image/")
    }

    /// Decode the body as text, honouring the HTTP charset, a BOM or a
    /// `<meta charset>` declaration.
    pub fn text(&self) -> String {
        decode_text(&self.body, &self.content_type)
    }
}

pub fn decode_text(body: &[u8], content_type: &str) -> String {
    if let Some((enc, bom_len)) = encoding_rs::Encoding::for_bom(body) {
        return enc.decode_without_bom_handling(&body[bom_len..]).0.into_owned();
    }
    let label = charset_param(content_type).or_else(|| sniff_meta_charset(body));
    let enc = label
        .and_then(|l| encoding_rs::Encoding::for_label(l.as_bytes()))
        .unwrap_or(encoding_rs::UTF_8);
    let (text, _, had_errors) = enc.decode(body);
    if had_errors && enc == encoding_rs::UTF_8 && label_is_none(content_type, body) {
        // Undeclared legacy pages are usually windows-1252.
        return encoding_rs::WINDOWS_1252.decode(body).0.into_owned();
    }
    text.into_owned()
}

fn label_is_none(ct: &str, body: &[u8]) -> bool {
    charset_param(ct).is_none() && sniff_meta_charset(body).is_none()
}

fn charset_param(ct: &str) -> Option<String> {
    ct.split(';').skip(1).find_map(|p| {
        let (k, v) = p.split_once('=')?;
        if k.trim().eq_ignore_ascii_case("charset") {
            Some(v.trim().trim_matches('"').to_owned())
        } else {
            None
        }
    })
}

fn sniff_meta_charset(body: &[u8]) -> Option<String> {
    let head = &body[..body.len().min(4096)];
    let s = String::from_utf8_lossy(head).to_ascii_lowercase();
    let i = s.find("charset=")?;
    let rest = &s[i + 8..];
    let rest = rest.trim_start_matches(['"', '\'']);
    let end = rest.find(|c: char| !(c.is_ascii_alphanumeric() || c == '-' || c == '_')).unwrap_or(rest.len());
    let v = &rest[..end];
    if v.is_empty() {
        None
    } else {
        Some(v.to_owned())
    }
}

/// What became of a request, for the report of what a page contacts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Seen {
    Secure,
    /// Not encrypted.
    Plain,
    /// A tracker the privacy level keeps out.
    Blocked,
}

pub type Watcher = Option<std::sync::Arc<dyn Fn(&Url, Seen) + Send + Sync>>;

thread_local! {
    static WATCHER: std::cell::RefCell<Watcher> = const { std::cell::RefCell::new(None) };
}

/// Tell `w` about every server this thread's requests go to.
pub fn watch(w: Watcher) {
    WATCHER.with(|c| *c.borrow_mut() = w);
}

pub fn watcher() -> Watcher {
    WATCHER.with(|c| c.borrow().clone())
}

pub(crate) fn saw(url: &Url, what: Seen) {
    if let Some(w) = watcher() {
        w(url, what);
    }
}

fn agent() -> &'static ureq::Agent {
    static AGENT: OnceLock<ureq::Agent> = OnceLock::new();
    AGENT.get_or_init(|| {
        ureq::AgentBuilder::new()
            .timeout_connect(Duration::from_secs(15))
            .timeout_read(Duration::from_secs(30))
            .redirects(0)
            .tls_connector(std::sync::Arc::new(tls::Connector))
            .build()
    })
}

/// Built-in pages.
pub fn about_page(name: &str) -> Option<&'static str> {
    match name {
        "blank" => Some("<!DOCTYPE html><html><head><title>about:blank</title></head><body></body></html>"),
        "home" | "newtab" | "" => Some(include_str!("../pages/home.html")),
        "test" => Some(include_str!("../pages/test.html")),
        "license" => Some(concat!(
            "<!DOCTYPE html><title>License</title><body style='font-family:sans-serif;max-width:720px;margin:40px auto'>",
            "<h1>Raccoon is free software</h1><p>Raccoon is licensed under the GNU Affero General Public License, version 3 or later. ",
            "You may use, study, share and improve it. If you run a modified version for others over a network, you must offer them the source.</p>",
            "<p><a href='https://www.gnu.org/licenses/agpl-3.0.html'>Read the full license</a></p></body>"
        )),
        _ => None,
    }
}

fn html_escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

pub fn error_page(url: &str, err: &str) -> String {
    format!(
        "<!DOCTYPE html><html><head><title>Problem loading page</title><style>\
         body{{font-family:sans-serif;background:#f6f5f9;color:#222;margin:0}}\
         main{{max-width:640px;margin:80px auto;padding:0 24px}}\
         h1{{font-size:28px}} code{{background:#ebe8f2;padding:2px 6px;border-radius:4px;word-break:break-all}}\
         p{{line-height:1.5;color:#444}}\
         @media (prefers-color-scheme: dark){{body{{background:#1c1b22;color:#fbfbfe}}p{{color:#cfcdd9}}code{{background:#2b2a33}}a{{color:#a995e6}}}}\
         </style></head><body><main>\
         <h1>Can't load this page</h1><p>Raccoon couldn't load <code>{}</code>.</p><p>{}</p>\
         <p><a href=\"about:home\">Go to the start page</a></p></main></body></html>",
        html_escape(url),
        html_escape(err)
    )
}

fn data_url(url: &Url) -> Result<Response, String> {
    let s = url.as_str();
    let rest = &s[5..];
    let comma = rest.find(',').ok_or("malformed data: URL")?;
    let meta = &rest[..comma];
    let payload = &rest[comma + 1..];
    let base64 = meta.ends_with(";base64");
    let mime = meta.trim_end_matches(";base64");
    let mime = if mime.is_empty() { "text/plain;charset=US-ASCII" } else { mime };
    let decoded = percent_decode(payload);
    let body = if base64 {
        use base64::Engine;
        let cleaned: Vec<u8> = decoded.into_iter().filter(|b| !b.is_ascii_whitespace()).collect();
        base64::engine::general_purpose::STANDARD
            .decode(&cleaned)
            .or_else(|_| base64::engine::general_purpose::STANDARD_NO_PAD.decode(&cleaned))
            .map_err(|e| e.to_string())?
    } else {
        decoded
    };
    Ok(Response { url: url.clone(), status: 200, content_type: mime.to_owned(), body, ..Response::default() })
}

fn percent_decode(s: &str) -> Vec<u8> {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 3 <= b.len() {
            if let Ok(v) = u8::from_str_radix(std::str::from_utf8(&b[i + 1..i + 3]).unwrap_or("zz"), 16) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    out
}

fn file_url(url: &Url) -> Result<Response, String> {
    let path = url.to_file_path().map_err(|_| "invalid file path".to_string())?;
    if path.is_dir() {
        let mut entries: Vec<(bool, String)> = std::fs::read_dir(&path)
            .map_err(|e| e.to_string())?
            .flatten()
            .map(|e| (e.path().is_dir(), e.file_name().to_string_lossy().into_owned()))
            .collect();
        entries.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.to_lowercase().cmp(&b.1.to_lowercase())));
        let title = html_escape(&path.to_string_lossy());
        let mut html = format!(
            "<!DOCTYPE html><html><head><meta charset=utf-8><title>Index of {title}</title><style>\
             body{{font-family:sans-serif;margin:24px}} li{{margin:3px 0}} a{{text-decoration:none}}</style></head>\
             <body><h1>Index of {title}</h1><ul><li><a href=\"..\">..</a></li>"
        );
        for (dir, name) in entries {
            let href = html_escape(&name) + if dir { "/" } else { "" };
            html.push_str(&format!("<li><a href=\"{href}\">{href}</a></li>"));
        }
        html.push_str("</ul></body></html>");
        let mut u = url.clone();
        if !u.path().ends_with('/') {
            u.set_path(&format!("{}/", u.path()));
        }
        return Ok(Response { url: u, status: 200, content_type: "text/html;charset=utf-8".into(), body: html.into_bytes(), ..Response::default() });
    }
    let body = std::fs::read(&path).map_err(|e| e.to_string())?;
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
    Ok(Response { url: url.clone(), status: 200, content_type: type_of_extension(&ext).into(), body, ..Response::default() })
}

pub fn type_of_extension(ext: &str) -> &'static str {
    match ext {
        "html" | "htm" | "xhtml" => "text/html",
        "pug" | "jade" => "text/x-pug",
        "css" => "text/css",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "svg" => "image/svg+xml",
        "bmp" => "image/bmp",
        "ico" => "image/x-icon",
        "txt" | "md" | "rs" | "toml" | "c" | "h" | "cpp" | "py" | "json" | "log" | "sh" => "text/plain",
        _ => "application/octet-stream",
    }
}

/// What a request is for; sets the Accept and Sec-Fetch-* headers like a
/// regular browser (some sites refuse requests without them).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Dest {
    Document,
    /// The document of a frame in a page.
    Frame,
    Style,
    Image,
    Script,
    /// Web fonts (@font-face).
    Font,
    /// Audio and video.
    Media,
    /// fetch()/XMLHttpRequest from a page.
    Empty,
}

impl Dest {
    /// Loads a document, rather than something for one.
    fn navigates(self) -> bool {
        matches!(self, Dest::Document | Dest::Frame)
    }
    fn accept(self) -> &'static str {
        match self {
            Dest::Document | Dest::Frame => "text/html,application/xhtml+xml,application/xml;q=0.9,*/*;q=0.8",
            Dest::Style => "text/css,*/*;q=0.1",
            Dest::Image => "image/avif,image/webp,image/png,image/svg+xml,image/*;q=0.8,*/*;q=0.5",
            Dest::Font => "application/font-woff2;q=1.0,application/font-woff;q=0.9,*/*;q=0.8",
            Dest::Script | Dest::Media | Dest::Empty => "*/*",
        }
    }
    fn name(self) -> &'static str {
        match self {
            Dest::Document => "document",
            Dest::Frame => "iframe",
            Dest::Style => "style",
            Dest::Image => "image",
            Dest::Script => "script",
            Dest::Font => "font",
            Dest::Media => "video",
            Dest::Empty => "empty",
        }
    }
}

/// Fetch a top-level document. Blocking: call from a worker thread.
pub fn fetch(url: &Url) -> Result<Response, String> {
    fetch_as(url, Dest::Document, None)
}

/// Fetch a resource of the given kind on behalf of `referrer`'s page.
pub fn fetch_as(url: &Url, dest: Dest, referrer: Option<&Url>) -> Result<Response, String> {
    request(&Request { url: url.clone(), method: "GET".into(), headers: Vec::new(), body: None, dest, referrer: referrer.cloned(), mode: if dest == Dest::Font { Mode::Cors } else { Mode::NoCors }, credentials: if dest == Dest::Font { Credentials::SameOrigin } else { Credentials::Include } })
}

/// A request issued on behalf of a page (navigations, subresources, fetch()).
#[derive(Debug, Clone)]
pub struct Request {
    pub url: Url,
    pub method: String,
    /// Extra headers set by page script (forbidden names are ignored).
    pub headers: Vec<(String, String)>,
    pub body: Option<Vec<u8>>,
    pub dest: Dest,
    /// The page the request is made for.
    pub referrer: Option<Url>,
    pub mode: Mode,
    pub credentials: Credentials,
}

const MAX_REDIRECTS: usize = 10;

/// `document.cookie` getter: cookies visible to scripts on `url`.
pub fn script_cookies(url: &Url) -> String {
    if !matches!(url.scheme(), "http" | "https") {
        return String::new();
    }
    if !privacy::allow_cookies(url, None, false) {
        return String::new();
    }
    isolation::cookie_header(&isolation::jar(), url, false, Context::of(Some(url), url, false, "GET"))
}

/// `document.cookie` setter.
pub fn set_script_cookie(url: &Url, cookie: &str) {
    if matches!(url.scheme(), "http" | "https") {
        if privacy::allow_cookies(url, None, false) {
            isolation::store_cookie(&mut isolation::jar(), cookie, url, Context::of(Some(url), url, false, "GET"), true);
        }
    }
}

fn is_forbidden_header(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    n.starts_with("sec-")
        || n.starts_with("proxy-")
        || matches!(
            n.as_str(),
            "accept-charset" | "accept-encoding" | "connection" | "content-length" | "cookie" | "cookie2" | "date" | "dnt" | "expect"
                | "host" | "keep-alive" | "origin" | "referer" | "te" | "trailer" | "transfer-encoding" | "upgrade" | "user-agent" | "via"
        )
}

/// Perform a request, following redirects and keeping cookies.
pub fn request(r: &Request) -> Result<Response, String> {
    let mut r = std::borrow::Cow::Borrowed(r);
    if matches!(r.url.scheme(), "http") {
        let mut url = r.url.clone();
        csp::upgrade(r.dest, &mut url);
        if url != r.url {
            r.to_mut().url = url;
        }
    }
    let r = &*r;
    let url = &r.url;
    csp::check(r.dest, url, url)?;
    if let Some(answer) = app_files::request(r) {
        return answer;
    }
    match url.scheme() {
        "about" => {
            let html = about_page(url.path()).ok_or_else(|| format!("unknown page about:{}", url.path()))?;
            Ok(Response { url: url.clone(), status: 200, content_type: "text/html;charset=utf-8".into(), body: html.as_bytes().to_vec(), ..Response::default() })
        }
        // Page source: the inner URL fetched like a navigation, handed back
        // as `application/x-raccoon-source` for the source viewer. Web pages
        // may not open these (as Firefox's view-source:).
        "inspect" | "view-source" => {
            if r.referrer.as_ref().map_or(false, |p| !matches!(p.scheme(), "inspect" | "view-source")) {
                return Err("pages may not open inspect: URLs".into());
            }
            let inner = Url::parse(&url.as_str()[url.scheme().len() + 1..]).map_err(|e| e.to_string())?;
            if matches!(inner.scheme(), "inspect" | "view-source" | "about") {
                return Err("nothing to inspect".into());
            }
            let mut inner_req = r.clone();
            inner_req.url = inner;
            inner_req.referrer = None;
            inner_req.dest = Dest::Document;
            let resp = request(&inner_req)?;
            if let Some(id) = resp.download {
                download::cancel(id);
                return Err("this address is a file to download, not a page".into());
            }
            let mime = resp.mime();
            Ok(Response {
                url: Url::parse(&format!("inspect:{}", resp.url)).map_err(|e| e.to_string())?,
                status: resp.status,
                content_type: format!("application/x-raccoon-source; type={}", if mime.is_empty() { "text/html" } else { &mime }),
                body: resp.body,
                ..Response::default()
            })
        }
        "data" => data_url(url),
        "blob" => blobs().get(url.as_str()).map(|(t, b)| Response { url: url.clone(), status: 200, content_type: t.clone(), body: b.to_vec(), ..Response::default() }).ok_or_else(|| "no such blob".into()),
        "file" => {
            // Pages from the network may not read local files.
            if r.referrer.as_ref().map_or(false, |p| p.scheme() != "file") {
                return Err("access to local files is not allowed from this page".into());
            }
            file_url(url)
        }
        "http" | "https" => http_request(r),
        s => Err(format!("unsupported URL scheme \"{s}\"")),
    }
}

/// Where the body of an answer comes from.
enum Answer {
    Kept(std::sync::Arc<cache::Entry>),
    New(ureq::Response),
}

impl Answer {
    fn reader(self) -> Box<dyn Read + Send + Sync> {
        match self {
            Answer::Kept(e) => Box::new(std::io::Cursor::new(e.body.to_vec())),
            Answer::New(r) => r.into_reader(),
        }
    }
}

fn http_request(r: &Request) -> Result<Response, String> {
    let dest = r.dest;
    let top_level = dest == Dest::Document;
    if privacy::should_block(&r.url, top_level) {
        saw(&r.url, Seen::Blocked);
        return Err(format!("blocked tracker {}", r.url.host_str().unwrap_or("")));
    }
    // The page the request is made for.
    let page = r.referrer.as_ref();
    let mut gate = Gate::new(r);
    let around = if dest == Dest::Frame { isolation::embedding() } else { Vec::new() };
    // Navigations (and their redirects) lose tracking parameters.
    let mut url = if top_level { privacy::clean_url(&r.url) } else { r.url.clone() };
    let mut method = r.method.to_ascii_uppercase();
    if matches!(method.as_str(), "CONNECT" | "TRACE" | "TRACK") {
        return Err(format!("method {method} is not allowed"));
    }
    let mut body = r.body.clone();
    let mut headers: Vec<(String, String)> = r.headers.iter().filter(|(k, _)| !is_forbidden_header(k)).cloned().collect();
    let mut shared = true;
    // How far from the page the request has been.
    let mut site = "none";
    for _ in 0..=MAX_REDIRECTS {
        gate.enter(&url)?;
        if around.iter().any(|a| isolation::is_mixed(a, &url)) {
            return Err(format!("blocked: insecure {url} on a secure page"));
        }
        if gate.opaque() {
            if !matches!(method.as_str(), "GET" | "HEAD" | "POST") {
                return Err(format!("method {method} needs CORS"));
            }
            headers.retain(|(k, v)| isolation::is_simple(k, v));
        }
        if let Some(p) = page.filter(|p| p.scheme() != "about") {
            let now = match () {
                _ if p.origin() == url.origin() => "same-origin",
                _ if isolation::same_site(p, &url) => "same-site",
                _ => "cross-site",
            };
            site = match (site, now) {
                ("cross-site", _) => "cross-site",
                ("same-site", "same-origin") => "same-site",
                _ => now,
            };
        }
        if privacy::should_block(&url, top_level) {
            saw(&url, Seen::Blocked);
            return Err(format!("blocked tracker {}", url.host_str().unwrap_or("")));
        }
        let origin = gate.origin().unwrap_or_else(|| page.map_or("null".into(), |p| p.origin().ascii_serialization()));
        if gate.asks() {
            isolation::preflight(agent(), &url, &method, &headers, &origin, gate.credentials())?;
        }
        let mut req = agent()
            .request(&method, url.as_str())
            .set("User-Agent", privacy::user_agent())
            .set("Accept", dest.accept())
            .set("Accept-Language", privacy::accept_language())
            .set("DNT", "1")
            .set("Sec-GPC", "1")
            .set("Sec-Fetch-Dest", dest.name())
            .set("Sec-Fetch-Mode", match (dest.navigates(), r.mode) {
                (true, _) => "navigate",
                (_, Mode::NoCors) => "no-cors",
                (_, Mode::Cors) => "cors",
                (_, Mode::SameOrigin) => "same-origin",
            })
            .set("Sec-Fetch-Site", site);
        if top_level {
            req = req.set("Sec-Fetch-User", "?1");
        }
        if dest.navigates() {
            req = req.set("Upgrade-Insecure-Requests", "1");
        }
        for (k, v) in privacy::client_hints(&url) {
            req = req.set(k, &v);
        }
        for (k, v) in &headers {
            req = req.set(k, v);
        }
        if page.is_some() && (gate.asks() || (method != "GET" && method != "HEAD")) {
            req = req.set("Origin", &origin);
        }
        let ctx = Context::of(page, &url, top_level, &method);
        let cookies_ok = gate.credentials() && privacy::allow_cookies(&url, page, top_level);
        let cookies = if cookies_ok { isolation::cookie_header(&isolation::jar(), &url, true, ctx) } else { String::new() };
        if !cookies.is_empty() {
            req = req.set("Cookie", &cookies);
        }
        if let Some(p) = page.filter(|p| matches!(p.scheme(), "http" | "https")) {
            // strict-origin-when-cross-origin
            let value = if p.origin() == url.origin() {
                let mut p = p.clone();
                p.set_fragment(None);
                let _ = p.set_username("");
                let _ = p.set_password(None);
                p.to_string()
            } else {
                format!("{}/", p.origin().ascii_serialization())
            };
            if !(p.scheme() == "https" && url.scheme() == "http") && privacy::allow_referrer(p, &url) {
                req = req.set("Referer", &value);
            }
        }
        let sent: Vec<(String, String)> = req.header_names().into_iter().map(|n| (req.header(&n).unwrap_or("").to_owned(), n)).map(|(v, n)| (n, v)).collect();
        let said = |k: &str| sent.iter().find(|(n, _)| n.eq_ignore_ascii_case(k)).map_or(String::new(), |(_, v)| v.clone());
        let slot = cache::slot(&url, page, dest, &method, body.is_some(), &headers, gate.asks(), gate.credentials());
        let how = slot.as_ref().map(|s| s.how);
        let kept = slot.as_ref().and_then(|s| s.find(said));
        let good = kept.as_ref().filter(|e| matches!(how, Some(cache::Use::Force | cache::Use::Only)) || (how == Some(cache::Use::Default) && e.fresh())).cloned();
        if good.is_none() && how == Some(cache::Use::Only) {
            return Err("not in the cache".into());
        }
        let (resp, answer) = match good {
            Some(e) => (Head { url: url.clone(), status: e.status, headers: e.headers.clone() }, Answer::Kept(e)),
            None => {
                saw(&url, if url.scheme() == "http" { Seen::Plain } else { Seen::Secure });
                for (k, v) in kept.iter().flat_map(|e| e.validators()) {
                    req = req.set(k, &v);
                }
                let result = match &body {
                    Some(b) => req.send_bytes(b),
                    // Browsers send "Content-Length: 0" on a bodiless POST/PUT;
                    // Google's servers answer 411 Length Required without it.
                    None if method != "GET" && method != "HEAD" => req.send_bytes(&[]),
                    None => req.call(),
                };
                let new = match result {
                    Ok(x) => x,
                    Err(ureq::Error::Status(_, x)) => x,
                    Err(e) => {
                        // Our own explanation of a bad certificate stands by itself.
                        let e = e.to_string();
                        return Err(e.find("The connection to ").map(|i| e[i..].to_owned()).unwrap_or(e));
                    }
                };
                let head = Head::of(&new, &url);
                // Keep cookies from every hop, including redirects.
                if cookies_ok {
                    // A link's answer comes from the site itself.
                    let ctx = if top_level { Context::SameSite } else { ctx };
                    let mut jar = isolation::jar();
                    for h in head.all("set-cookie") {
                        isolation::store_cookie(&mut jar, h, &url, ctx, false);
                    }
                }
                if !matches!(method.as_str(), "GET" | "HEAD" | "OPTIONS") && head.status < 400 {
                    cache::outdate(&url, page);
                }
                match (&slot, kept) {
                    // What is here is still good.
                    (Some(s), Some(e)) if head.status == 304 => {
                        let e = s.put(e.renewed(&head));
                        (Head { url: url.clone(), status: e.status, headers: e.headers.clone() }, Answer::Kept(e))
                    }
                    _ => (head, Answer::New(new)),
                }
            }
        };
        shared &= cookies.is_empty() && resp.header("access-control-allow-origin").map_or(false, |v| v.trim() == "*");
        if gate.asks() {
            isolation::allows_origin(&resp, &origin, gate.credentials())?;
        }
        let status = resp.status;
        if matches!(status, 301 | 302 | 303 | 307 | 308) {
            if let Some(next) = resp.header("location").and_then(|l| url.join(l).ok()) {
                if !matches!(next.scheme(), "http" | "https") {
                    return Err(format!("blocked redirect to a {}: address", next.scheme()));
                }
                if let (Some(s), Answer::New(_)) = (&slot, &answer) {
                    s.keep(&resp, said, &[]);
                }
                if (matches!(status, 301 | 302) && method == "POST") || (status == 303 && method != "GET" && method != "HEAD") {
                    method = "GET".into();
                    body = None;
                    headers.retain(|(k, _)| !k.to_ascii_lowercase().starts_with("content-"));
                }
                if next.origin() != url.origin() {
                    headers.retain(|(k, _)| !k.eq_ignore_ascii_case("authorization"));
                }
                gate.redirect(&url, &next);
                url = if top_level { privacy::clean_url(&next) } else { next };
                csp::upgrade(dest, &mut url);
                csp::check(dest, &url, &r.url)?;
                continue;
            }
        }
        gate.check(&resp)?;
        if dest == Dest::Frame && !isolation::may_frame(&url, &around, &resp.all("content-security-policy"), &resp.all("x-frame-options")) {
            return Err(format!("{} does not allow other pages to show it in a frame.", url.host_str().unwrap_or("This site")));
        }
        let ct = resp.header("content-type").unwrap_or("").to_owned();
        if top_level && (200..300).contains(&status) {
            if let Some(name) = download::name_if_wanted(&url, &ct, resp.header("content-disposition")) {
                // The length of a compressed body is not that of the file.
                let total = resp.header("content-length").filter(|_| resp.header("content-encoding").is_none()).and_then(|n| n.trim().parse().ok());
                let id = download::save(&url, &name, total, answer.reader())?;
                return Ok(Response { url, status, content_type: ct, download: Some(id), ..Response::default() });
            }
            // Played from its address, in parts: not loaded here as a whole.
            if ct.starts_with("video/") || ct.starts_with("audio/") {
                return Ok(Response { url, status, content_type: ct, ..Response::default() });
            }
        }
        let headers = if gate.opaque() { Vec::new() } else { isolation::visible_headers(&resp, gate.crossed, gate.credentials()) };
        let data = match answer {
            Answer::Kept(e) => e.body.to_vec(),
            Answer::New(new) => {
                let mut data = Vec::new();
                new.into_reader().take(MAX_BODY).read_to_end(&mut data).map_err(|e| e.to_string())?;
                if let Some(s) = &slot {
                    s.keep(&resp, said, &data);
                }
                data
            }
        };
        return Ok(Response { url, status, content_type: ct, body: data, shared, opaque: gate.opaque(), headers, inert: false, download: None });
    }
    Err("too many redirects".into())
}

type Blobs = std::collections::HashMap<String, (String, std::sync::Arc<[u8]>)>;

fn blobs() -> std::sync::MutexGuard<'static, Blobs> {
    static B: std::sync::OnceLock<std::sync::Mutex<Blobs>> = std::sync::OnceLock::new();
    B.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner())
}

/// The `blob:` URLs one page made; they end with it.
#[derive(Default)]
pub struct BlobUrls(std::collections::HashSet<String>);

impl BlobUrls {
    pub fn add(&mut self, url: String, mime: String, data: &[u8]) {
        blobs().insert(url.clone(), (mime, data.into()));
        self.0.insert(url);
    }

    pub fn remove(&mut self, url: &str) {
        if self.0.remove(url) {
            blobs().remove(url);
        }
    }
}

impl Drop for BlobUrls {
    fn drop(&mut self) {
        let mut all = blobs();
        for u in &self.0 {
            all.remove(u);
        }
    }
}

/// Turn address-bar input into a URL: full URLs, bare domains, local paths
/// or a search query.
pub fn fixup_input(input: &str) -> Url {
    let t = input.trim();
    if t.is_empty() {
        return Url::parse("about:home").unwrap();
    }
    if let Ok(u) = Url::parse(t) {
        if matches!(u.scheme(), "http" | "https" | "file" | "about" | "data" | "inspect") {
            return u;
        }
        // Firefox's and Chrome's name for the same view.
        if u.scheme() == "view-source" {
            if let Ok(v) = Url::parse(&format!("inspect:{}", &t["view-source:".len()..])) {
                return v;
            }
        }
    }
    if t.starts_with('/') || t.starts_with("~/") {
        let p = if let Some(rest) = t.strip_prefix("~/") {
            std::path::PathBuf::from(std::env::var("HOME").unwrap_or_default()).join(rest)
        } else {
            std::path::PathBuf::from(t)
        };
        if let Ok(u) = Url::from_file_path(&p) {
            return u;
        }
    }
    let looks_like_host = !t.contains(' ')
        && (t.contains('.') || t.starts_with("localhost"))
        && !t.ends_with('.')
        && t.chars().next().map_or(false, |c| c.is_ascii_alphanumeric());
    if looks_like_host {
        if let Ok(u) = Url::parse(&format!("https://{t}")) {
            return u;
        }
    }
    let mut u = Url::parse("https://html.duckduckgo.com/html/").unwrap();
    u.query_pairs_mut().append_pair("q", t);
    u
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fixups() {
        assert_eq!(fixup_input("example.com").as_str(), "https://example.com/");
        assert_eq!(fixup_input("about:test").as_str(), "about:test");
        assert!(fixup_input("raccoon facts").as_str().starts_with("https://html.duckduckgo.com/html/?q=raccoon+facts"));
    }

    #[test]
    fn data_urls() {
        let r = fetch(&Url::parse("data:text/html,%3Cb%3Ehi%3C/b%3E").unwrap()).unwrap();
        assert_eq!(r.text(), "<b>hi</b>");
        let r = fetch(&Url::parse("data:text/plain;base64,aGVsbG8=").unwrap()).unwrap();
        assert_eq!(r.body, b"hello");
    }

    #[test]
    fn charsets() {
        assert_eq!(decode_text(b"caf\xe9", "text/html; charset=iso-8859-1"), "café");
        assert_eq!(decode_text(b"<meta charset=\"windows-1251\">\xcf\xf0", ""), "<meta charset=\"windows-1251\">Пр");
    }
}
