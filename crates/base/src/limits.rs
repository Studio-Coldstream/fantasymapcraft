//! Limits that hold across the document model (architecture §2.4).
//!
//! Only the map's extent lives here: it keeps every stored coordinate inside the range the
//! polygon-boolean kernel computes in (`geom`'s `i32` engine at the fixed grid scale, which needs
//! coordinates within `±(2³⁰ − 1)` quanta). The budgets of particular
//! payloads (ribbons, knots, outline vertices, instances, label length) belong to the crates that
//! define them and to the bundle reader's bounded reads (§6.1).

use std::fmt;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::message::{Explain, Message};
use crate::units::{Mu, QUANTA_PER_MU, Quanta};

/// The default extent: coordinates within ±1,000,000 mu.
pub const DEFAULT_MAX_EXTENT_MU: i64 = 1_000_000;

/// The largest extent [`Limits::with_max_extent_mu`] accepts, 1,048,575 mu: its quanta stay
/// within `±(2³⁰ − 1)`, the range of the boolean kernel's `i32` engine.
pub const MAX_EXTENT_MU_CEILING: i64 = ((1 << 30) - 1) / QUANTA_PER_MU;

const _: () = assert!(DEFAULT_MAX_EXTENT_MU <= MAX_EXTENT_MU_CEILING);

/// The limits a map is checked against. Every value keeps its invariants: the only ways to make
/// one are [`Limits::default`], the checked setters, and deserialization, which goes through the
/// same checks.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(try_from = "RawLimits")]
#[schemars(!try_from, deny_unknown_fields)]
pub struct Limits {
    /// No `x` or `y` of the map is further than this from 0, in map units.
    #[schemars(range(min = 1, max = MAX_EXTENT_MU_CEILING))]
    max_extent_mu: i64,
}

/// `Limits` as written, before its checks.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawLimits {
    max_extent_mu: i64,
}

impl TryFrom<RawLimits> for Limits {
    type Error = BadExtent;

    fn try_from(raw: RawLimits) -> Result<Self, BadExtent> {
        Limits::default().with_max_extent_mu(raw.max_extent_mu)
    }
}

impl Default for Limits {
    fn default() -> Self {
        Self { max_extent_mu: DEFAULT_MAX_EXTENT_MU }
    }
}

impl Limits {
    /// These limits with another extent, which must be positive and at most
    /// [`MAX_EXTENT_MU_CEILING`].
    pub fn with_max_extent_mu(self, max_extent_mu: i64) -> Result<Self, BadExtent> {
        if (1..=MAX_EXTENT_MU_CEILING).contains(&max_extent_mu) { Ok(Self { max_extent_mu, ..self }) } else { Err(BadExtent { max_extent_mu }) }
    }

    /// The widest limits any map may have ([`MAX_EXTENT_MU_CEILING`]).
    pub fn widest() -> Self {
        Self { max_extent_mu: MAX_EXTENT_MU_CEILING }
    }

    /// Stored coordinates lie within `±max_extent_mu()` map units on both axes.
    pub fn max_extent_mu(&self) -> i64 {
        self.max_extent_mu
    }

    /// The extent in quanta: coordinates lie within `±max_extent_quanta()`, at most `2³⁰ − 1`.
    pub fn max_extent_quanta(&self) -> i64 {
        // At most the ceiling by construction, so the product cannot overflow.
        self.max_extent_mu * QUANTA_PER_MU
    }

    /// `Ok` if `q` lies within the extent.
    pub fn check_coordinate(&self, q: Quanta) -> Result<(), OutsideExtent> {
        let max = self.max_extent_quanta();
        if (-max..=max).contains(&q.0) { Ok(()) } else { Err(OutsideExtent { value: q.to_mu(), max_extent_mu: self.max_extent_mu }) }
    }
}

/// An extent that is not positive or is past [`MAX_EXTENT_MU_CEILING`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BadExtent {
    pub max_extent_mu: i64,
}

impl Explain for BadExtent {
    fn message(&self) -> Message {
        Message::new("A map extent of {value} map units is not allowed: it must be from 1 to {max} map units.")
            .with("value", self.max_extent_mu)
            .with("max", MAX_EXTENT_MU_CEILING)
    }
}

impl fmt::Display for BadExtent {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message().english())
    }
}

impl std::error::Error for BadExtent {}

/// A coordinate outside the map's extent.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OutsideExtent {
    pub value: Mu,
    pub max_extent_mu: i64,
}

impl Explain for OutsideExtent {
    fn message(&self) -> Message {
        Message::new("The coordinate {value} map units is outside the map, which ends at ±{max} map units.")
            .with("value", self.value.0)
            .with("max", self.max_extent_mu)
    }
}

impl fmt::Display for OutsideExtent {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message().english())
    }
}

impl std::error::Error for OutsideExtent {}
