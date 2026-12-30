//! `pencil.broadleaf` and `pencil.conifer`: the Pencil theme's single trees, seen obliquely, the
//! light from the upper left (plan 09 §5, "Forests"). A forest is a scatter of these (R5 places
//! them) with a mass shade; the anchor sheet lays one out.
//!
//! **A broadleaf** is the hand kit's scalloped crown ([`crate::hand::crown`]) on a short trunk,
//! leaning a little, its side away from the light smudged (the crown's own shade crescents at
//! shrinking depths, darkest at the rim) and hatched with a few short horizontal strokes, its outline now and then restated
//! along the shaded side.
//!
//! **A conifer** is two to four toothed tiers, each a little off the axis and hiding the one below
//! it, each smudged right of its midline, on a short trunk.
//!
//! **Both** cast a tiny shadow: two short horizontal strokes on the ground to the right of the
//! trunk, the upper one shorter; and the crown's underside is pressed dark. Parts: `forest` fill
//! (the crown, which hides what is behind; the paper's tone), `shade` bands, `ink` shade (hatching
//! and the cast shadow), `ink` ink (outlines and trunk), the pressed underside, and a restated
//! stroke now and then ([`super`]'s table). The footprint spans the crown and the
//! shadow; the anchor is the trunk's foot.

use fantasymapcraft_base::Seed;
use fantasymapcraft_geom::{BoolOp, GridPoint, MultiPolygon};
use fantasymapcraft_pack::{PartKind, Role, Symbol};
use serde::{Deserialize, Serialize};

use super::super::ink::{Checked, Ctx, Finish, Placed, counts, finish, grid, outline, pick, share, within};
use super::{ACCENT, CONSTRUCTION, Key, Piece, Touch, checked, closed, compose, hand_err, params, restate, smudge, stroke};
use crate::Error;
use crate::hand::crown::{crown, shade};
use crate::hand::pen::pen_line;
use crate::hand::{Hand, V, combine, pt, union_all};
use crate::rng::Stream;

/// The broadleaf's generator.
pub const BROADLEAF: &str = "pencil.broadleaf";
/// The conifer's generator.
pub const CONIFER: &str = "pencil.conifer";
/// Both generators' version.
pub const VERSION: u32 = 1;

/// The trees' order, back to front.
const ORDER: [Key; 11] = [
    (Role::Forest, PartKind::Fill, 0),
    CONSTRUCTION,
    (Role::Shade, PartKind::Shade, 1),
    (Role::Shade, PartKind::Shade, 2),
    (Role::Shade, PartKind::Shade, 3),
    (Role::Shade, PartKind::Shade, 4),
    (Role::Shade, PartKind::Shade, 5),
    (Role::Shade, PartKind::Shade, 6),
    (Role::Ink, PartKind::Shade, 0),
    (Role::Ink, PartKind::Ink, 0),
    ACCENT,
];

/// `pencil.broadleaf`'s parameters (shares of the box unless said).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Broadleaf {
    pub slot: String,
    pub placed: Placed,
    pub hand: Hand,
    pub touch: Touch,
    /// The crown's radius, as a share of the box's width, from and to.
    pub radius: [f64; 2],
    /// How many lobes ring the crown, from and to (3 to 32).
    pub lobes: [u32; 2],
    /// How high the crown's centre stands above the base, as a share of the box's height.
    pub centre: [f64; 2],
    /// How far the crown may lean off its trunk, as a share of its radius.
    pub lean: f64,
    /// How deep the shade's crescents are, as a share of the radius (0.16 or more).
    pub depth: [f64; 2],
    /// How many horizontal hatch strokes the shaded side has, from and to.
    pub hatch: [u32; 2],
    /// How long the cast shadow is, as a share of the radius.
    pub shadow: [f64; 2],
}

impl Checked for Broadleaf {
    fn check(&self) -> Result<(), String> {
        self.placed.check(&self.slot)?;
        let [w, h] = self.placed.size.map(|s| s as f64);
        let margin = 2.0 * self.hand.weight;
        let r = self.radius[1] * w;
        // The crown's reach from the middle: its foot's stray, its lean and its radius.
        let across = 0.04 * w + self.lean * r + r + margin;
        let shadow = 0.04 * w + 0.15 * r + self.shadow[1] * r + margin;
        let checks = [
            (within(self.radius, 0.05, 0.5) && across <= w / 2.0 && shadow <= w / 2.0, "radius"),
            (counts(self.lobes, 3, 32), "lobes"),
            (within(self.centre, 0.1, 0.9) && self.centre[1] * h + r + margin <= self.placed.base_y as f64, "centre"),
            (share(self.lean, 0.0, 0.5), "lean"),
            (within(self.depth, 0.16, 0.6), "depth"),
            (counts(self.hatch, 0, 8), "hatch"),
            (within(self.shadow, 0.2, 2.0), "shadow"),
        ];
        match checks.into_iter().find(|(ok, _)| !ok) {
            Some((_, what)) => Err(what.to_owned()),
            None => checked(&self.hand, &self.touch),
        }
    }
}

