//! `pencil.settlement`: the Pencil theme's settlements, seen obliquely, the light from the upper
//! left (plan 09 §5, "Settlements"), by `rank`:
//!
//! - `hamlet`: a pressed dot in a ring with a gap or two; now and then a tiny house beside it;
//! - `village`: two to four small gabled houses in a loose cluster, back ones hidden by front ones;
//! - `town`: four to seven houses behind a short arc of wall;
//! - `city`: a walled ring seen obliquely, three to five towers on it, roofs inside;
//! - `walled`: a walled town: six straight stretches of battlemented wall, a tower at each corner, a
//!   gatehouse with its dark gate in the front one, houses in two rows (and, three times in four, a
//!   steeple) rising inside; the stretch that faces right is the one in shade.
//!
//! Each house is a front gable end, a roof slope and a side wall running back to the right; the
//! side wall is away from the light, so it is smudged and hatched, and a short tick on the ground
//! right of it is its shadow. Towers are the same box with a crenellated flat top. Everything
//! stands on a `ground` fill, so roads and texture stop at the settlement. With `walls = "paper"` the houses, walls and towers
//! are filled with `paper` instead, and so is a hamlet's ring up to its line; the ground inside a town's wall stays the land's.
//! The footprint is a band across the base from the drawing's ends; the anchor is the middle.

use fantasymapcraft_base::Seed;
use fantasymapcraft_geom::{BoolOp, MultiPolygon, Polygon};
use fantasymapcraft_pack::{PartKind, Role, Symbol};
use serde::{Deserialize, Serialize};

use super::super::ink::{Checked, Ctx, Finish, Placed, Walls, counts, finish, grid, outline, pick, within};
use super::{ACCENT, CONSTRUCTION, Key, ORDER, Piece, Touch, checked, closed, compose, hand_err, params, press, restate, smudge, stroke};
use crate::Error;
use crate::hand::hatch::hatch;
use crate::hand::pen::pen_line;
use crate::hand::ring::ring;
use crate::hand::{Hand, V, combine, pt, union_all};
use crate::rng::Stream;

/// The generator's id.
pub const ID: &str = "pencil.settlement";
/// The generator's version.
pub const VERSION: u32 = 1;

/// A settlement's rank.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Rank {
    Hamlet,
    Village,
    Town,
    City,
    Walled,
}

/// `pencil.settlement`'s parameters (shares of the box unless said).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Params {
    pub slot: String,
    pub placed: Placed,
    pub hand: Hand,
    pub touch: Touch,
    pub rank: Rank,
    /// How many houses (a hamlet: none; the chance of its one house is `houses[1]` tenths), from and to.
    pub houses: [u32; 2],
    /// A house's width, as a share of the box's width, from and to.
    pub house: [f64; 2],
    /// The settlement's spread (a hamlet's ring, a cluster's or a wall's half-width), as a share
    /// of the box's width, from and to.
    pub spread: [f64; 2],
    /// What fills its walls.
    #[serde(default, skip_serializing_if = "Walls::is_ground")]
    pub walls: Walls,
}

impl Checked for Params {
    fn check(&self) -> Result<(), String> {
        self.placed.check(&self.slot)?;
        let w = self.placed.size[0] as f64;
        let margin = 3.0 * self.hand.weight;
        // A house reaches its width and its side's depth (0.5 of it) beyond its left edge.
        let reach = self.spread[1] * w + 1.6 * self.house[1] * w + margin;
        let checks = [
            (counts(self.houses, 0, 12), "houses"),
            (within(self.house, 0.03, 0.3), "house"),
            (within(self.spread, 0.05, 0.45) && reach <= w / 2.0 + self.house[1] * w, "spread"),
            (self.house[1] * w * 2.2 + margin < self.placed.base_y as f64, "house"),
            // A walled town's ring (0.88 of its half-width deep) and the towers behind it (0.36 of it tall).
            (self.rank != Rank::Walled || 1.24 * self.spread[1] * w + margin <= self.placed.base_y as f64, "spread"),
        ];
        match checks.into_iter().find(|(ok, _)| !ok) {
            Some((_, what)) => Err(what.to_owned()),
            None => checked(&self.hand, &self.touch),
        }
    }
}

