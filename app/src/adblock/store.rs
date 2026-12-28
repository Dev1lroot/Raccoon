// SPDX-License-Identifier: AGPL-3.0-or-later
//! The rules, in an SQLite file: a page needs a few dozen of the hundred
//! thousand there are, so they stay on disk instead of in memory.
//!
//! ```text
//! hosts(host, kind)              servers blocked whole (see `AD` …)
//! net(word, rule)                rules by one word an address must have
//! page(key, what, off, body)     rules about a page: by "@site", by the
//!                                ".class" or "#id" they need, or "" (any)
//! meta(key, value)
//! ```

use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;

use rusqlite::{params, Connection, OpenFlags};

use super::rule::{self, NetRule, PageRule, What};

/// A server of advertisers or trackers.
pub const AD: i64 = 1;
/// The same, but only when another site uses it.
pub const AD_THIRD: i64 = 2;
/// Known to spread malware or to pose as another site.
pub const MALWARE: i64 = 4;

/// Bumped when the tables or the way they are filled change.
const FORMAT: i64 = 1;
/// Words so common in addresses that looking under them finds nothing out.
const COMMON: &[&str] = &["http", "https", "www", "com", "net", "org", "js", "html", "php", "css", "png", "jpg", "gif", "images", "img", "static", "cdn", "assets", "api", "min", "v1", "v2"];

pub struct Store {
    db: Connection,
    /// Rules under recently seen words; most words have none.
    words: HashMap<i64, Arc<[Arc<NetRule>]>>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Counts {
    pub ads: u64,
    pub malware: u64,
    pub rules: u64,
    /// When the lists were fetched (Unix time).
    pub updated: u64,
}

pub struct List<'a> {
    pub text: &'a str,
    /// Its servers spread malware.
    pub malware: bool,
}

fn say(e: rusqlite::Error) -> String {
    e.to_string()
}

impl Store {
    /// Make the file at `path` from filter lists. Not there until complete.
    pub fn build(path: &Path, lists: &[List], updated: u64) -> Result<(), String> {
        let tmp = path.with_extension("new");
        let _ = std::fs::remove_file(&tmp);
        let mut db = Connection::open(&tmp).map_err(say)?;
        db.execute_batch(
            "PRAGMA journal_mode = OFF; PRAGMA synchronous = OFF; PRAGMA page_size = 4096;
             CREATE TABLE hosts(host TEXT PRIMARY KEY, kind INTEGER NOT NULL) WITHOUT ROWID;
             CREATE TABLE net(word INTEGER NOT NULL, rule TEXT NOT NULL);
             CREATE TABLE page(key TEXT NOT NULL, what INTEGER NOT NULL, off TEXT NOT NULL, body TEXT NOT NULL);
             CREATE TABLE meta(key TEXT PRIMARY KEY, value INTEGER NOT NULL) WITHOUT ROWID;",
        )
        .map_err(say)?;
        // `$badfilter` takes back the rule it is written after.
        let mut bad = std::collections::HashSet::new();
        for l in lists {
            for r in rule::lines(l.text).filter(|r| r.contains("badfilter")) {
                bad.insert(r.replace(",badfilter", "").replace("badfilter,", "").replace("$badfilter", ""));
            }
        }
        let tx = db.transaction().map_err(say)?;
        let mut counts = Counts::default();
        {
            let mut host = tx.prepare("INSERT INTO hosts VALUES(?1, ?2) ON CONFLICT(host) DO UPDATE SET kind = kind | ?2").map_err(say)?;
            let mut page = tx.prepare("INSERT INTO page VALUES(?1, ?2, ?3, ?4)").map_err(say)?;
            let mut net: Vec<(Vec<i64>, &str)> = Vec::new();
            let mut freq: HashMap<i64, u32> = COMMON.iter().map(|w| (rule::hash(w), 1 << 20)).collect();
            for l in lists {
                for r in rule::lines(l.text) {
                    // The format of hosts files.
                    let name = r.strip_prefix("0.0.0.0 ").or_else(|| r.strip_prefix("127.0.0.1 "));
                    if l.malware || name.is_some() {
                        let h = name.unwrap_or(r).trim().trim_start_matches("||").trim_end_matches('^').to_ascii_lowercase();
                        if h.contains('.') && !h.contains(['/', '$', '#', ' ', '*']) {
                            host.execute(params![h, if l.malware { MALWARE } else { AD }]).map_err(say)?;
                            *(if l.malware { &mut counts.malware } else { &mut counts.ads }) += 1;
                        }
                        continue;
                    }
                    if bad.contains(r) {
                        continue;
                    }
                    if let Some(p) = PageRule::parse(r) {
                        let off = p.off.join(",");
                        if p.on.is_empty() {
                            let key = if p.what == What::Unhide { "@" } else { p.key() };
                            page.execute(params![key, p.what as u8, off, p.body]).map_err(say)?;
                        }
                        for d in &p.on {
                            page.execute(params![format!("@{d}"), p.what as u8, off, p.body]).map_err(say)?;
                        }
                        counts.rules += 1;
                        continue;
                    }
                    if r.contains("##") || r.contains("#@#") || r.contains("#?#") || r.contains("#$#") {
                        continue;
                    }
                    if let Some((h, third)) = NetRule::plain_host(r) {
                        host.execute(params![h, if third { AD_THIRD } else { AD }]).map_err(say)?;
                        counts.ads += 1;
                        continue;
                    }
                    let Some(n) = NetRule::parse(r) else { continue };
                    let words: Vec<i64> = n.tokens().iter().map(|t| rule::hash(t)).collect();
                    for w in &words {
                        *freq.entry(*w).or_default() += 1;
                    }
                    net.push((words, r));
                    counts.rules += 1;
                }
            }
            // Under the rarest of its words.
            let mut add = tx.prepare("INSERT INTO net VALUES(?1, ?2)").map_err(say)?;
            for (words, r) in net {
                let w = words.into_iter().min_by_key(|w| freq[w]).unwrap_or(0);
                add.execute(params![w, r]).map_err(say)?;
            }
            let mut meta = tx.prepare("INSERT INTO meta VALUES(?1, ?2)").map_err(say)?;
            for (k, v) in [("format", FORMAT as u64), ("ads", counts.ads), ("malware", counts.malware), ("rules", counts.rules), ("updated", updated)] {
                meta.execute(params![k, v as i64]).map_err(say)?;
            }
        }
        tx.execute_batch("CREATE INDEX net_word ON net(word); CREATE INDEX page_key ON page(key);").map_err(say)?;
        tx.commit().map_err(say)?;
        db.close().map_err(|(_, e)| say(e))?;
        std::fs::rename(&tmp, path).map_err(|e| e.to_string())
    }

