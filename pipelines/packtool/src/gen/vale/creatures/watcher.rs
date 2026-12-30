//! A watcher: the ophan of Ezekiel's vision, a wheel, or wheels within wheels, that floats, its rims full of eyes round one
//! great eye, tongues of fire about it. Its poses: a wheel seen from the front, the great eye wide open; three rings that
//! cross each other; a wheel borne on feathered wings; and one tilted low over the ground, its shadow under it, the great eye
//! half shut and looking down.

use fantasymapcraft_base::canon::canon_sin_cos;

use super::super::form::{Space, oval, smooth};
use super::{
    BoolOp, Figure, Flesh, HandError, Nib, Own, Stream, Tone, V, add, combine, contour, faint, ground, line, mark, mul, only, pane, poly, rotate, union_all,
};

/// An oval ring in the pose's space: its middle, its half breadth and half height, and how it is turned.
#[derive(Clone, Copy)]
struct Rim {
    at: V,
    half: V,
    turn: f64,
}

impl Rim {
    /// The point of the ring at `t` of a turn, `r` of its size from its middle.
    fn point(&self, t: f64, r: f64) -> V {
        let (s, c) = canon_sin_cos(t);
        add(self.at, rotate([r * self.half[0] * c, r * self.half[1] * s], self.turn))
    }

    fn ring(&self, r: f64) -> Vec<V> {
        (0..56).map(|k| self.point(f64::from(k) / 56.0, r)).collect()
    }

    /// The band from `t0` to `t1` of a turn between two of its sizes.
    fn band(&self, [t0, t1]: [f64; 2], [inner, outer]: [f64; 2]) -> Vec<V> {
        let n = ((t1 - t0) * 56.0).ceil().max(4.0) as u32;
        let at = |k: u32| t0 + (t1 - t0) * f64::from(k) / f64::from(n);
        (0..=n).map(|k| self.point(at(k), outer)).chain((0..=n).rev().map(|k| self.point(at(k), inner))).collect()
    }
}

/// A small eye in a rim: an almond, `long` its half along `turn`, looking at `look`.
fn small_eye(sea: Space, at: V, long: f64, turn: f64, look: V) -> Result<Figure, HandError> {
    let own = Own::new(at, turn, long);
    let almond: Vec<V> = smooth(&[[-1.0, 0.0], [-0.45, 0.56], [0.45, 0.56], [1.0, 0.0]], 4)
        .into_iter()
        .chain(smooth(&[[1.0, 0.0], [0.45, -0.5], [-0.45, -0.5], [-1.0, 0.0]], 4))
        .collect();
    let mut eye = pane(sea, &own.to(&almond), 0.75, false)?;
    eye.faces.push((Tone::Black, poly(&sea.path(&oval(add(at, mul(look, 0.24 * long)), 0.36 * long, 1.05)))?));
    Ok(eye)
}

