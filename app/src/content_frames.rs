// SPDX-License-Identifier: AGPL-3.0-or-later
//! Frames in a page: `<iframe>` documents, each in a content thread of its
//! own. This side starts and stops them, puts their display lists into the
//! page's, and passes input in and requests out.

use super::*;
use crate::frames::{self, Msg, Place, Sandbox, WinId};
use raccoon_engine::scroll::ScrollRegion;
use raccoon_engine::{paint, DisplayItem, Rect};

/// Most frames one document may have.
const MAX_FRAMES: usize = 48;
/// Most workers one document may run.
const MAX_WORKERS: usize = 24;
/// Frames hold back the page's `load` event for this long at most.
pub(super) const LOAD_WAIT: Duration = Duration::from_secs(10);
/// Scroll containers inside frames, as the browser names them.
const VIRTUAL: u32 = 0xf000_0000;
/// The `<select>` of a frame, as the browser names it.
const FRAME_POPUP: i64 = i64::MAX >> 12;

pub(super) struct Frame {
    pub window: WinId,
    pub handle: ContentHandle,
    nav: u64,
    /// The `src` or `srcdoc` it was loaded for.
    key: String,
    list: Option<Arc<DisplayList>>,
    height: f32,
    size: (f32, f32),
    scroll_y: f32,
    scrollers: Vec<ScrollRegion>,
    pub loaded: bool,
}

pub(super) struct FrameHost {
    pub frames: HashMap<NodeId, Frame>,
    pub workers: HashMap<WinId, ContentHandle>,
    /// The document may have gained, lost or changed frames.
    pub dirty: bool,
    /// The document has had an `<iframe>` at all.
    pub any: bool,
    /// A `loading=lazy` frame waits to come near the viewport.
    lazy: bool,
    pub settings: Settings,
    pub place: Place,
    pub frozen: Arc<AtomicBool>,
    /// This thread is to end.
    pub stop: Arc<AtomicBool>,
    /// What `VIRTUAL + i` means: a frame and a node in it (-1: its page).
    regions: Vec<(NodeId, i64)>,
}

impl FrameHost {
    pub fn new(settings: Settings, place: Place, frozen: Arc<AtomicBool>, any: bool, stop: Arc<AtomicBool>) -> FrameHost {
        FrameHost { frames: HashMap::new(), workers: HashMap::new(), dirty: any, any, lazy: false, settings, place, frozen, stop, regions: Vec::new() }
    }

    pub fn busy(&self) -> bool {
        self.frames.values().any(|f| !f.loaded)
    }

    fn by_window(&mut self, w: WinId) -> Option<(NodeId, &mut Frame)> {
        self.frames.iter_mut().find(|(_, f)| f.window == w).map(|(n, f)| (*n, f))
    }

    pub fn broadcast(&self, c: impl Fn() -> Cmd) {
        for h in self.frames.values().map(|f| &f.handle).chain(self.workers.values()) {
            h.send(c());
        }
    }
}

enum Source {
    Url(Url),
    Html(String),
}

impl Doc {
    /// List `f` among what the page uses.
    pub(super) fn used(&self, f: Feature) {
        self.frames.place.report.note(f, Use::Used);
    }

    /// Whether the page around lends this frame `f`: `<iframe allow>`.
    fn lent(&self, f: Feature) -> bool {
        let place = &self.frames.place;
        let name = match f {
            Feature::WebXr => "xr-spatial-tracking",
            Feature::Camera | Feature::Microphone | Feature::Location | Feature::Clipboard => f.key(),
            // Not for frames of other sites at all.
            Feature::Notifications => "",
            _ => return true,
        };
        let around = raccoon_net::embedding();
        let own = self.page.url.origin();
        around.iter().all(|a| a.origin() == own)
            || (!name.is_empty() && place.allow.split(';').any(|p| p.split_ascii_whitespace().next().is_some_and(|w| w.eq_ignore_ascii_case(name)) && !p.contains("'none'")))
    }

    /// The origin messages and storage go by; "null" for a sandboxed frame.
    pub(super) fn origin(&self) -> String {
        if self.opaque() { "null".into() } else { self.page.url.origin().ascii_serialization() }
    }

    /// A sandboxed frame without its real origin.
    pub(super) fn opaque(&self) -> bool {
        !self.frames.place.sandbox.same_origin
    }

