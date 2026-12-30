//! `ink.broadleaf` and `ink.conifer`: Parchment's trees, small and seen obliquely (05-themes §4.1:
//! "trees as small clustered crowns"), the light from the upper left.
//!
//! **A broadleaf** is a scalloped crown ([`crate::hand::crown::crown`]) on a short trunk.
//!
//! - `ink` (ink): the trunk, a heavy pen line from under the crown to the ground, hidden where
//!   the crown stands;
//! - `forest` (fill): the crown, its centre leaning a seeded way off the trunk;
//! - `forest_shade` (shade): the crown's crescents of shade away from the light
//!   ([`crate::hand::crown::shade`], the rounded notches of N55: never a moved copy, N53);
//! - `ink` (shade): one to three small leaf ticks on the shaded side, cut to the crown;
//! - `ink` (ink): the crown's outline, the pen once round it.
//!
//! **A conifer** is a few tiers of boughs (the theme says how many), each a spire with a toothed hem, drawn from the
//! lowest (furthest back) to the top, each hiding the one below where it stands, each a little off
//! the tree's axis.
//!
//! - `ink` (ink): the trunk, below the lowest tier;
//! - `forest` (fill): the tiers;
//! - `forest_shade` (shade): each tier's face away from the light, right of a line from its apex
//!   down its middle;
//! - `ink` (ink): each tier's outline, the pen round it from its apex and back.
//!
//! The footprint is a band across the base, as wide as the crown or the widest tier; the anchor is
//! where the trunk meets the ground.

use fantasymapcraft_base::Seed;
use fantasymapcraft_geom::{BoolOp, GridPoint, MultiPolygon};
use fantasymapcraft_pack::{PartKind, Role, Symbol};
use serde::{Deserialize, Serialize};

use super::{Checked, Ctx, Finish, Piece, Placed, at, compose, counts, finish, grid, outline, pick, read, share, upper_left, weighted, within};
use crate::Error;
use crate::hand::crown::{crown, shade};
use crate::hand::pen::pen_line;
use crate::hand::{Hand, add, combine, mul, pt, region, rotate, union_all};
use crate::rng::Stream;

/// The broadleaf's generator.
pub const BROADLEAF: &str = "ink.broadleaf";
/// The conifer's generator.
pub const CONIFER: &str = "ink.conifer";
/// Both generators' version: what either draws for a seed and parameters changes only with it.
pub const VERSION: u32 = 1;

const ORDER: [(Role, PartKind); 4] =
    [(Role::Forest, PartKind::Fill), (Role::ForestShade, PartKind::Shade), (Role::Ink, PartKind::Shade), (Role::Ink, PartKind::Ink)];

/// A trunk's pen: a short taper, so it stands on the ground rather than on a point.
fn trunk_hand(hand: &Hand, times: f64) -> Hand {
    Hand { taper: 0.08, ..weighted(hand, times) }
}

/// `ink.broadleaf`'s parameters (quanta of the box unless said).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Broadleaf {
    pub slot: String,
    pub placed: Placed,
    pub hand: Hand,
    /// The crown's radius, as a share of the box's width, from and to.
    pub radius: [f64; 2],
    /// How many lobes ring the crown, from and to (3 to 32).
    pub lobes: [u32; 2],
    /// How high the crown's centre stands above the base, as a share of the box's height.
    pub centre: [f64; 2],
    /// How far the crown may lean off its trunk, as a share of its radius.
    pub lean: f64,
    /// How heavy the trunk's pen is, times the hand's.
    pub trunk: f64,
    /// How deep the shade's crescents are, as a share of the radius (0.16 or more).
    pub shade: [f64; 2],
    /// How many leaf ticks the shaded side has, from and to.
    pub ticks: [u32; 2],
}

