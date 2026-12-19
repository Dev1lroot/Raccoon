// SPDX-License-Identifier: AGPL-3.0-or-later
//! `<video>` and `<audio>`: Media Source Extensions and plain files.
//!
//! Formats: WebM with VP8/VP9 video and Opus audio, the royalty-free set
//! that YouTube (and most sites) serve to browsers without H.264. Codecs
//! come from the system libraries (see [`libs`]) and are loaded only when a
//! page plays media.

pub mod libs;
pub mod player;
pub mod webm;

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use raccoon_engine::dom::NodeId;
use url::Url;

pub use player::{Feed, Limits, Player, Poll};

use player::{FrameSink, Shared, Source};

/// The media players of one document.
pub struct MediaHost {
    pub players: HashMap<u32, Entry>,
    next: u32,
    pub limits: Limits,
    frames: FrameSink,
    key_prefix: String,
}

pub struct Entry {
    pub node: NodeId,
    pub player: Player,
}

impl MediaHost {
    pub fn new(tab: u64, nav: u64, limits: Limits, frames: FrameSink) -> MediaHost {
        MediaHost {
            players: HashMap::new(),
            next: 1,
            limits,
            frames,
            key_prefix: format!("{}{tab}-{nav}-", raccoon_gfx::MEDIA_SCHEME),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.players.is_empty()
    }

    pub fn for_node(&self, node: NodeId) -> Option<u32> {
        self.players.iter().find(|(_, e)| e.node == node).map(|(k, _)| *k)
    }

    /// A player for `node`: MSE when `url` is None, else a download of `url`.
    pub fn create(&mut self, node: NodeId, url: Option<(Url, Option<Url>)>, visible: bool) -> u32 {
        if let Some(old) = self.for_node(node) {
            self.players.remove(&old);
        }
        let id = self.next;
        self.next += 1;
        let key: Arc<str> = Arc::from(format!("{}{id}", self.key_prefix));
        let mut player = Player::new(key, self.limits, self.frames.clone(), visible);
        if let Some((url, referrer)) = url {
            player.add_source(Feed::Both);
            spawn_download(player.shared.clone(), self.limits, url, referrer);
        }
        self.players.insert(id, Entry { node, player });
        id
    }

    pub fn get(&mut self, id: u32) -> Option<&mut Player> {
        self.players.get_mut(&id).map(|e| &mut e.player)
    }

    pub fn destroy(&mut self, id: u32) {
        self.players.remove(&id);
    }
}

/// `canPlayType` / `MediaSource.isTypeSupported`: "probably", "maybe" or "".
pub fn supports(ty: &str, limits: &Limits, mse: bool) -> &'static str {
    let mut parts = ty.split(';');
    let mime = parts.next().unwrap_or("").trim().to_ascii_lowercase();
    let (video, audio) = match mime.as_str() {
        "video/webm" => (true, true),
        "audio/webm" => (false, true),
        _ => return "",
    };
    let have = libs::available();
    let mut codecs: Option<String> = None;
    let (mut width, mut height, mut fps) = (0f64, 0f64, 0f64);
    // Parameters are validated (as players such as YouTube's expect), so
    // that sites trust the answers and skip formats above the limits.
    let num = |v: &str, max: f64| v.parse::<f64>().ok().filter(|n| n.is_finite() && *n >= 0.0 && *n <= max);
    for p in parts {
        let Some((k, v)) = p.split_once('=') else { continue };
        let v = v.trim().trim_matches('"').trim_matches('\'');
        let lv = v.to_ascii_lowercase();
        match k.trim().to_ascii_lowercase().as_str() {
            "codecs" => codecs = Some(lv),
            "width" => match num(v, 16384.0) {
                Some(n) => width = n,
                None => return "",
            },
            "height" => match num(v, 16384.0) {
                Some(n) => height = n,
                None => return "",
            },
            "framerate" => match num(v, 1000.0) {
                Some(n) => fps = n,
                None => return "",
            },
            "bitrate" => {
                if num(v, 1e9).is_none() {
                    return "";
                }
            }
            "channels" => {
                if num(v, 8.0).is_none() {
                    return "";
                }
            }
            // SDR only: HDR transfer functions need 10-bit decoding.
            "eotf" => {
                if lv != "bt709" {
                    return "";
                }
            }
            "cryptoblockformat" => {
                if lv != "subsample" {
                    return "";
                }
            }
            "decode-to-texture" => {
                if lv != "true" && lv != "false" {
                    return "";
                }
            }
            "experimental" => {
                if lv != "allowed" {
                    return "";
                }
            }
            _ => {}
        }
    }
    // Keep decoding within what the machine (render setting) can afford.
    // Height caps landscape video; for portrait video the width does.
    if height == 0.0 && width > 0.0 {
        height = width * 9.0 / 16.0;
    }
    if height.min(if width > 0.0 { width } else { height }) > limits.max_height as f64 {
        return "";
    }
    if fps > limits.max_fps as f64 + 1.0 {
        return "";
    }
    let Some(codecs) = codecs else {
        if mse {
            return if have.vpx || have.opus { "maybe" } else { "" };
        }
        return if (video && have.vpx) || have.opus { "maybe" } else { "" };
    };
    for c in codecs.split(',').map(str::trim).filter(|c| !c.is_empty()) {
        let ok = match c {
            "opus" => audio && have.opus,
            "vp8" | "vp8.0" => video && have.vpx,
            "vp9" | "vp9.0" => video && have.vpx,
            c if c.starts_with("vp09.") => {
                // vp09.PP.LL.DD: profile 0 (4:2:0), 8-bit only.
                let f: Vec<&str> = c.split('.').collect();
                video && have.vpx && f.get(1).map_or(true, |p| *p == "00") && f.get(3).map_or(true, |d| *d == "08")
            }
            _ => false,
        };
        if !ok {
            return "";
        }
    }
    "probably"
}

