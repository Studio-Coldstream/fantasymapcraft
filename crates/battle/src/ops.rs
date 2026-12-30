//! The operations on a wall plan (HP-10 §2's commands, as pure functions). Each takes the plan and returns a
//! new one with a [`Report`], or a refusal and no change; undo is the plan it was given.

use std::collections::BTreeSet;

use fantasymapcraft_base::Limits;
use fantasymapcraft_geom::{BoolOp, BooleanBudget, GridPoint, MultiPolygon, Polygon, Ring};

use crate::BattleError;
use crate::grid::{Meet, checked, cross, length, meet, ring_segments, side_in, twice_area};
use crate::plan::{
    Editor, MAX_OPENINGS, Opening, OpeningId, OpeningKind, OpeningState, Piece, Plan, Report, Room, RoomId, Said, Side, Style, Wall, WallId, Work,
};

/// The most points a room's outline or a line may have: its self-crossing check compares every pair of sides.
pub const MAX_POINTS: usize = 1024;

/// A changed plan and what changed.
pub type Done = (Plan, Report);

/// The ends of an operation: walls tidied and joined, rooms that came apart renumbered, openings carried, and
/// the plan's invariants checked. A room the operation did not set out to remove that no longer has ground (its
/// walls rounded onto each other on the grid) refuses it ([`BattleError::Collapses`]): an operation never
/// reports success with a room missing, its own new ones included.
pub(crate) fn finish(ed: Editor, before: &Plan) -> Result<Done, BattleError> {
    finish_checked(ed, before, |_| Ok(()))
}

/// [`finish`], with `check` run on the plan once its rooms are numbered.
fn finish_checked(mut ed: Editor, before: &Plan, check: impl FnOnce(&mut Editor) -> Result<(), BattleError>) -> Result<Done, BattleError> {
    ed.tidy()?;
    ed.renumber()?;
    ed.work.charge(ed.rep.rooms_gone.len() + ed.rep.rooms_new.len())?;
    let lost = ed.rep.rooms_gone.iter().chain(&ed.rep.rooms_new).find(|r| !ed.plan.rooms.contains_key(r) && !ed.may_go.contains(r));
    if let Some(r) = lost {
        return Err(BattleError::Collapses { room: r.0 });
    }
    check(&mut ed)?;
    ed.settle_openings(before)?;
    ed.plan.check_within(&mut ed.work)?;
    ed.plan.wall_drawings.retain(|id, _| ed.plan.walls.contains_key(id));
    ed.plan.room_drawings.retain(|id, _| ed.plan.rooms.contains_key(id));
    let mut rep = ed.rep;
    rep.split.sort_unstable();
    rep.joined.sort_unstable();
    Ok((ed.plan, rep))
}

/// `points` checked as a simple closed outline, counter-clockwise.
pub(crate) fn outline(points: &[GridPoint], work: &mut Work) -> Result<Vec<GridPoint>, BattleError> {
    if points.len() > MAX_POINTS {
        return Err(BattleError::TooManyPoints { max: MAX_POINTS });
    }
    // Dropping corners rescans the ring once per corner dropped; then every pair of sides is compared.
    work.charge(points.len().saturating_mul(points.len()).saturating_mul(2))?;
    let mut ring: Vec<GridPoint> = Vec::with_capacity(points.len());
    for &p in points {
        let p = checked(p)?;
        if ring.last() != Some(&p) {
            ring.push(p);
        }
    }
    while ring.len() > 1 && ring.first() == ring.last() {
        ring.pop();
    }
    // Drop corners in line with their neighbours, and spikes.
    let mut changed = true;
    while changed && ring.len() >= 3 {
        changed = false;
        for i in 0..ring.len() {
            let n = ring.len();
            let (Some(&p), Some(&q), Some(&r)) = (ring.get((i + n - 1) % n), ring.get(i), ring.get((i + 1) % n)) else { continue };
            if cross(p, q, r) == 0 {
                ring.remove(i);
                changed = true;
                break;
            }
        }
    }
    if ring.len() < 3 || twice_area(&ring) == 0 {
        return Err(BattleError::TooFewPoints);
    }
    let segs = ring_segments(&ring);
    for (i, &(a, b)) in segs.iter().enumerate() {
        for (j, &(c, d)) in segs.iter().enumerate().skip(i + 1) {
            // Neighbours share one end and, with corners in line dropped, meet nowhere else.
            let next = j == i + 1 || (i == 0 && j == segs.len() - 1);
            let touch = !next && (a == c || a == d || b == c || b == d || meet(a, b, c, d) != Meet::Apart);
            if touch {
                return Err(BattleError::NotSimple);
            }
        }
    }
    if twice_area(&ring) < 0 {
        ring.reverse();
    }
    Ok(ring)
}

