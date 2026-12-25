// SPDX-License-Identifier: AGPL-3.0-or-later
// WebXR for "inline" sessions: a scene in the page, seen from a fixed place.
// Headsets ("immersive" sessions) are not supported, and pages are told so.
// Evaluated the first time a page touches it.
"use strict";
const { G, hidden, illegal, DOMException, Event, EventTarget, DOMPointReadOnly, permit, permissionState } = P;
const KEY = {}, st = o => { const s = o && o.__rc_x; if (!s) throw new TypeError("Illegal invocation"); return s; };
const guard = (o, k, s) => { if (k !== KEY) illegal(); hidden(o, "__rc_x", s); };
const fail = (t, n) => { throw new DOMException(t, n); };

// Column-major 4x4 matrices of rigid transforms.
const mul = (a, b) => { const o = new Float32Array(16); for (let c = 0; c < 4; c++) for (let r = 0; r < 4; r++) { let v = 0; for (let k = 0; k < 4; k++) v += a[k * 4 + r] * b[c * 4 + k]; o[c * 4 + r] = v; } return o; };
const matrix = (p, { x, y, z, w }) => new Float32Array([1 - 2 * (y * y + z * z), 2 * (x * y + z * w), 2 * (x * z - y * w), 0, 2 * (x * y - z * w), 1 - 2 * (x * x + z * z), 2 * (y * z + x * w), 0,
  2 * (x * z + y * w), 2 * (y * z - x * w), 1 - 2 * (x * x + y * y), 0, p.x, p.y, p.z, 1]);
const invert = m => { const o = new Float32Array(16); for (let c = 0; c < 3; c++) for (let r = 0; r < 3; r++) o[c * 4 + r] = m[r * 4 + c]; for (let r = 0; r < 3; r++) o[12 + r] = -(m[r * 4] * m[12] + m[r * 4 + 1] * m[13] + m[r * 4 + 2] * m[14]); o[15] = 1; return o; };
const rotation = m => {
  const t = m[0] + m[5] + m[10]; let x, y, z, w;
  if (t > 0) { const s = 2 * Math.sqrt(t + 1); w = s / 4; x = (m[6] - m[9]) / s; y = (m[8] - m[2]) / s; z = (m[1] - m[4]) / s; }
  else if (m[0] > m[5] && m[0] > m[10]) { const s = 2 * Math.sqrt(1 + m[0] - m[5] - m[10]); w = (m[6] - m[9]) / s; x = s / 4; y = (m[4] + m[1]) / s; z = (m[8] + m[2]) / s; }
  else if (m[5] > m[10]) { const s = 2 * Math.sqrt(1 + m[5] - m[0] - m[10]); w = (m[8] - m[2]) / s; x = (m[4] + m[1]) / s; y = s / 4; z = (m[9] + m[6]) / s; }
  else { const s = 2 * Math.sqrt(1 + m[10] - m[0] - m[5]); w = (m[1] - m[4]) / s; x = (m[8] + m[2]) / s; y = (m[9] + m[6]) / s; z = s / 4; }
  return { x, y, z, w };
};
class XRRigidTransform {
  constructor(p = {}, o = {}) {
    if (p.w !== undefined && +p.w !== 1) throw new TypeError("the position's w must be 1");
    const q = { x: +(o.x ?? 0), y: +(o.y ?? 0), z: +(o.z ?? 0), w: +(o.w ?? 1) }, n = Math.hypot(q.x, q.y, q.z, q.w); if (!(n > 0)) fail("The orientation has no direction.", "InvalidStateError");
    for (const k in q) q[k] /= n; const at = { x: +(p.x ?? 0), y: +(p.y ?? 0), z: +(p.z ?? 0) };
    hidden(this, "__rc_x", { p: new DOMPointReadOnly(at.x, at.y, at.z, 1), q: new DOMPointReadOnly(q.x, q.y, q.z, q.w), m: matrix(at, q), inv: null });
  }
  get position() { return st(this).p; } get orientation() { return st(this).q; } get matrix() { return st(this).m; }
  get inverse() { const s = st(this); if (!s.inv) { s.inv = fromMatrix(invert(s.m)); st(s.inv).inv = this; } return s.inv; }
}
const fromMatrix = m => new XRRigidTransform({ x: m[12], y: m[13], z: m[14] }, rotation(m));

