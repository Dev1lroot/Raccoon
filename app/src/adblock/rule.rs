// SPDX-License-Identifier: AGPL-3.0-or-later
//! Filter rules in the syntax of Adblock Plus and uBlock Origin.

use raccoon_net::registrable;
use raccoon_net::Url;

/// What a request is for; a rule names the kinds it is about.
pub mod kind {
    pub const SCRIPT: u16 = 1;
    pub const IMAGE: u16 = 2;
    pub const STYLE: u16 = 4;
    pub const XHR: u16 = 8;
    pub const FRAME: u16 = 16;
    pub const MEDIA: u16 = 32;
    pub const FONT: u16 = 64;
    pub const SOCKET: u16 = 128;
    pub const PING: u16 = 256;
    pub const OTHER: u16 = 512;
    pub const POPUP: u16 = 1024;
    /// The page itself.
    pub const DOCUMENT: u16 = 2048;
    pub const PARTS: u16 = 1023;
}

/// Switches of an exception for a whole page.
pub const NO_COSMETIC: u8 = 1;
pub const NO_GENERIC_COSMETIC: u8 = 2;
pub const NO_BLOCKING: u8 = 4;

enum Pattern {
    /// Parts between `*`; the bools: at the start of the host name, at the
    /// start and at the end of the address.
    Glob { parts: Vec<Vec<u8>>, host: bool, start: bool, end: bool },
    Regex(regex_lite::Regex),
}

pub struct NetRule {
    pattern: Pattern,
    pub exception: bool,
    pub important: bool,
    kinds: u16,
    /// Only requests to other sites (true) or to the page's own (false).
    third: Option<bool>,
    match_case: bool,
    /// On these sites only / not on these.
    on: Vec<String>,
    off: Vec<String>,
    /// To these servers only / not to these.
    to: Vec<String>,
    not_to: Vec<String>,
    pub redirect: Option<String>,
    /// Says how to answer what other rules block, but blocks nothing.
    pub redirect_only: bool,
    /// An exception for whole pages: see the `NO_` switches.
    pub page: u8,
    pub text: String,
}

pub fn within(host: &str, domain: &str) -> bool {
    if let Some(name) = domain.strip_suffix(".*") {
        // google.*: whatever the public suffix.
        let suffix = registrable(host).split_once('.').map_or("", |s| s.1);
        return !suffix.is_empty() && host.strip_suffix(suffix).is_some_and(|h| within(h.trim_end_matches('.'), name));
    }
    host == domain || (host.len() > domain.len() && host.ends_with(domain) && host.as_bytes()[host.len() - domain.len() - 1] == b'.')
}

fn is_separator(c: u8) -> bool {
    !(c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-' | b'.' | b'%') || c >= 0x80)
}

/// Does `part` match at the start of `s`? How much of it. `^` is a
/// separator or the end.
fn part_at(part: &[u8], s: &[u8]) -> Option<usize> {
    let mut i = 0;
    for &p in part {
        match s.get(i) {
            Some(&c) if p == b'^' && is_separator(c) || p != b'^' && p == c => i += 1,
            None if p == b'^' => {}
            _ => return None,
        }
    }
    Some(i)
}

fn rest_matches(parts: &[Vec<u8>], s: &[u8], end: bool) -> bool {
    let Some((first, rest)) = parts.split_first() else { return true };
    (0..=s.len()).any(|i| part_at(first, &s[i..]).is_some_and(|n| if rest.is_empty() { !end || i + n == s.len() } else { rest_matches(rest, &s[i + n..], end) }))
}

/// A request as rules see it.
pub struct Ask<'a> {
    pub url: &'a str,
    pub lower: &'a str,
    pub host: &'a str,
    /// Where the host name is in the address.
    pub host_at: usize,
    pub page_host: &'a str,
    pub third: bool,
    pub kind: u16,
}

