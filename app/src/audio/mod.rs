// SPDX-License-Identifier: AGPL-3.0-or-later
//! Web Audio: `AudioContext` and `OfflineAudioContext`.
//!
//! The objects a page sees are in js/audio.js, loaded when a page first
//! asks for one. They build a [`graph::Graph`]; a thread per live context
//! renders it to the speakers, an offline one is rendered by the page
//! itself, a slice at a time.
//!
//! The sample rate is always 48 kHz and nothing about the sound hardware is
//! told, so the API gives no hint about the computer.

pub mod decode;
pub mod dsp;
pub mod graph;
pub mod param;

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use rquickjs::{Array, Ctx, Function, Object, TypedArray};

use crate::media::output::Pcm;
use graph::{Edge, Graph, Kind, Node, Sound, Waiting, QUANTUM};
use param::Change;

const SCRIPT: &str = include_str!("../js/audio.js");
/// Quanta rendered between two looks at the lock.
const BATCH: usize = 4;
const MAX_CONTEXTS: usize = 16;
const MAX_NODES: usize = 20_000;

#[derive(Debug)]
pub enum Event {
    /// Sources ended, or scripts have sound to process.
    Tick(u32),
    /// Sound came out of a speaker, or stopped.
    Audible(bool),
    /// decodeAudioData `id` is done: samples per channel, channels, rate.
    Decoded { id: u32, result: Result<(u32, usize, usize), String> },
}

pub type Notify = Arc<dyn Fn(Event) + Send + Sync>;

struct State {
    graph: Graph,
    running: bool,
    closed: bool,
    /// A Tick is on its way.
    told: bool,
}

pub struct Shared {
    state: Mutex<State>,
    cv: Condvar,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

struct Context {
    shared: Arc<Shared>,
    /// Offline: samples wanted, and those rendered.
    target: Option<(usize, Vec<Vec<f32>>)>,
}

type Sounds = Arc<Mutex<HashMap<u32, Arc<Sound>>>>;

/// The contexts and sounds of one page.
pub struct AudioHost {
    contexts: HashMap<u32, Context>,
    sounds: Sounds,
    spectra: HashMap<(u32, u32), Vec<f32>>,
    next: u32,
    notify: Notify,
}

impl Drop for AudioHost {
    fn drop(&mut self) {
        for c in self.contexts.values() {
            lock(&c.shared.state).closed = true;
            c.shared.cv.notify_all();
        }
    }
}

impl AudioHost {
    pub fn new(notify: Notify) -> AudioHost {
        AudioHost { contexts: HashMap::new(), sounds: Default::default(), spectra: HashMap::new(), next: 1, notify }
    }

    fn id(&mut self) -> u32 {
        self.next += 1;
        self.next - 1
    }

    fn state(&self, ctx: u32) -> Option<MutexGuard<'_, State>> {
        self.contexts.get(&ctx).map(|c| lock(&c.shared.state))
    }

    /// Runs `f` on a node of a context.
    fn node<R>(&self, ctx: u32, id: u32, f: impl FnOnce(&mut Node) -> R) -> Option<R> {
        let mut s = self.state(ctx)?;
        s.graph.node(id).map(f)
    }

    fn sound(&self, id: u32) -> Option<Arc<Sound>> {
        lock(&self.sounds).get(&id).cloned()
    }

    fn open(&mut self, rate: f32, channels: usize, length: Option<usize>) -> u32 {
        if self.contexts.len() >= MAX_CONTEXTS {
            return 0;
        }
        let id = self.id();
        let mut graph = Graph::new(rate, channels);
        graph.offline = length.is_some();
        let shared = Arc::new(Shared { state: Mutex::new(State { graph, running: false, closed: false, told: false }), cv: Condvar::new() });
        if length.is_none() {
            let (s, n) = (shared.clone(), self.notify.clone());
            let _ = std::thread::Builder::new().name("raccoon-webaudio".into()).stack_size(512 << 10).spawn(move || play(id, rate as u32, &s, &n));
        }
        self.contexts.insert(id, Context { shared, target: length.map(|l| (l, vec![Vec::with_capacity(l); channels])) });
        id
    }

    /// A node that plays the sound of a media player.
    pub fn media_node(&mut self, ctx: u32) -> Option<(u32, graph::TapRef)> {
        let tap = graph::TapRef::default();
        let id = self.state(ctx)?.graph.add(Node::media(tap.clone()));
        Some((id, tap))
    }

