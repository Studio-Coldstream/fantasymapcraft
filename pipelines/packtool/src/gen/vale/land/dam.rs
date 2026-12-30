//! A dam: a wall of dressed stone across a valley from rock to rock, seen from below it and a little above, the lake's ripples behind
//! it and its water running out before it. Bowed towards the lake with three sluices; straight, on buttresses, water over its
//! middle; between two square towers with one great gate; and stepped, the water falling from step to step.

use super::super::form::{Space, smooth};
use super::super::{Figure, Nib, Room, Tone, line, poly};
use super::stone::{battlement, block, opening, rock};
use super::{FINE, POSES};
use crate::hand::{HandError, V, lerp};
use crate::rng::Stream;

/// The wall between its two ends: how high on the page its foot and its top's near edge lie at the ends, how much higher in the middle, and
/// how broad its walk is.
#[derive(Clone, Copy)]
struct Wall {
    x: V,
    foot: f64,
    top: f64,
    bow: f64,
    deep: f64,
}

impl Wall {
    /// The point `t` of the way along, `up` of the way from its foot to its walk.
    fn at(self, t: f64, up: f64) -> V {
        let bow = self.bow * 4.0 * t * (1.0 - t);
        [self.x[0] + (self.x[1] - self.x[0]) * t, self.foot + 0.75 * bow + (self.top + 0.25 * bow - self.foot) * up]
    }

    fn run(self, [from, to]: V, up: f64) -> Vec<V> {
        (0..=12).map(|k| from + (to - from) * f64::from(k) / 12.0).map(|t| self.at(t, up)).collect()
    }

    /// Its walk, its parapets and its face.
    fn drawn(self, at: Space, rng: &mut Stream) -> Result<Vec<Figure>, HandError> {
        let raised = |by: f64| self.run([0.0, 1.0], 1.0).into_iter().map(|q| [q[0], q[1] + by]).collect::<Vec<V>>();
        let band = |low: Vec<V>, high: Vec<V>| low.into_iter().chain(high.into_iter().rev()).collect::<Vec<V>>();
        let mut out = vec![
            // The far parapet, the walk and the near one.
            block(at, &band(raised(self.deep), raised(self.deep + 2.6)), None, None)?,
            block(at, &band(raised(0.0), raised(self.deep)), None, None)?,
            block(at, &band(self.run([0.0, 1.0], 0.0), raised(1.8)), None, None)?,
        ];
        let mut lines = vec![line(at.path(&self.run([0.0, 1.0], 0.93)), FINE, Nib::Edge)];
        // Courses here and there.
        for k in 0..16 {
            let (t, up) = (rng.range(0.03, 0.93), 0.1 + 0.8 * (f64::from(k % 6) + 0.5) / 6.0);
            lines.push(line(at.path(&[self.at(t, up), self.at(t + rng.range(0.035, 0.07), up)]), 0.34, Nib::Texture));
        }
        out.push(Figure { lines, ..Figure::default() });
        Ok(out)
    }

    /// A buttress against it at `t`, `wide` units broad, its right side dark.
    fn buttress(self, at: Space, t: f64, wide: f64) -> Result<Vec<Figure>, HandError> {
        let ([x, low], [_, high]) = (self.at(t, 0.0), self.at(t, 0.8));
        let (w, foot) = (wide / 2.0, low - 2.4);
        let front = [[x - w, foot], [x - 0.8 * w, high - 2.0], [x + 0.8 * w, high - 2.0], [x + w, foot]];
        let side = [[x + w, foot], [x + 0.8 * w, high - 2.0], [x + 1.2 * w, high + 1.0], [x + 1.7 * w, low]];
        let cap = [[x - 0.8 * w, high - 2.0], [x - 0.3 * w, high + 1.0], [x + 1.2 * w, high + 1.0], [x + 0.8 * w, high - 2.0]];
        Ok(vec![block(at, &side, Some(Tone::Dark), None)?, block(at, &cap, None, None)?, block(at, &front, None, None)?])
    }
}

