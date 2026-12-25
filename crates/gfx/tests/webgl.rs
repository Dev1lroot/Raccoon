// SPDX-License-Identifier: AGPL-3.0-or-later
#![cfg(feature = "gl")]
//! Needs a working OpenGL ES driver; without one the tests pass unrun.
use raccoon_gfx::webgl::{op, Options, Pixels, WebGl};

const VS: &str = "attribute vec2 p; void main(){ gl_Position = vec4(p, 0.0, 1.0); }";
const FS: &str = "precision mediump float; uniform vec4 c; void main(){ gl_FragColor = c; }";

fn context(version: u8) -> Option<WebGl> {
    let o = Options { version, alpha: true, depth: true, stencil: false, antialias: true, premultiplied: true, preserve: false };
    WebGl::new(64, 64, o).map_err(|e| eprintln!("skipped: {e}")).ok()
}

/// The picture may take a moment to arrive.
fn shown(g: &mut WebGl) -> Option<raccoon_gfx::RgbaImage> {
    let mut img = g.present();
    for _ in 0..2000 {
        if img.is_some() || !g.waiting() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(1));
        img = g.present();
    }
    img
}

/// Names of `CALLS` with integer arguments.
fn call(g: &mut WebGl, n: &str, a: &[f64]) -> f64 {
    g.call(op(n).unwrap(), a)
}

fn program(g: &mut WebGl) -> u32 {
    let p = g.create("Pr", 0);
    for (kind, src) in [(0x8B31, VS), (0x8B30, FS)] {
        let s = g.create("Sh", kind);
        g.shader_source(s, src);
        call(g, "compileShader", &[s as f64]);
        assert_eq!(g.get("shader", s, 0x8B81, 0)[0], 1.0, "{}", g.text("shader", s, 0));
        call(g, "attachShader", &[p as f64, s as f64]);
    }
    call(g, "linkProgram", &[p as f64]);
    assert_eq!(g.get("program", p, 0x8B82, 0)[0], 1.0, "{}", g.text("program", p, 0));
    call(g, "useProgram", &[p as f64]);
    p
}

const ARRAY: f64 = 0x8892 as f64;
const ELEMENTS: f64 = 0x8893 as f64;
const FLOAT: f64 = 0x1406 as f64;
const USHORT: f64 = 0x1403 as f64;
const TEX: f64 = 0x0DE1 as f64;
const FB: f64 = 0x8D40 as f64;
const COLOR: f64 = 0x4000 as f64;

