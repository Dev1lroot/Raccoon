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
function sendTo(s) { if (s.pid) H.mediaTap(s.pid, s.route[0], s.route[1]); }
function route(el, ctx, node) { const s = st(el); s.route = [ctx, node]; sendTo(s); }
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
// Text tracks (captions and subtitles): the track and cue objects, cue
// timing, and <track> elements with WebVTT files. Pages that draw their
// own captions listen for `cuechange`; tracks in "showing" mode are also
// drawn over the video by the browser.
// ---------------------------------------------------------------------------
function trackEvent(type, track) {
  const e = new Event(type);
  Object.defineProperty(e, "track", { value: track, enumerable: true });
  return e;
}

class TextTrackCueList {
  constructor() { this.__rc_l = []; }
  get length() { return this.__rc_l.length; }
  getCueById(id) { return this.__rc_l.find(c => c.id === String(id)) || null; }
  __rc_set(list) {
    const old = this.__rc_l.length;
    this.__rc_l = list;
    for (let i = 0; i < Math.max(old, list.length); i++) { if (i < list.length) this[i] = list[i]; else delete this[i]; }
  }
  [Symbol.iterator]() { return this.__rc_l[Symbol.iterator](); }
}

class TextTrackCue extends EventTarget {
  constructor(startTime, endTime) {
    super();
    if (new.target === TextTrackCue) throw new TypeError("Illegal constructor");
    this.__rc_track = null;
    this.id = "";
    this.startTime = Number(startTime) || 0;
    this.endTime = Number(endTime) || 0;
    this.pauseOnExit = false;
    this.onenter = null;
    this.onexit = null;
  }
  get track() { return this.__rc_track; }
}

class VTTCue extends TextTrackCue {
  constructor(startTime, endTime, text) {
    if (arguments.length < 3) throw new TypeError("VTTCue constructor: At least 3 arguments required");
    super(startTime, endTime);
    this.text = String(text);
    this.region = null;
    this.vertical = "";
    this.snapToLines = true;
    this.line = "auto";
    this.lineAlign = "start";
    this.position = "auto";
    this.positionAlign = "auto";
    this.size = 100;
    this.align = "center";
  }
  getCueAsHTML() {
    const f = G.document.createDocumentFragment();
    f.appendChild(G.document.createTextNode(this.text.replace(/<[^>]*>/g, "")));
    return f;
  }
}

const TRACK_MODES = ["disabled", "hidden", "showing"];
class TextTrack extends EventTarget {
  constructor() {
    super();
    if (!TextTrack.__rc_ok) throw new TypeError("Illegal constructor");
    this.__rc_mode = "disabled";
    this.__rc_cues = new TextTrackCueList();
    this.__rc_active = new TextTrackCueList();
    this.__rc_list = null;
    this.__rc_el = null;
    this.kind = "subtitles"; this.label = ""; this.language = ""; this.id = "";
    this.inBandMetadataTrackDispatchType = "";
    this.oncuechange = null;
  }
  get mode() { return this.__rc_mode; }
  set mode(v) {
    v = String(v);
    if (!TRACK_MODES.includes(v) || v === this.__rc_mode) return;
    this.__rc_mode = v;
    if (this.__rc_el) loadTrackElement(this.__rc_el);
    if (this.__rc_list) {
      const l = this.__rc_list;
      later(() => fire(l, "change"));
      if (l.__rc_media) updateCues(l.__rc_media, true);
    }
  }
  get cues() { return this.__rc_mode === "disabled" ? null : this.__rc_cues; }
  get activeCues() { return this.__rc_mode === "disabled" ? null : this.__rc_active; }
  addCue(cue) {
    if (!(cue instanceof TextTrackCue)) throw new TypeError("TextTrack.addCue: Argument 1 is not a TextTrackCue");
    if (cue.__rc_track && cue.__rc_track !== this) cue.__rc_track.removeCue(cue);
    cue.__rc_track = this;
    const l = this.__rc_cues.__rc_l.filter(c => c !== cue);
    l.push(cue);
    l.sort((a, b) => a.startTime - b.startTime || b.endTime - a.endTime);
    this.__rc_cues.__rc_set(l);
    if (this.__rc_list && this.__rc_list.__rc_media) updateCues(this.__rc_list.__rc_media, true);
  }
  removeCue(cue) {
    const l = this.__rc_cues.__rc_l;
    if (!l.includes(cue)) throw new DOMException("The cue is not in this track", "NotFoundError");
    this.__rc_cues.__rc_set(l.filter(c => c !== cue));
    cue.__rc_track = null;
    if (this.__rc_list && this.__rc_list.__rc_media) updateCues(this.__rc_list.__rc_media, true);
  }
}
TextTrack.__rc_ok = false;
function newTrack(kind, label, language, mode) {
  TextTrack.__rc_ok = true;
  const t = new TextTrack();
  TextTrack.__rc_ok = false;
  const kinds = ["subtitles", "captions", "descriptions", "chapters", "metadata"];
  t.kind = kinds.includes(String(kind)) ? String(kind) : "metadata";
  t.label = label == null ? "" : String(label);
  t.language = language == null ? "" : String(language);
  t.__rc_mode = mode;
  return t;
}

