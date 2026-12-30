//! The open ground of a Battle map: where trees and what lies on the ground may stand (D338).
//!
//! A Battle map has no painted land. What keeps a wood out is what the ground is closed by: a room's floor, a paved or boarded
//! area, water, a pit, a mass of rock, and the walls with the ways through them. "Kept on land" (`FillArea::keep_on_land`) means there that
//! symbols keep off all of it, each by its whole footprint.
//!
//! **What lies uppermost counts** ([`SurfaceKind`], [`FloorKind`]). The areas of the Ground, Water and Terrain layers, the rooms' floors and the
//! areas of the Floors layer are gone through as they are drawn. Each closes its place as what it is ([`Ground::Closed`]), or
//! opens it again: a courtyard of grass, an island in a lake, a way of earth over old paving. Earth, grass, bog, bare stone and a cave's
//! floor are open. So is ground nobody painted, or a new map could hold no tree. The walls come last, as something stands beside
//! them whatever the floor is. One place says what each kind is: [`ground_of`].
//!
//! **Near the fill only**, as a Battle map's walls are read (`sources::near_of`): what lies elsewhere costs a look at its bounds. The floors of a
//! wall plan are worked out once for all the fills that ask ([`floors`]).
//!
//! **Where it changed** ([`changed`]): the closed ground near the fill is made as it was and as it is, and the rings only one of
//! them has are where they differ. Outside the boxes of those both are the same points, by the edges they share.

use std::collections::BTreeMap;
use std::sync::Arc;

use fantasymapcraft_base::{Limits, ObjectId};
use fantasymapcraft_derive::build::Shelf;
use fantasymapcraft_doc::wall_plan::{PlanRoom, PlanWall};
use fantasymapcraft_doc::{CoreKind, FloorKind, Map, Payload, SurfaceKind, WallPlan};
use fantasymapcraft_engine::ToolError;
use fantasymapcraft_geom::{BoolOp, BooleanBudget, GridPoint, GridRect, MultiPolygon, boolean};

use super::sources::{Cause, Meter, area_near, over_budget};
use crate::line::failed;

/// What a piece of ground is to what grows and lies on it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Ground {
    /// Nothing stands on it, for this cause.
    Closed(Cause),
    /// It may, whatever lies beneath.
    Open,
}

/// What an area of ground of `kind` is.
fn ground_of(kind: SurfaceKind) -> Ground {
    match kind {
        SurfaceKind::Water | SurfaceKind::DeepWater => Ground::Closed(Cause::Water),
        SurfaceKind::Rock => Ground::Closed(Cause::Rock),
        SurfaceKind::Pit => Ground::Closed(Cause::Pit),
        SurfaceKind::Flagstone | SurfaceKind::Planks => Ground::Closed(Cause::Floor),
        // A bog is wet ground, not water: a bare tree is at home in it, and reeds and bushes are.
        SurfaceKind::Dirt | SurfaceKind::Grass | SurfaceKind::Cave | SurfaceKind::Bog | SurfaceKind::Stone => Ground::Open,
        // A town's, which no Battle map holds.
        SurfaceKind::Square | SurfaceKind::Garden | SurfaceKind::Field | SurfaceKind::Quay => Ground::Open,
    }
}

/// What a room's floor of `kind` is.
fn floor_of(kind: FloorKind) -> Ground {
    match kind {
        FloorKind::Flagstone | FloorKind::Planks => Ground::Closed(Cause::Floor),
        FloorKind::Dirt | FloorKind::Grass => Ground::Open,
    }
}

/// The core layers whose objects say what ground is closed, in the order it is drawn in: the rooms of a wall plan are floored beneath what
/// is in the Floors layer. An area counts by what it is, whichever of them it lies in.
pub(crate) const CORES: [CoreKind; 5] = [CoreKind::BattleGround, CoreKind::BattleWater, CoreKind::BattleTerrain, CoreKind::BattleWalls, CoreKind::BattleFloors];

