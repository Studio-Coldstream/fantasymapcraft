//! Where a point meets a route (R5 LI5a, road networks): the nearest point of a route's steps to a
//! point, and where two segments cross, on the grid.
//!
//! **Exact.** Everything here is integer arithmetic on grid points (quanta, within ±2³⁰ by
//! [`Limits`](fantasymapcraft_base::Limits)): squared distances are `u128`, a projection or a
//! crossing is an exact fraction rounded half to even, as `base::canon::to_grid` rounds. So the
//! same input gives the same point and the same order on every target, with no tolerance.

use fantasymapcraft_geom::GridPoint;

/// Where on a route's steps a point is nearest.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Place {
    /// Step `i` itself.
    Step(usize),
    /// A point inside the segment from step `i` to step `i + 1` that is no step.
    Segment(usize),
}

/// The point of a route nearest another, and how far it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Nearest {
    pub place: Place,
    /// On the grid; a step's own point for [`Place::Step`].
    pub at: GridPoint,
    /// The squared distance, in quanta², from the point asked about.
    pub d2: u128,
}

/// The squared distance between two grid points, in quanta².
pub fn d2(a: GridPoint, b: GridPoint) -> u128 {
    let dx = i128::from(a.x) - i128::from(b.x);
    let dy = i128::from(a.y) - i128::from(b.y);
    dx.unsigned_abs() * dx.unsigned_abs() + dy.unsigned_abs() * dy.unsigned_abs()
}

/// `n / d` for `d > 0`, rounded to the nearest whole number, ties to even.
fn div_round(n: i128, d: i128) -> i128 {
    let (q, r) = (n.div_euclid(d), n.rem_euclid(d));
    // 0 <= r < d; compare 2r with d without overflow (d is at most about 2^64 here).
    match (2 * r).cmp(&d) {
        std::cmp::Ordering::Less => q,
        std::cmp::Ordering::Greater => q + 1,
        std::cmp::Ordering::Equal => q + (q & 1),
    }
}

/// `a + v·n/d` on the grid, for `d > 0` (`n/d` in `[0, 1]`, so the result lies between the
/// points and fits an `i64`). The absolute coordinate `(a·d + v·n)/d` is rounded once, half to
/// even, so the point does not depend on which end it is measured from (#186).
fn along(a: GridPoint, v: (i128, i128), n: i128, d: i128) -> GridPoint {
    let at = |a: i64, v: i128| i64::try_from(div_round(i128::from(a) * d + v * n, d)).unwrap_or(a);
    GridPoint::new(at(a.x, v.0), at(a.y, v.1))
}

/// The point of the segment `a`–`b` nearest `p`: the projection of `p` onto the segment's line,
/// clamped to the segment, rounded to the grid.
pub fn project(a: GridPoint, b: GridPoint, p: GridPoint) -> GridPoint {
    let ab = (i128::from(b.x) - i128::from(a.x), i128::from(b.y) - i128::from(a.y));
    let ap = (i128::from(p.x) - i128::from(a.x), i128::from(p.y) - i128::from(a.y));
    let den = ab.0 * ab.0 + ab.1 * ab.1;
    let num = ap.0 * ab.0 + ap.1 * ab.1;
    if den == 0 || num <= 0 {
        a
    } else if num >= den {
        b
    } else {
        along(a, ab, num, den)
    }
}

/// The point of the polyline `steps` nearest `p`; `None` for no steps. Ties go to a step before a
/// point inside a segment, then to the lower index. A projection that rounds onto a step is that
/// step.
pub fn nearest(steps: &[GridPoint], p: GridPoint) -> Option<Nearest> {
    let mut best: Option<Nearest> = None;
    let mut offer = |n: Nearest| {
        if best.is_none_or(|b| (n.d2, n.place) < (b.d2, b.place)) {
            best = Some(n);
        }
    };
    for (i, &s) in steps.iter().enumerate() {
        offer(Nearest { place: Place::Step(i), at: s, d2: d2(s, p) });
    }
    for (i, w) in steps.windows(2).enumerate() {
        let at = project(w[0], w[1], p);
        if at != w[0] && at != w[1] {
            offer(Nearest { place: Place::Segment(i), at, d2: d2(at, p) });
        }
    }
    best
}

/// Where the segments `a0`–`a1` and `b0`–`b1` cross, on the grid: `None` when they do not meet,
/// or are parallel (overlapping ones included: they share no single point).
pub fn crossing(a0: GridPoint, a1: GridPoint, b0: GridPoint, b1: GridPoint) -> Option<GridPoint> {
    let v = |p: GridPoint, q: GridPoint| (i128::from(q.x) - i128::from(p.x), i128::from(q.y) - i128::from(p.y));
    let cross = |u: (i128, i128), w: (i128, i128)| u.0 * w.1 - u.1 * w.0;
    let (r, s, ab) = (v(a0, a1), v(b0, b1), v(a0, b0));
    let den = cross(r, s);
    if den == 0 {
        return None;
    }
    let (t, u) = (cross(ab, s), cross(ab, r));
    // t/den and u/den in [0, 1], with den's sign.
    let (t, u, den) = if den < 0 { (-t, -u, -den) } else { (t, u, den) };
    if !(0..=den).contains(&t) || !(0..=den).contains(&u) {
        return None;
    }
    Some(along(a0, r, t, den))
}
