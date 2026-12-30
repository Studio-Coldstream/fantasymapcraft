//! `ink.landmark`: Parchment's landmarks, a castle, a tower, a ruin, a temple and a port's anchor, seen obliquely
//! (from the front, a little above) as the terrain is, the light from the upper left.
//!
//! **Towers** are the hand's one building piece: a body a little narrower at its top than at its
//! foot, crowned by battlements (two to four merlons), a pointed roof (the `cap` chance), or, in
//! a ruin, a broken edge falling to one side. A tower is round: its face away from the light is
//! the body right of a line a seeded way right of its middle, hatched from its right edge (a face,
//! never a moved copy; N53); a roof's right half is hatched too. One or two dark window slits.
//!
//! - **castle**: two towers joined by a battlemented curtain wall with a dark gate; with the
//!   `annex` chance a taller keep stands behind the wall between them.
//! - **tower**: one tall tower; with the `annex` chance a lower turret stands against one side.
//! - **ruin**: a broken tower and a broken stretch of wall beside it; with the `annex` chance a
//!   second, lower stump on the other side. Rubble (the hand's stipple) lies at the foot.
//! - **temple**: a colonnade (four to six columns) on two or three steps under a low pediment;
//!   the recess behind the columns and each column's right third are its faces in shade. With the
//!   `annex` chance a third step; with the `cap` chance a low dome in place of the pediment, its
//!   right half in shade.
//! - **port**: an anchor, the old charts' mark for a haven: a ring, a stock, a shank and two arms
//!   with flukes, its right half the face away from the light. With the `annex` chance the stock
//!   ends in knobs. A port has no roof.
//!
//! - `ground` (fill), or `paper` as `walls` says: every body; `settlement` (fill): roofs, the look's madder;
//! - `shade` (shade): the faces away from the light; `ink` (shade): hatching, cut to them;
//! - `ink` (ink): outlines, windows, the gate.
//!
//! Pieces are drawn back to front, each hiding those behind. The footprint is a band across the
//! base from the outermost feet; the anchor the middle of the box on the base.

use fantasymapcraft_base::Seed;
use fantasymapcraft_base::canon::canon_sin_cos;
use fantasymapcraft_geom::{BoolOp, GridPoint, MultiPolygon};
use fantasymapcraft_pack::{PartKind, Role, Symbol};
use serde::{Deserialize, Serialize};

use super::{Checked, Ctx, Finish, Piece, Placed, Walls, at, compose, finish, grid, outline, read, share, upper_left, weighted, within};
use crate::Error;
use crate::hand::hatch::hatch;
use crate::hand::pen::pen_line;
use crate::hand::ridge::ridgeline;
use crate::hand::stipple::stipple;
use crate::hand::{Hand, V, combine, pt, rect, region, union_all};
use crate::rng::Stream;

/// The generator's id.
pub const ID: &str = "ink.landmark";
/// The generator's version: what it draws for a seed and parameters changes only with it.
pub const VERSION: u32 = 1;

const ORDER: [(Role, PartKind); 5] = [
    (Role::Ground, PartKind::Fill),
    (Role::Settlement, PartKind::Fill),
    (Role::Shade, PartKind::Shade),
    (Role::Ink, PartKind::Shade),
    (Role::Ink, PartKind::Ink),
];

/// Which landmark.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Castle,
    Tower,
    Ruin,
    Temple,
    Port,
}

/// `ink.landmark`'s parameters (quanta of the box unless said).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Landmark {
    pub slot: String,
    pub placed: Placed,
    pub hand: Hand,
    pub kind: Kind,
    /// The landmark's width, as a share of the box's, from and to.
    pub width: [f64; 2],
    /// Its tallest tower's (a temple's) height above the base, as a share of the box's height
    /// above the base, from and to.
    pub height: [f64; 2],
    /// The chance that a tower wears a pointed roof rather than battlements (a temple: a dome
    /// rather than a pediment).
    pub cap: f64,
    /// The chance of the kind's extra piece (see the [module](self) docs).
    pub annex: f64,
    /// What fills its walls.
    #[serde(default, skip_serializing_if = "Walls::is_ground")]
    pub walls: Walls,
}

