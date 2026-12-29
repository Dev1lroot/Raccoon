// SPDX-License-Identifier: AGPL-3.0-or-later
//! The windowed browser: tabs, history, the native UI and input handling.
//!
//! The UI is not a web page. It is drawn directly with the renderer's own
//! primitives, like the page content.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use raccoon_engine::font::{FaceId, FaceStyle};
use raccoon_engine::{Color, DisplayList, FontContext, Rect};
use raccoon_gfx::{Placement, Renderer, RgbaImage, SceneBuilder};
use raccoon_net::Url;
use winit::application::ApplicationHandler;
use winit::dpi::LogicalSize;
use winit::event::{ElementState, MouseButton, MouseScrollDelta, StartCause, TouchPhase, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoopProxy};
use winit::keyboard::{Key, ModifiersState, NamedKey};
use winit::window::{CursorIcon, ResizeDirection, Window, WindowId};

use crate::content::{Cmd, ContentHandle, ContextInfo, EditCmd, JsState, JsStats, Mods, PopupItem, Update};

/// A context menu entry's action.
#[derive(Clone)]
enum MenuAction {
    OpenInNewTab(Url),
    /// Save what is at the address.
    Save(Url),
    Copy(String),
    Edit(EditCmd),
    Back,
    Forward,
    Reload,
    /// Show this node in the developer tools.
    Inspect(i64),
    /// AdBlock: remove what is at this place in the page.
    Remove(f32, f32),
    Setting(SettingsAction),
}

/// An open `<select>` drop-down, drawn by the browser over the page.
struct SelectPopup {
    tab: u64,
    node: i64,
    /// The whole popup, device px.
    rect: Rect,
    row_h: f32,
    font: f32,
    items: Vec<PopupItem>,
    hover: Option<usize>,
    /// First visible row.
    first: usize,
    rows: usize,
    /// A context menu: item `option` runs `actions[option]`.
    actions: Vec<MenuAction>,
}

const POPUP_MAX_ROWS: usize = 20;
use crate::loader::{LoadEvent, Loader};

#[path = "browser_devtools.rs"]
mod devtools_ui;
#[path = "browser_adblock.rs"]
mod ads_ui;
#[path = "browser_tools.rs"]
mod tools;
#[path = "browser_frame.rs"]
mod frame_ui;
#[path = "browser_proxies.rs"]
mod proxies_ui;
use tools::Tools;
use devtools_ui::{DevHit, DevPanel, Tool};
use crate::memory::{self, Pressure, SwapDir};
use crate::plugins::{self, ActivePlugin, PluginInfo};
use crate::profile::{self, Profile};
use crate::settings::{self, PrivacyLevel, RenderQuality, Settings};

pub enum UserEvent {
    Load(LoadEvent),
    Content { tab: u64, update: Update },
    /// A download got further.
    Download(raccoon_net::download::Item),
    /// More is known about which proxies work.
    Proxies,
    /// The file chooser closed; `chosen` None: there is none.
    Files { tab: u64, field: tools::FileField, chosen: Option<Vec<std::path::PathBuf>> },
    /// Another app opened a link.
    #[cfg(target_os = "android")]
    Link(Url),
}

// Logical-pixel UI metrics.
const TAB_H: f32 = 36.0;
const TOOLBAR_H: f32 = 46.0;
const SCROLLBAR_W: f32 = 10.0;
const UI_FONT: f32 = 13.5;
const SETTINGS_URL: &str = "about:settings";
const UNLOCK_URL: &str = "about:unlock";
const HISTORY_URL: &str = "about:history";
/// How often free memory is checked while the memory saver is on.
const MEMORY_CHECK: std::time::Duration = std::time::Duration::from_secs(2);

/// How the browser was started.
#[derive(Debug, Clone, Default)]
pub struct StartOptions {
    /// Profile to unlock (default: "default").
    pub profile: Option<String>,
    /// Do not use a profile at all: nothing is stored.
    pub private: bool,
}

/// Push the effective colour scheme to the UI palette and the engine.
/// Sites see "light" at the Ultra privacy level (like Firefox's
/// fingerprinting protection).
fn set_color_scheme(settings: &Settings, system_dark: bool) {
    let dark = match settings.appearance {
        settings::Appearance::System => system_dark,
        settings::Appearance::Light => false,
        settings::Appearance::Dark => true,
    };
    theme::set_dark(dark);
    let web = dark && settings.privacy != PrivacyLevel::Ultra;
    raccoon_engine::css::set_prefers_dark(dark, web);
}

#[path = "shield.rs"]
mod shield;
use shield::Shield;
/// Width of the shield button in the address field, in CSS px.
const SHIELD_W: f32 = 34.0;

mod theme {
    use raccoon_engine::Color;
    use std::sync::atomic::{AtomicBool, Ordering};

    static DARK: AtomicBool = AtomicBool::new(false);

    pub fn set_dark(dark: bool) {
        DARK.store(dark, Ordering::Relaxed);
    }

    pub fn is_dark() -> bool {
        DARK.load(Ordering::Relaxed)
    }

