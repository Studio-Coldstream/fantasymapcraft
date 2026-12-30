//! `route.draw` and `route.edit`: roads, trails and sea routes (N-W-10), kept as their class,
//! steps and style and drawn from them (LI3): a casing, a fill and dashes laid out by `lines`.
//!
//! A route's style is its class's (`lines`' road, trail and sea route styles, as wide as suits the
//! map's extent) unless one is given.
//! Changing the class takes the new class's style and name where the route still has the old
//! class's, and keeps a style or name set by hand; its ends meet nothing unless a caller says what
//! they meet. Every route is built by `lines` before it is staged, so a style or steps it refuses
//! are refused, by name, with nothing changed. Each command is one transaction, so one undo step;
//! locked routes and layers refuse (D54).
//!
//! **Road networks** (R5 LI5a, `crate::junction`). An end may join a junction (`{"junction":
//! {"id", "reach"}}`), a road (`{"route": {"id", "reach"}}`) or whatever is nearest within reach
//! (`{"snap": {"reach"}}`; a UI sends its snapping distance as `reach`, in map units): the end step
//! moves onto it, and a road joined at a step or inside a segment gets a new junction there (a T
//! adds one step to the through road). An edit keeps every step's junction through inserts and
//! deletes of other steps; moving or deleting a step that meets one, or giving its end another
//! target, leaves it. Both commands go through `junction::settle`, which keeps the network
//! invariant.

use std::collections::BTreeMap;

use fantasymapcraft_base::{Message, ObjectId};
use fantasymapcraft_doc::line::{BRIDGE_SIZES, MAX_DASH_MU, MAX_RIVER_BRIDGES, MAX_ROUTE_WIDTH_MU, MIN_DASH_MU, MIN_ROUTE_WIDTH_MU};
use fantasymapcraft_doc::{
    CoreKind, DashPattern, LayerId, Line, LineEnd, LineShape, Map, ObjectContent, Payload, RiverBridge, RoadBridges, RouteClass, RouteStyle,
};
use fantasymapcraft_engine::tool::{Area, Effects, ModeSet, Outcome, ParamLimits, ParamType, Params, Status, ToolSpec, parse_params};
use fantasymapcraft_engine::{Authority, Key, Keys, ReadWriteSet, ToolError, Tx};
use fantasymapcraft_geom::GridPoint;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::junction::{
    Ask, Join, Net, Plan, Work, junction_content, junction_of, network_keys, new_sites, resolve, road_core, settle, tagged, through_routes, with_tagged,
};
use crate::line::{
    End, Ends, Kind, Point, StepEdit, check_edits, check_ends, check_name, check_steps, edited_tagged, end_json, grid, line_keys, line_of, line_scale, lit,
    stored_end, target_core, target_layer,
};
use crate::symbol::LineColours;

pub const SPECS: &[ToolSpec] = &[
    ToolSpec {
        id: "route.draw",
        title: "Draw route",
        summary: "Draws a road, trail, sea route or town street along steps, in its class's style or a given casing, fill and dashes, and in colours of its own if given. Where a World map's road or trail crosses a river, or a street water, it is drawn as a bridge by itself; where the river is less than half as wide as the road, as a ford with stepping stones.",
        beginner: "Click points to lay a road, a trail, a sea route or a street.",
        area: Area::Route,
        modes: ModeSet::WORLD.union(ModeSet::CITY),
        effects: Effects::EDITS,
        params: Params::of::<DrawRoute>(),
        limits: ParamLimits::SMALL,
        status: Status::Ready,
        deps: draw_deps,
        run: draw,
    },
    ToolSpec {
        id: "route.edit",
        title: "Edit route",
        summary: "Inserts, moves or deletes a route's steps, changes its curve, class, style or ends, or renames it, keeping its id.",
        beginner: "Change a road's points or how it looks.",
        area: Area::Route,
        modes: ModeSet::WORLD.union(ModeSet::CITY),
        effects: Effects::EDITS,
        params: Params::of::<EditRoute>(),
        limits: ParamLimits::SMALL,
        status: Status::Ready,
        deps: edit_deps,
        run: edit,
    },
];

/// What a route is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Class {
    Road,
    Trail,
    SeaRoute,
    /// A town's main street, 12 m wide on a new City map.
    MainStreet,
    /// A town's street, 7 m wide on a new City map.
    Street,
    /// An alley, 3.5 m wide on a new City map.
    Alley,
}

/// Map units to a metre on a new City map (`MapSettings::distance_for`).
pub const MU_PER_M: f64 = 2048.0 / 1000.0;
/// A street's kerb line on each side, in metres.
const KERB_M: f64 = 0.35;

