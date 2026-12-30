//! Why a geometry operation gave no result (the error contract of `base::message`).

use std::fmt;

use fantasymapcraft_base::canon::DiscRefusal;
use fantasymapcraft_base::limits::OutsideExtent;
use fantasymapcraft_base::{Explain, Message};

/// A refusal from `geom`. Every operation checks its inputs and refuses before it does the work;
/// nothing is clamped or dropped without saying so.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub enum GeomError {
    /// A coordinate is outside the map's extent.
    OutsideExtent(OutsideExtent),
    /// A coordinate is outside the range the boolean kernel computes in (±[`crate::KERNEL_MAX`]).
    OutsideKernel { value: i64 },
    /// A coordinate in map units is not a finite number, or does not fit on the grid.
    NotOnGrid,
    /// Fewer than three vertices are left once repeated and collinear ones are removed.
    TooFewVertices,
    /// The ring encloses no area.
    ZeroArea,
    /// A boolean operation's inputs have more than `cap` vertices.
    TooManyVertices { cap: usize },
    /// A boolean operation's inputs could cross in more than `cap` pairs of segments.
    TooComplex { cap: usize },
    /// A boolean operation's engine could need more than `cap` bytes of working memory: `needed`,
    /// by the bound counted before it runs ([`crate::boolean_bound`]).
    TooMuchMemory { needed: u64, cap: u64 },
    /// A flattening tolerance that is not a finite, positive number of map units.
    InvalidTolerance,
    /// A disc radius that is not a finite, positive number of map units.
    InvalidRadius,
    /// A stroke's width that is not a finite, positive number of map units.
    InvalidWidth,
    /// A stroke's miter limit that is not a finite number of at least 1.
    InvalidMiterLimit,
    /// A curve or disc budget outside `1..=`[`crate::MAX_CURVE_POINTS`].
    InvalidBudget { n_max: u32 },
    /// Keeping a curve within its tolerance needs more than `cap` steps.
    CurveOverBudget { cap: u32 },
    /// A disc could not be made within its tolerance and budget.
    Disc(DiscRefusal),
    /// A cell size that is not a power of two between 1 and 2⁶² quanta.
    BadCellSize { log2: u32 },
    /// A cell index would hold more than `cap` entries (cells far too small for the shape).
    TooManyCells { cap: usize },
    /// A boolean restricted to cells could not be done there ([`crate::restricted`]).
    Restricted(RestrictedRefusal),
    /// A boolean's result has a hole that no outer ring of its shapes holds once its touching
    /// points are paired ([`crate::boolean()`]): not a well-formed result.
    Unpaired,
    /// Placing the holes of a boolean's result after its touching points were paired would test
    /// more than `cap` edges ([`crate::boolean()`]); refused before any test.
    RegroupOverBudget { cap: usize },
    /// A change given to a cell index does not fit the region it holds: an edge it names is not
    /// there, or the boundary it describes leaves an edge without a neighbour
    /// ([`crate::CellIndex::replace`]). The index is left as it was.
    Mismatch,
}

/// Why [`crate::restricted_boolean`] refused. The index is left as it was.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum RestrictedRefusal {
    /// The operation's result is not confined to the second shape's cells (an intersection).
    Operation,
    /// More than [`crate::MAX_EXPANSION`] extra rings of cells were asked for.
    Expansion { rings: u32 },
    /// The edges that leave the cells could not be closed outside them without touching another
    /// edge, or the index disagrees with the edges about what is land.
    Closure,
    /// The result could not be joined to the edges outside the cells.
    Splice,
    /// The kept piece of an edge the edit cut, which the rounding of the cut turned off the edge's
    /// line, sweeps past a vertex outside the cells (or a result edge reaches outside them otherwise
    /// than along an edge of the region): the whole-ring boolean changes the boundary there (#243).
    Reach,
}

