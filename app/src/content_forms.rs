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

    /// Search the page: `step` 0 looks for the text from where the user is,
    /// 1 and -1 go on to the next and the previous place.
    pub(super) fn find(&mut self, query: Option<String>, step: i32) {
        let Some(doc) = self.doc.clone() else { return };
        self.need_frame = true;
        let Some(q) = query.filter(|q| !q.trim().is_empty()) else {
            doc.borrow_mut().page.set_find(None);
            self.found = None;
            self.send(Update::Found { at: 0, total: 0 });
            return;
        };
        let mut d = doc.borrow_mut();
        d.ensure_layout();
        let before = self.found.take();
        let from = before.as_ref().map_or(self.scroll_y, |f| f.from);
        d.page.set_find(Some((q.clone(), usize::MAX)));
        let all = d.page.found();
        let total = all.len();
        let at = match &before {
            Some(f) if f.query == q && step != 0 && total > 0 => (f.at as i64 + step as i64).rem_euclid(total as i64) as usize,
            Some(f) if f.query == q && step == 0 => f.at.min(total.saturating_sub(1)),
            _ => all.iter().position(|r| r.y >= from).unwrap_or(0),
        };
        d.page.set_find(Some((q.clone(), at)));
        drop(d);
        self.found = Some(FindState { query: q, at, from });
        self.send(Update::Found { at, total });
        if let Some(r) = all.get(at) {
            let vh = self.viewport.1;
            // Not under a bar at the edge of the page.
            if r.y < self.scroll_y + 60.0 || r.bottom() > self.scroll_y + vh - 40.0 {
                let max = (doc.borrow().page.content_height - vh).max(0.0);
                self.scroll_y = (r.y - vh / 2.5).clamp(0.0, max);
                doc.borrow_mut().scroll_y = self.scroll_y;
                self.send(Update::ScrollTo(self.scroll_y));
            }
        }
    }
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
    query: String,
    at: usize,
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
