// SPDX-License-Identifier: AGPL-3.0-or-later
//! The shield in the address bar: how safe the connection is, who vouches
//! for the site, and what its page uses. Also the questions pages put to
//! the user, and the messages they send.

use super::*;
use crate::permissions::{self, Ask, Feature, Report, Tell, Use};
use raccoon_net::tls::{self, Connection};

/// Buttons of a question do nothing for so long after it appears: a page
/// must not get a click that was meant for something else.
const ARMED: Duration = Duration::from_millis(600);
const TOAST: Duration = Duration::from_secs(7);
const GOOD: Color = Color::rgb(0x2e, 0x9e, 0x5b);
const WARN: Color = Color::rgb(0xd0, 0x8a, 0x12);

#[derive(Debug, Clone, Copy, PartialEq)]
enum Action {
    /// Next state of a permission: ask, allow, block.
    Cycle(Feature),
    Forget,
    /// AdBlock: open the picker, pause here or go on, undo the picker.
    Pick,
    PauseAds,
    ForgetPicked,
    /// yes, and for good.
    Answer(bool, bool),
}

struct Prompt {
    tab: u64,
    report: Arc<Report>,
    ask: Arc<Ask>,
    shown: Option<Instant>,
}

struct Toast {
    title: String,
    body: String,
    until: Instant,
}

#[derive(Default)]
pub(super) struct Shield {
    open: bool,
    scroll: f32,
    /// Where the panel or question was drawn, and what can be clicked.
    rect: Option<Rect>,
    hits: Vec<(Rect, Action)>,
    over: f32,
    prompts: Vec<Prompt>,
    toasts: Vec<Toast>,
}

/// How well a page is protected on its way here.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Safety {
    /// Raccoon's own page or a local file.
    Local,
    Strong,
    Good,
    /// Encrypted, but parts of the page came in the open.
    Weakened(u32),
    None,
}

impl Safety {
    fn of(url: &Url, conn: Option<&Connection>, report: Option<&Report>) -> Safety {
        match url.scheme() {
            "https" => {
                let plain: u32 = report.map_or(0, |r| r.hosts().iter().map(|h| h.1.plain).sum());
                match conn {
                    _ if plain > 0 => Safety::Weakened(plain),
                    Some(c) if c.protocol == "TLS 1.3" => Safety::Strong,
                    _ => Safety::Good,
                }
            }
            _ if permissions::is_secure(url) || matches!(url.scheme(), "data" | "blob" | "inspect" | "raccoon") => Safety::Local,
            _ => Safety::None,
        }
    }

    fn color(self) -> Color {
        match self {
            Safety::Local => theme::MUTED(),
            Safety::Strong | Safety::Good => GOOD,
            Safety::Weakened(_) => WARN,
            Safety::None => theme::DANGER(),
        }
    }

    fn title(self) -> &'static str {
        match self {
            Safety::Local => "On this computer",
            Safety::Strong => "Secure connection: strong",
            Safety::Good => "Secure connection: good",
            Safety::Weakened(_) => "Connection only partly secure",
            Safety::None => "Connection not secure",
        }
    }

    fn about(self) -> String {
        match self {
            Safety::Local => "This page does not come from the network.".into(),
            Safety::Strong => "Encrypted with the newest protocol. Nobody on the way can read or change this page.".into(),
            Safety::Good => "Encrypted. Nobody on the way can read or change this page, but the server does not offer the newest protocol.".into(),
            Safety::Weakened(n) => format!("The page itself is encrypted, but {n} of its pictures or other parts were not. Others could see or change those."),
            Safety::None => "Anyone between you and the site can read and change this page. Do not enter passwords or card numbers.".into(),
        }
    }
}

