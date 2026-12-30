//! Why a document value or edit was refused (the error contract of `base::message`).

use std::fmt;

use fantasymapcraft_base::{Arg, Explain, IdsExhausted, Message, ObjectId};
use fantasymapcraft_brush_model::BrushModelError;
use fantasymapcraft_geom::GeomError;

use crate::{CoreKind, LayerId, MapKind, PayloadKind};

/// A refusal from `doc`: a value that breaks the model's rules, or an edit the map does not allow.
/// Nothing is clamped or dropped without saying so.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum DocError {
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
    /// A text is longer than `max` bytes; reading stopped there.
    TooLong {
        field: &'static str,
        max: u64,
    },
    /// A text that must not be empty is, or holds a control character other than a line break.
    BadText {
        field: &'static str,
    },
    /// A pack, look, preset or frame id that is empty, too long, or has characters other than
    /// `a-z`, `0-9`, `.`, `_`, `-`.
    BadRefId,
    /// A pack's name that is empty, too long or has characters no name may have, or one where none may stand: beside a pack of the
    /// app's own, or outside the map's list of packs.
    PackName,
    /// The map's extent is empty or reaches past its limits.
    BadExtent,
    /// A Battle map's wall plan whose shape is broken ([`crate::wall_plan`]): `what` says how.
    WallPlan {
        what: &'static str,
    },
    /// The core layers are not exactly the fixed set of the map's kind, in order.
    WrongCoreLayers {
        kind: MapKind,
    },
    /// Two objects, layers or groups share an id.
    DuplicateId {
        id: ObjectId,
    },
    /// No object has this id.
    UnknownObject {
        id: ObjectId,
    },
    /// No user layer or group has this id.
    UnknownLayer {
        id: LayerId,
    },
    /// The layer named is a group, or a user layer where a group is needed.
    WrongNodeKind {
        id: LayerId,
    },
    /// A layer or group that still holds objects or nodes, or is where new content goes, cannot be
    /// removed.
    NotEmpty {
        id: LayerId,
    },
    /// What is in a group does not follow it directly in the list of its core layer, or would not.
    GroupApart {
        id: LayerId,
    },
    /// Groups nest deeper than allowed.
    TooDeep {
        max: u64,
    },
    /// An object is in no user layer, or in more than one.
    Misplaced {
        id: ObjectId,
    },
    /// A core layer does not take this kind of content (architecture §2.2).
    Refused {
        layer: CoreKind,
        kind: PayloadKind,
    },
    /// A locked layer, group or object refuses the edit.
    Locked {
        what: &'static str,
    },
    /// Battle maps have no paper.
    NoPaperHere,
    /// The map has no reference picture.
    NoReference,
    /// Two sources of a fill area, with different roles, would name one object or layer once its
    /// ids are mapped ([`crate::Payload::remap_ids`]).
    SourceRoles {
        id: ObjectId,
    },
    /// A floor, a wall, a ground or the map's own ground is drawn as a thing of a pack the map's packs do not list.
    DrawingPack {
        pack: crate::RefId,
    },
    /// The title box's border is of a pack the map's packs do not list.
    BorderPack {
        pack: crate::RefId,
    },
    /// A group of the map's look names a pack the map's packs do not list ([`crate::MapLook`]).
    LookPack {
        pack: crate::RefId,
    },
    /// The session's object ids or generations are used up.
    Exhausted,
    /// The map breaks the road network invariant ([`crate::junction`]).
    Network(crate::NetworkBreak),
    Brush(BrushModelError),
    Geom(GeomError),
}

fn count(n: u64) -> i64 {
    i64::try_from(n).unwrap_or(i64::MAX)
}

fn literal(s: &str) -> Arg {
    Arg::Literal(s.to_owned())
}

