//! `pencil.wayside`: what stands along the ways of a Pencil map and on the ground between, by `kind`, as Parchment's
//! ([`super::super::ink::wayside`]); a cave is [`super::landmark`]'s:
//!
//! - `windmill`: a round tower narrower at its top, a door pressed in, under a cap; four latticed sails about a hub, turned
//!   a seeded way; its right side smudged and hatched;
//! - `bridge`: a humped stone bridge on one to three round arches, the vault's far side smudged, a parapet line;
//! - `timber`: a wooden bridge, its bowed deck of planks seen a little from above, on two or three trestles, a rail on
//!   posts along either side;
//! - `stones`: seven standing stones round a ring, the far ones smaller and behind, their right sides smudged; one time in
//!   two the near pair carries a lintel;
//! - `plain`: three to five long level strokes, now and then one that ends in a dot;
//! - `marsh`: short level strokes of water with tufts of reed between them;
//! - `arrow`: a shaft and two barbs, pointing right; the map turns it.
//!
//! Bodies are filled with the land's `ground`, or with `paper` as `walls` says.
//!
//! The footprint is a band across the base from the drawing's ends; the anchor is the middle.

use fantasymapcraft_base::Seed;
use fantasymapcraft_base::canon::canon_sin_cos;
use fantasymapcraft_geom::{BoolOp, MultiPolygon};
use fantasymapcraft_pack::{PartKind, Role, Symbol};
use serde::{Deserialize, Serialize};

use super::super::ink::{Checked, Ctx, Finish, Placed, Walls, finish, grid, outline, pick, within};
use super::place::{circle, doorway, fitted, nothing};
use super::{ACCENT, Key, ORDER, Piece, Touch, checked, closed, compose, hand_err, params, smudge, stroke};
use crate::Error;
use crate::hand::hatch::hatch;
use crate::hand::pen::pen_line;
use crate::hand::{Hand, V, combine, pt, union_all};
use crate::rng::Stream;

/// The generator's id.
pub const ID: &str = "pencil.wayside";
/// The generator's version.
pub const VERSION: u32 = 1;

const BODY: Key = (Role::Ground, PartKind::Fill, 0);
const TEXTURE: Key = (Role::Ink, PartKind::Shade, 0);
const LINE: Key = (Role::Ink, PartKind::Ink, 0);

/// What is drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Windmill,
    Bridge,
    Stones,
    Plain,
    Marsh,
    Arrow,
    Timber,
}

/// `pencil.wayside`'s parameters (shares of the box unless said).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Params {
    pub slot: String,
    pub placed: Placed,
    pub hand: Hand,
    pub touch: Touch,
    pub kind: Kind,
    /// How wide it is, as a share of the box's width, from and to.
    pub width: [f64; 2],
    /// How tall it is above the base, as a share of the box's height above the base, from and to.
    pub height: [f64; 2],
    /// What fills its walls.
    #[serde(default, skip_serializing_if = "Walls::is_ground")]
    pub walls: Walls,
}

impl Checked for Params {
    fn check(&self) -> Result<(), String> {
        self.placed.check(&self.slot)?;
        let (w, base) = (self.placed.size[0] as f64, self.placed.base_y as f64);
        let margin = self.hand.weight;
        let checks = [
            (within(self.width, 0.2, 0.95) && self.width[1] * w + 2.0 * margin <= w, "width"),
            (within(self.height, 0.05, 1.0) && self.height[1] * base + margin <= base, "height"),
        ];
        match checks.into_iter().find(|(ok, _)| !ok) {
            Some((_, what)) => Err(what.to_owned()),
            None => checked(&self.hand, &self.touch),
        }
    }
}

pub(super) fn draw(table: &toml::Table, seed: Seed) -> Result<Symbol, Error> {
    wayside(&params::<Params>(ID, table)?, seed)
}

