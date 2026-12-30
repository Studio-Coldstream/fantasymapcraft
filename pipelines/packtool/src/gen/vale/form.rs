//! What the monsters at sea ([`super::sea`]) the landmarks and animals on land ([`super::land`])
//! and the creatures of legend ([`super::creatures`]) are put together from: a
//! pose's own space, round limbs, closed bulks shaded along the side away from the light, eyes, hatching, and the thinning of
//! a finished drawing's points.

use fantasymapcraft_base::canon::canon_sin_cos;
use fantasymapcraft_geom::{BoolOp, GridPoint, MultiPolygon};

use super::{Figure, Line, Nib, Room, Tone, closed, line, poly};
use crate::hand::{HandError, V, add, combine, covers, dot, length, lerp, mul, perp, pt, region, rotate, sub, union_all, unit, v};
use crate::rng::Stream;

/// Towards the light on the page: from above and the left, more from above, as on a thing standing in water.
pub(super) const LIGHT: V = [-0.6, -0.8];

/// A pose's own space on the page: a hundred units across, up from the water line, turned to face the other way or not.
#[derive(Clone, Copy)]
pub(super) struct Space {
    pub(super) mid: f64,
    pub(super) water: f64,
    pub(super) unit: f64,
    pub(super) flip: bool,
}

impl Space {
    pub(super) fn new(r: Room, high: f64, flip: bool) -> Space {
        Space { mid: r.mid(), water: r.base, unit: (r.wide() / 100.0).min(r.h / high), flip }
    }

    pub(super) fn to(self, [x, y]: V) -> V {
        let across = (x - 50.0) * self.unit;
        [self.mid + if self.flip { -across } else { across }, self.water - y * self.unit]
    }

    /// The space of a smaller thing in this one, `size` times as large, its middle and its ground at a point of this.
    pub(super) fn within(self, q: V, size: f64) -> Space {
        let [mid, water] = self.to(q);
        Space { mid, water, unit: self.unit * size, flip: self.flip }
    }

    pub(super) fn path(self, points: &[V]) -> Vec<V> {
        points.iter().map(|&q| self.to(q)).collect()
    }

    /// `points` of a thing drawn about its own origin, `size` times as large, turned by `turn` (anticlockwise), at `at`.
    pub(super) fn set(self, points: &[V], at: V, turn: f64, size: f64) -> Vec<V> {
        points.iter().map(|&q| self.to(add(at, rotate(mul(q, size), turn)))).collect()
    }
}

/// A smooth line through `points`, `k` steps from each to the next (Catmull and Rom's spline).
pub(super) fn smooth<const N: usize>(points: &[[f64; N]], k: u32) -> Vec<[f64; N]> {
    let last = points.len().saturating_sub(1);
    let at = |i: usize| points[i.min(last)];
    let mut out = Vec::with_capacity(last * k as usize + 1);
    for i in 0..last {
        let (a, b, c, d) = (at(i.saturating_sub(1)), at(i), at(i + 1), at(i + 2));
        for j in 0..k {
            let t = f64::from(j) / f64::from(k);
            out.push(std::array::from_fn(|n| {
                let (a, b, c, d) = (a[n], b[n], c[n], d[n]);
                b + 0.5 * t * (c - a + t * (2.0 * a - 5.0 * b + 4.0 * c - d + t * (3.0 * (b - c) + d - a)))
            }));
        }
    }
    out.extend(points.last());
    out
}

/// A smooth ring through `points` and back to the first, `k` steps from each to the next.
pub(super) fn hoop(points: &[V], k: u32) -> Vec<V> {
    let (n, k) = (points.len(), k.max(1));
    // The first and the last stretch only lead in and out.
    let round: Vec<V> = (0..n + 3).map(|i| points[(i + n - 1) % n]).collect();
    smooth(&round, k)[k as usize..(n + 1) * k as usize].to_vec()
}

/// `region` moved by `d`.
pub(super) fn moved(region: &MultiPolygon, d: V) -> Result<MultiPolygon, HandError> {
    super::super::pencil::shifted(region, d)
}

/// How far a point of a finished drawing may lie from the edge that is left when it is taken out: a small part of the pen's width.
const SLACK: f64 = 13.0;