/// Water falling from a row of points at the top to one at the bottom, pale, in strokes.
fn fall(at: Space, rng: &mut Stream, [a, b]: [V; 2], [c, d]: [V; 2]) -> Result<Figure, HandError> {
    let body = poly(&at.path(&[a, b, d, c]))?;
    let n = ((b[0] - a[0]) / 1.5).round().max(2.0) as u32;
    let mut lines = vec![line(at.path(&[a, c]), 0.4, Nib::Stroke), line(at.path(&[b, d]), 0.4, Nib::Stroke)];
    for k in 1..n {
        let t = (f64::from(k) + rng.range(-0.2, 0.2)) / f64::from(n);
        let (p, q) = (lerp(a, b, t), lerp(c, d, t));
        lines.push(line(at.path(&[lerp(p, q, rng.range(0.04, 0.2)), lerp(p, q, rng.range(0.72, 0.98))]), 0.34, Nib::Stroke));
    }
    Ok(Figure { body: Some(body.clone()), faces: vec![(Tone::Pale, body)], lines, pressed: Vec::new() })
}

/// Water at rest: level strokes, each from, to and how high.
fn still(at: Space, rng: &mut Stream, strokes: &[[f64; 3]]) -> Figure {
    let lines = strokes
        .iter()
        .map(|&[a, b, y]| [a + rng.range(-1.5, 1.5), b + rng.range(-1.5, 1.5), y])
        .map(|[a, b, y]| line(at.path(&[[a, y], [(a + b) / 2.0, y - 0.25], [b, y]]), 0.4, Nib::Stroke))
        .collect();
    Figure { lines, ..Figure::default() }
}

/// Foam where a fall ends: small arcs in a row from `x0` to `x1`.
fn foam(at: Space, [x0, x1]: V, y: f64) -> Figure {
    let n = ((x1 - x0) / 3.4).round().max(1.0) as u32;
    let step = (x1 - x0) / f64::from(n);
    let lines = (0..n)
        .map(|k| x0 + step * f64::from(k))
        .map(|x| line(at.path(&smooth(&[[x, y - 0.5], [x + 0.5 * step, y + 1.2], [x + step, y - 0.5]], 4)), 0.42, Nib::Stroke))
        .collect();
    Figure { lines, ..Figure::default() }
}

/// How much of their breadth and their height the valley's sides have in each shape.
const SIDES: [V; POSES as usize] = [[1.0, 1.0], [0.78, 0.84], [1.04, 0.8], [0.88, 1.08]];

/// The valley's two sides past the wall, and in front of its ends.
const FAR: [&[V]; 2] = [
    &[[0.0, 26.0], [2.0, 40.0], [7.0, 45.0], [11.0, 54.0], [17.0, 56.0], [22.0, 48.0], [27.0, 45.0], [29.0, 34.0], [22.0, 24.0]],
    &[[72.0, 34.0], [75.0, 46.0], [80.0, 49.0], [84.0, 57.0], [90.0, 53.0], [94.0, 43.0], [99.0, 38.0], [100.0, 25.0], [80.0, 24.0]],
];
const NEAR: [&[V]; 2] = [
    &[[0.0, 2.0], [1.0, 18.0], [5.0, 28.0], [11.0, 33.0], [16.0, 35.0], [20.0, 27.0], [21.0, 17.0], [27.0, 10.0], [30.0, 2.0], [16.0, 0.0]],
    &[[71.0, 2.0], [74.0, 11.0], [80.0, 16.0], [81.0, 27.0], [86.0, 34.0], [92.0, 31.0], [97.0, 24.0], [99.0, 14.0], [100.0, 1.0], [84.0, 0.0]],
];

