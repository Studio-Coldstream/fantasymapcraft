//! Rivers that meet other water (D56's end targets): what `ends … joins` does to a river, and what becomes of it when that water
//! changes or goes.
//!
//! **Let in.** A river's end that joins another river lies on the middle of that river as it is drawn, wherever its steps left it:
//! short of it, it goes on to the nearest point of the middle; past it, it is cut where it crosses it. An end that joins a lake
//! lies in its water: from outside it goes on into it, at most twice the river's width deep and never past its middle; one that
//! ran through and out of it stops halfway across. The end is moved in the river's stored steps ([`let_in`]), so the canvas, every
//! export, the roads that cross it and the fills that keep off it all read the same river, and `derive` opens the banks of both where
//! they meet. An end that is there already stays. One farther from the water than [`REACH`] times the wider river is not let
//! in: the command that asks for it says how far it is, and changes nothing.
//!
//! **Followed.** In the same step as an edit ([`due`], one of the engine's dependents, before the fills, which keep off the river as
//! it then is): a river whose joined water changed is let in again, each after everything it joins, so what comes of it does not hang on which was
//! made first ([`in_order`]); an end whose river, lake or road is gone is free,
//! and a road no longer names a river that is gone for its bridges' size. One too far away now, or locked, stays as it is, and that is said.
//! Undoing the edit undoes this with it. When the edit's work does not suffice, those it left are looked at once more, each for whether its
//! end still lies in its water ([`undone`]): only where one does not is it said, and where even that could not be looked at.
//!
//! **No loops.** Rivers that join each other in a round have no end to follow first, so the commands refuse to make one ([`round`]). In a file
//! that has one, the ends that make the round stay as they are stored and follow nothing; its rivers' other ends follow as any.
//!
//! **Near by.** An end that lies in no water joins the river or lake nearest to it when it is given a reach to look within ([`near`]): a
//! window gives what a person sees as touching, as for roads. Not at another river's own tip, where two rivers spring from one place.
//!
//! **By itself** a river joins only one that is seen ([`river_at`]); a command may name any. A locked river may be joined: only the one that joins
//! it changes.

use std::collections::{BTreeMap, BTreeSet};

use fantasymapcraft_base::canon::to_grid;
use fantasymapcraft_base::{Explain, Message, ObjectId, QUANTA_PER_MU};
use fantasymapcraft_doc::{Line, LineEnd, LineShape, LineSide, Map, ObjectContent, PaintedKind, Payload, RoadBridges};
use fantasymapcraft_engine::ToolError;
use fantasymapcraft_engine::dependents::{Adapted, Candidate, OverBudget, PlanAt, Planned, WORK_ALLOWANCE, Work};
use fantasymapcraft_format::Patch;
use fantasymapcraft_geom::GridPoint;
use serde_json::{Value, json};

use crate::line::lit;
use crate::object::contains;

/// How far from the water it joins an end may lie, times the width of the wider of the two rivers (a lake: of the river).
pub const REACH: f64 = 6.0;
/// An end within this share of the joined river's half width of its middle is on it.
const NEAR: f64 = 0.25;
/// How deep into a lake an end goes, times the river's width.
const DEPTH: f64 = 2.0;

const Q: f64 = QUANTA_PER_MU as f64;

type P = [f64; 2];

fn at(p: GridPoint) -> P {
    [p.x as f64, p.y as f64]
}

fn grid(p: P) -> Option<GridPoint> {
    Some(GridPoint::new(to_grid(p[0])?, to_grid(p[1])?))
}

fn far(a: P, b: P) -> f64 {
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    (dx * dx + dy * dy).sqrt()
}

fn between(a: P, b: P, t: f64) -> P {
    [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t]
}

/// The point of the segment `a`–`b` nearest to `p`, as a share of the way from `a`.
fn along(p: P, a: P, b: P) -> f64 {
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let square = dx * dx + dy * dy;
    if square > 0.0 { (((p[0] - a[0]) * dx + (p[1] - a[1]) * dy) / square).clamp(0.0, 1.0) } else { 0.0 }
}

/// Where `p`–`q` crosses `a`–`b`, as a share of the way from `p`.
fn crosses(p: P, q: P, a: P, b: P) -> Option<f64> {
    let (r, s) = ([q[0] - p[0], q[1] - p[1]], [b[0] - a[0], b[1] - a[1]]);
    let turn = r[0] * s[1] - r[1] * s[0];
    if turn == 0.0 {
        return None;
    }
    let (t, u) = (((a[0] - p[0]) * s[1] - (a[1] - p[1]) * s[0]) / turn, ((a[0] - p[0]) * r[1] - (a[1] - p[1]) * r[0]) / turn);
    ((0.0..=1.0).contains(&t) && (0.0..=1.0).contains(&u)).then_some(t)
}

fn mouth_width(line: &Line) -> Option<f64> {
    if let LineShape::River { preset, .. } = &line.shape { Some(preset.mouth_width_mu * Q) } else { None }
}

/// What a river's end joins, as it is measured against.
enum Water {
    /// A river: its middle, each point with its half width, and its width at the mouth.
    River(Vec<(P, f64)>, f64),
    /// A lake's shores.
    Lake(Vec<(P, P)>),
}

impl Water {
    /// The water of object `id`: `None` for what is no water, or not drawn.
    fn of(map: &Map, id: ObjectId) -> Result<Option<Water>, ToolError> {
        Ok(match map.object(id).map(|o| o.payload()) {
            Some(Payload::Line(line)) => match mouth_width(line) {
                Some(width) => {
                    let river = crate::line::drawn_river(map, line)?;
                    let half = river.half_widths.iter().map(|h| h.0 as f64);
                    Some(Water::River(river.centreline.iter().map(|&p| at(p)).zip(half).collect(), width))
                }
                None => None,
            },
            Some(Payload::Painted { kind: PaintedKind::Region, painted }) => {
                Some(Water::Lake(painted.outline.rings().flat_map(|r| r.edges()).map(|(a, b)| (at(a), at(b))).collect()))
            }
            _ => None,
        })
    }