/// `part` without the points that hardly bend its edges, for a drawing of so many strokes as these.
pub(crate) fn thinned(part: &MultiPolygon) -> Result<MultiPolygon, HandError> {
    let rings: Vec<Vec<GridPoint>> = part.rings().map(|r| thin(r.points())).filter(|r| r.len() > 2).collect();
    region(&rings)
}

/// The points of a ring that stay (Douglas and Peucker's way): the first, the farthest from it, and between two that stay the
/// farthest from the line through them, while it is farther than [`SLACK`].
fn thin(ring: &[GridPoint]) -> Vec<GridPoint> {
    let n = ring.len();
    let at = |i: usize| v(ring[i % n]);
    let far = |from: usize, to: usize| -> (usize, f64) {
        let (a, b) = (at(from), at(to));
        let along = unit(sub(b, a));
        (from + 1..to)
            .map(|i| {
                let off = sub(at(i), a);
                // Its distance from the stretch between the two, not only from the line through them.
                let away = along.map_or(length(off), |w| length(sub(off, mul(w, dot(off, w).clamp(0.0, length(sub(b, a)))))));
                (i, away)
            })
            .fold((from, 0.0), |best, next| if next.1 > best.1 { next } else { best })
    };
    let (middle, _) = far(0, n);
    let mut keep = vec![false; n];
    keep[0] = true;
    let mut spans = vec![(0, middle), (middle, n)];
    while let Some((from, to)) = spans.pop() {
        keep[from % n] = true;
        if to > from + 1 {
            let (i, away) = far(from, to);
            if away > SLACK {
                spans.extend([(from, i), (i, to)]);
            }
        }
    }
    ring.iter().zip(keep).filter(|(_, k)| *k).map(|(p, _)| *p).collect()
}

// ------------------------------------------------------------------------------------------------------------- limbs

/// A round limb on the page: a line, how thick it is on either side of it, and which way its left lies.
pub(super) struct Limb {
    pub(super) mid: Vec<V>,
    half: Vec<f64>,
    side: Vec<V>,
    /// Whether its first and its last end stand in water, which rounds them off.
    wet: [bool; 2],
    unit: f64,
}

impl Limb {
    /// The limb through `knots` (across, up, half its thickness), smooth.
    pub(super) fn new(sea: Space, knots: &[[f64; 3]], wet: [bool; 2]) -> Limb {
        Limb::along(sea, &smooth(knots, 9), wet)
    }

    /// The limb along `points`, close together.
    pub(super) fn along(sea: Space, points: &[[f64; 3]], wet: [bool; 2]) -> Limb {
        let mid: Vec<V> = points.iter().map(|k| sea.to([k[0], k[1]])).collect();
        let last = mid.len().saturating_sub(1);
        let turn = if sea.flip { 1.0 } else { -1.0 };
        let side = (0..mid.len()).map(|i| mul(perp(unit(sub(mid[(i + 1).min(last)], mid[i.saturating_sub(1)])).unwrap_or([0.0, -1.0])), turn)).collect();
        Limb { mid, half: points.iter().map(|k| k[2] * sea.unit).collect(), side, wet, unit: sea.unit }
    }

    /// An arm from `from` that grows `long`, its heading at even steps along it given by `turns` (from straight up, clockwise,
    /// in turns), tapering from `thick` to a point; the last turns wind it up.
    pub(super) fn arm(sea: Space, from: V, long: f64, thick: f64, turns: &[f64], wet: bool) -> Limb {
        let steps = 64;
        let headings: Vec<[f64; 1]> = turns.iter().map(|&t| [t]).collect();
        let fine = smooth(&headings, 24);
        let mut points = Vec::with_capacity(steps + 1);
        let mut q = from;
        for i in 0..=steps {
            let t = i as f64 / steps as f64;
            points.push([q[0], q[1], (thick * (1.0 - t) * (1.0 - 0.25 * t)).max(0.055 * thick)]);
            let h = fine[((fine.len() - 1) as f64 * t) as usize][0];
            // Shorter steps to its tip, so that it winds up tighter.
            let (s, c) = canon_sin_cos(h);
            q = add(q, mul([s, c], long / steps as f64 * (1.35 - 0.7 * t)));
        }
        Limb::along(sea, &points, [wet, false])
    }

    pub(super) fn last(&self) -> usize {
        self.mid.len() - 1
    }

