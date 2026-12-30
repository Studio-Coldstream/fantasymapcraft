//! `battle.move_rooms`, `battle.copy_rooms` and `battle.resize_room` (D334): rooms of a Battle map carried whole, with their walls, doors
//! and windows, by `battle::carry`'s rules: each room keeps what it had, whatever it shared.
//!
//! **What stands in a room goes with it** unless `contents` is false: what of Props, Floors and Notes has its middle in the room, a
//! fill whose whole area lies in it (its walls counted in) with all its symbols, and freestanding walls and rooms inside it. What is locked stays, said. A copy
//! takes no room number along: a number names one room.
//!
//! **A copy** goes near by where it lies on no room, no symbol and no rock, on the page and in the cave the room is in, if it is in one;
//! where there is no such place within a few cells, beside the rooms where no other room is.
//!
//! **Where it goes** is rounded to the plan's sixteenths of a cell, and what stands in it goes exactly as far.

use std::collections::BTreeSet;

use fantasymapcraft_base::{Arg, Message, Mu, ObjectId, QUANTA_PER_MU};
use fantasymapcraft_battle::carry::{Carried, How, To, alone, carry, put};
use fantasymapcraft_battle::{BattleError, Plan, RoomId, SUB, stored};
use fantasymapcraft_doc::{CoreKind, LabelAnchor, Map, Payload, SurfaceKind, WallPlan};
use fantasymapcraft_engine::tool::{Area, Effects, ModeSet, Outcome, ParamLimits, ParamType, Params, Status, ToolSpec, parse_params};
use fantasymapcraft_engine::{Authority, Keys, ReadWriteSet, ToolError, Tx};
use fantasymapcraft_geom::{BoolOp, BooleanBudget, GridPoint, GridRect, MultiPolygon, boolean};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::line::Point;
use crate::object::{MAX_IDS, ids};
use crate::rooms::{Current, current, current_rooms, done, refused, store, sub_point, sub_quanta};
use fantasymapcraft_derive::{DeriveError, Work};

/// The most rooms one command carries.
pub const MAX_ROOMS: usize = 1024;
/// How many cells apart a copy is put from what it is of, and how many places are tried on each side.
const APART: i64 = 1;
/// How many cells farther, and along each side, a place that lies on nothing is looked for.
const FARTHER: i64 = 4;
const TRIES: i64 = 4;

pub const SPECS: &[ToolSpec] = &[
    ToolSpec {
        id: "battle.copy_rooms",
        title: "Copy rooms",
        summary: "Copies rooms of a Battle map with their floors, walls, doors and windows and, unless `contents` is false, what stands in them, in one undo step; `with` names other objects to copy along. The copy goes `offset` from them, or near them where it lies on nothing when that is left out (where no other room is, if there is no such place near). It may not cover another room's ground. A room's number is not copied; a fill's symbols are, as placed by hand.",
        beginner: "Make another room like one you have.",
        area: Area::Battle,
        modes: ModeSet::BATTLE,
        effects: Effects::EDITS,
        params: Params::of::<CopyRooms>(),
        limits: ParamLimits::SMALL,
        status: Status::Ready,
        deps: copy_deps,
        run: copy_rooms,
    },
    ToolSpec {
        id: "battle.move_rooms",
        title: "Move rooms",
        summary: "Moves rooms of a Battle map by an offset in map units, with their walls, doors and windows and, unless `contents` is false, what stands in them, in one undo step; `with` names other objects to move along. Each room keeps what it had: of a wall shared with a room that stays both have one, with the doors in it; put against another room the walls are one again. A room may not cover another's ground.",
        beginner: "Drag a room somewhere else, furniture and all.",
        area: Area::Battle,
        modes: ModeSet::BATTLE,
        effects: Effects::EDITS,
        params: Params::of::<MoveRooms>(),
        limits: ParamLimits::SMALL,
        status: Status::Ready,
        deps: move_deps,
        run: move_rooms,
    },
    ToolSpec {
        id: "battle.paste_rooms",
        title: "Paste rooms",
        summary: "Puts rooms that battle.take_rooms gave into this Battle map or another with cells of the same size, with their doors and windows and what was taken with them, in one undo step: where they were, or near there or in what is `seen` where they lie on nothing, or `offset` from there. They may not cover another room's ground.",
        beginner: "Put rooms you copied on this map.",
        area: Area::Battle,
        modes: ModeSet::BATTLE,
        effects: Effects::EDITS,
        params: Params::of::<PasteRooms>(),
        limits: ParamLimits { max_bytes: 4 << 20, max_depth: 28 },
        status: Status::Ready,
        deps: paste_deps,
        run: paste_rooms,
    },
    ToolSpec {
        id: "battle.resize_room",
        title: "Resize a room",
        summary: "Gives a room of a Battle map another box, in map units along the middle of its walls, in one undo step. The walls on a side that moves go with it and the others stay; a room with slanting walls is drawn larger or smaller as a whole. Doors stay as far from the corner that stays as they were, moved to fit (said), and what stands in the room stays. Neighbours keep their walls. A room may not cover another's ground or fold over itself.",
        beginner: "Make a room larger or smaller.",
        area: Area::Battle,
        modes: ModeSet::BATTLE,
        effects: Effects::EDITS,
        params: Params::of::<ResizeRoom>(),
        limits: ParamLimits::SMALL,
        status: Status::Ready,
        deps: move_deps,
        run: resize_room,
    },
    ToolSpec {
        id: "battle.take_rooms",
        title: "Copy rooms to paste",
        summary: "Returns rooms of a Battle map as data that battle.paste_rooms puts into this map or another, as they are now whatever becomes of them, with their floors, walls, doors and windows, `with` other objects and, unless `contents` is false, what stands in them. A room's number is not taken; a fill's symbols are, as placed by hand.",
        beginner: "Take a copy of a room to put elsewhere.",
        area: Area::Battle,
        modes: ModeSet::BATTLE,
        effects: Effects::READ_ONLY,
        params: Params::of::<TakeRooms>(),
        limits: ParamLimits::SMALL,
        status: Status::Ready,
        deps: ReadWriteSet::reads_map,
        run: take_rooms,
    },
];

