// SPDX-License-Identifier: AGPL-3.0-or-later
//! The browser's own tools around a page: find in page, zoom, bookmarks,
//! downloads, message boxes, choosing files, and closed tabs.

use super::*;
use crate::permissions::{Dialog, DialogKind};
use raccoon_net::download;
use std::path::PathBuf;

/// Buttons of a message box do nothing for so long after it appears.
const ARMED: Duration = Duration::from_millis(400);
const ZOOMS: [f32; 15] = [0.3, 0.5, 0.67, 0.8, 0.9, 1.0, 1.1, 1.25, 1.5, 1.75, 2.0, 2.5, 3.0, 4.0, 5.0];
const FIND_W: f32 = 380.0;
const FIND_H: f32 = 40.0;
const CLOSED_TABS: usize = 20;
/// Of open tabs, in the profile: how often, how many, how many pages before and
/// after the one shown, and how much of what a page keeps with each.
const SESSION_EVERY: Duration = Duration::from_secs(10);
const SESSION_TABS: usize = 200;
const SESSION_PAGES: usize = 10;
const SESSION_STATE: usize = 16 << 10;
const MAX_LINES: usize = 14;

pub(super) const DOWNLOADS_URL: &str = "about:downloads";
pub(super) const BOOKMARKS_URL: &str = "about:bookmarks";

#[derive(Debug, Clone, Copy, PartialEq)]
enum Press {
    FindField,
    FindPrev,
    FindNext,
    FindClose,
    Ok,
    Cancel,
    /// No more message boxes from this page.
    Quiet,
}

struct Box_ {
    tab: u64,
    what: What,
    field: TextField,
    shown: Option<Instant>,
}

enum What {
    Page(Dialog),
    /// There is no file chooser on this system: the path is typed in.
    Path(FileField),
}

/// The field files are chosen for.
#[derive(Debug, Clone)]
pub struct FileField {
    window: crate::frames::WinId,
    nav: u64,
    node: i64,
}

#[derive(Default)]
pub(super) struct Tools {
    find: Option<TextField>,
    /// (place, of how many), from the page.
    found: (usize, usize),
    boxes: Vec<Box_>,
    hits: Vec<(Rect, Press)>,
    /// Zoom of each site, for as long as the browser runs.
    zooms: HashMap<String, f32>,
    /// History and position of closed tabs.
    closed: Vec<(Vec<HistEntry>, usize)>,
    /// The open tabs as last written down, and when.
    session: Vec<String>,
    session_at: Option<Instant>,
    /// Without a profile: kept until the browser ends.
    bookmarks: Vec<profile::Bookmark>,
    /// Whether the page shown is bookmarked: (address, answer).
    starred: std::cell::RefCell<Option<(String, bool)>>,
    choosing: bool,
    /// Notches turned with Ctrl held, not yet a step.
    wheel: f32,
    /// The downloads changed while their page was loading.
    pub(super) stale: bool,
}

/// Text, place of the caret in it, whether all is selected, and focus.
pub(super) type FieldLook = (String, usize, bool, bool);

impl TextField {
    pub(super) fn look(&self) -> FieldLook {
        (self.text.clone(), self.byte_at(self.caret), self.all_selected, self.focused)
    }

    pub(super) fn go(&mut self, k: NamedKey) {
        let n = self.len();
        self.caret = match k {
            NamedKey::ArrowLeft if self.all_selected => 0,
            NamedKey::ArrowLeft => self.caret.saturating_sub(1),
            NamedKey::ArrowRight if !self.all_selected => (self.caret + 1).min(n),
            NamedKey::Home => 0,
            _ => n,
        };
        self.all_selected = false;
    }
}

/// Title, history and position in it of a tab.
type SavedTab = (String, Vec<HistEntry>, usize);

/// The tabs `save_session` wrote, and which was shown.
fn read_session(fields: Vec<String>) -> Option<(usize, Vec<SavedTab>)> {
    let mut f = fields.into_iter();
    let active: usize = f.next()?.parse().ok()?;
    let mut tabs = Vec::new();
    while let Some(title) = f.next() {
        let (pos, n): (usize, usize) = (f.next()?.parse().ok()?, f.next()?.parse().ok()?);
        let mut history = Vec::new();
        for i in 0..n {
            let url = Url::parse(&f.next()?).ok()?;
            let scroll = f.next()?.parse::<i64>().ok()? as f32;
            let state = f.next().filter(|s| !s.is_empty());
            // Every page has to be loaded again.
            history.push(HistEntry { url, scroll, doc: u64::MAX - i as u64, state });
        }
        if pos >= history.len() {
            return None;
        }
        tabs.push((title, history, pos));
    }
    (active < tabs.len()).then_some((active, tabs))
}

/// `about:` pages the browser writes itself; web pages may not open them.
pub(super) fn is_own_page(u: &Url) -> bool {
    u.scheme() == "about" && matches!(u.path(), "history" | "downloads" | "bookmarks")
}

fn site(u: &Url) -> String {
    u.host_str().map_or_else(|| u.scheme().to_owned(), str::to_owned)
}

fn size_text(n: u64) -> String {
    match n {
        0..=999 => format!("{n} bytes"),
        1000..=999_949 => format!("{:.1} kB", n as f64 / 1e3),
        1_000_000..=999_949_999 => format!("{:.1} MB", n as f64 / 1e6),
        _ => format!("{:.2} GB", n as f64 / 1e9),
    }
}

impl Browser {
    // --- zoom ----------------------------------------------------------

    /// Device pixels for each CSS pixel of the active page.
    pub(super) fn page_scale(&self) -> f32 {
        self.scale * self.zoom()
    }

    pub(super) fn zoom(&self) -> f32 {
        self.tabs.get(self.active).map_or(1.0, |t| t.zoom())
    }

    pub(super) fn viewport_at(&self, zoom: f32) -> (f32, f32) {
        let c = self.content_rect();
        (c.w / (self.scale * zoom), c.h / (self.scale * zoom))
    }