    /// The place `share` of the way along.
    pub(super) fn index(&self, share: f64) -> usize {
        ((self.last() as f64 * share).round() as usize).min(self.last())
    }

    /// The point beside the `i`th of its line, `u` of its thickness to the left.
    pub(super) fn at(&self, i: usize, u: f64) -> V {
        add(self.mid[i], mul(self.side[i], self.half[i] * u))
    }

    /// Which way it runs at `i`.
    pub(super) fn ahead(&self, i: usize) -> V {
        unit(sub(self.mid[(i + 1).min(self.last())], self.mid[i.saturating_sub(1)])).unwrap_or([0.0, -1.0])
    }

    /// How far its side `s` at `i` faces away from the light: 0 in light, 1 right away.
    pub(super) fn dark(&self, i: usize, s: f64) -> f64 {
        (-s * dot(self.side[i], LIGHT)).max(0.0)
    }

    pub(super) fn edge(&self, u: f64) -> Vec<V> {
        (0..=self.last()).map(|i| self.at(i, u)).collect()
    }

    /// The end at `i`, from the left side to the right, bowed as a round thing meets the water.
    pub(super) fn mouth(&self, i: usize) -> Vec<V> {
        (0..=8).map(|k| 1.0 - f64::from(k) / 4.0).map(|u| add(self.at(i, u), [0.0, 0.34 * self.half[i] * (1.0 - u * u)])).collect()
    }

    pub(super) fn body(&self) -> Result<MultiPolygon, HandError> {
        let mut ring = self.edge(1.0);
        if self.wet[1] {
            ring.extend(self.mouth(self.last()));
        }
        ring.extend(self.edge(-1.0).into_iter().rev());
        if self.wet[0] {
            ring.extend(self.mouth(0).into_iter().rev());
        }
        poly(&ring)
    }

    /// Its shade: a strip along each side as wide as that side faces away, in three depths.
    pub(super) fn shade(&self, body: &MultiPolygon) -> Result<Vec<(Tone, MultiPolygon)>, HandError> {
        let mut out = Vec::new();
        for (depth, reach) in [(1, 1.0), (2, 0.68), (3, 0.38)] {
            let strips = [1.0, -1.0].map(|s| {
                // On below the water line at a wet end, for the body is rounded off there.
                let below = |i: usize, q: V| [q[0], q[1] + 0.5 * self.half[i]];
                let run = |at: &dyn Fn(usize) -> V| -> Vec<V> {
                    let wet = |end: usize, i: usize| self.wet[end].then(|| below(i, at(i)));
                    wet(0, 0).into_iter().chain((0..=self.last()).map(at)).chain(wet(1, self.last())).collect()
                };
                let (outer, inner) = (run(&|i| self.at(i, s * 1.02)), run(&|i| self.at(i, s * (1.0 - reach * self.dark(i, s)))));
                poly(&outer.into_iter().chain(inner.into_iter().rev()).collect::<Vec<V>>())
            });
            let [a, b] = strips;
            out.push((Tone::Round(depth), combine(&union_all([a?, b?])?, body, BoolOp::Intersection)?));
        }
        Ok(out)
    }

    /// Its two edges, the one away from the light heavier.
    pub(super) fn outline(&self, weight: f64) -> Vec<Line> {
        let mut out = Vec::new();
        for s in [1.0, -1.0] {
            let edge = self.edge(s);
            let mut run: Vec<V> = Vec::new();
            for (i, &q) in edge.iter().enumerate() {
                if self.dark(i, s) > 0.35 {
                    run.push(q);
                }
                if (self.dark(i, s) <= 0.35 || i == self.last()) && run.len() > 3 {
                    out.push(line(std::mem::take(&mut run), 1.35 * weight, Nib::Stroke));
                } else if self.dark(i, s) <= 0.35 {
                    run.clear();
                }
            }
            out.push(line(edge, 0.72 * weight, Nib::Edge));
        }
        out
    }

