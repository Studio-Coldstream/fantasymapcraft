//! Exact area questions about regions on the sub-cell grid, with no crossing rounded: whether what lies inside every
//! one of some regions and outside all of others has any area.
//!
//! The answer is found on the regions' edges: if the set has area, part of its boundary runs along an edge, and the
//! set lies on one side of it there. So every edge is cut where any other edge meets it (at rational points along
//! it), and beside the middle of each piece, a vanishing step to either side, the point is tested against every
//! region. Points are kept as integers over a common denominator; with coordinates within [`crate::MAX_COORD`] every
//! product fits an `i128` (a middle's denominator is below 2^74, its numerators below 2^92, a test's products below
//! 2^111).

use fantasymapcraft_geom::GridPoint;

use crate::BattleError;
use crate::plan::Work;

/// A region: closed rings, even-odd.
pub(crate) type Rings<'a> = Vec<&'a [GridPoint]>;

fn edges<'a>(rings: &'a [&'a [GridPoint]]) -> impl Iterator<Item = (GridPoint, GridPoint)> + 'a {
    rings.iter().flat_map(|r| r.iter().enumerate().filter_map(|(i, &a)| r.get((i + 1) % r.len()).map(|&b| (a, b)))).filter(|(a, b)| a != b)
}

fn sub(a: GridPoint, b: GridPoint) -> (i128, i128) {
    (i128::from(b.x) - i128::from(a.x), i128::from(b.y) - i128::from(a.y))
}

fn cross(u: (i128, i128), v: (i128, i128)) -> i128 {
    u.0 * v.1 - u.1 * v.0
}

/// A fraction `n / d`, `d > 0`.
#[derive(Clone, Copy)]
struct Frac(i128, i128);

impl Frac {
    fn new(n: i128, d: i128) -> Frac {
        if d < 0 { Frac(-n, -d) } else { Frac(n, d) }
    }

    fn cmp(self, o: Frac) -> std::cmp::Ordering {
        (self.0 * o.1).cmp(&(o.0 * self.1))
    }
}

/// Where along `a`–`b` (0 at `a`, 1 at `b`) the segment `c`–`d` meets it, strictly between its ends.
fn meets(a: GridPoint, b: GridPoint, c: GridPoint, d: GridPoint, out: &mut Vec<Frac>) {
    let (e, f) = (sub(a, b), sub(c, d));
    let den = cross(e, f);
    let inside = |t: Frac| t.0 > 0 && t.0 < t.1;
    if den == 0 {
        // Parallel: only a segment on the same line meets it, at its ends.
        if cross(e, sub(a, c)) != 0 {
            return;
        }
        let len = e.0 * e.0 + e.1 * e.1;
        for p in [c, d] {
            let v = sub(a, p);
            let t = Frac::new(v.0 * e.0 + v.1 * e.1, len);
            if inside(t) {
                out.push(t);
            }
        }
        return;
    }
    // a + t·e = c + u·f: t = cross(c − a, f) / cross(e, f), u = cross(c − a, e) / cross(e, f).
    let ac = sub(a, c);
    let (t, u) = (Frac::new(cross(ac, f), den), Frac::new(cross(ac, e), den));
    if inside(t) && u.0 >= 0 && u.0 <= u.1 {
        out.push(t);
    }
}

/// The point `(x / w, y / w)` moved a vanishing step along `(nx, ny)`, inside `rings` (even-odd; a ray to `+x`).
/// It lies on no edge: it is beside the middle of a piece no edge crosses.
fn inside(rings: &[&[GridPoint]], (x, y, w): (i128, i128, i128), (nx, ny): (i128, i128)) -> bool {
    let mut inside = false;
    for (p, q) in edges(rings) {
        let (x0, y0, x1, y1) = (i128::from(p.x), i128::from(p.y), i128::from(q.x), i128::from(q.y));
        // Whether `y0` lies above the point: by the coordinates, then by the step.
        let above = |yv: i128| match (yv * w).cmp(&y) {
            std::cmp::Ordering::Greater => true,
            std::cmp::Ordering::Less => false,
            std::cmp::Ordering::Equal => ny < 0,
        };
        if above(y0) != above(y1) {
            let s = (x1 - x0) * (y - y0 * w) - (x - x0 * w) * (y1 - y0);
            let s = if s != 0 { s } else { (x1 - x0) * ny - nx * (y1 - y0) };
            if s != 0 && (s > 0) == (y1 > y0) {
                inside = !inside;
            }
        }
    }
    inside
}

/// Whether what lies inside every region of `within` and outside every region of `without` has any area, exactly.
pub(crate) fn has_area(within: &[Rings<'_>], without: &[Rings<'_>], work: &mut Work) -> Result<bool, BattleError> {
    let all: Vec<(GridPoint, GridPoint)> = within.iter().chain(without).flat_map(|r| edges(r).collect::<Vec<_>>()).collect();
    work.charge(all.len().saturating_mul(all.len()).saturating_mul(2))?;
    let mut ts = Vec::new();
    for &(a, b) in &all {
        ts.clear();
        ts.push(Frac(0, 1));
        ts.push(Frac(1, 1));
        for &(c, d) in &all {
            meets(a, b, c, d, &mut ts);
        }
        ts.sort_by(|p, q| p.cmp(*q));
        ts.dedup_by(|p, q| p.cmp(*q).is_eq());
        work.charge(ts.len().saturating_mul(all.len()))?;
        let e = sub(a, b);
        for pair in ts.windows(2) {
            let [t1, t2] = pair else { continue };
            // The middle a + (t1 + t2)/2 · e, over the denominator 2·d1·d2.
            let (n, w) = (t1.0 * t2.1 + t2.0 * t1.1, 2 * t1.1 * t2.1);
            let m = (i128::from(a.x) * w + n * e.0, i128::from(a.y) * w + n * e.1, w);
            for normal in [(-e.1, e.0), (e.1, -e.0)] {
                if within.iter().all(|r| inside(r, m, normal)) && !without.iter().any(|r| inside(r, m, normal)) {
                    return Ok(true);
                }
            }
        }
    }
    Ok(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(x: i64, y: i64) -> GridPoint {
        GridPoint::new(x, y)
    }

    /// A sliver whose corners fall between grid points still has area; a shape over all of a region leaves none.
    #[test]
    fn a_sliver_with_fractional_corners_has_area_and_a_cover_leaves_none() {
        let square = [p(0, 0), p(10, 0), p(10, 10), p(0, 10)];
        let cut = [p(-1, 1), p(3, -2), p(12, -2), p(12, 12), p(-1, 12)];
        let mut work = Work::new();
        assert!(has_area(&[vec![&square[..]]], &[vec![&cut[..]]], &mut work).unwrap(), "the corner (0,0), (1/3,0), (0,1/4) is left");
        let over = [p(-1, -1), p(11, -1), p(11, 11), p(-1, 11)];
        assert!(!has_area(&[vec![&square[..]]], &[vec![&over[..]]], &mut work).unwrap());
        // Exactly the square, edge on edge, leaves nothing either.
        assert!(!has_area(&[vec![&square[..]]], &[vec![&square[..]]], &mut work).unwrap());
    }
}
