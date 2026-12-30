//! `ink.massif` and `ink.mound`: Parchment's broad, low terrain (D274: the owner asked for flatter mountains and better
//! hills beside the tall peaks and open domes), seen obliquely, the light from the upper left.
//!
//! **A massif** is a mountain some two and a half to four times as wide as it is high. Its crest breaks: one to three
//! lesser tops stand on the flanks of the summit, each past a saddle, and the last slope on either side eases out into the
//! ground. From every top a **spur** winds down towards the ground, and the ground right of it, as far as the **valley** that
//! runs down from the saddle (right of the last top, as far as the foot), is a face away from the light: so the lit and
//! the shaded sides of several ridges alternate across it. A face ends on a rough edge a little above the ground, so that
//! rows of them overlap as a range.
//!
//! **A mound** is a rounded hill whose slopes ease into the ground, its near edge bowed as round ground is. Its far side
//! is a crescent of shade, and pen strokes hang from its crest and follow the slope round, with two or three short
//! ones low on the lit side. Now and then a lesser one stands behind it, and then now and then another on the other side.
//!
//! - `ground` (fill): the body.
//! - `shade` (shade): the faces away from the light.
//! - `ink` (shade): a massif's hatching ([`crate::hand::hatch::hatch`]), hung from the crest and cut to its face; a mound's
//!   strokes, cut to its body.
//! - `ink` (ink): the outline, a massif's spurs and valleys and a few short ribs on its lit slopes, at lighter pens.
//!
//! The footprint is a band across the base from the outermost feet; the anchor is the middle of the box on the base.

use fantasymapcraft_base::Seed;
use fantasymapcraft_geom::{BoolOp, GridPoint};
use fantasymapcraft_pack::{PartKind, Role, Symbol};
use serde::{Deserialize, Serialize};

use super::mountain::{jagged, right_of};
use super::{Checked, Ctx, Finish, Piece, Placed, at, compose, counts, finish, grid, pick, read, share, upper_left, weighted, within};
use crate::Error;
use crate::hand::hatch::hatch;
use crate::hand::pen::pen_line;
use crate::hand::{Hand, V, combine, lerp, region, union_all, v};
use crate::rng::Stream;

/// The broad mountain's generator.
pub const MASSIF: &str = "ink.massif";
/// The rounded hill's generator.
pub const MOUND: &str = "ink.mound";
/// Both generators' version: what either draws for a seed and parameters changes only with it.
pub const VERSION: u32 = 1;

/// The parts' roles and kinds, in drawing order.
const ORDER: [(Role, PartKind); 4] = [(Role::Ground, PartKind::Fill), (Role::Shade, PartKind::Shade), (Role::Ink, PartKind::Shade), (Role::Ink, PartKind::Ink)];

/// Which way a massif's hatch strokes run from the crest: down and to the left, into the face, as a peak's do.
const FALL: V = [-0.7, 1.0];

/// `ink.massif`'s parameters (quanta of the box unless said).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Massif {
    pub slot: String,
    pub placed: Placed,
    pub hand: Hand,
    /// The base's width, from and to.
    pub width: [f64; 2],
    /// The summit's height as a share of the width, from and to.
    pub aspect: [f64; 2],
    /// How far the summit may lean from the middle, as a share of half the width.
    pub lean: f64,
    /// How many lesser tops stand beside the summit, from and to.
    pub lesser: [u32; 2],
    /// How high a lesser top beside the summit stands, as a share of the summit's height (one further out, that share of
    /// it again).
    pub shoulder: [f64; 2],
    /// How far midpoint displacement moves a point of the crest or of a spur, as a share of its segment.
    pub jag: f64,
    /// How long hatch strokes are, as a share of their top's height.
    pub hatch: [f64; 2],
    /// How many short ribs stand on the lit slopes, from and to.
    pub ribs: [u32; 2],
}