    /// `step` 0: back to 100%.
    pub(super) fn zoom_by(&mut self, step: i32) {
        let Some(t) = self.tabs.get(self.active).filter(|t| !t.is_settings()) else { return };
        let Some(site) = t.url().map(site) else { return };
        let z = match step {
            0 => 1.0,
            1.. => ZOOMS.iter().copied().find(|z| *z > t.zoom + 0.01).unwrap_or(t.zoom),
            _ => ZOOMS.iter().rev().copied().find(|z| *z < t.zoom - 0.01).unwrap_or(t.zoom),
        };
        if z == 1.0 {
            self.tools.zooms.remove(&site);
        } else {
            self.tools.zooms.insert(site, z);
        }
        self.close_popup();
        for i in 0..self.tabs.len() {
            self.zoom_site(i);
        }
        self.request_redraw();
    }

    /// Ctrl+wheel: one step for each notch. Touchpads send many small parts.
    pub(super) fn zoom_wheel(&mut self, notches: f32) {
        if self.tools.wheel * notches < 0.0 {
            self.tools.wheel = 0.0;
        }
        self.tools.wheel += notches;
        // (a little less than one, for sums that do not quite reach it)
        if self.tools.wheel.abs() >= 0.99 {
            self.zoom_by(if self.tools.wheel > 0.0 { 1 } else { -1 });
            self.tools.wheel = 0.0;
        }
    }

    /// Give tab `i` the zoom of the site it shows.
    pub(super) fn zoom_site(&mut self, i: usize) {
        let z = self.tabs[i].url().and_then(|u| self.tools.zooms.get(&site(u))).copied().unwrap_or(1.0);
        let t = &mut self.tabs[i];
        if z == t.zoom {
            return;
        }
        // Stay at the same place of the page, as good as it goes.
        t.restore_scroll = (t.scroll_y > 0.0).then_some(t.scroll_y * (t.zoom / z).sqrt());
        t.zoom = z;
        let (w, h) = self.viewport_at(z);
        self.tabs[i].content.send(Cmd::Viewport { w, h });
    }

    // --- find in page ----------------------------------------------------

    pub(super) fn open_find(&mut self) {
        if !self.page_tab() {
            return;
        }
        let f = self.tools.find.get_or_insert_default();
        f.focused = true;
        f.all_selected = !f.text.is_empty();
        f.caret = f.text.chars().count();
        self.address.focused = false;
        self.search(0);
    }

    pub(super) fn close_find(&mut self) {
        if self.tools.find.take().is_some() {
            self.tools.found = (0, 0);
            for t in &self.tabs {
                t.content.send(Cmd::Find { query: None, step: 0 });
            }
            self.request_redraw();
        }
    }

    pub(super) fn search(&mut self, step: i32) {
        let Some(f) = &self.tools.find else { return };
        if let Some(t) = self.tabs.get(self.active) {
            t.content.send(Cmd::Find { query: Some(f.text.clone()), step });
        }
        self.request_redraw();
    }

    pub(super) fn find_next(&mut self, step: i32) {
        if self.tools.find.is_some() {
            self.search(step);
        } else {
            self.open_find();
        }
    }

    pub(super) fn found(&mut self, at: usize, total: usize) {
        self.tools.found = (at, total);
        self.request_redraw();
    }

    // --- bookmarks ---------------------------------------------------------

    fn bookmark_target(&self) -> Option<(String, String)> {
        let t = self.tabs.get(self.active).filter(|t| !t.is_settings())?;
        let u = t.url().filter(|u| matches!(u.scheme(), "http" | "https" | "file"))?;
        Some((u.to_string(), t.title.clone()))
    }

    pub(super) fn bookmarks(&mut self) -> Vec<profile::Bookmark> {
        match self.profile.as_mut() {
            Some(p) => p.bookmarks().unwrap_or_else(|e| {
                eprintln!("raccoon: cannot read bookmarks: {e}");
                Vec::new()
            }),
            None => self.tools.bookmarks.iter().rev().cloned().collect(),
        }
    }

    fn set_bookmark(&mut self, url: &str, title: Option<&str>) {
        *self.tools.starred.borrow_mut() = None;
        match (self.profile.as_mut(), title) {
            (Some(p), Some(t)) => {
                if let Err(e) = p.add_bookmark(url, t) {
                    self.toast("The bookmark was not saved", &e);
                }
            }
            (Some(p), None) => drop(p.remove_bookmark(url)),
            (None, t) => {
                self.tools.bookmarks.retain(|b| b.url != url);
                if let Some(t) = t {
                    self.tools.bookmarks.push(profile::Bookmark { url: url.into(), title: t.into() });
                }
            }
        }
        self.refresh_own("bookmarks");
        self.request_redraw();
    }

    /// Whether the active page is bookmarked; None: it cannot be.
    pub(super) fn starred(&mut self) -> Option<bool> {
        let (url, _) = self.bookmark_target()?;
        if let Some((u, on)) = &*self.tools.starred.borrow() {
            if *u == url {
                return Some(*on);
            }
        }
        let on = match self.profile.as_mut() {
            Some(p) => p.is_bookmarked(&url).unwrap_or(false),
            None => self.tools.bookmarks.iter().any(|b| b.url == url),
        };
        *self.tools.starred.borrow_mut() = Some((url, on));
        Some(on)
    }

    pub(super) fn toggle_bookmark(&mut self) {
        let Some((url, title)) = self.bookmark_target() else { return };
        let on = self.starred() == Some(true);
        self.set_bookmark(&url, (!on).then_some(title.as_str()));
        if !on && self.profile.is_none() {
            self.toast("Bookmarked until Raccoon is closed", "Without a profile nothing is written to disk.");
        }
    }

    /// The profile changed: what is known about bookmarks is outdated.
    pub(super) fn forget_bookmarks(&mut self) {
        self.tools.bookmarks.clear();
        *self.tools.starred.borrow_mut() = None;
    }

    // --- downloads -------------------------------------------------------

