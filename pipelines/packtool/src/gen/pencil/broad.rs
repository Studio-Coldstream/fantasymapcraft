//! `pencil.massif` and `pencil.mound`: broad, low terrain for the Pencil theme beside its tall peaks and open hills (D272:
//! the owner asked for flatter mountains and better hills), seen obliquely, the light from the upper left.
//!
//! **A massif** is a mountain two and a half to four times as wide as it is high. Its crest breaks at a shoulder on either
//! side of the summit, now and then with a lesser top; from the summit and from each shoulder a ridge winds down towards the
//! foot, and the side of each ridge away from the light is hatched with short strokes that lengthen towards the middle of the
//! ridge. The far face is smudged. It has no line along the ground, so rows of them overlap as a range.
//!
//! **A mound** is a rounded hill: a light line over a low dome, heavier on the side away from the light and open at the
//! feet, that side smudged, with a few short strokes that follow the slope down. Now and then another stands behind it.
//!
//! Parts, footprint and anchor are [`super::terrain`]'s.

use fantasymapcraft_base::Seed;
use fantasymapcraft_geom::{BoolOp, GridPoint, MultiPolygon};
use fantasymapcraft_pack::{PartKind, Role, Symbol};
use serde::{Deserialize, Serialize};

use super::super::ink::mountain::{jagged, right_of};
use super::super::ink::{Checked, Ctx, Finish, Placed, counts, finish, grid, pick, share, within};
use super::{ACCENT, CONSTRUCTION, ORDER, Piece, Touch, checked, closed, compose, hand_err, head, params, press, restate, shifted, smudge, stroke};
use crate::Error;
use crate::hand::pen::pen_line;
use crate::hand::{Hand, V, combine, lerp, region, union_all, v};
use crate::rng::Stream;

/// The broad mountain's generator.
pub const MASSIF: &str = "pencil.massif";
/// The rounded hill's generator.
pub const MOUND: &str = "pencil.mound";
/// Both generators' version.
pub const VERSION: u32 = 1;

/// `pencil.massif`'s parameters (quanta of the box unless said).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Massif {
    pub slot: String,
    pub placed: Placed,
    pub hand: Hand,
    pub touch: Touch,
    /// The base's width, from and to.
    pub width: [f64; 2],
    /// The summit's height as a share of the width, from and to.
    pub aspect: [f64; 2],
    /// How far the summit may lean from the middle, as a share of half the width.
    pub lean: f64,
    /// How high the shoulders stand, as a share of the summit's height.
    pub shoulder: [f64; 2],
    /// The chance of a dip before the summit, which makes a lesser top of the shoulder.
    pub twin: f64,
    /// How rough the crest and ridges are, as a share of their length.
    pub jag: f64,
    /// How many hatch strokes hang from a ridge, from and to.
    pub hatches: [u32; 2],
    /// The longest hatch stroke, as a share of the height.
    pub fall: f64,
}

impl Checked for Massif {
    fn check(&self) -> Result<(), String> {
        self.placed.check(&self.slot)?;
        let margin = self.hand.weight * (1.0 + self.touch.press);
        let checks = [
            (within(self.width, 1024.0, self.placed.size[0] as f64 - 2.0 * margin), "width"),
            (within(self.aspect, 0.1, 1.0) && self.width[1] * self.aspect[1] <= self.placed.base_y as f64 - margin, "aspect"),
            (share(self.lean, 0.0, 0.4), "lean"),
            (within(self.shoulder, 0.3, 0.9), "shoulder"),
            (share(self.twin, 0.0, 1.0), "twin"),
            (share(self.jag, 0.0, 0.2), "jag"),
            (counts(self.hatches, 1, 24), "hatches"),
            (share(self.fall, 0.05, 0.8), "fall"),
        ];
        if let Some((_, what)) = checks.into_iter().find(|(ok, _)| !ok) {
            return Err(what.to_owned());
        }
        checked(&self.hand, &self.touch)
    }
}

