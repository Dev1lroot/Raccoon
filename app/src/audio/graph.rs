// SPDX-License-Identifier: AGPL-3.0-or-later
//! The audio graph of one context: its nodes, how they are connected, and
//! the rendering of 128 samples at a time, as the Web Audio API describes.
//!
//! The page (js/audio.js) builds the graph; the context's thread, or the
//! page itself for an offline context, renders it.

use std::collections::{HashMap, HashSet, VecDeque};
use std::f32::consts::PI;
use std::sync::{Arc, Mutex};

use super::dsp::{self, Convolver, Fft, Filter, Wave};
use super::param::Param;

pub const QUANTUM: usize = 128;
pub const DESTINATION: u32 = 1;
const MAX_CHANNELS: usize = 32;
/// Samples an AnalyserNode looks back.
const LOOKBACK: usize = 32768;
type Block = [f32; QUANTUM];
const ZERO: Block = [0.0; QUANTUM];

/// Where a connection comes from: output `out` of `node`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Edge {
    pub node: u32,
    pub out: usize,
}

/// Channels of one quantum. `silent`: they are all zero.
#[derive(Clone)]
pub struct Bus {
    pub ch: Vec<Block>,
    pub silent: bool,
}

impl Bus {
    fn new(channels: usize) -> Bus {
        Bus { ch: vec![ZERO; channels.max(1)], silent: true }
    }

    /// Resize and clear.
    fn reset(&mut self, channels: usize) {
        self.ch.resize(channels.max(1), ZERO);
        self.ch.fill(ZERO);
        self.silent = true;
    }

    fn copy(&mut self, from: &Bus) {
        self.ch.clone_from(&from.ch);
        self.silent = from.silent;
    }

    /// Adds `src`, mixed to this bus's number of channels.
    fn mix(&mut self, src: &Bus, speakers: bool) {
        if src.silent {
            return;
        }
        self.silent = false;
        let (from, to) = (src.ch.len(), self.ch.len());
        let mut add = |to: usize, from: usize, g: f32| {
            let s = &src.ch[from];
            self.ch[to].iter_mut().zip(s).for_each(|(d, s)| *d += s * g);
        };
        const H: f32 = std::f32::consts::FRAC_1_SQRT_2;
        match (from, to) {
            _ if from == to || !speakers => (0..from.min(to)).for_each(|i| add(i, i, 1.0)),
            (1, 2 | 4) => (0..2).for_each(|i| add(i, 0, 1.0)),
            (1, 6) => add(2, 0, 1.0),
            (2, 4 | 6) => (0..2).for_each(|i| add(i, i, 1.0)),
            (4, 6) => [(0, 0), (1, 1), (4, 2), (5, 3)].iter().for_each(|&(t, f)| add(t, f, 1.0)),
            (2, 1) => (0..2).for_each(|i| add(0, i, 0.5)),
            (4, 1) => (0..4).for_each(|i| add(0, i, 0.25)),
            (4, 2) => (0..4).for_each(|i| add(i % 2, i, 0.5)),
            (6, 1) => [(0, H), (1, H), (2, 1.0), (4, 0.5), (5, 0.5)].iter().for_each(|&(f, g)| add(0, f, g)),
            (6, 2) => [(0, 0, 1.0), (1, 1, 1.0), (0, 2, H), (1, 2, H), (0, 4, H), (1, 5, H)].iter().for_each(|&(t, f, g)| add(t, f, g)),
            (6, 4) => [(0, 0, 1.0), (1, 1, 1.0), (0, 2, H), (1, 2, H), (2, 4, 1.0), (3, 5, 1.0)].iter().for_each(|&(t, f, g)| add(t, f, g)),
            _ => (0..from.min(to)).for_each(|i| add(i, i, 1.0)),
        }
    }
}

/// Decoded sound, shared by the nodes that play it.
pub struct Sound {
    pub rate: f32,
    pub channels: Vec<Vec<f32>>,
}

/// Stereo samples on their way from a media player to the graph.
#[derive(Default)]
pub struct Tap {
    pub rate: u32,
    pub samples: VecDeque<[f32; 2]>,
}

pub type TapRef = Arc<Mutex<Tap>>;

#[derive(Clone, Copy, PartialEq)]
pub enum CountMode {
    Max,
    ClampedMax,
    Explicit,
}

/// When a source plays, in seconds of context time.
#[derive(Clone, Copy)]
pub struct Times {
    start: Option<f64>,
    stop: f64,
    ended: bool,
}

impl Times {
    fn new() -> Times {
        Times { start: None, stop: f64::INFINITY, ended: false }
    }

    fn playing(&self) -> bool {
        self.start.is_some() && !self.ended
    }
}

/// Input and parameters for a script to process.
pub struct Work {
    pub time: f64,
    pub input: Vec<Vec<Vec<f32>>>,
    pub params: Vec<Vec<f32>>,
}

/// ScriptProcessorNode (`size` 256 or more) and AudioWorkletNode (128):
/// sound leaves for the page's script and comes back from it.
pub struct Script {
    size: usize,
    outputs: Vec<usize>,
    pub work: VecDeque<Work>,
    filling: Option<Work>,
    pub ready: VecDeque<Vec<Vec<f32>>>,
    playing: Option<Vec<Vec<f32>>>,
    at: usize,
    /// Offline: the quantum goes on once the script has answered.
    waiting: bool,
    /// Never plays what is late: the script failed or asked to end.
    pub off: bool,
}

impl Script {
    pub fn is_worklet(&self) -> bool {
        self.size == QUANTUM
    }
}

pub struct Panner {
    pub linear: u8,
    pub ref_distance: f32,
    pub max_distance: f32,
    pub rolloff: f32,
    pub inner: f32,
    pub outer: f32,
    pub outer_gain: f32,
    last: Option<[f32; 2]>,
}

pub struct Compressor {
    detector: f32,
    gain: f32,
    pub reduction: f32,
    delay: Vec<Vec<f32>>,
    at: usize,
    meter: f32,
}

pub enum Kind {
    Destination,
    Gain,
    Delay { lines: Vec<Vec<f32>>, at: usize, size: usize, quiet: usize },
    Biquad { filter: Filter, state: Vec<[f64; 4]> },
    Iir { b: Vec<f64>, a: Vec<f64>, state: Vec<Vec<f64>> },
    Oscillator { wave: Option<Arc<Wave>>, phase: f64, times: Times },
    Constant { times: Times },
    Player { sound: Option<Arc<Sound>>, times: Times, pos: f64, left: f64, begun: bool, looping: Option<(f64, f64)>, offset: f64 },
    Panner(Panner),
    StereoPanner,
    Splitter,
    Merger,
    Convolver { sound: Option<Arc<Sound>>, normalize: bool, engines: Vec<Convolver>, mono: bool, quiet: usize },
    Compressor(Compressor),
    Shaper { curve: Vec<f32> },
    Analyser { ring: Vec<f32>, at: usize },
    Script(Script),
    Media { tap: TapRef, frac: f64, playing: bool },
}

