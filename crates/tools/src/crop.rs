//! `map.crop` (D340): what lies outside the map is taken away, and what is on it is drawn as it was.
//!
//! Things may lie outside while one moves them about; this tidies. **What goes**: whatever draws nothing on the page, nor within its own
//! size of it, for another look may draw it larger. **What is trimmed**: land, lakes, realms, ground colours and areas that reach far
//! beyond the edge, at a margin out there ([`MARGINS_MU`]), never at the edge itself: a coast's roughness, its ripples and a colour's soft
//! edge reach inwards from beyond it. An edge that comes near the page is not cut however far out it runs, for a line cut anywhere is
//! drawn anew along its whole length; and nothing else is cut there either, as a realm or a colour is drawn on the land under it: what is
//! kept is one area for all ([`Zone`]).
//!
//! **Then the drawing is asked**, not the margin trusted: the page is drawn as it was and as it would be ([`page`]), and each line on it
//! has to be the very same. What is not is tried at the wider margin, and else left whole. So is what runs on from the map and has no
//! margin: rivers, roads, town walls, fills, quarters, a battle map's walls; and what is locked, hidden, or meets a line that stays.
//! That is told by kind, not as a fault.
//!
//! The drawing is the map's own look's. In another look the margin has to do; the tests hold it to every look there is, pixel by pixel.
//!
//! Land is trimmed as the Eraser takes from it: one more entry on its stack, so its strokes stay its own.

use std::collections::{BTreeMap, BTreeSet};

use fantasymapcraft_base::{Message, Mu, ObjectId, Seed};
use fantasymapcraft_brush_model::{BrushId, BrushRef, Entry, EntryContent, Mode, Painted, PolygonEntry};
use fantasymapcraft_derive::{Brushes, Budget, DeriveError, DisplayList, InOrder, Lod, Partition, View, Work, build_painted_list, pinned_packs};
use fantasymapcraft_doc::{CoreKind, Decoration, LayerTarget, LineEnd, LineShape, Map, Object, PaintedKind, Payload};
use fantasymapcraft_engine::dependents::{IdBlock, StepInput};
use fantasymapcraft_engine::tool::{Area, Effects, ModeSet, Outcome, ParamLimits, ParamType, Params, Status, ToolSpec, parse_params};
use fantasymapcraft_engine::tools::land::{FILL_BRUSH, FILL_BRUSH_VERSION};
use fantasymapcraft_engine::tx::Keys;
use fantasymapcraft_engine::{Authority, Caller, ReadWriteSet, ToolError, Tx, apply_entry};
use fantasymapcraft_format::Patch;
use fantasymapcraft_geom::{BoolOp, BooleanBudget, GridPoint, GridRect, MultiPolygon, boolean};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::interact::select::{Inputs, payload_extent};
use crate::object_bounds::{Boxes, grown};
use crate::scatter::adapt::Scratch;
use crate::world::Stager as _;

mod order;
mod page;
use page::Page;

use crate::rooms::Beyond as Rooms;

pub const SPECS: &[ToolSpec] = &[ToolSpec {
    id: "map.crop",
    title: "Crop to the map",
    summary: "Takes away what lies wholly outside the map, and trims land, lakes, realms, ground colours and areas that reach far beyond its edge, at a margin outside it, as one undo step. What the map shows now is not changed: the page is drawn before and after, and what would be drawn otherwise is left whole; for another look the margin has to do. Rivers, roads, walls and fills that run on from the map are left whole, and so is what is locked or hidden, or cannot be measured as its pack or letters are not here. Returns how many went (`gone`), were trimmed (`trimmed`) and were left (`left`, by kind; `at_the_edge`: reaching out of the page, but only a little way, a fill or a street with all that stands in it as one; `hidden_at_the_edge`: those that are hidden; `edge_not_looked_at`: the edge could not be drawn, so more may reach out).",
    beginner: "Tidy away what lies outside the map.",
    area: Area::Map,
    modes: ModeSet::ALL,
    effects: Effects::EDITS,
    params: Params::of::<Crop>(),
    limits: ParamLimits { max_bytes: 1 << 20, max_depth: 8 },
    status: Status::Ready,
    deps,
    run: crop,
}];

/// How far beyond the page what is trimmed is cut, in map units, one after the other as the drawing asks for it.
pub const MARGINS_MU: [f64; 2] = [192.0, 768.0];
/// The part of a margin within which an edge counts as near the page, so that it is not cut.
const NEAR: f64 = 0.5;
/// How far from its point a symbol, a name or an ornament is taken to be drawn where only its point is looked at, in map units.
const SYMBOL_ROOM_MU: f64 = 256.0;
/// How far a line may be drawn from its steps besides its own width, in map units: a river's bends and banks, a road's bridges.
const LINE_ROOM_MU: f64 = 64.0;
/// How much is kept beside a long edge that comes near the page, in map units: a hair's breadth, somewhat more than a border's line is
/// wide, and more where that is seen on the page.
const BESIDE_MU: [f64; 2] = [1.0, 8.0];
/// The most long edges near the page that one looks after.
const MAX_SPARED: usize = 4096;
/// The most lands one crop trims, each by an entry of its own.
const MAX_TRIMMED: u32 = 4096;
/// The most times the page is drawn anew to find what has to be left.
const MAX_ROUNDS: usize = 8;
/// The steps all the drawings of the page and their comparisons may take together.
const DRAW_STEPS: u64 = 1 << 32;
/// The most memory one crop takes besides the map: a drawing of the page as shapes, and what the comparison keeps of two. A crowded map of
/// 4,700 things takes some 20 MiB.
pub const ROOM_BYTES: u64 = 128 << 20;

/// What is left of what one crop may take, over all it draws.
struct Left {
    steps: u64,
    /// What is kept from one drawing to the next.
    kept: u64,
}

impl Left {
    fn work<'a>(&self, tx: &'a Tx<'_>) -> Result<Work<'a>, ToolError> {
        let budget = Budget::new(self.steps).map_err(|_| too_large())?;
        Ok(Work::new(budget, tx.cancel(), tx.progress()).in_room(ROOM_BYTES.saturating_sub(self.kept)))
    }

    fn took(&mut self, work: &Work<'_>) {
        self.steps = self.steps.saturating_sub(work.spent());
    }
}

#[cfg(not(test))]
fn draw_steps() -> u64 {
    DRAW_STEPS
}

#[cfg(test)]
thread_local! {
    /// The steps a crop has here, for one that is to run out of them.
    static STEPS: std::cell::Cell<u64> = const { std::cell::Cell::new(DRAW_STEPS) };
}

#[cfg(test)]
fn draw_steps() -> u64 {
    STEPS.with(std::cell::Cell::get)
}

fn too_large() -> ToolError {
    ToolError::Failed(Message::new("The map is too large to look through for what lies outside it. Nothing was taken away."))
}

fn stopped(e: DeriveError) -> ToolError {
    match e {
        DeriveError::Cancelled => ToolError::Cancelled,
        DeriveError::OverBudget { .. } | DeriveError::OutOfRoom { .. } => too_large(),
        e => ToolError::from_explain(&e),
    }
}

