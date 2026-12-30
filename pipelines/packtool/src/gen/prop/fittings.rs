//! Stone and Timber's fittings (R4 B2), seen from above: what a dungeon's or a tavern's room is
//! fitted with. Lengths are cells (see [`super`] for how pieces become a symbol).
//!
//! - `prop.stairs`: a straight flight of steps, each its own tread a little out of true, rising
//!   one step at a time, so each step's shadow falls on the one below; stone or now and then
//!   timber, now and then with a wall along one side.
//! - `prop.ladder`: two rails and their rungs, along the box or a little off it, now and then a rung missing, now
//!   and then a coil of rope beside it.
//! - `prop.trapdoor`: a hatch of boards in its frame, with its straps and ring; now and then open,
//!   its dark shaft and the iron rungs down it showing, its lid standing up on its hinges or thrown back
//!   flat on the floor.
//! - `prop.counter`: a tavern's counter, now and then turned at one end, with mugs and plates on
//!   it and stools along its front, now and then one knocked over.
//! - `prop.rack`: a weapon rack, its spears, swords and axes leaning against its bar, now and
//!   then a shield beside it.

use fantasymapcraft_base::Seed;
use fantasymapcraft_pack::{Role, Symbol};
use serde::{Deserialize, Serialize};

use super::{
    CELL, Piece, Placed, Reach, Shade, annulus, cells, centre, checked, closed, counts, draw, ellipse, pick, place, rectangle, segment, share, solid, span,
    start, stone, toward, within,
};
use crate::Error;
use crate::generators::ink::read;
use crate::hand::{Hand, V, add, mul, perp};

pub const STAIRS: &str = "prop.stairs";
pub const LADDER: &str = "prop.ladder";
pub const TRAPDOOR: &str = "prop.trapdoor";
pub const COUNTER: &str = "prop.counter";
pub const RACK: &str = "prop.rack";

const ROUND: usize = 36;

fn hyp(a: f64, b: f64) -> f64 {
    (a * a + b * b).sqrt()
}

/// `prop.stairs`' parameters (cells).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Stairs {
    pub slot: String,
    pub placed: Placed,
    pub hand: Hand,
    pub width: [f64; 2],
    pub steps: [u32; 2],
    /// Each step's tread (along the flight) and rise.
    pub tread: [f64; 2],
    pub rise: [f64; 2],
    /// How far it is turned off the grid, at most, either way (turns); it rises one way along the box or the other.
    pub turn: f64,
    /// The chance that it is timber, and of a wall along one side.
    pub wood: f64,
    pub wall: f64,
}

checked!(
    Stairs,
    |p| Reach { body: hyp(f64::from(p.steps[1]) * p.tread[1] * 0.53, p.width[1] * 0.52 + 0.14), tall: f64::from(p.steps[1]) * p.rise[1] + 0.15 },
    [
        (within(p.width, 0.4, 2.0), "width"),
        (counts(p.steps, 2, 12), "steps"),
        (within(p.tread, 0.1, 0.6), "tread"),
        (within(p.rise, 0.05, 0.4), "rise"),
        (share(p.turn, 0.0, 0.03), "turn"),
        (share(p.wood, 0.0, 1.0), "wood"),
        (share(p.wall, 0.0, 1.0), "wall"),
    ]
);

