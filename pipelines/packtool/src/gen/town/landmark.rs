//! Market Town's special buildings, the ones a town is found by (R6 C9, D250), seen from above
//! (see [`super`] for how pieces become a symbol); lengths are units. Each is larger than a house
//! and, but for the inn and the mill's shed, roofed in `landmark` sandstone with a heavy outline,
//! so it stands out from the terracotta and slate round it (05 §4.2).
//!
//! - `town.cathedral`: a long nave between lower aisles, transepts crossing it under a tower, a
//!   choir beyond; the east end round (an apse) or square with a lower chapel beyond; two towers
//!   at the west front or one; now and then a spire on the crossing tower.
//! - `town.guildhall`: a town hall, a front range with wings reaching back round a paved court and
//!   a belfry on the front; now and then a back range closing the court, a lantern instead of the
//!   belfry, a porch.
//! - `town.rotunda`: a round building under a ribbed cone with a lantern at its top; now and then
//!   a lower ring round it, many-sided instead of round (a chapter house, buttressed at its
//!   corners), a porch.
//! - `town.cross`: a market cross: steps in stone round a tall shaft and its head; now and then a
//!   covered cross, a many-sided roof on posts over the steps.
//! - `town.mill`: a windmill, a round tower (or now and then a square post mill) with four sails
//!   across it; now and then a shed beside.
//! - `town.inn`: a coaching inn, its front range on the street broken by a carriage way into a
//!   cobbled yard with a range down one side, roofed from the roof preset; now and then a range
//!   down the other side or stables across the back, a well in the yard.
//! - `town.abbey`: a church along one side of a square cloister: a green garth with paths, a walk
//!   round it under lean-to roofs, three ranges round that; now and then a fountain in the garth,
//!   a chapter house off the east range, the tower at the crossing instead of the west end.

use fantasymapcraft_base::Seed;
use fantasymapcraft_pack::{Role, Symbol};
use serde::{Deserialize, Serialize};

use super::{CELL, HEAVY, Lot, Piece, ROUND, Reach, Roof, beyond, block, centred, checked, draw, out_of_true, share, swing, units, within};
use crate::Error;
use crate::generators::ink::read;
use crate::generators::prop::{DETAIL, Placed, centre, counts, ellipse, pick, place, rectangle, start, toward};
use crate::hand::{Hand, V, add, mul};
use crate::rng::Stream;

pub const CATHEDRAL: &str = "town.cathedral";
pub const GUILDHALL: &str = "town.guildhall";
pub const ROTUNDA: &str = "town.rotunda";
pub const CROSS: &str = "town.cross";
pub const MILL: &str = "town.mill";
pub const INN: &str = "town.inn";
pub const ABBEY: &str = "town.abbey";

/// A block of `landmark` under `roof`, with the heavy outline.
fn landmark(hand: &Hand, roof: &Roof, lot: Lot, hip: f64) -> Piece {
    block(hand, roof, lot, hip, Role::Landmark).edged(HEAVY)
}

/// A round or many-sided plan: its middle, radius, sides ([`ROUND`] for a circle) and turn.
#[derive(Clone, Copy)]
struct Plan {
    c: V,
    r: f64,
    n: usize,
    turn: f64,
}

/// A many-sided roof (or a cone, at [`ROUND`] sides) over `plan`, `height` tall: its side away
/// from the light in shade, `ribs` lines from its top to its rim.
fn pyramid(hand: &Hand, roof: &Roof, plan: Plan, height: f64, ribs: usize) -> Piece {
    let Plan { c, r, n, turn } = plan;
    let body = ellipse(c, r, r, turn, n);
    let mut piece = Piece::new(body.clone(), Role::Landmark, height).edged(HEAVY);
    piece.faces.push(beyond(hand, c, &body, 0.0));
    let step = (n / ribs.max(1)).max(1);
    piece.lines = body.iter().step_by(step).map(|&q| vec![c, q]).collect();
    piece.line = roof.ridge;
    piece
}

/// A tower's square top under a pyramid roof, `side` across at `c`, standing `height` tall; or
/// with an eight-sided spire on it, taller still.
fn tower(hand: &Hand, roof: &Roof, c: V, side: f64, turn: f64, height: f64, spire: Option<f64>) -> Vec<Piece> {
    let mut top = landmark(hand, roof, Lot { c, w: side, d: side, turn }, 1.0);
    top.height = height;
    let Some(needle) = spire else { return vec![top] };
    top.faces.clear();
    top.lines.clear();
    vec![top, pyramid(hand, roof, Plan { c, r: 0.42 * side, n: 8, turn: turn + 1.0 / 16.0 }, needle, 8)]
}

/// A small round of glass under a little roof: a lantern over a ridge or a crossing.
fn lantern(c: V, r: f64, height: f64) -> Piece {
    let mut piece = Piece::new(ellipse(c, r, r, 0.0, 8), Role::Window, height);
    piece.edge = HEAVY / 2.0;
    piece
}

