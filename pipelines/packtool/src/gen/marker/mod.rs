//! The marker hand's generator (D273, D279): the Marker theme's symbols, after the owner's own hand-drawn map (black
//! and white), whose style the owner gave for use. One thick pen with round ends, even in width and a little unsteady;
//! solid black, one flat grey, and the paper; no hatching, no tapering.
//!
//! `marker.draw` draws one thing by its `kind`:
//!
//! - land: `mountain` (a tent of two legs, its left side grey), `range_left`, `range_middle` and `range_right` (three of
//!   them, rising, running on or falling), `hill` (an open arc over a patch of grey), `plain` (one long level stroke of grey that ends in a dot), `marsh` (short
//!   black dashes and dots);
//! - trees: `broadleaf` (a lumpy ring, now and then on a stem), `conifer` (a small triangle, now and then on a stem, now
//!   and then only its two sides);
//! - places: `dot` (a crossroads or hamlet), `village` (a dot in a ring), `town` and `city` (houses, a city's in a wall);
//! - landmarks: `castle` (a drum with two flags on its mound), `tower`, `ruin`, `temple`, `port` (an anchor), `cave` (a black
//!   mouth), `stones` (a ring of dots), `windmill`, `bridge`;
//! - ornaments: `compass` (a star of four split points in a broken ring), `arrow` (pointing right).
//!
//! | Part | Role, kind |
//! |---|---|
//! | the body that hides what is behind | `ground` or, a tree's, `forest`, fill: the paper's colour |
//! | the grey side or patch | `shade`, shade |
//! | the pen | `ink`, ink |
//!
//! **The light** comes from the upper right, as on that map: the grey is on the left. **Arithmetic** as the hand kit's (`+ − ×
//! ÷ √`, `base::canon`, `geom`'s integer booleans), so every target draws the same bytes.

use fantasymapcraft_base::canon::canon_sin_cos;
use fantasymapcraft_base::{Limits, Mu, QUANTA_PER_MU, Seed};
use fantasymapcraft_geom::{BoolOp, GridPoint, MultiPolygon, disc};
use fantasymapcraft_pack::{PartKind, Role, Symbol};
use serde::{Deserialize, Serialize};

use super::ink::{Checked, Ctx, Finish, Placed, finish, grid, pick, read, share, within};
use super::{Draw, Generator};
use crate::Error;
use crate::hand::pen::pen_line;
use crate::hand::{Hand, V, combine, pt, region, union_all, v};
use crate::rng::Stream;

/// The generator's id.
pub const ID: &str = "marker.draw";
/// The generator's version.
pub const VERSION: u32 = 1;

/// Every generator a theme file may name.
pub const GENERATORS: [Generator; 1] = [Generator { id: ID, version: VERSION, draw: Draw::Params(draw) }];

/// Checks `params` as the generator's parameters without drawing.
pub(crate) fn check(generator: &Generator, params: &toml::Table) -> Result<(), Error> {
    read::<Params>(generator.id, params).map(drop)
}

/// What is drawn (the [module](self) docs).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Mountain,
    RangeLeft,
    RangeMiddle,
    RangeRight,
    Hill,
    Plain,
    Marsh,
    Broadleaf,
    Conifer,
    Dot,
    Village,
    Town,
    City,
    Castle,
    Tower,
    Ruin,
    Temple,
    Port,
    Cave,
    Stones,
    Windmill,
    Bridge,
    Compass,
    Arrow,
}

/// `marker.draw`'s parameters (shares of the box unless said).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Params {
    pub slot: String,
    pub placed: Placed,
    pub hand: Hand,
    pub kind: Kind,
    /// How wide it is, as a share of the box's width, from and to.
    pub width: [f64; 2],
    /// How tall it is above the base, as a share of the box's height above the base, from and to.
    pub height: [f64; 2],
    /// A tree's chance of a stem.
    #[serde(default)]
    pub stem: f64,
    /// A city's: the ground inside its wall is filled, so no road or river shows there, and how deep the ring of the wall is, as a share of
    /// its usual depth, for each seed in turn: with their ground filled, two rings alike would be one drawing. With none the ground is left
    /// open, and it is left out of the records, which are then as they were.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub court: Vec<f64>,
}

impl Checked for Params {
    fn check(&self) -> Result<(), String> {
        self.placed.check(&self.slot)?;
        let (w, base) = (self.placed.size[0] as f64, self.placed.base_y as f64);
        // The pen's half width and its stray, on both sides.
        let margin = self.hand.weight * (1.0 + self.hand.variation) / 2.0 + self.hand.wobble;
        let checks = [
            (self.hand.check().is_ok() && self.hand.taper == 0.0, "hand"),
            (self.hand.light[0] > 0.0 && self.hand.light[1] < 0.0, "hand.light (marker symbols are shaded for light from the upper right only)"),
            (within(self.width, 0.2, 1.0) && self.width[1] * w + 2.0 * margin <= w, "width"),
            (within(self.height, 0.02, 1.0) && self.height[1] * base + 2.0 * margin <= base, "height"),
            (share(self.stem, 0.0, 1.0), "stem"),
            (self.court.len() <= 64 && self.court.iter().all(|&c| share(c, 0.7, 1.0)), "court"),
            (self.court.is_empty() || self.kind == Kind::City, "court (only a city has a wall)"),
        ];
        match checks.into_iter().find(|(ok, _)| !ok) {
            Some((_, what)) => Err(what.to_owned()),
            None => Ok(()),
        }
    }
}