pub struct Node {
    pub kind: Kind,
    pub params: Vec<Param>,
    inputs: Vec<Vec<Edge>>,
    pub outputs: Vec<Bus>,
    pub count: usize,
    pub mode: CountMode,
    pub speakers: bool,
    /// The page has no reference left.
    pub released: bool,
}

const ANY: f32 = f32::MAX;

fn param(default: f32) -> Param {
    Param::new(default, -ANY, ANY, false)
}

impl Node {
    fn new(kind: Kind, params: Vec<Param>, inputs: usize, outputs: usize) -> Node {
        Node { kind, params, inputs: vec![Vec::new(); inputs], outputs: vec![Bus::new(1); outputs], count: 2, mode: CountMode::Max, speakers: true, released: false }
    }

    /// The node js/audio.js calls `kind`; `o` are numbers it needs from the start.
    pub fn make(kind: &str, o: &[f64], rate: f32) -> Option<Node> {
        let arg = |i: usize, d: f64| o.get(i).copied().unwrap_or(d);
        let nyquist = rate / 2.0;
        let detune = || Param::new(0.0, -153600.0, 153600.0, false);
        let mut n = match kind {
            "gain" => Node::new(Kind::Gain, vec![param(1.0)], 1, 1),
            "delay" => {
                let max = arg(0, 1.0) as f32;
                // Room for the longest delay, with a quantum on both sides.
                let size = ((max * rate).ceil() as usize).next_multiple_of(QUANTUM) + 2 * QUANTUM;
                Node::new(Kind::Delay { lines: Vec::new(), at: 0, size, quiet: usize::MAX }, vec![Param::new(0.0, 0.0, max, false)], 1, 1)
            }
            "biquad" => Node::new(
                Kind::Biquad { filter: Filter::Lowpass, state: Vec::new() },
                vec![Param::new(350.0, 0.0, nyquist, false), detune(), param(1.0), Param::new(0.0, -ANY, 1541.0, false)],
                1,
                1,
            ),
            "iir" => {
                let nb = arg(0, 0.0) as usize;
                let (b, a) = o.get(1..)?.split_at_checked(nb)?;
                let a0 = *a.first().filter(|v| **v != 0.0)?;
                let scale = |v: &[f64]| v.iter().map(|x| x / a0).collect::<Vec<_>>();
                Node::new(Kind::Iir { b: scale(b), a: scale(a), state: Vec::new() }, Vec::new(), 1, 1)
            }
            "oscillator" => Node::new(Kind::Oscillator { wave: None, phase: 0.0, times: Times::new() }, vec![Param::new(440.0, -nyquist, nyquist, false), detune()], 0, 1),
            "constant" => Node::new(Kind::Constant { times: Times::new() }, vec![param(1.0)], 0, 1),
            "player" => Node::new(
                Kind::Player { sound: None, times: Times::new(), pos: 0.0, left: f64::INFINITY, begun: false, looping: None, offset: 0.0 },
                vec![Param::new(1.0, -ANY, ANY, true), Param::new(0.0, -153600.0, 153600.0, true)],
                0,
                1,
            ),
            "panner" => {
                let mut n = Node::new(
                    Kind::Panner(Panner { linear: 1, ref_distance: 1.0, max_distance: 10000.0, rolloff: 1.0, inner: 360.0, outer: 360.0, outer_gain: 0.0, last: None }),
                    vec![param(0.0), param(0.0), param(0.0), param(1.0), param(0.0), param(0.0)],
                    1,
                    1,
                );
                n.mode = CountMode::ClampedMax;
                n
            }
            "stereo" => {
                let mut n = Node::new(Kind::StereoPanner, vec![Param::new(0.0, -1.0, 1.0, false)], 1, 1);
                n.mode = CountMode::ClampedMax;
                n
            }
            "splitter" => {
                let outs = arg(0, 6.0) as usize;
                let mut n = Node::new(Kind::Splitter, Vec::new(), 1, outs.clamp(1, MAX_CHANNELS));
                (n.count, n.mode, n.speakers) = (outs, CountMode::Explicit, false);
                n
            }
            "merger" => {
                let mut n = Node::new(Kind::Merger, Vec::new(), (arg(0, 6.0) as usize).clamp(1, MAX_CHANNELS), 1);
                (n.count, n.mode) = (1, CountMode::Explicit);
                n
            }
            "convolver" => {
                let mut n = Node::new(Kind::Convolver { sound: None, normalize: true, engines: Vec::new(), mono: true, quiet: usize::MAX }, Vec::new(), 1, 1);
                n.mode = CountMode::ClampedMax;
                n
            }
            "compressor" => {
                let k = |d, lo, hi| Param::new(d, lo, hi, true);
                let mut n = Node::new(
                    Kind::Compressor(Compressor { detector: 1.0, gain: 1.0, reduction: 0.0, delay: Vec::new(), at: 0, meter: 1.0 }),
                    vec![k(-24.0, -100.0, 0.0), k(30.0, 0.0, 40.0), k(12.0, 1.0, 20.0), k(0.003, 0.0, 1.0), k(0.25, 0.0, 1.0)],
                    1,
                    1,
                );
                n.mode = CountMode::ClampedMax;
                n
            }
            "shaper" => Node::new(Kind::Shaper { curve: Vec::new() }, Vec::new(), 1, 1),
            "analyser" => Node::new(Kind::Analyser { ring: vec![0.0; LOOKBACK], at: 0 }, Vec::new(), 1, 1),
            // size, inputs, channels of the outputs…, then the parameters
            // as default, min, max, k-rate after a negative number.
            "script" => {
                let (size, inputs) = (arg(0, 1024.0) as usize, arg(1, 1.0) as usize);
                let rest = o.get(2..)?;
                let split = rest.iter().position(|v| *v < 0.0).unwrap_or(rest.len());
                let outputs: Vec<usize> = rest[..split].iter().map(|v| (*v as usize).min(MAX_CHANNELS)).collect();
                let params = rest.get(split + 1..).unwrap_or(&[]).chunks_exact(4).map(|p| Param::new(p[0] as f32, p[1] as f32, p[2] as f32, p[3] != 0.0)).collect();
                let n = outputs.len();
                Node::new(Kind::Script(Script { size: size.max(QUANTUM), outputs, work: VecDeque::new(), filling: None, ready: VecDeque::new(), playing: None, at: 0, waiting: false, off: false }), params, inputs, n)
            }
            _ => return None,
        };
        if matches!(n.kind, Kind::Oscillator { .. } | Kind::Constant { .. }) {
            n.outputs[0] = Bus::new(1);
        }
        Some(n)
    }

