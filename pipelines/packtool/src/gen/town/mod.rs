//! The town hand's generators (R4 C1): Market Town's pieces of a town plan, seen from straight
//! above as 05-themes §4.2 asks: roofs of terracotta or slate with their ridge lines and a shaded
//! half, landmarks in sandstone with a heavy outline, heavy ink walls with towers and gates, a
//! stone quay along the water and its bridges, trees and hedges.
//!
//! - [`building`]: `town.house` (a house, or a row of them built over time), `town.church`,
//!   `town.hall` (a market hall);
//! - [`wall`]: `town.wall`, `town.tower`, `town.gate`;
//! - [`water`]: `town.quay`, `town.bridge`;
//! - [`green`]: `town.tree`, `town.hedge`;
//! - [`landmark`]: the special buildings a town is found by (R6 C9): `town.cathedral`,
//!   `town.guildhall`, `town.rotunda`, `town.cross` (a market cross), `town.mill`, `town.inn`,
//!   `town.abbey`.
//!
//! Each symbol is a few **pieces**, lowest first: a block under its roof, a wall, a stretch of
//! water, a tree's crown. A piece is a simple outline filled in its role, its faces in shade, its
//! detail lines (ridges, hips, joints) and its accents (a lantern's glass, the street through a
//! gate), and a height. A later piece stands over the earlier ones and hides them.
//!
//! **One light, from the direction the hand states**, at the props' one elevation
//! ([`SHADOW`](super::prop::SHADOW)): a piece `h` tall casts its outline swept `SHADOW·h` away
//! from it, less every piece at least as tall, so a shadow falls on the ground and on the lower
//! pieces it crosses (a chimney's on its roof, a tower's on the wall). A roof's faces are lit
//! when their slope runs down towards the light and in shade otherwise ([`block`]); a cone's and
//! a crown's shaded face is their side beyond a chord away from the light. Shade is a face, never
//! a moved copy (N53).
//!
//! **Shade is hatched**, the engraver's way: everything in shade (shaded faces and cast shadows)
//! is laid with one set of straight `shade` strokes, [`Hand::hatch_spacing`] apart and at
//! [`HATCH_WEIGHT`] of the pen, crossing the light at the hand's hatch angle ([`stripes`]). City's
//! `shade` is opaque (the palette measures it so), so a halftone of strokes lets the roof or ground
//! show through, as 05 asks for "drawn translucent".
//!
//! **The roof style preset** (`[symbols.roof]`, [`Roof`]): the share of slate roofs, how often a
//! roof is hipped and how far, the pitch, the eaves' height and the ridge line. Every roof here is
//! drawn from it, and R6 roofs its generated lots with the same numbers.
//!
//! **Irregularity, not repetition** (N56): every number is a seeded range, blocks stand a little
//! out of true, and each generator breaks its pattern now and then (an annex behind a house, a
//! spire, a lantern, a corner in a wall, a house on a bridge).
//!
//! **Inside the box**: each generator's check bounds how far its pieces reach across and down
//! from the box's middle ([`Reach`]), plus its tallest piece's shadow and the heavy pen, and
//! refuses numbers that could pass the box; `check`'s "not cut by its box" holds every candidate.
//!
//! Every piece is drawn at [`SCALE`](super::prop::SCALE) times its map size, a map unit being
//! [`CELL`] quanta of the box; parameters are in units. The anchor is the box's middle, the
//! footprint the bounds of what it draws. Arithmetic as the hand kit's.

pub mod building;
pub mod green;
pub mod landmark;
pub mod wall;
pub mod water;

use fantasymapcraft_geom::{BoolOp, GridPoint, MultiPolygon};
use fantasymapcraft_pack::{Mode, PartKind, Role, Symbol, View};
use serde::{Deserialize, Serialize};

use super::ink::{Ctx, read};
use super::prop::{CELL, DETAIL, Placed, SHADOW, ellipse, place, sweep};
use super::{Draw, Generator};
use crate::Error;
use crate::hand::hatch::HATCH_WEIGHT;
use crate::hand::pen::pen_line;
use crate::hand::{Hand, V, add, combine, count, dot, mul, perp, pt, region, rotate, sub, union_all};
use crate::rng::Stream;