impl Checked for Massif {
    fn check(&self) -> Result<(), String> {
        self.placed.check(&self.slot)?;
        let pen = self.hand.weight;
        let checks = [
            (within(self.width, 1024.0, self.placed.size[0] as f64 - 2.0 * pen), "width"),
            (within(self.aspect, 0.1, 1.0) && self.width[1] * self.aspect[1] <= self.placed.base_y as f64 - 2.0 * pen, "aspect"),
            (share(self.lean, 0.0, 0.4), "lean"),
            (counts(self.lesser, 0, 4), "lesser"),
            (within(self.shoulder, 0.3, 0.9), "shoulder"),
            (share(self.jag, 0.0, 0.2), "jag"),
            (within(self.hatch, 0.02, 0.8), "hatch"),
            (counts(self.ribs, 0, 12), "ribs"),
        ];
        match checks.into_iter().find(|(ok, _)| !ok) {
            Some((_, what)) => Err(what.to_owned()),
            None => upper_left(&self.hand),
        }
    }
}

/// `ink.mound`'s parameters (quanta of the box unless said).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Mound {
    pub slot: String,
    pub placed: Placed,
    pub hand: Hand,
    /// The front one's base width, from and to.
    pub width: [f64; 2],
    /// Its height as a share of its width, from and to.
    pub aspect: [f64; 2],
    /// How far a crest may lean from the middle, as a share of half the width (either side).
    pub lean: f64,
    /// The chance of a lesser one behind.
    pub twin: f64,
    /// The chance, when there is one, of another behind on the other side.
    pub second: f64,
    /// A lesser one's width as a share of the front one's, from and to.
    pub twin_size: [f64; 2],
    /// How far its middle stands from the front one's, as a share of the front one's width.
    pub twin_offset: [f64; 2],
    /// How far the strokes run down the slope, as a share of the way to the ground, from and to.
    pub strokes: [f64; 2],
}

/// How far a mound's near edge bows below its base, as a share of its height.
const SAG: f64 = 0.09;
/// How much higher on the page a lesser mound's base stands, as a share of the front one's height.
const LIFT: f64 = 0.1;

impl Checked for Mound {
    fn check(&self) -> Result<(), String> {
        self.placed.check(&self.slot)?;
        let pen = self.hand.weight;
        let half = self.placed.size[0] as f64 / 2.0 - pen;
        let tallest = self.width[1] * self.aspect[1];
        let checks = [
            (within(self.width, 1024.0, 2.0 * half), "width"),
            (
                within(self.aspect, 0.1, 0.6)
                    && tallest * (1.0 + LIFT) <= self.placed.base_y as f64 - pen
                    && tallest * SAG.max(LIFT) <= self.placed.footprint as f64,
                "aspect",
            ),
            (share(self.lean, 0.0, 0.4), "lean"),
            (share(self.twin, 0.0, 1.0), "twin"),
            (share(self.second, 0.0, 1.0), "second"),
            (within(self.twin_size, 0.3, 1.0), "twin_size"),
            (within(self.twin_offset, 0.0, 0.6) && self.width[1] * (self.twin_offset[1] + self.twin_size[1] / 2.0) <= half, "twin_offset"),
            (within(self.strokes, 0.1, 0.9), "strokes"),
        ];
        match checks.into_iter().find(|(ok, _)| !ok) {
            Some((_, what)) => Err(what.to_owned()),
            None => upper_left(&self.hand),
        }
    }
}

pub(super) fn draw_massif(params: &toml::Table, seed: Seed) -> Result<Symbol, Error> {
    massif_symbol(&read::<Massif>(MASSIF, params)?, seed)
}

pub(super) fn draw_mound(params: &toml::Table, seed: Seed) -> Result<Symbol, Error> {
    mound_symbol(&read::<Mound>(MOUND, params)?, seed)
}

/// The points of `path` whose `x` lies from `from` to `to`.
fn between(path: &[GridPoint], from: f64, to: f64) -> Vec<GridPoint> {
    path.iter().copied().filter(|q| (grid(from)..=grid(to)).contains(&q.x)).collect()
}

