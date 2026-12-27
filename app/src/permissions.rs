// SPDX-License-Identifier: AGPL-3.0-or-later
//! What pages may use of this computer, and what they do use.
//!
//! Each page (with its frames and workers) has one [`Report`]: the servers
//! it contacts, the features it uses, and how hard its scripts work. The
//! shield in the address bar shows it. Features that touch hardware or tell
//! where and who you are need a yes: [`Report::ask`] puts the question to
//! the user, whose answer holds for that site.

use std::collections::{BTreeMap, HashMap};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};

use raccoon_net::privacy::{level, Level};
use raccoon_net::{Seen, Url};

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

macro_rules! features {
    ($($name:ident $key:literal $label:literal $asks:literal $about:literal;)*) => {
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
        pub enum Feature { $($name),* }

        impl Feature {
            pub const ALL: &'static [Feature] = &[$(Feature::$name),*];

            /// As js/prelude.js and the profile name it.
            pub fn key(self) -> &'static str {
                match self { $(Feature::$name => $key),* }
            }

            pub fn label(self) -> &'static str {
                match self { $(Feature::$name => $label),* }
            }

            /// Needs permission (above Regular, or always); others are
            /// only listed when a page uses them.
            pub fn asks(self) -> bool {
                match self { $(Feature::$name => $asks),* }
            }

            /// What saying yes means.
            pub fn about(self) -> &'static str {
                match self { $(Feature::$name => $about),* }
            }
        }
    };
}

features! {
    Camera "camera" "Camera" true "The site can see you while its page is open.";
    Microphone "microphone" "Microphone" true "The site can hear you while its page is open.";
    Location "geolocation" "Location" true "The site learns the place set in Raccoon's settings.";
    Notifications "notifications" "Notifications" true "The site can show messages on your desktop.";
    Clipboard "clipboard-read" "Read the clipboard" true "The site can read what you copied, passwords included.";
    WebGl "webgl" "3D graphics (WebGL)" true "The site runs programs on your graphics card. This also helps it recognise your computer.";
    WebGpu "webgpu" "Graphics card (WebGPU)" true "The site runs programs on your graphics card, for graphics or for computing. This also helps it recognise your computer.";
    WebXr "webxr" "Virtual reality (WebXR)" true "The site can use a headset and follow how you move.";
    Processor "processor" "Heavy processor use" true "The page's scripts keep your processor busy. Games and tools may need that; so do hidden cryptocurrency miners.";
    Canvas "canvas" "Reads drawn pixels" false "";
    Cookies "cookies" "Cookies" false "";
    Storage "storage" "Site storage" false "";
    Workers "workers" "Background scripts" false "";
    Sockets "sockets" "Live connections" false "";
    Audio "audio" "Audio processing" false "";
    Fullscreen "fullscreen" "Full screen" false "";
    Devices "devices" "Hardware details" false "";
}

impl Feature {
    pub fn from_key(k: &str) -> Option<Feature> {
        Feature::ALL.iter().copied().find(|f| f.key() == k)
    }

    /// Uses the hardware's power rather than telling about its user:
    /// Regular lets sites have it.
    fn hardware(self) -> bool {
        matches!(self, Feature::WebGl | Feature::WebGpu | Feature::WebXr | Feature::Processor)
    }

    /// Only for pages nobody on the way can have tampered with.
    fn needs_secure_page(self) -> bool {
        matches!(self, Feature::Camera | Feature::Microphone | Feature::Location | Feature::Notifications | Feature::Clipboard | Feature::WebGpu | Feature::WebXr)
    }
}

// ---------------------------------------------------------------------------
// Decisions
// ---------------------------------------------------------------------------

type Decisions = HashMap<(String, Feature), bool>;

fn decisions() -> MutexGuard<'static, Decisions> {
    static D: OnceLock<Mutex<Decisions>> = OnceLock::new();
    lock(D.get_or_init(Default::default))
}

