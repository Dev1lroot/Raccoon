// SPDX-License-Identifier: AGPL-3.0-or-later
//! WebGL 1 and 2 on an OpenGL ES context of its own. Pages' calls arrive as
//! numbers; most go straight to the driver, which validates them as ES
//! requires. What ES leaves undefined but the web must not is handled here:
//! memory passed by address, reads beyond buffers, contents of memory that
//! was never written, and the drawing buffer, which is a framebuffer object.

use std::collections::HashMap;
use std::ffi::{c_char, c_void, CStr, CString};

use crate::glctx::GlesContext;
use crate::RgbaImage;

const INVALID_ENUM: u32 = 0x500;
const INVALID_VALUE: u32 = 0x501;
const INVALID_OPERATION: u32 = 0x502;
const OUT_OF_MEMORY: u32 = 0x505;
const FRAMEBUFFER: u32 = 0x8D40;
const READ_FB: u32 = 0x8CA8;
const DRAW_FB: u32 = 0x8CA9;
const RENDERBUFFER: u32 = 0x8D41;
const COLOR0: u32 = 0x8CE0;
const ARRAY_BUFFER: u32 = 0x8892;
const ELEMENT_BUFFER: u32 = 0x8893;
const PACK_BUFFER: u32 = 0x88EB;
const UNPACK_BUFFER: u32 = 0x88EC;
const UBYTE: u32 = 0x1401;
const RGBA: u32 = 0x1908;
/// Most bytes one texture level, buffer or renderbuffer may take.
const MAX_BYTES: u64 = 256 << 20;
/// Longest side of the drawing buffer.
const MAX_SIDE: u32 = 4096;

// --- calls that only take numbers -------------------------------------------

macro_rules! arg_ty {
    (e) => { u32 };
    (i) => { i32 };
    (f) => { f32 };
    (b) => { u8 };
    (l) => { isize };
    (Ul) => { i32 };
    ($o:ident) => { u32 };
}
macro_rules! arg {
    (e, $v:expr) => { $v as i64 as u32 };
    (i, $v:expr) => { $v as i32 };
    (f, $v:expr) => { $v as f32 };
    (b, $v:expr) => { ($v != 0.0) as u8 };
    (l, $v:expr) => { $v as isize };
    (Ul, $v:expr) => { $v as i32 };
    ($o:ident, $v:expr) => { $v as u32 };
}
macro_rules! calls {
    ($($name:ident ($($a:ident)*) $($r:ident)? ;)*) => {
        #[allow(non_camel_case_types, dead_code)]
        #[derive(Clone, Copy, PartialEq)]
        #[repr(usize)]
        enum Op { $($name,)* Count }

        /// Name, argument kinds and whether there is a result, in the order
        /// of the numbers `WebGl::call` takes.
        pub const CALLS: &[(&str, &str, bool)] = &[$((stringify!($name), concat!($(stringify!($a), " "),*), !concat!("", $(stringify!($r))?).is_empty()),)*];

        /// SAFETY: `p` is the function of that number and the arguments
        /// have been checked by the caller.
        #[allow(unused_variables, unused_mut, unused_assignments)]
        unsafe fn invoke(op: usize, p: *const c_void, a: &[f64]) -> f64 {
            let mut it = a.iter().copied();
            $(if op == Op::$name as usize {
                let f: unsafe extern "system" fn($(arg_ty!($a)),*) $(-> $r)? = std::mem::transmute(p);
                let r = f($(arg!($a, it.next().unwrap_or(0.0))),*);
                $(let r: $r = r; return r as f64;)?
                #[allow(unreachable_code)]
                return 0.0;
            })*
            0.0
        }
    };
}

// e: enum or unsigned, i: int, f: float, b: boolean, l: size or offset; the
// rest are objects: buffer, shader, program, texture, framebuffer,
// renderbuffer, query, sampler, transform feedback, vertex array, uniform.
calls! {
    activeTexture(e); attachShader(Pr Sh); bindBuffer(e Bu); bindFramebuffer(e Fb); bindRenderbuffer(e Rb); bindTexture(e Te);
    blendColor(f f f f); blendEquation(e); blendEquationSeparate(e e); blendFunc(e e); blendFuncSeparate(e e e e);
    checkFramebufferStatus(e) u32; clear(e); clearColor(f f f f); clearDepth(f); clearStencil(i); colorMask(b b b b); compileShader(Sh);
    copyTexImage2D(e i e i i i i i); copyTexSubImage2D(e i i i i i i i); cullFace(e); depthFunc(e); depthMask(b); depthRange(f f);
    detachShader(Pr Sh); disable(e); disableVertexAttribArray(e); drawArrays(e i i); drawElements(e i e l); enable(e);
    enableVertexAttribArray(e); finish(); flush(); framebufferRenderbuffer(e e e Rb); framebufferTexture2D(e e e Te i); frontFace(e);
    generateMipmap(e); hint(e e); isEnabled(e) u8; lineWidth(f); linkProgram(Pr); pixelStorei(e i); polygonOffset(f f);
    renderbufferStorage(e e i i); sampleCoverage(f b); scissor(i i i i); stencilFunc(e i e); stencilFuncSeparate(e e i e);
    stencilMask(e); stencilMaskSeparate(e e); stencilOp(e e e); stencilOpSeparate(e e e e); texParameterf(e e f); texParameteri(e e i);
    uniform1f(Ul f); uniform2f(Ul f f); uniform3f(Ul f f f); uniform4f(Ul f f f f);
    uniform1i(Ul i); uniform2i(Ul i i); uniform3i(Ul i i i); uniform4i(Ul i i i i);
    useProgram(Pr); validateProgram(Pr); vertexAttrib1f(e f); vertexAttrib2f(e f f); vertexAttrib3f(e f f f); vertexAttrib4f(e f f f f);
    vertexAttribPointer(e i e b i l); viewport(i i i i);
    // WebGL 2
    beginQuery(e Qu); beginTransformFeedback(e); bindBufferBase(e e Bu); bindBufferRange(e e Bu l l); bindSampler(e Sa);
    bindTransformFeedback(e Tf); bindVertexArray(Va); blitFramebuffer(i i i i i i i i e e); clearBufferfi(e i f i);
    copyBufferSubData(e e l l l); copyTexSubImage3D(e i i i i i i i i); drawArraysInstanced(e i i i); drawElementsInstanced(e i e l i);
    drawRangeElements(e e e i e l); endQuery(e); endTransformFeedback(); framebufferTextureLayer(e e Te i i);
    pauseTransformFeedback(); readBuffer(e); renderbufferStorageMultisample(e i e i i); resumeTransformFeedback();
    samplerParameterf(Sa e f); samplerParameteri(Sa e i); texStorage2D(e i e i i); texStorage3D(e i e i i i);
    uniform1ui(Ul e); uniform2ui(Ul e e); uniform3ui(Ul e e e); uniform4ui(Ul e e e e); uniformBlockBinding(Pr e e);
    vertexAttribDivisor(e e); vertexAttribI4i(e i i i i); vertexAttribI4ui(e e e e e); vertexAttribIPointer(e i e i l);
}

pub fn op(name: &str) -> Option<usize> {
    CALLS.iter().position(|c| c.0 == name)
}

// --- the others ---------------------------------------------------------------

macro_rules! raw {
    ($($n:ident($($t:ty),*) $(-> $r:ty)?;)*) => {
        #[allow(non_snake_case)]
        struct Raw { $($n: Option<unsafe extern "system" fn($($t),*) $(-> $r)?>,)* }
        impl Raw {
            fn load(ctx: &GlesContext) -> Raw {
                // SAFETY: the signatures are those of the GL ES headers.
                Raw { $($n: unsafe { std::mem::transmute::<*const c_void, Option<unsafe extern "system" fn($($t),*) $(-> $r)?>>(find(ctx, concat!("gl", stringify!($n)))) },)* }
            }
        }
    };
}
raw! {
    GetError() -> u32; GetString(u32) -> *const c_char; GetIntegerv(u32, *mut i32); GetFloatv(u32, *mut f32); GetInteger64v(u32, *mut i64);
    GetIntegeri_v(u32, u32, *mut i32); GetInteger64i_v(u32, u32, *mut i64);
    GenBuffers(i32, *mut u32); GenTextures(i32, *mut u32); GenFramebuffers(i32, *mut u32); GenRenderbuffers(i32, *mut u32);
    GenVertexArrays(i32, *mut u32); GenQueries(i32, *mut u32); GenSamplers(i32, *mut u32); GenTransformFeedbacks(i32, *mut u32);
    DeleteBuffers(i32, *const u32); DeleteTextures(i32, *const u32); DeleteFramebuffers(i32, *const u32); DeleteRenderbuffers(i32, *const u32);
    DeleteVertexArrays(i32, *const u32); DeleteQueries(i32, *const u32); DeleteSamplers(i32, *const u32); DeleteTransformFeedbacks(i32, *const u32);
    CreateShader(u32) -> u32; CreateProgram() -> u32; DeleteShader(u32); DeleteProgram(u32);
    ShaderSource(u32, i32, *const *const c_char, *const i32); GetShaderiv(u32, u32, *mut i32); GetProgramiv(u32, u32, *mut i32);
    GetShaderInfoLog(u32, i32, *mut i32, *mut c_char); GetProgramInfoLog(u32, i32, *mut i32, *mut c_char);
    GetActiveAttrib(u32, u32, i32, *mut i32, *mut i32, *mut u32, *mut c_char); GetActiveUniform(u32, u32, i32, *mut i32, *mut i32, *mut u32, *mut c_char);
    GetTransformFeedbackVarying(u32, u32, i32, *mut i32, *mut i32, *mut u32, *mut c_char); GetActiveUniformBlockName(u32, u32, i32, *mut i32, *mut c_char);
    GetAttribLocation(u32, *const c_char) -> i32; GetUniformLocation(u32, *const c_char) -> i32; BindAttribLocation(u32, u32, *const c_char);
    GetUniformBlockIndex(u32, *const c_char) -> u32; GetFragDataLocation(u32, *const c_char) -> i32;
    GetUniformIndices(u32, i32, *const *const c_char, *mut u32); GetActiveUniformsiv(u32, i32, *const u32, u32, *mut i32);
    GetActiveUniformBlockiv(u32, u32, u32, *mut i32); TransformFeedbackVaryings(u32, i32, *const *const c_char, u32);
    BufferData(u32, isize, *const c_void, u32); BufferSubData(u32, isize, isize, *const c_void);
    MapBufferRange(u32, isize, isize, u32) -> *mut c_void; UnmapBuffer(u32) -> u8;
    PixelStorei(u32, i32); BindBuffer(u32, u32); BindFramebuffer(u32, u32); BindRenderbuffer(u32, u32); BindVertexArray(u32);
    TexImage2D(u32, i32, i32, i32, i32, i32, u32, u32, *const c_void); TexSubImage2D(u32, i32, i32, i32, i32, i32, u32, u32, *const c_void);
    TexImage3D(u32, i32, i32, i32, i32, i32, i32, u32, u32, *const c_void); TexSubImage3D(u32, i32, i32, i32, i32, i32, i32, i32, u32, u32, *const c_void);
    CompressedTexImage2D(u32, i32, u32, i32, i32, i32, i32, *const c_void); CompressedTexSubImage2D(u32, i32, i32, i32, i32, i32, u32, i32, *const c_void);
    CompressedTexImage3D(u32, i32, u32, i32, i32, i32, i32, i32, *const c_void); CompressedTexSubImage3D(u32, i32, i32, i32, i32, i32, i32, i32, u32, i32, *const c_void);
    ReadPixels(i32, i32, i32, i32, u32, u32, *mut c_void);
    RenderbufferStorage(u32, u32, i32, i32); RenderbufferStorageMultisample(u32, i32, u32, i32, i32); FramebufferRenderbuffer(u32, u32, u32, u32);
    BlitFramebuffer(i32, i32, i32, i32, i32, i32, i32, i32, u32, u32); CheckFramebufferStatus(u32) -> u32;
    Enable(u32); Disable(u32); IsEnabled(u32) -> u8; ColorMask(u8, u8, u8, u8); DepthMask(u8); StencilMaskSeparate(u32, u32);
    ClearColor(f32, f32, f32, f32); ClearDepthf(f32); ClearStencil(i32); Clear(u32); CopyTexSubImage2D(u32, i32, i32, i32, i32, i32, i32, i32);
    ClearBufferfv(u32, i32, *const f32); ClearBufferiv(u32, i32, *const i32); ClearBufferuiv(u32, i32, *const u32);
    DrawBuffers(i32, *const u32); GetTexParameteriv(u32, u32, *mut i32); GetTexParameterfv(u32, u32, *mut f32);
    GetSamplerParameteriv(u32, u32, *mut i32); GetSamplerParameterfv(u32, u32, *mut f32); GetBufferParameteriv(u32, u32, *mut i32);
    GetRenderbufferParameteriv(u32, u32, *mut i32); GetFramebufferAttachmentParameteriv(u32, u32, u32, *mut i32);
    GetVertexAttribiv(u32, u32, *mut i32); GetVertexAttribfv(u32, u32, *mut f32); GetVertexAttribIiv(u32, u32, *mut i32); GetVertexAttribIuiv(u32, u32, *mut u32);
    GetUniformfv(u32, i32, *mut f32); GetUniformiv(u32, i32, *mut i32); GetUniformuiv(u32, i32, *mut u32);
    Uniform1fv(i32, i32, *const f32); Uniform2fv(i32, i32, *const f32); Uniform3fv(i32, i32, *const f32); Uniform4fv(i32, i32, *const f32);
    Uniform1iv(i32, i32, *const f32); Uniform2iv(i32, i32, *const f32); Uniform3iv(i32, i32, *const f32); Uniform4iv(i32, i32, *const f32);
    Uniform1uiv(i32, i32, *const f32); Uniform2uiv(i32, i32, *const f32); Uniform3uiv(i32, i32, *const f32); Uniform4uiv(i32, i32, *const f32);
    UniformMatrix2fv(i32, i32, u8, *const f32); UniformMatrix3fv(i32, i32, u8, *const f32); UniformMatrix4fv(i32, i32, u8, *const f32);
    UniformMatrix2x3fv(i32, i32, u8, *const f32); UniformMatrix2x4fv(i32, i32, u8, *const f32); UniformMatrix3x2fv(i32, i32, u8, *const f32);
    UniformMatrix3x4fv(i32, i32, u8, *const f32); UniformMatrix4x2fv(i32, i32, u8, *const f32); UniformMatrix4x3fv(i32, i32, u8, *const f32);
    GetQueryiv(u32, u32, *mut i32); GetQueryObjectuiv(u32, u32, *mut u32);
    FenceSync(u32, u32) -> *mut c_void; ClientWaitSync(*mut c_void, u32, u64) -> u32; DeleteSync(*mut c_void); GetSynciv(*mut c_void, u32, i32, *mut i32, *mut i32);
    GetShaderPrecisionFormat(u32, u32, *mut i32, *mut i32); GetInternalformativ(u32, u32, u32, i32, *mut i32); GetGraphicsResetStatus() -> u32;
}