impl Class {
    fn of(class: RouteClass) -> Class {
        match class {
            RouteClass::Road => Class::Road,
            RouteClass::Trail => Class::Trail,
            RouteClass::SeaRoute => Class::SeaRoute,
            RouteClass::MainStreet => Class::MainStreet,
            RouteClass::Street => Class::Street,
            RouteClass::Alley => Class::Alley,
        }
    }

    pub(crate) fn stored(self) -> RouteClass {
        match self {
            Class::Road => RouteClass::Road,
            Class::Trail => RouteClass::Trail,
            Class::SeaRoute => RouteClass::SeaRoute,
            Class::MainStreet => RouteClass::MainStreet,
            Class::Street => RouteClass::Street,
            Class::Alley => RouteClass::Alley,
        }
    }

    /// The class's own style: `lines`', its widths and dashes times `scale` ([`line_scale`]); a
    /// town's streets in metres, whatever the map's size, as its houses are.
    pub(crate) fn style(self, scale: f64) -> RouteStyle {
        let street = |metres: f64| RouteStyle { casing_mu: metres * MU_PER_M, fill_mu: (metres - 2.0 * KERB_M) * MU_PER_M, dash: None };
        let s = match self {
            Class::MainStreet => return street(12.0),
            Class::Street => return street(7.0),
            Class::Alley => return street(3.5),
            Class::Road => fantasymapcraft_lines::RouteStyle::ROAD,
            Class::Trail => fantasymapcraft_lines::RouteStyle::TRAIL,
            Class::SeaRoute => fantasymapcraft_lines::RouteStyle::SEA_ROUTE,
        };
        let dash = s.dash.map(|d| DashPattern { width_mu: d.width.0 * scale, on_mu: d.on.0 * scale, off_mu: d.off.0 * scale });
        RouteStyle { casing_mu: s.casing.0 * scale, fill_mu: s.fill.0 * scale, dash }
    }

    pub(crate) fn name(self) -> &'static str {
        match self {
            Class::Road => "Road",
            Class::Trail => "Trail",
            Class::SeaRoute => "Sea route",
            Class::MainStreet => "Main street",
            Class::Street => "Street",
            Class::Alley => "Alley",
        }
    }
}

pub(crate) fn class_json(class: RouteClass) -> Value {
    json!(match class {
        RouteClass::Road => "road",
        RouteClass::Trail => "trail",
        RouteClass::SeaRoute => "sea_route",
        RouteClass::MainStreet => "main_street",
        RouteClass::Street => "street",
        RouteClass::Alley => "alley",
    })
}

/// Smooth passes through every clicked point; straight connects them with segments.
#[derive(Clone, Copy, Debug, Default, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Curve {
    Straight,
    #[default]
    Smooth,
}
impl Curve {
    fn stored(self) -> fantasymapcraft_doc::RouteCurve {
        match self {
            Self::Straight => fantasymapcraft_doc::RouteCurve::Straight,
            Self::Smooth => fantasymapcraft_doc::RouteCurve::Smooth,
        }
    }
}

/// Dashes `on` long, `width` wide, `off` apart, in map units.
#[derive(Clone, Copy, Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Dash {
    /// 0.01 to 1000.
    pub width: f64,
    /// 0.05 to 100000, as is `off`. A solid line has no dashes: leave out `dash`.
    pub on: f64,
    /// Gap in map units, 0.05 to 100000.
    pub off: f64,
}

/// How a route is drawn, in map units: a casing (in the ink colour), a fill inside it (in the road's) and dashes on top (in
/// the ink). A plain solid line is a casing of its width with a fill of 0 and no dashes.
#[derive(Clone, Copy, Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Style {
    /// 0 (none), or 0.01 to 1000, as is `fill`.
    pub casing: f64,
    /// Inner width in map units: 0, or 0.01 to 1000.
    pub fill: f64,
    /// Dash pattern; omitted, no dashes.
    #[serde(default)]
    pub dash: Option<Dash>,
}

impl Style {
    fn stored(self) -> RouteStyle {
        RouteStyle { casing_mu: self.casing, fill_mu: self.fill, dash: self.dash.map(|d| DashPattern { width_mu: d.width, on_mu: d.on, off_mu: d.off }) }
    }
}

/// Refuses a style `lines` refuses, naming the setting.
fn check_style(style: Option<&Style>) -> Result<(), ToolError> {
    let Some(style) = style else { return Ok(()) };
    if style.dash.is_some_and(|d| d.off == 0.0) {
        return Err(fantasymapcraft_engine::invalid!("dash.off", "must be 0.05 to 100000; for a solid line give `casing` its width, `fill` 0 and no `dash`"));
    }
    crate::line::route_style(&style.stored()).check().map_err(|e| ToolError::BadParams { detail: fantasymapcraft_base::Explain::message(&e) })
}

