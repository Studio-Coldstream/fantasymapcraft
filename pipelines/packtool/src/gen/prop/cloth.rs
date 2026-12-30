//! Stone and Timber's cloth (R4 B2), seen from above. Lengths are cells (see [`super`] for how
//! pieces become a symbol).
//!
//! - `prop.rug`: a rug in `accent` with a pale border, a medallion and fringes at its ends, a
//!   little turned; now and then oval, and now and then (rarely) a corner turned over along a line
//!   across it: its field, border and fringe end at that line, and the flap lies on the rug
//!   mirrored over it, its plain back up in `wood`, outlined.
//! - `prop.sacks`: a sack or a heap of a few, canvas in `wall_cap`, each lumpy, standing with
//!   its gathered neck on top or lying with it at one end; now and then grain spilled from one.

use fantasymapcraft_base::Seed;
use fantasymapcraft_pack::{Role, Symbol};
use serde::{Deserialize, Serialize};

use super::{
    CELL, Piece, Placed, Reach, Shade, annulus, cells, centre, checked, closed, counts, draw, ellipse, pick, place, rectangle, share, solid, start, stone,
    toward, within,
};
use crate::Error;
use crate::generators::ink::read;
use crate::hand::{Hand, V, add, mul, sub};

pub const RUG: &str = "prop.rug";
pub const SACKS: &str = "prop.sacks";

/// `prop.rug`'s parameters (cells).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Rug {
    pub slot: String,
    pub placed: Placed,
    pub hand: Hand,
    pub length: [f64; 2],
    pub width: [f64; 2],
    /// How far it is turned off the grid, at most, either way (turns).
    pub turn: f64,
    /// The chance that it is oval, and of a corner turned over.
    pub oval: f64,
    pub fold: f64,
    /// The border's width, as a share of the rug's.
    pub border: [f64; 2],
}

checked!(
    Rug,
    |p| Reach { body: ((p.length[1] / 2.0 + 0.09) * (p.length[1] / 2.0 + 0.09) + (p.width[1] / 2.0) * (p.width[1] / 2.0)).sqrt(), tall: 0.03 },
    [
        (within(p.length, 0.6, 4.0), "length"),
        (within(p.width, 0.4, 3.0) && p.width[1] <= p.length[0], "width"),
        (share(p.turn, 0.0, 0.125), "turn"),
        (share(p.oval, 0.0, 1.0), "oval"),
        (share(p.fold, 0.0, 1.0), "fold"),
        (within(p.border, 0.03, 0.25), "border"),
    ]
);

