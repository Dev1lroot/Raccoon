// SPDX-License-Identifier: AGPL-3.0-or-later
//! Encrypted user profiles.
//!
//! A profile is a directory under `<config>/profiles/<name>/`:
//!
//! ```text
//! profile.key   the master key, wrapped with a key derived from the
//!               user's password (Argon2id)
//! history.db    SQLite: one encrypted row per visited URL
//! bookmarks.db  SQLite: one encrypted row per bookmark
//! sites.db      SQLite: cookies and storage of sites, one row per part
//! forms.db      SQLite: saved logins and form entries, one encrypted row each
//! adblock.enc   what the user picked to be hidden, and sites left alone
//! plugins.enc   the enabled plugins and the SHA-256 of their files
//! ```
//!
//! Nothing is decrypted as a whole. Every row is sealed on its own with
//! XChaCha20-Poly1305, so opening the history page decrypts only the rows on
//! that page, and autofill decrypts only the logins of the site being
//! visited. Rows are found through keyed tags (HMAC-SHA256 of the URL or
//! site), so the files reveal neither which sites were visited nor any
//! usernames. Each row is bound to its table and tag as associated data, so
//! rows cannot be swapped between sites. The two databases are separate
//! files and are only opened when first needed.
//!
//! The master key is random. The password only unwraps it, so changing the
//! password does not rewrite any data. Keys are wiped from memory on drop.

use std::path::{Path, PathBuf};

use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{XChaCha20Poly1305, XNonce};
use hmac::{Hmac, Mac};
use rusqlite::{params, Connection, OptionalExtension};
use sha2::{Digest, Sha256};
use zeroize::{Zeroize, Zeroizing};

type HmacSha256 = Hmac<Sha256>;

const KEY_FILE: &str = "profile.key";
const KEY_MAGIC: &str = "raccoon-profile 1";
const WRAP_AAD: &[u8] = b"raccoon-profile-v1/master-key";
/// Argon2id cost. 32 MiB keeps unlocking possible on 512 MB boards while
/// still making password guessing expensive.
const KDF_MEMORY_KIB: u32 = 32 * 1024;
const KDF_PASSES: u32 = 3;
/// The most the HTTP cache of a profile takes on the disk.
const CACHE_BYTES: u64 = 128 << 20;
/// Rows scanned at most when searching history.
const SEARCH_SCAN_LIMIT: usize = 20_000;

pub fn profiles_dir() -> Option<PathBuf> {
    crate::settings::config_dir().map(|d| d.join("profiles"))
}

pub fn plugins_dir() -> Option<PathBuf> {
    crate::settings::config_dir().map(|d| d.join("plugins"))
}

pub fn valid_name(name: &str) -> bool {
    !name.is_empty() && name.len() <= 32 && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

/// Profiles that exist on disk.
pub fn list_profiles() -> Vec<String> {
    let Some(dir) = profiles_dir() else { return Vec::new() };
    let mut v: Vec<String> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.path().join(KEY_FILE).is_file())
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|n| valid_name(n))
        .collect();
    v.sort();
    v
}

pub fn exists(name: &str) -> bool {
    profiles_dir().map_or(false, |d| d.join(name).join(KEY_FILE).is_file())
}

// ----------------------------------------------------------------------
// Keys
// ----------------------------------------------------------------------

struct Keys {
    /// Seals row contents.
    record: [u8; 32],
    /// Keys the lookup tags.
    index: [u8; 32],
}

impl Drop for Keys {
    fn drop(&mut self) {
        self.record.zeroize();
        self.index.zeroize();
    }
}

impl Keys {
    fn derive(master: &[u8; 32]) -> Keys {
        let sub = |label: &[u8]| -> [u8; 32] {
            let mut m = <HmacSha256 as Mac>::new_from_slice(master).expect("hmac key");
            m.update(b"raccoon/");
            m.update(label);
            m.finalize().into_bytes().into()
        };
        Keys { record: sub(b"record"), index: sub(b"index") }
    }

    fn tag(&self, domain: &str, value: &str) -> Vec<u8> {
        let mut m = <HmacSha256 as Mac>::new_from_slice(&self.index).expect("hmac key");
        m.update(domain.as_bytes());
        m.update(&[0]);
        m.update(value.as_bytes());
        m.finalize().into_bytes().to_vec()
    }

    fn seal(&self, aad: &[u8], fields: &[&str]) -> Result<Vec<u8>, String> {
        self.seal_bytes(aad, &Zeroizing::new(encode_fields(fields)))
    }

    fn seal_bytes(&self, aad: &[u8], plain: &[u8]) -> Result<Vec<u8>, String> {
        let cipher = XChaCha20Poly1305::new((&self.record).into());
        let mut nonce = [0u8; 24];
        getrandom::getrandom(&mut nonce).map_err(|e| e.to_string())?;
        let ct = cipher.encrypt(XNonce::from_slice(&nonce), Payload { msg: plain, aad }).map_err(|_| "encryption failed".to_string())?;
        let mut out = nonce.to_vec();
        out.extend_from_slice(&ct);
        Ok(out)
    }

