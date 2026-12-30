//! Stone and Timber's wooden props, in `wood` with iron (`metal`) fittings, seen from above.
//! Each module-level function draws one generator's pieces (see [`super`] for how pieces become
//! a symbol); lengths are cells.
//!
//! - `prop.barrel`: a barrel, standing (a lid of staves inside an iron hoop, its bulging staves
//!   shaded outside it) or now and then lying on its side; standing, either its lid is off and
//!   leans against it or lies flat beside it, or a small cask or two stand beside it.
//! - `prop.crate`: a crate, now and then two side by side, now and then a smaller one stacked on
//!   the first, each a lid of boards in a frame, sometimes braced across, iron at the corners; a
//!   lone one now and then open, packed with straw, its lid leaning against a side.
//! - `prop.chest`: a chest with iron straps, a lock and now and then handles, now and then open, its lid standing up,
//!   leaning back or lying open behind it and its dark inside showing.
//! - `prop.table`: a long table or (now and then) a round one, its boards and a few things on it,
//!   with chairs drawn up: a long table's in pairs facing across it (usually four, up to six), a
//!   round table's spaced round it, each a little out of true. With `bare` (R7 B5's table set, whose
//!   chairs are placed on the map) a long table alone, no chairs and never round.
//! - `prop.chair`: a chair with its back (now and then its arms), or a stool, square (its three or
//!   four legs splayed past its corners) or round; turned any way, or with `turn` at most that much
//!   either way, its back up its box (the table set's chairs, which must face their table).
//! - `prop.bench`: a bench of one board or two, now and then with a back.
//! - `prop.bed`: a bed frame with its headboard, mattress, pillows and blanket, single or wide,
//!   now and then with a chest at its foot or a stool by its head (a candle on it).
//! - `prop.bookshelf`: a shelf of books of every width, now and then two in line (a gap between
//!   them, each its own depth) or two round a
//!   corner, now and then a book lying in front.

use fantasymapcraft_base::Seed;
use fantasymapcraft_pack::{Role, Symbol};
use serde::{Deserialize, Serialize};

use super::{
    CELL, Piece, Placed, Reach, Shade, annulus, beside, cells, centre, checked, closed, counts, draw, ellipse, pick, place, rectangle, segment, share, solid,
    span, start, toward, within,
};
use crate::Error;
use crate::generators::ink::read;
use crate::hand::{Hand, V, add, length, mul, sub};

pub const BARREL: &str = "prop.barrel";
pub const CRATE: &str = "prop.crate";
pub const CHEST: &str = "prop.chest";
pub const TABLE: &str = "prop.table";
pub const CHAIR: &str = "prop.chair";
pub const BENCH: &str = "prop.bench";
pub const BED: &str = "prop.bed";
pub const BOOKSHELF: &str = "prop.bookshelf";

/// Points round a circle of a barrel's or a stool's size.
const ROUND: usize = 40;

/// `prop.barrel`'s parameters (cells).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Barrel {
    pub slot: String,
    pub placed: Placed,
    pub hand: Hand,
    /// The barrel's radius, from and to.
    pub radius: [f64; 2],
    /// How tall it is standing.
    pub height: [f64; 2],
    /// The chance that it lies on its side, and then its length, as a multiple of its radius.
    pub lying: f64,
    pub length: [f64; 2],
    /// The chance, standing, that its lid is off, leaning against it or flat beside it (and its
    /// dark inside shows).
    pub lid: f64,
    /// Standing with its lid on, a small cask stands beside it: its radius as a share of the
    /// barrel's, from and to, and the chance of a second.
    pub cask: [f64; 2],
    pub second: f64,
}

checked!(
    Barrel,
    // The farthest of: a cask out beside it, a lying barrel's end corners, the lid flat beside it; and
    // the tallest of a standing barrel, a lying one, a cask and the lid.
    |p| Reach {
        body: p.radius[1] * (1.12 + 2.0 * p.cask[1]).max(((p.length[1] / 2.0) * (p.length[1] / 2.0) + 0.72 * 0.72).sqrt()).max(2.62),
        tall: p.height[1].max(p.radius[1] * 1.45f64.max(1.6 * p.cask[1]).max(0.9)),
    },
    [
        (within(p.radius, 0.1, 1.0), "radius"),
        (within(p.height, 0.1, 2.0), "height"),
        (share(p.lying, 0.0, 1.0), "lying"),
        (within(p.length, 1.5, 3.5), "length"),
        (share(p.lid, 0.0, 1.0), "lid"),
        (within(p.cask, 0.15, 0.6), "cask"),
        (share(p.second, 0.0, 1.0), "second"),
    ]
);

