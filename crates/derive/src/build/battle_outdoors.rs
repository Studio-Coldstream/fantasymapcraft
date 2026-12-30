//! What a Battle map's ground is drawn as outdoors (D338): bog, bare stone, a mass of rock and deep water, and the soft edge that
//! these but rock, and earth and grass, may have. All of it by code from the palette, on the map's cells, as `battle_floors`' patterns are.
//!
//! - **Bog** is dark wet earth, between the look's grass and its bare ground, with darker mud, small pools with a rim in the look's
//!   water, and pale reeds. Each stands wholly inside the area ([`Within`]): so many small shapes tell it from one water, in print too.
//! - **Stone** is the look's stone with cracks and a few flecks; it lies flat.
//! - **Rock** rises: a dark top with cracks and facets, inside a face as thick as a cave's, with a shadow to the lower right. It is a
//!   drawing and blocks no sight. **What is no wider than a dab of the brush** ([`outcrop`]) has no room for a top inside its face, which would
//!   leave a dark hole: it is an outcrop, pale on top, lit where the light falls and dark where it does not.
//! - **Deep water** is the look's water most of the way to its bank's colour, without a bank or a ripple: it lies in water, which has them.
//!
//! **A soft edge** fades outwards from the stored area, in bands ([`fade`]). Only the colour fades: what
//! is strewn on the ground ends with the area, and there is no line round it. The area itself comes first in the list, its fade over it
//! in the same colour, which leaves it as it was, so that a pick and a mark find the area and not the fade.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use fantasymapcraft_base::canon::canon_sin_cos;
use fantasymapcraft_base::{Limits, ObjectId, Quanta};
use fantasymapcraft_doc::{CoreKind, FloorKind, Map, Payload, SurfaceKind};
use fantasymapcraft_geom::{BoolOp, BooleanBudget, GridPoint, GridRect, MultiPolygon, Polygon, Ring, boolean};
use fantasymapcraft_pack::{Colour, Role as PaintRole};

use super::battle_floors::{BLOCK, Mark, PATTERN_CELLS, between, flat, ground_colour, marks, mix, palette, seeded, shade, shown, spans};
use super::plumbing::{Cx, Layer, Notes, grown, steps, toned, vertices};
use super::surfaces::painted;
use crate::list::{Item, Paint, PathStyle};
use crate::{DeriveError, Work};

/// What ground outdoors is drawn in (held apart by `packtool/it::ground::the_ground_outdoors_is_told_apart_in_every_view`), one of the kinds that is no room's floor; `None` for any other.
pub(super) fn colour(cx: &Cx<'_, '_>, notes: &mut Notes<'_>, kind: SurfaceKind) -> Option<Colour> {
    Some(match kind {
        SurfaceKind::Bog => shade(between(ground_colour(cx, notes, FloorKind::Dirt), painted(cx, notes, PaintRole::Green), 0.85), 0.7),
        SurfaceKind::Stone => painted(cx, notes, PaintRole::Stone),
        SurfaceKind::Rock => painted(cx, notes, PaintRole::Surround),
        SurfaceKind::DeepWater => {
            let water = painted(cx, notes, PaintRole::Water);
            between(water, bank(cx, water), 0.9)
        }
        _ => return None,
    })
}

/// The colour of the edge of `water`.
pub(super) fn bank(cx: &Cx<'_, '_>, water: Colour) -> Colour {
    palette(cx, PaintRole::WaterEdge).unwrap_or_else(|| shade(water, 0.6))
}

/// Which squares of a lattice lie wholly inside an area.
pub(super) struct Within {
    step: i64,
    /// Where the area's edges cross the middle of a row.
    rows: BTreeMap<i64, Vec<i64>>,
    /// The squares an edge runs through.
    touched: BTreeSet<(i64, i64)>,
}

