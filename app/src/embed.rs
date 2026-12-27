// SPDX-License-Identifier: AGPL-3.0-or-later
//! A page inside another program (a game's HUD, a tool's panel): drawn into a picture with its transparency kept,
//! for that program to lay over what it draws itself. The program serves the page's files (raccoon_net::app_files),
//! hands it the user's input, and talks with its scripts through a bridge: a script of the program's, run before any
//! of the page's, that evaluates to a function `(post) => receive`. `post(text)` reaches the program
//! ([`View::message`]); `receive(text)` is called with what the program sends ([`View::send`]).
//!
//! Everything runs on threads of its own: a slow page never holds the program up, it only shows later.

use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, RwLock};
use std::thread::JoinHandle;
use std::time::Duration;

use raccoon_engine::scroll::ScrollRegion;
use raccoon_engine::{Color, DisplayList, FontContext, Rect};
use raccoon_gfx::soft::SoftRenderer;
use raccoon_gfx::{Placement, Renderer, RgbaImage, SceneBuilder};
use raccoon_net::Url;

use crate::content::{Cmd, ContentHandle, Mods, Update};
use crate::loader::{LoadEvent, Loader};
use crate::settings::{PrivacyLevel, Settings};

static BRIDGE: RwLock<Option<Arc<str>>> = RwLock::new(None);

/// The bridge script for a page, if it is the embedding program's own.
pub(crate) fn bridge_for(url: &Url) -> Option<Arc<str>> {
    raccoon_net::app_files::is_app(url).then(|| BRIDGE.read().unwrap_or_else(|e| e.into_inner()).clone()).flatten()
}

/// The host its pages are on.
pub const HOST: &str = "app.localhost";
const ORIGIN: &str = "https://app.localhost";

pub enum Input {
    Resize { width: u32, height: u32, scale: f32 },
    PointerMove { x: f32, y: f32 },
    PointerLeave,
    MouseDown { button: u8, mods: Mods },
    MouseUp { button: u8, mods: Mods },
    Wheel { dy: f32 },
    Key { key: String, code: String, mods: Mods, text: Option<String> },
    Send(String),
    Open(String),
}

enum Ev {
    Load(LoadEvent),
    Up(Update),
    In(Input),
    Quit,
}

/// A picture of the page: RGBA8, rows from the top, alpha premultiplied.
#[derive(Default)]
pub struct Picture {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
    /// Counts up with each new one.
    pub serial: u64,
}

#[derive(Default)]
struct Shared {
    picture: Mutex<Picture>,
    messages: Mutex<VecDeque<String>>,
    /// The pointer is over something to press.
    pointer: AtomicBool,
    /// A text field has the keyboard.
    editing: AtomicBool,
}

pub struct View {
    tx: Sender<Ev>,
    shared: Arc<Shared>,
    thread: Option<JoinHandle<()>>,
}

pub struct Options {
    pub width: u32,
    pub height: u32,
    /// Device pixels a CSS pixel.
    pub scale: f32,
    /// The page to open: a path among the program's files.
    pub page: String,
    pub bridge: String,
    pub files: raccoon_net::app_files::Provider,
}

fn size(width: u32, height: u32, scale: f32) -> (u32, u32, f32) {
    (width.clamp(1, 8192), height.clamp(1, 8192), if scale.is_finite() { scale.clamp(0.25, 8.0) } else { 1.0 })
}

fn page_url(path: &str) -> Option<Url> {
    let u = Url::parse(ORIGIN).ok()?.join(path.trim_start_matches('/')).ok()?;
    raccoon_net::app_files::is_app(&u).then_some(u)
}

impl View {
    pub fn open(o: Options) -> View {
        raccoon_net::app_files::set(HOST, o.files.clone());
        *BRIDGE.write().unwrap_or_else(|e| e.into_inner()) = Some(o.bridge.as_str().into());
        let (tx, rx) = channel::<Ev>();
        let shared = Arc::new(Shared::default());
        let (s2, t2) = (shared.clone(), tx.clone());
        let thread = std::thread::Builder::new()
            .name("raccoon-view".into())
            .spawn(move || run(o, t2, rx, &s2))
            .expect("spawn view thread");
        View { tx, shared, thread: Some(thread) }
    }

    pub fn input(&self, i: Input) {
        let _ = self.tx.send(Ev::In(i));
    }
    pub fn send(&self, text: &str) {
        self.input(Input::Send(text.to_owned()));
    }
    /// The next message from the page.
    pub fn message(&self) -> Option<String> {
        self.shared.messages.lock().unwrap_or_else(|e| e.into_inner()).pop_front()
    }
    /// The page as it looks now, if that is not picture `seen`.
    pub fn picture<R>(&self, seen: u64, f: impl FnOnce(&Picture) -> R) -> Option<R> {
        let p = self.shared.picture.lock().unwrap_or_else(|e| e.into_inner());
        (p.serial != seen).then(|| f(&p))
    }
    pub fn over_link(&self) -> bool {
        self.shared.pointer.load(Ordering::Relaxed)
    }
    pub fn editing(&self) -> bool {
        self.shared.editing.load(Ordering::Relaxed)
    }
}

