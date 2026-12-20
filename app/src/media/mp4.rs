// SPDX-License-Identifier: AGPL-3.0-or-later
//! ISO BMFF (MP4) demuxer: progressive files (moov before or after mdat)
//! and fragmented MP4 (MSE init + media segments).
//!
//! Data is pushed in arbitrary pieces. Samples are emitted as soon as their
//! bytes have arrived, so a large `mdat` is never held whole. A file whose
//! `moov` comes after `mdat` asks the caller to jump past the `mdat`
//! (`Event::Jump`) and back once the sample tables are known.

use std::collections::HashMap;

use super::webm::{Event, Frame, Kind, TrackInfo};

/// Largest box (other than `mdat`) read whole.
const MAX_BOX: u64 = 64 << 20;

#[derive(Debug, Clone, Copy)]
struct Sample {
    off: u64,
    size: u32,
    track: u32,
    /// Microseconds.
    dts: i64,
    pts: i64,
    dur: i64,
    key: bool,
}

#[derive(Debug, Clone, Default)]
struct Trak {
    id: u32,
    kind: Option<Kind>,
    timescale: u32,
    /// Edit list media_time (timescale units) subtracted from timestamps.
    shift: i64,
    info: Option<TrackInfo>,
    // Sample tables (progressive files).
    stts: Vec<(u32, u32)>,
    ctts: Vec<(u32, i32)>,
    stss: Option<Vec<u32>>,
    stsc: Vec<(u32, u32)>,
    sizes: Vec<u32>,
    chunks: Vec<u64>,
    /// Next decode time for fragments without `tfdt`.
    next_dts: i64,
}

#[derive(Debug, Clone, Copy, Default)]
struct Trex {
    duration: u32,
    size: u32,
    flags: u32,
}

#[derive(Default)]
pub struct Demuxer {
    buf: Vec<u8>,
    /// File offset of `buf[0]`.
    pos: u64,
    /// Bytes of an uninteresting box still to drop.
    skip: u64,
    /// Inside an `mdat` that ends here (u64::MAX: to the end of the file).
    mdat_end: Option<u64>,
    /// `mdat` boxes seen: (data start, end), to resume after a jump.
    mdats: Vec<(u64, u64)>,
    traks: Vec<Trak>,
    trex: HashMap<u32, Trex>,
    /// Samples by file offset, and the next one to emit.
    table: Vec<Sample>,
    next: usize,
    moov: bool,
    /// A progressive file's `mdat` came before `moov`: where to return.
    return_to: Option<u64>,
    duration: Option<f64>,
    infos: Vec<TrackInfo>,
    pub consumed: u64,
}

fn be16(b: &[u8], o: usize) -> u32 {
    b.get(o..o + 2).map_or(0, |x| u16::from_be_bytes([x[0], x[1]]) as u32)
}
fn be32(b: &[u8], o: usize) -> u32 {
    b.get(o..o + 4).map_or(0, |x| u32::from_be_bytes([x[0], x[1], x[2], x[3]]))
}
fn be64(b: &[u8], o: usize) -> u64 {
    b.get(o..o + 8).map_or(0, |x| u64::from_be_bytes(x.try_into().unwrap()))
}

/// Child boxes of a box body: (type, body).
fn boxes(mut b: &[u8]) -> impl Iterator<Item = ([u8; 4], &[u8])> {
    std::iter::from_fn(move || {
        if b.len() < 8 {
            return None;
        }
        let mut size = be32(b, 0) as u64;
        let ty: [u8; 4] = b[4..8].try_into().unwrap();
        let mut hdr = 8;
        if size == 1 {
            size = be64(b, 8);
            hdr = 16;
        } else if size == 0 {
            size = b.len() as u64;
        }
        if size < hdr as u64 || size > b.len() as u64 {
            return None;
        }
        let body = &b[hdr..size as usize];
        b = &b[size as usize..];
        Some((ty, body))
    })
}

fn child<'a>(b: &'a [u8], ty: &[u8; 4]) -> Option<&'a [u8]> {
    boxes(b).find(|(t, _)| t == ty).map(|(_, body)| body)
}

