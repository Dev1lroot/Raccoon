// SPDX-License-Identifier: AGPL-3.0-or-later
//! Per-tab content threads.
//!
//! Each tab owns one thread that holds its `Page` (DOM, styles, layout) and,
//! when scripting is on, a private QuickJS runtime: the page's script
//! sandbox. A runtime belongs to exactly one document and is dropped on
//! navigation, so nothing leaks from one page to the next. The sandbox is
//! bounded by:
//!
//! * a heap limit (the runtime's allocator refuses to grow past it; a page
//!   that hits it has its scripts stopped),
//! * a time limit per task (a script, timer or event handler that runs too
//!   long is interrupted),
//! * freezing: while the tab is frozen the interrupt handler parks the
//!   thread, so even a script stuck in a loop stops consuming CPU, and no
//!   timers, frames or callbacks are run.
//!
//! Scripts only see this page's document through the host functions in
//! `install_host`; they have no file system, process or raw network access.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet, VecDeque};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use raccoon_net::cache;
use raccoon_net::csp::{self, Csp, Violation};

use raccoon_engine::dom::{NodeData, NodeId};
use raccoon_engine::style::SelectorQuery;
use raccoon_engine::{DisplayList, FontContext, Page};
use raccoon_net::Url;
use rquickjs::loader::{Loader as ModLoader, Resolver};
use rquickjs::{CatchResultExt, Context, Ctx, Function, IntoJs, Module, Object, Runtime, Value};

use crate::loader::{LoadEvent, Loader, NavId};
use crate::settings::Settings;

#[path = "content_forms.rs"]
mod content_forms;
pub use content_forms::FormBody;
use content_forms::{Field, FindState};
#[path = "content_adblock.rs"]
mod ads;
pub use ads::{Pick, PickState};
#[path = "content_csp.rs"]
mod content_csp;
use content_csp::under;
#[path = "content_frames.rs"]
mod content_frames;
use content_frames::FrameHost;
use crate::frames::{self, Place};
use crate::site_data::{self, Kind};
use crate::permissions::{Feature, Report, Tell, Use};

const PRELUDE: &str = include_str!("js/prelude.js");
const INTL: &str = include_str!("js/intl.js");
const MEDIA_JS: &str = include_str!("js/media.js");
const IDB_JS: &str = include_str!("js/idb.js");
#[cfg(feature = "gl")]
const WEBGL_JS: &str = include_str!("js/webgl.js");
/// Script injections of AdBlock.
const SCRIPTLETS: &str = include_str!("js/scriptlets.js");
const WEBXR_JS: &str = include_str!("js/webxr.js");
#[cfg(feature = "webgpu")]
const WEBGPU_JS: &str = include_str!("js/webgpu.js");
/// How often players report to the page.
const MEDIA_POLL: Duration = Duration::from_millis(100);
/// How long to wait for stylesheets before showing an unstyled page.
const STYLE_TIMEOUT: Duration = Duration::from_secs(4);
/// Minimum interval between relayouts while images stream in.
/// Timers in visible-but-unfocused tabs are throttled to this.
const BACKGROUND_TIMER_MIN: Duration = Duration::from_secs(1);
/// Per-origin localStorage quota (bytes of keys + values).
const STORAGE_QUOTA: usize = 5 * 1024 * 1024;
/// Timeouts this often in one page and its scripts are stopped.
const MAX_TIMEOUTS: u32 = 3;

// ----------------------------------------------------------------------
// Messages
// ----------------------------------------------------------------------

#[derive(Debug, Clone, Copy, Default)]
pub struct Mods {
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
    pub meta: bool,
}

/// Clipboard / selection commands (Ctrl+A/C/X/V) sent to the page.
/// The element a press on `target` focuses: the nearest focusable one.
fn focusable_ancestor(d: &Doc, target: Option<NodeId>) -> Option<NodeId> {
    let doc = &d.page.doc;
    let mut n = target;
    while let Some(x) = n {
        if focus_index(d, x).is_some() {
            return Some(x);
        }
        n = doc.composed_parent(x);
    }
    None
}

/// Whether element `n` can take focus, and its tab index (negative: not
/// reached with Tab).
fn focus_index(d: &Doc, n: NodeId) -> Option<i32> {
    let e = d.page.doc.element(n)?;
    let disabled = e.attr("disabled").is_some();
    let tabindex = e.attr("tabindex").and_then(|t| t.trim().parse::<i32>().ok());
    let natural = match e.name.as_str() {
        "button" | "select" | "textarea" | "iframe" => !disabled,
        "input" => !disabled && !e.attr("type").map_or(false, |t| t.eq_ignore_ascii_case("hidden")),
        "a" | "area" => e.attr("href").is_some(),
        "summary" => true,
        "audio" | "video" => e.attr("controls").is_some(),
        _ => e.attr("contenteditable").map_or(false, |v| !v.eq_ignore_ascii_case("false")),
    };
    match tabindex {
        Some(t) if !(disabled && matches!(e.name.as_str(), "button" | "select" | "textarea" | "input")) => Some(t),
        _ if natural => Some(0),
        _ => None,
    }
}

/// Elements in Tab order: positive tab indexes first, then document order.
/// Only rendered, visible ones.
fn tab_order(d: &mut Doc) -> Vec<NodeId> {
    d.ensure_layout();
    let all = d.page.doc.descendants(NodeId::ROOT);
    let mut out: Vec<(i32, usize, NodeId)> = Vec::new();
    for (i, n) in all.into_iter().enumerate() {
        let Some(t) = focus_index(d, n) else { continue };
        if t < 0 {
            continue;
        }
        let shown = d.page.computed_style(n).map_or(false, |s| !s.visibility_hidden) && d.page.element_rect(n).map_or(false, |r| r.w > 0.0 || r.h > 0.0);
        if shown {
            out.push((if t > 0 { t } else { i32::MAX }, i, n));
        }
    }
    out.sort();
    out.into_iter().map(|(_, _, n)| n).collect()
}

/// The word (letters, digits, `_`) at char offset `off`, or the single
/// other character there: what a double-click selects.
fn word_at(v: &[char], off: usize) -> (usize, usize) {
    let alnum = |c: char| c.is_alphanumeric() || c == '_';
    let off = off.min(v.len());
    let (mut s, mut e) = (off, off);
    if v.get(off).map_or(false, |&c| alnum(c)) || (off > 0 && alnum(v[off - 1])) {
        while s > 0 && alnum(v[s - 1]) {
            s -= 1;
        }
        while e < v.len() && alnum(v[e]) {
            e += 1;
        }
    } else if off < v.len() {
        e = off + 1;
    }
    (s, e)
}

#[derive(Debug, Clone, Copy)]
enum Drag {
    /// Selecting in a text field: clicks (1 chars, 2 words, 3 all) and
    /// the range the press selected, which a word drag keeps.
    Field(NodeId, u32, usize, usize),
    /// Selecting page text.
    Page,
}

/// One text field's edit history: (value, selection anchor, focus).
#[derive(Default)]
struct FieldUndo {
    undo: Vec<(String, usize, usize)>,
    redo: Vec<(String, usize, usize)>,
    /// Kind of the last edit (1 typing, 2 deleting, 3 other) and when.
    kind: u8,
    at: Option<Instant>,
}

#[derive(Debug, Clone)]
pub enum EditCmd {
    SelectAll,
    Copy,
    Cut,
    Paste(String),
}

pub enum Cmd {
    Edit(EditCmd),
    /// Right button pressed at (x, y): the page may handle `contextmenu`.
    ContextMenu { x: f32, y: f32 },
    /// The user picked option `option` of `<select>` `node` (from the popup
    /// or a list box); `toggle` adds/removes it in a multiple select.
    SelectChoose { node: i64, option: usize, toggle: bool },
    /// Start loading a new document (`post`: form body, urlencoded).
    Navigate { nav: u64, url: Url, referrer: Option<Url>, post: Option<FormBody> },
    /// Show a document generated by the browser itself (about:history).
    LoadHtml { nav: u64, url: Url, html: String },
    /// Saved logins (username, password) and form entries (name, value)
    /// for the committed document's site.
    Autofill { site: String, logins: Vec<(String, String)>, fields: Vec<(String, String)> },
    /// Verified plugin scripts from the unlocked profile.
    Plugins(Arc<Vec<crate::plugins::ActivePlugin>>),
    /// A loader result for this tab.
    Load(LoadEvent),
    /// Something happened on a page's WebSocket.
    Ws { nav: u64, id: u32, ev: raccoon_net::ws::WsEvent },
    Viewport { w: f32, h: f32 },
    Scroll(f32),
    /// Scroll a scroll container in the page by (dx, dy) (mouse wheel).
    ScrollBox { node: i64, dx: f32, dy: f32 },
    /// The user left fullscreen (Escape, tab switch).
    ExitFullscreen,
    /// Load the next page and its parts without the cache.
    Bypass,
    /// Lay the page out for paper; the answer is `Update::Print`.
    Print,
    /// To a frame: search it, `at` is the match to show.
    FindAt { query: Option<String>, at: Option<usize> },
    /// Same-document navigation to a fragment.
    Fragment(Url),
    /// History traversal to an entry created by pushState.
    PopState { url: Url, state: Option<String> },
    PointerMove { x: f32, y: f32 },
    PointerLeave,
    /// A mouse button went down over the page (the click follows on release).
    MouseDown { x: f32, y: f32, button: u8, mods: Mods },
    Click { x: f32, y: f32, button: u8, mods: Mods },
    /// `text`: the characters the key produces, if any.
    Key { key: String, code: String, mods: Mods, text: Option<String> },
    Visible(bool),
    Settings(Settings),
    /// Stop loading (user pressed the stop button).
    Stop,
    /// Search the page (None: no more); see `Content::find`.
    Find { query: Option<String>, step: i32 },
    /// What the user chose after `Update::PickFiles`.
    Files { nav: u64, node: i64, paths: Vec<std::path::PathBuf> },
    /// Something happened in an audio context of the page.
    Audio { nav: u64, ev: crate::audio::Event },
    /// A slow crypto.subtle operation is done.
    Crypto { nav: u64, id: u32, result: Option<Vec<u8>> },
    /// The document's Content-Security-Policy was violated.
    Csp { nav: u64, violation: Box<Violation> },
    /// The element picker of AdBlock.
    Pick(Pick),
    /// Wake the loop (after unfreezing).
    Wake,
    /// The developer tools attached to (true) or left (false) this tab.
    DevAttach(bool),
    /// Run code typed into the developer tools console.
    DevEval(String),
    /// The inspector wants the children of a node (-1: the document).
    DevDom(i64),
    /// The inspector wants to show this node: everything above it.
    DevReveal(i64),
    /// From the content thread of a frame in this page.
    Frame { window: frames::WinId, update: Update },
    /// postMessage from another window, for a document of origin `target`.
    Message { from: frames::WinId, origin: String, target: String, msg: frames::Msg },
    /// Something arrived at a message port this page holds.
    PortMessage { port: u64, msg: frames::Msg },
    /// Another window navigates this one.
    Go { url: Url, referrer: Option<Url>, post: Option<FormBody>, replace: bool },
    /// Keyboard focus moved out of this frame.
    Unfocus,
    /// The answer to question `id` a script asked (see js/prelude.js).
    Permit { nav: u64, id: u32, yes: bool },
    /// What is on the clipboard.
    Clipboard(String),
    /// This thread is a Worker: run its script (`code`: already at hand).
    Work { url: Url, module: bool, code: Option<String>, referrer: Url },
    /// A message from the program that embeds the page (embed.rs), for its bridge.
    Embed(String),
    /// A worker of this page failed (`error`) or closed itself.
    WorkerEnd { window: frames::WinId, error: Option<String> },
}

#[derive(Debug, Clone, PartialEq)]
pub enum JsState {
    /// JavaScript is turned off.
    Disabled,
    /// No document yet.
    Idle,
    Running,
    Frozen,
    /// Scripts were stopped for this page.
    Stopped(String),
}

#[derive(Debug, Clone, PartialEq)]
pub struct JsStats {
    pub state: JsState,
    /// Bytes allocated by the page's script heap.
    pub memory: u64,
    pub limit: u64,
    pub dom_nodes: usize,
}

/// One row of a `<select>` popup.
#[derive(Debug, Clone)]
pub struct PopupItem {
    pub label: String,
    pub disabled: bool,
    /// An `<optgroup>` heading (not choosable).
    pub group: bool,
    /// Indented under a group.
    pub nested: bool,
    /// Index among the select's options.
    pub option: usize,
}

/// What a right-click landed on, for the browser's context menu.
#[derive(Debug, Clone, Default)]
pub struct ContextInfo {
    pub link: Option<Url>,
    pub image: Option<String>,
    pub selection: Option<String>,
    pub editable: bool,
    /// The element, for the inspector (in a frame: the frame's).
    pub node: Option<i64>,
}

pub enum Update {
    /// The page laid out for paper (see pdf.rs), its height and title.
    Print { list: Arc<DisplayList>, height: f32, title: String },
    /// Show the browser's context menu at viewport point (x, y).
    ContextMenu { x: f32, y: f32, info: ContextInfo },
    /// Put text on the clipboard (Ctrl+C / Ctrl+X in the page).
    Copy(String),
    /// Open the drop-down of a `<select>` under `rect` (viewport CSS px).
    SelectPopup { node: i64, rect: [f32; 4], items: Vec<PopupItem>, selected: Option<usize>, font_size: f32 },
    /// The document for `nav` arrived (final URL after redirects).
    /// `ok` is false for error pages (network errors, HTTP errors).
    Committed { nav: u64, url: Url, ok: bool },
    Frame { nav: u64, list: Arc<DisplayList>, height: f32 },
    Title(String),
    Loading(bool),
    Hover { link: Option<Url>, pointer: bool },
    Navigate { url: Url, replace: bool, new_tab: bool, referrer: Option<Url>, post: Option<FormBody> },
    /// A form was submitted on `site` (an origin); for the password manager.
    FormSubmitted { site: String, login: Option<(String, String)>, fields: Vec<(String, String)> },
    /// A text field in the page has keyboard focus (keys must not scroll).
    Editing(bool),
    /// history.pushState/replaceState.
    PushUrl { url: Url, state: Option<String>, replace: bool },
    ScrollTo(f32),
    /// Scroll containers in the page that overflow (for the mouse wheel).
    Scrollers(Vec<raccoon_engine::scroll::ScrollRegion>),
    /// The page asks for fullscreen (true) or left it (false).
    Fullscreen(bool),
    HistoryGo(i32),
    Stats(JsStats),
    /// Whether any media in the page is playing (tabs that play are not
    /// hibernated by the memory saver unless memory is critical).
    Playing(bool),
    /// A new frame of a playing video (sent by the player thread).
    MediaFrame { nav: u64, key: Arc<str>, image: Arc<raccoon_gfx::RgbaImage> },
    /// Developer tools: a new document replaced the old one.
    DevReset,
    /// Developer tools: console messages (appended).
    DevConsole(Vec<crate::devtools::ConsoleEntry>),
    /// Developer tools: finished requests (appended).
    DevNet(Vec<crate::devtools::NetEntry>),
    /// Developer tools: the children of node `parent` (-1: the document).
    DevDom { parent: i64, children: Vec<crate::devtools::DomLine> },
    /// Developer tools: open `path` and select `node`.
    DevReveal { path: Vec<i64>, node: i64 },
    /// What the new document does and may do is kept here.
    Report(Arc<Report>),
    /// The report has news, or a question for the user.
    Tell(Tell),
    /// The page may read the clipboard: answered with `Cmd::Clipboard`.
    ReadClipboard,
    /// A message for the program that embeds the page (embed.rs).
    Embed(String),
    /// The navigation `nav` led to a download or to nothing; the document
    /// of navigation `back` stays (None: there is none).
    Stayed { nav: u64, back: Option<u64> },
    /// Place `at` of `total` (from 0) of the text searched for.
    Found { at: usize, total: usize, y: Option<f32> },
    /// A file field was clicked: answered with `Cmd::Files` to `window`.
    PickFiles { window: frames::WinId, nav: u64, node: i64, multiple: bool, accept: String },
    /// Something the browser has to say about the page (a form field that
    /// is not filled in right).
    Notice(String),
    /// The element picker of AdBlock changed (None: closed).
    Picker(Option<PickState>),
    /// What the user picked is to stay away: rules to keep.
    PickerRules(Vec<String>),
    /// A message for the user, from the page (Notification).
    Notify { title: String, body: String },
}

pub type UpdateSink = Arc<dyn Fn(u64, Update) + Send + Sync>;

// ----------------------------------------------------------------------
// Handle owned by the UI
// ----------------------------------------------------------------------

pub struct ContentHandle {
    window: frames::WinId,
    tx: Sender<Cmd>,
    frozen: Arc<AtomicBool>,
    shutdown: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl ContentHandle {
    pub fn spawn(tab: u64, loader: Arc<Loader>, settings: Settings, sink: UpdateSink, visible: bool, frozen: bool) -> ContentHandle {
        ContentHandle::spawn_at(Place::top(), tab, loader, settings, sink, visible, Arc::new(AtomicBool::new(frozen)))
    }

    /// The same for a document at `place`; frames share the `frozen` flag
    /// of the page they are in.
    fn spawn_at(place: Place, tab: u64, loader: Arc<Loader>, settings: Settings, sink: UpdateSink, visible: bool, frozen_flag: Arc<AtomicBool>) -> ContentHandle {
        let (tx, rx) = channel();
        let inbox = tx.clone();
        let window = place.window;
        frames::register(window, tx.clone(), place.parent, &place.name, !place.worker);
        let shutdown = Arc::new(AtomicBool::new(false));
        let (f2, s2) = (frozen_flag.clone(), shutdown.clone());
        let thread = std::thread::Builder::new()
            .name(format!("raccoon-tab-{tab}"))
            .stack_size(32 << 20)
            .spawn(move || {
                let mut c = Content::new(place, tab, loader, settings, sink, f2, s2, visible, inbox);
                c.run(rx);
            })
            .expect("spawn content thread");
        ContentHandle { window, tx, frozen: frozen_flag, shutdown, thread: Some(thread) }
    }

    pub fn send(&self, c: Cmd) {
        let _ = self.tx.send(c);
    }

    pub fn set_frozen(&self, f: bool) {
        if self.frozen.swap(f, Ordering::SeqCst) != f {
            if let Some(t) = &self.thread {
                t.thread().unpark();
            }
            self.send(Cmd::Wake);
        }
    }
}

impl Drop for ContentHandle {
    fn drop(&mut self) {
        // The thread notices the closed channel, or the interrupt handler
        // notices the flag if a script is running. It is not joined: a
        // blocking module fetch must not hang the UI. It frees everything
        // it owns when it returns.
        self.shutdown.store(true, Ordering::SeqCst);
        frames::unregister(self.window);
        if let Some(t) = self.thread.take() {
            t.thread().unpark();
        }
    }
}

// ----------------------------------------------------------------------
// Shared document state (also reached from script host functions)
// ----------------------------------------------------------------------

struct Timer {
    due: Instant,
    interval: Option<Duration>,
}

/// What keydown, keypress and keyup events say about a key.
struct KeyEvent {
    key: String,
    code: String,
    key_code: u32,
    mods: Mods,
}

impl KeyEvent {
    /// `code`: the physical key, if known ("KeyA").
    fn new(key: &str, code: &str, mods: Mods) -> KeyEvent {
        let key = match key {
            "Super" => "Meta",
            k => k,
        };
        let c = key.chars().next().unwrap_or(' ');
        let single = key.chars().count() == 1;
        let code = if !code.is_empty() {
            code.to_owned()
        } else {
            // Without it, as on a US keyboard.
            match c {
                ' ' if single => "Space".into(),
                _ if !single => key.to_owned(),
                c if c.is_ascii_alphabetic() => format!("Key{}", c.to_ascii_uppercase()),
                c if c.is_ascii_digit() => format!("Digit{c}"),
                _ => String::new(),
            }
        };
        let named = |k: &str| -> u32 {
            match k {
                "Backspace" => 8,
                "Tab" => 9,
                "Enter" => 13,
                "Shift" => 16,
                "Control" => 17,
                "Alt" => 18,
                "Pause" => 19,
                "CapsLock" => 20,
                "Escape" => 27,
                "Space" => 32,
                "PageUp" => 33,
                "PageDown" => 34,
                "End" => 35,
                "Home" => 36,
                "ArrowLeft" => 37,
                "ArrowUp" => 38,
                "ArrowRight" => 39,
                "ArrowDown" => 40,
                "Insert" => 45,
                "Delete" => 46,
                "Meta" => 91,
                "ContextMenu" => 93,
                "NumLock" => 144,
                "ScrollLock" => 145,
                "Semicolon" => 59,
                "Equal" => 61,
                "Comma" => 188,
                "Minus" => 173,
                "Period" => 190,
                "Slash" => 191,
                "Backquote" => 192,
                "BracketLeft" => 219,
                "Backslash" => 220,
                "BracketRight" => 221,
                "Quote" => 222,
                k => k.strip_prefix('F').and_then(|n| n.parse::<u32>().ok()).filter(|n| (1..=24).contains(n)).map_or(0, |n| 111 + n),
            }
        };
        let key_code = if !single {
            named(key)
        } else if c.is_ascii_alphanumeric() {
            c.to_ascii_uppercase() as u32
        } else {
            // By position: other alphabets and shifted digits.
            match (code.strip_prefix("Key"), code.strip_prefix("Digit")) {
                (Some(l), _) | (_, Some(l)) => l.chars().next().map_or(0, |c| c as u32),
                _ => named(&code),
            }
        };
        KeyEvent { key: key.to_owned(), code, key_code, mods }
    }

    /// The init dictionary; `ch`: the character, for keypress.
    fn init<'js>(&self, ctx: &Ctx<'js>, ch: u32) -> rquickjs::Result<Object<'js>> {
        let o = Object::new(ctx.clone())?;
        o.set("bubbles", true)?;
        o.set("cancelable", true)?;
        o.set("composed", true)?;
        o.set("key", self.key.as_str())?;
        o.set("code", self.code.as_str())?;
        o.set("keyCode", if ch != 0 { ch } else { self.key_code })?;
        o.set("charCode", if ch == 13 { 0 } else { ch })?;
        o.set("ctrlKey", self.mods.ctrl)?;
        o.set("shiftKey", self.mods.shift)?;
        o.set("altKey", self.mods.alt)?;
        o.set("metaKey", self.mods.meta)?;
        Ok(o)
    }
}

#[cfg(test)]
mod key_tests {
    use super::{KeyEvent, Mods};

    #[test]
    fn key_codes_as_in_browsers() {
        let k = |key, code| {
            let e = KeyEvent::new(key, code, Mods::default());
            (e.code, e.key_code)
        };
        assert_eq!(k("a", ""), ("KeyA".into(), 65));
        assert_eq!(k("ф", "KeyA"), ("KeyA".into(), 65));
        assert_eq!(k("!", "Digit1"), ("Digit1".into(), 49));
        assert_eq!(k(" ", ""), ("Space".into(), 32));
        assert_eq!(k("Enter", "Enter"), ("Enter".into(), 13));
        assert_eq!(k("F5", ""), ("F5".into(), 116));
        assert_eq!(k(".", "Period"), ("Period".into(), 190));
    }
}

struct ScriptJob {
    node: NodeId,
    src: Option<Url>,
    text: Option<String>,
    module: bool,
    failed: bool,
}

enum Task {
    Script(ScriptJob),
    FetchDone { id: u32, result: Result<raccoon_net::Response, String> },
    Ws { id: u32, ev: raccoon_net::ws::WsEvent },
    Event { target: i64, kind: String, init: String },
    /// The members of a SecurityPolicyViolationEvent, as JSON.
    Csp(String),
    MouseDown { x: f32, y: f32, button: u8, mods: Mods, count: u32 },
    ContextMenu { x: f32, y: f32 },
    /// `selected`: the press selected text, so no default action.
    Click { x: f32, y: f32, button: u8, mods: Mods },
    /// `text`: the characters the key produces, if any.
    Key { key: String, code: String, mods: Mods, text: Option<String> },
    PopState(Option<String>),
    HashChange,
    Message { from: frames::WinId, origin: String, msg: frames::Msg },
    PortMessage { port: u64, msg: frames::Msg },
    WorkerError { window: frames::WinId, error: String },
    Permit { id: u32, yes: bool },
    Clipboard(String),
    Embed(String),
    Audio(crate::audio::Event),
    Crypto(u32, Option<Vec<u8>>),
}

struct Doc {
    /// `prefers-color-scheme: dark` as last applied to this page.
    prefers_dark: bool,
    /// The last user input was a key press (not a mouse press): focus
    /// moved by it is shown (:focus-visible).
    keyboard_input: bool,
    tab: u64,
    nav: u64,
    page: Page,
    fonts: FontContext,
    loader: Arc<Loader>,
    viewport: (f32, f32),
    scroll_y: f32,
    visible: bool,
    referrer: Option<Url>,
    started: Instant,
    ready_state: &'static str,
    timers: HashMap<u32, Timer>,
    next_id: u32,
    raf: bool,
    canvas: crate::canvas::CanvasHost,
    /// requestIdleCallback is waiting for the event loop to go idle.
    idle: bool,
    out: Vec<Update>,
    /// Chosen in `<input type=file>`.
    files: HashMap<NodeId, Vec<std::path::PathBuf>>,
    /// Console messages for the developer tools (shared with Content).
    dev_log: Rc<RefCell<Vec<crate::devtools::ConsoleEntry>>>,
    /// Elements that scrolled since their last `scroll` event.
    scrolled: Vec<NodeId>,
    /// Text field selections (anchor, focus) in chars; absent = caret at end.
    sel: HashMap<NodeId, (usize, usize)>,
    /// Element ids already offered to Window named access.
    named_ids: std::collections::HashSet<String>,
    /// Forms script submitted (form, submitter); the submit event already ran.
    submits: Vec<(NodeId, Option<NodeId>)>,
    current_script: Option<NodeId>,
    started_scripts: HashSet<NodeId>,
    /// External scripts inserted by script, waiting for their text.
    inserted: Vec<ScriptJob>,
    styles_changed: bool,
    form_values: HashMap<NodeId, String>,
    form_checked: HashMap<NodeId, bool>,
    /// The text field that has keyboard focus.
    focus: Option<NodeId>,
    max_nodes: usize,
    pending_sheets: usize,
    pending_scripts: usize,
    pending_fetches: HashSet<u32>,
    /// Open WebSockets (dropping one closes it).
    sockets: HashMap<u32, raccoon_net::ws::WsHandle>,
    inbox: Sender<Cmd>,
    /// Images fetched for `<img>` elements outside the document, by URL.
    detached_images: HashMap<String, Vec<NodeId>>,
    /// `blob:` URLs the loader can open.
    blobs: raccoon_net::BlobUrls,
    media: crate::media::MediaHost,
    audio: Rc<RefCell<crate::audio::AudioHost>>,
    frames: FrameHost,
    csp: Arc<Csp>,
    /// A worklet's script is being asked for, not data.
    worklet: bool,
    /// When the user last pressed a button or key here.
    last_input: Option<Instant>,
    ads: ads::Ads,
}

impl Doc {
    /// The selection of text field `n`, clamped to its value.
    fn field_sel(&self, n: NodeId) -> (usize, usize) {
        let len = field_value(self, n).chars().count();
        let (a, f) = self.sel.get(&n).copied().unwrap_or((len, len));
        (a.min(len), f.min(len))
    }

    fn set_field_sel(&mut self, n: NodeId, a: usize, f: usize) {
        self.sel.insert(n, (a, f));
        self.sync_edit();
    }

    /// Show the caret of the focused field.
    fn sync_edit(&mut self) {
        let e = self.focus.map(|n| {
            let (a, f) = self.field_sel(n);
            (n, a, f)
        });
        self.page.set_edit(e);
    }

    /// The char offset in text field `n` nearest viewport point (x, y).
    fn field_offset_at(&mut self, n: NodeId, x: f32, y: f32) -> usize {
        self.ensure_layout();
        let value = field_value(self, n);
        let is_pw = self.page.doc.element(n).and_then(|e| e.attr("type")).map_or(false, |t| t.eq_ignore_ascii_case("password"));
        let shown: String = if is_pw { "•".repeat(value.chars().count()) } else { value.clone() };
        let textarea = self.page.doc.tag_name(n) == Some("textarea");
        let Some((content, lines)) = self.page.control_lines(n) else { return value.chars().count() };
        let Some(st) = self.page.computed_style(n).cloned() else { return 0 };
        let face = self.fonts.resolve(&st.font_family, raccoon_engine::font::FaceStyle::of(&st));
        let py = y + self.scroll_y;
        let parts: Vec<&str> = if textarea { shown.split('\n').collect() } else { vec![shown.as_str()] };
        let li = if textarea { lines.iter().position(|(r, _)| py < r.bottom()).unwrap_or(lines.len().saturating_sub(1)).min(parts.len().saturating_sub(1)) } else { 0 };
        let start = lines.get(li).map_or(content.x, |l| l.1);
        let line: Vec<char> = parts.get(li).map_or(Vec::new(), |p| p.chars().collect());
        // A single-line field scrolled to keep the caret visible (see paint).
        let mut dx = 0.0;
        if !textarea {
            if let Some((_, _, f)) = self.page.state.edit.filter(|e| e.0 == n) {
                let pre: String = line.iter().take(f).collect();
                dx = (start + self.fonts.measure(face, st.font_size, &pre) - (content.right() - 1.0)).max(0.0);
            }
        }
        let rel = x + dx - start;
        let mut col = line.len();
        let mut prev = 0.0;
        for i in 1..=line.len() {
            let w = self.fonts.measure(face, st.font_size, &line[..i].iter().collect::<String>());
            if rel < (prev + w) / 2.0 {
                col = i - 1;
                break;
            }
            prev = w;
        }
        parts[..li].iter().map(|p| p.chars().count() + 1).sum::<usize>() + col
    }

    fn nav_id(&self) -> NavId {
        NavId { tab: self.tab, nav: self.nav }
    }

    /// Make styles and layout current (for geometry queries).
    fn ensure_layout(&mut self) {
        if self.styles_changed {
            self.styles_changed = false;
            self.page.rescan_stylesheets();
            for u in self.page.take_stylesheet_requests() {
                self.pending_sheets += 1;
                let (listed, el) = self.sheet_element(&u);
                under(&el, || self.loader.stylesheet(self.nav_id(), u, Some(&self.page.url), listed));
            }
        }
        if self.page.needs_layout() || self.page.root_box().is_none() {
            self.filter_scan();
            let (w, h) = self.viewport;
            let t = std::time::Instant::now();
            self.page.layout(&mut self.fonts, w, h);
            let budget = raccoon_gfx::quality::web_fonts() as usize;
            for u in self.page.take_font_requests(budget) {
                self.loader.font(self.nav_id(), u, Some(&self.page.url));
            }
            if std::env::var_os("RACCOON_LAYOUT_LOG").is_some() {
                eprintln!("raccoon[layout] forced {:.1} ms", t.elapsed().as_secs_f64() * 1000.0);
            }
        }
    }

    /// Note a DOM change below `node` (restyle, and rescan if it is CSS).
    /// An attribute of `node` changed.
    fn changed_attr(&mut self, node: NodeId, name: &str) {
        self.page.note_attr(node, name);
        if matches!(name, "class" | "id") {
            self.ad_renamed(node);
        }
        self.check_sheets(node);
        if self.frames.any && matches!(name, "src" | "srcdoc" | "name" | "sandbox" | "loading") && self.page.doc.tag_name(node) == Some("iframe") {
            self.frames.dirty = true;
        }
    }

    /// The children of `node` changed; `moved` was inserted there.
    fn changed_children(&mut self, node: NodeId, moved: Option<NodeId>) {
        self.frames.dirty = self.frames.any;
        self.page.note_children(node, moved);
        self.check_sheets(node);
    }

    /// The text in `node` changed.
    fn changed_text(&mut self, node: NodeId) {
        self.page.note_text(node);
        self.check_sheets(node);
    }

    /// A change at `node` may have touched a `<style>` or `<link>`.
    fn check_sheets(&mut self, node: NodeId) {
        let doc = &self.page.doc;
        let mut n = Some(node);
        for _ in 0..2 {
            let Some(x) = n else { break };
            if matches!(doc.tag_name(x), Some("style") | Some("link")) {
                self.styles_changed = true;
            }
            n = doc.node(x).parent;
        }
    }

    fn valid(&self, id: i64) -> Option<NodeId> {
        (id >= 0 && (id as usize) < self.page.doc.nodes.len()).then_some(NodeId(id as u32))
    }

    fn can_create(&self) -> bool {
        self.page.doc.nodes.len() < self.max_nodes
    }
}

// ----------------------------------------------------------------------
// The script sandbox
// ----------------------------------------------------------------------

struct Guard {
    deadline: Cell<Instant>,
    timed_out: Cell<bool>,
    /// Up to when the scripts' work is accounted for, and what of it the
    /// page's report has not heard of.
    since: Cell<Instant>,
    worked: Cell<Duration>,
}

impl Guard {
    /// Account for the work since the last time. Pages that overdo it get
    /// a rest here.
    fn work(&self, place: &Place, stop: &AtomicBool, all: bool) {
        let now = Instant::now();
        // Longer steps are natives: layout, or waiting for something.
        let d = now.saturating_duration_since(self.since.replace(now));
        let total = self.worked.get() + if d < Duration::from_millis(50) { d } else { Duration::ZERO };
        self.worked.set(total);
        let waited = WAITED.with(|w| w.take());
        self.deadline.set(self.deadline.get() + waited);
        if total < Duration::from_millis(10) && !(all && place.report.throttled()) {
            return;
        }
        self.worked.set(Duration::ZERO);
        let rest = place.report.worked(total, place.worker);
        let end = Instant::now() + rest.min(Duration::from_secs(2));
        while !stop.load(Ordering::Relaxed) && place.report.throttled() {
            let Some(left) = end.checked_duration_since(Instant::now()) else { break };
            std::thread::sleep(left.min(Duration::from_millis(50)));
        }
        self.deadline.set(self.deadline.get() + rest);
        self.since.set(Instant::now());
    }
}

thread_local! {
    /// Time a script spent waiting for the user's answer: does not count
    /// against its time limit.
    static WAITED: Cell<Duration> = const { Cell::new(Duration::ZERO) };
    /// The page's host object, where the prelude keeps the hooks the
    /// content thread calls (one sandbox per content thread).
    static HOOKS: std::cell::RefCell<Option<rquickjs::Persistent<Object<'static>>>> = const { std::cell::RefCell::new(None) };
}

