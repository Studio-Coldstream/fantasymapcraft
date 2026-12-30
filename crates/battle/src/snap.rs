//! Snap rounding (HP-10 rule 3.1, "no drift after repeated operations"), after Hobby's method as Guibas and
//! Marimont describe it: written from the published descriptions.
//!
//! Every wall keeps the line it was drawn along, its *support*: two grid points, inherited by every part it is
//! split into. Its exact course is the stretch of that line between the pixels of its two ends (a pixel is the
//! half-open square of one sub-cell round a grid point: `[x − ½, x + ½) × [y − ½, y + ½)`, the set
//! [`crate::grid::snap`] sends to that point). Before an operation inserts walls:
//!
//! 1. the *hot pixels* are the pixels of every wall end and of every point where two exact courses cross;
//! 2. each course is routed through the centre of every hot pixel it passes through, in order along it.
//!
//! Every corner a wall gets is thus the centre of a pixel its support passes through, so it lies within half a
//! sub-cell of the support on each axis (under √½ sub-cells from it), however many times the wall is crossed:
//! crossings are worked out on the supports, never on parts already bent. Splitting a wall at a corner already
//! on it, joining parts of one support and absorbing a stretch keep corners within that band too (it is convex),
//! so the bound holds for every wall until a corner of it is moved by hand, which gives it a new support.

use std::cmp::Ordering;
use std::collections::BTreeSet;

use fantasymapcraft_geom::GridPoint;

use crate::BattleError;
use crate::grid::snap;
use crate::plan::Work;

/// A rational number `n / d`, `d > 0`.
#[derive(Clone, Copy, Debug)]
struct Q {
    n: i128,
    d: i128,
}

impl Q {
    fn new(n: i128, d: i128) -> Q {
        if d < 0 { Q { n: -n, d: -d } } else { Q { n, d: d.max(1) } }
    }

    fn int(v: i64) -> Q {
        Q { n: i128::from(v), d: 1 }
    }

    fn cmp(self, o: Q) -> Ordering {
        (self.n * o.d).cmp(&(o.n * self.d))
    }
}

/// A support line through two different grid points, measured along its dominant axis: a point of the line is
/// named by its coordinate on that axis (`x` where the line is nearer horizontal, else `y`).
#[derive(Clone, Copy, Debug)]
pub(crate) struct Line {
    p: GridPoint,
    /// Its direction, on the dominant axis first.
    dom: i64,
    other: i64,
    /// Whether the dominant axis is `x`.
    by_x: bool,
}

impl Line {
    pub(crate) fn new(p: GridPoint, q: GridPoint) -> Line {
        let (dx, dy) = (q.x - p.x, q.y - p.y);
        let by_x = dx.abs() >= dy.abs();
        let (dom, other) = if by_x { (dx, dy) } else { (dy, dx) };
        Line { p, dom, other, by_x }
    }

    fn split(&self, v: GridPoint) -> (i64, i64) {
        if self.by_x { (v.x, v.y) } else { (v.y, v.x) }
    }

    /// The stretch of the line in pixel `v`, as `(low, high)` dominant coordinates with whether each end is
    /// included; `None` when the line misses it.
    fn in_pixel(&self, v: GridPoint) -> Option<((Q, bool), (Q, bool))> {
        if self.dom == 0 {
            return None;
        }
        let (pd, po) = self.split(self.p);
        let (vd, vo) = self.split(v);
        // The pixel along the dominant axis: [vd − ½, vd + ½).
        let mut lo = (Q::new(2 * i128::from(vd) - 1, 2), true);
        let mut hi = (Q::new(2 * i128::from(vd) + 1, 2), false);
        // Across it, the other coordinate o(t) = po + other·(t − pd)/dom must lie in [vo − ½, vo + ½).
        if self.other == 0 {
            if po != vo {
                return None;
            }
        } else {
            // t where o(t) = vo ∓ ½: pd + dom·(2(vo − po) ∓ 1) / (2·other).
            let at = |s: i128| {
                let num = i128::from(pd) * 2 * i128::from(self.other) + i128::from(self.dom) * (2 * (i128::from(vo) - i128::from(po)) + s);
                Q::new(num, 2 * i128::from(self.other))
            };
            let (t_lo, t_hi) = (at(-1), at(1));
            // o rises with t when other/dom > 0: o ≥ vo − ½ from t_lo on (included), o < vo + ½ before t_hi.
            let (low, high) = if (self.other > 0) == (self.dom > 0) { ((t_lo, true), (t_hi, false)) } else { ((t_hi, false), (t_lo, true)) };
            lo = tighter_low(lo, low);
            hi = tighter_high(hi, high);
        }
        let nonempty = match lo.0.cmp(hi.0) {
            Ordering::Less => true,
            Ordering::Equal => lo.1 && hi.1,
            Ordering::Greater => false,
        };
        nonempty.then_some((lo, hi))
    }