impl Checked for Broadleaf {
    fn check(&self) -> Result<(), String> {
        self.placed.check(&self.slot)?;
        let [w, h] = self.placed.size.map(|s| s as f64);
        let base = self.placed.base_y as f64;
        // The crown and its pen stay inside the box: its top above the base by its centre's
        // height plus its radius, its side out from the middle by the trunk's stray, the lean and
        // the radius.
        let r = self.radius[1] * w;
        let fits = self.centre[1] * h + r + self.hand.weight / 2.0 <= base && 0.04 * w + self.lean * r + r + self.hand.weight / 2.0 <= w / 2.0;
        let checks = [
            (within(self.radius, 0.05, 0.5) && self.radius[0] > 0.0, "radius"),
            (counts(self.lobes, 3, 32), "lobes"),
            (within(self.centre, 0.1, 0.9) && fits, "centre"),
            (share(self.lean, 0.0, 0.5), "lean"),
            (share(self.trunk, 0.2, 4.0), "trunk"),
            (within(self.shade, 0.16, 0.5), "shade"),
            (counts(self.ticks, 0, 8), "ticks"),
        ];
        match checks.into_iter().find(|(ok, _)| !ok) {
            Some((_, what)) => Err(what.to_owned()),
            None => upper_left(&self.hand),
        }
    }
}

/// `ink.conifer`'s parameters (quanta of the box unless said).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Conifer {
    pub slot: String,
    pub placed: Placed,
    pub hand: Hand,
    /// How many tiers, from and to (2 to 6).
    pub tiers: [u32; 2],
    /// How high the top tier's apex stands above the base, as a share of the box's height.
    pub top: [f64; 2],
    /// How high the lowest tier's hem stands above the base, as a share of the box's height.
    pub skirt: [f64; 2],
    /// Half the widest tier's width, as a share of the box's width.
    pub width: [f64; 2],
    /// How many teeth each hem has, from and to.
    pub teeth: [u32; 2],
    /// How deep a hem's notches are, as a share of the tier's height.
    pub tooth: [f64; 2],
    /// How far each tier may stray off the tree's axis, as a share of the widest half-width.
    pub lean: f64,
    /// How heavy the trunk's pen is, times the hand's, from and to.
    pub trunk: [f64; 2],
}

impl Checked for Conifer {
    fn check(&self) -> Result<(), String> {
        self.placed.check(&self.slot)?;
        let [w, h] = self.placed.size.map(|s| s as f64);
        let base = self.placed.base_y as f64;
        let checks = [
            (counts(self.tiers, 2, 6), "tiers"),
            (within(self.top, 0.2, 1.0) && self.top[1] * h + self.hand.weight <= base, "top"),
            (within(self.skirt, 0.0, 0.5) && self.skirt[1] < self.top[0], "skirt"),
            // The widest tier (1.04 of `width` at most), strayed by the lean, and its pen inside
            // the sides.
            (within(self.width, 0.05, 0.5) && self.width[0] > 0.0 && (1.04 + self.lean) * self.width[1] * w + self.hand.weight / 2.0 <= w / 2.0, "width"),
            (counts(self.teeth, 1, 8), "teeth"),
            (within(self.tooth, 0.0, 0.4), "tooth"),
            (share(self.lean, 0.0, 0.3), "lean"),
            (within(self.trunk, 0.2, 4.0), "trunk"),
        ];
        match checks.into_iter().find(|(ok, _)| !ok) {
            Some((_, what)) => Err(what.to_owned()),
            None => upper_left(&self.hand),
        }
    }
}

pub(super) fn draw_broadleaf(params: &toml::Table, seed: Seed) -> Result<Symbol, Error> {
    broadleaf(&read::<Broadleaf>(BROADLEAF, params)?, seed)
}

pub(super) fn draw_conifer(params: &toml::Table, seed: Seed) -> Result<Symbol, Error> {
    conifer(&read::<Conifer>(CONIFER, params)?, seed)
}

