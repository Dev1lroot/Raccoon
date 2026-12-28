// SPDX-License-Identifier: AGPL-3.0-or-later
// Web Audio, loaded when a page first asks for one of its interfaces.
// Called with (H, P); the sound itself is made in audio/graph.rs, where
// nodes and parameters go by number. Returns the interfaces.
"use strict";
const { G, Event, EventTarget, DOMException, EVENTS, USER_ACTIVATION, MessageChannel, HTMLMediaElement, reportError, fetchText, compiler } = P;
const err = (name, m) => new DOMException(m, name);
const num = (v, what) => { v = Number(v); if (!Number.isFinite(v)) throw new TypeError(what + " is not a finite floating-point value."); return v; };
const later = f => setTimeout(() => { try { f(); } catch (e) { reportError(e); } }, 0);
const KEY = {};
// Private members: the engine leaves names that start with __rc_ out of every
// listing, so they are given without the prefix.
const hide = (o, m) => { for (const k of Object.keys(m)) Object.defineProperty(o, "__rc_" + k, { value: m[k], writable: true, configurable: true }); };
function handlers(C, names) {
  for (const n of names) Object.defineProperty(C.prototype, "on" + n, {
    get() { return (this.__rc_on && this.__rc_on[n]) || null; },
    set(f) {
      if (!this.__rc_on) hide(this, { on: {} });
      this.__rc_on[n] = typeof f === "function" ? f : null;
    },
    enumerable: true, configurable: true,
  });
}
function fire(target, type, proto, props) {
  const e = new Event(type);
  if (proto) Object.setPrototypeOf(e, proto.prototype);
  for (const k of Object.keys(props || {})) Object.defineProperty(e, k, { value: props[k], enumerable: true });
  try { target.dispatchEvent(e); } catch (x) { reportError(x); }
}
// Native nodes and sounds go when their object is collected.
const NODES = new FinalizationRegistry(([c, id]) => H.audioSet(c, id, "release", []));
const SOUNDS = new FinalizationRegistry(box => { if (box.id) H.audioForget(box.id); });
const CONTEXTS = new Map(), DECODING = new Map();

// ---------------------------------------------------------------------------
class AudioBuffer {
  constructor(o, id) {
    if (o === null || typeof o !== "object") throw new TypeError("AudioBuffer constructor: Argument 1 is not an object.");
    const n = o.numberOfChannels === undefined ? 1 : o.numberOfChannels >>> 0, length = o.length >>> 0, rate = num(o.sampleRate, "sampleRate");
    if (n < 1 || n > 32 || !length || rate < 8000 || rate > 192000) throw err("NotSupportedError", "AudioBuffer: unsupported number of channels, length or sample rate");
    // `box.id`: the samples as the native side has them.
    hide(this, { n: n, len: length, rate: rate, ch: [], box: { id: id || 0 } });
    SOUNDS.register(this, this.__rc_box);
  }
  get sampleRate() { return this.__rc_rate; }
  get length() { return this.__rc_len; }
  get duration() { return this.__rc_len / this.__rc_rate; }
  get numberOfChannels() { return this.__rc_n; }
  getChannelData(c) {
    c = c >>> 0;
    if (c >= this.__rc_n) throw err("IndexSizeError", "Channel " + c + " is out of range");
    const a = channel(this, c);
    // It may be written to: what the native side has is out of date.
    drop(this);
    return a;
  }
  copyFromChannel(to, c, start = 0) {
    if (!(to instanceof Float32Array)) throw new TypeError("copyFromChannel: Argument 1 is not a Float32Array");
    if (c >>> 0 >= this.__rc_n) throw err("IndexSizeError", "Channel " + c + " is out of range");
    if (start < this.__rc_len) to.set(channel(this, c >>> 0).subarray(start, start + to.length));
  }
  copyToChannel(from, c, start = 0) {
    if (!(from instanceof Float32Array)) throw new TypeError("copyToChannel: Argument 1 is not a Float32Array");
    if (c >>> 0 >= this.__rc_n) throw err("IndexSizeError", "Channel " + c + " is out of range");
    if (start < this.__rc_len) this.getChannelData(c).set(from.subarray(0, this.__rc_len - start), start);
  }
}
function channel(b, c) { return b.__rc_ch[c] || (b.__rc_ch[c] = b.__rc_box.id ? H.audioSamples(b.__rc_box.id, c) : new Float32Array(b.__rc_len)); }
function drop(b) {
  if (!b.__rc_box.id) return;
  for (let c = 0; c < b.__rc_n; c++) channel(b, c);
  H.audioForget(b.__rc_box.id);
  b.__rc_box.id = 0;
}
function native(b) {
  if (!b.__rc_box.id) b.__rc_box.id = H.audioSound(b.__rc_rate, Array.from({ length: b.__rc_n }, (_, c) => channel(b, c)));
  return b.__rc_box.id;
}

// ---------------------------------------------------------------------------
const BIG = 3.4028234663852886e38;
class AudioParam {
  constructor(key, ctx, node, i, d) {
    if (key !== KEY) throw new TypeError("Illegal constructor.");
    // `node` keeps the node alive while its parameter is in use.
    hide(this, { c: ctx, node: node, id: node ? node.__rc_id : 0, i: i, d: d, rate: d[3] ? "k-rate" : "a-rate" });
  }
  get value() { return H.audioParam(this.__rc_c.__rc_id, this.__rc_id, this.__rc_i, "", 0, []); }
  set value(v) { this.__rc_do("value", 0, [num(v, "AudioParam.value")]); }
  get defaultValue() { return Math.fround(this.__rc_d[0]); }
  get minValue() { return Math.fround(this.__rc_d[1]); }
  get maxValue() { return Math.fround(this.__rc_d[2]); }
  get automationRate() { return this.__rc_rate; }
  set automationRate(v) {
    if (v !== "a-rate" && v !== "k-rate") return;
    if (this.__rc_d[4] && v !== "k-rate") throw err("InvalidStateError", "The automation rate of this parameter is fixed");
    this.__rc_rate = v; this.__rc_do("rate", 0, [v === "k-rate" ? 1 : 0]);
  }
  setValueAtTime(v, t) { return this.__rc_at("set", t, [num(v, "value")]); }
  linearRampToValueAtTime(v, t) { return this.__rc_at("linear", t, [num(v, "value")]); }
  exponentialRampToValueAtTime(v, t) {
    if (Math.fround(num(v, "value")) === 0) throw new RangeError("exponentialRampToValueAtTime: the value must not be zero");
    return this.__rc_at("exponential", t, [v]);
  }
  setTargetAtTime(v, t, tc) {
    if (num(tc, "timeConstant") < 0) throw new RangeError("setTargetAtTime: the time constant must not be negative");
    return this.__rc_at("target", t, [num(v, "target"), Number(tc)]);
  }
  setValueCurveAtTime(values, t, d) {
    const l = Array.from(values, v => num(v, "value"));
    if (l.length < 2) throw err("InvalidStateError", "The curve needs two values or more");
    if (!(num(d, "duration") > 0)) throw new RangeError("setValueCurveAtTime: the duration must be positive");
    return this.__rc_at("curve", t, [Number(d), ...l]);
  }
  cancelScheduledValues(t) { return this.__rc_at("cancel", t, []); }
  cancelAndHoldAtTime(t) { return this.__rc_at("hold", t, []); }
}
hide(AudioParam.prototype, {
  do(op, t, v) { if (Number.isNaN(H.audioParam(this.__rc_c.__rc_id, this.__rc_id, this.__rc_i, op, t, v))) throw err("NotSupportedError", "The change overlaps a value curve"); return this; },
  at(op, t, v) { if (num(t, "time") < 0) throw new RangeError("The time must not be negative"); return this.__rc_do(op, Number(t), v); },
});
class AudioParamMap {
  constructor(key, m) { if (key !== KEY) throw new TypeError("Illegal constructor."); hide(this, { m: m }); }
  get size() { return this.__rc_m.size; }
  get(n) { return this.__rc_m.get(String(n)); }
  has(n) { return this.__rc_m.has(String(n)); }
  keys() { return this.__rc_m.keys(); }
  values() { return this.__rc_m.values(); }
  entries() { return this.__rc_m.entries(); }
  forEach(f, self) { this.__rc_m.forEach((v, k) => f.call(self, v, k, this)); }
  [Symbol.iterator]() { return this.__rc_m[Symbol.iterator](); }
}

