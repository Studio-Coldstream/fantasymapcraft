//! What rivers and routes share (HP-06; D56): steps in map units and the edits that change them,
//! what each end meets, the layer a line goes into, and the check that `lines` builds what is
//! stored.
//!
//! **One conversion.** `doc` keeps a line as `lines` takes it but cannot depend on `lines` (it is
//! below it); `derive`, which draws lines (LI3), is the one place a stored [`Line`] becomes
//! `lines`' inputs (`derive::build::{river_preset, route_style, river_mouth, lines_budget}`). This
//! module builds every line a command stores through it with [`budget`], so every stored line is
//! one `lines` builds within the budget it is drawn with, and a preset, style or seed `lines`
//! refuses is refused before anything is staged.
//!
//! **Ends.** An end is at water when its step lies inside a water region of the map (a lake: the
//! end joins that object) or, on a map that has land, outside every land region (the sea: the end
//! is at the coast). Every region counts, hidden or not, by its stored outline: hiding a layer does
//! not move the coast. A step on a region's boundary is inside it.
//!
//! **Layers.** A river goes to the mode's water layer, a route to `world.places` or `city.streets`;
//! battle maps take neither.
//!
//! **Steps.** Two steps in a row on one grid point, or a step turning straight back along the one
//! before, are refused by name: `lines` would build them, but they draw nothing a hand meant.

use fantasymapcraft_base::{Arg, Message, ObjectId, units::Mu};
pub(crate) use fantasymapcraft_derive::build::{river_preset, route_style};
use fantasymapcraft_doc::line::MAX_LINE_STEPS;
use fantasymapcraft_doc::{CoreKind, LayerId, Line, LineEnd, LineShape, LineSide, Map, MapKind, NodeKind, ObjectContent, PaintedKind, Payload, PayloadKind};
use fantasymapcraft_engine::{Key, Keys, ToolError};
use fantasymapcraft_geom::{GridPoint, MultiPolygon};
use fantasymapcraft_lines::LinesBudget;
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::object::{contains, id, locate, region_contains};
use crate::symbol::check_unlocked;
use crate::transform::within;

/// The most step edits one call makes.
pub const MAX_STEP_EDITS: usize = 1024;

/// The budget every line command builds its line with, the one it is drawn with: `lines`'
/// defaults, with as many steps as a stored line may have.
pub fn budget() -> LinesBudget {
    fantasymapcraft_derive::build::lines_budget()
}

/// A point in map units, `[x, y]` with `y` down.
pub type Point = [f64; 2];

/// One change to a line's steps. Indexes count the steps as the edits before it left them.
#[derive(Clone, Copy, Debug, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
#[schemars(transform = crate::describe_variant_fields)]
pub enum StepEdit {
    /// A new step before step `at` (`at` equal to the count adds one at the end).
    Insert {
        /// Insert before this index; the step count appends.
        at: u32,
        /// Horizontal coordinate in map units, positive right.
        x: f64,
        /// Vertical coordinate in map units, positive down.
        y: f64,
    },
    /// Step `index` to a new place.
    Move {
        /// Step index, counted from 0 after earlier edits.
        index: u32,
        /// Horizontal coordinate in map units, positive right.
        x: f64,
        /// Vertical coordinate in map units, positive down.
        y: f64,
    },
    /// Step `index` taken out.
    Delete {
        /// Step index, counted from 0 after earlier edits.
        index: u32,
    },
}

pub(crate) use fantasymapcraft_derive::build::line_scale;

/// What one end of a line meets, as a caller names it. The last three join a road network (R5
/// LI5a; roads only, but for a river's `snap`): the end step moves onto what it joins, within reach (`crate::junction`).
#[derive(Clone, Copy, Debug, PartialEq, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
#[schemars(transform = crate::describe_variant_fields)]
pub enum End {
    /// Nothing.
    Free,
    /// The sea, at the coast.
    Coast,
    /// Another object: a lake, the river it flows into, the road it branches from. A river's
    /// end is let into the river or lake it joins and follows it; a road's is a reference only: nothing moves with it.
    Joins(u64),
    /// This road junction.
    Junction(Target),
    /// This road: at its junction, step or segment nearest the end.
    Route(Target),
    /// The road or junction nearest the end, if any is within reach; else the end stays free. For a river's end, the river or lake
    /// nearest it.
    Snap(Snap),
}

