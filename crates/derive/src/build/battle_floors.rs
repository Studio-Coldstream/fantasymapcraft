//! What a Battle map's floors and ground are drawn as (R7 B0, B1): the patterns a room's floor (`wall_plans`) and a
//! drawn area of ground ([`draw`], a `doc::Surface` of a Battle kind) share, and the areas' water, pits and edges.
//!
//! **Patterns**, by code from the palette, seeded by the room or area and laid on the map's cells, so they stand where
//! they stand whatever the room's or area's bounds (growing one moves no joint):
//! - flagstone: stones on the cell lattice (one cell, two, a cell split in two, two by two) with `joint` between them, a
//!   few a shade darker or lighter than `floor`, their edges a little uneven, so the grid's straight line reads as a
//!   line of its own along a joint;
//! - planks: boards a quarter cell wide along the longer side, their ends staggered on the half cells, in shades of
//!   `planks` with dark gaps;
//! - dirt: earth, between `stone` and `planks`, with pebbles; grass: `green` with tufts.
//!
//! **In blocks.** A pattern is cut to its region by a clip, not by a boolean, and is built in blocks of [`BLOCK`] cells
//! square on the map's lattice, each shade of a block one path, only the blocks a list's area meets: a tile costs what
//! it shows, and every path in it is the whole map's own. Over more than [`PATTERN_CELLS`] cells a floor is flat, said.
//!
//! **Areas of ground** (R7 B1). Each kind is its pattern with a drawn edge. **Water** is `water` darkening to
//! `water_edge` towards its bank in [`BANDS`] bands (05-themes §4.3), with ripples where it is open. A **pit** is dark,
//! darkest under its upper left rim, where the light does not reach (it is from the upper left), and paler below it. A
//! **cave** (B10) is earth in a face of rock as thick as a wall, darkening to it.
//! **What lies outdoors**, bog, bare stone, rock and deep water, and the soft edge ground may have, is `battle_outdoors`'. An
//! area in the Ground layer lies under every room, one in the Floors layer on the rooms' floors and under their walls'
//! shadows: the layers' order.
//!
//! **Colours.** A role the look does not paint is drawn in a stand-in and reported, as a town's areas are
//! ([`super::surfaces::painted`]): grass, in a palette that has no `green`.

use std::collections::BTreeMap;
use std::sync::Arc;

use fantasymapcraft_base::{Limits, ObjectId, Quanta};
use fantasymapcraft_doc::{CoreKind, FloorKind, Surface, SurfaceKind};
use fantasymapcraft_geom::{GridPoint, GridRect, MultiPolygon, Polygon, Ring};
use fantasymapcraft_pack::{Colour, Role as PaintRole};

use super::Role;
use super::battle_outdoors::{self, Within};
use super::outcrop_tops;
use super::plumbing::{Cx, Layer, Notes, grown, steps, toned, vertices};
use super::surfaces::painted;
use crate::list::{Item, Opacity, Paint, PathStyle};
use crate::{DeriveError, Work};

/// The most cells of one room or area that get a drawn floor; a larger one is flat, said.
pub(super) const PATTERN_CELLS: i64 = 1 << 14;
/// How many cells a side a pattern's blocks are.
pub(super) const BLOCK: i64 = 8;
/// The bands water darkens to its bank in, and a pit pales from its rim in.
const BANDS: i64 = 6;

/// The colour the look's palette gives `role`, if it has one.
pub(super) fn palette(cx: &Cx<'_, '_>, role: PaintRole) -> Option<Colour> {
    cx.palette.and_then(|p| super::biomes::painted_by(p, role)).map(|(c, _)| c)
}

/// `c` with its red, green and blue times `f`.
pub(super) fn shade(c: Colour, f: f64) -> Colour {
    let [r, g, b, a] = c.0;
    let s = |v: u8| (f64::from(v) * f).round().clamp(0.0, 255.0) as u8;
    Colour([s(r), s(g), s(b), a])
}

/// The colour `t` (0 to 1) of the way from `a` to `b`.
pub(super) fn between(a: Colour, b: Colour, t: f64) -> Colour {
    let ([r, g, b0, o], [x, y, z, _]) = (a.0, b.0);
    let m = |p: u8, q: u8| (f64::from(p) + (f64::from(q) - f64::from(p)) * t).round().clamp(0.0, 255.0) as u8;
    Colour([m(r, x), m(g, y), m(b0, z), o])
}