    /// Strokes across it on the side away from the light, `gap` units apart, following its roundness.
    pub(super) fn hatched(&self, rng: &mut Stream, gap: f64, from: f64, to: f64) -> Vec<Line> {
        let mut out = Vec::new();
        let (mut walked, mut next) = (0.0, gap * 0.5 * self.unit);
        for i in self.index(from).max(1)..self.index(to) {
            walked += length(sub(self.mid[i], self.mid[i - 1]));
            if walked < next {
                continue;
            }
            next += gap * self.unit * rng.range(0.8, 1.2);
            for s in [1.0, -1.0] {
                let dark = self.dark(i, s);
                if dark < 0.3 || self.half[i] < 0.7 * self.unit {
                    continue;
                }
                let reach = (1.18 * dark + rng.range(-0.12, 0.1)).min(1.5);
                let bow = 0.3 * self.half[i];
                let ahead = self.ahead(i);
                let path = (0..=4).map(|k| 0.98 - reach * f64::from(k) / 4.0).map(|u| add(self.at(i, s * u), mul(ahead, bow * (1.0 - u * u)))).collect();
                out.push(line(path, 0.42, Nib::Texture));
            }
        }
        out
    }

    /// Scales in rows along it between `lo` and `hi` of its thickness, `gap` units apart, here and there one left out.
    pub(super) fn scaled(&self, rng: &mut Stream, gap: f64, [lo, hi]: [f64; 2], [from, to]: [f64; 2]) -> Vec<Line> {
        let mut out = Vec::new();
        let (mut walked, mut next, mut row) = (0.0, 0.0, 0);
        for i in self.index(from).max(1)..self.index(to) {
            walked += length(sub(self.mid[i], self.mid[i - 1]));
            if walked < next {
                continue;
            }
            next += gap * self.unit;
            row += 1;
            let n = ((self.half[i] * (hi - lo) / (gap * self.unit)).round() as u32).clamp(1, 4);
            for k in 0..n {
                let u = lo + (hi - lo) * (f64::from(k) + if row % 2 == 0 { 0.25 } else { 0.75 }) / f64::from(n);
                if rng.unit() < 0.22 {
                    continue;
                }
                let (c, ahead) = (self.at(i, u), self.ahead(i));
                let r = 0.34 * gap * self.unit;
                let across = mul(self.side[i], r * (1.0 - 0.4 * u * u));
                let path = [-1.0, -0.6, 0.0, 0.6, 1.0].iter().map(|&t| add(add(c, mul(across, t)), mul(ahead, r * (1.0 - t * t)))).collect();
                out.push(line(path, 0.42, Nib::Texture));
            }
        }
        out
    }

    /// Suckers down its side `s` between two shares of its length, each a pale cup with a dark middle, smaller as it thins.
    pub(super) fn suckers(&self, s: f64, [from, to]: [f64; 2]) -> Result<Figure, HandError> {
        let (mut cups, mut dots, mut lines) = (Vec::new(), Vec::new(), Vec::new());
        let (mut walked, mut next) = (0.0, 0.0);
        for i in self.index(from).max(1)..self.index(to) {
            walked += length(sub(self.mid[i], self.mid[i - 1]));
            let r = 0.4 * self.half[i];
            if walked < next || r < 0.68 * self.unit {
                continue;
            }
            next = walked + 2.35 * r;
            let c = self.at(i, s * 0.62);
            let cup: Vec<V> = (0..12)
                .map(|k| canon_sin_cos(f64::from(k) / 12.0))
                .map(|(sin, cos)| add(c, add(mul(self.ahead(i), r * cos), mul(self.side[i], 0.82 * r * sin))))
                .collect();
            cups.push(poly(&cup)?);
            lines.push(line(closed(&cup), 0.55, Nib::Edge));
            if r > 0.8 * self.unit {
                let dot = [[1.0, 0.0], [0.7, 0.7], [0.0, 1.0], [-0.7, 0.7], [-1.0, 0.0], [-0.7, -0.7], [0.0, -1.0], [0.7, -0.7]];
                dots.push(poly(&dot.map(|d| add(c, mul(d, 0.38 * r))))?);
            }
        }
        let cups = union_all(cups)?;
        Ok(Figure { body: Some(cups.clone()), faces: vec![(Tone::Pale, cups), (Tone::Black, union_all(dots)?)], lines, pressed: Vec::new() })
    }