impl NetRule {
    pub fn parse(line: &str) -> Option<NetRule> {
        let (exception, body) = match line.strip_prefix("@@") {
            Some(b) => (true, b),
            None => (false, line),
        };
        // The options follow the last `$` that can start some.
        let (pat, opts) = match body.rfind('$') {
            Some(i) if !(body.starts_with('/') && body.ends_with('/') && body.len() > 1) && body[i + 1..].starts_with(|c: char| c.is_ascii_alphabetic() || c == '~' || c == '_') => (&body[..i], &body[i + 1..]),
            _ => (body, ""),
        };
        let mut r = NetRule {
            pattern: Pattern::Glob { parts: Vec::new(), host: false, start: false, end: false },
            exception,
            important: false,
            kinds: 0,
            third: None,
            match_case: false,
            on: Vec::new(),
            off: Vec::new(),
            to: Vec::new(),
            not_to: Vec::new(),
            redirect: None,
            redirect_only: false,
            page: 0,
            text: line.to_owned(),
        };
        let mut not_kinds = 0;
        for o in opts.split(',').filter(|o| !o.is_empty()) {
            let (name, value) = o.split_once('=').map_or((o, None), |(n, v)| (n, Some(v)));
            let (no, name) = name.strip_prefix('~').map_or((false, name), |n| (true, n));
            let k = match name {
                "script" => kind::SCRIPT,
                "image" | "img" => kind::IMAGE,
                "stylesheet" | "css" => kind::STYLE,
                "xmlhttprequest" | "xhr" => kind::XHR,
                "subdocument" | "frame" => kind::FRAME,
                "media" => kind::MEDIA,
                "font" => kind::FONT,
                "websocket" => kind::SOCKET,
                "ping" | "beacon" => kind::PING,
                "other" | "object" | "object-subrequest" => kind::OTHER,
                "popup" | "popunder" => kind::POPUP,
                "all" => kind::PARTS | kind::POPUP | kind::DOCUMENT,
                "document" | "doc" if exception => {
                    r.page |= NO_BLOCKING | NO_COSMETIC;
                    continue;
                }
                "document" | "doc" => kind::DOCUMENT,
                _ => 0,
            };
            if k != 0 {
                if value.is_some() {
                    return None;
                }
                *(if no { &mut not_kinds } else { &mut r.kinds }) |= k;
                continue;
            }
            match (name, value) {
                ("third-party" | "3p", None) => r.third = Some(!no),
                ("first-party" | "1p", None) => r.third = Some(no),
                ("important", None) => r.important = true,
                ("match-case", None) => r.match_case = true,
                ("domain" | "from", Some(v)) => {
                    for d in v.split('|').filter(|d| !d.is_empty()) {
                        // A regular expression in place of a name.
                        if d.starts_with('/') || d.starts_with("~/") {
                            return None;
                        }
                        match d.strip_prefix('~') {
                            Some(d) => r.off.push(d.to_ascii_lowercase()),
                            None => r.on.push(d.to_ascii_lowercase()),
                        }
                    }
                }
                ("to", Some(v)) => {
                    for d in v.split('|').filter(|d| !d.is_empty()) {
                        match d.strip_prefix('~') {
                            Some(d) => r.not_to.push(d.to_ascii_lowercase()),
                            None => r.to.push(d.to_ascii_lowercase()),
                        }
                    }
                }
                ("denyallow", Some(v)) => r.not_to.extend(v.split('|').map(str::to_ascii_lowercase)),
                ("redirect" | "rewrite", Some(v)) => r.redirect = Some(redirect_name(v)),
                ("redirect-rule", Some(v)) => {
                    r.redirect = Some(redirect_name(v));
                    r.redirect_only = true;
                }
                ("empty", None) => r.redirect = Some("noop".into()),
                ("mp4", None) => {
                    r.redirect = Some("noopmp4".into());
                    r.kinds |= kind::MEDIA;
                }
                ("elemhide" | "ehide", None) if exception => r.page |= NO_COSMETIC,
                ("generichide" | "ghide", None) if exception => r.page |= NO_GENERIC_COSMETIC,
                _ if name.starts_with('_') => {}
                _ => return None,
            }
        }
        if r.kinds == 0 {
            // Of an exception for a page only the switches count.
            r.kinds = if r.page != 0 { 0 } else { kind::PARTS };
        }
        r.kinds &= !not_kinds;
        if pat.len() > 2 && pat.starts_with('/') && pat.ends_with('/') {
            let re = &pat[1..pat.len() - 1];
            r.pattern = Pattern::Regex(regex_lite::RegexBuilder::new(re).case_insensitive(!r.match_case).size_limit(1 << 18).build().ok()?);
            return Some(r);
        }
        let (host, pat) = pat.strip_prefix("||").map_or((false, pat), |p| (true, p));
        let (start, pat) = pat.strip_prefix('|').map_or((false, pat), |p| (true, p));
        let (end, pat) = pat.strip_suffix('|').map_or((false, pat), |p| (true, p));
        let pat = if r.match_case { pat.to_owned() } else { pat.to_ascii_lowercase() };
        let (host, start) = if pat.starts_with('*') { (false, false) } else { (host, start) };
        let end = end && !pat.ends_with('*');
        let parts: Vec<Vec<u8>> = pat.split('*').filter(|p| !p.is_empty()).map(|p| p.as_bytes().to_vec()).collect();
        // Nothing but options: only if they say where.
        if parts.is_empty() && r.on.is_empty() && r.to.is_empty() && r.page == 0 {
            return None;
        }
        r.pattern = Pattern::Glob { parts, host, start, end };
        Some(r)
    }