/// Refuses a width out of range, or one given beside a style.
fn check_width(width: Option<f64>, style: Option<&Style>) -> Result<(), ToolError> {
    let Some(width) = width else { return Ok(()) };
    if style.is_some() {
        return Err(fantasymapcraft_engine::invalid!("width", "cannot be given with a style, whose widths are its own"));
    }
    if (MIN_ROUTE_WIDTH_MU..=MAX_ROUTE_WIDTH_MU).contains(&width) {
        Ok(())
    } else {
        Err(fantasymapcraft_engine::invalid!("width", "must be 0.01 to 1000 map units"))
    }
}

/// How wide a route of `style` is across, its edges included, in map units.
pub fn width_of(style: &RouteStyle) -> f64 {
    style.casing_mu.max(style.fill_mu).max(style.dash.map_or(0.0, |d| d.width_mu))
}

/// How wide a new route of `class` is on `map`, unless it is given a width.
pub fn usual_width(map: &Map, class: RouteClass) -> f64 {
    width_of(&Class::of(class).style(line_scale(map)))
}

/// `style` made `width` wide, all of it in step but for a part that would be finer or longer than a style takes, which stays
/// at that.
fn widened(style: RouteStyle, width: f64) -> Result<RouteStyle, ToolError> {
    let k = width / width_of(&style);
    let across = |w: f64| if w > 0.0 { (w * k).clamp(MIN_ROUTE_WIDTH_MU, MAX_ROUTE_WIDTH_MU) } else { w };
    let along = |l: f64| (l * k).clamp(MIN_DASH_MU, MAX_DASH_MU);
    let dash = style.dash.map(|d| DashPattern { width_mu: across(d.width_mu), on_mu: along(d.on_mu), off_mu: along(d.off_mu) });
    let style = RouteStyle { casing_mu: across(style.casing_mu), fill_mu: across(style.fill_mu), dash };
    crate::line::route_style(&style).check().map_err(|e| ToolError::Failed(fantasymapcraft_base::Explain::message(&e)))?;
    Ok(style)
}

/// Whether `style` is `usual`, made wider or narrower.
fn is_widened(style: &RouteStyle, usual: &RouteStyle) -> bool {
    let k = width_of(style) / width_of(usual);
    let near = |a: f64, b: f64| (a - b * k).abs() <= 1e-9 * a.abs().max(b * k);
    let dash = match (style.dash, usual.dash) {
        (Some(a), Some(b)) => near(a.width_mu, b.width_mu) && near(a.on_mu, b.on_mu) && near(a.off_mu, b.off_mu),
        (None, None) => true,
        _ => false,
    };
    near(style.casing_mu, usual.casing_mu) && near(style.fill_mu, usual.fill_mu) && dash
}

/// `route.draw`'s parameters.
#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DrawRoute {
    /// Curve through the stored points; smooth when omitted.
    #[serde(default)]
    pub curve: Curve,
    /// Route class: road, trail, sea_route, main_street, street or alley. Street classes use City widths.
    pub class: Class,
    /// 2 to 4096 steps in map units, at least two of them apart.
    pub steps: Vec<Point>,
    /// The style; when left out, the class's own, as wide as suits the map's size (a road of 6.4
    /// map units, its edges included, on a map 2048 across); a main street, street or alley is as wide on a map
    /// of any size (24.6, 14.3 and 7.2 map units, its edges included).
    #[serde(default)]
    pub style: Option<Style>,
    /// How wide it is across, edges included, in map units, 0.01 to 1000: the style with everything in it, its dashes'
    /// lengths too, made as much wider or narrower. Not with `style`.
    #[serde(default)]
    pub width: Option<f64>,
    /// Colours of its own by role, `#rrggbb`: `{"ink": "#5a3c28"}` for its edges and dashes, `paper` for its surface (a town
    /// street's is `street`). The look's when left out.
    #[serde(default)]
    pub colours: LineColours,
    /// What the ends meet; nothing when left out.
    #[serde(default)]
    pub ends: Option<Ends>,
    /// The bridges it makes by itself where it crosses rivers, when they are not to be as they are made; a road's or trail's on a
    /// World map.
    #[serde(default)]
    pub bridges: Vec<BridgeChange>,
    /// At most 256 bytes; the class's name when left out.
    #[schemars(transform = fantasymapcraft_engine::tools::describe_name)]
    #[serde(default)]
    pub name: Option<String>,
    /// The core layer (`world.places`); the map's route layer when left out.
    #[serde(default)]
    pub core: Option<String>,
    /// The user layer to draw into; the core layer's current one when left out.
    #[serde(default)]
    pub layer: Option<u64>,
}