class TextTrackList extends EventTarget {
  constructor() {
    super();
    if (!TextTrackList.__rc_ok) throw new TypeError("Illegal constructor");
    this.__rc_l = []; this.__rc_media = null;
    this.onaddtrack = null; this.onremovetrack = null; this.onchange = null;
  }
  get length() { return this.__rc_l.length; }
  getTrackById(id) { return this.__rc_l.find(t => t.id === String(id)) || null; }
  __rc_add(t) {
    t.__rc_list = this;
    this[this.__rc_l.length] = t;
    this.__rc_l.push(t);
    later(() => this.dispatchEvent(trackEvent("addtrack", t)));
  }
  __rc_remove(t) {
    const i = this.__rc_l.indexOf(t);
    if (i < 0) return;
    this.__rc_l.splice(i, 1);
    for (let k = 0; k <= this.__rc_l.length; k++) { if (k < this.__rc_l.length) this[k] = this.__rc_l[k]; else delete this[k]; }
    t.__rc_list = null;
    later(() => this.dispatchEvent(trackEvent("removetrack", t)));
  }
  [Symbol.iterator]() { return this.__rc_l[Symbol.iterator](); }
}
TextTrackList.__rc_ok = false;
function trackList(el) {
  const s = st(el);
  if (!s.textTracks) {
    TextTrackList.__rc_ok = true;
    s.textTracks = new TextTrackList();
    TextTrackList.__rc_ok = false;
    s.textTracks.__rc_media = el;
  }
  return s.textTracks;
}

// Which cues are active changes as time passes: update activeCues and fire
// enter/exit and cuechange like browsers do.
function updateCues(el, force) {
  const s = st(el);
  if (!s.textTracks || !s.textTracks.length) return;
  const now = el.currentTime;
  let shown = "";
  for (const t of s.textTracks.__rc_l) {
    if (t.__rc_mode === "disabled") {
      if (t.__rc_active.length) t.__rc_active.__rc_set([]);
      continue;
    }
    const before = t.__rc_active.__rc_l;
    const now_ = t.__rc_cues.__rc_l.filter(c => c.startTime <= now && now < c.endTime);
    const same = before.length === now_.length && before.every((c, i) => c === now_[i]);
    if (t.__rc_mode === "showing" && (t.kind === "subtitles" || t.kind === "captions")) {
      for (const c of now_) if (typeof c.text === "string") shown += (shown ? "\n" : "") + c.text.replace(/<[^>]*>/g, "");
    }
    if (same && !force) continue;
    if (same) continue;
    t.__rc_active.__rc_set(now_);
    const exits = before.filter(c => !now_.includes(c)), enters = now_.filter(c => !before.includes(c));
    later(() => {
      for (const c of exits) fire(c, "exit");
      for (const c of enters) fire(c, "enter");
      fire(t, "cuechange");
      if (t.__rc_el) fire(t.__rc_el, "cuechange");
    });
  }
  if (shown !== s.captions) {
    s.captions = shown;
    if (H.mediaCaptions) H.mediaCaptions(el.__rc_id, shown);
  }
}

