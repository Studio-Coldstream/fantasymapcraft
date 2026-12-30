//! Sea monsters to mark danger at sea with, beside a compass: a [`serpent`], a [`leviathan`] and a [`kraken`], each in four
//! poses by turns, seed after seed, facing one way or the other. They stand in open water: nothing is drawn round them but
//! their own ripples, and what lies under the water line is not drawn.
//!
//! A pose is written in its own space, a hundred across with the water line at nought and up counted upward ([`Space`]), and
//! put together from a few things: a [`Limb`] (a neck, a loop of a body, an arm: a line with a thickness, round, so that it
//! is shaded along the side away from the light and hatched across), a [`bulk`] (a head, a hull of a body: a closed shape
//! with a crescent of shade), eyes, teeth, spines and [`ripples`]. Each hides what is behind it.

mod kraken;
mod leviathan;
mod serpent;

use fantasymapcraft_base::canon::canon_sin_cos;

use super::form::{Limb, Space, bulk, eye, oval, round, smooth, sunk, teeth, toned};
use super::{Figure, Line, Nib, Tone, closed, line, poly};
use crate::hand::{HandError, V, add, lerp, mul, sub};
use crate::rng::Stream;

pub(super) use kraken::kraken;
pub(super) use leviathan::leviathan;
pub(super) use leviathan::tree as leviathan_tree;
pub(super) use serpent::serpent;

/// How many poses each kind has.
pub(super) const POSES: u32 = 4;

/// A whale's flukes, `size` times fourteen units across, on the end of a tail at `at`, turned.
fn flukes(sea: Space, at: V, turn: f64, size: f64) -> Result<Figure, HandError> {
    let left = [[0.0, -1.0], [-3.4, 0.8], [-6.2, 4.4], [-9.0, 7.4]];
    let trail = [[-9.0, 7.4], [-5.0, 7.0], [-1.8, 5.6], [0.0, 3.6]];
    let right = [[0.0, 3.6], [1.8, 5.6], [5.0, 7.0], [9.0, 7.4]];
    let down = [[9.0, 7.4], [6.2, 4.4], [3.4, 0.8], [0.0, -1.0]];
    let ring: Vec<V> = [left, trail, right, down].iter().flat_map(|part| smooth(part, 5)).collect();
    let ring = sea.set(&ring, at, turn, size);
    let (body, faces) = bulk(sea, &ring, 1.5 * size)?;
    let mut lines = vec![line(ring, 0.95, Nib::Edge)];
    for s in [-1.0, 1.0] {
        for (x, y) in [(5.6, 5.8), (3.6, 5.2), (1.7, 4.0)] {
            lines.push(line(sea.set(&smooth(&[[0.3 * s, 0.6], [0.55 * x * s, 0.45 * y + 0.4], [x * s, y]], 4), at, turn, size), 0.42, Nib::Texture));
        }
    }
    Ok(Figure { body: Some(body), faces, lines, pressed: Vec::new() })
}

/// A flipper or a fin: its outline in the pose's space, its root first and last, its tip the point `tip` of it, with rays to
/// the edge past the tip.
fn flipper(sea: Space, points: &[V], tip: usize, deep: f64) -> Result<Figure, HandError> {
    let (lead, trail) = (smooth(&points[..=tip], 5), smooth(&points[tip..], 5));
    let ring: Vec<V> = lead.iter().chain(&trail).copied().collect();
    let root = lerp(points[0], points[points.len() - 1], 0.45);
    // It grows out of the body: no edge and no shade across its root.
    let inward = mul(sub(root, points[tip]), 0.5);
    let hull: Vec<V> = ring.iter().copied().chain([add(points[points.len() - 1], inward), add(points[0], inward)]).collect();
    let (body, faces) = round(sea, &sea.path(&ring), &sea.path(&hull), deep)?;
    let mut lines = vec![line(sea.path(&lead), 0.95, Nib::Stroke), line(sea.path(&trail), 1.25, Nib::Stroke)];
    for t in [0.16, 0.34, 0.52, 0.7] {
        let end = trail[((trail.len() - 1) as f64 * t) as usize];
        lines.push(line(sea.path(&[lerp(root, end, 0.3), lerp(root, end, 0.93)]), 0.42, Nib::Texture));
    }
    Ok(Figure { body: Some(body), faces, lines, pressed: Vec::new() })
}

// ----------------------------------------------------------------------------------------------------------- the water

/// A spout from `from`: two jets that part and curl over, with drops falling from them, `size` times twenty units high.
fn spout(sea: Space, rng: &mut Stream, from: V, size: f64) -> Result<Vec<Figure>, HandError> {
    let mut out = Vec::new();
    for s in [-1.0, 1.0] {
        let tall = rng.range(0.92, 1.06);
        let knots = [[0.0, -0.5, 0.7], [1.3, 8.0, 1.1], [4.4, 15.5, 1.6], [10.0, 17.6, 2.0], [14.0, 13.4, 1.7], [14.6, 8.4, 0.3]];
        let jet = Limb::new(sea, &knots.map(|[x, y, h]| [from[0] + s * x * size, from[1] + y * size * tall, h * size]), [false, false]);
        let body = jet.body()?;
        let mut lines: Vec<Line> = [1.0, -1.0].iter().map(|&u| line(jet.edge(u), 0.75, Nib::Edge)).collect();
        lines.push(line((jet.index(0.12)..=jet.index(0.86)).map(|i| jet.at(i, 0.1)).collect(), 0.45, Nib::Texture));
        out.push(Figure { body: Some(body.clone()), faces: vec![(Tone::Pale, body)], lines, ..Figure::default() });
        for (x, y) in [(13.0, 5.2), (16.4, 4.2), (9.0, 11.4), (17.6, 9.6)] {
            out.push(drop_of(sea, [from[0] + s * (x + rng.range(-0.5, 0.5)) * size, from[1] + (y + rng.range(-0.8, 0.8)) * size], 0.62)?);
        }
    }
    Ok(out)
}