impl ParamType for DrawRoute {
    fn check(&self) -> Result<(), ToolError> {
        check_steps(&self.steps)?;
        check_style(self.style.as_ref())?;
        check_width(self.width, self.style.as_ref())?;
        self.colours.check()?;
        check_ends(self.ends.as_ref())?;
        check_bridges(&self.bridges)?;
        check_name(self.name.as_deref(), false)?;
        if let Some(layer) = self.layer {
            crate::object::id(layer)?;
        }
        Ok(())
    }
}

/// How the bridges a road makes by itself are changed.
#[derive(Clone, Copy, Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct BridgeChange {
    /// Those over this river alone; when left out all of them, those given a size for one river too.
    #[serde(default)]
    pub river: Option<u64>,
    /// How large, times as they are made: 0.25 to 8; `none` for none, and no ford, the road running on over the water; or
    /// `usual`, for one river as the road's others are, for all as they are made.
    pub size: BridgeSize,
}

#[derive(Clone, Copy, Debug, PartialEq, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum BridgeSize {
    Times(f64),
    Named(NamedBridge),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum NamedBridge {
    None,
    Usual,
}

impl BridgeSize {
    /// As stored: 0 for none; `None` for the usual.
    pub(crate) fn stored(self) -> Option<f64> {
        match self {
            BridgeSize::Times(v) => Some(v),
            BridgeSize::Named(NamedBridge::None) => Some(0.0),
            BridgeSize::Named(NamedBridge::Usual) => None,
        }
    }
}

fn check_bridges(changes: &[BridgeChange]) -> Result<(), ToolError> {
    if changes.len() as u64 > MAX_RIVER_BRIDGES {
        return Err(fantasymapcraft_engine::invalid!("bridges", "must hold at most 1024 changes"));
    }
    for c in changes {
        if let Some(raw) = c.river {
            crate::object::id(raw)?;
        }
        check_bridge_size(c.size)?;
    }
    Ok(())
}

/// Refuses a size no bridge may have.
pub(crate) fn check_bridge_size(size: BridgeSize) -> Result<(), ToolError> {
    if size.stored().is_some_and(|s| s != 0.0 && !(BRIDGE_SIZES[0]..=BRIDGE_SIZES[1]).contains(&s)) {
        return Err(fantasymapcraft_engine::invalid!("bridges.size", "must be 0.25 to 8, `none` or `usual`"));
    }
    Ok(())
}

/// `line` with its bridges changed as `changes` say, in order.
fn rebridged(map: &Map, line: &mut Line, changes: &[BridgeChange]) -> Result<(), ToolError> {
    let road = matches!(line.shape, LineShape::Route { class: RouteClass::Road | RouteClass::Trail, .. });
    if !road {
        line.bridges = None;
    }
    if changes.is_empty() {
        return Ok(());
    }
    if !road || map.kind() != fantasymapcraft_doc::MapKind::World {
        return Err(ToolError::Failed(Message::new("Only a road's or a trail's bridges on a World map have a size of their own.")));
    }
    let mut now = line.bridges.take().unwrap_or(RoadBridges { size: None, over: Vec::new() });
    for c in changes {
        let size = c.size.stored();
        let Some(raw) = c.river else {
            now = RoadBridges { size: size.filter(|s| *s != 1.0), over: Vec::new() };
            continue;
        };
        let river = crate::object::id(raw)?;
        if !matches!(map.object(river).map(|o| o.payload()), Some(Payload::Line(l)) if matches!(l.shape, LineShape::River { .. })) {
            return Err(ToolError::Failed(Message::new("Object {id} is not a river.").with("id", lit(raw.to_string()))));
        }
        now.over.retain(|b| b.river != river);
        if let Some(size) = size.filter(|s| *s != now.size.unwrap_or(1.0)) {
            now.over.push(RiverBridge { river, size });
        }
    }
    now.over.sort_by_key(|b| b.river);
    line.bridges = (now.size.is_some() || !now.over.is_empty()).then_some(now);
    Ok(())
}

/// Says of each river `line` has a bridge's size for, given now by `changes`, that it does not cross, when it can be told.
fn uncrossed(tx: &Tx<'_>, line: &Line, changes: &[BridgeChange]) -> Result<Vec<Message>, ToolError> {
    let map = tx.map()?;
    let Some(look) = fantasymapcraft_derive::build::map_look(map, tx.packs()) else { return Ok(Vec::new()) };
    let budget = crate::line::budget();
    let mut work = fantasymapcraft_derive::Work::new(fantasymapcraft_derive::Budget::default(), tx.cancel(), tx.progress());
    let mut out = Vec::new();
    for river in changes.iter().filter_map(|c| crate::object::id(c.river?).ok()) {
        let Some(object) = map.object(river) else { continue };
        let Payload::Line(l) = object.payload() else { continue };
        let Ok(water) =
            crate::line::built(map, l).and_then(|area| fantasymapcraft_lines::bridge::Water::new(area, &budget).map_err(|e| ToolError::from_explain(&e)))
        else {
            continue;
        };
        let crossed = fantasymapcraft_derive::build::crossings_of(map, line, look, &water, &mut work).map_err(|e| ToolError::from_explain(&e))?;
        if matches!(crossed, Some(Ok(c)) if c.is_empty()) {
            out.push(
                Message::new("This road does not cross {name} ({id}), so the size of its bridge there shows nothing until it does.")
                    .with("name", lit(crate::object::resolved_name(object).into_owned()))
                    .with("id", lit(river.raw().to_string())),
            );
        }
    }
    Ok(out)
}