/// Every generator a theme file may name here.
pub const GENERATORS: [Generator; 17] = [
    Generator { id: building::HOUSE, version: VERSION, draw: Draw::Params(building::draw_house) },
    Generator { id: building::CHURCH, version: VERSION, draw: Draw::Params(building::draw_church) },
    Generator { id: building::HALL, version: VERSION, draw: Draw::Params(building::draw_hall) },
    Generator { id: wall::WALL, version: VERSION, draw: Draw::Params(wall::draw_wall) },
    Generator { id: wall::TOWER, version: VERSION, draw: Draw::Params(wall::draw_tower) },
    Generator { id: wall::GATE, version: VERSION, draw: Draw::Params(wall::draw_gate) },
    Generator { id: water::QUAY, version: VERSION, draw: Draw::Params(water::draw_quay) },
    Generator { id: water::BRIDGE, version: VERSION, draw: Draw::Params(water::draw_bridge) },
    Generator { id: green::TREE, version: VERSION, draw: Draw::Params(green::draw_tree) },
    Generator { id: green::HEDGE, version: VERSION, draw: Draw::Params(green::draw_hedge) },
    Generator { id: landmark::CATHEDRAL, version: VERSION, draw: Draw::Params(landmark::draw_cathedral) },
    Generator { id: landmark::GUILDHALL, version: VERSION, draw: Draw::Params(landmark::draw_guildhall) },
    Generator { id: landmark::ROTUNDA, version: VERSION, draw: Draw::Params(landmark::draw_rotunda) },
    Generator { id: landmark::CROSS, version: VERSION, draw: Draw::Params(landmark::draw_cross) },
    Generator { id: landmark::MILL, version: VERSION, draw: Draw::Params(landmark::draw_mill) },
    Generator { id: landmark::INN, version: VERSION, draw: Draw::Params(landmark::draw_inn) },
    Generator { id: landmark::ABBEY, version: VERSION, draw: Draw::Params(landmark::draw_abbey) },
];

/// Every town generator's version: what one draws for a seed and parameters changes only with it.
pub const VERSION: u32 = 1;

/// The generators whose pieces have roofs, and so take the theme's roof preset as `roof`.
pub const ROOFED: [&str; 13] = [
    building::HOUSE,
    building::CHURCH,
    building::HALL,
    wall::TOWER,
    wall::GATE,
    water::BRIDGE,
    landmark::CATHEDRAL,
    landmark::GUILDHALL,
    landmark::ROTUNDA,
    landmark::CROSS,
    landmark::MILL,
    landmark::INN,
    landmark::ABBEY,
];

/// Checks `params` as `generator`'s parameters (their keys and ranges) without drawing.
pub fn check(generator: &Generator, params: &toml::Table) -> Result<(), Error> {
    let id = generator.id;
    match id {
        building::HOUSE => read::<building::House>(id, params).map(drop),
        building::CHURCH => read::<building::Church>(id, params).map(drop),
        building::HALL => read::<building::Hall>(id, params).map(drop),
        wall::WALL => read::<wall::Wall>(id, params).map(drop),
        wall::TOWER => read::<wall::Tower>(id, params).map(drop),
        wall::GATE => read::<wall::Gate>(id, params).map(drop),
        water::QUAY => read::<water::Quay>(id, params).map(drop),
        water::BRIDGE => read::<water::Bridge>(id, params).map(drop),
        green::TREE => read::<green::Tree>(id, params).map(drop),
        green::HEDGE => read::<green::Hedge>(id, params).map(drop),
        landmark::CATHEDRAL => read::<landmark::Cathedral>(id, params).map(drop),
        landmark::GUILDHALL => read::<landmark::Guildhall>(id, params).map(drop),
        landmark::ROTUNDA => read::<landmark::Rotunda>(id, params).map(drop),
        landmark::CROSS => read::<landmark::Cross>(id, params).map(drop),
        landmark::MILL => read::<landmark::Mill>(id, params).map(drop),
        landmark::INN => read::<landmark::Inn>(id, params).map(drop),
        landmark::ABBEY => read::<landmark::Abbey>(id, params).map(drop),
        other => Err(Error::Snapshot(format!("{other} is not a town generator"))),
    }
}

