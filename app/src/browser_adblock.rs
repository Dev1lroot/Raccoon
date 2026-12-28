// SPDX-License-Identifier: AGPL-3.0-or-later
//! AdBlock in the browser window: the bar of the element picker, what the
//! shield and the settings say, and the user's own rules in the profile.

use super::*;
use crate::adblock;
use crate::content::{Pick, PickState};

const BAR_H: f32 = 84.0;

#[derive(Default)]
pub(super) struct AdUi {
    /// The picker is open in this tab.
    picker: Option<(u64, PickState)>,
    hits: Vec<(Rect, Pick)>,
    bar: Option<Rect>,
    /// The lists were being worked on when last looked at.
    busy: bool,
}

impl AdUi {
    /// Another page is shown in this tab: the picker went with the old one.
    pub(super) fn closed(&mut self, tab: u64) {
        self.picker.take_if(|p| p.0 == tab);
    }
}

impl Browser {
    /// The user's rules live in the profile, or in this session.
    pub(super) fn load_ad_rules(&mut self) {
        adblock::set_user_rules(self.profile.as_ref().map(Profile::adblock_rules).unwrap_or_default());
    }

    pub(super) fn keep_ad_rules(&mut self) {
        if let Some(Err(e)) = self.profile.as_ref().map(|p| p.save_adblock_rules(&adblock::user_rules())) {
            eprintln!("raccoon: cannot save AdBlock rules: {e}");
        }
    }

    fn picking(&self) -> bool {
        self.ads.picker.as_ref().is_some_and(|(t, _)| self.tabs.get(self.active).is_some_and(|a| a.id == *t))
    }

    /// Is there a page here AdBlock can do something about?
    pub(super) fn ad_page(&self) -> Option<Url> {
        let u = self.tabs.get(self.active)?.url()?;
        (adblock::enabled() && matches!(u.scheme(), "http" | "https")).then(|| u.clone())
    }

    pub(super) fn start_picker(&mut self, at: Option<(f32, f32)>) {
        match self.ad_page() {
            Some(u) if !adblock::paused(&u) => {
                self.close_find();
                self.close_shield();
                self.tabs[self.active].content.send(Cmd::Pick(Pick::Start(at)));
            }
            Some(_) => self.toast("AdBlock is paused on this site", ""),
            None => self.toast("AdBlock has nothing to do here", ""),
        }
    }

    pub(super) fn picker_update(&mut self, tab: u64, s: Option<PickState>) {
        match s {
            Some(s) => self.ads.picker = Some((tab, s)),
            None if self.ads.picker.as_ref().is_some_and(|p| p.0 == tab) => self.ads.picker = None,
            None => {}
        }
        self.request_redraw();
    }

    pub(super) fn picked_rules(&mut self, rules: Vec<String>) {
        for r in &rules {
            adblock::add_user_rule(r);
        }
        self.keep_ad_rules();
        let n = rules.iter().filter(|r| !r.contains(":style(")).count();
        let title = if n == 1 { "It will stay away".to_owned() } else { format!("{n} things will stay away") };
        self.toast(&title, if self.profile.is_some() { "The shield in the address bar can bring it back." } else { "Until Raccoon is closed: there is no profile to keep it in." });
    }

    /// Pause AdBlock on the site shown, or go on.
    pub(super) fn pause_ads(&mut self) {
        let Some(u) = self.ad_page() else { return };
        adblock::pause(&u, !adblock::paused(&u));
        self.keep_ad_rules();
        self.reload();
    }

    pub(super) fn forget_picked(&mut self) {
        let Some(u) = self.ad_page() else { return };
        if adblock::forget(&u) > 0 {
            self.keep_ad_rules();
            self.reload();
        }
    }

