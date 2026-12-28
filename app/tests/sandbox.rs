// SPDX-License-Identifier: AGPL-3.0-or-later
//! The per-page script sandbox: freezing, memory and time limits.

use std::sync::mpsc::{channel, Receiver};
use std::sync::Arc;
use std::time::{Duration, Instant};

use raccoon_app::content::{Cmd, ContentHandle, JsState, Update};
use raccoon_app::loader::{LoadEvent, Loader};
use raccoon_app::settings::Settings;
use raccoon_net::Url;

enum Ev {
    Load(LoadEvent),
    Up(Update),
}

struct Harness {
    // Drop order: the content thread before the loader.
    content: ContentHandle,
    _loader: Arc<Loader>,
    rx: Receiver<Ev>,
}

impl Harness {
    fn new(html: &str, settings: Settings, frozen: bool) -> Harness {
        let (tx, rx) = channel();
        let tx2 = tx.clone();
        let loader = Arc::new(Loader::new(2, Arc::new(move |e| {
            let _ = tx.send(Ev::Load(e));
        })));
        let content = ContentHandle::spawn(
            1,
            loader.clone(),
            settings,
            Arc::new(move |_, u| {
                let _ = tx2.send(Ev::Up(u));
            }),
            true,
            frozen,
        );
        content.send(Cmd::Viewport { w: 800.0, h: 600.0 });
        let url = Url::parse(&format!("data:text/html,{}", html.replace('%', "%25").replace('#', "%23"))).unwrap();
        content.send(Cmd::Navigate { nav: 1, url, referrer: None, post: None });
        Harness { content, _loader: loader, rx }
    }

    /// Pump events for `dur`, returning the page updates seen.
    fn pump(&self, dur: Duration) -> Vec<Update> {
        let end = Instant::now() + dur;
        let mut out = Vec::new();
        while let Some(left) = end.checked_duration_since(Instant::now()) {
            match self.rx.recv_timeout(left) {
                Ok(Ev::Load(e)) => self.content.send(Cmd::Load(e)),
                Ok(Ev::Up(u)) => out.push(u),
                Err(_) => break,
            }
        }
        out
    }
}

fn titles(u: &[Update]) -> Vec<String> {
    u.iter().filter_map(|u| if let Update::Title(t) = u { Some(t.clone()) } else { None }).collect()
}

#[test]
fn frozen_tab_runs_no_script_until_thawed() {
    let page = "<title>start</title><script>var n=0;setInterval(function(){document.title='tick'+(++n)},20)</script>";
    let s = Settings { freeze_background_tabs: true, ..Settings::default() };
    let h = Harness::new(page, s, true);
    let seen = titles(&h.pump(Duration::from_millis(600)));
    assert!(seen.iter().all(|t| !t.starts_with("tick")), "script ran while frozen: {seen:?}");
    h.content.set_frozen(false);
    let seen = titles(&h.pump(Duration::from_millis(800)));
    assert!(seen.iter().any(|t| t.starts_with("tick")), "script did not resume: {seen:?}");
    // And it stops again when frozen.
    h.content.set_frozen(true);
    h.pump(Duration::from_millis(100));
    let seen = titles(&h.pump(Duration::from_millis(400)));
    assert!(seen.iter().all(|t| !t.starts_with("tick")), "script ran after refreezing: {seen:?}");
}

#[test]
fn freezing_parks_a_running_script() {
    // A busy script that updates the title after every chunk of work.
    let page = "<title>start</title><script>var n=0;function work(){var t=Date.now();while(Date.now()-t<30){}document.title='w'+(++n);setTimeout(work,0)}work()</script>";
    let s = Settings { js_time_limit_s: 5, ..Settings::default() };
    let h = Harness::new(page, s, false);
    let seen = titles(&h.pump(Duration::from_millis(500)));
    assert!(seen.iter().any(|t| t.starts_with('w')), "script never ran: {seen:?}");
    h.content.set_frozen(true);
    h.pump(Duration::from_millis(150));
    let seen = titles(&h.pump(Duration::from_millis(500)));
    assert!(seen.is_empty(), "frozen tab kept running: {seen:?}");
}

#[test]
fn memory_limit_stops_scripts() {
    let page = "<script>var a=[];while(true){a.push(new Array(100000).fill(1.5))}</script><p>ok</p>";
    let s = Settings { js_memory_mb: 32, ..Settings::default() };
    let h = Harness::new(page, s, false);
    let is_stop = |u: &Update| matches!(u, Update::Stats(st) if matches!(st.state, JsState::Stopped(_)));
    let mut ups = Vec::new();
    // How long it takes depends on the machine; that it happens does not.
    for _ in 0..80 {
        ups.extend(h.pump(Duration::from_millis(250)));
        if ups.iter().any(is_stop) && ups.iter().any(|u| matches!(u, Update::Frame { .. })) {
            break;
        }
    }
    let stopped = ups.iter().any(is_stop);
    assert!(stopped, "page was not stopped at its memory limit");
    let frame = ups.iter().any(|u| matches!(u, Update::Frame { .. }));
    assert!(frame, "page did not render after its scripts were stopped");
}

#[test]
fn time_limit_interrupts_endless_loop() {
    let page = "<title>a</title><script>setTimeout(function(){document.title='after'},0);while(true){}</script>";
    let s = Settings { js_time_limit_s: 1, ..Settings::default() };
    let h = Harness::new(page, s, false);
    let seen = titles(&h.pump(Duration::from_secs(3)));
    assert!(seen.iter().any(|t| t == "after"), "page did not recover from an endless loop: {seen:?}");
}

/// IntersectionObserver reports real visibility: content below the fold is
/// not "intersecting" until scrolled to (else infinite-scroll pages load
/// forever), hidden elements never are, and rootMargin extends the root.
#[test]
fn intersection_observer_reports_real_visibility() {
    let html = "<body style='margin:0'><div id=top style='height:100px'>t</div><div style='height:3000px'></div>\
                <div id=far style='height:50px'>f</div><div id=hid style='display:none'>h</div><script>\
                var log=[];\
                var io=new IntersectionObserver(function(es){es.forEach(function(e){log.push(e.target.id+'='+e.isIntersecting)})});\
                ['top','far','hid'].forEach(function(i){io.observe(document.getElementById(i))});\
                new IntersectionObserver(function(es){log.push('m='+es[0].isIntersecting)},{rootMargin:'0px 0px 3000px 0px'}).observe(document.getElementById('far'));\
                setTimeout(function(){log.push('|');scrollTo(0,3000)},300);\
                setTimeout(function(){document.title=log.join(' ')},900);\
                </script>";
    let h = Harness::new(html, Settings::default(), false);
    let t = titles(&h.pump(Duration::from_secs(4)));
    assert_eq!(t.last().map(String::as_str), Some("top=true far=false hid=false m=true | top=false far=true"), "{t:?}");
}
