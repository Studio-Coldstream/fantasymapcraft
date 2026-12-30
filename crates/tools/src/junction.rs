//! Road networks (R5 LI5a; D110, D112; the road-networks design note v2, §2–§5): junctions, the
//! one routine that keeps the network invariant, snapping, and the `junction.*` commands.
//!
//! **Settle** ([`settle`], note §3). Every command that can join, detach or delete roads builds a
//! [`Plan`] of the objects it inserts, replaces and removes, and hands it here: `route.draw`,
//! `route.edit`, `object.delete` (when it deletes a road or a junction) and `junction.move`,
//! `junction.join` and `junction.dissolve`. Settle works out the final state of every object it
//! touches: a junction left with fewer than two steps is removed and the tag still naming it is
//! dropped; a junction removed drops every tag to it; deleting a road never moves another. Then it
//! checks every final route (`crate::line::checked`: `MAX_LINE_STEPS`, steps on one point, folds,
//! `lines`' budget), every lock (D54: a clean-up that needs a locked object refuses the whole
//! command, naming it), and the network invariant N on the map as it would be (`doc`'s
//! `Map::check_network`, on a scratch copy). **Only then does it stage**, so any refusal changes
//! nothing.
//!
//! **Membership is map-wide** ([`Net`], note §3): who meets at a junction is a scan of every route
//! in every road layer, hidden and locked ones included, charged as work ([`MAX_NETWORK_WORK`]).
//! Every network command declares it reads every road layer and every object in them
//! ([`network_keys`]), so the sequencer recomputes a later network edit whenever an earlier one
//! changes anything there.
//!
//! **Snapping** ([`find`], note §4). An end joins only within reach: the larger of the target's
//! widest band's half-width and the caller's `reach` (map units, at most [`MAX_SNAP_MU`]; the
//! journal keeps map units, so a replay joins what the drawing did). Candidates are in the map
//! kind's road layer; never rivers, never the road being drawn or edited. A snap skips hidden
//! roads and junctions, locked roads (but not their junctions: joining an existing junction edits
//! no other object), and any target whose join would break settle's cheap checks (arms past
//! `MAX_ARMS`, a junction the road already meets elsewhere, the end landing on its neighbour or
//! turning straight back, a segment of a road already at `MAX_LINE_STEPS`); an explicit target in
//! that state is refused by name. **The order is total**: candidate kind (an existing junction,
//! an end step, an interior step, a point inside a segment), then the squared distance in quanta,
//! then the junction's or road's id, then the step or segment index. Projections are exact and
//! rounded half to even (`lines::junction`); a projection that rounds onto a step is that step,
//! and a step already tagged is offered as its junction. So the same input joins the same target
//! whatever order the roads were drawn in. A road's curve is worked out only for the segments whose
//! controls come within reach, each charged before it is built ([`spans_near`], #449).
//!
//! **A T** inserts one step into the through road at the projection. A straight road's drawing is
//! unchanged up to rounding, and only that segment's dashes are laid again. A smooth road's curve
//! passes through the new step, which lies on it, but bends a little differently beside it: from
//! the step before the segment to the one after it, by a small part of the segment's length
//! (`lines`' `curve` module says how much; a road stores only its steps, so the old curve cannot be
//! kept exactly). **An X** joins only through
//! `junction.join`, at a junction or step already there or where the two roads cross.
//!
//! **Status** (moved from the card). R5 LI5a: road networks (junctions, settle, snapping by
//! explicit `reach` in map units, `junction.*`); junctions are not drawn (LI5b joins them clean
//! across layers); the road tool's snapping and handles are the editor's.

use std::collections::{BTreeMap, BTreeSet};

use fantasymapcraft_base::{Message, ObjectId, QUANTA_PER_MU, canon};
use fantasymapcraft_doc::junction::{MAX_ARMS, arms};
use fantasymapcraft_doc::line::MAX_LINE_STEPS;
use fantasymapcraft_doc::{Bookkeeping, CoreKind, CoreLayer, Junction, LayerId, LayerNode, Line, LineShape, Map, ObjectContent, Payload, StepJunction};
use fantasymapcraft_engine::tool::{Area, Effects, ModeSet, Outcome, ParamLimits, ParamType, Params, Status, ToolSpec, parse_params};
use fantasymapcraft_engine::{Authority, Key, Keys, ReadWriteSet, ToolError, Tx};
use fantasymapcraft_format::Patch;
use fantasymapcraft_geom::GridPoint;
use fantasymapcraft_lines::junction::{crossing, d2, project};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::line::{Point, Side, check_point, checked, failed, grid, lit};
use crate::object::id;

/// The widest reach a caller may give, in map units.
pub const MAX_SNAP_MU: f64 = 1000.0;
/// The most objects, junction tags and steps one network command examines.
pub const MAX_NETWORK_WORK: u64 = 1 << 24;

const Q: f64 = QUANTA_PER_MU as f64;

pub const SPECS: &[ToolSpec] = &[
    ToolSpec {
        id: "junction.dissolve",
        title: "Dissolve junction",
        summary: "Removes a road junction: the roads that met there stay where they are, no longer joined.",
        beginner: "Unjoin the roads at a junction.",
        area: Area::Junction,
        modes: ModeSet::WORLD.union(ModeSet::CITY),
        effects: Effects::EDITS,
        params: Params::of::<Dissolve>(),
        limits: ParamLimits::SMALL,
        status: Status::Ready,
        deps: dissolve_deps,
        run: dissolve,
    },
    ToolSpec {
        id: "junction.find",
        title: "Find junction",
        summary: "Shows the junction, road step or point on a road that a road end at this point would join.",
        beginner: "See what a road drawn to here would join.",
        area: Area::Junction,
        modes: ModeSet::WORLD.union(ModeSet::CITY),
        effects: Effects::READ_ONLY,
        params: Params::of::<Find>(),
        limits: ParamLimits::SMALL,
        status: Status::Ready,
        deps: find_deps,
        run: find_run,
    },
    ToolSpec {
        id: "junction.join",
        title: "Join roads",
        summary: "Joins two roads where they cross or meet near a point, at a junction or step already there or a new junction.",
        beginner: "Join two crossing roads into a crossroads.",
        area: Area::Junction,
        modes: ModeSet::WORLD.union(ModeSet::CITY),
        effects: Effects::EDITS,
        params: Params::of::<JoinRoads>(),
        limits: ParamLimits::SMALL,
        status: Status::Ready,
        deps: join_deps,
        run: join,
    },
    ToolSpec {
        id: "junction.move",
        title: "Move junction",
        summary: "Moves a road junction and every road step that meets there, in one undo step.",
        beginner: "Move a crossroads with its roads.",
        area: Area::Junction,
        modes: ModeSet::WORLD.union(ModeSet::CITY),
        effects: Effects::EDITS,
        params: Params::of::<MoveJunction>(),
        limits: ParamLimits::SMALL,
        status: Status::Ready,
        deps: move_deps,
        run: move_run,
    },
];

// ---- parameters ---------------------------------------------------------------------------------

// The refusal below names the cap.
const _: () = assert!(MAX_SNAP_MU == 1000.0);

/// Refuses a reach that is not a number from 0 to [`MAX_SNAP_MU`].
pub(crate) fn check_reach(reach: Option<f64>) -> Result<(), ToolError> {
    match reach {
        Some(r) if !(r.is_finite() && (0.0..=MAX_SNAP_MU).contains(&r)) => {
            Err(fantasymapcraft_engine::invalid!("reach", "must be a number from 0 to 1000 map units"))
        }
        _ => Ok(()),
    }
}

/// `junction.move`'s parameters.
#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MoveJunction {
    /// The junction.
    pub id: u64,
    /// Where it goes, in map units.
    pub at: Point,
}