pub(super) fn draw_barrel(params: &toml::Table, seed: Seed) -> Result<Symbol, Error> {
    let p = read::<Barrel>(BARREL, params)?;
    let (cx, mut rng) = start(BARREL, seed);
    let c = centre(&p.placed);
    let r = cells(&mut rng, p.radius);
    let mut pieces = Vec::with_capacity(2);
    if rng.unit() < p.lying {
        let along = rng.unit();
        pieces.push(lying(&mut rng, &p, c, r, along));
    } else if rng.unit() < p.lid {
        let mut barrel = standing(&mut rng, &p, c, r, false);
        let inside = 0.72 * r;
        barrel.accents.push((Role::Wall, solid(ellipse(c, inside, inside, 0.0, ROUND))));
        let turn = rng.unit();
        // The lid leans against it, or (half the time) lies flat on the floor beside it.
        let lid = if rng.unit() < 0.5 {
            let at = add(c, mul(toward(turn), r));
            let mut lid = Piece::new(ellipse(at, 0.68 * r, 0.3 * r, turn + 0.25, ROUND), Role::Wood, 0.9 * r, Shade::Flat);
            lid.lines.push(segment(at, [-0.5 * r, 0.0], [0.5 * r, 0.0], turn + 0.25));
            lid
        } else {
            let size = 0.8 * r;
            let at = beside(c, r, size, rng.range(0.0, 0.2) * r, turn);
            let across = rng.unit();
            let mut lid = Piece::new(ellipse(at, size, size, 0.0, ROUND), Role::Wood, 0.08 * r, Shade::Flat);
            for k in [-0.5, 0.0, 0.5] {
                let half = size * (1.0f64 - k * k).sqrt();
                lid.lines.push(segment(at, [-half, k * size], [half, k * size], across));
            }
            lid
        };
        pieces.push(lid);
        pieces.push(barrel);
    } else {
        pieces.push(standing(&mut rng, &p, c, r, true));
        let first = rng.unit();
        let casks = if rng.unit() < p.second { 2 } else { 1 };
        for k in 0..casks {
            let s = r * rng.range(p.cask[0], p.cask[1]);
            let turn = first + f64::from(k) * rng.range(0.2, 0.4);
            let at = beside(c, r, s, rng.range(0.0, 0.12) * r, turn);
            let mut cask = Piece::new(ellipse(at, s, s, 0.0, ROUND), Role::Wood, 1.6 * s, Shade::Round { from: 0.45 });
            cask.accents.push((Role::Metal, annulus(ellipse(at, 0.95 * s, 0.95 * s, 0.0, ROUND), ellipse(at, 0.8 * s, 0.8 * s, 0.0, ROUND))));
            pieces.insert(0, cask);
        }
    }
    draw(cx, &p.hand, &mut rng, &p.slot, &p.placed, pieces)
}

/// A standing barrel: two hoops and, with its `lid` on, the lid's staves and now and then a bung.
fn standing(rng: &mut crate::rng::Stream, p: &Barrel, c: V, r: f64, lid_on: bool) -> Piece {
    let mut piece =
        Piece::new(ellipse(c, r, r * rng.range(0.96, 1.0), rng.unit(), ROUND), Role::Wood, cells(rng, p.height), Shade::Round { from: rng.range(0.4, 0.6) });
    // The staves' bulge shows outside the top hoop, the lid inside it; only the bulge is shaded.
    let lid = 0.72 * r;
    piece.unshaded = Some(ellipse(c, 0.9 * r, 0.9 * r, 0.0, ROUND));
    piece.accents.push((Role::Metal, annulus(ellipse(c, 0.9 * r, 0.9 * r, 0.0, ROUND), ellipse(c, 0.82 * r, 0.82 * r, 0.0, ROUND))));
    piece.lines.push(closed(ellipse(c, lid, lid, 0.0, ROUND)));
    if !lid_on {
        return piece;
    }
    let turn = rng.unit();
    let staves = 2 + (rng.next_u64() % 3) as i32;
    for k in -staves..=staves {
        let o = f64::from(k) * lid / f64::from(staves + 1);
        let d = (lid * lid - o * o).max(0.0).sqrt();
        piece.lines.push(segment(c, [-d, o], [d, o], turn));
    }
    if rng.unit() < 0.5 {
        let at = place(c, [0.0, rng.range(-0.4, 0.4) * lid], turn);
        piece.accents.push((Role::Metal, solid(ellipse(at, 0.08 * r, 0.08 * r, 0.0, 12))));
    }
    piece
}

/// A barrel on its side, `along` turns round: bulging staves along it, hoops across.
fn lying(rng: &mut crate::rng::Stream, p: &Barrel, c: V, r: f64, along: f64) -> Piece {
    let length = r * rng.range(p.length[0], p.length[1]);
    let (half_l, half_w) = (length / 2.0, 0.85 * r);
    let steps: u32 = 12;
    let mut outline = Vec::with_capacity(26);
    for side in [-1.0, 1.0] {
        for i in 0..=steps {
            let t = f64::from(i) / f64::from(steps) * 2.0 - 1.0;
            let x = side * t * half_l;
            let w = half_w * (0.82 + 0.18 * (1.0 - t * t));
            outline.push(place(c, [x, side * w], along));
        }
    }
    let mut piece = Piece::new(outline, Role::Wood, 1.7 * half_w, Shade::Round { from: 0.05 });
    for at in [-0.78, -0.56, 0.56, 0.78] {
        let x = at * half_l;
        piece.accents.push((Role::Metal, solid(span(c, [x - 0.035 * length, -half_w * 1.2], [x + 0.035 * length, half_w * 1.2], along))));
    }
    for k in [-0.5, 0.0, 0.5] {
        piece.lines.push(segment(c, [-half_l * 0.97, k * half_w], [half_l * 0.97, k * half_w], along));
    }
    piece
}

/// `prop.crate`'s parameters (cells).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Crate {
    pub slot: String,
    pub placed: Placed,
    pub hand: Hand,
    /// A crate's side.
    pub side: [f64; 2],
    /// Its height, as a share of its side.
    pub height: [f64; 2],
    /// The chance of a second crate on the floor against the first (the two about the middle).
    pub pair: f64,
    /// How far each is turned, at most, either way (turns).
    pub turn: f64,
    /// Its depth as a share of its width (a crate is not always square).
    pub aspect: [f64; 2],
    /// The chance of a smaller crate stacked on the first.
    pub stack: f64,
    /// The chance that a lone crate stands open, its lid leaning against a side.
    pub open: f64,
    /// The chance that a crate is braced across.
    pub brace: f64,
    /// How many boards make a lid.
    pub boards: [u32; 2],
}

checked!(
    Crate,
    |p| Reach { body: p.side[1] * 1.5 + 0.06, tall: p.side[1] * p.height[1] * 1.8 },
    [
        (within(p.side, 0.2, 1.5), "side"),
        (within(p.height, 0.3, 1.2), "height"),
        (share(p.pair, 0.0, 1.0), "pair"),
        (share(p.turn, 0.0, 0.125), "turn"),
        (within(p.aspect, 0.5, 1.0), "aspect"),
        (share(p.stack, 0.0, 1.0), "stack"),
        (share(p.open, 0.0, 1.0), "open"),
        (share(p.brace, 0.0, 1.0), "brace"),
        (counts(p.boards, 2, 6), "boards"),
    ]
);