/// The great eye, `r` its half, open by `open` (1 wide, 0.5 half), looking `look`: its lids, its ball, a slit of a pupil in a
/// rayed iris.
fn great_eye(sea: Space, rng: &mut Stream, own: Own, open: f64, look: V) -> Result<Vec<Figure>, HandError> {
    let mut out = Vec::new();
    let r = own.size;
    let lids: Vec<V> = smooth(&[[-1.5, 0.0], [-0.8, 0.86], [0.0, 1.14], [0.8, 0.86], [1.5, 0.0]], 6)
        .into_iter()
        .chain(smooth(&[[1.5, 0.0], [0.8, -0.8], [0.0, -1.04], [-0.8, -0.8], [-1.5, 0.0]], 6))
        .collect();
    let mut socket = Flesh { hatch: None, weight: 1.1, ..Flesh::new(sea, 0.16 * r) }.shape(&own.to(&lids))?.drawn(rng)?;
    let whole = socket.body.clone().unwrap_or_else(super::MultiPolygon::empty);
    socket.faces.push((Tone::Round(1), whole));
    out.push(socket);
    let (up, down) = (0.98 * (2.0 * open - 1.0), -0.82);
    let white: Vec<V> = smooth(&[[-1.26, 0.02], [-0.7, 0.72 * up], [0.0, up], [0.7, 0.72 * up], [1.26, 0.02]], 6)
        .into_iter()
        .chain(smooth(&[[1.26, 0.02], [0.7, 0.74 * down], [0.0, down], [-0.7, 0.74 * down], [-1.26, 0.02]], 6))
        .collect();
    let gap = poly(&sea.path(&own.to(&white)))?;
    let iris_at = mul(look, 0.3);
    let within = |region: super::MultiPolygon| combine(&region, &gap, BoolOp::Intersection);
    let circle = |c: V, k: f64, flat: f64| poly(&sea.path(&own.to(&oval(c, k, flat))));
    let mut ball = pane(sea, &own.to(&white), 1.0, false)?;
    let iris = within(circle(iris_at, 0.66, 1.0)?)?;
    ball.faces.push((Tone::Round(1), iris.clone()));
    let glint = circle(add(iris_at, [-0.24, 0.28]), 0.12, 1.0)?;
    let slit: Vec<V> = smooth(&[[0.0, 0.52], [0.24, 0.0], [0.0, -0.52]], 5)
        .into_iter()
        .chain(smooth(&[[0.0, -0.52], [-0.24, 0.0], [0.0, 0.52]], 5))
        .map(|q| add(iris_at, q))
        .collect();
    ball.faces.push((Tone::Black, combine(&within(poly(&sea.path(&own.to(&slit)))?)?, &glint, BoolOp::Difference)?));
    ball.lines.extend(contour(&iris, 0.75, &[], 0.7 * sea.unit).into_iter().filter(|l| l.nib == Nib::Edge));
    for k in 0..16 {
        let way = rotate([1.0, 0.0], (f64::from(k) + 0.5) / 16.0);
        let (a, b) = (add(iris_at, mul(way, 0.42)), add(iris_at, mul(way, 0.6)));
        if crate::hand::covers(&gap, crate::hand::pt(sea.to(own.one(a)))?) && crate::hand::covers(&gap, crate::hand::pt(sea.to(own.one(b)))?) {
            ball.lines.push(line(sea.path(&own.to(&[a, b])), 0.5, Nib::Texture));
        }
    }
    out.push(ball);
    let lid = [[-1.4, 0.06], [-0.74, 0.74 * up + 0.05], [0.0, up + 0.04], [0.74, 0.74 * up + 0.05], [1.4, 0.06]];
    let fold = [[-1.1, 0.42], [-0.6, 0.5 + 0.34 * up], [0.0, 0.66 + 0.32 * up], [0.6, 0.5 + 0.34 * up], [1.1, 0.42]];
    out.push(only(vec![mark(sea, &own.to(&lid), 1.9), mark(sea, &own.to(&fold), 0.7)]));
    Ok(out)
}

/// Tongues of fire that stand off a rim, at `places` (of a turn), `long` units, swept round one way.
fn flames(sea: Space, rng: &mut Stream, rim: Rim, places: &[f64], long: f64) -> Result<Vec<Figure>, HandError> {
    places
        .iter()
        .enumerate()
        .map(|(k, &t)| {
            // A long one and a short one by turns.
            let long = long * rng.range(0.85, 1.15) * if k % 2 == 0 { 1.25 } else { 0.72 };
            let (root, next) = (rim.point(t - 0.016, 1.0), rim.point(t + 0.016, 1.0));
            let along = crate::hand::unit(crate::hand::sub(next, root)).unwrap_or([1.0, 0.0]);
            let out = [along[1], -along[0]];
            let at = |u: f64, d: f64| add(root, add(mul(along, u), mul(out, d)));
            let wide = crate::hand::length(crate::hand::sub(next, root)).min(4.4);
            let left = smooth(&[at(-0.3 * wide, -0.6), at(-0.1 * wide, 0.42 * long), at(0.9 * wide, 0.7 * long), at(0.5 * wide, 1.0 * long)], 5);
            let right = smooth(&[at(0.5 * wide, 1.0 * long), at(1.7 * wide, 0.66 * long), at(1.5 * wide, 0.3 * long), at(1.2 * wide, -0.6)], 5);
            pane(sea, &left.into_iter().chain(right).collect::<Vec<V>>(), 0.75, true)
        })
        .collect()
}

