// SPDX-License-Identifier: AGPL-3.0-or-later
//! HPACK, the header compression of HTTP/2 (RFC 7541).

use std::collections::VecDeque;
use std::sync::OnceLock;

/// Appendix A.
const STATIC: [(&str, &str); 61] = [
    (":authority", ""), (":method", "GET"), (":method", "POST"), (":path", "/"), (":path", "/index.html"), (":scheme", "http"), (":scheme", "https"),
    (":status", "200"), (":status", "204"), (":status", "206"), (":status", "304"), (":status", "400"), (":status", "404"), (":status", "500"),
    ("accept-charset", ""), ("accept-encoding", "gzip, deflate"), ("accept-language", ""), ("accept-ranges", ""), ("accept", ""),
    ("access-control-allow-origin", ""), ("age", ""), ("allow", ""), ("authorization", ""), ("cache-control", ""), ("content-disposition", ""),
    ("content-encoding", ""), ("content-language", ""), ("content-length", ""), ("content-location", ""), ("content-range", ""), ("content-type", ""),
    ("cookie", ""), ("date", ""), ("etag", ""), ("expect", ""), ("expires", ""), ("from", ""), ("host", ""), ("if-match", ""), ("if-modified-since", ""),
    ("if-none-match", ""), ("if-range", ""), ("if-unmodified-since", ""), ("last-modified", ""), ("link", ""), ("location", ""), ("max-forwards", ""),
    ("proxy-authenticate", ""), ("proxy-authorization", ""), ("range", ""), ("referer", ""), ("refresh", ""), ("retry-after", ""), ("server", ""),
    ("set-cookie", ""), ("strict-transport-security", ""), ("transfer-encoding", ""), ("user-agent", ""), ("vary", ""), ("via", ""), ("www-authenticate", ""),
];

