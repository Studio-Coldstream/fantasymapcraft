//! `layer.*`: user layers and groups inside the core layers.
//!
//! Each reads and writes the core layer it touches (a node is found in the view beneath the
//! transaction; one that is not there reads and writes the whole map, and the edit fails).

use fantasymapcraft_doc::layer::MAX_LAYER_NODES;
use fantasymapcraft_doc::{CoreKind, DocError, LayerId, Map};
use fantasymapcraft_format::{Patch, Target};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};

use super::{check_name, layer_id};
use crate::error::ToolError;
use crate::tool::{Area, Effects, ModeSet, Outcome, ParamLimits, ParamType, Params, Status, ToolSpec, parse_params};
use crate::tx::{Authority, Key, Keys, ReadWriteSet, Tx, core_ids, core_of_node};

/// The core layer holding node `raw` in `map`, as keys; the whole map when it is not there.
fn node_keys(raw: u64, map: Option<&Map>) -> Keys {
    match (map, layer_id("layer", raw)) {
        (Some(m), Ok(id)) => core_of_node(m, id).map_or_else(Keys::whole_map, |k| Keys::of([Key::Core(k)])),
        _ => Keys::whole_map(),
    }
}

fn core_kind(core: &str) -> Result<CoreKind, ToolError> {
    CoreKind::from_id(core).ok_or(crate::invalid!("core", "is not a core layer id (such as world.land)"))
}

fn add_deps(params: &Value, _: Option<&Map>) -> ReadWriteSet {
    match parse_params::<AddLayer>(params).ok().and_then(|p| CoreKind::from_id(&p.core)) {
        Some(k) => ReadWriteSet::edits(Keys::of([Key::Core(k)]), 1 + core_ids(k)),
        None => ReadWriteSet::writes_map(params, None),
    }
}

fn node_deps(params: &Value, map: Option<&Map>) -> ReadWriteSet {
    let raw = params.get("layer").and_then(Value::as_u64).unwrap_or(0);
    ReadWriteSet::edits(node_keys(raw, map), 0)
}

fn flag_deps(params: &Value, map: Option<&Map>) -> ReadWriteSet {
    match parse_params::<SetFlag>(params) {
        Ok(SetFlag { core: Some(core), .. }) => match CoreKind::from_id(&core) {
            Some(k) => ReadWriteSet::edits(Keys::of([Key::Core(k)]), core_ids(k)),
            None => ReadWriteSet::writes_map(params, map),
        },
        Ok(SetFlag { layer: Some(raw), .. }) => ReadWriteSet::edits(node_keys(raw, map), 0),
        _ => ReadWriteSet::writes_map(params, map),
    }
}

fn add(tx: &mut Tx<'_>, _: &Authority, params: &Value) -> Result<Outcome, ToolError> {
    let p = parse_params::<AddLayer>(params)?;
    let core = core_kind(&p.core)?;
    let parent = p.parent.map(|raw| layer_id("parent", raw)).transpose()?;
    tx.map_with(core)?;
    let id = tx.allocate()?;
    // Where its group's own end, before it is there.
    let top = parent.and_then(|p| tx.map().ok()?.layer(core)?.block(p)).map(|b| b.end);
    tx.apply(Patch::NodeAdd { core, parent, name: p.name, group: p.group, id: LayerId(id) })?;
    // It comes on top of the whole list: into its group.
    if let Some(to) = top.filter(|&top| tx.map().ok().and_then(|m| m.layer(core)).is_some_and(|c| top + 1 < c.nodes.len())) {
        tx.apply(node_move(LayerId(id), to)?)?;
    }
    tx.report_id("layer", id)?;
    Ok(Outcome::value(json!({ "core": core.id(), "group": p.group })))
}

fn remove(tx: &mut Tx<'_>, _: &Authority, params: &Value) -> Result<Outcome, ToolError> {
    let p = parse_params::<LayerRef>(params)?;
    tx.apply(Patch::NodeRemove { id: layer_id("layer", p.layer)? })?;
    Ok(Outcome::value(json!({ "layer": p.layer })))
}

