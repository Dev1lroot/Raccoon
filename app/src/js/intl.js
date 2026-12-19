// SPDX-License-Identifier: AGPL-3.0-or-later
// A compact ECMA-402 (Intl) for page scripts. QuickJS ships without Intl,
// and many sites call Intl.NumberFormat / DateTimeFormat on startup and
// stop working when it is missing. This covers English formatting rules
// (the only locale data we ship), which is what pages fall back to anyway.
(function () {
  "use strict";
  if (typeof globalThis.Intl === "object") return;
  const H = globalThis.__rcIntlHost || {};
  const LOCALE = "en-US";
  const TZ = () => (H.timeZone ? H.timeZone() : "UTC");

  function canonLocales(l) {
    if (l === undefined) return [];
    const a = Array.isArray(l) ? l : [l];
    return a.map(x => { try { return String(x).replace(/_/g, "-"); } catch (e) { throw new RangeError("Invalid language tag"); } });
  }
  const supported = () => [LOCALE];

  // ---------------------------------------------------------------- numbers
  const CURRENCY = { USD: "$", EUR: "€", GBP: "£", JPY: "¥", RUB: "₽", INR: "₹", CNY: "CN¥", KRW: "₩", UAH: "₴", BRL: "R$", CAD: "CA$", AUD: "A$" };
  function group(intStr, sep) { return intStr.replace(/\B(?=(\d{3})+(?!\d))/g, sep); }

  class NumberFormat {
    constructor(locales, o) {
      o = Object(o === undefined ? {} : o);
      this._o = {
        locale: LOCALE, numberingSystem: "latn",
        style: o.style || "decimal", currency: o.currency ? String(o.currency).toUpperCase() : undefined,
        currencyDisplay: o.currencyDisplay || "symbol", unit: o.unit, unitDisplay: o.unitDisplay || "short",
        notation: o.notation || "standard", compactDisplay: o.compactDisplay || "short",
        signDisplay: o.signDisplay || "auto", useGrouping: o.useGrouping === undefined ? (o.notation === "compact" ? "min2" : "auto") : o.useGrouping,
        minimumIntegerDigits: o.minimumIntegerDigits || 1,
      };
      if (this._o.style === "currency" && !this._o.currency) throw new TypeError("Currency code is required with currency style.");
      const defMin = this._o.style === "currency" ? (this._o.currency === "JPY" || this._o.currency === "KRW" ? 0 : 2) : 0;
      const defMax = this._o.style === "currency" ? defMin : this._o.style === "percent" ? 0 : 3;
      let min = o.minimumFractionDigits, max = o.maximumFractionDigits;
      if (min === undefined && max === undefined) { min = defMin; max = defMax; }
      else if (min === undefined) min = Math.min(defMin, max);
      else if (max === undefined) max = Math.max(min, defMax);
      if (min > max) throw new RangeError("maximumFractionDigits value is out of range.");
      this._o.minimumFractionDigits = min; this._o.maximumFractionDigits = max;
      if (o.maximumSignificantDigits !== undefined) { this._o.minimumSignificantDigits = o.minimumSignificantDigits || 1; this._o.maximumSignificantDigits = o.maximumSignificantDigits; }
      this.format = this.format.bind(this);
    }
    _digits(x) {
      const o = this._o;
      if (o.maximumSignificantDigits !== undefined) {
        if (x === 0) return "0";
        let s = Number(x.toPrecision(o.maximumSignificantDigits)).toString();
        if (/e/.test(s)) s = Number(s).toFixed(20).replace(/\.?0+$/, "");
        return s;
      }
      let s = x.toFixed(o.maximumFractionDigits);
      if (o.maximumFractionDigits > o.minimumFractionDigits) {
        const [i, f = ""] = s.split(".");
        let ff = f;
        while (ff.length > o.minimumFractionDigits && ff.endsWith("0")) ff = ff.slice(0, -1);
        s = ff ? i + "." + ff : i;
      }
      return s;
    }
    formatToParts(x) {
      const o = this._o;
      x = typeof x === "bigint" ? Number(x) : Number(x);
      const parts = [];
      const neg = x < 0 || Object.is(x, -0);
      if (isNaN(x)) return [{ type: "nan", value: "NaN" }];
      let v = Math.abs(x);
      if (o.style === "percent") v *= 100;
      let suffix = "";
      if (o.notation === "compact" && isFinite(v)) {
        const steps = o.compactDisplay === "long" ? [[1e12, " trillion"], [1e9, " billion"], [1e6, " million"], [1e3, " thousand"]] : [[1e12, "T"], [1e9, "B"], [1e6, "M"], [1e3, "K"]];
        for (const [n, s] of steps) if (v >= n) { v = v / n; suffix = s; break; }
        // Compact notation keeps two significant digits below 100.
        if (o.maximumSignificantDigits === undefined && o.maximumFractionDigits === (o.style === "percent" ? 0 : 3)) v = v < 100 ? Math.round(v * 10) / 10 : Math.round(v);
        if (!suffix && o.maximumSignificantDigits === undefined) v = Math.round(v);
      }
      const showSign = o.signDisplay === "always" || (o.signDisplay === "exceptZero" && x !== 0) || (o.signDisplay !== "never" && neg && x !== 0) || (o.signDisplay === "negative" && neg && x !== 0);
      if (showSign) parts.push(neg ? { type: "minusSign", value: "-" } : { type: "plusSign", value: "+" });
      if (o.style === "currency") {
        const sym = o.currencyDisplay === "code" ? o.currency + " " : o.currencyDisplay === "name" ? "" : (CURRENCY[o.currency] || o.currency + " ");
        if (sym) parts.push({ type: "currency", value: sym });
      }
      if (!isFinite(v)) parts.push({ type: "infinity", value: "∞" });
      else {
        const s = this._digits(v);
        let [i, f] = s.split(".");
        i = i.padStart(o.minimumIntegerDigits, "0");
        const grouping = o.useGrouping !== false && !(o.useGrouping === "min2" && i.length < 5);
        const g = grouping ? group(i, ",") : i;
        g.split(",").forEach((chunk, k) => { if (k) parts.push({ type: "group", value: "," }); parts.push({ type: "integer", value: chunk }); });
        if (f !== undefined) { parts.push({ type: "decimal", value: "." }); parts.push({ type: "fraction", value: f }); }
      }
      if (suffix) {
        if (suffix.startsWith(" ")) parts.push({ type: "literal", value: " " });
        parts.push({ type: "compact", value: suffix.trim() });
      }
      if (o.style === "percent") parts.push({ type: "percentSign", value: "%" });
      if (o.style === "currency" && o.currencyDisplay === "name") parts.push({ type: "literal", value: " " }, { type: "currency", value: o.currency });
      if (o.style === "unit" && o.unit) {
        const short = { second: "sec", minute: "min", hour: "hr", day: "day", kilobyte: "kB", megabyte: "MB", gigabyte: "GB", byte: "byte", percent: "%", kilometer: "km", meter: "m", celsius: "°C" };
        const u = o.unitDisplay === "long" ? " " + o.unit + "s" : o.unitDisplay === "narrow" ? (short[o.unit] || o.unit) : " " + (short[o.unit] || o.unit);
        parts.push({ type: "unit", value: u });
      }
      return parts;
    }
    format(x) { return this.formatToParts(x).map(p => p.value).join(""); }
    formatRange(a, b) { return this.format(a) + "–" + this.format(b); }
    resolvedOptions() { return Object.assign({}, this._o); }
    static supportedLocalesOf() { return supported(); }
  }

  // ------------------------------------------------------------ date / time
  const MONTHS = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
  const DAYS = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];
  class DateTimeFormat {
    constructor(locales, o) {
      o = Object(o === undefined ? {} : o);
      const keys = ["weekday", "era", "year", "month", "day", "hour", "minute", "second", "timeZoneName", "dayPeriod", "fractionalSecondDigits"];
      const any = keys.some(k => o[k] !== undefined) || o.dateStyle || o.timeStyle;
      this._o = { locale: LOCALE, calendar: "gregory", numberingSystem: "latn", timeZone: o.timeZone || TZ() };
      for (const k of keys) if (o[k] !== undefined) this._o[k] = o[k];
      if (o.dateStyle) this._o.dateStyle = o.dateStyle;
      if (o.timeStyle) this._o.timeStyle = o.timeStyle;
      if (!any) { this._o.year = "numeric"; this._o.month = "numeric"; this._o.day = "numeric"; }
      this._o.hour12 = o.hour12 !== undefined ? !!o.hour12 : o.hourCycle ? /h1[12]/.test(o.hourCycle) : true;
      this._utc = /^(utc|etc\/utc|gmt|etc\/gmt)$/i.test(this._o.timeZone);
      this.format = this.format.bind(this);
    }
    _f(d) {
      const t = d === undefined ? Date.now() : +d;
      if (isNaN(t)) throw new RangeError("Invalid time value");
      const x = new Date(t), u = this._utc;
      return { y: u ? x.getUTCFullYear() : x.getFullYear(), m: u ? x.getUTCMonth() : x.getMonth(), d: u ? x.getUTCDate() : x.getDate(), wd: u ? x.getUTCDay() : x.getDay(), h: u ? x.getUTCHours() : x.getHours(), mi: u ? x.getUTCMinutes() : x.getMinutes(), s: u ? x.getUTCSeconds() : x.getSeconds(), ms: u ? x.getUTCMilliseconds() : x.getMilliseconds() };
    }
    formatToParts(when) {
      const o = this._o, f = this._f(when), P = [];
      const lit = v => P.push({ type: "literal", value: v });
      const two = n => String(n).padStart(2, "0");
      let ds = o.dateStyle, ts = o.timeStyle;
      const date = {}, time = {};
      if (ds === "full") Object.assign(date, { weekday: "long", month: "long", day: "numeric", year: "numeric" });
      else if (ds === "long") Object.assign(date, { month: "long", day: "numeric", year: "numeric" });
      else if (ds === "medium") Object.assign(date, { month: "short", day: "numeric", year: "numeric" });
      else if (ds === "short") Object.assign(date, { month: "numeric", day: "numeric", year: "2-digit" });
      else for (const k of ["weekday", "year", "month", "day"]) if (o[k]) date[k] = o[k];
      if (ts) Object.assign(time, { hour: "numeric", minute: "2-digit" }, ts === "short" ? {} : { second: "2-digit" });
      else for (const k of ["hour", "minute", "second"]) if (o[k]) time[k] = o[k];
      if (date.weekday) { const n = DAYS[f.wd]; P.push({ type: "weekday", value: date.weekday === "long" ? n : date.weekday === "short" ? n.slice(0, 3) : n[0] }); if (date.month || date.day || date.year) lit(", "); }
      const textMonth = date.month === "long" || date.month === "short" || date.month === "narrow";
      if (textMonth) {
        const n = MONTHS[f.m];
        P.push({ type: "month", value: date.month === "long" ? n : date.month === "short" ? n.slice(0, 3) : n[0] });
        if (date.day) { lit(" "); P.push({ type: "day", value: date.day === "2-digit" ? two(f.d) : String(f.d) }); }
        if (date.year) { lit(date.day ? ", " : " "); P.push({ type: "year", value: date.year === "2-digit" ? two(f.y % 100) : String(f.y) }); }
      } else if (date.month || date.day || date.year) {
        const seq = [];
        if (date.month) seq.push({ type: "month", value: date.month === "2-digit" ? two(f.m + 1) : String(f.m + 1) });
        if (date.day) seq.push({ type: "day", value: date.day === "2-digit" ? two(f.d) : String(f.d) });
        if (date.year) seq.push({ type: "year", value: date.year === "2-digit" ? two(f.y % 100) : String(f.y) });
        seq.forEach((p, i) => { if (i) lit("/"); P.push(p); });
      }
      if (time.hour || time.minute || time.second) {
        if (P.length) lit(ds && ts ? (ds === "full" || ds === "long" ? " at " : ", ") : ", ");
        const h12 = o.hour12;
        if (time.hour) { const h = h12 ? (f.h % 12 || 12) : f.h; P.push({ type: "hour", value: time.hour === "2-digit" || !h12 ? two(h) : String(h) }); }
        if (time.minute) { if (time.hour) lit(":"); P.push({ type: "minute", value: two(f.mi) }); }
        if (time.second) { lit(":"); P.push({ type: "second", value: two(f.s) }); }
        if (o.fractionalSecondDigits) { lit("."); P.push({ type: "fractionalSecond", value: String(f.ms).padStart(3, "0").slice(0, o.fractionalSecondDigits) }); }
        if (time.hour && h12) { lit(" "); P.push({ type: "dayPeriod", value: f.h < 12 ? "AM" : "PM" }); }
        if (o.timeZoneName || ts === "full" || ts === "long") { lit(" "); P.push({ type: "timeZoneName", value: this._utc ? "UTC" : o.timeZone }); }
      }
      return P;
    }
    format(d) { return this.formatToParts(d).map(p => p.value).join(""); }
    formatRange(a, b) { return this.format(a) + " – " + this.format(b); }
    resolvedOptions() { return Object.assign({}, this._o); }
    static supportedLocalesOf() { return supported(); }
  }

  // ------------------------------------------------------------- the rest
  class PluralRules {
    constructor(l, o) { this._type = (o && o.type) || "cardinal"; }
    select(n) {
      n = Math.abs(Number(n));
      if (this._type === "ordinal") { const a = n % 10, b = n % 100; return a === 1 && b !== 11 ? "one" : a === 2 && b !== 12 ? "two" : a === 3 && b !== 13 ? "few" : "other"; }
      return n === 1 ? "one" : "other";
    }
    resolvedOptions() { return { locale: LOCALE, type: this._type, pluralCategories: this._type === "ordinal" ? ["few", "one", "two", "other"] : ["one", "other"] }; }
    static supportedLocalesOf() { return supported(); }
  }
  class Collator {
    constructor(l, o) { o = o || {}; this._num = !!o.numeric; this._base = o.sensitivity === "base" || o.sensitivity === "accent"; this.compare = this.compare.bind(this); }
    compare(a, b) {
      a = String(a); b = String(b);
      if (this._base) { a = a.toLowerCase(); b = b.toLowerCase(); }
      if (this._num) {
        const re = /(\d+|\D+)/g, x = a.match(re) || [], y = b.match(re) || [];
        for (let i = 0; i < Math.min(x.length, y.length); i++) {
          const p = x[i], q = y[i];
          if (/^\d/.test(p) && /^\d/.test(q)) { const d = Number(p) - Number(q); if (d) return d < 0 ? -1 : 1; }
          else if (p !== q) return p < q ? -1 : 1;
        }
        return x.length - y.length < 0 ? -1 : x.length > y.length ? 1 : 0;
      }
      const la = a.toLowerCase(), lb = b.toLowerCase();
      if (la !== lb) return la < lb ? -1 : 1;
      return a < b ? 1 : a > b ? -1 : 0;
    }
    resolvedOptions() { return { locale: LOCALE, usage: "sort", sensitivity: "variant", numeric: this._num }; }
    static supportedLocalesOf() { return supported(); }
  }
  class RelativeTimeFormat {
    constructor(l, o) { this._num = (o && o.numeric) || "always"; this._style = (o && o.style) || "long"; }
    format(v, unit) {
      unit = String(unit).replace(/s$/, "");
      v = Number(v);
      if (this._num === "auto") {
        const special = { day: { "-1": "yesterday", "0": "today", "1": "tomorrow" }, year: { "-1": "last year", "0": "this year", "1": "next year" }, month: { "-1": "last month", "0": "this month", "1": "next month" }, week: { "-1": "last week", "0": "this week", "1": "next week" }, second: { "0": "now" } };
        if (special[unit] && special[unit][String(v)]) return special[unit][String(v)];
      }
      const n = Math.abs(v);
      const short = { second: "sec.", minute: "min.", hour: "hr.", day: "day", week: "wk.", month: "mo.", quarter: "qtr.", year: "yr." };
      const name = this._style === "long" ? unit + (n === 1 ? "" : "s") : short[unit] || unit;
      const num = new NumberFormat().format(n);
      return v < 0 || Object.is(v, -0) ? `${num} ${name} ago` : `in ${num} ${name}`;
    }
    formatToParts(v, u) { return [{ type: "literal", value: this.format(v, u) }]; }
    resolvedOptions() { return { locale: LOCALE, style: this._style, numeric: this._num, numberingSystem: "latn" }; }
    static supportedLocalesOf() { return supported(); }
  }
  class ListFormat {
    constructor(l, o) { this._t = (o && o.type) === "disjunction" ? "or" : "and"; }
    format(list) { const a = Array.from(list, String); if (a.length < 3) return a.join(` ${this._t} `); return a.slice(0, -1).join(", ") + `, ${this._t} ` + a[a.length - 1]; }
    formatToParts(list) { return [{ type: "literal", value: this.format(list) }]; }
    static supportedLocalesOf() { return supported(); }
  }
  class Segmenter {
    constructor(l, o) { this._g = (o && o.granularity) || "grapheme"; }
    segment(str) {
      str = String(str);
      const out = [];
      if (this._g === "grapheme") { let i = 0; for (const ch of str) { out.push({ segment: ch, index: i, input: str }); i += ch.length; } }
      else {
        const re = this._g === "word" ? /\w+|\s+|[^\w\s]+/gu : /[^.!?]+[.!?]*\s*/g;
        let m;
        while ((m = re.exec(str))) out.push({ segment: m[0], index: m.index, input: str, isWordLike: this._g === "word" ? /\w/.test(m[0]) : undefined });
      }
      out.containing = i => out.find(s => i >= s.index && i < s.index + s.segment.length);
      return out;
    }
    static supportedLocalesOf() { return supported(); }
  }
  class DisplayNames {
    constructor(l, o) { this._type = o && o.type; }
    of(code) { const n = { en: "English", "en-US": "American English", de: "German", fr: "French", es: "Spanish", ru: "Russian", ja: "Japanese", zh: "Chinese", US: "United States", GB: "United Kingdom" }; return n[code] || code; }
    static supportedLocalesOf() { return supported(); }
  }
  class Locale {
    constructor(tag) { const t = String(tag).replace(/_/g, "-"); const p = t.split("-"); this.baseName = t; this.language = p[0].toLowerCase(); this.region = p.find((x, i) => i > 0 && /^[A-Za-z]{2}$|^\d{3}$/.test(x)); this.script = p.find((x, i) => i > 0 && /^[A-Za-z]{4}$/.test(x)); }
    toString() { return this.baseName; }
    maximize() { return this; } minimize() { return this; }
  }

  const Intl = {
    NumberFormat, DateTimeFormat, PluralRules, Collator, RelativeTimeFormat, ListFormat, Segmenter, DisplayNames, Locale,
    getCanonicalLocales: canonLocales,
    supportedValuesOf: k => k === "timeZone" ? ["UTC"] : k === "currency" ? Object.keys(CURRENCY) : [],
  };
  // Calling without `new` works for the legacy constructors.
  for (const k of ["NumberFormat", "DateTimeFormat", "Collator"]) {
    const C = Intl[k];
    const F = function (l, o) { return new C(l, o); };
    F.prototype = C.prototype; F.supportedLocalesOf = C.supportedLocalesOf;
    Object.defineProperty(F, "name", { value: k });
    Intl[k] = F;
  }
  Object.defineProperty(globalThis, "Intl", { value: Intl, writable: true, configurable: true, enumerable: false });

  const nfCache = new Map();
  const def = (o, k, f) => Object.defineProperty(o, k, { value: f, writable: true, configurable: true, enumerable: false });
  def(Number.prototype, "toLocaleString", function (l, o) {
    const key = o ? JSON.stringify(o) : "";
    let nf = nfCache.get(key);
    if (!nf) { nf = new NumberFormat(l, o); if (nfCache.size < 64) nfCache.set(key, nf); }
    return nf.format(Number(this));
  });
  def(BigInt.prototype, "toLocaleString", function (l, o) { return new NumberFormat(l, o).format(this); });
  def(String.prototype, "localeCompare", function (that, l, o) { return new Collator(l, o).compare(this, that); });
  def(Date.prototype, "toLocaleString", function (l, o) { return new DateTimeFormat(l, Object.assign({ year: "numeric", month: "numeric", day: "numeric", hour: "numeric", minute: "2-digit", second: "2-digit" }, o)).format(this); });
  def(Date.prototype, "toLocaleDateString", function (l, o) { return new DateTimeFormat(l, o && Object.keys(o).length ? o : { year: "numeric", month: "numeric", day: "numeric" }).format(this); });
  def(Date.prototype, "toLocaleTimeString", function (l, o) { return new DateTimeFormat(l, o && Object.keys(o).length ? o : { hour: "numeric", minute: "2-digit", second: "2-digit" }).format(this); });
  def(Array.prototype, "toLocaleString", function () { return this.map(x => x == null ? "" : x.toLocaleString()).join(","); });
})();
