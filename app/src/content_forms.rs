// SPDX-License-Identifier: AGPL-3.0-or-later
//! What a page and the user hand each other: files for `<input type=file>`,
//! form bodies, downloads, message boxes, and the search in the page.

use super::*;
use crate::permissions::DialogKind;
use std::path::PathBuf;

/// The body of a submitted form.
#[derive(Debug, Clone, PartialEq)]
pub struct FormBody {
    pub body: Vec<u8>,
    pub content_type: String,
}

/// What a form sends for a field.
pub(super) enum Field {
    Text(String),
    /// None: no file was chosen.
    File(Option<PathBuf>),
}

impl<T: Into<String>> From<T> for Field {
    fn from(t: T) -> Field {
        Field::Text(t.into())
    }
}

/// A script may not fill its heap with one huge file.
const MAX_FILE: u64 = 512 << 20;

fn file_name(p: &std::path::Path) -> String {
    p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}

fn file_type(p: &std::path::Path) -> &'static str {
    match raccoon_net::type_of_extension(&p.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default()) {
        t if t.is_empty() => "application/octet-stream",
        t => t.split(';').next().unwrap_or(t),
    }
}

/// Line ends as forms send them.
fn crlf(s: &str) -> String {
    s.replace("\r\n", "\n").replace('\r', "\n").replace('\n', "\r\n")
}

/// The fields as addresses and ordinary forms carry them: files by name.
pub(super) fn text_pairs(fields: &[(String, Field)]) -> Vec<(String, String)> {
    fields
        .iter()
        .map(|(k, v)| {
            let v = match v {
                Field::Text(t) => crlf(t),
                Field::File(p) => p.as_deref().map(file_name).unwrap_or_default(),
            };
            (crlf(k), v)
        })
        .collect()
}

/// `multipart/form-data`, with the contents of the files.
pub(super) fn multipart(fields: &[(String, Field)]) -> Result<FormBody, String> {
    let mut rnd = [0u8; 16];
    getrandom::getrandom(&mut rnd).map_err(|e| e.to_string())?;
    let boundary = format!("----RaccoonFormBoundary{}", rnd.iter().map(|b| format!("{b:02x}")).collect::<String>());
    let quote = |s: &str| s.replace('"', "%22").replace('\r', "%0D").replace('\n', "%0A");
    let mut body = Vec::new();
    for (name, v) in fields {
        body.extend_from_slice(format!("--{boundary}\r\nContent-Disposition: form-data; name=\"{}\"", quote(&crlf(name))).as_bytes());
        match v {
            Field::Text(t) => {
                body.extend_from_slice(b"\r\n\r\n");
                body.extend_from_slice(crlf(t).as_bytes());
            }
            Field::File(p) => {
                let (name, ty) = p.as_deref().map_or((String::new(), "application/octet-stream"), |p| (file_name(p), file_type(p)));
                body.extend_from_slice(format!("; filename=\"{}\"\r\nContent-Type: {ty}\r\n\r\n", quote(&name)).as_bytes());
                if let Some(p) = p {
                    let mut f = std::fs::File::open(p).map_err(|e| format!("{}: {e}", p.display()))?;
                    std::io::Read::read_to_end(&mut f, &mut body).map_err(|e| format!("{}: {e}", p.display()))?;
                }
            }
        }
        body.extend_from_slice(b"\r\n");
    }
    body.extend_from_slice(format!("--{boundary}--\r\n").as_bytes());
    Ok(FormBody { body, content_type: format!("multipart/form-data; boundary={boundary}") })
}