impl Within {
    /// Of `area` on squares of `step` quanta, those near `region`.
    pub(super) fn new(work: &mut Work<'_>, area: &MultiPolygon, step: i64, region: GridRect) -> Result<Within, DeriveError> {
        let step = step.max(1);
        let (x0, x1) = (region.min().x.div_euclid(step), region.max().x.div_euclid(step));
        let (y0, y1) = (region.min().y.div_euclid(step), region.max().y.div_euclid(step));
        let mut out = Within { step, rows: BTreeMap::new(), touched: BTreeSet::new() };
        // A square is run through where an edge is in its open inside: one along a line of the lattice runs through neither beside it.
        let last = |v: i64| (v + step - 1).div_euclid(step) - 1;
        for (a, b) in area.rings().flat_map(Ring::edges) {
            let (lo, hi) = if a.y <= b.y { (a, b) } else { (b, a) };
            let (dx, dy) = (i128::from(hi.x - lo.x), i128::from(hi.y - lo.y));
            let at = |y: i64| if dy == 0 { lo.x } else { lo.x + i64::try_from(dx * i128::from(y - lo.y) / dy).unwrap_or(0) };
            let (from, to) = (lo.y.div_euclid(step).max(y0), last(hi.y).max(lo.y.div_euclid(step)).min(y1));
            work.spend(1 + to.saturating_sub(from).max(0).unsigned_abs())?;
            for row in from..=to {
                let (top, middle) = (row * step, row * step + step / 2);
                if lo.y <= middle && middle < hi.y {
                    out.rows.entry(row).or_default().push(at(middle));
                }
                if lo.y == hi.y && lo.y == top {
                    continue;
                }
                let (p, q) = if dy == 0 { (lo.x, hi.x) } else { (at(lo.y.max(top)), at(hi.y.min(top + step))) };
                let (from, to) = (p.min(q).div_euclid(step).max(x0), last(p.max(q)).min(x1));
                work.spend(1 + to.saturating_sub(from).max(0).unsigned_abs())?;
                out.touched.extend((from..=to).map(|c| (c, row)));
            }
        }
        Ok(out)
    }

    /// Whether every square `ring` reaches lies wholly inside the area.
    fn takes(&self, ring: &[GridPoint]) -> bool {
        GridRect::bounding(ring.iter().copied()).is_some_and(|b| {
            let of = |v: i64| v.div_euclid(self.step);
            (of(b.min().y)..=of(b.max().y)).all(|y| (of(b.min().x)..=of(b.max().x)).all(|x| self.holds(x, y)))
        })
    }

    /// Whether square `(x, y)` lies wholly inside the area.
    pub(super) fn holds(&self, x: i64, y: i64) -> bool {
        let middle = x * self.step + self.step / 2;
        !self.touched.contains(&(x, y)) && self.rows.get(&y).is_some_and(|r| r.iter().filter(|&&at| at < middle).count() % 2 == 1)
    }
}

/// The least length of a mass of rock, in cells: a piece that is nowhere so long, as a dab of the brush, is an outcrop.
pub const OUTCROP_CELLS: i64 = 4;

/// Whether `part` of the rock `id` is an outcrop and no mass: shorter than [`OUTCROP_CELLS`] either way, and touched by no rock of another
/// object that is shown, in whatever layer.
pub(super) fn outcrop(cx: &Cx<'_, '_>, notes: &mut Notes<'_>, work: &mut Work<'_>, id: ObjectId, part: &Polygon) -> Result<bool, DeriveError> {
    let most = OUTCROP_CELLS * cx.map.cell_side();
    let b = part.outer().bounds();
    if long(b) >= most {
        return Ok(false);
    }
    let rocks = match &notes.rocks {
        Some(rocks) => Arc::clone(rocks),
        None => {
            let rocks = Arc::new(Rocks::of(cx.map, notes, work, most)?);
            notes.rocks = Some(Arc::clone(&rocks));
            rocks
        }
    };
    let from = rocks.short.partition_point(|p| p.at.min().x < b.min().x - most);
    let short = rocks.short.iter().skip(from).take_while(|p| p.at.min().x <= b.max().x);
    for other in short.chain(&rocks.long) {
        work.spend(1)?;
        if other.of == id || !other.at.intersects(&b) {
            continue;
        }
        let area = match cx.map.object(other.of).map(|o| o.payload()) {
            Some(Payload::Surface(s)) => s.area.polygons().get(other.part),
            _ => None,
        };
        if let Some(other) = area
            && touch(part, other, work)?
        {
            return Ok(false);
        }
    }
    Ok(true)
}

/// The areas of the water of a map's Water layer that are drawn, once worked out for a build.
#[derive(Debug, Default)]
pub(super) struct Waters(Vec<(GridRect, ObjectId)>);