pub(super) fn draw(table: &toml::Table, seed: Seed) -> Result<Symbol, Error> {
    settlement(&params::<Params>(ID, table)?, seed)
}

/// How far back to the right a box's side runs, per its depth: its rise.
pub(crate) const RISE: f64 = 0.45;

/// An oblique box: its front from `x` to `x + w` standing on `base`, `h` tall, its side running
/// back `d` to the right; with a gable `roof` tall (0 for a flat top), or with `crenels`
/// merlons along a flat top.
#[derive(Clone, Copy)]
pub(crate) struct Block {
    pub x: f64,
    pub base: f64,
    pub w: f64,
    pub h: f64,
    pub d: f64,
    pub roof: f64,
    pub crenels: u32,
}

/// A block (see [`Block`]) as a piece: its body on a `ground` fill, its side wall smudged and
/// hatched (away from the light), its edges in ink, a shadow tick right of its foot.
pub(crate) fn block(cx: Ctx, hand: &Hand, rng: &mut Stream, touch: &Touch, b: Block) -> Result<Piece, Error> {
    boxed(cx, hand, rng, touch, b, true)
}

/// [`block`], with a shadow tick only when it stands on the ground (`grounded`).
pub(crate) fn boxed(cx: Ctx, hand: &Hand, rng: &mut Stream, touch: &Touch, b: Block, grounded: bool) -> Result<Piece, Error> {
    let e = hand_err(cx);
    let (x, y, w, h, d) = (b.x, b.base, b.w, b.h, b.d);
    let r = d * RISE;
    let top = y - h;
    let mut front: Vec<V> = vec![[x, y], [x, top]];
    if b.roof > 0.0 {
        front.push([x + w / 2.0, top - b.roof]);
    } else if b.crenels > 0 {
        // Merlons: a notch between every two, a fifth of the height deep.
        let n = b.crenels * 2 - 1;
        let notch = (0.18 * h).min(0.3 * w);
        for i in 0..n {
            let (a, c) = (x + w * f64::from(i) / f64::from(n), x + w * f64::from(i + 1) / f64::from(n));
            let lift = if i % 2 == 1 { notch } else { 0.0 };
            front.extend([[a, top + lift], [c, top + lift]]);
        }
    }
    front.extend([[x + w, top], [x + w, y]]);
    let side = [[x + w, y], [x + w, top], [x + w + d, top - r], [x + w + d, y - r]];
    let mut parts = vec![closed(cx, &front)?, closed(cx, &side)?];
    if b.roof > 0.0 {
        parts.push(closed(cx, &[[x + w / 2.0, top - b.roof], [x + w, top], [x + w + d, top - r], [x + w / 2.0 + d, top - b.roof - r]])?);
    } else {
        parts.push(closed(cx, &[[x, top], [x + w, top], [x + w + d, top - r], [x + d, top - r]])?);
    }
    let body = union_all(parts.iter().cloned()).map_err(&e)?;
    let wall = parts[1].clone();
    let bands = smudge(hand, rng, touch, &wall).map_err(&e)?;
    let guide = [pt([x + w, top]).map_err(&e)?, pt([x + w + d, top - r]).map_err(&e)?];
    let mut shading = Vec::new();
    // (A step or a beam is too low for strokes: its smudge alone shades it.)
    if h > 2.4 * hand.weight {
        let hatched = hatch(&Hand { hatch_spacing: hand.hatch_spacing * 0.6, ..hand.clone() }, rng, &guide, [0.0, 1.0], [0.5 * h, 0.9 * h]).map_err(&e)?;
        shading.push(combine(&hatched.region, &wall, BoolOp::Intersection).map_err(&e)?);
    }
    let mut lines = vec![outline(cx, &Hand { weight: hand.weight * 0.8, ..hand.clone() }, rng, &body)?];
    lines.push(stroke(hand, rng, [x + w, top], [x + w, y], 0.6).map_err(&e)?);
    if b.roof > 0.0 {
        lines.push(stroke(hand, rng, [x + w / 2.0, top - b.roof], [x + w / 2.0 + d, top - b.roof - r], 0.6).map_err(&e)?);
        lines.push(stroke(hand, rng, [x + w, top], [x + w + d, top - r], 0.6).map_err(&e)?);
    }
    if grounded {
        shading.push(stroke(hand, rng, [x + w + d + 0.6 * hand.weight, y - r], [x + w + d + 0.25 * w + 0.6 * hand.weight, y - r], 0.5).map_err(&e)?);
    }
    Ok(Piece {
        body: body.clone(),
        layers: vec![
            ((Role::Ground, PartKind::Fill, 0), body),
            ((Role::Ink, PartKind::Shade, 0), union_all(shading).map_err(&e)?),
            ((Role::Ink, PartKind::Ink, 0), union_all(lines).map_err(&e)?),
        ],
    }
    .smudged(bands))
}