/// Save `url` because the page asks for it (a link with `download`). False:
/// follow the link instead, as for files of other sites.
pub(super) fn download(d: &Doc, url: &Url, name: &str) -> bool {
    let own = matches!(url.scheme(), "blob" | "data") || url.origin() == d.page.url.origin();
    if !own || !raccoon_net::download::enabled() {
        return false;
    }
    if !d.frames.place.sandbox.downloads {
        return true;
    }
    let req = raccoon_net::Request {
        url: url.clone(),
        method: "GET".into(),
        headers: Vec::new(),
        body: None,
        dest: raccoon_net::Dest::Document,
        referrer: Some(d.request_referrer()),
        mode: raccoon_net::Mode::NoCors,
        credentials: raccoon_net::Credentials::Include,
    };
    if let Err(e) = raccoon_net::download::start(req, Some(name.trim().to_owned()).filter(|n| !n.is_empty())) {
        eprintln!("raccoon: cannot download: {e}");
    }
    true
}

impl Doc {
    pub(super) fn attribute(&self, n: NodeId, name: &str) -> Option<String> {
        self.page.doc.element(n)?.attr(name).map(str::to_owned)
    }

    /// The `integrity` of the <link> that asks for the style sheet `u`, and
    /// what the page's policies may know of the element.
    pub(super) fn sheet_element(&self, u: &Url) -> (Option<String>, csp::Element) {
        let doc = &self.page.doc;
        let link = doc.descendants(NodeId::ROOT).into_iter().find(|&n| {
            let Some(e) = doc.element(n).filter(|e| e.name == "link") else { return false };
            e.attr("rel").is_some_and(|r| r.to_ascii_lowercase().contains("stylesheet")) && e.attr("href").and_then(|h| self.page.base.join(h.trim()).ok()).is_some_and(|h| h == *u)
        });
        let Some(n) = link else { return Default::default() };
        (self.attribute(n, "integrity").filter(|i| !i.trim().is_empty()), self.csp_element(n, true))
    }

    /// Let the user choose files for `n`, if it takes any.
    pub(super) fn pick_files(&mut self, n: NodeId) -> bool {
        let Some(e) = self.page.doc.element(n) else { return false };
        if e.name != "input" || !e.attr("type").is_some_and(|t| t.eq_ignore_ascii_case("file")) || e.attr("disabled").is_some() {
            return false;
        }
        let up = Update::PickFiles {
            window: self.frames.place.window,
            nav: self.nav,
            node: n.0 as i64,
            multiple: e.attr("multiple").is_some(),
            accept: e.attr("accept").unwrap_or("").to_owned(),
        };
        self.out.push(up);
        true
    }
}

impl Content {
    /// The user chose `paths` for the file field `node`.
    pub(super) fn files_chosen(&mut self, nav: u64, node: i64, paths: Vec<PathBuf>) {
        let Some(doc) = self.doc.clone().filter(|d| d.borrow().nav == nav) else { return };
        {
            let mut d = doc.borrow_mut();
            let Some(n) = d.valid(node) else { return };
            let multiple = d.page.doc.element(n).is_some_and(|e| e.attr("multiple").is_some());
            let paths: Vec<PathBuf> = paths.into_iter().filter(|p| p.is_file()).take(if multiple { 1000 } else { 1 }).collect();
            if paths.is_empty() {
                return;
            }
            let label = if paths.len() == 1 { file_name(&paths[0]) } else { format!("{} files selected.", paths.len()) };
            d.page.doc.chosen_files.insert(n, label);
            d.files.insert(n, paths);
            d.page.dom_changed();
        }
        self.last_layout = None;
        self.need_frame = true;
        if self.js.is_some() {
            self.tasks.push_back(Task::Event { target: node, kind: "input".into(), init: "{\"bubbles\":true,\"composed\":true}".into() });
            self.tasks.push_back(Task::Event { target: node, kind: "change".into(), init: "{\"bubbles\":true}".into() });
        }
    }

    /// The navigation `self.nav` led to a file or to nothing (204): the page
    /// that was there stays.
    pub(super) fn stay(&mut self) {
        let gone = self.nav;
        let back = self.doc.as_ref().map(|d| d.borrow().nav);
        if let (Some(nav), Some(d)) = (back, &self.doc) {
            self.nav = nav;
            self.place.report.set_url(&d.borrow().page.url);
        }
        self.loading = false;
        self.send(Update::Stayed { nav: gone, back });
        self.send(Update::Loading(false));
        self.send(Update::Report(self.place.report.clone()));
    }