/// MPEG-4 descriptor: (tag, body, rest).
fn descriptor(b: &[u8]) -> Option<(u8, &[u8], &[u8])> {
    let tag = *b.first()?;
    let mut len = 0usize;
    let mut i = 1;
    loop {
        let c = *b.get(i)?;
        len = (len << 7) | (c & 0x7f) as usize;
        i += 1;
        if c & 0x80 == 0 || i > 4 {
            break;
        }
    }
    let body = b.get(i..i + len)?;
    Some((tag, body, &b[i + len..]))
}

/// AudioSpecificConfig: (object type, sample rate, channels).
fn parse_asc(b: &[u8]) -> (u32, u32, u32) {
    let mut bits = 0u64;
    for (i, &x) in b.iter().take(8).enumerate() {
        bits |= (x as u64) << (56 - 8 * i);
    }
    let mut at = 0;
    let mut take = |n: u32| {
        let v = ((bits << at) >> (64 - n)) as u32;
        at += n;
        v
    };
    let mut aot = take(5);
    if aot == 31 {
        aot = 32 + take(6);
    }
    const RATES: [u32; 13] = [96000, 88200, 64000, 48000, 44100, 32000, 24000, 22050, 16000, 12000, 11025, 8000, 7350];
    let fi = take(4);
    let rate = if fi == 15 { take(24) } else { RATES.get(fi as usize).copied().unwrap_or(0) };
    let ch = take(4);
    let channels = match ch {
        7 => 8,
        c => c,
    };
    (aot, rate, channels)
}

impl Demuxer {
    pub fn new() -> Demuxer {
        Demuxer::default()
    }

    pub fn tracks(&self) -> &[TrackInfo] {
        &self.infos
    }

    pub fn pending(&self) -> usize {
        self.buf.len()
    }

    /// Forget a partly parsed segment (MSE `abort()`).
    pub fn reset_parser(&mut self) {
        self.buf.clear();
        self.skip = 0;
        self.mdat_end = None;
        if !self.seekable() {
            // Fragments: samples of the dropped segment are gone.
            self.table.clear();
            self.next = 0;
        }
    }

    /// Whether the file has sample tables (random access by time).
    pub fn seekable(&self) -> bool {
        self.moov && !self.table.is_empty() && self.traks.iter().any(|t| !t.sizes.is_empty())
    }

    /// File offset to download from to play from `t_us`, and prepare to
    /// receive data from there.
    pub fn seek(&mut self, t_us: i64) -> Option<u64> {
        if !self.seekable() {
            return None;
        }
        let video = self.traks.iter().find(|t| t.kind == Some(Kind::Video)).map(|t| t.id);
        let mut off = u64::MAX;
        // Latest keyframe at or before t on the video track, else the
        // sample at t on any track.
        for (i, s) in self.table.iter().enumerate() {
            let _ = i;
            let wanted = match video {
                Some(v) => s.track == v && s.key && s.pts <= t_us,
                None => s.dts <= t_us,
            };
            if wanted {
                off = match video {
                    Some(_) => s.off,
                    None => s.off,
                };
            }
        }
        if off == u64::MAX {
            off = self.table.first()?.off;
        }
        // Audio samples interleaved before that keyframe for the same time.
        if let Some(v) = video {
            let key_pts = self.table.iter().find(|s| s.off == off).map(|s| s.pts).unwrap_or(0);
            if let Some(a) = self.table.iter().filter(|s| s.track != v && s.dts + s.dur > key_pts).map(|s| s.off).min() {
                off = off.min(a);
            }
        }
        self.jumped(off);
        Some(off)
    }

    /// The caller now delivers data starting at file offset `off`.
    pub fn jumped(&mut self, off: u64) {
        self.buf.clear();
        self.skip = 0;
        self.pos = off;
        self.mdat_end = self.mdats.iter().find(|(s, e)| off >= *s && off < *e).map(|r| r.1);
        self.next = self.table.partition_point(|s| s.off < off);
    }

    pub fn push(&mut self, data: &[u8], out: &mut Vec<Event>) -> Result<(), String> {
        self.buf.extend_from_slice(data);
        let r = self.parse(out);
        // Drop what was consumed.
        r
    }

    fn consume(&mut self, n: usize) {
        let n = n.min(self.buf.len());
        self.buf.drain(..n);
        self.pos += n as u64;
        self.consumed += n as u64;
    }