/// A gabled house `w` wide with its left foot at `x` on `base`, of seeded proportions.
fn house(cx: Ctx, p: &Params, rng: &mut Stream, x: f64, base: f64, w: f64) -> Result<Piece, Error> {
    let b = Block { x, base, w, h: w * rng.range(0.6, 0.95), d: w * rng.range(0.35, 0.6), roof: w * rng.range(0.4, 0.65), crenels: 0 };
    block(cx, &p.hand, rng, &p.touch, b)
}

/// Where a cluster of houses stands: `spread` either side of `centre`, on `base` and up to `depth`
/// behind it.
struct Spot {
    centre: f64,
    spread: f64,
    base: f64,
    depth: f64,
}

/// `n` houses scattered over `at`, back to front.
fn cluster(cx: Ctx, p: &Params, rng: &mut Stream, n: u32, at: Spot) -> Result<Vec<Piece>, Error> {
    let Spot { centre, spread, base, depth } = at;
    let w = p.placed.size[0] as f64;
    let mut spots: Vec<(f64, f64, f64)> = (0..n)
        .map(|_| {
            let hw = w * rng.range(p.house[0], p.house[1]);
            (centre + rng.range(-spread, spread) - hw / 2.0, base - rng.range(0.0, depth), hw)
        })
        .collect();
    // Back (higher on the page) first.
    spots.sort_by(|a, b| a.1.total_cmp(&b.1));
    spots.into_iter().map(|(x, y, hw)| house(cx, p, rng, x, y, hw)).collect()
}

/// `touch` for a face `across` wide and `tall`: its bands withdrawn by shares of the narrow way, so
/// the tone of a tall or long face still fades across it.
pub(crate) fn fitted(touch: &Touch, across: f64, tall: f64) -> Touch {
    let narrow = (across.min(tall) / across.max(tall).max(1.0)).clamp(0.0, 1.0);
    Touch { reach: touch.reach.map(|r| (r * narrow).max(0.05)), ..touch.clone() }
}

/// The battlements of a block's flat top, `rise` tall: `merlons` along its front edge and, where its
/// side is deep enough to tell them apart, two along its side, in shade.
pub(crate) fn battlements(cx: Ctx, hand: &Hand, rng: &mut Stream, touch: &Touch, b: Block, merlons: u32, rise: f64) -> Result<Vec<Piece>, Error> {
    let top = b.base - b.h + rise;
    let (corner, far) = ([b.x + b.w, top], [b.x + b.w + b.d, top - b.d * RISE]);
    let mut pieces = Vec::new();
    if b.d > 4.0 * hand.weight {
        pieces.push(rampart(cx, hand, rng, &fitted(touch, b.d, 2.0 * rise), [corner, far], Crest { h: rise, merlons: 2, rise }, true)?);
    }
    pieces.push(rampart(cx, hand, rng, touch, [[b.x, top], corner], Crest { h: rise, merlons, rise }, false)?);
    Ok(pieces)
}

