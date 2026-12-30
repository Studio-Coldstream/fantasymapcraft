//! The anchor sheet's drawings that are not symbols (plan 09 §8 cells 1, 7–10 and the vignette's
//! lines): line and tone specimens, a coast with its water lines and shore shadow, a river into a
//! lake with reeds, roads, a trail and a border, grass, marsh and dry-plain textures. They are
//! drawn in the pencil's hand and tagged by role and kind as symbols are ([`super`]'s table), so
//! the two looks paint them alike; on a map, coasts, rivers and roads are runtime strokes and
//! textures are scattered stamps (the note's §3, §5), which these stand in for on the sheet.
//!
//! Coordinates are quanta in the symbols' 4× space (a symbol's box is 4× its map size), so a
//! scene drawn at scale 1 sits beside the symbols at 4×, and at a quarter at map size.

use fantasymapcraft_base::canon::canon_sin_cos;
use fantasymapcraft_geom::{BoolOp, GridPoint, MultiPolygon};
use fantasymapcraft_pack::{PartKind, Role};

use super::{Touch, smudge};
use crate::hand::hatch::hatch;
use crate::hand::pen::pen_line;
use crate::hand::{Hand, HandError, V, add, combine, length, lerp, mul, perp, pt, region, sub, union_all, unit};
use crate::rng::Stream;

/// One map unit in quanta of the 4× space (a map unit drawn at 4× is 4096 quanta).
pub const MU4: f64 = 4096.0;

/// A mark of a drawing: what a look paints it as (role and kind) and where. Construction lines
/// (restated strokes, guide lines) are `forest_shade` marks, which Graphite paints faintly and Ink
/// paints in its paper (D142; [`super`]'s table).
#[derive(Clone, Debug)]
pub struct Mark {
    pub role: Role,
    pub kind: PartKind,
    pub region: MultiPolygon,
}

impl Mark {
    pub fn new(role: Role, kind: PartKind, region: MultiPolygon) -> Mark {
        Mark { role, kind, region }
    }
}

/// Points as grid points.
pub(crate) fn grid_points(points: &[V]) -> Result<Vec<GridPoint>, HandError> {
    points.iter().map(|&p| pt(p)).collect()
}

/// The hand at `times` its weight.
pub(crate) fn heavier(hand: &Hand, times: f64) -> Hand {
    Hand { weight: hand.weight * times, ..hand.clone() }
}

/// A closed blob round `centre`, `radius` on average, its edge wandering by `rough` of it through
/// three seeded harmonics; `n` points from the left (turn 0.5) round clockwise on the page.
pub(crate) fn blob(rng: &mut Stream, centre: V, radius: f64, rough: f64, n: usize) -> Vec<V> {
    let harmonics: Vec<(f64, f64, f64)> =
        [(2.0, 0.55), (3.0, 0.3), (5.0, 0.15)].iter().map(|&(k, a)| (k, a * rough * rng.range(0.6, 1.2), rng.unit())).collect();
    (0..n)
        .map(|i| {
            let t = 0.5 + i as f64 / n as f64;
            let r = radius * (1.0 + harmonics.iter().map(|&(k, a, ph)| a * canon_sin_cos(k * t + ph).0).sum::<f64>());
            let (s, c) = canon_sin_cos(t);
            [centre[0] + r * c, centre[1] + r * s]
        })
        .collect()
}

/// The closed `points` roughened: each segment by midpoint displacement up to `jag` of its length
/// (two rounds), so a coast or shore is ragged at every scale, not a smooth curve.
pub(crate) fn ragged(rng: &mut Stream, points: &[V], jag: f64) -> Result<Vec<V>, HandError> {
    let n = points.len();
    let mut out = Vec::with_capacity(n * 4);
    for i in 0..n {
        let (a, b) = (pt(points[i])?, pt(points[(i + 1) % n])?);
        if a == b {
            continue;
        }
        let l = length(sub(crate::hand::v(b), crate::hand::v(a)));
        let seg = crate::hand::ridge::ridgeline(rng, a, b, jag * l, 0.5, 2)?;
        out.extend(seg[..seg.len() - 1].iter().map(|&p| crate::hand::v(p)));
    }
    Ok(out)
}

/// The normal at each point of `path` (closed when `closed`), pointing to the side `towards`
/// says (the side of positive `perp` if `towards` is 1, the other for −1).
fn normals(path: &[V], closed: bool, towards: f64) -> Vec<V> {
    let n = path.len();
    (0..n)
        .map(|i| {
            let (a, b) = if closed { (path[(i + n - 1) % n], path[(i + 1) % n]) } else { (path[i.saturating_sub(1)], path[(i + 1).min(n - 1)]) };
            mul(perp(unit(sub(b, a)).unwrap_or([1.0, 0.0])), towards)
        })
        .collect()
}