    /// The lines the end is measured to: a river's middle, a lake's shores.
    fn lines(&self) -> Vec<(P, P)> {
        match self {
            Water::River(middle, _) => middle.windows(2).filter_map(|w| if let [a, b] = w { Some((a.0, b.0)) } else { None }).collect(),
            Water::Lake(shores) => shores.clone(),
        }
    }

    /// How wide the river is at `p`, at its nearest point: its half width; 0 for a lake.
    fn half_at(&self, p: P) -> f64 {
        let Water::River(middle, _) = self else { return 0.0 };
        middle.iter().min_by(|a, b| far(p, a.0).total_cmp(&far(p, b.0))).map_or(0.0, |m| m.1)
    }
}

/// Where `path` crosses `lines`, from its end back: how far back along it, the index of the step before, and the point; the
/// first `most`, looking no farther back than `within`.
fn back_along(path: &[P], lines: &[(P, P)], within: f64, most: usize) -> Vec<(f64, usize, P)> {
    let mut out = Vec::new();
    let mut gone = 0.0;
    for i in (0..path.len().saturating_sub(1)).rev() {
        let (Some(&a), Some(&b)) = (path.get(i), path.get(i + 1)) else { break };
        let long = far(a, b);
        let mut here: Vec<f64> = lines.iter().filter_map(|&(c, d)| crosses(b, a, c, d)).collect();
        here.sort_by(f64::total_cmp);
        out.extend(here.into_iter().map(|t| (gone + long * t, i, between(b, a, t))));
        gone += long;
        if out.len() >= most || gone > within {
            break;
        }
    }
    out.retain(|c| c.0 <= within);
    out.truncate(most);
    out
}

/// The steps of the river `line` with the end `side` (0 the first, 1 the last) let into the water it joins (see the
/// [module](self) docs): `None` when it is there already, or joins no water. `Err` says why it cannot be.
pub(crate) fn let_in(map: &Map, line: &Line, side: usize) -> Result<Option<Vec<GridPoint>>, ToolError> {
    let Some(target) = line.ends.get(side).and_then(LineEnd::object) else { return Ok(None) };
    let (Some(width), Some(water)) = (mouth_width(line), Water::of(map, target)?) else { return Ok(None) };
    let mut steps = line.steps.clone();
    if side == 0 {
        steps.reverse();
    }
    let path: Vec<P> = steps.iter().map(|&p| at(p)).collect();
    let (Some(&end), Some(&stored)) = (path.last(), steps.last()) else { return Ok(None) };
    let lines = water.lines();
    let nearest = lines.iter().map(|&(a, b)| between(a, b, along(end, a, b))).min_by(|a, b| far(end, *a).total_cmp(&far(end, *b)));
    let Some(nearest) = nearest else { return Ok(None) };
    let gap = far(end, nearest);
    let wide = match &water {
        Water::River(_, theirs) => width.max(*theirs),
        Water::Lake(_) => width,
    };
    let (reach, half) = (REACH * wide, water.half_at(nearest));
    let (cut, goal) = match &water {
        Water::River(..) if gap <= (NEAR * half).max(2.0) => return Ok(None),
        Water::River(..) => match back_along(&path, &lines, reach + half, 1).first() {
            Some(&(_, i, p)) => (Some(i), p),
            None => (None, nearest),
        },
        Water::Lake(_) if inside(map, target, stored) => return Ok(None),
        Water::Lake(_) => match back_along(&path, &lines, reach, 1).first() {
            // It ran out of the lake: back to halfway across.
            Some(&(back, _, _)) => {
                let crossed = back_along(&path, &lines, f64::INFINITY, 2);
                let deep = crossed.get(1).map_or(DEPTH * width, |(other, _, _)| (other - back) / 2.0);
                behind(&path, back + deep)
            }
            None if gap > 0.0 => {
                let out = [end[0] + (nearest[0] - end[0]) / gap * f64::from(u32::MAX), end[1] + (nearest[1] - end[1]) / gap * f64::from(u32::MAX)];
                let across = lines.iter().filter_map(|&(a, b)| crosses(end, out, a, b)).map(|t| t * f64::from(u32::MAX)).filter(|d| *d > gap + 2.0);
                let across = across.min_by(f64::total_cmp).map_or(DEPTH * width, |d| ((d - gap) / 2.0).min(DEPTH * width));
                (None, between(end, nearest, (gap + across) / gap))
            }
            None => return Ok(None),
        },
    };
    if cut.is_none() && gap - half > reach {
        let name = map.object(target).map(|o| crate::object::resolved_name(o).into_owned()).unwrap_or_default();
        return Err(ToolError::Failed(
            Message::new(
                "This river's end is {gap} map units from {name} ({id}), too far to be let into it (at most {reach} for rivers this wide): move the end nearer, or add steps to it.",
            )
            .with("gap", lit(format!("{:.0}", ((gap - half) / Q).ceil())))
            .with("name", lit(name))
            .with("id", lit(target.raw().to_string()))
            .with("reach", lit(format!("{:.0}", (reach / Q).floor()))),
        ));
    }
    let Some(goal) = grid(goal) else { return Ok(None) };
    match cut {
        Some(i) => {
            steps.truncate(i + 1);
            if steps.last() != Some(&goal) {
                steps.push(goal);
            }
        }
        // A short way on moves the last step, so the river does not turn a corner there; a long way is a step more.
        None => {
            let last = path.len().checked_sub(2).and_then(|i| path.get(i)).map_or(0.0, |&before| far(before, end));
            if far(end, at(goal)) <= last / 2.0 {
                steps.pop();
            }
            steps.push(goal);
        }
    }
    if side == 0 {
        steps.reverse();
    }
    Ok(Some(steps))
}

/// The point `back` along `path` from its end, with the index of the step before it.
fn behind(path: &[P], back: f64) -> (Option<usize>, P) {
    let mut gone = 0.0;
    for i in (0..path.len().saturating_sub(1)).rev() {
        let (Some(&a), Some(&b)) = (path.get(i), path.get(i + 1)) else { break };
        let long = far(a, b);
        if gone + long >= back && long > 0.0 {
            return (Some(i), between(b, a, (back - gone) / long));
        }
        gone += long;
    }
    (Some(0), path.first().copied().unwrap_or_default())
}

