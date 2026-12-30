//! `battle.room`, `battle.wall`, `battle.opening`, `battle.slide`, `battle.delete`, and joining and cutting rooms:
//! `battle.merge`, `battle.cut`, `battle.split`, `battle.move_corner` (R7 §3 and B8, HP-10 model A): a Battle map's
//! rooms, walls and openings, kept as one wall plan (`doc::WallPlan`) in its Walls layer.
//!
//! Each command reads the map's plan (an empty one when it has none yet), does one of `battle`'s operations on it
//! and writes the whole plan back, one undo step: undo gives back every id and every attachment as they were. Walls
//! keep their ids through splits and joins (`battle::ops`); what the operation did to them (walls added, split,
//! joined, taken away, rooms new and gone) is in the result, and anything it did that was not asked (an opening
//! moved along its wall to fit, one that went with its wall) is said.
//!
//! **Where points lie.** Points are given in map units and stand at the nearest sixteenth of a cell (a sub-cell,
//! decision D-g), whatever lies between; offsets and widths along a wall are rounded the same way. The cell is the
//! map's grid's, or [`fantasymapcraft_doc::map::DEFAULT_CELL_LOG2`]'s when the map has none, kept by the plan from its first room or wall.
//!
//! **Not yet**: the state of a window or an arch, and that a portcullis is locked, do not show, said when one is set.

use fantasymapcraft_base::{Message, ObjectId};
use fantasymapcraft_battle::{BattleError, OpeningId, Plan, Report, RoomId, Said, WallId, ops, stored};
use fantasymapcraft_doc::{CoreKind, Map, ObjectContent, Payload, WallPlan, wall_plan};
use fantasymapcraft_engine::tool::{Area, Effects, ModeSet, Outcome, ParamLimits, ParamType, Params, Status, ToolSpec, parse_params};
use fantasymapcraft_engine::{Authority, Key, Keys, ReadWriteSet, ToolError, Tx};
use fantasymapcraft_format::Patch;
use fantasymapcraft_geom::{GridPoint, GridRect};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::line::{Point, failed, grid, lit, target_layer};

/// The most points a room's outline or a wall's line takes (`battle`'s cap).
pub const MAX_POINTS: usize = 4096;
/// What the drawing does not show (AGENTS.md rule 15), as the list says it (`derive::Notice::OpeningStateNotShown`).
const UNSHOWN: &str =
    "An opening's state is kept but does not show: a window or an arch looks the same open, shut or locked, and a locked portcullis as a shut one.";
/// The name a plan is made with.
const PLAN_NAME: &str = "Rooms and walls";

pub const SPECS: &[ToolSpec] = &[
    ToolSpec {
        id: "battle.delete",
        title: "Delete a room, wall or opening",
        summary: "Deletes one room, several rooms, a freestanding wall or an opening of a Battle map, in one undo step; `with` names objects to delete along with `rooms`. A room's walls go with it but those it shares with another room, which stay with their ids and openings. A wall that is part of a room's outline is refused: delete the room. Openings on walls that go are said.",
        beginner: "Remove a room, a wall or a door.",
        area: Area::Battle,
        modes: ModeSet::BATTLE,
        effects: Effects::EDITS,
        params: Params::of::<DeleteParams>(),
        limits: ParamLimits::SMALL,
        status: Status::Ready,
        deps: delete_deps,
        run: delete,
    },
    ToolSpec {
        id: "battle.merge",
        title: "Join two rooms",
        summary: "Joins two rooms of a Battle map that share a wall into one, in one undo step: the walls between them go, with any door or window in them (said, and back on undo); the joined room keeps the lower id, every other wall its id, and the floor of the room with more ground (the first named on a tie) or the one asked for, said.",
        beginner: "Make two rooms one by taking away the wall between them.",
        area: Area::Battle,
        modes: ModeSet::BATTLE,
        effects: Effects::EDITS,
        params: Params::of::<MergeParams>(),
        limits: ParamLimits::SMALL,
        status: Status::Ready,
        deps,
        run: merge,
    },
    ToolSpec {
        id: "battle.move_corner",
        title: "Move a room's corner",
        summary: "Moves a corner of a Battle map's plan, with every wall that ends there, in one undo step: each wall keeps its id, material and openings (an opening moved to fit is said). Refused when a room would fold over itself or over another.",
        beginner: "Drag a corner of a room somewhere else.",
        area: Area::Battle,
        modes: ModeSet::BATTLE,
        effects: Effects::EDITS,
        params: Params::of::<MoveCornerParams>(),
        limits: ParamLimits::SMALL,
        status: Status::Ready,
        deps,
        run: move_corner,
    },
    ToolSpec {
        id: "battle.opening",
        title: "Place a door or window",
        summary: "Places a door, double door, secret door, window, arch or portcullis on a wall of a Battle map, at a distance along it from its start, moved along the wall to fit (said), facing the side `toward` is on. It goes with its wall and comes back with it on undo.",
        beginner: "Put a door or window in a wall.",
        area: Area::Battle,
        modes: ModeSet::BATTLE,
        effects: Effects::EDITS,
        params: Params::of::<OpeningParams>(),
        limits: ParamLimits::SMALL,
        status: Status::Ready,
        deps,
        run: opening,
    },
    ToolSpec {
        id: "battle.cut",
        title: "Cut a shape out of a room",
        summary: "Cuts an outline out of a room of a Battle map, in one undo step: new walls along the cut, walls inside it go with their doors and windows (said, and back on undo), walls it crosses are split there. A room cut in pieces keeps its id on the largest; the others are new rooms. A cut over all of the room removes it; one that would leave a part too thin for the grid is refused.",
        beginner: "Take a corner or a piece out of a room.",
        area: Area::Battle,
        modes: ModeSet::BATTLE,
        effects: Effects::EDITS,
        params: Params::of::<CutParams>(),
        limits: ParamLimits::SMALL,
        status: Status::Ready,
        deps,
        run: cut,
    },
    ToolSpec {
        id: "battle.restyle",
        title: "Change walls or a floor",
        summary: "Changes a wall of a Battle map, alone, to stone or timber, or whether it blocks sight and movement; or a room's floor, the material of every wall round it, or both; in one undo step. Doors and windows stay. Refused when it is already so.",
        beginner: "Make a wall stone or timber, or give a room another floor.",
        area: Area::Battle,
        modes: ModeSet::BATTLE,
        effects: Effects::EDITS,
        params: Params::of::<RestyleParams>(),
        limits: ParamLimits::SMALL,
        status: Status::Ready,
        deps,
        run: restyle,
    },
    ToolSpec {
        id: "battle.room",
        title: "Draw a room",
        summary: "Draws a room on a Battle map by its corners, with a floor and walls round it. Where it meets another room the two share the wall there; it may not cover another room's ground. Walls that are split keep their id on one part.",
        beginner: "Click the corners of a room.",
        area: Area::Battle,
        modes: ModeSet::BATTLE,
        effects: Effects::EDITS,
        params: Params::of::<RoomParams>(),
        limits: ParamLimits::SMALL,
        status: Status::Ready,
        deps,
        run: room,
    },
    ToolSpec {
        id: "battle.set_opening",
        title: "Change a door or window",
        summary: "Makes an opening of a Battle map another kind (a door a window, say), sets it shut, open or locked, or turns it to face the other side of its wall, in one undo step; it keeps its wall, place and width. Refused when it is already so.",
        beginner: "Open, shut, lock or turn a door, or make it a window or an arch.",
        area: Area::Battle,
        modes: ModeSet::BATTLE,
        effects: Effects::EDITS,
        params: Params::of::<SetOpeningParams>(),
        limits: ParamLimits::SMALL,
        status: Status::Ready,
        deps,
        run: set_opening,
    },
    ToolSpec {
        id: "battle.slide",
        title: "Slide a door or window",
        summary: "Slides an opening of a Battle map along its wall to a new distance from the wall's start, in one undo step; it stays on its wall, moved back to fit when it would run past an end (said).",
        beginner: "Move a door along its wall.",
        area: Area::Battle,
        modes: ModeSet::BATTLE,
        effects: Effects::EDITS,
        params: Params::of::<SlideParams>(),
        limits: ParamLimits::SMALL,
        status: Status::Ready,
        deps,
        run: slide,
    },
    ToolSpec {
        id: "battle.split",
        title: "Split a room",
        summary: "Splits a room of a Battle map in two along a line across it, in one undo step: new walls where the line crosses the room; the part with more ground keeps the room's id, the other is a new room with the same floor. Refused when the line does not divide the room.",
        beginner: "Put a wall across a room to make two rooms.",
        area: Area::Battle,
        modes: ModeSet::BATTLE,
        effects: Effects::EDITS,
        params: Params::of::<SplitParams>(),
        limits: ParamLimits::SMALL,
        status: Status::Ready,
        deps,
        run: split,
    },
    ToolSpec {
        id: "battle.wall",
        title: "Draw a wall",
        summary: "Draws a freestanding wall on a Battle map along steps. It divides no room: the rooms keep their ground on both sides of it, and it stays when a room beside it goes.",
        beginner: "Click points to build a wall.",
        area: Area::Battle,
        modes: ModeSet::BATTLE,
        effects: Effects::EDITS,
        params: Params::of::<WallParams>(),
        limits: ParamLimits::SMALL,
        status: Status::Ready,
        deps,
        run: wall,
    },
];

/// What a wall is built of.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Material {
    #[default]
    Stone,
    Timber,
}

/// What a room's floor is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Floor {
    #[default]
    Flagstone,
    Planks,
    Dirt,
    Grass,
}

/// What an opening is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    #[default]
    Door,
    DoubleDoor,
    SecretDoor,
    Window,
    Arch,
    Portcullis,
}