/// The first `share` of `path`'s points, at least two of them.
fn upper(path: &[GridPoint], share: f64) -> &[GridPoint] {
    let keep = ((path.len() as f64 * share).floor() as usize).clamp(2, path.len().max(2));
    path.get(..keep).unwrap_or(path)
}

/// The massif of `seed` under `p`.
pub fn massif_symbol(p: &Massif, seed: Seed) -> Result<Symbol, Error> {
    let cx = Ctx { id: MASSIF, seed };
    let mut rng = Stream::new(MASSIF, seed);
    let mid = p.placed.size[0] as f64 / 2.0;
    let width = rng.range(p.width[0], p.width[1]);
    let piece = massif(cx, p, &mut rng, [mid - width / 2.0, mid + width / 2.0])?;
    let parts = compose(cx, vec![piece], &ORDER)?;
    let feet = [grid(mid - width / 2.0), grid(mid + width / 2.0)];
    finish(cx, Finish { slot: &p.slot, placed: &p.placed, view: p.hand.view, feet, anchor_x: grid(mid) }, parts)
}

/// The tops and saddles from the summit out to the foot at `foot`, `n` lesser tops, the nearest first: (saddle, top).
fn flank(p: &Massif, rng: &mut Stream, summit: V, foot: V, n: u32) -> Vec<(V, V)> {
    let height = foot[1] - summit[1];
    let mut out = Vec::new();
    let mut last = (0.0, 1.0);
    for k in 0..n {
        // Evenly out along the flank, the one beside the summit well clear of it.
        let t = (f64::from(k) + rng.range(1.0, 1.25)) / (f64::from(n) + 1.2);
        let tall = last.1 * rng.range(p.shoulder[0], p.shoulder[1]);
        let dip = tall * rng.range(0.76, 0.9);
        let s = last.0 + (t - last.0) * rng.range(0.6, 0.76);
        let to = |t: f64, tall: f64| [summit[0] + (foot[0] - summit[0]) * t, foot[1] - height * tall];
        out.push((to(s, dip), to(t, tall)));
        last = (t, tall);
    }
    out
}

