// SPDX-License-Identifier: AGPL-3.0-or-later
// IndexedDB. Evaluated lazily by the prelude (as the body of
// `function (H, P)`) the first time a page touches `indexedDB` or one of its
// interfaces; it fills in the interface shells the prelude made.
//
// An open database lives in memory, shared by the connections of this page.
// A transaction that changed object stores hands them back, serialized, to
// the browser (app/src/idb.rs) when it commits; other tabs see the change the
// next time they start a transaction.
"use strict";
const { G, Event, DOMException, reportError, EVENT_PARENT, structuredClone, setTimeout, I, Blob, File } = P;
const { IDBFactory, IDBDatabase, IDBRequest, IDBOpenDBRequest, IDBTransaction, IDBObjectStore, IDBIndex, IDBCursor,
  IDBCursorWithValue, IDBKeyRange, IDBVersionChangeEvent, DOMStringList } = I;

const S = new WeakMap(); // page-facing object → internal state
const st = o => S.get(o);
const make = (C, state) => { const o = Object.create(C.prototype); S.set(o, state); return o; };

const MSG = {
  DataError: "Data provided to an operation does not meet requirements.",
  ConstraintError: "A mutation operation in the transaction failed because a constraint was not satisfied.",
  NotFoundError: "The operation failed because the requested database object could not be found.",
  InvalidStateError: "A mutation operation was attempted on a database that did not allow mutations.",
  ReadOnlyError: "A mutation operation was attempted in a READ_ONLY transaction.",
  TransactionInactiveError: "A request was placed against a transaction which is currently not active, or which is finished.",
  AbortError: "The transaction was aborted, so the request cannot be fulfilled.",
  VersionError: "The operation failed because the stored database is a higher version than the version requested.",
  QuotaExceededError: "The current transaction exceeded its quota limitations.",
  InvalidAccessError: "A request was made with an invalid parameter.",
  SecurityError: "The operation is insecure.",
  UnknownError: "The operation failed for reasons unrelated to the database itself and not covered by any other error code.",
};
// Firefox gives IndexedDB DOMExceptions no "Interface.method: " prefix.
const err = name => new DOMException(MSG[name], name);

// ---------------------------------------------------------------------------
// Keys
// ---------------------------------------------------------------------------
const isBinary = v => v instanceof ArrayBuffer || ArrayBuffer.isView(v);
// Returns the key for a value, or undefined when it is not a valid key.
function toKey(v, seen) {
  if (typeof v === "number") return Number.isNaN(v) ? undefined : v;
  if (typeof v === "string") return v;
  if (v instanceof Date) { const t = v.getTime(); return Number.isNaN(t) ? undefined : new Date(t); }
  if (isBinary(v)) {
    const u = v instanceof ArrayBuffer ? new Uint8Array(v) : new Uint8Array(v.buffer, v.byteOffset, v.byteLength);
    return u.slice().buffer;
  }
  if (Array.isArray(v)) {
    seen = seen || new Set();
    if (seen.has(v)) return undefined;
    seen.add(v);
    const out = [];
    for (let i = 0; i < v.length; i++) {
      if (!(i in v)) return undefined;
      const k = toKey(v[i], seen);
      if (k === undefined) return undefined;
      out.push(k);
    }
    seen.delete(v);
    return out;
  }
  return undefined;
}
const rank = k => typeof k === "number" ? 0 : k instanceof Date ? 1 : typeof k === "string" ? 2 : k instanceof ArrayBuffer ? 3 : 4;
function cmp(a, b) {
  const ra = rank(a), rb = rank(b);
  if (ra !== rb) return ra < rb ? -1 : 1;
  switch (ra) {
    case 0: case 2: return a < b ? -1 : a > b ? 1 : 0;
    case 1: { const x = a.getTime(), y = b.getTime(); return x < y ? -1 : x > y ? 1 : 0; }
    case 3: {
      const x = new Uint8Array(a), y = new Uint8Array(b), n = Math.min(x.length, y.length);
      for (let i = 0; i < n; i++) if (x[i] !== y[i]) return x[i] < y[i] ? -1 : 1;
      return x.length < y.length ? -1 : x.length > y.length ? 1 : 0;
    }
    default: {
      const n = Math.min(a.length, b.length);
      for (let i = 0; i < n; i++) { const c = cmp(a[i], b[i]); if (c) return c; }
      return a.length < b.length ? -1 : a.length > b.length ? 1 : 0;
    }
  }
}
// A copy of a key for the page.
const keyOut = k => k instanceof Date ? new Date(k.getTime()) : k instanceof ArrayBuffer ? k.slice(0) : Array.isArray(k) ? k.map(keyOut) : k;
function needKey(v, where) { const k = toKey(v); if (k === undefined) throw err("DataError", where); return k; }

// Key paths.
function validKeyPath(p) {
  const ident = s => s === "" || s.split(".").every(x => /^[\p{ID_Start}$_][\p{ID_Continue}$‌‍]*$/u.test(x));
  if (typeof p === "string") return ident(p);
  return Array.isArray(p) && p.length > 0 && p.every(x => typeof x === "string" && ident(x));
}
function evalPath(value, path) {
  if (Array.isArray(path)) {
    const out = [];
    for (const p of path) { const v = evalPath(value, p); if (v === undefined) return undefined; out.push(v); }
    return out;
  }
  if (path === "") return value;
  let v = value;
  for (const part of path.split(".")) {
    if (typeof v === "string" && part === "length") v = v.length;
    else if (Array.isArray(v) && part === "length") v = v.length;
    else if (v instanceof Blob && (part === "size" || part === "type")) v = v[part];
    else if (v instanceof File && (part === "name" || part === "lastModified")) v = v[part];
    else if (v !== null && typeof v === "object" && Object.prototype.hasOwnProperty.call(v, part)) v = v[part];
    else return undefined;
  }
  return v;
}
// Whether a generated key can be stored at `path` in `value`.
function canInject(value, path) {
  const parts = path.split(".");
  let v = value;
  for (let i = 0; i < parts.length - 1; i++) {
    if (v === null || typeof v !== "object") return false;
    if (!Object.prototype.hasOwnProperty.call(v, parts[i])) return true;
    v = v[parts[i]];
  }
  return v !== null && typeof v === "object";
}
function inject(value, path, key) {
  const parts = path.split(".");
  let v = value;
  for (let i = 0; i < parts.length - 1; i++) {
    if (!Object.prototype.hasOwnProperty.call(v, parts[i])) v[parts[i]] = {};
    v = v[parts[i]];
  }
  v[parts[parts.length - 1]] = key;
}

