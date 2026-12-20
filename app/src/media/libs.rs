// SPDX-License-Identifier: AGPL-3.0-or-later
//! Codec and audio libraries, loaded only while media is in use.
//!
//! Raccoon links no codec at build time. The first player (or the first
//! `canPlayType` probe) opens the system's libvpx (VP8/VP9, BSD), libopus
//! (BSD) and libasound (ALSA, LGPL-2.1) with `dlopen`. They are shared by all
//! players through an `Arc` and closed again when the last player goes away,
//! so a browser that is not showing video carries none of their code or
//! tables in memory.
//!
//! H.264, AAC, AV1, HEVC, Vorbis and MP3 go through FFmpeg's libavcodec
//! (LGPL-2.1+), opened separately (`av()`) and only while a track needs one
//! of them, since it is much larger than libvpx.
//!
//! On Debian/Armbian: `apt install libvpx9 libopus0 libasound2 libavcodec61`
//! (any recent soname works).

use std::ffi::{c_char, c_int, c_long, c_uint, c_void, CStr};
use std::sync::{Arc, Mutex, OnceLock, Weak};

use libloading::Library;

fn open(names: &[&str]) -> Option<Library> {
    names.iter().find_map(|n| unsafe { Library::new(n) }.ok())
}

macro_rules! sym {
    ($lib:expr, $name:literal) => {
        // SAFETY: the symbol has the C signature of the field it is stored in.
        unsafe { *$lib.get(concat!($name, "\0").as_bytes()).ok()? }
    };
}

// ----------------------------------------------------------------------
// libvpx
// ----------------------------------------------------------------------

/// `VPX_DECODER_ABI_VERSION` of libvpx 1.8 .. 1.16 (image ABI 5).
pub const VPX_DECODER_ABI: c_int = 3 + 4 + 5;
pub const VPX_CODEC_OK: c_int = 0;

/// Opaque `vpx_codec_ctx_t` storage (56 bytes on 64-bit; padded).
#[repr(C, align(8))]
pub struct VpxCtx(pub [u8; 128]);

#[repr(C)]
pub struct VpxDecCfg {
    pub threads: c_uint,
    pub w: c_uint,
    pub h: c_uint,
}

/// `vpx_image_t`, image ABI 5.
#[repr(C)]
pub struct VpxImage {
    pub fmt: c_int,
    pub cs: c_int,
    pub range: c_int,
    pub w: c_uint,
    pub h: c_uint,
    pub bit_depth: c_uint,
    pub d_w: c_uint,
    pub d_h: c_uint,
    pub r_w: c_uint,
    pub r_h: c_uint,
    pub x_chroma_shift: c_uint,
    pub y_chroma_shift: c_uint,
    pub planes: [*mut u8; 4],
    pub stride: [c_int; 4],
    pub bps: c_int,
    pub user_priv: *mut c_void,
    pub img_data: *mut u8,
    pub img_data_owner: c_int,
    pub self_allocd: c_int,
    pub fb_priv: *mut c_void,
}

pub const VPX_IMG_FMT_PLANAR: c_int = 0x100;
pub const VPX_IMG_FMT_HIGHBITDEPTH: c_int = 0x800;
pub const VPX_IMG_FMT_I420: c_int = VPX_IMG_FMT_PLANAR | 2;
pub const VPX_IMG_FMT_I422: c_int = VPX_IMG_FMT_PLANAR | 5;
pub const VPX_IMG_FMT_I444: c_int = VPX_IMG_FMT_PLANAR | 6;
pub const VPX_IMG_FMT_I440: c_int = VPX_IMG_FMT_PLANAR | 7;

pub struct Vpx {
    pub vp8_dx: unsafe extern "C" fn() -> *const c_void,
    pub vp9_dx: unsafe extern "C" fn() -> *const c_void,
    pub dec_init_ver: unsafe extern "C" fn(*mut VpxCtx, *const c_void, *const VpxDecCfg, c_long, c_int) -> c_int,
    pub decode: unsafe extern "C" fn(*mut VpxCtx, *const u8, c_uint, *mut c_void, c_long) -> c_int,
    pub get_frame: unsafe extern "C" fn(*mut VpxCtx, *mut *const c_void) -> *const VpxImage,
    pub destroy: unsafe extern "C" fn(*mut VpxCtx) -> c_int,
    pub err_to_string: unsafe extern "C" fn(c_int) -> *const c_char,
    _lib: Library,
}