/// `path` moved `by(i)` along its normals to `towards`, then smoothed `rounds` times (each point
/// halfway to its neighbours' mean), so an offset line follows the coast's sweep, not its jags.
pub(crate) fn offset(path: &[V], closed: bool, towards: f64, by: impl Fn(usize) -> f64, rounds: usize) -> Vec<V> {
    let ns = normals(path, closed, towards);
    let mut out: Vec<V> = path.iter().zip(&ns).enumerate().map(|(i, (&p, &q))| add(p, mul(q, by(i)))).collect();
    let n = out.len();
    for _ in 0..rounds {
        out = (0..n)
            .map(|i| {
                let (a, b) = if closed { (out[(i + n - 1) % n], out[(i + 1) % n]) } else { (out[i.saturating_sub(1)], out[(i + 1).min(n - 1)]) };
                lerp(out[i], mul(add(a, b), 0.5), 0.5)
            })
            .collect();
    }
    out
}

/// Which side of a closed path its outside lies on (for [`offset`]'s `towards`).
pub(crate) fn outward(path: &[V]) -> f64 {
    let n = path.len().max(1) as f64;
    let c = path.iter().fold([0.0, 0.0], |a, &p| add(a, mul(p, 1.0 / n)));
    let ns = normals(path, true, 1.0);
    let sum: f64 = path.iter().zip(&ns).map(|(&p, &q)| crate::hand::dot(sub(p, c), q)).sum();
    if sum >= 0.0 { 1.0 } else { -1.0 }
}

/// Dashes along `path`: each `on` long and `off` apart (seeded in their ranges), drawn with the
/// hand at `times` its weight.
pub(crate) fn dashes(hand: &Hand, rng: &mut Stream, path: &[V], on: [f64; 2], off: [f64; 2], times: f64) -> Result<MultiPolygon, HandError> {
    let mut along = vec![0.0];
    for w in path.windows(2) {
        along.push(along.last().copied().unwrap_or(0.0) + length(sub(w[1], w[0])));
    }
    let total = along.last().copied().unwrap_or(0.0);
    let at = |s: f64| -> V {
        let k = along.partition_point(|&a| a <= s).saturating_sub(1).min(path.len().saturating_sub(2));
        let span = along[k + 1] - along[k];
        lerp(path[k], path[k + 1], if span > 0.0 { (s - along[k]) / span } else { 0.0 })
    };
    let pen = heavier(hand, times);
    let mut marks = Vec::new();
    let mut s = rng.range(0.0, off[1]);
    while s < total {
        let len = rng.range(on[0], on[1]).min(total - s);
        if len > 2.0 * pen.weight {
            let steps = ((len / pen.step).ceil() as usize).clamp(1, 64);
            let pts: Vec<V> = (0..=steps).map(|i| at(s + len * i as f64 / steps as f64)).collect();
            let pts = grid_points(&pts)?;
            if pts.first() != pts.last() {
                marks.push(pen_line(&pen, rng, &pts)?);
            }
        }
        s += len + rng.range(off[0], off[1]);
    }
    union_all(marks)
}

/// The points of a smooth wandering path from `a` to `b`: the chord bowed by `bow` (a share of
/// its length, to its left for positive) and meandering by `meander` (likewise) over `waves`
/// waves, `n` points.
pub(crate) fn wander(rng: &mut Stream, a: V, b: V, bow: f64, meander: f64, waves: f64, n: usize) -> Vec<V> {
    let d = sub(b, a);
    let l = length(d);
    let side = perp(unit(d).unwrap_or([1.0, 0.0]));
    let phase = rng.unit();
    (0..=n)
        .map(|i| {
            let t = i as f64 / n as f64;
            let off = bow * 4.0 * t * (1.0 - t) + meander * canon_sin_cos(waves * t + phase).0 * (0.4 + 0.6 * t);
            add(lerp(a, b, t), mul(side, off * l))
        })
        .collect()
}

/// `path` bent so it runs exactly from `start` to `end`, each end's correction fading along it
/// ([`wander`]'s meander leaves its ends a little off): a river leaves and reaches its shores where
/// it is meant to.
fn pinned(mut path: Vec<V>, start: V, end: V) -> Vec<V> {
    let n = path.len();
    if let (Some(&first), Some(&last)) = (path.first(), path.last()) {
        let (a, b) = (sub(start, first), sub(end, last));
        for (i, p) in path.iter_mut().enumerate() {
            let t = i as f64 / (n - 1).max(1) as f64;
            *p = add(*p, add(mul(a, 1.0 - t), mul(b, t)));
        }
    }
    path
}