// ---------------------------------------------------------------------------
const MODES = ["max", "clamped-max", "explicit"];
class AudioNode extends EventTarget {
  constructor(key, ctx, id, o) {
    if (key !== KEY) throw new TypeError("Illegal constructor.");
    super();
    hide(this, { c: ctx, id: id, in: 1, out: 1, count: 2, mode: "max", interp: "speakers", fixed: "" });
    hide(this, o || {});
  }
  get context() { return this.__rc_c; }
  get numberOfInputs() { return this.__rc_in; }
  get numberOfOutputs() { return this.__rc_out; }
  get channelCount() { return this.__rc_count; }
  set channelCount(v) {
    v = v >>> 0;
    if (v < 1 || v > 32 || (this.__rc_fixed.includes("2") && v > 2)) throw err("NotSupportedError", "Unsupported channel count " + v);
    if (v === this.__rc_count) return;
    if (this.__rc_fixed.includes("c")) throw err("InvalidStateError", "The channel count of this node is fixed");
    this.__rc_count = v; this.__rc_set("count", v);
  }
  get channelCountMode() { return this.__rc_mode; }
  set channelCountMode(v) {
    const i = MODES.indexOf(String(v));
    if (i < 0 || v === this.__rc_mode) return;
    if (this.__rc_fixed.includes("m")) throw err("InvalidStateError", "The channel count mode of this node is fixed");
    if (this.__rc_fixed.includes("2") && v === "max") throw err("NotSupportedError", "This node cannot use the mode 'max'");
    this.__rc_mode = v; this.__rc_set("mode", i);
  }
  get channelInterpretation() { return this.__rc_interp; }
  set channelInterpretation(v) {
    if ((v !== "speakers" && v !== "discrete") || v === this.__rc_interp) return;
    if (this.__rc_fixed.includes("i")) throw err("InvalidStateError", "The channel interpretation of this node is fixed");
    this.__rc_interp = v; this.__rc_set("speakers", v === "speakers" ? 1 : 0);
  }
  connect(to, out = 0, input = 0) {
    out = out >>> 0; input = input >>> 0;
    if (out >= this.__rc_out) throw err("IndexSizeError", "Output index " + out + " is out of range");
    if (!(to instanceof AudioNode) && !(to instanceof AudioParam)) throw new TypeError("AudioNode.connect: Argument 1 is not an AudioNode or AudioParam");
    if (to.__rc_c !== this.__rc_c) throw err("InvalidAccessError", "The nodes belong to different contexts");
    const param = to instanceof AudioParam;
    if (!param && input >= to.__rc_in) throw err("IndexSizeError", "Input index " + input + " is out of range");
    H.audioConnect(this.__rc_c.__rc_id, this.__rc_id, out, to.__rc_id, param ? to.__rc_i : input, param);
    return param ? undefined : to;
  }
  disconnect(a, out, input) {
    const c = this.__rc_c.__rc_id, none = m => { throw err("InvalidAccessError", m || "The nodes are not connected"); };
    if (a === undefined) { H.audioDisconnect(c, this.__rc_id, -1, -1, -1, false); return; }
    if (typeof a === "number" || (typeof a !== "object" && a !== null)) {
      if (a >>> 0 >= this.__rc_out) throw err("IndexSizeError", "Output index " + a + " is out of range");
      H.audioDisconnect(c, this.__rc_id, a >>> 0, -1, -1, false);
      return;
    }
    const param = a instanceof AudioParam;
    if (!param && !(a instanceof AudioNode)) throw new TypeError("AudioNode.disconnect: Argument 1 is not an AudioNode or AudioParam");
    if (out !== undefined && out >>> 0 >= this.__rc_out) throw err("IndexSizeError", "Output index " + out + " is out of range");
    if (!param && input !== undefined && input >>> 0 >= a.__rc_in) throw err("IndexSizeError", "Input index " + input + " is out of range");
    if (a.__rc_c !== this.__rc_c || !H.audioDisconnect(c, this.__rc_id, out === undefined ? -1 : out >>> 0, a.__rc_id, param ? a.__rc_i : input === undefined ? -1 : input >>> 0, param)) none();
  }
}
hide(AudioNode.prototype, { set(k, ...v) { return H.audioSet(this.__rc_c.__rc_id, this.__rc_id, k, v); } });

const check = (ctx, o, name) => {
  if (!(ctx instanceof BaseAudioContext)) throw new TypeError(name + " constructor: Argument 1 does not implement interface BaseAudioContext.");
  if (o !== undefined && o !== null && typeof o !== "object") throw new TypeError(name + " constructor: Argument 2 can't be converted to a dictionary.");
  return o || {};
};
// Creates the native node; `s` are fields that differ from AudioNode's.
function make(ctx, kind, args, s) {
  const id = H.audioNode(ctx.__rc_id, kind, args || []);
  if (!id) throw err(ctx.state === "closed" ? "InvalidStateError" : "NotSupportedError", "The audio node cannot be created");
  return [KEY, ctx, id, s];
}
function ready(node, o, params) {
  NODES.register(node, [node.__rc_c.__rc_id, node.__rc_id]);
  (params || []).forEach(([name, ...d], i) => {
    const p = new AudioParam(KEY, node.__rc_c, null, i, d);
    p.__rc_id = node.__rc_id; hide(p, { node: node });
    Object.defineProperty(node, name, { value: p, enumerable: true });
    if (o[name] !== undefined) p.value = o[name];
  });
  for (const k of ["channelCount", "channelCountMode", "channelInterpretation"]) if (o[k] !== undefined) node[k] = o[k];
}
const CENTS = [0, -153600, 153600];
const between = (v, lo, hi, what) => { v = num(v, what); if (v < lo || v > hi) throw err("NotSupportedError", what + " is out of range"); return v; };