    /// Where `v`'s pixel starts along the line, or, for a corner off the line's band, `v`'s own dominant
    /// coordinate.
    fn start(&self, v: GridPoint) -> Start {
        self.in_pixel(v).map_or(Start(Q::int(self.split(v).0), false), |(lo, _)| Start(lo.0, !lo.1))
    }
}

/// Where a pixel's stretch of a line starts: its value, and whether the start itself is left out. Pixels are
/// disjoint, so two that a line meets start at different places, though possibly at one value, one there and
/// the next just after it (a pixel the line meets only at a corner).
#[derive(Clone, Copy, Debug)]
struct Start(Q, bool);

impl Start {
    fn cmp(self, o: Start) -> Ordering {
        self.0.cmp(o.0).then(self.1.cmp(&o.1))
    }
}

fn tighter_low(a: (Q, bool), b: (Q, bool)) -> (Q, bool) {
    match a.0.cmp(b.0) {
        Ordering::Less => b,
        Ordering::Greater => a,
        Ordering::Equal => (a.0, a.1 && b.1),
    }
}

fn tighter_high(a: (Q, bool), b: (Q, bool)) -> (Q, bool) {
    match a.0.cmp(b.0) {
        Ordering::Less => a,
        Ordering::Greater => b,
        Ordering::Equal => (a.0, a.1 && b.1),
    }
}

/// One wall's course for rounding: its ends and its support.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Course {
    pub a: GridPoint,
    pub b: GridPoint,
    pub support: (GridPoint, GridPoint),
}

impl Course {
    fn line(&self) -> Line {
        Line::new(self.support.0, self.support.1)
    }

    /// Its span along its support: from where the first end's pixel starts to where the last end's ends, low
    /// first.
    fn span(&self, line: &Line) -> (Q, Q) {
        let ends = [self.a, self.b].map(|v| line.in_pixel(v).map_or((Q::int(line.split(v).0), Q::int(line.split(v).0)), |(lo, hi)| (lo.0, hi.0)));
        let (lo, hi) =
            (if ends[0].0.cmp(ends[1].0).is_lt() { ends[0].0 } else { ends[1].0 }, if ends[0].1.cmp(ends[1].1).is_gt() { ends[0].1 } else { ends[1].1 });
        (lo, hi)
    }

    fn bounds(&self) -> (GridPoint, GridPoint) {
        (GridPoint::new(self.a.x.min(self.b.x), self.a.y.min(self.b.y)), GridPoint::new(self.a.x.max(self.b.x), self.a.y.max(self.b.y)))
    }
}

/// The hot pixels of `courses`: every end, and every crossing of two supports within both courses' spans.
pub(crate) fn hot_pixels(courses: &[Course], work: &mut Work) -> Result<BTreeSet<GridPoint>, BattleError> {
    work.charge(4 * courses.len())?;
    let mut hot: BTreeSet<GridPoint> = courses.iter().flat_map(|c| [c.a, c.b]).collect();
    let lines: Vec<Line> = courses.iter().map(Course::line).collect();
    let spans: Vec<(Q, Q)> = courses.iter().zip(&lines).map(|(c, l)| c.span(l)).collect();
    let mut order: Vec<usize> = (0..courses.len()).collect();
    order.sort_by_key(|&i| courses.get(i).map_or(0, |c| c.bounds().0.x));
    for (k, &i) in order.iter().enumerate() {
        let (Some(ci), Some(li), Some(si)) = (courses.get(i), lines.get(i), spans.get(i)) else { continue };
        let (lo_i, hi_i) = ci.bounds();
        for &j in order.iter().skip(k + 1) {
            let (Some(cj), Some(lj), Some(sj)) = (courses.get(j), lines.get(j), spans.get(j)) else { continue };
            let (lo_j, hi_j) = cj.bounds();
            if lo_j.x > hi_i.x + 1 {
                break;
            }
            work.charge(1)?;
            if lo_j.y > hi_i.y + 1 || hi_j.y + 1 < lo_i.y {
                continue;
            }
            if let Some(x) = crossing(ci, cj) {
                let ti = Q::new(if li.by_x { x.0 } else { x.1 }, x.2);
                let tj = Q::new(if lj.by_x { x.0 } else { x.1 }, x.2);
                let within = |t: Q, s: &(Q, Q)| !t.cmp(s.0).is_lt() && !t.cmp(s.1).is_gt();
                if within(ti, si) && within(tj, sj) {
                    hot.insert(snap(x.0, x.1, x.2));
                }
            }
        }
    }
    Ok(hot)
}

