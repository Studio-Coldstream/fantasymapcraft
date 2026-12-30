//! The refit of a region for close views (R5 CO2c): where its boundary runs smoothly, the edges
//! are drawn as the curve through their vertices instead of straight from one to the next.
//!
//! **The curve** of an edge is the centripetal Catmull-Rom span through its ends and the vertex
//! before and after, as a cubic: every vertex stays on the boundary, and where two curved edges
//! meet smoothly they share their direction. At a corner it ends as it comes, the neighbour's
//! direction left out.
//!
//! **Which edges.** One is curved only where
//! - the boundary turns by less than 45° at one end at least, and at the other by no more than 90°
//!   (a turn of 45° or more is a corner, and stays one);
//! - the curve can be seen: it leaves the edge by more than the view's tolerance, and by no more
//!   than the drawing's own (`Refit::most`), so a shape meant to be straight stays so;
//! - every other edge of the region but the two it shares an end with is farther away than twice
//!   its curve reaches.
//!
//! **Why nothing crosses.** A curve lies in the hull of its control points. Two edges that do not
//! follow one another keep their hulls apart by the last rule: if both are curved, they are farther
//! apart than twice the larger reach; if one is, than twice its own.
//! Two that share one have their hulls on either side of the line through it across the boundary's
//! direction there, since neither turns from that direction by 45° and no control point lies
//! farther along an edge than two thirds of it; or, at a corner, within 45° of their own edges,
//! which lie 90° apart or more. So the result needs no check, and what is decided for an edge
//! depends on the edges near it alone, not on the area asked for: two areas that share an edge draw
//! it alike.

use std::collections::BTreeMap;

use fantasymapcraft_base::canon::to_grid;
use fantasymapcraft_base::{Limits, Mu, QUANTA_PER_MU};

use crate::{CellId, CellSize, GridPoint, GridRect, MultiPolygon, Polygon, Ring, flatten_cubic};

/// The cosine a turn of 45° has, a little more: a turn this sharp or sharper is a corner.
const SMOOTH: f64 = 0.7072;
/// A curve that leaves its edge by fewer quanta than this is not drawn: rounding is as large.
const LEAST: f64 = 2.0;
/// How far from its ends' line a cubic goes, as a part of how far its control points do.
const BULGE: f64 = 0.75;
/// The most points one edge's curve is drawn with.
const MAX_POINTS: u32 = 1 << 10;
/// The most cells the edges that show are looked up in, along the longer side.
const CELLS: i64 = 128;

/// How a region is refitted ([`refit`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Refit {
    /// Only edges whose curve can show here are curved.
    pub area: GridRect,
    /// What the view cannot show, in quanta: a curve nearer its edge is not drawn, and one drawn
    /// is within this of the true curve.
    pub tolerance: f64,
    /// The farthest a curve may leave its edge, in quanta.
    pub most: f64,
}

/// An edge's curve: its inner control points, and how far they lie from the edge.
#[derive(Clone, Copy)]
struct Curve {
    inner: [GridPoint; 2],
    reach: f64,
}

fn xy(p: GridPoint) -> [f64; 2] {
    [p.x as f64, p.y as f64]
}

fn sub(a: [f64; 2], b: [f64; 2]) -> [f64; 2] {
    [a[0] - b[0], a[1] - b[1]]
}

fn dot(a: [f64; 2], b: [f64; 2]) -> f64 {
    a[0] * b[0] + a[1] * b[1]
}

fn cross(a: [f64; 2], b: [f64; 2]) -> f64 {
    a[0] * b[1] - a[1] * b[0]
}

fn length(a: [f64; 2]) -> f64 {
    dot(a, a).sqrt()
}