fn yes() -> bool {
    true
}

/// `battle.move_rooms`'s parameters.
#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MoveRooms {
    /// 1 to 1024 rooms, by their ids in the plan.
    pub rooms: Vec<u64>,
    /// How far, in map units, to the nearest sixteenth of a cell.
    pub offset: Point,
    /// Whether what stands in the rooms goes with them. True when left out.
    #[serde(default = "yes")]
    pub contents: bool,
    /// Other objects to move as far in the same step, at most 1024.
    #[serde(default)]
    pub with: Vec<u64>,
}

/// `battle.copy_rooms`'s parameters.
#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CopyRooms {
    /// 1 to 1024 rooms, by their ids in the plan.
    pub rooms: Vec<u64>,
    /// How far from them the copies go, in map units, to the nearest sixteenth of a cell; near them, a cell away or more, when left out.
    #[serde(default)]
    pub offset: Option<Point>,
    /// The part of the map a person sees, by two opposite corners in map units: without an `offset` the copies go into it where they can.
    #[serde(default)]
    pub seen: Option<[Point; 2]>,
    /// Whether what stands in the rooms is copied too. True when left out.
    #[serde(default = "yes")]
    pub contents: bool,
    /// Other objects to copy as far in the same step, at most 1024.
    #[serde(default)]
    pub with: Vec<u64>,
}

/// `battle.resize_room`'s parameters.
#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ResizeRoom {
    /// The room's id in the plan.
    pub room: u64,
    /// Two opposite corners of the box round it now, in map units, each at the nearest sixteenth of a cell.
    #[serde(rename = "box")]
    #[schemars(rename = "box")]
    pub to: [Point; 2],
}

pub(crate) fn some_rooms(rooms: &[u64]) -> Result<(), ToolError> {
    if rooms.is_empty() || rooms.len() > MAX_ROOMS {
        return Err(fantasymapcraft_engine::invalid!("rooms", "must name 1 to 1024 rooms"));
    }
    if rooms.iter().collect::<BTreeSet<_>>().len() != rooms.len() {
        return Err(fantasymapcraft_engine::invalid!("rooms", "must name each room once"));
    }
    Ok(())
}

fn finite(name: &'static str, points: &[Point]) -> Result<(), ToolError> {
    if points.iter().flatten().any(|v| !v.is_finite()) { Err(fantasymapcraft_engine::invalid!(name, "must hold finite numbers")) } else { Ok(()) }
}

impl ParamType for MoveRooms {
    fn check(&self) -> Result<(), ToolError> {
        some_rooms(&self.rooms)?;
        ids(&self.with, true)?;
        finite("offset", &[self.offset])
    }
}

impl ParamType for CopyRooms {
    fn check(&self) -> Result<(), ToolError> {
        some_rooms(&self.rooms)?;
        ids(&self.with, true)?;
        finite("seen", self.seen.as_ref().map_or(&[], |s| s.as_slice()))?;
        finite("offset", self.offset.as_slice())
    }
}

impl ParamType for ResizeRoom {
    fn check(&self) -> Result<(), ToolError> {
        finite("box", &self.to)
    }
}

/// What stands in a room is found on the map as it is, and what goes with that: nothing else may change it meanwhile.
fn move_deps(_: &Value, _: Option<&Map>) -> ReadWriteSet {
    ReadWriteSet::edits(Keys::whole_map(), 1)
}

fn copy_deps(_: &Value, _: Option<&Map>) -> ReadWriteSet {
    ReadWriteSet::edits(Keys::whole_map(), u32::try_from(MAX_IDS).unwrap_or(u32::MAX))
}

/// As [`copy_deps`], with the plan and the layers a map gets when something is put in them.
fn paste_deps(_: &Value, _: Option<&Map>) -> ReadWriteSet {
    let layers: u32 = STANDS.iter().map(|&c| fantasymapcraft_engine::tx::core_ids(c)).sum();
    ReadWriteSet::edits(Keys::whole_map(), u32::try_from(MAX_IDS).unwrap_or(u32::MAX).saturating_add(1 + layers))
}

/// Sub-cells as map units.
fn in_mu(cur: &Current, by: GridPoint) -> Point {
    let sub = sub_quanta(cur.cell_log2) as f64 / QUANTA_PER_MU as f64;
    [by.x as f64 * sub, by.y as f64 * sub]
}

/// What stands in some rooms.
#[derive(Debug, Default)]
struct Contents {
    ids: Vec<u64>,
    /// The symbols of the fills among them.
    of_fills: Vec<u64>,
    /// Those of them that are locked, which stay.
    held: BTreeSet<ObjectId>,
    /// How many locked things stay, these among them.
    locked: usize,
}

/// The middle of what `payload` draws, for what may stand in a room.
fn middle(payload: &Payload) -> Option<GridPoint> {
    let of = |r: GridRect| GridPoint::new(r.min().x.midpoint(r.max().x), r.min().y.midpoint(r.max().y));
    match payload {
        // A fill's symbols go with their fill.
        Payload::Instance { xform, area: None, placement, .. } if !placement.tombstone => Some(xform.point()),
        Payload::Surface(s) => s.area.bounds().map(of),
        Payload::Label(l) => match &l.anchor {
            LabelAnchor::Point(p) => Some(*p),
            LabelAnchor::Curve(points) => crate::transform::curve_pivot(points),
        },
        _ => None,
    }
}

/// The layers of what may stand in a room. (Water and caves are the Ground's.)
const STANDS: [CoreKind; 5] = [CoreKind::BattleTerrain, CoreKind::BattleFloors, CoreKind::BattleProps, CoreKind::BattleTrees, CoreKind::BattleNotes];