// WebVTT: enough of the format for subtitles (timings, ids, settings and
// text; regions and styles are skipped).
function parseTime(t) {
  const m = /^(?:(\d+):)?(\d{1,2}):(\d{2})[.,](\d{1,3})$/.exec(t.trim());
  if (!m) return NaN;
  return (+(m[1] || 0)) * 3600 + (+m[2]) * 60 + (+m[3]) + (+m[4].padEnd(3, "0")) / 1000;
}
function parseVtt(text) {
  const cues = [];
  const blocks = String(text).replace(/^﻿/, "").replace(/\r\n?/g, "\n").split(/\n{2,}/);
  for (const b of blocks) {
    const lines = b.split("\n");
    let i = 0;
    if (/^WEBVTT/.test(lines[0]) || /^(NOTE|STYLE|REGION)\b/.test(lines[0])) continue;
    let id = "";
    if (!lines[0].includes("-->")) { id = lines[0]; i = 1; }
    if (!lines[i] || !lines[i].includes("-->")) continue;
    const [a, rest] = lines[i].split("-->");
    const parts = rest.trim().split(/\s+/);
    const start = parseTime(a), end = parseTime(parts[0]);
    if (!isFinite(start) || !isFinite(end)) continue;
    const c = new VTTCue(start, end, lines.slice(i + 1).join("\n"));
    c.id = id;
    for (const kv of parts.slice(1)) {
      const [k, v] = kv.split(":");
      if (k === "align" && v) c.align = v;
      else if (k === "line" && v) c.line = /%$/.test(v) ? v : (isFinite(parseFloat(v)) ? parseFloat(v) : "auto");
      else if (k === "position" && v) c.position = parseFloat(v);
      else if (k === "size" && v) c.size = parseFloat(v);
      else if (k === "vertical" && v) c.vertical = v;
    }
    cues.push(c);
  }
  return cues;
}

