//! Decorations for the land: animals, at least one from each part of the world ([`elk`], [`stag`], [`camel`], [`elephant`], [`bear`],
//! [`lion`], [`kangaroo`], [`llama`], [`penguin`]), and six landmarks ([`lighthouse`], [`columns`], [`pyramid`],
//! [`dam`], [`arches`], [`keep`]), each in
//! four poses or shapes by turns, seed after seed.
//!
//! A pose is written in its own space ([`Space`]): a hundred across, the ground at nought and up counted upward. An animal is
//! a [`Beast`]: the legs of its far side behind, in shade, and before them all of its near side joined into one body with one
//! outline round it, so that it is known by its outline alone; then what is drawn on it. It stands on a few blades of grass
//! or strokes of sand, with no ground painted under it.

mod arches;
mod bear;
mod camel;
mod columns;
mod dam;
mod elephant;
mod elk;
mod kangaroo;
mod keep;
mod lighthouse;
mod lion;
mod llama;
mod penguin;
mod pyramid;
mod stone;

use fantasymapcraft_geom::{MultiPolygon, Polygon};

use super::form::{LIGHT, Limb, Space, hoop, oval, shaded, smooth, toned};
use super::{Figure, Line, Nib, Tone, closed, line, poly};
use crate::hand::{HandError, V, add, dot, length, lerp, mul, perp, rotate, sub, union_all, unit, v};
use crate::rng::Stream;

pub(super) use arches::arches;
pub(super) use bear::bear;
pub(super) use camel::camel;
pub(super) use columns::columns;
pub(super) use dam::dam;
pub(super) use elephant::elephant;
pub(super) use elk::{elk, stag};
pub(super) use kangaroo::kangaroo;
pub(super) use keep::keep;
pub(super) use lighthouse::lighthouse;
pub(super) use lion::lion;
pub(super) use llama::llama;
pub(super) use penguin::penguin;
pub(super) use pyramid::pyramid;

/// How many poses each animal and how many shapes each landmark has.
pub(super) const POSES: u32 = 4;

/// The weights of an animal's lines: its outline, that again where it is turned from the light, and what is drawn on it.
const OUTLINE: f64 = 0.5;
const SHADED: f64 = 0.95;
const FINE: f64 = 0.42;

/// `knots` of a limb drawn about its own origin, turned by `turn` (anticlockwise), `size` times as large, at `at`.
fn seated(knots: &[[f64; 3]], at: V, turn: f64, size: f64) -> Vec<[f64; 3]> {
    knots
        .iter()
        .map(|&[x, y, half]| {
            let q = add(at, rotate(mul([x, y], size), turn));
            [q[0], q[1], half * size]
        })
        .collect()
}

/// The same of points.
fn seat(points: &[V], at: V, turn: f64, size: f64) -> Vec<V> {
    points.iter().map(|&q| add(at, rotate(mul(q, size), turn))).collect()
}

/// An animal as it is put together, its points in the pose's space.
struct Beast<'a> {
    at: Space,
    rng: &'a mut Stream,
    far: Vec<MultiPolygon>,
    near: Vec<MultiPolygon>,
    /// Lines on its near side.
    lines: Vec<Line>,
    /// What is drawn over it.
    over: Vec<Figure>,
}

