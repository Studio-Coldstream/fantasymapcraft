//! FantasyMapCraft `stroke` (layer 1): the Hand, which conditions timestamped pen, mouse, touch and
//! agent samples into the knots a ribbon stores (CONCEPT §2.7, §2.8).
//!
//! Unstable: the local incubation of the `craft-stroke` candidate (architecture §1.5). It depends on
//! `base` only, so it can move to craft-libs unchanged; names and constants may change until then.
//!
//! ```text
//! samples ─► de-jitter (1€ filter, in screen pixels) ─► stabiliser ─► knot writer
//!                                                             └─► predictor (display only)
//! ```
//!
//! **Knots are a function of the sample sequence alone**, including each sample's own view scale:
//! not of how the samples were batched into [`Hand::push`] calls, of frame timing or of the target.
//! All arithmetic is `+ − × ÷ sqrt` on `f64` in a fixed order and half-even rounding to the grid
//! (CONCEPT B.6), so the same samples give the same knots bit for bit everywhere.
//!
//! - [`params`]: [`HandParams`], the device defaults ([`DeviceDefaults`]) and their precedence;
//! - [`hand`]: [`Hand`], with `push`, `flush`, the lag query and the rules it follows;
//! - [`knot`]: [`HandKnot`], which mirrors `brush-model`'s `Knot` field for field;
//! - [`taper`]: the mouse and touch tapers, shared with the evaluator (`brush`); the out-taper reaches
//!   the wet pass through the brush chain's radii.
//!
//! Not here: device calibration (the GUI's, before the Hand), the brush's dynamics curves, linked
//! parts of 2,048 knots (the engine's), and `Ribbon::from_path`'s hand model (a later PR).

#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::unimplemented, clippy::todo, clippy::unreachable)]

mod error;
pub mod hand;
pub mod knot;
pub mod params;
pub mod taper;

pub use error::HandError;
pub use hand::{Hand, HandState, Lag, MAX_DURATION_MS, MAX_SAMPLES, MAX_SCALE, MIN_DT_MS, MIN_SCALE, SpeedToPressure, Tail};
pub use knot::{HandKnot, Point, TILT_QUARTER_TURN};
pub use params::{
    DEJITTER_LIGHT, DEJITTER_MEDIUM, Device, DeviceDefaults, HandOverride, HandParams, MAX_ADAPTIVE_REF_SPEED, MAX_ADAPTIVE_TAU_MS, MAX_BETA, MAX_CUTOFF_HZ,
    MAX_FRAME_MS, MAX_PREDICTION_MS, MAX_SPACING_PX, MAX_STRING_PX, MAX_TAPER_PX, MIN_ADAPTIVE_REF_SPEED, MIN_CUTOFF_HZ, MIN_DEJITTER, MIN_FRAME_MS,
    MIN_SPACING_PX, MOUSE_STRING_PX, MOUSE_TAPER_PX, MouseTaper, ONE_FRAME_MS, Stabiliser, Tuning,
};
pub use taper::{TAPER_END_FACTOR, taper_in_factor, taper_out_factor};

/// The version of the Hand's rules and constants. A ribbon stores it (`hand_version`); it changes
/// whenever the same samples and parameters would give different knots.
pub const HAND_VERSION: u32 = 1;
