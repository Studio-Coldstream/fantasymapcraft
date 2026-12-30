//! Stone and Timber's stone props, in `stone`, and the iron brazier, seen from above. Lengths are
//! cells (see [`super`] for how pieces become a symbol).
//!
//! - `prop.rubble`: a heap of grit and broken stones, each its own shape, shaded away from the
//!   light.
//! - `prop.boulder`: a boulder with a crack or two, now and then with lesser stones beside it.
//! - `prop.pillar`: a column, round or now and then square, on a plinth, round, eight-sided or
//!   square, now and
//!   then broken, its drum fallen beside it and rubble round its foot; standing, now and then a
//!   few stones fallen at its foot.
//! - `prop.altar`: a stone block with a cloth across it and candles, now and then on a step or
//!   with a kneeling bench before it.
//! - `prop.well`: a ring of stone blocks round its water, round or square, now and then with a
//!   timber frame over it or a bucket beside it.
//! - `prop.brazier`: an iron bowl of embers on its feet, now and then on a stone foot, now and
//!   then embers spilled beside it.
//! - `prop.statue` (R4 B2): a figure on its plinth, facing one of eight ways, its shoulders,
//!   robe and head rounded and shaded; now and then winged, holding a staff, or headless, its
//!   head lying on the floor beside it.
//! - `prop.sarcophagus` (B2): a stone chest and its lid, an effigy carved on it in relief or a
//!   cross cut in it; now and
//!   then its lid pushed aside, the dark inside showing, now and then on a step.
//! - `prop.fire` (B2): a ring of stones round ash and embers, its logs crossed; now and then a
//!   cauldron on a tripod over it, or a spit on two posts.

use fantasymapcraft_base::Seed;
use fantasymapcraft_pack::{Role, Symbol};
use serde::{Deserialize, Serialize};

use super::{
    CELL, Piece, Placed, Reach, Shade, annulus, beside, cells, centre, checked, closed, counts, draw, ellipse, pick, place, rectangle, segment, share, solid,
    start, stone, toward, within,
};
use crate::Error;
use crate::generators::ink::read;
use crate::hand::{Hand, V, add, mul, sub};
use crate::rng::Stream;

pub const RUBBLE: &str = "prop.rubble";
pub const BOULDER: &str = "prop.boulder";
pub const PILLAR: &str = "prop.pillar";
pub const ALTAR: &str = "prop.altar";
pub const WELL: &str = "prop.well";
pub const BRAZIER: &str = "prop.brazier";
pub const STATUE: &str = "prop.statue";
pub const SARCOPHAGUS: &str = "prop.sarcophagus";
pub const FIRE: &str = "prop.fire";

const ROUND: usize = 48;

/// `prop.rubble`'s parameters (cells).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Rubble {
    pub slot: String,
    pub placed: Placed,
    pub hand: Hand,
    /// How many stones.
    pub stones: [u32; 2],
    /// A stone's radius.
    pub radius: [f64; 2],
    /// How far from the middle the spill reaches, across and along (its half-axes), from and to.
    pub spread: [f64; 2],
    /// How irregular a stone's corners are, as a share of its radius.
    pub jag: f64,
}

checked!(
    Rubble,
    |p| Reach { body: p.spread[1] + p.radius[1] * (1.0 + p.jag), tall: p.radius[1] * 1.2 },
    [(counts(p.stones, 2, 24), "stones"), (within(p.radius, 0.03, 0.5), "radius"), (within(p.spread, 0.05, 2.0), "spread"), (share(p.jag, 0.0, 0.45), "jag"),]
);

pub(super) fn draw_rubble(params: &toml::Table, seed: Seed) -> Result<Symbol, Error> {
    let p = read::<Rubble>(RUBBLE, params)?;
    let (cx, mut rng) = start(RUBBLE, seed);
    let c = centre(&p.placed);
    let (a, b) = (cells(&mut rng, p.spread), cells(&mut rng, p.spread));
    let lean = rng.unit();
    // The heap the stones lie in: grit and smaller stones, low, its edge irregular.
    let heap: Vec<V> = stone(&mut rng, [0.0, 0.0], 1.0, 14, 0.2).iter().map(|q| place(c, [q[0] * a * 0.85, q[1] * b * 0.85], lean)).collect();
    let mut ground = Piece::new(heap, Role::Stone, 0.05 * CELL, Shade::Flat);
    for _ in 0..6 + (rng.next_u64() % 6) {
        let (u, t) = (rng.unit(), rng.unit());
        let at = place(c, [0.7 * u * a * toward(t)[0], 0.7 * u * b * toward(t)[1]], lean);
        let size = rng.range(0.015, 0.03) * CELL;
        ground.accents.push((Role::Joint, solid(stone(&mut rng, at, size, 5, 0.3))));
    }
    let mut pieces = vec![ground];
    for _ in 0..pick(&mut rng, p.stones) {
        // Denser towards the middle: the square of a draw.
        let (u, t) = (rng.unit(), rng.unit());
        let at = place(c, [u * u.max(0.4) * a * toward(t)[0], u * u.max(0.4) * b * toward(t)[1]], lean);
        let r = cells(&mut rng, p.radius);
        pieces.push(chip(&mut rng, at, r, p.jag));
    }
    // The heap first, then larger stones under smaller ones.
    if let Some(stones) = pieces.get_mut(1..) {
        stones.sort_by(|x, y| y.height.total_cmp(&x.height));
    }
    draw(cx, &p.hand, &mut rng, &p.slot, &p.placed, pieces)
}