// <track>: one TextTrack per element; the file loads once the track is
// not disabled.
const TRACKS = new WeakMap();
function trackOf(el) {
  let t = TRACKS.get(el);
  if (!t) {
    t = newTrack(el.getAttribute("kind") || "subtitles", el.getAttribute("label") || "", el.getAttribute("srclang") || "", "disabled");
    t.id = el.getAttribute("id") || "";
    t.__rc_el = el;
    t.__rc_state = 0;
    TRACKS.set(el, t);
  }
  return t;
}
function loadTrackElement(el) {
  const t = trackOf(el);
  if (t.__rc_mode === "disabled" || t.__rc_state !== 0) return;
  const src = el.getAttribute("src");
  if (!src) { t.__rc_state = 3; later(() => fire(el, "error")); return; }
  t.__rc_state = 1;
  let url;
  try { url = new URL(src, G.document.baseURI).href; } catch (e) { t.__rc_state = 3; return; }
  G.fetch(url, { credentials: el.parentNode && el.parentNode.getAttribute && el.parentNode.getAttribute("crossorigin") === "use-credentials" ? "include" : "same-origin" })
    .then(r => { if (!r.ok) throw new Error("HTTP " + r.status); return r.text(); })
    .then(text => {
      for (const c of parseVtt(text)) t.addCue(c);
      t.__rc_state = 2;
      fire(el, "load");
    })
    .catch(() => { t.__rc_state = 3; fire(el, "error"); });
}
function syncTrackElements(el) {
  const list = trackList(el);
  const els = [...el.children].filter(c => c.localName === "track");
  for (const t of [...list.__rc_l]) if (t.__rc_el && !els.includes(t.__rc_el)) list.__rc_remove(t);
  let defaultUsed = false;
  for (const te of els) {
    const t = trackOf(te);
    if (!list.__rc_l.includes(t)) list.__rc_add(t);
    if (t.__rc_mode === "disabled" && !t.__rc_touched && te.hasAttribute("default") && !defaultUsed &&
        (t.kind === "subtitles" || t.kind === "captions" || t.kind === "metadata" || t.kind === "chapters")) {
      t.__rc_touched = true;
      t.mode = t.kind === "metadata" || t.kind === "chapters" ? "hidden" : "showing";
      if (t.kind === "subtitles" || t.kind === "captions") defaultUsed = true;
    } else if (t.kind === "metadata" || t.kind === "chapters") {
      if (t.__rc_mode === "disabled" && !t.__rc_touched) { t.__rc_touched = true; t.mode = "hidden"; }
    }
  }
}
const TRACK_MEMBERS = {
  get track() { return trackOf(this); },
  get readyState() { return TRACKS.has(this) ? (TRACKS.get(this).__rc_state || 0) : 0; },
  get kind() { const k = (this.getAttribute("kind") || "").toLowerCase(); return ["subtitles", "captions", "descriptions", "chapters", "metadata"].includes(k) ? k : (k ? "metadata" : "subtitles"); },
  set kind(v) { this.setAttribute("kind", String(v)); },
  get src() { const a = this.getAttribute("src"); if (a === null) return ""; try { return new URL(a, G.document.baseURI).href; } catch (e) { return a; } },
  set src(v) { this.setAttribute("src", String(v)); },
  get srclang() { return this.getAttribute("srclang") || ""; },
  set srclang(v) { this.setAttribute("srclang", String(v)); },
  get label() { return this.getAttribute("label") || ""; },
  set label(v) { this.setAttribute("label", String(v)); },
  get default() { return this.hasAttribute("default"); },
  set default(v) { if (v) this.setAttribute("default", ""); else this.removeAttribute("default"); },
};
for (const [k, v] of [["NONE", 0], ["LOADING", 1], ["LOADED", 2], ["ERROR", 3]]) TRACK_MEMBERS[k] = v;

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
  try { syncTrackElements(el); } catch (e) { reportError(e); }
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
    s.pid = H.mediaCreate(el.__rc_id, "", 0);
    s.ms = ms;
    ms.__rc_attach(el, s.pid);
  } else if (blob) {
    s.pid = H.mediaCreate(el.__rc_id, "", 0);
    const i = H.mediaAddSource(s.pid, "file");
    const r = H.mediaAppend(s.pid, i, blob.__rc_b);
    H.mediaEos(s.pid);
    if (r) { mediaFailed(el, 4, r); return; }
  } else if (url && /^https?:/.test(url)) {
    const co = el.getAttribute("crossorigin");
    s.pid = H.mediaCreate(el.__rc_id, url, co === null ? 0 : co.toLowerCase() === "use-credentials" ? 2 : 1);
  } else {
    mediaFailed(el, 4, "Unsupported source");
    return;
  }
  if (!s.pid) { mediaFailed(el, 4, "Cannot load media"); return; }
  if (s.route) sendTo(s);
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
  if (s.textTracks && s.textTracks.length) updateCues(el, false);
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
    // As in Firefox: 0 stops the clock (players do this while buffering);
    // only negative rates (reverse playback) are refused.
    if (v < 0) throw new DOMException("The playback rate is not supported.", "NotSupportedError");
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
  get textTracks() { syncTrackElements(this); return trackList(this); },
  addTextTrack(kind, label, language) {
    const t = newTrack(kind === undefined ? "subtitles" : kind, label, language, "hidden");
    syncTrackElements(this);
    trackList(this).__rc_add(t);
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

if (G.HTMLTrackElement) install(G.HTMLTrackElement, TRACK_MEMBERS);
if (G.HTMLTrackElement) for (const [k, v] of [["NONE", 0], ["LOADING", 1], ["LOADED", 2], ["ERROR", 3]]) Object.defineProperty(G.HTMLTrackElement, k, { value: v, enumerable: true });

const exports = { MediaSource, SourceBuffer, SourceBufferList, TimeRanges, MediaError, TextTrack, TextTrackList, TextTrackCue, TextTrackCueList, VTTCue };
for (const k of Object.keys(exports)) Object.defineProperty(G, k, { value: exports[k], writable: true, configurable: true, enumerable: false });
exports.route = route;
return exports;
