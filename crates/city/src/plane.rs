//! Points in quanta as `f64` pairs, a street's polyline by arc length, and the footprints of
//! houses: quadrilaterals with corners on the grid, compared in exact integers.

use fantasymapcraft_base::canon::{canon_sin_cos, to_grid};
use fantasymapcraft_base::{Limits, QUANTA_PER_MU};
use fantasymapcraft_doc::Xform;
use fantasymapcraft_doc::object::{ROTATION_STEPS, SCALE_ONE};
use fantasymapcraft_geom::{GeomError, GridPoint, GridRect, Ring};

pub(crate) type P = [f64; 2];

pub(crate) const Q: f64 = QUANTA_PER_MU as f64;

pub(crate) fn of(p: GridPoint) -> P {
    [p.x as f64, p.y as f64]
}

pub(crate) fn add(a: P, b: P, k: f64) -> P {
    [a[0] + b[0] * k, a[1] + b[1] * k]
}

pub(crate) fn sub(a: P, b: P) -> P {
    [a[0] - b[0], a[1] - b[1]]
}

pub(crate) fn dot(a: P, b: P) -> f64 {
    a[0] * b[0] + a[1] * b[1]
}

pub(crate) fn length(a: P) -> f64 {
    dot(a, a).sqrt()
}

pub(crate) fn unit(a: P) -> Option<P> {
    let l = dot(a, a).sqrt();
    (l > 0.0 && l.is_finite()).then(|| [a[0] / l, a[1] / l])
}

/// Whether `a` and `b` come within `by` of each other on both axes.
pub(crate) fn close(a: GridRect, b: GridRect, by: f64) -> bool {
    let apart = |lo: i64, hi: i64| (lo - hi) as f64 > by;
    !(apart(a.min().x, b.max().x) || apart(b.min().x, a.max().x) || apart(a.min().y, b.max().y) || apart(b.min().y, a.max().y))
}

/// The square of the distance from `p` to the segment `a`–`b`.
fn squared(p: P, a: P, b: P) -> f64 {
    let ab = sub(b, a);
    let l2 = dot(ab, ab);
    let t = if l2 > 0.0 { (dot(sub(p, a), ab) / l2).clamp(0.0, 1.0) } else { 0.0 };
    let d = sub(p, add(a, ab, t));
    dot(d, d)
}

/// The distance from `p` to the segment `a`–`b`.
pub(crate) fn to_segment(p: P, a: P, b: P) -> f64 {
    squared(p, a, b).sqrt()
}

/// The rotation (in [`ROTATION_STEPS`] of a turn, clockwise as the map is seen) whose direction is
/// nearest to the unit vector `u`: its quarter turn, then the step in it by halving.
pub(crate) fn rotation_of(u: P) -> u16 {
    const QUARTER: u32 = ROTATION_STEPS / 4;
    let (q, [x, y]) = if u[0] > 0.0 && u[1] >= 0.0 {
        (0, u)
    } else if u[0] <= 0.0 && u[1] > 0.0 {
        (1, [u[1], -u[0]])
    } else if u[0] < 0.0 {
        (2, [-u[0], -u[1]])
    } else {
        (3, [-u[1], u[0]])
    };
    // sin(step) · x − cos(step) · y: negative before the direction, positive after it.
    let past = |step: u32| {
        let (s, c) = canon_sin_cos(f64::from(step) / f64::from(ROTATION_STEPS));
        s * x - c * y
    };
    let (mut lo, mut hi) = (0, QUARTER);
    while hi - lo > 1 {
        let mid = (lo + hi) / 2;
        if past(mid) <= 0.0 { lo = mid } else { hi = mid }
    }
    let step = if past(lo).abs() <= past(hi).abs() { lo } else { hi };
    ((q * QUARTER + step) % ROTATION_STEPS) as u16
}

/// The unit vector along a house's front, for its rotation.
pub(crate) fn along(rotation: u16) -> P {
    let (s, c) = canon_sin_cos(f64::from(rotation) / f64::from(ROTATION_STEPS));
    [c, s]
}

/// From the street to the house, for the direction along its front.
pub(crate) fn outward(u: P) -> P {
    [u[1], -u[0]]
}

/// An open polyline by arc length.
pub(crate) struct Path {
    pts: Vec<P>,
    cum: Vec<f64>,
}

impl Path {
    /// `None` without two distinct points.
    pub(crate) fn new(points: &[GridPoint]) -> Option<Path> {
        let mut pts: Vec<P> = points.iter().copied().map(of).collect();
        pts.dedup();
        if pts.len() < 2 {
            return None;
        }
        let mut cum = Vec::with_capacity(pts.len());
        let mut s = 0.0;
        cum.push(s);
        for w in pts.windows(2) {
            let d = sub(w[1], w[0]);
            s += dot(d, d).sqrt();
            cum.push(s);
        }
        Some(Path { pts, cum })
    }

