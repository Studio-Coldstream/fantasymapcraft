//! The wall plan as a Battle map stores it (`doc::WallPlan`), read into a [`Plan`] and written back.
//!
//! **Reading checks everything.** `doc` checks a stored plan's shape (ids in order and below the next ones, the
//! rooms and walls it names, coordinates); [`read`] checks it again and then runs [`Plan::check`]: walls meet only
//! at their ends, each room is one face, every opening fits on its wall. A hostile file is refused here, never
//! trusted. Writing a plan read from a stored one gives it back bit for bit.

use fantasymapcraft_base::Limits;
use fantasymapcraft_geom::{GridPoint, GridRect, MultiPolygon, Polygon, Ring};

use fantasymapcraft_doc::wall_plan::{MAX_PLAN_OPENINGS, MAX_PLAN_ROOMS, MAX_PLAN_WALLS};
use fantasymapcraft_doc::{
    FloorKind, OpeningKind as StoredKind, OpeningState as StoredState, PlanOpening, PlanRoom, PlanWall, WallMaterial, WallPlan, WallSide,
};

use crate::BattleError;
use crate::plan::{MAX_OPENINGS, MAX_WALLS, Opening, OpeningId, OpeningKind, OpeningState, Plan, Room, RoomId, Side, Style, Wall, WallId};

/// The style a material is drawn in, and back.
pub fn style_of(m: WallMaterial) -> Style {
    Style(match m {
        WallMaterial::Stone => 0,
        WallMaterial::Timber => 1,
    })
}

/// The material of a style; a style no material has (none is stored) reads as stone.
pub fn material_of(s: Style) -> WallMaterial {
    if s.0 == 1 { WallMaterial::Timber } else { WallMaterial::Stone }
}

/// The floor a room's number stands for, and back.
pub fn floor_number(f: FloorKind) -> u32 {
    match f {
        FloorKind::Flagstone => 0,
        FloorKind::Planks => 1,
        FloorKind::Dirt => 2,
        FloorKind::Grass => 3,
    }
}

pub fn floor_of(n: u32) -> FloorKind {
    match n {
        1 => FloorKind::Planks,
        2 => FloorKind::Dirt,
        3 => FloorKind::Grass,
        _ => FloorKind::Flagstone,
    }
}

pub fn kind_of(k: StoredKind) -> OpeningKind {
    match k {
        StoredKind::Door => OpeningKind::Door,
        StoredKind::DoubleDoor => OpeningKind::DoubleDoor,
        StoredKind::SecretDoor => OpeningKind::SecretDoor,
        StoredKind::Window => OpeningKind::Window,
        StoredKind::Arch => OpeningKind::Arch,
        StoredKind::Portcullis => OpeningKind::Portcullis,
    }
}

pub fn stored_kind(k: OpeningKind) -> StoredKind {
    match k {
        OpeningKind::Door => StoredKind::Door,
        OpeningKind::DoubleDoor => StoredKind::DoubleDoor,
        OpeningKind::SecretDoor => StoredKind::SecretDoor,
        OpeningKind::Window => StoredKind::Window,
        OpeningKind::Arch => StoredKind::Arch,
        OpeningKind::Portcullis => StoredKind::Portcullis,
    }
}

pub fn state_of(s: StoredState) -> OpeningState {
    match s {
        StoredState::Closed => OpeningState::Closed,
        StoredState::Open => OpeningState::Open,
        StoredState::Locked => OpeningState::Locked,
    }
}

pub fn stored_state(s: OpeningState) -> StoredState {
    match s {
        OpeningState::Closed => StoredState::Closed,
        OpeningState::Open => StoredState::Open,
        OpeningState::Locked => StoredState::Locked,
    }
}

