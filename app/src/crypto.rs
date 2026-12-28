// SPDX-License-Identifier: AGPL-3.0-or-later
//! The algorithms behind `crypto.subtle` (js/crypto.js) and subresource
//! integrity. Keys and data are raw bytes here; formats such as JWK are the
//! script's business.

use aes::cipher::generic_array::GenericArray;
use aes::cipher::{block_padding::Pkcs7, BlockDecryptMut, BlockEncrypt, BlockEncryptMut, KeyInit, KeyIvInit};
use aes_gcm::aead::{Aead, Payload};
use hmac::{Hmac, Mac};
use rquickjs::{Ctx, Function, Object, TypedArray};
use sha1::Sha1;
use sha2::{Digest, Sha256, Sha384, Sha512};

const SCRIPT: &str = include_str!("js/crypto.js");
/// PBKDF2 runs on the page's thread.
const MAX_ROUNDS: u32 = 20_000_000;

/// Runs `$body` with `$h` as the named hash.
macro_rules! with_hash {
    ($name:expr, $h:ident => $body:expr) => {
        match $name {
            "SHA-1" => { type $h = Sha1; $body }
            "SHA-256" => { type $h = Sha256; $body }
            "SHA-384" => { type $h = Sha384; $body }
            "SHA-512" => { type $h = Sha512; $body }
            _ => None,
        }
    };
}

pub fn digest(hash: &str, data: &[u8]) -> Option<Vec<u8>> {
    with_hash!(hash, H => Some(H::digest(data).to_vec()))
}

macro_rules! with_aes {
    ($key:expr, $a:ident => $body:expr) => {
        match $key.len() {
            16 => { type $a = aes::Aes128; $body }
            24 => { type $a = aes::Aes192; $body }
            32 => { type $a = aes::Aes256; $body }
            _ => None,
        }
    };
}

fn gcm(seal: bool, key: &[u8], iv: &[u8], aad: &[u8], data: &[u8]) -> Option<Vec<u8>> {
    use aes_gcm::aead::consts::{U12, U16};
    macro_rules! run {
        ($a:ident, $n:ident) => {{
            let c = aes_gcm::AesGcm::<$a, $n>::new_from_slice(key).ok()?;
            let (n, p) = (GenericArray::from_slice(iv), Payload { msg: data, aad });
            if seal { c.encrypt(n, p).ok() } else { c.decrypt(n, p).ok() }
        }};
    }
    with_aes!(key, A => match iv.len() {
        12 => run!(A, U12),
        16 => run!(A, U16),
        _ => None,
    })
}

fn cbc_mode(seal: bool, key: &[u8], iv: &[u8], data: &[u8]) -> Option<Vec<u8>> {
    with_aes!(key, A => if seal {
        Some(cbc::Encryptor::<A>::new_from_slices(key, iv).ok()?.encrypt_padded_vec_mut::<Pkcs7>(data))
    } else {
        cbc::Decryptor::<A>::new_from_slices(key, iv).ok()?.decrypt_padded_vec_mut::<Pkcs7>(data).ok()
    })
}

/// The last `bits` bits of the block count; the rest stays.
fn ctr_mode(key: &[u8], counter: &[u8], bits: u32, data: &[u8]) -> Option<Vec<u8>> {
    let start = u128::from_be_bytes(counter.try_into().ok()?);
    if !(1..=128).contains(&bits) {
        return None;
    }
    let mask = if bits == 128 { u128::MAX } else { (1u128 << bits) - 1 };
    if bits < 64 && data.len().div_ceil(16) as u128 > mask + 1 {
        return None;
    }
    with_aes!(key, A => {
        let c = A::new_from_slice(key).ok()?;
        let mut out = data.to_vec();
        for (i, block) in out.chunks_mut(16).enumerate() {
            let n = (start & !mask) | (start.wrapping_add(i as u128) & mask);
            let mut pad = GenericArray::from(n.to_be_bytes());
            c.encrypt_block(&mut pad);
            block.iter_mut().zip(pad).for_each(|(b, p)| *b ^= p);
        }
        Some(out)
    })
}

fn number(b: &[u8]) -> Option<u32> {
    Some(u32::from_be_bytes(b.try_into().ok()?))
}

