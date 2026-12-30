//! The Battle grid (R7 B0): the lines between the map's cells, drawn in its Grid layer.
//!
//! **Where.** A line on every multiple of the cell's side ([`Map::cell_side`]) from the map's origin, across the
//! map's extent and no farther: the same lines an export at pixels a cell puts on pixel edges. A list holds only
//! the lines within a cell of the area it is built for, each the whole extent long, so two areas' lists hold
//! the same line alike and a large map costs what its view shows. Each line is a rectangle one quantum wide from
//! its coordinate outward (so the last lies on the extent's edge, its rectangle a quantum past it), drawn as a
//! [`PathStyle::Hairline`]: one pixel wide at any zoom, and in a raster the pixel row or column
//! after the line, so a line on a pixel edge is crisp. Both directions are one path, so a crossing is not
//! drawn twice.
//!
//! **Cells too small to see.** A map may have many more cells than any picture of it can show (a valid map
//! 4,096 units square in one-quantum cells has over eight million lines). At most [`MOST_LINES`] lines are drawn
//! each way across the whole map: past that only one line in [`every`] is, a power of two, the same for every
//! area, so the lines drawn are the same in every part. The list says so ([`Notice::GridThinned`]). Building the
//! lines checks for a cancel as it goes.
//!
//! **Colour.** The palette's `grid` colour (black at 22 % when it has none), at the map's grid opacity when it
//! sets one (`LookOverrides::grid_opacity`). The layer's visibility shows and hides it, in exports too.
//!
//! **Which maps.** Only a Battle map sized in cells (`MapSettings::cell_sized`, set by `map.new` since R7 B5):
//! there a prop is its size in cells, so the cells mean something. A Battle map made before that keeps its
//! props at their old size, which the cells would not match; it draws no grid, and the list says so
//! ([`Notice::GridNotDrawn`]) while its Grid layer is shown.

use std::sync::Arc;

use fantasymapcraft_doc::{CoreKind, Map, MapKind};
use fantasymapcraft_geom::{GridPoint, MultiPolygon, Polygon, Ring};
use fantasymapcraft_pack::{Colour, Role as PaintRole};

use super::Notice;
use super::biomes::painted_by;
use super::plumbing::{Cx, Layer, Notes};
use crate::list::{Item, Paint, PathStyle};
use crate::{DeriveError, Work};

/// The grid's opacity, in percent, when neither the palette nor the map gives one (r7-plan B0, 05-themes §4.3).
const GRID_OPACITY: u8 = 22;

/// The most lines the grid draws each way across the whole map (see the [module](self) docs): more than any
/// picture of a map shows apart, as a picture is at most `MAX_RASTER_SIDE` pixels a side.
pub const MOST_LINES: u64 = 4096;
/// Lines made between checks for a cancel.
const CHECK_EVERY: usize = 1024;

/// How many of `map`'s lines each way are drawn for one: 1, or the least power of two that keeps both
/// directions within [`MOST_LINES`] across the whole map.
pub(super) fn every(map: &Map) -> i64 {
    let (side, page) = (map.cell_side().max(1), map.meta().extent);
    let span = |lo: i64, hi: i64| u64::try_from(hi.saturating_sub(lo) / side).unwrap_or(u64::MAX).saturating_add(1);
    let most = span(page.min().x, page.max().x).max(span(page.min().y, page.max().y));
    let mut every: i64 = 1;
    while most.div_ceil(u64::try_from(every).unwrap_or(1)) > MOST_LINES && every < (1 << 40) {
        every *= 2;
    }
    every
}

/// Whether `map`'s Grid layer draws its grid: a Battle map sized in cells (see the [module](self) docs).
pub(super) fn drawn(map: &Map) -> bool {
    map.kind() == MapKind::Battle && map.settings().cell_sized
}

/// What a list of `map` says of its grid, while its Grid layer is shown: that it is not drawn, on a Battle map
/// made before props were sized in cells; or that only every so many of its lines are, its cells being too small.
pub(super) fn notice(map: &Map) -> Option<Notice> {
    let shown = map.layers().iter().any(|c| c.kind == CoreKind::BattleGrid && c.visible);
    if map.kind() != MapKind::Battle || !shown {
        return None;
    }
    if !drawn(map) {
        return Some(Notice::GridNotDrawn);
    }
    let every = every(map);
    (every > 1).then(|| Notice::GridThinned { every: u64::try_from(every).unwrap_or(u64::MAX) })
}