/// A band of a rim with eyes in it: pale, shaded away from the light, a fine line inside either edge.
fn band(sea: Space, rng: &mut Stream, rim: Rim, span: [f64; 2], size: [f64; 2], deep: f64, far: bool) -> Result<Figure, HandError> {
    let whole = span[1] - span[0] > 0.999;
    let flesh = if far { Flesh::far(sea) } else { Flesh { hatch: Some(1.5), ..Flesh::new(sea, deep) } };
    let mut f = if whole {
        // A ring has a hole, which a single ring of points cannot give.
        let (outer, inner) = (poly(&sea.path(&rim.ring(size[1])))?, poly(&sea.path(&rim.ring(size[0])))?);
        Flesh { parts: vec![combine(&outer, &inner, BoolOp::Difference)?], ..flesh }.drawn(rng)?
    } else {
        flesh.shape(&rim.band(span, size))?.drawn(rng)?
    };
    let k = size[1] - size[0];
    for r in [size[0] + 0.12 * k, size[1] - 0.12 * k] {
        let n = 40;
        let path: Vec<V> = (0..=n).map(|i| rim.point(span[0] + (span[1] - span[0]) * f64::from(i) / f64::from(n), r)).collect();
        f.lines.push(line(sea.path(&path), 0.45, Nib::Edge));
    }
    Ok(f)
}

/// Eyes along a rim: `n` of them evenly from `span[0]` to `span[1]`, at `r` of its size, all looking at `towards` or outward.
fn eyes(sea: Space, rng: &mut Stream, rim: Rim, span: [f64; 2], n: u32, r: f64, long: f64) -> Result<Vec<Figure>, HandError> {
    (0..n)
        .map(|k| {
            let t = span[0] + (span[1] - span[0]) * (f64::from(k) + 0.5) / f64::from(n);
            let (a, b) = (rim.point(t - 0.01, r), rim.point(t + 0.01, r));
            let along = crate::hand::unit(crate::hand::sub(b, a)).unwrap_or([1.0, 0.0]);
            // Ovals bunch what lies at their ends: a rim seen from its side shows its eyes narrow there.
            let (s, c) = canon_sin_cos(t);
            let near = crate::hand::length([rim.half[0] * s, rim.half[1] * c]) / rim.half[0].max(rim.half[1]);
            let look = rotate([1.0, 0.0], rng.range(0.0, 1.0));
            small_eye(sea, rim.point(t, r), long * (0.55 + 0.45 * near), turn_of(along), look)
        })
        .collect()
}

/// The turn of a direction, of a few hundred: close enough for an eye's slant.
fn turn_of(way: V) -> f64 {
    (0..400)
        .map(|k| f64::from(k) / 400.0)
        .map(|t| (crate::hand::dot(rotate([1.0, 0.0], t), way), t))
        .fold((-2.0, 0.0), |best, next| if next.0 > best.0 { next } else { best })
        .1
}

/// A wheel from the front: fire, rim, spokes, the great eye at its hub.
struct Wheel {
    rim: Rim,
    inner: f64,
    eyes: u32,
    spokes: u32,
    great: f64,
    open: f64,
    look: V,
}

impl Wheel {
    fn drawn(&self, sea: Space, rng: &mut Stream) -> Result<Vec<Figure>, HandError> {
        let mut out = Vec::new();
        let rim = self.rim;
        // The spokes, each swelling to its middle.
        let mut spokes = Vec::new();
        for k in 0..self.spokes {
            let t = (f64::from(k) + 0.5) / f64::from(self.spokes);
            let at = |r: f64, d: f64| rim.point(t + d, r);
            let ring: Vec<V> = smooth(&[at(0.2, 0.05), at(0.5, 0.014), at(0.6, 0.026), at(0.7, 0.011), at(self.inner + 0.04, 0.02)], 4)
                .into_iter()
                .chain(smooth(&[at(self.inner + 0.04, -0.02), at(0.7, -0.011), at(0.6, -0.026), at(0.5, -0.014), at(0.2, -0.05)], 4))
                .collect();
            spokes.push(poly(&sea.path(&ring))?);
        }
        out.push(Flesh { parts: vec![union_all(spokes)?], hatch: None, weight: 0.85, ..Flesh::new(sea, 1.0) }.drawn(rng)?);
        out.push(band(sea, rng, rim, [0.0, 1.0], [self.inner, 1.0], 2.4, false)?);
        out.extend(eyes(sea, rng, rim, [0.0, 1.0], self.eyes, (1.0 + self.inner) / 2.0, 0.42 * (1.0 - self.inner) * rim.half[0] * 1.15)?);
        // The nave round the great eye.
        let hub = Flesh { hatch: None, ..Flesh::new(sea, 1.6) }.shape(&rim.ring(1.7 * self.great / rim.half[0]))?.drawn(rng)?;
        out.push(hub);
        let own = Own::new(rim.at, rim.turn, self.great);
        out.extend(great_eye(sea, rng, own, self.open, self.look)?);
        Ok(out)
    }
}