pub(super) fn draw_stairs(params: &toml::Table, seed: Seed) -> Result<Symbol, Error> {
    let p = read::<Stairs>(STAIRS, params)?;
    let (cx, mut rng) = start(STAIRS, seed);
    let c = centre(&p.placed);
    let turn = (rng.next_u64() % 2) as f64 * 0.5 + rng.range(-p.turn, p.turn);
    let n = pick(&mut rng, p.steps);
    let (w, rise) = (cells(&mut rng, p.width), cells(&mut rng, p.rise));
    let treads: Vec<f64> = (0..n).map(|_| cells(&mut rng, p.tread)).collect();
    let length: f64 = treads.iter().sum();
    let wood = rng.unit() < p.wood;
    let role = if wood { Role::Wood } else { Role::Stone };
    let mut pieces = Vec::with_capacity(n as usize + 1);
    let mut x = -length / 2.0;
    for (k, &t) in treads.iter().enumerate() {
        // Each step a little out of true, rising from the first.
        let at = place(c, [x + t / 2.0, rng.range(-0.015, 0.015) * w], turn);
        let mut step = Piece::new(rectangle(at, t, w * rng.range(0.97, 1.0), turn + rng.range(-0.006, 0.006)), role, (k as f64 + 1.0) * rise, Shade::Flat);
        if wood {
            step.lines.push(segment(at, [0.0, -0.45 * w], [0.0, 0.45 * w], turn));
        }
        pieces.push(step);
        x += t;
    }
    if rng.unit() < p.wall {
        let side = if rng.unit() < 0.5 { 1.0 } else { -1.0 };
        let at = place(c, [0.0, side * (w / 2.0 + 0.07 * CELL)], turn);
        pieces.push(Piece::new(rectangle(at, length, 0.12 * CELL, turn), Role::Stone, f64::from(n) * rise + 0.15 * CELL, Shade::Flat));
    }
    draw(cx, &p.hand, &mut rng, &p.slot, &p.placed, pieces)
}

/// `prop.ladder`'s parameters (cells).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Ladder {
    pub slot: String,
    pub placed: Placed,
    pub hand: Hand,
    pub length: [f64; 2],
    pub width: [f64; 2],
    /// The space between rungs, and the chance that a rung is missing.
    pub rung: [f64; 2],
    pub missing: f64,
    /// The chance of a coil of rope beside it.
    pub rope: f64,
}

checked!(
    Ladder,
    |p| Reach { body: hyp(p.length[1] / 2.0, p.width[1] / 2.0 + 0.04).max(hyp(p.length[1] / 4.0 + 0.21, p.width[1] / 2.0 + 0.5)), tall: 0.14 },
    [
        (within(p.length, 0.6, 3.0), "length"),
        (within(p.width, 0.2, 0.6) && p.width[1] * 2.0 <= p.length[0], "width"),
        (within(p.rung, 0.12, 0.5), "rung"),
        (share(p.missing, 0.0, 0.5), "missing"),
        (share(p.rope, 0.0, 1.0), "rope"),
    ]
);

pub(super) fn draw_ladder(params: &toml::Table, seed: Seed) -> Result<Symbol, Error> {
    let p = read::<Ladder>(LADDER, params)?;
    let (cx, mut rng) = start(LADDER, seed);
    let c = centre(&p.placed);
    let turn = (rng.next_u64() % 2) as f64 * 0.5 + rng.range(-0.008, 0.008);
    let (l, w) = (cells(&mut rng, p.length), cells(&mut rng, p.width));
    let rail = 0.075 * CELL;
    let mut pieces = Vec::new();
    let mut x = -l / 2.0 + 0.1 * CELL;
    while x < l / 2.0 - 0.1 * CELL {
        if rng.unit() >= p.missing {
            let at = place(c, [x, 0.0], turn + rng.range(-0.005, 0.005));
            pieces.push(Piece::new(rectangle(at, 0.05 * CELL, w + rail * 0.6, turn), Role::Wood, 0.11 * CELL, Shade::Flat).of("rung"));
        }
        x += cells(&mut rng, p.rung);
    }
    for s in [-1.0, 1.0] {
        let at = place(c, [rng.range(-0.02, 0.02) * l, s * w / 2.0], turn);
        pieces.push(Piece::new(rectangle(at, l, rail, turn + rng.range(-0.003, 0.003)), Role::Wood, 0.14 * CELL, Shade::Flat).of("rail"));
    }
    if rng.unit() < p.rope {
        let r = rng.range(0.15, 0.2) * CELL;
        let s = if rng.unit() < 0.5 { 1.0 } else { -1.0 };
        let at = place(c, [rng.range(-0.25, 0.25) * l, s * (w / 2.0 + 0.08 * CELL + r)], turn);
        let mut coil = Piece::new(stone(&mut rng, at, r, 16, 0.05), Role::WallCap, 0.06 * CELL, Shade::Round { from: 0.4 });
        for k in [0.68, 0.38] {
            coil.lines.push(closed(ellipse(at, k * r, k * r, 0.0, 20)));
        }
        pieces.insert(0, coil);
    }
    draw(cx, &p.hand, &mut rng, &p.slot, &p.placed, pieces)
}

