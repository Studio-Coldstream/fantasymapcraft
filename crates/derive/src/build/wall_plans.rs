//! A Battle map's wall plan (R7 §3, B0), drawn in three layers: each room's ground in the Floors layer, the walls in
//! the Walls layer (where the plan's object lies) with their shadows, and each opening's drawing in the Openings
//! layer. Hiding a core layer hides its part; the user layer the plan's object is in, and the groups it is in, govern
//! all three: hidden or at 0 %, nothing of the plan is drawn, and the floors and openings are faded at its opacity as
//! the walls are.
//!
//! **Walls** are one band [`WALL_SUBS`] sub-cells thick (about a third of a cell), centred on their lines (D-t) and
//! mitred where they meet ([`fantasymapcraft_battle::mitre`]). Each opening's gap is drawn over its wall in the
//! Openings layer (a threshold in `stone`, or the floor beside it), so hiding Openings shows the walls whole.
//!
//! **In a look with a palette that has the roles** (Stone and Timber, 05-themes §4.3), everything is drawn by code from
//! the palette, seeded per room, so a room looks the same in every tile and every export:
//! - floors by kind, each with its pattern ([`super::battle_floors`], which a drawn area of ground shares);
//! - a soft shadow inside each room along its walls, [`SHADOW_BANDS`] rings of the translucent `shadow`, each lighter
//!   than the one inside it, so it fades without a step; longer to the lower right (the light is from the upper left), and
//!   none across a gap one can see through (an open door, an arch, a portcullis);
//! - stone walls in `wall` with a light `wall_cap` top towards the light, so their lower right side shows darker;
//!   timber walls `wall`-edged beams in `wood`, lit along the side towards the light, with grain along them, a pegged
//!   butt joint every few cells and a square post at each corner; a stone wall runs whole through a corner it shares with
//!   timber, which ends against it;
//! - openings: doors, double doors and secret doors by code, in their stored state (Q4; shut unless stored open):
//!   jambs in `door`, a leaf in `wood` edged in `ink` across the gap, or swung a quarter turn into the room it
//!   faces when open (a double door's two, one from each jamb), over its own shadow, a `metal` plate when locked; a secret door's leaf is in `wall`, so it reads as its wall, with
//!   an S in `accent` on its room's side. Windows, arches and a shut portcullis are the pack's drawings (whose state
//!   does not change them); an open portcullis is its jambs with the raised bars faint between them. Each is sized to its opening, turned along the wall,
//!   and faces (swings, shows its mark) into the room on its wall's left, else its right.
//!
//! **Otherwise plainly:** floors in the Floors layer's fill, walls in the Walls layer's ink, no shadows, openings as
//! gaps in the floor's colour with the pack's drawings where it has them (doors are drawn by code only from a palette
//! with `door`, `wood` and `wall`), said ([`super::Notice::PlainPlan`]). In any look an opening whose state its drawing
//! does not show is said ([`super::Notice::OpeningStateNotShown`]).
//!
//! A plan whose faces cannot be walked is not drawn, said.

use std::sync::Arc;

use fantasymapcraft_base::canon::canon_sin_cos;
use fantasymapcraft_base::{Limits, ObjectId};
use fantasymapcraft_battle::mitre::joined;
use fantasymapcraft_battle::stored::{Drawn, Gap, WALL_SUBS};
use fantasymapcraft_doc::object::ROTATION_STEPS;
use fantasymapcraft_doc::{CoreKind, NodeKind, OpeningKind, OpeningState, Payload, PayloadKind, WallMaterial, WallPlan, WallSide};
use fantasymapcraft_geom::{BoolOp, BooleanBudget, GridPoint, MultiPolygon, Polygon, Ring};
use fantasymapcraft_pack::{Colour, Role as PaintRole};

use super::Role;
use super::battle_floors::{self, Floor, floor_colour, mix, moved, palette, seeded, shade};
use super::instances::OpeningAt;
use super::plumbing::{Cx, Layer, Notes, ask_room, steps, vertices};
use crate::list::{Item, Opacity, Paint, PathStyle};
use crate::{DeriveError, Work};

/// Sub-cells a cell.
const SUBS: i64 = 16;
/// The rings a room's shadow is drawn in: enough that no step between two shows. Rings side by side, not bands one over
/// the other: many faint layers each rounded to a whole colour would tint the floor (as paper's did, D247).
const SHADOW_BANDS: i64 = 12;

/// The plans the map holds in its Walls layer that this build draws, with their objects' ids and the opacity of the
/// user layer each is in (its groups' multiplied in); none in a user layer or group that is hidden or at 0 %.
fn plans<'m>(cx: &Cx<'m, '_>) -> Vec<(ObjectId, &'m WallPlan, Opacity)> {
    let mut out = Vec::new();
    for core in cx.map.layers().iter().filter(|c| c.kind == CoreKind::BattleWalls) {
        for node in &core.nodes {
            let NodeKind::Layer { objects } = &node.kind else { continue };
            // The node and the groups it is in: shown, and their opacities multiplied. Parents come before their
            // children and nest a bounded depth.
            let (mut shown, mut opacity, mut at) = (true, 1.0, Some(node));
            for _ in 0..=fantasymapcraft_doc::layer::MAX_GROUP_DEPTH {
                let Some(n) = at else { break };
                shown &= n.visible && n.opacity > 0;
                opacity *= f64::from(n.opacity) / f64::from(fantasymapcraft_doc::layer::FULL_OPACITY);
                at = n.parent.and_then(|p| core.node(p));
            }
            let Ok(opacity) = Opacity::new(opacity.clamp(0.0, 1.0)) else { continue };
            if !shown {
                continue;
            }
            for &id in objects.iter().filter(|&&id| !cx.leaves_out(id)) {
                if let Some(Payload::WallPlan(plan)) = cx.map.object(id).map(|o| o.payload()) {
                    out.push((id, plan, opacity));
                }
            }
        }
    }
    out
}

