//! Market Town's waterside, seen from above (see [`super`] for how pieces become a symbol);
//! lengths are units. Each piece shows the water it stands by, in the look's `water`, so it reads
//! alone; on a map that water lies over the river or harbour of the same role.
//!
//! - `town.quay`: a stone quay along the water (05 §4.2: "a stone band with a dashed joint
//!   line"), its edge bent a little, coping joints along it; now and then steps down into the
//!   water or a jetty out over it, a few bollards near its edge.
//! - `town.bridge`: a stone bridge over a river crossing a little out of square: its deck a
//!   roadway between stone parapets, splayed where it meets the banks and bent a little at its
//!   middle, its piers' cutwaters pointing up and down the stream; now and then a house stands
//!   on it.

use fantasymapcraft_base::Seed;
use fantasymapcraft_pack::{Role, Symbol};
use serde::{Deserialize, Serialize};

use super::{CELL, Lot, Piece, Reach, Roof, band, block, centred, checked, draw, share, units, within};
use crate::Error;
use crate::generators::ink::read;
use crate::generators::prop::{Placed, centre, counts, ellipse, pick, rectangle, start};
use crate::hand::{Hand, V, add, length, lerp, mul, rotate, sub};

pub const QUAY: &str = "town.quay";
pub const BRIDGE: &str = "town.bridge";

/// `town.quay`'s parameters (units).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Quay {
    pub slot: String,
    pub placed: Placed,
    pub hand: Hand,
    pub length: [f64; 2],
    /// The stone band's width, and the water shown below it.
    pub width: [f64; 2],
    pub water: [f64; 2],
    /// The most its edge bends at a joint, in turns.
    pub kink: f64,
    /// The chance of steps down into the water, and of a jetty out over it.
    pub steps: f64,
    pub jetty: f64,
    pub bollards: [u32; 2],
}

/// How far steps and a jetty reach out over the water, at most, units.
const STEPS: f64 = 0.35;
const JETTY: f64 = 0.9;

checked!(
    Quay,
    |p| Reach { x: p.length[1] / 2.0, y: (p.width[1] + p.water[1].max(JETTY + 0.1) + 6.3 * p.kink * p.length[1]) / 2.0, tall: QUAY_HEIGHT },
    [
        (within(p.length, 0.5, 8.0), "length"),
        (within(p.width, 0.1, 1.5), "width"),
        (within(p.water, 0.2, 2.0), "water"),
        (share(p.kink, 0.0, 0.05), "kink"),
        (share(p.steps, 0.0, 1.0), "steps"),
        (share(p.jetty, 0.0, 1.0), "jetty"),
        (counts(p.bollards, 0, 8), "bollards"),
    ]
);

/// How high a quay stands over the water, units.
const QUAY_HEIGHT: f64 = 0.2;