class AudioDestinationNode extends AudioNode {
  constructor(key, ctx, max) { super(key, ctx, 1, { out: 0, count: max, mode: "explicit", max: max }); }
  get maxChannelCount() { return this.__rc_max; }
}
class GainNode extends AudioNode {
  constructor(ctx, o) { o = check(ctx, o, "GainNode"); super(...make(ctx, "gain")); ready(this, o, [["gain", 1, -BIG, BIG]]); }
}
class DelayNode extends AudioNode {
  constructor(ctx, o) {
    o = check(ctx, o, "DelayNode");
    const max = o.maxDelayTime === undefined ? 1 : num(o.maxDelayTime, "maxDelayTime");
    if (!(max > 0 && max < 180)) throw err("NotSupportedError", "The longest delay must be between 0 and 180 seconds");
    super(...make(ctx, "delay", [max])); ready(this, o, [["delayTime", 0, 0, max]]);
  }
}
const FILTERS = ["lowpass", "highpass", "bandpass", "lowshelf", "highshelf", "peaking", "notch", "allpass"];
function answer(ctx, kind, v, nb, hz, mag, phase) {
  for (const a of [hz, mag, phase]) if (!(a instanceof Float32Array)) throw new TypeError("getFrequencyResponse: an argument is not a Float32Array");
  if (hz.length !== mag.length || hz.length !== phase.length) throw err("InvalidAccessError", "The arrays differ in length");
  const r = H.audioResponse(ctx.sampleRate, kind, v, nb, [...hz]);
  for (let i = 0; i < hz.length; i++) { mag[i] = r[i]; phase[i] = r[hz.length + i]; }
}
class BiquadFilterNode extends AudioNode {
  constructor(ctx, o) {
    o = check(ctx, o, "BiquadFilterNode");
    super(...make(ctx, "biquad"));
    hide(this, { type: "lowpass" });
    ready(this, o, [["frequency", 350, 0, ctx.sampleRate / 2], ["detune", ...CENTS], ["Q", 1, -BIG, BIG], ["gain", 0, -BIG, 1541]]);
    if (o.type !== undefined) { if (!FILTERS.includes(o.type)) throw new TypeError("'" + o.type + "' is not a valid filter type"); this.type = o.type; }
  }
  get type() { return this.__rc_type; }
  set type(v) { const i = FILTERS.indexOf(String(v)); if (i >= 0) { this.__rc_type = FILTERS[i]; this.__rc_set("type", i); } }
  getFrequencyResponse(hz, mag, phase) { answer(this.__rc_c, FILTERS.indexOf(this.__rc_type), [this.frequency.value, this.detune.value, this.Q.value, this.gain.value], 0, hz, mag, phase); }
}
class IIRFilterNode extends AudioNode {
  constructor(ctx, o) {
    o = check(ctx, o, "IIRFilterNode");
    if (o.feedforward === undefined || o.feedback === undefined) throw new TypeError("IIRFilterNode constructor: feedforward and feedback are required");
    const b = Array.from(o.feedforward, v => num(v, "feedforward")), a = Array.from(o.feedback, v => num(v, "feedback"));
    if (!b.length || b.length > 20 || !a.length || a.length > 20) throw err("NotSupportedError", "The filter needs 1 to 20 coefficients of each kind");
    if (a[0] === 0 || b.every(v => v === 0)) throw err("InvalidStateError", "Unusable filter coefficients");
    super(...make(ctx, "iir", [b.length, ...b, ...a]));
    hide(this, { b: b, a: a });
    ready(this, o);
  }
  getFrequencyResponse(hz, mag, phase) { answer(this.__rc_c, -1, [...this.__rc_b, ...this.__rc_a], this.__rc_b.length, hz, mag, phase); }
}
class PeriodicWave {
  constructor(ctx, o) {
    o = check(ctx, o, "PeriodicWave");
    let re = o.real, im = o.imag;
    if (re === undefined && im === undefined) { re = [0, 0]; im = [0, 1]; }
    re = re === undefined ? null : Array.from(re, v => num(v, "real")); im = im === undefined ? null : Array.from(im, v => num(v, "imag"));
    re = re || im.map(() => 0); im = im || re.map(() => 0);
    if (re.length !== im.length || re.length < 2) throw err("IndexSizeError", "The coefficient arrays do not match");
    hide(this, { w: [o.disableNormalization ? 0 : 1, ...re, ...im] });
  }
}
class AudioScheduledSourceNode extends AudioNode {
  start(when = 0) { this.__rc_start(num(when, "when")); }
  stop(when = 0) {
    if (num(when, "when") < 0) throw new RangeError("stop: the time must not be negative");
    if (!this.__rc_started) throw err("InvalidStateError", "The source has not been started");
    this.__rc_set("stop", when);
  }
}
hide(AudioScheduledSourceNode.prototype, {
  start(when, ...more) {
    if (when < 0 || more.some(v => v < 0)) throw new RangeError("start: the times must not be negative");
    if (this.__rc_started) throw err("InvalidStateError", "The source has been started already");
    hide(this, { started: true });
    // Kept until it ends, for its event.
    this.__rc_c.__rc_live.set(this.__rc_id, this);
    this.__rc_set("start", Math.max(when, this.__rc_c.currentTime), ...more);
  },
});
handlers(AudioScheduledSourceNode, ["ended"]);
const WAVES = ["sine", "square", "sawtooth", "triangle"];
class OscillatorNode extends AudioScheduledSourceNode {
  constructor(ctx, o) {
    o = check(ctx, o, "OscillatorNode");
    if (o.type === "custom" && !o.periodicWave) throw err("InvalidStateError", "A custom oscillator needs a periodicWave");
    super(...make(ctx, "oscillator", [], { in: 0 }));
    hide(this, { type: "sine" });
    const n = ctx.sampleRate / 2;
    ready(this, o, [["frequency", 440, -n, n], ["detune", ...CENTS]]);
    if (o.periodicWave) this.setPeriodicWave(o.periodicWave); else if (o.type !== undefined) this.type = o.type;
  }
  get type() { return this.__rc_type; }
  set type(v) {
    if (v === "custom") throw err("InvalidStateError", "Use setPeriodicWave for a custom wave");
    const i = WAVES.indexOf(String(v));
    if (i >= 0) { this.__rc_type = WAVES[i]; this.__rc_set("type", i); }
  }
  setPeriodicWave(w) {
    if (!(w instanceof PeriodicWave)) throw new TypeError("setPeriodicWave: Argument 1 is not a PeriodicWave");
    this.__rc_type = "custom"; this.__rc_set("wave", ...w.__rc_w);
  }
}
class ConstantSourceNode extends AudioScheduledSourceNode {
  constructor(ctx, o) { o = check(ctx, o, "ConstantSourceNode"); super(...make(ctx, "constant", [], { in: 0 })); ready(this, o, [["offset", 1, -BIG, BIG]]); }
}
class AudioBufferSourceNode extends AudioScheduledSourceNode {
  constructor(ctx, o) {
    o = check(ctx, o, "AudioBufferSourceNode");
    super(...make(ctx, "player", [], { in: 0 }));
    hide(this, { buf: null, loop: [false, 0, 0] });
    ready(this, o, [["playbackRate", 1, -BIG, BIG, 1, 1], ["detune", 0, -BIG, BIG, 1, 1]]);
    if (o.buffer) this.buffer = o.buffer;
    for (const k of ["loop", "loopStart", "loopEnd"]) if (o[k] !== undefined) this[k] = o[k];
  }
  get buffer() { return this.__rc_buf; }
  set buffer(b) {
    if (b !== null && b !== undefined && !(b instanceof AudioBuffer)) throw new TypeError("AudioBufferSourceNode.buffer: value is not an AudioBuffer");
    if (b && this.__rc_buf) throw err("InvalidStateError", "The buffer can be set only once");
    this.__rc_buf = b || null;
    this.__rc_set("sound", b ? native(b) : 0);
  }
  get loop() { return this.__rc_loop[0]; } set loop(v) { this.__rc_loop[0] = !!v; this.__rc_relo(); }
  get loopStart() { return this.__rc_loop[1]; } set loopStart(v) { this.__rc_loop[1] = num(v, "loopStart"); this.__rc_relo(); }
  get loopEnd() { return this.__rc_loop[2]; } set loopEnd(v) { this.__rc_loop[2] = num(v, "loopEnd"); this.__rc_relo(); }
  start(when = 0, offset, duration) {
    // What was written to the buffer since it was set counts too.
    if (this.__rc_buf && !this.__rc_started) this.__rc_set("sound", native(this.__rc_buf));
    const o = offset === undefined ? 0 : num(offset, "offset");
    if (duration === undefined) this.__rc_start(num(when, "when"), o); else this.__rc_start(num(when, "when"), o, num(duration, "duration"));
  }
}
hide(AudioBufferSourceNode.prototype, { relo() { const [l, a, b] = this.__rc_loop; this.__rc_set("loop", l ? 1 : 0, a, b); } });