/// `plan` as it is drawn, or `None` when its faces cannot be walked, said in the layer `layer`.
fn drawn_or_said(notes: &mut Notes<'_>, layer: CoreKind, work: &mut Work<'_>, plan: &WallPlan) -> Result<Option<Drawn>, DeriveError> {
    work.spend(steps(plan.walls.len().saturating_mul(8).saturating_add(plan.openings.len())))?;
    ask_room(work, || 8192.0 * plan.walls.len().saturating_add(plan.openings.len()) as f64)?;
    match fantasymapcraft_battle::stored::drawn(plan) {
        Ok(d) => Ok(Some(d)),
        Err(e) => {
            notes.lines.undrawable(layer, PayloadKind::WallPlan, || fantasymapcraft_base::Explain::message(&e).english());
            Ok(None)
        }
    }
}

/// `c` at `f` of its opacity.
fn faded(c: Colour, f: f64) -> Colour {
    let [r, g, b, a] = c.0;
    Colour([r, g, b, (f64::from(a) * f).round().clamp(0.0, 255.0) as u8])
}

/// One group of `items` for the plan's object in the layer `lay`, counted; nothing when there are none.
fn push(notes: &mut Notes<'_>, lay: &mut Layer, work: &mut Work<'_>, id: ObjectId, items: Vec<Item>) -> Result<(), DeriveError> {
    push_at(notes, lay, work, (id, Opacity::OPAQUE), items)
}

/// [`push`], the group at `opacity` (the plan's user layer's, for a part drawn outside it).
fn push_at(notes: &mut Notes<'_>, lay: &mut Layer, work: &mut Work<'_>, (id, opacity): (ObjectId, Opacity), items: Vec<Item>) -> Result<(), DeriveError> {
    if items.is_empty() {
        return Ok(());
    }
    notes.count_items(u64::try_from(items.len()).unwrap_or(u64::MAX).saturating_add(1), work)?;
    lay.items.push(Item::Group { layer: lay.kind, object: Some(id), consequence: false, opacity, clip: None, items });
    Ok(())
}

fn near(cx: &Cx<'_, '_>, g: &MultiPolygon) -> bool {
    g.polygons().iter().any(|p| p.outer().bounds().intersects(&cx.region))
}

/// A filled path of `geom`, its vertices charged; none when it is empty.
fn fill(work: &mut Work<'_>, items: &mut Vec<Item>, geom: MultiPolygon, colour: Colour) -> Result<(), DeriveError> {
    if geom.is_empty() {
        return Ok(());
    }
    work.spend(vertices(&geom))?;
    items.push(Item::Path { geom: Arc::new(geom), style: PathStyle::Fill, paint: Paint::Solid(colour) });
    Ok(())
}

/// The union of `loops` (rings as lists of points), its points and the pairs of edges it compares charged before it
/// runs; `None` when it is past the boolean budget or cannot be worked out (review of #887: the caller draws a plain
/// fallback and says so, [`super::Notice::PlanSimplified`]).
fn union(work: &mut Work<'_>, loops: &[Vec<GridPoint>]) -> Result<Option<MultiPolygon>, DeriveError> {
    let loops: Vec<&Vec<GridPoint>> = loops.iter().filter(|l| l.len() >= 3).collect();
    work.spend(steps(loops.iter().map(|l| l.len()).sum::<usize>().saturating_mul(4)))?;
    let budget = BooleanBudget::default();
    let Ok(bound) = fantasymapcraft_geom::loops_bound(&loops, &budget) else { return Ok(None) };
    work.spend(steps(usize::try_from(bound.pairs).unwrap_or(usize::MAX)))?;
    Ok(MultiPolygon::from_loops(&loops, &Limits::default(), &budget).ok())
}

/// `loops` filled in `colour` as one shape, or, past the budget, each on its own (a door's few small parts: never
/// left out).
fn fill_loops(work: &mut Work<'_>, items: &mut Vec<Item>, loops: &[Vec<GridPoint>], colour: Colour) -> Result<(), DeriveError> {
    if let Some(all) = union(work, loops)? {
        return fill(work, items, all, colour);
    }
    for l in loops {
        if let Some(one) = union(work, std::slice::from_ref(l))? {
            fill(work, items, one, colour)?;
        }
    }
    Ok(())
}

/// `a op b`, charged by their points and the pairs of edges it compares before it runs; `None` when it is past the
/// boolean budget or cannot be worked out (as [`union`]).
fn boolean(work: &mut Work<'_>, a: &MultiPolygon, b: &MultiPolygon, op: BoolOp) -> Result<Option<MultiPolygon>, DeriveError> {
    work.spend(vertices(a).saturating_add(vertices(b)).saturating_mul(4))?;
    if a.is_empty() || b.is_empty() {
        return Ok(Some(match op {
            BoolOp::Intersection => MultiPolygon::empty(),
            BoolOp::Difference => a.clone(),
            _ => {
                if a.is_empty() {
                    b.clone()
                } else {
                    a.clone()
                }
            }
        }));
    }
    let budget = BooleanBudget::default();
    let Ok(bound) = fantasymapcraft_geom::boolean_bound(a, b, &budget) else { return Ok(None) };
    work.spend(steps(usize::try_from(bound.pairs).unwrap_or(usize::MAX)))?;
    Ok(fantasymapcraft_geom::boolean(a, b, op, &Limits::default(), &budget).ok())
}

/// The rings of `m`, each as its points.
fn loops_of(m: &MultiPolygon) -> Vec<Vec<GridPoint>> {
    m.rings().map(|r| r.points().to_vec()).collect()
}