/// `map.crop` takes nothing but the window's plan ([`Caller::Ui`]).
#[derive(Clone, Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Crop {
    /// The program's own window only, which has it worked out before it asks a person; refused from anyone else. Leave it out.
    #[serde(default)]
    #[schemars(with = "Option<serde_json::Map<String, Value>>")]
    pub plan: Option<Plan>,
}

/// What a crop does, and the map it is for.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema, Default)]
#[serde(deny_unknown_fields)]
pub struct Plan {
    /// The map it was worked out for, and what with ([`stamp`]): refused for another.
    pub of: String,
    /// The objects that go.
    pub gone: Vec<u64>,
    /// Those trimmed, each with which of the margins it is cut at (0 the nearest).
    pub trimmed: Vec<(u64, u8)>,
    /// What is kept at each margin, all those trimmed cut away beyond it: four-sided pieces, by their corners in quanta.
    #[serde(default)]
    pub kept: Vec<Vec<[[i64; 2]; 4]>>,
    /// The rooms and the freestanding walls of a battle map that go, by their ids in its plan.
    #[serde(default)]
    pub rooms: Vec<u64>,
    #[serde(default)]
    pub walls: Vec<u64>,
    /// The symbols put elsewhere in their layer's list, so that all is drawn in the order it was: each with its layer and its place there.
    #[serde(default)]
    pub put: Vec<(u64, u64, u32)>,
}

impl ParamType for Crop {
    fn check(&self) -> Result<(), ToolError> {
        let far = |p: &Plan| p.trimmed.iter().any(|(_, m)| usize::from(*m) >= MARGINS_MU.len());
        if self.plan.as_ref().is_some_and(far) {
            return Err(fantasymapcraft_engine::invalid!("plan", "names a margin there is not"));
        }
        Ok(())
    }
}

fn deps(_: &Value, _: Option<&Map>) -> ReadWriteSet {
    ReadWriteSet::edits(Keys::whole_map(), MAX_TRIMMED)
}

/// A kind of thing, as what stays is told.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Kind {
    Coast,
    Lake,
    River,
    Road,
    Realm,
    Colour,
    Ground,
    Fill,
    Room,
    Wall,
    Quarter,
    Marks,
    Other,
    /// Without it what is on the map would be drawn in another order.
    Under,
    /// Its pack or its letters are not here.
    Lacking,
    /// There was no room to draw its layer.
    Unmeasured,
    /// It reaches out of the page, but not past the margin.
    Edge,
    /// As that, hidden.
    HiddenEdge,
    /// No thing: the map's edge could not be drawn to be looked at.
    Unlooked,
}

impl Kind {
    const ALL: [Kind; 19] = [
        Kind::Coast,
        Kind::Lake,
        Kind::River,
        Kind::Road,
        Kind::Realm,
        Kind::Colour,
        Kind::Ground,
        Kind::Fill,
        Kind::Room,
        Kind::Wall,
        Kind::Quarter,
        Kind::Marks,
        Kind::Other,
        Kind::Under,
        Kind::Lacking,
        Kind::Unmeasured,
        Kind::Edge,
        Kind::HiddenEdge,
        Kind::Unlooked,
    ];

    fn of(core: CoreKind, payload: &Payload) -> Kind {
        match payload {
            Payload::Painted { kind: PaintedKind::MarkGroup, .. } => Kind::Marks,
            Payload::Painted { .. } if core == CoreKind::WorldLand => Kind::Coast,
            Payload::Painted { .. } => Kind::Lake,
            Payload::Line(l) if matches!(l.shape, LineShape::River { .. }) => Kind::River,
            Payload::Line(_) | Payload::Junction(_) => Kind::Road,
            Payload::Realm(_) => Kind::Realm,
            Payload::Biome(_) => Kind::Colour,
            Payload::Surface(_) => Kind::Ground,
            Payload::FillArea(_) => Kind::Fill,
            Payload::Wall(_) | Payload::WallPlan(_) => Kind::Wall,
            Payload::Quarter(_) => Kind::Quarter,
            _ => Kind::Other,
        }
    }

    fn key(self) -> &'static str {
        match self {
            Kind::Coast => "coasts",
            Kind::Lake => "lakes",
            Kind::River => "rivers",
            Kind::Road => "roads",
            Kind::Realm => "realms",
            Kind::Colour => "ground_colours",
            Kind::Ground => "areas",
            Kind::Fill => "fills",
            Kind::Room => "rooms",
            Kind::Wall => "walls",
            Kind::Quarter => "quarters",
            Kind::Marks => "marks",
            Kind::Other => "others",
            Kind::Under => "holding_the_order",
            Kind::Lacking => "not_here",
            Kind::Unmeasured => "not_measured",
            Kind::Edge => "at_the_edge",
            Kind::HiddenEdge => "hidden_at_the_edge",
            Kind::Unlooked => "edge_not_looked_at",
        }
    }

    fn told(self, n: u64) -> Message {
        match self {
            Kind::Coast => Message::plural("{n} coast runs on from the map and stays whole.", "{n} coasts run on from the map and stay whole.", n),
            Kind::Lake => Message::plural("{n} lake runs on from the map and stays whole.", "{n} lakes run on from the map and stay whole.", n),
            Kind::River => Message::plural("{n} river runs on from the map and stays whole.", "{n} rivers run on from the map and stay whole.", n),
            Kind::Road => Message::plural("{n} road runs on from the map and stays whole.", "{n} roads run on from the map and stay whole.", n),
            Kind::Realm => Message::plural("{n} realm runs on from the map and stays whole.", "{n} realms run on from the map and stay whole.", n),
            Kind::Colour => {
                Message::plural("{n} ground colour runs on from the map and stays whole.", "{n} ground colours run on from the map and stay whole.", n)
            }
            Kind::Ground => Message::plural("{n} area runs on from the map and stays whole.", "{n} areas run on from the map and stay whole.", n),
            Kind::Fill => Message::plural("{n} filled area runs on from the map and stays whole.", "{n} filled areas run on from the map and stay whole.", n),
            Kind::Room => Message::plural("{n} room runs on from the map and stays whole.", "{n} rooms run on from the map and stay whole.", n),
            Kind::Wall => Message::plural("{n} wall runs on from the map and stays whole.", "{n} walls run on from the map and stay whole.", n),
            Kind::Quarter => Message::plural("{n} quarter runs on from the map and stays whole.", "{n} quarters run on from the map and stay whole.", n),
            Kind::Lacking => Message::plural(
                "{n} thing outside stays: its package or its letters are not here, so how large it is is not known.",
                "{n} things outside stay: their packages or letters are not here, so how large they are is not known.",
                n,
            ),
            Kind::Unlooked => Message::new("The map's edge could not be looked at closely, so more may reach outside than is told here."),
            Kind::HiddenEdge => Message::plural(
                "{n} hidden thing reaches a little way outside the map and stays.",
                "{n} hidden things reach a little way outside the map and stay.",
                n,
            ),
            Kind::Edge => Message::plural(
                "{n} thing reaches a little way outside the map: it stays, so that the edge looks the same. What is outside is not exported.",
                "{n} things reach a little way outside the map: they stay, so that the edge looks the same. What is outside is not exported.",
                n,
            ),
            Kind::Unmeasured => Message::plural(
                "{n} thing outside stays: too little memory is free to measure it.",
                "{n} things outside stay: too little memory is free to measure them.",
                n,
            ),
            Kind::Under => Message::plural(
                "{n} thing outside stays, so that what is on the map keeps its order, one over the other.",
                "{n} things outside stay, so that what is on the map keeps its order, one over the other.",
                n,
            ),
            Kind::Marks | Kind::Other => {
                Message::plural("{n} thing runs on from the map and stays whole.", "{n} things run on from the map and stay whole.", n)
            }
        }
    }
}

