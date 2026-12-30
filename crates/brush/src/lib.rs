//! FantasyMapCraft `brush` (layer 4): the brush evaluator (CONCEPT §2, Appendix B; HP-00).
//!
//! Unstable: built for the P1 feel rig, and it changes with it.
//!
//! What exists (P1 PRs 1, 3, 4, 5 and 6, and P1-C2), headless and on canonical arithmetic (CONCEPT B.6, architecture §4.3):
//!
//! - [`capsule`]: [`capsule_depth`], the exact tapered capsule of B.1 for the round nib: the one
//!   primitive the dry body here and the wet shader share;
//! - [`spine`]: [`Spine`], the centripetal Catmull-Rom curve through a ribbon's knots, flattened by
//!   B.6's rule into a chain of points, incrementally and independent of how the knots arrive;
//! - [`dynamics`]: the monotone piecewise-cubic curve and the `input → curve → output` maps for
//!   the inputs `Pressure` and `Speed` and the outputs `Size`, `Load` and `Roughness`;
//! - [`chain`]: [`Evaluator`] and [`Chain`], the radius at every point from the recipe's size (fixed
//!   on the map by the ribbon's draw scale), the dynamics, the smallest size, the end taper on the
//!   current end and the Hand's out-taper;
//! - [`incremental`]: [`IncrementalChain`], the same chain for a growing stroke at a cost that
//!   follows the new knots: the stable segments kept, the provisional tail recomputed;
//! - [`mod@body`]: [`fn@body`] and [`ribbon_body`], the dry body as canonical polygons, and
//!   [`segment_has_area`], its rule for whether one segment adds area, which the wet pass follows;
//! - [`hand`]: the adapter to `stroke`'s Hand: a recipe's hand settings as the Hand's override
//!   (and the rule for which count as set), the mouse's speed-to-pressure map and tapers, the
//!   out-taper of mouse and touch ribbons, and knots converted without loss (P1 PR 7).
//!
//! The lattice looks are `fantasymapcraft-marks` and the region target with its consequences
//! `fantasymapcraft-region`; both build on this crate's chain and body (R3.9).
//!
//! What does not exist yet, and is refused rather than approximated: the elliptical nib; the
//! inputs `TiltAltitude`, `TiltAzimuth`, `Direction`, `Twist`, `Distance` and `Random`; the
//! outputs `NibAngle`, `Softness` and `Scatter`; `Feather`; a lattice look on a region; a mark
//! brush on a region; a `Roughness` map on a region's edge. Not here at all yet: other consequences
//! (HP-02's treatments: wobble, dashes, several ripples, shallows) and lines of separate objects
//! merged; the wet lattice looks on the GPU (P1-G2b); for regions, changing or removing an entry
//! below the top, reorder, settling and base runs made by it, booleans restricted to cells, ring
//! and region ids, and `Modulate` (P1b and later). The `softness` override of a stroke is read by nothing here.
//!
//! **Test vectors.** `testdata/capsule_vectors.json` is our own work: segments and points chosen
//! by hand (B.1's counter-example among them), with the depth and `s*` this crate's
//! [`capsule_depth`] gives for them in `f64`, as decimals and as bit patterns. The crate's tests
//! check it, and the wet shader's tests (P1-G2) read the same file. A bit pattern there is a
//! number written in hexadecimal, most significant digit first (`f64::to_bits`), so it does not
//! depend on byte order; a test that hands the values to a shader as bytes serialises them itself,
//! with `to_le_bytes`.

#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::unimplemented, clippy::todo, clippy::unreachable)]

pub mod body;
pub mod capsule;
pub mod chain;
pub mod dynamics;
mod error;
pub mod hand;
pub mod incremental;
pub mod spine;

pub use body::{BodyBudget, DEFAULT_MAX_CHAIN_VERTICES, DEFAULT_MAX_DISC_VERTICES, body, ribbon_body, segment_has_area};
pub use capsule::{TaperedSeg, capsule_depth};
pub use chain::{Chain, ChainVertex, Evaluator, OutTaper, SPEED_FULL_PX_PER_S, Segment};
pub use dynamics::{Dynamics, Inputs, MIN_CURVE_STEP, MonotoneCurve, Outputs};
pub use error::BrushError;
pub use incremental::IncrementalChain;
pub use spine::{Spine, SpinePoint};

/// The version of this crate's algorithms (spine, dynamics, dry body): stored results name it
/// beside the Hand's `HAND_VERSION`, and it changes whenever the same ribbon and recipe would give
/// a different body or region. 2: `geom`'s booleans pair the edges at a point where a result's
/// boundary touches itself by a rule of that point alone (P1b-O1b), so such a body's or outline's
/// rings can differ from version 1's.
pub const ALGORITHM_VERSION: u32 = 2;
