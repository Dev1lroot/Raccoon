// SPDX-License-Identifier: AGPL-3.0-or-later
//! Bare MPEG audio streams (`.mp3`): frame after frame, with ID3 tags
//! around them. Times follow from counting samples.

use super::webm::{Event, Frame, Kind, TrackInfo};

const TRACK: u64 = 1;

/// What a frame header says.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Header {
    /// Bytes, header included.
    len: usize,
    samples: u32,
    rate: u32,
    channels: u32,
    /// Bytes of side information after the header (where a Xing tag is).
    side: usize,
    /// Bits per second.
    bitrate: u32,
}

fn header(b: &[u8]) -> Option<Header> {
    if b.len() < 4 || b[0] != 0xff || b[1] & 0xe0 != 0xe0 {
        return None;
    }
    let version = (b[1] >> 3) & 3; // 3: MPEG-1, 2: MPEG-2, 0: MPEG-2.5
    let layer = (b[1] >> 1) & 3; // 1: Layer III
    if version == 1 || layer != 1 {
        return None;
    }
    let v1 = version == 3;
    let kbps: [u32; 16] = if v1 {
        [0, 32, 40, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320, 0]
    } else {
        [0, 8, 16, 24, 32, 40, 48, 56, 64, 80, 96, 112, 128, 144, 160, 0]
    };
    let bitrate = kbps[(b[2] >> 4) as usize] * 1000;
    let rate = [44100, 48000, 32000, 0][((b[2] >> 2) & 3) as usize] >> match version { 3 => 0, 2 => 1, _ => 2 };
    if bitrate == 0 || rate == 0 {
        return None;
    }
    let mono = b[3] >> 6 == 3;
    let samples = if v1 { 1152 } else { 576 };
    let padding = ((b[2] >> 1) & 1) as u32;
    Some(Header {
        len: (samples / 8 * bitrate / rate + padding) as usize,
        samples,
        rate,
        channels: if mono { 1 } else { 2 },
        side: match (v1, mono) {
            (true, false) => 32,
            (true, true) | (false, false) => 17,
            _ => 9,
        },
        bitrate,
    })
}

/// Length of the ID3v2 tag at the start of `b`. None: more bytes needed.
fn id3_len(b: &[u8]) -> Option<usize> {
    if b.len() < 10 {
        return if b.starts_with(&b"ID3"[..b.len().min(3)]) { None } else { Some(0) };
    }
    if !b.starts_with(b"ID3") {
        return Some(0);
    }
    let n = b[6..10].iter().fold(0usize, |n, x| n << 7 | (x & 0x7f) as usize);
    Some(10 + n + if b[5] & 0x10 != 0 { 10 } else { 0 })
}

#[derive(Default)]
pub struct Demuxer {
    buf: Vec<u8>,
    /// Bytes still to drop (a long tag with cover art).
    skip: usize,
    tag_done: bool,
    tracks: Vec<TrackInfo>,
    /// File offset of the next byte after `buf`.
    offset: u64,
    /// File offset of the first frame.
    start: u64,
    /// Average bytes per second.
    pace: f64,
    /// Samples since the start.
    pos: u64,
}

/// Whether a file that starts like this can be MP3.
pub fn probe(b: &[u8]) -> bool {
    b.starts_with(b"ID3") || header(b).is_some()
}

impl Demuxer {
    pub fn new() -> Demuxer {
        Demuxer::default()
    }

    pub fn tracks(&self) -> &[TrackInfo] {
        &self.tracks
    }

    pub fn reset_parser(&mut self) {
        self.buf.clear();
        self.skip = 0;
    }

