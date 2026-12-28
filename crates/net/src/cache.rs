// SPDX-License-Identifier: AGPL-3.0-or-later
//! The HTTP cache (RFC 9111, as a private cache).
//!
//! What a site loads is kept apart by the page in the tab, so nobody can
//! tell from a cached file where else someone has been. A little is held in
//! memory; the rest goes to a [`Disk`], if the program sets one. Answers
//! taken from here pass the same checks (CORS, policies, types) as new ones.

use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::mpsc::{sync_channel, SyncSender};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use url::Url;

use crate::isolation::Head;
use crate::Dest;

/// How a request uses the cache (as in `fetch(url, {cache})`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Use {
    #[default]
    Default,
    /// Neither read nor written.
    NoStore,
    /// Not read, but written.
    Reload,
    /// Ask the server whether what is here is still good.
    NoCache,
    /// Whatever is here, however old.
    Force,
    /// The same, and nothing from the server.
    Only,
}

thread_local! {
    static USE: Cell<Use> = const { Cell::new(Use::Default) };
}

/// How this thread's requests use the cache. Returns what held before.
pub fn enter(u: Use) -> Use {
    USE.with(|c| c.replace(u))
}

pub fn current() -> Use {
    USE.with(Cell::get)
}

/// The largest answer kept.
pub(crate) const MAX_ENTRY: usize = 24 << 20;
/// Larger ones are not held in memory if there is a disk.
const MAX_BOTH: usize = 512 << 10;
const DAY: u64 = 86400;

pub(crate) struct Entry {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    /// What the request said for the headers `Vary` names.
    vary: Vec<(String, String)>,
    /// When it came, in seconds since 1970.
    at: u64,
    pub body: Arc<[u8]>,
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// The seconds since 1970 of "Sun, 06 Nov 1994 08:49:37 GMT".
fn http_date(s: &str) -> Option<u64> {
    let w: Vec<&str> = s.split([' ', ',', '-', ':']).filter(|p| !p.is_empty()).collect();
    let [_, d, m, y, h, min, sec, ..] = w[..] else { return None };
    let month = ["jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec"].iter().position(|n| m.eq_ignore_ascii_case(n))? as i64 + 1;
    let n = |s: &str| s.parse::<i64>().ok().filter(|v| *v >= 0);
    let (d, y, h, min, sec) = (n(d)?, n(y)?, n(h)?, n(min)?, n(sec)?);
    if !(1970..9999).contains(&y) || !(1..=31).contains(&d) || h > 23 || min > 59 || sec > 60 {
        return None;
    }
    // Days since 1970 of a date in the Gregorian calendar, years from March.
    let (y, m) = if month <= 2 { (y - 1, month + 9) } else { (y, month - 3) };
    let days = y * 365 + y / 4 - y / 100 + y / 400 + (m * 153 + 2) / 5 + d - 1 - 719468;
    u64::try_from(days * DAY as i64 + h * 3600 + min * 60 + sec).ok()
}

fn find<'a>(headers: &'a [(String, String)], name: &'a str) -> impl Iterator<Item = &'a str> + 'a {
    headers.iter().filter(move |(k, _)| k.eq_ignore_ascii_case(name)).map(|(_, v)| v.as_str())
}

/// The value of a Cache-Control directive ("" if it has none).
fn control<'a>(headers: &'a [(String, String)], name: &str) -> Option<&'a str> {
    find(headers, "cache-control").flat_map(|v| v.split(',')).find_map(|d| {
        let (k, v) = d.split_once('=').unwrap_or((d, ""));
        k.trim().eq_ignore_ascii_case(name).then(|| v.trim().trim_matches('"'))
    })
}

/// How long an answer is good for, in seconds; None if it does not say and
/// nothing can be guessed.
fn lifetime(status: u16, h: &[(String, String)], at: u64) -> Option<u64> {
    if control(h, "no-cache").is_some() || (find(h, "cache-control").next().is_none() && find(h, "pragma").any(|v| v.to_ascii_lowercase().contains("no-cache"))) {
        return Some(0);
    }
    if let Some(v) = control(h, "max-age") {
        return Some(v.parse().unwrap_or(0));
    }
    let date = find(h, "date").next().and_then(http_date).unwrap_or(at);
    if let Some(v) = find(h, "expires").next() {
        return Some(http_date(v).map_or(0, |e| e.saturating_sub(date)));
    }
    if !matches!(status, 200 | 203 | 301 | 308 | 404 | 410) {
        return None;
    }
    if matches!(status, 301 | 308) {
        return Some(DAY);
    }
    // A tenth of the time it has not changed, as others do.
    find(h, "last-modified").next().and_then(http_date).map(|m| (date.saturating_sub(m) / 10).min(DAY))
}

