//! `pencil.landmark`: the Pencil theme's landmarks, seen obliquely, the light from the upper left
//! (plan 09 §5, "Castles and landmarks"), by `kind`:
//!
//! - `castle`: a keep and two or three towers of different heights, crenellated, on a low mound,
//!   a dark doorway pressed into the keep, a flag on the tallest tower; the right faces smudged and
//!   hatched ([`super::place::block`]) and a cast shadow smudged on the mound to the right;
//! - `cave`: a hillside dome with a dark arch pressed into it, a few ticks down its shaded flank;
//! - `ruin`: a broken tower stub and two or three wall stubs, their tops jagged, a few fallen
//!   stones at their feet;
//! - `tower`: one tall tower on a small mound, its head wider than its shaft, crenellated or under a
//!   pointed roof; a door and a slit or two pressed in; now and then a house at its foot;
//! - `temple`: a colonnade on its steps under a low gable, the dark between the columns pressed in;
//! - `port`: an anchor, the old charts' mark for a haven, its side away from the light in shade, a
//!   few strokes of water at its foot.
//!
//! The footprint is a band across the base from the drawing's ends; the anchor is the middle.

use fantasymapcraft_base::Seed;
use fantasymapcraft_geom::{BoolOp, GridPoint, MultiPolygon};
use fantasymapcraft_pack::{PartKind, Role, Symbol};
use serde::{Deserialize, Serialize};

use super::super::ink::{Checked, Ctx, Finish, Placed, Walls, finish, grid, outline, within};
use super::place::{Block, RISE, battlements, block, boxed, circle, doorway, fitted, nothing, spire, whole};
use super::{ACCENT, CONSTRUCTION, ORDER, Piece, Touch, checked, closed, compose, hand_err, params, shifted, smudge, stroke};
use crate::Error;
use crate::hand::hatch::hatch;
use crate::hand::pen::pen_line;
use crate::hand::ridge::ridgeline;
use crate::hand::{Hand, V, combine, pt, union_all};
use crate::rng::Stream;

/// The generator's id.
pub const ID: &str = "pencil.landmark";
/// The generator's version.
pub const VERSION: u32 = 1;

/// A landmark's kind.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Castle,
    Cave,
    Ruin,
    Tower,
    Temple,
    Port,
}

/// `pencil.landmark`'s parameters (shares of the box unless said).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Params {
    pub slot: String,
    pub placed: Placed,
    pub hand: Hand,
    pub touch: Touch,
    pub kind: Kind,
    /// The mound's or hillside's half-width, as a share of the box's width, from and to.
    pub mound: [f64; 2],
    /// The tallest building's height, as a share of the box's height, from and to.
    pub height: [f64; 2],
    /// What fills its walls.
    #[serde(default, skip_serializing_if = "Walls::is_ground")]
    pub walls: Walls,
    /// How the mound under a castle, a ruin or a lone tower is drawn.
    #[serde(default, skip_serializing_if = "Mound::is_filled")]
    pub rise: Mound,
}

/// How a mound is drawn.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Mound {
    /// A dome filled with the land's colour under one line: what each had before it could be said.
    #[default]
    Filled,
    /// Its line and the shadow that falls on it, with no fill and no second line that a look rubs out in the paper's colour: nothing
    /// of it is pale on ground of another colour (D302).
    Open,
}

impl Mound {
    fn is_filled(&self) -> bool {
        *self == Mound::Filled
    }
}

impl Checked for Params {
    fn check(&self) -> Result<(), String> {
        self.placed.check(&self.slot)?;
        let [w, h] = self.placed.size.map(|s| s as f64);
        let margin = 3.0 * self.hand.weight;
        // The mound and its cast shadow (0.3 of it to the right) stay inside the sides; the
        // tallest tower with its mound (0.3 of the half-width) and flag (0.25 of its height) inside the top.
        let checks = [
            (within(self.mound, 0.1, 0.45) && self.mound[1] * w * 1.3 + margin <= w / 2.0, "mound"),
            (within(self.height, 0.1, 0.9) && self.height[1] * h * 1.25 + 0.3 * self.mound[1] * w + margin <= self.placed.base_y as f64, "height"),
        ];
        match checks.into_iter().find(|(ok, _)| !ok) {
            Some((_, what)) => Err(what.to_owned()),
            None => checked(&self.hand, &self.touch),
        }
    }
}