/// A wing: its root, the bend of it, its tip; feathers in three rows, longest at the tip. `s` is −1 for the left one.
fn wing(sea: Space, rng: &mut Stream, root: V, s: f64, size: f64, turn: f64, far: bool) -> Result<Vec<Figure>, HandError> {
    let own = Own { back: s < 0.0, ..Own::new(root, turn, size) };
    let mut out = Vec::new();
    // Along the arm of the wing, from its root to its tip.
    let arm = smooth(&[[0.0, 0.0], [8.0, 8.0], [17.0, 13.4], [27.0, 14.0], [35.0, 10.0]], 8);
    let at = |t: f64| arm[((arm.len() - 1) as f64 * t).round() as usize];
    for (row, n, long) in [(0, 11, [13.0, 30.0]), (1, 10, [8.0, 15.0])] {
        // From the tip inward, each over the one outside it.
        for k in (0..n).rev() {
            let t = (f64::from(k) + 0.6) / f64::from(n) * if row == 0 { 1.0 } else { 0.93 };
            let from = at(t);
            let long = long[0] + (long[1] - long[0]) * t * t.sqrt();
            // They fan out from straight down at the root to along the arm at the tip.
            let way = rotate([0.0, -1.0], 0.02 + 0.2 * t * t);
            let side = [-way[1], way[0]];
            let half = 1.5 + 0.7 * t;
            let q = |d: f64, u: f64| add(from, add(mul(way, d * long), mul(side, u * half)));
            let ring: Vec<V> = smooth(&[q(-0.04, -0.7), q(0.5, -1.0), q(0.9, -0.8), q(1.0, 0.1)], 4)
                .into_iter()
                .chain(smooth(&[q(1.0, 0.1), q(0.86, 1.0), q(0.5, 1.0), q(-0.04, 0.7)], 4))
                .collect();
            let mut f = pane(sea, &own.to(&ring), 0.7, far || row == 1 && k % 2 == 0)?;
            f.lines.push(line(sea.path(&own.to(&[q(0.3, 0.0), q(0.88, 0.05)])), 0.45, Nib::Texture));
            out.push(f);
        }
    }
    let knots: Vec<[f64; 3]> = [([0.0, -1.0], 3.0), ([8.0, 7.4], 3.4), ([17.0, 13.0], 3.2), ([27.0, 13.8], 2.6), ([35.6, 9.4], 1.4)]
        .iter()
        .map(|&(q, r)| (own.one(q), r * size))
        .map(|(q, r)| [q[0], q[1], r])
        .collect();
    let mut bone = Flesh { weight: 0.9, hatch: None, ..Flesh::new(sea, 1.4) }.limb(&knots)?.drawn(rng)?;
    for t in [0.2, 0.34, 0.48, 0.62, 0.76, 0.9] {
        let c = at(t);
        bone.lines.push(faint(sea, &own.to(&[add(c, [-1.4, 1.0]), add(c, [0.0, -1.2]), add(c, [1.4, 0.6])]), 0.6));
    }
    out.push(bone);
    Ok(out)
}

/// The shadow of what floats: strokes on the ground across an oval, closest in the middle.
fn shadow(sea: Space, rng: &mut Stream, at: V, half: V) -> Figure {
    let mut lines = Vec::new();
    let n = 6;
    for k in 0..n {
        let y = -1.0 + 2.0 * (f64::from(k) + 0.5) / f64::from(n);
        let x = (1.0 - y * y).sqrt();
        let (a, b) = (-x * rng.range(0.86, 1.0), x * rng.range(0.86, 1.0));
        let cut = rng.range(-0.3, 0.3);
        for (from, to) in [(a, cut - 0.04), (cut + 0.04, b)] {
            lines.push(mark(
                sea,
                &[add(at, [from * half[0], y * half[1]]), add(at, [(from + to) / 2.0 * half[0], y * half[1] - 0.3]), add(at, [to * half[0], y * half[1]])],
                1.0 - 0.4 * y.abs(),
            ));
        }
    }
    only(lines)
}