/// The user's decision about `f` for the site `origin`; None: not made.
pub fn decision(origin: &str, f: Feature) -> Option<bool> {
    decisions().get(&(origin.to_owned(), f)).copied()
}

/// Remember a decision until the browser closes; None forgets it.
pub fn decide(origin: &str, f: Feature, allow: Option<bool>) {
    let key = (origin.to_owned(), f);
    match allow {
        Some(a) => decisions().insert(key, a),
        None => decisions().remove(&key),
    };
}

/// Forget everything decided (the profile was locked or changed).
pub fn forget_all() {
    decisions().clear();
}

/// A question to the user. Dropped unanswered, it counts as a no, for once.
pub struct Ask {
    pub origin: String,
    pub features: Vec<Feature>,
    answer: Mutex<Option<bool>>,
    answered: Condvar,
    then: Mutex<Option<Box<dyn FnOnce(bool) + Send>>>,
}

impl std::fmt::Debug for Ask {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Ask({} {:?})", self.origin, self.features)
    }
}

impl Ask {
    /// The first answer counts.
    fn settle(&self, yes: bool) {
        let mut a = lock(&self.answer);
        if a.is_some() {
            return;
        }
        *a = Some(yes);
        drop(a);
        self.answered.notify_all();
        if let Some(f) = lock(&self.then).take() {
            f(yes);
        }
    }

    /// The user's answer, good for this site from now on.
    pub fn answer(&self, yes: bool) {
        for f in &self.features {
            decide(&self.origin, *f, Some(yes));
        }
        self.settle(yes);
    }

    /// No answer: refused this time, asked again the next.
    pub fn dismiss(&self) {
        self.settle(false);
    }

    fn wait(&self, stop: &AtomicBool) -> bool {
        let mut a = lock(&self.answer);
        loop {
            if let Some(yes) = *a {
                return yes;
            }
            if stop.load(Ordering::Relaxed) {
                return false;
            }
            a = self.answered.wait_timeout(a, Duration::from_millis(100)).unwrap_or_else(|e| e.into_inner()).0;
        }
    }
}

// ---------------------------------------------------------------------------
// Reports
// ---------------------------------------------------------------------------

/// For the browser window.
#[derive(Debug, Clone)]
pub enum Tell {
    /// There is something new in the report.
    Changed,
    Ask(Arc<Ask>),
    /// The page waits in alert(), confirm() or prompt().
    Dialog(Dialog),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DialogKind {
    Alert,
    Confirm,
    Prompt,
}

/// A message box a page put up. It is answered when it is dropped, at the
/// latest: no script waits for a window that is not there.
#[derive(Debug, Clone)]
pub struct Dialog {
    pub kind: DialogKind,
    pub origin: String,
    pub text: String,
    pub value: String,
    /// The page has put up others before.
    pub again: bool,
    /// None: cancelled. Dropping the sender does the same.
    pub answer: std::sync::mpsc::Sender<Option<String>>,
}

type Teller = Arc<dyn Fn(Tell) + Send + Sync>;

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Host {
    pub requests: u32,
    pub blocked: u32,
    /// Requests that were not encrypted.
    pub plain: u32,
}

/// How a feature a page went for turned out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Use {
    Used,
    Refused,
    Asking,
}

#[derive(Default)]
struct Inner {
    url: Option<Url>,
    hosts: BTreeMap<String, Host>,
    uses: BTreeMap<Feature, Use>,
    /// Questions without an answer yet.
    open: Vec<Arc<Ask>>,
}

pub struct Report {
    inner: Mutex<Inner>,
    tell: Teller,
    meter: Mutex<Meter>,
    /// Scripts run slower: too much work, and no yes to it.
    throttled: AtomicBool,
    /// How many message boxes the page has put up, and whether the user has
    /// had enough of them.
    dialogs: AtomicU32,
    pub quiet: AtomicBool,
}

impl std::fmt::Debug for Report {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Report({:?})", lock(&self.inner).url.as_ref().map(Url::as_str))
    }
}