impl Waters {
    fn of(cx: &Cx<'_, '_>, notes: &mut Notes<'_>, work: &mut Work<'_>) -> Result<Waters, DeriveError> {
        let mut all = Vec::new();
        for &id in cx.map.layer(CoreKind::BattleWater).into_iter().flat_map(|c| &c.nodes).flat_map(|n| n.objects()) {
            work.spend(1)?;
            let Some(area) = area_of(cx.map, id) else { continue };
            if !cx.leaves_out(id) && notes.is_shown(cx.map, work, id)? {
                work.spend(steps(area.polygons().len()))?;
                all.extend(area.bounds().map(|b| (b, id)));
            }
        }
        Ok(Waters(all))
    }
}

fn area_of(map: &Map, id: ObjectId) -> Option<&MultiPolygon> {
    if let Some(Payload::Surface(s)) = map.object(id).map(|o| o.payload()) { Some(&s.area) } else { None }
}

/// What is seen of `part` of a rock in Terrain that water runs through ([`fantasymapcraft_doc::Surface::water_through`]): it is without what
/// the water of the Water layer that is drawn covers. The rock is stored whole, and is
/// whole again where the water is taken away or hidden. Of the whole piece, so that all tiles agree, and kept between a host's builds.
pub(super) fn dry(cx: &Cx<'_, '_>, notes: &mut Notes<'_>, work: &mut Work<'_>, part: &Polygon) -> Result<Arc<MultiPolygon>, DeriveError> {
    let waters = match &notes.waters {
        Some(waters) => Arc::clone(waters),
        None => {
            let waters = Arc::new(Waters::of(cx, notes, work)?);
            notes.waters = Some(Arc::clone(&waters));
            waters
        }
    };
    let whole = MultiPolygon::new([part.clone()]);
    let bounds = part.outer().bounds();
    work.spend(steps(waters.0.len()))?;
    let mut over = Vec::new();
    for area in waters.0.iter().filter(|(at, _)| at.intersects(&bounds)).filter_map(|&(_, id)| area_of(cx.map, id)) {
        for water in area.polygons().iter().filter(|p| p.outer().bounds().intersects(&bounds)) {
            for ring in water.rings() {
                work.spend(steps(ring.points().len()) / 8 + 1)?;
                over.extend(near(ring, &bounds));
            }
        }
    }
    if over.is_empty() {
        return Ok(Arc::new(whole));
    }
    let mut key = fantasymapcraft_base::blake3::Hasher::new();
    for loop_ in part.rings().map(Ring::points).chain(over.iter().map(Vec::as_slice)) {
        key.update(&steps(loop_.len()).to_le_bytes());
        for at in loop_ {
            key.update(&at.x.to_le_bytes());
            key.update(&at.y.to_le_bytes());
        }
    }
    let points = steps(over.iter().map(Vec::len).sum()).saturating_add(vertices(&whole));
    work.spend(points)?;
    let mut make = || {
        work.spend(points.saturating_mul(4))?;
        let water = MultiPolygon::from_loops(&over, &cx.limits, &BooleanBudget::default())?;
        Ok(Arc::new(boolean(&whole, &water, BoolOp::Difference, &cx.limits, &BooleanBudget::default())?))
    };
    match cx.given.and_then(|g| g.sheets()) {
        Some(sheets) => sheets.dry(key.finalize(), make),
        None => make(),
    }
}

/// `ring` as it is within `bounds`: each stretch of it that lies wholly on one side of them goes straight from its first point to its last,
/// which changes nothing within. `None` for one wholly on one side.
fn near(ring: &Ring, bounds: &GridRect) -> Option<Vec<GridPoint>> {
    let (lo, hi) = (bounds.min(), bounds.max());
    let sides = |p: GridPoint| u8::from(p.x < lo.x) | u8::from(p.x > hi.x) << 1 | u8::from(p.y < lo.y) << 2 | u8::from(p.y > hi.y) << 3;
    let mut out: Vec<GridPoint> = Vec::new();
    // The sides all points of the stretch lie on, and whether it has a last point apart from its first.
    let (mut on, mut two) = (0, false);
    let mut all = u8::MAX;
    for &p in ring.points() {
        let at = sides(p);
        all &= at;
        if on & at != 0 {
            on &= at;
            if two {
                out.pop();
            }
            two = true;
        } else {
            (on, two) = (at, false);
        }
        out.push(p);
    }
    (all == 0).then_some(out)
}

