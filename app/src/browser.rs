// SPDX-License-Identifier: AGPL-3.0-or-later
//! The windowed browser: tabs, history, the native UI and input handling.
//!
//! The UI is not a web page. It is drawn directly with the renderer's own
//! primitives, like the page content.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Instant;

use raccoon_engine::font::{FaceId, FaceStyle};
use raccoon_engine::{Color, DisplayList, FontContext, Rect};
use raccoon_gfx::{Placement, Renderer, RgbaImage, SceneBuilder};
use raccoon_net::Url;
use winit::application::ApplicationHandler;
use winit::dpi::LogicalSize;
use winit::event::{ElementState, MouseButton, MouseScrollDelta, StartCause, TouchPhase, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoopProxy};
use winit::keyboard::{Key, ModifiersState, NamedKey};
use winit::window::{CursorIcon, Window, WindowId};

use crate::content::{Cmd, ContentHandle, JsState, JsStats, Mods, Update};
use crate::loader::{LoadEvent, Loader};
use crate::settings::{self, Settings};

pub enum UserEvent {
    Load(LoadEvent),
    Content { tab: u64, update: Update },
}

// Logical-pixel UI metrics.
const TAB_H: f32 = 36.0;
const TOOLBAR_H: f32 = 46.0;
const CHROME_H: f32 = TAB_H + TOOLBAR_H;
const SCROLLBAR_W: f32 = 10.0;
const UI_FONT: f32 = 13.5;
const SETTINGS_URL: &str = "about:settings";

mod theme {
    use raccoon_engine::Color;
    pub const STRIP: Color = Color::rgb(0xe9, 0xe7, 0xf0);
    pub const TAB_ACTIVE: Color = Color::rgb(0xff, 0xff, 0xff);
    pub const TAB_HOVER: Color = Color::rgb(0xf4, 0xf3, 0xf8);
    pub const TOOLBAR: Color = Color::rgb(0xff, 0xff, 0xff);
    pub const BORDER: Color = Color::rgb(0xd6, 0xd3, 0xdf);
    pub const FIELD: Color = Color::rgb(0xf0, 0xef, 0xf5);
    pub const FIELD_FOCUS: Color = Color::rgb(0xff, 0xff, 0xff);
    pub const TEXT: Color = Color::rgb(0x1f, 0x23, 0x30);
    pub const MUTED: Color = Color::rgb(0x6a, 0x70, 0x80);
    pub const DISABLED: Color = Color::rgb(0xb4, 0xb6, 0xc0);
    pub const ACCENT: Color = Color::rgb(0x6b, 0x5b, 0x95);
    pub const SELECTION: Color = Color::rgba(0x6b, 0x5b, 0x95, 0x55);
    pub const HOVER: Color = Color::rgba(0x1f, 0x23, 0x30, 0x14);
    pub const SCROLL_THUMB: Color = Color::rgba(0x1f, 0x23, 0x30, 0x60);
    pub const STATUS_BG: Color = Color::rgba(0xf7, 0xf6, 0xfa, 0xf0);
    pub const PAGE_BG: Color = Color::rgb(0xf6, 0xf5, 0xf9);
}

struct HistEntry {
    url: Url,
    scroll: f32,
    /// The navigation that loaded the document this entry belongs to;
    /// entries sharing it are traversed without reloading.
    doc: u64,
    /// history.pushState state, as JSON.
    state: Option<String>,
}

struct Frame {
    list: Arc<DisplayList>,
    height: f32,
}

struct Tab {
    id: u64,
    nav: u64,
    history: Vec<HistEntry>,
    pos: usize,
    content: ContentHandle,
    frame: Option<Frame>,
    images: HashMap<String, Arc<RgbaImage>>,
    images_nav: u64,
    loading: bool,
    load_started: Instant,
    title: String,
    scroll_y: f32,
    restore_scroll: Option<f32>,
    hover_link: Option<Url>,
    pointer: bool,
    js: Option<JsStats>,
}

impl Tab {
    fn url(&self) -> Option<&Url> {
        self.history.get(self.pos).map(|h| &h.url)
    }

    /// Showing the native settings page instead of web content.
    fn is_settings(&self) -> bool {
        self.url().map_or(false, |u| u.as_str() == SETTINGS_URL)
    }

    fn content_height(&self) -> f32 {
        self.frame.as_ref().map_or(0.0, |f| f.height)
    }
}

/// Clickable controls on the native settings page.
#[derive(Debug, Clone, Copy, PartialEq)]
enum SettingsAction {
    ToggleJs,
    MemoryDown,
    MemoryUp,
    TimeDown,
    TimeUp,
    ToggleFreeze,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Hit {
    Tab(usize),
    CloseTab(usize),
    NewTab,
    Back,
    Forward,
    Reload,
    Address,
    Scrollbar,
    Content,
    None,
}

#[derive(Default)]
struct TextField {
    text: String,
    caret: usize, // in chars
    all_selected: bool,
    focused: bool,
}

impl TextField {
    fn byte_at(&self, ci: usize) -> usize {
        self.text.char_indices().nth(ci).map_or(self.text.len(), |(b, _)| b)
    }
    fn len(&self) -> usize {
        self.text.chars().count()
    }
    fn set(&mut self, s: &str) {
        self.text = s.to_owned();
        self.caret = self.len();
        self.all_selected = false;
    }
    fn insert(&mut self, s: &str) {
        if self.all_selected {
            self.text.clear();
            self.caret = 0;
            self.all_selected = false;
        }
        let b = self.byte_at(self.caret);
        let clean: String = s.chars().filter(|c| !c.is_control()).collect();
        self.text.insert_str(b, &clean);
        self.caret += clean.chars().count();
    }
    fn backspace(&mut self) {
        if self.all_selected {
            self.set("");
            return;
        }
        if self.caret > 0 {
            let b0 = self.byte_at(self.caret - 1);
            let b1 = self.byte_at(self.caret);
            self.text.replace_range(b0..b1, "");
            self.caret -= 1;
        }
    }
    fn delete(&mut self) {
        if self.all_selected {
            self.set("");
            return;
        }
        if self.caret < self.len() {
            let b0 = self.byte_at(self.caret);
            let b1 = self.byte_at(self.caret + 1);
            self.text.replace_range(b0..b1, "");
        }
    }
}

struct Gpu {
    // Declaration order is drop order: the renderer must go before the window.
    renderer: Box<dyn Renderer>,
    window: Arc<Window>,
}

pub struct Browser {
    proxy: EventLoopProxy<UserEvent>,
    loader: Arc<Loader>,
    settings: Settings,
    settings_hits: Vec<(Rect, SettingsAction)>,
    gpu: Option<Gpu>,
    fonts: FontContext,
    ui_face: FaceId,
    ui_bold: FaceId,
    scene: SceneBuilder,
    tabs: Vec<Tab>,
    active: usize,
    next_tab_id: u64,
    address: TextField,
    mouse: (f32, f32),
    hover: Hit,
    hover_link: Option<Url>,
    modifiers: ModifiersState,
    scale: f32,
    size: (u32, u32),
    drag_scroll: Option<f32>,
    touch: Option<(u64, f32, f32, bool)>,
    start_url: Url,
    cursor: CursorIcon,
    last_title: String,
    renderer_logged: bool,
    #[cfg(not(target_os = "android"))]
    clipboard: Option<arboard::Clipboard>,
    #[cfg(target_os = "android")]
    pub android_app: Option<winit::platform::android::activity::AndroidApp>,
}

impl Browser {
    pub fn new(proxy: EventLoopProxy<UserEvent>, start_url: Url) -> Browser {
        let p2 = proxy.clone();
        let loader = Arc::new(Loader::new(
            8,
            Arc::new(move |e| {
                let _ = p2.send_event(UserEvent::Load(e));
            }),
        ));
        let mut fonts = FontContext::new();
        let fams = ["system-ui".to_string(), "sans-serif".to_string()];
        let ui_face = fonts.resolve(&fams, FaceStyle { bold: false, italic: false });
        let ui_bold = fonts.resolve(&fams, FaceStyle { bold: true, italic: false });
        Browser {
            proxy,
            loader,
            settings: Settings::load(),
            settings_hits: Vec::new(),
            gpu: None,
            fonts,
            ui_face,
            ui_bold,
            scene: SceneBuilder::new(),
            tabs: Vec::new(),
            active: 0,
            next_tab_id: 1,
            address: TextField::default(),
            mouse: (0.0, 0.0),
            hover: Hit::None,
            hover_link: None,
            modifiers: ModifiersState::empty(),
            scale: 1.0,
            size: (1, 1),
            drag_scroll: None,
            touch: None,
            start_url,
            cursor: CursorIcon::Default,
            last_title: String::new(),
            renderer_logged: false,
            #[cfg(not(target_os = "android"))]
            clipboard: arboard::Clipboard::new().ok(),
            #[cfg(target_os = "android")]
            android_app: None,
        }
    }

