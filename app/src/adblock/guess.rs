// SPDX-License-Identifier: AGPL-3.0-or-later
//! Does this picture, video or frame look like an advertisement? For what
//! no list knows. A guess can be wrong, so what it finds is covered and
//! can be shown with a click, never removed.

/// What there is to go by.
#[derive(Debug, Default, Clone)]
pub struct Signs {
    /// Address of the picture, video or frame.
    pub url: String,
    /// It comes from another site than the page.
    pub foreign: bool,
    /// Size in the page, 0 if not known.
    pub size: (f32, f32),
    pub frame: bool,
    /// Class, id and the like of the element and those right around it.
    pub names: Vec<String>,
    /// Where a click on it leads, if to another site.
    pub link: Option<String>,
    /// `rel` of that link.
    pub rel: String,
    /// Short texts next to it.
    pub labels: Vec<String>,
    pub alt: String,
    /// How many pictures of the page come from the same site.
    pub siblings: usize,
}

/// From here on it is covered.
pub const ENOUGH: i32 = 6;

/// Sizes advertisements are sold in (IAB).
const SIZES: &[(u16, u16)] = &[
    (728, 90), (970, 90), (970, 250), (468, 60), (320, 50), (320, 100), (300, 250), (336, 280), (300, 600), (160, 600), (120, 600), (300, 50), (234, 60), (250, 250), (240, 400), (300, 1050), (980, 120), (930, 180), (320, 480), (580, 400), (88, 31),
];

/// Words that say so, as a part of a name of their own: `ad-slot`, not `shadow`.
const WORDS: &[&str] = &[
    "ad", "ads", "adv", "advert", "adverts", "advertise", "advertisement", "advertisements", "advertising", "adsense", "adserver", "adserv", "adslot", "adunit", "adbox", "adbanner", "adcontainer", "adframe", "adimg", "adwrapper", "adzone", "bannerad", "bannerads", "dfp",
    "doubleclick", "sponsor", "sponsored", "sponsors", "promoted", "affiliate", "affiliates", "aff", "reklama", "reklam", "werbung", "anzeige", "publicidad", "pubblicita", "publicite", "taboola", "outbrain", "adfox", "rtb",
];
/// Could be anything, but add to a suspicion.
const WEAK: &[&str] = &["banner", "banners", "promo", "partner", "partners", "leaderboard", "skyscraper", "billboard", "campaign", "creative", "creatives", "click", "track", "tracking"];

const LABELS: &[&str] = &["ad", "ads", "advertisement", "advertisements", "advertising", "sponsored", "sponsor", "promoted", "paid content", "werbung", "anzeige", "publicidad", "publicité", "pubblicità", "реклама", "reklama", "reklam", "広告", "广告", "廣告", "광고"];

/// The words of a name or address: `topAdSlot_2` → top, ad, slot.
fn parts(s: &str) -> Vec<String> {
    let mut out = vec![String::new()];
    let mut before = ' ';
    for c in s.chars() {
        if !c.is_alphabetic() || (c.is_uppercase() && before.is_lowercase()) {
            out.push(String::new());
        }
        if c.is_alphabetic() {
            out.last_mut().unwrap().extend(c.to_lowercase());
        }
        before = c;
    }
    out.retain(|w| !w.is_empty());
    out
}

fn has(s: &str, words: &[&str]) -> bool {
    parts(s).iter().any(|w| words.contains(&w.as_str()))
}

