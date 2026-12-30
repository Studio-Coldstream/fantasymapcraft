//! What a fill reads besides its own parameters (D110): its area when it was made from an object,
//! and the sources it keeps to or off. Every one is stored **by reference** (an object, a user
//! layer or group, a whole core layer: `doc::FillSource`) and read here, from the map's stored
//! geometry, each time the fill is derived; nothing is copied into the fill area but the area it
//! was last derived on (`doc::FillArea::shape`).
//!
//! **What an object's area is.** A painted region's outline, a realm's intent, a biome's core (only
//! where the biome itself is named, never by its layer), another fill's area, and a river's or route's drawn band as `lines` builds it (the shape LI3 draws). Other
//! objects have no area: named alone they are refused; inside a layer or core layer they are
//! passed over. A Battle map's wall plan is, to keep off, its walls and a clear cell either side of each
//! way through them (`battle::stored::kept_clear`, R7 B5); it is nothing to fill.
//!
//! **Land.** "Kept on land" (and every `bound` source) is the area symbols stay on: the union of
//! every painted region of the mode's land layer (`world.land`, `city.ground`), hidden or not, as
//! the line commands find the coast, cut down to each bound source in turn. The mode's water
//! regions (`world.water`, `city.water`) are then shapes to keep off. Stored geometry only: hiding a
//! layer moves nothing (adaptive-layers note §3). A Battle map has no land to stay on: there its closed
//! ground, rooms, walls, water, rock and pits, is kept off ([`super::open`]).
//!
//! **Roads** kept off are swept by how far the fill's symbols are drawn from their anchors
//! ([`super::Clearance`]): a symbol stands nowhere its drawing would lie over a road or trail, as
//! well as nowhere its footprint would touch one. A tree's crown rises above its anchor, so a road
//! keeps trees off the ground below it by a crown's height. That is a fill's `roads` at `whole` (`doc::RoadRoom`), a new fill's
//! usual; at `feet` a road keeps off the footprints alone. A road of dashes alone is as wide as they are for either. A fill that says
//! neither, stored before it could, is swept too and sees no road of dashes alone, as it was arranged.
//!
//! **Rivers and lakes** kept off are swept the same way where a fill's `water` is `whole`, a new fill's usual; at `feet`, and in a
//! fill that says neither, they keep off the footprints alone, as anything else kept off (other areas) does. The sea is what is
//! not land, and is kept off by the footprint too.
//!
//! **By their outlines.** All of that is so of a fill of recipe 1. The symbols of a newer one keep off by the outline of their drawings where those
//! keep off by the box about them, and by the outline of their footprints where those keep off by a circle ([`Outlined`]).
//!
//! **Symbols others placed** in a layer kept off (a town, a house, a bed) are kept off too, though they have no area:
//! [`super::stands`].
//!
//! **What was read** is listed for the stamp: what the caller or the fill names by id
//! ([`Ground::objects`]), and everything found inside layers ([`Ground::many`]), so a preview's Keep
//! is refused with `base_changed` when any of it changed.

use fantasymapcraft_base::{Message, ObjectId, QUANTA_PER_MU};
use fantasymapcraft_derive::CancelToken;
use fantasymapcraft_doc::{CoreKind, FillArea, FillSource, LayerId, Map, MapKind, NodeKind, PaintedKind, Payload, PayloadKind, SourceRef, SourceRole};
use fantasymapcraft_engine::ToolError;
use fantasymapcraft_geom::{BoolOp, BooleanBudget, GridPoint, GridRect, MultiPolygon, boolean};

use std::collections::BTreeMap;

use super::Clearance;
use super::stands::Stand;
use crate::line::{failed, lit};
use crate::symbol::not_found;
use fantasymapcraft_doc::RoadRoom;

/// What reading sources costs, charged before the work is done (R5 AD1a: adapting's one work
/// allowance bounds every source it reads). The commands' own reads are bounded by their counts
/// instead ([`Free`]).
pub(crate) trait Meter {
    fn charge(&mut self, units: usize) -> Result<(), ToolError>;
    /// What is left: what construction may build at most.
    fn remaining(&self) -> usize;
    /// Marks the allowance spent: construction stopped at it.
    fn exhaust(&mut self) -> ToolError;
}

/// No allowance: a command's reads, bounded by [`MAX_SOURCE_AREAS`] and [`MAX_SOURCE_LINES`].
pub(crate) struct Free;

impl Meter for Free {
    fn charge(&mut self, _: usize) -> Result<(), ToolError> {
        Ok(())
    }
    fn remaining(&self) -> usize {
        usize::MAX
    }
    fn exhaust(&mut self) -> ToolError {
        ToolError::Failed(Message::new("A source could not be read within its bounds."))
    }
}

/// What a river's centreline sample is charged, as a share of what is left: its base, centreline
/// and banks, and the hulls of its pieces (up to six points). `lines` refuses before building past
/// the samples it is given, with `TooLong`.
const SAMPLE_UNITS: usize = 12;

/// The booleans a river's outline may take (its first and its joint rounds): each gets an equal
/// share of what is left.
const BOOLEANS: usize = fantasymapcraft_lines::MAX_JOINT_ROUNDS as usize + 1;

/// Whether `e` is `lines` refusing a line for the budget it was given, before building past it.
pub(crate) fn over_budget(e: &fantasymapcraft_lines::LinesError) -> bool {
    use fantasymapcraft_geom::GeomError;
    use fantasymapcraft_lines::LinesError;
    matches!(
        e,
        LinesError::TooLong { .. }
            | LinesError::CurveSamples { .. }
            | LinesError::TooManyDashes { .. }
            | LinesError::Geom(GeomError::TooManyVertices { .. } | GeomError::TooComplex { .. } | GeomError::TooMuchMemory { .. })
    )
}

#[cfg(test)]
thread_local! {
    /// Vertices of the areas built for sources, for tests to see what construction ran.
    pub(crate) static BUILT: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    /// How `lines` last refused a source for the allowance, for tests.
    pub(crate) static REFUSED: std::cell::RefCell<Option<String>> = const { std::cell::RefCell::new(None) };
}

/// Object `id`'s area, never built past a small multiple of what `meter` has left. A painted
/// region's outline, a realm's intent and a fill's shape are charged their exact vertices before
/// they are read. A river or route is built as its band alone ([`crate::line::band_within`]: no
/// dashes, no second band) within what is left: its samples at [`SAMPLE_UNITS`] each, each of its
/// [`BOOLEANS`] booleans' vertices and segment pairs an equal share. `lines` refuses before
/// building past them, which spends the allowance; then what it built is charged. What is built
/// before those checks (a river's cut corners, up to 16 points per step; a route's rectangle and
/// flattened disc per step) is bounded by its steps, so the work stays within about three times
/// what is left plus a bound per step.
pub(crate) fn metered_area(map: &Map, id: ObjectId, meter: &mut dyn Meter) -> Result<MultiPolygon, ToolError> {
    area_near(map, id, None, meter)
}

/// [`metered_area`], of a Battle map's walls only those near `near` (`battle::stored::kept_clear_near`), united alone:
/// a fill in one room costs its own walls, not the dungeon's.
pub(crate) fn area_near(map: &Map, id: ObjectId, near: Option<GridRect>, meter: &mut dyn Meter) -> Result<MultiPolygon, ToolError> {
    area_within(map, id, (near, false), meter)
}

/// [`area_near`], a road of dashes alone `dashed` as wide as they are.
fn area_within(map: &Map, id: ObjectId, (near, dashed): (Option<GridRect>, bool), meter: &mut dyn Meter) -> Result<MultiPolygon, ToolError> {
    let object = map.object(id).ok_or_else(|| not_found(id.raw()))?;
    let area = match object.payload() {
        Payload::Line(l) => {
            meter.charge(l.steps.len())?;
            // Those a river is drawn by are laid out for it.
            for id in crate::joins::laid_out_by(map, id) {
                if let Some(Payload::Line(on)) = map.object(id).map(|o| o.payload()) {
                    meter.charge((fantasymapcraft_derive::build::river_points(on).min(1e15) as usize).saturating_mul(SAMPLE_UNITS))?;
                }
            }
            band(map, l, dashed, meter)?
        }
        Payload::Painted { painted, .. } => {
            meter.charge(painted.outline.vertex_count())?;
            area_of(map, id)?
        }
        Payload::Realm(r) => {
            meter.charge(r.intent.rings().map(|g| g.points().len()).sum())?;
            area_of(map, id)?
        }
        Payload::Biome(b) => {
            meter.charge(b.area.rings().map(|g| g.points().len()).sum())?;
            area_of(map, id)?
        }
        Payload::Surface(s) => {
            meter.charge(s.area.rings().map(|g| g.points().len()).sum())?;
            area_of(map, id)?
        }
        Payload::FillArea(f) => {
            meter.charge(f.shape.rings().map(|g| g.points().len()).sum())?;
            area_of(map, id)?
        }
        Payload::WallPlan(p) => {
            let pieces = wall_pieces(p, near, meter)?;
            // As a river's: within what is left, so a plan of thousands of walls crossing each other spends the
            // allowance instead of passing it.
            let left = meter.remaining();
            let full = BooleanBudget::default();
            let budget =
                BooleanBudget { max_vertices: full.max_vertices.min(left), max_segment_pairs: full.max_segment_pairs.min(left), ..BooleanBudget::default() };
            let area = match union_within(map, &pieces, &budget) {
                Ok(a) => a,
                Err(e) if budget != full && over_budget(&fantasymapcraft_lines::LinesError::Geom(e)) => return Err(meter.exhaust()),
                Err(e) => return Err(failed(&e)),
            };
            meter.charge(area.rings().map(|g| g.points().len()).sum())?;
            area
        }
        _ => area_of(map, id)?,
    };
    #[cfg(test)]
    BUILT.with(|b| b.set(b.get() + area.rings().map(|g| g.points().len()).sum::<usize>()));
    Ok(area)
}

/// The band of the line `l`, built within what `meter` has left ([`metered_area`]), a road of dashes alone `dashed` as wide as they are.
fn band(map: &Map, l: &fantasymapcraft_doc::Line, dashed: bool, meter: &mut dyn Meter) -> Result<MultiPolygon, ToolError> {
    let left = meter.remaining();
    let full = crate::line::budget();
    let mut budget = full;
    budget.max_samples = budget.max_samples.min(left / SAMPLE_UNITS);
    budget.boolean.max_vertices = budget.boolean.max_vertices.min(left / BOOLEANS);
    budget.boolean.max_segment_pairs = budget.boolean.max_segment_pairs.min(left / BOOLEANS);
    let limited = budget != full;
    let area = match crate::line::band_of(map, l, dashed, &budget) {
        Ok(a) => a,
        // Refused for what is left: the allowance is spent. Any other refusal is the
        // line's own, said as it is.
        Err(e) if limited && over_budget(&e) => {
            #[cfg(test)]
            REFUSED.with(|r| *r.borrow_mut() = Some(format!("{e:?}")));
            return Err(meter.exhaust());
        }
        Err(e) => return Err(failed(&e)),
    };
    meter.charge(area.rings().map(|g| g.points().len()).sum())?;
    Ok(area)
}

/// What things keep off of `plan` near `near` (all of it for `None`), in pieces: its walls and openings charged for the
/// look at each, and [`SWEPT_UNITS`] for each built.
pub(crate) fn wall_pieces(plan: &fantasymapcraft_doc::WallPlan, near: Option<GridRect>, meter: &mut dyn Meter) -> Result<Vec<MultiPolygon>, ToolError> {
    let count = plan.walls.len().saturating_add(plan.openings.len());
    meter.charge(if near.is_some() { count } else { count.saturating_mul(SWEPT_UNITS) })?;
    let pieces = fantasymapcraft_battle::stored::kept_clear_near(plan, near).map_err(|e| ToolError::from_explain(&e))?;
    if near.is_some() {
        meter.charge(pieces.len().saturating_mul(SWEPT_UNITS))?;
    }
    Ok(pieces)
}

/// Where what keeps the symbols of the fill `area`, in `layer` of `map`, off can lie: its bounds grown by as far as
/// `scatter` reads a footprint (at most [`fantasymapcraft_scatter::MAX_FOOTPRINT_SPACINGS`] spacings).
pub(crate) fn near_of(map: &Map, layer: LayerId, area: &FillArea) -> Option<GridRect> {
    area.shape.bounds().map(|b| near_to(b, area.spacing_mu * map.effective_scale(layer, false)))
}

/// `b` grown by as far as `scatter` reads a footprint of symbols `spacing` map units apart.
pub(crate) fn near_to(b: GridRect, spacing: f64) -> GridRect {
    let by = (spacing * QUANTA_PER_MU as f64 * fantasymapcraft_scatter::MAX_FOOTPRINT_SPACINGS).ceil().clamp(0.0, 1e15) as i64 + 2;
    let (lo, hi) = (b.min(), b.max());
    GridRect::new(GridPoint::new(lo.x.saturating_sub(by), lo.y.saturating_sub(by)), GridPoint::new(hi.x.saturating_add(by), hi.y.saturating_add(by)))
}