    // ------------------------------------------------------------------
    // Geometry
    // ------------------------------------------------------------------

    fn s(&self, v: f32) -> f32 {
        v * self.scale
    }

    fn content_rect(&self) -> Rect {
        let top = self.s(CHROME_H).round();
        Rect::new(0.0, top, self.size.0 as f32, (self.size.1 as f32 - top).max(0.0))
    }

    /// Viewport size in CSS pixels.
    fn viewport_css(&self) -> (f32, f32) {
        let c = self.content_rect();
        (c.w / self.scale, c.h / self.scale)
    }

    fn tab_rects(&self) -> Vec<Rect> {
        let n = self.tabs.len().max(1) as f32;
        let avail = self.size.0 as f32 - self.s(8.0 + 40.0);
        let w = (avail / n).min(self.s(240.0)).max(self.s(60.0));
        (0..self.tabs.len())
            .map(|i| Rect::new(self.s(8.0) + i as f32 * w, self.s(6.0), w - self.s(4.0), self.s(TAB_H - 6.0)))
            .collect()
    }

    fn new_tab_rect(&self) -> Rect {
        let rects = self.tab_rects();
        let x = rects.last().map_or(self.s(8.0), |r| r.right() + self.s(4.0));
        Rect::new(x, self.s(8.0), self.s(28.0), self.s(24.0))
    }

    fn close_rect(&self, tab: Rect) -> Rect {
        let sz = self.s(20.0);
        Rect::new(tab.right() - sz - self.s(6.0), tab.y + (tab.h - sz) / 2.0, sz, sz)
    }

    fn button_rect(&self, i: usize) -> Rect {
        let sz = self.s(32.0);
        Rect::new(self.s(8.0) + i as f32 * self.s(36.0), self.s(TAB_H) + (self.s(TOOLBAR_H) - sz) / 2.0, sz, sz)
    }

    fn address_rect(&self) -> Rect {
        let x = self.s(8.0 + 3.0 * 36.0 + 6.0);
        let h = self.s(32.0);
        Rect::new(x, self.s(TAB_H) + (self.s(TOOLBAR_H) - h) / 2.0, (self.size.0 as f32 - x - self.s(10.0)).max(10.0), h)
    }

    fn scrollbar(&self) -> Option<(Rect, Rect)> {
        let tab = self.tabs.get(self.active)?;
        if tab.is_settings() {
            return None;
        }
        let (_, vh) = self.viewport_css();
        let total = tab.content_height();
        if total <= vh + 1.0 {
            return None;
        }
        let c = self.content_rect();
        let track = Rect::new(c.right() - self.s(SCROLLBAR_W), c.y, self.s(SCROLLBAR_W), c.h);
        let th = (c.h * vh / total).max(self.s(24.0));
        let ty = c.y + (c.h - th) * (tab.scroll_y / (total - vh)).clamp(0.0, 1.0);
        Some((track, Rect::new(track.x + self.s(2.0), ty, self.s(SCROLLBAR_W - 4.0), th)))
    }

    fn hit(&self, x: f32, y: f32) -> Hit {
        if y < self.s(TAB_H) {
            for (i, r) in self.tab_rects().iter().enumerate() {
                if r.contains(x, y) {
                    if self.close_rect(*r).contains(x, y) {
                        return Hit::CloseTab(i);
                    }
                    return Hit::Tab(i);
                }
            }
            if self.new_tab_rect().contains(x, y) {
                return Hit::NewTab;
            }
            return Hit::None;
        }
        if y < self.s(CHROME_H) {
            for (i, h) in [Hit::Back, Hit::Forward, Hit::Reload].into_iter().enumerate() {
                if self.button_rect(i).contains(x, y) {
                    return h;
                }
            }
            if self.address_rect().contains(x, y) {
                return Hit::Address;
            }
            return Hit::None;
        }
        if let Some((track, _)) = self.scrollbar() {
            if track.contains(x, y) {
                return Hit::Scrollbar;
            }
        }
        Hit::Content
    }

    // ------------------------------------------------------------------
    // Tabs & navigation
    // ------------------------------------------------------------------

    fn open_tab(&mut self, url: Url, activate: bool) {
        self.open_tab_from(url, activate, None);
    }

    fn open_tab_from(&mut self, url: Url, activate: bool, referrer: Option<Url>) {
        let id = self.next_tab_id;
        self.next_tab_id += 1;
        let proxy = self.proxy.clone();
        let sink: crate::content::UpdateSink = Arc::new(move |tab, update| {
            let _ = proxy.send_event(UserEvent::Content { tab, update });
        });
        let frozen = self.settings.freeze_background_tabs && !activate;
        let content = ContentHandle::spawn(id, self.loader.clone(), self.settings.clone(), sink, activate, frozen);
        let (vw, vh) = self.viewport_css();
        content.send(Cmd::Viewport { w: vw, h: vh });
        self.tabs.push(Tab {
            id,
            nav: 0,
            history: Vec::new(),
            pos: 0,
            content,
            frame: None,
            images: HashMap::new(),
            images_nav: 0,
            loading: false,
            load_started: Instant::now(),
            title: "New Tab".into(),
            scroll_y: 0.0,
            restore_scroll: None,
            hover_link: None,
            pointer: false,
            js: None,
        });
        let idx = self.tabs.len() - 1;
        self.navigate_from(idx, url, true, referrer);
        if activate {
            self.activate(idx);
        }
    }

    /// Make a tab the visible one; others are hidden (and frozen if set).
    fn activate(&mut self, idx: usize) {
        if idx >= self.tabs.len() {
            return;
        }
        let old = self.active;
        self.active = idx;
        if old != idx {
            if let Some(t) = self.tabs.get(old) {
                t.content.send(Cmd::Visible(false));
                t.content.send(Cmd::PointerLeave);
            }
        }
        self.tabs[idx].content.send(Cmd::Visible(true));
        self.apply_freeze();
        self.sync_address();
        self.request_redraw();
    }

    fn apply_freeze(&self) {
        for (i, t) in self.tabs.iter().enumerate() {
            t.content.set_frozen(self.settings.freeze_background_tabs && i != self.active);
        }
    }

    fn close_tab(&mut self, idx: usize, event_loop: &ActiveEventLoop) {
        if idx >= self.tabs.len() {
            return;
        }
        // Dropping the handle stops the tab's content thread and sandbox.
        self.tabs.remove(idx);
        if self.tabs.is_empty() {
            event_loop.exit();
            return;
        }
        if self.active >= self.tabs.len() || (self.active > idx) {
            self.active = self.active.saturating_sub(1);
        }
        let a = self.active.min(self.tabs.len() - 1);
        self.active = usize::MAX;
        self.activate(a);
        // Release glyphs/images of the closed tab from the atlas eventually.
        self.scene.atlas.clear();
    }

    fn sync_address(&mut self) {
        let url = self.tabs.get(self.active).and_then(|t| t.url()).map(|u| display_url(u)).unwrap_or_default();
        self.address.set(&url);
        self.address.focused = false;
        if self.tabs.get(self.active).and_then(|t| t.url()).map_or(false, |u| u.as_str() == "about:home") {
            self.address.set("");
        }
    }

    /// Navigate from the address bar or browser UI (no referrer).
    fn navigate(&mut self, idx: usize, url: Url, push: bool) {
        self.navigate_from(idx, url, push, None);
    }

