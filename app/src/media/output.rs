// SPDX-License-Identifier: AGPL-3.0-or-later
//! Where sound goes: the system's audio output (ALSA, winmm or AAudio,
//! opened only while something plays), or a page's audio graph.

use std::sync::Arc;
use std::time::{Duration, Instant};

use super::libs::Libs;
use crate::audio::graph::TapRef;

pub struct Pcm {
    dev: Dev,
    pub channels: usize,
    pub rate: u32,
}

enum Dev {
    System(system::Device),
    Tap(TapRef),
}

/// Sound kept waiting for a graph, in milliseconds.
const TAP_MS: usize = 120;

impl Pcm {
    /// `latency`: milliseconds of sound the device may hold.
    pub fn open(libs: &Arc<Libs>, channels: usize, rate: u32, latency: u32) -> Option<Pcm> {
        if std::env::var_os("RACCOON_NO_AUDIO").is_some() {
            return None;
        }
        Some(Pcm { dev: Dev::System(system::Device::open(libs, channels, rate, latency)?), channels, rate })
    }

    pub fn tap(t: TapRef, channels: usize, rate: u32) -> Pcm {
        let mut q = t.lock().unwrap_or_else(|e| e.into_inner());
        q.rate = rate;
        q.samples.clear();
        drop(q);
        Pcm { dev: Dev::Tap(t), channels, rate }
    }

    pub fn is_tap(&self) -> bool {
        matches!(self.dev, Dev::Tap(_))
    }

    /// Plays interleaved samples; waits until the device took them.
    pub fn write(&mut self, samples: &[i16]) {
        let t = match &mut self.dev {
            Dev::System(d) => return d.write(samples, self.channels),
            Dev::Tap(t) => t.clone(),
        };
        let room = self.rate as usize * TAP_MS / 1000;
        let start = Instant::now();
        loop {
            let mut q = t.lock().unwrap_or_else(|e| e.into_inner());
            // Nobody may be listening (a suspended graph): let time pass
            // as a speaker would.
            let len = samples.len() / self.channels;
            let late = start.elapsed() >= Duration::from_secs_f64(len as f64 / self.rate as f64);
            if q.samples.len() < room || late {
                let f = |v: i16| v as f32 / 32768.0;
                q.samples.extend(samples.chunks_exact(self.channels).map(|c| [f(c[0]), f(c[self.channels - 1])]));
                let over = q.samples.len().saturating_sub(room * 2);
                q.samples.drain(..over);
                return;
            }
            drop(q);
            std::thread::sleep(Duration::from_millis(4));
        }
    }

    /// Samples written and not yet heard.
    pub fn delay(&mut self) -> i64 {
        match &mut self.dev {
            Dev::System(d) => d.delay(),
            Dev::Tap(t) => t.lock().unwrap_or_else(|e| e.into_inner()).samples.len() as i64,
        }
    }

    /// Forget what has not been heard.
    pub fn flush(&mut self) {
        match &mut self.dev {
            Dev::System(d) => d.flush(),
            Dev::Tap(t) => t.lock().unwrap_or_else(|e| e.into_inner()).samples.clear(),
        }
    }
}

#[cfg(not(any(windows, target_os = "android")))]
mod system {
    use super::super::libs::{self, Libs};
    use std::ffi::{c_int, c_long, c_void};
    use std::sync::Arc;

    pub struct Device {
        h: *mut c_void,
        libs: Arc<Libs>,
    }

    // SAFETY: used by one thread at a time.
    unsafe impl Send for Device {}

    impl Device {
        pub fn open(libs: &Arc<Libs>, channels: usize, rate: u32, latency: u32) -> Option<Device> {
            let alsa = libs.alsa.as_ref()?;
            let dev = std::env::var("RACCOON_AUDIO_DEVICE").unwrap_or_else(|_| "default".into());
            let dev = std::ffi::CString::new(dev).ok()?;
            let mut h: *mut c_void = std::ptr::null_mut();
            // SAFETY: standard ALSA open/configure sequence.
            unsafe {
                if (alsa.open)(&mut h, dev.as_ptr(), libs::SND_PCM_STREAM_PLAYBACK, 0) < 0 || h.is_null() {
                    return None;
                }
                if (alsa.set_params)(h, libs::SND_PCM_FORMAT_S16_LE, libs::SND_PCM_ACCESS_RW_INTERLEAVED, channels as u32, rate, 1, latency * 1000) < 0 {
                    (alsa.close)(h);
                    return None;
                }
            }
            Some(Device { h, libs: libs.clone() })
        }