/// Extensions carry a suffix on ES 2.
fn find(ctx: &GlesContext, name: &str) -> *const c_void {
    if name == "glClearDepth" || name == "glDepthRange" {
        return ctx.proc(&format!("{name}f"));
    }
    ["", "OES", "EXT", "KHR", "ANGLE", "NV"].iter().map(|s| ctx.proc(&format!("{name}{s}"))).find(|p| !p.is_null()).unwrap_or(std::ptr::null())
}

/// Call a function of `Raw`; a missing one does nothing.
macro_rules! gl {
    ($s:ident . $n:ident ( $($a:expr),* )) => {
        // SAFETY: every caller checks the memory it passes; the context was
        // made current by the public function that got us here.
        match $s.f.$n { Some(f) => unsafe { f($($a),*) }, None => Default::default() }
    };
}
macro_rules! glp {
    ($s:ident . $n:ident ( $($a:expr),* )) => {
        match $s.f.$n { Some(f) => unsafe { f($($a),*) }, None => std::ptr::null_mut() }
    };
}

// --- state --------------------------------------------------------------------

#[derive(Default, Clone)]
struct Buffer {
    size: u64,
    /// Index data (`Some(true)`) or anything else; fixed by the first use.
    index: Option<bool>,
    /// A copy of index data, where the driver does not check indices.
    copy: Vec<u8>,
}

#[derive(Default, Clone, Copy)]
struct Attrib {
    enabled: bool,
    buffer: u32,
    /// Set when the buffer was deleted while still in use here.
    gone: Option<u64>,
    /// Bytes per vertex read, distance between them, where they start.
    bytes: u64,
    stride: u64,
    offset: u64,
    divisor: u32,
}

#[derive(Default, Clone)]
struct VertexArray {
    attribs: Vec<Attrib>,
    elements: u32,
}

/// `pixelStorei` values for one direction.
#[derive(Clone, Copy)]
struct Store {
    align: u64,
    row: u64,
    height: u64,
    skip_px: u64,
    skip_rows: u64,
    skip_images: u64,
}

const TIGHT: Store = Store { align: 1, row: 0, height: 0, skip_px: 0, skip_rows: 0, skip_images: 0 };

impl Store {
    fn new() -> Store {
        Store { align: 4, ..TIGHT }
    }

    /// Bytes from one row to the next.
    fn pitch(&self, w: u64, bpp: u64) -> Option<u64> {
        let row = if self.row > 0 { self.row } else { w };
        Some(row.checked_mul(bpp)?.checked_add(self.align - 1)? / self.align * self.align)
    }

    /// Bytes the driver touches for a `w` x `h` x `d` image.
    fn bytes(&self, w: u64, h: u64, d: u64, bpp: u64) -> Option<u64> {
        if w == 0 || h == 0 || d == 0 {
            return Some(0);
        }
        let pitch = self.pitch(w, bpp)?;
        let image = pitch.checked_mul(if self.height > 0 { self.height } else { h })?;
        let start = image.checked_mul(self.skip_images)?.checked_add(pitch.checked_mul(self.skip_rows)?)?.checked_add(self.skip_px.checked_mul(bpp)?)?;
        start.checked_add(image.checked_mul(d - 1)?)?.checked_add(pitch.checked_mul(h - 1)?)?.checked_add(w * bpp)
    }
}

/// The drawing buffer.
#[derive(Default)]
struct Back {
    /// Single-sample framebuffer and its colour buffer.
    fbo: u32,
    color: u32,
    /// Framebuffer drawn to, when multisampled.
    ms: u32,
    ms_color: u32,
    depth: u32,
    w: u32,
    h: u32,
}

#[derive(Clone, Copy)]
pub struct Options {
    pub version: u8,
    pub alpha: bool,
    pub depth: bool,
    pub stencil: bool,
    pub antialias: bool,
    pub premultiplied: bool,
    pub preserve: bool,
}

/// A picture being copied out of the graphics card.
struct Grab {
    buffer: u32,
    size: usize,
    sync: *mut c_void,
    w: u32,
    h: u32,
}

/// Pictures under way at once; more only add delay.
const MAX_GRABS: usize = 2;

pub struct WebGl {
    f: Raw,
    calls: Vec<*const c_void>,
    opt: Options,
    pub es3: bool,
    back: Back,
    /// The framebuffers the page bound (0: the drawing buffer).
    draw_fb: u32,
    read_fb: u32,
    /// `readBuffer(NONE)` / `drawBuffers([NONE])` on the drawing buffer.
    buffers: HashMap<u32, Buffer>,
    bound: HashMap<u32, u32>,
    arrays: HashMap<u32, VertexArray>,
    /// Vertex array 0 of the page: a real one, so the driver never reads
    /// vertices from an address.
    main_array: u32,
    array: u32,
    max_attribs: usize,
    /// Attributes each program reads.
    inputs: HashMap<u32, Vec<u32>>,
    program: u32,
    syncs: HashMap<u32, *mut c_void>,
    next_sync: u32,
    unpack: Store,
    pack: Store,
    flip: bool,
    premultiply: bool,
    /// An error found here rather than by the driver.
    error: u32,
    lost: bool,
    /// Drawn on since the last `present`.
    dirty: bool,
    /// Pictures on their way from the graphics card, oldest first, and
    /// buffers to use again (name, size).
    grabs: std::collections::VecDeque<Grab>,
    spare: Vec<(u32, usize)>,
    extensions: Vec<String>,
    // Dropped last: the driver's functions must outlive nothing here.
    ctx: GlesContext,
}

/// Pixels for a texture.
pub enum Pixels<'a> {
    None,
    /// Offset into the bound pixel-unpack buffer.
    Offset(isize),
    Bytes(&'a [u8]),
}

impl WebGl {
    pub fn new(w: u32, h: u32, opt: Options) -> Result<WebGl, String> {
        let ctx = match GlesContext::new(true) {
            Ok(c) => c,
            Err(_) if opt.version == 1 => GlesContext::new(false)?,
            Err(e) => return Err(e),
        };
        let f = Raw::load(&ctx);
        if f.GetError.is_none() || f.TexImage2D.is_none() || f.ReadPixels.is_none() || f.GetIntegerv.is_none() {
            return Err("the driver lacks basic functions".into());
        }
        let calls = CALLS
            .iter()
            .map(|(n, _, _)| find(&ctx, &format!("gl{}{}", n[..1].to_ascii_uppercase(), &n[1..])))
            .collect();
        let mut s = WebGl {
            f,
            calls,
            opt,
            es3: ctx.es3,
            back: Back::default(),
            draw_fb: 0,
            read_fb: 0,
            buffers: HashMap::new(),
            bound: HashMap::new(),
            arrays: HashMap::new(),
            main_array: 0,
            array: 0,
            max_attribs: 0,
            inputs: HashMap::new(),
            program: 0,
            syncs: HashMap::new(),
            next_sync: 1,
            unpack: Store::new(),
            pack: Store::new(),
            flip: false,
            premultiply: false,
            error: 0,
            lost: false,
            dirty: true,
            grabs: Default::default(),
            spare: Vec::new(),
            extensions: Vec::new(),
            ctx,
        };
        // SAFETY: GetString returns null or a string that lives as long as
        // the context.
        let ext = s.f.GetString.map_or(std::ptr::null(), |f| unsafe { f(0x1F03) });
        if !ext.is_null() {
            s.extensions = unsafe { CStr::from_ptr(ext) }.to_string_lossy().split_whitespace().map(str::to_owned).collect();
        }
        s.find_reset_status();
        s.max_attribs = s.int(0x8869).clamp(8, 32) as usize;
        s.main_array = s.gen(s.f.GenVertexArrays);
        gl!(s.BindVertexArray(s.main_array));
        s.arrays.insert(0, VertexArray { attribs: vec![Attrib::default(); s.max_attribs], elements: 0 });
        if opt.version == 2 {
            // Always on in WebGL 2.
            gl!(s.Enable(0x8D69));
        }
        s.resize(w, h);
        if s.back.fbo == 0 {
            return Err("no drawing buffer".into());
        }
        // The initial viewport and scissor box cover the canvas.
        for n in ["viewport", "scissor"] {
            s.call(op(n).unwrap(), &[0.0, 0.0, s.back.w as f64, s.back.h as f64]);
        }
        Ok(s)
    }

    /// The driver's extensions.
    pub fn extensions(&self) -> &[String] {
        &self.extensions
    }

    pub fn is_robust(&self) -> bool {
        self.ctx.robust
    }

    pub fn is_lost(&self) -> bool {
        self.lost
    }

    pub fn size(&self) -> (u32, u32) {
        (self.back.w, self.back.h)
    }

    /// Report an error with the next `get_error`.
    pub fn fail(&mut self, e: u32) {
        if self.error == 0 {
            self.error = e;
        }
    }

    fn int(&self, what: u32) -> i32 {
        // Some values are arrays; none is longer than this.
        let mut v = [0; 16];
        gl!(self.GetIntegerv(what, v.as_mut_ptr()));
        v[0]
    }

    fn gen(&self, f: Option<unsafe extern "system" fn(i32, *mut u32)>) -> u32 {
        let mut n = 0;
        if let Some(f) = f {
            // SAFETY: one name is written.
            unsafe { f(1, &mut n) };
        }
        n
    }

    // --- drawing buffer ---------------------------------------------------

    /// Run `f` with nothing masking clears and blits, then put the page's
    /// state back.
    fn unmasked(&mut self, f: impl FnOnce(&mut Self)) {
        let on: Vec<u32> = [0x0C11, 0x8C89].into_iter().filter(|c| (*c == 0x0C11 || self.es3) && gl!(self.IsEnabled(*c)) != 0).collect();
        let mut color = [0i32; 16];
        gl!(self.GetIntegerv(0x0C23, color.as_mut_ptr()));
        let (depth, front, back) = (self.int(0x0B72), self.int(0x0B98), self.int(0x8CA5));
        for c in &on {
            gl!(self.Disable(*c));
        }
        gl!(self.ColorMask(1, 1, 1, 1));
        gl!(self.DepthMask(1));
        gl!(self.StencilMaskSeparate(0x408, u32::MAX));
        f(self);
        for c in &on {
            gl!(self.Enable(*c));
        }
        gl!(self.ColorMask(color[0] as u8, color[1] as u8, color[2] as u8, color[3] as u8));
        gl!(self.DepthMask(depth as u8));
        gl!(self.StencilMaskSeparate(0x404, front as u32));
        gl!(self.StencilMaskSeparate(0x405, back as u32));
    }

