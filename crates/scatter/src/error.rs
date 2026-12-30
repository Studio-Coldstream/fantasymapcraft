//! Why a fill or a spray gave no result (the error contract of `base::message`).

use std::fmt;

use fantasymapcraft_base::{Arg, Explain, Message};
use fantasymapcraft_doc::DocError;
use fantasymapcraft_geom::GeomError;

/// A refusal from `scatter`. Calls check inputs and work budgets before the work they bound;
/// the instance cap is checked after placement. No placed result is silently truncated.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum ScatterError {
    /// A fill area's own parameters are out of range (`doc`'s checks).
    Area(DocError),
    /// A parameter is not a finite number in its range.
    Parameter { name: &'static str, value: f64, min: f64, max: f64 },
    /// The footprints do not match the mix: one per mix item.
    Footprints { got: usize, mix: usize },
    /// The fill is kept on land, and no land was given.
    NoLand,
    /// The area spans more lattice cells than the budget allows (counted from its bounds).
    TooManyCells { needed: u64, max: u64 },
    /// A shape crosses so many rows of the lattice that bucketing its edges would pass the budget.
    ShapeTooComplex { needed: u64, max: u64 },
    /// A point lies outside the map's limits.
    Geom(GeomError),
    /// A shape (the area or a mask) has more vertices than the budget allows.
    TooManyVertices { got: usize, max: usize },
    /// The fill or spray would place more instances than the budget allows.
    TooManyInstances { needed: usize, max: usize },
    /// An area to re-derive has more instances (or its fresh fill more) than the budget allows.
    TooManyExisting { got: usize, max: usize },
    /// A spine is empty, or has more points than the budget allows.
    Spine { got: usize, max: usize },
    /// A spine is too long for its spacing: more stations than the budget allows.
    TooManyStations { needed: u64, max: u64 },
}

fn count(n: impl TryInto<i64>) -> i64 {
    n.try_into().unwrap_or(i64::MAX)
}

impl Explain for ScatterError {
    fn message(&self) -> Message {
        match self {
            ScatterError::Area(e) => e.message(),
            ScatterError::Parameter { name, value, min, max } => Message::new("The setting {name} is {value}; it must be a number from {min} to {max}.")
                .with("name", Arg::Literal((*name).to_owned()))
                .with("value", *value)
                .with("min", *min)
                .with("max", *max),
            ScatterError::Footprints { got, mix } => {
                Message::new("A fill needs one footprint for each of its {mix} symbols, not {got}.").with("got", count(*got)).with("mix", count(*mix))
            }
            ScatterError::NoLand => Message::new("This fill keeps its symbols on land, but no land was given."),
            ScatterError::TooManyCells { needed, max } => {
                Message::new("This area spans {needed} cells of its spacing, more than {max}. Use a wider spacing or a smaller area.")
                    .with("needed", count(*needed))
                    .with("max", count(*max))
            }
            ScatterError::ShapeTooComplex { needed, max } => {
                Message::new("A shape for placing symbols is too intricate for this spacing: its edges cross {needed} rows of cells, more than {max}.")
                    .with("needed", count(*needed))
                    .with("max", count(*max))
            }
            ScatterError::Geom(e) => e.message(),
            ScatterError::TooManyVertices { got, max } => {
                Message::new("A shape for placing symbols may have at most {max} points, not {got}.").with("got", count(*got)).with("max", count(*max))
            }
            ScatterError::TooManyInstances { needed, max } => {
                Message::new("This would place {needed} symbols, more than {max}. Use a wider spacing, a lower density or a smaller area.")
                    .with("needed", count(*needed))
                    .with("max", count(*max))
            }
            ScatterError::TooManyExisting { got, max } => {
                Message::new("This area has {got} symbols to re-derive, more than {max}. Split it into smaller areas.")
                    .with("got", count(*got))
                    .with("max", count(*max))
            }
            ScatterError::Spine { got, max } => {
                Message::new("A spray needs from one to {max} points along its path, not {got}.").with("got", count(*got)).with("max", count(*max))
            }
            ScatterError::TooManyStations { needed, max } => {
                Message::new("This spray is too long for its spacing: it would need {needed} steps, more than {max}.")
                    .with("needed", count(*needed))
                    .with("max", count(*max))
            }
        }
    }
}

impl fmt::Display for ScatterError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message().english())
    }
}

impl std::error::Error for ScatterError {}

impl From<GeomError> for ScatterError {
    fn from(e: GeomError) -> Self {
        ScatterError::Geom(e)
    }
}

impl From<DocError> for ScatterError {
    fn from(e: DocError) -> Self {
        ScatterError::Area(e)
    }
}

/// `value` if it is finite and within `min..=max`, else the refusal naming it.
pub(crate) fn within(name: &'static str, value: f64, min: f64, max: f64) -> Result<f64, ScatterError> {
    if value.is_finite() && (min..=max).contains(&value) { Ok(value) } else { Err(ScatterError::Parameter { name, value, min, max }) }
}