/// Elliptic curves: `what` is what to do, see the match.
macro_rules! curve {
    ($c:ident, $what:expr, $hash:expr, $a:expr) => {{
        use $c::ecdsa::signature::hazmat::{PrehashSigner, PrehashVerifier};
        use $c::elliptic_curve::sec1::ToEncodedPoint;
        use $c::pkcs8::{DecodePrivateKey, DecodePublicKey, EncodePrivateKey, EncodePublicKey};
        let a: &[&[u8]] = $a;
        let secret = |b: &[u8]| $c::SecretKey::from_slice(b).ok();
        let public = |b: &[u8]| $c::PublicKey::from_sec1_bytes(b).ok();
        let raw = |p: &$c::PublicKey| p.to_encoded_point(false).as_bytes().to_vec();
        match ($what, a) {
            ("new", []) => Some($c::SecretKey::random(&mut aes_gcm::aead::OsRng).to_bytes().to_vec()),
            // The public key of a private one; a public key, checked and uncompressed.
            ("public", [k]) => Some(raw(&secret(k)?.public_key())),
            ("check", [k]) => Some(raw(&public(k)?)),
            ("to-pkcs8", [k]) => Some(secret(k)?.to_pkcs8_der().ok()?.as_bytes().to_vec()),
            ("from-pkcs8", [d]) => Some($c::SecretKey::from_pkcs8_der(d).ok()?.to_bytes().to_vec()),
            ("to-spki", [k]) => Some(public(k)?.to_public_key_der().ok()?.as_bytes().to_vec()),
            ("from-spki", [d]) => Some(raw(&$c::PublicKey::from_public_key_der(d).ok()?)),
            ("sign", [k, data]) => {
                let s: $c::ecdsa::Signature = $c::ecdsa::SigningKey::from_slice(k).ok()?.sign_prehash(&digest($hash, data)?).ok()?;
                Some(s.to_bytes().to_vec())
            }
            ("verify", [k, sig, data]) => {
                let key = $c::ecdsa::VerifyingKey::from_sec1_bytes(k).ok()?;
                let ok = $c::ecdsa::Signature::from_slice(sig).is_ok_and(|s| digest($hash, data).is_some_and(|d| key.verify_prehash(&d, &s).is_ok()));
                Some(vec![ok as u8])
            }
            ("ecdh", [k, p]) => Some($c::ecdh::diffie_hellman(secret(k)?.to_nonzero_scalar(), public(p)?.as_affine()).raw_secret_bytes().to_vec()),
            _ => None,
        }
    }};
}

/// Longest RSA key made or used, in bits: more would block the page.
const MAX_RSA: usize = 8192;

/// RSA. Private keys travel as PKCS#8, public ones as SubjectPublicKeyInfo.
fn rsa(what: &str, hash: &str, a: &[&[u8]]) -> Option<Vec<u8>> {
    use rsa::pkcs8::{DecodePrivateKey, DecodePublicKey, EncodePrivateKey, EncodePublicKey};
    use rsa::traits::{PrivateKeyParts, PublicKeyParts};
    use rsa::{BigUint, Oaep, Pkcs1v15Sign, Pss, RsaPrivateKey, RsaPublicKey};
    let rng = &mut aes_gcm::aead::OsRng;
    let fits = |n: &BigUint| n.bits() <= MAX_RSA;
    let private = |d: &[u8]| RsaPrivateKey::from_pkcs8_der(d).ok().filter(|k| fits(k.n()));
    let public = |d: &[u8]| RsaPublicKey::from_public_key_der(d).ok().filter(|k| fits(k.n()));
    let out_private = |k: RsaPrivateKey| Some(k.to_pkcs8_der().ok()?.as_bytes().to_vec());
    let out_public = |k: RsaPublicKey| Some(k.to_public_key_der().ok()?.as_bytes().to_vec());
    let int = |b: &[u8]| BigUint::from_bytes_be(b);
    match (what, a) {
        ("new", [bits, e]) => {
            let bits = number(bits)? as usize;
            if !(512..=MAX_RSA).contains(&bits) {
                return None;
            }
            out_private(RsaPrivateKey::new_with_exp(rng, bits, &int(e)).ok()?)
        }
        ("public", [k]) => out_public(private(k)?.to_public_key()),
        ("check-private", [k]) => out_private(private(k)?),
        ("check-public", [k]) => out_public(public(k)?),
        ("from-public", [n, e]) => out_public(RsaPublicKey::new_with_max_size(int(n), int(e), MAX_RSA).ok()?),
        ("from-private", [n, e, d, p, q]) => {
            let k = RsaPrivateKey::from_components(int(n), int(e), int(d), vec![int(p), int(q)]).ok()?;
            k.validate().ok()?;
            out_private(Some(k).filter(|k| fits(k.n()))?)
        }
        // n e, or n e d p q dp dq qi; each after its length.
        ("parts", [k]) => {
            let mut v = Vec::new();
            if let Some(k) = private(k) {
                let (p, q) = (k.primes().first()?.clone(), k.primes().get(1)?.clone());
                let one = BigUint::from(1u8);
                v.extend([k.n().clone(), k.e().clone(), k.d().clone(), p.clone(), q.clone(), k.d() % (&p - &one), k.d() % (&q - &one), k.crt_coefficient()?]);
            } else {
                let k = public(k)?;
                v.extend([k.n().clone(), k.e().clone()]);
            }
            let mut out = Vec::new();
            for n in v {
                let b = n.to_bytes_be();
                out.extend((b.len() as u32).to_be_bytes());
                out.extend(b);
            }
            Some(out)
        }
        ("sign", [k, data]) => with_hash!(hash, H => private(k)?.sign_with_rng(rng, Pkcs1v15Sign::new::<H>(), &H::digest(data)).ok()),
        ("verify", [k, sig, data]) => with_hash!(hash, H => Some(vec![public(k)?.verify(Pkcs1v15Sign::new::<H>(), &H::digest(data), sig).is_ok() as u8])),
        ("pss-sign", [k, salt, data]) => {
            let salt = number(salt)? as usize;
            with_hash!(hash, H => private(k)?.sign_with_rng(rng, Pss::new_with_salt::<H>(salt), &H::digest(data)).ok())
        }
        ("pss-verify", [k, salt, sig, data]) => {
            let salt = number(salt)? as usize;
            with_hash!(hash, H => Some(vec![public(k)?.verify(Pss::new_with_salt::<H>(salt), &H::digest(data), sig).is_ok() as u8]))
        }
        ("oaep-seal" | "oaep-open", [k, label, data]) => {
            // The library takes text for labels.
            let label = String::from_utf8(label.to_vec()).ok()?;
            with_hash!(hash, H => {
                let how = Oaep::new_with_label::<H, _>(label);
                if what == "oaep-seal" { public(k)?.encrypt(rng, how, data).ok() } else { private(k)?.decrypt_blinded(rng, how, data).ok() }
            })
        }
        _ => None,
    }
}