/// A coast round the closed `outline` (land inside): the land in `ground` (the map's land, which
/// hides what is under it), the sea round it in `sea` within `frame`, the coastline heavier on the
/// lower-right arc (the side away from the light), restated here and there, `lines` broken water
/// lines out to sea, each following a smoother copy of the coast, longer and sparser outwards, and
/// a smudged shore shadow on the sea side of the lower-right arc.
pub(crate) fn island(hand: &Hand, rng: &mut Stream, touch: &Touch, outline: &[V], frame: &MultiPolygon, lines: usize) -> Result<Vec<Mark>, HandError> {
    let land = region(&[grid_points(outline)?])?;
    let out = outward(outline);
    let n = outline.len();
    let mut marks =
        vec![Mark::new(Role::Sea, PartKind::Fill, combine(frame, &land, BoolOp::Difference)?), Mark::new(Role::Ground, PartKind::Fill, land.clone())];
    // The lower-right arc: from the right (turn 0) to the bottom and a little past, by index (the
    // blob starts on the left, turn 0.5).
    let (a, b) = ((n as f64 * 0.42) as usize, (n as f64 * 0.83) as usize);
    let arc: Vec<V> = outline[a..=b.min(n - 1)].to_vec();
    let bump = |i: usize| {
        let u = (i as f64 - a as f64) / (b - a).max(1) as f64;
        4.0 * u * (1.0 - u)
    };
    // The shore shadow: bands out from the arc, widest at its middle.
    let width = 1.4 * MU4 * rng.range(0.9, 1.2);
    let outer = offset(&arc, false, out, |i| width * bump(a + i), 2);
    let mut ring = arc.clone();
    ring.extend(outer.iter().rev());
    let shadow = combine(&region(&[grid_points(&ring)?])?, &land, BoolOp::Difference)?;
    for band in smudge(hand, rng, touch, &shadow)? {
        marks.push(Mark::new(Role::Shade, PartKind::Shade, band));
    }
    // Water lines.
    for k in 0..lines {
        let d = MU4 * (1.0 + 1.5 * k as f64) * rng.range(0.9, 1.1);
        let mut line = offset(outline, true, out, |_| d, 3 + 3 * k);
        line.push(line[0]);
        let kf = k as f64;
        let w = dashes(hand, rng, &line, [MU4 * (1.6 + kf), MU4 * (3.2 + 1.6 * kf)], [MU4 * (0.6 + 0.6 * kf), MU4 * (1.2 + kf)], 0.55)?;
        marks.push(Mark::new(Role::WaterInk, PartKind::Ink, combine(&w, frame, BoolOp::Intersection)?));
    }
    let mut closed_line: Vec<V> = outline.to_vec();
    closed_line.push(outline[0]);
    let coast = vec![pen_line(&heavier(hand, 1.1), rng, &grid_points(&closed_line)?)?, pen_line(&heavier(hand, 1.9), rng, &grid_points(&arc)?)?];
    let upper: Vec<GridPoint> = grid_points(&outline[..a.max(2)])?;
    if let Some(r) = super::restate(hand, rng, &Touch { restate: 1.0, ..touch.clone() }, &upper)? {
        marks.push(Mark::new(Role::ForestShade, PartKind::Ink, r));
    }
    marks.push(Mark::new(Role::Ink, PartKind::Ink, union_all(coast)?));
    Ok(marks)
}

/// How far past its end a river's water may run to meet the water it flows into: far enough to
/// close a mouth met at a slant down to about 20° (`tan 20° ≈ 0.36`, so three widths), and never
/// further than that land between the end and the water reaches (see [`mouth`]).
const PAST: f64 = 3.0;

/// `r` grown by `by` quanta (round joins).
pub(crate) fn grown(r: &MultiPolygon, by: f64) -> Result<MultiPolygon, HandError> {
    let q = fantasymapcraft_base::QUANTA_PER_MU as f64;
    Ok(fantasymapcraft_geom::grow(
        r,
        fantasymapcraft_base::Mu(by / q),
        fantasymapcraft_base::Mu(0.05),
        &fantasymapcraft_base::Limits::default(),
        &fantasymapcraft_geom::BooleanBudget::default(),
    )?)
}

/// `region` swept along `by`: every point it passes moving from where it is to `by` further (the
/// Minkowski sum of each outline with that segment). Holes are swept as filled.
fn swept(region_: &MultiPolygon, by: V) -> Result<MultiPolygon, HandError> {
    let positive = |mut l: Vec<V>| {
        let twice: f64 = (0..l.len())
            .map(|i| {
                let (a, b) = (l[i], l[(i + 1) % l.len()]);
                a[0] * b[1] - b[0] * a[1]
            })
            .sum();
        if twice < 0.0 {
            l.reverse();
        }
        (l, twice.abs())
    };
    let mut loops = Vec::new();
    for polygon in region_.polygons() {
        let ring: Vec<V> = polygon.outer().points().iter().map(|&q| crate::hand::v(q)).collect();
        let n = ring.len();
        loops.push(positive(ring.clone()).0);
        loops.push(positive(ring.iter().map(|&q| add(q, by)).collect()).0);
        for i in 0..n {
            let (a, b) = (ring[i], ring[(i + 1) % n]);
            let (band, area) = positive(vec![a, b, add(b, by), add(a, by)]);
            if area > 1.0 {
                loops.push(band);
            }
        }
    }
    let loops: Vec<Vec<GridPoint>> = loops.iter().map(|l| grid_points(l)).collect::<Result<_, _>>()?;
    region(&loops)
}

