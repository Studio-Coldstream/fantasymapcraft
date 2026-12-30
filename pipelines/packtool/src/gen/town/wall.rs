//! Market Town's town wall, piece by piece (N-C-02), seen from above (see [`super`] for how
//! pieces become a symbol); lengths are units. The wall is heavy ink (05 §4.2), merlons along its
//! field side (up the page), its shadow cast towards the town or the field as the light falls.
//! Pieces join by overlapping: each ends a little inside its box. A stated limit: every piece is
//! anchored at its box's middle and its length and bend are seeded, so a wall is joined by placing
//! pieces to overlap; there is no anchor at a piece's ends to snap the next one to yet, and no test
//! holds that placed pieces join without a gap.
//!
//! - `town.wall`: a length of wall, bent a little at a joint, or (as the theme's corner slot
//!   gives it) turning a corner towards the town; now and then buttressed on its town side, or
//!   with a stair up it.
//! - `town.tower`: a round tower astride the wall, its stubs either side (the wall bending a
//!   little at it); under a cone roof, or now and then open, its parapet crenellated round a
//!   sandstone floor; now and then square, under a pyramid roof.
//! - `town.gate`: a gatehouse over the street, which runs through the wall: two towers flanking
//!   it (round or square), or now and then one gate tower astride it.

use fantasymapcraft_base::Seed;
use fantasymapcraft_pack::{Role, Symbol};
use serde::{Deserialize, Serialize};

use super::{CELL, HEAVY, Lot, Piece, ROUND, Reach, Roof, band, block, centred, checked, cone, draw, share, units, within};
use crate::Error;
use crate::generators::ink::read;
use crate::generators::prop::{Placed, centre, ellipse, rectangle, start, toward};
use crate::hand::{Hand, V, add, length, mul, perp, sub};
use crate::rng::Stream;

pub const WALL: &str = "town.wall";
pub const TOWER: &str = "town.tower";
pub const GATE: &str = "town.gate";

/// What every wall piece shares (units): the wall's thickness and height, and its merlons' pitch
/// along the field side (each merlon half the pitch long and a third of it deep).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Masonry {
    pub thickness: [f64; 2],
    pub height: [f64; 2],
    pub merlon: f64,
}

impl Masonry {
    fn check(&self) -> bool {
        within(self.thickness, 0.05, 0.6) && within(self.height, 0.1, 2.0) && share(self.merlon, 0.1, 1.0)
    }

    /// How far a wall's band and its merlons reach out from its line, units.
    fn reach(&self) -> f64 {
        self.thickness[1] / 2.0 + self.merlon / 3.0
    }
}

/// A wall drawn: its thickness and height, quanta.
#[derive(Clone, Copy)]
struct Course {
    t: f64,
    h: f64,
    merlon: f64,
}

impl Course {
    fn new(rng: &mut Stream, m: &Masonry) -> Course {
        Course { t: units(rng, m.thickness), h: units(rng, m.height), merlon: m.merlon * CELL }
    }

    /// The wall along `path`: its band in ink, then its merlons along its field side (the side
    /// the path's left normal points away from: up the page for a path running right).
    fn along(self, path: &[V]) -> Vec<Piece> {
        let mut out = vec![Piece::new(band(path, self.t), Role::Ink, self.h)];
        for w in path.windows(2) {
            let (a, b) = (w[0], w[1]);
            let run = length(sub(b, a));
            if run <= 0.0 {
                continue;
            }
            let d = mul(sub(b, a), 1.0 / run);
            let out_side = mul(perp(d), -1.0);
            let n = (run / self.merlon).floor() as usize;
            let start = (run - n as f64 * self.merlon) / 2.0 + self.merlon / 2.0;
            for k in 0..n {
                let at = add(add(a, mul(d, start + k as f64 * self.merlon)), mul(out_side, self.t / 2.0 + self.merlon / 6.0 - 1.0));
                let turn_d = rectangle_turned(at, d, self.merlon / 2.0, self.merlon / 3.0);
                out.push(Piece::new(turn_d, Role::Ink, self.h).edged(0.0));
            }
        }
        out
    }
}

/// A rectangle `w` along `d` (a unit vector) by `h` across it, round `c`.
fn rectangle_turned(c: V, d: V, w: f64, h: f64) -> Vec<V> {
    let n = perp(d);
    let (a, b) = (mul(d, w / 2.0), mul(n, h / 2.0));
    vec![sub(sub(c, a), b), sub(add(c, a), b), add(add(c, a), b), add(sub(c, a), b)]
}