/// Download a file in ranges, pausing while enough is buffered ahead.
fn spawn_download(shared: Arc<Shared>, limits: Limits, url: Url, referrer: Option<Url>) {
    const CHUNK: u64 = 512 << 10;
    let _ = std::thread::Builder::new()
        .name("raccoon-media-dl".into())
        .stack_size(512 << 10)
        .spawn(move || {
            let mut src = Source {
                feed: Feed::Both,
                demux: webm::Demuxer::new(),
                offset: 0.0,
                got_init: false,
            };
            let mut offset = 0u64;
            let mut done = false;
            loop {
                {
                    let mut s = shared.lock();
                    loop {
                        if s.shutdown {
                            return;
                        }
                        if s.restart_download {
                            s.restart_download = false;
                            offset = 0;
                            done = false;
                            s.eos = false;
                            src.demux = webm::Demuxer::new();
                            break;
                        }
                        if done {
                            s = shared.cv.wait_timeout(s, Duration::from_millis(500)).unwrap_or_else(|e| e.into_inner()).0;
                            continue;
                        }
                        let now = s.now();
                        let ahead = s.buffered().iter().find(|r| now >= r.0 - 0.5 && now < r.1).map_or(0.0, |r| r.1 - now);
                        let bytes = s.video.as_ref().map_or(0, |t| t.bytes) + s.audio.as_ref().map_or(0, |t| t.bytes);
                        if s.awaiting_init == 0 && (ahead > 60.0 || (bytes > limits.video_bytes && ahead > 5.0)) {
                            s = shared.cv.wait_timeout(s, Duration::from_millis(500)).unwrap_or_else(|e| e.into_inner()).0;
                            continue;
                        }
                        break;
                    }
                }
                let req = raccoon_net::Request {
                    url: url.clone(),
                    method: "GET".into(),
                    headers: vec![("Range".into(), format!("bytes={}-{}", offset, offset + CHUNK - 1))],
                    body: None,
                    dest: raccoon_net::Dest::Empty,
                    referrer: referrer.clone(),
                };
                let resp = match raccoon_net::request(&req) {
                    Ok(r) if r.status == 206 || r.status == 200 => r,
                    Ok(r) => {
                        if r.status == 416 {
                            done = true;
                            finish(&shared);
                            continue;
                        }
                        shared.lock().error = Some((2, format!("HTTP {}", r.status)));
                        return;
                    }
                    Err(e) => {
                        shared.lock().error = Some((2, e));
                        return;
                    }
                };
                let whole = resp.status == 200;
                let body = if whole && offset > 0 {
                    // The server ignored the range: skip what we already have.
                    resp.body.get(offset as usize..).unwrap_or(&[]).to_vec()
                } else {
                    resp.body
                };
                if let Err(e) = player::feed(&shared, &limits, &mut src, &body) {
                    if e != "quota" {
                        shared.lock().error = Some((4, e));
                        return;
                    }
                }
                offset += body.len() as u64;
                if whole || (body.len() as u64) < CHUNK {
                    done = true;
                    finish(&shared);
                }
            }
        });
}

fn finish(shared: &Shared) {
    let mut s = shared.lock();
    s.eos = true;
    let end = s.buffered().last().map(|r| r.1).unwrap_or(0.0);
    if s.duration.is_nan() {
        s.duration = end;
    }
    drop(s);
    shared.cv.notify_all();
}