impl Entry {
    pub fn fresh(&self) -> bool {
        let age = find(&self.headers, "age").next().and_then(|a| a.trim().parse::<u64>().ok()).unwrap_or(0) + now().saturating_sub(self.at);
        lifetime(self.status, &self.headers, self.at).is_some_and(|l| age < l)
    }

    /// The headers that ask whether it is still good.
    pub fn validators(&self) -> Vec<(&'static str, String)> {
        let one = |n: &str| find(&self.headers, n).next().map(str::to_owned);
        let mut out = Vec::new();
        out.extend(one("etag").map(|v| ("If-None-Match", v)));
        out.extend(one("last-modified").map(|v| ("If-Modified-Since", v)));
        out
    }

    /// The server said (304) it is, with new headers.
    pub fn renewed(&self, head: &Head) -> Entry {
        let new: Vec<_> = head.headers.iter().filter(|(k, _)| !matches!(k.as_str(), "content-length" | "content-encoding" | "content-range" | "content-type" | "set-cookie" | "set-cookie2")).cloned().collect();
        let mut headers: Vec<_> = self.headers.iter().filter(|(k, _)| k != "age" && !new.iter().any(|(n, _)| n == k)).cloned().collect();
        headers.extend(new);
        Entry { status: self.status, headers, vary: self.vary.clone(), at: now(), body: self.body.clone() }
    }

    fn size(&self) -> usize {
        self.body.len() + self.headers.iter().chain(&self.vary).map(|(k, v)| k.len() + v.len() + 48).sum::<usize>() + 200
    }

    fn encode(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(self.size());
        out.extend_from_slice(&self.at.to_le_bytes());
        out.extend_from_slice(&self.status.to_le_bytes());
        for list in [&self.headers, &self.vary] {
            out.extend_from_slice(&(list.len() as u32).to_le_bytes());
            for s in list.iter().flat_map(|(k, v)| [k, v]) {
                out.extend_from_slice(&(s.len() as u32).to_le_bytes());
                out.extend_from_slice(s.as_bytes());
            }
        }
        out.extend_from_slice(&self.body);
        out
    }

    fn decode(b: &[u8]) -> Option<Entry> {
        let mut b = b;
        let mut take = |n: usize| {
            let (x, rest) = (b.get(..n)?, b.get(n..)?);
            b = rest;
            Some(x)
        };
        let at = u64::from_le_bytes(take(8)?.try_into().ok()?);
        let status = u16::from_le_bytes(take(2)?.try_into().ok()?);
        let mut lists = [Vec::new(), Vec::new()];
        for l in &mut lists {
            for _ in 0..u32::from_le_bytes(take(4)?.try_into().ok()?) {
                let mut s = || {
                    let n = u32::from_le_bytes(take(4)?.try_into().ok()?) as usize;
                    String::from_utf8(take(n)?.to_vec()).ok()
                };
                l.push((s()?, s()?));
            }
        }
        let [headers, vary] = lists;
        Some(Entry { status, headers, vary, at, body: b.into() })
    }
}

// --- where it is kept -----------------------------------------------------------

/// A folder for entries, which are sealed before they are written.
pub struct Disk {
    pub dir: PathBuf,
    /// The most it may take, in bytes.
    pub limit: u64,
    /// The file name for a key: says nothing about it to others.
    pub name: Box<dyn Fn(&str) -> String + Send + Sync>,
    /// Encrypt what is in the file of that name.
    pub seal: Box<dyn Fn(&str, &[u8]) -> Option<Vec<u8>> + Send + Sync>,
    pub open: Box<dyn Fn(&str, &[u8]) -> Option<Vec<u8>> + Send + Sync>,
}

struct Held {
    entry: Arc<Entry>,
    used: u64,
}

struct Store {
    held: HashMap<String, Held>,
    bytes: usize,
    limit: usize,
    /// Counts up with every use.
    clock: u64,
    disk: Option<(Arc<Disk>, SyncSender<Job>)>,
}