/// How tall a nave or a range under `roof` stands, `w` units wide (quanta).
fn height(roof: &Roof, w: f64) -> f64 {
    roof.height(w)
}

/// `town.cathedral`'s parameters (units; shares of the nave's).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Cathedral {
    pub slot: String,
    pub placed: Placed,
    pub hand: Hand,
    pub roof: Roof,
    /// The nave's length and width.
    pub length: [f64; 2],
    pub width: [f64; 2],
    /// Each aisle's width, the choir's length and how far each transept reaches past the aisles,
    /// shares of the nave's width, length and width.
    pub aisle: [f64; 2],
    pub choir: [f64; 2],
    pub arms: [f64; 2],
    /// The chance of two towers at the west front (else one), of a round east end (else a square
    /// one with a chapel beyond), and of a spire on the crossing tower.
    pub west: f64,
    pub apse: f64,
    pub spire: f64,
    pub lean: f64,
}

/// How tall the crossing tower and its spire stand, multiples of the nave's height.
const CROSSING: [f64; 2] = [1.7, 2.1];
const NEEDLE: [f64; 2] = [2.6, 3.0];

/// A cathedral's whole length and width at its largest, units.
fn cathedral_extent(p: &Cathedral) -> (f64, f64) {
    let w = p.width[1];
    let across = w * (1.0 + 2.0 * p.aisle[1] + 2.0 * p.arms[1]);
    let along = 1.2 * w + p.length[1] + w + p.length[1] * p.choir[1] + 0.6 * w;
    (along, across)
}

checked!(
    Cathedral,
    |p| {
        let (along, across) = cathedral_extent(p);
        Reach { x: swing(along, across, p.lean), y: swing(across, along, p.lean), tall: NEEDLE[1] * (p.roof.eaves + p.roof.pitch * p.width[1] / 2.0) }
    },
    [
        (within(p.length, 1.0, 8.0), "length"),
        (within(p.width, 0.3, 2.0), "width"),
        (within(p.aisle, 0.2, 0.7), "aisle"),
        (within(p.choir, 0.2, 0.7), "choir"),
        (within(p.arms, 0.2, 1.0), "arms"),
        (share(p.west, 0.0, 1.0), "west"),
        (share(p.apse, 0.0, 1.0), "apse"),
        (share(p.spire, 0.0, 1.0), "spire"),
        (share(p.lean, 0.0, 0.05), "lean"),
        (p.roof.check().is_ok(), "roof"),
    ]
);

pub(super) fn draw_cathedral(params: &toml::Table, seed: Seed) -> Result<Symbol, Error> {
    let p = read::<Cathedral>(CATHEDRAL, params)?;
    let (cx, mut rng) = start(CATHEDRAL, seed);
    let (l, w) = (units(&mut rng, p.length), units(&mut rng, p.width));
    let a = w * rng.range(p.aisle[0], p.aisle[1]);
    let c = l * rng.range(p.choir[0], p.choir[1]);
    let reach = w * rng.range(p.arms[0], p.arms[1]);
    let turn = out_of_true(&mut rng, p.lean);
    let at = |q: V| place([0.0, 0.0], q, turn);
    let lot = |q: V, w: f64, d: f64| Lot { c: at(q), w, d, turn };
    let nave_height = height(&p.roof, w);
    // West is left, east right; the crossing just east of the nave.
    let xc = l / 2.0 + w / 2.0;
    let east = xc + w / 2.0;
    let mut pieces = Vec::new();
    // The aisles, lower, both sides of the nave and the choir.
    for side in [-1.0, 1.0] {
        pieces.push(landmark(&p.hand, &p.roof, lot([0.0, side * (w / 2.0 + a / 2.0 - 0.05 * a)], l, a * 1.1), 0.0));
        pieces.push(landmark(&p.hand, &p.roof, lot([east + c / 2.0, side * (w / 2.0 + a / 2.0 - 0.05 * a)], c, a * 1.1), 0.0));
    }
    // The east end: round, or square with a lower chapel beyond.
    let apse = rng.unit() < p.apse;
    if apse {
        let ce = at([east + c, 0.0]);
        let r = w / 2.0;
        let arc: Vec<V> = (0..=12).map(|k| add(ce, mul(toward(turn - 0.25 + 0.5 * f64::from(k) / 12.0), r))).collect();
        let mut end = Piece::new(arc.clone(), Role::Landmark, nave_height).edged(HEAVY);
        end.faces.push(beyond(&p.hand, ce, &arc, 0.0));
        end.lines = arc.iter().step_by(3).map(|&q| vec![ce, q]).collect();
        end.line = p.roof.ridge;
        pieces.push(end);
    } else {
        let (lc, wc) = (w * rng.range(0.6, 0.9), w * rng.range(0.6, 0.8));
        pieces.push(landmark(&p.hand, &p.roof, lot([east + c + lc / 2.0 - 0.05 * lc, 0.0], lc, wc), p.roof.hips(&mut rng)));
    }
    pieces.push(landmark(&p.hand, &p.roof, lot([east + c / 2.0 - 0.02 * c, 0.0], c * 1.04, w), 0.0));
    let arms = w + 2.0 * a + 2.0 * reach;
    pieces.push(landmark(&p.hand, &p.roof, lot([xc, 0.0], w * 0.95, arms), p.roof.hips(&mut rng)));
    pieces.push(landmark(&p.hand, &p.roof, lot([0.0, 0.0], l + 0.1 * w, w), 0.0));
    // The west front: two towers over the aisles' ends, or one over the nave's.
    let two = rng.unit() < p.west;
    let towers: Vec<(V, f64)> = if two {
        let s = (a + 0.3 * w) * rng.range(1.0, 1.15);
        [-1.0, 1.0].iter().map(|side| ([-l / 2.0 - s / 2.0 + 0.2 * s, side * (w / 2.0 + a / 2.0)], s)).collect()
    } else {
        let s = w * rng.range(1.0, 1.15);
        vec![([-l / 2.0 - s / 2.0 + 0.15 * s, 0.0], s)]
    };
    let west_height = nave_height * rng.range(CROSSING[0], CROSSING[1]);
    for (q, s) in towers {
        pieces.extend(tower(&p.hand, &p.roof, at(q), s, turn, west_height, None));
    }
    let spire = (rng.unit() < p.spire).then(|| nave_height * rng.range(NEEDLE[0], NEEDLE[1]));
    pieces.extend(tower(&p.hand, &p.roof, at([xc, 0.0]), w * 1.08, turn, nave_height * rng.range(CROSSING[0], CROSSING[1]), spire));
    let placed = &p.placed;
    draw(cx, &p.hand, &mut rng, &p.slot, placed, centred(pieces, centre(placed)))
}

