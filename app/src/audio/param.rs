// SPDX-License-Identifier: AGPL-3.0-or-later
//! AudioParam: a value with a timeline of changes, plus what is connected to it.

use super::graph::{Edge, QUANTUM};

#[derive(Debug, Clone)]
pub enum Change {
    Set(f32),
    Linear(f32),
    Exponential(f32),
    Target(f32, f64),
    Curve(Vec<f32>, f64),
}

#[derive(Debug, Clone)]
struct Event {
    t: f64,
    change: Change,
}

#[derive(Clone)]
pub struct Param {
    pub min: f32,
    pub max: f32,
    pub default: f32,
    pub value: f32,
    pub k_rate: bool,
    /// What governs the value now, and the value it started from.
    current: Option<(Event, f32)>,
    next: Vec<Event>,
    pub inputs: Vec<Edge>,
    pub out: [f32; QUANTUM],
}

fn interpolate(curve: &[f32], x: f64) -> f32 {
    let p = x.clamp(0.0, 1.0) * (curve.len() - 1) as f64;
    let i = p as usize;
    match curve.get(i + 1) {
        Some(b) => curve[i] + (b - curve[i]) * (p - i as f64) as f32,
        None => curve[i],
    }
}

impl Param {
    pub fn new(default: f32, min: f32, max: f32, k_rate: bool) -> Param {
        Param { min, max, default, value: default, k_rate, current: None, next: Vec::new(), inputs: Vec::new(), out: [default; QUANTUM] }
    }

    /// The value of the governing event at `t`, which is not before it.
    fn governed(&self, t: f64) -> f32 {
        let Some((e, from)) = &self.current else { return self.value };
        match &e.change {
            Change::Set(v) | Change::Linear(v) | Change::Exponential(v) => *v,
            Change::Target(v, tc) if *tc > 0.0 => v + (from - v) * (-(t - e.t) / tc).exp() as f32,
            Change::Target(v, _) => *v,
            Change::Curve(c, d) => interpolate(c, (t - e.t) / d),
        }
    }

    pub fn at(&mut self, t: f64) -> f32 {
        while self.next.first().is_some_and(|e| e.t <= t) {
            let e = self.next.remove(0);
            let from = self.governed(e.t);
            self.current = Some((e, from));
        }
        let mut v = self.governed(t);
        if let (Some((e, from)), Some(n)) = (&self.current, self.next.first()) {
            let (t0, v0) = match &e.change {
                Change::Set(v) | Change::Linear(v) | Change::Exponential(v) => (e.t, *v),
                Change::Target(..) => (e.t, *from),
                Change::Curve(c, d) => (e.t + d, *c.last().unwrap()),
            };
            if t >= t0 && n.t > t0 {
                let x = (t - t0) / (n.t - t0);
                match n.change {
                    Change::Linear(v1) => v = v0 + (v1 - v0) * x as f32,
                    Change::Exponential(v1) if v0 * v1 > 0.0 => v = v0 * (v1 / v0).powf(x as f32),
                    Change::Exponential(_) => v = v0,
                    _ => {}
                }
            }
        }
        self.value = v;
        v
    }

    /// Fills `out` for one quantum, adding `extra` (what is connected).
    /// True when the value stays the same throughout.
    pub fn fill(&mut self, t: f64, dt: f64, extra: Option<&[f32; QUANTUM]>) -> bool {
        let (lo, hi, default) = (self.min, self.max, self.default);
        let fit = move |v: f32| if v.is_nan() { default } else { v.clamp(lo, hi) };
        let steady = self.next.is_empty() && !matches!(&self.current, Some((Event { change: Change::Target(..) | Change::Curve(..), .. }, _)));
        if steady || self.k_rate {
            let v = self.at(t);
            match extra.filter(|_| !self.k_rate) {
                None => {
                    self.out.fill(fit(v + extra.map_or(0.0, |x| x[0])));
                    return true;
                }
                Some(x) => self.out.iter_mut().zip(x).for_each(|(o, x)| *o = fit(v + x)),
            }
            return false;
        }
        for i in 0..QUANTUM {
            let v = self.at(t + i as f64 * dt);
            self.out[i] = fit(v + extra.map_or(0.0, |x| x[i]));
        }
        false
    }