/// `points` as a line: checked, repeated points dropped.
fn line(points: &[GridPoint], work: &mut Work) -> Result<Vec<GridPoint>, BattleError> {
    if points.len() > MAX_POINTS {
        return Err(BattleError::TooManyPoints { max: MAX_POINTS });
    }
    work.charge(points.len())?;
    let mut out: Vec<GridPoint> = Vec::with_capacity(points.len());
    for &p in points {
        let p = checked(p)?;
        if out.last() != Some(&p) {
            out.push(p);
        }
    }
    if out.len() < 2 {
        return Err(BattleError::TooFewPoints);
    }
    Ok(out)
}

/// Draws a room with walls of `style` round `points` (either way round; HP-10 rule 3.2: where it meets a room,
/// they share the wall there). Refused if it would cover another room's ground.
pub fn draw_room(plan: &Plan, points: &[GridPoint], style: Style, floor: u32) -> Result<(Plan, Report, RoomId), BattleError> {
    let mut work = Work::new();
    let ring = outline(points, &mut work)?;
    let limits = Limits::default();
    let shape = MultiPolygon::new([Polygon::new(Ring::new(ring.iter().copied(), &limits)?, [])]);
    let all = plan.all_rooms_within(&mut work)?;
    // The overlap test, by `geom`'s boolean (which keeps a budget of its own besides): charged by the corners
    // it compares.
    work.charge(ring.len().saturating_mul(1 + all.rings().map(|r| r.points().len()).sum::<usize>()))?;
    if !all.is_empty() && fantasymapcraft_geom::boolean(&shape, &all, BoolOp::Intersection, &limits, &BooleanBudget::default())?.twice_area() > 0 {
        return Err(BattleError::Overlap);
    }
    let mut ed = Editor::with_work(plan, work)?;
    let room = RoomId(crate::plan::take(&mut ed.plan.next_room, "rooms")?);
    ed.plan.rooms.insert(room, Room { floor });
    ed.rep.rooms_new.push(room);
    let pieces = ring_segments(&ring).into_iter().map(|(a, b)| Piece::new(a, b, style, Some(room), None, false)).collect();
    ed.insert(pieces)?;
    let (plan, rep) = finish(ed, plan).map_err(|e| if e == BattleError::Folds { BattleError::Overlap } else { e })?;
    Ok((plan, rep, room))
}

/// Draws a freestanding wall along `points`. It splits no room (decision D-f): rooms keep their ground on both
/// sides of it, and it stays when a room beside it goes.
pub fn draw_wall(plan: &Plan, points: &[GridPoint], style: Style) -> Result<Done, BattleError> {
    draw_wall_as(plan, points, style, true)
}

/// [`draw_wall`], blocking sight, light and movement or not (a low wall, a railing).
pub fn draw_wall_as(plan: &Plan, points: &[GridPoint], style: Style, blocks: bool) -> Result<Done, BattleError> {
    let mut work = Work::new();
    let pts = line(points, &mut work)?;
    let mut ed = Editor::with_work(plan, work)?;
    let pieces = pts.windows(2).filter_map(|w| Some(Piece { blocks, ..Piece::new(*w.first()?, *w.get(1)?, style, None, None, true) })).collect();
    ed.insert(pieces)?;
    finish(ed, plan)
}