pub(super) fn draw(table: &toml::Table, seed: Seed) -> Result<Symbol, Error> {
    landmark(&params::<Params>(ID, table)?, seed)
}

/// A low dome from `x0` to `x1` on `base`, `rise` tall at its crest, as its outline points.
fn dome(x0: f64, x1: f64, base: f64, rise: f64) -> Vec<V> {
    (0..=24)
        .map(|i| {
            let u = -1.0 + 2.0 * f64::from(i) / 24.0;
            [x0 + (x1 - x0) * (u + 1.0) / 2.0, base - rise * (1.0 - u * u).max(0.0).sqrt()]
        })
        .collect()
}

/// The mound `hill` (its crest line `arc`) under buildings that cover `standing`: their cast shadow,
/// what of them falls on it when moved by `cast`, smudged right of them.
fn mound(cx: Ctx, p: &Params, rng: &mut Stream, hill: &MultiPolygon, arc: &[GridPoint], standing: &MultiPolygon, cast: V) -> Result<Piece, Error> {
    let e = hand_err(cx);
    let (hand, touch) = (&p.hand, &p.touch);
    let fallen = combine(&shifted(standing, cast).map_err(&e)?, hill, BoolOp::Intersection).map_err(&e)?;
    let bands = smudge(hand, rng, touch, &combine(&fallen, standing, BoolOp::Difference).map_err(&e)?).map_err(&e)?;
    let line = pen_line(hand, rng, arc).map_err(&e)?;
    let restated = super::restate(hand, rng, touch, &arc[arc.len() / 2..]).map_err(&e)?.unwrap_or_else(MultiPolygon::empty);
    Ok(Piece {
        body: hill.clone(),
        layers: vec![((Role::Ground, PartKind::Fill, 0), hill.clone()), ((Role::Ink, PartKind::Ink, 0), line), (CONSTRUCTION, restated)],
    }
    .smudged(bands))
}

/// The mound `under` as `p` draws it: open, it has no fill (nor, once all is drawn, its second line).
fn risen(p: &Params, mut under: Piece) -> Piece {
    if p.rise == Mound::Open {
        under.layers.retain(|(key, _)| *key != (Role::Ground, PartKind::Fill, 0));
        under.body = nothing();
    }
    under
}

/// A lone tower on its mound (see the [module](self) docs), standing on `foot`, `tall` to the top of
/// its head or its roof, the mound `half` wide each side.
fn tower(cx: Ctx, p: &Params, rng: &mut Stream, foot: V, half: f64, tall: f64) -> Result<Vec<Piece>, Error> {
    let e = hand_err(cx);
    let (hand, touch) = (&p.hand, &p.touch);
    let w = half * rng.range(0.54, 0.66);
    let head_h = tall * rng.range(0.16, 0.2);
    let roofed = rng.unit() < 0.35;
    let point = if roofed { tall * rng.range(0.28, 0.34) } else { 0.0 };
    let shaft = Block { x: foot[0] - w * 0.65, base: foot[1], w, h: tall - point - head_h, d: w * 0.42, roof: 0.0, crenels: 0 };
    let out = w * rng.range(0.13, 0.18);
    let head = Block { x: shaft.x - out, base: shaft.base - shaft.h + 0.12 * w, w: w + 2.0 * out, h: head_h, d: shaft.d + out, roof: 0.0, crenels: 0 };
    let mut pieces = vec![block(cx, hand, rng, &fitted(touch, shaft.d, shaft.h), shaft)?, boxed(cx, hand, rng, touch, head, false)?];
    if roofed {
        pieces.push(spire(cx, hand, rng, touch, head, 0.12 * w, point)?);
    } else {
        pieces.extend(battlements(cx, hand, rng, touch, head, 3, 1.2 * hand.weight)?);
    }
    if rng.unit() < 0.3 {
        // Now and then a house at its foot.
        let hw = w * rng.range(0.75, 0.95);
        let b = Block { x: shaft.x + w * 1.15, base: foot[1] + 0.1 * w, w: hw, h: hw * 0.7, d: hw * 0.45, roof: hw * 0.5, crenels: 0 };
        pieces.push(block(cx, hand, rng, touch, b)?);
    }
    // The door and one or two slits, pressed in.
    let mut dark = vec![doorway(cx, [shaft.x + w * 0.5, shaft.base], w * rng.range(0.34, 0.42))?];
    for k in 0..if rng.unit() < 0.5 { 2 } else { 1 } {
        let (x, y) = (shaft.x + w * rng.range(0.42, 0.58), shaft.base - shaft.h * (0.74 - 0.26 * f64::from(k)));
        dark.push(stroke(hand, rng, [x, y - 0.18 * w], [x, y + 0.18 * w], 0.7).map_err(&e)?);
    }
    pieces.push(Piece { body: nothing(), layers: vec![(ACCENT, union_all(dark).map_err(&e)?)] });
    Ok(pieces)
}