    pub fn media(tap: TapRef) -> Node {
        Node::new(Kind::Media { tap, frac: 0.0, playing: false }, Vec::new(), 0, 1)
    }

    fn times(&mut self) -> Option<&mut Times> {
        match &mut self.kind {
            Kind::Oscillator { times, .. } | Kind::Constant { times } | Kind::Player { times, .. } => Some(times),
            _ => None,
        }
    }

    /// Makes sound without input: a source at work, or a tail dying away.
    fn sounding(&self) -> bool {
        match &self.kind {
            Kind::Oscillator { times, .. } | Kind::Constant { times } | Kind::Player { times, .. } => times.playing(),
            Kind::Media { .. } => true,
            Kind::Script(s) => !s.off && !self.released,
            Kind::Delay { size, quiet, .. } => *quiet < *size,
            Kind::Convolver { sound: Some(s), quiet, .. } => *quiet < s.channels.first().map_or(0, Vec::len) + 2 * QUANTUM,
            _ => false,
        }
    }

    pub fn start(&mut self, at: f64, offset: f64, duration: f64) {
        if let Kind::Player { offset: o, left, .. } = &mut self.kind {
            *o = offset;
            *left = duration;
        }
        if let Some(t) = self.times() {
            t.start = Some(at);
        }
    }

    pub fn stop(&mut self, at: f64) {
        if let Some(t) = self.times() {
            t.stop = at;
        }
    }

    pub fn set_impulse(&mut self, new: Option<Arc<Sound>>, norm: bool) {
        if let Kind::Convolver { sound, normalize, engines, mono, .. } = &mut self.kind {
            *normalize = norm;
            engines.clear();
            if let Some(s) = &new {
                let g = if norm { dsp::ir_gain(&s.channels, s.rate) } else { 1.0 };
                // One response: each input channel through it. Two: left and
                // right. Four: the full matrix.
                *mono = s.channels.len() == 1;
                let per: &[usize] = match s.channels.len() {
                    1 => &[0, 0],
                    2 => &[0, 1],
                    _ => &[0, 1, 2, 3],
                };
                engines.extend(per.iter().map(|&c| Convolver::new(s.channels.get(c).map_or(&[], |v| v), g)));
            }
            *sound = new;
        }
    }
}

/// The listener's position, forward and up vectors.
pub struct Listener {
    pub params: Vec<Param>,
}

pub struct Graph {
    pub rate: f32,
    pub frames: u64,
    nodes: Vec<Option<Box<Node>>>,
    pub listener: Listener,
    /// The order of rendering, and what must render again after a change.
    order: Vec<Step>,
    stale: bool,
    /// How far the current quantum got, when a script holds it up.
    step: usize,
    /// Rendered by the page: scripts answer at once.
    pub offline: bool,
    /// Sources that finished, for their `ended` events.
    pub ended: Vec<u32>,
    pub want_script: bool,
}

#[derive(Clone, Copy)]
enum Step {
    Node(u32),
    /// The two halves of a delay within a loop.
    DelayOut(u32),
    DelayIn(u32),
    Mute(u32),
}

/// Rendering stopped at this node until its script has answered.
#[derive(Debug, PartialEq)]
pub struct Waiting(pub u32);

type V3 = [f32; 3];
fn dot(a: V3, b: V3) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn cross(a: V3, b: V3) -> V3 {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}
fn unit(a: V3) -> V3 {
    let l = dot(a, a).sqrt();
    if l > 0.0 { a.map(|v| v / l) } else { a }
}

impl Graph {
    pub fn new(rate: f32, channels: usize) -> Graph {
        let mut d = Node::new(Kind::Destination, Vec::new(), 1, 1);
        (d.count, d.mode) = (channels, CountMode::Explicit);
        let listener = Listener { params: [0.0, 0.0, 0.0, 0.0, 0.0, -1.0, 0.0, 1.0, 0.0].map(param).into() };
        Graph { rate, frames: 0, nodes: vec![None, Some(Box::new(d))], listener, order: Vec::new(), stale: true, step: 0, offline: false, ended: Vec::new(), want_script: false }
    }

    pub fn now(&self) -> f64 {
        self.frames as f64 / self.rate as f64
    }

    pub fn add(&mut self, n: Node) -> u32 {
        self.stale = true;
        let free = self.nodes.iter().skip(2).position(Option::is_none).map(|i| i + 2);
        match free {
            Some(i) => {
                self.nodes[i] = Some(Box::new(n));
                i as u32
            }
            None => {
                self.nodes.push(Some(Box::new(n)));
                (self.nodes.len() - 1) as u32
            }
        }
    }

    pub fn node(&mut self, id: u32) -> Option<&mut Node> {
        self.nodes.get_mut(id as usize)?.as_deref_mut()
    }

    /// Parameter `i` of node `id`; 0 stands for the listener.
    pub fn param(&mut self, id: u32, i: usize) -> Option<&mut Param> {
        if id == 0 { self.listener.params.get_mut(i) } else { self.node(id)?.params.get_mut(i) }
    }

    pub fn len(&self) -> usize {
        self.nodes.iter().flatten().count()
    }

    fn ends(&mut self, to: u32, input: usize, param: bool) -> Option<&mut Vec<Edge>> {
        if param { Some(&mut self.param(to, input)?.inputs) } else { self.node(to)?.inputs.get_mut(input) }
    }

    pub fn connect(&mut self, from: Edge, to: u32, input: usize, param: bool) -> bool {
        self.stale = true;
        let Some(l) = self.ends(to, input, param) else { return false };
        if !l.contains(&from) {
            l.push(from);
        }
        true
    }

