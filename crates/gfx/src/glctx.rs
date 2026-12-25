// SPDX-License-Identifier: AGPL-3.0-or-later
//! OpenGL ES contexts without a window, for WebGL. EGL on Linux and
//! Android, WGL's ES profile on Windows. The system's driver library is
//! loaded when a page first asks for a context.

use std::cell::Cell;
use std::ffi::{c_void, CString};

thread_local! {
    /// Number of the context current on this thread (0: none of ours).
    static CURRENT: Cell<u64> = const { Cell::new(0) };
}

fn next_id() -> u64 {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

pub struct GlesContext {
    id: u64,
    /// OpenGL ES 3 (else 2).
    pub es3: bool,
    /// The driver keeps shaders from reading outside of buffers.
    pub robust: bool,
    raw: imp::Raw,
}

impl GlesContext {
    pub fn new(want_es3: bool) -> Result<GlesContext, String> {
        // Creating one may change what is current.
        CURRENT.with(|c| c.set(0));
        let (raw, robust) = imp::create(want_es3)?;
        let ctx = GlesContext { id: next_id(), es3: want_es3, robust, raw };
        if !ctx.make_current() {
            return Err("the context cannot be used".into());
        }
        // Not every driver refuses a profile it does not know.
        // SAFETY: glGetString has this signature everywhere; the context is current.
        let version = unsafe {
            let f = ctx.proc("glGetString");
            if f.is_null() {
                return Err("the driver is incomplete".into());
            }
            let f: unsafe extern "system" fn(u32) -> *const std::ffi::c_char = std::mem::transmute(f);
            let v = f(0x1F02);
            if v.is_null() { String::new() } else { std::ffi::CStr::from_ptr(v).to_string_lossy().into_owned() }
        };
        if !version.starts_with("OpenGL ES") {
            return Err(format!("not an OpenGL ES context: {version}"));
        }
        Ok(ctx)
    }

    pub fn make_current(&self) -> bool {
        CURRENT.with(|c| {
            if c.get() == self.id {
                return true;
            }
            let ok = self.raw.make_current();
            c.set(if ok { self.id } else { 0 });
            ok
        })
    }

    /// Address of a GL function, or null.
    pub fn proc(&self, name: &str) -> *const c_void {
        CString::new(name).map_or(std::ptr::null(), |n| imp::proc(&n))
    }
}

impl Drop for GlesContext {
    fn drop(&mut self) {
        CURRENT.with(|c| c.set(0));
        self.raw.destroy();
    }
}

#[cfg(not(windows))]
mod imp {
    use std::ffi::{c_char, c_void, CStr};
    use std::sync::OnceLock;

    type Ptr = *mut c_void;

    struct Egl {
        _lib: libloading::Library,
        get_proc: unsafe extern "C" fn(*const c_char) -> *const c_void,
        get_display: unsafe extern "C" fn(Ptr) -> Ptr,
        initialize: unsafe extern "C" fn(Ptr, *mut i32, *mut i32) -> u32,
        query_string: unsafe extern "C" fn(Ptr, i32) -> *const c_char,
        choose_config: unsafe extern "C" fn(Ptr, *const i32, *mut Ptr, i32, *mut i32) -> u32,
        bind_api: unsafe extern "C" fn(u32) -> u32,
        create_context: unsafe extern "C" fn(Ptr, Ptr, Ptr, *const i32) -> Ptr,
        destroy_context: unsafe extern "C" fn(Ptr, Ptr) -> u32,
        create_pbuffer: unsafe extern "C" fn(Ptr, Ptr, *const i32) -> Ptr,
        destroy_surface: unsafe extern "C" fn(Ptr, Ptr) -> u32,
        make_current: unsafe extern "C" fn(Ptr, Ptr, Ptr, Ptr) -> u32,
        /// Symbols the library exports itself; old drivers do not hand
        /// these out through `eglGetProcAddress`.
        gles: Option<libloading::Library>,
    }
    // SAFETY: EGL's functions may be called from any thread.
    unsafe impl Send for Egl {}
    unsafe impl Sync for Egl {}

    fn egl() -> Option<&'static Egl> {
        static EGL: OnceLock<Option<Egl>> = OnceLock::new();
        EGL.get_or_init(|| {
            // SAFETY: the system's EGL library, with the signatures of the
            // EGL 1.4 specification.
            unsafe {
                let open = |names: &[&str]| names.iter().find_map(|n| libloading::Library::new(n).ok());
                let lib = open(&["libEGL.so.1", "libEGL.so"])?;
                macro_rules! sym {
                    ($n:literal) => {
                        *lib.get($n).ok()?
                    };
                }
                Some(Egl {
                    get_proc: sym!(b"eglGetProcAddress\0"),
                    get_display: sym!(b"eglGetDisplay\0"),
                    initialize: sym!(b"eglInitialize\0"),
                    query_string: sym!(b"eglQueryString\0"),
                    choose_config: sym!(b"eglChooseConfig\0"),
                    bind_api: sym!(b"eglBindAPI\0"),
                    create_context: sym!(b"eglCreateContext\0"),
                    destroy_context: sym!(b"eglDestroyContext\0"),
                    create_pbuffer: sym!(b"eglCreatePbufferSurface\0"),
                    destroy_surface: sym!(b"eglDestroySurface\0"),
                    make_current: sym!(b"eglMakeCurrent\0"),
                    gles: open(&["libGLESv2.so.2", "libGLESv2.so"]),
                    _lib: lib,
                })
            }
        })
        .as_ref()
    }

    impl Egl {
        fn string(&self, dpy: Ptr, what: i32) -> String {
            // SAFETY: EGL returns null or a static string.
            unsafe {
                let p = (self.query_string)(dpy, what);
                if p.is_null() { String::new() } else { CStr::from_ptr(p).to_string_lossy().into_owned() }
            }
        }

        /// Displays that need no window system, best first, then the
        /// default one.
        fn displays(&self) -> Vec<Ptr> {
            let mut out: Vec<Ptr> = Vec::new();
            let client = self.string(std::ptr::null_mut(), EXTENSIONS);
            // SAFETY: extension functions are only used where announced.
            unsafe {
                let platform = (self.get_proc)(c"eglGetPlatformDisplayEXT".as_ptr());
                if !platform.is_null() && client.contains("EGL_EXT_platform_base") {
                    let platform: unsafe extern "C" fn(u32, Ptr, *const i32) -> Ptr = std::mem::transmute(platform);
                    if client.contains("EGL_MESA_platform_surfaceless") {
                        out.push(platform(0x31DD, std::ptr::null_mut(), std::ptr::null()));
                    }
                    let query = (self.get_proc)(c"eglQueryDevicesEXT".as_ptr());
                    if !query.is_null() && client.contains("EGL_EXT_platform_device") {
                        let query: unsafe extern "C" fn(i32, *mut Ptr, *mut i32) -> u32 = std::mem::transmute(query);
                        let mut devices = [std::ptr::null_mut(); 8];
                        let mut n = 0;
                        if query(8, devices.as_mut_ptr(), &mut n) != 0 {
                            out.extend(devices[..n.clamp(0, 8) as usize].iter().map(|d| platform(0x313F, *d, std::ptr::null())));
                        }
                    }
                }
                out.push((self.get_display)(std::ptr::null_mut()));
            }
            out.retain(|d| !d.is_null());
            out
        }
    }

    const EXTENSIONS: i32 = 0x3055;
    const NONE: i32 = 0x3038;

    pub struct Raw {
        dpy: Ptr,
        ctx: Ptr,
        surface: Ptr,
    }

    pub fn create(es3: bool) -> Result<(Raw, bool), String> {
        let egl = egl().ok_or("no EGL library")?;
        // The display that worked, for the next context.
        static GOOD: OnceLock<usize> = OnceLock::new();
        let all = match GOOD.get() {
            Some(d) => vec![*d as Ptr],
            None => egl.displays(),
        };
        let mut why = String::from("no EGL display");
        for dpy in all {
            // SAFETY: plain EGL calls on a display from EGL. Displays stay
            // initialized: others in the process may share them.
            unsafe {
                if (egl.initialize)(dpy, std::ptr::null_mut(), std::ptr::null_mut()) == 0 {
                    continue;
                }
                (egl.bind_api)(0x30A0);
                let ext = egl.string(dpy, EXTENSIONS);
                let has = |n: &str| ext.split(' ').any(|e| e == n);
                let surfaceless = has("EGL_KHR_surfaceless_context");
                let attrs = [0x3033, if surfaceless { 0 } else { 1 }, 0x3040, if es3 { 0x40 } else { 0x4 }, 0x3024, 8, 0x3023, 8, 0x3022, 8, NONE];
                let (mut config, mut n) = (std::ptr::null_mut(), 0);
                if (egl.choose_config)(dpy, attrs.as_ptr(), &mut config, 1, &mut n) == 0 || n < 1 {
                    why = "no EGL configuration".into();
                    continue;
                }
                let version = [0x3098, if es3 { 3 } else { 2 }];
                let mut tries = Vec::new();
                if has("EGL_EXT_create_context_robustness") {
                    tries.push((vec![0x30BF, 1, 0x3138, 0x31BF], true));
                    tries.push((vec![0x30BF, 1], true));
                }
                tries.push((vec![], false));
                for (extra, robust) in tries {
                    let list: Vec<i32> = version.iter().copied().chain(extra).chain([NONE]).collect();
                    let ctx = (egl.create_context)(dpy, config, std::ptr::null_mut(), list.as_ptr());
                    if ctx.is_null() {
                        why = "EGL refused the context".into();
                        continue;
                    }
                    let surface = if surfaceless { std::ptr::null_mut() } else { (egl.create_pbuffer)(dpy, config, [0x3057, 1, 0x3056, 1, NONE].as_ptr()) };
                    let raw = Raw { dpy, ctx, surface };
                    if raw.make_current() {
                        let _ = GOOD.set(dpy as usize);
                        return Ok((raw, robust));
                    }
                    raw.destroy();
                }
            }
        }
        Err(why)
    }

    impl Raw {
        pub fn make_current(&self) -> bool {
            // SAFETY: handles from EGL, used on the thread that owns them.
            egl().is_some_and(|e| unsafe {
                (e.bind_api)(0x30A0);
                (e.make_current)(self.dpy, self.surface, self.surface, self.ctx) != 0
            })
        }

        pub fn destroy(&self) {
            let Some(e) = egl() else { return };
            // SAFETY: called once, when the context is dropped.
            unsafe {
                (e.make_current)(self.dpy, std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut());
                if !self.surface.is_null() {
                    (e.destroy_surface)(self.dpy, self.surface);
                }
                (e.destroy_context)(self.dpy, self.ctx);
            }
        }
    }

    pub fn proc(name: &CStr) -> *const c_void {
        let Some(e) = egl() else { return std::ptr::null() };
        // SAFETY: only looks up addresses.
        unsafe {
            if let Some(p) = e.gles.as_ref().and_then(|l| l.get::<*const c_void>(name.to_bytes_with_nul()).ok()) {
                return *p;
            }
            (e.get_proc)(name.as_ptr())
        }
    }
}