/// A hook the prelude installed on the host object.
fn hook<'js>(ctx: &Ctx<'js>, name: &str) -> rquickjs::Result<Function<'js>> {
    // RACCOON_HOOK_LOG: every call the browser makes into the page's JS.
    static LOG: OnceLock<Option<Instant>> = OnceLock::new();
    if let Some(t0) = LOG.get_or_init(|| std::env::var_os("RACCOON_HOOK_LOG").map(|_| Instant::now())) {
        eprintln!("raccoon[hook] {:.1} {name}", t0.elapsed().as_secs_f64() * 1000.0);
    }
    let host = HOOKS.with(|h| h.borrow().clone()).ok_or(rquickjs::Error::Unknown)?;
    host.restore(ctx)?.get(name)
}

impl Drop for Js {
    fn drop(&mut self) {
        // The handle must go before the runtime it points into.
        crate::wasm::close();
        HOOKS.with(|h| *h.borrow_mut() = None);
    }
}

struct Js {
    // Field order is drop order: the context before its runtime.
    ctx: Context,
    rt: Runtime,
    guard: Rc<Guard>,
    timeouts: u32,
}

fn media_log_enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("RACCOON_MEDIA_LOG").is_some())
}

macro_rules! mlog {
    ($($t:tt)*) => {
        if media_log_enabled() {
            eprintln!("raccoon[media]: {}", format!($($t)*));
        }
    };
}

/// Whether scripts may read the pixels of image element `n`.
fn may_read(d: &Doc, n: NodeId, u: &Url) -> bool {
    matches!(u.scheme(), "data" | "blob")
        || u.origin() == d.page.url.origin()
        || (d.canvas.shared.contains(u.as_str()) && d.page.doc.element(n).map_or(false, |e| e.attr("crossorigin").is_some()))
}

#[cfg(feature = "gl")]
fn webgl_enabled() -> bool {
    crate::settings::WEBGL.load(std::sync::atomic::Ordering::Relaxed)
}

fn js_log_enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("RACCOON_JS_LOG").is_some())
}

type Stored = HashMap<String, HashMap<String, String>>;

/// What the pages of an origin keep in localStorage (a program that embeds Raccoon saves it with its own files).
pub fn stored(origin: &str) -> HashMap<String, String> {
    local_storage(origin).get(origin).cloned().unwrap_or_default()
}
pub fn set_stored(origin: &str, items: HashMap<String, String>) {
    local_storage(origin).insert(origin.to_owned(), items);
    site_data::changed(Kind::Local, origin, "");
}

fn all_stored() -> std::sync::MutexGuard<'static, Stored> {
    static S: OnceLock<Mutex<Stored>> = OnceLock::new();
    S.get_or_init(|| Mutex::new(HashMap::new())).lock().unwrap_or_else(|e| e.into_inner())
}

/// localStorage, with what the profile keeps for `origin`.
fn local_storage(origin: &str) -> std::sync::MutexGuard<'static, Stored> {
    let mut m = all_stored();
    if let Some(row) = site_data::first(Kind::Local, origin).and_then(|r| r.into_iter().next()) {
        m.insert(origin.to_owned(), row.chunks_exact(2).map(|p| (p[0].clone(), p[1].clone())).collect());
    }
    m
}

/// The row of an origin to save; None: nothing is stored.
pub fn stored_row(origin: &str) -> Option<Vec<String>> {
    let m = all_stored();
    let items = m.get(origin).filter(|i| !i.is_empty())?;
    Some(items.iter().flat_map(|(k, v)| [k.clone(), v.clone()]).collect())
}

pub fn clear_stored() {
    all_stored().clear();
}

struct NullOr<T>(Option<T>);

impl<'js, T: IntoJs<'js>> IntoJs<'js> for NullOr<T> {
    fn into_js(self, ctx: &Ctx<'js>) -> rquickjs::Result<Value<'js>> {
        match self.0 {
            Some(v) => v.into_js(ctx),
            None => Ok(Value::new_null(ctx.clone())),
        }
    }
}

/// The page's import map: specifier (or prefix ending in `/`) to URL.
type ImportMap = Rc<RefCell<Vec<(String, String)>>>;

struct UrlResolver {
    imports: ImportMap,
}

impl Resolver for UrlResolver {
    fn resolve<'js>(&mut self, _ctx: &Ctx<'js>, base: &str, name: &str, _attrs: Option<rquickjs::loader::ImportAttributes<'js>>) -> rquickjs::Result<String> {
        {
            let map = self.imports.borrow();
            if let Some((_, to)) = map.iter().find(|(k, _)| k == name) {
                return Ok(to.clone());
            }
            // Longest matching prefix entry ("lib/" -> "https://cdn/lib/").
            if let Some((k, to)) = map.iter().filter(|(k, _)| k.ends_with('/') && name.starts_with(k.as_str())).max_by_key(|(k, _)| k.len()) {
                if let Ok(u) = Url::parse(to).and_then(|t| t.join(&name[k.len()..])) {
                    return Ok(u.to_string());
                }
            }
        }
        let relative = name.starts_with("./") || name.starts_with("../") || name.starts_with('/');
        let absolute = Url::parse(name).ok().filter(|u| matches!(u.scheme(), "http" | "https" | "data"));
        if let Some(u) = absolute {
            return Ok(u.to_string());
        }
        if !relative {
            return Err(rquickjs::Error::new_resolving_message(base, name, "bare module specifiers are not supported"));
        }
        Url::parse(base).and_then(|b| b.join(name)).map(|u| u.to_string()).map_err(|_| rquickjs::Error::new_resolving(base, name))
    }
}

struct UrlLoader {
    referrer: Url,
}

impl ModLoader for UrlLoader {
    fn load<'js>(&mut self, ctx: &Ctx<'js>, name: &str, _attrs: Option<rquickjs::loader::ImportAttributes<'js>>) -> rquickjs::Result<Module<'js, rquickjs::module::Declared>> {
        let url = Url::parse(name).map_err(|_| rquickjs::Error::new_loading(name))?;
        let req = crate::loader::module_request(url, Some(self.referrer.clone()));
        let resp = raccoon_net::request(&req).map_err(|e| rquickjs::Error::new_loading_message(name, e))?;
        if resp.status >= 400 {
            return Err(rquickjs::Error::new_loading_message(name, format!("HTTP {}", resp.status)));
        }
        let text = raccoon_net::decode_text(&resp.body, &resp.content_type);
        declare_module(ctx, name, text)
    }
}

/// Declare a module and set its `import.meta.url`.
fn declare_module<'js>(ctx: &Ctx<'js>, name: &str, src: String) -> rquickjs::Result<Module<'js, rquickjs::module::Declared>> {
    offer_ids(ctx);
    let m = Module::declare(ctx.clone(), name, src)?;
    let meta = m.meta()?;
    meta.set("url", name.split("#inline-").next().unwrap_or(name))?;
    Ok(m)
}

fn describe_error(ctx: &Ctx<'_>, e: rquickjs::Error) -> String {
    if let rquickjs::Error::Exception = e {
        let v = ctx.catch();
        if let Some(ex) = v.as_exception() {
            let msg = ex.message().unwrap_or_default();
            let stack = ex.stack().unwrap_or_default();
            return if stack.is_empty() { msg } else { format!("{msg}\n{stack}") };
        }
        return v
            .as_string()
            .and_then(|s| s.to_string().ok())
            .unwrap_or_else(|| format!("uncaught {}", v.type_name()));
    }
    e.to_string()
}

// ----------------------------------------------------------------------
// The content loop
// ----------------------------------------------------------------------

struct Content {
    place: Place,
    bypass: bool,
    /// The next document comes from the page around it (srcdoc).
    srcdoc: bool,
    /// `Reporting-Endpoints`, and how many reports went out.
    report_groups: Vec<(String, Url)>,
    reports_sent: u32,
    /// The frame the pointer is over, the one a button went down in, and
    /// the one that gets the keys.
    frame_hover: Option<NodeId>,
    frame_press: Option<NodeId>,
    frame_focus: Option<NodeId>,
    /// The frame an open drop-down belongs to, and its node there.
    frame_popup: Option<(NodeId, i64)>,
    /// A press on a cover of AdBlock.
    cover_press: Option<NodeId>,
    /// The site this page warns of.
    danger: Option<Url>,
    /// The frame that waits for the clipboard.
    frame_clipboard: Option<frames::WinId>,
    /// This tab's own command channel (WebSocket threads report here).
    inbox: Sender<Cmd>,
    tab: u64,
    nav: u64,
    loader: Arc<Loader>,
    settings: Settings,
    sink: UpdateSink,
    frozen: Arc<AtomicBool>,
    shutdown: Arc<AtomicBool>,
    visible: bool,
    viewport: (f32, f32),
    scroll_y: f32,
    // Field order: the sandbox goes before the document it references.
    js: Option<Js>,
    doc: Option<Rc<RefCell<Doc>>>,
    js_state: JsState,
    load_started: Instant,
    loading: bool,
    styles_ready: bool,
    pending_images: usize,
    last_layout: Option<Instant>,
    /// The search in the page, while there is one.
    found: Option<FindState>,
    /// The frame with the current match.
    found_in: Option<NodeId>,
    need_frame: bool,
    anchor: Option<String>,
    ordered: VecDeque<ScriptJob>,
    async_scripts: Vec<ScriptJob>,
    tasks: VecDeque<Task>,
    dcl_fired: bool,
    load_fired: bool,
    last_frame: Instant,
    /// How long the last animation frame's callbacks ran.
    frame_cost: Duration,
    /// The last look at CSS animations, and what a frame of them costs.
    last_anim: Instant,
    anim_cost: Duration,
    refresh: Option<(Instant, Url)>,
    hover_node: Option<NodeId>,
    hover_link: Option<Url>,
    last_move: Instant,
    pending_move: Option<(f32, f32)>,
    /// pointerdown/mousedown already went to the page for the click in
    /// progress, at this element.
    mouse_down: Option<Option<NodeId>>,
    /// What a press-and-drag is selecting.
    drag: Option<Drag>,
    /// Multi-click counting: (time, x, y, count) of the last press.
    last_press: (Instant, f32, f32, u32),
    last_scroll_event: Instant,
    scroll_event_pending: bool,
    /// Scroll regions last sent to the browser.
    last_scrollers: Vec<raccoon_engine::scroll::ScrollRegion>,
    last_stats: Option<JsStats>,
    last_stats_at: Instant,
    last_title: String,
    /// sessionStorage lives as long as the tab.
    session: Rc<RefCell<HashMap<String, HashMap<String, String>>>>,
    referrer: Option<Url>,
    plugins: Arc<Vec<crate::plugins::ActivePlugin>>,
    /// A page text field has focus (reported to the UI).
    editing: bool,
    /// Undo/redo history of text fields, for the document `undo_doc`.
    undo: HashMap<NodeId, FieldUndo>,
    undo_doc: usize,
    last_media_poll: Instant,
    media_playing: bool,
    /// Web Audio can be heard.
    audio_playing: bool,
    /// Developer tools: a panel is attached and gets updates.
    dev_attached: bool,
    /// The last console messages and requests of the current document.
    dev_console: VecDeque<crate::devtools::ConsoleEntry>,
    dev_net: VecDeque<crate::devtools::NetEntry>,
    /// Console messages logged since the last flush (shared with the
    /// document and the script runtime).
    dev_log: Rc<RefCell<Vec<crate::devtools::ConsoleEntry>>>,
    /// Promise rejections without a handler yet: (promise address, message).
    rejections: Rc<RefCell<Vec<(usize, String)>>>,
}

impl Content {
    fn new(
        place: Place,
        tab: u64,
        loader: Arc<Loader>,
        settings: Settings,
        sink: UpdateSink,
        frozen: Arc<AtomicBool>,
        shutdown: Arc<AtomicBool>,
        visible: bool,
        inbox: Sender<Cmd>,
    ) -> Content {
        let now = Instant::now();
        Content {
            place,
            frame_hover: None,
            frame_press: None,
            frame_focus: None,
            frame_popup: None,
            cover_press: None,
            danger: None,
            frame_clipboard: None,
            srcdoc: false,
            bypass: false,
            report_groups: Vec::new(),
            reports_sent: 0,
            inbox,
            tab,
            nav: 0,
            loader,
            js_state: if settings.javascript { JsState::Idle } else { JsState::Disabled },
            settings,
            sink,
            frozen,
            shutdown,
            visible,
            viewport: (800.0, 600.0),
            scroll_y: 0.0,
            js: None,
            doc: None,
            load_started: now,
            loading: false,
            styles_ready: false,
            pending_images: 0,
            last_layout: None,
            found: None,
            found_in: None,
            need_frame: false,
            anchor: None,
            ordered: VecDeque::new(),
            async_scripts: Vec::new(),
            tasks: VecDeque::new(),
            dcl_fired: false,
            load_fired: false,
            last_frame: now,
            frame_cost: Duration::ZERO,
            last_anim: now,
            anim_cost: Duration::ZERO,
            refresh: None,
            hover_node: None,
            hover_link: None,
            last_move: now,
            pending_move: None,
            mouse_down: None,
            drag: None,
            last_press: (Instant::now(), -1e9, -1e9, 0),
            last_scroll_event: now,
            scroll_event_pending: false,
            last_scrollers: Vec::new(),
            last_stats: None,
            last_stats_at: now,
            last_title: String::new(),
            session: Rc::new(RefCell::new(HashMap::new())),
            referrer: None,
            plugins: Arc::new(Vec::new()),
            editing: false,
            undo: HashMap::new(),
            undo_doc: 0,
            last_media_poll: now,
            media_playing: false,
            audio_playing: false,
            dev_attached: false,
            dev_console: VecDeque::new(),
            dev_net: VecDeque::new(),
            dev_log: Rc::new(RefCell::new(Vec::new())),
            rejections: Rc::new(RefCell::new(Vec::new())),
        }
    }

    fn media_host(&self) -> crate::media::MediaHost {
        let (sink, tab, nav) = (self.sink.clone(), self.tab, self.nav);
        let frames: crate::media::player::FrameSink = Arc::new(move |key, image| sink(tab, Update::MediaFrame { nav, key, image }));
        crate::media::MediaHost::new(tab, nav, self.settings.render.media_limits(), frames)
    }

    fn audio_host(&mut self) -> Rc<RefCell<crate::audio::AudioHost>> {
        self.audio_playing = false;
        let (inbox, nav) = (std::sync::Mutex::new(self.inbox.clone()), self.nav);
        let notify: crate::audio::Notify = Arc::new(move |ev| {
            let _ = inbox.lock().unwrap_or_else(|e| e.into_inner()).send(Cmd::Audio { nav, ev });
        });
        Rc::new(RefCell::new(crate::audio::AudioHost::new(notify)))
    }

    /// Let players advance, and tell the page what happened.
    fn poll_media(&mut self) {
        self.last_media_poll = Instant::now();
        let Some(doc) = self.doc.clone() else { return };
        let mut ticks = Vec::new();
        {
            let mut d = doc.borrow_mut();
            if d.media.is_empty() {
                return;
            }
            let visible = d.visible;
            let ids: Vec<u32> = d.media.players.keys().copied().collect();
            let mut relayout = false;
            for id in ids {
                let node = d.media.players[&id].node;
                let connected = {
                    let mut n = Some(node);
                    let mut ok = false;
                    while let Some(x) = n {
                        if x == NodeId::ROOT {
                            ok = true;
                            break;
                        }
                        n = d.page.doc.node(x).parent;
                    }
                    ok
                };
                let rect = if connected { d.page.element_rect(node) } else { None };
                let entry = d.media.players.get_mut(&id).unwrap();
                // Taken out of the document: pause (as browsers do). One that
                // was never in it, `new Audio()`, plays all the same.
                if !connected && std::mem::take(&mut entry.connected) {
                    if !entry.player.shared.lock().paused {
                        entry.player.pause();
                        entry.player.queue("pause");
                    }
                }
                entry.connected |= connected;
                let (w, h) = rect.map_or((0.0, 0.0), |r| (r.w, r.h));
                entry.player.set_target((w * 1.5) as u32, (h * 1.5) as u32, visible && w > 0.0);
                let p = entry.player.poll();
                let key = entry.player.key.clone();
                if p.resized && p.size.0 > 0 {
                    if let Ok(u) = Url::parse(&key) {
                        d.page.set_image_size(&u, p.size.0 as f32, p.size.1 as f32);
                    }
                    if d.page.doc.element(node).map_or(false, |e| e.name == "video" && e.attr(raccoon_engine::build::MEDIA_FRAME_ATTR) != Some(&*key)) {
                        d.page.doc.set_attr(node, raccoon_engine::build::MEDIA_FRAME_ATTR, &key);
                        d.changed_attr(node, raccoon_engine::build::MEDIA_FRAME_ATTR);
                    }
                    relayout = true;
                }
                if !p.events.is_empty() {
                    mlog!("player {id}: {:?} t={:.2} ready={} paused={}", p.events, p.time, p.ready, p.paused);
                }
                ticks.push((id, node, p));
            }
            if relayout {
                self.need_frame = true;
            }
            let playing = ticks.iter().any(|(_, _, p)| !p.paused);
            if playing != self.media_playing {
                self.media_playing = playing;
                self.send(Update::Playing(playing || self.audio_playing));
            }
        }
        if self.js.is_none() || self.is_frozen() {
            return;
        }
        self.call_js(move |ctx| {
            let Ok(f) = hook(&ctx, "hookMediaTick") else { return Ok(()) };
            for (id, node, p) in ticks {
                if p.events.is_empty() {
                    continue; // the page reads the time synchronously
                }
                let ev: Vec<String> = p.events.iter().map(|e| e.to_string()).collect();
                let b = |v: bool| if v { 1.0 } else { 0.0 };
                let info = vec![p.time, p.ready as f64, b(p.paused), b(p.seeking), b(p.ended), p.duration, p.size.0 as f64, p.size.1 as f64];
                f.call::<_, Value>((id, node.0, ev, info))?;
            }
            Ok(())
        });
    }

    /// `<video autoplay>` and `<audio autoplay>` start once the page has
    /// loaded (not at the Potato setting, which saves the memory and CPU).
    fn autoplay_media(&mut self) {
        if self.settings.render == crate::settings::RenderQuality::Potato {
            return;
        }
        let Some(doc) = self.doc.clone() else { return };
        let mut d = doc.borrow_mut();
        let mut nodes = d.page.doc.elements_by_tag("video");
        nodes.extend(d.page.doc.elements_by_tag("audio"));
        for n in nodes {
            if d.is_covered(n) || d.page.doc.element(n).map_or(true, |e| e.attr("autoplay").is_none()) || d.media.for_node(n).is_some() {
                continue;
            }
            let Some(url) = media_src(&d, n) else { continue };
            if d.media.players.len() >= 4 {
                break;
            }
            let referrer = Some(d.page.url.clone());
            let visible = d.visible;
            let id = d.media.create(n, Some((url, referrer)), visible);
            let muted = d.page.doc.element(n).map_or(false, |e| e.attr("muted").is_some());
            let looping = d.page.doc.element(n).map_or(false, |e| e.attr("loop").is_some());
            let p = d.media.get(id).unwrap();
            p.set_volume(1.0, muted);
            p.looping = looping;
            p.play();
            p.queue("play");
        }
    }

    /// Click on a video with native controls (or any video when scripts
    /// are off): play/pause.
    fn toggle_media(&mut self, node: NodeId) -> bool {
        let Some(doc) = self.doc.clone() else { return false };
        let mut d = doc.borrow_mut();
        let Some(e) = d.page.doc.element(node) else { return false };
        if !matches!(e.name.as_str(), "video" | "audio") {
            return false;
        }
        if e.attr("controls").is_none() && self.js.is_some() {
            return false;
        }
        let id = match d.media.for_node(node) {
            Some(id) => id,
            None => {
                let Some(url) = media_src(&d, node) else { return false };
                let referrer = Some(d.page.url.clone());
                let visible = d.visible;
                d.media.create(node, Some((url, referrer)), visible)
            }
        };
        let p = d.media.get(id).unwrap();
        if p.shared.lock().paused {
            p.play();
            p.queue("play");
        } else {
            p.pause();
            p.queue("pause");
        }
        drop(d);
        self.last_media_poll = Instant::now() - MEDIA_POLL;
        true
    }

    fn send(&self, u: Update) {
        (self.sink)(self.tab, u);
    }

    fn is_frozen(&self) -> bool {
        self.frozen.load(Ordering::SeqCst)
    }

    /// A page in a tab starts with a clean slate; frames share its report.
    fn new_report(&mut self) {
        if self.place.parent.is_none() {
            self.place.report.close();
            let (sink, tab) = (self.sink.clone(), self.tab);
            self.place.report = Report::new(Arc::new(move |t| sink(tab, Update::Tell(t))));
        }
        self.watch();
    }

    /// Have this thread's requests listed in the page's report.
    fn watch(&self) {
        let r = self.place.report.clone();
        raccoon_net::watch(Some(Arc::new(move |u: &Url, what| r.saw(u, what))));
    }

    fn run(&mut self, rx: Receiver<Cmd>) {
        loop {
            if self.shutdown.load(Ordering::SeqCst) {
                break;
            }
            let wait = self.next_wake().map(|t| t.saturating_duration_since(Instant::now()));
            let first = match wait {
                Some(d) => match rx.recv_timeout(d) {
                    Ok(c) => Some(c),
                    Err(RecvTimeoutError::Timeout) => None,
                    Err(RecvTimeoutError::Disconnected) => break,
                },
                None => match rx.recv() {
                    Ok(c) => Some(c),
                    Err(_) => break,
                },
            };
            if let Some(c) = first {
                self.handle(c);
            }
            while let Ok(c) = rx.try_recv() {
                self.handle(c);
            }
            if self.shutdown.load(Ordering::SeqCst) {
                break;
            }
            self.tick();
        }
        // Drop the sandbox before the document its host functions refer to.
        self.js = None;
        self.doc = None;
    }

    /// When the loop must wake up next without a message.
    fn next_wake(&self) -> Option<Instant> {
        let mut next: Option<Instant> = None;
        let mut at = |t: Instant| next = Some(next.map_or(t, |n: Instant| n.min(t)));
        if self.doc.is_some() && !self.styles_ready {
            at(self.load_started + STYLE_TIMEOUT);
        }
        if self.need_frame && self.visible && self.styles_ready {
            if let Some(l) = self.last_layout {
                at(l + self.settings.render.relayout_interval());
            } else {
                at(Instant::now());
            }
        }
        if let Some((t, _)) = &self.refresh {
            at(*t);
        }
        if self.visible && self.styles_ready {
            if let Some(ms) = self.doc.as_ref().and_then(|d| d.borrow().page.next_animation()) {
                at((self.last_anim + self.anim_interval()).max(Instant::now() + Duration::from_secs_f64(ms.min(1e6) / 1000.0)));
            }
        }
        if self.visible && self.canvas_waiting() {
            at(Instant::now() + Duration::from_millis(1));
        }
        if self.pending_move.is_some() {
            at(self.last_move + Duration::from_millis(30));
        }
        if self.scroll_event_pending {
            at(self.last_scroll_event + Duration::from_millis(50));
        }
        if self.js.is_some() && !self.is_frozen() {
            if !self.tasks.is_empty() {
                at(Instant::now());
            }
            if let Some(doc) = &self.doc {
                let d = doc.borrow();
                let min = if self.visible { Duration::ZERO } else { BACKGROUND_TIMER_MIN };
                for t in d.timers.values() {
                    at(t.due.max(d.started + min));
                }
                if d.raf && self.visible {
                    at(self.last_frame + self.raf_interval());
                }
                if d.idle {
                    at(Instant::now() + Duration::from_millis(1));
                }
            }
            at(Instant::now() + Duration::from_secs(1)); // stats
        }
        if !self.load_fired && self.doc.as_ref().is_some_and(|d| d.borrow().frames.busy()) {
            at((self.load_started + content_frames::LOAD_WAIT).max(Instant::now() + Duration::from_millis(5)));
        }
        if self.doc.as_ref().map_or(false, |d| !d.borrow().media.is_empty()) {
            at(self.last_media_poll + MEDIA_POLL);
        }
        next
    }

    fn handle(&mut self, c: Cmd) {
        let Some(c) = self.ad_input(c) else { return };
        let Some(c) = self.route_input(c) else { return };
        match c {
            Cmd::Frame { window, update } => self.on_frame(window, update),
            Cmd::Message { from, origin, target, msg } => {
                if self.js.is_some() && self.doc.as_ref().is_some_and(|d| target == "*" || target == d.borrow().origin()) {
                    self.tasks.push_back(Task::Message { from, origin, msg });
                }
            }
            Cmd::PortMessage { port, msg } => {
                if self.js.is_some() {
                    self.tasks.push_back(Task::PortMessage { port, msg });
                }
            }
            Cmd::Go { url, referrer, post, replace } => {
                if matches!(url.scheme(), "http" | "https" | "data" | "blob" | "file") {
                    self.send(Update::Navigate { url, replace, new_tab: false, referrer, post });
                }
            }
            Cmd::Permit { nav, id, yes } => {
                if nav == self.nav {
                    self.tasks.push_back(Task::Permit { id, yes });
                }
            }
            Cmd::Audio { nav, ev } if nav == self.nav => match ev {
                crate::audio::Event::Audible(on) => {
                    self.audio_playing = on;
                    self.send(Update::Playing(on || self.media_playing));
                }
                ev => self.tasks.push_back(Task::Audio(ev)),
            },
            Cmd::Audio { .. } => {}
            Cmd::Crypto { nav, id, result } => {
                if nav == self.nav {
                    self.tasks.push_back(Task::Crypto(id, result));
                }
            }
            Cmd::Csp { nav, violation } => {
                if nav == self.nav {
                    self.csp_violated(*violation);
                }
            }
            Cmd::Clipboard(t) => match self.frame_clipboard.take() {
                Some(w) => {
                    frames::send(w, Cmd::Clipboard(t));
                }
                None => self.tasks.push_back(Task::Clipboard(t)),
            },
            Cmd::Work { url, module, code, referrer } => self.work(url, module, code, referrer),
            Cmd::WorkerEnd { window, error } => match error {
                Some(error) => self.tasks.push_back(Task::WorkerError { window, error }),
                None => {
                    if let Some(d) = &self.doc {
                        d.borrow_mut().frames.workers.remove(&window);
                    }
                }
            },
            Cmd::Unfocus => {
                self.set_focus(None);
                self.set_page_focus(None);
                self.need_frame = true;
            }
            Cmd::Bypass => self.bypass = true,
            Cmd::Pick(p) => self.pick(p),
            Cmd::Print => {
                self.call_js(|ctx| hook(ctx, "hookPrint")?.call::<_, ()>((true,)));
                self.print();
                self.call_js(|ctx| hook(ctx, "hookPrint")?.call::<_, ()>((false,)));
            }
            Cmd::Navigate { nav, url, referrer, post } => {
                // The same page again: ask whether it is still good.
                let plain = |u: &Url| u.as_str().split('#').next().unwrap_or("").to_owned();
                let again = post.is_none() && self.doc.as_ref().is_some_and(|d| plain(&d.borrow().page.url) == plain(&url));
                let bypass = std::mem::take(&mut self.bypass);
                cache::enter(if bypass { cache::Use::Reload } else if again { cache::Use::NoCache } else { cache::Use::Default });
                self.nav = nav;
                self.load_started = Instant::now();
                self.loading = true;
                self.anchor = url.fragment().map(str::to_owned);
                self.referrer = referrer.clone();
                self.send(Update::Loading(true));
                self.new_report();
                self.loader.navigate(NavId { tab: self.tab, nav }, url, referrer.as_ref(), post, self.settings.javascript && self.place.sandbox.scripts);
                // Its parts load as usual, or all anew.
                if !bypass {
                    cache::enter(cache::Use::Default);
                }
            }
            Cmd::LoadHtml { nav, url, html } => {
                self.nav = nav;
                self.load_started = Instant::now();
                self.loading = true;
                self.anchor = None;
                self.referrer = None;
                self.new_report();
                self.srcdoc = self.place.parent.is_some();
                let resp = raccoon_net::Response { url: url.clone(), status: 200, content_type: "text/html;charset=utf-8".into(), body: html.into_bytes(), ..Default::default() };
                self.commit(url, Ok(resp));
            }
            Cmd::Autofill { site, logins, fields } => self.autofill(&site, &logins, &fields),
            Cmd::Plugins(p) => self.plugins = p,
            Cmd::Load(ev) => self.on_load(ev),
            Cmd::Ws { nav, id, ev } => {
                if nav == self.nav {
                    self.tasks.push_back(Task::Ws { id, ev });
                }
            }
            Cmd::Viewport { w, h } => {
                if (w, h) != self.viewport {
                    self.viewport = (w, h);
                    if let Some(doc) = &self.doc {
                        let mut d = doc.borrow_mut();
                        d.viewport = (w, h);
                        d.page.invalidate();
                    }
                    self.last_layout = None;
                    self.need_frame = true;
                    self.tasks.push_back(Task::Event { target: -1, kind: "resize".into(), init: "{}".into() });
                }
            }
            Cmd::Edit(e) => self.edit_command(e),
            Cmd::Find { query, step } => self.find(query, step),
            Cmd::FindAt { query, at } => self.find_at(query, at),
            Cmd::Files { nav, node, paths } => self.files_chosen(nav, node, paths),
            Cmd::ContextMenu { x, y } => {
                if self.js.is_some() {
                    self.flush_move();
                    self.tasks.push_back(Task::ContextMenu { x, y });
                } else {
                    self.context_menu(x, y);
                }
            }
            Cmd::SelectChoose { node, option, toggle } => {
                if let Some(n) = self.doc.as_ref().and_then(|d| d.borrow().valid(node)) {
                    self.choose_option(n, option, toggle);
                }
            }
            Cmd::ExitFullscreen => {
                if let Some(d) = &self.doc {
                    d.borrow().frames.broadcast(|| Cmd::ExitFullscreen);
                }
                if self.doc.as_ref().map_or(false, |d| d.borrow().page.state.fullscreen.is_some()) {
                    self.call_js(|ctx| {
                        let f: Function = hook(&ctx, "hookExitFullscreen")?;
                        f.call::<_, ()>(())?;
                        Ok(())
                    });
                    self.need_frame = true;
                }
            }
            Cmd::ScrollBox { node, dx, dy } => {
                if let Some(doc) = &self.doc {
                    let mut d = doc.borrow_mut();
                    if let Some(n) = d.valid(node) {
                        let (x, y) = d.page.scroll_offset(n);
                        if d.page.scroll_element_to(n, x + dx, y + dy).is_some() {
                            if !d.scrolled.contains(&n) {
                                d.scrolled.push(n);
                            }
                            self.need_frame = true;
                        }
                    }
                }
            }
            Cmd::Scroll(y) => {
                if y != self.scroll_y {
                    self.scroll_y = y;
                    if let Some(doc) = &self.doc {
                        let mut d = doc.borrow_mut();
                        d.scroll_y = y;
                        // Frames that load when they come near.
                        d.frames.dirty = d.frames.any;
                    }
                    self.scroll_event_pending = true;
                }
            }
            Cmd::Fragment(url) => {
                if let Some(doc) = &self.doc {
                    let y = {
                        let mut d = doc.borrow_mut();
                        d.page.url = url.clone();
                        url.fragment().and_then(|f| d.page.anchor_y(f))
                    };
                    if let Some(y) = y {
                        self.send(Update::ScrollTo(y.max(0.0)));
                    }
                    self.tasks.push_back(Task::HashChange);
                }
            }
            Cmd::PopState { url, state } => {
                if let Some(doc) = &self.doc {
                    doc.borrow_mut().page.url = url;
                    self.tasks.push_back(Task::PopState(state));
                }
            }
            Cmd::PointerMove { x, y } => {
                self.drag_to(x, y);
                self.pending_move = Some((x, y));
                if self.last_move.elapsed() >= Duration::from_millis(30) {
                    self.flush_move();
                }
            }
            Cmd::PointerLeave => {
                self.pending_move = None;
                self.set_hover(None, None);
            }
            Cmd::MouseDown { x, y, button, mods } => {
                if let Some(d) = &self.doc {
                    self.place.report.touched();
                    d.borrow_mut().last_input = Some(Instant::now());
                    d.borrow_mut().keyboard_input = false;
                }
                let (t, px, py, n) = self.last_press;
                let count = if button == 0 && t.elapsed() < Duration::from_millis(500) && (px - x).abs() < 5.0 && (py - y).abs() < 5.0 { n + 1 } else { 1 };
                self.last_press = (Instant::now(), x, y, count);
                if self.js.is_some() {
                    self.flush_move();
                    self.tasks.push_back(Task::MouseDown { x, y, button, mods, count });
                } else {
                    self.default_mouse_down(x, y, button, mods, count);
                }
            }
            Cmd::Click { x, y, button, mods } => {
                if self.js.is_some() {
                    // The drag ends when the click task runs, after the
                    // press task that started it.
                    self.flush_move();
                    self.tasks.push_back(Task::Click { x, y, button, mods });
                } else if !self.end_drag() {
                    self.default_click(x, y, button, mods);
                }
            }
            Cmd::Key { key, code, mods, text } => {
                if let Some(d) = &self.doc {
                    self.place.report.touched();
                    d.borrow_mut().last_input = Some(Instant::now());
                    d.borrow_mut().keyboard_input = true;
                }
                if self.js.is_some() {
                    self.tasks.push_back(Task::Key { key, code, mods, text });
                } else {
                    self.native_edit(&key, text.as_deref(), mods);
                }
            }
            Cmd::Visible(v) => {
                if v != self.visible {
                    self.visible = v;
                    if let Some(doc) = &self.doc {
                        doc.borrow_mut().visible = v;
                        doc.borrow().frames.broadcast(|| Cmd::Visible(v));
                    }
                    if v {
                        self.need_frame = true;
                        self.last_layout = None;
                    }
                    self.tasks.push_back(Task::Event { target: 0, kind: "visibilitychange".into(), init: "{\"bubbles\":true}".into() });
                }
            }
            Cmd::Settings(s) => {
                if let Some(js) = &self.js {
                    js.rt.set_memory_limit(s.js_memory_mb as usize * 1024 * 1024);
                }
                // The preferred colour scheme may have changed: restyle and
                // tell matchMedia listeners.
                if let Some(doc) = &self.doc {
                    let mut d = doc.borrow_mut();
                    let dark = raccoon_engine::css::prefers_dark_for(&d.page.url);
                    if dark != d.prefers_dark {
                        d.prefers_dark = dark;
                        d.page.color_scheme_changed();
                        drop(d);
                        self.last_layout = None;
                        self.need_frame = true;
                        self.tasks.push_back(Task::Event { target: -1, kind: "__mediachange".into(), init: "{}".into() });
                    }
                }
                if let Some(doc) = &self.doc {
                    let mut d = doc.borrow_mut();
                    d.max_nodes = max_nodes(&s);
                    d.frames.settings = s.clone();
                    d.frames.broadcast(|| Cmd::Settings(s.clone()));
                }
                self.settings = s;
                self.last_stats = None;
            }
            Cmd::Stop => {
                if let Some(d) = &self.doc {
                    d.borrow().frames.broadcast(|| Cmd::Stop);
                }
                self.loading = false;
                self.styles_ready = true;
                self.send(Update::Loading(false));
            }
            Cmd::Wake => {
                if let Some(d) = &self.doc {
                    d.borrow().frames.broadcast(|| Cmd::Wake);
                }
                self.last_stats = None;
            }
            Cmd::DevAttach(on) => {
                self.dev_attached = on;
                if on {
                    self.flush_dev();
                    self.send(Update::DevReset);
                    self.send(Update::DevConsole(self.dev_console.iter().cloned().collect()));
                    self.send(Update::DevNet(self.dev_net.iter().cloned().collect()));
                }
            }
            Cmd::DevEval(code) => self.dev_eval(code),
            Cmd::Embed(text) => self.tasks.push_back(Task::Embed(text)),
            Cmd::DevReveal(node) => {
                let Some(doc) = self.doc.clone() else { return };
                let d = doc.borrow();
                let Some(path) = d.valid(node).and_then(|n| crate::devtools::path_to(&d.page.doc, n)) else { return };
                for &parent in &path {
                    let children = crate::devtools::dom_children(&d.page.doc, (parent >= 0).then_some(NodeId(parent as u32)));
                    self.send(Update::DevDom { parent, children });
                }
                self.send(Update::DevReveal { path, node });
            }
            Cmd::DevDom(parent) => {
                let children = match &self.doc {
                    Some(doc) => {
                        let d = doc.borrow();
                        let p = if parent < 0 { None } else { Some(NodeId(parent as u32)) };
                        crate::devtools::dom_children(&d.page.doc, p)
                    }
                    None => Vec::new(),
                };
                self.send(Update::DevDom { parent, children });
            }
        }
    }