/// Appendix B: code and length in bits of every byte, then the end mark.
const CODES: [(u32, u8); 257] = [
    (0x1ff8, 13), (0x7fffd8, 23), (0xfffffe2, 28), (0xfffffe3, 28), (0xfffffe4, 28), (0xfffffe5, 28), (0xfffffe6, 28), (0xfffffe7, 28), (0xfffffe8, 28),
    (0xffffea, 24), (0x3ffffffc, 30), (0xfffffe9, 28), (0xfffffea, 28), (0x3ffffffd, 30), (0xfffffeb, 28), (0xfffffec, 28), (0xfffffed, 28), (0xfffffee, 28),
    (0xfffffef, 28), (0xffffff0, 28), (0xffffff1, 28), (0xffffff2, 28), (0x3ffffffe, 30), (0xffffff3, 28), (0xffffff4, 28), (0xffffff5, 28), (0xffffff6, 28),
    (0xffffff7, 28), (0xffffff8, 28), (0xffffff9, 28), (0xffffffa, 28), (0xffffffb, 28), (0x14, 6), (0x3f8, 10), (0x3f9, 10), (0xffa, 12), (0x1ff9, 13),
    (0x15, 6), (0xf8, 8), (0x7fa, 11), (0x3fa, 10), (0x3fb, 10), (0xf9, 8), (0x7fb, 11), (0xfa, 8), (0x16, 6), (0x17, 6), (0x18, 6), (0x0, 5), (0x1, 5),
    (0x2, 5), (0x19, 6), (0x1a, 6), (0x1b, 6), (0x1c, 6), (0x1d, 6), (0x1e, 6), (0x1f, 6), (0x5c, 7), (0xfb, 8), (0x7ffc, 15), (0x20, 6), (0xffb, 12),
    (0x3fc, 10), (0x1ffa, 13), (0x21, 6), (0x5d, 7), (0x5e, 7), (0x5f, 7), (0x60, 7), (0x61, 7), (0x62, 7), (0x63, 7), (0x64, 7), (0x65, 7), (0x66, 7),
    (0x67, 7), (0x68, 7), (0x69, 7), (0x6a, 7), (0x6b, 7), (0x6c, 7), (0x6d, 7), (0x6e, 7), (0x6f, 7), (0x70, 7), (0x71, 7), (0x72, 7), (0xfc, 8), (0x73, 7),
    (0xfd, 8), (0x1ffb, 13), (0x7fff0, 19), (0x1ffc, 13), (0x3ffc, 14), (0x22, 6), (0x7ffd, 15), (0x3, 5), (0x23, 6), (0x4, 5), (0x24, 6), (0x5, 5), (0x25, 6),
    (0x26, 6), (0x27, 6), (0x6, 5), (0x74, 7), (0x75, 7), (0x28, 6), (0x29, 6), (0x2a, 6), (0x7, 5), (0x2b, 6), (0x76, 7), (0x2c, 6), (0x8, 5), (0x9, 5),
    (0x2d, 6), (0x77, 7), (0x78, 7), (0x79, 7), (0x7a, 7), (0x7b, 7), (0x7ffe, 15), (0x7fc, 11), (0x3ffd, 14), (0x1ffd, 13), (0xffffffc, 28), (0xfffe6, 20),
    (0x3fffd2, 22), (0xfffe7, 20), (0xfffe8, 20), (0x3fffd3, 22), (0x3fffd4, 22), (0x3fffd5, 22), (0x7fffd9, 23), (0x3fffd6, 22), (0x7fffda, 23),
    (0x7fffdb, 23), (0x7fffdc, 23), (0x7fffdd, 23), (0x7fffde, 23), (0xffffeb, 24), (0x7fffdf, 23), (0xffffec, 24), (0xffffed, 24), (0x3fffd7, 22),
    (0x7fffe0, 23), (0xffffee, 24), (0x7fffe1, 23), (0x7fffe2, 23), (0x7fffe3, 23), (0x7fffe4, 23), (0x1fffdc, 21), (0x3fffd8, 22), (0x7fffe5, 23),
    (0x3fffd9, 22), (0x7fffe6, 23), (0x7fffe7, 23), (0xffffef, 24), (0x3fffda, 22), (0x1fffdd, 21), (0xfffe9, 20), (0x3fffdb, 22), (0x3fffdc, 22),
    (0x7fffe8, 23), (0x7fffe9, 23), (0x1fffde, 21), (0x7fffea, 23), (0x3fffdd, 22), (0x3fffde, 22), (0xfffff0, 24), (0x1fffdf, 21), (0x3fffdf, 22),
    (0x7fffeb, 23), (0x7fffec, 23), (0x1fffe0, 21), (0x1fffe1, 21), (0x3fffe0, 22), (0x1fffe2, 21), (0x7fffed, 23), (0x3fffe1, 22), (0x7fffee, 23),
    (0x7fffef, 23), (0xfffea, 20), (0x3fffe2, 22), (0x3fffe3, 22), (0x3fffe4, 22), (0x7ffff0, 23), (0x3fffe5, 22), (0x3fffe6, 22), (0x7ffff1, 23),
    (0x3ffffe0, 26), (0x3ffffe1, 26), (0xfffeb, 20), (0x7fff1, 19), (0x3fffe7, 22), (0x7ffff2, 23), (0x3fffe8, 22), (0x1ffffec, 25), (0x3ffffe2, 26),
    (0x3ffffe3, 26), (0x3ffffe4, 26), (0x7ffffde, 27), (0x7ffffdf, 27), (0x3ffffe5, 26), (0xfffff1, 24), (0x1ffffed, 25), (0x7fff2, 19), (0x1fffe3, 21),
    (0x3ffffe6, 26), (0x7ffffe0, 27), (0x7ffffe1, 27), (0x3ffffe7, 26), (0x7ffffe2, 27), (0xfffff2, 24), (0x1fffe4, 21), (0x1fffe5, 21), (0x3ffffe8, 26),
    (0x3ffffe9, 26), (0xffffffd, 28), (0x7ffffe3, 27), (0x7ffffe4, 27), (0x7ffffe5, 27), (0xfffec, 20), (0xfffff3, 24), (0xfffed, 20), (0x1fffe6, 21),
    (0x3fffe9, 22), (0x1fffe7, 21), (0x1fffe8, 21), (0x7ffff3, 23), (0x3fffea, 22), (0x3fffeb, 22), (0x1ffffee, 25), (0x1ffffef, 25), (0xfffff4, 24),
    (0xfffff5, 24), (0x3ffffea, 26), (0x7ffff4, 23), (0x3ffffeb, 26), (0x7ffffe6, 27), (0x3ffffec, 26), (0x3ffffed, 26), (0x7ffffe7, 27), (0x7ffffe8, 27),
    (0x7ffffe9, 27), (0x7ffffea, 27), (0x7ffffeb, 27), (0xffffffe, 28), (0x7ffffec, 27), (0x7ffffed, 27), (0x7ffffee, 27), (0x7ffffef, 27), (0x7fffff0, 27),
    (0x3ffffee, 26), (0x3fffffff, 30),
];