    /// Clear everything attached to the current framebuffer to zero
    /// (`depth` to one).
    fn clear_attached(&mut self) {
        let (mut c, mut d) = ([0f32; 16], [0f32; 16]);
        gl!(self.GetFloatv(0x0C22, c.as_mut_ptr()));
        gl!(self.GetFloatv(0x0B73, d.as_mut_ptr()));
        let st = self.int(0x0B91);
        self.unmasked(|s| {
            gl!(s.ClearColor(0.0, 0.0, 0.0, if s.opt.alpha { 0.0 } else { 1.0 }));
            gl!(s.ClearDepthf(1.0));
            gl!(s.ClearStencil(0));
            gl!(s.Clear(0x4500));
        });
        gl!(self.ClearColor(c[0], c[1], c[2], c[3]));
        gl!(self.ClearDepthf(d[0]));
        gl!(self.ClearStencil(st));
    }

    /// Framebuffer the page's drawing goes to when it bound none.
    fn back_fbo(&self) -> u32 {
        if self.back.ms != 0 { self.back.ms } else { self.back.fbo }
    }

    fn real(&self, fb: u32) -> u32 {
        if fb == 0 { self.back_fbo() } else { fb }
    }

    fn rebind(&self) {
        if self.es3 {
            gl!(self.BindFramebuffer(DRAW_FB, self.real(self.draw_fb)));
            gl!(self.BindFramebuffer(READ_FB, self.real(self.read_fb)));
        } else {
            gl!(self.BindFramebuffer(FRAMEBUFFER, self.real(self.draw_fb)));
        }
    }

    fn free_back(&mut self) {
        let b = std::mem::take(&mut self.back);
        for fb in [b.fbo, b.ms] {
            gl!(self.DeleteFramebuffers(1, &fb));
        }
        for rb in [b.color, b.ms_color, b.depth] {
            gl!(self.DeleteRenderbuffers(1, &rb));
        }
    }

    /// Make the drawing buffer `w` x `h` and clear it.
    pub fn resize(&mut self, w: u32, h: u32) {
        if self.lost || !self.ctx.make_current() {
            return;
        }
        let max = (self.int(0x84E8).max(1) as u32).min(MAX_SIDE);
        let (w, h) = (w.clamp(1, max), h.clamp(1, max));
        self.free_back();
        while gl!(self.GetError()) != 0 && !self.lost {
            self.check_lost();
        }
        let bound = self.int(0x8CA7) as u32;
        let old_ms = self.opt.antialias && self.es3;
        for ms in [old_ms, false] {
            let mut b = Back { w, h, ..Default::default() };
            let samples = if ms { self.int(0x8D57).min(4) } else { 0 };
            // ES 2 has no 8-bit colour buffers without an extension.
            let deep = self.es3 || self.extensions.iter().any(|e| e == "GL_OES_rgb8_rgba8");
            let format = match (self.opt.alpha, deep) {
                (true, true) => 0x8058,
                (false, true) => 0x8051,
                (true, false) => 0x8056,
                (false, false) => 0x8D62,
            };
            let store = |s: &Self, samples: i32, format: u32| {
                let rb = s.gen(s.f.GenRenderbuffers);
                gl!(s.BindRenderbuffer(RENDERBUFFER, rb));
                if samples > 0 {
                    gl!(s.RenderbufferStorageMultisample(RENDERBUFFER, samples, format, w as i32, h as i32));
                } else {
                    gl!(s.RenderbufferStorage(RENDERBUFFER, format, w as i32, h as i32));
                }
                rb
            };
            b.fbo = self.gen(self.f.GenFramebuffers);
            gl!(self.BindFramebuffer(FRAMEBUFFER, b.fbo));
            b.color = store(self, 0, format);
            gl!(self.FramebufferRenderbuffer(FRAMEBUFFER, COLOR0, RENDERBUFFER, b.color));
            if samples > 0 {
                b.ms = self.gen(self.f.GenFramebuffers);
                gl!(self.BindFramebuffer(FRAMEBUFFER, b.ms));
                b.ms_color = store(self, samples, format);
                gl!(self.FramebufferRenderbuffer(FRAMEBUFFER, COLOR0, RENDERBUFFER, b.ms_color));
            }
            if self.opt.depth || self.opt.stencil {
                let packed = self.es3 || self.extensions.iter().any(|e| e == "GL_OES_packed_depth_stencil");
                let (format, at): (u32, &[u32]) = match (packed, self.opt.depth) {
                    (true, _) => (0x88F0, &[0x8D00, 0x8D20]),
                    (false, true) => (0x81A5, &[0x8D00]),
                    (false, false) => (0x8D48, &[0x8D20]),
                };
                b.depth = store(self, samples, format);
                for a in at {
                    gl!(self.FramebufferRenderbuffer(FRAMEBUFFER, *a, RENDERBUFFER, b.depth));
                }
            }
            self.back = b;
            if gl!(self.CheckFramebufferStatus(FRAMEBUFFER)) == 0x8CD5 && gl!(self.GetError()) == 0 {
                self.clear_attached();
                break;
            }
            self.free_back();
        }
        gl!(self.BindRenderbuffer(RENDERBUFFER, bound));
        self.rebind();
        self.dirty = true;
    }

    /// Bring the single-sample copy up to date and bind it for reading.
    /// Returns whether bindings changed.
    fn resolve(&mut self) -> bool {
        if self.back.ms == 0 {
            return false;
        }
        self.unmasked(|s| {
            let (w, h) = (s.back.w as i32, s.back.h as i32);
            gl!(s.BindFramebuffer(READ_FB, s.back.ms));
            gl!(s.BindFramebuffer(DRAW_FB, s.back.fbo));
            gl!(s.BlitFramebuffer(0, 0, w, h, 0, 0, w, h, 0x4000, 0x2600));
            gl!(s.BindFramebuffer(READ_FB, s.back.fbo));
        });
        true
    }

    /// Run `f` with the page's read framebuffer readable.
    fn readable(&mut self, f: impl FnOnce(&mut Self)) {
        let changed = self.read_fb == 0 && self.resolve();
        if changed {
            gl!(self.BindFramebuffer(DRAW_FB, self.real(self.draw_fb)));
        }
        f(self);
        if changed {
            self.rebind();
        }
    }

    /// Which function tells of a lost context. Having an address for a name
    /// does not mean that the driver has the function: Android's loader
    /// hands out stubs that return garbage.
    fn find_reset_status(&mut self) {
        let has = |n: &str| self.extensions.iter().any(|e| e == n);
        let name = match () {
            _ if !self.ctx.robust => None,
            _ if has("GL_KHR_robustness") => Some("glGetGraphicsResetStatusKHR"),
            _ if has("GL_EXT_robustness") => Some("glGetGraphicsResetStatusEXT"),
            _ => None,
        };
        let p = name.map_or(std::ptr::null(), |n| self.ctx.proc(n));
        // SAFETY: the signature is the extensions'; null becomes None.
        self.f.GetGraphicsResetStatus = unsafe { std::mem::transmute::<*const c_void, Option<unsafe extern "system" fn() -> u32>>(p) };
    }

    fn check_lost(&mut self) {
        if let Some(f) = self.f.GetGraphicsResetStatus {
            // SAFETY: no arguments; the context is current.
            if unsafe { f() } != 0 {
                self.lost = true;
            }
        }
    }

    /// The drawing buffer's pixels, top row first, as straight RGBA.
    pub fn pixels(&mut self) -> Option<RgbaImage> {
        if self.lost || !self.ctx.make_current() {
            return None;
        }
        let (w, h) = (self.back.w, self.back.h);
        let row = w as usize * 4;
        let mut v = vec![0u8; row * h as usize];
        let changed = self.resolve();
        if !changed {
            gl!(self.BindFramebuffer(if self.es3 { READ_FB } else { FRAMEBUFFER }, self.back.fbo));
        }
        self.with_pack(TIGHT, |s| gl!(s.ReadPixels(0, 0, w as i32, h as i32, RGBA, UBYTE, v.as_mut_ptr().cast())));
        self.rebind();
        self.check_lost();
        for y in 0..h as usize / 2 {
            let (a, b) = v.split_at_mut((h as usize - 1 - y) * row);
            a[y * row..(y + 1) * row].swap_with_slice(&mut b[..row]);
        }
        self.straighten(&mut v);
        (!self.lost).then_some(RgbaImage { width: w, height: h, natural: (w as f32, h as f32), pixels: v })
    }

    /// Premultiplied to straight alpha.
    fn straighten(&self, v: &mut [u8]) {
        if !self.opt.alpha || !self.opt.premultiplied {
            return;
        }
        for p in v.chunks_exact_mut(4) {
            let a = p[3] as u32;
            if a != 255 && a != 0 {
                for c in &mut p[..3] {
                    *c = ((*c as u32 * 255 + a / 2) / a).min(255) as u8;
                }
            }
        }
    }

    /// What to show, if there is something new. Where the driver can, the
    /// picture is copied out while the page goes on, and a later call
    /// returns it (see `waiting`).
    pub fn present(&mut self) -> Option<RgbaImage> {
        if self.lost {
            self.grabs.clear();
            self.dirty = false;
            return None;
        }
        if !self.dirty && self.grabs.is_empty() {
            return None;
        }
        if !self.ctx.make_current() {
            return None;
        }
        let mut out = None;
        while self.collect(self.dirty && self.grabs.len() >= MAX_GRABS, &mut out) {}
        if !std::mem::take(&mut self.dirty) {
            return out;
        }
        if !self.grab() {
            // What is under way is older than this.
            while self.collect(true, &mut out) {}
            out = self.pixels().or(out);
        }
        self.after_present();
        out
    }

    /// Whether a picture is still on its way.
    pub fn waiting(&self) -> bool {
        !self.grabs.is_empty()
    }

    /// Start to copy the drawing buffer; false if that cannot be done.
    fn grab(&mut self) -> bool {
        let f = &self.f;
        if !self.es3 || f.FenceSync.is_none() || f.ClientWaitSync.is_none() || f.MapBufferRange.is_none() || f.UnmapBuffer.is_none() {
            return false;
        }
        let (w, h) = (self.back.w, self.back.h);
        let size = w as usize * h as usize * 4;
        let spare = std::mem::take(&mut self.spare);
        let mut buffer = 0;
        for (n, s) in spare {
            if s == size && buffer == 0 {
                buffer = n;
            } else {
                gl!(self.DeleteBuffers(1, &n));
            }
        }
        let fresh = buffer == 0;
        if fresh {
            gl!(self.GenBuffers(1, &mut buffer));
        }
        if buffer == 0 {
            return false;
        }
        if !self.resolve() {
            gl!(self.BindFramebuffer(READ_FB, self.back.fbo));
        }
        self.with_pack(TIGHT, |s| {
            gl!(s.BindBuffer(PACK_BUFFER, buffer));
            if fresh {
                // STREAM_READ
                gl!(s.BufferData(PACK_BUFFER, size as isize, std::ptr::null(), 0x88E1));
            }
            gl!(s.ReadPixels(0, 0, w as i32, h as i32, RGBA, UBYTE, std::ptr::null_mut()));
            gl!(s.BindBuffer(PACK_BUFFER, 0));
        });
        self.rebind();
        let sync = glp!(self.FenceSync(0x9117, 0));
        if sync.is_null() {
            gl!(self.DeleteBuffers(1, &buffer));
            return false;
        }
        self.grabs.push_back(Grab { buffer, size, sync, w, h });
        true
    }

    /// Take the oldest picture under way if it has arrived, or wait for it.
    fn collect(&mut self, wait: bool, out: &mut Option<RgbaImage>) -> bool {
        let Some(g) = self.grabs.front() else { return false };
        // Flush, so that it does arrive; wait for a second at most.
        let r = gl!(self.ClientWaitSync(g.sync, 1, if wait { 1_000_000_000 } else { 0 }));
        if r == 0x911B && !wait {
            return false;
        }
        let g = self.grabs.pop_front().unwrap();
        gl!(self.DeleteSync(g.sync));
        if matches!(r, 0x911A | 0x911C) {
            let before = self.bound(PACK_BUFFER);
            gl!(self.BindBuffer(PACK_BUFFER, g.buffer));
            let p = glp!(self.MapBufferRange(PACK_BUFFER, 0, g.size as isize, 1));
            if !p.is_null() {
                let row = g.w as usize * 4;
                // SAFETY: `size` bytes were mapped for reading.
                let src = unsafe { std::slice::from_raw_parts(p as *const u8, g.size) };
                let mut v = Vec::with_capacity(g.size);
                src.chunks_exact(row).rev().for_each(|r| v.extend_from_slice(r));
                gl!(self.UnmapBuffer(PACK_BUFFER));
                self.straighten(&mut v);
                *out = Some(RgbaImage { width: g.w, height: g.h, natural: (g.w as f32, g.h as f32), pixels: v });
            }
            gl!(self.BindBuffer(PACK_BUFFER, before));
        }
        self.spare.push((g.buffer, g.size));
        self.check_lost();
        true
    }