/// A river's water where it flows into `receiving` (a lake or the sea), or `None` when its end (at
/// `end`, `width` wide, flowing along `along`) meets none of that water within [`PAST`] widths
/// ahead: then nothing of the river changes. Otherwise its `body`, and the land between its end
/// and the water it meets, so the two waters meet without a paper wedge where the shore runs at a
/// slant. The water it meets is the one part of `receiving` it reaches first along the flow, in
/// the strip ahead of its end; `None` when two parts tie. The land is what of that strip lies
/// outside the water, cut to where that part lies ahead along the flow and short of where the flow
/// first enters it, in pieces that touch both the river's end and that part alone: never land
/// beside or beyond the water, nor round it, nor onto other water, however narrow the way. The
/// caller unites the result with the receiving water and cuts the receiving shore's lines by it, so
/// a shore stretch inside the river's water is gone, whatever the shore's points, and every other
/// shore stays.
pub fn mouth(body: &MultiPolygon, end: V, along: V, width: f64, receiving: &MultiPolygon) -> Result<Option<MultiPolygon>, HandError> {
    let along = unit(along).ok_or(HandError::Parameter("mouth direction"))?;
    if !(width.is_finite() && width > 0.0) {
        return Err(HandError::Parameter("mouth width"));
    }
    let across = mul(perp(along), width / 2.0);
    let ahead = mul(along, PAST * width);
    let strip = region(&[grid_points(&[add(end, across), add(add(end, across), ahead), add(sub(end, across), ahead), sub(end, across)])?])?;
    let from_end = |m: &MultiPolygon| {
        m.rings().flat_map(|r| r.points().iter()).map(|q| crate::hand::dot(sub(crate::hand::v(*q), end), along)).fold(f64::INFINITY, f64::min)
    };
    // The part of the receiving water the flow reaches first.
    let mut first: Option<(f64, MultiPolygon, MultiPolygon)> = None;
    let mut tied = false;
    for part in receiving.polygons() {
        let part = MultiPolygon::new([part.clone()]);
        let ahead_of_end = combine(&strip, &part, BoolOp::Intersection)?;
        if ahead_of_end.is_empty() {
            continue;
        }
        let at = from_end(&ahead_of_end);
        match &first {
            Some((best, ..)) if (at - best).abs() <= 1.0 => tied = true,
            Some((best, ..)) if at > *best => {}
            _ => {
                tied = false;
                first = Some((at, part, ahead_of_end));
            }
        }
    }
    let Some((_, into, water_ahead)) = first else { return Ok(None) };
    if tied {
        return Ok(None);
    }
    // Short of the water, in the lanes that have it ahead.
    let before = combine(&swept(&water_ahead, mul(ahead, -1.01))?, &swept(&water_ahead, mul(ahead, 1.01))?, BoolOp::Difference)?;
    let touches_end = |m: &MultiPolygon| m.rings().flat_map(|r| r.points().iter()).any(|q| crate::hand::dot(sub(crate::hand::v(*q), end), along).abs() <= 2.0);
    let joins = |m: &MultiPolygon| -> Result<bool, HandError> {
        Ok(union_all([m.clone(), into.clone()])?.polygons().len() == 1
            && union_all([m.clone(), receiving.clone()])?.polygons().len() == receiving.polygons().len())
    };
    let land = combine(&strip, receiving, BoolOp::Difference)?;
    let mut keep = vec![body.clone()];
    for piece in land.polygons() {
        let piece = MultiPolygon::new([piece.clone()]);
        if !touches_end(&piece) {
            continue;
        }
        for part in combine(&piece, &before, BoolOp::Intersection)?.polygons() {
            let part = MultiPolygon::new([part.clone()]);
            if touches_end(&part) && joins(&part)? {
                keep.push(part);
            }
        }
    }
    Ok(Some(union_all(keep)?))
}

/// A bank polyline carried on past its last point by [`PAST`] widths along `along`, for [`mouth`]'s
/// land to have its bank too; the caller keeps of it only what lies along the river's water.
fn carried(bank: &[V], along: V, width: f64) -> Vec<V> {
    let mut out = bank.to_vec();
    if let (Some(&last), Some(dir)) = (bank.last(), unit(along)) {
        out.push(add(last, mul(dir, PAST * width)));
    }
    out
}