    /// `||name^`, for the table of server names: (name, only from other sites).
    pub fn plain_host(line: &str) -> Option<(&str, bool)> {
        let p = line.strip_prefix("||")?;
        let (p, third) = match p.split_once('$') {
            None => (p, false),
            Some((p, "third-party" | "3p")) => (p, true),
            _ => return None,
        };
        let h = p.strip_suffix('^')?;
        (h.contains('.') && !h.ends_with('.') && h.bytes().all(|c| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'-' | b'_')) && !h.bytes().any(|c| c.is_ascii_uppercase())).then_some((h, third))
    }

    /// Words every address this matches must have, whole.
    pub fn tokens(&self) -> Vec<String> {
        let Pattern::Glob { parts, host, start, end } = &self.pattern else { return Vec::new() };
        let mut out = Vec::new();
        for (i, p) in parts.iter().enumerate() {
            let mut from = 0;
            for j in 0..=p.len() {
                if j < p.len() && is_word(p[j]) {
                    continue;
                }
                // At an open end the word may go on.
                let open_l = from == 0 && !(i == 0 && (*host || *start));
                let open_r = j == p.len() && !(i + 1 == parts.len() && *end);
                if j - from > 1 && !open_l && !open_r {
                    out.push(String::from_utf8_lossy(&p[from..j]).to_ascii_lowercase());
                }
                from = j + 1;
            }
        }
        out
    }

    pub fn matches(&self, a: &Ask) -> bool {
        self.kinds & a.kind != 0 && self.concerns(a)
    }

    /// The same whatever the kind of request.
    pub fn concerns(&self, a: &Ask) -> bool {
        if self.third.is_some_and(|t| t != a.third) {
            return false;
        }
        let any = |l: &[String], h: &str| l.iter().any(|d| within(h, d));
        if !self.on.is_empty() && !any(&self.on, a.page_host) || any(&self.off, a.page_host) {
            return false;
        }
        if !self.to.is_empty() && !any(&self.to, a.host) || any(&self.not_to, a.host) {
            return false;
        }
        let url = if self.match_case { a.url } else { a.lower };
        match &self.pattern {
            Pattern::Regex(re) => re.is_match(a.url),
            Pattern::Glob { parts, host, start, end } => {
                let s = url.as_bytes();
                let Some((first, rest)) = parts.split_first() else { return true };
                let at = |i: usize| part_at(first, &s[i..]).is_some_and(|n| if rest.is_empty() { !end || i + n == s.len() } else { rest_matches(rest, &s[i + n..], *end) });
                if *host {
                    // At the start of the host name or of a label in it.
                    let h = a.host.as_bytes();
                    return (0..h.len()).filter(|&i| i == 0 || h[i - 1] == b'.').any(|i| at(a.host_at + i));
                }
                if *start { at(0) } else { rest_matches(parts, s, *end) }
            }
        }
    }
}

/// `noop.js:100` → `noop.js`.
fn redirect_name(v: &str) -> String {
    v.split(':').next().unwrap_or("").trim_start_matches("abp-resource").to_owned()
}

fn is_word(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c == b'%'
}

pub fn words(url: &str) -> impl Iterator<Item = &str> {
    url.split(|c: char| !(c.is_ascii() && is_word(c as u8))).filter(|w| w.len() > 1)
}

/// A word as the database keeps it (FNV-1a).
pub fn hash(word: &str) -> i64 {
    word.bytes().fold(0xcbf2_9ce4_8422_2325u64, |h, b| (h ^ b as u64).wrapping_mul(0x100_0000_01b3)) as i64
}

// ----------------------------------------------------------------------
// Rules about what is in a page
// ----------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum What {
    Hide = 0,
    Unhide = 1,
    /// A script injection and its arguments.
    Inject = 2,
    DontInject = 3,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PageRule {
    pub what: What,
    pub on: Vec<String>,
    pub off: Vec<String>,
    pub body: String,
}