/// `pencil.conifer`'s parameters (shares of the box unless said).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Conifer {
    pub slot: String,
    pub placed: Placed,
    pub hand: Hand,
    pub touch: Touch,
    /// How many tiers, from and to (2 to 6).
    pub tiers: [u32; 2],
    /// The lowest tier's half-width, as a share of the box's width.
    pub width: [f64; 2],
    /// How high the apex stands above the base, as a share of the box's height.
    pub top: [f64; 2],
    /// How high the lowest tier's hem stands above the base, as a share of the box's height.
    pub skirt: [f64; 2],
    /// How many teeth each tier's hem has, from and to.
    pub teeth: [u32; 2],
    /// How far each tier may stray off the axis, as a share of the widest half-width.
    pub lean: f64,
    /// How long the cast shadow is, as a share of the widest half-width.
    pub shadow: [f64; 2],
}

impl Checked for Conifer {
    fn check(&self) -> Result<(), String> {
        self.placed.check(&self.slot)?;
        let [w, h] = self.placed.size.map(|s| s as f64);
        let margin = 2.0 * self.hand.weight;
        let half = self.width[1] * w;
        let checks = [
            (counts(self.tiers, 2, 6), "tiers"),
            (within(self.width, 0.05, 0.45) && half * (1.04 + self.lean) + margin <= w / 2.0, "width"),
            (within(self.top, 0.3, 1.0) && self.top[1] * h + margin <= self.placed.base_y as f64, "top"),
            (within(self.skirt, 0.02, 0.3) && self.skirt[1] < self.top[0], "skirt"),
            (counts(self.teeth, 1, 6), "teeth"),
            (share(self.lean, 0.0, 0.3), "lean"),
            (within(self.shadow, 0.2, 2.0) && half * (0.15 + self.shadow[1]) + margin <= w / 2.0, "shadow"),
        ];
        match checks.into_iter().find(|(ok, _)| !ok) {
            Some((_, what)) => Err(what.to_owned()),
            None => checked(&self.hand, &self.touch),
        }
    }
}

pub(super) fn draw_broadleaf(table: &toml::Table, seed: Seed) -> Result<Symbol, Error> {
    broadleaf(&params::<Broadleaf>(BROADLEAF, table)?, seed)
}

pub(super) fn draw_conifer(table: &toml::Table, seed: Seed) -> Result<Symbol, Error> {
    conifer(&params::<Conifer>(CONIFER, table)?, seed)
}

/// The cast shadow of a tree whose trunk stands at `foot` on `base`: two short strokes from just
/// right of the trunk, `length` long, the upper one shorter.
fn grounded(cx: Ctx, hand: &Hand, rng: &mut Stream, foot: f64, base: f64, length: f64) -> Result<MultiPolygon, Error> {
    let e = hand_err(cx);
    let start = foot + 1.5 * hand.weight;
    let low = stroke(hand, rng, [start, base - 0.4 * hand.weight], [start + length, base - 0.4 * hand.weight], 0.55).map_err(&e)?;
    let up = base - 2.2 * hand.weight;
    let end = start + length * rng.range(0.55, 0.75);
    let high = stroke(hand, rng, [start + 0.15 * length, up], [end, up], 0.5).map_err(&e)?;
    union_all([low, high]).map_err(&e)
}

