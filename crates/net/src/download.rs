// SPDX-License-Identifier: AGPL-3.0-or-later
//! Files saved to disk. A body is written as it arrives and never held in
//! memory, so a large file costs a board with 512 MB no more than a small one.
//!
//! Off until the browser calls [`enable`]: a program that embeds a page, and
//! headless runs, never write files a site sends.

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};

use crate::{Request, Url};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum State {
    Running,
    Done,
    Failed(String),
    Cancelled,
}

#[derive(Debug, Clone)]
pub struct Item {
    pub id: u64,
    pub url: String,
    /// Where the finished file is (or will be).
    pub path: PathBuf,
    pub received: u64,
    /// As announced by the server, if it did.
    pub total: Option<u64>,
    pub state: State,
}

impl Item {
    pub fn name(&self) -> String {
        self.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
    }
}

struct Entry {
    item: Item,
    cancel: Arc<AtomicBool>,
}

type Changed = Box<dyn Fn(&Item) + Send + Sync>;

/// A page that keeps starting downloads fills the disk no faster than this.
const MAX_RUNNING: usize = 10;
/// How often a running download reports that it got further.
const REPORT: Duration = Duration::from_millis(500);

fn target() -> &'static OnceLock<(PathBuf, Changed)> {
    static T: OnceLock<(PathBuf, Changed)> = OnceLock::new();
    &T
}

fn entries() -> MutexGuard<'static, Vec<Entry>> {
    static L: Mutex<Vec<Entry>> = Mutex::new(Vec::new());
    L.lock().unwrap_or_else(|e| e.into_inner())
}

/// Save files into `dir` from now on. `changed` hears of every step, on the
/// thread of the download.
pub fn enable(dir: PathBuf, changed: impl Fn(&Item) + Send + Sync + 'static) {
    let _ = target().set((dir, Box::new(changed)));
}

pub fn enabled() -> bool {
    target().get().is_some()
}

/// The newest first.
pub fn list() -> Vec<Item> {
    entries().iter().rev().map(|e| e.item.clone()).collect()
}

pub fn running() -> usize {
    entries().iter().filter(|e| e.item.state == State::Running).count()
}

pub fn cancel(id: u64) {
    if let Some(e) = entries().iter().find(|e| e.item.id == id) {
        e.cancel.store(true, Ordering::Relaxed);
    }
}

/// Take finished downloads off the list; the files stay.
pub fn clear() {
    entries().retain(|e| e.item.state == State::Running);
}

/// Whether an answer to a navigation is a file to keep rather than a page:
/// the server says so, or it is of a kind that cannot be shown.
pub(crate) fn wanted(url: &Url, content_type: &str, disposition: Option<&str>) -> bool {
    if disposition.is_some_and(|d| d.trim_start().get(..10).is_some_and(|s| s.eq_ignore_ascii_case("attachment"))) {
        return true;
    }
    let mime = content_type.split(';').next().unwrap_or("").trim().to_ascii_lowercase();
    // A template sent without its type is still a page (see pug.rs).
    if mime.is_empty() || url.path().ends_with(".pug") {
        return false;
    }
    let shown = ["text/", "image/", "audio/", "video/"].iter().any(|p| mime.starts_with(p))
        || ["json", "javascript", "xml"].iter().any(|s| mime.ends_with(s));
    !shown || matches!(mime.as_str(), "text/csv" | "text/calendar" | "text/vcard")
}

