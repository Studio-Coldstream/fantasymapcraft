//! `pencil.mountain`, `pencil.range` and `pencil.hill`: the Pencil theme's terrain, seen
//! obliquely, the light from the upper left (plan 09 §5, "Mountains and ranges", "Hills").
//!
//! **A peak** has W1's geometry ([`super::super::ink::mountain`]'s knees, roughened flanks, lesser
//! summit now and then, spur and face; its [`Face`] parameters), drawn in the pencil's way: the lit
//! flank at a lighter pen than the shaded one, the shaded flank now and then restated, the summit
//! pressed dark, three to six hatch strokes down the fall line cut to the face, and the face
//! smudged, darkest at the ridge and fading before the foot. The lit flank is left white.
//!
//! **Range pieces** are three such peaks that overlap, the taller further back, each piece's back
//! peaks hidden where the front ones stand, as W1's: a `left` piece rises, a `right` one falls, a
//! `middle` one is tall throughout.
//!
//! **A hill** is a low dome drawn as one arc that does not close at the ground, one shoulder
//! higher, its crest leaning either way; a spur from its crest bounds its shaded face, smudged, with two to four short ticks down
//! its shaded flank. Now and then (`twin`) a lesser hump stands behind it.
//!
//! Parts (see [`super`]'s table): `ground` fill (the body), `shade` bands, `ink` shade (hatching,
//! ticks), `ink` ink (lines), `ink` accent (the pressed summit). The footprint is a band across
//! the base from the outermost feet; the anchor is the middle of the box on the base.

use fantasymapcraft_base::Seed;
use fantasymapcraft_geom::{BoolOp, GridPoint, MultiPolygon};
use fantasymapcraft_pack::{PartKind, Role, Symbol};
use serde::{Deserialize, Serialize};

use super::super::ink::mountain::{Face, Side, jagged, knee, right_of};
use super::super::ink::{Checked, Ctx, Finish, Placed, finish, grid, share, within};
use super::{ACCENT, CONSTRUCTION, ORDER, Piece, Touch, checked, compose, hand_err, head, params, press, restate, smudge, stroke};
use crate::Error;
use crate::hand::hatch::hatch;
use crate::hand::pen::pen_line;
use crate::hand::{Hand, V, combine, region, union_all};
use crate::rng::Stream;

/// The lone peak's generator.
pub const PEAK: &str = "pencil.mountain";
/// The range pieces' generator.
pub const RANGE: &str = "pencil.range";
/// The hill's generator.
pub const HILL: &str = "pencil.hill";
/// The three generators' version.
pub const VERSION: u32 = 1;

/// Which way hatch strokes run from a shaded flank: down and to the left, into the face.
const FALL: V = [-0.8, 1.0];

/// `pencil.mountain`'s parameters (quanta of the box unless said).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Peak {
    pub slot: String,
    pub placed: Placed,
    pub hand: Hand,
    pub touch: Touch,
    /// The base's width, from and to.
    pub width: [f64; 2],
    /// The summit's height above the base, from and to.
    pub height: [f64; 2],
    /// How far the summit may lean from the middle, as a share of half the width.
    pub lean: f64,
    pub face: Face,
}

impl Checked for Peak {
    fn check(&self) -> Result<(), String> {
        self.placed.check(&self.slot)?;
        let w = self.placed.size[0] as f64;
        // Feet and summit inside the box's sides and top, with room for the pressed summit.
        let margin = self.hand.weight * (1.0 + self.touch.press);
        let checks = [
            (within(self.width, 1024.0, w) && self.width[1] / 2.0 + margin <= w / 2.0, "width"),
            (within(self.height, 1024.0, self.placed.base_y as f64 - margin), "height"),
            (share(self.lean, 0.0, 0.5), "lean"),
        ];
        if let Some((_, what)) = checks.into_iter().find(|(ok, _)| !ok) {
            return Err(what.to_owned());
        }
        self.face.check()?;
        checked(&self.hand, &self.touch)
    }
}