fn draw(table: &toml::Table, seed: Seed) -> Result<Symbol, Error> {
    marker(&read::<Params>(ID, table)?, seed)
}

/// The room a drawing has: its middle, its half width, its base and its height above the base.
#[derive(Clone, Copy)]
struct Room {
    mid: f64,
    half: f64,
    base: f64,
    h: f64,
}

impl Room {
    /// The point `x` half widths right of the middle and `y` heights above the base.
    fn at(self, x: f64, y: f64) -> V {
        [self.mid + self.half * x, self.base - self.h * y]
    }

    /// The part of the room about `x`, `half` half widths and `h` heights large, its foot `y` heights above the base.
    fn part(self, x: f64, half: f64, y: f64, h: f64) -> Room {
        Room { mid: self.mid + self.half * x, half: self.half * half, base: self.base - self.h * y, h: self.h * h }
    }
}

/// One thing drawn, in front of those before it: the region that hides them, its grey and its ink.
struct Piece {
    body: MultiPolygon,
    grey: MultiPolygon,
    ink: MultiPolygon,
}

/// The points of an ellipse's arc about `c`, from turn `from` to turn `to` (clockwise on the page from the right).
fn arc(c: V, r: V, from: f64, to: f64) -> Vec<V> {
    (0..=24)
        .map(|k| {
            let (s, co) = canon_sin_cos(from + (to - from) * f64::from(k) / 24.0);
            [c[0] + r[0] * co, c[1] + r[1] * s]
        })
        .collect()
}

/// The points of the curve that leaves `a` towards `m` and comes to `b` from it.
fn bend(a: V, m: V, b: V) -> Vec<V> {
    (0..=12)
        .map(|k| f64::from(k) / 12.0)
        .map(|t| {
            let at = |i: usize| a[i] * (1.0 - t) * (1.0 - t) + 2.0 * m[i] * t * (1.0 - t) + b[i] * t * t;
            [at(0), at(1)]
        })
        .collect()
}

struct Drawing<'a> {
    cx: Ctx,
    hand: &'a Hand,
    rng: &'a mut Stream,
}

type Drawn = Result<Vec<Piece>, Error>;

