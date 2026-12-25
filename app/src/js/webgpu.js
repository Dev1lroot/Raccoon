// SPDX-License-Identifier: AGPL-3.0-or-later
// WebGPU. Evaluated the first time a page touches it, like webgl.js. Objects
// are numbers for the native side (raccoon_gfx::webgpu), which checks
// everything; the commands of a pass are collected here and go there in one
// call when the encoder is finished.
"use strict";
const { G, hidden, illegal, DOMException, Event, EventTarget, cvSource, setTimeout, permit, warn } = P;
const KEY = {};
let NEXT = 1;
const st = o => { const s = o && o.__rc_g; if (!s) throw new TypeError("Illegal invocation"); return s; };
const gone = typeof FinalizationRegistry === "function" ? new FinalizationRegistry(id => H.gpuDrop(id)) : null;
class Base { constructor(k, s, label) { if (k !== KEY) illegal(); hidden(this, "__rc_g", s); s.label = String(label ?? ""); } get label() { return st(this).label; } set label(v) { st(this).label = String(v); } }
// An object with a number, freed when the page forgets it.
class Numbered extends Base { constructor(k, s, label) { super(k, s, label); if (gone) gone.register(this, s.id); } }
// A description for the native side: objects become their numbers.
const plain = v => {
  if (v === null || v === undefined) return null;
  if (typeof v === "string" || typeof v === "boolean") return v;
  if (typeof v === "number") return Number.isFinite(v) ? v : null;
  if (typeof v === "bigint") return Number(v);
  if (typeof v !== "object") return null;
  if (v instanceof Base) return v.__rc_g.id;
  if (Array.isArray(v) || typeof v[Symbol.iterator] === "function") return Array.from(v, plain);
  const o = {}; for (const k in v) if (v[k] !== undefined) o[k] = plain(v[k]); return o;
};
const json = v => JSON.stringify(plain(v));
const until = (dev, start) => new Promise(done => {
  const n = NEXT++, err = start(n), wait = () => { const r = H.gpuPoll(dev, n); if (r) done(r === 1 ? "" : "v:the operation was aborted"); else setTimeout(wait, 1); };
  if (err) return done(err); wait();
});

class GPUError { constructor(m) { hidden(this, "__rc_msg", String(m)); } get message() { return this.__rc_msg; } }
class GPUValidationError extends GPUError {}
class GPUOutOfMemoryError extends GPUError {}
class GPUInternalError extends GPUError {}
const ERRORS = { v: GPUValidationError, m: GPUOutOfMemoryError, i: GPUInternalError };
class GPUPipelineError extends DOMException { constructor(m = "", o = {}) { super(m, "GPUPipelineError"); hidden(this, "__rc_why", o.reason); } get reason() { return this.__rc_why; } }
class GPUUncapturedErrorEvent extends Event { constructor(t, o = {}) { super(t, o); hidden(this, "__rc_err", o.error); } get error() { return this.__rc_err; } }
class GPUDeviceLostInfo { constructor(k, r, m) { if (k !== KEY) illegal(); hidden(this, "__rc_g", { r, m }); } get reason() { return this.__rc_g.r; } get message() { return this.__rc_g.m; } }

// What a call of the native side came to.
const settle = (d, err) => {
  if (!err) return;
  const kind = err[0], text = err.slice(2);
  if (kind === "t") throw new TypeError(text);
  if (kind === "r") throw new RangeError(text);
  if (kind === "o") throw new DOMException(text, "OperationError");
  if (kind === "l") return lose(d, "unknown", text);
  if (d.lost) return;
  const E = ERRORS[kind] || GPUInternalError, name = { v: "validation", m: "out-of-memory" }[kind] || "internal";
  for (let i = d.scopes.length - 1; i >= 0; i--) if (d.scopes[i].filter === name) { d.scopes[i].error ||= new E(text); return; }
  setTimeout(() => {
    const e = new GPUUncapturedErrorEvent("uncapturederror", { error: new E(text), cancelable: true });
    if (d.owner.dispatchEvent(e) && d.told < 20) { d.told++; warn(`WebGPU: ${text}`); }
  }, 0);
};
const lose = (d, reason, text) => { if (d.lost) return; d.lost = true; H.gpuDestroyDevice(d.id); d.end(new GPUDeviceLostInfo(KEY, reason, text)); };
const make = (d, C, kind, desc, extra, sink) => {
  const id = NEXT++; const err = d.lost ? "" : H.gpuMake(d.id, id, kind, json(desc));
  if (sink) sink.err = err; else settle(d, err);
  return new C(KEY, { id, d, ...extra }, desc && desc.label);
};

