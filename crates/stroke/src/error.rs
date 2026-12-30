//! Why the Hand refused its parameters or a batch of samples.

use std::fmt;

use fantasymapcraft_base::sample::BadSample;
use fantasymapcraft_base::{Explain, Message};

/// A refusal. A refused [`crate::Hand::push`] leaves the Hand exactly as it was.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HandError {
    /// A sample is not finite or has a pressure, tilt or twist outside its range.
    Sample(BadSample),
    /// A sample lies outside the map's extent.
    OutsideExtent,
    /// A sample's scale is outside [`crate::MIN_SCALE`] to [`crate::MAX_SCALE`].
    Scale,
    /// A sample is earlier than the last one accepted.
    EarlierTime,
    /// The stroke would last longer than [`crate::MAX_DURATION_MS`].
    TooLong,
    /// The stroke would have more than [`crate::MAX_SAMPLES`] distinct sample times.
    TooManySamples,
    /// A parameter is not finite or outside its range.
    Parameter { field: &'static str },
}

impl Explain for HandError {
    fn message(&self) -> Message {
        match self {
            HandError::Sample(bad) => bad.message(),
            HandError::OutsideExtent => Message::new("An input sample lies outside the map."),
            HandError::Scale => Message::new("An input sample has a zoom outside the supported range."),
            HandError::EarlierTime => Message::new("An input sample is earlier than the one before it."),
            HandError::TooLong => Message::new("The stroke lasts too long to be recorded as one stroke."),
            HandError::TooManySamples => Message::new("The stroke has too many input samples to be recorded as one stroke."),
            HandError::Parameter { field } => Message::new("The brush hand setting {field} is outside its range.").with("field", *field),
        }
    }
}

impl fmt::Display for HandError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message().english())
    }
}

impl std::error::Error for HandError {}

impl From<BadSample> for HandError {
    fn from(bad: BadSample) -> Self {
        HandError::Sample(bad)
    }
}