/// One broken stone of radius `r`.
fn chip(rng: &mut Stream, at: V, r: f64, jag: f64) -> Piece {
    let corners = 5 + (rng.next_u64() % 4) as usize;
    Piece::new(stone(rng, at, r, corners, jag), Role::Stone, r * rng.range(0.7, 1.2), Shade::Round { from: rng.range(0.05, 0.35) })
}

/// `prop.boulder`'s parameters (cells).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Boulder {
    pub slot: String,
    pub placed: Placed,
    pub hand: Hand,
    pub radius: [f64; 2],
    /// Its outline's corners.
    pub corners: [u32; 2],
    pub jag: f64,
    /// How long it is against how wide.
    pub stretch: [f64; 2],
    /// How many lesser stones lie beside it.
    pub lesser: [u32; 2],
}

checked!(
    Boulder,
    |p| Reach { body: p.radius[1] * p.stretch[1] * (1.0 + p.jag) * 1.75, tall: p.radius[1] * p.stretch[1] * 1.1 },
    [
        (within(p.radius, 0.1, 1.5), "radius"),
        (counts(p.corners, 5, 16), "corners"),
        (share(p.jag, 0.0, 0.4), "jag"),
        (within(p.stretch, 1.0, 2.0), "stretch"),
        (counts(p.lesser, 0, 4), "lesser"),
    ]
);

pub(super) fn draw_boulder(params: &toml::Table, seed: Seed) -> Result<Symbol, Error> {
    let p = read::<Boulder>(BOULDER, params)?;
    let (cx, mut rng) = start(BOULDER, seed);
    let c = centre(&p.placed);
    let r = cells(&mut rng, p.radius);
    let stretch = rng.range(p.stretch[0], p.stretch[1]);
    let turn = rng.unit();
    let n = pick(&mut rng, p.corners) as usize;
    let round = stone(&mut rng, [0.0, 0.0], r, n, p.jag);
    let outline: Vec<V> = round.iter().map(|q| place(c, [q[0] * stretch, q[1]], turn)).collect();
    let mut big = Piece::new(outline, Role::Stone, r * stretch * rng.range(0.8, 1.1), Shade::Round { from: rng.range(0.0, 0.3) });
    for _ in 0..1 + (rng.next_u64() % 2) {
        let from = place(c, [rng.range(-0.5, 0.5) * r * stretch, rng.range(-0.5, 0.5) * r], turn);
        let to = add(from, mul(toward(rng.unit()), rng.range(0.3, 0.6) * r));
        let bend = add(mul(add(from, to), 0.5), mul(toward(rng.unit()), 0.12 * r));
        big.lines.push(vec![from, bend, to]);
    }
    let mut pieces = Vec::new();
    for _ in 0..pick(&mut rng, p.lesser) {
        let s = r * rng.range(0.25, 0.4);
        let at = place(c, mul(toward(rng.unit()), r * stretch * rng.range(1.0, 1.25)), 0.0);
        pieces.push(chip(&mut rng, at, s, p.jag));
    }
    pieces.push(big);
    draw(cx, &p.hand, &mut rng, &p.slot, &p.placed, pieces)
}

/// `prop.pillar`'s parameters (cells).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Pillar {
    pub slot: String,
    pub placed: Placed,
    pub hand: Hand,
    /// The column's radius.
    pub radius: [f64; 2],
    /// The plinth's reach past the column, as a share of its radius.
    pub plinth: [f64; 2],
    /// The chance that the plinth is square, and how far it is turned, at most, either way.
    pub square: f64,
    pub turn: f64,
    /// The chance that the column itself is square.
    pub shaft: f64,
    pub height: [f64; 2],
    /// The chance that it is broken, and, standing, of stones fallen at its foot.
    pub broken: f64,
    pub debris: f64,
}

// Standing, its plinth and its whole shadow; broken, the fallen drum, a short shadow.
checked!(
    Pillar,
    |p| Reach {
        body: (p.radius[1] * (1.0 + p.plinth[1]) * 1.42 + super::SHADOW * p.height[1])
            .max(p.radius[1] * (1.0 + p.plinth[1]) * 1.42 + p.radius[1] * 2.3 + super::SHADOW * (0.4 * p.height[1]).max(1.7 * p.radius[1])),
        tall: 0.0,
    },
    [
        (within(p.radius, 0.1, 1.0), "radius"),
        (within(p.plinth, 0.1, 0.8), "plinth"),
        (share(p.square, 0.0, 1.0), "square"),
        (share(p.turn, 0.0, 0.125), "turn"),
        (share(p.shaft, 0.0, 1.0), "shaft"),
        (within(p.height, 0.2, 4.0), "height"),
        (share(p.broken, 0.0, 1.0), "broken"),
        (share(p.debris, 0.0, 1.0), "debris"),
    ]
);