/// The roof style preset (see the [module](self) docs), the theme's `[symbols.roof]`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Roof {
    /// The share of roofs laid in slate; the rest are tiled.
    pub slate: f64,
    /// The chance that a roof is hipped at its ends rather than gabled.
    pub hipped: f64,
    /// A hipped end's run along the ridge, as a share of half the short side, from and to (1: the
    /// end at the sides' pitch).
    pub hip: [f64; 2],
    /// How high a roof rises over half its short side.
    pub pitch: f64,
    /// The walls' height under the eaves, units.
    pub eaves: f64,
    /// The ridge's and hips' line, as a share of the pen's weight.
    pub ridge: f64,
}

impl Roof {
    pub(crate) fn check(&self) -> Result<(), String> {
        let checks = [
            (share(self.slate, 0.0, 1.0), "roof.slate"),
            (share(self.hipped, 0.0, 1.0), "roof.hipped"),
            (within(self.hip, 0.0, 1.0), "roof.hip"),
            (share(self.pitch, 0.1, 2.0), "roof.pitch"),
            (share(self.eaves, 0.0, 2.0), "roof.eaves"),
            (share(self.ridge, 0.1, 2.0), "roof.ridge"),
        ];
        checks.into_iter().find(|(ok, _)| !ok).map_or(Ok(()), |(_, what)| Err(what.to_owned()))
    }

    /// A block's height under this roof: the eaves, then the rise over half its short side `short`
    /// (quanta).
    pub(crate) fn height(&self, short: f64) -> f64 {
        self.eaves * CELL + self.pitch * short / 2.0
    }

    /// How far a roof is hipped at its ends, seeded: 0 (gabled) or a share of the preset's range.
    pub(crate) fn hips(&self, rng: &mut Stream) -> f64 {
        if rng.unit() < self.hipped { rng.range(self.hip[0], self.hip[1]) } else { 0.0 }
    }

    /// A roof's covering, seeded.
    pub(crate) fn material(&self, rng: &mut Stream) -> Role {
        if rng.unit() < self.slate { Role::RoofSlate } else { Role::RoofTile }
    }
}

/// How far a symbol's pieces may reach from its box's middle, across (`x`) and down or up (`y`),
/// and how tall its tallest piece is (`tall`), all in units.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Reach {
    pub x: f64,
    pub y: f64,
    pub tall: f64,
}

/// The heaviest outline a piece takes, as a share of the pen (a landmark's, a wall's).
pub(crate) const HEAVY: f64 = 1.6;

/// The checks every town symbol's parameters share: its slot and box (whole units), a hand seen
/// from above, and every piece, its shadow and the heavy pen (weight and wobble) inside the box.
pub(crate) fn fits(slot: &str, placed: &Placed, hand: &Hand, reach: Reach) -> Result<(), String> {
    let units = |q: i64| q > 0 && q % (CELL as i64) == 0 && q <= super::ink::MAX_SIDE;
    if fantasymapcraft_pack::SlotId::new(slot).is_err() {
        return Err("slot".into());
    }
    if fantasymapcraft_pack::ItemId::new(format!("{}.0", placed.name)).is_err() {
        return Err("placed.name".into());
    }
    if !(units(placed.size[0]) && units(placed.size[1])) {
        return Err("placed.size".into());
    }
    hand.check().map_err(|_| "hand".to_owned())?;
    if hand.view != View::TopDown {
        return Err("hand.view (a town plan is drawn from above only: `top_down`)".into());
    }
    let light = hand.light().map_err(|_| "hand".to_owned())?;
    let pen = HEAVY * hand.weight + 2.0 * hand.wobble;
    let finite = [reach.x, reach.y, reach.tall].iter().all(|v| v.is_finite() && *v >= 0.0);
    let fits = |r: f64, l: f64, side: i64| (r + SHADOW * l.abs() * reach.tall) * CELL + pen <= side as f64 / 2.0;
    if !finite || !fits(reach.x, light[0], placed.size[0]) || !fits(reach.y, light[1], placed.size[1]) {
        return Err("reach (a piece, its shadow or the pen could pass the box)".into());
    }
    Ok(())
}

