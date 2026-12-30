//! The canonical tile grid of dry results (CONCEPT §2.8, B.6 "Parallelism") and which samples a
//! tile reads.
//!
//! **Tiles.** Tile `(x, y)` covers map positions `[x·T, (x+1)·T] × [y·T, (y+1)·T]` in quanta, with
//! `T` = [`TILE_SIDE`] = 2¹⁸ quanta: 256 map units, which is 256 screen pixels at a draw scale of
//! 1 (spike S5's choice). The grid is aligned to the map's origin and does not depend on the
//! stroke, its pitch or the view; a power of two keeps every tile corner exact.
//!
//! **Blocks.** Lattice cells are grouped into blocks of [`PAGE`]` × `[`PAGE`] cells: block
//! `(bx, by)` holds the cells whose top-left lattice point lies in page `(bx, by)`. Contours are
//! fitted block by block (`crate::fit`), so a block is the unit a tile's result depends on: a tile
//! reads every block holding a cell that touches the tile, and a block reads its own page and the
//! pages to its right, below and diagonally below-right (its cells' far corners).
//! [`pages_read`] and [`tiles_reading`] are the two directions of that relation; the second turns
//! the store's dirty pages into the tiles to recompute.

use std::collections::BTreeSet;

use fantasymapcraft_geom::{GridPoint, GridRect};

use crate::store::{PAGE, PageKey};

/// The side of a tile in quanta.
pub const TILE_SIDE: i64 = 1 << 18;

const BLOCK: i64 = PAGE as i64;

/// A tile of the canonical grid. Ordered by `y`, then `x`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct TileKey {
    pub y: i64,
    pub x: i64,
}

impl TileKey {
    /// The tile holding map position `p` (a position on a tile line belongs to the tile after it).
    pub fn of(p: GridPoint) -> Self {
        Self { x: p.x.div_euclid(TILE_SIDE), y: p.y.div_euclid(TILE_SIDE) }
    }

    /// The tile's closed rectangle in quanta; `None` beyond `i64`.
    pub fn rect(self) -> Option<GridRect> {
        TileRange::one(self).rect()
    }
}

/// A rectangle of tiles, both corners included.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TileRange {
    pub min: TileKey,
    pub max: TileKey,
}

impl TileRange {
    pub fn one(tile: TileKey) -> Self {
        Self { min: tile, max: tile }
    }

    /// The smallest range holding every tile of `tiles`; `None` when there is none.
    pub fn around(tiles: impl IntoIterator<Item = TileKey>) -> Option<Self> {
        tiles.into_iter().fold(None, |range: Option<Self>, t| {
            Some(match range {
                None => Self::one(t),
                Some(r) => Self { min: TileKey { x: r.min.x.min(t.x), y: r.min.y.min(t.y) }, max: TileKey { x: r.max.x.max(t.x), y: r.max.y.max(t.y) } },
            })
        })
    }

    /// The tiles of the range, in key order.
    pub fn tiles(self) -> impl Iterator<Item = TileKey> {
        (self.min.y..=self.max.y).flat_map(move |y| (self.min.x..=self.max.x).map(move |x| TileKey { y, x }))
    }

    /// How many tiles the range holds (0 for a range whose corners are the wrong way round).
    pub fn count(self) -> u64 {
        let side = |a: i64, b: i64| u64::try_from(i128::from(b) - i128::from(a) + 1).unwrap_or(0);
        side(self.min.x, self.max.x).saturating_mul(side(self.min.y, self.max.y))
    }

    /// The closed rectangle the range covers, in quanta; `None` beyond `i64`.
    pub fn rect(self) -> Option<GridRect> {
        let lo = |t: i64| t.checked_mul(TILE_SIDE);
        let hi = |t: i64| t.checked_add(1)?.checked_mul(TILE_SIDE);
        Some(GridRect::new(GridPoint::new(lo(self.min.x)?, lo(self.min.y)?), GridPoint::new(hi(self.max.x)?, hi(self.max.y)?)))
    }
}

/// A rectangle of blocks, both corners included.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Blocks {
    pub x: (i64, i64),
    pub y: (i64, i64),
}