    fn open(&self, aad: &[u8], data: &[u8]) -> Option<Vec<String>> {
        decode_fields(&Zeroizing::new(self.open_bytes(aad, data)?))
    }

    fn open_bytes(&self, aad: &[u8], data: &[u8]) -> Option<Vec<u8>> {
        if data.len() < 24 + 16 {
            return None;
        }
        let cipher = XChaCha20Poly1305::new((&self.record).into());
        cipher.decrypt(XNonce::from_slice(&data[..24]), Payload { msg: &data[24..], aad }).ok()
    }
}

fn encode_fields(fields: &[&str]) -> Vec<u8> {
    let mut out = Vec::with_capacity(fields.iter().map(|f| f.len() + 4).sum());
    for f in fields {
        out.extend_from_slice(&(f.len() as u32).to_le_bytes());
        out.extend_from_slice(f.as_bytes());
    }
    out
}

fn decode_fields(mut b: &[u8]) -> Option<Vec<String>> {
    let mut v = Vec::new();
    while !b.is_empty() {
        if b.len() < 4 {
            return None;
        }
        let n = u32::from_le_bytes(b[..4].try_into().ok()?) as usize;
        b = &b[4..];
        if b.len() < n {
            return None;
        }
        v.push(String::from_utf8(b[..n].to_vec()).ok()?);
        b = &b[n..];
    }
    Some(v)
}

fn aad(table: &str, tag: &[u8]) -> Vec<u8> {
    let mut a = table.as_bytes().to_vec();
    a.push(0);
    a.extend_from_slice(tag);
    a
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn unhex(s: &str) -> Option<Vec<u8>> {
    if s.len() % 2 != 0 {
        return None;
    }
    (0..s.len()).step_by(2).map(|i| u8::from_str_radix(s.get(i..i + 2)?, 16).ok()).collect()
}

fn kek(password: &str, salt: &[u8], m: u32, t: u32) -> Result<Zeroizing<[u8; 32]>, String> {
    let params = argon2::Params::new(m, t, 1, Some(32)).map_err(|e| e.to_string())?;
    let a = argon2::Argon2::new(argon2::Algorithm::Argon2id, argon2::Version::V0x13, params);
    let mut out = Zeroizing::new([0u8; 32]);
    a.hash_password_into(password.as_bytes(), salt, out.as_mut()).map_err(|e| e.to_string())?;
    Ok(out)
}

fn write_key_file(path: &Path, password: &str, master: &[u8; 32]) -> Result<(), String> {
    let mut salt = [0u8; 16];
    let mut nonce = [0u8; 24];
    getrandom::getrandom(&mut salt).map_err(|e| e.to_string())?;
    getrandom::getrandom(&mut nonce).map_err(|e| e.to_string())?;
    let k = kek(password, &salt, KDF_MEMORY_KIB, KDF_PASSES)?;
    let wrapped = XChaCha20Poly1305::new(k.as_ref().into())
        .encrypt(XNonce::from_slice(&nonce), Payload { msg: master, aad: WRAP_AAD })
        .map_err(|_| "encryption failed".to_string())?;
    let text = format!(
        "{KEY_MAGIC}\nkdf = argon2id\nmemory_kib = {KDF_MEMORY_KIB}\npasses = {KDF_PASSES}\nsalt = {}\nnonce = {}\nkey = {}\n",
        hex(&salt),
        hex(&nonce),
        hex(&wrapped)
    );
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, text).map_err(|e| e.to_string())?;
    restrict(&tmp);
    std::fs::rename(&tmp, path).map_err(|e| e.to_string())
}

/// Owner-only permissions on Unix.
fn restrict(p: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = if p.is_dir() { 0o700 } else { 0o600 };
        let _ = std::fs::set_permissions(p, std::fs::Permissions::from_mode(mode));
    }
    let _ = p;
}