fn vertices(areas: &[MultiPolygon]) -> usize {
    areas.iter().map(|a| a.rings().map(|g| g.points().len()).sum::<usize>()).sum()
}

/// The objects in user layer or group `layer` and below it, its core layer's objects charged to
/// `meter` before the scan is made.
fn scan_layer(map: &Map, layer: LayerId, meter: &mut dyn Meter) -> Result<Option<Vec<ObjectId>>, ToolError> {
    meter.charge(fantasymapcraft_engine::tx::core_of_node(map, layer).map_or(0, |c| objects_in(map, Some(c))))?;
    Ok(in_layer(map, layer))
}

/// How many objects core layer `core` holds: what a scan of it costs.
fn objects_in(map: &Map, core: Option<CoreKind>) -> usize {
    core.and_then(|c| map.layer(c)).map_or(0, |c| c.nodes.iter().map(|n| n.objects().len()).sum())
}

/// The mode's land layer, if it has one.
pub(crate) fn land_core(kind: MapKind) -> Option<CoreKind> {
    match kind {
        MapKind::World => Some(CoreKind::WorldLand),
        MapKind::City => Some(CoreKind::CityGround),
        MapKind::Battle => None,
    }
}

/// The mode's water layer, if it has one.
pub(crate) fn water_core(kind: MapKind) -> Option<CoreKind> {
    match kind {
        MapKind::World => Some(CoreKind::WorldWater),
        MapKind::City => Some(CoreKind::CityWater),
        MapKind::Battle => None,
    }
}

fn no_area(id: ObjectId) -> ToolError {
    ToolError::Failed(
        Message::new("Object {id} has no area: only painted areas, realms, areas of a town, fill areas, rivers and routes have one.")
            .with("id", lit(id.raw().to_string())),
    )
}

/// The area of object `id` (see the [module](self) docs), refused for one without an area.
pub(crate) fn area_of(map: &Map, id: ObjectId) -> Result<MultiPolygon, ToolError> {
    let object = map.object(id).ok_or_else(|| not_found(id.raw()))?;
    match object.payload() {
        Payload::Painted { kind: PaintedKind::Region, painted } => Ok(painted.outline.to_region()),
        Payload::Realm(r) => Ok(r.intent.clone()),
        Payload::Biome(b) => Ok(b.area.clone()),
        Payload::Surface(s) => Ok(s.area.clone()),
        Payload::FillArea(f) => Ok(f.shape.clone()),
        Payload::Line(l) => crate::line::band_within(map, l, &crate::line::budget()).map_err(|e| failed(&e)),
        _ => Err(no_area(id)),
    }
}

/// Whether object `id` has an area a source of `role` reads, without building it. A wall plan is only kept off: its
/// walls and the ways through them are nowhere for a symbol to stand.
fn has_area(map: &Map, id: ObjectId, role: SourceRole) -> bool {
    match map.object(id).map(|o| o.payload()) {
        Some(Payload::WallPlan(_)) => role == SourceRole::Avoid,
        Some(
            Payload::Painted { kind: PaintedKind::Region, .. }
            | Payload::Realm(_)
            | Payload::Biome(_)
            | Payload::Surface(_)
            | Payload::FillArea(_)
            | Payload::Line(_),
        ) => true,
        _ => false,
    }
}

/// Whether object `id` counts where a source of `role` names the layer it is in: one with an area, but not a
/// biome, which colours the land layer's land and is none of it, nor, to keep off when `beside`, a fill.
fn counts_in_layer(map: &Map, id: ObjectId, role: SourceRole, beside: bool) -> bool {
    has_area(map, id, role)
        && match map.object(id).map(|o| o.payload()) {
            Some(Payload::Biome(_)) => false,
            Some(Payload::FillArea(_)) => !(beside && role == SourceRole::Avoid),
            _ => true,
        }
}

/// Whether core layer `core`, named whole by a fill in the core layer `home`, is kept off for what stands in it alone
/// ([`super::stands`]): a town's Buildings by its own fills, and a Battle map's Props, Trees and Terrain by those of all three, where fills
/// lie through each other as they are strewn (trees among bushes, rubble among bones, rocks in a wood). A fill there is kept off by its own
/// name or its layer's.
fn beside(core: CoreKind, home: Option<CoreKind>) -> bool {
    let strewn = |c| matches!(c, CoreKind::BattleProps | CoreKind::BattleTrees | CoreKind::BattleTerrain);
    home.is_some_and(|home| core == CoreKind::CityBuildings && home == core || strewn(core) && strewn(home))
}

/// The core layer the fill `own` is in, or `home`, that a fill not yet made goes into.
fn home_of(map: &Map, own: Option<ObjectId>, home: Option<CoreKind>) -> Option<CoreKind> {
    own.and_then(|o| fantasymapcraft_engine::tx::core_of_object(map, o)).or(home)
}

/// The objects in user layer or group `layer` and every node below it, in layer order.
pub(crate) fn in_layer(map: &Map, layer: LayerId) -> Option<Vec<ObjectId>> {
    let core = map.layers().iter().find(|c| c.node(layer).is_some())?;
    let mut inside = std::collections::BTreeSet::new();
    let mut out = Vec::new();
    // Parents come before their children.
    for n in &core.nodes {
        if n.id == layer || n.parent.is_some_and(|p| inside.contains(&p)) {
            inside.insert(n.id);
            if let NodeKind::Layer { objects } = &n.kind {
                out.extend(objects.iter().copied());
            }
        }
    }
    Some(out)
}

/// The objects in core layer `core`, in layer order.
fn in_core(map: &Map, core: CoreKind) -> Vec<ObjectId> {
    map.layer(core).map(|c| c.nodes.iter().flat_map(|n| n.objects().iter().copied()).collect()).unwrap_or_default()
}

/// The painted regions of core layer `core`.
fn regions(map: &Map, core: Option<CoreKind>) -> Vec<ObjectId> {
    core.map(|c| in_core(map, c))
        .unwrap_or_default()
        .into_iter()
        .filter(|&id| matches!(map.object(id).map(|o| o.payload()), Some(Payload::Painted { kind: PaintedKind::Region, .. })))
        .collect()
}

/// The source as stored, from a caller's parameters: refused when it names nothing in this map,
/// an object without an area, or a core layer of another kind of map.
pub(crate) fn check_given(map: &Map, source: FillSource) -> Result<(), ToolError> {
    match source.of {
        SourceRef::Object(id) if !has_area(map, id, source.role) => match map.object(id) {
            None => Err(not_found(id.raw())),
            Some(_) => Err(no_area(id)),
        },
        SourceRef::Object(_) => Ok(()),
        SourceRef::Layer(layer) if in_layer(map, layer).is_none() => {
            Err(ToolError::Failed(Message::new("Layer {layer} is not in this map.").with("layer", lit(layer.0.raw().to_string()))))
        }
        SourceRef::Layer(_) => Ok(()),
        SourceRef::Core(core) if core.map_kind() != map.kind() => {
            Err(ToolError::Failed(Message::new("This map has no {core} layer.").with("core", lit(core.id()))))
        }
        SourceRef::Core(_) => Ok(()),
    }
}

/// The core layer `source`, a layer or core layer, is or is in.
fn core_named(map: &Map, source: SourceRef) -> Option<CoreKind> {
    match source {
        SourceRef::Core(core) => Some(core),
        SourceRef::Layer(layer) => fantasymapcraft_engine::tx::core_of_node(map, layer),
        SourceRef::Object(_) => None,
    }
}

/// Whether `source` is a layer of names, which have no area to keep to or off: [`super::stands`] keeps clear of them.
fn of_names(map: &Map, source: SourceRef) -> bool {
    core_named(map, source).is_some_and(|c| c.accepts(PayloadKind::Label))
}

/// Refuses to link `source` when nothing that layer can ever hold has an area, so that the link would do nothing.
pub(crate) fn check_counts(map: &Map, source: FillSource) -> Result<(), ToolError> {
    const WITH_AREA: [PayloadKind; 5] = [PayloadKind::PaintedRegion, PayloadKind::Instance, PayloadKind::FillArea, PayloadKind::Line, PayloadKind::Realm];
    let Some(core) = core_named(map, source.of).filter(|c| !WITH_AREA.iter().any(|&k| c.accepts(k))) else { return Ok(()) };
    Err(ToolError::Failed(if of_names(map, source.of) {
        names_do_not_count()
    } else {
        Message::new("Nothing in the {layer} layer has an area for a fill to keep to or off.").with("layer", lit(core.english_name()))
    }))
}

fn names_do_not_count() -> Message {
    Message::new("A fill keeps clear of names, and of settlements and landmarks, by `places` (scatter.update), not by a layer to keep to or off.")
}

/// What a fill keeps to and off, read from the map, and what was read.
#[derive(Debug, Default)]
pub(crate) struct Ground {
    /// The area symbols stay on, when the fill is kept on land or has bound sources.
    pub land: Option<MultiPolygon>,
    /// The shapes symbols keep off.
    pub avoid: Vec<MultiPolygon>,
    /// For a stroke, instead of `avoid`: the outlines of those themselves near it, closed loops, each off which its symbols are moved, not
    /// across it, and the edges of them, and of the land, near it, each swept by its symbols.
    pub outlines: Vec<Vec<GridPoint>>,
    pub hulls: Vec<Vec<GridPoint>>,
    /// For a fill whose symbols keep off by their outlines ([`Outlined`]): the edges of `avoid` and of `land` near it, each swept by them, and
    /// what each is of.
    pub swept: Vec<Vec<GridPoint>>,
    pub swept_causes: Vec<Cause>,
    /// The symbols others placed ([`super::stands`]).
    pub stands: Vec<fantasymapcraft_scatter::Stand>,
    /// What each of `stands` is.
    pub stand_stops: Vec<Stop>,
    /// Their digest, for the stamp ([`super::stands::digest`]); `None` with none.
    pub stood: Option<[u8; 32]>,
    /// Objects read by id: the sources named alone.
    pub objects: Vec<ObjectId>,
    /// Objects read in bulk: what layers and core layers held.
    pub many: Vec<ObjectId>,
    /// What the fill could not read and passed over (rule 15).
    pub notices: Vec<Message>,
    /// What each shape of `avoid` is, in order: to say why a symbol kept by hand stands where
    /// the fill places none.
    pub causes: Vec<Cause>,
}

/// What a shape a fill keeps off is, as the user is told it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Cause {
    Road,
    Water,
    /// The shore of the land it keeps to, or the edge of what else it does.
    Shore,
    /// A Battle map's wall or the way through one.
    Wall,
    /// A Battle map's laid floor or paving, a pit in its ground, and a mass of rock.
    Floor,
    Pit,
    Rock,
    /// Another fill: its whole area.
    Fill(ObjectId),
    Other,
}

/// What object `id`, kept off, is: a route or anything in the roads' layer is a road, a river or
/// anything in the water layer is water.
pub(crate) fn cause_of(map: &Map, id: ObjectId) -> Cause {
    use fantasymapcraft_doc::LineShape;
    match map.object(id).map(|o| o.payload()) {
        Some(Payload::Line(l)) => match l.shape {
            LineShape::Route { .. } => return Cause::Road,
            LineShape::River { .. } => return Cause::Water,
        },
        Some(Payload::WallPlan(_)) => return Cause::Wall,
        Some(Payload::FillArea(_)) => return Cause::Fill(id),
        None => return Cause::Other,
        _ => {}
    }
    match fantasymapcraft_engine::tx::core_of_object(map, id) {
        Some(CoreKind::WorldPlaces | CoreKind::CityStreets) => Cause::Road,
        Some(CoreKind::WorldWater | CoreKind::CityWater) => Cause::Water,
        _ => Cause::Other,
    }
}

/// How many of the fills kept off are named, and among how many of them those in the way of the most places are looked for.
const NAMED: usize = 3;
const FILLS: usize = 48;
/// How many reasons are given.
const REASONS: usize = 3;
/// How many symbols a fill at full density places in each cell of its lattice where nothing is kept off, about.
const HELD: f64 = 0.55;
/// The share of what its area would hold below which a fill whose places are only too near what it keeps off is said to place few: beside
/// walls and roads there is always a strip without any, and symbols that stand close fill what is left of a small room.
const FEW: f64 = 1.0 / 3.0;

/// What keeps a fill's symbols from a place.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Stop {
    Road,
    Water,
    Shore,
    Fill,
    Wall,
    Ground,
    Place,
    Name,
    Symbol,
    Area,
}