/// SplitMix64's finaliser: a room's, a board's or a stone's own number from its seed.
pub(super) fn mix(z: u64) -> u64 {
    let z = z.wrapping_add(0x9E37_79B9_7F4A_7C15);
    let z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    let z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

pub(super) fn seeded(seed: u64, a: i64, b: i64) -> u64 {
    mix(mix(seed ^ (a as u64).wrapping_mul(0xA24B_AED4_963E_E407)) ^ (b as u64).wrapping_mul(0x9FB2_1C65_1E98_DF25))
}

/// What a floor of `kind` is drawn in; a room's in a look with no palette, the Floors layer's fill.
pub(super) fn floor_colour(cx: &Cx<'_, '_>, notes: &mut Notes<'_>, kind: FloorKind) -> Colour {
    if cx.palette.is_none() {
        return notes.colours.role(CoreKind::BattleFloors, Role::Fill);
    }
    ground_colour(cx, notes, kind)
}

/// What ground of `kind` is drawn in, or its stand-in, reported.
pub(super) fn ground_colour(cx: &Cx<'_, '_>, notes: &mut Notes<'_>, kind: FloorKind) -> Colour {
    match kind {
        FloorKind::Flagstone => painted(cx, notes, PaintRole::Floor),
        FloorKind::Planks => painted(cx, notes, PaintRole::Planks),
        // Earth: between the look's stone and its wood, so it shows on the stone round the rooms.
        FloorKind::Dirt => shade(between(painted(cx, notes, PaintRole::Stone), painted(cx, notes, PaintRole::Planks), 0.55), 0.84),
        FloorKind::Grass => painted(cx, notes, PaintRole::Green),
    }
}

/// A floor to lay: what it is, where, its own seed and the side of the map's cells in quanta.
pub(super) struct Floor<'g> {
    pub kind: FloorKind,
    pub region: &'g MultiPolygon,
    pub seed: u64,
    pub cell: i64,
    /// Tufts and pebbles stand only where they are wholly inside it: its edge is soft.
    pub whole: bool,
}

/// The shapes of a pattern, by the block they are in, each block's in up to three shades.
pub(super) type Blocks = BTreeMap<(i64, i64), [Vec<Vec<GridPoint>>; 3]>;

/// Lays `floor` into `items` (see the [module](self) docs): flat in a look with no palette.
pub(super) fn lay(
    cx: &Cx<'_, '_>,
    notes: &mut Notes<'_>,
    work: &mut Work<'_>,
    items: &mut Vec<Item>,
    layer: CoreKind,
    floor: &Floor<'_>,
) -> Result<(), DeriveError> {
    let base = floor_colour(cx, notes, floor.kind);
    let blocks = if cx.palette.is_some() { pattern(cx, notes, work, layer, floor)? } else { None };
    work.spend(vertices(floor.region))?;
    laid(notes, work, items, layer, &Arc::new(floor.region.clone()), (floor.kind, base, joint_of(cx, floor.kind, base)), blocks)
}

/// The colour between the stones or boards of a floor of `kind` in `base`.
fn joint_of(cx: &Cx<'_, '_>, kind: FloorKind, base: Colour) -> Colour {
    match kind {
        FloorKind::Flagstone => palette(cx, PaintRole::Joint).unwrap_or_else(|| shade(base, 0.75)),
        FloorKind::Planks => shade(base, 0.6),
        FloorKind::Dirt | FloorKind::Grass => base,
    }
}

/// `region` filled and, where there is a pattern, its blocks over it, clipped to it.
fn laid(
    notes: &mut Notes<'_>,
    work: &mut Work<'_>,
    items: &mut Vec<Item>,
    layer: CoreKind,
    region: &Arc<MultiPolygon>,
    (kind, base, joint): (FloorKind, Colour, Colour),
    blocks: Option<Blocks>,
) -> Result<(), DeriveError> {
    let under = if blocks.is_some() { joint } else { base };
    items.push(flat(region, under));
    let Some(blocks) = blocks else { return Ok(()) };
    let shades = match kind {
        FloorKind::Flagstone => [1.0, 0.93, 1.05],
        FloorKind::Planks => [1.0, 0.92, 1.07],
        FloorKind::Dirt => [0.82, 1.18, 0.72],
        // The tufts tell grass from timber where a look's green and wood are one colour to who sees no red or no green (D327).
        FloorKind::Grass => [0.7, 1.26, 0.6],
    };
    let mut over = Vec::new();
    for lists in blocks.into_values() {
        for (loops, f) in lists.into_iter().zip(shades) {
            let shapes = MultiPolygon::new(loops.into_iter().filter_map(|l| Ring::new(l, &Limits::default()).ok()).map(|r| Polygon::new(r, [])));
            if !shapes.is_empty() {
                work.spend(vertices(&shapes))?;
                over.push(flat(&Arc::new(shapes), shade(base, f)));
            }
        }
    }
    clipped(notes, work, items, layer, region, over)
}

