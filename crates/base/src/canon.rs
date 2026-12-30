//! Canonical arithmetic (CONCEPT B.6, architecture §4.3): the operations every crate that defines
//! stored or derived geometry uses, so the same inputs give the same bits on every target.
//!
//! **How the results are the same everywhere.** Everything here is built from operations whose
//! result IEEE 754 defines exactly, bit for bit: `+ − × ÷` and `sqrt` (correctly rounded, round to
//! nearest even), and `floor`, `ceil`, `round_ties_even` and comparisons (exact). x86_64 (SSE2),
//! aarch64 and wasm32 all implement these as IEEE 754 requires, and WebAssembly's `f64` arithmetic
//! is specified the same way. What differs between platforms is avoided: no `sin`, `cos`, `exp`,
//! `ln`, `powf`, `powi`, `hypot` or `atan2` from the platform's maths library (their last bit
//! varies), and no fused multiply-add (Rust never contracts `a * b + c` into one; we never call
//! `mul_add`). This crate's `clippy.toml` bans those methods. The order of operations is fixed by
//! the source.
//!
//! **The contract covers valid, finite inputs.** For those, every function here gives the same bits
//! on every target. Non-finite inputs are refused or mapped to a documented result where a
//! function says so. Otherwise nothing is promised: `round_half_even(NaN)` is NaN, with payload
//! bits that may differ between targets, and `tolerance` with one NaN operand returns the other
//! (`f64::max` ignores NaN), NaN only when both are.

use std::fmt;

use crate::message::{Explain, Message};

/// `x` rounded to the nearest integer, ties to the even one (`0.5 → 0`, `1.5 → 2`, `-2.5 → -2`).
pub fn round_half_even(x: f64) -> f64 {
    x.round_ties_even()
}

/// `x` rounded half to even, as an `i64`; `None` when `x` is not finite or the result does not fit.
pub fn to_grid(x: f64) -> Option<i64> {
    // 2⁶³ is exact in f64; every rounded value strictly inside ±2⁶³ converts exactly.
    const LIMIT: f64 = 9_223_372_036_854_775_808.0;
    let r = round_half_even(x);
    (-LIMIT..LIMIT).contains(&r).then_some(r as i64)
}

// Taylor coefficients of sin(2πx) and cos(2πx) in x (that is, (−1)ᵏ(2π)ⁿ/n!), each the f64 nearest
// the exact value (computed to 80 digits). On |x| ≤ 1/8 the first omitted term is below 10⁻¹⁷.
const SIN: [f64; 9] = [
    std::f64::consts::TAU,
    -41.34170224039976,
    81.60524927607506,
    -76.70585975306139,
    42.058693944897655,
    -15.09464257682299,
    3.819952584848282,
    -0.7181223017785006,
    0.10422916220813984,
];
const COS: [f64; 10] = [
    1.0,
    -19.739208802178716,
    64.9393940226683,
    -85.45681720669373,
    60.24464137187666,
    -26.4262567833744,
    7.903536371318469,
    -1.714390711088672,
    0.28200596845579123,
    -0.03638284114254567,
];

/// Σ cᵢ·zⁱ by Horner's rule, highest power first.
fn horner(c: &[f64], z: f64) -> f64 {
    c.iter().rev().fold(0.0, |acc, &ci| acc * z + ci)
}

/// Sine and cosine of an angle given in **turns** (1 turn = 360°): `(sin, cos)`.
///
/// The magnitude of the turn is reduced to `[0, 1)` and then to an octant, both exactly (the
/// fraction of a finite f64 is representable, and scaling by 8 and taking the floor are exact),
/// the octant's angle is evaluated with fixed-degree polynomials in a fixed order, the octant's
/// symmetry gives the result, and a negative turn negates the sine. So `sin(−t)` is exactly
/// `−sin(t)` and `cos(−t)` exactly `cos(t)`. Multiples of a quarter turn are exact (`(0, 1)`,
/// `(1, 0)`, `(0, −1)`, `(−1, 0)`, with no negative zero). The error against the true values is a
/// few units in the last place, before the input's own rounding. Non-finite turns give
/// `(NaN, NaN)`.
pub fn canon_sin_cos(turn: f64) -> (f64, f64) {
    if !turn.is_finite() {
        return (f64::NAN, f64::NAN);
    }
    // The fraction of a finite, non-negative f64 is exact and below 1.
    let magnitude = turn.abs();
    let t = magnitude - magnitude.floor();
    let u = t * 8.0;
    let octant = u.floor();
    let f = u - octant;
    // Within odd octants the angle runs back from the next multiple of 1/8.
    let odd = octant as u8 & 1 == 1;
    let x = (if odd { 1.0 - f } else { f }) * 0.125;
    let z = x * x;
    let s = x * horner(&SIN, z);
    let c = horner(&COS, z);
    let (sin, cos) = match octant as u8 {
        0 => (s, c),
        1 => (c, s),
        2 => (c, -s),
        3 => (s, -c),
        4 => (-s, -c),
        5 => (-c, -s),
        6 => (-c, s),
        _ => (-s, c),
    };
    let sin = if turn < 0.0 { -sin } else { sin };
    // Adding +0 turns −0 into +0 and changes nothing else.
    (sin + 0.0, cos + 0.0)
}