/// An object that reaches beyond the page, and what may be done with it.
struct Beyond {
    kind: Kind,
    /// The next margin to cut it at, for one that has any.
    trim: Option<usize>,
}

/// What a map has outside its page.
struct Outside {
    /// What may go, each with what goes with it.
    goes: BTreeMap<ObjectId, Vec<ObjectId>>,
    runs_on: BTreeMap<ObjectId, Beyond>,
    /// A battle map's rooms and walls out there.
    plan: Rooms,
    /// What is locked or hidden out there.
    held: u64,
    /// Those of `held` that are objects.
    held_ids: BTreeSet<ObjectId>,
    /// What by all it stores reaches out of the page, but not past the margin: what is seen, and what is hidden.
    edge: BTreeSet<ObjectId>,
    hidden_edge: BTreeSet<ObjectId>,
    /// All that is hidden.
    hidden: BTreeSet<ObjectId>,
}

/// What a plan is for: this map, by its id and all it holds, drawn with these packs, this look and these letters.
fn stamp(tx: &Tx<'_>, map: &Map) -> Result<String, ToolError> {
    let inputs = Inputs::of_tx(tx)?.digest().ok_or_else(|| ToolError::Failed(Message::new("The map's look cannot be read.")))?;
    let hex: String = inputs.iter().map(|b| format!("{b:02x}")).collect();
    Ok(format!("{} {} {hex}", map.meta().id, map.semantic_hash()))
}

fn crop(tx: &mut Tx<'_>, authority: &Authority, params: &Value) -> Result<Outcome, ToolError> {
    let p = parse_params::<Crop>(params)?;
    let map = tx.map()?.clone();
    let of = stamp(tx, &map)?;
    // A plan is done as it stands: it is the window's own, made beside it and shown to a person before.
    let own = authority.caller() == Caller::Ui;
    if let Some(plan) = p.plan {
        if !own {
            return Err(ToolError::Failed(Message::new("A plan is taken from the program's own window only. Run the command without one.")));
        }
        if plan.of != of {
            return Err(ToolError::Failed(Message::new("The map was changed since this was worked out. Look again at what goes.")));
        }
        return done(tx, &map, &plan, (&[], 0, own));
    }
    let mut left_over = Left { steps: draw_steps(), kept: 0 };
    let mut outside = found(tx, &map)?;
    let mut gone: BTreeSet<ObjectId> = outside.goes.keys().copied().collect();
    if outside.plan.any() && crate::rooms::without(&map, &outside.plan.rooms, &outside.plan.walls).is_err() {
        outside.plan.stay();
    }
    let mut spare = Spare { things: BTreeSet::new(), beside: BESIDE_MU[0] };
    let mut zones: Vec<Zone> = Vec::new();
    let mut trims: BTreeMap<ObjectId, usize> = outside.runs_on.iter().filter_map(|(id, b)| Some((*id, b.trim?))).collect();
    if gone.is_empty() && trims.is_empty() && !outside.plan.any() {
        let plan = Plan { of, ..Plan::default() };
        let edge = at_the_edge(tx, &map, &outside, &mut left_over)?;
        return done(tx, &map, &plan, (&left(&outside, &trims, edge), outside.held, own));
    }
    let was = drawn(tx, &map, &mut left_over)?;
    left_over.kept = was.bytes();
    // Nothing that is seen goes, whatever its box says.
    let seen = was.objects();
    gone.retain(|id| !seen.contains(id) && !outside.goes.get(id).is_some_and(|with| with.iter().any(|w| seen.contains(w))));
    let (mut round, mut puts) = (0, Vec::new());
    loop {
        if gone.is_empty() && trims.is_empty() && !outside.plan.any() {
            break;
        }
        let all: BTreeSet<ObjectId> = gone.iter().flat_map(|id| with(&outside, *id)).collect();
        let stay;
        (puts, stay) = order::kept(tx, &map, &all, &seen, &mut left_over)?;
        if !stay.is_empty() {
            // Fewer go each time round.
            let owners: Vec<ObjectId> = gone.iter().copied().filter(|g| with(&outside, *g).any(|w| stay.contains(&w))).collect();
            for id in owners {
                gone.remove(&id);
                outside.runs_on.insert(id, Beyond { kind: Kind::Under, trim: None });
            }
            continue;
        }
        round += 1;
        zones = if trims.is_empty() { Vec::new() } else { all_zones(&map, &spare)? };
        let (after, whole) = tried(tx, &map, &all, &trims, (&zones, &outside, &puts))?;
        for (id, why) in whole {
            trims.remove(&id);
            // Trimmed there before, it has nothing to tell of.
            if why == Uncut::Nothing {
                outside.runs_on.remove(&id);
                outside.edge.insert(id);
            }
        }
        let is = drawn(tx, &after, &mut left_over)?;
        let mut work = left_over.work(tx)?;
        work.hold(Some(is.bytes())).map_err(stopped)?;
        let (changed, all) = was.differs(&is, &mut work).map_err(stopped)?;
        left_over.took(&work);
        if changed.is_empty() && !all {
            break;
        }
        if spare.beside < BESIDE_MU[1] && !trims.is_empty() {
            // First with more left beside the long edges.
            spare.beside = BESIDE_MU[1];
            continue;
        }
        // What is drawn otherwise itself is cut farther out, or left; for anything else that is, what lies near it.
        let mut settled = false;
        for id in &changed {
            if Some(*id) == outside.plan.object && outside.plan.any() {
                // First those joined to a wall that stays: timber's grain and joints lie along the whole of it. The others go.
                if !outside.plan.joined_stay() {
                    outside.plan.stay();
                }
                settled = true;
            } else if let Some(at) = trims.get_mut(id) {
                *at += 1;
                if *at >= MARGINS_MU.len() {
                    trims.remove(id);
                }
                settled = true;
            } else if trims.len() + gone.len() > 0 && map.object(*id).and_then(|o| payload_extent(o.payload())).is_some() {
                // What it is drawn on was cut under it.
                settled |= spare.things.insert(*id);
            }
        }
        if !settled || round + 1 >= MAX_ROUNDS {
            // Something else follows from what went or was cut: a fill that kept off it, a river that ended there. None near is touched.
            let near = grown(map.meta().extent, MARGINS_MU[MARGINS_MU.len() - 1]);
            let had = (gone.len(), trims.len());
            gone.retain(|id| map.object(*id).and_then(|o| payload_extent(o.payload())).is_some_and(|b| !b.intersects(&near)));
            trims.clear();
            outside.plan.stay();
            if round >= MAX_ROUNDS || had == (gone.len(), trims.len()) {
                gone.clear();
            }
        }
    }
    // Of what might have gone, what stays after all.
    let stays: Vec<ObjectId> = outside.goes.keys().filter(|id| !gone.contains(id) && !outside.runs_on.contains_key(id)).copied().collect();
    for id in stays {
        outside.runs_on.insert(id, Beyond { kind: Kind::Under, trim: None });
    }
    outside.goes.retain(|id, _| gone.contains(id));
    let edge = at_the_edge(tx, &map, &outside, &mut left_over)?;
    let left = left(&outside, &trims, edge);
    let plan = Plan {
        of,
        gone: gone.iter().flat_map(|id| with(&outside, *id)).collect::<BTreeSet<_>>().iter().map(|id| id.raw()).collect(),
        trimmed: trims.iter().map(|(id, m)| (id.raw(), u8::try_from(*m).unwrap_or(0))).collect(),
        kept: if trims.is_empty() { Vec::new() } else { zones.iter().map(|z| z.pieces.iter().map(|p| p.map(|c| [c.x, c.y])).collect()).collect() },
        rooms: std::mem::take(&mut outside.plan.rooms),
        walls: std::mem::take(&mut outside.plan.walls),
        put: if gone.is_empty() { Vec::new() } else { puts.iter().map(|(id, layer, at)| (id.raw(), layer.0.raw(), *at)).collect() },
    };
    done(tx, &map, &plan, (&left, outside.held, own))
}