/// A stored plan as a [`Plan`], refused unless it is one every operation could have made (see the
/// [module](self) docs). Only the floors, materials and states a plan stores are read; a style or floor number
/// the store has no name for is never written.
pub fn read(stored: &WallPlan) -> Result<Plan, BattleError> {
    // `doc` checked these on the way in; a plan built in code is checked here too.
    stored.validate().map_err(|_| BattleError::Stored { what: "its shape" })?;
    if stored.walls.len() > MAX_WALLS || stored.openings.len() > MAX_OPENINGS {
        return Err(BattleError::TooBig { what: "walls or openings", max: MAX_WALLS });
    }
    for w in &stored.walls {
        for p in [w.a, w.b, w.support[0], w.support[1]] {
            crate::grid::checked(p)?;
        }
    }
    let plan = unchecked(stored);
    // Every corner within half a sub-cell of its line on each axis: what snap rounding keeps.
    if plan.walls.values().any(|w| ![w.a, w.b].into_iter().all(|p| crate::snap::in_band(w.support.0, w.support.1, p))) {
        return Err(BattleError::Stored { what: "a wall strays from its line" });
    }
    plan.check()?;
    Ok(plan)
}

/// `plan` as a Battle map stores it, on a cell of `2^cell_log2` quanta.
pub fn write(plan: &Plan, cell_log2: u32) -> Result<WallPlan, BattleError> {
    let walls: Vec<PlanWall> = plan
        .walls
        .iter()
        .map(|(id, w)| PlanWall {
            drawn_as: plan.wall_drawings.get(id).cloned(),
            id: id.0,
            a: w.a,
            b: w.b,
            support: [w.support.0, w.support.1],
            material: material_of(w.style),
            blocks: w.blocks,
            left: w.left.map(|r| r.0),
            right: w.right.map(|r| r.0),
            free: w.free,
        })
        .collect();
    let rooms = plan.rooms.iter().map(|(id, r)| PlanRoom { drawn_as: plan.room_drawings.get(id).cloned(), id: id.0, floor: floor_of(r.floor) }).collect();
    let openings = plan
        .openings
        .iter()
        .map(|(id, o)| PlanOpening {
            id: id.0,
            host: o.host.0,
            at: o.at,
            width: o.width,
            kind: stored_kind(o.kind),
            state: stored_state(o.state),
            faces: o.faces.map(stored_side),
        })
        .collect();
    let out = WallPlan { cell_log2, walls, rooms, openings, next_wall: plan.next_wall, next_room: plan.next_room, next_opening: plan.next_opening };
    out.validate().map_err(|_| BattleError::Stored { what: "its shape" })?;
    Ok(out)
}

// The stored caps and coordinates are the plan's own.
const _: () = assert!(fantasymapcraft_doc::wall_plan::MAX_SUB == crate::MAX_COORD);
const _: () = assert!(MAX_PLAN_WALLS as usize == MAX_WALLS && MAX_PLAN_OPENINGS as usize == MAX_OPENINGS && MAX_PLAN_ROOMS as usize == MAX_WALLS);

/// What a stored plan is drawn as, in quanta: each room's ground with its floor, each wall's body (its piece of a band
/// [`WALL_SUBS`] sub-cells thick, centred on its line, decision D-t, mitred where walls meet: [`crate::mitre`]) with
/// its material, and the gap each opening makes in its wall. What a look draws over them is `derive`'s.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Drawn {
    pub floors: Vec<(u64, FloorKind, MultiPolygon)>,
    pub walls: Vec<(u64, WallMaterial, MultiPolygon)>,
    /// Each wall's line, its ends in quanta, in the order of `walls`: what a look draws along it.
    pub lines: Vec<(GridPoint, GridPoint)>,
    pub gaps: Vec<Gap>,
}

/// The gap an opening makes in its wall, and where its drawing stands: in quanta.
#[derive(Clone, Debug, PartialEq)]
pub struct Gap {
    pub id: u64,
    /// The wall it is in, by its id.
    pub wall: u64,
    pub kind: StoredKind,
    /// The gap: as wide as the opening along its wall, a little thicker than the wall across it.
    pub region: MultiPolygon,
    /// The middle of the opening, on its wall's line.
    pub middle: GridPoint,
    /// Its wall's direction, from the wall's start to its end (not of unit length).
    pub along: (i64, i64),
    /// How wide it is along its wall.
    pub width: i64,
    /// Its ends on its wall's line, from the wall's start.
    pub ends: (GridPoint, GridPoint),
    /// Whether it is open, closed or locked.
    pub state: StoredState,
    /// The floors of the rooms on its wall's left and right, looking from the wall's start to its end (`y` down).
    pub left: Option<FloorKind>,
    pub right: Option<FloorKind>,
    /// The side of its wall it faces ([`Opening::facing`]).
    pub faces: WallSide,
}