/// `pencil.mound`'s parameters (quanta of the box unless said).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Mound {
    pub slot: String,
    pub placed: Placed,
    pub hand: Hand,
    pub touch: Touch,
    /// The dome's base width, from and to.
    pub width: [f64; 2],
    /// Its height as a share of its width, from and to.
    pub aspect: [f64; 2],
    /// How far the crest may lean from the middle, as a share of the half-width (either side).
    pub lean: f64,
    /// The chance of another behind it.
    pub twin: f64,
    /// How many strokes follow the slope down its shaded side, from and to.
    pub strokes: [u32; 2],
}

impl Checked for Mound {
    fn check(&self) -> Result<(), String> {
        self.placed.check(&self.slot)?;
        let margin = 2.0 * self.hand.weight;
        // One behind reaches past the first by up to half its width on either side.
        let checks = [
            (within(self.width, 1024.0, (self.placed.size[0] as f64 - 2.0 * margin) / 1.5), "width"),
            (within(self.aspect, 0.1, 0.6) && self.width[1] * self.aspect[1] <= self.placed.base_y as f64 - margin, "aspect"),
            (share(self.lean, 0.0, 0.4), "lean"),
            (share(self.twin, 0.0, 1.0), "twin"),
            (counts(self.strokes, 0, 16), "strokes"),
        ];
        if let Some((_, what)) = checks.into_iter().find(|(ok, _)| !ok) {
            return Err(what.to_owned());
        }
        checked(&self.hand, &self.touch)
    }
}

pub(super) fn draw_massif(table: &toml::Table, seed: Seed) -> Result<Symbol, Error> {
    massif_symbol(&params::<Massif>(MASSIF, table)?, seed)
}

pub(super) fn draw_mound(table: &toml::Table, seed: Seed) -> Result<Symbol, Error> {
    mound_symbol(&params::<Mound>(MOUND, table)?, seed)
}

/// A lighter or heavier pen of the same hand.
fn pen(hand: &Hand, times: f64) -> Hand {
    Hand { weight: hand.weight * times, ..hand.clone() }
}

/// The point `share` of the way along `path`'s points.
fn along(path: &[GridPoint], share: f64) -> Option<V> {
    let at = share.clamp(0.0, 1.0) * path.len().saturating_sub(1) as f64;
    let i = at as usize;
    let a = v(*path.get(i)?);
    Some(path.get(i + 1).map_or(a, |&b| lerp(a, v(b), at - i as f64)))
}