pub(super) fn draw_crate(params: &toml::Table, seed: Seed) -> Result<Symbol, Error> {
    let p = read::<Crate>(CRATE, params)?;
    let (cx, mut rng) = start(CRATE, seed);
    let mut c = centre(&p.placed);
    let s0 = cells(&mut rng, p.side);
    let mut t0 = rng.range(-p.turn, p.turn);
    let h0 = s0 * rng.range(p.height[0], p.height[1]);
    let mut pieces = Vec::with_capacity(3);
    let pair = rng.unit() < p.pair;
    if pair {
        // A pair stands in a row across the page (as along a wall), each a little askew.
        t0 *= 0.4;
        let s = s0 * rng.range(0.55, 0.85);
        let side = toward((rng.next_u64() % 2) as f64 / 2.0);
        let sep = (s0 + s) / 2.0 + rng.range(0.01, 0.03) * CELL;
        let slide = mul([-side[1], side[0]], rng.range(-0.25, 0.25) * s0);
        let other = add(add(c, mul(side, sep / 2.0)), slide);
        c = add(c, mul(side, -sep / 2.0));
        let (turn, h) = (0.4 * rng.range(-p.turn, p.turn), s * rng.range(p.height[0], p.height[1]));
        pieces.push(boxed(&mut rng, &p, other, s, turn, h, true));
    }
    let stack = rng.unit() < p.stack;
    let open = !pair && !stack && rng.unit() < p.open;
    pieces.insert(0, boxed(&mut rng, &p, c, s0, t0, h0, !open));
    if open {
        // The lid leans against one side, its foot out on the floor.
        let out = toward(t0 + (rng.next_u64() % 4) as f64 / 4.0);
        let reach = rng.range(0.2, 0.3) * s0;
        let at = add(c, mul(out, 0.5 * s0 + 0.5 * reach - 0.02 * s0));
        let along = t0 + if out[0].abs() > out[1].abs() { 0.25 } else { 0.0 };
        let mut lid = Piece::new(rectangle(at, s0 * rng.range(0.9, 1.0), reach, along), Role::Wood, 0.9 * h0, Shade::Flat);
        for k in [-0.25, 0.25] {
            lid.lines.push(segment(at, [k * s0, -0.5 * reach], [k * s0, 0.5 * reach], along));
        }
        pieces.insert(0, lid);
    }
    if stack {
        let s = s0 * rng.range(0.6, 0.8);
        let at = add(c, [rng.range(-0.12, 0.12) * s0, rng.range(-0.12, 0.12) * s0]);
        let (turn, h) = (t0 + rng.range(-0.06, 0.06), h0 + s * rng.range(p.height[0], p.height[1]));
        pieces.push(boxed(&mut rng, &p, at, s, turn, h, true));
    }
    draw(cx, &p.hand, &mut rng, &p.slot, &p.placed, pieces)
}

/// One crate of side `s`: its frame, its lid's boards, now and then a brace, iron corners.
fn boxed(rng: &mut crate::rng::Stream, p: &Crate, c: V, s: f64, turn: f64, height: f64, lid_on: bool) -> Piece {
    let d = s * rng.range(p.aspect[0], p.aspect[1]);
    let mut piece = Piece::new(rectangle(c, s, d, turn), Role::Wood, height, Shade::Flat);
    let rim = 0.12 * s;
    let (hx, hy) = (s / 2.0 - rim, d / 2.0 - rim);
    piece.lines.push(closed(span(c, [-hx, -hy], [hx, hy], turn)));
    if lid_on {
        let boards = pick(rng, p.boards);
        for k in 1..boards {
            let x = -hx + 2.0 * hx * f64::from(k) / f64::from(boards);
            piece.lines.push(segment(c, [x, -hy], [x, hy], turn));
        }
        if rng.unit() < p.brace {
            let (a, b) = if rng.unit() < 0.5 { ([-hx, -hy], [hx, hy]) } else { ([-hx, hy], [hx, -hy]) };
            piece.lines.push(segment(c, a, b, turn));
        }
    } else {
        // Open: its dark inside, and the straw packed in it.
        piece.accents.push((Role::Wall, solid(span(c, [-hx, -hy], [hx, hy], turn))));
        for _ in 0..5 + (rng.next_u64() % 5) {
            let at = place(c, [rng.range(-0.8, 0.8) * hx, rng.range(-0.8, 0.8) * hy], turn);
            let dir = mul(toward(rng.unit()), rng.range(0.1, 0.2) * s);
            piece.accents.push((Role::WallCap, solid(rectangle(at, length(dir), 0.025 * s, turn + rng.unit()))));
        }
    }
    let (kx, ky) = (0.5 * s - 0.5 * rim, 0.5 * d - 0.5 * rim);
    for corner in [[-kx, -ky], [kx, -ky], [kx, ky], [-kx, ky]] {
        piece.accents.push((Role::Metal, solid(rectangle(place(c, corner, turn), rim, rim, turn))));
    }
    piece
}

/// `prop.chest`'s parameters (cells).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Chest {
    pub slot: String,
    pub placed: Placed,
    pub hand: Hand,
    pub width: [f64; 2],
    /// Front to back.
    pub depth: [f64; 2],
    pub height: [f64; 2],
    /// How far it is turned, at most, either way (turns).
    pub turn: f64,
    /// The chance that it stands open.
    pub open: f64,
    /// The chance that it is a small coffer, three quarters of a chest's size.
    pub coffer: f64,
}

