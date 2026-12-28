// SPDX-License-Identifier: AGPL-3.0-or-later
//! AdBlock, the plugin that comes with Raccoon.
//!
//! * `rule`: the filter language of Adblock Plus and uBlock Origin.
//! * `store`: the lists, compiled into an SQLite file.
//! * `answer`: what a page gets in place of what was blocked.
//! * `guess`: does this look like an advertisement? For what no list knows.
//! * `content_adblock.rs`: hiding, covers and the element picker in a page.
//! * `js/scriptlets.js`: injections against the scripts of advertisers.
//!
//! A page is not to notice any of it: requests succeed (with nothing of
//! use), hidden elements keep the style and size scripts are told, covers
//! are painted over the page rather than put into it, and functions that
//! are replaced look like the browser's own.

pub mod answer;
pub mod guess;
pub mod rule;
pub mod store;

use std::collections::{HashMap, HashSet};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard, RwLock};
use std::time::{SystemTime, UNIX_EPOCH};

use raccoon_net::{Dest, Url, Verdict};

pub use rule::kind;
use rule::{NetRule, PageRule, What, NO_BLOCKING, NO_COSMETIC, NO_GENERIC_COSMETIC};
use store::{Counts, List, Store};

/// Where the lists come from. The last value: servers that spread malware.
pub const SOURCES: &[(&str, &str, bool)] = &[
    ("easylist", "https://easylist.to/easylist/easylist.txt", false),
    ("easyprivacy", "https://easylist.to/easylist/easyprivacy.txt", false),
    ("ubo-filters", "https://ublockorigin.github.io/uAssets/filters/filters.min.txt", false),
    ("ubo-privacy", "https://ublockorigin.github.io/uAssets/filters/privacy.min.txt", false),
    ("ubo-badware", "https://ublockorigin.github.io/uAssets/filters/badware.min.txt", false),
    ("ubo-quick-fixes", "https://ublockorigin.github.io/uAssets/filters/quick-fixes.min.txt", false),
    ("ubo-unbreak", "https://ublockorigin.github.io/uAssets/filters/unbreak.min.txt", false),
    ("urlhaus", "https://malware-filter.gitlab.io/malware-filter/urlhaus-filter-hosts.txt", true),
    // Not among the lists that come with Raccoon: its sources do not allow it.
    ("phishing", "https://malware-filter.gitlab.io/malware-filter/phishing-filter-hosts.txt", true),
];

/// The lists as of the release, made by scripts/update-filters.sh.
static BUNDLE: &[u8] = include_bytes!("../../../assets/adblock/lists.gz");
const UPDATE_AFTER: u64 = 4 * 86_400;
/// Longest list taken from the network.
const MAX_LIST: usize = 24 << 20;

static ON: AtomicBool = AtomicBool::new(false);
static BUSY: AtomicBool = AtomicBool::new(false);
static STORE: Mutex<Option<Store>> = Mutex::new(None);
static USER: RwLock<Option<User>> = RwLock::new(None);

/// The user's own rules (from the element picker) and exceptions.
#[derive(Default)]
struct User {
    lines: Vec<String>,
    net: Vec<NetRule>,
    page: Vec<PageRule>,
    /// Sites where nothing is done.
    paused: HashSet<String>,
    /// Servers of the malware list to be opened all the same, this session.
    risked: HashSet<String>,
}

fn store() -> MutexGuard<'static, Option<Store>> {
    STORE.lock().unwrap_or_else(|e| e.into_inner())
}

pub fn enabled() -> bool {
    ON.load(Ordering::Relaxed)
}

pub fn busy() -> bool {
    BUSY.load(Ordering::Relaxed)
}

pub fn counts() -> Option<Counts> {
    store().as_ref().map(Store::counts)
}

