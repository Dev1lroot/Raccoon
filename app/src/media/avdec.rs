// SPDX-License-Identifier: AGPL-3.0-or-later
//! Decoding through libavcodec (H.264, HEVC, AV1, AAC, MP3, Vorbis, FLAC).

use std::ffi::{c_int, c_void, CString};
use std::sync::Arc;

use super::libs::{self, frame, Av};

pub struct AvDecoder {
    av: Arc<Av>,
    ctx: *mut c_void,
    pkt: *mut c_void,
    frame: *mut c_void,
}

// SAFETY: the decoder is used by one thread at a time.
unsafe impl Send for AvDecoder {}

/// FFmpeg decoder names to try for a codec, best first.
pub fn decoder_names(codec: &str) -> &'static [&'static str] {
    match codec {
        "h264" => &["h264"],
        "hevc" => &["hevc"],
        "av1" => &["libdav1d", "av1"],
        "aac" => &["aac", "aac_fixed"],
        "mp3" => &["mp3float", "mp3"],
        "vorbis" => &["vorbis", "libvorbis"],
        "flac" => &["flac"],
        _ => &[],
    }
}

/// A decoded picture: 8-bit planar YUV.
pub struct Picture<'a> {
    pub planes: [&'a [u8]; 3],
    pub strides: [usize; 3],
    pub width: usize,
    pub height: usize,
    /// Chroma subsampling shifts.
    pub xs: usize,
    pub ys: usize,
    pub full_range: bool,
}

impl AvDecoder {
    pub fn new(codec: &str, extradata: &[u8], audio: bool, threads: u32) -> Result<AvDecoder, String> {
        let av = libs::av().ok_or("FFmpeg's libavcodec is not installed")?;
        let names = decoder_names(codec);
        let dec = names.iter().find_map(|n| av.decoder(n)).ok_or_else(|| format!("libavcodec has no {codec} decoder"))?;
        // SAFETY: standard libavcodec setup; every pointer is checked and
        // freed in Drop (or here on failure).
        unsafe {
            let ctx = (av.alloc_context3)(dec);
            if ctx.is_null() {
                return Err("libavcodec: cannot allocate a context".into());
            }
            let me = AvDecoder { av: av.clone(), ctx, pkt: (av.packet_alloc)(), frame: (av.frame_alloc)() };
            if me.pkt.is_null() || me.frame.is_null() {
                return Err("libavcodec: out of memory".into());
            }
            // Codec parameters: media type, codec id (from AVCodec: name,
            // long_name, type, id) and the extradata.
            let mut par = (av.parameters_alloc)();
            if par.is_null() {
                return Err("libavcodec: out of memory".into());
            }
            let p = std::mem::size_of::<*const u8>();
            let codec_id = *(dec as *const u8).add(2 * p + 4).cast::<c_int>();
            *(par as *mut c_int) = if audio { libs::AVMEDIA_TYPE_AUDIO } else { libs::AVMEDIA_TYPE_VIDEO };
            *(par as *mut c_int).add(1) = codec_id;
            if !extradata.is_empty() {
                let buf = (av.malloc)(extradata.len() + libs::AV_INPUT_BUFFER_PADDING_SIZE) as *mut u8;
                if !buf.is_null() {
                    std::ptr::copy_nonoverlapping(extradata.as_ptr(), buf, extradata.len());
                    let at = 12usize.next_multiple_of(p);
                    *(par as *mut u8).add(at).cast::<*mut u8>() = buf;
                    *(par as *mut u8).add(at + p).cast::<c_int>() = extradata.len() as c_int;
                }
            }
            let r = (av.parameters_to_context)(ctx, par);
            (av.parameters_free)(&mut par);
            if r < 0 {
                return Err(format!("libavcodec: bad parameters ({r})"));
            }
            if !audio {
                let n = CString::new("threads").unwrap();
                (av.opt_set_int)(ctx, n.as_ptr(), threads.max(1) as i64, 0);
            }
            let r = (av.open2)(ctx, dec, std::ptr::null_mut());
            if r < 0 {
                return Err(format!("libavcodec: cannot open the {codec} decoder ({r})"));
            }
            Ok(me)
        }
    }

