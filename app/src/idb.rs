// SPDX-License-Identifier: AGPL-3.0-or-later
//! IndexedDB storage, shared by every tab of the process.
//!
//! The page-facing API lives in `js/idb.js`; it keeps an open database in
//! memory and hands back whole object stores, serialized, when a
//! transaction that changed them commits. With a profile it is saved there
//! (see `site_data`).

use std::collections::{BTreeMap, HashMap};
use std::sync::{Mutex, OnceLock};

use crate::site_data::{self, Kind};

/// Per-origin quota, in bytes of serialized data.
pub const QUOTA: usize = 50 * 1024 * 1024;

struct Db {
    version: f64,
    /// Bumped on every save, so an open connection can tell its copy is stale.
    generation: u64,
    /// The stores' definitions (key paths, indexes), as JSON.
    meta: String,
    /// Store name → its records, as JSON.
    stores: BTreeMap<String, String>,
}

impl Db {
    fn size(&self) -> usize {
        self.meta.len() + self.stores.iter().map(|(k, v)| k.len() + v.len()).sum::<usize>()
    }
}

fn all() -> &'static Mutex<HashMap<String, BTreeMap<String, Db>>> {
    static S: OnceLock<Mutex<HashMap<String, BTreeMap<String, Db>>>> = OnceLock::new();
    S.get_or_init(|| Mutex::new(HashMap::new()))
}

fn everything() -> std::sync::MutexGuard<'static, HashMap<String, BTreeMap<String, Db>>> {
    all().lock().unwrap_or_else(|e| e.into_inner())
}

/// The databases, those of `origin` read from the profile.
fn lock(origin: &str) -> std::sync::MutexGuard<'static, HashMap<String, BTreeMap<String, Db>>> {
    let mut m = everything();
    if let Some(rows) = site_data::first(Kind::Idb, origin).filter(|r| !r.is_empty()) {
        let dbs = m.entry(origin.to_owned()).or_default();
        let new = || Db { version: 0.0, generation: 0, meta: "[]".into(), stores: BTreeMap::new() };
        for r in rows {
            match r.as_slice() {
                [db, version, meta] => {
                    let d = dbs.entry(db.clone()).or_insert_with(new);
                    d.version = version.parse().unwrap_or(1.0);
                    d.meta = meta.clone();
                }
                [db, _, store, data] => drop(dbs.entry(db.clone()).or_insert_with(new).stores.insert(store.clone(), data.clone())),
                _ => {}
            }
        }
        // Without its definition row a database is not complete.
        dbs.retain(|_, d| d.version > 0.0);
    }
    m
}

/// Names of rows: a database's definition, or one of its stores.
fn row_name(db: &str, store: Option<&str>) -> String {
    match store {
        Some(s) => format!("{db}\0{s}"),
        None => db.to_owned(),
    }
}

/// A row to save; None: it is gone.
pub fn row(origin: &str, name: &str) -> Option<Vec<String>> {
    let m = everything();
    let dbs = m.get(origin)?;
    // Database names may contain a NUL themselves.
    if let Some(d) = dbs.get(name) {
        return Some(vec![name.to_owned(), d.version.to_string(), d.meta.clone()]);
    }
    name.match_indices('\0').find_map(|(i, _)| {
        let (db, store) = (&name[..i], &name[i + 1..]);
        Some(vec![db.to_owned(), String::new(), store.to_owned(), dbs.get(db)?.stores.get(store)?.clone()])
    })
}

pub fn clear() {
    everything().clear();
}

/// `s` as a JSON string literal.
pub fn json_str(s: &str) -> String {
    let mut o = String::with_capacity(s.len() + 2);
    o.push('"');
    for c in s.chars() {
        match c {
            '"' => o.push_str("\\\""),
            '\\' => o.push_str("\\\\"),
            '\n' => o.push_str("\\n"),
            '\r' => o.push_str("\\r"),
            '\t' => o.push_str("\\t"),
            c if (c as u32) < 0x20 || c == '\u{2028}' || c == '\u{2029}' => o.push_str(&format!("\\u{:04x}", c as u32)),
            c => o.push(c),
        }
    }
    o.push('"');
    o
}

fn num(v: f64) -> String {
    if v.fract() == 0.0 && v.abs() < 9.0e15 { format!("{}", v as i64) } else { format!("{v}") }
}

/// `[{"name":…,"version":…},…]` for `indexedDB.databases()`.
pub fn list(origin: &str) -> String {
    let m = lock(origin);
    let mut out = String::from("[");
    if let Some(dbs) = m.get(origin) {
        for (i, (name, db)) in dbs.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            out.push_str(&format!("{{\"name\":{},\"version\":{}}}", json_str(name), num(db.version)));
        }
    }
    out.push(']');
    out
}