/// What of `map` stands on `ground`, but for `not`.
fn standing(map: &Map, ground: &MultiPolygon, not: &BTreeSet<ObjectId>) -> Contents {
    let mut out = Contents::default();
    // A room is as large as its walls, for a fill drawn round its inside.
    let mut whole: Option<Option<MultiPolygon>> = None;
    let limits = &map.meta().limits;
    let mut lies_in = |area: &MultiPolygon| {
        let near = ground.bounds().zip(area.bounds()).is_some_and(|(g, a)| g.intersects(&a));
        let whole = whole.get_or_insert_with(|| {
            let half = map.cell_side() as f64 * stored::WALL_SUBS as f64 / (2 * SUB) as f64 / QUANTA_PER_MU as f64;
            fantasymapcraft_geom::grow(ground, Mu(half), Mu((half / 16.0).max(0.01)), limits, &BooleanBudget::default()).ok()
        });
        let left = whole.as_ref().filter(|_| near).and_then(|w| boolean(area, w, BoolOp::Difference, limits, &BooleanBudget::default()).ok());
        left.is_some_and(|left| left.is_empty())
    };
    let mut found = BTreeSet::new();
    for core in map.layers().iter().filter(|c| STANDS.contains(&c.kind)) {
        for id in core.nodes.iter().flat_map(|n| n.objects()) {
            let Some(o) = map.object(*id) else { continue };
            let there = match o.payload() {
                Payload::FillArea(f) => lies_in(&f.shape),
                other => middle(other).is_some_and(|p| crate::object::region_contains(ground, p)),
            };
            if there && !not.contains(id) {
                found.insert(*id);
            }
        }
    }
    let locked = crate::scatter::locked_among(map, &found);
    out.ids = found.difference(&locked).map(|id| id.raw()).collect();
    let mut symbols = BTreeSet::new();
    for o in map.objects().iter() {
        if let Payload::Instance { area: Some((fill, _)), placement, .. } = o.payload()
            && !placement.tombstone
            && found.contains(fill)
            && !locked.contains(fill)
        {
            symbols.insert(o.id());
        }
    }
    out.held = crate::scatter::locked_among(map, &symbols);
    out.of_fills = symbols.difference(&out.held).map(|id| id.raw()).collect();
    out.locked = locked.len() + out.held.len();
    out
}

/// The ground of `rooms` in quanta, as `plan` has it.
fn within(plan: &Plan, rooms: &[RoomId], cell_log2: u32) -> Result<MultiPolygon, ToolError> {
    let drawn = stored::drawn(&stored::write(plan, cell_log2).map_err(|e| refused(&e))?).map_err(|e| refused(&e))?;
    let mine = drawn.floors.into_iter().filter(|(id, ..)| rooms.contains(&RoomId(*id))).flat_map(|(_, _, g)| g.polygons().to_vec());
    Ok(MultiPolygon::new(mine))
}

/// Says that a door or window two rooms shared is two now.
fn parted(out: &mut Outcome, was: &Plan, now: &Plan) {
    let more = now.openings().len().saturating_sub(was.openings().len());
    if more > 0 {
        let n = u64::try_from(more).unwrap_or(u64::MAX);
        let said = Message::plural(
            "The door or window the rooms shared is two now: each room has its own.",
            "The {n} doors and windows the rooms shared are two each now: each room has its own.",
            n,
        );
        out.notices.push(said);
    }
}

/// Says that `contents` has locked things that stay.
fn told(out: &mut Outcome, contents: &Contents) {
    if contents.locked > 0 {
        let n = u64::try_from(contents.locked).unwrap_or(u64::MAX);
        let said = Message::plural("{n} locked thing in the room stays where it is.", "{n} locked things in the room stay where they are.", n);
        out.notices.push(said);
    }
}

fn move_rooms(tx: &mut Tx<'_>, _: &Authority, params: &Value) -> Result<Outcome, ToolError> {
    let p = parse_params::<MoveRooms>(params)?;
    let map = tx.map()?;
    let cur = current_rooms(map)?;
    let offset = sub_point(map, &cur, p.offset)?;
    let rooms: Vec<RoomId> = p.rooms.iter().map(|&r| RoomId(r)).collect();
    let (plan, rep, now) = carry(&cur.plan, &rooms, To::By(offset), How { copy: false, inside: p.contents }).map_err(|e| refused(&e))?;
    let carried: Vec<RoomId> = now.iter().map(|(r, _)| *r).collect();
    let contents = if p.contents { standing(map, &within(&cur.plan, &carried, cur.cell_log2)?, &BTreeSet::new()) } else { Contents::default() };
    let along: BTreeSet<u64> = contents.ids.iter().chain(&p.with).copied().collect();
    store(tx, &cur, &plan)?;
    if !along.is_empty() {
        let along: Vec<u64> = along.iter().copied().collect();
        crate::object_edit::move_but(tx, &json!({ "ids": along, "offset": in_mu(&cur, offset) }), &contents.held)?;
    }
    let mut out =
        done(json!({ "rooms": carried.iter().map(|r| r.0).collect::<Vec<_>>(), "moved": along, "offset": in_mu(&cur, offset) }), &rep, &cur.plan, &plan);
    parted(&mut out, &cur.plan, &plan);
    told(&mut out, &contents);
    Ok(out)
}