/// Where two courses' supports cross, as `(x, y, d)` for the point `(x / d, y / d)`; `None` for parallel ones.
fn crossing(c1: &Course, c2: &Course) -> Option<(i128, i128, i128)> {
    let (p1, q1, p2, q2) = (c1.support.0, c1.support.1, c2.support.0, c2.support.1);
    let d1 = (i128::from(q1.x - p1.x), i128::from(q1.y - p1.y));
    let d2 = (i128::from(q2.x - p2.x), i128::from(q2.y - p2.y));
    let den = d1.0 * d2.1 - d1.1 * d2.0;
    if den == 0 {
        return None;
    }
    let w = (i128::from(p2.x - p1.x), i128::from(p2.y - p1.y));
    let s = w.0 * d2.1 - w.1 * d2.0;
    Some((i128::from(p1.x) * den + d1.0 * s, i128::from(p1.y) * den + d1.1 * s, den))
}

/// The corners a course is routed through between its ends: the hot pixels in `hot` it passes through, in order
/// from `a` to `b`.
pub(crate) fn route(course: &Course, hot: &BTreeSet<GridPoint>, work: &mut Work) -> Result<Vec<GridPoint>, BattleError> {
    let line = course.line();
    let (ta, tb) = (line.start(course.a), line.start(course.b));
    let rising = ta.cmp(tb).is_lt();
    let (lo, hi) = course.bounds();
    work.charge(1)?;
    // Each hot pixel in the course's columns is looked at once, charged before it is.
    let mut on: Vec<(Start, GridPoint)> = Vec::new();
    for &h in hot.range(GridPoint::new(lo.x, i64::MIN)..=GridPoint::new(hi.x, i64::MAX)) {
        work.charge(1)?;
        if !(lo.y..=hi.y).contains(&h.y) || h == course.a || h == course.b {
            continue;
        }
        let Some((low, _)) = line.in_pixel(h) else { continue };
        let start = Start(low.0, !low.1);
        let between = if rising { ta.cmp(start).is_lt() && start.cmp(tb).is_lt() } else { tb.cmp(start).is_lt() && start.cmp(ta).is_lt() };
        if between {
            on.push((start, h));
        }
    }
    on.sort_by(|p, q| if rising { p.0.cmp(q.0) } else { q.0.cmp(p.0) });
    Ok(on.into_iter().map(|(_, h)| h).collect())
}

/// Whether `v`'s pixel meets the support line through `p` and `q`: the bound every corner of a wall keeps.
/// Points farther out than [`crate::MAX_COORD`] are in no band (no wall has them), so its arithmetic cannot
/// overflow.
pub fn in_band(p: GridPoint, q: GridPoint, v: GridPoint) -> bool {
    [p, q, v].into_iter().all(|t| crate::grid::checked(t).is_ok()) && p != q && Line::new(p, q).in_pixel(v).is_some()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pixel_is_met_exactly_where_the_line_passes_through_it() {
        let p = |x, y| GridPoint::new(x, y);
        // y = x / 2: through (2, 1) and (0, 0), past (1, 0) (y = ½ at its top, open) and (1, 1) (y = ½ at its
        // bottom, closed).
        assert!(in_band(p(0, 0), p(4, 2), p(2, 1)));
        assert!(in_band(p(0, 0), p(4, 2), p(1, 1)));
        assert!(!in_band(p(0, 0), p(4, 2), p(3, 0)));
        assert!(!in_band(p(0, 0), p(4, 2), p(0, 1)));
        // Steep lines measure along y.
        assert!(in_band(p(0, 0), p(1, 7), p(0, 3)));
        assert!(!in_band(p(0, 0), p(1, 7), p(1, 1)));
    }

    #[test]
    fn points_past_the_plan_s_reach_are_in_no_band_and_never_overflow() {
        let p = |x, y| GridPoint::new(x, y);
        for (a, b, v) in [(p(i64::MIN, 0), p(0, 0), p(0, 0)), (p(0, 0), p(i64::MAX, i64::MIN), p(1, 1)), (p(0, 0), p(4, 2), p(i64::MAX, 0))] {
            assert!(!in_band(a, b, v));
        }
    }
}