/// The longer side of `r`.
fn long(r: GridRect) -> i64 {
    (r.max().x - r.min().x).max(r.max().y - r.min().y)
}

/// The pieces of rock of a map that are shown, once worked out for a build: those as short as an outcrop from left to right, and the longer ones.
#[derive(Debug, Default)]
pub(super) struct Rocks {
    short: Vec<Piece>,
    long: Vec<Piece>,
}

#[derive(Debug)]
struct Piece {
    at: GridRect,
    of: ObjectId,
    /// Its place among that one's.
    part: usize,
}

impl Rocks {
    fn of(map: &Map, notes: &mut Notes<'_>, work: &mut Work<'_>, most: i64) -> Result<Rocks, DeriveError> {
        let mut out = Rocks::default();
        work.spend(steps(map.objects().len()))?;
        for object in map.objects().iter() {
            let Payload::Surface(s) = object.payload() else { continue };
            if s.kind != SurfaceKind::Rock || !notes.is_shown(map, work, object.id())? {
                continue;
            }
            work.spend(steps(s.area.polygons().len()))?;
            for (part, polygon) in s.area.polygons().iter().enumerate() {
                let at = polygon.outer().bounds();
                let to = if long(at) < most { &mut out.short } else { &mut out.long };
                to.push(Piece { at, of: object.id(), part });
            }
        }
        work.spend(steps(out.short.len()).saturating_mul(4))?;
        out.short.sort_by_key(|p| p.at.min().x);
        Ok(out)
    }
}

/// Whether two areas have a point in common, one of their edges too.
fn touch(a: &Polygon, b: &Polygon, work: &mut Work<'_>) -> Result<bool, DeriveError> {
    let bounds = a.outer().bounds();
    let near: Vec<_> = b.rings().flat_map(Ring::edges).filter(|&(p, q)| GridRect::new(p, q).intersects(&bounds)).collect();
    let all: usize = b.rings().map(|r| r.points().len()).sum();
    work.spend(steps(all).saturating_add(steps(near.len()).saturating_mul(steps(a.outer().points().len()))))?;
    if a.outer().edges().any(|e| near.iter().any(|&f| meet(e, f))) {
        return Ok(true);
    }
    // Apart, or one wholly in the other.
    let begins = |p: &Polygon| p.outer().points().first().copied();
    Ok(begins(a).is_some_and(|p| holds(b, p)) || begins(b).is_some_and(|p| holds(a, p)))
}

/// Which side of the line from `a` to `b` the point `p` lies on; 0 on it.
fn side(a: GridPoint, b: GridPoint, p: GridPoint) -> i128 {
    (i128::from(b.x - a.x) * i128::from(p.y - a.y) - i128::from(b.y - a.y) * i128::from(p.x - a.x)).signum()
}

/// Whether two edges have a point in common.
fn meet((a, b): (GridPoint, GridPoint), (c, d): (GridPoint, GridPoint)) -> bool {
    GridRect::new(a, b).intersects(&GridRect::new(c, d)) && side(a, b, c) * side(a, b, d) <= 0 && side(c, d, a) * side(c, d, b) <= 0
}

/// Whether `p`, on no edge of `area`, lies in it.
pub(super) fn holds(area: &Polygon, p: GridPoint) -> bool {
    let crossed = |(a, b): (GridPoint, GridPoint)| (a.y > p.y) != (b.y > p.y) && (side(a, b, p) > 0) == (b.y > a.y);
    area.rings().flat_map(Ring::edges).filter(|&e| crossed(e)).count() % 2 == 1
}

/// The top of an outcrop, and its rim in the light.
pub(super) fn outcrop_colours(cx: &Cx<'_, '_>, notes: &mut Notes<'_>, base: Colour) -> [Colour; 2] {
    let stone = painted(cx, notes, PaintRole::Stone);
    [between(base, stone, 0.6), shade(stone, 1.18)]
}