/// `geom` filled in `colour`.
pub(super) fn flat(geom: &Arc<MultiPolygon>, colour: Colour) -> Item {
    Item::Path { geom: Arc::clone(geom), style: PathStyle::Fill, paint: Paint::Solid(colour) }
}

/// `over` as one group clipped to `region`; nothing when it is empty.
fn clipped(
    notes: &mut Notes<'_>,
    work: &mut Work<'_>,
    items: &mut Vec<Item>,
    layer: CoreKind,
    region: &Arc<MultiPolygon>,
    over: Vec<Item>,
) -> Result<(), DeriveError> {
    if over.is_empty() {
        return Ok(());
    }
    work.spend(vertices(region))?;
    let clip = notes.defs.add_clip(Arc::clone(region))?;
    notes.count_items(steps(over.len()), work)?;
    items.push(Item::Group { layer, object: None, consequence: false, opacity: Opacity::OPAQUE, clip: Some(clip), items: over });
    Ok(())
}

/// The pattern of `floor` in the blocks the list's area meets; `None` when it covers too many cells, said.
fn pattern(cx: &Cx<'_, '_>, notes: &mut Notes<'_>, work: &mut Work<'_>, layer: CoreKind, floor: &Floor<'_>) -> Result<Option<Blocks>, DeriveError> {
    let Some((x0, x1, y0, y1)) = spans(floor.region, floor.cell) else { return Ok(None) };
    if (x1 - x0).saturating_mul(y1 - y0) > PATTERN_CELLS {
        notes.plain_by(layer, format!("a floor over more than {PATTERN_CELLS} cells is flat, without its pattern"));
        return Ok(None);
    }
    Ok(Some(match floor.kind {
        FloorKind::Flagstone => flagstones(cx, work, floor)?,
        FloorKind::Planks => planks(cx, work, floor)?,
        FloorKind::Dirt => marks(cx, work, floor, Mark::Pebble)?,
        FloorKind::Grass => marks(cx, work, floor, Mark::Tuft)?,
    }))
}

/// Whether the block at `(bx, by)` of cells of `cell` quanta, its shapes reaching `reach` cells past it, meets the area
/// the list is for.
pub(super) fn shown(cx: &Cx<'_, '_>, (bx, by): (i64, i64), cell: i64, reach: i64) -> bool {
    let (side, out) = (BLOCK * cell, reach * cell);
    GridRect::new(GridPoint::new(bx * side - out, by * side - out), GridPoint::new((bx + 1) * side + out, (by + 1) * side + out)).intersects(&cx.region)
}

/// The cells `region` spans, `[x0, x1)` by `[y0, y1)`, on a lattice of `step` quanta; `None` for an empty one.
pub(super) fn spans(region: &MultiPolygon, step: i64) -> Option<(i64, i64, i64, i64)> {
    let b = region.bounds()?;
    let step = step.max(1);
    Some((b.min().x.div_euclid(step), (b.max().x + step - 1).div_euclid(step), b.min().y.div_euclid(step), (b.max().y + step - 1).div_euclid(step)))
}

/// The rectangle `x0..x1` by `y0..y1` (quanta) with its corners cut by `cut`, as a ring's points.
fn stone(x0: i64, y0: i64, x1: i64, y1: i64, cut: i64) -> Vec<GridPoint> {
    let c = cut.min((x1 - x0) / 3).min((y1 - y0) / 3).max(0);
    let p = GridPoint::new;
    if c == 0 {
        return vec![p(x0, y0), p(x1, y0), p(x1, y1), p(x0, y1)];
    }
    vec![p(x0 + c, y0), p(x1 - c, y0), p(x1, y0 + c), p(x1, y1 - c), p(x1 - c, y1), p(x0 + c, y1), p(x0, y1 - c), p(x0, y0 + c)]
}