/// How a wall ends at its top: `h` above its foot, with `merlons` rising `rise` more, one at each end.
#[derive(Clone, Copy)]
pub(crate) struct Crest {
    pub h: f64,
    pub merlons: u32,
    pub rise: f64,
}

/// A straight stretch of battlemented wall along the ground from `a` to `b`, as a piece; `shaded`
/// when it faces away from the light.
fn rampart(cx: Ctx, hand: &Hand, rng: &mut Stream, touch: &Touch, [a, b]: [V; 2], crest: Crest, shaded: bool) -> Result<Piece, Error> {
    let e = hand_err(cx);
    let [a, b] = if a[0] <= b[0] { [a, b] } else { [b, a] };
    let along = |t: f64, up: f64| [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t - up];
    let (h, n) = (crest.h, 2 * crest.merlons.clamp(1, 24) - 1);
    let mut edge = vec![a];
    for k in 0..n {
        let up = h + if k % 2 == 0 { crest.rise } else { 0.0 };
        edge.extend([along(f64::from(k) / f64::from(n), up), along(f64::from(k + 1) / f64::from(n), up)]);
    }
    edge.push(b);
    let face = closed(cx, &edge)?;
    let lines = outline(cx, &Hand { weight: hand.weight * 0.65, ..hand.clone() }, rng, &face)?;
    let mut layers = vec![((Role::Ground, PartKind::Fill, 0), face.clone()), ((Role::Ink, PartKind::Ink, 0), lines)];
    let mut bands = Vec::new();
    if shaded {
        bands = smudge(hand, rng, touch, &face).map_err(&e)?;
        let guide = [pt(along(0.0, h)).map_err(&e)?, pt(along(1.0, h)).map_err(&e)?];
        let strokes = hatch(hand, rng, &guide, [0.0, 1.0], [0.5 * h, 0.9 * h]).map_err(&e)?;
        layers.push(((Role::Ink, PartKind::Shade, 0), combine(&strokes.region, &face, BoolOp::Intersection).map_err(&e)?));
    }
    Ok(Piece { body: face, layers }.smudged(bands))
}

/// A pointed roof over a block's flat top (`b`'s, its eaves `eave` past it), `tall` at its apex: its
/// right face in shade.
pub(crate) fn spire(cx: Ctx, hand: &Hand, rng: &mut Stream, touch: &Touch, b: Block, eave: f64, tall: f64) -> Result<Piece, Error> {
    let e = hand_err(cx);
    let top = b.base - b.h;
    let (left, corner) = ([b.x - eave, top], [b.x + b.w + eave * 0.4, top + eave * 0.3]);
    let right = [b.x + b.w + b.d + eave, top - b.d * RISE];
    let apex = [b.x + (b.w + b.d) / 2.0, top - b.d * RISE / 2.0 - tall];
    let body = closed(cx, &[left, corner, right, apex])?;
    let face = closed(cx, &[corner, right, apex])?;
    let bands = smudge(hand, rng, touch, &face).map_err(&e)?;
    let guide = [pt(apex).map_err(&e)?, pt(right).map_err(&e)?];
    let strokes = hatch(&Hand { hatch_spacing: hand.hatch_spacing * 0.6, ..hand.clone() }, rng, &guide, [-0.25, 1.0], [0.3 * tall, 0.6 * tall]).map_err(&e)?;
    let lines = [outline(cx, &Hand { weight: hand.weight * 0.8, ..hand.clone() }, rng, &body)?, stroke(hand, rng, apex, corner, 0.6).map_err(&e)?];
    Ok(Piece {
        body: body.clone(),
        layers: vec![
            ((Role::Ground, PartKind::Fill, 0), body),
            ((Role::Ink, PartKind::Shade, 0), combine(&strokes.region, &face, BoolOp::Intersection).map_err(&e)?),
            ((Role::Ink, PartKind::Ink, 0), union_all(lines).map_err(&e)?),
        ],
    }
    .smudged(bands))
}

