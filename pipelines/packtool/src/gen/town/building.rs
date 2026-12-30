//! Market Town's buildings, seen from above under their roofs (see [`super`] for how pieces
//! become a symbol); lengths are units.
//!
//! - `town.house`: a house, or a row of them side by side, each its own frontage, depth and
//!   roof (tile or slate, hipped or gabled), a little out of line and out of true, so a street
//!   reads as built over time (N-C-03); now and then a lower annex behind, or a back wing at one
//!   end (an L) or at both (a U round a yard); a chimney or two on the ridge.
//! - `town.church`: a nave, a lower chancel at its east end and a square tower at its west under
//!   a pyramid roof; now and then the tower carries an eight-sided spire instead, and now and then transepts cross the
//!   nave, a lantern over the crossing.
//! - `town.hall`: a market hall, one broad block under a hipped roof; now and then a lantern on
//!   its ridge (or two), a porch on its front, a lower cross wing at one end (a T), a clock
//!   turret at the other.
//!
//! Landmarks (church, hall) are roofed in `landmark` sandstone with a heavy outline (05 §4.2).

use fantasymapcraft_base::Seed;
use fantasymapcraft_pack::{Role, Symbol};
use serde::{Deserialize, Serialize};

use super::{CELL, HEAVY, Lot, Piece, Reach, Roof, beyond, block, centred, checked, draw, out_of_true, share, swing, units, within};
use crate::Error;
use crate::generators::ink::read;
use crate::generators::prop::{Placed, centre, counts, ellipse, pick, place, rectangle, start};
use crate::hand::{Hand, V, lerp};
use crate::rng::Stream;

pub const HOUSE: &str = "town.house";
pub const CHURCH: &str = "town.church";
pub const HALL: &str = "town.hall";

/// `town.house`'s parameters (units).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct House {
    pub slot: String,
    pub placed: Placed,
    pub hand: Hand,
    pub roof: Roof,
    /// How many houses stand side by side, from and to (a row when more than one).
    pub count: [u32; 2],
    /// Each house's frontage and depth, from and to.
    pub width: [f64; 2],
    pub depth: [f64; 2],
    /// How far a house of a row stands forward of or back from its neighbours, at most.
    pub stagger: f64,
    /// How far a house is turned out of true, in turns, at most.
    pub lean: f64,
    /// The chance of a back wing at one end, and then of one at each end; without wings, the
    /// chance of a lower annex behind.
    pub wing: f64,
    pub both: f64,
    pub annex: f64,
    /// The chance of a chimney on the ridge, and then of a second.
    pub chimney: f64,
}

/// A wing reaches back at most this share of its house's depth past the house's back, and an
/// annex this share.
const WING: f64 = 1.1;
const ANNEX: f64 = 0.6;

checked!(
    House,
    |p| {
        // What stands behind a house: a wing, or a shorter annex.
        let back = if p.wing > 0.0 {
            WING
        } else if p.annex > 0.0 {
            ANNEX
        } else {
            0.0
        };
        Reach {
            x: swing(f64::from(p.count[1]) * p.width[1], (1.0 + back) * p.depth[1], p.lean),
            y: swing((1.0 + back) * p.depth[1] + 2.0 * p.stagger, p.width[1], p.lean),
            tall: p.roof.eaves + p.roof.pitch * p.width[1].max(p.depth[1]) / 2.0 + CHIMNEY,
        }
    },
    [
        (counts(p.count, 1, 6), "count"),
        (within(p.width, 0.3, 4.0), "width"),
        (within(p.depth, 0.3, 4.0), "depth"),
        (share(p.stagger, 0.0, 0.5), "stagger"),
        (share(p.lean, 0.0, 0.05), "lean"),
        (share(p.wing, 0.0, 1.0), "wing"),
        (share(p.both, 0.0, 1.0), "both"),
        (share(p.annex, 0.0, 1.0), "annex"),
        (share(p.chimney, 0.0, 1.0), "chimney"),
        (p.roof.check().is_ok(), "roof"),
    ]
);

/// How far a chimney stands above its ridge, units, and its side.
const CHIMNEY: f64 = 0.3;
const STACK: f64 = 0.11;

