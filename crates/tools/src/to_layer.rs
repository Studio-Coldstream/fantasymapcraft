//! `object.to_layer`: objects moved into another user layer, any number in one transaction, so one undo step.
//!
//! Each keeps its id, its place on the map and its content; they go on top of the layer in the order they are drawn in, by `format`'s
//! `ObjectRemove` and `ObjectRestore` (no new patch). One that is in the layer already stays where it is in it.
//!
//! **What goes where** ([`can_go`], the one rule, which the editor shares): a symbol placed on its own into any core layer that takes
//! symbols; every other thing into the layers of its own core layer. **What stays** ([`movable`]): painted land and marks, fills and what
//! stands in one, in a street's row, in a quarter or in a wall, a town's wall, a Battle map's rooms and walls, road junctions and the frame.
//! One such object, or one that is locked or in a locked layer, refuses the whole command by name before anything is staged. Deep water and
//! the water it lies in go together, whichever is named: `surface.paint` keeps them in one layer.
//!
//! **Fills** that keep to or off a layer are due as after any edit of it (`scatter::adapt`).

use std::collections::{BTreeMap, BTreeSet};

use fantasymapcraft_base::{Message, ObjectId};
use fantasymapcraft_doc::{CoreKind, CoreLayer, LayerId, LayerNode, Map, NodeKind, Payload, SurfaceKind};
use fantasymapcraft_engine::tool::{Area, Effects, ModeSet, Outcome, ParamLimits, ParamType, Params, Status, ToolSpec, parse_params};
use fantasymapcraft_engine::tools::check_name;
use fantasymapcraft_engine::{Authority, EditCost, Key, Keys, ReadWriteSet, ToolError, Tx};
use fantasymapcraft_format::Patch;
use fantasymapcraft_geom::{BoolOp, BooleanBudget, boolean};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::line::{failed, lit, target_layer};
use crate::object::{id, ids};
use crate::object_edit::{places, unlocked};

pub const SPECS: &[ToolSpec] = &[ToolSpec {
    id: "object.to_layer",
    title: "Move to layer",
    summary: "Moves objects into another user layer, on top of what is there, in one undo step; they keep their ids and their places on the map. A symbol placed on its own goes into any core layer that takes symbols, anything else into the layers of its own core layer. Give the user layer (`layer`), or a core layer (`core`): its current one, or with `new` a new one of that name, whose id is returned. Painted land and marks, fills and what stands in one, houses in rows and quarters, walls, rooms, junctions and the frame stay, and so do locked objects: one such object refuses them all.",
    beginner: "Put the selected things into another layer.",
    area: Area::Object,
    modes: ModeSet::ALL,
    effects: Effects::EDITS,
    params: Params::of::<ToLayer>(),
    limits: ParamLimits::SMALL,
    status: Status::Ready,
    deps,
    run: to_layer,
}];

/// `object.to_layer`'s parameters.
#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ToLayer {
    /// 1 to 1024 objects.
    pub ids: Vec<u64>,
    /// The user layer they go into. Give this or `core`.
    #[serde(default)]
    pub layer: Option<u64>,
    /// The core layer they go into (`battle.props`): its current user layer, or a new one.
    #[serde(default)]
    pub core: Option<String>,
    /// With `core`: the name of a new user layer on top of that core layer, for them: 1 to 256 bytes once trimmed.
    #[schemars(transform = fantasymapcraft_engine::tools::describe_name)]
    #[serde(default)]
    pub new: Option<String>,
}

impl ParamType for ToLayer {
    fn check(&self) -> Result<(), ToolError> {
        ids(&self.ids, false)?;
        if self.layer.is_some() == self.core.is_some() {
            return Err(fantasymapcraft_engine::invalid!("layer", "or `core` must be given, not both"));
        }
        if self.new.is_some() && self.core.is_none() {
            return Err(fantasymapcraft_engine::invalid!("new", "goes with `core`"));
        }
        self.layer.map(id).transpose()?;
        self.core()?;
        self.new.as_deref().map_or(Ok(()), |name| check_name("new", name, true, fantasymapcraft_doc::layer::MAX_NAME))
    }
}

