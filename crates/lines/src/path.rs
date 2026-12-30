//! Polylines in quanta as `f64` pairs: lengths, distances, corner cutting and positions by arc
//! length. Only `+ − × ÷ sqrt`, in a fixed order.

use fantasymapcraft_base::{Limits, canon};
use fantasymapcraft_geom::GridPoint;

use crate::LinesError;

pub(crate) type P = [f64; 2];

pub(crate) fn sub(a: P, b: P) -> P {
    [a[0] - b[0], a[1] - b[1]]
}

pub(crate) fn add(a: P, b: P) -> P {
    [a[0] + b[0], a[1] + b[1]]
}

pub(crate) fn scale(a: P, k: f64) -> P {
    [a[0] * k, a[1] * k]
}

pub(crate) fn dot(a: P, b: P) -> f64 {
    a[0] * b[0] + a[1] * b[1]
}

pub(crate) fn len(a: P) -> f64 {
    dot(a, a).sqrt()
}

/// The unit vector along `a`, or `None` for a zero vector.
pub(crate) fn unit(a: P) -> Option<P> {
    let l = len(a);
    (l > 0.0 && l.is_finite()).then(|| scale(a, 1.0 / l))
}

/// `a` turned a quarter turn to the left (y up).
pub(crate) fn left(a: P) -> P {
    [-a[1], a[0]]
}

pub(crate) fn of(p: GridPoint) -> P {
    [p.x as f64, p.y as f64]
}

/// `p` on the grid (half to even), or the refusal of a point off the grid or outside `limits`.
pub(crate) fn grid(p: P, limits: &Limits) -> Result<GridPoint, LinesError> {
    let x = canon::to_grid(p[0]).ok_or(fantasymapcraft_geom::GeomError::NotOnGrid)?;
    let y = canon::to_grid(p[1]).ok_or(fantasymapcraft_geom::GeomError::NotOnGrid)?;
    let g = GridPoint::new(x, y);
    g.check(limits)?;
    Ok(g)
}

/// The distance from `p` to the segment `a`–`b`.
pub(crate) fn to_segment(p: P, a: P, b: P) -> f64 {
    let ab = sub(b, a);
    let l2 = dot(ab, ab);
    let t = if l2 > 0.0 { (dot(sub(p, a), ab) / l2).clamp(0.0, 1.0) } else { 0.0 };
    len(sub(p, add(a, scale(ab, t))))
}

/// The distance from `p` to the polyline `pts` (to its only point, if it has one).
pub(crate) fn to_polyline(p: P, pts: &[P]) -> f64 {
    match pts {
        [] => f64::INFINITY,
        [a] => len(sub(p, *a)),
        _ => pts.windows(2).map(|w| to_segment(p, w[0], w[1])).fold(f64::INFINITY, f64::min),
    }
}

/// `pts` with consecutive repeats removed.
pub(crate) fn distinct(pts: impl IntoIterator<Item = P>) -> Vec<P> {
    let mut out: Vec<P> = Vec::new();
    for p in pts {
        if out.last() != Some(&p) {
            out.push(p);
        }
    }
    out
}

/// Corner cutting (Chaikin's scheme) for `rounds` rounds with both ends fixed: each corner is
/// replaced by two points on its sides, at most `cut` from it and a quarter of each side, so the
/// cuts of neighbouring corners never overlap. A `cut` of zero leaves the polyline as it is.
pub(crate) fn cut_corners(pts: &[P], cut: f64, rounds: u32) -> Vec<P> {
    let mut pts = pts.to_vec();
    if cut.partial_cmp(&0.0) != Some(std::cmp::Ordering::Greater) {
        return pts;
    }
    for _ in 0..rounds {
        if pts.len() < 3 {
            break;
        }
        let mut next = Vec::with_capacity(pts.len() * 2);
        next.extend(pts.first().copied());
        for w in pts.windows(3) {
            let (a, b, c) = (w[0], w[1], w[2]);
            let (ab, bc) = (len(sub(a, b)), len(sub(c, b)));
            let d1 = (ab / 4.0).min(cut);
            let d2 = (bc / 4.0).min(cut);
            next.push(if ab > 0.0 { add(b, scale(sub(a, b), d1 / ab)) } else { b });
            next.push(if bc > 0.0 { add(b, scale(sub(c, b), d2 / bc)) } else { b });
        }
        next.extend(pts.last().copied());
        pts = distinct(next);
    }
    pts
}

/// A polyline with its cumulative arc lengths, for positions and smooth tangents by arc length.
pub(crate) struct Path {
    pts: Vec<P>,
    cum: Vec<f64>,
    /// The unit tangent at each vertex: the mean direction of its two segments.
    tangents: Vec<P>,
}

impl Path {
    /// The path through `pts`, which must hold at least two distinct consecutive points.
    pub(crate) fn new(pts: Vec<P>) -> Option<Path> {
        let dirs: Vec<P> = pts.windows(2).map(|w| unit(sub(w[1], w[0]))).collect::<Option<_>>()?;
        let first = *dirs.first()?;
        let mut cum = Vec::with_capacity(pts.len());
        let mut s = 0.0;
        cum.push(0.0);
        for w in pts.windows(2) {
            s += len(sub(w[1], w[0]));
            cum.push(s);
        }
        let mut tangents = Vec::with_capacity(pts.len());
        tangents.push(first);
        for w in dirs.windows(2) {
            tangents.push(unit(add(w[0], w[1])).unwrap_or(w[1]));
        }
        tangents.extend(dirs.last().copied());
        Some(Path { pts, cum, tangents })
    }

    /// The arc length at each vertex, from 0 to [`Path::length`].
    pub(crate) fn stations(&self) -> &[f64] {
        &self.cum
    }

    pub(crate) fn length(&self) -> f64 {
        self.cum.last().copied().unwrap_or(0.0)
    }

    /// The point at arc length `s` (clamped to the path) and the unit tangent there, blended
    /// along each segment from one vertex tangent to the next.
    pub(crate) fn at(&self, s: f64) -> (P, P) {
        let s = s.clamp(0.0, self.length());
        let k = self.cum.partition_point(|&c| c <= s).saturating_sub(1).min(self.pts.len().saturating_sub(2));
        let (Some(&a), Some(&b), Some(&c0), Some(&c1), Some(&t0), Some(&t1)) =
            (self.pts.get(k), self.pts.get(k + 1), self.cum.get(k), self.cum.get(k + 1), self.tangents.get(k), self.tangents.get(k + 1))
        else {
            return (self.pts.first().copied().unwrap_or([0.0, 0.0]), [1.0, 0.0]);
        };
        let f = if c1 > c0 { ((s - c0) / (c1 - c0)).clamp(0.0, 1.0) } else { 0.0 };
        let p = add(a, scale(sub(b, a), f));
        let t = unit(add(scale(t0, 1.0 - f), scale(t1, f))).unwrap_or(t1);
        (p, t)
    }
}
