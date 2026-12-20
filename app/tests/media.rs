// SPDX-License-Identifier: AGPL-3.0-or-later
//! Playback through the real codecs: a VP9 + Opus WebM made with ffmpeg is
//! appended (as MSE would) and played to the end. Skipped when ffmpeg or the
//! codec libraries are missing.

use std::path::PathBuf;
use std::process::Command;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use raccoon_app::media::{self, Feed, Limits, Player};
use raccoon_gfx::RgbaImage;

fn make_webm(name: &str, video: &str, size: &str) -> Option<PathBuf> {
    let dir = std::env::temp_dir().join(format!("raccoon-media-test-{}", std::process::id()));
    std::fs::create_dir_all(&dir).ok()?;
    let out = dir.join(name);
    let ok = Command::new("ffmpeg")
        .args(["-hide_banner", "-loglevel", "error", "-y", "-f", "lavfi", "-i"])
        .arg(format!("color=c=0xFF0000:s={size}:r=25:d=2"))
        .args([
            "-f",
            "lavfi",
            "-i",
            "anullsrc=r=48000:cl=stereo",
            "-t",
            "2",
            "-c:v",
            video,
            "-b:v",
            "200k",
            "-c:a",
            "libopus",
            "-b:a",
            "48k",
        ])
        .arg(&out)
        .status()
        .ok()?
        .success();
    ok.then_some(out)
}

const LIMITS: Limits = Limits {
    max_height: 720,
    max_fps: 30,
    display_fps: 30,
    video_bytes: 8 << 20,
    audio_bytes: 1 << 20,
    frame_edge: 640,
};

fn play(path: &PathBuf, chunk: usize) -> (Vec<&'static str>, Vec<Arc<RgbaImage>>, (u32, u32)) {
    let frames: Arc<Mutex<Vec<Arc<RgbaImage>>>> = Arc::new(Mutex::new(Vec::new()));
    let f2 = frames.clone();
    let mut p = Player::new(
        Arc::from("raccoon-media:test"),
        LIMITS,
        Arc::new(move |_k, img| f2.lock().unwrap().push(img)),
        true,
    );
    let v = p.add_source(Feed::Video);
    let a = p.add_source(Feed::Audio);
    let data = std::fs::read(path).unwrap();
    // Both source buffers get the whole file; each keeps its own track.
    for c in data.chunks(chunk) {
        p.append(v, c).unwrap();
        p.append(a, c).unwrap();
    }
    p.end_of_stream();
    p.set_target(320, 180, true);
    p.play();
    let mut events = Vec::new();
    let start = Instant::now();
    let mut size = (0, 0);
    while start.elapsed() < Duration::from_secs(8) {
        let poll = p.poll();
        size = poll.size;
        events.extend(poll.events);
        if events.contains(&"ended") {
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    let f = frames.lock().unwrap().clone();
    (events, f, size)
}

#[test]
fn vp9_opus_plays_to_the_end() {
    // RACCOON_TEST_AUDIO=1 plays through ALSA (try RACCOON_AUDIO_DEVICE=null).
    if std::env::var_os("RACCOON_TEST_AUDIO").is_none() {
        std::env::set_var("RACCOON_NO_AUDIO", "1");
    }
    let have = media::libs::available();
    if !have.vpx || !have.opus {
        eprintln!("skipping: libvpx/libopus not installed");
        return;
    }
    let Some(path) = make_webm("red.webm", "libvpx-vp9", "320x180") else {
        eprintln!("skipping: ffmpeg cannot encode VP9/Opus");
        return;
    };
    let t0 = Instant::now();
    let (events, frames, size) = play(&path, 4096);
    let took = t0.elapsed();
    eprintln!("events: {events:?}; {} frames in {took:?}", frames.len());
    assert!(took >= Duration::from_millis(1800), "a 2 s clip played in {took:?}");
    for want in ["loadedmetadata", "loadeddata", "canplay", "playing", "timeupdate", "ended"] {
        assert!(events.contains(&want), "missing {want} in {events:?}");
    }
    assert_eq!(size, (320, 180));
    assert!(frames.len() >= 20, "only {} frames shown", frames.len());
    // The picture is red.
    let f = &frames[frames.len() / 2];
    let i = ((f.height / 2 * f.width + f.width / 2) * 4) as usize;
    let px = &f.pixels[i..i + 3];
    assert!(px[0] > 200 && px[1] < 60 && px[2] < 60, "pixel {px:?}");
    let _ = std::fs::remove_dir_all(path.parent().unwrap());
}

#[test]
fn mime_support_follows_limits() {
    let have = media::libs::available();
    if !have.vpx || !have.opus {
        return;
    }
    assert_eq!(media::supports("video/webm; codecs=\"vp9\"", &LIMITS, true), "probably");
    assert_eq!(media::supports("video/webm; codecs=\"vp09.00.51.08\"", &LIMITS, true), "probably");
    assert_eq!(media::supports("video/webm; codecs=\"vp09.02.51.10\"", &LIMITS, true), "");
    assert_eq!(media::supports("audio/webm; codecs=\"opus\"", &LIMITS, true), "probably");
    // H.264 comes from the system's libavcodec when there is one.
    let h264 = if media::libs::av_caps().h264 { "probably" } else { "" };
    assert_eq!(media::supports("video/mp4; codecs=\"avc1.42E01E\"", &LIMITS, true), h264);
    assert_eq!(media::supports("video/mp4; codecs=\"avc1.42E01E, mp4a.40.2\"", &LIMITS, true), h264);
    assert_eq!(media::supports("video/webm; codecs=\"av01.0.05M.08\"", &LIMITS, true), "");
    assert_eq!(media::supports("video/webm; codecs=\"vp9\"; width=1920; height=1080", &LIMITS, true), "");
    assert_eq!(
        media::supports("video/webm; codecs=\"vp9\"; width=1280; height=720; framerate=60", &LIMITS, true),
        ""
    );
}
