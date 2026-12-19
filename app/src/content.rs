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

use raccoon_engine::dom::{NodeData, NodeId};
use raccoon_engine::style::SelectorQuery;
use raccoon_engine::{DisplayList, FontContext, Page};
use raccoon_net::Url;
use rquickjs::loader::{Loader as ModLoader, Resolver};
use rquickjs::{CatchResultExt, Context, Ctx, Function, IntoJs, Module, Object, Runtime, Value};

use crate::loader::{LoadEvent, Loader, NavId};
use crate::settings::Settings;

const PRELUDE: &str = include_str!("js/prelude.js");
/// How long to wait for stylesheets before showing an unstyled page.
const STYLE_TIMEOUT: Duration = Duration::from_secs(4);
/// Minimum interval between relayouts while images stream in.
const RELAYOUT_INTERVAL: Duration = Duration::from_millis(120);
const FRAME_INTERVAL: Duration = Duration::from_millis(16);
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

pub enum Cmd {
    /// Start loading a new document.
    Navigate { nav: u64, url: Url, referrer: Option<Url> },
    /// A loader result for this tab.
    Load(LoadEvent),
    Viewport { w: f32, h: f32 },
    Scroll(f32),
    /// Same-document navigation to a fragment.
    Fragment(Url),
    /// History traversal to an entry created by pushState.
    PopState { url: Url, state: Option<String> },
    PointerMove { x: f32, y: f32 },
    PointerLeave,
    Click { x: f32, y: f32, button: u8, mods: Mods },
    Key { key: String, code: String, mods: Mods },
    Visible(bool),
    Settings(Settings),
    /// Stop loading (user pressed the stop button).
    Stop,
    /// Wake the loop (after unfreezing).
    Wake,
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

pub enum Update {
    /// The document for `nav` arrived (final URL after redirects).
    Committed { nav: u64, url: Url },
    Frame { nav: u64, list: Arc<DisplayList>, height: f32 },
    Title(String),
    Loading(bool),
    Hover { link: Option<Url>, pointer: bool },
    Navigate { url: Url, replace: bool, new_tab: bool, referrer: Option<Url> },
    /// history.pushState/replaceState.
    PushUrl { url: Url, state: Option<String>, replace: bool },
    ScrollTo(f32),
    HistoryGo(i32),
    Stats(JsStats),
}

pub type UpdateSink = Arc<dyn Fn(u64, Update) + Send + Sync>;

// ----------------------------------------------------------------------
// Handle owned by the UI
// ----------------------------------------------------------------------

pub struct ContentHandle {
    tx: Sender<Cmd>,
    frozen: Arc<AtomicBool>,
    shutdown: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl ContentHandle {
    pub fn spawn(tab: u64, loader: Arc<Loader>, settings: Settings, sink: UpdateSink, visible: bool, frozen: bool) -> ContentHandle {
        let (tx, rx) = channel();
        let frozen_flag = Arc::new(AtomicBool::new(frozen));
        let shutdown = Arc::new(AtomicBool::new(false));
        let (f2, s2) = (frozen_flag.clone(), shutdown.clone());
        let thread = std::thread::Builder::new()
            .name(format!("raccoon-tab-{tab}"))
            .stack_size(32 << 20)
            .spawn(move || {
                let mut c = Content::new(tab, loader, settings, sink, f2, s2, visible);
                c.run(rx);
            })
            .expect("spawn content thread");
        ContentHandle { tx, frozen: frozen_flag, shutdown, thread: Some(thread) }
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
    Event { target: i64, kind: String, init: String },
    Click { x: f32, y: f32, button: u8, mods: Mods },
    Key { key: String, code: String, mods: Mods },
    PopState(Option<String>),
    HashChange,
}

struct Doc {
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
    out: Vec<Update>,
    current_script: Option<NodeId>,
    started_scripts: HashSet<NodeId>,
    /// External scripts inserted by script, waiting for their text.
    inserted: Vec<ScriptJob>,
    styles_changed: bool,
    form_values: HashMap<NodeId, String>,
    form_checked: HashMap<NodeId, bool>,
    max_nodes: usize,
    pending_sheets: usize,
    pending_scripts: usize,
    pending_fetches: HashSet<u32>,
}

impl Doc {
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
                self.loader.stylesheet(self.nav_id(), u, Some(&self.page.url));
            }
        }
        if self.page.needs_layout() || self.page.root_box().is_none() {
            let (w, h) = self.viewport;
            self.page.layout(&mut self.fonts, w, h);
        }
    }

    /// Note a DOM change below `node` (restyle, and rescan if it is CSS).
    fn changed(&mut self, node: NodeId) {
        self.page.dom_changed();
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
}

struct Js {
    // Field order is drop order: the context before its runtime.
    ctx: Context,
    rt: Runtime,
    guard: Rc<Guard>,
    timeouts: u32,
}

fn js_log_enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("RACCOON_JS_LOG").is_some())
}