/// Where a copy of rooms with the box `ground` (sub-cells) may be tried, nearest first: beside it to the right, below, to the left and
/// above, a cell away or more, in whole cells, on the page before off it. For where [`near_by`] finds no place.
fn beside(ground: GridRect, page: GridRect) -> Vec<GridPoint> {
    let cells = |lo: i64, hi: i64| (hi - lo + SUB - 1).div_euclid(SUB) + APART;
    let (across, down) = (cells(ground.min().x, ground.max().x), cells(ground.min().y, ground.max().y));
    let ways = |n: i64| [(across + n, 0), (0, down + n), (-across - n, 0), (0, -down - n)];
    let all: Vec<GridPoint> = (0..TRIES).flat_map(|n| ways(n * across.min(down))).map(|(x, y)| GridPoint::new(x * SUB, y * SUB)).collect();
    let on = |by: &GridPoint| {
        let to = |p: GridPoint| GridPoint::new(p.x + by.x, p.y + by.y);
        page.contains(to(ground.min())) && page.contains(to(ground.max()))
    };
    let (mut first, rest): (Vec<_>, Vec<_>) = all.into_iter().partition(on);
    first.extend(rest);
    first
}

/// What a copy keeps off, in quanta.
struct Taken {
    page: GridRect,
    rooms: Vec<GridRect>,
    /// Symbols, and walls that stand on their own.
    props: Vec<GridRect>,
    /// Each cave's outline, and whether the rooms copied lie in it: a room in a cave is copied into it, one in the rock into that.
    caves: Vec<(MultiPolygon, bool)>,
    /// Half a wall, which reaches that far past a room's ground.
    wall: i64,
}

/// How many sides `m` has.
fn edges(m: &MultiPolygon) -> u64 {
    m.rings().map(|r| r.points().len() as u64).fold(0, u64::saturating_add)
}

fn holds(outer: GridRect, inner: GridRect) -> bool {
    outer.contains(inner.min()) && outer.contains(inner.max())
}

fn grown(r: GridRect, by: i64) -> GridRect {
    let (lo, hi) = (r.min(), r.max());
    GridRect::new(GridPoint::new(lo.x.saturating_sub(by), lo.y.saturating_sub(by)), GridPoint::new(hi.x.saturating_add(by), hi.y.saturating_add(by)))
}

fn shifted(r: GridRect, by: GridPoint) -> GridRect {
    let to = |p: GridPoint| GridPoint::new(p.x.saturating_add(by.x), p.y.saturating_add(by.y));
    GridRect::new(to(r.min()), to(r.max()))
}

impl Taken {
    /// Of `map`, whose rooms are `plan`, for copies of rooms whose ground is `ground`.
    fn of(tx: &Tx<'_>, map: &Map, cur: &Current, ground: &MultiPolygon, work: &mut Work<'_>) -> Result<Taken, ToolError> {
        let over = |e: DeriveError| ToolError::from_explain(&e);
        let wall = map.cell_side().saturating_mul(stored::WALL_SUBS) / (2 * SUB) + 1;
        let drawn = stored::drawn(&stored::write(&cur.plan, cur.cell_log2).map_err(|e| refused(&e))?).map_err(|e| refused(&e))?;
        let rooms = drawn.floors.iter().filter_map(|(.., g)| g.bounds()).map(|b| grown(b, wall)).collect();
        let mut walls: Vec<GridRect> = Vec::new();
        for (id, _, g) in &drawn.walls {
            let free = cur.plan.walls().get(&fantasymapcraft_battle::WallId(*id)).is_some_and(|w| w.free);
            walls.extend(g.bounds().filter(|_| free));
        }
        let mut symbols = Vec::new();
        let mut caves = Vec::new();
        let corners: Vec<GridPoint> = ground.rings().flat_map(|r| r.points().iter().copied()).collect();
        for core in map.layers() {
            for node in &core.nodes {
                let scale = map.effective_scale(node.id, false);
                for o in node.objects().iter().filter_map(|id| map.object(*id)) {
                    match o.payload() {
                        Payload::Instance { choice, xform, placement, .. } if !placement.tombstone => symbols.push((choice, xform, scale)),
                        Payload::Surface(s) if s.kind == SurfaceKind::Cave => {
                            work.spend(edges(&s.area).saturating_mul(corners.len() as u64)).map_err(over)?;
                            let inside = corners.iter().filter(|p| crate::object::region_contains(&s.area, **p)).count();
                            caves.push((s.area.clone(), 2 * inside > corners.len()));
                        }
                        _ => {}
                    }
                }
            }
        }
        let boxes = match tx.look() {
            Ok(look) => match fantasymapcraft_derive::instance_boxes(tx.packs(), look, Some(map), symbols.iter().map(|(c, x, s)| (*c, *x, *s)), work) {
                Err(e @ (DeriveError::Cancelled | DeriveError::OverBudget { .. })) => return Err(over(e)),
                boxes => boxes.ok(),
            },
            Err(_) => None,
        };
        let boxed = |k: usize, at: GridPoint| {
            let corners = boxes.as_ref().and_then(|b| b.get(k).copied().flatten());
            // One whose box is not known is where it stands.
            corners
                .and_then(|c| GridRect::bounding(c.map(|(x, y)| GridPoint::new(x.round() as i64, y.round() as i64))))
                .unwrap_or_else(|| GridRect::new(at, at))
        };
        let props = symbols.iter().enumerate().map(|(k, (_, xform, _))| grown(boxed(k, xform.point()), wall)).chain(walls).collect();
        Ok(Taken { page: map.meta().extent, rooms, props, caves, wall })
    }

    /// The most steps [`Self::free`] takes for `ground`: each thing against each of its sides, and each side of a cave.
    fn steps(&self, ground: &MultiPolygon) -> u64 {
        let caves = self.caves.iter().map(|(c, _)| edges(c)).fold(0, u64::saturating_add);
        let things = (self.rooms.len() + self.props.len()) as u64;
        edges(ground).saturating_add(1).saturating_mul(things.saturating_add(caves).saturating_add(1))
    }