/// A closed soft shape about `(x, y)`, `rx` by `ry` quanta at most, as uneven as `seed` says.
fn blob((x, y): (i64, i64), (rx, ry): (i64, i64), seed: u64) -> Vec<GridPoint> {
    const POINTS: u32 = 18;
    let turn = |at: u32| ((seed >> at) % 64) as f64 / 64.0;
    (0..POINTS)
        .map(|k| {
            let t = f64::from(k) / f64::from(POINTS);
            let (sin, cos) = canon_sin_cos(t);
            let wave = |n: f64, at: u32| canon_sin_cos(n * t + turn(at)).0;
            let r = 0.76 + 0.13 * wave(2.0, 3) + 0.11 * wave(3.0, 13);
            GridPoint::new(x + (rx as f64 * r * cos).round() as i64, y + (ry as f64 * r * sin).round() as i64)
        })
        .collect()
}

/// A broken plate of rock about `(x, y)`: four to six corners, none alike.
fn plate((x, y): (i64, i64), size: i64, seed: u64) -> Vec<GridPoint> {
    let n = 4 + seed % 3;
    let first = ((seed >> 4) % 64) as f64 / 64.0;
    (0..n)
        .map(|k| {
            let u = seeded(seed, k as i64, 7);
            let (sin, cos) = canon_sin_cos(first + (k as f64 + 0.5 * (u % 64) as f64 / 64.0) / n as f64);
            let r = size as f64 * (0.5 + 0.5 * ((u >> 8) % 64) as f64 / 63.0);
            GridPoint::new(x + (r * cos).round() as i64, y + (r * sin).round() as i64)
        })
        .collect()
}

/// `ring` about `(x, y)`, `percent` as large.
fn sized(ring: &[GridPoint], (x, y): (i64, i64), percent: i64) -> Vec<GridPoint> {
    ring.iter().map(|p| GridPoint::new(x + (p.x - x) * percent / 100, y + (p.y - y) * percent / 100)).collect()
}

/// `u`'s eight bits from `at` as a number from `lo` to `hi`.
fn pick(u: u64, at: u32, lo: i64, hi: i64) -> i64 {
    lo + (hi - lo) * i64::try_from((u >> at) % 256).unwrap_or(0) / 255
}

/// A crack from `(x, y)`, `len` quanta long and `wide` at its root, thinning out, turning as `seed` says, with now and then a branch.
pub(super) fn crack((x, y): (i64, i64), len: i64, wide: i64, turn: u64, seed: u64, branches: bool, out: &mut Vec<Vec<GridPoint>>) {
    const BENDS: i64 = 5;
    let (mut at, mut turn) = ((x as f64, y as f64), turn % 32);
    let (mut left, mut right) = (Vec::new(), Vec::new());
    for k in 0..=BENDS {
        let u = seeded(seed, k, 3);
        turn = (turn + 32 + u % 5 - 2) % 32;
        let (sin, cos) = canon_sin_cos(turn as f64 / 32.0);
        let half = wide as f64 * (BENDS - k) as f64 / BENDS as f64 / 2.0;
        let side = |s: f64| GridPoint::new((at.0 - sin * half * s).round() as i64, (at.1 + cos * half * s).round() as i64);
        left.push(side(1.0));
        if k < BENDS {
            right.push(side(-1.0));
        }
        if branches && k == 2 && !u.is_multiple_of(3) {
            let off = if (u >> 8) & 1 == 0 { 5 } else { 27 };
            crack((at.0.round() as i64, at.1.round() as i64), len / 2, wide * 2 / 3, turn + off, mix(seed), false, out);
        }
        let step = len as f64 / BENDS as f64 * (0.7 + 0.6 * ((u >> 16) % 64) as f64 / 63.0);
        at = (at.0 + cos * step, at.1 + sin * step);
    }
    right.reverse();
    left.extend(right);
    out.push(left);
}

/// Every block of the lattice `area` spans that the list shows, its first square to its last.
fn blocks(cx: &Cx<'_, '_>, area: &MultiPolygon, cell: i64) -> Vec<(i64, i64)> {
    let Some((x0, x1, y0, y1)) = spans(area, cell) else { return Vec::new() };
    let rows = y0.div_euclid(BLOCK)..=(y1 - 1).div_euclid(BLOCK);
    let all = rows.flat_map(|by| (x0.div_euclid(BLOCK)..=(x1 - 1).div_euclid(BLOCK)).map(move |bx| (bx, by)));
    // A crack runs at most two cells past the block it begins in.
    all.filter(|&b| shown(cx, b, cell, 2)).collect()
}