/// Whether `p` lies in the painted region `id`.
fn inside(map: &Map, id: ObjectId, p: GridPoint) -> bool {
    match map.object(id).map(|o| o.payload()) {
        Some(Payload::Painted { painted, .. }) => contains(painted.outline.rings().flat_map(|r| r.edges()), p),
        _ => false,
    }
}

/// `line` with both its ends that `sides` names let in, and which of them moved.
pub(crate) fn both_in(map: &Map, mut line: Line, sides: [bool; 2]) -> Result<(Line, [bool; 2]), ToolError> {
    let mut moved = [false; 2];
    for (side, _) in sides.into_iter().enumerate().filter(|(_, asked)| *asked) {
        if let Some(steps) = let_in(map, &line, side)? {
            line.steps = steps;
            if let Some(m) = moved.get_mut(side) {
                *m = true;
            }
        }
    }
    Ok((line, moved))
}

/// The river of `map` whose water, as it is seen, holds `p`, but `this`: the topmost; none that is hidden, or at 0 %, by itself or with its
/// layer or group. One that begins or ends there is none: two rivers that
/// spring from one place, or are drawn on from each other, do not flow into one another.
pub(crate) fn river_at(map: &Map, this: Option<ObjectId>, p: GridPoint) -> Option<ObjectId> {
    let mut found = None;
    for (id, line) in rivers_of(map, true) {
        let LineShape::River { preset, .. } = &line.shape else { continue };
        let open = |end: Option<&GridPoint>| end.is_some_and(|&e| far(at(e), at(p)) <= preset.mouth_width_mu * Q / 2.0);
        let tip = open(line.steps.first()) || open(line.steps.last());
        if Some(id) != this && beside(line, preset, p, 0.0) && !tip && crate::line::built(map, line).is_ok_and(|area| crate::object::region_contains(&area, p))
        {
            found = Some(id);
        }
    }
    found
}

/// What each end of `line` that meets nothing joins within its `reach` of it (quanta; an end given none joins nothing): the river or lake
/// whose water, as it is seen, is nearest, and that it can be let into. No river that flows into `this` already, nor one whose own tip is
/// what lies there.
pub(crate) fn near(map: &Map, this: Option<ObjectId>, line: &Line, reach: [Option<f64>; 2]) -> Result<[Option<ObjectId>; 2], ToolError> {
    let mut found = [None; 2];
    for (side, reach) in reach.into_iter().enumerate() {
        let end = if side == 0 { line.steps.first() } else { line.steps.last() };
        let (Some(reach), Some(&p), Some(LineEnd::Free)) = (reach, end, line.ends.get(side)) else { continue };
        let mut all: Vec<(f64, ObjectId)> = Vec::new();
        for (id, other) in rivers_of(map, true).filter(|(id, _)| Some(*id) != this) {
            let LineShape::River { preset, .. } = &other.shape else { continue };
            if !beside(other, preset, p, reach) {
                continue;
            }
            let Ok(area) = crate::line::built(map, other) else { continue };
            let gap = gap(area.rings().flat_map(|r| r.edges()), at(p));
            let tip = |end: Option<&GridPoint>| end.is_some_and(|&e| far(at(e), at(p)) <= gap + preset.mouth_width_mu * Q / 2.0);
            if gap <= reach && !tip(other.steps.first()) && !tip(other.steps.last()) && this.is_none_or(|this| round(map, this, id).is_none()) {
                all.push((gap, id));
            }
        }
        for (id, painted) in lakes(map) {
            let gap = gap(painted.outline.rings().flat_map(|r| r.edges()), at(p));
            if gap <= reach {
                all.push((gap, id));
            }
        }
        all.sort_by(|a, b| a.0.total_cmp(&b.0));
        for (_, id) in all {
            let mut joined = line.clone();
            if let Some(end) = joined.ends.get_mut(side) {
                *end = LineEnd::Joins(id);
            }
            // One too far off for so narrow a river is not joined.
            if let_in(map, &joined, side).is_ok() {
                found[side] = Some(id);
                break;
            }
        }
    }
    Ok(found)
}

/// How far `p` is from the nearest of `edges`.
fn gap(edges: impl Iterator<Item = (GridPoint, GridPoint)>, p: P) -> f64 {
    edges.map(|(a, b)| far(p, between(at(a), at(b), along(p, at(a), at(b))))).fold(f64::INFINITY, f64::min)
}

/// Whether `p` may lie within `reach` of river `line` as it is drawn, by its steps alone.
fn beside(line: &Line, preset: &fantasymapcraft_doc::RiverPreset, p: GridPoint, reach: f64) -> bool {
    let wide = (fantasymapcraft_derive::build::river_reach(preset, 0.0) * Q + reach).ceil() as i64;
    let reach = wide.saturating_add(fantasymapcraft_derive::build::route_curve_reach(line));
    fantasymapcraft_geom::GridRect::bounding(line.steps.iter().copied()).is_some_and(|b| {
        p.x >= b.min().x.saturating_sub(reach)
            && p.x <= b.max().x.saturating_add(reach)
            && p.y >= b.min().y.saturating_sub(reach)
            && p.y <= b.max().y.saturating_add(reach)
    })
}

/// The lakes of `map` that are seen.
fn lakes(map: &Map) -> impl Iterator<Item = (ObjectId, &fantasymapcraft_brush_model::Painted)> {
    let water = crate::scatter::sources::water_core(map.kind()).and_then(|c| map.layer(c));
    let nodes = water.into_iter().flat_map(|c| c.nodes.iter().filter(move |n| crate::interact::select::shown(c, n)));
    nodes.flat_map(|n| n.objects().iter()).filter_map(|&id| match map.object(id).map(|o| o.payload()) {
        Some(Payload::Painted { kind: PaintedKind::Region, painted }) => Some((id, painted)),
        _ => None,
    })
}

