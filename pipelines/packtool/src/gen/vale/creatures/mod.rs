//! Creatures of the old legends to set on the land: a [`dragon`], a [`centaur`], a [`golem`] of stone, a [`warg`], a
//! [`cyclops`], a [`watcher`] (the wheel full of eyes of Ezekiel's vision) and a [`mimic`], each in four poses by turns, seed
//! after seed, facing one way or the other. They stand on whatever the map has there: nothing is drawn of the ground but a few
//! strokes at their feet.
//!
//! A pose is written in the space of the sea monsters' ([`Space`], here with the ground at nought), and put together from their
//! limbs and bulks and from [`Flesh`]: limbs and masses that have grown together, with one outline round them all, a crescent
//! of shade away from the light, and none of either where the thing joins another.

mod centaur;
mod cyclops;
mod dragon;
mod golem;
mod mimic;
mod warg;
mod watcher;

use fantasymapcraft_base::canon::canon_sin_cos;
use fantasymapcraft_geom::{BoolOp, MultiPolygon};

use super::form::{LIGHT, Space, moved, oval, smooth, toned};
use super::{Figure, Kind, Line, Nib, Room, Tone, closed, line, poly};
use crate::hand::{HandError, V, add, combine, dot, length, lerp, mul, perp, rotate, sub, union_all, unit, v};
use crate::rng::Stream;

/// How many poses each kind has.
pub(super) const POSES: u32 = 4;

/// The creature of `kind` in its `pose` (0 to [`POSES`] − 1).
pub(super) fn creature(kind: Kind, rng: &mut Stream, r: Room, pose: u32) -> Result<Vec<Figure>, HandError> {
    let pose = pose % POSES;
    let land = |high: f64| Space::new(r, high, pose % 2 == 1);
    match kind {
        Kind::Dragon => dragon::dragon(land(84.0), rng, pose),
        Kind::Centaur => centaur::centaur(land(90.0), rng, pose),
        Kind::Golem => golem::golem(land(105.0), rng, pose),
        Kind::Warg => warg::warg(land(75.0), rng, pose),
        Kind::Cyclops => cyclops::cyclops(land(92.0), rng, pose),
        Kind::Watcher => watcher::watcher(land(92.0), rng, pose),
        _ => mimic::mimic(land(82.0), rng, pose),
    }
}

/// A space inside `sea`: its middle (fifty across, at the ground) at `at`, `size` times as large.
fn part_of(sea: Space, at: V, size: f64) -> Space {
    let [mid, water] = sea.to(at);
    Space { mid, water, unit: sea.unit * size, ..sea }
}

/// Where a head, a hand or another thing drawn about its own origin sits: turned (anticlockwise), how large, and whether it
/// looks the other way.
#[derive(Clone, Copy)]
struct Own {
    at: V,
    turn: f64,
    size: f64,
    back: bool,
}

impl Own {
    fn new(at: V, turn: f64, size: f64) -> Own {
        Own { at, turn, size, back: false }
    }

    fn one(self, [x, y]: V) -> V {
        let q = rotate([if self.back { -x } else { x }, y], if self.back { -self.turn } else { self.turn });
        add(self.at, mul(q, self.size))
    }

    fn to(self, points: &[V]) -> Vec<V> {
        points.iter().map(|&q| self.one(q)).collect()
    }

    /// 1 where the left of a line stays its left on the page, −1 where the drawing is turned over.
    fn hand(self, sea: Space) -> f64 {
        if self.back == sea.flip { 1.0 } else { -1.0 }
    }
}

// ------------------------------------------------------------------------------------------------------------- flesh

/// A body put together from limbs and masses that have grown into each other.
struct Flesh {
    sea: Space,
    parts: Vec<MultiPolygon>,
    /// Where it joins what is behind it: circles in the pose's space inside which it has no outline and no shade.
    joins: Vec<(V, f64)>,
    /// How broad its shade is, in units.
    deep: f64,
    /// How heavy its outline is.
    weight: f64,
    /// How far apart the strokes over its shade are, if there are any.
    hatch: Option<f64>,
    /// Whether it is on the far side of the creature, and in shade all over.
    far: bool,
}