    /// Moves logged console messages into the tab's buffer, and to the
    /// developer tools when they are attached.
    fn flush_dev(&mut self) {
        // Rejections still unhandled at the end of the task.
        let unhandled: Vec<(usize, String)> = std::mem::take(&mut *self.rejections.borrow_mut());
        for (_, msg) in unhandled {
            if js_log_enabled() {
                eprintln!("raccoon[js tab {}]: unhandled rejection: {}", self.tab, msg.chars().take(600).collect::<String>());
            }
            push_dev_log(&self.dev_log, crate::devtools::ConsoleEntry::new(crate::devtools::ConsoleLevel::Error, format!("Uncaught (in promise) {}", msg.trim_end())));
        }
        let new: Vec<crate::devtools::ConsoleEntry> = std::mem::take(&mut *self.dev_log.borrow_mut());
        if new.is_empty() {
            return;
        }
        for e in &new {
            if self.dev_console.len() >= crate::devtools::MAX_ENTRIES {
                self.dev_console.pop_front();
            }
            self.dev_console.push_back(e.clone());
        }
        if self.dev_attached {
            self.send(Update::DevConsole(new));
        }
    }

    /// Runs console input in the page (like typing into Firefox's console).
    fn dev_eval(&mut self, code: String) {
        use crate::devtools::{ConsoleEntry, ConsoleLevel};
        push_dev_log(&self.dev_log, ConsoleEntry::new(ConsoleLevel::Input, code.as_str()));
        if self.js.is_none() {
            push_dev_log(&self.dev_log, ConsoleEntry::new(ConsoleLevel::Error, "JavaScript is not running in this page."));
        } else {
            let result: Rc<RefCell<Option<(bool, String)>>> = Rc::new(RefCell::new(None));
            let r2 = result.clone();
            self.call_js(move |ctx| {
                let f: Function = hook(&ctx, "hookDevEval")?;
                let r: rquickjs::Array = f.call((code,))?;
                let (ok, text): (bool, String) = (r.get(0)?, r.get(1)?);
                *r2.borrow_mut() = Some((ok, text));
                Ok(())
            });
            let (ok, text) = result.borrow_mut().take().unwrap_or((false, "The code could not be run.".into()));
            push_dev_log(&self.dev_log, ConsoleEntry::new(if ok { ConsoleLevel::Result } else { ConsoleLevel::Error }, text));
            self.need_frame = true;
        }
        self.flush_out();
    }

    // ------------------------------------------------------------------
    // Loading
    // ------------------------------------------------------------------

    fn on_load(&mut self, ev: LoadEvent) {
        match ev {
            LoadEvent::Net { id, entry } => {
                if id.nav != self.nav {
                    return;
                }
                if self.dev_net.len() >= crate::devtools::MAX_ENTRIES {
                    self.dev_net.pop_front();
                }
                self.dev_net.push_back(entry.clone());
                if self.dev_attached {
                    self.send(Update::DevNet(vec![entry]));
                }
            }
            LoadEvent::Document { id, requested, result } => {
                if id.nav != self.nav {
                    return;
                }
                // A file to keep, or "nothing new": the page stays.
                if matches!(&result, Ok(r) if r.download.is_some() || matches!(r.status, 204 | 205)) {
                    return self.stay();
                }
                self.commit(requested, result);
            }
            LoadEvent::Stylesheet { id, url, text } => {
                if id.nav != self.nav {
                    return;
                }
                let Some(doc) = &self.doc else { return };
                let mut d = doc.borrow_mut();
                let nav = d.nav_id();
                d.page.add_stylesheet(&url, text.as_deref());
                d.pending_sheets = d.pending_sheets.saturating_sub(1);
                for u in d.page.take_stylesheet_requests() {
                    d.pending_sheets += 1;
                    let (listed, el) = d.sheet_element(&u);
                    under(&el, || self.loader.stylesheet(nav, u, Some(&d.page.url), listed));
                }
                if d.pending_sheets == 0 {
                    self.styles_ready = true;
                }
                self.need_frame = true;
                drop(d);
                // <link rel=stylesheet> load/error events.
                if self.js.is_some() {
                    let (u, ok) = (url.to_string(), text.is_some());
                    self.call_js(move |ctx| {
                        let f: Function = hook(&ctx, "hookSheetDone")?;
                        f.call::<_, Value>((u, ok))?;
                        Ok(())
                    });
                }
            }
            LoadEvent::Image { id, url, image, shared } => {
                if id.nav != self.nav {
                    return;
                }
                let Some(doc) = self.doc.clone() else { return };
                // Fetches for detached images do not count toward `load`.
                let detached = doc.borrow_mut().detached_images.remove(url.as_str());
                if detached.is_none() {
                    self.pending_images = self.pending_images.saturating_sub(1);
                }
                let ok = image.is_some();
                if let Some(img) = image.as_ref().filter(|_| self.place.parent.is_some()) {
                    self.send(Update::MediaFrame { nav: self.nav, key: url.as_str().into(), image: img.clone() });
                }
                if let Some(img) = &image {
                    doc.borrow_mut().canvas.add_image(url.as_str(), img, shared);
                }
                match image {
                    Some(img) => doc.borrow_mut().page.set_image_size(&url, img.natural.0, img.natural.1),
                    None => doc.borrow_mut().page.set_image_failed(&url),
                }
                self.need_frame = true;
                // <img> load/error events (pages such as YouTube keep images
                // hidden until `load`).
                if self.js.is_some() {
                    let mut nodes: Vec<NodeId> = doc.borrow().page.img_nodes_for(&url);
                    for n in detached.unwrap_or_default() {
                        if !nodes.contains(&n) {
                            nodes.push(n);
                        }
                    }
                    let nodes: Vec<f64> = nodes.into_iter().map(|n| n.0 as f64).collect();
                    if !nodes.is_empty() {
                        self.call_js(move |ctx| {
                            let f: Function = hook(&ctx, "hookImageDone")?;
                            f.call::<_, Value>((nodes, ok))?;
                            Ok(())
                        });
                    }
                }
            }
            LoadEvent::Font { id, url, data } => {
                if id.nav != self.nav {
                    return;
                }
                let Some(doc) = &self.doc else { return };
                let mut d = doc.borrow_mut();
                let arrived = data.is_some();
                let face = data.and_then(|bytes| d.fonts.load_web_font(url.as_str(), bytes));
                if face.is_none() && js_log_enabled() {
                    eprintln!("raccoon[js tab {}]: font {} {}", self.tab, if arrived { "cannot be used:" } else { "did not load:" }, url);
                }
                d.page.add_font(&url, face);
                self.need_frame = true;
            }
            LoadEvent::Script { id, url, text } => {
                if id.nav != self.nav {
                    return;
                }
                if let Some(doc) = &self.doc {
                    let mut d = doc.borrow_mut();
                    d.pending_scripts = d.pending_scripts.saturating_sub(1);
                    // Scripts inserted by script run as soon as they arrive.
                    let mut i = 0;
                    while i < d.inserted.len() {
                        if d.inserted[i].src.as_ref() == Some(&url) && d.inserted[i].text.is_none() && !d.inserted[i].failed {
                            let mut job = d.inserted.remove(i);
                            match &text {
                                Some(t) => job.text = Some(t.clone()),
                                None => job.failed = true,
                            }
                            self.tasks.push_back(Task::Script(job));
                            break;
                        }
                        i += 1;
                    }
                }
                for job in self.ordered.iter_mut().chain(self.async_scripts.iter_mut()) {
                    if job.src.as_ref() == Some(&url) && job.text.is_none() && !job.failed {
                        match &text {
                            Some(t) => job.text = Some(t.clone()),
                            None => job.failed = true,
                        }
                    }
                }
            }
            LoadEvent::Fetch { id, request, result } => {
                if id.nav != self.nav {
                    return;
                }
                self.tasks.push_back(Task::FetchDone { id: request, result });
            }
        }
    }

    fn commit(&mut self, requested: Url, result: Result<raccoon_net::Response, String>) {
        let html = match &result {
            Ok(r) if r.is_image() => format!(
                "<!DOCTYPE html><title>{0}</title><body style='margin:0;background:#222;display:flex;justify-content:center;align-items:center;min-height:100vh'><img src=\"{0}\" style='max-width:100%'></body>",
                r.url.as_str().replace('"', "%22")
            ),
            Ok(r) if r.mime().starts_with("video/") || r.mime().starts_with("audio/") => format!(
                "<!DOCTYPE html><title>{1}</title><body style='margin:0;background:#111;display:flex;justify-content:center;align-items:center;min-height:100vh'><{0} src=\"{2}\" controls autoplay style='max-width:100%;max-height:100vh'></{0}></body>",
                if r.mime().starts_with("video/") { "video" } else { "audio" },
                crate::viewer::title_for(&r.url).replace('&', "&amp;").replace('<', "&lt;"),
                r.url.as_str().replace('"', "%22")
            ),
            // inspect:{url}: the page's source.
            Ok(r) if r.mime() == "application/x-raccoon-source" => {
                let ty = r.content_type.split("type=").nth(1).unwrap_or("").trim().to_owned();
                crate::viewer::source_page(&r.text(), &r.url, &ty)
            }
            // JSON and Markdown get a viewer (with a Raw tab).
            Ok(r) if r.status < 400 && crate::viewer::kind_for(&r.mime(), r.url.path()).is_some() => {
                let text = r.text();
                let title = crate::viewer::title_for(&r.url);
                match crate::viewer::kind_for(&r.mime(), r.url.path()) {
                    Some(crate::viewer::Kind::Json) => crate::viewer::json_page(&text, &title).unwrap_or_else(|| {
                        format!("<!DOCTYPE html><body style='margin:8px'><pre style='white-space:pre-wrap'>{}</pre>", text.replace('&', "&amp;").replace('<', "&lt;"))
                    }),
                    _ => crate::viewer::markdown_page(&text, &title),
                }
            }
            Ok(r) if r.is_html() => r.text(),
            Ok(r) if r.mime().starts_with("text/") || r.mime().ends_with("json") || r.mime().ends_with("javascript") || r.mime().ends_with("xml") => format!(
                "<!DOCTYPE html><body style='margin:8px'><pre style='white-space:pre-wrap'>{}</pre>",
                r.text().replace('&', "&amp;").replace('<', "&lt;")
            ),
            Ok(r) => raccoon_net::error_page(r.url.as_str(), &format!("Raccoon can't display files of type \"{}\" yet.", r.mime())),
            Err(e) if e.starts_with(crate::adblock::DANGER) => danger_page(&requested, self.place.parent.is_none()),
            Err(e) => raccoon_net::error_page(requested.as_str(), e),
        };
        self.danger = result.as_ref().is_err_and(|e| e.starts_with(crate::adblock::DANGER)).then(|| requested.clone());
        let is_doc = matches!(&result, Ok(r) if r.is_html() && !r.inert);
        let ok = matches!(&result, Ok(r) if r.status < 400);
        let final_url = result.as_ref().map(|r| r.url.clone()).unwrap_or(requested);
        let referrer = self.referrer.take();

        // Tear down the previous document and its sandbox.
        self.js = None;
        self.doc = None;
        // The developer tools start over with the new document.
        self.dev_log.borrow_mut().clear();
        self.rejections.borrow_mut().clear();
        self.dev_console.clear();
        self.dev_net.clear();
        if self.dev_attached {
            self.send(Update::DevReset);
        }
        self.ordered.clear();
        self.async_scripts.clear();
        self.tasks.clear();
        self.dcl_fired = false;
        self.load_fired = false;
        self.refresh = None;
        self.hover_node = None;
        if self.editing {
            self.editing = false;
            self.send(Update::Editing(false));
        }
        self.pending_images = 0;
        self.last_layout = None;
        self.scroll_y = 0.0;
        self.found = None;
        self.found_in = None;
        frames::channels_drop(self.place.window);
        self.frame_hover = None;
        self.frame_press = None;
        self.frame_focus = None;
        self.frame_popup = None;
        frames::set_url(self.place.window, &final_url);
        if self.place.parent.is_none() {
            self.place.report.set_url(&final_url);
            self.send(Update::Report(self.place.report.clone()));
        }
        self.watch();
        raccoon_net::set_embedding(frames::ancestors(self.place.window));

        let mut page = Page::new(final_url.clone(), &html);
        let csp = self.make_csp(&mut page, result.as_ref().ok().filter(|r| r.is_html()));
        let mut place = self.place.clone();
        for s in csp.sandboxes() {
            place.sandbox = frames::Sandbox::parse(Some(&s)).within(place.sandbox);
        }
        let scripting = self.settings.javascript && is_doc && place.sandbox.scripts;
        page.set_scripting(scripting);
        let mut fonts = FontContext::new();
        fonts.sync();
        let now = Instant::now();
        let doc = Doc {
            tab: self.tab,
            nav: self.nav,
            page,
            fonts,
            loader: self.loader.clone(),
            viewport: self.viewport,
            scroll_y: 0.0,
            visible: self.visible,
            referrer,
            started: now,
            ready_state: "loading",
            timers: HashMap::new(),
            next_id: 1,
            raf: false,
            canvas: Default::default(),
            idle: false,
            out: Vec::new(),
            files: HashMap::new(),
            dev_log: self.dev_log.clone(),
            scrolled: Vec::new(),
            submits: Vec::new(),
            named_ids: Default::default(),
            sel: HashMap::new(),
            current_script: None,
            started_scripts: HashSet::new(),
            inserted: Vec::new(),
            styles_changed: false,
            form_values: HashMap::new(),
            form_checked: HashMap::new(),
            focus: None,
            max_nodes: max_nodes(&self.settings),
            keyboard_input: false,
            prefers_dark: raccoon_engine::css::prefers_dark_for(&final_url),
            pending_sheets: 0,
            pending_scripts: 0,
            pending_fetches: HashSet::new(),
            sockets: HashMap::new(),
            inbox: self.inbox.clone(),
            detached_images: HashMap::new(),
            blobs: Default::default(),
            media: self.media_host(),
            audio: self.audio_host(),
            frames: FrameHost::new(self.settings.clone(), place, self.frozen.clone(), html.contains("<iframe") || html.contains("<IFRAME"), self.shutdown.clone()),
            csp: csp.clone(),
            worklet: false,
            last_input: None,
            ads: ads::Ads::default(),
        };
        let doc = Rc::new(RefCell::new(doc));
        {
            let mut d = doc.borrow_mut();
            d.start_filter();
            let nav = d.nav_id();
            for u in d.page.take_stylesheet_requests() {
                d.pending_sheets += 1;
                let (listed, el) = d.sheet_element(&u);
                under(&el, || self.loader.stylesheet(nav, u, Some(&final_url), listed));
            }
            self.styles_ready = d.pending_sheets == 0;
            if let Some((delay, url)) = d.page.meta_refresh() {
                if delay < 3600.0 {
                    self.refresh = Some((now + Duration::from_secs_f32(delay.max(0.0)), url));
                }
            }
            if scripting {
                let scripts = d.page.scripts();
                let mut deferred = Vec::new();
                for s in scripts {
                    d.started_scripts.insert(s.node);
                    let el = d.csp_element(s.node, true);
                    match &s.src {
                        Some(src) => {
                            d.pending_scripts += 1;
                            under(&el, || self.loader.script(nav, src.clone(), Some(&final_url), s.module, d.attribute(s.node, "integrity")));
                        }
                        None if !csp.allows_inline(csp::Kind::Script, &el, &s.text) => continue,
                        None => {}
                    }
                    let job = ScriptJob {
                        node: s.node,
                        text: if s.src.is_some() { None } else { Some(s.text) },
                        src: s.src.clone(),
                        module: s.module,
                        failed: false,
                    };
                    if s.is_async && (s.src.is_some() || s.module) {
                        self.async_scripts.push(job);
                    } else if s.defer && (s.src.is_some() || s.module) {
                        deferred.push(job);
                    } else {
                        self.ordered.push_back(job);
                    }
                }
                self.ordered.extend(deferred);
            }
        }
        self.doc = Some(doc.clone());
        self.send(Update::Committed { nav: self.nav, url: final_url.clone(), ok });
        let title = doc.borrow().page.title().unwrap_or_default();
        self.last_title = title.clone();
        self.send(Update::Title(title));
        self.need_frame = true;

        if scripting {
            match self.create_js(&doc, &final_url) {
                Ok(js) => {
                    self.js = Some(js);
                    self.js_state = JsState::Running;
                    // Injections may have changed the text of scripts.
                    let d = doc.borrow();
                    if !d.injections().is_empty() {
                        for j in self.ordered.iter_mut().chain(self.async_scripts.iter_mut()).filter(|j| j.src.is_none()) {
                            j.text = Some(d.page.doc.text_content(j.node));
                        }
                    }
                }
                Err(e) => {
                    eprintln!("raccoon: cannot start script sandbox: {e}");
                    self.js_state = JsState::Stopped(format!("sandbox failed to start: {e}"));
                }
            }
        } else {
            self.js_state = if self.settings.javascript { JsState::Idle } else { JsState::Disabled };
        }
        self.last_stats = None;
    }

    fn create_js(&self, doc: &Rc<RefCell<Doc>>, url: &Url) -> Result<Js, String> {
        let rt = Runtime::new().map_err(|e| e.to_string())?;
        rt.set_memory_limit(self.settings.js_memory_mb as usize * 1024 * 1024);
        rt.set_max_stack_size(8 * 1024 * 1024);
        let imports: ImportMap = Rc::new(RefCell::new(Vec::new()));
        rt.set_loader(UrlResolver { imports: imports.clone() }, UrlLoader { referrer: url.clone() });
        let guard = Rc::new(Guard { deadline: Cell::new(Instant::now() + Duration::from_secs(3600)), timed_out: Cell::new(false), since: Cell::new(Instant::now()), worked: Cell::default() });
        {
            // A rejection without a handler is only reported if no handler
            // was attached by the time the task finished (flush_dev), as
            // browsers do; QuickJS calls back again with `handled` when one
            // is attached later.
            let pending = self.rejections.clone();
            rt.set_host_promise_rejection_tracker(Some(Box::new(move |_ctx, p, reason, handled| {
                // The promise's address identifies it until the report.
                let key = unsafe { rquickjs::qjs::JS_VALUE_GET_PTR(p.as_raw()) } as usize;
                if handled {
                    pending.borrow_mut().retain(|(k, _)| *k != key);
                    return;
                }
                let msg = if let Some(o) = reason.as_object() {
                    let m: String = o.get("message").unwrap_or_default();
                    let n: String = o.get("name").unwrap_or_default();
                    let st: String = o.get("stack").unwrap_or_default();
                    if n.is_empty() && m.is_empty() { "Object".into() } else if n.is_empty() { format!("{m}\n{st}") } else { format!("{n}: {m}\n{st}") }
                } else if let Some(s) = reason.as_string() {
                    s.to_string().unwrap_or_default()
                } else if reason.is_undefined() {
                    "undefined".into()
                } else if reason.is_null() {
                    "null".into()
                } else {
                    reason.as_number().map(|n| n.to_string()).or_else(|| reason.as_bool().map(|b| b.to_string())).unwrap_or_default()
                };
                let mut q = pending.borrow_mut();
                if q.len() < 200 {
                    q.push((key, msg));
                }
            })));
        }
        {
            let g = guard.clone();
            let frozen = self.frozen.clone();
            let shutdown = self.shutdown.clone();
            let place = self.place.clone();
            let stop = Rc::new(move || {
                g.work(&place, &shutdown, false);
                if shutdown.load(Ordering::Relaxed) {
                    return true;
                }
                if frozen.load(Ordering::Relaxed) {
                    // Park the whole thread while the tab is frozen; the time
                    // spent frozen does not count against the time limit.
                    let t0 = Instant::now();
                    while frozen.load(Ordering::Relaxed) && !shutdown.load(Ordering::Relaxed) {
                        std::thread::park_timeout(Duration::from_millis(250));
                    }
                    g.deadline.set(g.deadline.get() + t0.elapsed());
                    if shutdown.load(Ordering::Relaxed) {
                        return true;
                    }
                }
                if Instant::now() > g.deadline.get() {
                    g.timed_out.set(true);
                    return true;
                }
                false
            });
            crate::wasm::watch(self.settings.js_memory_mb as usize * 1024 * 1024, stop.clone());
            rt.set_interrupt_handler(Some(Box::new(move || stop())));
        }
        let ctx = Context::full(&rt).map_err(|e| e.to_string())?;
        let session = self.session.clone();
        let r: Result<(), String> = ctx.with(|ctx| {
            install_host(&ctx, doc.clone(), session).map_err(|e| describe_error(&ctx, e))?;
            // The prelude takes the host object off the global object and
            // installs its hooks (hookDispatch, hookFireTimer, ...) on it, out
            // of the page's sight; keep a handle to reach them.
            let host: Object = ctx.globals().get("__rc").map_err(|e| describe_error(&ctx, e))?;
            HOOKS.with(|h| *h.borrow_mut() = Some(rquickjs::Persistent::save(&ctx, host)));
            ctx.eval::<(), _>(PRELUDE).map_err(|e| describe_error(&ctx, e))?;
            {
                // Intl reads the time zone through a tiny host object.
                let ih = Object::new(ctx.clone()).map_err(|e| describe_error(&ctx, e))?;
                ih.set("timeZone", Function::new(ctx.clone(), time_zone)).map_err(|e| describe_error(&ctx, e))?;
                ctx.globals().set("__rcIntlHost", ih).map_err(|e| describe_error(&ctx, e))?;
                ctx.eval::<(), _>(INTL).map_err(|e| describe_error(&ctx, e))?;
                let _ = ctx.globals().remove("__rcIntlHost");
            }
            if doc.borrow().csp.forbids_eval() {
                hook(&ctx, "hookNoEval").and_then(|f| f.call::<_, ()>(())).map_err(|e| describe_error(&ctx, e))?;
            }
            hook(&ctx, "hookSealNatives").and_then(|f| f.call::<_, ()>(())).map_err(|e| describe_error(&ctx, e))?;
            let inject = doc.borrow().injections();
            if !inject.is_empty() {
                let run = || -> rquickjs::Result<()> {
                    let f: Function = ctx.eval(SCRIPTLETS)?;
                    f.call((inject, hook(&ctx, "hookNative")?))
                };
                if let Err(e) = run() {
                    eprintln!("raccoon: adblock: {}", describe_error(&ctx, e));
                }
            }
            // Debugging aid: RACCOON_DEBUG_PRE=<file> runs before page scripts.
            if let Some(code) = std::env::var_os("RACCOON_DEBUG_PRE").and_then(|p| std::fs::read_to_string(p).ok()) {
                if let Err(e) = ctx.eval::<(), _>(code) {
                    eprintln!("raccoon[js tab {}]: debug pre: {}", self.tab, describe_error(&ctx, e));
                }
            }
            // A page of the program that embeds Raccoon: its bridge, before any script of the page.
            if let Some(bridge) = crate::embed::bridge_for(&doc.borrow().page.url).filter(|_| self.place.parent.is_none()) {
                let run = || -> rquickjs::Result<()> {
                    let host = HOOKS.with(|h| h.borrow().clone()).ok_or(rquickjs::Error::Unknown)?.restore(&ctx)?;
                    let dd = doc.clone();
                    let post = Function::new(ctx.clone(), move |text: String| dd.borrow_mut().out.push(Update::Embed(text)))?;
                    let make: Function = ctx.eval(bridge.as_bytes())?;
                    let receive: Function = make.call((post,))?;
                    host.set("hookEmbed", receive)
                };
                if let Err(e) = run() {
                    return Err(format!("the program's bridge: {}", describe_error(&ctx, e)));
                }
            }
            // <script type=importmap>: parse with the engine's own JSON parser.
            let maps: Vec<String> = {
                let d = doc.borrow();
                let dom = &d.page.doc;
                dom.elements_by_tag("script")
                    .into_iter()
                    .filter(|&n| dom.element(n).and_then(|e| e.attr("type")).map_or(false, |t| t.trim().eq_ignore_ascii_case("importmap")))
                    .filter(|&n| d.csp.allows_inline(csp::Kind::Script, &d.csp_element(n, true), &dom.text_content(n)))
                    .map(|n| dom.text_content(n))
                    .collect()
            };
            let base = doc.borrow().page.base.clone();
            for text in maps {
                let Ok(v) = ctx.json_parse(text) else { continue };
                let Some(o) = v.as_object() else { continue };
                let Ok(im) = o.get::<_, Object>("imports") else { continue };
                for entry in im.props::<String, String>() {
                    let Ok((k, to)) = entry else { continue };
                    if let Ok(u) = base.join(&to) {
                        imports.borrow_mut().push((k, u.to_string()));
                    }
                }
            }
            Ok(())
        });
        if r.is_err() {
            // No sandbox: drop the handle while its runtime still lives.
            crate::wasm::close();
            HOOKS.with(|h| *h.borrow_mut() = None);
        }
        r?;
        Ok(Js { ctx, rt, guard, timeouts: 0 })
    }

    // ------------------------------------------------------------------
    // The work done after each batch of messages
    // ------------------------------------------------------------------

    /// Time between animation frames. Pages whose frames take long get
    /// fewer of them, so that input and layout keep up on slow machines.
    fn raf_interval(&self) -> Duration {
        self.settings.render.frame_interval().max(self.frame_cost * 3 / 2)
    }

    /// Time between frames of CSS animations: half of the thread's time at
    /// most goes into them.
    fn anim_interval(&self) -> Duration {
        self.settings.render.frame_interval().max(self.anim_cost * 2)
    }

    /// Advance CSS animations and transitions, and tell the page about it.
    fn run_animations(&mut self) {
        let Some(doc) = self.doc.clone() else { return };
        let events = {
            let mut d = doc.borrow_mut();
            d.page.animate(self.scroll_y);
            d.page.take_animation_events()
        };
        if events.is_empty() || self.js.is_none() || self.is_frozen() {
            return;
        }
        self.call_js(move |ctx| {
            let f: Function = hook(&ctx, "hookAnimation")?;
            for e in events {
                f.call::<_, ()>((e.key.0 .0, e.key.1, e.kind, e.name, e.elapsed, e.id.unwrap_or(0)))?;
            }
            Ok(())
        });
    }

    fn tick(&mut self) {
        if self.doc.is_none() {
            return;
        }
        if !self.styles_ready && self.load_started.elapsed() >= STYLE_TIMEOUT {
            self.styles_ready = true;
            self.need_frame = true;
        }
        if let Some((t, _)) = &self.refresh {
            if Instant::now() >= *t {
                let (_, url) = self.refresh.take().unwrap();
                self.send(Update::Navigate { url, replace: true, new_tab: false, referrer: None, post: None });
            }
        }
        if let Some((x, y)) = self.pending_move {
            if self.last_move.elapsed() >= Duration::from_millis(30) {
                let _ = (x, y);
                self.flush_move();
            }
        }
        if self.canvas_waiting() {
            self.flush_canvases();
        }
        if self.last_media_poll.elapsed() >= MEDIA_POLL {
            self.poll_media();
        }
        let frozen = self.is_frozen();
        if self.js.is_some() && !frozen {
            self.run_scripts();
            self.run_tasks();
            self.run_timers();
            if self.scroll_event_pending && self.last_scroll_event.elapsed() >= Duration::from_millis(50) {
                self.scroll_event_pending = false;
                self.last_scroll_event = Instant::now();
                self.call_js(|ctx| {
                    let f: Function = hook(&ctx, "hookDispatch")?;
                    f.call::<_, Value>((0, "scroll", rquickjs::Object::new(ctx.clone())?))?;
                    let f: Function = hook(&ctx, "hookDispatch")?;
                    f.call::<_, Value>((-1, "scroll", rquickjs::Object::new(ctx.clone())?))?;
                    Ok(())
                });
            }
            let submits = self.doc.as_ref().map(|d| std::mem::take(&mut d.borrow_mut().submits)).unwrap_or_default();
            if let Some(&(form, by)) = submits.first() {
                self.submit_form_now(form, by);
            }
            let scrolled = self.doc.as_ref().map(|d| std::mem::take(&mut d.borrow_mut().scrolled)).unwrap_or_default();
            if !scrolled.is_empty() {
                self.call_js(|ctx| {
                    for n in &scrolled {
                        let f: Function = hook(&ctx, "hookDispatch")?;
                        f.call::<_, Value>((n.0 as i64, "scroll", rquickjs::Object::new(ctx.clone())?))?;
                    }
                    Ok(())
                });
            }
            let raf = self.doc.as_ref().map_or(false, |d| d.borrow().raf);
            if raf && self.visible && self.last_frame.elapsed() >= self.raf_interval() {
                self.last_frame = Instant::now();
                if let Some(d) = &self.doc {
                    d.borrow_mut().raf = false;
                }
                self.call_js(|ctx| {
                    let f: Function = hook(&ctx, "hookFrame")?;
                    f.call::<_, ()>(())?;
                    Ok(())
                });
                self.frame_cost = self.last_frame.elapsed();
            }
            self.run_idle_callbacks();
        } else if self.js.is_none() && !self.dcl_fired {
            self.dcl_fired = true;
        }
        let anim_frame = self.visible && self.styles_ready && self.last_anim.elapsed() >= self.anim_interval();
        let anim_start = Instant::now();
        if anim_frame {
            self.last_anim = anim_start;
            self.run_animations();
        }
        if let Some(d) = &self.doc {
            d.borrow_mut().sync_frames();
        }
        self.check_load_complete();
        self.flush_out();
        if self.doc.as_ref().map_or(false, |d| {
            let d = d.borrow();
            d.page.needs_layout() || (d.page.needs_paint() && d.page.root_box().is_some())
        }) {
            self.need_frame = true;
        }
        if self.need_frame && self.visible && self.styles_ready {
            self.publish();
            self.tell_faked();
            self.pick_watch();
        }
        if anim_frame {
            // Smoothed: one slow frame should not make the next ones late.
            self.anim_cost = (self.anim_cost * 3 + anim_start.elapsed()) / 4;
        }
        self.report_stats();
    }

    /// Run any script for which it is now its turn.
    fn run_scripts(&mut self) {
        // Parser-inserted and deferred scripts wait for the page's
        // stylesheets (they may read layout), as in other browsers.
        if !self.styles_ready {
            return;
        }
        loop {
            let Some(front) = self.ordered.front() else { break };
            if front.text.is_none() && !front.failed {
                break;
            }
            let job = self.ordered.pop_front().unwrap();
            self.exec_script(job);
            if self.js.is_none() {
                return;
            }
        }
        if self.ordered.is_empty() && !self.dcl_fired {
            self.dcl_fired = true;
            if let Some(d) = &self.doc {
                d.borrow_mut().ready_state = "interactive";
            }
            self.call_js(|ctx| {
                let f: Function = hook(&ctx, "hookDispatch")?;
                let init = Object::new(ctx.clone())?;
                init.set("bubbles", true)?;
                f.call::<_, Value>((0, "readystatechange", Object::new(ctx.clone())?))?;
                f.call::<_, Value>((0, "DOMContentLoaded", init))?;
                Ok(())
            });
            self.run_plugins();
        }
        let mut i = 0;
        while i < self.async_scripts.len() {
            if self.async_scripts[i].text.is_some() || self.async_scripts[i].failed {
                let job = self.async_scripts.remove(i);
                self.exec_script(job);
                if self.js.is_none() {
                    return;
                }
            } else {
                i += 1;
            }
        }
    }