    fn navigate_from(&mut self, idx: usize, url: Url, push: bool, referrer: Option<Url>) {
        let Some(tab) = self.tabs.get_mut(idx) else { return };
        let cur_doc = tab.history.get(tab.pos).map(|h| h.doc);
        // Same-document fragment navigation.
        if let (Some(cur), Some(_)) = (tab.url().cloned(), url.fragment()) {
            let mut a = cur.clone();
            a.set_fragment(None);
            let mut b = url.clone();
            b.set_fragment(None);
            if a == b && tab.frame.is_some() && !tab.is_settings() {
                if push {
                    if let Some(h) = tab.history.get_mut(tab.pos) {
                        h.scroll = tab.scroll_y;
                    }
                    tab.history.truncate(tab.pos + 1);
                    tab.history.push(HistEntry { url: url.clone(), scroll: 0.0, doc: cur_doc.unwrap_or(tab.nav), state: None });
                    tab.pos = tab.history.len() - 1;
                }
                tab.content.send(Cmd::Fragment(url));
                if idx == self.active {
                    self.sync_address();
                }
                self.request_redraw();
                return;
            }
        }
        tab.nav += 1;
        if push {
            if let Some(h) = tab.history.get_mut(tab.pos) {
                h.scroll = tab.scroll_y;
            }
            if !tab.history.is_empty() {
                tab.history.truncate(tab.pos + 1);
            }
            tab.history.push(HistEntry { url: url.clone(), scroll: 0.0, doc: tab.nav, state: None });
            tab.pos = tab.history.len() - 1;
            tab.restore_scroll = None;
        } else if let Some(h) = tab.history.get_mut(tab.pos) {
            h.url = url.clone();
            h.doc = tab.nav;
        }
        if url.as_str() == SETTINGS_URL {
            // Native page: nothing to load.
            tab.loading = false;
            tab.title = "Settings".into();
            tab.hover_link = None;
            if idx == self.active {
                self.sync_address();
            }
            self.request_redraw();
            return;
        }
        tab.loading = true;
        tab.load_started = Instant::now();
        tab.content.send(Cmd::Navigate { nav: tab.nav, url, referrer });
        self.request_redraw();
    }

    fn go(&mut self, idx: usize, delta: isize) {
        let Some(tab) = self.tabs.get_mut(idx) else { return };
        let np = tab.pos as isize + delta;
        if np < 0 || np as usize >= tab.history.len() {
            return;
        }
        let from_doc = tab.history[tab.pos].doc;
        let from_settings = tab.is_settings();
        if let Some(h) = tab.history.get_mut(tab.pos) {
            h.scroll = tab.scroll_y;
        }
        tab.pos = np as usize;
        let entry = &tab.history[tab.pos];
        let url = entry.url.clone();
        if entry.doc == from_doc && !from_settings && url.as_str() != SETTINGS_URL && tab.frame.is_some() {
            // Same document: popstate instead of a reload.
            let state = entry.state.clone();
            tab.scroll_y = entry.scroll;
            tab.content.send(Cmd::Scroll(tab.scroll_y));
            tab.content.send(Cmd::PopState { url, state });
        } else {
            tab.restore_scroll = Some(entry.scroll);
            self.navigate(idx, url, false);
        }
        if idx == self.active {
            self.sync_address();
        }
        self.request_redraw();
    }

    fn reload(&mut self) {
        let idx = self.active;
        if let Some(tab) = self.tabs.get_mut(idx) {
            if let Some(url) = tab.url().cloned() {
                tab.restore_scroll = Some(tab.scroll_y);
                self.navigate(idx, url, false);
            }
        }
    }

    fn tab_by_id(&self, id: u64) -> Option<usize> {
        self.tabs.iter().position(|t| t.id == id)
    }

    fn on_load(&mut self, ev: LoadEvent) {
        let id = match &ev {
            LoadEvent::Document { id, .. }
            | LoadEvent::Stylesheet { id, .. }
            | LoadEvent::Image { id, .. }
            | LoadEvent::Script { id, .. }
            | LoadEvent::Fetch { id, .. } => *id,
        };
        let Some(i) = self.tab_by_id(id.tab) else { return };
        let tab = &mut self.tabs[i];
        if id.nav != tab.nav {
            return;
        }
        if let LoadEvent::Image { url, image: Some(img), .. } = &ev {
            // The UI keeps the pixels for drawing; the page only needs sizes.
            if tab.images_nav != id.nav {
                tab.images.clear();
                tab.images_nav = id.nav;
            }
            tab.images.insert(url.to_string(), img.clone());
        }
        tab.content.send(Cmd::Load(ev));
        if i == self.active {
            self.request_redraw();
        }
    }

    fn on_content(&mut self, tab_id: u64, update: Update) {
        let Some(i) = self.tab_by_id(tab_id) else { return };
        let active = i == self.active;
        let (_, vh) = self.viewport_css();
        let tab = &mut self.tabs[i];
        match update {
            Update::Committed { nav, url } => {
                if nav != tab.nav {
                    return;
                }
                tab.scroll_y = 0.0;
                if let Some(h) = tab.history.get_mut(tab.pos) {
                    let frag = h.url.fragment().map(str::to_owned);
                    h.url = url;
                    if h.url.fragment().is_none() {
                        h.url.set_fragment(frag.as_deref());
                    }
                }
                tab.title = display_url(tab.url().unwrap());
                if active && !self.address.focused {
                    self.sync_address();
                }
            }
            Update::Frame { nav, list, height } => {
                if nav != tab.nav || tab.is_settings() {
                    return;
                }
                if tab.images_nav != nav {
                    tab.images.clear();
                    tab.images_nav = nav;
                }
                tab.frame = Some(Frame { list, height });
                if let Some(y) = tab.restore_scroll.take() {
                    tab.scroll_y = y;
                }
                let max = (height - vh).max(0.0);
                let clamped = tab.scroll_y.clamp(0.0, max);
                if clamped != tab.scroll_y {
                    tab.scroll_y = clamped;
                    tab.content.send(Cmd::Scroll(clamped));
                }
            }
            Update::Title(t) => {
                if !tab.is_settings() {
                    tab.title = if t.trim().is_empty() { tab.url().map(display_url).unwrap_or_default() } else { t };
                }
            }
            Update::Loading(l) => {
                if !tab.is_settings() {
                    tab.loading = l;
                }
            }
            Update::Hover { link, pointer } => {
                tab.hover_link = link;
                tab.pointer = pointer;
                if active {
                    self.update_cursor();
                }
            }
            Update::Navigate { url, replace, new_tab, referrer } => {
                if new_tab {
                    self.open_tab_from(url, false, referrer);
                } else {
                    self.navigate_from(i, url, !replace, referrer);
                    if active {
                        self.sync_address();
                    }
                }
            }
            Update::PushUrl { url, state, replace } => {
                let doc = tab.history.get(tab.pos).map_or(tab.nav, |h| h.doc);
                if replace || tab.history.is_empty() {
                    if let Some(h) = tab.history.get_mut(tab.pos) {
                        h.url = url;
                        h.state = state;
                    }
                } else {
                    if let Some(h) = tab.history.get_mut(tab.pos) {
                        h.scroll = tab.scroll_y;
                    }
                    tab.history.truncate(tab.pos + 1);
                    tab.history.push(HistEntry { url, scroll: tab.scroll_y, doc, state });
                    tab.pos = tab.history.len() - 1;
                }
                if active && !self.address.focused {
                    self.sync_address();
                }
            }
            Update::ScrollTo(y) => {
                let max = (tab.content_height() - vh).max(0.0);
                tab.scroll_y = y.clamp(0.0, max);
            }
            Update::HistoryGo(n) => {
                if n == 0 {
                    self.reload();
                } else {
                    self.go(i, n as isize);
                }
            }
            Update::Stats(st) => {
                tab.js = Some(st);
                // The settings page lists every tab's sandbox.
                if !self.tabs.get(self.active).map_or(false, |t| t.is_settings()) {
                    return;
                }
            }
        }
        if active || self.tabs.get(self.active).map_or(false, |t| t.is_settings()) {
            self.request_redraw();
        }
    }