/// How tall a roof stands over its tower, as a share of the tower's width, and how far its eaves
/// reach past it.
pub(super) const ROOF: [f64; 2] = [0.9, 1.12];

impl Checked for Landmark {
    fn check(&self) -> Result<(), String> {
        self.placed.check(&self.slot)?;
        let [w, _] = self.placed.size.map(|s| s as f64);
        let base = self.placed.base_y as f64;
        let pen = self.hand.weight;
        // The widest landmark and its eaves inside the sides; the tallest, with a roof on its
        // widest roofed tower, inside the top.
        let widest = self.width[1] * w;
        let roofed = match self.kind {
            Kind::Castle => 0.32,
            Kind::Tower => 0.7,
            Kind::Ruin | Kind::Temple | Kind::Port => 0.0,
        };
        let checks = [
            (within(self.width, 0.2, 0.9) && widest * ROOF[1] / 2.0 + pen <= w / 2.0, "width"),
            (within(self.height, 0.2, 1.0) && self.height[1] * base + ROOF[0] * roofed * widest + pen <= base, "height"),
            (share(self.cap, 0.0, 1.0), "cap"),
            (share(self.annex, 0.0, 1.0), "annex"),
        ];
        match checks.into_iter().find(|(ok, _)| !ok) {
            Some((_, what)) => Err(what.to_owned()),
            None => upper_left(&self.hand),
        }
    }
}

pub(super) fn draw(params: &toml::Table, seed: Seed) -> Result<Symbol, Error> {
    generate(&read::<Landmark>(ID, params)?, seed)
}

/// How a tower ends at its top.
#[derive(Clone, Copy)]
pub(super) enum Top {
    Battlements,
    Roof,
    /// Broken, falling to the right (or the left) to this share of its height.
    Broken(f64, bool),
}

/// The landmark of `seed` under `p`.
pub fn generate(p: &Landmark, seed: Seed) -> Result<Symbol, Error> {
    let cx = Ctx { id: ID, seed };
    let hand = &p.hand;
    let mut rng = Stream::new(ID, seed);
    let [w, _] = p.placed.size.map(|s| s as f64);
    let base = p.placed.base_y as f64;
    let mid = w / 2.0;
    let width = rng.range(p.width[0], p.width[1]) * w;
    let height = rng.range(p.height[0], p.height[1]) * base;
    let (x0, x1) = (mid - width / 2.0, mid + width / 2.0);
    let annex = rng.unit() < p.annex;
    let top = |rng: &mut Stream| if rng.unit() < p.cap { Top::Roof } else { Top::Battlements };
    let mut pieces = Vec::new();
    match p.kind {
        Kind::Castle => {
            let tw = width * rng.range(0.2, 0.27);
            let wall = height * rng.range(0.45, 0.58);
            if annex {
                let kw = width * rng.range(0.24, 0.32);
                let kx = mid + rng.range(-0.12, 0.12) * width;
                let t = top(&mut rng);
                pieces.push(tower(cx, hand, &mut rng, [kx, base - height * 0.06], kw, height, t)?);
            }
            pieces.push(curtain(cx, hand, &mut rng, [x0 + tw / 2.0, x1 - tw / 2.0], base, wall * if annex { 1.0 } else { 1.1 })?);
            let (hl, hr) = (height * rng.range(0.72, 0.85), height * rng.range(0.72, 0.85));
            let (tl, tr) = (top(&mut rng), top(&mut rng));
            pieces.push(tower(cx, hand, &mut rng, [x0 + tw / 2.0, base], tw, if annex { hl } else { height.min(hl * 1.2) }, tl)?);
            pieces.push(tower(cx, hand, &mut rng, [x1 - tw / 2.0, base], tw, hr, tr)?);
        }
        Kind::Tower => {
            let tw = width * rng.range(0.55, 0.7);
            let tx = mid + rng.range(-0.08, 0.08) * width;
            let t = top(&mut rng);
            let main = tower(cx, hand, &mut rng, [tx, base], tw, height, t)?;
            if annex {
                let side = if rng.unit() < 0.5 { -1.0 } else { 1.0 };
                let aw = tw * rng.range(0.4, 0.55);
                let ax = (tx + side * (tw / 2.0 + aw * 0.15)).clamp(x0 + aw / 2.0, x1 - aw / 2.0);
                let t = top(&mut rng);
                pieces.push(main);
                let ah = height * rng.range(0.4, 0.55);
                pieces.push(tower(cx, hand, &mut rng, [ax, base], aw, ah, t)?);
            } else {
                pieces.push(main);
            }
        }
        Kind::Ruin => {
            let tw = width * rng.range(0.28, 0.36);
            let left = rng.unit() < 0.5;
            let tx = if left { x0 + tw / 2.0 } else { x1 - tw / 2.0 };
            let (wa, wb) = if left { (tx, x1) } else { (x0, tx) };
            if annex {
                let sx = if left { x1 - tw * 0.35 } else { x0 + tw * 0.35 };
                let (sh, low) = (height * rng.range(0.35, 0.5), rng.range(0.4, 0.7));
                pieces.push(tower(cx, hand, &mut rng, [sx, base], tw * 0.7, sh, Top::Broken(low, left))?);
            }
            let wh = height * rng.range(0.4, 0.55);
            pieces.push(broken_wall(cx, hand, &mut rng, [wa, wb], base, wh, left)?);
            let low = rng.range(0.5, 0.75);
            pieces.push(tower(cx, hand, &mut rng, [tx, base], tw, height, Top::Broken(low, !left))?);
            // Rubble at the foot.
            let foot = rect(at(x0, base - height * 0.07), at(x1, base)).map_err(|e| cx.hand(e))?;
            let dots = stipple(&weighted(hand, 0.9), &mut rng, &foot, 14).map_err(|e| cx.hand(e))?;
            pieces.push(Piece { body: MultiPolygon::empty(), layers: vec![(Role::Ink, PartKind::Ink, dots.region)] });
        }
        Kind::Temple => {
            let dome = rng.unit() < p.cap;
            pieces.push(temple(cx, hand, &mut rng, [x0, x1], [base, height], [annex, dome])?);
        }
        Kind::Port => pieces.push(anchor(cx, hand, &mut rng, [mid, base], [width, height], annex)?),
    }
    let parts = p.walls.fill(compose(cx, pieces, &ORDER)?);
    finish(cx, Finish { slot: &p.slot, placed: &p.placed, view: hand.view, feet: [grid(x0), grid(x1)], anchor_x: grid(mid) }, parts)
}