/// `town.guildhall`'s parameters (units; shares of the front range's).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Guildhall {
    pub slot: String,
    pub placed: Placed,
    pub hand: Hand,
    pub roof: Roof,
    /// The front range's length and depth.
    pub length: [f64; 2],
    pub width: [f64; 2],
    /// How far the court reaches back behind the front range, a share of its length.
    pub court: [f64; 2],
    /// The chance of a back range closing the court, of a lantern instead of the belfry, and of a
    /// porch on the front.
    pub closed: f64,
    pub lantern: f64,
    pub porch: f64,
    pub lean: f64,
}

/// How tall the belfry stands, a multiple of the front range's height.
const BELFRY: [f64; 2] = [1.8, 2.3];

checked!(
    Guildhall,
    |p| {
        let (along, across) = (p.length[1], p.width[1] * 1.4 + p.court[1] * p.length[1] + p.width[1]);
        Reach { x: swing(along, across, p.lean), y: swing(across, along, p.lean), tall: BELFRY[1] * (p.roof.eaves + p.roof.pitch * p.width[1] / 2.0) }
    },
    [
        (within(p.length, 0.8, 6.0), "length"),
        (within(p.width, 0.3, 2.0), "width"),
        (within(p.court, 0.2, 1.0), "court"),
        (share(p.closed, 0.0, 1.0), "closed"),
        (share(p.lantern, 0.0, 1.0), "lantern"),
        (share(p.porch, 0.0, 1.0), "porch"),
        (share(p.lean, 0.0, 0.05), "lean"),
        (p.roof.check().is_ok(), "roof"),
    ]
);