/// `prop.trapdoor`'s parameters (cells).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Trapdoor {
    pub slot: String,
    pub placed: Placed,
    pub hand: Hand,
    /// The hatch's side.
    pub side: [f64; 2],
    pub turn: f64,
    /// The chance that it stands open, and how many boards it is made of.
    pub open: f64,
    pub boards: [u32; 2],
}

checked!(
    Trapdoor,
    |p| Reach { body: 1.25 * p.side[1] + 0.03, tall: p.side[1] },
    [(within(p.side, 0.4, 1.2), "side"), (share(p.turn, 0.0, 0.125), "turn"), (share(p.open, 0.0, 1.0), "open"), (counts(p.boards, 2, 8), "boards"),]
);

/// A hatch `s` on its side at `at`, of `boards` boards, with its straps and ring.
fn hatch(at: V, s: f64, boards: u32, turn: f64, height: f64) -> Piece {
    let mut lid = Piece::new(rectangle(at, s, s, turn), Role::Wood, height, Shade::Flat);
    for b in 1..boards {
        let x = -s / 2.0 + s * f64::from(b) / f64::from(boards);
        lid.lines.push(segment(at, [x, -s / 2.0], [x, s / 2.0], turn));
    }
    for y in [-0.3, 0.3] {
        lid.accents.push((Role::Metal, solid(span(at, [-0.5 * s, y * s - 0.03 * CELL], [0.5 * s, y * s + 0.03 * CELL], turn))));
    }
    let ring = place(at, [0.0, 0.0], turn);
    lid.accents.push((Role::Metal, annulus(ellipse(ring, 0.08 * CELL, 0.08 * CELL, 0.0, 16), ellipse(ring, 0.055 * CELL, 0.055 * CELL, 0.0, 16))));
    lid
}

pub(super) fn draw_trapdoor(params: &toml::Table, seed: Seed) -> Result<Symbol, Error> {
    let p = read::<Trapdoor>(TRAPDOOR, params)?;
    let (cx, mut rng) = start(TRAPDOOR, seed);
    let c = centre(&p.placed);
    let s = cells(&mut rng, p.side);
    let turn = (rng.next_u64() % 4) as f64 * 0.25 + rng.range(-p.turn, p.turn);
    let boards = pick(&mut rng, p.boards);
    let open = rng.unit() < p.open;
    let flat = open && rng.unit() < 0.5;
    // Thrown back flat, the lid lies beside the hatch: the pair is centred on the box.
    let at = place(c, [0.0, if flat { 0.52 * s } else { 0.0 }], turn);
    let mut frame = Piece::new(rectangle(at, 1.12 * s, 1.12 * s, turn), Role::Wood, 0.02 * CELL, Shade::Flat);
    frame.lines.push(closed(rectangle(at, 1.0 * s, 1.0 * s, turn)));
    let mut pieces = Vec::with_capacity(2);
    if open {
        frame.accents.push((Role::Wall, solid(rectangle(at, s, s, turn))));
        // Iron rungs down the shaft, by the hinge.
        for y in [-0.36, -0.12] {
            frame.accents.push((Role::Joint, solid(span(at, [-0.25 * s, y * s], [0.25 * s, y * s + 0.06 * CELL], turn))));
        }
        let lid = if flat {
            hatch(place(at, [0.0, -1.14 * s], turn), s, boards, turn, 0.03 * CELL)
        } else {
            // Standing on its hinges, edge on.
            let mut lid = Piece::new(rectangle(place(at, [0.0, -0.6 * s], turn), s, 0.07 * CELL, turn), Role::Wood, s, Shade::Flat);
            lid.accents.push((Role::Metal, solid(rectangle(place(at, [0.0, -0.6 * s], turn), 0.1 * CELL, 0.09 * CELL, turn))));
            lid
        };
        pieces.push(frame);
        pieces.push(lid);
    } else {
        pieces.push(frame);
        pieces.push(hatch(at, s, boards, turn, 0.035 * CELL));
    }
    draw(cx, &p.hand, &mut rng, &p.slot, &p.placed, pieces)
}

