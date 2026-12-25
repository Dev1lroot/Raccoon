// SPDX-License-Identifier: AGPL-3.0-or-later
//! Privacy policy applied to every request.
//!
//! The level is process-wide and can be changed at any time from the
//! settings page; it is read once per request.
//!
//! | Level    | What it adds |
//! |----------|--------------|
//! | Regular  | `DNT: 1` and `Sec-GPC: 1` on every request, no telemetry of any kind (Raccoon has none). |
//! | Enhanced | Blocks known tracker and ad hosts; no third-party cookies; tracking query parameters are removed from links. |
//! | Strict   | No `Referer` across sites; generic `Accept-Language`; script storage lasts only for the session. |
//! | Ultra    | (Unless another [`Identity`] is chosen:) a common desktop Firefox `User-Agent` without the Raccoon token, a fixed 1920×1080 screen, coarse timers and a generic hardware profile, so this browser looks like many others. |

use std::sync::atomic::{AtomicU8, Ordering};

use url::Url;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Level {
    Regular = 0,
    Enhanced = 1,
    Strict = 2,
    Ultra = 3,
}

impl Level {
    pub const ALL: [Level; 4] = [Level::Regular, Level::Enhanced, Level::Strict, Level::Ultra];

    pub fn name(self) -> &'static str {
        match self {
            Level::Regular => "Regular",
            Level::Enhanced => "Enhanced",
            Level::Strict => "Strict",
            Level::Ultra => "Ultra",
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            Level::Regular => "regular",
            Level::Enhanced => "enhanced",
            Level::Strict => "strict",
            Level::Ultra => "ultra",
        }
    }

    pub fn from_key(s: &str) -> Option<Level> {
        Level::ALL.into_iter().find(|l| l.key().eq_ignore_ascii_case(s.trim()))
    }

    pub fn describe(self) -> &'static str {
        match self {
            Level::Regular => "Sends Do Not Track and Global Privacy Control. Sites work as usual.",
            Level::Enhanced => "Also blocks trackers and third-party cookies, and strips tracking parameters.",
            Level::Strict => "Also hides the referring site and your languages; site storage ends with the session.",
            Level::Ultra => "Also hides your browser, screen size and hardware behind common values, and coarsens timers.",
        }
    }

    fn from_u8(v: u8) -> Level {
        match v {
            0 => Level::Regular,
            1 => Level::Enhanced,
            2 => Level::Strict,
            _ => Level::Ultra,
        }
    }
}

static LEVEL: AtomicU8 = AtomicU8::new(Level::Enhanced as u8);

pub fn level() -> Level {
    Level::from_u8(LEVEL.load(Ordering::Relaxed))
}

pub fn set_level(l: Level) {
    LEVEL.store(l as u8, Ordering::Relaxed);
}

/// The Firefox version we present: Firefox ships every four weeks, so
/// count releases from a known one (162, December 2026). A fixed number
/// would fall further behind every month and make us stand out (servers
/// treat very old browsers as suspect).
pub fn firefox_version() -> u32 {
    // 2026-12-08, days since the Unix epoch.
    const ANCHOR_DAY: u64 = 20_795;
    const ANCHOR_VERSION: u32 = 162;
    let today = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() / 86_400)
        .unwrap_or(ANCHOR_DAY);
    ANCHOR_VERSION + (today.saturating_sub(ANCHOR_DAY) / 28) as u32
}

/// Sites gate their markup on the User-Agent, so like other independent
/// engines we present a Gecko-compatible token followed by our own product.
fn native_ua() -> &'static str {
    static UA: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    UA.get_or_init(|| {
        let v = firefox_version();
        let platform = if cfg!(target_os = "android") {
            "Android 14; Mobile"
        } else if cfg!(windows) {
            "Windows NT 10.0; Win64; x64"
        } else {
            "X11; Linux x86_64"
        };
        let gecko = if cfg!(target_os = "android") { format!("{v}.0") } else { "20100101".to_owned() };
        format!("Mozilla/5.0 ({platform}; rv:{v}.0) Gecko/{gecko} Firefox/{v}.0 Raccoon/{}", env!("CARGO_PKG_VERSION"))
    })
}