impl Drop for View {
    fn drop(&mut self) {
        let _ = self.tx.send(Ev::Quit);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// What the program's pages keep in localStorage.
pub fn storage() -> HashMap<String, String> {
    crate::content::stored(ORIGIN)
}
pub fn set_storage(items: HashMap<String, String>) {
    crate::content::set_stored(ORIGIN, items);
}

/// The page as the view's thread has it.
struct State {
    width: u32,
    height: u32,
    scale: f32,
    nav: u64,
    list: Option<Arc<DisplayList>>,
    page_height: f32,
    scroll: f32,
    scrollers: Vec<ScrollRegion>,
    images: HashMap<String, Arc<RgbaImage>>,
    mouse: (f32, f32),
    dirty: bool,
}

fn run(o: Options, tx: Sender<Ev>, rx: std::sync::mpsc::Receiver<Ev>, shared: &Shared) {
    // (never the user's browser's settings: the program's page is its own)
    let mut settings = Settings::default();
    settings.freeze_background_tabs = false;
    settings.privacy = PrivacyLevel::Regular;
    settings.save_form_data = false;
    settings.webgl = false;
    settings.apply_global();
    let t = tx.clone();
    let loader = Arc::new(Loader::new(4, Arc::new(move |e| {
        let _ = t.send(Ev::Load(e));
    })));
    let t = tx;
    let content = ContentHandle::spawn(1, loader, settings, Arc::new(move |_, u| {
        let _ = t.send(Ev::Up(u));
    }), true, false);
    let (width, height, scale) = size(o.width, o.height, o.scale);
    let mut s = State { width, height, scale, nav: 0, list: None, page_height: 0.0, scroll: 0.0, scrollers: Vec::new(), images: HashMap::new(), mouse: (-1.0, -1.0), dirty: false };
    s.viewport(&content);
    s.open(&content, page_url(&o.page));

    let mut fonts = FontContext::new();
    let mut scene = SceneBuilder::new();
    let mut soft = SoftRenderer::new(width, height);
    loop {
        // Everything that has arrived, then one picture of it.
        let mut next = match rx.recv_timeout(Duration::from_millis(250)) {
            Ok(e) => Some(e),
            Err(RecvTimeoutError::Timeout) => None,
            Err(RecvTimeoutError::Disconnected) => return,
        };
        while let Some(ev) = next {
            match ev {
                Ev::Quit => return,
                Ev::Load(ev) => {
                    if let LoadEvent::Image { id, url, image: Some(img), .. } = &ev {
                        if id.nav == s.nav {
                            s.images.insert(url.to_string(), img.clone());
                            s.dirty = true;
                        }
                    }
                    content.send(Cmd::Load(ev));
                }
                Ev::Up(u) => s.update(u, &content, shared),
                Ev::In(i) => s.input(i, &content),
            }
            next = rx.try_recv().ok();
        }
        if s.dirty {
            s.dirty = false;
            if s.draw(&mut fonts, &mut scene, &mut soft) {
                let mut p = shared.picture.lock().unwrap_or_else(|e| e.into_inner());
                p.width = s.width;
                p.height = s.height;
                std::mem::swap(&mut p.pixels, &mut soft.pixels);
                p.serial += 1;
                // (the last picture's memory, for the next one)
                let want = (s.width * s.height * 4) as usize;
                soft.pixels.resize(want, 0);
            }
        }
    }
}

impl State {
    fn css(&self) -> (f32, f32) {
        (self.width as f32 / self.scale, self.height as f32 / self.scale)
    }

    fn viewport(&self, content: &ContentHandle) {
        let (w, h) = self.css();
        content.send(Cmd::Viewport { w, h });
    }

    fn open(&mut self, content: &ContentHandle, url: Option<Url>) {
        let Some(url) = url else { return };
        self.nav += 1;
        self.images.clear();
        self.scrollers.clear();
        self.scroll = 0.0;
        content.send(Cmd::Navigate { nav: self.nav, url, referrer: None, post: None });
    }

    fn update(&mut self, u: Update, content: &ContentHandle, shared: &Shared) {
        match u {
            Update::Frame { nav, list, height } if nav == self.nav => {
                self.list = Some(list);
                self.page_height = height;
                self.dirty = true;
            }
            Update::MediaFrame { nav, key, image } if nav == self.nav => {
                self.images.insert(key.to_string(), image);
                self.dirty = true;
            }
            Update::Embed(text) => {
                let mut m = shared.messages.lock().unwrap_or_else(|e| e.into_inner());
                if m.len() < 4096 {   // (a page in a loop must not eat the memory)
                    m.push_back(text);
                }
            }
            // Only within the program's own files.
            Update::Navigate { url, .. } if raccoon_net::app_files::is_app(&url) => self.open(content, Some(url)),
            Update::Navigate { url, .. } => eprintln!("raccoon: the page may not go to {url}"),
            Update::Tell(crate::permissions::Tell::Ask(a)) => a.answer(false),
            Update::Hover { pointer, .. } => shared.pointer.store(pointer, Ordering::Relaxed),
            Update::Editing(e) => shared.editing.store(e, Ordering::Relaxed),
            Update::Scrollers(r) => self.scrollers = r,
            Update::ScrollTo(y) => {
                self.scroll = y.clamp(0.0, (self.page_height - self.css().1).max(0.0));
                self.dirty = true;
            }
            // There is no window for a drop-down here: each press goes to the next option.
            Update::SelectPopup { node, items, selected, .. } if !items.is_empty() => {
                content.send(Cmd::SelectChoose { node, option: selected.map_or(0, |i| (i + 1) % items.len()), toggle: false });
            }
            Update::Stats(st) => {
                if let crate::content::JsState::Stopped(why) = &st.state {
                    eprintln!("raccoon: scripts stopped: {why}");
                }
            }
            _ => {}
        }
    }

    fn input(&mut self, i: Input, content: &ContentHandle) {
        let (x, y) = self.mouse;
        match i {
            Input::Resize { width, height, scale } => {
                let new = size(width, height, scale);
                if new != (self.width, self.height, self.scale) {
                    (self.width, self.height, self.scale) = new;
                    self.viewport(content);
                    self.dirty = true;
                }
            }
            Input::PointerMove { x, y } => {
                self.mouse = (x / self.scale, y / self.scale);
                content.send(Cmd::PointerMove { x: self.mouse.0, y: self.mouse.1 });
            }
            Input::PointerLeave => content.send(Cmd::PointerLeave),
            Input::MouseDown { button, mods } => content.send(Cmd::MouseDown { x, y, button, mods }),
            Input::MouseUp { button, mods } => content.send(Cmd::Click { x, y, button, mods }),
            Input::Wheel { dy } => self.wheel(dy, content),
            Input::Key { key, code, mods, text } => content.send(Cmd::Key { key, code, mods, text }),
            Input::Send(text) => content.send(Cmd::Embed(text)),
            Input::Open(path) => self.open(content, page_url(&path)),
        }
    }

    /// The innermost box under the pointer that can still scroll takes the wheel, or else the page.
    fn wheel(&mut self, dy: f32, content: &ContentHandle) {
        let (x, y) = self.mouse;
        let scroll = self.scroll;
        if let Some(r) = self.scrollers.iter_mut().rev().find(|r| r.rect.contains(x, if r.fixed { y } else { y + scroll }) && r.can_scroll(0.0, dy)) {
            let to = (r.y + dy).clamp(0.0, r.max_y);
            content.send(Cmd::ScrollBox { node: r.node.0 as i64, dx: 0.0, dy: to - r.y });
            r.y = to;
            return;
        }
        let to = (scroll + dy).clamp(0.0, (self.page_height - self.css().1).max(0.0));
        if to != scroll {
            self.scroll = to;
            self.dirty = true;
            content.send(Cmd::Scroll(to));
        }
    }

    fn draw(&self, fonts: &mut FontContext, scene: &mut SceneBuilder, soft: &mut SoftRenderer) -> bool {
        let Some(list) = &self.list else { return false };
        fonts.sync();
        // What the page leaves open stays open. (Premultiplied, as all of the picture.)
        let bg = list.background;
        let under = |c: u8| (c as u32 * bg.a as u32 / 255) as u8;
        let clear = if list.clear { Color::TRANSPARENT } else { Color { r: under(bg.r), g: under(bg.g), b: under(bg.b), a: bg.a } };
        let place = || Placement { origin: (0.0, 0.0), clip: Rect::new(0.0, 0.0, self.width as f32, self.height as f32), scroll_y: self.scroll, scale: self.scale };
        for _ in 0..5 {
            scene.begin(self.width, self.height, clear);
            scene.draw_list(&list.items, place(), fonts, &self.images);
            if !scene.overflowed() {
                break;
            }
            scene.atlas.clear();
        }
        soft.render(&scene.frame, &mut scene.atlas).is_ok()
    }
}