fn dir() -> Option<PathBuf> {
    crate::settings::config_dir().map(|d| d.join("adblock"))
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// Turn the blocker on or off. `wait`: come back when it is ready, and
/// never fetch newer lists (tests, screenshots).
pub fn set_enabled(on: bool, wait: bool) {
    raccoon_net::set_filter(on.then_some(filter));
    let was = ON.swap(on, Ordering::Relaxed);
    if !on {
        *store() = None;
        return;
    }
    if was && store().is_some() {
        return;
    }
    let Some(dir) = dir() else { return };
    let file = dir.join("filters.db");
    if let Ok(s) = Store::open(&file) {
        let updated = s.counts().updated;
        *store() = Some(s);
        if updated >= bundle_date() {
            if !wait && now().saturating_sub(updated) > UPDATE_AFTER {
                update();
            }
            return;
        }
    }
    let work = move || {
        if let Err(e) = rebuild(&dir, bundle_date()) {
            eprintln!("raccoon: adblock: {e}");
        }
        BUSY.store(false, Ordering::Relaxed);
        if !wait && now().saturating_sub(bundle_date()) > UPDATE_AFTER {
            update();
        }
    };
    if BUSY.swap(true, Ordering::Relaxed) {
        return;
    }
    if wait {
        work();
    } else {
        let _ = std::thread::Builder::new().name("raccoon-adblock".into()).spawn(work);
    }
}

fn unzip(data: &[u8]) -> String {
    let mut s = Vec::new();
    let _ = flate2::read::GzDecoder::new(data).take(64 << 20).read_to_end(&mut s);
    String::from_utf8_lossy(&s).into_owned()
}

/// The bundle starts with its date; the header is all that is unpacked.
fn bundle_date() -> u64 {
    let mut head = [0u8; 16];
    let _ = flate2::read::GzDecoder::new(BUNDLE).read(&mut head);
    String::from_utf8_lossy(&head).split('\n').next().and_then(|n| n.parse().ok()).unwrap_or(0)
}

/// Compile the lists: those fetched, or else those of the bundle.
fn rebuild(dir: &Path, updated: u64) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let bundle = unzip(BUNDLE);
    let ours: HashMap<&str, &str> = bundle.split('\x1e').filter_map(|p| p.split_once('\n')).collect();
    let fetched: Vec<Option<String>> = SOURCES
        .iter()
        // After an update of Raccoon its own lists may be the newer ones.
        .map(|(id, ..)| if updated > bundle_date() || !ours.contains_key(id) { std::fs::read(dir.join(format!("{id}.gz"))).ok().map(|d| unzip(&d)) } else { None })
        .collect();
    let lists: Vec<List> = SOURCES
        .iter()
        .zip(&fetched)
        .filter_map(|((id, _, malware), f)| Some(List { text: f.as_deref().or_else(|| ours.get(id).copied())?, malware: *malware }))
        .collect();
    let file = dir.join("filters.db");
    // Windows does not replace a file that is open.
    if cfg!(windows) {
        *store() = None;
    }
    let made = Store::build(&file, &lists, updated);
    if enabled() {
        *store() = Store::open(&file).ok();
    }
    made
}

/// Fetch newer lists, in the background.
pub fn update() {
    let Some(dir) = dir() else { return };
    if BUSY.swap(true, Ordering::Relaxed) {
        return;
    }
    let _ = std::thread::Builder::new().name("raccoon-adblock".into()).spawn(move || {
        if let Err(e) = fetch_all(&dir) {
            eprintln!("raccoon: adblock: the lists were not updated: {e}");
        }
        BUSY.store(false, Ordering::Relaxed);
    });
}

fn fetch_all(dir: &Path) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let mut got = 0;
    let mut last = Err("no list".into());
    for (id, url, _) in SOURCES {
        let r = raccoon_net::request(&raccoon_net::Request {
            url: Url::parse(url).map_err(|e| e.to_string())?,
            method: "GET".into(),
            headers: Vec::new(),
            body: None,
            dest: Dest::Empty,
            referrer: None,
            mode: raccoon_net::Mode::Cors,
            credentials: raccoon_net::Credentials::Omit,
        });
        let text = match r {
            Ok(r) if r.status == 200 && r.body.len() < MAX_LIST => String::from_utf8_lossy(&r.body).into_owned(),
            Ok(r) => {
                last = Err(format!("{url}: status {}", r.status));
                continue;
            }
            Err(e) => {
                last = Err(e);
                continue;
            }
        };
        // Not some page of a server or network in between.
        if rule::lines(&text).take(50).count() < 50 || text.trim_start().starts_with('<') {
            last = Err(format!("{url}: not a list"));
            continue;
        }
        use std::io::Write;
        let mut z = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        let _ = z.write_all(text.as_bytes());
        std::fs::write(dir.join(format!("{id}.gz")), z.finish().map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
        got += 1;
    }
    if got == 0 {
        return last;
    }
    rebuild(dir, now())
}

