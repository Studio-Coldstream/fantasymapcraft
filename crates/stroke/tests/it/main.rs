//! Integration tests of `fantasymapcraft-stroke` (one binary, AGENTS.md rule 30).

mod batching;
mod degenerate;
mod golden;
mod hostile;
mod pressure;
mod shape;
mod tip;

use fantasymapcraft_base::canon::canon_sin_cos;
use fantasymapcraft_base::{Sample, Tilt, Tool};
use fantasymapcraft_stroke::{Device, DeviceDefaults, Hand, HandKnot, HandParams};

/// A small deterministic generator for sweeps (SplitMix64).
pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Self {
        Self(seed)
    }

    pub fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// Uniform in `0..n`.
    pub fn below(&mut self, n: u64) -> u64 {
        self.next_u64() % n
    }

    /// Uniform in `-1.0..1.0`, in steps of 1/1024.
    pub fn unit(&mut self) -> f64 {
        self.below(2048) as f64 / 1024.0 - 1.0
    }
}

pub fn tool(device: Device) -> Tool {
    match device {
        Device::Mouse => Tool::Mouse,
        Device::Touch => Tool::Touch,
        Device::Pen | Device::Synthetic => Tool::Pen,
    }
}

/// A sample without pressure, tilt or twist.
pub fn at(t_ms: f64, x: f64, y: f64, scale: f64) -> Sample {
    Sample { t_ms, x, y, scale, pressure: None, tilt: None, twist: None, tool: Tool::Pen }
}

pub fn with_pressure(s: Sample, pressure: f32) -> Sample {
    Sample { pressure: Some(pressure), ..s }
}

/// The speed-to-pressure map of the tests: rises with speed, from 0 towards 1.
pub fn speed_map(speed: f64) -> f64 {
    speed / (speed + 400.0)
}

pub fn hand_with(params: HandParams, device: Device) -> Hand {
    Hand::new(params, device).unwrap().with_speed_to_pressure(Box::new(speed_map))
}

/// A Hand with the device's defaults.
pub fn hand(device: Device) -> Hand {
    hand_with(DeviceDefaults::for_device(device), device)
}

/// A hand-like gesture of `n` samples: a wavy line with jitter, uneven sample times, repeated
/// timestamps (the last of which must win), slow and fast stretches, pen pressure, tilt and
/// twist, and, with `zoom`, a view scale that changes twice on the way.
pub fn gesture(seed: u64, device: Device, n: usize, zoom: bool) -> Vec<Sample> {
    let mut rng = Rng::new(seed);
    let mut out: Vec<Sample> = Vec::with_capacity(n);
    let (mut t, mut x) = (1000.0 + rng.below(50) as f64, 40.0 + rng.unit() * 20.0);
    for i in 0..n {
        let repeat = i > 0 && rng.below(7) == 0;
        if !repeat {
            t += 0.5 + rng.below(24) as f64 / 2.0;
        }
        let pace = if (i / 25) % 2 == 0 { 0.2 } else { 1.6 };
        x += pace * (0.25 + rng.unit().abs());
        let (wave, _) = canon_sin_cos((i as f64 / 60.0).fract());
        let y = 300.0 + 40.0 * wave + 0.3 * rng.unit();
        let scale = if !zoom || i < n / 3 {
            0.5
        } else if i < 2 * n / 3 {
            0.125
        } else {
            2.0
        };
        let pen = matches!(device, Device::Pen | Device::Synthetic);
        out.push(Sample {
            t_ms: t,
            x: x + 0.3 * rng.unit(),
            y,
            scale,
            pressure: pen.then(|| (0.5 + 0.45 * rng.unit()) as f32),
            tilt: (pen && i % 3 != 0).then(|| Tilt { x: (0.2 * rng.unit()) as f32, y: (0.2 * rng.unit()) as f32 }),
            twist: (pen && i % 4 == 0).then(|| (rng.below(1000) as f64 / 1000.0) as f32),
            tool: tool(device),
        });
    }
    out
}

/// The knots a Hand reported final while `samples` were pushed in the parts `cuts` delimit, and
/// the knots `flush` then returned.
pub fn run(mut hand: Hand, samples: &[Sample], cuts: &[usize]) -> (Vec<HandKnot>, Vec<HandKnot>) {
    let mut finals = Vec::new();
    let mut from = 0;
    for &to in cuts.iter().chain([&samples.len()]) {
        finals.extend(hand.push(&samples[from..to]).unwrap().final_knots);
        from = to;
    }
    (finals, hand.flush())
}

/// The whole ribbon of `samples` pushed at once.
pub fn ribbon(hand: Hand, samples: &[Sample]) -> Vec<HandKnot> {
    let (mut knots, rest) = run(hand, samples, &[]);
    knots.extend(rest);
    knots
}

/// Sorted random cut positions in `0..=len`, repeats (empty pushes) included.
pub fn random_cuts(rng: &mut Rng, len: usize) -> Vec<usize> {
    let mut cuts: Vec<usize> = (0..rng.below(len as u64 + 2)).map(|_| rng.below(len as u64 + 1) as usize).collect();
    cuts.sort_unstable();
    cuts
}

/// A straight line along x at `px_per_s` screen pixels per second, a sample every 8 ms.
pub fn line(n: usize, px_per_s: f64, scale: f64) -> Vec<Sample> {
    (0..n).map(|i| at(i as f64 * 8.0, 10.0 + i as f64 * 0.008 * px_per_s * scale, 20.0, scale)).collect()
}
