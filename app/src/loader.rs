// SPDX-License-Identifier: AGPL-3.0-or-later
//! Background resource loading on a small worker pool.

use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;

use raccoon_gfx::RgbaImage;
use raccoon_net::csp::{self, Pass};
use raccoon_net::{Response, Url};

use crate::devtools::NetEntry;
use crate::frames;

/// Identifies the navigation a request belongs to, so stale results from a
/// page the user already left can be dropped.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct NavId {
    pub tab: u64,
    pub nav: u64,
}

pub enum LoadEvent {
    Document { id: NavId, requested: Url, result: Result<Response, String> },
    Stylesheet { id: NavId, url: Url, text: Option<String> },
    /// `shared`: any site may read its pixels.
    Image { id: NavId, url: Url, image: Option<Arc<RgbaImage>>, shared: bool },
    Script { id: NavId, url: Url, text: Option<String> },
    /// A web font, already decoded to sfnt bytes.
    Font { id: NavId, url: Url, data: Option<Vec<u8>> },
    /// A fetch()/XMLHttpRequest issued by page script.
    Fetch { id: NavId, request: u32, result: Result<Response, String> },
    /// A request finished (for the developer tools' Requests panel). Sent
    /// after the event carrying its result.
    Net { id: NavId, entry: crate::devtools::NetEntry },
}

enum Kind {
    /// A navigation, and whether scripts are on.
    Document(raccoon_net::Request, bool),
    /// The hashes listed in `integrity`.
    Stylesheet(Option<String>),
    Image,
    /// Whether it is a module; `integrity`.
    Script(bool, Option<String>),
    Font,
    Fetch(u32, raccoon_net::Request),
}

struct Job {
    id: NavId,
    url: Url,
    referrer: Option<Url>,
    kind: Kind,
    /// Keeps the page's list of servers.
    watch: raccoon_net::Watcher,
    /// The policies it is made under.
    pass: Option<Pass>,
    cache: raccoon_net::cache::Use,
}

pub type Sink = Arc<dyn Fn(LoadEvent) + Send + Sync>;

pub struct Loader {
    tx: Option<Sender<Job>>,
    workers: Vec<JoinHandle<()>>,
}

impl Loader {
    pub fn new(threads: usize, sink: Sink) -> Loader {
        let (tx, rx) = channel::<Job>();
        let rx = Arc::new(Mutex::new(rx));
        let workers = (0..threads.max(1))
            .map(|i| {
                let rx: Arc<Mutex<Receiver<Job>>> = rx.clone();
                let sink = sink.clone();
                std::thread::Builder::new()
                    .name(format!("raccoon-net-{i}"))
                    .spawn(move || worker(rx, sink))
                    .expect("spawn loader thread")
            })
            .collect();
        Loader { tx: Some(tx), workers }
    }

    fn send(&self, id: NavId, url: Url, referrer: Option<&Url>, kind: Kind) {
        if let Some(tx) = &self.tx {
            // What a frame shows is up to the page around it.
            let pass = match kind {
                Kind::Document(..) => frames::parent(id.tab).and_then(frames::csp).map(|csp| Pass { csp, el: Default::default(), kind: None }),
                _ => csp::current(),
            };
            let _ = tx.send(Job { cache: raccoon_net::cache::current(), pass, id, url, referrer: referrer.cloned(), kind, watch: raccoon_net::watcher() });
        }
    }

    pub fn document(&self, id: NavId, url: Url, referrer: Option<&Url>, scripts: bool) {
        self.navigate(id, url, referrer, None, scripts);
    }
    /// Load a document; `form`: by submitting one.
    pub fn navigate(&self, id: NavId, url: Url, referrer: Option<&Url>, form: Option<crate::content::FormBody>, scripts: bool) {
        let req = raccoon_net::Request {
            url: url.clone(),
            method: if form.is_some() { "POST" } else { "GET" }.into(),
            headers: form.iter().map(|f| ("Content-Type".into(), f.content_type.clone())).collect(),
            body: form.map(|f| f.body),
            dest: if frames::is_frame(id.tab) { raccoon_net::Dest::Frame } else { raccoon_net::Dest::Document },
            referrer: referrer.cloned(),
            mode: raccoon_net::Mode::NoCors,
            credentials: raccoon_net::Credentials::Include,
        };
        self.send(id, url, referrer, Kind::Document(req, scripts));
    }
    pub fn stylesheet(&self, id: NavId, url: Url, referrer: Option<&Url>, integrity: Option<String>) {
        self.send(id, url, referrer, Kind::Stylesheet(integrity));
    }
    pub fn image(&self, id: NavId, url: Url, referrer: Option<&Url>) {
        self.send(id, url, referrer, Kind::Image);
    }
    pub fn script(&self, id: NavId, url: Url, referrer: Option<&Url>, module: bool, integrity: Option<String>) {
        self.send(id, url, referrer, Kind::Script(module, integrity));
    }
    pub fn font(&self, id: NavId, url: Url, referrer: Option<&Url>) {
        self.send(id, url, referrer, Kind::Font);
    }
    /// A fetch()/XMLHttpRequest from page script.
    pub fn fetch(&self, id: NavId, request: u32, req: raccoon_net::Request) {
        let url = req.url.clone();
        let referrer = req.referrer.clone();
        self.send(id, url, referrer.as_ref(), Kind::Fetch(request, req));
    }
}