/// The flattening tolerance τ, in map units: `max(0.25 · draw_scale, min_feature / 4)`, where
/// `draw_scale` is the view scale of the stroke's first sample and `min_feature` the map's
/// `min_feature_mu`.
pub fn tolerance(draw_scale: f64, min_feature: f64) -> f64 {
    (0.25 * draw_scale).max(min_feature / 4.0)
}

/// The number of equal parameter steps that flatten the cubic Bézier `p` (control points `P0..P3`)
/// within `tolerance`: `clamp(ceil(sqrt(3·M / (4·τ))), 1, n_max)`, where
/// `M = max(|P0 − 2P1 + P2|, |P1 − 2P2 + P3|)` (Wang's bound for cubics).
///
/// Invalid inputs give `n_max` (at least 1), the most conservative count: a control point or a
/// tolerance that is not finite, or a tolerance that is not positive. So does a curvature too large
/// to represent.
pub fn wang_cubic_steps(p: [[f64; 2]; 4], tolerance: f64, n_max: u32) -> u32 {
    let n_max = n_max.max(1);
    if !(p.as_flattened().iter().all(|v| v.is_finite()) && tolerance.is_finite() && tolerance > 0.0) {
        return n_max;
    }
    let [p0, p1, p2, p3] = p;
    let second = |a: [f64; 2], b: [f64; 2], c: [f64; 2]| {
        let dx = a[0] - 2.0 * b[0] + c[0];
        let dy = a[1] - 2.0 * b[1] + c[1];
        (dx * dx + dy * dy).sqrt()
    };
    let m = second(p0, p1, p2).max(second(p1, p2, p3));
    let n = ((3.0 * m) / (4.0 * tolerance)).sqrt().ceil();
    // A curvature too large for f64 is infinite (never NaN: the inputs are finite) and lands on n_max.
    if n.is_nan() || n > f64::from(n_max) {
        return n_max;
    }
    (n as u32).max(1)
}

/// The vertex count of the canonical polygon of a disc of radius `r` at `tolerance`:
/// `max(8, 4 · ceil((π/4) · sqrt(r / (2τ))))`, so its sagitta error is at most τ.
///
/// The guarantee holds only within the budget: when that count is above `n_max` (rounded down to a
/// multiple of 4, and never below 8), the result is [`DiscRefusal::OverBudget`] and the caller
/// decides (refuse the input, or draw the capped polygon and say so). Checked in this order: a
/// radius or tolerance that is not finite, or a tolerance that is not positive, is
/// [`DiscRefusal::InvalidInput`]; then a radius that is not positive gives 8.
pub fn disc_vertex_count(r: f64, tolerance: f64, n_max: u32) -> Result<u32, DiscRefusal> {
    if !(r.is_finite() && tolerance.is_finite() && tolerance > 0.0) {
        return Err(DiscRefusal::InvalidInput);
    }
    if r <= 0.0 {
        return Ok(8);
    }
    let cap = (n_max / 4 * 4).max(8);
    let quarter = (std::f64::consts::FRAC_PI_4 * (r / (2.0 * tolerance)).sqrt()).ceil();
    if quarter.is_nan() || quarter > f64::from(cap / 4) {
        return Err(DiscRefusal::OverBudget { cap });
    }
    Ok((4 * quarter as u32).max(8))
}

/// Why [`disc_vertex_count`] gave no count.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DiscRefusal {
    /// The radius or tolerance is not finite, or the tolerance is not positive.
    InvalidInput,
    /// Keeping within the tolerance needs more than `cap` vertices.
    OverBudget { cap: u32 },
}

impl Explain for DiscRefusal {
    fn message(&self) -> Message {
        match self {
            DiscRefusal::InvalidInput => Message::new("A circle has a radius or tolerance that is not a finite number, or a tolerance that is not positive."),
            DiscRefusal::OverBudget { cap } => Message::new("A circle is too large for its detail: it would need more than {cap} points.").with("cap", *cap),
        }
    }
}

impl fmt::Display for DiscRefusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message().english())
    }
}

impl std::error::Error for DiscRefusal {}