/// The most common desktop configuration: current Firefox on Windows 10.
pub fn disguise_ua() -> &'static str {
    static UA: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    UA.get_or_init(|| {
        let v = firefox_version();
        format!("Mozilla/5.0 (Windows NT 10.0; Win64; x64; rv:{v}.0) Gecko/20100101 Firefox/{v}.0")
    })
}

/// What scripts and servers are told about the machine.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Fingerprint {
    pub user_agent: &'static str,
    pub platform: &'static str,
    pub oscpu: &'static str,
    /// Fixed screen size, or `None` to report the real window.
    pub screen: Option<(u32, u32)>,
    pub device_pixel_ratio: Option<f32>,
    pub hardware_concurrency: u32,
    pub device_memory: u32,
    /// Timer resolution exposed to scripts, in milliseconds.
    pub timer_resolution_ms: f64,
    pub languages: &'static [&'static str],
    /// Which engine's `navigator` and client hints go with the user agent.
    pub family: Family,
    /// Name of the platform in client hints ("Windows").
    pub ch_platform: &'static str,
    pub mobile: bool,
}

/// The browser engine a user agent string belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Family {
    Gecko,
    Chromium,
    WebKit,
}

/// The browser we say we are. This is separate from the privacy level: it
/// changes only the identity, never what is blocked, stored or run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Identity {
    /// Raccoon's own, or a generic Firefox at the Ultra privacy level.
    Auto = 0,
    Raccoon = 1,
    Firefox = 2,
    Chrome = 3,
    ChromeMobile = 4,
    Safari = 5,
    /// The text given with [`set_custom_user_agent`].
    Custom = 6,
}

impl Identity {
    pub const ALL: [Identity; 7] =
        [Identity::Auto, Identity::Raccoon, Identity::Firefox, Identity::Chrome, Identity::ChromeMobile, Identity::Safari, Identity::Custom];

    pub fn name(self) -> &'static str {
        match self {
            Identity::Auto => "Automatic",
            Identity::Raccoon => "Raccoon",
            Identity::Firefox => "Firefox",
            Identity::Chrome => "Chrome",
            Identity::ChromeMobile => "Android",
            Identity::Safari => "Safari",
            Identity::Custom => "Custom",
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            Identity::Auto => "auto",
            Identity::Raccoon => "raccoon",
            Identity::Firefox => "firefox",
            Identity::Chrome => "chrome",
            Identity::ChromeMobile => "chrome-android",
            Identity::Safari => "safari",
            Identity::Custom => "custom",
        }
    }

    pub fn from_key(s: &str) -> Option<Identity> {
        Identity::ALL.into_iter().find(|i| i.key().eq_ignore_ascii_case(s.trim()))
    }

    pub fn describe(self) -> &'static str {
        match self {
            Identity::Auto => "Says it is Raccoon; at the Ultra privacy level, a common Firefox.",
            Identity::Raccoon => "Always says it is Raccoon, whatever the privacy level.",
            Identity::Firefox => "Current Firefox on Windows. Scripts, cookies and storage keep working.",
            Identity::Chrome => "Current Chrome on Windows, for sites that insist on it. Scripts and cookies keep working.",
            Identity::ChromeMobile => "Chrome on an Android phone: many sites send their mobile version.",
            Identity::Safari => "Current Safari on a Mac. Scripts, cookies and storage keep working.",
            Identity::Custom => "The user_agent_custom text from settings.conf.",
        }
    }
}

static IDENTITY: AtomicU8 = AtomicU8::new(0);
static CUSTOM_UA: std::sync::RwLock<Option<&'static str>> = std::sync::RwLock::new(None);