/// Whether an opening stands shut, open or locked.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum State {
    #[default]
    Closed,
    Open,
    Locked,
}

/// `battle.room`'s parameters.
#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RoomParams {
    /// 3 to 4096 corners in map units, either way round, each at the nearest sixteenth of a cell.
    pub corners: Vec<Point>,
    /// Its walls' material; stone when left out.
    #[serde(default)]
    pub material: Material,
    /// Its floor; flagstone when left out.
    #[serde(default)]
    pub floor: Floor,
}

/// `battle.wall`'s parameters.
#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct WallParams {
    /// 2 to 4096 points in map units, joined by straight stretches, each at the nearest sixteenth of a cell.
    pub steps: Vec<Point>,
    /// Stone when left out.
    #[serde(default)]
    pub material: Material,
    /// Whether it blocks sight, light and movement; a low wall or a railing does not. True when left out.
    #[serde(default = "yes")]
    pub blocks: bool,
}

fn yes() -> bool {
    true
}

/// A floor as the plan numbers it.
fn floor_number(f: Floor) -> u32 {
    stored::floor_number(match f {
        Floor::Flagstone => fantasymapcraft_doc::FloorKind::Flagstone,
        Floor::Planks => fantasymapcraft_doc::FloorKind::Planks,
        Floor::Dirt => fantasymapcraft_doc::FloorKind::Dirt,
        Floor::Grass => fantasymapcraft_doc::FloorKind::Grass,
    })
}

/// `battle.opening`'s parameters.
#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct OpeningParams {
    /// The wall's id in the plan, as `battle.room` and `battle.wall` give them.
    pub wall: u64,
    /// How far along the wall from its start the opening begins, in map units, 0 or more.
    #[serde(default)]
    pub at: f64,
    /// How wide it is, in map units, more than 0; one cell when left out.
    #[serde(default)]
    pub width: Option<f64>,
    /// A door when left out.
    #[serde(default)]
    pub kind: Kind,
    /// Shut when left out.
    #[serde(default)]
    pub state: State,
    /// A point in map units on the side of the wall it faces: where a door swings, and the inside of a window. Left out, the room beside
    /// the wall; between two rooms, the one on the wall's left.
    #[serde(default)]
    pub toward: Option<Point>,
}

/// `battle.set_opening`'s parameters: a kind, a state, a side to face, or several of them.
#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SetOpeningParams {
    /// The opening's id in the plan, as `battle.opening` gives it.
    pub opening: u64,
    /// Its kind now; unchanged when left out.
    #[serde(default)]
    pub kind: Option<Kind>,
    /// Its state now; unchanged when left out.
    #[serde(default)]
    pub state: Option<State>,
    /// A point in map units on the side of its wall it faces now; unchanged when left out.
    #[serde(default)]
    pub toward: Option<Point>,
}

/// `battle.restyle`'s parameters: one wall or some rooms, and what they are now; what is left out stays.
#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RestyleParams {
    /// The wall to change, by its id in the plan: this one or `room`.
    #[serde(default)]
    pub wall: Option<u64>,
    /// The room to change, by its id in the plan.
    #[serde(default)]
    pub room: Option<u64>,
    /// Several rooms to change alike, by their ids in the plan, in place of `room`.
    #[serde(default)]
    pub rooms: Option<Vec<u64>>,
    /// What the wall, or every wall round the room (those it shares with other rooms too), is built of now.
    #[serde(default)]
    pub material: Option<Material>,
    /// The room's floor now; only with `room`.
    #[serde(default)]
    pub floor: Option<Floor>,
    /// Whether the wall blocks sight, light and movement now; only with `wall`.
    #[serde(default)]
    pub blocks: Option<bool>,
}

/// `battle.slide`'s parameters.
#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SlideParams {
    /// The opening's id in the plan, as `battle.opening` gives it.
    pub opening: u64,
    /// How far along its wall from the wall's start it begins now, in map units, 0 or more.
    pub at: f64,
}

/// `battle.merge`'s parameters.
#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MergeParams {
    /// A room's id in the plan.
    pub room: u64,
    /// The id of a room that shares a wall with it.
    pub with: u64,
    /// The joined room's floor; when left out, that of the room with more ground (`room`'s on a tie).
    #[serde(default)]
    pub floor: Option<Floor>,
}

/// `battle.cut`'s parameters.
#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CutParams {
    /// The room's id in the plan.
    pub room: u64,
    /// 3 to 4096 corners of the shape to cut out, in map units, either way round, each at the nearest sixteenth of a
    /// cell.
    pub outline: Vec<Point>,
    /// The new walls' material; stone when left out.
    #[serde(default)]
    pub material: Material,
}

/// `battle.split`'s parameters.
#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SplitParams {
    /// The room's id in the plan.
    pub room: u64,
    /// 2 to 4096 points of the line across it, in map units, each at the nearest sixteenth of a cell.
    pub line: Vec<Point>,
    /// The new walls' material; stone when left out.
    #[serde(default)]
    pub material: Material,
}

/// `battle.move_corner`'s parameters.
#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MoveCornerParams {
    /// The corner, in map units: the plan's corner at the nearest sixteenth of a cell.
    pub from: Point,
    /// Where it goes, in map units, at the nearest sixteenth of a cell.
    pub to: Point,
}

/// `battle.delete`'s parameters: exactly one of them.
#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DeleteParams {
    /// A room's id in the plan.
    #[serde(default)]
    pub room: Option<u64>,
    /// Several rooms' ids in the plan.
    #[serde(default)]
    pub rooms: Option<Vec<u64>>,
    /// With `rooms`: objects to delete in the same step, at most 1024.
    #[serde(default)]
    pub with: Vec<u64>,
    /// A freestanding wall's id in the plan.
    #[serde(default)]
    pub wall: Option<u64>,
    /// An opening's id in the plan.
    #[serde(default)]
    pub opening: Option<u64>,
}

fn check_points(name: &'static str, points: &[Point], least: usize) -> Result<(), ToolError> {
    if points.len() < least || points.len() > MAX_POINTS {
        return Err(if least == 3 {
            fantasymapcraft_engine::invalid!(name, "must hold 3 to 4096 points")
        } else {
            fantasymapcraft_engine::invalid!(name, "must hold 2 to 4096 points")
        });
    }
    if points.iter().flatten().any(|v| !v.is_finite()) {
        return Err(fantasymapcraft_engine::invalid!(name, "must hold finite numbers"));
    }
    Ok(())
}

impl ParamType for RoomParams {
    fn check(&self) -> Result<(), ToolError> {
        check_points("corners", &self.corners, 3)
    }
}

impl ParamType for WallParams {
    fn check(&self) -> Result<(), ToolError> {
        check_points("steps", &self.steps, 2)
    }
}

impl ParamType for OpeningParams {
    fn check(&self) -> Result<(), ToolError> {
        if !(self.at.is_finite() && self.at >= 0.0) {
            return Err(fantasymapcraft_engine::invalid!("at", "must be 0 or more"));
        }
        if self.width.is_some_and(|w| !(w.is_finite() && w > 0.0)) {
            return Err(fantasymapcraft_engine::invalid!("width", "must be more than 0"));
        }
        check_toward(self.toward)
    }
}

fn check_toward(toward: Option<Point>) -> Result<(), ToolError> {
    if toward.is_some_and(|p| p.iter().any(|v| !v.is_finite())) {
        return Err(fantasymapcraft_engine::invalid!("toward", "must hold finite numbers"));
    }
    Ok(())
}

impl ParamType for SlideParams {
    fn check(&self) -> Result<(), ToolError> {
        if !(self.at.is_finite() && self.at >= 0.0) {
            return Err(fantasymapcraft_engine::invalid!("at", "must be 0 or more"));
        }
        Ok(())
    }
}

impl ParamType for SetOpeningParams {
    fn check(&self) -> Result<(), ToolError> {
        if self.kind.is_none() && self.state.is_none() && self.toward.is_none() {
            return Err(fantasymapcraft_engine::invalid!("kind", "give a kind, a state or a point it faces"));
        }
        check_toward(self.toward)
    }
}

impl ParamType for RestyleParams {
    fn check(&self) -> Result<(), ToolError> {
        let some = self.room.is_some() || self.rooms.is_some();
        if [self.wall.is_some(), self.room.is_some(), self.rooms.is_some()].iter().filter(|g| **g).count() != 1 {
            return Err(fantasymapcraft_engine::invalid!("wall", "give exactly one of `wall`, `room` and `rooms`"));
        }
        if self.wall.is_some() && self.floor.is_some() {
            return Err(fantasymapcraft_engine::invalid!("floor", "goes with `room`: a wall has no floor"));
        }
        if some && self.blocks.is_some() {
            return Err(fantasymapcraft_engine::invalid!("blocks", "goes with `wall`"));
        }
        if self.material.is_none() && self.floor.is_none() && self.blocks.is_none() {
            return Err(fantasymapcraft_engine::invalid!("material", "give what is to change: `material`, `floor` or `blocks`"));
        }
        self.rooms.as_deref().map_or(Ok(()), crate::room_carry::some_rooms)
    }
}

impl ParamType for MergeParams {
    fn check(&self) -> Result<(), ToolError> {
        Ok(())
    }
}

impl ParamType for CutParams {
    fn check(&self) -> Result<(), ToolError> {
        check_points("outline", &self.outline, 3)
    }
}

impl ParamType for SplitParams {
    fn check(&self) -> Result<(), ToolError> {
        check_points("line", &self.line, 2)
    }
}

impl ParamType for MoveCornerParams {
    fn check(&self) -> Result<(), ToolError> {
        check_points("from", &[self.from], 1)?;
        check_points("to", &[self.to], 1)
    }
}