/// Which end of a new river through `steps` is its mouth: the one at water, else the first step. Of two at water the one at the sea, then the
/// one that joins another river, then the one in the larger lake: a river that begins in a lake flows out of it, whichever end was drawn
/// first. Water the land lies all round, cut out of it ([`enclosed`]), is a lake as one painted on it is, but for an end `told` to be at the
/// coast; two ends given by name are not weighed. Where that does not tell them, one that lies in its water (`own`, as they were before [`near`]) before one that was joined to it.
pub(crate) fn mouth(map: &Map, steps: &[GridPoint], own: [LineEnd; 2], ends: [LineEnd; 2], told: [bool; 2]) -> LineSide {
    let both = !ends.contains(&LineEnd::Free);
    let lake = |side: usize| {
        let step = if side == 0 { steps.first() } else { steps.last() };
        // Only where the other end is at water too is there anything to tell apart.
        step.filter(|_| both && !told[side]).and_then(|&p| enclosed(map, p))
    };
    let rank = |side: usize| match ends[side] {
        LineEnd::Free => (0, 0),
        LineEnd::Coast => lake(side).map_or((3, 0), |wide| (1, wide)),
        LineEnd::Joins(id) if river_line(map, id).is_some() => (2, 0),
        LineEnd::Joins(id) => (1, if both && told != [true; 2] { water_area(map, id) } else { 0 }),
    };
    let of = |side: usize| (rank(side), own[side] != LineEnd::Free);
    if of(1) > of(0) { LineSide::Last } else { LineSide::First }
}

/// How large the water at `p` is, off all land, that land lies round on every side: the smallest hole of a land region it is in, by twice
/// its area in quanta. `None` at the open sea.
pub(crate) fn enclosed(map: &Map, p: GridPoint) -> Option<i128> {
    let holes = crate::line::land_outlines(map).flat_map(|o| o.rings()).filter(|r| contains(r.edges(), p));
    holes.map(|r| twice_area(r.edges()).abs()).min()
}

/// Twice the area inside the closed line of `edges`, below 0 for one that runs the other way round.
fn twice_area(edges: impl Iterator<Item = (GridPoint, GridPoint)>) -> i128 {
    edges.map(|(a, b)| i128::from(a.x) * i128::from(b.y) - i128::from(b.x) * i128::from(a.y)).sum()
}

/// Twice the area of the painted water `id`, in quanta.
fn water_area(map: &Map, id: ObjectId) -> i128 {
    match map.object(id).map(|o| o.payload()) {
        Some(Payload::Painted { painted, .. }) => painted.outline.rings().map(|r| twice_area(r.edges())).sum::<i128>().abs(),
        _ => 0,
    }
}

/// The rivers of `map`'s water layer, in drawing order.
pub(crate) fn rivers(map: &Map) -> impl Iterator<Item = (ObjectId, &Line)> {
    rivers_of(map, false)
}

/// [`rivers`], or those `seen` alone.
fn rivers_of(map: &Map, seen: bool) -> impl Iterator<Item = (ObjectId, &Line)> {
    let water = crate::scatter::sources::water_core(map.kind()).and_then(|c| map.layer(c));
    let nodes = water.into_iter().flat_map(move |c| c.nodes.iter().filter(move |n| !seen || crate::interact::select::shown(c, n)));
    nodes.flat_map(|n| n.objects().iter()).filter_map(|&id| river_line(map, id).map(|l| (id, l)))
}

fn river_line(map: &Map, id: ObjectId) -> Option<&Line> {
    match map.object(id).map(|o| o.payload()) {
        Some(Payload::Line(l)) if is_river(l) => Some(l),
        _ => None,
    }
}

/// The rivers through which `target` flows into river `this`, both ends counted, when joining `this` to it would close a round; `target` alone
/// when it is `this` itself or joins it.
pub(crate) fn round(map: &Map, this: ObjectId, target: ObjectId) -> Option<Vec<ObjectId>> {
    let mut from: BTreeMap<ObjectId, ObjectId> = BTreeMap::new();
    let mut next = vec![target];
    let mut seen = BTreeSet::from([target]);
    while let Some(id) = next.pop() {
        let joined: Vec<ObjectId> = river_line(map, id).into_iter().flat_map(Line::joined).collect();
        if id == this || joined.contains(&this) {
            let mut way = vec![id];
            while let Some(&before) = way.last().and_then(|id| from.get(id)) {
                way.push(before);
            }
            way.reverse();
            return Some(way);
        }
        for other in joined {
            if seen.insert(other) {
                from.insert(other, id);
                next.push(other);
            }
        }
    }
    None
}

/// Refuses that river `this` joins `target` when that would close a round of rivers.
pub(crate) fn no_round(map: &Map, this: ObjectId, target: ObjectId) -> Result<(), ToolError> {
    let Some(way) = round(map, this, target) else { return Ok(()) };
    let named = |id: &ObjectId| format!("{} ({})", map.object(*id).map(|o| crate::object::resolved_name(o).into_owned()).unwrap_or_default(), id.raw());
    // Of a long round its beginning.
    let mut names: Vec<String> = way.iter().take(4).map(named).collect();
    if way.len() > names.len() {
        names.push("…".to_owned());
    }
    Err(ToolError::Failed(
        Message::new("This river cannot join {name}, which flows into this one already, by way of {way}: rivers cannot flow into each other in a round.")
            .with("name", lit(named(&target)))
            .with("way", lit(names.join(", "))),
    ))
}

/// The rivers of `map` that object `id`, a river, is drawn by beside itself (`derive`'s `river_of`): none for anything else.
pub(crate) fn laid_out_by(map: &Map, id: ObjectId) -> Vec<ObjectId> {
    river_line(map, id).map(|line| fantasymapcraft_derive::build::laid_out_by(map, line)).unwrap_or_default()
}

