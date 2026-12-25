// SPDX-License-Identifier: AGPL-3.0-or-later
//! WebGPU for pages, on top of wgpu, which checks everything a page asks
//! for. Objects have numbers chosen by js/webgpu.js; descriptions arrive as
//! JSON and commands as one list of numbers per command buffer. The Vulkan
//! driver is loaded when a page first asks for an adapter.

use std::collections::{HashMap, VecDeque};
use std::future::Future;
use std::num::NonZeroU64;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{Arc, Mutex};

use serde::de::DeserializeOwned;
use serde_json::Value;
use wgpu::wgt::{BufferUsagesBits, ShaderStagesBits};
use wgpu::*;

use crate::RgbaImage;

/// An error for the page: a letter for its kind (`v`alidation, out of
/// `m`emory, `i`nternal, `t`ype error, device `l`ost), a colon and a text.
type Fail = String;
type Res<T> = Result<T, Fail>;

fn bad<T>(what: &str) -> Res<T> {
    Err(format!("t:{what}"))
}

fn invalid<T>(what: &str) -> Res<T> {
    Err(format!("v:{what}"))
}

/// Features a page may ask for. Not timestamps: precise clocks help attacks.
const FEATURES: [(&str, Features); 12] = [
    ("depth-clip-control", Features::DEPTH_CLIP_CONTROL),
    ("depth32float-stencil8", Features::DEPTH32FLOAT_STENCIL8),
    ("texture-compression-bc", Features::TEXTURE_COMPRESSION_BC),
    ("texture-compression-etc2", Features::TEXTURE_COMPRESSION_ETC2),
    ("texture-compression-astc", Features::TEXTURE_COMPRESSION_ASTC),
    ("rg11b10ufloat-renderable", Features::RG11B10UFLOAT_RENDERABLE),
    ("bgra8unorm-storage", Features::BGRA8UNORM_STORAGE),
    ("float32-filterable", Features::FLOAT32_FILTERABLE),
    ("float32-blendable", Features::FLOAT32_BLENDABLE),
    ("indirect-first-instance", Features::INDIRECT_FIRST_INSTANCE),
    ("shader-f16", Features::SHADER_F16),
    ("dual-source-blending", Features::DUAL_SOURCE_BLENDING),
];

enum Obj {
    Buffer(Buffer),
    Texture(Texture),
    View(TextureView),
    Sampler(Sampler),
    GroupLayout(BindGroupLayout),
    Group(BindGroup),
    Layout(PipelineLayout),
    Shader(ShaderModule),
    Render(RenderPipeline),
    Compute(ComputePipeline),
    Bundle(RenderBundle),
    Queries(QuerySet),
    Commands(CommandBuffer),
}

struct Dev {
    device: Device,
    queue: Queue,
    errors: Arc<Mutex<Vec<String>>>,
}

/// A canvas' picture on its way out of the graphics card.
struct Grab {
    buffer: Buffer,
    state: Arc<AtomicU8>,
    size: (u32, u32),
    row: u32,
    format: TextureFormat,
}

struct Screen {
    dev: u32,
    format: TextureFormat,
    usage: TextureUsages,
    views: Vec<TextureFormat>,
    opaque: bool,
    /// The number of the texture being drawn, until it is shown.
    current: Option<u32>,
    grabs: VecDeque<Grab>,
}

#[derive(Default)]
pub struct Gpu {
    instance: Option<Instance>,
    adapter: Option<Adapter>,
    /// Tell pages the truth about limits and features, or what every
    /// graphics card has.
    detailed: bool,
    devices: HashMap<u32, Dev>,
    objects: HashMap<u32, Obj>,
    screens: HashMap<i64, Screen>,
    /// Mappings and finished work that a page waits for: 1 done, 2 failed.
    waits: HashMap<u32, Arc<AtomicU8>>,
}

/// Futures of the native backend are ready at once.
fn now<F: Future>(f: F) -> F::Output {
    let mut f = std::pin::pin!(f);
    let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
    loop {
        if let std::task::Poll::Ready(v) = f.as_mut().poll(&mut cx) {
            return v;
        }
        std::thread::yield_now();
    }
}

// --- reading descriptions -------------------------------------------------

fn field<'a>(v: &'a Value, k: &str) -> Option<&'a Value> {
    v.get(k).filter(|v| !v.is_null())
}

fn u(v: &Value, k: &str, or: u64) -> u64 {
    field(v, k).and_then(Value::as_f64).map_or(or, |f| f.max(0.0) as u64)
}

fn u32_(v: &Value, k: &str, or: u32) -> u32 {
    u(v, k, or as u64).min(u32::MAX as u64) as u32
}

fn f(v: &Value, k: &str, or: f64) -> f64 {
    field(v, k).and_then(Value::as_f64).unwrap_or(or)
}

fn yes(v: &Value, k: &str) -> bool {
    field(v, k).and_then(Value::as_bool).unwrap_or(false)
}

fn list<'a>(v: &'a Value, k: &str) -> &'a [Value] {
    v.get(k).and_then(Value::as_array).map_or(&[], |a| a)
}

/// One of WebGPU's words, such as a format.
fn word<T: DeserializeOwned>(v: &Value) -> Res<T> {
    T::deserialize(v).or_else(|_| bad(&format!("{v} is not a valid value here")))
}

fn opt<T: DeserializeOwned>(v: &Value, k: &str) -> Res<Option<T>> {
    field(v, k).map(word).transpose()
}

fn or<T: DeserializeOwned>(v: &Value, k: &str, or: T) -> Res<T> {
    Ok(opt(v, k)?.unwrap_or(or))
}

fn need<T: DeserializeOwned>(v: &Value, k: &str) -> Res<T> {
    match opt(v, k)? {
        Some(t) => Ok(t),
        None => bad(&format!("'{k}' is required")),
    }
}

/// `[a, b, c]` or a dictionary with these names.
fn triple(v: Option<&Value>, names: [&str; 3], or: [u32; 3]) -> [u32; 3] {
    let Some(v) = v.filter(|v| !v.is_null()) else { return or };
    let mut out = or;
    for i in 0..3 {
        let n = if v.is_array() { v.get(i) } else { v.get(names[i]) };
        if let Some(n) = n.and_then(Value::as_f64) {
            out[i] = n.clamp(0.0, u32::MAX as f64) as u32;
        }
    }
    out
}

fn extent(v: Option<&Value>) -> Extent3d {
    let [width, height, depth_or_array_layers] = triple(v, ["width", "height", "depthOrArrayLayers"], [1, 1, 1]);
    Extent3d { width, height, depth_or_array_layers }
}

fn color(v: Option<&Value>) -> Color {
    let at = |i: usize, n: &str| v.and_then(|v| if v.is_array() { v.get(i) } else { v.get(n) }).and_then(Value::as_f64).unwrap_or(0.0);
    Color { r: at(0, "r"), g: at(1, "g"), b: at(2, "b"), a: at(3, "a") }
}