pub(super) fn ring_of(cx: Ctx, points: &[V]) -> Result<Vec<GridPoint>, Error> {
    points.iter().map(|&q| pt(q)).collect::<Result<Vec<_>, _>>().map_err(|e| cx.hand(e))
}

/// What of `body` lies right of `x`.
pub(super) fn right_of(cx: Ctx, body: &MultiPolygon, x: f64) -> Result<MultiPolygon, Error> {
    let Some(b) = body.bounds() else { return Ok(MultiPolygon::empty()) };
    let half = rect(GridPoint::new(grid(x), b.min().y - 1), GridPoint::new(b.max().x + 1, b.max().y + 1)).map_err(|e| cx.hand(e))?;
    combine(body, &half, BoolOp::Intersection).map_err(|e| cx.hand(e))
}

/// A battlemented top edge from `a` to `b` (left to right, level), `merlons` of them rising `rise`.
fn battlements(rng: &mut Stream, a: V, b: V, merlons: u32, rise: f64) -> Vec<V> {
    let n = 2 * merlons - 1;
    let mut out = Vec::new();
    for k in 0..n {
        let (s, e) = (f64::from(k) / f64::from(n), f64::from(k + 1) / f64::from(n));
        let y = a[1] - if k % 2 == 0 { rise * rng.range(0.85, 1.15) } else { 0.0 };
        out.push([a[0] + (b[0] - a[0]) * s, y]);
        out.push([a[0] + (b[0] - a[0]) * e, y]);
    }
    out
}