/// One operation ("name/parameter/…"). None: the data or key does not fit it.
pub fn run(op: &str, a: &[&[u8]]) -> Option<Vec<u8>> {
    let mut parts = op.split('/');
    let (name, x, y) = (parts.next()?, parts.next().unwrap_or(""), parts.next().unwrap_or(""));
    match (name, a) {
        ("digest", [data]) => digest(x, data),
        ("hmac", [key, data]) => with_hash!(x, H => {
            let mut m = <Hmac<H> as Mac>::new_from_slice(key).ok()?;
            m.update(data);
            Some(m.finalize().into_bytes().to_vec())
        }),
        ("hmac-verify", [key, sig, data]) => with_hash!(x, H => {
            let mut m = <Hmac<H> as Mac>::new_from_slice(key).ok()?;
            m.update(data);
            Some(vec![m.verify_slice(sig).is_ok() as u8])
        }),
        ("gcm", [key, iv, aad, data]) => gcm(x == "seal", key, iv, aad, data),
        ("cbc", [key, iv, data]) => cbc_mode(x == "seal", key, iv, data),
        ("ctr", [key, counter, bits, data]) => ctr_mode(key, counter, number(bits)?, data),
        ("pbkdf2", [password, salt, rounds, len]) => {
            let (rounds, mut out) = (number(rounds)?, vec![0u8; number(len)? as usize]);
            if rounds == 0 || rounds > MAX_ROUNDS || out.len() > 1 << 16 {
                return None;
            }
            with_hash!(x, H => { pbkdf2::pbkdf2_hmac::<H>(password, salt, rounds, &mut out); Some(out) })
        }
        ("hkdf", [ikm, salt, info, len]) => {
            let mut out = vec![0u8; (number(len)? as usize).min(1 << 16)];
            with_hash!(x, H => { hkdf::Hkdf::<H>::new(Some(salt), ikm).expand(info, &mut out).ok()?; Some(out) })
        }
        ("rsa", _) => rsa(x, y, a),
        ("P-256", _) => curve!(p256, x, y, a),
        ("P-384", _) => curve!(p384, x, y, a),
        _ => None,
    }
}

