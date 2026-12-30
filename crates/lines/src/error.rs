//! Why a river or a route gave no result (the error contract of `base::message`).

use std::fmt;

use fantasymapcraft_base::{Explain, Message};
use fantasymapcraft_geom::GeomError;

/// A refusal from `lines`. Every call checks its inputs and refuses before it does the work;
/// nothing is clamped or dropped without saying so.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub enum LinesError {
    /// A parameter is not a finite number in its range.
    Parameter { name: &'static str, value: f64, min: f64, max: f64 },
    /// Fewer than two distinct steps.
    TooFewSteps,
    /// More steps than the budget allows.
    TooManySteps { got: usize, max: usize },
    /// The line is so long for its wavelength that it would need more than `max` samples.
    TooLong { needed: usize, max: usize },
    /// A smooth route needs more flattened points than its sample budget.
    CurveSamples { needed: usize, max: usize },
    /// More dashes than the budget allows.
    TooManyDashes { needed: usize, max: usize },
    /// The shape encloses no area at the stored grid's resolution.
    Empty,
    /// A river names a recipe version this build does not know.
    Recipe { version: u32 },
    /// A version-2 river's outline stays in `parts` pieces after its joint rounds: it folds onto
    /// itself too tightly for its width.
    InPieces { parts: usize },
    /// A line and the edges of an area meet in more pairs (by their bounds) than `max`.
    Crossings { max: usize },
    /// The caller's meter stopped the work: its allowance ran out, or it was cancelled.
    Stopped,
    /// A geometry operation refused.
    Geom(GeomError),
}

fn count(n: usize) -> i64 {
    i64::try_from(n).unwrap_or(i64::MAX)
}

impl Explain for LinesError {
    fn message(&self) -> Message {
        match self {
            LinesError::Parameter { name, value, min, max } => Message::new("The setting {name} is {value}; it must be a number from {min} to {max}.")
                .with("name", fantasymapcraft_base::Arg::Literal((*name).to_owned()))
                .with("value", *value)
                .with("min", *min)
                .with("max", *max),
            LinesError::TooFewSteps => Message::new("A line needs at least two different points."),
            LinesError::TooManySteps { got, max } => {
                Message::new("A line may have at most {max} points, not {got}.").with("got", count(*got)).with("max", count(*max))
            }
            LinesError::TooLong { needed, max } => Message::new(
                "This river is too long for its meander wavelength: it would need {needed} points, more than {max}. Use a longer wavelength or a shorter line.",
            )
            .with("needed", count(*needed))
            .with("max", count(*max)),
            LinesError::CurveSamples { needed, max } => {
                Message::new("This curve would need {needed} points, more than {max}. Use fewer points or a straighter route.")
                    .with("needed", count(*needed))
                    .with("max", count(*max))
            }
            LinesError::TooManyDashes { needed, max } => {
                Message::new("This route would need {needed} dashes, more than {max}. Use longer dashes or a shorter route.")
                    .with("needed", count(*needed))
                    .with("max", count(*max))
            }
            LinesError::Empty => Message::new("This line is too thin to draw anything."),
            LinesError::Recipe { version } => Message::new("This river is drawn by recipe version {version}, which this version of the app does not know.")
                .with("version", i64::from(*version)),
            LinesError::InPieces { parts } => Message::new(
                "This river folds onto itself too tightly to draw as one area (it comes out in {parts} pieces). Move a step or lower the irregularity.",
            )
            .with("parts", count(*parts)),
            LinesError::Crossings { max } => Message::new(
                "This line runs past too many edges of the water to work out where it crosses them: more than {max}. Use a shorter line or simpler water.",
            )
            .with("max", count(*max)),
            LinesError::Stopped => Message::new("Working out where this line crosses the water was stopped before it ended."),
            LinesError::Geom(e) => e.message(),
        }
    }
}

impl fmt::Display for LinesError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message().english())
    }
}

impl std::error::Error for LinesError {}

impl From<GeomError> for LinesError {
    fn from(e: GeomError) -> Self {
        LinesError::Geom(e)
    }
}

/// `value` if it is finite and within `min..=max`, else the refusal naming it.
pub(crate) fn within(name: &'static str, value: f64, min: f64, max: f64) -> Result<f64, LinesError> {
    if value.is_finite() && (min..=max).contains(&value) { Ok(value) } else { Err(LinesError::Parameter { name, value, min, max }) }
}