/// One piece of a town symbol (see the [module](self) docs), in the box's quanta.
#[derive(Clone, Debug)]
pub(crate) struct Piece {
    /// Its outline, a simple polygon.
    pub body: Vec<V>,
    pub role: Role,
    /// How tall it stands, quanta.
    pub height: f64,
    /// Its faces in shade (simple polygons, cut to it).
    pub faces: Vec<Vec<V>>,
    /// Its detail lines (open paths, cut to it), drawn with the pen at `line` of its weight.
    pub lines: Vec<Vec<V>>,
    pub line: f64,
    /// Regions of other roles on it (simple polygons, cut to it).
    pub accents: Vec<(Role, Vec<V>)>,
    /// Its outline's pen, as a share of the hand's weight (0: none).
    pub edge: f64,
}

impl Piece {
    pub(crate) fn new(body: Vec<V>, role: Role, height: f64) -> Piece {
        Piece { body, role, height, faces: Vec::new(), lines: Vec::new(), line: DETAIL, accents: Vec::new(), edge: 1.0 }
    }

    /// The piece outlined with the pen at `edge` of its weight.
    pub(crate) fn edged(self, edge: f64) -> Piece {
        Piece { edge, ..self }
    }

    /// The piece moved by `by`.
    fn moved(mut self, by: V) -> Piece {
        let shift = |p: &mut Vec<V>| p.iter_mut().for_each(|q| *q = add(*q, by));
        shift(&mut self.body);
        self.faces.iter_mut().for_each(shift);
        self.lines.iter_mut().for_each(shift);
        self.accents.iter_mut().for_each(|(_, a)| shift(a));
        self
    }
}

/// `pieces` moved so the bounds of their outlines sit round `c`, the box's middle.
pub(crate) fn centred(pieces: Vec<Piece>, c: V) -> Vec<Piece> {
    let points = || pieces.iter().flat_map(|p| p.body.iter());
    let lo = points().fold([f64::MAX, f64::MAX], |a, p| [a[0].min(p[0]), a[1].min(p[1])]);
    let hi = points().fold([f64::MIN, f64::MIN], |a, p| [a[0].max(p[0]), a[1].max(p[1])]);
    let by = sub(c, mul(add(lo, hi), 0.5));
    pieces.into_iter().map(|p| p.moved(by)).collect()
}

/// Where a block stands: its middle `c`, its sides `w` and `d` (quanta) and how far it is turned.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Lot {
    pub c: V,
    pub w: f64,
    pub d: f64,
    pub turn: f64,
}

/// A block on `lot` under a roof of `role` from `roof`, hipped at its ends by `hip` (a share of
/// half its short side; 0 for a gable, 1 for a pyramid on a square), its ridge along its longer
/// side. A face is lit when its slope runs
/// down towards the light and in shade otherwise; the ridge and hips are its lines.
pub(crate) fn block(hand: &Hand, roof: &Roof, lot: Lot, hip: f64, role: Role) -> Piece {
    let Lot { c, w, d, turn } = lot;
    // Along its longer side: a deep block is a wide one turned a quarter.
    let (w, d, turn) = if w >= d { (w, d, turn) } else { (d, w, turn + 0.25) };
    let (x, y, inset) = (w / 2.0, d / 2.0, hip * d / 2.0);
    let at = |p: V| place(c, p, turn);
    let (nw, ne, se, sw) = ([-x, -y], [x, -y], [x, y], [-x, y]);
    let (r0, r1) = ([-x + inset, 0.0], [x - inset, 0.0]);
    let mut faces = vec![(vec![nw, ne, r1, r0], [0.0, -1.0]), (vec![sw, r0, r1, se], [0.0, 1.0])];
    let mut lines = vec![vec![at(r0), at(r1)]];
    if inset > 0.0 {
        faces.push((vec![nw, r0, sw], [-1.0, 0.0]));
        faces.push((vec![ne, se, r1], [1.0, 0.0]));
        lines.extend([vec![at(nw), at(r0), at(sw)], vec![at(ne), at(r1), at(se)]]);
    }
    let light = hand.light().unwrap_or([-1.0, -1.0]);
    let mut piece = Piece::new([nw, ne, se, sw].map(at).to_vec(), role, roof.height(d));
    piece.faces = faces.into_iter().filter(|(_, down)| dot(rotate(*down, turn), light) <= 0.0).map(|(f, _)| f.into_iter().map(at).collect()).collect();
    piece.lines = lines;
    piece.line = roof.ridge;
    piece
}