/// The floors of every plan the map holds, into the Floors layer `lay` (see the [module](self) docs).
pub(super) fn floors(cx: &Cx<'_, '_>, notes: &mut Notes<'_>, lay: &mut Layer, work: &mut Work<'_>) -> Result<(), DeriveError> {
    for (id, plan, opacity) in plans(cx) {
        let Some(drawn) = drawn_or_said(notes, lay.kind, work, plan)? else { continue };
        let cell = plan.sub_quanta().saturating_mul(SUBS);
        let mut items = Vec::new();
        for (room, kind, geom) in drawn.floors.iter().filter(|(_, _, g)| near(cx, g)) {
            battle_floors::lay(cx, notes, work, &mut items, lay.kind, &Floor { kind: *kind, region: geom, seed: *room, cell, whole: false })?;
        }
        push_at(notes, lay, work, (id, opacity), items)?;
    }
    Ok(())
}

/// A stretch of a wall that casts a shadow: its ends, and whether each is a jamb its shadow stops at.
#[derive(Clone, Copy, Debug)]
struct Casts {
    ends: (GridPoint, GridPoint),
    jambs: (bool, bool),
}

/// The stretches of each wall's line in `drawn` that cast a shadow: the line less the gaps one can see through.
fn shading(work: &mut Work<'_>, drawn: &Drawn) -> Result<Vec<Casts>, DeriveError> {
    let open = |g: &&Gap| match g.kind {
        OpeningKind::Arch | OpeningKind::Portcullis => true,
        OpeningKind::Door | OpeningKind::DoubleDoor | OpeningKind::SecretDoor => g.state == OpeningState::Open,
        OpeningKind::Window => false,
    };
    // By the wall they are in, along it: each gap's ends, from its wall's start on.
    let mut gaps: std::collections::BTreeMap<u64, Vec<(GridPoint, GridPoint)>> = std::collections::BTreeMap::new();
    work.spend(steps(drawn.gaps.len().saturating_add(drawn.lines.len()).saturating_mul(4)))?;
    for g in drawn.gaps.iter().filter(open) {
        gaps.entry(g.wall).or_default().push(g.ends);
    }
    let mut out = Vec::with_capacity(drawn.lines.len());
    for ((id, _, _), &(a, b)) in drawn.walls.iter().zip(&drawn.lines) {
        let (mut from, mut jamb) = (a, false);
        if let Some(list) = gaps.get_mut(id) {
            // How far along the wall, from its start: the points all lie on its line.
            let far = |p: GridPoint| p.x.abs_diff(a.x).saturating_add(p.y.abs_diff(a.y));
            list.sort_by_key(|(start, _)| far(*start));
            for &(start, end) in list.iter() {
                if far(start) > far(from) {
                    out.push(Casts { ends: (from, start), jambs: (jamb, true) });
                }
                // Two openings may overlap: the light comes through to the farther end (review of #900).
                if far(end) > far(from) {
                    from = end;
                }
                jamb = true;
            }
        }
        if from != b {
            out.push(Casts { ends: (from, b), jambs: (jamb, false) });
        }
    }
    Ok(out)
}

/// The part of the ring `points` on the side of the line through `at`, square to `towards`, that `towards` points to.
fn past(points: &[GridPoint], at: GridPoint, towards: (i64, i64)) -> Vec<GridPoint> {
    let side = |p: GridPoint| (p.x - at.x) as f64 * towards.0 as f64 + (p.y - at.y) as f64 * towards.1 as f64;
    let mut out = Vec::with_capacity(points.len() + 2);
    for (i, &p) in points.iter().enumerate() {
        let Some(&q) = points.get((i + 1) % points.len()) else { continue };
        let (sp, sq) = (side(p), side(q));
        if sp >= 0.0 {
            out.push(p);
        }
        if (sp >= 0.0) != (sq >= 0.0) {
            let t = sp / (sp - sq);
            let on = |a: i64, b: i64| a + ((b - a) as f64 * t).round() as i64;
            out.push(GridPoint::new(on(p.x, q.x), on(p.y, q.y)));
        }
    }
    out
}

/// The shadow inside each room near the list's area, along the walls beside it (see the [module](self) docs). A room's
/// is worked out from the room and the walls about it alone, so it is the same in every tile. `false` when one was
/// past the boolean budget and left out.
fn shadows(cx: &Cx<'_, '_>, work: &mut Work<'_>, items: &mut Vec<Item>, drawn: &Drawn, (cell, half): (i64, i64), shadow: Colour) -> Result<bool, DeriveError> {
    let reach = cell * 5 / 16;
    let casts = shading(work, drawn)?;
    let mut whole = true;
    for (_, _, room) in drawn.floors.iter().filter(|(_, _, g)| near(cx, g)) {
        let Some(b) = room.bounds() else { continue };
        let far = half.saturating_add(reach.saturating_mul(2));
        let about = fantasymapcraft_geom::GridRect::new(
            GridPoint::new(b.min().x.saturating_sub(far), b.min().y.saturating_sub(far)),
            GridPoint::new(b.max().x.saturating_add(far), b.max().y.saturating_add(far)),
        );
        work.spend(steps(casts.len()))?;
        let beside: Vec<Casts> =
            casts.iter().copied().filter(|c| fantasymapcraft_geom::GridRect::bounding([c.ends.0, c.ends.1]).is_some_and(|r| r.intersects(&about))).collect();
        let lines: Vec<(GridPoint, GridPoint)> = beside.iter().map(|c| c.ends).collect();
        work.spend(steps(beside.len().saturating_mul(16)))?;
        let mut within = MultiPolygon::empty();
        for k in 1..=SHADOW_BANDS {
            let out = reach * k / SHADOW_BANDS;
            // Each wall's band moved away from the light, and cut square at the jambs of what one can see through.
            let pieces: Vec<Vec<GridPoint>> = joined(&lines, half + out)
                .into_iter()
                .zip(&beside)
                .map(|(piece, cast)| {
                    let (a, b) = cast.ends;
                    let mut piece: Vec<GridPoint> = piece.iter().map(|p| GridPoint::new(p.x + out / 2, p.y + out / 2)).collect();
                    if cast.jambs.0 {
                        piece = past(&piece, a, (b.x - a.x, b.y - a.y));
                    }
                    if cast.jambs.1 {
                        piece = past(&piece, b, (a.x - b.x, a.y - b.y));
                    }
                    piece
                })
                .collect();
            let band = match union(work, &pieces)? {
                Some(band) => boolean(work, &band, room, BoolOp::Intersection)?,
                None => None,
            };
            let ring = match &band {
                Some(band) => boolean(work, band, &within, BoolOp::Difference)?,
                None => None,
            };
            let (Some(band), Some(ring)) = (band, ring) else {
                whole = false;
                break;
            };
            // Deepest at the wall, thinning out to nothing.
            let left = 1.0 - (k as f64 - 0.5) / SHADOW_BANDS as f64;
            fill(work, items, ring, faded(shadow, 1.2 * left * left))?;
            within = band;
        }
    }
    Ok(whole)
}