impl ParamType for MoveJunction {
    fn check(&self) -> Result<(), ToolError> {
        id(self.id)?;
        check_point("at", self.at)
    }
}

/// `junction.join`'s parameters.
#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct JoinRoads {
    /// The two roads.
    pub routes: [u64; 2],
    /// Near where they cross or meet, in map units.
    pub at: Point,
    /// How far from `at` the join may be, in map units, 0 to 1000; the roads' widest half-width
    /// when left out or less.
    #[serde(default)]
    pub reach: Option<f64>,
}

impl ParamType for JoinRoads {
    fn check(&self) -> Result<(), ToolError> {
        let [a, b] = self.routes;
        if id(a)? == id(b)? {
            return Err(fantasymapcraft_engine::invalid!("routes", "must be two different roads"));
        }
        check_point("at", self.at)?;
        check_reach(self.reach)
    }
}

/// `junction.dissolve`'s parameters.
#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Dissolve {
    /// The junction.
    pub id: u64,
}

impl ParamType for Dissolve {
    fn check(&self) -> Result<(), ToolError> {
        id(self.id).map(|_| ())
    }
}

/// `junction.find`'s parameters: the context a road end there would have.
#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Find {
    /// The end's point, in map units.
    pub at: Point,
    /// How far it looks, in map units, 0 to 1000; each target's widest half-width when left out.
    #[serde(default)]
    pub reach: Option<f64>,
    /// The road the end belongs to, when it exists: it is never its own target.
    #[serde(default)]
    pub route: Option<u64>,
    /// Which end of `route` it is: what that end must not land on is skipped as drawing would.
    #[serde(default)]
    pub end: Option<Side>,
}

impl ParamType for Find {
    fn check(&self) -> Result<(), ToolError> {
        check_point("at", self.at)?;
        check_reach(self.reach)?;
        if let Some(r) = self.route {
            id(r)?;
        }
        if self.end.is_some() && self.route.is_none() {
            return Err(fantasymapcraft_engine::invalid!("end", "needs `route`"));
        }
        Ok(())
    }
}

/// A reach in map units as quanta (half to even), 0 when none is given.
pub(crate) fn reach_q(reach: Option<f64>) -> i128 {
    reach.and_then(|r| canon::to_grid(r * Q)).map_or(0, i128::from)
}

// ---- the network --------------------------------------------------------------------------------

/// What one command may examine; refused, by name, past it.
pub(crate) struct Work {
    left: u64,
    /// The two roads it joins, once the network is read: what is left to search is where they meet.
    joins: Option<[ObjectId; 2]>,
}

impl Work {
    pub(crate) fn new() -> Work {
        Work { left: MAX_NETWORK_WORK, joins: None }
    }

    fn spend(&mut self, n: usize) -> Result<(), ToolError> {
        let n = u64::try_from(n).unwrap_or(u64::MAX);
        if n > self.left {
            let message = match self.joins {
                Some([a, b]) => Message::new(
                    "Roads {a} and {b} have too many points near each other there to find where they meet; give a smaller reach, or join them where fewer points lie close together.",
                )
                .with("a", lit(a.raw().to_string()))
                .with("b", lit(b.raw().to_string())),
                None => Message::new("The map's roads hold more than {max} steps and junctions to search; name the road or junction instead.")
                    .with("max", lit(MAX_NETWORK_WORK.to_string())),
            };
            return Err(ToolError::Failed(message));
        }
        self.left -= n;
        Ok(())
    }
}

/// The road network of a map: every object of every road layer, where it is, the junctions and
/// who meets at each (see the [module](self) docs).
pub(crate) struct Net<'m> {
    pub map: &'m Map,
    /// Every object in a road layer: its core layer's index and its user layer.
    places: BTreeMap<ObjectId, (usize, LayerId)>,
    junctions: BTreeMap<ObjectId, GridPoint>,
    /// Junction to the steps that meet it, as (route, step), in route then step order.
    members: BTreeMap<ObjectId, Vec<(ObjectId, u32)>>,
    /// Every route of a road layer, in id order.
    routes: Vec<ObjectId>,
}

impl<'m> Net<'m> {
    /// The scan of every road layer, charged to `work`.
    pub(crate) fn scan(map: &'m Map, work: &mut Work) -> Result<Net<'m>, ToolError> {
        #[cfg(test)]
        tests::SCANS.with(|n| n.set(n.get() + 1));
        let mut net = Net { map, places: BTreeMap::new(), junctions: BTreeMap::new(), members: BTreeMap::new(), routes: Vec::new() };
        for (ci, core) in map.layers().iter().enumerate().filter(|(_, c)| c.kind.takes_routes()) {
            for node in &core.nodes {
                work.spend(node.objects().len())?;
                for &o in node.objects() {
                    net.places.insert(o, (ci, node.id));
                    match map.object(o).map(|o| o.payload()) {
                        Some(Payload::Junction(j)) => {
                            net.junctions.insert(o, j.at);
                        }
                        Some(Payload::Line(l @ Line { shape: LineShape::Route { .. }, .. })) => {
                            work.spend(l.junctions.len())?;
                            net.routes.push(o);
                            for t in &l.junctions {
                                net.members.entry(t.node).or_default().push((o, t.step));
                            }
                        }
                        _ => {}
                    }
                }
            }
        }
        net.routes.sort_unstable();
        for m in net.members.values_mut() {
            m.sort_unstable();
        }
        Ok(net)
    }

    fn place(&self, id: ObjectId) -> Option<(&'m CoreLayer, &'m LayerNode)> {
        let &(ci, layer) = self.places.get(&id)?;
        let core = self.map.layers().get(ci)?;
        Some((core, core.node(layer)?))
    }

    /// The core layer and user layer of an object of a road layer.
    pub(crate) fn layer_of(&self, id: ObjectId) -> Option<(CoreKind, LayerId)> {
        self.place(id).map(|(c, n)| (c.kind, n.id))
    }

    /// Whether the object, its user layer, a group it is in or its core layer is locked (D54);
    /// an object outside the road layers is found by a scan.
    pub(crate) fn locked(&self, id: ObjectId) -> bool {
        let object = self.map.object(id).is_some_and(|o| o.locked());
        let layer = match self.place(id) {
            Some((core, node)) => core.is_locked(node.id),
            None => crate::object::locate(self.map, id).map_or(true, |(core, node, _)| core.is_locked(node.id)),
        };
        object || layer
    }

    /// Whether the object is drawn: its core layer, user layer and every group it is in are
    /// visible and none of them is fully transparent.
    fn shown(&self, id: ObjectId) -> bool {
        let Some((core, node)) = self.place(id) else { return false };
        if !core.visible {
            return false;
        }
        let mut at = Some(node);
        for _ in 0..=fantasymapcraft_doc::layer::MAX_GROUP_DEPTH {
            match at {
                Some(n) if !n.visible || n.opacity == 0 => return false,
                Some(n) => at = n.parent.and_then(|p| core.node(p)),
                None => return true,
            }
        }
        false
    }

    /// The route `id` of a road layer.
    pub(crate) fn route(&self, id: ObjectId) -> Option<&'m Line> {
        match self.places.get(&id).and(self.map.object(id)).map(|o| o.payload()) {
            Some(Payload::Line(l @ Line { shape: LineShape::Route { .. }, .. })) => Some(l),
            _ => None,
        }
    }

    pub(crate) fn junction(&self, id: ObjectId) -> Option<GridPoint> {
        self.junctions.get(&id).copied()
    }

    /// The steps that meet junction `id`, as (route, step).
    pub(crate) fn members(&self, id: ObjectId) -> &[(ObjectId, u32)] {
        self.members.get(&id).map_or(&[], Vec::as_slice)
    }