impl PageRule {
    pub fn parse(line: &str) -> Option<PageRule> {
        let i = line.find('#')?;
        let (domains, rest) = line.split_at(i);
        if domains.contains([' ', '/', '"', '[']) {
            return None;
        }
        let (exception, body) = match rest {
            r if r.starts_with("#@#") => (true, &r[3..]),
            r if r.starts_with("#@?#") => (true, &r[4..]),
            r if r.starts_with("#?#") => (false, &r[3..]),
            r if r.starts_with("##") => (false, &r[2..]),
            _ => return None,
        };
        let body = body.trim();
        // `^`: changes to the HTML text on its way.
        if body.is_empty() || body.starts_with('^') {
            return None;
        }
        let (mut on, mut off) = (Vec::new(), Vec::new());
        for d in domains.split(',').map(str::trim).filter(|d| !d.is_empty()) {
            match d.strip_prefix('~') {
                Some(d) => off.push(d.to_ascii_lowercase()),
                None => on.push(d.to_ascii_lowercase()),
            }
        }
        let (what, body) = match body.strip_prefix("+js(").and_then(|b| b.strip_suffix(')')) {
            Some(args) if exception => (What::DontInject, args),
            Some(args) => (What::Inject, args),
            None if exception => (What::Unhide, body),
            None => (What::Hide, body),
        };
        // Injections are written for certain sites.
        if what == What::Inject && on.is_empty() {
            return None;
        }
        Some(PageRule { what, on, off, body: body.to_owned() })
    }