class GPUSupportedLimits { constructor(k, v) { if (k !== KEY) illegal(); hidden(this, "__rc_g", v); } }
const LIMITS = ("maxTextureDimension1D maxTextureDimension2D maxTextureDimension3D maxTextureArrayLayers maxBindGroups maxBindGroupsPlusVertexBuffers maxBindingsPerBindGroup maxDynamicUniformBuffersPerPipelineLayout "
  + "maxDynamicStorageBuffersPerPipelineLayout maxSampledTexturesPerShaderStage maxSamplersPerShaderStage maxStorageBuffersPerShaderStage maxStorageBuffersInVertexStage maxStorageBuffersInFragmentStage "
  + "maxStorageTexturesPerShaderStage maxStorageTexturesInVertexStage maxStorageTexturesInFragmentStage maxUniformBuffersPerShaderStage maxUniformBufferBindingSize maxStorageBufferBindingSize "
  + "minUniformBufferOffsetAlignment minStorageBufferOffsetAlignment maxVertexBuffers maxBufferSize maxVertexAttributes maxVertexBufferArrayStride maxInterStageShaderVariables maxColorAttachments "
  + "maxColorAttachmentBytesPerSample maxComputeWorkgroupStorageSize maxComputeInvocationsPerWorkgroup maxComputeWorkgroupSizeX maxComputeWorkgroupSizeY maxComputeWorkgroupSizeZ maxComputeWorkgroupsPerDimension").split(" ");
for (const k of LIMITS) Object.defineProperty(GPUSupportedLimits.prototype, k, { get() { return st(this)[k]; }, enumerable: true, configurable: true });
class GPUSupportedFeatures {
  constructor(k, v) { if (k !== KEY) illegal(); hidden(this, "__rc_g", new Set(v)); }
  get size() { return st(this).size; } has(v) { return st(this).has(String(v)); } keys() { return st(this).values(); } values() { return st(this).values(); } entries() { return st(this).entries(); }
  forEach(f, t) { st(this).forEach(v => f.call(t, v, v, this)); } [Symbol.iterator]() { return st(this).values(); }
}
class WGSLLanguageFeatures extends GPUSupportedFeatures {}
class GPUAdapterInfo { constructor(k) { if (k !== KEY) illegal(); hidden(this, "__rc_g", {}); }
  // Not what the graphics card is: that would tell computers apart.
  get vendor() { return ""; } get architecture() { return ""; } get device() { return ""; } get description() { return ""; } get subgroupMinSize() { return 4; } get subgroupMaxSize() { return 128; } get isFallbackAdapter() { return false; } }