/// A river from its source down to its mouth (`river`) on the shore of a lake (the closed `lake`
/// outline), the river widening from a single fine line to two banks; the lake with its shore, an
/// inner water line, its upper-left inner shore darkened (the land's shadow on the water) and
/// reeds at its far end. The river's water and the lake's (and `others`, other rivers' water that
/// meets the lake) are one water ([`mouth`]): the lake's shore line and its inner line are cut by
/// the rivers' water, the banks stop at the lake, and the shadow is the united water's. A width
/// that is not positive, a lake of fewer than three points or a point not finite is refused.
pub fn river_and_lake(
    hand: &Hand,
    rng: &mut Stream,
    touch: &Touch,
    river: [V; 2],
    lake: &[V],
    width: f64,
    others: &[MultiPolygon],
) -> Result<Vec<Mark>, HandError> {
    let [source, end] = river;
    if !(width.is_finite() && width > 0.0) || lake.len() < 3 || river.iter().chain(lake).flatten().any(|v| !v.is_finite()) {
        return Err(HandError::Parameter("river or lake"));
    }
    hand.check()?;
    let water = region(&[grid_points(lake)?])?;
    let path = pinned(wander(rng, source, end, 0.08, 0.06, 2.3, 120), source, end);
    let n = path.len();
    let ns = normals(&path, false, 1.0);
    let w_at = |i: usize| {
        let t = i as f64 / (n - 1) as f64;
        width * t * t
    };
    let split = (0..n).find(|&i| w_at(i) > 1.6 * hand.weight).unwrap_or(n - 1);
    let bank = |side: f64| -> Vec<V> { (split..n).map(|i| add(path[i], mul(ns[i], side * w_at(i) / 2.0))).collect() };
    let (left, right) = (bank(1.0), bank(-1.0));
    let along = sub(path[n - 1], path[n - 2]);
    let mut body_ring = left.clone();
    body_ring.extend(right.iter().rev());
    let body = if body_ring.len() >= 3 { region(&[grid_points(&body_ring)?])? } else { MultiPolygon::empty() };
    let met = mouth(&body, path[n - 1], along, width, &water)?;
    let own = met.clone().unwrap_or_else(|| body.clone());
    let rivers = union_all(std::iter::once(own.clone()).chain(others.iter().cloned()))?;
    let united = union_all([water.clone(), rivers.clone()])?;
    // The banks run on along the river's water to the lake, and stop there.
    let along_banks = grown(&own, hand.weight)?;
    let mut lines = vec![pen_line(&heavier(hand, 0.6), rng, &grid_points(&path[..=split.min(n - 1)])?)?];
    for b in [&left, &right] {
        if b.len() >= 2 {
            // Carried on to the lake only where the river meets it; drawn as it is otherwise.
            if met.is_some() {
                let carried = pen_line(&heavier(hand, 0.8), rng, &grid_points(&carried(b, along, width))?)?;
                lines.push(combine(&carried, &along_banks, BoolOp::Intersection)?);
            } else {
                lines.push(pen_line(&heavier(hand, 0.8), rng, &grid_points(b)?)?);
            }
        }
    }
    let river_lines = combine(&union_all(lines)?, &water, BoolOp::Difference)?;
    // Where the lake's own lines stop: the rivers' water, and the shore line's half-width round it.
    let shore_cut = grown(&rivers, 0.75 * hand.weight)?;
    let mut marks = vec![Mark::new(Role::Sea, PartKind::Fill, united.clone())];
    // Round a mouth, the lake's own marks (its shadow, its inner line) keep as far from the river's
    // water as the inner line lies from the shore.
    let inner_cut = grown(&rivers, 1.2 * MU4)?;
    // The upper-left inner shore of the united water, in the lake and clear of the mouths: what of
    // it lies outside it moved down and right.
    let b = water.bounds().map_or(MU4, |r| (r.max().x - r.min().x) as f64);

    for (k, d) in [0.07, 0.035].iter().enumerate() {
        let moved = super::shifted(&united, [d * b, d * b * 0.6])?;
        let band = combine(&combine(&combine(&united, &moved, BoolOp::Difference)?, &water, BoolOp::Intersection)?, &inner_cut, BoolOp::Difference)?;
        if !band.is_empty() && k < touch.bands[1] as usize {
            marks.push(Mark::new(Role::Shade, PartKind::Shade, band));
        }
    }
    let inner = offset(lake, true, -outward(lake), |_| 0.9 * MU4, 4);
    let inner_n = inner.len();
    let from = rng.next_u64() as usize % inner_n;
    let arc: Vec<V> = (0..inner_n * 2 / 3).map(|i| inner[(from + i) % inner_n]).collect();
    let inner_line = dashes(hand, rng, &arc, [MU4 * 3.0, MU4 * 6.0], [MU4 * 1.0, MU4 * 1.8], 0.5)?;
    marks.push(Mark::new(Role::WaterInk, PartKind::Ink, combine(&inner_line, &inner_cut, BoolOp::Difference)?));
    let mut shore: Vec<V> = lake.to_vec();
    shore.push(lake[0]);
    let shore = combine(&pen_line(&heavier(hand, 1.05), rng, &grid_points(&shore)?)?, &shore_cut, BoolOp::Difference)?;
    let mut ink = vec![shore, river_lines];
    // Reeds at the lake's far (right) end.
    let east = lake.iter().copied().fold(lake[0], |a, p| if p[0] > a[0] { p } else { a });
    let mut reeds = Vec::new();
    for k in 0..5 {
        let base = add(east, [-(0.4 + 0.5 * k as f64) * MU4 * rng.range(0.8, 1.2), (k as f64 - 2.0) * 0.9 * MU4]);
        reeds.push(tuft(hand, rng, base, 3, 0.9 * MU4, 0.18)?);
    }
    ink.push(union_all(reeds)?);
    marks.push(Mark::new(Role::Ink, PartKind::Ink, union_all(ink)?));
    Ok(marks)
}

