//! The edge that bounds the face of a region around a point, found near the point (plan
//! P1b-O4b): what tells which polygon a new hole belongs to without reading the polygon.
//!
//! From `p⁺` (the point moved by `(ε, ε²)`, so it lies on no edge) the way goes towards `+x`
//! along its row to the grid line `X` on the left side of the last column of `reach`, then along
//! that line towards `+y`. The first edge it meets bounds the face that holds `p⁺`: nothing lies
//! between them. The row's part is read from the edges near `reach` (it lies inside its square);
//! the line's from the blocks of that grid line (one walk, and one descent in each block), as a
//! corner's winding is ([`CellIndex::corner_winding`]). An edge is met on the row where it
//! crosses it, on the line where it crosses the line: compared exactly, ties broken as the
//! infinitesimal moves break them.

use std::cmp::Ordering;

use super::radix::key;
use super::{CellIndex, VERTICAL, add, count, ray_crossing};
use crate::{CellRange, GeomError, GridPoint};

/// What lies around a point ([`CellIndex::face_edge`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Face {
    /// The edge, by its ends, that bounds the face holding the point moved by `(ε, ε²)`.
    Edge(GridPoint, GridPoint),
    /// No edge: the point lies outside every ring.
    Outside,
}

/// A fraction `(num, den)`, its denominator positive.
type Frac = (i128, i128);

/// Where an edge crosses a line: `v` there, then its slope `dv / du` ([`crossing`]).
type Crossing = (Frac, Frac);

/// The nearest edge met so far, with where it crossed.
type Nearest = Option<(Crossing, (GridPoint, GridPoint))>;

/// Where an edge `a → b` that crosses the line `u = at` (moved by ε) does so: `v` there as a
/// fraction, then its slope `dv / du`. Edges compare by this the way they lie along the line just
/// past it.
fn crossing(a: (i128, i128), b: (i128, i128), at: i128) -> Crossing {
    let (du, dv) = (b.0 - a.0, b.1 - a.1);
    let s = du.signum();
    ((a.1 * du * s + (at - a.0) * dv * s, du.abs()), (dv * s, du.abs()))
}

fn compare(p: Crossing, q: Crossing) -> Ordering {
    let frac = |x: Frac, y: Frac| (x.0 * y.1).cmp(&(y.0 * x.1));
    frac(p.0, q.0).then_with(|| frac(p.1, q.1))
}

impl CellIndex {
    /// The edge first met on the way from `p⁺` along its row to the left side of `reach`'s last
    /// column, then along that grid line towards `+y` (see the [module](self) docs), by its ends;
    /// [`Face::Outside`] when the way meets no edge. `p` must lie left of that column, inside
    /// `reach` (else [`GeomError::Mismatch`]); refused as the lookups refuse.
    ///
    /// For `p` a ring's greatest vertex (the largest `x`, then `y`), `p⁺` lies in the wedge outside
    /// the ring between its two edges at `p`, which no other edge there divides (`crate::pairing`:
    /// an arriving edge goes on along the first edge met turning towards its land), so the face is
    /// the one around the ring even where other rings touch it at `p`.
    pub fn face_edge(&mut self, p: GridPoint, reach: CellRange) -> Result<Face, GeomError> {
        let log2 = self.size.log2();
        let column = reach.max.x;
        let line = i128::from(column) << log2;
        let (px, py) = (i128::from(p.x), i128::from(p.y));
        let inside = |c: i64, lo: i64, hi: i64| (i128::from(lo) << log2) <= c.into() && i128::from(c) < (i128::from(hi) + 1) << log2;
        if px >= line || !inside(p.x, reach.min.x, reach.max.x) || !inside(p.y, reach.min.y, reach.max.y) {
            return Err(GeomError::Mismatch);
        }
        // The row: the edges that cross it ahead of p⁺ and not ahead of the line's point, nearest
        // first (by where they cross the row just past it: with x and y swapped, a crossing of the
        // line y = py moved by ε²).
        let mut best: Nearest = None;
        let candidates = self.edges_in(reach)?;
        add(&mut self.work.clipping, count(candidates.len()));
        for slot in candidates {
            let (a, b) = self.edge(slot);
            if ray_crossing(a, b, px, py) == 0 || ray_crossing(a, b, line, py) != 0 {
                continue;
            }
            let at = crossing((i128::from(a.y), i128::from(a.x)), (i128::from(b.y), i128::from(b.x)), py);
            if best.is_none_or(|(found, _)| compare(at, found) == Ordering::Less) {
                best = Some((at, (a, b)));
            }
        }
        if let Some((_, (a, b))) = best {
            return Ok(Face::Edge(a, b));
        }
        // The line: in each of its blocks, the first edge beyond the point; the nearest of those.
        let Some(k) = key(i128::from(column), self.bits) else { return Ok(Face::Outside) };
        let (found, steps) = self.lines[usize::from(VERTICAL)].along(k);
        add(&mut self.work.depth, steps);
        let mut best: Nearest = None;
        for (_, id) in found {
            let Some(block) = self.blocks.get(id as usize).and_then(Option::as_ref) else { continue };
            let (first, steps) = block.set.first_failing(&|piece: &super::Piece| !piece.beyond(line, py));
            add(&mut self.work.lookups, 1);
            add(&mut self.work.depth, steps);
            let Some(piece) = first else { continue };
            let at = crossing(piece.a, piece.b, line);
            if best.is_none_or(|(found, _)| compare(at, found) == Ordering::Less) {
                best = Some((at, piece.ends));
            }
        }
        Ok(best.map_or(Face::Outside, |(_, (a, b))| Face::Edge(a, b)))
    }
}