/// The side of `host`, its wall, that `o` faces, as [`Opening::facing`] has it.
pub fn facing(o: &PlanOpening, host: &PlanWall) -> WallSide {
    o.faces.unwrap_or(if host.left.is_some() { WallSide::Left } else { WallSide::Right })
}

pub fn stored_side(s: Side) -> WallSide {
    match s {
        Side::Left => WallSide::Left,
        Side::Right => WallSide::Right,
    }
}

fn side_of(s: WallSide) -> Side {
    match s {
        WallSide::Left => Side::Left,
        WallSide::Right => Side::Right,
    }
}

/// How thick a wall is drawn, in sub-cells: 5 of a cell's 16, a little under a third of a cell, centred on its line
/// (D-t), as thick as the openings' drawings' jambs.
pub const WALL_SUBS: i64 = 5;

/// A plan as a stored one gives it, without [`Plan::check`]: what [`drawn`] draws from. `format` checked the plan
/// whole when it read it, and a plan that is not one fails the walk of its faces, never drawn wrong.
fn unchecked(stored: &WallPlan) -> Plan {
    let mut plan = Plan::new();
    plan.wall_drawings = stored.walls.iter().filter_map(|w| w.drawn_as.clone().map(|item| (WallId(w.id), item))).collect();
    plan.room_drawings = stored.rooms.iter().filter_map(|r| r.drawn_as.clone().map(|item| (RoomId(r.id), item))).collect();
    plan.next_wall = stored.next_wall;
    plan.next_room = stored.next_room;
    plan.next_opening = stored.next_opening;
    plan.rooms = stored.rooms.iter().map(|r| (RoomId(r.id), Room { floor: floor_number(r.floor) })).collect();
    plan.walls = stored
        .walls
        .iter()
        .map(|w| {
            let wall = Wall {
                a: w.a,
                b: w.b,
                style: style_of(w.material),
                left: w.left.map(RoomId),
                right: w.right.map(RoomId),
                free: w.free,
                blocks: w.blocks,
                support: (w.support[0], w.support[1]),
            };
            (WallId(w.id), wall)
        })
        .collect();
    plan.openings = stored
        .openings
        .iter()
        .map(|o| {
            let (kind, state, faces) = (kind_of(o.kind), state_of(o.state), o.faces.map(side_of));
            (OpeningId(o.id), Opening { host: WallId(o.host), at: o.at, width: o.width, kind, state, faces })
        })
        .collect();
    plan
}

/// A band from `a` to `b` (quanta), `half` quanta to each side and past each end: four corners.
pub fn band(a: GridPoint, b: GridPoint, half: i64) -> Result<MultiPolygon, BattleError> {
    let (dx, dy) = (i128::from(b.x) - i128::from(a.x), i128::from(b.y) - i128::from(a.y));
    let len = i128::try_from(crate::grid::isqrt((dx * dx + dy * dy).unsigned_abs())).unwrap_or(i128::MAX).max(1);
    let h = i128::from(half);
    let (ex, ey) = (dx * h / len, dy * h / len);
    let at = |p: GridPoint, sx: i128, sy: i128| -> Result<GridPoint, BattleError> {
        let (x, y) = (i128::from(p.x) + sx, i128::from(p.y) + sy);
        match (i64::try_from(x), i64::try_from(y)) {
            (Ok(x), Ok(y)) => Ok(GridPoint::new(x, y)),
            _ => Err(BattleError::Coordinate { x: p.x, y: p.y }),
        }
    };
    let corners = [at(a, -ex - ey, -ey + ex)?, at(b, ex - ey, ey + ex)?, at(b, ex + ey, ey - ex)?, at(a, -ex + ey, -ey - ex)?];
    let ring = Ring::new(corners, &Limits::default())?;
    Ok(MultiPolygon::new([Polygon::new(ring, [])]))
}