pub(super) fn draw_rug(params: &toml::Table, seed: Seed) -> Result<Symbol, Error> {
    let p = read::<Rug>(RUG, params)?;
    let (cx, mut rng) = start(RUG, seed);
    let c = centre(&p.placed);
    let turn = (rng.next_u64() % 2) as f64 * 0.5 + rng.range(-p.turn, p.turn);
    let (l, w) = (cells(&mut rng, p.length), cells(&mut rng, p.width));
    let b = rng.range(p.border[0], p.border[1]) * w;
    let mut pieces = Vec::new();
    let mut rug = if rng.unit() < p.oval {
        let mut rug = Piece::new(ellipse(c, l / 2.0, w / 2.0, turn, 64), Role::Accent, 0.01 * CELL, Shade::Flat);
        rug.accents.push((Role::WallCap, annulus(ellipse(c, l / 2.0 - 0.3 * b, w / 2.0 - 0.3 * b, turn, 64), ellipse(c, l / 2.0 - b, w / 2.0 - b, turn, 64))));
        rug.lines.push(closed(ellipse(c, l / 2.0 - 1.4 * b, w / 2.0 - 1.4 * b, turn, 64)));
        rug
    } else {
        // Fringes at its short ends, under it.
        for s in [-1.0, 1.0] {
            let at = place(c, [s * (l / 2.0 + 0.03 * CELL), 0.0], turn);
            let mut fringe = Piece::new(rectangle(at, 0.1 * CELL, w - 0.08 * CELL, turn), Role::WallCap, 0.005 * CELL, Shade::Flat);
            let n = (w / (0.07 * CELL)) as u32;
            for k in 0..n {
                let y = -w / 2.0 + 0.06 * CELL + (w - 0.12 * CELL) * f64::from(k) / f64::from(n.max(2) - 1);
                fringe.lines.push(vec![place(at, [-0.05 * CELL, y], turn), place(at, [0.05 * CELL, y + rng.range(-0.01, 0.01) * CELL], turn)]);
            }
            pieces.push(fringe);
        }
        let corners: Vec<V> = [[-1.0, -1.0], [1.0, -1.0], [1.0, 1.0], [-1.0, 1.0]].iter().map(|q| [q[0] * l / 2.0, q[1] * w / 2.0]).collect();
        let mut outline: Vec<V> = Vec::with_capacity(5);
        let mut folded = None;
        let fold = if rng.unit() < p.fold { Some((rng.next_u64() % 4) as usize) } else { None };
        for (k, &q) in corners.iter().enumerate() {
            if fold == Some(k) {
                // The corner turned over along a line across it: the floor shows where it was, and
                // its back lies on the rug, mirrored over that line.
                let f = rng.range(0.22, 0.34) * w;
                let (prev, next) = (corners[(k + 3) % 4], corners[(k + 1) % 4]);
                let towards = |to: V| {
                    let d = sub(to, q);
                    let n = (d[0] * d[0] + d[1] * d[1]).sqrt().max(1.0);
                    add(q, mul(d, f / n))
                };
                let (a, z) = (towards(prev), towards(next));
                outline.push(a);
                outline.push(z);
                folded = Some(vec![a, sub(add(a, z), q), z]);
            } else {
                outline.push(q);
            }
        }
        let mut rug = Piece::new(outline.iter().map(|&q| place(c, q, turn)).collect(), Role::Accent, 0.01 * CELL, Shade::Flat);
        rug.accents.push((Role::WallCap, annulus(rectangle(c, l - 0.6 * b, w - 0.6 * b, turn), rectangle(c, l - 2.0 * b, w - 2.0 * b, turn))));
        rug.lines.push(closed(rectangle(c, l - 2.8 * b, w - 2.8 * b, turn)));
        if let Some(back) = folded {
            // The fringe ends at the fold line too, as the field and border do.
            let (a, z) = (place(c, back[0], turn), place(c, back[2], turn));
            for fringe in pieces.iter_mut() {
                fringe.body = this_side(&fringe.body, a, z, c);
            }
            pieces.retain(|f| f.body.len() >= 3);
            pieces.push(rug);
            rug = Piece::new(back.iter().map(|&q| place(c, q, turn)).collect(), Role::Wood, 0.03 * CELL, Shade::Flat);
        }
        rug
    };
    // The medallion: a diamond in the middle.
    let (a, d) = (rng.range(0.14, 0.22) * l, rng.range(0.16, 0.24) * w);
    let diamond = vec![place(c, [-a, 0.0], turn), place(c, [0.0, -d], turn), place(c, [a, 0.0], turn), place(c, [0.0, d], turn)];
    if rug.role == Role::Accent {
        rug.accents.push((Role::Wood, solid(diamond)));
    } else if let Some(under) = pieces.last_mut() {
        under.accents.push((Role::Wood, solid(diamond)));
    }
    pieces.push(rug);
    draw(cx, &p.hand, &mut rng, &p.slot, &p.placed, pieces)
}

/// The part of the convex polygon `points` on `inside`'s side of the line through `a` and `z`.
fn this_side(points: &[V], a: V, z: V, inside: V) -> Vec<V> {
    let side = |p: V| (z[0] - a[0]) * (p[1] - a[1]) - (z[1] - a[1]) * (p[0] - a[0]);
    let keep = side(inside).signum();
    let mut out = Vec::with_capacity(points.len() + 2);
    for (i, &p) in points.iter().enumerate() {
        let q = points[(i + 1) % points.len()];
        let (sp, sq) = (side(p) * keep, side(q) * keep);
        if sp >= 0.0 {
            out.push(p);
        }
        if (sp >= 0.0) != (sq >= 0.0) {
            let t = sp / (sp - sq);
            out.push(add(p, mul(sub(q, p), t)));
        }
    }
    out
}