pub(super) fn draw_pillar(params: &toml::Table, seed: Seed) -> Result<Symbol, Error> {
    let p = read::<Pillar>(PILLAR, params)?;
    let (cx, mut rng) = start(PILLAR, seed);
    let c = centre(&p.placed);
    let r = cells(&mut rng, p.radius);
    let base = r * (1.0 + rng.range(p.plinth[0], p.plinth[1]));
    let turn = rng.range(-p.turn, p.turn);
    let square = rng.unit() < p.square;
    let shaft = rng.unit() < p.shaft;
    // A round plinth is now and then cut eight-sided.
    let sides = if square {
        4
    } else if rng.unit() < 0.5 {
        8
    } else {
        ROUND
    };
    let corner = if sides == 4 { 1.41 } else { 1.0 };
    let plinth = ellipse(c, corner * base, corner * base, turn + 0.5 / sides as f64, sides);
    let mut foot = Piece::new(plinth, Role::Stone, 0.15 * CELL, if sides == ROUND { Shade::Round { from: 0.6 } } else { Shade::Flat });
    foot.lines.push(closed(ellipse(c, 0.82 * corner * base, 0.82 * corner * base, turn + 0.5 / sides as f64, sides)));
    let broken = rng.unit() < p.broken;
    let height = if broken { cells(&mut rng, p.height) * rng.range(0.2, 0.4) } else { cells(&mut rng, p.height) };
    let mut column = if shaft {
        Piece::new(rectangle(c, 1.7 * r, 1.7 * r, turn + rng.range(-0.04, 0.04)), Role::Stone, height, Shade::Flat)
    } else {
        Piece::new(ellipse(c, r, r, 0.0, ROUND), Role::Stone, height, Shade::Round { from: rng.range(0.15, 0.35) })
    };
    let mut pieces = vec![foot];
    if broken {
        let jag = stone(&mut rng, c, 0.75 * r, 9, 0.3);
        column.lines.push(closed(jag));
        // The drum fell away from its stump: it lies out along its fall, its near end past the
        // plinth's edge.
        let fall = rng.unit();
        let out = toward(fall);
        let length = r * rng.range(1.4, 2.0);
        let at = add(c, mul(out, base + 0.03 * CELL + 0.5 * length));
        let along = fall + rng.range(-0.05, 0.05);
        let mut drum = Piece::new(rectangle(at, length, 1.7 * r, along), Role::Stone, 1.7 * r, Shade::Round { from: 0.05 });
        drum.lines.push(segment(at, [-0.2 * length, -0.85 * r], [-0.2 * length, 0.85 * r], along));
        pieces.push(drum.of("column"));
        for _ in 0..2 + (rng.next_u64() % 4) {
            let at = add(c, mul(toward(rng.unit()), base * rng.range(0.9, 1.4)));
            let size = r * rng.range(0.15, 0.3);
            pieces.push(chip(&mut rng, at, size, 0.3));
        }
    } else {
        column.lines.push(closed(if shaft { rectangle(c, 1.2 * r, 1.2 * r, turn) } else { ellipse(c, 0.7 * r, 0.7 * r, 0.0, ROUND) }));
        // Now and then a few stones fallen from it lie at its foot.
        if rng.unit() < p.debris {
            for _ in 0..2 + (rng.next_u64() % 3) {
                let at = add(c, mul(toward(rng.unit()), base * rng.range(1.05, 1.35)));
                let size = r * rng.range(0.15, 0.3);
                pieces.push(chip(&mut rng, at, size, 0.3));
            }
        }
    }
    pieces.insert(1, column.of("column"));
    draw(cx, &p.hand, &mut rng, &p.slot, &p.placed, pieces)
}

/// `prop.altar`'s parameters (cells).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Altar {
    pub slot: String,
    pub placed: Placed,
    pub hand: Hand,
    pub width: [f64; 2],
    pub depth: [f64; 2],
    pub height: [f64; 2],
    /// How far it is turned, at most, either way (turns).
    pub turn: f64,
    /// The chance that it stands on a step.
    pub step: f64,
    /// How many candles.
    pub candles: [u32; 2],
    /// The chance of a kneeling bench in front of it.
    pub kneeler: f64,
}

checked!(
    Altar,
    |p| Reach { body: ((p.width[1] * 0.75) * (p.width[1] * 0.75) + (p.depth[1] * 0.95 + 0.4) * (p.depth[1] * 0.95 + 0.4)).sqrt(), tall: p.height[1] },
    [
        (within(p.width, 0.4, 3.0), "width"),
        (within(p.depth, 0.2, 2.0) && p.depth[1] <= p.width[0], "depth"),
        (within(p.height, 0.2, 2.0), "height"),
        (share(p.turn, 0.0, 0.125), "turn"),
        (share(p.step, 0.0, 1.0), "step"),
        (counts(p.candles, 0, 5), "candles"),
        (share(p.kneeler, 0.0, 1.0), "kneeler"),
    ]
);