/// Whether the drawing of an opening of `kind`, in a look with the colours for it, shows that it is `state`, where that is not how it stands when it is made.
pub fn state_shows(kind: StoredKind, state: StoredState) -> bool {
    match kind {
        StoredKind::Door | StoredKind::DoubleDoor | StoredKind::SecretDoor => true,
        StoredKind::Portcullis => state != StoredState::Locked,
        StoredKind::Window | StoredKind::Arch => state == StoredState::Closed,
    }
}

/// What `stored` is drawn as (see [`Drawn`]).
pub fn drawn(stored: &WallPlan) -> Result<Drawn, BattleError> {
    let q = stored.sub_quanta();
    let plan = unchecked(stored);
    let cycles = plan.cycles()?;
    let mut out = Drawn::default();
    for r in &stored.rooms {
        out.floors.push((r.id, r.floor, crate::plan::region_scaled(&cycles, RoomId(r.id), q)?));
    }
    let half = WALL_SUBS * q / 2;
    for w in &stored.walls {
        out.lines.push((crate::plan::scaled(w.a, q)?, crate::plan::scaled(w.b, q)?));
    }
    // Each wall its piece of the walls' band, mitred where walls meet; a piece that is no ring (a join folded on a
    // very short wall) is its plain band.
    for ((w, piece), &(a, b)) in stored.walls.iter().zip(crate::mitre::joined(&out.lines, half)).zip(&out.lines) {
        let region = match Ring::new(piece, &Limits::default()) {
            Ok(ring) => MultiPolygon::new([Polygon::new(ring, [])]),
            Err(_) => band(a, b, half)?,
        };
        out.walls.push((w.id, w.material, region));
    }
    for o in &stored.openings {
        let Some(w) = stored.wall(o.host) else { continue };
        let (qa, qb) = (crate::plan::scaled(w.a, q)?, crate::plan::scaled(w.b, q)?);
        let (s, e) = opening_ends(stored, o)?;
        if s != e {
            let floor = |room: Option<u64>| room.and_then(|r| stored.rooms.iter().find(|x| x.id == r)).map(|r| r.floor);
            let (dx, dy) = (i128::from(e.x) - i128::from(s.x), i128::from(e.y) - i128::from(s.y));
            let width = i64::try_from(crate::grid::isqrt((dx * dx + dy * dy).unsigned_abs())).unwrap_or(i64::MAX);
            // Between its ends, so in reach as they are.
            let mid = |a: i64, b: i64| i64::try_from((i128::from(a) + i128::from(b)) / 2).unwrap_or(a);
            let middle = GridPoint::new(mid(s.x, e.x), mid(s.y, e.y));
            out.gaps.push(Gap {
                id: o.id,
                wall: o.host,
                kind: o.kind,
                // A little wider than the wall, so no sliver of it shows across the gap.
                region: band_open(s, e, half + q / 2)?,
                middle,
                along: (qb.x.saturating_sub(qa.x), qb.y.saturating_sub(qa.y)),
                width,
                ends: (s, e),
                state: o.state,
                left: floor(w.left),
                right: floor(w.right),
                faces: facing(o, w),
            });
        }
    }
    Ok(out)
}

/// What things that stand on the floor keep off, in pieces that overlap: every wall as thick as it is drawn, and at
/// every opening one can go through (a window is none) its width and a cell deep on either side of its wall, where a
/// door swings and somebody stands.
pub fn kept_clear(stored: &WallPlan) -> Result<Vec<MultiPolygon>, BattleError> {
    kept_clear_near(stored, None)
}