/// The walls of `plan`, the object `id` of the Walls layer `lay`, with their shadows (see the [module](self) docs).
pub(super) fn draw(cx: &Cx<'_, '_>, notes: &mut Notes<'_>, lay: &mut Layer, work: &mut Work<'_>, id: ObjectId, plan: &WallPlan) -> Result<(), DeriveError> {
    let Some(drawn) = drawn_or_said(notes, lay.kind, work, plan)? else { return Ok(()) };
    let ink = notes.colours.role(lay.kind, Role::Ink);
    let q = plan.sub_quanta();
    let (cell, half) = (q.saturating_mul(SUBS), WALL_SUBS * q / 2);
    work.spend(steps(drawn.lines.len().saturating_mul(16)))?;
    let (mut items, mut refused) = (Vec::new(), false);
    // Whether a colour the walls are drawn in is not the look's.
    let mut plain = false;
    // The shadow first, under the walls. Past the boolean budget there is none, said.
    match palette(cx, PaintRole::Shadow) {
        Some(shadow) => refused = !shadows(cx, work, &mut items, &drawn, (cell, half), shadow)?,
        None => plain = true,
    }
    let wall = palette(cx, PaintRole::Wall);
    // Timber first, then stone over it: where they meet, the stone wall runs whole through the corner.
    for material in [WallMaterial::Timber, WallMaterial::Stone] {
        let lines: Vec<(u64, (GridPoint, GridPoint))> =
            drawn.walls.iter().zip(&drawn.lines).filter(|((_, m, _), _)| *m == material).map(|((id, _, _), l)| (*id, *l)).collect();
        if lines.is_empty() {
            continue;
        }
        // Each wall's share of the band the walls make together, and a stone one also joined to the other stone walls
        // alone, so it runs whole; its share fills the corner where timber meets it at a slant (review of #900).
        let mut pieces: Vec<Vec<GridPoint>> = drawn.walls.iter().filter(|(_, m, _)| *m == material).flat_map(|(_, _, g)| loops_of(g)).collect();
        if let (WallMaterial::Stone, Some(_)) = (material, wall) {
            // As polygons, whose outlines all run the same way round as the shares': where two overlap they add up.
            let whole = joined(&lines.iter().map(|(_, l)| *l).collect::<Vec<_>>(), half);
            let whole = whole.into_iter().filter_map(|l| Ring::new(l, &Limits::default()).ok()).map(|r| Polygon::new(r, []));
            pieces.extend(whole.map(|p| p.outer().points().to_vec()));
        }
        // Past the boolean budget (a corner where very many walls meet), each piece is filled on its own: the walls are
        // all there, plain, said (review of #887).
        let Some(body) = union(work, &pieces)? else {
            refused = true;
            for (_, _, g) in drawn.walls.iter().filter(|(_, m, _)| *m == material) {
                fill(work, &mut items, g.clone(), wall.unwrap_or(ink))?;
            }
            continue;
        };
        fill(work, &mut items, body.clone(), wall.unwrap_or(ink))?;
        match (material, wall) {
            (WallMaterial::Stone, Some(_)) => {
                let Some(light) = palette(cx, PaintRole::WallCap) else {
                    plain = true;
                    continue;
                };
                // The top, moved towards the light: the lower right side shows darker.
                let top = match union(work, &joined(&lines.iter().map(|(_, l)| *l).collect::<Vec<_>>(), half / 4))? {
                    Some(top) => boolean(work, &moved(&top, -half / 3, -half / 3), &body, BoolOp::Intersection)?,
                    None => None,
                };
                match top {
                    Some(top) => fill(work, &mut items, top, light)?,
                    None => refused = true,
                }
            }
            (WallMaterial::Timber, Some(edge)) => {
                let Some(wood) = palette(cx, PaintRole::Wood) else {
                    plain = true;
                    continue;
                };
                refused |= !timber(work, &mut items, &drawn, &lines, &body, (cell, half), (wood, edge))?;
            }
            (_, None) => plain = true,
        }
    }
    if refused {
        notes.colours.notices.insert(super::Notice::PlanSimplified);
    }
    let items: Vec<Item> = items.into_iter().filter(|i| !matches!(i, Item::Path { geom, .. } if !near(cx, geom))).collect();
    if plain && !items.is_empty() {
        notes.colours.notices.insert(super::Notice::PlainPlan);
    }
    push(notes, lay, work, id, items)
}