/// Puts with `changed`, the objects an edit made `after` by, the rivers it may draw otherwise and did not touch: one that ends in a river
/// is narrowed into it ([`laid_out_by`]), so its water follows that river's, and that of every river on from it. Charged to `charge` as
/// many objects as it looks at: none where no river changed.
pub(crate) fn redrawn<E>(after: &Map, changed: &mut BTreeSet<ObjectId>, mut charge: impl FnMut(usize) -> Result<(), E>) -> Result<(), E> {
    let mut next: Vec<ObjectId> = changed.iter().copied().filter(|&id| river_line(after, id).is_some()).collect();
    if next.is_empty() {
        return Ok(());
    }
    let mut ending_in: BTreeMap<ObjectId, Vec<ObjectId>> = BTreeMap::new();
    let mut seen = 0;
    for (id, line) in rivers(after) {
        seen += 1;
        line.joined().for_each(|to| ending_in.entry(to).or_default().push(id));
    }
    charge(seen)?;
    while let Some(id) = next.pop() {
        next.extend(ending_in.get(&id).into_iter().flatten().copied().filter(|id| changed.insert(*id)));
    }
    Ok(())
}

// ---- in the same step as what changes the water -----------------------------------------------

/// Whether `c` is one of [`due`]'s: it names itself upstream, as no other dependent does.
pub(crate) fn owns(c: &Candidate) -> bool {
    c.upstream.contains(&c.id)
}

/// Whether `c` stands for rivers that [`due`] could not look up.
fn unseen(c: &Candidate) -> bool {
    c.stale && c.upstream.get(1) == Some(&c.id)
}

fn is_river(line: &Line) -> bool {
    matches!(line.shape, LineShape::River { .. })
}

/// Whether `a` and `b` are a river along the same course: one of another width, taper or banks lies where it lay, so what joins it is
/// where it was.
fn same_course(a: &Payload, b: &Payload) -> bool {
    let (Payload::Line(a), Payload::Line(b)) = (a, b) else { return false };
    let (LineShape::River { preset: p, mouth: m, recipe_version: v }, LineShape::River { preset: q, mouth: n, recipe_version: w }) = (&a.shape, &b.shape)
    else {
        return false;
    };
    (p.amplitude_mu, p.wavelength_mu, p.irregularity) == (q.amplitude_mu, q.wavelength_mu, q.irregularity)
        && (m, v, a.seed, &a.steps) == (n, w, b.seed, &b.steps)
}

/// Whether the river of `map` with the steps of `line` has an end that no longer lies in the water it joins, or joins what is gone: what an
/// edit that could not follow it leaves undone.
fn undone(map: &Map, line: &Line) -> bool {
    [0, 1].into_iter().any(|side| match line.ends.get(side).and_then(LineEnd::object) {
        Some(to) => map.object(to).is_none() || is_river(line) && !matches!(let_in(map, line, side), Ok(None)),
        None => false,
    })
}

/// What is said of the rivers `ids` of `map` that an edit's work did not suffice to follow: those whose ends no longer lie in their water, or, where
/// looking at them all takes more than half a step's work again, that there may be some. Nothing where all is as it should be.
fn left_undone(map: &Map, ids: impl IntoIterator<Item = ObjectId>) -> Vec<Message> {
    let mut work = Work::new(WORK_ALLOWANCE / SHARE);
    let (mut first, mut more, mut unseen, mut read) = (None, 0u64, false, BTreeSet::new());
    for object in ids.into_iter().filter_map(|id| map.object(id)) {
        let Payload::Line(line) = object.payload() else { continue };
        // Water that others join too is made once, and each end is then only measured against it.
        let had = read.len();
        read.extend(line.joined());
        if work.charge(reading(map, line) / if read.len() > had { 1 } else { 4 }).is_err() {
            unseen = true;
            break;
        }
        if undone(map, line) {
            match &first {
                None => first = Some(object),
                Some(_) => more += 1,
            }
        }
    }
    let Some(object) = first else {
        let unseen = unseen.then(|| {
            Message::new("Rivers that join other water may no longer meet it: looking at them all does not fit in one edit. Look at their ends, or change the water in smaller steps.")
        });
        return unseen.into_iter().collect();
    };
    vec![off_its_water(object, more)]
}

/// That `object` and `more` rivers beside it no longer meet the water they join.
fn off_its_water(object: &fantasymapcraft_doc::Object, more: u64) -> Message {
    let said = if more == 0 {
        Message::new(
            "{name} ({id}) no longer meets the water it joins: following it does not fit in one edit. Give its end again with river.edit, or change the water in smaller steps.",
        )
    } else {
        Message::new("{name} ({id}) and {more} other rivers no longer meet the water they join: following them does not fit in one edit. Give their ends again with river.edit, or change the water in smaller steps.")
            .with("more", more.to_string())
    };
    said.with("name", lit(crate::object::resolved_name(object).into_owned())).with("id", lit(object.id().raw().to_string()))
}

/// How much of the step's work the rivers may take: the rest is the houses' and the fills'.
const SHARE: u64 = 2;

/// What planning `line` on `map` is charged: what it joins, read whole.
fn reading(map: &Map, line: &Line) -> u64 {
    let of = |id| match map.object(id).map(|o| o.payload()) {
        Some(Payload::Painted { painted, .. }) => painted.outline.vertex_count(),
        Some(Payload::Line(l)) => l.steps.len().saturating_mul(256),
        _ => 0,
    };
    u64::try_from(line.joined().map(of).fold(1usize, usize::saturating_add)).unwrap_or(u64::MAX).saturating_mul(4)
}

