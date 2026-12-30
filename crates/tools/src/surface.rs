//! `surface.draw`: areas of ground (`doc::Surface`), each from an outline of points, straight or smooth, and its
//! holes: a town's squares, gardens, fields, water and quays (R6 C2), and a Battle map's flagstone, planks, dirt,
//! grass, water and pits (R7 B1).
//!
//! Each of a town's goes by default where it is drawn best: a square into the Streets layer, so streets
//! open into it; water and quays into Water; gardens and fields into Ground. An outline may cross
//! itself: what it goes round at all is in the area. A hole takes its area away, wherever its
//! points run.
//!
//! **On a Battle map** the points stand on sixteenths of a cell, as a room's corners do, and what lies over what
//! follows from the layer: an area in Ground, Water or Terrain is under every room, one in Floors on the rooms' floors. One wholly inside
//! the rooms (a pool, a pit, a rug of grass) goes by default into Floors, where it shows, any other (a yard, a moat)
//! into the layer of its kind (`doc`'s `surface::home`), so the rooms it is drawn round or across stand on it. The result says which, and which rooms it meets.

use fantasymapcraft_base::{Message, QUANTA_PER_MU};
use fantasymapcraft_doc::surface::{MAX_SURFACE_VERTICES, home};
use fantasymapcraft_doc::{CoreKind, Map, MapKind, ObjectContent, Payload, PayloadKind, Surface, SurfaceKind};
use fantasymapcraft_engine::tool::{Area, Effects, ModeSet, Outcome, ParamLimits, ParamType, Params, Status, ToolSpec, parse_params};
use fantasymapcraft_engine::{Authority, Key, Keys, ReadWriteSet, ToolError, Tx};
use fantasymapcraft_format::Patch;
use fantasymapcraft_geom::{BoolOp, BooleanBudget, GridPoint, MultiPolygon, boolean};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};

pub mod paint;
pub mod pier;

use crate::line::{Point, budget, check_name, check_point, failed, grid, lit, target_layer};
use crate::object::id;
use crate::route::Curve;

/// The most points of an outline and its holes together: under `lines`' steps with the three a
/// smooth ring adds.
pub const MAX_POINTS: usize = 4000;
/// The most holes of an area.
pub const MAX_HOLES: usize = 64;

pub const SPECS: &[ToolSpec] = &[ToolSpec {
    id: "surface.draw",
    title: "Draw area",
    summary: "Draws an area of ground from its outline. On a City map: a square that streets open into, a garden, a field with furrows, water or a quay. On a Battle map: flagstone, planks, dirt, grass, water or a pit, on the rooms' floor when it lies inside rooms, else under them; and bog, stone, rock or deep water, always under them. Outdoors it takes away the rock that would lie over it, and water runs on over it, as with `surface.paint`; a bridge of planks goes on `battle.floors`.",
    beginner: "Draw a square, a garden, water, a pit or another area of ground.",
    area: Area::Surface,
    modes: ModeSet::CITY.union(ModeSet::BATTLE),
    effects: Effects::EDITS,
    params: Params::of::<DrawSurface>(),
    limits: ParamLimits::SMALL,
    status: Status::Ready,
    deps: draw_deps,
    run: draw,
}];

/// What an area is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Square,
    Garden,
    Field,
    Water,
    Quay,
    Flagstone,
    Planks,
    Dirt,
    Grass,
    Pit,
    Bog,
    Stone,
    Rock,
    DeepWater,
}

impl Kind {
    fn stored(self) -> SurfaceKind {
        match self {
            Kind::Square => SurfaceKind::Square,
            Kind::Garden => SurfaceKind::Garden,
            Kind::Field => SurfaceKind::Field,
            Kind::Water => SurfaceKind::Water,
            Kind::Quay => SurfaceKind::Quay,
            Kind::Flagstone => SurfaceKind::Flagstone,
            Kind::Planks => SurfaceKind::Planks,
            Kind::Dirt => SurfaceKind::Dirt,
            Kind::Grass => SurfaceKind::Grass,
            Kind::Pit => SurfaceKind::Pit,
            Kind::Bog => SurfaceKind::Bog,
            Kind::Stone => SurfaceKind::Stone,
            Kind::Rock => SurfaceKind::Rock,
            Kind::DeepWater => SurfaceKind::DeepWater,
        }
    }
}