const PANNER = { panningModel: ["equalpower", "HRTF"], distanceModel: ["linear", "inverse", "exponential"] };
class PannerNode extends AudioNode {
  constructor(ctx, o) {
    o = check(ctx, o, "PannerNode");
    super(...make(ctx, "panner", [], { mode: "clamped-max", fixed: "2" }));
    // HRTF is accepted and sounds like equalpower.
    hide(this, { v: { panningModel: "equalpower", distanceModel: "inverse", refDistance: 1, maxDistance: 10000, rolloffFactor: 1, coneInnerAngle: 360, coneOuterAngle: 360, coneOuterGain: 0 } });
    ready(this, o, ["positionX", "positionY", "positionZ", "orientationX", "orientationY", "orientationZ"].map(n => [n, n === "orientationX" ? 1 : 0, -BIG, BIG]));
    for (const k of Object.keys(this.__rc_v)) if (o[k] !== undefined) this[k] = o[k];
  }
  setPosition(x, y, z) { this.positionX.value = x; this.positionY.value = y; this.positionZ.value = z; }
  setOrientation(x, y, z) { this.orientationX.value = x; this.orientationY.value = y; this.orientationZ.value = z; }
}
for (const [k, key, ok] of [["panningModel"], ["distanceModel", "distance"], ["refDistance", "ref", v => v >= 0], ["maxDistance", "max", v => v > 0], ["rolloffFactor", "rolloff", v => v >= 0],
  ["coneInnerAngle", "inner"], ["coneOuterAngle", "outer"], ["coneOuterGain", "outerGain"]]) {
  Object.defineProperty(PannerNode.prototype, k, {
    get() { return this.__rc_v[k]; },
    set(v) {
      if (PANNER[k]) { if (!PANNER[k].includes(v)) return; } else v = num(v, k);
      if (k === "coneOuterGain" && !(v >= 0 && v <= 1)) throw err("InvalidStateError", "coneOuterGain must be between 0 and 1");
      if (ok && !ok(v)) throw new RangeError(k + " is out of range");
      this.__rc_v[k] = v;
      if (key) this.__rc_set(key, PANNER[k] ? PANNER[k].indexOf(v) : v);
    },
    enumerable: true, configurable: true,
  });
}
class AudioListener {
  constructor(key, ctx) {
    if (key !== KEY) throw new TypeError("Illegal constructor.");
    ["positionX", "positionY", "positionZ", "forwardX", "forwardY", "forwardZ", "upX", "upY", "upZ"].forEach((n, i) => {
      Object.defineProperty(this, n, { value: new AudioParam(KEY, ctx, null, i, [n === "forwardZ" ? -1 : n === "upY" ? 1 : 0, -BIG, BIG]), enumerable: true });
    });
  }
  setPosition(x, y, z) { this.positionX.value = x; this.positionY.value = y; this.positionZ.value = z; }
  setOrientation(x, y, z, a, b, c) { [this.forwardX.value, this.forwardY.value, this.forwardZ.value, this.upX.value, this.upY.value, this.upZ.value] = [x, y, z, a, b, c]; }
}
class StereoPannerNode extends AudioNode {
  constructor(ctx, o) { o = check(ctx, o, "StereoPannerNode"); super(...make(ctx, "stereo", [], { mode: "clamped-max", fixed: "2" })); ready(this, o, [["pan", 0, -1, 1]]); }
}
const portCount = v => { v = v === undefined ? 6 : v >>> 0; if (v < 1 || v > 32) throw err("IndexSizeError", "Unsupported number of channels"); return v; };
class ChannelSplitterNode extends AudioNode {
  constructor(ctx, o) {
    o = check(ctx, o, "ChannelSplitterNode"); const n = portCount(o.numberOfOutputs);
    super(...make(ctx, "splitter", [n], { out: n, count: n, mode: "explicit", interp: "discrete", fixed: "cmi" })); ready(this, o);
  }
}
class ChannelMergerNode extends AudioNode {
  constructor(ctx, o) {
    o = check(ctx, o, "ChannelMergerNode"); const n = portCount(o.numberOfInputs);
    super(...make(ctx, "merger", [n], { in: n, count: 1, mode: "explicit", fixed: "cm" })); ready(this, o);
  }
}
class ConvolverNode extends AudioNode {
  constructor(ctx, o) {
    o = check(ctx, o, "ConvolverNode");
    super(...make(ctx, "convolver", [], { mode: "clamped-max", fixed: "2" }));
    hide(this, { buf: null });
    this.normalize = !o.disableNormalization;
    ready(this, o);
    if (o.buffer) this.buffer = o.buffer;
  }
  get buffer() { return this.__rc_buf; }
  set buffer(b) {
    if (b === null || b === undefined) { this.__rc_buf = null; this.__rc_set("impulse", 0, 0); return; }
    if (!(b instanceof AudioBuffer)) throw new TypeError("ConvolverNode.buffer: value is not an AudioBuffer");
    if (![1, 2, 4].includes(b.numberOfChannels) || b.sampleRate !== this.__rc_c.sampleRate) throw err("NotSupportedError", "Unsupported impulse response");
    this.__rc_buf = b; this.__rc_set("impulse", native(b), this.normalize ? 1 : 0);
  }
}
class DynamicsCompressorNode extends AudioNode {
  constructor(ctx, o) {
    o = check(ctx, o, "DynamicsCompressorNode");
    super(...make(ctx, "compressor", [], { mode: "clamped-max", fixed: "2" }));
    ready(this, o, [["threshold", -24, -100, 0, 1, 1], ["knee", 30, 0, 40, 1, 1], ["ratio", 12, 1, 20, 1, 1], ["attack", 0.003, 0, 1, 1, 1], ["release", 0.25, 0, 1, 1, 1]]);
  }
  get reduction() { return H.audioReduction(this.__rc_c.__rc_id, this.__rc_id); }
}
class WaveShaperNode extends AudioNode {
  constructor(ctx, o) {
    o = check(ctx, o, "WaveShaperNode"); super(...make(ctx, "shaper")); hide(this, { curve: null, over: "none" }); ready(this, o);
    if (o.curve) this.curve = o.curve; if (o.oversample !== undefined) this.oversample = o.oversample;
  }
  get curve() { return this.__rc_curve; }
  set curve(c) {
    if (c && !(c instanceof Float32Array)) c = Float32Array.from(c);
    if (c && c.length < 2) throw err("InvalidStateError", "The curve needs two values or more");
    this.__rc_curve = c ? c.slice() : null; this.__rc_set("curve", ...(c || []));
  }
  // Accepted; the shaping always runs at the context's rate.
  get oversample() { return this.__rc_over; }
  set oversample(v) { if (["none", "2x", "4x"].includes(v)) this.__rc_over = v; }
}
class AnalyserNode extends AudioNode {
  constructor(ctx, o) {
    o = check(ctx, o, "AnalyserNode"); super(...make(ctx, "analyser"));
    hide(this, { v: { fft: 2048, min: -100, max: -30, smooth: 0.8 }, last: null });
    ready(this, o);
    if (o.maxDecibels !== undefined && o.minDecibels !== undefined) { if (!(o.minDecibels < o.maxDecibels)) throw err("IndexSizeError", "minDecibels must be below maxDecibels"); this.__rc_v.min = +o.minDecibels; this.__rc_v.max = +o.maxDecibels; } else for (const k of ["minDecibels", "maxDecibels"]) if (o[k] !== undefined) this[k] = o[k];
    for (const k of ["fftSize", "smoothingTimeConstant"]) if (o[k] !== undefined) this[k] = o[k];
  }
  get fftSize() { return this.__rc_v.fft; }
  set fftSize(v) { v = v >>> 0; if (v < 32 || v > 32768 || (v & (v - 1))) throw err("IndexSizeError", "fftSize must be a power of two from 32 to 32768"); this.__rc_v.fft = v; this.__rc_last = null; }
  get frequencyBinCount() { return this.__rc_v.fft / 2; }
  get minDecibels() { return this.__rc_v.min; } set minDecibels(v) { if (!(num(v, "minDecibels") < this.__rc_v.max)) throw err("IndexSizeError", "minDecibels must be below maxDecibels"); this.__rc_v.min = +v; }
  get maxDecibels() { return this.__rc_v.max; } set maxDecibels(v) { if (!(num(v, "maxDecibels") > this.__rc_v.min)) throw err("IndexSizeError", "maxDecibels must be above minDecibels"); this.__rc_v.max = +v; }
  get smoothingTimeConstant() { return this.__rc_v.smooth; } set smoothingTimeConstant(v) { if (!(num(v, "smoothingTimeConstant") >= 0 && v <= 1)) throw err("IndexSizeError", "smoothingTimeConstant must be between 0 and 1"); this.__rc_v.smooth = +v; }
  getFloatFrequencyData(a) { if (!(a instanceof Float32Array)) throw new TypeError("Argument 1 is not a Float32Array"); const s = this.__rc_spectrum(); a.set(s.subarray(0, a.length)); }
  getByteFrequencyData(a) {
    if (!(a instanceof Uint8Array)) throw new TypeError("Argument 1 is not a Uint8Array");
    const s = this.__rc_spectrum(), { min, max } = this.__rc_v, k = 255 / (max - min);
    for (let i = 0; i < a.length && i < s.length; i++) a[i] = Math.max(0, Math.min(255, Math.floor(k * (s[i] - min))));
  }
  getFloatTimeDomainData(a) { if (!(a instanceof Float32Array)) throw new TypeError("Argument 1 is not a Float32Array"); a.set(H.audioAnalyse(this.__rc_c.__rc_id, this.__rc_id, this.fftSize, -1).subarray(0, a.length)); }
  getByteTimeDomainData(a) {
    if (!(a instanceof Uint8Array)) throw new TypeError("Argument 1 is not a Uint8Array");
    const s = H.audioAnalyse(this.__rc_c.__rc_id, this.__rc_id, this.fftSize, -1);
    for (let i = 0; i < a.length && i < s.length; i++) a[i] = Math.max(0, Math.min(255, Math.floor(128 * (1 + s[i]))));
  }
}
hide(AnalyserNode.prototype, {
  // Asked again before more sound came: the same answer.
  spectrum() {
    const t = this.__rc_c.currentTime;
    if (!this.__rc_last || this.__rc_last[0] !== t) this.__rc_last = [t, H.audioAnalyse(this.__rc_c.__rc_id, this.__rc_id, this.fftSize, this.__rc_v.smooth)];
    return this.__rc_last[1];
  },
});