fn layout(v: &Value) -> TexelCopyBufferLayout {
    let some = |k| field(v, k).map(|_| u32_(v, k, 0));
    TexelCopyBufferLayout { offset: u(v, "offset", 0), bytes_per_row: some("bytesPerRow"), rows_per_image: some("rowsPerImage") }
}

fn constants(v: &Value) -> Vec<(&str, f64)> {
    v.get("constants").and_then(Value::as_object).map_or(Vec::new(), |o| o.iter().filter_map(|(k, v)| Some((k.as_str(), v.as_f64()?))).collect())
}

fn depth_stencil(v: &Value) -> Res<Option<DepthStencilState>> {
    let Some(d) = field(v, "depthStencil") else { return Ok(None) };
    let face = |k: &str| -> Res<StencilFaceState> {
        let Some(s) = field(d, k) else { return Ok(StencilFaceState::IGNORE) };
        Ok(StencilFaceState {
            compare: or(s, "compare", CompareFunction::Always)?,
            fail_op: or(s, "failOp", StencilOperation::Keep)?,
            depth_fail_op: or(s, "depthFailOp", StencilOperation::Keep)?,
            pass_op: or(s, "passOp", StencilOperation::Keep)?,
        })
    };
    Ok(Some(DepthStencilState {
        format: need(d, "format")?,
        depth_write_enabled: opt(d, "depthWriteEnabled")?,
        depth_compare: opt(d, "depthCompare")?,
        stencil: StencilState {
            front: face("stencilFront")?,
            back: face("stencilBack")?,
            read_mask: u32_(d, "stencilReadMask", u32::MAX),
            write_mask: u32_(d, "stencilWriteMask", u32::MAX),
        },
        bias: DepthBiasState { constant: f(d, "depthBias", 0.0) as i32, slope_scale: f(d, "depthBiasSlopeScale", 0.0) as f32, clamp: f(d, "depthBiasClamp", 0.0) as f32 },
    }))
}

fn target(v: &Value) -> Res<Option<ColorTargetState>> {
    if v.is_null() {
        return Ok(None);
    }
    let part = |b: &Value, k: &str| -> Res<BlendComponent> {
        let Some(c) = field(b, k) else { return Ok(BlendComponent::REPLACE) };
        Ok(BlendComponent {
            src_factor: or(c, "srcFactor", BlendFactor::One)?,
            dst_factor: or(c, "dstFactor", BlendFactor::Zero)?,
            operation: or(c, "operation", BlendOperation::Add)?,
        })
    };
    let blend = match field(v, "blend") {
        Some(b) => Some(BlendState { color: part(b, "color")?, alpha: part(b, "alpha")? }),
        None => None,
    };
    Ok(Some(ColorTargetState { format: need(v, "format")?, blend, write_mask: ColorWrites::from_bits_truncate(u32_(v, "writeMask", 15)) }))
}

fn primitive(v: &Value) -> Res<PrimitiveState> {
    let p = v.get("primitive").unwrap_or(&Value::Null);
    let cull_mode = match field(p, "cullMode").and_then(Value::as_str) {
        None | Some("none") => None,
        Some("front") => Some(Face::Front),
        Some("back") => Some(Face::Back),
        Some(_) => return bad("cullMode is not valid"),
    };
    Ok(PrimitiveState {
        topology: or(p, "topology", PrimitiveTopology::TriangleList)?,
        strip_index_format: opt(p, "stripIndexFormat")?,
        front_face: or(p, "frontFace", FrontFace::Ccw)?,
        cull_mode,
        unclipped_depth: yes(p, "unclippedDepth"),
        ..Default::default()
    })
}

fn layout_entry(e: &Value) -> Res<BindGroupLayoutEntry> {
    let ty = if let Some(b) = field(e, "buffer") {
        BindingType::Buffer {
            ty: match field(b, "type").and_then(Value::as_str) {
                None | Some("uniform") => BufferBindingType::Uniform,
                Some("storage") => BufferBindingType::Storage { read_only: false },
                Some("read-only-storage") => BufferBindingType::Storage { read_only: true },
                Some(_) => return bad("buffer type is not valid"),
            },
            has_dynamic_offset: yes(b, "hasDynamicOffset"),
            min_binding_size: NonZeroU64::new(u(b, "minBindingSize", 0)),
        }
    } else if let Some(s) = field(e, "sampler") {
        BindingType::Sampler(match field(s, "type").and_then(Value::as_str) {
            None | Some("filtering") => SamplerBindingType::Filtering,
            Some("non-filtering") => SamplerBindingType::NonFiltering,
            Some("comparison") => SamplerBindingType::Comparison,
            Some(_) => return bad("sampler type is not valid"),
        })
    } else if let Some(t) = field(e, "texture") {
        BindingType::Texture {
            sample_type: match field(t, "sampleType").and_then(Value::as_str) {
                None | Some("float") => TextureSampleType::Float { filterable: true },
                Some("unfilterable-float") => TextureSampleType::Float { filterable: false },
                Some("depth") => TextureSampleType::Depth,
                Some("sint") => TextureSampleType::Sint,
                Some("uint") => TextureSampleType::Uint,
                Some(_) => return bad("sampleType is not valid"),
            },
            view_dimension: or(t, "viewDimension", TextureViewDimension::D2)?,
            multisampled: yes(t, "multisampled"),
        }
    } else if let Some(s) = field(e, "storageTexture") {
        BindingType::StorageTexture {
            access: or(s, "access", StorageTextureAccess::WriteOnly)?,
            format: need(s, "format")?,
            view_dimension: or(s, "viewDimension", TextureViewDimension::D2)?,
        }
    } else {
        return bad("a bind group layout entry needs a kind of binding");
    };
    Ok(BindGroupLayoutEntry { binding: u32_(e, "binding", 0), visibility: ShaderStages::from_bits_truncate(ShaderStagesBits([u32_(e, "visibility", 0), 0])), ty, count: None })
}

/// A part of a buffer; `size` < 0 means the rest. None if it is empty.
fn part(b: &Buffer, offset: f64, size: f64) -> Res<Option<BufferSlice<'_>>> {
    let (all, from) = (b.size(), offset.max(0.0) as u64);
    let n = if size < 0.0 { all.saturating_sub(from) } else { size as u64 };
    if from.checked_add(n).map_or(true, |end| end > all) {
        return invalid("the range is outside the buffer");
    }
    Ok((n > 0).then(|| b.slice(from..from + n)))
}

macro_rules! getters {
    ($($name:ident $var:ident $ty:ty, $what:literal;)*) => {
        $(fn $name(&self, n: u64) -> Res<&$ty> {
            match self.objects.get(&(n as u32)) {
                Some(Obj::$var(o)) => Ok(o),
                _ => invalid(concat!("the ", $what, " is not usable")),
            }
        })*
    };
}

// --- commands ---------------------------------------------------------------

