// SPDX-License-Identifier: AGPL-3.0-or-later
// HTMLMediaElement, Media Source Extensions and friends. Evaluated lazily by
// the prelude (as the body of `function (H, P)`) the first time a page uses
// media. Playback itself runs natively; this is the page-facing state
// machine around it.
"use strict";
const { G, wrap, Event, EventTarget, DOMException, BLOB_URLS, Blob, reportError, HTMLMediaElement } = P;
const HTMLVideoElement = P.HTMLVideoElement;

const ST = new WeakMap();
function st(el) {
  let s = ST.get(el);
  if (!s) {
    s = {
      pid: 0, ms: null, ready: 0, net: 0, paused: true, ended: false, seeking: false, time: 0, duration: NaN,
      w: 0, h: 0, error: null, volume: 1, muted: el.hasAttribute("muted"), rate: 1, defaultRate: 1,
      promises: [], srcObject: null, currentSrc: "", textTracks: null, pendingSeek: null,
    };
    ST.set(el, s);
  }
  return s;
}
const later = f => setTimeout(() => { try { f(); } catch (e) { reportError(e); } }, 0);
const fire = (t, type) => t.dispatchEvent(new Event(type));

function settle(s, ok, err) {
  const p = s.promises;
  s.promises = [];
  for (const [res, rej] of p) ok ? res() : rej(err);
}

class TimeRanges {
  constructor(flat) { this.__rc_r = flat || []; }
  get length() { return this.__rc_r.length >> 1; }
  start(i) { if (!(i >= 0 && i < this.length)) throw new DOMException("Index out of range", "IndexSizeError"); return this.__rc_r[2 * i]; }
  end(i) { if (!(i >= 0 && i < this.length)) throw new DOMException("Index out of range", "IndexSizeError"); return this.__rc_r[2 * i + 1]; }
}

class MediaError {
  constructor(code, message) { this.code = code; this.message = message || ""; }
}
["MEDIA_ERR_ABORTED", "MEDIA_ERR_NETWORK", "MEDIA_ERR_DECODE", "MEDIA_ERR_SRC_NOT_SUPPORTED"].forEach((k, i) => { MediaError[k] = i + 1; MediaError.prototype[k] = i + 1; });

// ---------------------------------------------------------------------------
// Media Source Extensions
// ---------------------------------------------------------------------------
class SourceBufferList extends EventTarget {
  constructor() { super(); this.__rc_l = []; this.onaddsourcebuffer = null; this.onremovesourcebuffer = null; }
  get length() { return this.__rc_l.length; }
  __rc_add(sb) { this[this.__rc_l.length] = sb; this.__rc_l.push(sb); later(() => fire(this, "addsourcebuffer")); }
  __rc_remove(sb) {
    const i = this.__rc_l.indexOf(sb);
    if (i < 0) return false;
    this.__rc_l.splice(i, 1);
    for (let k = 0; k <= this.__rc_l.length; k++) { if (k < this.__rc_l.length) this[k] = this.__rc_l[k]; else delete this[k]; }
    later(() => fire(this, "removesourcebuffer"));
    return true;
  }
  [Symbol.iterator]() { return this.__rc_l[Symbol.iterator](); }
}

