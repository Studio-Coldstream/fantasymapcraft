//! Frames along a spine: the point and unit tangent at an arc length, for laying a spray along a
//! stroke.
//!
//! Adapted from storytold/vectorcraft 1759064, `crates/brush/src/track.rs` (MIT OR Apache-2.0;
//! notices in `third_party/vectorcraft/`): the polyline part only. A spine here is a stroke's
//! samples, all lines, so the curve-following frames and their angle limits (which need
//! trigonometry outside `base::canon`) are left out; the corner test compares a dot product with
//! the cosine of the corner angle, an exact constant, instead of an angle. Points are grid
//! quanta as `f64`; arithmetic is IEEE `+ − × ÷ sqrt` only, so every target agrees.

use fantasymapcraft_geom::GridPoint;

/// The cosine of the turn above which a vertex is a corner (30°, `√3 / 2`).
const CORNER_COS: f64 = 0.866_025_403_784_438_6;

type V = [f64; 2];

fn sub(a: V, b: V) -> V {
    [a[0] - b[0], a[1] - b[1]]
}

fn dot(a: V, b: V) -> f64 {
    a[0] * b[0] + a[1] * b[1]
}

fn unit(v: V) -> V {
    let l = dot(v, v).sqrt();
    if l > 0.0 { [v[0] / l, v[1] / l] } else { [1.0, 0.0] }
}

/// The left-hand normal as the map is seen (`y` down): for a spine running `+x` it points `+y`.
pub(crate) fn normal(t: V) -> V {
    [-t[1], t[0]]
}

/// An open polyline parameterised by arc length.
#[derive(Clone, Debug)]
pub(crate) struct Track {
    verts: Vec<V>,
    /// Cumulative arc length at each vertex.
    cum: Vec<f64>,
    /// Unit direction of each segment.
    dirs: Vec<V>,
    /// The tangent at each vertex: the mean of its two segments' directions, or at a corner (and
    /// at the ends) a segment's own.
    tangents: Vec<V>,
    corner: Vec<bool>,
}

impl Track {
    /// The track through `points`, repeated points dropped; `None` with fewer than two distinct.
    pub(crate) fn new(points: &[GridPoint]) -> Option<Track> {
        let mut verts: Vec<V> = Vec::with_capacity(points.len());
        for p in points {
            let v = [p.x as f64, p.y as f64];
            if verts.last() != Some(&v) {
                verts.push(v);
            }
        }
        if verts.len() < 2 {
            return None;
        }
        let dirs: Vec<V> = verts.windows(2).map(|w| unit(sub(w[1], w[0]))).collect();
        let mut cum = vec![0.0];
        let mut total = 0.0;
        for w in verts.windows(2) {
            let d = sub(w[1], w[0]);
            total += dot(d, d).sqrt();
            cum.push(total);
        }
        let n = dirs.len();
        let mut tangents = Vec::with_capacity(n + 1);
        let mut corner = Vec::with_capacity(n + 1);
        for i in 0..=n {
            let inc = i.checked_sub(1).and_then(|j| dirs.get(j)).copied();
            let out = dirs.get(i).copied();
            match (inc, out) {
                (Some(a), Some(b)) => {
                    corner.push(dot(a, b) < CORNER_COS);
                    tangents.push(unit([a[0] + b[0], a[1] + b[1]]));
                }
                (a, b) => {
                    corner.push(false);
                    tangents.push(a.or(b).unwrap_or([1.0, 0.0]));
                }
            }
        }
        Some(Track { verts, cum, dirs, tangents, corner })
    }

    pub(crate) fn len(&self) -> f64 {
        self.cum.last().copied().unwrap_or(0.0)
    }

    /// Point and unit tangent at arc length `s`, clamped to the track. Along a segment the point
    /// stays on it and the tangent turns from one vertex tangent to the next; at a corner it is
    /// the segment's own direction, so a spray folds there.
    pub(crate) fn frame(&self, s: f64) -> (V, V) {
        let n = self.dirs.len();
        let s = s.clamp(0.0, self.len());
        let i = self.cum.partition_point(|&c| c <= s).saturating_sub(1).min(n.saturating_sub(1));
        let (Some(&p0), Some(&p1), Some(&d)) = (self.verts.get(i), self.verts.get(i + 1), self.dirs.get(i)) else {
            return (self.verts.first().copied().unwrap_or([0.0, 0.0]), [1.0, 0.0]);
        };
        let end = |k: usize| if self.corner.get(k).copied().unwrap_or(true) { d } else { self.tangents.get(k).copied().unwrap_or(d) };
        let (t0, t1) = (end(i), end(i + 1));
        let seg = self.cum.get(i + 1).zip(self.cum.get(i)).map_or(0.0, |(b, a)| b - a);
        let u = if seg > 0.0 { ((s - self.cum.get(i).copied().unwrap_or(0.0)) / seg).clamp(0.0, 1.0) } else { 0.0 };
        let p = [p0[0] + (p1[0] - p0[0]) * u, p0[1] + (p1[1] - p0[1]) * u];
        (p, unit([t0[0] + (t1[0] - t0[0]) * u, t0[1] + (t1[1] - t0[1]) * u]))
    }
}