/// `id` and what goes with it.
fn with(outside: &Outside, id: ObjectId) -> impl Iterator<Item = ObjectId> + '_ {
    [id].into_iter().chain(outside.goes.get(&id).into_iter().flatten().copied())
}

/// How many things reach out of the page of `map`, but not past the margin, and are told of by nothing else: those that are seen, by what
/// they store and by all that is drawn of them, and those that are hidden, as they would be drawn. What stands in a fill, along a street
/// or on a wall counts as that, once.
fn at_the_edge(tx: &Tx<'_>, map: &Map, outside: &Outside, left: &mut Left) -> Result<[(Kind, u64); 3], ToolError> {
    let whose = |id: ObjectId| match map.object(id).map(|o| o.payload()) {
        Some(Payload::Instance { area: Some((owner, _)), .. }) if map.object(*owner).is_some() => Some(*owner),
        // Rooms and walls are counted one by one, and a junction is its roads'.
        Some(Payload::WallPlan(_) | Payload::Junction(_) | Payload::Decoration(Decoration::Frame(_))) | None => None,
        Some(_) => Some(id),
    };
    // Where it cannot be drawn, by what it stores alone, and that is said.
    let mut looked = true;
    let mut past = |map: &Map| match past(tx, map, left) {
        Err(ToolError::Cancelled) => Err(ToolError::Cancelled),
        Err(_) => {
            looked = false;
            Ok(BTreeSet::new())
        }
        found => found,
    };
    let mut seen = outside.edge.clone();
    seen.extend(past(map)?.into_iter().filter_map(whose));
    let mut hidden = outside.hidden_edge.clone();
    if !outside.hidden.is_empty() {
        hidden.extend(past(&all_shown(map)?)?.into_iter().filter(|id| outside.hidden.contains(id)).filter_map(whose));
    }
    let told = |id: &ObjectId| outside.goes.contains_key(id) || outside.runs_on.contains_key(id) || outside.held_ids.contains(id);
    let count = |n: usize| n as u64;
    let edge = [
        count(seen.iter().filter(|id| !told(id)).count()) + outside.plan.at_the_edge,
        count(hidden.iter().filter(|id| !told(id) && !seen.contains(id)).count()) + outside.plan.hidden_edge,
    ];
    Ok([(Kind::Edge, edge[0]), (Kind::HiddenEdge, edge[1]), (Kind::Unlooked, u64::from(!looked))])
}

/// The objects of which `map` draws something past its page and no farther than the margin.
fn past(tx: &Tx<'_>, map: &Map, left: &mut Left) -> Result<BTreeSet<ObjectId>, ToolError> {
    let page = map.meta().extent;
    listed(tx, map, grown(page, MARGINS_MU[0]), left, |list, work| page::past(list, page, work))
}

/// `map` with every layer shown, and none seen through wholly: a copy to be looked at, so locks are no matter in it.
fn all_shown(map: &Map) -> Result<Map, ToolError> {
    let mut out = map.clone();
    let failed = |e| ToolError::from_explain(&e);
    let cores = map.layers().iter().map(|c| (LayerTarget::Core(c.kind), c.visible, c.locked));
    let nodes = map.layers().iter().flat_map(|c| &c.nodes);
    for (target, visible, locked) in cores.chain(nodes.clone().map(|n| (LayerTarget::Node(n.id), n.visible, n.locked))) {
        if !visible {
            out = out.with_visible(target, true).map_err(failed)?;
        }
        if locked {
            out = out.with_locked(target, false).map_err(failed)?;
        }
    }
    for node in nodes.filter(|n| n.opacity == 0) {
        out = out.with_node_opacity(node.id, 100).map_err(failed)?;
    }
    Ok(out)
}

/// What runs on from the map and is not trimmed, by kind, and how many things reach a little way out, seen and hidden.
fn left(outside: &Outside, trims: &BTreeMap<ObjectId, usize>, edge: [(Kind, u64); 3]) -> Vec<(Kind, u64)> {
    let mut by: BTreeMap<Kind, u64> = BTreeMap::new();
    for (_, b) in outside.runs_on.iter().filter(|(id, _)| !trims.contains_key(id)) {
        *by.entry(b.kind).or_default() += 1;
    }
    let plan = [(Kind::Room, outside.plan.rooms_on), (Kind::Wall, outside.plan.walls_on)];
    for (kind, n) in plan.into_iter().chain(edge).filter(|(_, n)| *n > 0) {
        *by.entry(kind).or_default() += n;
    }
    by.into_iter().collect()
}

