// SPDX-License-Identifier: AGPL-3.0-or-later
//! Incremental WebM (Matroska) demuxer.
//!
//! Bytes are pushed in arbitrary pieces (as Media Source Extensions append
//! them, or as a download arrives); complete elements are parsed and the
//! rest waits for more data. Only what playback needs is kept: the track
//! list, the timecode scale and duration, and the frames themselves.

const EBML: u32 = 0x1A45DFA3;
const SEGMENT: u32 = 0x18538067;
const CLUSTER: u32 = 0x1F43B675;
const TIMECODE: u32 = 0xE7;
const INFO: u32 = 0x1549A966;
const TIMECODE_SCALE: u32 = 0x2AD7B1;
const DURATION: u32 = 0x4489;
const TRACKS: u32 = 0x1654AE6B;
const TRACK_ENTRY: u32 = 0xAE;
const TRACK_NUMBER: u32 = 0xD7;
const TRACK_TYPE: u32 = 0x83;
const CODEC_ID: u32 = 0x86;
const CODEC_PRIVATE: u32 = 0x63A2;
const CODEC_DELAY: u32 = 0x56AA;
const DEFAULT_DURATION: u32 = 0x23E383;
const CONTENT_ENCODINGS: u32 = 0x6D80;
const VIDEO: u32 = 0xE0;
const PIXEL_WIDTH: u32 = 0xB0;
const PIXEL_HEIGHT: u32 = 0xBA;
const AUDIO: u32 = 0xE1;
const SAMPLING_FREQUENCY: u32 = 0xB5;
const CHANNELS: u32 = 0x9F;
const SIMPLE_BLOCK: u32 = 0xA3;
const BLOCK_GROUP: u32 = 0xA0;
const BLOCK: u32 = 0xA1;
const BLOCK_DURATION: u32 = 0x9B;
const REFERENCE_BLOCK: u32 = 0xFB;

/// Largest element read whole (a frame, or the track list).
const MAX_ELEMENT: u64 = 32 << 20;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Video,
    Audio,
    Other,
}

#[derive(Debug, Clone)]
pub struct TrackInfo {
    pub number: u64,
    pub kind: Kind,
    pub codec: String,
    pub private: Vec<u8>,
    pub width: u32,
    pub height: u32,
    pub rate: f64,
    pub channels: u32,
    /// Microseconds.
    pub default_duration: i64,
    pub codec_delay_us: i64,
    /// Encrypted or compressed frames (not supported).
    pub encoded: bool,
}

#[derive(Debug)]
pub struct Frame {
    pub track: u64,
    /// Presentation time in microseconds.
    pub ts: i64,
    /// Decode time in microseconds (equal to `ts` without B-frames).
    pub dts: i64,
    /// Microseconds, 0 if unknown.
    pub dur: i64,
    pub key: bool,
    pub data: Vec<u8>,
}

#[derive(Debug)]
pub enum Event {
    /// An initialization segment: the tracks (and duration in seconds).
    Header {
        tracks: Vec<TrackInfo>,
        duration: Option<f64>,
    },
    Frame(Frame),
    /// Progressive download: continue from this file offset.
    Jump(u64),
}

#[derive(Default)]
pub struct Demuxer {
    buf: Vec<u8>,
    /// Bytes of an uninteresting element still to drop.
    skip: u64,
    /// Nanoseconds per timecode tick.
    scale: u64,
    cluster: i64,
    duration: Option<f64>,
    tracks: Vec<TrackInfo>,
    /// Bytes consumed since the start.
    pub consumed: u64,
}

/// Read a variable-length integer. Returns (value, length); `keep_marker`
/// keeps the length bit (element IDs).
fn vint(b: &[u8], keep_marker: bool) -> Option<(u64, usize)> {
    let first = *b.first()?;
    if first == 0 {
        return Some((u64::MAX, 0)); // invalid
    }
    let len = first.leading_zeros() as usize + 1;
    if b.len() < len {
        return None;
    }
    let mut v = if keep_marker {
        first as u64
    } else {
        (first as u64) & ((1u64 << (8 - len)) - 1)
    };
    for &x in &b[1..len] {
        v = (v << 8) | x as u64;
    }
    if !keep_marker && v == (1u64 << (7 * len)) - 1 {
        return Some((u64::MAX - 1, len)); // unknown size
    }
    Some((v, len))
}

const UNKNOWN: u64 = u64::MAX - 1;

fn uint(b: &[u8]) -> u64 {
    b.iter().take(8).fold(0, |a, &x| (a << 8) | x as u64)
}

fn float(b: &[u8]) -> f64 {
    match b.len() {
        4 => f32::from_be_bytes(b.try_into().unwrap()) as f64,
        8 => f64::from_be_bytes(b.try_into().unwrap()),
        _ => 0.0,
    }
}

