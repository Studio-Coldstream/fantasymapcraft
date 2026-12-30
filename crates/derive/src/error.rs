//! Why a derivation, a registration or a display list was refused (the error contract of
//! `base::message`).

use std::fmt;

use fantasymapcraft_base::{Arg, Explain, Message, ObjectId};
use fantasymapcraft_brush::BrushError;
use fantasymapcraft_doc::MapKind;
use fantasymapcraft_geom::GeomError;
use fantasymapcraft_lines::LinesError;
use fantasymapcraft_pack::{Mode, PackError};
use fantasymapcraft_text::TextError;

/// A refusal from `derive`. Nothing is clamped, dropped or substituted without saying so: a
/// derivation that runs out of budget or is cancelled says which, and the engine decides what the
/// view shows meanwhile (HP-11 rule 11).
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum DeriveError {
    /// The work was cancelled through its [`crate::CancelToken`].
    Cancelled,
    /// The work needs more than its budget of `max` steps.
    OverBudget {
        max: u64,
    },
    /// The work stopped where it would have taken more than the `max` bytes it was given: `needed`, and more for what it had not
    /// come to ([`crate::Work::in_room`]).
    OutOfRoom {
        needed: u64,
        max: u64,
    },
    /// A value is outside its allowed range.
    OutOfRange {
        field: &'static str,
    },
    /// A list has more than `max` items; nothing past the cap was read.
    TooMany {
        field: &'static str,
        max: u64,
    },
    /// A derivation id that is empty, too long, or has characters other than `a-z`, `0-9`, `.`,
    /// `_`.
    BadId,
    /// Two derivations share an id.
    DuplicateDerivation {
        id: &'static str,
    },
    /// A derivation reads one that is not registered.
    UnknownInput {
        id: &'static str,
        input: &'static str,
    },
    /// The derivations read each other in a cycle; `id` is one of them.
    Cycle {
        id: &'static str,
    },
    /// The derivation is not in the graph it was run against.
    Unregistered {
        id: &'static str,
    },
    /// The look is for another kind of map.
    WrongLook {
        map: MapKind,
        look: Mode,
    },
    /// The pack has no look with this id.
    UnknownLook {
        id: String,
    },
    /// The look itself is not valid.
    Look(PackError),
    /// A layer names an object the map does not have (the map's own checks prevent this).
    MissingObject {
        id: ObjectId,
    },
    /// A display list refers to a clip or symbol it does not define.
    UnknownRef {
        what: &'static str,
    },
    /// Groups in a display list nest deeper than allowed.
    TooDeep {
        max: u64,
    },
    Geom(GeomError),
    /// A font given for labels was refused (`text`'s reason).
    Font(TextError),
    /// `brush` refused a part of the drawing worked out on its own (a coast treatment worked out
    /// ahead: `GivenCoast::work_out_flat`).
    Brush(BrushError),
    /// `lines` refused a part worked out for another crate (a town's bridges, R6 C8).
    Lines(LinesError),
}

fn count(n: u64) -> i64 {
    i64::try_from(n).unwrap_or(i64::MAX)
}

fn literal(s: &str) -> Arg {
    Arg::Literal(s.to_owned())
}

fn mode_name(mode: Mode) -> &'static str {
    match mode {
        Mode::World => "World",
        Mode::City => "City",
        Mode::Battle => "Battle",
    }
}

impl Explain for DeriveError {
    fn message(&self) -> Message {
        use DeriveError as E;
        match self {
            E::Cancelled => Message::new("The work was cancelled."),
            E::OverBudget { max } => Message::new("The work needs more than its budget of {max} steps.").with("max", count(*max)),
            E::OutOfRoom { needed, max } => {
                Message::new("The work needs {needed} bytes of memory or more; it was given {max}.").with("needed", count(*needed)).with("max", count(*max))
            }
            E::OutOfRange { field } => Message::new("The value {field} is outside its allowed range.").with("field", literal(field)),
            E::TooMany { field, max } => Message::new("The list {field} has more than {max} items.").with("field", literal(field)).with("max", count(*max)),
            E::BadId => Message::new("A derivation id must be 1 to 64 characters of lower-case letters, digits, dots and underscores."),
            E::DuplicateDerivation { id } => Message::new("Two derivations share the id {id}.").with("id", literal(id)),
            E::UnknownInput { id, input } => {
                Message::new("The derivation {id} reads {input}, which is not registered.").with("id", literal(id)).with("input", literal(input))
            }
            E::Cycle { id } => Message::new("The derivation {id} depends on its own output through a cycle.").with("id", literal(id)),
            E::Unregistered { id } => Message::new("The derivation {id} is not registered.").with("id", literal(id)),
            E::WrongLook { map, look } => {
                Message::new("A {look} look cannot style a {map} map.").with("look", literal(mode_name(*look))).with("map", literal(map.english()))
            }
            E::UnknownLook { id } => Message::new("The package has no look {id}.").with("id", literal(id)),
            E::Look(e) => e.message(),
            E::MissingObject { id } => Message::new("A layer lists the object {id}, which the map does not have.").with("id", literal(&id.to_string())),
            E::UnknownRef { what } => Message::new("The display list uses a {what} it does not define.").with("what", literal(what)),
            E::TooDeep { max } => Message::new("Groups in a display list may be nested at most {max} deep.").with("max", count(*max)),
            E::Geom(e) => e.message(),
            E::Font(e) => e.message(),
            E::Brush(e) => e.message(),
            E::Lines(e) => e.message(),
        }
    }
}

impl fmt::Display for DeriveError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message().english())
    }
}

impl std::error::Error for DeriveError {}

impl From<LinesError> for DeriveError {
    fn from(e: LinesError) -> Self {
        DeriveError::Lines(e)
    }
}

impl From<GeomError> for DeriveError {
    fn from(e: GeomError) -> Self {
        DeriveError::Geom(e)
    }
}

impl From<PackError> for DeriveError {
    fn from(e: PackError) -> Self {
        DeriveError::Look(e)
    }
}

impl From<BrushError> for DeriveError {
    fn from(e: BrushError) -> Self {
        DeriveError::Brush(e)
    }
}

impl From<TextError> for DeriveError {
    fn from(e: TextError) -> Self {
        DeriveError::Font(e)
    }
}