/// How many kinds of [`Stop`] there are, each with a bit of a word for its mark; the fills' own have those after.
const KINDS: usize = STOPS.len();
const STOPS: [Stop; 10] = [Stop::Road, Stop::Water, Stop::Shore, Stop::Fill, Stop::Wall, Stop::Ground, Stop::Place, Stop::Name, Stop::Symbol, Stop::Area];
const _: () = assert!(KINDS + FILLS <= 64);

impl Stop {
    fn mark(self) -> u64 {
        STOPS.iter().position(|s| *s == self).map_or(0, |i| 1 << i)
    }

    fn of(cause: Cause) -> Stop {
        match cause {
            Cause::Road => Stop::Road,
            Cause::Water => Stop::Water,
            Cause::Shore => Stop::Shore,
            Cause::Wall => Stop::Wall,
            Cause::Floor | Cause::Pit | Cause::Rock => Stop::Ground,
            Cause::Fill(_) => Stop::Fill,
            Cause::Other => Stop::Area,
        }
    }

    /// What the thing `id`, placed by itself, is.
    fn of_stand(map: &Map, id: ObjectId) -> Stop {
        match map.object(id).map(|o| o.payload()) {
            Some(Payload::Label(_)) => Stop::Name,
            Some(Payload::Instance { .. }) if super::stands::may_be_place(map, id) => Stop::Place,
            _ => Stop::Symbol,
        }
    }

    /// Its name for programs.
    pub(crate) fn id(self) -> &'static str {
        match self {
            Stop::Road => "roads",
            Stop::Water => "water",
            Stop::Shore => "land",
            Stop::Fill => "fills",
            Stop::Wall => "walls",
            Stop::Ground => "closed_ground",
            Stop::Place => "places",
            Stop::Name => "names",
            Stop::Symbol => "symbols",
            Stop::Area => "areas",
        }
    }

    /// That it keeps symbols from `n` of the `tried` places of a fill.
    fn said(self, n: u64, tried: u64) -> Message {
        let said = match self {
            Stop::Road => Message::new("{n} of the {tried} places in its area are too near roads."),
            Stop::Water => Message::new("{n} of the {tried} places in its area are in or too near rivers and lakes."),
            Stop::Shore => Message::new("{n} of the {tried} places in its area are off the land it keeps to, or too near its edge."),
            Stop::Fill => Message::new("{n} of the {tried} places in its area lie in other fills that it keeps off with their whole areas, or too near them."),
            Stop::Wall => Message::new("{n} of the {tried} places in its area are too near walls or doorways."),
            Stop::Ground => Message::new("{n} of the {tried} places in its area are on floors, water, rock or pits, or too near them."),
            Stop::Place => Message::new("{n} of the {tried} places in its area are too near settlements and landmarks."),
            Stop::Name => Message::new("{n} of the {tried} places in its area are too near names."),
            Stop::Symbol => Message::new("{n} of the {tried} places in its area are given up to symbols placed by hand."),
            Stop::Area => Message::new("{n} of the {tried} places in its area are too near other areas that it keeps off."),
        };
        let number = |n: u64| i64::try_from(n).unwrap_or(i64::MAX);
        said.with("n", number(n)).with("tried", number(tried))
    }
}

/// Why a fill places few symbols, or none.
#[derive(Clone, Debug, Default)]
pub(crate) struct Sparse {
    /// The places in its area, and how many of them each kind of thing keeps symbols from, the most first: one that two keep them from is
    /// counted for both, but for symbols placed by hand among the fill's own: those count only where one of its own would stand.
    pub tried: u64,
    pub stopped: Vec<(Stop, u64)>,
    /// What to say (rule 15), the first thing first.
    pub notices: Vec<Message>,
}

/// Why a fill placed far fewer symbols than its area would hold at its density, or none, as what it keeps off turned away places there were in
/// it: by how many each kind of thing did, as `scatter` counted them by their `marks` while it placed (`done`).
pub(crate) fn sparse(map: &Map, marks: &Marks, done: &fantasymapcraft_scatter::Scattered) -> Sparse {
    let report = &done.report;
    // The share of the places turned away, and of the symbols then chosen the share that symbols placed by hand took.
    let (tried, chosen) = (report.candidates.saturating_sub(report.outside), report.taken + report.thinned + report.placed);
    let share = |part: u64, of: u64| if of == 0 { 0.0 } else { part as f64 / of as f64 };
    let (away, taken) = (share(report.masked.saturating_sub(report.taken), tried), share(report.taken, chosen));
    // Of what it would hold, how much stands there, but for what its density leaves out: more than the share of places left when it is
    // crowded, as those turned away were places for symbols that others stand in for.
    let full = share(report.thinned + report.placed, tried) * f64::from(fantasymapcraft_scatter::DARTS) / HELD;
    let none = report.placed == 0;
    if none && report.masked == 0 {
        let why = if tried == 0 {
            Message::new("No symbol was placed: the area is too small for symbols that stand this far apart.")
        } else {
            Message::new("No symbol was placed: at this density none falls in so small an area.")
        };
        return Sparse { tried, stopped: Vec::new(), notices: vec![why] };
    }
    if !none && ((1.0 - away) * (1.0 - taken) >= 0.5 || full >= 0.5) {
        return Sparse::default();
    }
    let mut stopped: Vec<(Stop, u64)> = STOPS.iter().map(|s| (*s, count(&done.kept, s.mark()))).filter(|(_, n)| *n > 0).collect();
    stopped.sort_by_key(|&(stop, n)| (std::cmp::Reverse(n), stop));
    let wide = matches!(stopped.first(), Some((Stop::Water | Stop::Shore | Stop::Fill | Stop::Symbol, _)));
    if !none && full >= FEW && !wide {
        return Sparse::default();
    }
    let mut notices = vec![if none {
        Message::new("No symbol was placed.")
    } else {
        Message::plural("Only one symbol was placed.", "Only {n} symbols were placed.", report.placed)
    }];
    for &(stop, n) in stopped.iter().take(REASONS) {
        notices.push(stop.said(n, tried));
        if stop == Stop::Fill {
            notices.extend(marks.named_fills(map, &done.kept));
        }
    }
    if stopped.len() > 1 {
        notices.push(Message::new("A place may be counted for more than one of these, and may have more in its way than is counted here."));
    }
    notices.push(Message::new("What a fill keeps off is said by its `roads` and `water`, `places`, `keep_on_land`, `bound` and `avoid` (scatter.update)."));
    Sparse { tried, stopped, notices }
}

/// Marks for what `ground` keeps off, by which `scatter` counts the places each keeps symbols from as it places them
/// ([`fantasymapcraft_scatter::fill_told`]): one for each kind of thing, and one more for each fill of the first [`FILLS`] near the area.
pub(crate) struct Marks {
    avoid: Vec<u64>,
    stands: Vec<u64>,
    hulls: Vec<u64>,
    fills: Vec<ObjectId>,
}

impl Marks {
    pub(crate) fn of(ground: &Ground, area: &FillArea) -> Marks {
        let near = area.shape.bounds();
        let mut fills: Vec<ObjectId> = Vec::new();
        for (shape, cause) in ground.avoid.iter().zip(&ground.causes) {
            if let Cause::Fill(id) = cause
                && fills.len() < FILLS
                && !fills.contains(id)
                && shape.bounds().zip(near).is_some_and(|(a, b)| a.intersects(&b))
            {
                fills.push(*id);
            }
        }
        let mark = |cause: &Cause| {
            let own = if let Cause::Fill(id) = cause { fills.iter().position(|f| f == id).map_or(0, |i| 1 << (KINDS + i)) } else { 0 };
            Stop::of(*cause).mark() | own
        };
        Marks {
            avoid: ground.causes.iter().map(mark).collect(),
            stands: ground.stand_stops.iter().map(|s| s.mark()).collect(),
            hulls: ground.swept_causes.iter().map(mark).collect(),
            fills,
        }
    }

    pub(crate) fn told(&self) -> fantasymapcraft_scatter::Told<'_> {
        fantasymapcraft_scatter::Told { land: Stop::Shore.mark(), avoid: &self.avoid, stands: &self.stands, hulls: &self.hulls }
    }

    /// The fills kept off that keep symbols from the most places, by name.
    fn named_fills(&self, map: &Map, kept: &BTreeMap<u64, u64>) -> Option<Message> {
        let count = |(i, id): (usize, &ObjectId)| (*id, count(kept, 1 << (KINDS + i)));
        let mut most: Vec<(ObjectId, u64)> = self.fills.iter().enumerate().map(count).filter(|(_, n)| *n > 0).collect();
        most.sort_by_key(|&(id, n)| (std::cmp::Reverse(n), id));
        let named = |id: ObjectId| {
            let name = map.object(id).map(|o| o.name()).unwrap_or_default();
            if name.is_empty() { id.raw().to_string() } else { format!("{name} ({})", id.raw()) }
        };
        let named: Vec<String> = most.into_iter().take(NAMED).map(|(id, _)| named(id)).collect();
        (!named.is_empty()).then(|| {
            Message::new("Most of those in {fills}. To place symbols among theirs, give an `avoid` without them or their layer ([] for nothing).")
                .with("fills", lit(named.join(", ")))
        })
    }
}

/// How many of the places `kept` tells of are kept by what has `mark`.
fn count(kept: &BTreeMap<u64, u64>, mark: u64) -> u64 {
    kept.iter().filter(|(marks, _)| *marks & mark != 0).map(|(_, n)| n).sum()
}

/// The union of the areas of `ids` (where any of them is), as one region.
fn union(map: &Map, areas: &[MultiPolygon]) -> Result<MultiPolygon, ToolError> {
    union_within(map, areas, &BooleanBudget::default()).map_err(|e| failed(&e))
}

fn union_within(map: &Map, areas: &[MultiPolygon], budget: &BooleanBudget) -> Result<MultiPolygon, fantasymapcraft_geom::GeomError> {
    let loops: Vec<&[GridPoint]> = areas.iter().flat_map(|a| a.rings().map(|r| r.points())).collect();
    if loops.is_empty() {
        return Ok(MultiPolygon::empty());
    }
    MultiPolygon::from_loops(&loops, &map.meta().limits, budget)
}

/// Whether object `id` is a road, trail or other route: what a fill's symbols are drawn clear of.
pub(crate) fn is_route(map: &Map, id: ObjectId) -> bool {
    matches!(map.object(id).map(|o| o.payload()), Some(Payload::Line(l)) if matches!(l.shape, fantasymapcraft_doc::LineShape::Route { .. }))
}

/// How much room a fill leaves the roads and the water it keeps off, as it is stored.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Rooms {
    pub roads: Option<RoadRoom>,
    pub water: Option<RoadRoom>,
    /// How wide the banks count of a river that gives them no width, and of a lake, in map units: `doc`'s usual width when `None`.
    pub bank: Option<f64>,
}

impl Rooms {
    pub(crate) fn of(area: &FillArea) -> Rooms {
        Rooms { roads: area.roads, water: area.water, bank: area.bank_mu }
    }

    /// How far past its water the bank of a river or a lake `id` counts as drawn, in map units: half its line.
    pub(crate) fn bank_of(self, map: &Map, id: ObjectId) -> f64 {
        bank_of(map, id).or(self.bank).unwrap_or(fantasymapcraft_doc::object::USUAL_BANK_MU) / 2.0
    }

    /// Whether `id`, kept off, is swept by how far the fill's symbols are drawn: a road, but for one kept off by their feet alone,
    /// and a river or lake the fill leaves that room.
    pub(crate) fn sweeps(self, map: &Map, id: ObjectId) -> bool {
        if is_route(map, id) { self.roads != Some(RoadRoom::Feet) } else { self.water == Some(RoadRoom::Whole) && cause_of(map, id) == Cause::Water }
    }

    /// What of `by`, a symbol whole and its feet, `id` is swept by.
    pub(crate) fn sweep(self, map: &Map, id: ObjectId, by: &[Sweep; 2]) -> Sweep {
        if !self.sweeps(map, id) {
            by[1].clone()
        } else if is_route(map, id) {
            by[0].clone()
        } else {
            // Whole symbols clear the line of a bank too.
            by[0].wider(self.bank_of(map, id))
        }
    }
}

/// The area of `id`, kept off: a route's band, a river or a lake swept by `clear` as `rooms` says (the module docs), nothing when that comes nowhere near `near`, a Battle map's walls near `near`
/// ([`area_near`]), anything else's area as it is.
pub(crate) fn avoided_area(
    map: &Map,
    id: ObjectId,
    (clear, rooms): (Clearance, Rooms),
    near: Option<GridRect>,
    meter: &mut dyn Meter,
) -> Result<MultiPolygon, ToolError> {
    let clear = if rooms.sweeps(map, id) { clear } else { Clearance::default() };
    if !is_route(map, id) {
        let area = area_near(map, id, near, meter)?;
        let bank = rooms.bank_of(map, id);
        let clear_of_bank = Clearance { side: clear.side + bank, up: clear.up + bank, down: clear.down + bank };
        return if clear == Clearance::default() { Ok(area) } else { swept_water(map, area, (clear_of_bank, near), meter) };
    }
    // A road that comes nowhere near is not built: a town has hundreds, and a park in it a few about it.
    if let Some(near) = near
        && let Some(band) = super::local::bounds_of(map, id, meter)?
        && !super::local::swept_rect(band, clear).intersects(&near)
    {
        return Ok(MultiPolygon::empty());
    }
    let area = area_within(map, id, (near, rooms.roads.is_some()), meter)?;
    swept(map, &area, clear, meter)
}