    pub(super) fn on_download(&mut self, item: download::Item) {
        match &item.state {
            download::State::Running if item.received == 0 => self.toast(&format!("Downloading {}", item.name()), "Ctrl+J shows all downloads."),
            download::State::Done => {
                let dir = item.path.parent().map(|p| p.display().to_string()).unwrap_or_default();
                self.toast(&format!("Downloaded {}", item.name()), &format!("{} in {dir}", size_text(item.received)));
            }
            download::State::Failed(e) => self.toast(&format!("{} was not downloaded", item.name()), e),
            _ => {}
        }
        if item.state != download::State::Running || item.received == 0 {
            return self.refresh_own("downloads");
        }
        // Progress goes into the page as it is: loading it again would
        // swallow clicks.
        if let Some(t) = self.tabs.get(self.active).filter(|t| t.url().is_some_and(|u| u.as_str() == DOWNLOADS_URL)) {
            let (text, part) = progress(&item);
            let js = format!("{{const s=document.getElementById('s{0}'),b=document.getElementById('b{0}');if(s)s.textContent='{text}';if(b)b.style.width='{part:.1}%'}}", item.id);
            t.content.send(Cmd::DevEval(js));
        }
    }

    fn save_link(&mut self, url: Url, referrer: Option<Url>) {
        let req = raccoon_net::Request {
            url,
            method: "GET".into(),
            headers: Vec::new(),
            body: None,
            dest: raccoon_net::Dest::Document,
            referrer: referrer.filter(|r| matches!(r.scheme(), "http" | "https")),
            mode: raccoon_net::Mode::NoCors,
            credentials: raccoon_net::Credentials::Include,
        };
        if let Err(e) = download::start(req, None) {
            self.toast("Nothing was downloaded", &e);
        }
    }

    pub(super) fn save_from(&mut self, tab: usize, url: Url) {
        let referrer = self.tabs.get(tab).and_then(|t| t.url()).cloned();
        self.save_link(url, referrer);
    }

    // --- the browser's own pages -----------------------------------------

    pub(super) fn open_own(&mut self, url: &str) {
        let url = Url::parse(url).unwrap();
        match self.tabs.iter().position(|t| t.url().is_some_and(|u| u.scheme() == "about" && u.path() == url.path())) {
            Some(i) => {
                self.activate(i);
                self.reload();
            }
            None if self.tabs.get(self.active).and_then(|t| t.url()).is_some_and(|u| u.as_str() == "about:home") => {
                self.navigate(self.active, url, true);
                self.sync_address();
            }
            None => self.open_tab(url, true),
        }
    }

    /// Show the news on `about:{path}` where it is open.
    pub(super) fn refresh_own(&mut self, path: &str) {
        let open = self.tabs.get(self.active).and_then(|t| t.url()).is_some_and(|u| u.scheme() == "about" && u.path() == path);
        if open && self.tabs[self.active].loading {
            self.tools.stale = true;
        } else if open {
            self.tools.stale = false;
            self.reload();
        }
    }

    /// What a link on one of these pages does. True: handled.
    pub(super) fn own_action(&mut self, url: &Url, referrer: Option<&Url>) -> bool {
        // Only the page itself may ask for it.
        if !is_own_page(url) || url.query().is_none() || !referrer.is_some_and(|r| r.scheme() == "about" && r.path() == url.path()) {
            return false;
        }
        for (k, v) in url.query_pairs().into_owned().collect::<Vec<_>>() {
            match (url.path(), k.as_str()) {
                ("downloads", "cancel") => {
                    if let Ok(id) = v.parse() {
                        download::cancel(id);
                    }
                }
                ("downloads", "clear") => download::clear(),
                ("downloads", "folder") => {
                    let dir = v.parse().ok().and_then(|id: u64| download::list().into_iter().find(|i| i.id == id)).and_then(|i| i.path.parent().map(PathBuf::from));
                    if let Some(d) = dir {
                        show_folder(d);
                    }
                }
                ("bookmarks", "remove") => self.set_bookmark(&v, None),
                _ => return false,
            }
        }
        true
    }

    pub(super) fn own_page(&mut self, url: &Url) -> String {
        match url.path() {
            "downloads" => downloads_page(&download::list()),
            "bookmarks" => {
                let list = self.bookmarks();
                bookmarks_page(&list, self.profile.is_some())
            }
            _ => history_page(self.profile.as_mut(), url.query_pairs().find(|(k, _)| k == "q").map(|(_, v)| v.into_owned()).as_deref()),
        }
    }

    // --- closed tabs -------------------------------------------------------

    pub(super) fn remember_closed(&mut self, t: &mut Tab) {
        let mut h = std::mem::take(&mut t.history);
        if h.get(t.pos).is_none_or(|e| e.url.as_str() == "about:home" || is_native_url(e.url.as_str())) {
            return;
        }
        h[t.pos].scroll = t.scroll_y;
        // Every page has to be loaded again, by whatever tab.
        for (i, e) in h.iter_mut().enumerate() {
            e.doc = u64::MAX - i as u64;
        }
        self.tools.closed.push((h, t.pos));
        if self.tools.closed.len() > CLOSED_TABS {
            self.tools.closed.remove(0);
        }
    }

    pub(super) fn reopen_tab(&mut self) {
        let Some((history, pos)) = self.tools.closed.pop() else { return };
        let (url, scroll) = (history[pos].url.clone(), history[pos].scroll);
        self.open_tab(url.clone(), true);
        let i = self.active;
        self.tabs[i].history = history;
        self.tabs[i].pos = pos;
        self.navigate(i, url, false);
        self.tabs[i].restore_scroll = Some(scroll);
        self.sync_address();
    }

    // --- the last session ----------------------------------------------------

