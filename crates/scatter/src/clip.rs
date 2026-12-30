//! A shape read for a window only (R5 AD1c): its loops kept where they come near the window and
//! replaced elsewhere by a path around it that winds the same way, so that every point of the
//! window is inside exactly as it is inside the whole shape, and every edge within a quantum of the
//! window is the shape's own. What lies far from the window is never read, but for the edges a
//! ray from one corner of the window crosses.
//!
//! **Why it is exact.** Let `Q` be the window and `O` the window grown by one quantum. A ring is a
//! cycle of edges; read for `Q`, it is cut into *kept* stretches (vertices kept as they are) and
//! *away* stretches, runs of vertices whose edges between them do not meet `O`. An away stretch
//! from `u` to `v` is replaced by a path `S` from `u` to `v` that runs from `u` to the nearest
//! point of `O`'s boundary, along that boundary, and out to `v`, going round `O` as many times as
//! it takes to cross the ray from `Q`'s corner `o` (to `+x`) as often, by sign, as the stretch
//! did. The stretch `E` and its replacement `S` both avoid the inside of `O`, so the closed path `E`
//! then `S` backwards winds around every point of `Q` the same number of times as around `o`, which
//! is its crossings of the ray: `E`'s crossings less `S`'s, zero by construction. So the winding
//! number of every point of `Q`, and so whether it is inside, is unchanged; and every edge that
//! meets `O` is in a kept stretch, or joins two stretches, and is kept as it is. A ring none of
//! whose edges meets `O` winds around all of `Q` alike: it is replaced by `O`'s boundary taken that
//! many times, or by nothing. The crossing rule is the one [`crate::shape`]'s inside test reads,
//! so the windings it counts are the windings scatter tests.

use fantasymapcraft_geom::{GridPoint, GridRect};

/// One stretch of a ring, in the ring's order, as [`Clip::ring`] reads it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Stretch {
    /// Vertices kept as they are.
    Kept(Vec<GridPoint>),
    /// A run of vertices from `first` to `last` none of whose edges between them meets the grown
    /// window ([`Clip::keeps`], [`Clip::keeps_edge`]), with the crossings of those edges
    /// ([`Clip::crossing`]).
    Away { first: GridPoint, last: GridPoint, crossings: i64 },
}

/// A window to read shapes for (see the [module](self) docs).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Clip {
    window: GridRect,
    outer: GridRect,
    at: GridPoint,
}

/// `(b − a) × (p − a)`, exact.
fn cross(a: GridPoint, b: GridPoint, p: GridPoint) -> i128 {
    let (bx, by) = (i128::from(b.x) - i128::from(a.x), i128::from(b.y) - i128::from(a.y));
    let (px, py) = (i128::from(p.x) - i128::from(a.x), i128::from(p.y) - i128::from(a.y));
    bx * py - by * px
}

/// What edge `a → b` adds to the winding number of `p`, as [`crate::shape`]'s inside test counts it.
pub(crate) fn crossing_at(a: GridPoint, b: GridPoint, p: GridPoint) -> i64 {
    if a.x.max(b.x) < p.x {
        return 0;
    }
    if a.y <= p.y {
        i64::from(b.y > p.y && cross(a, b, p) > 0)
    } else if b.y <= p.y && cross(a, b, p) < 0 {
        -1
    } else {
        0
    }
}

/// The winding number of `loops` at `p`, as [`crate::shape`]'s inside test counts it: `p` is
/// inside the shape they bound when it is not zero.
pub fn winding(loops: &[Vec<GridPoint>], p: GridPoint) -> i64 {
    loops
        .iter()
        .map(|l| (0..l.len()).map(|i| crossing_at(l.get(i).copied().unwrap_or(p), l.get((i + 1) % l.len()).copied().unwrap_or(p), p)).sum::<i64>())
        .sum()
}