/// What closes ground of `map`, in the order it is drawn in, which says what lies uppermost: areas of ground, the rooms, areas on their
/// floors. Each layer's objects are charged to `meter` before they are looked at.
pub(crate) fn members(map: &Map, meter: &mut dyn Meter) -> Result<Vec<ObjectId>, ToolError> {
    let mut out = Vec::new();
    for core in CORES.into_iter().filter_map(|c| map.layer(c)) {
        for n in &core.nodes {
            meter.charge(n.objects().len().div_ceil(LOOKED))?;
            let counts = |id: &&ObjectId| matches!(map.object(**id).map(|o| o.payload()), Some(Payload::Surface(_) | Payload::WallPlan(_)));
            out.extend(n.objects().iter().filter(counts));
        }
    }
    Ok(out)
}

/// How many walls' ends, or objects of a layer, are looked at for one unit of work.
const LOOKED: usize = 8;

fn points(m: &MultiPolygon) -> usize {
    m.rings().map(|r| r.points().len()).sum()
}

/// The floors of a wall plan as they lie, each with its box and what it is to what grows.
type Floors = Arc<Vec<(Ground, GridRect, MultiPolygon)>>;
/// What they are worked out of: the plan's cell, its walls and its rooms. A door makes no floor another.
type FloorsKey = (u32, Vec<PlanWall>, Vec<PlanRoom>);
/// How many plans' floors are kept, and the bytes of them all.
const KEPT_FLOORS: (usize, u64) = (8, fantasymapcraft_derive::build::process_bytes(16 << 20));
/// The floors last asked for in this process: every fill near a plan asks for them, before an edit and after it, to find what is due and
/// again to plan it. In no session's account, as `line`'s bands.
static FLOORS: Shelf<FloorsKey, Floors> = Shelf::new();