/// The tops of the timber walls `lines` (their ids and lines), whose bodies are `body`: beams in `wood` edged by it, lit
/// along the side towards the light, their grain, joints and posts (see the [module](self) docs). `false` when a part was
/// past the boolean budget and left out.
fn timber(
    work: &mut Work<'_>,
    items: &mut Vec<Item>,
    drawn: &Drawn,
    lines: &[(u64, (GridPoint, GridPoint))],
    body: &MultiPolygon,
    (cell, half): (i64, i64),
    (wood, edge): (Colour, Colour),
) -> Result<bool, DeriveError> {
    let h = half as f64;
    // The whole plan's bands, so a beam ends against a stone wall as its body does; each material's own taken.
    let band = |width: i64| -> Vec<Vec<GridPoint>> {
        drawn.walls.iter().zip(joined(&drawn.lines, width)).filter(|((_, m, _), _)| *m == WallMaterial::Timber).map(|(_, l)| l).collect()
    };
    work.spend(steps(drawn.lines.len().saturating_mul(32)))?;
    let Some(top) = union(work, &band(half * 3 / 4))? else { return Ok(false) };
    let Some(top) = boolean(work, &top, body, BoolOp::Intersection)? else { return Ok(false) };
    fill(work, items, top.clone(), wood)?;
    let Some(lit) = union(work, &band(half * 3 / 8))? else { return Ok(false) };
    let Some(lit) = boolean(work, &moved(&lit, -half / 4, -half / 4), &top, BoolOp::Intersection)? else { return Ok(false) };
    fill(work, items, lit, shade(wood, 1.13))?;
    let (mut grain, mut joints, mut pegs) = (Vec::new(), Vec::new(), Vec::new());
    for &(id, (a, b)) in lines {
        let (dx, dy) = ((b.x - a.x) as f64, (b.y - a.y) as f64);
        let len = (dx * dx + dy * dy).sqrt();
        if len < 1.0 {
            continue;
        }
        let (ux, uy, c) = (dx / len, dy / len, cell as f64);
        let at = |t: f64, v: f64| GridPoint::new((a.x as f64 + ux * t - uy * v).round() as i64, (a.y as f64 + uy * t + ux * v).round() as i64);
        let bar = |t0: f64, t1: f64, v0: f64, v1: f64| vec![at(t0, v0), at(t1, v0), at(t1, v1), at(t0, v1)];
        work.spend(steps((len / c * 8.0) as usize + 8))?;
        // Grain: long strokes along the beam, on three lines, broken where the wall's seed says.
        for (row, v) in [-0.42, 0.02, 0.4].into_iter().enumerate() {
            let (mut t, mut k) = (0.0, 0);
            while t < len {
                let u = seeded(mix(id), row as i64, k);
                let (skip, run) = (0.1 + (u % 8) as f64 / 10.0, 0.7 + ((u >> 8) % 16) as f64 / 10.0);
                let (t0, t1) = (t + skip * c, (t + (skip + run) * c).min(len));
                let w = h * 0.035;
                if t1 > t0 {
                    grain.push(bar(t0, t1, v * h - w, v * h + w));
                }
                t += (skip + run) * c;
                k += 1;
            }
        }
        // Butt joints every three to five cells, none close to an end, two pegs on either side of each.
        let (mut t, mut k) = (0.0, 0);
        loop {
            t += (3 + i64::try_from(seeded(mix(id), 7, k) % 3).unwrap_or(0)) as f64 * c;
            k += 1;
            if t > len - 1.5 * c {
                break;
            }
            joints.push(bar(t - h * 0.06, t + h * 0.06, -h, h));
            for (s, v) in [(-0.4, -0.35), (-0.4, 0.35), (0.4, -0.35), (0.4, 0.35)] {
                let w = h * 0.09;
                pegs.push(bar(t + s * h - w, t + s * h + w, v * h - w, v * h + w));
            }
        }
    }
    for (loops, colour) in [(grain, shade(wood, 0.74)), (joints, edge), (pegs, shade(wood, 0.45))] {
        let Some(all) = union(work, &loops)? else { return Ok(false) };
        let Some(all) = boolean(work, &all, &top, BoolOp::Intersection)? else { return Ok(false) };
        fill(work, items, all, colour)?;
    }
    // A post on every corner timber walls alone meet at (and at a free end), squared to the first of them.
    let mut corners: std::collections::BTreeMap<GridPoint, Option<(f64, f64)>> = std::collections::BTreeMap::new();
    for ((_, m, _), &(a, b)) in drawn.walls.iter().zip(&drawn.lines) {
        let (dx, dy) = ((b.x - a.x) as f64, (b.y - a.y) as f64);
        let len = (dx * dx + dy * dy).sqrt();
        for p in [a, b] {
            if *m == WallMaterial::Stone {
                corners.insert(p, None);
            } else if len >= 1.0 {
                corners.entry(p).or_insert(Some((dx / len, dy / len)));
            }
        }
    }
    for (size, colour) in [(1.12, edge), (0.86, shade(wood, 0.82)), (0.5, shade(wood, 0.66)), (0.36, shade(wood, 0.86))] {
        let squares: Vec<Vec<GridPoint>> = corners
            .iter()
            .filter_map(|(p, d)| {
                let (ux, uy) = (*d)?;
                let w = h * size;
                let at = |u: f64, v: f64| GridPoint::new((p.x as f64 + ux * u - uy * v).round() as i64, (p.y as f64 + uy * u + ux * v).round() as i64);
                Some(vec![at(-w, -w), at(w, -w), at(w, w), at(-w, w)])
            })
            .collect();
        fill_loops(work, items, &squares, colour)?;
    }
    Ok(true)
}

/// The slot a look draws an opening of `kind` with (Stone and Timber's names).
fn slot(kind: OpeningKind) -> &'static str {
    match kind {
        OpeningKind::Door => "opening.door",
        OpeningKind::DoubleDoor => "opening.double",
        OpeningKind::SecretDoor => "opening.secret",
        OpeningKind::Window => "opening.window",
        OpeningKind::Arch => "opening.arch",
        OpeningKind::Portcullis => "opening.portcullis",
    }
}

/// Whether a look that has the colours of doors draws an opening of `kind` in `state` by code, not from a pack.
fn by_code(kind: OpeningKind, state: OpeningState) -> bool {
    matches!((kind, state), (OpeningKind::Door | OpeningKind::DoubleDoor | OpeningKind::SecretDoor, _) | (OpeningKind::Portcullis, OpeningState::Open))
}

