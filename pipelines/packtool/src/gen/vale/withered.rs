//! Trees past their green: a bare one, all boughs and twigs, and a dry one with a few brown tufts left on it.

use super::{Figure, Nib, Room, Tone, curve, line, poly};
use crate::hand::{Hand, HandError, V, add, length, lerp, mul, sub, union_all};
use crate::rng::Stream;
use fantasymapcraft_base::canon::canon_sin_cos;

/// A bough: its way out, how heavy it is drawn, and whether twigs end it.
struct Bough {
    path: Vec<V>,
    weight: f64,
    tip: bool,
}

/// `turn` from straight up, clockwise, on the page.
fn up(turn: f64) -> V {
    let (s, c) = canon_sin_cos(turn);
    [s, -c]
}

/// Grows a bough from `from`, `turn` from straight up, `long`, and what springs from it, `order` deep.
fn grow(rng: &mut Stream, (from, turn, long): (V, f64, f64), weight: f64, order: u32, out: &mut Vec<Bough>) {
    let bow = rng.range(-0.12, 0.12);
    let end = add(from, mul(up(turn), long));
    let path = curve(from, end, bow, 6);
    if order > 0 {
        // Twigs by turns to either side, and the bough goes on in two at its end.
        let mut side = if rng.unit() < 0.5 { 1.0 } else { -1.0 };
        for at in [0.42, 0.68] {
            let q = path[((path.len() - 1) as f64 * (at + rng.range(-0.08, 0.08))).round() as usize % path.len()];
            let twig = (q, turn + side * rng.range(0.09, 0.15), long * rng.range(0.42, 0.62));
            grow(rng, twig, weight * 0.6, order - 1, out);
            side = -side;
        }
        for s in [-1.0, 1.0] {
            let on = (end, turn + s * rng.range(0.03, 0.09), long * rng.range(0.4, 0.62));
            grow(rng, on, weight * 0.64, order - 1, out);
        }
    }
    out.push(Bough { path, weight, tip: order == 0 });
}

