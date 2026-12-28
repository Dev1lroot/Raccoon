// SPDX-License-Identifier: AGPL-3.0-or-later
//! Ogg files with Vorbis, Opus or FLAC sound, and WAV files.

use super::webm::{opus_packet_duration, Event, Frame, Kind, TrackInfo};

const TRACK: u64 = 1;

fn track(codec: &str, private: Vec<u8>, rate: f64, channels: u32) -> TrackInfo {
    TrackInfo {
        number: TRACK,
        kind: Kind::Audio,
        codec: codec.into(),
        private,
        width: 0,
        height: 0,
        rate,
        channels,
        default_duration: 0,
        codec_delay_us: 0,
        encoded: false,
    }
}

/// Ogg: pages of packets. The first stream with sound is taken.
#[derive(Default)]
pub struct Demuxer {
    buf: Vec<u8>,
    serial: Option<u32>,
    /// A packet that continues on the next page.
    part: Vec<u8>,
    headers: Vec<Vec<u8>>,
    want: usize,
    codec: &'static str,
    tracks: Vec<TrackInfo>,
    /// Samples (or, for Opus, microseconds) since the start.
    pos: i64,
}

impl Demuxer {
    pub fn tracks(&self) -> &[TrackInfo] {
        &self.tracks
    }

    pub fn reset_parser(&mut self) {
        self.buf.clear();
        self.part.clear();
    }

    pub fn push(&mut self, data: &[u8], out: &mut Vec<Event>) -> Result<(), String> {
        self.buf.extend_from_slice(data);
        let buf = std::mem::take(&mut self.buf);
        let mut at = 0;
        while let Some(b) = buf.get(at..).filter(|b| b.len() >= 27) {
            if !b.starts_with(b"OggS") {
                at += 1;
                continue;
            }
            let n = b[26] as usize;
            let Some(lacing) = b.get(27..27 + n) else { break };
            let len: usize = lacing.iter().map(|v| *v as usize).sum();
            let Some(body) = b.get(27 + n..27 + n + len) else { break };
            self.page(b, lacing, body, out)?;
            at += 27 + n + len;
        }
        self.buf = buf[at..].to_vec();
        Ok(())
    }