// Ranges, internally { lower, upper, lowerOpen, upperOpen } with undefined for unbounded.
function inRange(r, k) {
  if (r.lower !== undefined) { const c = cmp(r.lower, k); if (c > 0 || (c === 0 && r.lowerOpen)) return false; }
  if (r.upper !== undefined) { const c = cmp(r.upper, k); if (c < 0 || (c === 0 && r.upperOpen)) return false; }
  return true;
}
// A query (key, IDBKeyRange, undefined or null) as a range.
function toRange(q, where, nullAll) {
  if (q instanceof IDBKeyRange) return st(q);
  if (q === undefined || (q === null && nullAll !== false)) return { lower: undefined, upper: undefined, lowerOpen: false, upperOpen: false };
  const k = needKey(q, where);
  return { lower: k, upper: k, lowerOpen: false, upperOpen: false };
}

// ---------------------------------------------------------------------------
// Sorted record lists
// ---------------------------------------------------------------------------
// First index with list[i].k >= k (or, with `after`, > k).
function lowerBound(list, k, after) {
  let lo = 0, hi = list.length;
  while (lo < hi) { const m = (lo + hi) >> 1; const c = cmp(list[m].k, k); if (c < 0 || (after && c === 0)) lo = m + 1; else hi = m; }
  return lo;
}
// Same for index entries ordered by (k, p).
function lowerBound2(list, k, p, after) {
  let lo = 0, hi = list.length;
  while (lo < hi) {
    const m = (lo + hi) >> 1;
    let c = cmp(list[m].k, k);
    if (c === 0 && p !== undefined) c = cmp(list[m].p, p);
    if (c < 0 || (after && c === 0)) lo = m + 1; else hi = m;
  }
  return lo;
}
// The records of `list` (sorted by .k) inside range `r`, as [start, end).
function span(list, r, two) {
  const lb = two ? (k, after) => lowerBound2(list, k, undefined, after) : (k, after) => lowerBound(list, k, after);
  const start = r.lower === undefined ? 0 : lb(r.lower, r.lowerOpen);
  let end = list.length;
  if (r.upper !== undefined) end = lb(r.upper, !r.upperOpen);
  return [start, Math.max(start, end)];
}

// ---------------------------------------------------------------------------
// Serialization (what app/src/idb.rs keeps)
// ---------------------------------------------------------------------------
function b64(u8) { let s = ""; for (let i = 0; i < u8.length; i += 0x8000) s += String.fromCharCode.apply(null, u8.subarray(i, i + 0x8000)); return G.btoa(s); }
function unb64(s) { const b = G.atob(s), u = new Uint8Array(b.length); for (let i = 0; i < b.length; i++) u[i] = b.charCodeAt(i); return u; }
const VIEWS = { Int8Array, Uint8Array, Uint8ClampedArray, Int16Array, Uint16Array, Int32Array, Uint32Array, Float32Array, Float64Array, BigInt64Array, BigUint64Array, DataView };
function enc(v, ids) {
  switch (typeof v) {
    case "string": case "boolean": return v;
    case "undefined": return ["u"];
    case "bigint": return ["bi", String(v)];
    case "number": return Number.isFinite(v) && !Object.is(v, -0) ? v : ["n", Object.is(v, -0) ? "-0" : String(v)];
  }
  if (v === null) return null;
  if (ids.has(v)) return ["@", ids.get(v)];
  ids.set(v, ids.size);
  if (Array.isArray(v)) {
    const items = [], extra = {};
    for (let i = 0; i < v.length; i++) items.push(i in v ? enc(v[i], ids) : ["h"]);
    let more = false;
    for (const k of Object.keys(v)) if (!(String(k >>> 0) === k && (k >>> 0) < v.length)) { extra[k] = enc(v[k], ids); more = true; }
    return more ? ["a", items, extra] : ["a", items];
  }
  if (v instanceof Date) return ["d", v.getTime()];
  if (v instanceof RegExp) return ["r", v.source, v.flags];
  if (v instanceof ArrayBuffer) return ["ab", b64(new Uint8Array(v))];
  if (ArrayBuffer.isView(v)) return ["t", v.constructor.name, b64(new Uint8Array(v.buffer, v.byteOffset, v.byteLength))];
  if (v instanceof Map) return ["m", [...v].map(([k, x]) => [enc(k, ids), enc(x, ids)])];
  if (v instanceof Set) return ["s", [...v].map(x => enc(x, ids))];
  if (v instanceof File) return ["f", v.type, b64(v.__rc_b), v.name, v.lastModified];
  if (v instanceof Blob) return ["b", v.type, b64(v.__rc_b)];
  if (v instanceof Error) return ["e", v.name, v.message];
  if (v instanceof Boolean) return ["B", v.valueOf()];
  if (v instanceof Number) return ["N", enc(v.valueOf(), ids)];
  if (v instanceof String) return ["S", v.valueOf()];
  const o = {};
  for (const k of Object.keys(v)) o[k] = enc(v[k], ids);
  return ["o", o];
}
function dec(x, objs) {
  if (x === null || typeof x !== "object") return x;
  const t = x[0];
  const keep = o => (objs.push(o), o);
  switch (t) {
    case "u": return undefined;
    case "bi": return BigInt(x[1]);
    case "n": return x[1] === "-0" ? -0 : Number(x[1]);
    case "@": return objs[x[1]];
    case "a": {
      const a = keep([]);
      a.length = x[1].length;
      x[1].forEach((e, i) => { if (!(Array.isArray(e) && e[0] === "h")) a[i] = dec(e, objs); });
      if (x[2]) for (const k of Object.keys(x[2])) a[k] = dec(x[2][k], objs);
      return a;
    }
    case "d": return keep(new Date(x[1] === null ? NaN : x[1]));
    case "r": return keep(new RegExp(x[1], x[2]));
    case "ab": return keep(unb64(x[1]).buffer);
    case "t": { const u = unb64(x[2]); const C = VIEWS[x[1]] || Uint8Array; return keep(C === DataView ? new DataView(u.buffer) : new C(u.buffer, 0, u.byteLength / (C.BYTES_PER_ELEMENT || 1))); }
    case "m": { const m = keep(new Map()); for (const [k, v] of x[1]) m.set(dec(k, objs), dec(v, objs)); return m; }
    case "s": { const s = keep(new Set()); for (const v of x[1]) s.add(dec(v, objs)); return s; }
    case "f": { const f = keep(new File([unb64(x[2])], x[3], { type: x[1] })); try { Object.defineProperty(f, "lastModified", { value: x[4], configurable: true }); } catch (e) {} return f; }
    case "b": return keep(new Blob([unb64(x[2])], { type: x[1] }));
    case "e": { const C = G[x[1]] && G[x[1]].prototype instanceof Error ? G[x[1]] : Error; return keep(new C(x[2])); }
    case "B": return keep(new Boolean(x[1]));
    case "N": return keep(new Number(dec(x[1], objs)));
    case "S": return keep(new String(x[1]));
    case "o": { const o = keep({}); for (const k of Object.keys(x[1])) o[k] = dec(x[1][k], objs); return o; }
  }
  return undefined;
}
const encRecords = recs => JSON.stringify(recs.map(r => [enc(r.k, new Map()), enc(r.v, new Map())]));
const decRecords = list => list.map(([k, v]) => ({ k: dec(k, []), v: dec(v, []) }));

