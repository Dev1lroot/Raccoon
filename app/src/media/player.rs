// SPDX-License-Identifier: AGPL-3.0-or-later
//! One media element's playback: buffered frames, the clock, and the
//! decoding threads.
//!
//! The content thread owns a [`Player`] and feeds it data (MSE appends or a
//! download). Two threads run while the player exists: video (libvpx or
//! libavcodec → RGBA frames sent straight to the UI) and audio (libopus or
//! libavcodec → ALSA). The
//! audio device paces the clock when there is one; otherwise the system
//! clock does.

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::{c_int, c_long, c_void};
use std::ops::Bound;
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use raccoon_gfx::RgbaImage;

use super::avdec::{self, AvDecoder};
use super::demux::Demux;
use super::libs::{self, Libs};
use super::webm::{Event, Kind};

/// Limits from the render quality setting.
#[derive(Debug, Clone, Copy)]
pub struct Limits {
    /// Largest video height accepted (MediaSource.isTypeSupported).
    pub max_height: u32,
    /// Highest source frame rate accepted.
    pub max_fps: u32,
    /// Frames per second actually drawn (others are decoded and dropped).
    pub display_fps: u32,
    /// Bytes of compressed video / audio kept in memory.
    pub video_bytes: usize,
    pub audio_bytes: usize,
    /// Longer edge of frames sent to the screen.
    pub frame_edge: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Codec {
    Vp8,
    Vp9,
    Opus,
    /// Decoded by libavcodec: "h264", "hevc", "av1", "aac", "mp3",
    /// "vorbis" or "flac".
    Av(&'static str),
    Unsupported,
}

impl Codec {
    /// From a Matroska codec ID or an MP4 sample entry name.
    pub fn from_name(id: &str) -> Codec {
        match id {
            "V_VP8" | "vp08" | "vp8" => Codec::Vp8,
            "V_VP9" | "vp09" | "vp9" => Codec::Vp9,
            "A_OPUS" | "opus" => Codec::Opus,
            "avc1" | "avc3" | "V_MPEG4/ISO/AVC" => Codec::Av("h264"),
            "hvc1" | "hev1" | "V_MPEGH/ISO/HEVC" => Codec::Av("hevc"),
            "av01" | "V_AV1" => Codec::Av("av1"),
            "mp3" | "A_MPEG/L3" => Codec::Av("mp3"),
            "A_VORBIS" => Codec::Av("vorbis"),
            "flac" | "A_FLAC" => Codec::Av("flac"),
            c if c.starts_with("mp4a.40.") || c.starts_with("A_AAC") => Codec::Av("aac"),
            _ => Codec::Unsupported,
        }
    }
}

pub struct Packet {
    pub key: bool,
    /// Presentation time (µs); packets are keyed by decode time.
    pub pts: i64,
    /// Microseconds (estimated when the container has none).
    pub dur: i64,
    pub data: Arc<[u8]>,
}

pub struct Track {
    pub codec: Codec,
    pub codec_name: String,
    /// Codec configuration (avcC, hvcC, AudioSpecificConfig, ...).
    pub extradata: Vec<u8>,
    pub channels: u32,
    pub rate: u32,
    /// Opus samples to drop at the start (OpusHead pre-skip).
    pub pre_skip: u32,
    pub width: u32,
    pub height: u32,
    /// By presentation time (µs). WebM VP8/VP9/Opus store frames in
    /// presentation order, so this is also decode order.
    pub packets: BTreeMap<i64, Packet>,
    pub bytes: usize,
    /// Bumped when the codec changes (decoders are recreated).
    pub codec_gen: u64,
}

impl Track {
    fn new() -> Track {
        Track {
            codec: Codec::Unsupported,
            codec_name: String::new(),
            extradata: Vec::new(),
            channels: 2,
            rate: 48000,
            pre_skip: 0,
            width: 0,
            height: 0,
            packets: BTreeMap::new(),
            bytes: 0,
            codec_gen: 0,
        }
    }

    fn insert(&mut self, ts: i64, p: Packet) {
        self.bytes += p.data.len();
        if let Some(old) = self.packets.insert(ts, p) {
            self.bytes -= old.data.len();
        }
    }

    fn remove_range(&mut self, from: i64, to: i64) {
        let keys: Vec<i64> = self.packets.range(from..to).map(|(k, _)| *k).collect();
        for k in keys {
            if let Some(p) = self.packets.remove(&k) {
                self.bytes -= p.data.len();
            }
        }
    }

    fn end_of(&self, ts: i64, p: &Packet) -> i64 {
        ts + if p.dur > 0 { p.dur } else { 40_000 }
    }

    /// Buffered ranges in µs. Gaps up to 250 ms are bridged.
    pub fn ranges(&self) -> Vec<(i64, i64)> {
        let mut out: Vec<(i64, i64)> = Vec::new();
        for (&ts, p) in &self.packets {
            let end = self.end_of(ts, p);
            match out.last_mut() {
                Some(r) if ts <= r.1 + 250_000 => r.1 = r.1.max(end),
                _ => out.push((ts, end)),
            }
        }
        out
    }

    /// Drop data behind the playhead until under `quota`; returns whether
    /// it fits.
    fn evict(&mut self, now_us: i64, quota: usize, incoming: usize) -> bool {
        if self.bytes + incoming <= quota {
            return true;
        }
        // Keep from the last keyframe at least one second behind the
        // playhead, so short seeks back still work.
        let keep_from = self.packets.range(..=now_us - 1_000_000).rev().find(|(_, p)| p.key).map(|(k, _)| *k);
        if let Some(k) = keep_from {
            self.remove_range(i64::MIN, k);
        }
        self.bytes + incoming <= quota
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Ready {
    Nothing = 0,
    Metadata = 1,
    CurrentData = 2,
    FutureData = 3,
    EnoughData = 4,
}

pub struct State {
    pub video: Option<Track>,
    pub audio: Option<Track>,
    /// Source buffers still to deliver their initialization segment.
    pub awaiting_init: usize,
    pub paused: bool,
    pub stalled: bool,
    pub rate: f64,
    pub volume: f32,
    pub muted: bool,
    clock_base: f64,
    clock_at: Instant,
    pub seek_gen: u64,
    pub seek_target: f64,
    /// A frame for the current seek target was shown (or there is no video).
    pub seek_frame_shown: bool,
    pub eos: bool,
    pub duration: f64,
    pub natural: (u32, u32),
    /// Device pixels available for frames.
    pub target: (u32, u32),
    pub visible: bool,
    pub frames_decoded: u64,
    pub frames_dropped: u64,
    pub error: Option<(u16, String)>,
    pub shutdown: bool,
    pub audio_out: bool,
    /// Bytes received in total (for `progress`).
    pub received: u64,
    /// The download (progressive) asks for a restart from the beginning.
    pub restart_download: bool,
}

impl State {
    pub fn now(&self) -> f64 {
        if self.paused || self.stalled {
            self.clock_base
        } else {
            self.clock_base + self.clock_at.elapsed().as_secs_f64() * self.rate
        }
    }

    fn set_clock(&mut self, t: f64) {
        self.clock_base = t;
        self.clock_at = Instant::now();
    }

    fn tracks(&self) -> impl Iterator<Item = &Track> {
        self.video.iter().chain(self.audio.iter())
    }

    /// Ranges where every track has data (seconds).
    pub fn buffered(&self) -> Vec<(f64, f64)> {
        let mut acc: Option<Vec<(i64, i64)>> = None;
        for t in self.tracks() {
            if t.codec == Codec::Unsupported && t.packets.is_empty() {
                continue;
            }
            let r = t.ranges();
            acc = Some(match acc {
                None => r,
                Some(a) => intersect(&a, &r),
            });
        }
        acc.unwrap_or_default().into_iter().map(|(a, b)| (a as f64 / 1e6, b as f64 / 1e6)).collect()
    }
}

fn intersect(a: &[(i64, i64)], b: &[(i64, i64)]) -> Vec<(i64, i64)> {
    let mut out = Vec::new();
    for &(s1, e1) in a {
        for &(s2, e2) in b {
            let (s, e) = (s1.max(s2), e1.min(e2));
            if s < e {
                out.push((s, e));
            }
        }
    }
    out
}

pub struct Shared {
    pub state: Mutex<State>,
    pub cv: Condvar,
}

impl Shared {
    pub fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// Where decoded frames go: (image key, frame).
pub type FrameSink = Arc<dyn Fn(Arc<str>, Arc<RgbaImage>) + Send + Sync>;

/// What a source buffer feeds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Feed {
    Video,
    Audio,
    /// A whole file (progressive download): every track.
    Both,
    /// A MediaSource buffer carrying audio and video together.
    Muxed,
}

pub struct Source {
    pub feed: Feed,
    pub demux: Demux,
    /// Size of the file being downloaded, if known.
    pub total: Option<u64>,
    pub offset: f64,
    pub got_init: bool,
}

/// What the page should hear about after a poll.
#[derive(Debug, Default)]
pub struct Poll {
    pub events: Vec<&'static str>,
    pub time: f64,
    pub ready: u8,
    pub paused: bool,
    pub seeking: bool,
    pub ended: bool,
    pub duration: f64,
    pub size: (u32, u32),
    pub resized: bool,
}

pub struct Player {
    pub shared: Arc<Shared>,
    pub sources: Vec<Source>,
    pub key: Arc<str>,
    limits: Limits,
    _libs: Arc<Libs>,
    // Event bookkeeping (content thread only).
    ready: Ready,
    seeking: bool,
    ended: bool,
    reported_duration: f64,
    reported_size: (u32, u32),
    last_timeupdate: Instant,
    last_progress: (Instant, u64),
    waiting: bool,
    pub looping: bool,
    progressive: bool,
    /// Events caused by the browser itself (a click on the video).
    queued: Vec<&'static str>,
    /// The last error reported to the page.
    pub last_error: Option<(u16, String)>,
}

impl Drop for Player {
    fn drop(&mut self) {
        let mut s = self.shared.lock();
        s.shutdown = true;
        drop(s);
        self.shared.cv.notify_all();
    }
}

impl Player {
    pub fn new(key: Arc<str>, limits: Limits, frames: FrameSink, visible: bool) -> Player {
        let libs = libs::load();
        let shared = Arc::new(Shared {
            state: Mutex::new(State {
                video: None,
                audio: None,
                awaiting_init: 0,
                paused: true,
                stalled: false,
                rate: 1.0,
                volume: 1.0,
                muted: false,
                clock_base: 0.0,
                clock_at: Instant::now(),
                seek_gen: 0,
                seek_target: 0.0,
                seek_frame_shown: true,
                eos: false,
                duration: f64::NAN,
                natural: (0, 0),
                target: (640, 360),
                visible,
                frames_decoded: 0,
                frames_dropped: 0,
                error: None,
                shutdown: false,
                audio_out: false,
                received: 0,
                restart_download: false,
            }),
            cv: Condvar::new(),
        });
        {
            let (sh, l, k) = (shared.clone(), libs.clone(), key.clone());
            let _ = std::thread::Builder::new()
                .name("raccoon-video".into())
                .stack_size(1 << 20)
                .spawn(move || video_thread(sh, l, k, frames, limits));
        }
        {
            let (sh, l) = (shared.clone(), libs.clone());
            let _ = std::thread::Builder::new()
                .name("raccoon-audio".into())
                .stack_size(1 << 20)
                .spawn(move || audio_thread(sh, l));
        }
        Player {
            shared,
            sources: Vec::new(),
            key,
            limits,
            _libs: libs,
            ready: Ready::Nothing,
            seeking: false,
            ended: false,
            reported_duration: f64::NAN,
            reported_size: (0, 0),
            last_timeupdate: Instant::now(),
            last_progress: (Instant::now(), 0),
            waiting: false,
            looping: false,
            progressive: false,
            queued: Vec::new(),
            last_error: None,
        }
    }

    /// A MediaSource SourceBuffer. Returns its index.
    pub fn add_source(&mut self, feed: Feed) -> usize {
        let mut s = self.shared.lock();
        s.awaiting_init += 1;
        match feed {
            Feed::Video => {
                s.video.get_or_insert_with(Track::new);
            }
            Feed::Audio => {
                s.audio.get_or_insert_with(Track::new);
            }
            Feed::Both => self.progressive = true,
            Feed::Muxed => {
                s.video.get_or_insert_with(Track::new);
                s.audio.get_or_insert_with(Track::new);
            }
        }
        drop(s);
        self.sources.push(Source {
            feed,
            demux: Demux::new(),
            total: None,
            offset: 0.0,
            got_init: false,
        });
        self.sources.len() - 1
    }

    /// Append bytes to a source. `Err("quota")` when memory is full.
    pub fn append(&mut self, idx: usize, data: &[u8]) -> Result<(), String> {
        let Some(src) = self.sources.get_mut(idx) else {
            return Err("no such source".into());
        };
        feed(&self.shared, &self.limits, src, data).map(|_| ())
    }

    pub fn abort(&mut self, idx: usize) {
        if let Some(s) = self.sources.get_mut(idx) {
            s.demux.reset_parser();
        }
    }

    pub fn set_offset(&mut self, idx: usize, offset: f64) {
        if let Some(s) = self.sources.get_mut(idx) {
            s.offset = offset;
        }
    }

    pub fn remove(&mut self, idx: usize, start: f64, end: f64) {
        let Some(src) = self.sources.get(idx) else { return };
        let (a, b) = ((start * 1e6) as i64, if end.is_finite() { (end * 1e6) as i64 } else { i64::MAX });
        let mut s = self.shared.lock();
        match src.feed {
            Feed::Video => s.video.as_mut().map(|t| t.remove_range(a, b)),
            Feed::Audio => s.audio.as_mut().map(|t| t.remove_range(a, b)),
            Feed::Muxed => {
                if let Some(t) = s.video.as_mut() {
                    t.remove_range(a, b);
                }
                s.audio.as_mut().map(|t| t.remove_range(a, b))
            }
            Feed::Both => None,
        };
    }

    pub fn source_buffered(&self, idx: usize) -> Vec<(f64, f64)> {
        let Some(src) = self.sources.get(idx) else { return Vec::new() };
        let s = self.shared.lock();
        let t = match src.feed {
            Feed::Video => s.video.as_ref(),
            Feed::Audio => s.audio.as_ref(),
            Feed::Both | Feed::Muxed => return s.buffered(),
        };
        t.map(|t| t.ranges().into_iter().map(|(a, b)| (a as f64 / 1e6, b as f64 / 1e6)).collect())
            .unwrap_or_default()
    }

    pub fn end_of_stream(&mut self) {
        let mut s = self.shared.lock();
        s.eos = true;
        // The duration becomes the end of the buffered data.
        let end = s.buffered().last().map(|r| r.1).unwrap_or(0.0);
        if s.duration.is_nan() || end > s.duration {
            s.duration = end;
        }
        drop(s);
        self.shared.cv.notify_all();
    }

    pub fn set_duration(&mut self, d: f64) {
        self.shared.lock().duration = d;
    }

    pub fn play(&mut self) {
        let mut s = self.shared.lock();
        if self.ended || (s.eos && s.now() >= s.duration - 0.01) {
            s.seek_gen += 1;
            s.seek_target = 0.0;
            s.seek_frame_shown = s.video.is_none();
            s.set_clock(0.0);
            self.seeking = true;
            self.ended = false;
        }
        if s.paused {
            let t = s.now();
            s.paused = false;
            s.set_clock(t);
        }
        drop(s);
        self.shared.cv.notify_all();
    }

    pub fn pause(&mut self) {
        let mut s = self.shared.lock();
        let t = s.now();
        s.paused = true;
        s.set_clock(t);
        drop(s);
        self.shared.cv.notify_all();
    }

    pub fn seek(&mut self, t: f64) {
        let mut s = self.shared.lock();
        let t = if s.duration.is_finite() { t.clamp(0.0, s.duration) } else { t.max(0.0) };
        s.seek_gen += 1;
        s.seek_target = t;
        s.seek_frame_shown = s.video.is_none();
        s.set_clock(t);
        if self.progressive {
            let first = s.video.as_ref().or(s.audio.as_ref()).and_then(|tr| tr.packets.keys().next().copied());
            if first.map_or(false, |f| (t * 1e6) as i64 + 100_000 < f) {
                s.restart_download = true;
            }
        }
        self.seeking = true;
        self.ended = false;
        drop(s);
        self.shared.cv.notify_all();
    }

    pub fn time(&self) -> f64 {
        let s = self.shared.lock();
        let t = s.now();
        if s.duration.is_finite() {
            t.min(s.duration)
        } else {
            t
        }
    }

    pub fn set_volume(&mut self, volume: f32, muted: bool) {
        let mut s = self.shared.lock();
        s.volume = volume.clamp(0.0, 1.0);
        s.muted = muted;
    }

    pub fn set_rate(&mut self, rate: f64) {
        let mut s = self.shared.lock();
        let t = s.now();
        // 0 freezes the clock (players set it while they buffer).
        s.rate = if rate <= 0.0 { 0.0 } else { rate.clamp(0.0625, 16.0) };
        s.set_clock(t);
    }

    pub fn set_target(&mut self, w: u32, h: u32, visible: bool) {
        let mut s = self.shared.lock();
        s.target = (w.max(16), h.max(16));
        s.visible = visible;
    }

    pub fn stats(&self) -> (u64, u64) {
        let s = self.shared.lock();
        (s.frames_decoded, s.frames_dropped)
    }

    pub fn error(&self) -> Option<(u16, String)> {
        self.shared.lock().error.clone()
    }

    /// Advance the element's state machine; called by the content thread
    /// every ~100 ms while the element exists.
    pub fn queue(&mut self, ev: &'static str) {
        self.queued.push(ev);
    }

    pub fn poll(&mut self) -> Poll {
        let mut out = Poll::default();
        let mut s = self.shared.lock();
        let mut ev: Vec<&'static str> = std::mem::take(&mut self.queued);
        let now = s.now();
        let have_meta = s.awaiting_init == 0 && s.tracks().any(|t| t.codec != Codec::Unsupported);
        let buffered = s.buffered();
        let t_us = now;
        let ahead = buffered.iter().find(|r| t_us >= r.0 - 0.05 && t_us < r.1).map(|r| r.1 - t_us);
        let at_end = s.eos && s.duration.is_finite() && now >= s.duration - 0.05;
        let ready = if !have_meta {
            Ready::Nothing
        } else if at_end {
            Ready::EnoughData
        } else {
            match ahead {
                None => Ready::Metadata,
                Some(a) if a >= 1.5 || s.eos => Ready::EnoughData,
                Some(a) if a >= 0.3 => Ready::FutureData,
                Some(_) => Ready::CurrentData,
            }
        };
        // Metadata.
        if self.ready == Ready::Nothing && ready >= Ready::Metadata {
            s.natural = s.video.as_ref().map(|v| (v.width, v.height)).unwrap_or((0, 0));
            ev.push("durationchange");
            ev.push("loadedmetadata");
            self.reported_duration = s.duration;
            if s.natural.0 > 0 {
                out.resized = true;
            }
        }
        if !self.reported_duration.is_nan() || !s.duration.is_nan() {
            if self.reported_duration.to_bits() != s.duration.to_bits() && self.ready >= Ready::Metadata {
                ev.push("durationchange");
                self.reported_duration = s.duration;
            }
        }
        if s.natural != self.reported_size && s.natural.0 > 0 {
            if self.reported_size.0 > 0 {
                ev.push("resize");
            }
            self.reported_size = s.natural;
            out.resized = true;
        }
        // Stall / resume the clock.
        let playing = !s.paused && !self.ended;
        if playing && ready <= Ready::CurrentData && have_meta && !at_end {
            if !s.stalled {
                s.set_clock(now);
                s.stalled = true;
            }
            if !self.waiting {
                self.waiting = true;
                ev.push("waiting");
            }
        } else if s.stalled && ready >= Ready::FutureData {
            s.stalled = false;
            s.set_clock(now);
        }
        if self.seeking && ready >= Ready::CurrentData && s.seek_frame_shown {
            self.seeking = false;
            ev.push("seeked");
            ev.push("timeupdate");
        }
        // Ready-state transitions.
        if ready >= Ready::CurrentData && self.ready < Ready::CurrentData {
            ev.push("loadeddata");
        }
        if ready >= Ready::FutureData && self.ready < Ready::FutureData {
            ev.push("canplay");
            if playing {
                ev.push("playing");
                self.waiting = false;
            }
        } else if self.waiting && ready >= Ready::FutureData && playing {
            self.waiting = false;
            ev.push("playing");
        }
        if ready == Ready::EnoughData && self.ready < Ready::EnoughData {
            ev.push("canplaythrough");
        }
        self.ready = ready;
        // Ended.
        if playing && at_end && !self.ended {
            if self.looping {
                s.seek_gen += 1;
                s.seek_target = 0.0;
                s.seek_frame_shown = s.video.is_none();
                s.set_clock(0.0);
                self.seeking = true;
                ev.push("seeking");
            } else {
                self.ended = true;
                let d = s.duration;
                s.paused = true;
                s.set_clock(d);
                ev.push("timeupdate");
                ev.push("pause");
                ev.push("ended");
            }
        }
        if playing && !self.ended && !s.stalled && self.last_timeupdate.elapsed() >= Duration::from_millis(250) {
            self.last_timeupdate = Instant::now();
            ev.push("timeupdate");
        }
        if s.received != self.last_progress.1 && self.last_progress.0.elapsed() >= Duration::from_millis(350) {
            self.last_progress = (Instant::now(), s.received);
            ev.push("progress");
        }
        if let Some((code, msg)) = &s.error {
            if *code != 0 {
                eprintln!("raccoon: media error {code}: {msg}");
                self.last_error = Some((*code, msg.clone()));
                ev.push("error");
                s.error = Some((0, String::new())); // reported
            }
        }
        out.time = if s.duration.is_finite() { s.now().min(s.duration) } else { s.now() };
        out.ready = self.ready as u8;
        out.paused = s.paused;
        out.seeking = self.seeking;
        out.ended = self.ended;
        out.duration = s.duration;
        out.size = s.natural;
        out.events = ev;
        drop(s);
        self.shared.cv.notify_all();
        out
    }
}

// ----------------------------------------------------------------------
// Video
// ----------------------------------------------------------------------

struct VpxDecoder {
    ctx: Box<libs::VpxCtx>,
    libs: Arc<Libs>,
}

impl VpxDecoder {
    fn new(libs: &Arc<Libs>, codec: Codec) -> Result<VpxDecoder, String> {
        let vpx = libs.vpx.as_ref().ok_or("libvpx is not installed")?;
        let mut ctx = Box::new(libs::VpxCtx([0; 128]));
        let threads = std::thread::available_parallelism().map_or(1, |n| n.get()).min(4) as u32;
        let cfg = libs::VpxDecCfg { threads, w: 0, h: 0 };
        // SAFETY: ctx is zeroed storage larger than vpx_codec_ctx_t; the
        // interface pointer comes from the same library.
        let r = unsafe {
            let iface = if codec == Codec::Vp8 { (vpx.vp8_dx)() } else { (vpx.vp9_dx)() };
            (vpx.dec_init_ver)(&mut *ctx, iface, &cfg, 0, libs::VPX_DECODER_ABI)
        };
        if r != libs::VPX_CODEC_OK {
            return Err(format!("libvpx: {}", vpx.error(r)));
        }
        Ok(VpxDecoder { ctx, libs: libs.clone() })
    }

    /// Decode one packet; calls `f` with each output image.
    fn decode(&mut self, data: &[u8], mut f: impl FnMut(&libs::VpxImage)) -> Result<(), String> {
        let vpx = self.libs.vpx.as_ref().unwrap();
        // SAFETY: ctx was initialized by dec_init_ver; data outlives the call.
        unsafe {
            let r = (vpx.decode)(&mut *self.ctx, data.as_ptr(), data.len() as u32, std::ptr::null_mut(), 0);
            if r != libs::VPX_CODEC_OK {
                return Err(format!("libvpx: {}", vpx.error(r)));
            }
            let mut iter: *const c_void = std::ptr::null();
            loop {
                let img = (vpx.get_frame)(&mut *self.ctx, &mut iter);
                if img.is_null() {
                    break;
                }
                f(&*img);
            }
        }
        Ok(())
    }
}

impl Drop for VpxDecoder {
    fn drop(&mut self) {
        if let Some(vpx) = self.libs.vpx.as_ref() {
            // SAFETY: initialized context, destroyed once.
            unsafe {
                (vpx.destroy)(&mut *self.ctx);
            }
        }
    }
}

/// Convert a decoded image to RGBA, scaled (nearest) to `w`×`h`.
fn to_rgba(img: &libs::VpxImage, w: u32, h: u32) -> Option<Vec<u8>> {
    let (iw, ih) = (img.d_w as usize, img.d_h as usize);
    if iw == 0 || ih == 0 || img.fmt & libs::VPX_IMG_FMT_PLANAR == 0 {
        return None;
    }
    let high = img.fmt & libs::VPX_IMG_FMT_HIGHBITDEPTH != 0;
    let shift = if high { img.bit_depth.saturating_sub(8) } else { 0 };
    let bps = if high { 2 } else { 1 };
    let (xs, ys) = (img.x_chroma_shift as usize, img.y_chroma_shift as usize);
    let (_cw, ch) = ((iw + (1 << xs) - 1) >> xs, (ih + (1 << ys) - 1) >> ys);
    // SAFETY: libvpx guarantees each plane holds `rows * stride` bytes.
    let plane = |i: usize, rows: usize| -> Option<&[u8]> {
        let stride = img.stride[i];
        if stride <= 0 || img.planes[i].is_null() {
            return None;
        }
        Some(unsafe { std::slice::from_raw_parts(img.planes[i], stride as usize * rows) })
    };
    let (yp, up, vp) = (plane(0, ih)?, plane(1, ch)?, plane(2, ch)?);
    let (ys_, us_, vs_) = (img.stride[0] as usize, img.stride[1] as usize, img.stride[2] as usize);
    let sample = |p: &[u8], stride: usize, x: usize, y: usize| -> i32 {
        if high {
            let o = y * stride + x * 2;
            (u16::from_le_bytes([p[o], p[o + 1]]) >> shift) as i32
        } else {
            p[y * stride + x * bps] as i32
        }
    };
    // BT.709 for HD (and when tagged), BT.601 otherwise; limited range
    // unless tagged full.
    let bt709 = img.cs == 2 || (img.cs == 0 && ih >= 720);
    let full = img.range == 1;
    let (kr, kb) = if bt709 { (0.2126f32, 0.0722f32) } else { (0.299, 0.114) };
    let kg = 1.0 - kr - kb;
    let (ys_scale, c_scale) = if full { (1.0f32, 1.0f32) } else { (255.0 / 219.0, 255.0 / 224.0) };
    let k = |v: f32| (v * 256.0) as i32;
    let cy = k(ys_scale);
    let crv = k(2.0 * (1.0 - kr) * c_scale);
    let cbu = k(2.0 * (1.0 - kb) * c_scale);
    let cgu = k(2.0 * (1.0 - kb) * kb / kg * c_scale);
    let cgv = k(2.0 * (1.0 - kr) * kr / kg * c_scale);
    let y_off = if full { 0 } else { 16 };
    let (w, h) = (w as usize, h as usize);
    let mut out = vec![255u8; w * h * 4];
    let xmap: Vec<usize> = (0..w).map(|x| ((x * 2 + 1) * iw / (w * 2)).min(iw - 1)).collect();
    for y in 0..h {
        let sy = ((y * 2 + 1) * ih / (h * 2)).min(ih - 1);
        let row = &mut out[y * w * 4..(y + 1) * w * 4];
        for (x, &sx) in xmap.iter().enumerate() {
            let yy = (sample(yp, ys_, sx, sy) - y_off) * cy;
            let u = sample(up, us_, sx >> xs, sy >> ys) - 128;
            let v = sample(vp, vs_, sx >> xs, sy >> ys) - 128;
            let r = (yy + crv * v) >> 8;
            let g = (yy - cgu * u - cgv * v) >> 8;
            let b = (yy + cbu * u) >> 8;
            let o = x * 4;
            row[o] = r.clamp(0, 255) as u8;
            row[o + 1] = g.clamp(0, 255) as u8;
            row[o + 2] = b.clamp(0, 255) as u8;
        }
    }
    Some(out)
}

/// Next packet to decode after `last` (or the keyframe to start from).
fn next_packet(t: &Track, last: Option<i64>, start_us: i64) -> Option<(i64, i64, bool, Arc<[u8]>)> {
    let found = match last {
        Some(l) => t.packets.range((Bound::Excluded(l), Bound::Unbounded)).next(),
        None => t
            .packets
            .range(..=start_us)
            .rev()
            .find(|(_, p)| p.key)
            .or_else(|| t.packets.range(start_us..).find(|(_, p)| p.key)),
    };
    found.map(|(k, p)| (*k, p.pts, p.key, p.data.clone()))
}

enum VideoDec {
    Vpx(VpxDecoder),
    Av(AvDecoder),
}

/// Convert an 8-bit libavcodec picture to RGBA, scaled (nearest) to `w`×`h`.
fn picture_to_rgba(pic: &avdec::Picture, w: u32, h: u32) -> Vec<u8> {
    let (iw, ih) = (pic.width, pic.height);
    let bt709 = ih >= 720;
    let full = pic.full_range;
    let (kr, kb) = if bt709 { (0.2126f32, 0.0722f32) } else { (0.299, 0.114) };
    let kg = 1.0 - kr - kb;
    let (ys_scale, c_scale) = if full { (1.0f32, 1.0f32) } else { (255.0 / 219.0, 255.0 / 224.0) };
    let k = |v: f32| (v * 256.0) as i32;
    let cy = k(ys_scale);
    let crv = k(2.0 * (1.0 - kr) * c_scale);
    let cbu = k(2.0 * (1.0 - kb) * c_scale);
    let cgu = k(2.0 * (1.0 - kb) * kb / kg * c_scale);
    let cgv = k(2.0 * (1.0 - kr) * kr / kg * c_scale);
    let y_off = if full { 0 } else { 16 };
    let (w, h) = (w as usize, h as usize);
    let mut out = vec![255u8; w * h * 4];
    let [yp, up, vp] = pic.planes;
    let [ys_, us_, vs_] = pic.strides;
    let (xs, ys) = (pic.xs, pic.ys);
    let xmap: Vec<usize> = (0..w).map(|x| ((x * 2 + 1) * iw / (w * 2)).min(iw - 1)).collect();
    for y in 0..h {
        let sy = ((y * 2 + 1) * ih / (h * 2)).min(ih - 1);
        let (yrow, urow, vrow) = (&yp[sy * ys_..], &up[(sy >> ys) * us_..], &vp[(sy >> ys) * vs_..]);
        let row = &mut out[y * w * 4..(y + 1) * w * 4];
        for (x, &sx) in xmap.iter().enumerate() {
            let yy = (yrow[sx] as i32 - y_off) * cy;
            let u = urow[sx >> xs] as i32 - 128;
            let v = vrow[sx >> xs] as i32 - 128;
            let o = x * 4;
            row[o] = ((yy + crv * v) >> 8).clamp(0, 255) as u8;
            row[o + 1] = ((yy - cgu * u - cgv * v) >> 8).clamp(0, 255) as u8;
            row[o + 2] = ((yy + cbu * u) >> 8).clamp(0, 255) as u8;
        }
    }
    out
}

fn video_thread(shared: Arc<Shared>, libs: Arc<Libs>, key: Arc<str>, frames: FrameSink, limits: Limits) {
    let mut dec: Option<VideoDec> = None;
    let mut dec_gen = 0u64;
    let mut last: Option<i64> = None;
    let mut seen_seek = u64::MAX;
    let mut need_key = true;
    // Presentation times of packets sent to the decoder and not yet output
    // (decoders output in presentation order, B-frames included).
    let mut pending: BTreeSet<i64> = BTreeSet::new();
    let mut last_present = Instant::now() - Duration::from_secs(1);
    let min_gap = Duration::from_millis(1000 / limits.display_fps.max(1) as u64);
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get()).min(4) as u32;
    let mut s = shared.lock();
    loop {
        if s.shutdown {
            return;
        }
        if s.seek_gen != seen_seek {
            seen_seek = s.seek_gen;
            last = None;
            need_key = true;
            pending.clear();
            if let Some(VideoDec::Av(d)) = dec.as_mut() {
                d.flush();
            }
        }
        let Some(track) = s.video.as_ref() else {
            s = shared.cv.wait_timeout(s, Duration::from_millis(200)).unwrap_or_else(|e| e.into_inner()).0;
            continue;
        };
        if track.codec == Codec::Unsupported {
            s = shared.cv.wait_timeout(s, Duration::from_millis(200)).unwrap_or_else(|e| e.into_inner()).0;
            continue;
        }
        if dec.is_none() || dec_gen != track.codec_gen {
            let made = match track.codec {
                Codec::Vp8 | Codec::Vp9 => VpxDecoder::new(&libs, track.codec).map(VideoDec::Vpx),
                Codec::Av(name) => AvDecoder::new(name, &track.extradata, false, threads).map(VideoDec::Av),
                _ => Err(format!("{} is not a video codec", track.codec_name)),
            };
            match made {
                Ok(d) => {
                    dec = Some(d);
                    dec_gen = track.codec_gen;
                    need_key = true;
                    last = None;
                    pending.clear();
                }
                Err(e) => {
                    s.error = Some((4, e));
                    s.video.as_mut().unwrap().codec = Codec::Unsupported;
                    continue;
                }
            }
        }
        let target_us = (s.seek_target * 1e6) as i64;
        let Some((ts, pkt_pts, is_key, data)) = next_packet(track, last, target_us) else {
            s = shared.cv.wait_timeout(s, Duration::from_millis(100)).unwrap_or_else(|e| e.into_inner()).0;
            continue;
        };
        if need_key && !is_key {
            last = Some(ts);
            continue;
        }
        need_key = false;
        last = Some(ts);
        let gen = s.seek_gen;
        let pkt_catching_up = !s.seek_frame_shown && pkt_pts + 1000 < target_us;
        let (tw, th) = s.target;
        let visible = s.visible;
        let lateness = s.now() - pkt_pts as f64 / 1e6;
        drop(s);

        // Decode outside the lock.
        let skip_convert = pkt_catching_up || !visible || (lateness > 0.1 && last_present.elapsed() < Duration::from_millis(500));
        pending.insert(pkt_pts);
        while pending.len() > 32 {
            pending.pop_first();
        }
        let edge = limits.frame_edge.min(raccoon_gfx::quality::atlas_size() / 2);
        let fit = |iw: u32, ih: u32| -> (u32, u32) {
            let k = (tw as f32 / iw as f32).min(th as f32 / ih as f32).min(edge as f32 / iw.max(ih) as f32).min(1.0);
            (((iw as f32 * k) as u32).max(2), ((ih as f32 * k) as u32).max(2))
        };
        // (pts, pixels, w, h, natural size); empty pixels: not converted.
        let mut decoded: Option<(i64, Vec<u8>, u32, u32, (u32, u32))> = None;
        let mut fail: Option<String> = None;
        match dec.as_mut() {
            Some(VideoDec::Vpx(d)) => {
                if let Err(e) = d.decode(&data, |img| {
                    let pts = pending.pop_first().unwrap_or(pkt_pts);
                    let nat = (img.d_w, img.d_h);
                    if skip_convert {
                        decoded = Some((pts, Vec::new(), 0, 0, nat));
                        return;
                    }
                    let (w, h) = fit(img.d_w.max(1), img.d_h.max(1));
                    if let Some(px) = to_rgba(img, w, h) {
                        decoded = Some((pts, px, w, h, nat));
                    }
                }) {
                    fail = Some(e);
                }
            }
            Some(VideoDec::Av(d)) => {
                for _ in 0..3 {
                    let sent = match d.send(&data) {
                        Ok(sent) => sent,
                        Err(e) => {
                            fail = Some(e);
                            break;
                        }
                    };
                    while d.receive() {
                        let pts = pending.pop_first().unwrap_or(pkt_pts);
                        let Some(pic) = d.picture() else {
                            fail = Some("unsupported picture format (10-bit?)".into());
                            continue;
                        };
                        let nat = (pic.width as u32, pic.height as u32);
                        if skip_convert {
                            decoded = Some((pts, Vec::new(), 0, 0, nat));
                            continue;
                        }
                        let (w, h) = fit(nat.0.max(1), nat.1.max(1));
                        decoded = Some((pts, picture_to_rgba(&pic, w, h), w, h, nat));
                    }
                    if sent {
                        break;
                    }
                }
            }
            None => {}
        }
        s = shared.lock();
        if let Some(e) = fail {
            eprintln!("raccoon: video decode error: {e}");
            s.frames_dropped += 1;
            need_key = true;
            pending.clear();
            continue;
        }
        let Some((pts_us, px, w, h, natural)) = decoded else { continue };
        s.frames_decoded += 1;
        if natural.0 > 0 {
            s.natural = natural;
        }
        if !s.seek_frame_shown && pts_us + 1000 < target_us {
            continue; // catching up to a seek target
        }
        if px.is_empty() {
            s.frames_dropped += 1;
            if !s.seek_frame_shown && s.seek_gen == gen && !visible {
                // Hidden: count the seek frame as shown.
                s.seek_frame_shown = true;
            }
            continue;
        }
        // Wait for the frame's time (the first frame after a seek shows at once).
        let pts = pts_us as f64 / 1e6;
        let first = !s.seek_frame_shown;
        if !first {
            loop {
                if s.shutdown || s.seek_gen != gen {
                    break;
                }
                let d = pts - s.now();
                if d <= 0.004 {
                    break;
                }
                let wait = if s.paused || s.stalled {
                    Duration::from_millis(100)
                } else {
                    Duration::from_secs_f64(d.min(0.1))
                };
                s = shared.cv.wait_timeout(s, wait).unwrap_or_else(|e| e.into_inner()).0;
            }
            if s.shutdown {
                return;
            }
            if s.seek_gen != gen {
                continue;
            }
            if last_present.elapsed() < min_gap && s.now() - pts < 0.5 {
                s.frames_dropped += 1;
                continue;
            }
        }
        s.seek_frame_shown = true;
        last_present = Instant::now();
        drop(s);
        let nat = (natural.0 as f32, natural.1 as f32);
        frames(
            key.clone(),
            Arc::new(RgbaImage {
                width: w,
                height: h,
                natural: nat,
                pixels: px,
            }),
        );
        s = shared.lock();
    }
}

// ----------------------------------------------------------------------
// Audio
// ----------------------------------------------------------------------

struct OpusDecoder {
    st: *mut c_void,
    libs: Arc<Libs>,
    channels: usize,
}

// SAFETY: the decoder state is used by one thread at a time.
unsafe impl Send for OpusDecoder {}

impl OpusDecoder {
    fn new(libs: &Arc<Libs>, channels: u32) -> Result<OpusDecoder, String> {
        let opus = libs.opus.as_ref().ok_or("libopus is not installed")?;
        let channels = channels.clamp(1, 2);
        let mut err: c_int = 0;
        // SAFETY: plain constructor call.
        let st = unsafe { (opus.decoder_create)(48000, channels as c_int, &mut err) };
        if st.is_null() || err != 0 {
            return Err(format!("libopus error {err}"));
        }
        Ok(OpusDecoder {
            st,
            libs: libs.clone(),
            channels: channels as usize,
        })
    }

    fn decode(&mut self, data: &[u8], out: &mut Vec<f32>) -> usize {
        let opus = self.libs.opus.as_ref().unwrap();
        out.resize(5760 * self.channels, 0.0);
        // SAFETY: `out` holds 120 ms at 48 kHz, the largest Opus packet.
        let n = unsafe { (opus.decode_float)(self.st, data.as_ptr(), data.len() as i32, out.as_mut_ptr(), 5760, 0) };
        let n = n.max(0) as usize;
        out.truncate(n * self.channels);
        n
    }
}

impl Drop for OpusDecoder {
    fn drop(&mut self) {
        if let Some(opus) = self.libs.opus.as_ref() {
            // SAFETY: created by opus_decoder_create, destroyed once.
            unsafe { (opus.decoder_destroy)(self.st) };
        }
    }
}

struct Pcm {
    h: *mut c_void,
    libs: Arc<Libs>,
    channels: usize,
    rate: u32,
}

unsafe impl Send for Pcm {}

impl Pcm {
    fn open(libs: &Arc<Libs>, channels: usize, rate: u32) -> Option<Pcm> {
        let alsa = libs.alsa.as_ref()?;
        let dev = std::env::var("RACCOON_AUDIO_DEVICE").unwrap_or_else(|_| "default".into());
        let dev = std::ffi::CString::new(dev).ok()?;
        let mut h: *mut c_void = std::ptr::null_mut();
        // SAFETY: standard ALSA open/configure sequence.
        unsafe {
            if (alsa.open)(&mut h, dev.as_ptr(), libs::SND_PCM_STREAM_PLAYBACK, 0) < 0 || h.is_null() {
                return None;
            }
            if (alsa.set_params)(
                h,
                libs::SND_PCM_FORMAT_S16_LE,
                libs::SND_PCM_ACCESS_RW_INTERLEAVED,
                channels as u32,
                rate,
                1,
                150_000,
            ) < 0
            {
                (alsa.close)(h);
                return None;
            }
        }
        Some(Pcm {
            h,
            libs: libs.clone(),
            channels,
            rate,
        })
    }

    fn write(&mut self, samples: &[i16]) {
        let alsa = self.libs.alsa.as_ref().unwrap();
        let mut off = 0;
        let frames = samples.len() / self.channels;
        while off < frames {
            // SAFETY: the buffer holds `frames - off` interleaved frames.
            let r = unsafe { (alsa.writei)(self.h, samples[off * self.channels..].as_ptr() as *const c_void, (frames - off) as _) };
            if r < 0 {
                // SAFETY: recover from underrun/suspend.
                if unsafe { (alsa.recover)(self.h, r as c_int, 1) } < 0 {
                    return;
                }
            } else {
                off += r as usize;
            }
        }
    }

    /// Frames queued in the device.
    fn delay(&mut self) -> i64 {
        let alsa = self.libs.alsa.as_ref().unwrap();
        let mut d: c_long = 0;
        // SAFETY: plain query.
        if unsafe { (alsa.delay)(self.h, &mut d) } < 0 {
            return 0;
        }
        d as i64
    }

    fn flush(&mut self) {
        let alsa = self.libs.alsa.as_ref().unwrap();
        // SAFETY: drop pending frames, then make the device writable again.
        unsafe {
            (alsa.drop)(self.h);
            (alsa.prepare)(self.h);
        }
    }
}

impl Drop for Pcm {
    fn drop(&mut self) {
        if let Some(alsa) = self.libs.alsa.as_ref() {
            // SAFETY: opened handle, closed once.
            unsafe {
                (alsa.drop)(self.h);
                (alsa.close)(self.h);
            }
        }
    }
}

enum AudioDec {
    Opus(OpusDecoder),
    Av(AvDecoder),
}

impl AudioDec {
    /// Decode a packet to interleaved float at `out_ch` channels (into
    /// `out`, replacing it). Returns (samples per channel, sample rate).
    fn decode(&mut self, data: &[u8], in_ch: usize, out_ch: usize, out: &mut Vec<f32>) -> (usize, u32) {
        match self {
            AudioDec::Opus(d) => (d.decode(data, out), 48000),
            AudioDec::Av(d) => {
                out.clear();
                let mut n = 0;
                for _ in 0..3 {
                    let sent = match d.send(data) {
                        Ok(s) => s,
                        Err(e) => {
                            eprintln!("raccoon: audio decode error: {e}");
                            break;
                        }
                    };
                    while d.receive() {
                        n += d.audio(in_ch, out_ch, out);
                    }
                    if sent {
                        break;
                    }
                }
                (n, d.sample_rate())
            }
        }
    }
}

fn audio_thread(shared: Arc<Shared>, libs: Arc<Libs>) {
    let mut dec: Option<AudioDec> = None;
    let mut pcm: Option<Pcm> = None;
    let mut pcm_failed = false;
    let mut dec_gen = 0u64;
    let mut last: Option<i64> = None;
    let mut seen_seek = u64::MAX;
    let mut was_running = false;
    let mut skip_samples = 0usize;
    let mut buf: Vec<f32> = Vec::new();
    let mut pcm16: Vec<i16> = Vec::new();
    let mut last_sync = Instant::now();
    // Output rate of the current decoder (known after its first packet).
    let mut rate = 48000u32;
    let mut s = shared.lock();
    loop {
        if s.shutdown {
            return;
        }
        let running = !s.paused && !s.stalled;
        if s.seek_gen != seen_seek || (running && !was_running) {
            // Seek, or resume: restart output at the clock.
            seen_seek = s.seek_gen;
            last = None;
            if let Some(p) = pcm.as_mut() {
                p.flush();
            }
            if let Some(AudioDec::Av(d)) = dec.as_mut() {
                d.flush();
            }
        }
        if !running {
            if was_running {
                if let Some(p) = pcm.as_mut() {
                    p.flush();
                }
            }
            was_running = false;
            s = shared.cv.wait_timeout(s, Duration::from_millis(200)).unwrap_or_else(|e| e.into_inner()).0;
            continue;
        }
        was_running = true;
        let Some((codec, track_channels, track_rate, track_gen)) = s
            .audio
            .as_ref()
            .filter(|t| matches!(t.codec, Codec::Opus | Codec::Av(_)))
            .map(|t| (t.codec, t.channels, t.rate, t.codec_gen))
        else {
            s = shared.cv.wait_timeout(s, Duration::from_millis(200)).unwrap_or_else(|e| e.into_inner()).0;
            continue;
        };
        let channels = track_channels.clamp(1, 2) as usize;
        if dec.is_none() || dec_gen != track_gen {
            let made = match codec {
                Codec::Opus => OpusDecoder::new(&libs, track_channels).map(AudioDec::Opus),
                Codec::Av(name) => {
                    let extra = s.audio.as_ref().map(|t| t.extradata.clone()).unwrap_or_default();
                    AvDecoder::new(name, &extra, true, 1).map(AudioDec::Av)
                }
                _ => unreachable!(),
            };
            match made {
                Ok(d) => {
                    dec = Some(d);
                    dec_gen = track_gen;
                    rate = if codec == Codec::Opus || track_rate == 0 { 48000 } else { track_rate };
                }
                Err(e) => {
                    s.error = Some((4, e));
                    s.audio.as_mut().unwrap().codec = Codec::Unsupported;
                    continue;
                }
            }
        }
        if pcm.as_ref().map_or(true, |p| p.channels != channels || p.rate != rate) && !pcm_failed {
            drop(pcm.take());
            pcm = Pcm::open(&libs, channels, rate);
            pcm_failed = pcm.is_none();
            s.audio_out = pcm.is_some();
            if pcm_failed {
                eprintln!("raccoon: no audio output (ALSA); playing without sound");
            }
        }
        if pcm.is_none() {
            s = shared.cv.wait_timeout(s, Duration::from_millis(500)).unwrap_or_else(|e| e.into_inner()).0;
            continue;
        }
        let now_us = (s.now() * 1e6) as i64;
        let track = s.audio.as_ref().unwrap();
        let found = match last {
            Some(l) => track.packets.range((Bound::Excluded(l), Bound::Unbounded)).next(),
            None => track.packets.range(..=now_us).next_back().or_else(|| track.packets.range(now_us..).next()),
        };
        let Some((&ts, p)) = found else {
            s = shared.cv.wait_timeout(s, Duration::from_millis(50)).unwrap_or_else(|e| e.into_inner()).0;
            continue;
        };
        // Stay at most half a second ahead of the clock (a device that
        // swallows samples instantly must not run the clock away).
        let lead = ts as f64 / 1e6 - s.now();
        if last.is_some() && lead > 0.5 {
            let wait = Duration::from_secs_f64((lead - 0.3).min(0.2));
            s = shared.cv.wait_timeout(s, wait).unwrap_or_else(|e| e.into_inner()).0;
            continue;
        }
        let data = p.data.clone();
        let restart = last.is_none();
        let pre_skip = track.pre_skip as usize;
        last = Some(ts);
        let gain = if s.muted { 0.0 } else { s.volume * s.volume };
        let gen = s.seek_gen;
        drop(s);

        let (n, out_rate) = dec.as_mut().unwrap().decode(&data, track_channels as usize, channels, &mut buf);
        if out_rate > 0 && out_rate != rate {
            // The real rate (e.g. HE-AAC doubles it): reopen the device.
            rate = out_rate;
            drop(pcm.take());
            pcm = Pcm::open(&libs, channels, rate);
            if pcm.is_none() {
                pcm_failed = true;
                s = shared.lock();
                continue;
            }
        }
        if restart {
            // Drop the part of the first packet before the clock.
            skip_samples = (((now_us - ts).max(0) as i128 * rate as i128 / 1_000_000) as usize) * channels;
            if ts == 0 && codec == Codec::Opus {
                skip_samples = skip_samples.max(pre_skip * channels);
            }
        }
        let samples = &buf[skip_samples.min(buf.len())..];
        skip_samples = 0;
        pcm16.clear();
        pcm16.extend(samples.iter().map(|v| (v * gain * 32767.0).clamp(-32768.0, 32767.0) as i16));
        let p = pcm.as_mut().unwrap();
        p.write(&pcm16);
        let delay = p.delay();
        s = shared.lock();
        // Only a device that queues (reports a delay) can pace the clock.
        if s.seek_gen == gen && !s.paused && !s.stalled && s.rate > 0.0 && n > 0 && delay > 0 && last_sync.elapsed() >= Duration::from_millis(500) {
            last_sync = Instant::now();
            // Slave the clock to what the speaker is playing.
            let end = ts as f64 / 1e6 + n as f64 / rate as f64;
            let heard = end - delay as f64 / rate as f64;
            let drift = heard - s.now();
            if drift.abs() > 0.04 && drift.abs() < 0.25 {
                // Nudge, don't jump: half the difference at a time.
                let t = s.now() + drift / 2.0;
                s.set_clock(t);
            }
        }
    }
}

/// Demux `data` into the shared buffers. `Err("quota")` when memory is
/// full; `Ok(Some(offset))` when a progressive download must continue from
/// another file offset.
pub fn feed(shared: &Shared, limits: &Limits, src: &mut Source, data: &[u8]) -> Result<Option<u64>, String> {
    {
        let mut s = shared.lock();
        let now = (s.now() * 1e6) as i64;
        let (vq, aq) = (limits.video_bytes, limits.audio_bytes);
        let fits = match src.feed {
            Feed::Video => s.video.as_mut().map_or(true, |t| t.evict(now, vq, data.len())),
            Feed::Audio => s.audio.as_mut().map_or(true, |t| t.evict(now, aq, data.len())),
            Feed::Both | Feed::Muxed => {
                let a = s.video.as_mut().map_or(true, |t| t.evict(now, vq, data.len()));
                let b = s.audio.as_mut().map_or(true, |t| t.evict(now, aq, 0));
                a && b
            }
        };
        if !fits && src.feed != Feed::Both {
            return Err("quota".into());
        }
    }
    let mut events = Vec::new();
    let r = src.demux.push(data, src.total, &mut events);
    let offset_us = (src.offset * 1e6) as i64;
    let mut s = shared.lock();
    s.received += data.len() as u64;
    let mut jump = None;
    for ev in events {
        match ev {
            Event::Jump(off) => jump = Some(off),
            Event::Header { tracks, duration } => {
                if !src.got_init {
                    src.got_init = true;
                    s.awaiting_init = s.awaiting_init.saturating_sub(1);
                }
                if let Some(d) = duration {
                    if s.duration.is_nan() || src.feed == Feed::Both {
                        s.duration = d;
                    }
                }
                for t in tracks {
                    let want = match (t.kind, src.feed) {
                        (Kind::Video, Feed::Video | Feed::Both | Feed::Muxed) => true,
                        (Kind::Audio, Feed::Audio | Feed::Both | Feed::Muxed) => true,
                        _ => false,
                    };
                    if !want {
                        continue;
                    }
                    let slot = if t.kind == Kind::Video { &mut s.video } else { &mut s.audio };
                    let tr = slot.get_or_insert_with(Track::new);
                    let codec = if t.encoded { Codec::Unsupported } else { Codec::from_name(&t.codec) };
                    if codec != tr.codec {
                        tr.codec = codec;
                        tr.codec_gen += 1;
                    }
                    tr.codec_name = t.codec.clone();
                    if tr.extradata != t.private {
                        tr.extradata = t.private.clone();
                        tr.codec_gen += 1;
                    }
                    if t.kind == Kind::Video {
                        tr.width = t.width;
                        tr.height = t.height;
                    } else {
                        tr.channels = t.channels.max(1);
                        tr.rate = t.rate as u32;
                        if t.private.len() >= 12 && &t.private[..8] == b"OpusHead" {
                            tr.pre_skip = u16::from_le_bytes([t.private[10], t.private[11]]) as u32;
                        }
                    }
                    if codec == Codec::Unsupported && s.error.is_none() {
                        s.error = Some((4, format!("unsupported codec {}", t.codec)));
                    }
                }
            }
            Event::Frame(f) => {
                let kind = src.demux.tracks().iter().find(|t| t.number == f.track).map(|t| t.kind);
                let slot = match (kind, src.feed) {
                    (Some(Kind::Video), Feed::Video | Feed::Both | Feed::Muxed) => &mut s.video,
                    (Some(Kind::Audio), Feed::Audio | Feed::Both | Feed::Muxed) => &mut s.audio,
                    _ => continue,
                };
                if let Some(tr) = slot.as_mut() {
                    tr.insert(
                        f.dts + offset_us,
                        Packet {
                            key: f.key,
                            pts: f.ts + offset_us,
                            dur: f.dur,
                            data: f.data.into(),
                        },
                    );
                }
            }
        }
    }
    if s.eos && src.feed != Feed::Both {
        s.eos = false; // appending reopens the stream
    }
    drop(s);
    shared.cv.notify_all();
    r.map(|_| jump)
}