/// The dam in its `shape` (0 to [`POSES`] − 1).
pub(in super::super) fn dam(rng: &mut Stream, r: Room, shape: u32) -> Result<Vec<Figure>, HandError> {
    let shape = shape % POSES;
    let at = Space::new(r, 60.0, shape == 3);
    let [broad, tall] = SIDES[shape as usize];
    let place = |q: V| [if q[0] < 50.0 { q[0] * broad } else { 100.0 - (100.0 - q[0]) * broad }, q[1] * tall];
    let sway = |rng: &mut Stream, ring: &[V]| {
        ring.iter().map(|&q| place([q[0], q[1] + rng.range(-1.0, 1.0) * if q[1] > 4.0 { 1.0 } else { 0.0 }])).collect::<Vec<V>>()
    };
    let cracks = |of: &[&[V]]| -> Vec<Vec<V>> { of.iter().map(|c| c.iter().map(|&q| place(q)).collect()).collect() };
    let stone = |ring: &[V], of: &[&[V]]| {
        let of = cracks(of);
        rock(at, ring, &of.iter().map(Vec::as_slice).collect::<Vec<&[V]>>())
    };
    let mut out = Vec::new();
    let (left, right) = (sway(rng, FAR[0]), sway(rng, FAR[1]));
    // The lake: its far shore, and level strokes on it.
    let shore = 53.0 * tall.min(1.0);
    out.push(still(at, rng, &[[24.0, 78.0, shore], [38.0, 60.0, shore - 3.0], [56.0, 74.0, shore - 5.4], [27.0, 41.0, shore - 6.6]]));
    out.push(stone(&left, &[&[[11.0, 53.0], [13.0, 45.0], [9.0, 37.0]], &[[22.0, 47.0], [20.0, 40.0]]])?);
    out.push(stone(&right, &[&[[84.0, 56.0], [81.0, 47.0], [84.0, 39.0]], &[[94.0, 42.0], [91.0, 35.0]]])?);
    match shape {
        0 => {
            let wall = Wall { x: [12.0, 88.0], foot: 7.0, top: 32.0, bow: 7.0, deep: 4.0 };
            out.extend(wall.drawn(at, rng)?);
            for t in [0.34, 0.5, 0.66] {
                let [x, y] = wall.at(t, 0.05);
                out.push(opening(at, [x, y + 3.0], 3.0, 9.0)?);
                out.push(fall(at, rng, [[x - 2.0, y + 6.6], [x + 2.0, y + 6.6]], [[x - 3.2, y - 2.6], [x + 3.2, y - 2.6]])?);
                out.push(foam(at, [x - 4.0, x + 4.0], y - 3.2));
            }
        }
        1 => {
            let wall = Wall { x: [12.0, 88.0], foot: 9.0, top: 35.0, bow: 0.0, deep: 4.0 };
            out.extend(wall.drawn(at, rng)?);
            // The water runs over a dip in the middle.
            let lip = wall.at(0.5, 1.0)[1];
            out.push(fall(at, rng, [[43.0, lip + 4.0], [57.0, lip + 4.0]], [[42.0, 6.6], [58.0, 6.6]])?);
            out.push(Figure {
                lines: vec![
                    line(at.path(&[[42.6, lip + 7.0], [42.6, lip - 0.4]]), 0.6, Nib::Edge),
                    line(at.path(&[[57.4, lip + 7.0], [57.4, lip - 0.4]]), 0.6, Nib::Edge),
                ],
                ..Figure::default()
            });
            for t in [0.17, 0.355, 0.645, 0.83] {
                out.extend(wall.buttress(at, t, 5.6)?);
            }
            out.push(foam(at, [40.0, 60.0], 5.6));
        }
        2 => {
            let wall = Wall { x: [12.0, 88.0], foot: 7.0, top: 30.0, bow: 2.0, deep: 4.0 };
            out.extend(wall.drawn(at, rng)?);
            for x in [27.0, 73.0] {
                let (w, top) = (6.4, 46.0);
                out.push(block(at, &[[x - w, 5.0], [x - w, top], [x + w, top], [x + w, 5.0]], None, Some([[x + 0.36 * w, 4.0], [x + 0.36 * w, top]]))?);
                out.push(battlement(at, [x - 1.12 * w, x + 1.12 * w], top, 3)?);
                out.push(opening(at, [x - 1.0, 33.0], 1.5, 6.0)?);
                out.push(opening(at, [x - 1.0, 17.0], 1.3, 5.0)?);
            }
            // The gate's arch of cut stones, its water in a tongue.
            let arch = |half: f64, high: f64| {
                [
                    vec![[50.0 - half, 7.0]],
                    smooth(
                        &[
                            [50.0 - half, 0.6 * high],
                            [50.0 - 0.7 * half, 0.88 * high],
                            [50.0, high],
                            [50.0 + 0.7 * half, 0.88 * high],
                            [50.0 + half, 0.6 * high],
                        ],
                        4,
                    ),
                    vec![[50.0 + half, 7.0]],
                ]
                .concat()
            };
            out.push(block(at, &arch(9.6, 26.0), None, None)?);
            out.push(Figure { faces: vec![(Tone::Black, poly(&at.path(&arch(7.2, 23.4)))?)], ..Figure::default() });
            out.push(fall(at, rng, [[44.4, 12.0], [55.6, 12.0]], [[41.0, 3.0], [59.0, 3.0]])?);
            out.push(foam(at, [40.0, 60.0], 2.4));
        }
        _ => {
            // Four steps, each lower one nearer.
            let step = |k: f64| Wall { x: [12.0 + 1.2 * k, 88.0 - 1.2 * k], foot: 26.0 - 7.0 * k, top: 33.0 - 7.0 * k, bow: 3.0, deep: 3.4 };
            for k in 0..4 {
                let wall = step(f64::from(k));
                let raised = |by: f64| wall.run([0.0, 1.0], 1.0).into_iter().map(|q| [q[0], q[1] + by]).collect::<Vec<V>>();
                let walk: Vec<V> = raised(0.0).into_iter().chain(raised(wall.deep).into_iter().rev()).collect();
                let face: Vec<V> = wall.run([0.0, 1.0], -0.3).into_iter().chain(raised(0.0).into_iter().rev()).collect();
                if k == 0 {
                    let far: Vec<V> = raised(wall.deep).into_iter().chain(raised(wall.deep + 2.6).into_iter().rev()).collect();
                    out.push(block(at, &far, None, None)?);
                }
                out.push(block(at, &walk, None, None)?);
                out.push(block(at, &face, Some(Tone::Dark), None)?);
                let mut lines = Vec::new();
                for _ in 0..5 {
                    let t = rng.range(0.04, 0.9);
                    lines.push(line(at.path(&[wall.at(t, 0.5), wall.at(t + rng.range(0.03, 0.06), 0.5)]), 0.34, Nib::Texture));
                }
                out.push(Figure { lines, ..Figure::default() });
                let (a, b) = (0.41 - 0.012 * f64::from(k), 0.59 + 0.012 * f64::from(k));
                let ([x0, y0], [x1, _], [_, low]) = (wall.at(a, 1.0), wall.at(b, 1.0), wall.at(0.5, -0.15));
                out.push(fall(at, rng, [[x0, y0 + 2.6], [x1, y0 + 2.6]], [[x0 - 0.8, low], [x1 + 0.8, low]])?);
                out.push(foam(at, [x0 - 1.0, x1 + 1.0], low - 0.2));
            }
        }
    }
    let (left, right) = (sway(rng, NEAR[0]), sway(rng, NEAR[1]));
    out.push(stone(&left, &[&[[11.0, 32.0], [13.0, 22.0], [9.0, 12.0], [12.0, 4.0]], &[[21.0, 16.0], [18.0, 8.0]], &[[4.0, 24.0], [5.0, 15.0]]])?);
    out.push(stone(&right, &[&[[86.0, 33.0], [84.0, 23.0], [88.0, 13.0], [85.0, 5.0]], &[[80.0, 15.0], [81.0, 7.0]], &[[97.0, 23.0], [94.0, 14.0]]])?);
    out.push(still(at, rng, &[[36.0, 47.0, 1.4], [53.0, 64.0, 0.4]]));
    Ok(out)
}
