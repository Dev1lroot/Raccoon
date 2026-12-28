// SPDX-License-Identifier: AGPL-3.0-or-later
//! Web Audio as a page uses it: what an offline context renders is compared
//! with what the specification says it has to be.

use std::sync::mpsc::{channel, Receiver};
use std::sync::Arc;
use std::time::{Duration, Instant};

use raccoon_app::content::{Cmd, ContentHandle, Mods, Update};
use raccoon_app::loader::{LoadEvent, Loader};
use raccoon_app::settings::Settings;
use raccoon_net::Url;

const PAGE: &str = r##"<!DOCTYPE html><title>start</title><body style="margin:0;height:300px"><script>
const out = [], ok = (n, c) => { if (!c) out.push(n); }, near = (a, b, e = 1e-3) => Math.abs(a - b) <= e;
const R = 48000, off = (len, ch = 1) => new OfflineAudioContext(ch, len, R);
const run = async (len, f, ch) => { const c = off(len, ch); f(c); return c.startRendering(); };
const throws = (f, name) => { try { f(); return false; } catch (e) { return e.name === name; } };
const peak = a => a.reduce((m, v) => Math.max(m, Math.abs(v)), 0);
(async () => {
  let b = await run(4800, c => { const o = new OscillatorNode(c, { frequency: 1000 }); o.connect(c.destination); o.start(); });
  let d = b.getChannelData(0); ok("sine", d.length === 4800 && [12, 100, 4799].every(i => near(d[i], Math.sin(2 * Math.PI * 1000 * i / R))));
  let ended = 0;
  b = await run(1000, c => { const s = new ConstantSourceNode(c, { offset: 0.5 }), g = c.createGain(); s.connect(g).connect(c.destination); g.gain.setValueAtTime(0, 0); g.gain.linearRampToValueAtTime(1, 500 / R); s.onended = () => ended++; s.start(100 / R); s.stop(800 / R); });
  d = b.getChannelData(0); ok("timing", d[99] === 0 && near(d[100], 0.1) && near(d[250], 0.25) && near(d[600], 0.5) && d[800] === 0); ok("ended", ended === 1);
  b = await run(600, c => { const buf = c.createBuffer(1, 4, R); buf.getChannelData(0).set([1, 2, 3, 4]); const s = c.createBufferSource(); s.buffer = buf; s.loop = true; s.loopStart = 1 / R; s.loopEnd = 3 / R; s.connect(c.destination); s.start(); });
  d = b.getChannelData(0); ok("loop " + d.slice(0, 7), [1, 2, 3, 2, 3, 2, 3].every((v, i) => near(d[i], v)));
  b = await run(256, c => { const buf = new AudioBuffer({ length: 8, sampleRate: R }); buf.copyToChannel(new Float32Array([0, 2, 4, 6, 8, 10, 12, 14]), 0); const s = c.createBufferSource(); s.buffer = buf; s.playbackRate.value = 0.5; s.connect(c.destination); s.start(0, 2 / R); });
  d = b.getChannelData(0); ok("rate " + d.slice(0, 5), [4, 5, 6, 7, 8].every((v, i) => near(d[i], v)));
  b = await run(2000, c => { const s = c.createConstantSource(), dl = c.createDelay(), g = c.createGain(); g.gain.value = 0.5; dl.delayTime.value = 200 / R; s.connect(dl); dl.connect(g).connect(dl); dl.connect(c.destination); s.start(); s.stop(1 / R); });
  d = b.getChannelData(0); ok("feedback", near(d[200], 1) && near(d[400], 0.5) && near(d[600], 0.25) && d[300] === 0);
  b = await run(300, c => { const s = c.createConstantSource(), g = c.createGain(), h = c.createGain(); s.connect(g).connect(h).connect(g); h.connect(c.destination); s.start(); });
  ok("loop without delay is mute", peak(b.getChannelData(0)) === 0);
  const tone = async (f, type, at) => { const r = await run(9600, c => { const o = new OscillatorNode(c, { frequency: f }), q = new BiquadFilterNode(c, { type, frequency: at }); o.connect(q).connect(c.destination); o.start(); }); return peak(r.getChannelData(0).subarray(4800)); };
  ok("lowpass", (await tone(5000, "lowpass", 500)) < 0.02 && near(await tone(100, "lowpass", 5000), 1, 0.02));
  ok("highpass", (await tone(50, "highpass", 5000)) < 0.01);
  { const c = off(1), q = new BiquadFilterNode(c, { type: "peaking", frequency: 1000, gain: 12 }), m = new Float32Array(2), p = new Float32Array(2); q.getFrequencyResponse(new Float32Array([1000, 20]), m, p); ok("response", near(m[0], 10 ** (12 / 20), 0.01) && near(m[1], 1, 0.01)); }
  b = await run(9600, c => { const o = new OscillatorNode(c, { type: "square", frequency: 200 }), i = new IIRFilterNode(c, { feedforward: [0.5, 0.5], feedback: [1] }); o.connect(i).connect(c.destination); o.start(); });
  ok("iir", near(b.getChannelData(0)[60], 0.85, 0.05));
  b = await run(256, c => { const s = c.createConstantSource(), p = new StereoPannerNode(c, { pan: 1 }); s.connect(p).connect(c.destination); s.start(); }, 2);
  ok("pan", near(b.getChannelData(0)[9], 0) && near(b.getChannelData(1)[9], 1));
  b = await run(256, c => { const s = c.createConstantSource(), p = new PannerNode(c, { positionX: -10 }); s.connect(p).connect(c.destination); s.start(); }, 2);
  ok("3d", near(b.getChannelData(0)[9], 0.1) && near(b.getChannelData(1)[9], 0));
  b = await run(256, c => { const m = new ChannelMergerNode(c, { numberOfInputs: 2 }), sp = c.createChannelSplitter(2); [2, 3].forEach((v, i) => { const s = new ConstantSourceNode(c, { offset: v }); s.connect(m, 0, i); s.start(); }); m.connect(sp); const x = c.createChannelMerger(2); sp.connect(x, 0, 1); sp.connect(x, 1, 0); x.connect(c.destination); }, 2);
  ok("split and merge", b.getChannelData(0)[5] === 3 && b.getChannelData(1)[5] === 2);
  b = await run(6000, c => { const ir = c.createBuffer(1, 3000, R); ir.getChannelData(0)[10] = 1; ir.getChannelData(0)[2500] = 0.5; const v = new ConvolverNode(c, { buffer: ir, disableNormalization: true }), s = c.createConstantSource(); s.connect(v).connect(c.destination); s.start(); s.stop(1 / R); });
  d = b.getChannelData(0); ok("convolver", near(d[10], 1) && near(d[2500], 0.5) && near(d[2501], 0));
  b = await run(48000, c => { const o = c.createOscillator(), k = c.createDynamicsCompressor(); k.knee.value = 0; o.connect(k).connect(c.destination); o.start(); });
  { const p = peak(b.getChannelData(0).subarray(24000)), full = 10 ** ((-24 + 24 / 12) / 20); ok("compressor " + p, p > full && p < 0.75); }
  b = await run(128, c => { const s = new ConstantSourceNode(c, { offset: 0.5 }), w = new WaveShaperNode(c, { curve: new Float32Array([-1, 0, 5]) }); s.connect(w).connect(c.destination); s.start(); });
  ok("shaper", near(b.getChannelData(0)[0], 2.5));
  { const c = off(8192), o = new OscillatorNode(c, { frequency: 48000 / 2048 * 100 }), a = new AnalyserNode(c, { smoothingTimeConstant: 0 }); o.connect(a).connect(c.destination); o.start(); await c.startRendering().then(() => 0); const f = new Float32Array(1024); ok("analyser size", a.frequencyBinCount === 1024); }
  { const c = off(1280), log = []; c.suspend(256 / R).then(() => { log.push(Math.round(c.currentTime * R), c.state); const s = c.createConstantSource(); s.connect(c.destination); s.start(); c.resume(); }); d = (await c.startRendering()).getChannelData(0); ok("suspend " + log, log.join() === "256,suspended" && d[255] === 0 && d[256] === 1); }
  b = await run(1024, c => { const s = c.createConstantSource(), p = c.createScriptProcessor(256, 1, 1); p.onaudioprocess = e => { const x = e.inputBuffer.getChannelData(0), y = e.outputBuffer.getChannelData(0); for (let i = 0; i < x.length; i++) y[i] = x[i] * 3; }; s.connect(p).connect(c.destination); s.start(); });
  ok("script", b.getChannelData(0)[255] === 0 && b.getChannelData(0)[256] === 3 && b.getChannelData(0)[1023] === 3);
  { const c = off(512); const code = "class P extends AudioWorkletProcessor { static get parameterDescriptors() { return [{ name: 'k', defaultValue: 2 }]; } constructor(o) { super(); this.a = o.processorOptions.a; this.port.postMessage('hi ' + sampleRate); } process(i, o, p) { for (let n = 0; n < 128; n++) o[0][0][n] = (i[0][0] ? i[0][0][n] : 0) * p.k[0] + this.a; return true; } } registerProcessor('p', P);";
    await c.audioWorklet.addModule(URL.createObjectURL(new Blob([code], { type: "text/javascript" })));
    const n = new AudioWorkletNode(c, "p", { processorOptions: { a: 1 }, parameterData: { k: 4 } }), s = c.createConstantSource(); const hi = new Promise(r => n.port.onmessage = e => r(e.data)); s.connect(n).connect(c.destination); s.start();
    d = (await c.startRendering()).getChannelData(0); ok("worklet " + d[0], d[0] === 5 && d[511] === 5); ok("worklet port", (await hi) === "hi 48000"); }
  { // A WAV file: 16 bit, 24 kHz, stereo; resampled to the context's rate.
    const n = 2400, v = new DataView(new ArrayBuffer(44 + n * 4)), t = (o, s) => [...s].forEach((c, i) => v.setUint8(o + i, c.charCodeAt(0)));
    t(0, "RIFF"); v.setUint32(4, 36 + n * 4, true); t(8, "WAVEfmt "); v.setUint32(16, 16, true); v.setUint16(20, 1, true); v.setUint16(22, 2, true); v.setUint32(24, 24000, true); v.setUint32(28, 96000, true); v.setUint16(32, 4, true); v.setUint16(34, 16, true); t(36, "data"); v.setUint32(40, n * 4, true);
    for (let i = 0; i < n; i++) { v.setInt16(44 + i * 4, 16384 * Math.sin(2 * Math.PI * 500 * i / 24000), true); v.setInt16(46 + i * 4, 8192, true); }
    const c = off(1), a = await c.decodeAudioData(v.buffer); d = a.getChannelData(0);
    ok("wav", a.numberOfChannels === 2 && a.length === 4800 && v.buffer.byteLength === 0 && near(d[2412], 0.5 * Math.sin(2 * Math.PI * 500 * 2412 / R), 0.01) && near(a.getChannelData(1)[2400], 0.25, 0.01));
    ok("not a sound", await c.decodeAudioData(new ArrayBuffer(100)).then(() => false, e => e.name === "EncodingError")); }
  { const c = off(1), o = c.createOscillator(); ok("errors", throws(() => o.stop(), "InvalidStateError") && throws(() => new AudioNode(), "TypeError") && throws(() => o.connect(off(1).destination), "InvalidAccessError") && throws(() => c.createDelay(500), "NotSupportedError"));
    ok("defaults", o.frequency.value === 440 && o.frequency.maxValue === 24000 && String(o) === "[object OscillatorNode]" && c.createDynamicsCompressor().attack.value === Math.fround(0.003)); }
  for (const [name, url] of FILES) { const c = off(1), a = await c.decodeAudioData(await (await fetch(url)).arrayBuffer()); d = a.getChannelData(0); const n = d.length, mid = d.subarray(n / 4, n / 2); let x = 0; for (let i = 1; i < mid.length; i++) if (mid[i - 1] < 0 && mid[i] >= 0) x++; ok(name + " " + a.duration + " " + x * R / mid.length, near(a.duration, 1, 0.08) && near(x * R / mid.length, 440, 6)); }
  // Live: nothing runs before the first click.
  const live = new AudioContext(), s = live.createConstantSource(); s.connect(live.destination); ok("waits", live.state === "suspended" && live.currentTime === 0);
  s.onended = async () => {
    const t = live.currentTime;
    if (FILES.length) {
      // An <audio> element, heard only through the graph.
      const el = new Audio(), m = live.createMediaElementSource(el), a = live.createAnalyser(), v = new Uint8Array(1024);
      m.connect(a).connect(live.destination); el.src = URL.createObjectURL(await (await fetch(FILES[0][1])).blob()); await el.play();
      let best = 0;
      for (let i = 0; i < 40 && !best; i++) { await new Promise(r => setTimeout(r, 25)); a.getByteFrequencyData(v); if (Math.max(...v) > 100) best = v.indexOf(Math.max(...v)) * R / 2048; }
      ok("element " + best, near(best, 440, 30));
    }
    await live.close(); document.title = out.length ? "failed: " + out.join("; ") : "ended " + live.state + " " + (t >= 0.2 && t < 1); };
  s.start(0); s.stop(0.2);
  document.title = out.length ? "failed: " + out.join("; ") : "ready";
})().catch(e => { document.title = "threw " + e + " " + e.stack + " after " + out.join("; "); });
</script>"##;