#[cfg(windows)]
mod imp {
    use std::ffi::{c_char, c_void, CStr};

    type Ptr = *mut c_void;

    #[repr(C)]
    #[derive(Default)]
    struct PixelFormat {
        size: u16,
        version: u16,
        flags: u32,
        pixel_type: u8,
        color_bits: u8,
        channels: [u8; 6],
        alpha_bits: u8,
        rest: [u8; 6],
        depth_bits: u8,
        stencil_bits: u8,
        aux: [u8; 3],
        masks: [u32; 3],
    }

    #[link(name = "user32")]
    extern "system" {
        fn CreateWindowExA(ex: u32, class: *const c_char, name: *const c_char, style: u32, x: i32, y: i32, w: i32, h: i32, parent: isize, menu: Ptr, inst: Ptr, param: Ptr) -> Ptr;
        fn DestroyWindow(w: Ptr) -> i32;
        fn GetDC(w: Ptr) -> Ptr;
        fn ReleaseDC(w: Ptr, dc: Ptr) -> i32;
    }
    #[link(name = "gdi32")]
    extern "system" {
        fn ChoosePixelFormat(dc: Ptr, pf: *const PixelFormat) -> i32;
        fn SetPixelFormat(dc: Ptr, n: i32, pf: *const PixelFormat) -> i32;
    }
    #[link(name = "opengl32")]
    extern "system" {
        fn wglCreateContext(dc: Ptr) -> Ptr;
        fn wglDeleteContext(c: Ptr) -> i32;
        fn wglMakeCurrent(dc: Ptr, c: Ptr) -> i32;
        fn wglGetProcAddress(n: *const c_char) -> *const c_void;
    }
    #[link(name = "kernel32")]
    extern "system" {
        fn GetModuleHandleA(n: *const c_char) -> Ptr;
        fn GetProcAddress(m: Ptr, n: *const c_char) -> *const c_void;
    }

