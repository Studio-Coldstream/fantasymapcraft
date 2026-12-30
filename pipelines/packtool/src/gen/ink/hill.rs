//! `ink.hill`: Parchment's hills, low domes seen obliquely, the light from the upper left.
//!
//! **A hump** is a dome on a level base, from two cubic Béziers that meet at its crest with a
//! level tangent; the seed picks its width, its height as a share of the width (low and broad to
//! steep), its lean and how full each shoulder is, each shoulder apart. Now and then (the `twin`
//! chance) a lesser hump stands behind it, to one side, of its own proportions, its base a little
//! higher on the page (within the footprint's band) and its foot hidden where the front one
//! stands; now and then (`second`) another stands behind on the other side.
//!
//! **Inside the box**: [`Params`]' check refuses numbers that could put a hump's foot, crest or
//! pen (at its weight, not its wobble) past the box's sides or top; `check`'s relation "not cut by
//! its box" holds the drawings themselves.
//!
//! - `ground` (fill): the dome.
//! - `shade` (shade): the face away from the light: the dome right of a spur, a curve from the
//!   crest bowing down to the base between the crest and the right foot (a face, never a moved
//!   copy of the dome; N53).
//! - `ink` (shade): a few hatch clusters from the shaded flank, down and to the left, cut to the
//!   face.
//! - `ink` (ink): the outline, a pen line from foot to foot over the crest, thinning at the feet.
//!
//! The footprint is a band across the base from the outermost feet; the anchor is the middle of
//! the box on the base.

use fantasymapcraft_base::{Limits, Seed};
use fantasymapcraft_geom::{BoolOp, GridPoint, flatten_cubic};
use fantasymapcraft_pack::{PartKind, Role, Symbol};
use serde::{Deserialize, Serialize};

use super::{Checked, Ctx, Finish, Piece, Placed, at, compose, finish, grid, read, share, upper_left, within};
use crate::Error;
use crate::hand::hatch::hatch;
use crate::hand::pen::pen_line;
use crate::hand::{Hand, V, combine, region};
use crate::rng::Stream;

/// The generator's id.
pub const ID: &str = "ink.hill";
/// The generator's version: what it draws for a seed and parameters changes only with it.
pub const VERSION: u32 = 1;

const ORDER: [(Role, PartKind); 4] = [(Role::Ground, PartKind::Fill), (Role::Shade, PartKind::Shade), (Role::Ink, PartKind::Shade), (Role::Ink, PartKind::Ink)];

/// Which way hatch strokes run from the shaded flank.
const FALL: V = [-0.6, 1.0];

/// `ink.hill`'s parameters (quanta of the box unless said).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Params {
    pub slot: String,
    pub placed: Placed,
    pub hand: Hand,
    /// The front hump's base width, from and to.
    pub width: [f64; 2],
    /// Its height above the base, as a share of its width, from and to.
    pub aspect: [f64; 2],
    /// How far its crest may lean from the middle, as a share of half the width.
    pub lean: f64,
    /// How far each shoulder's handles reach, as shares of its half of the base and of the
    /// height, from and to.
    pub shoulder: [f64; 2],
    /// Where the spur meets the base, as a share of the way from below the crest to the right
    /// foot.
    pub spur: [f64; 2],
    /// How long hatch strokes are, as a share of the hump's height.
    pub hatch: [f64; 2],
    /// The chance of a lesser hump behind.
    pub twin: f64,
    /// The chance, when there is one, of another behind on the other side.
    pub second: f64,
    /// A lesser hump's width as a share of the front hump's, from and to (its height is its own
    /// width times a draw of `aspect`).
    pub twin_size: [f64; 2],
    /// How far its middle stands from the front one's, as a share of the front one's width.
    pub twin_offset: [f64; 2],
    /// How much higher on the page its base stands, as a share of the front hump's height (at
    /// most the footprint's reach above the base).
    pub twin_lift: f64,
}

impl Checked for Params {
    fn check(&self) -> Result<(), String> {
        self.placed.check(&self.slot)?;
        let (w, base) = (self.placed.size[0] as f64, self.placed.base_y as f64);
        let pen = self.hand.weight;
        // The widest front hump, and the farthest lesser one, stay a pen's width inside the
        // sides; the tallest, lifted, inside the top; a lifted base inside the footprint's band.
        let half = w / 2.0 - pen;
        let tallest = self.width[1] * self.aspect[1];
        let checks = [
            (within(self.width, 1024.0, w) && self.width[1] / 2.0 <= half, "width"),
            (within(self.aspect, 0.05, 1.0) && self.aspect[0] > 0.0 && tallest * (1.0 + self.twin_lift) <= base - pen, "aspect"),
            (share(self.lean, 0.0, 0.5), "lean"),
            (within(self.shoulder, 0.0, 1.0), "shoulder"),
            (within(self.spur, 0.05, 0.9), "spur"),
            (within(self.hatch, 0.02, 0.8) && self.hatch[0] > 0.0, "hatch"),
            (share(self.twin, 0.0, 1.0), "twin"),
            (share(self.second, 0.0, 1.0), "second"),
            (within(self.twin_size, 0.3, 1.0) && self.twin_size[0] > 0.0, "twin_size"),
            (within(self.twin_offset, 0.0, 0.6) && self.width[1] * (self.twin_offset[1] + self.twin_size[1] / 2.0) <= half, "twin_offset"),
            (share(self.twin_lift, 0.0, 0.5) && self.twin_lift * tallest <= self.placed.footprint as f64, "twin_lift"),
        ];
        match checks.into_iter().find(|(ok, _)| !ok) {
            Some((_, what)) => Err(what.to_owned()),
            None => upper_left(&self.hand),
        }
    }
}