/// [`Patch::NodeMove`] of `id` to place `to`.
pub fn node_move(id: LayerId, to: usize) -> Result<Patch, ToolError> {
    let to = u32::try_from(to).map_err(|_| crate::invalid!("layer", "is past the most layers a core layer holds"))?;
    Ok(Patch::NodeMove { id, to })
}

fn move_node(tx: &mut Tx<'_>, _: &Authority, params: &Value) -> Result<Outcome, ToolError> {
    let p = parse_params::<MoveLayer>(params)?;
    let id = layer_id("layer", p.layer)?;
    let to = usize::try_from(p.to).map_err(|_| crate::invalid!("to", "is past the most layers a core layer holds"))?;
    let map = tx.map()?.clone();
    // One that is not there is refused as `doc` words it.
    let steps = match map.layers().iter().find(|c| c.node(id).is_some()) {
        Some(core) if (0..core.nodes.len()).contains(&to) => core.block_moves(id, to).map_err(|e| match e {
            DocError::GroupApart { .. } | DocError::OutOfRange { .. } => crate::invalid!("to", "is not a place beside a layer or group of the same group"),
            e => ToolError::from_explain(&e),
        })?,
        _ => vec![(id, to)],
    };
    for (id, to) in steps {
        tx.apply(node_move(id, to)?)?;
    }
    Ok(Outcome::value(json!({ "layer": p.layer, "to": p.to })))
}

fn target(p: &SetFlag) -> Result<Target, ToolError> {
    match (&p.core, p.layer) {
        (Some(core), None) => Ok(Target::Core(core_kind(core)?)),
        (None, Some(raw)) => Ok(Target::Node(layer_id("layer", raw)?)),
        _ => Err(crate::invalid!("core", "or `layer` must be given, not both")),
    }
}

/// Makes the core layer a flag is set on, where the map lacks it and `on` is not what it then has: a map keeps no layer that says nothing.
/// Whether there is anything to set.
fn ready(tx: &mut Tx<'_>, target: Target, on: bool, has: bool) -> Result<bool, ToolError> {
    let Target::Core(core) = target else { return Ok(true) };
    if tx.map()?.lacks_core(core) && on == has {
        return Ok(false);
    }
    tx.map_with(core).map(|_| true)
}

fn set_visible(tx: &mut Tx<'_>, _: &Authority, params: &Value) -> Result<Outcome, ToolError> {
    let p = parse_params::<SetFlag>(params)?;
    let target = target(&p)?;
    if ready(tx, target, p.on, true)? {
        tx.apply(Patch::Visible { target, visible: p.on })?;
    }
    Ok(Outcome::value(json!({ "visible": p.on })))
}

fn set_locked(tx: &mut Tx<'_>, _: &Authority, params: &Value) -> Result<Outcome, ToolError> {
    let p = parse_params::<SetFlag>(params)?;
    let target = target(&p)?;
    if ready(tx, target, p.on, false)? {
        tx.apply(Patch::Locked { target, locked: p.on })?;
    }
    Ok(Outcome::value(json!({ "locked": p.on })))
}