impl End {
    /// Whether the end joins a road network (a junction, a road or a snap).
    pub fn joins_network(&self) -> bool {
        matches!(self, End::Junction(_) | End::Route(_) | End::Snap(_))
    }
}

/// A junction or road an end joins, and how far from it the end may be.
#[derive(Clone, Copy, Debug, PartialEq, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Target {
    /// Junction or route object ID.
    pub id: u64,
    /// In map units, 0 to 1000; the target's widest casing's half-width when left out or less.
    #[serde(default)]
    pub reach: Option<f64>,
}

/// How far from the end a snap looks.
#[derive(Clone, Copy, Debug, Default, PartialEq, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Snap {
    /// In map units, 0 to 1000 (a UI sends about 10 screen pixels at its zoom); each target's
    /// widest casing's half-width when left out or less; for a river's end, half the river's width at its mouth.
    #[serde(default)]
    pub reach: Option<f64>,
}

/// New targets for a line's ends; an end left out keeps its own.
#[derive(Clone, Copy, Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Ends {
    /// First endpoint contact; omitted, use the tool's automatic or existing contact.
    #[serde(default)]
    pub first: Option<End>,
    /// Last endpoint contact; omitted, use the tool's automatic or existing contact.
    #[serde(default)]
    pub last: Option<End>,
}

/// Which end of the steps is the river's mouth.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Side {
    First,
    Last,
}

impl Side {
    pub fn stored(self) -> LineSide {
        match self {
            Side::First => LineSide::First,
            Side::Last => LineSide::Last,
        }
    }
}

// ---- parameter checks, before any work --------------------------------------------------------

/// Refuses a point that is not finite or is past the widest map.
pub(crate) fn check_point(field: &'static str, p: Point) -> Result<(), ToolError> {
    if within(p[0]) && within(p[1]) { Ok(()) } else { Err(fantasymapcraft_engine::invalid!(field, "must be finite and within the widest map")) }
}

/// Refuses fewer than two or more than [`MAX_LINE_STEPS`] steps, or one out of range.
pub(crate) fn check_steps(steps: &[Point]) -> Result<(), ToolError> {
    if !(2..=MAX_LINE_STEPS as usize).contains(&steps.len()) {
        return Err(fantasymapcraft_engine::invalid!("steps", "must hold 2 to 4096 points"));
    }
    steps.iter().try_for_each(|&p| check_point("steps", p))
}

/// Refuses more than [`MAX_STEP_EDITS`] edits or a point out of range.
pub(crate) fn check_edits(edits: &[StepEdit]) -> Result<(), ToolError> {
    if edits.len() > MAX_STEP_EDITS {
        return Err(fantasymapcraft_engine::invalid!("steps", "must hold at most 1024 edits"));
    }
    for e in edits {
        if let StepEdit::Insert { x, y, .. } | StepEdit::Move { x, y, .. } = *e {
            check_point("steps", [x, y])?;
        }
    }
    Ok(())
}

/// Checks optional command names using the engine's shared boundary policy.
pub(crate) fn check_name(name: Option<&str>, required: bool) -> Result<(), ToolError> {
    match name {
        Some(name) => fantasymapcraft_engine::tools::check_name("name", name, false, fantasymapcraft_doc::layer::MAX_NAME),
        None if required => Err(fantasymapcraft_engine::invalid!("name", "must be given")),
        None => Ok(()),
    }
}