/// How wide river `id` says its banks are, in map units; nothing for one that leaves it to the look, and for a lake.
pub(crate) fn bank_of(map: &Map, id: ObjectId) -> Option<f64> {
    use fantasymapcraft_doc::LineShape;
    match map.object(id).map(|o| o.payload()) {
        Some(Payload::Line(l)) if let LineShape::River { preset, .. } = &l.shape => preset.bank_mu,
        _ => None,
    }
}

/// How wide `look` draws the banks of a river that gives them no width, when that is not what a fill that says nothing of it takes them to be.
pub(crate) fn drawn_banks(look: Option<&fantasymapcraft_pack::Look>) -> Option<f64> {
    use fantasymapcraft_doc::line::{MAX_ROUTE_WIDTH_MU, MIN_ROUTE_WIDTH_MU};
    let wide = look.map(fantasymapcraft_derive::build::river_bank_mu)?;
    // A look may draw a line of a width no bank is given: the nearest one that is.
    FillArea::banks_of(if wide > 0.0 { wide.clamp(MIN_ROUTE_WIDTH_MU, MAX_ROUTE_WIDTH_MU) } else { 0.0 })
}

/// `area` swept by `clear`: every point from which a symbol's drawing (its anchor there) would
/// touch it. The area itself and, along each of its edges, the hull of the edge moved to each
/// corner of the drawing's box turned about the anchor (the box reaches `up` above its anchor, so
/// the sweep reaches `up` below the area).
pub(crate) fn swept(map: &Map, area: &MultiPolygon, clear: Clearance, meter: &mut dyn Meter) -> Result<MultiPolygon, ToolError> {
    let q = QUANTA_PER_MU as f64;
    let (side, above, below) = ((clear.side * q).round(), (clear.down * q).round(), (clear.up * q).round());
    if !(side.is_finite() && above.is_finite() && below.is_finite()) || side + above + below < 1.0 {
        return Ok(area.clone());
    }
    let sweep = sweep_of(map, &area.rings().map(|r| r.points()).collect::<Vec<_>>(), clear, meter)?;
    boolean(area, &sweep, BoolOp::Union, &map.meta().limits, &BooleanBudget::default()).map_err(|e| failed(&e))
}

/// The hulls of [`swept`] along the closed `lines`, as one area.
fn sweep_of(map: &Map, lines: &[&[GridPoint]], clear: Clearance, meter: &mut dyn Meter) -> Result<MultiPolygon, ToolError> {
    let loops = hulls_of(lines, &corners(clear), |_| true, meter)?;
    MultiPolygon::from_loops(&loops, &map.meta().limits, &BooleanBudget::default()).map_err(|e| failed(&e))
}

/// The corners of the box a symbol drawn as far as `clear` lies in, turned about its anchor.
fn corners(clear: Clearance) -> [GridPoint; 4] {
    let q = QUANTA_PER_MU as f64;
    let (side, above, below) = ((clear.side * q).round() as i64, (clear.down * q).round() as i64, (clear.up * q).round() as i64);
    [(-side, -above), (side, -above), (side, below), (-side, below)].map(|(x, y)| GridPoint::new(x, y))
}

/// Each edge of the closed `lines` swept by the shape of the corners `by`, of those that `near` says matter by the box about them then: the hull of the
/// edge moved to each corner of it.
fn hulls_of(lines: &[&[GridPoint]], by: &[GridPoint], near: impl Fn(GridRect) -> bool, meter: &mut dyn Meter) -> Result<Vec<Vec<GridPoint>>, ToolError> {
    let Some(reach) = GridRect::bounding(by.iter().copied()) else { return Ok(Vec::new()) };
    let by = hull(by.to_vec());
    let edges: usize = lines.iter().map(|l| l.len()).sum();
    meter.charge(edges.saturating_mul(SWEPT_UNITS))?;
    let mut loops = Vec::new();
    for pts in lines {
        for (i, &a) in pts.iter().enumerate() {
            let b = pts.get(i + 1).copied().or_else(|| pts.first().copied()).unwrap_or(a);
            let (lo, hi) = (GridPoint::new(a.x.min(b.x), a.y.min(b.y)), GridPoint::new(a.x.max(b.x), a.y.max(b.y)));
            let reached = GridRect::new(
                GridPoint::new(lo.x.saturating_add(reach.min().x), lo.y.saturating_add(reach.min().y)),
                GridPoint::new(hi.x.saturating_add(reach.max().x), hi.y.saturating_add(reach.max().y)),
            );
            if !near(reached) {
                continue;
            }
            let hull = moved_along(&by, a, b);
            if hull.len() >= 3 {
                loops.push(hull);
            }
        }
    }
    Ok(loops)
}

/// The share of how far a symbol is drawn to which the outline of water is followed as it is swept.
const FOLLOWED: f64 = 0.25;

/// [`swept`] of a river or a lake, whose outline has many edges, each far shorter than a symbol is wide, whose sweeps would lie over
/// one another by the thousand: followed point by point only as closely as the symbols are large, and swept that much farther, so
/// nothing of it is left out. Only its sweeps that come `near` are united, where that is given: nothing is asked of it elsewhere.
fn swept_water(map: &Map, area: MultiPolygon, (clear, near): (Clearance, Option<GridRect>), meter: &mut dyn Meter) -> Result<MultiPolygon, ToolError> {
    let step = followed(clear);
    let reach = (step * QUANTA_PER_MU as f64).round();
    if !(reach.is_finite() && reach >= 1.0) {
        return swept(map, &area, clear, meter);
    }
    let wider = Clearance { side: clear.side + step, up: clear.up + step, down: clear.down + step };
    let loops = inner(std::slice::from_ref(&area), near);
    swept_along(map, &[area], (&corners(wider), reach), near, loops, meter)
}

/// The rings of `areas`, as they are inside `near`, where that is given.
fn inner(areas: &[MultiPolygon], near: Option<GridRect>) -> Vec<Vec<GridPoint>> {
    let rings = areas.iter().flat_map(|a| a.rings()).map(|r| near.map_or_else(|| r.points().to_vec(), |near| as_seen(r.points(), near)));
    rings.filter(|ring| ring.len() >= 3).collect()
}

/// How far apart the points of an outline are that is followed only as closely as symbols drawn as far as `clear` are large, in map units.
pub(crate) fn followed(clear: Clearance) -> f64 {
    clear.side.min(clear.up.max(clear.down)) * FOLLOWED
}

/// The outlines of `areas`, closed lines, by points `reach` quanta apart: every point left out is within that of the last one kept.
fn followed_by(areas: &[MultiPolygon], reach: f64) -> Vec<Vec<GridPoint>> {
    let far = |a: GridPoint, b: GridPoint| {
        let (dx, dy) = ((a.x - b.x) as f64, (a.y - b.y) as f64);
        dx * dx + dy * dy >= reach * reach
    };
    let rings = areas.iter().flat_map(|a| a.rings()).map(|ring| {
        let mut kept: Vec<GridPoint> = Vec::new();
        for &p in ring.points() {
            if kept.last().is_none_or(|&last| far(last, p)) {
                kept.push(p);
            }
        }
        kept
    });
    rings.collect()
}

/// `loops` and the outlines of `areas` swept by the shape of the corners `by`, followed by points `reach` quanta apart, which `by` is that
/// much larger for.
fn swept_along(
    map: &Map,
    areas: &[MultiPolygon],
    (by, reach): (&[GridPoint], f64),
    near: Option<GridRect>,
    mut loops: Vec<Vec<GridPoint>>,
    meter: &mut dyn Meter,
) -> Result<MultiPolygon, ToolError> {
    meter.charge(vertices(areas))?;
    let lines = followed_by(areas, reach);
    let hulls = hulls_of(&lines.iter().map(Vec::as_slice).collect::<Vec<_>>(), by, |r| near.is_none_or(|near| r.intersects(&near)), meter)?;
    // Those that follow one another lie over one another, each over many: united some at a time first, what is left to unite has a
    // small share of their edges.
    let limits = &map.meta().limits;
    let unite = |loops: &[Vec<GridPoint>]| {
        #[cfg(test)]
        UNITED.with(|n| n.set(n.get() + loops.iter().map(Vec::len).sum::<usize>()));
        MultiPolygon::from_loops(loops, limits, &BooleanBudget::default()).map_err(|e| failed(&e))
    };
    for some in hulls.chunks(TOGETHER) {
        loops.extend(unite(some)?.rings().map(|r| r.points().to_vec()));
    }
    unite(&loops)
}