impl Clip {
    /// Reading for `window` (both ends included).
    pub fn new(window: GridRect) -> Clip {
        let (lo, hi) = (window.min(), window.max());
        let outer =
            GridRect::new(GridPoint::new(lo.x.saturating_sub(1), lo.y.saturating_sub(1)), GridPoint::new(hi.x.saturating_add(1), hi.y.saturating_add(1)));
        Clip { window, outer, at: lo }
    }

    pub fn window(&self) -> GridRect {
        self.window
    }

    /// Whether vertices lying in `bounds` may have an edge that meets the grown window: if not,
    /// none of the edges between them does.
    pub fn keeps(&self, bounds: GridRect) -> bool {
        bounds.intersects(&self.outer)
    }

    /// Whether the edge `a → b` meets the grown window, exactly.
    pub fn keeps_edge(&self, a: GridPoint, b: GridPoint) -> bool {
        if !GridRect::new(a, b).intersects(&self.outer) {
            return false;
        }
        if self.outer.contains(a) || self.outer.contains(b) {
            return true;
        }
        let (lo, hi) = (self.outer.min(), self.outer.max());
        let corners = [lo, GridPoint::new(hi.x, lo.y), hi, GridPoint::new(lo.x, hi.y)];
        let sides: Vec<i128> = corners.iter().map(|&c| cross(a, b, c).signum()).collect();
        !(sides.iter().all(|&s| s > 0) || sides.iter().all(|&s| s < 0))
    }

    /// Whether edges between vertices lying in `bounds` may cross the ray the windings are
    /// counted on (from the window's first corner toward `+x`).
    pub fn ray_meets(&self, bounds: GridRect) -> bool {
        bounds.min().y <= self.at.y && self.at.y <= bounds.max().y && bounds.max().x >= self.at.x
    }

    /// What edge `a → b` adds to the winding around the window, when it does not meet it.
    pub fn crossing(&self, a: GridPoint, b: GridPoint) -> i64 {
        crossing_at(a, b, self.at)
    }

    /// Where a point on the grown window's boundary lies along it, from its first corner on, and
    /// the corners in that order.
    fn corners(&self) -> [GridPoint; 4] {
        let (lo, hi) = (self.outer.min(), self.outer.max());
        [lo, GridPoint::new(hi.x, lo.y), hi, GridPoint::new(lo.x, hi.y)]
    }

    fn along(&self, p: GridPoint) -> i128 {
        let (lo, hi) = (self.outer.min(), self.outer.max());
        let (w, h) = (i128::from(hi.x) - i128::from(lo.x), i128::from(hi.y) - i128::from(lo.y));
        let (x, y) = (i128::from(p.x) - i128::from(lo.x), i128::from(p.y) - i128::from(lo.y));
        if y == 0 {
            x
        } else if x == w {
            w + y
        } else if y == h {
            w + h + (w - x)
        } else {
            2 * w + h + (h - y)
        }
    }

    /// The nearest point of the grown window's boundary to `p`, which lies outside it.
    fn onto(&self, p: GridPoint) -> GridPoint {
        let (lo, hi) = (self.outer.min(), self.outer.max());
        GridPoint::new(p.x.clamp(lo.x, hi.x), p.y.clamp(lo.y, hi.y))
    }

    /// The crossings of the path through `points`, edge by edge.
    fn crossings(&self, points: &[GridPoint]) -> i64 {
        points.windows(2).map(|w| self.crossing(w[0], w[1])).sum()
    }

    /// The boundary once round from `p` (on it) back to `p`, forward or backward, `p` left out at
    /// both ends.
    fn round(&self, p: GridPoint, forward: bool) -> Vec<GridPoint> {
        let c = self.corners();
        let t = self.along(p);
        let mut order: Vec<GridPoint> = c.to_vec();
        order.sort_by_key(|&q| {
            let d = self.along(q) - t;
            let perimeter = self.along(c[3]) + i128::from(self.outer.max().y) - i128::from(self.outer.min().y);
            (d.rem_euclid(perimeter), q)
        });
        let mut out: Vec<GridPoint> = order.into_iter().filter(|&q| q != p).collect();
        out.push(p);
        if !forward {
            out.pop();
            out.reverse();
            out.push(p);
        }
        out
    }