    pub(super) fn print(&mut self) {
        if let Some(doc) = &self.doc {
            let u = doc.borrow_mut().on_paper();
            self.need_frame = true;
            self.last_layout = None;
            if let Some(u) = u {
                self.send(u);
            }
        }
    }

    /// Search the page and its frames: `step` 0 looks for the text from where
    /// the user is, 1 and -1 go on to the next and the previous place.
    pub(super) fn find(&mut self, query: Option<String>, step: i32) {
        if !self.find_text(query) {
            return;
        }
        let order = self.find_order();
        let Some(f) = &mut self.found else { return };
        let total: usize = order.iter().map(|s| s.2).sum();
        if total > 0 {
            let now = f.at.and_then(|at| place_of(&order, at));
            let to = match now {
                Some(k) => (k as i64 + step as i64).rem_euclid(total as i64) as usize,
                None => f.first.and_then(|i| place_of(&order, (None, i))).unwrap_or(0),
            };
            f.at = nth_place(&order, to);
        }
        self.show_found();
    }

    /// In a frame: the page around it searches, and says which match of this
    /// document and the frames in it is the current one.
    pub(super) fn find_at(&mut self, query: Option<String>, at: Option<usize>) {
        if !self.find_text(query) {
            return;
        }
        let order = self.find_order();
        if let Some(f) = &mut self.found {
            f.at = at.and_then(|k| nth_place(&order, k));
        }
        self.show_found();
    }

    /// Look for the text in this document, and have the frames do the same.
    /// False if there is nothing to look for.
    fn find_text(&mut self, query: Option<String>) -> bool {
        let Some(doc) = self.doc.clone() else { return false };
        self.need_frame = true;
        let mut d = doc.borrow_mut();
        let Some(q) = query.filter(|q| !q.trim().is_empty()) else {
            d.page.set_find(None);
            for f in d.frames.frames.values() {
                f.handle.send(Cmd::FindAt { query: None, at: None });
            }
            drop(d);
            self.found = None;
            self.send(Update::Found { at: 0, total: 0, y: None });
            return false;
        };
        d.ensure_layout();
        d.page.set_find(Some((q.clone(), usize::MAX)));
        let own = d.page.found();
        let same = self.found.as_ref().is_some_and(|f| f.query == q);
        if !same {
            for f in d.frames.frames.values() {
                f.handle.send(Cmd::FindAt { query: Some(q.clone()), at: None });
            }
            let from = self.found.as_ref().map_or(self.scroll_y, |f| f.from);
            let first = own.iter().position(|r| r.y >= from);
            self.found = Some(FindState { query: q, own, first, at: None, from, frames: HashMap::new() });
        } else if let Some(f) = &mut self.found {
            f.own = own;
        }
        true
    }

    /// The matches in the order the user goes through them: the frame (None:
    /// this document), the first match of it, and how many follow.
    fn find_order(&self) -> Vec<Segment> {
        let (Some(f), Some(doc)) = (&self.found, &self.doc) else { return Vec::new() };
        let mut d = doc.borrow_mut();
        let sy = d.scroll_y;
        // Frames come before the first match below their top edge.
        let mut frames: Vec<(usize, i64, NodeId, usize)> = Vec::new();
        for (n, count) in f.frames.iter().filter(|(n, c)| **c > 0 && d.frames.frames.contains_key(n)).map(|(n, c)| (*n, *c)).collect::<Vec<_>>() {
            let Some(b) = d.frame_box(n).filter(|b| b.w > 1.0 && b.h > 1.0) else { continue };
            let top = b.y + sy;
            frames.push((f.own.iter().position(|r| r.y >= top).unwrap_or(f.own.len()), top as i64, n, count));
        }
        frames.sort();
        let (mut out, mut done) = (Vec::new(), 0);
        for (before, _, n, count) in frames {
            if before > done {
                out.push((None, done, before - done));
                done = before;
            }
            out.push((Some(n), 0, count));
        }
        if f.own.len() > done {
            out.push((None, done, f.own.len() - done));
        }
        out
    }