// ----------------------------------------------------------------------
// The user's rules
// ----------------------------------------------------------------------

fn with_user<R>(f: impl FnOnce(&mut User) -> R) -> R {
    f(USER.write().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(User::default))
}

fn user<R>(f: impl FnOnce(&User) -> R) -> Option<R> {
    USER.read().unwrap_or_else(|e| e.into_inner()).as_ref().map(f)
}

pub fn user_rules() -> Vec<String> {
    user(|u| u.lines.clone()).unwrap_or_default()
}

/// Replace the user's rules (a profile was opened or closed).
pub fn set_user_rules(lines: Vec<String>) {
    with_user(|u| {
        *u = User { risked: std::mem::take(&mut u.risked), ..User::default() };
        for l in lines {
            if let Some(site) = l.strip_prefix("@@||").and_then(|l| l.strip_suffix("^$document")) {
                u.paused.insert(site.to_owned());
            } else if let Some(p) = PageRule::parse(&l) {
                u.page.push(p);
            } else if let Some(n) = NetRule::parse(&l) {
                u.net.push(n);
            } else {
                continue;
            }
            u.lines.push(l);
        }
    });
}

pub fn add_user_rule(line: &str) {
    let mut l = user_rules();
    if !l.iter().any(|x| x == line) {
        l.push(line.to_owned());
        set_user_rules(l);
    }
}

fn site_of(url: &Url) -> &str {
    raccoon_net::registrable(url.host_str().unwrap_or(""))
}

/// Is the blocker told to leave this site alone?
pub fn paused(url: &Url) -> bool {
    user(|u| u.paused.contains(site_of(url))).unwrap_or(false)
}

pub fn pause(url: &Url, on: bool) {
    let line = format!("@@||{}^$document", site_of(url));
    let mut l = user_rules();
    l.retain(|x| *x != line);
    if on {
        l.push(line);
    }
    set_user_rules(l);
}

/// Take back what the picker removed on this site. How many rules it was.
pub fn forget(url: &Url) -> usize {
    let site = site_of(url);
    let all = user_rules();
    let kept: Vec<String> = all.iter().filter(|l| !l.split_once("##").is_some_and(|(d, _)| rule::within(d, site))).cloned().collect();
    let n = all.len() - kept.len();
    set_user_rules(kept);
    n
}

/// How many things the picker removed on this site.
pub fn picked(url: &Url) -> usize {
    let site = site_of(url);
    user(|u| u.lines.iter().filter(|l| l.split_once("##").is_some_and(|(d, _)| rule::within(d, site))).count()).unwrap_or(0)
}

/// Open a dangerous site all the same, until Raccoon is closed.
pub fn risk(host: &str) {
    with_user(|u| u.risked.insert(host.to_owned()));
}

// ----------------------------------------------------------------------
// Requests
// ----------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq)]
pub enum Judgement {
    Pass,
    /// By which rule, and what to answer (see `answer`).
    Blocked { by: String, redirect: Option<String> },
    Malware,
}

/// Start of the error a page of the malware list ends with.
pub const DANGER: &str = "dangerous site: ";

/// The switches lists set for a page as a whole.
fn switches(s: &mut Store, page: &Url) -> u8 {
    let lower = page.as_str().to_ascii_lowercase();
    let ask = rule::ask(page, &lower, page.host_str().unwrap_or(""), 0);
    let mut out = 0;
    for w in rule::words(&lower).map(rule::hash).chain([0]) {
        for r in s.rules(w).iter().filter(|r| r.page != 0 && r.concerns(&ask)) {
            out |= r.page;
        }
    }
    out
}