    /// Whether `ground`, `by` quanta from where it is, lies on none of it.
    fn free(&self, ground: &MultiPolygon, by: GridPoint) -> bool {
        let Some(bounds) = ground.bounds() else { return false };
        let there = grown(shifted(bounds, by), self.wall);
        let back = GridPoint::new(-by.x, -by.y);
        // Whether the ground, moved, reaches into `r`.
        let meets = |r: GridRect| r.intersects(&there) && crate::interact::select::lies_round(ground.rings().flat_map(|r| r.edges()), shifted(r, back));
        holds(self.page, there)
            && !self.rooms.iter().any(|r| r.intersects(&there))
            && !self.props.iter().any(|r| meets(*r))
            && self.caves.iter().all(|(cave, inside)| {
                // The rock is as thick as a wall, on the outline.
                let clear = !cave.rings().flat_map(|r| r.edges()).any(|(a, b)| meets(grown(GridRect::new(a, b), 2 * self.wall)));
                let one = ground.rings().next().and_then(|r| r.points().first().copied());
                clear && one.is_none_or(|p| crate::object::region_contains(cave, GridPoint::new(p.x + by.x, p.y + by.y)) == *inside)
            })
    }
}

/// Where near by a copy of rooms with the box `ground` (sub-cells) may go, nearest first: on each side of it a cell away and up to
/// [`FARTHER`] more, and as many cells along that side.
fn near_by(ground: GridRect) -> Vec<GridPoint> {
    let cells = |lo: i64, hi: i64| (hi - lo + SUB - 1).div_euclid(SUB) + APART;
    let (across, down) = (cells(ground.min().x, ground.max().x), cells(ground.min().y, ground.max().y));
    let mut all: Vec<(i64, i64, GridPoint)> = Vec::new();
    for far in 0..=FARTHER {
        for along in -FARTHER..=FARTHER {
            let ways = [(across + far, along), (along, down + far), (-across - far, along), (along, -down - far)];
            all.extend((0i64..).zip(ways).map(|(way, (x, y))| (far + along.abs(), way, GridPoint::new(x * SUB, y * SUB))));
        }
    }
    all.sort_by_key(|(far, way, p)| (*far, *way, p.y, p.x));
    all.into_iter().map(|(.., p)| p).collect()
}

/// The things to copy with rooms, those `with` them last, and how many there are before these: of a fill its symbols, for another fill
/// would arrange its own.
fn to_copy(map: &Map, contents: &Contents, with: &[u64]) -> Result<(Vec<u64>, usize), ToolError> {
    let fill = |raw: u64| ObjectId::from_raw(raw).and_then(|id| map.object(id)).is_some_and(|o| matches!(o.payload(), Payload::FillArea(_)));
    let mut ids: Vec<u64> = contents.of_fills.iter().copied().chain(contents.ids.iter().copied().filter(|raw| !fill(*raw))).collect();
    ids.retain(|raw| !with.contains(raw));
    let inside = ids.len();
    ids.extend(with);
    if ids.len() > MAX_IDS {
        return Err(ToolError::Failed(
            Message::new("The rooms hold {n} things, and at most {max} are copied at once. Copy fewer rooms, or without what is in them.")
                .with("n", i64::try_from(ids.len()).unwrap_or(i64::MAX))
                .with("max", i64::try_from(MAX_IDS).unwrap_or(i64::MAX)),
        ));
    }
    Ok((ids, inside))
}

/// The places to try for a copy of rooms on `ground`, in sub-cells from there, best first: near by where it lies on nothing and one sees
/// it (`seen`), near by where it lies on nothing, then where no other room is.
fn places(tx: &Tx<'_>, map: &Map, cur: &Current, ground: &MultiPolygon, seen: Option<[Point; 2]>, pasted: bool) -> Result<Vec<GridPoint>, ToolError> {
    let sub = sub_quanta(cur.cell_log2).max(1);
    let in_sub = |r: GridRect| {
        let to = |p: GridPoint| GridPoint::new(p.x.div_euclid(sub), p.y.div_euclid(sub));
        GridRect::new(to(r.min()), to(r.max()))
    };
    let Some(bounds) = ground.bounds().map(in_sub) else { return Ok(Vec::new()) };
    let seen = match seen {
        Some([a, b]) => Some(GridRect::new(sub_point(map, cur, a)?, sub_point(map, cur, b)?)),
        None => None,
    };
    let in_sight = |by: &GridPoint| seen.is_none_or(|seen| holds(seen, shifted(bounds, *by)));
    // What is pasted is put where it was, or, where that is out of sight, in the middle of what is seen, by whole cells.
    let middle = |r: GridRect| GridPoint::new(r.min().x.midpoint(r.max().x), r.min().y.midpoint(r.max().y));
    let cells = |v: i64| (v + SUB / 2).div_euclid(SUB) * SUB;
    let from = match seen.filter(|_| pasted && !in_sight(&GridPoint::new(0, 0))) {
        Some(seen) => GridPoint::new(cells(middle(seen).x - middle(bounds).x), cells(middle(seen).y - middle(bounds).y)),
        None => GridPoint::new(0, 0),
    };
    let all: Vec<GridPoint> =
        pasted.then_some(GridPoint::new(0, 0)).into_iter().chain(near_by(bounds)).map(|p| GridPoint::new(p.x + from.x, p.y + from.y)).collect();
    let first = free_place(tx, map, cur, ground, &all, in_sight, sub)?;
    // Among rooms alone, what is seen comes first too.
    let mut among: Vec<GridPoint> = if pasted { all } else { Vec::new() };
    among.extend(beside(shifted(bounds, from), in_sub(map.meta().extent)).into_iter().map(|p| GridPoint::new(p.x + from.x, p.y + from.y)));
    among.sort_by_key(|by| !in_sight(by));
    Ok(first.into_iter().chain(among).collect())
}

