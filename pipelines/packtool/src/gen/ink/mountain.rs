//! `ink.mountain` and `ink.range`: Parchment's mountains, seen obliquely, the light from the upper
//! left (05-themes §4.1: "oblique contours with a hatched shade side").
//!
//! **A peak** stands on a level base from its left foot to its right. Its outline runs up the
//! left flank to the summit and down the right flank, each flank bent at a seeded knee that
//! stands a little out from the straight line (a shoulder), and every segment roughened by
//! midpoint displacement ([`crate::hand::ridge::ridgeline`]), so no two flanks repeat. Now and
//! then (the `twin` chance) the lit shoulder rises into a lesser summit with a dip behind it.
//!
//! - `ground` (fill): the body, the outline closed along the base.
//! - `shade` (shade): the face away from the light: the body right of a **spur**, a roughened
//!   line from the summit down to the base between the summit and the right foot. A lesser summit
//!   has its own face, right of its own spur and left of the dip. Faces are bounded by lines on
//!   the mountain, never by a moved copy of it (N53). A lesser summit's face ends at the valley
//!   from the dip, which runs down towards its spur's foot.
//! - `ink` (shade): hatch clusters ([`crate::hand::hatch::hatch`]) from the shaded flank down and
//!   to the left, cut to the face.
//! - `ink` (ink): the outline, a pen line from foot to foot thinning at the feet, and the upper
//!   part of each spur (and of a lesser summit's valley), at a lighter pen.
//!
//! **Range pieces** (`ink.range`): three peaks that overlap, drawn back to front, each a peak as
//! above, the taller ones further back (their bases a little higher on the page, but within the
//! footprint's band, so no bare base floats above it at a piece's end), each piece's
//! back peaks hidden where the front ones stand. A `left` piece rises from the left (lowest
//! first), a `right` piece falls to the right, and a `middle` piece is tall throughout, so a range
//! laid as left, middles, right rises, runs and falls; overlapping, the pieces read as one range.
//! Pieces and lone peaks share a variant group, so a range joins either.
//!
//! The footprint is a band across the base from the outermost feet; the anchor is the middle of
//! the box on the base.

use fantasymapcraft_base::Seed;
use fantasymapcraft_geom::{BoolOp, GridPoint, MultiPolygon};
use fantasymapcraft_pack::{PartKind, Role, Symbol};
use serde::{Deserialize, Serialize};

use super::{Checked, Ctx, Finish, Piece, Placed, at, compose, finish, grid, read, share, upper_left, weighted, within};
use crate::Error;
use crate::hand::hatch::hatch;
use crate::hand::pen::pen_line;
use crate::hand::ridge::ridgeline;
use crate::hand::{Hand, V, add, combine, length, lerp, mul, perp, region, sub, union_all, unit, v};
use crate::rng::Stream;

/// The lone peak's generator.
pub const PEAK: &str = "ink.mountain";
/// The range pieces' generator.
pub const RANGE: &str = "ink.range";
/// Both generators' version: what either draws for a seed and parameters changes only with it.
pub const VERSION: u32 = 1;

/// The parts' roles and kinds, in drawing order.
const ORDER: [(Role, PartKind); 4] = [(Role::Ground, PartKind::Fill), (Role::Shade, PartKind::Shade), (Role::Ink, PartKind::Shade), (Role::Ink, PartKind::Ink)];

/// Which way hatch strokes run from the shaded flank: down and to the left, into the face.
const FALL: V = [-0.8, 1.0];

/// How a peak is drawn, shared by lone peaks and range pieces. Shares are of the length named.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Face {
    /// Where each flank's knee lies, from its foot towards the summit, as a share of the flank.
    pub knee: [f64; 2],
    /// How far a knee stands out from the flank's straight line, as a share of it (below 0 sinks
    /// it in).
    pub bulge: [f64; 2],
    /// How far midpoint displacement moves an outline point at most, as a share of its segment.
    pub jag: f64,
    /// The chance of a lesser summit on the lit shoulder.
    pub twin: f64,
    /// Where the spur meets the base, as a share of the way from below the summit to the right
    /// foot.
    pub spur: [f64; 2],
    /// How long hatch strokes are, as a share of the peak's height.
    pub hatch: [f64; 2],
}

impl Face {
    pub(crate) fn check(&self) -> Result<(), String> {
        let checks = [
            (within(self.knee, 0.15, 0.85), "face.knee"),
            (within(self.bulge, -0.2, 0.3), "face.bulge"),
            (share(self.jag, 0.0, 0.2), "face.jag"),
            (share(self.twin, 0.0, 1.0), "face.twin"),
            (within(self.spur, 0.05, 0.9), "face.spur"),
            (within(self.hatch, 0.02, 0.6) && self.hatch[0] > 0.0, "face.hatch"),
        ];
        match checks.into_iter().find(|(ok, _)| !ok) {
            Some((_, what)) => Err(what.to_owned()),
            None => Ok(()),
        }
    }
}