pub(super) fn draw_guildhall(params: &toml::Table, seed: Seed) -> Result<Symbol, Error> {
    let p = read::<Guildhall>(GUILDHALL, params)?;
    let (cx, mut rng) = start(GUILDHALL, seed);
    let (l, w) = (units(&mut rng, p.length), units(&mut rng, p.width));
    let depth = l * rng.range(p.court[0], p.court[1]);
    let ww = w * rng.range(0.75, 0.95);
    let turn = out_of_true(&mut rng, p.lean);
    let at = |q: V| place([0.0, 0.0], q, turn);
    let lot = |q: V, w: f64, d: f64| Lot { c: at(q), w, d, turn };
    // The front range faces down the page; the court lies behind it, up the page.
    let back = -w / 2.0 - depth;
    let mut pieces = Vec::new();
    let mut court = Piece::new(rectangle(at([0.0, -w / 2.0 - depth / 2.0]), l - 2.0 * ww + 2.0, depth + 2.0, turn), Role::Quay, 0.0);
    court.edge = DETAIL;
    pieces.push(court);
    let closed = rng.unit() < p.closed;
    if closed {
        pieces.push(landmark(&p.hand, &p.roof, lot([0.0, back - ww / 2.0 + 0.1 * ww], l, ww), p.roof.hips(&mut rng)));
    }
    for side in [-1.0, 1.0] {
        let wing = depth + 0.2 * w;
        pieces.push(landmark(&p.hand, &p.roof, lot([side * (l / 2.0 - ww / 2.0), -w / 2.0 - wing / 2.0 + 0.1 * w], ww, wing), p.roof.hips(&mut rng)));
    }
    if rng.unit() < p.porch {
        let (pw, pd) = (w * rng.range(0.4, 0.6), w * rng.range(0.25, 0.35));
        pieces.push(landmark(&p.hand, &p.roof, lot([rng.range(-0.25, 0.25) * l, w / 2.0 + pd / 2.0 - 0.1 * pd], pw, pd * 1.1), p.roof.hips(&mut rng)));
    }
    let front = landmark(&p.hand, &p.roof, lot([0.0, 0.0], l, w), p.roof.hips(&mut rng).max(0.5));
    let range_height = front.height;
    pieces.push(front);
    if rng.unit() < p.lantern {
        pieces.push(lantern(at([rng.range(-0.1, 0.1) * l, 0.0]), 0.15 * w, 1.3 * range_height));
    } else {
        let s = w * rng.range(0.5, 0.65);
        pieces.extend(tower(&p.hand, &p.roof, at([rng.range(-0.15, 0.15) * l, 0.1 * w]), s, turn, range_height * rng.range(BELFRY[0], BELFRY[1]), None));
    }
    let placed = &p.placed;
    draw(cx, &p.hand, &mut rng, &p.slot, placed, centred(pieces, centre(placed)))
}

/// `town.rotunda`'s parameters (units).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Rotunda {
    pub slot: String,
    pub placed: Placed,
    pub hand: Hand,
    pub roof: Roof,
    pub radius: [f64; 2],
    /// The lower ring round it, a share of its radius, and the chance of one.
    pub ring: [f64; 2],
    pub ringed: f64,
    /// The chance it is many-sided (eight or twelve), and then of buttresses at its corners; the
    /// chance of a porch.
    pub sided: f64,
    pub porch: f64,
}

/// How tall the drum and its lantern stand, multiples of the eaves.
const DRUM: [f64; 2] = [1.6, 2.0];

checked!(
    Rotunda,
    |p| {
        let r = p.radius[1] * (1.0 + p.ring[1]) + 0.25 * p.radius[1];
        let porch = p.radius[1] * (1.0 + 0.7);
        Reach { x: r.max(porch), y: r.max(porch), tall: DRUM[1] * p.roof.eaves + p.roof.pitch * p.radius[1] + 0.3 }
    },
    [
        (within(p.radius, 0.2, 3.0), "radius"),
        (within(p.ring, 0.1, 0.6), "ring"),
        (share(p.ringed, 0.0, 1.0), "ringed"),
        (share(p.sided, 0.0, 1.0), "sided"),
        (share(p.porch, 0.0, 1.0), "porch"),
        (p.roof.check().is_ok(), "roof"),
    ]
);

pub(super) fn draw_rotunda(params: &toml::Table, seed: Seed) -> Result<Symbol, Error> {
    let p = read::<Rotunda>(ROTUNDA, params)?;
    let (cx, mut rng) = start(ROTUNDA, seed);
    let r = units(&mut rng, p.radius);
    let c = [0.0, 0.0];
    let eaves = p.roof.eaves * CELL;
    let drum = eaves * rng.range(DRUM[0], DRUM[1]);
    let sides = if rng.unit() < p.sided { if rng.unit() < 0.5 { 8 } else { 12 } } else { ROUND };
    let turn = rng.unit() / sides as f64;
    let mut pieces = Vec::new();
    if rng.unit() < p.porch {
        let (pw, pd) = (r * rng.range(0.45, 0.6), r * rng.range(0.5, 0.7));
        pieces.push(landmark(&p.hand, &p.roof, Lot { c: [0.0, r + pd / 2.0 - 0.2 * pd], w: pw, d: pd * 1.2, turn: 0.0 }, 0.0));
    }
    if sides < ROUND {
        // Buttresses at the corners.
        for k in 0..sides {
            let d = toward(turn + k as f64 / sides as f64);
            let s = 0.14 * r;
            let mut b = Piece::new(rectangle(add(c, mul(d, r + s / 2.0)), s * 1.4, s, turn + k as f64 / sides as f64), Role::Landmark, 0.6 * drum);
            b.edge = DETAIL;
            pieces.push(b);
        }
    } else if rng.unit() < p.ringed {
        let ring = r * (1.0 + rng.range(p.ring[0], p.ring[1]));
        let mut low = pyramid(&p.hand, &p.roof, Plan { c, r: ring, n: ROUND, turn: 0.0 }, eaves + p.roof.pitch * (ring - r) / 2.0, 16);
        low.lines.clear();
        pieces.push(low);
    }
    let rise = p.roof.pitch * r * rng.range(0.8, 1.0);
    let mut top = pyramid(&p.hand, &p.roof, Plan { c, r, n: sides, turn }, drum + rise, if sides < ROUND { sides } else { 12 });
    if sides == ROUND {
        top.faces = vec![beyond(&p.hand, c, &top.body, 0.0)];
    }
    pieces.push(top);
    pieces.push(lantern(c, 0.16 * r, drum + rise + 0.3 * CELL));
    let placed = &p.placed;
    draw(cx, &p.hand, &mut rng, &p.slot, placed, centred(pieces, centre(placed)))
}