/// Numbers of one command buffer.
struct Reader<'a> {
    v: &'a [f64],
    at: usize,
}

impl Reader<'_> {
    fn n(&mut self) -> f64 {
        self.at += 1;
        self.v.get(self.at - 1).copied().unwrap_or(0.0)
    }
    fn u(&mut self) -> u32 {
        self.n() as u32
    }
    fn id(&mut self) -> u64 {
        self.n() as u64
    }
    fn many(&mut self) -> Vec<u32> {
        let n = (self.u() as usize).min(self.v.len().saturating_sub(self.at));
        (0..n).map(|_| self.u()).collect()
    }
    fn done(&self) -> bool {
        self.at >= self.v.len()
    }
}

/// Commands that render passes and bundles share.
macro_rules! draw_command {
    ($self:ident, $p:ident, $op:expr, $r:ident) => {
        match $op {
            10 => $p.set_pipeline($self.render($r.id())?),
            11 => {
                let (i, id, offsets) = ($r.u(), $r.n(), $r.many());
                $p.set_bind_group(i, if id < 0.0 { None } else { Some($self.group(id as u64)?) }, &offsets);
            }
            12 => {
                let (slot, id, from, size) = ($r.u(), $r.n(), $r.n(), $r.n());
                let s = if id < 0.0 { None } else { part($self.buffer(id as u64)?, from, size)? };
                $p.set_vertex_buffer(slot, s);
            }
            13 => {
                let (id, wide, from, size) = ($r.id(), $r.u(), $r.n(), $r.n());
                let Some(s) = part($self.buffer(id)?, from, size)? else { return invalid("the index buffer is empty") };
                $p.set_index_buffer(s, if wide != 0 { IndexFormat::Uint32 } else { IndexFormat::Uint16 });
            }
            14 => {
                let (n, i, v0, i0) = ($r.u(), $r.u(), $r.u(), $r.u());
                $p.draw(v0..v0.saturating_add(n), i0..i0.saturating_add(i));
            }
            15 => {
                let (n, i, first, base, i0) = ($r.u(), $r.u(), $r.u(), $r.n() as i32, $r.u());
                $p.draw_indexed(first..first.saturating_add(n), base, i0..i0.saturating_add(i));
            }
            16 => {
                let (id, at) = ($r.id(), $r.id());
                $p.draw_indirect($self.buffer(id)?, at);
            }
            17 => {
                let (id, at) = ($r.id(), $r.id());
                $p.draw_indexed_indirect($self.buffer(id)?, at);
            }
            _ => return bad("unknown command"),
        }
    };
}

impl Gpu {
    getters! {
        buffer Buffer Buffer, "buffer"; texture Texture Texture, "texture"; view View TextureView, "texture view";
        group_layout GroupLayout BindGroupLayout, "bind group layout"; group Group BindGroup, "bind group";
        layout Layout PipelineLayout, "pipeline layout"; shader Shader ShaderModule, "shader module";
        render Render RenderPipeline, "render pipeline"; compute Compute ComputePipeline, "compute pipeline";
        bundle Bundle RenderBundle, "render bundle"; queries Queries QuerySet, "query set";
    }

    fn dev(&self, d: u32) -> Res<&Dev> {
        self.devices.get(&d).ok_or_else(|| "l:the device is lost".into())
    }

    /// Find a graphics card. Returns its limits and features as JSON, or
    /// nothing. `detailed`: as they are, rather than the least common ones.
    pub fn adapter(&mut self, detailed: bool, low_power: bool) -> Option<String> {
        self.detailed = detailed;
        if self.adapter.is_none() {
            let instance = self.instance.get_or_insert_with(|| {
                let mut d = InstanceDescriptor::new_without_display_handle();
                d.backends = Backends::VULKAN;
                Instance::new(d)
            });
            let power_preference = if low_power { PowerPreference::LowPower } else { PowerPreference::HighPerformance };
            // Buckets: many computers share each set of limits.
            let o = RequestAdapterOptions { power_preference, apply_limit_buckets: true, ..Default::default() };
            self.adapter = now(instance.request_adapter(&o)).map_err(|e| eprintln!("raccoon: WebGPU: {e}")).ok();
        }
        let a = self.adapter.as_ref()?;
        let limits = if detailed { a.limits() } else { Limits::defaults() };
        let have = a.features();
        let names: Vec<&str> = FEATURES.iter().filter(|(_, f)| detailed && have.contains(*f)).map(|(n, _)| *n).collect();
        Some(serde_json::json!({ "limits": limits, "features": names }).to_string())
    }

    /// Open device `id`; returns its limits as JSON.
    pub fn device(&mut self, id: u32, desc: &str) -> Res<String> {
        let desc: Value = serde_json::from_str(desc).unwrap_or_default();
        let a = self.adapter.as_ref().ok_or("i:no adapter")?;
        let mut features = Features::empty();
        for n in list(&desc, "requiredFeatures") {
            match FEATURES.iter().find(|(k, f)| Some(*k) == n.as_str() && self.detailed && a.features().contains(*f)) {
                Some((_, f)) => features |= *f,
                None => return bad(&format!("feature {n} is not supported")),
            }
        }
        // Limits that were asked for, on top of the usual ones.
        let mut limits = serde_json::to_value(Limits::defaults()).unwrap_or_default();
        if let (Some(have), Some(want)) = (limits.as_object_mut(), desc.get("requiredLimits").and_then(Value::as_object)) {
            for (k, v) in want.iter().filter(|(_, v)| !v.is_null()) {
                match have.get_mut(k) {
                    Some(h) => {
                        let (a, b) = (h.as_f64().unwrap_or(0.0), v.as_f64().unwrap_or(0.0));
                        // Alignments get stricter downwards.
                        if if k.starts_with("min") { b < a } else { b > a } {
                            *h = (b as u64).into();
                        }
                    }
                    None => return Err(format!("o:limit {k} is not known")),
                }
            }
        }
        let limits: Limits = serde_json::from_value(limits).or_else(|_| bad("the limits are not valid"))?;
        let d = DeviceDescriptor { required_features: features, required_limits: limits, memory_hints: MemoryHints::MemoryUsage, ..Default::default() };
        let (device, queue) = now(a.request_device(&d)).map_err(|e| format!("o:{e}"))?;
        let errors = Arc::new(Mutex::new(Vec::new()));
        let sink = errors.clone();
        device.on_uncaptured_error(Arc::new(move |e: Error| {
            let (kind, text) = match &e {
                Error::OutOfMemory { .. } => ('m', "out of memory".to_owned()),
                Error::Validation { description, .. } => ('v', description.clone()),
                Error::Internal { description, .. } => ('i', description.clone()),
            };
            sink.lock().unwrap().push(format!("{kind}:{text}"));
        }));
        let sink = errors.clone();
        device.set_device_lost_callback(move |_, why| sink.lock().unwrap().push(format!("l:{why}")));
        let limits = serde_json::to_string(&device.limits()).unwrap_or_default();
        self.devices.insert(id, Dev { device, queue, errors });
        Ok(limits)
    }