#[cfg(test)]
thread_local! {
    /// Points united for what is kept to and off, for tests to see how many a stroke needs.
    pub(crate) static UNITED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// What a stroke reads the ground by: its symbols are placed once, and nothing is asked of the ground again.
#[derive(Debug)]
pub(crate) struct Close {
    /// Where one of its symbols may stand. What the ground is beyond it is not worked out.
    pub near: super::local::Beside,
    /// What keeps its symbols off is swept by, whole and by their feet alone.
    pub by: [Sweep; 2],
}

impl Close {
    /// Where anything can matter to them.
    fn reached(&self) -> GridRect {
        super::local::grown(self.near.all, self.by.iter().map(Sweep::far).max().unwrap_or(0))
    }
}

/// How the symbols of a fill placed from `doc`'s `FILL_BY_OUTLINE` on keep off: by the outline of their drawings, or of their footprints, as a
/// stroke's do ([`Close`]), so a mountain stands as near a road above it as it is high and not as it is wide. What it keeps off is asked for
/// as it is, and its edges, each swept, one by one ([`fantasymapcraft_scatter::Mask::hulls`]); so too the edges of the land.
///
/// Each edge is swept alone and exactly where an edit may change some of them and not others: a shore, a wall. A river or road, which any
/// change to it makes due along its whole length, is followed as closely as its symbols are large.
#[derive(Clone, Debug)]
pub(crate) struct Outlined {
    /// Where its symbols' anchors can be.
    pub at: GridRect,
    /// What keeps them off is swept by, whole and by their feet alone.
    pub by: [Sweep; 2],
}

/// What a hull kept beside others is charged, being asked about and never united.
const HULL_UNITS: usize = 4;

impl Outlined {
    /// How the land, and what else it keeps to, and what closes a Battle map's ground are swept: a wood comes to the shore, its crowns over the
    /// sea behind it.
    pub(crate) fn feet(&self) -> &Sweep {
        &self.by[1]
    }

    /// How far any of its symbols reaches from its anchor, each way, a bank's width counted, in quanta: `[left, up, right, down]` from what
    /// it keeps off to where an anchor is kept off by it.
    pub(crate) fn reach(&self, rooms: Rooms) -> [i64; 4] {
        let bank = rooms.bank.unwrap_or(fantasymapcraft_doc::object::USUAL_BANK_MU);
        let bank = if bank.is_finite() { (bank * QUANTA_PER_MU as f64).ceil().clamp(0.0, 1e15) as i64 } else { 0 };
        let most = |of: fn(&GridPoint) -> i64| self.by.iter().flat_map(|by| &by.0).map(of).max().unwrap_or(0).max(0).saturating_add(bank);
        [most(|p| -p.x), most(|p| -p.y), most(|p| p.x), most(|p| p.y)]
    }

    /// The edges of `lines`, closed, that keep an anchor in `at` off, each swept by `by`.
    pub(crate) fn edges(&self, lines: &[Vec<GridPoint>], by: &Sweep, at: GridRect, meter: &mut dyn Meter) -> Result<Vec<Vec<GridPoint>>, ToolError> {
        meter.charge(lines.iter().map(Vec::len).sum())?;
        let hulls = hulls_of(&lines.iter().map(Vec::as_slice).collect::<Vec<_>>(), &by.0, |r| r.intersects(&at), &mut Free)?;
        meter.charge(hulls.len().saturating_mul(HULL_UNITS))?;
        Ok(hulls)
    }

    /// The areas of `id`, kept off, as they are, and their edges near its symbols, swept; nothing for what comes nowhere near.
    pub(crate) fn area(&self, map: &Map, id: ObjectId, (near, rooms): (Option<GridRect>, Rooms), meter: &mut dyn Meter) -> Result<Kept, ToolError> {
        let by = rooms.sweep(map, id, &self.by);
        let reached = super::local::grown(self.at, by.far());
        if super::local::rough_bounds(map, id).is_some_and(|b| !b.intersects(&reached)) {
            return Ok((Vec::new(), Vec::new()));
        }
        let (areas, step) = match map.object(id).map(|o| o.payload()) {
            Some(Payload::Line(l)) if is_route(map, id) => {
                meter.charge(l.steps.len())?;
                let parts = stretches(l, reached);
                (parts.iter().map(|part| band(map, part, rooms.roads.is_some(), meter)).collect::<Result<Vec<_>, _>>()?, by.1)
            }
            Some(Payload::Line(_)) => (vec![area_within(map, id, (near, false), meter)?], by.1),
            _ => (vec![area_within(map, id, (near, false), meter)?], 0.0),
        };
        let swept = self.edges(&followed_by(&areas, step), &by, self.at, meter)?;
        Ok((areas, swept))
    }
}

/// What a fill keeps off of one thing: its areas, and their edges swept.
type Kept = (Vec<MultiPolygon>, Vec<Vec<GridPoint>>);

/// The corners of a symbol's outline turned about its anchor, a little larger all round, and by how much, in quanta: how closely the outline
/// of what is swept by it is followed.
#[derive(Clone, Debug)]
pub(crate) struct Sweep(Vec<GridPoint>, f64);

impl Sweep {
    /// How far it reaches, either way.
    pub(crate) fn far(&self) -> i64 {
        self.0.iter().map(|p| p.x.abs().max(p.y.abs())).max().unwrap_or(0)
    }

    /// This, `by` map units larger all round.
    fn wider(&self, by: f64) -> Sweep {
        let by = (by * QUANTA_PER_MU as f64).ceil().clamp(0.0, 1e15) as i64;
        let out = |p: &GridPoint| [(-by, -by), (by, -by), (by, by), (-by, by)].map(|(x, y)| GridPoint::new(p.x.saturating_add(x), p.y.saturating_add(y)));
        Sweep(hull(self.0.iter().flat_map(out).collect()), self.1)
    }
}

/// The share of a stroke's symbols' lesser reach to which outlines are followed as they are swept by them.
const CLOSELY: f64 = 1.0 / 32.0;

/// How to sweep by symbols of the convex `outline` about their anchors, in quanta, at the scale `scale` and mirrored or not, or turned any
/// way: by a shape of few corners about it, so a mountain beside a slanting river is kept off by its slopes and not by the box around it.
pub(crate) fn sweep_by(outline: &[GridPoint], scale: u32, turned: bool) -> Sweep {
    let k = f64::from(scale) / f64::from(fantasymapcraft_doc::object::SCALE_ONE);
    let mut points: Vec<[f64; 2]> = outline.iter().flat_map(|p| [1.0, -1.0].map(|m| [p.x as f64 * k * m, p.y as f64 * k])).collect();
    if turned {
        let far = points.iter().map(|[x, y]| (x * x + y * y).sqrt()).fold(0.0, f64::max);
        points = vec![[-far, -far], [far, far]];
    }
    let most = |of: &dyn Fn(&[f64; 2]) -> f64| points.iter().map(of).fold(0.0, f64::max);
    let (side, up, down) = (most(&|p| p[0]), most(&|p| -p[1]), most(&|p| p[1]));
    let mut shape = vec![[-side, -up], [side, -up], [side, down], [-side, down]];
    // Its slopes, as steep as its box is high for its width, and half and twice that.
    if side > 0.0 && up + down > 0.0 {
        let tall = (up + down) / 2.0;
        for (a, b) in [(1.0, 1.0), (2.0, 1.0), (1.0, 2.0)].into_iter().flat_map(|(a, b)| [(a, b), (-a, b), (-a, -b), (a, -b)]) {
            let along = |p: &[f64; 2]| a * p[0] / side + b * p[1] / tall;
            // As far as the circle it turns in reaches that way.
            let far = if turned { (a * a + b * b).sqrt() } else { points.iter().map(along).fold(f64::NEG_INFINITY, f64::max) };
            shape = cut(&shape, &|p| along(p) - far);
        }
    }
    let step = (side.min(up.max(down)) * CLOSELY).round().max(2.0);
    let corners = shape.iter().flat_map(|p| [(-step, -step), (step, -step), (step, step), (-step, step)].map(|(x, y)| [x - p[0], y - p[1]]));
    let corners = corners.map(|[x, y]| GridPoint::new(x.round_ties_even() as i64, y.round_ties_even() as i64)).collect();
    // One quantum of it for the rounding.
    Sweep(hull(corners), step - 1.0)
}

/// The convex `shape` where `over` is not above 0, a function linear along each edge.
fn cut(shape: &[[f64; 2]], over: &dyn Fn(&[f64; 2]) -> f64) -> Vec<[f64; 2]> {
    let mut out = Vec::with_capacity(shape.len() + 1);
    for (i, p) in shape.iter().enumerate() {
        let q = shape.get(i + 1).or(shape.first()).unwrap_or(p);
        let (a, b) = (over(p), over(q));
        if a <= 0.0 {
            out.push(*p);
        }
        if (a < 0.0 && b > 0.0) || (a > 0.0 && b < 0.0) {
            let t = a / (a - b);
            out.push([p[0] + (q[0] - p[0]) * t, p[1] + (q[1] - p[1]) * t]);
        }
    }
    out
}

/// The edges of the outlines of `areas` that may matter where `near` says, each swept by `by`.
///
/// They are not united: a stroke asks only whether a place is in one of them, which `scatter` answers from each by itself, and to unite
/// those of a river again for every preview took longer than all else in it.
fn swept_edges(areas: &[MultiPolygon], by: &Sweep, near: &super::local::Beside, meter: &mut dyn Meter) -> Result<Vec<Vec<GridPoint>>, ToolError> {
    meter.charge(vertices(areas))?;
    let lines = followed_by(areas, by.1);
    hulls_of(&lines.iter().map(Vec::as_slice).collect::<Vec<_>>(), &by.0, |r| near.meets(r), meter)
}

/// The outlines of what is kept off near a stroke, and their edges there swept by its symbols.
type Near = (Vec<Vec<GridPoint>>, Vec<Vec<GridPoint>>);

/// What `id`, kept off by a stroke, keeps clear of its symbols' anchors where one may stand. Nothing far away is built, and nothing of what
/// is near but its edges there is swept.
fn close_area(map: &Map, id: ObjectId, rooms: Rooms, close: &Close, meter: &mut dyn Meter) -> Result<Near, ToolError> {
    let Some((areas, by)) = close_shape(map, id, rooms, close, meter)? else { return Ok((Vec::new(), Vec::new())) };
    Ok((inner(&areas, Some(close.near.all)), swept_edges(&areas, &by, &close.near, meter)?))
}

/// The area of `id` near a stroke and how it is swept; nothing for one that comes nowhere near.
fn close_shape(map: &Map, id: ObjectId, rooms: Rooms, close: &Close, meter: &mut dyn Meter) -> Result<Option<(Vec<MultiPolygon>, Sweep)>, ToolError> {
    let by = rooms.sweep(map, id, &close.by);
    let reached = super::local::grown(close.near.all, by.far());
    if super::local::rough_bounds(map, id).is_some_and(|b| !b.intersects(&reached)) {
        return Ok(None);
    }
    let areas = match map.object(id).map(|o| o.payload()) {
        Some(Payload::Line(l)) if is_route(map, id) => {
            let parts = stretches(l, reached);
            meter.charge(l.steps.len())?;
            let band = |part: &fantasymapcraft_doc::Line| crate::line::band_of(map, part, rooms.roads.is_some(), &crate::line::budget());
            parts.iter().map(band).collect::<Result<Vec<_>, _>>().map_err(|e| failed(&e))?
        }
        // Only a stroke reads one ([`GroundPlan::town_walls`]).
        Some(Payload::Wall(w)) => {
            meter.charge(w.body.rings().map(|g| g.points().len()).sum())?;
            vec![w.body.clone()]
        }
        _ => vec![area_within(map, id, (Some(reached), rooms.roads.is_some()), meter)?],
    };
    Ok(Some((areas, by)))
}

/// The stretches of the route `line` whose band may come into `near`, each with two steps more at either end, which is as far as its
/// curve there hangs on: a road across the map is built where a stroke is.
fn stretches(line: &fantasymapcraft_doc::Line, near: GridRect) -> Vec<fantasymapcraft_doc::Line> {
    let fantasymapcraft_doc::LineShape::Route { style, .. } = &line.shape else { return Vec::new() };
    let steps = &line.steps;
    let last = steps.len().saturating_sub(1);
    let by = super::local::band_width(style).saturating_add(fantasymapcraft_derive::build::route_curve_reach(line)).saturating_add(4);
    let near = super::local::grown(near, by);
    let mut runs: Vec<(usize, usize)> = Vec::new();
    for (i, w) in steps.windows(2).enumerate() {
        if !GridRect::bounding(w.iter().copied()).is_some_and(|b| b.intersects(&near)) {
            continue;
        }
        let (from, to) = (i.saturating_sub(2), (i + 3).min(last));
        match runs.last_mut() {
            Some((_, end)) if from <= *end => *end = to,
            _ => runs.push((from, to)),
        }
    }
    // One that ends where it begins is joined there.
    if steps.first() == steps.last() && !runs.is_empty() {
        runs = vec![(0, last)];
    }
    runs.iter().filter_map(|&(from, to)| Some(fantasymapcraft_doc::Line { steps: steps.get(from..=to)?.to_vec(), ..line.clone() })).collect()
}

/// The union of `areas` as it is inside `near`; beyond, it may be anything.
fn seen(map: &Map, areas: &[MultiPolygon], near: GridRect, meter: &mut dyn Meter) -> Result<MultiPolygon, ToolError> {
    meter.charge(vertices(areas))?;
    let loops = inner(areas, Some(near));
    #[cfg(test)]
    UNITED.with(|n| n.set(n.get() + loops.iter().map(Vec::len).sum::<usize>()));
    MultiPolygon::from_loops(&loops, &map.meta().limits, &BooleanBudget::default()).map_err(|e| failed(&e))
}

/// The closed `ring` without the points that make no difference inside `near`: between two others, all beyond the same side of it.
fn as_seen(ring: &[GridPoint], near: GridRect) -> Vec<GridPoint> {
    let beyond = |p: GridPoint| [p.x < near.min().x, p.x > near.max().x, p.y < near.min().y, p.y > near.max().y];
    let all = |a: [bool; 4], b: [bool; 4], c: [bool; 4]| (0..4).any(|i| a[i] && b[i] && c[i]);
    let mut kept: Vec<GridPoint> = Vec::new();
    for &p in ring {
        while let [.., a, b] = kept[..]
            && all(beyond(a), beyond(b), beyond(p))
        {
            kept.pop();
        }
        kept.push(p);
    }
    kept
}

/// What the convex `shape` (as [`hull`] gives it: counter-clockwise, no three corners in line) comes over on its way from `a` to `b`: the
/// hull of it at both, read round once.
fn moved_along(shape: &[GridPoint], a: GridPoint, b: GridPoint) -> Vec<GridPoint> {
    let way = (i128::from(b.x) - i128::from(a.x), i128::from(b.y) - i128::from(a.y));
    let at = |d: GridPoint, to: GridPoint| GridPoint::new(to.x.saturating_add(d.x), to.y.saturating_add(d.y));
    if way == (0, 0) || shape.len() < 3 {
        return hull(shape.iter().flat_map(|&d| [at(d, a), at(d, b)]).collect());
    }
    // Whether the side from each corner to the next looks the way it goes (1), back, or neither, being along it.
    let side = |i: usize| {
        let (p, q) = (shape.get(i % shape.len()).copied().unwrap_or(a), shape.get((i + 1) % shape.len()).copied().unwrap_or(a));
        ((i128::from(q.y) - i128::from(p.y)) * way.0 - (i128::from(q.x) - i128::from(p.x)) * way.1).signum()
    };
    let mut out = Vec::with_capacity(shape.len() + 2);
    for (i, &d) in shape.iter().enumerate() {
        // A side that looks ahead bounds it at `b`, one that looks back at `a`, one along the way reaches from the one to the other.
        match (side(i + shape.len() - 1), side(i)) {
            (1, 1) | (1, 0) | (0, 1) => out.push(at(d, b)),
            (-1, -1) | (-1, 0) | (0, -1) => out.push(at(d, a)),
            (1, _) => out.extend([at(d, b), at(d, a)]),
            _ => out.extend([at(d, a), at(d, b)]),
        }
    }
    out
}

/// How many hulls that follow one another [`swept_water`] unites at a time.
const TOGETHER: usize = 16;

/// What sweeping one edge is charged: its hull's points, and their share of the union.
const SWEPT_UNITS: usize = 16;

/// The convex hull of `points`, counter-clockwise (monotone chain), without repeated or collinear
/// points.
pub(crate) fn hull(mut points: Vec<GridPoint>) -> Vec<GridPoint> {
    points.sort_unstable_by_key(|p| (p.x, p.y));
    points.dedup();
    if points.len() < 3 {
        return points;
    }
    let turn = |o: GridPoint, a: GridPoint, b: GridPoint| {
        (i128::from(a.x) - i128::from(o.x)) * (i128::from(b.y) - i128::from(o.y)) - (i128::from(a.y) - i128::from(o.y)) * (i128::from(b.x) - i128::from(o.x))
    };
    let mut out: Vec<GridPoint> = Vec::with_capacity(2 * points.len());
    for pass in [points.clone(), points.into_iter().rev().collect()] {
        let start = out.len();
        for p in pass {
            while out.len() >= start + 2 && turn(out[out.len() - 2], out[out.len() - 1], p) <= 0 {
                out.pop();
            }
            out.push(p);
        }
        out.pop();
    }
    out
}

/// The most objects whose area one derivation reads (the land and water regions it keeps to and
/// off, and every source's members, once per source that reads them), counted before any is built.
pub const MAX_SOURCE_AREAS: usize = 4096;
/// The most rivers and routes among them, each built by `lines` to read its area.
pub const MAX_SOURCE_LINES: usize = 1024;

/// Refuses, by name, reading the areas of `ids` past [`MAX_SOURCE_AREAS`] or building rivers and
/// routes past [`MAX_SOURCE_LINES`]: charged before any area is built.
fn charge<'a>(map: &Map, ids: impl Iterator<Item = &'a ObjectId>) -> Result<(), ToolError> {
    let (mut areas, mut lines) = (0usize, 0usize);
    for &id in ids {
        areas += 1;
        lines += usize::from(matches!(map.object(id).map(|o| o.payload()), Some(Payload::Line(_))));
    }
    if areas > MAX_SOURCE_AREAS {
        return Err(ToolError::Failed(
            Message::new(
                "This fill would read the areas of {count} objects to keep to and off, more than one derivation reads ({max}): name fewer layers or objects.",
            )
            .with("count", lit(areas.to_string()))
            .with("max", lit(MAX_SOURCE_AREAS.to_string())),
        ));
    }
    if lines > MAX_SOURCE_LINES {
        return Err(ToolError::Failed(
            Message::new(
                "This fill would build {count} rivers and routes to keep to and off, more than one derivation builds ({max}): name fewer layers or lines.",
            )
            .with("count", lit(lines.to_string()))
            .with("max", lit(MAX_SOURCE_LINES.to_string())),
        ));
    }
    Ok(())
}