/// [`kept_clear`]'s pieces that can come into `near` (a piece a little outside it may be among them), in the same
/// order; all of them for `None`.
pub fn kept_clear_near(stored: &WallPlan, near: Option<GridRect>) -> Result<Vec<MultiPolygon>, BattleError> {
    let q = stored.sub_quanta();
    // A wall's doorways lie along it, a cell deep on either side.
    let far = |w: &PlanWall| -> Result<bool, BattleError> {
        let Some(near) = near else { return Ok(false) };
        let (a, b, by) = (crate::plan::scaled(w.a, q)?, crate::plan::scaled(w.b, q)?, (crate::SUB + WALL_SUBS) * q);
        let least = GridPoint::new(a.x.min(b.x).saturating_sub(by), a.y.min(b.y).saturating_sub(by));
        let most = GridPoint::new(a.x.max(b.x).saturating_add(by), a.y.max(b.y).saturating_add(by));
        Ok(!GridRect::new(least, most).intersects(&near))
    };
    let mut out = Vec::new();
    for w in &stored.walls {
        if !far(w)? {
            out.push(band(crate::plan::scaled(w.a, q)?, crate::plan::scaled(w.b, q)?, WALL_SUBS * q / 2)?);
        }
    }
    for o in stored.openings.iter().filter(|o| o.kind != StoredKind::Window) {
        if let Some(w) = stored.wall(o.host)
            && far(w)?
        {
            continue;
        }
        let (s, e) = opening_ends(stored, o)?;
        if s != e {
            out.push(band_open(s, e, crate::SUB * q)?);
        }
    }
    Ok(out)
}

/// Where opening `o` of `stored` is drawn: its gap's two ends on its wall, in quanta, exactly as [`drawn`] places
/// them (`qa + t·(qb − qa)/length`, `t` sub-cells along the wall, its length rounded down); the origin twice when
/// it has no wall.
pub fn opening_ends(stored: &WallPlan, o: &PlanOpening) -> Result<(GridPoint, GridPoint), BattleError> {
    let q = stored.sub_quanta();
    let Some(w) = stored.wall(o.host) else { return Ok((GridPoint::new(0, 0), GridPoint::new(0, 0))) };
    let len = i128::from(crate::grid::length(w.a, w.b).max(1));
    let (qa, qb) = (crate::plan::scaled(w.a, q)?, crate::plan::scaled(w.b, q)?);
    let ends = |t: i64| -> Result<GridPoint, BattleError> {
        let f = |a: i64, b: i64| i128::from(a) + (i128::from(b) - i128::from(a)) * i128::from(t) / len;
        match (i64::try_from(f(qa.x, qb.x)), i64::try_from(f(qa.y, qb.y))) {
            (Ok(x), Ok(y)) => Ok(GridPoint::new(x, y)),
            _ => Err(BattleError::Coordinate { x: w.a.x, y: w.a.y }),
        }
    };
    Ok((ends(o.at)?, ends(o.at.saturating_add(o.width))?))
}

/// A band from `a` to `b`, `half` quanta to each side and not past its ends.
pub fn band_open(a: GridPoint, b: GridPoint, half: i64) -> Result<MultiPolygon, BattleError> {
    let (dx, dy) = (i128::from(b.x) - i128::from(a.x), i128::from(b.y) - i128::from(a.y));
    let len = i128::try_from(crate::grid::isqrt((dx * dx + dy * dy).unsigned_abs())).unwrap_or(i128::MAX).max(1);
    let h = i128::from(half);
    let (nx, ny) = (-dy * h / len, dx * h / len);
    let at = |p: GridPoint, sx: i128, sy: i128| -> Result<GridPoint, BattleError> {
        match (i64::try_from(i128::from(p.x) + sx), i64::try_from(i128::from(p.y) + sy)) {
            (Ok(x), Ok(y)) => Ok(GridPoint::new(x, y)),
            _ => Err(BattleError::Coordinate { x: p.x, y: p.y }),
        }
    };
    let ring = Ring::new([at(a, nx, ny)?, at(b, nx, ny)?, at(b, -nx, -ny)?, at(a, -nx, -ny)?], &Limits::default())?;
    Ok(MultiPolygon::new([Polygon::new(ring, [])]))
}