    /// Write down the open tabs in the profile, if they changed; unless
    /// `now`, not more often than every few seconds.
    pub(super) fn save_session(&mut self, now: bool) {
        if self.lock.is_some() || (!now && self.tools.session_at.is_some_and(|t| t.elapsed() < SESSION_EVERY)) {
            return;
        }
        let Some(p) = self.profile.as_ref() else { return };
        self.tools.session_at = Some(Instant::now());
        let (mut fields, mut active) = (Vec::new(), 0);
        let own = |u: &Url| u.as_str() == "about:home" || is_native_url(u.as_str());
        let kept = self.tabs.iter().enumerate().filter(|(_, t)| t.url().is_some_and(|u| !own(u)));
        for (n, (i, t)) in kept.take(SESSION_TABS).enumerate() {
            if i <= self.active {
                active = n;
            }
            // What is near the page shown.
            let from = t.pos.saturating_sub(SESSION_PAGES);
            let list = &t.history[from..t.history.len().min(t.pos + SESSION_PAGES)];
            fields.extend([t.title.clone(), (t.pos - from).to_string(), list.len().to_string()]);
            for (k, e) in list.iter().enumerate() {
                let scroll = if from + k == t.pos { t.scroll_y } else { e.scroll };
                let state = e.state.clone().filter(|s| s.len() <= SESSION_STATE).unwrap_or_default();
                fields.extend([e.url.to_string(), (scroll as i64).to_string(), state]);
            }
        }
        fields.insert(0, active.to_string());
        if self.tools.session == fields {
            return;
        }
        match p.save_session(&fields.iter().map(String::as_str).collect::<Vec<_>>()) {
            Ok(()) => self.tools.session = fields,
            Err(e) => eprintln!("raccoon: cannot save the open tabs: {e}"),
        }
    }

    /// After a profile was unlocked: its tabs from last time, or, if they are
    /// not to be opened, make them the ones closed last.
    pub(super) fn restore_session(&mut self) {
        self.tools.session.clear();
        let blank = |t: &Tab| t.url().is_none_or(|u| u.as_str() == "about:home" || is_native_url(u.as_str()));
        let at_home = self.tabs.len() == 1 && blank(&self.tabs[0]);
        // Tabs that stayed open while the profile was locked are still here.
        if self.tabs.len() > 1 {
            return;
        }
        let Some((active, list)) = self.profile.as_ref().and_then(Profile::session).and_then(read_session) else { return };
        if !self.settings.restore_tabs {
            let mut list: Vec<_> = list.into_iter().map(|(_, h, pos)| (h, pos)).collect();
            // The one last shown comes back first.
            let shown = list.remove(active);
            list.reverse();
            list.push(shown);
            let extra = list.len().saturating_sub(CLOSED_TABS);
            list.drain(..extra);
            self.tools.closed = list;
            return;
        }
        for (title, history, pos) in list {
            self.open_tab(Url::parse("about:blank").unwrap(), false);
            let i = self.tabs.len() - 1;
            // It loads when it is first looked at.
            let fresh = self.spawn_content(self.tabs[i].id, false);
            let t = &mut self.tabs[i];
            t.content = fresh;
            t.scroll_y = history[pos].scroll;
            (t.title, t.history, t.pos) = (title, history, pos);
            (t.loading, t.hibernated) = (false, true);
        }
        if at_home {
            self.activate(active + 1);
            self.drop_tab(0);
        }
        self.request_redraw();
    }

    /// The navigation `nav` of a tab led nowhere: back to the page of `back`.
    pub(super) fn stayed(&mut self, i: usize, nav: u64, back: Option<u64>) {
        let t = &mut self.tabs[i];
        if t.nav != nav {
            return;
        }
        t.loading = false;
        let Some(back) = back else {
            // A tab opened for a download has nothing to show.
            if self.tabs.len() > 1 {
                self.drop_tab(i);
            } else {
                self.navigate(i, Url::parse("about:home").unwrap(), false);
                self.sync_address();
            }
            return;
        };
        t.nav = back;
        t.restore_scroll = None;
        match t.left.take() {
            // The page was left for a new entry ...
            Some((pos, None)) => {
                t.history.truncate(t.pos);
                t.pos = pos.min(t.history.len().saturating_sub(1));
            }
            // ... or in place, or for another entry.
            Some((pos, Some((url, doc)))) => {
                if let Some(h) = t.history.get_mut(t.pos) {
                    h.url = url;
                    h.doc = doc;
                }
                t.pos = pos.min(t.history.len().saturating_sub(1));
            }
            None => {}
        }
        if i == self.active && !self.address.focused {
            self.sync_address();
        }
        self.request_redraw();
    }

    // --- message boxes and files --------------------------------------------

    pub(super) fn put_dialog(&mut self, tab: u64, d: Dialog) {
        let mut field = TextField { focused: true, ..Default::default() };
        field.set(&d.value);
        field.all_selected = !d.value.is_empty();
        self.tools.boxes.push(Box_ { tab, what: What::Page(d), field, shown: None });
        self.close_popup();
        self.request_redraw();
    }

    /// Message boxes of a page that is left: their scripts go on (and end).
    pub(super) fn drop_dialogs(&mut self, tab: u64) {
        self.tools.boxes.retain(|b| b.tab != tab);
    }

    pub(super) fn pick_files(&mut self, tab: u64, field: FileField, multiple: bool, accept: String) {
        if self.tools.choosing || self.tabs.get(self.active).map(|t| t.id) != Some(tab) {
            return;
        }
        self.tools.choosing = true;
        let proxy = self.proxy.clone();
        let spawned = std::thread::Builder::new().name("raccoon-files".into()).spawn(move || {
            let chosen = choose_files(multiple, &accept);
            let _ = proxy.send_event(UserEvent::Files { tab, field, chosen });
        });
        self.tools.choosing = spawned.is_ok();
    }

    /// The file chooser closed. None: there is none, so ask here.
    pub(super) fn files_chosen(&mut self, tab: u64, f: FileField, chosen: Option<Vec<PathBuf>>) {
        self.tools.choosing = false;
        match chosen {
            Some(paths) if !paths.is_empty() => {
                crate::frames::send(f.window, Cmd::Files { nav: f.nav, node: f.node, paths });
            }
            Some(_) => {}
            None => {
                let field = TextField { focused: true, ..Default::default() };
                self.tools.boxes.push(Box_ { tab, what: What::Path(f), field, shown: None });
                self.request_redraw();
            }
        }
    }