/// A walled town of `n` houses, its wall `spread` either side of `mid`, its front on `base` (see the
/// [module](self) docs).
fn walled(cx: Ctx, p: &Params, rng: &mut Stream, n: u32, [mid, base, spread]: [f64; 3]) -> Result<Vec<Piece>, Error> {
    let (hand, touch) = (&p.hand, &p.touch);
    let w = p.placed.size[0] as f64;
    let ry = spread * rng.range(0.36, 0.44);
    let wall = spread * rng.range(0.16, 0.19);
    let c = [mid, base - ry - hand.weight];
    // The corners, clockwise on the page from the right one: front right, front left, left, back.
    let corners = [0.0, 0.155, 0.345, 0.5, 0.665, 0.835].map(|t| {
        // (A turn on, so the jitter stays above zero.)
        let (s, k) = fantasymapcraft_base::canon::canon_sin_cos(1.0 + t + rng.range(-0.015, 0.015));
        [c[0] + spread * k, c[1] + ry * s]
    });
    let rise = 1.3 * hand.weight;
    let stretch = |rng: &mut Stream, a: V, b: V, h: f64, shaded: bool| {
        let merlons = (((b[0] - a[0]).abs() / (3.6 * hand.weight)).floor()).clamp(2.0, 12.0) as u32;
        rampart(cx, hand, rng, touch, [a, b], Crest { h, merlons, rise }, shaded)
    };
    let tw = spread * rng.range(0.16, 0.19);
    let tower = |rng: &mut Stream, at: V, wide: f64, high: f64, merlons: u32| -> Result<Vec<Piece>, Error> {
        let b = Block { x: at[0] - wide / 2.0, base: at[1] + 0.15 * tw, w: wide, h: high, d: tw * 0.45, roof: 0.0, crenels: 0 };
        let mut built = vec![block(cx, hand, rng, &fitted(touch, b.d, b.h), b)?];
        built.extend(battlements(cx, hand, rng, touch, b, merlons, 0.8 * rise)?);
        Ok(built)
    };
    let yard = closed(cx, &corners)?;
    let mut pieces = vec![Piece { body: yard.clone(), layers: vec![((Role::Ground, PartKind::Fill, 0), yard)] }];
    // The wall behind the roofs and its towers, the roofs, then the wall before them.
    for (a, b) in [(3, 4), (4, 5), (5, 0)] {
        pieces.push(stretch(rng, corners[a], corners[b], wall * 0.8, false)?);
    }
    for k in [4, 5] {
        let high = wall * rng.range(1.6, 1.9);
        pieces.extend(tower(rng, corners[k], tw, high, 2)?);
    }
    // The houses in two rows, the back one's seen between the front one's.
    let behind = n.max(3).div_ceil(2);
    let church = rng.unit() < 0.75;
    for (row, count, reach, y) in [(0, behind, 0.56, c[1] - 0.28 * ry), (1, n.max(3) - behind, 0.42, c[1] + 0.32 * ry)] {
        for k in 0..count {
            let slot = 2.0 * reach * spread / f64::from(count);
            let hw = w * rng.range(p.house[0], p.house[1]);
            let x = mid - reach * spread + slot * (f64::from(k) + 0.5 + rng.range(-0.12, 0.12)) - 0.7 * hw;
            let foot = y + rng.range(-0.1, 0.1) * ry;
            if church && row == 0 && k == count / 2 {
                // A church among the back houses, its steeple over the roofs.
                let (sw, up) = (0.62 * hw, hw * rng.range(1.3, 1.6));
                let b = Block { x, base: foot, w: sw, h: up, d: sw * 0.5, roof: 0.0, crenels: 0 };
                pieces.push(block(cx, hand, rng, &fitted(touch, b.d, b.h), b)?);
                pieces.push(spire(cx, hand, rng, touch, b, 0.1 * sw, 1.1 * hw)?);
            } else {
                pieces.push(house(cx, p, rng, x, foot, hw)?);
            }
        }
    }
    pieces.push(stretch(rng, corners[3], corners[2], wall, false)?);
    pieces.push(stretch(rng, corners[1], corners[0], wall, true)?);
    pieces.push(stretch(rng, corners[2], corners[1], wall, false)?);
    // The wall's line along the ground as first sketched, showing past its corners.
    for (a, b) in [(3, 2), (1, 0)] {
        let foot = [pt(corners[a]).map_err(hand_err(cx))?, pt(corners[b]).map_err(hand_err(cx))?];
        if let Some(line) = restate(hand, rng, touch, &foot).map_err(hand_err(cx))? {
            pieces.push(Piece { body: nothing(), layers: vec![(CONSTRUCTION, line)] });
        }
    }
    for k in [3, 0, 2, 1] {
        let high = wall * rng.range(1.5, 1.8);
        pieces.extend(tower(rng, corners[k], tw, high, 2)?);
    }
    // The gatehouse in the front stretch, its gate pressed dark.
    let t = rng.range(0.42, 0.58);
    let foot = [corners[2][0] + (corners[1][0] - corners[2][0]) * t, corners[2][1] + (corners[1][1] - corners[2][1]) * t];
    let (wide, high) = (tw * rng.range(1.35, 1.55), wall * rng.range(1.45, 1.7));
    pieces.extend(tower(rng, foot, wide, high, 3)?);
    let gate = doorway(cx, [foot[0], foot[1] + 0.15 * tw], wide * rng.range(0.42, 0.5))?;
    pieces.push(Piece { body: nothing(), layers: vec![(ACCENT, gate)] });
    Ok(pieces)
}

