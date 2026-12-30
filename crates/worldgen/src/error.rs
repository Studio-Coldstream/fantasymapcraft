//! Why a generation gave no result (the error contract of `base::message`).

use std::fmt;

use fantasymapcraft_base::{Arg, Explain, Message};
use fantasymapcraft_geom::GeomError;

/// A refusal from `worldgen`. Every parameter is checked before any work is done; nothing is
/// clamped or dropped without saying so.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum WorldgenError {
    /// A number parameter is not finite or outside its range.
    OutOfRange { param: &'static str, value: f64, min: f64, max: f64 },
    /// A count parameter is outside its range.
    CountOutOfRange { param: &'static str, value: u64, min: u64, max: u64 },
    /// The map's extent, or a sketch point, is outside the map's limits.
    OutsideLimits { param: &'static str },
    /// A sketch has too few or too many points.
    SketchPoints { count: usize, min: usize, max: usize },
    /// A sketch encloses no area, or none is left at its band.
    SketchEmpty,
    /// The result would have more than `cap` points: the sketch is too long for its band and
    /// detail, or the land too detailed.
    TooDetailed { cap: usize },
    /// The result would have more than `cap` rings: a sketch that crosses itself into too many
    /// pieces.
    TooManyRings { cap: usize },
    /// A river mouth is farther than its allowance from the sketch.
    MouthOffCoast { index: usize },
    /// A shape operation refused.
    Geom(GeomError),
    /// The caller's meter stopped the work: it was cancelled, or went past its budget.
    Stopped,
}

impl Explain for WorldgenError {
    fn message(&self) -> Message {
        match self {
            WorldgenError::OutOfRange { param, value, min, max } => Message::new("The parameter {param} is {value}; it must be a number from {min} to {max}.")
                .with("param", Arg::Literal((*param).to_owned()))
                .with("value", *value)
                .with("min", *min)
                .with("max", *max),
            WorldgenError::CountOutOfRange { param, value, min, max } => Message::new("The parameter {param} is {value}; it must be from {min} to {max}.")
                .with("param", Arg::Literal((*param).to_owned()))
                .with("value", i64::try_from(*value).unwrap_or(i64::MAX))
                .with("min", i64::try_from(*min).unwrap_or(i64::MAX))
                .with("max", i64::try_from(*max).unwrap_or(i64::MAX)),
            WorldgenError::OutsideLimits { param } => {
                Message::new("The {param} reaches outside the map's limits.").with("param", Arg::Literal((*param).to_owned()))
            }
            WorldgenError::SketchPoints { count, min, max } => Message::new("A sketch has {count} points; it must have from {min} to {max}.")
                .with("count", i64::try_from(*count).unwrap_or(i64::MAX))
                .with("min", i64::try_from(*min).unwrap_or(i64::MAX))
                .with("max", i64::try_from(*max).unwrap_or(i64::MAX)),
            WorldgenError::SketchEmpty => Message::new("The sketch encloses no land at this coast band: draw a larger outline or narrow the band."),
            WorldgenError::TooDetailed { cap } => {
                Message::new("The land would have more than {cap} points: lower the detail, widen the coast band or draw a smaller outline.")
                    .with("cap", i64::try_from(*cap).unwrap_or(i64::MAX))
            }
            WorldgenError::TooManyRings { cap } => {
                Message::new("The land would have more than {cap} separate shores: draw an outline that crosses itself less.")
                    .with("cap", i64::try_from(*cap).unwrap_or(i64::MAX))
            }
            WorldgenError::MouthOffCoast { index } => Message::new("River mouth {index} is too far from the sketched coast to open an inlet.")
                .with("index", i64::try_from(*index).unwrap_or(i64::MAX)),
            WorldgenError::Geom(e) => e.message(),
            WorldgenError::Stopped => Message::new("The work was stopped before it was done."),
        }
    }
}

impl fmt::Display for WorldgenError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message().english())
    }
}

impl std::error::Error for WorldgenError {}

impl From<GeomError> for WorldgenError {
    fn from(e: GeomError) -> Self {
        WorldgenError::Geom(e)
    }
}

/// `value` if it is finite and within `min..=max`, else the refusal naming `param`.
pub(crate) fn number(param: &'static str, value: f64, min: f64, max: f64) -> Result<f64, WorldgenError> {
    if value.is_finite() && (min..=max).contains(&value) { Ok(value) } else { Err(WorldgenError::OutOfRange { param, value, min, max }) }
}

/// `value` if it is within `min..=max`, else the refusal naming `param`.
pub(crate) fn count(param: &'static str, value: u32, min: u32, max: u32) -> Result<u32, WorldgenError> {
    if (min..=max).contains(&value) { Ok(value) } else { Err(WorldgenError::CountOutOfRange { param, value: value.into(), min: min.into(), max: max.into() }) }
}