/// The room a drawing has: its middle, its half width, its base and its height above the base.
#[derive(Clone, Copy)]
struct Room {
    mid: f64,
    half: f64,
    base: f64,
    h: f64,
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
    touch: &'a Touch,
    rng: &'a mut Stream,
}

impl Drawing<'_> {
    fn join(&self, parts: Vec<MultiPolygon>) -> Result<MultiPolygon, Error> {
        union_all(parts).map_err(hand_err(self.cx))
    }

    fn cut(&self, a: &MultiPolygon, b: &MultiPolygon, op: BoolOp) -> Result<MultiPolygon, Error> {
        combine(a, b, op).map_err(hand_err(self.cx))
    }

    /// The pencil along `path`, `times` as heavy as the hand's.
    fn line(&mut self, path: &[V], times: f64) -> Result<MultiPolygon, Error> {
        let e = hand_err(self.cx);
        let points = path.iter().map(|&q| pt(q)).collect::<Result<Vec<_>, _>>().map_err(&e)?;
        pen_line(&Hand { weight: self.hand.weight * times, ..self.hand.clone() }, self.rng, &points).map_err(&e)
    }

    /// A solid: its body, its side right of `x` smudged (`across` wide, `tall`), its edge drawn, `ink` over it.
    fn solid(&mut self, body: MultiPolygon, x: f64, size: V, mut ink: Vec<MultiPolygon>) -> Result<(Piece, MultiPolygon), Error> {
        let far = [x + 4.0 * size[0] + 4.0 * size[1], -4.0 * size[1]];
        let low = body.bounds().map_or(0.0, |b| b.max().y as f64) + size[1];
        let right = closed(self.cx, &[[x, far[1]], [far[0], far[1]], [far[0], low], [x, low]])?;
        let face = self.cut(&body, &right, BoolOp::Intersection)?;
        let bands = smudge(self.hand, self.rng, &fitted(self.touch, size[0], size[1]), &face).map_err(hand_err(self.cx))?;
        ink.push(outline(self.cx, self.hand, self.rng, &body)?);
        let ink = self.join(ink)?;
        Ok((Piece { body: body.clone(), layers: vec![(BODY, body), (LINE, ink)] }.smudged(bands), face))
    }

    fn windmill(&mut self, r: Room) -> Result<Vec<Piece>, Error> {
        let e = hand_err(self.cx);
        let sail = r.half;
        let hub = [r.mid, r.base - r.h + sail * 0.94];
        let foot = r.half * self.rng.range(0.48, 0.58);
        let neck = foot * self.rng.range(0.6, 0.7);
        let top = hub[1] + foot * 0.05;
        let walls = closed(self.cx, &[[r.mid - foot, r.base], [r.mid - neck, top], [r.mid + neck, top], [r.mid + foot, r.base]])?;
        let x = r.mid + foot * self.rng.range(0.1, 0.25);
        let (mut tower, face) = self.solid(walls, x, [foot, r.base - top], Vec::new())?;
        let guide = [pt([r.mid + neck, top]).map_err(&e)?, pt([r.mid + foot, r.base - foot * 0.2]).map_err(&e)?];
        let strokes = hatch(self.hand, self.rng, &guide, [-1.0, 0.35], [foot * 0.35, foot * 0.65]).map_err(&e)?;
        tower.layers.push((TEXTURE, self.cut(&strokes.region, &face, BoolOp::Intersection)?));
        tower.layers.push((ACCENT, doorway(self.cx, [r.mid - foot * 0.25, r.base], foot * self.rng.range(0.4, 0.48))?));
        let mut dome = arc([r.mid, top], [neck * 1.18, neck * 1.05], 0.5, 1.0);
        dome.dedup();
        let cap = closed(self.cx, &dome)?;
        let (cap, _) = self.solid(cap, r.mid + neck * 0.1, [neck, neck], Vec::new())?;
        let turn = self.rng.range(0.04, 0.2);
        let (mut frames, mut lines) = (Vec::new(), Vec::new());
        for k in 0..4 {
            let (s, c) = canon_sin_cos(turn + f64::from(k) / 4.0);
            let to = |a: f64, b: f64| [hub[0] + c * a - s * b, hub[1] + s * a + c * b];
            let (near, far, wide) = (sail * 0.24, sail * 0.93, sail * 0.23);
            frames.push(closed(self.cx, &[to(near, 0.0), to(far, 0.0), to(far, wide), to(near, wide)])?);
            lines.push(self.line(&[hub, to(sail * 0.97, 0.0)], 1.0)?);
            lines.push(self.line(&[to(far, 0.0), to(far, wide), to(near, wide), to(near, 0.0)], 0.6)?);
            for bar in [0.42, 0.6, 0.77] {
                lines.push(self.line(&[to(sail * bar, 0.0), to(sail * bar, wide)], 0.45)?);
            }
        }
        let knob = closed(self.cx, &(0..12).map(|i| circle(hub, sail * 0.06, f64::from(i) / 12.0)).collect::<Vec<_>>())?;
        let (cloth, lines) = (self.join(frames)?, self.join(lines)?);
        let sails = Piece { body: cloth.clone(), layers: vec![(BODY, cloth), (LINE, lines), (ACCENT, knob)] };
        Ok(vec![tower, cap, sails])
    }

    fn bridge(&mut self, r: Room) -> Result<Vec<Piece>, Error> {
        let arches = pick(self.rng, [1, 3]);
        let (x0, wide) = (r.mid - r.half, 2.0 * r.half);
        let hump = r.h * self.rng.range(0.3, 0.45);
        let road = |t: f64| r.base - r.h + hump * (2.0 * t - 1.0) * (2.0 * t - 1.0);
        let top: Vec<V> = (0..=12).map(|k| f64::from(k) / 12.0).map(|t| [x0 + wide * t, road(t)]).collect();
        let mut points = vec![[x0, r.base]];
        points.extend(top.iter().copied());
        points.push([x0 + wide, r.base]);
        let mut stone = closed(self.cx, &points)?;
        let span = wide * 0.86 / f64::from(arches);
        let mut vaults = Vec::new();
        for k in 0..arches {
            let x = x0 + wide * 0.07 + span * (f64::from(k) + 0.5);
            let half = span * self.rng.range(0.36, 0.41);
            let rise = (r.base - road((x - x0) / wide) - r.h * 0.3).max(r.h * 0.2);
            let hole = |dx: f64| {
                let mut ring = arc([x + dx, r.base + 1.0], [half, rise], 0.5, 1.0);
                ring.dedup();
                closed(self.cx, &ring)
            };
            let (open, seen) = (hole(0.0)?, hole(-half * 0.3)?);
            vaults.push(self.cut(&open, &seen, BoolOp::Difference)?);
            stone = self.cut(&stone, &open, BoolOp::Difference)?;
        }
        let vaults = self.join(vaults)?;
        let bands = smudge(self.hand, self.rng, &fitted(self.touch, span * 0.12, r.h), &vaults).map_err(hand_err(self.cx))?;
        let parapet: Vec<V> = top.iter().map(|q| [q[0], q[1] + r.h * 0.14]).collect();
        let lines = vec![outline(self.cx, self.hand, self.rng, &stone)?, self.line(&parapet, 0.6)?];
        let mut courses = Vec::new();
        for _ in 0..pick(self.rng, [4, 7]) {
            let t = self.rng.range(0.06, 0.92);
            let (x, y) = (x0 + wide * t, road(t) + r.h * self.rng.range(0.2, 0.27));
            courses.push(self.line(&[[x, y], [x + wide * 0.045, y]], 0.5)?);
        }
        let (lines, courses) = (self.join(lines)?, self.join(courses)?);
        let body = self.join(vec![stone, vaults])?;
        Ok(vec![Piece { body: body.clone(), layers: vec![(BODY, body), (TEXTURE, courses), (LINE, lines)] }.smudged(bands)])
    }

    fn timber(&mut self, r: Room) -> Result<Vec<Piece>, Error> {
        let (x0, wide) = (r.mid - r.half, 2.0 * r.half);
        let rail = r.h * self.rng.range(0.24, 0.3);
        let depth = r.h * self.rng.range(0.2, 0.26);
        // The deck runs from side to side, its far edge further up and a little to the right.
        let (skew, run) = (wide * 0.07, wide * 0.93);
        let bow = r.h * self.rng.range(0.1, 0.17);
        let near = |t: f64| [x0 + run * t, r.base - r.h + rail + depth + bow * (2.0 * t - 1.0) * (2.0 * t - 1.0)];
        let far = |t: f64| [near(t)[0] + skew, near(t)[1] - depth];
        let edge = |at: &dyn Fn(f64) -> V, up: f64| (0..=10).map(|k| at(f64::from(k) / 10.0)).map(|q| [q[0], q[1] - up]).collect::<Vec<V>>();
        let posts = pick(self.rng, [5, 6]);
        let fence = |by: &mut Self, at: &dyn Fn(f64) -> V, times: f64, bars: &[f64]| {
            let mut lines = Vec::new();
            for up in bars {
                lines.push(by.line(&edge(at, rail * up), 0.8 * times)?);
            }
            for k in 0..posts {
                let q = at((f64::from(k) + 0.1) / (f64::from(posts) - 0.8));
                lines.push(by.line(&[q, [q[0], q[1] - rail * 1.12]], times)?);
            }
            by.join(lines)
        };
        let back = fence(self, &far, 0.5, &[1.0, 0.5])?;

        let trestles = pick(self.rng, [2, 3]);
        let mut legs = Vec::new();
        for k in 0..trestles {
            let q = near((f64::from(k) + 1.0) / (f64::from(trestles) + 1.0));
            let splay = wide * 0.022;
            let foot = |x: f64| [q[0] + x, r.base];
            legs.push(self.line(&[[q[0] - splay * 0.4, q[1]], foot(-splay)], 0.7)?);
            legs.push(self.line(&[[q[0] + splay * 1.6, q[1]], foot(splay * 2.2)], 0.7)?);
            let brace = q[1] + 0.45 * (r.base - q[1]);
            legs.push(self.line(&[[q[0] - splay * 0.7, brace], [q[0] + splay * 1.9, brace]], 0.5)?);
        }

        let mut ring = edge(&near, 0.0);
        ring.extend(edge(&far, 0.0).into_iter().rev());
        let deck = closed(self.cx, &ring)?;
        let mut planks = Vec::new();
        let n = pick(self.rng, [11, 14]);
        for k in 1..n {
            let t = (f64::from(k) + self.rng.range(-0.12, 0.12)) / f64::from(n);
            planks.push(self.line(&[near(t), far(t)], 0.32)?);
        }
        // The deck's near side, a beam's thickness, is in shade.
        let beam = r.h * 0.07;
        let mut side = edge(&near, 0.0);
        side.extend(edge(&near, -beam).into_iter().rev());
        let side = closed(self.cx, &side)?;
        let under = self.line(&edge(&near, -beam), 0.6)?;
        let deck_lines = vec![outline(self.cx, self.hand, self.rng, &deck)?, under];
        let (legs, planks, deck_lines) = (self.join(legs)?, self.join(planks)?, self.join(deck_lines)?);
        let front = fence(self, &near, 0.65, &[1.0])?;
        let body = self.join(vec![deck, side.clone()])?;
        Ok(vec![
            Piece { body: nothing(), layers: vec![(LINE, back)] },
            Piece { body: nothing(), layers: vec![(LINE, legs)] },
            Piece { body: body.clone(), layers: vec![(BODY, body), (TEXTURE, planks), (LINE, deck_lines)] }.smudged(vec![side]),
            Piece { body: nothing(), layers: vec![(LINE, front)] },
        ])
    }

    fn stones(&mut self, r: Room) -> Result<Vec<Piece>, Error> {
        let lintel = self.rng.unit() < 0.5;
        let tall = r.h * 0.54;
        let ring = [r.half * 0.86, (r.h - tall) * 0.72];
        let centre = [r.mid, r.base - (r.h - tall) * 0.76];
        let shift = self.rng.range(-0.02, 0.02);
        let mut turns: Vec<f64> = (0..7)
            .map(|k| 0.25 + (f64::from(k) + 0.5) / 7.0)
            // The far ones nearer the middle, so that none stands straight behind a near one.
            .map(|t| if canon_sin_cos(t).0 < -0.1 { 0.75 + (t - 0.75) * 0.72 + shift } else { t })
            .collect();
        turns.sort_by(|a, b| canon_sin_cos(*a).0.total_cmp(&canon_sin_cos(*b).0));
        let (mut pieces, mut near) = (Vec::new(), Vec::new());
        for turn in turns {
            let (s, c) = canon_sin_cos(turn + self.rng.range(-0.015, 0.015));
            let foot = [centre[0] + ring[0] * c, centre[1] + ring[1] * s];
            let (size, front) = (0.8 + 0.2 * s, s > 0.8);
            let h = tall * size * if lintel && front { 0.8 } else { self.rng.range(0.7, 1.0) };
            let half = r.half * 0.12 * size * self.rng.range(0.85, 1.15);
            let lean = if lintel && front { 0.0 } else { self.rng.range(-0.5, 0.5) * half };
            let stone = closed(
                self.cx,
                &[
                    [foot[0] - half, foot[1]],
                    [foot[0] - half * 0.85 + lean, foot[1] - h * 0.94],
                    [foot[0] + half * 0.3 + lean, foot[1] - h],
                    [foot[0] + half * 0.85 + lean, foot[1] - h * 0.9],
                    [foot[0] + half, foot[1]],
                ],
            )?;
            let grass = self.line(&[[foot[0] + half * 0.9, foot[1]], [foot[0] + half * 2.0, foot[1]]], 0.5)?;
            pieces.push(self.solid(stone, foot[0] + lean / 2.0, [half, h], vec![grass])?.0);
            if front {
                near.push([foot[0], foot[1] - h * 0.9]);
            }
        }
        if let (true, [a, b]) = (lintel, near.as_slice()) {
            let (a, b) = if a[0] < b[0] { (a, b) } else { (b, a) };
            let (out, thick) = (r.half * 0.16, tall * 0.2);
            let beam = closed(self.cx, &[[a[0] - out, a[1]], [a[0] - out, a[1] - thick], [b[0] + out, b[1] - thick], [b[0] + out, b[1]]])?;
            pieces.push(self.solid(beam, b[0] - out, [out, thick], Vec::new())?.0);
        }
        Ok(pieces)
    }

    fn plain(&mut self, r: Room) -> Result<Vec<Piece>, Error> {
        let n = pick(self.rng, [3, 5]);
        let (x0, wide) = (r.mid - r.half, 2.0 * r.half);
        let mut strokes = Vec::new();
        for k in 0..n {
            let y = r.base - r.h * (f64::from(k) + self.rng.range(0.1, 0.6)) / f64::from(n);
            let long = wide * self.rng.range(0.34, 0.6);
            let x = x0 + (wide - long) * self.rng.unit();
            let bend = r.h * self.rng.range(-0.04, 0.04);
            strokes.push(self.line(&[[x, y], [x + long / 2.0, y + bend], [x + long, y]], 0.45)?);
            if self.rng.unit() < 0.4 && x + long * 1.2 < x0 + wide {
                strokes.push(self.line(&[[x + long * 1.12, y], [x + long * 1.2, y]], 0.45)?);
            }
        }
        Ok(vec![Piece { body: nothing(), layers: vec![(TEXTURE, self.join(strokes)?)] }])
    }

    fn marsh(&mut self, r: Room) -> Result<Vec<Piece>, Error> {
        let n = pick(self.rng, [5, 7]);
        let (x0, wide) = (r.mid - r.half, 2.0 * r.half);
        let (mut water, mut reeds) = (Vec::new(), Vec::new());
        for k in 0..n {
            let y = r.base - r.h * 0.6 * (f64::from(k) + self.rng.range(0.0, 0.5)) / f64::from(n);
            let long = wide * self.rng.range(0.18, 0.34);
            // From side to side in turn, so that they lie all over the ground.
            let x = x0 + (wide - long) * (f64::from(k % 3) / 2.0 + self.rng.range(-0.15, 0.15)).clamp(0.0, 1.0);
            water.push(self.line(&[[x, y], [x + long, y]], 0.7)?);
        }
        let tufts = pick(self.rng, [2, 3]);
        for k in 0..tufts {
            let t = (f64::from(k) + self.rng.range(0.35, 0.65)) / f64::from(tufts);
            let foot = [x0 + wide * t, r.base - r.h * self.rng.range(0.08, 0.5)];
            let blades = pick(self.rng, [4, 5]);
            for b in 0..blades {
                let lean = (f64::from(b) / f64::from(blades - 1) - 0.5) * wide * self.rng.range(0.13, 0.17);
                let tall = r.h * self.rng.range(0.34, 0.48);
                let blade = [[foot[0] + lean * 0.4, foot[1]], [foot[0] + lean * 0.55, foot[1] - tall * 0.6], [foot[0] + lean, foot[1] - tall]];
                reeds.push(self.line(&blade, 0.6)?);
            }
        }
        Ok(vec![Piece { body: nothing(), layers: vec![(TEXTURE, self.join(water)?), (LINE, self.join(reeds)?)] }])
    }

    fn arrow(&mut self, r: Room) -> Result<Vec<Piece>, Error> {
        let e = hand_err(self.cx);
        let y = r.base - r.h / 2.0;
        let bend = r.h * self.rng.range(-0.08, 0.08);
        let (x0, x1) = (r.mid - r.half, r.mid + r.half);
        let back = r.half * self.rng.range(0.5, 0.66);
        let mut ink = vec![self.line(&[[x0, y], [r.mid, y + bend], [x1, y]], 1.6)?];
        for side in [-0.5, 0.5] {
            let barb = [x1 - back, y + r.h * side * self.rng.range(0.8, 1.0)];
            ink.push(stroke(self.hand, self.rng, [x1, y], barb, 1.6).map_err(&e)?);
        }
        Ok(vec![Piece { body: nothing(), layers: vec![(LINE, self.join(ink)?)] }])
    }
}