#[cfg(test)]
thread_local! {
    /// How many plans' floors were worked out, for tests.
    pub(crate) static WORKED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// The floors of `plan`, worked out once however many ask.
fn floors(plan: &WallPlan) -> Result<Floors, ToolError> {
    let make = |_: &FloorsKey| {
        #[cfg(test)]
        WORKED.with(|n| n.set(n.get() + 1));
        let drawn = fantasymapcraft_battle::stored::drawn(plan).map_err(|e| ToolError::from_explain(&e))?;
        let one = |(_, kind, floor): (u64, FloorKind, MultiPolygon)| Some((floor_of(kind), floor.bounds()?, floor));
        Ok::<_, ToolError>(Arc::new(drawn.floors.into_iter().filter_map(one).collect::<Vec<_>>()))
    };
    let weigh = |(_, walls, rooms): &FloorsKey, floors: &Floors| {
        let areas: usize = floors.iter().map(|(_, _, f)| size_of::<(Ground, GridRect, MultiPolygon)>() + points(f) * size_of::<GridPoint>()).sum();
        (areas + size_of_val(walls.as_slice()) + size_of_val(rooms.as_slice())) as u64
    };
    FLOORS.find_or((plan.cell_log2, plan.walls.clone(), plan.rooms.clone()), KEPT_FLOORS, make, weigh)
}

/// The box all of `plan`, with the ways through its walls, lies in, by their ends alone; `None` for one with no wall.
fn reach_of(plan: &WallPlan) -> Option<GridRect> {
    let q = plan.sub_quanta();
    let at = |p: GridPoint| GridPoint::new(p.x.saturating_mul(q), p.y.saturating_mul(q));
    // A cell either side of a doorway, and as much for the walls' thickness.
    let by = 2 * fantasymapcraft_doc::wall_plan::SUB_PER_CELL * q;
    GridRect::bounding(plan.walls.iter().flat_map(|w| [at(w.a), at(w.b)])).map(|b| super::local::grown(b, by))
}

/// How many areas are joined at once, and how many points: each more is a join of its own, and what they come to joined again. Many that lie
/// over one another, as strokes and copies do, cross each other all along, and all at once would pass what one join may take.
const JOINED: (usize, usize) = (32, 4096);

/// What `make` makes within what is left of the allowance: spent where that is not enough.
fn within(
    meter: &mut dyn Meter,
    units: usize,
    make: impl FnOnce(&BooleanBudget) -> Result<MultiPolygon, fantasymapcraft_geom::GeomError>,
) -> Result<MultiPolygon, ToolError> {
    meter.charge(units)?;
    let (left, full) = (meter.remaining(), BooleanBudget::default());
    let budget = BooleanBudget { max_vertices: full.max_vertices.min(left), max_segment_pairs: full.max_segment_pairs.min(left), ..BooleanBudget::default() };
    match make(&budget) {
        Ok(made) => {
            meter.charge(points(&made))?;
            Ok(made)
        }
        Err(e) if budget != full && over_budget(&fantasymapcraft_lines::LinesError::Geom(e)) => Err(meter.exhaust()),
        Err(e) => Err(failed(&e)),
    }
}

/// `areas` as one, joined some at a time ([`JOINED`]).
fn joined(areas: &[&MultiPolygon], limits: &Limits, meter: &mut dyn Meter) -> Result<MultiPolygon, ToolError> {
    let mut made: Vec<MultiPolygon> = Vec::new();
    let mut some: Vec<&MultiPolygon> = Vec::new();
    let mut held = 0;
    for (n, area) in areas.iter().enumerate() {
        some.push(area);
        held += points(area);
        if n + 1 == areas.len() || some.len() >= JOINED.0 || some.len() > 1 && held >= JOINED.1 {
            made.push(match some.as_slice() {
                [one] => (*one).clone(),
                _ => {
                    let loops: Vec<&[GridPoint]> = some.iter().flat_map(|a| a.rings().map(|r| r.points())).collect();
                    within(meter, held, |budget| MultiPolygon::from_loops(&loops, limits, budget))?
                }
            });
            some.clear();
            held = 0;
        }
    }
    match made.len() {
        0 => Ok(MultiPolygon::empty()),
        1 => Ok(made.swap_remove(0)),
        _ => joined(&made.iter().collect::<Vec<_>>(), limits, meter),
    }
}

/// The ground gone through so far, in the order it is drawn in.
struct Laid<'a> {
    limits: Limits,
    closed: Vec<(Cause, MultiPolygon)>,
    /// The box about all that closed anything.
    about: Option<GridRect>,
    /// Areas that follow one another and are the same to what grows, laid together: hundreds of rooms are one join.
    next: Option<(Ground, Vec<&'a MultiPolygon>)>,
}

impl<'a> Laid<'a> {
    fn lay(&mut self, ground: Ground, area: &'a MultiPolygon, meter: &mut dyn Meter) -> Result<(), ToolError> {
        // Open ground opens only what is closed beneath it: meadow over meadow is nothing to join.
        let Some(bounds) = area.bounds() else { return Ok(()) };
        if ground != Ground::Open {
            self.about = Some(self.about.map_or(bounds, |a| a.union(bounds)));
        } else if !self.about.is_some_and(|a| a.intersects(&bounds)) {
            return Ok(());
        }
        match &mut self.next {
            Some((same, areas)) if *same == ground => areas.push(area),
            _ => {
                self.settle(meter)?;
                self.next = Some((ground, vec![area]));
            }
        }
        Ok(())
    }

    /// Lays what is waiting: it closes its place as what it is, and is over all else.
    fn settle(&mut self, meter: &mut dyn Meter) -> Result<(), ToolError> {
        let Some((ground, areas)) = self.next.take() else { return Ok(()) };
        let limits = self.limits;
        let area = joined(&areas, &limits, meter)?;
        let Some(bounds) = area.bounds() else { return Ok(()) };
        let mut work = |a: &MultiPolygon, op: BoolOp| within(meter, points(a).saturating_add(points(&area)), |budget| boolean(a, &area, op, &limits, budget));
        for (cause, has) in &mut self.closed {
            if ground != Ground::Closed(*cause) && has.bounds().is_some_and(|b| b.intersects(&bounds)) {
                *has = work(has, BoolOp::Difference)?;
            }
        }
        if let Ground::Closed(cause) = ground {
            match self.closed.iter_mut().find(|(c, _)| *c == cause) {
                Some((_, has)) => *has = work(has, BoolOp::Union)?,
                None => self.closed.push((cause, area)),
            }
        }
        Ok(())
    }
}

/// The closed ground of `map` near `near` (all of it for `None`) by what closes it, `ids` being its [`members`]. A wall plan far off costs
/// a look at its walls' ends, one near a look at each wall and room, whether or not its floors are kept ([`floors`]), so what an edit is
/// charged does not hang on what was done before it; areas are charged by their points before they are joined or cut.
pub(crate) fn closed(map: &Map, ids: &[ObjectId], near: Option<GridRect>, meter: &mut dyn Meter) -> Result<Vec<(Cause, MultiPolygon)>, ToolError> {
    let meets = |b: GridRect| near.is_none_or(|n| b.intersects(&n));
    let mut plans: Vec<(ObjectId, Floors)> = Vec::new();
    for &id in ids {
        if let Some(Payload::WallPlan(plan)) = map.object(id).map(|o| o.payload()) {
            meter.charge(plan.walls.len().div_ceil(LOOKED))?;
            if reach_of(plan).is_some_and(meets) {
                meter.charge(plan.walls.len().saturating_add(plan.rooms.len()))?;
                plans.push((id, floors(plan)?));
            }
        }
    }
    let mut laid = Laid { limits: map.meta().limits, closed: Vec::new(), about: None, next: None };
    for &id in ids {
        if let Some(Payload::Surface(s)) = map.object(id).map(|o| o.payload()) {
            meter.charge(1)?;
            if s.area.bounds().is_some_and(meets) {
                laid.lay(ground_of(s.kind), &s.area, meter)?;
            }
        } else if let Some((_, floors)) = plans.iter().find(|(of, _)| *of == id) {
            // Rooms lie beside each other: which comes first is nothing to them.
            for closes in [true, false] {
                for (ground, _, floor) in floors.iter().filter(|(ground, b, _)| (*ground != Ground::Open) == closes && meets(*b)) {
                    laid.lay(*ground, floor, meter)?;
                }
            }
        }
    }
    laid.settle(meter)?;
    let mut closed = laid.closed;
    for (id, _) in &plans {
        closed.push((Cause::Wall, area_near(map, *id, near, meter)?));
    }
    closed.retain(|(_, m)| !m.is_empty());
    Ok(closed)
}

/// Where the closed ground near `near` differs between `before` and `after`, `old` and `new` being their [`members`]: the boxes of the rings only
/// one of them has.
pub(crate) fn changed(
    (before, old): (&Map, &[ObjectId]),
    (after, new): (&Map, &[ObjectId]),
    near: Option<GridRect>,
    meter: &mut dyn Meter,
) -> Result<Vec<GridRect>, ToolError> {
    // How many more of a ring the one has than the other, by what it closes.
    let mut rings: BTreeMap<(Cause, Vec<GridPoint>), i64> = BTreeMap::new();
    for (map, ids, by) in [(before, old, -1), (after, new, 1)] {
        for (cause, area) in closed(map, ids, near, meter)? {
            meter.charge(points(&area))?;
            for ring in area.rings() {
                *rings.entry((cause, ring.points().to_vec())).or_default() += by;
            }
        }
    }
    Ok(rings.into_iter().filter(|(_, n)| *n != 0).filter_map(|((_, ring), _)| GridRect::bounding(ring)).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use fantasymapcraft_battle::{Plan, Style, ops, stored};
    use fantasymapcraft_derive::{CancelToken, NoProgress};
    use fantasymapcraft_doc::{Bookkeeping, MapKind, ObjectContent};
    use fantasymapcraft_engine::dependents::WORK_ALLOWANCE;
    use fantasymapcraft_engine::{Authority, Caller, Outcome, Session};
    use serde_json::{Value, json};

    /// A dungeon of `side` by `side` rooms two cells wide with two cells between them, its corner at the origin.
    fn dungeon(side: i64) -> WallPlan {
        let square = [[0, 0], [32, 0], [32, 32], [0, 32]].map(|[x, y]| GridPoint::new(x, y));
        let one = stored::write(&ops::draw_room(&Plan::new(), &square, Style(0), 0).unwrap().0, 16).unwrap();
        let (walls, rooms) = (one.walls.len() as u64, one.rooms.len() as u64);
        let mut all = WallPlan { walls: Vec::new(), rooms: Vec::new(), ..one.clone() };
        for (n, (i, j)) in (0..side).flat_map(|j| (0..side).map(move |i| (i, j))).enumerate() {
            let n = n as u64;
            let by = |p: GridPoint| GridPoint::new(p.x + 64 * i, p.y + 64 * j);
            let room = |r: Option<u64>| r.map(|r| r + n * rooms);
            let wall = |w: &PlanWall| PlanWall {
                id: w.id + n * walls,
                a: by(w.a),
                b: by(w.b),
                support: w.support.map(by),
                left: room(w.left),
                right: room(w.right),
                ..w.clone()
            };
            all.walls.extend(one.walls.iter().map(wall));
            all.rooms.extend(one.rooms.iter().map(|r| PlanRoom { id: r.id + n * rooms, ..r.clone() }));
        }
        let most = (side * side) as u64;
        WallPlan { next_wall: most * walls + 1, next_room: most * rooms + 1, ..all }
    }

    fn run(s: &mut Session, tool: &str, p: Value) -> Outcome {
        let authority = Authority::without_files(Caller::Mcp);
        crate::registry().unwrap().invoke(s, tool, p, &authority, &CancelToken::new(), &NoProgress).unwrap_or_else(|e| panic!("{tool}: {:?}", e.error))
    }

    /// Thousands of areas over one another, strokes and copies: a meadow of them is nothing to join and costs a look at each, and as many of
    /// water, with an island as many times over, are joined within what one edit may spend.
    #[test]
    fn thousands_of_areas_over_one_another_are_open_or_closed_as_one_is() {
        use fantasymapcraft_doc::Surface;
        const TIMES: usize = 2048;
        struct Left(usize);
        impl Meter for Left {
            fn charge(&mut self, units: usize) -> Result<(), ToolError> {
                self.0 = self.0.checked_sub(units).ok_or_else(|| self.exhaust())?;
                Ok(())
            }
            fn remaining(&self) -> usize {
                self.0
            }
            fn exhaust(&mut self) -> ToolError {
                ToolError::Failed(fantasymapcraft_base::Message::new("spent"))
            }
        }
        let mut s = Session::new();
        run(&mut s, "map.new", json!({"kind":"battle"}));
        let empty: &Map = s.map().unwrap();
        let square = |half: i64| {
            let q = 1024 * half;
            MultiPolygon::from_loops(&[[[-q, -q], [q, -q], [q, q], [-q, q]].map(|[x, y]| GridPoint::new(x, y))], &Limits::default(), &BooleanBudget::default())
                .unwrap()
        };
        // Each a little smaller than the one before it, so none is another's copy.
        let many = |kind: SurfaceKind, half: i64| (0..TIMES).map(move |n| Payload::Surface(Surface::new(kind, square(half - n as i64 / 32))));
        let of = |areas: Vec<Payload>| {
            let mut bk = Bookkeeping::default();
            while bk.ids.allocate().unwrap() <= empty.max_id().unwrap() {}
            let contents = areas.into_iter().map(|p| ObjectContent::new("Area", p)).collect();
            empty.with_new_objects(CoreKind::BattleGround, None, contents, &mut bk).unwrap().0
        };
        let closed_in = |map: &Map, left: usize| {
            let mut left = Left(left);
            let ids = members(map, &mut left).unwrap();
            let all = closed(map, &ids, None, &mut left).unwrap_or_else(|e| panic!("{e:?}"));
            let inside = |x: i64, y: i64| all.iter().any(|(_, a)| crate::object::region_contains(a, GridPoint::new(1024 * x, 1024 * y)));
            [inside(0, 0), inside(300, 0), inside(600, 0)]
        };
        assert_eq!(closed_in(&of(many(SurfaceKind::Grass, 400).collect()), 2 * TIMES), [false; 3]);
        let lake = many(SurfaceKind::Water, 400).chain(many(SurfaceKind::Grass, 200)).collect();
        assert_eq!(closed_in(&of(lake), WORK_ALLOWANCE as usize / 8), [false, true, false], "an island in its lake");
    }

    /// One room of the largest dungeon a map holds gets another floor, with two dozen woods beside its rooms: its floors are worked out once for
    /// all of them, before and after, and there is work left for as many again; so none is switched off.
    #[test]
    fn a_large_dungeon_is_worked_out_once_for_all_its_woods() {
        let mut s = Session::new().with_look(crate::packs::host_look(MapKind::Battle).unwrap()).with_packs(crate::packs::host_packs().unwrap());
        run(&mut s, "map.new", json!({"kind":"battle","half_extent_mu":8192}));
        run(&mut s, "battle.room", json!({"corners":[[0, 0], [128, 0], [128, 128], [0, 128]]}));
        let map = s.map().unwrap();
        let id = map.objects().iter().find(|o| matches!(o.payload(), Payload::WallPlan(_))).unwrap().id();
        let plan = dungeon(32);
        assert_eq!(plan.walls.len() as u64, fantasymapcraft_doc::wall_plan::MAX_PLAN_WALLS);
        let map = map.with_object(id, ObjectContent::new("Dungeon", Payload::WallPlan(plan)), &mut Bookkeeping::default()).unwrap();
        let look = s.look().cloned();
        let mut s = Session::with_map(map, look).unwrap().with_packs(crate::packs::host_packs().unwrap());
        for n in 0..24 {
            let (x, y) = (f64::from(n % 6) * 512.0 + 128.0, f64::from(n / 6) * 512.0 + 128.0);
            let lasso = json!([[x - 64.0, y - 64.0], [x + 256.0, y - 64.0], [x + 256.0, y + 256.0], [x - 64.0, y + 256.0]]);
            run(&mut s, "scatter.fill", json!({"lasso":lasso,"mix":[{"slot":"prop.rubble"}],"core":"battle.trees","seed":n}));
        }
        let before = s.map().unwrap().clone();
        WORKED.with(|n| n.set(0));
        let out = run(&mut s, "battle.restyle", json!({"room":1,"floor":"grass"}));
        assert_eq!(WORKED.with(std::cell::Cell::get), 1, "as it is now: as it was is known");
        assert!(out.notices.iter().all(|n| !n.english().contains("switched off")), "{:?}", out.notices);
        let fills = |map: &Map| map.objects().iter().filter(|o| matches!(o.payload(), Payload::FillArea(f) if f.adapts)).count();
        assert_eq!((fills(&before), fills(s.map().unwrap())), (24, 24));
        let mut work = fantasymapcraft_engine::dependents::Work::new(WORK_ALLOWANCE);
        super::super::adapt::dependents().discover(&before, s.map().unwrap(), s.packs(), &mut work).unwrap();
        assert!(work.used() < WORK_ALLOWANCE / 2, "{} of {WORK_ALLOWANCE}", work.used());
    }
}
