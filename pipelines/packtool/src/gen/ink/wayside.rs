//! `ink.wayside`: what stands along the ways of a Parchment map and on the ground between: a windmill, bridges, a cave
//! mouth, a ring of standing stones, the strokes of open ground and of a marsh, and an arrow for a way that leaves the map.
//! Drawn as the landmarks are ([`super::landmark`]), from the front and a little above, the light from the upper left.
//!
//! - **windmill**: a round tower narrower at its top under a low cap, a door, and four latticed sails about a hub, turned a
//!   seeded way; with the `annex` chance a low gallery runs round the tower.
//! - **bridge**: a stone bridge from bank to bank, humped, on one to three round arches, its parapet a line along the road;
//!   the far side of each arch is its face in shade.
//! - **timber**: a wooden bridge, its bowed deck of planks seen a little from above, on piles at the banks and trestles
//!   between them, a rail on posts along either side. The deck's near beam is in shade.
//! - **cave**: a rocky knoll with a dark mouth, its right flank in shade; with the `annex` chance a second, lower mouth.
//! - **stones**: seven standing stones round a ring, the far ones smaller and behind; with the `annex` chance two
//!   near ones carry a lintel.
//! - **plain**: three to five long light strokes, now and then one that ends in a dot.
//! - **marsh**: short level strokes of standing water with tufts of reed between them.
//! - **arrow**: a shaft and two barbs, pointing right; the map turns it.
//!
//! - `ground` (fill), or `paper` as `walls` says: bodies; `settlement` (fill): the mill's cap; `shade` (shade): the faces away from the light, and the
//!   strokes of open ground; `ink` (shade): hatching; `ink` (ink): outlines, mouths, reeds, the arrow.
//!
//! The footprint is a band across the base from end to end; the anchor the middle of the box on the base.

use fantasymapcraft_base::Seed;
use fantasymapcraft_base::canon::canon_sin_cos;
use fantasymapcraft_geom::{BoolOp, MultiPolygon};
use fantasymapcraft_pack::{PartKind, Role, Symbol};
use serde::{Deserialize, Serialize};

use super::landmark::{right_of, ring_of};
use super::{Checked, Ctx, Finish, Piece, Placed, Walls, at, compose, finish, grid, outline, pick, read, share, upper_left, weighted, within};
use crate::Error;
use crate::hand::hatch::hatch;
use crate::hand::pen::pen_line;
use crate::hand::ridge::ridgeline;
use crate::hand::{Hand, V, combine, region, union_all};
use crate::rng::Stream;

/// The generator's id.
pub const ID: &str = "ink.wayside";
/// The generator's version: what it draws for a seed and parameters changes only with it.
pub const VERSION: u32 = 1;

const ORDER: [(Role, PartKind); 5] = [
    (Role::Ground, PartKind::Fill),
    (Role::Settlement, PartKind::Fill),
    (Role::Shade, PartKind::Shade),
    (Role::Ink, PartKind::Shade),
    (Role::Ink, PartKind::Ink),
];

/// What is drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Windmill,
    Bridge,
    Timber,
    Cave,
    Stones,
    Plain,
    Marsh,
    Arrow,
}

/// `ink.wayside`'s parameters (quanta of the box unless said).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Wayside {
    pub slot: String,
    pub placed: Placed,
    pub hand: Hand,
    pub kind: Kind,
    /// How wide it is, as a share of the box's width, from and to.
    pub width: [f64; 2],
    /// How tall it is above the base, as a share of the box's height above the base, from and to.
    pub height: [f64; 2],
    /// The chance of the kind's extra piece (see the [module](self) docs).
    pub annex: f64,
    /// What fills its walls.
    #[serde(default, skip_serializing_if = "Walls::is_ground")]
    pub walls: Walls,
}

impl Checked for Wayside {
    fn check(&self) -> Result<(), String> {
        self.placed.check(&self.slot)?;
        let [w, _] = self.placed.size.map(|s| s as f64);
        let (base, pen) = (self.placed.base_y as f64, self.hand.weight);
        let checks = [
            (within(self.width, 0.2, 0.95) && self.width[1] * w / 2.0 + pen <= w / 2.0, "width"),
            (within(self.height, 0.05, 1.0) && self.height[1] * base + pen <= base, "height"),
            (share(self.annex, 0.0, 1.0), "annex"),
        ];
        match checks.into_iter().find(|(ok, _)| !ok) {
            Some((_, what)) => Err(what.to_owned()),
            None => upper_left(&self.hand),
        }
    }
}