    /// Removes the connections that match; false when there was none.
    pub fn disconnect(&mut self, from: u32, out: Option<usize>, to: Option<(u32, Option<usize>, bool)>) -> bool {
        self.stale = true;
        let mut found = false;
        let mut drop_from = |l: &mut Vec<Edge>| {
            l.retain(|e| {
                let hit = e.node == from && out.map_or(true, |o| o == e.out);
                found |= hit;
                !hit
            })
        };
        for (id, n) in self.nodes.iter_mut().enumerate() {
            let Some(n) = n else { continue };
            for (i, l) in n.inputs.iter_mut().enumerate() {
                if to.map_or(true, |(t, k, p)| !p && t as usize == id && k.map_or(true, |k| k == i)) {
                    drop_from(l);
                }
            }
            for (i, p) in n.params.iter_mut().enumerate() {
                if to.map_or(true, |(t, k, is)| is && t as usize == id && k == Some(i)) {
                    drop_from(&mut p.inputs);
                }
            }
        }
        for (i, p) in self.listener.params.iter_mut().enumerate() {
            if to.map_or(true, |(t, k, is)| is && t == 0 && k == Some(i)) {
                drop_from(&mut p.inputs);
            }
        }
        found
    }

    /// Removes the nodes nobody can hear or reach any more.
    fn sweep(&mut self) {
        let mut live: HashSet<u32> = HashSet::new();
        let mut feeds: HashMap<u32, Vec<u32>> = HashMap::new();
        for (id, n) in self.nodes.iter().enumerate() {
            let Some(n) = n else { continue };
            if !n.released || n.sounding() || id as u32 == DESTINATION {
                live.insert(id as u32);
            }
            for e in n.inputs.iter().flatten().chain(n.params.iter().flat_map(|p| &p.inputs)) {
                feeds.entry(e.node).or_default().push(id as u32);
            }
        }
        // What a live node feeds is live too.
        let mut todo: Vec<u32> = live.iter().copied().collect();
        while let Some(id) = todo.pop() {
            for &t in feeds.get(&id).into_iter().flatten() {
                if live.insert(t) {
                    todo.push(t);
                }
            }
        }
        for id in 2..self.nodes.len() {
            if self.nodes[id].is_some() && !live.contains(&(id as u32)) {
                self.disconnect(id as u32, None, None);
                self.nodes[id] = None;
            }
        }
    }

