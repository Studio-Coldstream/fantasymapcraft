//! Why rows or a wall gave no result (the error contract of `base::message`).

use std::fmt;

use fantasymapcraft_base::{Arg, Explain, Message, ObjectId};
use fantasymapcraft_geom::GeomError;

use crate::StepKey;

/// A refusal from `city`. Inputs are checked and work is charged before it is done; nothing is
/// silently cut short.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum CityError {
    /// A setting is not a finite number in its range.
    Parameter { name: &'static str, value: f64, min: f64, max: f64 },
    /// A row's style has no house kinds, or more than [`crate::MAX_KINDS`].
    Kinds { got: usize, max: usize },
    /// Two streets have one id.
    StreetTwice { street: ObjectId },
    /// A street has fewer than two steps.
    TooFewSteps { street: ObjectId },
    /// A step key starts two stretches, or ends two: houses would share a key.
    StepTwice { step: StepKey },
    /// A street's curved line does not run from each step to the next.
    Spans { street: ObjectId },
    /// A row names a street, steps or a style that are not there.
    Row { street: ObjectId },
    /// Two rows want one side of one stretch.
    RowTwice { street: ObjectId },
    /// A quarter names a style that is not there, or two quarters have one id.
    Quarter { quarter: ObjectId },
    /// A wall has fewer than two steps on different spots.
    WallSteps,
    /// Two steps of a wall have one key.
    WallStepTwice { step: StepKey },
    /// A point lies outside the map's limits.
    Geom(GeomError),
    /// More of `what` than the budget allows.
    TooMany { what: &'static str, needed: u64, max: u64 },
    /// The streets and shapes lie so thickly together that working out what stands between them would pass the budget.
    TooMuchWork { max: u64 },
}

fn count(n: u64) -> i64 {
    n.try_into().unwrap_or(i64::MAX)
}

impl Explain for CityError {
    fn message(&self) -> Message {
        match self {
            CityError::Parameter { name, value, min, max } => Message::new("The setting {name} is {value}; it must be a number from {min} to {max}.")
                .with("name", Arg::Literal((*name).to_owned()))
                .with("value", *value)
                .with("min", *min)
                .with("max", *max),
            CityError::Kinds { got, max } => Message::new("A row of houses needs from one to {max} kinds of house, not {got}.")
                .with("got", count(*got as u64))
                .with("max", count(*max as u64)),
            CityError::StreetTwice { street } => Message::new("The street {street} is listed twice.").with("street", Arg::Literal(street.to_string())),
            CityError::TooFewSteps { street } => Message::new("The street {street} needs at least two steps.").with("street", Arg::Literal(street.to_string())),
            CityError::StepTwice { step } => Message::new("Two stretches of street leave the step {step} the same way.").with("step", i64::from(step.0)),
            CityError::Spans { street } => {
                Message::new("The line of the street {street} does not run from step to step.").with("street", Arg::Literal(street.to_string()))
            }
            CityError::Row { street } => Message::new("A row of houses on the street {street} names a street, step or style that is not there.")
                .with("street", Arg::Literal(street.to_string())),
            CityError::RowTwice { street } => {
                Message::new("Two rows of houses want the same side of the street {street}.").with("street", Arg::Literal(street.to_string()))
            }
            CityError::Quarter { quarter } => {
                Message::new("The quarter {quarter} is listed twice or names a style that is not there.").with("quarter", Arg::Literal(quarter.to_string()))
            }
            CityError::WallSteps => Message::new("A wall needs at least two steps on different spots."),
            CityError::WallStepTwice { step } => Message::new("Two steps of the wall have the key {step}.").with("step", i64::from(step.0)),
            CityError::Geom(e) => e.message(),
            CityError::TooMany { what, needed, max } => {
                Message::new("Streets, houses and walls: {needed} {what} are more than {max}. Use fewer or shorter ones.")
                    .with("what", Arg::Literal((*what).to_owned()))
                    .with("needed", count(*needed))
                    .with("max", count(*max))
            }
            CityError::TooMuchWork { max } => {
                Message::new("These streets and shapes lie too thickly together to work out what stands between them (more than {max} checks).")
                    .with("max", count(*max))
            }
        }
    }
}

impl fmt::Display for CityError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message().english())
    }
}

impl std::error::Error for CityError {}

impl From<GeomError> for CityError {
    fn from(e: GeomError) -> Self {
        CityError::Geom(e)
    }
}

/// `value` if it is finite and within `min..=max`, else the refusal naming it.
pub(crate) fn within(name: &'static str, value: f64, min: f64, max: f64) -> Result<f64, CityError> {
    if value.is_finite() && (min..=max).contains(&value) { Ok(value) } else { Err(CityError::Parameter { name, value, min, max }) }
}