    pub(crate) fn len(&self) -> f64 {
        self.cum.last().copied().unwrap_or(0.0)
    }

    pub(crate) fn straight(&self) -> bool {
        self.pts.len() == 2
    }

    /// The segment holding arc length `s`.
    fn segment(&self, s: f64) -> usize {
        self.cum.partition_point(|&c| c <= s).saturating_sub(1).min(self.pts.len().saturating_sub(2))
    }

    /// The point at arc length `s`, clamped to the ends.
    pub(crate) fn at(&self, s: f64) -> P {
        let s = s.clamp(0.0, self.len());
        let i = self.segment(s);
        match (self.pts.get(i), self.pts.get(i + 1), self.cum.get(i), self.cum.get(i + 1)) {
            (Some(&a), Some(&b), Some(&c0), Some(&c1)) if c1 > c0 => add(a, sub(b, a), (s - c0) / (c1 - c0)),
            _ => self.pts.first().copied().unwrap_or_default(),
        }
    }

    /// The direction from arc length `s` to `t`, or the segment's where the two points meet.
    pub(crate) fn chord(&self, s: f64, t: f64) -> P {
        let i = self.segment(s);
        let seg = || self.pts.get(i).zip(self.pts.get(i + 1)).and_then(|(&a, &b)| unit(sub(b, a)));
        if self.straight() { seg() } else { unit(sub(self.at(t), self.at(s))).or_else(seg) }.unwrap_or([1.0, 0.0])
    }

    /// The vertices with arc lengths in `s..=t`.
    pub(crate) fn between(&self, s: f64, t: f64) -> &[P] {
        let (i, j) = (self.cum.partition_point(|&c| c < s), self.cum.partition_point(|&c| c <= t));
        self.pts.get(i..j.max(i)).unwrap_or_default()
    }
}

/// A house's ground: its four corners on the grid, in the order front left, back left, back right,
/// front right, seen from the street.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Quad(pub(crate) [GridPoint; 4]);

/// `(a − o) × (b − o)`, exact in `i64`: every point lies inside [`Limits`], whose widest extent is
/// below 2³⁰ quanta, so the differences are below 2³¹, their products below 2⁶² and this below 2⁶³.
fn cross(o: GridPoint, a: GridPoint, b: GridPoint) -> i64 {
    (a.x - o.x) * (b.y - o.y) - (a.y - o.y) * (b.x - o.x)
}

/// Where the segment `p`–`q` crosses `a`–`b`, as shares of both (`p`–`q`'s first). Whether it does is exact, and
/// decided as if `a`–`b` lay a hair to the right and a smaller hair down: so where two polylines meet
/// in a vertex, or run on one line for a while, passing from one side to the other counts once, and
/// touching twice or not at all.
pub(crate) fn crossing([p, q]: [GridPoint; 2], [a, b]: [GridPoint; 2]) -> Option<(f64, f64)> {
    let side = |o: GridPoint, t: GridPoint, r: GridPoint, hair: i64| match cross(o, t, r).signum() {
        0 if t.y != o.y => (t.y - o.y).signum() * hair,
        0 => (o.x - t.x).signum() * hair,
        s => s,
    };
    let apart = |u: i64, v: i64| u * v < 0;
    if !apart(side(a, b, p, 1), side(a, b, q, 1)) || !apart(side(p, q, a, -1), side(p, q, b, -1)) {
        return None;
    }
    let share = |u: i64, v: i64| (u as f64 / (u as f64 - v as f64)).clamp(0.0, 1.0);
    Some((share(cross(a, b, p), cross(a, b, q)), share(cross(p, q, a), cross(p, q, b))))
}

/// Whether `p` lies on the segment `a`–`b`, exactly.
pub(crate) fn on_segment(p: GridPoint, a: GridPoint, b: GridPoint) -> bool {
    let r = GridRect::new(a, b);
    cross(a, b, p) == 0 && (r.min().x..=r.max().x).contains(&p.x) && (r.min().y..=r.max().y).contains(&p.y)
}

/// Whether a straight line through one of `a`'s edges has `a` on one side and all of `b` on the
/// other (touching allowed).
fn parts(a: &[GridPoint; 4], b: &[GridPoint]) -> bool {
    (0..4).any(|i| {
        let (p, q, inside) = (a[i], a[(i + 1) % 4], a[(i + 2) % 4]);
        let s = cross(p, q, inside).signum();
        s != 0 && b.iter().all(|&r| cross(p, q, r).signum() * s <= 0)
    })
}