impl Flesh {
    fn new(sea: Space, deep: f64) -> Flesh {
        Flesh { sea, parts: Vec::new(), joins: Vec::new(), deep, weight: 1.0, hatch: Some(1.5), far: false }
    }

    /// One on the far side.
    fn far(sea: Space) -> Flesh {
        Flesh { far: true, hatch: None, weight: 0.85, ..Flesh::new(sea, 1.5) }
    }

    /// A small thing: a lighter outline and no strokes.
    fn small(sea: Space, deep: f64) -> Flesh {
        Flesh { hatch: None, weight: 0.7, ..Flesh::new(sea, deep) }
    }

    /// A limb through `knots` (across, up, half its thickness), round at both ends.
    fn limb(mut self, knots: &[[f64; 3]]) -> Result<Flesh, HandError> {
        self.parts.push(poly(&self.sea.path(&capsule(&smooth(knots, 11))))?);
        Ok(self)
    }

    /// A smooth closed shape through `points`.
    fn mass(self, points: &[V]) -> Result<Flesh, HandError> {
        self.shape(&rounded(points, 9))
    }

    /// A closed shape with its corners as they are.
    fn shape(mut self, points: &[V]) -> Result<Flesh, HandError> {
        self.parts.push(poly(&self.sea.path(points))?);
        Ok(self)
    }

    fn joined(mut self, at: V, r: f64) -> Flesh {
        self.joins.push((at, r));
        self
    }

    fn drawn(self, rng: &mut Stream) -> Result<Figure, HandError> {
        let sea = self.sea;
        let body = union_all(self.parts)?;
        let joins: Vec<(V, f64)> = self.joins.iter().map(|&(c, r)| (sea.to(c), r * sea.unit)).collect();
        let clear = |region: MultiPolygon| joins.iter().try_fold(region, |left, &(c, r)| combine(&left, &poly(&oval(c, r, 1.0))?, BoolOp::Difference));
        let mut faces = vec![(Tone::Pale, body.clone())];
        let mut lines = contour(&body, self.weight, &joins, 0.8 * sea.unit);
        if self.far {
            faces.push((Tone::Round(1), body.clone()));
        }
        for (depth, share) in [(1, 1.0), (2, 0.66), (3, 0.36)] {
            if self.far && depth == 1 {
                continue;
            }
            let shade = clear(combine(&body, &moved(&body, mul(LIGHT, self.deep * share * sea.unit))?, BoolOp::Difference)?)?;
            if let (2, Some(gap)) = (depth, self.hatch) {
                lines.extend(toned(sea, rng, &shade, gap)?);
            }
            faces.push((Tone::Round(depth), shade));
        }
        Ok(Figure { body: Some(body), faces, lines, pressed: Vec::new() })
    }
}

/// The ring round a limb along `points`, its ends round.
fn capsule(points: &[[f64; 3]]) -> Vec<V> {
    let last = points.len() - 1;
    let at = |i: usize| [points[i][0], points[i][1]];
    let ahead = |i: usize| unit(sub(at((i + 1).min(last)), at(i.saturating_sub(1)))).unwrap_or([0.0, 1.0]);
    let side = |i: usize, s: f64| add(at(i), mul(perp(ahead(i)), s * points[i][2]));
    let cap = |i: usize, from: f64| {
        (1..13).map(move |k| {
            let (s, c) = canon_sin_cos(from + f64::from(k) / 26.0);
            let way = ahead(i);
            add(at(i), mul(add(mul(perp(way), c), mul(way, s)), points[i][2]))
        })
    };
    // Up its one side, round its end, down the other, round its start.
    let mut ring: Vec<V> = (0..=last).map(|i| side(i, 1.0)).collect();
    ring.extend(cap(last, 0.0));
    ring.extend((0..=last).rev().map(|i| side(i, -1.0)));
    ring.extend(cap(0, 0.5));
    ring
}