// ---------------------------------------------------------------------------
// Databases in memory
// ---------------------------------------------------------------------------
// name → { name, version, generation, stores: Map(name → store), conns: Set, exists }
const DBS = new Map();
const origin = () => H.idbOrigin();

function newStore(name, keyPath, autoIncrement) {
  return { name, keyPath, autoIncrement, current: 1, recs: [], indexes: new Map(), deleted: false };
}
function indexKeys(ix, value) {
  const v = evalPath(value, ix.keyPath);
  if (v === undefined) return [];
  if (ix.multiEntry && !Array.isArray(ix.keyPath) && Array.isArray(v)) {
    const out = [];
    for (const e of v) { const k = toKey(e); if (k !== undefined && !out.some(o => cmp(o, k) === 0)) out.push(k); }
    return out;
  }
  const k = toKey(v);
  return k === undefined ? [] : [k];
}
function buildIndex(store, ix) {
  ix.entries = [];
  for (const r of store.recs) for (const k of indexKeys(ix, r.v)) ix.entries.push({ k, p: r.k });
  ix.entries.sort((a, b) => cmp(a.k, b.k) || cmp(a.p, b.p));
}
function loadDb(name) {
  const json = H.idbLoad(origin(), name);
  const db = { name, version: 0, generation: -1, stores: new Map(), conns: new Set(), exists: false };
  if (json !== null) {
    const d = JSON.parse(json);
    db.version = d.version; db.generation = d.generation; db.exists = true;
    for (const m of d.meta) {
      const s = newStore(m.name, m.keyPath, m.autoIncrement);
      s.current = m.current;
      s.recs = decRecords(d.stores[m.name] || []);
      for (const i of m.indexes) { const ix = { name: i.name, keyPath: i.keyPath, unique: i.unique, multiEntry: i.multiEntry, entries: [], deleted: false }; buildIndex(s, ix); s.indexes.set(i.name, ix); }
      db.stores.set(m.name, s);
    }
  }
  return db;
}
function getDb(name) {
  let db = DBS.get(name);
  if (!db) { db = loadDb(name); DBS.set(name, db); }
  return db;
}
// Picks up writes from other tabs before a transaction starts.
function refresh(db) {
  if (db.active) return db;
  const g = H.idbGeneration(origin(), db.name);
  if (g === db.generation) return db;
  const fresh = loadDb(db.name);
  db.version = fresh.version; db.generation = fresh.generation; db.stores = fresh.stores; db.exists = fresh.exists;
  return db;
}
const meta = db => JSON.stringify([...db.stores.values()].map(s => ({
  name: s.name, keyPath: s.keyPath, autoIncrement: s.autoIncrement, current: s.current,
  indexes: [...s.indexes.values()].map(i => ({ name: i.name, keyPath: i.keyPath, unique: i.unique, multiEntry: i.multiEntry })),
})));

// ---------------------------------------------------------------------------
// Event plumbing
// ---------------------------------------------------------------------------
function fire(target, type, init, C) {
  const ev = new (C || Event)(type, init);
  ev.__rc_trusted = true;
  try { target.dispatchEvent(ev); } catch (e) { reportError(e); }
  return ev;
}
function stringList(names) {
  const sorted = [...names].sort((a, b) => a < b ? -1 : a > b ? 1 : 0);
  const l = make(DOMStringList, { items: sorted });
  sorted.forEach((n, i) => Object.defineProperty(l, i, { value: n, enumerable: true, configurable: true }));
  return l;
}

// ---------------------------------------------------------------------------
// Requests and transactions
// ---------------------------------------------------------------------------
function newRequest(source, tx, C) {
  const r = make(C || IDBRequest, { source, tx, done: false, result: undefined, error: null });
  if (tx) EVENT_PARENT.set(r, tx.pub);
  return r;
}
function newTransaction(conn, names, mode) {
  const tx = { conn, db: conn.db, names, mode, state: "active", queue: [], error: null, stores: new Map(), snap: new Map(),
    upgrade: null, scheduled: false, pub: null, started: false, durability: "default" };
  tx.pub = make(IDBTransaction, tx);
  EVENT_PARENT.set(tx.pub, conn.pub);
  conn.txs.add(tx);
  // Even a transaction with no requests completes.
  schedule(tx);
  return tx;
}
function schedule(tx) {
  if (tx.scheduled) return;
  tx.scheduled = true;
  setTimeout(() => { tx.scheduled = false; step(tx); }, 0);
}
function checkActive(tx, where) {
  if (tx.state !== "active") throw err("TransactionInactiveError", where);
}
function checkWrite(tx, where) {
  checkActive(tx, where);
  if (tx.mode === "readonly") throw err("ReadOnlyError", where);
}
// Saves a store's state before the first change, for abort.
function touch(tx, s) {
  if (tx.mode === "versionchange" || tx.snap.has(s)) return;
  tx.snap.set(s, { recs: s.recs.slice(), current: s.current, idx: new Map([...s.indexes].map(([n, i]) => [n, i.entries.slice()])) });
}
function queue(tx, req, op) {
  st(req).op = op;
  st(req).done = false;
  tx.queue.push(req);
  schedule(tx);
  return req;
}
// One request per task: its success or error event, then (in a later task,
// after the page's promise callbacks ran) the next request or the commit.
function step(tx) {
  if (tx.state === "finished") return;
  tx.started = true;
  tx.db.active = true;
  if (tx.state === "inactive") tx.state = "active";
  const req = tx.queue.shift();
  if (!req) { commit(tx); return; }
  const r = st(req);
  let ok = true, result;
  try { result = r.op(); } catch (e) { ok = false; result = e; }
  r.done = true;
  if (ok) {
    r.result = result; r.error = null;
    fire(req, "success");
  } else {
    r.result = undefined; r.error = result;
    const ev = fire(req, "error", { bubbles: true, cancelable: true });
    if (!ev.defaultPrevented && tx.state !== "finished") { abort(tx, result); return; }
  }
  if (tx.state !== "finished") schedule(tx);
}
function commit(tx) {
  const db = tx.db;
  if (tx.mode !== "readonly") {
    const changed = [], data = [], deleted = [];
    const touched = tx.mode === "versionchange" ? [...tx.upgrade.touched] : [...tx.snap.keys()].map(s => s.name);
    for (const name of new Set(touched)) {
      const s = db.stores.get(name);
      if (s) { changed.push(name); data.push(encRecords(s.recs)); } else deleted.push(name);
    }
    if (changed.length || deleted.length || tx.mode === "versionchange") {
      const g = H.idbSave(origin(), db.name, db.version, meta(db), changed, data, deleted);
      if (g < 0) { abort(tx, err("QuotaExceededError")); return; }
      db.generation = g; db.exists = true;
    }
  }
  tx.state = "finished";
  finish(tx);
  fire(tx.pub, "complete");
  if (tx.upgrade) tx.upgrade.done(true);
}
function finish(tx) {
  tx.conn.txs.delete(tx);
  if (![...tx.db.conns].some(c => c.txs.size)) tx.db.active = false;
  if (tx.conn.closePending && !tx.conn.txs.size) tx.conn.closed = true;
}
function abort(tx, error) {
  if (tx.state === "finished") return;
  const db = tx.db;
  if (tx.mode === "versionchange") {
    const u = tx.upgrade;
    db.stores = u.stores; db.version = u.oldVersion;
    for (const [s, saved] of u.saved) { s.name = saved.name; s.recs = saved.recs; s.current = saved.current; s.indexes = saved.indexes; s.deleted = false; }
    for (const [ix, saved] of u.savedIdx) { ix.name = saved.name; ix.entries = saved.entries; ix.deleted = false; }
  } else {
    for (const [s, saved] of tx.snap) {
      s.recs = saved.recs; s.current = saved.current;
      for (const [n, e] of saved.idx) { const ix = s.indexes.get(n); if (ix) ix.entries = e; }
    }
  }
  tx.error = error || null;
  tx.state = "finished";
  const pending = tx.queue.splice(0);
  finish(tx);
  // The page hears about it in a later task.
  setTimeout(() => {
    for (const req of pending) {
      const r = st(req);
      r.done = true; r.result = undefined; r.error = err("AbortError");
      fire(req, "error", { bubbles: true, cancelable: true });
    }
    fire(tx.pub, "abort", { bubbles: true });
    if (tx.upgrade) tx.upgrade.done(false);
  }, 0);
}