// --- media elements ---------------------------------------------------------
const ROUTED = new WeakSet();
class MediaElementAudioSourceNode extends AudioNode {
  constructor(ctx, o) {
    o = check(ctx, o, "MediaElementAudioSourceNode");
    const el = o.mediaElement;
    if (!(el instanceof HTMLMediaElement)) throw new TypeError("MediaElementAudioSourceNode: mediaElement is not an HTMLMediaElement");
    if (!(ctx instanceof AudioContext)) throw new TypeError("MediaElementAudioSourceNode: the context is not an AudioContext");
    if (ROUTED.has(el)) throw err("InvalidStateError", "The element is connected to another MediaElementAudioSourceNode already");
    const id = H.audioMedia(ctx.__rc_id);
    if (!id) throw err("InvalidStateError", "The context is closed");
    super(KEY, ctx, id, { in: 0 });
    hide(this, { el: el });
    ROUTED.add(el);
    P.media().route(el, ctx.__rc_id, id);
    // The element holds the node: it goes on sounding through it.
    ctx.__rc_live.set(id, this);
  }
  get mediaElement() { return this.__rc_el; }
}
class MediaStreamAudioSourceNode extends AudioNode {
  constructor(ctx, o) { check(ctx, o, "MediaStreamAudioSourceNode"); throw err("InvalidStateError", "The stream has no audio track"); }
}
class MediaStreamAudioDestinationNode extends AudioNode {
  constructor(ctx, o) {
    o = check(ctx, o, "MediaStreamAudioDestinationNode"); super(...make(ctx, "gain", [], { out: 0, mode: "explicit" })); ready(this, o);
    Object.defineProperty(this, "stream", { value: Object.create(G.MediaStream.prototype), enumerable: true });
  }
}