/// `town.wall`'s parameters (units).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Wall {
    pub slot: String,
    pub placed: Placed,
    pub hand: Hand,
    pub masonry: Masonry,
    pub length: [f64; 2],
    /// The most the wall bends at its joint, in turns, and the chance it turns a corner instead,
    /// always towards its town side (down the page), so a town's corners are drawn alike.
    pub kink: f64,
    pub corner: f64,
    /// The chance of buttresses on its town side, and of a stair up it.
    pub buttress: f64,
    pub stair: f64,
}

/// A corner's turn, from and to, and how far along the wall it stands (a share of its length):
/// the arm after it is short, so a corner keeps to its box.
const CORNER: [f64; 2] = [0.2, 0.25];
const CORNER_AT: [f64; 2] = [0.6, 0.72];

checked!(
    Wall,
    |p| {
        let arm = if p.corner > 0.0 { (1.0 - CORNER_AT[0]) * p.length[1] } else { 6.3 * p.kink * p.length[1] };
        Reach { x: p.length[1] / 2.0 + p.masonry.reach(), y: arm / 2.0 + p.masonry.reach() + BUTTRESS, tall: p.masonry.height[1] }
    },
    [
        (p.masonry.check(), "masonry"),
        (within(p.length, 0.5, 8.0), "length"),
        (share(p.kink, 0.0, 0.05), "kink"),
        (share(p.corner, 0.0, 1.0), "corner"),
        (share(p.buttress, 0.0, 1.0), "buttress"),
        (share(p.stair, 0.0, 1.0), "stair"),
    ]
);

/// How far a buttress or a stair stands out from the wall's town side, units.
const BUTTRESS: f64 = 0.2;

pub(super) fn draw_wall(params: &toml::Table, seed: Seed) -> Result<Symbol, Error> {
    let p = read::<Wall>(WALL, params)?;
    let (cx, mut rng) = start(WALL, seed);
    let course = Course::new(&mut rng, &p.masonry);
    let l = units(&mut rng, p.length);
    let (at, turn) = if rng.unit() < p.corner {
        (rng.range(CORNER_AT[0], CORNER_AT[1]), rng.range(CORNER[0], CORNER[1]))
    } else {
        (rng.range(0.3, 0.7), rng.range(-p.kink, p.kink))
    };
    let joint = [at * l, 0.0];
    let path = vec![[0.0, 0.0], joint, add(joint, mul(toward(turn), (1.0 - at) * l))];
    let mut pieces = Vec::new();
    // Buttresses and the stair stand on the town side (down the page), under the wall's band.
    let along = |k: f64| -> (V, V) {
        let s = k * l;
        let (a, b) = if s <= at * l { (path[0], path[1]) } else { (path[1], path[2]) };
        let d = mul(sub(b, a), 1.0 / length(sub(b, a)).max(1.0));
        let from = if s <= at * l { add(a, mul(d, s)) } else { add(a, mul(d, s - at * l)) };
        (from, d)
    };
    if rng.unit() < p.buttress {
        let n = 1 + (rng.next_u64() % 3) as usize;
        for k in 0..n {
            let (q, d) = along((k as f64 + rng.range(0.3, 0.7)) / n as f64);
            let size = BUTTRESS * CELL * rng.range(0.6, 1.0);
            let c = add(q, mul(perp(d), course.t / 2.0 + size / 2.0 - 1.0));
            pieces.push(Piece::new(rectangle_turned(c, d, size * 0.8, size), Role::Ink, 0.7 * course.h));
        }
    } else if rng.unit() < p.stair {
        let (q, d) = along(rng.range(0.2, 0.45));
        let (run, wide) = (rng.range(0.15, 0.22) * l, BUTTRESS * CELL * rng.range(0.6, 0.9));
        let c = add(add(q, mul(d, run / 2.0)), mul(perp(d), course.t / 2.0 + wide / 2.0 - 1.0));
        let mut stair = Piece::new(rectangle_turned(c, d, run, wide), Role::Quay, 0.6 * course.h);
        let steps = (run / (0.07 * CELL)).floor() as usize;
        for k in 1..steps {
            let s = add(c, mul(d, -run / 2.0 + k as f64 * run / steps as f64));
            stair.lines.push(vec![add(s, mul(perp(d), -wide / 2.0)), add(s, mul(perp(d), wide / 2.0))]);
        }
        pieces.push(stair);
    }
    pieces.extend(course.along(&path));
    let placed = &p.placed;
    draw(cx, &p.hand, &mut rng, &p.slot, placed, centred(pieces, centre(placed)))
}