pub(super) fn draw_house(params: &toml::Table, seed: Seed) -> Result<Symbol, Error> {
    let p = read::<House>(HOUSE, params)?;
    let (cx, mut rng) = start(HOUSE, seed);
    let n = pick(&mut rng, p.count);
    let mut pieces = Vec::new();
    let mut x = 0.0;
    for _ in 0..n {
        let (w, d) = (units(&mut rng, p.width), units(&mut rng, p.depth));
        let step = if n > 1 { rng.range(-p.stagger, p.stagger) * CELL } else { 0.0 };
        let turn = out_of_true(&mut rng, p.lean);
        // The house's middle; its front faces down the page, its back up it.
        let c0 = [x + w / 2.0, step - d / 2.0];
        let at = |q: V| place(c0, q, turn);
        let role = p.roof.material(&mut rng);
        if rng.unit() < p.wing {
            let ends: Vec<f64> = if rng.unit() < p.both { vec![-1.0, 1.0] } else { vec![if rng.unit() < 0.5 { -1.0 } else { 1.0 }] };
            for end in ends {
                let (ww, wl) = (d * rng.range(0.45, 0.65), d * rng.range(0.6, WING));
                // Under the house's back by a fifth of its own width, so the two join.
                let q = [end * (w - ww) / 2.0, -d / 2.0 - wl / 2.0 + 0.1 * ww];
                let hip = p.roof.hips(&mut rng);
                pieces.push(block(&p.hand, &p.roof, Lot { c: at(q), w: ww, d: wl + 0.2 * ww, turn }, hip, role));
            }
        } else if rng.unit() < p.annex {
            let (aw, ad) = (w * rng.range(0.4, 0.7), d * rng.range(0.35, ANNEX * 0.9));
            let q = [rng.range(-(w - aw) / 2.0, (w - aw) / 2.0), -d / 2.0 - ad / 2.0 + 0.1 * ad];
            let covering = p.roof.material(&mut rng);
            let hip = p.roof.hips(&mut rng);
            pieces.push(block(&p.hand, &p.roof, Lot { c: at(q), w: aw, d: ad * 1.1, turn }, hip, covering));
        }
        let hip = p.roof.hips(&mut rng);
        let house = block(&p.hand, &p.roof, Lot { c: c0, w, d, turn }, hip, role);
        let stacks = chimneys(&mut rng, &house, p.chimney, turn);
        pieces.push(house);
        pieces.extend(stacks);
        x += w;
    }
    let placed = &p.placed;
    draw(cx, &p.hand, &mut rng, &p.slot, placed, centred(pieces, centre(placed)))
}

/// A chimney or two on `house`'s ridge (its first line), each `chance`, standing [`CHIMNEY`]
/// above it.
fn chimneys(rng: &mut Stream, house: &Piece, chance: f64, turn: f64) -> Vec<Piece> {
    let Some(ridge) = house.lines.first() else { return Vec::new() };
    let mut out = Vec::new();
    for k in 0..2 {
        if rng.unit() >= if k == 0 { chance } else { chance * 0.5 } {
            break;
        }
        let at = lerp(ridge[0], ridge[ridge.len() - 1], if k == 0 { rng.range(0.0, 0.3) } else { rng.range(0.7, 1.0) });
        let s = STACK * CELL * rng.range(0.8, 1.2);
        out.push(Piece::new(rectangle(at, s, 0.8 * s, turn), Role::Quay, house.height + CHIMNEY * CELL));
    }
    out
}

/// `town.church`'s parameters (units; shares of the nave's).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Church {
    pub slot: String,
    pub placed: Placed,
    pub hand: Hand,
    pub roof: Roof,
    /// The nave's length and width.
    pub length: [f64; 2],
    pub width: [f64; 2],
    /// The chancel's length, a share of the nave's.
    pub chancel: [f64; 2],
    /// The tower's side, a share of the nave's width, and the chance it carries a spire.
    pub tower: [f64; 2],
    pub spire: f64,
    /// The chance of transepts, and how far each reaches out past the nave (a share of its width).
    pub transept: f64,
    pub arms: [f64; 2],
    pub lean: f64,
}

/// How tall a church's tower stands, as a multiple of its nave's height: plain and with a spire.
const TOWER: [f64; 2] = [1.8, 2.2];
const SPIRE: [f64; 2] = [2.6, 3.0];