    /// The class or id an element must have somewhere for the selector to
    /// match, as `.name` or `#name`; empty if there is none.
    pub fn key(&self) -> &str {
        let b = self.body.as_bytes();
        // A list would need one key for each.
        if self.body.contains(',') {
            return "";
        }
        let mut depth = 0i32;
        for i in 0..b.len() {
            match b[i] {
                b'(' | b'[' => depth += 1,
                b')' | b']' => depth -= 1,
                b'.' | b'#' if depth == 0 => {
                    let n = b[i + 1..].iter().take_while(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_') || **c >= 0x80).count();
                    // An escape: the name goes on.
                    if n > 0 && b.get(i + 1 + n) != Some(&b'\\') {
                        return &self.body[i..i + 1 + n];
                    }
                    return "";
                }
                b':' if depth == 0 => return "",
                _ => {}
            }
        }
        ""
    }
}

/// Lines of a list that are rules, with `!#if` conditions decided.
pub fn lines(text: &str) -> impl Iterator<Item = &str> {
    let mut stack: Vec<bool> = Vec::new();
    text.lines().filter_map(move |l| {
        let l = l.trim();
        if let Some(d) = l.strip_prefix("!#") {
            match d {
                "else" => {
                    if let Some(t) = stack.last_mut() {
                        *t = !*t;
                    }
                }
                "endif" => {
                    stack.pop();
                }
                _ => {
                    if let Some(c) = d.strip_prefix("if") {
                        stack.push(condition(c));
                    }
                }
            }
            return None;
        }
        (!l.is_empty() && !l.starts_with(['!', '[']) && !l.starts_with("# ") && stack.iter().all(|t| *t)).then_some(l)
    })
}

fn condition(c: &str) -> bool {
    let c = c.trim();
    // No brackets in practice, so `||` binds weakest wherever it is.
    if let Some((a, b)) = c.split_once("||") {
        return condition(a) || condition(b);
    }
    if let Some((a, b)) = c.split_once("&&") {
        return condition(a) && condition(b);
    }
    if let Some(r) = c.strip_prefix('!') {
        return !condition(r);
    }
    let c = c.trim_matches(['(', ')', ' ']);
    matches!(c, "true" | "env_firefox" | "ext_ublock" | "cap_user_stylesheet") || (c == "env_mobile" && cfg!(target_os = "android"))
}

/// Split a request address for the rules.
pub fn ask<'a>(url: &'a Url, lower: &'a str, page_host: &'a str, kind: u16) -> Ask<'a> {
    let host = url.host_str().unwrap_or("");
    let host_at = lower.find("://").map_or(0, |i| i + 3);
    let host_at = lower[host_at..].find(host).map_or(host_at, |i| host_at + i);
    let third = !page_host.is_empty() && registrable(page_host) != registrable(host);
    Ask { url: url.as_str(), lower, host, host_at, page_host, third, kind }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hit(rule: &str, url: &str, page: &str, kind: u16) -> bool {
        let u = Url::parse(url).unwrap();
        let l = u.as_str().to_ascii_lowercase();
        NetRule::parse(rule).unwrap().matches(&ask(&u, &l, page, kind))
    }

    #[test]
    fn patterns() {
        use kind::*;
        for (r, u) in [
            ("||ads.com^", "https://x.ads.com/a.js"),
            ("||ads.com^", "https://ads.com"),
            ("||ads.com/b*.js", "https://ads.com/bx/y.js?1"),
            ("/banner/*/img^", "https://a.com/banner/foo/img?z"),
            ("|https://a.com/x|", "https://a.com/x"),
            ("-ad-300x250.", "https://a.com/i-AD-300x250.gif"),
            ("/^https:\\/\\/[a-z]{3}\\.com\\/ad/", "https://foo.com/ad1"),
        ] {
            assert!(hit(r, u, "page.org", SCRIPT), "{r} {u}");
        }
        for (r, u) in [("||ads.com^", "https://badads.com/"), ("||ads.com^", "https://ads.com.org/"), ("||ads.com^", "https://a.org/?u=ads.com/"), ("|https://a.com/x|", "https://a.com/xy")] {
            assert!(!hit(r, u, "page.org", SCRIPT), "{r} {u}");
        }
    }

    #[test]
    fn options() {
        use kind::*;
        assert!(hit("||a.com^$third-party", "https://a.com/", "b.com", IMAGE) && !hit("||a.com^$third-party", "https://x.a.com/", "www.a.com", IMAGE));
        assert!(hit("||a.com^$script,domain=b.com|~c.b.com", "https://a.com/", "x.b.com", SCRIPT));
        assert!(!hit("||a.com^$script,domain=b.com|~c.b.com", "https://a.com/", "c.b.com", SCRIPT));
        assert!(!hit("||a.com^$script", "https://a.com/", "b.com", IMAGE) && !hit("||a.com^$~script", "https://a.com/", "b.com", SCRIPT) && hit("||a.com^$~script", "https://a.com/", "b.com", IMAGE));
        assert!(hit("/ad.js$domain=google.*", "https://a.com/ad.js", "www.google.co.uk", SCRIPT) && !hit("/ad.js$domain=google.*", "https://a.com/ad.js", "google.evil.com", SCRIPT));
        assert!(!hit("||a.com^", "https://a.com/", "", DOCUMENT) && hit("||a.com^$document", "https://a.com/", "", DOCUMENT));
        let r = NetRule::parse("||a.com/x.js$script,redirect=noop.js:5").unwrap();
        assert!(r.redirect.as_deref() == Some("noop.js") && !r.redirect_only);
        assert!(NetRule::parse("@@||a.com^$generichide").unwrap().page == NO_GENERIC_COSMETIC);
        for r in ["||a.com^$removeparam=x", "||a.com^$whatever", "||a.com^$csp=x", "*", "$script"] {
            assert!(NetRule::parse(r).is_none(), "{r}");
        }
        assert_eq!(NetRule::plain_host("||a.com^$third-party"), Some(("a.com", true)));
        assert_eq!(NetRule::plain_host("||a.com^$script"), None);
    }

    #[test]
    fn words_of_rules() {
        let t = |r: &str| NetRule::parse(r).unwrap().tokens();
        assert_eq!(t("||ads.com/banner/x"), ["ads", "com", "banner"]);
        assert_eq!(t("-advert-300.gif"), ["advert", "300"]);
        assert_eq!(t("foo*bar/baz/"), ["baz"]);
        assert!(words("https://a.ads.com/x1?y=22").eq(["https", "ads", "com", "x1", "22"]));
    }

    #[test]
    fn page_rules() {
        let r = PageRule::parse("a.com,~b.a.com##.ad > div").unwrap();
        assert!(r.what == What::Hide && r.on == ["a.com"] && r.off == ["b.a.com"] && r.key() == ".ad");
        let r = PageRule::parse("a.com##+js(set, x.y, true)").unwrap();
        assert!(r.what == What::Inject && r.body == "set, x.y, true");
        let k = |s: &str| PageRule::parse(s).unwrap().key().to_owned();
        assert_eq!(k("##div#top-ad.x"), "#top-ad");
        assert_eq!(k("##div[class^=\"a.b\"]"), "");
        assert_eq!(k("##.a,.b"), "");
        assert_eq!(PageRule::parse("a.com#@#.ad").unwrap().what, What::Unhide);
        assert!(PageRule::parse("a.com##^script").is_none() && PageRule::parse("https://a.com/#x").is_none());
        let l: Vec<&str> = lines("! x\na\n!#if env_chromium\nb\n!#else\nc\n!#endif\n!#if !cap_html_filtering && ext_ublock\nd\n!#endif").collect();
        assert_eq!(l, ["a", "c", "d"]);
    }
}