impl Drawing<'_> {
    fn join(&self, parts: Vec<MultiPolygon>) -> Result<MultiPolygon, Error> {
        union_all(parts).map_err(|e| self.cx.hand(e))
    }

    fn cut(&self, a: &MultiPolygon, b: &MultiPolygon, op: BoolOp) -> Result<MultiPolygon, Error> {
        combine(a, b, op).map_err(|e| self.cx.hand(e))
    }

    /// The region the closed line through `points` goes round.
    fn closed(&self, points: &[V]) -> Result<MultiPolygon, Error> {
        let mut ring = points.iter().map(|&p| pt(p)).collect::<Result<Vec<_>, _>>().map_err(|e| self.cx.hand(e))?;
        ring.dedup();
        if ring.len() > 1 && ring.first() == ring.last() {
            ring.pop();
        }
        region(&[ring]).map_err(|e| self.cx.hand(e))
    }

    /// A spot of ink about `c`, `r` quanta from its middle to its edge.
    fn spot(&self, c: V, r: f64) -> Result<MultiPolygon, Error> {
        let at = pt(c).map_err(|e| self.cx.hand(e))?;
        let ring = disc(at, Mu(r / QUANTA_PER_MU as f64), self.hand.tolerance(), 256, &Limits::default()).map_err(|e| self.cx.geom(e))?;
        region(&[ring]).map_err(|e| self.cx.hand(e))
    }

    /// The marker along `path`, `times` as heavy as the hand's, its ends round.
    fn line_of(&mut self, path: &[V], times: f64) -> Result<MultiPolygon, Error> {
        let points = path.iter().map(|&q| pt(q)).collect::<Result<Vec<_>, _>>().map_err(|e| self.cx.hand(e))?;
        let hand = Hand { weight: self.hand.weight * times, ..self.hand.clone() };
        let mut parts = vec![pen_line(&hand, self.rng, &points).map_err(|e| self.cx.hand(e))?];
        // Round where the pen is put down, lifted, and turned at a corner.
        for p in ends_and_corners(&points) {
            parts.push(self.spot(v(p), hand.weight / 2.0)?);
        }
        self.join(parts)
    }

    fn line(&mut self, path: &[V]) -> Result<MultiPolygon, Error> {
        self.line_of(path, 1.0)
    }

    /// The marker round the closed line through `points`.
    fn round(&mut self, points: &[V], times: f64) -> Result<MultiPolygon, Error> {
        let mut path = points.to_vec();
        path.extend(points.first().copied());
        self.line_of(&path, times)
    }

    /// A closed shape: hides what is behind it, its edge drawn, `more` ink on it.
    fn shape(&mut self, points: &[V], times: f64, more: Vec<MultiPolygon>) -> Result<Piece, Error> {
        let mut ink = vec![self.round(points, times)?];
        ink.extend(more);
        Ok(Piece { body: self.closed(points)?, grey: MultiPolygon::empty(), ink: self.join(ink)? })
    }

    fn strokes(&self, ink: Vec<MultiPolygon>) -> Drawn {
        Ok(vec![Piece { body: MultiPolygon::empty(), grey: MultiPolygon::empty(), ink: self.join(ink)? }])
    }

    /// A tent of a mountain: a steep left leg, a sharp top off the middle, a right leg that runs out a little; the side
    /// left of the top grey, down to a foot of its own.
    fn mountain(&mut self, r: Room) -> Result<Piece, Error> {
        let top = self.rng.range(-0.02, 0.3);
        let peak = r.at(top, 1.0);
        let left = r.at(-1.0, self.rng.range(0.0, 0.14));
        let right = r.at(1.0, self.rng.range(0.0, 0.2));
        let sag = self.rng.range(-0.04, 0.06);
        let a = bend(left, r.at((top - 1.0) / 2.0 + sag, 0.52), peak);
        let b = bend(peak, r.at((top + 1.0) / 2.0 - self.rng.range(0.04, 0.2), 0.46), right);
        let mut around = a.clone();
        around.extend(b.iter().skip(1));
        let body = self.closed(&around)?;
        // The grey: under the left leg, to a line from the top down to the foot, uneven along its foot.
        let foot = r.at(top - self.rng.range(0.06, 0.26), self.rng.range(-0.04, 0.04));
        let mut side: Vec<V> = a.iter().skip(1).copied().collect();
        side.extend([foot, [(foot[0] + left[0]) / 2.0, foot[1] + r.h * self.rng.range(-0.02, 0.03)], [left[0] + self.hand.weight * 0.7, r.base - r.h * 0.02]]);
        let grey = self.closed(&side)?;
        let ink = self.line(&around)?;
        Ok(Piece { body: self.join(vec![body, grey.clone()])?, grey, ink })
    }

    /// Three mountains, the taller further back: rising from the left (`low` first), running on, or falling to the right.
    fn range(&mut self, r: Room, tall: [f64; 3]) -> Drawn {
        let mut order = [0usize, 1, 2];
        order.sort_by(|a, b| tall[*b].total_cmp(&tall[*a]));
        let mut out = Vec::new();
        for (n, k) in order.into_iter().enumerate() {
            // One further back stands higher, so its feet end behind the one in front of it.
            let foot = [0.13, 0.07, 0.0].get(n).copied().unwrap_or(0.0);
            let h = tall[k] * self.rng.range(0.9, 1.0) - foot;
            let x = [-0.62, 0.0, 0.62][k] + self.rng.range(-0.05, 0.05);
            let room = r.part(x, 0.37 * self.rng.range(0.88, 1.0), foot, h);
            out.push(self.mountain(room)?);
        }
        Ok(out)
    }

    fn hill(&mut self, r: Room) -> Drawn {
        let top = self.rng.range(-0.25, 0.2);
        let (a, b) = (r.at(-1.0, self.rng.range(0.0, 0.25)), r.at(1.0, self.rng.range(0.0, 0.3)));
        let mut path = bend(a, r.at(-0.62, 1.0), r.at(top, 0.98));
        path.extend(bend(r.at(top, 0.98), r.at(0.62, 0.98), b).into_iter().skip(1));
        let body = self.closed(&path)?;
        let (x, wide) = (self.rng.range(-0.5, -0.38), self.rng.range(0.26, 0.36));
        let low = r.base - r.h * self.rng.range(0.06, 0.2);
        let patch = [
            [r.mid + r.half * (x - wide), r.base - r.h * 0.62],
            [r.mid + r.half * (x + wide), r.base - r.h * 0.94],
            [r.mid + r.half * (x + wide * 0.9), low - r.h * 0.18],
            [r.mid + r.half * (x + wide * 0.2), low],
            [r.mid + r.half * (x - wide * 0.7), low - r.h * 0.04],
        ];
        let grey = self.closed(&patch)?;
        let ink = self.line(&path)?;
        Ok(vec![Piece { body: self.join(vec![body, grey.clone()])?, grey, ink }])
    }

    fn plain(&mut self, r: Room) -> Drawn {
        let y = 0.5;
        let end = self.rng.range(0.5, 0.72);
        let path = bend(r.at(-1.0, y), r.at(-0.2, y + self.rng.range(-0.6, 0.6)), r.at(end, y + self.rng.range(-0.15, 0.15)));
        let mut grey = vec![self.line(&path)?];
        // The dot it ends in, now and then before it.
        if self.rng.unit() < 0.85 {
            let dot = r.at(1.0, y + self.rng.range(-0.2, 0.2));
            grey.push(self.line_of(&[dot, [dot[0] - self.hand.weight * 0.2, dot[1]]], 1.05)?);
        }
        Ok(vec![Piece { body: MultiPolygon::empty(), grey: self.join(grey)?, ink: MultiPolygon::empty() }])
    }

    fn marsh(&mut self, r: Room) -> Drawn {
        let n = pick(self.rng, [4, 6]);
        let mut ink = Vec::new();
        for k in 0..n {
            let y = (f64::from(k) + 0.5) / f64::from(n);
            let long = self.rng.range(0.2, 0.42);
            let x = if k % 2 == 0 { self.rng.range(-1.0, -0.6) } else { self.rng.range(-0.35, 0.1) };
            let end = r.at(x + long, y + self.rng.range(-0.02, 0.02));
            ink.push(self.line(&[r.at(x, y), end])?);
            if self.rng.unit() < 0.8 {
                let dot = r.at((x + long + self.rng.range(0.3, 0.5)).min(1.0), y);
                ink.push(self.line_of(&[dot, [dot[0] - self.hand.weight * 0.25, dot[1]]], 1.05)?);
            }
        }
        self.strokes(ink)
    }

    /// The stem under a crown whose foot is at `from`, down to the base.
    fn stem(&mut self, r: Room, from: f64) -> Result<Piece, Error> {
        let x = self.rng.range(-0.1, 0.1);
        let foot = r.at(x + self.rng.range(-0.08, 0.08), 0.0);
        let ink = self.line(&[r.at(x, from), foot])?;
        Ok(Piece { body: MultiPolygon::empty(), grey: MultiPolygon::empty(), ink })
    }

    fn broadleaf(&mut self, r: Room, stem: f64) -> Drawn {
        let on_stem = self.rng.unit() < stem;
        let low = if on_stem { 0.32 } else { 0.14 };
        let tilt = self.rng.range(-0.22, 0.22);
        let (wide, high) = (self.rng.range(0.78, 1.0), (1.0 - low) / 2.0);
        // A ring that is no circle: narrower on one side, leaning.
        let ring: Vec<V> = (0..14)
            .map(|k| {
                let (s, c) = canon_sin_cos(f64::from(k) / 14.0);
                let lump = self.rng.range(0.78, 1.08);
                r.at((c * wide * lump - s * tilt).clamp(-1.0, 1.0), low + high * (1.0 - s * lump.min(1.0)))
            })
            .collect();
        let mut out = Vec::new();
        if on_stem {
            out.push(self.stem(r, low + 0.06)?);
        }
        let weight = self.rng.range(0.9, 1.15);
        out.push(self.shape(&ring, weight, Vec::new())?);
        Ok(out)
    }

    fn conifer(&mut self, r: Room, stem: f64) -> Drawn {
        let on_stem = self.rng.unit() < stem;
        let low = if on_stem { 0.3 } else { 0.08 };
        let top = r.at(self.rng.range(-0.15, 0.2), 1.0);
        let (a, b) = (r.at(-1.0, low + self.rng.range(0.0, 0.08)), r.at(1.0, low + self.rng.range(0.0, 0.08)));
        // Now and then only its two sides, as a quick hand leaves it.
        if !on_stem && self.rng.unit() < 0.3 {
            let body = self.closed(&[a, top, b])?;
            let ink = self.line(&[a, top, b])?;
            return Ok(vec![Piece { body, grey: MultiPolygon::empty(), ink }]);
        }
        let mut out = Vec::new();
        if on_stem {
            out.push(self.stem(r, low)?);
        }
        out.push(self.shape(&[a, top, b], 1.0, Vec::new())?);
        Ok(out)
    }

    /// A house, `r` its room: a front with a pointed roof and a door.
    fn house(&mut self, r: Room) -> Result<Piece, Error> {
        let eaves = self.rng.range(0.5, 0.6);
        let front = [r.at(-1.0, 0.0), r.at(-1.0, eaves), r.at(self.rng.range(-0.1, 0.1), 1.0), r.at(1.0, eaves), r.at(1.0, 0.0)];
        let door = self.line(&[r.at(0.0, 0.0), r.at(0.0, eaves * 0.5)])?;
        self.shape(&front, 0.8, vec![door])
    }

    /// A town's houses, or a city's in its wall; with a `court`, on filled ground in a ring that deep.
    fn town(&mut self, r: Room, walled: bool, court: Option<f64>) -> Drawn {
        let spots: &[(f64, f64)] =
            if walled { &[(-0.3, 0.5), (0.3, 0.52), (0.0, 0.36), (-0.45, 0.2), (0.42, 0.22)] } else { &[(0.05, 0.42), (-0.6, 0.12), (0.62, 0.16), (0.0, 0.0)] };
        let mut out = Vec::new();
        let deep = 0.42 * court.unwrap_or(1.0);
        let ring = |from: f64, to: f64| arc(r.at(0.0, deep), [r.half, r.h * deep], from, to);
        if walled {
            let back = self.line(&ring(0.5, 1.0))?;
            let body = if court.is_some() { self.closed(&ring(0.0, 1.0))? } else { MultiPolygon::empty() };
            out.push(Piece { body, grey: MultiPolygon::empty(), ink: back });
        }
        for &(x, y) in spots {
            let (half, h) = if walled { (0.17, 0.32) } else { (0.27, 0.5) };
            let room = r.part(x + self.rng.range(-0.04, 0.04), half, y, h * self.rng.range(0.88, 1.08));
            out.push(self.house(room)?);
        }
        if walled {
            // The near wall over the houses' feet, with a gate in it and a tower at each side.
            let near = ring(0.0, 0.5);
            let mut wall = near.clone();
            wall.extend(near.iter().rev().map(|p| [p[0], p[1] - r.h * 0.17]));
            out.push(self.shape(&wall, 1.0, Vec::new())?);
            let gate = r.part(0.0, 0.1, 0.0, 0.14);
            out.push(self.filled(&dome(gate))?);
            for side in [-1.0, 1.0] {
                let tower = r.part(side * 0.9, 0.12, 0.3, 0.42);
                out.push(self.shape(&[tower.at(-1.0, 0.0), tower.at(-1.0, 1.0), tower.at(1.0, 1.0), tower.at(1.0, 0.0)], 0.9, Vec::new())?);
            }
        }
        Ok(out)
    }

    /// A shape all of ink.
    fn filled(&mut self, points: &[V]) -> Result<Piece, Error> {
        let parts = vec![self.closed(points)?, self.round(points, 0.6)?];
        Ok(Piece { body: MultiPolygon::empty(), grey: MultiPolygon::empty(), ink: self.join(parts)? })
    }

    /// A drum: straight sides, a round foot and an open round top; `r` its room.
    fn drum(&mut self, r: Room, lip: f64) -> Result<Vec<Piece>, Error> {
        let (top, foot) = (r.at(0.0, 1.0 - lip), r.at(0.0, lip));
        let rim = arc(top, [r.half, r.h * lip], 0.0, 1.0);
        let mut side = arc(foot, [r.half * 0.92, r.h * lip], 0.0, 0.5);
        side.extend([[r.mid - r.half, top[1]], [r.mid + r.half, top[1]]]);
        let side = self.shape(&side, 1.0, Vec::new())?;
        let rim = self.shape(rim.get(..24).unwrap_or(&rim), 1.0, Vec::new())?;
        Ok(vec![side, rim])
    }

    /// A flag on a pole from `foot`, `h` quanta tall, blown to the right.
    fn flag(&mut self, foot: V, h: f64) -> Result<Vec<MultiPolygon>, Error> {
        let top = [foot[0] + h * self.rng.range(-0.05, 0.12), foot[1] - h];
        let out = h * self.rng.range(0.5, 0.62);
        let cloth = [top, [top[0] + out, top[1] + h * 0.24], [top[0], top[1] + h * 0.44]];
        Ok(vec![self.line(&[foot, top])?, self.closed(&cloth)?, self.round(&cloth, 0.7)?])
    }

    fn castle(&mut self, r: Room) -> Drawn {
        // The mound: an open loop the drum stands on.
        let mound = r.part(0.0, 1.0, 0.0, 0.4);
        let mut ring = arc(mound.at(0.0, 0.5), [mound.half, mound.h * 0.5], -0.1, 0.6);
        ring.dedup();
        let body = self.closed(&arc(mound.at(0.0, 0.5), [mound.half, mound.h * 0.5], 0.0, 1.0))?;
        let ink = self.line(&ring)?;
        let mut out = vec![Piece { body, grey: MultiPolygon::empty(), ink }];
        let drum = r.part(0.0, self.rng.range(0.5, 0.7), 0.13, self.rng.range(0.44, 0.56));
        let lip = 0.2;
        out.extend(self.drum(drum, lip)?);
        let mut flags = Vec::new();
        for side in [self.rng.range(-0.62, -0.4), self.rng.range(0.24, 0.5)] {
            let tall = r.h * self.rng.range(0.38, 0.42);
            flags.extend(self.flag(drum.at(side, 1.0 - lip + 0.03), tall)?);
        }
        let gate = dome(drum.part(self.rng.range(-0.08, 0.08), 0.2, 0.03, 0.36));
        flags.push(self.line_of(gate.get(..gate.len().saturating_sub(1)).unwrap_or(&gate), 0.8)?);
        out.extend(self.strokes(flags)?);
        Ok(out)
    }

    fn tower(&mut self, r: Room) -> Drawn {
        let drum = r.part(0.0, self.rng.range(0.62, 1.0), 0.0, self.rng.range(0.62, 0.74));
        let mut out = self.drum(drum, 0.1)?;
        let mut ink = self.flag(drum.at(0.0, 0.92), r.h * 0.34)?;
        ink.push(self.line_of(&[drum.at(0.0, 0.5), drum.at(0.0, 0.62)], 0.9)?);
        let door = self.filled(&dome(drum.part(0.0, 0.32, 0.02, 0.24)))?;
        out.extend(self.strokes(ink)?);
        out.push(door);
        Ok(out)
    }

    fn ruin(&mut self, r: Room) -> Drawn {
        let wall = [
            r.at(-0.62, 0.0),
            r.at(-0.62, self.rng.range(0.85, 1.0)),
            r.at(-0.3, self.rng.range(0.62, 0.76)),
            r.at(-0.14, self.rng.range(0.8, 0.92)),
            r.at(0.12, self.rng.range(0.4, 0.5)),
            r.at(0.36, self.rng.range(0.5, 0.6)),
            r.at(0.6, self.rng.range(0.16, 0.26)),
            r.at(0.6, 0.0),
        ];
        let window = self.line_of(&[r.at(-0.32, 0.3), r.at(-0.32, 0.46)], 0.9)?;
        let mut out = vec![self.shape(&wall, 1.0, vec![window])?];
        let mut fallen = Vec::new();
        for x in [-0.95, 0.88] {
            let at = r.at(x, 0.04);
            fallen.push(self.line_of(&[at, [at[0] + self.hand.weight * 0.6, at[1]]], 1.1)?);
        }
        out.extend(self.strokes(fallen)?);
        Ok(out)
    }

    fn temple(&mut self, r: Room) -> Drawn {
        let (eaves, wide) = (self.rng.range(0.52, 0.7), self.rng.range(0.7, 0.86));
        let roof = [r.at(-1.0, eaves), r.at(self.rng.range(-0.08, 0.08), 1.0), r.at(1.0, eaves)];
        let hall = [r.at(-wide, 0.0), r.at(-wide, eaves), r.at(wide, eaves), r.at(wide, 0.0)];
        let mut columns = Vec::new();
        let n = pick(self.rng, [2, 3]);
        for k in 1..=n {
            let x = wide * (2.0 * f64::from(k) / f64::from(n + 1) - 1.0);
            let foot = r.at(x + self.rng.range(-0.03, 0.03), 0.0);
            columns.push(self.line(&[foot, r.at(x, eaves)])?);
        }
        let hall = self.shape(&hall, 1.0, columns)?;
        let roof = self.shape(&roof, 1.0, Vec::new())?;
        let step = self.line(&[r.at(-1.0, 0.0), r.at(1.0, 0.0)])?;
        Ok(vec![hall, roof, Piece { body: MultiPolygon::empty(), grey: MultiPolygon::empty(), ink: step }])
    }

    fn port(&mut self, r: Room) -> Drawn {
        let eye = r.at(0.0, 0.88);
        let ring = arc(eye, [r.h * 0.1, r.h * 0.1], 0.0, 1.0);
        let mut ink = vec![self.round(ring.get(..24).unwrap_or(&ring), 0.8)?, self.line(&[r.at(0.0, 0.78), r.at(0.0, 0.0)])?];
        let end = r.at(0.5, 0.62 + self.rng.range(-0.03, 0.03));
        ink.push(self.line(&[r.at(-0.5, 0.62), end])?);
        let arms = arc(r.at(0.0, 0.42), [r.half * 0.9, r.h * 0.42], 0.03, 0.47);
        ink.push(self.line(&arms)?);
        for side in [-1.0, 1.0] {
            let tip = r.at(side * 0.88, 0.42);
            let barb = [[tip[0] - r.half * 0.2, tip[1] + r.h * 0.08], [tip[0], tip[1] - r.h * 0.08], [tip[0] + r.half * 0.12, tip[1] + r.h * 0.1]];
            ink.push(self.line(&barb)?);
        }
        self.strokes(ink)
    }

    fn cave(&mut self, r: Room) -> Drawn {
        let mut mouth = dome(r);
        for p in mouth.iter_mut().skip(1).take(22) {
            p[1] = (p[1] + r.h * self.rng.range(-0.04, 0.04)).min(r.base);
        }
        Ok(vec![self.filled(&mouth)?])
    }

    fn stones(&mut self, r: Room) -> Drawn {
        let n = pick(self.rng, [8, 10]);
        let mut ink = Vec::new();
        for k in 0..n {
            let (s, c) = canon_sin_cos((f64::from(k) + self.rng.range(-0.12, 0.12)) / f64::from(n));
            let size = self.hand.weight * self.rng.range(0.48, 0.66);
            ink.push(self.spot(r.at(c, 0.5 - 0.5 * s), size)?);
        }
        self.strokes(ink)
    }

    fn windmill(&mut self, r: Room) -> Drawn {
        let hub = r.at(0.0, 0.66);
        let sail = (r.h * 0.34).min(r.half);
        let tower = [r.at(-0.46, 0.0), r.at(-0.28, 0.7), r.at(0.0, 0.86), r.at(0.28, 0.7), r.at(0.46, 0.0)];
        let mut out = vec![self.shape(&tower, 1.0, Vec::new())?];
        let door = self.filled(&dome(r.part(0.0, 0.14, 0.02, 0.18)))?;
        out.push(door);
        let turn = self.rng.range(0.07, 0.18);
        let mut ink = vec![self.spot(hub, self.hand.weight * 0.8)?];
        for k in 0..4 {
            let (s, c) = canon_sin_cos(turn + f64::from(k) / 4.0);
            let to = |a: f64, b: f64| [hub[0] + c * a - s * b, hub[1] + s * a + c * b];
            ink.push(self.line(&[hub, to(sail, 0.0)])?);
            ink.push(self.line_of(&[to(sail, 0.0), to(sail, sail * 0.3), to(sail * 0.42, sail * 0.3), to(sail * 0.42, 0.0)], 0.8)?);
        }
        out.extend(self.strokes(ink)?);
        Ok(out)
    }

    fn bridge(&mut self, r: Room) -> Drawn {
        let deck = bend(r.at(-1.0, 0.42), r.at(0.0, 1.5), r.at(1.0, 0.42));
        let vault = arc(r.at(0.0, 0.0), [r.half * 0.5, r.h * 0.5], 0.5, 1.0);
        let mut around = deck.clone();
        around.push(r.at(1.0, 0.0));
        around.extend(vault.iter().rev());
        around.push(r.at(-1.0, 0.0));
        let mut rail = Vec::new();
        for x in [-0.5, 0.0, 0.5] {
            let t = (x + 1.0) / 2.0;
            let y = 0.42 * ((1.0 - t) * (1.0 - t) + t * t) + 2.0 * 1.5 * t * (1.0 - t);
            rail.push(self.line_of(&[r.at(x, y - 0.12), r.at(x, y - 0.26)], 0.7)?);
        }
        Ok(vec![self.shape(&around, 1.0, rail)?])
    }

    /// A star of four long points, each split down its middle, in a ring broken where they cross it.
    fn compass(&mut self, r: Room) -> Drawn {
        let c = r.at(0.0, 0.5);
        let long = r.half.min(r.h / 2.0);
        let at = |turn: f64, d: f64| {
            let (s, co) = canon_sin_cos(turn);
            [c[0] + co * d, c[1] + s * d]
        };
        let short = long * self.rng.range(0.2, 0.25);
        let mut star = Vec::new();
        for k in 0..4 {
            let turn = 0.75 + f64::from(k) / 4.0;
            star.push(at(turn, long * self.rng.range(0.95, 1.0)));
            star.push(at(turn + 0.125, short));
        }
        let mut lines = Vec::new();
        for p in &star {
            lines.push(self.line(&[c, *p])?);
        }
        let mut out = Vec::new();
        let mut ring = Vec::new();
        for k in 0..4 {
            let from = 0.75 + f64::from(k) / 4.0;
            let gap = self.rng.range(0.035, 0.055);
            ring.push(self.line(&arc(c, [long * 0.74, long * 0.74], from + gap, from + 0.25 - gap))?);
        }
        out.extend(self.strokes(ring)?);
        out.push(self.shape(&star, 1.0, lines)?);
        Ok(out)
    }

    fn arrow(&mut self, r: Room) -> Drawn {
        let y = 0.5 + self.rng.range(-0.04, 0.04);
        let tip = r.at(1.0, 0.5);
        let shaft = self.line(&[r.at(-1.0, y), tip])?;
        let head = [r.at(0.52, 1.0), tip, r.at(0.48, 0.0)];
        let head = self.line(&head)?;
        self.strokes(vec![shaft, head])
    }
}