    fn check_load_complete(&mut self) {
        let Some(doc) = &self.doc else { return };
        let (sheets, scripts, fetches) = {
            let d = doc.borrow();
            (d.pending_sheets, d.pending_scripts, d.inserted.len())
        };
        let _ = fetches;
        let done = self.dcl_fired && self.async_scripts.is_empty() && sheets == 0 && scripts == 0 && self.pending_images == 0 && (self.last_layout.is_some() || !self.visible)
            && (self.load_started.elapsed() > content_frames::LOAD_WAIT || !doc.borrow().frames.busy());
        if done && !self.load_fired {
            self.load_fired = true;
            cache::enter(cache::Use::Default);
            let doc = doc.clone();
            self.autoplay_media();
            doc.borrow_mut().ready_state = "complete";
            if self.js.is_some() {
                self.call_js(|ctx| {
                    let f: Function = hook(&ctx, "hookDispatch")?;
                    f.call::<_, Value>((0, "readystatechange", Object::new(ctx.clone())?))?;
                    f.call::<_, Value>((-1, "load", Object::new(ctx.clone())?))?;
                    f.call::<_, Value>((-1, "pageshow", Object::new(ctx.clone())?))?;
                    Ok(())
                });
                // Debugging aid: RACCOON_DEBUG_EVAL=<js> runs in the page
                // RACCOON_DEBUG_EVAL_MS (default 3000) after load and logs
                // the result (with RACCOON_JS_LOG). An expression; the page's
                // policy may forbid eval().
                if let Ok(code) = std::env::var("RACCOON_DEBUG_EVAL") {
                    let ms: u32 = std::env::var("RACCOON_DEBUG_EVAL_MS").ok().and_then(|v| v.parse().ok()).unwrap_or(3000);
                    self.call_js(move |ctx| {
                        eval_classic(&ctx, format!("setTimeout(function(){{try{{console.log('DEBUG: '+String((\n{code}\n)))}}catch(e){{console.log('DEBUG error: '+e+'\\n'+e.stack)}}}},{ms})"), "debug")?;
                        Ok(())
                    });
                }
            }
        }
        let loading = !(self.styles_ready && self.pending_images == 0 && (self.load_fired || self.js.is_none()));
        if loading != self.loading {
            self.loading = loading;
            self.send(Update::Loading(loading));
        }
    }

    fn exec_script(&mut self, job: ScriptJob) {
        let Some(doc) = self.doc.clone() else { return };
        let node = job.node;
        if job.failed || job.text.is_none() {
            self.call_js(move |ctx| {
                let f: Function = hook(&ctx, "hookScriptEvent")?;
                f.call::<_, ()>((node.0, false))?;
                Ok(())
            });
            return;
        }
        let text = job.text.unwrap();
        let name = job.src.as_ref().map(|u| u.to_string()).unwrap_or_else(|| {
            let d = doc.borrow();
            if job.module { format!("{}#inline-{}", d.page.url, node.0) } else { d.page.url.to_string() }
        });
        doc.borrow_mut().current_script = if job.module { None } else { Some(node) };
        let module = job.module;
        let external = job.src.is_some();
        self.call_js(move |ctx| {
            if module {
                let (_, promise) = declare_module(ctx, &name, text)?.eval()?;
                match promise.finish::<Value>() {
                    Ok(_) | Err(rquickjs::Error::WouldBlock) => {}
                    Err(e) => return Err(e),
                }
            } else {
                eval_classic(ctx, text, &name)?;
            }
            Ok(())
        });
        doc.borrow_mut().current_script = None;
        if external {
            self.call_js(move |ctx| {
                let f: Function = hook(&ctx, "hookScriptEvent")?;
                f.call::<_, ()>((node.0, true))?;
                Ok(())
            });
        }
    }

    fn run_tasks(&mut self) {
        // Only the tasks queued so far; new ones run on the next tick.
        let n = self.tasks.len();
        for _ in 0..n {
            if self.is_frozen() || self.js.is_none() {
                return;
            }
            let Some(t) = self.tasks.pop_front() else { break };
            match t {
                Task::Script(job) => self.exec_script(job),
                Task::FetchDone { id, result } => {
                    if let Some(d) = &self.doc {
                        d.borrow_mut().pending_fetches.remove(&id);
                    }
                    // Text bodies are decoded with the response charset; anything
                    // else reaches the page as bytes (an ArrayBuffer).
                    if let (Some(dir), Ok(r)) = (std::env::var_os("RACCOON_DUMP_FETCH"), &result) {
                        if r.body.len() <= 1 << 20 {
                            let _ = std::fs::write(std::path::Path::new(&dir).join(format!("{id:05}-response.bin")), &r.body);
                        }
                    }
                    if js_log_enabled() {
                        match &result {
                            Ok(r) => {
                                eprintln!("raccoon[js tab {}]: fetch {id} -> {} {} ({} bytes)", self.tab, r.status, r.content_type, r.body.len());
                                if r.body.len() <= 512 && !is_textual(&r.content_type) {
                                    let hex: String = r.body.iter().map(|b| format!("{b:02x}")).collect();
                                    eprintln!("raccoon[js tab {}]:   body {hex}", self.tab);
                                }
                            }
                            Err(e) => eprintln!("raccoon[js tab {}]: fetch {id} failed: {e}", self.tab),
                        }
                    }
                    let (status, url, headers, body, err, kind) = match result {
                        // Scripts learn only that there was an answer.
                        Ok(r) if r.opaque => (0, String::new(), Vec::new(), FetchBody::Text(String::new()), None, "opaque"),
                        Ok(r) => {
                            let kind = match &self.doc {
                                Some(d) if d.borrow().page.url.origin() != r.url.origin() => "cors",
                                _ => "basic",
                            };
                            let body = if is_textual(&r.content_type) {
                                FetchBody::Text(raccoon_net::decode_text(&r.body, &r.content_type))
                            } else {
                                FetchBody::Bytes(r.body)
                            };
                            let mut headers: Vec<Vec<String>> = r.headers.into_iter().map(|(k, v)| vec![k, v]).collect();
                            if headers.is_empty() && !r.content_type.is_empty() {
                                headers.push(vec!["content-type".into(), r.content_type.clone()]);
                            }
                            (r.status as u32, r.url.to_string(), headers, body, None, kind)
                        }
                        Err(e) => (0, String::new(), Vec::new(), FetchBody::Text(String::new()), Some(e), "error"),
                    };
                    self.call_js(move |ctx| {
                        let f: Function = hook(&ctx, "hookFetchDone")?;
                        let body: Value = match body {
                            FetchBody::Text(t) => t.into_js(ctx)?,
                            FetchBody::Bytes(b) => rquickjs::ArrayBuffer::new(ctx.clone(), b)?.into_value(),
                        };
                        f.call::<_, ()>((id, status, url, headers, body, err, kind))?;
                        Ok(())
                    });
                }
                Task::Ws { id, ev } => {
                    use raccoon_net::ws::WsEvent;
                    if let (Some(d), WsEvent::Close { .. }) = (&self.doc, &ev) {
                        d.borrow_mut().sockets.remove(&id);
                    }
                    if js_log_enabled() {
                        let what = match &ev {
                            WsEvent::Text(t) => format!("text {}", t.chars().take(200).collect::<String>()),
                            WsEvent::Binary(b) => format!("binary {} bytes", b.len()),
                            e => format!("{e:?}"),
                        };
                        eprintln!("raccoon[js tab {}]: websocket {id}: {what}", self.tab);
                    }
                    self.call_js(move |ctx| {
                        let f: Function = hook(&ctx, "hookWs")?;
                        match ev {
                            WsEvent::Open { protocol, extensions } => f.call::<_, ()>((id, "open", protocol, extensions))?,
                            WsEvent::Text(t) => f.call::<_, ()>((id, "text", t))?,
                            WsEvent::Binary(b) => f.call::<_, ()>((id, "binary", rquickjs::ArrayBuffer::new(ctx.clone(), b)?))?,
                            WsEvent::Error(e) => f.call::<_, ()>((id, "error", e))?,
                            WsEvent::Close { code, reason, clean } => f.call::<_, ()>((id, "close", code, reason, clean))?,
                        }
                        Ok(())
                    });
                }
                Task::Event { target, kind, init } => {
                    self.call_js(move |ctx| {
                        let init: Value = ctx.json_parse(init)?;
                        let f: Function = hook(&ctx, "hookDispatch")?;
                        f.call::<_, Value>((target, kind, init))?;
                        Ok(())
                    });
                }
                Task::MouseDown { x, y, button, mods, count } => {
                    let target = self.doc.as_ref().and_then(|d| {
                        let d = d.borrow();
                        element_at(&d, x, y)
                    });
                    self.mouse_down = Some(target);
                    let allowed = Rc::new(Cell::new(true));
                    if let Some(t) = target {
                        let a2 = allowed.clone();
                        self.call_js(move |ctx| {
                            let f: Function = hook(&ctx, "hookDispatch")?;
                            let p = (x, y, button, mods);
                            let pressed = if button == 1 { 4 } else { 1 };
                            f.call::<_, Value>((t.0, "pointerdown", mouse_init(ctx, p, pressed)?))?;
                            let ok: bool = f.call((t.0, "mousedown", mouse_init(ctx, p, pressed)?))?;
                            a2.set(ok);
                            Ok(())
                        });
                    }
                    if allowed.get() {
                        self.default_mouse_down(x, y, button, mods, count);
                    }
                }
                Task::ContextMenu { x, y } => {
                    let target = self.doc.as_ref().and_then(|d| element_at(&d.borrow(), x, y));
                    let allowed = Rc::new(Cell::new(true));
                    if let Some(t) = target {
                        let a2 = allowed.clone();
                        self.call_js(move |ctx| {
                            let f: Function = hook(&ctx, "hookDispatch")?;
                            let p = (x, y, 2, Mods::default());
                            f.call::<_, Value>((t.0, "pointerdown", mouse_init(ctx, p, 2)?))?;
                            f.call::<_, Value>((t.0, "mousedown", mouse_init(ctx, p, 2)?))?;
                            f.call::<_, Value>((t.0, "pointerup", mouse_init(ctx, p, 0)?))?;
                            f.call::<_, Value>((t.0, "mouseup", mouse_init(ctx, p, 0)?))?;
                            let ok: bool = f.call((t.0, "contextmenu", mouse_init(ctx, p, 0)?))?;
                            a2.set(ok);
                            Ok(())
                        });
                    }
                    if allowed.get() {
                        self.context_menu(x, y);
                    }
                }
                Task::Click { x, y, button, mods } => {
                    let selected = self.end_drag();
                    let target = self.doc.as_ref().and_then(|d| {
                        let d = d.borrow();
                        element_at(&d, x, y)
                    });
                    let down = self.mouse_down.take();
                    let down_sent = down.is_some();
                    // The click goes to the nearest common ancestor of where the
                    // button went down and where it came up (UI Events §3.5).
                    let click_target = match (down.flatten(), target) {
                        (Some(d), Some(u)) => self.doc.as_ref().and_then(|doc| {
                            let doc = doc.borrow();
                            let dom = &doc.page.doc;
                            let mut up_chain = Vec::new();
                            let mut n = Some(u);
                            while let Some(x) = n { up_chain.push(x); n = dom.node(x).parent; }
                            let mut n = Some(d);
                            while let Some(x) = n {
                                if up_chain.contains(&x) && dom.element(x).is_some() { return Some(x); }
                                n = dom.node(x).parent;
                            }
                            None
                        }),
                        (_, u) => u,
                    };
                    let mut allowed = true;
                    if let Some(t) = target {
                        let (sy, cx, cy) = (self.scroll_y, x, y);
                        let _ = sy;
                        let result = Rc::new(Cell::new(true));
                        let r2 = result.clone();
                        self.call_js(move |ctx| {
                            let f: Function = hook(&ctx, "hookDispatch")?;
                            let p = (cx, cy, button, mods);
                            if !down_sent {
                                f.call::<_, Value>((t.0, "pointerdown", mouse_init(ctx, p, 1)?))?;
                                f.call::<_, Value>((t.0, "mousedown", mouse_init(ctx, p, 1)?))?;
                            }
                            f.call::<_, Value>((t.0, "pointerup", mouse_init(ctx, p, 0)?))?;
                            f.call::<_, Value>((t.0, "mouseup", mouse_init(ctx, p, 0)?))?;
                            let kind = if button == 1 { "auxclick" } else { "click" };
                            if let Some(c) = click_target {
                                let ok: bool = f.call((c.0, kind, mouse_init(ctx, p, 0)?))?;
                                r2.set(ok);
                            }
                            Ok(())
                        });
                        allowed = result.get();
                    }
                    if allowed && !selected {
                        self.default_click(x, y, button, mods);
                    }
                }
                Task::Embed(text) => {
                    self.call_js(move |ctx| {
                        // (a page that is not the program's own has no bridge)
                        if let Ok(f) = hook(&ctx, "hookEmbed") {
                            f.call::<_, ()>((text,))?;
                        }
                        Ok(())
                    });
                }
                Task::Key { key, code, mods, text } => {
                    let allowed = Rc::new(Cell::new(true));
                    let a2 = allowed.clone();
                    let ev = Rc::new(KeyEvent::new(&key, &code, mods));
                    let e2 = ev.clone();
                    // The character typed, for keypress.
                    let ch = match key.as_str() {
                        "Enter" => Some(13),
                        _ if mods.ctrl || mods.meta => None,
                        _ => text.as_deref().and_then(|t| t.chars().next()).filter(|c| !c.is_control()).map(|c| c as u32),
                    };
                    self.call_js(move |ctx| {
                        let f: Function = hook(&ctx, "hookDispatch")?;
                        let mut ok: bool = f.call((-2, "keydown", e2.init(ctx, 0)?))?;
                        if let Some(c) = ch.filter(|_| ok) {
                            ok = f.call((-2, "keypress", e2.init(ctx, c)?))?;
                        }
                        a2.set(ok);
                        Ok(())
                    });
                    if allowed.get() && self.js.is_some() {
                        self.native_edit(&key, text.as_deref(), mods);
                    }
                    self.call_js(move |ctx| {
                        let f: Function = hook(&ctx, "hookDispatch")?;
                        f.call::<_, Value>((-2, "keyup", ev.init(ctx, 0)?))?;
                        Ok(())
                    });
                }
                Task::PopState(state) => {
                    self.call_js(move |ctx| {
                        let st: Value = match state {
                            Some(s) => ctx.json_parse(s).unwrap_or(Value::new_null(ctx.clone())),
                            None => Value::new_null(ctx.clone()),
                        };
                        let h: Object = ctx.globals().get("history")?;
                        h.set("state", st.clone())?;
                        let o = Object::new(ctx.clone())?;
                        o.set("state", st)?;
                        let f: Function = hook(&ctx, "hookDispatch")?;
                        f.call::<_, Value>((-1, "popstate", o))?;
                        Ok(())
                    });
                }
                Task::Message { from, origin, msg } => {
                    self.call_js(move |ctx| {
                        let f: Function = hook(&ctx, "hookMessage")?;
                        let (json, buffers, ports) = msg_parts(ctx, msg)?;
                        f.call::<_, ()>((from as f64, origin, json, buffers, ports))
                    });
                }
                Task::Permit { id, yes } => self.call_js(move |ctx| hook(&ctx, "hookPermit")?.call::<_, ()>((id, yes))),
                Task::Clipboard(t) => self.call_js(move |ctx| hook(&ctx, "hookClipboard")?.call::<_, ()>((t,))),
                Task::WorkerError { window, error } => {
                    self.call_js(move |ctx| {
                        let f: Function = hook(&ctx, "hookWorkerError")?;
                        f.call::<_, ()>((window as f64, error))
                    });
                }
                Task::PortMessage { port, msg } => {
                    self.call_js(move |ctx| {
                        let f: Function = hook(&ctx, "hookPort")?;
                        let (json, buffers, ports) = msg_parts(ctx, msg)?;
                        f.call::<_, ()>((port as f64, json, buffers, ports))
                    });
                }
                Task::Crypto(id, result) => self.call_js(move |ctx| {
                    let b = result.map(|r| rquickjs::ArrayBuffer::new(ctx.clone(), r)).transpose()?;
                    hook(ctx, "hookCrypto")?.call::<_, ()>((id, b))
                }),
                Task::Csp(json) => self.call_js(move |ctx| hook(ctx, "hookCsp")?.call::<_, ()>((ctx.json_parse(json)?,))),
                Task::Audio(ev) => self.call_js(move |ctx| {
                    use crate::audio::Event;
                    let f: Function = hook(ctx, "hookAudio")?;
                    match ev {
                        Event::Tick(id) => f.call::<_, ()>((id,)),
                        Event::Decoded { id, result: Ok((id2, length, channels)) } => {
                            debug_assert_eq!(id, id2);
                            f.call::<_, ()>((id, "", length as f64, channels as f64))
                        }
                        Event::Decoded { id, result: Err(e) } => f.call::<_, ()>((id, e, 0, 0)),
                        Event::Audible(_) => Ok(()),
                    }
                }),
                Task::HashChange => {
                    self.call_js(|ctx| {
                        let f: Function = hook(&ctx, "hookDispatch")?;
                        f.call::<_, Value>((-1, "hashchange", Object::new(ctx.clone())?))?;
                        Ok(())
                    });
                }
            }
        }
    }

    fn run_timers(&mut self) {
        let Some(doc) = self.doc.clone() else { return };
        let now = Instant::now();
        let min = if self.visible { Duration::ZERO } else { BACKGROUND_TIMER_MIN };
        let mut due: Vec<(Instant, u32, bool)> = {
            let d = doc.borrow();
            d.timers
                .iter()
                .filter(|(_, t)| t.due <= now && (min.is_zero() || t.due.max(d.started + min) <= now))
                .map(|(id, t)| (t.due, *id, t.interval.is_some()))
                .collect()
        };
        due.sort();
        for (_, id, repeating) in due.into_iter().take(256) {
            {
                let mut d = doc.borrow_mut();
                match d.timers.get_mut(&id) {
                    Some(t) => match t.interval {
                        Some(iv) => t.due = Instant::now() + iv.max(min),
                        None => {
                            d.timers.remove(&id);
                        }
                    },
                    None => continue,
                }
            }
            self.call_js(move |ctx| {
                let f: Function = hook(&ctx, "hookFireTimer")?;
                f.call::<_, ()>((id, repeating))?;
                Ok(())
            });
            if self.js.is_none() || self.is_frozen() {
                return;
            }
        }
    }

    /// requestIdleCallback: like Firefox, idle callbacks run only once
    /// nothing else is waiting (no task queued, no timer due), with a
    /// deadline of at most 50 ms that ends before the next timer or frame.
    fn run_idle_callbacks(&mut self) {
        let Some(doc) = self.doc.clone() else { return };
        if self.js.is_none() || self.is_frozen() || !self.tasks.is_empty() {
            return;
        }
        let now = Instant::now();
        let budget = {
            let d = doc.borrow();
            if !d.idle {
                return;
            }
            let mut end = now + Duration::from_millis(50);
            for t in d.timers.values() {
                end = end.min(t.due);
            }
            if d.raf && self.visible {
                end = end.min(self.last_frame + self.raf_interval());
            }
            if end <= now {
                return;
            }
            end - now
        };
        doc.borrow_mut().idle = false;
        let ms = budget.as_secs_f64() * 1000.0;
        if std::env::var_os("RACCOON_IDLE_LOG").is_some() {
            eprintln!("raccoon[js tab {}]: idle period {ms:.1} ms at {:.1}s", self.tab, self.load_started.elapsed().as_secs_f64());
        }
        self.call_js(move |ctx| {
            let f: Function = hook(&ctx, "hookIdle")?;
            f.call::<_, ()>((ms,))?;
            Ok(())
        });
    }