    fn box_index(&self) -> Option<usize> {
        let id = self.tabs.get(self.active)?.id;
        self.tools.boxes.iter().position(|b| b.tab == id)
    }

    fn press(&mut self, p: Press) {
        match p {
            Press::FindField => {
                if let Some(f) = &mut self.tools.find {
                    f.focused = true;
                }
                self.address.focused = false;
            }
            Press::FindPrev => self.search(-1),
            Press::FindNext => self.search(1),
            Press::FindClose => self.close_find(),
            Press::Ok | Press::Cancel | Press::Quiet => {
                let Some(i) = self.box_index() else { return };
                if self.tools.boxes[i].shown.is_none_or(|t| t.elapsed() < ARMED) {
                    return;
                }
                let b = self.tools.boxes.remove(i);
                match b.what {
                    What::Page(d) => {
                        if p == Press::Quiet {
                            if let Some(r) = self.tab_by_id(b.tab).and_then(|t| self.tabs[t].report.as_ref()) {
                                r.quiet.store(true, std::sync::atomic::Ordering::Relaxed);
                            }
                        }
                        let _ = d.answer.send((p == Press::Ok).then_some(b.field.text));
                    }
                    What::Path(f) if p == Press::Ok => {
                        let text = b.field.text.trim().to_owned();
                        let path = match (text.strip_prefix("~/"), std::env::var_os("HOME")) {
                            (Some(rest), Some(home)) => PathBuf::from(home).join(rest),
                            _ => PathBuf::from(&text),
                        };
                        if path.is_file() {
                            crate::frames::send(f.window, Cmd::Files { nav: f.nav, node: f.node, paths: vec![path] });
                        } else if !text.is_empty() {
                            self.toast("There is no such file", &text);
                        }
                    }
                    What::Path(_) => {}
                }
            }
        }
        self.request_redraw();
    }

    /// Mouse and keys for the message box or the find bar; true: consumed.
    pub(super) fn tools_event(&mut self, event: &WindowEvent) -> bool {
        let boxed = self.box_index();
        if boxed.is_none() && self.tools.find.is_none() {
            return false;
        }
        let (x, y) = self.mouse;
        match event {
            WindowEvent::MouseInput { state, button, .. } => {
                let hit = self.tools.hits.iter().find(|(r, _)| r.contains(x, y)).map(|h| h.1);
                if let Some(p) = hit {
                    if *button == MouseButton::Left && *state == ElementState::Pressed {
                        self.press(p);
                    }
                    return true;
                }
                if let Some(f) = self.tools.find.as_mut().filter(|_| *state == ElementState::Pressed) {
                    f.focused = false;
                }
                // The page waits behind its message box.
                boxed.is_some() && matches!(self.hit(x, y), Hit::Content | Hit::Scrollbar)
            }
            WindowEvent::MouseWheel { .. } => boxed.is_some() && self.hit(x, y) == Hit::Content,
            WindowEvent::Ime(winit::event::Ime::Commit(s)) if !self.address.focused => self.type_into(boxed, s),
            WindowEvent::KeyboardInput { event, is_synthetic: false, .. } if !self.address.focused => {
                if event.state != ElementState::Pressed {
                    return boxed.is_some();
                }
                let ctrl = self.modifiers.control_key() || self.modifiers.super_key();
                let shift = self.modifiers.shift_key();
                if boxed.is_none() && !self.tools.find.as_ref().is_some_and(|f| f.focused) {
                    return false;
                }
                match &event.logical_key {
                    Key::Character(c) if ctrl => match c.to_lowercase().as_str() {
                        "a" => self.edit_field(boxed, |f| f.all_selected = true),
                        "v" => {
                            let Some(t) = self.paste() else { return true };
                            return self.type_into(boxed, &t);
                        }
                        "c" => {
                            let t = self.field(boxed).map(|f| f.text.clone()).unwrap_or_default();
                            self.copy(&t);
                        }
                        // Tabs can still be changed and closed.
                        _ => return false,
                    },
                    Key::Named(NamedKey::Tab) if ctrl => return false,
                    Key::Named(NamedKey::Escape) => self.press(if boxed.is_some() { Press::Cancel } else { Press::FindClose }),
                    Key::Named(NamedKey::Enter) => self.press(if boxed.is_some() {
                        Press::Ok
                    } else if shift {
                        Press::FindPrev
                    } else {
                        Press::FindNext
                    }),
                    Key::Named(NamedKey::Backspace) => self.edit_field(boxed, TextField::backspace),
                    Key::Named(NamedKey::Delete) => self.edit_field(boxed, TextField::delete),
                    Key::Named(k @ (NamedKey::ArrowLeft | NamedKey::ArrowRight | NamedKey::Home | NamedKey::End)) => {
                        let k = *k;
                        self.move_caret(boxed, k);
                    }
                    Key::Named(NamedKey::F3) => self.find_next(if shift { -1 } else { 1 }),
                    _ => {
                        if let Some(t) = event.text.as_ref().filter(|t| !ctrl && !t.chars().all(char::is_control)) {
                            return self.type_into(boxed, &t.to_string());
                        }
                    }
                }
                self.request_redraw();
                true
            }
            _ => false,
        }
    }

    fn field(&mut self, boxed: Option<usize>) -> Option<&mut TextField> {
        match boxed {
            Some(i) => Some(&mut self.tools.boxes[i].field),
            None => self.tools.find.as_mut(),
        }
    }

    fn type_into(&mut self, boxed: Option<usize>, s: &str) -> bool {
        self.edit_field(boxed, |f| f.insert(s));
        true
    }

    /// Change the text; the search follows it.
    fn edit_field(&mut self, boxed: Option<usize>, f: impl FnOnce(&mut TextField)) {
        let Some(field) = self.field(boxed) else { return };
        let before = field.text.clone();
        f(field);
        let changed = field.text != before;
        if changed && boxed.is_none() {
            self.search(0);
        }
        self.request_redraw();
    }

    fn move_caret(&mut self, boxed: Option<usize>, k: NamedKey) {
        if let Some(f) = self.field(boxed) {
            f.go(k);
        }
    }

