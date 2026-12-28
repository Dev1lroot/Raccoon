// SPDX-License-Identifier: AGPL-3.0-or-later
//! Signal processing used by the nodes in graph.rs: FFT, convolution,
//! filters, wavetables, resampling.

use std::f64::consts::PI;
use std::sync::{Arc, OnceLock};

/// A complex FFT of a fixed power of two.
pub struct Fft {
    n: usize,
    twiddle: Vec<(f32, f32)>,
}

impl Fft {
    pub fn new(n: usize) -> Fft {
        assert!(n.is_power_of_two());
        let twiddle = (0..n / 2).map(|i| (-2.0 * PI * i as f64 / n as f64).sin_cos()).map(|(s, c)| (c as f32, s as f32)).collect();
        Fft { n, twiddle }
    }

    pub fn forward(&self, re: &mut [f32], im: &mut [f32]) {
        let n = self.n;
        let (re, im) = (&mut re[..n], &mut im[..n]);
        let mut j = 0;
        for i in 1..n {
            let mut bit = n >> 1;
            while j & bit != 0 {
                j ^= bit;
                bit >>= 1;
            }
            j |= bit;
            if i < j {
                re.swap(i, j);
                im.swap(i, j);
            }
        }
        let mut len = 2;
        while len <= n {
            let (half, step) = (len / 2, n / len);
            for start in (0..n).step_by(len) {
                for k in 0..half {
                    let (wr, wi) = self.twiddle[k * step];
                    let (a, b) = (start + k, start + k + half);
                    let (xr, xi) = (re[b] * wr - im[b] * wi, re[b] * wi + im[b] * wr);
                    re[b] = re[a] - xr;
                    im[b] = im[a] - xi;
                    re[a] += xr;
                    im[a] += xi;
                }
            }
            len *= 2;
        }
    }

    /// Unscaled: a round trip multiplies by the size.
    pub fn inverse(&self, re: &mut [f32], im: &mut [f32]) {
        self.forward(im, re);
    }
}

/// Convolution with a part of an impulse response, in blocks of `b`.
struct Blocks {
    b: usize,
    fft: Fft,
    /// Spectra (first b+1 bins) of the response's pieces, then of the last inputs.
    ir: Vec<(Vec<f32>, Vec<f32>)>,
    hist: Vec<(Vec<f32>, Vec<f32>)>,
    at: usize,
    input: Vec<f32>,
    fill: usize,
    output: Vec<f32>,
    work: (Vec<f32>, Vec<f32>),
}

impl Blocks {
    fn new(ir: &[f32], b: usize, gain: f32) -> Blocks {
        let fft = Fft::new(2 * b);
        let parts: Vec<_> = ir
            .chunks(b)
            .map(|c| {
                let (mut re, mut im) = (vec![0.0; 2 * b], vec![0.0; 2 * b]);
                re.iter_mut().zip(c).for_each(|(r, v)| *r = v * gain / (2 * b) as f32);
                fft.forward(&mut re, &mut im);
                re.truncate(b + 1);
                im.truncate(b + 1);
                (re, im)
            })
            .collect();
        Blocks {
            b,
            hist: vec![(vec![0.0; b + 1], vec![0.0; b + 1]); parts.len()],
            ir: parts,
            fft,
            at: 0,
            input: vec![0.0; 2 * b],
            fill: 0,
            output: vec![0.0; b],
            work: (vec![0.0; 2 * b], vec![0.0; 2 * b]),
        }
    }

    /// The newest block of input is complete: compute its output.
    fn run(&mut self) {
        let (b, n) = (self.b, self.ir.len());
        let (re, im) = (&mut self.work.0, &mut self.work.1);
        re.copy_from_slice(&self.input);
        im.fill(0.0);
        self.fft.forward(re, im);
        self.at = (self.at + n - 1) % n;
        self.hist[self.at].0.copy_from_slice(&re[..=b]);
        self.hist[self.at].1.copy_from_slice(&im[..=b]);
        re.fill(0.0);
        im.fill(0.0);
        for (i, (hr, hi)) in self.ir.iter().enumerate() {
            let (xr, xi) = &self.hist[(self.at + i) % n];
            for k in 0..=b {
                re[k] += xr[k] * hr[k] - xi[k] * hi[k];
                im[k] += xr[k] * hi[k] + xi[k] * hr[k];
            }
        }
        for k in 1..b {
            re[2 * b - k] = re[k];
            im[2 * b - k] = -im[k];
        }
        self.fft.inverse(re, im);
        self.output.copy_from_slice(&re[b..]);
        self.input.copy_within(b.., 0);
    }
}