/// The file name from a `Content-Disposition` header.
pub(crate) fn disposition_name(header: &str) -> Option<String> {
    let mut plain = None;
    // Split at semicolons outside of quotes.
    let mut parts = vec![String::new()];
    let (mut quoted, mut escaped) = (false, false);
    for c in header.chars() {
        match c {
            _ if escaped => escaped = false,
            '\\' if quoted => {
                escaped = true;
                continue;
            }
            '"' => {
                quoted = !quoted;
                continue;
            }
            ';' if !quoted => {
                parts.push(String::new());
                continue;
            }
            _ => {}
        }
        parts.last_mut().unwrap().push(c);
    }
    for p in &parts[1..] {
        let Some((k, v)) = p.split_once('=') else { continue };
        match k.trim().to_ascii_lowercase().as_str() {
            // filename*=UTF-8''na%C3%AFve.txt wins.
            "filename*" => {
                let mut it = v.trim().splitn(3, '\'');
                let (cs, _, name) = (it.next()?, it.next(), it.next());
                if let Some(name) = name {
                    let bytes = crate::percent_decode(name);
                    let (text, _, _) = encoding_rs::Encoding::for_label(cs.as_bytes()).unwrap_or(encoding_rs::UTF_8).decode(&bytes);
                    return Some(text.into_owned());
                }
            }
            "filename" => plain = Some(v.trim().to_owned()),
            _ => {}
        }
    }
    plain.filter(|n| !n.is_empty())
}

/// A name that is safe as a file in the download folder: no path, nothing
/// hidden, nothing a file system would refuse.
fn safe_name(name: &str) -> String {
    let last = name.rsplit(['/', '\\']).next().unwrap_or("");
    let mut out: String = last
        .chars()
        .filter(|c| !c.is_control() && !matches!(*c, '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}'))
        .map(|c| if matches!(c, '<' | '>' | ':' | '"' | '|' | '?' | '*') { '_' } else { c })
        .collect();
    out = out.trim_start_matches(['.', ' ']).trim_end_matches(['.', ' ']).to_owned();
    // Keep the extension when a long name is cut.
    while out.len() > 180 {
        let cut = out.rfind('.').filter(|&d| d > 0 && out.len() - d < 20).unwrap_or(out.len());
        let Some((i, _)) = out[..cut].char_indices().next_back() else { break };
        out.remove(i);
    }
    let stem = out.split('.').next().unwrap_or("").to_ascii_uppercase();
    let device = matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL") || (stem.len() == 4 && (stem.starts_with("COM") || stem.starts_with("LPT")) && stem.ends_with(|c: char| c.is_ascii_digit()));
    match out.as_str() {
        "" => "download".into(),
        _ if device => format!("_{out}"),
        _ => out,
    }
}

fn extension_for(mime: &str) -> &'static str {
    match mime.split(';').next().unwrap_or("").trim().to_ascii_lowercase().as_str() {
        "application/pdf" => "pdf",
        "application/zip" => "zip",
        "application/json" => "json",
        "text/plain" => "txt",
        "text/html" => "html",
        "text/csv" => "csv",
        "image/png" => "png",
        "image/jpeg" => "jpg",
        "image/gif" => "gif",
        "image/webp" => "webp",
        "image/svg+xml" => "svg",
        "video/mp4" => "mp4",
        "video/webm" => "webm",
        "audio/mpeg" => "mp3",
        _ => "",
    }
}

/// What to call the file: the server's name, else the end of the address.
pub(crate) fn name_for(url: &Url, content_type: &str, asked: Option<&str>) -> String {
    let from_url = || match url.scheme() {
        "http" | "https" | "file" => {
            let last = url.path().rsplit('/').next().unwrap_or("");
            String::from_utf8_lossy(&crate::percent_decode(last)).into_owned()
        }
        _ => String::new(),
    };
    let name = safe_name(&asked.map(str::to_owned).filter(|n| !n.trim().is_empty()).unwrap_or_else(from_url));
    match extension_for(content_type) {
        ext if !ext.is_empty() && !name.contains('.') => format!("{name}.{ext}"),
        _ => name,
    }
}

/// "name.ext", or "name (1).ext" when that is taken.
fn numbered(dir: &Path, name: &str, n: u32) -> PathBuf {
    if n == 0 {
        return dir.join(name);
    }
    match name.rsplit_once('.').filter(|(s, _)| !s.is_empty()) {
        Some((stem, ext)) => dir.join(format!("{stem} ({n}).{ext}")),
        None => dir.join(format!("{name} ({n})")),
    }
}

