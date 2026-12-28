// SPDX-License-Identifier: AGPL-3.0-or-later
//! Windows that know each other: a page and the documents in its frames.
//!
//! Every document runs in a content thread of its own with its own script
//! runtime, so a framed site shares no memory with the page around it.
//! What the web lets them do to each other goes through this registry as
//! messages: `postMessage`, message ports, and navigating a window.

use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};

use raccoon_net::csp::Csp;
use raccoon_net::Url;

use crate::content::Cmd;
use crate::permissions::Report;

/// Identifies a window. Those of frames are also the `tab` of their
/// loader requests, and never the number of a real tab.
pub type WinId = u64;

const FIRST: u64 = 1 << 32;
/// Deepest nesting of frames.
pub const MAX_DEPTH: usize = 5;
/// Most messages waiting for a port nobody holds yet.
const MAX_WAITING: usize = 10_000;

/// A structured clone on its way to another window (see js/prelude.js).
#[derive(Debug, Clone, Default)]
pub struct Msg {
    pub json: String,
    pub buffers: Vec<Vec<u8>>,
    pub ports: Vec<u64>,
}

struct Window {
    tx: Sender<Cmd>,
    parent: Option<WinId>,
    name: String,
    url: Option<Url>,
    /// What its document lets itself do.
    csp: Option<Arc<Csp>>,
    children: Vec<WinId>,
}

struct Port {
    /// The other end.
    peer: u64,
    owner: Option<Sender<Cmd>>,
    waiting: VecDeque<Msg>,
}

/// One `BroadcastChannel` object. `key` names the channel, with who may
/// be on it.
struct Channel {
    id: u64,
    key: String,
    window: WinId,
    tx: Sender<Cmd>,
}

#[derive(Default)]
struct Registry {
    windows: HashMap<WinId, Window>,
    ports: HashMap<u64, Port>,
    channels: Vec<Channel>,
}

fn reg() -> MutexGuard<'static, Registry> {
    static R: OnceLock<Mutex<Registry>> = OnceLock::new();
    R.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner())
}