/// A river's lower course along `course` (from, to), widening from `widths[0]` to `widths[1]`
/// between two banks, its water in `sea` (the map's water). An end in water (`waters`: what it
/// leaves at its start, what it flows into at its end) meets it as [`mouth`] says, its banks
/// carried along its water to that water and stopped there. Also its water, for the caller to
/// unite with those waters and cut their shore lines by.
pub(crate) fn stream(
    hand: &Hand,
    rng: &mut Stream,
    course: [V; 2],
    widths: [f64; 2],
    waters: [Option<&MultiPolygon>; 2],
) -> Result<(Vec<Mark>, MultiPolygon), HandError> {
    let ([from, to], [w0, w1]) = (course, widths);
    let path = pinned(wander(rng, from, to, -0.06, 0.05, 2.0, 80), from, to);
    let n = path.len();
    let ns = normals(&path, false, 1.0);
    let w_at = |i: usize| w0 + (w1 - w0) * i as f64 / (n - 1) as f64;
    let bank = |side: f64| -> Vec<V> { (0..n).map(|i| add(path[i], mul(ns[i], side * w_at(i) / 2.0))).collect() };
    let (left, right) = (bank(1.0), bank(-1.0));
    let mut ring = left.clone();
    ring.extend(right.iter().rev());
    let mut body = region(&[grid_points(&ring)?])?;
    let (back, ahead) = (sub(path[0], path[1]), sub(path[n - 1], path[n - 2]));
    let mut met = [false; 2];
    if let Some(w) = waters[0]
        && let Some(joined) = mouth(&body, path[0], back, w0, w)?
    {
        body = joined;
        met[0] = true;
    }
    if let Some(w) = waters[1]
        && let Some(joined) = mouth(&body, path[n - 1], ahead, w1, w)?
    {
        body = joined;
        met[1] = true;
    }
    // Each bank carried on along the river's water at an end that meets water, kept along it and
    // out of the waters; drawn as it is where the river meets none.
    let both = |b: &[V]| -> Vec<V> {
        let mut out: Vec<V> = b.iter().rev().copied().collect();
        if met[0] {
            out = carried(&out, back, w0);
        }
        out.reverse();
        if met[1] { carried(&out, ahead, w1) } else { out }
    };
    let banks =
        union_all([pen_line(&heavier(hand, 0.8), rng, &grid_points(&both(&left))?)?, pen_line(&heavier(hand, 0.8), rng, &grid_points(&both(&right))?)?])?;
    let mut banks = if met.iter().any(|&m| m) { combine(&banks, &grown(&body, hand.weight)?, BoolOp::Intersection)? } else { banks };
    for w in waters.into_iter().flatten() {
        banks = combine(&banks, w, BoolOp::Difference)?;
    }
    Ok((vec![Mark::new(Role::Sea, PartKind::Fill, body.clone()), Mark::new(Role::Ink, PartKind::Ink, banks)], body))
}

/// A tuft of `k` flicks from `base`, `tall` high, fanning out by `fan` (a share of `tall` per flick).
pub(crate) fn tuft(hand: &Hand, rng: &mut Stream, base: V, k: usize, tall: f64, fan: f64) -> Result<MultiPolygon, HandError> {
    let mut flicks = Vec::with_capacity(k);
    for j in 0..k {
        let spread = (j as f64 - (k as f64 - 1.0) / 2.0) * fan * tall;
        let foot = add(base, [spread * 0.25, 0.0]);
        let tip = add(base, [spread * rng.range(0.8, 1.3), -tall * rng.range(0.7, 1.1)]);
        flicks.push(pen_line(&Hand { weight: hand.weight * 0.45, taper: 0.45, ..hand.clone() }, rng, &[pt(foot)?, pt(tip)?])?);
    }
    union_all(flicks)
}

/// A road along `path`: HB dashes of uneven length; a trail along `trail`: short 2H flecks; and
/// a border along `border`: a dash and a dot by turns, with a smudged band along its inner side
/// (to its right as it runs). Each is cut where it would cross `avoid` (a settlement's ground), so
/// roads stop at the symbols they pass.
pub(crate) fn routes(
    hand: &Hand,
    rng: &mut Stream,
    touch: &Touch,
    path: &[V],
    trail: &[V],
    border: &[V],
    avoid: &MultiPolygon,
) -> Result<Vec<Mark>, HandError> {
    let road = road(hand, rng, path, avoid)?.region;
    let flecks = dashes(hand, rng, trail, [MU4 * 0.3, MU4 * 0.5], [MU4 * 0.8, MU4 * 1.1], 0.6)?;
    let mut dash_dot = Vec::new();
    let long = dashes(hand, rng, border, [MU4 * 2.4, MU4 * 2.6], [MU4 * 1.6, MU4 * 1.7], 0.85)?;
    dash_dot.push(long);
    let dots = dashes(hand, rng, border, [MU4 * 0.25, MU4 * 0.3], [MU4 * 3.9, MU4 * 4.1], 1.0)?;
    dash_dot.push(dots);
    let cut = |m: MultiPolygon| if avoid.is_empty() { Ok(m) } else { combine(&m, avoid, BoolOp::Difference) };
    let width = 0.45 * MU4;
    let inner = offset(border, false, -1.0, |_| width, 2);
    let mut ring = border.to_vec();
    ring.extend(inner.iter().rev());
    let band = cut(region(&[grid_points(&ring)?])?)?;
    let mut marks: Vec<Mark> = smudge(hand, rng, touch, &band)?.into_iter().map(|b| Mark::new(Role::Shade, PartKind::Shade, b)).collect();
    marks.push(Mark::new(Role::Ink, PartKind::Ink, cut(union_all(dash_dot)?)?));
    marks.push(Mark::new(Role::Ink, PartKind::Ink, road));
    marks.push(Mark::new(Role::Ink, PartKind::Shade, cut(flecks)?));
    Ok(marks)
}

