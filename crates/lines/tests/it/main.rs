//! Behaviour tests; every line and preset here is generated for these tests.
mod hostile;
mod junction;
mod recipe;
mod river;
mod route;

use fantasymapcraft_base::canon::canon_sin_cos;
use fantasymapcraft_base::{Mu, Parallel, Seed};
use fantasymapcraft_geom::GridPoint;
use fantasymapcraft_lines::{RECIPE_VERSION, RiverPreset};

pub const Q: i64 = 1024;

/// A small deterministic stream for test inputs (SplitMix64).
pub struct Stream(u64);

impl Stream {
    pub fn new(seed: u64) -> Self {
        Stream(seed)
    }
    pub fn word(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let z = (self.0 ^ (self.0 >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        let z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
    /// A number in `[lo, hi)`.
    pub fn range(&mut self, lo: f64, hi: f64) -> f64 {
        lo + (hi - lo) * ((self.word() >> 11) as f64 / (1u64 << 53) as f64)
    }
}

/// A few steps (2 to 6) that head roughly one way, each 40 to 160 map units on from the last.
pub fn steps(stream: &mut Stream) -> Vec<GridPoint> {
    let n = 2 + (stream.word() % 5) as usize;
    let mut p = [stream.range(-500.0, 500.0), stream.range(-500.0, 500.0)];
    let heading = stream.range(0.0, 1.0);
    let mut out = vec![grid(p)];
    for _ in 1..n {
        let (sin, cos) = canon_sin_cos(heading + stream.range(-0.15, 0.15));
        let len = stream.range(40.0, 160.0);
        p = [p[0] + len * cos, p[1] + len * sin];
        out.push(grid(p));
    }
    out
}

pub fn grid(p: [f64; 2]) -> GridPoint {
    GridPoint::new((p[0] * Q as f64) as i64, (p[1] * Q as f64) as i64)
}

/// A preset from the stream: amplitude up to a quarter of the wavelength, every taper and
/// jaggedness, mouth widths from a brook to an estuary.
pub fn preset(stream: &mut Stream) -> RiverPreset {
    let wavelength = stream.range(12.0, 60.0);
    RiverPreset {
        amplitude: Mu(stream.range(0.0, 0.25) * wavelength),
        wavelength: Mu(wavelength),
        mouth_width: Mu(stream.range(1.0, 10.0)),
        taper: stream.range(0.0, 1.0),
        jaggedness: stream.range(0.0, 1.0),
        seed: Seed(stream.word()),
        irregularity: 0.0,
        recipe: 1,
    }
}

/// A version-2 preset from the stream: [`preset`]'s, at an irregularity from 0 to 1 (exactly 0 or
/// 1 one time in five each).
pub fn irregular(stream: &mut Stream) -> RiverPreset {
    let p = preset(stream);
    let irregularity = match stream.word() % 5 {
        0 => 0.0,
        1 => 1.0,
        _ => stream.range(0.0, 1.0),
    };
    RiverPreset { irregularity, recipe: RECIPE_VERSION, ..p }
}

/// The distance in quanta from `p` to the polyline `steps`.
pub fn to_steps(p: GridPoint, steps: &[GridPoint]) -> f64 {
    to_steps_at([p.x as f64, p.y as f64], steps)
}

/// The distance in quanta from the point `p` (in quanta, off the grid too) to the polyline `steps`.
pub fn to_steps_at(p: [f64; 2], steps: &[GridPoint]) -> f64 {
    let f = |g: GridPoint| [g.x as f64, g.y as f64];
    steps
        .windows(2)
        .map(|w| {
            let (a, b) = (f(w[0]), f(w[1]));
            let ab = [b[0] - a[0], b[1] - a[1]];
            let l2 = ab[0] * ab[0] + ab[1] * ab[1];
            let t = if l2 > 0.0 { (((p[0] - a[0]) * ab[0] + (p[1] - a[1]) * ab[1]) / l2).clamp(0.0, 1.0) } else { 0.0 };
            let q = [a[0] + ab[0] * t - p[0], a[1] + ab[1] * t - p[1]];
            (q[0] * q[0] + q[1] * q[1]).sqrt()
        })
        .fold(f64::INFINITY, f64::min)
}

/// `n` threads taking indices in turn, from the back.
pub struct Threads(pub usize);

impl Parallel for Threads {
    fn for_each_index(&self, n: usize, job: &(dyn Fn(usize) + Sync)) {
        let workers = self.0.max(1);
        std::thread::scope(|s| {
            for w in 0..workers {
                s.spawn(move || {
                    let mut i = w;
                    while i < n {
                        job(n - 1 - i);
                        i += workers;
                    }
                });
            }
        });
    }
}