    /// The page's address as other servers may see it in requests.
    pub(super) fn request_referrer(&self) -> Url {
        let url = &self.page.url;
        if self.opaque() {
            Url::parse("data:,").unwrap()
        } else if url.scheme() == "blob" {
            // A worker made from a blob acts for the page that made it.
            Url::parse(&url.origin().ascii_serialization()).unwrap_or_else(|_| url.clone())
        } else {
            url.clone()
        }
    }

    /// What `<iframe>` `n` shows; None for an empty one (about:blank), whose
    /// window js/prelude.js makes.
    fn frame_source(&self, n: NodeId) -> Option<(String, Source)> {
        let e = self.page.doc.element(n)?;
        if let Some(html) = e.attr("srcdoc") {
            return Some((format!("doc:{html}"), Source::Html(html.to_owned())));
        }
        let src = e.attr("src")?.trim();
        if src.is_empty() {
            return None;
        }
        let url = self.page.base.join(src).ok()?;
        let ok = match url.scheme() {
            "http" | "https" | "data" | "blob" => true,
            "file" => self.page.url.scheme() == "file",
            _ => false,
        };
        ok.then(|| (format!("src:{url}"), Source::Url(url)))
    }

    fn iframes(&self) -> Vec<NodeId> {
        let doc = &self.page.doc;
        let mut out = Vec::new();
        let mut stack = vec![NodeId::ROOT];
        while let Some(n) = stack.pop() {
            if doc.tag_name(n) == Some("iframe") {
                out.push(n);
                continue;
            }
            stack.extend(doc.node(n).children.iter().rev().copied());
            stack.extend(doc.shadow_root(n));
        }
        out
    }

    /// Start, stop and navigate frames as the document says.
    pub(super) fn sync_frames(&mut self) {
        if !std::mem::take(&mut self.frames.dirty) || !self.frames.any {
            return;
        }
        let nodes = self.iframes();
        self.frames.frames.retain(|n, _| nodes.contains(n));
        self.frames.lazy = false;
        for n in nodes {
            let Some((key, source)) = self.frame_source(n) else {
                self.frames.frames.remove(&n);
                continue;
            };
            let (name, lazy, sandbox, allow) = {
                let e = self.page.doc.element(n).unwrap();
                let own = |a: &str| e.attr(a).unwrap_or("").to_owned();
                (own("name"), own("loading").eq_ignore_ascii_case("lazy"), Sandbox::parse(e.attr("sandbox")), own("allow"))
            };
            if let Some(f) = self.frames.frames.get_mut(&n) {
                frames::set_name(f.window, &name);
                if f.key == key {
                    continue;
                }
                f.key = key;
            } else {
                if self.frames.frames.len() >= MAX_FRAMES || frames::depth(self.frames.place.window) + 1 >= frames::MAX_DEPTH {
                    continue;
                }
                if lazy {
                    let far = self.page.needs_layout()
                        || self.page.root_box().is_none()
                        || self.page.element_rect_page(n, self.scroll_y).map_or(true, |r| r.y > self.scroll_y + 2.5 * self.viewport.1);
                    if far {
                        self.frames.lazy = true;
                        continue;
                    }
                }
                let window = frames::new_id();
                let place = Place { window, parent: Some(self.frames.place.window), name, sandbox: sandbox.within(self.frames.place.sandbox), allow, worker: false, report: self.frames.place.report.clone() };
                let tx = self.inbox.clone();
                let sink: UpdateSink = Arc::new(move |_, update| {
                    // The rest is of use only to the browser around a tab.
                    if !matches!(update, Update::Stats(_) | Update::Title(_) | Update::DevReset | Update::DevConsole(_) | Update::DevNet(_) | Update::DevDom { .. } | Update::DevReveal { .. }) {
                        let _ = tx.send(Cmd::Frame { window, update });
                    }
                });
                let handle = ContentHandle::spawn_at(place, window, self.loader.clone(), self.frames.settings.clone(), sink, self.visible, self.frames.frozen.clone());
                self.frames.frames.insert(n, Frame { window, handle, nav: 0, key, list: None, height: 0.0, size: (-1.0, -1.0), scroll_y: 0.0, scrollers: Vec::new(), loaded: false });
                self.size_frame(n);
            }
            let referrer = (!self.opaque()).then(|| self.page.url.clone());
            match source {
                Source::Url(url) if self.frame_blocked(n, &url) => {
                    // An empty document from there, so that the page finds
                    // what it expects of another site.
                    let Some(f) = self.frames.frames.get_mut(&n) else { continue };
                    f.nav += 1;
                    f.loaded = false;
                    f.scroll_y = 0.0;
                    f.handle.send(Cmd::LoadHtml { nav: f.nav, url, html: "<!DOCTYPE html><html><head></head><body></body></html>".into() });
                }
                Source::Url(url) => self.go_frame(n, url, referrer, None),
                Source::Html(html) => {
                    let url = self.page.url.clone();
                    let Some(f) = self.frames.frames.get_mut(&n) else { continue };
                    f.nav += 1;
                    f.loaded = false;
                    f.scroll_y = 0.0;
                    f.handle.send(Cmd::LoadHtml { nav: f.nav, url, html });
                }
            }
        }
    }