const MAX_HOSTS: usize = 400;

impl Report {
    pub fn new(tell: Teller) -> Arc<Report> {
        Arc::new(Report { inner: Default::default(), tell, meter: Mutex::new(Meter::new()), throttled: AtomicBool::new(false), dialogs: AtomicU32::new(0), quiet: AtomicBool::new(false) })
    }

    /// The page the report is about.
    pub fn set_url(&self, url: &Url) {
        lock(&self.inner).url = Some(url.clone());
    }

    /// The site decisions are for: the one in the address bar, also for
    /// what its frames do.
    pub fn origin(&self) -> String {
        lock(&self.inner).url.as_ref().map(origin_of).unwrap_or_default()
    }

    fn secure(&self) -> bool {
        lock(&self.inner).url.as_ref().is_some_and(is_secure)
    }

    /// A request went to `url` (or did not get to).
    pub fn saw(&self, url: &Url, what: Seen) {
        let Some(host) = url.host_str() else { return };
        let mut i = lock(&self.inner);
        let new = !i.hosts.contains_key(host);
        if new && i.hosts.len() >= MAX_HOSTS {
            return;
        }
        let h = i.hosts.entry(host.to_owned()).or_default();
        match what {
            Seen::Secure => h.requests += 1,
            // Never leaves this computer.
            Seen::Plain if is_secure(url) => h.requests += 1,
            Seen::Plain => {
                h.requests += 1;
                h.plain += 1;
            }
            Seen::Blocked => h.blocked += 1,
        }
        drop(i);
        if new {
            (self.tell)(Tell::Changed);
        }
    }

    pub fn hosts(&self) -> Vec<(String, Host)> {
        lock(&self.inner).hosts.iter().map(|(k, v)| (k.clone(), *v)).collect()
    }

    pub fn uses(&self) -> Vec<(Feature, Use)> {
        lock(&self.inner).uses.iter().map(|(k, v)| (*k, *v)).collect()
    }

    pub fn note(&self, f: Feature, how: Use) {
        if lock(&self.inner).uses.insert(f, how) != Some(how) {
            (self.tell)(Tell::Changed);
        }
    }

    /// Whether the page may use `f`; None: the user has to say.
    pub fn allowed(&self, f: Feature) -> Option<bool> {
        if f.needs_secure_page() && !self.secure() {
            return Some(false);
        }
        decision(&self.origin(), f).or_else(|| (!f.asks() || (f.hardware() && level() == Level::Regular)).then_some(true))
    }

    /// Ask for all of `fs`. `then` hears the answer, on whatever thread.
    pub fn ask(&self, fs: &[Feature], then: Box<dyn FnOnce(bool) + Send>) {
        self.put(fs, Some(then));
    }

    /// The same, waiting for the answer. A set `stop` is a no.
    pub fn ask_now(&self, f: Feature, stop: &AtomicBool) -> bool {
        self.put(&[f], None).wait(stop)
    }

    fn put(&self, fs: &[Feature], then: Option<Box<dyn FnOnce(bool) + Send>>) -> Arc<Ask> {
        let origin = self.origin();
        let ask = Arc::new(Ask { origin, features: fs.to_vec(), answer: Mutex::new(None), answered: Condvar::new(), then: Mutex::new(then) });
        let known: Vec<Option<bool>> = fs.iter().map(|f| self.allowed(*f)).collect();
        if known.contains(&Some(false)) {
            fs.iter().for_each(|f| self.note(*f, Use::Refused));
            ask.settle(false);
        } else if !known.contains(&None) {
            fs.iter().for_each(|f| self.note(*f, Use::Used));
            ask.settle(true);
        } else {
            fs.iter().for_each(|f| self.note(*f, Use::Asking));
            lock(&self.inner).open.push(ask.clone());
            (self.tell)(Tell::Ask(ask.clone()));
        }
        ask
    }