impl Blocks {
    /// The cells the blocks hold: `[i0, i1) × [j0, j1)`.
    pub fn cells(self) -> ((i64, i64), (i64, i64)) {
        ((self.x.0 * BLOCK, (self.x.1 + 1) * BLOCK), (self.y.0 * BLOCK, (self.y.1 + 1) * BLOCK))
    }
}

/// The blocks along one axis that hold a cell touching `[lo, hi]` (quanta), for pitch `h`: cells
/// `i` with `i·h ≤ hi` and `(i+1)·h ≥ lo`. `None` when the numbers leave `i64`.
fn blocks_along(lo: i64, hi: i64, h: i64) -> Option<(i64, i64)> {
    // ⌈lo / h⌉ − 1 and ⌊hi / h⌋.
    let first = (-(lo.checked_neg()?.div_euclid(h))).checked_sub(1)?;
    let last = hi.div_euclid(h);
    Some((first.div_euclid(BLOCK), last.div_euclid(BLOCK)))
}

/// The blocks a range of tiles reads, for lattice pitch `pitch` (quanta). `None` for a pitch of 0 or
/// a range beyond `i64`.
pub(crate) fn blocks_of(range: TileRange, pitch: u32) -> Option<Blocks> {
    let h = i64::from(pitch);
    if h == 0 {
        return None;
    }
    let rect = range.rect()?;
    let (lo, hi) = (rect.min(), rect.max());
    Some(Blocks { x: blocks_along(lo.x, hi.x, h)?, y: blocks_along(lo.y, hi.y, h)? })
}

/// The pages a range of tiles reads, as the inclusive corners of a rectangle of pages: every
/// sample the range's dry result depends on lies in one of them. `None` for a pitch of 0 or a
/// range beyond the lattice.
pub fn pages_read(range: TileRange, pitch: u32) -> Option<(PageKey, PageKey)> {
    let b = blocks_of(range, pitch)?;
    let key = |x: i64, y: i64| Some(PageKey { x: i32::try_from(x).ok()?, y: i32::try_from(y).ok()? });
    Some((key(b.x.0, b.y.0)?, key(b.x.1.checked_add(1)?, b.y.1.checked_add(1)?)?))
}

/// The tiles along one axis whose blocks read page column (or row) `p`.
fn tiles_reading_along(p: i64, h: i64) -> Vec<i64> {
    // Page p is read by blocks p − 1 and p, whose cells lie in [64(p−1), 64(p+1)).
    let lo = (i128::from(p) - 1) * i128::from(BLOCK) * i128::from(h) - 2 * i128::from(h);
    let hi = (i128::from(p) + 1) * i128::from(BLOCK) * i128::from(h) + 2 * i128::from(h);
    let side = i128::from(TILE_SIDE);
    let (Ok(t0), Ok(t1)) = (i64::try_from(lo.div_euclid(side) - 1), i64::try_from(hi.div_euclid(side) + 1)) else { return Vec::new() };
    (t0..=t1)
        .filter(|&t| {
            let (Some(a), Some(b)) = (t.checked_mul(TILE_SIDE), t.checked_add(1).and_then(|n| n.checked_mul(TILE_SIDE))) else { return false };
            blocks_along(a, b, h).is_some_and(|(b0, b1)| b0 <= p && p - 1 <= b1)
        })
        .collect()
}

/// The tiles whose dry result reads any of `pages`, for lattice pitch `pitch`: the tiles to
/// recompute after those pages changed ([`crate::SampleStore::drain_dirty`]). Empty for a pitch of 0.
pub fn tiles_reading(pages: impl IntoIterator<Item = PageKey>, pitch: u32) -> BTreeSet<TileKey> {
    let h = i64::from(pitch);
    let mut out = BTreeSet::new();
    if h == 0 {
        return out;
    }
    for page in pages {
        let xs = tiles_reading_along(i64::from(page.x), h);
        for y in tiles_reading_along(i64::from(page.y), h) {
            out.extend(xs.iter().map(|&x| TileKey { y, x }));
        }
    }
    out
}