pub(super) fn draw_quay(params: &toml::Table, seed: Seed) -> Result<Symbol, Error> {
    let p = read::<Quay>(QUAY, params)?;
    let (cx, mut rng) = start(QUAY, seed);
    let (l, qw, ww) = (units(&mut rng, p.length), units(&mut rng, p.width), units(&mut rng, p.water));
    let bend = rng.range(-p.kink, p.kink);
    let at = rng.range(0.3, 0.7) * l;
    // The water's edge, left to right: the quay above it, the water below.
    let edge = [[0.0, 0.0], [at, 0.0], add([at, 0.0], rotate([l - at, 0.0], bend))];
    let off = |dy: f64| edge.iter().map(|&q| add(q, [0.0, dy])).collect::<Vec<V>>();
    let between = |a: Vec<V>, b: Vec<V>| a.into_iter().chain(b.into_iter().rev()).collect::<Vec<V>>();
    let water = Piece::new(between(off(0.0), off(ww)), Role::Water, 0.0).edged(0.0);
    let h = QUAY_HEIGHT * CELL;
    let mut quay = Piece::new(between(off(-qw), off(0.0)), Role::Quay, h);
    // The dashed joint line down its middle, and coping joints across its edge.
    let middle = off(-qw / 2.0);
    let (dash, gap) = (0.16 * CELL, 0.09 * CELL);
    for w in middle.windows(2) {
        let len = length(sub(w[1], w[0])).max(1.0);
        let n = (len / (dash + gap)).floor() as usize;
        for k in 0..n {
            let s = k as f64 * (dash + gap) / len;
            quay.lines.push(vec![lerp(w[0], w[1], s), lerp(w[0], w[1], s + dash / len)]);
        }
    }
    let mut x = rng.range(0.1, 0.3) * CELL;
    while x < l - 0.1 * CELL {
        let q = lerp(edge[0], edge[2], x / l);
        let y = edge_y(&edge, q[0]);
        quay.lines.push(vec![[q[0], y - 0.22 * qw], [q[0], y]]);
        x += rng.range(0.22, 0.4) * CELL;
    }
    let mut pieces = vec![water];
    if rng.unit() < p.steps {
        let (sw, out) = (rng.range(0.3, 0.45) * CELL, rng.range(0.22, STEPS) * CELL);
        let sx = rng.range(0.15, 0.85) * l;
        let y = edge_y(&edge, sx);
        let mut steps = Piece::new(rectangle([sx, y + out / 2.0 - 0.05 * qw], sw, out + 0.1 * qw, 0.0), Role::Quay, 0.6 * h);
        let n = 4 + (rng.next_u64() % 3) as usize;
        for k in 1..n {
            let sy = y + out * k as f64 / n as f64;
            steps.lines.push(vec![[sx - sw / 2.0, sy], [sx + sw / 2.0, sy]]);
        }
        pieces.push(steps);
    } else if rng.unit() < p.jetty {
        let (jw, out) = (rng.range(0.18, 0.28) * CELL, rng.range(0.5, JETTY) * CELL);
        let jx = rng.range(0.2, 0.8) * l;
        let y = edge_y(&edge, jx);
        let mut jetty = Piece::new(rectangle([jx, y + out / 2.0 - 0.05 * qw], jw, out + 0.1 * qw, 0.0), Role::Quay, 0.5 * h);
        jetty.lines.push(vec![[jx, y], [jx, y + out]]);
        pieces.push(jetty);
    }
    pieces.push(quay);
    for _ in 0..pick(&mut rng, p.bollards) {
        let bx = rng.range(0.05, 0.95) * l;
        let r = 0.045 * CELL;
        pieces.push(Piece::new(ellipse([bx, edge_y(&edge, bx) - 0.12 * qw - r], r, r, 0.0, 10), Role::Ink, h + 0.12 * CELL).edged(0.0));
    }
    let placed = &p.placed;
    draw(cx, &p.hand, &mut rng, &p.slot, placed, centred(pieces, centre(placed)))
}

/// The edge's height at `x` along it.
fn edge_y(edge: &[V; 3], x: f64) -> f64 {
    let (a, b) = if x <= edge[1][0] { (edge[0], edge[1]) } else { (edge[1], edge[2]) };
    let run = (b[0] - a[0]).abs().max(1.0);
    a[1] + (b[1] - a[1]) * (x - a[0]) / run
}

/// `town.bridge`'s parameters (units).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Bridge {
    pub slot: String,
    pub placed: Placed,
    pub hand: Hand,
    pub roof: Roof,
    /// The river's width, and the deck's.
    pub span: [f64; 2],
    pub width: [f64; 2],
    /// How far the deck runs onto each bank, and how much wider it splays there.
    pub bank: [f64; 2],
    pub splay: [f64; 2],
    /// The most the river crosses out of square, and the most the deck bends at its middle, in
    /// turns.
    pub skew: f64,
    pub bend: f64,
    pub piers: [u32; 2],
    /// The chance a house stands on it.
    pub house: f64,
}

/// How far the river runs up and down past the deck, from and to, units.
const REACH: [f64; 2] = [0.35, 0.6];

checked!(
    Bridge,
    |p| {
        let half = p.width[1] * p.splay[1] / 2.0 + REACH[1];
        let length = p.span[1] * 1.1 + 2.0 * p.bank[1];
        Reach {
            x: (length / 2.0).max(p.span[1] * 1.1 / 2.0 + 6.3 * p.skew * half),
            y: half + 6.3 * p.bend * length / 2.0,
            tall: p.roof.eaves + p.roof.pitch * 0.3 + DECK + 0.1,
        }
    },
    [
        (within(p.span, 0.3, 4.0), "span"),
        (within(p.width, 0.15, 1.0), "width"),
        (within(p.bank, 0.1, 1.5), "bank"),
        (within(p.splay, 1.0, 2.0), "splay"),
        (share(p.skew, 0.0, 0.07), "skew"),
        (share(p.bend, 0.0, 0.05), "bend"),
        (counts(p.piers, 0, 4), "piers"),
        (share(p.house, 0.0, 1.0), "house"),
        (p.roof.check().is_ok(), "roof"),
    ]
);