/// One tower standing on `foot` (its middle on the base), `w` wide and `h` tall (see the
/// [module](self) docs).
pub(super) fn tower(cx: Ctx, hand: &Hand, rng: &mut Stream, foot: V, w: f64, h: f64, top: Top) -> Result<Piece, Error> {
    let [x, base] = foot;
    let narrow = w / 2.0 * rng.range(0.9, 0.97);
    let (tl, tr) = ([x - narrow, base - h], [x + narrow, base - h]);
    let mut points = vec![[x - w / 2.0, base]];
    let mut roof = None;
    match top {
        Top::Battlements => {
            points.push(tl);
            let rise = w * rng.range(0.14, 0.2);
            points.extend(battlements(rng, tl, tr, if w > 1400.0 { 3 } else { 2 }, rise));
            points.push(tr);
        }
        Top::Roof => {
            points.extend([tl, tr]);
            let eave = narrow * ROOF[1];
            let apex = [x + rng.range(-0.04, 0.04) * w, base - h - ROOF[0] * w * rng.range(0.75, 1.0)];
            roof = Some([[x - eave, base - h + w * 0.04], apex, [x + eave, base - h + w * 0.04]]);
        }
        Top::Broken(low, falls_right) => {
            let (hi_y, lo_y) = (base - h, base - h * low);
            let (from, to) = if falls_right { (at(tl[0], hi_y), at(tr[0], lo_y)) } else { (at(tl[0], lo_y), at(tr[0], hi_y)) };
            let edge = ridgeline(rng, from, to, w * 0.18, 0.6, 3).map_err(|e| cx.hand(e))?;
            points.extend(edge.iter().map(|q| [q.x as f64, q.y as f64]));
        }
    }
    points.push([x + w / 2.0, base]);
    let walls = region(&[ring_of(cx, &points)?]).map_err(|e| cx.hand(e))?;
    let face = right_of(cx, &walls, x + w * rng.range(0.06, 0.18))?;
    let guide = ring_of(cx, &[[x + w / 2.0, base - h * 0.98], [x + w / 2.0, base - w * 0.1]])?;
    let strokes = hatch(hand, rng, &guide, [-1.0, 0.35], [w * 0.22, w * 0.4]).map_err(|e| cx.hand(e))?;
    let mut hatching = combine(&strokes.region, &face, BoolOp::Intersection).map_err(|e| cx.hand(e))?;
    let mut ink = vec![outline(cx, hand, rng, &walls)?];
    // One or two window slits, high on the lit side of the middle.
    for k in 0..if h > 2.5 * w { 2 } else { 1 } {
        let (sx, sy) = (x - w * rng.range(0.02, 0.14), base - h * (0.62 - 0.3 * f64::from(k)));
        ink.push(rect(at(sx - w * 0.05, sy - w * 0.14), at(sx + w * 0.05, sy + w * 0.14)).map_err(|e| cx.hand(e))?);
    }
    let mut body = walls.clone();
    let mut layers = vec![(Role::Ground, PartKind::Fill, walls), (Role::Shade, PartKind::Shade, face)];
    if let Some(r) = roof {
        let cone = region(&[ring_of(cx, &r)?]).map_err(|e| cx.hand(e))?;
        let side = right_of(cx, &cone, r[1][0])?;
        let guide = ring_of(cx, &[r[1], r[2]])?;
        let strokes = hatch(hand, rng, &guide, [-0.5, 1.0], [w * 0.12, w * 0.25]).map_err(|e| cx.hand(e))?;
        hatching =
            combine(&hatching, &combine(&strokes.region, &side, BoolOp::Intersection).map_err(|e| cx.hand(e))?, BoolOp::Union).map_err(|e| cx.hand(e))?;
        ink.push(outline(cx, hand, rng, &cone)?);
        body = combine(&body, &cone, BoolOp::Union).map_err(|e| cx.hand(e))?;
        layers.push((Role::Settlement, PartKind::Fill, cone));
    }
    layers.push((Role::Ink, PartKind::Shade, hatching));
    layers.push((Role::Ink, PartKind::Ink, union_all(ink).map_err(|e| cx.hand(e))?));
    Ok(Piece { body, layers })
}