    fn parse(&mut self, out: &mut Vec<Event>) -> Result<(), String> {
        loop {
            if self.skip > 0 {
                let n = (self.skip as usize).min(self.buf.len());
                self.consume(n);
                self.skip -= n as u64;
                if self.skip > 0 {
                    return Ok(());
                }
            }
            if let Some(end) = self.mdat_end {
                if !self.emit_samples(end, out) {
                    return Ok(()); // need more data
                }
                continue;
            }
            if self.buf.len() < 8 {
                return Ok(());
            }
            let mut size = be32(&self.buf, 0) as u64;
            let ty: [u8; 4] = self.buf[4..8].try_into().unwrap();
            let mut hdr = 8u64;
            if size == 1 {
                if self.buf.len() < 16 {
                    return Ok(());
                }
                size = be64(&self.buf, 8);
                hdr = 16;
            }
            let start = self.pos;
            if &ty == b"mdat" {
                let end = if size == 0 { u64::MAX } else { start + size };
                if size != 0 && size < hdr {
                    return Err("mp4: bad mdat".into());
                }
                self.consume(hdr as usize);
                self.mdats.push((start + hdr, end));
                if !self.moov && self.table.is_empty() {
                    // Progressive file with moov at the end: fetch it first.
                    if end == u64::MAX {
                        return Err("mp4: moov after an unbounded mdat".into());
                    }
                    self.return_to = Some(start + hdr);
                    out.push(Event::Jump(end));
                    self.jumped(end);
                    return Ok(());
                }
                self.mdat_end = Some(end);
                continue;
            }
            if size == 0 {
                size = (self.buf.len() as u64).max(hdr); // to the end: what we have
            }
            if size < hdr {
                return Err("mp4: bad box size".into());
            }
            let interesting = matches!(&ty, b"moov" | b"moof");
            if !interesting {
                self.consume((hdr as usize).min(self.buf.len()));
                self.skip = size - hdr;
                continue;
            }
            if size > MAX_BOX {
                return Err(format!("mp4: {} box too large", String::from_utf8_lossy(&ty)));
            }
            if (self.buf.len() as u64) < size {
                return Ok(());
            }
            let body = self.buf[hdr as usize..size as usize].to_vec();
            match &ty {
                b"moov" => self.parse_moov(&body, out),
                b"moof" => self.parse_moof(&body, start),
                _ => {}
            }
            self.consume(size as usize);
            if &ty == b"moov" {
                if let Some(back) = self.return_to.take() {
                    out.push(Event::Jump(back));
                    self.jumped(back);
                    return Ok(());
                }
            }
        }
    }

    /// Emit samples inside the current mdat. Returns false when more data
    /// is needed.
    fn emit_samples(&mut self, end: u64, out: &mut Vec<Event>) -> bool {
        loop {
            let Some(s) = self.table.get(self.next).copied() else {
                return self.skip_to(end);
            };
            if s.off >= end {
                return self.skip_to(end);
            }
            if s.off < self.pos {
                self.next += 1;
                continue;
            }
            let from = (s.off - self.pos) as usize;
            let to = from + s.size as usize;
            if to > self.buf.len() {
                // Drop the bytes before the sample and wait.
                if from > 0 && from <= self.buf.len() {
                    self.consume(from);
                } else if from > self.buf.len() {
                    let n = self.buf.len();
                    self.consume(n);
                }
                return false;
            }
            let data = self.buf[from..to].to_vec();
            self.consume(to);
            self.next += 1;
            out.push(Event::Frame(Frame { track: s.track as u64, ts: s.pts, dts: s.dts, dur: s.dur, key: s.key, data }));
            // Fragments: forget emitted samples now and then.
            if self.next > 4096 && !self.traks.iter().any(|t| !t.sizes.is_empty()) {
                self.table.drain(..self.next);
                self.next = 0;
            }
        }
    }

    /// Skip to the end of the current mdat. Returns false when more data
    /// is needed.
    fn skip_to(&mut self, end: u64) -> bool {
        if end == u64::MAX {
            let n = self.buf.len();
            self.consume(n);
            return false;
        }
        let left = end.saturating_sub(self.pos);
        let n = (left as usize).min(self.buf.len());
        self.consume(n);
        if (n as u64) < left {
            self.skip = left - n as u64;
        }
        self.mdat_end = None;
        true
    }

