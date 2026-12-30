//! The smoothed copy of a coast that ripples, shallows and hatching follow (HP-02 Q3: ripples on
//! the fractal detail look busy), and the anchors that keep its pieces local.
//!
//! **Anchors.** Every edge is cut where it crosses a line of a fixed map grid ([`ANCHOR_GRID`]):
//! a point is put there (on the grid, the other coordinate the line's exact crossing rounded half
//! to even, in integer arithmetic, so it depends on the line alone) and is an anchor. A vertex on
//! a grid line is an anchor (the coast may cross into the next cell through it), and so is one
//! whose coordinates' hash falls in one of [`ANCHOR_EVERY`] buckets. All are properties of the
//! coast where they are: an edit far away neither adds nor removes one here,
//! and a long edge lengthened at its far end keeps the anchors along the rest of it. A ring is cut
//! at its anchors into pieces, so a piece never leaves one grid cell, and every piece is worked on
//! alone: what lies between two anchors that an edit did not reach comes out the same bits. A ring
//! with no anchor (inside one cell, no hashed vertex) is one piece from its canonical start (its
//! smallest vertex), so it too changes only when it changes.
//!
//! **Smoothing** (also at `ε` of 0: the land cut at the grid, so a long edge is in pieces even
//! unsmoothed) is Douglas–Peucker within `ε` per piece, keeping both ends: every vertex of the
//! coast lies within `ε` of the copy and every vertex of the copy is a vertex of the coast or an
//! anchor on it, so the two lie within `ε` and half a quantum of each other (Hausdorff), and a
//! point outside the copy by `d > ε` lies outside the land, between `d − ε` and `d + ε` from it. A
//! ring keeps at least three vertices, so a small island is a triangle, not nothing. The loops are
//! resolved by `geom`'s non-zero union.

use fantasymapcraft_base::{Limits, QUANTA_PER_MU};
use fantasymapcraft_geom::{BooleanBudget, GridPoint, MultiPolygon, Ring};

use fantasymapcraft_brush::BrushError;

/// One vertex in this many is an anchor, on average.
pub const ANCHOR_EVERY: u64 = 24;
/// The side of the map grid whose lines cut the coast into pieces, in quanta (32 map units).
pub const ANCHOR_GRID: i64 = 32 * QUANTA_PER_MU;

/// Whether the vertex `p` is an anchor: on a grid line, or hashed; a property of the point alone.
fn is_anchor(p: GridPoint) -> bool {
    p.x.rem_euclid(ANCHOR_GRID) == 0 || p.y.rem_euclid(ANCHOR_GRID) == 0 || is_hashed(p)
}

