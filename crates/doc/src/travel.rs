//! The travel grid of a World map (N-W-16): squares or hexes of one size over the page, to count a
//! journey by. A setting of the map ([`crate::MapSettings::travel_grid`]), not an object. Stored as
//! intent: its shape, one cell's size, whether the cells are numbered, how opaque its lines are and how far
//! it is moved from the page's corner; where the cells stand is worked out from the page
//! ([`TravelGrid::cells_on`]) and drawn by `derive`.
//!
//! **One place, one offset** (D333). Moved by as much as from one cell's middle to another's, a grid lies on itself. So an
//! offset is held within one such step ([`TravelGrid::moved`]): less than a cell to the right and less than from one row to
//! the next down (of hexes on a side, less than from one column to the next to the right and less than a cell down), and none
//! at all is written as none. The next row of hexes on a point stands half a cell aside, which a step down takes with it.

use fantasymapcraft_base::QUANTA_PER_MU;
use fantasymapcraft_geom::GridRect;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::DocError;
use crate::check::{int, range, stored_struct};

/// The most cells of a travel grid across, and down, a page: a number has two digits for each.
pub const MAX_GRID_CELLS: u8 = 99;
/// The smallest and the largest cell, in map units: the smallest has 256 grid steps to draw a line and
/// a number in, the largest is the widest page the limits allow.
pub const MIN_GRID_CELL_MU: f64 = 0.25;
pub const MAX_GRID_CELL_MU: f64 = (1u64 << 21) as f64;

/// Between two rows of hexes standing on a point, in a hex's width: √3 / 2.
const HEX_ROWS: f64 = 0.866_025_403_784_438_6;
/// Half such a hex's height, in its width: 1 / √3.
const HEX_HALF: f64 = 0.577_350_269_189_625_8;

/// The shape of a travel grid's cells.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum GridShape {
    Square,
    /// Hexes standing on a point: rows are straight, every other one half a cell to the right.
    HexPointed,
    /// Hexes lying on a side: columns are straight, every other one half a cell down.
    HexFlat,
}

impl GridShape {
    pub const ALL: [GridShape; 3] = [GridShape::Square, GridShape::HexPointed, GridShape::HexFlat];
}

stored_struct! {
    /// Squares or hexes over a World map's page.
    #[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
    #[serde(deny_unknown_fields)]
    pub struct TravelGrid via RawTravelGrid = "RawTravelGrid", checked |g| g.validate();
    {
        pub shape: GridShape,
        /// From the middle of one cell to the middle of one it shares an edge with, in map units:
        /// a square's side, a hex's width from side to side. Of [`MIN_GRID_CELL_MU`] to
        /// [`MAX_GRID_CELL_MU`].
        #[schemars(range(min = MIN_GRID_CELL_MU, max = MAX_GRID_CELL_MU))]
        pub cell_mu: f64,
        /// Whether each cell shows its number.
        pub numbers: bool,
        /// How opaque the lines are, in percent, 1 to 100.
        #[schemars(range(min = 1, max = 100))]
        pub opacity: u8,
        /// How far to the right and down the first cell stands from the page's upper left corner, in map units, each at
        /// least 0 and less than from one column, or row, to the next: whole numbers of 1/1024, neither
        /// within half of that of a whole step, not both 0. A grid that is not moved has none.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[schemars(inner(range(min = 0.0, max = MAX_GRID_CELL_MU)))]
        pub offset_mu: Option<[f64; 2]>,
    }
}

impl TravelGrid {
    pub fn validate(&self) -> Result<(), DocError> {
        range("travel_grid.cell_mu", self.cell_mu, MIN_GRID_CELL_MU, MAX_GRID_CELL_MU)?;
        int("travel_grid.opacity", self.opacity.into(), 1, 100)?;
        let Some([right, down]) = self.offset_mu else { return Ok(()) };
        // As it would be written: a grid in one place has one offset.
        if right.is_sign_positive() && down.is_sign_positive() && self.moved([right, down]).offset_mu == Some([right, down]) {
            Ok(())
        } else {
            Err(DocError::OutOfRange { field: "travel_grid.offset_mu" })
        }
    }

    /// It with its first cell `[right, down]` map units from the page's upper left corner, or as many steps from one cell to
    /// another away from there, which is the same grid: the offset that says so, to a grid step, or none (see the
    /// [module](self) docs). A number that is not finite moves nothing.
    pub fn moved(self, [right, down]: [f64; 2]) -> TravelGrid {
        let ((columns, rows), quanta) = (self.apart(), QUANTA_PER_MU as f64);
        let step = |v: f64| if v.is_finite() { (v * quanta).round() } else { 0.0 };
        // What is within half a grid step of a whole step of the grid is one, and so none: `steps` of them are in `v`.
        let steps = |v: f64, whole: f64| ((v + 0.5) / whole).floor();
        let left = |v: f64, whole: f64| (v - steps(v, whole) * whole).round().max(0.0);
        let (mut x, mut y) = (step(right), step(down));
        // Thrice: rounded to a grid step, what is left one way can come to a whole step again, and that move the other by half a cell to
        // one. After that nothing changes, so an offset written is one that is taken.
        for _ in 0..3 {
            // A row of hexes on a point stands half a cell aside of the one before, a column of hexes on a side half a cell down.
            (x, y) = match self.shape {
                GridShape::HexFlat => (left(x, columns), left(y - steps(x, columns) * rows / 2.0, rows)),
                GridShape::HexPointed => (left(x - steps(y, rows) * columns / 2.0, columns), left(y, rows)),
                GridShape::Square => (left(x, columns), left(y, rows)),
            };
        }
        TravelGrid { offset_mu: (x > 0.0 || y > 0.0).then_some([x / quanta + 0.0, y / quanta + 0.0]), ..self }
    }

    /// Between two columns and between two rows, in quanta.
    pub fn apart(&self) -> (f64, f64) {
        let size = self.cell_mu * QUANTA_PER_MU as f64;
        match self.shape {
            GridShape::Square => (size, size),
            GridShape::HexPointed => (size, size * HEX_ROWS),
            GridShape::HexFlat => (size * HEX_ROWS, size),
        }
    }

    /// Half a cell's width and height, in quanta.
    pub fn half(&self) -> (f64, f64) {
        let size = self.cell_mu * QUANTA_PER_MU as f64;
        match self.shape {
            GridShape::Square => (size / 2.0, size / 2.0),
            GridShape::HexPointed => (size / 2.0, size * HEX_HALF),
            GridShape::HexFlat => (size * HEX_HALF, size / 2.0),
        }
    }

    /// How far the first cell stands from the page's upper left corner, in quanta.
    pub fn offset(&self) -> (f64, f64) {
        let [right, down] = self.offset_mu.unwrap_or_default();
        (right * QUANTA_PER_MU as f64, down * QUANTA_PER_MU as f64)
    }

    /// How many columns and rows it takes to cover `page` with the first cell in its upper left corner, wherever that stands;
    /// `None` when that is more than [`MAX_GRID_CELLS`] either way: such a grid is not drawn.
    pub fn cells_on(&self, page: GridRect) -> Option<(u8, u8)> {
        let (lo, hi, apart) = (page.min(), page.max(), self.apart());
        let count = |from: i64, to: i64, apart: f64| {
            let n = (to.checked_sub(from)? as f64 / apart).ceil();
            // Within a byte, so the cast is exact.
            (n <= f64::from(MAX_GRID_CELLS)).then_some(n as u8)
        };
        Some((count(lo.x, hi.x, apart.0)?, count(lo.y, hi.y, apart.1)?))
    }
}
