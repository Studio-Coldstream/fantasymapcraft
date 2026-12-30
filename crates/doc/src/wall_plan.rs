//! A Battle map's wall plan (R7 §3, HP-10 model A): its walls, the rooms they bound and the openings on them, as one
//! planar arrangement on the map's grid. Walls are its edges, each with an id it keeps through splits and joins;
//! rooms are its faces, named by the walls round them (each wall names the room on either side of it); openings stand
//! on walls at an offset from the wall's start.
//!
//! **Coordinates** are in sub-cells, sixteenths of the plan's cell ([`SUB_PER_CELL`]), which is `2^cell_log2`
//! quanta, so a sub-cell is a whole number of quanta. Every point lies at most [`MAX_SUB`] sub-cells from the origin
//! on each axis, and inside the map's limits once scaled to quanta.
//!
//! **What this checks, and what it does not.** Reading checks the plan's shape: its lists and their caps, ids in
//! order, never reused and below the next ones the plan gives (each from 1 to [`MAX_PLAN_ID`]), every room and wall a wall or opening names present,
//! and its coordinates. That the walls meet only at their ends, that each room is one face and that every opening
//! fits on its wall is the `battle` crate's check (`battle::stored`), which `format` runs on every plan it reads
//! and on every patch that writes one: `doc` is below `battle` and cannot call it.
//!
//! **It lies in the Battle map's Walls layer**, one to a map: [`crate::Map::validate`] refuses a second, and so do
//! inserting, replacing and restoring an object.

use fantasymapcraft_base::Limits;
use fantasymapcraft_geom::GridPoint;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::DocError;
use crate::check::{bounded_list, count, point, stored_struct};

/// Sub-cells to a cell (HP-10 decision D-g).
pub const SUB_PER_CELL: i64 = 16;
/// The farthest a point may lie from the origin on each axis, in sub-cells (`battle::MAX_COORD`).
pub const MAX_SUB: i64 = 1 << 16;
/// The smallest cell, `2^4` quanta, so a sub-cell is at least one quantum.
pub const MIN_CELL_LOG2: u32 = 4;
/// The largest cell, `2^30` quanta (about the widest extent the limits allow).
pub const MAX_CELL_LOG2: u32 = 30;
/// The most walls of a plan (`battle::plan::MAX_WALLS`).
pub const MAX_PLAN_WALLS: u64 = 4096;
/// The most rooms of a plan: every room has walls of its own.
pub const MAX_PLAN_ROOMS: u64 = MAX_PLAN_WALLS;
/// The most openings of a plan (`battle::plan::MAX_OPENINGS`).
pub const MAX_PLAN_OPENINGS: u64 = 1024;
/// The largest next id a plan may hold, of each kind: `2^53`, so every id is exact as a JSON number in any reader.
/// An edit that would give it is refused, so no counter passes it and none wraps round.
pub const MAX_PLAN_ID: u64 = 1 << 53;

bounded_list!(plan_walls, "wall plan walls", MAX_PLAN_WALLS);
bounded_list!(plan_rooms, "wall plan rooms", MAX_PLAN_ROOMS);
bounded_list!(plan_openings, "wall plan openings", MAX_PLAN_OPENINGS);

/// What a wall is built of.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum WallMaterial {
    Stone,
    Timber,
}

/// What a room's floor is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum FloorKind {
    Flagstone,
    Planks,
    Dirt,
    Grass,
}

/// What an opening is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum OpeningKind {
    Door,
    DoubleDoor,
    SecretDoor,
    Window,
    Arch,
    Portcullis,
}

/// Whether an opening stands open, shut or locked.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum OpeningState {
    Closed,
    Open,
    Locked,
}