/// A smooth closed ring through `points`, `k` steps from each to the next.
fn rounded(points: &[V], k: u32) -> Vec<V> {
    let n = points.len();
    let round: Vec<V> = (0..n + 3).map(|i| points[(i + n - 1) % n]).collect();
    let fine = smooth(&round, k);
    fine[k as usize..k as usize * (n + 1)].to_vec()
}

/// The outline of `region` (on the page): its rings, heavier where they face away from the light, broken inside `joins`.
fn contour(region: &MultiPolygon, weight: f64, joins: &[(V, f64)], step: f64) -> Vec<Line> {
    let mut out = Vec::new();
    for ring in region.rings() {
        let corners: Vec<V> = ring.points().iter().map(|&p| v(p)).collect();
        // Close enough together to be broken anywhere.
        let mut points: Vec<V> = Vec::new();
        for (i, &a) in corners.iter().enumerate() {
            let b = corners[(i + 1) % corners.len()];
            let n = (length(sub(b, a)) / step).ceil().clamp(1.0, 400.0) as u32;
            points.extend((0..n).map(|k| lerp(a, b, f64::from(k) / f64::from(n))));
        }
        let n = points.len();
        let twice: f64 = corners.iter().zip(corners.iter().cycle().skip(1)).map(|(a, b)| a[0] * b[1] - a[1] * b[0]).sum();
        // `perp` points out of a ring that runs one way and into one that runs the other; a hole runs against its outside.
        let out_of = if twice > 0.0 { -1.0 } else { 1.0 };
        let hidden = |q: V| joins.iter().any(|&(c, r)| length(sub(q, c)) < r);
        let away = |i: usize| {
            let along = unit(sub(points[(i + 1) % n], points[(i + n - 1) % n])).unwrap_or([1.0, 0.0]);
            -out_of * dot(perp(along), LIGHT)
        };
        // From a place where the line breaks, if there is one, else round and back.
        let start = (0..n).find(|&i| hidden(points[i])).unwrap_or(0);
        let whole = !hidden(points[start]);
        let (mut run, mut heavy): (Vec<V>, Vec<V>) = (Vec::new(), Vec::new());
        for k in 0..=n {
            let i = (start + k) % n;
            let shown = !hidden(points[i]) && (whole || k < n);
            if shown {
                run.push(points[i]);
            }
            if shown && away(i) > 0.3 && k < n {
                heavy.push(points[i]);
            } else {
                if heavy.len() > 4 {
                    out.push(line(std::mem::take(&mut heavy), 1.45 * weight, Nib::Stroke));
                }
                heavy.clear();
            }
            if !shown || k == n {
                if run.len() > 2 {
                    out.push(line(std::mem::take(&mut run), 0.8 * weight, Nib::Edge));
                }
                run.clear();
            }
        }
    }
    out
}

/// `path` with `n` locks of hair along it: each swells out to a tip `long` off the path on its left (`s` = 1) or right, `lean`
/// of that further on, and turns back in to the path.
fn locks(rng: &mut Stream, path: &[V], n: u32, s: f64, long: f64, lean: f64) -> Vec<V> {
    let last = path.len() - 1;
    let at = |t: f64| {
        let x = t.clamp(0.0, 1.0) * last as f64;
        let i = (x as usize).min(last - 1);
        lerp(path[i], path[i + 1], x - i as f64)
    };
    let mut out = vec![path[0]];
    for k in 0..n {
        let share = |t: f64| (f64::from(k) + t) / f64::from(n);
        let (a, b) = (at(share(0.0)), at(share(1.0)));
        let along = unit(sub(b, a)).unwrap_or([1.0, 0.0]);
        let off = mul(perp(along), s);
        let long = long * rng.range(0.75, 1.2);
        let tip = add(b, add(mul(off, long), mul(along, lean * long)));
        let swell = add(at(share(0.55)), mul(off, 0.5 * long));
        out.extend([swell, tip, add(lerp(b, tip, 0.35), mul(along, -0.08 * long)), b]);
    }
    out
}