class SourceBuffer extends EventTarget {
  constructor(ms, idx, type) {
    super();
    this.__rc_ms = ms; this.__rc_idx = idx; this.__rc_type = type; this.__rc_offset = 0;
    this.updating = false; this.mode = "segments";
    this.appendWindowStart = 0; this.appendWindowEnd = Infinity;
    this.onupdatestart = this.onupdate = this.onupdateend = this.onerror = this.onabort = null;
  }
  __rc_check() {
    if (!this.__rc_ms.__rc_pid || !this.__rc_ms.sourceBuffers.__rc_l.includes(this)) throw new DOMException("This SourceBuffer has been removed", "InvalidStateError");
    if (this.updating) throw new DOMException("This SourceBuffer is still processing", "InvalidStateError");
  }
  get timestampOffset() { return this.__rc_offset; }
  set timestampOffset(v) { this.__rc_check(); this.__rc_offset = +v || 0; H.mediaOffset(this.__rc_ms.__rc_pid, this.__rc_idx, this.__rc_offset); }
  get buffered() { return new TimeRanges(this.__rc_ms.__rc_pid ? H.mediaBuffered(this.__rc_ms.__rc_pid, this.__rc_idx) : []); }
  appendBuffer(data) {
    this.__rc_check();
    let u8 = null;
    if (data instanceof ArrayBuffer) u8 = new Uint8Array(data);
    else if (ArrayBuffer.isView(data)) u8 = new Uint8Array(data.buffer, data.byteOffset, data.byteLength);
    if (!u8) throw new TypeError("appendBuffer: argument is not an ArrayBuffer or ArrayBufferView");
    const ms = this.__rc_ms;
    if (ms.__rc_state === "ended") { ms.__rc_state = "open"; later(() => fire(ms, "sourceopen")); }
    const r = H.mediaAppend(ms.__rc_pid, this.__rc_idx, u8);
    if (r === "quota") throw new DOMException("The SourceBuffer is full", "QuotaExceededError");
    this.updating = true;
    later(() => {
      fire(this, "updatestart");
      this.updating = false;
      if (r) {
        fire(this, "error");
        fire(this, "updateend");
        if (ms.__rc_state === "open") ms.endOfStream("decode");
      } else {
        fire(this, "update");
        fire(this, "updateend");
      }
    });
  }
  appendBufferAsync(data) { return new Promise((res, rej) => { try { this.appendBuffer(data); this.addEventListener("updateend", () => res(), { once: true }); } catch (e) { rej(e); } }); }
  remove(start, end) {
    this.__rc_check();
    if (!(start >= 0) || !(end > start)) throw new TypeError("remove: invalid range");
    H.mediaRemove(this.__rc_ms.__rc_pid, this.__rc_idx, +start, +end);
    this.updating = true;
    later(() => { fire(this, "updatestart"); this.updating = false; fire(this, "update"); fire(this, "updateend"); });
  }
  abort() {
    if (!this.__rc_ms.__rc_pid) throw new DOMException("removed", "InvalidStateError");
    H.mediaAbort(this.__rc_ms.__rc_pid, this.__rc_idx);
    if (this.updating) { this.updating = false; fire(this, "abort"); fire(this, "updateend"); }
  }
  changeType(type) {
    if (!MediaSource.isTypeSupported(type)) throw new DOMException("Unsupported type " + type, "NotSupportedError");
    this.__rc_check();
    this.__rc_type = String(type);
  }
}

class MediaSource extends EventTarget {
  constructor() {
    super();
    this.__rc_state = "closed"; this.__rc_pid = 0; this.__rc_el = null; this.__rc_dur = NaN;
    this.sourceBuffers = new SourceBufferList();
    this.activeSourceBuffers = this.sourceBuffers;
    this.onsourceopen = this.onsourceended = this.onsourceclose = null;
  }
  get readyState() { return this.__rc_state; }
  get duration() { return this.__rc_state === "closed" ? NaN : H.mediaDuration(this.__rc_pid); }
  set duration(v) {
    v = Number(v);
    if (isNaN(v) || v < 0) throw new TypeError("Invalid duration");
    if (this.__rc_state !== "open") throw new DOMException("The MediaSource is not open", "InvalidStateError");
    if (this.sourceBuffers.__rc_l.some(b => b.updating)) throw new DOMException("A SourceBuffer is updating", "InvalidStateError");
    H.mediaSetDuration(this.__rc_pid, v);
  }
  addSourceBuffer(type) {
    type = String(type);
    if (!MediaSource.isTypeSupported(type)) throw new DOMException("Unsupported type " + type, "NotSupportedError");
    if (this.__rc_state !== "open") throw new DOMException("The MediaSource is not open", "InvalidStateError");
    const idx = H.mediaAddSource(this.__rc_pid, type);
    if (idx < 0) throw new DOMException("Too many SourceBuffers", "QuotaExceededError");
    const sb = new SourceBuffer(this, idx, type);
    this.sourceBuffers.__rc_add(sb);
    return sb;
  }
  removeSourceBuffer(sb) {
    if (!this.sourceBuffers.__rc_remove(sb)) throw new DOMException("Not a SourceBuffer of this MediaSource", "NotFoundError");
    if (sb.updating) { sb.updating = false; later(() => { fire(sb, "abort"); fire(sb, "updateend"); }); }
  }
  endOfStream(err) {
    if (this.__rc_state !== "open") throw new DOMException("The MediaSource is not open", "InvalidStateError");
    if (this.sourceBuffers.__rc_l.some(b => b.updating)) throw new DOMException("A SourceBuffer is updating", "InvalidStateError");
    this.__rc_state = "ended";
    if (!err) H.mediaEos(this.__rc_pid);
    else if (this.__rc_el) mediaFailed(this.__rc_el, err === "network" ? 2 : 3, "endOfStream(" + err + ")");
    later(() => fire(this, "sourceended"));
  }
  setLiveSeekableRange() {}
  clearLiveSeekableRange() {}
  static isTypeSupported(t) { return H.mediaSupports(String(t), true) !== ""; }
  static get canConstructInDedicatedWorker() { return false; }
  __rc_attach(el, pid) { this.__rc_el = el; this.__rc_pid = pid; this.__rc_state = "open"; later(() => fire(this, "sourceopen")); }
  __rc_detach() {
    if (this.__rc_state === "closed") return;
    this.__rc_state = "closed"; this.__rc_pid = 0; this.__rc_el = null;
    for (const sb of this.sourceBuffers.__rc_l.slice()) this.sourceBuffers.__rc_remove(sb);
    later(() => fire(this, "sourceclose"));
  }
}