/// Whether the vertex `p` is a hashed anchor.
pub(crate) fn is_hashed(p: GridPoint) -> bool {
    let mut z = (p.x as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ (p.y as u64).wrapping_mul(0xC2B2_AE3D_27D4_EB4F);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    (z ^ (z >> 31)).is_multiple_of(ANCHOR_EVERY)
}

/// The cell of the anchor grid the point `(x, y)` (quanta) lies in.
pub(crate) fn cell(x: f64, y: f64) -> (i64, i64) {
    let g = ANCHOR_GRID as f64;
    // Coordinates are within the map's extent: the quotients fit an i64.
    ((x / g).floor() as i64, (y / g).floor() as i64)
}

/// How many grid lines lie strictly between `u0` and `u1` on one axis.
fn lines(u0: i64, u1: i64) -> u64 {
    let (lo, hi) = (u0.min(u1), u0.max(u1));
    if hi <= lo {
        return 0;
    }
    u64::try_from((hi - 1).div_euclid(ANCHOR_GRID) - lo.div_euclid(ANCHOR_GRID)).unwrap_or(0)
}

/// How many anchors cutting `region`'s edges at the grid adds, counted before any is made.
pub(crate) fn crossings(region: &MultiPolygon) -> u64 {
    region.rings().flat_map(Ring::edges).map(|(a, b)| lines(a.x, b.x).saturating_add(lines(a.y, b.y))).fold(0, u64::saturating_add)
}

/// `n / d` rounded to the nearest integer, halves to even, exactly (`d > 0`).
fn round_half_even(n: i128, d: i128) -> i128 {
    let (q, r) = (n.div_euclid(d), n.rem_euclid(d));
    match (2 * r).cmp(&d) {
        std::cmp::Ordering::Less => q,
        std::cmp::Ordering::Greater => q + 1,
        std::cmp::Ordering::Equal => q + (q & 1),
    }
}

/// Where the line through `a` and `b` meets the grid line `u = m` on the axis `x` (or `y` when
/// `steep`), the other coordinate rounded half to even, in exact integer arithmetic: a function
/// of the line alone, so every edge along it gives the same point, whatever its ends.
fn crossing(a: GridPoint, b: GridPoint, m: i64, on_y: bool) -> GridPoint {
    let (ua, va, du, dv) = if on_y { (a.y, a.x, b.y - a.y, b.x - a.x) } else { (a.x, a.y, b.x - a.x, b.y - a.y) };
    // v = va + (m − ua)·dv/du, as one fraction over a positive denominator.
    let (num, den) = (i128::from(va) * i128::from(du) + i128::from(m - ua) * i128::from(dv), i128::from(du));
    let (num, den) = if den < 0 { (-num, -den) } else { (num, den) };
    // Within the map's extent: the rounded coordinate fits an i64.
    let v = i64::try_from(round_half_even(num, den)).unwrap_or(0);
    if on_y { GridPoint::new(v, m) } else { GridPoint::new(m, v) }
}

/// The closed ring `points` with a point added wherever an edge crosses a grid line, each point
/// with whether it is an anchor.
fn cut(points: &[GridPoint]) -> Vec<(GridPoint, bool)> {
    let n = points.len();
    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        let (a, b) = (at(points, i), at(points, i + 1));
        out.push((a, is_anchor(a)));
        // Each crossing on its grid line exactly, with its parameter along the edge as an exact
        // fraction `(m − u_a) / (u_b − u_a)` (numerator and a positive denominator).
        let mut cuts: Vec<((i128, i128), GridPoint)> = Vec::new();
        let g = ANCHOR_GRID;
        for on_y in [false, true] {
            let (ua, ub) = if on_y { (a.y, b.y) } else { (a.x, b.x) };
            if ua == ub {
                continue;
            }
            let (lo, hi) = (ua.min(ub), ua.max(ub));
            let mut m = (lo.div_euclid(g) + 1) * g;
            while m < hi {
                let (num, den) = (i128::from(m - ua), i128::from(ub - ua));
                let t = if den < 0 { (-num, -den) } else { (num, den) };
                cuts.push((t, crossing(a, b, m, on_y)));
                m += g;
            }
        }
        cuts.sort_by(|p, q| (p.0.0 * q.0.1).cmp(&(q.0.0 * p.0.1)).then(p.1.cmp(&q.1)));
        for (_, p) in cuts {
            if p != a && p != b && out.last().is_none_or(|l| l.0 != p) {
                out.push((p, true));
            }
        }
    }
    out
}

/// How many points of `land`, cut at the grid, lie in each cell: every cell the coast crosses
/// holds at least one (where it enters across the cell's lower side, or leaves across it).
/// Counted by the caller first ([`crossings`]), the map's bytes charged by it too; each ring's cut
/// is charged to the run's byte account before it is made ([`working_bytes`]), and let go after.
pub(crate) fn coast_cells(land: &MultiPolygon, meter: &mut dyn super::Meter) -> Result<std::collections::BTreeMap<(i64, i64), u64>, BrushError> {
    let mut out = std::collections::BTreeMap::new();
    for ring in land.rings() {
        let working = working_bytes(ring);
        super::hold(meter, working)?;
        for (p, _) in cut(ring.points()) {
            *out.entry(cell(p.x as f64, p.y as f64)).or_insert(0) += 1;
        }
        super::let_go(meter, working);
    }
    Ok(out)
}

/// What smoothing one ring holds while it works, for each point of the ring cut at the grid (its
/// own and the crossings its edges add): the cut's points with their anchor flags (24 B, the list
/// up to twice as long), the points and flags apart (17 B), the anchors' places and the pieces
/// (8 B and 16 B, the places' list up to twice as long), one piece's points and flags (17 B), its
/// Douglas–Peucker stack (16 B an entry, an entry a point at most, up to twice as long) and the
/// points kept (16 B, up to twice): 194 B, with room for the allocator's rounding.
const SMOOTH_BYTES_PER_POINT: u64 = 256;
/// What cutting an edge holds for each grid line it crosses: the crossing and its place along the
/// edge (48 B), the list up to twice as long.
const SMOOTH_BYTES_PER_CROSSING: u64 = 96;

/// What smoothing `ring` ([`smooth_ring`]), or cutting it at the grid, holds at most while it
/// works, counted before it is made (#673).
fn working_bytes(ring: &Ring) -> u64 {
    let crossings = ring.edges().map(|(a, b)| lines(a.x, b.x).saturating_add(lines(a.y, b.y))).fold(0, u64::saturating_add);
    let points = u64::try_from(ring.points().len()).unwrap_or(u64::MAX).saturating_add(crossings);
    points.saturating_mul(SMOOTH_BYTES_PER_POINT).saturating_add(crossings.saturating_mul(SMOOTH_BYTES_PER_CROSSING))
}

