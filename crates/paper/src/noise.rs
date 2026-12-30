//! The paper's own seeded draws and noise, ported from the R3.3a spike (SplitMix64 streams per
//! feature, gradient noise summed over octaves) and made canonical: only integer mixing and
//! `+ − × ÷` and `floor` on `f64`, which IEEE 754 defines bit for bit on every target
//! (architecture §4.3). No dependency's noise is used, so an update elsewhere cannot move an edge.
//!
//! - [`Stream`]: a seeded sequence of draws for placements and choices; each feature has its own
//!   (the spike's `(seed, tag)` discipline), so a parameter that adds candidates to one feature
//!   never reshuffles another.
//! - [`fbm1`]: one-dimensional gradient noise along the closed edge, periodic over a whole number
//!   of lattice steps so the edge has no seam where its walk starts.
//! - [`fbm2`]: two-dimensional gradient noise over the sheet, for its fields (the mottle).

/// SplitMix64's output mix.
fn mix(mut z: u64) -> u64 {
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

/// The sub-seed of one feature of the paper: its own stream, whatever the others draw.
pub(crate) fn derive(seed: u64, feature: u64) -> u64 {
    mix(seed ^ mix(feature.wrapping_mul(0x9E37_79B9_7F4A_7C15).wrapping_add(0x5851_F42D_4C95_7F2D)))
}

/// A hash of a seed and a lattice coordinate.
fn hash(seed: u64, i: i64) -> u64 {
    // Two's-complement reinterpretation: every i64 maps to a distinct u64.
    mix(seed ^ mix((i as u64).wrapping_mul(0xC2B2_AE3D_27D4_EB4F)))
}

/// `2⁻⁵³`: the spacing of the draws in `[0, 1)`.
const UNIT: f64 = 1.0 / 9_007_199_254_740_992.0;

/// A seeded stream of draws (SplitMix64).
pub(crate) struct Stream(u64);

impl Stream {
    pub(crate) fn new(seed: u64) -> Self {
        Self(seed)
    }

    fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        mix(self.0)
    }

    /// Uniform in `[0, 1)`, from the top 53 bits (exact in `f64`).
    pub(crate) fn unit(&mut self) -> f64 {
        (self.next_u64() >> 11) as f64 * UNIT
    }

    /// Uniform in `[lo, hi)`.
    pub(crate) fn range(&mut self, lo: f64, hi: f64) -> f64 {
        lo + (hi - lo) * self.unit()
    }
}

/// `6t⁵ − 15t⁴ + 10t³`: zero first and second derivatives at 0 and 1.
fn fade(t: f64) -> f64 {
    t * t * t * (t * (t * 6.0 - 15.0) + 10.0)
}

/// Periodic one-dimensional gradient noise at `t`, period `period` lattice steps (at least 1):
/// the same at `t` and `t + period`. Within `[−1, 1]`.
fn gradient1(seed: u64, t: f64, period: i64) -> f64 {
    let period = period.max(1);
    let t0 = t.floor();
    let f = t - t0;
    let i = (t0 as i64).rem_euclid(period);
    let slope = |i: i64| (hash(seed, i.rem_euclid(period)) >> 11) as f64 * (2.0 * UNIT) - 1.0;
    let (a, b) = (slope(i) * f, slope(i + 1) * (f - 1.0));
    ((a + (b - a) * fade(f)) * 2.0).clamp(-1.0, 1.0)
}

/// `octaves` of periodic gradient noise along a closed edge of `steps` lattice steps at the first
/// octave, each octave twice the frequency (and twice the steps, so each stays periodic) and half
/// the amplitude, normalised by the amplitudes. `t` is in first-octave lattice steps. Within
/// `[−1, 1]`.
pub(crate) fn fbm1(seed: u64, t: f64, steps: i64, octaves: u32) -> f64 {
    let (mut sum, mut norm, mut amp, mut scale) = (0.0, 0.0, 1.0, 1i64);
    for k in 0..octaves {
        sum += amp * gradient1(derive(seed, u64::from(k)), t * scale as f64, steps.saturating_mul(scale));
        norm += amp;
        amp *= 0.5;
        scale = scale.saturating_mul(2);
    }
    if norm > 0.0 { (sum / norm).clamp(-1.0, 1.0) } else { 0.0 }
}

/// Two-dimensional gradient noise at `(x, y)` lattice steps: each lattice corner's gradient is
/// one of eight directions (the axes and the diagonals), so no trigonometry is needed. Within
/// `[−1, 1]`.
fn gradient2(seed: u64, x: f64, y: f64) -> f64 {
    const D: f64 = std::f64::consts::FRAC_1_SQRT_2;
    let (x0, y0) = (x.floor(), y.floor());
    let (fx, fy) = (x - x0, y - y0);
    let (i, j) = (x0 as i64, y0 as i64);
    let dot = |i: i64, j: i64, dx: f64, dy: f64| match hash(hash(seed, i), j) >> 61 {
        0 => dx,
        1 => -dx,
        2 => dy,
        3 => -dy,
        4 => (dx + dy) * D,
        5 => (dx - dy) * D,
        6 => (dy - dx) * D,
        _ => -(dx + dy) * D,
    };
    let (a, b) = (dot(i, j, fx, fy), dot(i + 1, j, fx - 1.0, fy));
    let (c, d) = (dot(i, j + 1, fx, fy - 1.0), dot(i + 1, j + 1, fx - 1.0, fy - 1.0));
    let (u, v) = (fade(fx), fade(fy));
    let (top, bottom) = (a + (b - a) * u, c + (d - c) * u);
    ((top + (bottom - top) * v) * 1.4).clamp(-1.0, 1.0)
}

/// `octaves` of two-dimensional gradient noise, each twice the frequency and half the amplitude,
/// normalised by the amplitudes; `(x, y)` in first-octave lattice steps. Within `[−1, 1]`.
pub(crate) fn fbm2(seed: u64, x: f64, y: f64, octaves: u32) -> f64 {
    let (mut sum, mut norm, mut amp, mut scale) = (0.0, 0.0, 1.0, 1.0);
    for k in 0..octaves {
        sum += amp * gradient2(derive(seed, u64::from(k)), x * scale, y * scale);
        norm += amp;
        amp *= 0.5;
        scale *= 2.0;
    }
    if norm > 0.0 { (sum / norm).clamp(-1.0, 1.0) } else { 0.0 }
}