/// What History calls water drawn by its outline on a Battle map, as the window's tool is called there.
const POOL: &str = "Draw a pool";

/// What `kind` is called, for an area with no name of its own: a translation key.
pub fn kind_name(kind: SurfaceKind) -> &'static str {
    match kind {
        SurfaceKind::Square => "Square",
        SurfaceKind::Garden => "Garden",
        SurfaceKind::Field => "Field",
        SurfaceKind::Water => "Water",
        SurfaceKind::Quay => "Quay",
        SurfaceKind::Flagstone => "Flagstone",
        SurfaceKind::Planks => "Planks",
        SurfaceKind::Dirt => "Earth",
        SurfaceKind::Grass => "Grass",
        SurfaceKind::Pit => "Pit",
        SurfaceKind::Cave => "Cave",
        SurfaceKind::Bog => "Bog",
        SurfaceKind::Stone => "Stone",
        SurfaceKind::Rock => "Cliff",
        SurfaceKind::DeepWater => "Deep water",
    }
}

/// `surface.draw`'s parameters.
#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DrawSurface {
    /// On a City map `square`, `garden`, `field`, `water` or `quay`; on a Battle map `flagstone`, `planks`, `dirt`,
    /// `grass`, `water`, `pit`, `bog`, `stone` (bare rock underfoot), `rock` (a mass that rises, a boundary) or `deep_water`
    /// (drawn without a bank: give `roughness`, or draw the water it lies in first).
    pub kind: Kind,
    /// 3 to 4000 points in map units; the last is joined to the first. On a Battle map each goes to the nearest
    /// sixteenth of a cell.
    pub outline: Vec<Point>,
    /// At most 64 areas left out, each of at least 3 points; 4000 points in all with the outline.
    #[serde(default)]
    pub holes: Vec<Vec<Point>>,
    /// `straight` (the one when left out) joins the points with straight edges, `smooth` with a
    /// curve through them; the holes too.
    #[serde(default)]
    pub curve: Option<Curve>,
    /// At most 256 bytes; what it is when left out.
    #[schemars(transform = fantasymapcraft_engine::tools::describe_name)]
    #[serde(default)]
    pub name: Option<String>,
    /// The core layer: `city.streets` for a square, `city.ground` for a garden or a field,
    /// `city.water` for water or a quay when left out; any of the three is taken. On a Battle map, when left out,
    /// `battle.floors` (on the rooms' floors) for an area wholly inside rooms, and under the rooms for any other `battle.water` for
    /// water, `battle.terrain` for rock and `battle.ground` for the rest; deep water, bog, stone and rock lie only under them.
    #[serde(default)]
    pub core: Option<String>,
    /// The user layer of that core layer to draw into; its current one when left out.
    #[serde(default)]
    pub layer: Option<u64>,
    /// Whether an area under the rooms of a Battle map takes away the rock that would lie over it (water stays until it is erased); when left out, it does
    /// where neither `core` nor `layer` is given.
    #[serde(default)]
    pub cuts: Option<bool>,
    /// 0 to 1, on a Battle map: lays an area under the rooms as `surface.paint` lays a stroke. Its edge is as irregular as that
    /// command's `roughness` makes it, 0 the outline's own; it joins its own kind there, unless it has a `name`; and `deep_water` gets water with
    /// a bank round it. An area that goes on the rooms' floors keeps its outline. Not with `core`.
    #[serde(default)]
    pub roughness: Option<f64>,
}