impl ParamType for DeleteParams {
    fn check(&self) -> Result<(), ToolError> {
        let given = [self.room, self.wall, self.opening].iter().filter(|v| v.is_some()).count() + usize::from(self.rooms.is_some());
        if given != 1 {
            return Err(fantasymapcraft_engine::invalid!("room", "give exactly one of `room`, `rooms`, `wall` and `opening`"));
        }
        if self.rooms.is_none() && !self.with.is_empty() {
            return Err(fantasymapcraft_engine::invalid!("with", "goes with `rooms`"));
        }
        crate::object::ids(&self.with, true)?;
        self.rooms.as_deref().map_or(Ok(()), crate::room_carry::some_rooms)
    }
}

fn deps(_: &Value, map: Option<&Map>) -> ReadWriteSet {
    let plan = map.and_then(|m| found(m)).map(|(id, _)| Key::Object(id));
    ReadWriteSet::edits(Keys::of([Key::Core(CoreKind::BattleWalls)].into_iter().chain(plan)), 1)
}

/// [`deps`]; with objects to delete too, anything may refer to them.
fn delete_deps(params: &Value, map: Option<&Map>) -> ReadWriteSet {
    if params.get("with").and_then(Value::as_array).is_some_and(|w| !w.is_empty()) { ReadWriteSet::edits(Keys::whole_map(), 1) } else { deps(params, map) }
}

/// The map's wall plan with its object, if it has one: the first in the Walls layer (the commands keep one).
fn found(map: &Map) -> Option<(ObjectId, &WallPlan)> {
    crate::houses::town::objects_of(map, &[CoreKind::BattleWalls]).find_map(|(id, _, _)| match map.object(id).map(|o| o.payload()) {
        Some(Payload::WallPlan(p)) => Some((id, p)),
        _ => None,
    })
}

/// A plan read for an edit: its object (none yet: an empty plan on the map's cell) and the plan.
pub(crate) struct Current {
    pub(crate) object: Option<ObjectId>,
    pub(crate) cell_log2: u32,
    pub(crate) plan: Plan,
}

pub(crate) fn refused(e: &BattleError) -> ToolError {
    failed(e)
}

/// The map's wall plan read for an edit, refused when it or its layer is locked, or when one of `layers` (the layer
/// what the edit changes is drawn in: Floors for a room, Openings for a door or window) is.
pub(crate) fn current(map: &Map, layers: &[CoreKind]) -> Result<Current, ToolError> {
    for &kind in layers {
        if map.layer(kind).is_some_and(|c| c.locked) {
            return Err(ToolError::Failed(match kind {
                CoreKind::BattleOpenings => Message::new("The Openings layer is locked: its doors and windows cannot be changed."),
                _ => Message::new("The Floors layer is locked: its rooms cannot be changed."),
            }));
        }
    }
    match found(map) {
        Some((id, stored)) => {
            if let Some(refused) = crate::object_edit::lock_on(map, id) {
                let itself = map.object(id).is_some_and(|o| o.locked());
                return Err(if itself { ToolError::Failed(Message::new("The rooms and walls are locked.")) } else { refused });
            }
            Ok(Current { object: Some(id), cell_log2: stored.cell_log2, plan: stored::read(stored).map_err(|e| refused(&e))? })
        }
        None => {
            let log2 = map
                .meta()
                .grid
                .map(|g| g.size.log2())
                .unwrap_or(fantasymapcraft_doc::map::DEFAULT_CELL_LOG2)
                .clamp(wall_plan::MIN_CELL_LOG2, wall_plan::MAX_CELL_LOG2);
            Ok(Current { object: None, cell_log2: log2, plan: Plan::new() })
        }
    }
}

/// A sub-cell's side in quanta, for a plan on cells of `2^log2` quanta.
pub(crate) fn sub_quanta(log2: u32) -> i64 {
    WallPlan::empty(log2).sub_quanta()
}

/// `q` quanta in whole sub-cells, to the nearest, halves up.
fn to_sub(q: i64, sub: i64) -> i64 {
    let n = (i128::from(q) * 2 + i128::from(sub)).div_euclid(2 * i128::from(sub.max(1)));
    i64::try_from(n).unwrap_or(if n < 0 { i64::MIN } else { i64::MAX })
}

/// A point in map units at the nearest sub-cell.
pub(crate) fn sub_point(map: &Map, cur: &Current, p: Point) -> Result<GridPoint, ToolError> {
    let q = grid(map, p)?;
    let sub = sub_quanta(cur.cell_log2);
    Ok(GridPoint::new(to_sub(q.x, sub), to_sub(q.y, sub)))
}

/// A point in map units on the map's nearest sixteenth of a cell, in quanta: where the plan's corners stand, for an area
/// of ground that is to lie along them ([`crate::surface`]).
pub(crate) fn on_sixteenths(map: &Map, p: Point) -> Result<GridPoint, ToolError> {
    let q = grid(map, p)?;
    let sub = found(map).map_or(map.cell_side() / 16, |(_, plan)| plan.sub_quanta()).max(1);
    let at = |v: i64| to_sub(v, sub).saturating_mul(sub);
    Ok(GridPoint::new(at(q.x), at(q.y)))
}

/// The floor of each room of the map, with its id, to its walls' lines; none on a map with no plan.
pub(crate) fn floors_of(map: &Map) -> Result<Vec<(u64, fantasymapcraft_geom::MultiPolygon)>, ToolError> {
    let Some((_, plan)) = found(map) else { return Ok(Vec::new()) };
    Ok(stored::drawn(plan).map_err(|e| refused(&e))?.floors.into_iter().map(|(id, _, floor)| (id, floor)).collect())
}

/// A length in map units, in whole sub-cells, to the nearest.
fn sub_length(cur: &Current, mu: f64) -> i64 {
    let q = mu * fantasymapcraft_base::QUANTA_PER_MU as f64;
    let sub = sub_quanta(cur.cell_log2) as f64;
    let n = (q / sub).round();
    if n.is_finite() { n.clamp(0.0, (2 * wall_plan::MAX_SUB) as f64) as i64 } else { 0 }
}

/// An opening's id, kind, state and drawn ends ([`placed`]).
type Placed = (u64, fantasymapcraft_doc::OpeningKind, fantasymapcraft_doc::OpeningState, [GridPoint; 2], Option<u16>);

/// Where each opening of `plan` is drawn, by id: its kind, state, its gap's two ends in quanta and the turn its drawing
/// is placed at, as the plan written on a grid of `cell_log2` is drawn (`stored::opening_ends` and
/// `derive::opening_turn`, the renderer's own arithmetic).
fn placed(plan: &Plan, cell_log2: u32) -> Result<Vec<Placed>, ToolError> {
    let written = stored::write(plan, cell_log2).map_err(|e| refused(&e))?;
    let drawn = stored::drawn(&written).map_err(|e| refused(&e))?;
    let turn = |id: u64| drawn.gaps.iter().find(|g| g.id == id).map(fantasymapcraft_derive::opening_turn);
    written
        .openings
        .iter()
        .map(|o| stored::opening_ends(&written, o).map(|(s, e)| (o.id, o.kind, o.state, [s, e], turn(o.id))).map_err(|e| refused(&e)))
        .collect()
}

/// Whether the openings of `after` are drawn exactly as those of `before` are: the same ids, kinds and states, each
/// gap's ends the same to the quantum and each drawing at the same turn (a wall split under a door re-hosts it where it
/// stood; one whose drawn ends would move, as a slanted wall's can when split, is not kept, nor one a room drawn on
/// its wall's left would turn round; reviews of #885).
fn openings_kept(before: &Plan, after: &Plan, cell_log2: u32) -> Result<bool, ToolError> {
    Ok(placed(before, cell_log2)? == placed(after, cell_log2)?)
}

/// Writes `plan` back as the map's wall plan, in one patch: a new object when the map had none. Refused, changing
/// nothing, when the Openings layer is locked and the edit would move, change or take away a door or window, as a
/// room or wall edit can (one moved with its wall, or gone with it; review of #885).
pub(crate) fn store(tx: &mut Tx<'_>, cur: &Current, plan: &Plan) -> Result<(), ToolError> {
    let map = tx.map()?;
    if map.layer(CoreKind::BattleOpenings).is_some_and(|c| c.locked) && !openings_kept(&cur.plan, plan, cur.cell_log2)? {
        return Err(ToolError::Failed(Message::new(
            "The Openings layer is locked: this would move or take away a door or window. Unlock Openings, or leave the walls with doors and windows as they are.",
        )));
    }
    let stored = stored::write(plan, cur.cell_log2).map_err(|e| refused(&e))?;
    stored.check_limits(&map.meta().limits).map_err(|e| failed(&e))?;
    match cur.object {
        Some(id) => {
            let mut content =
                map.object(id).map(|o| o.content().clone()).ok_or_else(|| ToolError::Failed(Message::new("The rooms and walls were not found.")))?;
            content.payload = Payload::WallPlan(stored);
            tx.apply(Patch::ObjectReplace { id, content })?;
            tx.report_id("object", id)
        }
        None => {
            let layer = target_layer(map, CoreKind::BattleWalls, None)?;
            let id = tx.allocate()?;
            let content = ObjectContent::new(PLAN_NAME.to_owned(), Payload::WallPlan(stored));
            tx.apply(Patch::ObjectInsert { core: CoreKind::BattleWalls, layer: Some(layer), id, content })?;
            tx.report_id("object", id)
        }
    }
}