fn read_master(path: &Path, password: &str) -> Result<Zeroizing<[u8; 32]>, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("cannot read profile: {e}"))?;
    let mut lines = text.lines();
    if lines.next().map(str::trim) != Some(KEY_MAGIC) {
        return Err("not a Raccoon profile".into());
    }
    let mut kv = std::collections::HashMap::new();
    for l in lines {
        if let Some((k, v)) = l.split_once('=') {
            kv.insert(k.trim().to_owned(), v.trim().to_owned());
        }
    }
    let get = |k: &str| kv.get(k).cloned().ok_or_else(|| format!("profile key file is missing {k}"));
    if get("kdf")? != "argon2id" {
        return Err("unsupported key derivation".into());
    }
    let m: u32 = get("memory_kib")?.parse().map_err(|_| "bad memory_kib")?;
    let t: u32 = get("passes")?.parse().map_err(|_| "bad passes")?;
    let salt = unhex(&get("salt")?).ok_or("bad salt")?;
    let nonce = unhex(&get("nonce")?).ok_or("bad nonce")?;
    let wrapped = unhex(&get("key")?).ok_or("bad key")?;
    if nonce.len() != 24 {
        return Err("bad nonce".into());
    }
    let k = kek(password, &salt, m, t)?;
    let plain = Zeroizing::new(
        XChaCha20Poly1305::new(k.as_ref().into())
            .decrypt(XNonce::from_slice(&nonce), Payload { msg: &wrapped, aad: WRAP_AAD })
            .map_err(|_| "wrong password".to_string())?,
    );
    let mut master = Zeroizing::new([0u8; 32]);
    if plain.len() != 32 {
        return Err("corrupt profile key".into());
    }
    master.copy_from_slice(&plain);
    Ok(master)
}