/// Convolution without added delay: small blocks for the start of the
/// response, large (cheap) ones for the rest.
pub struct Convolver {
    head: Blocks,
    tail: Option<Blocks>,
}

const HEAD: usize = 128;
const TAIL: usize = 2048;

impl Convolver {
    pub fn new(ir: &[f32], gain: f32) -> Convolver {
        Convolver {
            head: Blocks::new(if ir.is_empty() { &[0.0] } else { &ir[..ir.len().min(TAIL)] }, HEAD, gain),
            tail: ir.get(TAIL..).filter(|t| !t.is_empty()).map(|t| Blocks::new(t, TAIL, gain)),
        }
    }

    /// Adds the convolution of `x` (128 samples) to `out`.
    pub fn process(&mut self, x: &[f32], out: &mut [f32]) {
        let h = &mut self.head;
        h.input[HEAD..].copy_from_slice(x);
        h.run();
        out.iter_mut().zip(&h.output).for_each(|(o, v)| *o += v);
        if let Some(t) = &mut self.tail {
            out.iter_mut().zip(&t.output[t.fill..]).for_each(|(o, v)| *o += v);
            t.input[TAIL + t.fill..TAIL + t.fill + HEAD].copy_from_slice(x);
            t.fill += HEAD;
            if t.fill == TAIL {
                t.fill = 0;
                t.run();
            }
        }
    }
}