pub fn set_identity(i: Identity) {
    IDENTITY.store(i as u8, Ordering::Relaxed);
}

pub fn identity() -> Identity {
    Identity::ALL.into_iter().find(|i| *i as u8 == IDENTITY.load(Ordering::Relaxed)).unwrap_or(Identity::Auto)
}

/// The string for [`Identity::Custom`]; characters that cannot be in a
/// header are dropped.
pub fn set_custom_user_agent(ua: &str) {
    let ua: String = ua.trim().chars().filter(|c| (' '..='~').contains(c)).collect();
    let mut cur = CUSTOM_UA.write().unwrap_or_else(|e| e.into_inner());
    if cur.unwrap_or("") != ua {
        // Changed by hand, a few times at most.
        *cur = (!ua.is_empty()).then(|| &*Box::leak(ua.into_boxed_str()));
    }
}

/// The Chrome version we present: 160 is current until 2027-01-19, then a
/// release comes every two weeks.
pub fn chrome_version() -> u32 {
    const DAY_161: u64 = 20_837;
    let today = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() / 86_400).unwrap_or(0);
    if today < DAY_161 { 160 } else { 161 + ((today - DAY_161) / 14) as u32 }
}

fn chrome_ua(mobile: bool) -> &'static str {
    static UA: std::sync::OnceLock<[String; 2]> = std::sync::OnceLock::new();
    let both = UA.get_or_init(|| {
        let v = chrome_version();
        // Chrome itself always reports these reduced platform strings.
        [
            format!("Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/{v}.0.0.0 Safari/537.36"),
            format!("Mozilla/5.0 (Linux; Android 10; K) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/{v}.0.0.0 Mobile Safari/537.36"),
        ]
    });
    &both[mobile as usize]
}

const SAFARI_UA: &str = "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/26.2 Safari/605.1.15";

/// What a user agent string says about the browser: engine, version,
/// platform names for `navigator` and client hints, and mobile or not.
fn read_ua(ua: &'static str) -> (Family, &'static str, &'static str, &'static str, bool) {
    let family = if ua.contains("Chrome/") || ua.contains("Chromium/") {
        Family::Chromium
    } else if ua.contains("AppleWebKit/") {
        Family::WebKit
    } else {
        Family::Gecko
    };
    let (platform, oscpu, ch) = if ua.contains("Windows") {
        ("Win32", "Windows NT 10.0; Win64; x64", "Windows")
    } else if ua.contains("Android") {
        ("Linux armv81", "Linux armv81", "Android")
    } else if ua.contains("iPhone") {
        ("iPhone", "iPhone", "iOS")
    } else if ua.contains("iPad") {
        ("iPad", "iPad", "iOS")
    } else if ua.contains("Mac OS X") {
        ("MacIntel", "Intel Mac OS X 10.15", "macOS")
    } else if ua.contains("CrOS") {
        ("Linux x86_64", "Linux x86_64", "Chrome OS")
    } else {
        ("Linux x86_64", "Linux x86_64", "Linux")
    };
    (family, platform, oscpu, ch, ua.contains("Mobile"))
}

/// The brands of a Chromium identity as (name, version), for client hints.
pub fn brands() -> Vec<(&'static str, String)> {
    let f = fingerprint();
    if f.family != Family::Chromium {
        return Vec::new();
    }
    let version = f.user_agent.split_once("Chrome/").map(|(_, r)| r.chars().take_while(|c| c.is_ascii_digit()).collect::<String>());
    let v = version.filter(|v| !v.is_empty()).unwrap_or_else(|| chrome_version().to_string());
    let name = if f.user_agent.contains("Edg/") { "Microsoft Edge" } else if f.user_agent.contains("OPR/") { "Opera" } else { "Google Chrome" };
    vec![("Chromium", v.clone()), (name, v), ("Not_A Brand", "99".into())]
}

