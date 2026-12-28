// SPDX-License-Identifier: AGPL-3.0-or-later
//! `decodeAudioData`: a whole sound file, decoded and resampled.

use super::{dsp, graph::Sound};
use crate::media::avdec::AvDecoder;
use crate::media::demux::Demux;
use crate::media::player::{AudioDec, Codec, OpusDecoder};
use crate::media::webm::{Event, Kind};
use crate::media::{libs, ogg};

/// Longest sound decoded: 20 minutes of stereo at 48 kHz.
const MAX_SAMPLES: usize = 48000 * 60 * 20 * 2;

pub fn decode(file: &[u8], rate: f32) -> Result<Sound, String> {
    let mut demux = Demux::new();
    let mut events = Vec::new();
    let total = Some(file.len() as u64);
    let mut at = 0usize;
    // An index at the end of the file sends the parser there and back.
    for _ in 0..8 {
        let from = events.len();
        demux.push(file.get(at..).unwrap_or(&[]), total, &mut events)?;
        match events[from..].iter().find_map(|e| if let Event::Jump(o) = e { Some(*o as usize) } else { None }) {
            Some(o) => at = o,
            None => break,
        }
    }
    let track = demux.tracks().iter().find(|t| t.kind == Kind::Audio).ok_or("no sound in the file")?.clone();
    let libs = libs::load();
    let mut skip = 0;
    let mut dec = match Codec::from_name(&track.codec) {
        Codec::Opus => {
            if let Some(b) = track.private.get(10..12) {
                skip = u16::from_le_bytes([b[0], b[1]]) as usize;
            }
            AudioDec::Opus(OpusDecoder::new(&libs, track.channels)?)
        }
        Codec::Av(name) => AudioDec::Av(AvDecoder::new(name, &track.private, true, 1)?),
        Codec::Pcm => AudioDec::Pcm(track.private.clone()),
        _ => return Err(format!("unsupported codec {}", track.codec)),
    };
    let plain = matches!(dec, AudioDec::Pcm(_));
    let ch = if plain { track.channels as usize } else { track.channels.clamp(1, 2) as usize };
    let (mut all, mut buf) = (Vec::new(), Vec::new());
    let mut from = track.rate as u32;
    for e in &events {
        let Event::Frame(f) = e else { continue };
        if f.track != track.number {
            continue;
        }
        if plain {
            ogg::pcm(&track.private, &f.data, 0, &mut all);
        } else {
            let (_, r) = dec.decode(&f.data, track.channels as usize, ch, &mut buf);
            if r > 0 {
                from = r;
            }
            all.extend_from_slice(&buf);
        }
        if all.len() > MAX_SAMPLES {
            return Err("the sound is too long".into());
        }
    }
    all.drain(..(skip * ch).min(all.len()));
    if all.is_empty() || from == 0 {
        return Err("the sound cannot be decoded".into());
    }
    let channels = (0..ch)
        .map(|c| {
            let one: Vec<f32> = all[c..].iter().step_by(ch).copied().collect();
            dsp::resample(&one, from as f64, rate as f64)
        })
        .collect();
    Ok(Sound { rate, channels })
}