pub(super) fn draw_altar(params: &toml::Table, seed: Seed) -> Result<Symbol, Error> {
    let p = read::<Altar>(ALTAR, params)?;
    let (cx, mut rng) = start(ALTAR, seed);
    let c = centre(&p.placed);
    let (w, d) = (cells(&mut rng, p.width), cells(&mut rng, p.depth));
    let turn = rng.range(-p.turn, p.turn);
    let height = cells(&mut rng, p.height);
    let mut pieces = Vec::new();
    if rng.unit() < p.step {
        let grow = rng.range(0.25, 0.45);
        pieces.push(Piece::new(rectangle(add(c, [0.0, 0.1 * d]), w * (1.0 + grow), d * (1.0 + 1.5 * grow), turn), Role::Stone, 0.12 * CELL, Shade::Flat));
    }
    let mut block = Piece::new(rectangle(c, w, d, turn), Role::Stone, height, Shade::Flat);
    let cloth = rng.range(0.25, 0.45) * w;
    let across = rng.unit() < 0.6;
    let shape = if across { rectangle(c, cloth, d * 1.1, turn) } else { rectangle(c, w * 1.05, rng.range(0.3, 0.5) * d, turn) };
    block.accents.push((Role::Accent, solid(shape)));
    block.lines.push(closed(rectangle(c, w * 0.86, d * 0.8, turn)));
    for _ in 0..pick(&mut rng, p.candles) {
        let at = place(c, [rng.range(-0.42, 0.42) * w, rng.range(-0.3, 0.3) * d], turn);
        let size = rng.range(0.035, 0.05) * CELL;
        block.accents.push((Role::Metal, solid(ellipse(at, 1.6 * size, 1.6 * size, 0.0, 14))));
        block.accents.push((Role::WallCap, solid(ellipse(at, size, size, 0.0, 12))));
    }
    if rng.unit() < p.kneeler {
        let (kw, kd) = (w * rng.range(0.5, 0.8), rng.range(0.16, 0.22) * CELL);
        let at = [rng.range(-0.1, 0.1) * w, d / 2.0 + rng.range(0.12, 0.2) * CELL + kd / 2.0];
        let mut kneeler = Piece::new(rectangle(place(c, at, turn), kw, kd, turn + rng.range(-0.02, 0.02)), Role::Wood, 0.35 * height, Shade::Flat);
        kneeler.accents.push((Role::Accent, solid(rectangle(place(c, at, turn), 0.85 * kw, 0.6 * kd, turn))));
        pieces.push(kneeler);
    }
    pieces.push(block);
    draw(cx, &p.hand, &mut rng, &p.slot, &p.placed, pieces)
}

/// `prop.well`'s parameters (cells).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Well {
    pub slot: String,
    pub placed: Placed,
    pub hand: Hand,
    /// The ring's outer radius.
    pub radius: [f64; 2],
    /// The wall's thickness, as a share of the radius.
    pub wall: [f64; 2],
    pub height: [f64; 2],
    /// The chance that it is square.
    pub square: f64,
    /// The chance of a timber frame over it.
    pub frame: f64,
    /// The chance of a bucket beside it (a round well without a frame always has one).
    pub bucket: f64,
    /// How many blocks make the ring.
    pub blocks: [u32; 2],
}

checked!(
    Well,
    |p| Reach { body: p.radius[1] * 1.42 + 0.4, tall: p.height[1] * 2.2 },
    [
        (within(p.radius, 0.2, 1.5), "radius"),
        (within(p.wall, 0.1, 0.5), "wall"),
        (within(p.height, 0.1, 1.0), "height"),
        (share(p.square, 0.0, 1.0), "square"),
        (share(p.frame, 0.0, 1.0), "frame"),
        (share(p.bucket, 0.0, 1.0), "bucket"),
        (counts(p.blocks, 4, 24), "blocks"),
    ]
);