class GPU {
  constructor(k) { if (k !== KEY) illegal(); hidden(this, "__rc_g", { words: new WGSLLanguageFeatures(KEY, []) }); }
  async requestAdapter(o = {}) {
    st(this); if (o && o.featureLevel !== undefined && !["core", "compatibility"].includes(o.featureLevel)) return null;
    if (!await permit("webgpu")) return null;
    const r = H.gpuAdapter(!!o && o.powerPreference === "low-power"); if (!r) return null;
    const { limits, features } = JSON.parse(r);
    return new GPUAdapter(KEY, { limits: new GPUSupportedLimits(KEY, limits), features: new GPUSupportedFeatures(KEY, features), info: new GPUAdapterInfo(KEY), used: false });
  }
  getPreferredCanvasFormat() { st(this); return "bgra8unorm"; }
  get wgslLanguageFeatures() { return st(this).words; }
}
class GPUAdapter {
  constructor(k, s) { if (k !== KEY) illegal(); hidden(this, "__rc_g", s); }
  get features() { return st(this).features; } get limits() { return st(this).limits; } get info() { return st(this).info; } get isFallbackAdapter() { st(this); return false; }
  async requestDevice(o = {}) {
    const s = st(this); o = o || {}; if (s.used) throw new DOMException("The adapter has been used.", "InvalidStateError");
    const want = plain(o.requiredLimits) || {};
    for (const k in want) { if (!LIMITS.includes(k)) throw new DOMException(`The limit "${k}" is not known.`, "OperationError"); if (k.startsWith("min") ? want[k] < s.limits[k] : want[k] > s.limits[k]) throw new DOMException(`The limit "${k}" is more than the adapter supports.`, "OperationError"); }
    const id = NEXT++, r = H.gpuDevice(id, json({ requiredFeatures: o.requiredFeatures ? Array.from(o.requiredFeatures) : [], requiredLimits: want }));
    if (r[0] !== "{") settle(null, r);
    s.used = true;
    const d = { id, lost: false, scopes: [], told: 0, limits: new GPUSupportedLimits(KEY, JSON.parse(r)), features: new GPUSupportedFeatures(KEY, o.requiredFeatures || []), info: s.info, on: null };
    d.gone = new Promise(f => { d.end = f; });
    d.owner = new GPUDevice(KEY, d, o.label); d.queue = new GPUQueue(KEY, { d }, o.defaultQueue && o.defaultQueue.label);
    return d.owner;
  }
}
class GPUDevice extends EventTarget {
  constructor(k, s, label) { if (k !== KEY) illegal(); super(); hidden(this, "__rc_g", s); s.label = String(label ?? ""); }
  get label() { return st(this).label; } set label(v) { st(this).label = String(v); }
  get features() { return st(this).features; } get limits() { return st(this).limits; } get adapterInfo() { return st(this).info; } get queue() { return st(this).queue; } get lost() { return st(this).gone; }
  get onuncapturederror() { return st(this).on; }
  set onuncapturederror(f) { st(this).on = typeof f === "function" ? f : null; }
  destroy() { lose(st(this), "destroyed", "The device was destroyed."); }
  createBuffer(o) {
    const d = st(this), size = +o.size, mapped = !!o.mappedAtCreation;
    const b = make(d, GPUBuffer, "buffer", o, { size, usage: o.usage >>> 0, state: mapped ? "mapped" : "unmapped", views: [], from: 0, end: size, write: mapped });
    return b;
  }
  createTexture(o) {
    const z = o.size, at = (i, k) => (Symbol.iterator in Object(z) ? Array.from(z)[i] : z[k]) ?? 1;
    return make(st(this), GPUTexture, "texture", o, { w: at(0, "width"), h: at(1, "height"), n: at(2, "depthOrArrayLayers"), mips: o.mipLevelCount ?? 1, samples: o.sampleCount ?? 1, dim: o.dimension ?? "2d", format: o.format, usage: o.usage >>> 0 });
  }
  createSampler(o = {}) { return make(st(this), GPUSampler, "sampler", o || {}); }
  createBindGroupLayout(o) { return make(st(this), GPUBindGroupLayout, "groupLayout", o); }
  createPipelineLayout(o) { return make(st(this), GPUPipelineLayout, "layout", o); }
  createBindGroup(o) { return make(st(this), GPUBindGroup, "group", o); }
  createShaderModule(o) {
    const d = st(this), sink = {}, m = make(d, GPUShaderModule, "shader", { label: o.label, code: String(o.code) }, {}, sink);
    m.__rc_g.err = sink.err; settle(d, sink.err); return m;
  }
  createRenderPipeline(o) { return make(st(this), GPURenderPipeline, "render", o); }
  createComputePipeline(o) { return make(st(this), GPUComputePipeline, "compute", o); }
  createRenderPipelineAsync(o) { return later(st(this), GPURenderPipeline, "render", o); }
  createComputePipelineAsync(o) { return later(st(this), GPUComputePipeline, "compute", o); }
  createQuerySet(o) { return make(st(this), GPUQuerySet, "queries", o, { type: o.type, count: o.count }); }
  createCommandEncoder(o = {}) { return new GPUCommandEncoder(KEY, { d: st(this), c: [], j: [], refs: [], open: true, pass: false }, o && o.label); }
  createRenderBundleEncoder(o) { return new GPURenderBundleEncoder(KEY, { d: st(this), c: [], refs: [], desc: o, open: true }, o.label); }
  importExternalTexture() { throw new DOMException("Video textures are not supported yet.", "NotSupportedError"); }
  pushErrorScope(filter) { if (!["validation", "out-of-memory", "internal"].includes(filter)) throw new TypeError(`"${filter}" is not a valid GPUErrorFilter`); st(this).scopes.push({ filter, error: null }); }
  async popErrorScope() { const d = st(this), s = d.scopes.pop(); if (d.lost) return null; if (!s) throw new DOMException("There is no error scope.", "OperationError"); return s.error; }
}
const later = async (d, C, kind, o) => { const sink = {}, p = make(d, C, kind, o, {}, sink), e = sink.err; if (e) { if (e[0] === "t") settle(d, e); throw new GPUPipelineError(e.slice(2), { reason: e[0] === "v" ? "validation" : "internal" }); } return p; };

