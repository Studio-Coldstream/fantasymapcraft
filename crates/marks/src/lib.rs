//! FantasyMapCraft `marks` (rank 42, above `brush`): the lattice looks of mark brushes (CONCEPT
//! §2.4, B.3; HP-00), from `brush`'s chain and body.
//!
//! Unstable: built for the P1 feel rig, and it changes with it.
//!
//! What exists (P1 PRs 1, 3, 4, 5 and 6, and P1-C2), headless and on canonical arithmetic (CONCEPT B.6, architecture §4.3):
//!
//! - [`noise`]: seeded value noise from an integer hash and polynomials, fractal sums in the three
//!   rough styles, and the lattice's band limit;
//! - [`look`]: [`Look`], the one number per lattice point that carries a mark's rough edge and
//!   its deposit (`Tooth`, `RunDry`, `Bristles`), from the deepest pass at the point;
//! - [`sampler`]: [`Sampler`], the lattice samples of a growing stroke, computed once as segments
//!   become stable, the same for any batching and budget, with the flat-body overflow state;
//! - [`store`]: [`SampleStore`], the sparse pages both evaluators read: stable pages within the
//!   GPU's limit, the dirty list for its mirror, and the scratch pages of the provisional tail;
//! - [`contour`]: marching squares on the bilinear reconstruction of the samples, at strict and
//!   non-strict levels, with the saddle decider of B.3;
//! - [`fit`]: bounded fitting of the contours within `h/4`, keeping every ring and the nesting
//!   of the levels, rounded to the grid;
//! - [`tile`]: the canonical tile grid, and which pages a tile reads;
//! - [`dry`]: a ribbon's ink shapes per tile and level ([`ink_shapes`]), from the stable samples,
//!   the same recomputed per dirty tile as computed afresh, and the ink-swap predicate ([`ready`]);
//! - [`compose`]: mark composition in a tile, erasure first, then `Layer` and `Unite`, and an
//!   entry deleted from it ([`delete_entry`]) composed again only where it reached (P1b-O7).
//! - [`sealed`]: a stored ribbon's dry ink ([`ribbon_ink`]) and body ([`stored_body`]) at once,
//!   with its recipe's out-taper, which `derive` draws mark groups from; [`compose_in`] composes
//!   them over any rectangle.

#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::unimplemented, clippy::todo, clippy::unreachable)]

pub mod compose;
pub mod contour;
pub mod dry;
pub mod fit;
pub mod look;
pub mod noise;
pub mod sampler;
pub mod sealed;
pub mod store;
pub mod tile;

pub use compose::{Composition, InkPath, MarkEntry, Recomposed, compose_in, compose_tile, composition_in, delete_entry};
pub use contour::{ContourStats, Level, SampleGrid, Samples, bilinear, crossing, saddle_joins};
pub use dry::{DryBudget, DryStats, DryTile, InkShapes, LevelShape, SwapView, TipZone, ink_shapes, ink_shapes_in, ready};
pub use fit::FitStats;
pub use look::{EMPTY, LatticeSeg, Look, Pass, SILHOUETTE, deepest_pass};
pub use noise::{Fractal, NoiseKey, Purpose, band_weight};
pub use sampler::{Frame, SampleBudget, Sampler};
pub use sealed::{RibbonBudget, ribbon_ink, stored_body};
pub use store::{PAGE, PAGE_POINTS, PageKey, SampleStore};
pub use tile::{TILE_SIDE, TileKey, TileRange, pages_read, tiles_reading};