impl Drop for Loader {
    fn drop(&mut self) {
        // Closing the channel makes every worker's recv() fail, ending it.
        self.tx = None;
        for w in self.workers.drain(..) {
            let _ = w.join();
        }
    }
}

/// Subresource integrity: a file with other contents is not used.
fn intact(res: Result<Response, String>, listed: Option<String>) -> Result<Response, String> {
    match (res, listed) {
        (Ok(r), Some(l)) if !crate::crypto::integrity(&l, &r.body) => {
            eprintln!("raccoon: {} was changed: it does not match the page's integrity hash", r.url);
            Err("blocked: does not match the integrity hash".into())
        }
        (r, _) => r,
    }
}

/// Modules are fetched with CORS, unlike classic scripts.
pub fn module_request(url: Url, referrer: Option<Url>) -> raccoon_net::Request {
    use raccoon_net::{Credentials, Dest, Mode};
    raccoon_net::Request { url, method: "GET".into(), headers: Vec::new(), body: None, dest: Dest::Script, referrer, mode: Mode::Cors, credentials: Credentials::SameOrigin }
}

fn worker(rx: Arc<Mutex<Receiver<Job>>>, sink: Sink) {
    use raccoon_net::{fetch_as, Dest};
    loop {
        let job = {
            let Ok(guard) = rx.lock() else { return };
            match guard.recv() {
                Ok(j) => j,
                Err(_) => return,
            }
        };
        let Job { id, url, referrer, kind, watch, pass, cache } = job;
        raccoon_net::watch(watch);
        csp::enter(pass);
        raccoon_net::cache::enter(cache);
        let r = referrer.as_ref();
        // Results for a frame go straight to its thread.
        let framed = frames::is_frame(id.tab);
        raccoon_net::set_embedding(if framed { frames::ancestors(id.tab) } else { Vec::new() });
        let sink = |ev: LoadEvent| {
            if framed {
                frames::send(id.tab, crate::content::Cmd::Load(ev));
            } else {
                sink(ev);
            }
        };
        let started = std::time::Instant::now();
        // What the Requests panel shows about a finished request.
        let record = |method: &str, kind: &'static str, url: &Url, res: &Result<Response, String>| {
            let ms = started.elapsed().as_millis().min(u32::MAX as u128) as u32;
            let entry = match res {
                Ok(resp) => NetEntry { method: method.to_owned(), url: url.to_string(), kind, status: resp.status, mime: resp.mime(), size: resp.body.len(), ms, error: None },
                Err(e) => NetEntry { method: method.to_owned(), url: url.to_string(), kind, status: 0, mime: String::new(), size: 0, ms, error: Some(e.clone()) },
            };
            LoadEvent::Net { id, entry }
        };
        let text_of = |res: &Result<Response, String>| {
            res.as_ref().ok().filter(|r| r.status < 400).map(|r| raccoon_net::decode_text(&r.body, &r.content_type))
        };
        match kind {
            Kind::Document(req, scripts) => {
                let result = raccoon_net::request(&req);
                csp::enter(None);
                let net = record(&req.method, "document", &url, &result);
                let result = result.map(|r| crate::pug::render(r, scripts));
                sink(LoadEvent::Document { id, requested: url, result });
                sink(net);
            }
            Kind::Stylesheet(listed) => {
                let res = intact(fetch_as(&url, Dest::Style, r), listed);
                let net = record("GET", "stylesheet", &url, &res);
                let text = text_of(&res);
                drop(res);
                sink(LoadEvent::Stylesheet { id, url, text });
                sink(net);
            }
            Kind::Script(module, listed) => {
                let res = if module { raccoon_net::request(&module_request(url.clone(), referrer.clone())) } else { fetch_as(&url, Dest::Script, r) };
                let res = intact(res, listed);
                let net = record("GET", "script", &url, &res);
                let text = text_of(&res);
                drop(res);
                sink(LoadEvent::Script { id, url, text });
                sink(net);
            }
            Kind::Image if !raccoon_gfx::quality::images() => {
                sink(LoadEvent::Image { id, url, image: None, shared: false });
            }
            Kind::Image => {
                let res = fetch_as(&url, Dest::Image, r);
                let net = record("GET", "img", &url, &res);
                let shared = res.as_ref().map_or(false, |r| r.shared);
                let image = res
                    .ok()
                    .filter(|r| r.status < 400)
                    .and_then(|r| raccoon_gfx::decode_image_typed(&r.body, &r.content_type, url.as_str()))
                    .map(Arc::new);
                sink(LoadEvent::Image { id, url, image, shared });
                sink(net);
            }
            Kind::Font => {
                // Fonts over 8 MiB (huge CJK or emoji fonts) are skipped:
                // they would cost far more memory than they are worth.
                let res = fetch_as(&url, Dest::Font, r);
                let net = record("GET", "font", &url, &res);
                let data = res
                    .ok()
                    .filter(|r| r.status < 400 && r.body.len() <= 8 << 20)
                    .and_then(|r| raccoon_engine::font::decode_web_font(&r.body))
                    .filter(|d| d.len() <= 16 << 20);
                sink(LoadEvent::Font { id, url, data });
                sink(net);
            }
            Kind::Fetch(request, req) => {
                let result = raccoon_net::request(&req);
                let net = record(&req.method.to_ascii_uppercase(), "fetch", &url, &result);
                sink(LoadEvent::Fetch { id, request, result });
                sink(net);
            }
        }
    }
}