/// Refuses an end that names object 0 or a reach that is not a number from 0 to
/// [`crate::junction::MAX_SNAP_MU`].
pub(crate) fn check_ends(ends: Option<&Ends>) -> Result<(), ToolError> {
    for end in ends.iter().flat_map(|e| [e.first, e.last]).flatten() {
        match end {
            End::Joins(raw) => {
                id(raw)?;
            }
            End::Junction(t) | End::Route(t) => {
                id(t.id)?;
                crate::junction::check_reach(t.reach)?;
            }
            End::Snap(s) => crate::junction::check_reach(s.reach)?,
            End::Free | End::Coast => {}
        }
    }
    Ok(())
}

// ---- reading the map ---------------------------------------------------------------------------

pub(crate) fn lit(s: impl Into<String>) -> Arg {
    Arg::Literal(s.into())
}

pub(crate) fn failed(e: &dyn fantasymapcraft_base::Explain) -> ToolError {
    ToolError::from_explain(e)
}

/// A point in map units on the grid, inside the map's limits.
pub(crate) fn grid(map: &Map, [x, y]: Point) -> Result<GridPoint, ToolError> {
    let p = GridPoint::from_mu(Mu(x), Mu(y)).map_err(|e| failed(&e))?;
    p.check(&map.meta().limits).map_err(|e| failed(&e))?;
    Ok(p)
}

/// `steps` with `edits` applied in order; each index is checked against the steps as they then are.
pub(crate) fn edited(map: &Map, steps: Vec<GridPoint>, edits: &[StepEdit]) -> Result<Vec<GridPoint>, ToolError> {
    Ok(edited_tagged(map, steps.into_iter().map(|p| (p, None)).collect(), edits)?.into_iter().map(|(p, _)| p).collect())
}

/// Steps, each with the junction it meets, with `edits` applied in order (R5 LI5a): an inserted
/// step meets none, a step moved to another point leaves its junction (it is detached), a deleted
/// one takes its junction with it, and every other step keeps its own.
pub(crate) fn edited_tagged(
    map: &Map,
    mut steps: Vec<(GridPoint, Option<ObjectId>)>,
    edits: &[StepEdit],
) -> Result<Vec<(GridPoint, Option<ObjectId>)>, ToolError> {
    let past = |n: usize, index: u32, len: usize| {
        ToolError::Failed(
            Message::new("Step edit {n} names step {index}, but the line then has {count} steps.")
                .with("n", lit((n + 1).to_string()))
                .with("index", lit(index.to_string()))
                .with("count", lit(len.to_string())),
        )
    };
    for (n, e) in edits.iter().enumerate() {
        match *e {
            StepEdit::Insert { at, x, y } => {
                if at as usize > steps.len() {
                    return Err(past(n, at, steps.len()));
                }
                if steps.len() >= MAX_LINE_STEPS as usize {
                    return Err(ToolError::Failed(Message::new("A line keeps at most {max} steps.").with("max", lit(MAX_LINE_STEPS.to_string()))));
                }
                steps.insert(at as usize, (grid(map, [x, y])?, None));
            }
            StepEdit::Move { index, x, y } => {
                let p = grid(map, [x, y])?;
                let len = steps.len();
                let step = steps.get_mut(index as usize).ok_or_else(|| past(n, index, len))?;
                if step.0 != p {
                    *step = (p, None);
                }
            }
            StepEdit::Delete { index } => {
                if index as usize >= steps.len() {
                    return Err(past(n, index, steps.len()));
                }
                steps.remove(index as usize);
            }
        }
    }
    Ok(steps)
}

/// The painted regions of core layer `core`, with their ids.
fn regions(map: &Map, core: Option<CoreKind>) -> impl Iterator<Item = (ObjectId, impl Fn(GridPoint) -> bool + '_)> {
    core.and_then(|c| map.layer(c)).into_iter().flat_map(|c| c.nodes.iter().flat_map(|n| n.objects().iter())).filter_map(|&id| {
        match map.object(id).map(|o| o.payload()) {
            Some(Payload::Painted { kind: PaintedKind::Region, painted }) => Some((id, move |p| contains(painted.outline.rings().flat_map(|r| r.edges()), p))),
            _ => None,
        }
    })
}