// ---------------------------------------------------------------------------
// Object store and index operations
// ---------------------------------------------------------------------------
function storeOf(h, where) {
  const s = st(h);
  if (s.store.deleted || (s.index && s.index.deleted)) throw new DOMException("The operation failed because the requested database object could not be found.", "InvalidStateError");
  return s;
}
function putRecord(store, value, key, noOverwrite) {
  if (store.keyPath !== null) {
    const k = evalPath(value, store.keyPath);
    if (k === undefined) {
      key = store.current;
      if (key > 9007199254740992) throw err("ConstraintError");
      inject(value, store.keyPath, key);
    } else key = toKey(k);
  } else if (key === undefined) {
    key = store.current;
    if (key > 9007199254740992) throw err("ConstraintError");
  }
  if (store.autoIncrement && typeof key === "number" && key >= store.current) store.current = Math.floor(key) + 1;
  const i = lowerBound(store.recs, key);
  const exists = i < store.recs.length && cmp(store.recs[i].k, key) === 0;
  if (exists && noOverwrite) throw err("ConstraintError");
  // Unique indexes.
  const keys = new Map();
  for (const ix of store.indexes.values()) {
    const ks = indexKeys(ix, value);
    keys.set(ix, ks);
    if (!ix.unique) continue;
    for (const k of ks) {
      const j = lowerBound2(ix.entries, k);
      if (j < ix.entries.length && cmp(ix.entries[j].k, k) === 0 && cmp(ix.entries[j].p, key) !== 0) throw err("ConstraintError");
    }
  }
  if (exists) removeFromIndexes(store, store.recs[i]);
  const rec = { k: key, v: value };
  if (exists) store.recs[i] = rec; else store.recs.splice(i, 0, rec);
  for (const [ix, ks] of keys) for (const k of ks) ix.entries.splice(lowerBound2(ix.entries, k, key), 0, { k, p: key });
  return key;
}
function removeFromIndexes(store, rec) {
  for (const ix of store.indexes.values()) {
    for (const k of indexKeys(ix, rec.v)) {
      const j = lowerBound2(ix.entries, k, rec.k);
      if (j < ix.entries.length && cmp(ix.entries[j].k, k) === 0 && cmp(ix.entries[j].p, rec.k) === 0) ix.entries.splice(j, 1);
    }
  }
}
function deleteRange(store, r) {
  const [a, b] = span(store.recs, r);
  for (let i = a; i < b; i++) removeFromIndexes(store, store.recs[i]);
  store.recs.splice(a, b - a);
}
// Records (store) or entries (index) inside a range, in key order.
function select(s, r, count) {
  const list = s.index ? s.index.entries : s.store.recs;
  const [a, b] = span(list, r, !!s.index);
  const end = count ? Math.min(b, a + count) : b;
  return list.slice(a, end);
}
function valueOf(s, e) {
  if (!s.index) return e.v;
  const i = lowerBound(s.store.recs, e.p);
  return s.store.recs[i].v;
}