/// `town.cross`'s parameters (units).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Cross {
    pub slot: String,
    pub placed: Placed,
    pub hand: Hand,
    pub roof: Roof,
    /// How many steps, and the lowest one's radius.
    pub steps: [u32; 2],
    pub base: [f64; 2],
    /// How tall the shaft stands, and the chance of a covered cross.
    pub shaft: [f64; 2],
    pub covered: f64,
}

checked!(
    Cross,
    |p| Reach { x: p.base[1] * 1.1, y: p.base[1] * 1.1, tall: p.shaft[1].max(p.roof.eaves * 2.0 + p.roof.pitch * p.base[1]) },
    [
        (counts(p.steps, 1, 5), "steps"),
        (within(p.base, 0.2, 2.0), "base"),
        (within(p.shaft, 0.3, 4.0), "shaft"),
        (share(p.covered, 0.0, 1.0), "covered"),
        (p.roof.check().is_ok(), "roof"),
    ]
);

pub(super) fn draw_cross(params: &toml::Table, seed: Seed) -> Result<Symbol, Error> {
    let p = read::<Cross>(CROSS, params)?;
    let (cx, mut rng) = start(CROSS, seed);
    let n = pick(&mut rng, p.steps);
    let base = units(&mut rng, p.base);
    let c = [0.0, 0.0];
    let eight = rng.unit() < 0.6;
    let (sides, turn) = if eight { (8, 1.0 / 16.0) } else { (4, 1.0 / 8.0) };
    let turn = turn + rng.range(-0.02, 0.02);
    let mut pieces = Vec::new();
    // The steps, each smaller and higher than the one below; their corners on the diagonals.
    let step = base * rng.range(0.2, 0.26);
    for k in 0..n {
        let r = base - k as f64 * step;
        let mut s = Piece::new(ellipse(c, r, r, turn, sides), Role::Quay, 0.08 * CELL * f64::from(k + 1));
        s.edge = DETAIL;
        pieces.push(s);
    }
    let top = base - f64::from(n) * step;
    if rng.unit() < p.covered {
        let r = base * rng.range(0.85, 0.95);
        let h = p.roof.eaves * 2.0 * CELL + p.roof.pitch * r / 2.0;
        pieces.push(pyramid(&p.hand, &p.roof, Plan { c, r, n: 8, turn: 1.0 / 16.0 }, h, 8));
        pieces.push(lantern(c, 0.12 * r, h + 0.2 * CELL));
    } else {
        let h = units(&mut rng, p.shaft);
        let s = top.max(0.25 * base) * rng.range(0.55, 0.7);
        let mut shaft = Piece::new(rectangle(c, s, s, turn - 1.0 / 8.0), Role::Landmark, h);
        shaft.edge = HEAVY;
        pieces.push(shaft);
        // The head: a cross seen from above, its arms across the square.
        // Both arms, so the cross reads at map size as a cross and not as a dot.
        let arm = s * rng.range(2.4, 3.0);
        for t in [turn - 1.0 / 8.0, turn + 1.0 / 8.0] {
            let mut head = Piece::new(rectangle(c, arm, 0.45 * s, t), Role::Landmark, h + 0.05 * CELL);
            head.edge = HEAVY;
            pieces.push(head);
        }
    }
    let placed = &p.placed;
    draw(cx, &p.hand, &mut rng, &p.slot, placed, centred(pieces, centre(placed)))
}

/// `town.mill`'s parameters (units).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Mill {
    pub slot: String,
    pub placed: Placed,
    pub hand: Hand,
    pub roof: Roof,
    /// The tower's radius and each sail's length from the hub.
    pub radius: [f64; 2],
    pub sails: [f64; 2],
    /// The chance of a square post mill instead of a round tower, and of a shed beside.
    pub post: f64,
    pub shed: f64,
}

/// How tall the tower stands, units.
const MILL_HEIGHT: [f64; 2] = [1.6, 2.0];

checked!(
    Mill,
    |p| {
        let r = p.sails[1] + 0.2 * p.radius[1];
        let shed = p.radius[1] * 2.6 + 0.7;
        Reach { x: r.max(shed), y: r.max(shed), tall: MILL_HEIGHT[1] + 0.2 }
    },
    [
        (within(p.radius, 0.15, 1.5), "radius"),
        (within(p.sails, 0.3, 3.0), "sails"),
        (share(p.post, 0.0, 1.0), "post"),
        (share(p.shed, 0.0, 1.0), "shed"),
        (p.roof.check().is_ok(), "roof"),
    ]
);