/// `ink.mountain`'s parameters (quanta of the box unless said).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Peak {
    pub slot: String,
    pub placed: Placed,
    pub hand: Hand,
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
        let [w, _] = self.placed.size;
        let checks = [
            // Feet and summit a pen's width inside the box's sides and top.
            (within(self.width, 1024.0, w as f64) && self.width[1] / 2.0 + self.hand.weight <= w as f64 / 2.0, "width"),
            (within(self.height, 1024.0, self.placed.base_y as f64 - self.hand.weight), "height"),
            (share(self.lean, 0.0, 0.5), "lean"),
        ];
        if let Some((_, what)) = checks.into_iter().find(|(ok, _)| !ok) {
            return Err(what.to_owned());
        }
        self.face.check()?;
        upper_left(&self.hand)
    }
}

/// Which piece of a range.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Side {
    /// Rising from the left: its lowest peak first.
    Left,
    /// Tall throughout.
    Middle,
    /// Falling to the right: its lowest peak last.
    Right,
}

/// `ink.range`'s parameters (quanta of the box unless said).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Range {
    pub slot: String,
    pub placed: Placed,
    pub hand: Hand,
    pub piece: Side,
    /// The tallest peak's height above the base, from and to.
    pub height: [f64; 2],
    /// The lowest peak of a left or right piece, as a share of the tallest.
    pub low: [f64; 2],
    /// The other peaks (a left or right piece's middle one, a middle piece's outer two), as a
    /// share of the tallest.
    pub high: [f64; 2],
    /// Each peak's base width as a share of its height.
    pub aspect: [f64; 2],
    /// How much two neighbours overlap, as a share of the narrower's width.
    pub overlap: [f64; 2],
    /// How much higher on the page each step back sets a peak's base, as a share of the box's
    /// height.
    pub depth: f64,
    /// How far each summit may lean from its peak's middle, as a share of half its width.
    pub lean: f64,
    pub face: Face,
}

impl Checked for Range {
    fn check(&self) -> Result<(), String> {
        self.placed.check(&self.slot)?;
        let checks = [
            (within(self.height, 1024.0, self.placed.base_y as f64), "height"),
            (within(self.low, 0.2, 1.0), "low"),
            (within(self.high, 0.2, 1.0), "high"),
            (within(self.aspect, 0.5, 4.0), "aspect"),
            (within(self.overlap, 0.0, 0.8), "overlap"),
            // A back peak's lifted base stays inside the footprint's band, so no bare base floats
            // above it at a piece's end.
            (share(self.depth, 0.0, 0.1) && 2.0 * self.depth * self.placed.size[1] as f64 <= self.placed.footprint as f64, "depth"),
            (share(self.lean, 0.0, 0.5), "lean"),
        ];
        if let Some((_, what)) = checks.into_iter().find(|(ok, _)| !ok) {
            return Err(what.to_owned());
        }
        // The tallest peak, raised two steps back, still stands inside the box.
        if self.height[1] + 2.0 * self.depth * self.placed.size[1] as f64 + self.hand.weight > self.placed.base_y as f64 {
            return Err("height".to_owned());
        }
        self.face.check()?;
        upper_left(&self.hand)
    }
}

pub(super) fn draw_peak(params: &toml::Table, seed: Seed) -> Result<Symbol, Error> {
    peak_symbol(&read::<Peak>(PEAK, params)?, seed)
}

pub(super) fn draw_range(params: &toml::Table, seed: Seed) -> Result<Symbol, Error> {
    range_symbol(&read::<Range>(RANGE, params)?, seed)
}

/// The lone peak of `seed` under `p`.
pub fn peak_symbol(p: &Peak, seed: Seed) -> Result<Symbol, Error> {
    let cx = Ctx { id: PEAK, seed };
    let mut rng = Stream::new(PEAK, seed);
    let width = rng.range(p.width[0], p.width[1]);
    let height = rng.range(p.height[0], p.height[1]);
    let mid = p.placed.size[0] as f64 / 2.0;
    let (x0, x1) = (mid - width / 2.0, mid + width / 2.0);
    let px = mid + rng.range(-p.lean, p.lean) * width / 2.0;
    let piece = peak(cx, &p.hand, &mut rng, &p.face, Summit { x0, x1, px, base: p.placed.base_y as f64, height })?;
    let parts = compose(cx, vec![piece], &ORDER)?;
    finish(cx, Finish { slot: &p.slot, placed: &p.placed, view: p.hand.view, feet: [grid(x0), grid(x1)], anchor_x: grid(mid) }, parts)
}