    /// Put up a message box and wait for the user. None: cancelled, or
    /// nobody can see it.
    pub fn dialog(&self, kind: DialogKind, text: &str, value: &str, stop: &AtomicBool) -> Option<String> {
        if self.quiet.load(Ordering::Relaxed) {
            return None;
        }
        let (answer, answered) = std::sync::mpsc::channel();
        let again = self.dialogs.fetch_add(1, Ordering::Relaxed) > 0;
        let cut = |s: &str| s.chars().filter(|c| *c == '\n' || !c.is_control()).take(5000).collect::<String>();
        (self.tell)(Tell::Dialog(Dialog { kind, origin: self.origin(), text: cut(text), value: cut(value), again, answer }));
        loop {
            match answered.recv_timeout(Duration::from_millis(100)) {
                Ok(a) => return a,
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) if !stop.load(Ordering::Relaxed) => {}
                Err(_) => return None,
            }
        }
    }

    /// After an answer: what is listed as being asked is settled.
    pub fn settled(&self, ask: &Ask) {
        let yes = lock(&ask.answer).unwrap_or(false);
        lock(&self.inner).open.retain(|a| !std::ptr::eq(&**a, ask));
        for f in &ask.features {
            self.note(*f, if yes { Use::Used } else { Use::Refused });
        }
    }

    /// The page is gone: nobody will answer its questions.
    pub fn close(&self) {
        let open = std::mem::take(&mut lock(&self.inner).open);
        for a in open {
            a.dismiss();
        }
    }

    pub fn throttled(&self) -> bool {
        self.throttled.load(Ordering::Relaxed)
    }

    /// The user did something in the page.
    pub fn touched(&self) {
        lock(&self.meter).input = Some(Instant::now());
    }

    /// Scripts of the page worked for `d`. Returns how long they should
    /// rest now.
    pub fn worked(self: &Arc<Self>, d: Duration, worker: bool) -> Duration {
        match self.allowed(Feature::Processor) {
            Some(true) => {
                self.throttled.store(false, Ordering::Relaxed);
                return Duration::ZERO;
            }
            // Refused: a twentieth of one processor core is left.
            Some(false) if self.throttled() => return d * 19,
            _ => {}
        }
        if !lock(&self.meter).add(d, worker, Instant::now()) {
            return if self.throttled() { d * 4 } else { Duration::ZERO };
        }
        if !self.throttled.swap(true, Ordering::Relaxed) {
            self.ask(&[Feature::Processor], Box::new(|_| {}));
        }
        d * 4
    }
}

impl Drop for Report {
    fn drop(&mut self) {
        self.close();
    }
}

pub fn origin_of(u: &Url) -> String {
    match u.origin() {
        o if o.is_tuple() => o.ascii_serialization(),
        _ => u.as_str().split(['?', '#']).next().unwrap_or("").to_owned(),
    }
}

/// Nobody between here and the server can read or change the page.
pub fn is_secure(u: &Url) -> bool {
    match u.scheme() {
        "https" | "wss" | "file" | "about" => true,
        _ => matches!(u.host_str(), Some("localhost" | "127.0.0.1" | "[::1]")),
    }
}

// ---------------------------------------------------------------------------
// Work
// ---------------------------------------------------------------------------

const WINDOW: usize = 20;

/// How much the scripts of a page worked in each of the last seconds.
struct Meter {
    start: Instant,
    second: u64,
    /// (all, by workers), in milliseconds.
    done: [(f32, f32); WINDOW],
    input: Option<Instant>,
}

impl Meter {
    fn new() -> Meter {
        Meter { start: Instant::now(), second: 0, done: [(0.0, 0.0); WINDOW], input: None }
    }