pub(super) fn draw_mill(params: &toml::Table, seed: Seed) -> Result<Symbol, Error> {
    let p = read::<Mill>(MILL, params)?;
    let (cx, mut rng) = start(MILL, seed);
    let r = units(&mut rng, p.radius);
    let sail = units(&mut rng, p.sails).max(1.6 * r);
    let h = units(&mut rng, MILL_HEIGHT);
    let c = [0.0, 0.0];
    // The sails face their wind: the hub stands out from the body towards it.
    let facing = rng.range(0.18, 0.32);
    let hub = add(c, mul(toward(facing), r * 1.05));
    let mut pieces = Vec::new();
    if rng.unit() < p.shed {
        let (w, d) = (r * rng.range(1.2, 1.6), r * rng.range(0.8, 1.1));
        let at = add(c, mul(toward(facing + 0.5 + rng.range(-0.08, 0.08)), r + d / 2.0 + 0.1 * CELL));
        let material = p.roof.material(&mut rng);
        pieces.push(block(&p.hand, &p.roof, Lot { c: at, w, d, turn: facing + 0.25 }, p.roof.hips(&mut rng), material).edged(1.0));
    }
    if rng.unit() < p.post {
        let mut body = landmark(&p.hand, &p.roof, Lot { c, w: 1.6 * r, d: 1.2 * r, turn: facing }, 0.0);
        body.height = h * 0.85;
        pieces.push(body);
    } else {
        // A round tower under a cap turned to the wind.
        let mut tower = pyramid(&p.hand, &p.roof, Plan { c, r, n: ROUND, turn: 0.0 }, h * 0.85, 1);
        tower.lines.clear();
        pieces.push(tower);
        let mut cap = Piece::new(ellipse(c, 0.85 * r, 0.6 * r, facing, 16), Role::Landmark, h * 0.9).edged(HEAVY);
        cap.lines.push(vec![add(c, mul(toward(facing), -0.8 * r)), add(c, mul(toward(facing), 0.8 * r))]);
        cap.line = p.roof.ridge;
        pieces.push(cap);
    }
    // Four sails across the hub, each a lattice to one side of its stock.
    let spin = rng.range(0.0, 0.25);
    let width = sail * rng.range(0.2, 0.26);
    for k in 0..4 {
        let d = toward(spin + 0.25 * f64::from(k));
        let side = toward(spin + 0.25 * f64::from(k) + 0.25);
        let from = add(hub, mul(d, 0.18 * sail));
        let tip = add(hub, mul(d, sail));
        let body = vec![from, tip, add(tip, mul(side, width)), add(from, mul(side, width))];
        let mut blade = Piece::new(body, Role::Street, h).edged(DETAIL);
        for bar in 1..5 {
            let t = 0.18 + 0.82 * f64::from(bar) / 5.0;
            let q = add(hub, mul(d, t * sail));
            blade.lines.push(vec![q, add(q, mul(side, width))]);
        }
        blade.lines.push(vec![add(from, mul(side, width / 2.0)), add(tip, mul(side, width / 2.0))]);
        blade.line = DETAIL;
        pieces.push(blade);
        let mut stock = Piece::new(
            vec![add(hub, mul(side, -0.02 * sail)), add(tip, mul(side, -0.02 * sail)), add(tip, mul(side, 0.015 * sail)), add(hub, mul(side, 0.015 * sail))],
            Role::Ink,
            h + 1.0,
        );
        stock.edge = 0.0;
        pieces.push(stock);
    }
    let mut boss = Piece::new(ellipse(hub, 0.12 * r, 0.12 * r, 0.0, 8), Role::Ink, h + 2.0);
    boss.edge = 0.0;
    pieces.push(boss);
    let placed = &p.placed;
    draw(cx, &p.hand, &mut rng, &p.slot, placed, centred(pieces, centre(placed)))
}

/// `town.inn`'s parameters (units).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Inn {
    pub slot: String,
    pub placed: Placed,
    pub hand: Hand,
    pub roof: Roof,
    /// The front range's length and depth, and the yard's depth behind it.
    pub length: [f64; 2],
    pub width: [f64; 2],
    pub yard: [f64; 2],
    /// The chance of a second range down the yard's other side, of stables across its back, and
    /// of a well in it.
    pub both: f64,
    pub stables: f64,
    pub well: f64,
    pub lean: f64,
}