/// What of the map's plan lies outside an area: the rooms and freestanding walls clear of it, and how many of each run on from it.
#[derive(Default)]
pub(crate) struct Beyond {
    pub object: Option<ObjectId>,
    pub rooms: Vec<u64>,
    pub walls: Vec<u64>,
    pub rooms_on: u64,
    pub walls_on: u64,
    /// How many rooms and freestanding walls reach out of the page, but not past the margin, as they are drawn: what is seen of them, and
    /// those of which nothing is.
    pub at_the_edge: u64,
    pub hidden_edge: u64,
    /// The walls of those joined to nothing that stays, corner to corner, and so the rooms: taken away, they change no other wall.
    apart: std::collections::BTreeSet<u64>,
    apart_walls: std::collections::BTreeSet<u64>,
    /// Whether they, or their floors or openings, are locked or hidden.
    pub held: bool,
}

impl Beyond {
    /// Whether any of it would go.
    pub fn any(&self) -> bool {
        self.rooms.len() + self.walls.len() > 0
    }

    /// Those joined to a wall that stays, stay too; whether there were any, but others are left that go.
    pub fn joined_stay(&mut self) -> bool {
        let had = [self.rooms.len(), self.walls.len()];
        self.rooms.retain(|r| self.apart.contains(r));
        self.walls.retain(|w| self.apart_walls.contains(w));
        let gone = [had[0] - self.rooms.len(), had[1] - self.walls.len()];
        self.rooms_on += gone[0] as u64;
        self.walls_on += gone[1] as u64;
        gone != [0, 0] && self.any()
    }

    /// What reaches a little way out alone: nothing else of it is looked after.
    pub fn edge_alone(&self) -> Beyond {
        Beyond { at_the_edge: self.at_the_edge, hidden_edge: self.hidden_edge, ..Beyond::default() }
    }

    /// All of it stays.
    pub fn stay(&mut self) {
        self.rooms_on += self.rooms.len() as u64;
        self.walls_on += self.walls.len() as u64;
        self.rooms.clear();
        self.walls.clear();
    }
}

/// Where something lies: wholly out past the margin, across it, across the page's edge alone, or on the page.
enum Lies {
    Out,
    On,
    Edge,
    In,
}

/// What of the map's plan lies outside `near`, and how much of the rest reaches out of the page.
pub(crate) fn beyond(map: &Map, near: GridRect) -> Beyond {
    let Some((id, stored)) = found(map) else { return Beyond::default() };
    let off = |kind: CoreKind| map.layer(kind).is_some_and(|c| c.locked || !c.visible);
    let shown = map.layer(CoreKind::BattleWalls).is_some_and(|c| c.nodes.iter().all(|n| crate::interact::select::shown(c, n)));
    let held = !shown || off(CoreKind::BattleFloors) || off(CoreKind::BattleOpenings) || !crate::scatter::locked_among(map, &[id].into()).is_empty();
    let sub = stored.sub_quanta();
    let at = |p: GridPoint| GridPoint::new(p.x.saturating_mul(sub), p.y.saturating_mul(sub));
    let page = map.meta().extent;
    let holds = |r: GridRect, b: GridRect| r.contains(b.min()) && r.contains(b.max());
    // Hidden, the layer it is in hides all of it, the Walls and the Floors of the map each their own.
    let in_sight = map
        .layer(CoreKind::BattleWalls)
        .is_some_and(|c| c.nodes.iter().filter(|n| n.objects().contains(&id)).all(|n| crate::interact::select::node_shown(c, n)));
    let shows = |kind: CoreKind| in_sight && map.layer(kind).is_some_and(|c| c.visible);
    let (walls_show, floors_show) = (shows(CoreKind::BattleWalls), shows(CoreKind::BattleFloors));
    let half = fantasymapcraft_battle::stored::WALL_SUBS * sub / 2;
    let banded = |b: GridRect| {
        let by = |p: GridPoint, d: i64| GridPoint::new(p.x.saturating_add(d), p.y.saturating_add(d));
        GridRect::new(by(b.min(), -half), by(b.max(), half))
    };
    let lies = |b: GridRect| match b {
        b if !b.intersects(&near) => Lies::Out,
        b if !holds(near, b) => Lies::On,
        // Its walls are drawn half their width to either side.
        b if !holds(page, if walls_show || !floors_show { banded(b) } else { b }) => Lies::Edge,
        _ => Lies::In,
    };
    let mut out = Beyond { object: Some(id), held, ..Beyond::default() };
    let mut rooms: std::collections::BTreeMap<u64, GridRect> = std::collections::BTreeMap::new();
    for w in &stored.walls {
        let Some(own) = GridRect::bounding([at(w.a), at(w.b)]) else { continue };
        for room in [w.left, w.right].into_iter().flatten() {
            rooms.entry(room).and_modify(|b| *b = b.union(own)).or_insert(own);
        }
        if w.left.or(w.right).is_none() {
            match lies(own) {
                Lies::Out => out.walls.push(w.id),
                Lies::On => out.walls_on += 1,
                Lies::Edge if walls_show => out.at_the_edge += 1,
                Lies::Edge => out.hidden_edge += 1,
                Lies::In => {}
            }
        }
    }
    for (room, b) in rooms {
        match lies(b) {
            Lies::Out => out.rooms.push(room),
            Lies::On => out.rooms_on += 1,
            Lies::Edge if walls_show || floors_show => out.at_the_edge += 1,
            Lies::Edge => out.hidden_edge += 1,
            Lies::In => {}
        }
    }
    // The corners of what stays, and from them on along every wall.
    let goes = |w: &fantasymapcraft_doc::PlanWall| match (w.left, w.right) {
        (None, None) => out.walls.contains(&w.id),
        (l, r) => [l, r].into_iter().flatten().all(|room| out.rooms.binary_search(&room).is_ok()),
    };
    let (going, staying): (Vec<&fantasymapcraft_doc::PlanWall>, Vec<&fantasymapcraft_doc::PlanWall>) = stored.walls.iter().partition(|w| goes(w));
    let mut reached: std::collections::BTreeSet<GridPoint> = staying.iter().flat_map(|w| [w.a, w.b]).collect();
    let mut at_corner: std::collections::BTreeMap<GridPoint, Vec<GridPoint>> = std::collections::BTreeMap::new();
    for w in &going {
        at_corner.entry(w.a).or_default().push(w.b);
        at_corner.entry(w.b).or_default().push(w.a);
    }
    let mut next: Vec<GridPoint> = reached.iter().copied().collect();
    while let Some(p) = next.pop() {
        for &q in at_corner.get(&p).into_iter().flatten() {
            if reached.insert(q) {
                next.push(q);
            }
        }
    }
    let joined: std::collections::BTreeSet<u64> = going.iter().filter(|w| reached.contains(&w.a)).flat_map(|w| [w.left, w.right]).flatten().collect();
    let apart = out.rooms.iter().copied().filter(|r| !joined.contains(r)).collect();
    let apart_walls = going.iter().filter(|w| w.left.or(w.right).is_none() && !reached.contains(&w.a)).map(|w| w.id).collect();
    (out.apart, out.apart_walls) = (apart, apart_walls);
    out
}

/// The patch that takes `rooms` and the freestanding `walls` out of the map's plan, as deleting them one by one does.
pub(crate) fn without(map: &Map, rooms: &[u64], walls: &[u64]) -> Result<Patch, ToolError> {
    let cur = current(map, &[CoreKind::BattleFloors, CoreKind::BattleOpenings])?;
    let mut plan = cur.plan;
    for &r in rooms {
        plan = ops::delete_room(&plan, RoomId(r)).map_err(|e| refused(&e))?.0;
    }
    for &w in walls {
        plan = ops::delete_wall(&plan, WallId(w)).map_err(|e| refused(&e))?.0;
    }
    let not_found = || ToolError::Failed(Message::new("The rooms and walls were not found."));
    let id = cur.object.ok_or_else(not_found)?;
    let mut content = map.object(id).map(|o| o.content().clone()).ok_or_else(not_found)?;
    content.payload = Payload::WallPlan(stored::write(&plan, cur.cell_log2).map_err(|e| refused(&e))?);
    Ok(Patch::ObjectReplace { id, content })
}

/// Whether an edit whose result is `value` drew walls, or put rooms somewhere, and all of them outside `page`.
pub(crate) fn drew_outside(map: &Map, value: &Value, page: GridRect) -> bool {
    let Some((_, plan)) = found(map) else { return false };
    let sub = plan.sub_quanta();
    let at = |p: GridPoint| GridPoint::new(p.x.saturating_mul(sub), p.y.saturating_mul(sub));
    let outside = |w: &fantasymapcraft_doc::PlanWall| GridRect::bounding([at(w.a), at(w.b)]).is_some_and(|b| !b.intersects(&page));
    // Rooms carried keep their walls, so none need be new.
    if let Some(rooms) = value["rooms"].as_array().filter(|r| !r.is_empty()) {
        let of = |w: &fantasymapcraft_doc::PlanWall, id: &Value| id.as_u64().is_some_and(|r| [w.left, w.right].contains(&Some(r)));
        return rooms.iter().all(|r| {
            let mut walls = plan.walls.iter().filter(|w| of(w, r)).peekable();
            walls.peek().is_some() && walls.all(outside)
        });
    }
    let Some(added) = value["changes"]["added"].as_array() else { return false };
    !added.is_empty() && added.iter().all(|id| plan.walls.iter().find(|w| Some(w.id) == id.as_u64()).is_some_and(outside))
}

/// The ids `rep` names, as the plans `before` and `after` an edit have them (review of #889): an operation can make a
/// wall and join or take it away again within itself (a line drawn in collinear steps, a cut's line inside the shape),
/// so each id it names is followed through its joins to the wall that holds it now, and kept only where it is true.
struct Named<'a> {
    rep: &'a Report,
    before: &'a Plan,
    after: &'a Plan,
}