/// The pieces of a closed ring of `anchors.len()` points between its anchors: each `(start, len)`
/// covers points `start..=start + len` (indices modulo the length), so consecutive pieces share
/// their ends. With no anchor, one piece from point 0 around to itself.
pub(crate) fn pieces(anchors: &[bool]) -> Vec<(usize, usize)> {
    let n = anchors.len();
    let at: Vec<usize> = (0..n).filter(|&i| anchors.get(i).copied().unwrap_or(false)).collect();
    match at.as_slice() {
        [] => vec![(0, n)],
        [only] => vec![(*only, n)],
        _ => at.iter().zip(at.iter().cycle().skip(1)).map(|(&a, &b)| (a, if b > a { b - a } else { b + n - a })).collect(),
    }
}

fn at(points: &[GridPoint], i: usize) -> GridPoint {
    points.get(i % points.len().max(1)).copied().unwrap_or_default()
}

/// The distance from `p` to the segment `a`–`b`, in quanta.
pub(crate) fn to_segment(p: GridPoint, a: GridPoint, b: GridPoint) -> f64 {
    let (ex, ey) = ((b.x - a.x) as f64, (b.y - a.y) as f64);
    let (px, py) = ((p.x - a.x) as f64, (p.y - a.y) as f64);
    let len2 = ex * ex + ey * ey;
    let t = if len2 > 0.0 { ((px * ex + py * ey) / len2).clamp(0.0, 1.0) } else { 0.0 };
    let (dx, dy) = (px - t * ex, py - t * ey);
    (dx * dx + dy * dy).sqrt()
}

/// Marks in `keep` (indices into the piece, `0..=len`) the vertices Douglas–Peucker keeps within
/// `eps` between `first` and `last`.
fn simplify(piece: &[GridPoint], first: usize, last: usize, eps: f64, keep: &mut [bool]) {
    let mut stack = vec![(first, last)];
    while let Some((a, b)) = stack.pop() {
        if b <= a + 1 {
            continue;
        }
        let (pa, pb) = (at(piece, a), at(piece, b));
        let mut far = (0.0, a);
        for i in a + 1..b {
            let d = to_segment(at(piece, i), pa, pb);
            if d > far.0 {
                far = (d, i);
            }
        }
        if far.0 > eps {
            if let Some(k) = keep.get_mut(far.1) {
                *k = true;
            }
            stack.push((a, far.1));
            stack.push((far.1, b));
        }
    }
}

/// One ring smoothed: cut at the grid, its points kept by Douglas–Peucker within `eps`, piece by
/// piece between anchors, at least three of them.
pub(crate) fn smooth_ring(ring: &Ring, eps: f64) -> Vec<GridPoint> {
    let dense = cut(ring.points());
    let points: Vec<GridPoint> = dense.iter().map(|d| d.0).collect();
    let anchors: Vec<bool> = dense.iter().map(|d| d.1).collect();
    let n = points.len();
    let mut out = Vec::new();
    for (start, len) in pieces(&anchors) {
        let piece: Vec<GridPoint> = (0..=len).map(|i| at(&points, start + i)).collect();
        let mut keep = vec![false; piece.len()];
        if let Some(k) = keep.first_mut() {
            *k = true;
        }
        if len == n {
            // The whole ring as one piece: split it at its vertex farthest from the start first,
            // so a closed loop is not measured against a segment of zero length.
            let start_point = at(&piece, 0);
            let far = (1..len).max_by_key(|&i| {
                let p = at(&piece, i);
                let (dx, dy) = (i128::from(p.x - start_point.x), i128::from(p.y - start_point.y));
                dx * dx + dy * dy
            });
            if let Some(f) = far {
                if let Some(k) = keep.get_mut(f) {
                    *k = true;
                }
                simplify(&piece, 0, f, eps, &mut keep);
                simplify(&piece, f, len, eps, &mut keep);
            }
        } else {
            simplify(&piece, 0, len, eps, &mut keep);
        }
        // The piece's last vertex is the next piece's first.
        out.extend(piece.iter().zip(&keep).take(len).filter(|(_, k)| **k).map(|(p, _)| *p));
    }
    if out.len() < 3 && n >= 3 {
        // Too few kept to enclose anything: the triangle of the start and the two vertices
        // farthest from it and from each other.
        let a = at(&points, 0);
        let b = (1..n).map(|i| at(&points, i)).max_by_key(|p| {
            let (dx, dy) = (i128::from(p.x - a.x), i128::from(p.y - a.y));
            dx * dx + dy * dy
        });
        if let Some(b) = b {
            let ib = points.iter().position(|p| *p == b).unwrap_or(1);
            let c = (1..n).filter(|&i| i != ib).max_by(|&i, &j| to_segment(at(&points, i), a, b).total_cmp(&to_segment(at(&points, j), a, b)));
            if let Some(ic) = c {
                let mut idx = [0, ib, ic];
                idx.sort_unstable();
                return idx.iter().map(|&i| at(&points, i)).collect();
            }
        }
    }
    out
}