    /// Mark the current match, bring it into view and report.
    fn show_found(&mut self) {
        let Some(doc) = self.doc.clone() else { return };
        let order = self.find_order();
        let Some(f) = &self.found else { return };
        let (at, q) = (f.at, f.query.clone());
        let total = order.iter().map(|s| s.2).sum();
        let own = at.filter(|a| a.0.is_none()).map(|a| a.1);
        let rect = own.and_then(|i| f.own.get(i).copied());
        let in_frame = at.and_then(|(n, i)| Some((n?, i)));
        let left = self.found_in.filter(|n| Some(*n) != in_frame.map(|a| a.0));
        self.found_in = in_frame.map(|a| a.0);
        {
            let mut d = doc.borrow_mut();
            d.page.set_find(Some((q.clone(), own.unwrap_or(usize::MAX))));
            if let Some(f) = left.and_then(|n| d.frames.frames.get(&n)) {
                f.handle.send(Cmd::FindAt { query: Some(q.clone()), at: None });
            }
            if let Some((f, i)) = in_frame.and_then(|(n, i)| Some((d.frames.frames.get(&n)?, i))) {
                // It answers where it shows the match.
                f.handle.send(Cmd::FindAt { query: Some(q), at: Some(i) });
            }
        }
        self.need_frame = true;
        let y = rect.map(|r| self.reveal(r.y, r.bottom()));
        self.send(Update::Found { at: at.and_then(|a| place_of(&order, a)).unwrap_or(0), total, y });
    }

    /// Scroll so that y to `bottom` of the page is in view; where it is in
    /// the viewport then.
    fn reveal(&mut self, y: f32, bottom: f32) -> f32 {
        let vh = self.viewport.1;
        // Not under a bar at the edge of the page.
        let edge = if vh > 200.0 { (60.0, 40.0) } else { (0.0, 0.0) };
        if let Some(doc) = self.doc.clone().filter(|_| y < self.scroll_y + edge.0 || bottom > self.scroll_y + vh - edge.1) {
            let max = (doc.borrow().page.content_height - vh).max(0.0);
            self.scroll_y = (y - vh / 2.5).clamp(0.0, max);
            doc.borrow_mut().scroll_y = self.scroll_y;
            self.send(Update::ScrollTo(self.scroll_y));
        }
        y - self.scroll_y
    }

    /// A frame has so many matches; `y` is where it shows the current one.
    pub(super) fn frame_found(&mut self, n: NodeId, count: usize, y: Option<f32>) {
        let top = self.place.parent.is_none();
        let Some(f) = &mut self.found else { return };
        let news = f.frames.insert(n, count) != Some(count);
        if let Some(y) = y.filter(|_| f.at.is_some_and(|a| a.0 == Some(n))) {
            let b = self.doc.as_ref().and_then(|d| d.borrow_mut().frame_box(n));
            if let Some(b) = b {
                let y = b.y + self.scroll_y + y.clamp(0.0, b.h);
                let y = self.reveal(y, y + 20.0);
                self.report_found(Some(y));
            }
        } else if news {
            // Nothing in the page itself: the first frame with a match.
            if top && count > 0 && self.found.as_ref().is_some_and(|f| f.at.is_none()) {
                let order = self.find_order();
                if let Some(f) = &mut self.found {
                    f.at = nth_place(&order, 0);
                }
                return self.show_found();
            }
            self.report_found(None);
        }
    }

    fn report_found(&mut self, y: Option<f32>) {
        let order = self.find_order();
        let at = self.found.as_ref().and_then(|f| f.at).and_then(|a| place_of(&order, a)).unwrap_or(0);
        self.send(Update::Found { at, total: order.iter().map(|s| s.2).sum(), y });
    }
}

type Segment = (Option<NodeId>, usize, usize);