    /// Unless the page keeps it, the drawing buffer is cleared once shown.
    fn after_present(&mut self) {
        if !self.opt.preserve && !self.lost {
            gl!(self.BindFramebuffer(FRAMEBUFFER, self.back_fbo()));
            self.clear_attached();
            self.rebind();
        }
    }

    /// Run `f` with other `pixelStorei` values for reading and no buffer.
    fn with_pack(&mut self, p: Store, f: impl FnOnce(&mut Self)) {
        let set = |s: &Self, p: &Store| {
            gl!(s.PixelStorei(0x0D05, p.align as i32));
            if s.es3 {
                gl!(s.PixelStorei(0x0D02, p.row as i32));
                gl!(s.PixelStorei(0x0D03, p.skip_rows as i32));
                gl!(s.PixelStorei(0x0D04, p.skip_px as i32));
            }
        };
        let buffer = self.bound(PACK_BUFFER);
        if buffer != 0 {
            gl!(self.BindBuffer(PACK_BUFFER, 0));
        }
        set(self, &p);
        f(self);
        let old = self.pack;
        set(self, &old);
        if buffer != 0 {
            gl!(self.BindBuffer(PACK_BUFFER, buffer));
        }
    }

    fn with_unpack(&mut self, p: Store, f: impl FnOnce(&mut Self)) {
        let set = |s: &Self, p: &Store| {
            gl!(s.PixelStorei(0x0CF5, p.align as i32));
            if s.es3 {
                gl!(s.PixelStorei(0x0CF2, p.row as i32));
                gl!(s.PixelStorei(0x0CF3, p.skip_rows as i32));
                gl!(s.PixelStorei(0x0CF4, p.skip_px as i32));
                gl!(s.PixelStorei(0x806E, p.height as i32));
                gl!(s.PixelStorei(0x806D, p.skip_images as i32));
            }
        };
        let buffer = self.bound(UNPACK_BUFFER);
        if buffer != 0 {
            gl!(self.BindBuffer(UNPACK_BUFFER, 0));
        }
        set(self, &p);
        f(self);
        let old = self.unpack;
        set(self, &old);
        if buffer != 0 {
            gl!(self.BindBuffer(UNPACK_BUFFER, buffer));
        }
    }

    // --- calls --------------------------------------------------------------

    fn bound(&self, target: u32) -> u32 {
        if target == ELEMENT_BUFFER {
            return self.arrays.get(&self.array).map_or(0, |a| a.elements);
        }
        self.bound.get(&target).copied().unwrap_or(0)
    }

    fn vao(&mut self) -> &mut VertexArray {
        let n = self.max_attribs;
        let a = self.arrays.entry(self.array).or_default();
        a.attribs.resize(n, Attrib::default());
        a
    }

    /// Whether `count` indices of `size` bytes at `offset` are inside the
    /// bound index buffer; also the largest of them if it matters.
    fn indices(&self, count: u64, ty: u32, offset: f64) -> Result<Option<u64>, u32> {
        let size = match ty {
            0x1401 => 1u64,
            0x1403 => 2,
            0x1405 => 4,
            _ => return Err(INVALID_ENUM),
        };
        if offset < 0.0 {
            return Err(INVALID_VALUE);
        }
        let b = self.buffers.get(&self.bound(ELEMENT_BUFFER)).ok_or(INVALID_OPERATION)?;
        let from = offset as u64;
        if from % size != 0 || count.checked_mul(size).and_then(|n| n.checked_add(from)).map_or(true, |e| e > b.size) {
            return Err(INVALID_OPERATION);
        }
        if self.ctx.robust {
            return Ok(None);
        }
        let end = (from + count * size) as usize;
        let data = b.copy.get(from as usize..end).ok_or(INVALID_OPERATION)?;
        let restart = if self.opt.version == 2 { u64::MAX >> (64 - 8 * size) } else { u64::MAX };
        let max = data
            .chunks_exact(size as usize)
            .map(|c| c.iter().rev().fold(0u64, |n, b| n << 8 | *b as u64))
            .filter(|i| *i != restart)
            .max();
        Ok(Some(max.map_or(0, |m| m + 1)))
    }

    /// Whether the enabled attributes have data for `vertices` (if known)
    /// and `instances`.
    fn inputs_ok(&self, vertices: Option<u64>, instances: u64) -> bool {
        let Some(a) = self.arrays.get(&self.array) else { return false };
        let used = self.inputs.get(&self.program);
        a.attribs.iter().enumerate().all(|(i, a)| {
            if !a.enabled {
                return true;
            }
            let size = match a.gone {
                Some(n) => n,
                None => match self.buffers.get(&a.buffer) {
                    Some(b) => b.size,
                    None => return false,
                },
            };
            if !used.is_some_and(|u| u.contains(&(i as u32))) {
                return true;
            }
            let n = match (a.divisor, vertices) {
                (0, None) => return true,
                (0, Some(v)) => v,
                (d, _) => instances.div_ceil(d as u64),
            };
            n == 0 || (n - 1).checked_mul(a.stride).and_then(|o| o.checked_add(a.offset + a.bytes)).is_some_and(|e| e <= size)
        })
    }

    /// Checks before a drawing call; false: do not draw.
    fn may_draw(&mut self, vertices: Result<Option<u64>, u32>, instances: f64) -> bool {
        let e = match vertices {
            _ if instances < 0.0 => INVALID_VALUE,
            Err(e) => e,
            Ok(v) if !self.inputs_ok(v, instances as u64) => INVALID_OPERATION,
            Ok(_) => {
                if self.draw_fb == 0 {
                    self.dirty = true;
                }
                return true;
            }
        };
        self.fail(e);
        false
    }

    /// Call number `n` of [`CALLS`]. Returns NaN once the context is lost.
    pub fn call(&mut self, n: usize, args: &[f64]) -> f64 {
        if self.lost || n >= Op::Count as usize || !self.ctx.make_current() {
            return f64::NAN;
        }
        let p = self.calls[n];
        if p.is_null() {
            self.fail(INVALID_OPERATION);
            return 0.0;
        }
        let mut v = [0.0; 12];
        for (d, s) in v.iter_mut().zip(args) {
            *d = if s.is_nan() { 0.0 } else { *s };
        }
        // SAFETY: `n` is in range, so this is one of the enum's values.
        let op: Op = unsafe { std::mem::transmute::<usize, Op>(n) };
        if !self.before(op, &mut v) {
            return 0.0;
        }
        // SAFETY: `before` has checked everything the driver would not.
        let r = unsafe { invoke(n, p, &v) };
        self.after(op, &v);
        r
    }

    /// Checks and translations before a call; false: skip it.
    fn before(&mut self, op: Op, a: &mut [f64; 12]) -> bool {
        let e = |i: usize| a[i] as i64 as u32;
        let v2 = self.opt.version == 2;
        match op {
            Op::bindFramebuffer => {
                let (t, fb) = (e(0), e(1));
                match t {
                    FRAMEBUFFER => (self.draw_fb, self.read_fb) = (fb, fb),
                    DRAW_FB if v2 => self.draw_fb = fb,
                    READ_FB if v2 => self.read_fb = fb,
                    _ => {
                        self.fail(INVALID_ENUM);
                        return false;
                    }
                }
                a[1] = self.real(fb) as f64;
            }
            Op::bindBuffer | Op::bindBufferBase | Op::bindBufferRange => {
                let t = e(0);
                let b = if op == Op::bindBuffer { e(1) } else { e(2) };
                let known = matches!(t, ARRAY_BUFFER | ELEMENT_BUFFER) || (v2 && matches!(t, PACK_BUFFER | UNPACK_BUFFER | 0x8A11 | 0x8C8E | 0x8F36 | 0x8F37));
                if !known {
                    self.fail(INVALID_ENUM);
                    return false;
                }
                if b != 0 {
                    let index = t == ELEMENT_BUFFER;
                    let e = self.buffers.entry(b).or_default();
                    // Index buffers hold only indices, so they can be checked.
                    match e.index {
                        Some(i) if i != index && !matches!(t, 0x8F36 | 0x8F37) => {
                            self.fail(INVALID_OPERATION);
                            return false;
                        }
                        None if !matches!(t, 0x8F36 | 0x8F37) => e.index = Some(index),
                        _ => {}
                    }
                }
                if t == ELEMENT_BUFFER {
                    self.vao().elements = b;
                } else {
                    self.bound.insert(t, b);
                }
            }
            Op::bindTexture => {
                if !(matches!(e(0), 0x0DE1 | 0x8513) || (v2 && matches!(e(0), 0x806F | 0x8C1A))) {
                    self.fail(INVALID_ENUM);
                    return false;
                }
            }
            Op::bindVertexArray => {
                self.array = e(0);
                if self.array == 0 {
                    a[0] = self.main_array as f64;
                }
                self.vao();
            }
            Op::enable | Op::disable | Op::isEnabled => {
                let ok = matches!(e(0), 0x0BE2 | 0x0B44 | 0x0B71 | 0x0BD0 | 0x8037 | 0x809E | 0x80A0 | 0x0C11 | 0x0B90) || (v2 && e(0) == 0x8C89);
                if !ok {
                    self.fail(INVALID_ENUM);
                    return false;
                }
            }
            Op::enableVertexAttribArray | Op::disableVertexAttribArray | Op::vertexAttribDivisor | Op::vertexAttribPointer | Op::vertexAttribIPointer => {
                let i = e(0) as usize;
                if i >= self.max_attribs {
                    self.fail(INVALID_VALUE);
                    return false;
                }
                match op {
                    Op::enableVertexAttribArray => self.vao().attribs[i].enabled = true,
                    Op::disableVertexAttribArray => self.vao().attribs[i].enabled = false,
                    Op::vertexAttribDivisor => self.vao().attribs[i].divisor = e(1),
                    _ => return self.attrib_pointer(op, i, a),
                }
            }
            Op::drawArrays | Op::drawArraysInstanced => {
                let n = if op == Op::drawArrays { 1.0 } else { a[3] };
                let v = if a[1] < 0.0 || a[2] < 0.0 { Err(INVALID_VALUE) } else { Ok(Some(if a[2] == 0.0 { 0 } else { (a[1] + a[2]) as u64 })) };
                return self.may_draw(v, n);
            }
            Op::drawElements | Op::drawElementsInstanced | Op::drawRangeElements => {
                let (count, ty, offset) = if op == Op::drawRangeElements { (a[3], e(4), a[5]) } else { (a[1], e(2), a[3]) };
                let n = if op == Op::drawElementsInstanced { a[4] } else { 1.0 };
                let v = if count < 0.0 { Err(INVALID_VALUE) } else { self.indices(count as u64, ty, offset) };
                return self.may_draw(v, n);
            }
            Op::clear | Op::clearBufferfi => self.dirty |= self.draw_fb == 0,
            Op::pixelStorei => return self.pixel_store(e(0), a[1]),
            Op::readBuffer => {
                if self.read_fb == 0 {
                    // The drawing buffer has one colour buffer.
                    match e(0) {
                        0x0405 => a[0] = COLOR0 as f64,
                        0 => {}
                        _ => {
                            self.fail(INVALID_OPERATION);
                            return false;
                        }
                    }
                }
            }
            Op::blitFramebuffer => {
                self.dirty |= self.draw_fb == 0;
                if self.read_fb == 0 && self.back.ms != 0 && self.draw_fb != 0 {
                    let (p, v) = (self.calls[Op::blitFramebuffer as usize], *a);
                    // SAFETY: only numbers are passed.
                    self.readable(|_| unsafe {
                        invoke(Op::blitFramebuffer as usize, p, &v);
                    });
                    return false;
                }
            }
            Op::copyTexSubImage2D | Op::copyTexSubImage3D => {
                if self.read_fb == 0 && self.back.ms != 0 {
                    let (p, v) = (self.calls[op as usize], *a);
                    // SAFETY: only numbers are passed.
                    self.readable(|_| unsafe {
                        invoke(op as usize, p, &v);
                    });
                    return false;
                }
            }
            Op::copyTexImage2D => {
                self.copy_tex_image(a);
                return false;
            }
            Op::renderbufferStorage | Op::renderbufferStorageMultisample => {
                self.renderbuffer(op, a);
                return false;
            }
            Op::texStorage2D | Op::texStorage3D => {
                self.tex_storage(op, a);
                return false;
            }
            Op::framebufferRenderbuffer | Op::framebufferTexture2D | Op::framebufferTextureLayer => {
                // The drawing buffer's attachments are not the page's.
                let fb = if e(0) == READ_FB { self.read_fb } else { self.draw_fb };
                if fb == 0 {
                    self.fail(INVALID_OPERATION);
                    return false;
                }
            }
            Op::copyBufferSubData => {
                let (from, to) = (self.bound(e(0)), self.bound(e(1)));
                let (Some(s), Some(d)) = (self.buffers.get(&from).cloned(), self.buffers.get(&to)) else {
                    self.fail(INVALID_OPERATION);
                    return false;
                };
                if (s.index == Some(true)) != (d.index == Some(true)) {
                    self.fail(INVALID_OPERATION);
                    return false;
                }
                let (r, w, n) = (a[2] as usize, a[3] as usize, a[4] as usize);
                if a[2..5].iter().all(|v| *v >= 0.0) && !d.copy.is_empty() {
                    if let (Some(s), Some(d)) = (s.copy.get(r..r.saturating_add(n)), self.buffers.get_mut(&to).and_then(|b| b.copy.get_mut(w..w.saturating_add(n)))) {
                        d.copy_from_slice(s);
                    }
                }
            }
            Op::useProgram => self.program = e(0),
            _ => {}
        }
        true
    }