/// The rivers of `graph`, each with the rivers of it that it joins, so that each comes after everything it joins; with each its own round, those
/// it joins that flow into it in turn (itself among them, where it joins itself). What comes first of two that do not hang on each other is
/// theirs by id, which changes nothing. Linear in the rivers and their joins (Kosaraju's two walks).
fn in_order(graph: &BTreeMap<ObjectId, Vec<ObjectId>>) -> Vec<(ObjectId, Vec<ObjectId>)> {
    // Depth first, each noted as it is left: with what it joins behind it.
    let (mut left, mut seen) = (Vec::with_capacity(graph.len()), BTreeSet::new());
    for &start in graph.keys() {
        if !seen.insert(start) {
            continue;
        }
        let mut stack = vec![(start, 0)];
        while let Some((id, at)) = stack.pop() {
            match graph.get(&id).and_then(|joins| joins.get(at)) {
                Some(&next) => {
                    stack.push((id, at + 1));
                    if seen.insert(next) {
                        stack.push((next, 0));
                    }
                }
                None => left.push(id),
            }
        }
    }
    // Then from the last left, against the joins: what is reached and in no round before is one round.
    let mut joined_by: BTreeMap<ObjectId, Vec<ObjectId>> = BTreeMap::new();
    for (&id, joins) in graph {
        for &other in joins {
            joined_by.entry(other).or_default().push(id);
        }
    }
    let mut round_of: BTreeMap<ObjectId, usize> = BTreeMap::new();
    for (n, &start) in left.iter().rev().enumerate() {
        let mut next = vec![start];
        while let Some(id) = next.pop() {
            if round_of.contains_key(&id) {
                continue;
            }
            round_of.insert(id, n);
            next.extend(joined_by.get(&id).into_iter().flatten().copied());
        }
    }
    let mut out: Vec<(usize, ObjectId)> = round_of.iter().map(|(&id, &n)| (n, id)).collect();
    // The rounds were found with what joins first: turned about, each river comes after what it joins.
    out.sort_by_key(|&(n, id)| (std::cmp::Reverse(n), id));
    let looped = |id: ObjectId| {
        let own = round_of.get(&id);
        graph.get(&id).into_iter().flatten().copied().filter(|other| round_of.get(other) == own).collect()
    };
    out.into_iter().map(|(_, id)| (id, looped(id))).collect()
}

/// What [`due`] found of the rivers and roads an edit may move.
struct Found {
    /// Those whose joined water the edit itself changed, or took away.
    direct: BTreeSet<ObjectId>,
    /// Them and those that join them in turn, as [`in_order`] gives them; roads, which nothing here follows, first.
    order: Vec<(ObjectId, Vec<ObjectId>)>,
}

/// What an edit of `before` into `after` may move of `lines`, each look at an object, a join or a changed shape charged before it is taken: a
/// chain of rivers costs its length, however long, for who joins whom is listed once.
fn found(before: &Map, after: &Map, lines: &BTreeMap<ObjectId, &Line>, work: &mut Work) -> Result<Found, OverBudget> {
    let count = |n: usize| u64::try_from(n).unwrap_or(u64::MAX);
    work.charge(count(after.objects().len()))?;
    work.charge(before.objects().changed_cost(after.objects()))?;
    let mut scanned = 0;
    let changed = before.objects().changed_ids_counting(after.objects(), &mut scanned);
    // Who joins each object, and whether the edit changed it: `None`, not yet looked at.
    let mut joined_by: BTreeMap<ObjectId, Vec<ObjectId>> = BTreeMap::new();
    let mut reshaped: BTreeMap<ObjectId, bool> = BTreeMap::new();
    let mut direct = BTreeSet::new();
    for (&id, line) in lines {
        let rivers = line.bridges.iter().flat_map(|b| b.over.iter().map(|b| b.river));
        for target in line.joined().chain(rivers) {
            work.charge(1)?;
            if changed.contains(&target) && after.object(target).is_none() {
                direct.insert(id);
            }
        }
        for target in line.joined().filter(|_| is_river(line)) {
            joined_by.entry(target).or_default().push(id);
            if !changed.contains(&target) {
                continue;
            }
            let other = match reshaped.get(&target) {
                Some(&known) => known,
                None => {
                    let shapes = [before, after].map(|m| m.object(target).map(|o| o.payload()));
                    work.charge(
                        shapes.iter().flatten().map(|p| if let Payload::Painted { painted, .. } = p { count(painted.outline.vertex_count()) } else { 1 }).sum(),
                    )?;
                    let other = matches!(shapes, [Some(a), Some(b)] if a != b && !same_course(a, b));
                    reshaped.insert(target, other);
                    other
                }
            };
            if other {
                direct.insert(id);
            }
        }
    }
    // Those that join them, and so on: each once, by the list of who joins whom.
    let of = |id: &ObjectId| lines.get(id).filter(|l| is_river(l));
    let mut all: BTreeSet<ObjectId> = direct.iter().filter(|id| of(id).is_some()).copied().collect();
    let mut next: Vec<ObjectId> = all.iter().copied().collect();
    while let Some(id) = next.pop() {
        for &other in joined_by.get(&id).into_iter().flatten() {
            work.charge(1)?;
            if all.insert(other) {
                next.push(other);
            }
        }
    }
    work.charge(count(all.len()).saturating_mul(8))?;
    let graph = all.iter().map(|id| (*id, of(id).into_iter().flat_map(|l| l.joined()).filter(|o| all.contains(o)).collect())).collect();
    let mut order: Vec<(ObjectId, Vec<ObjectId>)> = direct.iter().filter(|id| of(id).is_none()).map(|id| (*id, Vec::new())).collect();
    order.extend(in_order(&graph));
    Ok(Found { direct, order })
}