    /// Finds an order in which every node comes after its inputs. Loops are
    /// allowed through delays, which then lag by a quantum; others are mute.
    fn sort(&mut self) {
        self.stale = false;
        self.order.clear();
        let n = self.nodes.len();
        let sources: Vec<Vec<u32>> = self
            .nodes
            .iter()
            .map(|n| {
                let mut v: Vec<u32> = n.iter().flat_map(|n| n.inputs.iter().flatten().chain(n.params.iter().flat_map(|p| &p.inputs)).map(|e| e.node)).collect();
                v.sort_unstable();
                v.dedup();
                v
            })
            .collect();
        let extra: Vec<u32> = self.listener.params.iter().flat_map(|p| p.inputs.iter().map(|e| e.node)).collect();
        // Depth first; `split` are the delays found to be in a loop.
        let mut split: HashSet<u32> = HashSet::new();
        let mut mute: HashSet<u32> = HashSet::new();
        'again: loop {
            let mut order = Vec::with_capacity(n);
            let mut state = vec![0u8; n];
            for root in extra.iter().copied().chain(0..n as u32) {
                if state[root as usize] != 0 || self.nodes[root as usize].is_none() {
                    continue;
                }
                let mut stack: Vec<(u32, usize)> = vec![(root, 0)];
                state[root as usize] = 1;
                while let Some((id, next)) = stack.last_mut() {
                    let (id, cut) = (*id, split.contains(id) || mute.contains(id));
                    let Some(&s) = sources[id as usize].get(*next).filter(|_| !cut) else {
                        state[id as usize] = 2;
                        order.push(id);
                        stack.pop();
                        continue;
                    };
                    *next += 1;
                    match state[s as usize] {
                        0 => {
                            state[s as usize] = 1;
                            stack.push((s, 0));
                        }
                        1 => {
                            // `s` … `id` form a loop.
                            let from = stack.iter().position(|x| x.0 == s).unwrap();
                            let ring: Vec<u32> = stack[from..].iter().map(|x| x.0).collect();
                            let delay = ring.iter().find(|i| matches!(self.nodes[**i as usize].as_ref().unwrap().kind, Kind::Delay { .. }));
                            match delay {
                                Some(d) => split.insert(*d),
                                None => ring.iter().map(|i| mute.insert(*i)).fold(false, |a, b| a | b),
                            };
                            continue 'again;
                        }
                        _ => {}
                    }
                }
            }
            self.order.extend(order.iter().map(|&i| {
                if mute.contains(&i) {
                    Step::Mute(i)
                } else if split.contains(&i) {
                    Step::DelayOut(i)
                } else {
                    Step::Node(i)
                }
            }));
            self.order.extend(split.iter().map(|&i| Step::DelayIn(i)));
            return;
        }
    }

    fn gather(&self, edges: &[Edge], count: usize, mode: CountMode, speakers: bool, into: &mut Bus) {
        let of = |e: &Edge| self.nodes[e.node as usize].as_ref().and_then(|n| n.outputs.get(e.out));
        let most = edges.iter().filter_map(of).map(|b| b.ch.len()).max().unwrap_or(1);
        into.reset(match mode {
            CountMode::Max => most,
            CountMode::ClampedMax => most.min(count),
            CountMode::Explicit => count,
        });
        for b in edges.iter().filter_map(of) {
            into.mix(b, speakers);
        }
    }

    fn fill_param(&self, p: &mut Param, t: f64) -> bool {
        let dt = 1.0 / self.rate as f64;
        if p.inputs.is_empty() {
            return p.fill(t, dt, None);
        }
        let mut b = Bus::new(1);
        self.gather(&p.inputs, 1, CountMode::Explicit, true, &mut b);
        p.fill(t, dt, Some(&b.ch[0]))
    }

    /// Renders one quantum. The result is the destination's output.
    pub fn render(&mut self) -> Result<(), Waiting> {
        if self.step == 0 {
            if self.frames % (QUANTUM as u64 * 256) == 0 {
                self.sweep();
            }
            if self.stale {
                self.sort();
            }
            let t = self.now();
            let mut l = std::mem::take(&mut self.listener.params);
            l.iter_mut().for_each(|p| {
                self.fill_param(p, t);
            });
            self.listener.params = l;
        }
        while let Some(&s) = self.order.get(self.step) {
            let id = match s {
                Step::DelayIn(i) => {
                    let mut x = Bus::new(1);
                    if let Some(n) = &self.nodes[i as usize] {
                        self.gather(&n.inputs[0], n.count, n.mode, n.speakers, &mut x);
                    }
                    if let Some(n) = &mut self.nodes[i as usize] {
                        delay_in(n, &x);
                    }
                    self.step += 1;
                    continue;
                }
                Step::Node(i) | Step::DelayOut(i) | Step::Mute(i) => i,
            };
            let Some(mut n) = self.nodes[id as usize].take() else {
                self.step += 1;
                continue;
            };
            let done = match s {
                Step::Mute(_) => {
                    n.outputs.iter_mut().for_each(|b| b.reset(1));
                    true
                }
                Step::DelayOut(_) => {
                    let t = self.now();
                    self.fill_param(&mut n.params[0], t);
                    delay_out(&mut n, self.rate, true);
                    true
                }
                _ => self.process(id, &mut n),
            };
            self.nodes[id as usize] = Some(n);
            if !done {
                return Err(Waiting(id));
            }
            self.step += 1;
        }
        self.step = 0;
        self.frames += QUANTUM as u64;
        Ok(())
    }

    pub fn output(&self) -> &Bus {
        &self.nodes[DESTINATION as usize].as_ref().unwrap().outputs[0]
    }

    /// The samples `from..to` of this quantum in which a source plays.
    fn span(&self, times: &Times, t: f64) -> Option<(usize, usize)> {
        let start = times.start.filter(|_| !times.ended)?;
        let frame = |s: f64| ((s - t) * self.rate as f64 - 1e-6).ceil().clamp(0.0, QUANTUM as f64) as usize;
        let (a, b) = (frame(start), frame(times.stop));
        (a < b).then_some((a, b))
    }

    /// False: the node waits for its script.
    fn process(&mut self, id: u32, n: &mut Node) -> bool {
        let t = self.now();
        let rate = self.rate;
        let mut steady = true;
        for p in &mut n.params {
            steady &= self.fill_param(p, t);
        }
        let mut x = Bus::new(1);
        if n.inputs.len() == 1 {
            self.gather(&n.inputs[0], n.count, n.mode, n.speakers, &mut x);
        }
        // A source that has played its part.
        if let Some(times) = n.times() {
            let over = times.start.is_some() && !times.ended && times.stop <= t;
            if over {
                times.ended = true;
                self.ended.push(id);
            }
            if !times.playing() {
                n.outputs[0].reset(1);
                return true;
            }
        }
        if matches!(n.kind, Kind::Delay { .. }) {
            delay_in(n, &x);
            delay_out(n, rate, false);
            return true;
        }
        let Node { kind, params, inputs, outputs, count, mode, speakers, .. } = n;
        match kind {
            Kind::Delay { .. } => {}
            Kind::Destination => {
                std::mem::swap(&mut outputs[0], &mut x);
            }
            Kind::Gain => {
                let g = &params[0].out;
                outputs[0].copy(&x);
                if steady && g[0] == 0.0 {
                    let n = x.ch.len();
                    outputs[0].reset(n);
                } else if !x.silent {
                    outputs[0].ch.iter_mut().for_each(|c| c.iter_mut().zip(g).for_each(|(v, g)| *v *= g));
                }
            }
            Kind::Biquad { filter, state } => {
                state.resize(x.ch.len(), [0.0; 4]);
                let ringing = state.iter().flatten().any(|v| v.abs() > 1e-10);
                if x.silent && !ringing {
                    outputs[0].reset(x.ch.len());
                    state.fill([0.0; 4]);
                    return true;
                }
                let at = |i: usize| {
                    let p = |k: usize| params[k].out[i] as f64;
                    dsp::biquad(*filter, p(0) * 2f64.powf(p(1) / 1200.0), p(2), p(3), rate as f64)
                };
                let mut c = at(0);
                let o = &mut outputs[0];
                o.reset(x.ch.len());
                o.silent = false;
                for i in 0..QUANTUM {
                    if !steady && i > 0 {
                        c = at(i);
                    }
                    for (ch, s) in state.iter_mut().enumerate() {
                        let v = x.ch[ch][i] as f64;
                        let y = c[0] * v + c[1] * s[0] + c[2] * s[1] - c[3] * s[2] - c[4] * s[3];
                        let y = if y.is_finite() { y } else { 0.0 };
                        *s = [v, s[0], y, s[2]];
                        o.ch[ch][i] = y as f32;
                    }
                }
            }
            Kind::Iir { b, a, state } => {
                let order = b.len().max(a.len());
                state.resize(x.ch.len(), vec![0.0; order]);
                let o = &mut outputs[0];
                o.reset(x.ch.len());
                if x.silent && state.iter().flatten().all(|v| v.abs() < 1e-10) {
                    return true;
                }
                o.silent = false;
                let c = |v: &[f64], i: usize| v.get(i).copied().unwrap_or(0.0);
                for (ch, s) in state.iter_mut().enumerate() {
                    for i in 0..QUANTUM {
                        let v = x.ch[ch][i] as f64;
                        let y = c(b, 0) * v + s[0];
                        for k in 1..order {
                            s[k - 1] = c(b, k) * v - c(a, k) * y + if k + 1 < order { s[k] } else { 0.0 };
                        }
                        if order == 1 {
                            s[0] = 0.0;
                        }
                        o.ch[ch][i] = y as f32;
                    }
                }
            }
            Kind::Oscillator { wave, phase, times } => {
                let o = &mut outputs[0];
                o.reset(1);
                let Some((from, to)) = self.span(times, t) else { return true };
                o.silent = false;
                let freq = |i: usize| params[0].out[i] * 2f32.powf(params[1].out[i] / 1200.0);
                let mut f = freq(0);
                let mut table = wave.as_ref().map(|w| w.table(Wave::pick(f, rate)));
                for i in from..to {
                    if !steady {
                        f = freq(i);
                        table = wave.as_ref().map(|w| w.table(Wave::pick(f, rate)));
                    }
                    o.ch[0][i] = match table {
                        None => (*phase * std::f64::consts::TAU).sin() as f32,
                        Some(t) => Wave::read(t, *phase),
                    };
                    *phase = (*phase + (f / rate) as f64).rem_euclid(1.0);
                }
            }
            Kind::Constant { times } => {
                let o = &mut outputs[0];
                o.reset(1);
                let Some((from, to)) = self.span(times, t) else { return true };
                o.silent = false;
                o.ch[0][from..to].copy_from_slice(&params[0].out[from..to]);
            }
            Kind::Player { sound, times, pos, left, begun, looping, offset } => {
                let o = &mut outputs[0];
                let Some((from, to)) = self.span(times, t) else {
                    o.reset(1);
                    return true;
                };
                let Some(s) = sound.clone().filter(|s| s.channels.first().is_some_and(|c| !c.is_empty())) else {
                    o.reset(1);
                    times.ended = true;
                    self.ended.push(id);
                    return true;
                };
                o.reset(s.channels.len());
                o.silent = false;
                let len = s.channels[0].len() as f64;
                let speed = params[0].out[0] as f64 * 2f64.powf(params[1].out[0] as f64 / 1200.0);
                let step = speed * (s.rate / rate) as f64;
                let range = looping.map(|(a, b)| {
                    let (a, b) = (a * s.rate as f64, b * s.rate as f64);
                    if a >= 0.0 && b > a && a < len { (a, b.min(len)) } else { (0.0, len) }
                });
                if !*begun {
                    *begun = true;
                    *pos = (*offset * s.rate as f64).clamp(0.0, len);
                    if let Some((a, b)) = range {
                        if *pos >= b { *pos = a; }
                    }
                    // Started between two samples.
                    let late = (t + from as f64 / rate as f64 - times.start.unwrap()).clamp(0.0, 1.0 / rate as f64);
                    if late * rate as f64 > 1e-3 { *pos += late * rate as f64 * step; }
                }
                let mut over = false;
                for i in from..to {
                    if let Some((a, b)) = range {
                        if step >= 0.0 && *pos >= b || step < 0.0 && *pos < a {
                            *pos = a + (*pos - a).rem_euclid(b - a);
                        }
                    }
                    if *left <= 0.0 || *pos < 0.0 || *pos >= len {
                        over = true;
                        break;
                    }
                    let k = *pos as usize;
                    let f = (*pos - k as f64) as f32;
                    let next = match range {
                        Some((a, b)) if k + 1 >= b as usize => a as usize,
                        _ => k + 1,
                    };
                    for (o, c) in o.ch.iter_mut().zip(&s.channels) {
                        o[i] = c[k] + if f > 0.0 { (c.get(next).unwrap_or(&0.0) - c[k]) * f } else { 0.0 };
                    }
                    *pos += step;
                    // `duration` counts seconds of the sound, not of the clock.
                    *left -= step.abs() / s.rate as f64;
                }
                if over {
                    times.ended = true;
                    self.ended.push(id);
                }
            }
            Kind::Panner(p) => {
                let v = |l: &[Param], k: usize| -> V3 { [l[k].out[0], l[k + 1].out[0], l[k + 2].out[0]] };
                let l = &self.listener.params;
                let (here, fwd, up) = (v(l, 0), v(l, 3), v(l, 6));
                let (src, dir) = (v(params, 0), v(params, 3));
                let to = [src[0] - here[0], src[1] - here[1], src[2] - here[2]];
                let d = dot(to, to).sqrt();
                let gains = p.gains(to, d, fwd, up, dir);
                let last = p.last.replace(gains).unwrap_or(gains);
                pan(&x, &mut outputs[0], |i| {
                    let f = (i + 1) as f32 / QUANTUM as f32;
                    // Two gains per side: azimuth and distance, already
                    // folded by the caller.
                    (last[0] + (gains[0] - last[0]) * f, last[1] + (gains[1] - last[1]) * f)
                });
            }
            Kind::StereoPanner => {
                let p = &params[0].out;
                pan(&x, &mut outputs[0], |i| (p[i], 1.0));
            }
            Kind::Splitter => {
                for (i, o) in outputs.iter_mut().enumerate() {
                    o.reset(1);
                    if let Some(c) = x.ch.get(i).filter(|_| !x.silent) {
                        o.ch[0] = *c;
                        o.silent = false;
                    }
                }
            }
            Kind::Merger => {
                let o = &mut outputs[0];
                o.reset(inputs.len());
                for (i, edges) in inputs.iter().enumerate() {
                    self.gather(edges, 1, CountMode::Explicit, *speakers, &mut x);
                    if !x.silent {
                        o.ch[i] = x.ch[0];
                        o.silent = false;
                    }
                }
            }
            Kind::Convolver { sound, engines, mono, quiet, .. } => {
                *quiet = if x.silent { quiet.saturating_add(QUANTUM) } else { 0 };
                let o = &mut outputs[0];
                let len = sound.as_ref().map_or(0, |s| s.channels.first().map_or(0, Vec::len));
                if engines.is_empty() || *quiet > len + 2 * 2048 {
                    o.reset(1);
                    return true;
                }
                let single = *mono && x.ch.len() == 1;
                o.reset(if single { 1 } else { 2 });
                o.silent = false;
                let right = x.ch.len() - 1;
                engines[0].process(&x.ch[0], &mut o.ch[0]);
                if !single {
                    if engines.len() == 4 {
                        engines[1].process(&x.ch[0], &mut o.ch[1]);
                        engines[2].process(&x.ch[right], &mut o.ch[0]);
                        engines[3].process(&x.ch[right], &mut o.ch[1]);
                    } else {
                        engines[1].process(&x.ch[right], &mut o.ch[1]);
                    }
                }
            }
            Kind::Compressor(c) => c.run(&x, &mut outputs[0], [0, 1, 2, 3, 4].map(|i| params[i].out[0]), rate),
            Kind::Shaper { curve } => {
                outputs[0].copy(&x);
                // Silence may map to something else.
                let zero = |c: &[f32]| c.is_empty() || (c.len() % 2 == 1 && c[c.len() / 2] == 0.0);
                if curve.is_empty() || (x.silent && zero(curve)) {
                    return true;
                }
                outputs[0].silent = false;
                let last = (curve.len() - 1) as f32;
                for v in outputs[0].ch.iter_mut().flatten() {
                    let p = (last / 2.0 * (*v + 1.0)).clamp(0.0, last);
                    let i = p as usize;
                    *v = curve[i] + curve.get(i + 1).map_or(0.0, |b| (b - curve[i]) * (p - i as f32));
                }
            }
            Kind::Analyser { ring, at } => {
                let mut m = Bus::new(1);
                m.mix(&x, true);
                ring[*at..*at + QUANTUM].copy_from_slice(&m.ch[0]);
                *at = (*at + QUANTUM) % LOOKBACK;
                std::mem::swap(&mut outputs[0], &mut x);
            }
            Kind::Script(s) => {
                if s.off {
                    outputs.iter_mut().for_each(|o| o.reset(1));
                    return true;
                }
                let answered = std::mem::take(&mut s.waiting);
                if s.size == QUANTUM {
                    if !answered {
                        let mut w = Work { time: t, input: Vec::new(), params: Vec::new() };
                        for edges in inputs.iter() {
                            self.gather(edges, *count, *mode, *speakers, &mut x);
                            w.input.push(if edges.is_empty() { Vec::new() } else { x.ch.iter().map(|c| c.to_vec()).collect() });
                        }
                        w.params = params.iter().map(|p| if p.out.iter().all(|v| *v == p.out[0]) { vec![p.out[0]] } else { p.out.to_vec() }).collect();
                        if s.work.len() < 4 * LEAD / QUANTUM {
                            s.work.push_back(w);
                        }
                        self.want_script = true;
                        if self.offline {
                            s.waiting = true;
                            return false;
                        }
                        s.at += 1;
                    }
                    // Live, the script gets a head start.
                    let play = self.offline || s.at > LEAD / QUANTUM;
                    let y = if play { s.ready.pop_front() } else { None }.unwrap_or_default();
                    let all = y.len();
                    let mut y = y.into_iter();
                    for (o, &ch) in outputs.iter_mut().zip(&s.outputs) {
                        // 0: as many as the script made.
                        let ch = if ch == 0 { all } else { ch };
                        o.reset(ch);
                        for c in o.ch.iter_mut().take(ch) {
                            if let Some(v) = y.next().filter(|v| v.len() == QUANTUM) {
                                c.copy_from_slice(&v);
                                o.silent = false;
                            }
                        }
                    }
                    return true;
                }
                // ScriptProcessorNode: a block goes out while an earlier plays.
                if answered {
                    return true;
                }
                if s.at == 0 {
                    s.playing = s.ready.pop_front();
                }
                let w = s.filling.get_or_insert_with(|| Work { time: t + s.size as f64 / rate as f64, input: vec![vec![Vec::with_capacity(s.size); *count]], params: Vec::new() });
                for (c, v) in w.input[0].iter_mut().zip(&x.ch) {
                    c.extend_from_slice(v);
                }
                let o = &mut outputs[0];
                o.reset(s.outputs[0]);
                if let Some(y) = &s.playing {
                    for (o, y) in o.ch.iter_mut().zip(y) {
                        if let Some(y) = y.get(s.at..s.at + QUANTUM) {
                            o.copy_from_slice(y);
                        }
                    }
                    o.silent = false;
                }
                s.at += QUANTUM;
                if s.at >= s.size {
                    s.at = 0;
                    if s.work.len() < 4 {
                        s.work.extend(s.filling.take());
                    }
                    s.filling = None;
                    self.want_script = true;
                    s.waiting = self.offline;
                    return !self.offline;
                }
            }
            Kind::Media { tap, frac, playing } => {
                let o = &mut outputs[0];
                o.reset(2);
                let mut q = tap.lock().unwrap_or_else(|e| e.into_inner());
                let step = q.rate as f64 / rate as f64;
                // Wait for a little sound before starting, to survive hiccups.
                if q.rate == 0 || q.samples.len() < if *playing { 2 } else { q.rate as usize / 50 } {
                    *playing = false;
                    return true;
                }
                *playing = true;
                o.silent = false;
                for i in 0..QUANTUM {
                    let (Some(a), Some(b)) = (q.samples.front(), q.samples.get(1)) else { break };
                    for c in 0..2 {
                        o.ch[c][i] = a[c] + (b[c] - a[c]) * *frac as f32;
                    }
                    *frac += step;
                    let whole = (*frac as usize).min(q.samples.len());
                    q.samples.drain(..whole);
                    *frac -= whole as f64;
                }
            }
        }
        true
    }

    /// The last samples an analyser saw, oldest first.
    pub fn looked_at(&mut self, id: u32, size: usize) -> Vec<f32> {
        let Some(Node { kind: Kind::Analyser { ring, at }, .. }) = self.node(id) else { return vec![0.0; size] };
        (0..size.min(LOOKBACK)).map(|i| ring[(*at + LOOKBACK - size + i) % LOOKBACK]).collect()
    }
}