/// Refuses an outline, with its holes, that is no area or has too many points.
pub(crate) fn check_outline(outline: &[Point], holes: &[Vec<Point>]) -> Result<(), ToolError> {
    if outline.len() < 3 {
        return Err(fantasymapcraft_engine::invalid!("outline", "must have at least 3 points"));
    }
    if holes.len() > MAX_HOLES {
        return Err(fantasymapcraft_engine::invalid!("holes", "must be at most 64"));
    }
    if holes.iter().any(|h| h.len() < 3) {
        return Err(fantasymapcraft_engine::invalid!("holes", "must have at least 3 points each"));
    }
    if holes.iter().map(Vec::len).fold(outline.len(), usize::saturating_add) > MAX_POINTS {
        return Err(fantasymapcraft_engine::invalid!("outline", "must have at most 4000 points, its holes' included"));
    }
    outline.iter().try_for_each(|&p| check_point("outline", p))?;
    holes.iter().flatten().try_for_each(|&p| check_point("holes", p))
}

impl ParamType for DrawSurface {
    fn check(&self) -> Result<(), ToolError> {
        check_outline(&self.outline, &self.holes)?;
        check_name(self.name.as_deref(), false)?;
        self.layer.map(id).transpose()?;
        if self.roughness.is_some_and(|r| !(0.0..=1.0).contains(&r)) {
            return Err(fantasymapcraft_engine::invalid!("roughness", "must be a number from 0 to 1"));
        }
        if self.roughness.is_some() && (self.core.is_some() || self.cuts == Some(false)) {
            return Err(fantasymapcraft_engine::invalid!(
                "roughness",
                "is for an area that goes where its kind goes and takes away what lies over it: leave out core and cuts"
            ));
        }
        Ok(())
    }
}

impl DrawSurface {
    /// Whether it takes away what would lie over it.
    fn cuts(&self) -> bool {
        self.cuts.unwrap_or(self.core.is_none() && (self.layer.is_none() || self.roughness.is_some()))
    }

    /// The layer named, if one is, which must be one of `map`'s that takes areas.
    fn named(&self, map: MapKind) -> Result<Option<CoreKind>, ToolError> {
        let Some(named) = &self.core else { return Ok(None) };
        match CoreKind::from_id(named).filter(|c| c.map_kind() == map && c.accepts(PayloadKind::Surface)) {
            Some(core) => Ok(Some(core)),
            None if map == MapKind::Battle => {
                Err(fantasymapcraft_engine::invalid!("core", "must be battle.ground, battle.water, battle.terrain or battle.floors on a Battle map"))
            }
            None => Err(fantasymapcraft_engine::invalid!("core", "must be city.ground, city.water or city.streets on a City map")),
        }
    }
}

fn draw_deps(p: &Value, map: Option<&Map>) -> ReadWriteSet {
    let Some((p, kind)) = parse_params::<DrawSurface>(p).ok().zip(map.map(Map::kind)) else { return ReadWriteSet::writes_map(p, map) };
    match (p.named(kind), kind) {
        // Which of the two depends on the rooms, which are read in any case.
        (Ok(core), MapKind::Battle) => {
            let cores = [home(p.kind.stored(), kind), CoreKind::BattleFloors].into_iter().filter(|_| core.is_none()).chain(core);
            // By itself, outdoors, it cuts what lies over it, wherever that is.
            let cut = if p.cuts() { paint::reached(map) } else { Keys::NONE };
            // One id more for the layer, where it comes with this, and one for the water round what is deep.
            let ids = if p.roughness.is_some() { 3 } else { 2 };
            let mut set = ReadWriteSet::edits(Keys::of(cores.map(Key::Core).chain(cut.iter().copied())), ids);
            let rooms = map.and_then(crate::rooms::plan_object).map(Key::Object);
            set.reads = Keys::of(set.reads.iter().copied().chain([Key::Core(CoreKind::BattleWalls)]).chain(rooms));
            set
        }
        (core, kind) => ReadWriteSet::edits(Keys::of([Key::Core(core.ok().flatten().unwrap_or(home(p.kind.stored(), kind)))]), 1),
    }
}