    /// Err: it overlaps a value curve.
    pub fn schedule(&mut self, change: Change, t: f64, now: f64) -> Result<(), ()> {
        let t = t.max(now);
        let end = if let Change::Curve(_, d) = &change { t + d } else { t };
        let all = || self.current.iter().map(|c| &c.0).chain(&self.next);
        if all().any(|e| match &e.change {
            Change::Curve(_, d) => end > e.t && t < e.t + d,
            _ => matches!(change, Change::Curve(..)) && e.t > t && e.t < end,
        }) {
            return Err(());
        }
        if self.current.is_none() && self.next.is_empty() && matches!(change, Change::Linear(_) | Change::Exponential(_)) {
            self.next.push(Event { t: now, change: Change::Set(self.value) });
        }
        let at = self.next.iter().position(|e| e.t > t).unwrap_or(self.next.len());
        self.next.insert(at, Event { t, change });
        Ok(())
    }

    pub fn set(&mut self, v: f32, now: f64) -> Result<(), ()> {
        if self.next.is_empty() && !matches!(&self.current, Some((Event { change: Change::Curve(..), .. }, _))) {
            self.current = None;
            self.value = v;
            return Ok(());
        }
        self.value = v;
        self.schedule(Change::Set(v), now, now)
    }

    /// `cancelScheduledValues`, or with `hold`, `cancelAndHoldAtTime`.
    pub fn cancel(&mut self, t: f64, now: f64, hold: bool) {
        let t = t.max(now);
        if hold {
            let v = self.clone().at(t);
            let ramp = self.next.iter().find(|e| e.t > t).map(|e| e.change.clone());
            self.next.retain(|e| e.t <= t);
            let change = match ramp {
                Some(Change::Linear(_)) => Change::Linear(v),
                Some(Change::Exponential(_)) => Change::Exponential(v),
                _ => Change::Set(v),
            };
            self.next.push(Event { t, change });
            return;
        }
        self.next.retain(|e| e.t < t);
        if let Some((e, from)) = &self.current {
            if matches!(&e.change, Change::Curve(_, d) if e.t + d > t) {
                self.value = *from;
                self.current = None;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn timelines() {
        let mut p = Param::new(1.0, f32::MIN, f32::MAX, false);
        p.schedule(Change::Set(0.0), 1.0, 0.0).unwrap();
        p.schedule(Change::Linear(1.0), 2.0, 0.0).unwrap();
        p.schedule(Change::Exponential(4.0), 4.0, 0.0).unwrap();
        p.schedule(Change::Target(0.0, 1.0), 5.0, 0.0).unwrap();
        let near = |a: f32, b: f32| assert!((a - b).abs() < 1e-4, "{a} {b}");
        near(p.at(0.5), 1.0);
        near(p.at(1.0), 0.0);
        near(p.at(1.25), 0.25);
        near(p.at(3.0), 2.0);
        near(p.at(4.5), 4.0);
        near(p.at(6.0), 4.0 * (-1f32).exp());
        p.cancel(6.0, 6.0, true);
        near(p.at(9.0), 4.0 * (-1f32).exp());
        // A ramp with nothing before it starts from the value it finds.
        let mut p = Param::new(1.0, 0.0, 10.0, false);
        p.schedule(Change::Linear(3.0), 2.0, 1.0).unwrap();
        near(p.at(1.5), 2.0);
        p.cancel(1.75, 1.5, true);
        near(p.at(5.0), 2.5);
        p.schedule(Change::Curve(vec![0.0, 1.0, 0.0], 2.0), 6.0, 5.0).unwrap();
        assert!(p.schedule(Change::Set(1.0), 7.0, 5.0).is_err());
        near(p.at(6.5), 0.5);
        near(p.at(9.0), 0.0);
    }
}