    pub fn media_tap(&self, ctx: u32, id: u32) -> Option<graph::TapRef> {
        self.node(ctx, id, |n| if let Kind::Media { tap, .. } = &n.kind { Some(tap.clone()) } else { None })?
    }
}

/// The thread of a live context.
fn play(id: u32, rate: u32, shared: &Shared, notify: &Notify) {
    let mut out: Option<Pcm> = None;
    let mut tried = false;
    let mut samples: Vec<i16> = Vec::with_capacity(BATCH * QUANTUM * 2);
    let mut audible = false;
    let mut quiet = 0usize;
    // What a device without a clock of its own (or none) is held to.
    let (mut since, mut sent) = (Instant::now(), 0u64);
    let mut s = lock(&shared.state);
    loop {
        if s.closed || !s.running {
            if std::mem::take(&mut audible) {
                notify(Event::Audible(false));
            }
            if s.closed {
                return;
            }
            drop(out.take());
            tried = false;
            s = shared.cv.wait(s).unwrap_or_else(|e| e.into_inner());
            (since, sent) = (Instant::now(), 0);
            continue;
        }
        samples.clear();
        let mut silent = true;
        for _ in 0..BATCH {
            let _ = s.graph.render();
            let bus = s.graph.output();
            silent &= bus.silent;
            let right = bus.ch.len().min(2) - 1;
            for i in 0..QUANTUM {
                for c in [0, right] {
                    samples.push((bus.ch[c][i] * 32767.0).clamp(-32768.0, 32767.0) as i16);
                }
            }
        }
        if !s.told && (s.graph.want_script || !s.graph.ended.is_empty()) {
            s.told = true;
            notify(Event::Tick(id));
        }
        drop(s);
        quiet = if silent { quiet + BATCH * QUANTUM } else { 0 };
        let heard = quiet < rate as usize;
        if heard != audible {
            audible = heard;
            notify(Event::Audible(heard));
        }
        if out.is_none() && !silent && !tried {
            tried = true;
            out = Pcm::open(&crate::media::libs::load(), 2, rate, 50);
            if out.is_none() {
                eprintln!("raccoon: no audio output; Web Audio runs without sound");
            }
        }
        if let Some(p) = &mut out {
            p.write(&samples);
            // The device sleeps while there is nothing to hear.
            if quiet > 10 * rate as usize {
                out = None;
                tried = false;
            }
        }
        sent += (BATCH * QUANTUM) as u64;
        let ahead = Duration::from_secs_f64(sent as f64 / rate as f64).checked_sub(since.elapsed());
        match ahead {
            Some(d) if d > Duration::from_millis(60) => std::thread::sleep(d - Duration::from_millis(50)),
            // Fell behind (the computer slept): start counting anew.
            None if since.elapsed() > Duration::from_secs_f64(sent as f64 / rate as f64 + 1.0) => (since, sent) = (Instant::now(), 0),
            _ => {}
        }
        s = lock(&shared.state);
    }
}

fn floats<'js>(ctx: &Ctx<'js>, v: &[f32]) -> rquickjs::Result<TypedArray<'js, f32>> {
    TypedArray::new_copy(ctx.clone(), v)
}