/// Which match of all a match of a document is.
fn place_of(order: &[Segment], at: (Option<NodeId>, usize)) -> Option<usize> {
    let mut before = 0;
    for (n, first, count) in order {
        if *n == at.0 && (*first..first + count).contains(&at.1) {
            return Some(before + at.1 - first);
        }
        before += count;
    }
    None
}

fn nth_place(order: &[Segment], mut k: usize) -> Option<(Option<NodeId>, usize)> {
    for (n, first, count) in order {
        if k < *count {
            return Some((*n, first + k));
        }
        k -= count;
    }
    None
}

impl Doc {
    /// Lay the page out for paper, and forget it again.
    pub(super) fn on_paper(&mut self) -> Option<Update> {
        let (w, h) = crate::pdf::area();
        self.page.set_find(None);
        self.page.print = true;
        self.page.dom_changed();
        self.page.layout(&mut self.fonts, w, h);
        let list = self.page.display_list(&self.fonts).cloned();
        let (height, title) = (self.page.content_height, self.page.title().unwrap_or_default());
        self.page.print = false;
        self.page.dom_changed();
        let list = Arc::new(self.compose(list?));
        Some(Update::Print { list, height, title })
    }
}

/// The search in the page.
pub(super) struct FindState {
    pub(super) query: String,
    /// The matches in this document, not counting frames.
    own: Vec<raccoon_engine::layout::Rect>,
    /// The first of them from where the search began.
    first: Option<usize>,
    /// The current match: the frame it is in (None: this document) and
    /// which one there.
    at: Option<(Option<NodeId>, usize)>,
    /// How many matches each frame has.
    frames: HashMap<NodeId, usize>,
    /// Where the page was scrolled to when the search began.
    from: f32,
}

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
    {
        // alert, confirm, prompt: the script waits. None: cancelled.
        let dd = doc.clone();
        h.set("print", Function::new(ctx.clone(), move || {
            let mut d = dd.borrow_mut();
            let u = d.on_paper();
            d.out.extend(u);
        })?)?;
        let dd = doc.clone();
        h.set("dialog", Function::new(ctx.clone(), move |kind: i32, text: String, value: String| -> NullOr<String> {
            let (report, stop, refused) = {
                let d = dd.borrow();
                // Frames of other sites would speak in the page's name.
                let own = d.frames.place.parent.is_none() || crate::permissions::origin_of(&d.page.url) == d.frames.place.report.origin();
                (d.frames.place.report.clone(), d.frames.stop.clone(), !own || !d.visible && d.frames.place.parent.is_some())
            };
            if refused {
                return NullOr(None);
            }
            let kind = match kind {
                0 => DialogKind::Alert,
                1 => DialogKind::Confirm,
                _ => DialogKind::Prompt,
            };
            let t = Instant::now();
            let answer = report.dialog(kind, &text, &value, &stop);
            WAITED.with(|w| w.set(w.get() + t.elapsed()));
            NullOr(answer)
        })?)?;
    }
    def!("notice", |d, text: String| -> () {
        let text = text.chars().filter(|c| !c.is_control()).take(300).collect();
        d.out.push(Update::Notice(text));
    });
    def!("pickFiles", |d, id: i64| -> () {
        // Only right after the user did something.
        if d.last_input.is_some_and(|t| t.elapsed() < Duration::from_secs(5)) {
            if let Some(n) = d.valid(id) {
                d.pick_files(n);
            }
        }
    });
    // The chosen files: name, type, size and time of change of each.
    def!("files", |d, id: i64| -> Vec<Vec<String>> {
        let Some(n) = d.valid(id) else { return Vec::new() };
        d.files.get(&n).into_iter().flatten().map(|p| {
            let m = std::fs::metadata(p).ok();
            let time = m.as_ref().and_then(|m| m.modified().ok()).and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |t| t.as_millis());
            vec![file_name(p), if p.extension().is_some() { file_type(p).to_owned() } else { String::new() }, m.map_or(0, |m| m.len()).to_string(), time.to_string()]
        }).collect()
    });
    def!("clearFiles", |d, id: i64| -> () {
        if let Some(n) = d.valid(id) {
            if d.files.remove(&n).is_some() {
                d.page.doc.chosen_files.remove(&n);
                d.page.dom_changed();
            }
        }
    });
    {
        let dd = doc.clone();
        h.set("fileBytes", Function::new(ctx.clone(), move |ctx: Ctx<'js>, id: i64, i: usize, name: String| -> rquickjs::Result<NullOr<rquickjs::ArrayBuffer<'js>>> {
            // (the field may hold other files by now)
            let path = {
                let d = dd.borrow();
                d.valid(id).and_then(|n| d.files.get(&n)?.get(i).cloned()).filter(|p| file_name(p) == name)
            };
            let data = path.filter(|p| p.metadata().is_ok_and(|m| m.len() <= MAX_FILE)).and_then(|p| std::fs::read(p).ok());
            Ok(NullOr(data.map(|b| rquickjs::ArrayBuffer::new(ctx, b)).transpose()?))
        })?)?;
    }
    def!("download", |d, url: String, name: String| -> bool {
        let Ok(u) = d.page.base.join(&url) else { return false };
        download(&d, &u, &name)
    });
    def!("innerText", |d, id: i64| -> NullOr<String> {
        d.ensure_layout();
        NullOr(d.valid(id).and_then(|n| d.page.inner_text(n)))
    });
    // BroadcastChannel: windows of one origin in one tab's site.
    def!("channelOpen", |d, name: String| -> f64 {
        let key = d.channel_key(&name);
        frames::channel_open(key, d.frames.place.window, d.inbox.clone()) as f64
    });
    def!("channelPost", |d, id: f64, json: String, buffers: Vec<rquickjs::TypedArray<'js, u8>>| -> () {
        // SAFETY: no JavaScript runs while the native has the slices.
        let buffers = buffers.iter().map(|b| unsafe { b.as_bytes() }.unwrap_or_default().to_vec()).collect();
        frames::channel_post(id as u64, frames::Msg { json, buffers, ports: Vec::new() });
    });
    def!("channelClose", |d, id: f64| -> () { frames::channel_close(id as u64) });
    Ok(())
}