    /// Run `f`; the first error of it, or nothing.
    fn checked(&mut self, dev: u32, f: impl FnOnce(&mut Self) -> Res<()>) -> String {
        let r = f(self);
        let mut all = self.devices.get(&dev).map_or(Vec::new(), |d| std::mem::take(&mut *d.errors.lock().unwrap()));
        if let Err(e) = r {
            all.insert(0, e);
        }
        // Losing the device matters most.
        let i = all.iter().position(|e| e.starts_with("l:")).unwrap_or(0);
        if all.is_empty() { String::new() } else { all.swap_remove(i) }
    }

    /// Make object `id`.
    pub fn make(&mut self, dev: u32, id: u32, kind: &str, desc: &str) -> String {
        let desc: Value = serde_json::from_str(desc).unwrap_or_default();
        self.checked(dev, |s| {
            let o = s.create(dev, kind, &desc)?;
            s.objects.insert(id, o);
            Ok(())
        })
    }

    fn create(&self, dev: u32, kind: &str, v: &Value) -> Res<Obj> {
        let d = &self.dev(dev)?.device;
        let label = field(v, "label").and_then(Value::as_str);
        Ok(match kind {
            "buffer" => {
                let (size, mapped) = (u(v, "size", 0), yes(v, "mappedAtCreation"));
                if mapped && size % 4 != 0 {
                    return Err("r:the size of a mapped buffer must be a multiple of 4".into());
                }
                Obj::Buffer(d.create_buffer(&BufferDescriptor { label, size, usage: BufferUsages::from_bits_truncate(BufferUsagesBits([u32_(v, "usage", 0), 0])), mapped_at_creation: mapped }))
            }
            "texture" => {
                let views: Vec<TextureFormat> = list(v, "viewFormats").iter().map(word).collect::<Res<_>>()?;
                Obj::Texture(d.create_texture(&TextureDescriptor {
                    label,
                    size: extent(v.get("size")),
                    mip_level_count: u32_(v, "mipLevelCount", 1),
                    sample_count: u32_(v, "sampleCount", 1),
                    dimension: or(v, "dimension", TextureDimension::D2)?,
                    format: need(v, "format")?,
                    usage: TextureUsages::from_bits_truncate(u32_(v, "usage", 0)),
                    view_formats: &views,
                    texture_binding_view_dimension: opt(v, "textureBindingViewDimension")?,
                }))
            }
            "view" => {
                let some = |k| field(v, k).map(|_| u32_(v, k, 0));
                Obj::View(self.texture(u(v, "texture", 0))?.create_view(&TextureViewDescriptor {
                    label,
                    format: opt(v, "format")?,
                    dimension: opt(v, "dimension")?,
                    usage: some("usage").filter(|u| *u != 0).map(TextureUsages::from_bits_truncate),
                    aspect: or(v, "aspect", TextureAspect::All)?,
                    base_mip_level: u32_(v, "baseMipLevel", 0),
                    mip_level_count: some("mipLevelCount"),
                    base_array_layer: u32_(v, "baseArrayLayer", 0),
                    array_layer_count: some("arrayLayerCount"),
                    ..Default::default()
                }))
            }
            "sampler" => Obj::Sampler(d.create_sampler(&SamplerDescriptor {
                label,
                address_mode_u: or(v, "addressModeU", AddressMode::ClampToEdge)?,
                address_mode_v: or(v, "addressModeV", AddressMode::ClampToEdge)?,
                address_mode_w: or(v, "addressModeW", AddressMode::ClampToEdge)?,
                mag_filter: or(v, "magFilter", FilterMode::Nearest)?,
                min_filter: or(v, "minFilter", FilterMode::Nearest)?,
                mipmap_filter: or(v, "mipmapFilter", MipmapFilterMode::Nearest)?,
                lod_min_clamp: f(v, "lodMinClamp", 0.0) as f32,
                lod_max_clamp: f(v, "lodMaxClamp", 32.0) as f32,
                compare: opt(v, "compare")?,
                anisotropy_clamp: u(v, "maxAnisotropy", 1).min(16) as u16,
                border_color: None,
            })),
            "groupLayout" => {
                let entries: Vec<_> = list(v, "entries").iter().map(layout_entry).collect::<Res<_>>()?;
                Obj::GroupLayout(d.create_bind_group_layout(&BindGroupLayoutDescriptor { label, entries: &entries }))
            }
            "group" => {
                let entries = list(v, "entries");
                // Textures given directly stand for their usual view.
                let views: Vec<Option<TextureView>> = entries
                    .iter()
                    .map(|e| match e.get("resource").and_then(Value::as_u64).and_then(|n| self.objects.get(&(n as u32))) {
                        Some(Obj::Texture(t)) => Some(t.create_view(&Default::default())),
                        _ => None,
                    })
                    .collect();
                let mut out = Vec::with_capacity(entries.len());
                for (e, own) in entries.iter().zip(&views) {
                    let r = e.get("resource").unwrap_or(&Value::Null);
                    let resource = match (own, r.as_u64()) {
                        (Some(v), _) => BindingResource::TextureView(v),
                        (None, Some(n)) => match self.objects.get(&(n as u32)) {
                            Some(Obj::Sampler(s)) => BindingResource::Sampler(s),
                            Some(Obj::View(v)) => BindingResource::TextureView(v),
                            Some(Obj::Buffer(b)) => b.as_entire_binding(),
                            _ => return invalid("a resource of the bind group is not usable"),
                        },
                        (None, None) => {
                            let size = field(r, "size").map(|_| u(r, "size", 0));
                            if size == Some(0) {
                                return invalid("a buffer binding is empty");
                            }
                            BindingResource::Buffer(BufferBinding { buffer: self.buffer(u(r, "buffer", 0))?, offset: u(r, "offset", 0), size: size.and_then(NonZeroU64::new) })
                        }
                    };
                    out.push(BindGroupEntry { binding: u32_(e, "binding", 0), resource });
                }
                Obj::Group(d.create_bind_group(&BindGroupDescriptor { label, layout: self.group_layout(u(v, "layout", 0))?, entries: &out }))
            }
            "layout" => {
                let l = list(v, "bindGroupLayouts").iter().map(|n| n.as_u64().map(|n| self.group_layout(n)).transpose()).collect::<Res<Vec<_>>>()?;
                Obj::Layout(d.create_pipeline_layout(&PipelineLayoutDescriptor { label, bind_group_layouts: &l, immediate_size: 0 }))
            }
            "autoLayout" => {
                let (p, i) = (u(v, "pipeline", 0), u32_(v, "index", 0));
                if i >= d.limits().max_bind_groups {
                    return invalid("there is no such bind group");
                }
                Obj::GroupLayout(match self.objects.get(&(p as u32)) {
                    Some(Obj::Render(p)) => p.get_bind_group_layout(i),
                    Some(Obj::Compute(p)) => p.get_bind_group_layout(i),
                    _ => return invalid("the pipeline is not usable"),
                })
            }
            "shader" => {
                let code = field(v, "code").and_then(Value::as_str).unwrap_or("");
                Obj::Shader(d.create_shader_module(ShaderModuleDescriptor { label, source: ShaderSource::Wgsl(code.into()) }))
            }
            "render" => {
                let vs = v.get("vertex").unwrap_or(&Value::Null);
                let mut attributes = Vec::new();
                for b in list(vs, "buffers") {
                    let a = list(b, "attributes").iter().map(|a| Ok(VertexAttribute { format: need(a, "format")?, offset: u(a, "offset", 0), shader_location: u32_(a, "shaderLocation", 0) }));
                    attributes.push(a.collect::<Res<Vec<_>>>()?);
                }
                let mut buffers = Vec::new();
                for (b, a) in list(vs, "buffers").iter().zip(&attributes) {
                    buffers.push(if b.is_null() {
                        None
                    } else {
                        Some(VertexBufferLayout { array_stride: u(b, "arrayStride", 0), step_mode: or(b, "stepMode", VertexStepMode::Vertex)?, attributes: a })
                    });
                }
                let entry = |s: &'static str, v: &Value| field(v, s).and_then(Value::as_str).map(str::to_owned);
                let (vc, ve) = (constants(vs), entry("entryPoint", vs));
                let fs = field(v, "fragment");
                let (fc, fe) = (fs.map_or(Vec::new(), constants), fs.and_then(|f| entry("entryPoint", f)));
                let targets = fs.map_or(Ok(Vec::new()), |f| list(f, "targets").iter().map(target).collect::<Res<Vec<_>>>())?;
                let options = |constants| PipelineCompilationOptions { constants, ..Default::default() };
                let fragment = match fs {
                    Some(f) => Some(FragmentState { module: self.shader(u(f, "module", 0))?, entry_point: fe.as_deref(), compilation_options: options(&fc), targets: &targets }),
                    None => None,
                };
                let ms = v.get("multisample").unwrap_or(&Value::Null);
                Obj::Render(d.create_render_pipeline(&RenderPipelineDescriptor {
                    label,
                    layout: self.layout_of(v)?,
                    vertex: VertexState { module: self.shader(u(vs, "module", 0))?, entry_point: ve.as_deref(), compilation_options: options(&vc), buffers: &buffers },
                    primitive: primitive(v)?,
                    depth_stencil: depth_stencil(v)?,
                    multisample: MultisampleState { count: u32_(ms, "count", 1), mask: u(ms, "mask", u32::MAX as u64), alpha_to_coverage_enabled: yes(ms, "alphaToCoverageEnabled") },
                    fragment,
                    multiview_mask: None,
                    cache: None,
                }))
            }
            "compute" => {
                let c = v.get("compute").unwrap_or(&Value::Null);
                let k = constants(c);
                Obj::Compute(d.create_compute_pipeline(&ComputePipelineDescriptor {
                    label,
                    layout: self.layout_of(v)?,
                    module: self.shader(u(c, "module", 0))?,
                    entry_point: field(c, "entryPoint").and_then(Value::as_str),
                    compilation_options: PipelineCompilationOptions { constants: &k, ..Default::default() },
                    cache: None,
                }))
            }
            "queries" => {
                if v.get("type").and_then(Value::as_str) != Some("occlusion") {
                    return bad("only occlusion queries are supported");
                }
                Obj::Queries(d.create_query_set(&QuerySetDescriptor { label, ty: QueryType::Occlusion, count: u32_(v, "count", 0) }))
            }
            _ => return bad("unknown kind of object"),
        })
    }