/// `pencil.range`'s parameters (quanta of the box unless said), as `ink.range`'s.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Range {
    pub slot: String,
    pub placed: Placed,
    pub hand: Hand,
    pub touch: Touch,
    pub piece: Side,
    /// The tallest peak's height above the base, from and to.
    pub height: [f64; 2],
    /// The lowest peak of a left or right piece, as a share of the tallest.
    pub low: [f64; 2],
    /// The other peaks, as a share of the tallest.
    pub high: [f64; 2],
    /// Each peak's base width as a share of its height.
    pub aspect: [f64; 2],
    /// How much two neighbours overlap, as a share of the narrower's width.
    pub overlap: [f64; 2],
    /// How much higher on the page each step back sets a peak's base, as a share of the box's height.
    pub depth: f64,
    /// How far each summit may lean from its peak's middle, as a share of half its width.
    pub lean: f64,
    pub face: Face,
}

impl Checked for Range {
    fn check(&self) -> Result<(), String> {
        self.placed.check(&self.slot)?;
        let h = self.placed.size[1] as f64;
        let checks = [
            (within(self.height, 1024.0, self.placed.base_y as f64), "height"),
            (within(self.low, 0.2, 1.0), "low"),
            (within(self.high, 0.2, 1.0), "high"),
            (within(self.aspect, 0.5, 4.0), "aspect"),
            (within(self.overlap, 0.0, 0.8), "overlap"),
            (share(self.depth, 0.0, 0.1) && 2.0 * self.depth * h <= self.placed.footprint as f64, "depth"),
            (share(self.lean, 0.0, 0.5), "lean"),
            // The tallest peak, raised two steps back and pressed, still inside the box.
            (self.height[1] + 2.0 * self.depth * h + self.hand.weight * (1.0 + self.touch.press) <= self.placed.base_y as f64, "height"),
        ];
        if let Some((_, what)) = checks.into_iter().find(|(ok, _)| !ok) {
            return Err(what.to_owned());
        }
        self.face.check()?;
        checked(&self.hand, &self.touch)
    }
}

/// `pencil.hill`'s parameters (quanta of the box unless said).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Hill {
    pub slot: String,
    pub placed: Placed,
    pub hand: Hand,
    pub touch: Touch,
    /// The dome's base width, from and to.
    pub width: [f64; 2],
    /// Its height as a share of its width, from and to.
    pub aspect: [f64; 2],
    /// How much higher one shoulder stands than the other, as a share of the height (either side).
    pub shoulder: f64,
    /// How far the crest may lean from the middle, as a share of the half-width (either side).
    pub lean: f64,
    /// The chance of a lesser hump behind it.
    pub twin: f64,
    /// How many ticks run down its shaded flank, from and to.
    pub ticks: [u32; 2],
}

impl Checked for Hill {
    fn check(&self) -> Result<(), String> {
        self.placed.check(&self.slot)?;
        let w = self.placed.size[0] as f64;
        let margin = 2.0 * self.hand.weight;
        // The front hump stands within 0.05 of its width of the middle; a lesser one at most 0.45
        // of it aside and 0.75 as wide, so nothing reaches past 0.875 of the width from the middle.
        // The dome is never taller than its height (the tilted shoulder is scaled back).
        let checks = [
            (within(self.width, 1024.0, w) && 0.875 * self.width[1] + margin <= w / 2.0, "width"),
            (within(self.aspect, 0.1, 0.6) && self.width[1] * self.aspect[1] + margin <= self.placed.base_y as f64, "aspect"),
            (share(self.shoulder, 0.0, 0.4), "shoulder"),
            (share(self.lean, 0.0, 0.4), "lean"),
            (share(self.twin, 0.0, 1.0), "twin"),
            (super::super::ink::counts(self.ticks, 0, 8), "ticks"),
        ];
        match checks.into_iter().find(|(ok, _)| !ok) {
            Some((_, what)) => Err(what.to_owned()),
            None => checked(&self.hand, &self.touch),
        }
    }
}

pub(super) fn draw_peak(table: &toml::Table, seed: Seed) -> Result<Symbol, Error> {
    peak_symbol(&params::<Peak>(PEAK, table)?, seed)
}

pub(super) fn draw_range(table: &toml::Table, seed: Seed) -> Result<Symbol, Error> {
    range_symbol(&params::<Range>(RANGE, table)?, seed)
}

