// SPDX-License-Identifier: AGPL-3.0-or-later
// WebAssembly, loaded when a page first asks for it. Called with (H, P);
// wasm.rs runs the code and knows everything here by number. Returns the
// namespace object.
"use strict";
const { G, Response, markNatives, mayCompile } = P;
const hide = (o, m) => { for (const k of Object.keys(m)) Object.defineProperty(o, "__rc_" + k, { value: m[k], writable: true, configurable: true }); };
const W = {};
Object.defineProperty(W, Symbol.toStringTag, { value: "WebAssembly", configurable: true });
const ERR = { RangeError: G.RangeError, TypeError: G.TypeError };
for (const n of ["CompileError", "LinkError", "RuntimeError"]) {
  const C = ERR[n] = { [n]: function (message, options) {
    const e = Reflect.construct(G.Error, message === undefined ? [] : [message, options], new.target || C);
    return e;
  } }[n];
  Object.setPrototypeOf(C, G.Error);
  C.prototype = Object.create(G.Error.prototype, { constructor: { value: C, writable: true, configurable: true }, name: { value: n, writable: true, configurable: true }, message: { value: "", writable: true, configurable: true } });
  Object.defineProperty(C, "prototype", { writable: false, enumerable: false });
}
H.wasmStart((kind, text) => new (ERR[kind] || G.Error)(text));

function bytes(b, what) {
  if (b instanceof ArrayBuffer || Object.prototype.toString.call(b) === "[object ArrayBuffer]") return new Uint8Array(b);
  if (ArrayBuffer.isView(b)) return new Uint8Array(b.buffer, b.byteOffset, b.byteLength);
  throw new TypeError(what + ": first argument must be an ArrayBuffer or typed array object");
}
// A size or index: [EnforceRange] unsigned long.
function size(v, what) {
  const n = Math.trunc(Number(v));
  if (!(n >= 0 && n <= 4294967295)) throw new TypeError(what + " must be an integer between 0 and 4294967295");
  return n;
}

// References. Numbers stand for them in wasm.rs.
const FUNCS = new Map(), FUNC_ID = new WeakMap();
const VALUES = [], VALUE_ID = new Map();
const isRef = t => t === "funcref" || t === "externref";
function refToJs(t, v) {
  if (v === null) return null;
  return t === "funcref" ? func(v) : VALUES[v];
}
function refToWasm(t, v) {
  if (t === "externref") {
    if (v === null) return null;
    let id = VALUE_ID.get(v);
    if (id === undefined) { id = VALUES.length; VALUES.push(v); VALUE_ID.set(v, id); }
    return id;
  }
  if (v === null || v === undefined) return null;
  const id = typeof v === "function" ? FUNC_ID.get(v) : undefined;
  if (id === undefined) throw new TypeError("can only pass WebAssembly exported functions to funcref");
  return id;
}
const types = s => { const [p, r] = s.split(">"); return [p ? p.split(",") : [], r ? r.split(",") : []]; };
function func(id) {
  let f = FUNCS.get(id);
  if (f) return f;
  const [raw, sig] = H.wasmFunc(id), [params, results] = types(sig);
  f = raw;
  if (params.some(isRef) || results.some(isRef)) {
    f = { [String(id)](...a) {
      const r = raw(...params.map((t, i) => isRef(t) ? refToWasm(t, a[i]) : a[i]));
      return results.length === 1 ? isRef(results[0]) ? refToJs(results[0], r) : r
        : results.length ? r.map((v, i) => isRef(results[i]) ? refToJs(results[i], v) : v) : undefined;
    } }[String(id)];
    Object.defineProperty(f, "length", { value: params.length, configurable: true });
  }
  markNatives({ f });
  FUNCS.set(id, f); FUNC_ID.set(f, id);
  return f;
}
// A page's function as WebAssembly calls it.
function imported(f, sig) {
  const [params, results] = types(sig);
  if (results.length < 2 && !params.some(isRef) && !results.some(isRef)) return (...a) => f(...a);
  return (...a) => {
    const r = f(...a.map((v, i) => isRef(params[i]) ? refToJs(params[i], v) : v));
    if (!results.length) return;
    if (results.length === 1) return isRef(results[0]) ? refToWasm(results[0], r) : r;
    const l = [...r];
    if (l.length !== results.length) throw new TypeError("wrong number of values returned to WebAssembly");
    return l.map((v, i) => isRef(results[i]) ? refToWasm(results[i], v) : v);
  };
}