/// A cone of radius `r` round `c` (a round tower's roof), rising `rise` (quanta) above `base`,
/// its side away from the light in shade.
pub(crate) fn cone(hand: &Hand, c: V, r: f64, base: f64, rise: f64, role: Role) -> Piece {
    let mut piece = Piece::new(ellipse(c, r, r, 0.0, ROUND), role, base + rise);
    piece.faces.push(beyond(hand, c, &piece.body, 0.0));
    piece
}

/// Points round a circle of a tower's or a crown's size.
pub(crate) const ROUND: usize = 48;

/// The part of `points` (a convex outline round `c`) beyond a chord across it `from` (a share of
/// its reach, 0 through `c`) away from the hand's light: its face in shade.
pub(crate) fn beyond(hand: &Hand, c: V, points: &[V], from: f64) -> Vec<V> {
    let away = mul(hand.light().unwrap_or([-1.0, -1.0]), -1.0);
    let reach = points.iter().map(|&p| dot(sub(p, c), away)).fold(0.0, f64::max);
    let chord = from * reach;
    // Each edge of the outline clipped to the half-plane beyond the chord (Sutherland–Hodgman).
    let inside = |p: V| dot(sub(p, c), away) >= chord;
    let n = points.len();
    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        let (a, b) = (points[i], points[(i + 1) % n]);
        if inside(a) {
            out.push(a);
        }
        if inside(a) != inside(b) {
            let (da, db) = (dot(sub(a, c), away) - chord, dot(sub(b, c), away) - chord);
            out.push(add(a, mul(sub(b, a), da / (da - db))));
        }
    }
    out
}

/// The strokes everything in shade is hatched with, over the box (see the [module](self) docs):
/// straight bands `hand.hatch_spacing` apart, [`HATCH_WEIGHT`] of the pen wide, crossing the
/// light at the hand's hatch angle.
fn stripes(cx: Ctx, hand: &Hand, size: V) -> Result<MultiPolygon, Error> {
    let light = hand.light().map_err(|e| cx.hand(e))?;
    let along = rotate(perp(light), hand.hatch_angle);
    let across = perp(along);
    let c = mul(size, 0.5);
    let half = (dot(size, size)).sqrt() / 2.0;
    let k = count((half / hand.hatch_spacing).ceil(), "hatch strokes").map_err(|e| cx.hand(e))? as i64;
    let w = hand.weight * HATCH_WEIGHT / 2.0;
    let mut loops = Vec::new();
    for i in -k..=k {
        let mid = add(c, mul(across, i as f64 * hand.hatch_spacing));
        let (a, b) = (add(mid, mul(along, -half)), add(mid, mul(along, half)));
        let band = [add(a, mul(across, -w)), add(b, mul(across, -w)), add(b, mul(across, w)), add(a, mul(across, w))];
        loops.push(band.iter().map(|&p| pt(p)).collect::<Result<Vec<GridPoint>, _>>().map_err(|e| cx.hand(e))?);
    }
    region(&loops).map_err(|e| cx.hand(e))
}

/// The region a simple polygon encloses (empty for fewer than three distinct points).
pub(crate) fn shape(cx: Ctx, points: &[V]) -> Result<MultiPolygon, Error> {
    let mut ring: Vec<GridPoint> = points.iter().map(|&p| pt(p)).collect::<Result<_, _>>().map_err(|e| cx.hand(e))?;
    ring.dedup();
    if ring.len() > 1 && ring.first() == ring.last() {
        ring.pop();
    }
    if ring.len() < 3 {
        return Ok(MultiPolygon::empty());
    }
    region(&[ring]).map_err(|e| cx.hand(e))
}