    /// None: made from the shaders ("auto").
    fn layout_of(&self, v: &Value) -> Res<Option<&PipelineLayout>> {
        v.get("layout").and_then(Value::as_u64).map(|n| self.layout(n)).transpose()
    }

    /// Forget an object; the graphics card frees it when it is done with it.
    pub fn drop_object(&mut self, id: u32) {
        self.objects.remove(&id);
    }

    pub fn destroy(&mut self, id: u32) {
        match self.objects.get(&id) {
            Some(Obj::Buffer(b)) => b.destroy(),
            Some(Obj::Texture(t)) => t.destroy(),
            Some(Obj::Queries(q)) => q.destroy(),
            _ => {}
        }
    }

    pub fn destroy_device(&mut self, dev: u32) {
        if let Some(d) = self.devices.remove(&dev) {
            d.device.destroy();
        }
        self.screens.retain(|_, s| s.dev != dev);
    }

    fn attachment(&self, v: &Value, k: &str, made: &mut Vec<TextureView>) -> Res<()> {
        let n = u(v, k, 0);
        made.push(match self.objects.get(&(n as u32)) {
            Some(Obj::Texture(t)) => t.create_view(&Default::default()),
            _ => self.view(n)?.clone(),
        });
        Ok(())
    }

    fn texel_buffer(&self, v: &Value) -> Res<TexelCopyBufferInfo<'_>> {
        Ok(TexelCopyBufferInfo { buffer: self.buffer(u(v, "buffer", 0))?, layout: layout(v) })
    }

    fn texel_texture(&self, v: &Value) -> Res<TexelCopyTextureInfo<'_>> {
        let [x, y, z] = triple(v.get("origin"), ["x", "y", "z"], [0; 3]);
        Ok(TexelCopyTextureInfo { texture: self.texture(u(v, "texture", 0))?, mip_level: u32_(v, "mipLevel", 0), origin: Origin3d { x, y, z }, aspect: or(v, "aspect", TextureAspect::All)? })
    }

    /// Record command buffer `id`. `json` has the descriptions that the
    /// numbers refer to.
    pub fn record(&mut self, dev: u32, id: u32, commands: &[f64], json: &str) -> String {
        let json: Value = serde_json::from_str(json).unwrap_or_default();
        self.checked(dev, |s| {
            let c = s.encode(dev, commands, &json)?;
            s.objects.insert(id, Obj::Commands(c));
            Ok(())
        })
    }

    fn encode(&self, dev: u32, commands: &[f64], json: &Value) -> Res<CommandBuffer> {
        let mut e = self.dev(dev)?.device.create_command_encoder(&Default::default());
        let mut r = Reader { v: commands, at: 0 };
        let at = |n: u32| json.get(n as usize).unwrap_or(&Value::Null);
        while !r.done() {
            match r.u() {
                1 => self.render_pass(&mut e, at(r.u()), &mut r)?,
                3 => {
                    let mut p = e.begin_compute_pass(&Default::default());
                    loop {
                        match r.u() {
                            10 => p.set_pipeline(self.compute(r.id())?),
                            11 => {
                                let (i, id, offsets) = (r.u(), r.n(), r.many());
                                p.set_bind_group(i, if id < 0.0 { None } else { Some(self.group(id as u64)?) }, &offsets);
                            }
                            30 => {
                                let (x, y, z) = (r.u(), r.u(), r.u());
                                p.dispatch_workgroups(x, y, z);
                            }
                            31 => {
                                let (id, at) = (r.id(), r.id());
                                p.dispatch_workgroups_indirect(self.buffer(id)?, at);
                            }
                            2 => break,
                            _ => return bad("unknown command"),
                        }
                    }
                }
                40 => {
                    let (a, a0, b, b0, n) = (r.id(), r.id(), r.id(), r.id(), r.n());
                    let n = if n < 0.0 { None } else { Some(n as u64) };
                    e.copy_buffer_to_buffer(self.buffer(a)?, a0, self.buffer(b)?, b0, n);
                }
                op @ 41..=43 => {
                    let v = at(r.u());
                    let (a, b, size) = (&v[0], &v[1], extent(v.get(2)));
                    match op {
                        41 => e.copy_buffer_to_texture(self.texel_buffer(a)?, self.texel_texture(b)?, size),
                        42 => e.copy_texture_to_buffer(self.texel_texture(a)?, self.texel_buffer(b)?, size),
                        _ => e.copy_texture_to_texture(self.texel_texture(a)?, self.texel_texture(b)?, size),
                    }
                }
                44 => {
                    let (b, from, n) = (r.id(), r.id(), r.n());
                    e.clear_buffer(self.buffer(b)?, from, (n >= 0.0).then_some(n as u64));
                }
                45 => {
                    let (q, first, n, b, to) = (r.id(), r.u(), r.u(), r.id(), r.id());
                    e.resolve_query_set(self.queries(q)?, first..first.saturating_add(n), self.buffer(b)?, to);
                }
                _ => return bad("unknown command"),
            }
        }
        Ok(e.finish())
    }

    fn render_pass(&self, e: &mut CommandEncoder, v: &Value, r: &mut Reader) -> Res<()> {
        let mut views = Vec::new();
        let colors = list(v, "colorAttachments");
        for c in colors.iter().filter(|c| !c.is_null()) {
            self.attachment(c, "view", &mut views)?;
            if field(c, "resolveTarget").is_some() {
                self.attachment(c, "resolveTarget", &mut views)?;
            }
        }
        let depth = field(v, "depthStencilAttachment");
        if let Some(d) = depth {
            self.attachment(d, "view", &mut views)?;
        }
        let mut views = views.iter();
        let keep = |v: &Value, k: &str| if v.get(k).and_then(Value::as_str) == Some("discard") { StoreOp::Discard } else { StoreOp::Store };
        let mut out = Vec::new();
        for c in colors {
            if c.is_null() {
                out.push(None);
                continue;
            }
            let view = views.next().unwrap();
            let load = if c.get("loadOp").and_then(Value::as_str) == Some("clear") { LoadOp::Clear(color(c.get("clearValue"))) } else { LoadOp::Load };
            out.push(Some(RenderPassColorAttachment {
                view,
                depth_slice: field(c, "depthSlice").map(|_| u32_(c, "depthSlice", 0)),
                resolve_target: field(c, "resolveTarget").and_then(|_| views.next()),
                ops: Operations { load, store: keep(c, "storeOp") },
            }));
        }
        let depth_stencil_attachment = depth.map(|d| {
            // No operations: read only.
            let has = |a: &str, b: &str| field(d, a).is_some() || field(d, b).is_some();
            let clear = |k: &str| d.get(k).and_then(Value::as_str) == Some("clear");
            RenderPassDepthStencilAttachment {
                view: views.next().unwrap(),
                depth_ops: (has("depthLoadOp", "depthStoreOp") && !yes(d, "depthReadOnly"))
                    .then(|| Operations { load: if clear("depthLoadOp") { LoadOp::Clear(f(d, "depthClearValue", 0.0) as f32) } else { LoadOp::Load }, store: keep(d, "depthStoreOp") }),
                stencil_ops: (has("stencilLoadOp", "stencilStoreOp") && !yes(d, "stencilReadOnly"))
                    .then(|| Operations { load: if clear("stencilLoadOp") { LoadOp::Clear(u32_(d, "stencilClearValue", 0)) } else { LoadOp::Load }, store: keep(d, "stencilStoreOp") }),
            }
        });
        let occlusion_query_set = field(v, "occlusionQuerySet").map(|_| self.queries(u(v, "occlusionQuerySet", 0))).transpose()?;
        let mut p = e.begin_render_pass(&RenderPassDescriptor { label: None, color_attachments: &out, depth_stencil_attachment, timestamp_writes: None, occlusion_query_set, multiview_mask: None });
        loop {
            match r.u() {
                2 => return Ok(()),
                18 => {
                    let v = [r.n(), r.n(), r.n(), r.n(), r.n(), r.n()].map(|n| n as f32);
                    p.set_viewport(v[0], v[1], v[2], v[3], v[4], v[5]);
                }
                19 => {
                    let (x, y, w, h) = (r.u(), r.u(), r.u(), r.u());
                    p.set_scissor_rect(x, y, w, h);
                }
                20 => {
                    let (red, g, b, a) = (r.n(), r.n(), r.n(), r.n());
                    p.set_blend_constant(Color { r: red, g, b, a });
                }
                21 => p.set_stencil_reference(r.u()),
                22 => {
                    let b = r.many().iter().map(|n| self.bundle(*n as u64)).collect::<Res<Vec<_>>>()?;
                    p.execute_bundles(b);
                }
                23 => p.begin_occlusion_query(r.u()),
                24 => p.end_occlusion_query(),
                op => draw_command!(self, p, op, r),
            }
        }
    }

    /// Record render bundle `id`.
    pub fn record_bundle(&mut self, dev: u32, id: u32, commands: &[f64], desc: &str) -> String {
        let v: Value = serde_json::from_str(desc).unwrap_or_default();
        self.checked(dev, |s| {
            let o = s.encode_bundle(dev, commands, &v)?;
            s.objects.insert(id, Obj::Bundle(o));
            Ok(())
        })
    }

    fn encode_bundle(&self, dev: u32, commands: &[f64], v: &Value) -> Res<RenderBundle> {
        let formats = list(v, "colorFormats").iter().map(|f| if f.is_null() { Ok(None) } else { word(f).map(Some) }).collect::<Res<Vec<_>>>()?;
        let depth_stencil = match opt(v, "depthStencilFormat")? {
            Some(format) => Some(RenderBundleDepthStencil { format, depth_read_only: yes(v, "depthReadOnly"), stencil_read_only: yes(v, "stencilReadOnly") }),
            None => None,
        };
        let desc = RenderBundleEncoderDescriptor { label: None, color_formats: &formats, depth_stencil, sample_count: u32_(v, "sampleCount", 1), multiview: None };
        let mut p = self.dev(dev)?.device.create_render_bundle_encoder(&desc);
        let mut r = Reader { v: commands, at: 0 };
        while !r.done() {
            draw_command!(self, p, r.u(), r);
        }
        Ok(p.finish(&RenderBundleDescriptor { label: None }))
    }

    pub fn submit(&mut self, dev: u32, ids: &[u32]) -> String {
        self.checked(dev, |s| {
            let mut all = Vec::new();
            for id in ids {
                match s.objects.remove(id) {
                    Some(Obj::Commands(c)) => all.push(c),
                    _ => return invalid("a command buffer is not usable"),
                }
            }
            s.dev(dev)?.queue.submit(all);
            Ok(())
        })
    }

    pub fn write_buffer(&mut self, dev: u32, id: u32, offset: f64, data: &[u8]) -> String {
        self.checked(dev, |s| {
            s.dev(dev)?.queue.write_buffer(s.buffer(id as u64)?, offset.max(0.0) as u64, data);
            Ok(())
        })
    }

    /// `desc`: `[destination, layout, size]`.
    pub fn write_texture(&mut self, dev: u32, desc: &str, data: &[u8]) -> String {
        let v: Value = serde_json::from_str(desc).unwrap_or_default();
        self.checked(dev, |s| {
            s.dev(dev)?.queue.write_texture(s.texel_texture(&v[0])?, data, layout(&v[1]), extent(v.get(2)));
            Ok(())
        })
    }

    /// Copy a picture (straight RGBA) into a texture. `desc`:
    /// `[destination, size, source origin, flipY]`.
    pub fn write_image(&mut self, dev: u32, desc: &str, px: &[u8], w: u32, h: u32) -> String {
        let v: Value = serde_json::from_str(desc).unwrap_or_default();
        self.checked(dev, |s| {
            let to = s.texel_texture(&v[0])?;
            let size = extent(v.get(1));
            let [x0, y0, _] = triple(v.get(2), ["x", "y", "z"], [0; 3]);
            if x0 as u64 + size.width as u64 > w as u64 || y0 as u64 + size.height as u64 > h as u64 || px.len() < w as usize * h as usize * 4 {
                return Err("o:the copied part is outside the image".into());
            }
            let premultiply = yes(&v[0], "premultipliedAlpha");
            use TextureFormat as F;
            let bytes = match to.texture.format() {
                F::Rgba8Unorm | F::Rgba8UnormSrgb | F::Bgra8Unorm | F::Bgra8UnormSrgb => 4,
                F::Rgba16Float => 8,
                F::Rgba32Float => 16,
                F::R8Unorm => 1,
                F::Rg8Unorm => 2,
                _ => return invalid("images cannot be copied to this format"),
            };
            let format = to.texture.format();
            let mut out = Vec::with_capacity(size.width as usize * size.height as usize * bytes);
            for y in 0..size.height {
                let y = if v[3].as_bool() == Some(true) { y0 + size.height - 1 - y } else { y0 + y };
                let at = (y as usize * w as usize + x0 as usize) * 4;
                for p in px[at..at + size.width as usize * 4].chunks_exact(4) {
                    let mut c = [p[0], p[1], p[2], p[3]];
                    if premultiply {
                        for i in 0..3 {
                            c[i] = ((c[i] as u32 * c[3] as u32 + 127) / 255) as u8;
                        }
                    }
                    match format {
                        F::Bgra8Unorm | F::Bgra8UnormSrgb => out.extend([c[2], c[1], c[0], c[3]]),
                        F::Rgba16Float => c.iter().for_each(|c| out.extend(half(*c as f32 / 255.0).to_le_bytes())),
                        F::Rgba32Float => c.iter().for_each(|c| out.extend((*c as f32 / 255.0).to_le_bytes())),
                        _ => out.extend(&c[..bytes.min(4)]),
                    }
                }
            }
            let l = TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(size.width * bytes as u32), rows_per_image: Some(size.height) };
            s.dev(dev)?.queue.write_texture(to, &out, l, size);
            Ok(())
        })
    }

    // --- waiting ------------------------------------------------------------

    /// Start mapping buffer `id`; `done` is the number of the wait.
    pub fn map(&mut self, dev: u32, id: u32, write: bool, from: f64, size: f64, done: u32) -> String {
        self.checked(dev, |s| {
            let state = Arc::new(AtomicU8::new(0));
            let to = state.clone();
            match part(s.buffer(id as u64)?, from, size)? {
                Some(b) => b.map_async(if write { MapMode::Write } else { MapMode::Read }, move |r| to.store(if r.is_ok() { 1 } else { 2 }, Ordering::Release)),
                None => state.store(1, Ordering::Release),
            }
            s.waits.insert(done, state);
            Ok(())
        })
    }

    /// Have wait `done` end once everything submitted so far is finished.
    pub fn when_done(&mut self, dev: u32, done: u32) {
        let state = Arc::new(AtomicU8::new(0));
        let to = state.clone();
        match self.devices.get(&dev) {
            Some(d) => d.queue.on_submitted_work_done(move || to.store(1, Ordering::Release)),
            None => state.store(1, Ordering::Release),
        }
        self.waits.insert(done, state);
    }

    /// 0: not yet, 1: done, 2: failed.
    pub fn poll(&mut self, dev: u32, done: u32) -> u8 {
        match self.devices.get(&dev) {
            Some(d) => drop(d.device.poll(PollType::Poll)),
            None => return 2,
        }
        let r = self.waits.get(&done).map_or(2, |s| s.load(Ordering::Acquire));
        if r != 0 {
            self.waits.remove(&done);
        }
        r
    }

    /// Copy a mapped range out of or into buffer `id`.
    pub fn read(&self, id: u32, from: f64, out: &mut [u8]) -> bool {
        let Ok(Some(s)) = self.buffer(id as u64).and_then(|b| part(b, from, out.len() as f64)) else { return out.is_empty() };
        let Ok(m) = s.get_mapped_range() else { return false };
        out.copy_from_slice(&m);
        true
    }

    pub fn write(&self, id: u32, from: f64, data: &[u8]) -> bool {
        let Ok(Some(s)) = self.buffer(id as u64).and_then(|b| part(b, from, data.len() as f64)) else { return data.is_empty() };
        let Ok(mut m) = s.get_mapped_range_mut() else { return false };
        m.copy_from_slice(data);
        true
    }

    pub fn unmap(&mut self, dev: u32, id: u32) -> String {
        self.checked(dev, |s| {
            s.buffer(id as u64)?.unmap();
            Ok(())
        })
    }

    // --- canvases -------------------------------------------------------------

    pub fn configure(&mut self, canvas: i64, dev: u32, desc: &str) -> String {
        let v: Value = serde_json::from_str(desc).unwrap_or_default();
        self.checked(dev, |s| {
            s.dev(dev)?;
            let format: TextureFormat = need(&v, "format")?;
            if !matches!(format, TextureFormat::Bgra8Unorm | TextureFormat::Rgba8Unorm | TextureFormat::Rgba16Float) {
                return bad("a canvas cannot have this format");
            }
            let views = list(&v, "viewFormats").iter().map(word).collect::<Res<_>>()?;
            let usage = TextureUsages::from_bits_truncate(u32_(&v, "usage", 16)) | TextureUsages::COPY_SRC;
            let opaque = v.get("alphaMode").and_then(Value::as_str) != Some("premultiplied");
            s.unconfigure(canvas);
            s.screens.insert(canvas, Screen { dev, format, usage, views, opaque, current: None, grabs: VecDeque::new() });
            Ok(())
        })
    }

    pub fn unconfigure(&mut self, canvas: i64) {
        if let Some(id) = self.screens.remove(&canvas).and_then(|s| s.current) {
            self.objects.remove(&id);
        }
    }

    /// The number of the texture to draw canvas `canvas` on: `id`, if a new
    /// one is needed. 0 on failure.
    pub fn current(&mut self, canvas: i64, id: u32, w: u32, h: u32) -> u32 {
        let Some(s) = self.screens.get_mut(&canvas) else { return 0 };
        if let Some(n) = s.current {
            if matches!(self.objects.get(&n), Some(Obj::Texture(t)) if (t.width(), t.height()) == (w, h)) {
                return n;
            }
            self.objects.remove(&n);
        }
        let Some(d) = self.devices.get(&s.dev) else { return 0 };
        let size = Extent3d { width: w, height: h, depth_or_array_layers: 1 };
        let t = d.device.create_texture(&TextureDescriptor {
            label: None,
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: TextureDimension::D2,
            format: s.format,
            usage: s.usage,
            view_formats: &s.views,
            texture_binding_view_dimension: None,
        });
        self.objects.insert(id, Obj::Texture(t));
        s.current = Some(id);
        id
    }

    pub fn canvases(&self) -> Vec<i64> {
        self.screens.keys().copied().collect()
    }

    /// Whether a canvas' picture is still on its way.
    pub fn waiting(&self, canvas: i64) -> bool {
        self.screens.get(&canvas).is_some_and(|s| !s.grabs.is_empty())
    }

    /// What to show, if something new has arrived (as `WebGl::present`).
    pub fn present(&mut self, canvas: i64) -> Option<RgbaImage> {
        let s = self.screens.get_mut(&canvas)?;
        let d = self.devices.get(&s.dev)?;
        if s.current.is_none() && s.grabs.is_empty() {
            return None;
        }
        let _ = d.device.poll(PollType::Poll);
        let mut out = None;
        while let Some(g) = s.grabs.front() {
            if g.state.load(Ordering::Acquire) == 0 {
                if s.current.is_none() || s.grabs.len() < 2 {
                    break;
                }
                let _ = d.device.poll(PollType::Wait { submission_index: None, timeout: Some(std::time::Duration::from_secs(1)) });
            }
            let g = s.grabs.pop_front().unwrap();
            out = g.image(s.opaque).or(out);
        }
        if let Some(id) = s.current.take() {
            // The page has to ask for the next one.
            if let Some(Obj::Texture(t)) = self.objects.remove(&id) {
                s.grabs.push_back(Grab::start(d, &t));
            }
        }
        out
    }

    /// The picture being drawn, at once.
    pub fn pixels(&mut self, canvas: i64) -> Option<RgbaImage> {
        let s = self.screens.get(&canvas)?;
        let d = self.devices.get(&s.dev)?;
        let Some(Obj::Texture(t)) = self.objects.get(&s.current?) else { return None };
        let g = Grab::start(d, t);
        let _ = d.device.poll(PollType::Wait { submission_index: None, timeout: Some(std::time::Duration::from_secs(1)) });
        g.image(s.opaque)
    }
}