/// A temple (see the [module](self) docs) `2 half` wide over its steps, its side with them, `tall`
/// to its gable's point.
fn temple(cx: Ctx, p: &Params, rng: &mut Stream, foot: V, half: f64, tall: f64) -> Result<Vec<Piece>, Error> {
    let e = hand_err(cx);
    let (hand, touch) = (&p.hand, &p.touch);
    let deep = half * rng.range(0.4, 0.75);
    let x = foot[0] - half;
    let step = tall * rng.range(0.1, 0.13);
    let mut at = Block { x, base: foot[1], w: 2.0 * half - deep, h: step, d: deep, roof: 0.0, crenels: 0 };
    let inset = at.w * 0.06;
    let mut pieces = vec![block(cx, hand, rng, touch, at)?];
    let up = |b: Block, h: f64| Block { x: b.x + inset, base: b.base - b.h - 0.25 * inset, w: b.w - 2.0 * inset, h, d: b.d * 0.92, roof: 0.0, crenels: 0 };
    if rng.unit() < 0.5 {
        at = up(at, step);
        pieces.push(boxed(cx, hand, rng, touch, at, false)?);
    }
    let gable = tall * rng.range(0.24, 0.38);
    let beam = tall * 0.12;
    let mut cella = up(at, 0.0);
    cella.h = tall - (foot[1] - cella.base) - gable - beam;
    pieces.push(boxed(cx, hand, rng, &fitted(touch, cella.d, cella.h), cella, false)?);
    // The dark between the columns.
    let gaps = 3 + (rng.next_u64() % 2) as u32;
    let pitch = cella.w / f64::from(gaps);
    let dark = (0..gaps)
        .map(|k| {
            let x = cella.x + pitch * (f64::from(k) + 0.5 + rng.range(-0.04, 0.04));
            let (half, y, top) = (pitch * rng.range(0.19, 0.23), cella.base - 0.4 * hand.weight, cella.base - cella.h);
            closed(cx, &[[x - half, y], [x - half, top], [x + half, top], [x + half, y]])
        })
        .collect::<Result<Vec<_>, _>>()?;
    pieces.push(Piece { body: nothing(), layers: vec![(ACCENT, union_all(dark).map_err(&e)?)] });
    // The beam and the gable over it, its edges drawn in.
    let eave = inset * 0.9;
    let roof = Block { x: cella.x - eave, base: cella.base - cella.h, w: cella.w + 2.0 * eave, h: beam, d: cella.d + eave, roof: gable, crenels: 0 };
    pieces.push(boxed(cx, hand, rng, touch, roof, false)?);
    let (l, r, y) = (roof.x, roof.x + roof.w, roof.base - roof.h);
    let apex = [(l + r) / 2.0, y - gable];
    let edges = [stroke(hand, rng, [l, y], [r, y], 0.6).map_err(&e)?, stroke(hand, rng, apex, [r, y], 0.8).map_err(&e)?];
    let slope = closed(cx, &[apex, [r, y], [r + roof.d, y - roof.d * RISE], [apex[0] + roof.d, apex[1] - roof.d * RISE]])?;
    let bands = smudge(hand, rng, &Touch { bands: touch.bands.map(|n| n.div_ceil(2) + 1), ..touch.clone() }, &slope).map_err(&e)?;
    let ridge = [pt(apex).map_err(&e)?, pt([apex[0] + roof.d, apex[1] - roof.d * RISE]).map_err(&e)?];
    let fall = [r - apex[0], gable];
    let run = crate::hand::length(fall);
    let strokes = hatch(hand, rng, &ridge, fall, [0.35 * run, 0.7 * run]).map_err(&e)?;
    let mut layers = vec![
        ((Role::Ink, PartKind::Shade, 0), combine(&strokes.region, &slope, BoolOp::Intersection).map_err(&e)?),
        ((Role::Ink, PartKind::Ink, 0), union_all(edges).map_err(&e)?),
    ];
    // The gable's lit edge as first sketched.
    if let Some(line) = super::restate(hand, rng, touch, &[pt([l, y]).map_err(&e)?, ridge[0]]).map_err(&e)? {
        layers.push((CONSTRUCTION, line));
    }
    pieces.push(Piece { body: nothing(), layers }.smudged(bands));
    Ok(pieces)
}