enum Row {
    Heading(&'static str),
    Text(String, Color),
    Pair(&'static str, String),
    Permission(Feature, Option<bool>, Option<Use>),
    Server(String, String, Color),
    Button(&'static str, Action),
}

impl Browser {
    fn shield_report(&self) -> Option<Arc<Report>> {
        self.tabs.get(self.active)?.report.clone()
    }

    pub(super) fn shield_rect(&self) -> Rect {
        let a = self.address_rect();
        Rect::new(a.x, a.y, self.s(SHIELD_W), a.h)
    }

    pub(super) fn toggle_shield(&mut self) {
        self.shield.open = !self.shield.open;
        self.shield.scroll = 0.0;
        self.request_redraw();
    }

    pub(super) fn close_shield(&mut self) {
        if std::mem::take(&mut self.shield.open) {
            self.request_redraw();
        }
    }

    /// A tab leaves its page: questions of that page are moot.
    pub(super) fn drop_prompts(&mut self, tab: u64) {
        self.shield.prompts.retain(|p| {
            if p.tab == tab {
                p.ask.dismiss();
                p.report.settled(&p.ask);
            }
            p.tab != tab
        });
    }

    pub(super) fn on_tell(&mut self, tab: u64, tell: Tell) {
        match tell {
            Tell::Changed => {}
            Tell::Dialog(d) => return self.put_dialog(tab, d),
            Tell::Ask(ask) => {
                let i = self.tab_by_id(tab);
                let report = i.and_then(|i| self.tabs[i].report.clone());
                match report {
                    // Decided while the question was on its way.
                    _ if ask.features.iter().all(|f| permissions::decision(&ask.origin, *f) == Some(true)) => ask.answer(true),
                    Some(report) => self.shield.prompts.push(Prompt { tab, report, ask, shown: None }),
                    None => ask.dismiss(),
                }
            }
        }
        self.request_redraw();
    }

    pub(super) fn notify(&mut self, tab: u64, title: String, body: String) {
        let Some(site) = self.tab_by_id(tab).and_then(|i| self.tabs[i].url()?.host_str().map(str::to_owned)) else { return };
        self.shield.toasts.push(Toast { title: format!("{title}  ({site})"), body, until: Instant::now() + TOAST });
        if self.shield.toasts.len() > 4 {
            self.shield.toasts.remove(0);
        }
        self.request_redraw();
    }

    /// A message of the browser itself.
    pub(super) fn toast(&mut self, title: &str, body: &str) {
        self.shield.toasts.push(Toast { title: title.into(), body: body.into(), until: Instant::now() + TOAST });
        if self.shield.toasts.len() > 4 {
            self.shield.toasts.remove(0);
        }
        self.request_redraw();
    }

    /// When a message has been shown long enough.
    pub(super) fn toast_ends(&mut self) -> Option<Instant> {
        let n = self.shield.toasts.len();
        self.shield.toasts.retain(|t| t.until > Instant::now());
        if self.shield.toasts.len() != n {
            self.request_redraw();
        }
        self.shield.toasts.iter().map(|t| t.until).min()
    }

    /// The question to show: the oldest of the active tab.
    fn prompt(&self) -> Option<usize> {
        let id = self.tabs.get(self.active)?.id;
        self.shield.prompts.iter().position(|p| p.tab == id)
    }

    /// Mouse and keys for the panel or question; true when consumed.
    pub(super) fn shield_event(&mut self, event: &WindowEvent) -> bool {
        let asking = self.prompt().is_some();
        if !self.shield.open && !asking {
            return false;
        }
        let (x, y) = self.mouse;
        let inside = self.shield.rect.is_some_and(|r| r.contains(x, y));
        match event {
            WindowEvent::MouseInput { state, button, .. } => {
                if !inside {
                    // Outside: close the panel. A question stays.
                    let on_shield = self.shield_rect().contains(x, y);
                    if *state == ElementState::Pressed && !asking && !on_shield {
                        self.close_shield();
                    }
                    return false;
                }
                if *state == ElementState::Released && *button == MouseButton::Left {
                    if let Some((_, a)) = self.shield.hits.iter().find(|(r, _)| r.contains(x, y)).copied() {
                        self.shield_action(a);
                    }
                }
                true
            }
            WindowEvent::MouseWheel { delta, .. } if inside => {
                let dy = match delta {
                    MouseScrollDelta::LineDelta(_, y) => -y * 48.0 * self.scale,
                    MouseScrollDelta::PixelDelta(p) => -(p.y as f32),
                };
                self.shield.scroll = (self.shield.scroll + dy).clamp(0.0, self.shield.over);
                self.request_redraw();
                true
            }
            WindowEvent::KeyboardInput { event, .. } if !asking && event.state == ElementState::Pressed && event.logical_key == Key::Named(NamedKey::Escape) => {
                self.close_shield();
                true
            }
            WindowEvent::CursorMoved { .. } if inside => {
                self.request_redraw();
                true
            }
            _ => false,
        }
    }

    fn shield_action(&mut self, a: Action) {
        match a {
            Action::Answer(yes, keep) => {
                let Some(i) = self.prompt() else { return };
                if self.shield.prompts[i].shown.is_none_or(|t| t.elapsed() < ARMED) {
                    return;
                }
                let p = self.shield.prompts.remove(i);
                p.ask.answer(yes);
                p.report.settled(&p.ask);
                if keep {
                    self.keep_decisions(&p.ask.origin, &p.ask.features, Some(yes));
                }
                // Others may have asked the same.
                let same: Vec<Prompt> = {
                    let (same, rest) = std::mem::take(&mut self.shield.prompts).into_iter().partition(|q| q.ask.origin == p.ask.origin && q.ask.features.iter().all(|f| p.ask.features.contains(f)));
                    self.shield.prompts = rest;
                    same
                };
                for q in same {
                    q.ask.answer(yes);
                    q.report.settled(&q.ask);
                }
            }
            Action::Cycle(f) => {
                let Some(r) = self.shield_report() else { return };
                let origin = r.origin();
                let next = match permissions::decision(&origin, f) {
                    None => Some(true),
                    Some(true) => Some(false),
                    Some(false) => None,
                };
                permissions::decide(&origin, f, next);
                self.keep_decisions(&origin, &[f], next);
            }
            Action::Pick => return self.start_picker(None),
            Action::PauseAds => {
                self.close_shield();
                return self.pause_ads();
            }
            Action::ForgetPicked => {
                self.close_shield();
                return self.forget_picked();
            }
            Action::Forget => {
                let Some(r) = self.shield_report() else { return };
                let origin = r.origin();
                for f in Feature::ALL {
                    permissions::decide(&origin, *f, None);
                }
                self.keep_decisions(&origin, Feature::ALL, None);
            }
        }
        self.request_redraw();
    }

    /// Write decisions to the profile, or drop them from it.
    fn keep_decisions(&mut self, origin: &str, fs: &[Feature], allow: Option<bool>) {
        let Some(p) = &self.profile else { return };
        let keys: Vec<&str> = fs.iter().map(|f| f.key()).collect();
        if let Err(e) = p.save_permissions(origin, &keys, allow) {
            eprintln!("raccoon: cannot save permissions: {e}");
        }
    }

    /// The decisions of the unlocked profile take effect.
    pub(super) fn load_decisions(&mut self) {
        permissions::forget_all();
        for (origin, f, allow) in self.profile.as_ref().map(|p| p.permissions()).unwrap_or_default() {
            if let Some(f) = Feature::from_key(&f) {
                permissions::decide(&origin, f, Some(allow));
            }
        }
    }

    // ------------------------------------------------------------------
    // Drawing
    // ------------------------------------------------------------------

    pub(super) fn draw_shield_icon(&mut self) {
        let Some(url) = self.tabs.get(self.active).and_then(|t| t.url()).cloned() else { return };
        let report = self.shield_report();
        let safety = Safety::of(&url, tls::connection(&url).as_deref(), report.as_deref());
        let r = self.shield_rect();
        let s = self.scale;
        if self.hover == Hit::Shield || self.shield.open {
            self.scene.rect(Rect::new(r.x + 3.0 * s, r.y + 3.0 * s, r.w - 4.0 * s, r.h - 6.0 * s), theme::HOVER(), 13.0 * s);
        }
        let (cx, top) = (r.x + r.w / 2.0 + s, r.y + r.h / 2.0 - 8.0 * s);
        let c = safety.color();
        // Flat at the top, a point at the bottom.
        self.scene.rect(Rect::new(cx - 6.5 * s, top, 13.0 * s, 8.5 * s), c, 1.5 * s);
        let d = 6.5 * std::f32::consts::SQRT_2 * s;
        let my = top + 8.5 * s;
        self.scene.rect_rotated(Rect::new(cx - d / 2.0, my - d / 2.0, d, d), c, s, 45.0, cx, my);
        let ink = Color::WHITE;
        match safety {
            Safety::Strong | Safety::Good => {
                let (kx, ky) = (cx - s, top + 9.8 * s);
                self.scene.rect_rotated(Rect::new(kx - 4.2 * s, ky - 0.9 * s, 4.8 * s, 1.8 * s), ink, 0.6 * s, 45.0, kx, ky);
                self.scene.rect_rotated(Rect::new(kx - 0.6 * s, ky - 0.9 * s, 7.4 * s, 1.8 * s), ink, 0.6 * s, -50.0, kx, ky);
            }
            Safety::Weakened(_) | Safety::None => {
                self.scene.rect(Rect::new(cx - 0.9 * s, top + 3.0 * s, 1.8 * s, 5.0 * s), ink, 0.6 * s);
                self.scene.rect(Rect::new(cx - 0.9 * s, top + 9.2 * s, 1.8 * s, 1.8 * s), ink, 0.6 * s);
            }
            Safety::Local => {
                self.scene.rect(Rect::new(cx - 2.0 * s, top + 5.0 * s, 4.0 * s, 4.0 * s), ink, 2.0 * s);
            }
        }
        // A dot: something was refused, or waits for an answer.
        let busy = report.is_some_and(|r| r.uses().iter().any(|u| u.1 != Use::Used));
        if busy {
            let (dx, dy) = (cx + 5.0 * s, top - 1.0 * s);
            self.scene.rect(Rect::new(dx - 1.0 * s, dy - 1.0 * s, 7.0 * s, 7.0 * s), theme::FIELD(), 3.5 * s);
            self.scene.rect(Rect::new(dx, dy, 5.0 * s, 5.0 * s), WARN, 2.5 * s);
        }
    }

    pub(super) fn wrap(&mut self, size: f32, text: &str, max: f32) -> Vec<String> {
        let face = self.ui_face;
        let mut out = vec![String::new()];
        for word in text.split(' ') {
            let line = out.last_mut().unwrap();
            let longer = if line.is_empty() { word.to_owned() } else { format!("{line} {word}") };
            if line.is_empty() || self.text_width(face, size, &longer) <= max {
                *out.last_mut().unwrap() = longer;
            } else {
                out.push(word.to_owned());
            }
            // A word longer than a line (an address, a path) is broken.
            while self.text_width(face, size, out.last().unwrap()) > max {
                let long = out.pop().unwrap();
                let mut cut = long.len();
                while let Some((i, _)) = long[..cut].char_indices().next_back().filter(|(i, _)| *i > 0) {
                    cut = i;
                    if self.text_width(face, size, &long[..cut]) <= max {
                        break;
                    }
                }
                let rest = long[cut..].to_owned();
                out.push(long[..cut].to_owned());
                if rest.is_empty() {
                    break;
                }
                out.push(rest);
            }
        }
        out
    }

    pub(super) fn card_shadow(&mut self, r: Rect) {
        let s = self.scale;
        for (k, a) in [(10.0, 14u8), (5.0, 22), (2.0, 30)] {
            let g = k * s;
            self.scene.rect(Rect::new(r.x - g / 2.0, r.y - g / 4.0, r.w + g, r.h + g), Color::rgba(0, 0, 0, a), 10.0 * s + g / 2.0);
        }
        self.scene.rect(Rect::new(r.x - 1.0, r.y - 1.0, r.w + 2.0, r.h + 2.0), theme::BORDER(), 10.0 * s);
        self.scene.rect(r, theme::TOOLBAR(), 10.0 * s);
    }

    fn pill(&mut self, r: Rect, label: &str, bg: Color, fg: Color, size: f32) {
        self.scene.rect(r, bg, r.h / 2.0);
        self.icon(r, label, fg, size);
    }

    pub(super) fn draw_shield(&mut self) {
        self.shield.hits.clear();
        self.shield.rect = None;
        let full = Rect::new(0.0, 0.0, self.size.0 as f32, self.size.1 as f32);
        self.scene.push_clip_rect(full);
        if let Some(i) = self.prompt() {
            self.draw_prompt(i);
        } else if self.shield.open {
            self.draw_panel();
        }
        self.draw_toasts();
        self.scene.pop_clip_rect();
    }

    /// A card at the address bar, on the side of the page: `x` if there is
    /// room, `w` CSS px wide and as high as `h` device px, or less.
    pub(super) fn card_place(&self, x: f32, w: f32, h: f32) -> Rect {
        let (gap, edge) = (self.s(2.0), self.s(10.0));
        let w = self.s(w).min(self.size.0 as f32 - self.s(12.0));
        let x = x.min(self.size.0 as f32 - w - self.s(6.0)).max(self.s(6.0));
        let bars = self.bars();
        let (y, h) = if self.page_fullscreen {
            (self.s(12.0), h)
        } else if self.settings.address_below {
            let h = h.min(bars.bar - gap - edge);
            (bars.bar - gap - h, h)
        } else {
            (bars.bar + self.s(TOOLBAR_H) + gap, h)
        };
        Rect::new(x, y, w, h.min(self.size.1 as f32 - y - edge).max(0.0))
    }

    fn draw_prompt(&mut self, i: usize) {
        let now = Instant::now();
        let shown = *self.shield.prompts[i].shown.get_or_insert(now);
        let ask = self.shield.prompts[i].ask.clone();
        let s = self.scale;
        let left = self.address_rect().x;
        let w = self.card_place(left, 400.0, 0.0).w;
        let (pad, font, small) = (16.0 * s, 14.0 * s, 12.0 * s);
        let site = ask.origin.split("://").last().unwrap_or("").to_owned();
        let head = self.wrap(font, &format!("Allow {site} to use this?"), w - 2.0 * pad);
        let parts: Vec<(&str, Vec<String>)> = ask.features.iter().map(|f| (f.label(), self.wrap(small, f.about(), w - 2.0 * pad))).collect();
        let (lh, sh) = (font * 1.4, small * 1.45);
        let h = pad * 2.0 + head.len() as f32 * lh + parts.iter().map(|p| 8.0 * s + lh + p.1.len() as f32 * sh).sum::<f32>() + 14.0 * s + 34.0 * s;
        let r = Rect { h, ..self.card_place(left, 400.0, h) };
        let (x, y) = (r.x, r.y);
        self.card_shadow(r);
        let (face, bold) = (self.ui_face, self.ui_bold);
        let mut ty = y + pad;
        for l in &head {
            self.scene.text(&mut self.fonts, bold, font, x + pad, (ty + font).round(), theme::TEXT(), l);
            ty += lh;
        }
        for (label, about) in &parts {
            ty += 8.0 * s;
            self.scene.text(&mut self.fonts, face, font, x + pad, (ty + font).round(), theme::ACCENT(), label);
            ty += lh;
            for l in about {
                self.scene.text(&mut self.fonts, face, small, x + pad, (ty + small).round(), theme::MUTED(), l);
                ty += sh;
            }
        }
        ty += 14.0 * s;
        let mut buttons = vec![("Block", Action::Answer(false, false)), ("Allow", Action::Answer(true, false))];
        if self.profile.is_some() {
            buttons = vec![("Block", Action::Answer(false, false)), ("Always block", Action::Answer(false, true)), ("Allow", Action::Answer(true, false)), ("Always allow", Action::Answer(true, true))];
        }
        let gap = 8.0 * s;
        let bw = (w - 2.0 * pad - gap * (buttons.len() - 1) as f32) / buttons.len() as f32;
        let armed = shown.elapsed() >= ARMED;
        let mut hits = Vec::new();
        for (k, (label, a)) in buttons.into_iter().enumerate() {
            let b = Rect::new(x + pad + k as f32 * (bw + gap), ty, bw, 34.0 * s);
            let over = b.contains(self.mouse.0, self.mouse.1) && armed;
            self.scene.rect(b, if over { theme::HOVER() } else { theme::FIELD() }, 8.0 * s);
            self.icon(b, label, if armed { theme::TEXT() } else { theme::MUTED() }, 13.0 * s);
            hits.push((b, a));
        }
        self.shield.hits = hits;
        self.shield.rect = Some(r);
        if !armed {
            self.request_redraw();
        }
    }

    fn panel_rows(&self) -> (Url, Safety, Vec<Row>) {
        let url = self.tabs.get(self.active).and_then(|t| t.url()).cloned().unwrap_or_else(|| Url::parse("about:blank").unwrap());
        let conn = tls::connection(&url);
        let report = self.shield_report();
        let safety = Safety::of(&url, conn.as_deref(), report.as_deref());
        let mut rows = vec![Row::Text(safety.about(), theme::TEXT())];
        if let Some(u) = self.ad_page() {
            use crate::adblock;
            let paused = adblock::paused(&u);
            let blocked: u32 = report.as_ref().map_or(0, |r| r.hosts().iter().map(|h| h.1.blocked).sum());
            rows.push(Row::Heading("AdBlock"));
            rows.push(Row::Text(
                match blocked {
                    _ if paused => "Paused on this site.".into(),
                    0 => "Nothing had to be blocked on this page.".into(),
                    1 => "Blocked 1 request of this page.".into(),
                    n => format!("Blocked {n} requests of this page."),
                },
                theme::MUTED(),
            ));
            if !paused {
                rows.push(Row::Button("Remove something from this page", Action::Pick));
            }
            if adblock::picked(&u) > 0 {
                rows.push(Row::Button("Bring back what I removed on this site", Action::ForgetPicked));
            }
            rows.push(Row::Button(if paused { "Use AdBlock on this site" } else { "Pause on this site" }, Action::PauseAds));
        }
        if let Some(c) = conn.as_deref() {
            rows.push(Row::Heading("Certificate"));
            if let Some(cert) = c.chain.first() {
                let who = |name: &str, org: &str| if org.is_empty() || org == name { name.to_owned() } else { format!("{name} ({org})") };
                rows.push(Row::Pair("Issued to", who(&cert.subject, &cert.organization)));
                rows.push(Row::Pair("Authority", who(&cert.issuer_organization, &cert.issuer)));
                if !c.root.is_empty() {
                    rows.push(Row::Pair("Trusted root", c.root.clone()));
                }
                rows.push(Row::Pair("Valid", format!("{} to {}", tls::date(cert.not_before), tls::date(cert.not_after))));
                let left = (cert.not_after - tls::now()) / 86_400;
                rows.push(Row::Pair("Expires", if left == 1 { "in 1 day".into() } else { format!("in {left} days") }));
                rows.push(Row::Pair("Key", format!("{}, signed with {}", cert.key, cert.signature)));
                rows.push(Row::Pair("Good for", match cert.names.len() {
                    0..=3 => cert.names.join(", "),
                    n => format!("{} and {} more", cert.names[..3].join(", "), n - 3),
                }));
                rows.push(Row::Pair("Serial", cert.serial.replace(':', "").to_lowercase()));
                let f = &cert.sha256;
                rows.push(Row::Pair("SHA-256", f.get(..48).unwrap_or(f).into()));
                rows.push(Row::Pair("", f.get(48..).unwrap_or("").into()));
            }
            rows.push(Row::Heading("Encryption"));
            rows.push(Row::Pair("Protocol", c.protocol.into()));
            rows.push(Row::Pair("Cipher", c.cipher.replace('_', " ")));
            if !c.key_exchange.is_empty() {
                rows.push(Row::Pair("Key exchange", c.key_exchange.clone()));
            }
        }
        let Some(report) = report else { return (url, safety, rows) };
        let uses = report.uses();
        let origin = report.origin();
        rows.push(Row::Heading("Permissions"));
        let mut any = false;
        for f in Feature::ALL.iter().filter(|f| f.asks()) {
            let used = uses.iter().find(|u| u.0 == *f).map(|u| u.1);
            let set = permissions::decision(&origin, *f);
            if used.is_some() || set.is_some() {
                rows.push(Row::Permission(*f, set, used));
                any = true;
            }
        }
        if !any {
            rows.push(Row::Text("The page has not asked for anything on this computer.".into(), theme::MUTED()));
        }
        let other: Vec<&str> = uses.iter().filter(|u| !u.0.asks()).map(|u| u.0.label()).collect();
        if !other.is_empty() {
            rows.push(Row::Pair("Also uses", other.join(", ")));
        }
        if report.throttled() {
            rows.push(Row::Text("Its scripts are slowed down: they used too much of the processor.".into(), WARN));
        }
        if any {
            rows.push(Row::Button("Forget this site's permissions", Action::Forget));
        }
        let mut hosts = report.hosts();
        if !hosts.is_empty() {
            let blocked: u32 = hosts.iter().map(|h| h.1.blocked).sum();
            rows.push(Row::Heading("Servers"));
            let n = hosts.len();
            rows.push(Row::Text(
                format!("The page contacted {n} server{}{}.", if n == 1 { "" } else { "s" }, if blocked > 0 { format!("; {blocked} requests to trackers were blocked") } else { String::new() }),
                theme::MUTED(),
            ));
            hosts.sort_by_key(|(h, x)| (x.blocked == 0, x.plain == 0, std::cmp::Reverse(x.requests), h.clone()));
            for (h, x) in hosts.iter().take(60) {
                let (note, color) = match x {
                    x if x.blocked > 0 => (format!("blocked {}", x.blocked), theme::DANGER()),
                    x if x.plain > 0 => (format!("{} not encrypted", x.plain), WARN),
                    x => (x.requests.to_string(), theme::MUTED()),
                };
                rows.push(Row::Server(h.clone(), note, color));
            }
            if n > 60 {
                rows.push(Row::Text(format!("and {} more", n - 60), theme::MUTED()));
            }
        }
        (url, safety, rows)
    }

    fn draw_panel(&mut self) {
        let (url, safety, rows) = self.panel_rows();
        let s = self.scale;
        let left = self.address_rect().x;
        let w = self.card_place(left, 420.0, 0.0).w;
        let (pad, font, small) = (16.0 * s, 14.0 * s, 12.0 * s);
        let (iw, lh) = (w - 2.0 * pad, small * 1.55);
        let col = 96.0 * s;
        let (face, bold) = (self.ui_face, self.ui_bold);

        // Measure: lines of every row.
        let mut laid: Vec<(Row, Vec<String>, f32)> = Vec::new();
        for row in rows {
            let (lines, h) = match &row {
                Row::Text(t, _) => {
                    let l = self.wrap(small, t, iw);
                    let h = l.len() as f32 * lh + 4.0 * s;
                    (l, h)
                }
                Row::Pair(_, v) => {
                    let l: Vec<String> = self.wrap(small, v, iw - col).into_iter().map(|l| self.ellipsize(face, small, &l, iw - col)).collect();
                    let h = l.len() as f32 * lh;
                    (l, h)
                }
                Row::Heading(_) => (Vec::new(), 34.0 * s),
                Row::Permission(..) => (Vec::new(), 30.0 * s),
                Row::Server(..) => (Vec::new(), lh),
                Row::Button(..) => (Vec::new(), 40.0 * s),
            };
            laid.push((row, lines, h));
        }
        let head = 52.0 * s;
        let body: f32 = laid.iter().map(|l| l.2).sum::<f32>() + pad;
        let r = self.card_place(left, 420.0, head + body);
        let (x, y, h) = (r.x, r.y, r.h.max(head));
        self.shield.over = (head + body - h).max(0.0);
        self.shield.scroll = self.shield.scroll.min(self.shield.over);
        let r = Rect::new(x, y, w, h);
        self.card_shadow(r);
        self.scene.rect(Rect::new(x + pad, y + 15.0 * s, 10.0 * s, 10.0 * s), safety.color(), 5.0 * s);
        self.scene.text(&mut self.fonts, bold, font, x + pad + 18.0 * s, (y + 11.0 * s + font).round(), theme::TEXT(), safety.title());
        let site = self.ellipsize(face, small, url.host_str().unwrap_or(url.as_str()), iw - 18.0 * s);
        self.scene.text(&mut self.fonts, face, small, x + pad + 18.0 * s, (y + 30.0 * s + small).round(), theme::MUTED(), &site);

        let view = Rect::new(x, y + head, w, h - head);
        self.scene.push_clip_rect(view);
        let mut ty = view.y - self.shield.scroll;
        let mut hits = Vec::new();
        for (row, lines, h) in laid {
            if ty + h < view.y || ty > view.bottom() {
                ty += h;
                continue;
            }
            let base = |k: usize| (ty + k as f32 * lh + small).round();
            match row {
                Row::Heading(t) => {
                    self.scene.rect(Rect::new(x + pad, ty + 7.0 * s, iw, s.max(1.0)), theme::BORDER(), 0.0);
                    self.scene.text(&mut self.fonts, bold, small, x + pad, (ty + 14.0 * s + small).round(), theme::TEXT(), t);
                }
                Row::Text(_, c) => {
                    for (k, l) in lines.iter().enumerate() {
                        self.scene.text(&mut self.fonts, face, small, x + pad, base(k), c, l);
                    }
                }
                Row::Pair(label, _) => {
                    self.scene.text(&mut self.fonts, face, small, x + pad, base(0), theme::MUTED(), label);
                    for (k, l) in lines.iter().enumerate() {
                        self.scene.text(&mut self.fonts, face, small, x + pad + col, base(k), theme::TEXT(), l);
                    }
                }
                Row::Server(host, note, c) => {
                    let nw = self.text_width(face, small, &note);
                    let host = self.ellipsize(face, small, &host, iw - nw - 12.0 * s);
                    self.scene.text(&mut self.fonts, face, small, x + pad, base(0), theme::TEXT(), &host);
                    self.scene.text(&mut self.fonts, face, small, x + pad + iw - nw, base(0), c, &note);
                }
                Row::Permission(f, set, used) => {
                    let by = (ty + 7.0 * s + small).round();
                    self.scene.text(&mut self.fonts, face, small, x + pad, by, theme::TEXT(), f.label());
                    let regular = self.shield_report().is_some_and(|r| r.allowed(f) == Some(true));
                    let (label, bg) = match set {
                        Some(true) => ("Allowed", GOOD),
                        Some(false) => ("Blocked", theme::DANGER()),
                        None if regular => ("Allowed (Regular)", GOOD),
                        None => ("Ask", theme::MUTED()),
                    };
                    let pw = self.text_width(face, small, label) + 22.0 * s;
                    let b = Rect::new(x + pad + iw - pw, ty + 3.0 * s, pw, 23.0 * s);
                    self.pill(b, label, bg, Color::WHITE, small);
                    let state = match used {
                        Some(Use::Used) => "in use",
                        Some(Use::Refused) => "refused",
                        Some(Use::Asking) => "asking",
                        None => "",
                    };
                    let sw = self.text_width(face, small, state);
                    self.scene.text(&mut self.fonts, face, small, b.x - sw - 10.0 * s, by, theme::MUTED(), state);
                    hits.push((b, Action::Cycle(f)));
                }
                Row::Button(label, a) => {
                    let b = Rect::new(x + pad, ty + 6.0 * s, iw, 28.0 * s);
                    let over = b.contains(self.mouse.0, self.mouse.1);
                    self.scene.rect(b, if over { theme::HOVER() } else { theme::FIELD() }, 8.0 * s);
                    self.icon(b, label, theme::TEXT(), small);
                    hits.push((b, a));
                }
            }
            ty += h;
        }
        if self.shield.over > 0.0 {
            let th = (view.h * view.h / (view.h + self.shield.over)).max(20.0 * s);
            let ty = view.y + (view.h - th) * self.shield.scroll / self.shield.over;
            self.scene.rect(Rect::new(r.right() - 7.0 * s, ty, 4.0 * s, th), theme::SCROLL_THUMB(), 2.0 * s);
        }
        self.scene.pop_clip_rect();
        hits.retain(|(b, _)| b.bottom() > view.y && b.y < view.bottom());
        self.shield.hits = hits;
        self.shield.rect = Some(r);
    }

    fn draw_toasts(&mut self) {
        let s = self.scale;
        let (font, small, pad) = (13.0 * s, 12.0 * s, 12.0 * s);
        let w = (320.0 * s).min(self.size.0 as f32 - 20.0 * s);
        let mut bottom = self.bars().bottom - 12.0 * s;
        let (face, bold) = (self.ui_face, self.ui_bold);
        let toasts: Vec<(String, String)> = self.shield.toasts.iter().rev().map(|t| (t.title.clone(), t.body.clone())).collect();
        for (title, body) in toasts {
            let lines = if body.is_empty() { Vec::new() } else { self.wrap(small, &body, w - 2.0 * pad) };
            let lines: Vec<String> = lines.into_iter().take(4).collect();
            let h = 2.0 * pad + font * 1.3 + lines.len() as f32 * small * 1.45;
            let r = Rect::new(self.size.0 as f32 - w - 12.0 * s, bottom - h, w, h);
            self.card_shadow(r);
            let title = self.ellipsize(bold, font, &title, w - 2.0 * pad);
            self.scene.text(&mut self.fonts, bold, font, r.x + pad, (r.y + pad + font).round(), theme::TEXT(), &title);
            for (k, l) in lines.iter().enumerate() {
                self.scene.text(&mut self.fonts, face, small, r.x + pad, (r.y + pad + font * 1.3 + k as f32 * small * 1.45 + small).round(), theme::MUTED(), l);
            }
            bottom -= h + 10.0 * s;
        }
    }
}