/// A road along `path`: HB dashes of uneven length, cut where it would cross `avoid`.
pub(crate) fn road(hand: &Hand, rng: &mut Stream, path: &[V], avoid: &MultiPolygon) -> Result<Mark, HandError> {
    let road = dashes(hand, rng, path, [MU4 * 1.6, MU4 * 3.0], [MU4 * 0.8, MU4 * 1.3], 0.95)?;
    let road = if avoid.is_empty() { road } else { combine(&road, avoid, BoolOp::Difference)? };
    Ok(Mark::new(Role::Ink, PartKind::Ink, road))
}

/// Which texture [`texture`] scatters.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Texture {
    /// Tufts of three to five upward flicks over a tiny ground dash.
    Grass,
    /// Stacks of short level dashes, now and then a reed tuft or a water tick.
    Marsh,
    /// Single short level dashes.
    Dry,
}

/// Where a texture is scattered: over the rectangle from `min` to `max`, on a jittered grid `step`
/// apart, each spot kept with a chance falling from `dense` at the left to `sparse` at the right
/// (a density gradient into open land).
#[derive(Clone, Copy, Debug)]
pub struct Spread {
    pub min: V,
    pub max: V,
    pub step: f64,
    pub dense: f64,
    pub sparse: f64,
}

/// `kind` scattered as `at` says, none where `avoid` lies.
pub(crate) fn texture(hand: &Hand, rng: &mut Stream, kind: Texture, at: Spread, avoid: &MultiPolygon) -> Result<Vec<Mark>, HandError> {
    let Spread { min, max, step, dense, sparse } = at;
    let mut marks = Vec::new();
    let mut water = Vec::new();
    let cols = ((max[0] - min[0]) / step).floor().max(1.0) as usize;
    let rows = ((max[1] - min[1]) / step).floor().max(1.0) as usize;
    for r in 0..rows {
        for c in 0..cols {
            let u = c as f64 / cols as f64;
            let keep = dense + (sparse - dense) * u;
            let jitter = [rng.range(-0.4, 0.4) * step, rng.range(-0.4, 0.4) * step];
            let roll = rng.unit();
            if roll >= keep {
                continue;
            }
            let p = add([min[0] + (c as f64 + 0.5) * step, min[1] + (r as f64 + 0.5) * step], jitter);
            if !avoid.is_empty() && crate::hand::covers(avoid, pt(p)?) {
                continue;
            }
            let dash = |rng: &mut Stream, at: V, len: f64, times: f64| -> Result<MultiPolygon, HandError> {
                let tilt = rng.range(-0.04, 0.04) * len;
                pen_line(&Hand { weight: hand.weight * times, taper: 0.4, ..hand.clone() }, rng, &[pt(at)?, pt(add(at, [len, tilt]))?])
            };
            match kind {
                Texture::Grass => {
                    let k = 3 + (rng.next_u64() % 3) as usize;
                    let tall = step * rng.range(0.16, 0.26);
                    marks.push(tuft(&heavier(hand, 0.8), rng, p, k, tall, 0.1)?);
                    marks.push(dash(rng, add(p, [-0.12 * step, 0.02 * step]), 0.28 * step, 0.35)?);
                }
                Texture::Marsh => {
                    for j in 0..(2 + rng.next_u64() % 2) {
                        let len = step * rng.range(0.3, 0.55);
                        let at = add(p, [rng.range(-0.1, 0.1) * step, j as f64 * 0.12 * step]);
                        marks.push(dash(rng, at, len, 0.45)?);
                    }
                    if rng.unit() < 0.3 {
                        marks.push(tuft(hand, rng, add(p, [0.1 * step, -0.05 * step]), 3, step * 0.3, 0.15)?);
                    }
                    if rng.unit() < 0.4 {
                        water.push(dash(rng, add(p, [0.15 * step, 0.4 * step]), 0.25 * step, 0.4)?);
                    }
                }
                Texture::Dry => {
                    let len = step * rng.range(0.22, 0.38);
                    marks.push(dash(rng, p, len, 0.4)?);
                }
            }
        }
    }
    let mut out = vec![Mark::new(Role::Ink, PartKind::Shade, union_all(marks)?)];
    if !water.is_empty() {
        out.push(Mark::new(Role::WaterInk, PartKind::Ink, union_all(water)?));
    }
    Ok(out)
}