/// Where an area drawn on Battle map `map` goes when no layer is named, the rooms it meets, in the order they were
/// made, and whether they hold all of it: on their floors, in Floors, where they do, but for what lies outdoors alone, else under them, in
/// the layer of `kind`.
fn among_rooms(map: &Map, area: &MultiPolygon, kind: SurfaceKind, cancel: &fantasymapcraft_derive::CancelToken) -> Result<(CoreKind, Vec<u64>), ToolError> {
    let (limits, budget) = (map.meta().limits, BooleanBudget::default());
    let (mut rest, mut met) = (area.clone(), Vec::new());
    for (room, floor) in crate::rooms::floors_of(map)? {
        if cancel.is_cancelled() {
            return Err(ToolError::Cancelled);
        }
        if !floor.bounds().zip(area.bounds()).is_some_and(|(a, b)| a.intersects(&b)) {
            continue;
        }
        if !boolean(area, &floor, BoolOp::Intersection, &limits, &budget).map_err(|e| failed(&e))?.is_empty() {
            met.push(room);
            rest = boolean(&rest, &floor, BoolOp::Difference, &limits, &budget).map_err(|e| failed(&e))?;
        }
    }
    let on_floors = rest.is_empty() && !fantasymapcraft_doc::surface::outdoors(kind);
    Ok((if on_floors { CoreKind::BattleFloors } else { home(kind, MapKind::Battle) }, met))
}

/// The core layer `surface.draw` puts an area of `kind` inside `outline` into when none is named: what an editor names a user layer in.
pub fn drawn_into(map: &Map, outline: &[Point], curve: Option<Curve>, kind: SurfaceKind) -> Result<CoreKind, ToolError> {
    if map.kind() != MapKind::Battle {
        return Ok(home(kind, map.kind()));
    }
    let area = outlined(map, outline, &[], curve)?;
    Ok(among_rooms(map, &area, kind, &fantasymapcraft_derive::CancelToken::new())?.0)
}

/// The bounds of what is painted or drawn of rock on Battle map `map` that is shown and reaches within `radius` map units of `at`, all in map
/// units: what a stroke of so wide a brush there joins. `None` where there is none.
pub fn rock_near(map: &Map, at: [f64; 2], radius: f64) -> Option<[[f64; 2]; 2]> {
    let mu = |p: GridPoint| [p.x as f64 / QUANTA_PER_MU as f64, p.y as f64 / QUANTA_PER_MU as f64];
    let mut found: Option<[[f64; 2]; 2]> = None;
    let shown = paint::grounds(map).filter(|(_, _, _, s, _, shown)| *shown && s.kind == SurfaceKind::Rock);
    for part in shown.flat_map(|(_, _, _, s, ..)| s.area.polygons()) {
        let b = part.outer().bounds();
        let (lo, hi) = (mu(b.min()), mu(b.max()));
        if (0..2).any(|i| at[i] + radius < lo[i] || at[i] - radius > hi[i]) {
            continue;
        }
        let (mut inside, mut close) = (false, false);
        for (a, b) in part.rings().flat_map(fantasymapcraft_geom::Ring::edges).map(|(a, b)| (mu(a), mu(b))) {
            let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
            let long2 = dx * dx + dy * dy;
            let along = if long2 > 0.0 { (((at[0] - a[0]) * dx + (at[1] - a[1]) * dy) / long2).clamp(0.0, 1.0) } else { 0.0 };
            let (x, y) = (at[0] - a[0] - along * dx, at[1] - a[1] - along * dy);
            close |= x * x + y * y <= radius * radius;
            inside ^= (a[1] > at[1]) != (b[1] > at[1]) && at[0] < a[0] + dx * (at[1] - a[1]) / dy;
        }
        if inside || close {
            let was = found.unwrap_or([lo, hi]);
            found = Some([[was[0][0].min(lo[0]), was[0][1].min(lo[1])], [was[1][0].max(hi[0]), was[1][1].max(hi[1])]]);
        }
    }
    found
}