impl Grab {
    fn start(d: &Dev, t: &Texture) -> Grab {
        let size = (t.width(), t.height());
        let bytes = if t.format() == TextureFormat::Rgba16Float { 8 } else { 4 };
        let row = (size.0 * bytes).next_multiple_of(COPY_BYTES_PER_ROW_ALIGNMENT);
        let buffer = d.device.create_buffer(&BufferDescriptor { label: None, size: row as u64 * size.1 as u64, usage: BufferUsages::COPY_DST | BufferUsages::MAP_READ, mapped_at_creation: false });
        let mut e = d.device.create_command_encoder(&Default::default());
        let to = TexelCopyBufferInfo { buffer: &buffer, layout: TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(row), rows_per_image: None } };
        e.copy_texture_to_buffer(t.as_image_copy(), to, t.size());
        d.queue.submit([e.finish()]);
        let state = Arc::new(AtomicU8::new(0));
        let to = state.clone();
        buffer.map_async(MapMode::Read, .., move |r| to.store(if r.is_ok() { 1 } else { 2 }, Ordering::Release));
        Grab { buffer, state, size, row, format: t.format() }
    }

    fn image(self, opaque: bool) -> Option<RgbaImage> {
        if self.state.load(Ordering::Acquire) != 1 {
            return None;
        }
        let m = self.buffer.get_mapped_range(..).ok()?;
        let (w, h) = self.size;
        let mut px = Vec::with_capacity(w as usize * h as usize * 4);
        for r in m.chunks_exact(self.row as usize) {
            match self.format {
                TextureFormat::Bgra8Unorm => r[..w as usize * 4].chunks_exact(4).for_each(|p| px.extend([p[2], p[1], p[0], p[3]])),
                TextureFormat::Rgba16Float => r[..w as usize * 8].chunks_exact(2).for_each(|b| px.push((from_half(u16::from_le_bytes([b[0], b[1]])).clamp(0.0, 1.0) * 255.0 + 0.5) as u8)),
                _ => px.extend_from_slice(&r[..w as usize * 4]),
            }
        }
        for p in px.chunks_exact_mut(4) {
            let a = p[3] as u32;
            if opaque {
                p[3] = 255;
            } else if a != 255 && a != 0 {
                for c in &mut p[..3] {
                    *c = ((*c as u32 * 255 + a / 2) / a).min(255) as u8;
                }
            }
        }
        Some(RgbaImage { width: w, height: h, natural: (w as f32, h as f32), pixels: px })
    }
}

/// A half float; `v` is between 0 and 1.
fn half(v: f32) -> u16 {
    let b = v.to_bits();
    let e = (b >> 23) as i32 - 112;
    if e <= 0 { (v * 16777216.0) as u16 } else { ((e as u32) << 10 | (b >> 13 & 0x3ff)) as u16 }
}

fn from_half(h: u16) -> f32 {
    let (sign, e, m) = (if h >> 15 != 0 { -1.0 } else { 1.0 }, (h >> 10 & 31) as i32, (h & 0x3ff) as f32);
    match e {
        0 => sign * m / 16777216.0,
        31 => if m == 0.0 { sign * f32::INFINITY } else { 0.0 },
        _ => sign * (1.0 + m / 1024.0) * 2f32.powi(e - 15),
    }
}