/// A round-headed doorway `w` wide standing on `foot`.
pub(crate) fn doorway(cx: Ctx, [x, y]: V, w: f64) -> Result<MultiPolygon, Error> {
    let mut points: Vec<V> = vec![[x - w / 2.0, y]];
    points.extend((0..=8).map(|i| circle([x, y - w * 0.6], w / 2.0, 0.5 + 0.5 * f64::from(i) / 8.0)));
    points.push([x + w / 2.0, y]);
    closed(cx, &points)
}

/// The settlement of `seed` under `p`.
pub fn settlement(p: &Params, seed: Seed) -> Result<Symbol, Error> {
    super::valid(ID, p)?;
    let cx = Ctx { id: ID, seed };
    let e = hand_err(cx);
    let hand = &p.hand;
    let mut rng = Stream::new(ID, seed);
    let [w, _] = p.placed.size.map(|s| s as f64);
    let base = p.placed.base_y as f64;
    let mid = w / 2.0;
    let spread = w * rng.range(p.spread[0], p.spread[1]);
    let n = pick(&mut rng, p.houses);
    let mut pieces = Vec::new();
    let (mut left, mut right) = (mid - spread, mid + spread);
    match p.rank {
        Rank::Hamlet => {
            // The ring stands on the base line, seen from above as a map mark is.
            let c = [mid, base - spread - hand.weight];
            let cp = pt(c).map_err(&e)?;
            let gap = rng.range(0.0, 0.8);
            let mut gaps = vec![[gap, gap + rng.range(0.04, 0.08)]];
            if rng.unit() < 0.5 {
                let g2 = (gap + rng.range(0.35, 0.55)).min(0.9);
                gaps.push([g2, g2 + 0.05]);
            }
            gaps.retain(|g| g[1] <= 1.0);
            let ringed = ring(hand, &mut rng, cp, spread, &gaps).map_err(&e)?;
            let disc = closed(cx, &(0..24).map(|i| circle(c, spread + hand.weight, f64::from(i) / 24.0)).collect::<Vec<_>>())?;
            let dot =
                press(hand, &mut rng, &p.touch, &[pt([c[0] - 0.15 * spread, c[1]]).map_err(&e)?, pt([c[0] + 0.15 * spread, c[1]]).map_err(&e)?]).map_err(&e)?;
            let mut layers = vec![((Role::Ground, PartKind::Fill, 0), disc.clone()), ((Role::Ink, PartKind::Ink, 0), ringed), (ACCENT, dot)];
            if p.walls == Walls::Paper {
                // Up to the middle of the ring's line, so no pale edge shows outside it.
                layers.push(((Role::Paper, PartKind::Fill, 0), closed(cx, &(0..24).map(|i| circle(c, spread, f64::from(i) / 24.0)).collect::<Vec<_>>())?));
            }
            pieces.push(Piece { body: disc, layers });
            // Now and then (houses[1] in ten) a tiny house beside it.
            if rng.unit() * 10.0 < f64::from(p.houses[1]) {
                let hw = w * p.house[0];
                let x = c[0] + spread + 2.0 * hand.weight;
                right = right.max(x + 1.6 * hw);
                pieces.push(house(cx, p, &mut rng, x, base, hw)?);
            }
        }
        Rank::Village => {
            pieces.extend(cluster(cx, p, &mut rng, n.max(2), Spot { centre: mid - 0.15 * spread, spread: spread * 0.8, base, depth: 0.25 * spread })?)
        }
        Rank::Town => {
            pieces.extend(cluster(
                cx,
                p,
                &mut rng,
                n.max(3),
                Spot { centre: mid - 0.15 * spread, spread: spread * 0.8, base: base - 0.25 * spread, depth: 0.35 * spread },
            )?);
            // A short arc of wall in front, bowing towards the viewer.
            let arc: Vec<V> = (0..=16)
                .map(|i| {
                    let t = -0.8 + 1.6 * f64::from(i) / 16.0;
                    [mid + t * spread, base - 0.12 * spread * (1.0 - t * t) - 0.3 * hand.weight]
                })
                .collect();
            let wall_line: Vec<_> = arc.iter().map(|&q| pt(q)).collect::<Result<_, _>>().map_err(&e)?;
            let wall = pen_line(&Hand { weight: hand.weight * 1.8, taper: 0.1, ..hand.clone() }, &mut rng, &wall_line).map_err(&e)?;
            let mut merlons = Vec::new();
            for q in arc.iter().step_by(2) {
                merlons.push(stroke(hand, &mut rng, *q, [q[0], q[1] - 1.6 * hand.weight], 0.9).map_err(&e)?);
            }
            pieces.push(Piece { body: wall.clone(), layers: vec![((Role::Ink, PartKind::Ink, 0), union_all(merlons.into_iter().chain([wall])).map_err(&e)?)] });
        }
        Rank::City => {
            // The wall: an ellipse seen obliquely, its back half drawn first, its front half last.
            let (rx, ry) = (spread, spread * rng.range(0.34, 0.5));
            let c = [mid, base - ry - hand.weight];
            let ellipse = |t: f64| {
                let (s, k) = fantasymapcraft_base::canon::canon_sin_cos(t);
                [c[0] + rx * k, c[1] + ry * s]
            };
            let ground: Vec<V> = (0..48).map(|i| ellipse(f64::from(i) / 48.0)).collect();
            let yard = closed(cx, &ground)?;
            let back: Vec<_> = (24..=48).map(|i| pt(ellipse(f64::from(i) / 48.0))).collect::<Result<_, _>>().map_err(&e)?;
            let front: Vec<_> = (0..=24).map(|i| pt(ellipse(f64::from(i) / 48.0))).collect::<Result<_, _>>().map_err(&e)?;
            let heavy = Hand { weight: hand.weight * 1.5, taper: 0.05, ..hand.clone() };
            pieces.push(Piece {
                body: yard.clone(),
                layers: vec![((Role::Ground, PartKind::Fill, 0), yard), ((Role::Ink, PartKind::Ink, 0), pen_line(&heavy, &mut rng, &back).map_err(&e)?)],
            });
            pieces.extend(cluster(cx, p, &mut rng, n.max(3), Spot { centre: mid - 0.2 * rx, spread: rx * 0.55, base: c[1] + 0.3 * ry, depth: 0.6 * ry })?);
            let front_wall = pen_line(&heavy, &mut rng, &front).map_err(&e)?;
            pieces.push(Piece { body: front_wall.clone(), layers: vec![((Role::Ink, PartKind::Ink, 0), front_wall)] });
            let towers = 3 + rng.next_u64() % 3;
            let tw = w * p.house[0] * 0.8;
            let mut spots: Vec<f64> = (0..towers).map(|i| (i as f64 + rng.range(0.2, 0.8)) / towers as f64).collect();
            spots.sort_by(|a, b| ellipse(*a)[1].total_cmp(&ellipse(*b)[1]));
            for t in spots {
                let q = ellipse(t);
                let b = Block { x: q[0] - tw / 2.0, base: q[1], w: tw, h: tw * rng.range(1.1, 1.6), d: tw * 0.4, roof: 0.0, crenels: 2 };
                pieces.push(block(cx, hand, &mut rng, &p.touch, b)?);
            }
            left = left.min(c[0] - rx - tw);
            right = right.max(c[0] + rx + tw);
        }
        Rank::Walled => pieces.extend(walled(cx, p, &mut rng, n, [mid, base, spread])?),
    }
    let parts = if p.walls == Walls::Paper { papered(cx, p.rank, pieces)? } else { compose(cx, pieces, &ORDER)? };
    let bounds = parts
        .iter()
        .filter_map(|(_, _, r)| r.bounds())
        .fold(None, |acc: Option<(i64, i64)>, b| Some(acc.map_or((b.min().x, b.max().x), |(l, r)| (l.min(b.min().x), r.max(b.max().x)))));
    let (l, r) = bounds.unwrap_or((grid(left), grid(right)));
    finish(cx, Finish { slot: &p.slot, placed: &p.placed, view: hand.view, feet: [l, r], anchor_x: grid(mid) }, parts)
}