/// The most rivers a road is held against to say why it has no bridge; past it nothing is said.
const MOST_RIVERS: usize = 64;

/// Why none of the roads `ids` has a bridge, though its bridges were given a size: a ford takes its place where the river is narrow, and a road that
/// crosses no river has none. Nothing where one has a bridge, or it cannot be told.
pub(crate) fn unbridged(tx: &Tx<'_>, ids: &[ObjectId]) -> Result<Option<Message>, ToolError> {
    let map = tx.map()?;
    let Ok(look) = tx.look() else { return Ok(None) };
    let line = |id: &ObjectId| match map.object(*id).map(|o| o.payload()) {
        Some(Payload::Line(line)) => Some(line),
        _ => None,
    };
    let water = map.layer(fantasymapcraft_doc::CoreKind::WorldWater).into_iter().flat_map(|c| &c.nodes).flat_map(|n| n.objects());
    let rivers: Vec<&Line> = water.filter_map(line).filter(|l| matches!(l.shape, LineShape::River { .. })).collect();
    if rivers.len() > MOST_RIVERS {
        return Ok(None);
    }
    let budget = crate::line::budget();
    let mut work = fantasymapcraft_derive::Work::new(fantasymapcraft_derive::Budget::default(), tx.cancel(), tx.progress());
    let mut fords = 0u64;
    for river in rivers {
        let area = crate::line::built(map, river);
        let water = area.and_then(|area| fantasymapcraft_lines::bridge::Water::new(area, &budget).map_err(|e| ToolError::from_explain(&e)));
        let Ok(water) = water else { return Ok(None) };
        for road in ids.iter().filter_map(line) {
            match fantasymapcraft_derive::build::crossings_of(map, road, look, &water, &mut work).map_err(|e| ToolError::from_explain(&e))? {
                Some(Ok(c)) if c.bridges.is_empty() => fords = fords.saturating_add(c.fords.len() as u64),
                _ => return Ok(None),
            }
        }
    }
    Ok(Some(match fords {
        0 => Message::new("No bridge is drawn: no river is crossed there."),
        n => Message::plural(
            "No bridge is drawn: the river is so narrow at the {n} crossing that there is a ford, whatever the size of the bridges. A wider river there gets a bridge.",
            "No bridge is drawn: the rivers are so narrow at the {n} crossings that there are fords, whatever the size of the bridges. A wider river there gets a bridge.",
            n,
        ),
    }))
}

/// A road's bridges as `object.describe` and the outcomes show them; null as they are made.
pub(crate) fn bridges_json(line: &Line) -> Value {
    let size = |s: f64| if s == 0.0 { json!("none") } else { json!(s) };
    line.bridges.as_ref().map_or(Value::Null, |b| {
        let over: Vec<Value> = b.over.iter().map(|b| json!({ "river": b.river.raw(), "size": size(b.size) })).collect();
        json!({ "size": size(b.size.unwrap_or(1.0)), "over": over })
    })
}

/// `route.edit`'s parameters: at least one change.
#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct EditRoute {
    /// Change the curve; omitted keeps the stored property (legacy absence means straight).
    #[serde(default)]
    pub curve: Option<Curve>,
    /// The route.
    pub id: u64,
    /// Step edits, applied in order; at most 1024.
    #[serde(default)]
    pub steps: Vec<StepEdit>,
    /// A new class; the style stays unless `style` is given.
    #[serde(default)]
    pub class: Option<Class>,
    /// A new style.
    #[serde(default)]
    pub style: Option<Style>,
    /// How wide it is across, edges included, in map units, 0.01 to 1000: the style with everything in it, its dashes'
    /// lengths too, made as much wider or narrower. Not with `style`.
    #[serde(default)]
    pub width: Option<f64>,
    /// What the ends meet.
    #[serde(default)]
    pub ends: Option<Ends>,
    /// The bridges it makes by itself where it crosses rivers, changed in order; a road's or trail's on a
    /// World map.
    #[serde(default)]
    pub bridges: Vec<BridgeChange>,
    /// A new name, at most 256 bytes.
    #[schemars(transform = fantasymapcraft_engine::tools::describe_name)]
    #[serde(default)]
    pub name: Option<String>,
}

