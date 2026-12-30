//! Why no sheet was made (the error contract of `base::message`).

use std::fmt;

use fantasymapcraft_base::{Explain, Message};
use fantasymapcraft_doc::DocError;
use fantasymapcraft_geom::GeomError;

/// A refusal from `paper`. Everything is checked before any work is done; nothing is clamped or
/// dropped without saying so.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum PaperError {
    /// The sheet's parameters are not valid (as `doc` checks them).
    Invalid(DocError),
    /// The sheet asks for a recipe version this crate does not make.
    UnknownRecipe { version: u32 },
    /// The page's shorter side is below [`crate::MIN_SIDE_MU`] map units.
    PageTooSmall,
    /// A shape operation refused (the page outside the map's limits, among others).
    Geom(GeomError),
}

impl Explain for PaperError {
    fn message(&self) -> Message {
        match self {
            PaperError::Invalid(e) => e.message(),
            PaperError::UnknownRecipe { version } => {
                Message::new("This paper needs recipe version {version}, which this version of the app cannot draw.").with("version", i64::from(*version))
            }
            PaperError::PageTooSmall => {
                Message::new("The page is too small for paper: its shorter side must be at least {min} map units.").with("min", crate::MIN_SIDE_MU)
            }
            PaperError::Geom(e) => e.message(),
        }
    }
}

impl fmt::Display for PaperError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message().english())
    }
}

impl std::error::Error for PaperError {}

impl From<GeomError> for PaperError {
    fn from(e: GeomError) -> Self {
        PaperError::Geom(e)
    }
}
