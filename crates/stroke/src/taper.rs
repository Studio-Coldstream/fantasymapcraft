//! The tapers a mouse or touch stroke is given instead of a pen's pressure falling away at its
//! ends (CONCEPT §2.7).
//!
//! - The **in-taper** depends only on the distance from the stroke's start, which never changes
//!   once drawn, so the Hand multiplies it into a knot's pressure when the knot is written.
//! - The **out-taper** depends on where the stroke will end. It is **not written into knots**: the
//!   evaluator (`brush`) applies [`taper_out_factor`] to the distance from the ribbon's current end
//!   (the wet pass then meets it only through the chain's radii), exactly as it applies the brush's
//!   end taper (CONCEPT §2.8: "the tip is always drawn as an end"). A final knot is therefore never
//!   rewritten.
//!
//! Both use one shape, a cubic ease (`3t² − 2t³`), which is a polynomial (CONCEPT B.6).

/// The factor at the very end of a taper.
pub const TAPER_END_FACTOR: f64 = 0.0;

fn ease(distance: f64, length: f64) -> f64 {
    if length.is_nan() || length <= 0.0 || distance >= length {
        return 1.0;
    }
    if distance.is_nan() || distance <= 0.0 {
        return TAPER_END_FACTOR;
    }
    let t = distance / length;
    TAPER_END_FACTOR + (1.0 - TAPER_END_FACTOR) * (t * t * (3.0 - 2.0 * t))
}

/// The pressure factor `distance_from_start` along the stroke, for an in-taper of length
/// `taper_in` (same unit): [`TAPER_END_FACTOR`] at the start, rising to 1 at `taper_in` and
/// beyond. A length of 0 is no taper.
pub fn taper_in_factor(distance_from_start: f64, taper_in: f64) -> f64 {
    ease(distance_from_start, taper_in)
}

/// The pressure factor `distance_from_end` before the ribbon's current end, for an out-taper of
/// length `taper_out` (same unit): [`TAPER_END_FACTOR`] at the end, rising to 1 at `taper_out` and
/// beyond. A length of 0 is no taper.
pub fn taper_out_factor(distance_from_end: f64, taper_out: f64) -> f64 {
    ease(distance_from_end, taper_out)
}