/// The size of the table of recent headers; ours and the most we use.
const TABLE: usize = 4096;
/// The most a set of headers may take unpacked.
const MAX_HEADERS: usize = 256 * 1024;

type Pair = (String, String);

#[derive(Default)]
struct Recent {
    list: VecDeque<Pair>,
    size: usize,
}

impl Recent {
    fn limit(&mut self, max: usize) {
        while self.size > max {
            let Some((k, v)) = self.list.pop_back() else { break };
            self.size -= k.len() + v.len() + 32;
        }
    }

    fn add(&mut self, p: Pair, max: usize) {
        let n = p.0.len() + p.1.len() + 32;
        self.limit(max.saturating_sub(n));
        if n <= max {
            self.size += n;
            self.list.push_front(p);
        }
    }
}

/// The code as a tree: two children per node, leaves are 0x8000 + byte.
fn tree() -> &'static [[u16; 2]] {
    static T: OnceLock<Vec<[u16; 2]>> = OnceLock::new();
    T.get_or_init(|| {
        let mut t = vec![[0u16; 2]];
        for (sym, &(code, len)) in CODES.iter().enumerate() {
            let mut at = 0;
            for i in (0..len).rev() {
                let bit = (code >> i & 1) as usize;
                if i == 0 {
                    t[at][bit] = 0x8000 | sym as u16;
                } else {
                    if t[at][bit] == 0 {
                        t.push([0; 2]);
                        t[at][bit] = t.len() as u16 - 1;
                    }
                    at = t[at][bit] as usize;
                }
            }
        }
        t
    })
}

fn unpack(b: &[u8]) -> Option<Vec<u8>> {
    let t = tree();
    let mut out = Vec::with_capacity(b.len() * 8 / 5);
    // Bits since the last byte, and whether all were ones.
    let (mut at, mut bits, mut ones) = (0usize, 0, true);
    for byte in b {
        for i in (0..8).rev() {
            let bit = (byte >> i & 1) as usize;
            bits += 1;
            ones &= bit == 1;
            let n = t[at][bit];
            if n & 0x8000 == 0 {
                at = n as usize;
                continue;
            }
            if n == 0x8000 | 256 {
                return None;
            }
            out.push(n as u8);
            (at, bits, ones) = (0, 0, true);
        }
    }
    (bits < 8 && ones).then_some(out)
}

fn number(b: &mut &[u8], prefix: u8) -> Option<usize> {
    let mask = (1u16 << prefix) as usize - 1;
    let mut n = take(b)? as usize & mask;
    if n < mask {
        return Some(n);
    }
    for shift in (0..=21).step_by(7) {
        let c = take(b)? as usize;
        n += (c & 0x7f) << shift;
        if c < 0x80 {
            return Some(n);
        }
    }
    None
}

fn take(b: &mut &[u8]) -> Option<u8> {
    let (c, rest) = b.split_first()?;
    *b = rest;
    Some(*c)
}