/// Iterate the child elements of a fully read master element.
fn children(mut b: &[u8]) -> impl Iterator<Item = (u32, &[u8])> {
    std::iter::from_fn(move || {
        let (id, il) = vint(b, true)?;
        if il == 0 {
            return None;
        }
        let (size, sl) = vint(&b[il..], false)?;
        if sl == 0 || size == UNKNOWN {
            return None;
        }
        let start = il + sl;
        let end = start.checked_add(usize::try_from(size).ok()?)?;
        if end > b.len() {
            return None;
        }
        let body = &b[start..end];
        b = &b[end..];
        Some((id as u32, body))
    })
}

/// Duration of an Opus packet in microseconds (RFC 6716, section 3.1).
pub fn opus_packet_duration(p: &[u8]) -> i64 {
    let Some(&toc) = p.first() else { return 0 };
    let config = toc >> 3;
    let frame_us: i64 = match config {
        0..=11 => [10_000, 20_000, 40_000, 60_000][(config % 4) as usize],
        12..=15 => [10_000, 20_000][(config % 2) as usize],
        _ => [2_500, 5_000, 10_000, 20_000][(config % 4) as usize],
    };
    let frames = match toc & 3 {
        0 => 1,
        1 | 2 => 2,
        _ => p.get(1).map_or(0, |c| (c & 0x3F) as i64),
    };
    frame_us * frames
}

impl Demuxer {
    pub fn new() -> Demuxer {
        Demuxer {
            scale: 1_000_000,
            ..Default::default()
        }
    }

    /// Forget a partly received element (MSE `abort()`); the track list
    /// and timing stay.
    pub fn reset_parser(&mut self) {
        self.buf = Vec::new();
        self.skip = 0;
    }

    pub fn tracks(&self) -> &[TrackInfo] {
        &self.tracks
    }

    /// Bytes held back waiting for the rest of an element.
    pub fn pending(&self) -> usize {
        self.buf.len()
    }

    pub fn push(&mut self, mut data: &[u8], out: &mut Vec<Event>) -> Result<(), String> {
        if self.skip > 0 {
            let n = (self.skip.min(data.len() as u64)) as usize;
            self.skip -= n as u64;
            self.consumed += n as u64;
            data = &data[n..];
        }
        if data.is_empty() {
            return Ok(());
        }
        // Parse straight from `data` when nothing is pending (no copy).
        let owned;
        let b: &[u8] = if self.buf.is_empty() {
            data
        } else {
            self.buf.extend_from_slice(data);
            owned = std::mem::take(&mut self.buf);
            &owned[..]
        };
        let mut pos = 0;
        let r = self.parse(b, &mut pos, out);
        let rest = &b[pos..];
        if self.skip > 0 {
            // Everything left belongs to the skipped element.
            let n = (self.skip.min(rest.len() as u64)) as usize;
            self.skip -= n as u64;
            self.consumed += n as u64;
            self.buf = rest[n..].to_vec();
        } else {
            self.buf = rest.to_vec();
        }
        r
    }

    fn parse(&mut self, b: &[u8], pos: &mut usize, out: &mut Vec<Event>) -> Result<(), String> {
        loop {
            let h = &b[*pos..];
            let Some((id, il)) = vint(h, true) else { return Ok(()) };
            if il == 0 || il > 4 {
                return Err("invalid WebM data".into());
            }
            let Some((size, sl)) = vint(&h[il..], false) else { return Ok(()) };
            if sl == 0 {
                return Err("invalid WebM element size".into());
            }
            let id = id as u32;
            let hl = il + sl;
            match id {
                SEGMENT | CLUSTER => {
                    // Enter: their children follow.
                    *pos += hl;
                    self.consumed += hl as u64;
                    continue;
                }
                EBML | INFO | TRACKS | TIMECODE | SIMPLE_BLOCK | BLOCK_GROUP => {
                    if size == UNKNOWN || size > MAX_ELEMENT {
                        return Err("WebM element too large".into());
                    }
                    let end = hl + size as usize;
                    if h.len() < end {
                        return Ok(()); // wait for the rest
                    }
                    let body = &h[hl..end];
                    match id {
                        EBML => {
                            for (cid, v) in children(body) {
                                if cid == 0x4282 && !(v == b"webm" || v == b"matroska") {
                                    return Err("not a WebM stream".into());
                                }
                            }
                        }
                        INFO => self.info(body),
                        TRACKS => {
                            self.parse_tracks(body);
                            out.push(Event::Header {
                                tracks: self.tracks.clone(),
                                duration: self.duration,
                            });
                        }
                        TIMECODE => self.cluster = uint(body) as i64,
                        SIMPLE_BLOCK => self.block(body, None, true, out),
                        _ => {
                            let (mut blk, mut dur, mut refd) = (None, None, false);
                            for (cid, v) in children(body) {
                                match cid {
                                    BLOCK => blk = Some(v),
                                    BLOCK_DURATION => dur = Some(uint(v)),
                                    REFERENCE_BLOCK => refd = true,
                                    _ => {}
                                }
                            }
                            if let Some(v) = blk {
                                self.block(v, dur, false, out);
                                if !refd {
                                    if let Some(Event::Frame(f)) = out.last_mut() {
                                        f.key = true;
                                    }
                                }
                            }
                        }
                    }
                    *pos += end;
                    self.consumed += end as u64;
                }
                _ => {
                    if size == UNKNOWN {
                        return Err("unsupported WebM element of unknown size".into());
                    }
                    let avail = (h.len() - hl) as u64;
                    *pos += hl;
                    self.consumed += hl as u64;
                    if size <= avail {
                        *pos += size as usize;
                        self.consumed += size;
                    } else {
                        *pos = b.len();
                        self.consumed += avail;
                        self.skip = size - avail;
                        return Ok(());
                    }
                }
            }
        }
    }