/// The whole database as JSON, or `None` when it does not exist.
pub fn load(origin: &str, name: &str) -> Option<String> {
    let m = lock(origin);
    let db = m.get(origin)?.get(name)?;
    let mut out = format!("{{\"version\":{},\"generation\":{},\"meta\":{},\"stores\":{{", num(db.version), db.generation, db.meta);
    for (i, (k, v)) in db.stores.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        out.push_str(&json_str(k));
        out.push(':');
        out.push_str(v);
    }
    out.push_str("}}");
    Some(out)
}

/// The database's generation, or -1 when it does not exist.
pub fn generation(origin: &str, name: &str) -> f64 {
    lock(origin).get(origin).and_then(|d| d.get(name)).map_or(-1.0, |db| db.generation as f64)
}

/// Writes a committed transaction: the new version and store definitions,
/// the stores it changed and the ones it deleted. Returns the new
/// generation, or `None` when the origin would go over its quota.
pub fn save(origin: &str, name: &str, version: f64, meta: String, changed: Vec<(String, String)>, deleted: Vec<String>) -> Option<f64> {
    let mut m = lock(origin);
    let dbs = m.entry(origin.to_owned()).or_default();
    let others: usize = dbs.iter().filter(|(k, _)| k.as_str() != name).map(|(_, d)| d.size()).sum();
    let mut size = meta.len() + changed.iter().map(|(k, v)| k.len() + v.len()).sum::<usize>();
    if let Some(db) = dbs.get(name) {
        for (k, v) in &db.stores {
            if !deleted.contains(k) && !changed.iter().any(|(c, _)| c == k) {
                size += k.len() + v.len();
            }
        }
    }
    if others + size > QUOTA {
        return None;
    }
    let db = dbs.entry(name.to_owned()).or_insert_with(|| Db { version, generation: 0, meta: "[]".into(), stores: BTreeMap::new() });
    db.version = version;
    db.meta = meta;
    site_data::changed(Kind::Idb, origin, name);
    for k in deleted {
        db.stores.remove(&k);
        site_data::changed(Kind::Idb, origin, &row_name(name, Some(&k)));
    }
    for (k, v) in changed {
        site_data::changed(Kind::Idb, origin, &row_name(name, Some(&k)));
        db.stores.insert(k, v);
    }
    db.generation += 1;
    Some(db.generation as f64)
}

/// Deletes a database; its old version, or `None` when it did not exist.
pub fn delete(origin: &str, name: &str) -> Option<f64> {
    let mut m = lock(origin);
    let dbs = m.get_mut(origin)?;
    let db = dbs.remove(name)?;
    site_data::changed(Kind::Idb, origin, name);
    for s in db.stores.keys() {
        site_data::changed(Kind::Idb, origin, &row_name(name, Some(s)));
    }
    if dbs.is_empty() {
        m.remove(origin);
    }
    Some(db.version)
}

/// Drops everything stored for an origin (site data cleared).
pub fn clear_origin(origin: &str) {
    everything().remove(origin);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn save_load_delete() {
        let o = "https://idb-test.example";
        assert_eq!(load(o, "a"), None);
        assert_eq!(generation(o, "a"), -1.0);
        let g = save(o, "a", 1.0, "[{\"name\":\"s\"}]".into(), vec![("s".into(), "[[1,2]]".into())], vec![]).unwrap();
        assert_eq!(g, 1.0);
        assert_eq!(load(o, "a").unwrap(), "{\"version\":1,\"generation\":1,\"meta\":[{\"name\":\"s\"}],\"stores\":{\"s\":[[1,2]]}}");
        assert_eq!(list(o), "[{\"name\":\"a\",\"version\":1}]");
        save(o, "a", 2.0, "[]".into(), vec![], vec!["s".into()]).unwrap();
        assert_eq!(load(o, "a").unwrap(), "{\"version\":2,\"generation\":2,\"meta\":[],\"stores\":{}}");
        assert_eq!(delete(o, "a"), Some(2.0));
        assert_eq!(list(o), "[]");
        assert_eq!(json_str("a\"b\n\u{1}"), "\"a\\\"b\\n\\u0001\"");
    }

    #[test]
    fn quota() {
        let o = "https://idb-quota.example";
        let big = "x".repeat(QUOTA);
        assert_eq!(save(o, "a", 1.0, "[]".into(), vec![("s".into(), big)], vec![]), None);
        assert_eq!(list(o), "[]");
        assert!(save(o, "a", 1.0, "[]".into(), vec![("s".into(), "1".into())], vec![]).is_some());
        clear_origin(o);
        assert_eq!(list(o), "[]");
    }
}