impl Named<'_> {
    fn was(&self, w: WallId) -> bool {
        self.before.walls().contains_key(&w)
    }

    fn is(&self, w: WallId) -> bool {
        self.after.walls().contains_key(&w)
    }

    /// The wall `w` is part of now: followed through the joins that took it into another.
    fn now(&self, mut w: WallId) -> WallId {
        for _ in 0..=self.rep.joined.len() {
            match self.rep.joined.iter().find(|(_, gone)| *gone == w) {
                Some((kept, _)) => w = *kept,
                None => break,
            }
        }
        w
    }

    /// `ids` as the walls that hold them now, those `keep` keeps, sorted, each once.
    fn walls(&self, ids: impl IntoIterator<Item = WallId>, keep: impl Fn(WallId) -> bool) -> Vec<u64> {
        let set: std::collections::BTreeSet<u64> = ids.into_iter().map(|w| self.now(w)).filter(|&w| keep(w)).map(|w| w.0).collect();
        set.into_iter().collect()
    }

    /// Walls split off one the plan had and has: `(parent, child)`, the child new.
    fn split(&self) -> Vec<[u64; 2]> {
        let set: std::collections::BTreeSet<[u64; 2]> = self
            .rep
            .split
            .iter()
            .map(|&(p, c)| (p, self.now(c)))
            .filter(|&(p, c)| self.was(p) && self.is(p) && self.is(c) && !self.was(c) && p != c)
            .map(|(p, c)| [p.0, c.0])
            .collect();
        set.into_iter().collect()
    }

    /// New walls, from nothing: those the plan has and had not, but the parts split off walls it had.
    fn added(&self) -> Vec<u64> {
        let children: Vec<u64> = self.split().iter().map(|[_, c]| *c).collect();
        self.after.walls().keys().filter(|w| !self.was(**w) && !children.contains(&w.0)).map(|w| w.0).collect()
    }

    /// The walls a drawn line is made of now: those made for it and the parts split off them, as they are held now.
    fn drawn(&self) -> Vec<u64> {
        let made = self.rep.added.iter().copied().chain(self.rep.split.iter().filter(|(p, _)| self.rep.added.contains(p)).map(|(_, c)| *c));
        self.walls(made, |w| self.is(w))
    }

    /// `(kept, gone)`: a wall the plan had went into one it has.
    fn joined(&self) -> Vec<[u64; 2]> {
        let set: std::collections::BTreeSet<[u64; 2]> = self
            .rep
            .joined
            .iter()
            .map(|&(_, g)| (self.now(g), g))
            .filter(|&(k, g)| self.was(g) && !self.is(g) && self.is(k))
            .map(|(k, g)| [k.0, g.0])
            .collect();
        set.into_iter().collect()
    }
}

/// What `rep` says was done, as JSON, and what was done that was not asked, as notices. Every id it names is true of
/// the plan `before` and `after` the edit ([`Named`]): `added` and the children `split` names are walls the plan now
/// has and did not, a `split` parent and `moved` walls it had and has, `joined` a wall it had into one it has,
/// `absorbed` a stretch of a wall it had into one it has, `removed` walls it had and no longer has (not those joined
/// into another), rooms and openings new or gone likewise; so a wall an operation made and took away or joined again
/// within itself is named nowhere.
fn reported(rep: &Report, before: &Plan, after: &Plan) -> (Value, Vec<Message>) {
    let n = Named { rep, before, after };
    let joined = n.joined();
    let absorbed: std::collections::BTreeSet<[u64; 2]> = rep
        .absorbed
        .iter()
        .map(|&(w, from)| (n.now(w), from))
        .filter(|&(w, from)| n.is(w) && n.was(from) && w != from)
        .map(|(w, from)| [w.0, from.0])
        .collect();
    let value = json!({
        "added": n.added(),
        "split": n.split(),
        "joined": joined,
        "absorbed": absorbed.into_iter().collect::<Vec<_>>(),
        "removed": before.walls().keys().filter(|w| !n.is(**w) && !joined.iter().any(|[_, gone]| *gone == w.0)).map(|w| w.0).collect::<Vec<_>>(),
        "moved": n.walls(rep.moved.iter().copied(), |w| n.was(w) && n.is(w)),
        "rooms_new": rep.rooms_new.iter().filter(|r| after.rooms().contains_key(r) && !before.rooms().contains_key(r)).map(|r| r.0).collect::<Vec<_>>(),
        "rooms_gone": rep.rooms_gone.iter().filter(|r| before.rooms().contains_key(r) && !after.rooms().contains_key(r)).map(|r| r.0).collect::<Vec<_>>(),
        "openings_gone": rep.said.iter().filter_map(|s| match s {
            Said::OpeningGone { opening, .. } if before.openings().contains_key(opening) && !after.openings().contains_key(opening) => Some(opening.0),
            _ => None,
        }).collect::<Vec<_>>(),
    });
    let notices = rep
        .said
        .iter()
        .map(|s| match *s {
            Said::OpeningGone { opening, why: fantasymapcraft_battle::Gone::HostRemoved } => {
                Message::new("Opening {id} went with its wall.").with("id", lit(opening.0.to_string()))
            }
            Said::OpeningGone { opening, why: fantasymapcraft_battle::Gone::TooShort } => {
                Message::new("Opening {id} went: its wall is now shorter than it is wide.").with("id", lit(opening.0.to_string()))
            }
            Said::OpeningGone { opening, why: fantasymapcraft_battle::Gone::InTheWay } => {
                Message::new("Opening {id} went: another door or window stands there.").with("id", lit(opening.0.to_string()))
            }
            Said::OpeningClamped { opening } => Message::new("Opening {id} was moved along its wall to fit on it.").with("id", lit(opening.0.to_string())),
        })
        .collect();
    (value, notices)
}

/// The result: `value`, what changed, and what was said.
pub(crate) fn done(mut value: Value, rep: &Report, before: &Plan, plan: &Plan) -> Outcome {
    let (what, notices) = reported(rep, before, plan);
    value["changes"] = what;
    Outcome { notices, ..Outcome::value(value) }
}

/// `out`, saying so when the drawing does not show the state opening `id` has in `plan`.
fn with_state(mut out: Outcome, plan: &Plan, id: OpeningId) -> Outcome {
    if plan.openings().get(&id).is_some_and(|o| !stored::state_shows(stored::stored_kind(o.kind), stored::stored_state(o.state))) {
        out.notices.push(Message::new(UNSHOWN));
    }
    out
}

fn material(m: Material) -> fantasymapcraft_battle::Style {
    stored::style_of(match m {
        Material::Stone => fantasymapcraft_doc::WallMaterial::Stone,
        Material::Timber => fantasymapcraft_doc::WallMaterial::Timber,
    })
}

fn room(tx: &mut Tx<'_>, _: &Authority, params: &Value) -> Result<Outcome, ToolError> {
    let p = parse_params::<RoomParams>(params)?;
    let map = tx.map()?;
    let cur = current(map, &[CoreKind::BattleFloors])?;
    let corners = p.corners.iter().map(|&c| sub_point(map, &cur, c)).collect::<Result<Vec<_>, _>>()?;
    let floor = floor_number(p.floor);
    let (plan, rep, id): (Plan, Report, RoomId) = ops::draw_room(&cur.plan, &corners, material(p.material), floor).map_err(|e| refused(&e))?;
    // Corners given in cells, where map units are asked for, make a speck.
    let within_a_cell = |axis: fn(&GridPoint) -> i64| {
        let (lo, hi) = corners.iter().map(axis).fold((i64::MAX, i64::MIN), |(lo, hi), v| (lo.min(v), hi.max(v)));
        hi.saturating_sub(lo) < fantasymapcraft_battle::SUB
    };
    let speck = within_a_cell(|p| p.x) && within_a_cell(|p| p.y);
    let cell = map.cell_side() as f64 / fantasymapcraft_base::QUANTA_PER_MU as f64;
    store(tx, &cur, &plan)?;
    let mut out = done(json!({ "room": id.0 }), &rep, &cur.plan, &plan);
    if speck {
        out.notices.push(
            Message::new("The room is smaller than one cell. Corners are in map units, and a cell is {cell} of them.").with("cell", lit(cell.to_string())),
        );
    }
    Ok(out)
}

fn wall(tx: &mut Tx<'_>, _: &Authority, params: &Value) -> Result<Outcome, ToolError> {
    let p = parse_params::<WallParams>(params)?;
    let map = tx.map()?;
    let cur = current(map, &[])?;
    let steps = p.steps.iter().map(|&c| sub_point(map, &cur, c)).collect::<Result<Vec<_>, _>>()?;
    let (plan, rep) = ops::draw_wall_as(&cur.plan, &steps, material(p.material), p.blocks).map_err(|e| refused(&e))?;
    store(tx, &cur, &plan)?;
    let walls = Named { rep: &rep, before: &cur.plan, after: &plan }.drawn();
    Ok(done(json!({ "walls": walls }), &rep, &cur.plan, &plan))
}

fn opening(tx: &mut Tx<'_>, _: &Authority, params: &Value) -> Result<Outcome, ToolError> {
    let p = parse_params::<OpeningParams>(params)?;
    let map = tx.map()?;
    let cur = current(map, &[CoreKind::BattleOpenings])?;
    let width = p.width.map_or(fantasymapcraft_battle::SUB, |w| sub_length(&cur, w).max(1));
    let (kind, state) = (kind_of(p.kind), state_of(p.state));
    let (plan, rep) = ops::place_opening(&cur.plan, WallId(p.wall), sub_length(&cur, p.at), width, kind).map_err(|e| refused(&e))?;
    let id: OpeningId = rep.placed.ok_or_else(|| ToolError::Failed(Message::new("The opening was not placed.")))?;
    let plan = match ops::set_opening_state(&plan, id, state) {
        Ok((plan, _)) => plan,
        Err(BattleError::Unchanged) => plan,
        Err(e) => return Err(refused(&e)),
    };
    let plan = match p.toward {
        Some(to) => turned(map, &cur, plan, id, to)?,
        None => plan,
    };
    store(tx, &cur, &plan)?;
    Ok(with_state(done(json!({ "opening": id.0 }), &rep, &cur.plan, &plan), &plan, id))
}

