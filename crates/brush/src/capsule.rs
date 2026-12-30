//! The tapered capsule (CONCEPT B.1): the one definition of a segment's body, shared by the dry
//! evaluator here and the wet shader (P1-G2), which is checked against the same test vectors
//! (`testdata/capsule_vectors.json`).
//!
//! A segment runs from `a` to `b` with radius `r0` at `a` and `r1` at `b`, changing linearly. A
//! disc of that radius swept along it covers the convex hull of the two end discs, or the larger
//! disc alone when it contains the other. [`capsule_depth`] gives, for a point `p`, the pass depth
//! `d_seg(p) = max over s in [0, L] of (r(s) − |p − c(s)|)` and the `s` that attains it: `d_seg > 0`
//! exactly inside the body, and outside it `−d_seg` is the distance to the body.
//!
//! Only `+ − × ÷` and `sqrt` are used, in the order written here, so finite inputs give the same
//! bits on every target (`base::canon`). Units are the caller's (the evaluator uses grid quanta).

/// A segment of a stroke with a radius at each end. Coordinates and radii share one unit.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TaperedSeg {
    pub a: [f64; 2],
    pub b: [f64; 2],
    /// Radius at `a`.
    pub r0: f64,
    /// Radius at `b`.
    pub r1: f64,
}

fn length(x: f64, y: f64) -> f64 {
    (x * x + y * y).sqrt()
}

/// The pass depth of `p` in `seg` and the distance `s*` from `a` along the segment, in `[0, L]`,
/// where it is attained: `(depth, s_star)`.
///
/// With `L = |b − a|`, `k = (r1 − r0) / L`, `x = (p − a)·e` and `y = |(p − a) × e|` for the unit
/// direction `e`:
///
/// - `L = 0`: the body is the larger end disc, `depth = max(r0, r1) − |p − a|` and `s* = 0`;
/// - `|k| ≥ 1` (one end disc contains the other): `depth = max(r0 − |p − a|, r1 − |p − b|)`, and
///   `s*` is the end that attains it, `L` on a tie (the later end);
/// - otherwise `s° = x + k·y / sqrt((1 − k)·(1 + k))`, `s* = clamp(s°, 0, L)` and
///   `depth = r0 + k·s* − sqrt((x − s*)² + y²)`.
///
/// The maximiser is not the nearest centre-line point when the radius varies. Never panics. The
/// result is promised for finite inputs whose squares do not overflow; anything else gives numbers
/// that mean nothing (NaN included).
pub fn capsule_depth(seg: &TaperedSeg, p: [f64; 2]) -> (f64, f64) {
    let [ax, ay] = seg.a;
    let (dx, dy) = (seg.b[0] - ax, seg.b[1] - ay);
    let (px, py) = (p[0] - ax, p[1] - ay);
    let len = length(dx, dy);
    let from_a = seg.r0 - length(px, py);
    if len.is_nan() || len <= 0.0 {
        return (seg.r0.max(seg.r1) - length(px, py), 0.0);
    }
    let k = (seg.r1 - seg.r0) / len;
    if k.is_nan() || k.abs() >= 1.0 {
        let from_b = seg.r1 - length(p[0] - seg.b[0], p[1] - seg.b[1]);
        return if from_b >= from_a { (from_b, len) } else { (from_a, 0.0) };
    }
    let (ex, ey) = (dx / len, dy / len);
    let x = px * ex + py * ey;
    let y = (px * ey - py * ex).abs();
    let s_free = x + k * y / ((1.0 - k) * (1.0 + k)).sqrt();
    // `len` is positive and not NaN here, so the bounds are in order.
    let s = if s_free.is_nan() { 0.0 } else { s_free.clamp(0.0, len) };
    (seg.r0 + k * s - length(x - s, y), s)
}
