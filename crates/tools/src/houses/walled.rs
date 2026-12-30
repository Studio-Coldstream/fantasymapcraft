//! Whether a new quarter is in the town's core (D262): at least half of its area inside a closed town wall that goes
//! round one place, without crossing itself.
//!
//! **Exactly.** No crossing is rounded to the grid, so a wall that cuts a quarter near half puts it on the side it is
//! on. Every edge of the quarter and of the wall near the other is cut where any other meets it, at rational points
//! along it; the boundary of what lies inside both is made of the pieces with that set a vanishing step to one side and
//! not the other, and twice its area is the sum of those pieces' cross products (Green's theorem), each its whole
//! edge's times a rational length. That sum is kept as a fraction of unbounded integers ([`Big`]). With coordinates
//! within ±(2³⁰ − 1) quanta every other product fits an `i128`: a cut's parameter is a numerator over a denominator
//! below 2⁶³, a point inside a piece is integers over a denominator below 2⁶⁴, a side test's products are below 2¹²⁶
//! and a piece's share of the sum is below 2¹²⁴ over its denominator.
//!
//! **Bounded.** One allowance ([`MAX_CORE_WORK`]) serves every wall a command reads, and a cancel stops it. A wall
//! whose bounds do not overlap the quarter's is passed over before anything is built from it; the check that a wall
//! does not cross itself is charged its pairs of edges, and the area its pairs of edges, its side tests and its sum.

use std::cmp::Ordering;
use std::collections::BTreeMap;

use fantasymapcraft_base::{Limits, Message};
use fantasymapcraft_derive::CancelToken;
use fantasymapcraft_engine::ToolError;
use fantasymapcraft_geom::{GridPoint, GridRect, MultiPolygon, Ring};

use crate::line::lit;

/// The work one command may spend finding whether a quarter is in the core: pairs of edges, side tests and the
/// sum's steps. A wall of the most steps beside an ordinary quarter takes about half of it.
pub(super) const MAX_CORE_WORK: u64 = 1 << 27;

/// One command's allowance for the core test.
pub(super) struct Allowance<'a> {
    left: u64,
    max: u64,
    cancel: &'a CancelToken,
}

impl<'a> Allowance<'a> {
    pub(super) fn new(max: u64, cancel: &'a CancelToken) -> Self {
        Self { left: max, max, cancel }
    }

    fn charge(&mut self, units: usize) -> Result<(), ToolError> {
        if self.cancel.is_cancelled() {
            return Err(ToolError::Cancelled);
        }
        let units = u64::try_from(units).unwrap_or(u64::MAX);
        match self.left.checked_sub(units) {
            Some(left) => {
                self.left = left;
                Ok(())
            }
            None => {
                self.left = 0;
                Err(ToolError::Failed(
                    Message::new("Finding whether this quarter is inside a town wall takes more than {max} units of work. Choose terraced or not for it.")
                        .with("max", lit(self.max.to_string())),
                ))
            }
        }
    }
}

type Edge = (GridPoint, GridPoint);

/// Whether `area` is at least half inside one of `walls` (each a closed wall's steps) that goes round one place
/// without crossing itself.
pub(super) fn in_core<'w>(
    area: &MultiPolygon,
    walls: impl IntoIterator<Item = &'w [GridPoint]>,
    limits: &Limits,
    work: &mut Allowance<'_>,
) -> Result<bool, ToolError> {
    let whole = area.twice_area();
    let Some(bounds) = area.bounds() else { return Ok(false) };
    if whole <= 0 {
        return Ok(false);
    }
    let quarter: Vec<Edge> = area.polygons().iter().flat_map(|p| std::iter::once(p.outer()).chain(p.holes())).flat_map(|r| edges(r.points())).collect();
    for steps in walls {
        work.charge(1)?;
        let Some(around) = GridRect::bounding(steps.iter().copied()) else { continue };
        if !overlap(around, bounds) {
            continue;
        }
        let Ok(ring) = Ring::new(steps.iter().copied(), limits) else { continue };
        let wall = edges(ring.points());
        if !simple(&wall, work)? {
            continue;
        }
        if half_inside(&quarter, bounds, &wall, ring.bounds(), whole, work)? {
            return Ok(true);
        }
    }
    Ok(false)
}