/// `plan` with opening `id` facing the side of its wall that `to` (map units) is on.
fn turned(map: &Map, cur: &Current, plan: Plan, id: OpeningId, to: Point) -> Result<Plan, ToolError> {
    use fantasymapcraft_battle::Side;
    let to = grid(map, to)?;
    let sub = i128::from(sub_quanta(cur.cell_log2));
    let Some(w) = plan.openings().get(&id).and_then(|o| plan.walls().get(&o.host)) else {
        return Err(refused(&BattleError::Missing { what: "opening", id: id.0 }));
    };
    let (ax, ay) = (i128::from(w.a.x) * sub, i128::from(w.a.y) * sub);
    let (dx, dy) = (i128::from(w.b.x) * sub - ax, i128::from(w.b.y) * sub - ay);
    let side = match (dx * (i128::from(to.y) - ay) - dy * (i128::from(to.x) - ax)).signum() {
        1 => Side::Left,
        -1 => Side::Right,
        _ => return Err(ToolError::Failed(Message::new("That point is in line with the wall: give one on the side it is to face."))),
    };
    unless_unchanged(ops::face_opening(&plan, id, side), plan)
}

/// An opening's kind as the plan holds it.
fn kind_of(k: Kind) -> fantasymapcraft_battle::OpeningKind {
    stored::kind_of(match k {
        Kind::Door => fantasymapcraft_doc::OpeningKind::Door,
        Kind::DoubleDoor => fantasymapcraft_doc::OpeningKind::DoubleDoor,
        Kind::SecretDoor => fantasymapcraft_doc::OpeningKind::SecretDoor,
        Kind::Window => fantasymapcraft_doc::OpeningKind::Window,
        Kind::Arch => fantasymapcraft_doc::OpeningKind::Arch,
        Kind::Portcullis => fantasymapcraft_doc::OpeningKind::Portcullis,
    })
}

/// An opening's state as the plan holds it.
fn state_of(s: State) -> fantasymapcraft_battle::OpeningState {
    stored::state_of(match s {
        State::Closed => fantasymapcraft_doc::OpeningState::Closed,
        State::Open => fantasymapcraft_doc::OpeningState::Open,
        State::Locked => fantasymapcraft_doc::OpeningState::Locked,
    })
}

/// The plan an edit gives, or `plan` as it was when the edit changes nothing.
fn unless_unchanged(r: Result<(Plan, Report), BattleError>, plan: Plan) -> Result<Plan, ToolError> {
    match r {
        Ok((next, _)) => Ok(next),
        Err(BattleError::Unchanged) => Ok(plan),
        Err(e) => Err(refused(&e)),
    }
}

fn set_opening(tx: &mut Tx<'_>, _: &Authority, params: &Value) -> Result<Outcome, ToolError> {
    let p = parse_params::<SetOpeningParams>(params)?;
    let map = tx.map()?;
    let cur = current(map, &[CoreKind::BattleOpenings])?;
    let id = OpeningId(p.opening);
    if !cur.plan.openings().contains_key(&id) {
        return Err(refused(&BattleError::Missing { what: "opening", id: id.0 }));
    }
    let mut plan = cur.plan.clone();
    let kind = p.kind.map(|k| ops::set_opening_kind(&plan, id, kind_of(k)));
    if let Some(r) = kind {
        plan = unless_unchanged(r, plan)?;
    }
    let state = p.state.map(|st| ops::set_opening_state(&plan, id, state_of(st)));
    if let Some(r) = state {
        plan = unless_unchanged(r, plan)?;
    }
    if let Some(to) = p.toward {
        plan = turned(map, &cur, plan, id, to)?;
    }
    if plan == cur.plan {
        return Err(already());
    }
    let rep = Report::default();
    store(tx, &cur, &plan)?;
    Ok(with_state(done(json!({ "opening": p.opening }), &rep, &cur.plan, &plan), &plan, id))
}

/// Refused: what was asked for is how it stands.
fn already() -> ToolError {
    ToolError::Failed(Message::new("It is so already: nothing would change."))
}

fn restyle(tx: &mut Tx<'_>, _: &Authority, params: &Value) -> Result<Outcome, ToolError> {
    let p = parse_params::<RestyleParams>(params)?;
    let map = tx.map()?;
    let cur = current(map, if p.floor.is_some() { &[CoreKind::BattleFloors] } else { &[] })?;
    let style = p.material.map(material);
    let (plan, rep) = match (p.wall, named_rooms(p.room, p.rooms.as_deref())) {
        (Some(w), _) => ops::change_wall(&cur.plan, WallId(w), style, p.blocks),
        (_, Some(rooms)) => ops::change_rooms(&cur.plan, &rooms, p.floor.map(floor_number), style),
        _ => Err(BattleError::Unchanged),
    }
    .map_err(|e| if matches!(e, BattleError::Unchanged) { already() } else { refused(&e) })?;
    store(tx, &cur, &plan)?;
    let walls = Named { rep: &rep, before: &cur.plan, after: &plan }.walls(rep.restyled.iter().copied(), |w| plan.walls().contains_key(&w));
    Ok(done(json!({ "restyled": walls }), &rep, &cur.plan, &plan))
}

fn slide(tx: &mut Tx<'_>, _: &Authority, params: &Value) -> Result<Outcome, ToolError> {
    let p = parse_params::<SlideParams>(params)?;
    let map = tx.map()?;
    let cur = current(map, &[CoreKind::BattleOpenings])?;
    let (plan, rep) = ops::slide_opening(&cur.plan, OpeningId(p.opening), sub_length(&cur, p.at)).map_err(|e| refused(&e))?;
    if plan == cur.plan {
        return Err(refused(&BattleError::Unchanged));
    }
    store(tx, &cur, &plan)?;
    Ok(done(json!({ "opening": p.opening }), &rep, &cur.plan, &plan))
}

/// Points in map units as the plan's sub-cells.
fn sub_points(map: &Map, cur: &Current, points: &[Point]) -> Result<Vec<GridPoint>, ToolError> {
    points.iter().map(|&c| sub_point(map, cur, c)).collect()
}

/// The plan an edit of rooms works on: refused when the map has none yet.
pub(crate) fn current_rooms(map: &Map) -> Result<Current, ToolError> {
    let cur = current(map, &[CoreKind::BattleFloors])?;
    if cur.object.is_none() {
        return Err(ToolError::Failed(Message::new("This map has no rooms yet: draw one first.")));
    }
    Ok(cur)
}

fn merge(tx: &mut Tx<'_>, _: &Authority, params: &Value) -> Result<Outcome, ToolError> {
    let p = parse_params::<MergeParams>(params)?;
    let map = tx.map()?;
    let cur = current_rooms(map)?;
    let (plan, rep) = ops::merge(&cur.plan, RoomId(p.room), RoomId(p.with), p.floor.map(floor_number)).map_err(|e| refused(&e))?;
    store(tx, &cur, &plan)?;
    let room = p.room.min(p.with);
    let floor = plan.rooms().get(&RoomId(room)).map(|r| stored::floor_of(r.floor));
    Ok(done(json!({ "room": room, "floor": floor, "floor_from": rep.floor_from.map(|r| r.0) }), &rep, &cur.plan, &plan))
}

fn cut(tx: &mut Tx<'_>, _: &Authority, params: &Value) -> Result<Outcome, ToolError> {
    let p = parse_params::<CutParams>(params)?;
    let map = tx.map()?;
    let cur = current_rooms(map)?;
    let outline = sub_points(map, &cur, &p.outline)?;
    let (plan, rep) = ops::cut(&cur.plan, RoomId(p.room), &outline, material(p.material)).map_err(|e| refused(&e))?;
    store(tx, &cur, &plan)?;
    let kept = plan.rooms().contains_key(&RoomId(p.room));
    Ok(done(json!({ "room": if kept { Some(p.room) } else { None } }), &rep, &cur.plan, &plan))
}

fn split(tx: &mut Tx<'_>, _: &Authority, params: &Value) -> Result<Outcome, ToolError> {
    let p = parse_params::<SplitParams>(params)?;
    let map = tx.map()?;
    let cur = current_rooms(map)?;
    let line = sub_points(map, &cur, &p.line)?;
    let (plan, rep) = ops::split(&cur.plan, RoomId(p.room), &line, material(p.material)).map_err(|e| refused(&e))?;
    store(tx, &cur, &plan)?;
    Ok(done(json!({ "room": p.room }), &rep, &cur.plan, &plan))
}

fn move_corner(tx: &mut Tx<'_>, _: &Authority, params: &Value) -> Result<Outcome, ToolError> {
    let p = parse_params::<MoveCornerParams>(params)?;
    let map = tx.map()?;
    let cur = current_rooms(map)?;
    let (from, to) = (sub_point(map, &cur, p.from)?, sub_point(map, &cur, p.to)?);
    let (plan, rep) = ops::move_vertex(&cur.plan, from, to).map_err(|e| refused(&e))?;
    if plan == cur.plan {
        return Err(refused(&BattleError::Unchanged));
    }
    store(tx, &cur, &plan)?;
    let named = Named { rep: &rep, before: &cur.plan, after: &plan };
    let moved = named.walls(rep.moved.iter().copied(), |w| named.was(w) && named.is(w));
    Ok(done(json!({ "moved": moved }), &rep, &cur.plan, &plan))
}