    fn parse_moov(&mut self, b: &[u8], out: &mut Vec<Event>) {
        let mut movie_scale = 1000u32;
        let mut movie_dur = 0u64;
        self.traks.clear();
        for (ty, body) in boxes(b) {
            match &ty {
                b"mvhd" => {
                    let v = body.first().copied().unwrap_or(0);
                    if v == 1 {
                        movie_scale = be32(body, 20);
                        movie_dur = be64(body, 24);
                    } else {
                        movie_scale = be32(body, 12);
                        movie_dur = be32(body, 16) as u64;
                    }
                }
                b"trak" => {
                    if let Some(t) = parse_trak(body) {
                        self.traks.push(t);
                    }
                }
                b"mvex" => {
                    for (t, e) in boxes(body) {
                        if &t == b"trex" {
                            self.trex.insert(be32(e, 4), Trex { duration: be32(e, 12), size: be32(e, 16), flags: be32(e, 20) });
                        } else if &t == b"mehd" {
                            let d = if e.first() == Some(&1) { be64(e, 4) } else { be32(e, 4) as u64 };
                            if d > 0 {
                                movie_dur = d;
                            }
                        }
                    }
                }
                _ => {}
            }
        }
        self.moov = true;
        self.duration = (movie_dur > 0 && movie_scale > 0 && movie_dur != u32::MAX as u64 && movie_dur != u64::MAX).then(|| movie_dur as f64 / movie_scale as f64);
        // Progressive sample tables.
        let mut table = Vec::new();
        for t in &mut self.traks {
            build_table(t, &mut table);
        }
        table.sort_by_key(|s| s.off);
        self.table = table;
        self.next = self.table.partition_point(|s| s.off < self.pos);
        self.infos = self.traks.iter().filter_map(|t| t.info.clone()).collect();
        out.push(Event::Header { tracks: self.infos.clone(), duration: self.duration });
    }

    fn parse_moof(&mut self, b: &[u8], moof_start: u64) {
        let mut new = Vec::new();
        for (ty, traf) in boxes(b) {
            if &ty != b"traf" {
                continue;
            }
            let Some(tfhd) = child(traf, b"tfhd") else { continue };
            let flags = be32(tfhd, 0) & 0xff_ffff;
            let id = be32(tfhd, 4);
            let mut o = 8;
            let mut base = moof_start;
            if flags & 0x1 != 0 {
                base = be64(tfhd, o);
                o += 8;
            }
            if flags & 0x2 != 0 {
                o += 4;
            }
            let trex = self.trex.get(&id).copied().unwrap_or_default();
            let mut def_dur = trex.duration;
            let mut def_size = trex.size;
            let mut def_flags = trex.flags;
            if flags & 0x8 != 0 {
                def_dur = be32(tfhd, o);
                o += 4;
            }
            if flags & 0x10 != 0 {
                def_size = be32(tfhd, o);
                o += 4;
            }
            if flags & 0x20 != 0 {
                def_flags = be32(tfhd, o);
            }
            let Some(ti) = self.traks.iter().position(|t| t.id == id) else { continue };
            let (scale, shift, kind) = {
                let t = &self.traks[ti];
                (t.timescale.max(1) as i64, t.shift, t.kind)
            };
            let mut dts = match child(traf, b"tfdt") {
                Some(d) if d.first() == Some(&1) => be64(d, 4) as i64,
                Some(d) => be32(d, 4) as i64,
                None => self.traks[ti].next_dts,
            };
            let mut data_pos = base;
            for (ty, trun) in boxes(traf) {
                if &ty != b"trun" {
                    continue;
                }
                let version = trun.first().copied().unwrap_or(0);
                let tf = be32(trun, 0) & 0xff_ffff;
                let count = be32(trun, 4) as usize;
                let mut o = 8;
                if tf & 0x1 != 0 {
                    data_pos = (base as i64 + be32(trun, o) as i32 as i64) as u64;
                    o += 4;
                }
                let mut first_flags = None;
                if tf & 0x4 != 0 {
                    first_flags = Some(be32(trun, o));
                    o += 4;
                }
                for i in 0..count.min(1 << 20) {
                    let dur = if tf & 0x100 != 0 {
                        o += 4;
                        be32(trun, o - 4)
                    } else {
                        def_dur
                    };
                    let size = if tf & 0x200 != 0 {
                        o += 4;
                        be32(trun, o - 4)
                    } else {
                        def_size
                    };
                    let sflags = if tf & 0x400 != 0 {
                        o += 4;
                        be32(trun, o - 4)
                    } else if i == 0 && first_flags.is_some() {
                        first_flags.unwrap()
                    } else {
                        def_flags
                    };
                    let cts = if tf & 0x800 != 0 {
                        o += 4;
                        let v = be32(trun, o - 4);
                        if version == 0 { v as i64 } else { v as i32 as i64 }
                    } else {
                        0
                    };
                    if o > trun.len() {
                        break;
                    }
                    let key = kind != Some(Kind::Video) || (sflags >> 16) & 1 == 0;
                    let us = |v: i64| v * 1_000_000 / scale;
                    new.push(Sample {
                        off: data_pos,
                        size,
                        track: id,
                        dts: us(dts - shift),
                        pts: us(dts + cts - shift),
                        dur: us(dur as i64),
                        key,
                    });
                    data_pos += size as u64;
                    dts += dur as i64;
                }
            }
            self.traks[ti].next_dts = dts;
        }
        new.sort_by_key(|s| s.off);
        // Earlier fragments' samples that were never emitted are dropped.
        self.table.drain(..self.next);
        self.table.retain(|s| s.off >= moof_start);
        self.table.extend(new);
        self.table.sort_by_key(|s| s.off);
        self.next = 0;
    }
}

