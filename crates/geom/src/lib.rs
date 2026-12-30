//! FantasyMapCraft `geom` (layer 1): generic geometry on the stored grid, the same bit for bit on
//! every target (architecture §1.2, §4.3; CONCEPT B.6).
//!
//! - [`grid`]: [`GridPoint`] and [`GridRect`], in `i64` quanta of 1/1024 map unit;
//! - [`ring`]: [`Ring`], [`Polygon`] and [`MultiPolygon`] in canonical form (start vertex,
//!   winding, no repeated or collinear vertices, sorted rings);
//! - [`mod@boolean`]: union, intersection, difference and xor on `i_overlay`'s integer engine, with
//!   canonical output and a budget checked before the sweep ([`BooleanBudget`]); where a result's
//!   boundary touches itself, its edges are paired by one local rule (`pairing`), the cell index's;
//! - [`account`]: a run's working memory ([`Account`]), counted as it grows by the counted
//!   operations ([`boolean_counted`], [`MultiPolygon::from_loops_counted`], [`grow_counted`]) and
//!   refused past a cap;
//! - [`flatten`]: canonical flattening of cubic and quadratic Béziers and discs, through
//!   `base::canon`;
//! - [`cells`]: spatial cells ([`CellSize`], [`CellId`]) and the cells a ring's bounds cover;
//! - [`index`]: a region's cell index ([`CellIndex`]): linked vertices, the vertices by cell and the
//!   edges by the blocks of grid lines they cross, in tries of a depth fixed by the cell size, so
//!   the edges near a few cells and a cell corner's winding are found without reading the rest;
//! - [`restricted`]: [`restricted_boolean`], a boolean computed in the cells an edit touches and
//!   spliced into the index: the candidate of plan P1b-O1, used by nothing outside this crate;
//! - [`grow()`]: a region grown by a distance with round joins (a label's halo), on the same
//!   engine;
//! - `outline` ([`stroke_outline`]): the region a path with a width covers, with SVG's caps and joins, on the same engine;
//! - `strips` ([`MultiPolygon::from_loops_beside`]): the region of many short-edged loops (a pen's ink along a coast), made
//!   in strips side by side, the same one as at once;
//! - [`bez`]: adapters to and from `kurbo`.
//!
//! Status: what roadmap P0c needs, and P1b-O1's cell index and restricted boolean as a candidate
//! beside the whole-ring one. Not implemented yet, and not stubbed: simplification ranks (with
//! export and the vertex meter, later).

#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::unimplemented, clippy::todo, clippy::unreachable)]

pub mod account;
pub mod bez;
pub mod boolean;
mod budget;
pub mod cells;
mod error;
pub mod flatten;
pub mod grid;
mod grow;
pub mod index;
mod outline;
mod pairing;
pub mod refit;
pub mod restricted;
pub mod ring;
mod strips;
mod sums;

pub use account::Account;
pub use bez::loops_from_bezpath;
pub use boolean::{BoolOp, KERNEL_MAX, boolean, boolean_bound, boolean_counted, boolean_counted_reserving, loops_bound};
pub use budget::{
    BYTES_PER_EDGE, BYTES_PER_FRAGMENT, BYTES_PER_MARK, BYTES_PER_REPEAT, BYTES_PER_SITE, BooleanBound, BooleanBudget, DEFAULT_MAX_BYTES,
    DEFAULT_MAX_SEGMENT_PAIRS, DEFAULT_MAX_VERTICES, FRAGMENT_MIN_SEGMENTS, overlap_pairs,
};
pub use cells::{CellId, CellRange, CellSize};
pub use error::{GeomError, RestrictedRefusal};
pub use flatten::{MAX_CURVE_POINTS, disc, flatten_cubic, flatten_quadratic};
pub use grid::{GridPoint, GridRect};
pub use grow::{BYTES_PER_GROWN_VERTEX, OUTLINE_BYTES_PER_PIECE, grow, grow_bound, grow_counted, grow_counted_reserving, grow_vertex_estimate};
pub use index::{BlockEdges, CellIndex, Change, Face, IndexContents, MAX_WINDOW_CELLS, Stretch, Work};
pub use outline::{OUTLINE_ROUNDING, StrokeCap, StrokeJoin, StrokeStyle, stroke_outline};
pub use refit::{Refit, refit};
pub use restricted::{MAX_EXPANSION, Restricted, RestrictedEdit, restricted_boolean, restricted_edit};
pub use ring::{MultiPolygon, Polygon, Ring, Winding};