#[test]
fn triangle_and_bounds() {
    for version in [1, 2] {
        let Some(mut g) = context(version) else { return };
        let g = &mut g;
        let p = program(g);
        let c = g.locate("uniform", p, "c", 0);
        call(g, "uniform4f", &[c, 1.0, 0.0, 0.0, 1.0]);
        let b = g.create("Bu", 0) as f64;
        call(g, "bindBuffer", &[ARRAY, b]);
        // The upper left half.
        let v: Vec<u8> = [-1.0f32, -1.0, -1.0, 1.0, 1.0, 1.0].iter().flat_map(|v| v.to_ne_bytes()).collect();
        g.buffer_data(0x8892, Ok(&v), 0x88E4);
        let at = g.locate("attrib", p, "p", 0);
        call(g, "enableVertexAttribArray", &[at]);
        call(g, "vertexAttribPointer", &[at, 2.0, FLOAT, 0.0, 0.0, 0.0]);
        call(g, "clearColor", &[0.0, 0.0, 1.0, 1.0]);
        call(g, "clear", &[COLOR]);
        call(g, "drawArrays", &[4.0, 0.0, 3.0]);
        assert_eq!(g.get_error(), 0);
        let img = shown(g).unwrap();
        let px = |x: usize, y: usize| &img.pixels[(y * 64 + x) * 4..][..4];
        assert_eq!(px(5, 5), [255, 0, 0, 255], "top left is the triangle");
        assert_eq!(px(60, 60), [0, 0, 255, 255]);
        assert!(g.present().is_none(), "nothing new to show");
        // The drawing buffer was cleared after it was shown.
        assert_eq!(g.pixels().unwrap().pixels[..4], [0, 0, 0, 0]);

        // More vertices than there are.
        call(g, "drawArrays", &[4.0, 0.0, 4.0]);
        assert_eq!(g.get_error(), 0x502);
        // Indices from an address, then past the end of the buffer.
        call(g, "drawElements", &[4.0, 3.0, USHORT, 4096.0]);
        assert_eq!(g.get_error(), 0x502);
        let e = g.create("Bu", 0) as f64;
        call(g, "bindBuffer", &[ELEMENTS, e]);
        g.buffer_data(0x8893, Ok(&[0, 0, 1, 0, 2, 0]), 0x88E4);
        call(g, "drawElements", &[4.0, 3.0, USHORT, 0.0]);
        assert_eq!(g.get_error(), 0);
        call(g, "drawElements", &[4.0, 6.0, USHORT, 0.0]);
        assert_eq!(g.get_error(), 0x502);
        // Vertices from an address, and from a deleted buffer.
        call(g, "bindBuffer", &[ARRAY, 0.0]);
        call(g, "vertexAttribPointer", &[at, 2.0, FLOAT, 0.0, 0.0, 4096.0]);
        assert_eq!(g.get_error(), 0x502);
        g.delete("Bu", b as u32);
        call(g, "drawArrays", &[4.0, 0.0, 3.0]);
        assert_eq!(g.get_error(), 0x502);
        // Textures from too little data; reading into too little memory.
        let t = g.create("Te", 0) as f64;
        call(g, "bindTexture", &[TEX, t]);
        let a = [0x0DE1, 0, 0x1908, 8, 8, 0, 0x1908, 0x1401].map(|v| v as f64);
        g.tex_image(&a, false, false, Pixels::Bytes(&[0; 255]));
        assert_eq!(g.get_error(), 0x502);
        g.tex_image(&a, false, false, Pixels::Offset(64));
        assert_eq!(g.get_error(), 0x502);
        g.tex_image(&a, false, false, Pixels::Bytes(&[0; 256]));
        assert_eq!(g.get_error(), 0);
        g.read_pixels(&[0.0, 0.0, 8.0, 8.0, 0x1908 as f64, 0x1401 as f64], Ok(&mut [0; 255]));
        assert_eq!(g.get_error(), 0x502);
    }
}

#[test]
fn new_memory_is_zero() {
    let Some(mut g) = context(2) else { return };
    let g = &mut g;
    let fb = g.create("Fb", 0) as f64;
    call(g, "bindFramebuffer", &[FB, fb]);
    for storage in [false, true] {
        let t = g.create("Te", 0) as f64;
        call(g, "bindTexture", &[TEX, t]);
        if storage {
            call(g, "texStorage2D", &[TEX, 1.0, 0x8058 as f64, 128.0, 128.0]);
        } else {
            g.tex_image(&[0x0DE1, 0, 0x8058, 128, 128, 0, 0x1908, 0x1401].map(|v| v as f64), false, false, Pixels::None);
        }
        call(g, "framebufferTexture2D", &[FB, 0x8CE0 as f64, TEX, t, 0.0]);
        assert_eq!(call(g, "checkFramebufferStatus", &[FB]), 0x8CD5 as f64);
        let mut v = vec![7u8; 128 * 128 * 4];
        g.read_pixels(&[0.0, 0.0, 128.0, 128.0, 0x1908 as f64, 0x1401 as f64], Ok(&mut v));
        assert!(v.iter().all(|b| *b == 0));
        assert_eq!(g.get_error(), 0);
    }
}

#[test]
fn contexts_do_not_mix() {
    let (Some(mut a), Some(mut b)) = (context(1), context(2)) else { return };
    call(&mut a, "clearColor", &[1.0, 0.0, 0.0, 1.0]);
    call(&mut b, "clearColor", &[0.0, 1.0, 0.0, 1.0]);
    for g in [&mut a, &mut b] {
        call(g, "clear", &[COLOR]);
    }
    assert_eq!(a.pixels().unwrap().pixels[..4], [255, 0, 0, 255]);
    drop(a);
    assert_eq!(b.pixels().unwrap().pixels[..4], [0, 255, 0, 255]);
}