/// The mountain between `feet` (see the [module](self) docs) as a piece.
fn massif(cx: Ctx, p: &Massif, rng: &mut Stream, feet: [f64; 2]) -> Result<Piece, Error> {
    let e = |error| cx.hand(error);
    let hand = &p.hand;
    let base = p.placed.base_y as f64;
    let width = feet[1] - feet[0];
    let height = width * rng.range(p.aspect[0], p.aspect[1]);
    let summit = [(feet[0] + feet[1]) / 2.0 + rng.range(-p.lean, p.lean) * width / 2.0, base - height];
    let (foot_l, foot_r) = ([feet[0], base], [feet[1], base]);
    // The lesser tops, more of them on the longer flank.
    let lesser = pick(rng, p.lesser);
    let (more, fewer) = (lesser.div_ceil(2), lesser / 2);
    let longer_left = summit[0] - feet[0] > feet[1] - summit[0];
    let (on_left, on_right) = if longer_left { (more, fewer) } else { (fewer, more) };
    let left = flank(p, rng, summit, foot_l, on_left);
    let right = flank(p, rng, summit, foot_r, on_right);

    // The crest from foot to foot, and its tops, each with where the ground right of it begins to rise again.
    let ease = |rng: &mut Stream, top: V, foot: V| {
        let q = lerp(top, foot, rng.range(0.5, 0.65));
        [q[0], q[1] + (base - top[1]) * rng.range(0.03, 0.1)]
    };
    let outer = |side: &[(V, V)]| side.last().map_or(summit, |s| s.1);
    let mut crest = vec![foot_l, ease(rng, outer(&left), foot_l)];
    let mut tops: Vec<(V, Option<V>)> = Vec::new();
    for &(saddle, top) in left.iter().rev() {
        crest.extend([top, saddle]);
        tops.push((top, Some(saddle)));
    }
    // The summit is a short broken ridge, not a point.
    let step = [summit[0] + width * rng.range(0.03, 0.055), summit[1] + height * rng.range(0.05, 0.1)];
    crest.extend([summit, step]);
    tops.push((summit, right.first().map(|s| s.0)));
    for (i, &(saddle, top)) in right.iter().enumerate() {
        crest.extend([saddle, top]);
        tops.push((top, right.get(i + 1).map(|s| s.0)));
    }
    crest.extend([ease(rng, outer(&right), foot_r), foot_r]);
    let crest = jagged(cx, rng, p.jag, &crest)?;
    let body = region(&[&crest]).map_err(e)?;

    let reach = height + width;
    let sky = summit[1] - reach;
    let (mut shades, mut hatches, mut lines) = (Vec::new(), Vec::new(), Vec::new());
    for &(top, saddle) in &tops {
        let tall = base - top[1];
        let main = top == summit;
        // The spur winds: out, back, and out again.
        let slant = width * if main { rng.range(0.07, 0.13) } else { rng.range(0.03, 0.07) };
        let drop = if main { rng.range(0.86, 0.95) } else { rng.range(0.7, 0.88) };
        let down = |t: f64, across: f64| [top[0] + slant * across, top[1] + tall * drop * t];
        let points = [top, down(rng.range(0.24, 0.32), rng.range(0.35, 0.6)), down(rng.range(0.5, 0.62), rng.range(0.05, 0.35)), down(1.0, 1.0)];
        let spur = jagged(cx, rng, p.jag * 1.4, &points)?;
        let end = down(1.0, 1.0);
        let mut far = match saddle {
            Some(saddle) => {
                // Down to the ground past a wide face, back towards the spur's foot past a narrow one.
                let low = base - (base - saddle[1]) * rng.range(0.12, 0.24);
                let to = if main { saddle[0] + width * rng.range(0.0, 0.04) } else { lerp(end, saddle, rng.range(0.2, 0.5))[0] };
                let to = [to.max(end[0] + width * 0.012), low];
                let bend = lerp(saddle, to, rng.range(0.4, 0.6));
                let bend = [bend[0] - width * rng.range(0.004, 0.016), bend[1]];
                let valley = jagged(cx, rng, p.jag * 1.4, &[saddle, bend, to])?;
                let drawn = upper(&valley, rng.range(0.5, 0.75));
                lines.push(pen_line(&weighted(hand, 0.5), rng, drawn).map_err(e)?);
                let mut far: Vec<V> = jagged(cx, rng, p.jag * 1.6, &[end, to])?.into_iter().skip(1).map(v).collect();
                far.extend(valley.iter().rev().map(|&q| v(q)));
                far.push([saddle[0], sky]);
                far
            }
            None => {
                let mut far: Vec<V> = jagged(cx, rng, p.jag * 0.8, &[end, lerp(end, foot_r, 0.6), foot_r])?.into_iter().skip(1).map(v).collect();
                far.extend([[feet[1] + reach, base], [feet[1] + reach, sky]]);
                far
            }
        };
        far.push([top[0], sky]);
        let face = right_of(cx, &body, &spur, &far)?;
        let guide = between(&crest, top[0], saddle.map_or(feet[1] - width * 0.09, |s| s[0]));
        if guide.len() >= 2 {
            let strokes = hatch(hand, rng, &guide, FALL, [p.hatch[0] * tall, p.hatch[1] * tall]).map_err(e)?;
            hatches.push(combine(&strokes.region, &face, BoolOp::Intersection).map_err(e)?);
        }
        shades.push(face);
        let drawn = upper(&spur, rng.range(0.7, 0.92));
        lines.push(pen_line(&weighted(hand, if main { 0.75 } else { 0.62 }), rng, drawn).map_err(e)?);
    }
    let shade = union_all(shades).map_err(e)?;

    // Ribs on the lit slopes: short strokes down from under the crest, clear of the spurs and valleys.
    let lit = combine(&body, &shade, BoolOp::Difference).map_err(e)?;
    let clear = |x: f64| tops.iter().filter_map(|&(top, saddle)| Some((top[0], saddle?[0]))).all(|(a, b)| x < a - width * 0.05 || x > b + width * 0.03);
    let mut slope = between(&crest, feet[0], summit[0] - width * 0.04);
    slope.retain(|q| base - q.y as f64 > height * 0.42 && clear(q.x as f64));
    let n = pick(rng, p.ribs);
    for k in 0..n {
        let i = (slope.len() as f64 * (f64::from(k) + rng.range(0.15, 0.85)) / f64::from(n)) as usize;
        let Some(q) = slope.get(i).copied().map(v) else { continue };
        let tall = base - q[1];
        let (from, long) = (rng.range(0.14, 0.3), rng.range(0.24, 0.42));
        let rib = [[0.0, from], [0.05, from + long * 0.45], [0.03, from + long]].map(|[x, y]| [q[0] + tall * x, q[1] + tall * y]);
        let rib: Vec<GridPoint> = rib.iter().map(|r| at(r[0], r[1])).collect();
        let rib = pen_line(&weighted(hand, 0.42), rng, &rib).map_err(e)?;
        lines.push(combine(&rib, &lit, BoolOp::Intersection).map_err(e)?);
    }
    lines.push(pen_line(hand, rng, &crest).map_err(e)?);
    Ok(Piece {
        body: body.clone(),
        layers: vec![
            (Role::Ground, PartKind::Fill, body),
            (Role::Shade, PartKind::Shade, shade),
            (Role::Ink, PartKind::Shade, union_all(hatches).map_err(e)?),
            (Role::Ink, PartKind::Ink, union_all(lines).map_err(e)?),
        ],
    })
}