/// `prop.sacks`' parameters (cells).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Sacks {
    pub slot: String,
    pub placed: Placed,
    pub hand: Hand,
    pub count: [u32; 2],
    /// A sack's radius.
    pub size: [f64; 2],
    /// The chance that a sack lies on its side, and that grain has spilled from one.
    pub lying: f64,
    pub spill: f64,
}

checked!(
    Sacks,
    |p| Reach { body: 1.1 * p.size[1] + 1.25 * 1.08 * p.size[1] + 0.5 * p.size[1] + 0.3, tall: 1.45 * p.size[1] },
    [(counts(p.count, 1, 6), "count"), (within(p.size, 0.1, 0.5), "size"), (share(p.lying, 0.0, 1.0), "lying"), (share(p.spill, 0.0, 1.0), "spill"),]
);

pub(super) fn draw_sacks(params: &toml::Table, seed: Seed) -> Result<Symbol, Error> {
    let p = read::<Sacks>(SACKS, params)?;
    let (cx, mut rng) = start(SACKS, seed);
    let c = centre(&p.placed);
    let n = pick(&mut rng, p.count);
    let a0 = rng.unit();
    let mut pieces = Vec::new();
    // The first in the middle, on top; the rest round it, under it, each its own way.
    for k in (0..n).rev() {
        let r = cells(&mut rng, p.size);
        let at =
            if k == 0 { c } else { add(c, mul(toward(a0 + f64::from(k) / f64::from(n) + rng.range(-0.05, 0.05)), p.size[1] * CELL * rng.range(0.9, 1.1))) };
        let lying = rng.unit() < p.lying;
        let turn = rng.unit();
        let stretch = if lying { 1.25 } else { 1.05 };
        let lump: Vec<V> = stone(&mut rng, [0.0, 0.0], r, 12, 0.08).iter().map(|q| place(at, [q[0] * stretch, q[1]], turn)).collect();
        let tall = if lying { 0.8 } else { 1.4 } * r * if k == 0 { 1.05 } else { 1.0 };
        let mut sack = Piece::new(lump, Role::WallCap, tall, Shade::Round { from: rng.range(0.15, 0.3) });
        let neck = if lying { place(at, [stretch * r * 1.12, 0.0], turn) } else { at };
        // The gathered neck, its folds running out from it.
        if !lying {
            for f in 0..5 {
                let dir = toward(turn + f64::from(f) / 5.0 + rng.range(-0.04, 0.04));
                sack.lines.push(vec![add(at, mul(dir, 0.3 * r)), add(at, mul(dir, rng.range(0.55, 0.75) * r))]);
            }
        }
        let mut tie = Piece::new(stone(&mut rng, neck, 0.24 * r, 7, 0.2), Role::WallCap, tall + 0.02 * CELL, Shade::Flat);
        tie.lines.push(vec![add(neck, mul(toward(turn + 0.25), 0.22 * r)), add(neck, mul(toward(turn + 0.75), 0.22 * r))]);
        if lying && rng.unit() < p.spill {
            // Grain spilled from its open neck.
            let at = place(at, [stretch * r * 1.12 + 0.16 * CELL, 0.0], turn);
            let mut spill = Piece::new(stone(&mut rng, at, 0.13 * CELL, 9, 0.3), Role::WallCap, 0.005 * CELL, Shade::Flat);
            for _ in 0..7 {
                let g = add(at, mul(toward(rng.unit()), rng.range(0.0, 0.1) * CELL));
                spill.accents.push((Role::Joint, solid(ellipse(g, 0.012 * CELL, 0.012 * CELL, 0.0, 8))));
            }
            pieces.insert(0, spill);
        }
        pieces.push(sack);
        pieces.push(tie);
    }
    draw(cx, &p.hand, &mut rng, &p.slot, &p.placed, pieces)
}
