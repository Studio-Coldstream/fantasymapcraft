//! The grid's arithmetic: points in sub-cells, exact integer predicates, the snap rule for crossings and
//! lengths along a wall. No floating point is used anywhere in the crate.

use fantasymapcraft_geom::GridPoint;

use crate::BattleError;

/// Sub-cells per cell (decision D-g, proposal: 1/16 of a cell). The stored cell is a power of two, so a
/// sixteenth is exact and gives halves, quarters and eighths. Thirds (owner's question 1) would need 12; the
/// crate reads this constant and nothing else for it.
pub const SUB: i64 = 16;

/// The farthest a point may lie from the origin on either axis, in sub-cells: 4,096 cells. It keeps every
/// product of the side test ([`side_in`]) within 128 bits.
pub const MAX_COORD: i64 = 1 << 16;

/// The perturbation scale of [`side_in`]: a point off a wall's middle by its normal over twice this, which
/// lies nearer the wall than any other wall can pass while [`MAX_COORD`] holds.
const PERTURB: i128 = 1 << 41;

/// `p` checked against [`MAX_COORD`].
pub(crate) fn checked(p: GridPoint) -> Result<GridPoint, BattleError> {
    let range = -MAX_COORD..=MAX_COORD;
    if range.contains(&p.x) && range.contains(&p.y) { Ok(p) } else { Err(BattleError::Coordinate { x: p.x, y: p.y }) }
}

/// `(a − o) × (b − o)`, exact.
pub fn cross(o: GridPoint, a: GridPoint, b: GridPoint) -> i128 {
    let (ax, ay) = (i128::from(a.x) - i128::from(o.x), i128::from(a.y) - i128::from(o.y));
    let (bx, by) = (i128::from(b.x) - i128::from(o.x), i128::from(b.y) - i128::from(o.y));
    ax * by - ay * bx
}

/// `(a − o) · (b − o)`, exact.
pub fn dot(o: GridPoint, a: GridPoint, b: GridPoint) -> i128 {
    let (ax, ay) = (i128::from(a.x) - i128::from(o.x), i128::from(a.y) - i128::from(o.y));
    let (bx, by) = (i128::from(b.x) - i128::from(o.x), i128::from(b.y) - i128::from(o.y));
    ax * bx + ay * by
}

/// Whether `p` lies on the segment `a`–`b` strictly between its ends.
pub fn strictly_on(a: GridPoint, b: GridPoint, p: GridPoint) -> bool {
    p != a && p != b && cross(a, b, p) == 0 && dot(a, b, p) > 0 && dot(b, a, p) > 0
}

/// The integer square root, rounded down.
pub(crate) fn isqrt(n: u128) -> u128 {
    if n < 2 {
        return n;
    }
    // Newton's method from above, exact on integers.
    let mut x = n;
    let mut y = x.div_ceil(2);
    while y < x {
        x = y;
        y = (x + n / x) / 2;
    }
    x
}

/// The length of `a`–`b` in sub-cells, rounded down: what an opening's offset and width are measured in.
/// Exact along the grid's axes.
pub fn length(a: GridPoint, b: GridPoint) -> i64 {
    let d = dot(a, b, b).unsigned_abs();
    i64::try_from(isqrt(d)).unwrap_or(i64::MAX)
}

/// `n / d` rounded to the nearest integer, halves up (`d > 0`).
fn round_div(n: i128, d: i128) -> i128 {
    (2 * n + d).div_euclid(2 * d)
}

/// **The snap rule** (decision D-g): a crossing of two walls at the exact rational point
/// `(x / d, y / d)` stands at the nearest sub-cell point, each coordinate rounded to the nearest whole
/// sub-cell with halves rounded up (towards `+∞`). Both walls are split there, so each bends by at most
/// half a sub-cell on each axis; walls that then cross anew are snapped by the same rule.
pub fn snap(x: i128, y: i128, d: i128) -> GridPoint {
    let (x, y, d) = if d < 0 { (-x, -y, -d) } else { (x, y, d) };
    let to = |v: i128| i64::try_from(round_div(v, d.max(1))).unwrap_or(0);
    GridPoint::new(to(x), to(y))
}

/// How two segments meet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Meet {
    /// Not at all, or only at a shared end.
    Apart,
    /// They cross at one point inside both: where it snaps to.
    Cross(GridPoint),
    /// They lie on one line and share a stretch of positive length, from the first point to the second
    /// along the first segment.
    Overlap(GridPoint, GridPoint),
    /// An end of the second lies inside the first.
    EndOfSecond(GridPoint),
    /// An end of the first lies inside the second.
    EndOfFirst(GridPoint),
}

