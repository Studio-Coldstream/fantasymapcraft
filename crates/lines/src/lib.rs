//! FantasyMapCraft `lines` (layer 4, rank 40): the geometry of rivers and routes, the same bit
//! for bit on every target (architecture §4.3; HP-06; decisions D55, D56).
//!
//! - [`river`]: the river line tool's river (D56). A few steps (a polyline) and a
//!   [`RiverPreset`] (meander amplitude and wavelength, mouth width, taper, jaggedness,
//!   irregularity, seed, and the recipe version that draws it, D100) give a centreline that
//!   winds along every step, a width profile that is widest at the mouth and runs out to a long
//!   sharp point at the source, its two banks and its outline;
//! - [`confluence`]: how a river that ends in another narrows into its water ([`river_into`]);
//! - [`route`]: roads, trails and sea routes: a casing, a fill and dashes laid out by arc length
//!   per stored span. Straight routes keep dashes outside the edited spans unchanged; smooth
//!   routes also reshape adjacent spans whose shared tangents changed;
//! - [`bridge`]: where a line crosses water (by arc length, how steeply), a street's bridges there
//!   (deck, parapets with wings, shadow on the water) and a pier's band (R6 C8);
//! - [`junction`]: where a point meets a route, exactly on the grid: the nearest point of its
//!   steps and where two segments cross (R5 LI5a's road networks snap and join with them);
//! - [`LinesBudget`]: the bounds every call checks before it does work;
//! - [`LinesError`]: why a call gave no result.
//!
//! Pure functions of their inputs: no document, no commands, no I/O (those are LI2 and LI3).
//! Arithmetic is IEEE `+ − × ÷ sqrt` and `base::canon`'s sine and cosine, in a fixed order, so
//! results agree on every target; seeded variation comes from a SplitMix64 hash of the seed.

#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::unimplemented, clippy::todo, clippy::unreachable)]

pub mod bridge;
pub mod confluence;
mod curve;
mod error;
pub mod junction;
mod noise;
mod path;
pub mod river;
pub mod route;

use fantasymapcraft_base::Mu;
use fantasymapcraft_geom::BooleanBudget;

pub use curve::{MAX_SPAN_SEGMENTS, Span, route_spans};
pub use error::LinesError;
pub use river::{Mouth, RECIPE_VERSION, River, RiverPreset, river, river_into};
pub use route::{Dash, DashPattern, Route, RouteStyle, curved_route, flattened_route, route};

/// The most steps a river or route takes.
pub const MAX_STEPS: usize = 4096;
/// The most centreline samples a river or smooth route may need.
pub const MAX_SAMPLES: usize = 1 << 18;
/// The most dashes one route may have.
pub const MAX_DASHES: usize = 1 << 18;
/// The most rounds of joints a version-2 river's outline in parts gets.
pub const MAX_JOINT_ROUNDS: u32 = 3;

/// The bounds a call is checked against before it does any work. Every field is clamped to the
/// crate's ceilings ([`MAX_STEPS`], [`MAX_SAMPLES`], [`MAX_DASHES`], [`MAX_JOINT_ROUNDS`])
/// whatever a caller sets.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LinesBudget {
    /// Most steps (polyline points) in one river or route.
    pub max_steps: usize,
    /// Most centreline samples for one river or smooth route. Rivers estimate before sampling;
    /// routes check each bounded span before retaining it.
    pub max_samples: usize,
    /// Most dashes one route may have, counted before any is built.
    pub max_dashes: usize,
    /// The boolean that resolves an outline, a casing or a fill.
    pub boolean: BooleanBudget,
    /// The flattening tolerance of round joins and caps.
    pub tolerance: Mu,
    /// Rounds of joints a version-2 river's outline in parts gets before it is refused
    /// ([`LinesError::InPieces`]).
    pub joint_rounds: u32,
}

impl Default for LinesBudget {
    fn default() -> Self {
        Self {
            max_steps: 1024,
            max_samples: 1 << 16,
            max_dashes: 1 << 16,
            boolean: BooleanBudget::default(),
            tolerance: Mu(0.05),
            joint_rounds: MAX_JOINT_ROUNDS,
        }
    }
}

impl LinesBudget {
    pub(crate) fn steps(&self) -> usize {
        self.max_steps.min(MAX_STEPS)
    }

    pub(crate) fn samples(&self) -> usize {
        self.max_samples.min(MAX_SAMPLES)
    }

    pub(crate) fn dashes(&self) -> usize {
        self.max_dashes.min(MAX_DASHES)
    }

    pub(crate) fn joint_rounds(&self) -> u32 {
        self.joint_rounds.min(MAX_JOINT_ROUNDS)
    }
}