impl ParamType for EditRoute {
    fn check(&self) -> Result<(), ToolError> {
        crate::object::id(self.id)?;
        check_edits(&self.steps)?;
        check_style(self.style.as_ref())?;
        check_width(self.width, self.style.as_ref())?;
        check_ends(self.ends.as_ref())?;
        check_bridges(&self.bridges)?;
        check_name(self.name.as_deref(), false)?;
        let ends = self.ends.unwrap_or_default();
        if self.curve.is_none()
            && self.steps.is_empty()
            && self.class.is_none()
            && self.style.is_none()
            && self.width.is_none()
            && ends.first.is_none()
            && ends.last.is_none()
            && self.bridges.is_empty()
            && self.name.is_none()
        {
            return Err(fantasymapcraft_engine::invalid!("steps", "or another change must be given"));
        }
        Ok(())
    }
}

fn report(line: &Line) -> Value {
    let class = match &line.shape {
        LineShape::Route { class, .. } => class_json(*class),
        LineShape::River { .. } => Value::Null,
    };
    let last = u32::try_from(line.steps.len().saturating_sub(1)).unwrap_or(u32::MAX);
    let end = |i: usize, step: u32| match line.junction_at(step) {
        Some(j) => json!({ "junction": j.raw() }),
        None => end_json(line.ends[i]),
    };
    json!({ "curve": if fantasymapcraft_derive::build::route_smooth(line) { "smooth" } else { "straight" }, "class": class, "ends": [end(0, 0), end(1, last)], "steps": line.steps.len(), "junctions": line.junctions.len(), "bridges": bridges_json(line) })
}

fn done(value: Value) -> Outcome {
    Outcome::value(value)
}

/// The objects named ends join, read to check them.
fn joined_reads(ends: Option<&Ends>, map: Option<&Map>) -> Keys {
    let mut keys = Keys::NONE;
    for end in ends.iter().flat_map(|e| [e.first, e.last]).flatten() {
        if let End::Joins(raw) = end {
            keys.extend(&line_keys(&[raw], map));
        }
    }
    keys
}

/// The rivers named for their bridges' size, read to check them.
fn bridged_reads(changes: &[BridgeChange], map: Option<&Map>) -> Keys {
    line_keys(&changes.iter().filter_map(|c| c.river).collect::<Vec<_>>(), map)
}

/// How many of the ends join a road network.
fn network_ends(ends: Option<&Ends>) -> u32 {
    let n = ends.iter().flat_map(|e| [e.first, e.last]).flatten().filter(End::joins_network).count();
    u32::try_from(n).unwrap_or(2)
}

fn draw_deps(p: &Value, map: Option<&Map>) -> ReadWriteSet {
    let Ok(p) = parse_params::<DrawRoute>(p) else { return ReadWriteSet::edits(Keys::NONE, 1) };
    // The route's id, and one per new junction its ends may make.
    let network = network_ends(p.ends.as_ref());
    let mut set = ReadWriteSet::edits(Keys::NONE, 1 + network);
    set.reads.extend(&bridged_reads(&p.bridges, map));
    if let Some(Ok(core)) = map.map(|m| target_core(m.kind(), Kind::Route, p.core.as_deref())) {
        set.reads.insert(Key::Core(core));
        set.writes.insert(Key::Core(core));
    }
    set.reads.extend(&joined_reads(p.ends.as_ref(), map));
    if network > 0 {
        let keys = network_keys(map);
        set.reads.extend(&keys);
        set.writes.extend(&keys);
    }
    set
}

/// The ends' network requests resolved against the network, for the road `this` (none while it is
/// drawn) of steps `steps` in core layer `core`.
fn join_ends(
    net: &Net<'_>,
    core: CoreKind,
    this: Option<ObjectId>,
    steps: &[(GridPoint, Option<ObjectId>)],
    requests: [Option<End>; 2],
    work: &mut Work,
) -> Result<[Option<Join>; 2], ToolError> {
    if requests.iter().all(Option::is_none) {
        return Ok([None, None]);
    }
    if !core.takes_routes() {
        return Err(ToolError::Failed(
            Message::new("Only a road in a road layer can join a junction or another road; the {core} layer is not one.").with("core", lit(core.id())),
        ));
    }
    let n = steps.len();
    let last = n.saturating_sub(1);
    let mut joins = [None, None];
    for (side, request) in requests.into_iter().enumerate() {
        let Some(request) = request else { continue };
        let (at, next) = if side == 0 {
            (steps.first().map(|s| s.0), [steps.get(1).map(|s| s.0), steps.get(2).map(|s| s.0)])
        } else {
            (steps.last().map(|s| s.0), [n.checked_sub(2).and_then(|i| steps.get(i)).map(|s| s.0), n.checked_sub(3).and_then(|i| steps.get(i)).map(|s| s.0)])
        };
        let Some(at) = at else { continue };
        // The junctions the road meets at its interior steps: it may not meet one twice (its other
        // end may, as a loop).
        let named = steps.iter().enumerate().filter(|(i, _)| *i != 0 && *i != last).filter_map(|(_, s)| s.1).collect();
        let ask = Ask { at, reach: 0, this, next, named, core: road_core(net.map) };
        joins[side] = resolve(net, &ask, request, work)?;
    }
    Ok(joins)
}