        pub fn write(&mut self, samples: &[i16], channels: usize) {
            let alsa = self.libs.alsa.as_ref().unwrap();
            let mut off = 0;
            let frames = samples.len() / channels;
            while off < frames {
                // SAFETY: the buffer holds `frames - off` interleaved frames.
                let r = unsafe { (alsa.writei)(self.h, samples[off * channels..].as_ptr() as *const c_void, (frames - off) as _) };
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

        pub fn delay(&mut self) -> i64 {
            let alsa = self.libs.alsa.as_ref().unwrap();
            let mut d: c_long = 0;
            // SAFETY: plain query.
            if unsafe { (alsa.delay)(self.h, &mut d) } < 0 {
                return 0;
            }
            d as i64
        }

        pub fn flush(&mut self) {
            let alsa = self.libs.alsa.as_ref().unwrap();
            // SAFETY: drop pending frames, then make the device writable again.
            unsafe {
                (alsa.drop)(self.h);
                (alsa.prepare)(self.h);
            }
        }
    }

    impl Drop for Device {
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
}

#[cfg(windows)]
mod system {
    use super::super::libs::Libs;
    use libloading::Library;
    use std::ffi::c_void;
    use std::sync::Arc;
    use std::time::Duration;

    /// WAVEHDR
    #[repr(C)]
    struct Header {
        data: *mut i16,
        len: u32,
        recorded: u32,
        user: usize,
        flags: u32,
        loops: u32,
        next: *mut c_void,
        reserved: usize,
    }

    /// WAVEFORMATEX (packed to 2 bytes).
    #[repr(C, packed(2))]
    struct Format {
        tag: u16,
        channels: u16,
        rate: u32,
        pace: u32,
        align: u16,
        bits: u16,
        extra: u16,
    }

    const DONE: u32 = 1;
    const MAPPER: u32 = u32::MAX;

    type Op = unsafe extern "system" fn(*mut c_void) -> u32;
    type HeaderOp = unsafe extern "system" fn(*mut c_void, *mut Header, u32) -> u32;

    pub struct Device {
        h: *mut c_void,
        blocks: Vec<(Box<Header>, Vec<i16>)>,
        /// Samples per block and channel.
        size: usize,
        channels: usize,
        at: usize,
        fill: usize,
        prepare: HeaderOp,
        unprepare: HeaderOp,
        write: HeaderOp,
        reset: Op,
        close: Op,
        _lib: Library,
    }

    // SAFETY: used by one thread at a time.
    unsafe impl Send for Device {}

    const BLOCKS: usize = 8;

    impl Device {
        pub fn open(_: &Arc<Libs>, channels: usize, rate: u32, latency: u32) -> Option<Device> {
            let align = channels as u16 * 2;
            let f = Format { tag: 1, channels: channels as u16, rate, pace: rate * align as u32, align, bits: 16, extra: 0 };
            // SAFETY: the documented signatures of winmm.dll.
            unsafe {
                let lib = Library::new("winmm.dll").ok()?;
                let open: unsafe extern "system" fn(*mut *mut c_void, u32, *const Format, usize, usize, u32) -> u32 = *lib.get(b"waveOutOpen\0").ok()?;
                let mut h = std::ptr::null_mut();
                let mut d = Device {
                    h: std::ptr::null_mut(),
                    blocks: Vec::new(),
                    size: (rate as usize * latency as usize / 1000 / BLOCKS).max(64),
                    channels,
                    at: 0,
                    fill: 0,
                    prepare: *lib.get(b"waveOutPrepareHeader\0").ok()?,
                    unprepare: *lib.get(b"waveOutUnprepareHeader\0").ok()?,
                    write: *lib.get(b"waveOutWrite\0").ok()?,
                    reset: *lib.get(b"waveOutReset\0").ok()?,
                    close: *lib.get(b"waveOutClose\0").ok()?,
                    _lib: lib,
                };
                if open(&mut h, MAPPER, &f, 0, 0, 0) != 0 {
                    return None;
                }
                d.h = h;
                for _ in 0..BLOCKS {
                    let mut data = vec![0i16; d.size * channels];
                    let mut head = Box::new(Header { data: data.as_mut_ptr(), len: data.len() as u32 * 2, recorded: 0, user: 0, flags: 0, loops: 0, next: std::ptr::null_mut(), reserved: 0 });
                    if (d.prepare)(h, &mut *head, std::mem::size_of::<Header>() as u32) != 0 {
                        return None;
                    }
                    // Free to fill.
                    head.flags |= DONE;
                    d.blocks.push((head, data));
                }
                Some(d)
            }
        }

        fn free(&self, i: usize) -> bool {
            // SAFETY: winmm sets the flag from its own thread.
            unsafe { std::ptr::read_volatile(&self.blocks[i].0.flags) & DONE != 0 }
        }

        pub fn write(&mut self, mut samples: &[i16], _channels: usize) {
            while !samples.is_empty() {
                for _ in 0..500 {
                    if self.free(self.at) {
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(2));
                }
                if !self.free(self.at) {
                    return; // the device is gone
                }
                let (head, data) = &mut self.blocks[self.at];
                let n = samples.len().min(data.len() - self.fill);
                data[self.fill..self.fill + n].copy_from_slice(&samples[..n]);
                self.fill += n;
                samples = &samples[n..];
                if self.fill == data.len() {
                    self.fill = 0;
                    self.at = (self.at + 1) % BLOCKS;
                    // SAFETY: a prepared header that is not in use.
                    unsafe {
                        head.flags &= !DONE;
                        if (self.write)(self.h, &mut **head, std::mem::size_of::<Header>() as u32) != 0 {
                            head.flags |= DONE;
                        }
                    }
                }
            }
        }

        pub fn delay(&mut self) -> i64 {
            let queued = (0..BLOCKS).filter(|&i| !self.free(i)).count();
            (queued * self.size + self.fill / self.channels) as i64
        }

        pub fn flush(&mut self) {
            self.fill = 0;
            // SAFETY: an open device; all blocks come back as done.
            unsafe { (self.reset)(self.h) };
        }
    }

    impl Drop for Device {
        fn drop(&mut self) {
            if self.h.is_null() {
                return;
            }
            // SAFETY: stop, take the buffers back, then close.
            unsafe {
                (self.reset)(self.h);
                for (h, _) in &mut self.blocks {
                    (self.unprepare)(self.h, &mut **h, std::mem::size_of::<Header>() as u32);
                }
                (self.close)(self.h);
            }
        }
    }
}

#[cfg(target_os = "android")]
mod system {
    use super::super::libs::Libs;
    use libloading::Library;
    use std::ffi::c_void;
    use std::sync::Arc;

    type P = *mut c_void;
    type Set = unsafe extern "C" fn(P, i32);
    type Op = unsafe extern "C" fn(P) -> i32;

    pub struct Device {
        s: P,
        write: unsafe extern "C" fn(P, *const c_void, i32, i64) -> i32,
        written: unsafe extern "C" fn(P) -> i64,
        read: unsafe extern "C" fn(P) -> i64,
        close: Op,
        _lib: Library,
    }

    // SAFETY: used by one thread at a time.
    unsafe impl Send for Device {}

    impl Device {
        pub fn open(_: &Arc<Libs>, channels: usize, rate: u32, latency: u32) -> Option<Device> {
            // SAFETY: the documented signatures of AAudio (Android 8).
            unsafe {
                let lib = Library::new("libaaudio.so").ok()?;
                let create: unsafe extern "C" fn(*mut P) -> i32 = *lib.get(b"AAudio_createStreamBuilder\0").ok()?;
                let set = |n: &[u8]| lib.get::<Set>(n).ok().map(|f| *f);
                let open: unsafe extern "C" fn(P, *mut P) -> i32 = *lib.get(b"AAudioStreamBuilder_openStream\0").ok()?;
                let delete: Op = *lib.get(b"AAudioStreamBuilder_delete\0").ok()?;
                let start: Op = *lib.get(b"AAudioStream_requestStart\0").ok()?;
                let mut b: P = std::ptr::null_mut();
                if create(&mut b) != 0 {
                    return None;
                }
                let opts: [(&[u8], i32); 4] = [
                    (b"AAudioStreamBuilder_setFormat\0", 1), // 16 bit
                    (b"AAudioStreamBuilder_setChannelCount\0", channels as i32),
                    (b"AAudioStreamBuilder_setSampleRate\0", rate as i32),
                    (b"AAudioStreamBuilder_setBufferCapacityInFrames\0", (rate * latency / 1000) as i32),
                ];
                for (n, v) in opts {
                    if let Some(f) = set(n) {
                        f(b, v);
                    }
                }
                let mut s: P = std::ptr::null_mut();
                let r = open(b, &mut s);
                delete(b);
                if r != 0 {
                    return None;
                }
                let d = Device {
                    s,
                    write: *lib.get(b"AAudioStream_write\0").ok()?,
                    written: *lib.get(b"AAudioStream_getFramesWritten\0").ok()?,
                    read: *lib.get(b"AAudioStream_getFramesRead\0").ok()?,
                    close: *lib.get(b"AAudioStream_close\0").ok()?,
                    _lib: lib,
                };
                (start(s) == 0).then_some(d)
            }
        }

        pub fn write(&mut self, samples: &[i16], channels: usize) {
            let mut off = 0;
            let frames = samples.len() / channels;
            while off < frames {
                // SAFETY: the buffer holds `frames - off` frames.
                let r = unsafe { (self.write)(self.s, samples[off * channels..].as_ptr() as _, (frames - off) as i32, 1_000_000_000) };
                if r <= 0 {
                    return;
                }
                off += r as usize;
            }
        }

        pub fn delay(&mut self) -> i64 {
            // SAFETY: plain queries.
            unsafe { ((self.written)(self.s) - (self.read)(self.s)).max(0) }
        }

        // A few tens of milliseconds; flushing needs a stopped stream.
        pub fn flush(&mut self) {}
    }

    impl Drop for Device {
        fn drop(&mut self) {
            // SAFETY: closed once.
            unsafe { (self.close)(self.s) };
        }
    }
}