class XRSpace extends EventTarget { constructor(k, s) { if (k !== KEY) illegal(); super(); hidden(this, "__rc_x", s); } }
class XRReferenceSpace extends XRSpace {
  getOffsetReferenceSpace(t) { const s = st(this); return new XRReferenceSpace(KEY, { session: s.session, base: mul(s.base, st(t).m) }); }
  get onreset() { return null; } set onreset(f) {}
}
class XRViewport { constructor(k, s) { guard(this, k, s); } get x() { return st(this)[0]; } get y() { return st(this)[1]; } get width() { return st(this)[2]; } get height() { return st(this)[3]; } }
class XRView { constructor(k, s) { guard(this, k, s); } get eye() { return "none"; } get projectionMatrix() { return st(this).projection; } get transform() { return st(this).transform; } get recommendedViewportScale() { return null; } requestViewportScale() {} }
class XRPose { constructor(k, s) { guard(this, k, s); } get transform() { return st(this).transform; } get emulatedPosition() { return true; } get linearVelocity() { return null; } get angularVelocity() { return null; } }
class XRViewerPose extends XRPose { get views() { return st(this).views; } }
class XRWebGLLayer extends EventTarget {
  constructor(session, gl, o = {}) {
    super(); const s = st(session); if (s.ended) fail("The session has ended.", "InvalidStateError"); if (gl.isContextLost()) fail("The WebGL context is lost.", "InvalidStateError");
    hidden(this, "__rc_x", { gl, session, o });
  }
  static getNativeFramebufferScaleFactor(session) { st(session); return 1; }
  // Inline sessions draw to the canvas itself.
  get framebuffer() { st(this); return null; } get framebufferWidth() { return st(this).gl.drawingBufferWidth; } get framebufferHeight() { return st(this).gl.drawingBufferHeight; }
  get antialias() { return !!st(this).gl.getContextAttributes()?.antialias; } get ignoreDepthValues() { return true; } get fixedFoveation() { return null; } set fixedFoveation(v) {}
  getViewport(v) { st(v); return new XRViewport(KEY, [0, 0, this.framebufferWidth, this.framebufferHeight]); }
}
class XRRenderState { constructor(k, s) { guard(this, k, s); } }
for (const k of ["depthNear", "depthFar", "inlineVerticalFieldOfView", "baseLayer"]) Object.defineProperty(XRRenderState.prototype, k, { get() { return st(this)[k]; }, enumerable: true, configurable: true });
Object.defineProperty(XRRenderState.prototype, "layers", { get() { return []; }, enumerable: true, configurable: true });
class XRFrame {
  constructor(k, s) { guard(this, k, s); }
  get session() { return st(this).session; } get predictedDisplayTime() { return st(this).time; }
  getViewerPose(space) {
    const s = st(this), o = st(space); if (!s.active) fail("The frame is over.", "InvalidStateError"); if (o.session !== s.session) fail("The space is of another session.", "InvalidStateError");
    const r = st(st(s.session).state), gl = r.baseLayer && st(r.baseLayer).gl; if (!gl) return null;
    const f = 1 / Math.tan(r.inlineVerticalFieldOfView / 2), a = gl.drawingBufferWidth / Math.max(1, gl.drawingBufferHeight), n = r.depthNear, d = r.depthFar;
    const projection = new Float32Array([f / a, 0, 0, 0, 0, f, 0, 0, 0, 0, d === Infinity ? -1 : (d + n) / (n - d), -1, 0, 0, d === Infinity ? -2 * n : 2 * d * n / (n - d), 0]);
    const transform = fromMatrix(invert(o.base));
    return new XRViewerPose(KEY, { transform, views: Object.freeze([new XRView(KEY, { projection, transform })]) });
  }
  getPose(space, base) { const s = st(this), a = st(space), b = st(base); if (!s.active) fail("The frame is over.", "InvalidStateError"); return new XRPose(KEY, { transform: fromMatrix(mul(invert(b.base), a.base)) }); }
}
class XRInputSourceArray { constructor(k) { guard(this, k, []); } get length() { return 0; } [Symbol.iterator]() { return [][Symbol.iterator](); } entries() { return [].entries(); } keys() { return [].keys(); } values() { return [].values(); } forEach() {} }
class XRSessionEvent extends Event { constructor(t, o) { super(t, o); hidden(this, "__rc_x", o.session); } get session() { return this.__rc_x; } }
class XRSession extends EventTarget {
  constructor(k, s) { if (k !== KEY) illegal(); super(); hidden(this, "__rc_x", s); s.inputs = new XRInputSourceArray(KEY); }
  get renderState() { return st(this).state; } get inputSources() { return st(this).inputs; } get visibilityState() { return G.document.hidden ? "hidden" : "visible"; } get environmentBlendMode() { return "opaque"; }
  get interactionMode() { return "screen-space"; } get enabledFeatures() { return ["viewer"].concat(st(this).features); } get frameRate() { return undefined; } get supportedFrameRates() { return undefined; } get isSystemKeyboardSupported() { return false; }
  updateRenderState(o = {}) {
    const s = st(this); if (s.ended) fail("The session has ended.", "InvalidStateError"); if (o.baseLayer && st(o.baseLayer).session !== this) fail("The layer is of another session.", "InvalidStateError");
    if (o.layers) fail("Layers are not supported.", "NotSupportedError"); const n = { ...st(s.state) };
    for (const k in n) if (o[k] !== undefined) n[k] = k === "baseLayer" ? o[k] : k === "inlineVerticalFieldOfView" ? Math.min(Math.PI * .99, Math.max(.01, +o[k])) : +o[k];
    s.state = new XRRenderState(KEY, n);
  }
  async requestReferenceSpace(type) {
    const s = st(this); if (!["viewer", "local", "local-floor", "bounded-floor", "unbounded"].includes(type)) throw new TypeError(`"${type}" is not a valid XRReferenceSpaceType`);
    if (s.ended) fail("The session has ended.", "InvalidStateError"); if (type !== "viewer" && !s.features.includes(type)) fail(`The space "${type}" is not supported here.`, "NotSupportedError");
    // The floor is taken to be 1.6 m below the eyes.
    const base = new Float32Array([1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, 0, type === "local-floor" ? -1.6 : 0, 0, 1]); return new XRReferenceSpace(KEY, { session: this, base });
  }
  requestAnimationFrame(f) {
    const s = st(this), id = ++s.next; if (s.ended) return id;
    s.waiting.set(id, G.requestAnimationFrame(t => {
      s.waiting.delete(id); if (s.ended) return; const x = { session: this, time: t, active: true };
      try { f(t, new XRFrame(KEY, x)); } finally { x.active = false; }
    })); return id;
  }
  cancelAnimationFrame(id) { const s = st(this); if (s.waiting.has(id)) { G.cancelAnimationFrame(s.waiting.get(id)); s.waiting.delete(id); } }
  async end() { const s = st(this); if (s.ended) fail("The session has ended.", "InvalidStateError"); s.ended = true; for (const f of s.waiting.values()) G.cancelAnimationFrame(f); s.waiting.clear(); this.dispatchEvent(new XRSessionEvent("end", { session: this })); }
}
class XRSystem extends EventTarget {
  constructor(k) { if (k !== KEY) illegal(); super(); hidden(this, "__rc_x", {}); }
  async isSessionSupported(mode) { st(this); known(mode); return mode === "inline" && permissionState("xr-spatial-tracking") !== "denied"; }
  async requestSession(mode, o = {}) {
    st(this); known(mode); if (mode !== "inline") fail("Headsets are not supported yet.", "NotSupportedError");
    const usual = ["viewer", "local"], features = ["local"]; for (const f of o.requiredFeatures || []) { if (usual.includes(f)) continue; if (f === "local-floor") features.push(f); else fail(`The feature "${f}" is not supported here.`, "NotSupportedError"); }
    for (const f of o.optionalFeatures || []) if (f === "local-floor" && !features.includes(f)) features.push(f);
    if (!await permit("webxr")) fail("The user did not allow it.", "NotSupportedError");
    return new XRSession(KEY, { ended: false, next: 0, waiting: new Map(), features, state: new XRRenderState(KEY, { depthNear: .1, depthFar: 1000, inlineVerticalFieldOfView: Math.PI / 2, baseLayer: null }) });
  }
}
const known = m => { if (!["inline", "immersive-vr", "immersive-ar"].includes(m)) throw new TypeError(`"${m}" is not a valid XRSessionMode`); };
// `onend` and the like; dispatchEvent calls them.
const on = (C, names) => { for (const n of names) Object.defineProperty(C.prototype, "on" + n, { get() { return st(this)["on" + n] || null; }, set(f) { st(this)["on" + n] = typeof f === "function" ? f : null; }, enumerable: true, configurable: true }); };
on(XRSession, ["end", "inputsourceschange", "select", "selectstart", "selectend", "squeeze", "squeezestart", "squeezeend", "visibilitychange", "frameratechange"]); on(XRSystem, ["devicechange"]);
const classes = { XRFrame, XRInputSourceArray, XRPose, XRReferenceSpace, XRRenderState, XRRigidTransform, XRSession, XRSessionEvent, XRSpace, XRSystem, XRView, XRViewerPose, XRViewport, XRWebGLLayer };
for (const [n, C] of Object.entries(classes)) Object.defineProperty(C.prototype, Symbol.toStringTag, { value: n, configurable: true });
return { classes, xr: new XRSystem(KEY) };
