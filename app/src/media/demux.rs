// SPDX-License-Identifier: AGPL-3.0-or-later
//! Container detection: WebM/Matroska, MP4, Ogg, WAV or bare MP3, picked from the first bytes.

use super::{mp3, mp4, ogg};
use super::webm::{self, Event, TrackInfo};

pub enum Demux {
    /// Not enough bytes yet to tell.
    Unknown(Vec<u8>),
    Webm(webm::Demuxer),
    Mp4(mp4::Demuxer),
    Mp3(mp3::Demuxer),
    Ogg(ogg::Demuxer),
    Wav(ogg::Wav),
}

impl Default for Demux {
    fn default() -> Self {
        Demux::Unknown(Vec::new())
    }
}

const MP4_BOXES: [&[u8; 4]; 10] = [b"ftyp", b"styp", b"moov", b"moof", b"mdat", b"free", b"skip", b"sidx", b"wide", b"emsg"];

impl Demux {
    pub fn new() -> Demux {
        Demux::default()
    }

    /// `total`: size of the whole file, if it is one and that is known.
    pub fn push(&mut self, data: &[u8], total: Option<u64>, out: &mut Vec<Event>) -> Result<(), String> {
        if let Demux::Unknown(head) = self {
            head.extend_from_slice(data);
            if head.len() < 8 {
                return Ok(());
            }
            let bytes = std::mem::take(head);
            *self = if bytes[..4] == [0x1a, 0x45, 0xdf, 0xa3] {
                Demux::Webm(webm::Demuxer::new())
            } else if MP4_BOXES.iter().any(|b| &bytes[4..8] == *b) {
                Demux::Mp4(mp4::Demuxer::new())
            } else if bytes.starts_with(b"OggS") {
                Demux::Ogg(Default::default())
            } else if bytes.starts_with(b"RIFF") {
                Demux::Wav(Default::default())
            } else if mp3::probe(&bytes) {
                Demux::Mp3(mp3::Demuxer::new())
            } else {
                return Err("unsupported container".into());
            };
            return self.push(&bytes, total, out);
        }
        match self {
            Demux::Webm(d) => d.push(data, out),
            Demux::Mp4(d) => d.push(data, out),
            Demux::Mp3(d) => d.push(data, total, out),
            Demux::Ogg(d) => d.push(data, out),
            Demux::Wav(d) => d.push(data, total, out),
            Demux::Unknown(_) => unreachable!(),
        }
    }

    pub fn reset_parser(&mut self) {
        match self {
            Demux::Webm(d) => d.reset_parser(),
            Demux::Mp4(d) => d.reset_parser(),
            Demux::Mp3(d) => d.reset_parser(),
            Demux::Ogg(d) => d.reset_parser(),
            Demux::Wav(d) => d.reset_parser(),
            Demux::Unknown(h) => h.clear(),
        }
    }

    pub fn tracks(&self) -> &[TrackInfo] {
        match self {
            Demux::Webm(d) => d.tracks(),
            Demux::Mp4(d) => d.tracks(),
            Demux::Mp3(d) => d.tracks(),
            Demux::Ogg(d) => d.tracks(),
            Demux::Wav(d) => d.tracks(),
            Demux::Unknown(_) => &[],
        }
    }

    /// Progressive download: where to continue from to play at `t_us`
    /// (only for containers with an index).
    pub fn seek(&mut self, t_us: i64) -> Option<u64> {
        match self {
            Demux::Mp4(d) => d.seek(t_us),
            Demux::Mp3(d) => d.seek(t_us),
            Demux::Wav(d) => d.seek(t_us),
            _ => None,
        }
    }

    /// The data now comes from file offset `off`.
    pub fn jumped(&mut self, off: u64) {
        if let Demux::Mp4(d) = self {
            d.jumped(off);
        }
    }
}
