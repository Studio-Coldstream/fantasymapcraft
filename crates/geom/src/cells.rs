//! Spatial cells: a fixed partition of the plane into square cells aligned to the map origin, with
//! a power-of-two side in quanta (CONCEPT B.6, "Rough-edge validation"; architecture §2.6).
//!
//! Status: the types and the cells a ring's bounds cover. The edges in each cell are in
//! [`crate::index`]; a boolean restricted to the cells an edit touches is in [`crate::restricted`].

use crate::{GeomError, GridPoint, GridRect, Ring};

/// The side of a cell: `2^log2` quanta.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct CellSize {
    log2: u32,
}

/// A cell, by its column and row: the cell `(x, y)` holds the points with
/// `x · side ≤ p.x < (x + 1) · side`, and the same for `y`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct CellId {
    pub x: i64,
    pub y: i64,
}

/// The cells from `min` to `max`, inclusive on both axes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct CellRange {
    pub min: CellId,
    pub max: CellId,
}

impl CellSize {
    /// A side of `2^log2` quanta, `log2` from 0 to 62.
    pub fn new(log2: u32) -> Result<Self, GeomError> {
        if log2 <= 62 { Ok(Self { log2 }) } else { Err(GeomError::BadCellSize { log2 }) }
    }

    pub fn log2(&self) -> u32 {
        self.log2
    }

    /// The side in quanta.
    pub fn side(&self) -> i64 {
        1 << self.log2
    }

    /// The cell holding `p` (an arithmetic shift is the floor of the division).
    pub fn cell_of(&self, p: GridPoint) -> CellId {
        CellId { x: p.x >> self.log2, y: p.y >> self.log2 }
    }

    /// The cells that `rect` touches.
    pub fn cells_of(&self, rect: GridRect) -> CellRange {
        CellRange { min: self.cell_of(rect.min()), max: self.cell_of(rect.max()) }
    }
}

impl CellRange {
    /// The cells in canonical order: by row (`y`), then by column (`x`).
    pub fn iter(&self) -> impl Iterator<Item = CellId> + '_ {
        (self.min.y..=self.max.y).flat_map(move |y| (self.min.x..=self.max.x).map(move |x| CellId { x, y }))
    }

    /// This range with `rings` more rings of cells around it.
    pub fn grown(&self, rings: u32) -> Self {
        let k = i64::from(rings);
        Self {
            min: CellId { x: self.min.x.saturating_sub(k), y: self.min.y.saturating_sub(k) },
            max: CellId { x: self.max.x.saturating_add(k), y: self.max.y.saturating_add(k) },
        }
    }

    /// How many cells the range holds; `None` past `u64::MAX`.
    pub fn count(&self) -> Option<u64> {
        let side = |lo: i64, hi: i64| u64::try_from(i128::from(hi) - i128::from(lo) + 1).ok();
        side(self.min.x, self.max.x)?.checked_mul(side(self.min.y, self.max.y)?)
    }

    pub fn contains(&self, c: CellId) -> bool {
        (self.min.x..=self.max.x).contains(&c.x) && (self.min.y..=self.max.y).contains(&c.y)
    }
}

impl Ring {
    /// The cells this ring's bounds touch: every cell the ring reaches is among them.
    pub fn cells(&self, size: CellSize) -> CellRange {
        size.cells_of(self.bounds())
    }
}
