// SPDX-License-Identifier: AGPL-3.0-or-later
//! OpenGL 3.3 core / OpenGL ES 3.0 backend (the fallback when Vulkan is
//! unavailable). Context creation uses EGL on Linux and Android and WGL
//! (with EGL fallback) on Windows.

use std::ffi::CString;
use std::num::NonZeroU32;

use glow::HasContext;
use glutin::config::{ConfigTemplateBuilder, GlConfig};
use glutin::context::{ContextApi, ContextAttributesBuilder, NotCurrentGlContext, PossiblyCurrentContext, PossiblyCurrentGlContext, Version};
use glutin::display::{Display, DisplayApiPreference, GlDisplay};
use glutin::surface::{GlSurface, Surface, SurfaceAttributesBuilder, SwapInterval, WindowSurface};
use raw_window_handle::{HasDisplayHandle, HasWindowHandle};

use crate::{Atlas, Frame, Instance, Renderer};

const VERT: &str = include_str!("../shaders/common.vert.glsl");
const FRAG: &str = include_str!("../shaders/common.frag.glsl");

pub struct GlRenderer {
    // Field order matters for Drop: GL objects are deleted in `drop` while the
    // context is current; then the surface, context and display are dropped.
    gl: glow::Context,
    program: glow::Program,
    vao: glow::VertexArray,
    vbo: glow::Buffer,
    vbo_capacity: usize,
    atlas_tex: glow::Texture,
    atlas_generation: u64,
    /// Textures of videos and canvases by id, with size and version.
    media: std::collections::HashMap<u64, (glow::Texture, (u32, u32), u64)>,
    u_viewport: Option<glow::UniformLocation>,
    width: u32,
    height: u32,
    gles: bool,
    surface: Surface<WindowSurface>,
    context: PossiblyCurrentContext,
    _display: Display,
}

fn header(gles: bool) -> &'static str {
    if gles {
        "#version 300 es\nprecision highp float;\nprecision highp int;\n"
    } else {
        "#version 330 core\n"
    }
}

/// A new texture, bound.
unsafe fn texture(gl: &glow::Context) -> Result<glow::Texture, String> {
    let t = gl.create_texture()?;
    gl.bind_texture(glow::TEXTURE_2D, Some(t));
    gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MIN_FILTER, glow::LINEAR as i32);
    gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MAG_FILTER, glow::LINEAR as i32);
    gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_WRAP_S, glow::CLAMP_TO_EDGE as i32);
    gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_WRAP_T, glow::CLAMP_TO_EDGE as i32);
    Ok(t)
}