    /// The arms that meet at junction `id`.
    fn arms(&self, id: ObjectId) -> u64 {
        self.arms_except(id, None)
    }

    /// The arms that meet at junction `id` but those of road `except`.
    fn arms_except(&self, id: ObjectId, except: Option<ObjectId>) -> u64 {
        self.members(id).iter().filter(|&&(r, _)| Some(r) != except).map(|&(r, s)| self.route(r).map_or(0, |l| arms(s, l.steps.len()))).sum()
    }

    /// Half the widest band a route draws, in quanta.
    fn half_width(line: &Line) -> i128 {
        let LineShape::Route { style, .. } = &line.shape else { return 0 };
        let widest = style.casing_mu.max(style.fill_mu).max(style.dash.map_or(0.0, |d| d.width_mu));
        canon::to_grid(widest * Q / 2.0).map_or(0, i128::from)
    }

    /// Half the widest band of the routes that meet at junction `id`, in quanta.
    fn junction_half_width(&self, id: ObjectId) -> i128 {
        self.members(id).iter().filter_map(|&(r, _)| self.route(r)).map(Net::half_width).max().unwrap_or(0)
    }
}

/// Every road layer of the map and every object in them: what a network command reads (and may
/// write).
pub(crate) fn network_keys(map: Option<&Map>) -> Keys {
    let mut keys = Keys::NONE;
    for core in map.into_iter().flat_map(|m| m.layers()).filter(|c| c.kind.takes_routes()) {
        keys.insert(Key::Core(core.kind));
        for &o in core.nodes.iter().flat_map(|n| n.objects()) {
            keys.insert(Key::Object(o));
        }
    }
    keys
}

// ---- snapping -----------------------------------------------------------------------------------

/// What an end can join (see the [module](self) docs).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Hit {
    Junction { id: ObjectId, at: GridPoint },
    Step { route: ObjectId, step: u32, at: GridPoint },
    Segment { route: ObjectId, segment: u32, at: GridPoint },
}

impl Hit {
    pub(crate) fn at(&self) -> GridPoint {
        match *self {
            Hit::Junction { at, .. } | Hit::Step { at, .. } | Hit::Segment { at, .. } => at,
        }
    }

    /// The total order (see the [module](self) docs): kind (an existing junction, an end step, an
    /// interior step, a point inside a segment), squared distance from `p`, junction or road id,
    /// step or segment index.
    fn key(&self, net: &Net<'_>, p: GridPoint) -> (u8, u128, ObjectId, u32) {
        match *self {
            Hit::Junction { id, at } => (0, d2(at, p), id, 0),
            Hit::Step { route, step, at } => (if is_end(net, route, step) { 1 } else { 2 }, d2(at, p), route, step),
            Hit::Segment { route, segment, at } => (3, d2(at, p), route, segment),
        }
    }

    pub(crate) fn json(&self) -> Value {
        let at = |p: GridPoint| {
            let (x, y) = p.to_mu();
            json!([x.0, y.0])
        };
        match *self {
            Hit::Junction { id, at: p } => json!({ "kind": "junction", "junction": id.raw(), "at": at(p) }),
            Hit::Step { route, step, at: p } => json!({ "kind": "step", "route": route.raw(), "step": step, "at": at(p) }),
            Hit::Segment { route, segment, at: p } => json!({ "kind": "segment", "route": route.raw(), "segment": segment, "at": at(p) }),
        }
    }
}

/// Which targets an end may join.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Only {
    Any,
    Junction(ObjectId),
    Route(ObjectId),
}

/// The context of an end that asks what it joins.
pub(crate) struct Ask {
    /// The end step's point.
    pub at: GridPoint,
    /// The caller's reach, in quanta.
    pub reach: i128,
    /// The road the end belongs to, if it exists: never a target.
    pub this: Option<ObjectId>,
    /// The end's neighbour step and the one after it: a join may not land on the first or turn
    /// straight back there.
    pub next: [Option<GridPoint>; 2],
    /// Junctions the road meets at steps other than its ends: it may not meet one twice.
    pub named: BTreeSet<ObjectId>,
    /// The map kind's road layer: where an open snap looks.
    pub core: Option<CoreKind>,
}

impl Ask {
    /// Whether the end moved to `at` keeps its steps whole (settle's cheap checks).
    fn lands(&self, at: GridPoint) -> bool {
        match self.next {
            [Some(n), _] if n == at => false,
            [Some(n), Some(m)] => !crate::realm::cut::folds(at, n, m),
            _ => true,
        }
    }
}

/// Within `reach` quanta of `p`.
fn within(at: GridPoint, p: GridPoint, reach: i128) -> bool {
    let r = reach.max(0).unsigned_abs();
    d2(at, p) <= r.saturating_mul(r)
}

/// The drawn spans of `line` that may come within `reach` of `p`, each with its segment's index, and
/// every one that does: ruled out by their controls' box, and each kept one charged before it is
/// built.
fn spans_near(map: &Map, line: &Line, p: GridPoint, reach: i128, work: &mut Work) -> Result<Vec<(u32, Vec<GridPoint>)>, ToolError> {
    let (limits, budget) = (&map.meta().limits, crate::line::budget());
    let segments = line.steps.len().saturating_sub(1);
    work.spend(segments)?;
    let mut out = Vec::new();
    for i in 0..segments {
        let span = fantasymapcraft_derive::build::route_span(line, i, limits).map_err(|e| failed(&e))?;
        let (lo, hi) = (span.bounds().min(), span.bounds().max());
        // Past its box by more than the reach, and a quantum for a projection's rounding.
        let past = |lo: i64, hi: i64, v: i64| (i128::from(lo) - i128::from(v)).max(i128::from(v) - i128::from(hi)) > reach.max(0).saturating_add(1);
        if past(lo.x, hi.x, p.x) || past(lo.y, hi.y, p.y) {
            continue;
        }
        work.spend(span.segments(&budget).saturating_add(1))?;
        out.push((u32::try_from(i).unwrap_or(u32::MAX), span.points(limits, &budget).map_err(|e| failed(&e))?));
    }
    Ok(out)
}

/// The first target in the total order that the end can join (see the [module](self) docs);
/// `None` when nothing is within reach. An explicit target that cannot be joined is refused by
/// name.
pub(crate) fn find(net: &Net<'_>, ask: &Ask, only: Only, work: &mut Work) -> Result<Option<Hit>, ToolError> {
    let p = ask.at;
    if let Only::Junction(j) = only {
        explicit_junction(net, ask, j)?;
    }
    if let Only::Route(r) = only {
        explicit_route(net, ask, r)?;
    }
    let mut best: Option<Hit> = None;
    let mut offer = |hit: Hit| {
        if best.is_none_or(|b| hit.key(net, p) < b.key(net, p)) {
            best = Some(hit);
        }
    };
    let in_core = |id: ObjectId| ask.core.is_some_and(|c| net.layer_of(id).is_some_and(|(k, _)| k == c));
    for (&j, &at) in &net.junctions {
        let eligible = match only {
            Only::Any => in_core(j) && net.shown(j),
            Only::Junction(id) => j == id,
            Only::Route(r) => net.members(j).iter().any(|&(m, _)| m == r),
        };
        let reach = net.junction_half_width(j).max(ask.reach);
        if eligible && within(at, p, reach) && joinable(net, ask, j, at) {
            offer(Hit::Junction { id: j, at });
        }
    }
    for &r in &net.routes {
        let eligible = match only {
            Only::Any => in_core(r) && Some(r) != ask.this && net.shown(r) && !net.locked(r),
            Only::Route(id) => r == id && !net.locked(r),
            Only::Junction(_) => false,
        };
        let Some(line) = net.route(r).filter(|_| eligible) else { continue };
        work.spend(line.steps.len())?;
        let reach = Net::half_width(line).max(ask.reach);
        for (i, &s) in line.steps.iter().enumerate() {
            let step = u32::try_from(i).unwrap_or(u32::MAX);
            if line.junction_at(step).is_none() && end_free(line, i) && within(s, p, reach) && ask.lands(s) {
                offer(Hit::Step { route: r, step, at: s });
            }
        }
        if (line.steps.len() as u64) < MAX_LINE_STEPS {
            for (segment, span) in spans_near(net.map, line, p, reach, work)? {
                for w in span.windows(2) {
                    let at = project(w[0], w[1], p);
                    if Some(&at) != span.first() && Some(&at) != span.last() && within(at, p, reach) && ask.lands(at) {
                        offer(Hit::Segment { route: r, segment, at });
                    }
                }
            }
        }
    }
    Ok(best)
}