pub(super) fn draw_hill(table: &toml::Table, seed: Seed) -> Result<Symbol, Error> {
    hill_symbol(&params::<Hill>(HILL, table)?, seed)
}

/// The lone peak of `seed` under `p`.
pub fn peak_symbol(p: &Peak, seed: Seed) -> Result<Symbol, Error> {
    super::valid(PEAK, p)?;
    let cx = Ctx { id: PEAK, seed };
    let mut rng = Stream::new(PEAK, seed);
    let width = rng.range(p.width[0], p.width[1]);
    let height = rng.range(p.height[0], p.height[1]);
    let mid = p.placed.size[0] as f64 / 2.0;
    let (x0, x1) = (mid - width / 2.0, mid + width / 2.0);
    let px = mid + rng.range(-p.lean, p.lean) * width / 2.0;
    let piece = peak(cx, &p.hand, &p.touch, &mut rng, &p.face, Summit { x0, x1, px, base: p.placed.base_y as f64, height })?;
    let parts = compose(cx, vec![piece], &ORDER)?;
    finish(cx, Finish { slot: &p.slot, placed: &p.placed, view: p.hand.view, feet: [grid(x0), grid(x1)], anchor_x: grid(mid) }, parts)
}

/// The range piece of `seed` under `p` (laid out as `ink.range`'s).
pub fn range_symbol(p: &Range, seed: Seed) -> Result<Symbol, Error> {
    super::valid(RANGE, p)?;
    let cx = Ctx { id: RANGE, seed };
    let mut rng = Stream::new(RANGE, seed);
    let tallest = rng.range(p.height[0], p.height[1]);
    let low = rng.range(p.low[0], p.low[1]);
    let (high_a, high_b) = (rng.range(p.high[0], p.high[1]), rng.range(p.high[0], p.high[1]));
    let shares = match p.piece {
        Side::Left => [low, high_a, 1.0],
        Side::Middle => [high_a, 1.0, high_b],
        Side::Right => [1.0, high_a, low],
    };
    let heights = shares.map(|s| s * tallest);
    let mut widths = heights.map(|h| h * rng.range(p.aspect[0], p.aspect[1]));
    let mut lefts = [0.0; 3];
    for i in 1..3 {
        let narrower = widths[i - 1].min(widths[i]);
        lefts[i] = lefts[i - 1] + widths[i - 1] - rng.range(p.overlap[0], p.overlap[1]) * narrower;
    }
    let (w, h) = (p.placed.size[0] as f64, p.placed.size[1] as f64);
    let span = lefts[2] + widths[2];
    let fit = if span > 0.92 * w { 0.92 * w / span } else { 1.0 };
    let start = (w - span * fit) / 2.0;
    for i in 0..3 {
        lefts[i] = start + lefts[i] * fit;
        widths[i] *= fit;
    }
    let mut order = [0usize, 1, 2];
    order.sort_by(|&a, &b| heights[b].total_cmp(&heights[a]));
    let base = p.placed.base_y as f64;
    let mut pieces = Vec::with_capacity(3);
    for (rank, &i) in order.iter().enumerate() {
        let lift = p.depth * h * (2 - rank) as f64;
        let px = lefts[i] + widths[i] / 2.0 + rng.range(-p.lean, p.lean) * widths[i] / 2.0;
        let summit = Summit { x0: lefts[i], x1: lefts[i] + widths[i], px, base: base - lift, height: heights[i] };
        pieces.push(peak(cx, &p.hand, &p.touch, &mut rng, &p.face, summit)?);
    }
    let parts = compose(cx, pieces, &ORDER)?;
    let feet = [grid(start), grid(start + span * fit)];
    finish(cx, Finish { slot: &p.slot, placed: &p.placed, view: p.hand.view, feet, anchor_x: grid(w / 2.0) }, parts)
}

/// Where a peak stands: its feet, its summit's `x`, its base and its height.
struct Summit {
    x0: f64,
    x1: f64,
    px: f64,
    base: f64,
    height: f64,
}