    pub(super) fn go_frame(&mut self, n: NodeId, url: Url, referrer: Option<Url>, post: Option<FormBody>) {
        if !matches!(url.scheme(), "http" | "https" | "data" | "blob" | "file") || (url.scheme() == "file" && self.page.url.scheme() != "file") {
            return;
        }
        let Some(f) = self.frames.frames.get_mut(&n) else { return };
        f.nav += 1;
        f.loaded = false;
        f.scroll_y = 0.0;
        f.handle.send(Cmd::Navigate { nav: f.nav, url, referrer, post });
    }

    /// The content box of an `<iframe>`, in viewport coordinates.
    pub(super) fn frame_box(&mut self, n: NodeId) -> Option<Rect> {
        let sy = self.scroll_y;
        let r = self.page.element_rect_page(n, sy)?;
        let st = self.page.computed_style(n)?;
        let [bt, br, bb, bl] = st.border_width;
        let [pt, pr, pb, pl] = [0, 1, 2, 3].map(|i| st.padding[i].px);
        Some(Rect::new(r.x + bl + pl, r.y - sy + bt + pt, (r.w - bl - br - pl - pr).max(0.0), (r.h - bt - bb - pt - pb).max(0.0)))
    }

    fn size_frame(&mut self, n: NodeId) {
        if self.page.root_box().is_none() || self.page.needs_layout() {
            return;
        }
        let (w, h) = self.frame_box(n).map_or((0.0, 0.0), |r| (r.w, r.h));
        if let Some(f) = self.frames.frames.get_mut(&n).filter(|f| f.size != (w, h)) {
            f.size = (w, h);
            f.handle.send(Cmd::Viewport { w, h });
        }
    }

    /// After layout: tell frames their sizes, and put their contents into
    /// the page's display list.
    pub(super) fn compose(&mut self, list: DisplayList) -> DisplayList {
        if self.frames.lazy {
            self.frames.dirty = true;
            self.sync_frames();
        }
        if self.frames.frames.is_empty() {
            return list;
        }
        for n in self.frames.frames.keys().copied().collect::<Vec<_>>() {
            self.size_frame(n);
        }
        let mut items = Vec::with_capacity(list.items.len());
        for it in list.items {
            match it {
                DisplayItem::Frame { rect, node } => {
                    if let Some((f, l)) = self.frames.frames.get(&NodeId(node)).and_then(|f| Some((f, f.list.as_ref()?))) {
                        paint::embed(&mut items, rect, l, f.scroll_y);
                    }
                }
                it => items.push(it),
            }
        }
        DisplayList { items, ..list }
    }

    /// Scroll containers in frames, for the mouse wheel.
    pub(super) fn frame_regions(&mut self, out: &mut Vec<ScrollRegion>) {
        self.frames.regions.clear();
        let mut nodes: Vec<NodeId> = self.frames.frames.keys().copied().collect();
        nodes.sort();
        for n in nodes {
            let Some(b) = self.frame_box(n) else { continue };
            let port = Rect::new(b.x, b.y + self.scroll_y, b.w, b.h);
            let f = &self.frames.frames[&n];
            let max = (f.height - b.h).max(0.0);
            if max > 1.0 {
                out.push(ScrollRegion { node: NodeId(VIRTUAL + self.frames.regions.len() as u32), rect: port, fixed: false, user: true, x: 0.0, y: f.scroll_y, max_x: 0.0, max_y: max });
                self.frames.regions.push((n, -1));
            }
            for r in &f.scrollers {
                let dy = if r.fixed { 0.0 } else { f.scroll_y };
                let (x0, y0) = ((r.rect.x + port.x).max(port.x), (r.rect.y + port.y - dy).max(port.y));
                let (x1, y1) = ((r.rect.right() + port.x).min(port.right()), (r.rect.bottom() + port.y - dy).min(port.bottom()));
                if x1 > x0 && y1 > y0 {
                    out.push(ScrollRegion { node: NodeId(VIRTUAL + self.frames.regions.len() as u32), rect: Rect::new(x0, y0, x1 - x0, y1 - y0), fixed: false, ..*r });
                    self.frames.regions.push((n, r.node.0 as i64));
                }
            }
        }
    }
}