enum Job {
    Write(String, Arc<Entry>),
    Remove(String),
    Used(String),
    /// Tell when all before it is done.
    Done(SyncSender<()>),
}

fn store() -> MutexGuard<'static, Store> {
    static S: OnceLock<Mutex<Store>> = OnceLock::new();
    S.get_or_init(|| Mutex::new(Store { held: HashMap::new(), bytes: 0, limit: 16 << 20, clock: 0, disk: None })).lock().unwrap_or_else(|e| e.into_inner())
}

impl Store {
    fn drop_key(&mut self, key: &str) {
        if let Some(h) = self.held.remove(key) {
            self.bytes -= h.entry.size();
        }
    }

    fn hold(&mut self, key: &str, entry: Arc<Entry>) {
        self.drop_key(key);
        let size = entry.size();
        if size > self.limit / 4 || (size > MAX_BOTH && self.disk.is_some()) {
            return;
        }
        self.clock += 1;
        self.bytes += size;
        self.held.insert(key.to_owned(), Held { entry, used: self.clock });
        self.shrink(self.limit);
    }

    fn shrink(&mut self, to: usize) {
        while self.bytes > to {
            let Some(oldest) = self.held.iter().min_by_key(|(_, h)| h.used).map(|(k, _)| k.clone()) else { break };
            self.drop_key(&oldest);
        }
    }

    fn tell(&self, job: Job) {
        // A disk that cannot keep up is not waited for.
        if let Some((_, tx)) = &self.disk {
            let _ = tx.try_send(job);
        }
    }
}

/// The most held in memory, in bytes.
pub fn set_memory(limit: usize) {
    let mut s = store();
    s.limit = limit;
    s.shrink(limit);
}

/// Let go of what is held in memory.
pub fn trim() {
    store().shrink(0);
}

/// Keep entries in `disk` from now on; None: in memory only, starting over.
pub fn set_disk(disk: Option<Disk>) {
    flush();
    let mut s = store();
    s.shrink(0);
    s.disk = disk.and_then(|d| {
        let d = Arc::new(d);
        let (tx, rx) = sync_channel(64);
        let disk = d.clone();
        std::thread::Builder::new().name("raccoon-cache".into()).stack_size(256 << 10).spawn(move || keep(&disk, &rx)).ok()?;
        Some((d, tx))
    });
}

/// Wait until everything is written.
pub fn flush() {
    let tx = store().disk.as_ref().map(|(_, tx)| tx.clone());
    if let Some(tx) = tx {
        let (done, wait) = sync_channel(1);
        if tx.send(Job::Done(done)).is_ok() {
            let _ = wait.recv_timeout(Duration::from_secs(10));
        }
    }
}

/// Forget everything, also on the disk.
pub fn clear() {
    flush();
    let mut s = store();
    s.shrink(0);
    if let Some((d, _)) = &s.disk {
        remove_files(&d.dir);
    }
}

/// Delete the entries in a folder no [`Disk`] uses now.
pub fn remove_files(dir: &std::path::Path) {
    for (p, ..) in files(dir) {
        let _ = std::fs::remove_file(p);
    }
}

/// Path, size and last use of the entries in a folder.
fn files(dir: &std::path::Path) -> Vec<(PathBuf, u64, SystemTime)> {
    let list = std::fs::read_dir(dir).into_iter().flatten().flatten();
    list.filter(|f| f.path().extension().is_some_and(|e| e == "entry" || e == "part"))
        .filter_map(|f| {
            let m = f.metadata().ok()?;
            Some((f.path(), m.len(), m.modified().unwrap_or(UNIX_EPOCH)))
        })
        .collect()
}