    fn page(&mut self, head: &[u8], lacing: &[u8], mut body: &[u8], out: &mut Vec<Event>) -> Result<(), String> {
        let granule = i64::from_le_bytes(head[6..14].try_into().unwrap());
        let serial = u32::from_le_bytes(head[14..18].try_into().unwrap());
        if self.serial.is_none() {
            (self.codec, self.want) = match body {
                b if b.starts_with(b"OpusHead") => ("A_OPUS", 2),
                b if b.starts_with(b"\x01vorbis") => ("A_VORBIS", 3),
                b if b.starts_with(b"\x7fFLAC") => ("A_FLAC", 1 + u16::from_be_bytes([*b.get(7).unwrap_or(&0), *b.get(8).unwrap_or(&0)]) as usize),
                // Another stream; the sound's comes with one of the next pages.
                _ if head[5] & 2 != 0 => return Ok(()),
                _ => return Err("no sound this browser knows in the Ogg file".into()),
            };
            self.serial = Some(serial);
        }
        if self.serial != Some(serial) {
            return Ok(());
        }
        if head[5] & 1 == 0 {
            self.part.clear();
        }
        let mut packets = Vec::new();
        for &l in lacing {
            let (a, b) = body.split_at(l as usize);
            self.part.extend_from_slice(a);
            body = b;
            if l < 255 {
                packets.push(std::mem::take(&mut self.part));
            }
        }
        packets.retain(|p| {
            if self.headers.len() < self.want {
                self.headers.push(p.clone());
                return false;
            }
            !p.is_empty()
        });
        if self.tracks.is_empty() && self.headers.len() == self.want {
            let h = &self.headers[0];
            let short = || "damaged Ogg header".to_owned();
            let le32 = |b: &[u8]| u32::from_le_bytes([b[0], b[1], b[2], b[3]]);
            let t = match self.codec {
                "A_OPUS" => track(self.codec, h.clone(), 48000.0, *h.get(9).ok_or_else(short)? as u32),
                "A_VORBIS" => {
                    let (channels, rate) = (*h.get(11).ok_or_else(short)? as u32, le32(h.get(12..16).ok_or_else(short)?));
                    // The three headers, as Matroska stores them.
                    let mut p = vec![2];
                    for h in &self.headers[..2] {
                        p.extend(std::iter::repeat(255).take(h.len() / 255));
                        p.push((h.len() % 255) as u8);
                    }
                    self.headers.iter().for_each(|h| p.extend_from_slice(h));
                    track(self.codec, p, rate as f64, channels)
                }
                _ => {
                    // After "fLaC" and a block header: STREAMINFO.
                    let s = h.get(17..51).ok_or_else(short)?;
                    let v = u32::from_be_bytes([s[10], s[11], s[12], s[13]]);
                    track(self.codec, s.to_vec(), (v >> 12) as f64, ((v >> 9) & 7) + 1)
                }
            };
            if t.rate < 1.0 || t.channels == 0 {
                return Err(short());
            }
            self.tracks.push(t.clone());
            out.push(Event::Header { tracks: vec![t], duration: None });
        }
        if packets.is_empty() || self.tracks.is_empty() {
            return Ok(());
        }
        let opus = self.codec == "A_OPUS";
        let rate = if opus { 1e6 } else { self.tracks[0].rate };
        // Vorbis and FLAC packets do not say how long they are; the page
        // says where it ends.
        let n = packets.len() as i64;
        let each = if granule > self.pos { (granule - self.pos) / n } else { 0 };
        for data in packets {
            let len = if opus { opus_packet_duration(&data) } else { each.max(1) };
            let us = |v: i64| (v as f64 * 1e6 / rate) as i64;
            let ts = us(self.pos);
            self.pos += len;
            out.push(Event::Frame(Frame { track: TRACK, ts, dts: ts, dur: us(self.pos) - ts, key: true, data }));
        }
        if !opus && granule > self.pos {
            self.pos = granule;
        }
        Ok(())
    }
}

/// WAV: a header, then samples. The track's private data is the `fmt ` chunk.
#[derive(Default)]
pub struct Wav {
    buf: Vec<u8>,
    tracks: Vec<TrackInfo>,
    /// Bytes per sample of all channels; per second; of one sound packet.
    align: usize,
    pace: usize,
    pos: u64,
    start: u64,
    left: u64,
    consumed: u64,
}

impl Wav {
    pub fn tracks(&self) -> &[TrackInfo] {
        &self.tracks
    }

    pub fn reset_parser(&mut self) {
        self.buf.clear();
    }

    pub fn push(&mut self, data: &[u8], total: Option<u64>, out: &mut Vec<Event>) -> Result<(), String> {
        self.buf.extend_from_slice(data);
        let mut at = 0;
        if self.start == 0 {
            // RIFF size WAVE, then chunks.
            let mut p = 12;
            loop {
                let Some(h) = self.buf.get(p..p + 8) else { return Ok(()) };
                let len = u32::from_le_bytes([h[4], h[5], h[6], h[7]]);
                if h.starts_with(b"data") {
                    if self.tracks.is_empty() {
                        return Err("WAV file without a format".into());
                    }
                    self.start = p as u64 + 8;
                    at = p + 8;
                    self.left = if len == 0 || len == u32::MAX { u64::MAX } else { len as u64 };
                    if let Some(t) = total {
                        self.left = self.left.min(t.saturating_sub(self.start));
                    }
                    let duration = (self.left != u64::MAX).then(|| self.left as f64 / self.pace as f64);
                    out.push(Event::Header { tracks: self.tracks.clone(), duration });
                    break;
                }
                let Some(body) = self.buf.get(p + 8..p + 8 + len as usize) else { return Ok(()) };
                if h.starts_with(b"fmt ") && len >= 16 {
                    let u16le = |i: usize| u16::from_le_bytes([body[i], body[i + 1]]);
                    let (channels, rate) = (u16le(2) as u32, u32::from_le_bytes(body[4..8].try_into().unwrap()));
                    self.align = u16le(12) as usize;
                    if channels == 0 || channels > 32 || rate == 0 || self.align == 0 || self.align != channels as usize * (u16le(14) as usize).div_ceil(8) {
                        return Err("unsupported WAV format".into());
                    }
                    self.pace = self.align * rate as usize;
                    self.tracks = vec![track("pcm", body.to_vec(), rate as f64, channels)];
                }
                p += 8 + len as usize + (len % 2) as usize;
            }
        }
        // Packets of 20 ms.
        let size = (self.pace / 50 / self.align).max(1) * self.align;
        while self.left > 0 {
            let want = size.min(self.left as usize);
            let Some(b) = self.buf.get(at..at + want) else { break };
            let us = |v: u64| (v as f64 * 1e6 / self.pace as f64) as i64;
            let ts = us(self.pos);
            out.push(Event::Frame(Frame { track: TRACK, ts, dts: ts, dur: us(self.pos + want as u64) - ts, key: true, data: b.to_vec() }));
            self.pos += want as u64;
            self.left -= want as u64;
            at += want;
        }
        self.consumed += at as u64;
        self.buf.drain(..at.min(self.buf.len()));
        Ok(())
    }