    /// The path from `u` to `v` (both outside the grown window) that runs along its boundary and
    /// crosses the ray `crossings` times by sign: what replaces an away stretch, `u` and `v`
    /// included.
    fn around_between(&self, u: GridPoint, v: GridPoint, crossings: i64) -> Vec<GridPoint> {
        let (cu, cv) = (self.onto(u), self.onto(v));
        // Forward from `cu` to `cv`: the corners passed on the way.
        let mut path = vec![u, cu];
        let (tu, tv) = (self.along(cu), self.along(cv));
        let perimeter = {
            let (lo, hi) = (self.outer.min(), self.outer.max());
            2 * (i128::from(hi.x) - i128::from(lo.x)) + 2 * (i128::from(hi.y) - i128::from(lo.y))
        };
        let mut passed: Vec<(i128, GridPoint)> = self
            .corners()
            .into_iter()
            .map(|q| ((self.along(q) - tu).rem_euclid(perimeter), q))
            .filter(|&(d, _)| d > 0 && d < (tv - tu).rem_euclid(perimeter))
            .collect();
        passed.sort();
        path.extend(passed.into_iter().map(|(_, q)| q));
        path.push(cv);
        let once = {
            let mut l = vec![cv];
            l.extend(self.round(cv, true));
            self.crossings(&l)
        };
        let short = {
            let mut p = path.clone();
            p.push(v);
            self.crossings(&p)
        };
        // `once` is the winding of the boundary taken forward around the window: ±1.
        let loops = if once == 0 { 0 } else { (crossings - short) * once };
        for _ in 0..loops.unsigned_abs() {
            path.extend(self.round(cv, loops > 0));
        }
        path.push(v);
        path
    }

    /// The grown window's boundary taken round `winding` times (by sign, as the crossings count
    /// it): what replaces a ring that winds around the whole window. `None` for none.
    pub fn around(&self, winding: i64) -> Option<Vec<GridPoint>> {
        if winding == 0 {
            return None;
        }
        let start = self.corners()[0];
        let once = {
            let mut l = vec![start];
            l.extend(self.round(start, true));
            self.crossings(&l)
        };
        let forward = (winding > 0) == (once > 0);
        let mut out = vec![start];
        for _ in 0..winding.unsigned_abs() {
            out.extend(self.round(start, forward));
        }
        // The last return to the start closes the loop by itself.
        out.pop();
        Some(out)
    }

    /// A ring given as its stretches in order (the last one's end joining the first one's start)
    /// as one loop for the window: kept stretches as they are, away ones replaced, every edge
    /// between two stretches kept (see the [module](self) docs). `None` when it adds nothing to the
    /// window: it is one away stretch, its closing edge meets no window either, and it winds
    /// around the window no times.
    pub fn ring(&self, stretches: &[Stretch]) -> Option<Vec<GridPoint>> {
        // One away stretch for the whole ring, whose closing edge does not meet the window either:
        // no edge of the ring does, and it winds around the whole window alike.
        if let [Stretch::Away { first, last, crossings }] = stretches
            && !self.keeps_edge(*last, *first)
        {
            return self.around(crossings + self.crossing(*last, *first));
        }
        // Otherwise every edge between two stretches is kept as it is, and each away stretch is
        // replaced; no kept stretch is needed for that.
        let mut out = Vec::new();
        for s in stretches {
            match s {
                Stretch::Kept(p) => out.extend_from_slice(p),
                Stretch::Away { first, last, crossings } => out.extend(self.around_between(*first, *last, *crossings)),
            }
        }
        (!out.is_empty()).then_some(out)
    }