/// A port's anchor (see the [module](self) docs), its crown on `foot`, its arms `half` wide each
/// side, `tall` to the top of its ring.
fn anchor(cx: Ctx, p: &Params, rng: &mut Stream, foot: V, half: f64, tall: f64) -> Result<Vec<Piece>, Error> {
    let e = hand_err(cx);
    let (hand, touch) = (&p.hand, &p.touch);
    let t = tall * rng.range(0.13, 0.15);
    let [mid, base] = foot;
    let r = tall * rng.range(0.125, 0.145);
    let top = base - tall;
    let disc = |c: V, radius: f64| closed(cx, &(0..24).map(|i| circle(c, radius, f64::from(i) / 24.0)).collect::<Vec<_>>());
    let eye = [mid, top + r];
    let neck = top + 2.0 * r - 0.2 * t;
    let mut parts = vec![closed(cx, &[[mid - 0.42 * t, neck], [mid + 0.42 * t, neck], [mid + 0.6 * t, base - 0.3 * t], [mid - 0.6 * t, base - 0.3 * t]])?];
    // The stock.
    let (sy, reach) = (neck + 0.9 * t, half * rng.range(0.55, 0.68));
    let tilt = rng.range(-0.1, 0.1) * t;
    parts.push(closed(
        cx,
        &[[mid - reach, sy - 0.36 * t + tilt], [mid + reach, sy - 0.36 * t - tilt], [mid + reach, sy + 0.36 * t - tilt], [mid - reach, sy + 0.36 * t + tilt]],
    )?);
    // The arms: a crescent from tip to tip, thickest at the crown, a fluke at each tip.
    let drop = tall * rng.range(0.34, 0.4);
    let curve = |u: f64, up: f64| [mid + u * half * 0.86, base - drop * u * u - up];
    let mut arms: Vec<V> = (0..=16).map(|i| curve(-1.0 + f64::from(i) / 8.0, 0.0)).collect();
    arms.extend((0..=16).rev().map(|i| {
        let u = -1.0 + f64::from(i) / 8.0;
        curve(u, t * (1.0 - 0.35 * u * u))
    }));
    parts.push(closed(cx, &arms)?);
    for s in [-1.0, 1.0] {
        let tip = curve(s, 0.0);
        parts.push(closed(
            cx,
            &[[tip[0] + s * 0.5 * t, tip[1] - 1.3 * t], [tip[0] - s * 1.35 * t, tip[1] - 0.75 * t], [tip[0] + s * 0.3 * t, tip[1] + 0.5 * t]],
        )?);
    }
    let solid = union_all(parts).map_err(&e)?;
    let ring_band = combine(&disc(eye, r)?, &disc(eye, r - 0.4 * t)?, BoolOp::Difference).map_err(&e)?;
    let body = combine(&solid, &ring_band, BoolOp::Union).map_err(&e)?;
    let right = closed(cx, &[[mid + 0.05 * t, top - t], [mid + 2.0 * half, top - t], [mid + 2.0 * half, base + t], [mid + 0.05 * t, base + t]])?;
    let face = combine(&body, &right, BoolOp::Intersection).map_err(&e)?;
    let bands = smudge(hand, rng, &fitted(touch, 0.7 * t, tall), &face).map_err(&e)?;
    let pen = Hand { weight: hand.weight * 0.75, taper: 0.15, ..hand.clone() };
    let lines = [outline(cx, &pen, rng, &body)?, outline(cx, &Hand { weight: hand.weight * 0.5, ..pen }, rng, &disc(eye, r - 0.4 * t)?)?];
    let mut water = Vec::new();
    for s in [-1.0, 1.0] {
        let x = mid + s * half * rng.range(0.6, 0.75);
        let l = half * rng.range(0.22, 0.32);
        water.push(stroke(hand, rng, [x - l, base], [x + l, base], 0.6).map_err(&e)?);
    }
    // The arms' curve as first sketched.
    let sweep: Vec<GridPoint> = arms[..=16].iter().map(|&q| pt(q)).collect::<Result<_, _>>().map_err(&e)?;
    let sketched = super::restate(hand, rng, touch, &sweep).map_err(&e)?.unwrap_or_else(MultiPolygon::empty);
    Ok(vec![
        Piece {
            body: body.clone(),
            layers: vec![
                ((Role::Ground, PartKind::Fill, 0), body),
                (CONSTRUCTION, sketched),
                ((Role::Ink, PartKind::Shade, 0), union_all(water).map_err(&e)?),
                ((Role::Ink, PartKind::Ink, 0), union_all(lines).map_err(&e)?),
            ],
        }
        .smudged(bands),
    ])
}