/// The curve from `p1` to `p2`, of the ring's vertices `p0` to `p3`; `None` where the edge stays
/// straight by its own shape.
fn curve(p: [GridPoint; 4], refit: &Refit) -> Option<Curve> {
    let [p0, p1, p2, p3] = p.map(xy);
    let (a, b, c) = (sub(p1, p0), sub(p2, p1), sub(p3, p2));
    let (la, lb, lc) = (length(a), length(b), length(c));
    let (turn1, turn2) = (dot(a, b), dot(b, c));
    let (smooth1, smooth2) = (turn1 >= SMOOTH * la * lb, turn2 >= SMOOTH * lb * lc);
    if turn1 < 0.0 || turn2 < 0.0 || !(smooth1 || smooth2) {
        return None;
    }
    // The control point beside the edge's end `at`, with `along` the edge from there and `back` to
    // the neighbour: `(|back|·along − |along|·back) / (3·√|back|·(√|back| + √|along|))` from it
    // (`brush::spine`'s spans).
    let control = |at: [f64; 2], along: [f64; 2], l: f64, back: [f64; 2], lback: f64| {
        let (d1, d2) = (lback.sqrt(), l.sqrt());
        let den = 3.0 * d1 * (d1 + d2);
        [at[0] + (lback * along[0] - l * back[0]) / den, at[1] + (lback * along[1] - l * back[1]) / den]
    };
    let mut c1 = control(p1, b, lb, [-a[0], -a[1]], la);
    let mut c2 = control(p2, [-b[0], -b[1]], lb, c, lc);
    // At a corner, halfway to the other.
    let half = |p: [f64; 2], q: [f64; 2]| [(p[0] + q[0]) / 2.0, (p[1] + q[1]) / 2.0];
    if !smooth1 {
        c1 = half(p1, c2);
    } else if !smooth2 {
        c2 = half(p2, c1);
    }
    let off = |c: [f64; 2]| cross(b, sub(c, p1)).abs() / lb;
    let reach = off(c1).max(off(c2));
    let point = |c: [f64; 2]| Some(GridPoint::new(to_grid(c[0])?, to_grid(c[1])?));
    let bulge = BULGE * reach;
    (bulge > refit.tolerance.max(LEAST) && bulge <= refit.most).then_some(Curve { inner: [point(c1)?, point(c2)?], reach })
}

/// The distance between the segments `a → b` and `p → q`, in quanta; 0 where they cross.
fn distance(a: GridPoint, b: GridPoint, p: GridPoint, q: GridPoint) -> f64 {
    let (a, b, p, q) = (xy(a), xy(b), xy(p), xy(q));
    let side = |o: [f64; 2], u: [f64; 2], v: [f64; 2]| cross(sub(u, o), sub(v, o));
    if side(p, q, a) * side(p, q, b) < 0.0 && side(a, b, p) * side(a, b, q) < 0.0 {
        return 0.0;
    }
    let to = |x: [f64; 2], u: [f64; 2], v: [f64; 2]| {
        let (e, d) = (sub(v, u), sub(x, u));
        let t = (dot(d, e) / dot(e, e)).clamp(0.0, 1.0);
        length([d[0] - t * e[0], d[1] - t * e[1]])
    };
    to(a, p, q).min(to(b, p, q)).min(to(p, a, b)).min(to(q, a, b))
}

/// `from → to`'s bounds grown by `by` quanta.
fn grown(from: GridPoint, to: GridPoint, by: i64) -> GridRect {
    let r = GridRect::new(from, to);
    let at = |p: GridPoint, by: i64| GridPoint::new(p.x.saturating_add(by), p.y.saturating_add(by));
    GridRect::new(at(r.min(), -by), at(r.max(), by))
}

fn meet(a: GridRect, b: GridRect) -> Option<GridRect> {
    a.intersects(&b).then(|| {
        GridRect::new(GridPoint::new(a.min().x.max(b.min().x), a.min().y.max(b.min().y)), GridPoint::new(a.max().x.min(b.max().x), a.max().y.min(b.max().y)))
    })
}

/// An edge whose curve shows in the area.
struct Curved {
    /// Its ring, its place there and how many edges the ring has.
    at: (usize, usize, usize),
    from: GridPoint,
    to: GridPoint,
    curve: Curve,
    /// Whether nothing found yet is too near.
    clear: bool,
}

impl Curved {
    /// How far from it every other edge must be.
    fn clearance(&self) -> f64 {
        // Two quanta for the control points' and the curves' rounding.
        2.0 * self.curve.reach + 2.0
    }

    /// Where an edge that is too near reaches.
    fn near(&self) -> GridRect {
        grown(self.from, self.to, self.clearance().ceil() as i64)
    }

    /// Whether the edge `i` of ring `ring` is it or follows it or comes before it.
    fn beside(&self, ring: usize, i: usize) -> bool {
        let (own, j, n) = self.at;
        ring == own && (i == j || (i + 1) % n == j || (j + 1) % n == i)
    }
}