/// `prop.counter`'s parameters (cells).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Counter {
    pub slot: String,
    pub placed: Placed,
    pub hand: Hand,
    pub length: [f64; 2],
    pub depth: [f64; 2],
    pub height: [f64; 2],
    pub turn: f64,
    /// The chance that it turns back at one end, and how far.
    pub corner: f64,
    pub back: [f64; 2],
    /// How many stools along its front, and things on it.
    pub stools: [u32; 2],
    pub things: [u32; 2],
}

checked!(
    Counter,
    |p| Reach {
        body: hyp(p.length[1] / 2.0 + 0.02, (p.depth[1] + p.back[1]) / 2.0 + 0.02).max(hyp(0.4 * p.length[1] + 0.22, p.back[1] / 2.0 + p.depth[1] / 2.0 + 0.5)),
        tall: p.height[1],
    },
    [
        (within(p.length, 1.0, 4.0), "length"),
        (within(p.depth, 0.3, 1.0) && p.depth[1] * 2.0 <= p.length[0], "depth"),
        (within(p.height, 0.4, 1.5), "height"),
        (share(p.turn, 0.0, 0.125), "turn"),
        (share(p.corner, 0.0, 1.0), "corner"),
        (within(p.back, 0.3, 1.5), "back"),
        (counts(p.stools, 0, 6), "stools"),
        (counts(p.things, 0, 8), "things"),
    ]
);

pub(super) fn draw_counter(params: &toml::Table, seed: Seed) -> Result<Symbol, Error> {
    let p = read::<Counter>(COUNTER, params)?;
    let (cx, mut rng) = start(COUNTER, seed);
    let c = centre(&p.placed);
    let turn = rng.range(-p.turn, p.turn);
    let (l, d, height) = (cells(&mut rng, p.length), cells(&mut rng, p.depth), cells(&mut rng, p.height));
    let corner = rng.unit() < p.corner;
    let back = if corner { cells(&mut rng, p.back) } else { 0.0 };
    // The front (where the stools stand) is +y; a turned end runs back, so the whole is centred.
    let o = place(c, [0.0, back / 2.0], turn);
    let mut pieces = Vec::new();
    let r = rng.range(0.14, 0.17) * CELL;
    let wanted = pick(&mut rng, p.stools);
    let room = 0.8 * l;
    let n = wanted.min((room / (2.9 * r)) as u32);
    for k in 0..n {
        let x = -room / 2.0 + room * (f64::from(k) + 0.5) / f64::from(n) + rng.range(-0.25, 0.25) * r;
        let at = place(o, [x, d / 2.0 + rng.range(0.1, 0.16) * CELL + r], turn);
        let stool = if rng.unit() < 0.15 {
            // Knocked over, lying on its side.
            Piece::new(rectangle(at, 2.0 * r, 0.9 * r, rng.unit()), Role::Wood, 0.9 * r, Shade::Flat)
        } else {
            let mut seat = Piece::new(ellipse(at, r, r, 0.0, ROUND), Role::Wood, 0.6 * height, Shade::Round { from: 0.55 });
            seat.lines.push(closed(ellipse(at, 0.6 * r, 0.6 * r, 0.0, 20)));
            seat
        };
        pieces.push(stool.of("stool"));
    }
    if corner {
        let e = if rng.unit() < 0.5 { 1.0 } else { -1.0 };
        let (x0, x1) = (e * (l / 2.0 - d), e * l / 2.0);
        pieces.push(Piece::new(span(o, [x0.min(x1), -d / 2.0 - back], [x0.max(x1), -d / 2.0 + 0.01 * CELL], turn), Role::Wood, height, Shade::Flat));
    }
    let mut top = Piece::new(rectangle(o, l, d, turn), Role::Wood, height, Shade::Flat);
    top.lines.push(segment(o, [-l / 2.0, 0.3 * d], [l / 2.0, 0.3 * d], turn));
    for _ in 0..pick(&mut rng, p.things) {
        let at = place(o, [rng.range(-0.45, 0.45) * l, rng.range(-0.25, 0.25) * d], turn);
        if rng.unit() < 0.6 {
            let m = rng.range(0.045, 0.06) * CELL;
            top.accents.push((Role::Metal, solid(ellipse(at, m, m, 0.0, 14))));
            top.accents.push((Role::Wall, solid(ellipse(at, 0.65 * m, 0.65 * m, 0.0, 12))));
        } else {
            let m = rng.range(0.07, 0.09) * CELL;
            top.accents.push((Role::WallCap, solid(ellipse(at, m, m, 0.0, 16))));
        }
    }
    pieces.push(top);
    draw(cx, &p.hand, &mut rng, &p.slot, &p.placed, pieces)
}