/// The candidates of the edit of `before` into `after`: the lines with an end, or a bridge's river, that is gone, the rivers whose joined water it
/// changed, and those that join them in turn, each after everything it joins. A street with houses of its own is none: its joins are left.
///
/// A candidate names itself upstream, first ([`owns`]), then the rivers of its own round that it joins, which it does not follow. One due only when a
/// river before it moved is asked then ([`asked`]). What the work does not suffice for is one `stale` candidate, last, which names those left as they
/// were upstream, and says so if any of them was due and is no longer where it should be ([`left_undone`]). Where not even who is due could be looked up,
/// it names the first river twice ([`unseen`]).
pub(crate) fn due(before: &Map, after: &Map, work: &mut Work) -> Vec<Candidate> {
    let lines: BTreeMap<ObjectId, &Line> = after
        .objects()
        .iter()
        .filter_map(|o| match o.payload() {
            Payload::Line(l) if l.houses.is_none() && (l.joined().next().is_some() || l.bridges.as_ref().is_some_and(|b| !b.over.is_empty())) => {
                Some((o.id(), l))
            }
            _ => None,
        })
        .collect();
    let Some(&first) = lines.keys().next() else { return Vec::new() };
    let candidate = |id: ObjectId, more: Vec<ObjectId>, direct: bool, stale: bool| Candidate {
        id,
        direct,
        upstream: std::iter::once(id).chain(more).collect(),
        cycle: None,
        locked: false,
        overflow: false,
        dirty: None,
        stale,
        later: !direct,
    };
    let mut own = Work::new(work.remaining() / SHARE);
    let found = found(before, after, &lines, &mut own);
    let (Ok(()), Ok(Found { direct, order })) = (work.charge(own.used()), found) else { return vec![candidate(first, vec![first], true, true)] };
    // As many as fit are planned, those due for certain paid for here.
    let mut room = Work::new(work.remaining() / SHARE);
    let mut out = Vec::with_capacity(order.len());
    let mut order = order.into_iter();
    while let Some((id, round)) = order.next() {
        let now = direct.contains(&id);
        let cost = lines.get(&id).map_or(0, |l| reading(after, l));
        if room.charge(cost).is_err() || now && work.charge(cost).is_err() {
            let left: Vec<ObjectId> = std::iter::once(id).chain(order.map(|(id, _)| id)).collect();
            let certain = left.iter().any(|id| direct.contains(id));
            out.push(candidate(id, left, certain, true));
            break;
        }
        out.push(candidate(id, round, now, false));
    }
    out
}

/// Whether candidate `c`, due only perhaps, is: a river it joins, or one of those it stands for joins, was moved since before the edit.
pub(crate) fn asked(at: &PlanAt<'_>, c: &Candidate) -> bool {
    let moved = |id| river_line(at.map, id).map(|l| &l.steps) != river_line(at.before, id).map(|l| &l.steps);
    let lines = if c.stale { c.upstream.as_slice() } else { std::slice::from_ref(&c.id) };
    lines.iter().filter_map(|&id| river_line(at.map, id)).any(|l| l.joined().any(moved))
}

/// The line candidate `c` names, as what it joins now is; what is left when `c` stands for what does not fit.
pub(crate) fn plan(at: &PlanAt<'_>, c: &Candidate, work: &mut Work) -> Planned {
    let quiet = |notices| Planned::Adapted(Adapted { patches: Vec::new(), ids: 0, shape_changed: false, report: Value::Null, notices });
    let Some(object) = at.map.object(c.id) else { return quiet(Vec::new()) };
    let Payload::Line(was) = object.payload() else { return quiet(Vec::new()) };
    let name = crate::object::resolved_name(object).into_owned();
    let raw = c.id.raw().to_string();
    if c.stale {
        // Looked up in vain: any of the map's may be among them.
        return quiet(if unseen(c) { left_undone(at.map, rivers(at.map).map(|(id, _)| id)) } else { left_undone(at.map, c.upstream.iter().copied()) });
    }
    if crate::symbol::check_unlocked(at.map, c.id).is_err() {
        return quiet(vec![
            Message::new("{name} ({id}) is locked, so it stays as it was, though what it joins changed.").with("name", lit(name)).with("id", lit(raw)),
        ]);
    }
    let gone = |id: ObjectId| at.map.object(id).is_none();
    let mut line = was.clone();
    let mut freed = Vec::new();
    for end in &mut line.ends {
        if let Some(id) = end.object().filter(|id| gone(*id)) {
            freed.push(id.raw());
            *end = LineEnd::Free;
        }
    }
    if let Some(bridges) = line.bridges.take() {
        let over: Vec<_> = bridges.over.iter().filter(|b| !gone(b.river)).copied().collect();
        line.bridges = (bridges.size.is_some() || !over.is_empty()).then_some(RoadBridges { over, ..bridges });
    }
    let mut notices = Vec::new();
    if is_river(&line) {
        // One due for certain was paid for as it was found.
        if c.later && work.charge(reading(at.map, &line)).is_err() {
            // Whether it is where it should be is looked at all the same: those asked for together read no more than [`due`] had room for.
            return quiet(if undone(at.map, was) { vec![off_its_water(object, 0)] } else { Vec::new() });
        }
        let round = c.upstream.get(1..).unwrap_or_default();
        for side in [0, 1] {
            // An end that makes a round of rivers has nothing to follow: it stays where it is.
            if line.ends.get(side).and_then(LineEnd::object).is_some_and(|to| round.contains(&to)) {
                continue;
            }
            let ended = let_in(at.map, &line, side).and_then(|steps| match steps {
                Some(steps) => crate::line::checked(at.map, Line { steps, ..line.clone() }).map(Some),
                None => Ok(None),
            });
            match ended {
                Ok(Some(moved)) => line = moved,
                Ok(None) => {}
                Err(e) => notices.push(
                    Message::new("{name} ({id}) no longer reaches what it joins, and stays as it was: {reason}")
                        .with("name", lit(name.clone()))
                        .with("id", lit(raw.clone()))
                        .with("reason", lit(Explain::message(&e).english())),
                ),
            }
        }
    }
    if line == *was {
        return quiet(notices);
    }
    let shape_changed = line.steps != was.steps;
    let report = json!({ "line": c.id.raw(), "freed": freed, "let_in": shape_changed });
    let content = ObjectContent { payload: Payload::Line(line), ..object.content().clone() };
    Planned::Adapted(Adapted { patches: vec![Patch::ObjectReplace { id: c.id, content }], ids: 0, shape_changed, report, notices })
}