/// `region` with the edges [the module](self) names drawn as curves: the same region everywhere
/// else. `None` when none is, so the caller keeps what it has. The memory taken goes with the
/// edges that show in the area. `spend` is asked for each step (an edge read, a cell looked in, a
/// pair measured, a point drawn) before it is taken, so it can also end the work; once it says no,
/// nothing is curved and the answer is `None`.
pub fn refit(region: &MultiPolygon, how: &Refit, limits: &Limits, spend: &mut dyn FnMut(u64) -> bool) -> Option<MultiPolygon> {
    // Nothing on the map is farther from anything than this.
    let how = &Refit { most: how.most.min(limits.max_extent_quanta() as f64 * 2.0), ..*how };
    if how.most <= how.tolerance.max(LEAST) {
        return None;
    }
    let count = |n: usize| u64::try_from(n).unwrap_or(u64::MAX);
    let mut curved: Vec<Curved> = Vec::new();
    for (ring, r) in region.rings().enumerate() {
        let (points, n) = (r.points(), r.points().len());
        if !spend(count(n)) {
            return None;
        }
        let at = |i: usize| points.get(i % n).copied();
        for i in 0..n {
            let (Some(p0), Some(p1), Some(p2), Some(p3)) = (at(i + n - 1), at(i), at(i + 1), at(i + 2)) else { continue };
            let shows = |c: &Curve| grown(p1, p2, c.reach.ceil() as i64 + 1).intersects(&how.area);
            if let Some(curve) = curve([p0, p1, p2, p3], how).filter(shows) {
                curved.push(Curved { at: (ring, i, n), from: p1, to: p2, curve, clear: true });
            }
        }
    }
    clear(region, &mut curved, spend)?;
    draw(region, &curved, how, limits, spend)
}

/// Marks the edges of `curved` that another edge of `region` is too near; `None` when `spend`
/// said no. An edge's answer follows from the edges near it, whatever else is in `curved`.
fn clear(region: &MultiPolygon, curved: &mut [Curved], spend: &mut dyn FnMut(u64) -> bool) -> Option<()> {
    let all = curved.iter().map(Curved::near).reduce(GridRect::union)?;
    // Cells no smaller than the mean edge with its surroundings, so the index grows with the
    // edges it holds, however few of them are long.
    let long = |r: GridRect| (r.max().x - r.min().x).max(r.max().y - r.min().y);
    let mean = (curved.iter().map(|e| long(e.near()) as f64).sum::<f64>() / curved.len() as f64) as i64;
    let side = (long(all) / CELLS).max(mean) + 1;
    let cells = CellSize::new(side.unsigned_abs().next_power_of_two().trailing_zeros()).ok()?;
    let mut by_cell: BTreeMap<CellId, Vec<usize>> = BTreeMap::new();
    for (i, e) in curved.iter().enumerate() {
        let range = cells.cells_of(e.near());
        if !spend(range.count()?) {
            return None;
        }
        for c in range.iter() {
            by_cell.entry(c).or_default().push(i);
        }
    }
    for (ring, r) in region.rings().enumerate() {
        for (i, (from, to)) in r.edges().enumerate() {
            let Some(bounds) = meet(GridRect::new(from, to), all) else { continue };
            let range = cells.cells_of(bounds);
            if !spend(range.count()?) {
                return None;
            }
            for c in range.iter() {
                let Some(here) = by_cell.get(&c) else { continue };
                if !spend(u64::try_from(here.len()).ok()?) {
                    return None;
                }
                for e in here {
                    let Some(e) = curved.get_mut(*e) else { continue };
                    if e.clear && e.near().intersects(&bounds) && !e.beside(ring, i) && distance(e.from, e.to, from, to) <= e.clearance() {
                        e.clear = false;
                    }
                }
            }
        }
    }
    Some(())
}

/// `region` with the clear edges of `curved` (in its order) drawn as their curves.
fn draw(region: &MultiPolygon, curved: &[Curved], how: &Refit, limits: &Limits, spend: &mut dyn FnMut(u64) -> bool) -> Option<MultiPolygon> {
    let tolerance = Mu(how.tolerance.max(LEAST / 2.0) / QUANTA_PER_MU as f64);
    let mut clear = curved.iter().filter(|e| e.clear).peekable();
    clear.peek()?;
    let mut ring = 0..;
    let mut of = |r: &Ring| -> Option<Ring> {
        let ring = ring.next()?;
        let mut points = Vec::with_capacity(r.points().len());
        for (i, &p) in r.points().iter().enumerate() {
            points.push(p);
            // One that would leave the map's limits stays straight, alone.
            if let Some(e) = clear.next_if(|e| (e.at.0, e.at.1) == (ring, i))
                && let Ok(curve) = flatten_cubic([e.from, e.curve.inner[0], e.curve.inner[1], e.to], tolerance, MAX_POINTS, limits)
            {
                if !spend(u64::try_from(curve.len()).ok()?) {
                    return None;
                }
                // Its ends are the ring's own points.
                points.extend(curve.iter().skip(1).take(curve.len().saturating_sub(2)));
            }
        }
        Ring::new(points, limits).ok()
    };
    let mut polygons = Vec::with_capacity(region.polygons().len());
    for p in region.polygons() {
        let outer = of(p.outer())?;
        polygons.push(Polygon::new(outer, p.holes().iter().map(&mut of).collect::<Option<Vec<_>>>()?));
    }
    Some(MultiPolygon::new(polygons))
}