/// The slot of each opening of the plans shown that is drawn from a pack.
pub(super) fn opening_slots<'c>(cx: &'c Cx<'_, '_>) -> impl Iterator<Item = &'static str> + 'c {
    // The colours [`openings`] draws doors in.
    let coded = [PaintRole::Door, PaintRole::Wood, PaintRole::Wall].into_iter().all(|role| palette(cx, role).is_some());
    let shown = cx.map.layers().iter().any(|c| c.kind == CoreKind::BattleOpenings && c.visible);
    let plans = if shown { plans(cx) } else { Vec::new() };
    plans.into_iter().flat_map(|(_, plan, _)| &plan.openings).filter(move |o| !(coded && by_code(o.kind, o.state))).map(|o| slot(o.kind))
}

/// An opening's own frame: its middle, the unit along its wall and the unit across it into the room it faces, and
/// its width and its wall's thickness (quanta).
struct Frame {
    at: [f64; 2],
    along: [f64; 2],
    into: [f64; 2],
    width: f64,
    thick: f64,
}

impl Frame {
    fn of(gap: &Gap, thick: f64) -> Option<Frame> {
        let (dx, dy) = (gap.along.0 as f64, gap.along.1 as f64);
        let len = (dx * dx + dy * dy).sqrt();
        if len <= 0.0 {
            return None;
        }
        let along = [dx / len, dy / len];
        // `battle`'s left normal, (−dy, dx): the way it faces, or the other.
        let left = [-along[1], along[0]];
        let into = if gap.faces == WallSide::Left { left } else { [-left[0], -left[1]] };
        Some(Frame { at: [gap.middle.x as f64, gap.middle.y as f64], along, into, width: gap.width as f64, thick })
    }

    /// The rectangle `u0..u1` along by `v0..v1` across (quanta, `v` into the room it faces), as a ring's points.
    fn rect(&self, u0: f64, u1: f64, v0: f64, v1: f64) -> Vec<GridPoint> {
        let p = |u: f64, v: f64| {
            GridPoint::new(
                (self.at[0] + self.along[0] * u + self.into[0] * v).round() as i64,
                (self.at[1] + self.along[1] * u + self.into[1] * v).round() as i64,
            )
        };
        vec![p(u0, v0), p(u1, v0), p(u1, v1), p(u0, v1)]
    }
}

/// The colours a door is drawn in by code: its jambs, its leaf, the leaf's edge, a lock and a secret door's mark.
#[derive(Clone, Copy)]
struct DoorColours {
    jamb: Colour,
    leaf: Colour,
    edge: Colour,
    lock: Colour,
    mark: Colour,
    /// What an open leaf casts on the floor, where the look has a shadow.
    shadow: Option<Colour>,
}

/// How a door drawn by code looks.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Leaf {
    /// No leaf: an open portcullis, its raised bars faint between its jambs.
    Raised,
    /// Shut across the gap, in this many leaves.
    Shut(u32),
    /// Swung a quarter turn into the room it faces, in this many leaves (one hinged at the first jamb, two at both).
    Swung(u32),
}

/// A door drawn by code in `frame` (see the [module](self) docs): its jambs and its leaf.
fn door_by_code(work: &mut Work<'_>, items: &mut Vec<Item>, frame: &Frame, leaf: Leaf, c: &DoorColours) -> Result<(), DeriveError> {
    let (width, thick) = (frame.width, frame.thick);
    let w = width / 2.0;
    let jamb = (thick * 0.6).min(width * 0.2);
    let t = thick / 2.0;
    let jambs = vec![frame.rect(-w, -w + jamb, -t, t), frame.rect(w - jamb, w, -t, t)];
    let (from, to) = (-w + jamb, w - jamb);
    let half = thick * 0.2;
    let edge = (thick * 0.07).max(1.0);
    let mut seams = Vec::new();
    let mut edges = Vec::new();
    let mut tops = Vec::new();
    match leaf {
        Leaf::Raised => {
            let bars = (((to - from) / (thick * 0.55)) as i64).clamp(2, 64);
            let each = (to - from) / bars as f64;
            let r = thick * 0.09;
            let bars = (0..bars).map(|k| from + each * (k as f64 + 0.5)).map(|u| frame.rect(u - r, u + r, -r, r)).collect::<Vec<_>>();
            fill_loops(work, items, &bars, faded(c.edge, 0.45))?;
        }
        Leaf::Swung(n) => {
            // Each leaf as long as the part of the gap it shuts, thicker than a shut one, with an edge that reads.
            let each = (to - from) / f64::from(n.max(1));
            let (wide, edge) = (thick * 0.46, (thick * 0.1).max(1.0));
            let leaves = [(from, from + wide), (to - wide, to)];
            for &(u0, u1) in leaves.iter().take(n.clamp(1, 2) as usize) {
                if let Some(shadow) = c.shadow {
                    // Towards the lower right on the map, whichever way the wall runs.
                    let by = |p: GridPoint| GridPoint::new(p.x.saturating_add((thick * 0.16) as i64), p.y.saturating_add((thick * 0.16) as i64));
                    let cast: Vec<GridPoint> = frame.rect(u0, u1, t, t + each).into_iter().map(by).collect();
                    fill_loops(work, items, &[cast], shadow)?;
                }
                edges.push(frame.rect(u0, u1, t * 0.8, t + each));
                tops.push(frame.rect(u0 + edge, u1 - edge, t * 0.8 + edge, t + each - edge));
                let m = (u0 + u1) / 2.0;
                seams.push(frame.rect(m - edge * 0.25, m + edge * 0.25, t * 0.8 + edge, t + each - edge));
            }
        }
        Leaf::Shut(n) => {
            edges.push(frame.rect(from, to, -half, half));
            let each = (to - from) / f64::from(n.max(1));
            for k in 0..n.max(1) {
                let a = from + each * f64::from(k);
                tops.push(frame.rect(a + edge, a + each - edge, -half + edge, half - edge));
            }
        }
    }
    fill_loops(work, items, &jambs, c.jamb)?;
    fill_loops(work, items, &edges, c.edge)?;
    fill_loops(work, items, &tops, c.leaf)?;
    if seams.is_empty() { Ok(()) } else { fill_loops(work, items, &seams, c.edge) }
}

