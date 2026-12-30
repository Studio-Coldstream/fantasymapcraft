//! The layer commands of `tools`: a user layer's or group's opacity, name and place, and groups
//! made from a selection. Each is one transaction, so one undo step, and refuses under a lock (D54,
//! D94 (a)): the node, a group it is in or its core layer, named by kind and name with the ids as
//! fields, before anything is staged.
//!
//! - `layer.set_opacity` (R5 LO1; E1.4, N-S-06): applied to the composed layer or group, never to
//!   each object in it (`derive`'s `build/layers.rs`), so it changes the picture and no object's
//!   bytes. Core layers have none. A whole percent from 0 to 100, checked before admission; 0
//!   draws nothing without hiding the layer.
//! - `layer.rename` (R5 V3a; E1.4): a user layer or group, the name trimmed, 1 to `MAX_NAME` bytes.
//! - `layer.reorder` ([`reorder`], R5 V3a): a node with all its descendants, beside a sibling.
//! - `layer.group` ([`group`], R5 V3a; E1.3, D54): a group per core layer the selection touches;
//!   [`groupable`] is the one list of the kinds it takes, for the command and the editor.
//!
//! **Status.** R5 LO1 is drawn by `derive`; R5 V3a's commands are headless: the Layers panel
//! and Group's key are the editor's (V3e, V3f). There is no ungroup (undo covers it), and no
//! command chooses where new content goes.

pub mod group;
pub mod reorder;

pub(crate) use group::fits;
pub use group::groupable;

use fantasymapcraft_base::{Arg, Message};
use fantasymapcraft_doc::layer::{FULL_OPACITY, MAX_GROUP_DEPTH};
use fantasymapcraft_doc::{CoreLayer, LayerId, Map, NodeKind};
use fantasymapcraft_engine::tool::{Area, Effects, ModeSet, Outcome, ParamLimits, ParamType, Params, Status, ToolSpec, parse_params};
use fantasymapcraft_engine::tools::check_name;
use fantasymapcraft_engine::{Authority, Key, Keys, ReadWriteSet, ToolError, Tx};
use fantasymapcraft_format::Patch;
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};

pub const SPECS: &[ToolSpec] = &[
    group::SPEC,
    ToolSpec {
        id: "layer.set_size_multiplier",
        title: "Set size multiplier",
        summary: "Sets a layer or group size multiplier from 0.1 to 10, multiplying nested sizes and re-spacing unlocked fills in one undo step. Locked fills are held and reported.",
        beginner: "Change symbol and name sizes in a layer or group.",
        area: Area::Layer,
        modes: ModeSet::ALL,
        effects: Effects::EDITS,
        params: Params::of::<SetSizeMultiplier>(),
        limits: ParamLimits::SMALL,
        status: Status::Ready,
        deps: crate::map_scale::deps,
        run: set_size_multiplier,
    },
    RENAME,
    reorder::SPEC,
    ToolSpec {
        id: "layer.set_opacity",
        title: "Set layer opacity",
        summary: "Sets a user layer's or group's opacity, 0 to 100 percent, applied to the layer as a whole: overlapping objects in it do not show through each other.",
        beginner: "Fade a layer so what is under it shows through.",
        area: Area::Layer,
        modes: ModeSet::ALL,
        effects: Effects::EDITS,
        params: Params::of::<SetOpacity>(),
        limits: ParamLimits::SMALL,
        status: Status::Ready,
        deps: node_deps,
        run: set_opacity,
    },
];

const RENAME: ToolSpec = ToolSpec {
    id: "layer.rename",
    title: "Rename layer",
    summary: "Gives a user layer or group a new name (trimmed, 1 to 256 bytes) in one undo step; a locked layer or group, one in a locked group or a locked core layer is refused.",
    beginner: "Change a layer's name.",
    area: Area::Layer,
    modes: ModeSet::ALL,
    effects: Effects::EDITS,
    params: Params::of::<Rename>(),
    limits: ParamLimits::SMALL,
    status: Status::Ready,
    deps: node_deps,
    run: rename,
};