// Objects made here by number: the same one is always the same object.
const KEY = {};
const known = { memory: new Map(), table: new Map(), global: new Map() };
function wrap(kind, id) {
  if (kind === "function") return func(id);
  let o = known[kind].get(id);
  if (!o) o = new { memory: Memory, table: Table, global: Global }[kind](KEY, id);
  return o;
}
function own(o, kind, id) { hide(o, { w: id }); known[kind].set(id, o); }
const idOf = (o, C) => {
  if (!(o instanceof C) || o.__rc_w === undefined) throw new TypeError("WebAssembly." + C.name + " method called on incompatible receiver");
  return o.__rc_w;
};
function limits(d, what, most) {
  if (d === null || typeof d !== "object") throw new TypeError("first argument must be a " + what + " descriptor");
  if (d.initial === undefined && d.minimum === undefined) throw new TypeError("WebAssembly." + what + ": missing required property 'initial'");
  const min = size(d.initial !== undefined ? d.initial : d.minimum, "initial"), max = d.maximum === undefined ? undefined : size(d.maximum, "maximum");
  if (min > most) throw new RangeError("WebAssembly." + what + ": initial size is too large");
  if (max !== undefined && max < min) throw new RangeError("WebAssembly." + what + ": initial size is larger than the maximum");
  return [min, max === undefined ? undefined : Math.min(max, most)];
}

class Module {
  constructor(source) {
    const b = bytes(source, "WebAssembly.Module");
    mayCompile(m => new ERR.CompileError(m));
    hide(this, { w: H.wasmCompile(b) });
  }
  static exports(m) { return H.wasmExports(idOf(m, Module)).map(([name, kind]) => ({ name, kind })); }
  static imports(m) { return H.wasmImports(idOf(m, Module)).map(([module, name, kind]) => ({ module, name, kind })); }
  static customSections(m, name) {
    if (arguments.length < 2) throw new TypeError("WebAssembly.Module.customSections requires more than one argument");
    return H.wasmCustom(idOf(m, Module), String(name));
  }
}
class Instance {
  constructor(module, imports) {
    const m = idOf(module, Module), want = H.wasmImports(m);
    if (imports !== undefined && (imports === null || typeof imports !== "object" && typeof imports !== "function")) throw new TypeError("second argument must be an object");
    if (want.length && imports === undefined) throw new TypeError("second argument must be an object");
    const given = want.map(([mod, name, kind, type]) => {
      const space = imports[mod];
      if (space === null || typeof space !== "object" && typeof space !== "function") throw new TypeError("import object field '" + mod + "' is not an Object");
      const v = space[name], bad = what => new ERR.LinkError("import object field '" + name + "' is not a " + what);
      if (kind === "function") {
        if (typeof v !== "function") throw bad("Function");
        const id = FUNC_ID.get(v);
        return id === undefined ? imported(v, type) : id;
      }
      if (kind === "global" && !(v instanceof Global)) {
        if (type.startsWith("mut ")) throw bad("WebAssembly.Global");
        if (isRef(type)) return new Global({ value: type }, v).__rc_w;
        if (type === "i64" ? typeof v !== "bigint" : typeof v !== "number") throw bad(type === "i64" ? "BigInt" : "Number");
        return H.wasmGlobal(type, false, v);
      }
      const C = { memory: Memory, table: Table, global: Global }[kind];
      if (!(v instanceof C)) throw bad("WebAssembly." + C.name);
      return v.__rc_w;
    });
    const ids = H.wasmInstantiate(m, given), out = Object.create(null);
    H.wasmExports(m).forEach(([name, kind], i) => { Object.defineProperty(out, name, { value: wrap(kind, ids[i]), enumerable: true }); });
    hide(this, { exports: Object.freeze(out) });
  }
  get exports() { return this.__rc_exports; }
}
class Memory {
  constructor(d, id) {
    if (d === KEY) return void own(this, "memory", id);
    const [min, max] = limits(d, "Memory", 65536);
    // Threads would need shared memory between pages and workers.
    if (d.shared) throw new TypeError("WebAssembly.Memory: shared memory is not supported");
    own(this, "memory", H.wasmMemory(min, max));
  }
  get buffer() { return H.wasmBuffer(idOf(this, Memory)); }
  grow(by) { return H.wasmGrow(idOf(this, Memory), size(by, "delta")); }
}
class Table {
  constructor(d, v) {
    if (d === KEY) { hide(this, { t: H.wasmTableInfo(v)[1] ? "externref" : "funcref" }); return void own(this, "table", v); }
    const [min, max] = limits(d, "Table", 10000000);
    if (d.element !== "anyfunc" && d.element !== "externref") throw new TypeError("WebAssembly.Table: 'element' must be \"anyfunc\" or \"externref\"");
    const t = d.element === "externref" ? "externref" : "funcref";
    hide(this, { t });
    own(this, "table", H.wasmTable(t, min, max, refToWasm(t, arguments.length < 2 && t === "funcref" ? null : v)));
  }
  get length() { return H.wasmTableInfo(idOf(this, Table))[0]; }
  get(i) { return refToJs(this.__rc_t, H.wasmTableGet(idOf(this, Table), size(i, "index"))); }
  set(i, v) { H.wasmTableSet(idOf(this, Table), size(i, "index"), refToWasm(this.__rc_t, v)); }
  grow(by, v) { return H.wasmTableGrow(idOf(this, Table), size(by, "delta"), refToWasm(this.__rc_t, v)); }
}
class Global {
  constructor(d, v) {
    if (d === KEY) { const [t, m] = H.wasmGlobalInfo(v); hide(this, { t, m }); return void own(this, "global", v); }
    if (d === null || typeof d !== "object") throw new TypeError("first argument must be a Global descriptor");
    const t = d.value === "anyfunc" ? "funcref" : String(d.value), m = !!d.mutable;
    if (!/^(i32|i64|f32|f64|funcref|externref)$/.test(t)) throw new TypeError("WebAssembly.Global: bad value type");
    if (v === undefined && t !== "externref") v = t === "i64" ? 0n : isRef(t) ? null : 0;
    hide(this, { t, m });
    own(this, "global", H.wasmGlobal(t, m, isRef(t) ? refToWasm(t, v) : v));
  }
  get value() { const v = H.wasmGlobalGet(idOf(this, Global)); return isRef(this.__rc_t) ? refToJs(this.__rc_t, v) : v; }
  set value(v) {
    const id = idOf(this, Global);
    if (!this.__rc_m) throw new TypeError("can't set value of immutable global");
    H.wasmGlobalSet(id, isRef(this.__rc_t) ? refToWasm(this.__rc_t, v) : v);
  }
  valueOf() { return this.value; }
}