    fn after(&mut self, op: Op, a: &[f64; 12]) {
        match op {
            Op::linkProgram => {
                let p = a[0] as u32;
                let mut found = Vec::new();
                for i in 0..self.program_int(p, 0x8B89).clamp(0, 64) {
                    let Some((name, size, ty)) = self.active("attrib", p, i as u32) else { continue };
                    let Ok(c) = CString::new(name) else { continue };
                    let at = gl!(self.GetAttribLocation(p, c.as_ptr()));
                    if at >= 0 {
                        // Matrices take one place per column.
                        let cols = match ty {
                            0x8B5A | 0x8B65 | 0x8B66 => 2,
                            0x8B5B | 0x8B67 | 0x8B68 => 3,
                            0x8B5C | 0x8B69 | 0x8B6A => 4,
                            _ => 1,
                        };
                        found.extend(at as u32..at as u32 + cols * size.max(1) as u32);
                    }
                }
                self.inputs.insert(p, found);
            }
            _ => {}
        }
    }

    fn attrib_pointer(&mut self, op: Op, i: usize, a: &[f64; 12]) -> bool {
        let int = op == Op::vertexAttribIPointer;
        let (stride, offset) = if int { (a[3], a[4]) } else { (a[4], a[5]) };
        let buffer = self.bound(ARRAY_BUFFER);
        let unit = match a[2] as u32 {
            0x1400 | 0x1401 => 1u64,
            0x1402 | 0x1403 | 0x140B => 2,
            0x1404 | 0x1405 | 0x1406 => 4,
            0x8368 | 0x8D9F => 4,
            _ => {
                self.fail(INVALID_ENUM);
                return false;
            }
        };
        let packed = matches!(a[2] as u32, 0x8368 | 0x8D9F);
        if !(1.0..=4.0).contains(&a[1]) || !(0.0..=255.0).contains(&stride) || !(0.0..=1e15).contains(&offset) {
            self.fail(INVALID_VALUE);
            return false;
        }
        let bytes = if packed { 4 } else { unit * a[1] as u64 };
        // An offset without a buffer would be an address.
        if (buffer == 0 && offset != 0.0) || offset as u64 % unit != 0 || stride as u64 % unit != 0 {
            self.fail(INVALID_OPERATION);
            return false;
        }
        let at = &mut self.vao().attribs[i];
        (at.buffer, at.gone, at.bytes, at.offset) = (buffer, None, bytes, offset as u64);
        at.stride = if stride > 0.0 { stride as u64 } else { bytes };
        true
    }

    fn pixel_store(&mut self, what: u32, v: f64) -> bool {
        match what {
            0x9240 => self.flip = v != 0.0,
            0x9241 => self.premultiply = v != 0.0,
            // Colour space conversion: images are taken as they are.
            0x9243 => {}
            _ => {
                if v < 0.0 || (matches!(what, 0x0CF5 | 0x0D05) && !matches!(v as i32, 1 | 2 | 4 | 8)) {
                    self.fail(INVALID_VALUE);
                    return false;
                }
                let n = v as u64;
                let v2 = self.opt.version == 2;
                match what {
                    0x0CF5 => self.unpack.align = n,
                    0x0D05 => self.pack.align = n,
                    0x0CF2 if v2 => self.unpack.row = n,
                    0x0CF3 if v2 => self.unpack.skip_rows = n,
                    0x0CF4 if v2 => self.unpack.skip_px = n,
                    0x806E if v2 => self.unpack.height = n,
                    0x806D if v2 => self.unpack.skip_images = n,
                    0x0D02 if v2 => self.pack.row = n,
                    0x0D03 if v2 => self.pack.skip_rows = n,
                    0x0D04 if v2 => self.pack.skip_px = n,
                    _ => {
                        self.fail(INVALID_ENUM);
                        return false;
                    }
                }
                return true;
            }
        }
        false
    }

    // --- memory that starts out zero ----------------------------------------

    fn renderbuffer(&mut self, op: Op, a: &mut [f64; 12]) {
        let ms = op == Op::renderbufferStorageMultisample;
        let (f, w, h) = if ms { (2, 3, 4) } else { (1, 2, 3) };
        let samples = if ms { a[1].max(1.0) } else { 1.0 };
        if a[w] * a[h] * samples * 4.0 > MAX_BYTES as f64 {
            return self.fail(OUT_OF_MEMORY);
        }
        if a[f] as u32 == 0x84F9 {
            a[f] = 0x88F0 as f64;
        }
        let rb = self.int(0x8CA7) as u32;
        while gl!(self.GetError()) != 0 {
            self.check_lost();
            if self.lost {
                return;
            }
        }
        // SAFETY: only numbers are passed.
        unsafe { invoke(op as usize, self.calls[op as usize], &a[..]) };
        let e = gl!(self.GetError());
        if e != 0 {
            return self.fail(e);
        }
        if rb == 0 || a[w] < 1.0 || a[h] < 1.0 {
            return;
        }
        let format = a[f] as u32;
        let fb = self.gen(self.f.GenFramebuffers);
        gl!(self.BindFramebuffer(FRAMEBUFFER, fb));
        let at: &[u32] = match format {
            0x81A5 | 0x81A6 | 0x8CAC => &[0x8D00],
            0x8D48 => &[0x8D20],
            0x88F0 | 0x8CAD => &[0x8D00, 0x8D20],
            _ => &[COLOR0],
        };
        for p in at {
            gl!(self.FramebufferRenderbuffer(FRAMEBUFFER, *p, RENDERBUFFER, rb));
        }
        if gl!(self.CheckFramebufferStatus(FRAMEBUFFER)) == 0x8CD5 {
            let kind = format_of(format).map_or(0, |(f, t)| if matches!(f, 0x8D94 | 0x8228 | 0x8D99) { if matches!(t, 0x1400 | 0x1402 | 0x1404) { 1 } else { 2 } } else { 0 });
            match kind {
                0 => self.clear_attached(),
                1 => self.unmasked(|s| gl!(s.ClearBufferiv(0x1800, 0, [0i32; 4].as_ptr()))),
                _ => self.unmasked(|s| gl!(s.ClearBufferuiv(0x1800, 0, [0u32; 4].as_ptr()))),
            }
        }
        gl!(self.DeleteFramebuffers(1, &fb));
        self.rebind();
        let _ = gl!(self.GetError());
    }

    fn tex_storage(&mut self, op: Op, a: &[f64; 12]) {
        let three = op == Op::texStorage3D;
        let (target, levels, format) = (a[0] as u32, a[1] as i32, a[2] as u32);
        let (w, h, d) = (a[3], a[4], if three { a[5] } else { 1.0 });
        let faces = if target == 0x8513 { 6.0 } else { 1.0 };
        let compressed = block(format);
        let bpp = match compressed {
            Some((bw, bh, n)) => n as f64 / (bw * bh) as f64,
            None => format_of(format).and_then(|(f, t)| bytes_per_pixel(f, t)).unwrap_or(16) as f64,
        };
        if w * h * d * faces * bpp > MAX_BYTES as f64 {
            return self.fail(OUT_OF_MEMORY);
        }
        while gl!(self.GetError()) != 0 {
            self.check_lost();
            if self.lost {
                return;
            }
        }
        // SAFETY: only numbers are passed.
        unsafe { invoke(op as usize, self.calls[op as usize], &a[..]) };
        let e = gl!(self.GetError());
        if e != 0 {
            return self.fail(e);
        }
        let targets: Vec<u32> = if target == 0x8513 { (0x8515..0x851B).collect() } else { vec![target] };
        self.with_unpack(TIGHT, |s| {
            for l in 0..levels {
                let side = |v: f64| (v as i32 >> l).max(1);
                let (w, h, d) = (side(w), side(h), if target == 0x8C1A { d as i32 } else { side(d) });
                let bytes = match compressed {
                    Some((bw, bh, n)) => (w as u64).div_ceil(bw) * (h as u64).div_ceil(bh) * n,
                    None => (w as u64 * h as u64) * bpp as u64,
                };
                let zero = vec![0u8; bytes as usize * d as usize];
                let p = zero.as_ptr().cast::<c_void>();
                for &t in &targets {
                    match (compressed, format_of(format), three) {
                        (Some(_), _, false) => gl!(s.CompressedTexSubImage2D(t, l, 0, 0, w, h, format, zero.len() as i32, p)),
                        (Some(_), _, true) => gl!(s.CompressedTexSubImage3D(t, l, 0, 0, 0, w, h, d, format, zero.len() as i32, p)),
                        (None, Some((f, ty)), false) => gl!(s.TexSubImage2D(t, l, 0, 0, w, h, f, ty, p)),
                        (None, Some((f, ty)), true) => gl!(s.TexSubImage3D(t, l, 0, 0, 0, w, h, d, f, ty, p)),
                        _ => {}
                    }
                }
            }
        });
        let _ = gl!(self.GetError());
    }

    /// Pixels outside the framebuffer must come out as zero, which ES
    /// leaves open: make the image first, then copy what there is.
    fn copy_tex_image(&mut self, a: &[f64; 12]) {
        let (t, l, f) = (a[0] as u32, a[1] as i32, a[2] as u32);
        let (x, y, w, h) = (a[3] as i32, a[4] as i32, a[5] as i32, a[6] as i32);
        if w < 0 || h < 0 || a[7] != 0.0 {
            return self.fail(INVALID_VALUE);
        }
        let (format, ty) = if matches!(f, 0x1906..=0x190A) { (f, UBYTE) } else { format_of(f).unwrap_or((RGBA, UBYTE)) };
        self.tex_image(&[t as f64, l as f64, f as f64, w as f64, h as f64, 0.0, format as f64, ty as f64], false, false, Pixels::None);
        self.readable(|s| gl!(s.CopyTexSubImage2D(t, l, 0, 0, x, y, w, h)));
    }

    // --- data ---------------------------------------------------------------

    /// `bufferData`: contents, or a size to fill with zeros.
    pub fn buffer_data(&mut self, target: u32, data: Result<&[u8], f64>, usage: u32) {
        if self.lost || !self.ctx.make_current() {
            return;
        }
        let zero;
        let bytes = match data {
            Ok(b) => b,
            Err(n) if (0.0..=MAX_BYTES as f64).contains(&n) => {
                zero = vec![0u8; n as usize];
                &zero
            }
            Err(n) => return self.fail(if n < 0.0 { INVALID_VALUE } else { OUT_OF_MEMORY }),
        };
        if bytes.len() as u64 > MAX_BYTES {
            return self.fail(OUT_OF_MEMORY);
        }
        let b = self.bound(target);
        let keep = !self.ctx.robust;
        let Some(e) = self.buffers.get_mut(&b).filter(|_| b != 0) else { return self.fail(INVALID_OPERATION) };
        e.size = bytes.len() as u64;
        e.copy = if keep && e.index != Some(false) { bytes.to_vec() } else { Vec::new() };
        gl!(self.BufferData(target, bytes.len() as isize, bytes.as_ptr().cast(), usage));
    }

    pub fn buffer_sub_data(&mut self, target: u32, offset: f64, bytes: &[u8]) {
        if self.lost || !self.ctx.make_current() {
            return;
        }
        let b = self.bound(target);
        let Some(e) = self.buffers.get_mut(&b).filter(|_| b != 0) else { return self.fail(INVALID_OPERATION) };
        if offset < 0.0 || offset + bytes.len() as f64 > e.size as f64 {
            return self.fail(INVALID_VALUE);
        }
        if let Some(d) = e.copy.get_mut(offset as usize..offset as usize + bytes.len()) {
            d.copy_from_slice(bytes);
        }
        gl!(self.BufferSubData(target, offset as isize, bytes.len() as isize, bytes.as_ptr().cast()));
    }

    /// `getBufferSubData`
    pub fn read_buffer(&mut self, target: u32, offset: f64, out: &mut [u8]) {
        if self.lost || out.is_empty() || !self.ctx.make_current() {
            return;
        }
        let Some(size) = self.buffers.get(&self.bound(target)).map(|b| b.size) else { return self.fail(INVALID_OPERATION) };
        if offset < 0.0 || offset + out.len() as f64 > size as f64 {
            return self.fail(INVALID_VALUE);
        }
        let p = glp!(self.MapBufferRange(target, offset as isize, out.len() as isize, 1));
        if p.is_null() {
            return;
        }
        // SAFETY: the driver mapped exactly this many bytes for reading.
        unsafe { std::ptr::copy_nonoverlapping(p.cast::<u8>(), out.as_mut_ptr(), out.len()) };
        gl!(self.UnmapBuffer(target));
    }

