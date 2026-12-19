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
//! On Debian/Armbian: `apt install libvpx9 libopus0 libasound2` (any recent
//! soname works).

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