impl Explain for GeomError {
    fn message(&self) -> Message {
        match self {
            GeomError::OutsideExtent(e) => e.message(),
            GeomError::OutsideKernel { value } => {
                Message::new("The coordinate {value} quanta is too far from the map's origin for shape operations, which reach ±{max} quanta.")
                    .with("value", *value)
                    .with("max", crate::KERNEL_MAX)
            }
            GeomError::NotOnGrid => Message::new("A coordinate is not a finite number, or is too large to store."),
            GeomError::TooFewVertices => Message::new("A shape has fewer than three distinct corners once repeated and straight-through points are removed."),
            GeomError::ZeroArea => Message::new("A shape encloses no area."),
            GeomError::TooComplex { cap } => Message::new("These shapes are too complex to combine: their edges could cross in more than {cap} places.")
                .with("cap", i64::try_from(*cap).unwrap_or(i64::MAX)),
            GeomError::TooMuchMemory { needed, cap } => {
                Message::new("These shapes are too large to combine in the memory allowed: it could take {needed} bytes, more than {cap}.")
                    .with("needed", i64::try_from(*needed).unwrap_or(i64::MAX))
                    .with("cap", i64::try_from(*cap).unwrap_or(i64::MAX))
            }
            GeomError::TooManyVertices { cap } => Message::new("These shapes are too detailed to combine: together they have more than {cap} points.")
                .with("cap", i64::try_from(*cap).unwrap_or(i64::MAX)),
            GeomError::InvalidBudget { n_max } => Message::new("A curve's point budget of {n_max} is not allowed: it must be from 1 to {max}.")
                .with("n_max", *n_max)
                .with("max", crate::MAX_CURVE_POINTS),
            GeomError::InvalidTolerance => Message::new("A curve tolerance is not a finite, positive number of map units."),
            GeomError::InvalidWidth => Message::new("A stroke's width is not a finite, positive number of map units."),
            GeomError::InvalidMiterLimit => Message::new("A stroke's miter limit is not a finite number of at least 1."),
            GeomError::InvalidRadius => Message::new("A circle's radius is not a finite, positive number of map units."),
            GeomError::CurveOverBudget { cap } => Message::new("A curve is too large for its detail: it would need more than {cap} points.").with("cap", *cap),
            GeomError::Disc(d) => d.message(),
            GeomError::BadCellSize { log2 } => {
                Message::new("A cell size of 2^{log2} quanta is not allowed: the power must be from 0 to 62.").with("log2", *log2)
            }
            GeomError::TooManyCells { cap } => {
                Message::new("This shape covers too many cells to index: more than {cap} entries.").with("cap", i64::try_from(*cap).unwrap_or(i64::MAX))
            }
            GeomError::Restricted(RestrictedRefusal::Operation) => {
                Message::new("This operation changes the shape everywhere, so it cannot be limited to the edited cells.")
            }
            GeomError::Restricted(RestrictedRefusal::Expansion { rings }) => {
                Message::new("An edit may read at most {max} rings of cells around itself, not {rings}.")
                    .with("rings", *rings)
                    .with("max", crate::MAX_EXPANSION)
            }
            GeomError::Restricted(RestrictedRefusal::Closure) => {
                Message::new("The edges around the edited cells could not be closed off, so the edit was not limited to them.")
            }
            GeomError::Restricted(RestrictedRefusal::Splice) => Message::new("The edited cells' result could not be joined to the rest of the shape."),
            GeomError::Restricted(RestrictedRefusal::Reach) => {
                Message::new("A cut edge now passes a corner of the shape outside the edited cells, so the edit was not limited to them.")
            }
            GeomError::Unpaired => Message::new("The shapes could not be combined: a hole in the result lies in no outline where the result touches itself."),
            GeomError::Mismatch => Message::new("A change to a shape's cell index does not fit the shape it holds."),
            GeomError::RegroupOverBudget { cap } => {
                Message::new("These shapes are too complex to combine: sorting the holes of a result that touches itself would test more than {cap} edges.")
                    .with("cap", i64::try_from(*cap).unwrap_or(i64::MAX))
            }
        }
    }
}

impl fmt::Display for GeomError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message().english())
    }
}

impl std::error::Error for GeomError {}

impl From<OutsideExtent> for GeomError {
    fn from(e: OutsideExtent) -> Self {
        GeomError::OutsideExtent(e)
    }
}

impl From<DiscRefusal> for GeomError {
    fn from(e: DiscRefusal) -> Self {
        GeomError::Disc(e)
    }
}