/// The landmark of `seed` under `p`.
pub fn landmark(p: &Params, seed: Seed) -> Result<Symbol, Error> {
    super::valid(ID, p)?;
    let cx = Ctx { id: ID, seed };
    let e = hand_err(cx);
    let hand = &p.hand;
    let mut rng = Stream::new(ID, seed);
    let [w, h] = p.placed.size.map(|s| s as f64);
    let base = p.placed.base_y as f64;
    let mid = w / 2.0 + rng.range(-0.03, 0.03) * w;
    let half = w * rng.range(p.mound[0], p.mound[1]);
    let tallest = h * rng.range(p.height[0], p.height[1]);
    let rise = half * rng.range(0.2, 0.32);
    let outline_pts = dome(mid - half, mid + half, base, rise);
    let hill = closed(cx, &outline_pts)?;
    let arc: Vec<_> = outline_pts[1..outline_pts.len() - 1].iter().map(|&q| pt(q)).collect::<Result<_, _>>().map_err(&e)?;
    let mut pieces = Vec::new();
    match p.kind {
        Kind::Castle => {
            let top = base - rise;
            let kw = half * rng.range(0.6, 0.75);
            let keep = Block { x: mid - kw / 2.0, base: top + 0.2 * rise, w: kw, h: tallest * rng.range(0.5, 0.7), d: kw * 0.35, roof: 0.0, crenels: 3 };
            let tw = kw * rng.range(0.32, 0.42);
            let towers = 2 + (rng.next_u64() % 2) as usize;
            let mut blocks = vec![keep];
            for i in 0..towers {
                let x = match i {
                    0 => keep.x - tw * 0.7,
                    1 => keep.x + kw - tw * 0.3,
                    _ => keep.x + kw * 0.5 - tw / 2.0,
                };
                let lift = if i == 2 { 0.25 * rise } else { 0.0 };
                let th = if i == 0 { tallest } else { tallest * rng.range(0.7, 0.9) };
                blocks.push(Block { x, base: top + 0.35 * rise - lift, w: tw, h: th, d: tw * 0.4, roof: 0.0, crenels: 2 });
            }
            // Back (higher base) first, so front towers hide the keep's feet.
            blocks.sort_by(|a, b| a.base.total_cmp(&b.base));
            let mut built = Vec::new();
            for b in &blocks {
                let piece = block(cx, hand, &mut rng, &p.touch, *b)?;
                built.push(piece);
            }
            let towers_only = union_all(built.iter().map(|b| b.body.clone())).map_err(&e)?;
            let under = mound(cx, p, &mut rng, &hill, &arc, &towers_only, [0.3 * half, 0.25 * rise])?;
            pieces.push(risen(p, under));
            pieces.extend(built);
            // The gate, pressed dark into the keep's foot; the flag on the tallest tower.
            let gate_w = kw * rng.range(0.18, 0.26);
            let gate = doorway(cx, [keep.x + kw / 2.0, keep.base], gate_w)?;
            let high = blocks.iter().fold(blocks[0], |a, b| if b.base - b.h < a.base - a.h { *b } else { a });
            let pole = [high.x + high.w * 0.5, high.base - high.h];
            let flag_h = tallest * rng.range(0.18, 0.24);
            let staff = stroke(hand, &mut rng, pole, [pole[0], pole[1] - flag_h], 0.6).map_err(&e)?;
            let cloth = closed(cx, &[[pole[0], pole[1] - flag_h], [pole[0] + flag_h * 0.8, pole[1] - flag_h * 0.8], [pole[0], pole[1] - flag_h * 0.55]])?;
            pieces.push(Piece { body: nothing(), layers: vec![((Role::Ink, PartKind::Ink, 0), union_all([staff, cloth]).map_err(&e)?), (ACCENT, gate)] });
        }
        Kind::Cave => {
            let tall_dome = dome(mid - half, mid + half, base, tallest.max(rise));
            let hillside = closed(cx, &tall_dome)?;
            let side_arc: Vec<_> = tall_dome[1..tall_dome.len() - 1].iter().map(|&q| pt(q)).collect::<Result<_, _>>().map_err(&e)?;
            let crest = [mid, base - tallest.max(rise)];
            let right_half =
                closed(cx, &[[crest[0] + 0.1 * half, crest[1]], [mid + 2.0 * half, crest[1]], [mid + 2.0 * half, base], [crest[0] + 0.35 * half, base]])?;
            let face = combine(&hillside, &right_half, BoolOp::Intersection).map_err(&e)?;
            let bands = smudge(hand, &mut rng, &p.touch, &face).map_err(&e)?;
            let mouth_w = half * rng.range(0.3, 0.45);
            let mx = mid - rng.range(0.0, 0.25) * half;
            let mut mouth: Vec<V> = vec![[mx - mouth_w / 2.0, base]];
            mouth.extend((0..=10).map(|i| {
                let q = circle([mx, base], mouth_w / 2.0, 0.5 + 0.5 * f64::from(i) / 10.0);
                [q[0], base - (base - q[1]) * rng.range(1.3, 1.5)]
            }));
            mouth.push([mx + mouth_w / 2.0, base]);
            let mouth = closed(cx, &mouth)?;
            let mut ticks = Vec::new();
            for k in 0..3 {
                let q = tall_dome[14 + 2 * k];
                ticks.push(stroke(hand, &mut rng, q, [q[0] - 0.08 * half, q[1] + 0.25 * tallest], 0.55).map_err(&e)?);
            }
            let ticks = combine(&union_all(ticks).map_err(&e)?, &hillside, BoolOp::Intersection).map_err(&e)?;
            let lines = pen_line(hand, &mut rng, &side_arc).map_err(&e)?;
            pieces.push(
                Piece {
                    body: hillside.clone(),
                    layers: vec![
                        ((Role::Ground, PartKind::Fill, 0), hillside),
                        ((Role::Ink, PartKind::Shade, 0), ticks),
                        ((Role::Ink, PartKind::Ink, 0), lines),
                        (ACCENT, mouth),
                    ],
                }
                .smudged(bands),
            );
        }
        Kind::Ruin => {
            let stubs = 2 + (rng.next_u64() % 2) as usize;
            let mut blocks = Vec::new();
            let tw = half * rng.range(0.35, 0.45);
            blocks.push((Block { x: mid - tw * 0.8, base: base - 0.15 * rise, w: tw, h: tallest, d: tw * 0.4, roof: 0.0, crenels: 0 }, true));
            for i in 0..stubs {
                let side = if i % 2 == 0 { 1.0 } else { -1.0 };
                let sw = half * rng.range(0.25, 0.4);
                let x = mid + side * half * rng.range(0.15, 0.55) - sw / 2.0;
                blocks.push((
                    Block { x, base: base - rng.range(0.0, 0.2) * rise, w: sw, h: tallest * rng.range(0.25, 0.45), d: sw * 0.3, roof: 0.0, crenels: 0 },
                    false,
                ));
            }
            blocks.sort_by(|a, b| a.0.base.total_cmp(&b.0.base));
            for (b, tower) in blocks {
                let mut piece = block(cx, hand, &mut rng, &p.touch, b)?;
                // Break its top: cut away above a jagged line across it.
                let from = pt([b.x - hand.weight, b.base - b.h * rng.range(0.55, 0.85)]).map_err(&e)?;
                let to = pt([b.x + b.w + b.d + hand.weight, b.base - b.h * rng.range(0.7, 1.0) - b.d * RISE]).map_err(&e)?;
                let mut cut = ridgeline(&mut rng, from, to, b.h * if tower { 0.12 } else { 0.18 }, 0.55, 4).map_err(&e)?;
                cut.push(pt([b.x + b.w + b.d + hand.weight, b.base - 3.0 * b.h]).map_err(&e)?);
                cut.push(pt([b.x - hand.weight, b.base - 3.0 * b.h]).map_err(&e)?);
                let sky = crate::hand::region(&[cut]).map_err(&e)?;
                piece.body = combine(&piece.body, &sky, BoolOp::Difference).map_err(&e)?;
                for (_, layer) in piece.layers.iter_mut() {
                    *layer = combine(layer, &sky, BoolOp::Difference).map_err(&e)?;
                }
                let broken = outline(cx, &Hand { weight: hand.weight * 0.8, ..hand.clone() }, &mut rng, &piece.body)?;
                piece.layers.push(((Role::Ink, PartKind::Ink, 0), broken));
                pieces.push(piece);
            }
            // Fallen stones at the feet.
            let mut stones = Vec::new();
            for _ in 0..(3 + rng.next_u64() % 3) {
                let c = [mid + rng.range(-1.0, 1.0) * half * 0.9, base - rng.range(0.0, 0.08) * rise];
                let r = half * rng.range(0.03, 0.06);
                stones.push(closed(cx, &(0..6).map(|i| circle(c, r * rng.range(0.7, 1.1), f64::from(i) / 6.0)).collect::<Vec<_>>())?);
            }
            let stones = union_all(stones).map_err(&e)?;
            let stone_lines = outline(cx, &Hand { weight: hand.weight * 0.6, ..hand.clone() }, &mut rng, &stones)?;
            let ground_line = pen_line(&Hand { weight: hand.weight * 0.7, ..hand.clone() }, &mut rng, &arc).map_err(&e)?;
            let under =
                Piece { body: hill.clone(), layers: vec![((Role::Ground, PartKind::Fill, 0), hill.clone()), ((Role::Ink, PartKind::Ink, 0), ground_line)] };
            pieces.insert(0, risen(p, under));
            pieces
                .push(Piece { body: stones.clone(), layers: vec![((Role::Ground, PartKind::Fill, 0), stones), ((Role::Ink, PartKind::Ink, 0), stone_lines)] });
        }
        Kind::Tower => {
            let built = tower(cx, p, &mut rng, [mid, base - 0.6 * rise], half, tallest)?;
            let standing = union_all(built.iter().map(|b| b.body.clone())).map_err(&e)?;
            let under = mound(cx, p, &mut rng, &hill, &arc, &standing, [0.35 * half, 0.3 * rise])?;
            pieces.push(risen(p, under));
            pieces.extend(built);
        }
        Kind::Temple => pieces.extend(temple(cx, p, &mut rng, [mid, base - 0.5 * hand.weight], half, tallest)?),
        Kind::Port => pieces.extend(anchor(cx, p, &mut rng, [mid, base - 0.5 * hand.weight], half, tallest)?),
    }
    let mut parts = p.walls.fill(compose(cx, pieces, &ORDER)?);
    if p.kind == Kind::Castle && p.walls == Walls::Paper {
        for (role, _, region) in &mut parts {
            if *role == Role::Paper {
                *region = whole(region);
            }
        }
    }
    let (mut l, mut r) = (grid(mid - half), grid(mid + half));
    for b in parts.iter().filter_map(|(_, _, region)| region.bounds()) {
        l = l.min(b.min().x);
        r = r.max(b.max().x);
    }
    if p.rise == Mound::Open {
        // Only a mound has one here. Its place is still part of the footprint, which so stays as it was.
        parts.retain(|(role, _, _)| *role != CONSTRUCTION.0);
    }
    finish(cx, Finish { slot: &p.slot, placed: &p.placed, view: hand.view, feet: [l, r], anchor_x: grid(mid) }, parts)
}
