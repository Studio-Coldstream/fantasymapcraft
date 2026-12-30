//! FantasyMapCraft `brush-model` (layer 2): the brush engine's neutral serialised types, with
//! static validation and no evaluation (architecture §1.2, §1.3; CONCEPT §8).
//!
//! `doc` stores what the brush engine produces, `pack` reads recipes, and `brush` (L4) evaluates
//! them; this crate is the vocabulary below all three, so the document never depends on the
//! engine.
//!
//! - [`recipe`]: [`Recipe`], the closed, versioned term set of a brush (CONCEPT §2.2), with the
//!   lattice pitch and cell budget of B.3 ([`lattice_pitch`], [`reference_cells`]);
//! - [`ribbon`]: [`StrokeInput`] (samples, `base::Sample`), [`Ribbon`] with its linked [`Part`]s
//!   and quantised [`Knot`]s, [`BrushRef`], [`Overrides`] (CONCEPT §2.1, §2.11);
//! - [`outline`]: [`Outline`], a canonical `geom` region whose boundary carries directed owner
//!   intervals ([`OwnerSpan`], B.4);
//! - [`painted`]: [`Painted`] (base, entries, outline), [`Entry`] (a ribbon or a polygon fill,
//!   [`EntryContent`]), [`BaseRun`] with sampled [`Channel`]s (B.5): entries and runs shared and
//!   immutable, each with its [`ContentKey`] (P1b-M1a).
//! - [`coast`]: the bounds and checked parameters of coast treatments and the water line, which
//!   `pack` checks a look's coast table with and `region` builds its treatments on (R5 CO1b, D187).
//!
//! **Validation.** Every stored type has `validate`, which returns a [`BrushModelError`]
//! (`base::Explain`). Values built in code are checked by calling it; values read with serde are
//! checked on the way in (coordinates against the widest map limits, since a value read alone does
//! not know its map), so a file cannot bring in what `validate` refuses. That holds for every
//! public type with a constraint, whole stored types and their parts (knots, parts, curves,
//! overrides, recipe terms, channels, owner intervals) alike: each is read through a private copy
//! and a checked conversion (as `base::Limits` is), so there is no public way to deserialize one
//! unchecked.
//!
//! **Budgets while reading.** Every capped list stops reading at its cap: an item past it is
//! refused before any of it is read. Outline totals (vertices, spans) are counted before any
//! geometry is built. Caps are per list, though, so the memory a nested read takes before a total
//! is counted (many rings, each within its own cap) is bounded only by the size of the input:
//! **the bundle decoder (`format`) must cap the bytes it hands to these readers.** The exception
//! is a region read by `outline::region_serde::deserialize_within`: one budget over all its rings,
//! spent vertex by vertex as they are read.
//!
//! Arithmetic follows CONCEPT B.6 (integers, and `+ − × ÷`, `floor` and `ceil` on `f64`).
//!
//! **Status: unstable.** A provisional schema for roadmap P0c, which fills polygon land only: it
//! may change without migration until format 1. Not here yet: `emit` and `satellites` recipe
//! terms, colour roles in overrides, JSON Schema for anything but recipes, and any evaluation.

#![doc = "Unstable: provisional schema (P0c), may change without migration until format 1."]
#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::unimplemented, clippy::todo, clippy::unreachable)]

mod check;
pub mod coast;
mod error;
pub mod outline;
pub mod painted;
pub mod recipe;
pub mod ribbon;

pub use error::BrushModelError;
pub use outline::{Outline, Owner, OwnerInterval, OwnerSpan};
pub use painted::{
    Base, BaseRun, BaseRunContent, Channel, CheckWork, ContentKey, Entry, EntryContent, MAX_TIP_RUNS, Painted, PolygonEntry, SettledRun, TipRun, Tips,
};
pub use recipe::{RECIPE_FORMAT, Recipe, lattice_pitch, reference_cells};
pub use ribbon::{BrushId, BrushRef, Device, Knot, Mode, Overrides, Part, Ribbon, StrokeInput};