fn string(b: &mut &[u8]) -> Option<String> {
    let packed = b.first()? & 0x80 != 0;
    let n = number(b, 7)?;
    if n > b.len() {
        return None;
    }
    let (s, rest) = b.split_at(n);
    *b = rest;
    Some(if packed { String::from_utf8_lossy(&unpack(s)?).into_owned() } else { String::from_utf8_lossy(s).into_owned() })
}

pub(crate) struct Decoder {
    recent: Recent,
    max: usize,
}

impl Decoder {
    pub fn new() -> Decoder {
        Decoder { recent: Recent::default(), max: TABLE }
    }

    fn entry(&self, i: usize) -> Option<Pair> {
        match i {
            0 => None,
            1..=61 => Some((STATIC[i - 1].0.to_owned(), STATIC[i - 1].1.to_owned())),
            _ => self.recent.list.get(i - 62).cloned(),
        }
    }

    /// The headers in a block; None if it is broken, and then the
    /// connection is of no more use.
    pub fn decode(&mut self, mut b: &[u8]) -> Option<Vec<Pair>> {
        let mut out: Vec<Pair> = Vec::new();
        let mut size = 0;
        while let Some(&c) = b.first() {
            let p = if c & 0x80 != 0 {
                let i = number(&mut b, 7)?;
                self.entry(i)?
            } else if c & 0xe0 == 0x20 {
                let n = number(&mut b, 5)?;
                if n > TABLE || !out.is_empty() {
                    return None;
                }
                self.max = n;
                self.recent.limit(n);
                continue;
            } else {
                let keep = c & 0x40 != 0;
                let name = match number(&mut b, if keep { 6 } else { 4 })? {
                    0 => string(&mut b)?,
                    i => self.entry(i)?.0,
                };
                let p = (name, string(&mut b)?);
                if keep {
                    self.recent.add(p.clone(), self.max);
                }
                p
            };
            size += p.0.len() + p.1.len() + 32;
            if size > MAX_HEADERS {
                return None;
            }
            out.push(p);
        }
        Some(out)
    }
}

pub(crate) struct Encoder {
    recent: Recent,
    max: usize,
    /// The other side has to hear of the new size.
    resized: bool,
}

fn put_number(out: &mut Vec<u8>, first: u8, prefix: u8, mut n: usize) {
    let mask = (1usize << prefix) - 1;
    if n < mask {
        return out.push(first | n as u8);
    }
    out.push(first | mask as u8);
    n -= mask;
    while n >= 0x80 {
        out.push(n as u8 | 0x80);
        n >>= 7;
    }
    out.push(n as u8);
}

fn put_string(out: &mut Vec<u8>, s: &str) {
    let bits: usize = s.bytes().map(|b| CODES[b as usize].1 as usize).sum();
    let n = bits.div_ceil(8);
    if n >= s.len() {
        put_number(out, 0, 7, s.len());
        return out.extend_from_slice(s.as_bytes());
    }
    put_number(out, 0x80, 7, n);
    let (mut acc, mut have) = (0u64, 0);
    for b in s.bytes() {
        let (code, len) = CODES[b as usize];
        acc = acc << len | code as u64;
        have += len;
        while have >= 8 {
            have -= 8;
            out.push((acc >> have) as u8);
        }
    }
    if have > 0 {
        // The rest is ones.
        out.push((acc << (8 - have)) as u8 | (0xff >> have));
    }
}

impl Encoder {
    pub fn new() -> Encoder {
        Encoder { recent: Recent::default(), max: TABLE, resized: false }
    }

    /// The other side keeps no more than this.
    pub fn resize(&mut self, max: usize) {
        let max = max.min(TABLE);
        if max != self.max {
            self.max = max;
            self.recent.limit(max);
            self.resized = true;
        }
    }