/// Subresource integrity: does `data` match one of the strongest hashes
/// listed? True when nothing usable is listed.
pub fn integrity(listed: &str, data: &[u8]) -> bool {
    use base64::Engine;
    let hashes: Vec<(&str, &str)> = listed
        .split_ascii_whitespace()
        .filter_map(|t| t.split('?').next()?.split_once('-'))
        .filter(|(a, _)| matches!(*a, "sha256" | "sha384" | "sha512"))
        .collect();
    let Some(best) = hashes.iter().map(|h| h.0).max() else { return true };
    let Some(have) = digest(&format!("SHA-{}", &best[3..]), data) else { return true };
    let have = base64::engine::general_purpose::STANDARD.encode(have);
    hashes.iter().any(|(a, h)| *a == best && h.replace('-', "+").replace('_', "/").trim_end_matches('=') == have.trim_end_matches('='))
}

/// The result of `cryptoLater` number `id`.
pub type Done = std::sync::Arc<dyn Fn(u32, Option<Vec<u8>>) + Send + Sync>;

pub fn install<'js>(ctx: &Ctx<'js>, h: &Object<'js>, done: Done) -> rquickjs::Result<()> {
    // Slow operations (making an RSA key) leave the page's thread alone.
    let next = std::cell::Cell::new(0u32);
    h.set(
        "cryptoLater",
        Function::new(ctx.clone(), move |op: String, args: Vec<TypedArray<'js, u8>>| -> u32 {
            next.set(next.get() + 1);
            let id = next.get();
            // SAFETY: copied before any script runs.
            let a: Vec<Vec<u8>> = args.iter().map(|b| unsafe { b.as_bytes() }.unwrap_or_default().to_vec()).collect();
            let done = done.clone();
            let _ = std::thread::Builder::new().name("raccoon-crypto".into()).spawn(move || {
                let a: Vec<&[u8]> = a.iter().map(|v| v.as_slice()).collect();
                done(id, run(&op, &a));
            });
            id
        })?,
    )?;
    h.set("cryptoScript", Function::new(ctx.clone(), || -> &'static str { SCRIPT })?)?;
    h.set(
        "crypto",
        Function::new(ctx.clone(), |ctx: Ctx<'js>, op: String, args: Vec<TypedArray<'js, u8>>| -> rquickjs::Result<Option<rquickjs::ArrayBuffer<'js>>> {
            // SAFETY: no JavaScript runs while the slices are in use.
            let a: Vec<&[u8]> = args.iter().map(|b| unsafe { b.as_bytes() }.unwrap_or_default()).collect();
            run(&op, &a).map(|r| rquickjs::ArrayBuffer::new(ctx, r)).transpose()
        })?,
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex(b: &[u8]) -> String {
        b.iter().map(|b| format!("{b:02x}")).collect()
    }
    fn un(s: &str) -> Vec<u8> {
        (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap()).collect()
    }

    #[test]
    fn published_vectors() {
        assert_eq!(hex(&digest("SHA-1", b"abc").unwrap()), "a9993e364706816aba3e25717850c26c9cd0d89d");
        // RFC 4231, case 2.
        assert_eq!(hex(&run("hmac/SHA-256", &[b"Jefe", b"what do ya want for nothing?"]).unwrap()), "5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843");
        // RFC 6070: one and two rounds.
        let n = |v: u32| v.to_be_bytes();
        assert_eq!(hex(&run("pbkdf2/SHA-1", &[b"password", b"salt", &n(1), &n(20)]).unwrap()), "0c60c80f961f0e71f3a9b524af6012062fe037a6");
        assert_eq!(hex(&run("pbkdf2/SHA-1", &[b"password", b"salt", &n(2), &n(20)]).unwrap()), "ea6c014dc72d6f8ccd1ed92ace1d41f0d8de8957");
        // RFC 5869, case 1.
        let okm = run("hkdf/SHA-256", &[&[0x0b; 22], &un("000102030405060708090a0b0c"), &un("f0f1f2f3f4f5f6f7f8f9"), &n(42)]).unwrap();
        assert_eq!(hex(&okm), "3cb25f25faacd57a90434f64d0362f2a2d2d0a90cf1a5a4c5db02d56ecc4c5bf34007208d5b887185865");
        // SP 800-38A: CTR-AES128 and CBC-AES128, first block.
        let (key, plain) = (un("2b7e151628aed2a6abf7158809cf4f3c"), un("6bc1bee22e409f96e93d7e117393172a"));
        assert_eq!(hex(&run("ctr", &[&key, &un("f0f1f2f3f4f5f6f7f8f9fafbfcfdfeff"), &n(128), &plain]).unwrap()), "874d6191b620e3261bef6864990db6ce");
        assert_eq!(&hex(&run("cbc/seal", &[&key, &un("000102030405060708090a0b0c0d0e0f"), &plain]).unwrap())[..32], "7649abac8119b246cee98e9b12e9197d");
        // The GCM specification, case 2.
        assert_eq!(hex(&run("gcm/seal", &[&[0; 16], &[0; 12], b"", &[0; 16]]).unwrap()), "0388dace60b6a392f328c2b971b2fe78ab6e47d42cec13bdf53a67b21257bddf");
        // RFC 6979, P-256 and SHA-256, "sample".
        let k = un("c9afa9d845ba75166b5c215767b1d6934e50c3db36e89b127b8a622b120f6721");
        let sig = run("P-256/sign/SHA-256", &[&k, b"sample"]).unwrap();
        assert!(hex(&sig).starts_with("efd48b2aacb6a8fd1140dd9cd45e81d69d2c877b56aaf991c34d0ea84eaf3716"));
        let p = run("P-256/public", &[&k]).unwrap();
        assert_eq!(run("P-256/verify/SHA-256", &[&p, &sig, b"sample"]), Some(vec![1]));
        assert_eq!(run("P-256/verify/SHA-256", &[&p, &sig, b"other"]), Some(vec![0]));
    }

    #[test]
    fn rsa_keys() {
        let r = |what: &str, a: &[&[u8]]| run(&format!("rsa/{what}"), a);
        let k = r("new", &[&1024u32.to_be_bytes(), &[1, 0, 1]]).unwrap();
        let p = r("public", &[&k]).unwrap();
        let s = r("sign/SHA-256", &[&k, b"text"]).unwrap();
        assert_eq!((s.len(), r("verify/SHA-256", &[&p, &s, b"text"]), r("verify/SHA-256", &[&p, &s, b"Text"])), (128, Some(vec![1]), Some(vec![0])));
        let c = r("oaep-seal/SHA-1", &[&p, b"label", b"secret"]).unwrap();
        assert_eq!(r("oaep-open/SHA-1", &[&k, b"label", &c]).unwrap(), b"secret");
        assert_eq!(r("oaep-open/SHA-1", &[&k, b"other", &c]), None);
        // Taken apart and put together again.
        let all = r("parts", &[&k]).unwrap();
        let (mut parts, mut b) = (Vec::new(), &all[..]);
        while !b.is_empty() {
            let (n, rest) = b.split_at(4);
            let (v, rest) = rest.split_at(u32::from_be_bytes(n.try_into().unwrap()) as usize);
            parts.push(v);
            b = rest;
        }
        assert_eq!(parts.len(), 8);
        assert_eq!(r("from-private", &parts[..5]).unwrap(), k);
        assert_eq!(r("from-public", &parts[..2]).unwrap(), p);
        assert_eq!(r("new", &[&100_000u32.to_be_bytes(), &[1, 0, 1]]), None);
    }

    #[test]
    fn round_trips_and_refusals() {
        for c in ["P-256", "P-384"] {
            let r = |what: &str, a: &[&[u8]]| run(&format!("{c}/{what}"), a);
            let (a, b) = (r("new", &[]).unwrap(), r("new", &[]).unwrap());
            let (pa, pb) = (r("public", &[&a]).unwrap(), r("public", &[&b]).unwrap());
            assert_eq!(r("ecdh", &[&a, &pb]).unwrap(), r("ecdh", &[&b, &pa]).unwrap());
            assert_eq!(r("from-pkcs8", &[&r("to-pkcs8", &[&a]).unwrap()]).unwrap(), a);
            assert_eq!(r("from-spki", &[&r("to-spki", &[&pa]).unwrap()]).unwrap(), pa);
            assert_eq!(r("check", &[&[4u8; 65]]), None);
        }
        let mut c = run("gcm/seal", &[&[1; 32], &[2; 12], b"aad", b"text"]).unwrap();
        assert_eq!(run("gcm/open", &[&[1; 32], &[2; 12], b"aad", &c]).unwrap(), b"text");
        c[0] ^= 1;
        assert_eq!(run("gcm/open", &[&[1; 32], &[2; 12], b"aad", &c]), None);
        assert_eq!(run("gcm/seal", &[&[1; 5], &[2; 12], b"", b""]), None);
    }

    #[test]
    fn integrity_lists() {
        let good = "sha384-H8BRh8j48O9oYatfu5AZzq6A9RINhZO5H16dQZngK7T62em8MUt1FLm52t+eX6xO";
        assert!(integrity(good, b"alert('Hello, world.');"));
        assert!(!integrity(good, b"alert('Hello, World.');"));
        // Only the strongest kind counts; what is unknown does not.
        assert!(!integrity(&format!("{good} sha512-AAAA"), b"alert('Hello, world.');"));
        assert!(integrity("md5-abc", b"x") && integrity("", b"x"));
    }
}