    /// `texImage2D/3D` and `texSubImage2D/3D`, with their arguments in
    /// order. `sub`: replace a part; `three`: the 3D forms.
    pub fn tex_image(&mut self, a: &[f64], sub: bool, three: bool, px: Pixels) {
        if self.lost || !self.ctx.make_current() {
            return;
        }
        let i = |n: usize| a.get(n).copied().unwrap_or(0.0) as i64 as i32;
        let (t, l) = (i(0) as u32, i(1));
        let (w, h, d, f0) = match (sub, three) {
            (false, false) => (i(3), i(4), 1, 6),
            (false, true) => (i(3), i(4), i(5), 7),
            (true, false) => (i(4), i(5), 1, 6),
            (true, true) => (i(5), i(6), i(7), 8),
        };
        let (format, mut ty) = (i(f0) as u32, i(f0 + 1) as u32);
        let border = if sub { 0 } else { i(f0 - 1) };
        if w < 0 || h < 0 || d < 0 || border != 0 {
            return self.fail(INVALID_VALUE);
        }
        let Some(bpp) = bytes_per_pixel(format, ty) else { return self.fail(INVALID_ENUM) };
        if w as u64 * h as u64 * d as u64 * bpp > MAX_BYTES {
            return self.fail(OUT_OF_MEMORY);
        }
        // WebGL 1's names for float and depth textures are not ES 3's.
        let mut inner = i(2);
        if self.opt.version == 1 && self.es3 {
            inner = sized(inner as u32, format, ty) as i32;
            if ty == 0x8D61 && matches!(format, 0x1907 | RGBA) {
                ty = 0x140B;
            }
        }
        let upload = |s: &Self, p: *const c_void| match (sub, three) {
            (false, false) => gl!(s.TexImage2D(t, l, inner, w, h, 0, format, ty, p)),
            (false, true) => gl!(s.TexImage3D(t, l, inner, w, h, d, 0, format, ty, p)),
            (true, false) => gl!(s.TexSubImage2D(t, l, i(2), i(3), w, h, format, ty, p)),
            (true, true) => gl!(s.TexSubImage3D(t, l, i(2), i(3), i(4), w, h, d, format, ty, p)),
        };
        let from_buffer = self.bound(UNPACK_BUFFER) != 0;
        match px {
            Pixels::Offset(o) => {
                // The driver checks offsets against the bound buffer.
                if !from_buffer || o < 0 {
                    return self.fail(INVALID_OPERATION);
                }
                upload(self, o as *const c_void);
            }
            _ if from_buffer => self.fail(INVALID_OPERATION),
            Pixels::None if sub => self.fail(INVALID_VALUE),
            Pixels::None => {
                let zero = vec![0u8; (w as u64 * h as u64 * d as u64 * bpp) as usize];
                self.with_unpack(TIGHT, |s| upload(s, zero.as_ptr().cast()));
            }
            Pixels::Bytes(b) => {
                let st = if three { self.unpack } else { Store { height: 0, skip_images: 0, ..self.unpack } };
                if st.bytes(w as u64, h as u64, d as u64, bpp).map_or(true, |n| n > b.len() as u64) {
                    return self.fail(INVALID_OPERATION);
                }
                let swizzle = self.premultiply && matches!(format, RGBA | 0x190A) && ty == UBYTE;
                if (self.flip || swizzle) && !three && w > 0 && h > 0 {
                    let row = w as usize * bpp as usize;
                    let pitch = st.pitch(w as u64, bpp).unwrap() as usize;
                    let start = st.skip_rows as usize * pitch + st.skip_px as usize * bpp as usize;
                    let mut v = Vec::with_capacity(row * h as usize);
                    for y in 0..h as usize {
                        let y = if self.flip { h as usize - 1 - y } else { y };
                        v.extend_from_slice(&b[start + y * pitch..start + y * pitch + row]);
                    }
                    if swizzle {
                        premultiply(&mut v, bpp as usize);
                    }
                    self.with_unpack(TIGHT, |s| upload(s, v.as_ptr().cast()));
                } else {
                    upload(self, b.as_ptr().cast());
                }
            }
        }
    }

    /// Upload an image, canvas or bitmap: straight RGBA, top row first.
    pub fn tex_pixels(&mut self, a: &[f64], sub: bool, three: bool, rgba: &[u8], w: u32, h: u32) {
        let f0 = if three { if sub { 8 } else { 7 } } else { 6 };
        let (Some(&format), Some(&ty)) = (a.get(f0), a.get(f0 + 1)) else { return };
        let row = w as usize * 4;
        if rgba.len() != row * h as usize {
            return;
        }
        let mut v = Vec::with_capacity(rgba.len());
        for y in 0..h as usize {
            let y = if self.flip { h as usize - 1 - y } else { y };
            v.extend_from_slice(&rgba[y * row..(y + 1) * row]);
        }
        if self.premultiply {
            premultiply(&mut v, 4);
        }
        let Some(v) = convert(v, format as u32, ty as u32) else { return self.fail(INVALID_ENUM) };
        // The page's layout settings are for its own arrays.
        let (st, flip, pre) = (self.unpack, self.flip, self.premultiply);
        if !self.ctx.make_current() {
            return;
        }
        let a = a.to_vec();
        self.with_unpack(TIGHT, |s| {
            (s.unpack, s.flip, s.premultiply) = (TIGHT, false, false);
            let buffer = s.bound.remove(&UNPACK_BUFFER);
            s.tex_image(&a, sub, three, Pixels::Bytes(&v));
            if let Some(b) = buffer {
                s.bound.insert(UNPACK_BUFFER, b);
            }
            (s.unpack, s.flip, s.premultiply) = (st, flip, pre);
        });
    }

    /// `compressedTexImage2D/3D` and the `Sub` forms, without the size.
    pub fn tex_compressed(&mut self, a: &[f64], sub: bool, three: bool, b: &[u8]) {
        if self.lost || !self.ctx.make_current() {
            return;
        }
        if self.bound(UNPACK_BUFFER) != 0 {
            return self.fail(INVALID_OPERATION);
        }
        let i = |n: usize| a.get(n).copied().unwrap_or(0.0) as i64 as i32;
        let (p, n) = (b.as_ptr().cast::<c_void>(), b.len() as i32);
        // The driver compares `n` with what the format needs.
        match (sub, three) {
            (false, false) => gl!(self.CompressedTexImage2D(i(0) as u32, i(1), i(2) as u32, i(3), i(4), i(5), n, p)),
            (false, true) => gl!(self.CompressedTexImage3D(i(0) as u32, i(1), i(2) as u32, i(3), i(4), i(5), i(6), n, p)),
            (true, false) => gl!(self.CompressedTexSubImage2D(i(0) as u32, i(1), i(2), i(3), i(4), i(5), i(6) as u32, n, p)),
            (true, true) => gl!(self.CompressedTexSubImage3D(i(0) as u32, i(1), i(2), i(3), i(4), i(5), i(6), i(7), i(8) as u32, n, p)),
        }
    }

    /// `readPixels` into memory, or to an offset in the pixel-pack buffer.
    pub fn read_pixels(&mut self, a: &[f64], to: Result<&mut [u8], isize>) {
        if self.lost || !self.ctx.make_current() {
            return;
        }
        let i = |n: usize| a.get(n).copied().unwrap_or(0.0) as i64 as i32;
        let (x, y, w, h, f, t) = (i(0), i(1), i(2), i(3), i(4) as u32, i(5) as u32);
        if w < 0 || h < 0 {
            return self.fail(INVALID_VALUE);
        }
        let Some(bpp) = bytes_per_pixel(f, t) else { return self.fail(INVALID_ENUM) };
        let packed = self.bound(PACK_BUFFER) != 0;
        let p = match to {
            Ok(b) => {
                if packed || self.pack.bytes(w as u64, h as u64, 1, bpp).map_or(true, |n| n > b.len() as u64) {
                    return self.fail(INVALID_OPERATION);
                }
                b.as_mut_ptr().cast::<c_void>()
            }
            // The driver checks offsets against the bound buffer.
            Err(o) if packed && o >= 0 => o as *mut c_void,
            Err(_) => return self.fail(INVALID_OPERATION),
        };
        self.readable(|s| gl!(s.ReadPixels(x, y, w, h, f, t, p)));
    }

    /// `uniform*v`: `kind` is 1-4 (float), 11-14 (int), 21-24 (unsigned) or
    /// a matrix as columns * 10 + rows + 100.
    pub fn uniform(&mut self, kind: u32, at: i32, transpose: bool, b: &[u8]) {
        if self.lost || !self.ctx.make_current() {
            return;
        }
        let per = match kind {
            100.. => (kind - 100) / 10 * (kind % 10),
            _ => kind % 10,
        } as usize;
        if per == 0 || b.is_empty() || b.len() % (per * 4) != 0 {
            return self.fail(INVALID_VALUE);
        }
        // Copied, so that the numbers are aligned.
        let v: Vec<f32> = b.chunks_exact(4).map(|c| f32::from_ne_bytes([c[0], c[1], c[2], c[3]])).collect();
        let (n, p, t) = ((v.len() / per) as i32, v.as_ptr(), transpose as u8);
        match kind {
            1 => gl!(self.Uniform1fv(at, n, p)),
            2 => gl!(self.Uniform2fv(at, n, p)),
            3 => gl!(self.Uniform3fv(at, n, p)),
            4 => gl!(self.Uniform4fv(at, n, p)),
            11 => gl!(self.Uniform1iv(at, n, p)),
            12 => gl!(self.Uniform2iv(at, n, p)),
            13 => gl!(self.Uniform3iv(at, n, p)),
            14 => gl!(self.Uniform4iv(at, n, p)),
            21 => gl!(self.Uniform1uiv(at, n, p)),
            22 => gl!(self.Uniform2uiv(at, n, p)),
            23 => gl!(self.Uniform3uiv(at, n, p)),
            24 => gl!(self.Uniform4uiv(at, n, p)),
            122 => gl!(self.UniformMatrix2fv(at, n, t, p)),
            133 => gl!(self.UniformMatrix3fv(at, n, t, p)),
            144 => gl!(self.UniformMatrix4fv(at, n, t, p)),
            123 => gl!(self.UniformMatrix2x3fv(at, n, t, p)),
            124 => gl!(self.UniformMatrix2x4fv(at, n, t, p)),
            132 => gl!(self.UniformMatrix3x2fv(at, n, t, p)),
            134 => gl!(self.UniformMatrix3x4fv(at, n, t, p)),
            142 => gl!(self.UniformMatrix4x2fv(at, n, t, p)),
            143 => gl!(self.UniformMatrix4x3fv(at, n, t, p)),
            _ => self.fail(INVALID_ENUM),
        }
    }

    /// `clearBufferfv` (kind 0), `iv` (1) and `uiv` (2).
    pub fn clear_buffer(&mut self, kind: u32, buffer: u32, i: i32, v: &[f64]) {
        if self.lost || !self.ctx.make_current() {
            return;
        }
        if v.len() < if buffer == 0x1800 { 4 } else { 1 } {
            return self.fail(INVALID_VALUE);
        }
        let g = |n: usize| v.get(n).copied().unwrap_or(0.0);
        self.dirty |= self.draw_fb == 0;
        match kind {
            0 => gl!(self.ClearBufferfv(buffer, i, std::array::from_fn::<f32, 4, _>(|n| g(n) as f32).as_ptr())),
            1 => gl!(self.ClearBufferiv(buffer, i, std::array::from_fn::<i32, 4, _>(|n| g(n) as i32).as_ptr())),
            _ => gl!(self.ClearBufferuiv(buffer, i, std::array::from_fn::<u32, 4, _>(|n| g(n) as u32).as_ptr())),
        }
    }

    pub fn draw_buffers(&mut self, v: &[u32]) {
        if self.lost || !self.ctx.make_current() {
            return;
        }
        let v: Vec<u32> = if self.draw_fb == 0 {
            match v {
                [0x0405] => vec![COLOR0],
                [0] => vec![0],
                _ => return self.fail(INVALID_OPERATION),
            }
        } else {
            v.to_vec()
        };
        gl!(self.DrawBuffers(v.len() as i32, v.as_ptr()));
    }

    // --- objects --------------------------------------------------------------