/// The rooms a command names, by one id or by several.
fn named_rooms(room: Option<u64>, rooms: Option<&[u64]>) -> Option<std::collections::BTreeSet<RoomId>> {
    room.as_ref().map(std::slice::from_ref).or(rooms).map(|r| r.iter().map(|&r| RoomId(r)).collect())
}

fn delete(tx: &mut Tx<'_>, _: &Authority, params: &Value) -> Result<Outcome, ToolError> {
    let p = parse_params::<DeleteParams>(params)?;
    let map = tx.map()?;
    let rooms = named_rooms(p.room, p.rooms.as_deref());
    let layers: &[CoreKind] = match (&rooms, p.wall, p.opening) {
        (Some(_), _, _) => &[CoreKind::BattleFloors],
        (_, Some(_), _) => &[],
        _ => &[CoreKind::BattleOpenings],
    };
    let cur = current(map, layers)?;
    if cur.object.is_none() {
        return Err(ToolError::Failed(Message::new("This map has no rooms or walls yet.")));
    }
    let (plan, rep) = match (&rooms, p.wall, p.opening) {
        (Some(rooms), _, _) => ops::delete_rooms(&cur.plan, rooms),
        (_, Some(w), _) => ops::delete_wall(&cur.plan, WallId(w)),
        (_, _, Some(o)) => ops::delete_opening(&cur.plan, OpeningId(o)),
        _ => Err(BattleError::Unchanged),
    }
    .map_err(|e| refused(&e))?;
    store(tx, &cur, &plan)?;
    if !p.with.is_empty() {
        crate::object::remove(tx, &p.with)?;
    }
    Ok(done(json!({ "deleted": true }), &rep, &cur.plan, &plan))
}

/// What a click finds in a Battle map's plan ([`found_at`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Found {
    Opening(u64),
    Wall(u64),
    Room(u64),
}

/// A plan's wall as the editor sees it, in map units: its id, its ends and the rooms either side.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WallSeen {
    pub id: u64,
    pub a: [f64; 2],
    pub b: [f64; 2],
    pub free: bool,
    /// The rooms on its left and right, going from `a` to `b`.
    pub left: Option<u64>,
    pub right: Option<u64>,
}

impl WallSeen {
    /// How long it is.
    pub fn length(&self) -> f64 {
        let (dx, dy) = (self.b[0] - self.a[0], self.b[1] - self.a[1]);
        (dx * dx + dy * dy).sqrt()
    }

    /// The unit across it to `side`.
    pub fn across(&self, side: fantasymapcraft_doc::WallSide) -> [f64; 2] {
        let len = self.length().max(f64::MIN_POSITIVE);
        let left = [(self.a[1] - self.b[1]) / len, (self.b[0] - self.a[0]) / len];
        if side == fantasymapcraft_doc::WallSide::Left { left } else { left.map(|v| -v) }
    }

    /// How far `p` is from its line, more than 0 on its left.
    pub fn off(&self, p: [f64; 2]) -> f64 {
        let left = self.across(fantasymapcraft_doc::WallSide::Left);
        (p[0] - self.a[0]) * left[0] + (p[1] - self.a[1]) * left[1]
    }

    /// Where along it from its start the point nearest `p` lies, from 0 to its length, and the squared distance to it.
    pub fn along(&self, p: [f64; 2]) -> (f64, f64) {
        let (dx, dy) = (self.b[0] - self.a[0], self.b[1] - self.a[1]);
        let len2 = dx * dx + dy * dy;
        let t = if len2 > 0.0 { (((p[0] - self.a[0]) * dx + (p[1] - self.a[1]) * dy) / len2).clamp(0.0, 1.0) } else { 0.0 };
        let (x, y) = (self.a[0] + t * dx - p[0], self.a[1] + t * dy - p[1]);
        (t * len2.sqrt(), x * x + y * y)
    }
}

/// A plan's opening as the editor sees it, in map units along its wall.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OpeningSeen {
    pub id: u64,
    pub wall: u64,
    pub at: f64,
    pub width: f64,
    pub kind: fantasymapcraft_doc::OpeningKind,
    pub state: fantasymapcraft_doc::OpeningState,
    /// The side of its wall it faces, chosen or not.
    pub faces: fantasymapcraft_doc::WallSide,
}

/// The side of a room a wall is on, as a compass reads the map (north up).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    North,
    East,
    South,
    West,
}

/// A wall's ends, in map units.
pub type Segment = ([f64; 2], [f64; 2]);

/// The map's plan as the editor's tools see it: its walls and openings in map units, and the side of its cell.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Seen {
    pub walls: Vec<WallSeen>,
    pub openings: Vec<OpeningSeen>,
    /// Each room with the walls round it (those with the room on one side only), their ends.
    pub rooms: Vec<(u64, Vec<Segment>)>,
    /// The side of a sub-cell, the finest step a point keeps.
    pub sub: f64,
}

/// The object holding the map's plan, if it has one.
pub fn plan_object(map: &Map) -> Option<ObjectId> {
    found(map).map(|(id, _)| id)
}

/// The map's plan as it is stored, if it has one.
pub fn plan_of(map: &Map) -> Option<&WallPlan> {
    found(map).map(|(_, plan)| plan)
}

/// The map's plan in map units, if it has one.
pub fn seen(map: &Map) -> Option<Seen> {
    found(map).map(|(_, plan)| seen_of(plan))
}

/// `plan` in map units.
pub fn seen_of(plan: &WallPlan) -> Seen {
    let sub = plan.sub_quanta() as f64 / fantasymapcraft_base::QUANTA_PER_MU as f64;
    let mu = |p: GridPoint| [p.x as f64 * sub, p.y as f64 * sub];
    let walls: Vec<WallSeen> = plan.walls.iter().map(|w| WallSeen { id: w.id, a: mu(w.a), b: mu(w.b), free: w.free, left: w.left, right: w.right }).collect();
    let openings = plan
        .openings
        .iter()
        .filter_map(|o| {
            let faces = stored::facing(o, plan.wall(o.host)?);
            Some(OpeningSeen { id: o.id, wall: o.host, at: o.at as f64 * sub, width: o.width as f64 * sub, kind: o.kind, state: o.state, faces })
        })
        .collect();
    let rooms = plan
        .rooms
        .iter()
        .map(|r| (r.id, plan.walls.iter().filter(|w| (w.left == Some(r.id)) != (w.right == Some(r.id))).map(|w| (mu(w.a), mu(w.b))).collect()))
        .collect();
    Seen { walls, openings, rooms, sub }
}

impl Seen {
    /// The wall nearest `p` within `reach` map units, and where along it `p` lies.
    pub fn wall_near(&self, p: [f64; 2], reach: f64) -> Option<(WallSeen, f64)> {
        let mut best: Option<(WallSeen, f64, f64)> = None;
        for w in &self.walls {
            let (t, d2) = w.along(p);
            if d2 <= reach * reach && best.is_none_or(|(_, _, b)| d2 < b) {
                best = Some((*w, t, d2));
            }
        }
        best.map(|(w, t, _)| (w, t))
    }

    /// The opening `id`, with its wall.
    pub fn opening(&self, id: u64) -> Option<(OpeningSeen, WallSeen)> {
        let o = self.openings.iter().find(|o| o.id == id)?;
        Some((*o, *self.walls.iter().find(|w| w.id == o.wall)?))
    }

    /// A point half an opening's width off its wall, on the side opening `id` faces, or the other when `behind`: what
    /// `battle.set_opening` takes as `toward`.
    pub fn before(&self, id: u64, behind: bool) -> Option<[f64; 2]> {
        use fantasymapcraft_doc::WallSide;
        let (o, w) = self.opening(id)?;
        let side = if (o.faces == WallSide::Left) != behind { WallSide::Left } else { WallSide::Right };
        let (n, t) = (w.across(side), (o.at + o.width / 2.0) / w.length().max(f64::MIN_POSITIVE));
        Some([0, 1].map(|k| w.a[k] + (w.b[k] - w.a[k]) * t + n[k] * o.width / 2.0))
    }

    /// What a click at `p` finds: an opening whose drawing it is on, else a freestanding wall within `reach` of it,
    /// else the room it is in (the walls round a room are not deleted alone, so a click near one finds its room).
    /// An opening's drawing reaches across its wall as far as it is wide, on either side (a door's leaf swung open, a
    /// secret door's mark, a window's sill), and `reach` past it along the wall; of several, the nearest wins.
    pub fn found_at(&self, p: [f64; 2], reach: f64) -> Option<Found> {
        if let Some(id) = self.opening_at(p, reach) {
            return Some(Found::Opening(id));
        }
        if let Some((w, _)) = self.wall_near(p, reach).filter(|(w, _)| w.free) {
            return Some(Found::Wall(w.id));
        }
        self.room_at(p).map(Found::Room)
    }

    /// Where opening `id` is, for its name: the room of the lower id beside its wall and the side of that room the
    /// wall is on (none for a freestanding wall), and its wall's id.
    pub fn opening_place(&self, id: u64) -> Option<(Option<(u64, Side)>, u64)> {
        let (_, w) = self.opening(id)?;
        let room = match (w.left, w.right) {
            (Some(l), Some(r)) => Some(l.min(r)),
            (l, r) => l.or(r),
        };
        let side = room.and_then(|room| {
            let (_, walls) = self.rooms.iter().find(|(r, _)| *r == room)?;
            let n = walls.len().max(1) as f64;
            let c = walls.iter().fold([0.0, 0.0], |c, (a, b)| [c[0] + (a[0] + b[0]) / (2.0 * n), c[1] + (a[1] + b[1]) / (2.0 * n)]);
            let m = [(w.a[0] + w.b[0]) / 2.0 - c[0], (w.a[1] + w.b[1]) / 2.0 - c[1]];
            // The map's y grows southward.
            Some((
                room,
                if m[0].abs() >= m[1].abs() {
                    if m[0] > 0.0 { Side::East } else { Side::West }
                } else if m[1] > 0.0 {
                    Side::South
                } else {
                    Side::North
                },
            ))
        });
        Some((side, w.id))
    }