impl GlRenderer {
    /// Create a context and surface for `window`.
    ///
    /// # Safety
    /// `window` must outlive the renderer.
    pub unsafe fn new<W: HasWindowHandle + HasDisplayHandle>(window: &W, width: u32, height: u32) -> Result<GlRenderer, String> {
        let raw_display = window.display_handle().map_err(|e| e.to_string())?.as_raw();
        let raw_window = window.window_handle().map_err(|e| e.to_string())?.as_raw();

        #[cfg(target_os = "windows")]
        let pref = DisplayApiPreference::WglThenEgl(Some(raw_window));
        #[cfg(not(target_os = "windows"))]
        let pref = DisplayApiPreference::Egl;

        let display = Display::new(raw_display, pref).map_err(|e| format!("GL display: {e}"))?;
        let template = ConfigTemplateBuilder::new()
            .with_alpha_size(8)
            .compatible_with_native_window(raw_window)
            .build();
        let config = display
            .find_configs(template)
            .map_err(|e| format!("GL configs: {e}"))?
            .reduce(|a, b| if b.num_samples() < a.num_samples() { b } else { a })
            .ok_or("no GL config")?;

        let desktop = ContextAttributesBuilder::new()
            .with_context_api(ContextApi::OpenGl(Some(Version::new(3, 3))))
            .build(Some(raw_window));
        let es = ContextAttributesBuilder::new()
            .with_context_api(ContextApi::Gles(Some(Version::new(3, 0))))
            .build(Some(raw_window));
        let prefer_es = cfg!(target_os = "android");
        let (first, second) = if prefer_es { (&es, &desktop) } else { (&desktop, &es) };
        let (not_current, gles) = match display.create_context(&config, first) {
            Ok(c) => (c, prefer_es),
            Err(_) => (display.create_context(&config, second).map_err(|e| format!("GL context: {e}"))?, !prefer_es),
        };
        let attrs = SurfaceAttributesBuilder::<WindowSurface>::new().build(
            raw_window,
            NonZeroU32::new(width.max(1)).unwrap(),
            NonZeroU32::new(height.max(1)).unwrap(),
        );
        let surface = display.create_window_surface(&config, &attrs).map_err(|e| format!("GL surface: {e}"))?;
        let context = not_current.make_current(&surface).map_err(|e| format!("GL make current: {e}"))?;
        let _ = surface.set_swap_interval(&context, SwapInterval::Wait(NonZeroU32::new(1).unwrap()));

        let gl = glow::Context::from_loader_function_cstr(|s| display.get_proc_address(s));

        // Shaders.
        let program = gl.create_program()?;
        let mut shaders = Vec::new();
        for (kind, body, defs) in [
            (
                glow::VERTEX_SHADER,
                VERT,
                "uniform vec2 u_viewport;\n#define VERTEX_ID gl_VertexID\n#define FLIP_Y -1.0\n#define OUT_VARYING(n) out\n#define FLAT flat\n",
            ),
            (
                glow::FRAGMENT_SHADER,
                FRAG,
                "uniform sampler2D u_atlas;\nuniform sampler2D u_media;\nout vec4 o_color;\n#define IN_VARYING(n) in\n#define FLAT flat\n#define TEXTURE texture\n#define TEXTURE_LOD textureLod\n#define FRAG_OUT o_color\n",
            ),
        ] {
            let src = format!("{}{}{}", header(gles), defs, body);
            let sh = gl.create_shader(kind)?;
            gl.shader_source(sh, &src);
            gl.compile_shader(sh);
            if !gl.get_shader_compile_status(sh) {
                return Err(format!("shader compile: {}", gl.get_shader_info_log(sh)));
            }
            gl.attach_shader(program, sh);
            shaders.push(sh);
        }
        gl.link_program(program);
        if !gl.get_program_link_status(program) {
            return Err(format!("program link: {}", gl.get_program_info_log(program)));
        }
        for sh in shaders {
            gl.detach_shader(program, sh);
            gl.delete_shader(sh);
        }
        gl.use_program(Some(program));
        let u_viewport = gl.get_uniform_location(program, "u_viewport");
        if let Some(loc) = gl.get_uniform_location(program, "u_atlas") {
            gl.uniform_1_i32(Some(&loc), 0);
        }
        if let Some(loc) = gl.get_uniform_location(program, "u_media") {
            gl.uniform_1_i32(Some(&loc), 1);
        }

        let vao = gl.create_vertex_array()?;
        let vbo = gl.create_buffer()?;
        gl.bind_vertex_array(Some(vao));
        gl.bind_buffer(glow::ARRAY_BUFFER, Some(vbo));

        gl.active_texture(glow::TEXTURE0);
        let atlas_tex = texture(&gl)?;

        gl.enable(glow::BLEND);
        gl.blend_func_separate(glow::SRC_ALPHA, glow::ONE_MINUS_SRC_ALPHA, glow::ONE, glow::ONE_MINUS_SRC_ALPHA);
        gl.disable(glow::DEPTH_TEST);
        gl.disable(glow::CULL_FACE);

        Ok(GlRenderer {
            gl,
            program,
            vao,
            vbo,
            vbo_capacity: 0,
            atlas_tex,
            atlas_generation: 0,
            media: Default::default(),
            u_viewport,
            width,
            height,
            gles,
            surface,
            context,
            _display: display,
        })
    }

    pub fn is_gles(&self) -> bool {
        self.gles
    }

    unsafe fn bind_attributes(&self, first_instance: usize) {
        let gl = &self.gl;
        let stride = std::mem::size_of::<Instance>() as i32;
        let base = (first_instance * std::mem::size_of::<Instance>()) as i32;
        for i in 0..crate::ATTRS {
            gl.enable_vertex_attrib_array(i);
            gl.vertex_attrib_pointer_f32(i, 4, glow::FLOAT, false, stride, base + (i as i32) * 16);
            gl.vertex_attrib_divisor(i, 1);
        }
    }

    unsafe fn upload_media(&mut self, atlas: &Atlas) -> Result<(), String> {
        let gl = &self.gl;
        self.media.retain(|id, t| {
            let keep = atlas.media.values().any(|m| m.id == *id);
            if !keep {
                gl.delete_texture(t.0);
            }
            keep
        });
        for m in atlas.media.values() {
            let (i, size) = (&m.image, (m.image.width, m.image.height));
            let data = |p| glow::PixelUnpackData::Slice(Some(p));
            match self.media.get_mut(&m.id) {
                Some(t) if t.1 == size => {
                    if t.2 != m.version {
                        gl.bind_texture(glow::TEXTURE_2D, Some(t.0));
                        gl.tex_sub_image_2d(glow::TEXTURE_2D, 0, 0, 0, size.0 as i32, size.1 as i32, glow::RGBA, glow::UNSIGNED_BYTE, data(&i.pixels));
                        t.2 = m.version;
                    }
                }
                old => {
                    let t = match old {
                        Some(t) => t.0,
                        None => texture(gl)?,
                    };
                    gl.bind_texture(glow::TEXTURE_2D, Some(t));
                    gl.tex_image_2d(glow::TEXTURE_2D, 0, glow::RGBA8 as i32, size.0 as i32, size.1 as i32, 0, glow::RGBA, glow::UNSIGNED_BYTE, data(&i.pixels));
                    self.media.insert(m.id, (t, size, m.version));
                }
            }
        }
        Ok(())
    }