/// Does `plan` on `map`, and says it.
fn done(tx: &mut Tx<'_>, map: &Map, plan: &Plan, (left, held, own): (&[(Kind, u64)], u64, bool)) -> Result<Outcome, ToolError> {
    let id = |raw: u64| crate::object::id(raw);
    let gone: BTreeSet<ObjectId> = plan.gone.iter().map(|&raw| id(raw)).collect::<Result<_, _>>()?;
    let trims = plan.trimmed.iter().map(|&(raw, m)| Ok((id(raw)?, usize::from(m)))).collect::<Result<BTreeMap<_, _>, ToolError>>()?;
    for id in gone.iter().chain(trims.keys()) {
        crate::symbol::check_unlocked(map, *id)?;
    }
    let mut patches = removals(map, &gone);
    let puts = plan.put.iter().map(|&(raw, at, index)| Ok((id(raw)?, fantasymapcraft_doc::LayerId(id(at)?), index))).collect::<Result<Vec<_>, ToolError>>()?;
    patches.extend(order::patches(map, &puts));
    if plan.rooms.len() + plan.walls.len() > 0 {
        patches.push(crate::rooms::without(map, &plan.rooms, &plan.walls)?);
    }
    crate::object::deletion_fits(&patches, tx.edit_limit())?;
    let zones = MARGINS_MU
        .iter()
        .zip(&plan.kept)
        .map(|(&mu, rects)| Zone::of(map, mu, rects.iter().map(|p| p.map(|[x, y]| GridPoint::new(x, y))).collect()))
        .collect::<Result<Vec<_>, _>>()?;
    for (id, margin) in &trims {
        let entry = tx.allocate()?;
        if let Some(patch) = trimmed(map, *id, zones.get(*margin), entry)? {
            patches.push(patch);
        }
    }
    crate::object::deletion_fits(&patches, tx.edit_limit())?;
    let (gone_n, trimmed_n) = (counted(map, &gone) + (plan.rooms.len() + plan.walls.len()) as u64, trims.len() as u64);
    for patch in patches {
        tx.apply(patch)?;
    }
    crate::object::history_fits(map, tx.map()?, tx.edit_limit())?;
    let by: serde_json::Map<String, Value> = left.iter().map(|(k, n)| (k.key().to_owned(), json!(n))).collect();
    let mut outcome = Outcome::value(json!({ "gone": gone_n, "trimmed": trimmed_n, "left": by, "held": held }));
    if own {
        outcome.value["plan"] = json!(plan);
    }
    if gone_n + trimmed_n == 0 {
        let some = !stays(&outcome.value).is_empty();
        outcome.notices.push(Message::new(if some { "Nothing to take away." } else { "Nothing lies outside the map." }));
    }
    if gone_n > 0 {
        outcome.notices.push(Message::plural("{n} thing wholly outside the map went.", "{n} things wholly outside the map went.", gone_n));
    }
    if trimmed_n > 0 {
        outcome.notices.push(Message::plural("{n} was trimmed a little way outside the map.", "{n} were trimmed a little way outside the map.", trimmed_n));
    }
    outcome.notices.extend(stays(&outcome.value));
    Ok(outcome)
}

/// What a crop leaves out there, of its result `value`: by kind, as a person is told.
pub fn stays(value: &Value) -> Vec<Message> {
    let some = |n: &Value| n.as_u64().filter(|n| *n > 0);
    let mut out: Vec<Message> = Kind::ALL.into_iter().filter_map(|k| some(&value["left"][k.key()]).map(|n| k.told(n))).collect();
    out.extend(
        some(&value["held"]).map(|n| {
            Message::plural("{n} thing outside the map is locked or hidden and stays.", "{n} things outside the map are locked or hidden and stay.", n)
        }),
    );
    out
}

/// Whether object `id` of `map` surely lies wholly outside its page, by what it stores alone: something just put or moved there is not
/// seen. What is drawn round a point, a symbol or a name, is taken for as large as any is.
pub fn lies_outside(map: &Map, id: ObjectId) -> bool {
    let Some(payload) = map.object(id).map(|o| o.payload()) else { return false };
    let room = match payload {
        Payload::Instance { .. } | Payload::Label(_) | Payload::Decoration(_) => SYMBOL_ROOM_MU,
        _ => LINE_ROOM_MU,
    };
    payload_extent(payload).is_some_and(|b| !b.intersects(&grown(map.meta().extent, room)))
}

/// Whether an edit of result `value` drew a battle map's walls, all of them outside the page of `map`.
pub fn drew_outside(map: &Map, value: &Value) -> bool {
    crate::rooms::drew_outside(map, value, grown(map.meta().extent, LINE_ROOM_MU))
}

/// How many things a person would count among `gone`: a fill is one, with its symbols, and a junction none.
fn counted(map: &Map, gone: &BTreeSet<ObjectId>) -> u64 {
    let part = |o: &Object| match o.payload() {
        Payload::Junction(_) => true,
        Payload::Instance { area: Some((owner, _)), .. } => gone.contains(owner),
        _ => false,
    };
    gone.iter().filter_map(|id| map.object(*id)).filter(|o| !part(o)).count() as u64
}

/// The patches that take `gone` away: what names another first.
fn removals(map: &Map, gone: &BTreeSet<ObjectId>) -> Vec<Patch> {
    let rank = |id: &ObjectId| match map.object(*id).map(|o| o.payload()) {
        Some(Payload::Instance { .. }) => 0,
        Some(Payload::Junction(_)) => 2,
        _ => 1,
    };
    let mut ids: Vec<ObjectId> = gone.iter().copied().collect();
    ids.sort_by_key(|id| (rank(id), *id));
    ids.into_iter().map(|id| Patch::ObjectRemove { id }).collect()
}

/// Why something is not trimmed.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Uncut {
    /// Nothing of it lies beyond what is kept.
    Nothing,
    /// It cannot be.
    Not,
}

/// The map as `gone`, what goes with it included, and `trims` would leave it, with what follows from them, and those of `trims` that are not cut.
fn tried(
    tx: &Tx<'_>,
    map: &Map,
    gone: &BTreeSet<ObjectId>,
    trims: &BTreeMap<ObjectId, usize>,
    (zones, outside, puts): (&[Zone], &Outside, &[order::Put]),
) -> Result<(Map, Vec<(ObjectId, Uncut)>), ToolError> {
    let mut s = Scratch::new(map, tx.cancel(), tx.packs());
    s.apply_all(removals(map, gone))?;
    s.apply_all(order::patches(map, puts))?;
    if outside.plan.any() {
        s.apply(crate::rooms::without(map, &outside.plan.rooms, &outside.plan.walls)?)?;
    }
    let mut whole = Vec::new();
    for (id, margin) in trims {
        if tx.cancel().is_cancelled() {
            return Err(ToolError::Cancelled);
        }
        let entry = s.allocate()?;
        match trimmed(map, *id, zones.get(*margin), entry) {
            Ok(Some(patch)) => s.apply(patch)?,
            Ok(None) => whole.push((*id, if zones.first().is_some_and(|z| crosses(map, *id, z)) { Uncut::Not } else { Uncut::Nothing })),
            Err(ToolError::Failed(_)) => whole.push((*id, Uncut::Not)),
            Err(e) => return Err(e),
        }
    }
    Ok((s.settled(tx, map)?, whole))
}

/// The page as `map` draws it.
fn drawn(tx: &Tx<'_>, map: &Map, left: &mut Left) -> Result<Page, ToolError> {
    let page = map.meta().extent;
    listed(tx, map, page, left, |list, work| Page::of(list, page, work))
}