/// The thread that writes.
fn keep(d: &Disk, rx: &std::sync::mpsc::Receiver<Job>) {
    let _ = std::fs::create_dir_all(&d.dir);
    let path = |name: &str| d.dir.join(format!("{name}.entry"));
    let mut total: u64 = files(&d.dir).iter().map(|f| f.1).sum();
    let mut touched = HashSet::new();
    while let Ok(job) = rx.recv() {
        match job {
            Job::Write(key, e) => {
                let name = (d.name)(&key);
                let Some(data) = (d.seal)(&name, &e.encode()) else { continue };
                drop(e);
                let (part, to) = (d.dir.join(format!("{name}.part")), path(&name));
                let before = std::fs::metadata(&to).map_or(0, |m| m.len());
                if std::fs::write(&part, &data).and_then(|()| std::fs::rename(&part, &to)).is_err() {
                    let _ = std::fs::remove_file(&part);
                    continue;
                }
                total = (total + data.len() as u64).saturating_sub(before);
                if total > d.limit {
                    // Down to nine tenths, the least recently used first.
                    let mut all = files(&d.dir);
                    all.sort_by_key(|f| f.2);
                    total = all.iter().map(|f| f.1).sum();
                    for (p, size, _) in all {
                        if total <= d.limit / 10 * 9 {
                            break;
                        }
                        if std::fs::remove_file(p).is_ok() {
                            total -= size;
                        }
                    }
                }
            }
            Job::Remove(key) => {
                let p = path(&(d.name)(&key));
                let size = std::fs::metadata(&p).map_or(0, |m| m.len());
                if std::fs::remove_file(p).is_ok() {
                    total = total.saturating_sub(size);
                }
            }
            Job::Used(key) => {
                // Once a session will do.
                if touched.insert(key.clone()) {
                    if let Ok(f) = std::fs::File::options().append(true).open(path(&(d.name)(&key))) {
                        let _ = f.set_modified(SystemTime::now());
                    }
                }
            }
            Job::Done(tx) => drop(tx.send(())),
        }
    }
}

// --- for requests ---------------------------------------------------------------

/// One request's place in the cache.
pub(crate) struct Slot {
    key: String,
    pub how: Use,
}

/// The slot for a request of `url` for `page`; None if it is not cached.
pub(crate) fn slot(url: &Url, page: Option<&Url>, dest: Dest, method: &str, has_body: bool, headers: &[(String, String)], cors: bool, credentials: bool) -> Option<Slot> {
    let special = |k: &str| matches!(k.to_ascii_lowercase().as_str(), "range" | "authorization" | "if-none-match" | "if-modified-since" | "if-match" | "if-unmodified-since" | "if-range");
    let how = current();
    if method != "GET" || has_body || how == Use::NoStore || dest == Dest::Media || headers.iter().any(|(k, _)| special(k)) {
        return None;
    }
    let how = match how {
        Use::Default if headers.iter().any(|(k, v)| (k.eq_ignore_ascii_case("cache-control") || k.eq_ignore_ascii_case("pragma")) && v.contains("no-cache")) => Use::NoCache,
        Use::Default if headers.iter().any(|(k, v)| k.eq_ignore_ascii_case("cache-control") && v.contains("no-store")) => return None,
        h => h,
    };
    Some(Slot { key: key(url, page, dest, cors, credentials), how })
}

fn key(url: &Url, page: Option<&Url>, dest: Dest, cors: bool, credentials: bool) -> String {
    let site = |u: &Url| format!("{}://{}", u.scheme(), u.host_str().map_or("", crate::isolation::registrable));
    // The page in the tab; a page there is its own.
    let top = if dest == Dest::Document { site(url) } else { crate::embedding().last().or(page).map_or(String::new(), site) };
    let mut u = url.clone();
    u.set_fragment(None);
    format!("{top} {} {} {} {u}", dest.navigates() as u8, cors as u8, credentials as u8)
}

/// A request that changes something was answered: what `url` gave before is old.
pub(crate) fn outdate(url: &Url, page: Option<&Url>) {
    for dest in [Dest::Document, Dest::Frame, Dest::Empty] {
        for i in 0..4 {
            let key = key(url, page, dest, i & 1 != 0, i & 2 != 0);
            let mut s = store();
            s.drop_key(&key);
            s.tell(Job::Remove(key));
        }
    }
}