/// A setting of a node other than its parameters.
fn set(host: &AudioHost, ctx: u32, id: u32, key: &str, v: &[f64]) -> bool {
    let a = v.first().copied().unwrap_or(0.0);
    let f = a as f32;
    let sound = if key == "sound" || key == "impulse" { host.sound(a as u32) } else { None };
    host.node(ctx, id, |n| {
        match (key, &mut n.kind) {
            ("count", _) => n.count = (a as usize).clamp(1, 32),
            ("mode", _) => n.mode = [graph::CountMode::Max, graph::CountMode::ClampedMax, graph::CountMode::Explicit][a as usize % 3],
            ("speakers", _) => n.speakers = a != 0.0,
            ("release", _) => n.released = true,
            ("start", _) => n.start(a, v.get(1).copied().unwrap_or(0.0), v.get(2).copied().unwrap_or(f64::INFINITY)),
            ("stop", _) => n.stop(a),
            ("type", Kind::Biquad { filter, .. }) => *filter = dsp::FILTERS[a as usize % 8],
            ("type", Kind::Oscillator { wave, .. }) => *wave = if a == 0.0 { None } else { Some(dsp::Wave::builtin(a as u8)) },
            ("wave", Kind::Oscillator { wave, .. }) => {
                let (re, im) = v[1..].split_at((v.len() - 1) / 2);
                let to = |v: &[f64]| v.iter().map(|v| *v as f32).collect::<Vec<f32>>();
                *wave = Some(Arc::new(dsp::Wave::new(to(re), to(im), a != 0.0)));
            }
            ("sound", Kind::Player { sound: s, .. }) => *s = sound,
            ("impulse", _) => n.set_impulse(sound, v.get(1) == Some(&1.0)),
            ("loop", Kind::Player { looping, .. }) => *looping = (a != 0.0).then(|| (v[1], v[2])),
            ("curve", Kind::Shaper { curve }) => *curve = v.iter().map(|v| *v as f32).collect(),
            ("off", Kind::Script(s)) => s.off = true,
            ("distance", Kind::Panner(p)) => p.linear = a as u8,
            ("ref", Kind::Panner(p)) => p.ref_distance = f,
            ("max", Kind::Panner(p)) => p.max_distance = f,
            ("rolloff", Kind::Panner(p)) => p.rolloff = f,
            ("inner", Kind::Panner(p)) => p.inner = f,
            ("outer", Kind::Panner(p)) => p.outer = f,
            ("outerGain", Kind::Panner(p)) => p.outer_gain = f,
            _ => return false,
        }
        true
    })
    .unwrap_or(false)
}