pub(super) fn draw_well(params: &toml::Table, seed: Seed) -> Result<Symbol, Error> {
    let p = read::<Well>(WELL, params)?;
    let (cx, mut rng) = start(WELL, seed);
    let c = centre(&p.placed);
    let r = cells(&mut rng, p.radius);
    let inner = r * (1.0 - rng.range(p.wall[0], p.wall[1]));
    let height = cells(&mut rng, p.height);
    let turn = rng.range(-0.125, 0.125);
    let square = rng.unit() < p.square;
    // A round ring is laid of blocks each its own size, so its outline is never a true circle.
    let (outer, hole) = if square {
        (rectangle(c, 2.0 * r, 2.0 * r, turn), rectangle(c, 2.0 * inner, 2.0 * inner, turn))
    } else {
        let corners = 2 * pick(&mut rng, p.blocks) as usize;
        (stone(&mut rng, c, 0.96 * r, corners, 0.05), ellipse(c, inner, inner, 0.0, ROUND))
    };
    let mut ring = Piece::new(outer, Role::Stone, height, Shade::Flat);
    ring.accents.push((Role::Water, solid(hole.clone())));
    ring.accents.push((
        Role::Wall,
        annulus(hole.clone(), if square { rectangle(c, 1.7 * inner, 1.7 * inner, turn) } else { ellipse(c, 0.85 * inner, 0.85 * inner, 0.0, ROUND) }),
    ));
    ring.lines.push(closed(hole));
    let blocks = pick(&mut rng, p.blocks);
    let start_turn = rng.unit();
    for k in 0..blocks {
        let t = start_turn + (f64::from(k) + rng.range(-0.2, 0.2)) / f64::from(blocks);
        let dir = toward(t);
        let (a, b) = if square { (mul(dir, inner * 1.02), mul(dir, r * 1.45)) } else { (mul(dir, inner), mul(dir, r)) };
        ring.lines.push(vec![add(c, a), add(c, b)]);
    }
    let mut pieces = vec![ring];
    let frame = rng.unit() < p.frame;
    let along = rng.unit();
    // How far the ring reaches: its posts stand just outside it, its bucket beside it.
    let outer = if square { 1.42 * r } else { r };
    // A round well with no frame over it always has its bucket.
    if rng.unit() < p.bucket || (!square && !frame) {
        let s = rng.range(0.13, 0.17) * CELL;
        // With a frame, the bucket stands between its posts' sides, clear of them.
        let turn = if frame { along + 0.25 + (rng.next_u64() % 2) as f64 * 0.5 + rng.range(-0.12, 0.12) } else { rng.unit() };
        let at = beside(c, outer, s, rng.range(0.02, 0.06) * CELL, turn);
        let mut bucket = Piece::new(ellipse(at, s, s, 0.0, ROUND), Role::Wood, 1.4 * s, Shade::Round { from: 0.5 });
        bucket.accents.push((Role::Water, solid(ellipse(at, 0.7 * s, 0.7 * s, 0.0, ROUND))));
        bucket.accents.push((Role::Metal, annulus(ellipse(at, 0.98 * s, 0.98 * s, 0.0, ROUND), ellipse(at, 0.85 * s, 0.85 * s, 0.0, ROUND))));
        pieces.insert(0, bucket.of("floor"));
    }
    if frame {
        let post = 0.12 * CELL;
        for side in [-1.0, 1.0] {
            let at = place(c, [side * (outer + 0.6 * post), 0.0], along);
            pieces.insert(0, Piece::new(rectangle(at, post, post, along), Role::Wood, 2.2 * height, Shade::Flat).of("floor"));
        }
        let mut beam = Piece::new(rectangle(c, 2.0 * outer + 2.0 * post, 0.6 * post, along), Role::Wood, 2.2 * height, Shade::Flat);
        beam.accents.push((Role::Metal, solid(rectangle(c, 0.5 * r, 0.9 * post, along))));
        pieces.push(beam);
    }
    draw(cx, &p.hand, &mut rng, &p.slot, &p.placed, pieces)
}

/// `prop.brazier`'s parameters (cells).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Brazier {
    pub slot: String,
    pub placed: Placed,
    pub hand: Hand,
    /// The bowl's radius.
    pub radius: [f64; 2],
    pub height: [f64; 2],
    /// How many feet stand out from under it.
    pub feet: [u32; 2],
    /// The chance that it stands on a square stone foot.
    pub foot: f64,
    /// The chance that embers have spilled from it.
    pub spilled: f64,
}

checked!(
    Brazier,
    |p| Reach { body: p.radius[1] * 2.5, tall: p.height[1] },
    [
        (within(p.radius, 0.1, 1.0), "radius"),
        (within(p.height, 0.1, 2.0), "height"),
        (counts(p.feet, 3, 6), "feet"),
        (share(p.foot, 0.0, 1.0), "foot"),
        (share(p.spilled, 0.0, 1.0), "spilled"),
    ]
);