checked!(
    Chest,
    |p| Reach {
        body: ((p.width[1] / 2.0 + 0.07) * (p.width[1] / 2.0 + 0.07) + (p.depth[1] * 1.1) * (p.depth[1] * 1.1)).sqrt() + 0.03,
        tall: p.height[1].max(p.depth[1])
    },
    [
        (within(p.width, 0.3, 2.0), "width"),
        (within(p.depth, 0.2, 1.2) && p.depth[1] <= p.width[0], "depth"),
        (within(p.height, 0.1, 1.5), "height"),
        (share(p.turn, 0.0, 0.125), "turn"),
        (share(p.open, 0.0, 1.0), "open"),
        (share(p.coffer, 0.0, 1.0), "coffer"),
    ]
);

pub(super) fn draw_chest(params: &toml::Table, seed: Seed) -> Result<Symbol, Error> {
    let p = read::<Chest>(CHEST, params)?;
    let (cx, mut rng) = start(CHEST, seed);
    let c = centre(&p.placed);
    // Now and then a small coffer rather than a trunk.
    let small = if rng.unit() < p.coffer { 0.75 } else { 1.0 };
    let (w, d) = (small * cells(&mut rng, p.width), small * cells(&mut rng, p.depth));
    let turn = rng.range(-p.turn, p.turn);
    let (hw, hd) = (w / 2.0, d / 2.0);
    let mut chest = Piece::new(rectangle(c, w, d, turn), Role::Wood, cells(&mut rng, p.height), Shade::Flat);
    let open = rng.unit() < p.open;
    for at in [rng.range(0.18, 0.26), rng.range(0.74, 0.82)] {
        let x = -hw + at * w;
        chest.accents.push((Role::Metal, solid(span(c, [x - 0.04 * w, -hd], [x + 0.04 * w, hd], turn))));
    }
    let mut pieces = Vec::with_capacity(2);
    if open {
        let inset = 0.1 * d;
        chest.accents.push((Role::Wall, solid(span(c, [-hw + inset, -hd + inset], [hw - inset, hd - inset], turn))));
        for _ in 0..(rng.next_u64() % 4) {
            let at = place(c, [rng.range(-0.6, 0.6) * hw, rng.range(-0.5, 0.5) * hd], turn);
            chest.accents.push((Role::Metal, solid(ellipse(at, 0.05 * d, 0.05 * d, 0.0, 10))));
        }
        // The lid stands up behind it, or leans back, or lies flat open on the floor.
        let lean = rng.range(0.2, 0.5);
        let lid = Piece::new(span(c, [-hw, -hd - lean * d], [hw, -hd + 0.02 * d], turn), Role::Wood, d * (1.05 - lean), Shade::Flat);
        pieces.push(chest);
        pieces.push(lid);
    } else {
        chest.lines.push(segment(c, [-hw, rng.range(-0.15, 0.1) * d], [hw, rng.range(-0.15, 0.1) * d], turn));
        chest.accents.push((Role::Metal, solid(span(c, [-0.07 * w, hd - 0.2 * d], [0.07 * w, hd], turn))));
        // Now and then iron handles stand out from its ends.
        if rng.unit() < 0.5 {
            let (grip, out) = (rng.range(0.25, 0.4) * d, rng.range(0.04, 0.07) * CELL);
            for side in [-1.0, 1.0] {
                let x = side * hw;
                pieces.push(Piece::new(
                    span(c, [x.min(x + side * out), -grip / 2.0], [x.max(x + side * out), grip / 2.0], turn),
                    Role::Metal,
                    0.6 * d,
                    Shade::Flat,
                ));
            }
        }
        pieces.push(chest);
    }
    draw(cx, &p.hand, &mut rng, &p.slot, &p.placed, pieces)
}

/// `prop.table`'s parameters (cells).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Table {
    pub slot: String,
    pub placed: Placed,
    pub hand: Hand,
    /// A long table's length and width.
    pub length: [f64; 2],
    pub width: [f64; 2],
    /// The chance that it is round, and a round one's radius.
    pub round: f64,
    pub radius: [f64; 2],
    pub height: [f64; 2],
    /// How far it is turned, at most, either way (turns).
    pub turn: f64,
    /// How many chairs round a round table; a long table's pairs of chairs (one each side), the
    /// chance of the usual two pairs, and otherwise how many, from and to; and a chair's side.
    pub chairs: [u32; 2],
    pub usual: f64,
    pub pairs: [u32; 2],
    pub chair: [f64; 2],
    /// How many things (cups, plates, a candle) stand on it.
    pub things: [u32; 2],
    /// A table drawn with no chairs, for a table set that places its own (R7 B5): long, never round, whatever
    /// `round` says. Left out of a snapshot when false, so every table drawn before reads back as it was.
    #[serde(default, skip_serializing_if = "is_false")]
    pub bare: bool,
}

fn is_false(b: &bool) -> bool {
    !*b
}

checked!(
    Table,
    |p| Reach {
        body: ((p.length[1] / 2.0 + p.chair[1]) * (p.length[1] / 2.0 + p.chair[1]) + (p.width[1] / 2.0 + p.chair[1]) * (p.width[1] / 2.0 + p.chair[1]))
            .sqrt()
            .max(p.radius[1] + 1.25 * p.chair[1]),
        tall: p.height[1],
    },
    [
        (within(p.length, 0.5, 4.0), "length"),
        (within(p.width, 0.3, 2.0) && p.width[1] <= p.length[0], "width"),
        (share(p.round, 0.0, 1.0), "round"),
        (within(p.radius, 0.2, 1.5), "radius"),
        (within(p.height, 0.2, 1.5), "height"),
        (share(p.turn, 0.0, 0.125), "turn"),
        (counts(p.chairs, 0, 6), "chairs"),
        (share(p.usual, 0.0, 1.0), "usual"),
        (counts(p.pairs, 0, 4), "pairs"),
        (within(p.chair, 0.15, 0.8), "chair"),
        (counts(p.things, 0, 6), "things"),
    ]
);

/// How a table of `prop.table` and its chairs stand (what [`seating`] gives a test, and the
/// table is drawn from): the box's middle, the table's turn, height, shape and size, and its
/// chairs.
#[derive(Clone, Debug)]
pub struct Seating {
    pub centre: V,
    pub turn: f64,
    pub height: f64,
    pub round: bool,
    pub length: f64,
    pub width: f64,
    pub radius: f64,
    pub chairs: Vec<Seat>,
}