/// A tree of `n` boughs, bare, or `dry`, with tufts of brown leaves of radius `size` left on it.
pub(super) fn withered(rng: &mut Stream, hand: &Hand, r: Room, n: u32, size: [f64; 2], dry: bool) -> Result<Vec<Figure>, HandError> {
    // Grown in a space of its own, then fitted to the room.
    let mut boughs: Vec<Bough> = Vec::new();
    let lean = rng.range(-0.03, 0.03);
    let fork = [lean * 2.0, -0.36];
    for k in 0..n {
        let spread = f64::from(k) / f64::from((n - 1).max(1)) - 0.5;
        let turn = spread * rng.range(0.34, 0.42) + lean;
        let from = lerp([lean, -0.24], fork, 1.0 - spread.abs() * rng.range(0.7, 1.6)).map(|x| x.clamp(-1.0, 1.0));
        let bough = (from, turn, rng.range(0.24, 0.33) * (1.0 - 0.4 * spread.abs()));
        grow(rng, bough, 0.72, 2, &mut boughs);
    }
    if dry {
        // Fewer twigs, so that the leaves show among them.
        let mut nth = 0;
        boughs.retain(|b| {
            nth += u32::from(b.tip);
            !b.tip || nth % 2 == 0
        });
    }
    let points = boughs.iter().flat_map(|b| b.path.iter());
    let (lo, hi, top) = points.fold((f64::INFINITY, f64::NEG_INFINITY, 0.0_f64), |(l, h, t), q| (l.min(q[0]), h.max(q[0]), t.min(q[1])));
    let leaf = if dry { 0.45 * size[1] } else { 0.0 };
    // Its foot in the middle.
    let scale = ((r.wide() / 2.0 - leaf) / hi.max(-lo).max(0.1)).min((r.h - leaf) / -top.min(-0.1));
    let to = |q: V| [r.mid() + q[0] * scale, r.base + q[1] * scale];

    let foot = to([0.0, 0.0]);
    let (bend, crook) = (to([lean * 0.4 + rng.range(-0.015, 0.015), -0.18]), to(fork));
    let stands = [(foot, 0.98), (lerp(foot, bend, 0.35), 0.66), (bend, 0.56), (lerp(bend, crook, 0.6), 0.46), (crook, 0.3)];
    let edge = |side: f64| stands.map(|(q, half)| [q[0] + side * half * hand.weight, q[1]]);
    let trunk = poly(&edge(-1.0).into_iter().chain(edge(1.0).into_iter().rev()).collect::<Vec<V>>())?;
    let lines = boughs.iter().map(|b| line(b.path.iter().map(|&q| to(q)).collect(), b.weight, if b.tip { Nib::Stroke } else { Nib::Edge })).collect();
    let mut out = vec![Figure { faces: vec![(Tone::Black, trunk)], lines, ..Figure::default() }];
    if !dry {
        return Ok(out);
    }
    // Tufts of leaves at a few of the tips, well apart: small, ragged and longer than high, with the leaves' own ticks about
    // them and no outline.
    let mut tips: Vec<V> = boughs.iter().filter(|b| b.tip).filter_map(|b| b.path.last()).map(|&q| to(q)).collect();
    let wanted = 4 + (rng.next_u64() % 3) as usize;
    let mut tufts: Vec<(V, f64)> = Vec::new();
    while tufts.len() < wanted && !tips.is_empty() {
        let q = tips.swap_remove((rng.next_u64() % tips.len() as u64) as usize);
        let radius = rng.range(size[0], size[1]);
        // In from the box's edge as far as its leaves reach, with the box's own margin round the room to spare.
        let reach = 1.45 * radius;
        let (side, over) = (0.05 * r.wide(), 0.08 * r.h);
        let q = [q[0].max(r.x0 - side + reach).min(r.x1 + side - reach), q[1].max(r.base - r.h - over + reach)];
        if tufts.iter().all(|&(o, or)| length(sub(o, q)) > 1.6 * (radius + or)) {
            tufts.push((q, radius));
        }
    }
    for (c, radius) in tufts {
        let (tilt, dabs) = (rng.range(-0.35, 0.35), 5 + (rng.next_u64() % 3) as u32);
        let mut leaves = Vec::new();
        let mut lines = Vec::new();
        for k in 0..dabs {
            let along = 2.0 * f64::from(k) / f64::from(dabs - 1) - 1.0;
            let q = add(c, [along * 0.7 * radius, radius * (tilt * along + rng.range(-0.3, 0.3))]);
            // A leaf: a lens, turned its own way.
            let (way, half) = (up(rng.range(0.08, 0.42)), radius * rng.range(0.42, 0.6));
            let (a, b) = (add(q, mul(way, -half)), add(q, mul(way, half)));
            let ring: Vec<V> = curve(a, b, 0.42, 6).into_iter().chain(curve(b, a, 0.42, 6).into_iter().skip(1)).collect();
            leaves.push(poly(&ring)?);
            if k % 2 == 1 {
                lines.push(line(vec![lerp(a, b, 0.15), lerp(a, b, 0.95)], 0.4, Nib::Texture));
            }
        }
        for _ in 0..3 {
            let way = up(rng.unit());
            let from = add(c, mul(way, radius * rng.range(0.75, 0.95)));
            lines.push(line(vec![from, add(from, mul(way, radius * rng.range(0.25, 0.45)))], 0.42, Nib::Stroke));
        }
        out.push(Figure { faces: vec![(Tone::Dry, union_all(leaves)?)], lines, ..Figure::default() });
    }
    let mut fallen = Vec::new();
    for _ in 0..2 + rng.next_u64() % 3 {
        let q = [foot[0] + r.wide() * rng.range(-0.3, 0.34), r.base - r.h * rng.range(0.02, 0.26)];
        let s = size[0] * 0.34;
        fallen.push(line(vec![q, [q[0] + s, q[1] - s * rng.range(-0.3, 0.6)]], 0.55, Nib::Stroke));
    }
    out.push(Figure { lines: fallen, ..Figure::default() });
    Ok(out)
}