/// Puts the joins in: the end steps moved onto what they join and tagged with it, their ends
/// free; the new junctions allocated (in the order of their sites) into `layer` and the roads
/// they are made on given their steps. Returns the new junctions' ids by site.
fn joined(
    tx: &mut Tx<'_>,
    net: &Net<'_>,
    plan: &mut Plan,
    (core, layer): (CoreKind, LayerId),
    joins: [Option<Join>; 2],
    steps: &mut [(GridPoint, Option<ObjectId>)],
    ends: &mut [LineEnd; 2],
) -> Result<(), ToolError> {
    let mut ids = BTreeMap::new();
    for site in new_sites(&joins) {
        let j = tx.allocate()?;
        let at = joins.iter().flatten().find_map(|jn| if let Join::New(s, at) = jn { (*s == site).then_some(*at) } else { None }).unwrap_or_default();
        plan.inserts.push((core, layer, j, junction_content(at)));
        ids.insert(site, j);
    }
    for (side, join) in joins.iter().enumerate() {
        let Some(join) = join else { continue };
        let index = if side == 0 { 0 } else { steps.len().saturating_sub(1) };
        if let Some(step) = steps.get_mut(index) {
            *step = (join.at(), junction_of(join, &ids));
        }
        ends[side] = LineEnd::Free;
    }
    for (r, line) in through_routes(net, &ids, plan)? {
        let content = net.map.object(r).map(|o| o.content().clone()).ok_or_else(|| ToolError::Failed(Message::new("A road to join is gone.")))?;
        plan.replaces.insert(r, ObjectContent { payload: Payload::Line(line), ..content });
    }
    Ok(())
}

fn draw(tx: &mut Tx<'_>, _: &Authority, params: &Value) -> Result<Outcome, ToolError> {
    let p = parse_params::<DrawRoute>(params)?;
    let map = tx.map()?.clone();
    let core = target_core(map.kind(), Kind::Route, p.core.as_deref())?;
    let layer = target_layer(&map, core, p.layer)?;
    let mut steps: Vec<(GridPoint, Option<ObjectId>)> = p.steps.iter().map(|&s| grid(&map, s).map(|g| (g, None))).collect::<Result<Vec<_>, _>>()?;
    let given = p.ends.unwrap_or_default();
    let mut ends = [LineEnd::Free; 2];
    let mut requests = [None, None];
    for (side, give) in [given.first, given.last].into_iter().enumerate() {
        match give {
            Some(e) if e.joins_network() => requests[side] = Some(e),
            Some(e) => ends[side] = stored_end(&map, None, e)?,
            None => {}
        }
    }
    let mut work = Work::new();
    let net = Net::scan(&map, &mut work)?;
    let joins = join_ends(&net, core, None, &steps, requests, &mut work)?;
    let mut plan = Plan::default();
    joined(tx, &net, &mut plan, (core, layer), joins, &mut steps, &mut ends)?;
    let mut style = p.style.map_or_else(|| p.class.style(line_scale(&map)), Style::stored);
    if let Some(width) = p.width {
        style = widened(style, width)?;
    }
    let seed = tx.transaction_seed()?;
    let mut line = with_tagged(
        &Line {
            shape: LineShape::Route { class: p.class.stored(), style, curve: Some(p.curve.stored()) },
            steps: Vec::new(),
            seed,
            ends,
            junctions: Vec::new(),
            houses: None,
            bridges: None,
        },
        &steps,
    );
    rebridged(&map, &mut line, &p.bridges)?;
    // Built by `lines` and checked by settle, with every road it joins.
    let value = report(&line);
    let notices = uncrossed(tx, &line, &p.bridges)?;
    let content = ObjectContent::new(p.name.unwrap_or_else(|| p.class.name().to_owned()), Payload::Line(line));
    let object = tx.allocate()?;
    plan.inserts.push((core, layer, object, content));
    settle(tx, &net, plan)?;
    p.colours.give(tx, object)?;
    tx.report_id("object", object)?;
    Ok(Outcome { notices, ..done(value) })
}

