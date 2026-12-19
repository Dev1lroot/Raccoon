// SPDX-License-Identifier: AGPL-3.0-or-later
//! CPU rasterizer. Mirrors `shaders/common.frag.glsl` exactly; used for
//! headless rendering (screenshots, tests) and as a last-resort backend.

use crate::*;

pub struct SoftRenderer {
    pub width: u32,
    pub height: u32,
    /// RGBA8, straight alpha, row-major.
    pub pixels: Vec<u8>,
}

#[inline]
fn sd_round_box(p: (f32, f32), b: (f32, f32), r: [f32; 4]) -> f32 {
    let rr = if p.0 > 0.0 {
        if p.1 > 0.0 { r[2] } else { r[1] }
    } else if p.1 > 0.0 {
        r[3]
    } else {
        r[0]
    };
    let qx = p.0.abs() - b.0 + rr;
    let qy = p.1.abs() - b.1 + rr;
    let outside = (qx.max(0.0).powi(2) + qy.max(0.0).powi(2)).sqrt();
    qx.max(qy).min(0.0) + outside - rr
}

#[inline]
fn smoothstep(e0: f32, e1: f32, x: f32) -> f32 {
    let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn sample(atlas: &Atlas, u: f32, v: f32) -> [f32; 4] {
    let s = atlas.size as f32;
    let x = u * s - 0.5;
    let y = v * s - 0.5;
    let x0 = x.floor();
    let y0 = y.floor();
    let fx = x - x0;
    let fy = y - y0;
    let (x0, y0) = (x0 as i32, y0 as i32);
    let t00 = atlas.texel(x0, y0);
    let t10 = atlas.texel(x0 + 1, y0);
    let t01 = atlas.texel(x0, y0 + 1);
    let t11 = atlas.texel(x0 + 1, y0 + 1);
    let mut out = [0.0; 4];
    for k in 0..4 {
        let a = t00[k] as f32 * (1.0 - fx) + t10[k] as f32 * fx;
        let b = t01[k] as f32 * (1.0 - fx) + t11[k] as f32 * fx;
        out[k] = (a * (1.0 - fy) + b * fy) / 255.0;
    }
    out
}

/// Shade one pixel; returns straight-alpha RGBA or None (discard).
#[inline]
fn shade(inst: &Instance, local: (f32, f32), uv: (f32, f32), atlas: &Atlas) -> Option<[f32; 4]> {
    let mode = (inst.params[0] + 0.5) as i32;
    let half = (inst.rect[2] * 0.5, inst.rect[3] * 0.5);
    let d = sd_round_box(local, half, inst.radii);
    let mut mask = (0.5 - d).clamp(0.0, 1.0);
    let c = match mode {
        0 => {
            let blur = inst.params[1];
            if blur > 0.0 {
                let ds = sd_round_box(local, (half.0 - 2.0 * blur, half.1 - 2.0 * blur), inst.radii);
                mask = 1.0 - smoothstep(-blur, blur, ds);
            }
            if inst.extra[3] > 0.5 {
                let dh = sd_round_box((local.0 - inst.extra[0], local.1 - inst.extra[1]), uv, inst.radii);
                mask *= (0.5 + dh).clamp(0.0, 1.0);
            }
            [inst.color[0], inst.color[1], inst.color[2], inst.color[3] * mask]
        }
        1 => {
            let w = inst.params[1];
            let inner = ((half.0 - w).max(0.0), (half.1 - w).max(0.0));
            let ri = inst.radii.map(|r| (r - w).max(0.0));
            let di = sd_round_box(local, inner, ri);
            [inst.color[0], inst.color[1], inst.color[2], inst.color[3] * mask * (0.5 + di).clamp(0.0, 1.0)]
        }
        2 => {
            let a = sample(atlas, uv.0, uv.1)[3];
            [inst.color[0], inst.color[1], inst.color[2], inst.color[3] * a]
        }
        3 => {
            let t = sample(atlas, uv.0, uv.1);
            [t[0], t[1], t[2], t[3] * inst.color[3] * mask]
        }
        _ => {
            let dir = (inst.extra[0], inst.extra[1]);
            let l = (half.0 * dir.0).abs() + (half.1 * dir.1).abs();
            let t = (local.0 * dir.0 + local.1 * dir.1) / (2.0 * l).max(0.0001) + 0.5;
            let (t0, t1) = (inst.params[2], inst.params[3]);
            if (t < t0 && t0 > -0.5) || (t >= t1 && t1 < 1.5) {
                return None;
            }
            let lo = inst.params[1];
            let hi = inst.extra[3];
            let k = ((t - lo) / (hi - lo).max(0.0001)).clamp(0.0, 1.0);
            let mut g = [0.0; 4];
            for i in 0..4 {
                g[i] = inst.color[i] + (inst.color2[i] - inst.color[i]) * k;
            }
            [g[0], g[1], g[2], g[3] * mask]
        }
    };
    if c[3] <= 0.0 {
        None
    } else {
        Some(c)
    }
}

impl SoftRenderer {
    pub fn new(width: u32, height: u32) -> SoftRenderer {
        SoftRenderer { width, height, pixels: vec![0; (width * height * 4) as usize] }
    }

    pub fn save_png(&self, path: &std::path::Path) -> Result<(), String> {
        image::save_buffer(path, &self.pixels, self.width, self.height, image::ExtendedColorType::Rgba8)
            .map_err(|e| e.to_string())
    }

    fn draw(&mut self, frame: &Frame, atlas: &Atlas) {
        let clear = frame.clear.map(|c| (c * 255.0).round() as u8);
        for px in self.pixels.chunks_exact_mut(4) {
            px.copy_from_slice(&clear);
        }
        let (w, h) = (self.width as i32, self.height as i32);
        for b in &frame.batches {
            let sx0 = b.scissor[0].max(0);
            let sy0 = b.scissor[1].max(0);
            let sx1 = (b.scissor[0] + b.scissor[2]).min(w);
            let sy1 = (b.scissor[1] + b.scissor[3]).min(h);
            for inst in &frame.instances[b.start as usize..(b.start + b.count) as usize] {
                let r = inst.rect;
                if r[2] <= 0.0 || r[3] <= 0.0 {
                    continue;
                }
                let skew = inst.extra[2];
                // Rotation as in the vertex shader (sin, cos - 1, pivot).
                let c2 = inst.color2;
                let rotated = (inst.params[0] + 0.5) as i32 != 4 && (c2[0] != 0.0 || c2[1] != 0.0);
                let (sn, cs) = (c2[0], c2[1] + 1.0);
                let (bx0, by0, bx1, by1) = if rotated {
                    let mut b = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
                    for (qx, qy) in [(r[0], r[1]), (r[0] + r[2], r[1]), (r[0], r[1] + r[3]), (r[0] + r[2], r[1] + r[3])] {
                        let (dx, dy) = (qx - c2[2], qy - c2[3]);
                        let (x, y) = (c2[2] + cs * dx - sn * dy, c2[3] + sn * dx + cs * dy);
                        b = (b.0.min(x), b.1.min(y), b.2.max(x), b.3.max(y));
                    }
                    b
                } else {
                    (r[0], r[1], r[0] + r[2] + skew * r[3], r[1] + r[3])
                };
                let x0 = (bx0.floor() as i32).max(sx0);
                let y0 = (by0.floor() as i32).max(sy0);
                let x1 = (bx1.ceil() as i32).min(sx1);
                let y1 = (by1.ceil() as i32).min(sy1);
                for py in y0..y1 {
                    for px in x0..x1 {
                        // Pixel centre back in the quad's unrotated frame.
                        let (mut fx, mut fy) = (px as f32 + 0.5, py as f32 + 0.5);
                        if rotated {
                            let (dx, dy) = (fx - c2[2], fy - c2[3]);
                            fx = c2[2] + cs * dx + sn * dy;
                            fy = c2[3] - sn * dx + cs * dy;
                        }
                        let cy = (fy - r[1]) / r[3];
                        if !(0.0..=1.0).contains(&cy) {
                            continue;
                        }
                        let fx = fx - skew * (1.0 - cy) * r[3];
                        let cx = (fx - r[0]) / r[2];
                        if !(0.0..=1.0).contains(&cx) {
                            continue;
                        }
                        let local = (cx * r[2] - r[2] * 0.5, cy * r[3] - r[3] * 0.5);
                        let uv = (inst.uv[0] + (inst.uv[2] - inst.uv[0]) * cx, inst.uv[1] + (inst.uv[3] - inst.uv[1]) * cy);
                        let Some(c) = shade(inst, local, uv, atlas) else { continue };
                        let i = ((py * w + px) * 4) as usize;
                        let dst = &mut self.pixels[i..i + 4];
                        let a = c[3].clamp(0.0, 1.0);
                        for k in 0..3 {
                            let d = dst[k] as f32 / 255.0;
                            dst[k] = ((c[k] * a + d * (1.0 - a)) * 255.0).round().clamp(0.0, 255.0) as u8;
                        }
                        let da = dst[3] as f32 / 255.0;
                        dst[3] = ((a + da * (1.0 - a)) * 255.0).round() as u8;
                    }
                }
            }
        }
    }
}

impl Renderer for SoftRenderer {
    fn name(&self) -> &'static str {
        "software"
    }
    fn resize(&mut self, width: u32, height: u32) {
        self.width = width;
        self.height = height;
        self.pixels = vec![0; (width * height * 4) as usize];
    }
    fn render(&mut self, frame: &Frame, atlas: &mut Atlas) -> Result<(), String> {
        if frame.width != self.width || frame.height != self.height {
            self.resize(frame.width, frame.height);
        }
        self.draw(frame, atlas);
        atlas.dirty = None;
        Ok(())
    }
}