/// How far ahead of the speakers a worklet's script works, in samples.
pub const LEAD: usize = 2048;

fn delay_in(n: &mut Node, x: &Bus) {
    let Kind::Delay { lines, at, size, quiet } = &mut n.kind else { return };
    let size = *size;
    if lines.len() < x.ch.len() {
        lines.resize(x.ch.len(), vec![0.0; size]);
    }
    *quiet = if x.silent { quiet.saturating_add(QUANTUM) } else { 0 };
    for (c, l) in lines.iter_mut().enumerate() {
        l[*at..*at + QUANTUM].copy_from_slice(x.ch.get(c).unwrap_or(&ZERO));
    }
    *at = (*at + QUANTUM) % size;
}

/// `looped`: this quantum's input is not there yet.
fn delay_out(n: &mut Node, rate: f32, looped: bool) {
    let Node { kind: Kind::Delay { lines, at, .. }, params, outputs, .. } = n else { return };
    let o = &mut outputs[0];
    o.reset(lines.len());
    let Some(size) = lines.first().map(Vec::len) else { return };
    o.silent = false;
    for i in 0..QUANTUM {
        let d = params[0].out[i] * rate;
        let d = if looped { d.max(QUANTUM as f32) } else { d };
        let now = if looped { *at + size + i } else { *at + size - QUANTUM + i };
        let (k, f) = (d as usize, d.fract());
        for (o, l) in o.ch.iter_mut().zip(lines.iter()) {
            let a = l[(now - k) % size];
            o[i] = if f > 0.0 { a + (l[(now - k + size - 1) % size] - a) * f } else { a };
        }
    }
}