/// What a fill keeps to and off, by id, before any of it is built ([`plan_ground`]): the land and
/// water regions it keeps to and off, and each source's members by role.
#[derive(Debug, Default)]
pub(crate) struct GroundPlan {
    pub keep_on_land: bool,
    pub land_ids: Vec<ObjectId>,
    pub water_ids: Vec<ObjectId>,
    /// What closes a Battle map's ground, for a fill kept to the open ([`super::open::members`]).
    pub open: Option<Vec<ObjectId>>,
    /// Each source's role, its members, and whether it was named alone.
    pub read: Vec<(SourceRole, Vec<ObjectId>, bool)>,
    pub notices: Vec<Message>,
    /// Where what is kept off can matter ([`near_of`]): a Battle map's walls are read there only. Everywhere when `None`.
    pub near: Option<GridRect>,
    /// How much room the roads and the water it keeps off are left.
    pub rooms: Rooms,
    /// For a stroke, whose symbols are placed once.
    pub close: Option<Close>,
    /// For a fill whose symbols keep off by their outlines.
    pub outlined: Option<Outlined>,
}

/// What the ground of a fill kept on land (`keep_on_land`) with `sources`, on `map`, reads, by id,
/// nothing built ([`GroundPlan::build`] builds it). `own` is the fill itself, never read as a
/// source of its own (a fill that keeps off its own layer), and `home` the core layer a fill not yet made goes into. A source the caller names now (in
/// `given`) that is missing is refused; one stored with the fill that is gone is passed over and
/// said. What it reads is counted first ([`MAX_SOURCE_AREAS`], [`MAX_SOURCE_LINES`]).
pub(crate) fn plan_ground(
    map: &Map,
    keep_on_land: bool,
    sources: &[FillSource],
    own: Option<ObjectId>,
    home: Option<CoreKind>,
    given: &[FillSource],
    meter: &mut dyn Meter,
) -> Result<GroundPlan, ToolError> {
    let mut g = GroundPlan::default();
    let kind = map.kind();
    let home = home_of(map, own, home);
    if keep_on_land && kind == MapKind::Battle {
        g.open = Some(super::open::members(map, meter)?);
    } else if let Some(land) = land_core(kind).filter(|_| keep_on_land) {
        g.keep_on_land = true;
        meter.charge(objects_in(map, Some(land)))?;
        g.land_ids = regions(map, Some(land));
        if g.land_ids.is_empty() {
            g.notices.push(Message::new("This map has no land yet, so symbols kept on land have nowhere to stand."));
        }
        meter.charge(objects_in(map, water_core(kind)))?;
        g.water_ids = regions(map, water_core(kind));
    }
    for source in sources.iter().filter(|s| s.role != SourceRole::Area) {
        let strict = given.contains(source);
        if of_names(map, source.of) {
            g.notices.push(names_do_not_count());
        }
        // What the source holds, and whether it is named alone.
        let mut strewn = false;
        let (members, alone) = match source.of {
            SourceRef::Object(id) if Some(id) == own => {
                return Err(ToolError::Failed(Message::new("A fill cannot keep to or off its own area.")));
            }
            SourceRef::Object(id) if map.object(id).is_none() && !strict => {
                g.notices.push(
                    Message::new("Object {id}, which this fill keeps to or off, no longer exists: it is left out.").with("id", lit(id.raw().to_string())),
                );
                continue;
            }
            SourceRef::Object(id) => (vec![id], true),
            SourceRef::Layer(layer) => match scan_layer(map, layer, meter)? {
                Some(ids) => (ids, false),
                None if strict => {
                    return Err(ToolError::Failed(Message::new("Layer {layer} is not in this map.").with("layer", lit(layer.0.raw().to_string()))));
                }
                None => {
                    g.notices.push(
                        Message::new("Layer {layer}, which this fill keeps to or off, no longer exists: it is left out.")
                            .with("layer", lit(layer.0.raw().to_string())),
                    );
                    continue;
                }
            },
            SourceRef::Core(core) if core.map_kind() != map.kind() => {
                return Err(ToolError::Failed(Message::new("This map has no {core} layer.").with("core", lit(core.id()))));
            }
            SourceRef::Core(core) => {
                meter.charge(objects_in(map, Some(core)))?;
                let ids = in_core(map, core);
                strewn = beside(core, home);
                (ids, false)
            }
        };
        // The fill itself, in a layer it keeps off, is left out: it would keep off itself.
        let members: Vec<ObjectId> = members.into_iter().filter(|&id| Some(id) != own && (alone || counts_in_layer(map, id, source.role, strewn))).collect();
        g.read.push((source.role, members, alone));
    }
    g.count(map)?;
    Ok(g)
}

impl GroundPlan {
    /// This plan, a Battle map's walls read near `near` only.
    pub(crate) fn near(self, near: Option<GridRect>) -> GroundPlan {
        GroundPlan { near, ..self }
    }

    /// This plan, a stroke's, everything read inside `close` only.
    pub(crate) fn close(self, close: Option<Close>) -> GroundPlan {
        GroundPlan { close, ..self }
    }

    /// Refuses, by name, reading more than one derivation reads ([`charge`]).
    fn count(&self, map: &Map) -> Result<(), ToolError> {
        charge(map, self.land_ids.iter().chain(&self.water_ids).chain(self.open.iter().flatten()).chain(self.read.iter().flat_map(|(_, m, _)| m)))
    }

    /// This plan, a stroke's (after [`GroundPlan::close`]), with the masonry of the town walls near it in the layers `sources` keep off, whose
    /// towers and gates are symbols and kept off as such. Of a wall elsewhere the box is asked for and nothing more. A fill reads none: it would
    /// have to follow a wall as its body is worked out anew.
    pub(crate) fn town_walls(mut self, map: &Map, sources: &[FillSource]) -> Result<GroundPlan, ToolError> {
        let Some(reached) = self.close.as_ref().map(Close::reached) else { return Ok(self) };
        let near = |id: &ObjectId| match map.object(*id).map(|o| o.payload()) {
            Some(Payload::Wall(w)) => w.body.bounds().is_some_and(|b| b.intersects(&reached)),
            _ => false,
        };
        for source in sources.iter().filter(|s| s.role == SourceRole::Avoid) {
            let held = match source.of {
                SourceRef::Core(core) => in_core(map, core),
                SourceRef::Layer(layer) => in_layer(map, layer).unwrap_or_default(),
                SourceRef::Object(_) => continue,
            };
            let walls: Vec<_> = held.into_iter().filter(near).collect();
            if !walls.is_empty() {
                self.read.push((SourceRole::Avoid, walls, false));
            }
        }
        self.count(map)?;
        Ok(self)
    }

    /// This plan, a fill's whose symbols keep off by their outlines where that is given.
    pub(crate) fn outlined(self, outlined: Option<Outlined>) -> GroundPlan {
        GroundPlan { outlined, ..self }
    }

    /// This plan, leaving roads and water the room `rooms`.
    pub(crate) fn rooms(self, rooms: Rooms) -> GroundPlan {
        GroundPlan { rooms, ..self }
    }

    /// The area symbols stay on, built whole: the land's union cut to each bound source in turn;
    /// `None` when the fill keeps to neither.
    pub(crate) fn land(&self, map: &Map, meter: &mut dyn Meter) -> Result<Option<MultiPolygon>, ToolError> {
        let limits = map.meta().limits;
        let mut land = None;
        let union = |areas: &[MultiPolygon], meter: &mut dyn Meter| match &self.close {
            Some(close) => seen(map, areas, close.reached(), meter),
            None => {
                meter.charge(vertices(areas))?;
                union(map, areas)
            }
        };
        if self.keep_on_land {
            let areas = self.land_ids.iter().map(|&id| metered_area(map, id, meter)).collect::<Result<Vec<_>, _>>()?;
            land = Some(union(&areas, meter)?);
        }
        for (role, members, _) in &self.read {
            if *role != SourceRole::Bound {
                continue;
            }
            let areas = members.iter().map(|&id| metered_area(map, id, meter)).collect::<Result<Vec<_>, _>>()?;
            let region = union(&areas, meter)?;
            land = Some(match land.take() {
                None => region,
                Some(l) => {
                    meter.charge(vertices(std::slice::from_ref(&l)).saturating_add(vertices(std::slice::from_ref(&region))))?;
                    boolean(&l, &region, BoolOp::Intersection, &limits, &BooleanBudget::default()).map_err(|e| failed(&e))?
                }
            });
        }
        Ok(land)
    }

    /// Whether a road, or water, is among what it keeps off, swept by how far its symbols are drawn.
    pub(crate) fn sweeps(&self, map: &Map) -> bool {
        let off = self.read.iter().filter(|(role, ..)| *role == SourceRole::Avoid).flat_map(|(_, members, _)| members);
        off.chain(&self.water_ids).any(|&id| self.rooms.sweeps(map, id))
    }