/// The pen at `weight` of the hand's along `path` (closed back to its start when `closed`).
fn pen(cx: Ctx, hand: &Hand, rng: &mut Stream, path: &[V], weight: f64, closed: bool) -> Result<MultiPolygon, Error> {
    let mut points: Vec<GridPoint> = path.iter().map(|&p| pt(p)).collect::<Result<_, _>>().map_err(|e| cx.hand(e))?;
    points.dedup();
    if closed {
        points.extend(points.first().copied());
    }
    if points.len() < 2 {
        return Ok(MultiPolygon::empty());
    }
    // Lines are firm: the pen tapers over a third of what it does elsewhere.
    let firm = Hand { weight: hand.weight * weight, taper: hand.taper / 3.0, ..hand.clone() };
    pen_line(&firm, rng, &points).map_err(|e| cx.hand(e))
}

/// `r` less `by`.
fn cut_by(cx: Ctx, r: MultiPolygon, by: &MultiPolygon) -> Result<MultiPolygon, Error> {
    if by.is_empty() || r.is_empty() { Ok(r) } else { combine(&r, by, BoolOp::Difference).map_err(|e| cx.hand(e)) }
}

fn meet(cx: Ctx, a: &MultiPolygon, b: &MultiPolygon) -> Result<MultiPolygon, Error> {
    if a.is_empty() || b.is_empty() { Ok(MultiPolygon::empty()) } else { combine(a, b, BoolOp::Intersection).map_err(|e| cx.hand(e)) }
}

/// The roles pieces and accents are filled in, in drawing order.
const ROLES: [Role; 9] = [Role::Water, Role::Street, Role::Green, Role::Quay, Role::Landmark, Role::RoofTile, Role::RoofSlate, Role::Window, Role::Ink];

/// The pieces of a symbol, lowest first, drawn as one symbol of `slot` in `placed`'s box (see the
/// [module](self) docs).
pub(crate) fn draw(cx: Ctx, hand: &Hand, rng: &mut Stream, slot: &str, placed: &Placed, pieces: Vec<Piece>) -> Result<Symbol, Error> {
    let down = mul(hand.light().map_err(|e| cx.hand(e))?, -1.0);
    let bodies: Vec<MultiPolygon> = pieces.iter().map(|p| shape(cx, &p.body)).collect::<Result<_, _>>()?;
    let mut above = vec![MultiPolygon::empty(); bodies.len()];
    let mut over = MultiPolygon::empty();
    for i in (0..bodies.len()).rev() {
        above[i] = over.clone();
        over = union_all([over, bodies[i].clone()]).map_err(|e| cx.hand(e))?;
    }
    // Each piece's shadow, less itself and every piece at least as tall.
    let mut shade = Vec::new();
    for p in &pieces {
        if p.height > 0.0 && p.body.len() >= 3 {
            let taller = union_all(pieces.iter().zip(&bodies).filter(|(q, _)| q.height >= p.height).map(|(_, b)| b.clone())).map_err(|e| cx.hand(e))?;
            shade.push(cut_by(cx, sweep(cx, &p.body, mul(down, SHADOW * p.height))?, &taller)?);
        }
    }
    let (mut fills, mut accents, mut ink) = (Vec::new(), Vec::new(), Vec::new());
    for (i, p) in pieces.iter().enumerate() {
        let seen = cut_by(cx, bodies[i].clone(), &above[i])?;
        fills.push((p.role, seen.clone()));
        for (role, a) in &p.accents {
            accents.push((*role, meet(cx, &shape(cx, a)?, &seen)?));
        }
        for f in &p.faces {
            shade.push(meet(cx, &shape(cx, f)?, &seen)?);
        }
        for line in &p.lines {
            ink.push(meet(cx, &pen(cx, hand, rng, line, p.line, false)?, &seen)?);
        }
        if p.edge > 0.0 {
            ink.push(cut_by(cx, pen(cx, hand, rng, &p.body, p.edge, true)?, &above[i])?);
        }
    }
    let size = [placed.size[0] as f64, placed.size[1] as f64];
    let hatch = meet(cx, &stripes(cx, hand, size)?, &union_all(shade).map_err(|e| cx.hand(e))?)?;
    let mut parts = Vec::new();
    for (list, kind) in [(&fills, PartKind::Fill), (&accents, PartKind::Accent)] {
        for role in ROLES {
            parts.push((role, kind, union_all(list.iter().filter(|(r, _)| *r == role).map(|(_, m)| m.clone())).map_err(|e| cx.hand(e))?));
        }
    }
    parts.push((Role::Shade, PartKind::Shade, hatch));
    parts.push((Role::Ink, PartKind::Ink, union_all(ink).map_err(|e| cx.hand(e))?));
    super::prop::finish(cx, slot, placed, Mode::City, parts)
}