pub fn judge(url: &Url, page: Option<&Url>, k: u16) -> Judgement {
    if !enabled() || !matches!(url.scheme(), "http" | "https" | "ws" | "wss") {
        return Judgement::Pass;
    }
    let host = url.host_str().unwrap_or("");
    let mut guard = store();
    let Some(s) = guard.as_mut() else { return Judgement::Pass };
    let known = s.host(host);
    let risked = user(|u| u.risked.contains(host)).unwrap_or(false);
    if known & store::MALWARE != 0 && !risked {
        return Judgement::Malware;
    }
    if risked && k == kind::DOCUMENT {
        return Judgement::Pass;
    }
    if page.is_some_and(paused) {
        return Judgement::Pass;
    }
    let lower = url.as_str().to_ascii_lowercase();
    let page_host = page.and_then(|p| p.host_str()).unwrap_or("");
    let ask = rule::ask(url, &lower, page_host, k);
    let mut hits = Vec::new();
    let mut seen = HashSet::new();
    for w in rule::words(&lower).map(rule::hash).chain([0]) {
        if seen.insert(w) {
            hits.extend(s.rules(w).iter().filter(|r| r.page == 0 && r.matches(&ask)).cloned());
        }
    }
    let own = user(|u| u.net.iter().find(|r| !r.exception && r.matches(&ask)).map(|r| r.text.clone())).flatten();
    let by_host = k & (kind::PARTS | kind::POPUP) != 0 && (known & store::AD != 0 || known & store::AD_THIRD != 0 && ask.third);
    let block = hits.iter().filter(|r| !r.exception && !r.redirect_only).max_by_key(|r| (r.important, r.redirect.is_some()));
    if block.is_none() && !by_host && own.is_none() {
        return Judgement::Pass;
    }
    let forced = own.is_some() || block.is_some_and(|r| r.important);
    if !forced && (hits.iter().any(|r| r.exception && r.redirect.is_none()) || page.is_some_and(|p| switches(s, p) & NO_BLOCKING != 0)) {
        return Judgement::Pass;
    }
    let redirect = hits.iter().filter(|r| !r.exception).find_map(|r| r.redirect.clone());
    let by = own.or_else(|| block.map(|r| r.text.clone())).unwrap_or_else(|| format!("||{host}^"));
    Judgement::Blocked { by, redirect }
}

pub fn log(url: &Url, by: &str) {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    if *ON.get_or_init(|| std::env::var_os("RACCOON_ADBLOCK_LOG").is_some()) {
        eprintln!("raccoon[adblock]: {by}  {}", url.as_str().chars().take(160).collect::<String>());
    }
}

/// What the network layer asks before each request.
fn filter(url: &Url, page: Option<&Url>, dest: Dest) -> Verdict {
    let k = match dest {
        Dest::Document => kind::DOCUMENT,
        Dest::Frame => kind::FRAME,
        Dest::Style => kind::STYLE,
        Dest::Image => kind::IMAGE,
        Dest::Script => kind::SCRIPT,
        Dest::Font => kind::FONT,
        Dest::Media => kind::MEDIA,
        Dest::Empty if matches!(url.scheme(), "ws" | "wss") => kind::SOCKET,
        Dest::Empty => kind::XHR,
    };
    // A frame of a page that is left alone is as well.
    if raccoon_net::embedding().iter().any(paused) {
        return Verdict::Pass;
    }
    match judge(url, page, k) {
        Judgement::Pass => Verdict::Pass,
        Judgement::Malware => {
            log(url, "malware list");
            Verdict::Block(format!("{DANGER}{}", url.host_str().unwrap_or("")))
        }
        Judgement::Blocked { by, .. } if k == kind::DOCUMENT => {
            log(url, &by);
            Verdict::Block(format!("{DANGER}{}", url.host_str().unwrap_or("")))
        }
        Judgement::Blocked { by, redirect } => {
            log(url, &by);
            if k == kind::SOCKET || redirect.as_deref() == Some("none") {
                return Verdict::Block("blocked by AdBlock".into());
            }
            Verdict::Answer(Box::new(answer::to(url, k, redirect.as_deref())))
        }
    }
}

// ----------------------------------------------------------------------
// What is in a page
// ----------------------------------------------------------------------

/// What to hide and to inject on one page.
#[derive(Default)]
pub struct PageFilter {
    /// Selectors for this site and those that need no class or id.
    pub hide: Vec<String>,
    /// Script injections: name and arguments, as written in the lists.
    pub inject: Vec<String>,
    except: HashSet<String>,
    host: String,
    generic: bool,
    /// Classes and ids looked up already.
    seen: HashSet<String>,
}