fn edges(ring: &[GridPoint]) -> Vec<Edge> {
    ring.iter().zip(ring.iter().cycle().skip(1)).map(|(&a, &b)| (a, b)).collect()
}

/// Whether two rectangles share some area.
fn overlap(a: GridRect, b: GridRect) -> bool {
    a.min().x < b.max().x && b.min().x < a.max().x && a.min().y < b.max().y && b.min().y < a.max().y
}

/// Whether an edge's bounds meet `r`, touching included.
fn near((a, b): Edge, r: GridRect) -> bool {
    a.x.min(b.x) <= r.max().x && a.x.max(b.x) >= r.min().x && a.y.min(b.y) <= r.max().y && a.y.max(b.y) >= r.min().y
}

fn sub(a: GridPoint, b: GridPoint) -> (i128, i128) {
    (i128::from(b.x) - i128::from(a.x), i128::from(b.y) - i128::from(a.y))
}

fn cross(u: (i128, i128), v: (i128, i128)) -> i128 {
    u.0 * v.1 - u.1 * v.0
}

/// Whether a ring's edges meet only where neighbours share an end. A cleaned ring has no straight runs, so two
/// neighbours meet nowhere else; every other pair must not meet at all.
fn simple(wall: &[Edge], work: &mut Allowance<'_>) -> Result<bool, ToolError> {
    let n = wall.len();
    work.charge(n.saturating_mul(n) / 2)?;
    for (i, &e) in wall.iter().enumerate() {
        for (j, &f) in wall.iter().enumerate().skip(i + 2) {
            if i == 0 && j + 1 == n {
                continue;
            }
            if touch(e, f) {
                return Ok(false);
            }
        }
    }
    Ok(true)
}

/// Whether two segments have a point in common.
fn touch((a, b): Edge, (c, d): Edge) -> bool {
    let side = |p: GridPoint, q: GridPoint, r: GridPoint| cross(sub(p, q), sub(p, r)).cmp(&0);
    let within = |p: GridPoint, q: GridPoint, r: GridPoint| (p.x.min(q.x)..=p.x.max(q.x)).contains(&r.x) && (p.y.min(q.y)..=p.y.max(q.y)).contains(&r.y);
    let (o1, o2, o3, o4) = (side(a, b, c), side(a, b, d), side(c, d, a), side(c, d, b));
    let apart = |s: Ordering, t: Ordering| s != Ordering::Equal && t != Ordering::Equal && s != t;
    (apart(o1, o2) && apart(o3, o4))
        || (o1.is_eq() && within(a, b, c))
        || (o2.is_eq() && within(a, b, d))
        || (o3.is_eq() && within(c, d, a))
        || (o4.is_eq() && within(c, d, b))
}

/// A fraction `n / d`, `d > 0`: a place along an edge, 0 at its start and 1 at its end.
#[derive(Clone, Copy, Debug)]
struct Frac(i128, i128);

impl Frac {
    fn new(n: i128, d: i128) -> Frac {
        if d < 0 { Frac(-n, -d) } else { Frac(n, d) }
    }

    fn cmp(self, o: Frac) -> Ordering {
        (self.0 * o.1).cmp(&(o.0 * self.1))
    }
}