/// Joins room `b` into room `a` (HP-10 rule 3.6): the walls between them go, with their openings (said); the
/// others stay with their ids. The joined room keeps the lower id. Freestanding walls between them stay, free.
/// Its floor is `floor` when given, else that of the room with more ground, `a`'s on a tie
/// ([`Report::floor_from`] names which).
pub fn merge(plan: &Plan, a: RoomId, b: RoomId, floor: Option<u32>) -> Result<Done, BattleError> {
    for r in [a, b] {
        if !plan.rooms.contains_key(&r) {
            return Err(BattleError::Missing { what: "room", id: r.0 });
        }
    }
    let mut work = Work::new();
    work.charge(2 * plan.walls.len())?;
    if a == b || !plan.walls.values().any(|w| (w.left == Some(a) && w.right == Some(b)) || (w.left == Some(b) && w.right == Some(a))) {
        return Err(BattleError::NotAdjacent);
    }
    let (keep, gone) = (a.min(b), a.max(b));
    let (floor, from) = match floor {
        Some(f) => (f, None),
        None => {
            let cycles = plan.cycles_within(&mut work)?;
            let ground = |r: RoomId| crate::plan::region(&cycles, r).map(|g| g.twice_area());
            let from = if ground(b)? > ground(a)? { b } else { a };
            (plan.rooms.get(&from).map_or(0, |r| r.floor), Some(from))
        }
    };
    let mut ed = Editor::with_work(plan, work)?;
    ed.may_go.insert(gone);
    if let Some(r) = ed.plan.rooms.get_mut(&keep) {
        r.floor = floor;
    }
    let drawing = from.and_then(|r| plan.room_drawings.get(&r)).cloned();
    ed.plan.room_drawings.remove(&keep);
    if let Some(item) = drawing {
        ed.plan.room_drawings.insert(keep, item);
    }
    ed.rep.floor_from = from;
    for w in ed.plan.walls.values_mut() {
        for side in [&mut w.left, &mut w.right] {
            if *side == Some(gone) {
                *side = Some(keep);
            }
        }
    }
    finish(ed, plan)
}

/// The walls of the room `room` after drawing the temporary line or outline `pieces` and labelling them by
/// `label`: `label(wall, left side)` gives the new room on that side, or `None` to leave it.
fn relabel(
    plan: &Plan,
    room: RoomId,
    pieces: Vec<Piece>,
    work: Work,
    label: impl Fn(&[(GridPoint, GridPoint)], &[(GridPoint, GridPoint)], &Wall, bool, bool) -> Option<Option<RoomId>>,
) -> Result<Editor, BattleError> {
    if !plan.rooms.contains_key(&room) {
        return Err(BattleError::Missing { what: "room", id: room.0 });
    }
    let mut ed = Editor::with_work(plan, work)?;
    ed.insert(pieces)?;
    ed.work.charge(2 * ed.plan.walls.len() + ed.temp.len())?;
    // The room's boundary and the drawn line, as they now lie (crossings snapped).
    let bound: Vec<(GridPoint, GridPoint)> = ed.plan.walls.values().filter(|w| (w.left == Some(room)) != (w.right == Some(room))).map(|w| (w.a, w.b)).collect();
    let drawn: Vec<(GridPoint, GridPoint)> = ed.temp.iter().filter_map(|id| ed.plan.walls.get(id)).map(|w| (w.a, w.b)).collect();
    let mut changed = false;
    let ids: Vec<WallId> = ed.plan.walls.keys().copied().collect();
    // Each side of each wall is tested against the room's outline and the drawn line.
    ed.work.charge(ids.len().saturating_mul(2 * (bound.len() + drawn.len())))?;
    for id in ids {
        let temp = ed.temp.contains(&id);
        let Some(w) = ed.plan.walls.get(&id).copied() else { continue };
        let (l, r) = (label(&bound, &drawn, &w, temp, true), label(&bound, &drawn, &w, temp, false));
        if let Some(w) = ed.plan.walls.get_mut(&id) {
            if let Some(l) = l {
                changed |= w.left != l;
                w.left = l;
            }
            if let Some(r) = r {
                changed |= w.right != r;
                w.right = r;
            }
        }
    }
    if !changed {
        return Err(BattleError::Unchanged);
    }
    Ok(ed)
}