impl Vpx {
    fn load() -> Option<Vpx> {
        let lib = open(&[
            "libvpx.so.12",
            "libvpx.so.11",
            "libvpx.so.10",
            "libvpx.so.9",
            "libvpx.so.8",
            "libvpx.so.7",
            "libvpx.so.6",
            "libvpx.so",
        ])?;
        Some(Vpx {
            vp8_dx: sym!(lib, "vpx_codec_vp8_dx"),
            vp9_dx: sym!(lib, "vpx_codec_vp9_dx"),
            dec_init_ver: sym!(lib, "vpx_codec_dec_init_ver"),
            decode: sym!(lib, "vpx_codec_decode"),
            get_frame: sym!(lib, "vpx_codec_get_frame"),
            destroy: sym!(lib, "vpx_codec_destroy"),
            err_to_string: sym!(lib, "vpx_codec_err_to_string"),
            _lib: lib,
        })
    }

    pub fn error(&self, code: c_int) -> String {
        // SAFETY: returns a static string for any code.
        unsafe { CStr::from_ptr((self.err_to_string)(code)) }.to_string_lossy().into_owned()
    }
}

// ----------------------------------------------------------------------
// libopus
// ----------------------------------------------------------------------

pub struct Opus {
    pub decoder_create: unsafe extern "C" fn(i32, c_int, *mut c_int) -> *mut c_void,
    pub decode_float: unsafe extern "C" fn(*mut c_void, *const u8, i32, *mut f32, c_int, c_int) -> c_int,
    pub decoder_destroy: unsafe extern "C" fn(*mut c_void),
    _lib: Library,
}

impl Opus {
    fn load() -> Option<Opus> {
        let lib = open(&["libopus.so.0", "libopus.so"])?;
        Some(Opus {
            decoder_create: sym!(lib, "opus_decoder_create"),
            decode_float: sym!(lib, "opus_decode_float"),
            decoder_destroy: sym!(lib, "opus_decoder_destroy"),
            _lib: lib,
        })
    }
}

// ----------------------------------------------------------------------
// ALSA (PulseAudio and PipeWire provide it too)
// ----------------------------------------------------------------------

pub const SND_PCM_STREAM_PLAYBACK: c_int = 0;
pub const SND_PCM_FORMAT_S16_LE: c_int = 2;
pub const SND_PCM_ACCESS_RW_INTERLEAVED: c_int = 3;

pub struct Alsa {
    pub open: unsafe extern "C" fn(*mut *mut c_void, *const c_char, c_int, c_int) -> c_int,
    pub set_params: unsafe extern "C" fn(*mut c_void, c_int, c_int, c_uint, c_uint, c_int, c_uint) -> c_int,
    pub writei: unsafe extern "C" fn(*mut c_void, *const c_void, c_ulong_t) -> c_long,
    pub recover: unsafe extern "C" fn(*mut c_void, c_int, c_int) -> c_int,
    pub delay: unsafe extern "C" fn(*mut c_void, *mut c_long) -> c_int,
    pub drop: unsafe extern "C" fn(*mut c_void) -> c_int,
    pub prepare: unsafe extern "C" fn(*mut c_void) -> c_int,
    pub close: unsafe extern "C" fn(*mut c_void) -> c_int,
    _lib: Library,
}

#[allow(non_camel_case_types)]
pub type c_ulong_t = std::ffi::c_ulong;

impl Alsa {
    fn load() -> Option<Alsa> {
        if std::env::var_os("RACCOON_NO_AUDIO").is_some() {
            return None;
        }
        let lib = open(&["libasound.so.2", "libasound.so"])?;
        Some(Alsa {
            open: sym!(lib, "snd_pcm_open"),
            set_params: sym!(lib, "snd_pcm_set_params"),
            writei: sym!(lib, "snd_pcm_writei"),
            recover: sym!(lib, "snd_pcm_recover"),
            delay: sym!(lib, "snd_pcm_delay"),
            drop: sym!(lib, "snd_pcm_drop"),
            prepare: sym!(lib, "snd_pcm_prepare"),
            close: sym!(lib, "snd_pcm_close"),
            _lib: lib,
        })
    }
}