    /// The opening whose drawing `p` is on, as [`Seen::found_at`] finds one: of several, the nearest its wall.
    pub fn opening_at(&self, p: [f64; 2], reach: f64) -> Option<u64> {
        let mut best: Option<(u64, f64)> = None;
        for o in &self.openings {
            let Some(w) = self.walls.iter().find(|w| w.id == o.wall) else { continue };
            let (t, d2) = w.along(p);
            let across = reach.max(o.width);
            if d2 <= across * across && t >= o.at - reach && t <= o.at + o.width + reach && best.is_none_or(|(_, b)| d2 < b) {
                best = Some((o.id, d2));
            }
        }
        best.map(|(id, _)| id)
    }

    /// What it holds, in bytes, for a cache's count.
    pub fn bytes(&self) -> u64 {
        let segments: usize = self.rooms.iter().map(|(_, w)| w.capacity()).sum();
        let n = self.walls.capacity() * size_of::<WallSeen>()
            + self.openings.capacity() * size_of::<OpeningSeen>()
            + self.rooms.capacity() * size_of::<(u64, Vec<Segment>)>()
            + segments * size_of::<Segment>()
            + size_of::<Seen>();
        u64::try_from(n).unwrap_or(u64::MAX)
    }

    /// The room and the wall at `p`, a wall as far out as it is thick and `reach` past that.
    pub fn part_at(&self, p: [f64; 2], reach: f64) -> crate::interact::select::PlanPart {
        let wall = self.wall_near(p, reach + self.sub * fantasymapcraft_battle::stored::WALL_SUBS as f64 / 2.0).map(|(w, _)| w);
        let room = self.room_at(p).or_else(|| wall.and_then(|w| w.left.or(w.right)));
        crate::interact::select::PlanPart { room, wall: wall.map(|w| (w.id, w.free)) }
    }

    /// The box round room `id`, along the middle of its walls: its upper left and lower right corner.
    pub fn room_box(&self, id: u64) -> Option<[[f64; 2]; 2]> {
        let (_, walls) = self.rooms.iter().find(|(r, _)| *r == id)?;
        let (first, _) = walls.first()?;
        let over = |b: [[f64; 2]; 2], p: [f64; 2]| [[b[0][0].min(p[0]), b[0][1].min(p[1])], [b[1][0].max(p[0]), b[1][1].max(p[1])]];
        Some(walls.iter().flat_map(|(a, b)| [*a, *b]).fold([*first, *first], over))
    }

    /// The room `p` is in.
    pub fn room_at(&self, p: [f64; 2]) -> Option<u64> {
        self.rooms.iter().find(|(_, walls)| inside(walls, p)).map(|(id, _)| *id)
    }

    /// A point inside room `id` to show it at, away from its walls: the middle of the widest stretch of it across the
    /// middle of its height.
    pub fn room_mark(&self, id: u64) -> Option<[f64; 2]> {
        let (_, walls) = self.rooms.iter().find(|(r, _)| *r == id)?;
        let (lo, hi) = walls.iter().flat_map(|(a, b)| [a[1], b[1]]).fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), y| (lo.min(y), hi.max(y)));
        // Off the sub-cell lattice, so the line passes no corner.
        let y = lo + (hi - lo) * 0.5 + self.sub * 0.37;
        let mut xs: Vec<f64> = walls.iter().filter(|(a, b)| (a[1] > y) != (b[1] > y)).map(|(a, b)| a[0] + (y - a[1]) * (b[0] - a[0]) / (b[1] - a[1])).collect();
        xs.sort_by(f64::total_cmp);
        xs.as_chunks::<2>().0.iter().max_by(|a, b| (a[1] - a[0]).total_cmp(&(b[1] - b[0]))).map(|c| [(c[0] + c[1]) / 2.0, y])
    }

    /// The rooms a line through `points` reaches into, by id: some stretch of it lies inside the room, off its walls,
    /// so a line from one corner to another does and one along a wall does not. A closed outline (`closed`) reaches into
    /// a room their insides share any part of, also where its edges lie along the room's walls (the room's own corners,
    /// or a larger shape sharing two of its sides; review of #889).
    pub fn rooms_reached(&self, points: &[[f64; 2]], closed: bool) -> Vec<u64> {
        let n = points.len();
        let segments: Vec<Segment> = (0..n.saturating_sub(usize::from(!closed))).map(|i| (points[i], points[(i + 1) % n])).collect();
        self.rooms
            .iter()
            .filter(|(_, walls)| {
                points.iter().any(|&p| strictly_inside(walls, p))
                    || segments.iter().any(|&s| passes_through(walls, s))
                    || (closed && n >= 3 && insides_meet(walls, &segments))
            })
            .map(|(id, _)| *id)
            .collect()
    }
}

/// Whether the insides of the outlines `a` and `b` share any part. Where they do, the boundary of what they share is
/// made of stretches of their edges with the shared part on one side: so each edge of either is cut where it meets the
/// other's edges, and a point just off each piece's middle, to either side, is tested strictly inside both.
fn insides_meet(a: &[Segment], b: &[Segment]) -> bool {
    let off_pieces = |edges: &[Segment], other: &[Segment]| {
        edges.iter().any(|&(p, q)| {
            let d = [q[0] - p[0], q[1] - p[1]];
            let len = (d[0] * d[0] + d[1] * d[1]).sqrt();
            if len <= 0.0 {
                return false;
            }
            // A thousandth of a map unit across: far below a sub-cell, far above the rounding of the cuts.
            let n = [-d[1] / len * 1e-3, d[0] / len * 1e-3];
            pieces(other, (p, q)).into_iter().any(|t| {
                let m = [p[0] + d[0] * t, p[1] + d[1] * t];
                [[m[0] + n[0], m[1] + n[1]], [m[0] - n[0], m[1] - n[1]]].into_iter().any(|x| strictly_inside(a, x) && strictly_inside(b, x))
            })
        })
    };
    off_pieces(a, b) || off_pieces(b, a)
}

/// The middles, along the segment `s` (0 to 1), of the pieces it is cut into where it meets any of `walls`: a
/// crossing or touch, or a wall's end lying on it.
fn pieces(walls: &[Segment], (p, q): Segment) -> Vec<f64> {
    let d = [q[0] - p[0], q[1] - p[1]];
    let len2 = d[0] * d[0] + d[1] * d[1];
    if len2 <= 0.0 {
        return Vec::new();
    }
    let along = |x: [f64; 2]| ((x[0] - p[0]) * d[0] + (x[1] - p[1]) * d[1]) / len2;
    let mut cuts = vec![0.0, 1.0];
    for &(a, b) in walls {
        let e = [b[0] - a[0], b[1] - a[1]];
        let den = d[0] * e[1] - d[1] * e[0];
        if den.abs() > f64::EPSILON * len2.max(1.0) {
            let w = [a[0] - p[0], a[1] - p[1]];
            let (t, u) = ((w[0] * e[1] - w[1] * e[0]) / den, (w[0] * d[1] - w[1] * d[0]) / den);
            if (0.0..=1.0).contains(&t) && (-1e-9..=1.0 + 1e-9).contains(&u) {
                cuts.push(t);
            }
        }
        for end in [a, b] {
            if near((p, q), end) {
                cuts.push(along(end).clamp(0.0, 1.0));
            }
        }
    }
    cuts.sort_by(f64::total_cmp);
    cuts.windows(2).filter(|c| c[1] - c[0] > 1e-9).map(|c| (c[0] + c[1]) / 2.0).collect()
}

/// How near a point is to a wall to count as on it, in map units: far below a sub-cell.
const ON_WALL: f64 = 1e-6;

/// Whether `p` lies inside the outline `walls` and on none of them.
fn strictly_inside(walls: &[Segment], p: [f64; 2]) -> bool {
    !walls.iter().any(|&w| near(w, p)) && inside(walls, p)
}

/// Whether `p` lies on the segment `(a, b)`.
fn near((a, b): Segment, p: [f64; 2]) -> bool {
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let len2 = dx * dx + dy * dy;
    let t = if len2 > 0.0 { (((p[0] - a[0]) * dx + (p[1] - a[1]) * dy) / len2).clamp(0.0, 1.0) } else { 0.0 };
    let (x, y) = (a[0] + t * dx - p[0], a[1] + t * dy - p[1]);
    x * x + y * y <= ON_WALL * ON_WALL
}

/// Whether some stretch of the segment `s` lies inside the outline `walls`, off them: `s` is cut where it meets any of
/// them ([`pieces`]) and each piece tested at its middle, so a line from one corner of a room to another reaches into
/// it, and one that only runs along its walls does not.
fn passes_through(walls: &[Segment], (p, q): Segment) -> bool {
    pieces(walls, (p, q)).into_iter().any(|t| strictly_inside(walls, [p[0] + (q[0] - p[0]) * t, p[1] + (q[1] - p[1]) * t]))
}

/// Whether `p` is inside the outline `walls`: an odd number of them cross the ray from `p` to the right.
fn inside(walls: &[Segment], p: [f64; 2]) -> bool {
    walls.iter().filter(|(a, b)| (a[1] > p[1]) != (b[1] > p[1]) && p[0] < a[0] + (p[1] - a[1]) * (b[0] - a[0]) / (b[1] - a[1])).count() % 2 == 1
}