/// Cuts the shape `points` out of room `room` (HP-10 rule 3.7): new walls of `style` along the cut, with new
/// ids; walls inside the shape go, with their openings (said); walls the cut crosses are split there. A room
/// cut into pieces keeps its id on the largest (decision on edge case 6, proposal), the others are new rooms.
pub fn cut(plan: &Plan, room: RoomId, points: &[GridPoint], style: Style) -> Result<Done, BattleError> {
    let mut work = Work::new();
    let ring = outline(points, &mut work)?;
    // What the shape as drawn leaves of the room, decided exactly ([`crate::exact`]: no crossing rounded). Only a
    // shape that leaves nothing may remove the room; else every part the cut leaves must keep some of that ground,
    // or the remainder was lost to snapping and the cut is refused (`Collapses`).
    if !plan.rooms.contains_key(&room) {
        return Err(BattleError::Missing { what: "room", id: room.0 });
    }
    let ground = crate::plan::region(&plan.cycles_within(&mut work)?, room)?;
    let ground_rings: Vec<&[GridPoint]> = ground.rings().map(|r| r.points()).collect();
    let whole = !crate::exact::has_area(std::slice::from_ref(&ground_rings), &[vec![&ring[..]]], &mut work)?;
    let pieces = ring_segments(&ring).into_iter().map(|(a, b)| Piece { temp: true, ..Piece::new(a, b, style, None, None, false) }).collect();
    let mut ed = relabel(plan, room, pieces, work, |bound, drawn, w, temp, left| {
        let label = if left { w.left } else { w.right };
        if label == Some(room) && side_in(drawn, w.a, w.b, left) {
            Some(None)
        } else if temp && label.is_none() && side_in(bound, w.a, w.b, left) && !side_in(drawn, w.a, w.b, left) {
            Some(Some(room))
        } else {
            None
        }
    })?;
    // A cut over the whole room removes it, as asked.
    if whole {
        ed.may_go.insert(room);
        return finish(ed, plan);
    }
    finish_checked(ed, plan, |ed| {
        let cycles = ed.plan.cycles_within(&mut ed.work)?;
        let parts: Vec<RoomId> = std::iter::once(room).chain(ed.rep.rooms_new.iter().copied()).collect();
        for part in parts {
            let mine = crate::plan::region(&cycles, part)?;
            let mine: Vec<&[GridPoint]> = mine.rings().map(|r| r.points()).collect();
            if mine.is_empty() || !crate::exact::has_area(&[mine, ground_rings.clone()], &[vec![&ring[..]]], &mut ed.work)? {
                return Err(BattleError::Collapses { room: room.0 });
            }
        }
        Ok(())
    })
}

/// Splits room `room` in two along the line `points` (HP-10 §2): new walls of `style` where the line crosses
/// the room; the part with more ground keeps the id. Refused with [`BattleError::Unchanged`] when the line
/// does not divide the room.
pub fn split(plan: &Plan, room: RoomId, points: &[GridPoint], style: Style) -> Result<Done, BattleError> {
    let mut work = Work::new();
    let pts = line(points, &mut work)?;
    let pieces = pts.windows(2).filter_map(|w| Some(Piece { temp: true, ..Piece::new(*w.first()?, *w.get(1)?, style, None, None, false) })).collect();
    let mut ed = relabel(plan, room, pieces, work, |bound, _, w, temp, left| {
        let label = if left { w.left } else { w.right };
        (temp && label.is_none() && side_in(bound, w.a, w.b, left)).then_some(Some(room))
    })?;
    // The line's walls inside the room have the room on both sides: number its parts before they are tidied.
    let rooms_before = ed.plan.rooms.len();
    ed.renumber()?;
    if ed.plan.rooms.len() == rooms_before {
        return Err(BattleError::Unchanged);
    }
    finish(ed, plan)
}

/// Moves the corner at `from` to `to`, with every wall that ends there (each keeps its id and style; HP-10
/// rule 3.3). Refused when a room would fold over itself or another.
pub fn move_vertex(plan: &Plan, from: GridPoint, to: GridPoint) -> Result<Done, BattleError> {
    let to = checked(to)?;
    let mut work = Work::new();
    work.charge(plan.walls.len())?;
    let ids: Vec<WallId> = plan.walls.iter().filter(|(_, w)| w.a == from || w.b == from).map(|(&id, _)| id).collect();
    if ids.is_empty() || from == to {
        return Err(BattleError::Unchanged);
    }
    let mut ed = Editor::with_work(plan, work)?;
    let mut pieces = Vec::new();
    for id in ids {
        if let Some(mut p) = ed.lift(id) {
            if p.a == from {
                p.a = to;
            }
            if p.b == from {
                p.b = to;
            }
            // Moved by hand: the wall's line is now the one it lies along.
            p.support = (p.a, p.b);
            ed.turned.insert(id, p.support);
            ed.rep.moved.push(id);
            pieces.push(p);
        }
    }
    ed.insert(pieces)?;
    finish(ed, plan)
}

/// Gives wall `wall` the style `style` ([`change_wall`]).
pub fn restyle(plan: &Plan, wall: WallId, style: Style) -> Result<Done, BattleError> {
    change_wall(plan, wall, Some(style), None)
}