    unsafe fn upload_atlas(&mut self, atlas: &mut Atlas) {
        let gl = &self.gl;
        gl.bind_texture(glow::TEXTURE_2D, Some(self.atlas_tex));
        if self.atlas_generation != atlas.generation {
            gl.tex_image_2d(
                glow::TEXTURE_2D,
                0,
                glow::RGBA8 as i32,
                atlas.size as i32,
                atlas.size as i32,
                0,
                glow::RGBA,
                glow::UNSIGNED_BYTE,
                glow::PixelUnpackData::Slice(Some(&atlas.pixels)),
            );
            self.atlas_generation = atlas.generation;
            atlas.dirty = None;
            return;
        }
        if let Some((x0, y0, x1, y1)) = atlas.dirty.take() {
            if x1 <= x0 || y1 <= y0 {
                return;
            }
            gl.pixel_store_i32(glow::UNPACK_ROW_LENGTH, atlas.size as i32);
            let offset = ((y0 * atlas.size + x0) * 4) as usize;
            gl.tex_sub_image_2d(
                glow::TEXTURE_2D,
                0,
                x0 as i32,
                y0 as i32,
                (x1 - x0) as i32,
                (y1 - y0) as i32,
                glow::RGBA,
                glow::UNSIGNED_BYTE,
                glow::PixelUnpackData::Slice(Some(&atlas.pixels[offset..])),
            );
            gl.pixel_store_i32(glow::UNPACK_ROW_LENGTH, 0);
        }
    }
}

impl Renderer for GlRenderer {
    fn name(&self) -> &'static str {
        if self.gles {
            "OpenGL ES 3"
        } else {
            "OpenGL 3.3"
        }
    }

    fn resize(&mut self, width: u32, height: u32) {
        self.width = width.max(1);
        self.height = height.max(1);
        self.surface.resize(&self.context, NonZeroU32::new(self.width).unwrap(), NonZeroU32::new(self.height).unwrap());
    }

    fn render(&mut self, frame: &Frame, atlas: &mut Atlas) -> Result<(), String> {
        unsafe {
            if !self.context.is_current() {
                self.context.make_current(&self.surface).map_err(|e| e.to_string())?;
            }
            self.upload_atlas(atlas);
            self.upload_media(atlas)?;
            let gl = &self.gl;
            gl.viewport(0, 0, self.width as i32, self.height as i32);
            gl.disable(glow::SCISSOR_TEST);
            let c = frame.clear;
            gl.clear_color(c[0], c[1], c[2], c[3]);
            gl.clear(glow::COLOR_BUFFER_BIT);
            gl.use_program(Some(self.program));
            gl.uniform_2_f32(self.u_viewport.as_ref(), self.width as f32, self.height as f32);
            gl.bind_vertex_array(Some(self.vao));
            gl.bind_buffer(glow::ARRAY_BUFFER, Some(self.vbo));
            let bytes: &[u8] = bytemuck::cast_slice(&frame.instances);
            if bytes.len() > self.vbo_capacity {
                let cap = bytes.len().next_power_of_two();
                gl.buffer_data_size(glow::ARRAY_BUFFER, cap as i32, glow::STREAM_DRAW);
                self.vbo_capacity = cap;
            }
            if !bytes.is_empty() {
                gl.buffer_sub_data_u8_slice(glow::ARRAY_BUFFER, 0, bytes);
            }
            gl.active_texture(glow::TEXTURE1);
            gl.bind_texture(glow::TEXTURE_2D, Some(self.atlas_tex));
            let mut bound = self.atlas_tex;
            gl.active_texture(glow::TEXTURE0);
            gl.bind_texture(glow::TEXTURE_2D, Some(self.atlas_tex));
            gl.enable(glow::SCISSOR_TEST);
            for b in &frame.batches {
                if b.count == 0 || b.scissor[2] <= 0 || b.scissor[3] <= 0 {
                    continue;
                }
                let y = self.height as i32 - (b.scissor[1] + b.scissor[3]);
                gl.scissor(b.scissor[0], y, b.scissor[2], b.scissor[3]);
                let own = self.media.get(&b.media).map_or(self.atlas_tex, |t| t.0);
                if own != bound {
                    gl.active_texture(glow::TEXTURE1);
                    gl.bind_texture(glow::TEXTURE_2D, Some(own));
                    gl.active_texture(glow::TEXTURE0);
                    bound = own;
                }
                self.bind_attributes(b.start as usize);
                gl.draw_arrays_instanced(glow::TRIANGLE_STRIP, 0, 4, b.count as i32);
            }
            self.surface.swap_buffers(&self.context).map_err(|e| e.to_string())?;
        }
        Ok(())
    }
}

impl Drop for GlRenderer {
    fn drop(&mut self) {
        unsafe {
            if !self.context.is_current() {
                let _ = self.context.make_current(&self.surface);
            }
            self.gl.delete_program(self.program);
            self.gl.delete_vertex_array(self.vao);
            self.gl.delete_buffer(self.vbo);
            self.gl.delete_texture(self.atlas_tex);
            for (t, ..) in self.media.values() {
                self.gl.delete_texture(*t);
            }
        }
        let _ = CString::new("");
    }
}