const bytesOf = (d, off = 0, len) => {
  if (d instanceof ArrayBuffer || (typeof SharedArrayBuffer === "function" && d instanceof SharedArrayBuffer)) return new Uint8Array(d, off, len ?? d.byteLength - off);
  if (!ArrayBuffer.isView(d)) throw new TypeError("argument is not a buffer or a view of one");
  const u = d.BYTES_PER_ELEMENT || 1; return new Uint8Array(d.buffer, d.byteOffset + off * u, len === undefined ? d.byteLength - off * u : len * u);
};
class GPUQueue extends Base {
  submit(l) { const { d } = st(this); l = Array.from(l, c => st(c)); for (const c of l) { if (c.sent) return settle(d, "v:a command buffer was submitted twice"); c.sent = true; } if (!d.lost) settle(d, H.gpuSubmit(d.id, l.map(c => c.id))); }
  async onSubmittedWorkDone() { const { d } = st(this); if (!d.lost) await until(d.id, n => H.gpuWhenDone(d.id, n)); }
  writeBuffer(b, at, data, off = 0, size) {
    const { d } = st(this), v = bytesOf(data, off, size); if (d.lost) return; if (v.byteLength % 4) throw new DOMException("The size must be a multiple of 4 bytes.", "OperationError");
    settle(d, H.gpuWriteBuffer(d.id, st(b).id, +at || 0, v));
  }
  writeTexture(to, data, layout, size) { const { d } = st(this); if (!d.lost) settle(d, H.gpuWriteTexture(d.id, json([to, layout, size]), bytesOf(data))); }
  copyExternalImageToTexture(from, to, size) {
    const { d } = st(this); if (d.lost) return; const src = from.source, text = json([to, size, from.origin ?? null, !!from.flipY]);
    if (src instanceof G.ImageData) return settle(d, H.gpuWriteImage(d.id, text, new Uint8Array(src.data.buffer, src.data.byteOffset, src.data.byteLength), src.width, src.height));
    const f = cvSource(src); if (!f) throw new DOMException("The image has no picture yet.", "InvalidStateError");
    const r = H.gpuCopyImage(d.id, text, f[0], f[1], f[2], f[3]);
    if (r === "s:") throw new DOMException("The image is from another site and may not be read.", "SecurityError"); settle(d, r);
  }
}
class GPUBuffer extends Numbered {
  get size() { return st(this).size; } get usage() { return st(this).usage; } get mapState() { return st(this).state; }
  async mapAsync(mode, off = 0, size) {
    const s = st(this), { d } = s; size = size === undefined ? s.size - off : size;
    if (s.state !== "unmapped") { settle(d, "v:the buffer is mapped already"); throw new DOMException("The buffer is mapped already.", "OperationError"); }
    s.state = "pending"; const turn = s.turn = {};
    const err = d.lost ? "v:the device is lost" : await until(d.id, n => H.gpuMap(d.id, s.id, (mode & 2) !== 0, off, size, n));
    if (s.turn !== turn) throw new DOMException("The buffer was unmapped.", "AbortError");
    if (err) { s.state = "unmapped"; settle(d, err); throw new DOMException(err.slice(2), "OperationError"); }
    Object.assign(s, { state: "mapped", from: off, end: off + size, write: (mode & 2) !== 0, views: [] });
  }
  getMappedRange(off = 0, size) {
    const s = st(this), fail = t => { throw new DOMException(t, "OperationError"); }; size = size === undefined ? Math.max(0, s.size - off) : size;
    if (s.state !== "mapped") fail("The buffer is not mapped."); if (off % 8 || size % 4 || off < s.from || off + size > s.end) fail("The range is not valid.");
    if (s.views.some(v => off < v.off + v.b.byteLength && v.off < off + size)) fail("The range overlaps another.");
    const b = new ArrayBuffer(size); if (size && !s.d.lost) H.gpuRead(s.id, off, new Uint8Array(b)); s.views.push({ off, b }); return b;
  }
  unmap() {
    const s = st(this); if (s.state === "unmapped") return; const was = s.state; s.state = "unmapped"; s.turn = null;
    for (const v of s.views.splice(0)) { if (s.write && was === "mapped" && !s.d.lost && v.b.byteLength) H.gpuWrite(s.id, v.off, new Uint8Array(v.b)); try { v.b.transfer(0); } catch {} }
    if (!s.d.lost) settle(s.d, H.gpuUnmap(s.d.id, s.id));
  }
  destroy() { const s = st(this); if (s.state !== "unmapped") this.unmap(); H.gpuDestroy(s.id); }
}
class GPUTexture extends Numbered {
  createView(o = {}) { const s = st(this); return make(s.d, GPUTextureView, "view", { ...plain(o || {}), texture: this }, { keep: this }); }
  destroy() { H.gpuDestroy(st(this).id); }
  get width() { return st(this).w; } get height() { return st(this).h; } get depthOrArrayLayers() { return st(this).n; } get mipLevelCount() { return st(this).mips; } get sampleCount() { return st(this).samples; }
  get dimension() { return st(this).dim; } get format() { return st(this).format; } get usage() { return st(this).usage; } get textureBindingViewDimension() { return undefined; }
}
class GPUTextureView extends Numbered {}
class GPUSampler extends Numbered {}
class GPUBindGroupLayout extends Numbered {}
class GPUBindGroup extends Numbered {}
class GPUPipelineLayout extends Numbered {}
class GPUCompilationMessage { constructor(k, s) { if (k !== KEY) illegal(); hidden(this, "__rc_g", s); } }
["message", "type", "lineNum", "linePos", "offset", "length"].forEach(k => Object.defineProperty(GPUCompilationMessage.prototype, k, { get() { return st(this)[k]; }, enumerable: true, configurable: true }));
class GPUCompilationInfo { constructor(k, s) { if (k !== KEY) illegal(); hidden(this, "__rc_g", s); } get messages() { return st(this); } }
class GPUShaderModule extends Numbered {
  async getCompilationInfo() {
    const e = st(this).err, at = e && /:(\d+):(\d+)\s/.exec(e);
    return new GPUCompilationInfo(KEY, e ? [new GPUCompilationMessage(KEY, { message: e.slice(2), type: "error", lineNum: at ? +at[1] : 0, linePos: at ? +at[2] : 0, offset: 0, length: 0 })] : []);
  }
}
const auto = (p, index) => { const s = st(p); return make(s.d, GPUBindGroupLayout, "autoLayout", { pipeline: p, index }); };
class GPURenderPipeline extends Numbered { getBindGroupLayout(i) { return auto(this, i); } }
class GPUComputePipeline extends Numbered { getBindGroupLayout(i) { return auto(this, i); } }
class GPUQuerySet extends Numbered { get type() { return st(this).type; } get count() { return st(this).count; } destroy() { H.gpuDestroy(st(this).id); } }
class GPUCommandBuffer extends Numbered {}
class GPURenderBundle extends Numbered {}

