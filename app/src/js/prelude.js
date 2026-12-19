// SPDX-License-Identifier: AGPL-3.0-or-later
// Raccoon's Web API layer. It runs inside each page's sandboxed QuickJS
// runtime, on top of the native `__rc` host object, which only exposes
// operations on node ids of this page's own document.
(function () {
  "use strict";
  const H = globalThis.__rc;
  delete globalThis.__rc;
  const G = globalThis;

  // ---------------------------------------------------------------------
  // Events
  // ---------------------------------------------------------------------
  class Event {
    constructor(type, init) {
      init = init || {};
      this.type = String(type);
      this.bubbles = !!init.bubbles;
      this.cancelable = !!init.cancelable;
      this.composed = !!init.composed;
      this.defaultPrevented = false;
      this.target = null;
      this.currentTarget = null;
      this.eventPhase = 0;
      this.timeStamp = H.now();
      this.isTrusted = false;
      this._stop = false;
      this._stopNow = false;
    }
    preventDefault() { if (this.cancelable) this.defaultPrevented = true; }
    stopPropagation() { this._stop = true; }
    stopImmediatePropagation() { this._stop = true; this._stopNow = true; }
    composedPath() { const p = []; let n = this.target; while (n) { p.push(n); n = n.parentNode || (n === G.document ? G : null); } return p; }
    get returnValue() { return !this.defaultPrevented; }
    set returnValue(v) { if (!v) this.preventDefault(); }
    get srcElement() { return this.target; }
  }
  Event.NONE = 0; Event.CAPTURING_PHASE = 1; Event.AT_TARGET = 2; Event.BUBBLING_PHASE = 3;
  class CustomEvent extends Event { constructor(t, i) { super(t, i); this.detail = i && i.detail !== undefined ? i.detail : null; } }
  class UIEvent extends Event { constructor(t, i) { super(t, i); this.view = G; this.detail = (i && i.detail) || 0; } }
  class MouseEvent extends UIEvent {
    constructor(t, i) {
      super(t, i); i = i || {};
      this.clientX = i.clientX || 0; this.clientY = i.clientY || 0;
      this.pageX = this.clientX + G.scrollX; this.pageY = this.clientY + G.scrollY;
      this.screenX = this.clientX; this.screenY = this.clientY;
      this.offsetX = 0; this.offsetY = 0; this.x = this.clientX; this.y = this.clientY;
      this.button = i.button || 0; this.buttons = i.buttons || 0;
      this.ctrlKey = !!i.ctrlKey; this.shiftKey = !!i.shiftKey; this.altKey = !!i.altKey; this.metaKey = !!i.metaKey;
      this.relatedTarget = i.relatedTarget || null;
    }
    getModifierState(k) { return k === "Control" ? this.ctrlKey : k === "Shift" ? this.shiftKey : k === "Alt" ? this.altKey : false; }
  }
  class PointerEvent extends MouseEvent { constructor(t, i) { super(t, i); this.pointerId = 1; this.pointerType = "mouse"; this.isPrimary = true; } }
  class KeyboardEvent extends UIEvent {
    constructor(t, i) { super(t, i); i = i || {}; this.key = i.key || ""; this.code = i.code || ""; this.ctrlKey = !!i.ctrlKey; this.shiftKey = !!i.shiftKey; this.altKey = !!i.altKey; this.metaKey = !!i.metaKey; this.repeat = !!i.repeat; this.keyCode = i.keyCode || 0; this.which = this.keyCode; }
    getModifierState() { return false; }
  }
  class FocusEvent extends UIEvent { constructor(t, i) { super(t, i); this.relatedTarget = (i && i.relatedTarget) || null; } }
  class InputEvent extends UIEvent { constructor(t, i) { super(t, i); this.data = (i && i.data) || null; this.inputType = (i && i.inputType) || ""; } }
  class ErrorEvent extends Event { constructor(t, i) { super(t, i); i = i || {}; this.message = i.message || ""; this.error = i.error || null; this.filename = i.filename || ""; } }
  class MessageEvent extends Event { constructor(t, i) { super(t, i); i = i || {}; this.data = i.data; this.origin = i.origin || ""; this.source = i.source || null; } }
  class PopStateEvent extends Event { constructor(t, i) { super(t, i); this.state = i ? i.state : null; } }
  class ProgressEvent extends Event { constructor(t, i) { super(t, i); i = i || {}; this.loaded = i.loaded || 0; this.total = i.total || 0; this.lengthComputable = !!i.lengthComputable; } }

  const LISTENERS = new WeakMap();
  function focusTo(el) {
    const o = G.document._focus;
    if (o === el) return;
    G.document._focus = el;
    if (o) { o.dispatchEvent(new FocusEvent("blur", { relatedTarget: el })); o.dispatchEvent(new FocusEvent("focusout", { bubbles: true, relatedTarget: el })); }
    if (el) { el.dispatchEvent(new FocusEvent("focus", { relatedTarget: o })); el.dispatchEvent(new FocusEvent("focusin", { bubbles: true, relatedTarget: o })); }
  }
  const recv = t => (t === undefined || t === null || (typeof t !== "object" && typeof t !== "function")) ? G : t;
  class EventTarget {
    addEventListener(type, cb, opts) {
      if (!cb) return;
      if (recv(this) !== this) return EventTarget.prototype.addEventListener.call(G, type, cb, opts);
      let m = LISTENERS.get(this); if (!m) { m = new Map(); LISTENERS.set(this, m); }
      let l = m.get(type); if (!l) { l = []; m.set(type, l); }
      const capture = typeof opts === "boolean" ? opts : !!(opts && opts.capture);
      if (l.some(e => e.cb === cb && e.capture === capture)) return;
      const entry = { cb, capture, once: !!(opts && opts.once) };
      l.push(entry);
      if (opts && opts.signal && opts.signal.addEventListener) opts.signal.addEventListener("abort", () => this.removeEventListener(type, cb, opts));
    }
    removeEventListener(type, cb, opts) {
      if (recv(this) !== this) return EventTarget.prototype.removeEventListener.call(G, type, cb, opts);
      const m = LISTENERS.get(this); if (!m) return;
      const l = m.get(type); if (!l) return;
      const capture = typeof opts === "boolean" ? opts : !!(opts && opts.capture);
      const i = l.findIndex(e => e.cb === cb && e.capture === capture);
      if (i >= 0) l.splice(i, 1);
    }
    dispatchEvent(ev) {
      if (recv(this) !== this) return EventTarget.prototype.dispatchEvent.call(G, ev);
      ev.target = this;
      const path = [];
      let n = this.parentNode || (this === G.document ? G : null);
      while (n) { path.push(n); n = n.parentNode || (n === G.document ? G : null); }
      ev.eventPhase = 1;
      for (let i = path.length - 1; i >= 0 && !ev._stop; i--) invoke(path[i], ev, true);
      ev.eventPhase = 2;
      if (!ev._stop) invoke(this, ev, true, true);
      if (!ev._stop) invoke(this, ev, false, true);
      if (ev.bubbles) { ev.eventPhase = 3; for (let i = 0; i < path.length && !ev._stop; i++) invoke(path[i], ev, false); }
      ev.eventPhase = 0; ev.currentTarget = null;
      return !ev.defaultPrevented;
    }
  }
  function invoke(target, ev, capture, atTarget) {
    ev.currentTarget = target;
    const m = LISTENERS.get(target);
    const l = m && m.get(ev.type);
    if (l) {
      for (const e of l.slice()) {
        if (!atTarget && e.capture !== capture) continue;
        if (atTarget && e.capture !== capture) continue;
        if (e.once) target.removeEventListener(ev.type, e.cb, e.capture);
        try {
          if (typeof e.cb === "function") e.cb.call(target, ev); else if (e.cb && e.cb.handleEvent) e.cb.handleEvent(ev);
        } catch (err) { reportError(err); }
        if (ev._stopNow) break;
      }
    }
    // on<event> handler properties and attributes.
    if (!capture || atTarget) {
      const h = target["on" + ev.type];
      if (typeof h === "function" && !(capture && atTarget)) {
        try { if (h.call(target, ev) === false) ev.preventDefault(); } catch (err) { reportError(err); }
      }
    }
  }
  function reportError(err) {
    try { H.log(2, (err && err.stack) ? String(err) + "\n" + err.stack : String(err)); } catch (e) {}
  }

  // ---------------------------------------------------------------------
  // Nodes
  // ---------------------------------------------------------------------
  const WRAP = new Map();
  function wrap(id) {
    if (id === null || id === undefined || id < 0) return null;
    let w = WRAP.get(id);
    if (w) return w;
    const t = H.nodeType(id);
    if (t === 9) return G.document;
    if (t === 1) {
      const name = H.nodeName(id);
      const def = CE.get(name);
      if (def) return upgrade(id, def);
      const C = ELEMENT_CLASSES[name] || (H.isSvg(id) ? SVGElement : HTMLElement);
      w = Object.create(C.prototype);
    } else if (t === 3) w = Object.create(Text.prototype);
    else if (t === 8) w = Object.create(Comment.prototype);
    else if (t === 11) w = Object.create(DocumentFragment.prototype);
    else w = Object.create(Node.prototype);
    w._id = id;
    WRAP.set(id, w);
    return w;
  }
  const idOf = n => (n && n._id !== undefined ? n._id : -1);
  function changed(kind, target, extra) { queueMutation(kind, target, extra); }

  class NodeList extends Array {
    item(i) { return this[i] || null; }
  }
  const list = ids => { const l = new NodeList(); for (const i of ids) l.push(wrap(i)); return l; };

  function toNode(x) {
    if (x instanceof Node) return x;
    return G.document.createTextNode(String(x));
  }

  class Node extends EventTarget {
    get nodeType() { return H.nodeType(this._id); }
    get nodeName() { const t = this.nodeType; return t === 1 ? this.tagName : t === 3 ? "#text" : t === 8 ? "#comment" : t === 9 ? "#document" : t === 11 ? "#document-fragment" : ""; }
    get parentNode() { return wrap(H.parent(this._id)); }
    get parentElement() { const p = this.parentNode; return p && p.nodeType === 1 ? p : null; }
    get childNodes() { return list(H.children(this._id)); }
    get firstChild() { const c = H.children(this._id); return c.length ? wrap(c[0]) : null; }
    get lastChild() { const c = H.children(this._id); return c.length ? wrap(c[c.length - 1]) : null; }
    get nextSibling() { return wrap(H.sibling(this._id, 1, false)); }
    get previousSibling() { return wrap(H.sibling(this._id, -1, false)); }
    get ownerDocument() { return G.document; }
    get isConnected() { return H.connected(this._id); }
    get textContent() { return H.text(this._id); }
    set textContent(v) {
      const t = this.nodeType;
      // On Text/Comment nodes this replaces the data (DOM §4.4): a
      // characterData mutation, which e.g. Polymer's microtask queue uses.
      if (t === 3 || t === 8) { H.setText(this._id, v == null ? "" : String(v)); changed("characterData", this); return; }
      H.setText(this._id, v == null ? "" : String(v)); changed("childList", this);
    }
    get nodeValue() { const t = this.nodeType; return t === 3 || t === 8 ? H.text(this._id) : null; }
    set nodeValue(v) { const t = this.nodeType; if (t === 3 || t === 8) { H.setText(this._id, String(v)); changed("characterData", this); } }
    hasChildNodes() { return H.children(this._id).length > 0; }
    getRootNode() { let n = this; while (n.parentNode) n = n.parentNode; return n; }
    contains(o) { return !!o && H.contains(this._id, idOf(o)); }
    appendChild(c) { return this.insertBefore(c, null); }
    insertBefore(c, ref) {
      if (c instanceof DocumentFragment) { for (const k of c.childNodes) this.insertBefore(k, ref); return c; }
      if (!H.insert(this._id, idOf(c), ref ? idOf(ref) : -1)) throw new DOMException("HierarchyRequestError", "HierarchyRequestError");
      afterInsert(c);
      changed("childList", this, { added: c });
      return c;
    }
    removeChild(c) { const was = CE.size && c.isConnected; H.remove(idOf(c)); if (was) ceConnected(c, false); changed("childList", this, { removed: c }); return c; }
    replaceChild(n, o) { this.insertBefore(n, o); this.removeChild(o); return o; }
    cloneNode(deep) {
      const c = wrap(H.clone(this._id, !!deep));
      if (deep) cloneTemplateContents(this, c);
      return c;
    }
    isEqualNode(o) { return !!o && this.nodeType === o.nodeType && (this.outerHTML || this.textContent) === (o.outerHTML || o.textContent); }
    isSameNode(o) { return this === o; }
    compareDocumentPosition(o) { return H.comparePosition(this._id, idOf(o)); }
    normalize() {}
    get baseURI() { return G.location.href; }
  }
  Node.ELEMENT_NODE = 1; Node.TEXT_NODE = 3; Node.COMMENT_NODE = 8; Node.DOCUMENT_NODE = 9; Node.DOCUMENT_FRAGMENT_NODE = 11;
  Node.DOCUMENT_POSITION_DISCONNECTED = 1; Node.DOCUMENT_POSITION_PRECEDING = 2; Node.DOCUMENT_POSITION_FOLLOWING = 4;
  Node.DOCUMENT_POSITION_CONTAINS = 8; Node.DOCUMENT_POSITION_CONTAINED_BY = 16;

  // ChildNode / ParentNode mixins
  const childMixin = {
    remove() { const p = this.parentNode; if (p) p.removeChild(this); },
    before(...n) { const p = this.parentNode; if (p) for (const x of n) p.insertBefore(toNode(x), this); },
    after(...n) { const p = this.parentNode; if (!p) return; let ref = this.nextSibling; for (const x of n) p.insertBefore(toNode(x), ref); },
    replaceWith(...n) { const p = this.parentNode; if (!p) return; this.before(...n); this.remove(); },
  };
  const parentMixin = {
    get children() { return list(H.children(this._id).filter(i => H.nodeType(i) === 1)); },
    get childElementCount() { return H.children(this._id).filter(i => H.nodeType(i) === 1).length; },
    get firstElementChild() { const c = H.children(this._id).find(i => H.nodeType(i) === 1); return c === undefined ? null : wrap(c); },
    get lastElementChild() { const c = H.children(this._id).filter(i => H.nodeType(i) === 1); return c.length ? wrap(c[c.length - 1]) : null; },
    append(...n) { for (const x of n) this.appendChild(toNode(x)); },
    prepend(...n) { const f = this.firstChild; for (const x of n) this.insertBefore(toNode(x), f); },
    replaceChildren(...n) { for (const c of this.childNodes) this.removeChild(c); this.append(...n); },
    querySelector(s) { const r = H.query(this._id, String(s), true); if (r === null) throw new DOMException(qsContext(this, "querySelector") + ": '" + s + "' is not a valid selector", "SyntaxError"); return r.length ? wrap(r[0]) : null; },
    querySelectorAll(s) { const r = H.query(this._id, String(s), false); if (r === null) throw new DOMException(qsContext(this, "querySelectorAll") + ": '" + s + "' is not a valid selector", "SyntaxError"); return list(r); },
    getElementsByTagName(t) { return list(H.query(this._id, t === "*" ? "*" : String(t).replace(/[^\w-]/g, ""), false) || []); },
    getElementsByClassName(c) { const sel = String(c).trim().split(/\s+/).filter(Boolean).map(x => "." + CSS.escape(x)).join(""); return sel ? list(H.query(this._id, sel, false) || []) : new NodeList(); },
  };
  function mixin(C, m) { for (const k of Object.getOwnPropertyNames(m)) Object.defineProperty(C.prototype, k, Object.getOwnPropertyDescriptor(m, k)); }

  class CharacterData extends Node {
    get data() { return H.text(this._id); }
    set data(v) { H.setText(this._id, String(v)); changed("characterData", this); }
    get length() { return this.data.length; }
    appendData(s) { this.data += s; }
    get nextElementSibling() { return wrap(H.sibling(this._id, 1, true)); }
    get previousElementSibling() { return wrap(H.sibling(this._id, -1, true)); }
  }
  mixin(CharacterData, childMixin);
  class Text extends CharacterData {
    constructor(s) { super(); const t = wrap(H.createText(s === undefined ? "" : String(s))); return t; }
    get wholeText() { return this.data; }
    splitText(o) { const d = this.data; this.data = d.slice(0, o); const t = G.document.createTextNode(d.slice(o)); this.after(t); return t; }
  }
  class Comment extends CharacterData { constructor(s) { super(); return wrap(H.createComment(String(s || ""))); } }
  class DocumentFragment extends Node {
    constructor() { super(); return wrap(H.createFragment()); }
    getElementById(id) { const r = H.query(this._id, "#" + CSS.escape(String(id)), true); return r && r.length ? wrap(r[0]) : null; }
  }
  mixin(DocumentFragment, parentMixin);

  // --- attributes, classList, dataset, style ---------------------------
  class DOMTokenList {
    constructor(el, attr) { this._el = el; this._attr = attr; }
    _get() { return (this._el.getAttribute(this._attr) || "").split(/\s+/).filter(Boolean); }
    _set(a) { this._el.setAttribute(this._attr, a.join(" ")); }
    get length() { return this._get().length; }
    get value() { return this._el.getAttribute(this._attr) || ""; }
    set value(v) { this._el.setAttribute(this._attr, v); }
    item(i) { return this._get()[i] || null; }
    contains(c) { return this._get().includes(String(c)); }
    add(...c) { const a = this._get(); let ch = false; for (const x of c) if (!a.includes(x)) { a.push(x); ch = true; } if (ch || !this._el.hasAttribute(this._attr)) this._set(a); }
    remove(...c) { const a = this._get(); const b = a.filter(x => !c.includes(x)); if (b.length !== a.length) this._set(b); }
    toggle(c, force) { const has = this.contains(c); const want = force === undefined ? !has : !!force; if (want && !has) this.add(c); else if (!want && has) this.remove(c); return want; }
    replace(a, b) { const l = this._get(); const i = l.indexOf(a); if (i < 0) return false; l[i] = b; this._set(l); return true; }
    supports() { return true; }
    forEach(f, t) { this._get().forEach(f, t); }
    entries() { return this._get().entries(); }
    keys() { return this._get().keys(); }
    values() { return this._get().values(); }
    [Symbol.iterator]() { return this._get()[Symbol.iterator](); }
    toString() { return this.value; }
  }
  const camelToKebab = s => s.replace(/[A-Z]/g, m => "-" + m.toLowerCase());
  const kebabToCamel = s => s.replace(/-([a-z])/g, (_, c) => c.toUpperCase());

  function parseStyle(text) {
    const out = new Map();
    for (const part of String(text || "").split(";")) {
      const i = part.indexOf(":");
      if (i < 0) continue;
      const k = part.slice(0, i).trim().toLowerCase();
      const v = part.slice(i + 1).trim();
      if (k) out.set(k, v);
    }
    return out;
  }
  class CSSStyleDeclaration {
    constructor(el) { this._el = el; }
    _map() { return parseStyle(this._el ? this._el.getAttribute("style") : ""); }
    _save(m) { if (!this._el) return; const s = [...m].map(([k, v]) => k + ": " + v).join("; "); if (s) this._el.setAttribute("style", s); else this._el.removeAttribute("style"); }
    getPropertyValue(p) { const v = this._map().get(String(p).toLowerCase()); return v === undefined ? "" : v.replace(/\s*!important$/, ""); }
    getPropertyPriority(p) { const v = this._map().get(String(p).toLowerCase()); return v && /!important$/.test(v) ? "important" : ""; }
    setProperty(p, v, prio) {
      p = String(p); if (!p.startsWith("--")) p = p.toLowerCase();
      const m = this._map();
      if (v === null || v === undefined || v === "") m.delete(p); else m.set(p, String(v) + (prio === "important" ? " !important" : ""));
      this._save(m);
    }
    removeProperty(p) { const m = this._map(); const old = m.get(p) || ""; m.delete(p); this._save(m); return old; }
    get cssText() { return this._el ? this._el.getAttribute("style") || "" : ""; }
    set cssText(v) { if (this._el) { if (v) this._el.setAttribute("style", String(v)); else this._el.removeAttribute("style"); } }
    get length() { return this._map().size; }
    item(i) { return [...this._map().keys()][i] || ""; }
  }
  const styleProxy = el => new Proxy(new CSSStyleDeclaration(el), {
    get(t, k) {
      if (typeof k !== "string" || k in t) { const v = t[k]; return typeof v === "function" ? v.bind(t) : v; }
      return t.getPropertyValue(k.startsWith("--") ? k : camelToKebab(k.replace(/^css(?=[A-Z])/, "")));
    },
    set(t, k, v) {
      if (typeof k !== "string" || k in t) { t[k] = v; return true; }
      t.setProperty(k.startsWith("--") ? k : camelToKebab(k.replace(/^css(?=[A-Z])/, "")), v);
      return true;
    },
  });
  const datasetProxy = el => new Proxy({}, {
    get(_, k) { if (typeof k !== "string") return undefined; const v = el.getAttribute("data-" + camelToKebab(k)); return v === null ? undefined : v; },
    set(_, k, v) { el.setAttribute("data-" + camelToKebab(k), String(v)); return true; },
    deleteProperty(_, k) { el.removeAttribute("data-" + camelToKebab(k)); return true; },
    has(_, k) { return el.hasAttribute("data-" + camelToKebab(String(k))); },
    ownKeys() { return el.getAttributeNames().filter(n => n.startsWith("data-")).map(n => kebabToCamel(n.slice(5))); },
    getOwnPropertyDescriptor(_, k) { const v = el.getAttribute("data-" + camelToKebab(String(k))); return v === null ? undefined : { value: v, enumerable: true, configurable: true, writable: true }; },
  });

  class Attr { constructor(el, name, value) { this.ownerElement = el; this.name = name; this.localName = name; this._value = value; } get value() { return this._value; } set value(v) { this.ownerElement.setAttribute(this.name, v); this._value = v; } get nodeValue() { return this._value; } }
  class NamedNodeMap extends Array { getNamedItem(n) { return this.find(a => a.name === n) || null; } item(i) { return this[i] || null; } }

  const STYLES = new WeakMap(), CLASSLISTS = new WeakMap(), DATASETS = new WeakMap();
  class Element extends Node {
    get tagName() { const n = H.nodeName(this._id); return H.isSvg(this._id) ? n : n.toUpperCase(); }
    get localName() { return H.nodeName(this._id); }
    get namespaceURI() { return H.isSvg(this._id) ? "http://www.w3.org/2000/svg" : "http://www.w3.org/1999/xhtml"; }
    get prefix() { return null; }
    get id() { return this.getAttribute("id") || ""; }
    set id(v) { this.setAttribute("id", v); }
    get className() { return this.getAttribute("class") || ""; }
    set className(v) { this.setAttribute("class", v); }
    get classList() { let c = CLASSLISTS.get(this); if (!c) { c = new DOMTokenList(this, "class"); CLASSLISTS.set(this, c); } return c; }
    get dataset() { let d = DATASETS.get(this); if (!d) { d = datasetProxy(this); DATASETS.set(this, d); } return d; }
    get style() { let s = STYLES.get(this); if (!s) { s = styleProxy(this); STYLES.set(this, s); } return s; }
    set style(v) { this.setAttribute("style", String(v)); }
    get attributes() { const m = new NamedNodeMap(); for (const [k, v] of H.attrs(this._id)) m.push(new Attr(this, k, v)); return m; }
    getAttribute(n) { return H.getAttr(this._id, String(n).toLowerCase()); }
    getAttributeNS(_, n) { return this.getAttribute(n); }
    getAttributeNames() { return H.attrs(this._id).map(a => a[0]); }
    getAttributeNode(n) { const v = this.getAttribute(n); return v === null ? null : new Attr(this, n, v); }
    hasAttribute(n) { return H.getAttr(this._id, String(n).toLowerCase()) !== null; }
    hasAttributes() { return H.attrs(this._id).length > 0; }
    setAttribute(n, v) {
      n = String(n).toLowerCase(); v = String(v);
      const old = H.getAttr(this._id, n);
      H.setAttr(this._id, n, v);
      changed("attributes", this, { attributeName: n, oldValue: old });
      attrHook(this, n);
      if (CE.size) { const def = CE.get(this.localName); if (def && def.observed.includes(n)) ceCall(this, "attributeChangedCallback", n, old, v); }
    }
    setAttributeNS(_, n, v) { this.setAttribute(n, v); }
    removeAttribute(n) {
      n = String(n).toLowerCase(); const old = H.getAttr(this._id, n); if (old === null) return;
      H.removeAttr(this._id, n); changed("attributes", this, { attributeName: n, oldValue: old });
      if (CE.size) { const def = CE.get(this.localName); if (def && def.observed.includes(n)) ceCall(this, "attributeChangedCallback", n, old, null); }
    }
    removeAttributeNS(_, n) { this.removeAttribute(n); }
    toggleAttribute(n, f) { const has = this.hasAttribute(n); const want = f === undefined ? !has : !!f; if (want && !has) this.setAttribute(n, ""); else if (!want && has) this.removeAttribute(n); return want; }
    get innerHTML() { return H.html(this._id, false); }
    set innerHTML(v) { H.setHTML(this._id, String(v == null ? "" : v)); afterInsert(this, true); changed("childList", this); }
    get outerHTML() { return H.html(this._id, true); }
    set outerHTML(v) { const p = this.parentNode; if (!p) return; const t = G.document.createElement("template"); t.innerHTML = v; const f = t.content; p.insertBefore(f, this); this.remove(); }
    insertAdjacentHTML(pos, html) {
      const t = G.document.createElement("template"); t.innerHTML = html; const frag = t.content;
      this.insertAdjacentElement(pos, frag);
    }
    insertAdjacentElement(pos, el) {
      switch (String(pos).toLowerCase()) {
        case "beforebegin": if (this.parentNode) this.parentNode.insertBefore(el, this); break;
        case "afterbegin": this.insertBefore(el, this.firstChild); break;
        case "beforeend": this.appendChild(el); break;
        case "afterend": if (this.parentNode) this.parentNode.insertBefore(el, this.nextSibling); break;
      }
      return el;
    }
    insertAdjacentText(pos, text) { this.insertAdjacentElement(pos, G.document.createTextNode(text)); }
    get nextElementSibling() { return wrap(H.sibling(this._id, 1, true)); }
    get previousElementSibling() { return wrap(H.sibling(this._id, -1, true)); }
    matches(s) { const r = H.matches(this._id, String(s)); if (r === null) throw new DOMException(qsContext(this, "matches") + ": '" + s + "' is not a valid selector", "SyntaxError"); return r; }
    webkitMatchesSelector(s) { return this.matches(s); }
    closest(s) { let n = this; while (n && n.nodeType === 1) { if (n.matches(s)) return n; n = n.parentNode; } return null; }
    getBoundingClientRect() { const r = H.rect(this._id); return new DOMRect(r[0] - G.scrollX, r[1] - G.scrollY, r[2], r[3]); }
    getClientRects() { const r = this.getBoundingClientRect(); return r.width || r.height ? [r] : []; }
    get offsetWidth() { return Math.round(H.rect(this._id)[2]); }
    get offsetHeight() { return Math.round(H.rect(this._id)[3]); }
    get offsetLeft() { return Math.round(H.rect(this._id)[0]); }
    get offsetTop() { return Math.round(H.rect(this._id)[1]); }
    get offsetParent() { return this.parentElement; }
    get clientWidth() { return this.offsetWidth; }
    get clientHeight() { return this.offsetHeight; }
    get clientLeft() { return 0; }
    get clientTop() { return 0; }
    get scrollWidth() { return this.offsetWidth; }
    get scrollHeight() { return this.offsetHeight; }
    get scrollTop() { return 0; } set scrollTop(v) {}
    get scrollLeft() { return 0; } set scrollLeft(v) {}
    scrollIntoView() { H.scrollTo(H.rect(this._id)[1]); ioSchedule(0); }
    scrollTo() {} scrollBy() {} scroll() {}
    focus() { if (G.document._focus !== this) { H.setFocus(this._id); focusTo(this); } }
    blur() { if (G.document._focus === this) { H.setFocus(-1); focusTo(null); } }
    click() { this.dispatchEvent(new MouseEvent("click", { bubbles: true, cancelable: true })); }
    attachShadow() { const f = G.document.createDocumentFragment(); this.shadowRoot = null; return f; }
    animate() { return { finished: Promise.resolve(), cancel() {}, play() {}, pause() {}, finish() {}, addEventListener() {}, onfinish: null }; }
    getAnimations() { return []; }
    requestFullscreen() { return Promise.reject(new Error("not supported")); }
    setPointerCapture() {} releasePointerCapture() {} hasPointerCapture() { return false; }
    get slot() { return ""; }
    get assignedSlot() { return null; }
  }
  mixin(Element, childMixin);
  mixin(Element, parentMixin);

  // Reflected HTML attributes.
  const reflect = (C, props) => { for (const p of props) { const a = p.toLowerCase(); Object.defineProperty(C.prototype, p, { get() { const v = this.getAttribute(a); return v === null ? "" : v; }, set(v) { this.setAttribute(a, v); }, configurable: true }); } };
  const reflectBool = (C, props) => { for (const p of props) { const a = p.toLowerCase(); Object.defineProperty(C.prototype, p, { get() { return this.hasAttribute(a); }, set(v) { if (v) this.setAttribute(a, ""); else this.removeAttribute(a); }, configurable: true }); } };
  const reflectUrl = (C, props) => { for (const p of props) { const a = p.toLowerCase(); Object.defineProperty(C.prototype, p, { get() { const v = this.getAttribute(a); if (v === null) return ""; try { return new URL(v, G.document.baseURI).href; } catch (e) { return v; } }, set(v) { this.setAttribute(a, v); }, configurable: true }); } };

  // Custom elements.
  const CE = new Map(), CE_BY_CTOR = new Map(), CE_WAIT = new Map();
  let UPGRADING = -1;
  // The wrapper being upgraded: scripts may already hold it, so it keeps
  // its identity (only its prototype changes), as in browsers.
  let UPGRADE_OBJ = null;
  function upgrade(id, def) {
    UPGRADING = id;
    UPGRADE_OBJ = WRAP.get(id) || null;
    let el;
    try { el = new def.C(); }
    catch (e) { reportError(e); el = null; }
    UPGRADING = -1;
    UPGRADE_OBJ = null;
    if (!el || el._id !== id) { el = WRAP.get(id) || Object.create(def.C.prototype); Object.setPrototypeOf(el, def.C.prototype); el._id = id; }
    WRAP.set(id, el);
    return el;
  }
  function ceCall(el, cb, ...args) {
    const f = el && el[cb];
    if (typeof f === "function") { try { f.apply(el, args); } catch (e) { reportError(e); } }
  }
  function ceConnected(node, on) {
    const ids = node.nodeType === 1 ? [node._id] : [];
    if (node.nodeType === 1 || node.nodeType === 11) ids.push(...H.descendantElements(node._id));
    for (const id of ids) {
      if (!CE.has(H.nodeName(id))) continue;
      ceCall(wrap(id), on ? "connectedCallback" : "disconnectedCallback");
    }
  }

  class HTMLElement extends Element {
    constructor() {
      super();
      if (UPGRADING >= 0 && UPGRADE_OBJ) {
        const old = UPGRADE_OBJ;
        UPGRADE_OBJ = null; UPGRADING = -1;
        Object.setPrototypeOf(old, new.target.prototype);
        return old;
      }
      if (UPGRADING >= 0) { this._id = UPGRADING; UPGRADING = -1; }
      else {
        const name = CE_BY_CTOR.get(new.target);
        if (!name) throw new TypeError("Illegal constructor");
        this._id = H.createElement(name, false);
      }
      WRAP.set(this._id, this);
    }
    attachInternals() { return { setFormValue() {}, setValidity() {}, states: new Set(), form: null, labels: [], checkValidity: () => true, reportValidity: () => true }; }
    get title() { return this.getAttribute("title") || ""; } set title(v) { this.setAttribute("title", v); }
    get lang() { return this.getAttribute("lang") || ""; } set lang(v) { this.setAttribute("lang", v); }
    get dir() { return this.getAttribute("dir") || ""; } set dir(v) { this.setAttribute("dir", v); }
    get hidden() { return this.hasAttribute("hidden"); } set hidden(v) { if (v) this.setAttribute("hidden", ""); else this.removeAttribute("hidden"); }
    get tabIndex() { return parseInt(this.getAttribute("tabindex") || "-1", 10); } set tabIndex(v) { this.setAttribute("tabindex", v); }
    get innerText() { return this.textContent; } set innerText(v) { this.textContent = v; }
    get outerText() { return this.textContent; }
    get contentEditable() { return this.getAttribute("contenteditable") || "inherit"; } set contentEditable(v) { this.setAttribute("contenteditable", v); }
    get isContentEditable() { return this.hasAttribute("contenteditable"); }
    get draggable() { return this.getAttribute("draggable") === "true"; } set draggable(v) { this.setAttribute("draggable", String(!!v)); }
    get accessKey() { return ""; }
    get inert() { return this.hasAttribute("inert"); } set inert(v) { if (v) this.setAttribute("inert", ""); else this.removeAttribute("inert"); }
    get popover() { return this.getAttribute("popover"); } set popover(v) { this.setAttribute("popover", v); }
    showPopover() {} hidePopover() {} togglePopover() {}
  }
  class SVGElement extends Element {
    get className() { const v = this.getAttribute("class") || ""; return { baseVal: v, animVal: v }; }
    set className(v) { this.setAttribute("class", v); }
    getBBox() { const r = H.rect(this._id); return new DOMRect(0, 0, r[2], r[3]); }
    get ownerSVGElement() { return this.closest("svg"); }
  }
  class HTMLAnchorElement extends HTMLElement {
    get href() { const v = this.getAttribute("href"); if (v === null) return ""; try { return new URL(v, G.document.baseURI).href; } catch (e) { return v; } }
    set href(v) { this.setAttribute("href", v); }
    get _u() { try { return new URL(this.href); } catch (e) { return null; } }
    get protocol() { const u = this._u; return u ? u.protocol : ":"; }
    get host() { const u = this._u; return u ? u.host : ""; }
    get hostname() { const u = this._u; return u ? u.hostname : ""; }
    get port() { const u = this._u; return u ? u.port : ""; }
    get pathname() { const u = this._u; return u ? u.pathname : ""; }
    get search() { const u = this._u; return u ? u.search : ""; }
    get hash() { const u = this._u; return u ? u.hash : ""; }
    get origin() { const u = this._u; return u ? u.origin : ""; }
    toString() { return this.href; }
  }
  reflect(HTMLAnchorElement, ["target", "rel", "download", "hreflang", "type"]);
  // Image load state: 0 none, 1 pending, 2 loaded, 3 failed.
  const IMG_FIRED = new WeakMap();
  function imgEvent(el, ok) {
    const src = el.getAttribute("src") || "";
    if (IMG_FIRED.get(el) === src) return;
    IMG_FIRED.set(el, src);
    const ev = new Event(ok ? "load" : "error");
    ev.isTrusted = true;
    el.dispatchEvent(ev);
  }
  G.__rcImageDone = function (ids, ok) { for (const id of ids) { const el = wrap(id); if (el) imgEvent(el, ok); } };
  // A source that is already loaded (or failed) still fires its event.
  function imgCheckCached(el) {
    setTimeout(() => {
      const s = H.imageState(el._id);
      if (s === 2 || s === 3) imgEvent(el, s === 2);
      else if (s === 0 && !el.isConnected && el.hasAttribute("src")) { if (!H.loadDetachedImage(el._id)) imgEvent(el, false); }
    }, 0);
  }
  class HTMLImageElement extends HTMLElement {
    get complete() { return H.imageState(this._id) !== 1; }
    get naturalWidth() { return H.imageSize(this._id)[0]; }
    get naturalHeight() { return H.imageSize(this._id)[1]; }
    get width() { return this.offsetWidth || this.naturalWidth; } set width(v) { this.setAttribute("width", v); }
    get height() { return this.offsetHeight || this.naturalHeight; } set height(v) { this.setAttribute("height", v); }
    get currentSrc() { return this.src; }
    decode() { return Promise.resolve(); }
  }
  reflectUrl(HTMLImageElement, ["src"]);
  reflect(HTMLImageElement, ["alt", "srcset", "sizes", "loading", "decoding", "crossOrigin", "referrerPolicy", "useMap"]);
  class HTMLScriptElement extends HTMLElement {
    get text() { return this.textContent; } set text(v) { this.textContent = v; }
  }
  reflectUrl(HTMLScriptElement, ["src"]);
  reflect(HTMLScriptElement, ["type", "charset", "crossOrigin", "integrity", "nonce", "referrerPolicy"]);
  reflectBool(HTMLScriptElement, ["async", "defer", "noModule"]);
  class HTMLLinkElement extends HTMLElement { get relList() { return new DOMTokenList(this, "rel"); } get sheet() { return null; } }
  reflectUrl(HTMLLinkElement, ["href"]);
  reflect(HTMLLinkElement, ["rel", "media", "type", "as", "crossOrigin", "integrity", "sizes", "hreflang"]);
  const SHEETS = new WeakMap();
  let ADOPTED = [];
  class CSSStyleSheet {
    constructor() { this._rules = []; this._owner = null; this.disabled = false; this.media = { mediaText: "", length: 0 }; this.href = null; this.title = null; this.type = "text/css"; }
    get cssRules() { return this._rules.map(t => ({ cssText: t, selectorText: t.slice(0, t.indexOf("{")).trim(), style: {}, type: 1 })); }
    get rules() { return this.cssRules; }
    get ownerNode() { return this._owner; }
    insertRule(rule, index) {
      rule = String(rule);
      if (index === undefined) index = 0;
      if (index < 0 || index > this._rules.length) throw new DOMException("index out of range", "IndexSizeError");
      if (!/[{}]/.test(rule) && !/^\s*@import/.test(rule)) throw new DOMException("Failed to parse the rule", "SyntaxError");
      this._rules.splice(index, 0, rule); this._sync(); return index;
    }
    deleteRule(i) { if (i < 0 || i >= this._rules.length) throw new DOMException("index out of range", "IndexSizeError"); this._rules.splice(i, 1); this._sync(); }
    addRule(sel, style, i) { this.insertRule(sel + "{" + style + "}", i === undefined ? this._rules.length : i); return -1; }
    removeRule(i) { this.deleteRule(i || 0); }
    replaceSync(text) { this._rules = String(text) ? [String(text)] : []; this._sync(); }
    replace(text) { this.replaceSync(text); return Promise.resolve(this); }
    _sync() {
      if (this._owner) H.setSheetText(this._owner._id, this._rules.join("\n"));
      else if (ADOPTED.includes(this)) syncAdopted();
    }
  }
  function syncAdopted() { H.setAdoptedCss(ADOPTED.map(s => s._rules.join("\n")).join("\n")); }
  class HTMLStyleElement extends HTMLElement {
    get sheet() {
      if (!this.isConnected) return null;
      let s = SHEETS.get(this);
      if (!s) { s = new CSSStyleSheet(); s._owner = this; SHEETS.set(this, s); }
      return s;
    }
  }
  reflect(HTMLStyleElement, ["media", "type"]);
  // A template's content is one persistent fragment (scripts such as
  // Polymer edit it and stamp copies). Parsed children move into it on
  // first use; markup assigned later replaces it.
  const TEMPLATE_CONTENT = new WeakMap();
  // The host clones the tree but not template contents (they live in
  // fragments outside it): copy them for every nested template.
  function cloneTemplateContents(src, dst) {
    if ((src.nodeType !== 1 && src.nodeType !== 11) || !src.querySelectorAll) return;
    const a = src.querySelectorAll("template");
    if (!a.length) return;
    const b = dst.querySelectorAll("template");
    for (let i = 0; i < a.length && i < b.length; i++) {
      if (TEMPLATE_CONTENT.has(a[i]) && !a[i].firstChild) TEMPLATE_CONTENT.set(b[i], a[i].content.cloneNode(true));
    }
  }
  class HTMLTemplateElement extends HTMLElement {
    get content() {
      let f = TEMPLATE_CONTENT.get(this);
      const kids = this.childNodes;
      if (!f || kids.length) {
        if (!f) { f = G.document.createDocumentFragment(); TEMPLATE_CONTENT.set(this, f); }
        else if (kids.length) while (f.firstChild) f.removeChild(f.firstChild);
        for (const c of Array.from(kids)) f.appendChild(c);
      }
      return f;
    }
    cloneNode(deep) {
      const c = wrap(H.clone(this._id, false));
      if (deep) TEMPLATE_CONTENT.set(c, this.content.cloneNode(true));
      return c;
    }
    get innerHTML() {
      const esc = t => t.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;");
      return Array.from(this.content.childNodes).map(n => n.nodeType === 1 ? n.outerHTML : n.nodeType === 3 ? esc(n.data) : n.nodeType === 8 ? "<!--" + n.data + "-->" : "").join("");
    }
    set innerHTML(v) {
      Object.getOwnPropertyDescriptor(Element.prototype, "innerHTML").set.call(this, v);
      void this.content;
    }
    get outerHTML() {
      const h = H.html(this._id, true), end = h.lastIndexOf("</template>");
      return end < 0 ? h : h.slice(0, end) + this.innerHTML + h.slice(end);
    }
  }
  class HTMLInputElement extends HTMLElement {
    get value() { const v = H.formValue(this._id); return v === null ? (this.getAttribute("value") || "") : v; }
    set value(v) { H.setFormValue(this._id, String(v)); }
    get checked() { const c = H.formChecked(this._id); return c === null ? this.hasAttribute("checked") : c; }
    set checked(v) { H.setFormChecked(this._id, !!v); }
    get defaultValue() { return this.getAttribute("value") || ""; } set defaultValue(v) { this.setAttribute("value", v); }
    get defaultChecked() { return this.hasAttribute("checked"); }
    get type() { return (this.getAttribute("type") || "text").toLowerCase(); } set type(v) { this.setAttribute("type", v); }
    get form() { return this.closest("form"); }
    get validity() { return { valid: true, valueMissing: false }; }
    checkValidity() { return true; } reportValidity() { return true; } setCustomValidity() {}
    select() {} setSelectionRange() {}
    get selectionStart() { return this.value.length; } get selectionEnd() { return this.value.length; }
    get labels() { return []; }
  }
  reflect(HTMLInputElement, ["name", "placeholder", "autocomplete", "pattern", "min", "max", "step", "accept", "inputMode", "enterKeyHint"]);
  reflectBool(HTMLInputElement, ["disabled", "required", "readOnly", "multiple", "autofocus"]);
  class HTMLTextAreaElement extends HTMLInputElement { get type() { return "textarea"; } }
  class HTMLButtonElement extends HTMLElement { get type() { return (this.getAttribute("type") || "submit").toLowerCase(); } set type(v) { this.setAttribute("type", v); } get form() { return this.closest("form"); } get value() { return this.getAttribute("value") || ""; } set value(v) { this.setAttribute("value", v); } get disabled() { return this.hasAttribute("disabled"); } set disabled(v) { if (v) this.setAttribute("disabled", ""); else this.removeAttribute("disabled"); } }
  reflect(HTMLButtonElement, ["name"]);
  reflectBool(HTMLButtonElement, ["disabled"]);
  class HTMLSelectElement extends HTMLElement {
    get options() { return this.querySelectorAll("option"); }
    get selectedIndex() { const o = [...this.options]; const i = o.findIndex(x => x.selected); return i < 0 ? (o.length ? 0 : -1) : i; }
    set selectedIndex(i) { [...this.options].forEach((o, k) => o.selected = k === i); }
    get value() { const o = this.options[this.selectedIndex]; return o ? o.value : ""; }
    set value(v) { for (const o of this.options) o.selected = o.value === v; }
    get form() { return this.closest("form"); }
    get type() { return this.multiple ? "select-multiple" : "select-one"; }
  }
  reflect(HTMLSelectElement, ["name"]);
  reflectBool(HTMLSelectElement, ["disabled", "multiple", "required"]);
  class HTMLOptionElement extends HTMLElement {
    get value() { const v = this.getAttribute("value"); return v === null ? this.textContent.trim() : v; } set value(v) { this.setAttribute("value", v); }
    get text() { return this.textContent; }
    get selected() { return this.hasAttribute("selected"); } set selected(v) { if (v) this.setAttribute("selected", ""); else this.removeAttribute("selected"); }
  }
  class HTMLFormElement extends HTMLElement {
    get elements() { return this.querySelectorAll("input,select,textarea,button"); }
    submit() { H.navigate(this.action || G.location.href, false); }
    requestSubmit() { if (this.dispatchEvent(new Event("submit", { bubbles: true, cancelable: true }))) this.submit(); }
    reset() {}
    checkValidity() { return true; } reportValidity() { return true; }
  }
  reflectUrl(HTMLFormElement, ["action"]);
  reflect(HTMLFormElement, ["method", "name", "target", "enctype"]);
  // Same-origin about:blank frames get a window: a separate JS realm (own
  // intrinsics) with an empty document; browser APIs come from this window.
  // Frames that load a document are not supported yet (null).
  const FRAME_WIN = new WeakMap();
  let PLATFORM_GLOBALS = [];
  // Firefox has no Error.stackTraceLimit / Error.prepareStackTrace (V8's).
  // The engine keeps the limit once set, so set it and remove both.
  function firefoxErrors(E) {
    // Firefox: Error.stackTraceLimit = 128 as a plain data property
    try { E.stackTraceLimit = 128; } catch (e) {}
    try { Object.defineProperty(E, "stackTraceLimit", { value: 128, writable: true, enumerable: true, configurable: true }); } catch (e) {}
    delete E.prepareStackTrace;
  }
  firefoxErrors(G.Error);
  function frameWindow(el) {
    let w = FRAME_WIN.get(el);
    if (w) return w;
    w = H.newRealm();
    firefoxErrors(w.Error);
    FRAME_WIN.set(el, w);
    const doc = G.document.implementation.createHTMLDocument("");
    const val = (k, v) => Object.defineProperty(w, k, { value: v, writable: true, configurable: true, enumerable: true });
    const get = (k, f) => Object.defineProperty(w, k, { get: f, configurable: true, enumerable: true });
    for (const k of PLATFORM_GLOBALS) {
      if (k in w) continue;
      const d = Object.getOwnPropertyDescriptor(G, k);
      if (!d) continue;
      if (d.get || d.set) Object.defineProperty(w, k, { get: d.get ? () => G[k] : undefined, set: d.set ? v => { G[k] = v; } : undefined, configurable: true, enumerable: d.enumerable });
      else Object.defineProperty(w, k, { value: d.value, writable: true, configurable: true, enumerable: d.enumerable });
    }
    get("window", () => w); get("self", () => w); get("frames", () => w);
    get("parent", () => G); get("top", () => G.top || G);
    get("frameElement", () => el);
    get("document", () => doc);
    val("opener", null);
    val("name", el.getAttribute("name") || "");
    val("length", 0);
    val("location", { href: "about:blank", protocol: "about:", host: "", hostname: "", port: "", pathname: "blank", search: "", hash: "",
      origin: G.location.origin, ancestorOrigins: [G.location.origin], toString() { return "about:blank"; }, assign() {}, replace() {}, reload() {} });
    // The frame's own Function.prototype.toString must also see built-ins.
    const t = function toString() { return nativeToString.call(this); };
    NATIVE.add(t);
    try { Object.defineProperty(w.Function.prototype, "toString", { value: t, writable: true, configurable: true, enumerable: false }); } catch (e) {}
    try { Object.defineProperty(w, Symbol.toStringTag, { value: "Window", configurable: true }); } catch (e) {}
    return w;
  }
  class HTMLIFrameElement extends HTMLElement {
    get contentWindow() {
      if (!this.isConnected) return null;
      const src = (this.getAttribute("src") || "").trim();
      if (src && src !== "about:blank") return null;
      return frameWindow(this);
    }
    get contentDocument() { const w = this.contentWindow; return w ? w.document : null; }
  }
  reflectUrl(HTMLIFrameElement, ["src"]);
  // Canvas: a 2D context that accepts drawing calls but does not draw yet,
  // so pages that draw decorations keep working. WebGL is unavailable.
  function make2d(canvas) {
    const state = { fillStyle: "#000000", strokeStyle: "#000000", lineWidth: 1, font: "10px sans-serif", globalAlpha: 1, textAlign: "start", textBaseline: "alphabetic", globalCompositeOperation: "source-over", lineCap: "butt", lineJoin: "miter", shadowBlur: 0, shadowColor: "rgba(0, 0, 0, 0)", imageSmoothingEnabled: true, filter: "none" };
    const gradient = () => ({ addColorStop() {} });
    const base = {
      canvas,
      measureText: t => { const size = parseFloat(/(\d+(?:\.\d+)?)px/.exec(state.font) ? /(\d+(?:\.\d+)?)px/.exec(state.font)[1] : 10); const w = String(t).length * size * 0.5; return { width: w, actualBoundingBoxAscent: size * 0.8, actualBoundingBoxDescent: size * 0.2, actualBoundingBoxLeft: 0, actualBoundingBoxRight: w, fontBoundingBoxAscent: size * 0.8, fontBoundingBoxDescent: size * 0.2 }; },
      createLinearGradient: gradient, createRadialGradient: gradient, createConicGradient: gradient,
      createPattern: () => ({ setTransform() {} }),
      getImageData: (x, y, w, h) => ({ width: w, height: h, data: new Uint8ClampedArray(Math.max(0, w * h * 4)) }),
      createImageData: (w, h) => ({ width: w, height: h, data: new Uint8ClampedArray(Math.max(0, w * h * 4)) }),
      getTransform: () => ({ a: 1, b: 0, c: 0, d: 1, e: 0, f: 0 }),
      getLineDash: () => [], isPointInPath: () => false, isPointInStroke: () => false,
      getContextAttributes: () => ({ alpha: true }),
    };
    return new Proxy(base, {
      get(t, k) { if (k in t) return t[k]; if (k in state) return state[k]; return typeof k === "string" ? () => {} : undefined; },
      set(t, k, v) { state[k] = v; return true; },
    });
  }
  const CTX2D = new WeakMap();
  class HTMLCanvasElement extends HTMLElement {
    getContext(kind) {
      if (kind !== "2d") return null;
      let c = CTX2D.get(this); if (!c) { c = make2d(this); CTX2D.set(this, c); }
      return c;
    }
    toBlob(cb) { setTimeout(() => cb && cb(null), 0); }
    captureStream() { return null; }
    transferControlToOffscreen() { throw new DOMException("not supported", "NotSupportedError"); }
    toDataURL() { return "data:,"; }
    get width() { return parseInt(this.getAttribute("width") || "300", 10); } set width(v) { this.setAttribute("width", v); }
    get height() { return parseInt(this.getAttribute("height") || "150", 10); } set height(v) { this.setAttribute("height", v); }
  }
  // Media elements: the real implementation (js/media.js) is evaluated the
  // first time a page uses one, so pages without media don't carry it.
  class HTMLMediaElement extends HTMLElement {}
  let MEDIA = null, mediaLoading = false;
  const NATIVE = new WeakSet();
  const realToString = Function.prototype.toString;
  const nativeToString = function toString() {
    if (NATIVE.has(this)) return "function " + (typeof this.name === "string" ? this.name.replace(/^[gs]et /, "") : "") + "() {\n    [native code]\n}";
    return realToString.call(this);
  };
  NATIVE.add(nativeToString);
  Object.defineProperty(Function.prototype, "toString", { value: nativeToString, writable: true, configurable: true, enumerable: false });
  function markNatives(root) {
    const seen = new Set();
    const visit = (o, depth) => {
      if (o === null || (typeof o !== "object" && typeof o !== "function") || depth > 4 || seen.has(o)) return;
      seen.add(o);
      if (typeof o === "function") {
        let src = "";
        try { src = realToString.call(o); } catch (e) {}
        if (src.indexOf("[native code]") < 0) {
          NATIVE.add(o);
          const p = o.prototype;
          if (p && typeof p === "object" && /^[A-Z]/.test(o.name) && !Object.prototype.hasOwnProperty.call(p, Symbol.toStringTag)) {
            try { Object.defineProperty(p, Symbol.toStringTag, { value: o.name, configurable: true }); } catch (e) {}
          }
        }
      }
      let keys;
      try { keys = Reflect.ownKeys(o); } catch (e) { return; }
      for (const k of keys) {
        let d;
        try { d = Object.getOwnPropertyDescriptor(o, k); } catch (e) { continue; }
        if (!d) continue;
        if (d.get) visit(d.get, depth + 1);
        if (d.set) visit(d.set, depth + 1);
        if ("value" in d) visit(d.value, depth + 1);
      }
    };
    visit(root, 0);
  }
  function loadMedia() {
    if (MEDIA) return MEDIA;
    if (mediaLoading) throw new Error("media layer failed to load");
    mediaLoading = true;
    MEDIA = new Function("H", "P", H.mediaScript())(H, {
      G, wrap, Event, EventTarget, DOMException, BLOB_URLS, Blob, reportError, HTMLMediaElement,
      get HTMLVideoElement() { return HTMLVideoElement; }, requestAnimationFrame, cancelAnimationFrame,
    });
    markNatives(MEDIA);
    return MEDIA;
  }
  const MEDIA_PROPS = ["src", "srcObject", "currentSrc", "currentTime", "duration", "paused", "ended", "seeking", "readyState",
    "networkState", "volume", "muted", "defaultMuted", "playbackRate", "defaultPlaybackRate", "buffered", "seekable", "played",
    "error", "autoplay", "loop", "controls", "preload", "crossOrigin", "textTracks", "preservesPitch", "sinkId", "mediaKeys",
    "disableRemotePlayback", "remote", "controlsList"];
  const MEDIA_METHODS = ["play", "pause", "load", "canPlayType", "fastSeek", "addTextTrack", "setSinkId", "setMediaKeys", "captureStream"];
  function lazyMembers(C, props, methods) {
    for (const k of props) {
      Object.defineProperty(C.prototype, k, {
        get() { loadMedia(); return this[k]; },
        set(v) { loadMedia(); this[k] = v; },
        configurable: true, enumerable: true,
      });
    }
    for (const k of methods) {
      Object.defineProperty(C.prototype, k, {
        value: function (...a) { loadMedia(); return this[k](...a); },
        writable: true, configurable: true, enumerable: true,
      });
    }
  }
  lazyMembers(HTMLMediaElement, MEDIA_PROPS, MEDIA_METHODS);
  ["NETWORK_EMPTY", "NETWORK_IDLE", "NETWORK_LOADING", "NETWORK_NO_SOURCE"].forEach((k, i) => { HTMLMediaElement[k] = i; HTMLMediaElement.prototype[k] = i; });
  ["HAVE_NOTHING", "HAVE_METADATA", "HAVE_CURRENT_DATA", "HAVE_FUTURE_DATA", "HAVE_ENOUGH_DATA"].forEach((k, i) => { HTMLMediaElement[k] = i; HTMLMediaElement.prototype[k] = i; });
  class HTMLDialogElement extends HTMLElement {
    get open() { return this.hasAttribute("open"); } set open(v) { if (v) this.setAttribute("open", ""); else this.removeAttribute("open"); }
    show() { this.open = true; } showModal() { this.open = true; } close(r) { this.open = false; this.returnValue = r || ""; this.dispatchEvent(new Event("close")); }
  }
  class HTMLDetailsElement extends HTMLElement { get open() { return this.hasAttribute("open"); } set open(v) { if (v) this.setAttribute("open", ""); else this.removeAttribute("open"); } }
  class HTMLBodyElement extends HTMLElement {}
  class HTMLHeadElement extends HTMLElement {}
  class HTMLHtmlElement extends HTMLElement {}
  class HTMLDivElement extends HTMLElement {}
  class HTMLSpanElement extends HTMLElement {}
  class HTMLParagraphElement extends HTMLElement {}
  class HTMLMetaElement extends HTMLElement { get content() { return this.getAttribute("content") || ""; } set content(v) { this.setAttribute("content", v); } get name() { return this.getAttribute("name") || ""; } set name(v) { this.setAttribute("name", v); } get httpEquiv() { return this.getAttribute("http-equiv") || ""; } set httpEquiv(v) { this.setAttribute("http-equiv", v); } }
  class HTMLLabelElement extends HTMLElement { get htmlFor() { return this.getAttribute("for") || ""; } set htmlFor(v) { this.setAttribute("for", v); } get control() { const f = this.htmlFor; return f ? G.document.getElementById(f) : this.querySelector("input,select,textarea"); } }
  class HTMLUListElement extends HTMLElement {}
  class HTMLOListElement extends HTMLElement {}
  class HTMLLIElement extends HTMLElement {}
  class HTMLTableElement extends HTMLElement { get rows() { return this.querySelectorAll("tr"); } get tBodies() { return this.querySelectorAll("tbody"); } }
  class HTMLTableRowElement extends HTMLElement { get cells() { return this.querySelectorAll("td,th"); } }
  class HTMLTableCellElement extends HTMLElement {}
  class HTMLHeadingElement extends HTMLElement {}
  class HTMLPreElement extends HTMLElement {}
  class HTMLBRElement extends HTMLElement {}
  class HTMLHRElement extends HTMLElement {}
  class HTMLUnknownElement extends HTMLElement {}
  class HTMLSlotElement extends HTMLElement { assignedNodes() { return []; } assignedElements() { return []; } }
  class HTMLTimeElement extends HTMLElement { get dateTime() { return this.getAttribute("datetime") || ""; } set dateTime(v) { this.setAttribute("datetime", v); } }
  class HTMLVideoElement extends HTMLMediaElement {}
  lazyMembers(HTMLVideoElement, ["videoWidth", "videoHeight", "poster", "playsInline", "disablePictureInPicture"],
    ["getVideoPlaybackQuality", "requestVideoFrameCallback", "cancelVideoFrameCallback", "requestPictureInPicture"]);
  class HTMLAudioElement extends HTMLMediaElement {}
  class HTMLPictureElement extends HTMLElement {}
  class HTMLSourceElement extends HTMLElement {}
  class HTMLObjectElement extends HTMLElement {}
  class HTMLEmbedElement extends HTMLElement {}
  class HTMLTitleElement extends HTMLElement { get text() { return this.textContent; } set text(v) { this.textContent = v; } }

  const ELEMENT_CLASSES = {
    a: HTMLAnchorElement, area: HTMLAnchorElement, img: HTMLImageElement, script: HTMLScriptElement, link: HTMLLinkElement,
    style: HTMLStyleElement, template: HTMLTemplateElement, input: HTMLInputElement, textarea: HTMLTextAreaElement,
    button: HTMLButtonElement, select: HTMLSelectElement, option: HTMLOptionElement, form: HTMLFormElement,
    iframe: HTMLIFrameElement, canvas: HTMLCanvasElement, video: HTMLVideoElement, audio: HTMLAudioElement,
    dialog: HTMLDialogElement, details: HTMLDetailsElement, body: HTMLBodyElement, head: HTMLHeadElement,
    html: HTMLHtmlElement, div: HTMLDivElement, span: HTMLSpanElement, p: HTMLParagraphElement, meta: HTMLMetaElement,
    label: HTMLLabelElement, ul: HTMLUListElement, ol: HTMLOListElement, li: HTMLLIElement, table: HTMLTableElement,
    tr: HTMLTableRowElement, td: HTMLTableCellElement, th: HTMLTableCellElement, h1: HTMLHeadingElement,
    h2: HTMLHeadingElement, h3: HTMLHeadingElement, h4: HTMLHeadingElement, h5: HTMLHeadingElement, h6: HTMLHeadingElement,
    pre: HTMLPreElement, br: HTMLBRElement, hr: HTMLHRElement, slot: HTMLSlotElement, time: HTMLTimeElement,
    picture: HTMLPictureElement, source: HTMLSourceElement, object: HTMLObjectElement, embed: HTMLEmbedElement,
    title: HTMLTitleElement,
  };

  // Script/style elements inserted by scripts take effect.
  function afterInsert(node, children) {
    if (!node || !node.isConnected) return;
    if (CE.size) { if (children) { for (const c of node.childNodes) ceConnected(c, true); } else ceConnected(node, true); }
    const check = n => {
      if (n.nodeType !== 1) return;
      const name = n.localName;
      if (name === "script") H.scriptInserted(n._id);
      else if (name === "style" || (name === "link" && /stylesheet/i.test(n.getAttribute("rel") || ""))) H.stylesChanged();
    };
    if (!children) check(node);
    if (node.nodeType === 1 || node.nodeType === 11) for (const id of H.descendantElements(node._id)) check(wrap(id));
  }
  function attrHook(el, name) {
    const tag = el.localName;
    if (tag === "link" && (name === "href" || name === "rel" || name === "media")) H.stylesChanged();
    else if (tag === "script" && name === "src") H.scriptInserted(el._id);
    else if (tag === "img" && (name === "src" || name === "srcset")) imgCheckCached(el);
  }

  // ---------------------------------------------------------------------
  // Mutation observers
  // ---------------------------------------------------------------------
  const IO_ACTIVE = new Set();
  let ioPending = false;
  function ioSchedule(delay) {
    if (ioPending || !IO_ACTIVE.size) return;
    ioPending = true;
    setTimeout(() => {
      ioPending = false;
      for (const o of [...IO_ACTIVE]) o._check();
    }, delay === undefined ? 100 : delay);
  }
  const OBSERVERS = [];
  let mutationScheduled = false;
  function queueMutation(type, target, extra) {
    if (IO_ACTIVE.size) ioSchedule();
    if (!OBSERVERS.length) return;
    for (const o of OBSERVERS) {
      for (const [node, opts] of o._targets) {
        const within = node === target || (opts.subtree && node.contains && node.contains(target));
        if (!within) continue;
        if (type === "childList" && !opts.childList) continue;
        if (type === "attributes" && !(opts.attributes || opts.attributeFilter || opts.attributeOldValue)) continue;
        if (type === "attributes" && opts.attributeFilter && !opts.attributeFilter.includes(extra.attributeName)) continue;
        if (type === "characterData" && !opts.characterData) continue;
        o._records.push({
          type, target,
          addedNodes: extra && extra.added ? [extra.added] : [], removedNodes: extra && extra.removed ? [extra.removed] : [],
          attributeName: extra ? extra.attributeName || null : null, oldValue: extra ? extra.oldValue || null : null,
          previousSibling: null, nextSibling: null,
        });
        break;
      }
    }
    if (!mutationScheduled) {
      mutationScheduled = true;
      queueMicrotask(() => {
        mutationScheduled = false;
        for (const o of OBSERVERS.slice()) {
          const r = o.takeRecords();
          if (r.length) try { o._cb(r, o); } catch (e) { reportError(e); }
        }
      });
    }
  }
  class MutationObserver {
    constructor(cb) { this._cb = cb; this._targets = []; this._records = []; }
    observe(node, opts) { opts = opts || {}; this._targets.push([node, opts]); if (!OBSERVERS.includes(this)) OBSERVERS.push(this); }
    disconnect() { this._targets = []; const i = OBSERVERS.indexOf(this); if (i >= 0) OBSERVERS.splice(i, 1); }
    takeRecords() { const r = this._records; this._records = []; return r; }
  }

  // Layout observers report everything as visible/sized once.
  // IntersectionObserver: real intersections against the viewport (or a
  // root element), rechecked after scrolling, resizing and DOM changes.
  // Reporting everything as visible made infinite-scroll pages (YouTube
  // comments) load forever.
  function ioMargins(str) {
    const parts = String(str || "0px").trim().split(/\s+/).map(p => {
      const m = /^(-?[\d.]+)(px|%)?$/.exec(p);
      if (!m || (m[2] === undefined && parseFloat(m[1]) !== 0)) throw new DOMException("rootMargin must be specified in pixels or percent", "SyntaxError");
      return { v: parseFloat(m[1]), pct: m[2] === "%" };
    });
    if (parts.length > 4) throw new DOMException("rootMargin must be specified in pixels or percent", "SyntaxError");
    const [t, r = t, b = t, l = r] = parts; // CSS margin shorthand
    return [t, r, b, l];
  }
  class IntersectionObserverEntry {
    constructor(init) { Object.assign(this, init); }
  }
  class IntersectionObserver {
    constructor(cb, opts) {
      if (typeof cb !== "function") throw new TypeError("IntersectionObserver: callback must be a function");
      opts = opts || {};
      this._cb = cb;
      this._els = new Map(); // element -> [thresholdIndex, isIntersecting]
      this.root = opts.root || null;
      this.rootMargin = opts.rootMargin === undefined ? "0px 0px 0px 0px" : String(opts.rootMargin);
      this._margin = ioMargins(this.rootMargin);
      let th = opts.threshold === undefined ? [0] : Array.isArray(opts.threshold) ? opts.threshold.map(Number) : [Number(opts.threshold)];
      if (th.some(t => !(t >= 0 && t <= 1))) throw new RangeError("Threshold values must be numbers between 0 and 1");
      this.thresholds = Object.freeze(th.sort((a, b) => a - b));
      this._queue = [];
    }
    observe(el) {
      if (!(el instanceof Element)) throw new TypeError("IntersectionObserver.observe: argument must be an Element");
      if (this._els.has(el)) return;
      this._els.set(el, [-1, false]);
      IO_ACTIVE.add(this);
      ioSchedule(0);
    }
    unobserve(el) {
      this._els.delete(el);
      if (!this._els.size) IO_ACTIVE.delete(this);
    }
    disconnect() { this._els.clear(); IO_ACTIVE.delete(this); }
    takeRecords() { const q = this._queue; this._queue = []; return q; }
    _rootBounds() {
      let L, T, R, B;
      if (this.root && this.root.getBoundingClientRect) {
        const r = this.root.getBoundingClientRect();
        L = r.left; T = r.top; R = r.right; B = r.bottom;
      } else {
        L = 0; T = 0; R = G.innerWidth; B = G.innerHeight;
      }
      const w = R - L, h = B - T, m = this._margin;
      const px = (x, base) => x.pct ? x.v * base / 100 : x.v;
      return new DOMRect(L - px(m[3], w), T - px(m[0], h), w + px(m[1], w) + px(m[3], w), h + px(m[0], h) + px(m[2], h));
    }
    _check() {
      if (!this._els.size) return;
      const rb = this._rootBounds();
      const now = H.now();
      for (const [el, prev] of this._els) {
        let r = el.getBoundingClientRect();
        // Not rendered (disconnected or display:none): never intersecting.
        const rendered = el.isConnected && (r.width > 0 || r.height > 0 || H.rect(el._id).some(v => v !== 0));
        let isect = false, ratio = 0, ir = new DOMRect(0, 0, 0, 0);
        if (rendered) {
          const x1 = Math.max(r.left, rb.left), y1 = Math.max(r.top, rb.top);
          const x2 = Math.min(r.right, rb.right), y2 = Math.min(r.bottom, rb.bottom);
          if (x2 >= x1 && y2 >= y1) {
            isect = true;
            ir = new DOMRect(x1, y1, x2 - x1, y2 - y1);
            const area = r.width * r.height;
            ratio = area > 0 ? (ir.width * ir.height) / area : 1;
          }
        }
        let idx = 0;
        while (idx < this.thresholds.length && this.thresholds[idx] <= ratio) idx++;
        if (!isect) idx = 0;
        if (idx !== prev[0] || isect !== prev[1]) {
          prev[0] = idx; prev[1] = isect;
          this._queue.push(new IntersectionObserverEntry({
            target: el, time: now, rootBounds: rb,
            boundingClientRect: r, intersectionRect: ir, isIntersecting: isect, intersectionRatio: ratio,
          }));
        }
      }
      if (this._queue.length) {
        const q = this.takeRecords();
        try { this._cb.call(this, q, this); } catch (e) { reportError(e); }
      }
    }
  }
  class ResizeObserver {
    constructor(cb) { this._cb = cb; this._els = new Set(); }
    observe(el) {
      this._els.add(el);
      setTimeout(() => {
        if (!this._els.has(el)) return;
        const r = el.getBoundingClientRect();
        const size = [{ inlineSize: r.width, blockSize: r.height }];
        try { this._cb([{ target: el, contentRect: r, borderBoxSize: size, contentBoxSize: size }], this); } catch (e) { reportError(e); }
      }, 0);
    }
    unobserve(el) { this._els.delete(el); }
    disconnect() { this._els.clear(); }
  }
  class PerformanceObserver { constructor() {} observe() {} disconnect() {} takeRecords() { return []; } }
  PerformanceObserver.supportedEntryTypes = [];

  class DOMRect {
    constructor(x, y, w, h) { this.x = x || 0; this.y = y || 0; this.width = w || 0; this.height = h || 0; }
    get left() { return Math.min(this.x, this.x + this.width); } get right() { return Math.max(this.x, this.x + this.width); }
    get top() { return Math.min(this.y, this.y + this.height); } get bottom() { return Math.max(this.y, this.y + this.height); }
    toJSON() { return { x: this.x, y: this.y, width: this.width, height: this.height, top: this.top, left: this.left, right: this.right, bottom: this.bottom }; }
    static fromRect(r) { r = r || {}; return new DOMRect(r.x, r.y, r.width, r.height); }
  }
  const DOMEXCEPTION_CODES = { INDEX_SIZE_ERR: 1, DOMSTRING_SIZE_ERR: 2, HIERARCHY_REQUEST_ERR: 3, WRONG_DOCUMENT_ERR: 4,
    INVALID_CHARACTER_ERR: 5, NO_DATA_ALLOWED_ERR: 6, NO_MODIFICATION_ALLOWED_ERR: 7, NOT_FOUND_ERR: 8, NOT_SUPPORTED_ERR: 9,
    INUSE_ATTRIBUTE_ERR: 10, INVALID_STATE_ERR: 11, SYNTAX_ERR: 12, INVALID_MODIFICATION_ERR: 13, NAMESPACE_ERR: 14,
    INVALID_ACCESS_ERR: 15, VALIDATION_ERR: 16, TYPE_MISMATCH_ERR: 17, SECURITY_ERR: 18, NETWORK_ERR: 19, ABORT_ERR: 20,
    URL_MISMATCH_ERR: 21, QUOTA_EXCEEDED_ERR: 22, TIMEOUT_ERR: 23, INVALID_NODE_TYPE_ERR: 24, DATA_CLONE_ERR: 25 };
  // Legacy `code` for each named exception (WebIDL §2.8.1).
  const DOMEXCEPTION_NAME_CODES = { IndexSizeError: 1, HierarchyRequestError: 3, WrongDocumentError: 4, InvalidCharacterError: 5,
    NoModificationAllowedError: 7, NotFoundError: 8, NotSupportedError: 9, InUseAttributeError: 10, InvalidStateError: 11,
    SyntaxError: 12, InvalidModificationError: 13, NamespaceError: 14, InvalidAccessError: 15, TypeMismatchError: 17,
    SecurityError: 18, NetworkError: 19, AbortError: 20, URLMismatchError: 21, QuotaExceededError: 22, TimeoutError: 23,
    InvalidNodeTypeError: 24, DataCloneError: 25 };
  function qsContext(node, method) {
    const t = node && node.nodeType;
    return (t === 9 ? "Document" : t === 11 ? "DocumentFragment" : "Element") + "." + method;
  }
  // Firefox's DOMException has no own properties: everything is a getter
  // on the prototype, the error's location included.
  const DOMEX = new WeakMap();
  const ERROR_STACK = Object.getOwnPropertyDescriptor(Error.prototype, "stack");
  class DOMException extends Error {
    constructor(message, name) {
      super();
      const d = {
        message: message === undefined ? "" : String(message),
        name: name === undefined ? "Error" : String(name),
        fileName: this.fileName || "", lineNumber: this.lineNumber || 0, columnNumber: this.columnNumber || 0,
      };
      d.code = DOMEXCEPTION_NAME_CODES[d.name] || 0;
      delete this.fileName; delete this.lineNumber; delete this.columnNumber;
      DOMEX.set(this, d);
    }
  }
  {
    const field = (k, dflt) => function () { const d = DOMEX.get(this); return d ? d[k] : dflt; };
    const getters = {
      name: field("name", ""), message: field("message", ""), code: field("code", 0),
      result: function () { const d = DOMEX.get(this); return d && d.code ? 0x80530000 + d.code : 0; },
      filename: field("fileName", ""), lineNumber: field("lineNumber", 0), columnNumber: field("columnNumber", 0),
      data: function () { return null; },
    };
    for (const k in getters) {
      Object.defineProperty(getters[k], "name", { value: "get " + k });
      Object.defineProperty(DOMException.prototype, k, { get: getters[k], enumerable: true, configurable: true });
    }
    if (ERROR_STACK && ERROR_STACK.get) {
      Object.defineProperty(DOMException.prototype, "stack", {
        get: function stack() { return ERROR_STACK.get.call(this); },
        set: function stack(v) { if (ERROR_STACK.set) ERROR_STACK.set.call(this, v); },
        enumerable: true, configurable: true,
      });
    }
    Object.defineProperty(DOMException, "length", { value: 0 });
  }

  // ---------------------------------------------------------------------
  // Document
  // ---------------------------------------------------------------------
  class Document extends Node {
    get documentElement() { return wrap(H.documentElement()); }
    get head() { const r = H.query(0, "head", true); return r && r.length ? wrap(r[0]) : null; }
    get body() { const r = H.query(0, "body", true); return r && r.length ? wrap(r[0]) : null; }
    get title() { const t = H.query(0, "title", true); return t && t.length ? H.text(t[0]).replace(/\s+/g, " ").trim() : ""; }
    set title(v) { let t = this.querySelector("title"); if (!t) { t = this.createElement("title"); if (this.head) this.head.appendChild(t); } t.textContent = v; H.titleChanged(); }
    get URL() { return G.location.href; }
    get documentURI() { return G.location.href; }
    get baseURI() { return H.baseUrl(); }
    get domain() { return G.location.hostname; }
    get referrer() { return H.referrer(); }
    get readyState() { return H.readyState(); }
    get compatMode() { return "CSS1Compat"; }
    get characterSet() { return "UTF-8"; } get charset() { return "UTF-8"; } get inputEncoding() { return "UTF-8"; }
    get contentType() { return "text/html"; }
    get defaultView() { return G; }
    get doctype() { return { name: "html", publicId: "", systemId: "" }; }
    get visibilityState() { return H.hidden() ? "hidden" : "visible"; }
    get hidden() { return H.hidden(); }
    hasFocus() { return !H.hidden(); }
    get activeElement() { return this._focus || this.body; }
    get cookie() { return H.cookie(); }
    set cookie(v) { H.setCookie(String(v)); }
    get forms() { return this.querySelectorAll("form"); }
    get images() { return this.querySelectorAll("img"); }
    get links() { return this.querySelectorAll("a[href],area[href]"); }
    get scripts() { return this.querySelectorAll("script"); }
    get styleSheets() { const l = []; for (const e of this.querySelectorAll("style")) l.push(e.sheet); return l; }
    get adoptedStyleSheets() { return ADOPTED; }
    set adoptedStyleSheets(v) { ADOPTED = Array.from(v || []); syncAdopted(); }
    get fonts() { return FONTS; }
    get currentScript() { return wrap(H.currentScript()); }
    get scrollingElement() { return this.documentElement; }
    get location() { return G.location; }
    set location(v) { G.location.href = v; }
    get fullscreenElement() { return null; }
    get pointerLockElement() { return null; }
    get implementation() { return IMPLEMENTATION; }
    getElementById(id) { const r = H.byId(String(id)); return r < 0 ? null : wrap(r); }
    getElementsByName(n) { return list(H.query(0, "[name=\"" + String(n).replace(/"/g, '\\"') + "\"]", false) || []); }
    createElement(t, opts) {
      const name = String(t).toLowerCase();
      const def = CE.get(opts && opts.is ? opts.is : name);
      if (def && CE_BY_CTOR.get(def.C) === name) return new def.C();
      return wrap(H.createElement(name, false));
    }
    createElementNS(ns, t) { const svg = ns === "http://www.w3.org/2000/svg"; return wrap(H.createElement(svg ? String(t) : String(t).toLowerCase(), svg)); }
    createTextNode(s) { return wrap(H.createText(String(s))); }
    createComment(s) { return wrap(H.createComment(String(s))); }
    createDocumentFragment() { return wrap(H.createFragment()); }
    createEvent(t) { const e = new Event(""); e.initEvent = function (type, b, c) { this.type = type; this.bubbles = !!b; this.cancelable = !!c; }; e.initCustomEvent = function (type, b, c, d) { this.initEvent(type, b, c); this.detail = d; }; return e; }
    createRange() { return { setStart() {}, setEnd() {}, selectNodeContents() {}, collapse() {}, getBoundingClientRect: () => new DOMRect(), getClientRects: () => [], createContextualFragment: (h) => { const t = this.createElement("template"); t.innerHTML = h; return t.content; } }; }
    createTreeWalker(root) { const all = [root, ...root.querySelectorAll("*")]; let i = 0; return { currentNode: root, nextNode() { i++; this.currentNode = all[i] || null; return this.currentNode; } }; }
    createNodeIterator(root) { return this.createTreeWalker(root); }
    importNode(n, deep) { return n.cloneNode(deep); }
    adoptNode(n) { return n; }
    elementFromPoint(x, y) { return wrap(H.elementAt(x, y)); }
    elementsFromPoint(x, y) { const e = this.elementFromPoint(x, y); return e ? [e] : []; }
    getSelection() { return G.getSelection(); }
    execCommand() { return false; }
    queryCommandSupported() { return false; }
    open() { return this; } close() {}
    write(...s) { H.documentWrite(s.join("")); }
    writeln(...s) { this.write(s.join("") + "\n"); }
    exitFullscreen() { return Promise.resolve(); }
    startViewTransition(cb) { const p = Promise.resolve().then(() => cb && cb()); return { finished: p, ready: p, updateCallbackDone: p, skipTransition() {} }; }
  }
  mixin(Document, parentMixin);
  // Documents that are not the page: jQuery and friends parse HTML into
  // them, so they must never alias the real document. Their nodes live in
  // the page's arena but are never attached to it, and scripts in them
  // never run.
  class InertDocument extends Node {
    get nodeType() { return 9; }
    get nodeName() { return "#document"; }
    get documentElement() { return this.firstElementChild; }
    get head() { const h = this.documentElement; return h ? h.querySelector("head") : null; }
    get body() { const h = this.documentElement; return h ? h.querySelector("body") : null; }
    get title() { const t = this.querySelector("title"); return t ? t.textContent : ""; }
    get readyState() { return "complete"; }
    get defaultView() { return null; }
    get location() { return null; }
    get URL() { return "about:blank"; }
    get baseURI() { return G.document.baseURI; }
    get ownerDocument() { return null; }
    get implementation() { return IMPLEMENTATION; }
    get cookie() { return ""; } set cookie(v) {}
    getElementById(id) { const r = H.query(this._id, "#" + CSS.escape(String(id)), true); return r && r.length ? wrap(r[0]) : null; }
    createElement(t) { return G.document.createElement(t); }
    createElementNS(ns, t) { return G.document.createElementNS(ns, t); }
    createTextNode(s) { return G.document.createTextNode(s); }
    createComment(s) { return G.document.createComment(s); }
    createDocumentFragment() { return G.document.createDocumentFragment(); }
    createEvent(t) { return G.document.createEvent(t); }
    createRange() { return G.document.createRange(); }
    importNode(n, deep) { return n.cloneNode(deep); }
    adoptNode(n) { return n; }
  }
  mixin(InertDocument, parentMixin);
  function inertDocument(html) {
    const id = H.parseDocument(String(html));
    if (id < 0) throw new DOMException("out of memory", "QuotaExceededError");
    const d = Object.create(InertDocument.prototype);
    d._id = id;
    WRAP.set(id, d);
    return d;
  }
  const esc = s => String(s).replace(/&/g, "&amp;").replace(/</g, "&lt;");
  const IMPLEMENTATION = {
    createHTMLDocument(title) { return inertDocument("<!DOCTYPE html><html><head>" + (title === undefined ? "" : "<title>" + esc(title) + "</title>") + "</head><body></body></html>"); },
    createDocument() { return inertDocument("<html><head></head><body></body></html>"); },
    createDocumentType(name) { return { name, publicId: "", systemId: "" }; },
    hasFeature() { return true; },
  };
  class DOMParser {
    parseFromString(str, type) {
      type = String(type || "text/html");
      if (type === "text/html") return inertDocument(str);
      // XML is parsed as HTML; good enough for simple SVG/XML snippets.
      return inertDocument(str);
    }
  }
  class XMLSerializer { serializeToString(n) { return n.outerHTML !== undefined ? n.outerHTML : n.textContent; } }

  const FONTS = { ready: Promise.resolve(), status: "loaded", add() {}, delete() {}, check() { return true; }, load() { return Promise.resolve([]); }, addEventListener() {}, forEach() {}, [Symbol.iterator]: function* () {} };

  const document = Object.create(Document.prototype);
  document._id = 0;
  document._focus = null;
  WRAP.set(0, document);

  // ---------------------------------------------------------------------
  // Timers & scheduling (driven by the content thread)
  // ---------------------------------------------------------------------
  const TIMERS = new Map();
  function setTimeout(fn, ms, ...args) { const id = H.timerSet(Math.max(0, +ms || 0), false); TIMERS.set(id, [fn, args]); return id; }
  function setInterval(fn, ms, ...args) { const id = H.timerSet(Math.max(4, +ms || 0), true); TIMERS.set(id, [fn, args]); return id; }
  function clearTimeout(id) { if (TIMERS.delete(id)) H.timerClear(id); }
  const RAF = new Map(); let rafId = 0;
  function requestAnimationFrame(cb) { rafId++; RAF.set(rafId, cb); H.rafRequest(); return rafId; }
  function cancelAnimationFrame(id) { RAF.delete(id); }
  const IDLE = new Map(); let idleId = 0;
  function requestIdleCallback(cb) { idleId++; const id = idleId; const t = setTimeout(() => { IDLE.delete(id); cb({ didTimeout: false, timeRemaining: () => 10 }); }, 1); IDLE.set(id, t); return id; }
  function cancelIdleCallback(id) { const t = IDLE.get(id); if (t) clearTimeout(t); IDLE.delete(id); }
  const queueMicrotask = cb => { Promise.resolve().then(cb).catch(reportError); };

  // Called from Rust.
  G.__rcFireTimer = function (id, repeating) {
    const t = TIMERS.get(id);
    if (!t) return;
    if (!repeating) TIMERS.delete(id);
    const [fn, args] = t;
    try { if (typeof fn === "function") fn(...args); else (0, eval)(String(fn)); } catch (e) { reportError(e); }
  };
  G.__rcFrame = function () {
    const cbs = [...RAF.values()]; RAF.clear();
    const now = H.now();
    for (const cb of cbs) { try { cb(now); } catch (e) { reportError(e); } }
  };
  G.__rcFetchDone = function (id, status, url, ctype, body, error) {
    const p = FETCHES.get(id);
    if (!p) return;
    FETCHES.delete(id);
    p(status, url, ctype, body, error);
  };
  const USER_ACTIVATION = { has: false, at: -1e9 };
  G.__rcDispatch = function (target, type, init) {
    if (type === "scroll" || type === "resize") ioSchedule(0);
    const t = target === -1 ? G : target === -2 ? (G.document._focus || G.document.body || G.document) : wrap(target);
    if (!t) return true;
    let ev;
    if (/^(click|dblclick|mouse|contextmenu|auxclick)/.test(type)) ev = new MouseEvent(type, init);
    else if (/^pointer/.test(type)) ev = new PointerEvent(type, init);
    else if (/^key/.test(type)) ev = new KeyboardEvent(type, init);
    else if (/^(focus|blur)/.test(type)) ev = new FocusEvent(type, init);
    else ev = new Event(type, init);
    ev.isTrusted = true;
    if (/^(click|mousedown|mouseup|pointerdown|pointerup|keydown|keyup|touchend)$/.test(type)) { USER_ACTIVATION.has = true; USER_ACTIVATION.at = performance.now(); }
    return t.dispatchEvent(ev);
  };
  // Keyboard focus moved by the browser (a click or Tab into a text field).
  G.__rcFocus = function (id) { focusTo(id < 0 ? null : wrap(id)); };
  G.__rcScriptEvent = function (id, ok) {
    const el = wrap(id);
    if (el) el.dispatchEvent(new Event(ok ? "load" : "error"));
  };
  G.__rcReportError = reportError;

  // ---------------------------------------------------------------------
  // fetch / XMLHttpRequest (GET via the browser's loader)
  // ---------------------------------------------------------------------
  const FETCHES = new Map();
  class Headers {
    constructor(init) { this._h = new Map(); if (init) { if (init instanceof Headers) init.forEach((v, k) => this.set(k, v)); else if (Array.isArray(init)) for (const [k, v] of init) this.append(k, v); else for (const k of Object.keys(init)) this.append(k, init[k]); } }
    get(k) { const v = this._h.get(String(k).toLowerCase()); return v === undefined ? null : v; }
    set(k, v) { this._h.set(String(k).toLowerCase(), String(v)); }
    append(k, v) { k = String(k).toLowerCase(); const o = this._h.get(k); this._h.set(k, o === undefined ? String(v) : o + ", " + v); }
    has(k) { return this._h.has(String(k).toLowerCase()); }
    delete(k) { this._h.delete(String(k).toLowerCase()); }
    forEach(f, t) { for (const [k, v] of this._h) f.call(t, v, k, this); }
    entries() { return this._h.entries(); } keys() { return this._h.keys(); } values() { return this._h.values(); }
    [Symbol.iterator]() { return this._h.entries(); }
  }
  class Response {
    // _body is a string (text responses) or a Uint8Array (binary ones).
    constructor(body, init) { init = init || {}; this._body = body == null ? "" : body instanceof ArrayBuffer || ArrayBuffer.isView(body) || body instanceof Blob ? toBytes(body).slice() : String(body); this.status = init.status === undefined ? 200 : init.status; this.statusText = init.statusText || ""; this.headers = new Headers(init.headers); this.url = init.url || ""; this.ok = this.status >= 200 && this.status < 300; this.redirected = false; this.type = "basic"; this.bodyUsed = false; }
    _text() { return typeof this._body === "string" ? this._body : utf8Decode(this._body); }
    _bytes() { return typeof this._body === "string" ? utf8Encode(this._body) : this._body; }
    text() { this.bodyUsed = true; return Promise.resolve(this._text()); }
    json() { this.bodyUsed = true; return Promise.resolve().then(() => JSON.parse(this._text())); }
    arrayBuffer() { this.bodyUsed = true; return Promise.resolve(this._bytes().slice().buffer); }
    bytes() { this.bodyUsed = true; return Promise.resolve(this._bytes().slice()); }
    blob() { this.bodyUsed = true; return Promise.resolve(new Blob([this._bytes()], { type: this.headers.get("content-type") || "" })); }
    get body() { const b = this._bytes(); let done = false; return { getReader: () => ({ read: () => Promise.resolve(done ? { done: true, value: undefined } : (done = true, { done: false, value: b })), releaseLock() {}, cancel: () => Promise.resolve() }), locked: false, cancel: () => Promise.resolve() }; }
    clone() { return new Response(this._body, { status: this.status, headers: this.headers, url: this.url }); }
    static json(d, i) { return new Response(JSON.stringify(d), Object.assign({ headers: { "content-type": "application/json" } }, i)); }
    static error() { return new Response("", { status: 0 }); }
  }
  function bodyText(b, headers) {
    if (b === undefined || b === null) return undefined;
    if (typeof b === "string") { if (!headers.has("content-type")) headers.set("content-type", "text/plain;charset=UTF-8"); return b; }
    if (b instanceof URLSearchParams) { if (!headers.has("content-type")) headers.set("content-type", "application/x-www-form-urlencoded;charset=UTF-8"); return b.toString(); }
    if (b instanceof FormData) { if (!headers.has("content-type")) headers.set("content-type", "application/x-www-form-urlencoded;charset=UTF-8"); return new URLSearchParams(b._l.map(([k, v]) => [k, typeof v === "string" ? v : ""])).toString(); }
    if (b instanceof Blob) { if (!headers.has("content-type") && b.type) headers.set("content-type", b.type); return b._b; }
    if (b instanceof ArrayBuffer || ArrayBuffer.isView(b)) return toBytes(b).slice();
    return String(b);
  }
  class Request {
    constructor(input, init) {
      init = init || {};
      const src = input instanceof Request ? input : null;
      this.url = src ? src.url : new URL(String(input), G.document.baseURI).href;
      this.method = (init.method || (src && src.method) || "GET").toUpperCase();
      this.headers = new Headers(init.headers || (src && src.headers));
      this.signal = init.signal || (src && src.signal) || null;
      this.credentials = init.credentials || "same-origin";
      this.mode = init.mode || "cors";
      this._body = bodyText(init.body !== undefined ? init.body : src ? src._body : undefined, this.headers);
    }
    clone() { return new Request(this); }
    text() { return Promise.resolve(this._body || ""); }
    json() { return this.text().then(JSON.parse); }
  }
  class AbortSignal extends EventTarget {
    constructor() { super(); this.aborted = false; this.reason = undefined; this.onabort = null; }
    throwIfAborted() { if (this.aborted) throw this.reason; }
    static abort(r) { const c = new AbortController(); c.abort(r); return c.signal; }
    static timeout(ms) { const c = new AbortController(); setTimeout(() => c.abort(new DOMException("timeout", "TimeoutError")), ms); return c.signal; }
    static any(s) { const c = new AbortController(); for (const x of s) x.addEventListener("abort", () => c.abort(x.reason)); return c.signal; }
  }
  class AbortController {
    constructor() { this.signal = new AbortSignal(); }
    abort(r) { if (this.signal.aborted) return; this.signal.aborted = true; this.signal.reason = r === undefined ? new DOMException("aborted", "AbortError") : r; this.signal.dispatchEvent(new Event("abort")); }
  }
  function fetch(input, init) {
    const req = input instanceof Request ? input : new Request(input, init);
    return new Promise((resolve, reject) => {
      if (req.signal && req.signal.aborted) return reject(req.signal.reason);
      if (req.url.startsWith("blob:")) {
        const b = BLOB_URLS.get(req.url);
        return b ? resolve(new Response(b._b, { status: 200, url: req.url, headers: { "content-type": b.type } })) : reject(new TypeError("Failed to fetch"));
      }
      const hdrs = []; req.headers.forEach((v, k) => hdrs.push([k, v]));
      const body = req.method === "GET" || req.method === "HEAD" || req._body === undefined ? undefined : Array.from(toBytes(req._body));
      const id = H.fetchStart(req.url, req.method, hdrs, body);
      if (id < 0) return reject(new TypeError("Failed to fetch"));
      if (req.signal) req.signal.addEventListener("abort", () => { if (FETCHES.delete(id)) reject(req.signal.reason); });
      FETCHES.set(id, (status, url, ctype, body, error) => {
        if (error) reject(new TypeError("Failed to fetch: " + error));
        else resolve(new Response(body, { status, url, headers: { "content-type": ctype } }));
      });
    });
  }
  class XMLHttpRequest extends EventTarget {
    constructor() { super(); this.readyState = 0; this.status = 0; this.statusText = ""; this.responseText = ""; this.response = ""; this.responseType = ""; this.responseURL = ""; this.timeout = 0; this.withCredentials = false; this._h = {}; this.upload = new EventTarget(); }
    open(method, url) { this._m = String(method).toUpperCase(); this._u = new URL(url, G.document.baseURI).href; this.readyState = 1; this._fire("readystatechange"); }
    setRequestHeader(k, v) { this._h[k] = v; }
    getResponseHeader(k) { return String(k).toLowerCase() === "content-type" ? this._ct || null : null; }
    getAllResponseHeaders() { return this._ct ? "content-type: " + this._ct + "\r\n" : ""; }
    overrideMimeType() {}
    abort() { this._aborted = true; }
    _fire(t) { this.dispatchEvent(new ProgressEvent(t)); }
    send(body) {
      fetch(this._u, { method: this._m, headers: this._h, body: this._m === "GET" || this._m === "HEAD" ? undefined : body }).then(r => Promise.resolve().then(() => {
        if (this._aborted) return;
        this.status = r.status; this.responseURL = r.url; this._ct = r.headers.get("content-type");
        const rt = this.responseType;
        if (rt === "arraybuffer") this.response = r._bytes().slice().buffer;
        else if (rt === "blob") this.response = new Blob([r._bytes()], { type: this._ct || "" });
        else {
          const t = r._text();
          this.responseText = t;
          this.response = rt === "json" ? (() => { try { return JSON.parse(t); } catch (e) { return null; } })() : t;
        }
        this.readyState = 4; this._fire("readystatechange"); this._fire("load"); this._fire("loadend");
      }), e => { if (this._aborted) return; this.readyState = 4; this._fire("readystatechange"); this._fire("error"); this._fire("loadend"); });
    }
  }
  XMLHttpRequest.UNSENT = 0; XMLHttpRequest.OPENED = 1; XMLHttpRequest.HEADERS_RECEIVED = 2; XMLHttpRequest.LOADING = 3; XMLHttpRequest.DONE = 4;

  // ---------------------------------------------------------------------
  // URL, encoding, misc globals
  // ---------------------------------------------------------------------
  class URLSearchParams {
    constructor(init) {
      this._l = [];
      if (init instanceof URLSearchParams) this._l = init._l.slice();
      else if (typeof init === "string") { for (const p of init.replace(/^\?/, "").split("&")) { if (!p) continue; const i = p.indexOf("="); const d = s => { try { return decodeURIComponent(s.replace(/\+/g, " ")); } catch (e) { return s; } }; this._l.push(i < 0 ? [d(p), ""] : [d(p.slice(0, i)), d(p.slice(i + 1))]); } }
      else if (Array.isArray(init)) this._l = init.map(([k, v]) => [String(k), String(v)]);
      else if (init && typeof init === "object") for (const k of Object.keys(init)) this._l.push([k, String(init[k])]);
    }
    get(k) { const e = this._l.find(x => x[0] === k); return e ? e[1] : null; }
    getAll(k) { return this._l.filter(x => x[0] === k).map(x => x[1]); }
    has(k) { return this._l.some(x => x[0] === k); }
    set(k, v) { const i = this._l.findIndex(x => x[0] === k); if (i < 0) this._l.push([k, String(v)]); else { this._l[i][1] = String(v); this._l = this._l.filter((x, j) => x[0] !== k || j === i); } this._u && this._u._sync(); }
    append(k, v) { this._l.push([k, String(v)]); this._u && this._u._sync(); }
    delete(k) { this._l = this._l.filter(x => x[0] !== k); this._u && this._u._sync(); }
    sort() { this._l.sort((a, b) => a[0] < b[0] ? -1 : a[0] > b[0] ? 1 : 0); }
    forEach(f, t) { for (const [k, v] of this._l) f.call(t, v, k, this); }
    keys() { return this._l.map(x => x[0])[Symbol.iterator](); }
    values() { return this._l.map(x => x[1])[Symbol.iterator](); }
    entries() { return this._l.map(x => x.slice())[Symbol.iterator](); }
    [Symbol.iterator]() { return this.entries(); }
    get size() { return this._l.length; }
    toString() { const e = s => encodeURIComponent(s).replace(/%20/g, "+"); return this._l.map(([k, v]) => e(k) + "=" + e(v)).join("&"); }
  }
  class URL {
    constructor(u, base) {
      const parts = H.urlParse(String(u), base === undefined ? null : String(base instanceof URL ? base.href : base));
      if (!parts) throw new TypeError("Invalid URL: " + u);
      this._set(parts);
    }
    _set(p) { [this._href, this.protocol, this.username, this.password, this.hostname, this.port, this.pathname, this._search, this._hash, this.origin] = p; if (this._sp) { this._sp._l = new URLSearchParams(this._search)._l; } }
    _sync() { const q = this._sp.toString(); this.search = q ? "?" + q : ""; }
    _rebuild() { const auth = this.username ? this.username + (this.password ? ":" + this.password : "") + "@" : ""; const host = this.hostname + (this.port ? ":" + this.port : ""); const special = /^(https?|ftp|wss?|file):$/.test(this.protocol); const s = this.protocol + (special || host ? "//" + auth + host : "") + this.pathname + this._search + this._hash; const p = H.urlParse(s, null); if (p) this._set(p); }
    get href() { return this._href; } set href(v) { const p = H.urlParse(String(v), null); if (!p) throw new TypeError("Invalid URL"); this._set(p); }
    get host() { return this.hostname + (this.port ? ":" + this.port : ""); }
    set host(v) { const [h, p] = String(v).split(":"); this.hostname = h; this.port = p || ""; this._rebuild(); }
    get search() { return this._search; } set search(v) { v = String(v); this._search = v && v !== "?" ? (v[0] === "?" ? v : "?" + v) : ""; this._rebuild(); }
    get hash() { return this._hash; } set hash(v) { v = String(v); this._hash = v && v !== "#" ? (v[0] === "#" ? v : "#" + v) : ""; this._rebuild(); }
    get searchParams() { if (!this._sp) { this._sp = new URLSearchParams(this._search); this._sp._u = this; } return this._sp; }
    toString() { return this._href; } toJSON() { return this._href; }
    static canParse(u, b) { return !!H.urlParse(String(u), b === undefined ? null : String(b)); }
    static parse(u, b) { try { return new URL(u, b); } catch (e) { return null; } }
    static createObjectURL(b) { const u = "blob:" + (location.origin === "null" ? "null" : location.origin) + "/" + crypto.randomUUID(); BLOB_URLS.set(u, b); return u; }
    static revokeObjectURL(u) { BLOB_URLS.delete(String(u)); }
  }
  // UTF-8 for real (lone surrogates become U+FFFD, as the spec says).
  function utf8Encode(str) {
    str = String(str);
    const out = new Uint8Array(str.length * 3);
    let j = 0;
    for (let i = 0; i < str.length; i++) {
      let c = str.charCodeAt(i);
      if (c >= 0xd800 && c <= 0xdbff && i + 1 < str.length) {
        const d = str.charCodeAt(i + 1);
        if (d >= 0xdc00 && d <= 0xdfff) { c = 0x10000 + ((c - 0xd800) << 10) + (d - 0xdc00); i++; }
      }
      if (c >= 0xd800 && c <= 0xdfff) c = 0xfffd;
      if (c < 0x80) out[j++] = c;
      else if (c < 0x800) { out[j++] = 0xc0 | (c >> 6); out[j++] = 0x80 | (c & 63); }
      else if (c < 0x10000) { out[j++] = 0xe0 | (c >> 12); out[j++] = 0x80 | ((c >> 6) & 63); out[j++] = 0x80 | (c & 63); }
      else { out[j++] = 0xf0 | (c >> 18); out[j++] = 0x80 | ((c >> 12) & 63); out[j++] = 0x80 | ((c >> 6) & 63); out[j++] = 0x80 | (c & 63); }
    }
    return out.slice(0, j);
  }
  function utf8Decode(a, fatal) {
    let s = "", i = 0;
    const n = a.length;
    const bad = () => { if (fatal) throw new TypeError("The encoded data was not valid utf-8"); return "�"; };
    const chunk = [];
    const flush = () => { if (chunk.length) { s += String.fromCharCode.apply(null, chunk); chunk.length = 0; } };
    while (i < n) {
      const b = a[i];
      let c = -1, need = 0;
      if (b < 0x80) { c = b; i++; }
      else if (b >= 0xc2 && b < 0xe0) { need = 1; c = b & 31; }
      else if (b >= 0xe0 && b < 0xf0) { need = 2; c = b & 15; }
      else if (b >= 0xf0 && b < 0xf5) { need = 3; c = b & 7; }
      else { i++; flush(); s += bad(); continue; }
      if (need) {
        let k = 1;
        for (; k <= need; k++) { const x = a[i + k]; if (x === undefined || (x & 0xc0) !== 0x80) break; c = (c << 6) | (x & 63); }
        if (k <= need || (need === 2 && (c < 0x800 || (c >= 0xd800 && c <= 0xdfff))) || (need === 3 && (c < 0x10000 || c > 0x10ffff))) { i += Math.max(1, k - (k <= need ? 0 : 0)); flush(); s += bad(); continue; }
        i += need + 1;
      }
      if (c > 0xffff) { c -= 0x10000; chunk.push(0xd800 + (c >> 10), 0xdc00 + (c & 1023)); }
      else chunk.push(c);
      if (chunk.length > 8000) flush();
    }
    flush();
    return s;
  }
  function toBytes(b) {
    if (b === undefined || b === null) return new Uint8Array(0);
    if (b instanceof Uint8Array) return b;
    if (b instanceof ArrayBuffer) return new Uint8Array(b);
    if (ArrayBuffer.isView(b)) return new Uint8Array(b.buffer, b.byteOffset, b.byteLength);
    if (typeof b === "string") return utf8Encode(b);
    if (b instanceof Blob) return b._b;
    return utf8Encode(String(b));
  }
  const W1252 = "€\u0081‚ƒ„…†‡ˆ‰Š‹Œ\u008dŽ\u008f\u0090‘’“”•–—˜™š›œ\u009džŸ";
  class TextEncoder {
    get encoding() { return "utf-8"; }
    encode(s) { return utf8Encode(s === undefined ? "" : s); }
    encodeInto(s, dest) { const b = utf8Encode(s); const n = Math.min(b.length, dest.length); dest.set(b.subarray(0, n)); return { read: n === b.length ? String(s).length : utf8Decode(b.subarray(0, n)).length, written: n }; }
  }
  class TextDecoder {
    constructor(label, o) {
      const l = String(label === undefined ? "utf-8" : label).trim().toLowerCase();
      const map = { "utf-8": "utf-8", utf8: "utf-8", "unicode-1-1-utf-8": "utf-8", "utf-16le": "utf-16le", "utf-16": "utf-16le", "utf-16be": "utf-16be", latin1: "windows-1252", "iso-8859-1": "windows-1252", ascii: "windows-1252", "us-ascii": "windows-1252", "windows-1252": "windows-1252" };
      if (!map[l]) throw new RangeError(`The encoding label provided ('${label}') is invalid.`);
      this.encoding = map[l]; this.fatal = !!(o && o.fatal); this.ignoreBOM = !!(o && o.ignoreBOM); this._pending = null;
    }
    decode(b, o) {
      let a = toBytes(b);
      if (this._pending) { const m = new Uint8Array(this._pending.length + a.length); m.set(this._pending); m.set(a, this._pending.length); a = m; this._pending = null; }
      if (o && o.stream && this.encoding === "utf-8") {
        // Keep an incomplete trailing sequence for the next call.
        let k = a.length - 1, back = 0;
        while (k >= 0 && back < 3 && (a[k] & 0xc0) === 0x80) { k--; back++; }
        if (k >= 0 && a[k] >= 0xc0) { const need = a[k] >= 0xf0 ? 3 : a[k] >= 0xe0 ? 2 : 1; if (back < need) { this._pending = a.slice(k); a = a.subarray(0, k); } }
      }
      if (this.encoding === "utf-8") {
        if (!this.ignoreBOM && a[0] === 0xef && a[1] === 0xbb && a[2] === 0xbf) a = a.subarray(3);
        return utf8Decode(a, this.fatal);
      }
      if (this.encoding === "windows-1252") { let s = ""; for (const x of a) s += x >= 0x80 && x < 0xa0 ? W1252[x - 0x80] : String.fromCharCode(x); return s; }
      let s = "";
      const be = this.encoding === "utf-16be";
      for (let i = 0; i + 1 < a.length; i += 2) s += String.fromCharCode(be ? (a[i] << 8) | a[i + 1] : a[i] | (a[i + 1] << 8));
      return !this.ignoreBOM && s.charCodeAt(0) === 0xfeff ? s.slice(1) : s;
    }
  }
  // Blobs hold bytes; object URLs are only resolvable inside this page.
  const BLOB_URLS = new Map();
  class Blob {
    constructor(parts, o) {
      const chunks = (parts || []).map(p => p instanceof Blob ? p._b : toBytes(p));
      const n = chunks.reduce((x, c) => x + c.length, 0);
      const b = new Uint8Array(n);
      let k = 0;
      for (const c of chunks) { b.set(c, k); k += c.length; }
      this._b = b; this.type = (o && o.type ? String(o.type) : "").toLowerCase();
    }
    get size() { return this._b.length; }
    get _s() { return utf8Decode(this._b); }
    text() { return Promise.resolve(utf8Decode(this._b)); }
    arrayBuffer() { return Promise.resolve(this._b.slice().buffer); }
    bytes() { return Promise.resolve(this._b.slice()); }
    slice(a, b, type) { const x = new Blob([], { type: type || "" }); x._b = this._b.slice(a, b); return x; }
    stream() { const b = this._b; return { getReader() { let done = false; return { read() { if (done) return Promise.resolve({ done: true, value: undefined }); done = true; return Promise.resolve({ done: false, value: b }); }, releaseLock() {}, cancel() { return Promise.resolve(); } }; } }; }
  }
  class FileReader extends EventTarget {
    constructor() { super(); this.readyState = 0; this.result = null; this.error = null; for (const e of ["load", "loadend", "loadstart", "error", "abort", "progress"]) this["on" + e] = null; }
    _read(blob, conv) {
      this.readyState = 1;
      setTimeout(() => {
        try { this.result = conv(blob._b, blob.type); } catch (e) { this.error = e; }
        this.readyState = 2;
        for (const t of this.error ? ["error", "loadend"] : ["load", "loadend"]) { const ev = new ProgressEvent(t, { loaded: blob.size, total: blob.size, lengthComputable: true }); this.dispatchEvent(ev); if (typeof this["on" + t] === "function") this["on" + t](ev); }
      }, 0);
    }
    readAsText(b) { this._read(b, x => utf8Decode(x)); }
    readAsArrayBuffer(b) { this._read(b, x => x.slice().buffer); }
    readAsBinaryString(b) { this._read(b, x => { let s = ""; for (const c of x) s += String.fromCharCode(c); return s; }); }
    readAsDataURL(b) { this._read(b, (x, t) => { let s = ""; for (const c of x) s += String.fromCharCode(c); return "data:" + (t || "application/octet-stream") + ";base64," + btoa(s); }); }
    abort() { this.readyState = 2; }
  }
  // structuredClone: the types pages actually post (no functions, no DOM).
  function structuredClone(v, seen = new Map()) {
    if (typeof v !== "object" || v === null) {
      if (typeof v === "function" || typeof v === "symbol") throw new DOMException((typeof v === "function" ? "Function" : "The") + " object could not be cloned.", "DataCloneError");
      return v;
    }
    if (seen.has(v)) return seen.get(v);
    let out;
    if (v instanceof Date) out = new Date(v.getTime());
    else if (v instanceof RegExp) out = new RegExp(v.source, v.flags);
    else if (v instanceof ArrayBuffer) out = v.slice(0);
    else if (ArrayBuffer.isView(v)) out = new v.constructor(v);
    else if (v instanceof Blob) out = v;
    else if (v instanceof Map) { out = new Map(); seen.set(v, out); for (const [k, x] of v) out.set(structuredClone(k, seen), structuredClone(x, seen)); return out; }
    else if (v instanceof Set) { out = new Set(); seen.set(v, out); for (const x of v) out.add(structuredClone(x, seen)); return out; }
    else if (v instanceof Error) { out = new v.constructor(v.message); out.name = v.name; }
    else if (v instanceof Node) throw new DOMException((typeof v === "function" ? "Function" : "The") + " object could not be cloned.", "DataCloneError");
    else {
      out = Array.isArray(v) ? [] : {};
      seen.set(v, out);
      for (const k of Object.keys(v)) out[k] = structuredClone(v[k], seen);
      return out;
    }
    seen.set(v, out);
    return out;
  }
  class File extends Blob { constructor(p, n, o) { super(p, o); this.name = n; this.lastModified = Date.now(); } }
  class FormData { constructor() { this._l = []; } append(k, v) { this._l.push([k, v]); } get(k) { const e = this._l.find(x => x[0] === k); return e ? e[1] : null; } getAll(k) { return this._l.filter(x => x[0] === k).map(x => x[1]); } has(k) { return this._l.some(x => x[0] === k); } set(k, v) { this.delete(k); this.append(k, v); } delete(k) { this._l = this._l.filter(x => x[0] !== k); } entries() { return this._l[Symbol.iterator](); } [Symbol.iterator]() { return this.entries(); } forEach(f) { this._l.forEach(([k, v]) => f(v, k, this)); } }
  const B64 = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
  function btoa(s) { s = String(s); let o = ""; for (let i = 0; i < s.length; i += 3) { const a = s.charCodeAt(i), b = s.charCodeAt(i + 1), c = s.charCodeAt(i + 2); if (a > 255 || b > 255 || c > 255) throw new DOMException("String contains an invalid character", "InvalidCharacterError"); const n = (a << 16) | ((b || 0) << 8) | (c || 0); o += B64[(n >> 18) & 63] + B64[(n >> 12) & 63] + (i + 1 < s.length ? B64[(n >> 6) & 63] : "=") + (i + 2 < s.length ? B64[n & 63] : "="); } return o; }
  function atob(s) { s = String(s).replace(/[\s=]/g, ""); let o = ""; let buf = 0, bits = 0; for (const ch of s) { const v = B64.indexOf(ch); if (v < 0) throw new DOMException("String contains an invalid character", "InvalidCharacterError"); buf = (buf << 6) | v; bits += 6; if (bits >= 8) { bits -= 8; o += String.fromCharCode((buf >> bits) & 255); } } return o; }

  class Storage {
    constructor(kind) { this._k = kind; }
    getItem(k) { return H.storageGet(this._k, String(k)); }
    setItem(k, v) { if (!H.storageSet(this._k, String(k), String(v))) throw new DOMException("Storage quota exceeded", "QuotaExceededError"); }
    removeItem(k) { H.storageRemove(this._k, String(k)); }
    clear() { H.storageClear(this._k); }
    key(i) { return H.storageKeys(this._k)[i] || null; }
    get length() { return H.storageKeys(this._k).length; }
  }
  const storageProxy = kind => new Proxy(new Storage(kind), {
    get(t, k) { if (typeof k !== "string" || k in t) { const v = t[k]; return typeof v === "function" ? v.bind(t) : v; } const v = t.getItem(k); return v === null ? undefined : v; },
    set(t, k, v) { if (typeof k === "string" && !(k in t)) t.setItem(k, v); return true; },
    deleteProperty(t, k) { t.removeItem(k); return true; },
    ownKeys(t) { return H.storageKeys(t._k); },
    getOwnPropertyDescriptor(t, k) { const v = t.getItem(String(k)); return v === null ? undefined : { value: v, enumerable: true, configurable: true, writable: true }; },
  });

  const location = {
    get href() { return H.url(); }, set href(v) { H.navigate(String(v), false); },
    get _u() { return new URL(H.url()); },
    get protocol() { return this._u.protocol; }, get host() { return this._u.host; }, get hostname() { return this._u.hostname; },
    get port() { return this._u.port; }, get pathname() { return this._u.pathname; }, get search() { return this._u.search; },
    get hash() { return this._u.hash; }, set hash(v) { const u = this._u; u.hash = v; H.navigate(u.href, false); },
    set search(v) { const u = this._u; u.search = v; H.navigate(u.href, false); },
    set pathname(v) { const u = this._u; u.pathname = v; H.navigate(u.href, false); },
    get origin() { return this._u.origin; },
    get ancestorOrigins() { return []; },
    assign(u) { H.navigate(new URL(String(u), H.url()).href, false); },
    replace(u) { H.navigate(new URL(String(u), H.url()).href, true); },
    reload() { H.navigate(H.url(), true); },
    toString() { return H.url(); },
  };
  const history = {
    get length() { return 1; }, state: null, scrollRestoration: "auto",
    pushState(s, _, u) { this._set(s, u, false); },
    replaceState(s, _, u) { this._set(s, u, true); },
    _set(s, u, replace) {
      let json; try { json = s === undefined ? undefined : JSON.stringify(s); } catch (e) { throw new DOMException("state is not serializable", "DataCloneError"); }
      const url = u == null ? H.url() : new URL(String(u), H.url()).href;
      if (new URL(url).origin !== new URL(H.url()).origin) throw new DOMException("cannot change origin", "SecurityError");
      this.state = s === undefined ? null : JSON.parse(json);
      H.setUrl(url, json, replace);
    },
    back() { H.historyGo(-1); }, forward() { H.historyGo(1); }, go(n) { H.historyGo(n | 0); },
  };
  // [oscpu, screen w, screen h, cores, memory, languages, privacy level]
  const FP = H.fingerprint();
  const FP_LANGS = Object.freeze(FP[5].split(","));
  const navigator = {
    userAgent: H.userAgent(), appName: "Netscape", appVersion: "5.0 (" + FP[0].split(";")[0] + ")", appCodeName: "Mozilla", product: "Gecko", productSub: "20100101", vendor: "", vendorSub: "",
    platform: H.platform(), oscpu: FP[0], language: FP_LANGS[0], languages: FP_LANGS, onLine: true, cookieEnabled: true, doNotTrack: "1",
    hardwareConcurrency: +FP[3], maxTouchPoints: H.touch() ? 5 : 0, webdriver: false, pdfViewerEnabled: false, deviceMemory: +FP[4],
    globalPrivacyControl: true,
    plugins: [], mimeTypes: [],
    connection: { effectiveType: "4g", downlink: 10, rtt: 50, saveData: false, addEventListener() {} },
    clipboard: { writeText: () => Promise.reject(new DOMException("denied", "NotAllowedError")), readText: () => Promise.reject(new DOMException("denied", "NotAllowedError")) },
    permissions: { query: () => Promise.resolve({ state: "denied", addEventListener() {} }) },
    mediaDevices: { enumerateDevices: () => Promise.resolve([]), getUserMedia: () => Promise.reject(new DOMException("denied", "NotAllowedError")) },
    // Answers follow the codecs present and the render-quality limits.
    mediaCapabilities: {
      decodingInfo(cfg) {
        cfg = cfg || {};
        const mse = cfg.type === "media-source";
        const q = (t, extra) => t && t.contentType ? H.mediaSupports(t.contentType + extra, mse) !== "" : true;
        const v = cfg.video, a = cfg.audio;
        if (!v && !a) return Promise.reject(new TypeError("decodingInfo needs audio or video"));
        const vExtra = v ? "; width=" + (v.width | 0) + "; height=" + (v.height | 0) + (v.framerate ? "; framerate=" + v.framerate : "") : "";
        const ok = q(v, vExtra) && q(a, "");
        return Promise.resolve({ supported: ok, smooth: ok, powerEfficient: false, keySystemAccess: null, configuration: cfg });
      },
      encodingInfo(cfg) { return Promise.resolve({ supported: false, smooth: false, powerEfficient: false, configuration: cfg }); },
    },
    serviceWorker: undefined,
    storage: { estimate: () => Promise.resolve({ quota: 0, usage: 0 }), persist: () => Promise.resolve(false) },
    // Beacons (analytics/error reports) are not sent; logged for debugging.
    // A fire-and-forget POST (Beacon API). Analytics hosts are still
    // dropped by the tracker blocker in the network layer.
    sendBeacon(url, data) {
      let abs;
      try { abs = new URL(String(url), G.document.baseURI); } catch (e) { throw new TypeError("sendBeacon: invalid URL"); }
      if (abs.protocol !== "http:" && abs.protocol !== "https:") throw new TypeError("sendBeacon: URL must be http(s)");
      const headers = new Headers();
      const body = bodyText(data === undefined ? null : data, headers);
      const hdrs = []; headers.forEach((v, k) => hdrs.push([k, v]));
      const id = H.fetchStart(abs.href, "POST", hdrs, body === undefined ? undefined : Array.from(toBytes(body)));
      if (id >= 0) FETCHES.set(id, () => {});
      return id >= 0;
    },
    javaEnabled() { return false; },
    vibrate() { return false; },
    share: undefined,
    userAgentData: undefined,
    getGamepads() { return []; },
  };
  // With "Ultra" privacy every page sees the same common screen.
  const FAKE_SCREEN = +FP[1] > 0 ? [+FP[1], +FP[2]] : null;
  const screen = {
    get width() { return FAKE_SCREEN ? FAKE_SCREEN[0] : G.innerWidth; }, get height() { return FAKE_SCREEN ? FAKE_SCREEN[1] : G.innerHeight; },
    get availWidth() { return FAKE_SCREEN ? FAKE_SCREEN[0] : G.innerWidth; }, get availHeight() { return FAKE_SCREEN ? FAKE_SCREEN[1] - 40 : G.innerHeight; },
    availLeft: 0, availTop: 0, colorDepth: 24, pixelDepth: 24, isExtended: false,
    orientation: { get type() { return screen.width >= screen.height ? "landscape-primary" : "portrait-primary"; }, angle: 0, addEventListener() {}, removeEventListener() {} },
    addEventListener() {}, removeEventListener() {},
  };
  const performance = {
    now: () => H.now(), timeOrigin: Date.now() - H.now(),
    mark() {}, measure() {}, clearMarks() {}, clearMeasures() {}, getEntries: () => [], getEntriesByType: () => [], getEntriesByName: () => [],
    timing: { navigationStart: Date.now() - H.now() }, navigation: { type: 0 }, memory: undefined,
  };
  const CSS = {
    supports: (p, v) => H.cssSupports(v === undefined ? String(p) : "(" + p + ": " + v + ")"),
    escape: s => String(s).replace(/([^\w-]|^-?\d)/g, (m, c, i) => /\d/.test(c) && !/[^\w-]/.test(c) ? "\\3" + c + " " : "\\" + c),
  };
  function matchMedia(q) {
    const mql = new EventTarget();
    Object.defineProperty(mql, "matches", { get: () => H.mediaMatches(String(q)) });
    mql.media = String(q); mql.onchange = null;
    mql.addListener = cb => mql.addEventListener("change", cb);
    mql.removeListener = cb => mql.removeEventListener("change", cb);
    return mql;
  }
  function getComputedStyle(el, pseudo) {
    const id = idOf(el);
    return new Proxy({}, {
      get(_, k) {
        if (k === "getPropertyValue") return p => H.computed(id, String(p));
        if (k === "getPropertyPriority") return () => "";
        if (k === "length") return 0;
        if (typeof k !== "string") return undefined;
        return H.computed(id, k.startsWith("--") ? k : camelToKebab(k));
      },
    });
  }
  const crypto = {
    getRandomValues(a) {
      if (!ArrayBuffer.isView(a) || a instanceof Float32Array || a instanceof Float64Array) throw new DOMException("not an integer array", "TypeMismatchError");
      if (a.byteLength > 65536) throw new DOMException("too many bytes requested", "QuotaExceededError");
      const b = H.randomBytes(a.byteLength); new Uint8Array(a.buffer, a.byteOffset, a.byteLength).set(b); return a;
    },
    randomUUID() { const h = [...crypto.getRandomValues(new Uint8Array(16))].map(b => b.toString(16).padStart(2, "0")); h[6] = "4" + h[6][1]; h[8] = ((parseInt(h[8], 16) & 0x3f) | 0x80).toString(16); return h.slice(0, 4).join("") + "-" + h.slice(4, 6).join("") + "-" + h.slice(6, 8).join("") + "-" + h.slice(8, 10).join("") + "-" + h.slice(10).join(""); },
    subtle: {
      digest(alg, data) {
        const name = String(typeof alg === "object" && alg ? alg.name : alg).toUpperCase().replace(/^SHA(\d)/, "SHA-$1");
        try {
          const out = H.digest(name, Array.from(toBytes(data)));
          if (!out) return Promise.reject(new DOMException("Unsupported algorithm " + name, "NotSupportedError"));
          return Promise.resolve(new Uint8Array(out).buffer);
        } catch (e) { return Promise.reject(e); }
      },
    },
  };
  const consoleImpl = {};
  for (const [name, level] of [["log", 0], ["info", 0], ["debug", 0], ["trace", 0], ["warn", 1], ["error", 2], ["assert", 2], ["table", 0], ["dir", 0], ["group", 0], ["groupCollapsed", 0], ["groupEnd", 0], ["time", 0], ["timeEnd", 0], ["timeLog", 0], ["count", 0], ["countReset", 0], ["clear", 0]]) {
    consoleImpl[name] = function (...a) {
      if (name === "assert") { if (a[0]) return; a = a.slice(1); }
      H.log(level, a.map(x => { try { return typeof x === "string" ? x : x instanceof Error ? String(x) : JSON.stringify(x); } catch (e) { return String(x); } }).join(" "));
    };
  }
  class Audio extends HTMLAudioElement { constructor(src) { const a = G.document.createElement("audio"); a.preload = "auto"; if (src !== undefined) a.src = src; return a; } }
  class Image extends HTMLImageElement { constructor(w, h) { const i = G.document.createElement("img"); if (w) i.width = w; if (h) i.height = h; return i; } }
  class Option extends HTMLOptionElement { constructor(t, v) { const o = G.document.createElement("option"); if (t) o.textContent = t; if (v !== undefined) o.value = v; return o; } }
  class Worker extends EventTarget { constructor() { super(); throw new DOMException("Workers are not supported yet", "NotSupportedError"); } }
  class BroadcastChannel extends EventTarget { constructor(n) { super(); this.name = n; } postMessage() {} close() {} }
  class MessageChannel { constructor() { this.port1 = new MessagePort(); this.port2 = new MessagePort(); this.port1._other = this.port2; this.port2._other = this.port1; } }
  class MessagePort extends EventTarget { postMessage(d) { const o = this._other; if (o) setTimeout(() => { const e = new MessageEvent("message", { data: d }); o.dispatchEvent(e); if (typeof o.onmessage === "function") {} }, 0); } start() {} close() {} }
  const customElements = {
    define(name, C, opts) {
      name = String(name);
      if (CE.has(name)) throw new DOMException("'" + name + "' has already been defined", "NotSupportedError");
      if (opts && opts.extends) return; // customized built-ins are not supported
      const observed = Array.isArray(C.observedAttributes) ? C.observedAttributes.map(String) : [];
      const def = { C, observed };
      CE.set(name, def); CE_BY_CTOR.set(C, name);
      // Upgrade elements that already exist.
      for (const id of H.query(0, name, false) || []) {
        const el = upgrade(id, def);
        for (const a of observed) { const v = H.getAttr(id, a); if (v !== null) ceCall(el, "attributeChangedCallback", a, null, v); }
        ceCall(el, "connectedCallback");
      }
      const w = CE_WAIT.get(name); if (w) { CE_WAIT.delete(name); w.forEach(r => r(C)); }
    },
    get(name) { const d = CE.get(String(name)); return d ? d.C : undefined; },
    getName(C) { return CE_BY_CTOR.get(C) || null; },
    whenDefined(name) {
      name = String(name);
      if (CE.has(name)) return Promise.resolve(CE.get(name).C);
      return new Promise(r => { const l = CE_WAIT.get(name) || []; l.push(r); CE_WAIT.set(name, l); });
    },
    upgrade(root) { if (root && root.querySelectorAll) for (const el of root.querySelectorAll("*")) void el; },
  };
  function getSelection() { return { rangeCount: 0, isCollapsed: true, type: "None", toString: () => "", removeAllRanges() {}, addRange() {}, getRangeAt() { return null; }, collapse() {}, empty() {} }; }

  // Interface objects, so `x instanceof Window` and friends work.
  class Window extends EventTarget {}
  const iface = (name, obj) => { const C = { [name]: class {} }[name]; if (obj) Object.setPrototypeOf(obj, C.prototype); return C; };
  const Location = iface("Location", location), History = iface("History", history), Navigator = iface("Navigator", navigator);
  const Screen = iface("Screen", screen), Performance = iface("Performance", performance), Crypto = iface("Crypto", crypto);
  const extraInterfaces = {};
  extraInterfaces.CDATASection = class CDATASection extends Text {};
  extraInterfaces.ProcessingInstruction = class ProcessingInstruction extends CharacterData { get target() { return ""; } };
  for (const n of ["StyleSheet", "CSSRule", "CSSStyleRule", "CSSMediaRule", "MediaQueryList", "Selection", "Range", "StaticRange",
    "TreeWalker", "NodeIterator", "NodeFilter", "XPathResult", "XPathEvaluator", "SubtleCrypto", "CryptoKey", "WebSocket", "EventSource",
    "IDBFactory", "IDBDatabase", "IDBRequest", "IDBKeyRange", "Notification", "PerformanceEntry", "PerformanceNavigationTiming",
    "PerformanceResourceTiming", "PerformanceMark", "PerformanceMeasure", "PerformanceLongTaskTiming", "PerformancePaintTiming",
    "RTCPeerConnection", "ReadableStream", "WritableStream", "TransformStream", "CompressionStream",
    "DecompressionStream", "CanvasRenderingContext2D", "WebGLRenderingContext", "WebGL2RenderingContext", "ImageData", "ImageBitmap",
    "OffscreenCanvas", "Path2D", "DOMMatrix", "DOMMatrixReadOnly", "DOMPoint", "DOMPointReadOnly", "DOMQuad", "ElementInternals",
    "CustomElementRegistry", "ShadowRoot", "HTMLFieldSetElement", "HTMLLegendElement", "HTMLDataListElement", "HTMLOutputElement",
    "HTMLProgressElement", "HTMLMeterElement", "HTMLMapElement", "HTMLAreaElement", "HTMLTableSectionElement", "HTMLTableCaptionElement",
    "HTMLTableColElement", "HTMLQuoteElement", "HTMLModElement", "HTMLMenuElement", "HTMLBaseElement", "HTMLFrameSetElement",
    "HTMLFrameElement", "HTMLMarqueeElement", "HTMLParamElement", "HTMLTrackElement", "HTMLDListElement", "HTMLDataElement",
    "SVGGraphicsElement", "SVGPathElement", "SVGGElement", "SVGUseElement", "SVGSymbolElement", "SVGImageElement", "SVGTextElement",
    "SVGAnimatedString", "SVGRectElement", "SVGCircleElement", "MathMLElement", "FileReader", "FileList", "Clipboard", "ClipboardItem",
    "DataTransfer", "Gamepad", "Geolocation", "PushManager", "ServiceWorkerContainer", "Cache", "CacheStorage", "Lock", "LockManager",
    "Permissions", "PermissionStatus", "VisualViewport", "BarProp", "External", "Plugin", "PluginArray", "MimeType", "MimeTypeArray",
    "TextTrack", "VideoTrack", "AudioTrack", "AudioContext", "OfflineAudioContext", "AnimationEffect",
    "KeyframeEffect", "Animation", "AnimationTimeline", "DocumentTimeline", "ScrollTimeline", "Highlight", "Sanitizer", "TrustedHTML",
    "TrustedScript", "TrustedScriptURL", "TrustedTypePolicy", "TrustedTypePolicyFactory", "ReportingObserver", "Report",
    // Further interfaces Firefox exposes on window (stubs unless implemented above).
    "SVGAElement", "SVGAngle", "SVGAnimateElement", "SVGAnimateMotionElement", "SVGAnimateTransformElement", "SVGAnimatedAngle",
    "SVGAnimatedBoolean", "SVGAnimatedEnumeration", "SVGAnimatedInteger", "SVGAnimatedLength", "SVGAnimatedLengthList",
    "SVGAnimatedNumber", "SVGAnimatedNumberList", "SVGAnimatedPreserveAspectRatio", "SVGAnimatedRect", "SVGAnimatedTransformList",
    "SVGAnimationElement", "SVGClipPathElement", "SVGComponentTransferFunctionElement", "SVGDefsElement", "SVGDescElement",
    "SVGEllipseElement", "SVGFEBlendElement", "SVGFEColorMatrixElement", "SVGFEComponentTransferElement", "SVGFECompositeElement",
    "SVGFEConvolveMatrixElement", "SVGFEDiffuseLightingElement", "SVGFEDisplacementMapElement", "SVGFEDistantLightElement",
    "SVGFEDropShadowElement", "SVGFEFloodElement", "SVGFEFuncAElement", "SVGFEFuncBElement", "SVGFEFuncGElement", "SVGFEFuncRElement",
    "SVGFEGaussianBlurElement", "SVGFEImageElement", "SVGFEMergeElement", "SVGFEMergeNodeElement", "SVGFEMorphologyElement",
    "SVGFEOffsetElement", "SVGFEPointLightElement", "SVGFESpecularLightingElement", "SVGFESpotLightElement", "SVGFETileElement",
    "SVGFETurbulenceElement", "SVGFilterElement", "SVGForeignObjectElement", "SVGGeometryElement", "SVGGradientElement", "SVGLength",
    "SVGLengthList", "SVGLineElement", "SVGLinearGradientElement", "SVGMPathElement", "SVGMarkerElement", "SVGMaskElement", "SVGMatrix",
    "SVGMetadataElement", "SVGNumber", "SVGNumberList", "SVGPatternElement", "SVGPoint", "SVGPointList", "SVGPolygonElement",
    "SVGPolylineElement", "SVGPreserveAspectRatio", "SVGRadialGradientElement", "SVGRect", "SVGScriptElement", "SVGSetElement",
    "SVGStopElement", "SVGStringList", "SVGStyleElement", "SVGSwitchElement", "SVGTSpanElement", "SVGTextContentElement",
    "SVGTextPathElement", "SVGTextPositioningElement", "SVGTitleElement", "SVGTransform", "SVGTransformList", "SVGUnitTypes",
    "SVGViewElement", "SpeechSynthesis", "SpeechSynthesisErrorEvent", "SpeechSynthesisEvent", "SpeechSynthesisUtterance",
    "SpeechSynthesisVoice", "AnalyserNode", "AudioBuffer", "AudioBufferSourceNode", "AudioDestinationNode", "AudioListener", "AudioNode",
    "AudioParam", "AudioParamMap", "AudioProcessingEvent", "AudioScheduledSourceNode", "AudioWorklet", "AudioWorkletNode",
    "BaseAudioContext", "BiquadFilterNode", "ChannelMergerNode", "ChannelSplitterNode", "ConstantSourceNode", "ConvolverNode",
    "DelayNode", "DynamicsCompressorNode", "GainNode", "IIRFilterNode", "MediaElementAudioSourceNode", "MediaStreamAudioDestinationNode",
    "MediaStreamAudioSourceNode", "OfflineAudioCompletionEvent", "OscillatorNode", "PannerNode", "PeriodicWave", "ScriptProcessorNode",
    "StereoPannerNode", "WaveShaperNode", "CSSAnimation", "CSSConditionRule", "CSSContainerRule", "CSSCounterStyleRule",
    "CSSFontFaceRule", "CSSFontFeatureValuesRule", "CSSGroupingRule", "CSSImportRule", "CSSKeyframeRule", "CSSKeyframesRule",
    "CSSLayerBlockRule", "CSSLayerStatementRule", "CSSNamespaceRule", "CSSPageRule", "CSSPropertyRule", "CSSRuleList", "CSSSupportsRule",
    "CSSTransition", "IDBCursor", "IDBCursorWithValue", "IDBIndex", "IDBObjectStore", "IDBOpenDBRequest", "IDBTransaction",
    "IDBVersionChangeEvent", "MediaKeyMessageEvent", "MediaKeySession", "MediaKeyStatusMap", "MediaKeySystemAccess", "MediaKeys",
    "MediaDeviceInfo", "MediaDevices", "MediaRecorder", "MediaSession", "MediaStream", "MediaStreamTrack", "MediaStreamTrackEvent",
    "NavigationPreloadManager", "PaintRequest", "PaintRequestList", "PerformanceEventTiming", "PerformanceServerTiming",
    "PerformanceTiming", "PerformanceNavigation", "ScreenOrientation", "ScrollAreaEvent", "SecurityPolicyViolationEvent",
    "ServiceWorker", "ServiceWorkerRegistration", "SharedWorker", "StorageManager", "Worklet", "XSLTProcessor", "CaretPosition",
    "DeviceMotionEvent", "DeviceOrientationEvent", "Credential", "CredentialsContainer", "PublicKeyCredential", "AuthenticatorResponse",
    "AuthenticatorAttestationResponse", "AuthenticatorAssertionResponse", "GeolocationCoordinates", "GeolocationPosition",
    "GeolocationPositionError", "GamepadButton", "GamepadEvent", "VTTCue", "VTTRegion", "TextTrackCue", "TextTrackCueList",
    "TextTrackList", "VideoTrackList", "AudioTrackList", "TrackEvent", "UserActivation", "WebTransport", "Directory", "FileSystem",
    "FileSystemDirectoryEntry", "FileSystemDirectoryHandle", "FileSystemDirectoryReader", "FileSystemEntry", "FileSystemFileEntry",
    "FileSystemFileHandle", "FileSystemHandle", "FileSystemWritableFileStream", "Lock", "MediaError", "MessageChannel",
    "BroadcastChannel", "ByteLengthQueuingStrategy", "CountQueuingStrategy", "ReadableByteStreamController",
    "ReadableStreamBYOBReader", "ReadableStreamBYOBRequest", "ReadableStreamDefaultController", "ReadableStreamDefaultReader",
    "WritableStreamDefaultController", "WritableStreamDefaultWriter", "TransformStreamDefaultController", "ImageBitmapRenderingContext",
    "OffscreenCanvasRenderingContext2D", "CanvasGradient", "CanvasPattern", "TextMetrics", "WebGLActiveInfo", "WebGLBuffer",
    "WebGLContextEvent", "WebGLFramebuffer", "WebGLProgram", "WebGLQuery", "WebGLRenderbuffer", "WebGLSampler", "WebGLShader",
    "WebGLShaderPrecisionFormat", "WebGLSync", "WebGLTexture", "WebGLTransformFeedback", "WebGLUniformLocation",
    "WebGLVertexArrayObject", "XPathExpression", "KeyEvent", "MutationEvent", "PopupBlockedEvent", "ContentVisibilityAutoStateChangeEvent",
    "ElementInternals", "CustomStateSet", "FragmentDirective", "Navigation", "NavigationHistoryEntry", "NavigateEvent"])
    extraInterfaces[n] = iface(n);
  // Element subclasses must stay in the Element hierarchy.
  for (const n of Object.keys(extraInterfaces)) {
    if (/^HTML.*Element$/.test(n)) extraInterfaces[n] = { [n]: class extends HTMLElement {} }[n];
    else if (/^SVG.*Element$/.test(n)) extraInterfaces[n] = { [n]: class extends SVGElement {} }[n];
  }
  extraInterfaces.ShadowRoot = DocumentFragment;
  extraInterfaces.NodeFilter = Object.assign(extraInterfaces.NodeFilter, { FILTER_ACCEPT: 1, FILTER_REJECT: 2, FILTER_SKIP: 3, SHOW_ALL: 0xFFFFFFFF, SHOW_ELEMENT: 1, SHOW_TEXT: 4, SHOW_COMMENT: 128 });
  for (const n of Object.keys(extraInterfaces)) {
    if (!(n in G)) Object.defineProperty(G, n, { value: extraInterfaces[n], writable: true, configurable: true, enumerable: false });
  }
  // Window bars (always visible here) and the user-activation state.
  for (const n of ["locationbar", "menubar", "personalbar", "scrollbars", "statusbar", "toolbar"]) {
    const bar = Object.create(G.BarProp.prototype, { visible: { get() { return true; }, enumerable: true, configurable: true } });
    Object.defineProperty(G, n, { get() { return bar; }, set(v) {}, configurable: true, enumerable: true });
  }
  {
    const ua = Object.create(G.UserActivation.prototype);
    Object.defineProperties(ua, {
      hasBeenActive: { get() { return USER_ACTIVATION.has; }, enumerable: true, configurable: true },
      isActive: { get() { return performance.now() - USER_ACTIVATION.at < 5000; }, enumerable: true, configurable: true },
    });
    Object.defineProperty(navigator, "userActivation", { get() { return ua; }, enumerable: true, configurable: true });
  }

  // ---------------------------------------------------------------------
  // Install globals
  // ---------------------------------------------------------------------
  Object.setPrototypeOf(G, Window.prototype);
  // window.length: the number of child frames.
  Object.defineProperty(G, "length", { get() { return G.document.getElementsByTagName("iframe").length; }, set(v) {}, configurable: true, enumerable: true });
  const globals = {
    Window, Location, History, Navigator, Screen, Performance, Crypto,
    window: G, self: G, globalThis: G, frames: G, parent: G, top: G, opener: null, frameElement: null,
    document, location, history, navigator, screen, performance, crypto, CSS, console: consoleImpl,
    localStorage: storageProxy("local"), sessionStorage: storageProxy("session"),
    customElements, visualViewport: null, name: "", closed: false, status: "", origin: "",
    Event, CustomEvent, UIEvent, MouseEvent, PointerEvent, KeyboardEvent, FocusEvent, InputEvent, ErrorEvent, MessageEvent,
    PopStateEvent, ProgressEvent, WheelEvent: MouseEvent, TouchEvent: UIEvent, AnimationEvent: Event, TransitionEvent: Event, HashChangeEvent: Event, PageTransitionEvent: Event, SubmitEvent: Event, StorageEvent: Event, PromiseRejectionEvent: Event, ClipboardEvent: Event, DragEvent: MouseEvent, CompositionEvent: UIEvent, SecurityPolicyViolationEvent: Event,
    EventTarget, Node, Element, HTMLElement, SVGElement, SVGSVGElement: SVGElement, Text, Comment, CharacterData, DocumentFragment, Document, HTMLDocument: Document, ShadowRoot: DocumentFragment, Attr, NamedNodeMap, NodeList, HTMLCollection: NodeList, DOMTokenList,
    CSSStyleDeclaration, CSSStyleSheet, DOMRect, DOMRectReadOnly: DOMRect, DOMException,
    HTMLAnchorElement, HTMLImageElement, HTMLScriptElement, HTMLLinkElement, HTMLStyleElement, HTMLTemplateElement, HTMLInputElement,
    HTMLTextAreaElement, HTMLButtonElement, HTMLSelectElement, HTMLOptionElement, HTMLFormElement, HTMLIFrameElement, HTMLCanvasElement,
    HTMLMediaElement, HTMLVideoElement, HTMLAudioElement, HTMLDialogElement, HTMLDetailsElement, HTMLBodyElement, HTMLHeadElement,
    HTMLHtmlElement, HTMLDivElement, HTMLSpanElement, HTMLParagraphElement, HTMLMetaElement, HTMLLabelElement, HTMLUListElement,
    HTMLOListElement, HTMLLIElement, HTMLTableElement, HTMLTableRowElement, HTMLTableCellElement, HTMLHeadingElement, HTMLPreElement,
    HTMLBRElement, HTMLHRElement, HTMLUnknownElement, HTMLSlotElement, HTMLTimeElement, HTMLPictureElement, HTMLSourceElement, HTMLObjectElement, HTMLEmbedElement, HTMLTitleElement,
    Image, Option, Audio,
    MutationObserver, IntersectionObserver, IntersectionObserverEntry, ResizeObserver, PerformanceObserver,
    setTimeout, setInterval, clearTimeout, clearInterval: clearTimeout, requestAnimationFrame, cancelAnimationFrame,
    requestIdleCallback, cancelIdleCallback, queueMicrotask,
    fetch, Headers, Request, Response, XMLHttpRequest, AbortController, AbortSignal, FormData, Blob, File,
    URL, URLSearchParams, TextEncoder, TextDecoder, btoa, atob, Storage,
    DOMParser, XMLSerializer, DOMImplementation: Object,
    matchMedia, getComputedStyle, getSelection, Worker, SharedWorker: Worker, BroadcastChannel, MessageChannel, MessagePort,
    structuredClone: v => structuredClone(v), FileReader,
    reportError, alert() {}, confirm() { return false; }, prompt() { return null; }, print() {}, open() { return null; }, close() {}, stop() {}, focus() {}, blur() {},
    postMessage(data) { setTimeout(() => G.dispatchEvent(new MessageEvent("message", { data, origin: location.origin, source: G })), 0); },
    scrollTo(x, y) { if (typeof x === "object" && x) y = x.top; if (y !== undefined) H.scrollTo(+y || 0); ioSchedule(0); },
    scroll(x, y) { G.scrollTo(x, y); }, scrollBy(x, y) { if (typeof x === "object" && x) y = x.top; H.scrollTo(H.scroll()[1] + (+y || 0)); ioSchedule(0); },
    moveTo() {}, resizeTo() {},
  };
  for (const k of Object.keys(globals)) Object.defineProperty(G, k, { value: globals[k], writable: true, configurable: true, enumerable: false });
  Object.defineProperty(G, "innerWidth", { get: () => H.viewport()[0], configurable: true });
  Object.defineProperty(G, "innerHeight", { get: () => H.viewport()[1], configurable: true });
  Object.defineProperty(G, "outerWidth", { get: () => FAKE_SCREEN ? FAKE_SCREEN[0] : H.viewport()[0], configurable: true });
  Object.defineProperty(G, "outerHeight", { get: () => FAKE_SCREEN ? FAKE_SCREEN[1] - 40 : H.viewport()[1], configurable: true });
  Object.defineProperty(G, "devicePixelRatio", { get: () => H.dpr(), configurable: true });
  for (const k of ["scrollY", "pageYOffset"]) Object.defineProperty(G, k, { get: () => H.scroll()[1], configurable: true });
  for (const k of ["scrollX", "pageXOffset", "screenX", "screenY", "screenLeft", "screenTop"]) Object.defineProperty(G, k, { get: () => 0, configurable: true });
  Object.defineProperty(G, "isSecureContext", { get: () => /^https:|^about:|^file:/.test(H.url()), configurable: true });
  for (const k of ["MediaSource", "SourceBuffer", "SourceBufferList", "TimeRanges", "MediaError"]) {
    Object.defineProperty(G, k, {
      get() { return loadMedia()[k]; },
      set(v) { Object.defineProperty(G, k, { value: v, writable: true, configurable: true, enumerable: false }); },
      configurable: true, enumerable: false,
    });
  }
  for (const ev of ["load", "error", "resize", "scroll", "message", "popstate", "hashchange", "beforeunload", "unload", "pagehide", "pageshow", "focus", "blur", "online", "offline", "storage", "click", "keydown", "keyup"]) G["on" + ev] = null;
  // Built-ins look like built-ins: Function.prototype.toString reports
  // native code for the platform's own functions (they happen to be written
  // in JS here) and interface prototypes carry their names, so that
  // Object.prototype.toString gives "[object Navigator]" as in browsers.
  // WebIDL constants live on the interface object and on its prototype
  // (so `node.ELEMENT_NODE` works), read-only and non-configurable.
  const WEBIDL_CONSTANTS = {
    Node: { ELEMENT_NODE: 1, ATTRIBUTE_NODE: 2, TEXT_NODE: 3, CDATA_SECTION_NODE: 4, ENTITY_REFERENCE_NODE: 5, ENTITY_NODE: 6,
      PROCESSING_INSTRUCTION_NODE: 7, COMMENT_NODE: 8, DOCUMENT_NODE: 9, DOCUMENT_TYPE_NODE: 10, DOCUMENT_FRAGMENT_NODE: 11, NOTATION_NODE: 12,
      DOCUMENT_POSITION_DISCONNECTED: 1, DOCUMENT_POSITION_PRECEDING: 2, DOCUMENT_POSITION_FOLLOWING: 4, DOCUMENT_POSITION_CONTAINS: 8,
      DOCUMENT_POSITION_CONTAINED_BY: 16, DOCUMENT_POSITION_IMPLEMENTATION_SPECIFIC: 32 },
    Event: { NONE: 0, CAPTURING_PHASE: 1, AT_TARGET: 2, BUBBLING_PHASE: 3 },
    KeyboardEvent: { DOM_KEY_LOCATION_STANDARD: 0, DOM_KEY_LOCATION_LEFT: 1, DOM_KEY_LOCATION_RIGHT: 2, DOM_KEY_LOCATION_NUMPAD: 3 },
    XMLHttpRequest: { UNSENT: 0, OPENED: 1, HEADERS_RECEIVED: 2, LOADING: 3, DONE: 4 },
    FileReader: { EMPTY: 0, LOADING: 1, DONE: 2 },
    WebSocket: { CONNECTING: 0, OPEN: 1, CLOSING: 2, CLOSED: 3 },
    EventSource: { CONNECTING: 0, OPEN: 1, CLOSED: 2 },
    HTMLMediaElement: { NETWORK_EMPTY: 0, NETWORK_IDLE: 1, NETWORK_LOADING: 2, NETWORK_NO_SOURCE: 3,
      HAVE_NOTHING: 0, HAVE_METADATA: 1, HAVE_CURRENT_DATA: 2, HAVE_FUTURE_DATA: 3, HAVE_ENOUGH_DATA: 4 },
    MediaError: { MEDIA_ERR_ABORTED: 1, MEDIA_ERR_NETWORK: 2, MEDIA_ERR_DECODE: 3, MEDIA_ERR_SRC_NOT_SUPPORTED: 4 },
    Range: { START_TO_START: 0, START_TO_END: 1, END_TO_END: 2, END_TO_START: 3 },
    CSSRule: { STYLE_RULE: 1, CHARSET_RULE: 2, IMPORT_RULE: 3, MEDIA_RULE: 4, FONT_FACE_RULE: 5, PAGE_RULE: 6, KEYFRAMES_RULE: 7,
      KEYFRAME_RULE: 8, NAMESPACE_RULE: 10, COUNTER_STYLE_RULE: 11, SUPPORTS_RULE: 12, FONT_FEATURE_VALUES_RULE: 14 },
    DOMException: DOMEXCEPTION_CODES,
  };
  function defineWebIdlConstants() {
    for (const name in WEBIDL_CONSTANTS) {
      const I = G[name];
      if (typeof I !== "function") continue;
      for (const [k, v] of Object.entries(WEBIDL_CONSTANTS[name])) {
        for (const o of [I, I.prototype]) {
          if (!o) continue;
          try { Object.defineProperty(o, k, { value: v, writable: false, enumerable: true, configurable: false }); } catch (e) {}
        }
      }
    }
  }
  G.__rcSealNatives = function () {
    delete G.__rcSealNatives;
    defineWebIdlConstants();
    PLATFORM_GLOBALS = Reflect.ownKeys(G).filter(k => typeof k === "string" && !k.startsWith("__rc"));
    markNatives(G);
    for (const n of ["document", "navigator", "location", "history", "screen", "performance", "localStorage", "sessionStorage",
      "crypto", "console", "CSS", "customElements", "visualViewport", "Intl", "indexedDB", "caches", "speechSynthesis", "trustedTypes"]) {
      let o; try { o = G[n]; } catch (e) { continue; }
      markNatives(o);
    }
    try { Object.defineProperty(G, Symbol.toStringTag, { value: "Window", configurable: true, writable: false, enumerable: false }); } catch (e) {}
  };
})();