pub(super) fn draw(params: &toml::Table, seed: Seed) -> Result<Symbol, Error> {
    generate(&read::<Wayside>(ID, params)?, seed)
}

/// The room a drawing has: its ends, its base and its height above the base.
#[derive(Clone, Copy)]
struct Room {
    x0: f64,
    x1: f64,
    base: f64,
    h: f64,
}

impl Room {
    fn mid(self) -> f64 {
        (self.x0 + self.x1) / 2.0
    }

    fn wide(self) -> f64 {
        self.x1 - self.x0
    }
}

/// The drawing of `seed` under `p`.
pub fn generate(p: &Wayside, seed: Seed) -> Result<Symbol, Error> {
    let cx = Ctx { id: ID, seed };
    let mut rng = Stream::new(ID, seed);
    let mid = p.placed.size[0] as f64 / 2.0;
    let base = p.placed.base_y as f64;
    let half = rng.range(p.width[0], p.width[1]) * mid;
    let room = Room { x0: mid - half, x1: mid + half, base, h: rng.range(p.height[0], p.height[1]) * base };
    let annex = rng.unit() < p.annex;
    let mut by = Drawing { cx, hand: &p.hand, rng: &mut rng };
    let pieces = match p.kind {
        Kind::Windmill => by.windmill(room, annex)?,
        Kind::Bridge => vec![by.bridge(room)?],
        Kind::Timber => by.timber(room)?,
        Kind::Cave => vec![by.cave(room, annex)?],
        Kind::Stones => by.stones(room, annex)?,
        Kind::Plain => vec![by.plain(room)?],
        Kind::Marsh => vec![by.marsh(room)?],
        Kind::Arrow => vec![by.arrow(room)?],
    };
    let parts = p.walls.fill(compose(cx, pieces, &ORDER)?);
    finish(cx, Finish { slot: &p.slot, placed: &p.placed, view: p.hand.view, feet: [grid(room.x0), grid(room.x1)], anchor_x: grid(mid) }, parts)
}

/// `a` to `b`, a share `t` of the way.
fn along(a: V, b: V, t: f64) -> V {
    [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t]
}

/// The points of an ellipse's arc about `c`, from turn `from` to turn `to` (clockwise on the page from the right).
fn arc(c: V, r: V, from: f64, to: f64) -> Vec<V> {
    (0..=16)
        .map(|k| {
            let (s, co) = canon_sin_cos(from + (to - from) * f64::from(k) / 16.0);
            [c[0] + r[0] * co, c[1] + r[1] * s]
        })
        .collect()
}

struct Drawing<'a> {
    cx: Ctx,
    hand: &'a Hand,
    rng: &'a mut Stream,
}