/// The first of `all`, places in sub-cells of `sub` quanta, where `ground` lies on nothing and which is in sight, else the first where it lies
/// on nothing. The whole search has one allowance: none where that is used up, as where there is no such place.
fn free_place(
    tx: &Tx<'_>,
    map: &Map,
    cur: &Current,
    ground: &MultiPolygon,
    all: &[GridPoint],
    in_sight: impl Fn(&GridPoint) -> bool,
    sub: i64,
) -> Result<Option<GridPoint>, ToolError> {
    let cancel = tx.cancel().clone();
    let mut work = Work::new(crate::interact::select::allowance(), &cancel, &fantasymapcraft_derive::NoProgress);
    let stopped = || if cancel.is_cancelled() { Err(ToolError::Cancelled) } else { Ok(None) };
    let Ok(taken) = Taken::of(tx, map, cur, ground, &mut work) else { return stopped() };
    let steps = taken.steps(ground);
    let (seen, unseen): (Vec<GridPoint>, Vec<GridPoint>) = all.iter().partition(|by| in_sight(by));
    for by in seen.into_iter().chain(unseen) {
        if work.spend(steps).is_err() {
            return stopped();
        }
        if taken.free(ground, GridPoint::new(by.x * sub, by.y * sub)) {
            return Ok(Some(by));
        }
    }
    Ok(None)
}

/// The first of `places` where `make` finds room.
fn first_of(tx: &Tx<'_>, places: Vec<GridPoint>, make: impl Fn(GridPoint) -> Result<Carried, BattleError>) -> Result<(GridPoint, Carried), ToolError> {
    let mut made = Err(BattleError::Overlap);
    for place in places {
        if tx.cancel().is_cancelled() {
            return Err(ToolError::Cancelled);
        }
        made = make(place).map(|m| (place, m));
        // Another place is no help to a room that is not there.
        if !matches!(made, Err(BattleError::Overlap | BattleError::Coordinate { .. })) {
            break;
        }
    }
    made.map_err(|e| refused(&e))
}

fn copy_rooms(tx: &mut Tx<'_>, by: &Authority, params: &Value) -> Result<Outcome, ToolError> {
    let p = parse_params::<CopyRooms>(params)?;
    let map = tx.map()?;
    let cur = current_rooms(map)?;
    let rooms: Vec<RoomId> = p.rooms.iter().map(|&r| RoomId(r)).collect();
    let ground = within(&cur.plan, &rooms, cur.cell_log2)?;
    let places = match p.offset {
        Some(offset) => vec![sub_point(map, &cur, offset)?],
        None => places(tx, map, &cur, &ground, p.seen, false)?,
    };
    let how = How { copy: true, inside: p.contents };
    let (offset, (plan, rep, now)) = first_of(tx, places, |by| carry(&cur.plan, &rooms, To::By(by), how))?;
    let contents = contents_of(tx, map, &cur, &now, p.contents)?;
    let (copied, inside) = to_copy(map, &contents, &p.with)?;
    store(tx, &cur, &plan)?;
    let mut copies: Vec<Value> = Vec::new();
    if !copied.is_empty() {
        let mut made = crate::object_edit::duplicate(tx, by, &json!({ "ids": copied, "offset": in_mu(&cur, offset) }))?;
        if let Value::Array(ids) = made.value["copies"].take() {
            copies = ids;
        }
    }
    // In the order they were asked for.
    let with = copies.split_off(inside.min(copies.len()));
    let value = json!({ "rooms": now.iter().map(|(_, r)| r.0).collect::<Vec<_>>(), "copies": copies, "with": with, "offset": in_mu(&cur, offset) });
    let mut out = done(value, &rep, &cur.plan, &plan);
    told(&mut out, &contents);
    Ok(out)
}

/// What stands in the rooms carried, `now` first, but for their numbers: a copy takes none along. Nothing unless `wanted`.
fn contents_of(tx: &Tx<'_>, map: &Map, cur: &Current, now: &[(RoomId, RoomId)], wanted: bool) -> Result<Contents, ToolError> {
    if !wanted {
        return Ok(Contents::default());
    }
    let carried: Vec<RoomId> = now.iter().map(|(r, _)| *r).collect();
    Ok(standing(map, &within(&cur.plan, &carried, cur.cell_log2)?, &crate::room_numbers::number_labels(tx, map)?))
}

/// Rooms taken out of a map, as `battle.take_rooms` gives them and `battle.paste_rooms` reads them.
#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Kept {
    /// 1.
    pub version: u32,
    /// The rooms with their walls and openings, as a map stores them, where they were.
    pub plan: Value,
    /// What stood in them and was taken along, as `object.copy` gives it.
    #[serde(default)]
    pub things: Option<crate::copy_paste::Arrangement>,
    /// Which of the things, counted from 0, were named in `with`.
    #[serde(default)]
    pub with: Vec<u32>,
}

/// `battle.take_rooms`'s parameters.
#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TakeRooms {
    /// 1 to 1024 rooms, by their ids in the plan.
    pub rooms: Vec<u64>,
    /// Whether what stands in the rooms is taken too. True when left out.
    #[serde(default = "yes")]
    pub contents: bool,
    /// Other objects to take with them, at most 1024.
    #[serde(default)]
    pub with: Vec<u64>,
}

/// `battle.paste_rooms`'s parameters.
#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PasteRooms {
    /// What battle.take_rooms returned as `kept`.
    pub kept: Kept,
    /// How far from where they were they go, in map units, to the nearest cell; where they were or near there when left out, where they
    /// lie on nothing.
    #[serde(default)]
    pub offset: Option<Point>,
    /// The part of the map a person sees, by two opposite corners in map units: without an `offset` they go into it where they can.
    #[serde(default)]
    pub seen: Option<[Point; 2]>,
}

impl ParamType for TakeRooms {
    fn check(&self) -> Result<(), ToolError> {
        some_rooms(&self.rooms)?;
        ids(&self.with, true)
    }
}

impl ParamType for PasteRooms {
    fn check(&self) -> Result<(), ToolError> {
        if self.kept.version != 1 {
            return Err(ToolError::Failed(
                Message::new("These rooms are of version {version}, which this version of the app cannot read.").with("version", i64::from(self.kept.version)),
            ));
        }
        finite("seen", self.seen.as_ref().map_or(&[], |s| s.as_slice()))?;
        finite("offset", self.offset.as_slice())
    }
}