/// The squares of block `(bx, by)`, `n` to a cell each way.
fn squares((bx, by): (i64, i64), n: i64) -> impl Iterator<Item = (i64, i64)> {
    let side = BLOCK * n;
    (by * side..(by + 1) * side).flat_map(move |y| (bx * side..(bx + 1) * side).map(move |x| (x, y)))
}

/// `loops` as one path in `colour`, onto `over`.
pub(super) fn put(work: &mut Work<'_>, over: &mut Vec<Item>, loops: Vec<Vec<GridPoint>>, colour: Colour) -> Result<(), DeriveError> {
    let shapes = MultiPolygon::new(loops.into_iter().filter_map(|l| Ring::new(l, &Limits::default()).ok()).map(|r| Polygon::new(r, [])));
    if !shapes.is_empty() {
        work.spend(vertices(&shapes))?;
        over.push(flat(&Arc::new(shapes), colour));
    }
    Ok(())
}

/// What lies on ground of `kind` in `base` over the whole of `area`, its shapes seeded by `seed`: nothing on deep water, nor over more
/// than [`PATTERN_CELLS`] cells, said.
pub(super) fn strewn(
    cx: &Cx<'_, '_>,
    notes: &mut Notes<'_>,
    work: &mut Work<'_>,
    lay: &Layer,
    (kind, base): (SurfaceKind, Colour),
    area: &MultiPolygon,
    (seed, cell): (u64, i64),
) -> Result<Vec<Item>, DeriveError> {
    let mut over = Vec::new();
    let Some((x0, x1, y0, y1)) = spans(area, cell).filter(|_| kind != SurfaceKind::DeepWater) else { return Ok(over) };
    if (x1 - x0).saturating_mul(y1 - y0) > PATTERN_CELLS {
        notes.plain_by(lay.kind, format!("a floor over more than {PATTERN_CELLS} cells is flat, without its pattern"));
        return Ok(over);
    }
    let blocks = blocks(cx, area, cell);
    work.spend(steps(blocks.len()).saturating_mul((BLOCK * BLOCK * 8).unsigned_abs()))?;
    match kind {
        SurfaceKind::Bog => {
            let water = shade(between(painted(cx, notes, PaintRole::Water), base, 0.2), 1.14);
            bog(cx, work, &mut over, [base, water, painted(cx, notes, PaintRole::Green)], area, &blocks, (seed, cell))?;
        }
        SurfaceKind::Stone => {
            for &b in &blocks {
                let mut cracks = Vec::new();
                for (x, y) in squares(b, 1).filter(|(x, y)| (x + 2 * y).rem_euclid(3) == 0) {
                    let u = seeded(seed ^ 0x5353, x, y);
                    if u % 100 < 62 {
                        let from = (x * cell + pick(u, 8, 0, cell), y * cell + pick(u, 16, 0, cell));
                        crack(from, pick(u, 24, cell * 7 / 10, cell * 3 / 2), (cell / 18).max(2), u >> 32, mix(u), true, &mut cracks);
                    }
                }
                put(work, &mut over, cracks, shade(base, 0.66))?;
            }
            let ground = super::battle_floors::Floor { kind: FloorKind::Dirt, region: area, seed: seed ^ 0x5354, cell, whole: false };
            for [_, light, dark] in marks(cx, work, &ground, Mark::Pebble)?.into_values() {
                put(work, &mut over, light, shade(base, 1.14))?;
                put(work, &mut over, dark, shade(base, 0.82))?;
            }
        }
        SurfaceKind::Rock => {
            for &b in &blocks {
                let (mut cracks, mut lit, mut dim) = (Vec::new(), Vec::new(), Vec::new());
                for (x, y) in squares(b, 1) {
                    let u = seeded(seed ^ 0x524b, x, y);
                    let at = (x * cell + pick(u, 8, 0, cell), y * cell + pick(u, 16, 0, cell));
                    let size = pick(u, 24, cell * 4 / 10, cell * 12 / 10);
                    match u % 100 {
                        0..24 => lit.push(plate(at, size, mix(u))),
                        24..46 => dim.push(plate(at, size, mix(u))),
                        _ => {}
                    }
                    if (x + 2 * y).rem_euclid(3) == 0 && (u >> 40) % 100 < 70 {
                        crack(at, pick(u, 48, cell * 9 / 10, cell * 7 / 4), (cell / 12).max(2), u >> 52, mix(u ^ 1), true, &mut cracks);
                    }
                }
                put(work, &mut over, dim, shade(base, 0.9))?;
                put(work, &mut over, lit, shade(base, 1.1))?;
                put(work, &mut over, cracks, shade(base, 0.45))?;
            }
        }
        _ => {}
    }
    Ok(over)
}