checked!(
    Church,
    |p| {
        let w = p.width[1] * p.tower[1].max(1.0 + 2.0 * p.arms[1]);
        Reach {
            x: swing(p.length[1] * (1.0 + p.chancel[1]) + p.width[1] * p.tower[1], w, p.lean),
            y: swing(w, p.length[1] * (1.0 + p.chancel[1]) + p.width[1] * p.tower[1], p.lean),
            tall: SPIRE[1] * (p.roof.eaves + p.roof.pitch * p.width[1] / 2.0),
        }
    },
    [
        (within(p.length, 0.5, 6.0), "length"),
        (within(p.width, 0.3, 3.0), "width"),
        (within(p.chancel, 0.2, 0.6), "chancel"),
        (within(p.tower, 0.6, 1.4), "tower"),
        (share(p.spire, 0.0, 1.0), "spire"),
        (share(p.transept, 0.0, 1.0), "transept"),
        (within(p.arms, 0.2, 1.0), "arms"),
        (share(p.lean, 0.0, 0.05), "lean"),
        (p.roof.check().is_ok(), "roof"),
    ]
);

pub(super) fn draw_church(params: &toml::Table, seed: Seed) -> Result<Symbol, Error> {
    let p = read::<Church>(CHURCH, params)?;
    let (cx, mut rng) = start(CHURCH, seed);
    let (l, w) = (units(&mut rng, p.length), units(&mut rng, p.width));
    let (lc, wc) = (l * rng.range(p.chancel[0], p.chancel[1]), w * rng.range(0.62, 0.8));
    let s = w * rng.range(p.tower[0], p.tower[1]);
    let turn = out_of_true(&mut rng, p.lean);
    let at = |q: V| place([0.0, 0.0], q, turn);
    let lot = |q: V, w: f64, d: f64| Lot { c: at(q), w, d, turn };
    let roofed = |lot: Lot, hip: f64| block(&p.hand, &p.roof, lot, hip, Role::Landmark).edged(HEAVY);
    let nave_hip = p.roof.hips(&mut rng);
    let chancel_hip = p.roof.hips(&mut rng);
    let mut pieces = vec![roofed(lot([l / 2.0 + lc / 2.0 - 0.05 * w, 0.0], lc, wc), chancel_hip)];
    let crossing = (rng.unit() < p.transept).then(|| {
        let (tw, reach) = (0.85 * w, w * rng.range(p.arms[0], p.arms[1]));
        let x = l / 2.0 - 0.15 * l - tw / 2.0;
        (x, roofed(lot([x, 0.0], tw, w + 2.0 * reach), p.roof.hips(&mut rng)))
    });
    if let Some((_, arms)) = &crossing {
        pieces.push(arms.clone());
    }
    let nave = roofed(lot([0.0, 0.0], l, w), nave_hip);
    let nave_height = nave.height;
    pieces.push(nave);
    // A lantern over the crossing: glass under a little roof, seen as its glazed drum.
    if let Some((x, _)) = crossing {
        let r = 0.16 * w;
        let mut lantern = Piece::new(ellipse(at([x, 0.0]), r, r, 0.0, 8), Role::Window, 1.3 * nave_height);
        lantern.edge = HEAVY / 2.0;
        pieces.push(lantern);
    }
    let spire = rng.unit() < p.spire;
    let at_tower = [-l / 2.0 - s / 2.0 + 0.1 * s, 0.0];
    let mut tower = roofed(lot(at_tower, s, s), 1.0);
    tower.height = nave_height * rng.range(TOWER[0], TOWER[1]);
    if spire {
        // A spire: an eight-sided cone on the tower's flat top, its arrises drawn as its lines.
        let (c, r) = (at(at_tower), 0.42 * s);
        tower.faces.clear();
        tower.lines.clear();
        let body = ellipse(c, r, r, turn + 1.0 / 16.0, 8);
        let mut needle = Piece::new(body.clone(), Role::Landmark, nave_height * rng.range(SPIRE[0], SPIRE[1]));
        needle.faces.push(beyond(&p.hand, c, &body, 0.0));
        needle.lines = body.iter().map(|&q| vec![c, q]).collect();
        needle.line = p.roof.ridge;
        pieces.push(tower);
        pieces.push(needle);
    } else {
        pieces.push(tower);
    }
    let placed = &p.placed;
    draw(cx, &p.hand, &mut rng, &p.slot, placed, centred(pieces, centre(placed)))
}