/// `layer.set_opacity`'s parameters.
#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SetOpacity {
    /// The user layer or group, by id.
    pub layer: u64,
    /// Whole percent, 0 (nothing drawn) to 100 (opaque).
    #[schemars(range(max = 100))]
    pub opacity: u8,
}

impl ParamType for SetOpacity {
    fn check(&self) -> Result<(), ToolError> {
        layer_param("layer", self.layer)?;
        if self.opacity > FULL_OPACITY {
            return Err(fantasymapcraft_engine::invalid!("opacity", "must be a whole percent from 0 to 100"));
        }
        Ok(())
    }
}

/// `layer.rename`'s parameters.
#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Rename {
    /// The user layer or group, by id.
    pub layer: u64,
    /// Its new name: 1 to 256 bytes once trimmed.
    #[schemars(transform = fantasymapcraft_engine::tools::describe_name)]
    pub name: String,
}

impl ParamType for Rename {
    fn check(&self) -> Result<(), ToolError> {
        layer_param("layer", self.layer)?;
        check_name("name", &self.name, true, fantasymapcraft_doc::layer::MAX_NAME)
    }
}

/// Refuses layer id 0 in parameter `field`.
pub(crate) fn layer_param(field: &'static str, raw: u64) -> Result<(), ToolError> {
    if raw == 0 { Err(fantasymapcraft_engine::invalid!(field, "must be a layer id, which is never 0")) } else { Ok(()) }
}

/// The core layer holding node `id`, with the node.
pub(crate) fn place(map: &Map, id: LayerId) -> Option<&CoreLayer> {
    map.layers().iter().find(|c| c.node(id).is_some())
}

/// Reads and writes the core layer holding node `layer` (its tree and locks); the whole map when it
/// is not there, and the edit is refused.
pub(crate) fn node_deps(params: &Value, map: Option<&Map>) -> ReadWriteSet {
    let raw = params.get("layer").and_then(Value::as_u64).unwrap_or(0);
    match map.zip(fantasymapcraft_engine::tools::layer_id("layer", raw).ok()).and_then(|(m, id)| place(m, id)) {
        Some(core) => ReadWriteSet::edits(Keys::of([Key::Core(core.kind)]), 0),
        None => ReadWriteSet::writes_map(params, map),
    }
}

pub(crate) fn lit(s: impl Into<String>) -> Arg {
    Arg::Literal(s.into())
}

/// The lock that refuses an edit of node `id` (D54), named for people by kind and name (its core
/// layer's, its own or a group's it is in), with the ids as fields for agents (`layer`, `group`).
pub(crate) fn lock(core: &CoreLayer, id: LayerId) -> Option<Message> {
    let raw = |l: LayerId| lit(l.0.raw().to_string());
    if core.locked {
        return Some(Message::new("The {core} layer is locked.").with("core", lit(core.kind.english_name())).with("layer", raw(id)));
    }
    let node = core.node(id)?;
    let group = matches!(node.kind, NodeKind::Group);
    let mut at = Some(node);
    // A node is inside at most MAX_GROUP_DEPTH groups; the bound only keeps the walk finite.
    for _ in 0..=MAX_GROUP_DEPTH {
        let n = at?;
        if n.locked {
            let message = match (n.id == id, group) {
                (true, true) => Message::new("The group “{name}” is locked."),
                (true, false) => Message::new("The layer “{name}” is locked."),
                (false, true) => Message::new("The group “{name}” is in the group “{locked}”, which is locked."),
                (false, false) => Message::new("The layer “{name}” is in the group “{locked}”, which is locked."),
            };
            let message = message.with("name", Arg::Text(node.name.clone())).with("layer", raw(id));
            return Some(if n.id == id { message } else { message.with("locked", Arg::Text(n.name.clone())).with("group", raw(n.id)) });
        }
        at = n.parent.and_then(|p| core.node(p));
    }
    None
}