    /// True if it is far too much: a core kept busy for the whole window,
    /// or nearly as much in workers, with nobody touching the page.
    fn add(&mut self, d: Duration, worker: bool, now: Instant) -> bool {
        let s = now.saturating_duration_since(self.start).as_secs();
        for k in self.second + 1..=s.min(self.second + WINDOW as u64) {
            self.done[k as usize % WINDOW] = (0.0, 0.0);
        }
        self.second = s.max(self.second);
        let ms = d.as_secs_f32() * 1000.0;
        let slot = &mut self.done[self.second as usize % WINDOW];
        slot.0 += ms;
        slot.1 += if worker { ms } else { 0.0 };
        let (all, workers) = self.done.iter().fold((0.0, 0.0), |a, x| (a.0 + x.0, a.1 + x.1));
        let full = WINDOW as f32 * 1000.0;
        let idle = self.input.is_none_or(|t| now.saturating_duration_since(t) > Duration::from_secs(8));
        idle && self.second >= 10 && (all > 0.93 * full || workers > 0.7 * full)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::channel;

    fn page(url: &str) -> (Arc<Report>, std::sync::mpsc::Receiver<Tell>) {
        let (tx, rx) = channel();
        let tx = Mutex::new(tx);
        let r = Report::new(Arc::new(move |t| {
            let _ = lock(&tx).send(t);
        }));
        r.set_url(&Url::parse(url).unwrap());
        (r, rx)
    }

    fn asked(rx: &std::sync::mpsc::Receiver<Tell>) -> Option<Arc<Ask>> {
        rx.try_iter().find_map(|t| if let Tell::Ask(a) = t { Some(a) } else { None })
    }

    #[test]
    fn a_question_is_asked_once() {
        let (r, rx) = page("https://meet.example/room?x");
        let (tx, got) = channel();
        let tx2 = tx.clone();
        r.ask(&[Feature::Camera, Feature::Microphone], Box::new(move |y| tx.send(y).unwrap()));
        assert!(got.try_recv().is_err());
        let a = asked(&rx).unwrap();
        a.answer(true);
        r.settled(&a);
        assert_eq!(got.try_recv(), Ok(true));
        assert_eq!(decision("https://meet.example", Feature::Microphone), Some(true));
        r.ask(&[Feature::Camera], Box::new(move |y| tx2.send(y).unwrap()));
        assert!(asked(&rx).is_none());
        assert_eq!(got.try_recv(), Ok(true));
        assert_eq!(r.uses(), [(Feature::Camera, Use::Used), (Feature::Microphone, Use::Used)]);
    }

    #[test]
    fn no_answer_is_no() {
        let (r, rx) = page("https://a.example/");
        let r2 = r.clone();
        let t = std::thread::spawn(move || r2.ask_now(Feature::Clipboard, &AtomicBool::new(false)));
        let end = Instant::now() + Duration::from_secs(5);
        while asked(&rx).is_none() && Instant::now() < end {
            std::thread::sleep(Duration::from_millis(5));
        }
        r.close();
        assert!(!t.join().unwrap());
        assert_eq!(decision("https://a.example", Feature::Clipboard), None);
        // A page anyone could have changed on the way is not even asked for.
        let (r, rx) = page("http://b.example/");
        assert!(!r.ask_now(Feature::Camera, &AtomicBool::new(false)) && asked(&rx).is_none());
    }

    #[test]
    fn mining_is_noticed() {
        let t = Instant::now();
        let ms = Duration::from_millis;
        // Four busy workers: once the window is full enough.
        let mut m = Meter { start: t, ..Meter::new() };
        let at = (0..400u64).find(|i| (0..4).any(|_| m.add(ms(50), true, t + ms(50 * i)))).unwrap() * 50;
        assert!((10_000..11_000).contains(&at), "{at}");
        // A page that works half of the time is fine, forever.
        let mut m = Meter { start: t, ..Meter::new() };
        assert!(!(0..2000u64).any(|i| m.add(ms(25), false, t + ms(50 * i))));
        // Busy, but in use.
        let mut m = Meter { start: t, ..Meter::new() };
        assert!(!(0..1000u64).any(|i| {
            m.input = Some(t + ms(50 * i));
            m.add(ms(50), false, t + ms(50 * i))
        }));
    }
}