// ---------------------------------------------------------------------------
// The element
// ---------------------------------------------------------------------------
function mediaFailed(el, code, msg) {
  const s = st(el);
  s.error = new MediaError(code, msg);
  s.net = code === 4 ? 3 : 1;
  settle(s, false, new DOMException(msg || "Media error", code === 4 ? "NotSupportedError" : "AbortError"));
  later(() => fire(el, "error"));
}

function teardown(el) {
  const s = st(el);
  if (s.pid) H.mediaDestroy(s.pid);
  s.pid = 0;
  if (s.ms) s.ms.__rc_detach();
  s.ms = null;
}

function pickSource(el) {
  const s = st(el);
  if (s.srcObject) return { obj: s.srcObject };
  const attr = el.getAttribute("src");
  if (attr !== null) return { url: attr };
  for (const c of el.querySelectorAll("source")) {
    const t = c.getAttribute("type");
    if (t && !H.mediaSupports(t, false)) continue;
    const u = c.getAttribute("src");
    if (u) return { url: u };
  }
  return null;
}

function loadElement(el) {
  const s = st(el);
  const hadSomething = s.pid || s.ready > 0 || s.net !== 0;
  teardown(el);
  settle(s, false, new DOMException("The play() request was interrupted by a new load request.", "AbortError"));
  if (hadSomething) later(() => fire(el, "emptied"));
  Object.assign(s, { ready: 0, paused: true, ended: false, seeking: false, time: 0, duration: NaN, w: 0, h: 0, error: null, currentSrc: "", pendingSeek: null });
  const src = pickSource(el);
  if (!src || (src.url !== undefined && src.url.trim() === "")) { s.net = src ? 3 : 0; if (src) mediaFailed(el, 4, "Empty src attribute"); return; }
  s.net = 2;
  later(() => fire(el, "loadstart"));
  let ms = null, blob = null, url = null;
  if (src.obj instanceof MediaSource) ms = src.obj;
  else if (src.obj instanceof Blob) blob = src.obj;
  else if (src.url !== undefined) {
    const o = BLOB_URLS.get(src.url);
    if (o instanceof MediaSource) ms = o;
    else if (o instanceof Blob) blob = o;
    else { try { url = new URL(src.url, G.document.baseURI).href; } catch (e) { url = null; } }
    s.currentSrc = url || src.url;
  }
  if (ms) {
    if (ms.__rc_state !== "closed") { mediaFailed(el, 4, "MediaSource already attached"); return; }
    s.pid = H.mediaCreate(el.__rc_id, "");
    s.ms = ms;
    ms.__rc_attach(el, s.pid);
  } else if (blob) {
    s.pid = H.mediaCreate(el.__rc_id, "");
    const i = H.mediaAddSource(s.pid, "file");
    const r = H.mediaAppend(s.pid, i, blob.__rc_b);
    H.mediaEos(s.pid);
    if (r) { mediaFailed(el, 4, r); return; }
  } else if (url && /^https?:/.test(url)) {
    s.pid = H.mediaCreate(el.__rc_id, url);
  } else {
    mediaFailed(el, 4, "Unsupported source");
    return;
  }
  if (!s.pid) { mediaFailed(el, 4, "Cannot load media"); return; }
  H.mediaVolume(s.pid, s.volume, s.muted);
  if (s.rate !== 1) H.mediaRate(s.pid, s.rate);
  H.mediaLoop(s.pid, el.hasAttribute("loop"));
  if (el.hasAttribute("autoplay")) { s.paused = false; H.mediaPlay(s.pid); later(() => fire(el, "play")); }
}