fn take_rooms(tx: &mut Tx<'_>, by: &Authority, params: &Value) -> Result<Outcome, ToolError> {
    let p = parse_params::<TakeRooms>(params)?;
    let map = tx.map()?;
    let cur = current_rooms(map)?;
    let rooms: Vec<RoomId> = p.rooms.iter().map(|&r| RoomId(r)).collect();
    // Alone on a plan of their own.
    let (plan, _, now) = alone(&cur.plan, &rooms, p.contents).map_err(|e| refused(&e))?;
    let contents = contents_of(tx, map, &cur, &now, p.contents)?;
    let (taken, inside) = to_copy(map, &contents, &p.with)?;
    let plan = stored::write(&plan, cur.cell_log2).map_err(|e| refused(&e))?;
    let plan = serde_json::to_value(&plan).map_err(|_| ToolError::Failed(Message::new("The rooms could not be written.")))?;
    let (mut notices, mut with) = (Vec::new(), Vec::new());
    let things = if taken.is_empty() {
        Value::Null
    } else {
        let mut made = crate::copy_paste::copy(tx, by, &json!({ "ids": taken }))?;
        notices.append(&mut made.notices);
        let named: BTreeSet<u64> = taken.iter().skip(inside).copied().collect();
        let copied = made.value["copied"].as_array().into_iter().flatten().enumerate();
        with.extend(copied.filter(|(_, id)| id.as_u64().is_some_and(|id| named.contains(&id))).map(|(n, _)| n));
        made.value["arrangement"].take()
    };
    let mut out = Outcome::value(json!({ "kept": { "version": 1, "plan": plan, "things": things, "with": with }, "rooms": now.len() }));
    out.notices = notices;
    told(&mut out, &contents);
    Ok(out)
}

fn paste_rooms(tx: &mut Tx<'_>, by: &Authority, params: &Value) -> Result<Outcome, ToolError> {
    let p = parse_params::<PasteRooms>(params)?;
    let map = tx.map()?;
    let cur = current(map, &[CoreKind::BattleFloors])?;
    let kept: WallPlan = serde_json::from_value(p.kept.plan.clone())
        .map_err(|e| ToolError::Failed(Message::new("These are no rooms a map can hold: {why}").with("why", Arg::Literal(e.to_string()))))?;
    if kept.cell_log2 != cur.cell_log2 {
        return Err(ToolError::Failed(Message::new("These rooms are from a map with cells of another size, so they do not fit this map's grid.")));
    }
    let from = stored::read(&kept).map_err(|e| refused(&e))?;
    let rooms: Vec<RoomId> = from.rooms().keys().copied().collect();
    some_rooms(&rooms.iter().map(|r| r.0).collect::<Vec<_>>())?;
    let ground = within(&from, &rooms, cur.cell_log2)?;
    let places = match p.offset {
        Some(offset) => {
            let cells = |v: i64| (v + SUB / 2).div_euclid(SUB) * SUB;
            let by = sub_point(map, &cur, offset)?;
            vec![GridPoint::new(cells(by.x), cells(by.y))]
        }
        None => places(tx, map, &cur, &ground, p.seen, true)?,
    };
    let (offset, (plan, rep, now)) = first_of(tx, places, |by| put(&cur.plan, &from, by))?;
    store(tx, &cur, &plan)?;
    let by_mu = in_mu(&cur, offset);
    let (mut pasted, mut notices) = (json!([]), Vec::new());
    if let Some(things) = &p.kept.things {
        let at = [things.at[0] + by_mu[0], things.at[1] + by_mu[1]];
        let mut made = crate::copy_paste::paste(tx, by, &json!({ "arrangement": things, "at": at }))?;
        pasted = made.value["pasted"].take();
        notices.append(&mut made.notices);
    }
    let with: Vec<&Value> = p.kept.with.iter().filter_map(|&n| pasted.get(usize::try_from(n).ok()?)).collect();
    let value = json!({ "rooms": now.iter().map(|(_, r)| r.0).collect::<Vec<_>>(), "pasted": pasted, "with": with, "offset": by_mu });
    let mut out = done(value, &rep, &cur.plan, &plan);
    out.notices.append(&mut notices);
    Ok(out)
}

/// `rooms` of `map`'s plan, or its wall `wall`, as they are there, without the rest of it; `None` when one is not there.
pub fn part(map: &Map, rooms: &[u64], wall: Option<u64>) -> Option<WallPlan> {
    let of: BTreeSet<u64> = rooms.iter().copied().collect();
    let mut part = crate::interact::mark::part(crate::rooms::plan_of(map)?, &of, wall);
    // What it gives next is of the whole plan.
    (part.next_wall, part.next_room, part.next_opening) = (0, 0, 0);
    (part.rooms.len() == of.len() && wall.is_none_or(|w| part.walls.iter().any(|x| x.id == w))).then_some(part)
}

/// Where some rooms are to go, in map units.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Going {
    By(Point),
    /// One room, to a box ([`ResizeRoom::to`]).
    Box([Point; 2]),
}

/// Rooms taken up to be moved, for the canvas to show them as they go.
#[derive(Clone, Debug)]
pub struct Lifted {
    /// The object their plan is.
    pub plan: ObjectId,
    /// What goes along, the symbols of its fills too.
    pub along: BTreeSet<ObjectId>,
    /// The map with those rooms alone on its plan, and with a plan that has not got them.
    pub rooms: Map,
    pub ground_map: Map,
    /// The box round them, in quanta, and the side of a cell.
    pub ground: GridRect,
    pub cell: i64,
}