fn local_storage() -> &'static Mutex<HashMap<String, HashMap<String, String>>> {
    static S: OnceLock<Mutex<HashMap<String, HashMap<String, String>>>> = OnceLock::new();
    S.get_or_init(|| Mutex::new(HashMap::new()))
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
    fn resolve<'js>(&mut self, _ctx: &Ctx<'js>, base: &str, name: &str) -> rquickjs::Result<String> {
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
    fn load<'js>(&mut self, ctx: &Ctx<'js>, name: &str) -> rquickjs::Result<Module<'js, rquickjs::module::Declared>> {
        let url = Url::parse(name).map_err(|_| rquickjs::Error::new_loading(name))?;
        let req = raccoon_net::Request {
            url,
            method: "GET".into(),
            headers: Vec::new(),
            body: None,
            dest: raccoon_net::Dest::Script,
            referrer: Some(self.referrer.clone()),
        };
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
    need_frame: bool,
    anchor: Option<String>,
    ordered: VecDeque<ScriptJob>,
    async_scripts: Vec<ScriptJob>,
    tasks: VecDeque<Task>,
    dcl_fired: bool,
    load_fired: bool,
    last_frame: Instant,
    refresh: Option<(Instant, Url)>,
    hover_node: Option<NodeId>,
    hover_link: Option<Url>,
    last_move: Instant,
    pending_move: Option<(f32, f32)>,
    last_scroll_event: Instant,
    scroll_event_pending: bool,
    last_stats: Option<JsStats>,
    last_stats_at: Instant,
    last_title: String,
    /// sessionStorage lives as long as the tab.
    session: Rc<RefCell<HashMap<String, HashMap<String, String>>>>,
    referrer: Option<Url>,
}

impl Content {
    fn new(
        tab: u64,
        loader: Arc<Loader>,
        settings: Settings,
        sink: UpdateSink,
        frozen: Arc<AtomicBool>,
        shutdown: Arc<AtomicBool>,
        visible: bool,
    ) -> Content {
        let now = Instant::now();
        Content {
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
            need_frame: false,
            anchor: None,
            ordered: VecDeque::new(),
            async_scripts: Vec::new(),
            tasks: VecDeque::new(),
            dcl_fired: false,
            load_fired: false,
            last_frame: now,
            refresh: None,
            hover_node: None,
            hover_link: None,
            last_move: now,
            pending_move: None,
            last_scroll_event: now,
            scroll_event_pending: false,
            last_stats: None,
            last_stats_at: now,
            last_title: String::new(),
            session: Rc::new(RefCell::new(HashMap::new())),
            referrer: None,
        }
    }

    fn send(&self, u: Update) {
        (self.sink)(self.tab, u);
    }