// Called by the browser about every 100 ms per player.
H.hookMediaTick = function (pid, node, events, info) {
  const [time, ready, paused_, seeking_, ended_, duration, w, h] = info;
  const paused = !!paused_, seeking = !!seeking_, ended = !!ended_;
  const el = wrap(node);
  if (!el) return;
  const s = st(el);
  if (s.pid !== pid) {
    if (s.pid) return; // a stale player
    s.pid = pid; s.net = 2;
  }
  Object.assign(s, { time, ready, seeking, ended, duration, w, h });
  if (paused !== s.paused) {
    // Changed natively (ended, or a click on the video).
    s.paused = paused;
  }
  for (const t of events) {
    if (t === "error") {
      const m = H.mediaError(pid);
      const code = parseInt(m, 10) || 3;
      mediaFailed(el, code, m.replace(/^\d+:/, ""));
      continue;
    }
    if (t === "loadedmetadata" && s.pendingSeek !== null) { const p = s.pendingSeek; s.pendingSeek = null; H.mediaSeek(pid, p); s.seeking = true; }
    if (t === "playing") settle(s, true);
    if (t === "ended" || t === "pause") settle(s, false, new DOMException("The play() request was interrupted by a call to pause().", "AbortError"));
    if (t === "canplaythrough") s.net = 1;
    fire(el, t);
  }
};