    pub struct Raw {
        window: Ptr,
        dc: Ptr,
        ctx: Ptr,
    }

    pub fn create(es3: bool) -> Result<(Raw, bool), String> {
        // SAFETY: documented Win32 calls; every handle is checked.
        unsafe {
            // A message-only window (parent -3): never shown, gets no broadcasts.
            let window = CreateWindowExA(0, c"STATIC".as_ptr(), c"".as_ptr(), 0, 0, 0, 1, 1, -3, std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut());
            if window.is_null() {
                return Err("no window for the context".into());
            }
            let dc = GetDC(window);
            let mut raw = Raw { window, dc, ctx: std::ptr::null_mut() };
            // PFD_DRAW_TO_WINDOW | PFD_SUPPORT_OPENGL
            let pf = PixelFormat { size: std::mem::size_of::<PixelFormat>() as u16, version: 1, flags: 0x24, color_bits: 32, alpha_bits: 8, ..Default::default() };
            let n = ChoosePixelFormat(dc, &pf);
            if n == 0 || SetPixelFormat(dc, n, &pf) == 0 {
                raw.destroy();
                return Err("no pixel format".into());
            }
            // Extensions can only be asked for with some context current.
            raw.ctx = wglCreateContext(dc);
            if raw.ctx.is_null() || wglMakeCurrent(dc, raw.ctx) == 0 {
                raw.destroy();
                return Err("no OpenGL driver".into());
            }
            let ext = wgl_proc(c"wglGetExtensionsStringARB");
            let ext = if ext.is_null() {
                String::new()
            } else {
                let f: unsafe extern "system" fn(Ptr) -> *const c_char = std::mem::transmute(ext);
                let p = f(dc);
                if p.is_null() { String::new() } else { CStr::from_ptr(p).to_string_lossy().into_owned() }
            };
            let make = wgl_proc(c"wglCreateContextAttribsARB");
            if make.is_null() {
                raw.destroy();
                return Err("the driver has no OpenGL ES profile".into());
            }
            let make: unsafe extern "system" fn(Ptr, Ptr, *const i32) -> Ptr = std::mem::transmute(make);
            let base = [0x2091, if es3 { 3 } else { 2 }, 0x2092, 0, 0x9126, 4];
            let mut tries = Vec::new();
            if ext.contains("WGL_ARB_create_context_robustness") {
                // Robust access; lose the context on a reset.
                tries.push((vec![0x2094, 4, 0x8256, 0x8252], true));
                tries.push((vec![0x2094, 4], true));
            }
            tries.push((vec![], false));
            for (extra, robust) in tries {
                let list: Vec<i32> = base.iter().copied().chain(extra).chain([0]).collect();
                let ctx = make(dc, std::ptr::null_mut(), list.as_ptr());
                if !ctx.is_null() {
                    wglMakeCurrent(std::ptr::null_mut(), std::ptr::null_mut());
                    wglDeleteContext(raw.ctx);
                    raw.ctx = ctx;
                    return Ok((raw, robust));
                }
            }
            raw.destroy();
            Err("the driver has no OpenGL ES profile".into())
        }
    }

    impl Raw {
        pub fn make_current(&self) -> bool {
            // SAFETY: handles made by `create` on this thread.
            unsafe { wglMakeCurrent(self.dc, self.ctx) != 0 }
        }

        pub fn destroy(&self) {
            // SAFETY: called once, when the context is dropped.
            unsafe {
                wglMakeCurrent(std::ptr::null_mut(), std::ptr::null_mut());
                if !self.ctx.is_null() {
                    wglDeleteContext(self.ctx);
                }
                ReleaseDC(self.window, self.dc);
                DestroyWindow(self.window);
            }
        }
    }

    unsafe fn wgl_proc(name: &CStr) -> *const c_void {
        let p = wglGetProcAddress(name.as_ptr());
        // Some drivers return small numbers instead of null.
        if matches!(p as isize, -1..=3) { std::ptr::null() } else { p }
    }

    pub fn proc(name: &CStr) -> *const c_void {
        // SAFETY: only looks up addresses. GL 1.1 functions come from the
        // system library, the others from the driver.
        unsafe {
            let p = wgl_proc(name);
            if p.is_null() { GetProcAddress(GetModuleHandleA(c"opengl32.dll".as_ptr()), name.as_ptr()) } else { p }
        }
    }
}