/// Gives wall `wall` the style `style` and makes it block or not, each kept as it is when `None`. Walls in line beside
/// it that are then alike, with the same rooms, join it (the lower id stays). A style that is given takes the place of a
/// pack's drawing too. Refused when it changes nothing.
pub fn change_wall(plan: &Plan, wall: WallId, style: Option<Style>, blocks: Option<bool>) -> Result<Done, BattleError> {
    let mut ed = Editor::new(plan)?;
    let Some(w) = ed.plan.walls.get_mut(&wall) else { return Err(BattleError::Missing { what: "wall", id: wall.0 }) };
    let (old, blocked) = (w.style, w.blocks);
    w.style = style.unwrap_or(old);
    w.blocks = blocks.unwrap_or(blocked);
    let (restyled, reblocked) = (w.style != old, w.blocks != blocked);
    // One of ours was chosen: what a pack drew in its place goes.
    let undrawn = style.is_some() && ed.plan.wall_drawings.remove(&wall).is_some();
    if !restyled && !reblocked && !undrawn {
        return Err(BattleError::Unchanged);
    }
    if restyled || undrawn {
        ed.rep.restyled.push(wall);
    }
    finish(ed, plan)
}

/// [`change_rooms`] of one.
pub fn change_room(plan: &Plan, room: RoomId, floor: Option<u32>, style: Option<Style>) -> Result<Done, BattleError> {
    change_rooms(plan, &[room].into(), floor, style)
}

/// Gives `rooms` the floor `floor` and every wall round them, those they share with other rooms too, the style
/// `style`, each kept when `None`; one that is given takes the place of a pack's drawing too. Walls that are then alike join as in
/// [`change_wall`]. Refused when it changes nothing.
pub fn change_rooms(plan: &Plan, rooms: &BTreeSet<RoomId>, floor: Option<u32>, style: Option<Style>) -> Result<Done, BattleError> {
    let mut ed = Editor::new(plan)?;
    let mut refloored = false;
    for room in rooms {
        let Some(r) = ed.plan.rooms.get_mut(room) else { return Err(BattleError::Missing { what: "room", id: room.0 }) };
        if let Some(f) = floor {
            refloored |= std::mem::replace(&mut r.floor, f) != f;
            refloored |= ed.plan.room_drawings.remove(room).is_some();
        }
    }
    if let Some(style) = style {
        ed.work.charge(ed.plan.walls.len())?;
        let beside = |w: &Wall| [w.left, w.right].into_iter().flatten().any(|r| rooms.contains(&r));
        for (&id, w) in ed.plan.walls.iter_mut().filter(|(_, w)| beside(w)) {
            let undrawn = ed.plan.wall_drawings.remove(&id).is_some();
            if w.style != style || undrawn {
                w.style = style;
                ed.rep.restyled.push(id);
            }
        }
    }
    if !refloored && ed.rep.restyled.is_empty() {
        return Err(BattleError::Unchanged);
    }
    finish(ed, plan)
}

/// Places an opening `width` sub-cells wide on `wall`, `at` sub-cells from its start (decision D-a), moved
/// along the wall to fit (said); refused if the wall is shorter than it is wide.
pub fn place_opening(plan: &Plan, wall: WallId, at: i64, width: i64, kind: OpeningKind) -> Result<Done, BattleError> {
    let Some(w) = plan.walls.get(&wall) else { return Err(BattleError::Missing { what: "wall", id: wall.0 }) };
    let len = length(w.a, w.b);
    if width <= 0 || width > len {
        return Err(BattleError::TooWide { width, length: len });
    }
    if plan.openings.len() >= MAX_OPENINGS {
        return Err(BattleError::TooBig { what: "openings", max: MAX_OPENINGS });
    }
    let mut work = Work::new();
    work.charge(1 + plan.walls.len() + plan.rooms.len() + plan.openings.len())?;
    let mut out = plan.clone();
    let id = OpeningId(crate::plan::take(&mut out.next_opening, "openings")?);
    let fit = at.clamp(0, len - width);
    out.openings.insert(id, Opening { host: wall, at: fit, width, kind, state: OpeningState::default(), faces: None });
    let mut rep = Report { placed: Some(id), ..Report::default() };
    if fit != at {
        rep.said.push(Said::OpeningClamped { opening: id });
    }
    Ok((out, rep))
}

/// Slides opening `opening` along its wall to `at` sub-cells from the wall's start, stopped at the wall's ends
/// (said).
pub fn slide_opening(plan: &Plan, opening: OpeningId, at: i64) -> Result<Done, BattleError> {
    let mut work = Work::new();
    work.charge(1 + plan.walls.len() + plan.rooms.len() + plan.openings.len())?;
    let mut out = plan.clone();
    let Some(o) = out.openings.get_mut(&opening) else { return Err(BattleError::Missing { what: "opening", id: opening.0 }) };
    let Some(w) = plan.walls.get(&o.host) else { return Err(BattleError::Missing { what: "wall", id: o.host.0 }) };
    let fit = at.clamp(0, length(w.a, w.b) - o.width);
    o.at = fit;
    let mut rep = Report::default();
    if fit != at {
        rep.said.push(Said::OpeningClamped { opening });
    }
    Ok((out, rep))
}