impl ToLayer {
    fn core(&self) -> Result<Option<CoreKind>, ToolError> {
        let named = |c: &String| CoreKind::from_id(c).ok_or(fantasymapcraft_engine::invalid!("core", "is not a core layer id (such as battle.props)"));
        self.core.as_ref().map(named).transpose()
    }
}

/// Whether an object of this payload goes to another layer at all (locks aside).
pub fn movable(payload: &Payload) -> bool {
    crate::layer::groupable(payload) || matches!(payload, Payload::Biome(_))
}

/// Whether an object of `payload` in core layer `from` can go into the layers of core layer `to`.
pub fn can_go(payload: &Payload, from: CoreKind, to: CoreKind) -> bool {
    movable(payload) && (from == to || from.map_kind() == to.map_kind() && matches!(payload, Payload::Instance { .. }) && to.accepts(payload.kind()))
}

/// Reads and writes each object named, the core layers holding them, whose deep water may go along, and the one they go into.
fn deps(p: &Value, map: Option<&Map>) -> ReadWriteSet {
    let Ok(p) = parse_params::<ToLayer>(p) else { return ReadWriteSet::writes_map(p, map) };
    let named: BTreeSet<ObjectId> = p.ids.iter().filter_map(|&raw| id(raw).ok()).collect();
    let mut keys = Keys::of(named.iter().map(|&o| Key::Object(o)));
    let into = p.core().ok().flatten();
    let layer = p.layer.and_then(|raw| id(raw).ok()).map(LayerId);
    for core in map.map(Map::layers).unwrap_or_default() {
        let holds = core.nodes.iter().flat_map(|n| n.objects()).any(|o| named.contains(o));
        if holds || Some(core.kind) == into || layer.is_some_and(|l| core.node(l).is_some()) {
            keys.insert(Key::Core(core.kind));
        }
        if holds && core.kind == CoreKind::BattleWater {
            core.nodes.iter().flat_map(|n| n.objects()).for_each(|&o| keys.insert(Key::Object(o)));
        }
    }
    if let Some(core) = into {
        keys.insert(Key::Core(core));
    }
    // The core layer, where it comes with them, and the new one.
    ReadWriteSet::edits(keys, 1 + into.map_or(0, fantasymapcraft_engine::tx::core_ids))
}

/// `named`, all in `node` or not, with the water their deep parts lie in, and the deep parts of their water.
fn with_waters(map: &Map, node: &LayerNode, named: &mut BTreeSet<ObjectId>) -> Result<(), ToolError> {
    let surface = |o: ObjectId| match map.object(o).map(|x| x.payload()) {
        Some(Payload::Surface(s)) if matches!(s.kind, SurfaceKind::Water | SurfaceKind::DeepWater) => Some((o, s)),
        _ => None,
    };
    let waters: Vec<_> = node.objects().iter().filter_map(|&o| surface(o)).collect();
    let mut open: Vec<_> = waters.iter().filter(|(o, _)| named.contains(o)).copied().collect();
    while let Some((_, of)) = open.pop() {
        for &(o, other) in waters.iter().filter(|(_, other)| other.kind != of.kind) {
            let near = of.area.bounds().zip(other.area.bounds()).is_some_and(|(a, b)| a.intersects(&b));
            if named.contains(&o) || !near {
                continue;
            }
            let meets = boolean(&of.area, &other.area, BoolOp::Intersection, &map.meta().limits, &BooleanBudget::default()).map_err(|e| failed(&e))?;
            if !meets.is_empty() {
                named.insert(o);
                open.push((o, other));
            }
        }
    }
    Ok(())
}