/// Equal-power panning; `at(i)` gives position (-1..1) and gain.
fn pan(x: &Bus, o: &mut Bus, at: impl Fn(usize) -> (f32, f32)) {
    o.reset(2);
    if x.silent {
        return;
    }
    o.silent = false;
    for i in 0..QUANTUM {
        let (p, g) = at(i);
        let p = p.clamp(-1.0, 1.0);
        if x.ch.len() == 1 {
            let (r, l) = ((p + 1.0) * PI / 4.0).sin_cos();
            o.ch[0][i] = x.ch[0][i] * l * g;
            o.ch[1][i] = x.ch[0][i] * r * g;
        } else {
            let (l, r) = (x.ch[0][i], x.ch[1][i]);
            let (gr, gl) = (if p <= 0.0 { p + 1.0 } else { p } * PI / 2.0).sin_cos();
            (o.ch[0][i], o.ch[1][i]) = if p <= 0.0 { ((l + r * gl) * g, r * gr * g) } else { (l * gl * g, (r + l * gr) * g) };
        }
    }
}

impl Panner {
    /// Position between the ears and loudness.
    fn gains(&self, to: V3, d: f32, fwd: V3, up: V3, dir: V3) -> [f32; 2] {
        let mut azimuth = 0.0;
        let right = unit(cross(fwd, up));
        if d > 0.0 && dot(right, right) > 0.0 {
            let (s, fwd) = (unit(to), unit(fwd));
            let above = cross(right, fwd);
            let h = dot(s, above);
            let flat = unit([s[0] - h * above[0], s[1] - h * above[1], s[2] - h * above[2]]);
            azimuth = dot(flat, right).clamp(-1.0, 1.0).acos().to_degrees();
            if dot(flat, fwd) < 0.0 {
                azimuth = 360.0 - azimuth;
            }
            azimuth = if (0.0..=270.0).contains(&azimuth) { 90.0 - azimuth } else { 450.0 - azimuth };
            // Behind sounds like in front.
            if azimuth < -90.0 {
                azimuth = -180.0 - azimuth;
            } else if azimuth > 90.0 {
                azimuth = 180.0 - azimuth;
            }
        }
        let (r, m, f) = (self.ref_distance, self.max_distance, self.rolloff);
        let near = r.min(m);
        let far = r.max(m);
        let loud = match self.linear {
            0 if near == far => 1.0 - f.clamp(0.0, 1.0),
            0 => 1.0 - f.clamp(0.0, 1.0) * (d.clamp(near, far) - near) / (far - near),
            _ if r == 0.0 => 0.0,
            1 => r / (r + f * (d.max(r) - r)),
            _ => (d.max(r) / r).powf(-f),
        };
        let mut cone = 1.0;
        if dot(dir, dir) > 0.0 && (self.inner < 360.0 || self.outer < 360.0) {
            let angle = dot(unit([-to[0], -to[1], -to[2]]), unit(dir)).clamp(-1.0, 1.0).acos().to_degrees();
            let (i, o) = (self.inner.abs() / 2.0, self.outer.abs() / 2.0);
            cone = if angle <= i {
                1.0
            } else if angle >= o {
                self.outer_gain
            } else {
                1.0 + (self.outer_gain - 1.0) * (angle - i) / (o - i)
            };
        }
        [azimuth / 90.0, loud * cone]
    }
}