/// A lock on a shut door in `frame`: a small `metal` plate edged in `ink` over its middle.
fn lock(work: &mut Work<'_>, items: &mut Vec<Item>, frame: &Frame, c: &DoorColours) -> Result<(), DeriveError> {
    let s = frame.thick * 0.2;
    let edge = (frame.thick * 0.06).max(1.0);
    fill_loops(work, items, &[frame.rect(-s - edge, s + edge, -s - edge, s + edge)], c.edge)?;
    fill_loops(work, items, &[frame.rect(-s, s, -s, s)], c.lock)
}

/// A secret door's mark in `frame`: an S drawn as a band, standing on the side of the room it faces.
fn secret_mark(work: &mut Work<'_>, items: &mut Vec<Item>, frame: &Frame, c: &DoorColours) -> Result<(), DeriveError> {
    let r = (frame.width * 0.11).max(1.0);
    let base = frame.thick / 2.0 + frame.thick * 0.35 + 2.0 * r;
    // The letter's two bowls, from its upper end round to its middle and on round to its lower end (`y` up the
    // letter, which stands into the room).
    let mut points = Vec::new();
    for k in 0..=10 {
        let (sin, cos) = canon_sin_cos(0.05 + 0.7 * f64::from(k) / 10.0);
        points.push((r * cos, r + r * sin));
    }
    for k in 1..=10 {
        let (sin, cos) = canon_sin_cos(0.25 - 0.7 * f64::from(k) / 10.0);
        points.push((r * cos, -r + r * sin));
    }
    // Its right: its up (into the room) turned a quarter clockwise as the map is seen (`y` down), so it is not
    // mirrored whichever way the wall runs.
    let right = [-frame.into[1], frame.into[0]];
    let at = |(x, y): (f64, f64)| -> GridPoint {
        GridPoint::new(
            (frame.at[0] + right[0] * x + frame.into[0] * (base + y)).round() as i64,
            (frame.at[1] + right[1] * x + frame.into[1] * (base + y)).round() as i64,
        )
    };
    let steps: Vec<(GridPoint, GridPoint)> = points.windows(2).filter_map(|w| Some((at(*w.first()?), at(*w.get(1)?)))).filter(|(a, b)| a != b).collect();
    fill_loops(work, items, &joined(&steps, ((r * 0.32) as i64).max(1)), c.mark)
}

/// The openings of every plan the map holds, into the Openings layer `lay` (see the [module](self) docs).
pub(super) fn openings(cx: &Cx<'_, '_>, notes: &mut Notes<'_>, lay: &mut Layer, work: &mut Work<'_>) -> Result<(), DeriveError> {
    for (id, plan, opacity) in plans(cx) {
        let Some(drawn) = drawn_or_said(notes, lay.kind, work, plan)? else { continue };
        let thick = (WALL_SUBS * plan.sub_quanta()) as f64;
        let ink = notes.colours.role(lay.kind, Role::Ink);
        // Doors are drawn by code only in a look whose palette has their colours.
        let colours = palette(cx, PaintRole::Door).zip(palette(cx, PaintRole::Wood)).zip(palette(cx, PaintRole::Wall)).map(|((jamb, leaf), wall)| {
            let edge = palette(cx, PaintRole::Ink).unwrap_or(ink);
            let c = DoorColours {
                jamb,
                leaf,
                edge,
                lock: palette(cx, PaintRole::Metal).unwrap_or(edge),
                mark: palette(cx, PaintRole::Accent).unwrap_or(edge),
                shadow: palette(cx, PaintRole::Shadow),
            };
            (c, wall)
        });
        let threshold = palette(cx, PaintRole::Stone);
        let mut items = Vec::new();
        // With whether the gap itself is drawn here.
        let mut drawings: Vec<(&Gap, bool)> = Vec::new();
        // The gap and a door drawn by code are culled by the gap's bounds grown by the opening's width (a leaf swung
        // into the room, a secret door's mark); a pack's drawing by its own (in `instances`), so a tile beside the gap
        // keeps what reaches into it.
        for gap in &drawn.gaps {
            let reach = gap.width.saturating_mul(2);
            let grown = gap.region.bounds().map(|b| {
                fantasymapcraft_geom::GridRect::new(
                    GridPoint::new(b.min().x.saturating_sub(reach), b.min().y.saturating_sub(reach)),
                    GridPoint::new(b.max().x.saturating_add(reach), b.max().y.saturating_add(reach)),
                )
            });
            if !grown.is_some_and(|b| b.intersects(&cx.region)) {
                if colours.is_none() || !by_code(gap.kind, gap.state) {
                    drawings.push((gap, false));
                }
                continue;
            }
            // The gap over its wall: a threshold stone in a look that has one, else the floor beside it.
            let under = match (threshold, gap.left.or(gap.right)) {
                (Some(stone), _) => stone,
                (None, Some(kind)) => floor_colour(cx, notes, kind),
                (None, None) => notes.colours.role(CoreKind::BattleGround, Role::Fill),
            };
            let frame = Frame::of(gap, thick);
            match &frame {
                // In a look drawn by code the wall's edge is known: the threshold ends with it, a hair over.
                Some(f) if colours.is_some() => {
                    let (w, t) = (f.width / 2.0, f.thick / 2.0 + plan.sub_quanta() as f64 / 8.0);
                    fill_loops(work, &mut items, &[f.rect(-w, w, -t, t)], under)?;
                }
                _ => fill(work, &mut items, gap.region.clone(), under)?,
            }
            if colours.is_none() {
                notes.colours.notices.insert(super::Notice::PlainPlan);
            }
            let (Some(frame), Some((colours, wall))) = (frame, colours) else {
                drawings.push((gap, true));
                continue;
            };
            let leaves = if gap.kind == OpeningKind::DoubleDoor { 2 } else { 1 };
            // A secret door shut reads as its wall, with its mark; open, its leaf is the wall's too.
            let hidden = DoorColours { leaf: wall, ..colours };
            match (gap.kind, gap.state) {
                (OpeningKind::Door | OpeningKind::DoubleDoor, OpeningState::Open) => door_by_code(work, &mut items, &frame, Leaf::Swung(leaves), &colours)?,
                (OpeningKind::SecretDoor, OpeningState::Open) => door_by_code(work, &mut items, &frame, Leaf::Swung(1), &hidden)?,
                (OpeningKind::SecretDoor, state) => {
                    door_by_code(work, &mut items, &frame, Leaf::Shut(1), &hidden)?;
                    secret_mark(work, &mut items, &frame, &colours)?;
                    if state == OpeningState::Locked {
                        lock(work, &mut items, &frame, &colours)?;
                    }
                }
                (OpeningKind::Portcullis, OpeningState::Open) => door_by_code(work, &mut items, &frame, Leaf::Raised, &colours)?,
                (OpeningKind::Door | OpeningKind::DoubleDoor, state) => {
                    door_by_code(work, &mut items, &frame, Leaf::Shut(leaves), &colours)?;
                    if state == OpeningState::Locked {
                        lock(work, &mut items, &frame, &colours)?;
                    }
                }
                _ => drawings.push((gap, true)),
            }
        }
        push_at(notes, lay, work, (id, opacity), items)?;
        let from = lay.items.len();
        for (gap, mut here) in drawings {
            let at = OpeningAt { slot: slot(gap.kind), seed: gap.id, at: gap.middle, rotation: opening_turn(gap), width: gap.width };
            let had = lay.items.len();
            super::instances::opening(cx, notes, lay, work, id, &at)?;
            // A pack's drawing, or a bare gap, is the same in every state.
            here |= lay.items.len() > had;
            if here && gap.state != OpeningState::Closed {
                notes.colours.notices.insert(super::Notice::OpeningStateNotShown);
            }
        }
        // The drawings faded with the plan's user layer, composed as one (`layers`).
        if opacity != Opacity::OPAQUE && lay.items.len() > from {
            let items = lay.items.split_off(from);
            notes.count_items(1, work)?;
            lay.items.push(Item::Group { layer: lay.kind, object: None, consequence: false, opacity, clip: None, items });
        }
    }
    Ok(())
}