/// Names under which rules for `host` are kept.
fn site_keys(host: &str) -> Vec<String> {
    let mut out = Vec::new();
    let suffix = raccoon_net::registrable(host).split_once('.').map_or("", |s| s.1);
    let mut h = host;
    loop {
        out.push(format!("@{h}"));
        if let Some(name) = h.strip_suffix(suffix).filter(|n| !suffix.is_empty() && n.len() > 1) {
            out.push(format!("@{name}*"));
        }
        match h.split_once('.') {
            Some((_, up)) if up.contains('.') => h = up,
            _ => return out,
        }
    }
}

/// The rules for a page in the frames `around` (none: a tab). `None`: the
/// blocker is off, or off here.
pub fn page_filter(url: &Url, around: &[Url]) -> Option<PageFilter> {
    if !enabled() || !matches!(url.scheme(), "http" | "https") || paused(url) || around.iter().any(paused) {
        return None;
    }
    let host = url.host_str()?.to_owned();
    let mut p = PageFilter { host: host.clone(), ..PageFilter::default() };
    let mut rules = Vec::new();
    if let Some(s) = store().as_mut() {
        let sw = switches(s, url);
        for k in site_keys(&host) {
            s.page(&k, &mut rules);
        }
        s.page("@", &mut rules);
        p.generic = sw & NO_GENERIC_COSMETIC == 0;
        if p.generic {
            s.page("", &mut rules);
        }
        if sw & NO_COSMETIC != 0 {
            rules.retain(|r| r.what == What::Inject || r.what == What::DontInject);
            p.generic = false;
        }
    }
    user(|u| rules.extend(u.page.iter().filter(|r| r.on.is_empty() || r.on.iter().any(|d| rule::within(&host, d))).cloned()));
    rules.retain(|r| !r.off.iter().any(|d| rule::within(&host, d)));
    let mut dont: HashSet<String> = HashSet::new();
    for r in &rules {
        match r.what {
            What::Unhide => {
                p.except.insert(r.body.clone());
            }
            What::DontInject => {
                dont.insert(r.body.clone());
            }
            _ => {}
        }
    }
    for r in rules {
        match r.what {
            What::Hide if !p.except.contains(&r.body) => p.hide.push(r.body),
            // `#@#+js()` takes back all of them.
            What::Inject if !dont.contains("") && !dont.contains(&r.body) && !p.inject.contains(&r.body) => p.inject.push(r.body),
            _ => {}
        }
    }
    Some(p)
}

impl PageFilter {
    /// Selectors that become of interest now that elements with these
    /// `.classes` and `#ids` are there.
    pub fn selectors_for(&mut self, keys: Vec<String>) -> Vec<String> {
        let mut out = Vec::new();
        if !self.generic {
            return out;
        }
        let guard = store();
        let Some(s) = guard.as_ref() else { return out };
        let mut rules = Vec::new();
        for k in keys {
            if !self.seen.contains(&k) {
                s.page(&k, &mut rules);
                self.seen.insert(k);
            }
        }
        for r in rules {
            if r.what == What::Hide && !self.except.contains(&r.body) && !r.off.iter().any(|d| rule::within(&self.host, d)) {
                out.push(r.body);
            }
        }
        out
    }