/// `town.tower`'s parameters (units).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Tower {
    pub slot: String,
    pub placed: Placed,
    pub hand: Hand,
    pub roof: Roof,
    pub masonry: Masonry,
    pub radius: [f64; 2],
    /// How far the wall runs out of it each side, and the most it bends at it (turns).
    pub stub: [f64; 2],
    pub bend: f64,
    /// How tall it stands, as a multiple of the wall.
    pub rise: [f64; 2],
    /// The chance it is open (crenellated round its floor) rather than roofed, and square
    /// rather than round.
    pub open: f64,
    pub square: f64,
}

checked!(
    Tower,
    |p| Reach {
        // The stubs either side, or the tower itself (a square one turned a little: within √2 of
        // its half side), whichever reaches further.
        x: (p.stub[1] + p.radius[1] * 0.2 + p.masonry.reach()).max(p.radius[1] * 1.42),
        y: (p.radius[1] * 1.42).max(6.3 * p.bend * p.stub[1] + p.masonry.reach()),
        tall: p.masonry.height[1] * p.rise[1] + p.roof.pitch * p.radius[1] * 1.42,
    },
    [
        (p.masonry.check(), "masonry"),
        (p.roof.check().is_ok(), "roof"),
        (within(p.radius, 0.1, 1.5), "radius"),
        (within(p.stub, 0.1, 4.0), "stub"),
        (share(p.bend, 0.0, 0.05), "bend"),
        (within(p.rise, 1.0, 3.0), "rise"),
        (share(p.open, 0.0, 1.0), "open"),
        (share(p.square, 0.0, 1.0), "square"),
    ]
);

pub(super) fn draw_tower(params: &toml::Table, seed: Seed) -> Result<Symbol, Error> {
    let p = read::<Tower>(TOWER, params)?;
    let (cx, mut rng) = start(TOWER, seed);
    let course = Course::new(&mut rng, &p.masonry);
    let r = units(&mut rng, p.radius);
    let (left, right) = (units(&mut rng, p.stub), units(&mut rng, p.stub));
    let bend = rng.range(-p.bend, p.bend);
    let c = [0.0, 0.0];
    let mut pieces = course.along(&[add(c, mul(toward(0.5 + bend), left + 0.2 * r)), c, add(c, mul(toward(-bend), right + 0.2 * r))]);
    let height = course.h * rng.range(p.rise[0], p.rise[1]);
    let (square, open) = (rng.unit() < p.square, rng.unit() < p.open);
    let covering = p.roof.material(&mut rng);
    pieces.extend(tower(&p.hand, &p.roof, &mut rng, Keep { c, r, height, square, open, covering }));
    let placed = &p.placed;
    draw(cx, &p.hand, &mut rng, &p.slot, placed, centred(pieces, centre(placed)))
}

/// A tower drawn: its middle, its radius (or half side), its height (quanta), its form and its
/// roof's covering.
#[derive(Clone, Copy)]
struct Keep {
    c: V,
    r: f64,
    height: f64,
    square: bool,
    open: bool,
    covering: Role,
}

/// A tower of radius (or half side) `r` round `c`, `height` tall: its ink walls, then a roof (a
/// cone over a round one, a pyramid over a square one, in the preset's covering) or, `open`, its
/// sandstone floor inside a parapet notched with crenels.
fn tower(hand: &Hand, roof: &Roof, rng: &mut Stream, keep: Keep) -> Vec<Piece> {
    let Keep { c, r, height, square, open, covering } = keep;
    let turn = rng.range(-0.02, 0.02);
    let outline = |r: f64| if square { rectangle(c, 2.0 * r, 2.0 * r, turn) } else { ellipse(c, r, r, 0.0, ROUND) };
    let mut walls = Piece::new(outline(r), Role::Ink, height).edged(HEAVY);
    if open {
        let inner = 0.72 * r;
        walls.accents.push((Role::Landmark, outline(inner)));
        // The crenels: gaps in the parapet, showing the floor's sandstone.
        let n = if square { 8 } else { 10 + (rng.next_u64() % 4) as usize };
        let start = rng.unit();
        for k in 0..n {
            let d = toward(start + k as f64 / n as f64);
            let at = add(c, mul(d, (inner + r) / 2.0));
            walls.accents.push((Role::Landmark, rectangle_turned(at, perp(d), 0.18 * r, 0.34 * r)));
        }
        return vec![walls];
    }
    if square {
        let mut top = block(hand, roof, Lot { c, w: 1.84 * r, d: 1.84 * r, turn }, 1.0, covering);
        top.height = height + roof.pitch * r;
        vec![walls, top]
    } else {
        vec![walls, cone(hand, c, 0.92 * r, height, roof.pitch * r, covering)]
    }
}