/// The direction a pack's drawing of the opening `gap` is turned to: a drawing faces (swings, shows its mark) to its
/// −y side, which turned along the wall is the wall's right (`battle`'s left normal is (−dy, dx), `y` down); so it is
/// turned round to face the wall's left, and runs along the wall to face its right.
fn facing(gap: &Gap) -> (i64, i64) {
    if gap.faces == WallSide::Left { (-gap.along.0, -gap.along.1) } else { gap.along }
}

pub(super) fn turn_of(dx: i64, dy: i64) -> u16 {
    let quarter = ROTATION_STEPS / 4;
    // Turned back by whole quarters into the first: `x` more than 0, `y` at least 0.
    let (base, x, y) = match (dx, dy) {
        (dx, dy) if dx > 0 && dy >= 0 => (0, dx, dy),
        (dx, dy) if dx <= 0 && dy > 0 => (quarter, dy, -dx),
        (dx, dy) if dx < 0 && dy <= 0 => (2 * quarter, -dx, -dy),
        (dx, dy) if dx >= 0 && dy < 0 => (3 * quarter, -dy, dx),
        _ => return 0,
    };
    let (x, y) = (x as f64, y as f64);
    let (mut lo, mut hi) = (0u32, quarter);
    while hi - lo > 1 {
        let mid = lo + (hi - lo) / 2;
        let (sin, cos) = canon_sin_cos(f64::from(mid) / f64::from(ROTATION_STEPS));
        // The direction lies past `mid` while it is on the turning side of it.
        if cos * y - sin * x > 0.0 { lo = mid } else { hi = mid }
    }
    let (sl, cl) = canon_sin_cos(f64::from(lo) / f64::from(ROTATION_STEPS));
    let (sh, ch) = canon_sin_cos(f64::from(hi) / f64::from(ROTATION_STEPS));
    let nearer = if (cl * y - sl * x).abs() <= (sh * x - ch * y).abs() { lo } else { hi };
    u16::try_from((base + nearer) % ROTATION_STEPS).unwrap_or(0)
}

/// The turn an opening's drawing is placed at, in `ROTATION_STEPS` a turn, along [`facing`]: what a locked Openings
/// layer compares too (`tools`), so a room drawn beside a door cannot turn it round unseen (review of #885). A door
/// drawn by code faces the same room ([`Frame::of`]).
pub fn opening_turn(gap: &Gap) -> u16 {
    let (dx, dy) = facing(gap);
    turn_of(dx, dy)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The turn of a direction takes the drawing's long side along it: its cosine and sine point the same way.
    #[test]
    fn a_turn_points_along_its_direction() {
        for (dx, dy) in [(1, 0), (0, 1), (-1, 0), (0, -1), (3, 1), (-5, 2), (-1, -7), (4, -4), (100, 1)] {
            let t = turn_of(dx, dy);
            let (sin, cos) = canon_sin_cos(f64::from(t) / f64::from(ROTATION_STEPS));
            let len = ((dx * dx + dy * dy) as f64).sqrt();
            let (ux, uy) = (dx as f64 / len, dy as f64 / len);
            assert!(cos * ux + sin * uy > 0.999_99, "({dx}, {dy}) turned {t}");
        }
    }
}