/// A chair at a table: the place it was given (`nominal`), where it stands (`at`, a little out of
/// true), its turn and its side.
#[derive(Clone, Copy, Debug)]
pub struct Seat {
    pub nominal: V,
    pub at: V,
    pub turn: f64,
    pub side: f64,
}

/// How the table of `seed` under `p` is seated (see [`Seating`]), as `draw_table` draws it.
pub fn seating(p: &Table, seed: Seed) -> Seating {
    let (_, mut rng) = start(TABLE, seed);
    seat(p, &mut rng)
}

/// The seating, drawn from the table's stream (the first of its draws).
fn seat(p: &Table, rng: &mut crate::rng::Stream) -> Seating {
    let c = centre(&p.placed);
    let turn = rng.range(-p.turn, p.turn);
    let height = cells(rng, p.height);
    let round = rng.unit() < p.round && !p.bare;
    let (l, w, r) = (cells(rng, p.length), cells(rng, p.width), cells(rng, p.radius));
    let widest = p.chair[1] * CELL;
    // Each place: where, the way a chair there faces, and which way is out from the table.
    let mut places: Vec<(V, f64, V)> = Vec::new();
    if round {
        // Round a round table: eight places, taken in a seeded order, each far enough from those
        // taken that no two chairs can touch (their diagonal apart).
        let a0 = rng.unit();
        let mut free: Vec<(V, f64)> = (0..8).map(|k| a0 + f64::from(k) / 8.0).map(|a| (add(c, mul(toward(a), r + 0.2 * widest)), a)).collect();
        let wanted = pick(rng, p.chairs) as usize;
        while places.len() < wanted && !free.is_empty() {
            let (at, facing) = free.remove((rng.next_u64() % free.len() as u64) as usize);
            if places.iter().all(|&(t, _, _)| length(sub(t, at)) >= 1.45 * widest) {
                places.push((at, facing, toward(facing)));
            }
        }
    } else if !p.bare {
        // A long table: chairs in pairs facing across it, usually two pairs, now and then one or
        // three, as many as its length seats a chair's width and a half apart (D125).
        let pairs = if rng.unit() < p.usual { 2 } else { pick(rng, p.pairs) };
        let room = 0.8 * l;
        let spacing = 1.6 * widest;
        let pairs = pairs.min((room / spacing) as u32 + 1).max(1);
        for k in 0..pairs {
            let x = (f64::from(k) - f64::from(pairs - 1) / 2.0) * spacing;
            for sign in [-1.0, 1.0] {
                places.push((place(c, [x, sign * (w / 2.0 + 0.2 * widest)], turn), turn + 0.25, mul(toward(turn + 0.25), sign)));
            }
        }
    }
    let mut chairs = Vec::with_capacity(places.len());
    for (nominal, facing, out) in places {
        // Each a little out of true: along the table's edge, back from it, and turned.
        let side = cells(rng, p.chair);
        let along = [-out[1], out[0]];
        let shift = add(mul(along, rng.range(-0.08, 0.08) * side), mul(out, rng.range(0.0, 0.1) * side));
        chairs.push(Seat { nominal, at: add(nominal, shift), turn: facing + rng.range(-0.04, 0.04), side });
    }
    Seating { centre: c, turn, height, round, length: l, width: w, radius: r, chairs }
}

pub(super) fn draw_table(params: &toml::Table, seed: Seed) -> Result<Symbol, Error> {
    let p = read::<Table>(TABLE, params)?;
    let (cx, mut rng) = start(TABLE, seed);
    let Seating { centre: c, turn, height, round, length: l, width: w, radius: r, chairs } = seat(&p, &mut rng);
    let mut pieces = Vec::new();
    for chair in chairs {
        let (at, s, turn) = (chair.at, chair.side, chair.turn);
        let mut seat = Piece::new(rectangle(at, s, s, turn), Role::Wood, 0.45 * height, Shade::Flat);
        seat.lines.push(closed(rectangle(at, 0.7 * s, 0.7 * s, turn)));
        pieces.push(seat.of("chair"));
    }
    let mut top = if round {
        Piece::new(ellipse(c, r, r, 0.0, 2 * ROUND), Role::Wood, height, Shade::Flat)
    } else {
        Piece::new(rectangle(c, l, w, turn), Role::Wood, height, Shade::Flat)
    };
    let (hl, hw) = if round { (r, r) } else { (l / 2.0, w / 2.0) };
    let boards = 2 + (rng.next_u64() % 3) as i32;
    for k in 1..boards {
        let y = -hw + 2.0 * hw * f64::from(k) / f64::from(boards);
        top.lines.push(segment(c, [-hl, y], [hl, y], turn));
    }
    for _ in 0..pick(&mut rng, p.things) {
        let at = place(c, [rng.range(-0.7, 0.7) * hl, rng.range(-0.6, 0.6) * hw], turn);
        let size = rng.range(0.05, 0.09) * CELL;
        let role = if rng.unit() < 0.25 { Role::WallCap } else { Role::Metal };
        top.accents.push((role, solid(ellipse(at, size, size, 0.0, 14))));
    }
    pieces.push(top);
    draw(cx, &p.hand, &mut rng, &p.slot, &p.placed, pieces)
}

/// `prop.chair`'s parameters (cells).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Chair {
    pub slot: String,
    pub placed: Placed,
    pub hand: Hand,
    /// A seat's side (a round stool's diameter).
    pub seat: [f64; 2],
    pub height: [f64; 2],
    /// The chance of a back (a chair); otherwise a stool.
    pub back: f64,
    /// The chance that a stool is round.
    pub round: f64,
    /// The chance that a chair has arms.
    pub arms: f64,
    /// How far it is turned, at most, either way (turns), its back up the box and its front down it, for a table
    /// set's chairs (R7 B5); any way when left out, as every chair drawn before.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub turn: Option<f64>,
}