    fn change_setting(&mut self, action: SettingsAction) {
        let s = &mut self.settings;
        match action {
            SettingsAction::ToggleJs => s.javascript = !s.javascript,
            SettingsAction::MemoryDown => s.js_memory_mb = settings::step(settings::MEMORY_STEPS_MB, s.js_memory_mb, false),
            SettingsAction::MemoryUp => s.js_memory_mb = settings::step(settings::MEMORY_STEPS_MB, s.js_memory_mb, true),
            SettingsAction::TimeDown => s.js_time_limit_s = settings::step(settings::TIME_STEPS_S, s.js_time_limit_s, false),
            SettingsAction::TimeUp => s.js_time_limit_s = settings::step(settings::TIME_STEPS_S, s.js_time_limit_s, true),
            SettingsAction::ToggleFreeze => s.freeze_background_tabs = !s.freeze_background_tabs,
        }
        if let Err(e) = self.settings.save() {
            eprintln!("raccoon: cannot save settings: {e}");
        }
        for t in &self.tabs {
            t.content.send(Cmd::Settings(self.settings.clone()));
        }
        self.apply_freeze();
        self.request_redraw();
    }

    // ------------------------------------------------------------------
    // Drawing
    // ------------------------------------------------------------------

    fn request_redraw(&self) {
        if let Some(g) = &self.gpu {
            g.window.request_redraw();
        }
    }

    fn build_scene(&mut self) {
        let (w, h) = self.size;
        // Faces loaded by content threads become usable here.
        self.fonts.sync();
        let settings_page = self.tabs.get(self.active).map_or(false, |t| t.is_settings());
        let bg = if settings_page {
            theme::PAGE_BG
        } else {
            self.tabs.get(self.active).and_then(|t| t.frame.as_ref()).map(|f| f.list.background).unwrap_or(Color::WHITE)
        };
        self.scene.begin(w, h, bg);
        let content = self.content_rect();
        let scale = self.scale;
        if settings_page {
            self.draw_settings();
        } else if let Some(tab) = self.tabs.get(self.active) {
            if let Some(f) = &tab.frame {
                self.scene.draw_list(
                    &f.list.items,
                    Placement { origin: (content.x, content.y), clip: content, scroll_y: tab.scroll_y, scale },
                    &self.fonts,
                    &tab.images,
                );
            }
        }
        self.draw_chrome();
    }

    /// The native about:settings page.
    fn draw_settings(&mut self) {
        self.settings_hits.clear();
        let c = self.content_rect();
        let s = self.scale;
        let sc = move |v: f32| v * s;
        let face = self.ui_face;
        let bold = self.ui_bold;
        let col_w = (c.w - sc(48.0)).min(sc(720.0));
        let x0 = (c.x + (c.w - col_w) / 2.0).round();
        let mut y = c.y + sc(36.0);
        self.scene.push_clip_rect(c);

        let h1 = 26.0 * s;
        self.scene.text(&mut self.fonts, bold, h1, x0, (y + h1).round(), theme::TEXT, "Settings");
        y += h1 + sc(24.0);

        // Section card.
        let card_h = sc(4.0 * 64.0 + 56.0);
        let card = Rect::new(x0, y, col_w, card_h);
        self.scene.rect(Rect::new(card.x - 1.0, card.y - 1.0, card.w + 2.0, card.h + 2.0), theme::BORDER, sc(12.0));
        self.scene.rect(card, theme::TOOLBAR, sc(12.0));
        let pad = sc(20.0);
        let mut ry = y + pad;
        let h2 = 16.0 * s;
        self.scene.text(&mut self.fonts, bold, h2, x0 + pad, (ry + h2).round(), theme::TEXT, "JavaScript");
        ry += h2 + sc(16.0);

        let row_h = sc(64.0);
        let rows: [(&str, String, Option<SettingsAction>, Option<(SettingsAction, SettingsAction, String)>, bool); 4] = [
            (
                "Enable JavaScript",
                "Runs page scripts in a separate sandbox for each page. Applies to pages you open or reload.".into(),
                Some(SettingsAction::ToggleJs),
                None,
                self.settings.javascript,
            ),
            (
                "Memory limit per page",
                "A page whose scripts need more than this has its scripts stopped.".into(),
                None,
                Some((SettingsAction::MemoryDown, SettingsAction::MemoryUp, format_mb(self.settings.js_memory_mb))),
                false,
            ),
            (
                "Time limit per script task",
                "A script, timer or event handler that runs longer than this is interrupted.".into(),
                None,
                Some((SettingsAction::TimeDown, SettingsAction::TimeUp, format!("{} s", self.settings.js_time_limit_s))),
                false,
            ),
            (
                "Freeze tabs that are not open",
                "Pauses all scripts, timers and animations in background tabs until you switch to them.".into(),
                Some(SettingsAction::ToggleFreeze),
                None,
                self.settings.freeze_background_tabs,
            ),
        ];
        let label = 14.0 * s;
        let small = 12.5 * s;
        for (i, (title, desc, toggle, stepper, on)) in rows.into_iter().enumerate() {
            if i > 0 {
                self.scene.rect(Rect::new(x0 + pad, ry - sc(8.0), col_w - 2.0 * pad, sc(1.0).max(1.0)), theme::BORDER, 0.0);
            }
            let text_w = col_w - 2.0 * pad - sc(170.0);
            self.scene.text(&mut self.fonts, face, label, x0 + pad, (ry + label).round(), theme::TEXT, title);
            let d = self.ellipsize(face, small, &desc, text_w);
            self.scene.text(&mut self.fonts, face, small, x0 + pad, (ry + label + sc(8.0) + small).round(), theme::MUTED, &d);
            let right = x0 + col_w - pad;
            let cy = ry + sc(18.0);
            if let Some(action) = toggle {
                // Checkbox.
                let sz = sc(22.0);
                let r = Rect::new(right - sz, cy - sz / 2.0, sz, sz);
                if on {
                    self.scene.rect(r, theme::ACCENT, sc(5.0));
                    self.icon(r, "✓", Color::WHITE, sc(16.0));
                } else {
                    self.scene.rect(r, theme::DISABLED, sc(5.0));
                    let inner = Rect::new(r.x + sc(2.0), r.y + sc(2.0), r.w - sc(4.0), r.h - sc(4.0));
                    self.scene.rect(inner, Color::WHITE, sc(3.5));
                }
                // The whole row toggles.
                self.settings_hits.push((Rect::new(x0, ry - sc(8.0), col_w, row_h), action));
            }
            if let Some((down, up, value)) = stepper {
                let bw = sc(32.0);
                let vw = sc(84.0);
                let r_up = Rect::new(right - bw, cy - bw / 2.0, bw, bw);
                let r_val = Rect::new(r_up.x - vw, r_up.y, vw, bw);
                let r_down = Rect::new(r_val.x - bw, r_up.y, bw, bw);
                for (r, g) in [(r_down, "−"), (r_up, "+")] {
                    let hovered = r.contains(self.mouse.0, self.mouse.1);
                    self.scene.rect(r, if hovered { theme::TAB_HOVER } else { theme::FIELD }, sc(8.0));
                    self.icon(r, g, theme::TEXT, sc(18.0));
                }
                self.icon(r_val, &value, theme::TEXT, label);
                self.settings_hits.push((r_down, down));
                self.settings_hits.push((r_up, up));
            }
            ry += row_h;
        }
        y += card_h + sc(28.0);

        // Running pages: one sandbox per tab.
        self.scene.text(&mut self.fonts, bold, h2, x0, (y + h2).round(), theme::TEXT, "Script sandboxes");
        y += h2 + sc(14.0);
        let rows: Vec<(String, String, String, f32)> = self
            .tabs
            .iter()
            .filter(|t| !t.is_settings())
            .map(|t| {
                let (state, mem, frac) = match &t.js {
                    None => ("Starting".to_string(), String::new(), 0.0),
                    Some(js) => {
                        let st = match &js.state {
                            JsState::Disabled => "JavaScript off".to_string(),
                            JsState::Idle => "No scripts".to_string(),
                            JsState::Running => "Running".to_string(),
                            JsState::Frozen => "Frozen".to_string(),
                            JsState::Stopped(r) => format!("Stopped: {r}"),
                        };
                        let mem = if js.limit > 0 && matches!(js.state, JsState::Running | JsState::Frozen) {
                            format!("{} of {} · {} DOM nodes", format_bytes(js.memory), format_bytes(js.limit), js.dom_nodes)
                        } else {
                            format!("{} DOM nodes", js.dom_nodes)
                        };
                        (st, mem, if js.limit > 0 { js.memory as f32 / js.limit as f32 } else { 0.0 })
                    }
                };
                (t.title.clone(), state, mem, frac.clamp(0.0, 1.0))
            })
            .collect();
        if rows.is_empty() {
            self.scene.text(&mut self.fonts, face, small, x0, (y + small).round(), theme::MUTED, "No other tabs are open.");
            y += small + sc(12.0);
        }
        for (title, state, mem, frac) in rows {
            let rh = sc(54.0);
            let r = Rect::new(x0, y, col_w, rh);
            self.scene.rect(Rect::new(r.x - 1.0, r.y - 1.0, r.w + 2.0, r.h + 2.0), theme::BORDER, sc(10.0));
            self.scene.rect(r, theme::TOOLBAR, sc(10.0));
            let t = self.ellipsize(face, label, &title, col_w * 0.55);
            self.scene.text(&mut self.fonts, face, label, x0 + sc(14.0), (y + sc(10.0) + label).round(), theme::TEXT, &t);
            self.scene.text(&mut self.fonts, face, small, x0 + sc(14.0), (y + sc(16.0) + label + small).round(), theme::MUTED, &mem);
            let sw = self.text_width(face, small, &state);
            let color = if state.starts_with("Stopped") { Color::rgb(0xb0, 0x30, 0x30) } else if state == "Frozen" { theme::ACCENT } else { theme::MUTED };
            self.scene.text(&mut self.fonts, face, small, (x0 + col_w - sc(14.0) - sw).round(), (y + sc(10.0) + label).round(), color, &state);
            // Memory meter.
            let mw = sc(120.0);
            let m = Rect::new(x0 + col_w - sc(14.0) - mw, y + rh - sc(16.0), mw, sc(4.0));
            self.scene.rect(m, theme::FIELD, sc(2.0));
            if frac > 0.0 {
                self.scene.rect(Rect::new(m.x, m.y, (m.w * frac).max(sc(2.0)), m.h), theme::ACCENT, sc(2.0));
            }
            y += rh + sc(10.0);
        }
        y += sc(14.0);
        let note = format!("Saved to {}", Settings::path_display());
        let note = self.ellipsize(face, small, &note, col_w);
        self.scene.text(&mut self.fonts, face, small, x0, (y + small).round(), theme::MUTED, &note);
        self.scene.pop_clip_rect();
    }