fn update(id: u64, f: impl FnOnce(&mut Item)) {
    let item = {
        let mut l = entries();
        let Some(e) = l.iter_mut().find(|e| e.item.id == id) else { return };
        f(&mut e.item);
        e.item.clone()
    };
    if let Some((_, changed)) = target().get() {
        changed(&item);
    }
}

/// Put a file made here (a printed page) into the download folder.
pub fn save_bytes(url: &Url, name: &str, data: Vec<u8>) -> Result<(), String> {
    save(url, name, Some(data.len() as u64), std::io::Cursor::new(data)).map(drop)
}

/// Write `body` into the download folder on a thread of its own.
pub(crate) fn save(url: &Url, name: &str, total: Option<u64>, body: impl Read + Send + 'static) -> Result<u64, String> {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    let (dir, _) = target().get().ok_or("downloads are off")?;
    let cancel = Arc::new(AtomicBool::new(false));
    let id = NEXT.fetch_add(1, Ordering::Relaxed);
    {
        let mut l = entries();
        if l.iter().filter(|e| e.item.state == State::Running).count() >= MAX_RUNNING {
            return Err("too many downloads at once".into());
        }
        // Names of running downloads are taken as well.
        let path = (0..)
            .map(|n| numbered(dir, name, n))
            .find(|p| !p.exists() && !l.iter().any(|e| e.item.state == State::Running && e.item.path == *p))
            .unwrap();
        let mut shown = url.clone();
        let _ = shown.set_password(None);
        let shown = if matches!(url.scheme(), "data" | "blob") { format!("{}:", url.scheme()) } else { shown.to_string() };
        l.push(Entry { item: Item { id, url: shown, path, received: 0, total, state: State::Running }, cancel: cancel.clone() });
    }
    let dir = dir.clone();
    let run = move || {
        let r = write_file(id, &dir, total, body, &cancel);
        update(id, |i| {
            i.state = match r {
                Ok(path) => {
                    i.path = path;
                    State::Done
                }
                Err(_) if cancel.load(Ordering::Relaxed) => State::Cancelled,
                Err(e) => State::Failed(e),
            }
        });
    };
    update(id, |_| {});
    std::thread::Builder::new().name("raccoon-download".into()).spawn(run).map_err(|e| e.to_string())?;
    Ok(id)
}

fn write_file(id: u64, dir: &Path, total: Option<u64>, mut body: impl Read, cancel: &AtomicBool) -> Result<PathBuf, String> {
    let path = entries().iter().find(|e| e.item.id == id).map(|e| e.item.path.clone()).ok_or("gone")?;
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let mut part = path.clone().into_os_string();
    part.push(format!(".{}.part", std::process::id()));
    let part = PathBuf::from(part);
    let got = (|| {
        let mut f = std::fs::OpenOptions::new().write(true).create_new(true).open(&part).map_err(|e| e.to_string())?;
        let mut buf = vec![0u8; 64 * 1024];
        let (mut n, mut told) = (0u64, Instant::now());
        loop {
            if cancel.load(Ordering::Relaxed) {
                return Err("cancelled".into());
            }
            let k = match body.read(&mut buf) {
                Ok(k) => k,
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(e) => return Err(e.to_string()),
            };
            if k == 0 {
                break;
            }
            f.write_all(&buf[..k]).map_err(|e| e.to_string())?;
            n += k as u64;
            if told.elapsed() >= REPORT {
                told = Instant::now();
                update(id, |i| i.received = n);
            }
        }
        f.flush().map_err(|e| e.to_string())?;
        if total.is_some_and(|t| n < t) {
            return Err("the connection was lost".into());
        }
        update(id, |i| i.received = n);
        // Never over a file that appeared meanwhile.
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        for k in 0.. {
            let to = if k == 0 { path.clone() } else { numbered(dir, &name, k) };
            match std::fs::OpenOptions::new().write(true).create_new(true).open(&to) {
                Ok(_) => {
                    std::fs::rename(&part, &to).map_err(|e| e.to_string())?;
                    return Ok(to);
                }
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(e.to_string()),
            }
        }
        unreachable!()
    })();
    if got.is_err() {
        let _ = std::fs::remove_file(&part);
    }
    got
}