/// A bog's mud, pools and reeds (see the [module](self) docs).
fn bog(
    cx: &Cx<'_, '_>,
    work: &mut Work<'_>,
    over: &mut Vec<Item>,
    [base, water, green]: [Colour; 3],
    area: &MultiPolygon,
    blocks: &[(i64, i64)],
    (seed, cell): (u64, i64),
) -> Result<(), DeriveError> {
    let half = Within::new(work, area, cell / 2, grown(cx.region, (BLOCK + 2) * cell))?;
    for &b in blocks {
        let (mut mud, mut rims, mut pools, mut light, mut reeds) = (Vec::new(), Vec::new(), Vec::new(), Vec::new(), Vec::new());
        for (x, y) in squares(b, 1) {
            let u = seeded(seed ^ 0x424f, x, y);
            let at = (x * cell + pick(u, 8, 0, cell), y * cell + pick(u, 16, 0, cell));
            match u % 100 {
                0..38 => {
                    let size = (pick(u, 24, cell * 26 / 100, cell * 74 / 100), pick(u, 32, cell * 18 / 100, cell * 42 / 100));
                    let (ring, rim) = (blob(at, size, mix(u)), blob(at, (size.0 + cell / 14, size.1 + cell / 14), mix(u)));
                    if !half.takes(&rim) {
                        continue;
                    }
                    // A ripple on the larger ones, and reeds along the bank.
                    if size.0 > cell * 4 / 10 {
                        light.push(sized(
                            &Mark::Ripple.outline().iter().map(|&(x, y)| GridPoint::new(at.0 + x * cell / 64, at.1 + y * cell / 64)).collect::<Vec<_>>(),
                            at,
                            90,
                        ));
                    }
                    for k in 0..2 + (u >> 40) % 3 {
                        let v = seeded(u, k as i64, 11);
                        if let Some(p) = usize::try_from(v % 18).ok().and_then(|i| rim.get(i)) {
                            reeds.push(tuft((p.x, p.y), cell * pick(v, 8, 80, 135) / 100, v));
                        }
                    }
                    pools.push(ring);
                    rims.push(rim);
                }
                38..66 => mud.push(blob(at, (pick(u, 24, cell * 30 / 100, cell * 90 / 100), pick(u, 32, cell * 20 / 100, cell * 50 / 100)), mix(u))),
                66..94 => reeds.push(tuft(at, cell * pick(u, 24, 70, 120) / 100, u)),
                _ => {}
            }
        }
        // A tuft stands or falls as one.
        reeds.retain(|t| half.takes(&t.concat()));
        mud.retain(|m| half.takes(m));
        put(work, over, mud, shade(base, 0.86))?;
        put(work, over, rims, shade(base, 0.6))?;
        put(work, over, pools, water)?;
        put(work, over, light, shade(water, 1.25))?;
        put(work, over, reeds.into_iter().flatten().collect(), shade(green, 1.12))?;
    }
    Ok(())
}

/// A tuft of three or four reeds that stand up from `(x, y)`, each a blade of its own, in half a cell.
fn tuft((x, y): (i64, i64), cell: i64, u: u64) -> Vec<Vec<GridPoint>> {
    let q = |v: i64| v * cell / 64;
    // Each blade's foot and tip, in 64ths of a cell.
    const BLADES: [(i64, i64, i64); 4] = [(-3, -7, -7), (0, 1, -12), (3, 7, -9), (1, 3, -5)];
    let flip = if (u >> 40) & 1 == 0 { 1 } else { -1 };
    let blades = BLADES.iter().take(3 + usize::from((u >> 41) & 1 == 0));
    blades
        .map(|&(foot, tip, high)| {
            let at = |dx: i64, dy: i64| GridPoint::new(x + flip * q(dx), y + q(dy));
            vec![at(foot - 1, 6), at(foot + 1, 6), at(tip, high)]
        })
        .collect()
}