impl Doc {
    /// Channels connect pages of one origin, and those in frames only
    /// within the same site around them, like storage.
    fn channel_key(&self, name: &str) -> String {
        let place = &self.frames.place;
        let own = if place.sandbox.same_origin { crate::permissions::origin_of(&self.page.url) } else { format!("opaque {}", place.window) };
        format!("{own}\0{}\0{name}", if place.parent.is_none() { own.clone() } else { place.report.origin() })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn multipart_bodies() {
        let p = std::env::temp_dir().join(format!("raccoon \"up\" {}.txt", std::process::id()));
        std::fs::write(&p, b"\0data\n").unwrap();
        let fields = vec![("a\"b".to_owned(), Field::from("1\n2")), ("f".to_owned(), Field::File(Some(p.clone()))), ("g".to_owned(), Field::File(None))];
        let m = multipart(&fields).unwrap();
        std::fs::remove_file(&p).unwrap();
        let b = m.content_type.strip_prefix("multipart/form-data; boundary=").unwrap();
        let name = file_name(&p).replace('"', "%22");
        let want = format!(
            "--{b}\r\nContent-Disposition: form-data; name=\"a%22b\"\r\n\r\n1\r\n2\r\n\
             --{b}\r\nContent-Disposition: form-data; name=\"f\"; filename=\"{name}\"\r\nContent-Type: text/plain\r\n\r\n\0data\n\r\n\
             --{b}\r\nContent-Disposition: form-data; name=\"g\"; filename=\"\"\r\nContent-Type: application/octet-stream\r\n\r\n\r\n--{b}--\r\n"
        );
        assert_eq!(String::from_utf8(m.body).unwrap(), want);
        assert_eq!(text_pairs(&fields)[1].1, file_name(&p));
        assert!(multipart(&[("f".into(), Field::File(Some(p)))]).is_err(), "the file is gone");
    }
}