/// Serde for a pair of points, `[[x, y], [x, y]]`.
mod pair {
    use fantasymapcraft_geom::GridPoint;
    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    pub fn serialize<S: Serializer>(p: &[GridPoint; 2], s: S) -> Result<S::Ok, S::Error> {
        [[p[0].x, p[0].y], [p[1].x, p[1].y]].serialize(s)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<[GridPoint; 2], D::Error> {
        let [[ax, ay], [bx, by]] = <[[i64; 2]; 2]>::deserialize(d)?;
        Ok([GridPoint::new(ax, ay), GridPoint::new(bx, by)])
    }
}

/// One straight wall from `a` to `b`. `left` is the room on the side where `(b − a) × (p − a) > 0`, `right` the one
/// on the other.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PlanWall {
    #[schemars(range(min = 1))]
    pub id: u64,
    #[serde(with = "point")]
    #[schemars(with = "[i64; 2]", inner(range(min = -MAX_SUB, max = MAX_SUB)))]
    pub a: GridPoint,
    #[serde(with = "point")]
    #[schemars(with = "[i64; 2]", inner(range(min = -MAX_SUB, max = MAX_SUB)))]
    pub b: GridPoint,
    /// The line it was drawn along, which its corners keep within half a sub-cell of on each axis.
    #[serde(with = "pair")]
    #[schemars(with = "[[i64; 2]; 2]", inner(inner(range(min = -MAX_SUB, max = MAX_SUB))))]
    pub support: [GridPoint; 2],
    pub material: WallMaterial,
    /// A thing of a pack it is drawn as; what is named beside it decides what it does, and is drawn where that cannot be.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub drawn_as: Option<crate::PackItemRef>,
    /// Whether it blocks sight, light and movement.
    pub blocks: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(range(min = 1))]
    pub left: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(range(min = 1))]
    pub right: Option<u64>,
    /// Drawn on its own: it stays with no room beside it, and splits no room.
    pub free: bool,
}

/// A room: the face whose walls name it, with its floor.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PlanRoom {
    #[schemars(range(min = 1))]
    pub id: u64,
    pub floor: FloorKind,
    /// A thing of a pack it is drawn as; what is named beside it decides what it does, and is drawn where that cannot be.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub drawn_as: Option<crate::PackItemRef>,
}

/// A side of a wall, looking from its start to its end: `left` is where [`PlanWall::left`]'s room is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum WallSide {
    Left,
    Right,
}

/// An opening on wall `host`, `at` sub-cells from its start, `width` wide along it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PlanOpening {
    #[schemars(range(min = 1))]
    pub id: u64,
    #[schemars(range(min = 1))]
    pub host: u64,
    #[schemars(range(min = 0, max = 2 * MAX_SUB))]
    pub at: i64,
    #[schemars(range(min = 1, max = 2 * MAX_SUB))]
    pub width: i64,
    pub kind: OpeningKind,
    pub state: OpeningState,
    /// The side of its wall it faces: where a door swings and a secret door has its mark, and away from a window's sill. Left out, the
    /// room on the wall's left, or where there is none, the right.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub faces: Option<WallSide>,
}

stored_struct! {
    /// A wall plan (see the [module](self) docs).
    #[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
    #[serde(deny_unknown_fields)]
    pub struct WallPlan via RawWallPlan = "RawWallPlan", checked |p| p.validate();
    {
        /// The plan's cell, `2^cell_log2` quanta, [`MIN_CELL_LOG2`] to [`MAX_CELL_LOG2`].
        #[schemars(range(min = MIN_CELL_LOG2, max = MAX_CELL_LOG2))]
        pub cell_log2: u32,
        /// At most [`MAX_PLAN_WALLS`], by id.
        #[serde(deserialize_with = "plan_walls")]
        #[schemars(length(max = MAX_PLAN_WALLS))]
        pub walls: Vec<PlanWall>,
        /// At most [`MAX_PLAN_ROOMS`], by id.
        #[serde(deserialize_with = "plan_rooms")]
        #[schemars(length(max = MAX_PLAN_ROOMS))]
        pub rooms: Vec<PlanRoom>,
        /// At most [`MAX_PLAN_OPENINGS`], by id.
        #[serde(deserialize_with = "plan_openings")]
        #[schemars(length(max = MAX_PLAN_OPENINGS))]
        pub openings: Vec<PlanOpening>,
        /// The ids the plan gives next: each above every id of its kind it has, so none is given twice.
        #[schemars(range(min = 1, max = MAX_PLAN_ID))]
        pub next_wall: u64,
        #[schemars(range(min = 1, max = MAX_PLAN_ID))]
        pub next_room: u64,
        #[schemars(range(min = 1, max = MAX_PLAN_ID))]
        pub next_opening: u64,
    }
}

/// Whether `ids` rise strictly, from 1, below `next`.
fn in_order(mut ids: impl Iterator<Item = u64>, next: u64) -> bool {
    let mut last = 0;
    ids.all(|id| {
        let ok = id > last && id < next;
        last = id;
        ok
    })
}

fn broken(what: &'static str) -> DocError {
    DocError::WallPlan { what }
}