/// `rooms` of `map` taken up, with what stands in them when `contents`; `None` where they cannot be moved.
pub fn lifted(map: &Map, rooms: &[u64], contents: bool) -> Option<Lifted> {
    let cur = current_rooms(map).ok()?;
    let id = cur.object?;
    let rooms: Vec<RoomId> = rooms.iter().map(|&r| RoomId(r)).collect();
    let (by_itself, _, now) = alone(&cur.plan, &rooms, contents).ok()?;
    let gone: BTreeSet<RoomId> = now.iter().map(|(r, _)| *r).collect();
    let all: Vec<RoomId> = gone.iter().copied().collect();
    let ground = within(&cur.plan, &all, cur.cell_log2).ok()?;
    let found = if contents { standing(map, &ground, &BTreeSet::new()) } else { Contents::default() };
    let along = found.ids.iter().chain(&found.of_fills).filter_map(|&raw| ObjectId::from_raw(raw)).collect();
    // The walls that stand on their own in them go along, where they are and with their ids.
    let ends = |w: &fantasymapcraft_battle::Wall| [w.a.min(w.b), w.a.max(w.b)];
    let going: BTreeSet<[GridPoint; 2]> = by_itself.walls().values().filter(|w| w.free).map(ends).collect();
    let walls: BTreeSet<u64> = cur.plan.walls().iter().filter(|(_, w)| w.free && going.contains(&ends(w))).map(|(id, _)| id.0).collect();
    let mut left = fantasymapcraft_battle::ops::delete_rooms(&cur.plan, &gone).ok()?.0;
    for &w in &walls {
        left = fantasymapcraft_battle::ops::delete_wall(&left, fantasymapcraft_battle::WallId(w)).ok()?.0;
    }
    let left = stored::write(&left, cur.cell_log2).ok()?;
    let part = crate::interact::mark::part_with(crate::rooms::plan_of(map)?, &gone.iter().map(|r| r.0).collect(), &walls);
    let mut bk = fantasymapcraft_doc::Bookkeeping::default();
    let content = map.object(id)?.content();
    let mut with = |plan: WallPlan| {
        let content = fantasymapcraft_doc::ObjectContent { payload: Payload::WallPlan(plan), ..content.clone() };
        map.with_object(id, content, &mut bk).ok()
    };
    Some(Lifted { plan: id, along, rooms: with(part)?, ground_map: with(left)?, ground: ground.bounds()?, cell: map.cell_side() })
}

/// What the commands here would make of rooms, for the canvas to show before they are run.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Shown {
    /// Each room's mark where it would be (`interact::mark`).
    pub mark: Vec<std::sync::Arc<MultiPolygon>>,
    /// What stands in them and goes along.
    pub along: Vec<ObjectId>,
    /// How many locked things stand in them, which stay.
    pub locked: usize,
}

/// What moving or resizing `rooms` of `map` would show; refused as the command would be.
pub fn shown(map: &Map, rooms: &[u64], to: Going, contents: bool) -> Result<Shown, ToolError> {
    let cur = current_rooms(map)?;
    let (to, inside) = match to {
        Going::By(by) => (To::By(sub_point(map, &cur, by)?), contents),
        Going::Box([a, b]) => (To::Box(GridRect::new(sub_point(map, &cur, a)?, sub_point(map, &cur, b)?)), false),
    };
    let rooms: Vec<RoomId> = rooms.iter().map(|&r| RoomId(r)).collect();
    let stays = match to {
        To::By(by) => by == GridPoint::new(0, 0),
        To::Box(_) => false,
    };
    let (plan, now) = if stays {
        (None, rooms.iter().map(|&r| (r, r)).collect())
    } else {
        let (plan, _, now) = carry(&cur.plan, &rooms, to, How { copy: false, inside }).map_err(|e| refused(&e))?;
        (Some(plan), now)
    };
    let stored = stored::write(plan.as_ref().unwrap_or(&cur.plan), cur.cell_log2).map_err(|e| refused(&e))?;
    let cancel = fantasymapcraft_derive::CancelToken::new();
    let mut work = fantasymapcraft_derive::Work::new(crate::interact::select::allowance(), &cancel, &fantasymapcraft_derive::NoProgress);
    let shows = crate::interact::mark::Shows { floors: true, walls: true, openings: true };
    let of: BTreeSet<u64> = now.iter().map(|(_, r)| r.0).collect();
    let mark = of
        .into_iter()
        .flat_map(|r| {
            let alone = crate::interact::mark::part(&stored, &BTreeSet::from([r]), None);
            crate::interact::mark::plan(&alone, shows, &map.meta().limits, &mut work).unwrap_or_default()
        })
        .collect();
    let carried: Vec<RoomId> = now.iter().map(|(r, _)| *r).collect();
    let found = if inside { standing(map, &within(&cur.plan, &carried, cur.cell_log2)?, &BTreeSet::new()) } else { Contents::default() };
    Ok(Shown { mark, along: found.ids.into_iter().filter_map(ObjectId::from_raw).collect(), locked: found.locked })
}

fn resize_room(tx: &mut Tx<'_>, _: &Authority, params: &Value) -> Result<Outcome, ToolError> {
    let p = parse_params::<ResizeRoom>(params)?;
    let map = tx.map()?;
    let cur = current_rooms(map)?;
    let to = GridRect::new(sub_point(map, &cur, p.to[0])?, sub_point(map, &cur, p.to[1])?);
    if to.min().x == to.max().x || to.min().y == to.max().y {
        return Err(refused(&BattleError::Collapses { room: p.room }));
    }
    let (plan, rep, _) = carry(&cur.plan, &[RoomId(p.room)], To::Box(to), How { copy: false, inside: false }).map_err(|e| refused(&e))?;
    store(tx, &cur, &plan)?;
    let mut out = done(json!({ "room": p.room, "box": [in_mu(&cur, to.min()), in_mu(&cur, to.max())] }), &rep, &cur.plan, &plan);
    parted(&mut out, &cur.plan, &plan);
    Ok(out)
}