/// The outlines of the land of `map` that [`detect`] finds the coast by.
pub(crate) fn land_outlines(map: &Map) -> impl Iterator<Item = &fantasymapcraft_brush_model::Outline> {
    let layer = land_core(map.kind()).and_then(|c| map.layer(c));
    layer.into_iter().flat_map(|c| c.nodes.iter().flat_map(|n| n.objects())).filter_map(|&id| match map.object(id).map(|o| o.payload()) {
        Some(Payload::Painted { kind: PaintedKind::Region, painted }) => Some(&painted.outline),
        _ => None,
    })
}

fn land_core(kind: MapKind) -> Option<CoreKind> {
    match kind {
        MapKind::World => Some(CoreKind::WorldLand),
        MapKind::City | MapKind::Battle => None,
    }
}

fn water_core(kind: MapKind) -> Option<CoreKind> {
    match kind {
        MapKind::World => Some(CoreKind::WorldWater),
        MapKind::City => Some(CoreKind::CityWater),
        MapKind::Battle => None,
    }
}

/// What the map has at `p`: the topmost water region holding it, else the coast when the map has
/// land and `p` is outside all of it, else nothing (see the [module](self) docs).
pub(crate) fn detect(map: &Map, p: GridPoint) -> LineEnd {
    let water = regions(map, water_core(map.kind())).filter(|(_, inside)| inside(p)).map(|(id, _)| id);
    if let Some(lake) = water.last() {
        return LineEnd::Joins(lake);
    }
    let mut land = regions(map, land_core(map.kind())).peekable();
    if land.peek().is_some() && !land.any(|(_, inside)| inside(p)) {
        return LineEnd::Coast;
    }
    LineEnd::Free
}

/// The keys [`detect`] reads: the land and water layers and their objects.
pub(crate) fn detect_reads(map: Option<&Map>) -> Keys {
    let mut keys = Keys::NONE;
    let Some(map) = map else { return keys };
    for core in [land_core(map.kind()), water_core(map.kind())].into_iter().flatten() {
        keys.insert(Key::Core(core));
        for (id, _) in regions(map, Some(core)) {
            keys.insert(Key::Object(id));
        }
    }
    keys
}

/// A caller's end as stored: an object it joins must exist, be a line or a painted region, and not
/// be the line itself. An end that joins a road network is a road's, settled by
/// `crate::junction`; any other line's is refused.
pub(crate) fn stored_end(map: &Map, this: Option<ObjectId>, end: End) -> Result<LineEnd, ToolError> {
    match end {
        End::Junction(_) | End::Route(_) | End::Snap(_) => {
            Err(ToolError::Failed(Message::new("Only a road's end can join a junction or another road; a river's cannot.")))
        }
        End::Free => Ok(LineEnd::Free),
        End::Coast => Ok(LineEnd::Coast),
        End::Joins(raw) => {
            let other = id(raw)?;
            let fits = match map.object(other).map(|o| o.payload()) {
                Some(Payload::Line(_) | Payload::Painted { kind: PaintedKind::Region, .. }) => Some(other) != this,
                _ => false,
            };
            if fits {
                Ok(LineEnd::Joins(other))
            } else {
                Err(ToolError::Failed(
                    Message::new("An end can join only another line or a painted region; object {id} is not one.").with("id", lit(raw.to_string())),
                ))
            }
        }
    }
}

/// A line's end as an outcome shows it.
pub(crate) fn end_json(end: LineEnd) -> Value {
    match end {
        LineEnd::Free => json!("free"),
        LineEnd::Coast => json!("coast"),
        LineEnd::Joins(id) => json!({ "joins": id.raw() }),
    }
}

pub(crate) fn side_json(side: LineSide) -> Value {
    json!(match side {
        LineSide::First => "first",
        LineSide::Last => "last",
    })
}

/// What lines are: rivers and routes, which go into different core layers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    River,
    Route,
}