fn set_opacity(tx: &mut Tx<'_>, _: &Authority, params: &Value) -> Result<Outcome, ToolError> {
    let p = parse_params::<SetOpacity>(params)?;
    let (id, core) = core_of(tx.map()?, "layer", p.layer)?;
    if let Some(why) = lock(core, id) {
        return Err(ToolError::Failed(why));
    }
    let group = core.node(id).is_some_and(|n| matches!(n.kind, NodeKind::Group));
    tx.apply(Patch::NodeOpacity { id, opacity: p.opacity })?;
    Ok(Outcome::value(json!({ "layer": p.layer, "group": group, "opacity": p.opacity })))
}

/// The core layer holding user layer or group `raw` (parameter `field`), refused when it is not
/// one of this map's.
pub(crate) fn core_of<'a>(map: &'a Map, field: &'static str, raw: u64) -> Result<(LayerId, &'a CoreLayer), ToolError> {
    let id = fantasymapcraft_engine::tools::layer_id(field, raw)?;
    place(map, id).map(|core| (id, core)).ok_or(fantasymapcraft_engine::invalid!(field, "is not a user layer or group of this map"))
}

fn rename(tx: &mut Tx<'_>, _: &Authority, params: &Value) -> Result<Outcome, ToolError> {
    let p = parse_params::<Rename>(params)?;
    let name = p.name.trim();
    let (id, core) = core_of(tx.map()?, "layer", p.layer)?;
    if let Some(why) = lock(core, id) {
        return Err(ToolError::Failed(why));
    }
    let node = core.node(id).ok_or(fantasymapcraft_engine::invalid!("layer", "is not a user layer or group of this map"))?;
    let (group, changed) = (matches!(node.kind, NodeKind::Group), node.name != name);
    if changed {
        tx.apply(Patch::NodeRename { id, name: name.to_owned() })?;
    }
    let mut outcome = Outcome::value(json!({ "layer": p.layer, "group": group, "name": name, "changed": changed }));
    if !changed {
        outcome.notices.push(Message::new("It already has that name; nothing changed.").with("layer", lit(p.layer.to_string())));
    }
    Ok(outcome)
}

#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SetSizeMultiplier {
    /// User layer or group ID from map-describe.
    pub layer: u64,
    /// A finite factor from 0.1 to 10.
    #[schemars(range(min = 0.1, max = 10.0))]
    pub multiplier: f64,
}
impl ParamType for SetSizeMultiplier {
    fn check(&self) -> Result<(), ToolError> {
        layer_param("layer", self.layer)?;
        if !self.multiplier.is_finite() || !(0.1..=10.0).contains(&self.multiplier) {
            return Err(fantasymapcraft_engine::invalid!("multiplier", "must be finite and from 0.1 to 10"));
        }
        Ok(())
    }
}
fn set_size_multiplier(tx: &mut Tx<'_>, _: &Authority, params: &Value) -> Result<Outcome, ToolError> {
    let p = parse_params::<SetSizeMultiplier>(params)?;
    let (id, core) = core_of(tx.map()?, "layer", p.layer)?;
    if let Some(why) = lock(core, id) {
        return Err(ToolError::Failed(why));
    }
    if core.node(id).is_some_and(|n| n.size_multiplier == Some(p.multiplier)) {
        return Ok(Outcome::value(json!({"layer":p.layer,"multiplier":p.multiplier,"changed":false})));
    }
    let candidate = tx.map()?.with_node_size_multiplier(id, Some(p.multiplier)).map_err(|e| ToolError::from_explain(&e))?;
    let spent = crate::map_scale::check_sizes(tx, &candidate)?;
    let layers = core
        .nodes
        .iter()
        .filter(|n| {
            let mut at = Some(*n);
            for _ in 0..=MAX_GROUP_DEPTH {
                let Some(n) = at else { break };
                if n.id == id {
                    return true;
                }
                at = n.parent.and_then(|p| core.node(p));
            }
            false
        })
        .map(|n| n.id)
        .collect();
    tx.apply(Patch::NodeSizeMultiplier { id, scale: Some(p.multiplier) })?;
    let mut out = crate::scatter::rescale_layers(tx, spent, Some(&layers))?;
    out.value["layer"] = p.layer.into();
    out.value["multiplier"] = p.multiplier.into();
    out.value["changed"] = true.into();
    Ok(out)
}