    // --- drawing -------------------------------------------------------------

    /// The zoom, when it is not 100%, and the bookmark ribbon, at the right
    /// end of the address field. Returns the width taken.
    pub(super) fn draw_address_end(&mut self, a: Rect, bg: Color) -> f32 {
        let s = self.scale;
        let mut used = 0.0;
        if let Some(on) = self.starred() {
            let r = self.star_rect();
            let (w, h) = (10.0 * s, 14.0 * s);
            let (x, y) = ((r.x + (r.w - w) / 2.0).round(), (r.y + (r.h - h) / 2.0).round());
            let hovered = self.hover == Hit::Star;
            let ink = if on { theme::ACCENT() } else if hovered { theme::TEXT() } else { theme::MUTED() };
            // A ribbon with a notch at its end.
            let notch = |b: &mut Self, up: f32, c: Color| {
                let q = w * 0.72;
                b.scene.rect_rotated(Rect::new(x + (w - q) / 2.0, y + h - q / 2.0 - up, q, q), c, 0.0, 45.0, x + w / 2.0, y + h - up);
            };
            self.scene.rect(Rect::new(x, y, w, h), ink, 1.5 * s);
            if !on {
                let t = 1.5 * s;
                self.scene.rect(Rect::new(x + t, y + t, w - 2.0 * t, h - t), bg, 0.0);
                notch(self, 0.0, ink);
                notch(self, -t * 1.4, bg);
            } else {
                notch(self, 0.0, bg);
            }
            used += r.w;
        }
        let z = self.zoom();
        if (z - 1.0).abs() > 0.001 {
            let label = format!("{}%", (z * 100.0).round());
            let r = Rect::new(a.right() - used - self.s(46.0), a.y + self.s(5.0), self.s(42.0), a.h - self.s(10.0));
            self.scene.rect(r, theme::HOVER(), r.h / 2.0);
            self.icon(r, &label, theme::TEXT(), 11.5 * s);
            used += self.s(48.0);
        }
        used
    }

    pub(super) fn star_rect(&self) -> Rect {
        let a = self.address_rect();
        let w = self.s(30.0);
        Rect::new(a.right() - w - self.s(4.0), a.y, w, a.h)
    }

    fn draw_field(&mut self, r: Rect, boxed: Option<usize>) {
        let Some(f) = self.field(boxed) else { return };
        let look = f.look();
        self.draw_text_field(r, look, "");
    }

    /// `hint` is shown while the field is empty.
    pub(super) fn draw_text_field(&mut self, r: Rect, (text, caret, all, focused): FieldLook, hint: &str) {
        let s = self.scale;
        let (face, font) = (self.ui_face, UI_FONT * s);
        if focused {
            self.scene.rect(Rect::new(r.x - s, r.y - s, r.w + 2.0 * s, r.h + 2.0 * s), theme::ACCENT(), 7.0 * s);
        } else {
            self.scene.rect(Rect::new(r.x - 1.0, r.y - 1.0, r.w + 2.0, r.h + 2.0), theme::BORDER(), 7.0 * s);
        }
        self.scene.rect(r, theme::FIELD_FOCUS(), 6.0 * s);
        let inner = Rect::new(r.x + 8.0 * s, r.y, r.w - 16.0 * s, r.h);
        let m = self.fonts.line_metrics(face, font);
        let base = (r.y + (r.h + m.ascent - m.descent) / 2.0).round();
        self.scene.push_clip_rect(inner);
        let cx = self.text_width(face, font, &text[..caret]);
        let tx = inner.x - (cx - inner.w + 4.0 * s).max(0.0);
        let line = m.ascent + m.descent;
        if all && focused && !text.is_empty() {
            let w = self.text_width(face, font, &text);
            self.scene.rect(Rect::new(tx, base - m.ascent, w, line), theme::SELECTION(), 2.0 * s);
        }
        self.scene.text(&mut self.fonts, face, font, tx, base, theme::TEXT(), &text);
        if text.is_empty() && !focused {
            self.scene.text(&mut self.fonts, face, font, inner.x, base, theme::MUTED(), hint);
        }
        if focused && !all {
            self.scene.rect(Rect::new((tx + cx).round(), base - m.ascent, (1.5 * s).max(1.0), line), theme::TEXT(), 0.0);
        }
        self.scene.pop_clip_rect();
    }

    pub(super) fn draw_tools(&mut self) {
        self.tools.hits.clear();
        let full = Rect::new(0.0, 0.0, self.size.0 as f32, self.size.1 as f32);
        self.scene.push_clip_rect(full);
        if self.tools.find.is_some() && self.page_tab() {
            self.draw_find();
        }
        if let Some(i) = self.box_index() {
            self.draw_box(i);
        }
        self.scene.pop_clip_rect();
    }

    fn draw_find(&mut self) {
        let s = self.scale;
        let c = self.content_rect();
        let w = self.s(FIND_W).min(c.w - self.s(24.0)).max(self.s(200.0));
        let r = Rect::new((c.right() - w - self.s(18.0)).max(0.0), c.y + self.s(6.0), w, self.s(FIND_H));
        self.card_shadow(r);
        let b = self.s(28.0);
        let mut x = r.right() - self.s(6.0) - b;
        let mut buttons = Vec::new();
        for (label, p) in [("×", Press::FindClose), ("↓", Press::FindNext), ("↑", Press::FindPrev)] {
            buttons.push((Rect::new(x, r.y + (r.h - b) / 2.0, b, b), label, p));
            x -= b + self.s(2.0);
        }
        let (at, total) = self.tools.found;
        let empty = self.tools.find.as_ref().is_none_or(|f| f.text.trim().is_empty());
        let label = match total {
            _ if empty => String::new(),
            0 => "Not found".into(),
            n => format!("{} of {n}", at + 1),
        };
        let cw = self.s(78.0);
        let count = Rect::new(x + b - cw, r.y, cw, r.h);
        self.icon(count, &label, if total == 0 { theme::DANGER() } else { theme::MUTED() }, 12.0 * s);
        let field = Rect::new(r.x + self.s(8.0), r.y + self.s(6.0), (count.x - r.x - self.s(12.0)).max(self.s(40.0)), r.h - self.s(12.0));
        self.draw_field(field, None);
        for (r, label, p) in buttons {
            if r.contains(self.mouse.0, self.mouse.1) {
                self.scene.rect(r, theme::HOVER(), 6.0 * s);
            }
            self.icon(r, label, theme::TEXT(), 15.0 * s);
            self.tools.hits.push((r, p));
        }
        self.tools.hits.push((field, Press::FindField));
    }