/// Where along `a`–`b` the segment `c`–`d` meets it, strictly between its ends.
fn meets(a: GridPoint, b: GridPoint, c: GridPoint, d: GridPoint, out: &mut Vec<Frac>) {
    let (e, f) = (sub(a, b), sub(c, d));
    let den = cross(e, f);
    let inside = |t: Frac| t.0 > 0 && t.0 < t.1;
    let ac = sub(a, c);
    if den == 0 {
        // Parallel: only a segment on the same line meets it, at its ends.
        if cross(e, ac) != 0 {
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
    let (t, u) = (Frac::new(cross(ac, f), den), Frac::new(cross(ac, e), den));
    if inside(t) && u.0 >= 0 && u.0 <= u.1 {
        out.push(t);
    }
}

/// A point `(x / w, y / w)`, `w > 0`.
type At = (i128, i128, i128);

/// Twice the signed area of `p`, `q` and the point, times its `w`.
fn turn(p: GridPoint, q: GridPoint, (x, y, w): At) -> i128 {
    let (x0, y0) = (i128::from(p.x), i128::from(p.y));
    (i128::from(q.x) - x0) * (y - y0 * w) - (x - x0 * w) * (i128::from(q.y) - y0)
}

/// Whether the point lies on the segment `p`–`q`.
fn on(p: GridPoint, q: GridPoint, at: At) -> bool {
    let (x, y, w) = at;
    let span = |a: i64, b: i64, v: i128| i128::from(a.min(b)) * w <= v && v <= i128::from(a.max(b)) * w;
    turn(p, q, at) == 0 && span(p.x, q.x, x) && span(p.y, q.y, y)
}

/// Whether the point moved a vanishing step along `(nx, ny)` lies inside `edges` (even-odd; a ray to `+x`). The
/// step takes it off any edge through the point but one along the step.
fn inside(edges: &[Edge], at: At, (nx, ny): (i128, i128)) -> bool {
    let (_, y, w) = at;
    let mut inside = false;
    for &(p, q) in edges {
        // Whether an end lies below the point (`y` grows down the map): by the coordinates, then by the step.
        let above = |v: i64| match (i128::from(v) * w).cmp(&y) {
            Ordering::Greater => true,
            Ordering::Less => false,
            Ordering::Equal => ny < 0,
        };
        if above(p.y) != above(q.y) {
            let s = turn(p, q, at);
            let s = if s != 0 { s } else { cross(sub(p, q), (nx, ny)) };
            if s != 0 && (s > 0) == (q.y > p.y) {
                inside = !inside;
            }
        }
    }
    inside
}

/// Whether at least half of the quarter (its edges, bounds and twice its area) lies inside the simple wall.
fn half_inside(quarter: &[Edge], qb: GridRect, wall: &[Edge], wb: GridRect, whole: i128, work: &mut Allowance<'_>) -> Result<bool, ToolError> {
    // Only an edge near the other shape can bound what lies inside both. `true` marks the quarter's.
    let cut: Vec<(Edge, bool)> =
        quarter.iter().filter(|&&e| near(e, wb)).map(|&e| (e, true)).chain(wall.iter().filter(|&&e| near(e, qb)).map(|&e| (e, false))).collect();
    work.charge(cut.len().saturating_mul(cut.len()))?;
    let tests = quarter.len().saturating_add(wall.len()).saturating_mul(2);
    let mut sum = Sum::default();
    let mut ts = Vec::new();
    for (k, &((a, b), of_quarter)) in cut.iter().enumerate() {
        ts.clear();
        ts.extend([Frac(0, 1), Frac(1, 1)]);
        for (j, &((c, d), _)) in cut.iter().enumerate() {
            if j != k {
                meets(a, b, c, d, &mut ts);
            }
        }
        ts.sort_by(|p, q| p.cmp(*q));
        ts.dedup_by(|p, q| p.cmp(*q).is_eq());
        work.charge(ts.len().saturating_mul(tests))?;
        let e = sub(a, b);
        let whole_edge = cross((i128::from(a.x), i128::from(a.y)), (i128::from(b.x), i128::from(b.y)));
        let left = (-e.1, e.0);
        for pair in ts.windows(2) {
            let [t1, t2] = pair else { continue };
            // A point inside the piece: the mediant of its ends, over a denominator below 2^64.
            let (n, w) = (t1.0 + t2.0, t1.1 + t2.1);
            let at = (i128::from(a.x) * w + n * e.0, i128::from(a.y) * w + n * e.1, w);
            // A piece of the wall along the quarter's edge is counted once, from the quarter's.
            if !of_quarter && quarter.iter().any(|&(p, q)| on(p, q, at)) {
                continue;
            }
            let both = |n: (i128, i128)| inside(quarter, at, n) && inside(wall, at, n);
            let weight = i128::from(both(left)) - i128::from(both((-left.0, -left.1)));
            if weight != 0 {
                sum.add(weight * whole_edge, *t2)?;
                sum.add(-weight * whole_edge, *t1)?;
            }
        }
    }
    sum.at_least_half(whole, work)
}

/// Twice the area inside both, signed: whole-number shares and fractions, kept by denominator.
#[derive(Default)]
struct Sum {
    whole: i128,
    parts: BTreeMap<i128, i128>,
    spilt: Vec<(i128, i128)>,
}

impl Sum {
    /// Adds `k · t`.
    fn add(&mut self, k: i128, t: Frac) -> Result<(), ToolError> {
        if t.0 == 0 {
            return Ok(());
        }
        if t.0 == t.1 {
            self.whole = self.whole.checked_add(k).ok_or_else(too_large)?;
            return Ok(());
        }
        let (n, d) = (k * t.0, t.1);
        let g = gcd(n.unsigned_abs(), d.unsigned_abs());
        let g = i128::try_from(g).map_err(|_| too_large())?.max(1);
        let (n, d) = (n / g, d / g);
        let part = self.parts.entry(d).or_insert(0);
        match part.checked_add(n) {
            Some(v) => *part = v,
            None => {
                self.spilt.push((*part, d));
                *part = n;
            }
        }
        Ok(())
    }

    /// Whether the area this sums is at least half of the quarter's, `whole` being twice that.
    fn at_least_half(self, whole: i128, work: &mut Allowance<'_>) -> Result<bool, ToolError> {
        let parts: Vec<(i128, i128)> = self.parts.into_iter().map(|(d, n)| (n, d)).chain(self.spilt).filter(|&(n, _)| n != 0).collect();
        work.charge(parts.len().saturating_mul(parts.len()).saturating_add(1))?;
        let (mut num, mut den) = (Big::from(self.whole), Big::from(1));
        for (n, d) in parts {
            let d = Big::from(d);
            num = num.mul(&d).add(&Big::from(n).mul(&den));
            den = den.mul(&d);
        }
        // Twice the area is |num| / den: at least half of the quarter when 2·|num| ≥ whole · den.
        let twice = Big { neg: false, mag: num.mag }.mul(&Big::from(2));
        Ok(cmp_mag(&twice.mag, &den.mul(&Big::from(whole)).mag) != Ordering::Less)
    }
}

fn gcd(mut a: u128, mut b: u128) -> u128 {
    while b != 0 {
        (a, b) = (b, a % b);
    }
    a
}

fn too_large() -> ToolError {
    ToolError::Failed(Message::new("A town wall is too large to measure against this quarter. Choose terraced or not for it."))
}

/// An integer of any size: a sign and the magnitude's 32-bit digits, least first, with no zero digit last.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Big {
    neg: bool,
    mag: Vec<u32>,
}

impl From<i128> for Big {
    fn from(v: i128) -> Big {
        let mut m = v.unsigned_abs();
        let mut mag = Vec::new();
        while m != 0 {
            mag.push(u32::try_from(m & u128::from(u32::MAX)).unwrap_or(0));
            m >>= 32;
        }
        Big { neg: v < 0 && !mag.is_empty(), mag }
    }
}

impl Big {
    fn mul(&self, o: &Big) -> Big {
        let mut out = vec![0u32; self.mag.len() + o.mag.len()];
        for (i, &a) in self.mag.iter().enumerate() {
            let mut carry = 0u64;
            for (j, &b) in o.mag.iter().enumerate() {
                let Some(slot) = out.get_mut(i + j) else { continue };
                let v = u64::from(a) * u64::from(b) + u64::from(*slot) + carry;
                *slot = low(v);
                carry = v >> 32;
            }
            let mut k = i + o.mag.len();
            while carry != 0 {
                let Some(slot) = out.get_mut(k) else { break };
                let v = u64::from(*slot) + carry;
                *slot = low(v);
                carry = v >> 32;
                k += 1;
            }
        }
        trim(&mut out);
        let neg = self.neg != o.neg && !out.is_empty();
        Big { neg, mag: out }
    }

    fn add(&self, o: &Big) -> Big {
        if self.neg == o.neg {
            return Big { neg: self.neg, mag: add_mag(&self.mag, &o.mag) };
        }
        match cmp_mag(&self.mag, &o.mag) {
            Ordering::Equal => Big { neg: false, mag: Vec::new() },
            Ordering::Greater => Big { neg: self.neg, mag: sub_mag(&self.mag, &o.mag) },
            Ordering::Less => Big { neg: o.neg, mag: sub_mag(&o.mag, &self.mag) },
        }
    }
}

fn low(v: u64) -> u32 {
    u32::try_from(v & u64::from(u32::MAX)).unwrap_or(0)
}

fn trim(mag: &mut Vec<u32>) {
    while mag.last() == Some(&0) {
        mag.pop();
    }
}

fn cmp_mag(a: &[u32], b: &[u32]) -> Ordering {
    a.len().cmp(&b.len()).then_with(|| a.iter().rev().cmp(b.iter().rev()))
}

fn add_mag(a: &[u32], b: &[u32]) -> Vec<u32> {
    let mut out = Vec::with_capacity(a.len().max(b.len()) + 1);
    let mut carry = 0u64;
    for i in 0..a.len().max(b.len()) {
        let v = u64::from(a.get(i).copied().unwrap_or(0)) + u64::from(b.get(i).copied().unwrap_or(0)) + carry;
        out.push(low(v));
        carry = v >> 32;
    }
    if carry != 0 {
        out.push(low(carry));
    }
    trim(&mut out);
    out
}

/// `a − b`, for `a ≥ b`.
fn sub_mag(a: &[u32], b: &[u32]) -> Vec<u32> {
    let mut out = Vec::with_capacity(a.len());
    let mut borrow = 0i64;
    for (i, &x) in a.iter().enumerate() {
        let mut v = i64::from(x) - i64::from(b.get(i).copied().unwrap_or(0)) - borrow;
        borrow = 0;
        if v < 0 {
            v += 1 << 32;
            borrow = 1;
        }
        out.push(u32::try_from(v).unwrap_or(0));
    }
    trim(&mut out);
    out
}

#[cfg(test)]
mod tests {
    use fantasymapcraft_geom::{BoolOp, BooleanBudget, Polygon, boolean};

    use super::*;

    fn p(x: i64, y: i64) -> GridPoint {
        GridPoint::new(x, y)
    }

    fn ring(points: &[(i64, i64)]) -> Ring {
        Ring::new(points.iter().map(|&(x, y)| p(x, y)), &Limits::widest()).unwrap()
    }

    fn steps(points: &[(i64, i64)]) -> Vec<GridPoint> {
        points.iter().map(|&(x, y)| p(x, y)).collect()
    }

    fn core(area: &MultiPolygon, walls: &[Vec<GridPoint>], max: u64, cancel: &CancelToken) -> Result<bool, ToolError> {
        in_core(area, walls.iter().map(Vec::as_slice), &Limits::widest(), &mut Allowance::new(max, cancel))
    }

    /// What the grid boolean answers: the intersection, its crossings snapped to the grid, against half.
    fn snapped(area: &MultiPolygon, wall: &[GridPoint]) -> bool {
        let limits = Limits::widest();
        let inside = MultiPolygon::from_loops(&[Ring::new(wall.iter().copied(), &limits).unwrap()], &limits, &BooleanBudget::default()).unwrap();
        let both = boolean(area, &inside, BoolOp::Intersection, &limits, &BooleanBudget::default()).unwrap();
        both.twice_area() * 2 >= area.twice_area()
    }

    /// A square quarter with a square hole, both about the origin, so a line through the origin halves it exactly; the
    /// wall is the side of a line through `(-3, -7)·400` and `(3, 7)·140000 + (dx, 0)`, crossing the quarter and its
    /// hole between grid points. `dx` of ±1 moves the line by under a hundredth of a quantum at the quarter, a few
    /// quanta² of its four million.
    fn split(dx: i64) -> Vec<GridPoint> {
        let (from, to) = ((-1200, -2800), (420_000 + dx, 980_000));
        steps(&[from, to, (to.0 + 2800, to.1 - 1200), (from.0 + 2800, from.1 - 1200)])
    }

    #[test]
    fn half_inside_is_exact_where_a_slanted_wall_cuts_between_grid_points_holes_included() {
        let area = MultiPolygon::new([Polygon::new(
            ring(&[(-1000, -1000), (1000, -1000), (1000, 1000), (-1000, 1000)]),
            [ring(&[(-300, -300), (300, -300), (300, 300), (-300, 300)])],
        )]);
        let cancel = CancelToken::new();
        let at = |dx| core(&area, &[split(dx)], MAX_CORE_WORK, &cancel).unwrap();
        assert!(at(0), "exactly half is the core");
        // Moving the far end towards +x moves the line into the wall's side: less than half is inside.
        assert!(!at(1), "a hair under half is not");
        assert!(at(-1), "a hair over half is");
        // The grid boolean gets at least one of the three wrong.
        assert!([0, 1, -1].iter().any(|&dx| snapped(&area, &split(dx)) != at(dx)), "the case does not tell exact from snapped");
        // A wall along three of a quarter's sides counts each side once.
        let square = MultiPolygon::new([Polygon::new(ring(&[(0, 0), (100, 0), (100, 100), (0, 100)]), [])]);
        let flush = |h| steps(&[(0, 0), (100, 0), (100, h), (0, h)]);
        assert!(!core(&square, &[flush(45)], MAX_CORE_WORK, &cancel).unwrap());
        assert!(core(&square, &[flush(50)], MAX_CORE_WORK, &cancel).unwrap());
    }

    /// A bow tie with lobes of different sizes goes round no one place: a quarter in its large lobe is not in the core,
    /// though the lobe alone would make it so.
    #[test]
    fn a_wall_that_crosses_itself_makes_no_core_however_lopsided() {
        let area = MultiPolygon::new([Polygon::new(ring(&[(700, 250), (900, 250), (900, 350), (700, 350)]), [])]);
        let cancel = CancelToken::new();
        let tie = steps(&[(0, 0), (1000, 600), (1000, 0), (0, 200)]);
        assert!(snapped(&area, &tie), "the grid boolean counts the large lobe");
        assert!(!core(&area, &[tie], MAX_CORE_WORK, &cancel).unwrap());
        let lobe = steps(&[(250, 150), (1000, 600), (1000, 0)]);
        assert!(core(&area, &[lobe], MAX_CORE_WORK, &cancel).unwrap());
    }

    /// One allowance serves every wall: walls far from the quarter cost one unit each and are never built, a wall over
    /// it costs its work, and a command past the allowance, or cancelled, is refused.
    #[test]
    fn the_allowance_covers_every_wall_of_a_command_and_a_cancel_stops_it() {
        let area = MultiPolygon::new([Polygon::new(ring(&[(0, 0), (100, 0), (100, 100), (0, 100)]), [])]);
        let cancel = CancelToken::new();
        // A convex wall of 4000 steps, far off.
        let far: Vec<GridPoint> = (0..4000).map(|i| p(20_000 + i, 20_000 + i * i)).collect();
        assert!(!core(&area, &vec![far; 8], 8, &cancel).unwrap(), "far walls are passed over by their bounds");
        let over = steps(&[(-50, -50), (150, -50), (150, 150), (-50, 150)]);
        assert!(core(&area, std::slice::from_ref(&over), MAX_CORE_WORK, &cancel).unwrap());
        // A wall over less than half of the quarter: two of them need twice one's work, from one allowance.
        let beside = steps(&[(60, -50), (150, -50), (150, 150), (60, 150)]);
        let mut spent = Allowance::new(MAX_CORE_WORK, &cancel);
        assert!(!in_core(&area, [beside.as_slice()], &Limits::widest(), &mut spent).unwrap());
        let one = MAX_CORE_WORK - spent.left;
        assert!(!core(&area, &[beside.clone(), beside.clone()], 2 * one, &cancel).unwrap());
        assert!(matches!(core(&area, &[beside.clone(), beside], one + one / 2, &cancel), Err(ToolError::Failed(_))));
        cancel.cancel();
        assert!(matches!(core(&area, &[over], MAX_CORE_WORK, &cancel), Err(ToolError::Cancelled)));
    }
}