/// A curtain wall from `span[0]` to `span[1]`, `h` tall, battlemented, with a dark gate.
pub(super) fn curtain(cx: Ctx, hand: &Hand, rng: &mut Stream, span: [f64; 2], base: f64, h: f64) -> Result<Piece, Error> {
    let [a, b] = span;
    let mut points = vec![[a, base], [a, base - h]];
    let merlons = (((b - a) / (h * 0.45)).floor() as u32).clamp(2, 7);
    let rise = h * rng.range(0.14, 0.2);
    points.extend(battlements(rng, [a, base - h], [b, base - h], merlons, rise));
    points.extend([[b, base - h], [b, base]]);
    let walls = region(&[ring_of(cx, &points)?]).map_err(|e| cx.hand(e))?;
    let gx = (a + b) / 2.0 + rng.range(-0.1, 0.1) * (b - a);
    let gate = arch(cx, [gx, base], h * rng.range(0.22, 0.3), h * rng.range(0.48, 0.6))?;
    let ink = union_all([outline(cx, hand, rng, &walls)?, gate]).map_err(|e| cx.hand(e))?;
    Ok(Piece { body: walls.clone(), layers: vec![(Role::Ground, PartKind::Fill, walls), (Role::Ink, PartKind::Ink, ink)] })
}

/// A broken stretch of wall from `span[0]` to `span[1]`, at most `h` tall, its top falling away
/// from the tower it leans on, with an empty arch.
fn broken_wall(cx: Ctx, hand: &Hand, rng: &mut Stream, span: [f64; 2], base: f64, h: f64, from_left: bool) -> Result<Piece, Error> {
    let [a, b] = span;
    let (ya, yb) = if from_left { (base - h, base - h * rng.range(0.15, 0.35)) } else { (base - h * rng.range(0.15, 0.35), base - h) };
    let edge = ridgeline(rng, at(a, ya), at(b, yb), h * 0.22, 0.6, 4).map_err(|e| cx.hand(e))?;
    let mut points = vec![at(a, base)];
    points.extend(edge);
    points.push(at(b, base));
    let walls = region(&[points]).map_err(|e| cx.hand(e))?;
    let ax = a + (b - a) * rng.range(0.35, 0.6);
    let hole = arch(cx, [ax, base - h * 0.08], h * rng.range(0.12, 0.18), h * rng.range(0.35, 0.45))?;
    let ink = union_all([outline(cx, hand, rng, &walls)?, combine(&hole, &walls, BoolOp::Intersection).map_err(|e| cx.hand(e))?]).map_err(|e| cx.hand(e))?;
    Ok(Piece { body: walls.clone(), layers: vec![(Role::Ground, PartKind::Fill, walls), (Role::Ink, PartKind::Ink, ink)] })
}

/// An arch standing on `foot`, `half` wide each side and `h` tall, round at its top.
fn arch(cx: Ctx, foot: V, half: f64, h: f64) -> Result<MultiPolygon, Error> {
    let [x, base] = foot;
    let mut points = vec![[x + half, base], [x + half, base - h + half]];
    for k in 1..12 {
        let (s, c) = canon_sin_cos(f64::from(k) / 24.0);
        points.push([x + half * c, base - h + half - half * s]);
    }
    points.extend([[x - half, base - h + half], [x - half, base]]);
    region(&[ring_of(cx, &points)?]).map_err(|e| cx.hand(e))
}