// ----------------------------------------------------------------------
// libavcodec (FFmpeg 4 .. 8)
// ----------------------------------------------------------------------
//
// Only stable parts of the ABI are used: AVCodecContext is reached through
// functions and AVOptions, never by field offset. The few struct fields
// read directly (the head of AVFrame, AVCodecParameters and AVCodec) have
// kept their layout since FFmpeg 3.

pub const AV_INPUT_BUFFER_PADDING_SIZE: usize = 64;
pub const AVERROR_EAGAIN: c_int = -11;
pub const AVMEDIA_TYPE_VIDEO: c_int = 0;
pub const AVMEDIA_TYPE_AUDIO: c_int = 1;

const P: usize = std::mem::size_of::<*const u8>();

/// Offsets into AVFrame: data[8], linesize[8], extended_data, width,
/// height, nb_samples, format.
pub mod frame {
    use super::P;
    pub const DATA: usize = 0;
    pub const LINESIZE: usize = 8 * P;
    pub const EXTENDED_DATA: usize = 8 * P + 32;
    pub const WIDTH: usize = 9 * P + 32;
    pub const HEIGHT: usize = 9 * P + 36;
    pub const NB_SAMPLES: usize = 9 * P + 40;
    pub const FORMAT: usize = 9 * P + 44;
}

pub struct Av {
    pub find_decoder_by_name: unsafe extern "C" fn(*const c_char) -> *const c_void,
    pub alloc_context3: unsafe extern "C" fn(*const c_void) -> *mut c_void,
    pub free_context: unsafe extern "C" fn(*mut *mut c_void),
    pub parameters_alloc: unsafe extern "C" fn() -> *mut c_void,
    pub parameters_free: unsafe extern "C" fn(*mut *mut c_void),
    pub parameters_to_context: unsafe extern "C" fn(*mut c_void, *const c_void) -> c_int,
    pub open2: unsafe extern "C" fn(*mut c_void, *const c_void, *mut c_void) -> c_int,
    pub send_packet: unsafe extern "C" fn(*mut c_void, *const c_void) -> c_int,
    pub receive_frame: unsafe extern "C" fn(*mut c_void, *mut c_void) -> c_int,
    pub flush_buffers: unsafe extern "C" fn(*mut c_void),
    pub packet_alloc: unsafe extern "C" fn() -> *mut c_void,
    pub packet_free: unsafe extern "C" fn(*mut *mut c_void),
    pub packet_from_data: unsafe extern "C" fn(*mut c_void, *mut u8, c_int) -> c_int,
    pub packet_unref: unsafe extern "C" fn(*mut c_void),
    // libavutil (found through libavcodec's own dependency).
    pub frame_alloc: unsafe extern "C" fn() -> *mut c_void,
    pub frame_free: unsafe extern "C" fn(*mut *mut c_void),
    pub frame_unref: unsafe extern "C" fn(*mut c_void),
    pub malloc: unsafe extern "C" fn(usize) -> *mut c_void,
    pub free: unsafe extern "C" fn(*mut c_void),
    pub opt_set_int: unsafe extern "C" fn(*mut c_void, *const c_char, i64, c_int) -> c_int,
    pub opt_get_int: unsafe extern "C" fn(*mut c_void, *const c_char, c_int, *mut i64) -> c_int,
    pub log_set_level: unsafe extern "C" fn(c_int),
    _lib: Library,
}

// SAFETY: plain function pointers into a library kept open by `_lib`.
unsafe impl Send for Av {}
unsafe impl Sync for Av {}

