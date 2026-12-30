//! Units (architecture §2.4): the map unit, the stored grid, and screen pixels.
//!
//! Geometry is stored on a grid of [`QUANTA_PER_MU`] quanta per map unit, as `i64`
//! ([`Quanta`]); conversions onto the grid round half to even ([`crate::canon`]). Every parameter
//! states its unit: map units ([`Mu`]) for sizes on the map, screen pixels ([`ScreenPx`]) for sizes
//! that stay the same on screen at every zoom.

use serde::{Deserialize, Serialize};

use crate::canon;

/// Grid quanta per map unit: stored coordinates are multiples of 1/1024 mu.
pub const QUANTA_PER_MU: i64 = 1024;

/// A length or coordinate in map units (mu).
#[derive(Clone, Copy, Debug, Default, PartialEq, PartialOrd, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Mu(pub f64);

/// A length in screen pixels (logical pixels, before the display's scale factor).
#[derive(Clone, Copy, Debug, Default, PartialEq, PartialOrd, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ScreenPx(pub f64);

/// A stored coordinate or length on the grid, in quanta of 1/[`QUANTA_PER_MU`] mu.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Quanta(pub i64);

impl Mu {
    /// The nearest grid value, ties to even; `None` when the value is not finite or does not fit
    /// in an `i64`. Whether it is inside the map's extent is [`crate::Limits`]' question.
    pub fn to_quanta(self) -> Option<Quanta> {
        // × 1024 is exact (a power of two), so only the rounding rounds.
        canon::to_grid(self.0 * QUANTA_PER_MU as f64).map(Quanta)
    }
}

impl Quanta {
    /// The value in map units; exact while |quanta| < 2⁵³, which every value inside
    /// [`crate::Limits`] is.
    pub fn to_mu(self) -> Mu {
        Mu(self.0 as f64 / QUANTA_PER_MU as f64)
    }
}