    /// Create an object: kinds as in [`CALLS`] (`arg`: the shader's type).
    pub fn create(&mut self, kind: &str, arg: u32) -> u32 {
        if self.lost || !self.ctx.make_current() {
            return 0;
        }
        match kind {
            "Bu" => {
                let n = self.gen(self.f.GenBuffers);
                self.buffers.insert(n, Buffer::default());
                n
            }
            "Te" => self.gen(self.f.GenTextures),
            "Fb" => self.gen(self.f.GenFramebuffers),
            "Rb" => self.gen(self.f.GenRenderbuffers),
            "Va" => self.gen(self.f.GenVertexArrays),
            "Qu" => self.gen(self.f.GenQueries),
            "Sa" => self.gen(self.f.GenSamplers),
            "Tf" => self.gen(self.f.GenTransformFeedbacks),
            "Pr" => gl!(self.CreateProgram()),
            "Sh" => {
                if !matches!(arg, 0x8B30 | 0x8B31) {
                    self.fail(INVALID_ENUM);
                    return 0;
                }
                gl!(self.CreateShader(arg))
            }
            "Sy" => {
                let p = glp!(self.FenceSync(0x9117, 0));
                if p.is_null() {
                    return 0;
                }
                let n = self.next_sync;
                self.next_sync += 1;
                self.syncs.insert(n, p);
                n
            }
            _ => 0,
        }
    }

    pub fn delete(&mut self, kind: &str, n: u32) {
        if self.lost || n == 0 || !self.ctx.make_current() {
            return;
        }
        match kind {
            "Bu" => {
                let size = self.buffers.remove(&n).map_or(0, |b| b.size);
                self.bound.retain(|_, b| *b != n);
                let current = self.array;
                for (id, v) in &mut self.arrays {
                    // Unbound from the current vertex array; others keep it.
                    if *id == current && v.elements == n {
                        v.elements = 0;
                    } else if v.elements == n {
                        v.elements = u32::MAX;
                    }
                    for a in v.attribs.iter_mut().filter(|a| a.buffer == n && a.gone.is_none()) {
                        if *id == current { a.buffer = 0 } else { a.gone = Some(size) }
                    }
                }
                gl!(self.DeleteBuffers(1, &n));
            }
            "Te" => gl!(self.DeleteTextures(1, &n)),
            "Fb" => {
                gl!(self.DeleteFramebuffers(1, &n));
                if self.draw_fb == n || self.read_fb == n {
                    self.draw_fb = if self.draw_fb == n { 0 } else { self.draw_fb };
                    self.read_fb = if self.read_fb == n { 0 } else { self.read_fb };
                    self.rebind();
                }
            }
            "Rb" => gl!(self.DeleteRenderbuffers(1, &n)),
            "Va" => {
                self.arrays.remove(&n);
                gl!(self.DeleteVertexArrays(1, &n));
                if self.array == n {
                    self.array = 0;
                    gl!(self.BindVertexArray(self.main_array));
                }
            }
            "Qu" => gl!(self.DeleteQueries(1, &n)),
            "Sa" => gl!(self.DeleteSamplers(1, &n)),
            "Tf" => gl!(self.DeleteTransformFeedbacks(1, &n)),
            "Pr" => gl!(self.DeleteProgram(n)),
            "Sh" => gl!(self.DeleteShader(n)),
            "Sy" => {
                if let Some(p) = self.syncs.remove(&n) {
                    gl!(self.DeleteSync(p));
                }
            }
            _ => {}
        }
    }

    /// State of a fence: `wait` nanoseconds for it, or (negative) only ask.
    pub fn sync(&mut self, n: u32, flags: u32, wait: f64) -> u32 {
        if self.lost || !self.ctx.make_current() {
            return 0x911D;
        }
        let Some(&p) = self.syncs.get(&n) else { return 0x911D };
        if wait < 0.0 {
            let (mut v, mut len) = (0, 0);
            gl!(self.GetSynciv(p, 0x9114, 1, &mut len, &mut v));
            return v as u32;
        }
        gl!(self.ClientWaitSync(p, flags & 1, wait.min(1e6) as u64))
    }

    // --- questions ----------------------------------------------------------

    pub fn get_error(&mut self) -> u32 {
        if self.lost || !self.ctx.make_current() {
            return 0;
        }
        let e = std::mem::take(&mut self.error);
        if e != 0 {
            return e;
        }
        let e = gl!(self.GetError());
        // GL_CONTEXT_LOST
        if e == 0x507 {
            self.lost = true;
        }
        e
    }

    fn program_int(&self, p: u32, what: u32) -> i32 {
        let mut v = [0; 4];
        gl!(self.GetProgramiv(p, what, v.as_mut_ptr()));
        v[0]
    }

    pub fn shader_source(&mut self, shader: u32, src: &str) {
        if self.lost || !self.ctx.make_current() {
            return;
        }
        let s = clean_shader(src, self.opt.version);
        let (p, n) = (s.as_ptr().cast::<c_char>(), s.len() as i32);
        gl!(self.ShaderSource(shader, 1, &p, &n));
    }

    /// `getAttribLocation` and others that take a name.
    pub fn locate(&mut self, what: &str, p: u32, name: &str, n: u32) -> f64 {
        let Ok(c) = CString::new(name) else { return -1.0 };
        if self.lost || !self.ctx.make_current() {
            return -1.0;
        }
        match what {
            "attrib" => gl!(self.GetAttribLocation(p, c.as_ptr())) as f64,
            "uniform" => gl!(self.GetUniformLocation(p, c.as_ptr())) as f64,
            "block" => gl!(self.GetUniformBlockIndex(p, c.as_ptr())) as f64,
            "frag" => gl!(self.GetFragDataLocation(p, c.as_ptr())) as f64,
            "index" => {
                let mut i = u32::MAX;
                gl!(self.GetUniformIndices(p, 1, &c.as_ptr(), &mut i));
                i as f64
            }
            "bind" => {
                gl!(self.BindAttribLocation(p, n, c.as_ptr()));
                0.0
            }
            _ => -1.0,
        }
    }

    pub fn varyings(&mut self, p: u32, names: &[String], mode: u32) {
        let c: Vec<CString> = names.iter().filter_map(|n| CString::new(n.as_str()).ok()).collect();
        if self.lost || !self.ctx.make_current() {
            return;
        }
        let ptrs: Vec<*const c_char> = c.iter().map(|c| c.as_ptr()).collect();
        gl!(self.TransformFeedbackVaryings(p, ptrs.len() as i32, ptrs.as_ptr(), mode));
    }

    /// Info logs and block names.
    pub fn text(&mut self, what: &str, n: u32, i: u32) -> String {
        if self.lost || !self.ctx.make_current() {
            return String::new();
        }
        let mut b = vec![0u8; 16 << 10];
        let (cap, mut len) = (b.len() as i32, 0);
        let p = b.as_mut_ptr().cast::<c_char>();
        match what {
            "shader" => gl!(self.GetShaderInfoLog(n, cap, &mut len, p)),
            "program" => gl!(self.GetProgramInfoLog(n, cap, &mut len, p)),
            "block" => gl!(self.GetActiveUniformBlockName(n, i, cap, &mut len, p)),
            _ => {}
        }
        b.truncate(len.clamp(0, cap) as usize);
        String::from_utf8_lossy(&b).into_owned()
    }

    /// Name, size and type of an active attribute, uniform or varying.
    pub fn active(&mut self, what: &str, p: u32, i: u32) -> Option<(String, i32, u32)> {
        if self.lost || !self.ctx.make_current() {
            return None;
        }
        let count = match what {
            "attrib" => 0x8B89,
            "uniform" => 0x8B86,
            _ => 0x8C83,
        };
        if i as i64 >= self.program_int(p, count) as i64 {
            self.fail(INVALID_VALUE);
            return None;
        }
        let mut b = [0u8; 1024];
        let (mut len, mut size, mut ty) = (0, 0, 0);
        let c = b.as_mut_ptr().cast::<c_char>();
        match what {
            "attrib" => gl!(self.GetActiveAttrib(p, i, 1024, &mut len, &mut size, &mut ty, c)),
            "uniform" => gl!(self.GetActiveUniform(p, i, 1024, &mut len, &mut size, &mut ty, c)),
            _ => gl!(self.GetTransformFeedbackVarying(p, i, 1024, &mut len, &mut size, &mut ty, c)),
        }
        (len > 0).then(|| (String::from_utf8_lossy(&b[..len.min(1023) as usize]).into_owned(), size, ty))
    }

    /// The `get*` functions with numeric results.
    pub fn get(&mut self, what: &str, a: u32, b: u32, c: u32) -> Vec<f64> {
        if self.lost || !self.ctx.make_current() {
            return Vec::new();
        }
        // Longer than any single value: a 4x4 matrix has 16 numbers. Lists
        // whose length the driver decides are asked for separately.
        let (mut i, mut f, mut u) = ([0i32; 64], [0f32; 64], [0u32; 64]);
        let (ip, fp, up) = (i.as_mut_ptr(), f.as_mut_ptr(), u.as_mut_ptr());
        match what {
            "int" => match a {
                0x8CA6 => i[0] = self.draw_fb as i32,
                0x8CAA => i[0] = self.read_fb as i32,
                0x85B5 => i[0] = self.array as i32,
                // Lists of formats.
                0x86A3 | 0x8DF8 | 0x87FF => {
                    let n = self.int(if a == 0x86A3 { 0x86A2 } else { 0x8DF9 }).clamp(0, 1024) as usize;
                    let mut v = vec![0i32; n + 16];
                    gl!(self.GetIntegerv(a, v.as_mut_ptr()));
                    v.truncate(n);
                    return v.iter().map(|v| *v as f64).collect();
                }
                _ => gl!(self.GetIntegerv(a, ip)),
            },
            "float" => {
                gl!(self.GetFloatv(a, fp));
                return f.iter().map(|v| *v as f64).collect();
            }
            "long" => {
                let mut v = [0i64; 8];
                gl!(self.GetInteger64v(a, v.as_mut_ptr()));
                return vec![v[0] as f64];
            }
            "indexed" => gl!(self.GetIntegeri_v(a, b, ip)),
            "indexedLong" => {
                let mut v = [0i64; 8];
                gl!(self.GetInteger64i_v(a, b, v.as_mut_ptr()));
                return vec![v[0] as f64];
            }
            "shader" => gl!(self.GetShaderiv(a, b, ip)),
            "program" => i[0] = self.program_int(a, b),
            "tex" => gl!(self.GetTexParameteriv(a, b, ip)),
            "texf" => {
                gl!(self.GetTexParameterfv(a, b, fp));
                return vec![f[0] as f64];
            }
            "sampler" => gl!(self.GetSamplerParameteriv(a, b, ip)),
            "samplerf" => {
                gl!(self.GetSamplerParameterfv(a, b, fp));
                return vec![f[0] as f64];
            }
            "buffer" => gl!(self.GetBufferParameteriv(a, b, ip)),
            "renderbuffer" => gl!(self.GetRenderbufferParameteriv(a, b, ip)),
            "attachment" => {
                let fb = if a == READ_FB { self.read_fb } else { self.draw_fb };
                let at = match b {
                    0x0405 if fb == 0 => COLOR0,
                    0x1801 if fb == 0 => 0x8D00,
                    0x1802 if fb == 0 => 0x8D20,
                    b => b,
                };
                gl!(self.GetFramebufferAttachmentParameteriv(a, at, c, ip));
            }
            "attrib" if (a as usize) < self.max_attribs => gl!(self.GetVertexAttribiv(a, b, ip)),
            "attribf" if (a as usize) < self.max_attribs => {
                gl!(self.GetVertexAttribfv(a, 0x8626, fp));
                return f[..4].iter().map(|v| *v as f64).collect();
            }
            "attribi" if (a as usize) < self.max_attribs => gl!(self.GetVertexAttribIiv(a, 0x8626, ip)),
            "attribu" if (a as usize) < self.max_attribs => gl!(self.GetVertexAttribIuiv(a, 0x8626, up)),
            "attribOffset" => return vec![self.vao().attribs.get(a as usize).map_or(0.0, |v| v.offset as f64)],
            "attribBuffer" => return vec![self.vao().attribs.get(a as usize).map_or(0.0, |v| v.buffer as f64)],
            "uniformf" => {
                gl!(self.GetUniformfv(a, b as i32, fp));
                return f[..16].iter().map(|v| *v as f64).collect();
            }
            "uniformi" => gl!(self.GetUniformiv(a, b as i32, ip)),
            "uniformu" => gl!(self.GetUniformuiv(a, b as i32, up)),
            "uniforms" => gl!(self.GetActiveUniformsiv(a, 1, &b, c, ip)),
            "block" => {
                if c == 0x8A43 {
                    let mut n = 0;
                    gl!(self.GetActiveUniformBlockiv(a, b, 0x8A42, &mut n));
                    let mut v = vec![0i32; n.clamp(0, 4096) as usize];
                    if !v.is_empty() {
                        gl!(self.GetActiveUniformBlockiv(a, b, c, v.as_mut_ptr()));
                    }
                    return v.iter().map(|v| *v as f64).collect();
                }
                gl!(self.GetActiveUniformBlockiv(a, b, c, ip));
            }
            "query" => gl!(self.GetQueryiv(a, b, ip)),
            "queryObject" => gl!(self.GetQueryObjectuiv(a, b, up)),
            "precision" => gl!(self.GetShaderPrecisionFormat(a, b, ip, i[2..].as_mut_ptr())),
            "format" => {
                let mut n = [0i32; 4];
                gl!(self.GetInternalformativ(a, b, 0x9380, 1, n.as_mut_ptr()));
                gl!(self.GetInternalformativ(a, b, c, 64, ip));
                return i[..n[0].clamp(0, 64) as usize].iter().map(|v| *v as f64).collect();
            }
            _ => {
                self.fail(INVALID_VALUE);
                return Vec::new();
            }
        }
        if u.iter().any(|v| *v != 0) {
            return u[..16].iter().map(|v| *v as f64).collect();
        }
        i[..16].iter().map(|v| *v as f64).collect()
    }
}