pub(super) fn draw_brazier(params: &toml::Table, seed: Seed) -> Result<Symbol, Error> {
    let p = read::<Brazier>(BRAZIER, params)?;
    let (cx, mut rng) = start(BRAZIER, seed);
    let c = centre(&p.placed);
    let r = cells(&mut rng, p.radius);
    let height = cells(&mut rng, p.height);
    let mut pieces = Vec::new();
    let feet = pick(&mut rng, p.feet);
    let lean = rng.unit();
    let mut on_foot = false;
    if rng.unit() < p.foot {
        let side = 2.0 * r * rng.range(1.3, 1.6);
        let turn = rng.range(-0.125, 0.125);
        let mut foot = Piece::new(rectangle(c, side, side, turn), Role::Stone, 0.3 * height, Shade::Flat);
        foot.lines.push(closed(rectangle(c, 0.8 * side, 0.8 * side, turn)));
        pieces.push(foot);
        on_foot = true;
    }
    for k in 0..feet {
        let dir = toward(lean + (f64::from(k) + rng.range(-0.1, 0.1)) / f64::from(feet));
        // On a foot, the feet stand out past its edge.
        let tip = add(c, mul(dir, r * if on_foot { rng.range(1.6, 1.9) } else { rng.range(1.3, 1.75) }));
        let side = mul([-dir[1], dir[0]], 0.12 * r);
        let root = add(c, mul(dir, 0.7 * r));
        pieces.push(Piece::new(
            vec![add(root, side), add(tip, mul(side, 0.6)), add(tip, mul(side, -0.6)), add(root, mul(side, -1.0))],
            Role::Metal,
            0.6 * height,
            Shade::Flat,
        ));
    }
    let mut bowl = Piece::new(ellipse(c, r, r, 0.0, ROUND), Role::Metal, height, Shade::Round { from: 0.55 });
    let coals = 0.78 * r;
    bowl.accents.push((Role::Accent, solid(stone(&mut rng, c, coals, 14, 0.06))));
    for _ in 0..3 + (rng.next_u64() % 5) {
        let at = add(c, mul(toward(rng.unit()), coals * rng.range(0.0, 0.75)));
        let size = rng.range(0.05, 0.1) * r;
        bowl.accents.push((Role::WallCap, solid(stone(&mut rng, at, size, 5, 0.3))));
    }
    bowl.lines.push(closed(ellipse(c, coals, coals, 0.0, ROUND)));
    // Now and then embers have spilled from it onto the floor, to one side.
    if rng.unit() < p.spilled {
        let toward_spill = rng.unit();
        for _ in 0..2 + (rng.next_u64() % 4) {
            let at = add(c, mul(toward(toward_spill + rng.range(-0.08, 0.08)), r * rng.range(1.2, 1.9)));
            let size = rng.range(0.05, 0.09) * r;
            pieces.insert(0, Piece::new(stone(&mut rng, at, size.max(0.03 * CELL), 5, 0.3), Role::Accent, 0.02 * CELL, Shade::Flat));
        }
    }
    pieces.push(bowl);
    draw(cx, &p.hand, &mut rng, &p.slot, &p.placed, pieces)
}

/// `prop.statue`'s parameters (cells).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Statue {
    pub slot: String,
    pub placed: Placed,
    pub hand: Hand,
    /// The plinth's side, and the figure's height.
    pub plinth: [f64; 2],
    pub height: [f64; 2],
    /// The chances that it is winged, holds a staff, and has lost its head (lying beside it).
    pub wings: f64,
    pub staff: f64,
    pub headless: f64,
}

checked!(
    Statue,
    |p| Reach { body: (0.72 * p.plinth[1] + 0.22).max(0.71 * p.plinth[1] * 1.03), tall: p.height[1] },
    [
        (within(p.plinth, 0.4, 1.5), "plinth"),
        (within(p.height, 0.5, 3.0), "height"),
        (share(p.wings, 0.0, 1.0), "wings"),
        (share(p.staff, 0.0, 1.0), "staff"),
        (share(p.headless, 0.0, 1.0), "headless"),
    ]
);

pub(super) fn draw_statue(params: &toml::Table, seed: Seed) -> Result<Symbol, Error> {
    let p = read::<Statue>(STATUE, params)?;
    let (cx, mut rng) = start(STATUE, seed);
    let c = centre(&p.placed);
    let ps = cells(&mut rng, p.plinth);
    let height = cells(&mut rng, p.height);
    let turn = rng.range(-0.03, 0.03);
    let mut plinth = Piece::new(rectangle(c, ps, ps, turn), Role::Stone, 0.3 * CELL, Shade::Flat);
    plinth.lines.push(closed(rectangle(c, 0.84 * ps, 0.84 * ps, turn)));
    let mut pieces = vec![plinth];
    // The figure faces one of eight ways; `k` scales it to its plinth.
    let facing = (rng.next_u64() % 8) as f64 / 8.0 + rng.range(-0.02, 0.02);
    let (fwd, k) = (toward(facing), ps / 0.85);
    let side = toward(facing + 0.25);
    let across = facing + 0.25;
    if rng.unit() < p.wings {
        for s in [-1.0, 1.0] {
            let at = add(c, add(mul(fwd, -0.12 * k), mul(side, s * 0.19 * k)));
            let wing: Vec<V> = stone(&mut rng, [0.0, 0.0], 0.15 * k, 9, 0.12).iter().map(|q| place(at, [q[0] * 1.5, q[1]], across + s * 0.06)).collect();
            pieces.push(Piece::new(wing, Role::Stone, 0.85 * height, Shade::Round { from: 0.2 }));
        }
    }
    pieces.push(Piece::new(ellipse(add(c, mul(fwd, 0.03 * k)), 0.21 * k, 0.17 * k, across, ROUND), Role::Stone, 0.75 * height, Shade::Round { from: 0.3 }));
    pieces.push(Piece::new(ellipse(c, 0.25 * k, 0.11 * k, across, ROUND), Role::Stone, 0.88 * height, Shade::Round { from: 0.3 }));
    if rng.unit() < p.staff {
        let s = if rng.unit() < 0.5 { 1.0 } else { -1.0 };
        let (a, b) = (add(c, add(mul(side, s * 0.2 * k), mul(fwd, -0.06 * k))), add(c, add(mul(side, s * 0.2 * k), mul(fwd, 0.3 * k))));
        let w = mul(side, 0.025 * k);
        pieces.push(Piece::new(vec![add(a, w), add(b, w), sub(b, w), sub(a, w)], Role::Stone, 0.95 * height, Shade::Flat));
    }
    let head_r = 0.085 * k;
    if rng.unit() < p.headless {
        // Its head lies on the floor beside the plinth, and its neck shows broken.
        let at = add(c, mul(toward(rng.unit()), 0.72 * ps + 0.04 * CELL + head_r));
        pieces.insert(0, Piece::new(stone(&mut rng, at, head_r, 10, 0.08), Role::Stone, 1.6 * head_r, Shade::Round { from: 0.2 }));
        if let Some(shoulders) = pieces.last_mut() {
            shoulders.lines.push(closed(stone(&mut rng, add(c, mul(fwd, 0.02 * k)), 0.05 * k, 7, 0.3)));
        }
    } else {
        pieces.push(Piece::new(ellipse(add(c, mul(fwd, 0.04 * k)), head_r, head_r, 0.0, 24), Role::Stone, height, Shade::Round { from: 0.2 }));
    }
    draw(cx, &p.hand, &mut rng, &p.slot, &p.placed, pieces)
}