impl WallPlan {
    /// An empty plan on a cell of `2^cell_log2` quanta.
    pub fn empty(cell_log2: u32) -> WallPlan {
        WallPlan { cell_log2, walls: Vec::new(), rooms: Vec::new(), openings: Vec::new(), next_wall: 1, next_room: 1, next_opening: 1 }
    }

    /// A sub-cell's side in quanta.
    pub fn sub_quanta(&self) -> i64 {
        1i64 << self.cell_log2.saturating_sub(MIN_CELL_LOG2).min(MAX_CELL_LOG2)
    }

    /// The wall with id `id`.
    pub fn wall(&self, id: u64) -> Option<&PlanWall> {
        self.walls.binary_search_by_key(&id, |w| w.id).ok().and_then(|i| self.walls.get(i))
    }

    fn has_room(&self, id: u64) -> bool {
        self.rooms.binary_search_by_key(&id, |r| r.id).is_ok()
    }

    /// Checks the plan's shape (see the [module](self) docs); the coordinates against the map's limits are
    /// [`WallPlan::check_limits`]'s.
    pub fn validate(&self) -> Result<(), DocError> {
        if !(MIN_CELL_LOG2..=MAX_CELL_LOG2).contains(&self.cell_log2) {
            return Err(DocError::OutOfRange { field: "wall plan cell" });
        }
        count("wall plan walls", self.walls.len(), 0, MAX_PLAN_WALLS)?;
        count("wall plan rooms", self.rooms.len(), 0, MAX_PLAN_ROOMS)?;
        count("wall plan openings", self.openings.len(), 0, MAX_PLAN_OPENINGS)?;
        if ![self.next_wall, self.next_room, self.next_opening].iter().all(|n| (1..=MAX_PLAN_ID).contains(n)) {
            return Err(DocError::OutOfRange { field: "wall plan next id" });
        }
        if !in_order(self.walls.iter().map(|w| w.id), self.next_wall) {
            return Err(broken("its walls' ids are not in order, are reused or are not below the next one"));
        }
        if !in_order(self.rooms.iter().map(|r| r.id), self.next_room) {
            return Err(broken("its rooms' ids are not in order, are reused or are not below the next one"));
        }
        if !in_order(self.openings.iter().map(|o| o.id), self.next_opening) {
            return Err(broken("its openings' ids are not in order, are reused or are not below the next one"));
        }
        let near = |p: &GridPoint| (-MAX_SUB..=MAX_SUB).contains(&p.x) && (-MAX_SUB..=MAX_SUB).contains(&p.y);
        for w in &self.walls {
            if ![w.a, w.b, w.support[0], w.support[1]].iter().all(near) {
                return Err(DocError::OutOfRange { field: "wall plan point" });
            }
            if w.a == w.b || w.support[0] == w.support[1] {
                return Err(broken("a wall or its line has no length"));
            }
            if w.left.is_some() && w.left == w.right {
                return Err(broken("a wall has one room on both sides"));
            }
            if w.left.is_none() && w.right.is_none() && !w.free {
                return Err(broken("a wall bounds no room and is not freestanding"));
            }
            if [w.left, w.right].into_iter().flatten().any(|r| !self.has_room(r)) {
                return Err(broken("a wall names a room the plan does not have"));
            }
        }
        for o in &self.openings {
            if self.wall(o.host).is_none() {
                return Err(broken("an opening stands on a wall the plan does not have"));
            }
            if o.width <= 0 || o.width > 2 * MAX_SUB || o.at < 0 || o.at > 2 * MAX_SUB {
                return Err(DocError::OutOfRange { field: "wall plan opening" });
            }
        }
        Ok(())
    }

    /// Checks every point, scaled to quanta, against the map's limits.
    pub fn check_limits(&self, limits: &Limits) -> Result<(), DocError> {
        let q = self.sub_quanta();
        let scaled = |p: GridPoint| match (p.x.checked_mul(q), p.y.checked_mul(q)) {
            (Some(x), Some(y)) => GridPoint::new(x, y).check(limits).map_err(DocError::from),
            _ => Err(DocError::OutOfRange { field: "wall plan point" }),
        };
        self.walls.iter().flat_map(|w| [w.a, w.b, w.support[0], w.support[1]]).try_for_each(scaled)
    }
}

impl WallPlan {
    pub fn drawing_refs(&self) -> impl Iterator<Item = &crate::PackItemRef> {
        self.walls.iter().filter_map(|w| w.drawn_as.as_ref()).chain(self.rooms.iter().filter_map(|r| r.drawn_as.as_ref()))
    }
}