enum Ev {
    Load(LoadEvent),
    Up(Update),
}

/// A second of 440 Hz in the formats ffmpeg can write here, as data URLs.
fn files() -> String {
    use base64::Engine;
    let mut list = Vec::new();
    let caps = raccoon_app::media::libs::av_caps();
    let have = raccoon_app::media::libs::available();
    for (name, args, on) in [
        ("opus", &["-c:a", "libopus", "-f", "ogg"][..], have.opus),
        ("vorbis", &["-c:a", "libvorbis", "-f", "ogg"], caps.vorbis),
        ("oggflac", &["-c:a", "flac", "-f", "ogg"], caps.flac),
        ("mp3", &["-c:a", "libmp3lame", "-f", "mp3"], caps.mp3),
        ("webm", &["-c:a", "libopus", "-f", "webm"], have.opus),
    ] {
        if !on {
            continue;
        }
        let r = std::process::Command::new("ffmpeg").args(["-loglevel", "error", "-f", "lavfi", "-i", "sine=f=440:r=44100:d=1"]).args(args).arg("-").output();
        if let Ok(r) = r.as_ref().map(|r| &r.stdout).map_err(|_| ()) {
            if r.len() > 100 {
                list.push(format!("[\"{name}\", \"data:audio/x;base64,{}\"]", base64::engine::general_purpose::STANDARD.encode(r)));
            }
        }
    }
    eprintln!("{} file formats", list.len());
    format!("[{}]", list.join(","))
}