/// The stone filling `(x0, y0, x1, y1)`, its corners cut by `gap` and each of its points drawn in by up to `gap` each
/// way as `seed` says.
fn hewn((x0, y0, x1, y1): (i64, i64, i64, i64), gap: i64, seed: u64) -> Vec<GridPoint> {
    let (mx, my) = ((x0 + x1) / 2, (y0 + y1) / 2);
    stone(x0, y0, x1, y1, gap)
        .into_iter()
        .enumerate()
        .map(|(i, p)| {
            let u = seeded(seed, i as i64, 0);
            let (dx, dy) = (gap * (u % 8) as i64 / 8, gap * ((u >> 8) % 8) as i64 / 8);
            GridPoint::new(p.x + dx * (mx - p.x).signum(), p.y + dy * (my - p.y).signum())
        })
        .collect()
}

/// The stones of a flagstone floor (see the [module](self) docs). Which cells each takes is worked out over the whole
/// floor, so it is the same for every area shown.
fn flagstones(cx: &Cx<'_, '_>, work: &mut Work<'_>, floor: &Floor<'_>) -> Result<Blocks, DeriveError> {
    let mut blocks = Blocks::new();
    let (seed, cell) = (mix(floor.seed ^ 0x0066_6c6f_6f72), floor.cell);
    let Some((x0, x1, y0, y1)) = spans(floor.region, cell) else { return Ok(blocks) };
    let (w, h) = (x1 - x0, y1 - y0);
    work.spend(steps(usize::try_from(w * h).unwrap_or(usize::MAX)))?;
    let gap = (cell / 32).max(1);
    let mut taken = vec![false; usize::try_from(w * h).unwrap_or(0)];
    let free = |taken: &[bool], c: i64, r: i64| c < w && r < h && taken.get(usize::try_from(r * w + c).unwrap_or(usize::MAX)) == Some(&false);
    for r in 0..h {
        for c in 0..w {
            if !free(&taken, c, r) {
                continue;
            }
            let u = seeded(seed, x0 + c, y0 + r);
            let (mut sw, mut sh) = match u % 100 {
                0..45 => (1, 1),
                45..70 => (2, 1),
                70..88 => (1, 2),
                _ => (2, 2),
            };
            if !(0..sw).all(|i| (0..sh).all(|j| free(&taken, c + i, r + j))) {
                (sw, sh) = (1, 1);
            }
            for i in 0..sw {
                for j in 0..sh {
                    if let Some(t) = taken.get_mut(usize::try_from((r + j) * w + c + i).unwrap_or(usize::MAX)) {
                        *t = true;
                    }
                }
            }
            let block = ((x0 + c).div_euclid(BLOCK), (y0 + r).div_euclid(BLOCK));
            if !shown(cx, block, cell, 1) {
                continue;
            }
            work.spend(8)?;
            let (qx, qy) = ((x0 + c) * cell, (y0 + r) * cell);
            let (ex, ey) = (qx + sw * cell, qy + sh * cell);
            // A one-cell stone is now and then two halves.
            let halves: Vec<(i64, i64, i64, i64)> = match (sw, sh, (u >> 8) % 100) {
                (1, 1, 0..14) => vec![(qx, qy, qx + cell / 2, ey), (qx + cell / 2, qy, ex, ey)],
                (1, 1, 14..26) => vec![(qx, qy, ex, qy + cell / 2), (qx, qy + cell / 2, ex, ey)],
                _ => vec![(qx, qy, ex, ey)],
            };
            for (k, (a, b, cc, d)) in halves.into_iter().enumerate() {
                let tint = match (u >> (16 + 4 * k)) % 6 {
                    0 => 1,
                    1 => 2,
                    _ => 0,
                };
                if let Some(list) = blocks.entry(block).or_default().get_mut(tint) {
                    list.push(hewn((a + gap / 2, b + gap / 2, cc - gap / 2, d - gap / 2), gap, mix(u ^ k as u64)));
                }
            }
        }
    }
    Ok(blocks)
}