impl Slot {
    /// What is here for a request that says `said(header)`.
    pub fn find(&self, said: impl Fn(&str) -> String) -> Option<Arc<Entry>> {
        if self.how == Use::Reload {
            return None;
        }
        let (held, disk) = {
            let mut s = store();
            s.clock += 1;
            let clock = s.clock;
            let held = s.held.get_mut(&self.key).map(|h| {
                h.used = clock;
                h.entry.clone()
            });
            (held, s.disk.as_ref().map(|d| d.0.clone()))
        };
        let known = held.is_some();
        let e = held.or_else(|| {
            let d = disk.as_ref()?;
            let name = (d.name)(&self.key);
            let data = std::fs::read(d.dir.join(format!("{name}.entry"))).ok()?;
            Entry::decode(&(d.open)(&name, &data)?).map(Arc::new)
        })?;
        if e.vary.iter().any(|(k, v)| said(k) != *v) {
            return None;
        }
        let mut s = store();
        s.tell(Job::Used(self.key.clone()));
        if !known {
            s.hold(&self.key, e.clone());
        }
        Some(e)
    }

    /// Keep an answer, if it may be.
    pub fn keep(&self, head: &Head, said: impl Fn(&str) -> String, body: &[u8]) {
        let vary: Vec<String> = find(&head.headers, "vary").flat_map(|v| v.split(',')).map(|v| v.trim().to_ascii_lowercase()).filter(|v| !v.is_empty() && v != "accept-encoding").collect();
        let h = &head.headers;
        let entry = Entry {
            status: head.status,
            headers: h.iter().filter(|(k, _)| !k.starts_with("set-cookie")).cloned().collect(),
            vary: vary.iter().map(|k| (k.clone(), said(k))).collect(),
            at: now(),
            body: body.into(),
        };
        let lasts = lifetime(head.status, h, entry.at);
        let useful = lasts.is_some_and(|l| l > 0) || (head.status == 200 && !entry.validators().is_empty());
        let whole = head.status != 206 && head.status < 500 && head.status != 304;
        if !useful || !whole || control(h, "no-store").is_some() || vary.iter().any(|v| v == "*") || body.len() > MAX_ENTRY {
            let mut s = store();
            s.drop_key(&self.key);
            s.tell(Job::Remove(self.key.clone()));
            return;
        }
        self.put(entry);
    }

    pub fn put(&self, entry: Entry) -> Arc<Entry> {
        let entry = Arc::new(entry);
        let mut s = store();
        s.hold(&self.key, entry.clone());
        s.tell(Job::Write(self.key.clone(), entry.clone()));
        entry
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn h(l: &[(&str, &str)]) -> Vec<(String, String)> {
        l.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect()
    }

    #[test]
    fn dates() {
        assert_eq!(http_date("Sun, 06 Nov 1994 08:49:37 GMT"), Some(784111777));
        assert_eq!(http_date("Thu, 01 Jan 1970 00:00:00 GMT"), Some(0));
        assert_eq!(http_date("Thu, 29 Feb 2024 12:00:00 GMT"), Some(1709208000));
        assert_eq!((http_date("0"), http_date("-1"), http_date("")), (None, None, None));
    }

    #[test]
    fn lifetimes() {
        let l = |s, x: &[(&str, &str)]| lifetime(s, &h(x), 1_000_000);
        assert_eq!(l(200, &[("cache-control", "public, Max-Age=60"), ("expires", "0")]), Some(60));
        assert_eq!(l(200, &[("cache-control", "no-cache, max-age=60")]), Some(0));
        assert_eq!(l(200, &[("pragma", "no-cache"), ("last-modified", "Thu, 01 Jan 1970 00:00:00 GMT")]), Some(0));
        assert_eq!(l(200, &[("date", "Sun, 06 Nov 1994 08:49:37 GMT"), ("expires", "Sun, 06 Nov 1994 08:50:37 GMT")]), Some(60));
        assert_eq!(l(200, &[("expires", "-1")]), Some(0));
        assert_eq!(l(200, &[("last-modified", "Thu, 01 Jan 1970 00:00:00 GMT")]), Some(DAY));
        assert_eq!((l(200, &[]), l(302, &[]), l(301, &[])), (None, None, Some(DAY)));
    }

    #[test]
    fn entries_survive_encoding() {
        let e = Entry { status: 203, headers: h(&[("a", "b"), ("c", "é")]), vary: h(&[("origin", "x")]), at: 77, body: vec![1, 2, 0, 3].into() };
        let d = Entry::decode(&e.encode()).unwrap();
        assert_eq!((d.status, d.at, &d.headers, &d.vary, &d.body), (e.status, e.at, &e.headers, &e.vary, &e.body));
        assert!(Entry::decode(&e.encode()[..20]).is_none() && Entry::decode(&[]).is_none());
    }
}