#[test]
fn a_page_makes_sound() {
    // RACCOON_TEST_AUDIO=1 plays (try RACCOON_AUDIO_DEVICE=null).
    if std::env::var_os("RACCOON_TEST_AUDIO").is_none() {
        std::env::set_var("RACCOON_NO_AUDIO", "1");
    }
    let (tx, rx): (_, Receiver<Ev>) = channel();
    let tx2 = tx.clone();
    let loader = Arc::new(Loader::new(2, Arc::new(move |e| drop(tx.send(Ev::Load(e))))));
    let content = ContentHandle::spawn(1, loader, Settings::default(), Arc::new(move |_, u| drop(tx2.send(Ev::Up(u)))), true, false);
    content.send(Cmd::Viewport { w: 800.0, h: 600.0 });
    content.send(Cmd::LoadHtml { nav: 1, url: Url::parse("https://audio.test/").unwrap(), html: PAGE.replace("FILES", &files()) });
    let mut last = String::new();
    let end = Instant::now() + Duration::from_secs(15);
    while let Some(left) = end.checked_duration_since(Instant::now()) {
        match rx.recv_timeout(left) {
            Ok(Ev::Load(e)) => content.send(Cmd::Load(e)),
            Ok(Ev::Up(Update::Title(t))) => {
                last = t;
                if last == "ready" {
                    content.send(Cmd::MouseDown { x: 50.0, y: 50.0, button: 0, mods: Mods::default() });
                    content.send(Cmd::Click { x: 50.0, y: 50.0, button: 0, mods: Mods::default() });
                } else if last != "start" {
                    break;
                }
            }
            Ok(_) => {}
            Err(_) => break,
        }
    }
    assert_eq!(last, "ended closed true");
}