    fn draw_box(&mut self, i: usize) {
        let s = self.scale;
        let b = &mut self.tools.boxes[i];
        b.shown.get_or_insert_with(Instant::now);
        let (title, text, asks, cancels, again) = match &b.what {
            What::Page(d) => {
                let site = d.origin.split("://").last().unwrap_or("").to_owned();
                let title = if d.origin.starts_with("http") { format!("{site} says") } else { "This page says".into() };
                (title, d.text.clone(), d.kind == DialogKind::Prompt, d.kind != DialogKind::Alert, d.again)
            }
            What::Path(_) => ("Choose a file".into(), "No file chooser (zenity or kdialog) is installed. Type the path of the file:".into(), true, true, false),
        };
        let c = self.content_rect();
        let w = self.s(460.0).min(c.w - self.s(24.0)).max(self.s(200.0));
        let (pad, font, small) = (self.s(18.0), 14.0 * s, 13.0 * s);
        let lh = font * 1.45;
        let mut lines: Vec<String> = Vec::new();
        for l in text.lines().take(MAX_LINES + 1) {
            for part in self.wrap(font, l, w - 2.0 * pad) {
                let (face, max) = (self.ui_face, w - 2.0 * pad);
                lines.push(self.ellipsize(face, font, &part, max));
            }
        }
        if lines.len() > MAX_LINES {
            lines.truncate(MAX_LINES);
            lines.push("…".into());
        }
        let h = pad * 2.0 + lh + self.s(6.0) + lines.len() as f32 * lh + if asks { self.s(46.0) } else { 0.0 } + self.s(16.0 + 32.0);
        let r = Rect::new((c.x + (c.w - w) / 2.0).round(), (c.y + self.s(24.0)).round(), w, h);
        self.scene.rect(c, Color::rgba(0, 0, 0, 90), 0.0);
        self.card_shadow(r);
        let (face, bold) = (self.ui_face, self.ui_bold);
        let mut y = r.y + pad;
        let title = self.ellipsize(bold, font, &title, w - 2.0 * pad);
        self.scene.text(&mut self.fonts, bold, font, r.x + pad, (y + font).round(), theme::TEXT(), &title);
        y += lh + self.s(6.0);
        for l in &lines {
            self.scene.text(&mut self.fonts, face, font, r.x + pad, (y + font).round(), theme::TEXT(), l);
            y += lh;
        }
        if asks {
            self.draw_field(Rect::new(r.x + pad, y + self.s(8.0), w - 2.0 * pad, self.s(32.0)), Some(i));
        }
        let by = r.bottom() - pad - self.s(32.0);
        let mut x = r.right() - pad;
        let mut buttons = vec![("OK", Press::Ok)];
        if cancels {
            buttons.push(("Cancel", Press::Cancel));
        }
        for (label, p) in buttons {
            let b = Rect::new(x - self.s(92.0), by, self.s(92.0), self.s(32.0));
            let main = p == Press::Ok;
            self.scene.rect(b, if main { theme::ACCENT() } else { theme::HOVER() }, b.h / 2.0);
            self.icon(b, label, if main { Color::WHITE } else { theme::TEXT() }, small);
            self.tools.hits.push((b, p));
            x -= self.s(100.0);
        }
        if again {
            let label = "Stop these messages";
            let tw = self.text_width(face, small, label);
            let b = Rect::new(r.x + pad, by, tw.min((x - r.x - pad).max(0.0)), self.s(32.0));
            self.icon(b, label, theme::DANGER(), small);
            self.tools.hits.push((b, Press::Quiet));
        }
    }
}

impl FileField {
    pub(super) fn new(window: crate::frames::WinId, nav: u64, node: i64) -> FileField {
        FileField { window, nav, node }
    }
}

fn show_folder(dir: PathBuf) {
    let tool = if cfg!(windows) { "explorer" } else { "xdg-open" };
    std::thread::spawn(move || {
        if let Err(e) = std::process::Command::new(tool).arg(&dir).status() {
            eprintln!("raccoon: cannot show {}: {e}", dir.display());
        }
    });
}

/// The desktop's file chooser. None: there is none. `RACCOON_FILE_CHOOSER`
/// names a program to use instead; it prints a path on each line.
#[cfg(target_os = "android")]
use crate::android::choose_files;