/// The client hint headers a Chromium browser sends with every request to
/// a secure site; other identities send none.
pub fn client_hints(url: &Url) -> Vec<(&'static str, String)> {
    let brands = brands();
    if brands.is_empty() || url.scheme() != "https" && url.scheme() != "wss" {
        return Vec::new();
    }
    let f = fingerprint();
    vec![
        ("Sec-CH-UA", brands.iter().map(|(n, v)| format!("\"{n}\";v=\"{v}\"")).collect::<Vec<_>>().join(", ")),
        ("Sec-CH-UA-Mobile", if f.mobile { "?1" } else { "?0" }.into()),
        ("Sec-CH-UA-Platform", format!("\"{}\"", f.ch_platform)),
    ]
}

pub fn fingerprint() -> Fingerprint {
    let mut f = level_fingerprint();
    // Testing aid: RACCOON_UA overrides the user agent string.
    static OVERRIDE: std::sync::OnceLock<Option<&'static str>> = std::sync::OnceLock::new();
    let forced = *OVERRIDE.get_or_init(|| std::env::var("RACCOON_UA").ok().map(|s| &*Box::leak(s.into_boxed_str())));
    let ua = forced.or_else(|| match identity() {
        Identity::Auto => None,
        Identity::Raccoon => Some(native_ua()),
        Identity::Firefox => Some(disguise_ua()),
        Identity::Chrome => Some(chrome_ua(false)),
        Identity::ChromeMobile => Some(chrome_ua(true)),
        Identity::Safari => Some(SAFARI_UA),
        Identity::Custom => *CUSTOM_UA.read().unwrap_or_else(|e| e.into_inner()),
    });
    if let Some(ua) = ua {
        f.user_agent = ua;
        (f.family, f.platform, f.oscpu, f.ch_platform, f.mobile) = read_ua(ua);
    }
    f
}

fn level_fingerprint() -> Fingerprint {
    if level() == Level::Ultra {
        Fingerprint {
            user_agent: disguise_ua(),
            platform: "Win32",
            oscpu: "Windows NT 10.0; Win64; x64",
            screen: Some((1920, 1080)),
            device_pixel_ratio: Some(1.0),
            hardware_concurrency: 4,
            device_memory: 8,
            timer_resolution_ms: 100.0,
            languages: &["en-US", "en"],
            family: Family::Gecko,
            ch_platform: "Windows",
            mobile: false,
        }
    } else {
        Fingerprint {
            user_agent: native_ua(),
            platform: if cfg!(windows) { "Win32" } else if cfg!(target_os = "android") { "Linux armv81" } else { "Linux x86_64" },
            oscpu: if cfg!(windows) { "Windows NT 10.0; Win64; x64" } else { "Linux x86_64" },
            screen: None,
            device_pixel_ratio: None,
            hardware_concurrency: std::thread::available_parallelism().map(|n| n.get() as u32).unwrap_or(2).min(8),
            device_memory: 4,
            // Firefox reduces timer precision to whole milliseconds
            timer_resolution_ms: 1.0,
            languages: &["en-US", "en"],
            family: Family::Gecko,
            ch_platform: "",
            mobile: cfg!(target_os = "android"),
        }
    }
}

pub fn user_agent() -> &'static str {
    fingerprint().user_agent
}

pub fn accept_language() -> &'static str {
    if level() >= Level::Strict {
        "en-US,en;q=0.5"
    } else {
        "en-US,en;q=0.7"
    }
}