/// Draws a massif: `p` with `seed`.
pub fn massif_symbol(p: &Massif, seed: Seed) -> Result<Symbol, Error> {
    super::valid(MASSIF, p)?;
    let cx = Ctx { id: MASSIF, seed };
    let e = hand_err(cx);
    let mut rng = Stream::new(MASSIF, seed);
    let rng = &mut rng;
    let hand = &p.hand;
    let base = p.placed.base_y as f64;
    let width = rng.range(p.width[0], p.width[1]);
    let height = width * rng.range(p.aspect[0], p.aspect[1]);
    let middle = p.placed.size[0] as f64 / 2.0;
    let (x0, x1) = (middle - width / 2.0, middle + width / 2.0);
    let summit = [middle + rng.range(-p.lean, p.lean) * width / 2.0, base - height];

    // The crest: foot, shoulder, (a dip,) summit, shoulder, foot.
    let shoulder = |rng: &mut Stream, foot: f64| [lerp([foot, 0.0], summit, rng.range(0.42, 0.62))[0], base - height * rng.range(p.shoulder[0], p.shoulder[1])];
    let (sl, sr) = (shoulder(rng, x0), shoulder(rng, x1));
    let mut lit = vec![[x0, base], sl];
    if rng.unit() < p.twin {
        lit.push([lerp(sl, summit, rng.range(0.3, 0.45))[0], sl[1] + height * rng.range(0.05, 0.12)]);
    }
    lit.push(summit);
    let lit = jagged(cx, rng, p.jag, &lit)?;
    let far = jagged(cx, rng, p.jag, &[summit, sr, [x1, base]])?;
    let outline: Vec<GridPoint> = lit.iter().chain(far.iter().skip(1)).copied().collect();
    let body = region(&[&outline]).map_err(&e)?;

    // The ridges: from the summit nearly to the foot, from the shoulders part of the way.
    let mut ridge = |from: V, slant: f64, drop: f64| {
        let end = [from[0] + slant * width, from[1] + drop * (base - from[1])];
        let bend = lerp(from, end, rng.range(0.4, 0.6));
        jagged(cx, rng, p.jag * 1.6, &[from, [bend[0] - 0.35 * slant * width, bend[1]], end])
    };
    let spur = ridge(summit, 0.12, 0.94)?;
    let ridges = [ridge(sl, 0.09, 0.72)?, spur.clone(), ridge(sr, 0.05, 0.62)?];

    let reach = height + width;
    let beyond = [[x1 + reach, base], [x1 + reach, summit[1] - reach], [summit[0], summit[1] - reach]];
    // The spur ends above the ground: its face runs on down to it.
    let mut to_ground = spur.clone();
    if let Some(&q) = spur.last() {
        to_ground.push(crate::hand::pt([q.x as f64, base]).map_err(&e)?);
    }
    let face = right_of(cx, &body, &to_ground, &beyond)?;
    let bands = smudge(hand, rng, &p.touch, &face).map_err(&e)?;

    // Hatching hangs from each ridge on the side away from the light, longest in the middle.
    let mut hatches = Vec::new();
    for (path, share) in ridges.iter().zip([0.75, 1.0, 0.7]) {
        let n = pick(rng, p.hatches);
        for i in 0..n {
            let t = (f64::from(i) + rng.range(0.2, 0.8)) / f64::from(n);
            let Some(q) = along(path, 0.04 + 0.92 * t) else { continue };
            let long = height * p.fall * share * (0.35 + 2.6 * t * (1.0 - t)) * rng.range(0.7, 1.15);
            hatches.push(stroke(hand, rng, q, [q[0] + 0.86 * long, q[1] + 0.5 * long], 0.36).map_err(&e)?);
        }
    }
    let hatches = combine(&union_all(hatches).map_err(&e)?, &body, BoolOp::Intersection).map_err(&e)?;

    let mut lines = vec![pen_line(&pen(hand, 0.8), rng, &lit).map_err(&e)?, pen_line(hand, rng, &far).map_err(&e)?];
    for (path, times) in ridges.iter().zip([0.42, 0.55, 0.4]) {
        lines.push(pen_line(&pen(hand, times), rng, path).map_err(&e)?);
    }
    let restated = restate(hand, rng, &p.touch, &far).map_err(&e)?.unwrap_or_else(MultiPolygon::empty);
    let pressed = press(hand, rng, &p.touch, &head(&far, 0.14)).map_err(&e)?;
    let piece = Piece {
        body: body.clone(),
        layers: vec![
            ((Role::Ground, PartKind::Fill, 0), body),
            ((Role::Ink, PartKind::Shade, 0), hatches),
            ((Role::Ink, PartKind::Ink, 0), union_all(lines).map_err(&e)?),
            (ACCENT, pressed),
            (CONSTRUCTION, restated),
        ],
    }
    .smudged(bands);
    let parts = compose(cx, vec![piece], &ORDER)?;
    finish(cx, Finish { slot: &p.slot, placed: &p.placed, view: hand.view, feet: [grid(x0), grid(x1)], anchor_x: grid(middle) }, parts)
}

/// Where a mound stands.
struct Dome {
    centre: f64,
    base: f64,
    width: f64,
    height: f64,
}