    /// Every shape built whole, as a fill derived whole reads it, roads swept by `clear`, and the symbols kept off,
    /// `stands`, as they are given; `cancel` is checked before each source is built.
    pub(crate) fn build(self, map: &Map, clear: Clearance, stands: Vec<Stand>, cancel: &CancelToken, meter: &mut dyn Meter) -> Result<Ground, ToolError> {
        let mut g = Ground { notices: self.notices.clone(), land: self.land(map, meter)?, ..Ground::default() };
        g.stood = (!stands.is_empty()).then(|| super::stands::digest(&stands));
        for s in stands {
            g.many.push(s.id);
            g.stand_stops.push(Stop::of_stand(map, s.id));
            g.stands.push(s.takes);
        }
        let (mut outlines, mut hulls) = (Vec::new(), Vec::new());
        if let (Some(close), Some(land)) = (&self.close, &g.land) {
            // Its symbols stand on the land as they are kept off water: whole, or by their feet.
            let by = &close.by[usize::from(self.rooms.water != Some(RoadRoom::Whole))];
            hulls = swept_edges(std::slice::from_ref(land), by, &close.near, meter)?;
        }
        let (mut edges, mut edge_causes) = (Vec::new(), Vec::new());
        let mut sweep = |swept: Vec<Vec<GridPoint>>, cause: Cause| {
            edge_causes.resize(edge_causes.len() + swept.len(), cause);
            edges.extend(swept);
        };
        if let (Some(way), Some(land)) = (&self.outlined, &g.land) {
            let lines: Vec<_> = land.rings().map(|r| r.points().to_vec()).collect();
            sweep(way.edges(&lines, way.feet(), way.at, meter)?, Cause::Shore);
        }
        let mut avoided = |id: ObjectId, near: Option<GridRect>, meter: &mut dyn Meter| match (&self.close, &self.outlined) {
            (Some(close), _) => {
                let (own, swept) = close_area(map, id, self.rooms, close, meter)?;
                outlines.extend(own);
                hulls.extend(swept);
                Ok(Vec::new())
            }
            (None, Some(way)) => {
                let (own, swept) = way.area(map, id, (near, self.rooms), meter)?;
                sweep(swept, cause_of(map, id));
                Ok(own)
            }
            (None, None) => avoided_area(map, id, (clear, self.rooms), near, meter).map(|area| vec![area]),
        };
        if self.keep_on_land {
            g.many.extend(&self.land_ids);
            for &id in &self.water_ids {
                for area in avoided(id, None, meter)? {
                    g.avoid.push(area);
                    g.causes.push(Cause::Water);
                }
            }
            g.many.extend(&self.water_ids);
        }
        for (role, members, alone) in &self.read {
            if cancel.is_cancelled() {
                return Err(ToolError::Cancelled);
            }
            if *alone {
                g.objects.extend(members)
            } else {
                g.many.extend(members)
            }
            if *role == SourceRole::Avoid {
                for &id in members {
                    for area in avoided(id, self.near, meter)? {
                        g.avoid.push(area);
                        g.causes.push(cause_of(map, id));
                    }
                }
            }
        }
        if let Some(ids) = &self.open {
            let closed = super::open::closed(map, ids, self.near, meter)?;
            g.many.extend(ids);
            match &self.close {
                Some(close) => {
                    let areas: Vec<_> = closed.into_iter().map(|(_, area)| area).collect();
                    outlines.extend(inner(&areas, Some(close.near.all)));
                    hulls.extend(swept_edges(&areas, &close.by[1], &close.near, meter)?);
                }
                None => {
                    for (cause, area) in closed {
                        if let Some(way) = &self.outlined {
                            sweep(way.edges(&followed_by(std::slice::from_ref(&area), 0.0), way.feet(), way.at, meter)?, cause);
                        }
                        g.causes.push(cause);
                        g.avoid.push(area);
                    }
                }
            }
        }
        (g.outlines, g.hulls) = (outlines, hulls);
        (g.swept, g.swept_causes) = (edges, edge_causes);
        Ok(g)
    }
}

/// What a fill reads by reference, by role, without building any of it: its area object, the
/// members of each `bound` and `avoid` source (objects with an area; itself left out), and, kept
/// on land, the land and water regions, or what closes a Battle map's ground in the order it is drawn in. What is gone is left out. Adapting (R5 AD1a) compares it
/// between the map before an edit and after, and stamps bind it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Members {
    pub area: Option<ObjectId>,
    pub sources: Vec<(FillSource, Vec<ObjectId>)>,
    pub land: Vec<ObjectId>,
    pub water: Vec<ObjectId>,
    pub open: Vec<ObjectId>,
}

impl Members {
    /// Every object read, sorted, once.
    pub(crate) fn all(&self) -> std::collections::BTreeSet<ObjectId> {
        self.area.iter().chain(self.sources.iter().flat_map(|(_, m)| m)).chain(&self.land).chain(&self.water).chain(&self.open).copied().collect()
    }
}

/// What each layer of one map holds that has an area, looked at once however many fills read it: a town's Buildings are
/// thousands of houses, none with an area, and every fill names them.
#[derive(Debug, Default)]
pub(crate) struct Seen(std::collections::BTreeMap<SourceRef, Vec<ObjectId>>);

impl Seen {
    /// The objects with an area in the layer or core layer `of` of `map`, in layer order, its walk charged the first time and
    /// what it found each time.
    fn areas(&mut self, map: &Map, of: SourceRef, meter: &mut dyn Meter) -> Result<&[ObjectId], ToolError> {
        let found = match self.0.entry(of) {
            std::collections::btree_map::Entry::Occupied(e) => e.into_mut(),
            std::collections::btree_map::Entry::Vacant(e) => {
                let ids = match of {
                    SourceRef::Object(id) => vec![id],
                    SourceRef::Layer(layer) => scan_layer(map, layer, meter)?.unwrap_or_default(),
                    SourceRef::Core(core) => {
                        meter.charge(objects_in(map, Some(core)))?;
                        in_core(map, core)
                    }
                };
                // To keep off is the wider role ([`has_area`]).
                e.insert(ids.into_iter().filter(|&id| has_area(map, id, SourceRole::Avoid)).collect())
            }
        };
        meter.charge(found.len())?;
        Ok(found)
    }

    /// The painted regions of core layer `core`, sorted.
    fn regions(&mut self, map: &Map, core: Option<CoreKind>, meter: &mut dyn Meter) -> Result<Vec<ObjectId>, ToolError> {
        let Some(core) = core else { return Ok(Vec::new()) };
        let region = |id: &ObjectId| matches!(map.object(*id).map(|o| o.payload()), Some(Payload::Painted { kind: PaintedKind::Region, .. }));
        let mut out: Vec<ObjectId> = self.areas(map, SourceRef::Core(core), meter)?.iter().copied().filter(region).collect();
        out.sort_unstable();
        Ok(out)
    }
}