    pub fn open(path: &Path) -> Result<Store, String> {
        let db = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX).map_err(say)?;
        db.execute_batch("PRAGMA cache_size = -1024;").map_err(say)?;
        db.set_prepared_statement_cache_capacity(8);
        let s = Store { db, words: HashMap::new() };
        if s.meta("format") != FORMAT {
            return Err("made by another version".into());
        }
        Ok(s)
    }

    fn meta(&self, key: &str) -> i64 {
        self.db.query_row("SELECT value FROM meta WHERE key = ?1", [key], |r| r.get(0)).unwrap_or(0)
    }

    pub fn counts(&self) -> Counts {
        let n = |k| self.meta(k) as u64;
        Counts { ads: n("ads"), malware: n("malware"), rules: n("rules"), updated: n("updated") }
    }

    /// What is known about a server or the domains it is in.
    pub fn host(&self, host: &str) -> i64 {
        let Ok(mut q) = self.db.prepare_cached("SELECT kind FROM hosts WHERE host = ?1") else { return 0 };
        let mut found = 0;
        let mut h = host;
        // Numeric addresses have no domains above them.
        let ip = host.parse::<std::net::IpAddr>().is_ok();
        loop {
            found |= q.query_row([h], |r| r.get::<_, i64>(0)).unwrap_or(0);
            match h.split_once('.') {
                Some((_, up)) if !ip && up.contains('.') => h = up,
                _ => return found,
            }
        }
    }

    /// Rules that may be about an address with this word in it (0: those
    /// that need none).
    pub fn rules(&mut self, word: i64) -> Arc<[Arc<NetRule>]> {
        if let Some(r) = self.words.get(&word) {
            return r.clone();
        }
        let found: Arc<[Arc<NetRule>]> = (|| {
            let mut q = self.db.prepare_cached("SELECT rule FROM net WHERE word = ?1")?;
            let r = q.query_map([word], |r| r.get::<_, String>(0))?.flatten().filter_map(|r| NetRule::parse(&r)).map(Arc::new).collect();
            Ok::<_, rusqlite::Error>(r)
        })()
        .unwrap_or_else(|_| Arc::from(Vec::new()));
        if self.words.len() >= 4096 {
            self.words.retain(|w, _| *w == 0);
        }
        self.words.insert(word, found.clone());
        found
    }

    /// Rules about pages under `key`, as (what, not on, body).
    pub fn page(&self, key: &str, out: &mut Vec<PageRule>) {
        let Ok(mut q) = self.db.prepare_cached("SELECT what, off, body FROM page WHERE key = ?1") else { return };
        let rows = q.query_map([key], |r| Ok((r.get::<_, u8>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?)));
        for (what, off, body) in rows.into_iter().flatten().flatten() {
            let what = match what {
                0 => What::Hide,
                1 => What::Unhide,
                2 => What::Inject,
                _ => What::DontInject,
            };
            out.push(PageRule { what, on: Vec::new(), off: off.split(',').filter(|o| !o.is_empty()).map(str::to_owned).collect(), body });
        }
    }
}