/// The watcher in its `pose`.
pub(super) fn watcher(sea: Space, rng: &mut Stream, pose: u32) -> Result<Vec<Figure>, HandError> {
    let mut out = Vec::new();
    match pose {
        0 => {
            out.push(shadow(sea, rng, [50.0, 2.4], [25.0, 3.0]));
            let rim = Rim { at: [50.0, 50.0], half: [34.0, 34.0], turn: rng.range(-0.01, 0.01) };
            let places: Vec<f64> = (0..16).map(|k| f64::from(k) / 16.0).collect();
            out.extend(flames(sea, rng, rim, &places, 7.0)?);
            out.extend(Wheel { rim, inner: 0.72, eyes: 14, spokes: 8, great: 9.6, open: 1.0, look: [0.0, 0.0] }.drawn(sea, rng)?);
        }
        1 => {
            out.push(shadow(sea, rng, [50.0, 2.4], [21.0, 2.8]));
            let at = [50.0, 48.0];
            let round = Rim { at, half: [37.0, 37.0], turn: 0.0 };
            // One lies level and one stands on edge, inside a third that faces us.
            let level = Rim { at, half: [37.6, 14.0], turn: 0.045 };
            let edge = Rim { at, half: [37.6, 15.0], turn: 0.045 + 0.24 };
            let places: Vec<f64> = (0..12).map(|k| (f64::from(k) + 0.5) / 12.0).collect();
            out.extend(flames(sea, rng, round, &places, 6.0)?);
            // What of the two passes behind the great eye, then the eye, then what passes before it.
            for rim in [level, edge] {
                out.push(band(sea, rng, rim, [0.0, 0.5], [0.78, 1.0], 1.6, true)?);
            }
            out.push(band(sea, rng, round, [0.0, 1.0], [0.82, 1.0], 2.0, false)?);
            out.extend(eyes(sea, rng, round, [0.0, 1.0], 16, 0.91, 3.4)?);
            out.push(Flesh { hatch: None, ..Flesh::new(sea, 1.6) }.shape(&Rim { half: [12.6, 12.6], ..round }.ring(1.0))?.drawn(rng)?);
            out.extend(great_eye(sea, rng, Own::new(at, 0.0, 7.9), 1.0, [0.1, -0.1])?);
            for rim in [edge, level] {
                out.push(band(sea, rng, rim, [0.5, 1.0], [0.74, 1.0], 1.6, false)?);
                out.extend(eyes(sea, rng, rim, [0.52, 0.98], 8, 0.87, 3.2)?);
            }
        }
        2 => {
            out.push(shadow(sea, rng, [50.0, 2.4], [18.0, 2.6]));
            let at = [50.0, 44.0];
            for s in [-1.0, 1.0] {
                out.extend(wing(sea, rng, [50.0 + s * 12.0, 38.0], s, 0.68, -0.09, true)?);
            }
            for s in [-1.0, 1.0] {
                out.extend(wing(sea, rng, [50.0 + s * 12.0, 50.0], s, 0.76, 0.115, false)?);
            }
            let rim = Rim { at, half: [21.0, 21.0], turn: 0.0 };
            out.extend(Wheel { rim, inner: 0.68, eyes: 12, spokes: 6, great: 6.8, open: 0.92, look: [0.0, -0.1] }.drawn(sea, rng)?);
        }
        _ => {
            out.push(shadow(sea, rng, [50.0, 4.0], [38.0, 6.0]));
            let rim = Rim { at: [50.0, 43.0], half: [44.0, 23.0], turn: 0.035 };
            let places: Vec<f64> = (0..18).map(|k| f64::from(k) / 18.0).collect();
            out.extend(flames(sea, rng, rim, &places, 7.5)?);
            // The thickness of its rim, seen from below.
            let under = Rim { at: [50.4, 38.6], ..rim };
            out.push(band(sea, rng, under, [0.48, 1.02], [0.8, 1.0], 1.0, true)?);
            out.extend(Wheel { rim, inner: 0.74, eyes: 16, spokes: 8, great: 11.0, open: 0.56, look: [0.1, -0.9] }.drawn(sea, rng)?);
            out.push(ground(sea, rng, &[], &[[6.0, 1.0], [94.0, 2.0], [88.0, 0.0]]));
        }
    }
    Ok(out)
}