    fn text_width(&mut self, face: FaceId, size: f32, s: &str) -> f32 {
        self.fonts.measure(face, size, s)
    }

    /// Truncate `s` with an ellipsis to fit `max` device pixels.
    fn ellipsize(&mut self, face: FaceId, size: f32, s: &str, max: f32) -> String {
        if self.text_width(face, size, s) <= max {
            return s.to_owned();
        }
        let chars: Vec<char> = s.chars().collect();
        let mut lo = 0;
        let mut hi = chars.len();
        while lo < hi {
            let mid = (lo + hi + 1) / 2;
            let cand: String = chars[..mid].iter().collect::<String>() + "…";
            if self.text_width(face, size, &cand) <= max {
                lo = mid;
            } else {
                hi = mid - 1;
            }
        }
        chars[..lo].iter().collect::<String>() + "…"
    }

    fn icon(&mut self, r: Rect, glyph: &str, color: Color, size: f32) {
        let face = self.ui_face;
        let w = self.text_width(face, size, glyph);
        let m = self.fonts.line_metrics(face, size);
        let x = r.x + (r.w - w) / 2.0;
        let base = r.y + (r.h + m.ascent - m.descent) / 2.0;
        self.scene.text(&mut self.fonts, face, size, x.round(), base.round(), color, glyph);
    }

    fn draw_chrome(&mut self) {
        let (w, _) = self.size;
        let w = w as f32;
        let s = self.scale;
        let font = UI_FONT * s;
        let full = Rect::new(0.0, 0.0, w, self.size.1 as f32);
        self.scene.push_clip_rect(full);

        // Tab strip.
        self.scene.rect(Rect::new(0.0, 0.0, w, self.s(TAB_H)), theme::STRIP, 0.0);
        let rects = self.tab_rects();
        for (i, r) in rects.iter().enumerate() {
            let active = i == self.active;
            if active {
                self.scene.rect(Rect::new(r.x, r.y, r.w, r.h + self.s(2.0)), theme::TAB_ACTIVE, self.s(8.0));
                self.scene.rect(Rect::new(r.x, r.bottom() - self.s(6.0), r.w, self.s(8.0)), theme::TAB_ACTIVE, 0.0);
            } else if matches!(self.hover, Hit::Tab(j) | Hit::CloseTab(j) if j == i) {
                self.scene.rect(*r, theme::TAB_HOVER, self.s(8.0));
            }
            let loading = self.tabs[i].loading;
            let title = self.tabs[i].title.clone();
            let max = r.w - self.s(44.0);
            let face = if active { self.ui_bold } else { self.ui_face };
            let label = self.ellipsize(face, font, &title, max);
            let m = self.fonts.line_metrics(face, font);
            let base = r.y + (r.h + m.ascent - m.descent) / 2.0;
            if loading {
                self.scene.rect(Rect::new(r.x + self.s(9.0), base - self.s(8.0), self.s(7.0), self.s(7.0)), theme::ACCENT, self.s(3.5));
            }
            let tx = r.x + self.s(if loading { 22.0 } else { 12.0 });
            self.scene.push_clip_rect(Rect::new(r.x, r.y, r.w - self.s(28.0), r.h));
            self.scene.text(&mut self.fonts, face, font, tx.round(), base.round(), if active { theme::TEXT } else { theme::MUTED }, &label);
            self.scene.pop_clip_rect();
            let cr = self.close_rect(*r);
            if self.hover == Hit::CloseTab(i) {
                self.scene.rect(cr, theme::HOVER, self.s(10.0));
            }
            self.icon(cr, "×", theme::MUTED, self.s(16.0));
        }
        let nt = self.new_tab_rect();
        if self.hover == Hit::NewTab {
            self.scene.rect(nt, theme::HOVER, self.s(6.0));
        }
        self.icon(nt, "+", theme::TEXT, self.s(18.0));

        // Toolbar.
        let tb = Rect::new(0.0, self.s(TAB_H), w, self.s(TOOLBAR_H));
        self.scene.rect(tb, theme::TOOLBAR, 0.0);
        self.scene.rect(Rect::new(0.0, tb.bottom() - self.s(1.0).max(1.0), w, self.s(1.0).max(1.0)), theme::BORDER, 0.0);
        let (can_back, can_fwd, loading) = match self.tabs.get(self.active) {
            Some(t) => (t.pos > 0, t.pos + 1 < t.history.len(), t.loading),
            None => (false, false, false),
        };
        for (i, (hit, glyph, enabled)) in [
            (Hit::Back, "←", can_back),
            (Hit::Forward, "→", can_fwd),
            (Hit::Reload, if loading { "×" } else { "↻" }, true),
        ]
        .into_iter()
        .enumerate()
        {
            let r = self.button_rect(i);
            if self.hover == hit && enabled {
                self.scene.rect(r, theme::HOVER, self.s(16.0));
            }
            self.icon(r, glyph, if enabled { theme::TEXT } else { theme::DISABLED }, self.s(18.0));
        }

        // Address field.
        let ar = self.address_rect();
        let focused = self.address.focused;
        if focused {
            self.scene.rect(Rect::new(ar.x - self.s(2.0), ar.y - self.s(2.0), ar.w + self.s(4.0), ar.h + self.s(4.0)), theme::ACCENT, self.s(18.0));
        }
        self.scene.rect(ar, if focused { theme::FIELD_FOCUS } else { theme::FIELD }, self.s(16.0));
        let pad = self.s(14.0);
        let face = self.ui_face;
        let m = self.fonts.line_metrics(face, font);
        let base = (ar.y + (ar.h + m.ascent - m.descent) / 2.0).round();
        let inner = Rect::new(ar.x + pad, ar.y, ar.w - 2.0 * pad, ar.h);
        self.scene.push_clip_rect(inner);
        let text = self.address.text.clone();
        let caret_x_rel = {
            let b = self.address.byte_at(self.address.caret);
            self.text_width(face, font, &text[..b])
        };
        // Scroll the text so the caret stays visible.
        let shift = if focused { (caret_x_rel - inner.w + self.s(4.0)).max(0.0) } else { 0.0 };
        let tx = inner.x - shift;
        if text.is_empty() && !focused {
            self.scene.text(&mut self.fonts, face, font, tx, base, theme::MUTED, "Search or enter address");
        } else {
            if focused && self.address.all_selected && !text.is_empty() {
                let tw = self.text_width(face, font, &text);
                self.scene.rect(Rect::new(tx, base - m.ascent, tw, m.ascent + m.descent), theme::SELECTION, self.s(2.0));
            }
            let (scheme_end, color_main) = split_for_display(&text, focused);
            if scheme_end > 0 && !focused {
                let a = &text[..scheme_end];
                let adv = self.scene.text(&mut self.fonts, face, font, tx, base, theme::MUTED, a);
                self.scene.text(&mut self.fonts, face, font, tx + adv, base, color_main, &text[scheme_end..]);
            } else {
                self.scene.text(&mut self.fonts, face, font, tx, base, theme::TEXT, &text);
            }
            if focused && !self.address.all_selected {
                self.scene.rect(Rect::new((tx + caret_x_rel).round(), base - m.ascent, self.s(1.5).max(1.0), m.ascent + m.descent), theme::TEXT, 0.0);
            }
        }
        self.scene.pop_clip_rect();

        // Loading progress line.
        if loading {
            if let Some(t) = self.tabs.get(self.active) {
                let el = t.load_started.elapsed().as_secs_f32();
                let p = 1.0 - (-el * 1.2).exp();
                self.scene.rect(Rect::new(0.0, tb.bottom() - self.s(2.0), w * (0.1 + 0.85 * p), self.s(2.0)), theme::ACCENT, 0.0);
            }
        }

        // Scrollbar.
        if let Some((_, thumb)) = self.scrollbar() {
            self.scene.rect(thumb, theme::SCROLL_THUMB, thumb.w / 2.0);
        }

        // Status bubble (hovered link).
        if let Some(link) = self.hover_link.clone() {
            let text = display_url(&link);
            let small = font * 0.92;
            let maxw = (w * 0.6).max(self.s(100.0));
            let label = self.ellipsize(face, small, &text, maxw);
            let tw = self.text_width(face, small, &label);
            let bh = self.s(24.0);
            let r = Rect::new(self.s(4.0), self.size.1 as f32 - bh - self.s(4.0), tw + self.s(16.0), bh);
            self.scene.rect(Rect::new(r.x - 1.0, r.y - 1.0, r.w + 2.0, r.h + 2.0), theme::BORDER, self.s(6.0));
            self.scene.rect(r, theme::STATUS_BG, self.s(6.0));
            let m2 = self.fonts.line_metrics(face, small);
            let b2 = (r.y + (r.h + m2.ascent - m2.descent) / 2.0).round();
            let lx = r.x + self.s(8.0);
            self.scene.text(&mut self.fonts, face, small, lx, b2, theme::TEXT, &label);
        }
        self.scene.pop_clip_rect();
    }

