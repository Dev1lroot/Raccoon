// SPDX-License-Identifier: AGPL-3.0-or-later
//! Background resource loading on a small worker pool.

use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;

use raccoon_gfx::RgbaImage;
use raccoon_net::{Response, Url};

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
    Image { id: NavId, url: Url, image: Option<Arc<RgbaImage>> },
    Script { id: NavId, url: Url, text: Option<String> },
    /// A web font, already decoded to sfnt bytes.
    Font { id: NavId, url: Url, data: Option<Vec<u8>> },
    /// A fetch()/XMLHttpRequest issued by page script.
    Fetch { id: NavId, request: u32, result: Result<Response, String> },
}

enum Kind {
    Document,
    /// A form POST navigation.
    DocumentPost(raccoon_net::Request),
    Stylesheet,
    Image,
    Script,
    Font,
    Fetch(u32, raccoon_net::Request),
}

struct Job {
    id: NavId,
    url: Url,
    referrer: Option<Url>,
    kind: Kind,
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
            let _ = tx.send(Job { id, url, referrer: referrer.cloned(), kind });
        }
    }

    pub fn document(&self, id: NavId, url: Url, referrer: Option<&Url>) {
        self.send(id, url, referrer, Kind::Document);
    }
    /// Navigate by submitting a urlencoded form body.
    pub fn document_post(&self, id: NavId, url: Url, referrer: Option<&Url>, body: Vec<u8>) {
        let req = raccoon_net::Request {
            url: url.clone(),
            method: "POST".into(),
            headers: vec![("Content-Type".into(), "application/x-www-form-urlencoded".into())],
            body: Some(body),
            dest: raccoon_net::Dest::Document,
            referrer: referrer.cloned(),
        };
        self.send(id, url, referrer, Kind::DocumentPost(req));
    }
    pub fn stylesheet(&self, id: NavId, url: Url, referrer: Option<&Url>) {
        self.send(id, url, referrer, Kind::Stylesheet);
    }
    pub fn image(&self, id: NavId, url: Url, referrer: Option<&Url>) {
        self.send(id, url, referrer, Kind::Image);
    }
    pub fn script(&self, id: NavId, url: Url, referrer: Option<&Url>) {
        self.send(id, url, referrer, Kind::Script);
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
        let Job { id, url, referrer, kind } = job;
        let r = referrer.as_ref();
        let text_of = |dest| {
            fetch_as(&url, dest, r).ok().filter(|r| r.status < 400).map(|r| raccoon_net::decode_text(&r.body, &r.content_type))
        };
        match kind {
            Kind::Document => {
                let result = fetch_as(&url, Dest::Document, r);
                sink(LoadEvent::Document { id, requested: url, result });
            }
            Kind::DocumentPost(req) => {
                let result = raccoon_net::request(&req);
                sink(LoadEvent::Document { id, requested: url, result });
            }
            Kind::Stylesheet => {
                let text = text_of(Dest::Style);
                sink(LoadEvent::Stylesheet { id, url, text });
            }
            Kind::Script => {
                let text = text_of(Dest::Script);
                sink(LoadEvent::Script { id, url, text });
            }
            Kind::Image if !raccoon_gfx::quality::images() => {
                sink(LoadEvent::Image { id, url, image: None });
            }
            Kind::Image => {
                let image = fetch_as(&url, Dest::Image, r)
                    .ok()
                    .filter(|r| r.status < 400)
                    .and_then(|r| raccoon_gfx::decode_image_typed(&r.body, &r.content_type, url.as_str()))
                    .map(Arc::new);
                sink(LoadEvent::Image { id, url, image });
            }
            Kind::Font => {
                // Fonts over 8 MiB (huge CJK or emoji fonts) are skipped:
                // they would cost far more memory than they are worth.
                let data = fetch_as(&url, Dest::Font, r)
                    .ok()
                    .filter(|r| r.status < 400 && r.body.len() <= 8 << 20)
                    .and_then(|r| raccoon_engine::font::decode_web_font(&r.body))
                    .filter(|d| d.len() <= 16 << 20);
                sink(LoadEvent::Font { id, url, data });
            }
            Kind::Fetch(request, req) => {
                let result = raccoon_net::request(&req);
                sink(LoadEvent::Fetch { id, request, result });
            }
        }
    }
}