    fn info(&mut self, body: &[u8]) {
        let mut dur = None;
        for (id, v) in children(body) {
            match id {
                TIMECODE_SCALE => self.scale = uint(v).max(1),
                DURATION => dur = Some(float(v)),
                _ => {}
            }
        }
        self.duration = dur.filter(|d| d.is_finite() && *d > 0.0).map(|d| d * self.scale as f64 / 1e9);
    }

    fn parse_tracks(&mut self, body: &[u8]) {
        let mut tracks = Vec::new();
        for (id, e) in children(body) {
            if id != TRACK_ENTRY {
                continue;
            }
            let mut t = TrackInfo {
                number: 0,
                kind: Kind::Other,
                codec: String::new(),
                private: Vec::new(),
                width: 0,
                height: 0,
                rate: 8000.0,
                channels: 1,
                default_duration: 0,
                codec_delay_us: 0,
                encoded: false,
            };
            for (cid, v) in children(e) {
                match cid {
                    TRACK_NUMBER => t.number = uint(v),
                    TRACK_TYPE => {
                        t.kind = match uint(v) {
                            1 => Kind::Video,
                            2 => Kind::Audio,
                            _ => Kind::Other,
                        }
                    }
                    CODEC_ID => t.codec = String::from_utf8_lossy(v).trim_end_matches('\0').to_owned(),
                    CODEC_PRIVATE => t.private = v.to_vec(),
                    CODEC_DELAY => t.codec_delay_us = (uint(v) / 1000) as i64,
                    DEFAULT_DURATION => t.default_duration = (uint(v) / 1000) as i64,
                    CONTENT_ENCODINGS => t.encoded = true,
                    VIDEO => {
                        for (vid, x) in children(v) {
                            match vid {
                                PIXEL_WIDTH => t.width = uint(x) as u32,
                                PIXEL_HEIGHT => t.height = uint(x) as u32,
                                _ => {}
                            }
                        }
                    }
                    AUDIO => {
                        for (aid, x) in children(v) {
                            match aid {
                                SAMPLING_FREQUENCY => t.rate = float(x),
                                CHANNELS => t.channels = uint(x) as u32,
                                _ => {}
                            }
                        }
                    }
                    _ => {}
                }
            }
            tracks.push(t);
        }
        self.tracks = tracks;
    }

    fn block(&mut self, b: &[u8], dur: Option<u64>, simple: bool, out: &mut Vec<Event>) {
        let Some((track, tl)) = vint(b, false) else { return };
        if tl == 0 || b.len() < tl + 3 {
            return;
        }
        let rel = i16::from_be_bytes([b[tl], b[tl + 1]]) as i64;
        let flags = b[tl + 2];
        let data = &b[tl + 3..];
        let to_us = |ticks: i64| -> i64 { (ticks as i128 * self.scale as i128 / 1000) as i64 };
        let ts = to_us(self.cluster + rel);
        let key = simple && flags & 0x80 != 0;
        let info = self.tracks.iter().find(|t| t.number == track);
        let audio = info.map_or(false, |t| t.kind == Kind::Audio);
        let opus = info.map_or(false, |t| t.codec == "A_OPUS");
        let default_dur = info.map_or(0, |t| t.default_duration);
        let frames = match lace(data, (flags >> 1) & 3) {
            Some(f) => f,
            None => return,
        };
        let n = frames.len();
        let mut t = ts;
        for f in frames {
            let d = if opus {
                opus_packet_duration(f)
            } else if n == 1 {
                dur.map(|d| to_us(d as i64)).unwrap_or(default_dur)
            } else {
                default_dur
            };
            out.push(Event::Frame(Frame {
                track,
                ts: t,
                dts: t,
                dur: d,
                key: key || audio,
                data: f.to_vec(),
            }));
            t += d;
        }
    }
}

