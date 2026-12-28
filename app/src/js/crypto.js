// SPDX-License-Identifier: AGPL-3.0-or-later
// crypto.subtle, loaded when a page first uses it. Called with (H, P); the
// algorithms are in crypto.rs. Returns the methods of SubtleCrypto.
"use strict";
const { DOMException, KEYS, newKey, toBytes, atob, btoa } = P;
const err = (name, m) => new DOMException(m, name);
const unsupported = n => err("NotSupportedError", "Unsupported algorithm " + n);
const HASH_BITS = { "SHA-1": 160, "SHA-256": 256, "SHA-384": 384, "SHA-512": 512 };
const BLOCK_BITS = { "SHA-1": 512, "SHA-256": 512, "SHA-384": 1024, "SHA-512": 1024 };
const NAMES = {};
for (const n of ["AES-GCM", "AES-CBC", "AES-CTR", "HMAC", "PBKDF2", "HKDF", "ECDSA", "ECDH", "RSASSA-PKCS1-v1_5", "RSA-PSS", "RSA-OAEP", ...Object.keys(HASH_BITS)]) NAMES[n.toUpperCase()] = n;
const USES = ["encrypt", "decrypt", "sign", "verify", "deriveKey", "deriveBits", "wrapKey", "unwrapKey"];
const ALLOWED = {
  "AES-GCM": ["encrypt", "decrypt", "wrapKey", "unwrapKey"], "AES-CBC": ["encrypt", "decrypt", "wrapKey", "unwrapKey"], "AES-CTR": ["encrypt", "decrypt", "wrapKey", "unwrapKey"],
  HMAC: ["sign", "verify"], PBKDF2: ["deriveKey", "deriveBits"], HKDF: ["deriveKey", "deriveBits"],
};
const EC_USES = { ECDSA: { public: ["verify"], private: ["sign"] }, ECDH: { public: [], private: ["deriveKey", "deriveBits"] } };
const RSA_USES = { public: ["verify"], private: ["sign"] };
const PAIR_USES = { ...EC_USES, "RSASSA-PKCS1-v1_5": RSA_USES, "RSA-PSS": RSA_USES, "RSA-OAEP": { public: ["encrypt", "wrapKey"], private: ["decrypt", "unwrapKey"] } };
const isRsa = n => n.startsWith("RSA");
const CURVE_SIZE = { "P-256": 32, "P-384": 48 };

