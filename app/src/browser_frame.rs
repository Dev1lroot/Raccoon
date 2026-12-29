// SPDX-License-Identifier: AGPL-3.0-or-later
//! The window's own frame: Raccoon has no title bar of the system. The
//! buttons for the window stand in the row of the tabs, and the free places
//! of both bars move it. Also where the bars are: each of them can be above
//! or below the page.

use super::*;

/// Android has no windows to move.
pub(super) const OWN: bool = cfg!(not(target_os = "android"));
const BUTTON_W: f32 = 42.0;
/// Kept free next to the buttons, to move the window by.
const HANDLE_W: f32 = 28.0;
const DOUBLE_CLICK: Duration = Duration::from_millis(400);

#[derive(Default)]
pub(super) struct Frame {
    maximized: bool,
    /// A press on a free place that may become a move.
    held: Option<(f32, f32)>,
    pressed: Option<(Instant, f32, f32)>,
    /// The mouse events are made from a touch.
    pub(super) tap: bool,
}

/// Where the bars begin, and the page between them (device px).
pub(super) struct Bars {
    pub tabs: f32,
    pub bar: f32,
    pub top: f32,
    pub bottom: f32,
}

impl Browser {
    pub(super) fn bars(&self) -> Bars {
        let (t, b, h) = (self.s(TAB_H).round(), self.s(TOOLBAR_H).round(), self.size.1 as f32);
        // The tabs are on the outside.
        let (tabs, bar, top, bottom) = match (self.settings.tabs_below, self.settings.address_below) {
            (false, false) => (0.0, t, t + b, h),
            (false, true) => (0.0, h - b, t, h - b),
            (true, false) => (h - t, 0.0, b, h - t),
            (true, true) => (h - t, h - t - b, 0.0, h - t - b),
        };
        if self.page_fullscreen {
            return Bars { tabs, bar, top: 0.0, bottom: h };
        }
        Bars { tabs, bar, top, bottom: bottom.max(top) }
    }

    /// The window's buttons are with the tabs, or in the address bar if only
    /// that is at the top, where windows are taken hold of.
    fn buttons_with_tabs(&self) -> bool {
        !self.settings.tabs_below || self.settings.address_below
    }

    /// Where the tab strip or the address bar ends for what is in it.
    pub(super) fn bar_end(&self, tabs: bool) -> f32 {
        let w = self.size.0 as f32;
        if OWN && tabs == self.buttons_with_tabs() { w - self.s(3.0 * BUTTON_W + HANDLE_W) } else { w }
    }

    pub(super) fn frame_buttons(&self) -> Vec<(Rect, Hit)> {
        if !OWN || self.page_fullscreen {
            return Vec::new();
        }
        let bars = self.bars();
        let (y, h) = if self.buttons_with_tabs() { (bars.tabs, self.s(TAB_H)) } else { (bars.bar, self.s(TOOLBAR_H) - self.s(1.0).max(1.0)) };
        let (w, end) = (self.s(BUTTON_W), self.size.0 as f32);
        [Hit::Minimize, Hit::Maximize, Hit::CloseWindow].into_iter().enumerate().map(|(i, hit)| (Rect::new(end - (3 - i) as f32 * w, y, w, h), hit)).collect()
    }

    /// The edge or corner of the window at this place, to change its size by.
    pub(super) fn edge(&self, x: f32, y: f32) -> Option<ResizeDirection> {
        if !OWN || self.page_fullscreen || self.frame.maximized {
            return None;
        }
        let (w, h) = (self.size.0 as f32, self.size.1 as f32);
        let (near, corner) = (self.s(4.0), self.s(14.0));
        let (l, r, t, b) = (x < near, x >= w - near, y < near, y >= h - near);
        if !(l || r || t || b) {
            return None;
        }
        let (l, r, t, b) = (l || x < corner, r || x >= w - corner, t || y < corner, b || y >= h - corner);
        Some(match (l, r, t, b) {
            (true, _, true, _) => ResizeDirection::NorthWest,
            (_, true, true, _) => ResizeDirection::NorthEast,
            (true, _, _, true) => ResizeDirection::SouthWest,
            (_, true, _, true) => ResizeDirection::SouthEast,
            (true, ..) => ResizeDirection::West,
            (_, true, ..) => ResizeDirection::East,
            (_, _, true, _) => ResizeDirection::North,
            _ => ResizeDirection::South,
        })
    }

    /// The window has another size or state.
    pub(super) fn frame_changed(&mut self) {
        // (asks the X server, so not at every move of the mouse)
        self.frame.maximized = self.gpu.as_ref().is_some_and(|g| g.window.is_maximized());
    }

    pub(super) fn frame_click(&mut self, hit: Hit) {
        let Some(g) = &self.gpu else { return };
        match hit {
            Hit::Minimize => g.window.set_minimized(true),
            _ => g.window.set_maximized(!g.window.is_maximized()),
        }
        self.frame_changed();
    }