// ----------------------------------------------------------------------
// The unlocked profile
// ----------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq)]
pub struct HistoryEntry {
    pub url: String,
    pub title: String,
    /// Unix seconds of the last visit.
    pub last_visit: u64,
    pub visits: u32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Login {
    pub username: String,
    pub password: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Bookmark {
    pub url: String,
    pub title: String,
}

pub struct Profile {
    pub name: String,
    dir: PathBuf,
    keys: Keys,
    history: Option<Connection>,
    forms: Option<Connection>,
    marks: Option<Connection>,
}

fn now_unix() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

fn open_db(path: &Path, schema: &str) -> Result<Connection, String> {
    let fresh = !path.exists();
    let c = Connection::open(path).map_err(|e| e.to_string())?;
    if fresh {
        restrict(path);
    }
    // Small page cache (KiB when negative); deleted rows are overwritten.
    c.execute_batch(&format!(
        "PRAGMA cache_size = -256; PRAGMA secure_delete = ON; PRAGMA temp_store = FILE; PRAGMA synchronous = NORMAL; {schema}"
    ))
    .map_err(|e| e.to_string())?;
    Ok(c)
}

/// Encrypted rows of what sites store (see `site_data`).
pub struct SiteRows {
    db: Connection,
    keys: Keys,
}

impl SiteRows {
    pub fn load(&self, kind: &str, origin: &str) -> Result<Vec<Vec<String>>, String> {
        let mut st = self.db.prepare("SELECT tag, data FROM sites WHERE origin = ?1").map_err(|e| e.to_string())?;
        let rows = st.query_map(params![self.keys.tag(kind, origin)], |r| Ok((r.get::<_, Vec<u8>>(0)?, r.get::<_, Vec<u8>>(1)?))).map_err(|e| e.to_string())?;
        Ok(rows.filter_map(Result::ok).filter_map(|(t, d)| self.keys.open(&aad("sites", &t), &d)).collect())
    }

    /// None deletes the row.
    pub fn save(&self, kind: &str, origin: &str, name: &str, fields: Option<&[String]>) -> Result<(), String> {
        let tag = self.keys.tag(kind, &format!("{origin}\0{name}\0row"));
        let done = match fields {
            Some(f) => {
                let data = self.keys.seal(&aad("sites", &tag), &f.iter().map(String::as_str).collect::<Vec<_>>())?;
                self.db.execute(
                    "INSERT INTO sites(tag, origin, data) VALUES (?1, ?2, ?3) ON CONFLICT(tag) DO UPDATE SET data = excluded.data",
                    params![tag, self.keys.tag(kind, origin), data],
                )
            }
            None => self.db.execute("DELETE FROM sites WHERE tag = ?1", params![tag]),
        };
        done.map(drop).map_err(|e| e.to_string())
    }

    pub fn clear(&self) -> Result<(), String> {
        self.db.execute_batch("DELETE FROM sites; VACUUM;").map_err(|e| e.to_string())
    }
}

impl Profile {
    /// Create a new profile protected by `password`.
    pub fn create(name: &str, password: &str) -> Result<Profile, String> {
        if !valid_name(name) {
            return Err("profile names may use letters, digits, - and _".into());
        }
        if password.chars().count() < 8 {
            return Err("use a password of at least 8 characters".into());
        }
        let dir = profiles_dir().ok_or("no config directory")?.join(name);
        if dir.join(KEY_FILE).exists() {
            return Err(format!("profile \"{name}\" already exists"));
        }
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        restrict(&dir);
        let mut master = Zeroizing::new([0u8; 32]);
        getrandom::getrandom(master.as_mut()).map_err(|e| e.to_string())?;
        write_key_file(&dir.join(KEY_FILE), password, &master)?;
        Ok(Profile { name: name.to_owned(), keys: Keys::derive(&master), dir, history: None, forms: None, marks: None })
    }

    /// Unlock an existing profile.
    pub fn unlock(name: &str, password: &str) -> Result<Profile, String> {
        if !valid_name(name) {
            return Err("invalid profile name".into());
        }
        let dir = profiles_dir().ok_or("no config directory")?.join(name);
        let master = read_master(&dir.join(KEY_FILE), password)?;
        Ok(Profile { name: name.to_owned(), keys: Keys::derive(&master), dir, history: None, forms: None, marks: None })
    }

    /// Re-wrap the master key with a new password. No data is rewritten.
    pub fn change_password(&self, old: &str, new: &str) -> Result<(), String> {
        if new.chars().count() < 8 {
            return Err("use a password of at least 8 characters".into());
        }
        let path = self.dir.join(KEY_FILE);
        let master = read_master(&path, old)?;
        write_key_file(&path, new, &master)
    }

    fn history_db(&mut self) -> Result<&Connection, String> {
        if self.history.is_none() {
            self.history = Some(open_db(
                &self.dir.join("history.db"),
                "CREATE TABLE IF NOT EXISTS visits(id INTEGER PRIMARY KEY, tag BLOB NOT NULL UNIQUE, seq INTEGER NOT NULL, data BLOB NOT NULL);
                 CREATE INDEX IF NOT EXISTS visits_seq ON visits(seq);",
            )?);
        }
        Ok(self.history.as_ref().unwrap())
    }

    fn forms_db(&mut self) -> Result<&Connection, String> {
        if self.forms.is_none() {
            self.forms = Some(open_db(
                &self.dir.join("forms.db"),
                "CREATE TABLE IF NOT EXISTS logins(id INTEGER PRIMARY KEY, site BLOB NOT NULL, tag BLOB NOT NULL UNIQUE, data BLOB NOT NULL);
                 CREATE INDEX IF NOT EXISTS logins_site ON logins(site);
                 CREATE TABLE IF NOT EXISTS fields(id INTEGER PRIMARY KEY, site BLOB NOT NULL, tag BLOB NOT NULL UNIQUE, data BLOB NOT NULL);
                 CREATE INDEX IF NOT EXISTS fields_site ON fields(site);",
            )?);
        }
        Ok(self.forms.as_ref().unwrap())
    }

    /// Where the data of sites goes, for another thread.
    pub fn site_rows(&self) -> Result<SiteRows, String> {
        let db = open_db(
            &self.dir.join("sites.db"),
            "CREATE TABLE IF NOT EXISTS sites(tag BLOB PRIMARY KEY, origin BLOB NOT NULL, data BLOB NOT NULL) WITHOUT ROWID; CREATE INDEX IF NOT EXISTS sites_origin ON sites(origin);",
        )?;
        Ok(SiteRows { db, keys: Keys { record: self.keys.record, index: self.keys.index } })
    }

    /// The folder of the HTTP cache; its files are encrypted like the rest,
    /// and their names say nothing.
    pub fn cache_dir(&self) -> PathBuf {
        self.dir.join("cache")
    }

    pub fn cache_disk(&self) -> raccoon_net::cache::Disk {
        let keys = std::sync::Arc::new(Keys { record: self.keys.record, index: self.keys.index });
        let (k1, k2) = (keys.clone(), keys.clone());
        raccoon_net::cache::Disk {
            dir: self.cache_dir(),
            limit: CACHE_BYTES,
            name: Box::new(move |key| hex(&keys.tag("cache", key)[..20])),
            seal: Box::new(move |name, data| k1.seal_bytes(&aad("cache", name.as_bytes()), data).ok()),
            open: Box::new(move |name, data| k2.open_bytes(&aad("cache", name.as_bytes()), data)),
        }
    }

    // -- open tabs ------------------------------------------------------

    /// Write down the open tabs, encrypted.
    pub fn save_session(&self, fields: &[&str]) -> Result<(), String> {
        let data = self.keys.seal(b"session", fields)?;
        let (tmp, path) = (self.dir.join("session.tmp"), self.dir.join("session"));
        std::fs::write(&tmp, data).map_err(|e| e.to_string())?;
        restrict(&tmp);
        std::fs::rename(&tmp, &path).map_err(|e| e.to_string())
    }

    pub fn session(&self) -> Option<Vec<String>> {
        self.keys.open(b"session", &std::fs::read(self.dir.join("session")).ok()?)
    }

    // -- bookmarks ------------------------------------------------------

    fn marks_db(&mut self) -> Result<&Connection, String> {
        if self.marks.is_none() {
            self.marks = Some(open_db(
                &self.dir.join("bookmarks.db"),
                "CREATE TABLE IF NOT EXISTS bookmarks(id INTEGER PRIMARY KEY, tag BLOB NOT NULL UNIQUE, data BLOB NOT NULL);",
            )?);
        }
        Ok(self.marks.as_ref().unwrap())
    }

    pub fn add_bookmark(&mut self, url: &str, title: &str) -> Result<(), String> {
        let tag = self.keys.tag("bookmark", url);
        let data = self.keys.seal(&aad("bookmarks", &tag), &[url, title])?;
        self.marks_db()?
            .execute("INSERT INTO bookmarks(tag, data) VALUES (?1, ?2) ON CONFLICT(tag) DO UPDATE SET data = excluded.data", params![tag, data])
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn remove_bookmark(&mut self, url: &str) -> Result<(), String> {
        let tag = self.keys.tag("bookmark", url);
        self.marks_db()?.execute("DELETE FROM bookmarks WHERE tag = ?1", params![tag]).map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn is_bookmarked(&mut self, url: &str) -> Result<bool, String> {
        let tag = self.keys.tag("bookmark", url);
        self.marks_db()?.query_row("SELECT 1 FROM bookmarks WHERE tag = ?1", params![tag], |_| Ok(())).optional().map(|r| r.is_some()).map_err(|e| e.to_string())
    }

    /// The newest first.
    pub fn bookmarks(&mut self) -> Result<Vec<Bookmark>, String> {
        let rows: Vec<(Vec<u8>, Vec<u8>)> = {
            let db = self.marks_db()?;
            let mut st = db.prepare("SELECT tag, data FROM bookmarks ORDER BY id DESC").map_err(|e| e.to_string())?;
            let it = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?))).map_err(|e| e.to_string())?;
            it.filter_map(Result::ok).collect()
        };
        Ok(rows
            .iter()
            .filter_map(|(t, d)| self.keys.open(&aad("bookmarks", t), d))
            .filter(|f| f.len() >= 2)
            .map(|f| Bookmark { url: f[0].clone(), title: f[1].clone() })
            .collect())
    }

    // -- history --------------------------------------------------------

    /// Record a visit to `url` (http/https only).
    pub fn record_visit(&mut self, url: &str, title: &str) -> Result<(), String> {
        if !(url.starts_with("http://") || url.starts_with("https://")) {
            return Ok(());
        }
        let tag = self.keys.tag("history", url);
        let a = aad("visits", &tag);
        let old = {
            let db = self.history_db()?;
            db.query_row("SELECT data FROM visits WHERE tag = ?1", params![tag], |r| r.get::<_, Vec<u8>>(0)).optional().map_err(|e| e.to_string())?
        };
        let (prev_title, count) = match old.as_deref().and_then(|d| self.keys.open(&a, d)) {
            Some(f) if f.len() >= 4 => (f[1].clone(), f[3].parse::<u32>().unwrap_or(0)),
            _ => (String::new(), 0),
        };
        let title = if title.is_empty() { prev_title } else { title.to_owned() };
        let data = self.keys.seal(&a, &[url, &title, &now_unix().to_string(), &(count + 1).to_string()])?;
        let db = self.history_db()?;
        db.execute(
            "INSERT INTO visits(tag, seq, data) VALUES (?1, (SELECT IFNULL(MAX(seq), 0) + 1 FROM visits), ?2)
             ON CONFLICT(tag) DO UPDATE SET seq = (SELECT IFNULL(MAX(seq), 0) + 1 FROM visits), data = excluded.data",
            params![tag, data],
        )
        .map_err(|e| e.to_string())?;
        Ok(())
    }

    /// Update the title of an already recorded URL.
    pub fn set_title(&mut self, url: &str, title: &str) -> Result<(), String> {
        if title.is_empty() || !(url.starts_with("http://") || url.starts_with("https://")) {
            return Ok(());
        }
        let tag = self.keys.tag("history", url);
        let a = aad("visits", &tag);
        let old = {
            let db = self.history_db()?;
            db.query_row("SELECT data FROM visits WHERE tag = ?1", params![tag], |r| r.get::<_, Vec<u8>>(0)).optional().map_err(|e| e.to_string())?
        };
        let Some(f) = old.as_deref().and_then(|d| self.keys.open(&a, d)).filter(|f| f.len() >= 4) else { return Ok(()) };
        if f[1] == title {
            return Ok(());
        }
        let data = self.keys.seal(&a, &[&f[0], title, &f[2], &f[3]])?;
        self.history_db()?.execute("UPDATE visits SET data = ?2 WHERE tag = ?1", params![tag, data]).map_err(|e| e.to_string())?;
        Ok(())
    }

    fn decode_visit(&self, tag: &[u8], data: &[u8]) -> Option<HistoryEntry> {
        let f = self.keys.open(&aad("visits", tag), data)?;
        if f.len() < 4 {
            return None;
        }
        Some(HistoryEntry { url: f[0].clone(), title: f[1].clone(), last_visit: f[2].parse().unwrap_or(0), visits: f[3].parse().unwrap_or(1) })
    }

    /// Most recent visits first; only these rows are decrypted.
    pub fn recent(&mut self, limit: usize, offset: usize) -> Result<Vec<HistoryEntry>, String> {
        let rows: Vec<(Vec<u8>, Vec<u8>)> = {
            let db = self.history_db()?;
            let mut st = db.prepare("SELECT tag, data FROM visits ORDER BY seq DESC LIMIT ?1 OFFSET ?2").map_err(|e| e.to_string())?;
            let it = st.query_map(params![limit as i64, offset as i64], |r| Ok((r.get(0)?, r.get(1)?))).map_err(|e| e.to_string())?;
            it.filter_map(Result::ok).collect()
        };
        Ok(rows.iter().filter_map(|(t, d)| self.decode_visit(t, d)).collect())
    }

    /// Search URLs and titles, newest first. Rows are decrypted one at a
    /// time while scanning, never all at once.
    pub fn search(&mut self, query: &str, limit: usize) -> Result<Vec<HistoryEntry>, String> {
        let q = query.to_lowercase();
        let mut found = Vec::new();
        let mut offset = 0;
        const BATCH: usize = 200;
        while found.len() < limit && offset < SEARCH_SCAN_LIMIT {
            let page = self.recent(BATCH, offset)?;
            if page.is_empty() {
                break;
            }
            offset += BATCH;
            for e in page {
                if e.url.to_lowercase().contains(&q) || e.title.to_lowercase().contains(&q) {
                    found.push(e);
                    if found.len() >= limit {
                        break;
                    }
                }
            }
        }
        Ok(found)
    }

    pub fn history_count(&mut self) -> Result<usize, String> {
        self.history_db()?.query_row("SELECT COUNT(*) FROM visits", [], |r| r.get::<_, i64>(0)).map(|n| n as usize).map_err(|e| e.to_string())
    }

    pub fn clear_history(&mut self) -> Result<(), String> {
        let db = self.history_db()?;
        db.execute_batch("DELETE FROM visits; VACUUM;").map_err(|e| e.to_string())
    }

    pub fn forget_url(&mut self, url: &str) -> Result<(), String> {
        let tag = self.keys.tag("history", url);
        self.history_db()?.execute("DELETE FROM visits WHERE tag = ?1", params![tag]).map_err(|e| e.to_string())?;
        Ok(())
    }

    // -- logins and form entries ---------------------------------------

    /// Save (or update) a login for a site (an origin such as
    /// `https://example.com`).
    pub fn save_login(&mut self, site: &str, username: &str, password: &str) -> Result<(), String> {
        if password.is_empty() {
            return Ok(());
        }
        let site_tag = self.keys.tag("site", site);
        let tag = self.keys.tag("login", &format!("{site}\u{0}{username}"));
        let data = self.keys.seal(&aad("logins", &tag), &[site, username, password])?;
        self.forms_db()?
            .execute(
                "INSERT INTO logins(site, tag, data) VALUES (?1, ?2, ?3) ON CONFLICT(tag) DO UPDATE SET data = excluded.data",
                params![site_tag, tag, data],
            )
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    /// Logins for one site; rows of other sites are not touched.
    pub fn logins(&mut self, site: &str) -> Result<Vec<Login>, String> {
        let site_tag = self.keys.tag("site", site);
        let rows: Vec<(Vec<u8>, Vec<u8>)> = {
            let db = self.forms_db()?;
            let mut st = db.prepare("SELECT tag, data FROM logins WHERE site = ?1").map_err(|e| e.to_string())?;
            let it = st.query_map(params![site_tag], |r| Ok((r.get(0)?, r.get(1)?))).map_err(|e| e.to_string())?;
            it.filter_map(Result::ok).collect()
        };
        Ok(rows
            .iter()
            .filter_map(|(t, d)| self.keys.open(&aad("logins", t), d))
            .filter(|f| f.len() >= 3 && f[0] == site)
            .map(|f| Login { username: f[1].clone(), password: f[2].clone() })
            .collect())
    }

    pub fn login_count(&mut self) -> Result<usize, String> {
        self.forms_db()?.query_row("SELECT COUNT(*) FROM logins", [], |r| r.get::<_, i64>(0)).map(|n| n as usize).map_err(|e| e.to_string())
    }

    /// Remember the last value typed into a named field on a site.
    pub fn save_field(&mut self, site: &str, name: &str, value: &str) -> Result<(), String> {
        if name.is_empty() || value.is_empty() || value.len() > 4096 {
            return Ok(());
        }
        let site_tag = self.keys.tag("site", site);
        let tag = self.keys.tag("field", &format!("{site}\u{0}{name}"));
        let data = self.keys.seal(&aad("fields", &tag), &[site, name, value])?;
        self.forms_db()?
            .execute(
                "INSERT INTO fields(site, tag, data) VALUES (?1, ?2, ?3) ON CONFLICT(tag) DO UPDATE SET data = excluded.data",
                params![site_tag, tag, data],
            )
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    /// Saved field values for one site, as (field name, value).
    pub fn fields(&mut self, site: &str) -> Result<Vec<(String, String)>, String> {
        let site_tag = self.keys.tag("site", site);
        let rows: Vec<(Vec<u8>, Vec<u8>)> = {
            let db = self.forms_db()?;
            let mut st = db.prepare("SELECT tag, data FROM fields WHERE site = ?1").map_err(|e| e.to_string())?;
            let it = st.query_map(params![site_tag], |r| Ok((r.get(0)?, r.get(1)?))).map_err(|e| e.to_string())?;
            it.filter_map(Result::ok).collect()
        };
        Ok(rows
            .iter()
            .filter_map(|(t, d)| self.keys.open(&aad("fields", t), d))
            .filter(|f| f.len() >= 3 && f[0] == site)
            .map(|f| (f[1].clone(), f[2].clone()))
            .collect())
    }

    pub fn clear_forms(&mut self) -> Result<(), String> {
        self.forms_db()?.execute_batch("DELETE FROM logins; DELETE FROM fields; VACUUM;").map_err(|e| e.to_string())
    }

    // -- permissions ----------------------------------------------------

    /// What sites were allowed or refused for good: (origin, feature, yes).
    pub fn permissions(&self) -> Vec<(String, String, bool)> {
        let Ok(data) = std::fs::read(self.dir.join("permissions.enc")) else { return Vec::new() };
        let Some(f) = self.keys.open(b"permissions", &data) else {
            eprintln!("raccoon: permissions of profile {} failed verification; sites have to ask again", self.name);
            return Vec::new();
        };
        f.chunks_exact(3).map(|c| (c[0].clone(), c[1].clone(), c[2] == "yes")).collect()
    }

    /// Keep a decision about `features` of a site; None drops them.
    pub fn save_permissions(&self, origin: &str, features: &[&str], allow: Option<bool>) -> Result<(), String> {
        let mut list = self.permissions();
        list.retain(|(o, f, _)| o != origin || !features.contains(&f.as_str()));
        if let Some(yes) = allow {
            list.extend(features.iter().map(|f| (origin.to_owned(), f.to_string(), yes)));
        }
        let flat: Vec<&str> = list.iter().flat_map(|(o, f, y)| [o.as_str(), f.as_str(), if *y { "yes" } else { "no" }]).collect();
        let data = self.keys.seal(b"permissions", &flat)?;
        self.replace("permissions.enc", &data)
    }

    /// Write a file of the profile in one step.
    fn replace(&self, name: &str, data: &[u8]) -> Result<(), String> {
        let path = self.dir.join(name);
        let tmp = path.with_extension("tmp");
        std::fs::write(&tmp, data).map_err(|e| e.to_string())?;
        restrict(&tmp);
        std::fs::rename(&tmp, &path).map_err(|e| e.to_string())
    }

    // -- AdBlock --------------------------------------------------------

    /// The user's own rules. They name sites, so they are kept encrypted.
    pub fn adblock_rules(&self) -> Vec<String> {
        std::fs::read(self.dir.join("adblock.enc")).ok().and_then(|d| self.keys.open(b"adblock", &d)).unwrap_or_default()
    }

    pub fn save_adblock_rules(&self, rules: &[String]) -> Result<(), String> {
        let l: Vec<&str> = rules.iter().map(String::as_str).collect();
        let data = self.keys.seal(b"adblock", &l)?;
        self.replace("adblock.enc", &data)
    }

    // -- plugins --------------------------------------------------------

    /// Enabled plugins as (id, SHA-256 of their files when enabled).
    pub fn enabled_plugins(&self) -> Vec<(String, String)> {
        let Ok(data) = std::fs::read(self.dir.join("plugins.enc")) else { return Vec::new() };
        let Some(f) = self.keys.open(b"plugins", &data) else {
            eprintln!("raccoon: plugin list of profile {} failed verification; all plugins are disabled", self.name);
            return Vec::new();
        };
        f.chunks_exact(2).map(|c| (c[0].clone(), c[1].clone())).collect()
    }

    fn write_plugins(&self, list: &[(String, String)]) -> Result<(), String> {
        let flat: Vec<&str> = list.iter().flat_map(|(a, b)| [a.as_str(), b.as_str()]).collect();
        let data = self.keys.seal(b"plugins", &flat)?;
        self.replace("plugins.enc", &data)
    }

    /// Enable a plugin as it is on disk now; later changes to its files
    /// disable it until it is enabled again.
    pub fn enable_plugin(&self, id: &str) -> Result<(), String> {
        let p = crate::plugins::find(id).ok_or("plugin not found")?;
        let mut list = self.enabled_plugins();
        list.retain(|(i, _)| i != id);
        list.push((id.to_owned(), p.hash));
        self.write_plugins(&list)
    }

    pub fn disable_plugin(&self, id: &str) -> Result<(), String> {
        let mut list = self.enabled_plugins();
        list.retain(|(i, _)| i != id);
        self.write_plugins(&list)
    }
}

/// SHA-256 over a set of (relative path, contents), in path order.
pub fn hash_files(files: &[(String, Vec<u8>)]) -> String {
    let mut h = Sha256::new();
    let mut sorted: Vec<&(String, Vec<u8>)> = files.iter().collect();
    sorted.sort_by(|a, b| a.0.cmp(&b.0));
    for (p, b) in sorted {
        h.update(p.as_bytes());
        h.update([0]);
        h.update((b.len() as u64).to_le_bytes());
        h.update(b);
    }
    hex(&h.finalize())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn with_dir<F: FnOnce()>(f: F) {
        let dir = std::env::temp_dir().join(format!("raccoon-profile-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        crate::settings::set_config_dir(dir.clone());
        f();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn profile_roundtrip() {
        with_dir(|| {
            assert!(Profile::create("x", "short").is_err());
            let mut p = Profile::create("work", "correct horse").unwrap();
            p.record_visit("https://example.com/", "Example").unwrap();
            p.record_visit("https://rust-lang.org/", "Rust").unwrap();
            p.record_visit("https://example.com/", "").unwrap();
            p.save_login("https://example.com", "alice", "s3cret").unwrap();
            p.save_field("https://example.com", "q", "raccoons").unwrap();
            p.save_permissions("https://example.com", &["camera", "webgl"], Some(true)).unwrap();
            p.save_permissions("https://example.com", &["webgl"], Some(false)).unwrap();
            p.save_permissions("https://b.example", &["camera"], Some(true)).unwrap();
            p.save_permissions("https://b.example", &["camera"], None).unwrap();
            assert!(p.adblock_rules().is_empty());
            p.save_adblock_rules(&["secret.example###ad".to_owned()]).unwrap();
            let raw = std::fs::read(profiles_dir().unwrap().join("work/adblock.enc")).unwrap();
            assert!(!raw.windows(6).any(|w| w == b"secret"));
            drop(p);

            assert!(Profile::unlock("work", "wrong password").is_err());
            let mut p = Profile::unlock("work", "correct horse").unwrap();
            assert_eq!(p.adblock_rules(), ["secret.example###ad"]);
            let r = p.recent(10, 0).unwrap();
            assert_eq!(r.len(), 2);
            assert_eq!(r[0].url, "https://example.com/");
            assert_eq!(r[0].title, "Example");
            assert_eq!(r[0].visits, 2);
            let kept = |f: &str, yes| ("https://example.com".to_string(), f.to_string(), yes);
            assert_eq!(p.permissions(), [kept("camera", true), kept("webgl", false)]);
            assert_eq!(p.search("rust", 5).unwrap().len(), 1);
            assert_eq!(p.logins("https://example.com").unwrap(), vec![Login { username: "alice".into(), password: "s3cret".into() }]);
            assert!(p.logins("https://evil.example").unwrap().is_empty());
            assert_eq!(p.fields("https://example.com").unwrap(), vec![("q".into(), "raccoons".into())]);

            // Nothing readable on disk.
            let raw = std::fs::read(profiles_dir().unwrap().join("work/history.db")).unwrap();
            assert!(!raw.windows(11).any(|w| w == b"example.com"));
            let raw = std::fs::read(profiles_dir().unwrap().join("work/forms.db")).unwrap();
            assert!(!raw.windows(6).any(|w| w == b"s3cret"));

            p.change_password("correct horse", "battery staple").unwrap();
            drop(p);
            assert!(Profile::unlock("work", "correct horse").is_err());
            let mut p = Profile::unlock("work", "battery staple").unwrap();
            assert_eq!(p.history_count().unwrap(), 2);
            p.clear_history().unwrap();
            assert!(p.session().is_none());
            p.save_session(&["1", "https://a.example/"]).unwrap();
            assert_eq!(p.session().unwrap(), ["1", "https://a.example/"]);
            assert!(!std::fs::read(p.dir.join("session")).unwrap().windows(7).any(|w| w == b"example"));
            let d = p.cache_disk();
            let (name, other) = ((d.name)("https://a.example/ 1"), (d.name)("https://a.example/ 2"));
            let sealed = (d.seal)(&name, b"secret page").unwrap();
            assert!(name != other && !name.contains("example") && !sealed.windows(6).any(|w| w == b"secret"));
            assert_eq!((d.open)(&name, &sealed).as_deref(), Some(&b"secret page"[..]));
            assert!((d.open)(&other, &sealed).is_none(), "files cannot be swapped");
            assert_eq!(p.history_count().unwrap(), 0);
            assert_eq!(list_profiles(), vec!["work".to_string()]);
        });
    }
}
