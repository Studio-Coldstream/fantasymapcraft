//! Market Town's trees and hedges, seen from above (see [`super`] for how pieces become a
//! symbol); lengths are units. A crown is a scalloped outline in `green`, its side away from the
//! light in shade, outlined with a fine pen; it stands tall, so its shadow falls well beyond it.
//!
//! - `town.tree`: a tree, or a clump of two or three, each crown its own size and lobes.
//! - `town.hedge`: a straight hedge, its two sides scalloped; now and then a gateway breaks it,
//!   or a tree stands in it (a corner is two hedges meeting).

use fantasymapcraft_base::Seed;
use fantasymapcraft_pack::{Role, Symbol};
use serde::{Deserialize, Serialize};

use super::{CELL, DETAIL, Piece, Reach, beyond, centred, checked, draw, share, units, within};
use crate::Error;
use crate::generators::ink::read;
use crate::generators::prop::{Placed, centre, counts, pick, start, toward};
use crate::hand::{Hand, V, add, dot, length, mul, perp, sub};
use crate::rng::Stream;

pub const TREE: &str = "town.tree";
pub const HEDGE: &str = "town.hedge";

/// Points along each lobe of a crown.
const LOBE: usize = 6;

/// A scalloped crown of `lobes` round `c`, `r` at most from it: each lobe its own size, dipping
/// by `notch` of the radius where it meets the next.
fn crown(rng: &mut Stream, c: V, r: f64, lobes: u32, notch: f64) -> Vec<V> {
    let start = rng.unit();
    let n = lobes as usize * LOBE;
    let mut out = Vec::with_capacity(n);
    for k in 0..lobes as usize {
        let size = rng.range(0.86, 1.0);
        for i in 0..LOBE {
            let u = i as f64 / LOBE as f64;
            let e = 1.0 - 2.0 * u;
            out.push(add(c, mul(toward(start + (k * LOBE + i) as f64 / n as f64), r * size * (1.0 - notch * e * e))));
        }
    }
    out
}

/// A crown as a piece: `height` tall, its side away from the light beyond a chord in shade.
fn tree_piece(hand: &Hand, c: V, body: Vec<V>, height: f64) -> Piece {
    let face = beyond(hand, c, &body, 0.15);
    let mut piece = Piece::new(body, Role::Green, height).edged(DETAIL);
    piece.faces.push(face);
    piece
}

/// `town.tree`'s parameters (units; a crown's height a multiple of its radius).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Tree {
    pub slot: String,
    pub placed: Placed,
    pub hand: Hand,
    pub crowns: [u32; 2],
    pub radius: [f64; 2],
    /// How far the other crowns of a clump stand from the first, a share of its radius.
    pub spread: [f64; 2],
    pub lobes: [u32; 2],
    pub notch: [f64; 2],
    pub height: [f64; 2],
}

checked!(
    Tree,
    |p| Reach { x: p.radius[1] * (1.0 + p.spread[1]), y: p.radius[1] * (1.0 + p.spread[1]), tall: p.radius[1] * p.height[1] },
    [
        (counts(p.crowns, 1, 4), "crowns"),
        (within(p.radius, 0.05, 2.0), "radius"),
        (within(p.spread, 0.2, 2.0), "spread"),
        (counts(p.lobes, 5, 16), "lobes"),
        (within(p.notch, 0.0, 0.4), "notch"),
        (within(p.height, 0.5, 4.0), "height"),
    ]
);

pub(super) fn draw_tree(params: &toml::Table, seed: Seed) -> Result<Symbol, Error> {
    let p = read::<Tree>(TREE, params)?;
    let (cx, mut rng) = start(TREE, seed);
    let n = pick(&mut rng, p.crowns);
    let first = units(&mut rng, p.radius);
    let turn = rng.unit();
    let mut crowns: Vec<(f64, Piece)> = Vec::new();
    for k in 0..n {
        let r = if k == 0 { first } else { first * rng.range(0.6, 0.95) };
        let c = if k == 0 { [0.0, 0.0] } else { mul(toward(turn + k as f64 / n as f64 + rng.range(-0.08, 0.08)), first * rng.range(p.spread[0], p.spread[1])) };
        let lobes = pick(&mut rng, p.lobes);
        let notch = rng.range(p.notch[0], p.notch[1]);
        let body = crown(&mut rng, c, r, lobes, notch);
        let height = r * rng.range(p.height[0], p.height[1]);
        crowns.push((height, tree_piece(&p.hand, c, body, height)));
    }
    // The lower crowns first, so the taller stand over them.
    crowns.sort_by(|a, b| a.0.total_cmp(&b.0));
    let placed = &p.placed;
    draw(cx, &p.hand, &mut rng, &p.slot, placed, centred(crowns.into_iter().map(|(_, c)| c).collect(), centre(placed)))
}