// --- scripts ----------------------------------------------------------------
class ScriptProcessorNode extends AudioNode {
  constructor(key, ctx, size, ins, outs) {
    if (key !== KEY) throw new TypeError("Illegal constructor.");
    super(...make(ctx, "script", [size, 1, outs], { count: Math.max(1, ins), mode: "explicit", fixed: "cm" }));
    hide(this, { size: size, ins: ins, outs: outs });
    ready(this, {});
    this.__rc_set("count", Math.max(1, ins)); this.__rc_set("mode", 2);
    ctx.__rc_scripts.set(this.__rc_id, this);
  }
  get bufferSize() { return this.__rc_size; }
}
hide(ScriptProcessorNode.prototype, {
  work([time, inputs]) {
    const rate = this.__rc_c.sampleRate, buf = n => new AudioBuffer({ numberOfChannels: Math.max(1, n), length: this.__rc_size, sampleRate: rate });
    const a = buf(this.__rc_ins), b = buf(this.__rc_outs);
    if (this.__rc_ins) (inputs[0] || []).forEach((c, i) => { a.__rc_ch[i] = c; });
    fire(this, "audioprocess", EVENTS.AudioProcessingEvent, { playbackTime: time, inputBuffer: a, outputBuffer: b });
    return Array.from({ length: this.__rc_outs }, (_, i) => channel(b, i));
  },
});
handlers(ScriptProcessorNode, ["audioprocess"]);

// Processors live in a realm of their own, on the page's thread.
class AudioWorklet {
  constructor(key, ctx) { if (key !== KEY) throw new TypeError("Illegal constructor."); hide(this, { c: ctx, w: null, defs: new Map(), port: null, seen: new Map() }); }
  addModule(url) {
    let u;
    try { u = new G.URL(String(url), G.document.baseURI).href; } catch (e) { return Promise.reject(err("SyntaxError", "'" + url + "' is not a valid URL")); }
    if (!this.__rc_seen.has(u)) this.__rc_seen.set(u, fetchText(u).then(code => {
      this.__rc_scope();
      new this.__rc_make('"use strict";' + code + "\n//# sourceURL=" + u)();
    }, () => { this.__rc_seen.delete(u); throw err("AbortError", "The module cannot be loaded"); }));
    return this.__rc_seen.get(u);
  }
}
hide(AudioWorklet.prototype, {
  scope() {
    if (this.__rc_w) return this.__rc_w;
    const w = this.__rc_w = H.newRealm(); hide(this, { make: compiler(w) });
    const self = this, ctx = this.__rc_c;
    w.AudioWorkletProcessor = class AudioWorkletProcessor {
      constructor() { const p = self.__rc_port; if (!p) throw new TypeError("Illegal constructor."); self.__rc_port = null; Object.defineProperty(this, "port", { value: p, enumerable: true }); }
    };
    w.registerProcessor = (name, C) => {
      name = String(name);
      if (!name) throw err("NotSupportedError", "The processor needs a name");
      if (self.__rc_defs.has(name)) throw err("NotSupportedError", "A processor called '" + name + "' is registered already");
      if (typeof C !== "function" || typeof C.prototype !== "object") throw new TypeError("registerProcessor: Argument 2 is not a constructor");
      self.__rc_defs.set(name, { C, params: Array.from(C.parameterDescriptors || []) });
    };
    Object.defineProperties(w, {
      currentTime: { get: () => self.__rc_now === undefined ? ctx.currentTime : self.__rc_now, configurable: true },
      currentFrame: { get: () => Math.round(w.currentTime * ctx.sampleRate), configurable: true },
      sampleRate: { value: ctx.sampleRate },
    });
    w.globalThis = w.self = w;
    for (const k of ["console", "TextEncoder", "TextDecoder", "URL", "MessageChannel", "MessagePort", "structuredClone", "queueMicrotask", "atob", "btoa"]) if (!(k in w)) w[k] = G[k];
    return w;
  },
});
class AudioWorkletNode extends AudioNode {
  constructor(ctx, name, o) {
    o = check(ctx, o, "AudioWorkletNode");
    const wl = ctx.audioWorklet, def = wl.__rc_defs.get(String(name));
    if (!def) throw err("InvalidStateError", "No processor called '" + name + "' is registered");
    const ins = o.numberOfInputs === undefined ? 1 : o.numberOfInputs >>> 0, outs = o.numberOfOutputs === undefined ? 1 : o.numberOfOutputs >>> 0;
    if (!ins && !outs) throw err("NotSupportedError", "The node needs an input or an output");
    const counts = o.outputChannelCount === undefined ? null : Array.from(o.outputChannelCount, v => v >>> 0);
    if (counts && (counts.length !== outs || counts.some(v => v < 1 || v > 32))) throw err(counts.length !== outs ? "IndexSizeError" : "NotSupportedError", "Bad outputChannelCount");
    const ds = def.params.map(d => [String(d.name), d.defaultValue === undefined ? 0 : +d.defaultValue, d.minValue === undefined ? -BIG : +d.minValue, d.maxValue === undefined ? BIG : +d.maxValue, d.automationRate === "k-rate" ? 1 : 0]);
    // 0: as many channels as the input has.
    super(...make(ctx, "script", [128, ins, ...Array.from({ length: outs }, (_, i) => counts ? counts[i] : ins === 1 && outs === 1 ? 0 : 1), -1, ...ds.flatMap(d => d.slice(1))], { in: ins, out: outs }));
    const map = new Map();
    ds.forEach(([n, ...d], i) => { const p = new AudioParam(KEY, ctx, null, i, d); p.__rc_id = this.__rc_id; hide(p, { node: this }); map.set(n, p); });
    const { port1, port2 } = new MessageChannel();
    Object.defineProperty(this, "port", { value: port1, enumerable: true });
    Object.defineProperty(this, "parameters", { value: new AudioParamMap(KEY, map), enumerable: true });
    hide(this, { names: ds.map(d => d[0]), counts: counts, p: null });
    ready(this, o);
    for (const [k, v] of Object.entries(o.parameterData || {})) if (map.has(k)) map.get(k).value = v;
    const opts = { numberOfInputs: ins, numberOfOutputs: outs, processorOptions: o.processorOptions === undefined ? undefined : G.structuredClone(o.processorOptions) };
    if (counts) opts.outputChannelCount = counts;
    wl.__rc_port = port2;
    try { this.__rc_p = new def.C(opts); } catch (e) { this.__rc_fail(e); } finally { wl.__rc_port = null; }
    ctx.__rc_scripts.set(this.__rc_id, this);
  }
}
hide(AudioWorkletNode.prototype, {
  fail(e) {
    reportError(e);
    this.__rc_p = null; this.__rc_set("off");
    this.__rc_c.__rc_scripts.delete(this.__rc_id);
    later(() => fire(this, "processorerror", EVENTS.ErrorEvent, { message: String(e), error: e }));
  },
  work([time, inputs, params]) {
    if (!this.__rc_p) return [];
    const outputs = [];
    for (let i = 0; i < this.__rc_out; i++) {
      const n = this.__rc_counts ? this.__rc_counts[i] : this.__rc_in === 1 && this.__rc_out === 1 ? Math.max(1, (inputs[0] || []).length) : 1;
      outputs.push(Array.from({ length: n }, () => new Float32Array(128)));
    }
    const values = {};
    this.__rc_names.forEach((n, i) => { values[n] = params[i]; });
    const wl = this.__rc_c.audioWorklet;
    wl.__rc_now = time;
    let go;
    try { go = this.__rc_p.process(inputs, outputs, values); } catch (e) { this.__rc_fail(e); return []; } finally { wl.__rc_now = undefined; }
    // Done, and nothing to process: it may rest.
    if (!go && inputs.every(i => !i.length)) { this.__rc_set("off"); this.__rc_c.__rc_scripts.delete(this.__rc_id); }
    return outputs.flat();
  },
});
handlers(AudioWorkletNode, ["processorerror"]);