async function fetched(source) {
  const r = await source;
  if (!(r instanceof Response)) throw new TypeError("WebAssembly: expected a Response or a Promise of one");
  if (!r.ok) throw new TypeError("WebAssembly: the HTTP status is not OK");
  if ((r.headers.get("content-type") || "").split(";")[0].trim().toLowerCase() !== "application/wasm") throw new TypeError("WebAssembly: Response has unsupported MIME type");
  return r.arrayBuffer();
}
// The bytes are taken now: the page may change them while it waits.
const start = b => bytes(b, "WebAssembly.compile").slice();
const API = {
  validate(b) { return H.wasmValidate(bytes(b, "WebAssembly.validate")); },
  async compile(b) { b = start(b); await null; return new Module(b); },
  async instantiate(b, imports) {
    if (b instanceof Module) { await null; return new Instance(b, imports); }
    b = start(b); await null;
    const module = new Module(b), instance = new Instance(module, imports);
    return { module, instance };
  },
  async compileStreaming(r) { return new Module(await fetched(r)); },
  async instantiateStreaming(r, imports) {
    const module = new Module(await fetched(r));
    return { module, instance: new Instance(module, imports) };
  },
};
for (const k of Object.keys(API)) Object.defineProperty(W, k, { value: API[k], writable: true, configurable: true, enumerable: true });
for (const C of [Module, Instance, Memory, Table, Global, ERR.CompileError, ERR.LinkError, ERR.RuntimeError]) {
  Object.defineProperty(W, C.name, { value: C, writable: true, configurable: true });
  if (C.prototype instanceof G.Error) { markNatives({ C }); continue; }
  Object.defineProperty(C.prototype, Symbol.toStringTag, { value: "WebAssembly." + C.name, configurable: true });
  for (const n of Object.getOwnPropertyNames(C.prototype)) if (n !== "constructor") Object.defineProperty(C.prototype, n, { enumerable: true });
  markNatives({ C }); markNatives(C); markNatives(C.prototype);
}
markNatives(W);
return W;