/// `town.hedge`'s parameters (units).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Hedge {
    pub slot: String,
    pub placed: Placed,
    pub hand: Hand,
    pub length: [f64; 2],
    pub width: [f64; 2],
    pub height: [f64; 2],
    /// The chance of a gateway in it, and of a tree standing in it.
    pub gap: f64,
    pub tree: f64,
}

/// A tree in a hedge is at most this many times its width across, and twice its height.
const TREE_WIDE: f64 = 1.6;

checked!(
    Hedge,
    |p| {
        let side = (p.width[1] / 2.0).max(TREE_WIDE * p.width[1] / 2.0);
        Reach { x: p.length[1] / 2.0 + side, y: side, tall: 2.0 * p.height[1] }
    },
    [
        (within(p.length, 0.5, 8.0), "length"),
        (within(p.width, 0.05, 1.0), "width"),
        (within(p.height, 0.1, 2.0), "height"),
        (share(p.gap, 0.0, 1.0), "gap"),
        (share(p.tree, 0.0, 1.0), "tree"),
    ]
);

/// A straight run of hedge from `a` to `b`, `w` wide and `h` tall, its sides scalloped, the
/// side away from the light in shade.
fn run(hand: &Hand, rng: &mut Stream, a: V, b: V, w: f64, h: f64) -> Piece {
    let len = length(sub(b, a)).max(1.0);
    let d = mul(sub(b, a), 1.0 / len);
    let n = perp(d);
    let bumps = ((len / (0.7 * w)).ceil() as usize).max(1);
    let side = |rng: &mut Stream, s: f64| -> Vec<V> {
        let mut out = Vec::with_capacity(bumps * LOBE + 1);
        for k in 0..bumps {
            let size = rng.range(0.85, 1.0);
            for i in 0..LOBE {
                let u = i as f64 / LOBE as f64;
                let e = 1.0 - 2.0 * u;
                let along = (k as f64 + u) * len / bumps as f64;
                out.push(add(add(a, mul(d, along)), mul(n, s * w / 2.0 * size * (1.0 - 0.3 * e * e))));
            }
        }
        out.push(add(b, mul(n, s * w / 2.0 * 0.7)));
        out
    };
    let (left, right) = (side(rng, 1.0), side(rng, -1.0));
    let away = mul(hand.light().unwrap_or([-1.0, -1.0]), -1.0);
    // The face in shade: the half beyond the hedge's line on the side away from the light.
    let shaded = if dot(n, away) > 0.0 { left.clone() } else { right.clone() };
    let face: Vec<V> = shaded.into_iter().chain([b, a]).collect();
    let mut body = left;
    body.extend(right.into_iter().rev());
    let mut piece = Piece::new(body, Role::Green, h).edged(DETAIL);
    piece.faces.push(face);
    piece
}

pub(super) fn draw_hedge(params: &toml::Table, seed: Seed) -> Result<Symbol, Error> {
    let p = read::<Hedge>(HEDGE, params)?;
    let (cx, mut rng) = start(HEDGE, seed);
    let (l, w) = (units(&mut rng, p.length), units(&mut rng, p.width));
    let h = units(&mut rng, p.height);
    // One run, split by a gateway now and then.
    let mut runs: Vec<(V, V)> = vec![([0.0, 0.0], [l, 0.0])];
    if rng.unit() < p.gap {
        let (a, b) = runs.remove(0);
        let len = length(sub(b, a)).max(1.0);
        let gap = rng.range(0.25, 0.4) * CELL;
        let at = rng.range(0.3, 0.7) * (len - gap);
        let d = mul(sub(b, a), 1.0 / len);
        runs.insert(0, (add(a, mul(d, at + gap)), b));
        runs.insert(0, (a, add(a, mul(d, at))));
    }
    let mut pieces = Vec::with_capacity(runs.len() + 1);
    for &(a, b) in &runs {
        let tall = h * rng.range(0.9, 1.1);
        pieces.push(run(&p.hand, &mut rng, a, b, w, tall));
    }
    if rng.unit() < p.tree {
        let (a, b) = runs[runs.len() - 1];
        let c = add(a, mul(sub(b, a), rng.range(0.2, 0.8)));
        let r = w * rng.range(1.2, TREE_WIDE) / 2.0;
        let lobes = 7 + (rng.next_u64() % 3) as u32;
        let body = crown(&mut rng, c, r, lobes, 0.2);
        pieces.push(tree_piece(&p.hand, c, body, 2.0 * h));
    }
    let placed = &p.placed;
    draw(cx, &p.hand, &mut rng, &p.slot, placed, centred(pieces, centre(placed)))
}
