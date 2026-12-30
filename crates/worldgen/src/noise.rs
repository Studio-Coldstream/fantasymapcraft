//! The generator's own integer-hash noise (r5-plan §3.2): stored results come from it, so it is
//! built only from integer mixing and `+ − × ÷` on `f64`, which IEEE 754 defines bit for bit on
//! every target (architecture §4.3). No dependency's noise is used, so an update elsewhere cannot
//! move a continent (HP-08 edge case 5).
//!
//! - [`Stream`]: a seeded sequence of draws (SplitMix64) for placements and choices.
//! - [`gradient2`], [`fbm2`]: two-dimensional gradient noise on the integer lattice and its sum
//!   over octaves, for the land field.
//! - [`gradient1`], [`fbm1`]: one-dimensional gradient noise along a closed coast, periodic over a
//!   whole number of lattice steps so the coast has no seam.

/// SplitMix64's output mix.
pub(crate) fn mix(mut z: u64) -> u64 {
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

/// A hash of a seed and two lattice coordinates.
pub(crate) fn hash(seed: u64, a: i64, b: i64) -> u64 {
    // Two's-complement reinterpretation: every i64 maps to a distinct u64.
    let (a, b) = (a as u64, b as u64);
    mix(seed ^ mix(a.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ b.wrapping_mul(0xC2B2_AE3D_27D4_EB4F).rotate_left(31)))
}

/// A sub-seed for one stage or object, so each draws from its own stream (stream splitting).
pub(crate) fn derive(seed: u64, stage: u64) -> u64 {
    mix(seed ^ mix(stage.wrapping_add(0x5851_F42D_4C95_7F2D)))
}

/// A seeded stream of draws (SplitMix64).
pub(crate) struct Stream(u64);

impl Stream {
    pub(crate) fn new(seed: u64) -> Self {
        Self(seed)
    }

    pub(crate) fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        mix(self.0)
    }

    /// Uniform in `[0, 1)`, from the top 53 bits (exact in `f64`).
    pub(crate) fn unit(&mut self) -> f64 {
        (self.next_u64() >> 11) as f64 * (1.0 / 9_007_199_254_740_992.0)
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

fn lerp(a: f64, b: f64, t: f64) -> f64 {
    a + (b - a) * t
}

const D: f64 = std::f64::consts::FRAC_1_SQRT_2;
/// Eight unit gradients.
const GRADIENTS: [(f64, f64); 8] = [(1.0, 0.0), (-1.0, 0.0), (0.0, 1.0), (0.0, -1.0), (D, D), (-D, D), (D, -D), (-D, -D)];

fn corner(seed: u64, ix: i64, iy: i64, dx: f64, dy: f64) -> f64 {
    let (gx, gy) = GRADIENTS.get((hash(seed, ix, iy) >> 61) as usize).copied().unwrap_or((1.0, 0.0));
    gx * dx + gy * dy
}

/// Gradient noise at `(x, y)`: continuous, about `[−1, 1]`, zero on lattice points. Inputs must
/// be finite and well inside `±2⁵²`; callers keep them small.
pub(crate) fn gradient2(seed: u64, x: f64, y: f64) -> f64 {
    let (x0, y0) = (x.floor(), y.floor());
    let (fx, fy) = (x - x0, y - y0);
    let (ix, iy) = (x0 as i64, y0 as i64);
    let (u, v) = (fade(fx), fade(fy));
    let a = lerp(corner(seed, ix, iy, fx, fy), corner(seed, ix + 1, iy, fx - 1.0, fy), u);
    let b = lerp(corner(seed, ix, iy + 1, fx, fy - 1.0), corner(seed, ix + 1, iy + 1, fx - 1.0, fy - 1.0), u);
    // The sum of two weighted dot products reaches about ±0.7; scale to about ±1.
    lerp(a, b, v) * 1.4
}

/// Octaves `first..first + count` of gradient noise at `(x, y)`, frequency doubling and amplitude
/// times `persistence` per octave, normalised by the amplitudes of all octaves from 0, so a sum of
/// disjoint octave ranges adds up to the whole.
pub(crate) fn fbm2(seed: u64, x: f64, y: f64, first: u32, count: u32, total: u32, persistence: f64) -> f64 {
    let (mut sum, mut norm, mut amp, mut freq) = (0.0, 0.0, 1.0, 1.0);
    for k in 0..total {
        if k >= first && k < first.saturating_add(count) {
            sum += amp * gradient2(derive(seed, u64::from(k)), x * freq, y * freq);
        }
        norm += amp;
        amp *= persistence;
        freq *= 2.0;
    }
    if norm > 0.0 { sum / norm } else { 0.0 }
}

/// Periodic one-dimensional gradient noise at `t` with period `period` lattice steps (at least
/// 1): `gradient1(t) == gradient1(t + period)`. About `[−1, 1]`.
pub(crate) fn gradient1(seed: u64, t: f64, period: i64) -> f64 {
    let period = period.max(1);
    let t0 = t.floor();
    let f = t - t0;
    let i = (t0 as i64).rem_euclid(period);
    let grad = |i: i64| (hash(seed, i.rem_euclid(period), 0x1D) >> 11) as f64 * (2.0 / 9_007_199_254_740_992.0) - 1.0;
    lerp(grad(i) * f, grad(i + 1) * (f - 1.0), fade(f)) * 2.0
}

/// Octaves of periodic gradient noise along a closed coast of `length` lattice steps at the first
/// octave: each octave doubles the steps, so each stays periodic.
pub(crate) fn fbm1(seed: u64, t: f64, length: i64, octaves: u32, persistence: f64) -> f64 {
    let (mut sum, mut norm, mut amp, mut scale) = (0.0, 0.0, 1.0, 1i64);
    for k in 0..octaves {
        let period = length.saturating_mul(scale);
        sum += amp * gradient1(derive(seed, u64::from(k)), t * scale as f64, period);
        norm += amp;
        amp *= persistence;
        scale = scale.saturating_mul(2);
    }
    if norm > 0.0 { sum / norm } else { 0.0 }
}