checked!(
    Chair,
    |p| Reach { body: p.seat[1] * 0.95, tall: p.height[1] * 2.2 },
    [
        (within(p.seat, 0.15, 1.0), "seat"),
        (within(p.height, 0.1, 1.0), "height"),
        (share(p.back, 0.0, 1.0), "back"),
        (share(p.round, 0.0, 1.0), "round"),
        (share(p.arms, 0.0, 1.0), "arms"),
        (p.turn.is_none_or(|t| share(t, 0.0, 0.125)), "turn"),
    ]
);

pub(super) fn draw_chair(params: &toml::Table, seed: Seed) -> Result<Symbol, Error> {
    let p = read::<Chair>(CHAIR, params)?;
    let (cx, mut rng) = start(CHAIR, seed);
    let c = centre(&p.placed);
    let s = cells(&mut rng, p.seat);
    let height = cells(&mut rng, p.height);
    let turn = match p.turn {
        Some(t) => rng.range(-t, t),
        None => rng.unit(),
    };
    let mut pieces = Vec::with_capacity(2);
    if rng.unit() < p.back {
        let depth = s * rng.range(0.85, 1.05);
        let mut seat = Piece::new(rectangle(c, s, depth, turn), Role::Wood, height, Shade::Flat);
        seat.lines.push(segment(c, [0.0, -depth / 2.0], [0.0, depth / 2.0], turn));
        pieces.push(seat);
        let back = rng.range(0.14, 0.22) * s;
        let mut rest = Piece::new(
            span(c, [-s / 2.0 - 0.04 * s, -depth / 2.0 - back], [s / 2.0 + 0.04 * s, -depth / 2.0 + 0.02 * s], turn),
            Role::Wood,
            2.2 * height,
            Shade::Flat,
        );
        if rng.unit() < 0.5 {
            for x in [-0.2, 0.2] {
                rest.lines.push(segment(c, [x * s, -depth / 2.0 - back], [x * s, -depth / 2.0], turn));
            }
        }
        pieces.push(rest);
        // Now and then arms, along its sides from the back, standing a little proud of them.
        if rng.unit() < p.arms {
            let reach = depth * rng.range(0.7, 0.95);
            for side in [-1.0, 1.0] {
                let x = side * (s / 2.0 + 0.02 * s);
                let (x0, x1) = (x.min(x - side * 0.12 * s), x.max(x - side * 0.12 * s));
                pieces.push(Piece::new(span(c, [x0, -depth / 2.0 - 0.02 * s], [x1, -depth / 2.0 + reach], turn), Role::Wood, 1.6 * height, Shade::Flat));
            }
        }
    } else if rng.unit() < p.round {
        let r = s / 2.0;
        let mut stool = Piece::new(ellipse(c, r, r, 0.0, ROUND), Role::Wood, height, Shade::Round { from: 0.7 });
        stool.lines.push(closed(ellipse(c, 0.62 * r, 0.62 * r, 0.0, ROUND)));
        pieces.push(stool);
    } else {
        let (w, d) = (0.85 * s, 0.85 * s * rng.range(0.8, 1.0));
        // Its legs splay out past the seat's corners, now and then three of them.
        let legs = if rng.unit() < 0.3 { 3 } else { 4 };
        let splay = rng.range(0.06, 0.14) * s;
        let lean = rng.unit();
        for k in 0..legs {
            let dir = toward(lean + f64::from(k) / f64::from(legs));
            let tip = place(c, mul(dir, 0.5 * w.min(d) * 1.2 + splay), turn);
            let root = place(c, mul(dir, 0.3 * w.min(d)), turn);
            let side = mul([-dir[1], dir[0]], 0.05 * s);
            pieces.push(Piece::new(
                vec![add(root, side), add(tip, side), add(tip, mul(side, -1.0)), add(root, mul(side, -1.0))],
                Role::Wood,
                0.8 * height,
                Shade::Flat,
            ));
        }
        let mut stool = Piece::new(rectangle(c, w, d, turn), Role::Wood, height, Shade::Flat);
        let k = 0.3 * s;
        for (a, b) in [([-k, -k], [k, -k]), ([-k, k], [k, k])] {
            stool.lines.push(segment(c, a, b, turn));
        }
        pieces.push(stool);
    }
    draw(cx, &p.hand, &mut rng, &p.slot, &p.placed, pieces)
}

/// `prop.bench`'s parameters (cells).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Bench {
    pub slot: String,
    pub placed: Placed,
    pub hand: Hand,
    pub length: [f64; 2],
    pub width: [f64; 2],
    pub height: [f64; 2],
    /// How far it is turned, at most, either way (turns).
    pub turn: f64,
    /// The chance of a seat of two boards.
    pub split: f64,
    /// The chance of a back along one side.
    pub back: f64,
}

checked!(
    Bench,
    |p| Reach { body: ((p.length[1] / 2.0) * (p.length[1] / 2.0) + (p.width[1] * 0.95) * (p.width[1] * 0.95)).sqrt() + 0.02, tall: p.height[1] * 2.4 },
    [
        (within(p.length, 0.5, 4.0), "length"),
        (within(p.width, 0.1, 1.0) && p.width[1] * 2.0 <= p.length[0], "width"),
        (within(p.height, 0.1, 1.0), "height"),
        (share(p.turn, 0.0, 0.125), "turn"),
        (share(p.split, 0.0, 1.0), "split"),
        (share(p.back, 0.0, 1.0), "back"),
    ]
);