    fn redraw(&mut self) {
        if self.gpu.is_none() {
            return;
        }
        self.build_scene();
        if self.scene.overflowed() {
            self.scene.atlas.clear();
            self.build_scene();
        }
        let gpu = self.gpu.as_mut().unwrap();
        if let Err(e) = gpu.renderer.render(&self.scene.frame, &mut self.scene.atlas) {
            eprintln!("raccoon: render error: {e}");
        }
        // Window title.
        let title = self.tabs.get(self.active).map(|t| t.title.clone()).unwrap_or_default();
        if title != self.last_title {
            gpu.window.set_title(&format!("{title} — Raccoon"));
            self.last_title = title;
        }
        let loading = self.tabs.get(self.active).map_or(false, |t| t.loading);
        if loading {
            // Keep animating the progress bar.
            gpu.window.request_redraw();
        }
    }

    // ------------------------------------------------------------------
    // Input
    // ------------------------------------------------------------------

    fn scroll_by(&mut self, dy: f32) {
        let (_, vh) = self.viewport_css();
        if let Some(t) = self.tabs.get_mut(self.active) {
            let max = (t.content_height() - vh).max(0.0);
            let ny = (t.scroll_y + dy).clamp(0.0, max);
            if ny != t.scroll_y {
                t.scroll_y = ny;
                t.content.send(Cmd::Scroll(ny));
                self.request_redraw();
            }
        }
    }

    fn update_hover(&mut self) {
        let (x, y) = self.mouse;
        let hit = self.hit(x, y);
        let c = self.content_rect();
        let scale = self.scale;
        let settings_page = self.tabs.get(self.active).map_or(false, |t| t.is_settings());
        if let Some(t) = self.tabs.get(self.active) {
            if hit == Hit::Content && !settings_page {
                t.content.send(Cmd::PointerMove { x: (x - c.x) / scale, y: (y - c.y) / scale });
            } else if self.hover == Hit::Content {
                t.content.send(Cmd::PointerLeave);
            }
        }
        if hit != self.hover {
            self.hover = hit;
            self.request_redraw();
        }
        if settings_page {
            self.request_redraw(); // stepper hover
        }
        self.update_cursor();
    }

    fn update_cursor(&mut self) {
        let hit = self.hover;
        let (link, pointer) = match self.tabs.get(self.active) {
            Some(t) if hit == Hit::Content && !t.is_settings() => (t.hover_link.clone(), t.pointer),
            Some(t) if hit == Hit::Content => (None, self.settings_hits.iter().any(|(r, _)| r.contains(self.mouse.0, self.mouse.1)) || t.pointer && false),
            _ => (None, false),
        };
        let cursor = if pointer || link.is_some() || matches!(hit, Hit::Tab(_) | Hit::CloseTab(_) | Hit::NewTab | Hit::Back | Hit::Forward | Hit::Reload) {
            CursorIcon::Pointer
        } else if hit == Hit::Address {
            CursorIcon::Text
        } else {
            CursorIcon::Default
        };
        if cursor != self.cursor {
            self.cursor = cursor;
            if let Some(g) = &self.gpu {
                g.window.set_cursor(cursor);
            }
        }
        if link != self.hover_link {
            self.hover_link = link;
            self.request_redraw();
        }
    }

    fn click(&mut self, button: MouseButton, event_loop: &ActiveEventLoop) {
        let (x, y) = self.mouse;
        let hit = self.hit(x, y);
        if hit != Hit::Address {
            self.address.focused = false;
        }
        match (hit, button) {
            (Hit::Tab(i), MouseButton::Middle) | (Hit::CloseTab(i), _) => self.close_tab(i, event_loop),
            (Hit::Tab(i), _) => self.activate(i),
            (Hit::NewTab, _) => {
                self.open_tab(Url::parse("about:home").unwrap(), true);
                self.focus_address();
            }
            (Hit::Back, _) => self.go(self.active, -1),
            (Hit::Forward, _) => self.go(self.active, 1),
            (Hit::Reload, _) => {
                if self.tabs.get(self.active).map_or(false, |t| t.loading) {
                    if let Some(t) = self.tabs.get_mut(self.active) {
                        t.loading = false;
                        t.content.send(Cmd::Stop);
                    }
                } else {
                    self.reload();
                }
            }
            (Hit::Address, _) => {
                if !self.address.focused {
                    self.focus_address();
                } else {
                    // Place the caret near the click.
                    let ar = self.address_rect();
                    let rel = x - ar.x - self.s(14.0);
                    let font = UI_FONT * self.scale;
                    let face = self.ui_face;
                    let text = self.address.text.clone();
                    let mut best = 0;
                    let mut acc = String::new();
                    for (i, c) in text.chars().enumerate() {
                        acc.push(c);
                        if self.text_width(face, font, &acc) - self.text_width(face, font, &c.to_string()) / 2.0 < rel {
                            best = i + 1;
                        }
                    }
                    self.address.caret = best;
                    self.address.all_selected = false;
                }
            }
            (Hit::Content, _) => {
                let settings_page = self.tabs.get(self.active).map_or(false, |t| t.is_settings());
                if settings_page {
                    if button == MouseButton::Left {
                        if let Some(&(_, a)) = self.settings_hits.iter().find(|(r, _)| r.contains(x, y)) {
                            self.change_setting(a);
                        }
                    }
                } else if let Some(t) = self.tabs.get(self.active) {
                    // The page decides (script may cancel); links come back
                    // as navigation requests.
                    let c = self.content_rect();
                    let m = self.modifiers;
                    t.content.send(Cmd::Click {
                        x: (x - c.x) / self.scale,
                        y: (y - c.y) / self.scale,
                        button: if button == MouseButton::Middle { 1 } else { 0 },
                        mods: Mods { ctrl: m.control_key(), shift: m.shift_key(), alt: m.alt_key(), meta: m.super_key() },
                    });
                }
            }
            _ => {}
        }
        self.update_hover();
        self.request_redraw();
    }