/// The broadleaf of `seed` under `p`.
pub fn broadleaf(p: &Broadleaf, seed: Seed) -> Result<Symbol, Error> {
    let cx = Ctx { id: BROADLEAF, seed };
    let hand = &p.hand;
    let mut rng = Stream::new(BROADLEAF, seed);
    let [w, h] = p.placed.size.map(|s| s as f64);
    let base = p.placed.base_y as f64;
    let radius = w * rng.range(p.radius[0], p.radius[1]);
    let lobes = pick(&mut rng, p.lobes);
    let foot = w / 2.0 + rng.range(-0.04, 0.04) * w;
    let centre = [foot + rng.range(-p.lean, p.lean) * radius, base - rng.range(p.centre[0], p.centre[1]) * h];
    let crowned = crown(hand, &mut rng, pt(centre).map_err(|e| cx.hand(e))?, radius, lobes).map_err(|e| cx.hand(e))?;
    let body = crowned.region().clone();
    let dark = shade(hand, &crowned, radius * rng.range(p.shade[0], p.shade[1])).map_err(|e| cx.hand(e))?;
    let mut ticks = Vec::new();
    for _ in 0..pick(&mut rng, p.ticks) {
        // A small open "v" in the lower right of the crown, where the shade lies.
        let q = add(centre, mul(rotate([1.0, 0.0], rng.range(-0.05, 0.22)), radius * rng.range(0.4, 0.62)));
        let s = radius * rng.range(0.09, 0.13);
        let path =
            [pt(q), pt(add(q, [s, -0.9 * s])), pt(add(q, [2.0 * s, -0.2 * s]))].into_iter().collect::<Result<Vec<GridPoint>, _>>().map_err(|e| cx.hand(e))?;
        ticks.push(pen_line(&weighted(hand, 0.55), &mut rng, &path).map_err(|e| cx.hand(e))?);
    }
    let ticks = combine(&union_all(ticks).map_err(|e| cx.hand(e))?, &body, BoolOp::Intersection).map_err(|e| cx.hand(e))?;
    let ink = outline(cx, hand, &mut rng, &body)?;
    let bend = rng.range(-0.3, 0.3) * hand.weight;
    let trunk = pen_line(&trunk_hand(hand, p.trunk), &mut rng, &[at(foot + bend, centre[1]), at(foot, base)]).map_err(|e| cx.hand(e))?;
    let pieces = vec![
        Piece { body: MultiPolygon::empty(), layers: vec![(Role::Ink, PartKind::Ink, trunk)] },
        Piece {
            body: body.clone(),
            layers: vec![
                (Role::Forest, PartKind::Fill, body),
                (Role::ForestShade, PartKind::Shade, dark),
                (Role::Ink, PartKind::Shade, ticks),
                (Role::Ink, PartKind::Ink, ink),
            ],
        },
    ];
    let parts = compose(cx, pieces, &ORDER)?;
    let feet = [grid(centre[0] - radius), grid(centre[0] + radius)];
    finish(cx, Finish { slot: &p.slot, placed: &p.placed, view: hand.view, feet, anchor_x: grid(foot) }, parts)
}