/// What goes when `named`, all of which can, are put into layer `into`, or into one not chosen yet: with them the water and deep water that go
/// together, without what is in that layer already; bottom first, as they are drawn.
pub fn goes(map: &Map, named: &BTreeSet<ObjectId>, into: Option<LayerId>) -> Result<Vec<ObjectId>, ToolError> {
    let mut named = named.clone();
    let waters = map.layer(CoreKind::BattleWater).into_iter().flat_map(|c| &c.nodes).filter(|n| n.objects().iter().any(|o| named.contains(o)));
    for node in waters.collect::<Vec<_>>() {
        with_waters(map, node, &mut named)?;
    }
    let nodes = map.layers().iter().flat_map(|c| &c.nodes).filter(|n| Some(n.id) != into);
    Ok(nodes.flat_map(|n| n.objects().iter().copied()).filter(|o| named.contains(o)).collect())
}

/// Why object `raw` of `payload` in `from` does not go into `to`.
fn refusal(raw: u64, payload: &Payload, from: CoreKind, to: CoreKind) -> ToolError {
    let text = if movable(payload) {
        "Object {id} cannot go into the {to} layer: only symbols go from one core layer to another, and only where symbols are kept. It can go into another layer of {from}."
    } else {
        match payload {
            Payload::Instance { .. } => {
                "Object {id} is a symbol of a fill, stands in a street's row or a quarter, or is a tower or gate of a wall: it stays with the others."
            }
            Payload::FillArea(_) => "Object {id} is a fill area, which stays in its layer with its symbols.",
            _ => "Object {id} is of a kind that stays in its layer.",
        }
    };
    ToolError::Failed(Message::new(text).with("id", lit(raw.to_string())).with("to", lit(to.english_name())).with("from", lit(from.english_name())))
}

/// Why a thing does not go to another layer: `error` as the command says it, and `why` for a host that says it in words of its own.
#[derive(Debug)]
pub struct Refused {
    pub why: Why,
    pub error: ToolError,
}

/// What stands in the way.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    /// This object is locked, or the fill it is of.
    Locked(ObjectId),
    /// This layer it is in is locked, itself or by its group or core layer.
    LayerLocked(CoreKind, LayerId),
    /// This water, which goes along with what is moved, is locked.
    AlongLocked(ObjectId),
    /// It is of a kind that does not go there.
    Kind,
    /// The layer it would go into is locked.
    IntoLocked,
    /// What goes along could not be worked out.
    Unknown,
}

/// Where each of `ids` on the map is, found in one walk of its layers.
fn holders<'a>(map: &'a Map, ids: &BTreeSet<ObjectId>) -> BTreeMap<ObjectId, (&'a CoreLayer, &'a LayerNode)> {
    let nodes = map.layers().iter().flat_map(|c| c.nodes.iter().map(move |n| (c, n)));
    nodes.flat_map(|(core, node)| node.objects().iter().filter(|o| ids.contains(o)).map(move |o| (*o, (core, node)))).collect()
}

/// The one check of what the command does, which a host asks too before it says what will be done: what goes when `ids` are put into layer
/// `into` of `core`, or into one not chosen yet, as [`goes`] gives it; or why not, of the first that stays.
pub fn check(map: &Map, ids: &[ObjectId], core: Option<CoreKind>, into: Option<LayerId>) -> Result<Vec<ObjectId>, Refused> {
    let named: BTreeSet<ObjectId> = ids.iter().copied().collect();
    let refused = |why: Why, error: ToolError| Refused { why, error };
    let unknown = |error: ToolError| refused(Why::Unknown, error);
    let found = holders(map, &named);
    let lock = |id: ObjectId, (from, node): (&CoreLayer, &LayerNode), text: &'static str, own: Why| {
        unlocked(map, from, node, id, text).map_err(|error| {
            let its = map.object(id).is_some_and(|o| o.locked()) || !from.is_locked(node.id);
            refused(if its { own } else { Why::LayerLocked(from.kind, node.id) }, error)
        })
    };
    for (&id, &(from, node)) in &found {
        let o = lock(id, (from, node), "Object {id} is locked. Unlock it to move it to another layer.", Why::Locked(id))?;
        let to = core.unwrap_or(from.kind);
        if !can_go(o.payload(), from.kind, to) {
            return Err(refused(Why::Kind, refusal(id.raw(), o.payload(), from.kind, to)));
        }
    }
    if let Some((core, into)) = core.zip(into)
        && map.layer(core).is_some()
    {
        target_layer(map, core, Some(into.0.raw())).map_err(|error| refused(Why::IntoLocked, error))?;
    }
    // Also those that are in that layer already, whose water may be elsewhere.
    let along = goes(map, &named, None).map_err(unknown)?;
    let others: BTreeSet<ObjectId> = along.iter().copied().filter(|id| !named.contains(id)).collect();
    if !others.is_empty() {
        for (id, holder) in holders(map, &others) {
            let text = "Object {id} is water that goes with what is moved, and it is locked. Unlock it to move them to another layer.";
            lock(id, holder, text, Why::AlongLocked(id))?;
        }
    }
    let there: BTreeSet<ObjectId> = into.and_then(|l| map.layer(core?)?.node(l)).map(|n| n.objects().iter().copied().collect()).unwrap_or_default();
    Ok(along.into_iter().filter(|id| !there.contains(id)).collect())
}