    fn is_frozen(&self) -> bool {
        self.frozen.load(Ordering::SeqCst)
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
        if self.need_frame {
            if let Some(l) = self.last_layout {
                at(l + RELAYOUT_INTERVAL);
            } else {
                at(Instant::now());
            }
        }
        if let Some((t, _)) = &self.refresh {
            at(*t);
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
                    at(self.last_frame + FRAME_INTERVAL);
                }
            }
            at(Instant::now() + Duration::from_secs(1)); // stats
        }
        next
    }

    fn handle(&mut self, c: Cmd) {
        match c {
            Cmd::Navigate { nav, url, referrer } => {
                self.nav = nav;
                self.load_started = Instant::now();
                self.loading = true;
                self.anchor = url.fragment().map(str::to_owned);
                self.referrer = referrer.clone();
                self.send(Update::Loading(true));
                self.loader.document(NavId { tab: self.tab, nav }, url, referrer.as_ref());
            }
            Cmd::Load(ev) => self.on_load(ev),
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
            Cmd::Scroll(y) => {
                if y != self.scroll_y {
                    self.scroll_y = y;
                    if let Some(doc) = &self.doc {
                        doc.borrow_mut().scroll_y = y;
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
                self.pending_move = Some((x, y));
                if self.last_move.elapsed() >= Duration::from_millis(30) {
                    self.flush_move();
                }
            }
            Cmd::PointerLeave => {
                self.pending_move = None;
                self.set_hover(None, None);
            }
            Cmd::Click { x, y, button, mods } => {
                if self.js.is_some() {
                    self.tasks.push_back(Task::Click { x, y, button, mods });
                } else {
                    self.default_click(x, y, button, mods);
                }
            }
            Cmd::Key { key, code, mods } => {
                if self.js.is_some() {
                    self.tasks.push_back(Task::Key { key, code, mods });
                }
            }
            Cmd::Visible(v) => {
                if v != self.visible {
                    self.visible = v;
                    if let Some(doc) = &self.doc {
                        doc.borrow_mut().visible = v;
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
                if let Some(doc) = &self.doc {
                    doc.borrow_mut().max_nodes = max_nodes(&s);
                }
                self.settings = s;
                self.last_stats = None;
            }
            Cmd::Stop => {
                self.loading = false;
                self.styles_ready = true;
                self.send(Update::Loading(false));
            }
            Cmd::Wake => {
                self.last_stats = None;
            }
        }
    }

    // ------------------------------------------------------------------
    // Loading
    // ------------------------------------------------------------------

    fn on_load(&mut self, ev: LoadEvent) {
        match ev {
            LoadEvent::Document { id, requested, result } => {
                if id.nav != self.nav {
                    return;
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
                    self.loader.stylesheet(nav, u, Some(&d.page.url));
                }
                if d.pending_sheets == 0 {
                    self.styles_ready = true;
                }
                self.need_frame = true;
            }
            LoadEvent::Image { id, url, image } => {
                if id.nav != self.nav {
                    return;
                }
                self.pending_images = self.pending_images.saturating_sub(1);
                if let (Some(img), Some(doc)) = (image, &self.doc) {
                    doc.borrow_mut().page.set_image_size(&url, img.natural.0, img.natural.1);
                    self.need_frame = true;
                }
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
            Ok(r) if r.is_html() => r.text(),
            Ok(r) if r.mime().starts_with("text/") || r.mime().ends_with("json") || r.mime().ends_with("javascript") || r.mime().ends_with("xml") => format!(
                "<!DOCTYPE html><body style='margin:8px'><pre style='white-space:pre-wrap'>{}</pre>",
                r.text().replace('&', "&amp;").replace('<', "&lt;")
            ),
            Ok(r) => raccoon_net::error_page(r.url.as_str(), &format!("Raccoon can't display files of type \"{}\" yet.", r.mime())),
            Err(e) => raccoon_net::error_page(requested.as_str(), e),
        };
        let is_doc = matches!(&result, Ok(r) if r.is_html());
        let final_url = result.as_ref().map(|r| r.url.clone()).unwrap_or(requested);
        let referrer = self.referrer.take();

        // Tear down the previous document and its sandbox.
        self.js = None;
        self.doc = None;
        self.ordered.clear();
        self.async_scripts.clear();
        self.tasks.clear();
        self.dcl_fired = false;
        self.load_fired = false;
        self.refresh = None;
        self.hover_node = None;
        self.pending_images = 0;
        self.last_layout = None;
        self.scroll_y = 0.0;

        let mut page = Page::new(final_url.clone(), &html);
        let scripting = self.settings.javascript && is_doc;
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
            out: Vec::new(),
            current_script: None,
            started_scripts: HashSet::new(),
            inserted: Vec::new(),
            styles_changed: false,
            form_values: HashMap::new(),
            form_checked: HashMap::new(),
            max_nodes: max_nodes(&self.settings),
            pending_sheets: 0,
            pending_scripts: 0,
            pending_fetches: HashSet::new(),
        };
        let doc = Rc::new(RefCell::new(doc));
        {
            let mut d = doc.borrow_mut();
            let nav = d.nav_id();
            for u in d.page.take_stylesheet_requests() {
                d.pending_sheets += 1;
                self.loader.stylesheet(nav, u, Some(&final_url));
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
                    if let Some(src) = &s.src {
                        d.pending_scripts += 1;
                        self.loader.script(nav, src.clone(), Some(&final_url));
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
        self.send(Update::Committed { nav: self.nav, url: final_url.clone() });
        let title = doc.borrow().page.title().unwrap_or_default();
        self.last_title = title.clone();
        self.send(Update::Title(title));
        self.need_frame = true;

        if scripting {
            match self.create_js(&doc, &final_url) {
                Ok(js) => {
                    self.js = Some(js);
                    self.js_state = JsState::Running;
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
        let guard = Rc::new(Guard { deadline: Cell::new(Instant::now() + Duration::from_secs(3600)), timed_out: Cell::new(false) });
        {
            let g = guard.clone();
            let frozen = self.frozen.clone();
            let shutdown = self.shutdown.clone();
            rt.set_interrupt_handler(Some(Box::new(move || {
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
            })));
        }
        let ctx = Context::full(&rt).map_err(|e| e.to_string())?;
        let session = self.session.clone();
        let r: Result<(), String> = ctx.with(|ctx| {
            install_host(&ctx, doc.clone(), session).map_err(|e| describe_error(&ctx, e))?;
            ctx.eval::<(), _>(PRELUDE).map_err(|e| describe_error(&ctx, e))?;
            // <script type=importmap>: parse with the engine's own JSON parser.
            let maps: Vec<String> = {
                let d = doc.borrow();
                let dom = &d.page.doc;
                dom.elements_by_tag("script")
                    .into_iter()
                    .filter(|&n| dom.element(n).and_then(|e| e.attr("type")).map_or(false, |t| t.trim().eq_ignore_ascii_case("importmap")))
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
        r?;
        Ok(Js { ctx, rt, guard, timeouts: 0 })
    }

    // ------------------------------------------------------------------
    // The work done after each batch of messages
    // ------------------------------------------------------------------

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
                self.send(Update::Navigate { url, replace: true, new_tab: false, referrer: None });
            }
        }
        if let Some((x, y)) = self.pending_move {
            if self.last_move.elapsed() >= Duration::from_millis(30) {
                let _ = (x, y);
                self.flush_move();
            }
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
                    let f: Function = ctx.globals().get("__rcDispatch")?;
                    f.call::<_, Value>((0, "scroll", rquickjs::Object::new(ctx.clone())?))?;
                    let f: Function = ctx.globals().get("__rcDispatch")?;
                    f.call::<_, Value>((-1, "scroll", rquickjs::Object::new(ctx.clone())?))?;
                    Ok(())
                });
            }
            let raf = self.doc.as_ref().map_or(false, |d| d.borrow().raf);
            if raf && self.visible && self.last_frame.elapsed() >= FRAME_INTERVAL {
                self.last_frame = Instant::now();
                if let Some(d) = &self.doc {
                    d.borrow_mut().raf = false;
                }
                self.call_js(|ctx| {
                    let f: Function = ctx.globals().get("__rcFrame")?;
                    f.call::<_, ()>(())?;
                    Ok(())
                });
            }
        } else if self.js.is_none() && !self.dcl_fired {
            self.dcl_fired = true;
        }
        self.check_load_complete();
        self.flush_out();
        if self.doc.as_ref().map_or(false, |d| d.borrow().page.needs_layout()) {
            self.need_frame = true;
        }
        if self.need_frame && self.visible && self.styles_ready {
            self.publish();
        }
        self.report_stats();
    }

    /// Run any script for which it is now its turn.
    fn run_scripts(&mut self) {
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
                let f: Function = ctx.globals().get("__rcDispatch")?;
                let init = Object::new(ctx.clone())?;
                init.set("bubbles", true)?;
                f.call::<_, Value>((0, "readystatechange", Object::new(ctx.clone())?))?;
                f.call::<_, Value>((0, "DOMContentLoaded", init))?;
                Ok(())
            });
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
        let done = self.dcl_fired && self.async_scripts.is_empty() && sheets == 0 && scripts == 0 && self.pending_images == 0 && (self.last_layout.is_some() || !self.visible);
        if done && !self.load_fired {
            self.load_fired = true;
            doc.borrow_mut().ready_state = "complete";
            if self.js.is_some() {
                self.call_js(|ctx| {
                    let f: Function = ctx.globals().get("__rcDispatch")?;
                    f.call::<_, Value>((0, "readystatechange", Object::new(ctx.clone())?))?;
                    f.call::<_, Value>((-1, "load", Object::new(ctx.clone())?))?;
                    f.call::<_, Value>((-1, "pageshow", Object::new(ctx.clone())?))?;
                    Ok(())
                });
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
                let f: Function = ctx.globals().get("__rcScriptEvent")?;
                f.call::<_, ()>((node.0, false))?;
                Ok(())
            });
            return;
        }
        let text = job.text.unwrap();
        let name = job.src.as_ref().map(|u| u.to_string()).unwrap_or_else(|| {
            let d = doc.borrow();
            format!("{}#inline-{}", d.page.url, node.0)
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
                eval_classic(ctx, text)?;
            }
            Ok(())
        });
        doc.borrow_mut().current_script = None;
        if external {
            self.call_js(move |ctx| {
                let f: Function = ctx.globals().get("__rcScriptEvent")?;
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
                    let (status, url, ct, body, err) = match result {
                        Ok(r) => {
                            let text = raccoon_net::decode_text(&r.body, &r.content_type);
                            (r.status as u32, r.url.to_string(), r.content_type.clone(), text, None)
                        }
                        Err(e) => (0, String::new(), String::new(), String::new(), Some(e)),
                    };
                    self.call_js(move |ctx| {
                        let f: Function = ctx.globals().get("__rcFetchDone")?;
                        f.call::<_, ()>((id, status, url, ct, body, err))?;
                        Ok(())
                    });
                }
                Task::Event { target, kind, init } => {
                    self.call_js(move |ctx| {
                        let init: Value = ctx.json_parse(init)?;
                        let f: Function = ctx.globals().get("__rcDispatch")?;
                        f.call::<_, Value>((target, kind, init))?;
                        Ok(())
                    });
                }
                Task::Click { x, y, button, mods } => {
                    let target = self.doc.as_ref().and_then(|d| {
                        let d = d.borrow();
                        element_at(&d, x, y)
                    });
                    let mut allowed = true;
                    if let Some(t) = target {
                        let (sy, cx, cy) = (self.scroll_y, x, y);
                        let _ = sy;
                        let result = Rc::new(Cell::new(true));
                        let r2 = result.clone();
                        self.call_js(move |ctx| {
                            let f: Function = ctx.globals().get("__rcDispatch")?;
                            let p = (cx, cy, button, mods);
                            f.call::<_, Value>((t.0, "pointerdown", mouse_init(ctx, p, 1)?))?;
                            f.call::<_, Value>((t.0, "mousedown", mouse_init(ctx, p, 1)?))?;
                            f.call::<_, Value>((t.0, "pointerup", mouse_init(ctx, p, 0)?))?;
                            f.call::<_, Value>((t.0, "mouseup", mouse_init(ctx, p, 0)?))?;
                            let kind = if button == 1 { "auxclick" } else { "click" };
                            let ok: bool = f.call((t.0, kind, mouse_init(ctx, p, 0)?))?;
                            r2.set(ok);
                            Ok(())
                        });
                        allowed = result.get();
                    }
                    if allowed && self.js.is_some() {
                        self.default_click(x, y, button, mods);
                    } else if self.js.is_none() {
                        self.default_click(x, y, button, mods);
                    }
                }
                Task::Key { key, code, mods } => {
                    self.call_js(move |ctx| {
                        let f: Function = ctx.globals().get("__rcDispatch")?;
                        let o = Object::new(ctx.clone())?;
                        o.set("bubbles", true)?;
                        o.set("cancelable", true)?;
                        o.set("key", key.as_str())?;
                        o.set("code", code.as_str())?;
                        o.set("ctrlKey", mods.ctrl)?;
                        o.set("shiftKey", mods.shift)?;
                        o.set("altKey", mods.alt)?;
                        o.set("metaKey", mods.meta)?;
                        f.call::<_, Value>((-2, "keydown", o.clone()))?;
                        f.call::<_, Value>((-2, "keyup", o))?;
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
                        let f: Function = ctx.globals().get("__rcDispatch")?;
                        f.call::<_, Value>((-1, "popstate", o))?;
                        Ok(())
                    });
                }
                Task::HashChange => {
                    self.call_js(|ctx| {
                        let f: Function = ctx.globals().get("__rcDispatch")?;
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
                let f: Function = ctx.globals().get("__rcFireTimer")?;
                f.call::<_, ()>((id, repeating))?;
                Ok(())
            });
            if self.js.is_none() || self.is_frozen() {
                return;
            }
        }
    }

    /// Run one task in the sandbox: time limit, microtasks, error reporting.
    fn call_js<F>(&mut self, f: F)
    where
        F: for<'js> FnOnce(&Ctx<'js>) -> rquickjs::Result<()>,
    {
        let Some(js) = self.js.as_mut() else { return };
        let limit = Duration::from_secs(self.settings.js_time_limit_s.max(1) as u64);
        js.guard.deadline.set(Instant::now() + limit);
        js.guard.timed_out.set(false);
        let mut errors: Vec<String> = Vec::new();
        js.ctx.with(|ctx| {
            if let Err(e) = f(&ctx) {
                errors.push(describe_error(&ctx, e));
            }
        });
        // Microtasks (promise reactions) belong to the same task.
        loop {
            match js.rt.execute_pending_job() {
                Ok(true) => {}
                Ok(false) => break,
                Err(e) => {
                    let msg = e.0.with(|ctx| describe_error(&ctx, rquickjs::Error::Exception));
                    errors.push(msg);
                    if js.guard.timed_out.get() {
                        break;
                    }
                }
            }
        }
        let timed_out = js.guard.timed_out.get();
        js.guard.deadline.set(Instant::now() + Duration::from_secs(3600));
        let oom = errors.iter().any(|e| e.contains("out of memory"));
        if js_log_enabled() {
            for e in &errors {
                eprintln!("raccoon[js tab {}]: error: {e}", self.tab);
            }
        }
        if timed_out {
            js.timeouts += 1;
            eprintln!("raccoon: tab {}: a script ran longer than {}s and was stopped", self.tab, self.settings.js_time_limit_s);
        }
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

    fn flush_out(&mut self) {
        let Some(doc) = &self.doc else { return };
        let out = std::mem::take(&mut doc.borrow_mut().out);
        for u in out {
            if let Update::ScrollTo(y) = &u {
                self.scroll_y = *y;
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
                self.tasks.push_back(Task::Event {
                    target: n.0 as i64,
                    kind: "mousemove".into(),
                    init: format!("{{\"bubbles\":true,\"clientX\":{x},\"clientY\":{y}}}"),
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
            if self.js.is_some() {
                if let Some(o) = old {
                    self.tasks.push_back(Task::Event { target: o.0 as i64, kind: "mouseout".into(), init: "{\"bubbles\":true}".into() });
                }
                if let Some(n) = node {
                    self.tasks.push_back(Task::Event { target: n.0 as i64, kind: "mouseover".into(), init: "{\"bubbles\":true}".into() });
                }
            }
        }
        if link != self.hover_link {
            self.hover_link = link.clone();
            let pointer = link.is_some();
            self.send(Update::Hover { link, pointer });
        }
    }

    /// What a click does when script did not cancel it.
    fn default_click(&mut self, x: f32, y: f32, button: u8, mods: Mods) {
        let Some(doc) = self.doc.clone() else { return };
        let d = doc.borrow();
        let Some(mut n) = element_at(&d, x, y) else { return };
        // Walk up to a link or a submit button.
        loop {
            if let Some(e) = d.page.doc.element(n) {
                match e.name.as_str() {
                    "a" | "area" => {
                        if let Some(h) = e.attr("href") {
                            if let Some(code) = h.trim().strip_prefix("javascript:") {
                                let code = percent_decode(code);
                                drop(d);
                                self.call_js(move |ctx| {
                                    eval_classic(&ctx, code)?;
                                    Ok(())
                                });
                                return;
                            }
                            if let Some(url) = d.page.base.join(h.trim()).ok() {
                                let blank = e.attr("target").map_or(false, |t| t.eq_ignore_ascii_case("_blank"));
                                let new_tab = button == 1 || mods.ctrl || mods.meta || blank;
                                let referrer = Some(d.page.url.clone());
                                drop(d);
                                self.send(Update::Navigate { url, replace: false, new_tab, referrer });
                            }
                            return;
                        }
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

    fn submit_form(&mut self, form: NodeId, submitter: Option<NodeId>) {
        let Some(doc) = self.doc.clone() else { return };
        if self.js.is_some() {
            let ok = Rc::new(Cell::new(true));
            let o2 = ok.clone();
            self.call_js(move |ctx| {
                let f: Function = ctx.globals().get("__rcDispatch")?;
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
        let d = doc.borrow();
        let dom = &d.page.doc;
        let Some(fe) = dom.element(form) else { return };
        let method = fe.attr("method").unwrap_or("get").to_ascii_lowercase();
        let action = fe.attr("action").filter(|a| !a.trim().is_empty()).unwrap_or(d.page.url.as_str());
        let Ok(mut url) = d.page.base.join(action.trim()) else { return };
        let mut pairs: Vec<(String, String)> = Vec::new();
        for n in dom.descendants(form) {
            let Some(e) = dom.element(n) else { continue };
            let Some(name) = e.attr("name").filter(|s| !s.is_empty()) else { continue };
            if e.attr("disabled").is_some() {
                continue;
            }
            let value = d.form_values.get(&n).cloned();
            match e.name.as_str() {
                "input" => {
                    let ty = e.attr("type").unwrap_or("text").to_ascii_lowercase();
                    match ty.as_str() {
                        "checkbox" | "radio" => {
                            let checked = d.form_checked.get(&n).copied().unwrap_or(e.attr("checked").is_some());
                            if checked {
                                pairs.push((name.into(), e.attr("value").unwrap_or("on").into()));
                            }
                        }
                        "submit" | "image" | "button" | "reset" => {
                            if Some(n) == submitter {
                                pairs.push((name.into(), e.attr("value").unwrap_or("").into()));
                            }
                        }
                        "file" => {}
                        _ => pairs.push((name.into(), value.unwrap_or_else(|| e.attr("value").unwrap_or("").into()))),
                    }
                }
                "textarea" => pairs.push((name.into(), value.unwrap_or_else(|| dom.text_content(n)))),
                "select" => {
                    let opts: Vec<NodeId> = dom.descendants(n).into_iter().filter(|&o| dom.tag_name(o) == Some("option")).collect();
                    let sel = opts.iter().find(|&&o| dom.element(o).map_or(false, |e| e.attr("selected").is_some())).or(opts.first());
                    if let Some(&o) = sel {
                        let oe = dom.element(o).unwrap();
                        let v = oe.attr("value").map(str::to_owned).unwrap_or_else(|| dom.text_content(o).trim().to_owned());
                        pairs.push((name.into(), v));
                    }
                }
                "button" => {
                    if Some(n) == submitter {
                        pairs.push((name.into(), e.attr("value").unwrap_or("").into()));
                    }
                }
                _ => {}
            }
        }
        if method != "get" {
            eprintln!("raccoon: form method {method} is not supported yet; submitting with GET");
        }
        url.query_pairs_mut().clear().extend_pairs(pairs.iter().map(|(a, b)| (a.as_str(), b.as_str())));
        let referrer = Some(d.page.url.clone());
        drop(d);
        self.send(Update::Navigate { url, replace: false, new_tab: false, referrer });
    }

    /// Lay out, send a new frame to the UI and request newly needed images.
    fn publish(&mut self) {
        let Some(doc) = self.doc.clone() else { return };
        if let Some(l) = self.last_layout {
            if self.pending_images > 0 && l.elapsed() < RELAYOUT_INTERVAL {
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
        let list = Arc::new(list.clone());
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
        let nav = NavId { tab: self.tab, nav: self.nav };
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
            self.last_stats = Some(stats.clone());
            self.last_stats_at = Instant::now();
            self.send(Update::Stats(stats));
        }
    }
}

/// Run a classic script: global code, sloppy mode (like `<script>`).
fn eval_classic<'js>(ctx: &Ctx<'js>, src: String) -> rquickjs::Result<Value<'js>> {
    let mut opts = rquickjs::context::EvalOptions::default();
    opts.strict = false;
    opts.global = true;
    ctx.eval_with_options(src, opts)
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

fn computed_value(d: &mut Doc, node: NodeId, prop: &str) -> String {
    d.ensure_layout();
    let Some(s) = d.page.computed_style(node).cloned() else {
        return if prop == "display" { "none".into() } else { String::new() };
    };
    let mut rect = || d.page.element_rect(node);
    match prop {
        "display" => kebab(&format!("{:?}", s.display)),
        "position" => kebab(&format!("{:?}", s.position)),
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
        "overflow" | "overflow-x" | "overflow-y" => kebab(&format!("{:?}", s.overflow)),
        "box-sizing" => (if s.box_sizing_border { "border-box" } else { "content-box" }).into(),
        "width" => rect().map_or("auto".into(), |r| format!("{}px", r.w)),
        "height" => rect().map_or("auto".into(), |r| format!("{}px", r.h)),
        "transform" | "animation-name" | "filter" | "clip-path" => "none".into(),
        "pointer-events" => "auto".into(),
        "transition-duration" | "animation-duration" => "0s".into(),
        "line-height" => "normal".into(),
        "text-align" => kebab(&format!("{:?}", s.text_align)),
        "border-top-width" => format!("{}px", s.border_width[0]),
        "border-right-width" => format!("{}px", s.border_width[1]),
        "border-bottom-width" => format!("{}px", s.border_width[2]),
        "border-left-width" => format!("{}px", s.border_width[3]),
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

    // --- tree ---------------------------------------------------------
    def!("nodeType", |d, id: i64| -> i32 {
        match d.valid(id).map(|n| &d.page.doc.node(n).data) {
            Some(NodeData::Element(e)) if e.name == "#fragment" => 11,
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
            n = d.page.doc.node(x).parent;
        }
        false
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
        d.valid(id).map(|n| d.page.doc.descendants(n).into_iter().filter(|&x| x != n && d.page.doc.element(x).is_some()).map(|x| x.0).collect()).unwrap_or_default()
    });

    // --- creation & mutation -------------------------------------------
    def!("createElement", |d, name: String, _svg: bool| -> i64 {
        if !d.can_create() {
            return -1;
        }
        let name = if name.is_empty() { "unknown".to_string() } else { name.to_ascii_lowercase() };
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
    def!("insert", |d, parent: i64, child: i64, reference: i64| -> bool {
        let (Some(p), Some(c)) = (d.valid(parent), d.valid(child)) else { return false };
        let r = d.valid(reference);
        if r.map_or(false, |r| d.page.doc.node(r).parent != Some(p)) {
            return false;
        }
        let ok = d.page.doc.insert_before(p, c, r);
        if ok {
            d.changed(p);
            d.changed(c);
        }
        ok
    });
    def!("remove", |d, id: i64| -> () {
        if let Some(n) = d.valid(id) {
            if let Some(p) = d.page.doc.node(n).parent {
                d.page.doc.remove(n);
                d.changed(p);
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
        d.changed(n);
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
            d.changed(n);
            if d.page.doc.tag_name(n) == Some("link") {
                d.styles_changed = true;
            }
        }
    });
    def!("removeAttr", |d, id: i64, name: String| -> () {
        if let Some(n) = d.valid(id) {
            d.page.doc.remove_attr(n, &name);
            d.changed(n);
        }
    });
    def!("html", |d, id: i64, outer: bool| -> String { d.valid(id).map(|n| d.page.doc.serialize(n, outer)).unwrap_or_default() });
    def!("setHTML", |d, id: i64, html: String| -> () {
        let Some(n) = d.valid(id) else { return };
        if !d.can_create() {
            return;
        }
        let context = d.page.doc.tag_name(n).unwrap_or("div").to_owned();
        let (frag, root) = raccoon_engine::html::parse_fragment(&context, &html);
        for c in d.page.doc.node(n).children.clone() {
            d.page.doc.remove(c);
        }
        for c in frag.node(root).children.clone() {
            let imported = d.page.doc.import(&frag, c);
            d.page.doc.append(n, imported);
        }
        d.changed(n);
    });
    def!("parseDocument", |d, html: String| -> i64 {
        // A separate document for DOMParser/createHTMLDocument: parsed on
        // its own and imported under a detached root.
        if !d.can_create() {
            return -1;
        }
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
        let ctxname = d.page.doc.tag_name(parent).unwrap_or("body").to_owned();
        let (frag, root) = raccoon_engine::html::parse_fragment(&ctxname, &html);
        for c in frag.node(root).children.clone() {
            let imported = d.page.doc.import(&frag, c);
            d.page.doc.insert_before(parent, imported, reference);
        }
        d.changed(parent);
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
        match d.page.element_rect(n) {
            Some(r) => vec![r.x as f64, r.y as f64, r.w as f64, r.h as f64],
            None => vec![0.0; 4],
        }
    });
    def!("elementAt", |d, x: f64, y: f64| -> i64 {
        d.ensure_layout();
        element_at(&d, x as f32, y as f32).map_or(-1, |n| n.0 as i64)
    });
    def!("computed", |d, id: i64, prop: String| -> String {
        match d.valid(id) {
            Some(n) => computed_value(&mut d, n, &prop),
            None => String::new(),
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
                d.changed(n);
            }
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
            d.changed(n);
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
    def!("scrollTo", |d, y: f64| -> () {
        let max = (d.page.content_height - d.viewport.1).max(0.0);
        let y = (y as f32).clamp(0.0, max);
        d.scroll_y = y;
        d.out.push(Update::ScrollTo(y));
    });
    def!("now", |d| -> f64 { d.started.elapsed().as_secs_f64() * 1000.0 });
    def!("cookie", |d| -> String { raccoon_net::script_cookies(&d.page.url) });
    def!("setCookie", |d, c: String| -> () { raccoon_net::set_script_cookie(&d.page.url, &c) });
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
            d.out.push(Update::Navigate { url: u, replace, new_tab: false, referrer });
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
    def!("userAgent", |_d| -> String { raccoon_net::USER_AGENT.to_owned() });
    def!("platform", |_d| -> String {
        if cfg!(windows) {
            "Win32".into()
        } else if cfg!(target_os = "android") {
            "Linux aarch64".into()
        } else {
            "Linux x86_64".into()
        }
    });
    def!("touch", |_d| -> bool { cfg!(target_os = "android") });
    def!("dpr", |_d| -> f64 { 1.0 });
    def!("random", |_d| -> f64 {
        let mut b = [0u8; 8];
        let _ = getrandom::getrandom(&mut b);
        (u64::from_le_bytes(b) >> 11) as f64 / (1u64 << 53) as f64
    });
    def!("log", |d, level: i32, msg: String| -> () {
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
    def!("cssSupports", |_d, _cond: String| -> bool { true });
    def!("mediaMatches", |d, q: String| -> bool {
        let cv = raccoon_engine::css::parse_component_values(&q);
        let list = raccoon_engine::css::parse_media_query_list(&cv);
        list.matches(&raccoon_engine::css::MediaEnv { width: d.viewport.0, height: d.viewport.1, touch: cfg!(target_os = "android"), dark: false })
    });
    def!("urlParse", |d, url: String, base: Option<String>| -> NullOr<Vec<String>> {
        let _ = &d;
        let parsed = match base {
            Some(b) => Url::parse(&b).ok().and_then(|b| b.join(&url).ok()),
            None => Url::parse(&url).ok(),
        };
        NullOr(parsed.map(|u| {
            let port = u.port().map(|p| p.to_string()).unwrap_or_default();
            let origin = u.origin().ascii_serialization();
            vec![
                u.to_string(),
                format!("{}:", u.scheme()),
                u.username().to_owned(),
                u.password().unwrap_or("").to_owned(),
                u.host_str().unwrap_or("").to_owned(),
                port,
                u.path().to_owned(),
                u.query().filter(|q| !q.is_empty()).map(|q| format!("?{q}")).unwrap_or_default(),
                u.fragment().filter(|f| !f.is_empty()).map(|f| format!("#{f}")).unwrap_or_default(),
                if origin == "null" { "null".into() } else { origin },
            ]
        }))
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
    def!("rafRequest", |d| -> () { d.raf = true });

    // --- network ---------------------------------------------------------
    def!("fetchStart", |d, url: String, method: String, headers: Vec<Vec<String>>, body: Option<String>| -> i64 {
        let Ok(u) = d.page.base.join(&url) else { return -1 };
        if !matches!(u.scheme(), "http" | "https" | "data") {
            return -1;
        }
        if d.pending_fetches.len() >= 256 {
            return -1;
        }
        let id = d.next_id;
        d.next_id = d.next_id.wrapping_add(1).max(1);
        let req = raccoon_net::Request {
            url: u,
            method: if method.is_empty() { "GET".into() } else { method },
            headers: headers.into_iter().filter(|p| p.len() == 2).map(|mut p| (p.remove(0), p.remove(0))).collect(),
            body: body.map(String::into_bytes),
            dest: raccoon_net::Dest::Empty,
            referrer: Some(d.page.url.clone()),
        };
        if js_log_enabled() {
            let body = req.body.as_ref().map(|b| String::from_utf8_lossy(&b[..b.len().min(3000)]).into_owned()).unwrap_or_default();
            eprintln!("raccoon[js tab {}]: fetch {} {} {}", d.tab, req.method, req.url, body);
        }
        d.pending_fetches.insert(id);
        d.loader.fetch(d.nav_id(), id, req);
        id as i64
    });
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
                            d.loader.script(nav, src.clone(), Some(&referrer));
                            d.inserted.push(ScriptJob { node: n, src: Some(src), text: None, module: s.module, failed: false });
                            None
                        }
                        None => Some((n, s.text, s.module, d.current_script)),
                    }
                };
                if let Some((n, text, module, prev)) = inline {
                    dd.borrow_mut().current_script = Some(n);
                    let r = if module {
                        let name = format!("{}#inline-{}", dd.borrow().page.url, n.0);
                        declare_module(&ctx, &name, text).and_then(|m| m.eval()).map(|_| ())
                    } else {
                        eval_classic(&ctx, text).map(|_| ())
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
    let origin_of = |d: &Doc| match d.page.url.scheme() {
        "file" => "file://".to_string(),
        _ => d.page.url.origin().ascii_serialization(),
    };
    {
        let dd = doc.clone();
        let ss = session.clone();
        h.set(
            "storageGet",
            Function::new(ctx.clone(), move |kind: String, key: String| -> NullOr<String> {
                let o = origin_of(&dd.borrow());
                if kind == "local" {
                    let s = local_storage().lock().unwrap_or_else(|e| e.into_inner());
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
                    let mut s = local_storage().lock().unwrap_or_else(|e| e.into_inner());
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
                    if let Some(m) = local_storage().lock().unwrap_or_else(|e| e.into_inner()).get_mut(&o) {
                        m.remove(&key);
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
                    local_storage().lock().unwrap_or_else(|e| e.into_inner()).remove(&o);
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
                    local_storage().lock().unwrap_or_else(|e| e.into_inner()).get(&o).map(|m| m.keys().cloned().collect()).unwrap_or_default()
                } else {
                    ss.borrow().get(&o).map(|m| m.keys().cloned().collect()).unwrap_or_default()
                }
            })?,
        )?;
    }

    ctx.globals().set("__rc", h)?;
    Ok(())
}