impl Drop for WebGl {
    fn drop(&mut self) {
        // The page's objects go with the context.
        if self.ctx.make_current() {
            for (_, p) in std::mem::take(&mut self.syncs) {
                gl!(self.DeleteSync(p));
            }
            for g in std::mem::take(&mut self.grabs) {
                gl!(self.DeleteSync(g.sync));
            }
        }
    }
}

// --- shaders ------------------------------------------------------------------

/// What the driver's compiler gets to see: no comments, only ASCII, only
/// the language versions and extensions WebGL has.
fn clean_shader(src: &str, version: u8) -> String {
    let b: Vec<char> = src.replace("\r\n", "\n").replace("\\\n", "").chars().collect();
    let mut s = String::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        match (b[i], b.get(i + 1)) {
            ('/', Some('/')) => {
                while i < b.len() && b[i] != '\n' {
                    i += 1;
                }
            }
            ('/', Some('*')) => {
                s.push(' ');
                i += 2;
                while i < b.len() && !(b[i] == '*' && b.get(i + 1) == Some(&'/')) {
                    if b[i] == '\n' {
                        s.push('\n');
                    }
                    i += 1;
                }
                i += 2;
            }
            (c, _) => {
                s.push(if c == '\n' || c == '\t' || (' '..='~').contains(&c) { c } else { ' ' });
                i += 1;
            }
        }
    }
    let mut out = String::with_capacity(s.len());
    for line in s.lines() {
        let words: Vec<&str> = line.trim_start().strip_prefix('#').unwrap_or("").split(|c: char| c.is_whitespace() || c == ':').filter(|w| !w.is_empty()).collect();
        match words.as_slice() {
            ["version", rest @ ..] => {
                if !(rest == ["100"] || (version == 2 && rest == ["300", "es"])) {
                    out.push_str("#error unsupported shader version");
                } else {
                    // Must come first; blank lines before it would do harm.
                    out = format!("{}{out}", line.trim_start());
                }
            }
            ["extension", name, how @ ..] => {
                let known = matches!(*name, "GL_OES_standard_derivatives" | "GL_EXT_shader_texture_lod" | "GL_EXT_frag_depth" | "GL_EXT_draw_buffers");
                if known {
                    out.push_str(line);
                } else if how == ["require"] {
                    out.push_str("#error extension not supported");
                }
            }
            _ => out.push_str(line),
        }
        out.push('\n');
    }
    out
}

// --- formats --------------------------------------------------------------------

fn premultiply(v: &mut [u8], bpp: usize) {
    for p in v.chunks_exact_mut(bpp) {
        let a = p[bpp - 1] as u32;
        for c in &mut p[..bpp - 1] {
            *c = ((*c as u32 * a + 127) / 255) as u8;
        }
    }
}

fn bytes_per_pixel(format: u32, ty: u32) -> Option<u64> {
    let n = match format {
        0x1903 | 0x8D94 | 0x1906 | 0x1909 | 0x1902 => 1,
        0x8227 | 0x8228 | 0x190A => 2,
        0x1907 | 0x8D98 | 0x8C40 => 3,
        RGBA | 0x8D99 | 0x8C42 => 4,
        0x84F9 => return match ty {
            0x84FA => Some(4),
            0x8DAD => Some(8),
            _ => None,
        },
        _ => return None,
    };
    Some(match ty {
        0x1400 | UBYTE => n,
        0x1402 | 0x1403 | 0x140B | 0x8D61 => n * 2,
        0x1404 | 0x1405 | 0x1406 => n * 4,
        0x8363 if n == 3 => 2,
        0x8033 | 0x8034 if n == 4 => 2,
        0x8368 if n == 4 => 4,
        0x8C3B | 0x8C3E if n == 3 => 4,
        _ => return None,
    })
}

/// A format and type that can fill a sized internal format.
fn format_of(sized: u32) -> Option<(u32, u32)> {
    const RED: u32 = 0x1903;
    const RED_I: u32 = 0x8D94;
    const RG: u32 = 0x8227;
    const RG_I: u32 = 0x8228;
    const RGB: u32 = 0x1907;
    const RGB_I: u32 = 0x8D98;
    const RGBA_I: u32 = 0x8D99;
    const F: u32 = 0x1406;
    const HF: u32 = 0x140B;
    Some(match sized {
        0x8229 => (RED, UBYTE),
        0x8F94 => (RED, 0x1400),
        0x822D => (RED, HF),
        0x822E => (RED, F),
        0x8232 => (RED_I, UBYTE),
        0x8231 => (RED_I, 0x1400),
        0x8234 => (RED_I, 0x1403),
        0x8233 => (RED_I, 0x1402),
        0x8236 => (RED_I, 0x1405),
        0x8235 => (RED_I, 0x1404),
        0x822B => (RG, UBYTE),
        0x8F95 => (RG, 0x1400),
        0x822F => (RG, HF),
        0x8230 => (RG, F),
        0x8238 => (RG_I, UBYTE),
        0x8237 => (RG_I, 0x1400),
        0x823A => (RG_I, 0x1403),
        0x8239 => (RG_I, 0x1402),
        0x823C => (RG_I, 0x1405),
        0x823B => (RG_I, 0x1404),
        0x8051 | 0x8C41 => (RGB, UBYTE),
        0x8D62 => (RGB, UBYTE),
        0x8F96 => (RGB, 0x1400),
        0x8C3A => (RGB, 0x8C3B),
        0x8C3D => (RGB, 0x8C3E),
        0x881B => (RGB, HF),
        0x8815 => (RGB, F),
        0x8D7D => (RGB_I, UBYTE),
        0x8D8F => (RGB_I, 0x1400),
        0x8D77 => (RGB_I, 0x1403),
        0x8D89 => (RGB_I, 0x1402),
        0x8D71 => (RGB_I, 0x1405),
        0x8D83 => (RGB_I, 0x1404),
        0x8058 | 0x8C43 | 0x8056 | 0x8057 => (RGBA, UBYTE),
        0x8F97 => (RGBA, 0x1400),
        0x8059 => (RGBA, 0x8368),
        0x881A => (RGBA, HF),
        0x8814 => (RGBA, F),
        0x8D7C => (RGBA_I, UBYTE),
        0x8D8E => (RGBA_I, 0x1400),
        0x906F => (RGBA_I, 0x8368),
        0x8D76 => (RGBA_I, 0x1403),
        0x8D88 => (RGBA_I, 0x1402),
        0x8D70 => (RGBA_I, 0x1405),
        0x8D82 => (RGBA_I, 0x1404),
        0x81A5 => (0x1902, 0x1403),
        0x81A6 => (0x1902, 0x1405),
        0x8CAC => (0x1902, F),
        0x88F0 => (0x84F9, 0x84FA),
        0x8CAD => (0x84F9, 0x8DAD),
        _ => return None,
    })
}

/// WebGL 1's unsized formats as ES 3 wants them for these types.
fn sized(inner: u32, format: u32, ty: u32) -> u32 {
    match (inner, format, ty) {
        (RGBA, RGBA, 0x1406) => 0x8814,
        (0x1907, 0x1907, 0x1406) => 0x8815,
        (RGBA, RGBA, 0x8D61) => 0x881A,
        (0x1907, 0x1907, 0x8D61) => 0x881B,
        (0x1902, _, 0x1403) => 0x81A5,
        (0x1902, _, 0x1405) => 0x81A6,
        (0x84F9, _, _) => 0x88F0,
        (0x8C40, _, _) => 0x8C41,
        (0x8C42, _, _) => 0x8C43,
        _ => inner,
    }
}

/// Width, height and bytes of a compressed format's blocks.
fn block(format: u32) -> Option<(u64, u64, u64)> {
    Some(match format {
        0x83F0 | 0x83F1 | 0x8C4C | 0x8C4D | 0x9270 | 0x9271 | 0x9274..=0x9277 | 0x8DBB | 0x8DBC | 0x8D64 => (4, 4, 8),
        0x83F2 | 0x83F3 | 0x8C4E | 0x8C4F | 0x9272 | 0x9273 | 0x9278 | 0x9279 | 0x8DBD | 0x8DBE | 0x8E8C..=0x8E8F => (4, 4, 16),
        0x93B0..=0x93BD | 0x93D0..=0x93DD => {
            const S: [(u64, u64); 14] = [(4, 4), (5, 4), (5, 5), (6, 5), (6, 6), (8, 5), (8, 6), (8, 8), (10, 5), (10, 6), (10, 8), (10, 10), (12, 10), (12, 12)];
            let (w, h) = S[(format & 0xF) as usize];
            (w, h, 16)
        }
        _ => return None,
    })
}

fn half(v: f32) -> u16 {
    // Only 0..=1 comes in here.
    if v < 6.2e-5 {
        return 0;
    }
    let b = v.to_bits();
    ((((b >> 23) as i32 - 112) << 10) as u32 | (b >> 13 & 0x3FF)) as u16
}

/// RGBA bytes as another format and type.
fn convert(v: Vec<u8>, format: u32, ty: u32) -> Option<Vec<u8>> {
    if matches!(format, RGBA | 0x8D99 | 0x8C42) && ty == UBYTE {
        return Some(v);
    }
    let px = v.chunks_exact(4);
    let five = |c: u8, bits: u32| (c as u16 * ((1 << bits) - 1) + 127) / 255;
    match ty {
        0x8363 => return Some(px.flat_map(|p| (five(p[0], 5) << 11 | five(p[1], 6) << 5 | five(p[2], 5)).to_ne_bytes()).collect()),
        0x8033 => return Some(px.flat_map(|p| (five(p[0], 4) << 12 | five(p[1], 4) << 8 | five(p[2], 4) << 4 | five(p[3], 4)).to_ne_bytes()).collect()),
        0x8034 => return Some(px.flat_map(|p| (five(p[0], 5) << 11 | five(p[1], 5) << 6 | five(p[2], 5) << 1 | five(p[3], 1)).to_ne_bytes()).collect()),
        _ => {}
    }
    let keep: &[usize] = match format {
        0x1906 => &[3],
        0x1909 | 0x1903 | 0x8D94 => &[0],
        0x190A => &[0, 3],
        0x8227 | 0x8228 => &[0, 1],
        0x1907 | 0x8D98 | 0x8C40 => &[0, 1, 2],
        RGBA | 0x8D99 => &[0, 1, 2, 3],
        _ => return None,
    };
    let mut out = Vec::with_capacity(v.len());
    for p in px {
        for &k in keep {
            match ty {
                UBYTE => out.push(p[k]),
                0x1406 => out.extend((p[k] as f32 / 255.0).to_ne_bytes()),
                0x140B | 0x8D61 => out.extend(half(p[k] as f32 / 255.0).to_ne_bytes()),
                _ => return None,
            }
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shaders_are_cleaned() {
        let s = clean_shader("// é\n#version 300 es\n/* x\n */#extension GL_foo : enable\nvoid main(){} // y", 2);
        assert!(s.starts_with("#version 300 es"), "{s}");
        assert!(!s.contains("GL_foo") && s.contains("void main(){}"));
        assert!(clean_shader("#version 310 es\n", 2).contains("#error"));
        assert!(clean_shader("#/**/version 310 es\n", 2).contains("#error"));
        assert!(clean_shader("#ver\\\nsion 320 es\n", 2).contains("#error"));
        assert!(clean_shader("#version 300 es\n", 1).contains("#error"));
    }

    #[test]
    fn upload_sizes() {
        let st = Store::new();
        assert_eq!(st.bytes(3, 2, 1, 3), Some(12 + 9));
        assert_eq!(Store { skip_rows: 1, skip_px: 1, row: 5, ..st }.bytes(3, 2, 1, 4), Some(20 + 4 + 20 + 12));
        assert_eq!(st.bytes(u64::MAX / 2, 2, 1, 4), None);
        assert_eq!(half(1.0), 0x3C00);
        assert_eq!(half(0.5), 0x3800);
    }
}