/// Whether the end can join junction `j` at `at`.
fn joinable(net: &Net<'_>, ask: &Ask, j: ObjectId, at: GridPoint) -> bool {
    // The road's own arms there are its old ones, which its new steps replace (`ask.named`).
    net.arms_except(j, ask.this) < MAX_ARMS && !ask.named.contains(&j) && ask.lands(at)
}

/// Whether step `i` of `line` may meet a junction: an interior step, or an end that meets nothing
/// else (N: an end that names a junction is free).
fn end_free(line: &Line, i: usize) -> bool {
    let end = if i == 0 {
        line.ends.first()
    } else if i + 1 == line.steps.len() {
        line.ends.get(1)
    } else {
        None
    };
    end.is_none_or(|e| *e == fantasymapcraft_doc::LineEnd::Free)
}

fn is_end(net: &Net<'_>, route: ObjectId, step: u32) -> bool {
    net.route(route).is_some_and(|l| step == 0 || usize::try_from(step).is_ok_and(|s| s + 1 == l.steps.len()))
}

fn mu(d2: u128) -> String {
    let q = (d2 as f64).sqrt() / Q;
    format!("{:.2}", canon::round_half_even(q * 100.0) / 100.0)
}

/// Refuses an explicit junction the end cannot join, naming why.
fn explicit_junction(net: &Net<'_>, ask: &Ask, j: ObjectId) -> Result<(), ToolError> {
    let raw = lit(j.raw().to_string());
    let Some(at) = net.junction(j) else {
        return Err(ToolError::Failed(Message::new("Object {id} is not a road junction.").with("id", raw)));
    };
    if !net.shown(j) {
        return Err(ToolError::Failed(Message::new("Junction {id} is hidden.").with("id", raw)));
    }
    let reach = net.junction_half_width(j).max(ask.reach);
    if !within(at, ask.at, reach) {
        return Err(ToolError::Failed(
            Message::new("The end is {distance} map units from junction {id}, past its reach of {reach}.")
                .with("distance", lit(mu(d2(at, ask.at))))
                .with("id", raw)
                .with("reach", lit(mu(reach.unsigned_abs().pow(2)))),
        ));
    }
    if !joinable(net, ask, j, at) {
        return Err(ToolError::Failed(
            Message::new("The end cannot join junction {id}: {max} arms meet there already, the road meets it elsewhere, or the end would fall back on its own next step.")
                .with("id", raw)
                .with("max", lit(MAX_ARMS.to_string())),
        ));
    }
    Ok(())
}

/// Refuses an explicit road the end cannot join, naming why (reach is checked after the search).
fn explicit_route(net: &Net<'_>, ask: &Ask, r: ObjectId) -> Result<(), ToolError> {
    let raw = lit(r.raw().to_string());
    if net.route(r).is_none() {
        return Err(ToolError::Failed(Message::new("Object {id} is not a road in a road layer.").with("id", raw)));
    }
    if Some(r) == ask.this {
        return Err(ToolError::Failed(Message::new("A road's end cannot join the road itself.")));
    }
    if !net.shown(r) {
        return Err(ToolError::Failed(Message::new("Road {id} is hidden.").with("id", raw)));
    }
    Ok(())
}

/// Whether the lock is `o`'s own, and not its layer's.
fn locked_itself(map: &Map, o: ObjectId) -> bool {
    map.object(o).is_some_and(|o| o.locked())
}

/// The refusal of an explicit road nothing of which is within reach.
fn out_of_reach(net: &Net<'_>, r: ObjectId, reach: i128) -> ToolError {
    let raw = lit(r.raw().to_string());
    if net.locked(r) {
        let text = if locked_itself(net.map, r) {
            "Road {id} is locked, and no junction of it is within reach of the end."
        } else {
            "Road {id} is in a layer that is locked, and no junction of it is within reach of the end."
        };
        return ToolError::Failed(Message::new(text).with("id", raw));
    }
    let reach = net.route(r).map_or(reach, |l| Net::half_width(l).max(reach));
    ToolError::Failed(
        Message::new("No point of road {id} is within reach ({reach} map units) of the end that it can join.")
            .with("id", raw)
            .with("reach", lit(mu(reach.unsigned_abs().pow(2)))),
    )
}

// ---- joining ends ---------------------------------------------------------------------------------

/// Where a new junction is made: at a step of a road, or at a point put into one of its segments.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Site {
    Step(ObjectId, u32),
    Segment(ObjectId, u32, GridPoint),
}

/// What an end joins: a junction that exists, or one made at a site.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Join {
    Existing(ObjectId, GridPoint),
    New(Site, GridPoint),
}

impl Join {
    pub(crate) fn of(hit: Hit) -> Join {
        match hit {
            Hit::Junction { id, at } => Join::Existing(id, at),
            Hit::Step { route, step, at } => Join::New(Site::Step(route, step), at),
            Hit::Segment { route, segment, at } => Join::New(Site::Segment(route, segment, at), at),
        }
    }

    pub(crate) fn at(&self) -> GridPoint {
        match *self {
            Join::Existing(_, at) | Join::New(_, at) => at,
        }
    }
}

/// An end's request, as `route.draw` and `route.edit` take it, resolved against the network.
pub(crate) fn resolve(net: &Net<'_>, ask: &Ask, end: crate::line::End, work: &mut Work) -> Result<Option<Join>, ToolError> {
    use crate::line::End;
    let (only, reach) = match end {
        End::Junction(t) => (Only::Junction(id(t.id)?), t.reach),
        End::Route(t) => (Only::Route(id(t.id)?), t.reach),
        End::Snap(s) => (Only::Any, s.reach),
        End::Free | End::Coast | End::Joins(_) => return Ok(None),
    };
    let ask = Ask { reach: reach_q(reach), named: ask.named.clone(), ..*ask };
    match (find(net, &ask, only, work)?, only) {
        (Some(hit), _) => Ok(Some(Join::of(hit))),
        (None, Only::Route(r)) => Err(out_of_reach(net, r, ask.reach)),
        // An explicit junction was checked; a snap with nothing in reach leaves the end free.
        (None, _) => Ok(None),
    }
}

/// The ids new junctions take, by site, allocated in the order the sites first appear.
pub(crate) fn new_sites(joins: &[Option<Join>]) -> Vec<Site> {
    let mut sites: Vec<Site> = Vec::new();
    for j in joins.iter().flatten() {
        if let Join::New(site, _) = j
            && !sites.contains(site)
        {
            sites.push(*site);
        }
    }
    sites
}

