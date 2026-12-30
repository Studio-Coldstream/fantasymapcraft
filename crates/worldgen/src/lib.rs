//! FantasyMapCraft `worldgen` (layer 4): the world generator's land and the coast synthesiser, as
//! pure functions of their parameters and a seed (r5-plan §3.2, HP-08, D64).
//!
//! - [`land`]: [`generate_land`], land share, roughness, landmasses, size spread, detail and
//!   extent to land as one canonical region, with a [`LandReport`] of what was made;
//! - [`outline`]: [`outline_to_land`], a sketched outline, a shore character and a seed to land
//!   with long beach arcs, jagged rocky runs and inlets, within a band of the sketch;
//! - [`lake`]: [`ragged_lake`], a sketched outline to water with a ragged bank;
//! - [`rough`]: [`rough_edge`], an area's outline moved in and out by noise, for a brush;
//! - [`dress`]: [`dress_land`], land to the courses of its rivers and the areas of its mountains,
//!   hills and forests.
//!
//! **Stored results** (synthesis §5.4): the land a command stores is this crate's output, so it is
//! the same bit for bit on every target. Everything is built from `+ − × ÷ √`, `base::canon`
//! (rounding to the grid, sine and cosine in turns), integer hashing ([`noise`]'s own noise) and
//! `geom`'s integer booleans; this crate's `clippy.toml` bans the platform's maths library. Work
//! split across a [`Parallel`](fantasymapcraft_base::Parallel) is merged in input order, so one
//! worker and many give the same land.
//!
//! **Recipes** (HP-08 requirement 7): each generator has a [`Recipe`] id and version; the version
//! changes with any change of output, and the expected-digest tests pin the land's geometry.
//!
//! **Bounded** (HP-08 requirement 9): every parameter is checked before any work, and outputs stay
//! within [`MAX_VERTICES`] points and [`MAX_RINGS`] rings, what `land.fill_polygon` takes.
//!
//! Not here: commands, previews and generation records (WG2), generating inside an area (a should,
//! after R5), painted shore runs (CO2).

#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::unimplemented, clippy::todo, clippy::unreachable)]

pub mod dress;
mod error;
mod ground;
pub mod lake;
pub mod land;
mod march;
pub mod names;
mod noise;
pub mod outline;
pub mod rough;

pub use dress::{DRESS_RECIPE, Dress, DressParams, Named, PlaceName, River, Road, RoadClass, Roads, Settlement, SettlementSize, dress_land, keeps_to};
pub use error::WorldgenError;
pub use lake::ragged_lake;
pub use land::{LAND_RECIPE, Land, LandParams, LandReport, generate_land, generate_land_within};
pub use outline::{Coast, CoastRun, Inlet, OUTLINE_RECIPE, OutlineParams, Shore, outline_to_land};
pub use rough::{RoughEdge, rough_edge};

/// The most points generated land may have (`land.fill_polygon`'s limit).
pub const MAX_VERTICES: usize = 100_000;
/// The most rings generated land may have (`land.fill_polygon`'s limit).
pub const MAX_RINGS: usize = 1024;

/// A generator's id and version, recorded with what it made so it can be made again.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Recipe {
    pub id: &'static str,
    pub version: u32,
}