/// Save what `req` asks for (a link with `download`, "Save link as").
/// `blob:` and `data:` are read at once, as pages drop their blobs right
/// after the click.
pub fn start(mut req: Request, name: Option<String>) -> Result<(), String> {
    if !enabled() {
        return Err("downloads are off".into());
    }
    if matches!(req.url.scheme(), "blob" | "data") {
        let r = crate::request(&req)?;
        let name = name_for(&req.url, &r.content_type, name.as_deref());
        let n = r.body.len() as u64;
        return save(&req.url, &name, Some(n), std::io::Cursor::new(r.body)).map(|_| ());
    }
    if !matches!(req.url.scheme(), "http" | "https") {
        return Err(format!("cannot save {}: addresses", req.url.scheme()));
    }
    req.dest = crate::Dest::Document;
    let watch = crate::watcher();
    std::thread::Builder::new()
        .name("raccoon-download".into())
        .spawn(move || {
            crate::watch(watch);
            SAVE_AS.with(|s| *s.borrow_mut() = Some(name));
            let url = req.url.clone();
            let failed = match crate::request(&req) {
                Ok(r) if r.download.is_some() => None,
                Ok(r) => Some(format!("the server answered {}", r.status)),
                Err(e) => Some(e),
            };
            if let Some(e) = failed {
                eprintln!("raccoon: cannot download {url}: {e}");
                if let Ok(id) = save(&url, &name_for(&url, "", None), None, Failing(e)) {
                    let _ = id;
                }
            }
        })
        .map(|_| ())
        .map_err(|e| e.to_string())
}

/// Puts a request that got no answer on the list, with the reason.
struct Failing(String);

impl Read for Failing {
    fn read(&mut self, _: &mut [u8]) -> std::io::Result<usize> {
        Err(std::io::Error::other(self.0.clone()))
    }
}

thread_local! {
    /// Set on a thread whose request is to be saved whatever it is; holds
    /// the name to use, if there is a wish.
    static SAVE_AS: std::cell::RefCell<Option<Option<String>>> = const { std::cell::RefCell::new(None) };
}

/// Asked for every answer to a navigation: the name to save it under, or
/// None to show it.
pub(crate) fn name_if_wanted(url: &Url, content_type: &str, disposition: Option<&str>) -> Option<String> {
    if !enabled() {
        return None;
    }
    let forced = SAVE_AS.with(|s| s.borrow().clone());
    if forced.is_none() && !wanted(url, content_type, disposition) {
        return None;
    }
    let server = disposition.and_then(disposition_name);
    Some(name_for(url, content_type, server.or(forced.flatten()).as_deref()))
}