checked!(
    Inn,
    |p| {
        let (along, across) = (p.length[1], p.width[1] + p.yard[1] + 0.9 * p.width[1]);
        Reach { x: swing(along, across, p.lean), y: swing(across, along, p.lean), tall: p.roof.eaves * 1.4 + p.roof.pitch * p.width[1] / 2.0 + 0.3 }
    },
    [
        (within(p.length, 0.8, 6.0), "length"),
        (within(p.width, 0.3, 2.0), "width"),
        (within(p.yard, 0.3, 4.0), "yard"),
        (share(p.both, 0.0, 1.0), "both"),
        (share(p.stables, 0.0, 1.0), "stables"),
        (share(p.well, 0.0, 1.0), "well"),
        (share(p.lean, 0.0, 0.05), "lean"),
        (p.roof.check().is_ok(), "roof"),
    ]
);

pub(super) fn draw_inn(params: &toml::Table, seed: Seed) -> Result<Symbol, Error> {
    let p = read::<Inn>(INN, params)?;
    let (cx, mut rng) = start(INN, seed);
    let (l, w) = (units(&mut rng, p.length), units(&mut rng, p.width));
    let yard = units(&mut rng, p.yard);
    let turn = out_of_true(&mut rng, p.lean);
    let at = |q: V| place([0.0, 0.0], q, turn);
    let roofed = |rng: &mut Stream, q: V, w: f64, d: f64| {
        let material = p.roof.material(rng);
        let hip = p.roof.hips(rng);
        let mut piece = block(&p.hand, &p.roof, Lot { c: at(q), w, d, turn }, hip, material).edged(1.3);
        piece.height *= 1.2;
        piece
    };
    let mut pieces = Vec::new();
    // The yard behind the front range, cobbled, and the carriage way into it.
    let mut ground = Piece::new(rectangle(at([0.0, -w / 2.0 - yard / 2.0 + 1.0]), l, yard + 2.0, turn), Role::Quay, 0.0);
    ground.edge = DETAIL;
    pieces.push(ground);
    let gate = rng.range(-0.25, 0.25) * l;
    let lane = w * rng.range(0.35, 0.45);
    let mut way = Piece::new(rectangle(at([gate, 0.0]), lane, w + 2.0, turn), Role::Street, 0.0);
    way.edge = DETAIL;
    pieces.push(way);
    let (wing, side) = (w * rng.range(0.6, 0.8), if rng.unit() < 0.5 { -1.0 } else { 1.0 });
    let sides: Vec<f64> = if rng.unit() < p.both { vec![-1.0, 1.0] } else { vec![side] };
    for s in sides {
        pieces.push(roofed(&mut rng, [s * (l / 2.0 - wing / 2.0), -w / 2.0 - yard / 2.0 + 0.1 * w], wing, yard + 0.2 * w));
    }
    if rng.unit() < p.stables {
        let d = w * rng.range(0.5, 0.65);
        pieces.push(roofed(&mut rng, [0.0, -w / 2.0 - yard - d / 2.0 + 0.1 * d], l, d));
    }
    // The front range either side of the carriage way.
    let (left, right) = (-l / 2.0, l / 2.0);
    for (a, b) in [(left, gate - lane / 2.0), (gate + lane / 2.0, right)] {
        if b - a > 0.1 * CELL {
            pieces.push(roofed(&mut rng, [(a + b) / 2.0, 0.0], b - a, w));
        }
    }
    if rng.unit() < p.well {
        let q = at([rng.range(-0.2, 0.2) * l, -w / 2.0 - yard * rng.range(0.4, 0.6)]);
        let r = 0.12 * CELL;
        let mut kerb = Piece::new(ellipse(q, r, r, 0.0, 16), Role::Quay, 0.1 * CELL);
        kerb.edge = DETAIL;
        kerb.accents.push((Role::Water, ellipse(q, 0.6 * r, 0.6 * r, 0.0, 16)));
        pieces.push(kerb);
    }
    let placed = &p.placed;
    draw(cx, &p.hand, &mut rng, &p.slot, placed, centred(pieces, centre(placed)))
}

/// `town.abbey`'s parameters (units).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Abbey {
    pub slot: String,
    pub placed: Placed,
    pub hand: Hand,
    pub roof: Roof,
    /// The cloister's side (garth and walk), the ranges' depth, and how far the church reaches
    /// east past the east range.
    pub cloister: [f64; 2],
    pub range: [f64; 2],
    pub choir: [f64; 2],
    /// The chance of a fountain in the garth, of a chapter house off the east range, and of the
    /// tower at the crossing (else at the west end).
    pub fountain: f64,
    pub chapter: f64,
    pub crossing: f64,
    pub lean: f64,
}