/// What a preview binds of the lines that follow what they join on `map`: nothing when there are none.
pub(crate) fn bind(map: &Map, h: &mut fantasymapcraft_base::blake3::Hasher) {
    for o in map.objects().iter() {
        let Payload::Line(l) = o.payload() else { continue };
        if !is_river(l) || l.joined().next().is_none() {
            continue;
        }
        for id in l.joined().chain([o.id()]) {
            h.update(&id.raw().to_le_bytes());
            match map.object(id).map(|o| o.payload()) {
                Some(Payload::Painted { painted, .. }) => {
                    let b = painted.outline.bounds();
                    h.update(format!("{b:?} {}", painted.outline.vertex_count()).as_bytes());
                }
                Some(p) => _ = h.update(format!("{p:?}").as_bytes()),
                None => {}
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use fantasymapcraft_base::Seed;
    use fantasymapcraft_doc::{Bookkeeping, CoreKind, LineSide, MapKind, MapMeta, RiverPreset};

    fn id(n: u64) -> ObjectId {
        ObjectId::from_raw(n).unwrap()
    }

    /// Each river comes after everything it joins, whatever their ids; those that join each other in a round are together, each with those of
    /// its round it joins; and what hangs on a round comes after it.
    #[test]
    fn rivers_come_after_what_they_join_and_a_round_is_told() {
        // 9 is joined by 7; 7 by 2 and 1; 1 joins 2 as well.
        let graph = BTreeMap::from([(id(1), vec![id(7), id(2)]), (id(2), vec![id(7)]), (id(7), vec![id(9)]), (id(9), vec![])]);
        let order: Vec<u64> = in_order(&graph).iter().map(|(i, _)| i.raw()).collect();
        assert_eq!(order, [9, 7, 2, 1]);
        // 3, 4 and 5 go round, 6 joins itself, and 1 joins 4 and 6.
        let graph = BTreeMap::from([(id(1), vec![id(4), id(6)]), (id(3), vec![id(4)]), (id(4), vec![id(5)]), (id(5), vec![id(3)]), (id(6), vec![id(6)])]);
        let order = in_order(&graph);
        let of = |n: u64| order.iter().position(|(i, _)| *i == id(n)).unwrap();
        assert!(of(1) == 4 && order[of(3)].1 == [id(4)] && order[of(4)].1 == [id(5)] && order[of(5)].1 == [id(3)], "{order:?}");
        assert!(order[of(6)].1 == [id(6)] && order[of(1)].1.is_empty(), "{order:?}");
    }

    /// `n` short rivers beside each other, each joining the one before it, or with `star` all the first; and the map with the first bent.
    fn rivers_of(n: usize, star: bool) -> (Map, Map, Vec<ObjectId>) {
        let mut bk = Bookkeeping::default();
        let m = 2048 * 1024;
        let meta = MapMeta {
            id: fantasymapcraft_base::MapId::from_bytes([7; 16]),
            kind: MapKind::World,
            title: "Rivers".into(),
            extent: fantasymapcraft_geom::GridRect::new(GridPoint::new(-m, -m), GridPoint::new(m, m)),
            seed: Seed(1),
            grid: None,
            min_feature_mu: 0.5,
            limits: Default::default(),
        };
        let mut map = Map::new(meta, &mut bk).unwrap();
        let preset =
            RiverPreset { amplitude_mu: 0.0, wavelength_mu: 20.0, mouth_width_mu: 1.0, taper: -1.0, jaggedness: 0.0, irregularity: 0.0, bank_mu: None };
        let mut ids: Vec<ObjectId> = Vec::new();
        for i in 0..n {
            let x = (i % 1000) as i64 * 1024;
            let to = if star { ids.first() } else { ids.last() };
            let line = Line {
                shape: LineShape::River { preset, mouth: LineSide::Last, recipe_version: 3 },
                steps: vec![GridPoint::new(x, 0), GridPoint::new(x, 8192)],
                seed: Seed(1),
                ends: [LineEnd::Free, to.map_or(LineEnd::Free, |id| LineEnd::Joins(*id))],
                junctions: Vec::new(),
                houses: None,
                bridges: None,
            };
            let (next, id) = map.with_new_object(CoreKind::WorldWater, None, ObjectContent::new("River", Payload::Line(line)), &mut bk).unwrap();
            map = next;
            ids.push(id);
        }
        let mut content = map.object(ids[0]).unwrap().content().clone();
        let Payload::Line(l) = &mut content.payload else { return (map.clone(), map, ids) };
        l.steps[0].x += 512;
        let after = map.with_object(ids[0], content, &mut bk).unwrap();
        (map, after, ids)
    }

    /// Finding who follows costs as much as there are rivers, not their square, however long the chain they make; what does not fit is one
    /// candidate that says so, and with next to nothing to spend there is still one.
    #[test]
    fn finding_what_follows_is_paid_for_and_linear_and_what_does_not_fit_is_told() {
        let used = |n: usize| {
            let (before, after, ids) = rivers_of(n, false);
            let mut work = Work::new(WORK_ALLOWANCE);
            let out = due(&before, &after, &mut work);
            let last = out.last().unwrap();
            assert!(out[0].id == ids[1] && out[0].direct && out[1].later, "the one that joins it, then those after it");
            assert!(last.stale && last.later && !last.direct && last.upstream.len() + out.len() == n + 1, "the rest is asked for once");
            work.used()
        };
        let (short, long) = (used(1500), used(3000));
        assert!(long < short * 5 / 2 && long < WORK_ALLOWANCE / 8, "{short} for 1,500 and {long} for 3,000");

        let (before, after, _) = rivers_of(1500, true);
        for (allowance, some) in [(WORK_ALLOWANCE, true), (20, false)] {
            let mut work = Work::new(allowance);
            let out = due(&before, &after, &mut work);
            let told: Vec<_> = out.iter().filter(|c| c.stale).collect();
            assert!(told.len() == 1 && told[0].direct && (out.len() > 1) == some, "{} candidates", out.len());
            let cancel = fantasymapcraft_derive::CancelToken::new();
            let at = PlanAt { instances: None, map: &after, before: &before, packs: &[], cancel: &cancel };
            let Planned::Adapted(said) = plan(&at, told[0], &mut work) else { panic!("told, not switched off") };
            assert!(said.patches.is_empty() && said.notices.len() == 1 && said.notices[0].english().contains("does not fit"), "{:?}", said.notices);
        }
    }
}