/// The user's download folder.
pub fn default_dir() -> Option<PathBuf> {
    #[cfg(windows)]
    {
        return std::env::var_os("USERPROFILE").map(|h| PathBuf::from(h).join("Downloads"));
    }
    #[allow(unreachable_code)]
    {
        let home = PathBuf::from(std::env::var_os("HOME").filter(|h| !h.is_empty())?);
        let config = std::env::var_os("XDG_CONFIG_HOME").filter(|x| !x.is_empty()).map(PathBuf::from).unwrap_or_else(|| home.join(".config"));
        let named = std::fs::read_to_string(config.join("user-dirs.dirs")).ok().and_then(|t| {
            let v = t.lines().find_map(|l| l.trim().strip_prefix("XDG_DOWNLOAD_DIR="))?.trim().trim_matches('"').to_owned();
            Some(match v.strip_prefix("$HOME") {
                Some(rest) => home.join(rest.trim_start_matches('/')),
                None => PathBuf::from(v),
            })
        });
        // Set to the home folder itself: there is none.
        Some(named.filter(|p| p.is_absolute() && *p != home && p != &home.join("")).unwrap_or_else(|| home.join("Downloads")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn u(s: &str) -> Url {
        Url::parse(s).unwrap()
    }

    #[test]
    fn names() {
        assert_eq!(disposition_name("attachment; filename=\"a;b \\\"c\\\".txt\"").as_deref(), Some("a;b \"c\".txt"));
        assert_eq!(disposition_name("attachment; filename=x.txt; filename*=UTF-8''na%C3%AFve%20one.txt").as_deref(), Some("naïve one.txt"));
        assert_eq!(disposition_name("attachment"), None);
        assert_eq!(safe_name("../../.bashrc"), "bashrc");
        assert_eq!(safe_name("C:\\x\\con.txt"), "_con.txt");
        assert_eq!(safe_name("a\u{202e}gpj.exe"), "agpj.exe");
        assert_eq!(safe_name("..."), "download");
        let long = safe_name(&format!("{}.tar.gz", "ä".repeat(300)));
        assert!(long.len() <= 180 && long.ends_with(".gz"), "{long}");
        assert_eq!(name_for(&u("https://a.b/x/my%20file.zip?q=1"), "application/zip", None), "my file.zip");
        assert_eq!(name_for(&u("https://a.b/get"), "application/pdf", None), "get.pdf");
        assert_eq!(name_for(&u("https://a.b/"), "application/pdf", None), "download.pdf");
        assert_eq!(name_for(&u("blob:https://a.b/123"), "text/plain", Some("n.log")), "n.log");
    }

    #[test]
    fn what_is_saved() {
        let page = u("https://a.b/x");
        for t in ["text/html", "image/png", "application/json; charset=utf-8", "image/svg+xml", "", "video/webm"] {
            assert!(!wanted(&page, t, None), "{t}");
            assert!(!wanted(&page, t, Some("inline; filename=x")), "{t}");
        }
        assert!(wanted(&page, "text/html", Some("Attachment; filename=x.html")));
        assert!(wanted(&page, "application/zip", None) && wanted(&page, "application/octet-stream", None));
        assert!(!wanted(&u("https://a.b/x.pug"), "application/octet-stream", None));
    }

    #[test]
    fn files_are_written_whole_and_never_over_others() {
        let dir = std::env::temp_dir().join(format!("raccoon-dl-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("a.bin"), b"old").unwrap();
        enable(dir.clone(), |_| {});
        let ended = |id: u64| loop {
            let i = list().into_iter().find(|i| i.id == id).unwrap();
            if i.state != State::Running {
                return i;
            }
            std::thread::sleep(Duration::from_millis(5));
        };
        let body = vec![7u8; 300_000];
        let i = ended(save(&u("https://a.b/a.bin"), "a.bin", Some(300_000), std::io::Cursor::new(body.clone())).unwrap());
        assert_eq!((i.state.clone(), i.name().as_str(), i.received), (State::Done, "a (1).bin", 300_000));
        assert_eq!(std::fs::read(&i.path).unwrap(), body);
        assert_eq!(std::fs::read(dir.join("a.bin")).unwrap(), b"old");
        // Cut short: no file is left that looks complete.
        let i = ended(save(&u("https://a.b/b.bin"), "b.bin", Some(9), std::io::Cursor::new(vec![1u8; 4])).unwrap());
        assert!(matches!(i.state, State::Failed(_)));
        // Cancelled while it runs.
        struct Endless;
        impl Read for Endless {
            fn read(&mut self, b: &mut [u8]) -> std::io::Result<usize> {
                std::thread::sleep(Duration::from_millis(2));
                b[0] = 0;
                Ok(1)
            }
        }
        let id = save(&u("https://a.b/c.bin"), "c.bin", None, Endless).unwrap();
        cancel(id);
        assert_eq!(ended(id).state, State::Cancelled);
        let mut left: Vec<_> = std::fs::read_dir(&dir).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
        left.sort();
        assert_eq!(left, ["a (1).bin", "a.bin"]);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