/// `town.gate`'s parameters (units).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Gate {
    pub slot: String,
    pub placed: Placed,
    pub hand: Hand,
    pub roof: Roof,
    pub masonry: Masonry,
    /// The gateway's width and the gatehouse's depth through the wall.
    pub passage: [f64; 2],
    pub depth: [f64; 2],
    /// The flanking towers' radius, the chance they are round rather than square, and the chance
    /// of one gate tower astride the street instead of two flanking it.
    pub radius: [f64; 2],
    pub round: f64,
    pub single: f64,
    /// How far the wall runs out each side, and the street each way.
    pub stub: [f64; 2],
    pub street: [f64; 2],
}

checked!(
    Gate,
    |p| Reach {
        // A flanking tower's middle is a radius out from the passage, and a square one turned a
        // little reaches past its half side (by under a tenth of it at 0.02 of a turn).
        x: p.passage[1] / 2.0 + 2.2 * p.radius[1] + p.stub[1],
        y: (p.depth[1] / 2.0 + p.street[1]).max(1.42 * p.radius[1]).max(p.passage[1]),
        // The gate tower, twice the wall; or a flanking tower and its roof.
        tall: p.masonry.height[1] * GATE_TOWER.max(FLANK[1]) + p.roof.pitch * p.radius[1],
    },
    [
        (p.masonry.check(), "masonry"),
        (p.roof.check().is_ok(), "roof"),
        (within(p.passage, 0.1, 1.5), "passage"),
        (within(p.depth, 0.1, 2.0), "depth"),
        (within(p.radius, 0.1, 1.0), "radius"),
        (share(p.round, 0.0, 1.0), "round"),
        (share(p.single, 0.0, 1.0), "single"),
        (within(p.stub, 0.1, 3.0), "stub"),
        (within(p.street, 0.1, 2.0), "street"),
    ]
);

/// How tall a gate tower stands, and a flanking tower, as multiples of the wall.
const GATE_TOWER: f64 = 2.0;
const FLANK: [f64; 2] = [1.5, 1.9];

pub(super) fn draw_gate(params: &toml::Table, seed: Seed) -> Result<Symbol, Error> {
    let p = read::<Gate>(GATE, params)?;
    let (cx, mut rng) = start(GATE, seed);
    let course = Course::new(&mut rng, &p.masonry);
    let (gap, depth) = (units(&mut rng, p.passage), units(&mut rng, p.depth));
    let street = units(&mut rng, p.street);
    let mut road = Piece::new(rectangle([0.0, 0.0], gap, depth + 2.0 * street, 0.0), Role::Street, 0.0);
    road.edge = super::DETAIL;
    let mut pieces = vec![road];
    let single = rng.unit() < p.single;
    let r = units(&mut rng, p.radius);
    let span = if single { gap / 2.0 + 0.6 * r } else { gap / 2.0 + r };
    let (left, right) = (units(&mut rng, p.stub), units(&mut rng, p.stub));
    pieces.extend(course.along(&[[-span - left, 0.0], [-span + 0.1 * r, 0.0]]));
    pieces.extend(course.along(&[[span - 0.1 * r, 0.0], [span + right, 0.0]]));
    if single {
        let side = gap + 1.4 * r;
        let mut house = block(&p.hand, &p.roof, Lot { c: [0.0, 0.0], w: side, d: depth.max(0.9 * side), turn: 0.0 }, 1.0, Role::Landmark).edged(HEAVY);
        house.height = GATE_TOWER * course.h;
        pieces.push(house);
    } else {
        let mut house = block(&p.hand, &p.roof, Lot { c: [0.0, 0.0], w: gap + r, d: depth, turn: 0.0 }, p.roof.hips(&mut rng), Role::Landmark).edged(HEAVY);
        house.height = 1.3 * course.h;
        pieces.push(house);
        let round = rng.unit() < p.round;
        let covering = p.roof.material(&mut rng);
        for side in [-1.0, 1.0] {
            let height = course.h * rng.range(FLANK[0], FLANK[1]);
            pieces.extend(tower(&p.hand, &p.roof, &mut rng, Keep { c: [side * (gap / 2.0 + r), 0.0], r, height, square: !round, open: false, covering }));
        }
    }
    let placed = &p.placed;
    draw(cx, &p.hand, &mut rng, &p.slot, placed, centred(pieces, centre(placed)))
}