    /// It whole: body, shade, outline, and hatching `gap` units apart.
    pub(super) fn drawn(&self, rng: &mut Stream, weight: f64, gap: f64) -> Result<Figure, HandError> {
        let body = self.body()?;
        let mut faces = vec![(Tone::Pale, body.clone())];
        faces.extend(self.shade(&body)?);
        let mut lines = self.outline(weight);
        lines.extend(self.hatched(rng, gap, 0.02, 0.97));
        Ok(Figure { body: Some(body), faces, lines, pressed: Vec::new() })
    }

    /// Spines or a torn fin along its side `s` between two shares of its length, `n` of them, `high` units at their highest,
    /// leaning towards its start.
    pub(super) fn spines(&self, rng: &mut Stream, s: f64, [from, to]: [f64; 2], n: u32, high: f64) -> Result<Figure, HandError> {
        let mut faces = Vec::new();
        let mut lines = Vec::new();
        for k in 0..n {
            let share = |t: f64| self.index(from + (to - from) * (f64::from(k) + t) / f64::from(n));
            let (a, b) = (share(0.0), share(1.06));
            let along = f64::from(k) / f64::from(n.max(2) - 1);
            let tall = high * self.unit * (1.0 - 0.62 * (2.0 * along - 0.8) * (2.0 * along - 0.8)).max(0.3) * rng.range(0.88, 1.1);
            let (p, q) = (self.at(a, s * 0.8), self.at(b, s * 0.8));
            let tip = add(add(lerp(p, q, 0.1), mul(self.side[a], s * (tall + 0.2 * self.half[a]))), mul(self.ahead(a), -0.25 * tall));
            let back = add(lerp(tip, q, 0.5), mul(self.side[b], -s * 0.16 * tall));
            let front = add(lerp(p, tip, 0.5), mul(self.ahead(a), -0.12 * tall));
            let ring = smooth(&[p, front, tip], 4).into_iter().chain(smooth(&[tip, back, q], 4)).collect::<Vec<V>>();
            faces.push(poly(&ring)?);
            lines.push(line(ring, 0.62, Nib::Edge));
            lines.push(line(vec![lerp(p, q, 0.45), lerp(lerp(p, q, 0.35), tip, 0.6)], 0.4, Nib::Texture));
        }
        let all = union_all(faces)?;
        Ok(Figure { body: Some(all.clone()), faces: vec![(Tone::Pale, all.clone()), (Tone::Round(1), all)], lines, pressed: Vec::new() })
    }
}

// ------------------------------------------------------------------------------------------------------------- bulks

/// Where a body from `first` to `last` across meets the water on its near side: back from `last` to `first`, `dip` units lower
/// in the middle.
pub(super) fn sunk(last: V, first: V, dip: f64) -> Vec<V> {
    (1..12).map(|k| f64::from(k) / 12.0).map(|t| add(lerp(last, first, t), [0.0, -4.0 * dip * t * (1.0 - t)])).collect()
}

/// A closed shape on the page, pale, with a crescent of shade away from the light `deep` units broad.
pub(super) fn bulk(sea: Space, ring: &[V], deep: f64) -> Result<(MultiPolygon, Vec<(Tone, MultiPolygon)>), HandError> {
    round(sea, ring, ring, deep)
}

/// [`bulk`], its shade that of `hull`: the shape as it goes on under the water and across an open mouth, whose edges are not
/// turned away from the light.
pub(super) fn round(sea: Space, ring: &[V], hull: &[V], deep: f64) -> Result<(MultiPolygon, Vec<(Tone, MultiPolygon)>), HandError> {
    let (body, hull) = (poly(ring)?, poly(hull)?);
    let faces = shaded(sea, &body, &hull, deep)?;
    Ok((body, faces))
}

/// The faces of `body`: pale, with crescents of the shade of `hull` in three depths.
pub(super) fn shaded(sea: Space, body: &MultiPolygon, hull: &MultiPolygon, deep: f64) -> Result<Vec<(Tone, MultiPolygon)>, HandError> {
    let mut faces = vec![(Tone::Pale, body.clone())];
    for (depth, share) in [(1, 1.0), (2, 0.66), (3, 0.36)] {
        let lit = moved(hull, mul(LIGHT, deep * share * sea.unit))?;
        faces.push((Tone::Round(depth), combine(body, &lit, BoolOp::Difference)?));
    }
    Ok(faces)
}