/// `prop.rack`'s parameters (cells).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Rack {
    pub slot: String,
    pub placed: Placed,
    pub hand: Hand,
    pub length: [f64; 2],
    pub height: [f64; 2],
    pub weapons: [u32; 2],
    /// The chance of a shield leaning beside it.
    pub shield: f64,
}

checked!(
    Rack,
    |p| Reach { body: hyp(p.length[1] / 2.0 + 0.6, 0.62), tall: p.height[1] + 0.05 },
    [
        (within(p.length, 0.6, 2.0), "length"),
        (within(p.height, 0.5, 1.5), "height"),
        (counts(p.weapons, 1, 8), "weapons"),
        (share(p.shield, 0.0, 1.0), "shield"),
    ]
);

/// The weapons a rack holds, in turn: a spear, a sword, an axe.
#[derive(Clone, Copy)]
enum Arm {
    Spear,
    Sword,
    Axe,
}

pub(super) fn draw_rack(params: &toml::Table, seed: Seed) -> Result<Symbol, Error> {
    let p = read::<Rack>(RACK, params)?;
    let (cx, mut rng) = start(RACK, seed);
    let c = centre(&p.placed);
    let turn = rng.range(-0.02, 0.02);
    let (l, h) = (cells(&mut rng, p.length), cells(&mut rng, p.height));
    let bar_y = -0.48 * CELL;
    let mut pieces = Vec::new();
    // The weapons lean on the bar from the front, their heads or points on the floor.
    let n = pick(&mut rng, p.weapons).min((l / (0.34 * CELL)) as u32).max(1);
    for k in 0..n {
        let x = -l / 2.0 + l * (f64::from(k) + 0.5) / f64::from(n) + rng.range(-0.01, 0.01) * CELL;
        let lean = turn + 0.25 + rng.range(-0.005, 0.005);
        let dir = toward(lean);
        let root = place(c, [x, bar_y - 0.06 * CELL], turn);
        let arm = [Arm::Spear, Arm::Sword, Arm::Axe][(rng.next_u64() % 3) as usize];
        let reach = match arm {
            Arm::Spear => rng.range(0.9, 1.05),
            Arm::Sword => rng.range(0.6, 0.75),
            Arm::Axe => rng.range(0.7, 0.85),
        } * CELL;
        let tip = add(root, mul(dir, reach));
        let along = |t: f64| add(root, mul(dir, t * reach));
        let across = perp(dir);
        let shaft_w = if matches!(arm, Arm::Sword) { 0.045 } else { 0.055 } * CELL;
        let shaft_end = if matches!(arm, Arm::Sword) { 0.28 } else { 1.0 };
        let shaft = band(root, along(shaft_end), shaft_w);
        pieces.push(Piece::new(shaft, Role::Wood, 0.85 * h, Shade::Flat).of("shaft"));
        let head = match arm {
            Arm::Spear => vec![along(0.8), add(along(0.88), mul(across, 0.055 * CELL)), tip, add(along(0.88), mul(across, -0.055 * CELL))],
            Arm::Sword => {
                let blade = 0.035 * CELL;
                let mut b = band(along(0.3), along(0.95), 2.0 * blade);
                b.insert(2, tip);
                b
            }
            Arm::Axe => {
                let s = if rng.unit() < 0.5 { 1.0 } else { -1.0 };
                vec![
                    add(along(0.78), mul(across, s * 0.02 * CELL)),
                    add(along(0.74), mul(across, s * 0.11 * CELL)),
                    add(tip, mul(across, s * 0.12 * CELL)),
                    add(tip, mul(across, s * 0.02 * CELL)),
                ]
            }
        };
        pieces.push(Piece::new(head, Role::Metal, 0.86 * h, Shade::Flat).of("head"));
        if matches!(arm, Arm::Sword) {
            pieces.push(
                Piece::new(
                    band(add(along(0.28), mul(across, -0.08 * CELL)), add(along(0.28), mul(across, 0.08 * CELL)), 0.035 * CELL),
                    Role::Metal,
                    0.87 * h,
                    Shade::Flat,
                )
                .of("guard"),
            );
        }
    }
    let mut bar = Piece::new(rectangle(place(c, [0.0, bar_y], turn), l, 0.1 * CELL, turn), Role::Wood, h, Shade::Flat);
    bar.lines.push(segment(place(c, [0.0, bar_y], turn), [-l / 2.0, 0.0], [l / 2.0, 0.0], turn));
    pieces.push(bar);
    for s in [-1.0, 1.0] {
        pieces.push(
            Piece::new(
                rectangle(place(c, [s * (l / 2.0 + 0.05 * CELL), bar_y], turn), 0.14 * CELL, 0.14 * CELL, turn),
                Role::Wood,
                h + 0.05 * CELL,
                Shade::Flat,
            )
            .of("post"),
        );
    }
    if rng.unit() < p.shield {
        let s = if rng.unit() < 0.5 { 1.0 } else { -1.0 };
        let r = rng.range(0.19, 0.23) * CELL;
        let at = place(c, [s * (l / 2.0 + 0.12 * CELL + r), bar_y + 0.3 * CELL], turn);
        let mut shield = Piece::new(ellipse(at, r, r, 0.0, ROUND), Role::Wood, 0.5 * h, Shade::Round { from: 0.5 });
        shield.accents.push((Role::Metal, annulus(ellipse(at, r, r, 0.0, ROUND), ellipse(at, 0.85 * r, 0.85 * r, 0.0, ROUND))));
        shield.accents.push((Role::Metal, solid(ellipse(at, 0.22 * r, 0.22 * r, 0.0, 14))));
        pieces.insert(0, shield);
    }
    draw(cx, &p.hand, &mut rng, &p.slot, &p.placed, pieces)
}

/// A band `w` wide from `a` to `b`.
fn band(a: V, b: V, w: f64) -> Vec<V> {
    let d = [b[0] - a[0], b[1] - a[1]];
    let l = hyp(d[0], d[1]).max(1.0);
    let n = mul(perp([d[0] / l, d[1] / l]), w / 2.0);
    vec![add(a, n), add(b, n), add(b, mul(n, -1.0)), add(a, mul(n, -1.0))]
}