fn parse_trak(b: &[u8]) -> Option<Trak> {
    let mut t = Trak::default();
    let tkhd = child(b, b"tkhd")?;
    t.id = if tkhd.first() == Some(&1) { be32(tkhd, 20) } else { be32(tkhd, 12) };
    let mdia = child(b, b"mdia")?;
    let mdhd = child(mdia, b"mdhd")?;
    t.timescale = if mdhd.first() == Some(&1) { be32(mdhd, 20) } else { be32(mdhd, 12) };
    if let Some(elst) = child(b, b"edts").and_then(|e| child(e, b"elst")) {
        let v = elst.first().copied().unwrap_or(0);
        let n = be32(elst, 4) as usize;
        let esz = if v == 1 { 20 } else { 12 };
        for i in 0..n.min(16) {
            let o = 8 + i * esz;
            let mt = if v == 1 { be64(elst, o + 8) as i64 } else { be32(elst, o + 4) as i32 as i64 };
            if mt >= 0 {
                t.shift = mt;
                break;
            }
        }
    }
    let hdlr = child(mdia, b"hdlr")?;
    let kind = match hdlr.get(8..12)? {
        b"vide" => Kind::Video,
        b"soun" => Kind::Audio,
        _ => Kind::Other,
    };
    t.kind = Some(kind);
    let stbl = child(mdia, b"minf").and_then(|m| child(m, b"stbl"))?;
    let stsd = child(stbl, b"stsd")?;
    if let Some((fmt, entry)) = boxes(stsd.get(8..)?).next() {
        t.info = Some(sample_entry(&t, kind, fmt, entry));
    }
    for (ty, body) in boxes(stbl) {
        let n = be32(body, 4) as usize;
        match &ty {
            b"stts" => t.stts = (0..n.min(1 << 22)).map(|i| (be32(body, 8 + i * 8), be32(body, 12 + i * 8))).take_while(|_| true).collect(),
            b"ctts" => {
                let v = body.first().copied().unwrap_or(0);
                t.ctts = (0..n.min(1 << 22)).map(|i| (be32(body, 8 + i * 8), if v == 1 { be32(body, 12 + i * 8) as i32 } else { be32(body, 12 + i * 8) as i32 })).collect();
            }
            b"stss" => t.stss = Some((0..n.min(1 << 22)).map(|i| be32(body, 8 + i * 4)).collect()),
            b"stsc" => t.stsc = (0..n.min(1 << 22)).map(|i| (be32(body, 8 + i * 12), be32(body, 12 + i * 12))).collect(),
            b"stsz" => {
                let fixed = be32(body, 4);
                let count = be32(body, 8) as usize;
                t.sizes = if fixed != 0 { vec![fixed; count.min(1 << 24)] } else { (0..count.min(1 << 24)).map(|i| be32(body, 12 + i * 4)).collect() };
            }
            b"stz2" => {
                let fs = body.get(7).copied().unwrap_or(0);
                let count = be32(body, 8) as usize;
                t.sizes = (0..count.min(1 << 24))
                    .map(|i| match fs {
                        4 => {
                            let b = body.get(12 + i / 2).copied().unwrap_or(0);
                            if i % 2 == 0 { (b >> 4) as u32 } else { (b & 15) as u32 }
                        }
                        8 => body.get(12 + i).copied().unwrap_or(0) as u32,
                        _ => be16(body, 12 + i * 2),
                    })
                    .collect();
            }
            b"stco" => t.chunks = (0..n.min(1 << 22)).map(|i| be32(body, 8 + i * 4) as u64).collect(),
            b"co64" => t.chunks = (0..n.min(1 << 22)).map(|i| be64(body, 8 + i * 8)).collect(),
            _ => {}
        }
    }
    Some(t)
}