    /// For the settings: (what it says, may the lists be updated).
    pub(super) fn ad_status(&mut self) -> (String, bool) {
        let busy = adblock::busy();
        self.ads.busy = busy;
        if !self.settings.adblock {
            return ("Off. Hides advertisements, blocks trackers and dangerous sites. Pages do not notice.".into(), false);
        }
        if busy {
            return ("Getting the filter lists ready…".into(), false);
        }
        match adblock::counts() {
            Some(c) => {
                let days = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs()).saturating_sub(c.updated) / 86_400;
                let age = match days {
                    0 => "today".to_owned(),
                    1 => "yesterday".into(),
                    n => format!("{n} days ago"),
                };
                (format!("{} rules, {} dangerous servers. Updated {age}.", c.rules + c.ads, c.malware), true)
            }
            None => ("The filter lists could not be opened.".into(), true),
        }
    }

    /// The settings page shows when the lists are ready.
    pub(super) fn ad_tick(&mut self) -> Option<Instant> {
        if !self.ads.busy {
            return None;
        }
        if !adblock::busy() {
            self.ads.busy = false;
            self.request_redraw();
            return None;
        }
        Some(Instant::now() + Duration::from_millis(500))
    }

    /// Mouse and keys while the picker is open; true: consumed.
    pub(super) fn picker_event(&mut self, event: &WindowEvent) -> bool {
        if !self.picking() {
            return false;
        }
        let (x, y) = self.mouse;
        let send = |b: &Browser, p: Pick| b.tabs[b.active].content.send(Cmd::Pick(p));
        match event {
            WindowEvent::MouseInput { state, button, .. } if self.ads.bar.is_some_and(|r| r.contains(x, y)) => {
                let hit = self.ads.hits.iter().find(|(r, _)| r.contains(x, y)).map(|h| h.1);
                if let (Some(p), MouseButton::Left, ElementState::Pressed) = (hit, *button, *state) {
                    send(self, p);
                }
                true
            }
            WindowEvent::KeyboardInput { event, is_synthetic: false, .. } if !self.address.focused => {
                let p = match event.logical_key {
                    Key::Named(NamedKey::Escape) => Pick::Cancel,
                    Key::Named(NamedKey::Enter) => Pick::Done,
                    Key::Named(NamedKey::ArrowUp) => Pick::Wider,
                    Key::Named(NamedKey::ArrowDown) => Pick::Narrower,
                    _ => return false,
                };
                if event.state == ElementState::Pressed {
                    send(self, p);
                }
                true
            }
            _ => false,
        }
    }

    pub(super) fn draw_picker(&mut self) {
        self.ads.hits.clear();
        self.ads.bar = None;
        let Some((_, st)) = self.ads.picker.clone().filter(|_| self.picking()) else { return };
        let s = self.scale;
        let c = self.content_rect();
        let w = self.s(620.0).min(c.w - self.s(24.0)).max(self.s(220.0));
        let r = Rect::new((c.x + (c.w - w) / 2.0).round(), (c.bottom() - self.s(BAR_H + 16.0)).round(), w, self.s(BAR_H));
        self.card_shadow(r);
        self.ads.bar = Some(r);
        let (pad, font, small) = (self.s(14.0), 13.5 * s, 12.0 * s);
        let (face, bold) = (self.ui_face, self.ui_bold);
        let title = if st.picked { "Is it gone?" } else { "Click what should go away" };
        self.scene.text(&mut self.fonts, bold, font, r.x + pad, (r.y + pad + font * 0.8).round(), theme::TEXT(), title);
        let x = r.x + pad + self.s(if st.picked { 90.0 } else { 190.0 });
        let label = self.ellipsize(face, small, &st.label, r.right() - pad - x);
        self.scene.text(&mut self.fonts, face, small, x, (r.y + pad + font * 0.8).round(), theme::MUTED(), &label);
        let buttons: Vec<(&str, Pick, bool)> = if st.picked {
            vec![("Still there", Pick::Still, true), ("More", Pick::Wider, st.wider), ("Less", Pick::Narrower, st.narrower), ("Cancel", Pick::Cancel, true), ("Done", Pick::Done, true)]
        } else {
            vec![("Cancel", Pick::Cancel, true)]
        };
        let gap = self.s(8.0);
        let bw = ((w - 2.0 * pad - 4.0 * gap) / 5.0).floor();
        let mut x = r.right() - pad - buttons.len() as f32 * (bw + gap) + gap;
        for (label, p, on) in buttons {
            let b = Rect::new(x, r.bottom() - pad - self.s(30.0), bw, self.s(30.0));
            let over = on && b.contains(self.mouse.0, self.mouse.1);
            let (fill, text) = match p {
                Pick::Done => (theme::ACCENT(), Color::WHITE),
                _ if over => (theme::HOVER(), theme::TEXT()),
                _ => (theme::FIELD(), if on { theme::TEXT() } else { theme::MUTED() }),
            };
            self.scene.rect(b, fill, 7.0 * s);
            self.icon(b, label, text, font);
            if on {
                self.ads.hits.push((b, p));
            }
            x += bw + gap;
        }
    }
}