    pub fn is_new(&self, key: &str) -> bool {
        self.generic && !self.seen.contains(key)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One process-wide blocker: all in one test.
    #[test]
    fn blocks_and_hides() {
        let dir = std::env::temp_dir().join(format!("raccoon-adblock-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let list = "||ads.com^\n||track.com^$third-party\n/banner/ad_$image\n@@||ads.com/ok.js$script\n||a.com/gpt.js$script,redirect=googletagservices_gpt.js\n\
            ||pay.com^$important\n@@||pay.com^\n@@||free.org^$document\n@@||nogen.org^$generichide\n||x.com/taken.js\n||x.com/taken.js$badfilter\n\
            ##.ad-box\n##div[data-ad]\nb.com##.b-ad\nshop.*##.s-ad\nb.com#@#.ad-box\nb.com##+js(set, x, 1)\nc.b.com#@#+js()\n~d.com##.not-d\n||bad.com^$document";
        let file = dir.join("t.db");
        Store::build(&file, &[List { text: list, malware: false }, List { text: "# x\n0.0.0.0 evil.example\n", malware: true }], 5).unwrap();
        let s = Store::open(&file).unwrap();
        assert!(s.counts().malware == 1 && s.counts().ads == 2 && s.counts().updated == 5);
        *store() = Some(s);
        ON.store(true, Ordering::Relaxed);
        let u = |s: &str| Url::parse(s).unwrap();
        let j = |a: &str, p: &str, k| judge(&u(a), Some(&u(p)), k);
        let blocked = |a: &str, p: &str, k| matches!(j(a, p, k), Judgement::Blocked { .. });
        use kind::*;
        assert!(blocked("https://x.ads.com/a.js", "https://b.com/", SCRIPT) && !blocked("https://ads.com/ok.js", "https://b.com/", SCRIPT));
        assert!(blocked("https://track.com/", "https://b.com/", XHR) && !blocked("https://track.com/", "https://www.track.com/", XHR));
        assert!(blocked("https://b.com/banner/ad_1.png", "https://b.com/", IMAGE) && !blocked("https://b.com/banner/ad_1.png", "https://b.com/", XHR));
        assert!(blocked("https://pay.com/", "https://b.com/", SCRIPT) && !blocked("https://x.ads.com/a.js", "https://free.org/", SCRIPT));
        assert!(!blocked("https://x.com/taken.js", "https://b.com/", SCRIPT));
        assert_eq!(j("https://a.com/gpt.js", "https://b.com/", SCRIPT), Judgement::Blocked { by: "||a.com/gpt.js$script,redirect=googletagservices_gpt.js".into(), redirect: Some("googletagservices_gpt.js".into()) });
        assert_eq!(judge(&u("http://www.evil.example/"), None, DOCUMENT), Judgement::Malware);
        assert!(judge(&u("https://ads.com/"), None, DOCUMENT) == Judgement::Pass && judge(&u("https://bad.com/"), None, DOCUMENT) != Judgement::Pass);
        risk("www.evil.example");
        assert_eq!(judge(&u("http://www.evil.example/"), None, DOCUMENT), Judgement::Pass);
        risk("bad.com");
        assert_eq!(judge(&u("https://bad.com/"), None, DOCUMENT), Judgement::Pass);

        let p = |s: &str| page_filter(&u(s), &[]).unwrap();
        let keys = || vec![".ad-box".to_owned(), ".not-d".into(), "#none".into()];
        let mut b = p("https://www.b.com/");
        assert!(b.hide.contains(&".b-ad".into()) && b.hide.contains(&"div[data-ad]".into()) && b.inject == ["set, x, 1"]);
        assert_eq!(b.selectors_for(keys()), [".not-d"]);
        assert!(b.selectors_for(keys()).is_empty());
        assert!(p("https://c.b.com/").inject.is_empty());
        assert_eq!(p("https://d.com/").selectors_for(keys()), [".ad-box"]);
        assert!(p("https://www.shop.co.uk/").hide.contains(&".s-ad".into()) && !p("https://shop.evil.com/").hide.contains(&".s-ad".into()));
        assert!(p("https://nogen.org/").selectors_for(keys()).is_empty() && p("https://nogen.org/").hide.is_empty());

        set_user_rules(vec!["b.com##.mine".into(), "/part/of/an/address".into(), "||own.com^".into()]);
        assert!(p("https://b.com/").hide.contains(&".mine".into()) && !p("https://d.com/").hide.contains(&".mine".into()));
        assert!(blocked("https://own.com/x", "https://b.com/", IMAGE) && user_rules().len() == 3 && picked(&u("https://b.com/")) == 1);
        pause(&u("https://www.b.com/x"), true);
        assert!(paused(&u("https://b.com/")) && page_filter(&u("https://b.com/"), &[]).is_none() && !blocked("https://x.ads.com/a.js", "https://b.com/", SCRIPT));
        assert!(page_filter(&u("https://d.com/"), &[u("https://b.com/")]).is_none());
        pause(&u("https://b.com/"), false);
        assert_eq!((forget(&u("https://b.com/")), user_rules().len()), (1, 2));
        ON.store(false, Ordering::Relaxed);
        *store() = None;
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_bundle_is_there() {
        assert!(bundle_date() > 1_700_000_000);
    }
}