    fn focus_address(&mut self) {
        self.address.focused = true;
        self.address.all_selected = !self.address.text.is_empty();
        self.address.caret = self.address.len();
        #[cfg(target_os = "android")]
        if let Some(app) = &self.android_app {
            app.show_soft_input(true);
        }
        self.request_redraw();
    }

    fn copy(&mut self, s: &str) {
        #[cfg(not(target_os = "android"))]
        if let Some(cb) = self.clipboard.as_mut() {
            let _ = cb.set_text(s.to_owned());
        }
        let _ = s;
    }

    fn paste(&mut self) -> Option<String> {
        #[cfg(not(target_os = "android"))]
        {
            return self.clipboard.as_mut().and_then(|cb| cb.get_text().ok());
        }
        #[allow(unreachable_code)]
        None
    }

    fn key(&mut self, key: &Key, text: Option<&str>, event_loop: &ActiveEventLoop) {
        let ctrl = self.modifiers.control_key() || self.modifiers.super_key();
        let alt = self.modifiers.alt_key();
        // Global shortcuts.
        match key {
            Key::Character(c) if ctrl => {
                match c.to_lowercase().as_str() {
                    "l" => self.focus_address(),
                    "t" => {
                        self.open_tab(Url::parse("about:home").unwrap(), true);
                        self.focus_address();
                    }
                    "w" => {
                        let a = self.active;
                        self.close_tab(a, event_loop);
                    }
                    "r" => self.reload(),
                    "q" => event_loop.exit(),
                    "a" if self.address.focused => self.address.all_selected = true,
                    "c" if self.address.focused => {
                        let t = self.address.text.clone();
                        self.copy(&t);
                    }
                    "x" if self.address.focused => {
                        let t = self.address.text.clone();
                        self.copy(&t);
                        self.address.set("");
                    }
                    "v" if self.address.focused => {
                        if let Some(p) = self.paste() {
                            self.address.insert(p.trim());
                        }
                    }
                    "v" => {
                        if let Some(p) = self.paste() {
                            let url = raccoon_net::fixup_input(&p);
                            let a = self.active;
                            self.navigate(a, url, true);
                            self.sync_address();
                        }
                    }
                    _ => {}
                }
                self.request_redraw();
                return;
            }
            Key::Named(NamedKey::Tab) if ctrl => {
                if !self.tabs.is_empty() {
                    let n = self.tabs.len();
                    let next = if self.modifiers.shift_key() { (self.active + n - 1) % n } else { (self.active + 1) % n };
                    self.activate(next);
                }
                return;
            }
            Key::Named(NamedKey::ArrowLeft) if alt => return self.go(self.active, -1),
            Key::Named(NamedKey::ArrowRight) if alt => return self.go(self.active, 1),
            Key::Named(NamedKey::BrowserBack) | Key::Named(NamedKey::GoBack) => {
                if self.address.focused {
                    self.address.focused = false;
                    self.request_redraw();
                } else if self.tabs.get(self.active).map_or(false, |t| t.pos > 0) {
                    self.go(self.active, -1);
                } else {
                    event_loop.exit();
                }
                return;
            }
            Key::Named(NamedKey::BrowserForward) => return self.go(self.active, 1),
            Key::Named(NamedKey::F5) | Key::Named(NamedKey::BrowserRefresh) => return self.reload(),
            Key::Named(NamedKey::F6) => return self.focus_address(),
            _ => {}
        }

        if self.address.focused {
            match key {
                Key::Named(NamedKey::Enter) => {
                    let url = raccoon_net::fixup_input(&self.address.text);
                    self.address.focused = false;
                    let a = self.active;
                    if self.tabs.is_empty() {
                        self.open_tab(url, true);
                    } else {
                        self.navigate(a, url, true);
                        self.sync_address();
                    }
                }
                Key::Named(NamedKey::Escape) => {
                    self.sync_address();
                }
                Key::Named(NamedKey::Backspace) => self.address.backspace(),
                Key::Named(NamedKey::Delete) => self.address.delete(),
                Key::Named(NamedKey::ArrowLeft) => {
                    if self.address.all_selected {
                        self.address.caret = 0;
                    } else {
                        self.address.caret = self.address.caret.saturating_sub(1);
                    }
                    self.address.all_selected = false;
                }
                Key::Named(NamedKey::ArrowRight) => {
                    if self.address.all_selected {
                        self.address.caret = self.address.len();
                    } else {
                        self.address.caret = (self.address.caret + 1).min(self.address.len());
                    }
                    self.address.all_selected = false;
                }
                Key::Named(NamedKey::Home) => {
                    self.address.caret = 0;
                    self.address.all_selected = false;
                }
                Key::Named(NamedKey::End) => {
                    self.address.caret = self.address.len();
                    self.address.all_selected = false;
                }
                _ => {
                    if let Some(t) = text {
                        if !ctrl && !t.chars().all(|c| c.is_control()) {
                            self.address.insert(t);
                        }
                    }
                }
            }
            self.request_redraw();
            return;
        }

        // Keys go to the page's scripts too.
        if let Some(t) = self.tabs.get(self.active) {
            let name = match key {
                Key::Character(c) => Some(c.to_string()),
                Key::Named(n) => Some(format!("{n:?}")),
                _ => None,
            };
            if let Some(k) = name {
                let m = self.modifiers;
                t.content.send(Cmd::Key { key: k, code: String::new(), mods: Mods { ctrl: m.control_key(), shift: m.shift_key(), alt: m.alt_key(), meta: m.super_key() } });
            }
        }
        // Page keyboard scrolling.
        let (_, vh) = self.viewport_css();
        match key {
            Key::Named(NamedKey::ArrowDown) => self.scroll_by(48.0),
            Key::Named(NamedKey::ArrowUp) => self.scroll_by(-48.0),
            Key::Named(NamedKey::PageDown) => self.scroll_by(vh * 0.9),
            Key::Named(NamedKey::PageUp) => self.scroll_by(-vh * 0.9),
            Key::Named(NamedKey::Space) => self.scroll_by(if self.modifiers.shift_key() { -vh * 0.9 } else { vh * 0.9 }),
            Key::Named(NamedKey::Home) => self.scroll_by(-1e9),
            Key::Named(NamedKey::End) => self.scroll_by(1e9),
            Key::Named(NamedKey::Backspace) => self.go(self.active, -1),
            _ => {}
        }
    }

    fn send_viewport(&self) {
        let (w, h) = self.viewport_css();
        for t in &self.tabs {
            t.content.send(Cmd::Viewport { w, h });
        }
    }