/// The boards of a plank floor (see the [module](self) docs). Each row's joints repeat on the map's lattice, two boards
/// of 3 to 6 half cells and then again, from an offset of its own: they stand where they stand whatever the floor's
/// bounds, so growing a room moves none (review of #887).
fn planks(cx: &Cx<'_, '_>, work: &mut Work<'_>, floor: &Floor<'_>) -> Result<Blocks, DeriveError> {
    let mut blocks = Blocks::new();
    let (seed, cell) = (mix(floor.seed ^ 0x0066_6c6f_6f72), floor.cell);
    let Some(b) = floor.region.bounds() else { return Ok(blocks) };
    // Boards run along the longer side.
    let along_x = b.max().x - b.min().x >= b.max().y - b.min().y;
    let (lo_a, hi_a, lo_c, hi_c) = if along_x { (b.min().x, b.max().x, b.min().y, b.max().y) } else { (b.min().y, b.max().y, b.min().x, b.max().x) };
    let (board, step) = ((cell / 4).max(1), (cell / 2).max(1));
    let (k0, k1) = (lo_c.div_euclid(board), (hi_c + board - 1).div_euclid(board));
    let (s0, s1) = (lo_a.div_euclid(step), (hi_a + step - 1).div_euclid(step));
    let gap = (cell / 40).max(1);
    for k in k0..k1 {
        work.spend(1 + s1.abs_diff(s0))?;
        let u = seeded(seed, k, 0);
        let (l1, l2) = (3 + i64::try_from(u % 4).unwrap_or(0), 3 + i64::try_from((u >> 8) % 4).unwrap_or(0));
        let period = l1 + l2;
        let offset = i64::try_from((u >> 16) % 64).unwrap_or(0) % period;
        let mut c = (s0 - offset).div_euclid(period);
        while offset + c * period < s1 {
            let start = offset + c * period;
            for (j, (s, len)) in [(start, l1), (start + l1, l2)].into_iter().enumerate() {
                let (along, across) = (s.div_euclid(2 * BLOCK), k.div_euclid(4 * BLOCK));
                let block = if along_x { (along, across) } else { (across, along) };
                // A board is at most three cells long.
                if s >= s1 || s + len <= s0 || !shown(cx, block, cell, 3) {
                    continue;
                }
                let u = seeded(seed, k, c.saturating_mul(2).saturating_add(j as i64 + 1));
                let (a0, a1, c0, c1) = (s * step + gap / 2, (s + len) * step - gap / 2, k * board + gap / 2, (k + 1) * board - gap / 2);
                let ring = if along_x { stone(a0, c0, a1, c1, 0) } else { stone(c0, a0, c1, a1, 0) };
                let tint = match (u >> 8) % 5 {
                    0 => 1,
                    1 => 2,
                    _ => 0,
                };
                if let Some(list) = blocks.entry(block).or_default().get_mut(tint) {
                    list.push(ring);
                }
            }
            c += 1;
        }
    }
    Ok(blocks)
}

/// A small mark strewn over ground.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Mark {
    Tuft,
    Pebble,
    Ripple,
}

impl Mark {
    /// How many places a cell has for one, each way.
    fn places(self) -> i64 {
        if self == Mark::Ripple { 1 } else { 2 }
    }

    /// The share of places that hold one, in hundredths.
    fn share(self) -> u64 {
        match self {
            Mark::Tuft => 46,
            Mark::Pebble => 34,
            Mark::Ripple => 60,
        }
    }

    /// Its outline about its middle, in 64ths of a cell, all within a place.
    pub(super) fn outline(self) -> &'static [(i64, i64)] {
        match self {
            Mark::Tuft => &[(-5, 4), (-6, -2), (-3, 1), (-1, -6), (1, 1), (5, -3), (4, 4)],
            Mark::Pebble => &[(-3, 1), (-2, -2), (1, -3), (3, -1), (2, 2), (-1, 3)],
            Mark::Ripple => &[(-12, 1), (-7, -1), (0, -2), (7, -1), (12, 1), (6, 1), (0, 0), (-6, 1)],
        }
    }
}

/// The marks strewn over `floor`: at most one in each place of each cell, within it, so no two touch.
pub(super) fn marks(cx: &Cx<'_, '_>, work: &mut Work<'_>, floor: &Floor<'_>, mark: Mark) -> Result<Blocks, DeriveError> {
    let mut blocks = Blocks::new();
    let (seed, cell) = (mix(floor.seed ^ 0x6d61_726b), floor.cell);
    let Some((x0, x1, y0, y1)) = spans(floor.region, cell) else { return Ok(blocks) };
    let n = mark.places();
    let place = cell / n;
    let within = floor.whole.then(|| Within::new(work, floor.region, place, grown(cx.region, BLOCK * cell))).transpose()?;
    for by in y0.div_euclid(BLOCK)..=(y1 - 1).div_euclid(BLOCK) {
        for bx in x0.div_euclid(BLOCK)..=(x1 - 1).div_euclid(BLOCK) {
            if !shown(cx, (bx, by), cell, 0) {
                continue;
            }
            work.spend(steps(usize::try_from(BLOCK * BLOCK * n * n * 4).unwrap_or(usize::MAX)))?;
            let lists = blocks.entry((bx, by)).or_default();
            for (px, py) in (by * BLOCK * n..(by + 1) * BLOCK * n).flat_map(|py| (bx * BLOCK * n..(bx + 1) * BLOCK * n).map(move |px| (px, py))) {
                let u = seeded(seed, px, py);
                if u % 100 >= mark.share() || within.as_ref().is_some_and(|w| !w.holds(px, py)) {
                    continue;
                }
                // Anywhere it stays inside its place; its size from three quarters up to whole.
                let size = 48 + i64::try_from((u >> 8) % 17).unwrap_or(0);
                let at = |q: i64, v: u64| q * place + place / 4 + i64::try_from(v % 64).unwrap_or(0) * (place / 2) / 64;
                let (mx, my) = (at(px, u >> 16), at(py, u >> 24));
                let flip = if (u >> 32) & 1 == 0 { 1 } else { -1 };
                let ring = mark.outline().iter().map(|&(x, y)| GridPoint::new(mx + flip * x * size * cell / 4096, my + y * size * cell / 4096)).collect();
                let tint = match (u >> 40) % 7 {
                    0..4 => 0,
                    4..6 => 1,
                    _ => 2,
                };
                if let Some(list) = lists.get_mut(tint) {
                    list.push(ring);
                }
            }
        }
    }
    Ok(blocks)
}

