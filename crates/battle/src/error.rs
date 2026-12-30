//! Why an operation on a wall plan was refused (the error contract of `base::message`). A refused
//! operation changes nothing: every operation works on a copy and hands it back only whole.

use std::fmt;

use fantasymapcraft_base::{Arg, Explain, Message};
use fantasymapcraft_geom::GeomError;

/// A refusal from `battle`.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum BattleError {
    /// A point lies farther from the origin than [`crate::MAX_COORD`] sub-cells.
    Coordinate { x: i64, y: i64 },
    /// A room needs three points or more that enclose some ground; a wall or a line two or more on different spots.
    TooFewPoints,
    /// A room's outline or a line with more than [`crate::ops::MAX_POINTS`] points.
    TooManyPoints { max: usize },
    /// A room's outline crosses or touches itself.
    NotSimple,
    /// A room would cover ground another room has.
    Overlap,
    /// No room, wall or opening has this id.
    Missing { what: &'static str, id: u64 },
    /// Two rooms to join share no wall.
    NotAdjacent,
    /// The operation would change nothing: a cut or a split that misses the room, a point that is not a corner.
    Unchanged,
    /// Moving a corner would fold a room over itself or over another room.
    Folds,
    /// An opening wider than its wall.
    TooWide { width: i64, length: i64 },
    /// The operation needed more than [`crate::plan::WORK_MAX`] steps.
    TooMuchWork { max: u64 },
    /// The plan would have more walls or openings than it may.
    TooBig { what: &'static str, max: usize },
    /// A wall to delete bounds a room.
    BoundsRoom { wall: u64, room: u64 },
    /// A stored plan that is not one: its ids out of order or reused, a wall, room or opening it names that it
    /// does not have, or ids not below the next ones it would give.
    Stored { what: &'static str },
    /// The region of the rooms could not be worked out (`geom`).
    Geom(GeomError),
    /// On the grid, the operation would leave room `room` with no ground: its walls would fall onto each other
    /// (a sliver narrower than a sub-cell). The room the operation was asked to remove is not counted.
    Collapses { room: u64 },
    /// The plan's ids of `what` are used up: its next id is the largest there is.
    Exhausted { what: &'static str },
}

fn count(n: u64) -> i64 {
    n.try_into().unwrap_or(i64::MAX)
}

impl Explain for BattleError {
    fn message(&self) -> Message {
        match self {
            BattleError::Coordinate { x, y } => Message::new("The point ({x}, {y}) lies too far out: points may lie at most {max} sub-cells from the middle.")
                .with("x", *x)
                .with("y", *y)
                .with("max", crate::MAX_COORD),
            BattleError::TooFewPoints => {
                Message::new("A room needs three or more points that enclose some ground, and a wall or a line two or more on different spots.")
            }
            BattleError::TooManyPoints { max } => Message::new("A room's outline or a line may have at most {max} points.").with("max", count(*max as u64)),
            BattleError::NotSimple => Message::new("A room's outline must not cross or touch itself."),
            BattleError::Overlap => Message::new("Rooms cannot overlap. Put them side by side to join them, or cut the other room first."),
            BattleError::Missing { what, id } => {
                Message::new("There is no {what} with the id {id}.").with("what", Arg::Literal((*what).to_owned())).with("id", count(*id))
            }
            BattleError::NotAdjacent => Message::new("Only rooms that share a wall can be joined."),
            BattleError::Unchanged => Message::new("That would change nothing: the shape or line does not reach into the room, or the point is no corner."),
            BattleError::Folds => Message::new("Moving that corner there would fold a room over itself or over another room."),
            BattleError::TooWide { width, length } => {
                Message::new("An opening {width} sub-cells wide does not fit on a wall {length} sub-cells long.").with("width", *width).with("length", *length)
            }
            BattleError::TooMuchWork { max } => {
                Message::new("That would take more than {max} steps to work out: the walls there are too many or lie too closely together.")
                    .with("max", count(*max))
            }
            BattleError::TooBig { what, max } => {
                Message::new("A plan may have at most {max} {what}.").with("what", Arg::Literal((*what).to_owned())).with("max", count(*max as u64))
            }
            BattleError::BoundsRoom { wall, room } => {
                Message::new("Wall {wall} is part of the outline of room {room}: delete the room, or change its outline.")
                    .with("wall", count(*wall))
                    .with("room", count(*room))
            }
            BattleError::Stored { what } => Message::new("The stored wall plan is not valid: {what}.").with("what", Arg::Literal((*what).to_owned())),
            BattleError::Geom(e) => e.message(),
            BattleError::Collapses { room } => Message::new(
                "That would leave room {room} with no ground: on the grid its walls would fall onto each other. Draw it larger, or away from the other walls.",
            )
            .with("room", count(*room)),
            BattleError::Exhausted { what } => {
                Message::new("The plan has used up its ids for {what}: no new one can be made.").with("what", Arg::Literal((*what).to_owned()))
            }
        }
    }
}

impl fmt::Display for BattleError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message().english())
    }
}

impl std::error::Error for BattleError {}

impl From<GeomError> for BattleError {
    fn from(e: GeomError) -> Self {
        BattleError::Geom(e)
    }
}