impl Kind {
    fn default_core(self, kind: MapKind) -> Option<CoreKind> {
        match (self, kind) {
            (Kind::River, MapKind::World) => Some(CoreKind::WorldWater),
            (Kind::River, MapKind::City) => Some(CoreKind::CityWater),
            (Kind::Route, MapKind::World) => Some(CoreKind::WorldPlaces),
            (Kind::Route, MapKind::City) => Some(CoreKind::CityStreets),
            (_, MapKind::Battle) => None,
        }
    }

    fn english(self) -> &'static str {
        match self {
            Kind::River => "river",
            Kind::Route => "route",
        }
    }
}

/// The core layer a new line of `kind` goes into: `core`, or the map kind's.
pub(crate) fn target_core(map_kind: MapKind, kind: Kind, core: Option<&str>) -> Result<CoreKind, ToolError> {
    let core = match core {
        Some(c) => CoreKind::from_id(c).ok_or(fantasymapcraft_engine::invalid!("core", "is not a core layer"))?,
        None => kind.default_core(map_kind).ok_or_else(|| {
            ToolError::Failed(Message::new("{kind} maps have no layer for a {line}.").with("kind", lit(map_kind.english())).with("line", lit(kind.english())))
        })?,
    };
    if core.map_kind() != map_kind || !core.accepts(PayloadKind::Line) {
        return Err(ToolError::Failed(Message::new("The {core} layer does not take rivers or routes.").with("core", lit(core.id()))));
    }
    Ok(core)
}

/// The user layer a new object goes into in `core` (`layer`, or the core layer's current one),
/// refused when it is not a user layer of `core` or is locked (D54).
pub(crate) fn target_layer(map: &Map, core: CoreKind, layer: Option<u64>) -> Result<LayerId, ToolError> {
    let layers = map.layer(core).ok_or(fantasymapcraft_engine::invalid!("core", "is not in this map"))?;
    let layer = match layer {
        Some(raw) => LayerId(id(raw)?),
        None => layers.insert_into,
    };
    match layers.node(layer).map(|n| &n.kind) {
        Some(NodeKind::Layer { .. }) => {}
        _ => return Err(fantasymapcraft_engine::invalid!("layer", "is not a user layer of that core layer")),
    }
    if layers.is_locked(layer) {
        return Err(ToolError::Failed(Message::new("Layer {layer} is locked.").with("layer", lit(layer.0.raw().to_string()))));
    }
    Ok(layer)
}

/// The unlocked line `raw` names, of `kind`, with its content.
pub(crate) fn line_of(map: &Map, raw: u64, kind: Kind) -> Result<(ObjectId, ObjectContent, Line), ToolError> {
    let object = id(raw)?;
    let content =
        map.object(object).ok_or_else(|| ToolError::Failed(Message::new("Object {id} does not exist.").with("id", lit(raw.to_string()))))?.content().clone();
    let line = match (&content.payload, kind) {
        (Payload::Line(l @ Line { shape: LineShape::River { .. }, .. }), Kind::River)
        | (Payload::Line(l @ Line { shape: LineShape::Route { .. }, .. }), Kind::Route) => l.clone(),
        _ => return Err(ToolError::Failed(Message::new("Object {id} is not a {line}.").with("id", lit(raw.to_string())).with("line", lit(kind.english())))),
    };
    check_unlocked(map, object)?;
    Ok((object, content, line))
}

/// Reads and writes each line, and the core layer that holds it (its locks).
pub(crate) fn line_keys(raw: &[u64], map: Option<&Map>) -> Keys {
    let mut keys = Keys::NONE;
    for &raw in raw {
        if let Ok(id) = id(raw) {
            keys.insert(Key::Object(id));
            if let Some((core, _, _)) = map.and_then(|m| locate(m, id).ok()) {
                keys.insert(Key::Core(core.kind));
            }
        }
    }
    keys
}