/// What `read` makes of the drawing of `map` in `area`.
fn listed<T>(
    tx: &Tx<'_>,
    map: &Map,
    area: GridRect,
    left: &mut Left,
    read: impl FnOnce(&DisplayList, &mut Work<'_>) -> Result<T, DeriveError>,
) -> Result<T, ToolError> {
    let mut work = left.work(tx)?;
    let pinned = pinned_packs(map);
    let view = View { id: tx.view(), map, packs: tx.packs(), fonts: tx.fonts().map_err(|e| ToolError::from_explain(&e))?, workers: &InOrder };
    let brushes = Brushes::whole(tx.packs(), &pinned);
    let built = build_painted_list(view, tx.look()?, &brushes, Lod::FULL, area, &Partition::none(), &mut work);
    let found = built.and_then(|built| read(&built.list, &mut work));
    // What a drawing took that was not finished is gone too.
    left.took(&work);
    found.map_err(stopped)
}

/// What stands in a fill, along a street or on a wall.
struct Part {
    id: ObjectId,
    clear: bool,
    /// Locked or hidden.
    held: bool,
    /// Why how large it is is not known.
    why: Option<Kind>,
}

/// What of `map` lies beyond its page.
fn found(tx: &Tx<'_>, map: &Map) -> Result<Outside, ToolError> {
    let page = map.meta().extent;
    let near = grown(page, MARGINS_MU[0]);
    let nodes = || map.layers().iter().flat_map(|core| core.nodes.iter().map(move |node| (core, node)));
    let objects = || nodes().flat_map(|(core, node)| node.objects().iter().filter_map(move |id| Some((core, node, map.object(*id)?))));
    let boxes = Boxes::in_room(tx, map, objects().map(|(core, _, o)| (core.kind, o)), Some(ROOM_BYTES))?;
    let pinned = pinned_packs(map);
    let brushes = Brushes::whole(tx.packs(), &pinned);
    // Whose drawing is not known here: what stands for it says nothing of how large it is.
    let unsure = |o: &Object| {
        if boxes.unknown(o.id()).is_some() {
            return Some(Kind::Unmeasured);
        }
        let lacks = match o.payload() {
            Payload::Instance { placement, .. } if placement.tombstone => false,
            Payload::Instance { .. } | Payload::Label(_) | Payload::Decoration(_) => boxes.is_stand_in(o.id()) || boxes.bounds(map, o).is_none(),
            Payload::Painted { painted, .. } => {
                painted.entries.iter().any(|e| matches!(e.content(), EntryContent::Ribbon(r) if brushes.recipe(&r.brush).is_err()))
            }
            _ => false,
        };
        lacks.then_some(Kind::Lacking)
    };
    let mut out = Outside {
        goes: BTreeMap::new(),
        runs_on: BTreeMap::new(),
        plan: crate::rooms::beyond(map, near),
        held: 0,
        held_ids: BTreeSet::new(),
        edge: BTreeSet::new(),
        hidden_edge: BTreeSet::new(),
        hidden: BTreeSet::new(),
    };
    if out.plan.held {
        out.held += (out.plan.rooms.len() + out.plan.walls.len()) as u64 + out.plan.rooms_on + out.plan.walls_on;
    }
    if out.plan.held {
        out.plan = out.plan.edge_alone();
    }
    let past_the_edge = |b: GridRect| !(page.contains(b.min()) && page.contains(b.max()));
    // What stands in a fill, along a street or on a wall goes with that, and only if none of it is on the page.
    let mut parts: BTreeMap<ObjectId, Vec<Part>> = BTreeMap::new();
    for (core, node, o) in objects() {
        let id = o.id();
        let kind = Kind::of(core.kind, o.payload());
        let locked = o.locked() || core.is_locked(node.id);
        let hidden = !crate::interact::select::shown(core, node) || matches!(o.payload(), Payload::FillArea(f) if f.hidden);
        let stored = payload_extent(o.payload());
        if hidden {
            out.hidden.insert(id);
        }
        let (clear, trims) = match o.payload() {
            Payload::Decoration(Decoration::Frame(_)) => continue,
            Payload::Instance { area: Some((owner, _)), .. } if map.object(*owner).is_some() => {
                let at = boxes.bounds(map, o).or(stored);
                let why = if hidden { None } else { unsure(o) };
                parts.entry(*owner).or_default().push(Part { id, clear: at.is_none_or(|b| clear(b, page)), held: locked || hidden, why });
                continue;
            }
            Payload::Instance { .. } | Payload::Label(_) | Payload::Decoration(_) => match boxes.bounds(map, o).or(stored) {
                Some(b) if clear(b, page) => ((b, true), false),
                b => {
                    if b.is_some_and(past_the_edge) {
                        if hidden { &mut out.hidden_edge } else { &mut out.edge }.insert(id);
                    }
                    continue;
                }
            },
            Payload::Line(line) => {
                let Some(b) = stored else { continue };
                let b = grown(b, LINE_ROOM_MU + width_of(line));
                ((b, !b.intersects(&page)), false)
            }
            Payload::Junction(_) => continue,
            Payload::Painted { kind: PaintedKind::Region, .. } | Payload::Realm(_) | Payload::Biome(_) | Payload::Surface(_) => {
                let Some(b) = stored else { continue };
                ((b, !b.intersects(&near)), true)
            }
            _ => {
                let Some(b) = stored else { continue };
                ((b, !b.intersects(&near)), false)
            }
        };
        let (bounds, clear) = clear;
        let inside = near.contains(bounds.min()) && near.contains(bounds.max());
        if !clear && inside {
            if stored.is_some_and(past_the_edge) {
                if hidden { &mut out.hidden_edge } else { &mut out.edge }.insert(id);
            }
            continue;
        }
        if locked || hidden {
            out.held += 1;
            out.held_ids.insert(id);
            continue;
        }
        if let Some(kind) = unsure(o) {
            out.runs_on.insert(id, Beyond { kind, trim: None });
            continue;
        }
        if clear {
            out.goes.insert(id, Vec::new());
        } else {
            out.runs_on.insert(id, Beyond { kind, trim: trims.then_some(0) });
        }
    }
    for (owner, parts) in parts {
        let Some(with) = out.goes.get_mut(&owner) else { continue };
        if parts.iter().all(|p| p.clear && !p.held && p.why.is_none()) {
            with.extend(parts.iter().map(|p| p.id));
            continue;
        }
        out.goes.remove(&owner);
        if parts.iter().any(|p| p.held) {
            // Taken away with it, what is hidden would go unseen.
            out.held += 1;
            out.held_ids.insert(owner);
        } else if let Some(o) = map.object(owner) {
            let core = fantasymapcraft_engine::tx::core_of_object(map, owner).unwrap_or(CoreKind::WorldLand);
            let kind = parts.iter().find_map(|p| p.why).unwrap_or_else(|| Kind::of(core, o.payload()));
            out.runs_on.insert(owner, Beyond { kind, trim: None });
        }
    }
    with_what_they_meet(map, &mut out);
    Ok(out)
}

/// Whether what is drawn in `b` lies clear of `page`, as far as it is large.
fn clear(b: GridRect, page: GridRect) -> bool {
    let (w, h) = (b.max().x - b.min().x, b.max().y - b.min().y);
    let far = |p: GridPoint, by: i64| GridPoint::new(p.x.saturating_add(by * w), p.y.saturating_add(by * h));
    !GridRect::new(far(b.min(), -1), far(b.max(), 1)).intersects(&page)
}

/// How wide `line` is drawn, in map units.
fn width_of(line: &fantasymapcraft_doc::Line) -> f64 {
    match &line.shape {
        LineShape::River { preset, .. } => preset.mouth_width_mu + preset.amplitude_mu + preset.bank_mu.unwrap_or(0.0),
        LineShape::Route { style, .. } => style.casing_mu.max(style.fill_mu).max(style.dash.map_or(0.0, |d| d.width_mu)),
    }
}

/// Lines that meet go together or stay together, and the junctions of those that go go with them.
fn with_what_they_meet(map: &Map, out: &mut Outside) {
    let lines: Vec<(ObjectId, Vec<ObjectId>)> = map
        .objects()
        .iter()
        .filter_map(|o| match o.payload() {
            Payload::Line(l) => {
                let mut meets: Vec<ObjectId> = l.junctions.iter().map(|j| j.node).collect();
                meets.extend(l.ends.iter().filter_map(LineEnd::object));
                (!meets.is_empty()).then(|| (o.id(), meets))
            }
            _ => None,
        })
        .collect();
    let is_line = |id: &ObjectId| matches!(map.object(*id).map(|o| o.payload()), Some(Payload::Line(_) | Payload::Junction(_)));
    // What is met by a line that stays stays, until none is left to find.
    let mut held: BTreeSet<ObjectId> = BTreeSet::new();
    loop {
        let before = held.len();
        for (id, meets) in &lines {
            let goes = out.goes.contains_key(id) && !held.contains(id);
            if !goes {
                held.extend(meets.iter().copied());
            }
            if goes
                && meets.iter().any(|m| {
                    is_line(m) && (held.contains(m) || (!out.goes.contains_key(m) && matches!(map.object(*m).map(|o| o.payload()), Some(Payload::Line(_)))))
                })
            {
                held.insert(*id);
            }
        }
        if held.len() == before {
            break;
        }
    }
    for id in held {
        if out.goes.remove(&id).is_some()
            && let Some(o) = map.object(id)
        {
            let core = fantasymapcraft_engine::tx::core_of_object(map, id).unwrap_or(CoreKind::WorldPlaces);
            out.runs_on.insert(id, Beyond { kind: Kind::of(core, o.payload()), trim: None });
        }
    }
    for (id, meets) in lines {
        if let Some(with) = out.goes.get_mut(&id) {
            with.extend(meets.into_iter().filter(|m| matches!(map.object(*m).map(|o| o.payload()), Some(Payload::Junction(_)))));
        }
    }
}

/// One piece of what is kept, by its corners, all pieces round the same way.
type Piece = [GridPoint; 4];

/// What is kept of everything that is trimmed at one margin: the page with the margin round it, round every edge of an area that comes near
/// the page as far as it has to be kept, and what is spared.
struct Zone {
    /// The page with its margin: what lies in it is not looked at.
    round: GridRect,
    /// How near the page an edge that comes there is not cut.
    near: GridRect,
    pieces: Vec<Piece>,
    area: MultiPolygon,
}

impl Zone {
    /// That of the margin `mu`, of `pieces`.
    fn of(map: &Map, mu: f64, pieces: Vec<Piece>) -> Result<Zone, ToolError> {
        let (page, limits) = (map.meta().extent, map.meta().limits);
        let limit = limits.max_extent_quanta();
        let on = |v: i64| v.clamp(-limit, limit);
        let rings: Vec<_> = pieces.iter().map(|p| p.map(|c| GridPoint::new(on(c.x), on(c.y)))).collect();
        let area = MultiPolygon::from_loops(&rings, &limits, &BooleanBudget::default()).map_err(|e| ToolError::from_explain(&e))?;
        Ok(Zone { round: grown(page, mu), near: grown(page, mu * NEAR), pieces, area })
    }
}

fn box_of(r: GridRect) -> Piece {
    let (lo, hi) = (r.min(), r.max());
    [lo, GridPoint::new(hi.x, lo.y), hi, GridPoint::new(lo.x, hi.y)]
}

/// The band `beside` map units to either side of the edge `a → b`, and past its ends.
fn band(a: GridPoint, b: GridPoint, beside: f64) -> Piece {
    let wide = (b.x - a.x).abs() >= (b.y - a.y).abs();
    let turn = |p: GridPoint| if wide { [p.x as f64, p.y as f64] } else { [p.y as f64, p.x as f64] };
    let (p, q) = (turn(a), turn(b));
    let (p, q) = if p[0] <= q[0] { (p, q) } else { (q, p) };
    let slope = if q[0] > p[0] { (q[1] - p[1]) / (q[0] - p[0]) } else { 0.0 };
    let by = beside * fantasymapcraft_base::QUANTA_PER_MU as f64;
    let at = |u: f64, v: f64| {
        let (u, v) = (u.round() as i64, v.round() as i64);
        if wide { GridPoint::new(u, v) } else { GridPoint::new(v, u) }
    };
    let (from, to) = ([p[0] - by, p[1] - slope * by], [q[0] + by, q[1] + slope * by]);
    let [k, l, m, n] = [at(from[0], from[1] - by), at(to[0], to[1] - by), at(to[0], to[1] + by), at(from[0], from[1] + by)];
    // Turned, it would go round the other way.
    if wide { [k, l, m, n] } else { [k, n, m, l] }
}

/// What is not cut.
struct Spare {
    /// Those round which nothing is.
    things: BTreeSet<ObjectId>,
    /// How much beside a long edge is not either, in map units ([`BESIDE_MU`]).
    beside: f64,
}

/// The zones of [`MARGINS_MU`], nothing cut round what `spare` names. Refused where more edges come near the page than one looks after.
///
/// **A long edge** that comes near the page is kept to its far end, with a hair's breadth beside it. Cut anywhere, it would be drawn
/// otherwise all along: a rough coast is drawn from its last rough point straight to the edge's far end, its samples and those of what lies
/// near it are laid out anew, and what is drawn beside it, a border or a ripple, has its corners rounded to the grid elsewhere. At the
/// largest export that shows.
fn all_zones(map: &Map, spare: &Spare) -> Result<Vec<Zone>, ToolError> {
    let page = map.meta().extent;
    MARGINS_MU
        .iter()
        .map(|&mu| {
            let (round, near) = (grown(page, mu), grown(page, mu * NEAR));
            let mut pieces = vec![box_of(round)];
            for o in map.objects().iter() {
                if spare.things.contains(&o.id()) {
                    pieces.extend(payload_extent(o.payload()).map(|b| box_of(grown(b, LINE_ROOM_MU))));
                    continue;
                }
                each_edge(o.payload(), &mut |a: GridPoint, b: GridPoint| {
                    if long(a, b, round, near) {
                        pieces.push(band(a, b, spare.beside));
                    }
                });
                if pieces.len() > MAX_SPARED {
                    return Err(ToolError::Failed(Message::new("Too many long edges cross the map's edge to trim round them.")));
                }
            }
            Zone::of(map, mu, pieces)
        })
        .collect()
}

/// Whether an edge comes near the page (`near`) and runs on out of what is kept round it (`round`).
fn long(a: GridPoint, b: GridPoint, round: GridRect, near: GridRect) -> bool {
    !(round.contains(a) && round.contains(b)) && page::meets(a, b, near)
}

/// Each edge of an area that may be trimmed.
fn each_edge(payload: &Payload, look: &mut dyn FnMut(GridPoint, GridPoint)) {
    match payload {
        Payload::Painted { kind: PaintedKind::Region, painted } => painted.outline.rings().flat_map(|r| r.edges()).for_each(|(a, b)| look(a, b)),
        Payload::Realm(r) => r.intent.rings().flat_map(|r| r.edges()).for_each(|(a, b)| look(a, b)),
        Payload::Biome(b) => b.area.rings().flat_map(|r| r.edges()).for_each(|(a, b)| look(a, b)),
        Payload::Surface(s) => s.area.rings().flat_map(|r| r.edges()).for_each(|(a, b)| look(a, b)),
        _ => {}
    }
}

/// Whether object `id` runs on out of `zone` along an edge that comes near the page: what else lies out there was cut before.
fn crosses(map: &Map, id: ObjectId, zone: &Zone) -> bool {
    let mut any = false;
    if let Some(o) = map.object(id) {
        each_edge(o.payload(), &mut |a, b| any |= long(a, b, zone.round, zone.near));
    }
    any
}

/// The patch that trims object `id` to `zone`, with `entry` the id of what it takes away of land; `None` where nothing of it lies beyond.
fn trimmed(map: &Map, id: ObjectId, zone: Option<&Zone>, entry: ObjectId) -> Result<Option<Patch>, ToolError> {
    let (Some(o), Some(zone)) = (map.object(id), zone) else { return Ok(None) };
    let limits = map.meta().limits;
    let cut = |a: &MultiPolygon, b: &MultiPolygon, op: BoolOp| boolean(a, b, op, &limits, &BooleanBudget::default()).map_err(|e| ToolError::from_explain(&e));
    let beyond = |b: Option<GridRect>| b.filter(|b| !(zone.round.contains(b.min()) && zone.round.contains(b.max())));
    let within = |area: &MultiPolygon| -> Result<Option<MultiPolygon>, ToolError> {
        if beyond(area.bounds()).is_none() {
            return Ok(None);
        }
        cut(area, &zone.area, BoolOp::Intersection).map(|a| (!a.is_empty() && a != *area).then_some(a))
    };
    let mut content = o.content().clone();
    match &mut content.payload {
        Payload::Painted { kind: PaintedKind::Region, painted } => {
            let Some(bounds) = beyond(painted.outline.bounds()) else { return Ok(None) };
            if u64::try_from(painted.entries.len()).is_ok_and(|n| n >= fantasymapcraft_brush_model::painted::MAX_ENTRIES) {
                return Err(ToolError::Failed(Message::new("It has as many strokes as it can hold.")));
            }
            let all = grown(bounds, 8.0);
            let round = [all.min(), GridPoint::new(all.max().x, all.min().y), all.max(), GridPoint::new(all.min().x, all.max().y)];
            let round = MultiPolygon::from_loops(&[round], &limits, &BooleanBudget::default()).map_err(|e| ToolError::from_explain(&e))?;
            let body = cut(&round, &zone.area, BoolOp::Difference)?;
            if body.is_empty() {
                return Ok(None);
            }
            let brush = BrushRef { id: BrushId::new(FILL_BRUSH).map_err(|e| ToolError::from_explain(&e))?, version: FILL_BRUSH_VERSION };
            let away = Entry::polygon(PolygonEntry { id: entry, brush, seed: Seed(0), mode: Mode::Remove, body, tips: None })
                .map_err(|e| ToolError::from_explain(&e))?;
            let outline = apply_entry(&painted.outline, &away, None, Mu(map.meta().min_feature_mu), &limits)?.outline;
            // Cut along what was cut before, it would only change whose that edge is.
            if outline.vertex_count() == 0 || outline.to_region() == painted.outline.to_region() {
                return Ok(None);
            }
            let entries = painted.entries.iter().cloned().chain([away]).collect();
            return crate::world::region_patch(map, id, Painted { base: painted.base.clone(), entries, outline }).map(Some);
        }
        Payload::Realm(r) => match within(&r.intent)? {
            Some(a) => r.intent = a,
            None => return Ok(None),
        },
        Payload::Biome(b) => match within(&b.area)? {
            Some(a) => b.area = a,
            None => return Ok(None),
        },
        Payload::Surface(s) => match within(&s.area)? {
            Some(a) => s.area = a,
            None => return Ok(None),
        },
        _ => return Ok(None),
    }
    Ok(Some(Patch::ObjectReplace { id, content }))
}

impl Scratch {
    /// The map as the edit staged leaves it, with what follows from it: the fills' and houses' step, run as the commit runs it.
    fn settled(self, tx: &Tx<'_>, before: &Map) -> Result<Map, ToolError> {
        let (map, patches, next) = self.parts();
        let input = StepInput {
            before,
            after: &map,
            primary: &patches,
            tool: tx.tool(),
            ids: IdBlock { next, end: next.saturating_add(fantasymapcraft_engine::DEPENDENT_IDS) },
            limit: tx.edit_limit(),
            packs: tx.packs(),
            cancel: tx.cancel(),
            allowance: fantasymapcraft_engine::dependents::WORK_ALLOWANCE,
        };
        let mut generations = fantasymapcraft_doc::Generations::default();
        let Some(step) = fantasymapcraft_engine::dependents::run(&*crate::houses::adapt::dependents(), input, &mut generations)? else { return Ok(map) };
        let mut s = Scratch::new(&map, tx.cancel(), tx.packs());
        s.apply_all(step.patches)?;
        Ok(s.parts().0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use fantasymapcraft_base::QUANTA_PER_MU;

    fn at(x: i64, y: i64) -> GridPoint {
        GridPoint::new(x * QUANTA_PER_MU, y * QUANTA_PER_MU)
    }

    /// Where the edge cannot be drawn to be looked at, for want of memory or work, the crop is not refused: it says so, and never that nothing
    /// lies outside.
    #[test]
    fn an_edge_that_could_not_be_looked_at_is_said() {
        use fantasymapcraft_doc::MapKind;
        use fantasymapcraft_engine::Session;
        let look = crate::packs::host_look(MapKind::World).unwrap();
        let (mut s, r) = (Session::new().with_look(look).with_packs(crate::packs::host_packs().unwrap()), crate::registry().unwrap());
        let mut run = |tool: &str, p: Value| {
            let (cancel, authority) = (fantasymapcraft_derive::CancelToken::new(), Authority::without_files(Caller::Mcp));
            r.invoke(&mut s, tool, p, &authority, &cancel, &fantasymapcraft_derive::NoProgress).unwrap()
        };
        run("map.new", json!({"kind":"world","half_extent_mu":512}));
        // Its steps on the map, its edge beyond.
        run("route.draw", json!({"class":"road","steps":[[-200, 510], [200, 510]],"width":10}));
        let mut said = |steps: u64| {
            STEPS.with(|s| s.set(steps));
            let out = run("map.crop", json!({}));
            (out.value["left"].clone(), out.notices.iter().map(Message::english).collect::<Vec<_>>().join(" "))
        };
        let (left, words) = said(DRAW_STEPS);
        assert!(left["at_the_edge"] == 1 && left.get("edge_not_looked_at").is_none(), "{left} {words}");
        let (left, words) = said(8);
        assert!(left["edge_not_looked_at"] == 1 && words.contains("could not be looked at") && !words.contains("Nothing lies outside"), "{left} {words}");
    }

    /// An edge that passes a corner of the page by is not taken to meet it, though its box does.
    #[test]
    fn an_edge_meets_the_page_only_where_it_comes_on_it() {
        let page = GridRect::new(at(0, 0), at(100, 100));
        for (a, b, on) in [
            (at(-50, 50), at(50, 50), true),
            (at(-50, 20), at(20, -50), false),
            (at(-10, 20), at(20, -10), true),
            (at(-50, -50), at(150, 150), true),
            (at(110, 0), at(110, 100), false),
            (at(20, 20), at(30, 30), true),
        ] {
            assert_eq!(page::meets(a, b, page), on, "{a:?} to {b:?}");
            assert_eq!(page::meets(b, a, page), on, "and back");
        }
    }
}