    /// `total`: size of the file, if known.
    pub fn push(&mut self, data: &[u8], total: Option<u64>, out: &mut Vec<Event>) -> Result<(), String> {
        self.offset += data.len() as u64;
        let drop = self.skip.min(data.len());
        self.skip -= drop;
        self.buf.extend_from_slice(&data[drop..]);
        if self.skip > 0 {
            return Ok(());
        }
        if !self.tag_done {
            let Some(n) = id3_len(&self.buf) else { return Ok(()) };
            self.tag_done = n == 0;
            let now = n.min(self.buf.len());
            self.buf.drain(..now);
            self.skip = n - now;
            if n > 0 {
                // There may be another tag.
                return if self.skip > 0 || self.buf.is_empty() { Ok(()) } else { self.push(&[], total, out) };
            }
        }
        let mut at = 0;
        while at + 4 <= self.buf.len() {
            let b = &self.buf[at..];
            let Some(h) = header(b) else {
                // Rubbish, or a tag at the end.
                at += 1;
                continue;
            };
            if b.len() < h.len + 4 && total.map_or(true, |t| self.offset < t) {
                break; // incomplete, or the next header is not here yet
            }
            // The next frame has to follow; a lone sync word can be chance.
            if b.len() >= h.len + 4 && header(&b[h.len..]).map_or(true, |n| n.rate != h.rate) && !b[h.len..].starts_with(b"TAG") && !b[h.len..].starts_with(b"APE") {
                at += 1;
                continue;
            }
            let frame = b[..h.len.min(b.len())].to_vec();
            let first = self.tracks.is_empty();
            if first {
                self.start = self.offset - (self.buf.len() - at) as u64;
                let xing = xing(&frame, h);
                self.pace = h.bitrate as f64 / 8.0;
                let mut duration = total.map(|t| t.saturating_sub(self.start) as f64 / self.pace);
                if let Some((frames, bytes)) = xing {
                    let d = frames as f64 * h.samples as f64 / h.rate as f64;
                    if d > 0.0 {
                        duration = Some(d);
                        let size = bytes.map(|b| b as f64).or(total.map(|t| t.saturating_sub(self.start) as f64));
                        self.pace = size.map_or(self.pace, |s| s / d).max(1.0);
                    }
                }
                let track = TrackInfo {
                    number: TRACK,
                    kind: Kind::Audio,
                    codec: "mp3".into(),
                    private: Vec::new(),
                    width: 0,
                    height: 0,
                    rate: h.rate as f64,
                    channels: h.channels,
                    default_duration: h.samples as i64 * 1_000_000 / h.rate as i64,
                    codec_delay_us: 0,
                    encoded: false,
                };
                self.tracks.push(track.clone());
                out.push(Event::Header { tracks: vec![track], duration });
                if xing.is_some() {
                    at += h.len; // carries no sound
                    continue;
                }
            }
            let us = |n: u64| (n as i128 * 1_000_000 / h.rate as i128) as i64;
            let ts = us(self.pos);
            self.pos += h.samples as u64;
            out.push(Event::Frame(Frame { track: TRACK, ts, dts: ts, dur: us(self.pos) - ts, key: true, data: frame }));
            at += h.len;
        }
        self.buf.drain(..at.min(self.buf.len()));
        Ok(())
    }

    /// File offset to continue from for `t_us`.
    pub fn seek(&mut self, t_us: i64) -> Option<u64> {
        let rate = self.tracks.first()?.rate;
        let t = t_us.max(0) as f64 / 1e6;
        self.pos = (t * rate) as u64;
        self.reset_parser();
        self.offset = self.start + (t * self.pace) as u64;
        Some(self.offset)
    }
}

/// Frame count and size from a Xing/Info header.
fn xing(f: &[u8], h: Header) -> Option<(u32, Option<u32>)> {
    let t = f.get(4 + h.side..)?;
    if !t.starts_with(b"Xing") && !t.starts_with(b"Info") {
        return None;
    }
    let num = |at: usize| t.get(at..at + 4).map(|b| u32::from_be_bytes([b[0], b[1], b[2], b[3]]));
    let flags = num(4)?;
    let frames = if flags & 1 != 0 { num(8)? } else { 0 };
    let bytes = if flags & 2 != 0 { num(if flags & 1 != 0 { 12 } else { 8 }) } else { None };
    Some((frames, bytes))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 128 kbit/s, 44.1 kHz, stereo: 417 bytes.
    fn frame() -> Vec<u8> {
        let mut f = vec![0xff, 0xfb, 0x90, 0x00];
        f.resize(417, 0x55);
        f
    }

    fn run(file: &[u8], piece: usize) -> (Option<f64>, Vec<i64>) {
        let mut d = Demuxer::new();
        let mut ev = Vec::new();
        for c in file.chunks(piece) {
            d.push(c, Some(file.len() as u64), &mut ev).unwrap();
        }
        let dur = ev.iter().find_map(|e| if let Event::Header { duration, .. } = e { *duration } else { None });
        (dur, ev.iter().filter_map(|e| if let Event::Frame(f) = e { Some(f.ts) } else { None }).collect())
    }

    #[test]
    fn tag_frames_and_times() {
        let mut file = b"ID3\x04\0\0\0\0\x02\x00".to_vec(); // 256 bytes
        file.resize(266, 0xff);
        assert!(probe(&file));
        for _ in 0..100 {
            file.extend(frame());
        }
        file.extend(b"TAG");
        file.resize(file.len() + 125, 0);
        for piece in [7, 1000, 1 << 20] {
            let (d, ts) = run(&file, piece);
            assert_eq!(ts.len(), 100, "in pieces of {piece}");
            assert_eq!((ts[0], ts[1]), (0, 26122));
            assert!((d.unwrap() - 2.61).abs() < 0.02);
        }
    }

    #[test]
    fn xing_header_gives_the_duration() {
        let mut first = frame();
        first[36..40].copy_from_slice(b"Xing");
        first[40..48].copy_from_slice(&[0, 0, 0, 1, 0, 0, 0x27, 0x10]);
        let mut file = first;
        for _ in 0..5 {
            file.extend(frame());
        }
        let (d, ts) = run(&file, 500);
        assert!((d.unwrap() - 261.22).abs() < 0.1);
        assert_eq!(ts.len(), 5);
        let mut dm = Demuxer::new();
        dm.push(&file, Some(file.len() as u64), &mut Vec::new()).unwrap();
        assert!(dm.seek(1_000_000).is_some());
    }
}