// ---------------------------------------------------------------------------
class BaseAudioContext extends EventTarget {
  constructor(key, id, rate, channels) {
    if (key !== KEY) throw new TypeError("Illegal constructor.");
    super();
    hide(this, { id: id, rate: rate, state: "suspended", live: new Map(), scripts: new Map(), wl: null, end: 0 });
    hide(this, { dest: new AudioDestinationNode(KEY, this, channels), listener: new AudioListener(KEY, this) });
    CONTEXTS.set(id, this);
  }
  get destination() { return this.__rc_dest; }
  get sampleRate() { return this.__rc_rate; }
  get currentTime() { return this.__rc_state === "closed" ? this.__rc_end : H.audioTime(this.__rc_id); }
  get listener() { return this.__rc_listener; }
  get state() { return this.__rc_state; }
  get audioWorklet() { return this.__rc_wl || (this.__rc_wl = new AudioWorklet(KEY, this)); }
  createBuffer(n, length, rate) { return new AudioBuffer({ numberOfChannels: n, length, sampleRate: rate }); }
  decodeAudioData(data, ok, bad) {
    const fail = e => { if (typeof bad === "function") later(() => bad(e)); return Promise.reject(e); };
    if (!(data instanceof ArrayBuffer)) return Promise.reject(new TypeError("decodeAudioData: Argument 1 is not an ArrayBuffer"));
    if (data.detached) return fail(err("DataCloneError", "The buffer is detached"));
    return new Promise((yes, no) => {
      const id = H.audioDecode(this.__rc_rate, new Uint8Array(data));
      if (data.transfer) try { data.transfer(); } catch (e) {}
      DECODING.set(id, (failed, length, channels) => {
        if (failed) {
          const e = err("EncodingError", "The buffer passed to decodeAudioData contains an unknown content type or cannot be decoded: " + failed);
          no(e); if (typeof bad === "function") bad(e);
          return;
        }
        const b = new AudioBuffer({ numberOfChannels: channels, length, sampleRate: this.__rc_rate }, id);
        yes(b); if (typeof ok === "function") ok(b);
      });
    });
  }
  createGain() { return new GainNode(this); }
  createDelay(max = 1) { return new DelayNode(this, { maxDelayTime: max }); }
  createBiquadFilter() { return new BiquadFilterNode(this); }
  createIIRFilter(feedforward, feedback) { return new IIRFilterNode(this, { feedforward, feedback }); }
  createOscillator() { return new OscillatorNode(this); }
  createConstantSource() { return new ConstantSourceNode(this); }
  createBufferSource() { return new AudioBufferSourceNode(this); }
  createPanner() { return new PannerNode(this); }
  createStereoPanner() { return new StereoPannerNode(this); }
  createChannelSplitter(numberOfOutputs) { return new ChannelSplitterNode(this, { numberOfOutputs }); }
  createChannelMerger(numberOfInputs) { return new ChannelMergerNode(this, { numberOfInputs }); }
  createConvolver() { return new ConvolverNode(this); }
  createDynamicsCompressor() { return new DynamicsCompressorNode(this); }
  createWaveShaper() { return new WaveShaperNode(this); }
  createAnalyser() { return new AnalyserNode(this); }
  createPeriodicWave(real, imag, o) { return new PeriodicWave(this, { real, imag, disableNormalization: !!(o && o.disableNormalization) }); }
  createScriptProcessor(size = 0, ins = 2, outs = 2) {
    size = size >>> 0;
    if (size === 0) size = 2048;
    if (size < 256 || size > 16384 || (size & (size - 1))) throw err("IndexSizeError", "Unsupported buffer size " + size);
    if (!(ins >>> 0) && !(outs >>> 0) || ins > 32 || outs > 32) throw err("IndexSizeError", "Unsupported number of channels");
    return new ScriptProcessorNode(KEY, this, size, ins >>> 0, outs >>> 0);
  }
}
hide(BaseAudioContext.prototype, {
  to(state) { if (this.__rc_state === state) return; this.__rc_state = state; fire(this, "statechange"); },
  // Sources that ended; scripts that have sound to process.
  tick() {
    for (const id of H.audioEvents(this.__rc_id)) {
      const n = this.__rc_live.get(id);
      if (n) { this.__rc_live.delete(id); fire(n, "ended"); }
    }
    for (const [id, n] of this.__rc_scripts) {
      for (let k = 0; k < 64; k++) {
        const w = H.audioWork(this.__rc_id, id);
        if (!w) break;
        H.audioDone(this.__rc_id, id, n.__rc_work(w));
      }
    }
  },
});
handlers(BaseAudioContext, ["statechange"]);