/// `line`, checked as the map keeps it and built by `lines` within [`budget`]; refused, naming
/// why, when either refuses it, or when two steps in a row fall on one grid point or a step turns
/// straight back along the one before.
pub(crate) fn checked(map: &Map, line: Line) -> Result<Line, ToolError> {
    line.validate().map_err(|e| failed(&e))?;
    line.check_limits(&map.meta().limits).map_err(|e| failed(&e))?;
    let step = |text: &'static str, i: usize| ToolError::Failed(Message::new(text).with("index", lit(i.to_string())));
    for (i, w) in line.steps.windows(2).enumerate() {
        if w[0] == w[1] {
            return Err(step("Step {index} of the line falls on the same point as the step after it.", i));
        }
    }
    for (i, w) in line.steps.windows(3).enumerate() {
        if crate::realm::cut::folds(w[0], w[1], w[2]) {
            return Err(step("The line turns straight back on itself at step {index}.", i + 1));
        }
    }
    built(map, &line)?;
    Ok(line)
}

/// The area `lines` draws `line` over: a river's outline, a route's casing (its fill without one).
pub(crate) fn built(map: &Map, line: &Line) -> Result<MultiPolygon, ToolError> {
    built_within(map, line, &budget())
}

#[cfg(test)]
thread_local! {
    /// Dashes built by any line build, for tests to see a source builds none.
    pub(crate) static DASHES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// River `line` by itself, as `lines` lays it out, wherever its ends are; a route is refused.
pub(crate) fn drawn_river(map: &Map, line: &Line) -> Result<fantasymapcraft_lines::River, ToolError> {
    let LineShape::River { preset, mouth, recipe_version } = &line.shape else {
        return Err(ToolError::Failed(Message::new("A route is not drawn as a river.")));
    };
    let preset = river_preset(preset, line.seed, *recipe_version);
    let mouth = fantasymapcraft_derive::build::river_mouth(*mouth);
    fantasymapcraft_lines::river(&line.steps, mouth, &preset, &map.meta().limits, &budget()).map_err(|e| failed(&e))
}

/// The area a line covers as a fill's source (what [`built`] gives), built alone: a river's
/// outline; a route's casing band, or its fill band when it has no casing, without its dashes or
/// the other band, which a source never reads. Within `budget`: `lines` refuses, before it builds
/// past them, by its samples and the boolean's vertices and segment pairs.
pub(crate) fn band_within(map: &Map, line: &Line, budget: &LinesBudget) -> Result<MultiPolygon, fantasymapcraft_lines::LinesError> {
    band_of(map, line, false, budget)
}

/// What a route's band is made from.
#[derive(PartialEq)]
struct BandKey {
    steps: Vec<GridPoint>,
    smooth: bool,
    style: fantasymapcraft_lines::RouteStyle,
    limits: fantasymapcraft_base::Limits,
}

/// How many bands are kept, and the bytes of them all with their steps.
const KEPT_BANDS: (usize, u64) = (1024, fantasymapcraft_derive::build::process_bytes(8 << 20));
/// The bands of routes last built in this process within [`budget`], whoever asked: each stroke of a brush keeps off the same roads. In no
/// session's account, as `derive`'s rivers.
static BANDS: fantasymapcraft_derive::build::Shelf<BandKey, std::sync::Arc<MultiPolygon>> = fantasymapcraft_derive::build::Shelf::new();

/// Whether the routes `a` and `b` have one band, whatever their colours, dashes and bridges are.
pub(crate) fn same_band(a: &Line, b: &Line) -> bool {
    let (LineShape::Route { style: s, .. }, LineShape::Route { style: t, .. }) = (&a.shape, &b.shape) else { return false };
    let smooth = fantasymapcraft_derive::build::route_smooth;
    let wide = |s: &fantasymapcraft_doc::RouteStyle| (s.casing_mu, s.fill_mu, s.dash.map(|d| d.width_mu));
    a.steps == b.steps && smooth(a) == smooth(b) && wide(s) == wide(t)
}

/// [`band_within`], a route of dashes alone `dashed` as wide as they are, the gaps between them too.
pub(crate) fn band_of(map: &Map, line: &Line, dashed: bool, budget: &LinesBudget) -> Result<MultiPolygon, fantasymapcraft_lines::LinesError> {
    let limits = map.meta().limits;
    match &line.shape {
        LineShape::River { .. } => Ok(fantasymapcraft_derive::build::river_of(map, line, budget)?.outline),
        LineShape::Route { style, .. } => {
            let full = route_style(style);
            let casing = full.casing.0 > 0.0;
            let only = fantasymapcraft_lines::RouteStyle {
                casing: if casing { full.casing } else { Mu(0.0) },
                fill: match full.dash {
                    _ if casing => Mu(0.0),
                    Some(dash) if dashed && full.fill.0 <= 0.0 => dash.width,
                    _ => full.fill,
                },
                dash: None,
            };
            let make = |key: &BandKey| {
                let route = fantasymapcraft_lines::curved_route(&key.steps, key.smooth, &key.style, &key.limits, budget)?;
                #[cfg(test)]
                DASHES.with(|d| d.set(d.get() + route.dashes.len()));
                Ok::<_, fantasymapcraft_lines::LinesError>(std::sync::Arc::new(if casing { route.casing } else { route.fill }))
            };
            let key = BandKey { steps: line.steps.clone(), smooth: fantasymapcraft_derive::build::route_smooth(line), style: only, limits };
            // Within any other budget it is built: what is refused hangs on that.
            let band = if *budget == self::budget() {
                let bytes = |from: &BandKey, band: &MultiPolygon| {
                    let own = size_of::<BandKey>() + size_of::<MultiPolygon>() + from.steps.capacity() * size_of::<GridPoint>();
                    band.heap_bytes().unwrap_or(u64::MAX).saturating_add(own as u64)
                };
                BANDS.find_or(key, KEPT_BANDS, make, |from, band| bytes(from, band))?
            } else {
                make(&key)?
            };
            Ok(MultiPolygon::clone(&band))
        }
    }
}

/// [`built`] within `budget`.
pub(crate) fn built_within(map: &Map, line: &Line, budget: &LinesBudget) -> Result<MultiPolygon, ToolError> {
    let limits = map.meta().limits;
    match &line.shape {
        LineShape::River { .. } => Ok(fantasymapcraft_derive::build::river_of(map, line, budget).map_err(|e| failed(&e))?.outline),
        LineShape::Route { style, .. } => {
            let route =
                fantasymapcraft_lines::curved_route(&line.steps, fantasymapcraft_derive::build::route_smooth(line), &route_style(style), &limits, budget)
                    .map_err(|e| failed(&e))?;
            #[cfg(test)]
            DASHES.with(|d| d.set(d.get() + route.dashes.len()));
            Ok(if route.casing.is_empty() { route.fill } else { route.casing })
        }
    }
}

/// Whether `p` still meets what `end` joins: it lies in the painted region, or in the line as
/// `lines` draws it. An end that joins nothing meets nothing.
pub(crate) fn still_meets(map: &Map, end: LineEnd, p: GridPoint) -> bool {
    let LineEnd::Joins(target) = end else { return false };
    match map.object(target).map(|o| o.payload()) {
        Some(Payload::Painted { kind: PaintedKind::Region, painted }) => contains(painted.outline.rings().flat_map(|r| r.edges()), p),
        Some(Payload::Line(line)) => built(map, line).is_ok_and(|area| region_contains(&area, p)),
        _ => false,
    }
}

/// The objects the ends of line `raw`, as stored, join.
pub(crate) fn joined_by(raw: u64, map: Option<&Map>) -> Keys {
    let mut keys = Keys::NONE;
    let line = id(raw).ok().and_then(|i| map?.object(i));
    if let Some(Payload::Line(line)) = line.map(|o| o.payload()) {
        for end in line.ends {
            if let LineEnd::Joins(target) = end {
                keys.insert(Key::Object(target));
            }
        }
    }
    keys
}
