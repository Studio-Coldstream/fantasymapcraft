//! Seeded variation: a SplitMix64 hash of (seed, stream, lattice index) and smooth value noise
//! over it. Integer hashing and IEEE arithmetic only, so every target draws the same numbers.

use fantasymapcraft_base::Seed;

/// SplitMix64's finaliser.
fn mix(z: u64) -> u64 {
    let z = z.wrapping_add(0x9E37_79B9_7F4A_7C15);
    let z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    let z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

/// A number in `[-1, 1)` for lattice point `i` of `stream`.
pub(crate) fn unit(seed: Seed, stream: u64, i: i64) -> f64 {
    let h = mix(mix(seed.0 ^ mix(stream)) ^ i as u64);
    // The top 53 bits are an exact integer below 2⁵³; the division by a power of two is exact.
    (h >> 11) as f64 / (1u64 << 53) as f64 * 2.0 - 1.0
}

/// Smooth value noise in `[-1, 1]` at `x` (lattice spacing 1): the lattice values on either side
/// blended by a smoothstep. A non-finite `x` gives 0.
pub(crate) fn value(seed: Seed, stream: u64, x: f64) -> f64 {
    if !x.is_finite() {
        return 0.0;
    }
    let f = x.floor();
    let t = x - f;
    // Saturating; inputs are bounded far inside i64 by the callers' budgets.
    let i = f as i64;
    let a = unit(seed, stream, i);
    let b = unit(seed, stream, i.wrapping_add(1));
    a + (b - a) * (t * t * (3.0 - 2.0 * t))
}

/// `t` clamped to `[0, 1]` and eased: 0 and 1 with zero slope at both ends.
pub(crate) fn smoothstep(t: f64) -> f64 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}