/// How thick a cave's face of rock is drawn: as a wall ([`fantasymapcraft_battle::stored::WALL_SUBS`]).
fn rock_width(cell: i64) -> i64 {
    cell * fantasymapcraft_battle::stored::WALL_SUBS / 16
}

/// The outline of `area`, `width` quanta wide.
fn outlined(area: &Arc<MultiPolygon>, width: i64, colour: Colour) -> Item {
    Item::Path { geom: Arc::clone(area), style: PathStyle::Stroke { width: Quanta(width.max(1)) }, paint: Paint::Solid(colour) }
}

/// Draws one area of ground of a Battle map, in its Ground or Floors layer `lay` (see the [module](self) docs).
pub(super) fn draw(cx: &Cx<'_, '_>, notes: &mut Notes<'_>, lay: &mut Layer, work: &mut Work<'_>, id: ObjectId, surface: &Surface) -> Result<(), DeriveError> {
    let cell = cx.map.cell_side();
    let edge = (cell / 16).max(1);
    // A part draws this far from itself at most, into another part of the area too: a pit's paler floor moves 7/16 of a
    // cell, water's bank darkens 3/8 of one, a rock's shadow falls 1/4 past its face. A soft edge fades as far as it is wide.
    let reach = (cell / 2).max(i64::from(surface.softness));
    let mut parts: Vec<Polygon> = Vec::new();
    for part in surface.area.polygons() {
        work.spend(steps(part.outer().points().len()).saturating_add(1))?;
        if grown(part.outer().bounds(), reach).intersects(&cx.region) {
            work.spend(part.rings().map(|r| steps(r.points().len())).sum())?;
            parts.push(part.clone());
        }
    }
    // Rock, what is an outcrop of it and what a mass, each less the water that runs through it.
    let (mut low, mut high) = (Vec::new(), Vec::new());
    // Those of the outcrops that are large enough to rise, whole, water or not; none on a map made before they did (D347).
    let mut rising = Vec::new();
    if surface.kind == SurfaceKind::Rock {
        for part in std::mem::take(&mut parts) {
            let is_low = battle_outdoors::outcrop(cx, notes, work, id, &part)?;
            if is_low && cx.map.settings().raised_rocks && outcrop_tops::rises(&part, cell) {
                rising.push(part.clone());
            }
            let to = if is_low { &mut low } else { &mut high };
            // What an older map has in Ground lies under the water as it is, and rock without the mark covers it.
            if surface.water_through && lay.kind == CoreKind::BattleTerrain {
                to.extend(battle_outdoors::dry(cx, notes, work, &part)?.polygons().iter().cloned());
            } else {
                to.push(part);
            }
        }
        parts = low.iter().chain(&high).cloned().collect();
    }
    if parts.is_empty() {
        return Ok(());
    }
    let area = Arc::new(MultiPolygon::new(parts));
    work.spend(vertices(&area).saturating_mul(4))?;
    let stroke = |width: i64, colour: Colour| outlined(&area, width, colour);
    // The pattern over the whole area, whose cells say where a stone or a board starts, shown in the parts near.
    let floor = |kind| Floor { kind, region: &surface.area, seed: id.raw(), cell, whole: surface.softness > 0 };
    let mut items = Vec::new();
    let rim = match surface.kind.floor() {
        Some(kind) => {
            let base = ground_colour(cx, notes, kind);
            let blocks = pattern(cx, notes, work, lay.kind, &floor(kind))?;
            let joint = joint_of(cx, kind, base);
            laid(notes, work, &mut items, lay.kind, &area, (kind, base, joint), blocks)?;
            Some(match kind {
                FloorKind::Flagstone | FloorKind::Planks => shade(joint, 0.7),
                FloorKind::Dirt | FloorKind::Grass => shade(base, 0.72),
            })
        }
        None if surface.kind == SurfaceKind::Cave => {
            let base = ground_colour(cx, notes, FloorKind::Dirt);
            let blocks = pattern(cx, notes, work, lay.kind, &floor(FloorKind::Dirt))?;
            laid(notes, work, &mut items, lay.kind, &area, (FloorKind::Dirt, base, joint_of(cx, FloorKind::Dirt, base)), blocks)?;
            let rock = painted(cx, notes, PaintRole::Wall);
            // The floor darkens to the rock, thinning out to nothing: band on band, so no step shows.
            let dark = palette(cx, PaintRole::Shadow).unwrap_or(Colour([0, 0, 0, 96]));
            let Colour([r, g, b, a]) = dark;
            let faint = Colour([r, g, b, (f64::from(a) / 5.0).round() as u8]);
            let reach = cell * 5 / 16;
            let over = (1..=BANDS).map(|k| stroke(rock_width(cell) + 2 * reach * k / BANDS, faint)).collect();
            clipped(notes, work, &mut items, lay.kind, &area, over)?;
            // The rock's face, as thick as a wall and centred on the edge as one is, in a dark line.
            items.push(stroke(rock_width(cell) + 2 * edge, shade(rock, 0.45)));
            items.push(stroke(rock_width(cell), rock));
            notes.count_items(steps(items.len()).saturating_add(1), work)?;
            lay.items.push(Item::Group { layer: lay.kind, object: Some(id), consequence: false, opacity: Opacity::OPAQUE, clip: None, items });
            return Ok(());
        }
        None if surface.kind == SurfaceKind::Pit => {
            let stone = painted(cx, notes, PaintRole::Surround);
            let (deep, pale) = (shade(stone, 0.16), shade(stone, 0.62));
            items.push(flat(&area, deep));
            // The floor of the pit, moved away from the light a little farther at each step, paler at each.
            let reach = cell * 7 / 16;
            let mut over = Vec::new();
            for k in 1..=BANDS {
                work.spend(vertices(&area))?;
                let by = reach * k / BANDS;
                over.push(flat(&Arc::new(moved(&area, by, by)), between(deep, pale, k as f64 / BANDS as f64)));
            }
            clipped(notes, work, &mut items, lay.kind, &area, over)?;
            Some(shade(stone, 0.4))
        }
        None if let Some(base) = battle_outdoors::colour(cx, notes, surface.kind) => {
            let over = battle_outdoors::strewn(cx, notes, work, lay, (surface.kind, base), &surface.area, (id.raw(), cell))?;
            let is_rock = surface.kind == SurfaceKind::Rock;
            let (low, high) = (Arc::new(MultiPolygon::new(low)), Arc::new(MultiPolygon::new(high)));
            if is_rock && !cx.leave.fades {
                // It rises, so it throws a shadow. Within a clip of its own, for the rock itself is what is picked and marked.
                let dark = palette(cx, PaintRole::Shadow).unwrap_or(Colour([0, 0, 0, 96]));
                for (part, by) in [(&high, rock_width(cell) / 2 + cell / 5), (&low, cell / 4)] {
                    if !part.is_empty() {
                        let cast = Arc::new(moved(part, by, by));
                        work.spend(vertices(&cast))?;
                        clipped(notes, work, &mut items, lay.kind, &cast, vec![flat(&cast, dark)])?;
                    }
                }
            }
            items.push(flat(&area, base));
            let mut over = over;
            if !high.is_empty() {
                // The face: as thick as a cave's, in a dark line outside, where it falls; within, the top darkens to it, so it reads as
                // one mass and not as a wall round a yard.
                let rock = painted(cx, notes, PaintRole::Wall);
                let stroke = |width: i64, colour: Colour| outlined(&high, width, colour);
                items.push(stroke(rock_width(cell) + 2 * edge, shade(rock, 0.45)));
                items.push(stroke(rock_width(cell), rock));
                let reach = cell * 5 / 8;
                over.extend((1..=BANDS).map(|k| stroke(rock_width(cell) + 2 * reach * k / BANDS, toned(rock, 0.2))));
                over.push(stroke(rock_width(cell), rock));
            }
            clipped(notes, work, &mut items, lay.kind, &area, over)?;
            if !low.is_empty() {
                let [top, lit] = battle_outdoors::outcrop_colours(cx, notes, base);
                items.push(outlined(&low, 2 * edge, shade(base, 0.45)));
                // Its side away from the light, and off that its top with a rim in the light.
                work.spend(vertices(&low).saturating_mul(4))?;
                let by = |by: i64| Arc::new(moved(&low, by, by));
                let mut above = vec![flat(&low, lit), flat(&by(cell / 12), top)];
                above.extend(battle_outdoors::strewn(cx, notes, work, lay, (surface.kind, top), &surface.area, (id.raw(), cell))?);
                for part in &rising {
                    let risen = outcrop_tops::risen(work, part, (id.raw(), cell), top, shade(top, 0.45))?;
                    let by = Arc::new(moved(&MultiPolygon::new([part.clone()]), cell / 12, cell / 12));
                    clipped(notes, work, &mut above, lay.kind, &by, risen)?;
                }
                let mut over = vec![flat(&low, shade(base, 0.7))];
                clipped(notes, work, &mut over, lay.kind, &by(-cell / 6), above)?;
                clipped(notes, work, &mut items, lay.kind, &low, over)?;
            }
            match surface.kind {
                SurfaceKind::Rock => None,
                SurfaceKind::DeepWater => None,
                _ => Some(shade(base, 0.72)),
            }
        }
        // Water: a Battle map has no other kind (`SurfaceKind::is_of`).
        None => {
            let water = painted(cx, notes, PaintRole::Water);
            let bank = battle_outdoors::bank(cx, water);
            items.push(flat(&area, water));
            let mut over = Vec::new();
            let (cells, open) = (spans(&surface.area, cell), shade(water, 1.2));
            if cells.is_some_and(|(x0, x1, y0, y1)| (x1 - x0).saturating_mul(y1 - y0) <= PATTERN_CELLS) {
                for loops in marks(cx, work, &floor(FloorKind::Dirt), Mark::Ripple)?.into_values().flatten() {
                    let shapes = MultiPolygon::new(loops.into_iter().filter_map(|l| Ring::new(l, &Limits::default()).ok()).map(|r| Polygon::new(r, [])));
                    if !shapes.is_empty() {
                        work.spend(vertices(&shapes))?;
                        over.push(flat(&Arc::new(shapes), open));
                    }
                }
            }
            // The widest band first, the next over it darker; each is twice as wide as it shows, its outer half clipped.
            let reach = cell * 3 / 8;
            for k in (1..=BANDS).rev() {
                let dark = 1.0 - (k as f64 - 0.5) / BANDS as f64;
                over.push(stroke(2 * reach * k / BANDS, between(water, bank, 0.15 + 0.6 * dark)));
            }
            clipped(notes, work, &mut items, lay.kind, &area, over)?;
            Some(bank)
        }
    };
    if surface.softness > 0 {
        // Over the area in the area's own colour, and under what is strewn on it: the area stays the first of its fills.
        let base = match surface.kind.floor() {
            Some(kind) => Some(ground_colour(cx, notes, kind)),
            None => battle_outdoors::colour(cx, notes, surface.kind),
        };
        if let Some(base) = base {
            let bands = battle_outdoors::fade(cx, work, &area, surface.softness, cell, base)?;
            items.splice(1..1, bands);
        }
    } else if let Some(rim) = rim {
        items.push(stroke(edge, rim));
    }
    notes.count_items(steps(items.len()).saturating_add(1), work)?;
    lay.items.push(Item::Group { layer: lay.kind, object: Some(id), consequence: false, opacity: Opacity::OPAQUE, clip: None, items });
    Ok(())
}

/// `m` moved by `(dx, dy)` quanta.
pub(super) fn moved(m: &MultiPolygon, dx: i64, dy: i64) -> MultiPolygon {
    let shift = |r: &Ring| Ring::new(r.points().iter().map(|p| GridPoint::new(p.x.saturating_add(dx), p.y.saturating_add(dy))), &Limits::default());
    let polygons: Vec<Polygon> = m
        .polygons()
        .iter()
        .filter_map(|p| {
            let holes: Result<Vec<Ring>, _> = p.holes().iter().map(shift).collect();
            Some(Polygon::new(shift(p.outer()).ok()?, holes.ok()?))
        })
        .collect();
    MultiPolygon::new(polygons)
}