/// A temple from `span[0]` to `span[1]`, `h` tall (see the [module](self) docs).
fn temple(cx: Ctx, hand: &Hand, rng: &mut Stream, span: [f64; 2], [base, h]: [f64; 2], [third, dome]: [bool; 2]) -> Result<Piece, Error> {
    let [a, b] = span;
    let width = b - a;
    let step = h * rng.range(0.06, 0.08);
    let steps = if third { 3 } else { 2 };
    let mut regions = Vec::new();
    let mut y = base;
    for k in 0..steps {
        let inset = width * 0.035 * f64::from(k);
        regions.push(rect(at(a + inset, y - step), at(b - inset, y)).map_err(|e| cx.hand(e))?);
        y -= step;
    }
    let inset = width * 0.035 * f64::from(steps) + width * 0.02;
    let (ca, cb) = (a + inset, b - inset);
    let pediment = h * rng.range(0.15, 0.3);
    let beam = h * rng.range(0.1, 0.13);
    let column_top = base - h + pediment + beam;
    let n: u32 = 4 + (rng.next_u64() % 3) as u32;
    let cw = (cb - ca) / (f64::from(n) * 1.9);
    let recess = rect(at(ca + cw * 0.3, column_top), at(cb - cw * 0.3, y)).map_err(|e| cx.hand(e))?;
    let mut columns = Vec::new();
    let mut lit = Vec::new();
    for k in 0..n {
        let cxk = ca + cw / 2.0 + (cb - ca - cw) * f64::from(k) / f64::from(n - 1);
        let column = rect(at(cxk - cw / 2.0, column_top), at(cxk + cw / 2.0, y)).map_err(|e| cx.hand(e))?;
        lit.push(rect(at(cxk - cw / 2.0, column_top), at(cxk + cw / 6.0, y)).map_err(|e| cx.hand(e))?);
        columns.push(column);
    }
    let columns = union_all(columns).map_err(|e| cx.hand(e))?;
    let lit = union_all(lit).map_err(|e| cx.hand(e))?;
    regions.push(rect(at(ca - cw * 0.3, column_top - beam), at(cb + cw * 0.3, column_top)).map_err(|e| cx.hand(e))?);
    let middle = (ca + cb) / 2.0 + rng.range(-0.02, 0.02) * width;
    let mut roof_shade = MultiPolygon::empty();
    if dome {
        // A low dome on the beam, as wide as most of the colonnade and as tall as the pediment.
        let half = (cb - ca) * rng.range(0.3, 0.42);
        let mut points: Vec<V> = (0..=16)
            .map(|k| {
                let (s, c) = canon_sin_cos(f64::from(k) / 32.0);
                [middle + half * c, column_top - beam - pediment * s]
            })
            .collect();
        points.push([middle - half, column_top - beam + 1.0]);
        points.push([middle + half, column_top - beam + 1.0]);
        let cupola = region(&[ring_of(cx, &points)?]).map_err(|e| cx.hand(e))?;
        roof_shade = right_of(cx, &cupola, middle + half * 0.15)?;
        regions.push(cupola);
    } else {
        let gable = [[ca - cw * 0.45, column_top - beam], [middle, base - h], [cb + cw * 0.45, column_top - beam]];
        regions.push(region(&[ring_of(cx, &gable)?]).map_err(|e| cx.hand(e))?);
    }
    let solid = union_all(regions).map_err(|e| cx.hand(e))?;
    let body = union_all([solid.clone(), recess.clone()]).map_err(|e| cx.hand(e))?;
    // The recess in shade, less the lit part of each column; the columns' right thirds with it.
    let shade = combine(&recess, &lit, BoolOp::Difference).map_err(|e| cx.hand(e))?;
    let shade = combine(&shade, &roof_shade, BoolOp::Union).map_err(|e| cx.hand(e))?;
    let mut ink = vec![outline(cx, hand, rng, &body)?];
    for polygon in columns.polygons() {
        let mut path = polygon.outer().points().to_vec();
        path.extend(path.first().copied());
        ink.push(pen_line(&weighted(hand, 0.45), rng, &path).map_err(|e| cx.hand(e))?);
    }
    let lines = union_all(ink).map_err(|e| cx.hand(e))?;
    Ok(Piece {
        body: body.clone(),
        layers: vec![(Role::Ground, PartKind::Fill, body), (Role::Shade, PartKind::Shade, shade), (Role::Ink, PartKind::Ink, lines)],
    })
}

/// A polygon of `n` points round a circle of `r` about `c`.
fn circle(c: V, r: f64, n: u32) -> Vec<V> {
    (0..n)
        .map(|k| {
            let (s, co) = canon_sin_cos(f64::from(k) / f64::from(n));
            [c[0] + r * co, c[1] + r * s]
        })
        .collect()
}