    /// Run one task in the sandbox: time limit, microtasks, error reporting.
    fn call_js<F>(&mut self, f: F)
    where
        F: for<'js> FnOnce(&Ctx<'js>) -> rquickjs::Result<()>,
    {
        let Some(js) = self.js.as_mut() else { return };
        // Workers are there for long work; the processor guard watches them.
        let limit = Duration::from_secs(if self.place.worker { 24 * 3600 } else { self.settings.js_time_limit_s.max(1) as u64 });
        js.guard.since.set(Instant::now());
        js.guard.deadline.set(Instant::now() + limit);
        js.guard.timed_out.set(false);
        let mut errors: Vec<String> = Vec::new();
        js.ctx.with(|ctx| {
            if let Err(e) = f(&ctx) {
                errors.push(describe_error(&ctx, e));
            }
        });
        // Microtasks (promise reactions) belong to the same task.
        let guard = &js.guard;
        js.ctx.with(|ctx| loop {
            match ctx.drain_jobs() {
                Ok(()) => break,
                Err(_) => {
                    // The job's exception is still pending; describe_error takes it.
                    errors.push(describe_error(&ctx, rquickjs::Error::Exception));
                    if guard.timed_out.get() {
                        break;
                    }
                }
            }
        });
        js.guard.work(&self.place, &self.shutdown, true);
        let timed_out = js.guard.timed_out.get();
        js.guard.deadline.set(Instant::now() + Duration::from_secs(3600));
        let oom = errors.iter().any(|e| e.contains("out of memory"));
        if js_log_enabled() {
            for e in &errors {
                eprintln!("raccoon[js tab {}]: error: {e}", self.tab);
            }
        }
        if self.place.worker && !self.shutdown.load(Ordering::Relaxed) {
            for e in &errors {
                frames::send(self.place.parent.unwrap_or(0), Cmd::WorkerEnd { window: self.place.window, error: Some(e.clone()) });
            }
        }
        for e in &errors {
            push_dev_log(&self.dev_log, crate::devtools::ConsoleEntry::new(crate::devtools::ConsoleLevel::Error, format!("Uncaught {e}")));
        }
        if timed_out {
            js.timeouts += 1;
            eprintln!("raccoon: tab {}: a script ran longer than {}s and was stopped", self.tab, self.settings.js_time_limit_s);
        }
        // A collection may free enough: the page caught the error and goes on.
        let oom = oom && {
            js.rt.run_gc();
            let used = js.rt.memory_usage().malloc_size.max(0) as u64;
            let limit = self.settings.js_memory_mb as u64 * 1024 * 1024;
            let still = used > limit / 8 * 7;
            eprintln!("raccoon: tab {}: script memory limit reached; {} MB in use after a collection", self.tab, used >> 20);
            still
        };
        let stop = if oom {
            Some(format!("used more than the {} MB memory limit", self.settings.js_memory_mb))
        } else if js.timeouts >= MAX_TIMEOUTS {
            Some(format!("ran longer than {} s too often", self.settings.js_time_limit_s))
        } else {
            None
        };
        if let Some(reason) = stop {
            eprintln!("raccoon: tab {}: scripts stopped: {reason}", self.tab);
            self.js = None;
            self.js_state = JsState::Stopped(reason);
            self.tasks.clear();
            if let Some(d) = &self.doc {
                let mut d = d.borrow_mut();
                d.timers.clear();
                d.raf = false;
            }
            self.last_stats = None;
        }
        self.flush_out();
    }

    /// Whether a picture is on its way from the graphics card.
    fn canvas_waiting(&self) -> bool {
        self.doc.as_ref().is_some_and(|d| d.borrow().canvas.waiting)
    }

    /// Send canvases that scripts drew on to the screen.
    fn flush_canvases(&mut self) {
        let Some(doc) = &self.doc else { return };
        let mut d = doc.borrow_mut();
        // Canvases outside the document are only drawn from.
        let Doc { canvas, page, .. } = &mut *d;
        let changed = canvas.changed(&|id| {
            let mut n = Some(NodeId(id as u32));
            while let Some(x) = n.filter(|x| (x.0 as usize) < page.doc.nodes.len()) {
                if x == NodeId::ROOT {
                    return true;
                }
                n = page.doc.composed_parent(x);
            }
            false
        });
        let mut sent = Vec::new();
        for (id, img) in changed {
            let key = format!("{}{}-{}-cv{id}", raccoon_gfx::MEDIA_SCHEME, self.tab, self.nav);
            let Some(n) = d.valid(id) else { continue };
            if let Ok(u) = Url::parse(&key) {
                if d.page.set_canvas(n, &u, img.natural) {
                    self.need_frame = true;
                }
            }
            sent.push(Update::MediaFrame { nav: self.nav, key: key.into(), image: Arc::new(img) });
        }
        drop(d);
        for u in sent {
            self.send(u);
        }
    }

    fn flush_out(&mut self) {
        self.flush_dev();
        self.flush_canvases();
        let Some(doc) = &self.doc else { return };
        let out = std::mem::take(&mut doc.borrow_mut().out);
        for u in out {
            if let Update::ScrollTo(y) = &u {
                self.scroll_y = *y;
            }
            if let Update::Editing(e) = &u {
                self.editing = *e;
            }
            self.send(u);
        }
    }

    fn flush_move(&mut self) {
        let Some((x, y)) = self.pending_move.take() else { return };
        self.last_move = Instant::now();
        let Some(doc) = &self.doc else { return };
        let (node, link) = {
            let d = doc.borrow();
            if d.page.root_box().is_none() {
                return;
            }
            (element_at(&d, x, y), d.page.link_at(x, y, self.scroll_y))
        };
        self.set_hover(node, link);
        if let Some(n) = node {
            if self.js.is_some() {
                // The script side fires over/out, enter/leave and move events.
                self.tasks.push_back(Task::Event {
                    target: n.0 as i64,
                    kind: "__move".into(),
                    init: format!("{{\"clientX\":{x},\"clientY\":{y}}}"),
                });
            }
        }
    }

    fn set_hover(&mut self, node: Option<NodeId>, link: Option<Url>) {
        if node != self.hover_node {
            let old = self.hover_node;
            self.hover_node = node;
            if let Some(doc) = &self.doc {
                if doc.borrow_mut().page.set_hover(node) {
                    self.need_frame = true;
                }
            }
            let _ = old;
        }
        if link != self.hover_link {
            self.hover_link = link.clone();
            let pointer = link.is_some();
            self.send(Update::Hover { link, pointer });
        }
    }

    /// What a click does when script did not cancel it.
    /// A press: place the caret / start selecting (field or page text).
    /// A press on a number field's arrows steps its value.
    fn spin_number(&mut self, n: NodeId, x: f32, y: f32) -> bool {
        let Some(doc) = self.doc.clone() else { return false };
        let up = {
            let d = doc.borrow();
            if !d.page.doc.element(n).and_then(|e| e.attr("type")).map_or(false, |t| t.eq_ignore_ascii_case("number")) {
                return false;
            }
            let Some((content, _)) = d.page.control_lines(n) else { return false };
            if x < content.right() {
                return false;
            }
            y < content.y + content.h / 2.0
        };
        self.step_number(n, up);
        true
    }

    /// stepUp/stepDown on a number field, as its arrows and keys do.
    fn step_number(&mut self, n: NodeId, up: bool) -> bool {
        let Some(doc) = self.doc.clone() else { return false };
        let changed = {
            let mut d = doc.borrow_mut();
            let Some(e) = d.page.doc.element(n) else { return false };
            if !e.attr("type").map_or(false, |t| t.eq_ignore_ascii_case("number")) || e.attr("readonly").is_some() {
                return false;
            }
            let num = |a: &str| e.attr(a).and_then(|v| v.trim().parse::<f64>().ok()).filter(|v| v.is_finite());
            let (min, max) = (num("min"), num("max"));
            let step = e.attr("step").and_then(|v| v.trim().parse::<f64>().ok()).filter(|v| v.is_finite() && *v > 0.0).unwrap_or(1.0);
            let cur = field_value(&d, n).trim().parse::<f64>().ok().filter(|v| v.is_finite());
            let base = min.unwrap_or(0.0);
            let mut v = match cur {
                // Snap to the step grid, then move one step.
                Some(c) => {
                    let k = ((c - base) / step).round();
                    let snapped = base + k * step;
                    if (snapped - c).abs() > 1e-9 { if up { base + ((c - base) / step).ceil() * step } else { base + ((c - base) / step).floor() * step } } else if up { c + step } else { c - step }
                }
                None => min.unwrap_or(0.0).max(if up { 0.0 } else { f64::MIN }).min(max.unwrap_or(f64::MAX)),
            };
            if let Some(m) = min {
                v = v.max(m);
            }
            if let Some(m) = max {
                v = v.min(m);
            }
            // Print without float noise, with the step's decimals.
            let dec = e.attr("step").and_then(|s| s.split_once('.').map(|(_, f)| f.len())).unwrap_or(0).min(10);
            let s = if dec == 0 && v.fract() == 0.0 { format!("{}", v as i64) } else { format!("{:.*}", dec.max(1), v).trim_end_matches('0').trim_end_matches('.').to_owned() };
            if cur.map_or(true, |c| (c - v).abs() > 1e-12) {
                set_field_value(&mut d, n, &s);
                let len = s.chars().count();
                d.set_field_sel(n, len, len);
                true
            } else {
                false
            }
        };
        if changed {
            self.need_frame = true;
            if self.js.is_some() {
                self.tasks.push_back(Task::Event { target: n.0 as i64, kind: "input".into(), init: "{\"bubbles\":true,\"composed\":true}".into() });
                self.tasks.push_back(Task::Event { target: n.0 as i64, kind: "change".into(), init: "{\"bubbles\":true}".into() });
            }
        }
        changed
    }

    fn default_mouse_down(&mut self, x: f32, y: f32, button: u8, mods: Mods, count: u32) {
        use raccoon_engine::selection::{Granularity, Selection};
        self.drag = None;
        if button != 0 {
            return;
        }
        let Some(doc) = self.doc.clone() else { return };
        let target = element_at(&doc.borrow(), x, y);
        let editable = target.filter(|&n| is_editable(&doc.borrow(), n));
        if let Some(n) = editable {
            self.set_focus(Some(n));
            if self.spin_number(n, x, y) {
                return;
            }
            let mut d = doc.borrow_mut();
            d.page.set_selection(None);
            let off = d.field_offset_at(n, x, y);
            let v: Vec<char> = field_value(&d, n).chars().collect();
            let (a, f) = match count {
                1 if mods.shift => (d.field_sel(n).0, off),
                1 => (off, off),
                2 => word_at(&v, off),
                _ => (0, v.len()),
            };
            d.set_field_sel(n, a, f);
            drop(d);
            self.drag = Some(Drag::Field(n, count.min(3), a.min(f), a.max(f)));
            self.need_frame = true;
            return;
        }
        // Controls and links do not start a text selection.
        let on_control = {
            let d = doc.borrow();
            let mut n = target;
            let mut hit = false;
            while let Some(x) = n {
                if matches!(d.page.doc.tag_name(x), Some("button" | "select" | "input" | "textarea" | "video" | "audio")) {
                    hit = true;
                    break;
                }
                n = d.page.doc.node(x).parent;
            }
            hit
        };
        // Pressing focuses what is focusable there (buttons, links,
        // [tabindex]…) and takes focus from anything else, as in Firefox
        // and Chrome on Linux.
        let focus_to = focusable_ancestor(&doc.borrow(), target);
        self.set_page_focus(focus_to);
        let mut d = doc.borrow_mut();
        let p = (x, y + d.scroll_y);
        if on_control {
            d.page.set_selection(None);
        } else {
            let mode = match count {
                1 => Granularity::Char,
                2 => Granularity::Word,
                _ => Granularity::Block,
            };
            let sel = match d.page.selection() {
                Some(old) if mods.shift && count == 1 => Selection { focus: p, ..old },
                _ => Selection { anchor: p, focus: p, mode },
            };
            d.page.set_selection(Some(sel));
            drop(d);
            self.drag = Some(Drag::Page);
        }
        self.need_frame = true;
    }

    /// Tell the browser what is under a right-click.
    fn context_menu(&mut self, x: f32, y: f32) {
        let Some(doc) = self.doc.clone() else { return };
        let info = {
            let d = doc.borrow();
            let target = element_at(&d, x, y);
            let mut image = None;
            if let Some(t) = target {
                let e = d.page.doc.element(t);
                if matches!(d.page.doc.tag_name(t), Some("img")) {
                    image = e.and_then(|e| e.attr("src")).and_then(|s| d.page.base.join(s.trim()).ok()).map(|u| u.to_string());
                }
            }
            let editable = d.focus.is_some() && target == d.focus;
            // Beside everything: the page itself.
            let node = target.or_else(|| d.page.doc.node(NodeId::ROOT).children.iter().copied().find(|&n| d.page.doc.element(n).is_some()));
            ContextInfo { link: d.page.link_at(x, y, d.scroll_y), image, selection: None, editable, node: node.map(|n| n.0 as i64) }
        };
        let selection = self.selected_text();
        self.send(Update::ContextMenu { x, y, info: ContextInfo { selection, ..info } });
    }

    /// The pointer moved with the button held: extend the selection.
    fn drag_to(&mut self, x: f32, y: f32) {
        let Some(drag) = self.drag else { return };
        let Some(doc) = self.doc.clone() else { return };
        let mut d = doc.borrow_mut();
        match drag {
            Drag::Field(n, count, s0, e0) => {
                if d.focus != Some(n) {
                    return;
                }
                let off = d.field_offset_at(n, x, y);
                let (a, f) = match count {
                    1 => (d.field_sel(n).0, off),
                    // Whole words: the pressed word stays selected and the
                    // far end snaps to word edges.
                    2 => {
                        let v: Vec<char> = field_value(&d, n).chars().collect();
                        let (ws, we) = word_at(&v, off);
                        if ws < s0 { (e0, ws) } else { (s0, we.max(e0)) }
                    }
                    _ => (s0, e0),
                };
                if d.field_sel(n) != (a, f) {
                    d.set_field_sel(n, a, f);
                    self.need_frame = true;
                }
            }
            Drag::Page => {
                if let Some(s) = d.page.selection() {
                    let p = (x, y + d.scroll_y);
                    if s.focus != p {
                        d.page.set_selection(Some(raccoon_engine::selection::Selection { focus: p, ..s }));
                        self.need_frame = true;
                    }
                }
            }
        }
    }

    /// The button came up. True when the press selected text, so the
    /// click must not also activate (follow a link, refocus).
    fn end_drag(&mut self) -> bool {
        match self.drag.take() {
            Some(Drag::Field(..)) => true,
            Some(Drag::Page) => self.doc.as_ref().map_or(false, |d| !d.borrow().page.selection_text().is_empty()),
            None => false,
        }
    }

    fn default_click(&mut self, x: f32, y: f32, button: u8, mods: Mods) {
        let Some(doc) = self.doc.clone() else { return };
        let d = doc.borrow();
        let Some(mut n) = element_at(&d, x, y) else {
            drop(d);
            self.set_focus(None);
            return;
        };
        if button == 0 {
            let target = if is_editable(&d, n) { Some(n) } else { None };
            if target.is_some() || d.focus.is_some() {
                drop(d);
                self.set_focus(target);
                if target.is_some() {
                    return;
                }
                return self.default_click(x, y, button, mods);
            }
        }
        // Walk up to a link or a submit button.
        if button == 0 && matches!(d.page.doc.tag_name(n), Some("video") | Some("audio")) {
            drop(d);
            if self.toggle_media(n) {
                return;
            }
            return;
        }
        loop {
            if let Some(e) = d.page.doc.element(n) {
                match e.name.as_str() {
                    "a" | "area" => {
                        if let Some(h) = e.attr("href") {
                            if let Some(code) = h.trim().strip_prefix("javascript:") {
                                let code = percent_decode(code);
                                let page_url = d.page.url.to_string();
                                let may = d.csp.allows_inline(csp::Kind::Script, &Default::default(), h.trim());
                                drop(d);
                                if !may {
                                    return;
                                }
                                self.call_js(move |ctx| {
                                    eval_classic(&ctx, code, &page_url)?;
                                    Ok(())
                                });
                                return;
                            }
                            if let Some(url) = d.page.base.join(h.trim()).ok() {
                                let target = link_target(&d, e);
                                if let Some(u) = self.danger.clone().filter(|_| url.as_str() == OPEN_ANYWAY && d.frames.place.parent.is_none()) {
                                    drop(d);
                                    crate::adblock::risk(u.host_str().unwrap_or(""));
                                    self.send(Update::Navigate { url: u, replace: true, new_tab: false, referrer: None, post: None });
                                    return;
                                }
                                if let Some(name) = e.attr("download").filter(|_| button == 0 && !mods.alt) {
                                    if content_forms::download(&d, &url, name) {
                                        return;
                                    }
                                }
                                let blank = target.eq_ignore_ascii_case("_blank");
                                let asked = button == 1 || mods.ctrl || mods.meta;
                                let new_tab = asked || blank;
                                let referrer = Some(d.page.url.clone());
                                drop(d);
                                if !asked && (self.go_target(&target, &url, &referrer, &None) || (blank && !doc.borrow().frames.place.sandbox.popups)) {
                                    return;
                                }
                                self.send(Update::Navigate { url, replace: false, new_tab, referrer, post: None });
                            }
                            return;
                        }
                    }
                    // Scripts off: a <summary> opens and closes its <details>.
                    "summary" if self.js.is_none() && button == 0 => {
                        let Some(p) = d.page.doc.node(n).parent.filter(|&p| d.page.doc.tag_name(p) == Some("details")) else { return };
                        let open = d.page.doc.element(p).map_or(false, |e| e.attr("open").is_some());
                        drop(d);
                        let mut d = doc.borrow_mut();
                        if open {
                            d.page.doc.remove_attr(p, "open");
                        } else {
                            d.page.doc.set_attr(p, "open", "");
                        }
                        d.changed_attr(p, "open");
                        drop(d);
                        self.need_frame = true;
                        return;
                    }
                    // Scripts off: checkboxes, radios and labels (with scripts
                    // the page's dispatch does this).
                    "input" if self.js.is_none() && button == 0 && e.attr("type").is_some_and(|t| t.eq_ignore_ascii_case("file")) => {
                        drop(d);
                        doc.borrow_mut().pick_files(n);
                        self.flush_out();
                        return;
                    }
                    "input" | "label" if self.js.is_none() && button == 0 => {
                        let target = if e.name == "label" {
                            match e.attr("for") {
                                Some(f) => d.page.doc.descendants(NodeId::ROOT).into_iter().find(|&x| d.page.doc.element(x).map_or(false, |e| e.id.as_deref() == Some(f))),
                                None => d.page.doc.descendants(n).into_iter().find(|&x| matches!(d.page.doc.tag_name(x), Some("input" | "select" | "textarea"))),
                            }
                        } else {
                            Some(n)
                        };
                        if let Some(t) = target {
                            let ty = d.page.doc.element(t).and_then(|e| e.attr("type")).unwrap_or("text").to_ascii_lowercase();
                            let disabled = d.page.doc.element(t).map_or(true, |e| e.attr("disabled").is_some());
                            if !disabled && (ty == "checkbox" || ty == "radio") {
                                drop(d);
                                let mut d = doc.borrow_mut();
                                let on = if ty == "radio" { true } else { !d.page.doc.element(t).map_or(false, |e| e.attr("checked").is_some()) };
                                if ty == "radio" {
                                    let name = d.page.doc.element(t).and_then(|e| e.attr("name")).map(str::to_owned);
                                    if let Some(name) = name {
                                        let group: Vec<NodeId> = d.page.doc.elements_by_tag("input").into_iter().filter(|&x| {
                                            x != t && d.page.doc.element(x).map_or(false, |e| e.attr("name") == Some(name.as_str()) && e.attr("type").map_or(false, |v| v.eq_ignore_ascii_case("radio")))
                                        }).collect();
                                        for x in group {
                                            d.form_checked.insert(x, false);
                                            d.page.doc.remove_attr(x, "checked");
                                            d.changed_attr(x, "checked");
                                        }
                                    }
                                }
                                d.form_checked.insert(t, on);
                                if on { d.page.doc.set_attr(t, "checked", "") } else { d.page.doc.remove_attr(t, "checked") }
                                d.changed_attr(t, "checked");
                                drop(d);
                                self.need_frame = true;
                                return;
                            }
                            if e.name == "label" && is_editable(&d, t) {
                                drop(d);
                                self.set_focus(Some(t));
                                return;
                            }
                        }
                    }
                    "select" if button == 0 => {
                        if e.attr("disabled").is_some() {
                            return;
                        }
                        let multiple = e.attr("multiple").is_some();
                        let size = e.attr("size").and_then(|v| v.trim().parse::<usize>().ok()).unwrap_or(if multiple { 4 } else { 1 });
                        drop(d);
                        let mut d = doc.borrow_mut();
                        let kb = d.keyboard_input;
                        d.page.set_focus_state(Some(n), kb);
                        let sy = d.scroll_y;
                        d.ensure_layout();
                        let Some(r) = d.page.element_rect_page(n, sy) else { return };
                        let Some(st) = d.page.computed_style(n).cloned() else { return };
                        let opts = select_options(&d, n);
                        if size > 1 || multiple {
                            // A list box: the row under the pointer.
                            let row = (st.font_size * 1.25).round().max(1.0);
                            let top = r.y + st.border_width[0] + st.padding[0].px;
                            let i = ((y + sy - top) / row).floor();
                            drop(d);
                            if i >= 0.0 && (i as usize) < opts.len() && !opts[i as usize].1 {
                                self.choose_option(n, i as usize, multiple && mods.ctrl);
                            }
                            return;
                        }
                        let mut items = Vec::new();
                        let mut selected = None;
                        let dom = &d.page.doc;
                        let mut last_group: Option<NodeId> = None;
                        for (i, &(o, disabled, sel)) in opts.iter().enumerate() {
                            let group = dom.node(o).parent.filter(|&p| dom.tag_name(p) == Some("optgroup"));
                            if group != last_group {
                                if let Some(g) = group {
                                    let label = dom.element(g).and_then(|e| e.attr("label")).unwrap_or("").to_owned();
                                    items.push(PopupItem { label, disabled: true, group: true, nested: false, option: usize::MAX });
                                }
                                last_group = group;
                            }
                            if sel {
                                selected = Some(items.len());
                            }
                            items.push(PopupItem { label: option_label(dom, o), disabled, group: false, nested: group.is_some(), option: i });
                        }
                        let rect = [r.x, r.y - sy, r.w, r.h];
                        let font_size = st.font_size;
                        drop(d);
                        if !items.is_empty() {
                            self.send(Update::SelectPopup { node: n.0 as i64, rect, items, selected, font_size });
                        }
                        return;
                    }
                    "button" | "input" => {
                        let ty = e.attr("type").unwrap_or(if e.name == "button" { "submit" } else { "text" }).to_ascii_lowercase();
                        if (ty == "submit" || ty == "image") && e.attr("disabled").is_none() && button == 0 {
                            let mut f = d.page.doc.node(n).parent;
                            while let Some(p) = f {
                                if d.page.doc.tag_name(p) == Some("form") {
                                    break;
                                }
                                f = d.page.doc.node(p).parent;
                            }
                            if let Some(form) = f {
                                drop(d);
                                self.submit_form(form, Some(n));
                            }
                            return;
                        }
                    }
                    _ => {}
                }
            }
            match d.page.doc.node(n).parent {
                Some(p) => n = p,
                None => return,
            }
        }
    }

    /// Select option `i` of `<select>` `n` as the user did, firing `input`
    /// and `change` when the selection changed.
    fn choose_option(&mut self, n: NodeId, i: usize, toggle: bool) {
        let Some(doc) = self.doc.clone() else { return };
        let changed = {
            let mut d = doc.borrow_mut();
            let opts = select_options(&d, n);
            let Some(&(chosen, disabled, _)) = opts.get(i) else { return };
            if disabled {
                return;
            }
            let mut changed = false;
            for &(o, _, sel) in &opts {
                let want = if toggle { if o == chosen { !sel } else { sel } } else { o == chosen };
                if want != sel {
                    changed = true;
                    if want { d.page.doc.set_attr(o, "selected", "") } else { d.page.doc.remove_attr(o, "selected") }
                    d.changed_attr(o, "selected");
                }
            }
            if changed {
                d.changed_attr(n, "value");
            }
            changed
        };
        if changed {
            self.need_frame = true;
            if self.js.is_some() {
                self.tasks.push_back(Task::Event { target: n.0 as i64, kind: "input".into(), init: "{\"bubbles\":true,\"composed\":true}".into() });
                self.tasks.push_back(Task::Event { target: n.0 as i64, kind: "change".into(), init: "{\"bubbles\":true}".into() });
            }
        }
    }

    fn submit_form(&mut self, form: NodeId, submitter: Option<NodeId>) {
        // method=dialog closes the dialog instead (done by the click's
        // activation behaviour in script); nothing to navigate to.
        if let Some(doc) = self.doc.clone() {
            let d = doc.borrow();
            let dom = &d.page.doc;
            let m = submitter.and_then(|s| dom.element(s)).and_then(|e| e.attr("formmethod")).or_else(|| dom.element(form).and_then(|e| e.attr("method")));
            if m.map_or(false, |m| m.eq_ignore_ascii_case("dialog")) {
                return;
            }
        }
        if self.js.is_some() {
            let ok = Rc::new(Cell::new(true));
            let o2 = ok.clone();
            let by = submitter.map_or(-1, |s| s.0 as i64);
            self.call_js(move |ctx| {
                let valid: Function = hook(&ctx, "hookValidate")?;
                if !valid.call::<_, bool>((form.0, by))? {
                    o2.set(false);
                    return Ok(());
                }
                let f: Function = hook(&ctx, "hookDispatch")?;
                let init = Object::new(ctx.clone())?;
                init.set("bubbles", true)?;
                init.set("cancelable", true)?;
                o2.set(f.call((form.0, "submit", init))?);
                Ok(())
            });
            if !ok.get() {
                return;
            }
        }
        self.submit_form_now(form, submitter);
    }

    /// Submit without a `submit` event (form.submit(), or after one).
    fn submit_form_now(&mut self, form: NodeId, submitter: Option<NodeId>) {
        let Some(doc) = self.doc.clone() else { return };
        let d = doc.borrow();
        if !d.frames.place.sandbox.forms {
            return;
        }
        let dom = &d.page.doc;
        let Some(fe) = dom.element(form) else { return };
        let target = link_target(&d, fe);
        // The button pressed may say otherwise.
        let by = submitter.and_then(|s| dom.element(s));
        let say = |own: &str, name: &str| by.and_then(|b| b.attr(own)).or_else(|| fe.attr(name));
        let target = by.and_then(|b| b.attr("formtarget")).map_or(target, str::to_owned);
        let method = say("formmethod", "method").unwrap_or("get").to_ascii_lowercase();
        let is_multipart = say("formenctype", "enctype").is_some_and(|t| t.trim().eq_ignore_ascii_case("multipart/form-data"));
        let action = say("formaction", "action").filter(|a| !a.trim().is_empty()).unwrap_or(d.page.url.as_str());
        let Ok(mut url) = d.page.base.join(action.trim()) else { return };
        if !d.csp.allows_url(csp::Kind::Form, &url, &url, &Default::default()) {
            return;
        }
        let mut pairs: Vec<(String, Field)> = Vec::new();
        // For the password manager.
        let mut password: Option<String> = None;
        let mut username: Option<String> = None;
        let mut last_text: Option<String> = None;
        let mut remembered: Vec<(String, String)> = Vec::new();
        for n in dom.descendants(form) {
            let Some(e) = dom.element(n) else { continue };
            if e.attr("disabled").is_some() {
                continue;
            }
            let name = e.attr("name").unwrap_or("");
            match e.name.as_str() {
                "input" => {
                    let ty = e.attr("type").unwrap_or("text").to_ascii_lowercase();
                    match ty.as_str() {
                        "checkbox" | "radio" => {
                            let checked = d.form_checked.get(&n).copied().unwrap_or(e.attr("checked").is_some());
                            if checked && !name.is_empty() {
                                pairs.push((name.into(), e.attr("value").unwrap_or("on").into()));
                            }
                        }
                        "submit" | "image" | "button" | "reset" => {
                            if Some(n) == submitter && !name.is_empty() {
                                pairs.push((name.into(), e.attr("value").unwrap_or("").into()));
                            }
                        }
                        "file" => match d.files.get(&n) {
                            _ if name.is_empty() => {}
                            Some(f) => pairs.extend(f.iter().map(|p| (name.to_owned(), Field::File(Some(p.clone()))))),
                            None => pairs.push((name.into(), Field::File(None))),
                        },
                        _ => {
                            let v = field_value(&d, n);
                            match ty.as_str() {
                                "password" => {
                                    if password.is_none() && !v.is_empty() {
                                        password = Some(v.clone());
                                        username = last_text.clone();
                                    }
                                }
                                "text" | "email" | "tel" | "" => {
                                    if !v.is_empty() {
                                        last_text = Some(v.clone());
                                        if !name.is_empty() && rememberable(e) {
                                            remembered.push((name.to_owned(), v.clone()));
                                        }
                                    }
                                }
                                _ => {}
                            }
                            if !name.is_empty() {
                                pairs.push((name.into(), v.into()));
                            }
                        }
                    }
                }
                "textarea" if !name.is_empty() => pairs.push((name.into(), field_value(&d, n).into())),
                "select" if !name.is_empty() => {
                    let opts: Vec<NodeId> = dom.descendants(n).into_iter().filter(|&o| dom.tag_name(o) == Some("option")).collect();
                    let on = |o: &&NodeId| dom.element(**o).map_or(false, |e| e.attr("selected").is_some());
                    let chosen: Vec<NodeId> = if e.attr("multiple").is_some() {
                        opts.iter().filter(on).copied().collect()
                    } else {
                        opts.iter().find(on).or(opts.first()).copied().into_iter().collect()
                    };
                    for o in chosen {
                        let oe = dom.element(o).unwrap();
                        let v = oe.attr("value").map(str::to_owned).unwrap_or_else(|| dom.text_content(o).trim().to_owned());
                        pairs.push((name.into(), v.into()));
                    }
                }
                "button" => {
                    if Some(n) == submitter && !name.is_empty() {
                        pairs.push((name.into(), e.attr("value").unwrap_or("").into()));
                    }
                }
                _ => {}
            }
        }
        let page_url = d.page.url.clone();
        let referrer = Some(page_url.clone());
        drop(d);
        if self.settings.save_form_data && matches!(page_url.scheme(), "http" | "https") && (password.is_some() || !remembered.is_empty()) {
            let login = password.map(|p| (username.unwrap_or_default(), p));
            self.send(Update::FormSubmitted { site: page_url.origin().ascii_serialization(), login, fields: remembered });
        }
        let post = if method == "post" {
            if is_multipart {
                match content_forms::multipart(&pairs) {
                    Ok(b) => Some(b),
                    Err(e) => return self.send(Update::Notice(format!("The form was not sent. {e}"))),
                }
            } else {
                let mut body = url::form_urlencoded::Serializer::new(String::new());
                body.extend_pairs(content_forms::text_pairs(&pairs));
                Some(FormBody { body: body.finish().into_bytes(), content_type: "application/x-www-form-urlencoded".into() })
            }
        } else {
            let pairs = content_forms::text_pairs(&pairs);
            url.query_pairs_mut().clear().extend_pairs(pairs.iter().map(|(a, b)| (a.as_str(), b.as_str())));
            None
        };
        self.set_focus(None);
        if !self.go_target(&target, &url, &referrer, &post) {
            self.send(Update::Navigate { url, replace: false, new_tab: false, referrer, post });
        }
    }

    // ------------------------------------------------------------------
    // Text fields, autofill and plugins
    // ------------------------------------------------------------------

    /// Give a text field keyboard focus (or take it away).
    /// Move keyboard focus to the next (or previous) element in Tab order,
    /// scrolling it into view. Past the last one, focus leaves the page.
    fn tab_focus(&mut self, back: bool) {
        let Some(doc) = self.doc.clone() else { return };
        let next = {
            let mut d = doc.borrow_mut();
            d.keyboard_input = true;
            let order = tab_order(&mut d);
            let cur = d.page.state.focus;
            let i = cur.and_then(|c| order.iter().position(|&x| x == c));
            let j = match (i, back) {
                (Some(i), false) => Some(i + 1),
                (Some(i), true) => i.checked_sub(1),
                (None, false) => Some(0),
                (None, true) => order.len().checked_sub(1),
            };
            j.and_then(|j| order.get(j).copied())
        };
        if let Some(nx) = next {
            if is_editable(&doc.borrow(), nx) {
                // Tabbing into a field selects its text.
                let len = field_value(&doc.borrow(), nx).chars().count();
                doc.borrow_mut().sel.insert(nx, (0, len));
            }
            let r = {
                let mut d = doc.borrow_mut();
                let sy = d.scroll_y;
                d.page.element_rect_page(nx, sy)
            };
            if let Some(r) = r {
                let vh = self.viewport.1;
                if r.y < self.scroll_y || r.bottom() > self.scroll_y + vh {
                    self.scroll_y = (r.y - vh / 3.0).max(0.0);
                    self.send(Update::ScrollTo(self.scroll_y));
                }
            }
        }
        self.set_page_focus(next);
        self.need_frame = true;
    }

    /// Focus any element (None: blur). Text fields also take typing.
    fn set_page_focus(&mut self, n: Option<NodeId>) {
        let Some(doc) = self.doc.clone() else { return };
        if n.map_or(false, |x| is_editable(&doc.borrow(), x)) {
            return self.set_focus(n);
        }
        {
            let mut d = doc.borrow_mut();
            let kb = d.keyboard_input;
            d.page.set_focus_state(n, kb);
            if d.focus.is_some() {
                d.focus = None;
                d.sync_edit();
            }
        }
        if self.editing {
            self.editing = false;
            self.send(Update::Editing(false));
        }
        if self.js.is_some() {
            let id = n.map_or(-1, |x| x.0 as i64);
            self.call_js(move |ctx| {
                let f: Function = hook(&ctx, "hookFocus")?;
                f.call::<_, ()>((id,))?;
                Ok(())
            });
        }
    }

    fn set_focus(&mut self, n: Option<NodeId>) {
        let Some(doc) = self.doc.clone() else { return };
        let old = doc.borrow().focus;
        if old == n {
            return;
        }
        {
            let mut d = doc.borrow_mut();
            d.focus = n;
            d.page.set_focus_state(n, true);
            d.sync_edit();
        }
        let editing = n.is_some();
        if editing != self.editing {
            self.editing = editing;
            self.send(Update::Editing(editing));
        }
        if self.js.is_some() {
            let id = n.map_or(-1, |x| x.0 as i64);
            self.call_js(move |ctx| {
                let f: Function = hook(&ctx, "hookFocus")?;
                f.call::<_, ()>((id,))?;
                Ok(())
            });
        }
    }

    /// Edit the focused text field with a key press.
    fn native_edit(&mut self, key: &str, text: Option<&str>, mods: Mods) {
        let Some(doc) = self.doc.clone() else { return };
        let Some(n) = doc.borrow().focus else {
            // Not in a text field: Tab moves focus, Enter/Space activate.
            if key == "Tab" && !mods.ctrl && !mods.alt && !mods.meta {
                return self.tab_focus(mods.shift);
            }
            let cur = doc.borrow().page.state.focus;
            if let Some(c) = cur {
                let d = doc.borrow();
                let name = d.page.doc.tag_name(c).unwrap_or("").to_owned();
                let ty = d.page.doc.element(c).and_then(|e| e.attr("type")).unwrap_or("").to_ascii_lowercase();
                drop(d);
                let button_like = name == "button" || name == "summary" || (name == "input" && matches!(ty.as_str(), "submit" | "button" | "reset" | "checkbox" | "radio" | "image"));
                let activate = match key {
                    "Enter" => button_like && !matches!(ty.as_str(), "checkbox" | "radio") || name == "a" || name == "area",
                    " " => button_like,
                    _ => false,
                };
                if activate && self.js.is_some() {
                    let id = c.0 as i64;
                    self.call_js(move |ctx| {
                        let f: Function = hook(&ctx, "hookActivate")?;
                        f.call::<_, ()>((id,))?;
                        Ok(())
                    });
                    self.need_frame = true;
                }
            }
            return;
        };
        // History belongs to one document.
        let doc_key = Rc::as_ptr(&doc) as *const () as usize;
        if self.undo_doc != doc_key {
            self.undo.clear();
            self.undo_doc = doc_key;
        }
        if mods.ctrl || mods.meta {
            let k = key.to_ascii_lowercase();
            let redo = (k == "z" && mods.shift) || k == "y";
            if k == "z" || k == "y" {
                return self.undo_edit(n, redo);
            }
        }
        let sel_before = doc.borrow().field_sel(n);
        let is_textarea = doc.borrow().page.doc.tag_name(n) == Some("textarea");
        let old = field_value(&doc.borrow(), n);
        let mut v: Vec<char> = old.chars().collect();
        let (mut a, mut f) = doc.borrow().field_sel(n);
        let (lo, hi) = (a.min(f), a.max(f));
        let word = mods.ctrl || mods.alt;
        // Line start/end around offset `i` (textareas).
        let line_start = |v: &[char], i: usize| v[..i].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
        let line_end = |v: &[char], i: usize| v[i..].iter().position(|&c| c == '\n').map_or(v.len(), |p| i + p);
        let moved = |a: &mut usize, f: &mut usize, to: usize, extend: bool| {
            *f = to;
            if !extend {
                *a = to;
            }
        };
        let replace = |v: &mut Vec<char>, lo: usize, hi: usize, with: &str| -> usize {
            let ins: Vec<char> = with.chars().collect();
            let n = ins.len();
            v.splice(lo..hi, ins);
            lo + n
        };
        match key {
            "Backspace" => {
                if lo != hi {
                    a = replace(&mut v, lo, hi, "");
                } else if lo > 0 {
                    let from = if word { prev_word(&v, lo) } else { lo - 1 };
                    a = replace(&mut v, from, lo, "");
                }
                f = a;
            }
            "Delete" => {
                if lo != hi {
                    a = replace(&mut v, lo, hi, "");
                } else if lo < v.len() {
                    let to = if word { next_word(&v, lo) } else { lo + 1 };
                    a = replace(&mut v, lo, to, "");
                }
                f = a;
            }
            "ArrowLeft" => {
                if lo != hi && !mods.shift {
                    a = lo;
                    f = lo;
                } else {
                    let to = if word { prev_word(&v, f) } else { f.saturating_sub(1) };
                    moved(&mut a, &mut f, to, mods.shift);
                }
            }
            "ArrowRight" => {
                if lo != hi && !mods.shift {
                    a = hi;
                    f = hi;
                } else {
                    let to = if word { next_word(&v, f) } else { (f + 1).min(v.len()) };
                    moved(&mut a, &mut f, to, mods.shift);
                }
            }
            "Home" => {
                let to = if is_textarea && !mods.ctrl { line_start(&v, f) } else { 0 };
                moved(&mut a, &mut f, to, mods.shift);
            }
            "End" => {
                let to = if is_textarea && !mods.ctrl { line_end(&v, f) } else { v.len() };
                moved(&mut a, &mut f, to, mods.shift);
            }
            "ArrowUp" | "ArrowDown" if !is_textarea && doc.borrow().page.doc.element(n).and_then(|e| e.attr("type")).map_or(false, |t| t.eq_ignore_ascii_case("number")) => {
                self.step_number(n, key == "ArrowUp");
                return;
            }
            "ArrowUp" | "ArrowDown" | "PageUp" | "PageDown" => {
                let up = key == "ArrowUp" || key == "PageUp";
                let to = if !is_textarea {
                    if up { 0 } else { v.len() }
                } else {
                    let ls = line_start(&v, f);
                    let col = f - ls;
                    if up {
                        if ls == 0 { 0 } else {
                            let ps = line_start(&v, ls - 1);
                            (ps + col).min(ls - 1)
                        }
                    } else {
                        let le = line_end(&v, f);
                        if le >= v.len() { v.len() } else {
                            let ns = le + 1;
                            (ns + col).min(line_end(&v, ns))
                        }
                    }
                };
                moved(&mut a, &mut f, to, mods.shift);
            }
            "Escape" => return self.set_focus(None),
            "Tab" => return self.tab_focus(mods.shift),
            "Enter" if !is_textarea => {
                // Implicit submission.
                let form = {
                    let d = doc.borrow();
                    let mut f = d.page.doc.node(n).parent;
                    while let Some(p) = f {
                        if d.page.doc.tag_name(p) == Some("form") {
                            break;
                        }
                        f = d.page.doc.node(p).parent;
                    }
                    f
                };
                if let Some(form) = form {
                    self.submit_form(form, None);
                }
                return;
            }
            "Enter" => {
                a = replace(&mut v, lo, hi, "\n");
                f = a;
            }
            _ => match text {
                Some(t) if !mods.ctrl && !mods.meta && !t.is_empty() && !t.chars().all(char::is_control) => {
                    let t: String = if is_textarea { t.to_owned() } else { t.replace(['\n', '\r'], "") };
                    // maxlength limits typed text.
                    let max = doc.borrow().page.doc.element(n).and_then(|e| e.attr("maxlength")).and_then(|m| m.trim().parse::<usize>().ok());
                    let room = max.map_or(usize::MAX, |m| m.saturating_sub(v.len() - (hi - lo)));
                    let t: String = t.chars().take(room).collect();
                    a = replace(&mut v, lo, hi, &t);
                    f = a;
                }
                _ => return,
            },
        }
        let new: String = v.iter().collect();
        let changed = new != old;
        let input_event = {
            let it = match key {
                "Backspace" if word => "deleteWordBackward",
                "Backspace" => "deleteContentBackward",
                "Delete" if word => "deleteWordForward",
                "Delete" => "deleteContentForward",
                "Enter" => "insertLineBreak",
                "" => "insertFromPaste",
                _ => "insertText",
            };
            let data = match it {
                "insertText" | "insertFromPaste" => text.map(|t| format!(",\"data\":{}", crate::idb::json_str(t))).unwrap_or_default(),
                _ => String::new(),
            };
            format!("\"bubbles\":true,\"composed\":true,\"inputType\":\"{it}\"{data}")
        };
        if changed && self.js.is_some() {
            // The page may refuse the edit, or make one of its own.
            if !self.dispatch_now(n, "beforeinput", format!("{{{input_event},\"cancelable\":true}}")) {
                return;
            }
            if field_value(&doc.borrow(), n) != old || doc.borrow().focus != Some(n) {
                return;
            }
        }
        if changed {
            // Runs of typed characters (or of deletions) undo together.
            let kind = match key {
                "Backspace" | "Delete" => 2,
                "" => 3,
                _ if text.is_some() && key != "Enter" => 1,
                _ => 3,
            };
            let h = self.undo.entry(n).or_default();
            let now = Instant::now();
            let merge = kind != 3
                && h.kind == kind
                && sel_before.0 == sel_before.1
                && h.at.map_or(false, |t| now.duration_since(t) < Duration::from_millis(1500))
                && !h.undo.is_empty()
                && !text.map_or(false, |t| t.chars().all(char::is_whitespace));
            if !merge {
                h.undo.push((old.clone(), sel_before.0, sel_before.1));
                if h.undo.len() > 100 {
                    h.undo.remove(0);
                }
            }
            h.redo.clear();
            h.kind = kind;
            h.at = Some(now);
        }
        {
            let mut d = doc.borrow_mut();
            if changed {
                set_field_value(&mut d, n, &new);
            }
            d.set_field_sel(n, a, f);
        }
        self.need_frame = true;
        if changed && self.js.is_some() {
            self.dispatch_now(n, "input", format!("{{{input_event}}}"));
        }
    }

    /// Dispatch an event at once; false if the page cancelled it.
    fn dispatch_now(&mut self, target: NodeId, kind: &'static str, init: String) -> bool {
        let ok = Rc::new(Cell::new(true));
        let o2 = ok.clone();
        self.call_js(move |ctx| {
            let init: Value = ctx.json_parse(init)?;
            let f: Function = hook(&ctx, "hookDispatch")?;
            o2.set(f.call((target.0 as i64, kind, init))?);
            Ok(())
        });
        ok.get()
    }

    /// Ctrl+Z / Ctrl+Shift+Z (Ctrl+Y) in a text field.
    fn undo_edit(&mut self, n: NodeId, redo: bool) {
        let Some(doc) = self.doc.clone() else { return };
        let h = self.undo.entry(n).or_default();
        let Some((value, a, f)) = (if redo { h.redo.pop() } else { h.undo.pop() }) else { return };
        let cur = field_value(&doc.borrow(), n);
        let sel = doc.borrow().field_sel(n);
        if redo { h.undo.push((cur, sel.0, sel.1)) } else { h.redo.push((cur, sel.0, sel.1)) }
        // The next edit starts a new step.
        h.kind = 0;
        {
            let mut d = doc.borrow_mut();
            set_field_value(&mut d, n, &value);
            let len = value.chars().count();
            d.set_field_sel(n, a.min(len), f.min(len));
        }
        self.need_frame = true;
        if self.js.is_some() {
            let it = if redo { "historyRedo" } else { "historyUndo" };
            self.tasks.push_back(Task::Event { target: n.0 as i64, kind: "input".into(), init: format!("{{\"bubbles\":true,\"composed\":true,\"inputType\":\"{it}\"}}") });
        }
    }

    /// The selected text of the focused field (or the page selection).
    fn selected_text(&self) -> Option<String> {
        let d = self.doc.as_ref()?.borrow();
        if let Some(n) = d.focus {
            let (a, f) = d.field_sel(n);
            let is_pw = d.page.doc.element(n).and_then(|e| e.attr("type")).map_or(false, |t| t.eq_ignore_ascii_case("password"));
            if a == f || is_pw {
                return None;
            }
            return Some(field_value(&d, n).chars().skip(a.min(f)).take(a.max(f) - a.min(f)).collect());
        }
        let t = d.page.selection_text();
        (!t.is_empty()).then_some(t)
    }

    /// Clipboard and select-all commands from the browser.
    fn edit_command(&mut self, cmd: EditCmd) {
        let Some(doc) = self.doc.clone() else { return };
        let focus = doc.borrow().focus;
        match cmd {
            EditCmd::SelectAll => {
                let mut d = doc.borrow_mut();
                if let Some(n) = focus {
                    let len = field_value(&d, n).chars().count();
                    d.set_field_sel(n, 0, len);
                } else {
                    d.page.select_all();
                }
                drop(d);
                self.need_frame = true;
            }
            EditCmd::Copy | EditCmd::Cut => {
                if let Some(t) = self.selected_text() {
                    self.send(Update::Copy(t));
                    if matches!(cmd, EditCmd::Cut) && focus.is_some() {
                        self.native_edit("Delete", None, Mods::default());
                    }
                }
            }
            EditCmd::Paste(t) => {
                if focus.is_some() {
                    self.native_edit("", Some(&t), Mods::default());
                }
            }
        }
    }

    /// Fill saved logins and form entries into empty fields of this site.
    fn autofill(&mut self, site: &str, logins: &[(String, String)], fields: &[(String, String)]) {
        let Some(doc) = self.doc.clone() else { return };
        let mut d = doc.borrow_mut();
        if d.page.url.origin().ascii_serialization() != site {
            return;
        }
        let inputs: Vec<NodeId> = d.page.doc.elements_by_tag("input");
        let mut last_text: Option<NodeId> = None;
        let mut filled = false;
        for n in inputs {
            if !is_editable(&d, n) {
                continue;
            }
            let (ty, name) = {
                let e = d.page.doc.element(n).unwrap();
                (e.attr("type").unwrap_or("text").to_ascii_lowercase(), e.attr("name").unwrap_or("").to_owned())
            };
            let empty = field_value(&d, n).is_empty();
            if ty == "password" {
                if let Some((user, pass)) = logins.first() {
                    if empty {
                        set_field_value(&mut d, n, pass);
                        filled = true;
                    }
                    if let Some(u) = last_text.take() {
                        if field_value(&d, u).is_empty() && !user.is_empty() {
                            set_field_value(&mut d, u, user);
                        }
                    }
                }
                continue;
            }
            if matches!(ty.as_str(), "text" | "email" | "tel") {
                last_text = Some(n);
                if empty && rememberable(d.page.doc.element(n).unwrap()) {
                    if let Some((_, v)) = fields.iter().find(|(k, _)| *k == name) {
                        set_field_value(&mut d, n, v);
                        filled = true;
                    }
                }
            }
        }
        drop(d);
        if filled {
            self.need_frame = true;
        }
    }

    /// Run the verified plugins that apply to this page.
    fn run_plugins(&mut self) {
        let Some(url) = self.doc.as_ref().map(|d| d.borrow().page.url.clone()) else { return };
        let plugins = self.plugins.clone();
        for p in plugins.iter().filter(|p| p.applies_to(&url)) {
            let src = format!("(function () {{\n{}\n}})();\n//# sourceURL=plugin:{}", p.script, p.id);
            self.call_js(move |ctx| {
                eval_classic(&ctx, src, &format!("plugin:{}", p.id))?;
                Ok(())
            });
            if self.js.is_none() {
                return;
            }
        }
    }

    /// Lay out, send a new frame to the UI and request newly needed images.
    fn publish(&mut self) {
        if self.place.worker {
            self.need_frame = false;
            self.last_layout = Some(Instant::now());
            return;
        }
        let Some(doc) = self.doc.clone() else { return };
        if let Some(l) = self.last_layout {
            if self.pending_images > 0 && l.elapsed() < self.settings.render.relayout_interval() {
                return; // throttled; next_wake brings us back
            }
        }
        let mut d = doc.borrow_mut();
        d.viewport = self.viewport;
        d.scroll_y = self.scroll_y;
        let first = d.page.root_box().is_none();
        d.ensure_layout();
        self.last_layout = Some(Instant::now());
        self.need_frame = false;
        let Doc { page, fonts, .. } = &mut *d;
        let Some(list) = page.display_list(fonts) else { return };
        let list = list.clone();
        let list = Arc::new(d.compose(list));
        let Doc { page, fonts, .. } = &mut *d;
        let height = page.content_height;
        fonts.trim_caches();
        if let Some(path) = std::env::var_os("RACCOON_DUMP_DOM") {
            // Debugging aid: the live DOM as scripts left it.
            let _ = std::fs::write(&path, page.doc.serialize(NodeId::ROOT, false));
            if let Some(root) = page.root_box() {
                let mut s = String::new();
                raccoon_engine::layout::dump(root, &page.doc, 0, &mut s);
                let mut p = std::path::PathBuf::from(&path);
                p.set_extension("layout.txt");
                let _ = std::fs::write(p, s);
            }
        }
        self.send(Update::Frame { nav: self.nav, list, height });
        let mut regions: Vec<_> = page.scroll_regions.iter().filter(|r| r.user).copied().collect();
        d.frame_regions(&mut regions);
        if regions != self.last_scrollers {
            self.last_scrollers = regions.clone();
            self.send(Update::Scrollers(regions));
        }
        let nav = NavId { tab: self.tab, nav: self.nav };
        d.judge_media();
        let page = &mut d.page;
        // Covers and hidden pictures change the page once more.
        self.need_frame |= page.needs_layout() || page.needs_paint();
        for u in page.take_image_requests() {
            self.pending_images += 1;
            self.loader.image(nav, u, Some(&page.url));
        }
        if first {
            if let Some(a) = self.anchor.take() {
                if let Some(y) = page.anchor_y(&a) {
                    self.scroll_y = y.max(0.0);
                    self.send(Update::ScrollTo(self.scroll_y));
                }
            }
        }
        let title = page.title().unwrap_or_default();
        if title != self.last_title {
            self.last_title = title.clone();
            self.send(Update::Title(title));
        }
    }

    fn report_stats(&mut self) {
        let frozen = self.is_frozen();
        let state = match (&self.js_state, frozen) {
            (JsState::Running, true) => JsState::Frozen,
            (s, _) => s.clone(),
        };
        let memory = self.js.as_ref().map_or(0, |j| j.rt.memory_usage().malloc_size.max(0) as u64);
        let dom_nodes = self.doc.as_ref().map_or(0, |d| d.borrow().page.doc.nodes.len());
        let stats = JsStats { state, memory, limit: self.settings.js_memory_mb as u64 * 1024 * 1024, dom_nodes };
        let changed = match &self.last_stats {
            None => true,
            Some(old) => {
                old.state != stats.state
                    || old.limit != stats.limit
                    || (self.last_stats_at.elapsed() >= Duration::from_secs(1) && (old.memory != stats.memory || old.dom_nodes != stats.dom_nodes))
            }
        };
        if changed {
            if std::env::var_os("RACCOON_MEM_LOG").is_some() {
                let u = self.js.as_ref().map(|j| j.rt.memory_usage());
                if let Some(u) = u {
                    eprintln!(
                        "raccoon[mem]: js malloc {} KB (used {} KB), objects {} ({} KB), props {} ({} KB), shapes {} ({} KB), strings {} ({} KB), atoms {} ({} KB), functions {} ({} KB, code {} KB, pc2line {} KB), c funcs {}, arrays {} (fast {}, {} elems), binary {} ({} KB), dom nodes {}",
                        u.malloc_size / 1024, u.memory_used_size / 1024, u.obj_count, u.obj_size / 1024, u.prop_count, u.prop_size / 1024,
                        u.shape_count, u.shape_size / 1024, u.str_count, u.str_size / 1024, u.atom_count, u.atom_size / 1024,
                        u.js_func_count, u.js_func_size / 1024, u.js_func_code_size / 1024, u.js_func_pc2line_size / 1024, u.c_func_count,
                        u.array_count, u.fast_array_count, u.fast_array_elements, u.binary_object_count, u.binary_object_size / 1024, dom_nodes
                    );
                }
            }
            self.last_stats = Some(stats.clone());
            self.last_stats_at = Instant::now();
            self.send(Update::Stats(stats));
        }
    }
}

