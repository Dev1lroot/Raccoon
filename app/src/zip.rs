// SPDX-License-Identifier: AGPL-3.0-or-later
//! What CompressionStream and DecompressionStream do.

use std::cell::RefCell;
use std::collections::HashMap;
use std::io::Write;
use std::rc::Rc;

use flate2::write::{DeflateDecoder, DeflateEncoder, GzDecoder, GzEncoder, ZlibDecoder, ZlibEncoder};
use flate2::Compression;
use rquickjs::{Ctx, Function, Object, TypedArray};

trait Codec {
    /// Take some data, or the end of it, and give what is ready.
    fn push(&mut self, data: &[u8], end: bool) -> std::io::Result<Vec<u8>>;
}

macro_rules! codecs {
    ($($t:ident)*) => {
        $(impl Codec for $t<Vec<u8>> {
            fn push(&mut self, data: &[u8], end: bool) -> std::io::Result<Vec<u8>> {
                self.write_all(data)?;
                if end {
                    self.try_finish()?;
                }
                Ok(std::mem::take(self.get_mut()))
            }
        })*
    };
}
codecs!(DeflateDecoder DeflateEncoder GzDecoder GzEncoder ZlibDecoder ZlibEncoder);

fn codec(format: &str, pack: bool) -> Box<dyn Codec> {
    let level = Compression::default();
    match (format, pack) {
        ("gzip", true) => Box::new(GzEncoder::new(Vec::new(), level)),
        ("gzip", false) => Box::new(GzDecoder::new(Vec::new())),
        ("deflate", true) => Box::new(ZlibEncoder::new(Vec::new(), level)),
        ("deflate", false) => Box::new(ZlibDecoder::new(Vec::new())),
        (_, true) => Box::new(DeflateEncoder::new(Vec::new(), level)),
        (_, false) => Box::new(DeflateDecoder::new(Vec::new())),
    }
}

pub fn install<'js>(ctx: &Ctx<'js>, h: &Object<'js>) -> rquickjs::Result<()> {
    let open: Rc<RefCell<HashMap<u32, Box<dyn Codec>>>> = Rc::default();
    let (o, mut next) = (open.clone(), 0u32);
    let new = move |format: String, pack: bool| -> u32 {
        next = next.wrapping_add(1);
        o.borrow_mut().insert(next, codec(&format, pack));
        next
    };
    h.set("zipNew", Function::new(ctx.clone(), rquickjs::function::MutFn::new(new))?)?;
    // Null if the data is not valid.
    let push = move |ctx: Ctx<'js>, id: u32, data: TypedArray<'js, u8>, end: bool| -> rquickjs::Result<Option<TypedArray<'js, u8>>> {
        let mut o = open.borrow_mut();
        // SAFETY: no JavaScript runs while this has the slice.
        let r = o.get_mut(&id).and_then(|c| c.push(unsafe { data.as_bytes() }.unwrap_or_default(), end).ok());
        if end || r.is_none() {
            o.remove(&id);
        }
        drop(o);
        r.map(|v| TypedArray::new(ctx, v)).transpose()
    };
    h.set("zipPush", Function::new(ctx.clone(), push)?)
}

#[cfg(test)]
mod tests {
    use super::codec;

    #[test]
    fn there_and_back() {
        let text = b"raccoon ".repeat(9000);
        for f in ["gzip", "deflate", "deflate-raw"] {
            let mut c = codec(f, true);
            let mut z = c.push(&text, false).unwrap();
            z.extend(c.push(&[], true).unwrap());
            assert!(z.len() < 2000);
            let mut d = codec(f, false);
            let mut out = Vec::new();
            for part in z.chunks(100) {
                out.extend(d.push(part, false).unwrap());
            }
            out.extend(d.push(&[], true).unwrap());
            assert_eq!(out, text);
        }
        assert!(codec("gzip", false).push(&[7; 40], true).is_err());
    }
}