/// The junction a join names, once new sites have their ids.
pub(crate) fn junction_of(join: &Join, ids: &BTreeMap<Site, ObjectId>) -> Option<ObjectId> {
    match join {
        Join::Existing(j, _) => Some(*j),
        Join::New(site, _) => ids.get(site).copied(),
    }
}

/// A route's steps with the junction each meets.
pub(crate) fn tagged(line: &Line) -> Vec<(GridPoint, Option<ObjectId>)> {
    let mut out: Vec<(GridPoint, Option<ObjectId>)> = line.steps.iter().map(|&p| (p, None)).collect();
    for t in &line.junctions {
        if let Some(s) = usize::try_from(t.step).ok().and_then(|s| out.get_mut(s)) {
            s.1 = Some(t.node);
        }
    }
    out
}

/// `line` with these steps and junctions, its rows of houses carried along (a new step takes its key in [`settled`]).
pub(crate) fn with_tagged(line: &Line, steps: &[(GridPoint, Option<ObjectId>)]) -> Line {
    let junctions = steps.iter().enumerate().filter_map(|(i, (_, j))| Some(StepJunction { step: u32::try_from(i).ok()?, node: (*j)? })).collect();
    let steps: Vec<GridPoint> = steps.iter().map(|(p, _)| *p).collect();
    let houses = line.houses.as_ref().map(|h| crate::houses::keys::carried(h, &line.steps, &steps));
    Line { steps, junctions, houses, ..line.clone() }
}

/// Every road the new junctions `ids` are made on, with those junctions put in: a step tagged, or
/// a step inserted into a segment (several into one segment in their order along it). Steps never
/// move.
pub(crate) fn through_routes(net: &Net<'_>, ids: &BTreeMap<Site, ObjectId>, plan: &Plan) -> Result<BTreeMap<ObjectId, Line>, ToolError> {
    let mut by_route: BTreeMap<ObjectId, Vec<(Site, ObjectId)>> = BTreeMap::new();
    for (site, &j) in ids {
        let route = match *site {
            Site::Step(r, _) | Site::Segment(r, _, _) => r,
        };
        by_route.entry(route).or_default().push((*site, j));
    }
    let mut out = BTreeMap::new();
    for (route, sites) in by_route {
        let line = match plan.replaces.get(&route).map(|c| &c.payload) {
            Some(Payload::Line(l)) => l.clone(),
            _ => net.route(route).cloned().ok_or_else(|| ToolError::Failed(Message::new("A road to join is gone.")))?,
        };
        let mut steps = tagged(&line);
        let mut inserts: Vec<(u32, i128, GridPoint, ObjectId)> = Vec::new();
        for (site, j) in sites {
            match site {
                Site::Step(_, s) => {
                    if let Some(step) = usize::try_from(s).ok().and_then(|s| steps.get_mut(s)) {
                        step.1 = Some(j);
                    }
                }
                Site::Segment(_, seg, at) => {
                    let (a, b) = match (line.steps.get(seg as usize), line.steps.get(seg as usize + 1)) {
                        (Some(&a), Some(&b)) => (a, b),
                        _ => return Err(ToolError::Failed(Message::new("A road's segment to join is gone."))),
                    };
                    let t = (i128::from(at.x) - i128::from(a.x)) * (i128::from(b.x) - i128::from(a.x))
                        + (i128::from(at.y) - i128::from(a.y)) * (i128::from(b.y) - i128::from(a.y));
                    inserts.push((seg, t, at, j));
                }
            }
        }
        // From the back, so earlier indexes hold; along one segment, the farthest first.
        inserts.sort_unstable_by_key(|x| std::cmp::Reverse((x.0, x.1)));
        for (seg, _, at, j) in inserts {
            steps.insert(seg as usize + 1, (at, Some(j)));
        }
        out.insert(route, with_tagged(&line, &steps));
    }
    Ok(out)
}

/// A new junction's content.
pub(crate) fn junction_content(at: GridPoint) -> ObjectContent {
    ObjectContent::new("Junction", Payload::Junction(Junction { at }))
}

// ---- settle -------------------------------------------------------------------------------------

/// What a network command does, before settle completes and checks it (see the [module](self)
/// docs).
#[derive(Default)]
pub(crate) struct Plan {
    /// New objects: core layer, user layer, id, content. Staged in id order, so allocate a
    /// junction's id before the road that names it.
    pub inserts: Vec<(CoreKind, LayerId, ObjectId, ObjectContent)>,
    /// Objects whose content changes, as they end.
    pub replaces: BTreeMap<ObjectId, ObjectContent>,
    pub removes: BTreeSet<ObjectId>,
}

/// Why settle touched an object the command did not name.
#[derive(Clone, Copy)]
enum Cleanup {
    /// A junction left with fewer than two steps.
    Removed,
    /// A road whose tag to this junction is dropped.
    Untagged(ObjectId),
}

fn line_of_content(c: &ObjectContent) -> Option<&Line> {
    match &c.payload {
        Payload::Line(l) => Some(l),
        _ => None,
    }
}

/// Completes `plan` (clean-up), checks the result whole, and only then stages it (see the
/// [module](self) docs).
pub(crate) fn settle(tx: &mut Tx<'_>, net: &Net<'_>, plan: Plan) -> Result<(), ToolError> {
    for p in settled(tx, net, plan)? {
        tx.apply(p)?;
    }
    Ok(())
}