fn sample_entry(t: &Trak, kind: Kind, fmt: [u8; 4], e: &[u8]) -> TrackInfo {
    let mut info = TrackInfo {
        number: t.id as u64,
        kind,
        codec: String::from_utf8_lossy(&fmt).into_owned(),
        private: Vec::new(),
        width: 0,
        height: 0,
        rate: 0.0,
        channels: 0,
        default_duration: 0,
        codec_delay_us: 0,
        encoded: false,
    };
    let mut fmt = fmt;
    let children_at;
    match kind {
        Kind::Video => {
            info.width = be16(e, 24);
            info.height = be16(e, 26);
            children_at = 78;
        }
        Kind::Audio => {
            let version = be16(e, 8);
            info.channels = be16(e, 16);
            info.rate = (be32(e, 24) >> 16) as f64;
            children_at = 28 + match version {
                1 => 16,
                2 => 36,
                _ => 0,
            };
        }
        Kind::Other => return info,
    }
    let kids = e.get(children_at..).unwrap_or(&[]);
    if &fmt == b"encv" || &fmt == b"enca" {
        info.encoded = true;
        if let Some(f) = child(kids, b"sinf").and_then(|s| child(s, b"frma")) {
            fmt = f.get(..4).and_then(|x| x.try_into().ok()).unwrap_or(fmt);
        }
    }
    match &fmt {
        b"avc1" | b"avc3" => {
            info.codec = "avc1".into();
            info.private = child(kids, b"avcC").map(<[u8]>::to_vec).unwrap_or_default();
        }
        b"hvc1" | b"hev1" => {
            info.codec = "hvc1".into();
            info.private = child(kids, b"hvcC").map(<[u8]>::to_vec).unwrap_or_default();
        }
        b"av01" => {
            info.codec = "av01".into();
            info.private = child(kids, b"av1C").map(<[u8]>::to_vec).unwrap_or_default();
        }
        b"vp09" => info.codec = "vp09".into(),
        b"vp08" => info.codec = "vp08".into(),
        b"mp4a" => {
            info.codec = "mp4a".into();
            if let Some(esds) = child(kids, b"esds") {
                parse_esds(esds.get(4..).unwrap_or(&[]), &mut info);
            }
        }
        b"Opus" => {
            info.codec = "opus".into();
            if let Some(d) = child(kids, b"dOps") {
                // Rebuild an OpusHead (little-endian) from dOps (big-endian).
                let mut h = b"OpusHead".to_vec();
                h.push(1);
                h.push(d.get(1).copied().unwrap_or(2));
                h.extend_from_slice(&(be16(d, 2) as u16).to_le_bytes());
                h.extend_from_slice(&be32(d, 4).to_le_bytes());
                h.extend_from_slice(&(be16(d, 8) as u16).to_le_bytes());
                h.push(d.get(10).copied().unwrap_or(0));
                info.private = h;
            }
            info.rate = 48000.0;
        }
        b".mp3" | b"mp3 " => info.codec = "mp3".into(),
        b"fLaC" => {
            info.codec = "flac".into();
            // dfLa holds the metadata blocks; FFmpeg wants "fLaC" + blocks.
            if let Some(d) = child(kids, b"dfLa") {
                let mut x = b"fLaC".to_vec();
                x.extend_from_slice(d.get(4..).unwrap_or(&[]));
                info.private = x;
            }
        }
        _ => {}
    }
    info
}