    macro_rules! palette {
        ($($(#[$m:meta])* $name:ident = $light:expr, $dark:expr;)*) => {
            $(
                $(#[$m])*
                #[allow(non_snake_case)]
                pub fn $name() -> Color {
                    if is_dark() { $dark } else { $light }
                }
            )*
        };
    }

    palette! {
        STRIP = Color::rgb(0xe9, 0xe7, 0xf0), Color::rgb(0x1c, 0x1b, 0x22);
        TAB_ACTIVE = Color::rgb(0xff, 0xff, 0xff), Color::rgb(0x42, 0x41, 0x4d);
        TAB_HOVER = Color::rgb(0xf4, 0xf3, 0xf8), Color::rgb(0x2f, 0x2e, 0x38);
        TOOLBAR = Color::rgb(0xff, 0xff, 0xff), Color::rgb(0x2b, 0x2a, 0x33);
        BORDER = Color::rgb(0xd6, 0xd3, 0xdf), Color::rgb(0x45, 0x43, 0x50);
        FIELD = Color::rgb(0xf0, 0xef, 0xf5), Color::rgb(0x1c, 0x1b, 0x22);
        FIELD_FOCUS = Color::rgb(0xff, 0xff, 0xff), Color::rgb(0x42, 0x41, 0x4d);
        TEXT = Color::rgb(0x1f, 0x23, 0x30), Color::rgb(0xfb, 0xfb, 0xfe);
        MUTED = Color::rgb(0x6a, 0x70, 0x80), Color::rgb(0xb4, 0xb2, 0xc2);
        DISABLED = Color::rgb(0xb4, 0xb6, 0xc0), Color::rgb(0x6b, 0x6a, 0x78);
        ACCENT = Color::rgb(0x6b, 0x5b, 0x95), Color::rgb(0x8a, 0x76, 0xc8);
        SELECTION = Color::rgba(0x6b, 0x5b, 0x95, 0x55), Color::rgba(0x8a, 0x76, 0xc8, 0x77);
        HOVER = Color::rgba(0x1f, 0x23, 0x30, 0x14), Color::rgba(0xfb, 0xfb, 0xfe, 0x1c);
        /// HOVER composited over TOOLBAR (opaque, for cut-outs).
        HOVER_ON_TOOLBAR = Color::rgb(0xee, 0xee, 0xef), Color::rgb(0x42, 0x41, 0x4a);
        SCROLL_THUMB = Color::rgba(0x1f, 0x23, 0x30, 0x60), Color::rgba(0xfb, 0xfb, 0xfe, 0x60);
        STATUS_BG = Color::rgba(0xf7, 0xf6, 0xfa, 0xf0), Color::rgba(0x2b, 0x2a, 0x33, 0xf0);
        PAGE_BG = Color::rgb(0xf6, 0xf5, 0xf9), Color::rgb(0x1c, 0x1b, 0x22);
        DANGER = Color::rgb(0xb0, 0x30, 0x30), Color::rgb(0xff, 0x84, 0x84);
    }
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
    /// The highest number a navigation had.
    last_nav: u64,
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
    /// Scroll containers in the page that overflow (from the content thread).
    scrollers: Vec<raccoon_engine::scroll::ScrollRegion>,
    restore_scroll: Option<f32>,
    hover_link: Option<Url>,
    pointer: bool,
    js: Option<JsStats>,
    /// A text field in the page has keyboard focus.
    editing: bool,
    /// The content thread was dropped and the last frame moved to disk.
    hibernated: bool,
    /// What the page shown does and may do (see the shield).
    report: Option<Arc<crate::permissions::Report>>,
    /// Media is playing in the tab.
    playing: bool,
    last_active: Instant,
    /// Of the site shown, 1.0 = 100%.
    zoom: f32,
    /// The entry the page being loaded replaces: its position, and the
    /// address and document when it was overwritten. For navigations that
    /// turn out to be downloads.
    left: Option<(usize, Option<(Url, u64)>)>,
}

impl Tab {
    fn url(&self) -> Option<&Url> {
        self.history.get(self.pos).map(|h| &h.url)
    }

    /// Showing a native page (settings, profile unlock) instead of web content.
    fn is_settings(&self) -> bool {
        self.url().map_or(false, |u| is_native_url(u.as_str()))
    }

    fn is_unlock(&self) -> bool {
        self.url().map_or(false, |u| u.as_str() == UNLOCK_URL)
    }

    /// Pages of the browser itself are not zoomed.
    fn zoom(&self) -> f32 {
        if self.is_settings() { 1.0 } else { self.zoom }
    }

    fn content_height(&self) -> f32 {
        self.frame.as_ref().map_or(0.0, |f| f.height)
    }
}

/// `inspect:{url}` for a page whose source can be shown.
fn inspect_url(u: &Url) -> Option<Url> {
    matches!(u.scheme(), "http" | "https" | "file").then(|| Url::parse(&format!("inspect:{u}")).ok()).flatten()
}

fn is_native_url(u: &str) -> bool {
    u == SETTINGS_URL || u == UNLOCK_URL
}

/// Clickable controls on the native settings page.
#[derive(Debug, Clone, Copy, PartialEq)]
enum SettingsAction {
    ToggleAdblock,
    UpdateLists,
    ToggleJs,
    MemoryDown,
    MemoryUp,
    TimeDown,
    TimeUp,
    ToggleFreeze,
    Render(RenderQuality),
    Privacy(PrivacyLevel),
    Identity(settings::Identity),
    Dns(&'static str),
    Proxy(&'static str),
    OpenProxies,
    Appearance(settings::Appearance),
    /// Below the page?
    Tabs(bool),
    AddressBar(bool),
    ToggleSaveForms,
    ToggleSiteData,
    ToggleRestore,
    ClearSiteData,
    ToggleMemorySaver,
    ToggleWebGl,
    ClearHistory,
    ClearForms,
    OpenHistory,
    LockProfile,
    TogglePlugin(usize),
}

/// Controls of the profile unlock page.
#[derive(Debug, Clone, Copy, PartialEq)]
enum LockAction {
    Field(usize),
    Submit,
    Private,
    Pick(usize),
}

/// The profile unlock / create page.
#[derive(Default)]
struct LockScreen {
    /// name, password, confirmation
    fields: [TextField; 3],
    focus: usize,
    error: String,
    hits: Vec<(Rect, LockAction)>,
    profiles: Vec<String>,
}

impl LockScreen {
    fn creating(&self) -> bool {
        !profile::exists(self.fields[0].text.trim())
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Hit {
    Tab(usize),
    CloseTab(usize),
    NewTab,
    Back,
    Forward,
    Reload,
    Settings,
    /// The proxy panel's button.
    Proxies,
    Minimize,
    Maximize,
    CloseWindow,
    /// An edge or corner of the window.
    Edge(ResizeDirection),
    /// The shield in the address field.
    Shield,
    /// The bookmark ribbon.
    Star,
    Address,
    Scrollbar,
    Content,
    /// The developer tools panel.
    DevTools,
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
    profile: Option<Profile>,
    lock: Option<LockScreen>,
    /// Verified plugin scripts of the unlocked profile.
    active_plugins: Arc<Vec<ActivePlugin>>,
    plugin_list: Vec<(PluginInfo, plugins::Status)>,
    swap: Option<SwapDir>,
    last_memory_check: Instant,
    settings_scroll: f32,
    settings_height: f32,
    loader: Arc<Loader>,
    settings: Settings,
    /// The desktop prefers a dark scheme (for Appearance: System).
    system_dark: bool,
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
    /// The developer tools panel (F12), when open.
    devtools: Option<DevPanel>,
    mouse: (f32, f32),
    hover: Hit,
    hover_link: Option<Url>,
    modifiers: ModifiersState,
    scale: f32,
    size: (u32, u32),
    drag_scroll: Option<f32>,
    /// The scroll container the current burst of wheel ticks scrolls, and
    /// when it last did: ticks it cannot take do not chain to the page
    /// until the burst ends (as browsers latch wheel transactions).
    wheel_latch: Option<(raccoon_engine::dom::NodeId, Instant)>,
    /// The active page shows an element fullscreen (Fullscreen API): the
    /// window is fullscreen and the tab strip and toolbar are hidden.
    page_fullscreen: bool,
    popup: Option<SelectPopup>,
    shield: Shield,
    tools: Tools,
    frame: frame_ui::Frame,
    proxies: proxies_ui::ProxyPanel,
    ads: ads_ui::AdUi,
    touch: Option<(u64, f32, f32, bool)>,
    start_url: Url,
    cursor: CursorIcon,
    last_title: String,
    /// The atlas was too small for the last frame: when to clear it again.
    atlas_retry: Option<Instant>,
    /// `code` of the key being handled ("KeyA").
    key_position: String,
    renderer_logged: bool,
    #[cfg(not(target_os = "android"))]
    clipboard: Option<arboard::Clipboard>,
    #[cfg(target_os = "android")]
    pub android_app: Option<winit::platform::android::activity::AndroidApp>,
}

impl Browser {
    pub fn new(proxy: EventLoopProxy<UserEvent>, start_url: Url) -> Browser {
        Self::with_options(proxy, start_url, StartOptions::default())
    }

    pub fn with_options(proxy: EventLoopProxy<UserEvent>, start_url: Url, opts: StartOptions) -> Browser {
        let p2 = proxy.clone();
        let small = settings::total_memory_mb().map_or(false, |m| m <= settings::SMALL_MACHINE_MB);
        let settings = Settings::load();
        settings.apply_global();
        crate::adblock::set_enabled(settings.adblock, false);
        let system_dark = settings.appearance == settings::Appearance::System && settings::desktop_prefers_dark();
        set_color_scheme(&settings, system_dark);
        let lock = if opts.private {
            None
        } else {
            let mut l = LockScreen { profiles: profile::list_profiles(), ..Default::default() };
            let name = opts.profile.clone().or_else(|| l.profiles.first().cloned()).unwrap_or_else(|| "default".into());
            l.fields[0].set(&name);
            l.focus = 1;
            Some(l)
        };
        if let Some(dir) = raccoon_net::download::default_dir().or_else(|| settings::config_dir().map(|d| d.join("downloads"))) {
            let p3 = std::sync::Mutex::new(proxy.clone());
            raccoon_net::download::enable(dir, move |i| {
                let _ = p3.lock().unwrap_or_else(|e| e.into_inner()).send_event(UserEvent::Download(i.clone()));
            });
        }
        let mut scene = SceneBuilder::new();
        scene.atlas.resize(settings.render.gfx().atlas_size);
        let loader = Arc::new(Loader::new(
            if small { 3 } else { 8 },
            Arc::new(move |e| {
                let _ = p2.send_event(UserEvent::Load(e));
            }),
        ));
        let mut fonts = FontContext::new();
        let fams = ["system-ui".to_string(), "sans-serif".to_string()];
        let ui_face = fonts.resolve(&fams, FaceStyle::new(false, false));
        let ui_bold = fonts.resolve(&fams, FaceStyle::new(true, false));
        Browser {
            proxy,
            profile: None,
            lock,
            active_plugins: Arc::new(Vec::new()),
            plugin_list: Vec::new(),
            swap: None,
            last_memory_check: Instant::now(),
            settings_scroll: 0.0,
            settings_height: 0.0,
            loader,
            system_dark,
            settings,
            settings_hits: Vec::new(),
            gpu: None,
            fonts,
            ui_face,
            ui_bold,
            scene,
            tabs: Vec::new(),
            active: 0,
            next_tab_id: 1,
            address: TextField::default(),
            devtools: None,
            mouse: (0.0, 0.0),
            hover: Hit::None,
            hover_link: None,
            modifiers: ModifiersState::empty(),
            scale: 1.0,
            size: (1, 1),
            drag_scroll: None,
            wheel_latch: None,
            page_fullscreen: false,
            popup: None,
            shield: Shield::default(),
            tools: Tools::default(),
            frame: Default::default(),
            proxies: Default::default(),
            ads: ads_ui::AdUi::default(),
            touch: None,
            start_url,
            cursor: CursorIcon::Default,
            last_title: String::new(),
            atlas_retry: None,
            key_position: String::new(),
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
        let bars = self.bars();
        let bottom = self.devtools_rect().map_or(bars.bottom, |r| r.y.round());
        Rect::new(0.0, bars.top, self.size.0 as f32, (bottom - bars.top).max(0.0))
    }

    /// Viewport size in CSS pixels.
    fn viewport_css(&self) -> (f32, f32) {
        self.viewport_at(self.zoom())
    }

    fn tab_rects(&self) -> Vec<Rect> {
        let n = self.tabs.len().max(1) as f32;
        let bars = self.bars();
        // Some of the strip stays free, to move the window by.
        let avail = self.bar_end(true) - self.s(8.0 + 40.0);
        let w = (avail / n).min(self.s(240.0)).max(self.s(34.0));
        let y = bars.tabs + if self.settings.tabs_below { 0.0 } else { self.s(6.0) };
        // Too many: the one that is shown stays in sight.
        let x = self.s(8.0) - ((self.active + 1) as f32 * w - avail).max(0.0);
        (0..self.tabs.len()).map(|i| Rect::new(x + i as f32 * w, y, w - self.s(4.0), self.s(TAB_H - 6.0))).collect()
    }

    fn new_tab_rect(&self) -> Rect {
        let rects = self.tab_rects();
        let x = rects.last().map_or(self.s(8.0), |r| r.right() + self.s(4.0)).min(self.bar_end(true) - self.s(32.0));
        let y = self.bars().tabs + self.s(if self.settings.tabs_below { 4.0 } else { 8.0 });
        Rect::new(x, y, self.s(28.0), self.s(24.0))
    }

    /// Where tab `i` is closed. Narrow ones only have room for that when
    /// they are shown.
    fn close_rect(&self, i: usize, tab: Rect) -> Option<Rect> {
        let sz = self.s(20.0);
        let narrow = tab.w < self.s(56.0);
        (!narrow || i == self.active).then(|| Rect::new(tab.right() - sz - self.s(if narrow { 4.0 } else { 6.0 }), tab.y + (tab.h - sz) / 2.0, sz, sz))
    }

    fn button_rect(&self, i: usize) -> Rect {
        let sz = self.s(32.0);
        Rect::new(self.s(8.0) + i as f32 * self.s(36.0), self.bars().bar + (self.s(TOOLBAR_H) - sz) / 2.0, sz, sz)
    }

    fn address_rect(&self) -> Rect {
        let x = self.s(8.0 + 3.0 * 36.0 + 6.0);
        let h = self.s(32.0);
        Rect::new(x, self.bars().bar + (self.s(TOOLBAR_H) - h) / 2.0, (self.proxies_rect().x - x - self.s(6.0)).max(10.0), h)
    }

    /// The settings cog at the right end of the toolbar, mirroring the
    /// navigation buttons on the left.
    fn settings_rect(&self) -> Rect {
        let sz = self.s(32.0);
        Rect::new(self.bar_end(false) - self.s(8.0) - sz, self.bars().bar + (self.s(TOOLBAR_H) - sz) / 2.0, sz, sz)
    }

    /// The button of the proxy panel, left of the cog.
    fn proxies_rect(&self) -> Rect {
        let r = self.settings_rect();
        Rect::new(r.x - self.s(36.0), r.y, r.w, r.h)
    }

    /// Open about:settings, switching to an existing settings tab if any.
    fn open_settings_tab(&mut self) {
        if let Some(i) = self.tabs.iter().position(|t| t.url().map_or(false, |u| u.as_str() == SETTINGS_URL)) {
            self.activate(i);
        } else {
            self.open_tab(Url::parse(SETTINGS_URL).unwrap(), true);
        }
    }

    /// A circular reload arrow drawn from shapes (the "↻" glyph is missing
    /// from many system fonts, Android's included).
    fn draw_reload(&mut self, r: Rect, color: Color, bg: Color) {
        let (cx, cy) = (r.x + r.w / 2.0, r.y + r.h / 2.0);
        let rad = self.s(7.0);
        let st = self.s(2.0);
        self.scene.rect(Rect::new(cx - rad, cy - rad, rad * 2.0, rad * 2.0), color, rad);
        let ir = rad - st;
        self.scene.rect(Rect::new(cx - ir, cy - ir, ir * 2.0, ir * 2.0), bg, ir);
        // Open the upper-right quadrant.
        self.scene.rect(Rect::new(cx + self.s(0.5), cy - rad - self.s(1.0), rad + self.s(1.0), rad + self.s(0.5)), bg, 0.0);
        // Arrowhead at the top end of the arc, pointing clockwise.
        let tip = (cx + self.s(3.0), cy - rad + st / 2.0);
        let len = self.s(5.0);
        for deg in [45.0f32, -45.0] {
            let bar = Rect::new(tip.0 - len, tip.1 - st / 2.0, len + st / 2.0, st);
            self.scene.rect_rotated(bar, color, st / 2.0, deg, tip.0, tip.1);
        }
    }

    /// A cog drawn from shapes, so no symbol font has to be loaded.
    fn draw_cog(&mut self, r: Rect, color: Color, bg: Color) {
        let (cx, cy) = (r.x + r.w / 2.0, r.y + r.h / 2.0);
        let outer = self.s(7.0);
        let tooth = Rect::new(cx - self.s(2.0), cy - outer - self.s(2.5), self.s(4.0), (outer + self.s(2.5)) * 2.0);
        for i in 0..4 {
            self.scene.rect_rotated(tooth, color, self.s(1.0), i as f32 * 45.0, cx, cy);
        }
        self.scene.rect(Rect::new(cx - outer, cy - outer, outer * 2.0, outer * 2.0), color, outer);
        let hole = self.s(3.0);
        self.scene.rect(Rect::new(cx - hole, cy - hole, hole * 2.0, hole * 2.0), bg, hole);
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
        if let Some(d) = self.edge(x, y) {
            return Hit::Edge(d);
        }
        let bars = self.bars();
        for (r, h) in self.frame_buttons() {
            if r.contains(x, y) {
                return h;
            }
        }
        if !self.page_fullscreen && (bars.tabs..bars.tabs + self.s(TAB_H)).contains(&y) {
            if self.new_tab_rect().contains(x, y) {
                return Hit::NewTab;
            }
            for (i, r) in self.tab_rects().iter().enumerate() {
                if r.contains(x, y) {
                    if self.close_rect(i, *r).is_some_and(|c| c.contains(x, y)) {
                        return Hit::CloseTab(i);
                    }
                    return Hit::Tab(i);
                }
            }
            return Hit::None;
        }
        if !self.page_fullscreen && (bars.bar..bars.bar + self.s(TOOLBAR_H)).contains(&y) {
            for (i, h) in [Hit::Back, Hit::Forward, Hit::Reload].into_iter().enumerate() {
                if self.button_rect(i).contains(x, y) {
                    return h;
                }
            }
            if self.settings_rect().contains(x, y) {
                return Hit::Settings;
            }
            if self.proxies_rect().contains(x, y) {
                return Hit::Proxies;
            }
            if self.shield_rect().contains(x, y) {
                return Hit::Shield;
            }
            if self.star_rect().contains(x, y) {
                return Hit::Star;
            }
            if self.address_rect().contains(x, y) {
                return Hit::Address;
            }
            return Hit::None;
        }
        if let Some(r) = self.devtools_rect() {
            // The top edge (resize handle) reaches a little into the page.
            if y >= r.y - self.s(3.0) {
                return Hit::DevTools;
            }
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
        let content = self.spawn_content(id, activate);
        self.tabs.push(Tab {
            id,
            nav: 0,
            last_nav: 0,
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
            scrollers: Vec::new(),
            restore_scroll: None,
            hover_link: None,
            pointer: false,
            js: None,
            editing: false,
            hibernated: false,
            report: None,
            playing: false,
            last_active: Instant::now(),
            zoom: 1.0,
            left: None,
        });
        let idx = self.tabs.len() - 1;
        self.navigate_from(idx, url, true, referrer);
        if activate {
            self.activate(idx);
        }
    }

    /// A content thread (page sandbox) for tab `id`.
    fn spawn_content(&self, id: u64, visible: bool) -> ContentHandle {
        let proxy = self.proxy.clone();
        let sink: crate::content::UpdateSink = Arc::new(move |tab, update| {
            let _ = proxy.send_event(UserEvent::Content { tab, update });
        });
        let frozen = self.settings.freeze_background_tabs && !visible;
        let content = ContentHandle::spawn(id, self.loader.clone(), self.settings.clone(), sink, visible, frozen);
        let (vw, vh) = self.viewport_at(self.tabs.iter().find(|t| t.id == id).map_or(1.0, |t| t.zoom()));
        content.send(Cmd::Viewport { w: vw, h: vh });
        content.send(Cmd::Plugins(self.active_plugins.clone()));
        content
    }

    // ------------------------------------------------------------------
    // Low memory: hibernating tabs to disk
    // ------------------------------------------------------------------

    /// Move a background tab to disk: its last frame is saved, and its DOM,
    /// layout, script heap and images are freed.
    fn hibernate(&mut self, idx: usize) -> bool {
        if idx == self.active || idx >= self.tabs.len() {
            return false;
        }
        {
            let t = &self.tabs[idx];
            if t.hibernated || t.is_settings() || t.loading || t.frame.is_none() {
                return false;
            }
        }
        if self.swap.is_none() {
            self.swap = SwapDir::new();
        }
        let Some(swap) = self.swap.as_ref() else { return false };
        let t = &self.tabs[idx];
        let f = t.frame.as_ref().unwrap();
        if let Err(e) = swap.put(t.id, &memory::encode_frame(&f.list, f.height)) {
            eprintln!("raccoon: cannot hibernate tab: {e}");
            return false;
        }
        let fresh = self.spawn_content(self.tabs[idx].id, false);
        let t = &mut self.tabs[idx];
        t.frame = None;
        t.images = HashMap::new();
        t.js = None;
        t.editing = false;
        // Dropping the old handle ends its thread and frees its page.
        t.content = fresh;
        t.hibernated = true;
        t.playing = false;
        true
    }

    /// Bring a hibernated tab back: show its saved frame and reload it live.
    fn wake(&mut self, idx: usize) {
        let id = self.tabs[idx].id;
        self.tabs[idx].hibernated = false;
        let snapshot = self.swap.as_ref().and_then(|s| s.take(id)).and_then(|b| memory::decode_frame(&b));
        let tab = &mut self.tabs[idx];
        tab.restore_scroll = Some(tab.scroll_y);
        if let Some(url) = tab.url().cloned() {
            self.navigate(idx, url, false);
        }
        if let Some((list, height)) = snapshot {
            self.tabs[idx].frame = Some(Frame { list: Arc::new(list), height });
        }
    }

    fn check_memory(&mut self) {
        if !self.settings.memory_saver || self.last_memory_check.elapsed() < MEMORY_CHECK {
            return;
        }
        self.last_memory_check = Instant::now();
        let p = memory::pressure();
        if p == Pressure::None {
            return;
        }
        // Least recently used background tab first.
        let victim = self
            .tabs
            .iter()
            .enumerate()
            .filter(|(i, t)| *i != self.active && !t.hibernated && t.frame.is_some() && !t.is_settings())
            // A tab playing music keeps playing unless memory is critical.
            .filter(|(_, t)| !t.playing || p == Pressure::Critical)
            .min_by_key(|(_, t)| (t.playing, t.last_active))
            .map(|(i, _)| i);
        let mut freed = victim.map_or(false, |i| self.hibernate(i));
        if p == Pressure::Critical {
            self.scene.atlas.clear();
            let active = self.active;
            for (i, t) in self.tabs.iter_mut().enumerate() {
                if i != active && !t.images.is_empty() {
                    t.images = HashMap::new();
                    freed = true;
                }
            }
        }
        if freed {
            memory::trim();
            self.request_redraw();
        }
    }

    // ------------------------------------------------------------------
    // Profiles
    // ------------------------------------------------------------------

    /// After a document commits: remember the visit and offer autofill.
    fn after_commit(&mut self, i: usize, url: &Url) {
        let save_forms = self.settings.save_form_data;
        let Some(p) = self.profile.as_mut() else { return };
        if !matches!(url.scheme(), "http" | "https") {
            return;
        }
        if let Err(e) = p.record_visit(url.as_str(), "") {
            eprintln!("raccoon: cannot record history: {e}");
        }
        if save_forms {
            let site = url.origin().ascii_serialization();
            let logins: Vec<(String, String)> = p.logins(&site).unwrap_or_default().into_iter().map(|l| (l.username, l.password)).collect();
            let fields = p.fields(&site).unwrap_or_default();
            if !logins.is_empty() || !fields.is_empty() {
                self.tabs[i].content.send(Cmd::Autofill { site, logins, fields });
            }
        }
    }

    fn set_profile(&mut self, p: Option<Profile>) {
        crate::site_data::close();
        raccoon_net::cache::set_disk(None);
        crate::site_data::forget();
        self.profile = p;
        self.open_site_data();
        self.forget_bookmarks();
        self.load_decisions();
        self.load_ad_rules();
        self.refresh_plugins();
    }

    fn open_site_data(&mut self) {
        let Some(p) = self.profile.as_ref().filter(|_| self.settings.keep_site_data) else { return };
        raccoon_net::cache::set_disk(Some(p.cache_disk()));
        match p.site_rows() {
            Ok(r) => crate::site_data::open(r),
            Err(e) => eprintln!("raccoon: cannot open site data: {e}"),
        }
    }

    /// Re-check installed plugins against the hashes in the profile. A
    /// plugin whose files changed stops running at once.
    fn refresh_plugins(&mut self) {
        match &self.profile {
            Some(p) => {
                let (active, all) = plugins::verify(&p.enabled_plugins());
                self.active_plugins = Arc::new(active);
                self.plugin_list = all;
            }
            None => {
                self.active_plugins = Arc::new(Vec::new());
                self.plugin_list.clear();
            }
        }
        for t in &self.tabs {
            t.content.send(Cmd::Plugins(self.active_plugins.clone()));
        }
    }

    /// Leave the unlock page for the page the user wanted.
    fn leave_lock(&mut self) {
        self.lock = None;
        let start = std::mem::replace(&mut self.start_url, Url::parse("about:home").unwrap());
        let idxs: Vec<usize> = (0..self.tabs.len()).filter(|&i| self.tabs[i].is_unlock()).collect();
        for i in idxs {
            self.navigate(i, start.clone(), false);
        }
        self.sync_address();
        if start.as_str() == "about:home" {
            self.focus_address();
        }
        self.request_redraw();
    }

    fn submit_lock(&mut self) {
        let Some(l) = self.lock.as_mut() else { return };
        let name = l.fields[0].text.trim().to_owned();
        let creating = l.creating();
        let result = if creating {
            if l.fields[1].text != l.fields[2].text {
                Err("The passwords do not match.".to_string())
            } else {
                Profile::create(&name, &l.fields[1].text)
            }
        } else {
            Profile::unlock(&name, &l.fields[1].text)
        };
        for f in &mut l.fields[1..] {
            zeroize::Zeroize::zeroize(&mut f.text);
            f.caret = 0;
        }
        match result {
            Ok(p) => {
                self.set_profile(Some(p));
                self.leave_lock();
                self.restore_session();
            }
            Err(e) => {
                let mut e = e;
                if let Some(c) = e.get_mut(..1) {
                    c.make_ascii_uppercase();
                }
                l.error = e;
                l.focus = 1;
                self.request_redraw();
            }
        }
    }

    fn lock_profile(&mut self) {
        let name = self.profile.as_ref().map(|p| p.name.clone()).unwrap_or_else(|| "default".into());
        self.save_session(true);
        self.set_profile(None);
        let mut l = LockScreen { profiles: profile::list_profiles(), focus: 1, ..Default::default() };
        l.fields[0].set(&name);
        self.lock = Some(l);
        let a = self.active;
        self.navigate(a, Url::parse(UNLOCK_URL).unwrap(), true);
        self.sync_address();
    }

    fn lock_key(&mut self, key: &Key, text: Option<&str>, ctrl: bool) {
        let pasted = if ctrl && matches!(key, Key::Character(c) if c.eq_ignore_ascii_case("v")) { self.paste() } else { None };
        let Some(l) = self.lock.as_mut() else { return };
        let n = if l.creating() { 3 } else { 2 };
        l.focus = l.focus.min(n - 1);
        match key {
            Key::Named(NamedKey::Enter) => {
                if l.focus + 1 < n && l.fields[l.focus + 1].text.is_empty() {
                    l.focus += 1;
                } else {
                    return self.submit_lock();
                }
            }
            Key::Named(NamedKey::Tab) => {
                l.focus = if self.modifiers.shift_key() { (l.focus + n - 1) % n } else { (l.focus + 1) % n };
            }
            Key::Named(NamedKey::Backspace) => l.fields[l.focus].backspace(),
            Key::Named(NamedKey::Delete) => l.fields[l.focus].delete(),
            _ => {
                if let Some(p) = pasted {
                    l.fields[l.focus].insert(p.trim_end_matches(['\r', '\n']));
                } else if let Some(t) = text {
                    if !ctrl && !t.chars().all(|c| c.is_control()) {
                        l.fields[l.focus].insert(t);
                    }
                }
            }
        }
        l.error.clear();
        self.request_redraw();
    }

    fn lock_click(&mut self, x: f32, y: f32) {
        let Some(l) = self.lock.as_mut() else { return };
        let Some(&(_, a)) = l.hits.iter().find(|(r, _)| r.contains(x, y)) else { return };
        match a {
            LockAction::Field(i) => l.focus = i,
            LockAction::Pick(i) => {
                if let Some(n) = l.profiles.get(i).cloned() {
                    l.fields[0].set(&n);
                    l.focus = 1;
                }
            }
            LockAction::Submit => return self.submit_lock(),
            LockAction::Private => {
                self.set_profile(None);
                return self.leave_lock();
            }
        }
        self.request_redraw();
    }

    /// Make a tab the visible one; others are hidden (and frozen if set).
    fn activate(&mut self, idx: usize) {
        if idx >= self.tabs.len() {
            return;
        }
        if idx != self.active {
            self.set_page_fullscreen(false);
            self.close_popup();
        }
        let old = self.active;
        self.active = idx;
        self.tabs[idx].last_active = Instant::now();
        if self.tabs[idx].hibernated {
            self.wake(idx);
        }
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
        self.drop_tab(idx);
        if self.tabs.is_empty() {
            event_loop.exit();
        }
    }

    fn drop_tab(&mut self, idx: usize) {
        if idx >= self.tabs.len() {
            return;
        }
        // Dropping the handle stops the tab's content thread and sandbox.
        self.drop_prompts(self.tabs[idx].id);
        self.drop_dialogs(self.tabs[idx].id);
        let mut t = self.tabs.remove(idx);
        self.remember_closed(&mut t);
        if let Some(s) = &self.swap {
            s.remove(t.id);
        }
        drop(t);
        if self.tabs.is_empty() {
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
        self.navigate_post(idx, url, push, referrer, None);
    }

    fn navigate_post(&mut self, idx: usize, url: Url, push: bool, referrer: Option<Url>, post: Option<crate::content::FormBody>) {
        let url = raccoon_net::privacy::clean_url(&url);
        // Only the history page itself may clear the history.
        if url.as_str().starts_with(HISTORY_URL) && url.query() == Some("clear=1") {
            if referrer.as_ref().map_or(false, |r| r.as_str().starts_with(HISTORY_URL)) {
                raccoon_net::cache::clear();
                if let Some(p) = self.profile.as_mut() {
                    if let Err(e) = p.clear_history() {
                        eprintln!("raccoon: cannot clear history: {e}");
                    }
                }
            }
            return self.navigate_post(idx, Url::parse(HISTORY_URL).unwrap(), false, None, None);
        }
        if self.own_action(&url, referrer.as_ref()) {
            let mut page = url.clone();
            page.set_query(None);
            return self.navigate_post(idx, page, false, None, None);
        }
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
        let id = tab.id;
        self.drop_prompts(id);
        self.drop_dialogs(id);
        self.close_shield();
        let Some(tab) = self.tabs.get_mut(idx) else { return };
        tab.last_nav += 1;
        tab.nav = tab.last_nav;
        if tab.left.as_ref().is_none_or(|_| !tab.loading) {
            tab.left = Some((tab.pos, tab.history.get(tab.pos).filter(|_| !push).map(|h| (h.url.clone(), h.doc))));
        }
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
        if is_native_url(url.as_str()) {
            // Native page: nothing to load.
            tab.loading = false;
            tab.title = if url.as_str() == UNLOCK_URL { "Profile".into() } else { "Settings".into() };
            tab.hover_link = None;
            self.settings_scroll = 0.0;
            if url.as_str() == SETTINGS_URL {
                self.refresh_plugins();
            }
            if idx == self.active {
                self.sync_address();
            }
            self.request_redraw();
            return;
        }
        tab.loading = true;
        tab.load_started = Instant::now();
        if tools::is_own_page(&url) {
            let html = self.own_page(&url);
            let tab = &mut self.tabs[idx];
            tab.content.send(Cmd::LoadHtml { nav: tab.nav, url, html });
        } else {
            tab.content.send(Cmd::Navigate { nav: tab.nav, url, referrer, post });
        }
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
        let was = tab.pos;
        tab.pos = np as usize;
        let entry = &tab.history[tab.pos];
        let url = entry.url.clone();
        if entry.doc == from_doc && !from_settings && !is_native_url(url.as_str()) && tab.frame.is_some() {
            // Same document: popstate instead of a reload.
            let state = entry.state.clone();
            tab.scroll_y = entry.scroll;
            tab.content.send(Cmd::Scroll(tab.scroll_y));
            tab.content.send(Cmd::PopState { url, state });
        } else {
            tab.restore_scroll = Some(entry.scroll);
            let old = (entry.url.clone(), entry.doc);
            self.navigate(idx, url, false);
            // If that is a download after all, back to where we were.
            if let Some(t) = self.tabs.get_mut(idx) {
                t.left = Some((was, Some(old)));
            }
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
            | LoadEvent::Font { id, .. }
            | LoadEvent::Fetch { id, .. }
            | LoadEvent::Net { id, .. } => *id,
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
        if matches!(update, Update::DevReset | Update::DevConsole(_) | Update::DevNet(_) | Update::DevDom { .. } | Update::DevReveal { .. }) {
            return self.devtools_update(tab_id, update);
        }
        let Some(i) = self.tab_by_id(tab_id) else { return };
        let active = i == self.active;
        // Fullscreen follows the active page; a new document leaves it.
        if active {
            match &update {
                Update::Fullscreen(on) => {
                    self.set_page_fullscreen(*on);
                    return;
                }
                Update::Committed { nav, .. } if *nav == self.tabs[i].nav => {
                    self.set_page_fullscreen(false);
                    self.close_popup();
                }
                _ => {}
            }
        }
        if let Update::Copy(t) = &update {
            if active {
                let t = t.clone();
                self.copy(&t);
            }
            return;
        }
        if let Update::ContextMenu { x, y, info } = update {
            if active {
                self.open_context_menu(tab_id, x, y, info);
            }
            return;
        }
        if let Update::SelectPopup { node, rect, items, selected, font_size } = update {
            if active && !self.tabs[i].is_settings() {
                self.open_popup(tab_id, node, rect, items, selected, font_size);
            }
            return;
        }
        match update {
            Update::Report(r) => {
                self.tabs[i].report = Some(r);
                return self.request_redraw();
            }
            Update::Tell(t) => return self.on_tell(tab_id, t),
            Update::Stayed { nav, back } => return self.stayed(i, nav, back),
            Update::Found { at, total, .. } => {
                if active {
                    self.found(at, total);
                }
                return;
            }
            Update::PickFiles { window, nav, node, multiple, accept } => return self.pick_files(tab_id, tools::FileField::new(window, nav, node), multiple, accept),
            Update::Notice(t) => {
                if active {
                    self.toast(&t, "");
                }
                return;
            }
            Update::Notify { title, body } => return self.notify(tab_id, title, body),
            Update::Picker(s) => return self.picker_update(tab_id, s),
            Update::PickerRules(r) => return self.picked_rules(r),
            Update::ReadClipboard => {
                let text = if active { self.paste() } else { None };
                return self.tabs[i].content.send(Cmd::Clipboard(text.unwrap_or_default()));
            }
            _ => {}
        }
        let (_, vh) = self.viewport_at(self.tabs[i].zoom());
        let tab = &mut self.tabs[i];
        match update {
            Update::Stayed { .. } | Update::Found { .. } | Update::PickFiles { .. } | Update::Notice(_) => {}
            Update::Picker(_) | Update::PickerRules(_) => {}
            Update::Report(_) | Update::Tell(_) | Update::Notify { .. } | Update::ReadClipboard | Update::Embed(_) => {}
            Update::Committed { nav, url, ok } => {
                self.ads.closed(tab_id);
                let tab = &mut self.tabs[i];
                if nav != tab.nav {
                    return;
                }
                tab.scroll_y = 0.0;
                tab.left = None;
                if let Some(h) = tab.history.get_mut(tab.pos) {
                    let frag = h.url.fragment().map(str::to_owned);
                    h.url = url;
                    if h.url.fragment().is_none() {
                        h.url.set_fragment(frag.as_deref());
                    }
                }
                tab.title = display_url(tab.url().unwrap());
                tab.editing = false;
                let url = tab.url().cloned().unwrap();
                if active && !self.address.focused {
                    self.sync_address();
                }
                self.zoom_site(i);
                if ok {
                    self.after_commit(i, &url);
                }
                if active {
                    self.search(0);
                }
            }
            Update::Editing(e) => {
                tab.editing = e;
            }
            Update::FormSubmitted { site, login, fields } => {
                if let (Some(p), true) = (self.profile.as_mut(), self.settings.save_form_data) {
                    if let Some((user, pass)) = login {
                        if let Err(e) = p.save_login(&site, &user, &pass) {
                            eprintln!("raccoon: cannot save login: {e}");
                        }
                    }
                    for (k, v) in fields {
                        let _ = p.save_field(&site, &k, &v);
                    }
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
                    if let (Some(p), Some(u)) = (self.profile.as_mut(), tab.url()) {
                        let _ = p.set_title(u.as_str(), t.trim());
                    }
                    tab.title = if t.trim().is_empty() { tab.url().map(display_url).unwrap_or_default() } else { t };
                }
            }
            Update::Loading(l) => {
                if !tab.is_settings() {
                    tab.loading = l;
                }
                if !l && active && self.tools.stale {
                    self.refresh_own("downloads");
                }
            }
            Update::Hover { link, pointer } => {
                tab.hover_link = link;
                tab.pointer = pointer;
                if active {
                    self.update_cursor();
                }
            }
            Update::Navigate { url, replace, new_tab, referrer, post } => {
                // Pages may not open the browser's own pages.
                if is_native_url(url.as_str()) || (tools::is_own_page(&url) && referrer.as_ref().map_or(true, |r| r.scheme() != "about")) {
                    return;
                }
                if new_tab {
                    self.open_tab_from(url, false, referrer);
                } else {
                    self.navigate_post(i, url, !replace, referrer, post);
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
            Update::Scrollers(r) => {
                tab.scrollers = r;
            }
            Update::Fullscreen(_) => {}
            Update::SelectPopup { .. } | Update::Copy(_) | Update::ContextMenu { .. } => {}
            Update::DevReset | Update::DevConsole(_) | Update::DevNet(_) | Update::DevDom { .. } | Update::DevReveal { .. } => {}
            Update::Print { list, height, title } => {
                let (images, url) = (tab.images.clone(), tab.url().cloned());
                let Some(url) = url else { return };
                // The download list shows how it went.
                let make = move || {
                    let mut fonts = raccoon_engine::FontContext::new();
                    fonts.sync();
                    let data = crate::pdf::write(&list, height, &title, &mut fonts, &images);
                    if let Err(e) = raccoon_net::download::save_bytes(&url, &crate::pdf::file_name(&title), data) {
                        eprintln!("raccoon: cannot save the PDF: {e}");
                    }
                };
                if let Err(e) = std::thread::Builder::new().name("raccoon-pdf".into()).spawn(make) {
                    eprintln!("raccoon: cannot make a PDF: {e}");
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
            Update::Playing(p) => {
                tab.playing = p;
                return;
            }
            Update::MediaFrame { nav, key, image } => {
                if nav != tab.nav || tab.hibernated {
                    return;
                }
                if tab.images_nav != nav {
                    tab.images.clear();
                    tab.images_nav = nav;
                }
                tab.images.insert(key.to_string(), image.clone());
                if active {
                    self.scene.atlas.update_image(&key, &image);
                } else {
                    return;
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

    /// Apply the Appearance setting: UI palette, what pages are told, the
    /// window decorations, and restyle open tabs.
    fn apply_appearance(&mut self) {
        set_color_scheme(&self.settings, self.system_dark);
        if let Some(g) = &self.gpu {
            g.window.set_theme(Some(if theme::is_dark() { winit::window::Theme::Dark } else { winit::window::Theme::Light }));
        }
        for t in &self.tabs {
            t.content.send(Cmd::Settings(self.settings.clone()));
        }
        self.request_redraw();
    }

    fn change_setting(&mut self, action: SettingsAction) {
        if let SettingsAction::Appearance(a) = action {
            if a == settings::Appearance::System {
                self.system_dark = settings::desktop_prefers_dark();
            }
        }
        let s = &mut self.settings;
        match action {
            SettingsAction::Appearance(a) => s.appearance = a,
            SettingsAction::ToggleJs => s.javascript = !s.javascript,
            SettingsAction::MemoryDown => s.js_memory_mb = settings::step(settings::MEMORY_STEPS_MB, s.js_memory_mb, false),
            SettingsAction::MemoryUp => s.js_memory_mb = settings::step(settings::MEMORY_STEPS_MB, s.js_memory_mb, true),
            SettingsAction::TimeDown => s.js_time_limit_s = settings::step(settings::TIME_STEPS_S, s.js_time_limit_s, false),
            SettingsAction::TimeUp => s.js_time_limit_s = settings::step(settings::TIME_STEPS_S, s.js_time_limit_s, true),
            SettingsAction::ToggleFreeze => s.freeze_background_tabs = !s.freeze_background_tabs,
            SettingsAction::Render(q) => {
                s.render = q;
                s.apply_global();
                self.scene.atlas.resize(q.gfx().atlas_size);
                self.scene.atlas.clear();
            }
            SettingsAction::Privacy(l) => {
                s.privacy = l;
                s.apply_global();
            }
            SettingsAction::Identity(i) => {
                s.identity = i;
                s.apply_global();
            }
            SettingsAction::Dns(k) => {
                s.dns = k.to_owned();
                s.apply_global();
            }
            SettingsAction::Proxy(k) => {
                s.proxy = k.to_owned();
                s.apply_global();
            }
            SettingsAction::OpenProxies => return self.toggle_proxies(),
            SettingsAction::Tabs(below) => s.tabs_below = below,
            SettingsAction::AddressBar(below) => s.address_below = below,
            SettingsAction::ToggleSaveForms => s.save_form_data = !s.save_form_data,
            SettingsAction::ToggleSiteData => {
                s.keep_site_data = !s.keep_site_data;
                if s.keep_site_data {
                    self.open_site_data();
                } else {
                    // What was kept so far goes; the session goes on.
                    crate::site_data::close();
                    raccoon_net::cache::clear();
                    raccoon_net::cache::set_disk(None);
                    if let Some(Err(e)) = self.profile.as_ref().map(|p| p.site_rows().and_then(|r| r.clear())) {
                        eprintln!("raccoon: cannot clear site data: {e}");
                    }
                }
            }
            SettingsAction::ToggleRestore => s.restore_tabs = !s.restore_tabs,
            SettingsAction::ClearSiteData => {
                raccoon_net::cache::clear();
                if let Err(e) = crate::site_data::delete() {
                    eprintln!("raccoon: cannot clear site data: {e}");
                }
                self.toast("Cookies and site data were deleted", "Open pages may have to be loaded again.");
                return;
            }
            SettingsAction::ToggleWebGl => {
                s.webgl = !s.webgl;
                s.apply_global();
            }
            SettingsAction::ToggleAdblock => {
                s.adblock = !s.adblock;
                crate::adblock::set_enabled(s.adblock, false);
            }
            SettingsAction::UpdateLists => {
                crate::adblock::update();
                return self.request_redraw();
            }
            SettingsAction::ToggleMemorySaver => s.memory_saver = !s.memory_saver,
            SettingsAction::ClearHistory => {
                raccoon_net::cache::clear();
                if let Some(p) = self.profile.as_mut() {
                    if let Err(e) = p.clear_history() {
                        eprintln!("raccoon: cannot clear history: {e}");
                    }
                }
                self.request_redraw();
                return;
            }
            SettingsAction::ClearForms => {
                if let Some(p) = self.profile.as_mut() {
                    if let Err(e) = p.clear_forms() {
                        eprintln!("raccoon: cannot clear saved logins: {e}");
                    }
                }
                self.request_redraw();
                return;
            }
            SettingsAction::OpenHistory => {
                let a = self.active;
                self.navigate(a, Url::parse(HISTORY_URL).unwrap(), true);
                self.sync_address();
                return;
            }
            SettingsAction::LockProfile => return self.lock_profile(),
            SettingsAction::TogglePlugin(i) => {
                if let (Some(p), Some((info, st))) = (self.profile.as_ref(), self.plugin_list.get(i)) {
                    let r = if *st == plugins::Status::Enabled { p.disable_plugin(&info.id) } else { p.enable_plugin(&info.id) };
                    if let Err(e) = r {
                        eprintln!("raccoon: cannot change plugin: {e}");
                    }
                }
                self.refresh_plugins();
                self.request_redraw();
                return;
            }
        }
        if let Err(e) = self.settings.save() {
            eprintln!("raccoon: cannot save settings: {e}");
        }
        // Also sends the settings to every tab.
        self.apply_appearance();
        self.apply_freeze();
        if matches!(action, SettingsAction::Tabs(_) | SettingsAction::AddressBar(_)) {
            self.send_viewport();
            self.update_hover();
        }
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
            theme::PAGE_BG()
        } else {
            self.tabs.get(self.active).and_then(|t| t.frame.as_ref()).map(|f| f.list.background).unwrap_or(Color::WHITE)
        };
        self.scene.begin(w, h, bg);
        let content = self.content_rect();
        let scale = self.page_scale();
        if settings_page && self.tabs.get(self.active).map_or(false, |t| t.is_unlock()) {
            if self.lock.is_none() {
                // Reached from history with no lock pending: start one.
                let mut l = LockScreen { profiles: profile::list_profiles(), focus: 1, ..Default::default() };
                l.fields[0].set(self.profile.as_ref().map_or("default", |p| p.name.as_str()));
                self.lock = Some(l);
            }
            self.draw_lock();
        } else if settings_page {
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
        self.draw_devtools();
        if !self.page_fullscreen {
            self.draw_chrome();
        }
        self.draw_tools();
        self.draw_picker();
        self.draw_popup();
        self.draw_proxies();
        self.draw_shield();
        self.draw_frame_border();
    }

    // ------------------------------------------------------------------
    // <select> drop-downs
    // ------------------------------------------------------------------

    fn open_popup(&mut self, tab: u64, node: i64, r: [f32; 4], items: Vec<PopupItem>, selected: Option<usize>, font_size: f32) {
        let c = self.content_rect();
        let s = self.page_scale();
        let anchor = Rect::new(c.x + r[0] * s, c.y + r[1] * s, r[2] * s, r[3] * s);
        let font = (font_size.clamp(11.0, 22.0) * s).round();
        let row_h = (font * 1.45).round();
        let pad = (8.0 * s).round();
        let indent = (12.0 * s).round();
        let face = self.ui_face;
        let mut w = anchor.w;
        for it in &items {
            let tw = self.text_width(face, font, &it.label) + 2.0 * pad + if it.nested { indent } else { 0.0 };
            w = w.max(tw.ceil());
        }
        let (ww, wh) = (self.size.0 as f32, self.size.1 as f32);
        w = w.min(ww - 4.0);
        let rows = items.len().min(POPUP_MAX_ROWS);
        let h = rows as f32 * row_h + 2.0 * s;
        let below = anchor.bottom();
        let y = if below + h <= wh || anchor.y - h < c.y { below.min(wh - h).max(c.y) } else { anchor.y - h };
        let x = anchor.x.min(ww - w - 2.0).max(0.0);
        let hover = selected.filter(|&i| !items[i].disabled);
        let first = selected.map_or(0, |i| i.saturating_sub(rows / 2)).min(items.len() - rows);
        self.popup = Some(SelectPopup { tab, node, rect: Rect::new(x, y, w, h), row_h, font, items, hover, first, rows, actions: Vec::new() });
        self.request_redraw();
    }

    /// The right-click menu at viewport point (x, y) (CSS px).
    fn open_context_menu(&mut self, tab: u64, x: f32, y: f32, info: ContextInfo) {
        let mut entries: Vec<(String, Option<MenuAction>)> = Vec::new();
        if let Some(u) = &info.link {
            entries.push(("Open link in new tab".into(), Some(MenuAction::OpenInNewTab(u.clone()))));
            if matches!(u.scheme(), "http" | "https" | "data" | "blob") {
                entries.push(("Save link".into(), Some(MenuAction::Save(u.clone()))));
            }
            entries.push(("Copy link address".into(), Some(MenuAction::Copy(u.to_string()))));
            entries.push((String::new(), None));
        }
        if let Some(src) = &info.image {
            if let Ok(u) = Url::parse(src) {
                if matches!(u.scheme(), "http" | "https" | "data" | "blob") {
                    entries.push(("Save image".into(), Some(MenuAction::Save(u.clone()))));
                }
                entries.push(("Open image in new tab".into(), Some(MenuAction::OpenInNewTab(u))));
            }
            entries.push(("Copy image address".into(), Some(MenuAction::Copy(src.clone()))));
            entries.push((String::new(), None));
        }
        if info.editable {
            let has = info.selection.is_some();
            entries.push(("Cut".into(), has.then_some(MenuAction::Edit(EditCmd::Cut))));
            entries.push(("Copy".into(), has.then_some(MenuAction::Edit(EditCmd::Copy))));
            let clip = self.paste();
            entries.push(("Paste".into(), clip.map(|t| MenuAction::Edit(EditCmd::Paste(t)))));
            entries.push(("Select all".into(), Some(MenuAction::Edit(EditCmd::SelectAll))));
        } else {
            if let Some(t) = &info.selection {
                entries.push(("Copy".into(), Some(MenuAction::Copy(t.clone()))));
            }
            let (can_back, can_fwd) = self.tabs.iter().find(|t| t.id == tab).map_or((false, false), |t| (t.pos > 0, t.pos + 1 < t.history.len()));
            entries.push(("Back".into(), can_back.then_some(MenuAction::Back)));
            entries.push(("Forward".into(), can_fwd.then_some(MenuAction::Forward)));
            entries.push(("Reload".into(), Some(MenuAction::Reload)));
            entries.push((String::new(), None));
            entries.push(("Select all".into(), Some(MenuAction::Edit(EditCmd::SelectAll))));
            if let Some(u) = self.tabs.iter().find(|t| t.id == tab).and_then(|t| t.url()).and_then(inspect_url) {
                entries.push(("View page source".into(), Some(MenuAction::OpenInNewTab(u))));
            }
        }
        while entries.last().map_or(false, |e| e.0.is_empty()) {
            entries.pop();
        }
        if self.ad_page().is_some_and(|u| !crate::adblock::paused(&u)) {
            entries.push((String::new(), None));
            entries.push(("Remove this from the page…".into(), Some(MenuAction::Remove(x, y))));
        }
        if let Some(n) = info.node.filter(|_| self.tabs.iter().any(|t| t.id == tab && !t.is_settings())) {
            entries.push((String::new(), None));
            entries.push(("Inspect".into(), Some(MenuAction::Inspect(n))));
        }
        let mut items = Vec::new();
        let mut actions = Vec::new();
        for (label, act) in entries {
            let sep = label.is_empty();
            items.push(PopupItem { label, disabled: act.is_none(), group: sep, nested: false, option: actions.len() });
            actions.push(act.unwrap_or(MenuAction::Reload));
        }
        let c = self.content_rect();
        let ps = self.page_scale();
        self.show_menu(tab, c.x + x * ps, c.y + y * ps, items, actions);
    }

    /// A menu at this place in the window.
    fn show_menu(&mut self, tab: u64, mx: f32, my: f32, items: Vec<PopupItem>, actions: Vec<MenuAction>) {
        let s = self.scale;
        let font = (13.0 * s).round();
        let row_h = (font * 1.9).round();
        let face = self.ui_face;
        let mut w = 180.0 * s;
        for it in &items {
            w = w.max((self.text_width(face, font, &it.label) + 40.0 * s).ceil());
        }
        let h = items.len() as f32 * row_h + 2.0 * s;
        let (ww, wh) = (self.size.0 as f32, self.size.1 as f32);
        let px = if mx + w > ww { (mx - w).max(0.0) } else { mx };
        let py = if my + h > wh { (my - h).max(0.0) } else { my };
        let rows = items.len();
        self.popup = Some(SelectPopup { tab, node: -1, rect: Rect::new(px, py, w, h), row_h, font, items, hover: None, first: 0, rows, actions });
        self.request_redraw();
    }

    fn close_popup(&mut self) {
        if self.popup.take().is_some() {
            self.request_redraw();
        }
    }

    /// The popup row under device point (x, y).
    fn popup_row(&self, x: f32, y: f32) -> Option<usize> {
        let p = self.popup.as_ref()?;
        if !p.rect.contains(x, y) {
            return None;
        }
        let i = ((y - p.rect.y - self.scale) / p.row_h).floor();
        let i = p.first + (i.max(0.0) as usize).min(p.rows.saturating_sub(1));
        (i < p.items.len()).then_some(i)
    }

    fn choose_popup(&mut self, i: usize) {
        let Some(p) = self.popup.take() else { return };
        let it = &p.items[i];
        if it.disabled || it.group {
            self.popup = Some(p);
            return;
        }
        if !p.actions.is_empty() {
            let act = p.actions[it.option].clone();
            let Some(idx) = self.tab_by_id(p.tab) else { return };
            match act {
                MenuAction::OpenInNewTab(u) => {
                    let referrer = self.tabs[idx].url().cloned();
                    self.open_tab_from(u, false, referrer);
                }
                MenuAction::Save(u) => self.save_from(idx, u),
                MenuAction::Copy(t) => self.copy(&t),
                MenuAction::Edit(e) => self.tabs[idx].content.send(Cmd::Edit(e)),
                MenuAction::Back => self.go(idx, -1),
                MenuAction::Forward => self.go(idx, 1),
                MenuAction::Reload => self.reload(),
                MenuAction::Inspect(n) => self.inspect(n),
                MenuAction::Remove(x, y) => self.start_picker(Some((x, y))),
                MenuAction::Setting(a) => self.change_setting(a),
            }
            self.request_redraw();
            return;
        }
        if let Some(t) = self.tabs.iter().find(|t| t.id == p.tab) {
            t.content.send(Cmd::SelectChoose { node: p.node, option: it.option, toggle: false });
        }
        self.request_redraw();
    }

    fn popup_key(&mut self, key: &Key) {
        let Some(p) = self.popup.as_mut() else { return };
        let n = p.items.len();
        let step = |from: Option<usize>, d: isize, items: &[PopupItem]| -> Option<usize> {
            let mut i = from.map_or(if d > 0 { -1 } else { n as isize }, |i| i as isize);
            loop {
                i += d;
                if i < 0 || i >= n as isize {
                    return from;
                }
                if !items[i as usize].disabled {
                    return Some(i as usize);
                }
            }
        };
        match key {
            Key::Named(NamedKey::ArrowDown) => p.hover = step(p.hover, 1, &p.items),
            Key::Named(NamedKey::ArrowUp) => p.hover = step(p.hover, -1, &p.items),
            Key::Named(NamedKey::Home) => p.hover = step(None, 1, &p.items),
            Key::Named(NamedKey::End) => p.hover = step(None, -1, &p.items),
            Key::Named(NamedKey::PageDown) => {
                for _ in 0..p.rows {
                    p.hover = step(p.hover, 1, &p.items);
                }
            }
            Key::Named(NamedKey::PageUp) => {
                for _ in 0..p.rows {
                    p.hover = step(p.hover, -1, &p.items);
                }
            }
            Key::Named(NamedKey::Enter) | Key::Named(NamedKey::Space) => {
                if let Some(i) = p.hover {
                    self.choose_popup(i);
                } else {
                    self.close_popup();
                }
                return;
            }
            Key::Named(NamedKey::Escape) | Key::Named(NamedKey::Tab) => {
                self.close_popup();
                return;
            }
            Key::Character(c) => {
                // Type-ahead: the next option starting with the letter.
                let c = c.to_lowercase();
                let start = p.hover.map_or(0, |i| i + 1);
                if let Some(i) = (0..n).map(|k| (start + k) % n).find(|&i| !p.items[i].disabled && p.items[i].label.to_lowercase().starts_with(&c)) {
                    p.hover = Some(i);
                }
            }
            _ => {}
        }
        if let Some(h) = p.hover {
            if h < p.first {
                p.first = h;
            } else if h >= p.first + p.rows {
                p.first = h + 1 - p.rows;
            }
        }
        self.request_redraw();
    }

    fn draw_popup(&mut self) {
        let Some(p) = self.popup.take() else { return };
        let s = self.scale;
        let r = p.rect;
        let full = Rect::new(0.0, 0.0, self.size.0 as f32, self.size.1 as f32);
        self.scene.push_clip_rect(full);
        // Soft shadow, border, background.
        for (k, a) in [(6.0, 14u8), (3.0, 22), (1.5, 30)] {
            let g = k * s;
            self.scene.rect(Rect::new(r.x - g / 2.0, r.y - g / 4.0, r.w + g, r.h + g), Color::rgba(0, 0, 0, a), 4.0 * s + g);
        }
        self.scene.rect(r, Color::rgb(0x9a, 0x9a, 0xa4), 3.0 * s);
        let inner = Rect::new(r.x + s, r.y + s, r.w - 2.0 * s, r.h - 2.0 * s);
        self.scene.rect(inner, Color::WHITE, 2.5 * s);
        self.scene.push_clip_rect(inner);
        let face = self.ui_face;
        let m = self.fonts.line_metrics(face, p.font);
        let pad = (8.0 * s).round();
        for (k, i) in (p.first..(p.first + p.rows).min(p.items.len())).enumerate() {
            let it = &p.items[i];
            let row = Rect::new(inner.x, inner.y + k as f32 * p.row_h, inner.w, p.row_h);
            if it.group && it.label.is_empty() {
                self.scene.rect(Rect::new(row.x + 6.0 * s, (row.y + row.h / 2.0).round(), row.w - 12.0 * s, s.max(1.0)), Color::rgb(0xdd, 0xdd, 0xe2), 0.0);
                continue;
            }
            let hovered = p.hover == Some(i);
            if hovered {
                self.scene.rect(row, Color::rgb(0x00, 0x75, 0xff), 0.0);
            }
            let color = if hovered {
                Color::WHITE
            } else if it.group {
                Color::rgb(0x20, 0x20, 0x20)
            } else if it.disabled {
                Color::rgb(0x9a, 0x9a, 0x9a)
            } else {
                Color::rgb(0x10, 0x10, 0x10)
            };
            let x = row.x + pad + if it.nested { (12.0 * s).round() } else { 0.0 };
            let base = row.y + (row.h + m.ascent - m.descent) / 2.0;
            let label = self.ellipsize(face, p.font, &it.label, row.right() - x - pad / 2.0);
            self.scene.text(&mut self.fonts, face, p.font, x.round(), base.round(), color, &label);
            if it.group {
                // Faux bold: draw twice.
                self.scene.text(&mut self.fonts, face, p.font, x.round() + s.max(1.0) * 0.6, base.round(), color, &label);
            }
        }
        if p.items.len() > p.rows {
            // A thin scroll indicator.
            let frac = p.rows as f32 / p.items.len() as f32;
            let th = (inner.h * frac).max(12.0 * s);
            let ty = inner.y + (inner.h - th) * (p.first as f32 / (p.items.len() - p.rows) as f32);
            self.scene.rect(Rect::new(inner.right() - 5.0 * s, ty, 3.0 * s, th), Color::rgba(0, 0, 0, 90), 1.5 * s);
        }
        self.scene.pop_clip_rect();
        self.scene.pop_clip_rect();
        self.popup = Some(p);
    }

    /// Events while a drop-down is open; true when consumed.
    fn popup_event(&mut self, event: &WindowEvent) -> bool {
        if self.popup.is_none() {
            return false;
        }
        match event {
            WindowEvent::CursorMoved { position, .. } => {
                let (x, y) = (position.x as f32, position.y as f32);
                if let Some(i) = self.popup_row(x, y) {
                    let p = self.popup.as_mut().unwrap();
                    let h = (!p.items[i].disabled).then_some(i);
                    if h.is_some() && p.hover != h {
                        p.hover = h;
                        self.request_redraw();
                    }
                }
                false
            }
            WindowEvent::MouseWheel { delta, .. } => {
                let (x, y) = self.mouse;
                if !self.popup.as_ref().unwrap().rect.contains(x, y) {
                    self.close_popup();
                    return false;
                }
                let dy = match delta {
                    MouseScrollDelta::LineDelta(_, y) => -y * 3.0,
                    MouseScrollDelta::PixelDelta(p) => -(p.y as f32) / 20.0,
                };
                let p = self.popup.as_mut().unwrap();
                let max = p.items.len() - p.rows;
                p.first = (p.first as f32 + dy.round()).clamp(0.0, max as f32) as usize;
                self.request_redraw();
                true
            }
            WindowEvent::MouseInput { state, button, .. } => {
                let (x, y) = self.mouse;
                let inside = self.popup.as_ref().unwrap().rect.contains(x, y);
                if *button != MouseButton::Left && inside {
                    return true;
                }
                if !inside {
                    // A press outside closes the popup and is not passed on.
                    if *state == ElementState::Pressed {
                        self.close_popup();
                    }
                    return true;
                }
                if *state == ElementState::Released {
                    if let Some(i) = self.popup_row(x, y) {
                        self.choose_popup(i);
                    }
                }
                true
            }
            WindowEvent::KeyboardInput { event, is_synthetic: false, .. } => {
                if event.state == ElementState::Pressed {
                    let k = event.logical_key.clone();
                    self.popup_key(&k);
                }
                true
            }
            WindowEvent::Resized(_) | WindowEvent::Focused(false) | WindowEvent::ScaleFactorChanged { .. } => {
                self.close_popup();
                false
            }
            _ => false,
        }
    }

    /// Enter or leave page fullscreen (requested by the active page, or
    /// left with Escape / a tab switch).
    fn set_page_fullscreen(&mut self, on: bool) {
        if self.page_fullscreen == on {
            return;
        }
        self.page_fullscreen = on;
        if let Some(g) = &self.gpu {
            g.window.set_fullscreen(on.then_some(winit::window::Fullscreen::Borderless(None)));
        }
        if !on {
            if let Some(t) = self.tabs.get(self.active) {
                t.content.send(Cmd::ExitFullscreen);
            }
        }
        self.send_viewport();
        self.request_redraw();
    }

    // ------------------------------------------------------------------
    // Native pages: widgets
    // ------------------------------------------------------------------

    fn card(&mut self, r: Rect) {
        let s = self.scale;
        self.scene.rect(Rect::new(r.x - 1.0, r.y - 1.0, r.w + 2.0, r.h + 2.0), theme::BORDER(), 12.0 * s);
        self.scene.rect(r, theme::TOOLBAR(), 12.0 * s);
    }

    fn heading(&mut self, x: f32, y: f32, text: &str) -> f32 {
        let h2 = 16.0 * self.scale;
        let bold = self.ui_bold;
        self.scene.text(&mut self.fonts, bold, h2, x, (y + h2).round(), theme::TEXT(), text);
        h2 + 14.0 * self.scale
    }

    /// Title + description on the left of a settings row.
    fn row_text(&mut self, x: f32, y: f32, w: f32, title: &str, desc: &str) {
        let s = self.scale;
        let (label, small) = (14.0 * s, 12.5 * s);
        let face = self.ui_face;
        self.scene.text(&mut self.fonts, face, label, x, (y + label).round(), theme::TEXT(), title);
        let d = self.ellipsize(face, small, desc, w);
        self.scene.text(&mut self.fonts, face, small, x, (y + label + 8.0 * s + small).round(), theme::MUTED(), &d);
    }

    fn checkbox(&mut self, right: f32, cy: f32, on: bool) {
        let s = self.scale;
        let sz = 22.0 * s;
        let r = Rect::new(right - sz, cy - sz / 2.0, sz, sz);
        if on {
            self.scene.rect(r, theme::ACCENT(), 5.0 * s);
            self.icon(r, "✓", Color::WHITE, 16.0 * s);
        } else {
            self.scene.rect(r, theme::DISABLED(), 5.0 * s);
            let inner = Rect::new(r.x + 2.0 * s, r.y + 2.0 * s, r.w - 4.0 * s, r.h - 4.0 * s);
            self.scene.rect(inner, Color::WHITE, 3.5 * s);
        }
    }

    fn button(&mut self, r: Rect, label: &str, action: SettingsAction, danger: bool) {
        let s = self.scale;
        let hovered = r.contains(self.mouse.0, self.mouse.1);
        let bg = if hovered { theme::TAB_HOVER() } else { theme::FIELD() };
        self.scene.rect(r, bg, 8.0 * s);
        let color = if danger { theme::DANGER() } else { theme::TEXT() };
        self.icon(r, label, color, 13.0 * s);
        self.settings_hits.push((r, action));
    }

    /// A row of mutually exclusive choices.
    fn segmented(&mut self, r: Rect, options: &[(&str, SettingsAction, bool)]) {
        let s = self.scale;
        self.scene.rect(r, theme::FIELD(), 9.0 * s);
        let n = options.len().max(1) as f32;
        let w = (r.w - 4.0 * s) / n;
        for (i, (label, action, on)) in options.iter().enumerate() {
            let cell = Rect::new((r.x + 2.0 * s + w * i as f32).round(), r.y + 2.0 * s, w.round(), r.h - 4.0 * s);
            if *on {
                self.scene.rect(cell, theme::ACCENT(), 7.0 * s);
            } else if cell.contains(self.mouse.0, self.mouse.1) {
                self.scene.rect(cell, theme::TAB_HOVER(), 7.0 * s);
            }
            self.icon(cell, label, if *on { Color::WHITE } else { theme::TEXT() }, 13.0 * s);
            self.settings_hits.push((cell, *action));
        }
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
        let top = c.y + sc(36.0) - self.settings_scroll * s;
        let mut y = top;
        self.scene.push_clip_rect(c);
        let pad = sc(20.0);
        let inner_w = col_w - 2.0 * pad;
        let right = x0 + col_w - pad;
        let small = 12.5 * s;
        let label = 14.0 * s;
        let row_h = sc(64.0);

        let h1 = 26.0 * s;
        self.scene.text(&mut self.fonts, bold, h1, x0, (y + h1).round(), theme::TEXT(), "Settings");
        y += h1 + sc(24.0);

        // --- Appearance ------------------------------------------------
        y += self.heading(x0, y, "Appearance");
        let card = Rect::new(x0, y, col_w, sc(118.0));
        self.card(card);
        let ap = self.settings.appearance;
        let desc = match ap {
            settings::Appearance::System => "Follows your desktop's light or dark setting.",
            settings::Appearance::Light => "Light browser interface.",
            settings::Appearance::Dark => "Dark browser interface; sites that support it switch to their dark style.",
        };
        self.row_text(x0 + pad, y + pad, inner_w, &format!("Theme: {}", ap.name()), desc);
        let opts: Vec<(&str, SettingsAction, bool)> = settings::Appearance::ALL.iter().map(|&a| (a.name(), SettingsAction::Appearance(a), a == ap)).collect();
        self.segmented(Rect::new(x0 + pad, y + sc(66.0), inner_w, sc(34.0)), &opts);
        y += card.h + sc(28.0);

        // --- Window ----------------------------------------------------
        y += self.heading(x0, y, "Window");
        let card = Rect::new(x0, y, col_w, 2.0 * row_h + sc(16.0));
        self.card(card);
        let rows: [(&str, &str, bool, fn(bool) -> SettingsAction); 2] = [
            ("Tabs", "The strip with the tabs.", self.settings.tabs_below, SettingsAction::Tabs),
            ("Address bar", "The address field and its buttons.", self.settings.address_below, SettingsAction::AddressBar),
        ];
        let mut ry = y + pad;
        for (i, (title, desc, below, action)) in rows.into_iter().enumerate() {
            if i > 0 {
                self.scene.rect(Rect::new(x0 + pad, ry - sc(8.0), inner_w, sc(1.0).max(1.0)), theme::BORDER(), 0.0);
            }
            self.row_text(x0 + pad, ry, inner_w - sc(200.0), title, desc);
            self.segmented(Rect::new(right - sc(180.0), ry + sc(1.0), sc(180.0), sc(34.0)), &[("Top", action(false), !below), ("Bottom", action(true), below)]);
            ry += row_h;
        }
        y += card.h + sc(28.0);

        // --- Rendering -------------------------------------------------
        y += self.heading(x0, y, "Rendering");
        let card = Rect::new(x0, y, col_w, sc(118.0));
        self.card(card);
        let q = self.settings.render;
        self.row_text(x0 + pad, y + pad, inner_w, &format!("Quality: {}", q.name()), q.describe());
        let opts: Vec<(&str, SettingsAction, bool)> = RenderQuality::ALL.iter().map(|&r| (r.name(), SettingsAction::Render(r), r == q)).collect();
        self.segmented(Rect::new(x0 + pad, y + sc(66.0), inner_w, sc(34.0)), &opts);
        y += card.h + sc(28.0);

        // --- Privacy ---------------------------------------------------
        y += self.heading(x0, y, "Privacy");
        let has_profile = self.profile.is_some();
        let card = Rect::new(x0, y, col_w, sc(118.0) + 2.0 * row_h + sc(56.0));
        self.card(card);
        let lvl = self.settings.privacy;
        self.row_text(x0 + pad, y + pad, inner_w, &format!("Protection: {}", lvl.name()), lvl.describe());
        let opts: Vec<(&str, SettingsAction, bool)> = PrivacyLevel::ALL.iter().map(|&l| (l.name(), SettingsAction::Privacy(l), l == lvl)).collect();
        self.segmented(Rect::new(x0 + pad, y + sc(66.0), inner_w, sc(34.0)), &opts);
        let mut ry = y + sc(118.0) + sc(8.0);
        self.scene.rect(Rect::new(x0 + pad, ry - sc(8.0), inner_w, sc(1.0).max(1.0)), theme::BORDER(), 0.0);
        let desc = if has_profile { "Logins and form entries are encrypted in your profile and filled in on the same site." } else { "Needs an unlocked profile; without one nothing is saved." };
        self.row_text(x0 + pad, ry, inner_w - sc(60.0), "Remember passwords and form entries", desc);
        self.checkbox(right, ry + sc(18.0), self.settings.save_form_data);
        self.settings_hits.push((Rect::new(x0, ry - sc(8.0), col_w, row_h), SettingsAction::ToggleSaveForms));
        ry += row_h;
        self.scene.rect(Rect::new(x0 + pad, ry - sc(8.0), inner_w, sc(1.0).max(1.0)), theme::BORDER(), 0.0);
        let desc = if has_profile { "You stay logged in to sites after a restart. Encrypted in your profile." } else { "Needs an unlocked profile; without one it is gone when Raccoon closes." };
        self.row_text(x0 + pad, ry, inner_w - sc(60.0), "Keep cookies and site data", desc);
        self.checkbox(right, ry + sc(18.0), self.settings.keep_site_data);
        self.settings_hits.push((Rect::new(x0, ry - sc(8.0), col_w, row_h), SettingsAction::ToggleSiteData));
        ry += row_h;
        self.scene.rect(Rect::new(x0 + pad, ry - sc(8.0), inner_w, sc(1.0).max(1.0)), theme::BORDER(), 0.0);
        let bw = (inner_w - sc(24.0)) / 4.0;
        let bh = sc(34.0);
        self.button(Rect::new(x0 + pad, ry, bw, bh), "View history", SettingsAction::OpenHistory, false);
        if has_profile {
            self.button(Rect::new(x0 + pad + bw + sc(8.0), ry, bw, bh), "Clear history", SettingsAction::ClearHistory, true);
            self.button(Rect::new(x0 + pad + 2.0 * (bw + sc(8.0)), ry, bw, bh), "Clear logins", SettingsAction::ClearForms, true);
        }
        self.button(Rect::new(x0 + pad + 3.0 * (bw + sc(8.0)), ry, bw, bh), "Clear site data", SettingsAction::ClearSiteData, true);
        y += card.h + sc(28.0);

        // --- Browser identity (user agent) -----------------------------
        y += self.heading(x0, y, "Browser identity");
        let card = Rect::new(x0, y, col_w, sc(142.0));
        self.card(card);
        let id = self.settings.identity;
        self.row_text(x0 + pad, y + pad, inner_w, &format!("Sites see: {} (reload open pages to apply)", id.name()), id.describe());
        // "Custom" needs its text in settings.conf.
        let has_custom = !self.settings.custom_user_agent.is_empty();
        let opts: Vec<(&str, SettingsAction, bool)> =
            settings::Identity::ALL.iter().filter(|&&i| i != settings::Identity::Custom || has_custom || i == id).map(|&i| (i.name(), SettingsAction::Identity(i), i == id)).collect();
        self.segmented(Rect::new(x0 + pad, y + sc(66.0), inner_w, sc(34.0)), &opts);
        let ua = self.ellipsize(face, small, raccoon_net::user_agent(), inner_w);
        self.scene.text(&mut self.fonts, face, small, x0 + pad, (y + sc(112.0) + small).round(), theme::MUTED(), &ua);
        y += card.h + sc(28.0);

        // --- Connection ------------------------------------------------
        y += self.heading(x0, y, "Connection");
        let card = Rect::new(x0, y, col_w, sc(232.0));
        self.card(card);
        let error = raccoon_net::route::error();
        let (dns, proxy) = (self.settings.dns.clone(), self.settings.proxy.clone());
        let desc = match (dns.as_str(), &error) {
            (_, Some(e)) => format!("Nothing can be loaded: {e}."),
            _ if !proxy.is_empty() => "The proxy finds the addresses of sites; this is not used.".to_string(),
            ("", _) => "The system asks, usually unencrypted: your network can see which sites you visit.".to_string(),
            _ => "Encrypted (DNS over HTTPS or TLS), and never sent in the clear instead.".to_string(),
        };
        self.row_text(x0 + pad, y + pad, inner_w, "Finding the addresses of sites (DNS)", &desc);
        // Own addresses are written in settings.conf.
        let mut opts = vec![("System", SettingsAction::Dns(""), dns.is_empty())];
        opts.extend(raccoon_net::dns::SERVERS.iter().map(|x| (x.1, SettingsAction::Dns(x.0), dns == x.0)));
        if !self.settings.custom_dns.is_empty() || dns == "custom" {
            opts.push(("Custom", SettingsAction::Dns("custom"), dns == "custom"));
        }
        self.segmented(Rect::new(x0 + pad, y + sc(68.0), inner_w, sc(34.0)), &opts);
        let desc = match proxy.as_str() {
            "" => "Sites are reached directly and see your address.",
            "tor" | "tor-browser" => "Hides your address and opens .onion sites. Tor, or Tor Browser, must be running.",
            _ => "All connections go through your proxies.",
        };
        self.row_text(x0 + pad, y + sc(122.0), inner_w - sc(170.0), "Proxy", desc);
        self.button(Rect::new(right - sc(150.0), y + sc(124.0), sc(150.0), sc(34.0)), "Proxies and chains…", SettingsAction::OpenProxies, false);
        let mut opts = vec![("None", SettingsAction::Proxy(""), proxy.is_empty())];
        opts.extend(raccoon_net::route::PROXIES.iter().map(|x| (x.1, SettingsAction::Proxy(x.0), proxy == x.0)));
        if !self.settings.custom_proxy.is_empty() || proxy == "custom" {
            opts.push(("Mine", SettingsAction::Proxy("custom"), proxy == "custom"));
        }
        self.segmented(Rect::new(x0 + pad, y + sc(176.0), inner_w, sc(34.0)), &opts);
        y += card.h + sc(28.0);

        // --- Memory ----------------------------------------------------
        y += self.heading(x0, y, "Memory");
        let card = Rect::new(x0, y, col_w, row_h + sc(56.0));
        self.card(card);
        let ry = y + pad;
        self.row_text(x0 + pad, ry, inner_w - sc(60.0), "Memory saver", "When the system runs low on RAM, background tabs are moved to disk and reloaded when you return.");
        self.checkbox(right, ry + sc(18.0), self.settings.memory_saver);
        self.settings_hits.push((Rect::new(x0, ry - sc(8.0), col_w, row_h), SettingsAction::ToggleMemorySaver));
        let on_disk = self.tabs.iter().filter(|t| t.hibernated).count();
        let info = match (memory::info(), memory::resident_mb()) {
            (Some(m), Some(r)) => format!("System: {} MB free of {} MB · Raccoon UI process: {} MB · {} tab(s) on disk", m.available_mb, m.total_mb, r, on_disk),
            _ => format!("{on_disk} tab(s) on disk"),
        };
        let info = self.ellipsize(face, small, &info, inner_w);
        self.scene.text(&mut self.fonts, face, small, x0 + pad, (ry + row_h + small).round(), theme::MUTED(), &info);
        y += card.h + sc(28.0);

        // --- JavaScript -------------------------------------------------
        y += self.heading(x0, y, "JavaScript");
        let card = Rect::new(x0, y, col_w, sc(5.0 * 64.0 + 16.0));
        self.card(card);
        let mut ry = y + pad;
        let rows: [(&str, &str, Option<SettingsAction>, Option<(SettingsAction, SettingsAction, String)>, bool); 5] = [
            ("Enable JavaScript", "Runs page scripts in a separate sandbox for each page. Applies to pages you open or reload.", Some(SettingsAction::ToggleJs), None, self.settings.javascript),
            ("3D graphics (WebGL)", "Lets pages draw with the graphics card, in games and maps for example. Applies to pages you open or reload.", Some(SettingsAction::ToggleWebGl), None, self.settings.webgl),
            ("Memory limit per page", "A page whose scripts need more than this has its scripts stopped.", None, Some((SettingsAction::MemoryDown, SettingsAction::MemoryUp, format_mb(self.settings.js_memory_mb))), false),
            ("Time limit per script task", "A script, timer or event handler that runs longer than this is interrupted.", None, Some((SettingsAction::TimeDown, SettingsAction::TimeUp, format!("{} s", self.settings.js_time_limit_s))), false),
            ("Freeze tabs that are not open", "Pauses all scripts, timers and animations in background tabs until you switch to them.", Some(SettingsAction::ToggleFreeze), None, self.settings.freeze_background_tabs),
        ];
        for (i, (title, desc, toggle, stepper, on)) in rows.into_iter().enumerate() {
            if i > 0 {
                self.scene.rect(Rect::new(x0 + pad, ry - sc(8.0), inner_w, sc(1.0).max(1.0)), theme::BORDER(), 0.0);
            }
            self.row_text(x0 + pad, ry, inner_w - sc(170.0), title, desc);
            let cy = ry + sc(18.0);
            if let Some(action) = toggle {
                self.checkbox(right, cy, on);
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
                    self.scene.rect(r, if hovered { theme::TAB_HOVER() } else { theme::FIELD() }, sc(8.0));
                    self.icon(r, g, theme::TEXT(), sc(18.0));
                }
                self.icon(r_val, &value, theme::TEXT(), label);
                self.settings_hits.push((r_down, down));
                self.settings_hits.push((r_up, up));
            }
            ry += row_h;
        }
        y += card.h + sc(28.0);

        // --- Profile ---------------------------------------------------
        y += self.heading(x0, y, "Profile");
        let card = Rect::new(x0, y, col_w, 2.0 * row_h + sc(16.0));
        self.card(card);
        let ry = y + pad;
        let (title, desc, btn) = match &self.profile {
            Some(p) => (
                format!("Profile \"{}\" is unlocked", p.name),
                "History, logins and plugin approvals are stored encrypted with your password.".to_string(),
                "Lock profile",
            ),
            None => ("No profile".to_string(), "This is a private session: nothing is written to disk.".to_string(), "Unlock or create"),
        };
        self.row_text(x0 + pad, ry, inner_w - sc(170.0), &title, &desc);
        self.button(Rect::new(right - sc(150.0), ry + sc(1.0), sc(150.0), sc(34.0)), btn, SettingsAction::LockProfile, false);
        let ry = ry + row_h;
        self.scene.rect(Rect::new(x0 + pad, ry - sc(8.0), inner_w, sc(1.0).max(1.0)), theme::BORDER(), 0.0);
        let desc = if has_profile { "When you unlock your profile. If this is off, Ctrl+Shift+T brings them back one by one." } else { "Needs an unlocked profile." };
        self.row_text(x0 + pad, ry, inner_w - sc(60.0), "Open the tabs of the last session", desc);
        self.checkbox(right, ry + sc(18.0), self.settings.restore_tabs);
        self.settings_hits.push((Rect::new(x0, ry - sc(8.0), col_w, row_h), SettingsAction::ToggleRestore));
        y += card.h + sc(28.0);

        // --- Plugins ---------------------------------------------------
        y += self.heading(x0, y, "Plugins");
        let (status, may_update) = self.ad_status();
        let card = Rect::new(x0, y, col_w, row_h + sc(16.0));
        self.card(card);
        let ry = y + pad;
        self.row_text(x0 + pad, ry, inner_w - sc(if may_update { 200.0 } else { 60.0 }), "AdBlock", &status);
        self.checkbox(right, ry + sc(18.0), self.settings.adblock);
        // The button lies over the row, and the first hit counts.
        if may_update {
            self.button(Rect::new(right - sc(180.0), ry + sc(1.0), sc(130.0), sc(34.0)), "Update lists", SettingsAction::UpdateLists, false);
        }
        self.settings_hits.push((Rect::new(x0, ry - sc(8.0), col_w, row_h), SettingsAction::ToggleAdblock));
        y += card.h + sc(12.0);
        let dir = profile::plugins_dir().map(|d| d.display().to_string()).unwrap_or_default();
        if !has_profile || self.plugin_list.is_empty() {
            let card = Rect::new(x0, y, col_w, sc(64.0));
            self.card(card);
            let msg = if !has_profile {
                "Plugins only run in an unlocked profile, which records which plugins you approved.".to_string()
            } else {
                format!("No plugins installed. Put a plugin folder (plugin.conf + content.js) in {dir}.")
            };
            let msg = self.ellipsize(face, small, &msg, inner_w);
            self.scene.text(&mut self.fonts, face, small, x0 + pad, (y + sc(26.0) + small / 2.0).round(), theme::MUTED(), &msg);
            y += card.h + sc(28.0);
        } else {
            let n = self.plugin_list.len();
            let card = Rect::new(x0, y, col_w, row_h * n as f32 + sc(16.0));
            self.card(card);
            let mut ry = y + pad;
            let list: Vec<(String, String, plugins::Status)> = self.plugin_list.iter().map(|(p, st)| (p.name.clone(), p.description.clone(), *st)).collect();
            for (i, (name, desc, st)) in list.into_iter().enumerate() {
                if i > 0 {
                    self.scene.rect(Rect::new(x0 + pad, ry - sc(8.0), inner_w, sc(1.0).max(1.0)), theme::BORDER(), 0.0);
                }
                let desc = match st {
                    plugins::Status::Modified => "Its files changed since you enabled it, so it does not run. Click to trust this version.".to_string(),
                    _ => desc,
                };
                self.row_text(x0 + pad, ry, inner_w - sc(60.0), &name, &desc);
                if st == plugins::Status::Modified {
                    let r = Rect::new(right - sc(22.0), ry + sc(7.0), sc(22.0), sc(22.0));
                    self.scene.rect(r, theme::DANGER(), sc(5.0));
                    self.icon(r, "!", Color::WHITE, sc(15.0));
                } else {
                    self.checkbox(right, ry + sc(18.0), st == plugins::Status::Enabled);
                }
                self.settings_hits.push((Rect::new(x0, ry - sc(8.0), col_w, row_h), SettingsAction::TogglePlugin(i)));
                ry += row_h;
            }
            y += card.h + sc(28.0);
        }

        // --- Script sandboxes ------------------------------------------
        y += self.heading(x0, y, "Script sandboxes");
        let rows: Vec<(String, String, String, f32)> = self
            .tabs
            .iter()
            .filter(|t| !t.is_settings())
            .map(|t| {
                let (state, mem, frac) = match (&t.js, t.hibernated) {
                    (_, true) => ("On disk".to_string(), "Saved to disk to free memory; reloads when opened.".to_string(), 0.0),
                    (None, _) => ("Starting".to_string(), String::new(), 0.0),
                    (Some(js), _) => {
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
            self.scene.text(&mut self.fonts, face, small, x0, (y + small).round(), theme::MUTED(), "No other tabs are open.");
            y += small + sc(12.0);
        }
        for (title, state, mem, frac) in rows {
            let rh = sc(54.0);
            let r = Rect::new(x0, y, col_w, rh);
            self.scene.rect(Rect::new(r.x - 1.0, r.y - 1.0, r.w + 2.0, r.h + 2.0), theme::BORDER(), sc(10.0));
            self.scene.rect(r, theme::TOOLBAR(), sc(10.0));
            let t = self.ellipsize(face, label, &title, col_w * 0.55);
            self.scene.text(&mut self.fonts, face, label, x0 + sc(14.0), (y + sc(10.0) + label).round(), theme::TEXT(), &t);
            self.scene.text(&mut self.fonts, face, small, x0 + sc(14.0), (y + sc(16.0) + label + small).round(), theme::MUTED(), &mem);
            let sw = self.text_width(face, small, &state);
            let color = if state.starts_with("Stopped") { theme::DANGER() } else if state == "Frozen" || state == "On disk" { theme::ACCENT() } else { theme::MUTED() };
            self.scene.text(&mut self.fonts, face, small, (x0 + col_w - sc(14.0) - sw).round(), (y + sc(10.0) + label).round(), color, &state);
            let mw = sc(120.0);
            let m = Rect::new(x0 + col_w - sc(14.0) - mw, y + rh - sc(16.0), mw, sc(4.0));
            self.scene.rect(m, theme::FIELD(), sc(2.0));
            if frac > 0.0 {
                self.scene.rect(Rect::new(m.x, m.y, (m.w * frac).max(sc(2.0)), m.h), theme::ACCENT(), sc(2.0));
            }
            y += rh + sc(10.0);
        }
        y += sc(14.0);
        let note = format!("Saved to {}", Settings::path_display());
        let note = self.ellipsize(face, small, &note, col_w);
        self.scene.text(&mut self.fonts, face, small, x0, (y + small).round(), theme::MUTED(), &note);
        y += small + sc(36.0);
        self.settings_height = (y - top) / s;
        // Clicks only count inside the visible page area.
        self.settings_hits.retain(|(r, _)| r.y + r.h > c.y && r.y < c.y + c.h);
        self.scene.pop_clip_rect();
    }

    /// The native profile unlock / create page.
    fn draw_lock(&mut self) {
        let Some(mut l) = self.lock.take() else { return };
        l.hits.clear();
        let c = self.content_rect();
        let s = self.scale;
        let sc = move |v: f32| v * s;
        let face = self.ui_face;
        let bold = self.ui_bold;
        let creating = l.creating();
        let w = (c.w - sc(48.0)).min(sc(440.0));
        let x0 = (c.x + (c.w - w) / 2.0).round();
        let nfields = if creating { 3 } else { 2 };
        let chips = !l.profiles.is_empty();
        let h = sc(150.0) + sc(70.0) * nfields as f32 + sc(56.0) + if chips { sc(44.0) } else { 0.0 } + if l.error.is_empty() { 0.0 } else { sc(26.0) };
        let mut y = (c.y + ((c.h - h) / 2.0).max(sc(24.0))).round();
        self.scene.push_clip_rect(c);
        let card = Rect::new(x0, y, w, h);
        self.card(card);
        let pad = sc(28.0);
        let iw = w - 2.0 * pad;
        y += pad;
        let h1 = 22.0 * s;
        let title = if creating { "Create a profile" } else { "Unlock your profile" };
        self.scene.text(&mut self.fonts, bold, h1, x0 + pad, (y + h1).round(), theme::TEXT(), title);
        y += h1 + sc(10.0);
        let small = 12.5 * s;
        let sub = if creating {
            "Your history, logins and plugin approvals are encrypted with this password. It cannot be recovered."
        } else {
            "Enter the password of this profile. Only what a page needs is decrypted, when it is needed."
        };
        // Two lines of description.
        let words: Vec<&str> = sub.split(' ').collect();
        let mut line = String::new();
        let mut lines = Vec::new();
        for wd in words {
            let cand = if line.is_empty() { wd.to_string() } else { format!("{line} {wd}") };
            if self.text_width(face, small, &cand) > iw && !line.is_empty() {
                lines.push(std::mem::take(&mut line));
                line = wd.to_string();
            } else {
                line = cand;
            }
        }
        lines.push(line);
        for ln in lines.iter().take(3) {
            self.scene.text(&mut self.fonts, face, small, x0 + pad, (y + small).round(), theme::MUTED(), ln);
            y += small + sc(6.0);
        }
        y += sc(14.0);
        if chips {
            let mut x = x0 + pad;
            for (i, name) in l.profiles.clone().iter().enumerate() {
                let tw = self.text_width(face, small, name) + sc(24.0);
                if x + tw > x0 + pad + iw {
                    break;
                }
                let r = Rect::new(x, y, tw, sc(30.0));
                let sel = l.fields[0].text.trim() == name;
                self.scene.rect(r, if sel { theme::ACCENT() } else { theme::FIELD() }, sc(15.0));
                self.icon(r, name, if sel { Color::WHITE } else { theme::TEXT() }, small);
                l.hits.push((r, LockAction::Pick(i)));
                x += tw + sc(8.0);
            }
            y += sc(44.0);
        }
        let labels = ["Profile name", "Password", "Repeat password"];
        for i in 0..nfields {
            self.scene.text(&mut self.fonts, face, small, x0 + pad, (y + small).round(), theme::MUTED(), labels[i]);
            y += small + sc(8.0);
            let r = Rect::new(x0 + pad, y, iw, sc(38.0));
            let focused = l.focus == i;
            if focused {
                self.scene.rect(Rect::new(r.x - sc(2.0), r.y - sc(2.0), r.w + sc(4.0), r.h + sc(4.0)), theme::ACCENT(), sc(10.0));
            }
            self.scene.rect(r, if focused { theme::FIELD_FOCUS() } else { theme::FIELD() }, sc(8.0));
            let shown = if i == 0 { l.fields[i].text.clone() } else { "•".repeat(l.fields[i].text.chars().count()) };
            let fs = UI_FONT * s;
            let tx = r.x + sc(12.0);
            let base = r.y + r.h / 2.0 + fs * 0.36;
            self.scene.text(&mut self.fonts, face, fs, tx.round(), base.round(), theme::TEXT(), &shown);
            if focused {
                let before: String = if i == 0 { l.fields[i].text.chars().take(l.fields[i].caret).collect() } else { "•".repeat(l.fields[i].caret) };
                let cx = tx + self.text_width(face, fs, &before);
                self.scene.rect(Rect::new(cx.round(), r.y + sc(9.0), sc(1.5).max(1.0), r.h - sc(18.0)), theme::TEXT(), 0.0);
            }
            l.hits.push((r, LockAction::Field(i)));
            y += sc(38.0) + sc(24.0) - small - sc(8.0) + sc(8.0);
        }
        if !l.error.is_empty() {
            let e = self.ellipsize(face, small, &l.error, iw);
            self.scene.text(&mut self.fonts, face, small, x0 + pad, (y + small).round(), theme::DANGER(), &e);
            y += sc(26.0);
        }
        y += sc(6.0);
        let r = Rect::new(x0 + pad, y, iw, sc(40.0));
        let hovered = r.contains(self.mouse.0, self.mouse.1);
        self.scene.rect(r, if hovered { Color::rgb(0x5a, 0x4c, 0x80) } else { theme::ACCENT() }, sc(9.0));
        self.icon(r, if creating { "Create profile" } else { "Unlock" }, Color::WHITE, 14.0 * s);
        l.hits.push((r, LockAction::Submit));
        y += sc(52.0);
        let r = Rect::new(x0 + pad, y, iw, sc(28.0));
        let hovered = r.contains(self.mouse.0, self.mouse.1);
        self.icon(r, "Continue without a profile (nothing is saved)", if hovered { theme::ACCENT() } else { theme::MUTED() }, small);
        l.hits.push((r, LockAction::Private));
        self.scene.pop_clip_rect();
        self.lock = Some(l);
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
        let bars = self.bars();
        let (tabs_below, address_below) = (self.settings.tabs_below, self.settings.address_below);
        self.scene.rect(Rect::new(0.0, bars.tabs, w, self.s(TAB_H)), theme::STRIP(), 0.0);
        let rects = self.tab_rects();
        for (i, r) in rects.iter().enumerate() {
            let active = i == self.active;
            if active {
                // Round, but not at the side of the page.
                self.scene.rect(*r, theme::TAB_ACTIVE(), self.s(8.0));
                let y = if tabs_below { r.y } else { r.bottom() - self.s(8.0) };
                self.scene.rect(Rect::new(r.x, y, r.w, self.s(8.0)), theme::TAB_ACTIVE(), 0.0);
            } else if matches!(self.hover, Hit::Tab(j) | Hit::CloseTab(j) if j == i) {
                self.scene.rect(*r, theme::TAB_HOVER(), self.s(8.0));
            }
            // Narrow ones show how their title begins.
            let narrow = r.w < self.s(56.0);
            let loading = self.tabs[i].loading && !narrow;
            let title = self.tabs[i].title.clone();
            let close = self.close_rect(i, *r);
            let max = r.w - self.s(44.0);
            let face = if active { self.ui_bold } else { self.ui_face };
            let label = if narrow { title.chars().take(8).collect() } else { self.ellipsize(face, font, &title, max) };
            let m = self.fonts.line_metrics(face, font);
            let base = r.y + (r.h + m.ascent - m.descent) / 2.0;
            if loading {
                self.scene.rect(Rect::new(r.x + self.s(9.0), base - self.s(8.0), self.s(7.0), self.s(7.0)), theme::ACCENT(), self.s(3.5));
            }
            let tx = r.x + self.s(if narrow { 6.0 } else if loading { 22.0 } else { 12.0 });
            let end = self.s(match (narrow, close.is_some()) {
                (false, _) => 28.0,
                (true, true) => 24.0,
                (true, false) => 4.0,
            });
            self.scene.push_clip_rect(Rect::new(r.x, r.y, (r.w - end).max(0.0), r.h));
            self.scene.text(&mut self.fonts, face, font, tx.round(), base.round(), if active { theme::TEXT() } else { theme::MUTED() }, &label);
            self.scene.pop_clip_rect();
            let Some(cr) = close else { continue };
            if self.hover == Hit::CloseTab(i) {
                self.scene.rect(cr, theme::HOVER(), self.s(10.0));
            }
            self.icon(cr, "×", theme::MUTED(), self.s(16.0));
        }
        let nt = self.new_tab_rect();
        if rects.last().is_some_and(|r| r.right() > nt.x) {
            self.scene.rect(Rect::new(nt.x, bars.tabs, w - nt.x, self.s(TAB_H)), theme::STRIP(), 0.0);
        }
        if self.hover == Hit::NewTab {
            self.scene.rect(nt, theme::HOVER(), self.s(6.0));
        }
        self.icon(nt, "+", theme::TEXT(), self.s(18.0));

        // Toolbar.
        let tb = Rect::new(0.0, bars.bar, w, self.s(TOOLBAR_H));
        self.scene.rect(tb, theme::TOOLBAR(), 0.0);
        // (at the side of the page)
        let edge = |t: f32| Rect::new(0.0, if address_below { tb.y } else { tb.bottom() - t }, w, t);
        self.scene.rect(edge(self.s(1.0).max(1.0)), theme::BORDER(), 0.0);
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
            let hovered = self.hover == hit && enabled;
            if hovered {
                self.scene.rect(r, theme::HOVER(), self.s(16.0));
            }
            if glyph == "↻" {
                self.draw_reload(r, theme::TEXT(), if hovered { theme::HOVER_ON_TOOLBAR() } else { theme::TOOLBAR() });
            } else {
                self.icon(r, glyph, if enabled { theme::TEXT() } else { theme::DISABLED() }, self.s(18.0));
            }
        }

        let sr = self.settings_rect();
        let settings_open = self.tabs.get(self.active).and_then(|t| t.url()).map_or(false, |u| u.as_str() == SETTINGS_URL);
        if self.hover == Hit::Settings || settings_open {
            self.scene.rect(sr, theme::HOVER(), self.s(16.0));
        }
        self.draw_cog(sr, theme::TEXT(), if self.hover == Hit::Settings || settings_open { theme::HOVER_ON_TOOLBAR() } else { theme::TOOLBAR() });

        self.draw_proxies_button();
        self.draw_frame_buttons();

        // Address field.
        let ar = self.address_rect();
        let focused = self.address.focused;
        if focused {
            self.scene.rect(Rect::new(ar.x - self.s(2.0), ar.y - self.s(2.0), ar.w + self.s(4.0), ar.h + self.s(4.0)), theme::ACCENT(), self.s(18.0));
        }
        self.scene.rect(ar, if focused { theme::FIELD_FOCUS() } else { theme::FIELD() }, self.s(16.0));
        let pad = self.s(14.0);
        let face = self.ui_face;
        let m = self.fonts.line_metrics(face, font);
        let base = (ar.y + (ar.h + m.ascent - m.descent) / 2.0).round();
        self.draw_shield_icon();
        let pad = pad + self.draw_address_end(ar, if focused { theme::FIELD_FOCUS() } else { theme::FIELD() });
        let left = self.s(SHIELD_W) + self.s(4.0);
        let inner = Rect::new(ar.x + left, ar.y, (ar.w - left - pad).max(0.0), ar.h);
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
            self.scene.text(&mut self.fonts, face, font, tx, base, theme::MUTED(), "Search or enter address");
        } else {
            if focused && self.address.all_selected && !text.is_empty() {
                let tw = self.text_width(face, font, &text);
                self.scene.rect(Rect::new(tx, base - m.ascent, tw, m.ascent + m.descent), theme::SELECTION(), self.s(2.0));
            }
            let (scheme_end, color_main) = split_for_display(&text, focused);
            if scheme_end > 0 && !focused {
                let a = &text[..scheme_end];
                let adv = self.scene.text(&mut self.fonts, face, font, tx, base, theme::MUTED(), a);
                self.scene.text(&mut self.fonts, face, font, tx + adv, base, color_main, &text[scheme_end..]);
            } else {
                self.scene.text(&mut self.fonts, face, font, tx, base, theme::TEXT(), &text);
            }
            if focused && !self.address.all_selected {
                self.scene.rect(Rect::new((tx + caret_x_rel).round(), base - m.ascent, self.s(1.5).max(1.0), m.ascent + m.descent), theme::TEXT(), 0.0);
            }
        }
        self.scene.pop_clip_rect();

        // Loading progress line.
        if loading {
            if let Some(t) = self.tabs.get(self.active) {
                let el = t.load_started.elapsed().as_secs_f32();
                let p = 1.0 - (-el * 1.2).exp();
                let line = edge(self.s(2.0));
                self.scene.rect(Rect::new(line.x, line.y, w * (0.1 + 0.85 * p), line.h), theme::ACCENT(), 0.0);
            }
        }

        // Scrollbar.
        if let Some((_, thumb)) = self.scrollbar() {
            self.scene.rect(thumb, theme::SCROLL_THUMB(), thumb.w / 2.0);
        }

        // Status bubble (hovered link).
        if let Some(link) = self.hover_link.clone() {
            let text = display_url(&link);
            let small = font * 0.92;
            let maxw = (w * 0.6).max(self.s(100.0));
            let label = self.ellipsize(face, small, &text, maxw);
            let tw = self.text_width(face, small, &label);
            let bh = self.s(24.0);
            let r = Rect::new(self.s(4.0), bars.bottom - bh - self.s(4.0), tw + self.s(16.0), bh);
            self.scene.rect(Rect::new(r.x - 1.0, r.y - 1.0, r.w + 2.0, r.h + 2.0), theme::BORDER(), self.s(6.0));
            self.scene.rect(r, theme::STATUS_BG(), self.s(6.0));
            let m2 = self.fonts.line_metrics(face, small);
            let b2 = (r.y + (r.h + m2.ascent - m2.descent) / 2.0).round();
            let lx = r.x + self.s(8.0);
            self.scene.text(&mut self.fonts, face, small, lx, b2, theme::TEXT(), &label);
        }
        self.scene.pop_clip_rect();
    }

    fn redraw(&mut self) {
        if self.gpu.is_none() {
            return;
        }
        self.build_scene();
        // Large live pictures get smaller each time the atlas is too full.
        // If that does not help, not every frame is worth another try.
        if self.scene.overflowed() && self.atlas_retry.map_or(true, |t| Instant::now() >= t) {
            for _ in 0..4 {
                self.scene.atlas.clear();
                self.build_scene();
                if !self.scene.overflowed() {
                    break;
                }
            }
            self.atlas_retry = self.scene.overflowed().then(|| Instant::now() + Duration::from_secs(2));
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
        self.close_popup();
        let (_, vh) = self.viewport_css();
        if self.tabs.get(self.active).map_or(false, |t| t.is_settings() && !t.is_unlock()) {
            let max = (self.settings_height - vh).max(0.0);
            let ny = (self.settings_scroll + dy).clamp(0.0, max);
            if ny != self.settings_scroll {
                self.settings_scroll = ny;
                self.request_redraw();
            }
            return;
        }
        // The innermost scroll container under the mouse that can still
        // scroll this way takes the wheel; otherwise the page scrolls.
        let c = self.content_rect();
        let (mx, my) = ((self.mouse.0 - c.x) / self.page_scale(), (self.mouse.1 - c.y) / self.page_scale());
        let latched = self.wheel_latch.filter(|(_, t)| t.elapsed() < Duration::from_millis(400)).map(|(n, _)| n);
        if let Some(t) = self.tabs.get_mut(self.active) {
            let inside = mx >= 0.0 && my >= 0.0 && self.mouse.0 < c.x + c.w && self.mouse.1 < c.y + c.h;
            if inside {
                let py = my + t.scroll_y;
                if let Some(n) = latched {
                    if let Some(r) = t.scrollers.iter_mut().find(|r| r.node == n) {
                        let y = if r.fixed { my } else { py };
                        if r.rect.contains(mx, y) {
                            self.wheel_latch = Some((n, Instant::now()));
                            let ny = (r.y + dy).clamp(0.0, r.max_y);
                            let d = ny - r.y;
                            if d != 0.0 {
                                r.y = ny;
                                t.content.send(Cmd::ScrollBox { node: r.node.0 as i64, dx: 0.0, dy: d });
                            }
                            return;
                        }
                    }
                }
                if let Some(r) = t.scrollers.iter_mut().rev().find(|r| {
                    let y = if r.fixed { my } else { py };
                    r.rect.contains(mx, y) && r.can_scroll(0.0, dy)
                }) {
                    let ny = (r.y + dy).clamp(0.0, r.max_y);
                    let d = ny - r.y;
                    r.y = ny;
                    t.content.send(Cmd::ScrollBox { node: r.node.0 as i64, dx: 0.0, dy: d });
                    self.wheel_latch = Some((r.node, Instant::now()));
                    return;
                }
            }
            self.wheel_latch = None;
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
        let scale = self.page_scale();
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
            Some(t) if hit == Hit::Content && t.is_unlock() => (None, self.lock.as_ref().map_or(false, |l| l.hits.iter().any(|(r, a)| r.contains(self.mouse.0, self.mouse.1) && !matches!(a, LockAction::Field(_))))),
            Some(_) if hit == Hit::Content => (None, self.settings_hits.iter().any(|(r, _)| r.contains(self.mouse.0, self.mouse.1))),
            _ => (None, false),
        };
        let dev = if hit == Hit::DevTools { self.devtools_hit_at(self.mouse.0, self.mouse.1) } else { None };
        let cursor = if dev == Some(DevHit::Resize) {
            CursorIcon::RowResize
        } else if dev == Some(DevHit::Input) {
            CursorIcon::Text
        } else if dev.is_some() {
            CursorIcon::Pointer
        } else if let Hit::Edge(d) = hit {
            d.into()
        } else if pointer || link.is_some() || matches!(hit, Hit::Tab(_) | Hit::CloseTab(_) | Hit::NewTab | Hit::Back | Hit::Forward | Hit::Reload | Hit::Settings | Hit::Proxies | Hit::Star) {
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

    /// The page sees the button go down now; the click follows on release.
    fn page_mouse_down(&mut self, button: MouseButton) {
        let (x, y) = self.mouse;
        let Some(t) = self.tabs.get(self.active) else { return };
        if t.is_settings() || t.is_unlock() {
            return;
        }
        let c = self.content_rect();
        let m = self.modifiers;
        t.content.send(Cmd::MouseDown {
            x: (x - c.x) / self.page_scale(),
            y: (y - c.y) / self.page_scale(),
            button: if button == MouseButton::Middle { 1 } else { 0 },
            mods: Mods { ctrl: m.control_key(), shift: m.shift_key(), alt: m.alt_key(), meta: m.super_key() },
        });
    }

    fn click(&mut self, button: MouseButton, event_loop: &ActiveEventLoop) {
        let (x, y) = self.mouse;
        let hit = self.hit(x, y);
        if hit != Hit::Address && self.address.focused {
            self.address.focused = false;
            self.hide_soft_keyboard();
        }
        match (hit, button) {
            (Hit::Tab(i), MouseButton::Middle) | (Hit::CloseTab(i), _) => self.close_tab(i, event_loop),
            (Hit::Tab(i), _) => self.activate(i),
            (Hit::NewTab, _) => {
                self.open_tab(Url::parse("about:home").unwrap(), true);
                self.focus_address();
            }
            (Hit::Settings, _) => self.open_settings_tab(),
            (Hit::Proxies, MouseButton::Left) => self.toggle_proxies(),
            (Hit::Minimize | Hit::Maximize, MouseButton::Left) => self.frame_click(hit),
            // As the window system would ask for it.
            (Hit::CloseWindow, MouseButton::Left) => event_loop.exit(),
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
            (Hit::Shield, _) => self.toggle_shield(),
            (Hit::Star, _) => self.toggle_bookmark(),
            (Hit::Address, _) => {
                if !self.address.focused {
                    self.focus_address();
                } else {
                    // Place the caret near the click.
                    let ar = self.address_rect();
                    let rel = x - ar.x - self.s(SHIELD_W + 4.0);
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
                let unlock_page = self.tabs.get(self.active).map_or(false, |t| t.is_unlock());
                if unlock_page {
                    if button == MouseButton::Left {
                        self.lock_click(x, y);
                    }
                } else if settings_page {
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
                        x: (x - c.x) / self.page_scale(),
                        y: (y - c.y) / self.page_scale(),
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

    /// The active tab shows a web page (not a browser page).
    fn page_tab(&self) -> bool {
        self.tabs.get(self.active).map_or(false, |t| !t.is_settings() && !t.is_unlock())
    }

    fn focus_address(&mut self) {
        if let Some(p) = &mut self.devtools {
            p.input.focused = false;
        }
        self.address.focused = true;
        self.address.all_selected = !self.address.text.is_empty();
        self.address.caret = self.address.len();
        self.show_soft_keyboard();
        self.request_redraw();
    }

    /// Open the Android on-screen keyboard (no-op elsewhere).
    fn show_soft_keyboard(&self) {
        #[cfg(target_os = "android")]
        if let Some(app) = &self.android_app {
            app.show_soft_input(true);
        }
    }

    /// Close the Android on-screen keyboard (no-op elsewhere).
    fn hide_soft_keyboard(&self) {
        #[cfg(target_os = "android")]
        if let Some(app) = &self.android_app {
            app.hide_soft_input(false);
        }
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
        let mut forward = false;
        // Developer tools: F12, Ctrl+Shift+I, and Ctrl+Shift+K / C for the
        // console / inspector, as in Firefox.
        let shift = self.modifiers.shift_key();
        let dev_tool = match key {
            Key::Named(NamedKey::F12) => Some(None),
            Key::Character(c) if ctrl && shift => match c.to_lowercase().as_str() {
                "i" => Some(None),
                "k" => Some(Some(Tool::Console)),
                "c" => Some(Some(Tool::Code)),
                _ => None,
            },
            _ => None,
        };
        if let Some(tool) = dev_tool {
            if tool.is_some() && self.devtools.is_some() {
                // Switch to that tool (or close when it is already shown).
                self.toggle_devtools(tool);
            } else {
                self.toggle_devtools(tool);
            }
            return;
        }
        if self.devtools_key(key, text, ctrl) {
            return;
        }
        // Global shortcuts.
        match key {
            Key::Character(c) if ctrl => {
                match c.to_lowercase().as_str() {
                    "l" => self.focus_address(),
                    "t" if shift => self.reopen_tab(),
                    "f" => self.open_find(),
                    "g" => self.find_next(if shift { -1 } else { 1 }),
                    "+" | "=" => self.zoom_by(1),
                    "-" | "_" => self.zoom_by(-1),
                    "0" => self.zoom_by(0),
                    "d" => self.toggle_bookmark(),
                    "o" if shift => self.open_own(tools::BOOKMARKS_URL),
                    "x" if shift => self.start_picker(None),
                    "j" => self.open_own(tools::DOWNLOADS_URL),
                    "h" => self.open_own(HISTORY_URL),
                    n @ ("1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9") => {
                        // 9 is the last one, however many there are.
                        let i = if n == "9" { self.tabs.len().saturating_sub(1) } else { n.parse::<usize>().unwrap() - 1 };
                        if i < self.tabs.len() {
                            self.activate(i);
                        }
                    }
                    "t" => {
                        self.open_tab(Url::parse("about:home").unwrap(), true);
                        self.focus_address();
                    }
                    "w" => {
                        let a = self.active;
                        self.close_tab(a, event_loop);
                    }
                    // With Shift: nothing from the cache.
                    "r" => {
                        if self.modifiers.shift_key() {
                            if let Some(t) = self.tabs.get(self.active) {
                                t.content.send(Cmd::Bypass);
                            }
                        }
                        self.reload()
                    }
                    "q" => event_loop.exit(),
                    "p" if self.page_tab() => {
                        if let Some(t) = self.tabs.get(self.active) {
                            t.content.send(Cmd::Print);
                        }
                    }
                    "u" => {
                        if let Some(u) = self.tabs.get(self.active).and_then(|t| t.url()).and_then(inspect_url) {
                            self.open_tab(u, true);
                        }
                    }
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
                    "a" | "c" | "x" if self.page_tab() => {
                        let cmd = match c.to_lowercase().as_str() {
                            "a" => EditCmd::SelectAll,
                            "c" => EditCmd::Copy,
                            _ => EditCmd::Cut,
                        };
                        if let Some(t) = self.tabs.get(self.active) {
                            t.content.send(Cmd::Edit(cmd));
                        }
                    }
                    "v" if self.page_tab() && self.tabs.get(self.active).map_or(false, |t| t.editing) => {
                        if let Some(p) = self.paste() {
                            if let Some(t) = self.tabs.get(self.active) {
                                t.content.send(Cmd::Edit(EditCmd::Paste(p)));
                            }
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
                    // Other combinations (Ctrl+Z undo, page shortcuts) go to the page.
                    _ => forward = !self.address.focused && self.page_tab(),
                }
                self.request_redraw();
                if !forward {
                    return;
                }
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
            Key::Named(NamedKey::F3) => return self.find_next(if shift { -1 } else { 1 }),
            _ => {}
        }

        if !self.address.focused && self.lock.is_some() && self.tabs.get(self.active).map_or(false, |t| t.is_unlock()) {
            return self.lock_key(key, text, ctrl);
        }

        if self.address.focused {
            match key {
                Key::Named(NamedKey::Enter) => {
                    let url = raccoon_net::fixup_input(&self.address.text);
                    self.address.focused = false;
                    self.hide_soft_keyboard();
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

        // Keys go to the page (its scripts and focused text field).
        let editing = self.tabs.get(self.active).map_or(false, |t| t.editing);
        if let Some(t) = self.tabs.get(self.active) {
            let name = match key {
                Key::Character(c) => Some(c.to_string()),
                Key::Named(NamedKey::Space) => Some(" ".to_string()),
                Key::Named(n) => Some(format!("{n:?}")),
                _ => None,
            };
            if let Some(k) = name {
                let m = self.modifiers;
                let mods = Mods { ctrl: m.control_key(), shift: m.shift_key(), alt: m.alt_key(), meta: m.super_key() };
                t.content.send(Cmd::Key { key: k, code: self.key_position.clone(), mods, text: text.map(str::to_owned) });
            }
        }
        if editing {
            // The key edits the page's text field instead of scrolling.
            return;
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
        for t in &self.tabs {
            let (w, h) = self.viewport_at(t.zoom());
            t.content.send(Cmd::Viewport { w, h });
        }
    }

    fn create_gpu(&mut self, event_loop: &ActiveEventLoop) {
        let attrs = Window::default_attributes()
            .with_title("Raccoon")
            .with_inner_size(LogicalSize::new(1280.0, 860.0))
            .with_min_inner_size(LogicalSize::new(460.0, 240.0))
            .with_decorations(!frame_ui::OWN);
        // The system's shadow stays.
        #[cfg(windows)]
        let attrs = winit::platform::windows::WindowAttributesExtWindows::with_undecorated_shadow(attrs, true);
        #[cfg(all(unix, not(target_os = "android"), not(target_os = "macos")))]
        let attrs = {
            use winit::platform::wayland::WindowAttributesExtWayland;
            use winit::platform::x11::WindowAttributesExtX11;
            let attrs = WindowAttributesExtWayland::with_name(attrs, "raccoon", "raccoon");
            WindowAttributesExtX11::with_name(attrs, "raccoon", "raccoon")
        };
        #[cfg(not(target_os = "android"))]
        let attrs = {
            let icon = raccoon_gfx::decode_image(include_bytes!("../../assets/icon-128.png"));
            attrs.with_window_icon(icon.and_then(|i| winit::window::Icon::from_rgba(i.pixels, i.width, i.height).ok()))
        };
        let window = match event_loop.create_window(attrs) {
            Ok(w) => Arc::new(w),
            Err(e) => {
                eprintln!("raccoon: cannot create window: {e}");
                event_loop.exit();
                return;
            }
        };
        // Appearance: System follows what the window system reports, when it does.
        if let Some(t) = window.theme() {
            self.system_dark = t == winit::window::Theme::Dark;
            set_color_scheme(&self.settings, self.system_dark);
        }
        window.set_theme(Some(if theme::is_dark() { winit::window::Theme::Dark } else { winit::window::Theme::Light }));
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
                self.scene.atlas.separate = true;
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
        return (0, theme::TEXT());
    }
    for p in ["https://", "http://"] {
        if text.starts_with(p) {
            return (p.len(), theme::TEXT());
        }
    }
    (0, theme::TEXT())
}

impl ApplicationHandler<UserEvent> for Browser {
    fn new_events(&mut self, _event_loop: &ActiveEventLoop, cause: StartCause) {
        if matches!(cause, StartCause::ResumeTimeReached { .. }) {
            self.check_memory();
        }
    }

    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.gpu.is_none() {
            self.create_gpu(event_loop);
        }
        if self.tabs.is_empty() {
            if self.lock.is_some() {
                self.open_tab(Url::parse(UNLOCK_URL).unwrap(), true);
            } else {
                let url = self.start_url.clone();
                self.open_tab(url, true);
                if self.start_url.as_str() == "about:home" {
                    self.focus_address();
                }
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
            UserEvent::Download(i) => self.on_download(i),
            UserEvent::Proxies => self.request_redraw(),
            UserEvent::Files { tab, field, chosen } => self.files_chosen(tab, field, chosen),
            #[cfg(target_os = "android")]
            UserEvent::Link(url) => {
                if self.lock.is_some() {
                    self.start_url = url;
                } else {
                    self.open_tab(url, true);
                    self.request_redraw();
                }
            }
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, window: WindowId, event: WindowEvent) {
        if let WindowEvent::CursorMoved { position, .. } = &event {
            self.mouse = (position.x as f32, position.y as f32);
        }
        if self.frame_event(&event) || self.popup_event(&event) || self.proxies_event(&event) || self.shield_event(&event) || self.tools_event(&event) || self.picker_event(&event) {
            return;
        }
        match event {
            WindowEvent::CloseRequested => event_loop.exit(),
            WindowEvent::Resized(size) => {
                self.size = (size.width.max(1), size.height.max(1));
                self.frame_changed();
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
                if self.devtools_drag(self.mouse.1) {
                    return;
                }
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
                    MouseScrollDelta::PixelDelta(p) => -(p.y as f32) / self.page_scale(),
                };
                if self.modifiers.control_key() && self.hit(self.mouse.0, self.mouse.1) == Hit::Content {
                    self.zoom_wheel(match delta {
                        MouseScrollDelta::LineDelta(_, y) => y,
                        MouseScrollDelta::PixelDelta(p) => p.y as f32 / (60.0 * self.scale),
                    });
                    return;
                }
                if self.hit(self.mouse.0, self.mouse.1) == Hit::DevTools {
                    self.devtools_scroll(dy);
                } else {
                    self.scroll_by(dy);
                }
                self.update_hover();
            }
            WindowEvent::MouseInput { state, button, .. } => {
                let hit = self.hit(self.mouse.0, self.mouse.1);
                match state {
                    ElementState::Pressed => {
                        if hit == Hit::DevTools {
                            if button == MouseButton::Left {
                                self.devtools_press(self.mouse.0, self.mouse.1);
                            }
                            return;
                        }
                        if let Some(p) = &mut self.devtools {
                            p.input.focused = false;
                        }
                        // Free places are only in the bars.
                        if hit == Hit::None && button == MouseButton::Left {
                            self.bar_press();
                        }
                        if button == MouseButton::Right && matches!(hit, Hit::None | Hit::Tab(_) | Hit::NewTab) {
                            self.open_bar_menu();
                        }
                        if hit == Hit::Content && matches!(button, MouseButton::Left | MouseButton::Middle) {
                            self.page_mouse_down(button);
                        }
                        if hit == Hit::Content && button == MouseButton::Right && self.page_tab() {
                            let c = self.content_rect();
                            if let Some(t) = self.tabs.get(self.active) {
                                t.content.send(Cmd::ContextMenu { x: (self.mouse.0 - c.x) / self.page_scale(), y: (self.mouse.1 - c.y) / self.page_scale() });
                            }
                        }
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
                        if let Some(p) = &mut self.devtools {
                            if p.resizing.take().is_some() || hit == Hit::DevTools {
                                return;
                            }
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
                                let dy = (last - y) / self.page_scale();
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
                                // A tap does what a mouse click does, everywhere
                                // (but it does not take hold of the window).
                                self.frame.tap = true;
                                for state in [ElementState::Pressed, ElementState::Released] {
                                    self.window_event(event_loop, window, WindowEvent::MouseInput { device_id: winit::event::DeviceId::dummy(), state, button: MouseButton::Left });
                                }
                                self.frame.tap = false;
                                self.hover_link = None;
                            }
                        }
                    }
                    TouchPhase::Cancelled => self.touch = None,
                }
            }
            WindowEvent::KeyboardInput { event, is_synthetic: false, .. } => {
                if event.state == ElementState::Pressed && self.page_fullscreen && event.logical_key == Key::Named(NamedKey::Escape) {
                    self.set_page_fullscreen(false);
                } else if event.state == ElementState::Pressed {
                    let text = event.text.as_ref().map(|s| s.to_string());
                    // Android's key map gives Enter/Tab as characters.
                    let key = match &event.logical_key {
                        Key::Character(c) if c == "\n" || c == "\r" => Key::Named(NamedKey::Enter),
                        Key::Character(c) if c == "\t" => Key::Named(NamedKey::Tab),
                        k => k.clone(),
                    };
                    self.key_position = match event.physical_key {
                        winit::keyboard::PhysicalKey::Code(c) => format!("{c:?}"),
                        _ => String::new(),
                    };
                    self.key(&key, text.as_deref(), event_loop);
                }
            }
            WindowEvent::ThemeChanged(t) => {
                let dark = t == winit::window::Theme::Dark;
                if dark != self.system_dark && self.settings.appearance == settings::Appearance::System {
                    self.system_dark = dark;
                    self.apply_appearance();
                }
            }
            WindowEvent::Ime(winit::event::Ime::Commit(s)) => {
                if let Some(p) = self.devtools.as_mut().filter(|p| p.input.focused) {
                    p.input.insert(&s);
                    self.request_redraw();
                } else if self.address.focused {
                    self.address.insert(&s);
                    self.request_redraw();
                }
            }
            _ => {}
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        self.save_session(false);
        if self.settings.memory_saver && memory::info().is_some() {
            self.check_memory();
            event_loop.set_control_flow(ControlFlow::WaitUntil(self.last_memory_check + MEMORY_CHECK));
        } else {
            event_loop.set_control_flow(ControlFlow::Wait);
        }
        if let Some(t) = self.ad_tick().into_iter().chain(self.toast_ends()).chain(self.proxies_tick()).min() {
            event_loop.set_control_flow(ControlFlow::WaitUntil(t));
        }
    }

    fn exiting(&mut self, _event_loop: &ActiveEventLoop) {
        self.save_session(true);
        // Tear down GPU resources while the window still exists.
        self.gpu = None;
        self.tabs.clear();
        // Wipes the swap directory and its key.
        self.swap = None;
        crate::site_data::close();
        raccoon_net::cache::flush();
        self.profile = None;
        let _ = &self.proxy;
    }
}

fn html_escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// about:history, generated from the profile. Only the rows shown are
/// decrypted.
fn history_page(profile: Option<&mut Profile>, query: Option<&str>) -> String {
    let mut out = String::from(
        "<!DOCTYPE html><html><head><meta charset=utf-8><title>History</title><style>\
         html{background:#f6f5f9}body{font-family:system-ui,sans-serif;max-width:860px;margin:32px auto;padding:0 20px;color:#1f2330;background:#f6f5f9}\
         h1{font-size:26px;margin:0 0 18px}form{display:flex;gap:8px;margin-bottom:18px}\
         input{flex:1;padding:8px 10px;border:1px solid #d6d3df;border-radius:8px;font-size:14px}\
         button{padding:8px 14px;border:0;border-radius:8px;background:#6b5b95;color:#fff;font-size:14px}\
         .e{display:block;padding:10px 14px;margin:0 0 6px;background:#fff;border:1px solid #e3e1ea;border-radius:10px;text-decoration:none;color:#1f2330}\
         .t{font-size:14px;white-space:nowrap;overflow:hidden;text-overflow:ellipsis}.u{font-size:12px;color:#6a7080;white-space:nowrap;overflow:hidden;text-overflow:ellipsis}\
         .m{color:#6a7080;font-size:13px}.d{color:#b03030}\
         @media (prefers-color-scheme: dark){html,body{background:#1c1b22;color:#fbfbfe}.e{background:#2b2a33;border-color:#45434f;color:#fbfbfe}\
         input{background:#2b2a33;color:#fbfbfe;border-color:#45434f}.u,.m{color:#b4b2c2}.d{color:#ff8484}button{background:#8a76c8}}\
         </style></head><body><h1>History</h1>",
    );
    let Some(p) = profile else {
        out.push_str("<p class=m>No profile is unlocked, so nothing is remembered. Unlock a profile from Settings to keep history.</p></body></html>");
        return out;
    };
    let q = query.unwrap_or("").trim();
    out.push_str(&format!(
        "<form action='about:history'><input name=q placeholder='Search history' value=\"{}\"><button>Search</button></form>",
        html_escape(q)
    ));
    let entries = if q.is_empty() { p.recent(300, 0) } else { p.search(q, 300) };
    match entries {
        Err(e) => out.push_str(&format!("<p class=d>Cannot read history: {}</p>", html_escape(&e))),
        Ok(v) if v.is_empty() => out.push_str("<p class=m>Nothing here yet.</p>"),
        Ok(v) => {
            let total = p.history_count().unwrap_or(v.len());
            out.push_str(&format!("<p class=m>{} of {} pages · stored encrypted in profile \"{}\" · <a class=d href='about:history?clear=1'>Clear all history</a></p>", v.len(), total, html_escape(&p.name)));
            for e in v {
                let title = if e.title.is_empty() { e.url.clone() } else { e.title.clone() };
                out.push_str(&format!(
                    "<a class=e href=\"{0}\"><div class=t>{1}</div><div class=u>{2} · {3} visit{4}</div></a>",
                    html_escape(&e.url),
                    html_escape(&title),
                    html_escape(&e.url),
                    e.visits,
                    if e.visits == 1 { "" } else { "s" }
                ));
            }
        }
    }
    out.push_str("</body></html>");
    out
}