/// The [`Members`] of a fill kept on land (`keep_on_land`) with `sources`, on `map`; `own` is the
/// fill, `seen` what was looked at of that map.
pub(crate) fn members(
    map: &Map,
    keep_on_land: bool,
    sources: &[FillSource],
    own: Option<ObjectId>,
    seen: &mut Seen,
    meter: &mut dyn Meter,
) -> Result<Members, ToolError> {
    let kind = map.kind();
    let mut out = Members::default();
    if keep_on_land {
        out.land = seen.regions(map, land_core(kind), meter)?;
        out.water = seen.regions(map, water_core(kind), meter)?;
        if kind == MapKind::Battle {
            out.open = super::open::members(map, meter)?;
        }
    }
    let home = home_of(map, own, None);
    for &source in sources {
        if source.role == SourceRole::Area {
            if let SourceRef::Object(id) = source.of {
                out.area = map.object(id).is_some().then_some(id);
            }
            continue;
        }
        let alone = matches!(source.of, SourceRef::Object(_));
        let ids = seen.areas(map, source.of, meter)?;
        let strewn = matches!(source.of, SourceRef::Core(core) if beside(core, home));
        // Canonical: sorted, once. What a source holds is read as a set (its areas are united, or
        // each kept off), so its order in the layers is no cause (a layer reordered moves nothing).
        let counts = |id| if alone { has_area(map, id, source.role) } else { counts_in_layer(map, id, source.role, strewn) };
        let mut ids: Vec<ObjectId> = ids.iter().copied().filter(|&id| Some(id) != own && counts(id)).collect();
        ids.sort_unstable();
        ids.dedup();
        out.sources.push((source, ids));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use fantasymapcraft_doc::{Bookkeeping, ObjectContent, WallPlan};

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
            self.0 = 0;
            ToolError::Failed(Message::new("spent"))
        }
    }

    /// Review of #904: walls close together, whose thicknesses overlap all along, are united only within what is
    /// left: the allowance that pays for their number, not for their crossings, is spent and builds nothing.
    #[test]
    fn a_crowded_wall_plan_is_united_within_the_allowance_left() {
        use fantasymapcraft_battle::{Plan, ops, stored};
        let wall = |plan: Plan, x: i64| {
            let line = [GridPoint::new(x, 0), GridPoint::new(x, 2048)];
            ops::draw_wall(&plan, &line, stored::style_of(fantasymapcraft_doc::WallMaterial::Stone)).unwrap().0
        };
        let plan: WallPlan = stored::write(&(0..200).fold(Plan::new(), wall), 16).unwrap();
        let (walls, mut bk) = (plan.walls.len(), Bookkeeping::default());
        let map = battle_map();
        let id = map.objects().iter().find(|o| matches!(o.payload(), Payload::WallPlan(_))).unwrap().id();
        let map = map.with_object(id, ObjectContent::new("Walls", Payload::WallPlan(plan)), &mut bk).unwrap();
        let built = metered_area(&map, id, &mut Free).unwrap();
        assert!(!built.is_empty());
        BUILT.with(|b| b.set(0));
        let mut left = Left(walls * SWEPT_UNITS + 4 * walls + 1000);
        assert!(metered_area(&map, id, &mut left).is_err());
        assert_eq!((left.0, BUILT.with(std::cell::Cell::get)), (0, 0));
    }

    fn battle_map() -> Map {
        use fantasymapcraft_derive::{CancelToken, NoProgress};
        use fantasymapcraft_engine::{Authority, Caller, Session};
        let (mut s, r) = (Session::new(), crate::registry().unwrap());
        for (name, p) in [("map.new", serde_json::json!({"kind":"battle"})), ("battle.wall", serde_json::json!({"steps":[[0, 0], [64, 0]]}))] {
            r.invoke(&mut s, name, p, &Authority::without_files(Caller::Mcp), &CancelToken::new(), &NoProgress).unwrap();
        }
        s.map().unwrap().clone()
    }

    /// Runs the commands `edits` on a new world map with land all over it.
    fn world(edits: &[(&str, serde_json::Value)]) -> Map {
        use fantasymapcraft_derive::{CancelToken, NoProgress};
        use fantasymapcraft_engine::{Authority, Caller, Session};
        let look = fantasymapcraft_engine::looks::development(MapKind::World).unwrap();
        let packs = [fantasymapcraft_engine::looks::development_pack().unwrap(), crate::packs::dev_world_pack().unwrap()];
        let (mut s, r) = (Session::new().with_look(look).with_packs(packs), crate::registry().unwrap());
        let land = serde_json::json!({"rings": [[[-900, -500], [900, -500], [900, 500], [-900, 500]]]});
        let first = [("map.new", serde_json::json!({"kind": "world"})), ("land.fill_polygon", land)];
        for (name, p) in first.iter().chain(edits) {
            r.invoke(&mut s, name, p.clone(), &Authority::without_files(Caller::Mcp), &CancelToken::new(), &NoProgress).unwrap();
        }
        s.map().unwrap().clone()
    }

    /// The ground of a stroke about `at`, of symbols like mountains: twice as wide as high, standing on their base.
    fn ground_at(map: &Map, at: [i64; 2]) -> Ground {
        let q = QUANTA_PER_MU;
        let mountain = [GridPoint::new(-20 * q, 0), GridPoint::new(20 * q, 0), GridPoint::new(0, -20 * q)];
        let sweep = || sweep_by(&mountain, fantasymapcraft_doc::object::SCALE_ONE, false);
        let near = super::super::local::Beside::new(&[GridPoint::new(at[0] * q, at[1] * q)], 60 * q).unwrap();
        let avoid = [CoreKind::WorldPlaces, CoreKind::WorldWater].map(|c| FillSource { role: SourceRole::Avoid, of: SourceRef::Core(c) });
        let rooms = Rooms { roads: Some(RoadRoom::Whole), water: Some(RoadRoom::Whole), bank: None };
        let plan = plan_ground(map, true, &avoid, None, None, &avoid, &mut Free).unwrap();
        let plan = plan.close(Some(Close { near, by: [sweep(), sweep()] })).rooms(rooms);
        plan.build(map, Clearance::default(), Vec::new(), &CancelToken::new(), &mut Free).unwrap()
    }

    /// What a stroke reads of the ground it keeps off is what is near it, however much coast, water and road the map has elsewhere.
    #[test]
    fn a_strokes_ground_costs_what_is_near_it_and_not_the_map() {
        use serde_json::json;
        let near = vec![
            ("river.draw", json!({"steps": [[-60, -10], [0, 0], [60, 10]], "seed": 1, "preset": {"width": 6}})),
            ("route.draw", json!({"class": "road", "steps": [[-50, 50], [0, 40], [50, 50]]})),
        ];
        let mut much = near.clone();
        // The road again, on to the far side of the map and back many times.
        let far = (0..40).map(|i| json!([if i % 2 == 0 { 300 } else { 800 }, -400 + 20 * i]));
        let steps: Vec<_> = [json!([-50, 50]), json!([0, 40]), json!([50, 50]), json!([150, 50]), json!([250, 50])].into_iter().chain(far).collect();
        much[1] = ("route.draw", json!({ "class": "road", "steps": steps }));
        for i in 0..12 {
            let x = -800 + 40 * i;
            much.push(("river.draw", json!({"steps": [[x, -400], [x + 10, 0], [x, 400]], "seed": i, "preset": {"width": 6}})));
        }
        let points = |map: &Map| {
            UNITED.with(|n| n.set(0));
            let ground = ground_at(map, [0, 0]);
            assert!(!ground.outlines.is_empty() && !ground.hulls.is_empty());
            let kept = ground.outlines.iter().chain(&ground.hulls).map(Vec::len).sum::<usize>();
            kept + UNITED.with(std::cell::Cell::get)
        };
        let (few, many) = (points(&world(&near)), points(&world(&much)));
        // The same road and river there; the road's end cap is all that differs.
        assert!(many <= few + few / 4, "{many} points read beside {few}");
    }

    /// A stroke reads the town walls near it alone, those count among what one derivation reads, and it keeps off their masonry.
    #[test]
    fn a_stroke_reads_and_counts_the_town_walls_near_it_alone() {
        use fantasymapcraft_derive::{CancelToken, NoProgress};
        use fantasymapcraft_engine::{Authority, Caller, Session};
        use serde_json::json;
        let look = crate::packs::host_look(MapKind::City).unwrap();
        let (mut s, r) = (Session::new().with_look(look).with_packs(crate::packs::host_packs().unwrap()), crate::registry().unwrap());
        for (name, p) in [
            ("map.new", json!({"kind": "city"})),
            ("walls.draw", json!({"steps": [[-200, 0], [200, 0]], "width": 8})),
            ("walls.draw", json!({"steps": [[-200, 600], [200, 600]], "width": 8})),
        ] {
            r.invoke(&mut s, name, p, &Authority::without_files(Caller::Mcp), &CancelToken::new(), &NoProgress).unwrap();
        }
        let map = s.map().unwrap();
        let walls = [FillSource { role: SourceRole::Avoid, of: SourceRef::Core(CoreKind::CityWalls) }];
        // Of a stroke at `y`, that reads `others` things besides.
        let plan = |y: i64, others: usize| {
            let small = [GridPoint::new(-1024, 0), GridPoint::new(1024, 0), GridPoint::new(0, -1024)];
            let sweep = || sweep_by(&small, fantasymapcraft_doc::object::SCALE_ONE, false);
            let near = super::super::local::Beside::new(&[GridPoint::new(50 * QUANTA_PER_MU, y * QUANTA_PER_MU)], 30 * QUANTA_PER_MU);
            let read = vec![(SourceRole::Avoid, vec![map.max_id().unwrap(); others], false)];
            let plan = GroundPlan { read, ..GroundPlan::default() };
            plan.close(near.map(|near| Close { near, by: [sweep(), sweep()] })).town_walls(map, &walls)
        };
        let read = |y: i64| plan(y, 0).unwrap().read.iter().map(|(_, ids, _)| ids.len()).sum::<usize>();
        assert_eq!([0, 300, 600].map(read), [1, 0, 1]);
        assert!(plan(0, MAX_SOURCE_AREAS).is_err() && plan(300, MAX_SOURCE_AREAS).is_ok());
        let ground = plan(0, 0).unwrap().build(map, Clearance::default(), Vec::new(), &CancelToken::new(), &mut Free).unwrap();
        assert!(!ground.outlines.is_empty() && !ground.hulls.is_empty());
    }

    /// A symbol that is turned any way keeps off by the circle it turns in: by all of it, and little more.
    #[test]
    fn a_turned_symbol_keeps_off_by_the_circle_it_turns_in() {
        let far = 10_000i64;
        let Sweep(shape, _) =
            sweep_by(&[GridPoint::new(-far, 0), GridPoint::new(far, 0), GridPoint::new(0, -2_000)], fantasymapcraft_doc::object::SCALE_ONE, true);
        for (a, b) in [(1.0f64, 0.0f64), (0.0, 1.0), (1.0, 1.0), (1.0, -1.0), (2.0, 1.0), (-1.0, 3.0), (5.0, -2.0)] {
            let long = (a * a + b * b).sqrt();
            let reach = |sign: f64| shape.iter().map(|p| sign * (a * p.x as f64 + b * p.y as f64) / long).fold(0.0, f64::max);
            for way in [reach(1.0), reach(-1.0)] {
                assert!(way >= far as f64 && way < 1.2 * far as f64, "({a}, {b}): {way}");
            }
        }
    }

    /// Along a slanting river a mountain may stand where its own slopes are clear of the water, though the box around it is not, and nowhere
    /// they are not.
    #[test]
    fn a_mountain_is_kept_off_water_by_its_slopes_and_not_its_box() {
        let river = (
            "river.draw",
            serde_json::json!({"steps": [[-200, -100], [200, 100]], "seed": 1,
            "preset": {"width": 6, "amplitude": 0, "jaggedness": 0, "irregularity": 0, "taper": -1}}),
        );
        let map = world(&[river]);
        let ground = ground_at(&map, [0, 0]);
        let water = area_of(&map, ground.many.iter().copied().find(|&id| cause_of(&map, id) == Cause::Water).unwrap()).unwrap();
        let inside = |areas: &[MultiPolygon], x: f64, y: f64| {
            let p = GridPoint::new((x * QUANTA_PER_MU as f64) as i64, (y * QUANTA_PER_MU as f64) as i64);
            areas.iter().any(|a| crate::object::region_contains(a, p))
        };
        let touches = |x: f64, y: f64, slopes: bool| {
            (0..=20).any(|i| {
                let across = f64::from(i) * 2.0 - 20.0;
                let top = if slopes { 20.0 - across.abs() } else { 20.0 };
                (0..=20).any(|k| inside(std::slice::from_ref(&water), x + across, y - top * f64::from(k) / 20.0))
            })
        };
        let loops_hold = |g: &Ground, x: f64, y: f64| {
            let p = GridPoint::new((x * QUANTA_PER_MU as f64) as i64, (y * QUANTA_PER_MU as f64) as i64);
            super::super::local::inside(&g.outlines, p) || g.hulls.iter().any(|h| super::super::local::inside(std::slice::from_ref(h), p))
        };
        let mut gained = 0;
        for (x, y) in (-5..=5).flat_map(|x| (-25..=25).map(move |y| (f64::from(x) * 10.0, f64::from(y) * 2.0))) {
            let kept_off = loops_hold(&ground, x, y);
            assert!(kept_off || !touches(x, y, true), "over the water at {x}, {y}");
            gained += usize::from(!kept_off && touches(x, y, false));
        }
        assert!(gained > 0, "only its box is clear");
    }

    /// Many strokes at random over rivers, a lake, roads and a coast place what they did when all their ground was united into one region a
    /// thing before it was asked, to the symbol.
    #[test]
    fn a_strokes_ground_asked_in_parts_is_what_it_was_united() {
        use fantasymapcraft_base::{Limits, Mu, Seed};
        use fantasymapcraft_scatter::{Aside, Mask, ScatterBudget, Spray, spray_aside};
        use serde_json::json;
        let mut word = 0x9e37_79b9_7f4a_7c15u64;
        let mut next = |below: i64| {
            word ^= word << 13;
            word ^= word >> 7;
            word ^= word << 17;
            (word % below.unsigned_abs()) as i64
        };
        let lake = json!([[200, 150], [330, 170], [300, 300], [180, 260]]);
        let map = world(&[
            ("river.draw", json!({"steps": [[-880, -200], [-300, 40], [100, -60], [600, 80], [880, 0]], "seed": 1, "preset": {"width": 14}})),
            ("river.draw", json!({"steps": [[-100, -450], [-60, -200], [20, -45]], "seed": 2, "preset": {"width": 7}, "ends": {"last": {"snap": {}}}})),
            ("route.draw", json!({"class": "road", "steps": [[-850, 300], [-200, 120], [0, 200], [150, 40], [800, 300]]})),
            ("route.draw", json!({"class": "trail", "steps": [[-500, -400], [-100, 0], [300, 420]]})),
            ("land.outline", json!({"lake": true, "sketch": lake, "rockiness": 0.4, "detail": 2, "seed": 1})),
        ]);
        let q = QUANTA_PER_MU;
        let avoid = [CoreKind::WorldPlaces, CoreKind::WorldWater].map(|c| FillSource { role: SourceRole::Avoid, of: SourceRef::Core(c) });
        let rooms = Rooms { roads: Some(RoadRoom::Whole), water: Some(RoadRoom::Whole), bank: Some(0.8) };
        let (mut stood, mut moved) = (0, 0);
        for round in 0..400u64 {
            // Something between a small tree and a mountain, along a wandering line or on one point.
            let (w, h) = (1 + next(30), 2 + next(25));
            let outline = [GridPoint::new(-w * q, 0), GridPoint::new(w * q, w * q / 8), GridPoint::new(next(w) * q, -h * q)];
            let mut at = [next(1900) - 950, next(1100) - 550];
            let mut spine = Vec::new();
            for _ in 0..1 + next(12) {
                spine.push(GridPoint::new(at[0] * q, at[1] * q));
                at = [(at[0] + next(120) - 50).clamp(-990, 990), (at[1] + next(120) - 60).clamp(-590, 590)];
            }
            let (half, by) = (next(40) as f64, (2 * w).max(h) as f64);
            let near = || super::super::local::Beside::new(&spine, ((half + by) as i64 + 2) * q).unwrap();
            let sweep = || sweep_by(&hull(outline.to_vec()), fantasymapcraft_doc::object::SCALE_ONE, false);
            let plan = || plan_ground(&map, true, &avoid, None, None, &avoid, &mut Free).unwrap().close(Some(Close { near: near(), by: [sweep(), sweep()] }));
            let g = plan().rooms(rooms).build(&map, Clearance::default(), Vec::new(), &CancelToken::new(), &mut Free).unwrap();

            let close = Close { near: near(), by: [sweep(), sweep()] };
            let ids = plan();
            let ids = ids.water_ids.iter().chain(ids.read.iter().flat_map(|(_, m, _)| m)).copied();
            let united = |(areas, by): (Vec<MultiPolygon>, Sweep), inside: bool| {
                let own = if inside { inner(&areas, Some(close.near.all)) } else { Vec::new() };
                swept_along(&map, &areas, (&by.0, by.1), Some(close.near.all), own, &mut Free).unwrap()
            };
            let mut one: Vec<MultiPolygon> = ids.filter_map(|id| Some(united(close_shape(&map, id, rooms, &close, &mut Free).unwrap()?, true))).collect();
            one.push(united((g.land.iter().cloned().collect(), sweep()), false));

            let spray = Spray {
                mix: vec![fantasymapcraft_doc::MixItem {
                    symbol: fantasymapcraft_doc::SymbolChoice::Slot { slot: fantasymapcraft_doc::RefId::new("tree.conifer").unwrap(), variant_seed: Seed(1) },
                    weight: 1,
                    style: Default::default(),
                }],
                spacing: Mu((w.max(3)) as f64),
                half_width: Mu(half),
                density: 1.0,
                size: [fantasymapcraft_doc::object::SCALE_ONE; 2],
                rotation: [0, 0],
                flip: false,
                edge_falloff: 0.0,
                keep_on_land: true,
                seed: Seed(round),
            };
            let place = |mask: &[MultiPolygon], hulls: &[Vec<GridPoint>]| {
                let mask = Mask { land: g.land.as_ref(), avoid: mask, stands: &[], hulls: &[] };
                let aside = Aside { by: Mu(by), outlines: &g.outlines, hulls };
                spray_aside(&spine, &spray, &[Mu(0.0)], &mask, Some(aside), &Limits::default(), &ScatterBudget::default()).unwrap()
            };
            let (now, was) = (place(&[], &g.hulls), place(&one, &[]));
            assert_eq!(now, was, "stroke {round}");
            stood += now.placed.len();
            moved += usize::from(now.report.masked > 0);
        }
        assert!(stood > 1000 && moved > 20, "{stood} placed, {moved} strokes left some out");
    }

    /// A shape on its way is the hull of it at both ends, whatever the shape and the way, one along its sides too.
    #[test]
    fn what_a_shape_comes_over_is_the_hull_of_it_at_both_ends() {
        let mut word = 0x2545_f491_4f6c_dd1du64;
        let mut next = |most: i64| {
            word ^= word << 13;
            word ^= word >> 7;
            word ^= word << 17;
            (word % (2 * most + 1).unsigned_abs()) as i64 - most
        };
        for round in 0..20_000 {
            let most = [3, 50, 40_000][round % 3];
            let shape = hull((0..3 + round % 12).map(|_| GridPoint::new(next(most), next(most))).collect());
            let a = GridPoint::new(next(1 << 20), next(1 << 20));
            let along = shape.first().zip(shape.get(1)).map_or([0, 0], |(p, q)| [q.x - p.x, q.y - p.y]);
            let way = if round % 5 == 0 { along } else { [next(most), next(most)] };
            let b = GridPoint::new(a.x + way[0], a.y + way[1]);
            let mut got = moved_along(&shape, a, b);
            let want = hull(shape.iter().flat_map(|d| [a, b].map(|p| GridPoint::new(p.x + d.x, p.y + d.y))).collect());
            // The same loop, wherever it begins.
            if let Some(at) = got.iter().position(|p| Some(p) == want.first()) {
                got.rotate_left(at);
            }
            assert_eq!(got, want, "{shape:?} from {a:?} to {b:?}");
        }
    }
}