/// `prop.sarcophagus`' parameters (cells).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Sarcophagus {
    pub slot: String,
    pub placed: Placed,
    pub hand: Hand,
    pub width: [f64; 2],
    pub length: [f64; 2],
    pub height: [f64; 2],
    pub turn: f64,
    /// The chances that its lid is pushed aside, and that it stands on a step.
    pub open: f64,
    pub step: f64,
}

checked!(
    Sarcophagus,
    |p| Reach {
        body: ((p.width[1] * 0.55) * (p.width[1] * 0.55) + (p.length[1] * 0.15) * (p.length[1] * 0.15)).sqrt()
            + ((p.width[1] * 0.48) * (p.width[1] * 0.48) + (p.length[1] * 0.49) * (p.length[1] * 0.49)).sqrt(),
        tall: p.height[1] + 0.06,
    },
    [
        (within(p.width, 0.3, 1.5), "width"),
        (within(p.length, 0.8, 3.0) && p.width[1] <= p.length[0], "length"),
        (within(p.height, 0.2, 1.5), "height"),
        (share(p.turn, 0.0, 0.125), "turn"),
        (share(p.open, 0.0, 1.0), "open"),
        (share(p.step, 0.0, 1.0), "step"),
    ]
);

pub(super) fn draw_sarcophagus(params: &toml::Table, seed: Seed) -> Result<Symbol, Error> {
    let p = read::<Sarcophagus>(SARCOPHAGUS, params)?;
    let (cx, mut rng) = start(SARCOPHAGUS, seed);
    let c = centre(&p.placed);
    let (w, l, height) = (cells(&mut rng, p.width), cells(&mut rng, p.length), cells(&mut rng, p.height));
    let turn = (rng.next_u64() % 2) as f64 * 0.5 + rng.range(-p.turn, p.turn);
    let mut pieces = Vec::new();
    if rng.unit() < p.step {
        let grow = rng.range(0.1, 0.15) * CELL;
        pieces.push(Piece::new(rectangle(c, w + 2.0 * grow, l + 2.0 * grow, turn), Role::Stone, 0.1 * CELL, Shade::Flat));
    }
    let mut chest = Piece::new(rectangle(c, w, l, turn), Role::Stone, height, Shade::Flat);
    let open = rng.unit() < p.open;
    let (at, lid_turn) = if open {
        chest.accents.push((Role::Wall, solid(rectangle(c, 0.78 * w, 0.88 * l, turn))));
        let s = if rng.unit() < 0.5 { 1.0 } else { -1.0 };
        let off = [s * rng.range(0.35, 0.55) * w, rng.range(-0.15, 0.15) * l];
        (place(c, off, turn), turn + s * rng.range(0.02, 0.05))
    } else {
        (c, turn + rng.range(-0.004, 0.004))
    };
    let mut lid = Piece::new(rectangle(at, 0.96 * w, 0.97 * l, lid_turn), Role::Stone, height + 0.06 * CELL, Shade::Flat);
    lid.lines.push(closed(rectangle(at, 0.82 * w, 0.88 * l, lid_turn)));
    if rng.unit() < 0.6 {
        // An effigy carved on it in relief, a shade darker: its robed body, its head, a fold.
        let body = vec![
            place(at, [-0.22 * w, -0.2 * l], lid_turn),
            place(at, [0.22 * w, -0.2 * l], lid_turn),
            place(at, [0.12 * w, 0.36 * l], lid_turn),
            place(at, [-0.12 * w, 0.36 * l], lid_turn),
        ];
        lid.accents.push((Role::Joint, solid(body)));
        lid.accents.push((Role::Joint, solid(ellipse(place(at, [0.0, -0.3 * l], lid_turn), 0.11 * w, 0.11 * w, 0.0, 16))));
        lid.lines.push(segment(at, [0.0, -0.12 * l], [0.0, 0.3 * l], lid_turn));
    } else {
        lid.lines.push(segment(at, [0.0, -0.32 * l], [0.0, 0.32 * l], lid_turn));
        lid.lines.push(segment(at, [-0.25 * w, -0.14 * l], [0.25 * w, -0.14 * l], lid_turn));
    }
    pieces.push(chest);
    pieces.push(lid);
    draw(cx, &p.hand, &mut rng, &p.slot, &p.placed, pieces)
}