impl<'a> Beast<'a> {
    fn new(at: Space, rng: &'a mut Stream) -> Beast<'a> {
        Beast { at, rng, far: Vec::new(), near: Vec::new(), lines: Vec::new(), over: Vec::new() }
    }

    /// A limb of its near side or its `far` one, through `knots` (across, up, half its thickness).
    fn part(&mut self, far: bool, knots: &[[f64; 3]]) -> Result<(), HandError> {
        let body = self.tube(knots)?;
        if far {
            self.far.push(body)
        } else {
            self.near.push(body)
        }
        Ok(())
    }

    /// The region of a limb, its ends rounded where it is thick: a foot stands level.
    fn tube(&self, knots: &[[f64; 3]]) -> Result<MultiPolygon, HandError> {
        let mut all = vec![Limb::new(self.at, knots, [false, false]).body()?];
        for &[x, y, half] in knots.first().into_iter().chain(knots.last()).filter(|k| k[2] > 2.8) {
            all.push(poly(&oval(self.at.to([x, y]), half * self.at.unit, 1.0))?);
        }
        union_all(all)
    }

    /// A thing laid over it with an outline of its own, of these limbs: an antler, a tusk, a trunk before the breast.
    fn laid(&mut self, limbs: &[Vec<[f64; 3]>], masses: &[&[V]], deep: f64) -> Result<(), HandError> {
        let mut all = limbs.iter().map(|k| self.tube(k)).collect::<Result<Vec<MultiPolygon>, HandError>>()?;
        for points in masses {
            all.push(poly(&self.at.path(&hoop(points, 5)))?);
        }
        let body = whole(self.at, union_all(all)?);
        let faces = shaded(self.at, &body, &body, deep)?;
        let lines = outlined(&body, OUTLINE, SHADED * 0.85);
        self.over.push(Figure { body: Some(body), faces, lines, pressed: Vec::new() });
        Ok(())
    }

    /// A thing laid over it that grows out of it: `points` its whole ring, outlined only from the `from`th of them to the `to`th.
    fn grown(&mut self, points: &[V], [from, to]: [usize; 2], deep: f64) -> Result<(), HandError> {
        let ring = self.at.path(&hoop(points, 5));
        let body = poly(&ring)?;
        let faces = shaded(self.at, &body, &body, deep)?;
        let edge = ring[from * 5..=to * 5].to_vec();
        self.over.push(Figure { body: Some(body), faces, lines: vec![line(edge, 0.7, Nib::Stroke)], pressed: Vec::new() });
        Ok(())
    }

    /// A thing laid over it that is dark all over: a penguin's back, a flipper.
    fn dark(&mut self, points: &[V]) -> Result<(), HandError> {
        let body = poly(&self.at.path(&hoop(points, 5)))?;
        self.over.push(Figure { body: Some(body.clone()), faces: vec![(Tone::Black, body)], ..Figure::default() });
        Ok(())
    }

    /// An eye in a dark head: a pale ring with a dark middle.
    fn glance(&mut self, c: V) -> Result<(), HandError> {
        let at = self.at.to(c);
        let (ball, pupil) = (poly(&oval(at, 1.35 * self.at.unit, 1.0))?, poly(&oval(at, 0.62 * self.at.unit, 1.0))?);
        self.over.push(Figure { body: Some(ball.clone()), faces: vec![(Tone::Pale, ball), (Tone::Black, pupil)], ..Figure::default() });
        Ok(())
    }

    /// A smooth line over what is laid on it.
    fn over_mark(&mut self, points: &[V], weight: f64) {
        let lines = vec![line(self.at.path(&smooth(points, 5)), weight, Nib::Stroke)];
        self.over.push(Figure { lines, ..Figure::default() });
    }

    fn limb(&mut self, knots: &[[f64; 3]]) -> Result<(), HandError> {
        self.part(false, knots)
    }

    fn far_limb(&mut self, knots: &[[f64; 3]]) -> Result<(), HandError> {
        self.part(true, knots)
    }

    /// A rounded mass through `points` and back to the first.
    fn lump(&mut self, far: bool, points: &[V]) -> Result<(), HandError> {
        let body = poly(&self.at.path(&hoop(points, 5)))?;
        if far {
            self.far.push(body)
        } else {
            self.near.push(body)
        }
        Ok(())
    }

    fn mass(&mut self, points: &[V]) -> Result<(), HandError> {
        self.lump(false, points)
    }

    /// A smooth line on it, `weight` times as heavy as the hand's.
    fn mark(&mut self, points: &[V], weight: f64) {
        self.lines.push(line(self.at.path(&smooth(points, 5)), weight, Nib::Stroke));
    }

    /// A dark spot: an eye, a nose.
    fn spot(&mut self, c: V, across: f64, up: f64) -> Result<(), HandError> {
        let face = poly(&oval(self.at.to(c), across * self.at.unit, up / across))?;
        self.over.push(Figure { faces: vec![(Tone::Black, face)], ..Figure::default() });
        Ok(())
    }

    /// Short strokes of hair from each of `roots`, `long` units, falling along `way`.
    fn hair(&mut self, roots: &[V], way: V, long: f64) {
        for &q in roots {
            let q = add(q, [self.rng.range(-0.6, 0.6), self.rng.range(-0.6, 0.6)]);
            let tip = add(q, mul(way, long * self.rng.range(0.75, 1.2)));
            self.lines.push(line(self.at.path(&[q, tip]), 0.36, Nib::Texture));
        }
    }

    /// The whole animal, back to front, its shade `deep` units broad.
    fn done(self, deep: f64) -> Result<Vec<Figure>, HandError> {
        let mut out = Vec::new();
        if !self.far.is_empty() {
            let body = whole(self.at, union_all(self.far)?);
            let lines = outlined(&body, OUTLINE, SHADED * 0.9);
            out.push(Figure { body: Some(body.clone()), faces: vec![(Tone::Pale, body.clone()), (Tone::Round(1), body)], lines, pressed: Vec::new() });
        }
        let body = whole(self.at, union_all(self.near)?);
        let faces = shaded(self.at, &body, &body, deep)?;
        let mut lines = outlined(&body, OUTLINE, SHADED);
        lines.extend(self.lines);
        // Where the shade is broad enough for strokes to be seen in it.
        let seen = |l: &Line| l.path.first().zip(l.path.last()).is_some_and(|(a, b)| length(sub(*b, *a)) > 2.6 * self.at.unit);
        lines.extend(toned(self.at, self.rng, &faces[2].1, 1.9)?.into_iter().filter(seen));
        out.push(Figure { body: Some(body), faces, lines, pressed: Vec::new() });
        out.extend(self.over);
        Ok(out)
    }
}

/// `body` without the pinholes left where its limbs do not quite meet.
fn whole(at: Space, body: MultiPolygon) -> MultiPolygon {
    let least = (30.0 * at.unit * at.unit) as i128;
    MultiPolygon::new(body.polygons().iter().map(|p| {
        let holes = p.holes().iter().filter(|h| MultiPolygon::new([Polygon::new((*h).clone().with_winding(p.outer().winding()), [])]).twice_area() > least);
        Polygon::new(p.outer().clone(), holes.cloned())
    }))
}

/// The lines round `region`: each ring of it once, and once more, heavier, where it is turned from the light.
fn outlined(region: &MultiPolygon, light: f64, dark: f64) -> Vec<Line> {
    let mut out = Vec::new();
    for polygon in region.polygons() {
        let ring: Vec<V> = polygon.outer().points().iter().map(|&p| v(p)).collect();
        let n = ring.len();
        // Which way round it runs, for which way is out.
        let area: f64 = (0..n).map(|i| ring[i][0] * ring[(i + 1) % n][1] - ring[(i + 1) % n][0] * ring[i][1]).sum();
        let side = if area > 0.0 { -1.0 } else { 1.0 };
        let away = |i: usize| dot(mul(perp(unit(sub(ring[(i + 1) % n], ring[i])).unwrap_or([0.0; 2])), side), LIGHT) < -0.35;
        out.push(line(closed(&ring), light, Nib::Edge));
        let mut run: Vec<V> = Vec::new();
        for i in 0..=n {
            if i < n && away(i) {
                if run.is_empty() {
                    run.push(ring[i]);
                }
                run.push(ring[(i + 1) % n]);
            } else if run.len() > 3 {
                out.push(line(std::mem::take(&mut run), dark, Nib::Stroke));
            } else {
                run.clear();
            }
        }
        for hole in polygon.holes() {
            let hole: Vec<V> = hole.points().iter().map(|&p| v(p)).collect();
            out.push(line(closed(&hole), light, Nib::Edge));
        }
    }
    out
}

/// Grass at an animal's feet: a tuft of three blades at each of `places`.
fn grass(at: Space, rng: &mut Stream, places: &[V]) -> Figure {
    let mut lines = Vec::new();
    for &c in places {
        let c = add(c, [rng.range(-1.2, 1.2), rng.range(-0.5, 0.5)]);
        for (turn, long) in [(0.1, 3.6), (0.01, 5.0), (-0.09, 3.8)] {
            let tip = add(c, rotate([0.0, long * rng.range(0.85, 1.15)], turn + rng.range(-0.02, 0.02)));
            lines.push(line(at.path(&[c, tip]), 0.5, Nib::Stroke));
        }
    }
    Figure { lines, ..Figure::default() }
}

/// The ground as a few level strokes, each from and to across at a height: sand, or a bare floor.
fn sand(at: Space, rng: &mut Stream, strokes: &[[f64; 3]]) -> Figure {
    let lines = strokes
        .iter()
        .map(|&[from, to, y]| {
            let dip = rng.range(0.2, 0.7);
            line(at.path(&smooth(&[[from, y], [(from + to) / 2.0, y - dip], [to, y + rng.range(-0.3, 0.3)]], 5)), 0.5, Nib::Stroke)
        })
        .collect();
    Figure { lines, ..Figure::default() }
}

/// An ear like a leaf from `root` to `tip`, `wide` units across.
fn ear(root: V, tip: V, wide: f64) -> [[f64; 3]; 4] {
    [(-0.1, 0.7), (0.35, 1.0), (0.7, 0.75), (1.0, 0.1)].map(|(t, share)| {
        let q = lerp(root, tip, t);
        [q[0], q[1], share * wide / 2.0]
    })
}