impl Av {
    fn load() -> Option<Av> {
        if std::env::var_os("RACCOON_NO_AVCODEC").is_some() {
            return None;
        }
        let lib = open(&[
            "libavcodec.so.62",
            "libavcodec.so.61",
            "libavcodec.so.60",
            "libavcodec.so.59",
            "libavcodec.so.58",
            "libavcodec.so",
            "avcodec-62.dll",
            "avcodec-61.dll",
            "avcodec-60.dll",
            "avcodec-59.dll",
            "libavcodec.62.dylib",
            "libavcodec.61.dylib",
            "libavcodec.60.dylib",
        ])?;
        let av = Av {
            find_decoder_by_name: sym!(lib, "avcodec_find_decoder_by_name"),
            alloc_context3: sym!(lib, "avcodec_alloc_context3"),
            free_context: sym!(lib, "avcodec_free_context"),
            parameters_alloc: sym!(lib, "avcodec_parameters_alloc"),
            parameters_free: sym!(lib, "avcodec_parameters_free"),
            parameters_to_context: sym!(lib, "avcodec_parameters_to_context"),
            open2: sym!(lib, "avcodec_open2"),
            send_packet: sym!(lib, "avcodec_send_packet"),
            receive_frame: sym!(lib, "avcodec_receive_frame"),
            flush_buffers: sym!(lib, "avcodec_flush_buffers"),
            packet_alloc: sym!(lib, "av_packet_alloc"),
            packet_free: sym!(lib, "av_packet_free"),
            packet_from_data: sym!(lib, "av_packet_from_data"),
            packet_unref: sym!(lib, "av_packet_unref"),
            frame_alloc: sym!(lib, "av_frame_alloc"),
            frame_free: sym!(lib, "av_frame_free"),
            frame_unref: sym!(lib, "av_frame_unref"),
            malloc: sym!(lib, "av_mallocz"),
            free: sym!(lib, "av_free"),
            opt_set_int: sym!(lib, "av_opt_set_int"),
            opt_get_int: sym!(lib, "av_opt_get_int"),
            log_set_level: sym!(lib, "av_log_set_level"),
            _lib: lib,
        };
        // SAFETY: plain setter. AV_LOG_ERROR: no per-frame warnings on stderr.
        unsafe { (av.log_set_level)(16) };
        Some(av)
    }

    /// The decoder called `name`, if this FFmpeg build has it.
    pub fn decoder(&self, name: &str) -> Option<*const c_void> {
        let c = std::ffi::CString::new(name).ok()?;
        // SAFETY: NUL-terminated name; returns a static descriptor or null.
        let d = unsafe { (self.find_decoder_by_name)(c.as_ptr()) };
        (!d.is_null()).then_some(d)
    }
}

/// libavcodec, shared while any decoder uses it and closed after.
pub fn av() -> Option<Arc<Av>> {
    static LIVE: Mutex<Weak<Av>> = Mutex::new(Weak::new());
    let mut live = LIVE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(l) = live.upgrade() {
        return Some(l);
    }
    let l = Arc::new(Av::load()?);
    *live = Arc::downgrade(&l);
    Some(l)
}

/// Decoders found in the system's libavcodec (probed once).
#[derive(Debug, Clone, Copy, Default)]
pub struct AvCaps {
    pub h264: bool,
    pub hevc: bool,
    pub av1: bool,
    pub aac: bool,
    pub mp3: bool,
    pub vorbis: bool,
    pub flac: bool,
}

pub fn av_caps() -> AvCaps {
    static C: OnceLock<AvCaps> = OnceLock::new();
    *C.get_or_init(|| {
        let Some(av) = av() else { return AvCaps::default() };
        let has = |n: &str| av.decoder(n).is_some();
        AvCaps {
            h264: has("h264"),
            hevc: has("hevc"),
            av1: has("libdav1d") || has("av1"),
            aac: has("aac"),
            mp3: has("mp3float") || has("mp3"),
            vorbis: has("vorbis") || has("libvorbis"),
            flac: has("flac"),
        }
    })
}

// ----------------------------------------------------------------------
// Sharing
// ----------------------------------------------------------------------

pub struct Libs {
    pub vpx: Option<Vpx>,
    pub opus: Option<Opus>,
    pub alsa: Option<Alsa>,
}

/// The loaded libraries, shared while any player holds them.
pub fn load() -> Arc<Libs> {
    static LIVE: Mutex<Weak<Libs>> = Mutex::new(Weak::new());
    let mut live = LIVE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(l) = live.upgrade() {
        return l;
    }
    let l = Arc::new(Libs {
        vpx: Vpx::load(),
        opus: Opus::load(),
        alsa: Alsa::load(),
    });
    *live = Arc::downgrade(&l);
    l
}

#[derive(Debug, Clone, Copy)]
pub struct Available {
    pub vpx: bool,
    pub opus: bool,
}

/// Which codecs exist on this system. Probed once (the libraries are
/// opened and closed again unless a player is using them).
pub fn available() -> Available {
    static A: OnceLock<Available> = OnceLock::new();
    *A.get_or_init(|| {
        let l = load();
        Available {
            vpx: l.vpx.is_some(),
            opus: l.opus.is_some(),
        }
    })
}