/// `region` with the holes in it filled: the notches of a battlemented tower, which open on the tower's own flat top, not on what lies behind it.
pub(crate) fn whole(region: &MultiPolygon) -> MultiPolygon {
    MultiPolygon::new(region.polygons().iter().map(|p| Polygon::new(p.outer().clone(), [])))
}

/// `pieces` drawn with the walls in the paper's colour: every piece but the ground they stand on, the first of a ring or a town wall.
fn papered(cx: Ctx, rank: Rank, mut pieces: Vec<Piece>) -> Result<Vec<(Role, PartKind, MultiPolygon)>, Error> {
    const PAPER: Key = (Role::Paper, PartKind::Fill, 0);
    let ground = usize::from(matches!(rank, Rank::Hamlet | Rank::City | Rank::Walled));
    for (key, region) in pieces.iter_mut().skip(ground).flat_map(|p| &mut p.layers).filter(|(key, _)| *key == ORDER[0]) {
        // A tower's notches with it, whatever stands behind them.
        (*key, *region) = (PAPER, whole(region));
    }
    let order: Vec<Key> = ORDER[..1].iter().chain([&PAPER]).chain(&ORDER[1..]).copied().collect();
    let mut parts = compose(cx, pieces, &order)?;
    parts.retain(|(_, _, region)| !region.is_empty());
    Ok(parts)
}

/// The point at `turn` on the circle of `radius` round `c`.
pub(crate) fn circle(c: V, radius: f64, turn: f64) -> V {
    let (s, k) = fantasymapcraft_base::canon::canon_sin_cos(turn);
    [c[0] + radius * k, c[1] + radius * s]
}

/// An empty region (for pieces that hide nothing).
pub(crate) fn nothing() -> MultiPolygon {
    MultiPolygon::empty()
}