/// The outline of an arched opening that fills `r`, its flat foot last.
fn dome(r: Room) -> Vec<V> {
    arc([r.mid, r.base], [r.half, r.h], 0.5, 1.0)
}

/// The first and last points of `path`, and those where it turns by more than about a sixteenth of a turn.
fn ends_and_corners(path: &[GridPoint]) -> Vec<GridPoint> {
    let mut out: Vec<GridPoint> = path.first().into_iter().chain(path.last()).copied().collect();
    for w in path.windows(3) {
        if let [a, b, c] = w {
            let (p, q) = ([(b.x - a.x) as f64, (b.y - a.y) as f64], [(c.x - b.x) as f64, (c.y - b.y) as f64]);
            let (dot, cross) = (p[0] * q[0] + p[1] * q[1], p[0] * q[1] - p[1] * q[0]);
            if dot <= 0.0 || cross.abs() > 0.4 * dot {
                out.push(*b);
            }
        }
    }
    out
}

/// The drawing of `seed` under `p`.
pub fn marker(p: &Params, seed: Seed) -> Result<Symbol, Error> {
    p.check().map_err(|what| Error::Snapshot(format!("{ID}: the parameter `{what}` is out of range")))?;
    let cx = Ctx { id: ID, seed };
    let mut rng = Stream::new(ID, seed);
    let (w, base) = (p.placed.size[0] as f64, p.placed.base_y as f64);
    let r = Room { mid: w / 2.0, half: rng.range(p.width[0], p.width[1]) * w / 2.0, base, h: rng.range(p.height[0], p.height[1]) * base };
    let mut by = Drawing { cx, hand: &p.hand, rng: &mut rng };
    let pieces = match p.kind {
        Kind::Mountain => vec![by.mountain(r)?],
        Kind::RangeLeft => by.range(r, [0.62, 0.82, 1.0])?,
        Kind::RangeMiddle => by.range(r, [0.86, 1.0, 0.9])?,
        Kind::RangeRight => by.range(r, [1.0, 0.82, 0.62])?,
        Kind::Hill => by.hill(r)?,
        Kind::Plain => by.plain(r)?,
        Kind::Marsh => by.marsh(r)?,
        Kind::Broadleaf => by.broadleaf(r, p.stem)?,
        Kind::Conifer => by.conifer(r, p.stem)?,
        Kind::Dot => {
            let ring = arc(r.at(0.0, 0.5), [r.half, r.h / 2.0], 0.0, 1.0);
            vec![by.filled(&ring)?]
        }
        Kind::Village => {
            let ring = arc(r.at(0.0, 0.5), [r.half, r.h / 2.0], 0.0, 1.0);
            let dot = arc(r.at(0.0, 0.5), [r.half * 0.42, r.h * 0.21], 0.0, 1.0);
            vec![by.shape(ring.get(..24).unwrap_or(&ring), 1.0, Vec::new())?, by.filled(&dot)?]
        }
        Kind::Town => by.town(r, false, None)?,
        Kind::City => {
            let turn = usize::try_from(seed.0.wrapping_sub(1) % p.court.len().max(1) as u64).unwrap_or(0);
            by.town(r, true, p.court.get(turn).copied())?
        }
        Kind::Castle => by.castle(r)?,
        Kind::Tower => by.tower(r)?,
        Kind::Ruin => by.ruin(r)?,
        Kind::Temple => by.temple(r)?,
        Kind::Port => by.port(r)?,
        Kind::Cave => by.cave(r)?,
        Kind::Stones => by.stones(r)?,
        Kind::Windmill => by.windmill(r)?,
        Kind::Bridge => by.bridge(r)?,
        Kind::Compass => by.compass(r)?,
        Kind::Arrow => by.arrow(r)?,
    };
    let fill = if matches!(p.kind, Kind::Broadleaf | Kind::Conifer) { Role::Forest } else { Role::Ground };
    let speck = grid(p.hand.weight * p.hand.weight * 4.0).into();
    let (mut front, mut body, mut grey, mut ink) = (MultiPolygon::empty(), Vec::new(), Vec::new(), Vec::new());
    // Back to front: each less the bodies of those in front of it.
    for piece in pieces.into_iter().rev() {
        let seen = |r: MultiPolygon| if front.is_empty() || r.is_empty() { Ok(r) } else { by.cut(&r, &front, BoolOp::Difference) };
        body.push(seen(piece.body.clone())?);
        grey.push(seen(piece.grey)?);
        let left = seen(piece.ink)?;
        // The end of a line whose rest is hidden is no mark a pen would make: specks a cut leaves are dropped.
        ink.push(if front.is_empty() { left } else { MultiPolygon::new(left.polygons().iter().filter(|q| q.twice_area() > speck).cloned()) });
        front = by.join(vec![front, piece.body])?;
    }
    let ink = by.join(ink)?;
    let parts = vec![(fill, PartKind::Fill, by.join(body)?), (Role::Shade, PartKind::Shade, by.join(grey)?), (Role::Ink, PartKind::Ink, ink)];
    // The pen reaches half its width past the points it goes through.
    let reach = r.half + p.hand.weight / 2.0;
    let feet = [grid(r.mid - reach), grid(r.mid + reach)];
    finish(cx, Finish { slot: &p.slot, placed: &p.placed, view: p.hand.view, feet, anchor_x: grid(r.mid) }, parts)
}
