//! `layer.reorder` (R5 V3a; C11, R8): a user layer or group, with all its descendants, moved
//! directly above or below a sibling (a node with the same parent) and its descendants.
//!
//! A core layer's tree is a flat list, drawn in list order, in which a group's descendants follow it
//! directly (`doc::layer`). The move is several `NodeMove`s in one transaction, one undo step
//! (`CoreLayer::block_moves`); only the node and its descendants move.
//!
//! A lock on the node, a group it is in, its core layer or any of its descendants refuses, named, before
//! anything is staged; the sibling's lock does not, as it is not moved.

use fantasymapcraft_engine::tool::{Area, Effects, ModeSet, Outcome, ParamLimits, ParamType, Params, Status, ToolSpec, parse_params};
use fantasymapcraft_engine::tools::layer::node_move;
use fantasymapcraft_engine::{Authority, ToolError, Tx};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};

use super::{core_of, layer_param, lit, lock, node_deps};
use fantasymapcraft_base::Message;

pub(super) const SPEC: ToolSpec = ToolSpec {
    id: "layer.reorder",
    title: "Reorder layer",
    summary: "Moves a user layer or group, with everything in it, directly above or below another in the same group (or both at the top of their core layer), in one undo step. A locked layer or group, or one with a locked layer inside, is refused.",
    beginner: "Move a layer above or below another.",
    area: Area::Layer,
    modes: ModeSet::ALL,
    effects: Effects::EDITS,
    params: Params::of::<Reorder>(),
    limits: ParamLimits::SMALL,
    status: Status::Ready,
    deps: node_deps,
    run: reorder,
};

/// Which side of the sibling the node goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Side {
    /// Drawn over it.
    Above,
    /// Drawn under it.
    Below,
}

/// `layer.reorder`'s parameters.
#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Reorder {
    /// The user layer or group to move, by id.
    pub layer: u64,
    /// The user layer or group it goes beside: in the same group, or both at the top level.
    pub sibling: u64,
    /// Place this layer above or below its sibling.
    pub place: Side,
}

impl ParamType for Reorder {
    fn check(&self) -> Result<(), ToolError> {
        layer_param("layer", self.layer)?;
        layer_param("sibling", self.sibling)?;
        if self.layer == self.sibling {
            return Err(fantasymapcraft_engine::invalid!("sibling", "must be another layer or group than `layer`"));
        }
        Ok(())
    }
}

fn reorder(tx: &mut Tx<'_>, _: &Authority, params: &Value) -> Result<Outcome, ToolError> {
    let p = parse_params::<Reorder>(params)?;
    let map = tx.map()?;
    let (id, core) = core_of(map, "layer", p.layer)?;
    // An unknown sibling is said as such; one elsewhere in the map is not beside the node.
    let (sibling, _) = core_of(map, "sibling", p.sibling)?;
    let parent = core.node(id).map(|n| n.parent);
    if core.node(sibling).map(|n| n.parent) != parent {
        return Err(fantasymapcraft_engine::invalid!("sibling", "must be a user layer or group in the same group as `layer`"));
    }
    let missing = || fantasymapcraft_engine::invalid!("sibling", "must be a user layer or group in the same group as `layer`");
    let (own, theirs) = core.block(id).zip(core.block(sibling)).ok_or_else(missing)?;
    // The node's lock, its groups' and its core layer's, then any inside it.
    if let Some(why) = core.nodes.get(own.clone()).unwrap_or_default().iter().find_map(|n| lock(core, n.id)) {
        return Err(ToolError::Failed(why));
    }
    // Its place once it is taken out: those over it are then that much lower.
    let to = if p.place == Side::Above { theirs.end } else { theirs.start };
    let to = if own.start < theirs.start { to - own.len() } else { to };
    let planned = core.block_moves(id, to).map_err(|e| ToolError::from_explain(&e))?;
    for &(n, to) in &planned {
        tx.apply(node_move(n, to)?)?;
    }
    let place = if p.place == Side::Above { "above" } else { "below" };
    let mut outcome = Outcome::value(json!({ "layer": p.layer, "sibling": p.sibling, "place": place, "moved": planned.len() }));
    if planned.is_empty() {
        outcome.notices.push(Message::new("It is there already; nothing changed.").with("layer", lit(p.layer.to_string())));
    }
    Ok(outcome)
}