/// Run a classic script: global code, sloppy mode (like `<script>`).
/// A new realm in the same runtime; returns its global object.
fn new_realm<'js>(ctx: &Ctx<'js>) -> rquickjs::Result<Value<'js>> {
    // SAFETY: `ctx` is live and its runtime lock is held by the caller.
    // JS_NewContext returns a context with one reference; its global object
    // comes back as a new reference that `Value::from_raw` owns. Contexts
    // are garbage-collected in QuickJS-ng: the realm's own functions keep
    // it alive, so our reference can be dropped right away.
    unsafe {
        let rt = rquickjs::qjs::JS_GetRuntime(ctx.as_raw().as_ptr());
        let nc = rquickjs::qjs::JS_NewContext(rt);
        if nc.is_null() {
            return Err(rquickjs::Error::Allocation);
        }
        let g = rquickjs::qjs::JS_GetGlobalObject(nc);
        rquickjs::qjs::JS_FreeContext(nc);
        Ok(Value::from_raw(ctx.clone(), g))
    }
}

/// Run a classic script. `name` is what stack traces and error reports
/// show: the script URL, or the page URL for inline scripts.
/// Adds a console message for the developer tools (bounded, so a page
/// logging in a loop cannot grow memory while nobody flushes).
fn push_dev_log(log: &Rc<RefCell<Vec<crate::devtools::ConsoleEntry>>>, e: crate::devtools::ConsoleEntry) {
    let mut l = log.borrow_mut();
    if l.len() >= crate::devtools::MAX_ENTRIES * 2 {
        let n = l.len() - crate::devtools::MAX_ENTRIES;
        l.drain(..n);
    }
    l.push(e);
}

/// Named access on Window: elements with an id become globals.
fn offer_ids(ctx: &Ctx<'_>) {
    if let Ok(f) = hook(ctx, "hookNamedAccess") {
        let _ = f.call::<_, ()>(());
    }
}

fn eval_classic<'js>(ctx: &Ctx<'js>, src: String, name: &str) -> rquickjs::Result<Value<'js>> {
    // Debugging aid: RACCOON_DUMP_SCRIPTS=DIR saves every script run.
    if let Some(dir) = std::env::var_os("RACCOON_DUMP_SCRIPTS") {
        static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let n = N.fetch_add(1, Ordering::Relaxed);
        let _ = std::fs::write(std::path::Path::new(&dir).join(format!("{n:04}.js")), &src);
    }
    // Debugging aid: RACCOON_SCRIPT_PATCH=FILE applies "find<TAB>replace"
    // lines to every script before it runs.
    let src = match std::env::var_os("RACCOON_SCRIPT_PATCH").and_then(|f| std::fs::read_to_string(f).ok()) {
        Some(patch) => {
            let mut src = src;
            for line in patch.lines() {
                if let Some((find, repl)) = line.split_once('\t') {
                    if src.contains(find) {
                        src = src.replacen(find, repl, 1);
                        eprintln!("raccoon[script-patch] applied in {name}: {}", &find[..find.len().min(40)]);
                    }
                }
            }
            src
        }
        None => src,
    };
    offer_ids(ctx);
    let src = std::ffi::CString::new(src)?;
    let name = std::ffi::CString::new(name.replace('\0', "")).unwrap_or_default();
    let len = src.as_bytes().len();
    // SAFETY: `ctx` is a live context; `src` and `name` are NUL-terminated
    // and outlive the call. JS_Eval returns an owned value, which
    // `Value::from_raw` takes over; on an exception the error stays pending
    // in the context, as rquickjs's own eval leaves it.
    unsafe {
        let v = rquickjs::qjs::JS_Eval(ctx.as_raw().as_ptr(), src.as_ptr(), len as _, name.as_ptr(), rquickjs::qjs::JS_EVAL_TYPE_GLOBAL as i32);
        if rquickjs::qjs::JS_IsException(v) {
            return Err(rquickjs::Error::Exception);
        }
        Ok(Value::from_raw(ctx.clone(), v))
    }
}

fn mouse_init<'js>(ctx: &Ctx<'js>, (x, y, button, mods): (f32, f32, u8, Mods), buttons: u8) -> rquickjs::Result<Object<'js>> {
    let o = Object::new(ctx.clone())?;
    o.set("bubbles", true)?;
    o.set("cancelable", true)?;
    o.set("clientX", x)?;
    o.set("clientY", y)?;
    o.set("button", button)?;
    o.set("buttons", buttons)?;
    o.set("ctrlKey", mods.ctrl)?;
    o.set("shiftKey", mods.shift)?;
    o.set("altKey", mods.alt)?;
    o.set("metaKey", mods.meta)?;
    Ok(o)
}

fn max_nodes(s: &Settings) -> usize {
    // DOM nodes live outside the script heap; bound them by the same budget.
    (s.js_memory_mb as usize * 8192).max(200_000)
}

/// What `fetch()` in a page asks for.
/// What a script sends.
fn body_bytes(b: Option<rquickjs::TypedArray<'_, u8>>) -> Option<Vec<u8>> {
    // SAFETY: no JavaScript runs while the native has the slice.
    b.map(|b| unsafe { b.as_bytes() }.unwrap_or_default().to_vec())
}

/// The link that opens a dangerous site all the same; it works only on the
/// page that warns of it.
const OPEN_ANYWAY: &str = "about:open-anyway";

/// `choice`: with the way past it. Not in a frame, whose page could trick
/// the user into clicking there.
fn danger_page(url: &Url, choice: bool) -> String {
    let anyway = if choice { format!(" <a href=\"{OPEN_ANYWAY}\">Open it anyway</a>") } else { String::new() };
    let host = url.host_str().unwrap_or("").replace('&', "&amp;").replace('<', "&lt;");
    format!(
        "<!DOCTYPE html><html><head><title>Dangerous site</title><style>\
         body{{font-family:sans-serif;background:#8c1d18;color:#fff;margin:0}}main{{max-width:600px;margin:90px auto;padding:0 24px}}\
         h1{{font-size:28px}}p{{line-height:1.5}}code{{background:#0004;padding:2px 6px;border-radius:4px;word-break:break-all}}\
         a{{color:#fff}}.b{{display:inline-block;background:#fff;color:#8c1d18;text-decoration:none;border-radius:8px;padding:10px 18px;margin:10px 18px 0 0;font-weight:bold}}\
         </style></head><body><main><h1>This site is dangerous</h1><p><code>{host}</code> is on a list of sites that spread malware, steal passwords or cheat. AdBlock did not open it.</p>\
         <p><a class=b href=\"about:home\">Go to the start page</a>{anyway}</p></main></body></html>"
    )
}

/// A URL as js/prelude.js keeps it.
fn url_parts(u: Url) -> Vec<String> {
    vec![
        u.to_string(),
        format!("{}:", u.scheme()),
        u.username().to_owned(),
        u.password().unwrap_or("").to_owned(),
        u.host_str().unwrap_or("").to_owned(),
        u.port().map(|p| p.to_string()).unwrap_or_default(),
        u.path().to_owned(),
        u.query().filter(|q| !q.is_empty()).map(|q| format!("?{q}")).unwrap_or_default(),
        u.fragment().filter(|f| !f.is_empty()).map(|f| format!("#{f}")).unwrap_or_default(),
        u.origin().ascii_serialization(),
    ]
}

fn script_request(d: &Doc, url: Url, method: String, headers: Vec<Vec<String>>, body: Option<Vec<u8>>, mode: &str, credentials: &str) -> raccoon_net::Request {
    raccoon_net::Request {
        url,
        method: if method.is_empty() { "GET".into() } else { method },
        headers: headers.into_iter().filter(|p| p.len() == 2).map(|mut p| (p.remove(0), p.remove(0))).collect(),
        body,
        dest: if d.worklet { raccoon_net::Dest::Script } else { raccoon_net::Dest::Empty },
        referrer: Some(d.request_referrer()),
        mode: match mode {
            "no-cors" => raccoon_net::Mode::NoCors,
            "same-origin" => raccoon_net::Mode::SameOrigin,
            _ => raccoon_net::Mode::Cors,
        },
        credentials: match credentials {
            "omit" => raccoon_net::Credentials::Omit,
            "include" => raccoon_net::Credentials::Include,
            _ => raccoon_net::Credentials::SameOrigin,
        },
    }
}

/// A message as js/prelude.js takes it.
fn msg_parts<'js>(ctx: &Ctx<'js>, m: frames::Msg) -> rquickjs::Result<(String, Vec<rquickjs::ArrayBuffer<'js>>, Vec<f64>)> {
    let buffers = m.buffers.into_iter().map(|b| rquickjs::ArrayBuffer::new(ctx.clone(), b)).collect::<rquickjs::Result<_>>()?;
    Ok((m.json, buffers, m.ports.into_iter().map(|p| p as f64).collect()))
}

enum FetchBody {
    Text(String),
    Bytes(Vec<u8>),
}

fn is_textual(content_type: &str) -> bool {
    let m = content_type.split(';').next().unwrap_or("").trim().to_ascii_lowercase();
    m.is_empty() || m.starts_with("text/") || m.contains("json") || m.contains("javascript") || m.contains("xml") || m.contains("x-www-form-urlencoded")
}

/// The file a media element plays (its src, or the first playable <source>).
fn media_src(d: &Doc, node: NodeId) -> Option<Url> {
    let e = d.page.doc.element(node)?;
    let limits = &d.media.limits;
    let src = e.attr("src").map(str::to_owned).or_else(|| {
        d.page.doc.node(node).children.iter().filter_map(|&c| d.page.doc.element(c)).filter(|c| c.name == "source").find_map(|c| {
            let ok = c.attr("type").map_or(true, |t| !crate::media::supports(t, limits, false).is_empty());
            if ok { c.attr("src").map(str::to_owned) } else { None }
        })
    })?;
    let url = d.page.base.join(src.trim()).ok()?;
    matches!(url.scheme(), "http" | "https").then_some(url)
}

/// A text field the browser edits natively.
/// The options of a `<select>`: (node, disabled, selected). With no
/// `selected` attribute a drop-down shows its first enabled option.
fn select_options(d: &Doc, sel: NodeId) -> Vec<(NodeId, bool, bool)> {
    let dom = &d.page.doc;
    let mut out: Vec<(NodeId, bool, bool)> = dom
        .descendants(sel)
        .into_iter()
        .filter(|&o| dom.tag_name(o) == Some("option"))
        .map(|o| {
            let e = dom.element(o).unwrap();
            let group_off = dom.node(o).parent.filter(|&p| dom.tag_name(p) == Some("optgroup")).and_then(|p| dom.element(p)).map_or(false, |g| g.attr("disabled").is_some());
            (o, e.attr("disabled").is_some() || group_off, e.attr("selected").is_some())
        })
        .collect();
    // A single select shows (and submits) only the last selected option.
    let multiple = dom.element(sel).map_or(false, |e| e.attr("multiple").is_some());
    if !multiple {
        if let Some(last) = out.iter().rposition(|o| o.2) {
            for (i, o) in out.iter_mut().enumerate() {
                o.2 = i == last;
            }
        } else if let Some(first) = out.iter().position(|o| !o.1) {
            let size = dom.element(sel).and_then(|e| e.attr("size")).and_then(|v| v.trim().parse::<usize>().ok()).unwrap_or(1);
            if size <= 1 {
                out[first].2 = true;
            }
        }
    }
    out
}

fn option_label(dom: &raccoon_engine::dom::Document, o: NodeId) -> String {
    let t = dom.text_content(o).split_whitespace().collect::<Vec<_>>().join(" ");
    if t.is_empty() {
        dom.element(o).and_then(|e| e.attr("label")).unwrap_or("").to_owned()
    } else {
        t
    }
}

/// Word boundaries for Ctrl+Arrow / Ctrl+Backspace.
fn prev_word(v: &[char], i: usize) -> usize {
    let mut j = i;
    while j > 0 && !v[j - 1].is_alphanumeric() {
        j -= 1;
    }
    while j > 0 && v[j - 1].is_alphanumeric() {
        j -= 1;
    }
    j
}

fn next_word(v: &[char], i: usize) -> usize {
    let mut j = i;
    while j < v.len() && !v[j].is_alphanumeric() {
        j += 1;
    }
    while j < v.len() && v[j].is_alphanumeric() {
        j += 1;
    }
    j
}

fn is_editable(d: &Doc, n: NodeId) -> bool {
    let Some(e) = d.page.doc.element(n) else { return false };
    if e.attr("disabled").is_some() || e.attr("readonly").is_some() {
        return false;
    }
    match e.name.as_str() {
        "textarea" => true,
        "input" => matches!(
            e.attr("type").unwrap_or("text").to_ascii_lowercase().as_str(),
            "text" | "password" | "email" | "search" | "url" | "tel" | "number" | ""
        ),
        _ => false,
    }
}

fn field_value(d: &Doc, n: NodeId) -> String {
    if let Some(v) = d.form_values.get(&n) {
        return v.clone();
    }
    match d.page.doc.element(n) {
        Some(e) if e.name == "textarea" => d.page.doc.text_content(n),
        Some(e) => e.attr("value").unwrap_or("").to_owned(),
        None => String::new(),
    }
}

fn set_field_value(d: &mut Doc, n: NodeId, v: &str) {
    d.form_values.insert(n, v.to_owned());
    if d.page.doc.tag_name(n) == Some("textarea") {
        d.page.doc.set_text_content(n, v);
    } else {
        d.page.doc.set_attr(n, "value", v);
    }
    d.changed_text(n);
    d.changed_attr(n, "value");
}

/// Fields worth remembering: not one-time codes, card data or searches.
fn rememberable(e: &raccoon_engine::dom::ElementData) -> bool {
    if e.attr("autocomplete").map_or(false, |a| {
        let a = a.to_ascii_lowercase();
        a == "off" || a.contains("cc-") || a.contains("one-time-code") || a.contains("new-password")
    }) {
        return false;
    }
    let name = e.attr("name").unwrap_or("").to_ascii_lowercase();
    !["q", "query", "search", "s", "otp", "code", "cvc", "cvv", "card", "captcha", "token", "csrf"].iter().any(|k| name == *k || name.contains("card") || name.contains("cvc") || name.contains("csrf") || name.contains("captcha"))
}

/// The time zone reported to pages: UTC with "Ultra" privacy, otherwise
/// the system's.
fn time_zone() -> String {
    if raccoon_net::privacy::level() == raccoon_net::privacy::Level::Ultra {
        return "UTC".into();
    }
    if let Some(tz) = std::env::var("TZ").ok().map(|t| t.trim_start_matches(':').to_owned()).filter(|t| t.contains('/')) {
        return tz;
    }
    if let Ok(t) = std::fs::read_to_string("/etc/timezone") {
        let t = t.trim();
        if !t.is_empty() {
            return t.to_owned();
        }
    }
    if let Ok(p) = std::fs::read_link("/etc/localtime") {
        let p = p.to_string_lossy();
        if let Some(i) = p.find("zoneinfo/") {
            return p[i + 9..].to_owned();
        }
    }
    "UTC".into()
}

/// Where a link or form opens: its `target`, or the page's default.
fn link_target(d: &Doc, e: &raccoon_engine::dom::ElementData) -> String {
    let base = || d.page.doc.elements_by_tag("base").into_iter().find_map(|b| d.page.doc.element(b)?.attr("target").map(str::to_owned));
    e.attr("target").map(str::to_owned).or_else(base).unwrap_or_default().trim().to_owned()
}

fn element_at(d: &Doc, x: f32, y: f32) -> Option<NodeId> {
    let mut n = d.page.hit_test(x, y, d.scroll_y)?;
    loop {
        if d.page.doc.element(n).is_some() {
            return Some(n);
        }
        n = d.page.doc.node(n).parent?;
    }
}

fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() && s.is_char_boundary(i + 1) && s.is_char_boundary(i + 3) {
            if let Ok(v) = u8::from_str_radix(&s[i + 1..i + 3], 16) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn kebab(name: &str) -> String {
    let mut s = String::new();
    for (i, c) in name.chars().enumerate() {
        if c.is_ascii_uppercase() {
            if i > 0 {
                s.push('-');
            }
            s.push(c.to_ascii_lowercase());
        } else {
            s.push(c);
        }
    }
    s
}

fn css_color(c: raccoon_engine::Color) -> String {
    if c.a == 255 {
        format!("rgb({}, {}, {})", c.r, c.g, c.b)
    } else {
        let a = (c.a as f32 / 255.0 * 100.0).round() / 100.0;
        format!("rgba({}, {}, {}, {})", c.r, c.g, c.b, a)
    }
}

/// A length as getComputedStyle reports it (percentages kept as such).
fn css_len(l: raccoon_engine::values::Len) -> String {
    if l.pct == 0.0 {
        format!("{}px", l.px)
    } else if l.px == 0.0 {
        format!("{}%", l.pct)
    } else {
        format!("calc({}% + {}px)", l.pct, l.px)
    }
}

fn computed_value(d: &mut Doc, node: NodeId, prop: &str) -> String {
    d.ensure_layout();
    let Some(s) = d.page.computed_style(node).cloned() else {
        return if prop == "display" { "none".into() } else { String::new() };
    };
    if prop.starts_with("--") {
        return s.custom_value(prop).unwrap_or_default();
    }
    let mut rect = || d.page.element_rect(node);
    match prop {
        "display" => kebab(&format!("{:?}", s.display)),
        "position" => kebab(&format!("{:?}", s.position)),
        "vertical-align" => match s.vertical_align {
            raccoon_engine::style::VerticalAlign::Length(v) => format!("{}px", v as f32 / 64.0),
            v => kebab(&format!("{v:?}")),
        },
        "float" => kebab(&format!("{:?}", s.float)),
        "visibility" => (if s.visibility_hidden { "hidden" } else { "visible" }).into(),
        "opacity" => format!("{}", s.opacity),
        "color" => css_color(s.color),
        "background-color" => css_color(s.background_color),
        "font-size" => format!("{}px", s.font_size),
        "font-weight" => s.font_weight.to_string(),
        "font-style" => (if s.font_italic { "italic" } else { "normal" }).into(),
        "font-family" => s.font_family.join(", "),
        "direction" => (if s.rtl { "rtl" } else { "ltr" }).into(),
        "z-index" => s.z_index.map_or("auto".into(), |z| z.to_string()),
        "overflow" => kebab(&format!("{:?}", s.overflow)),
        "overflow-x" => kebab(&format!("{:?}", s.overflow_x)),
        "overflow-y" => kebab(&format!("{:?}", s.overflow_y)),
        "box-sizing" => (if s.box_sizing_border { "border-box" } else { "content-box" }).into(),
        // The used size of what `width` and `height` set.
        "width" | "height" => match rect() {
            Some(r) if s.display != raccoon_engine::style::Display::Inline => {
                let (own, a, b) = if prop == "width" { (r.w, 1, 3) } else { (r.h, 0, 2) };
                let edges = if s.box_sizing_border {
                    0.0
                } else {
                    // Percentages of padding are of a width not known here.
                    [a, b].iter().map(|&i| s.border_px(i) + s.padding[i].resolve(0.0)).sum()
                };
                format!("{}px", (own - edges).max(0.0))
            }
            _ => "auto".into(),
        },
        "top" | "right" | "bottom" | "left" => {
            let i = ["top", "right", "bottom", "left"].iter().position(|p| *p == prop).unwrap_or(0);
            match s.inset[i] {
                None => "auto".into(),
                Some(l) => css_len(l),
            }
        }
        "margin-top" | "margin-right" | "margin-bottom" | "margin-left" => {
            let i = ["margin-top", "margin-right", "margin-bottom", "margin-left"].iter().position(|p| *p == prop).unwrap_or(0);
            s.margin[i].map_or("0px".into(), css_len)
        }
        "padding-top" | "padding-right" | "padding-bottom" | "padding-left" => {
            let i = ["padding-top", "padding-right", "padding-bottom", "padding-left"].iter().position(|p| *p == prop).unwrap_or(0);
            css_len(s.padding[i])
        }
        "min-width" => css_len(s.min_width),
        "min-height" => css_len(s.min_height),
        "max-width" => s.max_width.map_or("none".into(), css_len),
        "max-height" => s.max_height.map_or("none".into(), css_len),
        "transform" => match (&s.transform_fns, rect()) {
            (Some(f), Some(r)) => {
                let p = raccoon_engine::style::TransformFn::parts(f);
                let (sn, cs) = p.rotate.to_radians().sin_cos();
                let (kx, ky) = (p.skew.0.to_radians().tan(), p.skew.1.to_radians().tan());
                let m = [(cs - sn * ky) * p.scale.0, (sn + cs * ky) * p.scale.0, (cs * kx - sn) * p.scale.1, (sn * kx + cs) * p.scale.1, p.translate.0.resolve(r.w), p.translate.1.resolve(r.h)];
                let n: Vec<String> = m.iter().map(|v| ((v * 1e5).round() / 1e5 + 0.0).to_string()).collect();
                format!("matrix({})", n.join(", "))
            }
            _ => "none".into(),
        },
        "background-image" => {
            let l: Vec<String> = s.background_image.iter().map(|b| match b {
                raccoon_engine::style::BackgroundImage::Url(u) => format!("url(\"{u}\")"),
                _ => "none".into(),
            }).collect();
            if l.is_empty() { "none".into() } else { l.join(", ") }
        }
        "filter" | "clip-path" => "none".into(),
        "pointer-events" => (if s.pointer_events_none { "none" } else { "auto" }).into(),
        p if p.starts_with("animation-") || p.starts_with("transition-") => s.anim.as_deref().unwrap_or(&Default::default()).serialize(p).unwrap_or_default(),
        "line-height" => match s.line_height {
            raccoon_engine::style::LineHeight::Normal => "normal".into(),
            _ => format!("{}px", s.line_height_px(0.0)),
        },
        "letter-spacing" => if s.letter_spacing == 0.0 { "normal".into() } else { format!("{}px", s.letter_spacing) },
        "flex-grow" => s.flex_grow.to_string(),
        "flex-shrink" => s.flex_shrink.to_string(),
        "text-align" => kebab(&format!("{:?}", s.text_align)),
        p if p.starts_with("border-") && !matches!(p, "border-width" | "border-style" | "border-color") => {
            let mut parts = p.splitn(3, '-').skip(1);
            let Some(i) = parts.next().and_then(|side| ["top", "right", "bottom", "left"].iter().position(|x| *x == side)) else { return String::new() };
            match parts.next() {
                Some("width") => format!("{}px", s.border_px(i)),
                Some("style") => kebab(&format!("{:?}", s.border_style[i])),
                Some("color") => css_color(s.border_color[i].unwrap_or(s.color)),
                _ => String::new(),
            }
        }
        "flex-direction" => kebab(&format!("{:?}", s.flex_direction)),
        "order" => s.order.to_string(),
        "row-gap" => css_len(s.row_gap),
        "column-gap" => css_len(s.column_gap),
        // The sides, as few as say it.
        "margin" | "padding" | "border-width" | "border-style" | "border-color" => {
            let part = prop.strip_prefix("border-");
            let v = ["top", "right", "bottom", "left"].map(|side| computed_value(d, node, &part.map_or(format!("{prop}-{side}"), |p| format!("border-{side}-{p}"))));
            match &v {
                [a, b, c, e] if b == e && a == c && a == b => a.clone(),
                [a, b, c, e] if b == e && a == c => format!("{a} {b}"),
                [a, b, c, e] if b == e => format!("{a} {b} {c}"),
                _ => v.join(" "),
            }
        }
        _ => String::new(),
    }
}

// ----------------------------------------------------------------------
// Host functions: the only way scripts reach the page
// ----------------------------------------------------------------------

fn install_host<'js>(ctx: &Ctx<'js>, doc: Rc<RefCell<Doc>>, session: Rc<RefCell<HashMap<String, HashMap<String, String>>>>) -> rquickjs::Result<()> {
    let h = Object::new(ctx.clone())?;
    macro_rules! def {
        ($name:literal, |$d:ident $(, $a:ident : $t:ty)*| -> $ret:ty $body:block) => {{
            let dd = doc.clone();
            h.set($name, Function::new(ctx.clone(), move |$($a: $t),*| -> $ret {
                #[allow(unused_mut, unused_variables)]
                let mut $d = dd.borrow_mut();
                $body
            })?)?;
        }};
    }

    content_frames::install(ctx, &h, &doc)?;
    content_forms::install(ctx, &h, &doc)?;

    // --- tree ---------------------------------------------------------
    def!("nodeType", |d, id: i64| -> i32 {
        match d.valid(id).map(|n| &d.page.doc.node(n).data) {
            Some(NodeData::Element(e)) if e.name == "#fragment" || e.name == "#shadow-root" => 11,
            Some(NodeData::Element(_)) => 1,
            Some(NodeData::Text(_)) => 3,
            Some(NodeData::Comment(_)) => 8,
            Some(NodeData::Document) => 9,
            Some(NodeData::Doctype(_)) => 10,
            None => 0,
        }
    });
    def!("nodeName", |d, id: i64| -> String { d.valid(id).and_then(|n| d.page.doc.tag_name(n)).unwrap_or("").to_owned() });
    def!("isSvg", |d, id: i64| -> bool {
        let mut n = d.valid(id);
        while let Some(x) = n {
            match d.page.doc.tag_name(x) {
                Some("svg") => return true,
                Some("foreignobject") => return false,
                _ => {}
            }
            n = d.page.doc.node(x).parent;
        }
        false
    });
    def!("parent", |d, id: i64| -> i64 { d.valid(id).and_then(|n| d.page.doc.node(n).parent).map_or(-1, |p| p.0 as i64) });
    def!("children", |d, id: i64| -> Vec<u32> {
        d.valid(id).map(|n| d.page.doc.node(n).children.iter().filter(|c| !matches!(d.page.doc.node(**c).data, NodeData::Doctype(_))).map(|c| c.0).collect()).unwrap_or_default()
    });
    def!("sibling", |d, id: i64, dir: i32, elements: bool| -> i64 {
        let Some(n) = d.valid(id) else { return -1 };
        let Some(p) = d.page.doc.node(n).parent else { return -1 };
        let kids = &d.page.doc.node(p).children;
        let Some(i) = kids.iter().position(|&c| c == n) else { return -1 };
        let mut j = i as i64;
        loop {
            j += dir as i64;
            if j < 0 || j as usize >= kids.len() {
                return -1;
            }
            let c = kids[j as usize];
            if !elements || d.page.doc.element(c).is_some() {
                return c.0 as i64;
            }
        }
    });
    def!("connected", |d, id: i64| -> bool {
        let mut n = d.valid(id);
        while let Some(x) = n {
            if x == NodeId::ROOT {
                return true;
            }
            n = d.page.doc.composed_parent(x);
        }
        false
    });
    // --- shadow DOM ------------------------------------------------------
    // Returns the root, or -2 when the host already has a (non-declarative)
    // shadow root.
    def!("attachShadow", |d, host: i64, mode: String| -> i64 {
        let Some(h) = d.valid(host) else { return -1 };
        let doc = &mut d.page.doc;
        let r = if let Some(r) = doc.shadow_root(h) {
            if doc.element(r).and_then(|e| e.attr("declarative")).is_none() {
                return -2;
            }
            // Attaching over a declarative root empties and reuses it.
            for c in std::mem::take(&mut doc.node_mut(r).children) {
                doc.node_mut(c).parent = None;
            }
            doc.remove_attr(r, "declarative");
            r
        } else {
            doc.attach_shadow(h)
        };
        doc.set_attr(r, "mode", if mode == "closed" { "closed" } else { "open" });
        d.page.note_attr(h, "shadow");
        d.styles_changed = true;
        r.0 as i64
    });
    def!("hasShadow", |d| -> bool { !d.page.doc.shadow.is_empty() });
    // Popover API / modal dialogs: put `id` in or out of the top layer.
    def!("setTopLayer", |d, id: i64, modal: bool, open: bool| -> () {
        if let Some(n) = d.valid(id) {
            d.page.set_top_layer(n, modal, open);
            d.styles_changed = true;
        }
    });
    def!("shadowRoot", |d, host: i64| -> i64 { d.valid(host).and_then(|h| d.page.doc.shadow_root(h)).map_or(-1, |r| r.0 as i64) });
    def!("shadowHost", |d, root: i64| -> i64 { d.valid(root).and_then(|r| d.page.doc.shadow_host.get(&r).copied()).map_or(-1, |h| h.0 as i64) });
    def!("shadowMode", |d, root: i64| -> String { d.valid(root).and_then(|r| d.page.doc.element(r)).and_then(|e| e.attr("mode")).unwrap_or("open").to_owned() });
    def!("assignedNodes", |d, slot: i64| -> Vec<u32> { d.valid(slot).map(|s| d.page.doc.assigned_nodes(s).into_iter().map(|n| n.0).collect()).unwrap_or_default() });
    def!("assignedSlot", |d, id: i64| -> i64 { d.valid(id).and_then(|n| d.page.doc.assigned_slot(n)).map_or(-1, |s| s.0 as i64) });
    def!("setShadowAdoptedCss", |d, root: i64, text: String| -> () {
        if let Some(r) = d.valid(root) {
            d.page.doc.set_attr(r, "adopted", &text);
            d.styles_changed = true;
            d.page.dom_changed();
        }
    });
    def!("contains", |d, a: i64, b: i64| -> bool {
        match (d.valid(a), d.valid(b)) {
            (Some(a), Some(b)) => d.page.doc.is_inclusive_ancestor(a, b),
            _ => false,
        }
    });
    def!("comparePosition", |d, a: i64, b: i64| -> i32 {
        let (Some(a), Some(b)) = (d.valid(a), d.valid(b)) else { return 1 };
        if a == b {
            return 0;
        }
        let chain = |mut n: NodeId| {
            let mut v = vec![n];
            while let Some(p) = d.page.doc.node(n).parent {
                v.push(p);
                n = p;
            }
            v.reverse();
            v
        };
        let (ca, cb) = (chain(a), chain(b));
        if ca[0] != cb[0] {
            return 1 | 32;
        }
        let mut i = 0;
        while i < ca.len() && i < cb.len() && ca[i] == cb[i] {
            i += 1;
        }
        if i == ca.len() {
            return 16 | 4; // b is inside a: contained by, following
        }
        if i == cb.len() {
            return 8 | 2; // a is inside b: contains, preceding
        }
        let kids = &d.page.doc.node(ca[i - 1]).children;
        let pa = kids.iter().position(|&c| c == ca[i]);
        let pb = kids.iter().position(|&c| c == cb[i]);
        if pa < pb { 4 } else { 2 }
    });
    def!("documentElement", |d| -> i64 { d.page.doc.html_element().map_or(-1, |n| n.0 as i64) });
    def!("descendantElements", |d, id: i64| -> Vec<u32> {
        // Shadow trees included: connecting a host connects its shadow tree.
        let Some(n) = d.valid(id) else { return Vec::new() };
        let doc = &d.page.doc;
        let mut out = Vec::new();
        let mut stack = vec![n];
        while let Some(x) = stack.pop() {
            if x != n && doc.element(x).map_or(false, |e| !e.name.starts_with('#')) {
                out.push(x.0);
            }
            stack.extend(doc.node(x).children.iter().rev().copied());
            if let Some(r) = doc.shadow_root(x) {
                stack.push(r);
            }
        }
        out
    });

    // --- creation & mutation -------------------------------------------
    def!("createElement", |d, name: String, _svg: bool| -> i64 {
        if !d.can_create() {
            return -1;
        }
        let name = if name.is_empty() { "unknown".to_string() } else { name.to_ascii_lowercase() };
        d.frames.any |= name == "iframe";
        d.page.doc.create(NodeData::Element(raccoon_engine::dom::ElementData::new(name, Vec::new()))).0 as i64
    });
    def!("createText", |d, s: String| -> i64 { if d.can_create() { d.page.doc.create(NodeData::Text(s)).0 as i64 } else { -1 } });
    def!("createComment", |d, s: String| -> i64 { if d.can_create() { d.page.doc.create(NodeData::Comment(s)).0 as i64 } else { -1 } });
    def!("createFragment", |d| -> i64 {
        if !d.can_create() {
            return -1;
        }
        d.page.doc.create(NodeData::Element(raccoon_engine::dom::ElementData::new("#fragment".into(), Vec::new()))).0 as i64
    });
    // Ids of elements in the document not yet seen by named access.
    def!("newIds", |d| -> Vec<String> {
        let d = &mut *d;
        let doc = &d.page.doc;
        let mut out = Vec::new();
        for n in doc.descendants(NodeId::ROOT) {
            if let Some(id) = doc.element(n).and_then(|e| e.id.as_deref()) {
                if !id.is_empty() && !d.named_ids.contains(id) {
                    d.named_ids.insert(id.to_owned());
                    out.push(id.to_owned());
                }
            }
        }
        out
    });
    def!("insert", |d, parent: i64, child: i64, reference: i64| -> bool {
        let (Some(p), Some(c)) = (d.valid(parent), d.valid(child)) else { return false };
        let r = d.valid(reference);
        if r.map_or(false, |r| d.page.doc.node(r).parent != Some(p)) {
            return false;
        }
        let old_parent = d.page.doc.node(c).parent;
        let ok = d.page.doc.insert_before(p, c, r);
        if ok {
            if let Some(op) = old_parent.filter(|&op| op != p) {
                d.changed_children(op, None);
            }
            d.changed_children(p, Some(c));
        }
        ok
    });
    def!("remove", |d, id: i64| -> () {
        if let Some(n) = d.valid(id) {
            if let Some(p) = d.page.doc.node(n).parent {
                d.page.doc.remove(n);
                d.changed_children(p, None);
                if matches!(d.page.doc.tag_name(n), Some("style") | Some("link")) {
                    d.styles_changed = true;
                }
            }
        }
    });
    def!("clone", |d, id: i64, deep: bool| -> i64 {
        match d.valid(id) {
            Some(n) if d.can_create() => d.page.doc.clone_node(n, deep).0 as i64,
            _ => -1,
        }
    });
    def!("text", |d, id: i64| -> String {
        match d.valid(id).map(|n| (n, &d.page.doc.node(n).data)) {
            Some((_, NodeData::Text(t))) | Some((_, NodeData::Comment(t))) => t.clone(),
            Some((n, NodeData::Element(_))) => d.page.doc.text_content(n),
            _ => String::new(),
        }
    });
    def!("setText", |d, id: i64, s: String| -> () {
        let Some(n) = d.valid(id) else { return };
        if matches!(d.page.doc.node(n).data, NodeData::Element(_)) {
            d.page.doc.set_text_content(n, &s);
        } else if let NodeData::Text(t) | NodeData::Comment(t) = &mut d.page.doc.node_mut(n).data {
            *t = s;
        } else {
            return;
        }
        d.changed_text(n);
    });
    def!("attrs", |d, id: i64| -> Vec<Vec<String>> {
        d.valid(id).and_then(|n| d.page.doc.element(n)).map(|e| e.attrs.iter().map(|a| vec![a.name.clone(), a.value.clone()]).collect()).unwrap_or_default()
    });
    def!("getAttr", |d, id: i64, name: String| -> NullOr<String> {
        NullOr(d.valid(id).and_then(|n| d.page.doc.element(n)).and_then(|e| e.attr(&name)).map(str::to_owned))
    });
    def!("setAttr", |d, id: i64, name: String, value: String| -> () {
        if let Some(n) = d.valid(id) {
            if name.is_empty() || name.len() > 256 {
                return;
            }
            d.page.doc.set_attr(n, &name, &value);
            if name == "style" {
                d.judge_style(n);
            }
            d.changed_attr(n, &name);
            if d.page.doc.tag_name(n) == Some("link") {
                d.styles_changed = true;
            }
        }
    });
    def!("setStates", |d, id: i64, states: Vec<String>| -> () {
        if let Some(n) = d.valid(id) {
            if let NodeData::Element(e) = &mut d.page.doc.node_mut(n).data {
                e.states = if states.is_empty() { None } else { Some(Box::new(states)) };
            }
            d.changed_attr(n, "state");
        }
    });
    def!("removeAttr", |d, id: i64, name: String| -> () {
        if let Some(n) = d.valid(id) {
            d.page.doc.remove_attr(n, &name);
            d.changed_attr(n, &name);
        }
    });
    def!("html", |d, id: i64, outer: bool| -> String { d.valid(id).map(|n| d.page.doc.serialize(n, outer)).unwrap_or_default() });
    def!("setHTML", |d, id: i64, html: String| -> () {
        let Some(n) = d.valid(id) else { return };
        if !d.can_create() {
            return;
        }
        d.frames.any |= html.contains("<iframe");
        let context = d.page.doc.tag_name(n).unwrap_or("div").to_owned();
        let (frag, root) = raccoon_engine::html::parse_fragment(&context, &html);
        for c in d.page.doc.node(n).children.clone() {
            d.page.doc.remove(c);
        }
        for c in frag.node(root).children.clone() {
            let imported = d.page.doc.import(&frag, c);
            d.page.doc.append(n, imported);
        }
        d.judge_styles(n);
        d.changed_children(n, None);
    });
    def!("parseDocument", |d, html: String| -> i64 {
        // A separate document for DOMParser/createHTMLDocument: parsed on
        // its own and imported under a detached root.
        if !d.can_create() {
            return -1;
        }
        d.frames.any |= html.contains("<iframe");
        let parsed = raccoon_engine::html::parse(&html);
        let root = d.page.doc.create(NodeData::Element(raccoon_engine::dom::ElementData::new("#fragment".into(), Vec::new())));
        for c in parsed.node(NodeId::ROOT).children.clone() {
            if matches!(parsed.node(c).data, NodeData::Doctype(_)) {
                continue;
            }
            let imported = d.page.doc.import(&parsed, c);
            d.page.doc.append(root, imported);
        }
        root.0 as i64
    });
    def!("documentWrite", |d, html: String| -> () {
        // Insert after the running script (or at the end of <body>).
        let anchor = d.current_script;
        let (parent, reference) = match anchor.and_then(|s| d.page.doc.node(s).parent.map(|p| (p, s))) {
            Some((p, s)) => {
                let kids = &d.page.doc.node(p).children;
                let next = kids.iter().position(|&c| c == s).and_then(|i| kids.get(i + 1)).copied();
                (p, next)
            }
            None => match d.page.doc.find_element("body") {
                Some(b) => (b, None),
                None => return,
            },
        };
        if d.ready_state == "complete" || !d.can_create() {
            return;
        }
        d.frames.any |= html.contains("<iframe");
        let ctxname = d.page.doc.tag_name(parent).unwrap_or("body").to_owned();
        let (frag, root) = raccoon_engine::html::parse_fragment(&ctxname, &html);
        for c in frag.node(root).children.clone() {
            let imported = d.page.doc.import(&frag, c);
            d.page.doc.insert_before(parent, imported, reference);
        }
        d.changed_children(parent, None);
        d.styles_changed = true;
    });

    // --- queries -------------------------------------------------------
    def!("query", |d, root: i64, sel: String, first: bool| -> NullOr<Vec<u32>> {
        let Some(r) = d.valid(root) else { return NullOr(Some(Vec::new())) };
        let Some(q) = SelectorQuery::parse(&sel) else { return NullOr(None) };
        NullOr(Some(q.query(&d.page.doc, &d.page.state, r, first).into_iter().map(|n| n.0).collect()))
    });
    def!("matches", |d, id: i64, sel: String| -> NullOr<bool> {
        let Some(n) = d.valid(id) else { return NullOr(Some(false)) };
        let Some(q) = SelectorQuery::parse(&sel) else { return NullOr(None) };
        NullOr(Some(q.matches(&d.page.doc, &d.page.state, n)))
    });
    def!("byId", |d, id: String| -> i64 {
        let doc = &d.page.doc;
        let mut stack = vec![NodeId::ROOT];
        while let Some(n) = stack.pop() {
            if doc.element(n).map_or(false, |e| e.id.as_deref() == Some(id.as_str())) {
                return n.0 as i64;
            }
            stack.extend(doc.node(n).children.iter().rev());
        }
        -1
    });
    def!("rect", |d, id: i64| -> Vec<f64> {
        let Some(n) = d.valid(id) else { return vec![0.0; 4] };
        d.ensure_layout();
        let sy = d.scroll_y;
        match d.page.element_rect_page(n, sy) {
            Some(r) => vec![r.x as f64, r.y as f64, r.w as f64, r.h as f64],
            None => d.page.veiled_rect(n).map_or(vec![0.0; 4], |r| vec![r.x as f64, r.y as f64, r.w as f64, r.h as f64]),
        }
    });
    def!("elementAt", |d, x: f64, y: f64| -> i64 {
        d.ensure_layout();
        element_at(&d, x as f32, y as f32).map_or(-1, |n| n.0 as i64)
    });
    // element.animate(): the numbers are [duration, delay, iterations] in ms.
    def!("animStart", |d, id: i64, pseudo: u8, frames: String, n: Vec<f64>, easing: String, direction: String, fill: String| -> u32 {
        match d.valid(id) {
            Some(node) if n.len() == 3 => {
                let t = raccoon_engine::anim::script_timing(n[0] as f32, n[1] as f32, n[2] as f32, &easing, &direction, &fill);
                d.page.start_animation(node, pseudo, &frames, t)
            }
            _ => 0,
        }
    });
    def!("animControl", |d, id: u32, op: String, value: f64| -> () { d.page.control_animation(id, &op, value as f32) });
    def!("animTime", |d, id: u32| -> f64 { d.page.animation_time(id).map_or(-1.0, |t| t as f64) });
    def!("computed", |d, id: i64, prop: String| -> String {
        match d.valid(id) {
            Some(n) => computed_value(&mut d, n, &prop),
            None => String::new(),
        }
    });
    // An <img> outside the document still loads its source (preloading
    // with `new Image()`); the load/error event follows.
    def!("loadDetachedImage", |d, id: i64| -> bool {
        let Some(n) = d.valid(id) else { return false };
        let Some(url) = d.page.img_url(n) else { return false };
        if !matches!(url.scheme(), "http" | "https" | "data" | "blob" | "file") {
            return false;
        }
        let first = d.page.mark_image_requested(&url);
        let waiting = d.detached_images.entry(url.to_string()).or_default();
        if !waiting.contains(&n) {
            waiting.push(n);
        }
        if first {
            let referrer = d.page.url.clone();
            d.loader.image(d.nav_id(), url, Some(&referrer));
        }
        true
    });
    def!("imageState", |d, id: i64| -> i32 {
        use raccoon_engine::page::ImageState;
        match d.valid(id).map(|n| d.page.image_state(n)) {
            Some(ImageState::Pending) => 1,
            Some(ImageState::Loaded) => 2,
            Some(ImageState::Failed) => 3,
            _ => 0,
        }
    });
    // 1 loaded, 0 failed, -1 not yet.
    def!("sheetState", |d, url: String| -> i32 {
        match d.page.sheet_state(&url) {
            Some(true) => 1,
            Some(false) => 0,
            None => -1,
        }
    });
    def!("imageSize", |d, id: i64| -> Vec<f64> {
        d.valid(id).and_then(|n| d.page.natural_image_size(n)).map_or(vec![0.0, 0.0], |(w, h)| vec![w as f64, h as f64])
    });
    def!("formValue", |d, id: i64| -> NullOr<String> { NullOr(d.valid(id).and_then(|n| d.form_values.get(&n).cloned())) });
    def!("setFormValue", |d, id: i64, v: String| -> () {
        if let Some(n) = d.valid(id) {
            d.form_values.insert(n, v.clone());
            if d.page.doc.tag_name(n) == Some("input") {
                d.page.doc.set_attr(n, "value", &v);
                d.changed_attr(n, "value");
            } else if d.page.doc.tag_name(n) == Some("textarea") {
                d.page.doc.set_text_content(n, &v);
                d.changed_text(n);
            }
            // Setting the value puts the caret at the end.
            d.sel.remove(&n);
            d.sync_edit();
        }
    });
    def!("quirks", |d| -> bool { d.page.doc.quirks() });
    def!("pageSelection", |d| -> String {
        // Text fields: their own selection.
        if let Some(n) = d.focus {
            let (a, f) = d.field_sel(n);
            return field_value(&d, n).chars().skip(a.min(f)).take(a.max(f) - a.min(f)).collect();
        }
        d.page.selection_text()
    });
    def!("clearSelection", |d| -> () {
        d.page.set_selection(None);
    });
    // The page selection as DOM points: [anchor id, offset, focus id,
    // offset] (char offsets), or [] when nothing is selected.
    def!("domSelection", |d| -> Vec<i64> {
        d.ensure_layout();
        match d.page.dom_selection() {
            Some((a, ao, f, fo)) => vec![a.0 as i64, ao as i64, f.0 as i64, fo as i64],
            None => Vec::new(),
        }
    });
    def!("selectDom", |d, a: i64, ao: i64, f: i64, fo: i64| -> () {
        let (Some(a), Some(f)) = (d.valid(a), d.valid(f)) else { return };
        d.ensure_layout();
        d.page.select_dom((a, ao.max(0) as usize), (f, fo.max(0) as usize));
    });
    // Client rects of a range: flat [x, y, w, h, ...] in page coordinates.
    def!("rangeRects", |d, a: i64, ao: i64, f: i64, fo: i64| -> Vec<f64> {
        let (Some(a), Some(f)) = (d.valid(a), d.valid(f)) else { return Vec::new() };
        d.ensure_layout();
        d.page.dom_range_rects((a, ao.max(0) as usize), (f, fo.max(0) as usize)).iter().flat_map(|r| [r.x as f64, r.y as f64, r.w as f64, r.h as f64]).collect()
    });
    def!("selectAll", |d| -> () {
        d.page.select_all();
    });
    // Text field selection: [start, end, backward].
    def!("fieldSel", |d, id: i64| -> Vec<i64> {
        let Some(n) = d.valid(id) else { return vec![0, 0, 0] };
        let (a, f) = d.field_sel(n);
        vec![a.min(f) as i64, a.max(f) as i64, (f < a) as i64]
    });
    def!("setFieldSel", |d, id: i64, start: i64, end: i64, backward: bool| -> () {
        let Some(n) = d.valid(id) else { return };
        let len = field_value(&d, n).chars().count() as i64;
        let s = start.clamp(0, len) as usize;
        let e = end.clamp(0, len).max(s as i64) as usize;
        let (a, f) = if backward { (e, s) } else { (s, e) };
        d.set_field_sel(n, a, f);
    });
    def!("submitForm", |d, id: i64, by: i64| -> () {
        if let Some(f) = d.valid(id) {
            let by = if by < 0 { None } else { d.valid(by) };
            d.submits.push((f, by));
        }
    });
    def!("formChecked", |d, id: i64| -> NullOr<bool> { NullOr(d.valid(id).and_then(|n| d.form_checked.get(&n).copied())) });
    def!("setFormChecked", |d, id: i64, v: bool| -> () {
        if let Some(n) = d.valid(id) {
            d.form_checked.insert(n, v);
            if v {
                d.page.doc.set_attr(n, "checked", "");
            } else {
                d.page.doc.remove_attr(n, "checked");
            }
            d.changed_attr(n, "checked");
        }
    });

    // --- document & window state ----------------------------------------
    def!("url", |d| -> String { d.page.url.to_string() });
    def!("baseUrl", |d| -> String { d.page.base.to_string() });
    def!("referrer", |d| -> String { d.referrer.as_ref().map(|u| u.to_string()).unwrap_or_default() });
    def!("readyState", |d| -> String { d.ready_state.to_owned() });
    def!("hidden", |d| -> bool { !d.visible });
    def!("currentScript", |d| -> i64 { d.current_script.map_or(-1, |n| n.0 as i64) });
    def!("titleChanged", |d| -> () {
        let t = d.page.title().unwrap_or_default();
        d.out.push(Update::Title(t));
    });
    def!("viewport", |d| -> Vec<f64> { vec![d.viewport.0 as f64, d.viewport.1 as f64] });
    def!("scroll", |d| -> Vec<f64> { vec![0.0, d.scroll_y as f64] });
    // Element scrolling: [scrollLeft, scrollTop, scrollWidth, scrollHeight,
    // clientWidth, clientHeight]. Without overflow the scrollable size is
    // the client size; 0 if the element has no box.
    def!("scrollInfo", |d, id: i64| -> Vec<f64> {
        let Some(n) = d.valid(id) else { return vec![0.0; 6] };
        d.ensure_layout();
        let (x, y) = d.page.scroll_offset(n);
        match d.page.scroll_regions.iter().find(|r| r.node == n) {
            Some(r) => vec![x as f64, y as f64, (r.rect.w + r.max_x) as f64, (r.rect.h + r.max_y) as f64, r.rect.w as f64, r.rect.h as f64],
            None => {
                let (w, h) = d.page.client_size(n).or_else(|| d.page.veiled_rect(n).map(|r| (r.w, r.h))).map_or((0.0, 0.0), |s| (s.0 as f64, s.1 as f64));
                vec![x as f64, y as f64, w, h, w, h]
            }
        }
    });
    def!("scrollElementTo", |d, id: i64, x: f64, y: f64| -> () {
        let Some(n) = d.valid(id) else { return };
        d.ensure_layout();
        let (cx, cy) = d.page.scroll_offset(n);
        let x = if x.is_finite() { x as f32 } else { cx };
        let y = if y.is_finite() { y as f32 } else { cy };
        if d.page.scroll_element_to(n, x, y).is_some() && !d.scrolled.contains(&n) {
            d.scrolled.push(n);
        }
    });
    // Scroll every scroll container around the element, then the page, so
    // that the element's top is in view.
    def!("scrollIntoView", |d, id: i64| -> () {
        let Some(n) = d.valid(id) else { return };
        d.ensure_layout();
        let mut anc = Vec::new();
        let mut p = d.page.doc.node(n).parent;
        while let Some(a) = p {
            anc.push(a);
            p = d.page.doc.node(a).parent;
        }
        for a in anc {
            let Some(r) = d.page.scroll_regions.iter().find(|r| r.node == a).copied() else { continue };
            let Some(er) = d.page.element_rect(n) else { break };
            let ny = r.y + (er.y - r.rect.y);
            if d.page.scroll_element_to(a, r.x, ny).is_some() && !d.scrolled.contains(&a) {
                d.scrolled.push(a);
            }
        }
        if let Some(er) = d.page.element_rect(n) {
            let max = (d.page.content_height - d.viewport.1).max(0.0);
            let y = er.y.clamp(0.0, max);
            d.scroll_y = y;
            d.out.push(Update::ScrollTo(y));
        }
    });
    // Fullscreen API: show the element fullscreen (id < 0: leave).
    def!("setFullscreen", |d, id: i64| -> bool {
        let n = if id < 0 { None } else { d.valid(id) };
        if id >= 0 && n.is_none() {
            return false;
        }
        let was = d.page.state.fullscreen.is_some();
        d.page.set_fullscreen(n);
        if was != n.is_some() {
            d.out.push(Update::Fullscreen(n.is_some()));
            if n.is_some() {
                d.used(Feature::Fullscreen);
            }
        }
        true
    });
    def!("docHeight", |d| -> f64 {
        d.ensure_layout();
        d.page.content_height as f64
    });
    def!("scrollTo", |d, y: f64| -> () {
        let max = (d.page.content_height - d.viewport.1).max(0.0);
        let y = (y as f32).clamp(0.0, max);
        d.scroll_y = y;
        d.out.push(Update::ScrollTo(y));
    });
    def!("randomBytes", |_d, n: u32| -> Vec<u8> {
        let mut b = vec![0u8; n.min(65536) as usize];
        let _ = getrandom::getrandom(&mut b);
        b
    });
    {
        let d = doc.borrow();
        let (inbox, nav) = (std::sync::Mutex::new(d.inbox.clone()), d.nav);
        crate::crypto::install(ctx, &h, Arc::new(move |id, result| {
            let _ = inbox.lock().unwrap_or_else(|e| e.into_inner()).send(Cmd::Crypto { nav, id, result });
        }))?;
    }
    crate::audio::install(ctx, &h, doc.borrow().audio.clone())?;
    // A MediaElementAudioSourceNode, and the player whose sound it gets.
    def!("audioMedia", |d, ctx: u32| -> u32 {
        let node = d.audio.borrow_mut().media_node(ctx);
        node.map_or(0, |n| n.0)
    });
    def!("mediaTap", |d, id: u32, ctx: u32, node: u32| -> () {
        let tap = d.audio.borrow().media_tap(ctx, node);
        if let Some(p) = d.media.get(id) {
            p.shared.lock().tap = tap;
        }
    });
    def!("timeZone", |_d| -> String { time_zone() });

    // --- media (js/media.js) ------------------------------------------
    def!("mediaScript", |_d| -> String { MEDIA_JS.to_owned() });
    // A fresh JS realm (its own Object, Function, ...) for an about:blank
    // iframe's window; the prelude fills in the browser parts.
    h.set("newRealm", Function::new(ctx.clone(), |ctx: Ctx<'js>| -> rquickjs::Result<Value<'js>> { new_realm(&ctx) })?)?;
    def!("mediaSupports", |d, ty: String, mse: bool| -> String {
        let r = crate::media::supports(&ty, &d.media.limits, mse);
        mlog!("supports {ty:?} (mse {mse}) -> {r:?}");
        r.to_owned()
    });
    // `cors`: 0 any server, 1 only ones that allow it, 2 with cookies.
    def!("mediaCreate", |d, node: i64, url: String, cors: u32| -> i64 {
        let Some(n) = d.valid(node) else { return 0 };
        if d.media.players.len() >= 16 {
            return 0;
        }
        let visible = d.visible;
        mlog!("create player for node {node} {url:?}");
        if url.is_empty() {
            return d.media.create(n, None, visible) as i64;
        }
        let Ok(u) = d.page.base.join(&url) else { return 0 };
        if !matches!(u.scheme(), "http" | "https") {
            return 0;
        }
        let referrer = Some(d.page.url.clone());
        d.media.create_cors(n, Some((u, referrer)), visible, cors) as i64
    });
    def!("mediaDestroy", |d, id: u32| -> () {
        mlog!("player {id}: destroyed");
        d.media.destroy(id)
    });
    def!("mediaCaptions", |d, node: i64, text: String| -> () {
        let Some(n) = d.valid(node) else { return };
        let text: String = text.chars().take(2000).collect();
        d.page.set_captions(n, &text);
    });
    def!("mediaAddSource", |d, id: u32, ty: String| -> i64 {
        let Some(p) = d.media.get(id) else { return -1 };
        if p.sources.len() >= 4 {
            return -1;
        }
        let t = ty.trim().to_ascii_lowercase();
        mlog!("player {id}: addSourceBuffer {ty:?}");
        // A video type whose codecs include an audio codec carries both.
        let has_audio = ["mp4a", "opus", "vorbis", "mp3", "flac", "ac-3", "ec-3"].iter().any(|c| t.contains(c));
        let feed = if t.starts_with("video/") && has_audio {
            crate::media::Feed::Muxed
        } else if t.starts_with("video/") {
            crate::media::Feed::Video
        } else if t.starts_with("audio/") {
            crate::media::Feed::Audio
        } else {
            crate::media::Feed::Both
        };
        p.add_source(feed) as i64
    });
    def!("mediaAppend", |d, id: u32, idx: u32, data: rquickjs::TypedArray<'js, u8>| -> String {
        let Some(p) = d.media.get(id) else { return "no player".into() };
        // SAFETY: no JavaScript runs while `bytes` is borrowed: `append`
        // only copies into the demuxer, and the log line reads lengths.
        let Some(bytes) = (unsafe { data.as_bytes() }) else { return "detached buffer".into() };
        let r = p.append(idx as usize, bytes);
        mlog!("player {id}: append {} bytes to {idx} -> {r:?}; buffered {:?}", bytes.len(), p.source_buffered(idx as usize));
        match r {
            Ok(()) => String::new(),
            Err(e) => e,
        }
    });
    def!("mediaAbort", |d, id: u32, idx: u32| -> () {
        if let Some(p) = d.media.get(id) {
            p.abort(idx as usize);
        }
    });
    def!("mediaRemove", |d, id: u32, idx: u32, start: f64, end: f64| -> () {
        if let Some(p) = d.media.get(id) {
            p.remove(idx as usize, start, end);
        }
    });
    def!("mediaOffset", |d, id: u32, idx: u32, off: f64| -> () {
        if let Some(p) = d.media.get(id) {
            p.set_offset(idx as usize, off);
        }
    });
    def!("mediaBuffered", |d, id: u32, idx: i32| -> Vec<f64> {
        let Some(p) = d.media.get(id) else { return Vec::new() };
        let r = if idx < 0 { p.shared.lock().buffered() } else { p.source_buffered(idx as usize) };
        r.into_iter().flat_map(|(a, b)| [a, b]).collect()
    });
    def!("mediaEos", |d, id: u32| -> () {
        mlog!("player {id}: endOfStream");
        if let Some(p) = d.media.get(id) {
            p.end_of_stream();
        }
    });
    def!("mediaDuration", |d, id: u32| -> f64 { d.media.get(id).map_or(f64::NAN, |p| p.shared.lock().duration) });
    def!("mediaSetDuration", |d, id: u32, v: f64| -> () {
        if let Some(p) = d.media.get(id) {
            p.set_duration(v);
        }
    });
    def!("mediaPlay", |d, id: u32| -> () {
        mlog!("player {id}: play");
        if d.hold_media(id) {
            return;
        }
        if let Some(p) = d.media.get(id) {
            p.play();
        }
    });
    def!("mediaPause", |d, id: u32| -> () {
        d.release_media(id);
        if let Some(p) = d.media.get(id) {
            p.pause();
        }
    });
    def!("mediaSeek", |d, id: u32, t: f64| -> () {
        mlog!("player {id}: seek {t}");
        if let Some(p) = d.media.get(id) {
            p.seek(t);
        }
    });
    def!("mediaTime", |d, id: u32| -> f64 { d.media.get(id).map_or(0.0, |p| p.time()) });
    def!("mediaVolume", |d, id: u32, v: f64, muted: bool| -> () {
        if let Some(p) = d.media.get(id) {
            p.set_volume(v as f32, muted);
        }
    });
    def!("mediaRate", |d, id: u32, r: f64| -> () {
        if let Some(p) = d.media.get(id) {
            p.set_rate(r);
        }
    });
    def!("mediaLoop", |d, id: u32, l: bool| -> () {
        if let Some(p) = d.media.get(id) {
            p.looping = l;
        }
    });
    def!("mediaStats", |d, id: u32| -> Vec<f64> {
        let (a, b) = d.media.get(id).map_or((0, 0), |p| p.stats());
        vec![a as f64, b as f64]
    });
    def!("mediaError", |d, id: u32| -> String {
        d.media.get(id).and_then(|p| p.last_error.clone()).map(|(c, m)| format!("{c}:{m}")).unwrap_or_else(|| "3:".into())
    });
    def!("setFocus", |d, id: i64| -> () {
        // :focus follows any focused element; typing goes to text fields.
        let any = if id < 0 { None } else { d.valid(id) };
        let visible = d.keyboard_input || any.map_or(false, |n| is_editable(&d, n));
        d.page.set_focus_state(any, visible);
        let n = any.filter(|&n| is_editable(&d, n));
        if d.focus != n {
            d.focus = n;
            d.sync_edit();
            d.out.push(Update::Editing(n.is_some()));
        }
    });
    def!("now", |d| -> f64 {
        // Coarse timers make timing side channels and fingerprinting harder.
        let res = raccoon_net::privacy::fingerprint().timer_resolution_ms;
        let ms = d.started.elapsed().as_secs_f64() * 1000.0;
        (ms / res).floor() * res
    });
    def!("cookie", |d| -> String { d.used(Feature::Cookies); if d.opaque() { String::new() } else { raccoon_net::script_cookies(&d.page.url) } });
    def!("setCookie", |d, c: String| -> () {
        d.used(Feature::Cookies);
        if !d.opaque() {
            raccoon_net::set_script_cookie(&d.page.url, &c)
        }
    });
    def!("navigate", |d, url: String, replace: bool| -> () {
        if let Ok(u) = d.page.base.join(&url) {
            if u.scheme() == "javascript" {
                return;
            }
            let referrer = Some(d.page.url.clone());
            // Same document, different fragment: no reload.
            let mut a = u.clone();
            a.set_fragment(None);
            let mut b = d.page.url.clone();
            b.set_fragment(None);
            if a == b && u.fragment().is_some() {
                d.out.push(Update::PushUrl { url: u.clone(), state: None, replace });
                if let Some(y) = u.fragment().and_then(|f| d.page.anchor_y(f)) {
                    d.out.push(Update::ScrollTo(y.max(0.0)));
                }
                d.page.url = u;
                return;
            }
            d.out.push(Update::Navigate { url: u, replace, new_tab: false, referrer, post: None });
        }
    });
    {
        let dd = doc.clone();
        h.set(
            "setUrl",
            Function::new(ctx.clone(), move |url: String, state: Option<String>, replace: bool| {
                let mut d = dd.borrow_mut();
                if let Ok(u) = d.page.base.join(&url) {
                    // pushState may not change the origin.
                    if u.origin() == d.page.url.origin() {
                        d.page.url = u.clone();
                        d.out.push(Update::PushUrl { url: u, state, replace });
                    }
                }
            })?,
        )?;
    }
    def!("historyGo", |d, n: i32| -> () { d.out.push(Update::HistoryGo(n)) });
    def!("userAgent", |_d| -> String { raccoon_net::user_agent().to_owned() });
    def!("platform", |_d| -> String { raccoon_net::privacy::fingerprint().platform.to_owned() });
    def!("touch", |_d| -> bool { cfg!(target_os = "android") && raccoon_net::privacy::level() < raccoon_net::privacy::Level::Ultra });
    def!("dpr", |_d| -> f64 { raccoon_net::privacy::fingerprint().device_pixel_ratio.unwrap_or(1.0) as f64 });
    // What the page may learn about the machine, per the privacy level:
    // [oscpu, screen w, screen h (0 = real window), cores, memory GiB, languages, level,
    // engine family, client hint brands, client hint platform, mobile].
    def!("fingerprint", |_d| -> Vec<String> {
        let f = raccoon_net::privacy::fingerprint();
        let (w, h) = f.screen.unwrap_or((0, 0));
        vec![
            f.oscpu.to_owned(),
            w.to_string(),
            h.to_string(),
            f.hardware_concurrency.to_string(),
            f.device_memory.to_string(),
            f.languages.join(","),
            raccoon_net::privacy::level().key().to_owned(),
            match f.family {
                raccoon_net::privacy::Family::Gecko => "gecko",
                raccoon_net::privacy::Family::Chromium => "chromium",
                raccoon_net::privacy::Family::WebKit => "webkit",
            }
            .to_owned(),
            raccoon_net::privacy::brands().into_iter().map(|(n, v)| format!("{n}/{v}")).collect::<Vec<_>>().join(","),
            f.ch_platform.to_owned(),
            (if f.mobile { "1" } else { "" }).to_owned(),
        ]
    });
    def!("random", |_d| -> f64 {
        let mut b = [0u8; 8];
        let _ = getrandom::getrandom(&mut b);
        (u64::from_le_bytes(b) >> 11) as f64 / (1u64 << 53) as f64
    });
    def!("log", |d, level: i32, msg: String| -> () {
        let lvl = match level {
            2 => crate::devtools::ConsoleLevel::Error,
            1 => crate::devtools::ConsoleLevel::Warn,
            _ => crate::devtools::ConsoleLevel::Log,
        };
        push_dev_log(&d.dev_log, crate::devtools::ConsoleEntry::new(lvl, msg.as_str()));
        if js_log_enabled() {
            let tag = match level {
                2 => "error",
                1 => "warn",
                _ => "log",
            };
            let msg: String = msg.chars().take(2000).collect();
            eprintln!("raccoon[js tab {}]: {tag}: {msg}", d.tab);
        }
    });
    def!("cssSupports", |_d, cond: String| -> bool { raccoon_engine::cssom::supports(&cond) });
    // The names there are: longhands, shorthands, those with a prefix, and
    // those that may have one.
    def!("cssNames", |_d| -> Vec<String> {
        use raccoon_engine::cssom::*;
        fn all(l: impl Iterator<Item = &'static str>) -> String {
            l.collect::<Vec<_>>().join(" ")
        }
        vec![all(longhands()), all(shorthands()), all(prefixed()), all(aliases())]
    });
    def!("cssValid", |_d, name: String, value: String| -> bool { raccoon_engine::cssom::is_valid(&name, &value) });
    def!("cssExpand", |_d, name: String, value: String| -> Vec<String> { raccoon_engine::cssom::expand(&name, &value).into_iter().flat_map(|(n, v)| [n, v]).collect() });
    def!("mediaMatches", |d, q: String| -> bool {
        let cv = raccoon_engine::css::parse_component_values(&q);
        let list = raccoon_engine::css::parse_media_query_list(&cv);
        let dark = raccoon_engine::css::prefers_dark_for(&d.page.url);
        list.matches(&raccoon_engine::css::MediaEnv { width: d.viewport.0, height: d.viewport.1, touch: cfg!(target_os = "android"), dark, print: false })
    });
    def!("urlParse", |d, url: String, base: Option<String>| -> NullOr<Vec<String>> {
        let _ = &d;
        let parsed = match base {
            Some(b) => Url::parse(&b).ok().and_then(|b| b.join(&url).ok()),
            None => Url::parse(&url).ok(),
        };
        NullOr(parsed.map(url_parts))
    });
    def!("urlSet", |_d, href: String, part: String, value: String| -> Vec<String> {
        use url::quirks as q;
        let Ok(mut u) = Url::parse(&href) else { return Vec::new() };
        // What cannot be set stays as it is.
        let _ = match part.as_str() {
            "protocol" => q::set_protocol(&mut u, &value),
            "username" => q::set_username(&mut u, &value),
            "password" => q::set_password(&mut u, &value),
            "host" => q::set_host(&mut u, &value),
            "hostname" => q::set_hostname(&mut u, &value),
            "port" => q::set_port(&mut u, &value),
            "pathname" => Ok(q::set_pathname(&mut u, &value)),
            "search" => Ok(q::set_search(&mut u, &value)),
            _ => Ok(q::set_hash(&mut u, &value)),
        };
        url_parts(u)
    });

    // --- timers & frames -------------------------------------------------
    def!("timerSet", |d, ms: f64, repeat: bool| -> u32 {
        let id = d.next_id;
        d.next_id = d.next_id.wrapping_add(1).max(1);
        let ms = if ms.is_finite() { ms.clamp(0.0, 2_147_483_647.0) } else { 0.0 };
        let dur = Duration::from_micros((ms * 1000.0) as u64);
        let dur = if repeat { dur.max(Duration::from_millis(4)) } else { dur };
        if d.timers.len() < 100_000 {
            d.timers.insert(id, Timer { due: Instant::now() + dur, interval: repeat.then_some(dur) });
        }
        id
    });
    def!("timerClear", |d, id: u32| -> () {
        d.timers.remove(&id);
    });
    // --- canvas -------------------------------------------------------
    // Paths, styles and states come as numbers (see raccoon_gfx::canvas).
    // Copied out, so nothing borrows script memory while drawing.
    fn nums(a: &rquickjs::TypedArray<'_, f32>) -> Vec<f32> {
        // SAFETY: no JavaScript runs while the bytes are copied.
        let b = unsafe { a.as_bytes() }.unwrap_or_default();
        b.chunks_exact(4).map(|c| f32::from_ne_bytes([c[0], c[1], c[2], c[3]])).collect()
    }
    def!("cvSize", |d, id: i64, w: u32, h: u32| -> () { d.canvas.size(id, w, h) });
    def!("cvDrop", |d, id: i64| -> () { d.canvas.drop_canvas(id) });
    def!("cvSave", |d, id: i64| -> () {
        if let Some(c) = d.canvas.get(id) {
            c.save();
        }
    });
    def!("cvRestore", |d, id: i64| -> () {
        if let Some(c) = d.canvas.get(id) {
            c.restore();
        }
    });
    def!("cvFill", |d, id: i64, p: rquickjs::TypedArray<'js, f32>, even_odd: bool, style: rquickjs::TypedArray<'js, f32>, st: rquickjs::TypedArray<'js, f32>| -> () { d.canvas.fill(id, &nums(&p), even_odd, &nums(&style), &nums(&st)) });
    def!("cvStroke", |d, id: i64, p: rquickjs::TypedArray<'js, f32>, style: rquickjs::TypedArray<'js, f32>, st: rquickjs::TypedArray<'js, f32>| -> () { d.canvas.stroke(id, &nums(&p), &nums(&style), &nums(&st)) });
    def!("cvClip", |d, id: i64, p: rquickjs::TypedArray<'js, f32>, even_odd: bool| -> () { d.canvas.clip(id, &nums(&p), even_odd) });
    def!("cvHit", |d, p: rquickjs::TypedArray<'js, f32>, even_odd: bool, x: f64, y: f64, st: rquickjs::TypedArray<'js, f32>| -> bool {
        let st = raccoon_gfx::canvas::State::from_numbers(&nums(&st));
        raccoon_gfx::canvas::path_from_numbers(&nums(&p)).is_some_and(|p| raccoon_gfx::canvas::hit(&p, even_odd, x as f32, y as f32, st.as_ref()))
    });
    def!("cvDraw", |d, id: i64, src: i64, is_canvas: bool, r: rquickjs::TypedArray<'js, f32>, st: rquickjs::TypedArray<'js, f32>| -> () {
        let from = if is_canvas {
            Ok(src)
        } else {
            let Some(n) = d.valid(src) else { return };
            let (Some(u), Some(size)) = (d.page.image_url(n), d.page.natural_image_size(n)) else { return };
            // Pixels of other sites may be shown but not read back.
            let own = may_read(&d, n, &u);
            Err((u.to_string(), size, own))
        };
        d.canvas.draw(id, from, &nums(&r), &nums(&st));
    });
    def!("cvText", |d, id: i64, text: String, font: String, at: rquickjs::TypedArray<'js, f32>, outline: bool, style: rquickjs::TypedArray<'js, f32>, st: rquickjs::TypedArray<'js, f32>| -> () {
        let at = nums(&at);
        let Doc { canvas, fonts, .. } = &mut *d;
        if let [x, y, squeeze] = *at.as_slice() {
            canvas.text(fonts, id, &text, &font, x, y, squeeze, outline, &nums(&style), &nums(&st));
        }
    });
    def!("cvMeasure", |d, font: String, text: String, ink: bool| -> Vec<f64> { crate::canvas::measure(&mut d.fonts, &font, &text, ink) });
    def!("cvFont", |d, font: String| -> bool { crate::canvas::parse_font(&font).is_some() });
    def!("cvColor", |d, c: String| -> Vec<f64> {
        let v = raccoon_engine::css::parse_component_values(&c);
        let mut v = v.iter().filter(|c| !c.is_ws());
        match (v.next().and_then(raccoon_engine::values::parse_color), v.next()) {
            (Some(c), None) => c.unwrap_or(raccoon_engine::Color::BLACK).to_f32().iter().map(|v| *v as f64).collect(),
            _ => Vec::new(),
        }
    });
    def!("cvReadable", |d, id: i64| -> bool { d.canvas.readable(id) });
    def!("cvPut", |d, id: i64, data: rquickjs::TypedArray<'js, u8>, w: u32, h: u32, x: i32, y: i32, part: Vec<i32>| -> () {
        if let (&[a, b, c, e], Some(cv)) = (part.as_slice(), d.canvas.get(id)) {
            // SAFETY: no JavaScript runs while the pixels are copied.
            let s = unsafe { data.as_bytes() }.unwrap_or_default();
            cv.put(s, w, h, x, y, [a, b, c, e]);
        }
    });
    {
        // Results as ArrayBuffers; None when the page may not read them.
        let dd = doc.clone();
        h.set("cvGet", Function::new(ctx.clone(), move |ctx: Ctx<'js>, id: i64, x: i32, y: i32, w: u32, h: u32| -> rquickjs::Result<rquickjs::ArrayBuffer<'js>> {
            let mut d = dd.borrow_mut();
            let ok = d.canvas.readable(id) && w as u64 * h as u64 <= raccoon_gfx::canvas::MAX_AREA;
            let v = if ok { d.canvas.get(id).map(|c| c.get(x, y, w, h)) } else { None };
            rquickjs::ArrayBuffer::new(ctx, v.unwrap_or_default())
        })?)?;
        let dd = doc.clone();
        h.set("cvPng", Function::new(ctx.clone(), move |ctx: Ctx<'js>, id: i64| -> rquickjs::Result<rquickjs::ArrayBuffer<'js>> {
            let mut d = dd.borrow_mut();
            let v = if d.canvas.readable(id) { d.canvas.get(id).map(|c| c.png()) } else { None };
            rquickjs::ArrayBuffer::new(ctx, v.unwrap_or_default())
        })?)?;
    }
    def!("blobAdd", |d, url: String, mime: String, data: rquickjs::TypedArray<'js, u8>| -> () {
        // SAFETY: no JavaScript runs while the native has the slice.
        d.blobs.add(url, mime, unsafe { data.as_bytes() }.unwrap_or_default())
    });
    def!("blobDrop", |d, url: String| -> () { d.blobs.remove(&url) });
    #[cfg(feature = "gl")]
    if webgl_enabled() {
        use raccoon_gfx::webgl::{Options, Pixels, CALLS};
        /// Memory of a typed array.
        fn mem<'a>(a: &'a Option<rquickjs::TypedArray<'_, u8>>) -> Option<&'a [u8]> {
            // SAFETY: no JavaScript runs while a native has the slice.
            a.as_ref().and_then(|a| unsafe { a.as_bytes() })
        }
        /// The same for writing.
        fn mem_mut<'a>(a: &'a Option<rquickjs::TypedArray<'_, u8>>) -> Option<&'a mut [u8]> {
            let r = a.as_ref()?.as_raw()?;
            // SAFETY: as above, and nothing else refers to the bytes.
            (r.len() > 0).then(|| unsafe { &mut *r.as_ptr() })
        }
        type Bytes<'js> = Option<rquickjs::TypedArray<'js, u8>>;
        h.set("xrScript", Function::new(ctx.clone(), || -> String { WEBXR_JS.to_owned() })?)?;
        h.set("glScript", Function::new(ctx.clone(), || -> String { WEBGL_JS.to_owned() })?)?;
        def!("glCalls", |_d| -> Vec<String> { CALLS.iter().map(|(n, a, r)| format!("{n}|{a}|{}", if *r { "r" } else { "" })).collect() });
        def!("glNew", |d, id: i64, version: u8, w: u32, h: u32, flags: u32| -> String {
            let on = |i: u32| flags >> i & 1 != 0;
            let opt = Options { version, alpha: on(0), depth: on(1), stencil: on(2), antialias: on(3), premultiplied: on(4), preserve: on(5) };
            let r = d.canvas.gl_new(id, w, h, opt);
            if js_log_enabled() {
                match &r {
                    Ok(()) => eprintln!("raccoon: WebGL {version} context, ES {}, robust: {}", if d.canvas.gl[&id].es3 { 3 } else { 2 }, d.canvas.gl[&id].is_robust()),
                    Err(e) => eprintln!("raccoon: WebGL: {e}"),
                }
            }
            r.err().unwrap_or_default()
        });
        /// A native that works on context `id`.
        macro_rules! gl {
            ($name:literal, |$g:ident $(, $a:ident : $t:ty)*| -> $ret:ty $body:block) => {
                def!($name, |d, id: i64 $(, $a: $t)*| -> $ret {
                    match d.canvas.gl.get_mut(&id) {
                        #[allow(unused_variables)]
                        Some($g) => $body,
                        None => Default::default(),
                    }
                });
            };
        }
        def!("glDrop", |d, id: i64| -> () { d.canvas.gl.remove(&id); });
        def!("glCopy", |d, id: i64| -> () { d.canvas.gl_copy(id) });
        gl!("glSize", |g, w: u32, h: u32| -> Vec<u32> { g.resize(w, h); vec![g.size().0, g.size().1] });
        gl!("glInfo", |g| -> Vec<String> { [g.size().0.to_string(), g.size().1.to_string()].into_iter().chain(g.extensions().iter().cloned()).collect() });
        gl!("glEs3", |g| -> bool { g.es3 });
        gl!("glLost", |g| -> bool { g.is_lost() });
        gl!("glCall", |g, n: usize, a: Vec<f64>| -> f64 { g.call(n, &a) });
        gl!("glErr", |g| -> u32 { g.get_error() });
        gl!("glFail", |g, e: u32| -> () { g.fail(e) });
        gl!("glMake", |g, kind: String, arg: u32| -> u32 { g.create(&kind, arg) });
        gl!("glDel", |g, kind: String, n: u32| -> () { g.delete(&kind, n) });
        gl!("glFence", |g, n: u32, flags: u32, wait: f64| -> u32 { g.sync(n, flags, wait) });
        gl!("glSource", |g, n: u32, src: String| -> () { g.shader_source(n, &src) });
        gl!("glLoc", |g, what: String, p: u32, name: String, n: u32| -> f64 { g.locate(&what, p, &name, n) });
        gl!("glVary", |g, p: u32, names: Vec<String>, mode: u32| -> () { g.varyings(p, &names, mode) });
        gl!("glText", |g, what: String, n: u32, i: u32| -> String { g.text(&what, n, i) });
        gl!("glActive", |g, what: String, p: u32, i: u32| -> Vec<String> {
            g.active(&what, p, i).map_or(Vec::new(), |(n, s, t)| vec![n, s.to_string(), t.to_string()])
        });
        gl!("glGet", |g, what: String, a: u32, b: u32, c: u32| -> Vec<f64> { g.get(&what, a, b, c) });
        gl!("glBufData", |g, t: u32, size: f64, data: Bytes<'js>, usage: u32| -> () { g.buffer_data(t, if data.is_some() { Ok(mem(&data).unwrap_or_default()) } else { Err(size) }, usage) });
        gl!("glBufSub", |g, t: u32, at: f64, data: Bytes<'js>| -> () { g.buffer_sub_data(t, at, mem(&data).unwrap_or_default()) });
        gl!("glReadBuf", |g, t: u32, at: f64, data: Bytes<'js>| -> () { g.read_buffer(t, at, mem_mut(&data).unwrap_or_default()) });
        gl!("glRead", |g, a: Vec<f64>, data: Bytes<'js>, at: f64| -> () { g.read_pixels(&a, if data.is_some() { Ok(mem_mut(&data).unwrap_or_default()) } else { Err(at as isize) }) });
        // `mode`: 1 replaces a part, 2 is three-dimensional, 4 compressed.
        gl!("glTexIm", |g, mode: u32, a: Vec<f64>, data: Bytes<'js>, at: f64| -> () {
            let (sub, three) = (mode & 1 != 0, mode & 2 != 0);
            match mem(&data).or(data.is_some().then_some(&[])) {
                Some(b) if mode & 4 != 0 => g.tex_compressed(&a, sub, three, b),
                Some(b) => g.tex_image(&a, sub, three, Pixels::Bytes(b)),
                None if at >= 0.0 => g.tex_image(&a, sub, three, Pixels::Offset(at as isize)),
                None => g.tex_image(&a, sub, three, Pixels::None),
            }
        });
        gl!("glTexPx", |g, mode: u32, a: Vec<f64>, data: Bytes<'js>, w: u32, h: u32| -> () { g.tex_pixels(&a, mode & 1 != 0, mode & 2 != 0, mem(&data).unwrap_or_default(), w, h) });
        def!("glTexSrc", |d, id: i64, mode: u32, a: Vec<f64>, src: i64, is_canvas: bool, w: u32, h: u32| -> bool {
            let from = if is_canvas {
                if !d.canvas.readable(src) {
                    return false;
                }
                Ok(src)
            } else {
                let Some((n, u)) = d.valid(src).and_then(|n| Some((n, d.page.image_url(n)?))) else { return true };
                if !may_read(&d, n, &u) {
                    return false;
                }
                Err(u.to_string())
            };
            if w as u64 * h as u64 > raccoon_gfx::canvas::MAX_AREA {
                return true;
            }
            if let Some(px) = d.canvas.rgba(from, w, h) {
                if let Some(g) = d.canvas.gl.get_mut(&id) {
                    g.tex_pixels(&a, mode & 1 != 0, mode & 2 != 0, &px, w, h);
                }
            }
            true
        });
        gl!("glUni", |g, kind: u32, at: i32, transpose: bool, data: Bytes<'js>| -> () { g.uniform(kind, at, transpose, mem(&data).unwrap_or_default()) });
        gl!("glClearB", |g, kind: u32, buffer: u32, i: i32, v: Vec<f64>| -> () { g.clear_buffer(kind, buffer, i, &v) });
        gl!("glDrawB", |g, v: Vec<u32>| -> () { g.draw_buffers(&v) });
    }
    #[cfg(feature = "webgpu")]
    if webgl_enabled() {
        type Bytes<'js> = rquickjs::TypedArray<'js, u8>;
        /// Memory of a typed array.
        fn mem<'a, T>(a: &'a rquickjs::TypedArray<'_, T>) -> &'a [T] {
            // SAFETY: no JavaScript runs while a native has the slice.
            match a.as_raw().filter(|r| r.len() > 0) {
                Some(r) => unsafe { std::slice::from_raw_parts(r.as_ptr().cast(), r.len() / std::mem::size_of::<T>()) },
                None => &[],
            }
        }
        h.set("gpuScript", Function::new(ctx.clone(), || -> String { WEBGPU_JS.to_owned() })?)?;
        def!("gpuAdapter", |d, low: bool| -> String {
            if d.frames.place.report.allowed(Feature::WebGpu) != Some(true) {
                return String::new();
            }
            let detailed = raccoon_net::privacy::level() == raccoon_net::privacy::Level::Regular;
            d.canvas.gpu.adapter(detailed, low).unwrap_or_default()
        });
        def!("gpuDevice", |d, id: u32, desc: String| -> String { d.canvas.gpu.device(id, &desc).unwrap_or_else(|e| e) });
        def!("gpuDestroyDevice", |d, dev: u32| -> () { d.canvas.gpu.destroy_device(dev) });
        def!("gpuMake", |d, dev: u32, id: u32, kind: String, desc: String| -> String { d.canvas.gpu.make(dev, id, &kind, &desc) });
        // Called by the collector, possibly while something else is borrowed.
        let dd = doc.clone();
        h.set("gpuDrop", Function::new(ctx.clone(), move |id: u32| {
            if let Ok(mut d) = dd.try_borrow_mut() {
                d.canvas.gpu.drop_object(id);
            }
        })?)?;
        def!("gpuDestroy", |d, id: u32| -> () { d.canvas.gpu.destroy(id) });
        def!("gpuRecord", |d, dev: u32, id: u32, c: rquickjs::TypedArray<'js, f64>, json: String| -> String { d.canvas.gpu.record(dev, id, mem(&c), &json) });
        def!("gpuBundle", |d, dev: u32, id: u32, c: rquickjs::TypedArray<'js, f64>, json: String| -> String { d.canvas.gpu.record_bundle(dev, id, mem(&c), &json) });
        def!("gpuSubmit", |d, dev: u32, ids: Vec<u32>| -> String { d.canvas.gpu.submit(dev, &ids) });
        def!("gpuWriteBuffer", |d, dev: u32, id: u32, at: f64, data: Bytes<'js>| -> String { d.canvas.gpu.write_buffer(dev, id, at, mem(&data)) });
        def!("gpuWriteTexture", |d, dev: u32, desc: String, data: Bytes<'js>| -> String { d.canvas.gpu.write_texture(dev, &desc, mem(&data)) });
        def!("gpuWriteImage", |d, dev: u32, desc: String, data: Bytes<'js>, w: u32, h: u32| -> String { d.canvas.gpu.write_image(dev, &desc, mem(&data), w, h) });
        // "s:" if the page may not read the image.
        def!("gpuCopyImage", |d, dev: u32, desc: String, src: i64, is_canvas: bool, w: u32, h: u32| -> String {
            let from = if is_canvas {
                if !d.canvas.readable(src) {
                    return "s:".into();
                }
                Ok(src)
            } else {
                let Some((n, u)) = d.valid(src).and_then(|n| Some((n, d.page.image_url(n)?))) else { return String::new() };
                if !may_read(&d, n, &u) {
                    return "s:".into();
                }
                Err(u.to_string())
            };
            if w as u64 * h as u64 > raccoon_gfx::canvas::MAX_AREA {
                return "o:the image is too large".into();
            }
            match d.canvas.rgba(from, w, h) {
                Some(px) => d.canvas.gpu.write_image(dev, &desc, &px, w, h),
                None => String::new(),
            }
        });
        def!("gpuMap", |d, dev: u32, id: u32, write: bool, from: f64, size: f64, done: u32| -> String { d.canvas.gpu.map(dev, id, write, from, size, done) });
        def!("gpuWhenDone", |d, dev: u32, done: u32| -> () { d.canvas.gpu.when_done(dev, done) });
        def!("gpuPoll", |d, dev: u32, done: u32| -> u8 { d.canvas.gpu.poll(dev, done) });
        def!("gpuRead", |d, id: u32, from: f64, out: Bytes<'js>| -> bool {
            let Some(r) = out.as_raw().filter(|r| r.len() > 0) else { return true };
            // SAFETY: as in `mem`, and nothing else refers to the bytes.
            d.canvas.gpu.read(id, from, unsafe { &mut *r.as_ptr() })
        });
        def!("gpuWrite", |d, id: u32, from: f64, data: Bytes<'js>| -> bool { d.canvas.gpu.write(id, from, mem(&data)) });
        def!("gpuUnmap", |d, dev: u32, id: u32| -> String { d.canvas.gpu.unmap(dev, id) });
        def!("gpuConfigure", |d, id: i64, dev: u32, desc: String| -> String { d.canvas.gpu.configure(id, dev, &desc) });
        def!("gpuUnconfigure", |d, id: i64| -> () { d.canvas.gpu.unconfigure(id) });
        def!("gpuCurrent", |d, id: i64, tex: u32, w: u32, h: u32| -> u32 { d.canvas.gpu.current(id, tex, w, h) });
    }
    def!("rafRequest", |d| -> () { d.raf = true });
    def!("idleRequest", |d| -> () { d.idle = true });

    // --- network ---------------------------------------------------------
    def!("wsOpen", |d, url: String, protocols: Vec<String>| -> i64 {
        d.used(Feature::Sockets);
        let Ok(u) = d.page.base.join(&url) else { return -1 };
        if !matches!(u.scheme(), "ws" | "wss") || d.sockets.len() >= 64 {
            return -1;
        }
        let id = d.next_id;
        d.next_id = d.next_id.wrapping_add(1).max(1);
        if js_log_enabled() {
            eprintln!("raccoon[js tab {}]: websocket {id} open {u} {protocols:?}", d.tab);
        }
        let (tx, nav) = (d.inbox.clone(), d.nav);
        let h = raccoon_net::ws::connect(u, protocols, d.page.url.clone(), Box::new(move |ev| {
            let _ = tx.send(Cmd::Ws { nav, id, ev });
        }));
        d.sockets.insert(id, h);
        id as i64
    });
    def!("wsSendText", |d, id: u32, text: String| -> () {
        if let Some(h) = d.sockets.get(&id) {
            h.send(raccoon_net::ws::WsCommand::Text(text));
        }
    });
    def!("wsSendBytes", |d, id: u32, data: Vec<u8>| -> () {
        if let Some(h) = d.sockets.get(&id) {
            h.send(raccoon_net::ws::WsCommand::Binary(data));
        }
    });
    def!("wsClose", |d, id: u32, code: u16, reason: String| -> () {
        if let Some(h) = d.sockets.get(&id) {
            h.send(raccoon_net::ws::WsCommand::Close(code, reason));
        }
    });
    def!("fetchStart", |d, url: String, method: String, headers: Vec<Vec<String>>, body: Option<rquickjs::TypedArray<'js, u8>>, mode: String, credentials: String, cached: String| -> i64 {
        let body = body_bytes(body);
        let Ok(u) = d.page.base.join(&url) else { return -1 };
        if !matches!(u.scheme(), "http" | "https" | "data") {
            return -1;
        }
        if d.pending_fetches.len() >= 256 {
            return -1;
        }
        let id = d.next_id;
        d.next_id = d.next_id.wrapping_add(1).max(1);
        let req = script_request(&d, u, method, headers, body, &mode, &credentials);
        if js_log_enabled() {
            let body = req.body.as_ref().map(|b| String::from_utf8_lossy(&b[..b.len().min(3000)]).into_owned()).unwrap_or_default();
            eprintln!("raccoon[js tab {}]: fetch {id} {} {} {}", d.tab, req.method, req.url, body.chars().filter(|c| !c.is_control()).take(300).collect::<String>());
        }
        // Debugging aid: RACCOON_DUMP_FETCH=DIR saves request bodies.
        if let (Some(dir), Some(body)) = (std::env::var_os("RACCOON_DUMP_FETCH"), req.body.as_ref()) {
            let name = req.url.path().rsplit('/').next().unwrap_or("x").chars().filter(|c| c.is_ascii_alphanumeric()).take(30).collect::<String>();
            let _ = std::fs::write(std::path::Path::new(&dir).join(format!("{id:05}-{name}.bin")), body);
        }
        d.pending_fetches.insert(id);
        let how = match cached.as_str() {
            "no-store" => cache::Use::NoStore,
            "reload" => cache::Use::Reload,
            "no-cache" => cache::Use::NoCache,
            "force-cache" => cache::Use::Force,
            "only-if-cached" => cache::Use::Only,
            _ => cache::current(),
        };
        let before = cache::enter(how);
        d.loader.fetch(d.nav_id(), id, req);
        cache::enter(before);
        id as i64
    });
    {
        // XMLHttpRequest with async=false: [status, url, headers, body], or
        // what went wrong. The page waits, as it asked to.
        let dd = doc.clone();
        h.set("fetchSync", Function::new(ctx.clone(), move |ctx: Ctx<'js>, url: String, method: String, headers: Vec<Vec<String>>, body: Option<rquickjs::TypedArray<'js, u8>>, mode: String, credentials: String| -> rquickjs::Result<Value<'js>> {
            let body = body_bytes(body);
            let req = {
                let d = dd.borrow();
                match d.page.base.join(&url) {
                    Ok(u) if matches!(u.scheme(), "http" | "https" | "data" | "blob") => script_request(&d, u, method, headers, body, &mode, &credentials),
                    _ => return "not a web address".into_js(&ctx),
                }
            };
            match raccoon_net::request(&req) {
                Err(e) => e.into_js(&ctx),
                Ok(r) => {
                    let out = rquickjs::Array::new(ctx.clone())?;
                    out.set(0, r.status as u32)?;
                    out.set(1, r.url.to_string())?;
                    out.set(2, r.headers.into_iter().map(|(k, v)| vec![k, v]).collect::<Vec<_>>())?;
                    out.set(3, rquickjs::ArrayBuffer::new(ctx.clone(), r.body)?)?;
                    Ok(out.into_value())
                }
            }
        })?)?;
    }
    // --- Content-Security-Policy ---------------------------------------
    def!("cspEval", |d, text: String| -> bool { d.csp.allows_eval(&text) });
    def!("cspWasm", |d| -> bool { d.csp.allows_wasm() });
    def!("cspHandler", |d, id: i64, text: String| -> bool {
        let el = d.valid(id).map(|n| d.csp_element(n, false)).unwrap_or_default();
        d.csp.allows_inline(csp::Kind::ScriptAttr, &el, &text)
    });
    // `style.x = ...` is the script's own doing, unlike a `style=` it is given.
    def!("styleOwned", |d, id: i64| -> bool { d.valid(id).is_none_or(|n| d.page.doc.own_styles.as_ref().is_none_or(|o| o.contains(&n))) });
    def!("styleOwn", |d, id: i64| -> () {
        if let (Some(n), Some(o)) = (d.valid(id), &mut d.page.doc.own_styles) {
            o.insert(n);
        }
    });
    def!("fetchesWorklet", |d, on: bool| -> () { d.worklet = on });
    def!("setSheetText", |d, id: i64, text: String| -> () {
        if let Some(n) = d.valid(id) {
            d.page.sheet_extra.insert(n, text);
            d.styles_changed = true;
            d.page.dom_changed();
        }
    });
    def!("setAdoptedCss", |d, text: String| -> () {
        d.page.adopted_css = text;
        d.styles_changed = true;
        d.page.dom_changed();
    });
    def!("stylesChanged", |d| -> () {
        d.styles_changed = true;
        d.page.dom_changed();
    });

    // Scripts inserted by script. Inline ones run synchronously, like in
    // other browsers; external ones run when they arrive.
    {
        let dd = doc.clone();
        h.set(
            "scriptInserted",
            Function::new(ctx.clone(), move |ctx: Ctx<'js>, id: i64| -> rquickjs::Result<()> {
                let inline = {
                    let mut d = dd.borrow_mut();
                    let Some(n) = d.valid(id) else { return Ok(()) };
                    if d.started_scripts.contains(&n) {
                        return Ok(());
                    }
                    let Some(s) = d.page.script_element(n) else { return Ok(()) };
                    if !d.page.doc.is_inclusive_ancestor(NodeId::ROOT, n) {
                        return Ok(());
                    }
                    if s.src.is_none() && s.text.trim().is_empty() {
                        return Ok(()); // runs once it gets text (not tracked)
                    }
                    d.started_scripts.insert(n);
                    match s.src {
                        Some(src) => {
                            d.pending_scripts += 1;
                            let nav = d.nav_id();
                            let referrer = d.page.url.clone();
                            under(&d.csp_element(n, false), || d.loader.script(nav, src.clone(), Some(&referrer), s.module, d.attribute(s.node, "integrity")));
                            d.inserted.push(ScriptJob { node: n, src: Some(src), text: None, module: s.module, failed: false });
                            None
                        }
                        None if !d.csp.allows_inline(csp::Kind::Script, &d.csp_element(n, false), &s.text) => return Ok(()),
                        None => Some((n, s.text, s.module, d.current_script)),
                    }
                };
                if let Some((n, text, module, prev)) = inline {
                    dd.borrow_mut().current_script = Some(n);
                    let r = if module {
                        let name = format!("{}#inline-{}", dd.borrow().page.url, n.0);
                        declare_module(&ctx, &name, text).and_then(|m| m.eval()).map(|_| ())
                    } else {
                        let page_url = dd.borrow().page.url.to_string();
                        eval_classic(&ctx, text, &page_url).map(|_| ())
                    };
                    dd.borrow_mut().current_script = prev;
                    // Report, but do not throw into the inserting script.
                    if let Err(e) = r.catch(&ctx) {
                        if js_log_enabled() {
                            eprintln!("raccoon[js]: error in inserted script: {e}");
                        }
                    }
                }
                Ok(())
            })?,
        )?;
    }

    // --- storage ---------------------------------------------------------
    // Storage of a framed site is kept apart by the site it is framed in.
    let origin_of = |d: &Doc| match d.page.url.scheme() {
        _ if d.opaque() => format!("null {} {}", d.tab, d.nav),
        "file" => "file://".to_string(),
        // Without an origin (data:), storage is the document's own.
        _ => match d.page.url.origin() {
            o if o.is_tuple() => match raccoon_net::embedding().last().filter(|_| raccoon_net::third_party(&d.page.url)) {
                Some(top) => format!("{} in {}", o.ascii_serialization(), top.origin().ascii_serialization()),
                None => o.ascii_serialization(),
            },
            _ => format!("null {} {}", d.tab, d.nav),
        },
    };
    {
        let dd = doc.clone();
        let ss = session.clone();
        h.set(
            "storageGet",
            Function::new(ctx.clone(), move |kind: String, key: String| -> NullOr<String> {
                let o = origin_of(&dd.borrow());
                if kind == "local" {
                    let s = local_storage(&o);
                    NullOr(s.get(&o).and_then(|m| m.get(&key)).cloned())
                } else {
                    NullOr(ss.borrow().get(&o).and_then(|m| m.get(&key)).cloned())
                }
            })?,
        )?;
    }
    {
        let dd = doc.clone();
        let ss = session.clone();
        h.set(
            "storageSet",
            Function::new(ctx.clone(), move |kind: String, key: String, value: String| -> bool {
                dd.borrow().used(Feature::Storage);
                let o = origin_of(&dd.borrow());
                let put = |m: &mut HashMap<String, String>| {
                    let used: usize = m.iter().filter(|(k, _)| **k != key).map(|(k, v)| k.len() + v.len()).sum();
                    if used + key.len() + value.len() > STORAGE_QUOTA {
                        return false;
                    }
                    m.insert(key.clone(), value.clone());
                    true
                };
                if o == "null" {
                    return false;
                }
                if kind == "local" {
                    let mut s = local_storage(&o);
                    site_data::changed(Kind::Local, &o, "");
                    put(s.entry(o).or_default())
                } else {
                    put(ss.borrow_mut().entry(o).or_default())
                }
            })?,
        )?;
    }
    {
        let dd = doc.clone();
        let ss = session.clone();
        h.set(
            "storageRemove",
            Function::new(ctx.clone(), move |kind: String, key: String| {
                let o = origin_of(&dd.borrow());
                if kind == "local" {
                    if let Some(m) = local_storage(&o).get_mut(&o) {
                        m.remove(&key);
                        site_data::changed(Kind::Local, &o, "");
                    }
                } else if let Some(m) = ss.borrow_mut().get_mut(&o) {
                    m.remove(&key);
                }
            })?,
        )?;
    }
    {
        let dd = doc.clone();
        let ss = session.clone();
        h.set(
            "storageClear",
            Function::new(ctx.clone(), move |kind: String| {
                let o = origin_of(&dd.borrow());
                if kind == "local" {
                    local_storage(&o).remove(&o);
                    site_data::changed(Kind::Local, &o, "");
                } else {
                    ss.borrow_mut().remove(&o);
                }
            })?,
        )?;
    }
    {
        let dd = doc.clone();
        let ss = session;
        h.set(
            "storageKeys",
            Function::new(ctx.clone(), move |kind: String| -> Vec<String> {
                let o = origin_of(&dd.borrow());
                if kind == "local" {
                    local_storage(&o).get(&o).map(|m| m.keys().cloned().collect()).unwrap_or_default()
                } else {
                    ss.borrow().get(&o).map(|m| m.keys().cloned().collect()).unwrap_or_default()
                }
            })?,
        )?;
    }

    // --- IndexedDB (js/idb.js) ----------------------------------------
    // An empty origin means one without storage (opaque); the page gets a
    // SecurityError.
    {
        let dd = doc.clone();
        h.set(
            "idbOrigin",
            Function::new(ctx.clone(), move || -> String {
                dd.borrow().used(Feature::Storage);
                let o = origin_of(&dd.borrow());
                if o.starts_with("null") { String::new() } else { o }
            })?,
        )?;
    }
    crate::zip::install(ctx, &h)?;
    crate::wasm::install(ctx, &h)?;
    h.set("idbScript", Function::new(ctx.clone(), || -> String { IDB_JS.to_owned() })?)?;
    h.set("idbList", Function::new(ctx.clone(), |o: String| -> String { crate::idb::list(&o) })?)?;
    h.set("idbLoad", Function::new(ctx.clone(), |o: String, name: String| -> NullOr<String> { NullOr(crate::idb::load(&o, &name)) })?)?;
    h.set("idbGeneration", Function::new(ctx.clone(), |o: String, name: String| -> f64 { crate::idb::generation(&o, &name) })?)?;
    h.set(
        "idbSave",
        Function::new(
            ctx.clone(),
            |o: String, name: String, version: f64, meta: String, names: Vec<String>, data: Vec<String>, deleted: Vec<String>| -> f64 {
                let changed = names.into_iter().zip(data).collect();
                crate::idb::save(&o, &name, version, meta, changed, deleted).unwrap_or(-1.0)
            },
        )?,
    )?;
    h.set("idbDelete", Function::new(ctx.clone(), |o: String, name: String| -> f64 { crate::idb::delete(&o, &name).unwrap_or(-1.0) })?)?;

    ctx.globals().set("__rc", h)?;
    Ok(())
}