impl Content {
    /// The frame at a point of the viewport, and the point in it.
    fn frame_at(&self, x: f32, y: f32) -> Option<(NodeId, f32, f32)> {
        let doc = self.doc.as_ref()?;
        let mut d = doc.borrow_mut();
        if d.frames.frames.is_empty() || d.page.root_box().is_none() {
            return None;
        }
        let n = element_at(&d, x, y).filter(|n| d.frames.frames.contains_key(n))?;
        let b = d.frame_box(n)?;
        b.contains(x, y).then_some((n, x - b.x, y - b.y))
    }

    fn local(&self, n: NodeId, x: f32, y: f32) -> Option<(f32, f32)> {
        let b = self.doc.as_ref()?.borrow_mut().frame_box(n)?;
        Some((x - b.x, y - b.y))
    }

    fn to_frame(&self, n: NodeId, c: Cmd) -> bool {
        let Some(doc) = &self.doc else { return false };
        let d = doc.borrow();
        d.frames.frames.get(&n).map(|f| f.handle.send(c)).is_some()
    }

    /// Input that belongs to a frame goes there. Returns what is left for
    /// the page itself.
    pub(super) fn route_input(&mut self, c: Cmd) -> Option<Cmd> {
        match c {
            Cmd::PointerMove { x, y } => {
                let over = match self.frame_press {
                    Some(n) => self.local(n, x, y).map(|(x, y)| (n, x, y)),
                    None if self.drag.is_some() => None,
                    None => self.frame_at(x, y),
                };
                let old = std::mem::replace(&mut self.frame_hover, over.map(|o| o.0));
                if let Some(o) = old.filter(|o| Some(*o) != self.frame_hover) {
                    self.to_frame(o, Cmd::PointerLeave);
                }
                if let Some((n, lx, ly)) = over {
                    self.to_frame(n, Cmd::PointerMove { x: lx, y: ly });
                    if self.frame_press.is_some() {
                        return None;
                    }
                }
                Some(c)
            }
            Cmd::PointerLeave => {
                if let Some(n) = self.frame_hover.take() {
                    self.to_frame(n, Cmd::PointerLeave);
                }
                Some(c)
            }
            Cmd::MouseDown { x, y, button, mods } => {
                let Some((n, lx, ly)) = self.frame_at(x, y) else {
                    self.leave_frame();
                    return Some(c);
                };
                self.leave_frame_unless(n);
                self.frame_press = Some(n);
                self.frame_focus = Some(n);
                self.set_page_focus(Some(n));
                self.to_frame(n, Cmd::MouseDown { x: lx, y: ly, button, mods });
                None
            }
            Cmd::Click { x, y, button, mods } => match self.frame_press.take() {
                Some(n) => {
                    if let Some((lx, ly)) = self.local(n, x, y) {
                        self.to_frame(n, Cmd::Click { x: lx, y: ly, button, mods });
                    }
                    None
                }
                None => Some(c),
            },
            Cmd::ContextMenu { x, y } => match self.frame_at(x, y) {
                Some((n, x, y)) => {
                    self.leave_frame_unless(n);
                    self.frame_focus = Some(n);
                    self.to_frame(n, Cmd::ContextMenu { x, y });
                    None
                }
                None => Some(c),
            },
            Cmd::Key { .. } | Cmd::Edit(_) => match self.frame_focus {
                Some(n) if self.doc.as_ref().is_some_and(|d| d.borrow().frames.frames.contains_key(&n)) => {
                    self.to_frame(n, c);
                    None
                }
                _ => Some(c),
            },
            Cmd::SelectChoose { node: FRAME_POPUP, option, toggle } => {
                if let Some((n, node)) = self.frame_popup.take() {
                    self.to_frame(n, Cmd::SelectChoose { node, option, toggle });
                }
                None
            }
            Cmd::ScrollBox { node, dx, dy } if node >= VIRTUAL as i64 => {
                if let Some(doc) = self.doc.clone() {
                    let mut d = doc.borrow_mut();
                    let Some(&(n, inner)) = d.frames.regions.get((node - VIRTUAL as i64) as usize) else { return None };
                    let Some(f) = d.frames.frames.get_mut(&n) else { return None };
                    if inner >= 0 {
                        f.handle.send(Cmd::ScrollBox { node: inner, dx, dy });
                    } else {
                        let y = (f.scroll_y + dy).clamp(0.0, (f.height - f.size.1).max(0.0));
                        if y != f.scroll_y {
                            f.scroll_y = y;
                            f.handle.send(Cmd::Scroll(y));
                            self.need_frame = true;
                        }
                    }
                }
                None
            }
            c => Some(c),
        }
    }