    /// A ring given as its vertices, read for the window: every vertex read once.
    pub fn points(&self, ring: &[GridPoint]) -> Option<Vec<GridPoint>> {
        let n = ring.len();
        if n == 0 {
            return None;
        }
        let at = |i: usize| ring.get(i % n).copied().unwrap_or_default();
        let kept_edge: Vec<bool> = (0..n).map(|i| self.keeps_edge(at(i), at(i + 1))).collect();
        let kept = |i: usize| kept_edge.get(i % n).copied().unwrap_or(false) || kept_edge.get((i + n - 1) % n).copied().unwrap_or(false);
        let Some(start) = (0..n).find(|&i| kept(i)) else {
            return self.around((0..n).map(|i| self.crossing(at(i), at(i + 1))).sum());
        };
        let mut stretches: Vec<Stretch> = Vec::new();
        let mut i = start;
        while i < start + n {
            if kept(i) {
                let mut run = Vec::new();
                while i < start + n && kept(i) {
                    run.push(at(i));
                    i += 1;
                }
                stretches.push(Stretch::Kept(run));
            } else {
                let first = at(i);
                let mut crossings = 0;
                while i + 1 < start + n && !kept(i + 1) {
                    crossings += self.crossing(at(i), at(i + 1));
                    i += 1;
                }
                stretches.push(Stretch::Away { first, last: at(i), crossings });
                i += 1;
            }
        }
        self.ring(&stretches)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(x: i64, y: i64) -> GridPoint {
        GridPoint::new(x, y)
    }

    fn winding(loops: &[Vec<GridPoint>], q: GridPoint) -> i64 {
        loops.iter().map(|l| (0..l.len()).map(|i| crossing_at(l[i], l[(i + 1) % l.len()], q)).sum::<i64>()).sum()
    }

    /// Rings wound around the window, crossing it and far from it keep the winding of every
    /// point of the window, over seeded polygons and windows.
    #[test]
    fn a_shape_read_for_a_window_winds_as_the_whole_shape_inside_it() {
        let mut state = 0x9e37_79b9_7f4a_7c15u64;
        let mut next = |m: i64| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            (state % (m as u64)) as i64
        };
        for _ in 0..300 {
            let n = 3 + next(40) as usize;
            let ring: Vec<GridPoint> = (0..n).map(|_| p(next(400) - 200, next(400) - 200)).collect();
            let (x, y) = (next(300) - 150, next(300) - 150);
            let window = GridRect::new(p(x, y), p(x + next(60), y + next(60)));
            let clip = Clip::new(window);
            let read: Vec<Vec<GridPoint>> = clip.points(&ring).into_iter().collect();
            for _ in 0..40 {
                let q = p(window.min().x + next(window.max().x - window.min().x + 1), window.min().y + next(window.max().y - window.min().y + 1));
                // Points on the ring itself are not asked.
                if (0..n).any(|i| {
                    let (a, b) = (ring[i], ring[(i + 1) % n]);
                    cross(a, b, q) == 0 && GridRect::new(a, b).contains(q)
                }) {
                    continue;
                }
                assert_eq!(winding(&read, q), winding(std::slice::from_ref(&ring), q), "ring {ring:?} window {window:?} at {q:?}");
            }
        }
    }

    /// A ring around the whole window, far from it, becomes the window's boundary taken as many
    /// times; one beside it, nothing.
    #[test]
    fn a_far_ring_around_the_window_winds_around_it_and_one_beside_it_is_dropped() {
        let window = GridRect::new(p(0, 0), p(10, 10));
        let clip = Clip::new(window);
        let around = [p(-100, -100), p(100, -100), p(100, 100), p(-100, 100)];
        let read = clip.points(&around).unwrap();
        assert_eq!(winding(std::slice::from_ref(&read), p(5, 5)), winding(&[around.to_vec()], p(5, 5)));
        assert!(read.iter().all(|q| q.x.abs() <= 11 && q.y.abs() <= 11 || q.x == 11 || q.y == 11), "{read:?}");
        assert!(clip.points(&[p(200, 200), p(300, 200), p(300, 300)]).is_none());
    }
}