/// A drop of water, `r` units its half, pointed upward.
fn drop_of(sea: Space, c: V, r: f64) -> Result<Figure, HandError> {
    let ring = sea.path(&[
        [c[0], c[1] + 2.0 * r],
        [c[0] + 0.75 * r, c[1] + 0.3 * r],
        [c[0] + 0.5 * r, c[1] - 0.8 * r],
        [c[0] - 0.5 * r, c[1] - 0.8 * r],
        [c[0] - 0.75 * r, c[1] + 0.3 * r],
    ]);
    let body = poly(&ring)?;
    Ok(Figure { body: Some(body.clone()), faces: vec![(Tone::Pale, body)], lines: vec![line(closed(&ring), 0.5, Nib::Edge)], ..Figure::default() })
}

/// Water thrown up where a thing breaks out of it, from `c`, `s` to the right or left: three tongues and drops.
fn splash(sea: Space, rng: &mut Stream, c: V, s: f64, size: f64) -> Result<Vec<Figure>, HandError> {
    let mut out = Vec::new();
    for (x, y, long) in [(0.6, 0.6, 10.0), (3.6, 0.2, 7.0), (6.2, -0.2, 4.4)] {
        let long = long * size * rng.range(0.9, 1.1);
        let from = [c[0] + s * x * size, c[1] + y];
        let knots =
            [[0.0, 0.0, 1.3 * size], [0.22 * long, 0.6 * long, 1.1 * size], [0.62 * long, 0.95 * long, 0.7 * size], [0.95 * long, 0.78 * long, 0.16 * size]];
        let tongue = Limb::new(sea, &knots.map(|[x, y, h]| [from[0] + s * x, from[1] + y, h]), [true, false]);
        let body = tongue.body()?;
        let lines = [1.0, -1.0].iter().map(|&u| line(tongue.edge(u), 0.7, Nib::Edge)).collect();
        out.push(Figure { body: Some(body.clone()), faces: vec![(Tone::Pale, body)], lines, ..Figure::default() });
        out.push(drop_of(sea, [from[0] + s * 1.2 * long, from[1] + long * rng.range(0.75, 1.05)], 0.6)?);
    }
    Ok(out)
}

/// The rings where a thing `half` units wide each way stands in the water at `c`: `n` of them, broken, wider and fainter
/// outward, the near side of each.
pub(super) fn ripples(sea: Space, rng: &mut Stream, c: V, half: f64, n: u32) -> Figure {
    let mut lines = Vec::new();
    for k in 0..n {
        let out = f64::from(k);
        let (rx, ry) = (half + 1.4 + 2.4 * out, (0.34 * half).min(2.6) + 0.7 + 1.15 * out);
        // From a little behind the near side's left to its right, in two or three strokes.
        let (from, to) = (0.5 + rng.range(0.0, 0.05) + 0.02 * out, 1.0 - rng.range(0.0, 0.05) - 0.02 * out);
        let cut = rng.range(0.35, 0.65);
        for (a, b) in [(0.0, cut - 0.05), (cut + 0.05, 1.0)] {
            let path = (0..=8)
                .map(|j| lerp([from + (to - from) * a, 0.0], [from + (to - from) * b, 0.0], f64::from(j) / 8.0)[0])
                .map(|t| {
                    let (s, co) = canon_sin_cos(t);
                    sea.to([c[0] + rx * co, c[1] + ry * s])
                })
                .collect();
            lines.push(line(path, 0.78 - 0.13 * out, Nib::Stroke));
        }
    }
    Figure { lines, ..Figure::default() }
}

/// Small waves of the open water about: short strokes in twos and threes, each a shallow crest, at the places given.
fn waves(sea: Space, rng: &mut Stream, places: &[V]) -> Figure {
    let mut lines = Vec::new();
    for &c in places {
        let c = add(c, [rng.range(-0.8, 0.8), rng.range(-0.4, 0.4)]);
        let long = rng.range(5.0, 7.5);
        let crest = |x: f64, y: f64, long: f64| {
            [[x - long / 2.0, y - 0.35], [x - long / 4.0, y + 0.42], [x, y - 0.1], [x + long / 4.0, y + 0.42], [x + long / 2.0, y - 0.35]]
        };
        lines.push(line(sea.path(&smooth(&crest(c[0], c[1], long), 3)), 0.66, Nib::Stroke));
        let off = rng.range(1.2, 2.6);
        lines.push(line(sea.path(&smooth(&crest(c[0] + off, c[1] - 1.7, 0.6 * long), 3)), 0.5, Nib::Stroke));
    }
    Figure { lines, ..Figure::default() }
}