    fn leave_frame_unless(&mut self, n: NodeId) {
        if self.frame_focus.is_some_and(|f| f != n) {
            self.leave_frame();
        }
    }

    /// Keyboard focus leaves the frame that has it.
    fn leave_frame(&mut self) {
        if let Some(n) = self.frame_focus.take() {
            self.to_frame(n, Cmd::Unfocus);
            self.send(Update::Editing(self.editing));
        }
    }

    /// Something happened in a frame.
    pub(super) fn on_frame(&mut self, window: WinId, update: Update) {
        let Some(doc) = self.doc.clone() else { return };
        let mut d = doc.borrow_mut();
        let popups = d.frames.place.sandbox.popups;
        let Some((n, f)) = d.frames.by_window(window) else { return };
        match update {
            Update::Frame { nav, list, height } if nav == f.nav => {
                f.list = Some(list);
                f.height = height;
                let y = f.scroll_y.min((height - f.size.1).max(0.0));
                if y != f.scroll_y {
                    f.scroll_y = y;
                    f.handle.send(Cmd::Scroll(y));
                }
                self.need_frame = true;
            }
            // Pictures are drawn by the window, whoever loaded them.
            Update::MediaFrame { nav, key, image } if nav == f.nav => self.send(Update::MediaFrame { nav: self.nav, key, image }),
            Update::Loading(false) if !f.loaded => {
                f.loaded = true;
                if let Some(s) = &self.found {
                    f.handle.send(Cmd::FindAt { query: Some(s.query.clone()), at: None });
                }
                self.tasks.push_back(Task::Event { target: n.0 as i64, kind: "load".into(), init: "{}".into() });
            }
            Update::ScrollTo(y) => {
                f.scroll_y = y.clamp(0.0, (f.height - f.size.1).max(0.0));
                self.need_frame = true;
            }
            Update::Scrollers(r) => {
                f.scrollers = r;
                self.need_frame = true;
            }
            Update::Navigate { url, new_tab: false, referrer, post, .. } => d.go_frame(n, url, referrer, post),
            u @ Update::Navigate { .. } if popups => self.send(u),
            Update::SelectPopup { node, rect, items, selected, font_size } => {
                self.frame_popup = Some((n, node));
                if let Some(b) = d.frame_box(n) {
                    self.send(Update::SelectPopup { node: FRAME_POPUP, rect: [rect[0] + b.x, rect[1] + b.y, rect[2], rect[3]], items, selected, font_size });
                }
            }
            Update::ContextMenu { x, y, info } => {
                if let Some(b) = d.frame_box(n) {
                    let info = crate::content::ContextInfo { node: Some(n.0 as i64), ..info };
                    self.send(Update::ContextMenu { x: x + b.x, y: y + b.y, info });
                }
            }
            u @ Update::Editing(_) if self.frame_focus == Some(n) => self.send(u),
            Update::Fullscreen(on) => {
                d.page.set_fullscreen(on.then_some(n));
                self.need_frame = true;
                self.send(Update::Fullscreen(on));
            }
            Update::ReadClipboard => {
                self.frame_clipboard = Some(window);
                self.send(Update::ReadClipboard);
            }
            Update::Found { total, y, .. } => {
                drop(d);
                self.frame_found(n, total, y);
            }
            u @ (Update::Print { .. } | Update::Hover { .. } | Update::Copy(_) | Update::FormSubmitted { .. } | Update::Playing(_) | Update::PickFiles { .. } | Update::Notice(_)) => self.send(u),
            _ => {}
        }
    }