// ---------------------------------------------------------------------------
// Cursors
// ---------------------------------------------------------------------------
function openCursor(h, query, direction, withValue, where) {
  const s = storeOf(h, where);
  checkActive(s.tx, where);
  const r = toRange(query, where);
  direction = direction === undefined ? "next" : String(direction);
  if (!["next", "nextunique", "prev", "prevunique"].includes(direction))
    throw new TypeError(where + ": '" + direction + "' (value of argument 2) is not a valid value for enumeration IDBCursorDirection.");
  const c = { source: h, s, range: r, direction, withValue, key: undefined, primaryKey: undefined, value: undefined, gotValue: false, req: null, pos: null, ppos: null };
  c.pub = make(withValue ? IDBCursorWithValue : IDBCursor, c);
  const req = newRequest(h, s.tx);
  c.req = req;
  return queue(s.tx, req, () => iterate(c, undefined, undefined, 1));
}
// Moves the cursor `count` steps (to `key`/`primaryKey` when given); its
// value, or null at the end.
function iterate(c, key, primaryKey, count) {
  const s = c.s, fwd = c.direction.startsWith("next"), unique = c.direction.endsWith("unique");
  const list = s.index ? s.index.entries : s.store.recs, two = !!s.index;
  let found = null;
  let pos = c.pos, ppos = c.ppos;
  while (count-- > 0) {
    found = null;
    if (fwd) {
      let i;
      if (pos === null) i = c.range.lower === undefined ? 0 : (two ? lowerBound2(list, c.range.lower, undefined, c.range.lowerOpen) : lowerBound(list, c.range.lower, c.range.lowerOpen));
      else if (two && !unique) i = lowerBound2(list, pos, ppos, true);
      else i = two ? lowerBound2(list, pos, undefined, true) : lowerBound(list, pos, true);
      if (key !== undefined && count === 0) {
        const j = two ? lowerBound2(list, key, primaryKey, false) : lowerBound(list, key, false);
        if (j > i) i = j;
      }
      if (i < list.length && inRange(c.range, list[i].k)) found = list[i];
    } else {
      let i;
      if (pos === null) i = (c.range.upper === undefined ? list.length : (two ? lowerBound2(list, c.range.upper, undefined, !c.range.upperOpen) : lowerBound(list, c.range.upper, !c.range.upperOpen))) - 1;
      else if (two && !unique) i = lowerBound2(list, pos, ppos, false) - 1;
      else i = (two ? lowerBound2(list, pos, undefined, false) : lowerBound(list, pos, false)) - 1;
      if (key !== undefined && count === 0) {
        const j = (two ? lowerBound2(list, key, primaryKey, true) : lowerBound(list, key, true)) - 1;
        if (j < i) i = j;
      }
      if (i >= 0 && unique && two) { const k = list[i].k; while (i > 0 && cmp(list[i - 1].k, k) === 0) i--; }
      if (i >= 0 && inRange(c.range, list[i].k)) found = list[i];
    }
    if (!found) break;
    pos = found.k; ppos = two ? found.p : found.k;
  }
  if (!found) { c.key = c.primaryKey = c.value = undefined; c.gotValue = false; c.pos = c.ppos = null; c.done = true; return null; }
  c.pos = pos; c.ppos = ppos;
  c.key = found.k; c.primaryKey = two ? found.p : found.k;
  if (c.withValue) c.value = structuredClone(valueOf(s, found));
  c.gotValue = true;
  return c.pub;
}
function cursorAgain(c, where, f) {
  const tx = c.s.tx;
  checkActive(tx, where);
  storeOf(c.source, where);
  if (!c.gotValue || c.done) throw new DOMException("A request was placed against a cursor which is not pointing at a record (no value), or which was finished.", "InvalidStateError");
  c.gotValue = false;
  const req = c.req;
  st(req).result = undefined;
  queue(tx, req, f);
}

// ---------------------------------------------------------------------------
// Interfaces
// ---------------------------------------------------------------------------
const methods = (C, o) => { for (const k of Object.keys(o)) Object.defineProperty(C.prototype, k, { value: o[k], writable: true, enumerable: true, configurable: true }); };
const getters = (C, o) => { for (const k of Object.keys(o)) Object.defineProperty(C.prototype, k, { get: o[k], set: undefined, enumerable: true, configurable: true }); };
const HANDLERS = new WeakMap();
function handlers(C, ...types) {
  for (const t of types) {
    Object.defineProperty(C.prototype, "on" + t, {
      get() { const m = HANDLERS.get(this); return (m && m[t]) || null; },
      set(v) { let m = HANDLERS.get(this); if (!m) HANDLERS.set(this, m = {}); m[t] = typeof v === "function" || (v && typeof v === "object") ? v : null; },
      enumerable: true, configurable: true,
    });
  }
}

// IDBFactory
function checkVersion(v, where) {
  const n = Number(v);
  if (!Number.isFinite(n) || n < 0 || n > Number.MAX_SAFE_INTEGER) throw new TypeError(where + ": Value is out of range for unsigned long long.");
  if (Math.trunc(n) === 0) throw new TypeError(where + ": The version provided must not be 0.");
  return Math.trunc(n);
}
function closeConn(conn) {
  conn.closePending = true;
  if (!conn.txs.size) conn.closed = true;
  conn.db.conns.delete(conn);
}
function versionChange(db, except, oldVersion, newVersion) {
  for (const c of [...db.conns]) {
    if (c === except || c.closePending) continue;
    fire(c.pub, "versionchange", { oldVersion, newVersion }, IDBVersionChangeEvent);
  }
  return [...db.conns].filter(c => c !== except && !c.closePending);
}
methods(IDBFactory, {
  open(name, version) {
    if (arguments.length < 1) throw new TypeError("IDBFactory.open: At least 1 argument required, but only 0 passed");
    name = String(name);
    if (version !== undefined) version = checkVersion(version, "IDBFactory.open");
    if (!origin()) throw err("SecurityError", "IDBFactory.open");
    const req = newRequest(null, null, IDBOpenDBRequest);
    setTimeout(() => openNow(req, name, version), 0);
    return req;
  },
  deleteDatabase(name) {
    if (arguments.length < 1) throw new TypeError("IDBFactory.deleteDatabase: At least 1 argument required, but only 0 passed");
    name = String(name);
    if (!origin()) throw err("SecurityError", "IDBFactory.deleteDatabase");
    const req = newRequest(null, null, IDBOpenDBRequest);
    setTimeout(() => {
      const db = DBS.get(name);
      if (db) {
        const left = versionChange(db, null, db.version, null);
        if (left.length) fire(req, "blocked", { oldVersion: db.version, newVersion: null }, IDBVersionChangeEvent);
        for (const c of left) closeConn(c);
        DBS.delete(name);
      }
      const old = H.idbDelete(origin(), name);
      const r = st(req);
      r.done = true; r.result = undefined;
      fire(req, "success", { oldVersion: old < 0 ? 0 : old, newVersion: null }, IDBVersionChangeEvent);
    }, 0);
    return req;
  },
  databases() {
    if (!origin()) return Promise.reject(err("SecurityError", "IDBFactory.databases"));
    return Promise.resolve(JSON.parse(H.idbList(origin())));
  },
  cmp(a, b) {
    if (arguments.length < 2) throw new TypeError("IDBFactory.cmp: At least 2 arguments required, but only " + arguments.length + " passed");
    return cmp(needKey(a, "IDBFactory.cmp"), needKey(b, "IDBFactory.cmp"));
  },
});
function openNow(req, name, version) {
  const r = st(req);
  let db;
  try { db = refresh(getDb(name)); } catch (e) { r.done = true; r.error = err("UnknownError"); fire(req, "error", { bubbles: true, cancelable: true }); return; }
  const oldVersion = db.version;
  const newVersion = version === undefined ? (oldVersion || 1) : version;
  if (newVersion < oldVersion) {
    r.done = true; r.error = err("VersionError");
    fire(req, "error", { bubbles: true, cancelable: true });
    return;
  }
  const conn = { db, name, version: newVersion, txs: new Set(), closed: false, closePending: false, pub: null };
  conn.pub = make(IDBDatabase, conn);
  db.conns.add(conn);
  if (newVersion === oldVersion) {
    r.done = true; r.result = conn.pub;
    fire(req, "success");
    return;
  }
  const left = versionChange(db, conn, oldVersion, newVersion);
  if (left.length) {
    fire(req, "blocked", { oldVersion, newVersion }, IDBVersionChangeEvent);
    for (const c of left) closeConn(c);
  }
  // The upgrade transaction.
  const tx = newTransaction(conn, null, "versionchange");
  const saved = new Map(), savedIdx = new Map();
  for (const s of db.stores.values()) {
    saved.set(s, { name: s.name, recs: s.recs.slice(), current: s.current, indexes: new Map(s.indexes) });
    for (const ix of s.indexes.values()) savedIdx.set(ix, { name: ix.name, entries: ix.entries.slice() });
  }
  tx.upgrade = {
    oldVersion, stores: new Map(db.stores), saved, savedIdx, touched: new Set(),
    done(ok) {
      r.tx = null;
      if (ok) { r.result = conn.pub; fire(req, "success"); }
      else {
        closeConn(conn); conn.closed = true;
        if (!db.exists) DBS.delete(name);
        r.result = undefined; r.error = err("AbortError");
        fire(req, "error", { bubbles: true, cancelable: true });
      }
    },
  };
  db.version = newVersion;
  r.tx = tx;
  r.done = true; r.result = conn.pub;
  tx.started = true; db.active = true;
  fire(req, "upgradeneeded", { oldVersion, newVersion }, IDBVersionChangeEvent);
  if (tx.state === "active" && !tx.queue.length) schedule(tx);
}