#[cfg(not(target_os = "android"))]
fn choose_files(multiple: bool, accept: &str) -> Option<Vec<PathBuf>> {
    let run = |cmd: &mut std::process::Command| -> Option<Vec<PathBuf>> {
        let out = cmd.stdin(std::process::Stdio::null()).stderr(std::process::Stdio::null()).output().ok()?;
        Some(String::from_utf8_lossy(&out.stdout).lines().map(|l| l.trim_end_matches('\r')).filter(|l| !l.is_empty()).map(PathBuf::from).collect())
    };
    if let Some(p) = std::env::var_os("RACCOON_FILE_CHOOSER") {
        return run(&mut std::process::Command::new(p));
    }
    // Endings only (".png,.jpg"); kinds such as image/* are not translated.
    let endings: Vec<String> = accept.split(',').map(str::trim).filter(|a| a.starts_with('.') && a[1..].chars().all(|c| c.is_ascii_alphanumeric() || c == '.')).map(|a| format!("*{a}")).collect();
    let filter = (!endings.is_empty() && accept.split(',').count() == endings.len()).then(|| endings.join(" "));
    #[cfg(windows)]
    {
        let script = format!(
            "Add-Type -AssemblyName System.Windows.Forms; [Console]::OutputEncoding=[Text.Encoding]::UTF8; $d=New-Object System.Windows.Forms.OpenFileDialog; $d.Multiselect=${multiple}; {} if($d.ShowDialog() -eq 'OK'){{$d.FileNames}}",
            filter.map(|f| format!("$d.Filter='Files|{0}|All files|*.*';", f.replace(' ', ";"))).unwrap_or_default()
        );
        return run(std::process::Command::new("powershell").args(["-NoProfile", "-STA", "-Command", &script]));
    }
    #[allow(unreachable_code)]
    {
        let zenity = || {
            let mut c = std::process::Command::new("zenity");
            c.args(["--file-selection", "--title=Choose files", "--separator=\n"]);
            if multiple {
                c.arg("--multiple");
            }
            if let Some(f) = &filter {
                c.arg(format!("--file-filter={f}")).arg("--file-filter=*");
            }
            run(&mut c)
        };
        let kdialog = || {
            let mut c = std::process::Command::new("kdialog");
            c.args(["--title", "Choose files"]);
            if multiple {
                c.args(["--multiple", "--separate-output"]);
            }
            c.args(["--getopenfilename", "."]);
            if let Some(f) = &filter {
                c.arg(f);
            }
            run(&mut c)
        };
        if std::env::var("XDG_CURRENT_DESKTOP").is_ok_and(|d| d.contains("KDE")) { kdialog().or_else(zenity) } else { zenity().or_else(kdialog) }
    }
}

const STYLE: &str = "html{background:#f6f5f9}body{font-family:system-ui,sans-serif;max-width:860px;margin:32px auto;padding:0 20px;color:#1f2330;background:#f6f5f9}\
    h1{font-size:26px;margin:0 0 18px}.e{display:flex;align-items:center;gap:14px;padding:10px 14px;margin:0 0 6px;background:#fff;border:1px solid #e3e1ea;border-radius:10px;color:#1f2330}\
    .x{flex:1;min-width:0;text-decoration:none;color:inherit}.t,.u{white-space:nowrap;overflow:hidden;text-overflow:ellipsis}.t{font-size:14px}.u,.m{font-size:12px;color:#6a7080}\
    .m{font-size:13px}.a{font-size:13px;color:#6b5b95;white-space:nowrap}.d{color:#b03030}\
    .bar{height:4px;margin-top:6px;border-radius:2px;background:#e3e1ea}.bar div{height:4px;border-radius:2px;background:#6b5b95}\
    @media (prefers-color-scheme: dark){html,body{background:#1c1b22;color:#fbfbfe}.e{background:#2b2a33;border-color:#45434f;color:#fbfbfe}.u,.m{color:#b4b2c2}.a{color:#a995e6}.d{color:#ff8484}.bar{background:#45434f}.bar div{background:#a995e6}}";

/// "1.2 MB of 4.0 MB", and the percentage.
fn progress(i: &download::Item) -> (String, f64) {
    let got = size_text(i.received);
    match i.total.filter(|t| *t > 0) {
        Some(t) => (format!("{got} of {}", size_text(t)), (i.received as f64 / t as f64 * 100.0).min(100.0)),
        None => (got, 0.0),
    }
}

fn downloads_page(items: &[download::Item]) -> String {
    let mut out = format!("<!DOCTYPE html><html><head><meta charset=utf-8><title>Downloads</title><style>{STYLE}</style></head><body><h1>Downloads</h1>");
    if items.is_empty() {
        out.push_str("<p class=m>Nothing has been downloaded since Raccoon was started.</p>");
    } else {
        out.push_str("<p class=m>This list is not kept when Raccoon closes; the files are. <a class=a href='about:downloads?clear=1'>Clear the list</a></p>");
    }
    for i in items {
        let got = size_text(i.received);
        let (state, bar, act) = match &i.state {
            download::State::Running => {
                let (text, p) = progress(i);
                (
                    format!("<span id=s{}>{text}</span>", i.id),
                    i.total.map(|_| format!("<div class=bar><div id=b{} style='width:{p:.1}%'></div></div>", i.id)).unwrap_or_default(),
                    format!("<a class='a d' href='about:downloads?cancel={}'>Cancel</a>", i.id),
                )
            }
            download::State::Done => (got, String::new(), format!("<a class=a href='about:downloads?folder={}'>Show in folder</a>", i.id)),
            download::State::Cancelled => ("Cancelled".into(), String::new(), String::new()),
            download::State::Failed(e) => (format!("<span class=d>Failed: {}</span>", html_escape(e)), String::new(), String::new()),
        };
        out.push_str(&format!("<div class=e><div class=x><div class=t>{}</div><div class=u>{state} · {}</div>{bar}</div>{act}</div>", html_escape(&i.name()), html_escape(&i.url)));
    }
    out + "</body></html>"
}

fn bookmarks_page(list: &[profile::Bookmark], profile: bool) -> String {
    let mut out = format!("<!DOCTYPE html><html><head><meta charset=utf-8><title>Bookmarks</title><style>{STYLE}</style></head><body><h1>Bookmarks</h1>");
    out.push_str(match (list.is_empty(), profile) {
        (true, _) => "<p class=m>No bookmarks yet. Ctrl+D or the ribbon in the address field adds the page you are on.</p>",
        (_, true) => "<p class=m>Stored encrypted in your profile.</p>",
        (_, false) => "<p class=m>Without a profile, bookmarks last until Raccoon is closed.</p>",
    });
    for b in list {
        let remove = url::form_urlencoded::Serializer::new(String::new()).append_pair("remove", &b.url).finish();
        let title = if b.title.is_empty() { &b.url } else { &b.title };
        out.push_str(&format!(
            "<div class=e><a class=x href=\"{0}\"><div class=t>{1}</div><div class=u>{0}</div></a><a class='a d' href=\"about:bookmarks?{2}\">Remove</a></div>",
            html_escape(&b.url),
            html_escape(title),
            html_escape(&remove)
        ));
    }
    out + "</body></html>"
}