/// `prop.fire`'s parameters (cells).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Fire {
    pub slot: String,
    pub placed: Placed,
    pub hand: Hand,
    /// The ring of stones' radius, how many stones and how many logs.
    pub ring: [f64; 2],
    pub stones: [u32; 2],
    pub logs: [u32; 2],
    /// The chances of a cauldron on a tripod over it, and else of a spit.
    pub cauldron: f64,
    pub spit: f64,
}

checked!(
    Fire,
    |p| Reach { body: p.ring[1] + 0.16, tall: 0.6 },
    [
        (within(p.ring, 0.15, 0.8), "ring"),
        (counts(p.stones, 4, 16), "stones"),
        (counts(p.logs, 1, 5), "logs"),
        (share(p.cauldron, 0.0, 1.0), "cauldron"),
        (share(p.spit, 0.0, 1.0), "spit"),
    ]
);

pub(super) fn draw_fire(params: &toml::Table, seed: Seed) -> Result<Symbol, Error> {
    let p = read::<Fire>(FIRE, params)?;
    let (cx, mut rng) = start(FIRE, seed);
    let c = centre(&p.placed);
    let r = cells(&mut rng, p.ring);
    let mut ash = Piece::new(stone(&mut rng, c, 0.92 * r, 14, 0.06), Role::Joint, 0.01 * CELL, Shade::Flat);
    ash.accents.push((Role::Accent, solid(stone(&mut rng, c, 0.55 * r, 11, 0.2))));
    for _ in 0..4 + (rng.next_u64() % 4) {
        let at = add(c, mul(toward(rng.unit()), rng.range(0.0, 0.45) * r));
        let size = rng.range(0.025, 0.04) * CELL;
        ash.accents.push((Role::WallCap, solid(stone(&mut rng, at, size, 5, 0.3))));
    }
    let mut pieces = vec![ash];
    let n = pick(&mut rng, p.logs);
    let a0 = rng.unit();
    for k in 0..n {
        let at = add(c, mul(toward(rng.unit()), rng.range(0.0, 0.08) * r));
        let mut log = Piece::new(
            rectangle(at, r * rng.range(0.95, 1.25), 0.09 * CELL, a0 + f64::from(k) / f64::from(n) * 0.5 + rng.range(-0.03, 0.03)),
            Role::Wood,
            (0.05 + 0.03 * f64::from(k)) * CELL,
            Shade::Flat,
        );
        log.accents.push((Role::Wall, solid(ellipse(at, 0.04 * CELL, 0.04 * CELL, 0.0, 8))));
        pieces.push(log);
    }
    let count = pick(&mut rng, p.stones);
    let s0 = rng.unit();
    for k in 0..count {
        let at = add(c, mul(toward(s0 + (f64::from(k) + rng.range(-0.15, 0.15)) / f64::from(count)), r * rng.range(0.97, 1.03)));
        let size = rng.range(0.065, 0.1) * CELL;
        pieces.push(chip(&mut rng, at, size, 0.25));
    }
    if rng.unit() < p.cauldron {
        let lean = rng.unit();
        let pot = rng.range(0.16, 0.2) * CELL;
        let mut legs = Vec::new();
        for k in 0..3 {
            let dir = toward(lean + f64::from(k) / 3.0);
            let (a, b) = (add(c, mul(dir, 0.6 * pot)), add(c, mul(dir, r + 0.1 * CELL)));
            let w = mul([-dir[1], dir[0]], 0.018 * CELL);
            legs.push(Piece::new(vec![add(a, w), add(b, w), sub(b, w), sub(a, w)], Role::Metal, 0.55 * CELL, Shade::Flat).of("leg"));
        }
        let mut cauldron = Piece::new(ellipse(c, pot, pot, 0.0, ROUND), Role::Metal, 0.5 * CELL, Shade::Round { from: 0.5 });
        cauldron.accents.push((Role::Wall, solid(ellipse(c, 0.75 * pot, 0.75 * pot, 0.0, ROUND))));
        pieces.extend(legs);
        pieces.push(cauldron);
    } else if rng.unit() < p.spit {
        let along = rng.unit();
        let dir = toward(along);
        for s in [-1.0, 1.0] {
            pieces.push(
                Piece::new(rectangle(add(c, mul(dir, s * (r + 0.08 * CELL))), 0.07 * CELL, 0.07 * CELL, along), Role::Wood, 0.45 * CELL, Shade::Flat)
                    .of("post"),
            );
        }
        let mut bar = Piece::new(rectangle(c, 2.0 * r + 0.24 * CELL, 0.03 * CELL, along), Role::Metal, 0.46 * CELL, Shade::Flat);
        bar.accents.push((Role::Wood, solid(ellipse(c, 0.2 * r, 0.1 * CELL, along, 16))));
        pieces.push(bar);
    }
    draw(cx, &p.hand, &mut rng, &p.slot, &p.placed, pieces)
}