// IDBDatabase
getters(IDBDatabase, {
  name() { return st(this).name; },
  version() { return st(this).version; },
  objectStoreNames() { const c = st(this); return stringList(c.closed && !c.upgradeTx ? c.namesAtClose || [] : [...c.db.stores.keys()]); },
});
function upgradeTx(conn, where) {
  const tx = [...conn.txs].find(t => t.mode === "versionchange");
  if (!tx) throw new DOMException(MSG.InvalidStateError, "InvalidStateError");
  checkActive(tx, where);
  return tx;
}
methods(IDBDatabase, {
  createObjectStore(name, options) {
    const where = "IDBDatabase.createObjectStore";
    const c = st(this), tx = upgradeTx(c, where);
    name = String(name);
    const keyPath = options && options.keyPath !== undefined ? options.keyPath : null;
    const autoIncrement = !!(options && options.autoIncrement);
    const kp = keyPath === null ? null : Array.isArray(keyPath) ? keyPath.map(String) : String(keyPath);
    if (kp !== null && !validKeyPath(kp)) throw new DOMException("The keyPath argument contains an invalid key path.", "SyntaxError");
    if (c.db.stores.has(name)) throw new DOMException("Object store named '" + name + "' already exists at index '" + [...c.db.stores.keys()].sort().indexOf(name) + "'", "ConstraintError");
    if (autoIncrement && (kp === "" || Array.isArray(kp))) throw err("InvalidAccessError", where);
    const s = newStore(name, kp, autoIncrement);
    c.db.stores.set(name, s);
    tx.upgrade.touched.add(name);
    return storeHandle(tx, s);
  },
  deleteObjectStore(name) {
    const where = "IDBDatabase.deleteObjectStore";
    const c = st(this), tx = upgradeTx(c, where);
    name = String(name);
    const s = c.db.stores.get(name);
    if (!s) throw err("NotFoundError", where);
    s.deleted = true;
    c.db.stores.delete(name);
    tx.upgrade.touched.add(name);
    tx.stores.delete(name);
  },
  transaction(names, mode, options) {
    const where = "IDBDatabase.transaction";
    const c = st(this);
    if (c.closePending || c.closed) throw new DOMException("A mutation operation was attempted on a database that did not allow mutations.", "InvalidStateError");
    if ([...c.txs].some(t => t.mode === "versionchange" && t.state !== "finished")) throw new DOMException("A mutation operation was attempted on a database that did not allow mutations.", "InvalidStateError");
    mode = mode === undefined ? "readonly" : String(mode);
    if (!["readonly", "readwrite", "readwriteflush", "cleanup"].includes(mode) || mode === "versionchange")
      throw new TypeError(where + ": '" + mode + "' (value of argument 2) is not a valid value for enumeration IDBTransactionMode.");
    if (mode === "readwriteflush" || mode === "cleanup") mode = "readwrite";
    const list = names !== null && typeof names === "object" && typeof names[Symbol.iterator] === "function" ? [...names].map(String) : [String(names)];
    if (!list.length) throw err("InvalidAccessError", where);
    refresh(c.db);
    for (const n of list) if (!c.db.stores.has(n)) throw err("NotFoundError", where);
    const tx = newTransaction(c, [...new Set(list)].sort(), mode);
    if (options && options.durability) tx.durability = String(options.durability);
    return tx.pub;
  },
  close() { const c = st(this); c.namesAtClose = [...c.db.stores.keys()]; closeConn(c); },
});
handlers(IDBDatabase, "abort", "close", "error", "versionchange");

// IDBRequest
getters(IDBRequest, {
  result() { const r = st(this); if (!r.done) throw new DOMException("The request has not finished.", "InvalidStateError"); return r.result; },
  error() { const r = st(this); if (!r.done) throw new DOMException("The request has not finished.", "InvalidStateError"); return r.error; },
  source() { return st(this).source; },
  transaction() { const t = st(this).tx; return t ? t.pub : null; },
  readyState() { return st(this).done ? "done" : "pending"; },
});
handlers(IDBRequest, "success", "error");
handlers(IDBOpenDBRequest, "blocked", "upgradeneeded");

// IDBTransaction
getters(IDBTransaction, {
  objectStoreNames() { const t = st(this); return stringList(t.names || [...t.db.stores.keys()]); },
  mode() { return st(this).mode; },
  durability() { return st(this).durability; },
  db() { return st(this).conn.pub; },
  error() { return st(this).error; },
});
function storeHandle(tx, s) {
  let h = tx.stores.get(s.name);
  if (h && st(h).store === s) return h;
  h = make(IDBObjectStore, { tx, store: s, index: null, indexes: new Map() });
  tx.stores.set(s.name, h);
  return h;
}
methods(IDBTransaction, {
  objectStore(name) {
    const where = "IDBTransaction.objectStore";
    const t = st(this);
    if (t.state === "finished") throw new DOMException("A request was placed against a transaction which is currently not active, or which is finished.", "InvalidStateError");
    name = String(name);
    const s = t.db.stores.get(name);
    if (!s || (t.names && !t.names.includes(name))) throw err("NotFoundError", where);
    return storeHandle(t, s);
  },
  abort() {
    const t = st(this);
    if (t.state === "finished") throw new DOMException("A mutation operation was attempted on a database that did not allow mutations.", "InvalidStateError");
    abort(t, null);
  },
  commit() {
    const t = st(this);
    if (t.state !== "active") throw err("TransactionInactiveError", "IDBTransaction.commit");
    t.commitRequested = true;
    schedule(t);
  },
});
handlers(IDBTransaction, "abort", "complete", "error");