/// The patches [`settle`] stages for `plan`, in order, with every check it makes, nothing staged:
/// what a command that must count what it writes before staging it reads (`object.delete`).
pub(crate) fn settled(tx: &Tx<'_>, net: &Net<'_>, mut plan: Plan) -> Result<Vec<Patch>, ToolError> {
    let map = net.map;
    let inserted: BTreeSet<ObjectId> = plan.inserts.iter().map(|(_, _, id, _)| *id).collect();
    let mut cleaned: BTreeMap<ObjectId, Cleanup> = BTreeMap::new();
    // The routes as they end: replaced, inserted, or as they are.
    let final_line = |plan: &Plan, r: ObjectId| -> Option<Line> {
        if plan.removes.contains(&r) {
            return None;
        }
        if let Some(c) = plan.replaces.get(&r) {
            return line_of_content(c).cloned();
        }
        if let Some((_, _, _, c)) = plan.inserts.iter().find(|(_, _, id, _)| *id == r) {
            return line_of_content(c).cloned();
        }
        net.route(r).cloned()
    };
    // Junctions whose steps may have changed.
    let mut touched: BTreeSet<ObjectId> = BTreeSet::new();
    for &r in plan.replaces.keys().chain(plan.removes.iter()) {
        touched.extend(net.route(r).into_iter().flat_map(|l| l.junctions.iter().map(|t| t.node)));
        if net.junction(r).is_some() {
            touched.insert(r);
        }
    }
    for c in plan.replaces.values().chain(plan.inserts.iter().map(|(_, _, _, c)| c)) {
        touched.extend(line_of_content(c).into_iter().flat_map(|l| l.junctions.iter().map(|t| t.node)));
    }
    // The changed and new routes each junction is named by, found once for however many junctions there are.
    let mut named: BTreeMap<ObjectId, BTreeSet<ObjectId>> = BTreeMap::new();
    for (r, c) in plan.replaces.iter().map(|(r, c)| (*r, c)).chain(plan.inserts.iter().map(|(_, _, r, c)| (*r, c))) {
        for t in line_of_content(c).into_iter().flat_map(|l| &l.junctions) {
            named.entry(t.node).or_default().insert(r);
        }
    }
    for j in touched.into_iter().filter(|j| !inserted.contains(j)) {
        // Who meets it as things end: its members as they were, as they end, and new tags.
        let mut routes: BTreeSet<ObjectId> = net.members(j).iter().map(|&(r, _)| r).collect();
        routes.extend(named.remove(&j).unwrap_or_default());
        let meeting: Vec<ObjectId> = routes.into_iter().filter(|&r| final_line(&plan, r).is_some_and(|l| l.junctions.iter().any(|t| t.node == j))).collect();
        let steps: usize = meeting.iter().filter_map(|&r| final_line(&plan, r)).map(|l| l.junctions.iter().filter(|t| t.node == j).count()).sum();
        let gone = plan.removes.contains(&j);
        if !gone && steps >= 2 {
            continue;
        }
        if !gone {
            plan.removes.insert(j);
            cleaned.insert(j, Cleanup::Removed);
        }
        for r in meeting {
            if let Some(mut line) = final_line(&plan, r) {
                line.junctions.retain(|t| t.node != j);
                let content = match plan.replaces.get(&r) {
                    Some(c) => c.clone(),
                    None => match plan.inserts.iter().find(|(_, _, id, _)| *id == r) {
                        Some((_, _, _, c)) => c.clone(),
                        None => map.object(r).map(|o| o.content().clone()).ok_or_else(|| ToolError::Failed(Message::new("A road at a junction is gone.")))?,
                    },
                };
                let content = ObjectContent { payload: Payload::Line(line), ..content };
                if let Some(ins) = plan.inserts.iter_mut().find(|(_, _, id, _)| *id == r) {
                    ins.3 = content;
                } else {
                    cleaned.entry(r).or_insert(Cleanup::Untagged(j));
                    plan.replaces.insert(r, content);
                }
            }
        }
    }
    // Locks (D54), the command's own objects and the clean-up's alike, before anything is built.
    for &o in plan.replaces.keys().chain(plan.removes.iter()) {
        if net.locked(o) {
            let raw = lit(o.raw().to_string());
            let itself = locked_itself(map, o);
            return Err(ToolError::Failed(match cleaned.get(&o) {
                Some(Cleanup::Removed) if itself => {
                    Message::new("Junction {id} would be left with fewer than two road steps and removed, but it is locked.").with("id", raw)
                }
                Some(Cleanup::Removed) => {
                    Message::new("Junction {id} would be left with fewer than two road steps and removed, but its layer is locked.").with("id", raw)
                }
                Some(Cleanup::Untagged(j)) => Message::new(if itself {
                    "Road {id} would leave junction {junction}, which goes, but the road is locked."
                } else {
                    "Road {id} would leave junction {junction}, which goes, but the road's layer is locked."
                })
                .with("id", raw)
                .with("junction", lit(j.raw().to_string())),
                None => {
                    return Err(
                        crate::object_edit::lock_on(map, o).unwrap_or_else(|| ToolError::Failed(Message::new("Object {id} is locked.").with("id", raw)))
                    );
                }
            }));
        }
    }
    for (core, layer, _, _) in &plan.inserts {
        if map.layer(*core).is_none_or(|c| c.is_locked(*layer)) {
            return Err(ToolError::Failed(Message::new("Layer {layer} is locked.").with("layer", lit(layer.0.raw().to_string()))));
        }
    }
    crate::houses::keys::assign(map, plan.replaces.values_mut())?;
    // Every final route: built by `lines` when its steps changed, checked as the map keeps it.
    for (id, c) in plan.replaces.iter().map(|(id, c)| (*id, c)).chain(plan.inserts.iter().map(|(_, _, id, c)| (*id, c))) {
        let Some(line) = line_of_content(c) else { continue };
        let same_steps = map.object(id).and_then(|o| line_of_content(o.content())).is_some_and(|old| old.steps == line.steps && old.shape == line.shape);
        if same_steps {
            line.validate().map_err(|e| failed(&e))?;
        } else {
            checked(map, line.clone())?;
        }
    }
    if tx.cancel().is_cancelled() {
        return Err(ToolError::Cancelled);
    }
    // The patches, in an order every step of which applies: new objects by id (a junction before
    // the road that names it), then replacements, then removals.
    plan.inserts.sort_unstable_by_key(|(_, _, id, _)| *id);
    let mut patches = Vec::with_capacity(plan.inserts.len() + plan.replaces.len() + plan.removes.len());
    for (core, layer, id, content) in plan.inserts {
        patches.push(Patch::ObjectInsert { core, layer: Some(layer), id, content });
    }
    for (id, content) in plan.replaces {
        patches.push(Patch::ObjectReplace { id, content });
    }
    for id in plan.removes {
        patches.push(Patch::ObjectRemove { id });
    }
    // The map as it would be, on a scratch copy: N holds there, or nothing is staged.
    let mut scratch = map.clone();
    let mut bk = Bookkeeping::default();
    for p in &patches {
        scratch = p.apply(Some(&scratch), &mut bk).map_err(|e| failed(&e))?;
    }
    scratch.check_network().map_err(|e| failed(&e))?;
    Ok(patches)
}

// ---- the commands -------------------------------------------------------------------------------

fn network_edit(map: Option<&Map>, ids: u32) -> ReadWriteSet {
    ReadWriteSet::edits(network_keys(map), ids)
}

fn move_deps(_: &Value, map: Option<&Map>) -> ReadWriteSet {
    network_edit(map, 0)
}

fn join_deps(_: &Value, map: Option<&Map>) -> ReadWriteSet {
    network_edit(map, 1)
}

fn dissolve_deps(_: &Value, map: Option<&Map>) -> ReadWriteSet {
    network_edit(map, 0)
}

fn find_deps(_: &Value, map: Option<&Map>) -> ReadWriteSet {
    ReadWriteSet { reads: network_keys(map), ..ReadWriteSet::default() }
}

/// The junction `raw` names, or a refusal naming it.
fn junction_named(net: &Net<'_>, raw: u64) -> Result<(ObjectId, GridPoint), ToolError> {
    let j = id(raw)?;
    net.junction(j).map(|at| (j, at)).ok_or_else(|| ToolError::Failed(Message::new("Object {id} is not a road junction.").with("id", lit(raw.to_string()))))
}

fn move_run(tx: &mut Tx<'_>, _: &Authority, params: &Value) -> Result<Outcome, ToolError> {
    let p = parse_params::<MoveJunction>(params)?;
    let map = tx.map()?.clone();
    let mut work = Work::new();
    let net = Net::scan(&map, &mut work)?;
    let (j, _) = junction_named(&net, p.id)?;
    let to = grid(&map, p.at)?;
    let mut plan = Plan::default();
    let content = map.object(j).map(|o| o.content().clone()).ok_or_else(|| ToolError::Failed(Message::new("The junction is gone.")))?;
    plan.replaces.insert(j, ObjectContent { payload: Payload::Junction(Junction { at: to }), ..content });
    for &(r, s) in net.members(j) {
        let mut c = plan
            .replaces
            .get(&r)
            .cloned()
            .or_else(|| map.object(r).map(|o| o.content().clone()))
            .ok_or_else(|| ToolError::Failed(Message::new("A road at the junction is gone.")))?;
        if let Payload::Line(l) = &mut c.payload
            && let Some(step) = usize::try_from(s).ok().and_then(|s| l.steps.get_mut(s))
        {
            *step = to;
        }
        plan.replaces.insert(r, c);
    }
    let moved: Vec<u64> = plan.replaces.keys().map(|o| o.raw()).filter(|&o| o != j.raw()).collect();
    settle(tx, &net, plan)?;
    Ok(Outcome::value(json!({ "junction": j.raw(), "routes": moved })))
}