/// Hosts (and their subdomains) that exist to track people or serve ads.
/// Kept short and conservative: blocking must not break sites that merely
/// embed analytics. Video and image CDNs are never listed here.
const TRACKERS: &[&str] = &[
    "google-analytics.com",
    "analytics.google.com",
    "googletagmanager.com",
    "googletagservices.com",
    "googlesyndication.com",
    "googleadservices.com",
    "doubleclick.net",
    "adservice.google.com",
    "pagead2.googlesyndication.com",
    "connect.facebook.net",
    "pixel.facebook.com",
    "analytics.twitter.com",
    "ads-twitter.com",
    "static.ads-twitter.com",
    "bat.bing.com",
    "clarity.ms",
    "hotjar.com",
    "hotjar.io",
    "mouseflow.com",
    "fullstory.com",
    "segment.io",
    "segment.com",
    "mixpanel.com",
    "amplitude.com",
    "heap.io",
    "heapanalytics.com",
    "quantserve.com",
    "scorecardresearch.com",
    "chartbeat.com",
    "chartbeat.net",
    "newrelic.com",
    "nr-data.net",
    "taboola.com",
    "outbrain.com",
    "criteo.com",
    "criteo.net",
    "adnxs.com",
    "rubiconproject.com",
    "pubmatic.com",
    "openx.net",
    "casalemedia.com",
    "moatads.com",
    "adsrvr.org",
    "amazon-adsystem.com",
    "yandex.ru/metrika",
    "mc.yandex.ru",
    "top-fwz1.mail.ru",
    "tiktok.com/i18n/pixel",
    "analytics.tiktok.com",
    "sentry.io",
    "bugsnag.com",
    "branch.io",
    "app-measurement.com",
    "crashlytics.com",
    "onesignal.com",
    "optimizely.com",
    "cdn.cookielaw.org",
    "cookiebot.com",
    "consensu.org",
    "youtube.com/api/stats/ads",
    "youtube.com/pagead",
    "youtube.com/ptracking",
    "youtube.com/api/stats/qoe",
    "youtube.com/generate_204",
    "youtube.com/log_event",
    "youtube.com/youtubei/v1/log_event",
];

fn host_matches(host: &str, domain: &str) -> bool {
    host == domain || (host.len() > domain.len() && host.ends_with(domain) && host.as_bytes()[host.len() - domain.len() - 1] == b'.')
}

/// Is `url` a tracker that should not be contacted?
pub fn is_tracker(url: &Url) -> bool {
    let Some(host) = url.host_str() else { return false };
    let host = host.trim_start_matches("www.");
    let path = url.path();
    TRACKERS.iter().any(|t| match t.split_once('/') {
        Some((d, p)) => host_matches(host, d) && path.trim_start_matches('/').starts_with(p),
        None => host_matches(host, t),
    })
}

/// Should this subresource request be blocked under the current level?
pub fn should_block(url: &Url, top_level: bool) -> bool {
    !top_level && level() >= Level::Enhanced && is_tracker(url)
}

/// Query parameters used only to follow people across sites.
const TRACKING_PARAMS: &[&str] = &[
    "fbclid", "gclid", "gclsrc", "dclid", "gbraid", "wbraid", "msclkid", "mc_cid", "mc_eid", "yclid", "_hsenc", "_hsmi",
    "igshid", "twclid", "ttclid", "li_fat_id", "mkt_tok", "oly_anon_id", "oly_enc_id", "vero_id", "_openstat", "si",
];

fn is_tracking_param(k: &str) -> bool {
    k.starts_with("utm_") || TRACKING_PARAMS.contains(&k)
}

/// Remove tracking parameters from a URL that is about to be navigated to.
pub fn clean_url(url: &Url) -> Url {
    if level() < Level::Enhanced || url.query().is_none() || !matches!(url.scheme(), "http" | "https") {
        return url.clone();
    }
    // "si" is a tracking id on YouTube/Spotify share links but a real
    // parameter elsewhere; only strip it on those sites.
    let host = url.host_str().unwrap_or("");
    let share_site = ["youtube.com", "youtu.be", "spotify.com"].iter().any(|d| host_matches(host.trim_start_matches("www."), d));
    let pairs: Vec<(String, String)> = url.query_pairs().map(|(k, v)| (k.into_owned(), v.into_owned())).collect();
    let kept: Vec<&(String, String)> = pairs.iter().filter(|(k, _)| !(is_tracking_param(k) && (k != "si" || share_site))).collect();
    if kept.len() == pairs.len() {
        return url.clone();
    }
    let mut u = url.clone();
    if kept.is_empty() {
        u.set_query(None);
    } else {
        u.query_pairs_mut().clear().extend_pairs(kept.iter().map(|(k, v)| (k.as_str(), v.as_str())));
    }
    u
}

