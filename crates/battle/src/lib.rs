//! FantasyMapCraft layer 4: rooms, walls and openings on a Battle map's grid (R7 spike S2, HP-10 model A).
//!
//! A [`Plan`] is a planar arrangement of straight walls on a grid of sub-cells ([`SUB`] per cell): walls are its
//! edges, each with an id it keeps, and rooms are its faces. Two rooms that touch share one wall, which names
//! both. Pure functions with no document: each operation in [`ops`] takes a plan and returns a new one with a
//! [`Report`] of what happened to ids, or a refusal and no change, so undo is the plan before, bit for bit.
//!
//! # The id rules (HP-10 rule 3.3)
//!
//! - **Split:** a wall cut in two or more keeps its id on the part at its start (`a`); each other part gets a new
//!   id, the next unused one, and is reported as `(parent, child)`. Parts keep the parent's style.
//! - **Join:** two walls in line that alone meet at a corner, parts of one line as drawn, with one style, the same
//!   rooms on each side and both free or both not, become one, which keeps the **lower** id and its direction.
//! - **Absorb:** a wall moved onto a stretch of another keeps that one's id there.
//! - Ids are never reused; a new wall takes the next unused id.
//!
//! # Snapping (HP-10 rule 3.1)
//!
//! Crossings off the grid are snap-rounded ([`snap`]): each wall keeps the line it was drawn along, and every
//! corner it gets is the centre of a sub-cell pixel that line passes through, so no wall ever strays more than
//! half a sub-cell on each axis (√½ sub-cells) from its line, however often it is crossed. Moving a corner by
//! hand gives the walls ending there new lines.
//!
//! # Bounds
//!
//! An operation does at most [`plan::WORK_MAX`] steps of work and leaves at most [`plan::MAX_WALLS`] walls and
//! [`plan::MAX_OPENINGS`] openings, or it is refused.
//!
//! # Defaults (R7 questions open; each in one place)
//!
//! - D-m, the model: A, this crate.
//! - D-g, the grid: [`SUB`] = 16 sub-cells per cell; a point off the grid goes to its pixel's centre ([`grid::snap`]).
//! - D-a, an opening's anchor: its offset from its wall's start when a corner of the wall is moved, else its place;
//!   clamped, said ([`plan::Editor::settle_openings`]).
//! - D-t, wall thickness: centred on the boundary; this crate stores only the centre line.
//! - D-f, freestanding walls: they split no room ([`plan::Plan::cycles`] leaves out walls beside no room).
//! - D-h, host removal: the opening goes, said in the report; undo brings it back.

#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::unimplemented, clippy::todo, clippy::unreachable)]

pub mod carry;
mod error;
mod exact;
pub mod grid;
pub mod mitre;
pub mod ops;
pub mod plan;
pub mod sight;
pub mod snap;
pub mod stored;

pub use error::BattleError;
pub use grid::{MAX_COORD, SUB};
pub use plan::{Gone, Opening, OpeningId, OpeningKind, OpeningState, Plan, Report, Room, RoomId, Said, Side, Style, Wall, WallId};
