// SPDX-License-Identifier: AGPL-3.0-or-later
#![cfg(feature = "webgpu")]
//! Needs a Vulkan driver; without one the tests pass unrun.
use raccoon_gfx::webgpu::Gpu;

fn device() -> Option<Gpu> {
    let mut g = Gpu::default();
    if g.adapter(false, false).is_none() {
        eprintln!("skipped: no adapter");
        return None;
    }
    g.device(1, "{}").unwrap();
    Some(g)
}

fn wait(g: &mut Gpu, n: u32) -> u8 {
    for _ in 0..3000 {
        match g.poll(1, n) {
            0 => std::thread::sleep(std::time::Duration::from_millis(1)),
            r => return r,
        }
    }
    0
}

#[test]
fn compute() {
    let Some(mut g) = device() else { return };
    let code = "@group(0) @binding(0) var<storage, read_write> v: array<u32>; @compute @workgroup_size(1) fn main(@builtin(global_invocation_id) i: vec3u) { v[i.x] *= 2u; }";
    // STORAGE | COPY_SRC | COPY_DST, MAP_READ | COPY_DST
    assert_eq!(g.make(1, 10, "buffer", r#"{"size":16,"usage":140}"#), "");
    assert_eq!(g.make(1, 11, "buffer", r#"{"size":16,"usage":9}"#), "");
    assert_eq!(g.make(1, 12, "shader", &serde_json::json!({ "code": code }).to_string()), "");
    assert_eq!(g.make(1, 13, "compute", r#"{"layout":"auto","compute":{"module":12}}"#), "");
    assert_eq!(g.make(1, 14, "autoLayout", r#"{"pipeline":13,"index":0}"#), "");
    assert_eq!(g.make(1, 15, "group", r#"{"layout":14,"entries":[{"binding":0,"resource":{"buffer":10}}]}"#), "");
    let data: Vec<u8> = [1u32, 2, 3, 4].iter().flat_map(|n| n.to_le_bytes()).collect();
    assert_eq!(g.write_buffer(1, 10, 0.0, &data), "");
    let commands = [3.0, 10.0, 13.0, 11.0, 0.0, 15.0, 0.0, 30.0, 4.0, 1.0, 1.0, 2.0, 40.0, 10.0, 0.0, 11.0, 0.0, 16.0];
    assert_eq!(g.record(1, 16, &commands, "[]"), "");
    assert_eq!(g.submit(1, &[16]), "");
    assert_eq!(g.map(1, 11, false, 0.0, 16.0, 100), "");
    assert_eq!(wait(&mut g, 100), 1);
    let mut out = [0u8; 16];
    assert!(g.read(11, 0.0, &mut out));
    assert_eq!(out.chunks(4).map(|c| c[0]).collect::<Vec<_>>(), [2, 4, 6, 8]);
}

#[test]
fn canvas() {
    let Some(mut g) = device() else { return };
    assert_eq!(g.configure(5, 1, r#"{"format":"bgra8unorm","alphaMode":"premultiplied"}"#), "");
    assert_eq!(g.current(5, 20, 70, 3), 20);
    assert_eq!(g.current(5, 21, 70, 3), 20, "one texture until it is shown");
    let pass = r#"[{"colorAttachments":[{"view":20,"loadOp":"clear","storeOp":"store","clearValue":[0.5,0,0.25,0.5]}]}]"#;
    assert_eq!(g.record(1, 22, &[1.0, 0.0, 2.0], pass), "");
    assert_eq!(g.submit(1, &[22]), "");
    let mut img = g.present(5);
    while img.is_none() && g.waiting(5) {
        std::thread::sleep(std::time::Duration::from_millis(1));
        img = g.present(5);
    }
    let img = img.unwrap();
    assert_eq!((img.width, img.height, img.pixels.len()), (70, 3, 840));
    let p = &img.pixels[836..];
    assert!(p[0] == 255 && p[1] == 0 && p[2].abs_diff(128) < 2 && p[3].abs_diff(128) < 2, "{p:?}");
}

/// Mistakes and nonsense give errors, not crashes.
#[test]
fn bad_input() {
    let Some(mut g) = device() else { return };
    assert!(g.make(1, 10, "buffer", r#"{"size":16,"usage":129}"#).starts_with("v:"));
    assert!(g.make(1, 11, "texture", r#"{"size":[1,1],"format":"nope","usage":4}"#).starts_with("t:"));
    assert!(g.make(1, 12, "nothing", "not json").starts_with("t:"));
    assert_eq!(g.make(1, 13, "buffer", r#"{"size":16,"usage":48}"#), "");
    let pass = r#"[{"colorAttachments":[]}]"#;
    // A vertex buffer range past the end, a missing pipeline, no end.
    assert!(g.record(1, 14, &[1.0, 0.0, 12.0, 0.0, 13.0, 8.0, 100.0], pass).starts_with("v:"));
    assert!(g.record(1, 14, &[1.0, 0.0, 10.0, 99.0], pass).starts_with("v:"));
    assert!(g.record(1, 14, &[3.0], "").starts_with("t:"));
    assert!(g.record(1, 14, &[11.0, f64::NAN, 1e300, 1e300], "").starts_with("t:"));
    assert!(g.submit(1, &[14]).starts_with("v:"));
    assert!(g.make(1, 15, "autoLayout", r#"{"pipeline":1,"index":4000000000}"#).starts_with("v:"));
    assert_eq!(g.poll(1, 12345), 2);
    assert!(!g.read(13, 0.0, &mut [0; 8]));
    g.destroy_device(1);
    assert!(g.make(1, 16, "sampler", "{}").starts_with("l:"));
}