    /// Mouse events that move the window or change its size; true: consumed.
    pub(super) fn frame_event(&mut self, event: &WindowEvent) -> bool {
        if !OWN {
            return false;
        }
        let (x, y) = self.mouse;
        match event {
            WindowEvent::MouseInput { state: ElementState::Pressed, button: MouseButton::Left, .. } if !self.frame.tap => {
                let Some(d) = self.edge(x, y) else { return false };
                self.close_popup();
                if let Some(Err(e)) = self.gpu.as_ref().map(|g| g.window.drag_resize_window(d)) {
                    eprintln!("raccoon: cannot change the size of the window: {e}");
                }
                true
            }
            WindowEvent::MouseInput { state: ElementState::Released, .. } => {
                self.frame.held = None;
                false
            }
            WindowEvent::CursorMoved { .. } => {
                let Some((hx, hy)) = self.frame.held else { return false };
                if (x - hx).abs().max((y - hy).abs()) < self.s(4.0) {
                    return true;
                }
                // From here on the window system has the mouse.
                self.frame.held = None;
                self.frame.pressed = None;
                if let Some(Err(e)) = self.gpu.as_ref().map(|g| g.window.drag_window()) {
                    eprintln!("raccoon: cannot move the window: {e}");
                }
                true
            }
            WindowEvent::Focused(_) => {
                self.frame_changed();
                self.request_redraw();
                false
            }
            _ => false,
        }
    }

    /// A press on a free place of the bars: the second makes the window as
    /// large as the screen, or not any more.
    pub(super) fn bar_press(&mut self) {
        if !OWN {
            return;
        }
        let (x, y) = self.mouse;
        let again = self.frame.pressed.take().is_some_and(|(t, px, py)| t.elapsed() < DOUBLE_CLICK && (x - px).abs().max((y - py).abs()) < self.s(6.0));
        if again {
            self.frame_click(Hit::Maximize);
        } else {
            self.frame.pressed = Some((Instant::now(), x, y));
            self.frame.held = (!self.frame.tap).then_some((x, y));
        }
    }

    /// The menu of the bars.
    pub(super) fn open_bar_menu(&mut self) {
        let Some(tab) = self.tabs.get(self.active).map(|t| t.id) else { return };
        let (t, a) = (self.settings.tabs_below, self.settings.address_below);
        let entries = [
            (if t { "Move the tabs to the top" } else { "Move the tabs to the bottom" }, SettingsAction::Tabs(!t)),
            (if a { "Move the address bar to the top" } else { "Move the address bar to the bottom" }, SettingsAction::AddressBar(!a)),
            ("Proxies and chains…", SettingsAction::OpenProxies),
        ];
        let items = entries.iter().enumerate().map(|(option, e)| PopupItem { label: e.0.into(), disabled: false, group: false, nested: false, option }).collect();
        self.show_menu(tab, self.mouse.0, self.mouse.1, items, entries.iter().map(|e| MenuAction::Setting(e.1)).collect());
    }

    pub(super) fn draw_frame_buttons(&mut self) {
        let bg = if self.buttons_with_tabs() { theme::STRIP() } else { theme::TOOLBAR() };
        for (r, hit) in self.frame_buttons() {
            let over = self.hover == hit;
            // More tabs than there is room for stay below.
            self.scene.rect(r, bg, 0.0);
            let mut ink = theme::TEXT();
            if over && hit == Hit::CloseWindow {
                self.scene.rect(r, Color::rgb(0xc4, 0x2b, 0x1c), 0.0);
                ink = Color::WHITE;
            } else if over {
                self.scene.rect(r, theme::HOVER(), 0.0);
            }
            let (t, d) = (self.s(1.0).round().max(1.0), self.s(10.0).round());
            let (x, y) = ((r.x + (r.w - d) / 2.0).round(), (r.y + (r.h - d) / 2.0).round());
            let mut outline = |x: f32, y: f32, d: f32| {
                for b in [Rect::new(x, y, d, t), Rect::new(x, y + d - t, d, t), Rect::new(x, y, t, d), Rect::new(x + d - t, y, t, d)] {
                    self.scene.rect(b, ink, 0.0);
                }
            };
            match hit {
                Hit::Minimize => self.scene.rect(Rect::new(x, y + (d / 2.0).round(), d, t), ink, 0.0),
                Hit::Maximize if self.frame.maximized => {
                    // Two sheets, of the one behind only what looks out.
                    let o = self.scale.max(1.0).round() * 2.0;
                    outline(x, y + o, d - o);
                    self.scene.rect(Rect::new(x + o, y, d - o, t), ink, 0.0);
                    self.scene.rect(Rect::new(x + d - t, y, t, d - o), ink, 0.0);
                }
                Hit::Maximize => outline(x, y, d),
                _ => {
                    let (cx, cy, l) = (r.x + r.w / 2.0, r.y + r.h / 2.0, d * 1.3);
                    for deg in [45.0, -45.0] {
                        self.scene.rect_rotated(Rect::new(cx - l / 2.0, cy - t * 0.6, l, t * 1.2), ink, 0.0, deg, cx, cy);
                    }
                }
            }
        }
    }

    /// A thin line, so that the window does not run into the one behind it.
    pub(super) fn draw_frame_border(&mut self) {
        if !OWN || self.page_fullscreen || self.frame.maximized {
            return;
        }
        let (w, h, t) = (self.size.0 as f32, self.size.1 as f32, self.s(1.0).round().max(1.0));
        self.scene.push_clip_rect(Rect::new(0.0, 0.0, w, h));
        for r in [Rect::new(0.0, 0.0, w, t), Rect::new(0.0, h - t, w, t), Rect::new(0.0, 0.0, t, h), Rect::new(w - t, 0.0, t, h)] {
            self.scene.rect(r, theme::BORDER(), 0.0);
        }
        self.scene.pop_clip_rect();
    }
}