pub(super) fn draw(params: &toml::Table, seed: Seed) -> Result<Symbol, Error> {
    generate(&read::<Params>(ID, params)?, seed)
}

/// The hill of `seed` under `p`.
pub fn generate(p: &Params, seed: Seed) -> Result<Symbol, Error> {
    let cx = Ctx { id: ID, seed };
    let mut rng = Stream::new(ID, seed);
    let mid = p.placed.size[0] as f64 / 2.0;
    let base = p.placed.base_y as f64;
    let width = rng.range(p.width[0], p.width[1]);
    let height = width * rng.range(p.aspect[0], p.aspect[1]);
    let front = Hump { x0: mid - width / 2.0, x1: mid + width / 2.0, crest: mid + rng.range(-p.lean, p.lean) * width / 2.0, base, height };
    let mut humps = vec![front];
    if rng.unit() < p.twin {
        let first = if rng.unit() < 0.5 { -1.0 } else { 1.0 };
        let sides = if rng.unit() < p.second { vec![first, -first] } else { vec![first] };
        for side in sides {
            let w = width * rng.range(p.twin_size[0], p.twin_size[1]);
            let h = (w * rng.range(p.aspect[0], p.aspect[1])).min(height);
            let middle = mid + side * rng.range(p.twin_offset[0], p.twin_offset[1]) * width;
            let crest = middle + rng.range(-p.lean, p.lean) * w / 2.0;
            humps.insert(0, Hump { x0: middle - w / 2.0, x1: middle + w / 2.0, crest, base: base - p.twin_lift * height, height: h });
        }
    }
    let feet = [humps.iter().map(|h| grid(h.x0)).min().unwrap_or(0), humps.iter().map(|h| grid(h.x1)).max().unwrap_or(0)];
    let mut pieces = Vec::with_capacity(humps.len());
    for h in &humps {
        pieces.push(hump(cx, &p.hand, &mut rng, p, h)?);
    }
    let parts = compose(cx, pieces, &ORDER)?;
    finish(cx, Finish { slot: &p.slot, placed: &p.placed, view: p.hand.view, feet, anchor_x: grid(mid) }, parts)
}

/// Where a hump stands: its feet, its crest's `x`, its base and its height.
struct Hump {
    x0: f64,
    x1: f64,
    crest: f64,
    base: f64,
    height: f64,
}

/// One hump (see the [module](self) docs) as a piece.
fn hump(cx: Ctx, hand: &Hand, rng: &mut Stream, p: &Params, h: &Hump) -> Result<Piece, Error> {
    let (limits, tolerance) = (Limits::default(), hand.tolerance());
    let top = h.base - h.height;
    let mut shoulder = || (rng.range(p.shoulder[0], p.shoulder[1]), rng.range(p.shoulder[0], p.shoulder[1]));
    let ((reach_l, lift_l), (reach_r, lift_r)) = (shoulder(), shoulder());
    let (x0, x1, c, base) = (h.x0, h.x1, h.crest, h.base);
    let left = flatten_cubic(
        [at(x0, base), at(x0 + (c - x0) * reach_l, base - h.height * lift_l), at(c - (c - x0) * reach_l, top), at(c, top)],
        tolerance,
        256,
        &limits,
    )
    .map_err(|e| cx.geom(e))?;
    let right = flatten_cubic(
        [at(c, top), at(c + (x1 - c) * reach_r, top), at(x1 - (x1 - c) * reach_r, base - h.height * lift_r), at(x1, base)],
        tolerance,
        256,
        &limits,
    )
    .map_err(|e| cx.geom(e))?;
    let dome: Vec<GridPoint> = left.iter().chain(right.iter().skip(1)).copied().collect();
    let body = region(&[&dome]).map_err(|e| cx.hand(e))?;

    // The face away from the light: right of a spur bowing from the crest to the base.
    let foot = c + rng.range(p.spur[0], p.spur[1]) * (x1 - c);
    let bow = rng.range(0.25, 0.45);
    let spur =
        flatten_cubic([at(c, top), at(c + (foot - c) * bow, top + h.height * 0.45), at(foot, base - h.height * bow), at(foot, base)], tolerance, 256, &limits)
            .map_err(|e| cx.geom(e))?;
    let reach = h.height + (x1 - x0);
    let mut ring = spur;
    ring.extend([at(x1 + reach, base), at(x1 + reach, top - reach), at(c, top - reach)]);
    let shade = combine(&body, &region(&[ring]).map_err(|e| cx.hand(e))?, BoolOp::Intersection).map_err(|e| cx.hand(e))?;
    let hatching = hatch(hand, rng, &right, FALL, [p.hatch[0] * h.height, p.hatch[1] * h.height]).map_err(|e| cx.hand(e))?;
    let hatching = combine(&hatching.region, &shade, BoolOp::Intersection).map_err(|e| cx.hand(e))?;
    let outline = pen_line(hand, rng, &dome).map_err(|e| cx.hand(e))?;
    Ok(Piece {
        body: body.clone(),
        layers: vec![
            (Role::Ground, PartKind::Fill, body),
            (Role::Shade, PartKind::Shade, shade),
            (Role::Ink, PartKind::Shade, hatching),
            (Role::Ink, PartKind::Ink, outline),
        ],
    })
}