/// The ring through `points`, closed, as it is drawn: through them in a curve when `smooth`.
fn ring(map: &Map, points: &[Point], smooth: bool) -> Result<Vec<GridPoint>, ToolError> {
    let place = |p: Point| if map.kind() == MapKind::Battle { crate::rooms::on_sixteenths(map, p) } else { grid(map, p) };
    let mut points = points.iter().map(|&p| place(p)).collect::<Result<Vec<_>, _>>()?;
    points.dedup();
    while points.len() > 1 && points.first() == points.last() {
        points.pop();
    }
    let n = points.len();
    let &[first, second, ..] = points.as_slice() else { return Ok(points) };
    if !smooth || n < 3 {
        return Ok(points);
    }
    // A curve takes its direction at a point from the points on either side, so the ring is laid
    // out with one more before its start and one after its end, whose stretches are left out.
    let mut steps = Vec::with_capacity(n + 3);
    steps.extend(points.last().copied());
    steps.extend_from_slice(&points);
    steps.extend([first, second]);
    let spans = fantasymapcraft_lines::route_spans(&steps, true, &map.meta().limits, &budget()).map_err(|e| failed(&e))?;
    Ok(spans.iter().skip(1).take(n).flat_map(|s| s.split_last().map_or(&[][..], |(_, rest)| rest)).copied().collect())
}

/// The area on `map` inside an outline, its holes taken out.
pub(crate) fn outlined(map: &Map, outline: &[Point], holes: &[Vec<Point>], curve: Option<Curve>) -> Result<MultiPolygon, ToolError> {
    let limits = map.meta().limits;
    let most = usize::try_from(MAX_SURFACE_VERTICES).unwrap_or(usize::MAX);
    let budget = BooleanBudget { max_vertices: 4 * most, max_segment_pairs: 16 * most, ..BooleanBudget::default() };
    let smooth = matches!(curve, Some(Curve::Smooth));
    // Each on its own, so neither a loop's direction nor holes that overlap count.
    let filled = |points: &[Point]| MultiPolygon::from_loops(&[ring(map, points, smooth)?], &limits, &budget).map_err(|e| failed(&e));
    let mut area = filled(outline)?;
    for hole in holes {
        area = boolean(&area, &filled(hole)?, BoolOp::Difference, &limits, &budget).map_err(|e| failed(&e))?;
    }
    if area.is_empty() {
        return Err(fantasymapcraft_engine::invalid!("outline", "encloses no area"));
    }
    let vertices: usize = area.rings().map(|r| r.points().len()).sum();
    if vertices > most {
        return Err(ToolError::Failed(
            Message::new("The area would have {count} points; it keeps at most {max}.")
                .with("count", lit(vertices.to_string()))
                .with("max", lit(MAX_SURFACE_VERTICES.to_string())),
        ));
    }
    Ok(area)
}