/// One peak (see the [module](self) docs) as a piece.
fn peak(cx: Ctx, hand: &Hand, touch: &Touch, rng: &mut Stream, face: &Face, s: Summit) -> Result<Piece, Error> {
    let e = hand_err(cx);
    let top = s.base - s.height;
    let (foot_l, summit, foot_r) = ([s.x0, s.base], [s.px, top], [s.x1, s.base]);
    let left = if rng.unit() < face.twin {
        let t = [s.x0 + rng.range(0.3, 0.45) * (s.px - s.x0), s.base - s.height * rng.range(0.5, 0.68)];
        let d = [t[0] + rng.range(0.45, 0.6) * (s.px - t[0]), t[1] + s.height * rng.range(0.08, 0.16)];
        vec![foot_l, t, d, summit]
    } else {
        vec![foot_l, knee(rng, face, foot_l, summit), summit]
    };
    let right = vec![summit, knee(rng, face, foot_r, summit), foot_r];
    let left = jagged(cx, rng, face.jag, &left)?;
    let right = jagged(cx, rng, face.jag, &right)?;
    let outline: Vec<GridPoint> = left.iter().chain(right.iter().skip(1)).copied().collect();
    let body = region(&[&outline]).map_err(&e)?;

    let reach = s.height + (s.x1 - s.x0);
    let spur_foot = [s.px + rng.range(face.spur[0], face.spur[1]) * (s.x1 - s.px), s.base];
    let spur = jagged(cx, rng, face.jag, &[summit, spur_foot])?;
    let far = [[s.x1 + reach, s.base], [s.x1 + reach, top - reach], [s.px, top - reach]];
    let shaded = right_of(cx, &body, &spur, &far)?;
    let hatching = hatch(hand, rng, &right, FALL, [face.hatch[0] * s.height, face.hatch[1] * s.height]).map_err(&e)?;
    let hatches = combine(&hatching.region, &shaded, BoolOp::Intersection).map_err(&e)?;
    let bands = smudge(hand, rng, touch, &shaded).map_err(&e)?;

    let spur_top = head(&spur, rng.range(0.5, 0.75));
    let lines = vec![
        pen_line(&Hand { weight: hand.weight * 0.75, ..hand.clone() }, rng, &left).map_err(&e)?,
        pen_line(hand, rng, &right).map_err(&e)?,
        pen_line(&Hand { weight: hand.weight * 0.6, ..hand.clone() }, rng, &spur_top).map_err(&e)?,
    ];
    let restated = restate(hand, rng, touch, &right).map_err(&e)?.unwrap_or_else(MultiPolygon::empty);
    let pressed = press(hand, rng, touch, &head(&right, 0.18)).map_err(&e)?;
    Ok(Piece {
        body: body.clone(),
        layers: vec![
            ((Role::Ground, PartKind::Fill, 0), body),
            ((Role::Ink, PartKind::Shade, 0), hatches),
            ((Role::Ink, PartKind::Ink, 0), union_all(lines).map_err(&e)?),
            (ACCENT, pressed),
            (CONSTRUCTION, restated),
        ],
    }
    .smudged(bands))
}

/// The hill of `seed` under `p`.
pub fn hill_symbol(p: &Hill, seed: Seed) -> Result<Symbol, Error> {
    super::valid(HILL, p)?;
    let cx = Ctx { id: HILL, seed };
    let mut rng = Stream::new(HILL, seed);
    let w = p.placed.size[0] as f64;
    let base = p.placed.base_y as f64;
    let width = rng.range(p.width[0], p.width[1]);
    let height = width * rng.range(p.aspect[0], p.aspect[1]);
    let centre = w / 2.0 + rng.range(-0.05, 0.05) * width;
    let front = Hump { centre, base, width, height };
    let mut humps = Vec::with_capacity(2);
    let (mut left, mut right) = (centre - width / 2.0, centre + width / 2.0);
    if rng.unit() < p.twin {
        let side = if rng.unit() < 0.5 { -1.0 } else { 1.0 };
        let lw = width * rng.range(0.5, 0.75);
        let lc = centre + side * width * rng.range(0.3, 0.45);
        let back = Hump { centre: lc, base: base - 0.03 * p.placed.size[1] as f64, width: lw, height: height * rng.range(0.6, 0.85) };
        left = left.min(lc - lw / 2.0);
        right = right.max(lc + lw / 2.0);
        humps.push(hump(cx, p, &mut rng, &back)?);
    }
    humps.push(hump(cx, p, &mut rng, &front)?);
    let parts = compose(cx, humps, &ORDER)?;
    finish(cx, Finish { slot: &p.slot, placed: &p.placed, view: p.hand.view, feet: [grid(left), grid(right)], anchor_x: grid(centre) }, parts)
}