/// Sets opening `opening` open, shut or locked.
pub fn set_opening_state(plan: &Plan, opening: OpeningId, state: OpeningState) -> Result<Done, BattleError> {
    Work::new().charge(1 + plan.walls.len() + plan.rooms.len() + plan.openings.len())?;
    let mut out = plan.clone();
    let Some(o) = out.openings.get_mut(&opening) else { return Err(BattleError::Missing { what: "opening", id: opening.0 }) };
    if o.state == state {
        return Err(BattleError::Unchanged);
    }
    o.state = state;
    Ok((out, Report::default()))
}

/// Makes opening `opening` another kind (a door a window, say), keeping its wall, place, width and state.
pub fn set_opening_kind(plan: &Plan, opening: OpeningId, kind: OpeningKind) -> Result<Done, BattleError> {
    Work::new().charge(1 + plan.walls.len() + plan.rooms.len() + plan.openings.len())?;
    let mut out = plan.clone();
    let Some(o) = out.openings.get_mut(&opening) else { return Err(BattleError::Missing { what: "opening", id: opening.0 }) };
    if o.kind == kind {
        return Err(BattleError::Unchanged);
    }
    o.kind = kind;
    Ok((out, Report::default()))
}

/// Turns opening `opening` to face `side` of its wall. One that faces there without having been told to is told now, so it stays so
/// whatever rooms come beside the wall.
pub fn face_opening(plan: &Plan, opening: OpeningId, side: Side) -> Result<Done, BattleError> {
    Work::new().charge(1 + plan.walls.len() + plan.rooms.len() + plan.openings.len())?;
    let mut out = plan.clone();
    let Some(o) = out.openings.get_mut(&opening) else { return Err(BattleError::Missing { what: "opening", id: opening.0 }) };
    if o.faces == Some(side) {
        return Err(BattleError::Unchanged);
    }
    o.faces = Some(side);
    Ok((out, Report::default()))
}

/// Deletes opening `opening`; its wall stays whole.
pub fn delete_opening(plan: &Plan, opening: OpeningId) -> Result<Done, BattleError> {
    Work::new().charge(1 + plan.walls.len() + plan.rooms.len() + plan.openings.len())?;
    let mut out = plan.clone();
    if out.openings.remove(&opening).is_none() {
        return Err(BattleError::Missing { what: "opening", id: opening.0 });
    }
    Ok((out, Report::default()))
}

/// Deletes the freestanding wall `wall`, with its openings (said; decision D-h). A wall beside a room is part of
/// that room's outline and is refused ([`BattleError::BoundsRoom`]): delete the room, or edit its outline.
pub fn delete_wall(plan: &Plan, wall: WallId) -> Result<Done, BattleError> {
    let Some(w) = plan.walls.get(&wall) else { return Err(BattleError::Missing { what: "wall", id: wall.0 }) };
    if let Some(room) = w.left.or(w.right) {
        return Err(BattleError::BoundsRoom { wall: wall.0, room: room.0 });
    }
    let mut ed = Editor::new(plan)?;
    ed.plan.walls.remove(&wall);
    ed.rep.removed.push(wall);
    finish(ed, plan)
}

/// [`delete_rooms`] of one.
pub fn delete_room(plan: &Plan, room: RoomId) -> Result<Done, BattleError> {
    delete_rooms(plan, &[room].into())
}

/// Deletes `rooms` (HP-10 edge case 8): walls that bound only them go, with their openings (said); a wall
/// one shares with another room stays, with its openings, and bounds that room alone.
pub fn delete_rooms(plan: &Plan, rooms: &BTreeSet<RoomId>) -> Result<Done, BattleError> {
    if let Some(room) = rooms.iter().find(|r| !plan.rooms.contains_key(r)) {
        return Err(BattleError::Missing { what: "room", id: room.0 });
    }
    let mut ed = Editor::new(plan)?;
    ed.may_go.extend(rooms);
    ed.work.charge(ed.plan.walls.len())?;
    for w in ed.plan.walls.values_mut() {
        for side in [&mut w.left, &mut w.right] {
            if side.is_some_and(|r| rooms.contains(&r)) {
                *side = None;
            }
        }
    }
    finish(ed, plan)
}