fn parse_esds(b: &[u8], info: &mut TrackInfo) {
    let Some((3, es, _)) = descriptor(b) else { return };
    let flags = es.get(2).copied().unwrap_or(0);
    let mut o = 3;
    if flags & 0x80 != 0 {
        o += 2;
    }
    if flags & 0x40 != 0 {
        o += 1 + es.get(o).copied().unwrap_or(0) as usize;
    }
    if flags & 0x20 != 0 {
        o += 2;
    }
    let mut rest = es.get(o..).unwrap_or(&[]);
    while let Some((tag, body, r)) = descriptor(rest) {
        if tag == 4 {
            let oti = body.first().copied().unwrap_or(0);
            match oti {
                0x40 | 0x66 | 0x67 | 0x68 => {
                    if let Some((5, asc, _)) = descriptor(body.get(13..).unwrap_or(&[])) {
                        let (aot, rate, ch) = parse_asc(asc);
                        info.codec = format!("mp4a.40.{aot}");
                        info.private = asc.to_vec();
                        if rate > 0 {
                            info.rate = rate as f64;
                        }
                        if ch > 0 {
                            info.channels = ch;
                        }
                    } else {
                        info.codec = "mp4a.40.2".into();
                    }
                }
                0x69 | 0x6b => info.codec = "mp3".into(),
                _ => info.codec = format!("mp4a.{oti:02x}"),
            }
            return;
        }
        rest = r;
    }
}