/// Split a block's payload into frames.
fn lace(data: &[u8], lacing: u8) -> Option<Vec<&[u8]>> {
    if lacing == 0 {
        return Some(vec![data]);
    }
    let count = *data.first()? as usize + 1;
    let mut p = 1;
    let mut sizes = Vec::with_capacity(count);
    match lacing {
        1 => {
            // Xiph
            for _ in 0..count - 1 {
                let mut s = 0usize;
                loop {
                    let x = *data.get(p)?;
                    p += 1;
                    s += x as usize;
                    if x != 255 {
                        break;
                    }
                }
                sizes.push(s);
            }
        }
        2 => {
            // Fixed
            let each = (data.len() - 1) / count;
            sizes = vec![each; count - 1];
        }
        _ => {
            // EBML
            let (first, l) = vint(&data[p..], false)?;
            if l == 0 {
                return None;
            }
            p += l;
            let mut prev = first as i64;
            sizes.push(first as usize);
            for _ in 1..count - 1 {
                let (raw, l) = vint(&data[p..], false)?;
                if l == 0 {
                    return None;
                }
                p += l;
                let bias = (1i64 << (7 * l - 1)) - 1;
                prev += raw as i64 - bias;
                if prev < 0 {
                    return None;
                }
                sizes.push(prev as usize);
            }
        }
    }
    let used: usize = sizes.iter().sum();
    if p + used > data.len() {
        return None;
    }
    let mut out = Vec::with_capacity(count);
    for s in sizes {
        out.push(&data[p..p + s]);
        p += s;
    }
    out.push(&data[p..]);
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn el(id: u32, body: &[u8]) -> Vec<u8> {
        let mut v = Vec::new();
        let idb = id.to_be_bytes();
        let skip = idb.iter().position(|&b| b != 0).unwrap();
        v.extend_from_slice(&idb[skip..]);
        // 8-byte size
        v.push(0x01);
        v.extend_from_slice(&(body.len() as u64).to_be_bytes()[1..]);
        v.extend_from_slice(body);
        v
    }

    #[test]
    fn demux_in_pieces() {
        let mut file = el(EBML, &el(0x4282, b"webm"));
        let entry = [
            el(TRACK_NUMBER, &[1]),
            el(TRACK_TYPE, &[1]),
            el(CODEC_ID, b"V_VP9"),
            el(VIDEO, &[el(PIXEL_WIDTH, &[0x01, 0x40]), el(PIXEL_HEIGHT, &[0xB4])].concat()),
        ]
        .concat();
        let mut seg = el(INFO, &el(TIMECODE_SCALE, &[0x0F, 0x42, 0x40]));
        seg.extend(el(TRACKS, &el(TRACK_ENTRY, &entry)));
        seg.extend(el(0xEC, &[0; 100])); // Void
        let mut cluster = el(TIMECODE, &[0x03, 0xE8]); // 1000 ms
        cluster.extend(el(SIMPLE_BLOCK, &[0x81, 0x00, 0x00, 0x80, 1, 2, 3]));
        cluster.extend(el(SIMPLE_BLOCK, &[0x81, 0x00, 0x21, 0x00, 4, 5]));
        seg.extend(el(CLUSTER, &cluster));
        file.extend(el(SEGMENT, &seg));

        for piece in [1usize, 3, 7, 1000] {
            let mut d = Demuxer::new();
            let mut ev = Vec::new();
            for c in file.chunks(piece) {
                d.push(c, &mut ev).unwrap();
            }
            assert_eq!(ev.len(), 3, "piece {piece}");
            match &ev[0] {
                Event::Header { tracks, .. } => {
                    assert_eq!(tracks[0].codec, "V_VP9");
                    assert_eq!((tracks[0].width, tracks[0].height), (320, 180));
                }
                _ => panic!(),
            }
            match (&ev[1], &ev[2]) {
                (Event::Frame(a), Event::Frame(b)) => {
                    assert_eq!((a.ts, a.key, &a.data[..]), (1_000_000, true, &[1u8, 2, 3][..]));
                    assert_eq!((b.ts, b.key, &b.data[..]), (1_033_000, false, &[4u8, 5][..]));
                }
                _ => panic!(),
            }
        }
    }

    #[test]
    fn opus_durations() {
        assert_eq!(opus_packet_duration(&[0xFC]), 20_000); // CELT 20 ms
        assert_eq!(opus_packet_duration(&[0x78 | 1]), 40_000); // 2 frames of 20 ms
    }
}