pub fn new_id() -> WinId {
    static NEXT: AtomicU64 = AtomicU64::new(FIRST);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

/// Whether loader results for `tab` go to a frame's thread, not to a tab.
pub fn is_frame(tab: u64) -> bool {
    tab >= FIRST
}

/// `child`: the parent's scripts see it as one of its frames.
pub fn register(id: WinId, tx: Sender<Cmd>, parent: Option<WinId>, name: &str, child: bool) {
    let mut r = reg();
    r.windows.insert(id, Window { tx, parent, name: name.to_owned(), url: None, csp: None, children: Vec::new() });
    if let Some(p) = parent.filter(|_| child).and_then(|p| r.windows.get_mut(&p)) {
        p.children.push(id);
    }
}

pub fn unregister(id: WinId) {
    let mut r = reg();
    r.channels.retain(|c| c.window != id);
    let Some(w) = r.windows.remove(&id) else { return };
    if let Some(p) = w.parent.and_then(|p| r.windows.get_mut(&p)) {
        p.children.retain(|c| *c != id);
    }
}

pub fn set_url(id: WinId, url: &Url) {
    if let Some(w) = reg().windows.get_mut(&id) {
        w.url = Some(url.clone());
    }
}

pub fn set_csp(id: WinId, csp: Arc<Csp>) {
    if let Some(w) = reg().windows.get_mut(&id) {
        w.csp = Some(csp);
    }
}

pub fn csp(id: WinId) -> Option<Arc<Csp>> {
    reg().windows.get(&id)?.csp.clone()
}

pub fn set_name(id: WinId, name: &str) {
    if let Some(w) = reg().windows.get_mut(&id) {
        w.name = name.to_owned();
    }
}

pub fn exists(id: WinId) -> bool {
    reg().windows.contains_key(&id)
}

pub fn parent(id: WinId) -> Option<WinId> {
    reg().windows.get(&id)?.parent
}

/// The windows around `id`: its parent first, the page in the tab last.
fn chain(r: &Registry, id: WinId) -> Vec<WinId> {
    let mut out = Vec::new();
    let mut n = r.windows.get(&id).and_then(|w| w.parent);
    while let Some(p) = n {
        out.push(p);
        n = r.windows.get(&p).and_then(|w| w.parent);
        if out.len() > 32 {
            break;
        }
    }
    out
}

pub fn top(id: WinId) -> WinId {
    chain(&reg(), id).last().copied().unwrap_or(id)
}

pub fn depth(id: WinId) -> usize {
    chain(&reg(), id).len()
}

/// The addresses of the pages around `id`, for cookie and framing rules.
pub fn ancestors(id: WinId) -> Vec<Url> {
    let r = reg();
    chain(&r, id).iter().filter_map(|w| r.windows.get(w).and_then(|w| w.url.clone())).collect()
}

/// The child frames of a window: (name, window).
pub fn children(id: WinId) -> Vec<(String, WinId)> {
    let r = reg();
    let Some(w) = r.windows.get(&id) else { return Vec::new() };
    w.children.iter().map(|c| (r.windows.get(c).map(|w| w.name.clone()).unwrap_or_default(), *c)).collect()
}

pub fn send(id: WinId, c: Cmd) -> bool {
    let tx = reg().windows.get(&id).map(|w| w.tx.clone());
    tx.is_some_and(|tx| tx.send(c).is_ok())
}

/// Two connected ports, held by nobody yet.
pub fn port_pair() -> (u64, u64) {
    let (a, b) = (new_id(), new_id());
    let mut r = reg();
    r.ports.insert(a, Port { peer: b, owner: None, waiting: VecDeque::new() });
    r.ports.insert(b, Port { peer: a, owner: None, waiting: VecDeque::new() });
    (a, b)
}

/// Port `id` now belongs to the window behind `tx`; what was sent to it in
/// the meantime follows.
pub fn port_own(id: u64, tx: Option<Sender<Cmd>>) {
    let mut r = reg();
    let Some(p) = r.ports.get_mut(&id) else { return };
    if let Some(tx) = &tx {
        for msg in p.waiting.drain(..) {
            let _ = tx.send(Cmd::PortMessage { port: id, msg });
        }
    }
    p.owner = tx;
}

/// Send from port `id` to its other end.
pub fn port_post(id: u64, msg: Msg) {
    let mut r = reg();
    let Some(peer) = r.ports.get(&id).map(|p| p.peer) else { return };
    let Some(p) = r.ports.get_mut(&peer) else { return };
    match &p.owner {
        Some(tx) => {
            if tx.send(Cmd::PortMessage { port: peer, msg }).is_err() {
                r.ports.remove(&peer);
                r.ports.remove(&id);
            }
        }
        None if p.waiting.len() < MAX_WAITING => p.waiting.push_back(msg),
        None => {}
    }
}

/// Deliver to port `id` itself (messages that overtook its move).
pub fn port_return(id: u64, msg: Msg) {
    let mut r = reg();
    let Some(p) = r.ports.get_mut(&id) else { return };
    match &p.owner {
        Some(tx) => {
            let _ = tx.send(Cmd::PortMessage { port: id, msg });
        }
        None if p.waiting.len() < MAX_WAITING => p.waiting.push_back(msg),
        None => {}
    }
}

pub fn port_close(id: u64) {
    let mut r = reg();
    if let Some(p) = r.ports.remove(&id) {
        r.ports.remove(&p.peer);
    }
}

pub fn channel_open(key: String, window: WinId, tx: Sender<Cmd>) -> u64 {
    let id = new_id();
    reg().channels.push(Channel { id, key, window, tx });
    id
}

/// Send to all the others on the channel of `id`; they get it like a
/// message to a port with their number.
pub fn channel_post(id: u64, msg: Msg) {
    let mut r = reg();
    let Some(key) = r.channels.iter().find(|c| c.id == id).map(|c| c.key.clone()) else { return };
    r.channels.retain(|c| c.id == id || c.key != key || c.tx.send(Cmd::PortMessage { port: c.id, msg: msg.clone() }).is_ok());
}

pub fn channel_close(id: u64) {
    reg().channels.retain(|c| c.id != id);
}

/// The document of `window` is gone.
pub fn channels_drop(window: WinId) {
    reg().channels.retain(|c| c.window != window);
}

/// What `<iframe sandbox>` leaves a frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Sandbox {
    pub scripts: bool,
    /// Keeps its real origin; without, it is a stranger to every site.
    pub same_origin: bool,
    pub forms: bool,
    pub popups: bool,
    pub top_navigation: bool,
    pub downloads: bool,
}