    /// Send one packet. Output frames are read with `receive`.
    /// Returns false if the decoder wants frames read first (call again).
    pub fn send(&mut self, data: &[u8]) -> Result<bool, String> {
        // SAFETY: the buffer is av_malloc'ed with padding and handed to the
        // packet, which owns it until unref.
        unsafe {
            let buf = (self.av.malloc)(data.len() + libs::AV_INPUT_BUFFER_PADDING_SIZE) as *mut u8;
            if buf.is_null() {
                return Err("out of memory".into());
            }
            std::ptr::copy_nonoverlapping(data.as_ptr(), buf, data.len());
            if (self.av.packet_from_data)(self.pkt, buf, data.len() as c_int) < 0 {
                (self.av.free)(buf as *mut c_void);
                return Err("libavcodec: packet".into());
            }
            let r = (self.av.send_packet)(self.ctx, self.pkt);
            (self.av.packet_unref)(self.pkt);
            if r == libs::AVERROR_EAGAIN {
                return Ok(false);
            }
            if r < 0 {
                return Err(format!("libavcodec: decode error {r}"));
            }
        }
        Ok(true)
    }

    /// Next decoded frame, if any. The frame stays valid until the next
    /// call.
    pub fn receive(&mut self) -> bool {
        // SAFETY: valid context and frame.
        unsafe {
            (self.av.frame_unref)(self.frame);
            (self.av.receive_frame)(self.ctx, self.frame) >= 0
        }
    }

    pub fn flush(&mut self) {
        // SAFETY: valid context.
        unsafe { (self.av.flush_buffers)(self.ctx) }
    }

    fn field<T: Copy>(&self, off: usize) -> T {
        // SAFETY: offsets of the stable head of AVFrame.
        unsafe { *(self.frame as *const u8).add(off).cast::<T>() }
    }