/// The broadleaf of `seed` under `p`.
pub fn broadleaf(p: &Broadleaf, seed: Seed) -> Result<Symbol, Error> {
    super::valid(BROADLEAF, p)?;
    let cx = Ctx { id: BROADLEAF, seed };
    let e = hand_err(cx);
    let hand = &p.hand;
    let mut rng = Stream::new(BROADLEAF, seed);
    let [w, h] = p.placed.size.map(|s| s as f64);
    let base = p.placed.base_y as f64;
    let radius = w * rng.range(p.radius[0], p.radius[1]);
    let lobes = pick(&mut rng, p.lobes);
    let foot = w / 2.0 + rng.range(-0.04, 0.04) * w;
    let centre = [foot + rng.range(-p.lean, p.lean) * radius, base - rng.range(p.centre[0], p.centre[1]) * h];
    let crowned = crown(hand, &mut rng, pt(centre).map_err(&e)?, radius, lobes).map_err(&e)?;
    let body = crowned.region().clone();
    // A crown's smudge: the hand's crescents at shrinking depths, so the bands overlap darkest
    // at the rim away from the light and fade towards the crown's middle.
    let depth = radius * rng.range(p.depth[0], p.depth[1]);
    let n = super::super::ink::pick(&mut rng, p.touch.bands);
    let mut bands = Vec::with_capacity(n as usize);
    for k in 0..n {
        let d = (depth * (1.0 - 0.55 * f64::from(k) / f64::from(n))).max(0.17 * radius);
        bands.push(shade(hand, &crowned, d).map_err(&e)?);
    }
    let mut hatches = Vec::new();
    for _ in 0..pick(&mut rng, p.hatch) {
        let y = centre[1] + radius * rng.range(-0.3, 0.6);
        let x = centre[0] + radius * rng.range(0.25, 0.55);
        let to = [x + radius * rng.range(0.25, 0.45), y + radius * rng.range(-0.04, 0.04)];
        hatches.push(stroke(hand, &mut rng, [x, y], to, 0.5).map_err(&e)?);
    }
    let hatches = combine(&union_all(hatches).map_err(&e)?, &body, BoolOp::Intersection).map_err(&e)?;
    let lines = vec![outline(cx, hand, &mut rng, &body)?];
    // The outline from its topmost point round, so a stretch of it is one run of points.
    let ring: Vec<GridPoint> = body
        .polygons()
        .first()
        .map(|q| {
            let pts = q.outer().points();
            let top = pts.iter().enumerate().min_by_key(|(_, q)| (q.y, q.x)).map_or(0, |(i, _)| i);
            pts[top..].iter().chain(&pts[..top]).copied().collect()
        })
        .unwrap_or_default();
    let shaded_side: Vec<GridPoint> = ring.iter().copied().filter(|q| q.x as f64 > centre[0] && q.y as f64 > centre[1] - 0.3 * radius).collect();
    let restated = restate(hand, &mut rng, &p.touch, &shaded_side).map_err(&e)?.unwrap_or_else(MultiPolygon::empty);
    // The crown's underside, pressed dark: its lower outline right of the trunk.
    let under: Vec<GridPoint> = ring.iter().copied().filter(|q| q.y as f64 > centre[1] + 0.45 * radius && q.x as f64 > centre[0] - 0.15 * radius).collect();
    let pressed = if under.len() >= 2 {
        pen_line(&Hand { weight: hand.weight * p.touch.press * 0.6, taper: 0.45, ..hand.clone() }, &mut rng, &under).map_err(&e)?
    } else {
        MultiPolygon::empty()
    };
    let bend = rng.range(-0.3, 0.3) * hand.weight;
    let trunk_hand = Hand { taper: 0.08, weight: hand.weight * 1.1, ..hand.clone() };
    let trunk = pen_line(&trunk_hand, &mut rng, &[pt([foot + bend, centre[1]]).map_err(&e)?, pt([foot, base]).map_err(&e)?]).map_err(&e)?;
    let length = radius * rng.range(p.shadow[0], p.shadow[1]);
    let cast = grounded(cx, hand, &mut rng, foot, base, length)?;
    let pieces = vec![
        Piece { body: MultiPolygon::empty(), layers: vec![((Role::Ink, PartKind::Ink, 0), trunk), ((Role::Ink, PartKind::Shade, 0), cast)] },
        Piece {
            body: body.clone(),
            layers: vec![
                ((Role::Forest, PartKind::Fill, 0), body),
                ((Role::Ink, PartKind::Shade, 0), hatches),
                ((Role::Ink, PartKind::Ink, 0), union_all(lines).map_err(&e)?),
                (ACCENT, pressed),
                (CONSTRUCTION, restated),
            ],
        }
        .smudged(bands),
    ];
    let parts = compose(cx, pieces, &ORDER)?;
    let feet = [grid(centre[0] - radius), grid((centre[0] + radius).max(foot + 1.5 * hand.weight + length))];
    finish(cx, Finish { slot: &p.slot, placed: &p.placed, view: hand.view, feet, anchor_x: grid(foot) }, parts)
}

