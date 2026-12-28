// SPDX-License-Identifier: AGPL-3.0-or-later
// Script injections of AdBlock: small changes to what the scripts of a page
// find, made before the first of them runs, so that those that show
// advertisements or look for a blocker come to nothing. Names and arguments
// are those of uBlock Origin's lists.
//
// Called with the rules for the page ("name, argument, ...") and a function
// that makes a function look like the browser's own.
(function (rules, mark) {
  "use strict";
  const G = globalThis;
  const { Object: O, Reflect: R, RegExp, String: S, JSON: J, Promise: P, Error, ReferenceError, Response, URL, MutationObserver, Map } = G;
  const parse = J.parse, stringify = J.stringify, test = RegExp.prototype.test;
  const later = G.setTimeout.bind(G), doc = G.document;
  const fnText = f => { try { return typeof f === "function" ? Function.prototype.toString.call(f) : S(f); } catch (e) { return ""; } };
  const Function = G.Function;

  // Take the place of `f` with `by(original, this, arguments, new.target)`.
  const like = (f, by) => {
    const w = f.prototype
      ? function (...a) { return by(f, this, a, new.target); }
      : { m(...a) { return by(f, this, a); } }.m;
    for (const k of ["name", "length"]) { const d = O.getOwnPropertyDescriptor(f, k); if (d) O.defineProperty(w, k, d); }
    if (f.prototype) {
      O.setPrototypeOf(w, O.getPrototypeOf(f));
      for (const k of R.ownKeys(f)) if (k !== "name" && k !== "length" && k !== "arguments" && k !== "caller") try { O.defineProperty(w, k, O.getOwnPropertyDescriptor(f, k)); } catch (e) {}
      try { if (f.prototype.constructor === f) f.prototype.constructor = w; } catch (e) {}
    }
    mark(w);
    return w;
  };
  const call = (f, self, a, isNew) => isNew ? R.construct(f, a, isNew.prototype ? f : isNew) : R.apply(f, self, a);
  const replace = (o, k, by) => {
    const d = o && O.getOwnPropertyDescriptor(o, k);
    if (!d || typeof d.value !== "function") return;
    try { O.defineProperty(o, k, { ...d, value: like(d.value, by) }); } catch (e) {}
  };
  const at = path => {
    const p = path.split("."); let o = G;
    for (const k of p.slice(0, -1)) { if (o === null || o === undefined) return null; o = o[k]; }
    return o === null || o === undefined ? null : [o, p[p.length - 1]];
  };

  // "text", "/expression/flags", "!not": a test; nothing matches everything.
  const matcher = (p, whole) => {
    p = p === undefined ? "" : p;
    const no = p[0] === "!" && p.length > 1;
    if (no) p = p.slice(1);
    if (p === "" || p === "*") return () => !no;
    let r = null;
    const m = /^\/([\s\S]+)\/([a-z]*)$/.exec(p);
    if (m) try { r = new RegExp(m[1], m[2].replace("g", "")); } catch (e) {}
    return s => (r ? R.apply(test, r, [s]) : whole ? S(s) === p : S(s).includes(p)) !== no;
  };
  const pattern = p => { const m = /^\/([\s\S]+)\/([a-z]*)$/.exec(p); if (m) try { return new RegExp(m[1], m[2]); } catch (e) {} return p; };

  // What an aborted script stops with; nobody gets to see it.
  const TOKEN = Math.random().toString(36).slice(2, 12);
  let quiet = false;
  const abort = () => {
    if (!quiet) { quiet = true; G.addEventListener("error", e => { if (e.message && e.message.includes(TOKEN)) { e.stopImmediatePropagation(); e.preventDefault(); } }, true); }
    throw new ReferenceError(TOKEN + " is not defined");
  };

  // Watch `path` from `o` on, also where parts of it are only made later.
  const trap = (o, path, desc) => {
    const i = path.indexOf(".");
    if (i < 0) { desc(o, path); return; }
    const k = path.slice(0, i), rest = path.slice(i + 1);
    let v = o[k];
    const on = x => { if (x !== null && (typeof x === "object" || typeof x === "function")) try { trap(x, rest, desc); } catch (e) {} };
    if (v !== undefined && v !== null) { on(v); if (v === G || v === doc) return; }
    const d = O.getOwnPropertyDescriptor(o, k);
    if (d && (!d.configurable || d.get && !d.set)) return;
    const get = { get() { return d && d.get ? R.apply(d.get, this, []) : v; } }.get, set = { set(x) { if (d && d.set) R.apply(d.set, this, [x]); else v = x; on(x); } }.set;
    O.defineProperty(o, k, { get: mark(get), set: mark(set), configurable: true, enumerable: d ? d.enumerable : true });
  };

  const noop = mark({ noop() {} }.noop);
  const CONST = {
    undefined: undefined, false: false, true: true, null: null, noopFunc: noop, "": "", yes: "yes", no: "no", on: "on", off: "off", accept: "accept", reject: "reject",
    trueFunc: mark({ trueFunc() { return true; } }.trueFunc), falseFunc: mark({ falseFunc() { return false; } }.falseFunc), nullFunc: mark({ nullFunc() { return null; } }.nullFunc),
    throwFunc: mark({ throwFunc() { throw ""; } }.throwFunc), noopPromiseResolve: mark({ f() { return P.resolve(new Response("")); } }.f), noopPromiseReject: mark({ f() { return P.reject(""); } }.f),
    noopCallbackFunc: mark({ f() { return noop; } }.f),
  };
  const constant = (v, any) => {
    if (O.hasOwn(CONST, v)) return [CONST[v]];
    if (v === "emptyObj" || v === "{}") return [{}];
    if (v === "emptyArr" || v === "[]") return [[]];
    if (/^-?\d+(\.\d+)?$/.test(v)) return any || Math.abs(+v) <= 0x7fff ? [+v] : null;
    if (v === "''" || v === '""') return [""];
    if (!any) return null;
    if (v.startsWith("json:")) try { return [parse(v.slice(5))]; } catch (e) { return null; }
    try { const x = parse(v); return [x !== null && typeof x === "object" && "value" in x ? x.value : x]; } catch (e) {}
    return [v];
  };
  const set = any => (path, value) => {
    const c = value === undefined ? null : constant(value, any);
    if (!c) return;
    trap(G, path, (o, k) => {
      const d = O.getOwnPropertyDescriptor(o, k);
      const old = d ? d.value : undefined;
      // Of another kind: this is not what the rule was written for.
      if (!any && old !== undefined && old !== null && c[0] !== undefined && c[0] !== null && typeof old !== typeof c[0]) return;
      if (d && !d.configurable) { if (d.writable) o[k] = c[0]; return; }
      O.defineProperty(o, k, { get: mark({ get() { return c[0]; } }.get), set: mark({ set() {} }.set), configurable: false, enumerable: d ? d.enumerable : true });
    });
  };

  // Is the script that runs now an inline one with this text?
  const scriptText = () => { const s = doc && doc.currentScript; return s && !s.src ? s.textContent : null; };
  const abortCurrent = (path, needle, context) => {
    const m = matcher(needle), c = context ? matcher(context) : null;
    trap(G, path, (o, k) => {
      const d = O.getOwnPropertyDescriptor(o, k);
      if (d && !d.configurable) return;
      let v = o[k];
      const check = () => {
        const s = doc.currentScript;
        if (!s) return;
        if (c ? !(s.src && c(s.src)) : !!s.src) return;
        if (m(s.textContent)) abort();
      };
      O.defineProperty(o, k, {
        get: mark({ get() { check(); return d && d.get ? R.apply(d.get, this, []) : v; } }.get),
        set: mark({ set(x) { check(); if (d && d.set) R.apply(d.set, this, [x]); else v = x; } }.set), configurable: true, enumerable: d ? d.enumerable : true });
    });
  };

  const timers = (name, text, delay) => {
    const m = matcher(text), no = delay && delay[0] === "!", ms = delay ? parseInt(no ? delay.slice(1) : delay, 10) : NaN;
    // Without anything to go by it only would stop everything.
    if (!text && !delay) return;
    replace(G, name, (f, self, a) => {
      if (m(fnText(a[0])) && (ms !== ms || (parseInt(a[1], 10) || 0) === ms !== no)) a[0] = noop;
      return call(f, self, a);
    });
  };
  const faster = (name, text, delay, k) => {
    const m = matcher(text), ms = delay === "*" ? NaN : parseInt(delay, 10) || 1000, by = Math.min(50, Math.max(0.001, parseFloat(k) || 0.05));
    replace(G, name, (f, self, a) => { if ((ms !== ms || +a[1] === ms) && m(fnText(a[0]))) a[1] = +a[1] * by; return call(f, self, a); });
  };

  // ---- What a request asks for -------------------------------------------
  // "text", or "url:text method:POST".
  const wanted = spec => {
    const l = (spec || "").split(/\s+/).filter(Boolean).map(p => { const m = /^([a-z]+):(.+)$/i.exec(p); return m && m[1] !== "http" && m[1] !== "https" ? [m[1], matcher(m[2])] : ["url", matcher(p)]; });
    return q => l.every(([k, m]) => m(q[k] === undefined || q[k] === null ? "" : S(q[k])));
  };
  const asked = a => { const r = a[0], o = a[1] || {}; const q = r && typeof r === "object" && "url" in r ? { url: r.url, method: r.method, mode: r.mode, credentials: r.credentials } : { url: S(r), method: "GET" }; for (const k of ["method", "mode", "credentials", "body"]) if (o[k] !== undefined) q[k] = o[k]; try { q.url = new URL(q.url, doc ? doc.baseURI : undefined).href; } catch (e) {} return q; };
  const BODY = b => b === "emptyArr" ? "[]" : b === "emptyObj" ? "{}" : !b || b === "true" || /^(war|length):/.test(b) ? "" : b;
  const answer = (text, from, url) => {
    const r = new Response(text, from ? { status: from.status, statusText: from.statusText, headers: from.headers } : { status: 200, statusText: "OK" });
    for (const [k, v] of [["url", from ? from.url : url], ["type", from ? from.type : "basic"], ["redirected", from ? from.redirected : false]]) O.defineProperty(r, k, { value: v, configurable: true });
    return r;
  };
  const noFetch = (spec, body) => {
    if (!spec) return;
    const m = wanted(spec);
    replace(G, "fetch", (f, self, a) => { const q = asked(a); return m(q) ? P.resolve(answer(BODY(body), null, q.url)) : call(f, self, a); });
  };
  // Change the text of answers to fetch() / XMLHttpRequest.
  const editFetch = (m, edit) => replace(G, "fetch", (f, self, a) => {
    const p = call(f, self, a);
    if (!m(asked(a))) return p;
    return p.then(r => r.type === "opaque" || r.bodyUsed ? r : r.clone().text().then(t => { const n = edit(t); return n === t || n === undefined ? r : answer(n, r); }, () => r));
  });
  const XHR = new Map();
  let xhrReady = false;
  const xhr = rule => {
    if (!G.XMLHttpRequest) return;
    if (!xhrReady) {
      xhrReady = true;
      const proto = G.XMLHttpRequest.prototype, seen = new WeakMap(), rules = xhr.rules = [];
      replace(proto, "open", (f, self, a) => { let url = S(a[1]); try { url = new URL(url, doc.baseURI).href; } catch (e) {} seen.set(self, { q: { method: a[0], url }, url }); return call(f, self, a); });
      replace(proto, "send", (f, self, a) => {
        const s = seen.get(self);
        if (s) for (const r of rules) if (r.block && r.m(s.q)) {
          s.fake = BODY(r.block.body);
          const ev = t => { self.dispatchEvent(new G.ProgressEvent(t, { lengthComputable: false, loaded: s.fake.length })); };
          later(() => { s.state = 4; self.dispatchEvent(new G.Event("readystatechange")); ev("load"); ev("loadend"); }, 1);
          return undefined;
        }
        return call(f, self, a);
      });
      const over = (k, g) => {
        const d = O.getOwnPropertyDescriptor(proto, k);
        if (d && d.get) { O.defineProperty(proto, k, { ...d, get: like(d.get, (f, self, a) => { const s = seen.get(self); return s ? g(s, self, () => call(f, self, a)) : call(f, self, a); }) }); return; }
        // A plain field of each object.
        replace(proto, "open", (f, self, a) => { const r = call(f, self, a); const d = O.getOwnPropertyDescriptor(self, k); if (d && !d.get) { let v = d.value; O.defineProperty(self, k, { get() { const s = seen.get(self); return s ? g(s, self, () => v) : v; }, set(x) { v = x; }, configurable: true, enumerable: d.enumerable }); } return r; });
      };
      const edited = (s, self, t) => {
        if (typeof t !== "string" || self.readyState !== 4) return t;
        if (s.from !== t) { s.from = t; s.to = rules.reduce((x, r) => { if (!r.edit || !r.m(s.q)) return x; const n = r.edit(x); return n === undefined ? x : n; }, t); }
        return s.to;
      };
      over("readyState", (s, _, old) => s.fake !== undefined && s.state ? s.state : old());
      over("status", (s, _, old) => s.fake !== undefined && s.state ? 200 : old());
      over("statusText", (s, _, old) => s.fake !== undefined && s.state ? "OK" : old());
      over("responseURL", (s, _, old) => s.fake !== undefined && s.state ? s.url : old());
      over("responseText", (s, self, old) => s.fake !== undefined ? s.fake : edited(s, self, old()));
      over("response", (s, self, old) => {
        if (s.fake !== undefined) { if (self.responseType === "json") try { return parse(s.fake); } catch (e) { return null; } return s.fake; }
        const v = old();
        if (typeof v === "string") return edited(s, self, v);
        if (self.responseType === "json" && v && rules.some(r => r.edit && r.m(s.q))) { if (s.json !== v) { s.json = v; try { s.obj = parse(edited(s, self, stringify(v))); } catch (e) { s.obj = v; } } return s.obj; }
        return v;
      });
    }
    xhr.rules.push(rule);
  };

  // ---- JSON ----------------------------------------------------------------
  // a.b, [] or {} for every entry, [-] for the entries to be taken out.
  const each = (o, path, f) => {
    if (o === null || typeof o !== "object") return false;
    const i = path.indexOf("."), k = i < 0 ? path : path.slice(0, i), rest = i < 0 ? "" : path.slice(i + 1);
    if (k === "[-]") { let hit = false; if (Array.isArray(o)) for (let j = o.length; j--;) if (each(o[j], rest, () => {})) { hit = true; o.splice(j, 1); } return hit; }
    if (k === "[]" || k === "{}" || k === "*") { let hit = false; for (const x of k === "[]" && !Array.isArray(o) ? [] : O.keys(o)) hit = (rest ? each(o[x], rest, f) : (f(o, x), true)) || hit; return hit; }
    if (!O.hasOwn(o, k)) return false;
    if (rest) return each(o[k], rest, f);
    f(o, k);
    return true;
  };
  const prune = (o, paths, needs) => {
    if (o === null || typeof o !== "object" || needs.some(n => !each(o, n, () => {}))) return false;
    let hit = false;
    for (const p of paths) hit = each(o, p, (x, k) => { delete x[k]; }) || hit;
    return hit;
  };
  const words = s => (s || "").split(/\s+/).filter(Boolean);
  const pruneText = (paths, needs) => t => { try { const o = parse(t); return prune(o, words(paths), words(needs)) ? stringify(o) : t; } catch (e) { return t; } };
  // "propsToMatch, url:..." among the arguments that follow.
  const named = (a, k) => { const i = a.indexOf(k); return i < 0 ? "" : a[i + 1] || ""; };

  // ---- The document --------------------------------------------------------
  const whenChanged = f => {
    f();
    if (!doc) return;
    let due = false;
    new MutationObserver(() => { if (!due) { due = true; later(() => { due = false; f(); }, 20); } }).observe(doc, { childList: true, subtree: true, attributes: true, attributeFilter: ["class", "href", "id"] });
  };
  const all = s => { try { return doc.querySelectorAll(s); } catch (e) { return []; } };
  const nodeText = (name, edit) => {
    if (!doc) return;
    const el = /^\/.*\/$/.test(name) ? null : name.toLowerCase();
    const one = n => { if (n.nodeName && (el === n.nodeName.toLowerCase() || el === "#text" && n.nodeType === 3)) { const t = n.textContent, x = edit(t); if (x !== t) n.textContent = x; } };
    const walk = n => { one(n); for (const c of n.childNodes || []) walk(c); };
    for (const n of el && el !== "#text" ? all(el) : []) one(n);
    if (el === "#text" && doc.documentElement) walk(doc.documentElement);
    new MutationObserver(l => { for (const r of l) for (const n of r.addedNodes) walk(n); }).observe(doc, { childList: true, subtree: true });
  };
  const store = which => (k, v) => {
    if (v === "$remove$") { try { const m = matcher(k, true); for (const x of O.keys(G[which])) if (m(x)) G[which].removeItem(x); } catch (e) {} return; }
    const c = constant(v, false);
    if (c || v === "$currentDate$") try { G[which].setItem(k, c ? (typeof c[0] === "object" && c[0] ? stringify(c[0]) : S(c[0])) : new Date().toString()); } catch (e) {}
  };
  const anyStore = which => (k, v) => { try { G[which].setItem(k, v === "$now$" ? S(Date.now()) : v === "$currentISODate$" ? new Date().toISOString() : v); } catch (e) {} };
  const cookie = any => (k, v, path) => {
    if (!doc || !any && !/^(true|false|yes|no|y|n|on|off|ok|accept(ed)?|reject(ed)?|allow(ed)?|den(y|ied)|necessary|required|essential|hide|hidden|closed?|dismiss(ed)?|\d{1,5})$/i.test(v)) return;
    try { doc.cookie = k + "=" + (any ? v.replace("$now$", Date.now()).replace("$currentDate$", new Date().toUTCString()) : v) + "; path=" + (path && path[0] === "/" ? path : "/") + (any ? "; max-age=31536000" : ""); } catch (e) {}
  };
  const attrs = edit => (names, selector, how) => {
    const l = names.split(/\s*\|\s*/), s = selector || l.map(n => "[" + n + "]").join(",");
    const run = () => { for (const e of all(s)) for (const n of l) edit(e, n); };
    if (/\bstay\b/.test(how || "")) whenChanged(run); else if (/\bcomplete\b/.test(how || "")) G.addEventListener("load", run); else { run(); doc.addEventListener("DOMContentLoaded", run); }
  };

  const F = {
    set: set(false), "trusted-set": set(true),
    aopr: path => trap(G, path, (o, k) => { const d = O.getOwnPropertyDescriptor(o, k); if (!d || d.configurable) O.defineProperty(o, k, { get: mark({ get: abort }.get), set: mark({ set() {} }.set), configurable: false }); }),
    aopw: path => trap(G, path, (o, k) => { const d = O.getOwnPropertyDescriptor(o, k); if (d && !d.configurable) return; const v = o[k]; try { delete o[k]; } catch (e) {} O.defineProperty(o, k, { get: mark({ get() { return v; } }.get), set: mark({ set: abort }.set), configurable: false }); }),
    acs: abortCurrent,
    aost: (path, needle) => { const m = matcher(needle), t = at(path); if (!t) return; const [o, k] = t; replace(o, k, (f, self, a, n) => { if (m((new Error().stack || "") + "\n" + (scriptText() === null ? "" : "inlineScript"))) abort(); return call(f, self, a, n); }); },
    nostif: (t, d) => timers("setTimeout", t, d), nosiif: (t, d) => timers("setInterval", t, d), norafif: t => t && timers("requestAnimationFrame", t),
    "nano-stb": (t, d, k) => faster("setTimeout", t, d, k), "nano-sib": (t, d, k) => faster("setInterval", t, d, k),
    aeld: (type, text) => {
      if (!type && !text) return;
      const m = matcher(type), n = matcher(text);
      replace(G.EventTarget.prototype, "addEventListener", (f, self, a) => m(S(a[0])) && n(fnText(a[1] && typeof a[1] === "object" ? a[1].handleEvent : a[1])) ? undefined : call(f, self, a));
    },
    nowoif: (p, delay) => {
      const m = matcher(p === "1" || p === "0" ? "" : p);
      replace(G, "open", (f, self, a) => {
        if (!m(S(a[0]))) return call(f, self, a);
        // A window that is there and never does anything.
        const w = { closed: false, close: mark({ close() { this.closed = true; } }.close), focus: noop, blur: noop, postMessage: noop, moveTo: noop, resizeTo: noop, opener: G, location: { href: S(a[0]), assign: noop, replace: noop }, document: { write: noop, writeln: noop, close: noop, open: noop, body: {}, createElement: noop } };
        return delay === "obj" || !delay || /^\d+$/.test(delay) ? w : null;
      });
    },
    "no-fetch-if": noFetch, "no-xhr-if": (s, body) => s && xhr({ m: wanted(s), block: { body } }),
    "json-prune": (paths, needs) => {
      const p = words(paths), n = words(needs);
      if (!p.length) return;
      replace(J, "parse", (f, self, a) => { const o = call(f, self, a); prune(o, p, n); return o; });
      replace(Response.prototype, "json", (f, self, a) => call(f, self, a).then(o => { prune(o, p, n); return o; }));
    },
    "json-prune-fetch-response": (paths, needs, ...a) => editFetch(wanted(named(a, "propsToMatch")), pruneText(paths, needs)),
    "json-prune-xhr-response": (paths, needs, ...a) => xhr({ m: wanted(named(a, "propsToMatch")), edit: pruneText(paths, needs) }),
    "trusted-rpfr": (p, by, spec) => { const r = pattern(p); editFetch(wanted(spec), t => p === "*" ? by : typeof r === "string" ? t.split(r).join(by) : t.replace(r, by || "")); },
    "trusted-replace-xhr-response": (p, by, spec) => { const r = pattern(p); xhr({ m: wanted(spec), edit: t => p === "*" ? by : typeof r === "string" ? t.split(r).join(by) : t.replace(r, by || "") }); },
    rmnt: (name, needle) => { const m = matcher(needle); nodeText(name, t => m(t) ? "" : t); },
    "trusted-rpnt": (name, p, by, ...a) => {
      const r = pattern(p), m = matcher(named(a, "condition")), not = named(a, "excludes"), out = not ? matcher(not) : () => false;
      let left = +named(a, "sedCount") || Infinity;
      nodeText(name, t => { if (left <= 0 || !m(t) || out(t)) return t; const x = t.replace(r, by || ""); if (x !== t) left--; return x; });
    },
    noeval: () => { G.eval = mark({ eval() {} }.eval); },
    "noeval-if": needle => { const m = matcher(needle); replace(G, "eval", (f, self, a) => m(S(a[0])) ? undefined : call(f, self, a)); },
    ra: attrs((e, n) => e.removeAttribute(n)), rc: attrs((e, n) => e.classList.remove(n)),
    "set-attr": (sel, name, v) => { if (/^(\d{0,5}|true|false|)$/.test(v || "")) whenChanged(() => { for (const e of all(sel)) if (e.getAttribute(name) !== (v || "")) e.setAttribute(name, v || ""); }); },
    "trusted-set-attr": (sel, name, v) => whenChanged(() => { for (const e of all(sel)) if (e.getAttribute(name) !== v) e.setAttribute(name, v); }),
    "set-local-storage-item": store("localStorage"), "set-session-storage-item": store("sessionStorage"),
    "trusted-set-local-storage-item": anyStore("localStorage"), "trusted-set-session-storage-item": anyStore("sessionStorage"),
    "set-cookie": cookie(false), "trusted-set-cookie": cookie(true),
    "remove-cookie": needle => { if (!doc) return; const m = matcher(needle, true); const run = () => { for (const c of doc.cookie.split(";")) { const k = c.split("=")[0].trim(); if (k && m(k)) for (const d of ["", "; domain=" + G.location.hostname, "; domain=." + G.location.hostname.replace(/^www\./, "")]) doc.cookie = k + "=; max-age=0; path=/" + d; } }; run(); G.addEventListener("beforeunload", run); G.addEventListener("load", run); },
    "href-sanitizer": (sel, from) => {
      const get = a => {
        const steps = (from || "text").split(/\s+/); let s;
        if (steps[0] === "text") s = a.textContent.trim(); else if (steps[0][0] === "[") s = a.getAttribute(steps[0].slice(1, -1)) || "";
        else if (steps[0][0] === "?") try { s = new URL(a.href).searchParams.get(steps[0].slice(1)) || ""; } catch (e) { return ""; } else return "";
        for (const x of steps.slice(1)) try { if (x === "-base64") s = G.atob(s.replace(/-/g, "+").replace(/_/g, "/")); else if (x[0] === "?") s = new URL(s).searchParams.get(x.slice(1)) || ""; else { const m = pattern(x); if (typeof m !== "string") s = (m.exec(s) || [])[1] || ""; } } catch (e) { return ""; }
        return /^https?:\/\//.test(s) ? s : "";
      };
      whenChanged(() => { for (const a of all(sel)) { const u = get(a); if (u && a.href !== u) a.setAttribute("href", u); } });
    },
    "disable-newtab-links": () => doc && doc.addEventListener("click", e => { const a = e.target && e.target.closest && e.target.closest("a[target=_blank]"); if (a) e.preventDefault(); }, true),
    nowebrtc: () => { for (const k of ["RTCPeerConnection", "webkitRTCPeerConnection"]) if (G[k]) { const C = like(G[k], () => ({ close: noop, createDataChannel: noop, createOffer: noop, setRemoteDescription: noop })); G[k] = C; } },
    "trusted-click-element": (sel, _, delay) => { let n = 0; const run = () => { const e = all(sel)[0]; if (e) e.click(); else if (n++ < 40) later(run, 250); }; later(run, parseInt(delay, 10) || 1); },
    "trusted-suppress-native-method": (path, spec, how) => {
      const t = at(path); if (!t) return;
      const m = spec.split(/\s*\|\s*/).map(x => { const c = x.replace(/^"([\s\S]*)"$/, "$1"); return matcher(c); });
      replace(t[0], t[1], (f, self, a, n) => { if (!m.every((x, i) => i >= a.length ? false : x(typeof a[i] === "object" && a[i] ? a[i].outerHTML || S(a[i]) : S(a[i])))) return call(f, self, a, n); if (how === "abort") abort(); });
    },
    "trusted-replace-argument": (path, i, value, ...a) => {
      const t = at(path), c = constant(value, true), m = matcher(named(a, "condition")); if (!t || !c || !/^\d+$/.test(i)) return;
      replace(t[0], t[1], (f, self, x, n) => { if (x.length > +i && m(S(x[+i]))) x[+i] = c[0]; return call(f, self, x, n); });
    },
    "popads-dummy": () => { for (const k of ["PopAds", "popns"]) O.defineProperty(G, k, { value: {}, configurable: false }); },
    nofab: () => { const C = mark(function FuckAdBlock() {}); const me = { get: (_, k) => k === "onNotDetected" ? f => { later(f, 1); return p; } : k === "on" ? (d, f) => { if (!d) later(f, 1); return p; } : () => p }; const p = new Proxy(C, me); for (const k of ["FuckAdBlock", "BlockAdBlock", "SniffAdBlock", "fuckAdBlock", "blockAdBlock", "sniffAdBlock"]) O.defineProperty(G, k, { get: () => p, set() {} }); },
    nobab: () => { const e = /blockadblock|babasbm|\bbab_/i; replace(G, "eval", (f, self, a) => e.test(S(a[0])) ? undefined : call(f, self, a)); timers("setTimeout", "/\\.bab_elementid|babasbm/"); },
  };
  const ALIAS = {
    "set-constant": "set", "trusted-set-constant": "trusted-set", "abort-on-property-read": "aopr", "abort-on-property-write": "aopw", "abort-current-script": "acs", "abort-current-inline-script": "acs", acis: "acs", "abort-on-stack-trace": "aost",
    "no-setTimeout-if": "nostif", "prevent-setTimeout": "nostif", "setTimeout-defuser": "nostif", "no-setInterval-if": "nosiif", "prevent-setInterval": "nosiif", "setInterval-defuser": "nosiif", "no-requestAnimationFrame-if": "norafif", "prevent-requestAnimationFrame": "norafif",
    "adjust-setTimeout": "nano-stb", "nano-setTimeout-booster": "nano-stb", "adjust-setInterval": "nano-sib", "nano-setInterval-booster": "nano-sib", "addEventListener-defuser": "aeld", "prevent-addEventListener": "aeld",
    "window.open-defuser": "nowoif", "no-window-open-if": "nowoif", "prevent-window-open": "nowoif", "prevent-fetch": "no-fetch-if", "trusted-prevent-fetch": "no-fetch-if", "prevent-xhr": "no-xhr-if", "trusted-prevent-xhr": "no-xhr-if",
    "trusted-replace-fetch-response": "trusted-rpfr", "remove-node-text": "rmnt", "replace-node-text": "trusted-rpnt", rpnt: "trusted-rpnt", "trusted-replace-node-text": "trusted-rpnt", "noeval-silent": "noeval", "silent-noeval": "noeval", "prevent-eval-if": "noeval-if",
    "remove-attr": "ra", "remove-class": "rc", "cookie-remover": "remove-cookie", "nofab.js": "nofab", "fuckadblock.js-3.2.0": "nofab", "bab-defuser": "nobab", "prevent-bab": "nobab", "popads.net": "popads-dummy", "prevent-popads-net": "popads-dummy",
  };

  // Split at commas, but not at `\,` or in quotes around an argument.
  const args = s => {
    const out = [];
    for (let i = 0; i <= s.length;) {
      while (s[i] === " ") i++;
      const q = s[i];
      if (q === "'" || q === '"' || q === "`") { const m = new RegExp("^" + q + "((?:[^" + q + "\\\\]|\\\\[\\s\\S])*)" + q + "\\s*(,|$)").exec(s.slice(i)); if (m) { out.push(m[1].split("\\" + q).join(q)); i += m[0].length; if (!m[2]) break; continue; } }
      let j = i, t = "";
      for (; j < s.length && s[j] !== ","; j++) if (s[j] === "\\" && s[j + 1] === ",") { t += ","; j++; } else t += s[j];
      out.push(t.trim()); i = j + 1;
    }
    return out;
  };

  for (const rule of rules) {
    const [name, ...a] = args(rule), n = name.replace(/\.js$/, "");
    const f = O.hasOwn(F, n) ? F[n] : F[ALIAS[n]];
    if (f) try { f(...a); } catch (e) {}
  }
})