// IDBObjectStore
getters(IDBObjectStore, {
  name() { return st(this).store.name; },
  keyPath() { const k = st(this).store.keyPath; return Array.isArray(k) ? k.slice() : k; },
  indexNames() { return stringList([...st(this).store.indexes.keys()]); },
  transaction() { return st(this).tx.pub; },
  autoIncrement() { return st(this).store.autoIncrement; },
});
Object.defineProperty(IDBObjectStore.prototype, "name", {
  get() { return st(this).store.name; },
  set(v) {
    const s = st(this), where = "IDBObjectStore.name setter";
    const tx = upgradeTx(s.tx.conn, where);
    v = String(v);
    if (v === s.store.name) return;
    if (tx.db.stores.has(v)) throw err("ConstraintError", where);
    const old = s.store.name;
    tx.db.stores.delete(old); s.store.name = v; tx.db.stores.set(v, s.store);
    tx.upgrade.touched.add(old); tx.upgrade.touched.add(v);
    tx.stores.delete(old); tx.stores.set(v, this);
  },
  enumerable: true, configurable: true,
});
function write(h, value, key, add, where) {
  const s = storeOf(h, where);
  checkWrite(s.tx, where);
  const store = s.store;
  if (store.keyPath !== null && key !== undefined) throw err("DataError", where);
  if (store.keyPath === null && !store.autoIncrement && key === undefined) throw err("DataError", where);
  if (key !== undefined) key = needKey(key, where);
  const v = structuredClone(value);
  if (store.keyPath !== null) {
    const k = evalPath(v, store.keyPath);
    if (k !== undefined) { if (toKey(k) === undefined) throw err("DataError", where); }
    else if (!store.autoIncrement) throw err("DataError", where);
    else if (!canInject(v, store.keyPath)) throw err("DataError", where);
  }
  const tx = s.tx;
  return queue(tx, newRequest(h, tx), () => { touch(tx, store); return keyOut(putRecord(store, v, key, add)); });
}
function reader(h, where, f) {
  const s = storeOf(h, where);
  checkActive(s.tx, where);
  return queue(s.tx, newRequest(h, s.tx), () => f(s));
}
const countArg = (n, where) => {
  if (n === undefined) return 0;
  const x = Number(n);
  if (!Number.isFinite(x) || x < 0 || x > 4294967295) throw new TypeError(where + ": Value is out of range for unsigned long.");
  return Math.trunc(x);
};
const queryMethods = (prefix) => ({
  get(q) {
    const where = prefix + ".get";
    if (arguments.length < 1) throw new TypeError(where + ": At least 1 argument required, but only 0 passed");
    const r = toRange(q, where, false);
    return reader(this, where, s => { const e = select(s, r, 1)[0]; return e ? structuredClone(valueOf(s, e)) : undefined; });
  },
  getKey(q) {
    const where = prefix + ".getKey";
    if (arguments.length < 1) throw new TypeError(where + ": At least 1 argument required, but only 0 passed");
    const r = toRange(q, where, false);
    return reader(this, where, s => { const e = select(s, r, 1)[0]; return e ? keyOut(s.index ? e.p : e.k) : undefined; });
  },
  getAll(q, count) {
    const where = prefix + ".getAll", r = toRange(q, where), n = countArg(count, where);
    return reader(this, where, s => select(s, r, n).map(e => structuredClone(valueOf(s, e))));
  },
  getAllKeys(q, count) {
    const where = prefix + ".getAllKeys", r = toRange(q, where), n = countArg(count, where);
    return reader(this, where, s => select(s, r, n).map(e => keyOut(s.index ? e.p : e.k)));
  },
  count(q) {
    const where = prefix + ".count", r = toRange(q, where);
    return reader(this, where, s => select(s, r).length);
  },
  openCursor(q, direction) { return openCursor(this, q, direction, true, prefix + ".openCursor"); },
  openKeyCursor(q, direction) { return openCursor(this, q, direction, false, prefix + ".openKeyCursor"); },
});
methods(IDBObjectStore, {
  put(value, key) {
    if (arguments.length < 1) throw new TypeError("IDBObjectStore.put: At least 1 argument required, but only 0 passed");
    return write(this, value, key, false, "IDBObjectStore.put");
  },
  add(value, key) {
    if (arguments.length < 1) throw new TypeError("IDBObjectStore.add: At least 1 argument required, but only 0 passed");
    return write(this, value, key, true, "IDBObjectStore.add");
  },
  delete(q) {
    const where = "IDBObjectStore.delete";
    if (arguments.length < 1) throw new TypeError(where + ": At least 1 argument required, but only 0 passed");
    const s = storeOf(this, where);
    checkWrite(s.tx, where);
    const r = toRange(q, where, false);
    return queue(s.tx, newRequest(this, s.tx), () => { touch(s.tx, s.store); deleteRange(s.store, r); return undefined; });
  },
  clear() {
    const where = "IDBObjectStore.clear";
    const s = storeOf(this, where);
    checkWrite(s.tx, where);
    return queue(s.tx, newRequest(this, s.tx), () => { touch(s.tx, s.store); s.store.recs = []; for (const ix of s.store.indexes.values()) ix.entries = []; return undefined; });
  },
  ...queryMethods("IDBObjectStore"),
  index(name) {
    const where = "IDBObjectStore.index";
    const s = storeOf(this, where);
    if (s.tx.state === "finished") throw new DOMException("A request was placed against a transaction which is currently not active, or which is finished.", "InvalidStateError");
    name = String(name);
    const ix = s.store.indexes.get(name);
    if (!ix) throw err("NotFoundError", where);
    let h = s.indexes.get(name);
    if (!h || st(h).index !== ix) { h = make(IDBIndex, { tx: s.tx, store: s.store, index: ix, storeHandle: this }); s.indexes.set(name, h); }
    return h;
  },
  createIndex(name, keyPath, options) {
    const where = "IDBObjectStore.createIndex";
    const s = storeOf(this, where);
    const tx = upgradeTx(s.tx.conn, where);
    name = String(name);
    const kp = Array.isArray(keyPath) ? keyPath.map(String) : String(keyPath);
    if (!validKeyPath(kp)) throw new DOMException("The keyPath argument contains an invalid key path.", "SyntaxError");
    if (s.store.indexes.has(name)) throw err("ConstraintError", where);
    const multiEntry = !!(options && options.multiEntry), unique = !!(options && options.unique);
    if (multiEntry && Array.isArray(kp)) throw err("InvalidAccessError", where);
    const ix = { name, keyPath: kp, unique, multiEntry, entries: [], deleted: false };
    buildIndex(s.store, ix);
    s.store.indexes.set(name, ix);
    tx.upgrade.touched.add(s.store.name);
    if (unique) for (let i = 1; i < ix.entries.length; i++) {
      if (cmp(ix.entries[i - 1].k, ix.entries[i].k) === 0) {
        // Building it failed: the upgrade transaction aborts.
        s.store.indexes.delete(name);
        setTimeout(() => abort(tx, err("ConstraintError")), 0);
        break;
      }
    }
    const h = make(IDBIndex, { tx: s.tx, store: s.store, index: ix, storeHandle: this });
    s.indexes.set(name, h);
    return h;
  },
  deleteIndex(name) {
    const where = "IDBObjectStore.deleteIndex";
    const s = storeOf(this, where);
    const tx = upgradeTx(s.tx.conn, where);
    name = String(name);
    const ix = s.store.indexes.get(name);
    if (!ix) throw err("NotFoundError", where);
    ix.deleted = true;
    s.store.indexes.delete(name);
    s.indexes.delete(name);
    tx.upgrade.touched.add(s.store.name);
  },
});