// --- commands -----------------------------------------------------------------
// `held` stays alive until the encoder is finished: the page may forget it.
const rec = (o, held) => { const s = st(o); if (!s.open) s.late = true; if (held) s.refs.push(held); return s.c; };
const bind = {
  setBindGroup(i, g, off, from, n) { const c = rec(this, g); if (from !== undefined) off = off.subarray(from, from + n); c.push(11, i, g ? st(g).id : -1, off ? off.length : 0); if (off) for (const x of off) c.push(x); },
  setPipeline(p) { rec(this, p).push(10, st(p).id); },
  pushDebugGroup() { rec(this); }, popDebugGroup() { rec(this); }, insertDebugMarker() { rec(this); },
};
const draws = {
  setVertexBuffer(i, b, off = 0, size = -1) { rec(this, b).push(12, i, b ? st(b).id : -1, off, size); },
  setIndexBuffer(b, format, off = 0, size = -1) { if (format !== "uint16" && format !== "uint32") throw new TypeError(`"${format}" is not a valid GPUIndexFormat`); rec(this, b).push(13, st(b).id, format === "uint32" ? 1 : 0, off, size); },
  draw(n, i = 1, v0 = 0, i0 = 0) { rec(this).push(14, n, i, v0, i0); },
  drawIndexed(n, i = 1, first = 0, base = 0, i0 = 0) { rec(this).push(15, n, i, first, base, i0); },
  drawIndirect(b, at) { rec(this, b).push(16, st(b).id, at); }, drawIndexedIndirect(b, at) { rec(this, b).push(17, st(b).id, at); },
};
const mix = (C, ...sets) => { for (const s of sets) for (const k of Object.keys(s)) Object.defineProperty(C.prototype, k, { value: s[k], writable: true, enumerable: true, configurable: true }); };
// Passes write into their encoder's list.
const endPass = p => { const s = st(p); if (!s.open) return settle(s.d, "v:the pass has ended already"); s.c.push(2); s.open = false; s.e.pass = false; if (s.late) s.e.late = true; };
class GPURenderPassEncoder extends Base {
  setViewport(x, y, w, h, a, b) { rec(this).push(18, x, y, w, h, a, b); } setScissorRect(x, y, w, h) { rec(this).push(19, x, y, w, h); }
  setBlendConstant(k) { rec(this).push(20, ...(Symbol.iterator in Object(k) ? k : [k.r, k.g, k.b, k.a])); } setStencilReference(r) { rec(this).push(21, r >>> 0); }
  executeBundles(l) { l = Array.from(l); st(this).refs.push(...l); l = l.map(b => st(b).id); rec(this).push(22, l.length, ...l); }
  beginOcclusionQuery(i) { rec(this).push(23, i); } endOcclusionQuery() { rec(this).push(24); } end() { endPass(this); }
}
mix(GPURenderPassEncoder, bind, draws);
class GPUComputePassEncoder extends Base {
  dispatchWorkgroups(x, y = 1, z = 1) { rec(this).push(30, x, y, z); } dispatchWorkgroupsIndirect(b, at) { rec(this, b).push(31, st(b).id, at); } end() { endPass(this); }
}
mix(GPUComputePassEncoder, bind);
class GPURenderBundleEncoder extends Base {
  finish(o = {}) { const s = st(this), id = NEXT++; s.open = false; settle(s.d, s.late ? "v:the encoder was finished already" : s.d.lost ? "" : H.gpuBundle(s.d.id, id, new Float64Array(s.c), json(s.desc))); s.refs = []; return new GPURenderBundle(KEY, { id, d: s.d }, o && o.label); }
}
mix(GPURenderBundleEncoder, bind, draws);
const put = (e, code, a, b, size) => { const s = st(e); rec(e, [a, b]).push(code, s.j.push(plain([a, b, size])) - 1); };
const begin = (e, C, o) => { const s = st(e); if (!s.open || s.pass) s.late = true; s.pass = true; return new C(KEY, { d: s.d, c: s.c, refs: s.refs, e: s, open: true }, o && o.label); };
class GPUCommandEncoder extends Base {
  beginRenderPass(o) { const s = st(this), p = begin(this, GPURenderPassEncoder, o); s.refs.push(...Array.from(o.colorAttachments, a => a && [a.view, a.resolveTarget]), o.depthStencilAttachment && o.depthStencilAttachment.view); s.c.push(1, s.j.push(plain(o)) - 1); return p; }
  beginComputePass(o) { const s = st(this), p = begin(this, GPUComputePassEncoder, o); s.c.push(3); return p; }
  copyBufferToBuffer(a, a0, b, b0, n) { if (a0 instanceof GPUBuffer) [a0, b, b0, n] = [0, a0, 0, b]; rec(this, [a, b]).push(40, st(a).id, a0, st(b).id, b0, n ?? -1); }
  copyBufferToTexture(a, b, size) { put(this, 41, a, b, size); } copyTextureToBuffer(a, b, size) { put(this, 42, a, b, size); } copyTextureToTexture(a, b, size) { put(this, 43, a, b, size); }
  clearBuffer(b, off = 0, size = -1) { rec(this, b).push(44, st(b).id, off, size); }
  resolveQuerySet(q, first, n, b, off) { rec(this, [q, b]).push(45, st(q).id, first, n, st(b).id, off); }
  pushDebugGroup() { rec(this); } popDebugGroup() { rec(this); } insertDebugMarker() { rec(this); }
  finish(o = {}) {
    const s = st(this), id = NEXT++; if (!s.open || s.pass) s.late = true; s.open = false;
    settle(s.d, s.late ? "v:the encoder or a pass of it was used after its end" : s.d.lost ? "" : H.gpuRecord(s.d.id, id, new Float64Array(s.c), JSON.stringify(s.j))); s.refs = [];
    return new GPUCommandBuffer(KEY, { id, d: s.d }, o && o.label);
  }
}