// Shapes and numbers, in the box's quanta.

/// A band `width` wide along `path` (two or more points), its corners mitred: a wall's, a
/// street's or a quay's outline.
pub(crate) fn band(path: &[V], width: f64) -> Vec<V> {
    let n = path.len();
    let normal = |i: usize| {
        let (a, b) = (path[i.saturating_sub(1).min(n - 2)], path[(i.max(1)).min(n - 1)]);
        let d = sub(b, a);
        let l = dot(d, d).sqrt().max(1.0);
        perp([d[0] / l, d[1] / l])
    };
    let side = |s: f64| -> Vec<V> {
        (0..n)
            .map(|i| {
                let (a, b) = (normal(i), normal(i + 1));
                let m = add(a, b);
                let m = if i == 0 {
                    a
                } else if i == n - 1 {
                    normal(n - 1)
                } else {
                    mul(m, 1.0 / dot(m, a).max(0.2))
                };
                add(path[i], mul(m, s * width / 2.0))
            })
            .collect()
    };
    let mut out = side(1.0);
    out.extend(side(-1.0).into_iter().rev());
    out
}

/// `r` in units, drawn and in quanta.
pub(crate) fn units(rng: &mut Stream, r: [f64; 2]) -> f64 {
    rng.range(r[0], r[1]) * CELL
}

/// A turn from −`lean` to `lean`.
pub(crate) fn out_of_true(rng: &mut Stream, lean: f64) -> f64 {
    rng.range(-lean, lean)
}

/// Whether `r` is a finite range from `lo` up to `hi`, low end first.
pub(crate) fn within(r: [f64; 2], lo: f64, hi: f64) -> bool {
    super::ink::within(r, lo, hi)
}

/// Whether `v` is finite and from `lo` to `hi`.
pub(crate) fn share(v: f64, lo: f64, hi: f64) -> bool {
    super::ink::share(v, lo, hi)
}

/// How far a block `w` by `d` (units), turned by at most `lean` (a small turn), reaches across
/// its turn's long side from its middle: half its side plus what the turn swings the other in.
pub(crate) fn swing(w: f64, d: f64, lean: f64) -> f64 {
    // sin of a turn up to 0.05 is below 6.3 times it, and cos is below 1.
    w / 2.0 + d / 2.0 * 6.3 * lean.abs()
}

/// Implements [`Checked`](super::ink::Checked) for a town symbol's parameters, given its reach.
macro_rules! checked {
    ($t:ty, |$p:ident| $reach:expr, [$(($ok:expr, $what:literal)),* $(,)?]) => {
        impl crate::generators::ink::Checked for $t {
            fn check(&self) -> Result<(), String> {
                let $p = self;
                let checks: Vec<(bool, &str)> = vec![$(($ok, $what)),*];
                if let Some((_, what)) = checks.into_iter().find(|(ok, _)| !ok) {
                    return Err(what.to_owned());
                }
                crate::generators::town::fits(&$p.slot, &$p.placed, &$p.hand, $reach)
            }
        }
    };
}

pub(crate) use checked;