    pub fn seek(&mut self, t_us: i64) -> Option<u64> {
        if self.start == 0 {
            return None;
        }
        let end = self.pos + self.left;
        self.pos = ((t_us.max(0) as f64 / 1e6 * self.pace as f64) as u64 / self.align as u64 * self.align as u64).min(end);
        self.left = end - self.pos;
        self.buf.clear();
        Some(self.start + self.pos)
    }
}

/// Appends the samples of a WAV packet to `out`, mixed to `out_ch` channels
/// (0: as many as there are). Returns samples per channel.
pub fn pcm(fmt: &[u8], data: &[u8], out_ch: usize, out: &mut Vec<f32>) -> usize {
    let u16le = |i: usize| fmt.get(i..i + 2).map_or(0, |b| u16::from_le_bytes([b[0], b[1]]));
    // WAVE_FORMAT_EXTENSIBLE: the format is the start of the GUID.
    let kind = if u16le(0) == 0xfffe { u16le(24) } else { u16le(0) };
    let (ch, bits) = (u16le(2).max(1) as usize, u16le(14));
    let bytes = (bits as usize).div_ceil(8).max(1);
    let read = |b: &[u8]| -> f32 {
        match (kind, bits) {
            (1, 8) => (b[0] as f32 - 128.0) / 128.0,
            (1, 16) => i16::from_le_bytes([b[0], b[1]]) as f32 / 32768.0,
            (1, 24) => (i32::from_le_bytes([0, b[0], b[1], b[2]]) >> 8) as f32 / 8388608.0,
            (1, 32) => i32::from_le_bytes([b[0], b[1], b[2], b[3]]) as f32 / 2147483648.0,
            (3, 32) => f32::from_le_bytes([b[0], b[1], b[2], b[3]]),
            (3, 64) => f64::from_le_bytes(b[..8].try_into().unwrap()) as f32,
            (6, 8) => {
                // A-law
                let v = b[0] ^ 0x55;
                let (e, m) = ((v >> 4) & 7, (v & 15) as i32);
                let s = if e == 0 { m * 16 + 8 } else { (m * 16 + 264) << (e - 1) };
                (if v & 0x80 != 0 { s } else { -s }) as f32 / 32768.0
            }
            (7, 8) => {
                // µ-law
                let v = !b[0];
                let s = ((((v & 15) as i32) << 3) + 132 << ((v >> 4) & 7)) - 132;
                (if v & 0x80 != 0 { -s } else { s }) as f32 / 32768.0
            }
            _ => 0.0,
        }
    };
    let mut n = 0;
    for f in data.chunks_exact(ch * bytes) {
        let s = |c: usize| read(&f[c * bytes..]);
        n += 1;
        if out_ch == 0 {
            out.extend((0..ch).map(s));
            continue;
        }
        let (l, r) = (s(0), if ch > 1 { s(1) } else { s(0) });
        if out_ch == 1 { out.push((l + r) / 2.0) } else { out.extend([l, r]) }
    }
    n
}