/// How `a`–`b` and `c`–`d` meet, exactly.
pub(crate) fn meet(a: GridPoint, b: GridPoint, c: GridPoint, d: GridPoint) -> Meet {
    if a.x.max(b.x) < c.x.min(d.x) || c.x.max(d.x) < a.x.min(b.x) || a.y.max(b.y) < c.y.min(d.y) || c.y.max(d.y) < a.y.min(b.y) {
        return Meet::Apart;
    }
    let (d1, d2) = (cross(a, b, c), cross(a, b, d));
    if d1 == 0 && d2 == 0 {
        // On one line: compare along the first.
        let len = dot(a, b, b);
        let (tc, td) = (dot(a, b, c), dot(a, b, d));
        let lo = tc.min(td).max(0);
        let hi = tc.max(td).min(len);
        if hi <= lo {
            return Meet::Apart;
        }
        let at = |t: i128| [(0, a), (len, b), (tc, c), (td, d)].into_iter().find(|(s, _)| *s == t).map_or(a, |(_, p)| p);
        return Meet::Overlap(at(lo), at(hi));
    }
    let (d3, d4) = (cross(c, d, a), cross(c, d, b));
    if d1.signum() * d2.signum() < 0 && d3.signum() * d4.signum() < 0 {
        // a + (b − a)·d3 / (d3 − d4)
        let den = d3 - d4;
        let x = i128::from(a.x) * den + (i128::from(b.x) - i128::from(a.x)) * d3;
        let y = i128::from(a.y) * den + (i128::from(b.y) - i128::from(a.y)) * d3;
        return Meet::Cross(snap(x, y, den));
    }
    for p in [c, d] {
        if strictly_on(a, b, p) {
            return Meet::EndOfSecond(p);
        }
    }
    for p in [a, b] {
        if strictly_on(c, d, p) {
            return Meet::EndOfFirst(p);
        }
    }
    Meet::Apart
}

/// Whether the point just to the left (`left`) or right of the middle of `a`–`b` lies inside the region bounded
/// by `segments` (even-odd: the segments form closed walks). The point is the middle moved along the wall's
/// normal by a distance far below a sub-cell, so it is inside exactly when the ground on that side of the
/// wall, next to its middle, is.
pub fn side_in(segments: &[(GridPoint, GridPoint)], a: GridPoint, b: GridPoint, left: bool) -> bool {
    let (dx, dy) = (i128::from(b.x) - i128::from(a.x), i128::from(b.y) - i128::from(a.y));
    // The left normal (−dy, dx): cross((dx, dy), (−dy, dx)) > 0.
    let (nx, ny) = if left { (-dy, dx) } else { (dy, -dx) };
    let px = PERTURB * (i128::from(a.x) + i128::from(b.x)) + nx;
    let py = PERTURB * (i128::from(a.y) + i128::from(b.y)) + ny;
    let scale = 2 * PERTURB;
    let mut inside = false;
    for &(p, q) in segments {
        let (x0, y0) = (i128::from(p.x) * scale, i128::from(p.y) * scale);
        let (x1, y1) = (i128::from(q.x) * scale, i128::from(q.y) * scale);
        if (y0 > py) != (y1 > py) {
            // Whether the ray to +x from the point crosses this segment.
            let s = (x1 - x0) * (py - y0) - (px - x0) * (y1 - y0);
            if (s > 0) == (y1 > y0) {
                inside = !inside;
            }
        }
    }
    inside
}

/// A closed ring's segments.
pub(crate) fn ring_segments(ring: &[GridPoint]) -> Vec<(GridPoint, GridPoint)> {
    ring.iter().enumerate().filter_map(|(i, &p)| ring.get((i + 1) % ring.len()).map(|&q| (p, q))).collect()
}

/// Whether the grid point `p` lies strictly inside the region of `rings` (even-odd); `p` must not lie on
/// their boundary.
pub(crate) fn point_in(rings: &[&[GridPoint]], p: GridPoint) -> bool {
    let (px, py) = (i128::from(p.x), i128::from(p.y));
    let mut inside = false;
    for ring in rings {
        for (i, a) in ring.iter().enumerate() {
            let Some(b) = ring.get((i + 1) % ring.len()) else { continue };
            let (x0, y0, x1, y1) = (i128::from(a.x), i128::from(a.y), i128::from(b.x), i128::from(b.y));
            if (y0 > py) != (y1 > py) {
                let s = (x1 - x0) * (py - y0) - (px - x0) * (y1 - y0);
                if (s > 0) == (y1 > y0) {
                    inside = !inside;
                }
            }
        }
    }
    inside
}

/// Twice the signed area of a closed ring (positive: counter-clockwise as `geom` counts it).
pub fn twice_area(ring: &[GridPoint]) -> i128 {
    let mut s = 0i128;
    for (i, a) in ring.iter().enumerate() {
        if let Some(b) = ring.get((i + 1) % ring.len()) {
            s += i128::from(a.x) * i128::from(b.y) - i128::from(b.x) * i128::from(a.y);
        }
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_crossing_snaps_to_the_nearest_sub_cell() {
        let p = |x, y| GridPoint::new(x, y);
        // Two diagonals crossing at (1.5, 0.5), off the grid: the snapped point is within half a sub-cell of it.
        let Meet::Cross(s) = meet(p(0, 0), p(3, 1), p(0, 1), p(3, 0)) else { panic!("they cross") };
        assert!((2 * s.x - 3).abs() <= 1 && (2 * s.y - 1).abs() <= 1, "{s:?}");
        // On the grid, exactly there.
        assert_eq!(meet(p(0, 0), p(4, 0), p(2, -2), p(2, 2)), Meet::Cross(p(2, 0)));
        assert_eq!(meet(p(0, 0), p(4, 0), p(2, 0), p(6, 0)), Meet::Overlap(p(2, 0), p(4, 0)));
        assert_eq!(meet(p(0, 0), p(4, 0), p(4, 0), p(6, 0)), Meet::Apart);
        assert_eq!(meet(p(0, 0), p(4, 0), p(2, 0), p(2, 3)), Meet::EndOfSecond(p(2, 0)));
    }
}