/// `town.hall`'s parameters (units).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Hall {
    pub slot: String,
    pub placed: Placed,
    pub hand: Hand,
    pub roof: Roof,
    pub length: [f64; 2],
    pub width: [f64; 2],
    /// The chance of a lantern on the ridge, and then of a second.
    pub lantern: f64,
    /// The chance of a porch on its front, of a cross wing at one end (a T), and of a clock
    /// turret at one end.
    pub porch: f64,
    pub wing: f64,
    pub turret: f64,
    pub lean: f64,
}

checked!(
    Hall,
    |p| Reach {
        x: swing(p.length[1] + 0.6 * p.width[1], CROSS * p.width[1], p.lean),
        y: swing(CROSS * p.width[1], p.length[1] + 0.6 * p.width[1], p.lean),
        tall: 2.0 * (p.roof.eaves + p.roof.pitch * p.width[1] / 2.0),
    },
    [
        (within(p.length, 0.5, 6.0), "length"),
        (within(p.width, 0.3, 4.0), "width"),
        (share(p.lantern, 0.0, 1.0), "lantern"),
        (share(p.porch, 0.0, 1.0), "porch"),
        (share(p.wing, 0.0, 1.0), "wing"),
        (share(p.turret, 0.0, 1.0), "turret"),
        (share(p.lean, 0.0, 0.05), "lean"),
        (p.roof.check().is_ok(), "roof"),
    ]
);

/// A hall's cross wing reaches across at most this many times its width (and a porch with the
/// hall, less).
const CROSS: f64 = 1.8;

pub(super) fn draw_hall(params: &toml::Table, seed: Seed) -> Result<Symbol, Error> {
    let p = read::<Hall>(HALL, params)?;
    let (cx, mut rng) = start(HALL, seed);
    let (l, w) = (units(&mut rng, p.length), units(&mut rng, p.width));
    let turn = out_of_true(&mut rng, p.lean);
    let at = |q: V| place([0.0, 0.0], q, turn);
    let roofed = |q: V, w: f64, d: f64, hip: f64| block(&p.hand, &p.roof, Lot { c: at(q), w, d, turn }, hip, Role::Landmark).edged(HEAVY);
    let mut pieces = Vec::new();
    if rng.unit() < p.porch {
        let (pw, pd) = (w * rng.range(0.35, 0.55), w * rng.range(0.2, 0.35));
        let x = rng.range(-0.25, 0.25) * l;
        pieces.push(roofed([x, w / 2.0 + pd / 2.0 - 0.1 * pd], pw, pd * 1.1, p.roof.hips(&mut rng)));
    }
    let end = if rng.unit() < 0.5 { -1.0 } else { 1.0 };
    if rng.unit() < p.wing {
        let (ww, across) = (w * rng.range(0.6, 0.85), w * rng.range(1.35, CROSS));
        let shift = rng.range(-0.15, 0.15) * w;
        pieces.push(roofed([end * (l / 2.0 - ww / 2.0), shift], ww, across, p.roof.hips(&mut rng)));
    }
    let hip = p.roof.hips(&mut rng).max(0.5);
    let hall = roofed([0.0, 0.0], l, w, hip);
    let height = hall.height;
    pieces.push(hall);
    if rng.unit() < p.lantern {
        let two = rng.unit() < 0.4;
        let xs: Vec<f64> = if two { vec![-0.22 * l, 0.22 * l] } else { vec![rng.range(-0.1, 0.1) * l] };
        for x in xs {
            let r = 0.13 * w;
            let mut lantern = Piece::new(ellipse(at([x, 0.0]), r, r, 0.0, 8), Role::Window, 1.25 * height);
            lantern.edge = HEAVY / 2.0;
            pieces.push(lantern);
        }
    }
    if rng.unit() < p.turret {
        let s = w * rng.range(0.3, 0.45);
        let mut turret = roofed([-end * (l / 2.0 - s / 2.0 + 0.15 * s), 0.0], s, s, 1.0);
        turret.height = height * rng.range(1.6, 2.0);
        pieces.push(turret);
    }
    let placed = &p.placed;
    draw(cx, &p.hand, &mut rng, &p.slot, placed, centred(pieces, centre(placed)))
}