// IDBIndex
getters(IDBIndex, {
  objectStore() { return st(this).storeHandle; },
  keyPath() { const k = st(this).index.keyPath; return Array.isArray(k) ? k.slice() : k; },
  multiEntry() { return st(this).index.multiEntry; },
  unique() { return st(this).index.unique; },
});
Object.defineProperty(IDBIndex.prototype, "name", {
  get() { return st(this).index.name; },
  set(v) {
    const s = st(this), where = "IDBIndex.name setter";
    upgradeTx(s.tx.conn, where);
    v = String(v);
    if (v === s.index.name) return;
    if (s.store.indexes.has(v)) throw err("ConstraintError", where);
    s.store.indexes.delete(s.index.name); s.index.name = v; s.store.indexes.set(v, s.index);
  },
  enumerable: true, configurable: true,
});
methods(IDBIndex, queryMethods("IDBIndex"));

// IDBCursor
getters(IDBCursor, {
  source() { return st(this).source; },
  direction() { return st(this).direction; },
  key() { return keyOut(st(this).key); },
  primaryKey() { return keyOut(st(this).primaryKey); },
  request() { return st(this).req; },
});
getters(IDBCursorWithValue, { value() { return st(this).value; } });
methods(IDBCursor, {
  advance(count) {
    const where = "IDBCursor.advance";
    const n = Number(count);
    if (!Number.isFinite(n) || Math.trunc(n) < 1 || n > 4294967295) throw new TypeError(where + ": Value is out of range for unsigned long.");
    const c = st(this);
    cursorAgain(c, where, () => iterate(c, undefined, undefined, Math.trunc(n)));
  },
  continue(key) {
    const where = "IDBCursor.continue";
    const c = st(this);
    if (key !== undefined) {
      key = needKey(key, where);
      const c0 = cmp(key, c.key);
      if (c.gotValue && (c.direction.startsWith("next") ? c0 <= 0 : c0 >= 0)) throw err("DataError", where);
    }
    cursorAgain(c, where, () => iterate(c, key, undefined, 1));
  },
  continuePrimaryKey(key, primaryKey) {
    const where = "IDBCursor.continuePrimaryKey";
    const c = st(this);
    if (!c.s.index || c.direction.endsWith("unique")) throw new DOMException(MSG.InvalidAccessError, "InvalidAccessError");
    key = needKey(key, where); primaryKey = needKey(primaryKey, where);
    const c0 = cmp(key, c.key);
    if (c.direction === "next" ? (c0 < 0 || (c0 === 0 && cmp(primaryKey, c.primaryKey) <= 0)) : (c0 > 0 || (c0 === 0 && cmp(primaryKey, c.primaryKey) >= 0)))
      throw err("DataError", where);
    cursorAgain(c, where, () => iterate(c, key, primaryKey, 1));
  },
  update(value) {
    const where = "IDBCursor.update";
    const c = st(this);
    const s = storeOf(c.source, where);
    checkWrite(s.tx, where);
    if (!c.gotValue || !c.withValue) throw new DOMException(MSG.InvalidStateError, "InvalidStateError");
    const store = s.store, v = structuredClone(value), pk = c.primaryKey;
    if (store.keyPath !== null) { const k = toKey(evalPath(v, store.keyPath)); if (k === undefined || cmp(k, pk) !== 0) throw err("DataError", where); }
    const tx = s.tx;
    return queue(tx, newRequest(this, tx), () => { touch(tx, store); return keyOut(putRecord(store, v, store.keyPath === null ? pk : undefined, false)); });
  },
  delete() {
    const where = "IDBCursor.delete";
    const c = st(this);
    const s = storeOf(c.source, where);
    checkWrite(s.tx, where);
    if (!c.gotValue || !c.withValue) throw new DOMException(MSG.InvalidStateError, "InvalidStateError");
    const pk = c.primaryKey, tx = s.tx;
    return queue(tx, newRequest(this, tx), () => { touch(tx, s.store); deleteRange(s.store, { lower: pk, upper: pk, lowerOpen: false, upperOpen: false }); return undefined; });
  },
});

// IDBKeyRange
function range(lower, upper, lowerOpen, upperOpen) {
  return make(IDBKeyRange, { lower, upper, lowerOpen: !!lowerOpen, upperOpen: !!upperOpen });
}
getters(IDBKeyRange, {
  lower() { return keyOut(st(this).lower); },
  upper() { return keyOut(st(this).upper); },
  lowerOpen() { return st(this).lowerOpen; },
  upperOpen() { return st(this).upperOpen; },
});
methods(IDBKeyRange, {
  includes(key) { return inRange(st(this), needKey(key, "IDBKeyRange.includes")); },
});
const statics = {
  only(v) { const k = needKey(v, "IDBKeyRange.only"); return range(k, k, false, false); },
  lowerBound(v, open) { return range(needKey(v, "IDBKeyRange.lowerBound"), undefined, open, true); },
  upperBound(v, open) { return range(undefined, needKey(v, "IDBKeyRange.upperBound"), true, open); },
  bound(a, b, lo, uo) {
    const where = "IDBKeyRange.bound";
    const l = needKey(a, where), u = needKey(b, where);
    const c = cmp(l, u);
    if (c > 0 || (c === 0 && (lo || uo))) throw err("DataError", where);
    return range(l, u, lo, uo);
  },
};
for (const k of Object.keys(statics)) Object.defineProperty(IDBKeyRange, k, { value: statics[k], writable: true, enumerable: true, configurable: true });

// DOMStringList
getters(DOMStringList, { length() { return st(this).items.length; } });
methods(DOMStringList, {
  item(i) { const v = st(this).items[Number(i) >>> 0]; return v === undefined ? null : v; },
  contains(s) { return st(this).items.includes(String(s)); },
});
Object.defineProperty(DOMStringList.prototype, Symbol.iterator, { value: function () { return st(this).items[Symbol.iterator](); }, writable: true, configurable: true });

return { factory: make(IDBFactory, {}), keyRange: statics };