/// Expand a progressive track's sample tables into `out`.
fn build_table(t: &mut Trak, out: &mut Vec<Sample>) {
    if t.sizes.is_empty() || t.chunks.is_empty() || t.info.is_none() {
        return;
    }
    let scale = t.timescale.max(1) as i64;
    let us = |v: i64| v * 1_000_000 / scale;
    let mut stts = t.stts.iter().flat_map(|&(n, d)| std::iter::repeat(d).take(n as usize));
    let mut ctts = t.ctts.iter().flat_map(|&(n, o)| std::iter::repeat(o).take(n as usize));
    let mut sync = t.stss.as_ref().map(|v| v.iter().copied().peekable());
    let mut sample = 0usize;
    let mut dts = 0i64;
    for (ci, &chunk_off) in t.chunks.iter().enumerate() {
        let chunk_no = ci as u32 + 1;
        let per = t.stsc.iter().rev().find(|(first, _)| *first <= chunk_no).map_or(1, |e| e.1);
        let mut off = chunk_off;
        for _ in 0..per {
            let Some(&size) = t.sizes.get(sample) else { break };
            let dur = stts.next().unwrap_or(0) as i64;
            let cts = ctts.next().unwrap_or(0) as i64;
            let number = sample as u32 + 1;
            let key = match sync.as_mut() {
                None => true,
                Some(s) => {
                    while s.peek().map_or(false, |&n| n < number) {
                        s.next();
                    }
                    s.peek() == Some(&number)
                }
            };
            out.push(Sample {
                off,
                size,
                track: t.id,
                dts: us(dts - t.shift),
                pts: us(dts + cts - t.shift),
                dur: us(dur),
                key,
            });
            off += size as u64;
            dts += dur;
            sample += 1;
        }
    }
    // The tables are not needed after this (keep `sizes` non-empty as the
    // "progressive" marker).
    t.stts = Vec::new();
    t.ctts = Vec::new();
    t.stss = None;
    t.chunks = Vec::new();
    t.sizes = vec![0];
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bx(ty: &[u8; 4], body: &[u8]) -> Vec<u8> {
        let mut v = ((body.len() + 8) as u32).to_be_bytes().to_vec();
        v.extend_from_slice(ty);
        v.extend_from_slice(body);
        v
    }

    fn full(ty: &[u8; 4], vf: u32, body: &[u8]) -> Vec<u8> {
        let mut b = vf.to_be_bytes().to_vec();
        b.extend_from_slice(body);
        bx(ty, &b)
    }

    /// A one-track (audio) progressive file: 3 samples of 4 bytes.
    fn file(moov_first: bool) -> Vec<u8> {
        let samples = b"AAAABBBBCCCC";
        let mdat = bx(b"mdat", samples);
        let mut mp4a = vec![0u8; 28];
        mp4a[17] = 2; // channels
        mp4a[24..26].copy_from_slice(&44100u16.to_be_bytes());
        let stsd = full(b"stsd", 0, &[&1u32.to_be_bytes()[..], &bx(b"mp4a", &mp4a)].concat());
        let stts = full(b"stts", 0, &[1u32.to_be_bytes(), 3u32.to_be_bytes(), 1024u32.to_be_bytes()].concat());
        let stsc = full(b"stsc", 0, &[1u32.to_be_bytes(), 1u32.to_be_bytes(), 3u32.to_be_bytes(), 1u32.to_be_bytes()].concat());
        let stsz = full(b"stsz", 0, &[4u32.to_be_bytes(), 3u32.to_be_bytes()].concat());
        let build = |mdat_off: u32| {
            let stco = full(b"stco", 0, &[1u32.to_be_bytes(), mdat_off.to_be_bytes()].concat());
            let stbl = bx(b"stbl", &[stsd.clone(), stts.clone(), stsc.clone(), stsz.clone(), stco].concat());
            let minf = bx(b"minf", &stbl);
            let mut hd = vec![0u8; 20];
            hd[8..12].copy_from_slice(&44100u32.to_be_bytes());
            let mdhd = full(b"mdhd", 0, &hd[..20]);
            let mut h = vec![0u8; 20];
            h[4..8].copy_from_slice(b"soun");
            let hdlr = full(b"hdlr", 0, &h);
            let mdia = bx(b"mdia", &[mdhd, hdlr, minf].concat());
            let mut tk = vec![0u8; 80];
            tk[8..12].copy_from_slice(&1u32.to_be_bytes());
            let tkhd = full(b"tkhd", 0, &tk);
            let trak = bx(b"trak", &[tkhd, mdia].concat());
            let mut mv = vec![0u8; 96];
            mv[8..12].copy_from_slice(&1000u32.to_be_bytes());
            bx(b"moov", &[full(b"mvhd", 0, &mv), trak].concat())
        };
        let ftyp = bx(b"ftyp", b"isom\0\0\0\0");
        if moov_first {
            let len = build(0).len() as u32;
            let off = ftyp.len() as u32 + len + 8;
            [ftyp, build(off), mdat].concat()
        } else {
            let off = ftyp.len() as u32 + 8;
            [ftyp, mdat, build(off)].concat()
        }
    }

    fn run(d: &mut Demuxer, data: &[u8], from: u64, piece: usize) -> (Vec<Event>, Option<u64>) {
        let mut events = Vec::new();
        let mut at = from as usize;
        while at < data.len() {
            let end = (at + piece).min(data.len());
            let mut ev = Vec::new();
            d.push(&data[at..end], &mut ev).unwrap();
            at = end;
            for e in ev {
                if let Event::Jump(j) = e {
                    at = j as usize;
                } else {
                    events.push(e);
                }
            }
        }
        (events, None)
    }

    #[test]
    fn progressive_moov_first_and_last() {
        for moov_first in [true, false] {
            for piece in [1, 5, 1000] {
                let data = file(moov_first);
                let mut d = Demuxer::new();
                let (ev, _) = run(&mut d, &data, 0, piece);
                let frames: Vec<&Frame> = ev.iter().filter_map(|e| if let Event::Frame(f) = e { Some(f) } else { None }).collect();
                assert_eq!(frames.len(), 3, "moov_first {moov_first} piece {piece}");
                assert_eq!(frames[1].data, b"BBBB");
                assert_eq!(frames[2].ts, 2048 * 1_000_000 / 44100);
                let h = ev.iter().find_map(|e| if let Event::Header { tracks, .. } = e { Some(tracks) } else { None }).unwrap();
                assert_eq!(h[0].channels, 2);
                assert_eq!(h[0].kind, Kind::Audio);
            }
        }
    }

    #[test]
    fn asc() {
        assert_eq!(parse_asc(&[0x12, 0x10]), (2, 44100, 2));
        assert_eq!(parse_asc(&[0x2b, 0x92, 0x08, 0x00]).0, 5);
    }
}