/// The colour the grid is drawn in: the palette's, at the map's own opacity when it sets one.
fn colour(cx: &Cx<'_, '_>) -> Colour {
    let painted = cx.palette.and_then(|p| painted_by(p, PaintRole::Grid)).map(|(c, _)| c);
    let [r, g, b, a] = painted.map_or([0, 0, 0, percent(GRID_OPACITY)], |c| c.0);
    let a = cx.map.look().overrides.grid_opacity.map_or(a, percent);
    Colour([r, g, b, a])
}

/// `p` percent (0 to 100) as an alpha of 0 to 255, rounded.
fn percent(p: u8) -> u8 {
    u8::try_from((u32::from(p.min(100)) * 255 + 50) / 100).unwrap_or(u8::MAX)
}

/// The multiples of `side` from `lo` to `hi` (inclusive) that lie within `side` of `from` to `to`.
fn multiples(lo: i64, hi: i64, from: i64, to: i64, side: i64) -> std::ops::RangeInclusive<i64> {
    let (a, b) = (lo.max(from.saturating_sub(side)), hi.min(to.saturating_add(side)));
    // The first multiple at or after `a`, the last at or before `b`.
    let first = a.div_euclid(side) + i64::from(a.rem_euclid(side) != 0);
    first..=b.div_euclid(side)
}

/// Draws the grid of the Grid layer `lay` (see the [module](self) docs).
pub(super) fn draw(cx: &Cx<'_, '_>, notes: &mut Notes<'_>, lay: &mut Layer, work: &mut Work<'_>) -> Result<(), DeriveError> {
    if !drawn(cx.map) {
        return Ok(());
    }
    // Every so many cells' lines, when there are too many to draw (see the module docs).
    let side = cx.map.cell_side().saturating_mul(every(cx.map));
    let page = cx.map.meta().extent;
    if side <= 0 || !page.intersects(&cx.region) {
        return Ok(());
    }
    let (lo, hi, r0, r1) = (page.min(), page.max(), cx.region.min(), cx.region.max());
    let across = multiples(lo.x, hi.x, r0.x, r1.x, side);
    let down = multiples(lo.y, hi.y, r0.y, r1.y, side);
    let count = |r: &std::ops::RangeInclusive<i64>| u64::try_from(r.end().saturating_sub(*r.start()).saturating_add(1)).unwrap_or(0);
    // A step per line, before any is made, so a cancel or a spent budget stops a large map early.
    work.spend(count(&across).saturating_add(count(&down)))?;
    let mut lines = Vec::new();
    let mut rect = |x0: i64, y0: i64, x1: i64, y1: i64| -> Result<(), DeriveError> {
        if lines.len() % CHECK_EVERY == 0 {
            work.check()?;
        }
        let ring = Ring::new([GridPoint::new(x0, y0), GridPoint::new(x1, y0), GridPoint::new(x1, y1), GridPoint::new(x0, y1)], &cx.limits)?;
        lines.push(Polygon::new(ring, []));
        Ok(())
    };
    // One quantum wide, from the line's own coordinate outward, so a hairline (a ring's left or top side) lies
    // on it, the last on the extent's own edge; inward only where the limits end there.
    let max = cx.limits.max_extent_quanta();
    let from = |v: i64| if v >= max { v - 1 } else { v };
    for k in across {
        let x = from(k.saturating_mul(side));
        rect(x, lo.y, x + 1, hi.y)?;
    }
    for k in down {
        let y = from(k.saturating_mul(side));
        rect(lo.x, y, hi.x, y + 1)?;
    }
    if lines.is_empty() {
        return Ok(());
    }
    notes.count_items(1, work)?;
    lay.items.push(Item::Path { geom: Arc::new(MultiPolygon::new(lines)), style: PathStyle::Hairline, paint: Paint::Solid(colour(cx)) });
    Ok(())
}