pub(super) fn draw_bench(params: &toml::Table, seed: Seed) -> Result<Symbol, Error> {
    let p = read::<Bench>(BENCH, params)?;
    let (cx, mut rng) = start(BENCH, seed);
    let c = centre(&p.placed);
    let (l, w) = (cells(&mut rng, p.length), cells(&mut rng, p.width));
    let (hl, hw) = (l / 2.0, w / 2.0);
    // A bench with a back has it on one side or the other; one without is the same either way.
    let back = rng.unit() < p.back;
    let turn = rng.range(-p.turn, p.turn) + if back && rng.unit() < 0.5 { 0.5 } else { 0.0 };
    let height = cells(&mut rng, p.height);
    let mut seat = Piece::new(rectangle(c, l, w, turn), Role::Wood, height, Shade::Flat);
    if rng.unit() < p.split {
        seat.lines.push(segment(c, [-hl, rng.range(-0.1, 0.1) * w], [hl, rng.range(-0.1, 0.1) * w], turn));
    }
    let inset = rng.range(0.08, 0.16) * l;
    for x in [-hl + inset, hl - inset] {
        seat.lines.push(segment(c, [x, -hw], [x, hw], turn));
    }
    let mut pieces = vec![seat];
    if back {
        let back = rng.range(0.25, 0.4) * w;
        pieces.push(Piece::new(span(c, [-hl, -hw - back], [hl, -hw + 0.05 * w], turn), Role::Wood, 2.4 * height, Shade::Flat));
    }
    draw(cx, &p.hand, &mut rng, &p.slot, &p.placed, pieces)
}

/// `prop.bed`'s parameters (cells).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Bed {
    pub slot: String,
    pub placed: Placed,
    pub hand: Hand,
    pub width: [f64; 2],
    pub length: [f64; 2],
    pub height: [f64; 2],
    /// How far it is turned, at most, either way, its head up or down the page (turns).
    pub turn: f64,
    /// How much of the bed the blanket covers, from its foot.
    pub blanket: [f64; 2],
    /// How many pillows, 1 to 3.
    pub pillows: [u32; 2],
    /// The chance of a chest at its foot.
    pub chest: f64,
    /// The chance of a stool by its head.
    pub stool: f64,
}

checked!(
    Bed,
    |p| Reach {
        body: ((p.width[1] * 0.5 + 0.42) * (p.width[1] * 0.5 + 0.42) + (p.length[1] * 0.56) * (p.length[1] * 0.56))
            .sqrt()
            .max(((p.width[1] * 0.45) * (p.width[1] * 0.45) + (p.length[1] * 0.5 + 0.32) * (p.length[1] * 0.5 + 0.32)).sqrt()),
        tall: p.height[1] * 2.0,
    },
    [
        (within(p.width, 0.4, 2.5), "width"),
        (within(p.length, 0.8, 3.5) && p.width[1] <= p.length[0], "length"),
        (within(p.height, 0.1, 1.0), "height"),
        (share(p.turn, 0.0, 0.125), "turn"),
        (within(p.blanket, 0.2, 0.85), "blanket"),
        (counts(p.pillows, 1, 3), "pillows"),
        (share(p.chest, 0.0, 1.0), "chest"),
        (share(p.stool, 0.0, 1.0), "stool"),
    ]
);

pub(super) fn draw_bed(params: &toml::Table, seed: Seed) -> Result<Symbol, Error> {
    let p = read::<Bed>(BED, params)?;
    let (cx, mut rng) = start(BED, seed);
    let c = centre(&p.placed);
    let (w, l) = (cells(&mut rng, p.width), cells(&mut rng, p.length));
    let (hw, hl) = (w / 2.0, l / 2.0);
    let turn = (rng.next_u64() % 2) as f64 / 2.0 + rng.range(-p.turn, p.turn);
    let height = cells(&mut rng, p.height);
    let mut frame = Piece::new(rectangle(c, w, l, turn), Role::Wood, height, Shade::Flat);
    let rim = 0.07 * w;
    frame.accents.push((Role::WallCap, solid(span(c, [-hw + rim, -hl + 0.12 * l], [hw - rim, hl - rim], turn))));
    let cover = rng.range(p.blanket[0], p.blanket[1]);
    let edge = hl - cover * l;
    frame.accents.push((Role::Accent, solid(span(c, [-hw + rim * 0.6, edge], [hw - rim * 0.6, hl - rim * 0.6], turn))));
    frame.lines.push(segment(c, [-hw + rim, edge + 0.06 * l], [hw - rim, edge + 0.06 * l], turn));
    let pillows = pick(&mut rng, p.pillows);
    let room = (w - 2.0 * rim) / f64::from(pillows);
    for k in 0..pillows {
        let x = -hw + rim + room * (f64::from(k) + 0.5);
        let at = place(c, [x + rng.range(-0.05, 0.05) * room, -hl + 0.12 * l + 0.09 * l], turn);
        let pillow = ellipse(at, 0.4 * room, 0.065 * l, turn + rng.range(-0.02, 0.02), 20);
        frame.lines.push(closed(pillow));
    }
    let head = Piece::new(span(c, [-hw - 0.03 * w, -hl - 0.06 * l], [hw + 0.03 * w, -hl + 0.05 * l], turn), Role::Wood, 2.0 * height, Shade::Flat);
    let mut pieces = Vec::with_capacity(4);
    if rng.unit() < p.chest {
        let (cw, cd) = (w * rng.range(0.5, 0.8), rng.range(0.22, 0.28) * CELL);
        let at = [rng.range(-0.1, 0.1) * w, hl + 0.03 * CELL + cd / 2.0];
        let mut chest =
            Piece::new(span(c, [at[0] - cw / 2.0, at[1] - cd / 2.0], [at[0] + cw / 2.0, at[1] + cd / 2.0], turn), Role::Wood, 0.8 * height, Shade::Flat);
        chest.lines.push(segment(c, [at[0] - cw / 2.0, at[1]], [at[0] + cw / 2.0, at[1]], turn));
        pieces.push(chest);
    }
    if rng.unit() < p.stool {
        let side = if rng.unit() < 0.5 { -1.0 } else { 1.0 };
        let r = rng.range(0.14, 0.18) * CELL;
        let at = place(c, [side * (hw + 0.03 * CELL + r), -hl + rng.range(0.1, 0.3) * l], turn);
        let mut stool = Piece::new(ellipse(at, r, r, 0.0, ROUND), Role::Wood, 0.9 * height, Shade::Round { from: 0.6 });
        stool.accents.push((Role::WallCap, solid(ellipse(at, 0.3 * r, 0.3 * r, 0.0, 12))));
        pieces.push(stool);
    }
    pieces.push(frame);
    pieces.push(head);
    draw(cx, &p.hand, &mut rng, &p.slot, &p.placed, pieces)
}