/// The range piece of `seed` under `p`.
pub fn range_symbol(p: &Range, seed: Seed) -> Result<Symbol, Error> {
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
    // Feet from the left: each peak starts where the last ends, less the overlap.
    let mut lefts = [0.0; 3];
    for i in 1..3 {
        let narrower = widths[i - 1].min(widths[i]);
        lefts[i] = lefts[i - 1] + widths[i - 1] - rng.range(p.overlap[0], p.overlap[1]) * narrower;
    }
    let (w, h) = (p.placed.size[0] as f64, p.placed.size[1] as f64);
    let span = lefts[2] + widths[2];
    // A piece wider than the box (less a margin for the pen) is narrowed; heights stay.
    let fit = if span > 0.94 * w { 0.94 * w / span } else { 1.0 };
    let start = (w - span * fit) / 2.0;
    for i in 0..3 {
        lefts[i] = start + lefts[i] * fit;
        widths[i] *= fit;
    }
    // The taller a peak, the further back: its base a step higher per rank.
    let mut order = [0usize, 1, 2];
    order.sort_by(|&a, &b| heights[b].total_cmp(&heights[a]));
    let base = p.placed.base_y as f64;
    let mut pieces = Vec::with_capacity(3);
    for (rank, &i) in order.iter().enumerate() {
        let lift = p.depth * h * (2 - rank) as f64;
        let px = lefts[i] + widths[i] / 2.0 + rng.range(-p.lean, p.lean) * widths[i] / 2.0;
        let summit = Summit { x0: lefts[i], x1: lefts[i] + widths[i], px, base: base - lift, height: heights[i] };
        pieces.push(peak(cx, &p.hand, &mut rng, &p.face, summit)?);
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

/// One peak (see the [module](self) docs) as a piece: its body, and its layers.
fn peak(cx: Ctx, hand: &Hand, rng: &mut Stream, face: &Face, s: Summit) -> Result<Piece, Error> {
    let top = s.base - s.height;
    let (foot_l, summit, foot_r) = ([s.x0, s.base], [s.px, top], [s.x1, s.base]);
    let twin = rng.unit() < face.twin;
    // The lit flank: through a knee, or over a lesser summit and the dip behind it.
    let (left, lesser) = if twin {
        let t = [s.x0 + rng.range(0.3, 0.45) * (s.px - s.x0), s.base - s.height * rng.range(0.5, 0.68)];
        let d = [t[0] + rng.range(0.45, 0.6) * (s.px - t[0]), t[1] + s.height * rng.range(0.08, 0.16)];
        (vec![foot_l, t, d, summit], Some((t, d)))
    } else {
        (vec![foot_l, knee(rng, face, foot_l, summit), summit], None)
    };
    let right = vec![summit, knee(rng, face, foot_r, summit), foot_r];
    let left = jagged(cx, rng, face.jag, &left)?;
    let right = jagged(cx, rng, face.jag, &right)?;
    let outline: Vec<GridPoint> = left.iter().chain(right.iter().skip(1)).copied().collect();
    let body = region(&[&outline]).map_err(|e| cx.hand(e))?;

    // The face away from the light: right of the spur, inside the body.
    let reach = s.height + (s.x1 - s.x0);
    let spur_foot = [s.px + rng.range(face.spur[0], face.spur[1]) * (s.x1 - s.px), s.base];
    let spur = jagged(cx, rng, face.jag, &[summit, spur_foot])?;
    let far = [[s.x1 + reach, s.base], [s.x1 + reach, top - reach], [s.px, top - reach]];
    let mut shade = right_of(cx, &body, &spur, &far)?;
    let mut lines = vec![spur_line(cx, hand, rng, &spur)?];
    let hatching = hatch(hand, rng, &right, FALL, [face.hatch[0] * s.height, face.hatch[1] * s.height]).map_err(|e| cx.hand(e))?;
    let mut hatches = vec![combine(&hatching.region, &shade, BoolOp::Intersection).map_err(|e| cx.hand(e))?];

    if let Some((t, d)) = lesser {
        // The lesser summit's face: right of its own spur, left of the dip.
        let lesser_h = s.base - t[1];
        let foot = [t[0] + rng.range(0.3, 0.6) * (d[0] - t[0]), s.base];
        let spur = jagged(cx, rng, face.jag, &[t, foot])?;
        // The valley from the dip runs down towards the spur's foot, so the face narrows to the
        // base rather than standing as a band.
        let valley_foot = [foot[0] + rng.range(0.3, 0.5) * (d[0] - foot[0]), s.base];
        let valley = jagged(cx, rng, face.jag, &[d, valley_foot])?;
        let mut far: Vec<V> = valley.iter().rev().map(|&q| v(q)).collect();
        far.extend([[d[0], t[1] - reach], [t[0], t[1] - reach]]);
        let lesser_face = right_of(cx, &body, &spur, &far)?;
        let guide: Vec<GridPoint> = left.iter().copied().filter(|p| (grid(t[0])..=grid(d[0])).contains(&p.x)).collect();
        if guide.len() >= 2 {
            let h = hatch(hand, rng, &guide, FALL, [face.hatch[0] * lesser_h, face.hatch[1] * lesser_h]).map_err(|e| cx.hand(e))?;
            hatches.push(combine(&h.region, &lesser_face, BoolOp::Intersection).map_err(|e| cx.hand(e))?);
        }
        lines.push(spur_line(cx, hand, rng, &spur)?);
        lines.push(spur_line(cx, &weighted(hand, 0.85), rng, &valley)?);
        shade = combine(&shade, &lesser_face, BoolOp::Union).map_err(|e| cx.hand(e))?;
    }
    lines.push(pen_line(hand, rng, &outline).map_err(|e| cx.hand(e))?);
    let ink = union_all(lines).map_err(|e| cx.hand(e))?;
    let hatches = union_all(hatches).map_err(|e| cx.hand(e))?;
    Ok(Piece {
        body: body.clone(),
        layers: vec![
            (Role::Ground, PartKind::Fill, body),
            (Role::Shade, PartKind::Shade, shade),
            (Role::Ink, PartKind::Shade, hatches),
            (Role::Ink, PartKind::Ink, ink),
        ],
    })
}

/// A flank's knee between `foot` and `summit`: a seeded way along it, standing a seeded share of
/// its length out from it (away from the body, which lies below the line from left to right).
pub(crate) fn knee(rng: &mut Stream, face: &Face, foot: V, summit: V) -> V {
    let (a, b) = if foot[0] <= summit[0] { (foot, summit) } else { (summit, foot) };
    let d = sub(b, a);
    let out = unit(d).map_or([0.0, 0.0], |u| mul(perp(u), -1.0));
    let t = rng.range(face.knee[0], face.knee[1]);
    let along = if foot[0] <= summit[0] { t } else { 1.0 - t };
    add(lerp(a, b, along), mul(out, rng.range(face.bulge[0], face.bulge[1]) * length(d)))
}

/// The polyline through `points`, each segment roughened by midpoint displacement up to `jag` of
/// its length, on the grid.
pub(crate) fn jagged(cx: Ctx, rng: &mut Stream, jag: f64, points: &[V]) -> Result<Vec<GridPoint>, Error> {
    let mut out: Vec<GridPoint> = Vec::new();
    for w in points.windows(2) {
        if let [a, b] = w {
            let (a, b) = (at(a[0], a[1]), at(b[0], b[1]));
            if a == b {
                continue;
            }
            let amplitude = jag * length(sub(v(b), v(a))) / 2.0;
            let segment = ridgeline(rng, a, b, amplitude, 0.5, 3).map_err(|e| cx.hand(e))?;
            let skip = usize::from(out.last() == segment.first());
            out.extend(segment.into_iter().skip(skip));
        }
    }
    out.dedup();
    Ok(out)
}

/// What of `body` lies right of `line` (from top to bottom): the region the line closes with the
/// points `far` round the right, cut to the body.
pub(crate) fn right_of(cx: Ctx, body: &MultiPolygon, line: &[GridPoint], far: &[V]) -> Result<MultiPolygon, Error> {
    let mut ring = line.to_vec();
    ring.extend(far.iter().map(|p| at(p[0], p[1])));
    let side = region(&[ring]).map_err(|e| cx.hand(e))?;
    combine(body, &side, BoolOp::Intersection).map_err(|e| cx.hand(e))
}

/// A spur's ink: its upper part (a seeded 55 to 80 %), at a lighter pen.
fn spur_line(cx: Ctx, hand: &Hand, rng: &mut Stream, spur: &[GridPoint]) -> Result<MultiPolygon, Error> {
    let keep = ((spur.len() as f64 * rng.range(0.55, 0.8)).floor() as usize).clamp(2, spur.len().max(2));
    pen_line(&weighted(hand, 0.7), rng, spur.get(..keep).unwrap_or(spur)).map_err(|e| cx.hand(e))
}