class GPUCanvasContext {
  constructor(k, s) { if (k !== KEY) illegal(); hidden(this, "__rc_g", s); }
  get canvas() { return st(this).canvas; }
  configure(o) {
    const s = st(this), d = st(o.device); if (d.lost) return; const { device, ...rest } = o;
    settle(d, H.gpuConfigure(s.id, d.id, json(rest))); s.d = d; s.tex = null; s.conf = { format: o.format, usage: o.usage ?? 16, viewFormats: Array.from(o.viewFormats || []), colorSpace: o.colorSpace ?? "srgb", toneMapping: { mode: "standard" }, alphaMode: o.alphaMode ?? "opaque" };
  }
  unconfigure() { const s = st(this); s.d = s.conf = s.tex = null; H.gpuUnconfigure(s.id); }
  getConfiguration() { const s = st(this); return s.conf ? { device: s.d.owner, ...s.conf } : null; }
  getCurrentTexture() {
    const s = st(this); if (!s.d) throw new DOMException("The canvas is not configured.", "InvalidStateError");
    const w = s.canvas.width, h = s.canvas.height, want = NEXT++, id = s.d.lost ? want : H.gpuCurrent(s.id, want, w, h);
    if (s.tex && s.tex.__rc_g.id === id) return s.tex;
    return s.tex = new GPUTexture(KEY, { id: id || want, d: s.d, w, h, n: 1, mips: 1, samples: 1, dim: "2d", format: s.conf.format, usage: s.conf.usage }, "");
  }
}
const consts = (name, o) => { const c = {}; for (const [k, v] of Object.entries(o)) Object.defineProperty(c, k, { value: v, enumerable: true }); Object.defineProperty(c, Symbol.toStringTag, { value: name, configurable: true }); return c; };
const classes = { GPU, GPUAdapter, GPUAdapterInfo, GPUBindGroup, GPUBindGroupLayout, GPUBuffer, GPUCanvasContext, GPUCommandBuffer, GPUCommandEncoder, GPUCompilationInfo, GPUCompilationMessage, GPUComputePassEncoder, GPUComputePipeline,
  GPUDevice, GPUDeviceLostInfo, GPUError, GPUInternalError, GPUOutOfMemoryError, GPUPipelineError, GPUPipelineLayout, GPUQuerySet, GPUQueue, GPURenderBundle, GPURenderBundleEncoder, GPURenderPassEncoder, GPURenderPipeline,
  GPUSampler, GPUShaderModule, GPUSupportedFeatures, GPUSupportedLimits, GPUTexture, GPUTextureView, GPUUncapturedErrorEvent, GPUValidationError, WGSLLanguageFeatures };