/// The smoothed copy of `land` within `eps` quanta (see the [module](self) docs); `eps` of 0 gives
/// the land cut at the grid (its anchors within half a quantum of it, so a long edge is still cut
/// into pieces that an edit far along it leaves alone). Refused before any work: cutting the
/// edges at the grid would add more than `max_points` points.
pub fn smoothed(land: &MultiPolygon, eps: f64, limits: &Limits, budget: &BooleanBudget, max_points: u64) -> Result<MultiPolygon, BrushError> {
    smoothed_metered(land, eps, limits, budget, max_points, &mut super::Unmetered)
}

/// [`smoothed`], charging `meter` (the treatment's "Metering"): the land's points and those the
/// grid's crossings add before the loops are made, then the estimate of the region's vertices
/// reserved before it is made from them, and settled. In the meter's byte account (#673): the
/// loops, and each ring's working set while it is smoothed ([`working_bytes`]), before they are
/// made; once it has ended only the copy it gives stays charged, and on a refusal nothing.
pub fn smoothed_metered(
    land: &MultiPolygon,
    eps: f64,
    limits: &Limits,
    budget: &BooleanBudget,
    max_points: u64,
    meter: &mut dyn super::Meter,
) -> Result<MultiPolygon, BrushError> {
    super::balanced(meter, super::bytes_of, |meter| smoothed_counted(land, eps, limits, budget, max_points, meter))
}

/// [`smoothed_metered`], what it holds charged to the meter's byte account as it goes.
fn smoothed_counted(
    land: &MultiPolygon,
    eps: f64,
    limits: &Limits,
    budget: &BooleanBudget,
    max_points: u64,
    meter: &mut dyn super::Meter,
) -> Result<MultiPolygon, BrushError> {
    if land.is_empty() {
        return Ok(land.clone());
    }
    let eps = eps.max(0.0);
    let added = crossings(land);
    if added > max_points {
        return Err(BrushError::OverVertexBudget { vertices: added, allowed: max_points });
    }
    let points: u64 = land.rings().map(|r| u64::try_from(r.points().len()).unwrap_or(u64::MAX)).fold(added, u64::saturating_add);
    super::pay(meter, points)?;
    // The loops, charged to the run's byte account before they are made, and let go once the copy
    // is made of them.
    let held = super::loop_bytes(points, u64::try_from(land.rings().count()).unwrap_or(u64::MAX));
    super::hold(meter, held)?;
    let mut loops: Vec<Vec<GridPoint>> = Vec::new();
    for ring in land.rings() {
        let working = working_bytes(ring);
        super::hold(meter, working)?;
        let smoothed = smooth_ring(ring, eps);
        super::let_go(meter, working);
        if smoothed.len() >= 3 {
            loops.push(smoothed);
        }
    }
    let copy = super::run_op(meter, super::Op::Loops(&loops), limits, budget);
    super::let_go(meter, held);
    copy
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A ring whose coast steps from cell to cell through its own vertices on the grid's lines,
    /// none of them hashed, zigzagging less than the smoothing: the copy still keeps every one, so
    /// each of its edges lies in one cell or runs along an axis (an edit at one end cannot move
    /// the piece at the other).
    #[test]
    fn a_coast_crossing_the_grid_through_its_vertices_is_cut_there() {
        let g = ANCHOR_GRID;
        let coast = |c: i64| (0..=40).map(move |k| GridPoint::new(k * g, c + k * 1000 + (k % 2) * 500));
        // A row where no vertex of the coast is hashed, so only the grid can cut it.
        let c = (1..g).map(|c| 10 * g + c).find(|&c| coast(c).all(|p| !is_hashed(p))).unwrap();
        let mut points: Vec<GridPoint> = coast(c).collect();
        points.extend([GridPoint::new(40 * g, c + 6 * g + 7), GridPoint::new(0, c + 6 * g + 7)]);
        let land = MultiPolygon::from_loops(&[points], &Limits::default(), &BooleanBudget::default()).unwrap();
        let copy = smoothed(&land, 512.0, &Limits::default(), &BooleanBudget::default(), u64::MAX).unwrap();
        for (a, b) in copy.rings().flat_map(Ring::edges) {
            let cells = |p: GridPoint| [p.x.div_euclid(g), (p.x - 1).div_euclid(g)].map(|x| [p.y.div_euclid(g), (p.y - 1).div_euclid(g)].map(|y| (x, y)));
            let shared = cells(a).as_flattened().iter().any(|ca| cells(b).as_flattened().contains(ca));
            assert!(shared || a.x == b.x || a.y == b.y, "{a:?}–{b:?} leaves its cell");
        }
    }
}