fn draw(tx: &mut Tx<'_>, _: &Authority, params: &Value) -> Result<Outcome, ToolError> {
    let p = parse_params::<DrawSurface>(params)?;
    let map = tx.map()?;
    let kind = p.kind.stored();
    if !kind.is_of(map.kind()) {
        return Err(match map.kind() {
            MapKind::Battle => {
                fantasymapcraft_engine::invalid!("kind", "must be flagstone, planks, dirt, grass, water, pit, bog, stone, rock or deep_water on a Battle map")
            }
            _ => fantasymapcraft_engine::invalid!("kind", "must be square, garden, field, water or quay on a City map"),
        });
    }
    if map.kind() == MapKind::Battle && matches!(kind, SurfaceKind::Water | SurfaceKind::DeepWater) {
        tx.call_it(POOL)?;
    }
    let map = tx.map()?;
    let (named, cuts) = (p.named(map.kind())?, p.cuts());
    let area = outlined(map, &p.outline, &p.holes, p.curve)?;
    if tx.cancel().is_cancelled() {
        return Err(ToolError::Cancelled);
    }
    if p.roughness.is_some() && map.kind() != MapKind::Battle {
        return Err(fantasymapcraft_engine::invalid!("roughness", "is for Battle maps"));
    }
    let (core, rooms) = match map.kind() {
        MapKind::Battle => {
            let (within, met) = among_rooms(map, &area, kind, tx.cancel())?;
            (named.unwrap_or(within), Some(met))
        }
        _ => (named.unwrap_or(home(kind, map.kind())), None),
    };
    if !kind.lies_in(core) {
        return Err(fantasymapcraft_engine::invalid!("core", "is a layer such an area does not lie in"));
    }
    let parts = area.polygons().len();
    if let Some(roughness) = p.roughness.filter(|_| core != CoreKind::BattleFloors) {
        let ((core, _), done) = paint::poured(tx, (kind, p.name), p.layer, &area, roughness)?;
        let mut out = Outcome::value(json!({ "parts": parts, "core": core.id() }));
        told(&mut out, &done);
        out.value["object"] = json!(done.object.map(fantasymapcraft_base::ObjectId::raw));
        under_rooms(&mut out, kind, core, &rooms.unwrap_or_default());
        return Ok(out);
    }
    // Deep water lies where the water that holds it does, whatever layer that is in.
    let holder = if kind == SurfaceKind::DeepWater && named.is_none() && p.layer.is_none() { paint::met(map, SurfaceKind::Water, &area)? } else { None };
    let (core, layer) = match holder {
        Some(holder) => holder,
        None => {
            // The layer itself, where this is the first thing in it.
            let map = tx.map_with(core)?;
            (core, target_layer(&map, core, p.layer)?)
        }
    };
    let name = p.name.unwrap_or_else(|| kind_name(kind).to_owned());
    let mut out = Outcome::value(json!({ "parts": parts, "core": core.id() }));
    // Outdoors, and by itself, it is laid as the Ground brush lays the same shape.
    if rooms.is_some() && cuts && core != CoreKind::BattleFloors {
        let done = paint::drawn(tx, (kind, name), (core, layer), area)?;
        told(&mut out, &done);
    } else {
        let object = tx.allocate()?;
        tx.apply(Patch::ObjectInsert { core, layer: Some(layer), id: object, content: ObjectContent::new(name, Payload::Surface(Surface::new(kind, area))) })?;
        tx.report_id("object", object)?;
        let over = if rooms.is_some() { paint::over(tx.map()?, object)? } else { 0 };
        if over > 0 {
            out.notices.push(Message::plural(
                "It lies under {n} area of water or rock, which covers it there. Drawn with no layer named, it takes rock away; water stays until it is erased.",
                "It lies under {n} areas of water or rock, which cover it there. Drawn with no layer named, it takes rock away; water stays until it is erased.",
                over,
            ));
        }
    }
    if let Some(rooms) = rooms {
        under_rooms(&mut out, kind, core, &rooms);
    }
    Ok(out)
}

/// What laying an area outdoors `done` beside it, as `out` tells it.
fn told(out: &mut Outcome, done: &paint::Done) {
    out.value["cut"] = json!(done.cut);
    out.value["removed"] = json!(done.removed);
    out.value["locked"] = json!(done.locked);
    if done.water {
        out.value["covers_water"] = json!(true);
    }
    if done.runs_on {
        out.value["water_runs_on"] = json!(true);
    }
    out.notices.extend(done.notice());
}

/// Where an area drawn into `core` of a Battle map lies beside the `rooms` it meets.
fn under_rooms(out: &mut Outcome, kind: SurfaceKind, core: CoreKind, rooms: &[u64]) {
    out.value["lies"] = json!(if core == CoreKind::BattleFloors { "on the floors" } else { "under the rooms" });
    out.value["rooms"] = json!(rooms);
    if core != CoreKind::BattleFloors && !fantasymapcraft_doc::surface::outdoors(kind) && !rooms.is_empty() {
        out.notices.push(Message::plural(
            "It lies under {n} room, whose floor covers it there. To have it on the floor, draw it into the Floors layer.",
            "It lies under {n} rooms, whose floors cover it there. To have it on the floors, draw it into the Floors layer.",
            u64::try_from(rooms.len()).unwrap_or(u64::MAX),
        ));
    }
}