impl Compressor {
    /// The envelope follower of the specification.
    fn run(&mut self, x: &Bus, o: &mut Bus, [threshold, knee, ratio, attack, release]: [f32; 5], rate: f32) {
        let db = |v: f32| 10f32.powf(v / 20.0);
        let lead = (rate * 0.006) as usize;
        if self.delay.len() != x.ch.len() || self.delay[0].len() != lead {
            self.delay.resize(x.ch.len(), Vec::new());
            self.delay.iter_mut().for_each(|d| d.resize(lead, 0.0));
            self.at %= lead;
        }
        let quiet = x.silent && self.gain > 0.9999 && self.delay.iter().flatten().all(|v| *v == 0.0);
        o.reset(x.ch.len());
        if quiet {
            self.reduction = 0.0;
            return;
        }
        o.silent = false;
        let (low, high) = (db(threshold), db(threshold + knee));
        // Above the threshold the curve bends until its slope is 1/ratio.
        let bend = |v: f32, k: f32| if v < low { v } else { low + (1.0 - (-k * (v - low)).exp()) / k };
        let k = {
            let (mut a, mut b) = (0.1f32, 10000.0f32);
            let slope = |k: f32| {
                let v2 = high * 1.001;
                let l = |v: f32| 20.0 * v.max(1e-9).log10();
                (l(bend(v2, k)) - l(bend(high, k))) / (l(v2) - l(high))
            };
            for _ in 0..15 {
                let m = (a * b).sqrt();
                if slope(m) < 1.0 / ratio { b = m } else { a = m }
            }
            (a * b).sqrt()
        };
        let top = bend(high, k);
        let curve = |v: f32| if v < high { bend(v, k) } else { top * (v / high).powf(1.0 / ratio) };
        let makeup = (1.0 / curve(1.0)).powf(0.6);
        let attack = attack.max(0.001) * rate;
        let release = release.max(0.001) * rate;
        let meter = 1.0 - (-1.0 / (0.325 * rate)).exp();
        for i in 0..QUANTUM {
            let peak = x.ch.iter().fold(0f32, |m, c| m.max(c[i].abs()));
            let want = if peak < 0.0001 { 1.0 } else { curve(peak) / peak };
            // The detector falls at once and rises within 2.5 ms per 1/e.
            let rise = if want > self.detector {
                let away = (-20.0 * want.max(1e-9).log10()).max(2.0);
                db(away / (0.0025 * rate)) - 1.0
            } else {
                1.0
            };
            self.detector = (self.detector + (want - self.detector) * rise).clamp(0.0, 1.0);
            let target = self.detector.asin() / (PI / 2.0);
            if target < self.gain {
                self.gain += (target - self.gain) * (1.0 - (-1.0 / attack).exp());
            } else {
                // The deeper the reduction, the faster it is let go.
                let depth = (-20.0 * (self.gain / target.max(1e-9)).max(1e-9).log10()).clamp(0.0, 12.0) / 12.0;
                self.gain = (self.gain * db((5.0 + 15.0 * depth) / release)).min(target);
            }
            let g = (PI / 2.0 * self.gain).sin();
            self.meter = if g < self.meter { g } else { self.meter + (g - self.meter) * meter };
            for (c, d) in self.delay.iter_mut().enumerate() {
                o.ch[c][i] = d[self.at] * g * makeup;
                d[self.at] = x.ch[c][i];
            }
            self.at = (self.at + 1) % lead;
        }
        self.reduction = 20.0 * self.meter.max(1e-9).log10();
    }
}

/// The spectrum an AnalyserNode reports, in dB. `smooth` is the previous
/// one (linear), updated.
pub fn spectrum(samples: &[f32], smoothing: f32, smooth: &mut Vec<f32>) -> Vec<f32> {
    let n = samples.len();
    let w = |i: usize| {
        let x = 2.0 * PI * i as f32 / n as f32;
        0.42 - 0.5 * x.cos() + 0.08 * (2.0 * x).cos()
    };
    let mut re: Vec<f32> = samples.iter().enumerate().map(|(i, v)| v * w(i)).collect();
    let mut im = vec![0.0; n];
    Fft::new(n).forward(&mut re, &mut im);
    smooth.resize(n / 2, 0.0);
    smooth
        .iter_mut()
        .enumerate()
        .map(|(k, s)| {
            let m = smoothing * *s + (1.0 - smoothing) * re[k].hypot(im[k]) / n as f32;
            *s = if m.is_finite() { m } else { 0.0 };
            20.0 * s.log10()
        })
        .collect()
}