/// Should cookies be sent to / accepted from `url` when loaded by `page`?
pub fn allow_cookies(url: &Url, page: Option<&Url>, top_level: bool) -> bool {
    if top_level || level() < Level::Enhanced {
        return true;
    }
    if crate::isolation::third_party(url) {
        return false;
    }
    match (page.and_then(|p| p.host_str()), url.host_str()) {
        (Some(p), Some(u)) => crate::isolation::registrable(p) == crate::isolation::registrable(u),
        _ => true,
    }
}

/// Whether to send a Referer from `from` to `to` at all.
pub fn allow_referrer(from: &Url, to: &Url) -> bool {
    if level() < Level::Strict {
        return true;
    }
    match (from.host_str(), to.host_str()) {
        (Some(a), Some(b)) => crate::isolation::registrable(a) == crate::isolation::registrable(b),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trackers() {
        assert!(is_tracker(&Url::parse("https://www.google-analytics.com/analytics.js").unwrap()));
        assert!(is_tracker(&Url::parse("https://stats.g.doubleclick.net/x").unwrap()));
        assert!(is_tracker(&Url::parse("https://www.youtube.com/api/stats/ads?x=1").unwrap()));
        assert!(!is_tracker(&Url::parse("https://www.youtube.com/watch?v=x").unwrap()));
        assert!(!is_tracker(&Url::parse("https://i.ytimg.com/vi/x/hq.jpg").unwrap()));
        assert!(!is_tracker(&Url::parse("https://notdoubleclick.net/").unwrap()));
    }

    #[test]
    fn identity_is_consistent_and_leaves_privacy_alone() {
        let u = Url::parse("https://example.com/").unwrap();
        let before = level();
        for i in Identity::ALL {
            assert_eq!(Identity::from_key(i.key()), Some(i));
        }
        set_identity(Identity::Chrome);
        let f = fingerprint();
        assert!(f.user_agent.contains("Chrome/") && f.family == Family::Chromium && f.platform == "Win32");
        let hints = client_hints(&u);
        assert_eq!(hints.len(), 3);
        assert!(hints[0].1.contains(&format!("\"Google Chrome\";v=\"{}\"", chrome_version())), "{hints:?}");
        assert!(client_hints(&Url::parse("http://example.com/").unwrap()).is_empty());
        assert_eq!(level(), before);
        set_identity(Identity::Safari);
        assert!(client_hints(&u).is_empty() && fingerprint().platform == "MacIntel");
        set_custom_user_agent("Mozilla/5.0 (X11; Linux x86_64)\r\nX: y Firefox/9");
        set_identity(Identity::Custom);
        assert_eq!(user_agent(), "Mozilla/5.0 (X11; Linux x86_64)X: y Firefox/9");
        set_custom_user_agent("");
        assert!(user_agent().contains("Raccoon/") || level() == Level::Ultra);
        set_identity(Identity::Auto);
    }

    #[test]
    fn clean() {
        set_level(Level::Enhanced);
        let u = clean_url(&Url::parse("https://example.com/a?utm_source=x&id=5&fbclid=y").unwrap());
        assert_eq!(u.as_str(), "https://example.com/a?id=5");
        let u = clean_url(&Url::parse("https://example.com/a?utm_source=x").unwrap());
        assert_eq!(u.as_str(), "https://example.com/a");
        let u = clean_url(&Url::parse("https://example.com/a?si=1").unwrap());
        assert_eq!(u.as_str(), "https://example.com/a?si=1");
        let u = clean_url(&Url::parse("https://youtu.be/abc?si=zzz").unwrap());
        assert_eq!(u.as_str(), "https://youtu.be/abc");
    }
}