class AudioContext extends BaseAudioContext {
  constructor(o) {
    if (o !== undefined && o !== null && typeof o !== "object") throw new TypeError("AudioContext constructor: Argument 1 can't be converted to a dictionary.");
    const rate = o && o.sampleRate !== undefined ? between(o.sampleRate, 8000, 192000, "sampleRate") : 48000;
    const id = H.audioContext(rate, 2, -1);
    if (!id) throw err("NotSupportedError", "Too many AudioContexts");
    super(KEY, id, rate, 2);
    // Sound needs a click or key press first; it starts with that by itself.
    hide(this, { want: true, wait: [] });
    this.__rc_go();
  }
  get baseLatency() { return 512 / this.__rc_rate; }
  get outputLatency() { return this.__rc_state === "running" ? 0.05 : 0; }
  getOutputTimestamp() { const t = this.currentTime; return { contextTime: Math.max(0, t - 0.05), performanceTime: t ? G.performance.now() : 0 }; }
  resume() {
    if (this.__rc_state === "closed") return Promise.reject(err("InvalidStateError", "The AudioContext is closed"));
    this.__rc_want = true;
    return new Promise(r => { this.__rc_wait.push(r); this.__rc_go(); });
  }
  suspend() {
    if (this.__rc_state === "closed") return Promise.reject(err("InvalidStateError", "The AudioContext is closed"));
    this.__rc_want = false;
    H.audioRun(this.__rc_id, false);
    return new Promise(r => later(() => { r(); if (!this.__rc_want && this.__rc_state !== "closed") this.__rc_to("suspended"); }));
  }
  close() {
    if (this.__rc_state === "closed") return Promise.reject(err("InvalidStateError", "The AudioContext is closed already"));
    this.__rc_end = this.currentTime;
    H.audioClose(this.__rc_id);
    CONTEXTS.delete(this.__rc_id);
    this.__rc_live.clear(); this.__rc_scripts.clear();
    this.__rc_want = false;
    return new Promise(r => later(() => { r(); this.__rc_to("closed"); }));
  }
  createMediaElementSource(mediaElement) { return new MediaElementAudioSourceNode(this, { mediaElement }); }
  createMediaStreamSource(mediaStream) { return new MediaStreamAudioSourceNode(this, { mediaStream }); }
  createMediaStreamDestination() { return new MediaStreamAudioDestinationNode(this); }
}
hide(AudioContext.prototype, {
  go() {
    if (!this.__rc_want || !USER_ACTIVATION.has) return;
    H.audioRun(this.__rc_id, true);
    later(() => { if (!this.__rc_want) return; for (const r of this.__rc_wait.splice(0)) r(); this.__rc_to("running"); });
  },
});
class OfflineAudioContext extends BaseAudioContext {
  constructor(a, length, rate) {
    if (typeof a === "object" && a !== null) [a, length, rate] = [a.numberOfChannels === undefined ? 1 : a.numberOfChannels, a.length, a.sampleRate];
    a = a >>> 0; length = length >>> 0; rate = between(rate, 8000, 192000, "sampleRate");
    if (a < 1 || a > 32 || !length) throw err("NotSupportedError", "Unsupported number of channels or length");
    const id = H.audioContext(rate, a, length);
    if (!id) throw err("NotSupportedError", "Too many AudioContexts");
    super(KEY, id, rate, a);
    hide(this, { len: length, begun: false, stops: new Map(), resume: null });
  }
  get length() { return this.__rc_len; }
  startRendering() {
    if (this.__rc_begun) return Promise.reject(err("InvalidStateError", "Rendering has started already"));
    this.__rc_begun = true;
    return new Promise((yes, no) => {
      const step = () => {
        const at = [...this.__rc_stops.keys()].sort((x, y) => x - y)[0];
        const until = at === undefined ? this.__rc_len : at;
        for (;;) {
          const r = H.audioRender(this.__rc_id, until);
          if (r > 0 || r === 0) this.__rc_tick();
          if (r === 0) { setTimeout(step, 0); return; }
          if (r < 0) break;
        }
        if (at !== undefined && at < this.__rc_len) {
          const r = this.__rc_stops.get(at);
          this.__rc_stops.delete(at);
          this.__rc_resume = () => { this.__rc_resume = null; this.__rc_to("running"); setTimeout(step, 0); };
          this.__rc_to("suspended"); r();
          return;
        }
        this.__rc_tick();
        const b = new AudioBuffer({ numberOfChannels: this.__rc_dest.__rc_max, length: this.__rc_len, sampleRate: this.__rc_rate }, H.audioRendered(this.__rc_id));
        this.__rc_end = this.currentTime;
        H.audioClose(this.__rc_id); CONTEXTS.delete(this.__rc_id);
        yes(b);
        this.__rc_to("closed");
        fire(this, "complete", EVENTS.OfflineAudioCompletionEvent, { renderedBuffer: b });
      };
      later(() => { this.__rc_to("running"); try { step(); } catch (e) { no(e); } });
    });
  }
  suspend(t) {
    const f = Math.ceil(num(t, "suspendTime") * this.__rc_rate / 128) * 128;
    if (t < 0 || f >= this.__rc_len || f < this.currentTime * this.__rc_rate || this.__rc_stops.has(f)) return Promise.reject(err("InvalidStateError", "Cannot suspend at " + t));
    return new Promise(r => this.__rc_stops.set(f, r));
  }
  resume() {
    if (!this.__rc_resume) return Promise.reject(err("InvalidStateError", "The context is not suspended"));
    this.__rc_resume();
    return Promise.resolve();
  }
}
handlers(OfflineAudioContext, ["complete"]);

H.hookAudio = (ctx, failed, length, channels) => {
  if (length === undefined) { const c = CONTEXTS.get(ctx); if (c) c.__rc_tick(); return; }
  const f = DECODING.get(ctx);
  DECODING.delete(ctx);
  if (f) f(failed, length, channels);
};
const ALL = { AudioBuffer, AudioParam, AudioParamMap, AudioNode, AudioDestinationNode, GainNode, DelayNode, BiquadFilterNode, IIRFilterNode, PeriodicWave, AudioScheduledSourceNode,
  OscillatorNode, ConstantSourceNode, AudioBufferSourceNode, PannerNode, AudioListener, StereoPannerNode, ChannelSplitterNode, ChannelMergerNode, ConvolverNode, DynamicsCompressorNode,
  WaveShaperNode, AnalyserNode, MediaElementAudioSourceNode, MediaStreamAudioSourceNode, MediaStreamAudioDestinationNode, ScriptProcessorNode, AudioWorklet, AudioWorkletNode,
  BaseAudioContext, AudioContext, OfflineAudioContext };
for (const [n, C] of Object.entries(ALL)) {
  Object.defineProperty(C.prototype, Symbol.toStringTag, { value: n, configurable: true });
  for (const k of Object.getOwnPropertyNames(C.prototype)) {
    if (k === "constructor" || k.startsWith("__rc_")) continue;
    const d = Object.getOwnPropertyDescriptor(C.prototype, k);
    if (!d.enumerable) { d.enumerable = true; Object.defineProperty(C.prototype, k, d); }
  }
}
// The page got its click or key press.
function activated() { for (const c of CONTEXTS.values()) if (c.__rc_go && c.__rc_state === "suspended") c.__rc_go(); }
return { ALL, activated };