impl Drawing<'_> {
    fn shape(&self, points: &[V]) -> Result<MultiPolygon, Error> {
        region(&[ring_of(self.cx, points)?]).map_err(|e| self.cx.hand(e))
    }

    fn join(&self, parts: Vec<MultiPolygon>) -> Result<MultiPolygon, Error> {
        union_all(parts).map_err(|e| self.cx.hand(e))
    }

    fn cut(&self, a: &MultiPolygon, b: &MultiPolygon, op: BoolOp) -> Result<MultiPolygon, Error> {
        combine(a, b, op).map_err(|e| self.cx.hand(e))
    }

    /// The pen along `path`, `times` as heavy as the hand's.
    fn line(&mut self, path: &[V], times: f64) -> Result<MultiPolygon, Error> {
        let points = ring_of(self.cx, path)?;
        pen_line(&weighted(self.hand, times), self.rng, &points).map_err(|e| self.cx.hand(e))
    }

    /// A timber along `path`: the pen as in [`Self::line`], but steadier and cut square at its ends.
    fn timber_line(&mut self, path: &[V], times: f64) -> Result<MultiPolygon, Error> {
        let points = ring_of(self.cx, path)?;
        let hand = Hand { taper: 0.0, variation: self.hand.variation * 0.4, ..weighted(self.hand, times) };
        pen_line(&hand, self.rng, &points).map_err(|e| self.cx.hand(e))
    }

    /// Hatching of `face` from the guide `path` towards the lower left, `reach` long.
    fn hatched(&mut self, face: &MultiPolygon, path: &[V], reach: [f64; 2]) -> Result<MultiPolygon, Error> {
        let guide = ring_of(self.cx, path)?;
        let strokes = hatch(self.hand, self.rng, &guide, [-1.0, 0.35], reach).map_err(|e| self.cx.hand(e))?;
        self.cut(&strokes.region, face, BoolOp::Intersection)
    }

    /// A body with its face away from the light right of `x`, outlined; `ink` drawn over it.
    fn body(&mut self, body: MultiPolygon, x: f64, mut ink: Vec<MultiPolygon>) -> Result<Piece, Error> {
        let face = right_of(self.cx, &body, x)?;
        ink.push(outline(self.cx, self.hand, self.rng, &body)?);
        let ink = self.join(ink)?;
        Ok(Piece {
            body: body.clone(),
            layers: vec![(Role::Ground, PartKind::Fill, body), (Role::Shade, PartKind::Shade, face), (Role::Ink, PartKind::Ink, ink)],
        })
    }

    fn windmill(&mut self, r: Room, gallery: bool) -> Result<Vec<Piece>, Error> {
        // The sails reach the room's top and sides; the hub stands on the cap's front.
        let sail = r.wide() / 2.0;
        let hub = [r.mid(), r.base - r.h + sail * 0.94];
        let foot = r.wide() * self.rng.range(0.24, 0.29);
        let neck = foot * self.rng.range(0.6, 0.7);
        let top = hub[1] + foot * 0.05;
        let walls = self.shape(&[[r.mid() - foot, r.base], [r.mid() - neck, top], [r.mid() + neck, top], [r.mid() + foot, r.base]])?;
        let (door, tall) = (foot * 0.22, foot * 0.75);
        let mut leaf = vec![[r.mid() - foot * 0.25 - door, r.base]];
        leaf.extend(arc([r.mid() - foot * 0.25, r.base - tall + door], [door, door], 0.5, 1.0));
        leaf.push([r.mid() - foot * 0.25 + door, r.base]);
        let mut ink = vec![self.shape(&leaf)?];
        if gallery {
            let y = r.base - (r.base - top) * self.rng.range(0.42, 0.52);
            ink.push(self.line(&[[r.mid() - foot * 1.12, y], [r.mid() + foot * 1.12, y]], 0.9)?);
        }
        let turned = r.mid() + foot * self.rng.range(0.1, 0.25);
        let mut tower = self.body(walls, turned, ink)?;
        let face = tower.layers[1].2.clone();
        let hatching = self.hatched(&face, &[[r.mid() + neck, top], [r.mid() + foot, r.base - foot * 0.2]], [foot * 0.4, foot * 0.7])?;
        tower.layers.push((Role::Ink, PartKind::Shade, hatching));
        let mut dome = arc([r.mid(), top], [neck * 1.18, neck * 1.05], 0.5, 1.0);
        dome.dedup();
        let cap = self.shape(&dome)?;
        let mut roof = self.body(cap, r.mid() + neck * 0.2, Vec::new())?;
        roof.layers[0].0 = Role::Settlement;
        // Four sails, a quarter turn apart: a stock from the hub, and a frame of canvas on its clockwise side.
        let turn = self.rng.range(0.04, 0.2);
        let mut frames = Vec::new();
        let mut lines = Vec::new();
        for k in 0..4 {
            let (s, c) = canon_sin_cos(turn + f64::from(k) / 4.0);
            let to = |a: f64, b: f64| [hub[0] + c * a - s * b, hub[1] + s * a + c * b];
            let (near, far, wide) = (sail * 0.24, sail * 0.93, sail * 0.23);
            let frame = [to(near, 0.0), to(far, 0.0), to(far, wide), to(near, wide)];
            frames.push(self.shape(&frame)?);
            lines.push(self.line(&[hub, to(sail * 0.97, 0.0)], 0.9)?);
            lines.push(self.line(&[frame[1], frame[2], frame[3], frame[0]], 0.55)?);
            for bar in [0.35, 0.68] {
                lines.push(self.line(&[along(frame[0], frame[1], bar), along(frame[3], frame[2], bar)], 0.45)?);
            }
        }
        let knob = arc(hub, [sail * 0.07, sail * 0.07], 0.0, 1.0);
        lines.push(self.shape(knob.get(..16).unwrap_or(&knob))?);
        let (cloth, lines) = (self.join(frames)?, self.join(lines)?);
        let sails = Piece { body: cloth.clone(), layers: vec![(Role::Ground, PartKind::Fill, cloth), (Role::Ink, PartKind::Ink, lines)] };
        Ok(vec![tower, roof, sails])
    }

    fn bridge(&mut self, r: Room) -> Result<Piece, Error> {
        let arches = pick(self.rng, [1, 3]);
        let hump = r.h * self.rng.range(0.3, 0.45);
        let road = |t: f64| r.base - r.h + hump * (2.0 * t - 1.0) * (2.0 * t - 1.0);
        let top: Vec<V> = (0..=12).map(|k| f64::from(k) / 12.0).map(|t| [r.x0 + r.wide() * t, road(t)]).collect();
        let mut points = vec![[r.x0, r.base]];
        points.extend(top.iter().copied());
        points.push([r.x1, r.base]);
        let mut stone = self.shape(&points)?;
        let deck = r.h * 0.3;
        let span = r.wide() * 0.86 / f64::from(arches);
        let mut shade = Vec::new();
        for k in 0..arches {
            let x = r.x0 + r.wide() * 0.07 + span * (f64::from(k) + 0.5);
            let half = span * self.rng.range(0.36, 0.41);
            let rise = (r.base - road((x - r.x0) / r.wide()) - deck).max(r.h * 0.2);
            let hole = |dx: f64| {
                let mut ring = arc([x + dx, r.base + 1.0], [half, rise], 0.5, 1.0);
                ring.dedup();
                ring
            };
            let (open, seen) = (self.shape(&hole(0.0))?, self.shape(&hole(-half * 0.3))?);
            // The vault's far side shows on the right, where the light does not reach.
            shade.push(self.cut(&open, &seen, BoolOp::Difference)?);
            stone = self.cut(&stone, &open, BoolOp::Difference)?;
        }
        let shade = self.join(shade)?;
        let parapet: Vec<V> = top.iter().map(|q| [q[0], q[1] + r.h * 0.13]).collect();
        let mut ink = vec![outline(self.cx, self.hand, self.rng, &stone)?, self.line(&parapet, 0.55)?];
        for _ in 0..pick(self.rng, [3, 5]) {
            let t = self.rng.range(0.08, 0.92);
            let (x, y) = (r.x0 + r.wide() * t, road(t) + r.h * self.rng.range(0.2, 0.26));
            ink.push(self.line(&[[x, y], [x + r.wide() * 0.05, y]], 0.5)?);
        }
        let ink = self.join(ink)?;
        let body = self.join(vec![stone.clone(), shade.clone()])?;
        Ok(Piece { body, layers: vec![(Role::Ground, PartKind::Fill, stone), (Role::Shade, PartKind::Shade, shade), (Role::Ink, PartKind::Ink, ink)] })
    }

    fn timber(&mut self, r: Room) -> Result<Vec<Piece>, Error> {
        // The rails stand twice as high as the deck is deep, so that their lines lie apart from its edges.
        let depth = r.h * self.rng.range(0.145, 0.165);
        let rail = depth * self.rng.range(1.85, 2.05);
        let bow = r.h * self.rng.range(0.15, 0.24);
        // The deck runs from bank to bank, its far edge further up and a little to the right.
        let skew = r.wide() * 0.05;
        let (x0, run) = (r.x0 + r.wide() * 0.01, r.wide() * 0.93);
        let near = |t: f64| [x0 + run * t, r.base - r.h + rail + depth + bow * (2.0 * t - 1.0) * (2.0 * t - 1.0)];
        let far = |t: f64| [near(t)[0] + skew, near(t)[1] - depth];
        let edge = |at: &dyn Fn(f64) -> V, up: f64| (0..=12).map(|k| at(f64::from(k) / 12.0)).map(|q| [q[0], q[1] - up]).collect::<Vec<V>>();
        let beam = r.h * 0.1;

        // Piles at either bank and trestles between, down to the ground, each a pair of legs under a cross-beam.
        let trestles = pick(self.rng, [2, 3]);
        let mut legs = Vec::new();
        for k in 0..=trestles + 1 {
            let bank = k == 0 || k == trestles + 1;
            let t = 0.035 + 0.93 * f64::from(k) / f64::from(trestles + 1);
            let q = near(t);
            let top = q[1] + beam;
            if bank {
                legs.push(self.timber_line(&[[q[0], top], [q[0], r.base]], 0.9)?);
                continue;
            }
            let half = r.wide() * 0.022;
            legs.push(self.timber_line(&[[q[0] - half, top], [q[0] - half * 1.9, r.base]], 0.75)?);
            legs.push(self.timber_line(&[[q[0] + half, top], [q[0] + half * 1.9, r.base]], 0.75)?);
            let tie = top + (r.base - top) * 0.5;
            legs.push(self.timber_line(&[[q[0] - half * 2.1, tie], [q[0] + half * 2.1, tie]], 0.45)?);
        }

        let posts = pick(self.rng, [5, 6]);
        let post = |k: u32| (f64::from(k) + 0.15) / (f64::from(posts) - 0.7);
        let mut back = vec![self.timber_line(&edge(&far, rail * 0.95), 0.36)?];
        for k in 0..posts {
            let q = far(post(k));
            back.push(self.timber_line(&[q, [q[0], q[1] - rail * 0.95]], 0.36)?);
        }
        let mut front = vec![self.timber_line(&edge(&near, rail), 0.72)?];
        for k in 0..posts {
            let q = near(post(k));
            front.push(self.timber_line(&[[q[0], q[1] + beam * 0.5], [q[0], q[1] - rail * 1.15]], 0.72)?);
        }

        let mut ring = edge(&near, 0.0);
        ring.extend(edge(&far, 0.0).into_iter().rev());
        let deck = self.shape(&ring)?;
        let mut side = edge(&near, 0.0);
        side.extend(edge(&near, -beam).into_iter().rev());
        let side = self.shape(&side)?;
        let n = pick(self.rng, [12, 15]);
        let mut ink = Vec::new();
        for k in 1..n {
            let t = (f64::from(k) + self.rng.range(-0.14, 0.14)) / f64::from(n);
            ink.push(self.timber_line(&[near(t), far(t)], 0.32)?);
        }
        ink.push(self.timber_line(&edge(&near, 0.0), 0.5)?);
        let body = self.join(vec![deck, side.clone()])?;
        ink.push(outline(self.cx, &weighted(self.hand, 0.7), self.rng, &body)?);
        let (legs, back, front, ink) = (self.join(legs)?, self.join(back)?, self.join(front)?, self.join(ink)?);
        let strokes = |ink: MultiPolygon| Piece { body: MultiPolygon::empty(), layers: vec![(Role::Ink, PartKind::Ink, ink)] };
        let deck = Piece {
            body: body.clone(),
            layers: vec![(Role::Ground, PartKind::Fill, body), (Role::Shade, PartKind::Shade, side), (Role::Ink, PartKind::Ink, ink)],
        };
        Ok(vec![strokes(back), strokes(legs), deck, strokes(front)])
    }

    fn cave(&mut self, r: Room, second: bool) -> Result<Piece, Error> {
        let peak = [r.mid() + r.wide() * self.rng.range(-0.08, 0.04), r.base - r.h];
        let (left, right) =
            ([r.x0 + r.wide() * 0.2, r.base - r.h * self.rng.range(0.62, 0.78)], [r.x1 - r.wide() * 0.16, r.base - r.h * self.rng.range(0.5, 0.7)]);
        let mut points = Vec::new();
        for (a, b) in [([r.x0, r.base], left), (left, peak), (peak, right), (right, [r.x1, r.base])] {
            let edge = ridgeline(self.rng, at(a[0], a[1]), at(b[0], b[1]), r.h * 0.09, 0.6, 3).map_err(|e| self.cx.hand(e))?;
            points.extend(edge.iter().map(|q| [q.x as f64, (q.y as f64).min(r.base)]));
        }
        points.dedup();
        let rock = self.shape(&points)?;
        let mut mouths = Vec::new();
        let mouth = |by: &Self, x: f64, half: f64, tall: f64| {
            let mut ring = arc([x, r.base], [half, tall], 0.5, 1.0);
            ring.dedup();
            by.shape(&ring)
        };
        let x = r.mid() - r.wide() * self.rng.range(0.06, 0.14);
        let (half, tall) = (r.wide() * self.rng.range(0.13, 0.17), r.h * self.rng.range(0.5, 0.6));
        mouths.push(mouth(self, x, half, tall)?);
        if second {
            let beside = x + half + r.wide() * self.rng.range(0.13, 0.17);
            mouths.push(mouth(self, beside, half * 0.5, tall * 0.5)?);
        }
        for _ in 0..pick(self.rng, [3, 5]) {
            let (px, py) = (r.x0 + r.wide() * self.rng.range(0.2, 0.42), r.base - r.h * self.rng.range(0.2, 0.55));
            let tick = self.line(&[[px, py], [px + r.wide() * 0.06, py - r.h * 0.05]], 0.5)?;
            mouths.push(self.cut(&tick, &rock, BoolOp::Intersection)?);
        }
        let mut piece = self.body(rock, peak[0] + r.wide() * 0.14, mouths)?;
        let face = piece.layers[1].2.clone();
        let hatching = self.hatched(&face, &[peak, right, [r.x1, r.base - r.h * 0.08]], [r.wide() * 0.1, r.wide() * 0.2])?;
        piece.layers.push((Role::Ink, PartKind::Shade, hatching));
        Ok(piece)
    }

    fn stones(&mut self, r: Room, lintel: bool) -> Result<Vec<Piece>, Error> {
        let tall = r.h * 0.54;
        let ring = [r.wide() / 2.0 * 0.86, (r.h - tall) * 0.72];
        let centre = [r.mid(), r.base - (r.h - tall) * 0.76];
        // Far stones first; two near ones stand side by side for the lintel.
        let shift = self.rng.range(-0.02, 0.02);
        let mut turns: Vec<f64> = (0..7)
            .map(|k| 0.25 + (f64::from(k) + 0.5) / 7.0)
            // The far ones nearer the middle, so that none stands straight behind a near one.
            .map(|t| if canon_sin_cos(t).0 < -0.1 { 0.75 + (t - 0.75) * 0.72 + shift } else { t })
            .collect();
        turns.sort_by(|a, b| canon_sin_cos(*a).0.total_cmp(&canon_sin_cos(*b).0));
        let mut pieces = Vec::new();
        let mut near = Vec::new();
        for turn in turns {
            let (s, c) = canon_sin_cos(turn + self.rng.range(-0.015, 0.015));
            let foot = [centre[0] + ring[0] * c, centre[1] + ring[1] * s];
            let size = 0.8 + 0.2 * s;
            let h = tall * size * if lintel && s > 0.8 { 0.8 } else { self.rng.range(0.7, 1.0) };
            let half = r.wide() * 0.055 * size * self.rng.range(0.85, 1.15);
            let lean = if lintel && s > 0.8 { 0.0 } else { self.rng.range(-0.5, 0.5) * half };
            let stone = self.shape(&[
                [foot[0] - half, foot[1]],
                [foot[0] - half * 0.85 + lean, foot[1] - h * 0.94],
                [foot[0] + half * 0.3 + lean, foot[1] - h],
                [foot[0] + half * 0.85 + lean, foot[1] - h * 0.9],
                [foot[0] + half, foot[1]],
            ])?;
            pieces.push(self.body(stone, foot[0] + half * 0.15 + lean / 2.0, Vec::new())?);
            if s > 0.8 {
                near.push([foot[0], foot[1] - h * 0.9]);
            }
        }
        if let (true, [a, b]) = (lintel, near.as_slice()) {
            let (a, b) = if a[0] < b[0] { (a, b) } else { (b, a) };
            let (out, thick) = (r.wide() * 0.08, tall * 0.2);
            let beam = self.shape(&[[a[0] - out, a[1]], [a[0] - out, a[1] - thick], [b[0] + out, b[1] - thick], [b[0] + out, b[1]]])?;
            pieces.push(self.body(beam, b[0], Vec::new())?);
        }
        Ok(pieces)
    }

    fn plain(&mut self, r: Room) -> Result<Piece, Error> {
        let n = pick(self.rng, [3, 5]);
        let mut strokes = Vec::new();
        for k in 0..n {
            let y = r.base - r.h * (f64::from(k) + self.rng.range(0.1, 0.6)) / f64::from(n);
            let long = r.wide() * self.rng.range(0.34, 0.6);
            let x = r.x0 + (r.wide() - long) * self.rng.unit();
            let bend = r.h * self.rng.range(-0.04, 0.04);
            strokes.push(self.line(&[[x, y], [x + long / 2.0, y + bend], [x + long, y]], 0.8)?);
            if self.rng.unit() < 0.4 && x + long * 1.2 < r.x1 {
                strokes.push(self.line(&[[x + long * 1.12, y], [x + long * 1.2, y]], 0.8)?);
            }
        }
        let strokes = self.join(strokes)?;
        Ok(Piece { body: MultiPolygon::empty(), layers: vec![(Role::Shade, PartKind::Shade, strokes)] })
    }

    fn marsh(&mut self, r: Room) -> Result<Piece, Error> {
        let n = pick(self.rng, [5, 7]);
        let mut ink = Vec::new();
        for k in 0..n {
            let y = r.base - r.h * 0.6 * (f64::from(k) + self.rng.range(0.0, 0.5)) / f64::from(n);
            let long = r.wide() * self.rng.range(0.18, 0.34);
            // From side to side in turn, so that they lie all over the ground.
            let side = f64::from(k % 3) / 2.0;
            let x = r.x0 + (r.wide() - long) * (side + self.rng.range(-0.15, 0.15)).clamp(0.0, 1.0);
            ink.push(self.line(&[[x, y], [x + long, y]], 0.45)?);
        }
        let tufts = pick(self.rng, [2, 3]);
        for k in 0..tufts {
            let t = (f64::from(k) + self.rng.range(0.35, 0.65)) / f64::from(tufts);
            let foot = [r.x0 + r.wide() * t, r.base - r.h * self.rng.range(0.08, 0.5)];
            let blades = pick(self.rng, [4, 5]);
            for b in 0..blades {
                let lean = (f64::from(b) / f64::from(blades - 1) - 0.5) * r.wide() * self.rng.range(0.13, 0.17);
                let tall = r.h * self.rng.range(0.34, 0.48);
                let blade = [[foot[0] + lean * 0.4, foot[1]], [foot[0] + lean * 0.55, foot[1] - tall * 0.6], [foot[0] + lean, foot[1] - tall]];
                ink.push(self.line(&blade, 0.36)?);
            }
        }
        let ink = self.join(ink)?;
        Ok(Piece { body: MultiPolygon::empty(), layers: vec![(Role::Ink, PartKind::Ink, ink)] })
    }

    fn arrow(&mut self, r: Room) -> Result<Piece, Error> {
        let y = r.base - r.h / 2.0;
        let bend = r.h * self.rng.range(-0.08, 0.08);
        let back = r.wide() * self.rng.range(0.26, 0.34);
        let mut ink = vec![self.line(&[[r.x0, y], [r.mid(), y + bend], [r.x1, y]], 1.3)?];
        for side in [-0.5, 0.5] {
            let barb = [r.x1 - back, y + r.h * side * self.rng.range(0.8, 1.0)];
            ink.push(self.line(&[[r.x1, y], barb], 1.3)?);
        }
        let ink = self.join(ink)?;
        Ok(Piece { body: MultiPolygon::empty(), layers: vec![(Role::Ink, PartKind::Ink, ink)] })
    }
}