/// Where a hump stands.
struct Hump {
    centre: f64,
    base: f64,
    width: f64,
    height: f64,
}

/// One hump (see the [module](self) docs).
fn hump(cx: Ctx, p: &Hill, rng: &mut Stream, h: &Hump) -> Result<Piece, Error> {
    let e = hand_err(cx);
    let hand = &p.hand;
    // A dome over u from −1 to 1: full in the middle, steeper at the feet, one shoulder higher.
    let tilt = rng.range(-p.shoulder, p.shoulder);
    let lean = rng.range(-p.lean, p.lean);
    const N: usize = 32;
    let profile: Vec<V> = (0..=N)
        .map(|i| {
            let u = -1.0 + 2.0 * i as f64 / N as f64;
            let round = (1.0 - u * u).max(0.0).sqrt();
            let lift = round * (0.65 + 0.35 * round) * (1.0 + tilt * u) / (1.0 + tilt.abs());
            // Leaning moves the crest, never the feet.
            [h.centre + (u + lean * (1.0 - u * u)) * h.width / 2.0, h.base - h.height * lift]
        })
        .collect();
    let body = super::closed(cx, &profile)?;
    // The arc stops short of the ground at both feet.
    let arc: Vec<GridPoint> = profile[2..N - 1].iter().map(|&q| crate::hand::pt(q)).collect::<Result<_, _>>().map_err(&e)?;
    let crest = profile.iter().copied().fold(profile[N / 2], |a, q| if q[1] < a[1] { q } else { a });
    let foot = [h.centre + rng.range(0.25, 0.6) * h.width / 2.0, h.base];
    let bow = [crest[0] + 0.55 * (foot[0] - crest[0]) + 0.08 * h.width, crest[1] + 0.5 * (foot[1] - crest[1])];
    let spur: Vec<GridPoint> = [crest, bow, foot].iter().map(|&q| crate::hand::pt(q)).collect::<Result<_, _>>().map_err(&e)?;
    let reach = h.width + h.height;
    let far = [[h.centre + reach, h.base], [h.centre + reach, crest[1] - reach], [crest[0], crest[1] - reach]];
    let shaded = right_of(cx, &body, &spur, &far)?;
    let bands = smudge(hand, rng, &p.touch, &shaded).map_err(&e)?;
    let flank: Vec<V> = profile.iter().copied().filter(|q| q[0] > crest[0]).collect();
    let mut ticks = Vec::new();
    for _ in 0..super::super::ink::pick(rng, p.ticks) {
        let i = ((flank.len() as f64) * rng.range(0.25, 0.8)) as usize;
        if let Some(&q) = flank.get(i) {
            let len = h.height * rng.range(0.15, 0.3);
            ticks.push(stroke(hand, rng, q, [q[0] - 0.5 * len, q[1] + len], 0.55).map_err(&e)?);
        }
    }
    let ticks = combine(&union_all(ticks).map_err(&e)?, &body, BoolOp::Intersection).map_err(&e)?;
    let right: Vec<GridPoint> = arc.iter().copied().filter(|q| q.x as f64 >= crest[0]).collect();
    let lines = vec![pen_line(hand, rng, &arc).map_err(&e)?];
    let restated = restate(hand, rng, &p.touch, &right).map_err(&e)?.unwrap_or_else(MultiPolygon::empty);
    Ok(Piece {
        body: body.clone(),
        layers: vec![
            ((Role::Ground, PartKind::Fill, 0), body),
            ((Role::Ink, PartKind::Shade, 0), ticks),
            ((Role::Ink, PartKind::Ink, 0), union_all(lines).map_err(&e)?),
            (CONSTRUCTION, restated),
        ],
    }
    .smudged(bands))
}
