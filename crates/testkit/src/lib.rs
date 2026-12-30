//! FantasyMapCraft `testkit`: test support, used only as a dev-dependency.
//!
//! - `memfs`: an in-memory file system behind `base::io::DirCap` that knows what is durable and what
//!   is only written, and injects crashes, torn writes, failed syncs, failed renames and a full disk
//!   at a chosen operation, for the durability tests (architecture §3.5, §10.1 P0b).
//!
//! - `kill`: the durability harness (roadmap P0b, the last step): a toy document edited through the
//!   journal and killed at random points, on `memfs` (power loss, every procedure, exactly
//!   reproducible) and as a real process on the native file system (process crashes).
//!
//! - `parity`: the measures of the wet stroke against the dry one (CIEDE2000 of two pictures, the
//!   Hausdorff distance of two silhouettes).
//!
//! - `conformance`: the conformance harness (P1-G4): the corpus replayed headless, the wet frame
//!   against the dry one at every handoff, measured by B.3 with C5's numbers (`cargo xtask
//!   conformance`).
//!
//! - `land`: land at scale (R5 CO1a): the large World fixture, from WG2's generator, and the
//!   1,000-stroke torture subset, for `engine`'s timing program and the tests.
//!
//! - `golden`: the maps each final version of the format is remembered by, written once and opened and drawn by every later program; and
//!   `coverage`: whether they show all that the written schema of a map file has.
//! - `newer`: a map file as a later version of the program might write it, or as an older one did.
//! - `validate`: whether a value fits a JSON Schema, for the written schema of a map file.
//!
//! - `determinism`: the determinism replay (P1-D1): the corpus painted through the engine with batch
//!   splits and one and many workers, every output hashed and compared (`cargo xtask determinism`).

#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::unimplemented, clippy::todo, clippy::unreachable)]

pub mod conformance;
pub mod coverage;
pub mod determinism;
pub mod golden;
pub mod hunt;
pub mod kill;
pub mod land;
pub mod memfs;
pub mod newer;
pub mod parity;
pub mod reference;
pub mod test_pack;

pub use fantasymapcraft_engine::schema::validate;