/// Where a mound stands.
struct Dome {
    middle: f64,
    base: f64,
    width: f64,
    height: f64,
}

/// The mound of `seed` under `p`.
pub fn mound_symbol(p: &Mound, seed: Seed) -> Result<Symbol, Error> {
    let cx = Ctx { id: MOUND, seed };
    let mut rng = Stream::new(MOUND, seed);
    let base = p.placed.base_y as f64;
    let mid = p.placed.size[0] as f64 / 2.0;
    let width = rng.range(p.width[0], p.width[1]);
    let height = width * rng.range(p.aspect[0], p.aspect[1]);
    let mut domes = Vec::new();
    if rng.unit() < p.twin {
        let first = if rng.unit() < 0.5 { -1.0 } else { 1.0 };
        let sides = if rng.unit() < p.second { vec![first, -first] } else { vec![first] };
        for side in sides {
            let w = width * rng.range(p.twin_size[0], p.twin_size[1]);
            let h = (w * rng.range(p.aspect[0], p.aspect[1]) * 1.15).clamp(0.6 * height, height);
            domes.push(Dome { middle: mid + side * rng.range(p.twin_offset[0], p.twin_offset[1]) * width, base: base - LIFT * height, width: w, height: h });
        }
    }
    domes.push(Dome { middle: mid, base, width, height });
    let feet =
        [domes.iter().map(|d| grid(d.middle - d.width / 2.0)).min().unwrap_or(0), domes.iter().map(|d| grid(d.middle + d.width / 2.0)).max().unwrap_or(0)];
    let pieces = domes.iter().map(|d| dome(cx, p, &mut rng, d)).collect::<Result<Vec<Piece>, Error>>()?;
    let parts = compose(cx, pieces, &ORDER)?;
    finish(cx, Finish { slot: &p.slot, placed: &p.placed, view: p.hand.view, feet, anchor_x: grid(mid) }, parts)
}