checked!(
    Abbey,
    |p| {
        let along = 2.0 * p.range[1] + p.cloister[1] + p.choir[1] + 1.5 * p.range[1] + 0.8 * p.range[1];
        let across = 1.4 * p.range[1] + p.cloister[1] + p.range[1] + 0.3;
        Reach { x: swing(along, across, p.lean), y: swing(across, along, p.lean), tall: CROSSING[1] * (p.roof.eaves + p.roof.pitch * 1.2 * p.range[1] / 2.0) }
    },
    [
        (within(p.cloister, 0.6, 6.0), "cloister"),
        (within(p.range, 0.3, 2.0), "range"),
        (within(p.choir, 0.3, 4.0), "choir"),
        (share(p.fountain, 0.0, 1.0), "fountain"),
        (share(p.chapter, 0.0, 1.0), "chapter"),
        (share(p.crossing, 0.0, 1.0), "crossing"),
        (share(p.lean, 0.0, 0.05), "lean"),
        (p.roof.check().is_ok(), "roof"),
    ]
);

pub(super) fn draw_abbey(params: &toml::Table, seed: Seed) -> Result<Symbol, Error> {
    let p = read::<Abbey>(ABBEY, params)?;
    let (cx, mut rng) = start(ABBEY, seed);
    let g = units(&mut rng, p.cloister);
    let r = units(&mut rng, p.range);
    let choir = units(&mut rng, p.choir);
    let walk = 0.22 * g;
    let turn = out_of_true(&mut rng, p.lean);
    let at = |q: V| place([0.0, 0.0], q, turn);
    let material = p.roof.material(&mut rng);
    let range = |rng: &mut Stream, q: V, w: f64, d: f64| block(&p.hand, &p.roof, Lot { c: at(q), w, d, turn }, p.roof.hips(rng), material).edged(1.3);
    let h = g / 2.0;
    let mut pieces = Vec::new();
    // The garth, green, its paths crossing to a fountain or not.
    let mut garth = Piece::new(rectangle(at([0.0, 0.0]), g, g, turn), Role::Green, 0.0);
    garth.edge = DETAIL;
    let path = 0.06 * g;
    garth.accents.push((Role::Street, rectangle(at([0.0, 0.0]), g, path, turn)));
    garth.accents.push((Role::Street, rectangle(at([0.0, 0.0]), path, g, turn)));
    pieces.push(garth);
    if rng.unit() < p.fountain {
        let f = 0.1 * g;
        let mut basin = Piece::new(ellipse(at([0.0, 0.0]), f, f, 0.0, 16), Role::Quay, 0.1 * CELL);
        basin.edge = DETAIL;
        basin.accents.push((Role::Water, ellipse(at([0.0, 0.0]), 0.65 * f, 0.65 * f, 0.0, 16)));
        pieces.push(basin);
    }
    // The walk round the garth, under lean-to roofs.
    let lean_to = |q: V, w: f64, d: f64| {
        let mut piece = block(&p.hand, &p.roof, Lot { c: at(q), w, d, turn }, 0.0, Role::RoofSlate).edged(DETAIL);
        piece.height *= 0.6;
        piece
    };
    for (q, w, d) in [([0.0, -h + walk / 2.0], g, walk), ([0.0, h - walk / 2.0], g, walk), ([-h + walk / 2.0, 0.0], walk, g), ([h - walk / 2.0, 0.0], walk, g)]
    {
        pieces.push(lean_to(q, w, d));
    }
    // The ranges: east, south and west, the church along the north.
    let east = range(&mut rng, [h + r / 2.0, r / 2.0 - 1.0], r, g + r);
    let ranges_height = east.height;
    pieces.push(east);
    pieces.push(range(&mut rng, [0.0, h + r / 2.0], g + 2.0 * r, r));
    pieces.push(range(&mut rng, [-h - r / 2.0, r / 2.0 - 1.0], r, g + r));
    if rng.unit() < p.chapter {
        let s = 0.45 * g;
        let q = at([h + r + s * 0.85, rng.range(-0.1, 0.25) * g]);
        let mut chapter = pyramid(&p.hand, &p.roof, Plan { c: q, r: s / 2.0, n: 8, turn: turn + 1.0 / 16.0 }, ranges_height, 8);
        chapter.height = ranges_height * 1.1;
        pieces.push(chapter);
    }
    let w = 1.2 * r;
    let (west, eastend) = (-h - r, h + r + choir);
    let y = -h - w / 2.0 + 1.0;
    let nave = landmark(&p.hand, &p.roof, Lot { c: at([(west + eastend) / 2.0, y]), w: eastend - west, d: w, turn }, 0.0);
    let nave_height = nave.height;
    pieces.push(nave);
    let tower_side = w * rng.range(1.05, 1.2);
    let tall = nave_height * rng.range(CROSSING[0], CROSSING[1]);
    if rng.unit() < p.crossing {
        pieces.extend(tower(&p.hand, &p.roof, at([h + r / 2.0, y]), tower_side, turn, tall, None));
    } else {
        pieces.extend(tower(&p.hand, &p.roof, at([west - tower_side / 2.0 + 0.15 * tower_side, y]), tower_side, turn, tall, None));
    }
    let placed = &p.placed;
    draw(cx, &p.hand, &mut rng, &p.slot, placed, centred(pieces, centre(placed)))
}