/// The line and tone specimens (cell 1), in a frame `w` wide: a pressure ramp from the hard
/// pencil's palest stroke to the soft pencil's pressed accent; a line restated and a line pressed
/// at its end; then four tone patches: hatching, cross-hatching, a smudge, and a smudge under
/// hatching.
pub(crate) fn specimens(hand: &Hand, rng: &mut Stream, touch: &Touch, w: f64) -> Result<Vec<Mark>, HandError> {
    let mut marks = Vec::new();
    // The ramp: 2H, 2H, HB light, HB, HB pressed, 6B pressed.
    let ramp = [
        (Role::WaterInk, PartKind::Ink, 0.5),
        (Role::WaterInk, PartKind::Ink, 0.8),
        (Role::Ink, PartKind::Shade, 0.7),
        (Role::Ink, PartKind::Ink, 1.0),
        (Role::Ink, PartKind::Ink, 1.5),
        (Role::Settlement, PartKind::Accent, 2.2),
    ];
    let seg = w / ramp.len() as f64;
    for (i, &(role, kind, times)) in ramp.iter().enumerate() {
        let a = [seg * i as f64 + 0.1 * seg, 3.0 * MU4];
        let b = [seg * (i as f64 + 0.9), 3.0 * MU4 + rng.range(-0.3, 0.3) * MU4];
        let path = wander(rng, a, b, 0.05, 0.02, 1.0, 24);
        marks.push(Mark::new(role, kind, pen_line(&heavier(hand, times), rng, &grid_points(&path)?)?));
    }
    // A restated line and a pressed one.
    let line = wander(rng, [0.05 * w, 7.5 * MU4], [0.45 * w, 7.0 * MU4], 0.08, 0.02, 1.0, 40);
    if let Some(r) = super::restate(hand, rng, &Touch { restate: 1.0, ..touch.clone() }, &grid_points(&line)?)? {
        marks.push(Mark::new(Role::ForestShade, PartKind::Ink, r));
    }
    marks.push(Mark::new(Role::Ink, PartKind::Ink, pen_line(hand, rng, &grid_points(&line)?)?));
    let line = wander(rng, [0.55 * w, 7.5 * MU4], [0.95 * w, 7.2 * MU4], -0.06, 0.02, 1.0, 40);
    marks.push(Mark::new(Role::Ink, PartKind::Ink, pen_line(hand, rng, &grid_points(&line)?)?));
    let end = &line[line.len() - 6..];
    marks.push(Mark::new(Role::Settlement, PartKind::Accent, super::press(hand, rng, touch, &grid_points(end)?)?));
    // Tone patches.
    let pw = w / 4.0;
    let (top, bottom) = (10.5 * MU4, 16.5 * MU4);
    for k in 0..4 {
        let x0 = pw * k as f64 + 0.1 * pw;
        let x1 = pw * (k as f64 + 1.0) - 0.1 * pw;
        let patch = blob(rng, [(x0 + x1) / 2.0, (top + bottom) / 2.0], (bottom - top) * 0.48, 0.12, 48);
        let face = region(&[grid_points(&patch)?])?;
        let hatched = |rng: &mut Stream, fall: V, lean: f64| -> Result<MultiPolygon, HandError> {
            let guide = grid_points(&[
                [x0 - MU4 - 0.6 * (bottom - top) * fall[0].min(0.0), top - 0.5 * MU4],
                [x1 + MU4 + 0.6 * (bottom - top) * (-fall[0]).max(0.0) + 0.6 * (bottom - top) * fall[0].max(0.0), top - 0.5 * MU4],
            ])?;
            let h = hatch(
                &Hand { hatch_angle: lean, hatch_spacing: hand.hatch_spacing * 0.8, ..hand.clone() },
                rng,
                &guide,
                fall,
                [(bottom - top) * 1.1, (bottom - top) * 1.3],
            )?;
            combine(&h.region, &face, BoolOp::Intersection)
        };
        match k {
            0 => marks.push(Mark::new(Role::Ink, PartKind::Shade, hatched(rng, [-0.5, 1.0], 0.03)?)),
            1 => {
                marks.push(Mark::new(Role::Ink, PartKind::Shade, hatched(rng, [-0.5, 1.0], 0.03)?));
                marks.push(Mark::new(Role::Ink, PartKind::Shade, hatched(rng, [0.6, 1.0], -0.03)?));
            }
            2 => marks.extend(smudge(hand, rng, touch, &face)?.into_iter().map(|b| Mark::new(Role::Shade, PartKind::Shade, b))),
            _ => {
                marks.extend(smudge(hand, rng, touch, &face)?.into_iter().map(|b| Mark::new(Role::Shade, PartKind::Shade, b)));
                marks.push(Mark::new(Role::Ink, PartKind::Shade, hatched(rng, [-0.5, 1.0], 0.03)?));
            }
        }
    }
    Ok(marks)
}