// ------------------------------------------------------------------------------------------------------- lines and small things

/// A smooth stroke through `points`.
fn mark(sea: Space, points: &[V], weight: f64) -> Line {
    line(sea.path(&smooth(points, 4)), weight, Nib::Stroke)
}

/// A smooth line of texture through `points`.
fn faint(sea: Space, points: &[V], weight: f64) -> Line {
    line(sea.path(&smooth(points, 3)), weight, Nib::Texture)
}

fn only(lines: Vec<Line>) -> Figure {
    Figure { lines, ..Figure::default() }
}

/// A region as dark as the pen, `points` its smooth ring.
fn dark(sea: Space, points: &[V]) -> Result<Figure, HandError> {
    Ok(Figure { faces: vec![(Tone::Black, poly(&sea.path(points))?)], ..Figure::default() })
}

/// A pale shape with a line round it, in shade or not.
fn pane(sea: Space, ring: &[V], weight: f64, shaded: bool) -> Result<Figure, HandError> {
    let ring = sea.path(ring);
    let body = poly(&ring)?;
    let mut faces = vec![(Tone::Pale, body.clone())];
    if shaded {
        faces.push((Tone::Round(1), body.clone()));
    }
    Ok(Figure { body: Some(body), faces, lines: vec![line(closed(&ring), weight, Nib::Edge)], ..Figure::default() })
}

/// The two edges of a brush of hair along `knots` (across, up, half its thickness), its locks standing off both ways; a closed
/// ring.
fn brush(rng: &mut Stream, knots: &[[f64; 3]], n: u32, long: f64, lean: f64) -> Vec<V> {
    let spine = smooth(knots, 6);
    let last = spine.len() - 1;
    let side = |s: f64| -> Vec<V> {
        (0..=last)
            .map(|i| {
                let (a, b) = (spine[i.saturating_sub(1)], spine[(i + 1).min(last)]);
                let along = unit([b[0] - a[0], b[1] - a[1]]).unwrap_or([1.0, 0.0]);
                add([spine[i][0], spine[i][1]], mul([-along[1], along[0]], s * spine[i][2]))
            })
            .collect()
    };
    let (left, right) = (locks(rng, &side(1.0), n, 1.0, long, lean), locks(rng, &side(-1.0), n, -1.0, long, lean));
    left.into_iter().chain(right.into_iter().rev()).collect()
}