pub fn install<'js>(ctx: &Ctx<'js>, h: &Object<'js>, host: Rc<RefCell<AudioHost>>) -> rquickjs::Result<()> {
    macro_rules! def {
        ($name:literal, |$d:ident $(, $a:ident : $t:ty)*| -> $ret:ty $body:block) => {{
            let dd = host.clone();
            h.set($name, Function::new(ctx.clone(), move |$($a: $t),*| -> $ret {
                #[allow(unused_mut)]
                let mut $d = dd.borrow_mut();
                $body
            })?)?;
        }};
    }
    h.set("audioScript", Function::new(ctx.clone(), || -> &'static str { SCRIPT })?)?;
    // length < 0: live.
    def!("audioContext", |d, rate: f64, channels: u32, length: f64| -> u32 {
        d.open(rate as f32, channels as usize, (length >= 0.0).then_some(length as usize))
    });
    def!("audioRun", |d, ctx: u32, run: bool| -> () {
        if let Some(c) = d.contexts.get(&ctx) {
            lock(&c.shared.state).running = run;
            c.shared.cv.notify_all();
        }
    });
    def!("audioClose", |d, ctx: u32| -> () {
        if let Some(c) = d.contexts.remove(&ctx) {
            lock(&c.shared.state).closed = true;
            c.shared.cv.notify_all();
            d.spectra.retain(|k, _| k.0 != ctx);
        }
    });
    def!("audioTime", |d, ctx: u32| -> f64 { d.state(ctx).map_or(0.0, |s| s.graph.now()) });
    def!("audioNode", |d, ctx: u32, kind: String, o: Vec<f64>| -> u32 {
        let Some(mut s) = d.state(ctx) else { return 0 };
        if s.graph.len() >= MAX_NODES {
            return 0;
        }
        let rate = s.graph.rate;
        Node::make(&kind, &o, rate).map_or(0, |n| s.graph.add(n))
    });
    def!("audioSet", |d, ctx: u32, id: u32, key: String, v: Vec<f64>| -> bool {
        if key == "release" {
            d.spectra.remove(&(ctx, id));
        }
        set(&d, ctx, id, &key, &v)
    });
    def!("audioConnect", |d, ctx: u32, from: u32, out: u32, to: u32, input: u32, param: bool| -> bool {
        d.state(ctx).is_some_and(|mut s| s.graph.connect(Edge { node: from, out: out as usize }, to, input as usize, param))
    });
    // out, to, input < 0: any.
    def!("audioDisconnect", |d, ctx: u32, from: u32, out: i32, to: i32, input: i32, param: bool| -> bool {
        let some = |v: i32| usize::try_from(v).ok();
        d.state(ctx).is_some_and(|mut s| s.graph.disconnect(from, some(out), (to >= 0).then(|| (to as u32, some(input), param))))
    });
    // Reads a parameter's value after doing `op`; NaN: refused.
    def!("audioParam", |d, ctx: u32, id: u32, i: u32, op: String, t: f64, v: Vec<f64>| -> f64 {
        let Some(mut s) = d.state(ctx) else { return 0.0 };
        let now = s.graph.now();
        let Some(p) = s.graph.param(id, i as usize) else { return 0.0 };
        let a = v.first().copied().unwrap_or(0.0);
        let r = match op.as_str() {
            "" => Ok(()),
            "value" => p.set(a as f32, now),
            "set" => p.schedule(Change::Set(a as f32), t, now),
            "linear" => p.schedule(Change::Linear(a as f32), t, now),
            "exponential" => p.schedule(Change::Exponential(a as f32), t, now),
            "target" => p.schedule(Change::Target(a as f32, v[1]), t, now),
            // duration, values…
            "curve" => p.schedule(Change::Curve(v[1..].iter().map(|v| *v as f32).collect(), a), t, now),
            "cancel" => Ok(p.cancel(t, now, false)),
            "hold" => Ok(p.cancel(t, now, true)),
            "rate" => Ok(p.k_rate = a != 0.0),
            _ => Err(()),
        };
        if r.is_ok() { p.value as f64 } else { f64::NAN }
    });
    // --- sounds -------------------------------------------------------
    def!("audioSound", |d, rate: f64, ch: Vec<TypedArray<'js, f32>>| -> u32 {
        let id = d.id();
        // SAFETY: the samples are copied before any script runs.
        let channels = ch.iter().map(|c| unsafe { c.as_bytes() }.unwrap_or_default().chunks_exact(4).map(|b| f32::from_ne_bytes(b.try_into().unwrap())).collect()).collect();
        lock(&d.sounds).insert(id, Arc::new(Sound { rate: rate as f32, channels }));
        id
    });
    h.set("audioSamples", {
        let dd = host.clone();
        Function::new(ctx.clone(), move |ctx: Ctx<'js>, id: u32, c: u32| -> rquickjs::Result<TypedArray<'js, f32>> {
            let s = dd.borrow().sound(id);
            floats(&ctx, s.as_ref().and_then(|s| s.channels.get(c as usize)).map_or(&[], |v| v))
        })?
    })?;
    def!("audioForget", |d, id: u32| -> () {
        lock(&d.sounds).remove(&id);
    });
    def!("audioDecode", |d, rate: f64, data: TypedArray<'js, u8>| -> u32 {
        let id = d.id();
        // SAFETY: copied before any script runs.
        let data = unsafe { data.as_bytes() }.unwrap_or_default().to_vec();
        let (sounds, notify) = (d.sounds.clone(), d.notify.clone());
        let _ = std::thread::Builder::new().name("raccoon-decode".into()).stack_size(1 << 20).spawn(move || {
            let result = decode::decode(&data, rate as f32).map(|s| {
                let about = (id, s.channels[0].len(), s.channels.len());
                lock(&sounds).insert(id, Arc::new(s));
                about
            });
            notify(Event::Decoded { id, result });
        });
        id
    });
    // --- analysis -----------------------------------------------------
    // Fills `out`: the waveform (`smoothing` < 0) or the spectrum in dB.
    h.set("audioAnalyse", {
        let dd = host.clone();
        Function::new(ctx.clone(), move |ctx: Ctx<'js>, audio: u32, id: u32, size: u32, smoothing: f64| -> rquickjs::Result<TypedArray<'js, f32>> {
            let mut d = dd.borrow_mut();
            let samples = d.state(audio).map_or(Vec::new(), |mut s| s.graph.looked_at(id, size.clamp(32, 32768).next_power_of_two() as usize));
            if smoothing < 0.0 || samples.is_empty() {
                return floats(&ctx, &samples);
            }
            floats(&ctx, &graph::spectrum(&samples, smoothing as f32, d.spectra.entry((audio, id)).or_default()))
        })?
    })?;
    def!("audioReduction", |d, ctx: u32, id: u32| -> f64 {
        d.node(ctx, id, |n| if let Kind::Compressor(c) = &n.kind { c.reduction as f64 } else { 0.0 }).unwrap_or(0.0)
    });
    // Magnitudes, then phases, of a filter: [frequency, detune, Q, gain] for
    // a biquad, or the coefficients of an IIR filter.
    def!("audioResponse", |_d, rate: f64, kind: i32, v: Vec<f64>, nb: u32, hz: Vec<f64>| -> Vec<f32> {
        let (b, a) = if kind >= 0 {
            let c = dsp::biquad(dsp::FILTERS[kind as usize % 8], v[0] * 2f64.powf(v[1] / 1200.0), v[2], v[3], rate);
            (vec![c[0], c[1], c[2]], vec![1.0, c[3], c[4]])
        } else {
            let (b, a) = v.split_at(nb as usize);
            (b.to_vec(), a.to_vec())
        };
        let r: Vec<_> = hz.iter().map(|f| dsp::response(&b, &a, *f, rate)).collect();
        r.iter().map(|r| r.0).chain(r.iter().map(|r| r.1)).collect()
    });
    // --- scripts and events -------------------------------------------
    // What happened since the last call: ids of sources that ended.
    def!("audioEvents", |d, ctx: u32| -> Vec<u32> {
        let Some(mut s) = d.state(ctx) else { return Vec::new() };
        s.told = false;
        s.graph.want_script = false;
        std::mem::take(&mut s.graph.ended)
    });
    // The next block a script has to process: [time, inputs, parameters].
    h.set("audioWork", {
        let dd = host.clone();
        Function::new(ctx.clone(), move |ctx: Ctx<'js>, audio: u32, id: u32| -> rquickjs::Result<Option<Array<'js>>> {
            let w = dd.borrow().node(audio, id, |n| if let Kind::Script(s) = &mut n.kind { s.work.pop_front() } else { None }).flatten();
            let Some(w) = w else { return Ok(None) };
            let list = |v: &[Vec<f32>]| -> rquickjs::Result<Array<'js>> {
                let a = Array::new(ctx.clone())?;
                for (i, c) in v.iter().enumerate() {
                    a.set(i, floats(&ctx, c)?)?;
                }
                Ok(a)
            };
            let inputs = Array::new(ctx.clone())?;
            for (i, c) in w.input.iter().enumerate() {
                inputs.set(i, list(c)?)?;
            }
            let a = Array::new(ctx.clone())?;
            a.set(0, w.time)?;
            a.set(1, inputs)?;
            a.set(2, list(&w.params)?)?;
            Ok(Some(a))
        })?
    })?;
    def!("audioDone", |d, ctx: u32, id: u32, ch: Vec<TypedArray<'js, f32>>| -> () {
        // SAFETY: the samples are copied before any script runs.
        let y: Vec<Vec<f32>> = ch.iter().map(|c| unsafe { c.as_bytes() }.unwrap_or_default().chunks_exact(4).map(|b| f32::from_ne_bytes(b.try_into().unwrap())).collect()).collect();
        d.node(ctx, id, |n| if let Kind::Script(s) = &mut n.kind {
            s.ready.push_back(y);
            // Answers that came late must not add up to a growing delay.
            let most = if s.is_worklet() { 2 * graph::LEAD / QUANTUM } else { 3 };
            while s.ready.len() > most {
                s.ready.pop_front();
            }
        });
    });
    // Renders offline for a few milliseconds, up to sample `until`. Returns
    // a node whose script must work first, 0 to go on, -1 when there.
    def!("audioRender", |d, ctx: u32, until: f64| -> i64 {
        let Some(c) = d.contexts.get_mut(&ctx) else { return -1 };
        let Some((length, data)) = &mut c.target else { return -1 };
        let mut s = lock(&c.shared.state);
        let start = Instant::now();
        while start.elapsed() < Duration::from_millis(8) {
            if s.graph.frames as f64 >= until.min(*length as f64) {
                return -1;
            }
            if let Err(Waiting(id)) = s.graph.render() {
                return id as i64;
            }
            for (d, c) in data.iter_mut().zip(&s.graph.output().ch) {
                let n = QUANTUM.min(*length - d.len());
                d.extend_from_slice(&c[..n]);
            }
        }
        0
    });
    // What was rendered, as a sound.
    def!("audioRendered", |d, ctx: u32| -> u32 {
        let id = d.id();
        let Some(c) = d.contexts.get_mut(&ctx) else { return 0 };
        let rate = lock(&c.shared.state).graph.rate;
        let Some((_, data)) = c.target.take() else { return 0 };
        lock(&d.sounds).insert(id, Arc::new(Sound { rate, channels: data }));
        id
    });
    Ok(())
}