const MEMBERS = {
  get src() { const a = this.getAttribute("src"); if (a === null) return ""; try { return new URL(a, G.document.baseURI).href; } catch (e) { return a; } },
  set src(v) { this.setAttribute("src", String(v)); loadElement(this); },
  get srcObject() { return st(this).srcObject; },
  set srcObject(v) { st(this).srcObject = v || null; loadElement(this); },
  get currentSrc() { const s = st(this); return s.currentSrc || (s.pid ? this.src : ""); },
  get currentTime() { const s = st(this); if (s.pendingSeek !== null) return s.pendingSeek; return s.pid ? H.mediaTime(s.pid) : s.time; },
  set currentTime(v) {
    v = Number(v);
    if (!isFinite(v)) throw new TypeError("The provided double value is non-finite.");
    const s = st(this);
    if (!s.pid || s.ready === 0) { s.pendingSeek = v; return; }
    H.mediaSeek(s.pid, v);
    s.seeking = true; s.ended = false;
    later(() => { fire(this, "seeking"); fire(this, "timeupdate"); });
  },
  fastSeek(t) { this.currentTime = t; },
  get duration() { const s = st(this); return s.pid && s.ready > 0 ? H.mediaDuration(s.pid) : NaN; },
  get paused() { return st(this).paused; },
  get ended() { return st(this).ended; },
  get seeking() { return st(this).seeking; },
  get readyState() { return st(this).ready; },
  get networkState() { return st(this).net; },
  get error() { return st(this).error; },
  get buffered() { const s = st(this); return new TimeRanges(s.pid ? H.mediaBuffered(s.pid, -1) : []); },
  get seekable() {
    const s = st(this);
    if (!s.pid || s.ready === 0) return new TimeRanges([]);
    const d = H.mediaDuration(s.pid);
    if (isFinite(d)) return new TimeRanges([0, d]);
    return new TimeRanges(H.mediaBuffered(s.pid, -1));
  },
  get played() { return new TimeRanges([]); },
  get volume() { return st(this).volume; },
  set volume(v) {
    v = Number(v);
    if (!(v >= 0 && v <= 1)) throw new DOMException("The volume provided is outside the range [0, 1].", "IndexSizeError");
    const s = st(this);
    if (s.volume === v) return;
    s.volume = v;
    if (s.pid) H.mediaVolume(s.pid, v, s.muted);
    later(() => fire(this, "volumechange"));
  },
  get muted() { return st(this).muted; },
  set muted(v) {
    const s = st(this);
    v = !!v;
    if (s.muted === v) return;
    s.muted = v;
    if (s.pid) H.mediaVolume(s.pid, s.volume, v);
    later(() => fire(this, "volumechange"));
  },
  get defaultMuted() { return this.hasAttribute("muted"); },
  set defaultMuted(v) { if (v) this.setAttribute("muted", ""); else this.removeAttribute("muted"); },
  get playbackRate() { return st(this).rate; },
  set playbackRate(v) {
    v = Number(v);
    if (!isFinite(v)) throw new TypeError("The provided double value is non-finite.");
    if (v < 0.0625 || v > 16) throw new DOMException("The playback rate is not supported.", "NotSupportedError");
    const s = st(this);
    if (s.rate === v) return;
    s.rate = v;
    if (s.pid) H.mediaRate(s.pid, v);
    later(() => fire(this, "ratechange"));
  },
  get defaultPlaybackRate() { return st(this).defaultRate; },
  set defaultPlaybackRate(v) { st(this).defaultRate = Number(v) || 1; },
  get preservesPitch() { return true; },
  set preservesPitch(v) {},
  get autoplay() { return this.hasAttribute("autoplay"); },
  set autoplay(v) { if (v) this.setAttribute("autoplay", ""); else this.removeAttribute("autoplay"); },
  get loop() { return this.hasAttribute("loop"); },
  set loop(v) { if (v) this.setAttribute("loop", ""); else this.removeAttribute("loop"); const s = st(this); if (s.pid) H.mediaLoop(s.pid, !!v); },
  get controls() { return this.hasAttribute("controls"); },
  set controls(v) { if (v) this.setAttribute("controls", ""); else this.removeAttribute("controls"); },
  get controlsList() { return { value: this.getAttribute("controlslist") || "", contains() { return false; }, add() {}, remove() {}, supports() { return false; } }; },
  get preload() { return this.getAttribute("preload") || "metadata"; },
  set preload(v) { this.setAttribute("preload", String(v)); },
  get crossOrigin() { return this.getAttribute("crossorigin"); },
  set crossOrigin(v) { if (v === null) this.removeAttribute("crossorigin"); else this.setAttribute("crossorigin", String(v)); },
  get disableRemotePlayback() { return this.hasAttribute("disableremoteplayback"); },
  set disableRemotePlayback(v) { if (v) this.setAttribute("disableremoteplayback", ""); else this.removeAttribute("disableremoteplayback"); },
  get remote() {
    const r = new EventTarget();
    r.state = "disconnected";
    r.watchAvailability = () => Promise.reject(new DOMException("Remote playback is not supported", "NotSupportedError"));
    r.cancelWatchAvailability = () => Promise.resolve();
    r.prompt = () => Promise.reject(new DOMException("Remote playback is not supported", "NotSupportedError"));
    return r;
  },
  get sinkId() { return ""; },
  setSinkId() { return Promise.resolve(); },
  get mediaKeys() { return null; },
  setMediaKeys(k) { return k ? Promise.reject(new DOMException("Encrypted media is not supported", "NotSupportedError")) : Promise.resolve(); },
  captureStream() { throw new DOMException("captureStream is not supported", "NotSupportedError"); },
  get textTracks() {
    const s = st(this);
    if (!s.textTracks) {
      const l = new EventTarget();
      l.__rc_l = [];
      Object.defineProperty(l, "length", { get() { return this.__rc_l.length; } });
      l.getTrackById = id => l.__rc_l.find(t => t.id === id) || null;
      l[Symbol.iterator] = () => l.__rc_l[Symbol.iterator]();
      l.onaddtrack = l.onremovetrack = l.onchange = null;
      s.textTracks = l;
    }
    return s.textTracks;
  },
  addTextTrack(kind, label, language) {
    const t = new EventTarget();
    Object.assign(t, { kind: kind || "subtitles", label: label || "", language: language || "", id: "", mode: "hidden", cues: [], activeCues: [], oncuechange: null });
    t.addCue = c => { t.cues.push(c); };
    t.removeCue = c => { const i = t.cues.indexOf(c); if (i >= 0) t.cues.splice(i, 1); };
    const l = this.textTracks;
    l[l.__rc_l.length] = t;
    l.__rc_l.push(t);
    later(() => fire(l, "addtrack"));
    return t;
  },
  canPlayType(t) { return H.mediaSupports(String(t), false); },
  load() { loadElement(this); },
  play() {
    const s = st(this);
    if (s.error && s.error.code === 4) return Promise.reject(new DOMException("The element has no supported sources.", "NotSupportedError"));
    if (!s.pid && s.net === 0) loadElement(this);
    const was = s.paused;
    s.paused = false;
    if (s.ended) { s.ended = false; }
    if (s.pid) H.mediaPlay(s.pid);
    return new Promise((res, rej) => {
      s.promises.push([res, rej]);
      if (was) later(() => { fire(this, "play"); if (s.ready >= 3 && !s.paused) { fire(this, "playing"); settle(s, true); } });
      else if (s.ready >= 3) later(() => settle(s, true));
    });
  },
  pause() {
    const s = st(this);
    if (!s.pid && s.net === 0) loadElement(this);
    const was = !s.paused;
    s.paused = true;
    if (s.pid) H.mediaPause(s.pid);
    if (was) {
      settle(s, false, new DOMException("The play() request was interrupted by a call to pause().", "AbortError"));
      later(() => { fire(this, "timeupdate"); fire(this, "pause"); });
    }
  },
};