/// The conifer of `seed` under `p`.
pub fn conifer(p: &Conifer, seed: Seed) -> Result<Symbol, Error> {
    let cx = Ctx { id: CONIFER, seed };
    let hand = &p.hand;
    let mut rng = Stream::new(CONIFER, seed);
    let [w, h] = p.placed.size.map(|s| s as f64);
    let base = p.placed.base_y as f64;
    let n = pick(&mut rng, p.tiers);
    let apex = base - rng.range(p.top[0], p.top[1]) * h;
    let hem = base - rng.range(p.skirt[0], p.skirt[1]) * h;
    let widest = rng.range(p.width[0], p.width[1]) * w;
    let axis = w / 2.0;
    // Tiers overlap: each starts 0.8 of a step below the last and is 1.3 steps tall, so the
    // lowest ends at the hem.
    let step = (hem - apex) / (0.8 * f64::from(n - 1) + 1.3);
    let mut tiers = Vec::with_capacity(n as usize);
    let (mut left, mut right) = (axis, axis);
    for i in 0..n {
        let top = apex + 0.8 * step * f64::from(i);
        let bottom = (top + 1.3 * step * rng.range(0.95, 1.05)).min(hem + 0.05 * step);
        let half = widest * (0.45 + 0.55 * f64::from(i + 1) / f64::from(n)) * rng.range(0.92, 1.04);
        let x = axis + rng.range(-p.lean, p.lean) * widest;
        left = left.min(x - half);
        right = right.max(x + half);
        tiers.push(tier(cx, hand, &mut rng, p, [x, top], bottom, half)?);
    }
    let bend = rng.range(-0.3, 0.3) * hand.weight;
    let heavy = rng.range(p.trunk[0], p.trunk[1]);
    let trunk = pen_line(&trunk_hand(hand, heavy), &mut rng, &[at(axis, hem - 0.4 * step), at(axis + bend, base)]).map_err(|e| cx.hand(e))?;
    // Back to front: the trunk, then the lowest tier up to the top.
    let mut pieces = vec![Piece { body: MultiPolygon::empty(), layers: vec![(Role::Ink, PartKind::Ink, trunk)] }];
    pieces.extend(tiers.into_iter().rev());
    let parts = compose(cx, pieces, &ORDER)?;
    finish(cx, Finish { slot: &p.slot, placed: &p.placed, view: hand.view, feet: [grid(left), grid(right)], anchor_x: grid(axis) }, parts)
}

/// One tier from its apex down to its hem at `bottom`, `half` wide each side (see the
/// [module](self) docs).
fn tier(cx: Ctx, hand: &Hand, rng: &mut Stream, p: &Conifer, apex: [f64; 2], bottom: f64, half: f64) -> Result<Piece, Error> {
    let [x, top] = apex;
    let tall = bottom - top;
    let teeth = pick(rng, p.teeth);
    let depth = rng.range(p.tooth[0], p.tooth[1]) * tall;
    let shoulder = |rng: &mut Stream, side: f64| [x + side * half * rng.range(0.5, 0.6), top + tall * rng.range(0.58, 0.66)];
    let mut points = vec![apex, shoulder(rng, 1.0)];
    // The hem from right to left, notched between its teeth.
    let cuts = 2 * teeth;
    for j in 0..=cuts {
        let along = x + half - 2.0 * half * f64::from(j) / f64::from(cuts);
        let lift = if j % 2 == 1 { depth * rng.range(0.8, 1.2) } else { 0.0 };
        points.push([along, bottom - lift + rng.range(-0.04, 0.04) * depth]);
    }
    points.push(shoulder(rng, -1.0));
    let ring = points.iter().map(|&q| pt(q)).collect::<Result<Vec<GridPoint>, _>>().map_err(|e| cx.hand(e))?;
    let body = region(&[&ring]).map_err(|e| cx.hand(e))?;
    // The face away from the light: right of a line from the apex down the tier's middle.
    let foot = x + rng.range(-0.08, 0.08) * half;
    let reach = tall + 2.0 * half;
    let side = region(&[[at(x, top), at(foot, bottom + reach), at(x + half + reach, bottom + reach), at(x + half + reach, top - reach), at(x, top - reach)]])
        .map_err(|e| cx.hand(e))?;
    let dark = combine(&body, &side, BoolOp::Intersection).map_err(|e| cx.hand(e))?;
    let mut path = ring.clone();
    path.extend(ring.first().copied());
    let ink = pen_line(&weighted(hand, 0.9), rng, &path).map_err(|e| cx.hand(e))?;
    Ok(Piece {
        body: body.clone(),
        layers: vec![(Role::Forest, PartKind::Fill, body), (Role::ForestShade, PartKind::Shade, dark), (Role::Ink, PartKind::Ink, ink)],
    })
}