/// One mound (see the [module](self) docs) as a piece.
fn dome(cx: Ctx, p: &Mound, rng: &mut Stream, d: &Dome) -> Result<Piece, Error> {
    let e = |error| cx.hand(error);
    let hand = &p.hand;
    let lean = rng.range(-p.lean, p.lean);
    const N: usize = 48;
    // `u` runs from −1 to 1 across the mound, `depth` from 0 on its outline to 1 on its near edge. The slope eases into the
    // ground at both feet.
    let on = |u: f64, depth: f64| {
        let round = 1.0 - u * u;
        let top = d.height * round * (0.68 + 0.32 * round);
        [d.middle + (u + lean * round) * d.width / 2.0, d.base - top + depth * (top + SAG * d.height * round)]
    };
    let path = |points: &mut dyn Iterator<Item = V>| points.map(|q| at(q[0], q[1])).collect::<Vec<GridPoint>>();
    let across = |from: f64, to: f64, depth: f64| path(&mut (0..=N).map(|i| on(from + (to - from) * i as f64 / N as f64, depth)));
    let mut ring = across(-1.0, 1.0, 0.0);
    ring.extend(across(1.0, -1.0, 1.0));
    let body = region(&[ring]).map_err(e)?;

    // The far side: right of an edge that leaves the crest and sweeps round to the ground.
    let (from, to) = (rng.range(-0.02, 0.1), rng.range(0.5, 0.62));
    // It ends a little above the near edge.
    const LOW: f64 = 0.88;
    let mut ring = path(&mut (0..=N).map(|i| i as f64 / N as f64).map(|t| on(from + (to - from) * t * (1.4 - 0.4 * t), LOW * t)));
    ring.extend(across(to, 1.0, LOW));
    ring.extend(across(1.0, from, 0.0));
    let shade = combine(&region(&[ring]).map_err(e)?, &body, BoolOp::Intersection).map_err(e)?;

    // Strokes hang under the outline and follow the slope round, longest where the shade is deepest; now and then one is
    // left out.
    let fine = weighted(hand, 0.46);
    let mut strokes = Vec::new();
    let step = 2.0 * hand.hatch_spacing / d.width;
    let mut u = from + step * rng.range(1.0, 1.6);
    while u < 0.8 {
        if rng.unit() < 0.86 {
            let long = rng.range(p.strokes[0], p.strokes[1]) * (0.45 + 2.2 * u * (1.0 - u));
            let start = rng.range(0.05, 0.12);
            let turn = 0.16 * (1.0 - u);
            let stroke = path(&mut (0..=4).map(|i| f64::from(i) / 4.0).map(|t| on(u + turn * t * t, start + long * t)));
            strokes.push(pen_line(&fine, rng, &stroke).map_err(e)?);
        }
        u += step * rng.range(0.85, 1.2);
    }
    // A few short ones low on the lit side.
    for k in 0..pick(rng, [2, 3]) {
        let (u, from) = (-0.5 + 0.22 * (f64::from(k) + rng.range(0.0, 0.8)), rng.range(0.42, 0.62));
        let tick = path(&mut (0..=2).map(|i| f64::from(i) / 2.0).map(|t| on(u - 0.05 * t * t, from + 0.2 * t)));
        strokes.push(pen_line(&weighted(hand, 0.38), rng, &tick).map_err(e)?);
    }
    let strokes = combine(&union_all(strokes).map_err(e)?, &body, BoolOp::Intersection).map_err(e)?;
    let lines = vec![pen_line(&weighted(hand, 0.7), rng, &across(-0.98, 0.4, 0.0)).map_err(e)?, pen_line(hand, rng, &across(-0.25, 0.98, 0.0)).map_err(e)?];
    Ok(Piece {
        body: body.clone(),
        layers: vec![
            (Role::Ground, PartKind::Fill, body),
            (Role::Shade, PartKind::Shade, shade),
            (Role::Ink, PartKind::Shade, strokes),
            (Role::Ink, PartKind::Ink, union_all(lines).map_err(e)?),
        ],
    })
}