impl Sandbox {
    pub const NONE: Sandbox = Sandbox { scripts: true, same_origin: true, forms: true, popups: true, top_navigation: true, downloads: true };

    pub fn parse(attr: Option<&str>) -> Sandbox {
        let Some(v) = attr else { return Sandbox::NONE };
        let has = |t: &str| v.split_ascii_whitespace().any(|w| w.eq_ignore_ascii_case(t));
        Sandbox {
            scripts: has("allow-scripts"),
            same_origin: has("allow-same-origin"),
            forms: has("allow-forms"),
            popups: has("allow-popups"),
            top_navigation: has("allow-top-navigation") || has("allow-top-navigation-by-user-activation"),
            downloads: has("allow-downloads"),
        }
    }

    /// A frame has at least the limits of the one around it.
    pub fn within(self, outer: Sandbox) -> Sandbox {
        Sandbox {
            scripts: self.scripts && outer.scripts,
            same_origin: self.same_origin && outer.same_origin,
            forms: self.forms && outer.forms,
            popups: self.popups && outer.popups,
            top_navigation: self.top_navigation && outer.top_navigation,
            downloads: self.downloads && outer.downloads,
        }
    }
}

/// Where a content thread stands: a frame has a parent.
#[derive(Debug, Clone)]
pub struct Place {
    pub window: WinId,
    pub parent: Option<WinId>,
    pub name: String,
    pub sandbox: Sandbox,
    /// `<iframe allow>`: features the page lends the frame.
    pub allow: String,
    /// Not a document but a script on its own: a Worker of `parent`.
    pub worker: bool,
    /// What the page (all of its windows) does and may do.
    pub report: Arc<Report>,
}

impl Place {
    /// A page in a tab.
    pub fn top() -> Place {
        Place { window: new_id(), parent: None, name: String::new(), sandbox: Sandbox::NONE, allow: String::new(), worker: false, report: Report::new(Arc::new(|_| {})) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::channel;

    #[test]
    fn a_moved_port_keeps_its_messages() {
        let (a, b) = port_pair();
        port_post(a, Msg { json: "1".into(), ..Default::default() });
        let (tx, rx) = channel();
        port_own(b, Some(tx));
        port_post(a, Msg { json: "2".into(), ..Default::default() });
        let got: Vec<String> = rx.try_iter().map(|c| if let Cmd::PortMessage { port, msg } = c { assert_eq!(port, b); msg.json } else { panic!() }).collect();
        assert_eq!(got, ["1", "2"]);
        port_close(a);
        port_post(b, Msg::default());
        assert!(!reg().ports.contains_key(&b));
    }

    #[test]
    fn windows_know_their_place() {
        let (tx, _rx) = channel();
        let (top_id, mid, leaf) = (new_id(), new_id(), new_id());
        register(top_id, tx.clone(), None, "", true);
        register(mid, tx.clone(), Some(top_id), "a-1", true);
        register(leaf, tx, Some(mid), "b", true);
        set_url(top_id, &Url::parse("https://shop.example/").unwrap());
        assert_eq!((parent(leaf), top(leaf), depth(leaf)), (Some(mid), top_id, 2));
        assert_eq!(children(top_id), [("a-1".to_string(), mid)]);
        assert_eq!(ancestors(leaf).len(), 1);
        unregister(mid);
        assert!(children(top_id).is_empty());
    }

    #[test]
    fn sandbox_tokens() {
        assert_eq!(Sandbox::parse(None), Sandbox::NONE);
        let s = Sandbox::parse(Some("allow-scripts allow-Forms"));
        assert!(s.scripts && s.forms && !s.same_origin && !s.top_navigation);
        assert!(!Sandbox::NONE.within(Sandbox::parse(Some(""))).scripts);
    }
}
