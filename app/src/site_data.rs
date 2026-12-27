// SPDX-License-Identifier: AGPL-3.0-or-later
//! What sites store, kept in the unlocked profile: cookies that have an
//! expiry date, `localStorage` and IndexedDB. The pages work on the copies in
//! memory; a site's rows are read when it first asks, and written by a thread
//! a moment after they change. Without a profile nothing is written.

use std::collections::HashSet;
use std::sync::{Condvar, Mutex, MutexGuard, OnceLock};
use std::time::Duration;

use crate::profile::SiteRows;

/// Changes that come this close together are written once.
const PAUSE: Duration = Duration::from_secs(2);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Kind {
    Cookies,
    Local,
    Idb,
}

impl Kind {
    pub fn name(self) -> &'static str {
        match self {
            Kind::Cookies => "cookies",
            Kind::Local => "local",
            Kind::Idb => "idb",
        }
    }
}

type Key = (Kind, String, String);

#[derive(Default)]
struct State {
    rows: Option<SiteRows>,
    /// Counts the profiles opened, so that an old thread ends.
    opened: u64,
    read: HashSet<(Kind, String)>,
    dirty: HashSet<Key>,
}

static CHANGED: Condvar = Condvar::new();

// Locked after the maps of the data itself, never before.
fn state() -> MutexGuard<'static, State> {
    static S: OnceLock<Mutex<State>> = OnceLock::new();
    S.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner())
}

/// Read and write site data here from now on.
pub fn open(rows: SiteRows) {
    raccoon_net::on_cookies_changed(|| changed(Kind::Cookies, "", ""));
    let opened = {
        let mut s = state();
        s.opened += 1;
        s.read.clear();
        s.dirty.clear();
        s.rows = Some(rows);
        s.opened
    };
    if let Some(json) = first(Kind::Cookies, "").into_iter().flatten().flatten().next() {
        raccoon_net::load_cookies(&json);
    }
    let _ = std::thread::Builder::new().name("raccoon-sites".into()).stack_size(256 * 1024).spawn(move || loop {
        {
            let mut s = state();
            while s.opened == opened && s.rows.is_some() && s.dirty.is_empty() {
                s = CHANGED.wait(s).unwrap_or_else(|e| e.into_inner());
            }
            if s.opened != opened || s.rows.is_none() {
                return;
            }
        }
        std::thread::sleep(PAUSE);
        flush();
    });
}

/// Write what is left and stop.
pub fn close() {
    flush();
    let mut s = state();
    s.rows = None;
    s.read.clear();
    s.dirty.clear();
    CHANGED.notify_all();
}

/// Forget what sites stored in this session (not what was written).
pub fn forget() {
    raccoon_net::clear_cookies();
    crate::content::clear_stored();
    crate::idb::clear();
}

/// Delete everything sites stored.
pub fn delete() -> Result<(), String> {
    forget();
    let mut s = state();
    s.dirty.clear();
    s.rows.as_ref().map_or(Ok(()), |r| r.clear())
}

/// The stored rows of an origin, the first time it is asked for.
pub fn first(kind: Kind, origin: &str) -> Option<Vec<Vec<String>>> {
    let mut s = state();
    if s.rows.is_none() || !keeps(origin) || !s.read.insert((kind, origin.to_owned())) {
        return None;
    }
    s.rows.as_ref().unwrap().load(kind.name(), origin).map_err(|e| eprintln!("raccoon: cannot read site data: {e}")).ok()
}

/// Documents without an origin have storage of their own, gone with them.
fn keeps(origin: &str) -> bool {
    !origin.starts_with("null")
}

/// `name` of `origin` is to be written.
pub fn changed(kind: Kind, origin: &str, name: &str) {
    let mut s = state();
    if s.rows.is_some() && keeps(origin) {
        s.dirty.insert((kind, origin.to_owned(), name.to_owned()));
        CHANGED.notify_all();
    }
}

pub fn flush() {
    let (dirty, opened) = {
        let mut s = state();
        (std::mem::take(&mut s.dirty), s.opened)
    };
    for (kind, origin, name) in dirty {
        let now = match kind {
            Kind::Cookies => Some(vec![raccoon_net::save_cookies()]),
            Kind::Local => crate::content::stored_row(&origin),
            Kind::Idb => crate::idb::row(&origin, &name),
        };
        let s = state();
        // (another profile was opened meanwhile)
        let Some(r) = s.rows.as_ref().filter(|_| s.opened == opened) else { return };
        if let Err(e) = r.save(kind.name(), &origin, &name, now.as_deref()) {
            eprintln!("raccoon: cannot save site data: {e}");
        }
    }
}