    fn create_gpu(&mut self, event_loop: &ActiveEventLoop) {
        let attrs = Window::default_attributes()
            .with_title("Raccoon")
            .with_inner_size(LogicalSize::new(1280.0, 860.0))
            .with_min_inner_size(LogicalSize::new(360.0, 240.0));
        #[cfg(all(unix, not(target_os = "android"), not(target_os = "macos")))]
        let attrs = {
            use winit::platform::wayland::WindowAttributesExtWayland;
            WindowAttributesExtWayland::with_name(attrs, "raccoon", "raccoon")
        };
        let window = match event_loop.create_window(attrs) {
            Ok(w) => Arc::new(w),
            Err(e) => {
                eprintln!("raccoon: cannot create window: {e}");
                event_loop.exit();
                return;
            }
        };
        let size = window.inner_size();
        self.size = (size.width.max(1), size.height.max(1));
        self.scale = window.scale_factor() as f32;
        match create_renderer(&window, self.size.0, self.size.1) {
            Ok(renderer) => {
                if !self.renderer_logged {
                    eprintln!("raccoon: rendering with {}", renderer.name());
                    self.renderer_logged = true;
                }
                // The new renderer has an empty texture: force a full atlas upload.
                self.scene.atlas.clear();
                self.gpu = Some(Gpu { renderer, window });
            }
            Err(e) => {
                eprintln!("raccoon: no usable renderer: {e}");
                event_loop.exit();
            }
        }
    }
}

fn create_renderer(window: &Arc<Window>, w: u32, h: u32) -> Result<Box<dyn Renderer>, String> {
    let want = std::env::var("RACCOON_RENDERER").unwrap_or_default().to_lowercase();
    let mut errors = Vec::new();
    #[cfg(feature = "vulkan")]
    if want.is_empty() || want == "vulkan" || want == "vk" {
        // SAFETY: the window outlives the renderer (see `Gpu` field order).
        match unsafe { raccoon_gfx::vk::VkRenderer::new(window.as_ref(), w, h) } {
            Ok(r) => {
                eprintln!("raccoon: Vulkan device: {}", r.device_name());
                return Ok(Box::new(r));
            }
            Err(e) => errors.push(format!("Vulkan: {e}")),
        }
    }
    #[cfg(feature = "gl")]
    if want.is_empty() || want == "gl" || want == "opengl" || want == "gles" {
        // SAFETY: as above.
        match unsafe { raccoon_gfx::gl::GlRenderer::new(window.as_ref(), w, h) } {
            Ok(r) => return Ok(Box::new(r)),
            Err(e) => errors.push(format!("OpenGL: {e}")),
        }
    }
    let _ = (window, w, h, &want);
    Err(if errors.is_empty() { "no renderer compiled in".into() } else { errors.join("; ") })
}

fn format_mb(mb: u32) -> String {
    if mb >= 1024 && mb % 1024 == 0 {
        format!("{} GB", mb / 1024)
    } else {
        format!("{mb} MB")
    }
}

fn format_bytes(b: u64) -> String {
    let mb = b as f64 / (1024.0 * 1024.0);
    if mb >= 1024.0 {
        format!("{:.1} GB", mb / 1024.0)
    } else if mb >= 10.0 {
        format!("{mb:.0} MB")
    } else {
        format!("{mb:.1} MB")
    }
}

fn display_url(u: &Url) -> String {
    let s = u.as_str();
    s.strip_suffix('/').filter(|_| u.path() == "/" && u.query().is_none()).unwrap_or(s).to_owned()
}

/// For unfocused URLs, dim the scheme; returns (byte index where the host starts, host colour).
fn split_for_display(text: &str, focused: bool) -> (usize, Color) {
    if focused {
        return (0, theme::TEXT);
    }
    for p in ["https://", "http://"] {
        if text.starts_with(p) {
            return (p.len(), theme::TEXT);
        }
    }
    (0, theme::TEXT)
}

impl ApplicationHandler<UserEvent> for Browser {
    fn new_events(&mut self, _event_loop: &ActiveEventLoop, cause: StartCause) {
        if matches!(cause, StartCause::ResumeTimeReached { .. }) {
            self.request_redraw();
        }
    }

    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.gpu.is_none() {
            self.create_gpu(event_loop);
        }
        if self.tabs.is_empty() {
            let url = self.start_url.clone();
            self.open_tab(url, true);
            if self.start_url.as_str() == "about:home" {
                self.focus_address();
            }
        }
        self.request_redraw();
    }

    fn suspended(&mut self, _event_loop: &ActiveEventLoop) {
        // Android destroys the native window on suspend: drop GPU state.
        self.gpu = None;
    }

    fn user_event(&mut self, _event_loop: &ActiveEventLoop, event: UserEvent) {
        match event {
            UserEvent::Load(e) => self.on_load(e),
            UserEvent::Content { tab, update } => self.on_content(tab, update),
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        match event {
            WindowEvent::CloseRequested => event_loop.exit(),
            WindowEvent::Resized(size) => {
                self.size = (size.width.max(1), size.height.max(1));
                if let Some(g) = self.gpu.as_mut() {
                    g.renderer.resize(self.size.0, self.size.1);
                }
                self.send_viewport();
                self.request_redraw();
            }
            WindowEvent::ScaleFactorChanged { scale_factor, .. } => {
                self.scale = scale_factor as f32;
                self.scene.atlas.clear();
                self.send_viewport();
                self.request_redraw();
            }
            WindowEvent::RedrawRequested => self.redraw(),
            WindowEvent::ModifiersChanged(m) => self.modifiers = m.state(),
            WindowEvent::CursorMoved { position, .. } => {
                self.mouse = (position.x as f32, position.y as f32);
                if let Some(off) = self.drag_scroll {
                    if let Some((track, thumb)) = self.scrollbar() {
                        let (_, vh) = self.viewport_css();
                        if let Some(t) = self.tabs.get_mut(self.active) {
                            let total = t.content_height();
                            let frac = ((self.mouse.1 - off - track.y) / (track.h - thumb.h).max(1.0)).clamp(0.0, 1.0);
                            t.scroll_y = frac * (total - vh).max(0.0);
                            t.content.send(Cmd::Scroll(t.scroll_y));
                        }
                        self.request_redraw();
                    }
                    return;
                }
                self.update_hover();
            }
            WindowEvent::CursorLeft { .. } => {
                if let Some(t) = self.tabs.get(self.active) {
                    t.content.send(Cmd::PointerLeave);
                }
                self.hover = Hit::None;
                self.hover_link = None;
                self.request_redraw();
            }
            WindowEvent::MouseWheel { delta, .. } => {
                let dy = match delta {
                    MouseScrollDelta::LineDelta(_, y) => -y * 48.0,
                    MouseScrollDelta::PixelDelta(p) => -(p.y as f32) / self.scale,
                };
                self.scroll_by(dy);
                self.update_hover();
            }
            WindowEvent::MouseInput { state, button, .. } => {
                let hit = self.hit(self.mouse.0, self.mouse.1);
                match state {
                    ElementState::Pressed => {
                        if hit == Hit::Scrollbar && button == MouseButton::Left {
                            if let Some((_, thumb)) = self.scrollbar() {
                                let off = if thumb.contains(self.mouse.0, self.mouse.1) { self.mouse.1 - thumb.y } else { thumb.h / 2.0 };
                                self.drag_scroll = Some(off);
                            }
                        } else if button == MouseButton::Back {
                            self.go(self.active, -1);
                        } else if button == MouseButton::Forward {
                            self.go(self.active, 1);
                        }
                    }
                    ElementState::Released => {
                        if self.drag_scroll.take().is_some() {
                            return;
                        }
                        if matches!(button, MouseButton::Left | MouseButton::Middle) {
                            self.click(button, event_loop);
                        }
                    }
                }
            }
            WindowEvent::Touch(t) => {
                let (x, y) = (t.location.x as f32, t.location.y as f32);
                match t.phase {
                    TouchPhase::Started => {
                        self.touch = Some((t.id, y, y, false));
                        self.mouse = (x, y);
                    }
                    TouchPhase::Moved => {
                        if let Some((id, start, last, moved)) = self.touch {
                            if id == t.id {
                                let dy = (last - y) / self.scale;
                                let moved = moved || (start - y).abs() > 12.0 * self.scale;
                                if moved {
                                    self.scroll_by(dy);
                                }
                                self.touch = Some((id, start, y, moved));
                            }
                        }
                    }
                    TouchPhase::Ended => {
                        if let Some((id, _, _, moved)) = self.touch.take() {
                            if id == t.id && !moved {
                                self.mouse = (x, y);
                                self.update_hover();
                                self.click(MouseButton::Left, event_loop);
                                self.hover_link = None;
                            }
                        }
                    }
                    TouchPhase::Cancelled => self.touch = None,
                }
            }
            WindowEvent::KeyboardInput { event, is_synthetic: false, .. } => {
                if event.state == ElementState::Pressed {
                    let text = event.text.as_ref().map(|s| s.to_string());
                    self.key(&event.logical_key, text.as_deref(), event_loop);
                }
            }
            WindowEvent::Ime(winit::event::Ime::Commit(s)) => {
                if self.address.focused {
                    self.address.insert(&s);
                    self.request_redraw();
                }
            }
            _ => {}
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        event_loop.set_control_flow(ControlFlow::Wait);
    }

    fn exiting(&mut self, _event_loop: &ActiveEventLoop) {
        // Tear down GPU resources while the window still exists.
        self.gpu = None;
        self.tabs.clear();
        let _ = &self.proxy;
    }
}