impl Explain for DocError {
    fn message(&self) -> Message {
        use DocError as E;
        match self {
            E::OutOfRange { field } => Message::new("The map value {field} is not a number in its allowed range.").with("field", literal(field)),
            E::Count { field, found, min, max } => Message::new("The list {field} has {found} items; it must have from {min} to {max}.")
                .with("field", literal(field))
                .with("found", count(*found))
                .with("min", count(*min))
                .with("max", count(*max)),
            E::TooMany { field, max } => Message::new("The list {field} has more than {max} items.").with("field", literal(field)).with("max", count(*max)),
            E::TooLong { field, max } => Message::new("The text {field} is longer than {max} bytes.").with("field", literal(field)).with("max", count(*max)),
            E::BadText { field } => {
                Message::new("The text {field} must not be empty or hold control characters other than line breaks.").with("field", literal(field))
            }
            E::BadRefId => {
                Message::new("A package, look, paper or frame id must be 1 to 64 characters of lower-case letters, digits, dots, underscores and hyphens.")
            }
            E::PackName => Message::new(
                "A package's name must be 1 to 64 characters on one line, and stands only in the map's list of packages, for a package made by others.",
            ),
            E::WallPlan { what } => Message::new("The wall plan is not valid: {what}.").with("what", literal(what)),
            E::BadExtent => Message::new("The map's area must not be empty and must lie within its limits."),
            E::WrongCoreLayers { kind } => {
                Message::new("A {kind} map must have exactly its own core layers, in their order.").with("kind", literal(kind.english()))
            }
            E::DuplicateId { id } => Message::new("Two objects or layers of this map share the id {id}.").with("id", literal(&id.to_string())),
            E::UnknownObject { id } => Message::new("The map has no object {id}.").with("id", literal(&id.to_string())),
            E::UnknownLayer { id } => Message::new("The map has no layer or group {id}.").with("id", literal(&id.to_string())),
            E::WrongNodeKind { id } => Message::new("{id} is not the kind of layer this needs (a layer or a group).").with("id", literal(&id.to_string())),
            E::NotEmpty { id } => {
                Message::new("{id} still holds objects or layers, or is where new content goes, so it cannot be removed.").with("id", literal(&id.to_string()))
            }
            E::GroupApart { id } => {
                Message::new("What is in the group {id} must stay together: nothing else may lie between its layers, and none of them outside it.")
                    .with("id", literal(&id.to_string()))
            }
            E::TooDeep { max } => Message::new("Groups may be nested at most {max} deep.").with("max", count(*max)),
            E::Misplaced { id } => Message::new("The object {id} must be in exactly one layer.").with("id", literal(&id.to_string())),
            E::Refused { layer, kind } => {
                Message::new("The {layer} layer does not take {kind}.").with("layer", literal(layer.english_name())).with("kind", literal(kind.english()))
            }
            E::Locked { what } => Message::new("This {what} is locked.").with("what", literal(what)),
            E::NoPaperHere => Message::new("Battle maps have no paper."),
            E::NoReference => Message::new("The map has no reference picture."),
            E::SourceRoles { id } => Message::new("Two sources of a fill area, with different roles, would both name {id} once its ids are renumbered.")
                .with("id", literal(&id.to_string())),
            E::DrawingPack { pack } => {
                Message::new("A drawing names the package {pack}, which is not among the map's packages.").with("pack", literal(pack.as_str()))
            }
            E::BorderPack { pack } => {
                Message::new("A title border names the package {pack}, which is not among the map's packages.").with("pack", literal(pack.as_str()))
            }
            E::LookPack { pack } => {
                Message::new("The map's look names the package {pack}, which is not among the map's packages.").with("pack", literal(pack.as_str()))
            }
            E::Exhausted => Message::new("This session has used up its object ids or versions; save and reopen the map."),
            E::Network(b) => b.message(),
            E::Brush(e) => e.message(),
            E::Geom(e) => e.message(),
        }
    }
}

impl fmt::Display for DocError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message().english())
    }
}

impl std::error::Error for DocError {}

impl From<BrushModelError> for DocError {
    fn from(e: BrushModelError) -> Self {
        DocError::Brush(e)
    }
}

impl From<GeomError> for DocError {
    fn from(e: GeomError) -> Self {
        DocError::Geom(e)
    }
}

impl From<IdsExhausted> for DocError {
    fn from(_: IdsExhausted) -> Self {
        DocError::Exhausted
    }
}