/// Draws a mound: `p` with `seed`.
pub fn mound_symbol(p: &Mound, seed: Seed) -> Result<Symbol, Error> {
    super::valid(MOUND, p)?;
    let cx = Ctx { id: MOUND, seed };
    let mut rng = Stream::new(MOUND, seed);
    let base = p.placed.base_y as f64;
    let middle = p.placed.size[0] as f64 / 2.0;
    let width = rng.range(p.width[0], p.width[1]);
    let height = width * rng.range(p.aspect[0], p.aspect[1]);
    let mut domes = Vec::with_capacity(2);
    let (mut left, mut right) = (middle - width / 2.0, middle + width / 2.0);
    if rng.unit() < p.twin {
        let side = if rng.unit() < 0.5 { -1.0 } else { 1.0 };
        let w = width * rng.range(0.55, 0.8);
        let centre = middle + side * width * rng.range(0.24, 0.34);
        let back = Dome { centre, base: base - 0.12 * height, width: w, height: height * rng.range(0.85, 1.0) };
        left = left.min(centre - w / 2.0);
        right = right.max(centre + w / 2.0);
        domes.push(dome(cx, p, &mut rng, &back)?);
    }
    domes.push(dome(cx, p, &mut rng, &Dome { centre: middle, base, width, height })?);
    let parts = compose(cx, domes, &ORDER)?;
    finish(cx, Finish { slot: &p.slot, placed: &p.placed, view: p.hand.view, feet: [grid(left), grid(right)], anchor_x: grid(middle) }, parts)
}

/// One dome (see the [module](self) docs).
fn dome(cx: Ctx, p: &Mound, rng: &mut Stream, d: &Dome) -> Result<Piece, Error> {
    let e = hand_err(cx);
    let hand = &p.hand;
    let lean = rng.range(-p.lean, p.lean);
    const N: usize = 32;
    // `u` runs from −1 to 1 across the dome; `depth` from 0 on its outline to 1 on the ground below. The slope eases into the
    // ground at both feet, as grown-over ground does.
    let at = |u: f64, depth: f64| {
        let lift = (1.0 - u * u) * (0.72 + 0.28 * (1.0 - u * u));
        [d.centre + (u + lean * (1.0 - u * u)) * d.width / 2.0, d.base - d.height * lift * (1.0 - depth)]
    };
    let profile: Vec<V> = (0..=N).map(|i| at(-1.0 + 2.0 * i as f64 / N as f64, 0.0)).collect();
    let body = closed(cx, &profile)?;
    let line = |from: usize, to: usize| profile[from..to].iter().map(|&q| crate::hand::pt(q)).collect::<Result<Vec<GridPoint>, _>>();
    let (lit, dark) = (line(2, N / 2 + 1).map_err(&e)?, line(N / 2, N - 1).map_err(&e)?);

    // The side away from the light: what the dome moved towards the light no longer covers, a crescent along its far edge.
    let lit_side = shifted(&body, [-0.3 * d.width, 0.06 * d.height]).map_err(&e)?;
    let shaded = combine(&body, &lit_side, BoolOp::Difference).map_err(&e)?;
    let bands = smudge(hand, rng, &p.touch, &shaded).map_err(&e)?;

    // Strokes that follow the slope: each starts under the outline and falls outwards.
    let n = pick(rng, p.strokes);
    let mut strokes = Vec::with_capacity(n as usize);
    for i in 0..n {
        let u = 0.2 + 0.62 * (f64::from(i) + rng.range(0.15, 0.85)) / f64::from(n);
        let depth = rng.range(0.1, 0.35);
        let end = at((u + 0.12).min(0.95), depth + rng.range(0.25, 0.45));
        strokes.push(stroke(hand, rng, at(u, depth), end, 0.45).map_err(&e)?);
    }
    let strokes = combine(&union_all(strokes).map_err(&e)?, &body, BoolOp::Intersection).map_err(&e)?;
    let lines = vec![pen_line(&pen(hand, 0.6), rng, &lit).map_err(&e)?, pen_line(&pen(hand, 0.85), rng, &dark).map_err(&e)?];
    let restated = restate(&pen(hand, 0.8), rng, &p.touch, &dark).map_err(&e)?.unwrap_or_else(MultiPolygon::empty);
    Ok(Piece {
        body: body.clone(),
        layers: vec![
            ((Role::Ground, PartKind::Fill, 0), body),
            ((Role::Ink, PartKind::Shade, 0), strokes),
            ((Role::Ink, PartKind::Ink, 0), union_all(lines).map_err(&e)?),
            (CONSTRUCTION, restated),
        ],
    }
    .smudged(bands))
}
