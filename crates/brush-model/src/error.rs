//! Why a brush value was refused (the error contract of `base::message`).

use std::fmt;

use fantasymapcraft_base::sample::BadSample;
use fantasymapcraft_base::{Explain, Message, ObjectId};
use fantasymapcraft_geom::GeomError;

/// A refusal from `brush-model`'s static validation. Every stored value is checked whole before it
/// is used; nothing is clamped or dropped without saying so.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum BrushModelError {
    /// A value is not a finite number, or is outside its range.
    OutOfRange {
        field: &'static str,
    },
    /// A list has fewer than `min` or more than `max` items.
    Count {
        field: &'static str,
        found: u64,
        min: u64,
        max: u64,
    },
    /// A list read from data has more than `max` items; reading stopped there.
    TooMany {
        field: &'static str,
        max: u64,
    },
    /// Values that must increase along a list do not.
    NotIncreasing {
        field: &'static str,
    },
    /// Values that must run one way along a list (a monotone curve) both rise and fall.
    NotMonotone {
        field: &'static str,
    },
    /// A recipe written in a term-set version this build does not know.
    UnknownFormat {
        found: u32,
    },
    /// A brush id that is empty, too long, or has characters other than `a-z`, `0-9`, `.`, `_`, `-`.
    BadBrushId,
    /// A brush with rough marks or a deposit declares no lattice (CONCEPT B.3).
    MissingLattice,
    /// A brush's lattice over the reference stroke has more cells than its budget allows (B.3).
    OverCellBudget {
        cells: u64,
        max_cells: u64,
    },
    /// Stored geometry that is not in canonical form (CONCEPT B.6, "Order").
    NotCanonical,
    /// An outline's owner spans do not follow its rings edge by edge.
    SpansMisaligned,
    /// An outline edge is owned by an entry or base run the object does not have.
    UnknownOwner {
        id: ObjectId,
    },
    /// An outline span names a source segment that its owner's body does not have.
    UnknownSource {
        id: ObjectId,
        segment: u32,
    },
    /// Two entries or base runs of one object share an id.
    DuplicateId {
        id: ObjectId,
    },
    /// An outline edit that does not describe a canonical outline made from the one it edits
    /// (`Outline::splice`): `reason` says what does not fit.
    EditRefused {
        reason: crate::outline::EditRefusal,
    },
    Sample(BadSample),
    Geom(GeomError),
}

fn count(n: u64) -> i64 {
    i64::try_from(n).unwrap_or(i64::MAX)
}

impl Explain for BrushModelError {
    fn message(&self) -> Message {
        use BrushModelError as E;
        match self {
            E::OutOfRange { field } => Message::new("The brush value {field} is not a number in its allowed range.").with("field", literal(field)),
            E::Count { field, found, min, max } => Message::new("The list {field} has {found} items; it must have from {min} to {max}.")
                .with("field", literal(field))
                .with("found", count(*found))
                .with("min", count(*min))
                .with("max", count(*max)),
            E::NotMonotone { field } => Message::new("The values of {field} must not both rise and fall.").with("field", literal(field)),
            E::TooMany { field, max } => Message::new("The list {field} has more than {max} items.").with("field", literal(field)).with("max", count(*max)),
            E::UnknownSource { id, segment } => Message::new("A shape edge names edge {segment} of {id}, which has no such edge.")
                .with("segment", *segment)
                .with("id", literal(&id.to_string())),
            E::NotIncreasing { field } =>Message::new("The values of {field} must increase from one item to the next.").with("field", literal(field)),
            E::UnknownFormat { found } => Message::new("This brush recipe is written in version {found} of the recipe format, which this version of FantasyMapCraft cannot read (it reads version {known}).")
                .with("found", *found)
                .with("known", crate::RECIPE_FORMAT),
            E::BadBrushId => Message::new("A brush id must be 1 to 64 characters of lower-case letters, digits, dots, underscores and hyphens."),
            E::MissingLattice => Message::new("A brush with rough marks or a deposit needs a lattice."),
            E::OverCellBudget { cells, max_cells } => {
                Message::new("This brush's texture is too fine: a reference stroke needs {cells} lattice cells, more than its budget of {max}.")
                    .with("cells", count(*cells))
                    .with("max", count(*max_cells))
            }
            E::NotCanonical => Message::new("Stored shape data is not in canonical form."),
            E::SpansMisaligned => Message::new("A shape's edge owners do not follow its edges."),
            E::UnknownOwner { id } => Message::new("A shape edge belongs to {id}, which is not a stroke or settled run of this object.").with("id", literal(&id.to_string())),
            E::DuplicateId { id } => Message::new("Two strokes or settled runs of one object share the id {id}.").with("id", literal(&id.to_string())),
            E::EditRefused { reason } => edit_refused(*reason),
            E::Sample(e) => e.message(),
            E::Geom(e) => e.message(),
        }
    }
}

/// Why a shape edit was refused, one sentence per reason.
fn edit_refused(reason: crate::outline::EditRefusal) -> Message {
    use crate::outline::EditRefusal as R;
    Message::new(match reason {
        R::UnknownRing => "A shape edit names a ring the shape does not have.",
        R::PieceTooLong => "A shape edit takes a piece that reaches past its ring.",
        R::WrongWinding => "A shape edit makes a ring that turns the other way from its role.",
        R::RoleChanged => "A shape edit replaces a ring with one of the other role.",
        R::NamedTwice => "A shape edit removes, replaces or moves one ring twice.",
        R::HomeNotOuter => "A shape edit puts a hole in a ring that is not an outer ring.",
        R::HomeGoes => "A shape edit puts a hole in a ring that goes.",
        R::NotAHoleMove => "A shape edit moves an outer ring, or a hole into no polygon.",
        R::OrphanHole => "A shape edit removes an outer ring and leaves one of its holes without a polygon.",
        R::SameRings => "A shape edit would make two rings the same.",
        R::Inconsistent => "A shape edit's result is not consistent, so it was not applied.",
    })
}

fn literal(s: &str) -> fantasymapcraft_base::Arg {
    fantasymapcraft_base::Arg::Literal(s.to_owned())
}

impl fmt::Display for BrushModelError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message().english())
    }
}

impl std::error::Error for BrushModelError {}

impl From<GeomError> for BrushModelError {
    fn from(e: GeomError) -> Self {
        BrushModelError::Geom(e)
    }
}

impl From<BadSample> for BrushModelError {
    fn from(e: BadSample) -> Self {
        BrushModelError::Sample(e)
    }
}