pub(crate) fn edit_deps(p: &Value, map: Option<&Map>) -> ReadWriteSet {
    let Ok(p) = parse_params::<EditRoute>(p) else { return ReadWriteSet::default() };
    let network = network_ends(p.ends.as_ref());
    let mut set = ReadWriteSet::edits(line_keys(&[p.id], map), network);
    set.reads.extend(&joined_reads(p.ends.as_ref(), map));
    set.reads.extend(&bridged_reads(&p.bridges, map));
    let tagged = crate::object::id(p.id).ok().and_then(|i| map?.object(i)).is_some_and(|o| matches!(o.payload(), Payload::Line(l) if !l.junctions.is_empty()));
    if network > 0 || tagged {
        let keys = network_keys(map);
        set.reads.extend(&keys);
        set.writes.extend(&keys);
    }
    set
}

pub(crate) fn edit(tx: &mut Tx<'_>, _: &Authority, params: &Value) -> Result<Outcome, ToolError> {
    let mut done = edit_all(tx, std::slice::from_ref(params))?;
    done.pop().ok_or_else(|| fantasymapcraft_engine::invalid!("id", "names no route"))
}

/// Changes several routes, each by the parameters of `route.edit` it has in `all`: the network is read once, within one
/// allowance of work, and all is settled together. What each reports, in order.
pub(crate) fn edit_all(tx: &mut Tx<'_>, all: &[Value]) -> Result<Vec<Outcome>, ToolError> {
    let map = tx.map()?.clone();
    let mut work = Work::new();
    let net = Net::scan(&map, &mut work)?;
    let mut plan = Plan::default();
    let mut out = Vec::with_capacity(all.len());
    for params in all {
        if tx.cancel().is_cancelled() {
            return Err(ToolError::Cancelled);
        }
        out.push(edit_one(tx, (&net, &mut plan, &mut work), params)?);
    }
    settle(tx, &net, plan)?;
    Ok(out)
}

/// One route's change, put into `plan`.
fn edit_one(tx: &mut Tx<'_>, (net, plan, work): (&Net<'_>, &mut Plan, &mut Work), params: &Value) -> Result<Outcome, ToolError> {
    let p = parse_params::<EditRoute>(params)?;
    let map = net.map;
    let (id, mut content, line) = line_of(map, p.id, Kind::Route)?;
    let LineShape::Route { class, style, curve } = line.shape else {
        return Err(fantasymapcraft_engine::invalid!("id", "is not a route"));
    };
    let place = match net.layer_of(id) {
        Some(place) => place,
        None => crate::object::locate(map, id).map(|(core, node, _)| (core.kind, node.id))?,
    };
    // Steps keep their junctions through inserts and deletes of others; a moved or deleted one
    // leaves its own (settle removes a junction left with one step).
    let mut steps = edited_tagged(map, tagged(&line), &p.steps)?;
    let mut ends = line.ends;
    let given = p.ends.unwrap_or_default();
    let mut requests = [None, None];
    for (side, give) in [given.first, given.last].into_iter().enumerate() {
        let Some(give) = give else { continue };
        // A new end leaves the junction its step met.
        let index = if side == 0 { 0 } else { steps.len().saturating_sub(1) };
        if let Some(step) = steps.get_mut(index) {
            step.1 = None;
        }
        if give.joins_network() {
            requests[side] = Some(give);
        } else {
            ends[side] = stored_end(map, Some(id), give)?;
        }
    }
    let joins = join_ends(net, place.0, Some(id), &steps, requests, work)?;
    joined(tx, net, plan, place, joins, &mut steps, &mut ends)?;
    // A new class brings its style and name where the route still has the old class's.
    let scale = line_scale(map);
    let (old, new) = (Class::of(class), p.class.unwrap_or(Class::of(class)));
    let style = match p.style {
        Some(given) => given.stored(),
        // Drawn before styles followed the map's size, it has the class's as written.
        None if new != old && (style == old.style(scale) || style == old.style(1.0)) => new.style(scale),
        // Given a width of its own, it keeps it.
        None if new != old && is_widened(&style, &old.style(scale)) => widened(new.style(scale), width_of(&style))?,
        None => style,
    };
    let style = match p.width {
        Some(width) => widened(style, width)?,
        None => style,
    };
    if p.name.is_none() && content.name == old.name() {
        content.name = new.name().to_owned();
    }
    let class = new.stored();
    let mut line = with_tagged(&Line { shape: LineShape::Route { class, style, curve: p.curve.map(Curve::stored).or(curve) }, ends, ..line }, &steps);
    rebridged(map, &mut line, &p.bridges)?;
    let value = report(&line);
    let notices = uncrossed(tx, &line, &p.bridges)?;
    content.payload = Payload::Line(line);
    if let Some(name) = p.name {
        content.name = name;
    }
    plan.replaces.insert(id, content);
    Ok(Outcome { notices, ..done(value) })
}