impl Quad {
    /// The ground of a drawing with footprint `base` placed by `x`.
    pub(crate) fn placed(base: GridRect, x: &Xform, limits: &Limits) -> Result<Quad, GeomError> {
        let (u, k) = (along(x.rotation), f64::from(x.scale) / f64::from(SCALE_ONE));
        let (lo, hi) = (base.min(), base.max());
        let (left, right) = if x.flip { (-hi.x, -lo.x) } else { (lo.x, hi.x) };
        let corner = |cx: i64, cy: i64| {
            let (cx, cy) = (cx as f64 * k, cy as f64 * k);
            let (px, py) = (to_grid(u[0] * cx - u[1] * cy), to_grid(u[1] * cx + u[0] * cy));
            let (Some(px), Some(py)) = (px, py) else { return Err(GeomError::NotOnGrid) };
            x.point().moved(GridPoint::new(px, py), limits)
        };
        Ok(Quad([corner(left, hi.y)?, corner(left, lo.y)?, corner(right, lo.y)?, corner(right, hi.y)?]))
    }

    /// The box from `x[0]` to `x[1]` along a front and `depth` behind it; `frame` is the front's left end,
    /// its direction, and the one away from the street.
    pub(crate) fn boxed([o, u, n]: [P; 3], x: [f64; 2], depth: f64, limits: &Limits) -> Result<Quad, GeomError> {
        let corner = |x: f64, y: f64| {
            let p = add(add(o, u, x), n, y);
            let (Some(x), Some(y)) = (to_grid(p[0]), to_grid(p[1])) else { return Err(GeomError::NotOnGrid) };
            let p = GridPoint::new(x, y);
            p.check(limits).map(|()| p)
        };
        Ok(Quad([corner(x[0], 0.0)?, corner(x[0], depth)?, corner(x[1], depth)?, corner(x[1], 0.0)?]))
    }

    /// The ground between this one's back and that of `farther`, which stands straight behind it.
    pub(crate) fn behind(&self, farther: &Quad) -> Quad {
        Quad([self.0[1], farther.0[1], farther.0[2], self.0[2]])
    }

    /// From this one's front to the back of `behind`, which stands straight behind it.
    pub(crate) fn deepened(&self, behind: &Quad) -> Quad {
        Quad([self.0[0], behind.0[1], behind.0[2], self.0[3]])
    }

    pub(crate) fn bounds(&self) -> GridRect {
        let [a, b, c, d] = self.0;
        GridRect::new(a, b).including(c).including(d)
    }

    pub(crate) fn ring(&self, limits: &Limits) -> Result<Ring, GeomError> {
        Ring::new(self.0, limits)
    }

    pub(crate) fn centre(&self) -> P {
        let [x, y] = self.0.iter().fold([0.0, 0.0], |s, &p| add(s, of(p), 1.0));
        [x / 4.0, y / 4.0]
    }

    /// The direction along the front.
    pub(crate) fn front(&self) -> P {
        unit(sub(of(self.0[3]), of(self.0[0]))).unwrap_or([1.0, 0.0])
    }

    /// Whether the two cover common ground (touching does not count), exactly.
    pub(crate) fn overlaps(&self, o: &Quad) -> bool {
        !parts(&self.0, &o.0) && !parts(&o.0, &self.0)
    }

    /// Whether the segment `a`–`b` passes through the inside, exactly.
    pub(crate) fn crossed_by(&self, a: GridPoint, b: GridPoint) -> bool {
        if parts(&self.0, &[a, b]) {
            return false;
        }
        if a == b {
            return true;
        }
        let side = self.0.map(|p| cross(a, b, p).signum());
        side.iter().any(|&s| s > 0) && side.iter().any(|&s| s < 0)
    }

    /// The distance from the segment `a`–`b`: 0 where they cross or the segment lies inside.
    pub(crate) fn off_segment(&self, a: GridPoint, b: GridPoint) -> f64 {
        if self.crossed_by(a, b) {
            return 0.0;
        }
        let (fa, fb) = (of(a), of(b));
        let d2 = (0..4).fold(f64::INFINITY, |d, i| {
            let (p, q) = (of(self.0[i]), of(self.0[(i + 1) % 4]));
            d.min(squared(p, fa, fb)).min(squared(fa, p, q)).min(squared(fb, p, q))
        });
        d2.sqrt()
    }

    /// The distance from another house: 0 where they overlap.
    pub(crate) fn off_quad(&self, o: &Quad) -> f64 {
        if self.overlaps(o) {
            return 0.0;
        }
        let (a, b) = (self.0.map(of), o.0.map(of));
        let to_edges = |p: P, q: &[P; 4]| (0..4).fold(f64::INFINITY, |d, i| d.min(squared(p, q[i], q[(i + 1) % 4])));
        let d2 = (0..4).fold(f64::INFINITY, |d, i| d.min(to_edges(a[i], &b)).min(to_edges(b[i], &a)));
        d2.sqrt()
    }
}