/// The drawing of `seed` under `p`.
pub fn wayside(p: &Params, seed: Seed) -> Result<Symbol, Error> {
    super::valid(ID, p)?;
    let cx = Ctx { id: ID, seed };
    let mut rng = Stream::new(ID, seed);
    let (w, base) = (p.placed.size[0] as f64, p.placed.base_y as f64);
    let room = Room { mid: w / 2.0, half: rng.range(p.width[0], p.width[1]) * w / 2.0, base, h: rng.range(p.height[0], p.height[1]) * base };
    let mut by = Drawing { cx, hand: &p.hand, touch: &p.touch, rng: &mut rng };
    let pieces = match p.kind {
        Kind::Windmill => by.windmill(room)?,
        Kind::Bridge => by.bridge(room)?,
        Kind::Stones => by.stones(room)?,
        Kind::Plain => by.plain(room)?,
        Kind::Marsh => by.marsh(room)?,
        Kind::Arrow => by.arrow(room)?,
        Kind::Timber => by.timber(room)?,
    };
    let parts = p.walls.fill(compose(cx, pieces, &ORDER)?);
    let feet = [grid(room.mid - room.half), grid(room.mid + room.half)];
    finish(cx, Finish { slot: &p.slot, placed: &p.placed, view: p.hand.view, feet, anchor_x: grid(room.mid) }, parts)
}