/// A rough block of stone, `ring` its corners in order: its middle face stands forward, smaller by `inner`, and the faces round
/// it fall away, dark where they turn from the light. `dim` puts the whole of it in shade.
fn stone(sea: Space, rng: &mut Stream, ring: &[V], inner: f64, dim: bool) -> Result<Figure, HandError> {
    let n = ring.len();
    let ring: Vec<V> = ring.iter().map(|&q| add(q, [rng.range(-0.5, 0.5), rng.range(-0.5, 0.5)])).collect();
    let middle = mul(ring.iter().fold([0.0, 0.0], |a, &b| add(a, b)), 1.0 / n as f64);
    let up: Vec<V> = ring.iter().map(|&q| add(lerp(middle, q, inner * rng.range(0.9, 1.08)), [-0.5, 0.5])).collect();
    // The long edges are chipped.
    let mut rough = Vec::new();
    for (i, &a) in ring.iter().enumerate() {
        let b = ring[(i + 1) % n];
        rough.push(a);
        let long = length(sub(b, a));
        if long > 9.0 {
            let (t, off) = (rng.range(0.3, 0.7), rng.range(-0.55, 0.35));
            let out = unit(sub(lerp(a, b, t), middle)).unwrap_or([0.0, 1.0]);
            rough.extend([add(lerp(a, b, t - 0.06), mul(out, 0.2 * off)), add(lerp(a, b, t + 0.05), mul(out, off))]);
        }
    }
    let body = poly(&sea.path(&rough))?;
    let mut faces = vec![(Tone::Pale, body.clone())];
    if dim {
        faces.push((Tone::Round(1), body.clone()));
    }
    let mut lines = contour(&body, 0.95, &[], 0.8 * sea.unit);
    let (mut dark, mut deep) = (Vec::new(), Vec::new());
    for i in 0..n {
        let j = (i + 1) % n;
        let edge = sub(sea.to(ring[j]), sea.to(ring[i]));
        let away = {
            let out = unit(perp(edge)).unwrap_or([0.0, 0.0]);
            let mid = lerp(sea.to(ring[i]), sea.to(ring[j]), 0.5);
            let out = if dot(out, sub(mid, sea.to(middle))) < 0.0 { mul(out, -1.0) } else { out };
            -dot(out, LIGHT)
        };
        let face = poly(&sea.path(&[ring[i], ring[j], up[j], up[i]]))?;
        if away > 0.25 {
            dark.push(face.clone());
        }
        if away > 0.75 {
            deep.push(face);
        }
        if away > 0.25 || rng.unit() < 0.45 {
            lines.push(line(sea.path(&[up[i], lerp(up[i], up[j], rng.range(0.7, 1.0))]), 0.55, Nib::Stroke));
        }
        if rng.unit() < 0.7 {
            lines.push(line(sea.path(&[ring[i], lerp(ring[i], up[i], rng.range(0.8, 1.05))]), 0.55, Nib::Stroke));
        }
    }
    let (dark, deep) = (combine(&union_all(dark)?, &body, BoolOp::Intersection)?, combine(&union_all(deep)?, &body, BoolOp::Intersection)?);
    lines.extend(toned(sea, rng, &deep, 1.5)?);
    faces.extend([(Tone::Round(1), dark.clone()), (Tone::Round(2), dark), (Tone::Round(3), deep)]);
    Ok(Figure { body: Some(body), faces, lines, pressed: Vec::new() })
}

/// The ground at a creature's feet: broken strokes under each of `feet` (its middle, half its width), and tufts at `tufts`.
fn ground(sea: Space, rng: &mut Stream, feet: &[(V, f64)], tufts: &[V]) -> Figure {
    let mut lines = Vec::new();
    // No stroke runs out of the pose's own space.
    let kept = |x: f64| x.clamp(-2.0, 102.0);
    for &([x, y], half) in feet {
        let (a, b) = (kept(x - half * rng.range(1.0, 1.25)), kept(x + half * rng.range(1.15, 1.45)));
        lines.push(mark(sea, &[[a, y - 0.5], [lerp([a, 0.0], [b, 0.0], 0.5)[0], y - 1.1], [b, y - 0.6]], 0.8));
        let (c, d) = (x - 0.2 * half, kept(x + half * rng.range(1.5, 1.9)));
        lines.push(mark(sea, &[[c, y - 2.3], [(c + d) / 2.0, y - 2.6], [d, y - 2.1]], 0.55));
    }
    for &c in tufts {
        for (turn, long) in [(-0.1, 2.6), (-0.03, 3.6), (0.05, 3.1), (0.12, 2.2)] {
            lines.push(line(sea.path(&[c, add(c, rotate([0.0, long * rng.range(0.85, 1.15)], -turn))]), 0.6, Nib::Stroke));
        }
    }
    only(lines)
}

/// Short strokes of hair at `places`, each running `way` for `long` units and bending with its own weight.
fn hairs(sea: Space, rng: &mut Stream, places: &[V], way: V, long: f64) -> Vec<Line> {
    places
        .iter()
        .map(|&c| {
            let way = mul(rotate(unit(way).unwrap_or([1.0, 0.0]), rng.range(-0.03, 0.03)), long * rng.range(0.8, 1.2));
            faint(sea, &[c, add(add(c, mul(way, 0.5)), [0.0, 0.1 * long]), add(c, way)], 0.55)
        })
        .collect()
}