    /// Follow a link or submit a form into another window (`target`).
    /// False if it is for this one.
    pub(super) fn go_target(&mut self, target: &str, url: &Url, referrer: &Option<Url>, post: &Option<FormBody>) -> bool {
        let place = &self.place;
        let top_navigation = self.doc.as_ref().map_or(place.sandbox.top_navigation, |d| d.borrow().frames.place.sandbox.top_navigation);
        let to = match target.to_ascii_lowercase().as_str() {
            "" | "_self" | "_blank" => return false,
            "_top" => frames::top(place.window),
            "_parent" => place.parent.unwrap_or(place.window),
            // A frame of this page or of a page around it.
            _ => {
                let mut at = Some(place.window);
                loop {
                    let Some(w) = at else { return false };
                    if let Some((_, c)) = frames::children(w).into_iter().find(|(n, _)| n == target) {
                        break c;
                    }
                    at = frames::parent(w);
                }
            }
        };
        if to == place.window {
            return false;
        }
        if top_navigation || frames::parent(to).is_some() {
            frames::send(to, Cmd::Go { url: url.clone(), referrer: referrer.clone(), post: post.clone(), replace: false });
        }
        true
    }
}

/// Fetch a script while the calling script waits.
fn fetch_script(url: Url, referrer: Url, mode: raccoon_net::Mode) -> Result<raccoon_net::Response, String> {
    use raccoon_net::{Credentials, Dest};
    let what = url.to_string();
    let req = raccoon_net::Request { url, method: "GET".into(), headers: Vec::new(), body: None, dest: Dest::Script, referrer: Some(referrer), mode, credentials: Credentials::Include };
    let mut r = raccoon_net::request(&req)?;
    if r.status >= 400 {
        return Err(format!("{what}: HTTP {}", r.status));
    }
    r.body = raccoon_net::decode_text(&r.body, "text/javascript;charset=utf-8").into_bytes();
    Ok(r)
}

impl Content {
    /// Become a Worker: an empty document that is never shown, its script
    /// runtime with a worker's globals, and the script in it.
    pub(super) fn work(&mut self, url: Url, module: bool, code: Option<String>, referrer: Url) {
        raccoon_net::set_embedding(frames::ancestors(self.place.window));
        // Under the policies of the page that wants it.
        let outer = self.place.parent.and_then(frames::csp);
        csp::enter(outer.clone().map(|csp| csp::Pass { csp, el: Default::default(), kind: Some(csp::Kind::Worker) }));
        let got = match code {
            Some(_) if outer.is_some_and(|c| !c.allows_url(csp::Kind::Worker, &url, &url, &Default::default())) => Err("blocked by the page's Content-Security-Policy (worker-src)".into()),
            Some(code) => Ok(raccoon_net::Response { url: url.clone(), body: code.into_bytes(), ..Default::default() }),
            None => fetch_script(url.clone(), referrer.clone(), raccoon_net::Mode::Cors).and_then(|r| {
                if r.url.origin() == referrer.origin() || r.url.scheme() == "data" { Ok(r) } else { Err(format!("{} is of another origin", r.url)) }
            }),
        };
        let r = match got {
            Ok(g) => g,
            Err(e) => {
                frames::send(self.place.parent.unwrap_or(0), Cmd::WorkerEnd { window: self.place.window, error: Some(e) });
                return;
            }
        };
        self.nav = 1;
        let (url, code) = (r.url, String::from_utf8_lossy(&r.body).into_owned());
        let resp = raccoon_net::Response { url: url.clone(), status: 200, content_type: "text/html;charset=utf-8".into(), headers: r.headers, ..Default::default() };
        self.commit(url.clone(), Ok(resp));
        self.styles_ready = true;
        self.call_js(|ctx| hook(&ctx, "hookWorkerScope")?.call::<_, ()>(()));
        self.call_js(move |ctx| {
            if module {
                let (_, promise) = declare_module(ctx, url.as_str(), code)?.eval()?;
                match promise.finish::<Value>() {
                    Ok(_) | Err(rquickjs::Error::WouldBlock) => Ok(()),
                    Err(e) => Err(e),
                }
            } else {
                eval_classic(ctx, code, url.as_str()).map(|_| ())
            }
        });
    }
}

/// Numbers of windows and ports go to scripts as doubles.
fn id(v: f64) -> u64 {
    v as u64
}