function algo(a) {
  const o = typeof a === "object" && a !== null ? a : { name: a };
  if (o.name === undefined) throw new TypeError("Missing required 'name' member of Algorithm");
  const name = NAMES[String(o.name).toUpperCase()];
  if (!name) throw unsupported(o.name);
  return { o, name };
}
function hashOf(o) {
  if (o.hash === undefined) throw new TypeError("Missing required 'hash' member");
  const { name } = algo(o.hash);
  if (!HASH_BITS[name]) throw unsupported(name);
  return name;
}
const bytes = (v, what) => {
  if (!(v instanceof ArrayBuffer) && !ArrayBuffer.isView(v)) throw new TypeError(what + " is not a buffer");
  return toBytes(v).slice();
};
const be32 = n => new Uint8Array([n >>> 24, n >>> 16, n >>> 8, n]);
function run(op, args, fail = "OperationError") {
  const r = H.crypto(op, args);
  if (!r) throw err(fail, "The operation failed for an operation-specific reason");
  return r;
}
const LATER = new Map();
H.hookCrypto = (id, r) => { const f = LATER.get(id); LATER.delete(id); if (f) f(r); };
const runLater = (op, args) => new Promise((yes, no) => LATER.set(H.cryptoLater(op, args), r => r ? yes(r) : no(err("OperationError", "The operation failed for an operation-specific reason"))));
const random = n => new Uint8Array(H.randomBytes(n));
const b64u = b => btoa(Array.from(b, c => String.fromCharCode(c)).join("")).replace(/\+/g, "-").replace(/\//g, "_").replace(/=+$/, "");
const unb64u = s => { try { return Uint8Array.from(atob(String(s).replace(/-/g, "+").replace(/_/g, "/")), c => c.charCodeAt(0)); } catch (e) { throw err("DataError", "Invalid base64url in the key"); } };

function usages(list, allowed) {
  const l = [...list].map(String);
  for (const u of l) if (!USES.includes(u)) throw new TypeError("'" + u + "' is not a valid value for enumeration KeyUsage");
  if (l.some(u => !allowed.includes(u))) throw err("SyntaxError", "Cannot create a key using the specified key usages.");
  return USES.filter(u => l.includes(u));
}
function need(uses, type) { if (!uses.length && type !== "public") throw err("SyntaxError", "Usages cannot be empty when creating a key."); return uses; }
function use(key, name, usage) {
  const k = KEYS.get(key);
  if (!k) throw new TypeError("Argument is not a CryptoKey");
  if (k.algorithm.name !== name || !k.usages.includes(usage)) throw err("InvalidAccessError", "The key does not support this operation");
  return k;
}

const cipher = (seal, a, usage) => (key, data) => {
  const { o, name } = algo(a), k = use(key, name, usage), mode = seal ? "seal" : "open";
  if (name === "AES-GCM") {
    const iv = bytes(o.iv, "iv"), tag = o.tagLength === undefined ? 128 : o.tagLength;
    if (tag !== 128 || (iv.length !== 12 && iv.length !== 16)) throw err("NotSupportedError", "Only 12 or 16 byte IVs and 128 bit tags are supported");
    return run("gcm/" + mode, [k.raw, iv, o.additionalData === undefined ? new Uint8Array() : bytes(o.additionalData, "additionalData"), data]);
  }
  if (name === "AES-CBC") return run("cbc/" + mode, [k.raw, bytes(o.iv, "iv"), data]);
  if (name === "RSA-OAEP") return run((seal ? "rsa/oaep-seal/" : "rsa/oaep-open/") + k.algorithm.hash.name, [k.raw, o.label === undefined ? new Uint8Array() : bytes(o.label, "label"), data]);
  if (name === "AES-CTR") return run("ctr", [k.raw, bytes(o.counter, "counter"), be32(o.length), data]);
  throw unsupported(name);
};

function bits(a, key, length, usage) {
  const { o, name } = algo(a), k = use(key, name, usage);
  if (name === "ECDH") {
    const p = KEYS.get(o.public);
    if (!p || p.type !== "public" || p.algorithm.name !== "ECDH" || p.algorithm.namedCurve !== k.algorithm.namedCurve) throw err("InvalidAccessError", "The public key does not fit the private key");
    const all = run(k.algorithm.namedCurve + "/ecdh", [k.raw, p.raw]);
    if (length === null || length === undefined) return all;
    if (length > all.byteLength * 8) throw err("OperationError", "Too many bits asked for");
    const out = all.slice(0, Math.ceil(length / 8));
    if (length % 8) new Uint8Array(out)[out.byteLength - 1] &= 0xff << (8 - length % 8);
    return out;
  }
  if (typeof length !== "number" || length % 8) throw err("OperationError", "The length must be a multiple of 8");
  const n = be32(length / 8);
  if (name === "PBKDF2") return run("pbkdf2/" + hashOf(o), [k.raw, bytes(o.salt, "salt"), be32(o.iterations), n]);
  if (name === "HKDF") return run("hkdf/" + hashOf(o), [k.raw, bytes(o.salt, "salt"), bytes(o.info, "info"), n]);
  throw unsupported(name);
}

const hmacLength = (o, hash) => { if (o.length === undefined) return BLOCK_BITS[hash]; if (!(o.length > 0) || o.length % 8) throw err("OperationError", "Unsupported key length"); return o.length; };
function secret(name, o, raw, extractable, uses, check = "DataError") {
  const u = need(usages(uses, ALLOWED[name]), "secret");
  let algorithm = { name };
  if (name.startsWith("AES")) {
    if (![16, 24, 32].includes(raw.length)) throw err(check, "AES keys have 128, 192 or 256 bits");
    algorithm = { name, length: raw.length * 8 };
  } else if (name === "HMAC") {
    if (!raw.length) throw err("DataError", "The key is empty");
    algorithm = { name, hash: { name: hashOf(o) }, length: raw.length * 8 };
  } else if (extractable) throw err("SyntaxError", "The key cannot be extractable");
  return newKey({ type: "secret", algorithm, extractable: !!extractable, usages: u, raw });
}
function ecKey(name, curve, type, raw, extractable, uses) {
  return newKey({ type, algorithm: { name, namedCurve: curve }, extractable: type === "public" || !!extractable, usages: need(usages(uses, EC_USES[name][type]), type), raw });
}
// n e, or n e d p q dp dq qi
function rsaParts(raw) {
  const b = new Uint8Array(run("rsa/parts", [raw])), v = new DataView(b.buffer), out = [];
  for (let i = 0; i < b.length;) { const n = v.getUint32(i); out.push(b.slice(i + 4, i + 4 + n)); i += 4 + n; }
  return out;
}
function rsaKey(name, hash, type, raw, extractable, uses) {
  const [n, e] = rsaParts(raw);
  const algorithm = { name, modulusLength: n.length * 8 - Math.clz32(n[0]) + 24, publicExponent: e, hash: { name: hash } };
  return newKey({ type, algorithm, extractable: type === "public" || !!extractable, usages: need(usages(uses, PAIR_USES[name][type]), type), raw });
}
const saltOf = o => { if (typeof o.saltLength !== "number") throw new TypeError("Missing required 'saltLength' member"); return be32(o.saltLength); };
function curveOf(o) { if (!CURVE_SIZE[o.namedCurve]) throw unsupported(o.namedCurve); return o.namedCurve; }

const jwkAlg = (name, hash) => { const n = hash.replace("SHA-", ""); return name === "RSA-PSS" ? "PS" + n : name === "RSA-OAEP" ? "RSA-OAEP" + (n === "1" ? "" : "-" + n) : "RS" + n; };

const M = {
  digest(a, data) {
    data = bytes(data, "data");
    const { name } = algo(a);
    if (!HASH_BITS[name]) throw unsupported(name);
    return run("digest/" + name, [data]);
  },
  encrypt(a, key, data) { return cipher(true, a, "encrypt")(key, bytes(data, "data")); },
  decrypt(a, key, data) { return cipher(false, a, "decrypt")(key, bytes(data, "data")); },
  sign(a, key, data) {
    data = bytes(data, "data");
    const { o, name } = algo(a), k = use(key, name, "sign");
    if (name === "HMAC") return run("hmac/" + k.algorithm.hash.name, [k.raw, data]);
    if (name === "RSASSA-PKCS1-v1_5") return run("rsa/sign/" + k.algorithm.hash.name, [k.raw, data]);
    if (name === "RSA-PSS") return run("rsa/pss-sign/" + k.algorithm.hash.name, [k.raw, saltOf(o), data]);
    if (name === "ECDSA") return run(k.algorithm.namedCurve + "/sign/" + hashOf(o), [k.raw, data]);
    throw unsupported(name);
  },
  verify(a, key, sig, data) {
    sig = bytes(sig, "signature"); data = bytes(data, "data");
    const { o, name } = algo(a), k = use(key, name, "verify");
    if (name === "HMAC") return new Uint8Array(run("hmac-verify/" + k.algorithm.hash.name, [k.raw, sig, data]))[0] === 1;
    if (name === "RSASSA-PKCS1-v1_5") return new Uint8Array(run("rsa/verify/" + k.algorithm.hash.name, [k.raw, sig, data]))[0] === 1;
    if (name === "RSA-PSS") return new Uint8Array(run("rsa/pss-verify/" + k.algorithm.hash.name, [k.raw, saltOf(o), sig, data]))[0] === 1;
    if (name === "ECDSA") return new Uint8Array(run(k.algorithm.namedCurve + "/verify/" + hashOf(o), [k.raw, sig, data]))[0] === 1;
    throw unsupported(name);
  },
  generateKey(a, extractable, uses) {
    const { o, name } = algo(a);
    if (name === "ECDSA" || name === "ECDH") {
      const c = curveOf(o), all = EC_USES[name], u = usages(uses, [...all.public, ...all.private]);
      const raw = new Uint8Array(run(c + "/new", []));
      return {
        publicKey: ecKey(name, c, "public", new Uint8Array(run(c + "/public", [raw])), true, u.filter(x => all.public.includes(x))),
        privateKey: ecKey(name, c, "private", raw, extractable, u.filter(x => all.private.includes(x))),
      };
    }
    if (isRsa(name)) {
      const hash = hashOf(o), all = PAIR_USES[name], u = usages(uses, [...all.public, ...all.private]), mine = u.filter(x => all.private.includes(x));
      if (o.modulusLength === undefined || !(o.publicExponent instanceof Uint8Array)) throw new TypeError("modulusLength and publicExponent are required");
      need(mine, "private");
      return runLater("rsa/new", [be32(o.modulusLength), o.publicExponent.slice()]).then(r => {
        const raw = new Uint8Array(r);
        return {
          publicKey: rsaKey(name, hash, "public", new Uint8Array(run("rsa/public", [raw])), true, u.filter(x => all.public.includes(x))),
          privateKey: rsaKey(name, hash, "private", raw, extractable, mine),
        };
      });
    }
    if (name.startsWith("AES")) {
      if (![128, 192, 256].includes(o.length)) throw err("OperationError", "AES keys have 128, 192 or 256 bits");
      return secret(name, o, random(o.length / 8), extractable, uses);
    }
    if (name === "HMAC") return secret(name, o, random(hmacLength(o, hashOf(o)) / 8), extractable, uses);
    throw unsupported(name);
  },
  deriveBits(a, key, length) { return bits(a, key, length, "deriveBits"); },
  deriveKey(a, key, to, extractable, uses) {
    const { o, name } = algo(to);
    let length = null;
    if (name.startsWith("AES")) length = o.length;
    else if (name === "HMAC") length = hmacLength(o, hashOf(o));
    else if (name !== "HKDF" && name !== "PBKDF2") throw unsupported(name);
    return secret(name, o, new Uint8Array(bits(a, key, length, "deriveKey")), extractable, uses, "OperationError");
  },
  importKey(format, data, a, extractable, uses) {
    const { o, name } = algo(a);
    if (format === "jwk") {
      if (typeof data !== "object" || data === null || ArrayBuffer.isView(data) || data instanceof ArrayBuffer) throw new TypeError("The key is not a JsonWebKey");
      if (data.ext === false && extractable) throw err("DataError", "The key is not extractable");
      if (data.key_ops && [...uses].some(u => !data.key_ops.includes(u))) throw err("DataError", "The key is not meant for these usages");
    } else data = bytes(data, "keyData");
    if (name === "ECDSA" || name === "ECDH") {
      const c = curveOf(o), n = CURVE_SIZE[c];
      if (format === "raw") return ecKey(name, c, "public", new Uint8Array(run(c + "/check", [data], "DataError")), extractable, uses);
      if (format === "spki") return ecKey(name, c, "public", new Uint8Array(run(c + "/from-spki", [data], "DataError")), extractable, uses);
      if (format === "pkcs8") return ecKey(name, c, "private", new Uint8Array(run(c + "/from-pkcs8", [data], "DataError")), extractable, uses);
      if (format !== "jwk") throw unsupported(format);
      if (data.kty !== "EC" || data.crv !== c) throw err("DataError", "The key is of another kind");
      const x = unb64u(data.x), y = unb64u(data.y);
      if (x.length !== n || y.length !== n) throw err("DataError", "The key is damaged");
      const pub = new Uint8Array(run(c + "/check", [new Uint8Array([4, ...x, ...y])], "DataError"));
      if (data.d === undefined) return ecKey(name, c, "public", pub, extractable, uses);
      const d = unb64u(data.d), own = new Uint8Array(run(c + "/public", [d], "DataError"));
      if (own.some((b, i) => b !== pub[i])) throw err("DataError", "The private key does not fit the public one");
      return ecKey(name, c, "private", d, extractable, uses);
    }
    if (isRsa(name)) {
      const hash = hashOf(o), take = (op, args) => new Uint8Array(run("rsa/" + op, args, "DataError"));
      if (format === "spki") return rsaKey(name, hash, "public", take("check-public", [data]), extractable, uses);
      if (format === "pkcs8") return rsaKey(name, hash, "private", take("check-private", [data]), extractable, uses);
      if (format !== "jwk") throw unsupported(format);
      if (data.kty !== "RSA" || (data.alg !== undefined && data.alg !== jwkAlg(name, hash))) throw err("DataError", "The key is of another kind");
      if (data.d === undefined) return rsaKey(name, hash, "public", take("from-public", [unb64u(data.n), unb64u(data.e)]), extractable, uses);
      if (data.p === undefined || data.q === undefined || data.oth !== undefined) throw err("DataError", "Private keys need their two primes");
      return rsaKey(name, hash, "private", take("from-private", ["n", "e", "d", "p", "q"].map(k => unb64u(data[k]))), extractable, uses);
    }
    if (HASH_BITS[name]) throw unsupported(name);
    if (format === "jwk") { if (data.kty !== "oct") throw err("DataError", "The key is of another kind"); data = unb64u(data.k); }
    else if (format !== "raw") throw unsupported(format);
    return secret(name, o, data, extractable, uses);
  },
  exportKey(format, key) {
    const k = KEYS.get(key);
    if (!k) throw new TypeError("Argument is not a CryptoKey");
    if (!k.extractable) throw err("InvalidAccessError", "The key is not extractable");
    const c = k.algorithm.namedCurve, rsa = isRsa(k.algorithm.name), wrong = () => err("InvalidAccessError", "The key cannot be exported like this");
    if (format === "jwk") {
      const j = { key_ops: [...k.usages], ext: k.extractable };
      if (c) {
        const p = k.type === "public" ? k.raw : new Uint8Array(run(c + "/public", [k.raw])), n = CURVE_SIZE[c];
        Object.assign(j, { kty: "EC", crv: c, x: b64u(p.slice(1, 1 + n)), y: b64u(p.slice(1 + n)) });
        if (k.type === "private") j.d = b64u(k.raw);
      } else if (rsa) {
        const names = ["n", "e", "d", "p", "q", "dp", "dq", "qi"];
        Object.assign(j, { kty: "RSA", alg: jwkAlg(k.algorithm.name, k.algorithm.hash.name) });
        rsaParts(k.raw).forEach((v, i) => { j[names[i]] = b64u(v); });
      } else {
        const a = k.algorithm;
        Object.assign(j, { kty: "oct", k: b64u(k.raw), alg: a.name === "HMAC" ? "HS" + a.hash.name.replace("SHA-", "") : "A" + a.length + a.name.slice(4) });
      }
      return j;
    }
    if (format === "raw") { if (k.type === "private" || rsa) throw wrong(); return k.raw.slice().buffer; }
    if (rsa && (format === "spki" ? k.type === "public" : format === "pkcs8" && k.type === "private")) return k.raw.slice().buffer;
    if (format === "spki" && k.type === "public" && !rsa) return run(c + "/to-spki", [k.raw]);
    if (format === "pkcs8" && k.type === "private" && !rsa) return run(c + "/to-pkcs8", [k.raw]);
    if (format !== "spki" && format !== "pkcs8") throw new TypeError("'" + format + "' is not a valid value for enumeration KeyFormat");
    throw c || rsa ? wrong() : unsupported(format);
  },
  wrapKey(format, key, wrapping, a) {
    const out = M.exportKey(format, key), plain = format === "jwk" ? Uint8Array.from(unescape(encodeURIComponent(JSON.stringify(out))), c => c.charCodeAt(0)) : new Uint8Array(out);
    return cipher(true, a, "wrapKey")(wrapping, plain);
  },
  unwrapKey(format, data, wrapping, a, to, extractable, uses) {
    const plain = new Uint8Array(cipher(false, a, "unwrapKey")(wrapping, bytes(data, "wrappedKey")));
    let key = plain;
    if (format === "jwk") { try { key = JSON.parse(decodeURIComponent(escape(String.fromCharCode(...plain)))); } catch (e) { throw err("DataError", "The key is damaged"); } }
    return M.importKey(format, key, to, extractable, uses);
  },
};
return M;