/// Slanting strokes `gap` units apart where `region` lies, as an engraver darkens a side.
pub(super) fn toned(sea: Space, rng: &mut Stream, region: &MultiPolygon, gap: f64) -> Result<Vec<Line>, HandError> {
    let Some(b) = region.bounds() else { return Ok(Vec::new()) };
    let (lo, hi) = (v(b.min()), v(b.max()));
    // Up to the right, a little less steep than half way.
    let (along, step) = ([0.8, -0.6], 0.42 * sea.unit);
    let across = perp(along);
    let corners = [lo, [hi[0], lo[1]], hi, [lo[0], hi[1]]];
    let ends = |way: V| corners.iter().map(|&q| dot(q, way)).fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), x| (a.min(x), b.max(x)));
    let ((from, to), (near, far)) = (ends(across), ends(along));
    let mut out = Vec::new();
    let mut at = from + 0.5 * gap * sea.unit;
    while at < to {
        let mut run: Vec<V> = Vec::new();
        let n = ((far - near) / step).ceil() as u32;
        for k in 0..=n {
            let q = add(mul(across, at), mul(along, near + step * f64::from(k)));
            let inside = k < n && covers(region, pt(q)?);
            if inside {
                run.push(q);
            } else if let [first, .., last] = run[..] {
                if run.len() > 3 {
                    out.push(line(vec![first, lerp(first, last, rng.range(0.86, 1.0))], 0.42, Nib::Texture));
                }
                run.clear();
            } else {
                run.clear();
            }
        }
        at += gap * sea.unit * rng.range(0.85, 1.15);
    }
    Ok(out)
}

/// A circle on the page, or an oval `flat` times as high as wide.
pub(super) fn oval(c: V, r: f64, flat: f64) -> Vec<V> {
    (0..20).map(|k| canon_sin_cos(f64::from(k) / 20.0)).map(|(s, co)| add(c, [r * co, r * flat * s])).collect()
}

/// An eye at `c` on the page, `r` across its half, looking `towards`: a pale ball in its ring, a dark pupil with a glint.
pub(super) fn eye(c: V, r: f64, towards: V) -> Result<Figure, HandError> {
    let ball = oval(c, r, 0.92);
    let at = add(c, mul(towards, 0.2 * r));
    let pupil = poly(&oval(at, 0.56 * r, 1.0))?;
    let glint = poly(&oval(add(at, [-0.2 * r, -0.22 * r]), 0.17 * r, 1.0))?;
    let body = poly(&ball)?;
    Ok(Figure {
        body: Some(body.clone()),
        faces: vec![(Tone::Pale, body), (Tone::Black, combine(&pupil, &glint, BoolOp::Difference)?)],
        lines: vec![line(closed(&ball), 0.8, Nib::Edge)],
        pressed: Vec::new(),
    })
}

/// Teeth along `gum` (page points, close together), `n` of them, `long` units, on its left or right (`s`), each bent a little.
pub(super) fn teeth(sea: Space, rng: &mut Stream, gum: &[V], n: u32, long: f64, s: f64) -> Result<Figure, HandError> {
    let last = gum.len().saturating_sub(1);
    let at = |t: f64| {
        let x = (t * last as f64).clamp(0.0, last as f64);
        let i = (x as usize).min(last.saturating_sub(1));
        lerp(gum[i], gum[(i + 1).min(last)], x - i as f64)
    };
    let mut faces = Vec::new();
    let mut lines = Vec::new();
    for k in 0..n {
        let (a, b) = (at((f64::from(k) + 0.08) / f64::from(n)), at((f64::from(k) + 0.92) / f64::from(n)));
        let out = mul(perp(unit(sub(b, a)).unwrap_or([1.0, 0.0])), s);
        // Shorter towards either end of the row.
        let end = (f64::from(k) + 0.5) / f64::from(n);
        let tall = long * sea.unit * (0.62 + 1.52 * end * (1.0 - end)) * rng.range(0.78, 1.1) * if k % 3 == 1 { 1.2 } else { 0.95 };
        let tip = add(lerp(a, b, 0.5), mul(out, tall));
        let ring = [a, tip, b];
        faces.push(poly(&ring)?);
        lines.push(line(vec![a, tip, b], 0.5, Nib::Edge));
    }
    let all = union_all(faces)?;
    Ok(Figure { body: Some(all.clone()), faces: vec![(Tone::Pale, all)], lines, pressed: Vec::new() })
}