    pub fn encode(&mut self, headers: &[(&str, &str)]) -> Vec<u8> {
        let mut out = Vec::new();
        if std::mem::take(&mut self.resized) {
            put_number(&mut out, 0x20, 5, self.max);
        }
        for &(k, v) in headers {
            let all = || STATIC.iter().copied().chain(self.recent.list.iter().map(|(k, v)| (k.as_str(), v.as_str())));
            if let Some(i) = all().position(|p| p == (k, v)) {
                put_number(&mut out, 0x80, 7, i + 1);
                continue;
            }
            // What is new every time only pushes the rest out.
            let keep = !matches!(k, ":path" | "content-length" | "referer" | "range" | "if-none-match" | "if-modified-since");
            let name = all().position(|p| p.0 == k).map_or(0, |i| i + 1);
            if keep { put_number(&mut out, 0x40, 6, name) } else { put_number(&mut out, 0, 4, name) }
            if name == 0 {
                put_string(&mut out, k);
            }
            put_string(&mut out, v);
            if keep {
                self.recent.add((k.to_owned(), v.to_owned()), self.max);
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bytes(s: &str) -> Vec<u8> {
        (0..s.len() / 2).map(|i| u8::from_str_radix(&s[2 * i..2 * i + 2], 16).unwrap()).collect()
    }

    fn pairs(l: &[(&str, &str)]) -> Vec<Pair> {
        l.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect()
    }

    /// Appendix C.4: requests with Huffman coding.
    #[test]
    fn rfc_requests() {
        let mut d = Decoder::new();
        let mut e = Encoder::new();
        let base = [(":method", "GET"), (":scheme", "http"), (":path", "/"), (":authority", "www.example.com")];
        let first = bytes("828684418cf1e3c2e5f23a6ba0ab90f4ff");
        assert_eq!(d.decode(&first).unwrap(), pairs(&base));
        assert_eq!(e.encode(&base), first);
        let mut second = base.to_vec();
        second.push(("cache-control", "no-cache"));
        let b = bytes("828684be5886a8eb10649cbf");
        assert_eq!(d.decode(&b).unwrap(), pairs(&second));
        assert_eq!(e.encode(&second), b);
        let third = [(":method", "GET"), (":scheme", "https"), (":path", "/index.html"), (":authority", "www.example.com"), ("custom-key", "custom-value")];
        let b = bytes("828785bf408825a849e95ba97d7f8925a849e95bb8e8b4bf");
        assert_eq!(d.decode(&b).unwrap(), pairs(&third));
        assert_eq!(e.encode(&third), b);
        assert_eq!((d.recent.size, e.recent.size), (164, 164));
    }

    #[test]
    fn round_trips_and_eviction() {
        let (mut d, mut e) = (Decoder::new(), Encoder::new());
        for i in 0..300 {
            if i == 100 {
                e.resize(200);
            }
            let v = format!("{i}~\"\u{e9}{}", "x".repeat(i % 97));
            let h = [(":method", "POST"), ("x-a", v.as_str()), ("cookie", "k=v; q=1"), (":path", v.as_str())];
            assert_eq!(d.decode(&e.encode(&h)).unwrap(), pairs(&h));
            assert!(e.recent.size <= if i < 100 { TABLE } else { 200 });
        }
    }

    #[test]
    fn broken_blocks() {
        let bad = |s: &str| assert!(Decoder::new().decode(&bytes(s)).is_none(), "{s}");
        // Index 0, unknown index, too long, cut off, endless number, too
        // large a table, a table size after a header.
        for s in ["80", "be", "4005", "0a", "ffffffffffff7f", "3fe21f", "8220"] {
            bad(s);
        }
        // Padding: a whole byte, zeros, the end mark.
        assert!(unpack(&[0x1f, 0xff]).is_none() && unpack(&[0x18]).is_none() && unpack(&[0xff; 4]).is_none());
        assert_eq!(unpack(&[0x1f]).unwrap(), b"a");
        // A few bytes that stand for a gigabyte.
        let mut e = Encoder::new();
        let big = "\u{1}".repeat(3900);
        let mut b = e.encode(&[("x", &big)]);
        b.extend([0xbe; 1000]);
        assert!(Decoder::new().decode(&b).is_none());
    }
}