/// The conifer of `seed` under `p`.
pub fn conifer(p: &Conifer, seed: Seed) -> Result<Symbol, Error> {
    super::valid(CONIFER, p)?;
    let cx = Ctx { id: CONIFER, seed };
    let e = hand_err(cx);
    let hand = &p.hand;
    let mut rng = Stream::new(CONIFER, seed);
    let [w, h] = p.placed.size.map(|s| s as f64);
    let base = p.placed.base_y as f64;
    let n = pick(&mut rng, p.tiers);
    let apex = base - rng.range(p.top[0], p.top[1]) * h;
    let hem = base - rng.range(p.skirt[0], p.skirt[1]) * h;
    let widest = rng.range(p.width[0], p.width[1]) * w;
    let axis = w / 2.0;
    let step = (hem - apex) / (0.8 * f64::from(n - 1) + 1.3);
    let mut tiers = Vec::with_capacity(n as usize);
    let (mut left, mut right) = (axis, axis);
    for i in 0..n {
        let top = apex + 0.8 * step * f64::from(i);
        let bottom = (top + 1.3 * step).min(hem);
        let half = widest * (0.45 + 0.55 * f64::from(i + 1) / f64::from(n)) * rng.range(0.92, 1.04);
        let x = axis + rng.range(-p.lean, p.lean) * widest;
        left = left.min(x - half);
        right = right.max(x + half);
        tiers.push(tier(cx, p, &mut rng, [x, top], bottom, half)?);
    }
    let trunk_hand = Hand { taper: 0.08, weight: hand.weight * 1.1, ..hand.clone() };
    let trunk = pen_line(&trunk_hand, &mut rng, &[pt([axis, hem - 0.4 * step]).map_err(&e)?, pt([axis, base]).map_err(&e)?]).map_err(&e)?;
    let length = widest * rng.range(p.shadow[0], p.shadow[1]);
    let cast = grounded(cx, hand, &mut rng, axis, base, length)?;
    // The lowest tier's underside, pressed dark right of the trunk.
    let low = widest * 0.85;
    let pressed = pen_line(
        &Hand { weight: hand.weight * p.touch.press * 0.6, taper: 0.45, ..hand.clone() },
        &mut rng,
        &[pt([axis + 0.1 * low, hem - 0.3 * hand.weight]).map_err(&e)?, pt([axis + 0.8 * low, hem - 0.3 * hand.weight]).map_err(&e)?],
    )
    .map_err(&e)?;
    let mut pieces = vec![Piece { body: MultiPolygon::empty(), layers: vec![((Role::Ink, PartKind::Ink, 0), trunk), ((Role::Ink, PartKind::Shade, 0), cast)] }];
    pieces.extend(tiers.into_iter().rev());
    pieces.push(Piece { body: MultiPolygon::empty(), layers: vec![(ACCENT, pressed)] });
    let parts = compose(cx, pieces, &ORDER)?;
    let feet = [grid(left), grid(right.max(axis + 1.5 * hand.weight + length))];
    finish(cx, Finish { slot: &p.slot, placed: &p.placed, view: hand.view, feet, anchor_x: grid(axis) }, parts)
}

/// One tier from its apex down to its hem at `bottom`, `half` wide each side.
fn tier(cx: Ctx, p: &Conifer, rng: &mut Stream, apex: V, bottom: f64, half: f64) -> Result<Piece, Error> {
    let e = hand_err(cx);
    let hand = &p.hand;
    let [x, top] = apex;
    let tall = bottom - top;
    let teeth = pick(rng, p.teeth);
    let depth = rng.range(0.08, 0.18) * tall;
    let shoulder = |rng: &mut Stream, side: f64| [x + side * half * rng.range(0.5, 0.6), top + tall * rng.range(0.58, 0.66)];
    let mut points = vec![apex, shoulder(rng, 1.0)];
    let cuts = 2 * teeth;
    for j in 0..=cuts {
        let along = x + half - 2.0 * half * f64::from(j) / f64::from(cuts);
        let lift = if j % 2 == 1 { depth * rng.range(0.8, 1.2) } else { 0.0 };
        points.push([along, bottom - lift]);
    }
    points.push(shoulder(rng, -1.0));
    let body = closed(cx, &points)?;
    let foot = x + rng.range(-0.08, 0.08) * half;
    let reach = tall + 2.0 * half;
    let side = closed(cx, &[[x, top], [foot, bottom + reach], [x + half + reach, bottom + reach], [x + half + reach, top - reach], [x, top - reach]])?;
    let face = combine(&body, &side, BoolOp::Intersection).map_err(&e)?;
    let bands = smudge(hand, rng, &p.touch, &face).map_err(&e)?;
    let ink = outline(cx, &Hand { weight: hand.weight * 0.9, ..hand.clone() }, rng, &body)?;
    Ok(Piece { body: body.clone(), layers: vec![((Role::Forest, PartKind::Fill, 0), body), ((Role::Ink, PartKind::Ink, 0), ink)] }.smudged(bands))
}