/// The scale the specification asks for when `normalize` is set.
pub fn ir_gain(channels: &[Vec<f32>], rate: f32) -> f32 {
    let n: usize = channels.iter().map(Vec::len).sum();
    let power: f64 = channels.iter().flatten().map(|v| (*v as f64) * (*v as f64)).sum();
    let rms = (power / n.max(1) as f64).sqrt();
    let rms = if rms.is_finite() && rms >= 0.000125 { rms } else { 0.000125 };
    let g = 1.0 / rms * 0.00125 * (44100.0 / rate as f64);
    (if channels.len() == 4 { g * 0.5 } else { g }) as f32
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Filter {
    Lowpass,
    Highpass,
    Bandpass,
    Lowshelf,
    Highshelf,
    Peaking,
    Notch,
    Allpass,
}

pub const FILTERS: [Filter; 8] = [Filter::Lowpass, Filter::Highpass, Filter::Bandpass, Filter::Lowshelf, Filter::Highshelf, Filter::Peaking, Filter::Notch, Filter::Allpass];

/// b0 b1 b2 a1 a2, normalised by a0 (the specification's formulas).
pub fn biquad(kind: Filter, f0: f64, q: f64, gain: f64, rate: f64) -> [f64; 5] {
    let w = 2.0 * PI * (f0 / rate).clamp(0.0, 0.5);
    let (s, c) = w.sin_cos();
    let a = 10f64.powf(gain / 40.0);
    let aq = s / (2.0 * q);
    let aqdb = s / (2.0 * 10f64.powf(q / 20.0));
    let ash = s / 2.0 * 2f64.sqrt();
    let r = 2.0 * a.sqrt() * ash;
    // Q = 0 where it divides: the limits of the formulas.
    let flat = |g: f64| [g, 0.0, 0.0, 0.0, 0.0];
    if q <= 0.0 {
        match kind {
            Filter::Bandpass => return flat(1.0),
            Filter::Peaking => return flat(a * a),
            Filter::Notch => return flat(0.0),
            Filter::Allpass => return flat(-1.0),
            _ => {}
        }
    }
    let (b0, b1, b2, a0, a1, a2) = match kind {
        Filter::Lowpass => ((1.0 - c) / 2.0, 1.0 - c, (1.0 - c) / 2.0, 1.0 + aqdb, -2.0 * c, 1.0 - aqdb),
        Filter::Highpass => ((1.0 + c) / 2.0, -(1.0 + c), (1.0 + c) / 2.0, 1.0 + aqdb, -2.0 * c, 1.0 - aqdb),
        Filter::Bandpass => (aq, 0.0, -aq, 1.0 + aq, -2.0 * c, 1.0 - aq),
        Filter::Notch => (1.0, -2.0 * c, 1.0, 1.0 + aq, -2.0 * c, 1.0 - aq),
        Filter::Allpass => (1.0 - aq, -2.0 * c, 1.0 + aq, 1.0 + aq, -2.0 * c, 1.0 - aq),
        Filter::Peaking => (1.0 + aq * a, -2.0 * c, 1.0 - aq * a, 1.0 + aq / a, -2.0 * c, 1.0 - aq / a),
        Filter::Lowshelf => (
            a * ((a + 1.0) - (a - 1.0) * c + r),
            2.0 * a * ((a - 1.0) - (a + 1.0) * c),
            a * ((a + 1.0) - (a - 1.0) * c - r),
            (a + 1.0) + (a - 1.0) * c + r,
            -2.0 * ((a - 1.0) + (a + 1.0) * c),
            (a + 1.0) + (a - 1.0) * c - r,
        ),
        Filter::Highshelf => (
            a * ((a + 1.0) + (a - 1.0) * c + r),
            -2.0 * a * ((a - 1.0) + (a + 1.0) * c),
            a * ((a + 1.0) + (a - 1.0) * c - r),
            (a + 1.0) - (a - 1.0) * c + r,
            2.0 * ((a - 1.0) - (a + 1.0) * c),
            (a + 1.0) - (a - 1.0) * c - r,
        ),
    };
    if a0 == 0.0 {
        return flat(1.0);
    }
    [b0 / a0, b1 / a0, b2 / a0, a1 / a0, a2 / a0]
}

/// Magnitude and phase of a filter at `f` Hz.
pub fn response(b: &[f64], a: &[f64], f: f64, rate: f64) -> (f32, f32) {
    if !(0.0..=rate / 2.0).contains(&f) {
        return (f32::NAN, f32::NAN);
    }
    let w = -2.0 * PI * f / rate;
    let sum = |c: &[f64]| c.iter().enumerate().fold((0.0, 0.0), |s, (k, v)| (s.0 + v * (w * k as f64).cos(), s.1 + v * (w * k as f64).sin()));
    let ((br, bi), (ar, ai)) = (sum(b), sum(a));
    let d = ar * ar + ai * ai;
    let (re, im) = ((br * ar + bi * ai) / d, (bi * ar - br * ai) / d);
    (re.hypot(im) as f32, im.atan2(re) as f32)
}

const TABLE: usize = 4096;

/// One period of a waveform, kept for several numbers of harmonics so that
/// high notes do not alias.
pub struct Wave {
    re: Vec<f32>,
    im: Vec<f32>,
    scale: OnceLock<f32>,
    normalize: bool,
    /// Table `i` holds the first `TABLE / 2 >> i` harmonics.
    tables: [OnceLock<Vec<f32>>; 12],
}

impl Wave {
    pub fn new(re: Vec<f32>, im: Vec<f32>, normalize: bool) -> Wave {
        Wave { re, im, scale: OnceLock::new(), normalize, tables: Default::default() }
    }

    fn build(&self, harmonics: usize) -> Vec<f32> {
        let (mut re, mut im) = (vec![0.0f32; TABLE], vec![0.0f32; TABLE]);
        for k in 1..self.re.len().min(harmonics + 1).min(TABLE / 2) {
            // x(t) = sum(re cos + im sin): the real part of (re - i im) e^(ikt).
            re[k] = self.re[k];
            im[k] = -self.im[k];
        }
        Fft::new(TABLE).inverse(&mut re, &mut im);
        re
    }

    pub fn table(&self, i: usize) -> &[f32] {
        self.tables[i].get_or_init(|| {
            let scale = *self.scale.get_or_init(|| {
                if !self.normalize {
                    return 1.0;
                }
                let peak = self.build(TABLE / 2).iter().fold(0f32, |m, v| m.max(v.abs()));
                if peak > 0.0 { 1.0 / peak } else { 1.0 }
            });
            let mut t = self.build((TABLE / 2) >> i);
            t.iter_mut().for_each(|v| *v *= scale);
            t
        })
    }

    /// The richest table without harmonics above half the sample rate.
    pub fn pick(freq: f32, rate: f32) -> usize {
        let fits = rate / 2.0 / freq.abs().max(0.001);
        (0..12).find(|i| ((TABLE / 2) >> i) as f32 <= fits).unwrap_or(11)
    }

    /// `phase` in periods, 0..1.
    pub fn read(table: &[f32], phase: f64) -> f32 {
        let p = phase * TABLE as f64;
        let i = p as usize % TABLE;
        let f = (p - p.floor()) as f32;
        table[i] + (table[(i + 1) % TABLE] - table[i]) * f
    }

    /// "square", "sawtooth" or "triangle" (1, 2, 3).
    pub fn builtin(kind: u8) -> Arc<Wave> {
        static W: [OnceLock<Arc<Wave>>; 3] = [const { OnceLock::new() }; 3];
        W[(kind.clamp(1, 3) - 1) as usize]
            .get_or_init(|| {
                let n = TABLE / 2;
                let mut im = vec![0.0f32; n];
                for (k, v) in im.iter_mut().enumerate().skip(1) {
                    let (x, odd) = (k as f64 * PI, k % 2 == 1);
                    *v = match kind {
                        1 if odd => 4.0 / x,
                        2 => if odd { 2.0 / x } else { -2.0 / x },
                        3 if odd => 8.0 / (x * x) * if k % 4 == 1 { 1.0 } else { -1.0 },
                        _ => 0.0,
                    } as f32;
                }
                Arc::new(Wave::new(vec![0.0; n], im, true))
            })
            .clone()
    }
}

/// Converts a whole sound to another sample rate (windowed sinc).
pub fn resample(x: &[f32], from: f64, to: f64) -> Vec<f32> {
    if from == to || x.is_empty() {
        return x.to_vec();
    }
    const HALF: isize = 16;
    const FINE: usize = 512;
    let cut = (to / from).min(1.0) * 0.97;
    // The kernel, sampled finely; between samples it is interpolated.
    let width = HALF as f64 / cut;
    let steps = (width * FINE as f64) as usize + 2;
    let kernel: Vec<f32> = (0..=steps)
        .map(|i| {
            let t = i as f64 / FINE as f64;
            if t >= width {
                return 0.0;
            }
            let sinc = if t == 0.0 { 1.0 } else { (PI * t * cut).sin() / (PI * t * cut) };
            let w = 0.42 + 0.5 * (PI * t / width).cos() + 0.08 * (2.0 * PI * t / width).cos();
            (sinc * w * cut) as f32
        })
        .collect();
    let n = (x.len() as f64 * to / from).ceil() as usize;
    (0..n)
        .map(|i| {
            let p = i as f64 * from / to;
            let (lo, hi) = ((p - width).ceil().max(0.0) as usize, ((p + width).floor() as usize).min(x.len() - 1));
            let mut s = 0.0;
            for (k, v) in x.iter().enumerate().take(hi + 1).skip(lo) {
                let d = (p - k as f64).abs() * FINE as f64;
                let (j, f) = (d as usize, d.fract() as f32);
                if j + 1 < kernel.len() {
                    s += v * (kernel[j] + (kernel[j + 1] - kernel[j]) * f);
                }
            }
            s
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn convolution_matches_the_definition() {
        let mut seed = 1u32;
        let mut noise = |n: usize| -> Vec<f32> {
            (0..n)
                .map(|_| {
                    seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                    seed as f32 / u32::MAX as f32 - 0.5
                })
                .collect()
        };
        let (ir, x) = (noise(5000), noise(128 * 80));
        let mut c = Convolver::new(&ir, 1.0);
        let mut y = vec![0.0; x.len()];
        for (i, o) in x.chunks(128).zip(y.chunks_mut(128)) {
            c.process(i, o);
        }
        for n in [0, 127, 128, 2047, 2048, 2300, 4999, 5000, 10239] {
            let want: f32 = (0..=n.min(ir.len() - 1)).map(|k| ir[k] * x[n - k]).sum();
            assert!((want - y[n]).abs() < 0.01, "at {n}: {want} {}", y[n]);
        }
    }

    #[test]
    fn waves_peak_at_one_and_resampling_keeps_a_tone() {
        for k in 1..=3 {
            let t = Wave::builtin(k);
            let peak = t.table(0).iter().fold(0f32, |m, v| m.max(v.abs()));
            assert!((peak - 1.0).abs() < 0.01, "{k}: {peak}");
        }
        let tone = |rate: f64, n: usize| -> Vec<f32> { (0..n).map(|i| (2.0 * PI * 1000.0 * i as f64 / rate).sin() as f32).collect() };
        let got = resample(&tone(44100.0, 4410), 44100.0, 48000.0);
        assert_eq!(got.len(), 4800);
        let want = tone(48000.0, 4800);
        assert!((500..4300).all(|i| (got[i] - want[i]).abs() < 0.01));
    }
}