/// `prop.bookshelf`'s parameters (cells).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Bookshelf {
    pub slot: String,
    pub placed: Placed,
    pub hand: Hand,
    pub length: [f64; 2],
    /// Front to back.
    pub depth: [f64; 2],
    pub height: [f64; 2],
    /// How far it is turned, at most, either way (turns).
    pub turn: f64,
    /// How much of a shelf books fill.
    pub books: [f64; 2],
    /// The chance of a second shelf in line with the first, and of one round a corner from it.
    pub pair: f64,
    pub corner: f64,
    /// The chance of a book lying on the floor in front.
    pub fallen: f64,
}

checked!(
    Bookshelf,
    |p| Reach { body: p.length[1] * 0.5 + p.depth[1] + 0.3, tall: p.height[1] },
    [
        (within(p.length, 0.6, 4.0), "length"),
        (within(p.depth, 0.15, 1.0) && p.depth[1] * 2.0 <= p.length[0], "depth"),
        (within(p.height, 0.3, 2.5), "height"),
        (share(p.turn, 0.0, 0.125), "turn"),
        (within(p.books, 0.2, 1.0), "books"),
        (share(p.pair, 0.0, 1.0), "pair"),
        (share(p.corner, 0.0, 1.0), "corner"),
        (share(p.fallen, 0.0, 1.0), "fallen"),
    ]
);

/// The roles a book's binding is painted in, in turn.
const BINDINGS: [Role; 4] = [Role::Accent, Role::Metal, Role::WallCap, Role::Wall];

pub(super) fn draw_bookshelf(params: &toml::Table, seed: Seed) -> Result<Symbol, Error> {
    let p = read::<Bookshelf>(BOOKSHELF, params)?;
    let (cx, mut rng) = start(BOOKSHELF, seed);
    let c = centre(&p.placed);
    let turn = rng.range(-p.turn, p.turn);
    let height = cells(&mut rng, p.height);
    let d = cells(&mut rng, p.depth);
    let l = cells(&mut rng, p.length) * 0.5;
    let mut pieces = Vec::with_capacity(3);
    // Each shelf by its middle and turn, all against the box's middle: in line, the two about it;
    // round a corner, the second running down the page from the first's right end.
    if rng.unit() < p.pair {
        // Two in line, a gap between them, the second its own depth (backs along one wall).
        let (l2, gap, d2) = (cells(&mut rng, p.length) * 0.5, rng.range(0.08, 0.22) * CELL, d * rng.range(0.7, 1.0));
        let span_x = l + gap + l2;
        pieces.push(shelf(&mut rng, &p, place(c, [-span_x / 2.0 + l / 2.0, 0.0], turn), l, d, height, turn));
        pieces.push(shelf(&mut rng, &p, place(c, [span_x / 2.0 - l2 / 2.0, (d2 - d) / 2.0], turn), l2, d2, height, turn));
    } else if rng.unit() < p.corner {
        let l2 = cells(&mut rng, p.length) * 0.4;
        pieces.push(shelf(&mut rng, &p, place(c, [-d / 2.0, -l2 / 2.0 + d / 2.0], turn), l, d, height, turn));
        pieces.push(shelf(&mut rng, &p, place(c, [l / 2.0 - d, d / 2.0], turn), l2, d, height, turn + 0.25));
    } else {
        pieces.push(shelf(&mut rng, &p, c, 2.0 * l, d, height, turn));
    }
    if rng.unit() < p.fallen {
        let at = place(c, [rng.range(-0.4, 0.2) * l, d / 2.0 + rng.range(0.1, 0.14) * CELL], turn);
        let book = rectangle(at, rng.range(0.14, 0.2) * CELL, rng.range(0.1, 0.14) * CELL, turn + rng.range(-0.15, 0.15));
        let mut piece = Piece::new(book, Role::Accent, 0.04 * CELL, Shade::Flat);
        piece.lines.push(segment(at, [-0.05 * CELL, 0.0], [0.05 * CELL, 0.0], turn));
        pieces.insert(0, piece);
    }
    draw(cx, &p.hand, &mut rng, &p.slot, &p.placed, pieces)
}

/// One shelf `l` long and `d` deep, its back up the page (turned by `turn`), its books along its
/// front.
fn shelf(rng: &mut crate::rng::Stream, p: &Bookshelf, c: V, l: f64, d: f64, height: f64, turn: f64) -> Piece {
    let (hl, hd) = (l / 2.0, d / 2.0);
    let mut shelf = Piece::new(rectangle(c, l, d, turn), Role::Wood, height, Shade::Flat);
    let side = 0.05 * l;
    let fill = rng.range(p.books[0], p.books[1]);
    let mut x = -hl + side;
    let end = hl - side;
    let mut role = (rng.next_u64() % 4) as usize;
    while x < end {
        let width = rng.range(0.04, 0.11) * CELL;
        if rng.unit() < fill {
            let deep = rng.range(0.55, 0.85) * d;
            let x1 = (x + width).min(end);
            shelf.accents.push((BINDINGS[role % 4], solid(span(c, [x, hd - 0.06 * d - deep], [x1, hd - 0.06 * d], turn))));
            role += 1 + (rng.next_u64() % 2) as usize;
        }
        x += width + 0.01 * CELL;
    }
    for at in [-hl + side, hl - side] {
        shelf.lines.push(segment(c, [at, -hd], [at, hd], turn));
    }
    shelf
}