fn message(json: String, buffers: Vec<rquickjs::TypedArray<'_, u8>>, ports: Vec<f64>) -> Msg {
    // SAFETY: no JavaScript runs while the bytes are copied.
    let buffers = buffers.iter().map(|b| unsafe { b.as_bytes() }.unwrap_or_default().to_vec()).collect();
    Msg { json, buffers, ports: ports.into_iter().map(id).collect() }
}

/// What js/prelude.js needs to reach other windows.
pub(super) fn install<'js>(ctx: &Ctx<'js>, h: &Object<'js>, doc: &Rc<RefCell<Doc>>) -> rquickjs::Result<()> {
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
    // [this window, its parent (0: none), the top one]
    def!("winSelf", |d| -> Vec<f64> {
        let w = d.frames.place.window;
        vec![w as f64, d.frames.place.parent.unwrap_or(0) as f64, frames::top(w) as f64]
    });
    def!("winOrigin", |d| -> String { d.origin() });
    def!("winName", |d| -> String { d.frames.place.name.clone() });
    def!("winOpen", |_d, w: f64| -> bool { frames::exists(id(w)) });
    def!("winParent", |_d, w: f64| -> f64 { frames::parent(id(w)).unwrap_or(0) as f64 });
    // Name and window of each child, one after the other.
    def!("winChildren", |_d, w: f64| -> Vec<String> { frames::children(id(w)).into_iter().flat_map(|(n, c)| [n, c.to_string()]).collect() });
    def!("winPost", |d, w: f64, target: String, json: String, buffers: Vec<rquickjs::TypedArray<'js, u8>>, ports: Vec<f64>| -> () {
        let c = Cmd::Message { from: d.frames.place.window, origin: d.origin(), target, msg: message(json, buffers, ports) };
        frames::send(id(w), c);
    });
    // Another window's `location = ...`. A frame may move the page it is in
    // only if the user just did something in it.
    def!("winGo", |d, w: f64, url: String, replace: bool| -> () {
        let Ok(url) = d.page.base.join(&url) else { return };
        let mine = frames::children(d.frames.place.window).iter().any(|(_, c)| *c == id(w));
        let acted = d.last_input.is_some_and(|t| t.elapsed() < Duration::from_secs(5));
        if mine || (acted && d.frames.place.sandbox.top_navigation) {
            let referrer = (!d.opaque()).then(|| d.page.url.clone());
            frames::send(id(w), Cmd::Go { url, referrer, post: None, replace });
        }
    });
    // The window of an <iframe> (0: none of its own), started if need be.
    def!("frameWin", |d, node: i64| -> f64 {
        d.sync_frames();
        d.valid(node).and_then(|n| d.frames.frames.get(&n)).map_or(0, |f| f.window) as f64
    });
    // "granted", "denied" or "prompt".
    def!("permission", |d, f: String| -> String {
        let may = Feature::from_key(&f).filter(|f| d.lent(*f)).map_or(Some(false), |f| d.frames.place.report.allowed(f));
        may.map_or("prompt", |y| if y { "granted" } else { "denied" }).into()
    });
    // Ask for features; hookPermit gets the answer.
    def!("permit", |d, ask: u32, fs: Vec<String>| -> () {
        let fs: Vec<Feature> = fs.iter().filter_map(|f| Feature::from_key(f)).collect();
        let (nav, tx) = (d.nav, d.inbox.clone());
        let then = move |yes| {
            let _ = tx.send(Cmd::Permit { nav, id: ask, yes });
        };
        if fs.iter().all(|f| d.lent(*f)) {
            d.frames.place.report.ask(&fs, Box::new(then));
        } else {
            fs.iter().for_each(|f| d.frames.place.report.note(*f, Use::Refused));
            then(false);
        }
    });
    def!("used", |d, f: String| -> () {
        if let Some(f) = Feature::from_key(&f) {
            d.used(f);
        }
    });
    {
        // The same, for calls that have to answer at once: the script waits
        // for the user. Frames do not get to hold up the page around them.
        let dd = doc.clone();
        h.set("permitNow", Function::new(ctx.clone(), move |f: String| -> bool {
            let Some(f) = Feature::from_key(&f) else { return false };
            let (report, stop, inner) = {
                let d = dd.borrow();
                (d.frames.place.report.clone(), d.frames.stop.clone(), d.frames.place.parent.is_some())
            };
            if inner && report.allowed(f).is_none() {
                report.note(f, Use::Refused);
                return false;
            }
            let t = Instant::now();
            let yes = report.ask_now(f, &stop);
            WAITED.with(|w| w.set(w.get() + t.elapsed()));
            yes
        })?)?;
    }
    def!("clipWrite", |d, t: String| -> bool {
        let acted = d.last_input.is_some_and(|t| t.elapsed() < Duration::from_secs(5));
        if acted {
            d.out.push(Update::Copy(t));
        }
        acted
    });
    def!("clipRead", |d| -> () { d.out.push(Update::ReadClipboard) });
    def!("notify", |d, title: String, body: String| -> () {
        let cut = |s: String| s.chars().filter(|c| !c.is_control()).take(200).collect::<String>();
        if d.frames.place.report.allowed(Feature::Notifications) == Some(true) {
            d.out.push(Update::Notify { title: cut(title), body: cut(body) });
        }
    });
    // [latitude, longitude, accuracy in metres], if the user set a place.
    def!("place", |d| -> Vec<f64> {
        match d.frames.place.report.allowed(Feature::Location) {
            Some(true) => d.frames.settings.place().map_or(Vec::new(), |(a, b)| vec![a, b, 1000.0]),
            _ => Vec::new(),
        }
    });
    // new Worker: its window, 0 if it may not start.
    def!("workerNew", |d, url: String, module: bool, name: String, code: Option<String>| -> f64 {
        let Ok(url) = d.page.base.join(&url) else { return -1.0 };
        let referrer = d.request_referrer();
        if code.is_none() && url.scheme() != "data" && url.origin() != referrer.origin() {
            return -2.0;
        }
        if d.frames.workers.len() >= MAX_WORKERS || frames::depth(d.frames.place.window) + 1 >= frames::MAX_DEPTH {
            return 0.0;
        }
        let window = frames::new_id();
        let place = Place { window, parent: Some(d.frames.place.window), name, worker: true, ..d.frames.place.clone() };
        let handle = ContentHandle::spawn_at(place, window, d.loader.clone(), d.frames.settings.clone(), Arc::new(|_, _| {}), d.visible, d.frames.frozen.clone());
        handle.send(Cmd::Work { url, module, code, referrer });
        d.frames.workers.insert(window, handle);
        d.used(Feature::Workers);
        window as f64
    });
    def!("workerEnd", |d, w: f64| -> () { d.frames.workers.remove(&id(w)); });
    // An exception a worker did not catch.
    def!("workerFailed", |d, text: String| -> () {
        frames::send(d.frames.place.parent.unwrap_or(0), Cmd::WorkerEnd { window: d.frames.place.window, error: Some(text) });
    });
    // close() in a worker.
    def!("workerClose", |d| -> () {
        frames::send(d.frames.place.parent.unwrap_or(0), Cmd::WorkerEnd { window: d.frames.place.window, error: None });
    });
    h.set("isWorker", doc.borrow().frames.place.worker)?;
    {
        // importScripts: runs in the global scope, one after the other.
        let dd = doc.clone();
        h.set("importScript", Function::new(ctx.clone(), move |ctx: Ctx<'js>, url: String| -> rquickjs::Result<()> {
            let (url, referrer) = {
                let d = dd.borrow();
                (d.page.base.join(&url), d.request_referrer())
            };
            let fail = |e: String| rquickjs::Exception::throw_message(&ctx, &format!("importScripts: {e}"));
            let r = fetch_script(url.map_err(|e| fail(e.to_string()))?, referrer, raccoon_net::Mode::NoCors).map_err(fail)?;
            eval_classic(&ctx, String::from_utf8_lossy(&r.body).into_owned(), r.url.as_str()).map(|_| ())
        })?)?;
    }
    def!("portPair", |_d| -> Vec<f64> {
        let (a, b) = frames::port_pair();
        vec![a as f64, b as f64]
    });
    def!("portOwn", |d, p: f64, own: bool| -> () { frames::port_own(id(p), own.then(|| d.inbox.clone())) });
    def!("portPost", |_d, p: f64, json: String, buffers: Vec<rquickjs::TypedArray<'js, u8>>, ports: Vec<f64>| -> () { frames::port_post(id(p), message(json, buffers, ports)) });
    def!("portReturn", |_d, p: f64, json: String, buffers: Vec<rquickjs::TypedArray<'js, u8>>, ports: Vec<f64>| -> () { frames::port_return(id(p), message(json, buffers, ports)) });
    def!("portClose", |_d, p: f64| -> () { frames::port_close(id(p)) });
    Ok(())
}