for (const [n, C] of Object.entries(classes)) {
  if (C !== GPUPipelineError) Object.defineProperty(C.prototype, Symbol.toStringTag, { value: n, configurable: true });
  for (const k of Object.getOwnPropertyNames(C.prototype)) if (k !== "constructor") { const p = Object.getOwnPropertyDescriptor(C.prototype, k); p.enumerable = true; Object.defineProperty(C.prototype, k, p); }
}
return {
  classes, gpu: new GPU(KEY), context: (canvas, id) => new GPUCanvasContext(KEY, { canvas, id, d: null, conf: null, tex: null }),
  consts: {
    GPUBufferUsage: consts("GPUBufferUsage", { MAP_READ: 1, MAP_WRITE: 2, COPY_SRC: 4, COPY_DST: 8, INDEX: 16, VERTEX: 32, UNIFORM: 64, STORAGE: 128, INDIRECT: 256, QUERY_RESOLVE: 512 }),
    GPUTextureUsage: consts("GPUTextureUsage", { COPY_SRC: 1, COPY_DST: 2, TEXTURE_BINDING: 4, STORAGE_BINDING: 8, RENDER_ATTACHMENT: 16 }),
    GPUMapMode: consts("GPUMapMode", { READ: 1, WRITE: 2 }), GPUShaderStage: consts("GPUShaderStage", { VERTEX: 1, FRAGMENT: 2, COMPUTE: 4 }), GPUColorWrite: consts("GPUColorWrite", { RED: 1, GREEN: 2, BLUE: 4, ALPHA: 8, ALL: 15 }),
  },
};