const VIDEO_MEMBERS = {
  get videoWidth() { return st(this).w; },
  get videoHeight() { return st(this).h; },
  get poster() { const a = this.getAttribute("poster"); if (!a) return ""; try { return new URL(a, G.document.baseURI).href; } catch (e) { return a; } },
  set poster(v) { this.setAttribute("poster", String(v)); },
  get playsInline() { return this.hasAttribute("playsinline"); },
  set playsInline(v) { if (v) this.setAttribute("playsinline", ""); else this.removeAttribute("playsinline"); },
  get disablePictureInPicture() { return true; },
  set disablePictureInPicture(v) {},
  requestPictureInPicture() { return Promise.reject(new DOMException("Picture-in-picture is not supported", "NotSupportedError")); },
  getVideoPlaybackQuality() {
    const s = st(this);
    const [total, dropped] = s.pid ? H.mediaStats(s.pid) : [0, 0];
    return { creationTime: G.performance.now(), totalVideoFrames: total, droppedVideoFrames: dropped, corruptedVideoFrames: 0, totalFrameDelay: 0 };
  },
  requestVideoFrameCallback(cb) {
    return P.requestAnimationFrame(now => {
      const s = st(this);
      cb(now, { presentationTime: now, expectedDisplayTime: now, width: s.w, height: s.h, mediaTime: this.currentTime, presentedFrames: s.pid ? H.mediaStats(s.pid)[0] : 0 });
    });
  },
  cancelVideoFrameCallback(id) { P.cancelAnimationFrame(id); },
};

function install(C, members) {
  for (const k of Object.keys(members)) {
    const d = Object.getOwnPropertyDescriptor(members, k);
    if (d.get || d.set) Object.defineProperty(C.prototype, k, { get: d.get, set: d.set || function () {}, configurable: true, enumerable: true });
    else Object.defineProperty(C.prototype, k, { value: d.value, writable: true, configurable: true, enumerable: true });
  }
}
install(HTMLMediaElement, MEMBERS);
install(HTMLVideoElement, VIDEO_MEMBERS);

const exports = { MediaSource, SourceBuffer, SourceBufferList, TimeRanges, MediaError };
for (const k of Object.keys(exports)) Object.defineProperty(G, k, { value: exports[k], writable: true, configurable: true, enumerable: false });
return exports;