/// How high the deck stands over the water, units.
const DECK: f64 = 0.35;

/// A deck `w` wide over a river `across` wide, `length` long in all, splaying to `splay` times as
/// wide at its ends; its halves turned by `left` and `right` about its middle.
fn deck(w: f64, across: f64, length: f64, splay: f64, left: f64, right: f64) -> Vec<V> {
    let (a, b, c) = (length / 2.0, across / 2.0, w * splay / 2.0);
    let half = |s: f64, turn: f64| -> [V; 3] { [rotate([s * a, -c], turn), rotate([s * b, -w / 2.0], turn), rotate([s * b, w / 2.0], turn)] };
    let ([l0, l1, l2], [r0, r1, r2]) = (half(-1.0, left), half(1.0, right));
    let (l3, r3) = (rotate([-a, c], left), rotate([a, c], right));
    vec![l0, l1, [0.0, -w / 2.0], r1, r0, r3, r2, [0.0, w / 2.0], l2, l3]
}

pub(super) fn draw_bridge(params: &toml::Table, seed: Seed) -> Result<Symbol, Error> {
    let p = read::<Bridge>(BRIDGE, params)?;
    let (cx, mut rng) = start(BRIDGE, seed);
    let (span, w, bank) = (units(&mut rng, p.span), units(&mut rng, p.width), units(&mut rng, p.bank));
    let splay = rng.range(p.splay[0], p.splay[1]);
    let (skew, bend) = (rng.range(-p.skew, p.skew), rng.range(-p.bend, p.bend));
    let half = w * splay / 2.0 + rng.range(REACH[0], REACH[1]) * CELL;
    // The river runs down the page, turned by `skew`; the deck crosses it left to right.
    let down = rotate([0.0, 1.0], skew);
    let across = span / (1.0 - 19.74 * skew * skew).max(0.5);
    let mut pieces = vec![Piece::new(band(&[mul(down, -half), mul(down, half)], across), Role::Water, 0.0).edged(0.0)];
    let h = DECK * CELL;
    let n = pick(&mut rng, p.piers);
    for k in 1..=n {
        let x = -across / 2.0 + across * k as f64 / (n + 1) as f64;
        let (t, reach) = (0.16 * CELL, w / 2.0 + rng.range(0.15, 0.25) * CELL);
        let at = |along: f64, side: f64| add([x + side * t / 2.0, 0.0], mul(down, along));
        let pier = vec![at(-reach, 0.0), at(-reach + t, 1.0), at(reach - t, 1.0), at(reach, 0.0), at(reach - t, -1.0), at(-reach + t, -1.0)];
        pieces.push(Piece::new(pier, Role::Quay, 0.8 * h));
    }
    // The deck is stone, its parapets its edges, the roadway between them.
    let length = across + 2.0 * bank;
    let parapet = 0.09 * CELL;
    let mut stone = Piece::new(deck(w, across, length, splay, -bend / 2.0, bend / 2.0), Role::Quay, h);
    stone.accents.push((Role::Street, deck(w - 2.0 * parapet, across, length + 2.0 * parapet, splay, -bend / 2.0, bend / 2.0)));
    pieces.push(stone);
    if rng.unit() < p.house {
        let (hw, hd) = (rng.range(0.4, 0.6) * CELL, w * rng.range(1.25, 1.5));
        let x = rng.range(-0.3, 0.3) * across;
        let turn = if x < 0.0 { -bend / 2.0 } else { bend / 2.0 };
        let covering = p.roof.material(&mut rng);
        let hip = p.roof.hips(&mut rng);
        let mut house = block(&p.hand, &p.roof, Lot { c: rotate([x, 0.0], turn), w: hw, d: hd, turn }, hip, covering);
        house.height += h;
        pieces.push(house);
    }
    let placed = &p.placed;
    draw(cx, &p.hand, &mut rng, &p.slot, placed, centred(pieces, centre(placed)))
}