/// The most bands of a fade, and how many a cell of it has: at 70 pixels a cell a band is under three pixels wide. A screen that shows them
/// smaller draws fewer ([`DisplayList::thin_fades`](crate::DisplayList::thin_fades)).
const MOST_BANDS: i64 = 20;
const BANDS_A_CELL: i64 = 24;

/// The fade round `area`, `softness` quanta wide, in `colour`, outermost band first: each the area's outline drawn as wide a line as reaches
/// it, on both sides, at the opacity that makes those over one another fade evenly. All share one outline, without the notches a band is too
/// wide to show ([`plainer`]), and no more is worked out: a fade by the coast treatment, as a biome's is, took seconds for a page of rough
/// bog (D338). None in a list that leaves fades out.
pub(super) fn fade(cx: &Cx<'_, '_>, work: &mut Work<'_>, area: &MultiPolygon, softness: u32, cell: i64, colour: Colour) -> Result<Vec<Item>, DeriveError> {
    let softness = i64::from(softness);
    if softness == 0 || cx.leave.fades {
        return Ok(Vec::new());
    }
    let bands = (softness * BANDS_A_CELL / cell.max(1)).clamp(3, MOST_BANDS);
    let outline = Arc::new(plainer(work, area, softness / (bands + 1) / 2)?);
    work.spend(vertices(&outline).saturating_mul(bands.unsigned_abs()))?;
    let band = (1..=bands).rev().filter(|_| !outline.is_empty());
    Ok(band
        .map(|k| Item::Path {
            geom: Arc::clone(&outline),
            style: PathStyle::Stroke { width: Quanta((2 * softness * k / (bands + 1)).max(1)) },
            // With those outside it, k of bands + 1 parts are left to what is beneath.
            paint: Paint::Solid(toned(colour, 1.0 / (k as f64 + 1.0))),
        })
        .collect())
}

/// `area` with fewer points: each left out lies within `slack` quanta of the straight line that takes its place. From the start of each
/// ring, so the same in every tile. A part or a hole too small to be anything but itself stays as it is, for it fades too.
fn plainer(work: &mut Work<'_>, area: &MultiPolygon, slack: i64) -> Result<MultiPolygon, DeriveError> {
    /// The most points one line takes the place of.
    const RUN: usize = 48;
    let ring = |ring: &Ring, work: &mut Work<'_>| -> Result<Ring, DeriveError> {
        let points = ring.points();
        let mut out = Vec::new();
        let mut at = 0;
        while let Some(&from) = points.get(at) {
            out.push(from);
            let near = |to: usize| {
                let Some(&end) = points.get(to) else { return false };
                let (dx, dy) = ((end.x - from.x) as f64, (end.y - from.y) as f64);
                let long2 = dx * dx + dy * dy;
                points.get(at + 1..to).unwrap_or_default().iter().all(|p| {
                    let (x, y) = ((p.x - from.x) as f64, (p.y - from.y) as f64);
                    let along = if long2 > 0.0 { ((x * dx + y * dy) / long2).clamp(0.0, 1.0) } else { 0.0 };
                    let (ex, ey) = (x - along * dx, y - along * dy);
                    ex * ex + ey * ey <= (slack * slack) as f64
                })
            };
            let mut next = at + 1;
            while next - at < RUN && near(next + 1) {
                next += 1;
            }
            work.spend(steps((next - at) * (next - at)))?;
            at = next;
        }
        Ok(Ring::new(out, &Limits::default()).unwrap_or_else(|_| ring.clone()))
    };
    let mut parts = Vec::new();
    for part in area.polygons() {
        let outer = ring(part.outer(), work)?;
        let holes = part.holes().iter().map(|hole| ring(hole, work)).collect::<Result<Vec<_>, _>>()?;
        parts.push(Polygon::new(outer, holes));
    }
    Ok(MultiPolygon::new(parts))
}