pub const SPECS: &[ToolSpec] = &[
    ToolSpec {
        id: "layer.add",
        title: "Add layer",
        summary: "Adds a user layer or group on top of a core layer, or on top of what is in a group.",
        beginner: "Add a new layer to draw on.",
        area: Area::Layer,
        modes: ModeSet::ALL,
        effects: Effects::EDITS,
        params: Params::of::<AddLayer>(),
        limits: ParamLimits::SMALL,
        status: Status::Ready,
        deps: add_deps,
        run: add,
    },
    ToolSpec {
        id: "layer.remove",
        title: "Remove layer",
        summary: "Removes an empty user layer or group: one with no objects and nothing inside it, that is not the layer its core layer adds to. A layer with content is refused.",
        beginner: "Delete an empty layer.",
        area: Area::Layer,
        modes: ModeSet::ALL,
        effects: Effects::EDITS.union(Effects::DESTRUCTIVE),
        params: Params::of::<LayerRef>(),
        limits: ParamLimits::SMALL,
        status: Status::Ready,
        deps: node_deps,
        run: remove,
    },
    ToolSpec {
        id: "layer.move",
        title: "Move layer",
        summary: "Moves a user layer or group, with everything in it, to another position among its core layer's nodes. A group's layers stay together: a position between those of a group it is not in, or outside its own, is refused.",
        beginner: "Move a layer up or down.",
        area: Area::Layer,
        modes: ModeSet::ALL,
        effects: Effects::EDITS,
        params: Params::of::<MoveLayer>(),
        limits: ParamLimits::SMALL,
        status: Status::Ready,
        deps: node_deps,
        run: move_node,
    },
    ToolSpec {
        id: "layer.set_visible",
        title: "Show or hide layer",
        summary: "Shows or hides a core layer or a user layer or group.",
        beginner: "Show or hide a layer.",
        area: Area::Layer,
        modes: ModeSet::ALL,
        effects: Effects::EDITS,
        params: Params::of::<SetFlag>(),
        limits: ParamLimits::SMALL,
        status: Status::Ready,
        deps: flag_deps,
        run: set_visible,
    },
    ToolSpec {
        id: "layer.set_locked",
        title: "Lock or unlock layer",
        summary: "Locks or unlocks a core layer or a user layer or group.",
        beginner: "Lock a layer so it cannot be changed, or unlock it.",
        area: Area::Layer,
        modes: ModeSet::ALL,
        effects: Effects::EDITS,
        params: Params::of::<SetFlag>(),
        limits: ParamLimits::SMALL,
        status: Status::Ready,
        deps: flag_deps,
        run: set_locked,
    },
];

fn check_core(core: &str) -> Result<(), ToolError> {
    if CoreKind::from_id(core).is_none() { Err(crate::invalid!("core", "is not a core layer id (such as world.land)")) } else { Ok(()) }
}

fn check_id(field: &'static str, id: u64) -> Result<(), ToolError> {
    if id == 0 { Err(crate::invalid!(field, "must be a layer id, which is never 0")) } else { Ok(()) }
}

/// `layer.add`'s parameters.
#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AddLayer {
    /// The core layer's id, such as `world.land`.
    pub core: String,
    /// At most 256 bytes.
    #[schemars(transform = crate::tools::describe_name)]
    pub name: String,
    /// The group to add it to; the core layer itself when left out.
    #[serde(default)]
    pub parent: Option<u64>,
    /// A group instead of a layer.
    #[serde(default)]
    pub group: bool,
}

impl ParamType for AddLayer {
    fn check(&self) -> Result<(), ToolError> {
        check_core(&self.core)?;
        check_name("name", &self.name, false, fantasymapcraft_doc::layer::MAX_NAME)?;
        self.parent.map_or(Ok(()), |p| check_id("parent", p))
    }
}

/// A user layer or group, by id.
#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LayerRef {
    /// User layer or group ID from map-describe.
    pub layer: u64,
}

impl ParamType for LayerRef {
    fn check(&self) -> Result<(), ToolError> {
        check_id("layer", self.layer)
    }
}

/// `layer.move`'s parameters.
#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MoveLayer {
    /// User layer or group ID from map-describe.
    pub layer: u64,
    /// The new position among the core layer's nodes, from 0 (bottom): of a group its own, what is in it following.
    pub to: u32,
}

impl ParamType for MoveLayer {
    fn check(&self) -> Result<(), ToolError> {
        check_id("layer", self.layer)?;
        if u64::from(self.to) >= MAX_LAYER_NODES { Err(crate::invalid!("to", "is past the most layers a core layer holds")) } else { Ok(()) }
    }
}

/// `layer.set_visible`'s and `layer.set_locked`'s parameters: a core layer (`core`) or a user
/// layer or group (`layer`), exactly one of them.
#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SetFlag {
    /// Core layer ID; give either core or layer, not both.
    #[serde(default)]
    pub core: Option<String>,
    /// User layer or group ID from map-describe.
    #[serde(default)]
    pub layer: Option<u64>,
    /// True to enable the named flag, false to disable it.
    pub on: bool,
}

impl ParamType for SetFlag {
    fn check(&self) -> Result<(), ToolError> {
        match (&self.core, self.layer) {
            (Some(core), None) => check_core(core),
            (None, Some(layer)) => check_id("layer", layer),
            _ => Err(crate::invalid!("core", "or `layer` must be given, not both")),
        }
    }
}