/// A port's anchor, `width` across its arms and `h` tall, its crown on the base (see the
/// [module](self) docs).
fn anchor(cx: Ctx, hand: &Hand, rng: &mut Stream, foot: V, [width, h]: [f64; 2], knobs: bool) -> Result<Piece, Error> {
    let [mid, base] = foot;
    let t = h * rng.range(0.07, 0.085);
    let r = h * rng.range(0.075, 0.1);
    let top = base - h;
    let lean = rng.range(-0.04, 0.04) * h;
    let shape = |points: &[V]| -> Result<MultiPolygon, Error> { region(&[ring_of(cx, points)?]).map_err(|e| cx.hand(e)) };
    let mut parts = Vec::new();
    // The ring, a band round its eye.
    let eye = [mid + lean, top + r + t / 2.0];
    parts.push(
        combine(&shape(&circle(eye, r + t / 2.0, 32))?, &shape(&circle(eye, (r - t / 2.0).max(t * 0.3), 32))?, BoolOp::Difference).map_err(|e| cx.hand(e))?,
    );
    // The shank, from under the ring to the crown, a little heavier below.
    let bottom = base - t * 0.4;
    let neck = top + 2.0 * r + t * 0.6;
    parts.push(shape(&[[mid + lean - t / 2.0, neck - t], [mid + lean + t / 2.0, neck - t], [mid + t * 0.65, bottom], [mid - t * 0.65, bottom]])?);
    // The stock across it, below the ring.
    let ys = neck + t * rng.range(0.6, 1.2);
    let reach = width * rng.range(0.26, 0.36);
    let at_shank = |y: f64| mid + lean * (bottom - y) / (bottom - neck);
    let xs = at_shank(ys);
    parts.push(shape(&[[xs - reach, ys - t * 0.45], [xs + reach, ys - t * 0.45], [xs + reach, ys + t * 0.45], [xs - reach, ys + t * 0.45]])?);
    if knobs {
        parts.push(shape(&circle([xs - reach, ys], t * 0.75, 16))?);
        parts.push(shape(&circle([xs + reach, ys], t * 0.75, 16))?);
    }
    // The arms: an arc below the crown's centre, from tip to tip, each tip a fluke.
    let s = rng.range(0.12, 0.19);
    let (sin_s, cos_s) = canon_sin_cos(s);
    let radius = width * rng.range(0.34, 0.38) / sin_s.max(0.1);
    let centre = [mid, bottom - radius];
    let n = 24;
    let arc = |rr: f64| -> Vec<V> {
        (0..=n)
            .map(|k| {
                let (si, co) = canon_sin_cos(0.25 - s + 2.0 * s * f64::from(k) / f64::from(n));
                [centre[0] + rr * co, centre[1] + rr * si]
            })
            .collect()
    };
    let mut band = arc(radius + t / 2.0);
    band.extend(arc(radius - t / 2.0).into_iter().rev());
    parts.push(shape(&band)?);
    let fluke = t * rng.range(1.5, 1.9);
    for side in [-1.0, 1.0] {
        // The tip, the way out along the arc (up and outward), and the radius there.
        let tip = [centre[0] + side * radius * sin_s, centre[1] + radius * cos_s];
        let out = [side * cos_s, -sin_s];
        let across = [side * sin_s, cos_s];
        let point = [tip[0] + out[0] * fluke * 1.1, tip[1] + out[1] * fluke * 1.1];
        let wide = fluke * 0.5;
        parts.push(shape(&[
            [tip[0] - across[0] * wide - out[0] * t, tip[1] - across[1] * wide - out[1] * t],
            point,
            [tip[0] + across[0] * wide - out[0] * t, tip[1] + across[1] * wide - out[1] * t],
        ])?);
    }
    let body = union_all(parts).map_err(|e| cx.hand(e))?;
    let face = right_of(cx, &body, mid + t * 0.1)?;
    let ink = outline(cx, &weighted(hand, 0.7), rng, &body)?;
    // The ring's eye has its own edge.
    let eye_edge = pen_line(
        &weighted(hand, 0.5),
        rng,
        &ring_of(cx, &{
            let mut c = circle(eye, (r - t / 2.0).max(t * 0.3), 32);
            c.extend(c.first().copied());
            c
        })?,
    )
    .map_err(|e| cx.hand(e))?;
    let ink = combine(&ink, &eye_edge, BoolOp::Union).map_err(|e| cx.hand(e))?;
    Ok(Piece { body: body.clone(), layers: vec![(Role::Ground, PartKind::Fill, body), (Role::Shade, PartKind::Shade, face), (Role::Ink, PartKind::Ink, ink)] })
}
