//! The Hand's knot: the conditioned input at a point of the spine, quantised (CONCEPT §2.1).
//!
//! [`HandKnot`] has the fields, units and ranges of `brush-model`'s `Knot`, so `brush` converts one
//! to the other field by field without loss. This crate does not depend on `brush-model` because it
//! may move to craft-libs.

use fantasymapcraft_base::canon::round_half_even;
use serde::{Deserialize, Serialize};

/// A quarter turn in tilt units (1/65,536 turn): a pen lying flat.
pub const TILT_QUARTER_TURN: i16 = 16384;

/// One knot. Knots store inputs, not outputs: width and load are the brush's to compute.
#[doc = "Unstable: mirrors brush-model's provisional `Knot`."]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HandKnot {
    /// Position on the map grid, in quanta (1/1024 map unit), rounded half to even.
    pub x: i64,
    pub y: i64,
    /// The material coordinate: arc length at drawing time in quanta. 0 at the first knot and
    /// greater at every later one.
    pub u: i64,
    /// Milliseconds since the previous knot; 0 at the first.
    pub dt_ms: u32,
    /// 0 to 65,535 for pressure 0 to 1.
    pub pressure: u16,
    /// Tilt from vertical in 1/65,536 turn, ±[`TILT_QUARTER_TURN`]; 0 where the device gives none.
    pub tilt_x: i16,
    pub tilt_y: i16,
    /// Rotation about the pen's axis in 1/65,536 turn; 0 where the device gives none.
    pub twist: u16,
    /// Pointer speed in quanta per second.
    pub speed: u32,
}

/// A point in map units: the predicted tip, which is never a knot.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Point {
    pub x: f64,
    pub y: f64,
}

/// Pressure 0 to 1 as 0 to 65,535, rounded half to even; anything not a number is 0.
pub(crate) fn quantise_pressure(p: f64) -> u16 {
    if p.is_nan() {
        return 0;
    }
    round_half_even(p.clamp(0.0, 1.0) * 65535.0) as u16
}

/// Tilt in turns as 1/65,536 turn, no further than flat.
pub(crate) fn quantise_tilt(turns: f32) -> i16 {
    let flat = f64::from(TILT_QUARTER_TURN);
    round_half_even(f64::from(turns) * 65536.0).clamp(-flat, flat) as i16
}

/// Twist in turns (0 up to 1) as 1/65,536 turn; a value that rounds up to a full turn is 0.
pub(crate) fn quantise_twist(turns: f32) -> u16 {
    let q = round_half_even(f64::from(turns) * 65536.0).clamp(0.0, 65536.0) as u32;
    (q % 65536) as u16
}

/// A non-negative value as a `u32`, rounded half to even and saturating.
pub(crate) fn saturating_u32(v: f64) -> u32 {
    if v.is_nan() {
        return 0;
    }
    round_half_even(v).clamp(0.0, f64::from(u32::MAX)) as u32
}