fn to_layer(tx: &mut Tx<'_>, _: &Authority, params: &Value) -> Result<Outcome, ToolError> {
    let p = parse_params::<ToLayer>(params)?;
    let limit = tx.edit_limit();
    let before = tx.map()?.clone();
    let holder = |layer: LayerId| before.layers().iter().find(|c| matches!(c.node(layer).map(|n| &n.kind), Some(NodeKind::Layer { .. })));
    let layer = p.layer.map(id).transpose()?.map(LayerId);
    let core = match (p.core()?, layer) {
        (Some(core), _) if core.map_kind() == before.kind() => core,
        (None, Some(layer)) => holder(layer).ok_or(fantasymapcraft_engine::invalid!("layer", "is not a user layer of this map"))?.kind,
        _ => return Err(fantasymapcraft_engine::invalid!("core", "is not in this map")),
    };
    // Every one checked, by name, before anything is staged.
    let named: Vec<ObjectId> = places(&before, &p.ids)?.into_keys().collect();
    if tx.cancel().is_cancelled() {
        return Err(ToolError::Cancelled);
    }
    let into = if p.new.is_some() { None } else { layer.or(before.layer(core).map(|c| c.insert_into)) };
    let moved = check(&before, &named, Some(core), into).map_err(|refused| refused.error)?;
    let map = tx.map_with(core)?;
    let layer = match &p.new {
        Some(name) => {
            let layer = LayerId(tx.allocate()?);
            tx.apply(Patch::NodeAdd { core, parent: None, name: name.trim().to_owned(), group: false, id: layer })?;
            layer
        }
        None => target_layer(&map, core, layer.map(|l| l.0.raw()))?,
    };
    tx.report_id("layer", layer.0)?;
    let there: BTreeSet<ObjectId> = map.layer(core).and_then(|c| c.node(layer)).map(|n| n.objects().iter().copied().collect()).unwrap_or_default();
    let mut cost = EditCost::new();
    let mut patches = Vec::with_capacity(moved.len() * 2);
    for (i, &object) in moved.iter().enumerate() {
        let content = before.object(object).map(|o| o.content().clone()).ok_or(fantasymapcraft_engine::invalid!("ids", "names an object that is not there"))?;
        let index = u32::try_from(there.len().saturating_add(i)).map_err(|_| fantasymapcraft_engine::invalid!("ids", "holds more than a layer can"))?;
        for patch in [Patch::ObjectRemove { id: object }, Patch::ObjectRestore { layer, index, id: object, content }] {
            cost.add(&patch).check(limit)?;
            patches.push(patch);
        }
    }
    for patch in patches {
        tx.apply(patch)?;
    }
    // Its undo and redo as History writes them; a refusal drops the staging whole.
    crate::layer::fits(tx.map()?, &before, limit)?;
    crate::layer::fits(&before, tx.map()?, limit)?;
    let mut out = Outcome::value(json!({ "moved": moved.iter().map(|o| o.raw()).collect::<Vec<_>>(), "core": core.id() }));
    if moved.is_empty() && p.new.is_none() {
        out.notices.push(Message::new("Nothing changed: they are in that layer already."));
    }
    Ok(out)
}