    /// The current frame as a picture (8-bit 4:2:0/4:2:2/4:4:4 only).
    pub fn picture(&self) -> Option<Picture<'_>> {
        let w: c_int = self.field(frame::WIDTH);
        let h: c_int = self.field(frame::HEIGHT);
        let fmt: c_int = self.field(frame::FORMAT);
        // AV_PIX_FMT_ YUV420P 0, YUV422P 4, YUV444P 5, YUVJ420P 12,
        // YUVJ422P 13, YUVJ444P 14.
        let (xs, ys, full) = match fmt {
            0 => (1, 1, false),
            4 => (1, 0, false),
            5 => (0, 0, false),
            12 => (1, 1, true),
            13 => (1, 0, true),
            14 => (0, 0, true),
            _ => return None,
        };
        if w <= 0 || h <= 0 {
            return None;
        }
        let (w, h) = (w as usize, h as usize);
        let p = std::mem::size_of::<*const u8>();
        let mut planes: [&[u8]; 3] = [&[]; 3];
        let mut strides = [0usize; 3];
        for i in 0..3 {
            let ptr: *const u8 = self.field(frame::DATA + i * p);
            let ls: c_int = self.field(frame::LINESIZE + i * 4);
            if ptr.is_null() || ls <= 0 {
                return None;
            }
            let rows = if i == 0 { h } else { (h + (1 << ys) - 1) >> ys };
            // SAFETY: libavcodec frames hold `rows * linesize` bytes per plane.
            planes[i] = unsafe { std::slice::from_raw_parts(ptr, ls as usize * rows) };
            strides[i] = ls as usize;
        }
        Some(Picture { planes, strides, width: w, height: h, xs, ys, full_range: full })
    }

    /// Output sample rate (known once a frame was decoded).
    pub fn sample_rate(&self) -> u32 {
        let mut v: i64 = 0;
        let n = CString::new("ar").unwrap();
        // SAFETY: valid context; "ar" is AVCodecContext.sample_rate.
        unsafe { (self.av.opt_get_int)(self.ctx, n.as_ptr(), 0, &mut v) };
        v.clamp(0, 768_000) as u32
    }

    /// Append the current audio frame to `out` as interleaved float with
    /// `out_ch` (1 or 2) channels, downmixing. `in_ch` is the stream's
    /// channel count (0: unknown). Returns samples per channel.
    pub fn audio(&self, in_ch: usize, out_ch: usize, out: &mut Vec<f32>) -> usize {
        let n: c_int = self.field(frame::NB_SAMPLES);
        let fmt: c_int = self.field(frame::FORMAT);
        if n <= 0 {
            return 0;
        }
        let n = n as usize;
        let p = std::mem::size_of::<*const u8>();
        let ext: *const *const u8 = self.field(frame::EXTENDED_DATA);
        if ext.is_null() {
            return 0;
        }
        // Planar: one pointer per channel (unused ones are null).
        let planar = matches!(fmt, 5..=9 | 11);
        let bytes = match fmt {
            0 | 5 => 1,
            1 | 6 => 2,
            2 | 3 | 7 | 8 => 4,
            4 | 9 | 10 | 11 => 8,
            _ => return 0,
        };
        let mut ch = in_ch.clamp(0, 8);
        // SAFETY: extended_data has at least as many entries as channels;
        // entries past the last channel of data[] are null.
        let plane = |i: usize| unsafe { *ext.add(i) };
        if planar {
            let avail = (0..8).take_while(|&i| !plane(i).is_null()).count();
            ch = if ch == 0 { avail } else { ch.min(avail) };
        } else if ch == 0 {
            ch = 2;
        }
        if ch == 0 {
            return 0;
        }
        let _ = p;
        let sample = |c: usize, i: usize| -> f32 {
            let (base, idx) = if planar { (plane(c), i) } else { (plane(0), i * ch + c) };
            // SAFETY: within nb_samples (× channels for packed) of the plane.
            unsafe {
                let at = base.add(idx * bytes);
                match fmt {
                    0 | 5 => (*at as f32 - 128.0) / 128.0,
                    1 | 6 => *(at as *const i16) as f32 / 32768.0,
                    2 | 7 => *(at as *const i32) as f32 / 2147483648.0,
                    3 | 8 => *(at as *const f32),
                    4 | 9 => *(at as *const f64) as f32,
                    _ => 0.0,
                }
            }
        };
        out.reserve(n * out_ch);
        for i in 0..n {
            if ch == 1 {
                let v = sample(0, i);
                out.extend(std::iter::repeat(v).take(out_ch));
                continue;
            }
            let (mut l, mut r) = (sample(0, i), sample(1, i));
            if ch >= 6 {
                // FL FR FC LFE BL BR
                let c = sample(2, i) * 0.707;
                l = l + c + sample(4, i) * 0.707;
                r = r + c + sample(5, i) * 0.707;
                l *= 0.6;
                r *= 0.6;
            } else if ch >= 3 {
                let c = sample(2, i) * 0.707;
                l = (l + c) * 0.8;
                r = (r + c) * 0.8;
            }
            if out_ch == 1 {
                out.push((l + r) * 0.5);
            } else {
                out.push(l);
                out.push(r);
            }
        }
        n
    }
}

impl Drop for AvDecoder {
    fn drop(&mut self) {
        // SAFETY: each pointer was allocated by libavcodec and is freed once.
        unsafe {
            if !self.frame.is_null() {
                (self.av.frame_free)(&mut self.frame);
            }
            if !self.pkt.is_null() {
                (self.av.packet_free)(&mut self.pkt);
            }
            if !self.ctx.is_null() {
                (self.av.free_context)(&mut self.ctx);
            }
        }
    }
}