fn dissolve(tx: &mut Tx<'_>, _: &Authority, params: &Value) -> Result<Outcome, ToolError> {
    let p = parse_params::<Dissolve>(params)?;
    let map = tx.map()?.clone();
    let mut work = Work::new();
    let net = Net::scan(&map, &mut work)?;
    let (j, _) = junction_named(&net, p.id)?;
    let routes: BTreeSet<u64> = net.members(j).iter().map(|&(r, _)| r.raw()).collect();
    let mut plan = Plan::default();
    plan.removes.insert(j);
    settle(tx, &net, plan)?;
    Ok(Outcome::value(json!({ "dissolved": j.raw(), "routes": routes })))
}

fn find_run(tx: &mut Tx<'_>, _: &Authority, params: &Value) -> Result<Outcome, ToolError> {
    let p = parse_params::<Find>(params)?;
    let map = tx.map()?;
    let mut work = Work::new();
    let net = Net::scan(map, &mut work)?;
    let at = grid(map, p.at)?;
    let this = p.route.map(id).transpose()?;
    let mut ask = Ask { at, reach: reach_q(p.reach), this, next: [None, None], named: BTreeSet::new(), core: road_core(map) };
    if let Some(r) = this {
        let line =
            net.route(r).ok_or_else(|| ToolError::Failed(Message::new("Object {id} is not a road in a road layer.").with("id", lit(r.raw().to_string()))))?;
        if let Some(side) = p.end {
            (ask.next, ask.named) = end_context(line, side);
        }
    }
    let hit = find(&net, &ask, Only::Any, &mut work)?;
    Ok(Outcome::value(json!({ "found": hit.map(|h| h.json()) })))
}

/// The map kind's road layer: where open snaps look.
pub(crate) fn road_core(map: &Map) -> Option<CoreKind> {
    map.layers().iter().map(|c| c.kind).find(|k| k.takes_routes())
}

/// An end's neighbour steps, and the junctions its road meets except at its ends (the loop's
/// other end may meet the same junction).
pub(crate) fn end_context(line: &Line, side: Side) -> ([Option<GridPoint>; 2], BTreeSet<ObjectId>) {
    let n = line.steps.len();
    let next = match side {
        Side::First => [line.steps.get(1).copied(), line.steps.get(2).copied()],
        Side::Last => [n.checked_sub(2).and_then(|i| line.steps.get(i)).copied(), n.checked_sub(3).and_then(|i| line.steps.get(i)).copied()],
    };
    let last = u32::try_from(n.saturating_sub(1)).unwrap_or(u32::MAX);
    let named = line.junctions.iter().filter(|t| t.step != 0 && t.step != last).map(|t| t.node).collect();
    (next, named)
}

fn join(tx: &mut Tx<'_>, _: &Authority, params: &Value) -> Result<Outcome, ToolError> {
    let p = parse_params::<JoinRoads>(params)?;
    let map = tx.map()?.clone();
    let mut work = Work::new();
    let net = Net::scan(&map, &mut work)?;
    let at = grid(&map, p.at)?;
    let [a, b] = [id(p.routes[0])?, id(p.routes[1])?];
    let lines = [a, b].map(|r| net.route(r));
    let (Some(la), Some(lb)) = (lines[0], lines[1]) else {
        let missing = if lines[0].is_none() { a } else { b };
        return Err(ToolError::Failed(Message::new("Object {id} is not a road in a road layer.").with("id", lit(missing.raw().to_string()))));
    };
    let reach = reach_q(p.reach).max(Net::half_width(la)).max(Net::half_width(lb));
    work.joins = Some([a, b]);
    work.spend(la.steps.len().saturating_add(lb.steps.len()))?;
    // The candidates, in the total order: junctions and steps of either road near `at`, then
    // where the roads cross near it (only segments that come within reach are paired).
    let mut hits: Vec<Hit> = Vec::new();
    for (r, line) in [(a, la), (b, lb)] {
        for t in &line.junctions {
            if let Some(j) = net.junction(t.node).filter(|&j| within(j, at, reach)) {
                hits.push(Hit::Junction { id: t.node, at: j });
            }
        }
        for (i, &s) in line.steps.iter().enumerate() {
            let step = u32::try_from(i).unwrap_or(u32::MAX);
            if line.junction_at(step).is_none() && end_free(line, i) && within(s, at, reach) {
                hits.push(Hit::Step { route: r, step, at: s });
            }
        }
    }
    let near = |line: &Line, work: &mut Work| -> Result<Vec<(u32, GridPoint, GridPoint)>, ToolError> {
        let spans = spans_near(&map, line, at, reach, work)?;
        Ok(spans.iter().flat_map(|(i, span)| span.windows(2).filter(|w| within(project(w[0], w[1], at), at, reach)).map(move |w| (*i, w[0], w[1]))).collect())
    };
    let (na, nb) = (near(la, &mut work)?, near(lb, &mut work)?);
    work.spend(na.len().saturating_mul(nb.len()))?;
    for &(i, a0, a1) in &na {
        for &(_, b0, b1) in &nb {
            if let Some(x) = crossing(a0, a1, b0, b1).filter(|&x| within(x, at, reach)) {
                hits.push(Hit::Segment { route: a, segment: i, at: x });
            }
        }
    }
    hits.sort_unstable_by_key(|h| h.key(&net, at));
    hits.dedup();
    for hit in hits {
        let point = hit.at();
        let ends = [attach(&net, a, la, point, reach, &mut work)?, attach(&net, b, lb, point, reach, &mut work)?];
        let [Some(ea), Some(eb)] = ends else { continue };
        if let (Attach::Meets(ja), Attach::Meets(jb)) = (ea, eb) {
            let message = if ja == jb {
                "Roads {a} and {b} already meet at junction {junction}."
            } else {
                "Roads {a} and {b} already meet there, at junctions {junction} and {other}."
            };
            return Err(ToolError::Failed(
                Message::new(message)
                    .with("a", lit(a.raw().to_string()))
                    .with("b", lit(b.raw().to_string()))
                    .with("junction", lit(ja.raw().to_string()))
                    .with("other", lit(jb.raw().to_string())),
            ));
        }
        return join_at(tx, &net, [(a, ea), (b, eb)], point);
    }
    Err(ToolError::Failed(
        Message::new("Roads {a} and {b} do not cross or meet within reach of the point.")
            .with("a", lit(a.raw().to_string()))
            .with("b", lit(b.raw().to_string())),
    ))
}

/// How a road takes a join at a point.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Attach {
    /// It meets that junction there already.
    Meets(ObjectId),
    /// Its step there takes the junction.
    Step(u32),
    /// A step there is put into its segment.
    Insert(u32),
}

/// How road `r` takes a join at `point`: a step exactly there, or a new step in its segment nearest
/// it, within `reach`; `None` when it cannot. Charged.
fn attach(net: &Net<'_>, r: ObjectId, line: &Line, point: GridPoint, reach: i128, work: &mut Work) -> Result<Option<Attach>, ToolError> {
    work.spend(line.steps.len())?;
    if let Some(i) = line.steps.iter().position(|&s| s == point) {
        let step = u32::try_from(i).unwrap_or(u32::MAX);
        return Ok(match line.junction_at(step) {
            Some(j) => Some(Attach::Meets(j)),
            None => (end_free(line, i) && !net.locked(r)).then_some(Attach::Step(step)),
        });
    }
    if (line.steps.len() as u64) >= MAX_LINE_STEPS || net.locked(r) {
        return Ok(None);
    }
    let spans = spans_near(net.map, line, point, reach, work)?;
    let nearest = spans.iter().flat_map(|(i, span)| span.windows(2).map(move |w| (d2(project(w[0], w[1], point), point), *i))).min();
    let r = reach.max(0).unsigned_abs();
    Ok(nearest.filter(|&(d, _)| d <= r.saturating_mul(r)).map(|(_, i)| Attach::Insert(i)))
}