/// How much speaks for an advertisement.
pub fn score(s: &Signs) -> i32 {
    if !s.foreign {
        return 0;
    }
    let mut n = 0;
    let (w, h) = s.size;
    let sold = SIZES.iter().any(|&(a, b)| (w - a as f32).abs() <= 2.0 && (h - b as f32).abs() <= 2.0);
    if sold {
        n += 3;
    }
    if s.names.iter().any(|c| has(c, WORDS)) {
        n += 3;
    } else if s.names.iter().any(|c| has(c, WEAK)) {
        n += 1;
    }
    // The host name counts less: ads.example.com is blocked by lists.
    if has(&s.url, WORDS) {
        n += 3;
    } else if has(&s.url, WEAK) {
        n += 1;
    }
    if s.rel.split_ascii_whitespace().any(|r| r.eq_ignore_ascii_case("sponsored")) {
        n += 4;
    }
    if let Some(l) = &s.link {
        n += 1;
        // Through something that counts clicks, or a campaign's address.
        let l = l.to_ascii_lowercase();
        if ["utm_campaign=", "utm_medium=cpc", "utm_medium=banner", "clickid=", "click_id=", "affid=", "aff_id=", "/aff_c", "subid=", "adurl=", "bannerid="].iter().any(|p| l.contains(p)) || has(l.split('?').next().unwrap_or(""), WORDS) {
            n += 3;
        }
    }
    if s.labels.iter().any(|t| LABELS.contains(&t.trim().trim_end_matches(':').to_lowercase().as_str())) {
        n += 4;
    }
    if has(&s.alt, &["advertisement", "sponsored", "werbung", "реклама", "reklama"]) {
        n += 2;
    }
    // Many from one place: that is where the site keeps its pictures.
    if s.siblings >= 8 {
        n -= 4;
    } else if s.siblings >= 4 {
        n -= 2;
    }
    // Icons and avatars.
    if w > 0.0 && h > 0.0 && w < 80.0 && h < 80.0 {
        n -= 3;
    }
    n
}

pub fn looks_like_ad(s: &Signs) -> bool {
    score(s) >= ENOUGH
}

#[cfg(test)]
mod tests {
    use super::*;

    fn signs(url: &str, size: (f32, f32), names: &[&str]) -> Signs {
        Signs { url: url.into(), foreign: true, size, names: names.iter().map(|s| s.to_string()).collect(), ..Signs::default() }
    }

    #[test]
    fn advertisements() {
        assert!(looks_like_ad(&signs("https://cdn.shop.com/i/1.jpg", (728.0, 90.0), &["topAdSlot"])));
        assert!(looks_like_ad(&signs("https://x.com/banners/ad_300x250.gif", (300.0, 250.0), &[])));
        assert!(looks_like_ad(&Signs { link: Some("https://shop.com/?utm_campaign=x".into()), rel: "nofollow sponsored".into(), ..signs("https://cdn.com/a.jpg", (500.0, 200.0), &[]) }));
        assert!(looks_like_ad(&Signs { labels: vec!["Реклама".into()], link: Some("https://shop.com/".into()), ..signs("https://cdn.com/a.jpg", (500.0, 200.0), &["promo-block"]) }));
    }

    #[test]
    fn others() {
        for s in [
            signs("https://i.ytimg.com/vi/x/hq720.jpg", (360.0, 202.0), &["thumbnail"]),
            signs("https://cdn.com/shadow/header/download.png", (400.0, 300.0), &["shadow-adapter", "gradient"]),
            signs("https://avatars.githubusercontent.com/u/1", (48.0, 48.0), &["avatar"]),
            signs("https://cdn.com/a.jpg", (300.0, 250.0), &["card"]),
            Signs { link: Some("https://news.com/story".into()), ..signs("https://cdn.com/a.jpg", (300.0, 250.0), &["article"]) },
            Signs { siblings: 12, ..signs("https://cdn.com/a.jpg", (300.0, 250.0), &["ad-card"]) },
            signs("https://www.youtube.com/embed/x", (560.0, 315.0), &["video"]),
            signs("https://player.vimeo.com/video/1", (640.0, 360.0), &["promo"]),
        ] {
            assert!(!looks_like_ad(&s), "{} {s:?}", score(&s));
        }
        assert_eq!(score(&Signs { foreign: false, ..signs("https://a.com/ad.gif", (728.0, 90.0), &["ad"]) }), 0);
    }
}
