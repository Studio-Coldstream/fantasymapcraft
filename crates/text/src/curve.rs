//! A label's curve measured by arc length. Adapted from storytold/vectorcraft @ 9d050d2b,
//! `crates/geom/src/arc.rs` (`ArcPath`), MIT OR Apache-2.0; see `third_party/vendored.toml`.
//!
//! Changed from upstream: a polyline on the grid (callers flatten their curves with `geom`'s
//! canonical flattening first) instead of kurbo segments, so the length and every point come from
//! `+ − × ÷ sqrt` alone and agree on every target; beyond either end the curve runs on straight
//! along its end segment (a label longer than its curve overflows visibly instead of piling up);
//! no closed paths and no nearest-point query.

use fantasymapcraft_geom::GridPoint;

/// A point in map units.
pub(crate) type P = [f64; 2];

/// A polyline in map units with the arc length at each vertex.
#[derive(Clone, Debug)]
pub(crate) struct Curve {
    points: Vec<P>,
    /// Arc length at each point, from 0.
    at: Vec<f64>,
}

pub(crate) fn sub(a: P, b: P) -> P {
    [a[0] - b[0], a[1] - b[1]]
}

pub(crate) fn add(a: P, b: P) -> P {
    [a[0] + b[0], a[1] + b[1]]
}

pub(crate) fn scale(a: P, k: f64) -> P {
    [a[0] * k, a[1] * k]
}

pub(crate) fn length(a: P) -> f64 {
    (a[0] * a[0] + a[1] * a[1]).sqrt()
}

pub(crate) fn cross(a: P, b: P) -> f64 {
    a[0] * b[1] - a[1] * b[0]
}

impl Curve {
    /// The curve through `points` with repeated points dropped; `None` when fewer than two
    /// different points remain.
    pub fn new(points: &[GridPoint]) -> Option<Self> {
        let mut out: Vec<P> = Vec::with_capacity(points.len());
        for p in points {
            let (x, y) = p.to_mu();
            let q = [x.0, y.0];
            if out.last() != Some(&q) {
                out.push(q);
            }
        }
        if out.len() < 2 {
            return None;
        }
        Some(Self::measured(out))
    }

    fn measured(points: Vec<P>) -> Self {
        let mut at = Vec::with_capacity(points.len());
        let mut s = 0.0;
        let mut previous: Option<P> = None;
        for &p in &points {
            if let Some(q) = previous {
                s += length(sub(p, q));
            }
            at.push(s);
            previous = Some(p);
        }
        Self { points, at }
    }

    /// The same curve run the other way.
    pub fn reversed(&self) -> Self {
        let mut points = self.points.clone();
        points.reverse();
        Self::measured(points)
    }

    /// Its length in map units.
    pub fn len(&self) -> f64 {
        self.at.last().copied().unwrap_or(0.0)
    }

    /// The point at arc length `s`; before the start and past the end, on the straight line of
    /// the end segment.
    pub fn at(&self, s: f64) -> P {
        let n = self.points.len();
        // The segment holding `s`: the last whose start is at or before it, kept within the ends.
        let i = self.at.partition_point(|&a| a <= s).saturating_sub(1).min(n.saturating_sub(2));
        let (Some(&a), Some(&b), Some(&sa), Some(&sb)) = (self.points.get(i), self.points.get(i + 1), self.at.get(i), self.at.get(i + 1)) else {
            return self.points.first().copied().unwrap_or([0.0, 0.0]);
        };
        let span = sb - sa;
        if span <= 0.0 {
            return a;
        }
        let t = (s - sa) / span;
        add(a, scale(sub(b, a), t))
    }

    /// The curve's vertices strictly between arc lengths `lo` and `hi`, in order.
    pub fn vertices_between(&self, lo: f64, hi: f64) -> impl Iterator<Item = P> + '_ {
        let from = self.at.partition_point(|&a| a <= lo);
        let to = self.at.partition_point(|&a| a < hi).max(from);
        self.points.get(from..to).unwrap_or_default().iter().copied()
    }
}

/// The distance from `p` to the segment `a`–`b`.
pub(crate) fn to_segment(p: P, a: P, b: P) -> f64 {
    let ab = sub(b, a);
    let len2 = ab[0] * ab[0] + ab[1] * ab[1];
    let t = if len2 > 0.0 { ((p[0] - a[0]) * ab[0] + (p[1] - a[1]) * ab[1]) / len2 } else { 0.0 };
    let t = t.clamp(0.0, 1.0);
    length(sub(p, add(a, scale(ab, t))))
}