/// Joins two roads at `point` as they take it ([`attach`]): at the junction one meets there, or a
/// new one in the first edited road's layer.
fn join_at(tx: &mut Tx<'_>, net: &Net<'_>, roads: [(ObjectId, Attach); 2], point: GridPoint) -> Result<Outcome, ToolError> {
    let existing = roads.iter().find_map(|(_, a)| if let Attach::Meets(j) = a { Some(*j) } else { None });
    // The arms the join adds (#186): none for a road that meets the junction already, one for a
    // road's end, two for an interior step or a step put into a segment.
    let added: u64 = roads
        .iter()
        .map(|&(r, a)| match a {
            Attach::Meets(_) => 0,
            Attach::Step(s) => net.route(r).map_or(2, |l| arms(s, l.steps.len())),
            Attach::Insert(_) => 2,
        })
        .sum();
    if let Some(j) = existing
        && net.arms(j) + added > MAX_ARMS
    {
        return Err(ToolError::Failed(
            Message::new("At most {max} arms meet at a junction; junction {id} has {arms}, and this join would add {added}.")
                .with("max", lit(MAX_ARMS.to_string()))
                .with("id", lit(j.raw().to_string()))
                .with("arms", lit(net.arms(j).to_string()))
                .with("added", lit(added.to_string())),
        ));
    }
    let mut plan = Plan::default();
    let j = match existing {
        Some(j) => j,
        None => {
            let (first, _) = roads.iter().find(|(_, a)| !matches!(a, Attach::Meets(_))).copied().unwrap_or(roads[0]);
            let (core, layer) = net.layer_of(first).ok_or_else(|| ToolError::Failed(Message::new("A road to join is gone.")))?;
            let j = tx.allocate()?;
            plan.inserts.push((core, layer, j, junction_content(point)));
            j
        }
    };
    let mut ids = BTreeMap::new();
    for (r, a) in roads {
        match a {
            Attach::Meets(_) => {}
            Attach::Step(s) => {
                ids.insert(Site::Step(r, s), j);
            }
            Attach::Insert(seg) => {
                ids.insert(Site::Segment(r, seg, point), j);
            }
        }
    }
    for (r, line) in through_routes(net, &ids, &plan)? {
        if line.junctions.iter().filter(|t| t.node == j).count() > 1 {
            return Err(ToolError::Failed(
                Message::new("Road {id} meets junction {junction} already.").with("id", lit(r.raw().to_string())).with("junction", lit(j.raw().to_string())),
            ));
        }
        let content = net.map.object(r).map(|o| o.content().clone()).ok_or_else(|| ToolError::Failed(Message::new("A road to join is gone.")))?;
        plan.replaces.insert(r, ObjectContent { payload: Payload::Line(line), ..content });
    }
    settle(tx, net, plan)?;
    let (x, y) = point.to_mu();
    Ok(Outcome::value(json!({ "junction": j.raw(), "at": [x.0, y.0], "routes": roads.map(|(r, _)| r.raw()) })))
}

#[cfg(test)]
mod tests {
    use fantasymapcraft_base::{Limits, MapId, Seed};
    use fantasymapcraft_doc::{LineEnd, MapKind, MapMeta, RouteClass, RouteCurve, RouteStyle};
    use fantasymapcraft_geom::GridRect;

    use super::*;

    thread_local! {
        /// How often the network was read.
        pub(super) static SCANS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    }

    /// A smooth road of `n` steps, zigzagging east.
    fn smooth(n: i64) -> Line {
        let steps = (0..n).map(|i| GridPoint::new(i * 40 * QUANTA_PER_MU, (i % 2) * 30 * QUANTA_PER_MU)).collect();
        let style = RouteStyle { casing_mu: 1.6, fill_mu: 1.0, dash: None };
        let shape = LineShape::Route { class: RouteClass::Road, style, curve: Some(RouteCurve::Smooth) };
        Line { shape, steps, seed: Seed(1), ends: [LineEnd::Free, LineEnd::Free], junctions: Vec::new(), houses: None, bridges: None }
    }

    /// A query near one bend of a long smooth road builds every span with a point in reach, pays for
    /// far less than the whole curve, and is refused before it builds one it can't pay for (#449).
    #[test]
    fn a_query_pays_only_for_the_curve_near_it_and_before_it_is_built() {
        let m = 20_000 * QUANTA_PER_MU;
        let meta = MapMeta {
            id: MapId::from_bytes([7; 16]),
            kind: MapKind::World,
            title: "Roads".into(),
            extent: GridRect::new(GridPoint::new(-m, -m), GridPoint::new(m, m)),
            seed: Seed(1),
            grid: None,
            min_feature_mu: 0.5,
            limits: Limits::default(),
        };
        let map = Map::new(meta, &mut Bookkeeping::default()).unwrap();
        let line = smooth(400);
        let whole = fantasymapcraft_derive::build::route_spans(&line, &map.meta().limits, &crate::line::budget()).unwrap();
        let samples: usize = whole.iter().map(Vec::len).sum();
        for (x, y, reach) in [(8000, 15, 4), (8020, 33, 20), (7990, -3, 60)] {
            let (p, reach) = (GridPoint::new(x * QUANTA_PER_MU, y * QUANTA_PER_MU), i128::from(reach * QUANTA_PER_MU));
            let mut work = Work::new();
            let near = spans_near(&map, &line, p, reach, &mut work).unwrap();
            let spent = MAX_NETWORK_WORK - work.left;
            assert!(spent < samples as u64 / 2, "{spent} of {samples} samples' work");
            for (i, span) in whole.iter().enumerate() {
                let kept = near.iter().find(|(k, _)| *k as usize == i);
                assert!(kept.is_none_or(|(_, s)| s == span), "span {i} is not the one drawn");
                assert!(kept.is_some() || span.windows(2).all(|w| !within(project(w[0], w[1], p), p, reach)), "span {i} is in reach and left out");
            }
            assert!(!near.is_empty());
            // Enough to look at every step, but not for a span's points.
            assert!(spans_near(&map, &line, p, reach, &mut Work { left: line.steps.len() as u64, joins: None }).is_err(), "a span was built unpaid");
        }
    }

    /// However many roads a change goes to, the network is read once and settled once: as often as for one road.
    #[test]
    fn many_roads_are_restyled_with_one_reading_of_the_network() {
        use fantasymapcraft_derive::{CancelToken, NoProgress};
        use fantasymapcraft_engine::{Caller, Session};
        let registry = crate::registry().unwrap();
        let mut s = Session::new();
        let mut call = |name: &str, params: Value| {
            registry.invoke(&mut s, name, params, &Authority::without_files(Caller::Mcp), &CancelToken::new(), &NoProgress).unwrap().value
        };
        call("map.new", json!({"kind": "world"}));
        call("route.draw", json!({"class": "road", "steps": [[-600, 0], [600, 0]]}));
        // Trails that each branch from the road.
        let trails: Vec<u64> = (0..24)
            .map(|i| {
                let x = -575 + i * 50;
                let drawn = call("route.draw", json!({"class": "trail", "steps": [[x, 200], [x, 0]], "ends": {"last": {"snap": {"reach": 5}}}}));
                assert_eq!(drawn["junctions"], 1, "{drawn}");
                drawn["ids"]["object"].as_u64().unwrap()
            })
            .collect();
        let mut read = |ids: &[u64], width: f64| {
            let before = SCANS.with(std::cell::Cell::get);
            call("route.restyle", json!({"ids": ids, "width": width}));
            SCANS.with(std::cell::Cell::get) - before
        };
        let one = read(&trails[..1], 150.0);
        assert!(one > 0, "the probe sees the reading on this thread");
        assert_eq!(read(&trails, 200.0), one);
    }
}
