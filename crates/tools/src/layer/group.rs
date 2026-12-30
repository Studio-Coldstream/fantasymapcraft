//! `layer.group` (R5 V3a; E1.3, D54, D53 Q2): the selected objects gathered into a new group in
//! each core layer they are in, one transaction, so one undo step.
//!
//! Groups hold user layers, not objects, and never span core layers (D53 Q2), so each core layer
//! the selection touches gets one **group** holding one **user layer** of the same name. It goes
//! under the deepest group holding every layer the selection touched there (the core layer itself
//! when none does), directly above the branch of it that holds the topmost of them ([`spot`]), so
//! no member gains a group's opacity, visibility or lock it did not have. The objects move into that layer in stacking order, each keeping its id and content, by `format`'s
//! `ObjectRemove` and `ObjectRestore` (no new patch); no object changes core layer.
//!
//! **What groups** ([`groupable`], the one list, which the editor shares): placed symbols, lines
//! (rivers and routes), labels, realms, the compass and the scale bar. Painted land, water and marks,
//! fill areas and their symbols (tombstones too), road junctions and the frame are refused by name,
//! and so is a locked object or one in a locked layer, group or core layer: any refused member
//! refuses the whole command before anything is staged.
//!
//! **Bounds.** At most `object::MAX_IDS` objects. The edit, its undo and its redo (as History writes
//! them, `format::diff`) must each fit the session's edit limit, an object past one record in parts
//! (multi-record groups), or nothing is committed. A group that would nest deeper than
//! `doc::layer::MAX_GROUP_DEPTH`, or pass a core layer's `MAX_LAYER_NODES`, is refused by `doc`'s
//! check of the tree (rare, D138).
//!
//! **Fills** (D110). A fill that keeps to or off a layer reads its members, so moving objects out of
//! that layer makes it due: it re-arranges as the grouping commits, in the same undo step (the
//! engine's dependents run inside every edit's transaction).

use std::collections::{BTreeMap, BTreeSet};

use fantasymapcraft_base::{Message, ObjectId};
use fantasymapcraft_doc::{CoreLayer, Decoration, LayerId, Map, PaintedKind, Payload};
use fantasymapcraft_engine::tool::{Area, Effects, ModeSet, Outcome, ParamLimits, ParamType, Params, Status, ToolSpec, parse_params};
use fantasymapcraft_engine::tools::check_name;
use fantasymapcraft_engine::{Authority, EditCost, Key, Keys, ReadWriteSet, ToolError, Tx};
use fantasymapcraft_format::{Patch, diff};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};

use super::lit;
use crate::object::{id, ids};
use crate::object_edit::{places, unlocked};

pub(super) const SPEC: ToolSpec = ToolSpec {
    id: "layer.group",
    title: "Group objects",
    summary: "Gathers objects into a new group, one per core layer they are in, each holding one layer of the given name above the topmost layer they came from, in one undo step; returns each group's and layer's id. Placed symbols, rivers, routes, labels, realms, the compass and the scale bar group. Painted land, water and marks, fill areas and their symbols, junctions and the frame are refused, and so are locked objects and objects in locked layers: one refused object refuses them all.",
    beginner: "Put the selected things in a group of their own.",
    area: Area::Layer,
    modes: ModeSet::ALL,
    effects: Effects::EDITS,
    params: Params::of::<Group>(),
    limits: ParamLimits::SMALL,
    status: Status::Ready,
    deps: group_deps,
    run: group,
};

/// `layer.group`'s parameters.
#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Group {
    /// 1 to 1024 objects.
    pub ids: Vec<u64>,
    /// The name of each new group and of the layer in it: 1 to 256 bytes once trimmed.
    #[schemars(transform = fantasymapcraft_engine::tools::describe_name)]
    pub name: String,
}

impl ParamType for Group {
    fn check(&self) -> Result<(), ToolError> {
        ids(&self.ids, false)?;
        check_name("name", &self.name, true, fantasymapcraft_doc::layer::MAX_NAME)
    }
}

/// Why an object of this payload is not grouped, naming it by `{id}`; `None` for the kinds
/// `layer.group` takes (see the [module](self) docs).
fn refusal(payload: &Payload) -> Option<&'static str> {
    match payload {
        Payload::Instance { placement, .. } if placement.tombstone => Some("Object {id} is a tombstone (a deleted symbol of a fill), which cannot be grouped."),
        Payload::Instance { area: Some(_), .. } => Some(
            "Object {id} is a symbol of a fill, stands in a street's row or a quarter, or is a tower or gate of a wall, which cannot be grouped: it stays with the others.",
        ),
        Payload::Instance { .. } | Payload::Line(_) | Payload::Label(_) | Payload::Realm(_) | Payload::Surface(_) => None,
        Payload::Decoration(Decoration::ScaleBar(_) | Decoration::PlaceKey(_) | Decoration::Title(_)) => None,
        Payload::Painted { kind: PaintedKind::Region, .. } => Some("Object {id} is painted land or water, which cannot be grouped."),
        Payload::Painted { kind: PaintedKind::MarkGroup, .. } => Some("Object {id} is a group of painted marks, which cannot be grouped."),
        Payload::FillArea(_) => Some("Object {id} is a fill area, which cannot be grouped: its symbols stay with it."),
        Payload::Quarter(_) => Some("Object {id} is a quarter, which cannot be grouped: its houses stay with it."),
        Payload::Wall(_) => Some("Object {id} is a town wall, which cannot be grouped: its towers and gates stay with it."),
        Payload::Junction(_) => Some("Object {id} is a road junction, which cannot be grouped: it exists only where roads meet."),
        Payload::Decoration(Decoration::Frame(_)) => Some("Object {id} is the map's frame, which cannot be grouped."),
        Payload::Biome(_) => Some("Object {id} is a biome, which cannot be grouped: it is the land's colour."),
        // A kind added later is refused until grouping it is decided.
        _ => Some("Object {id} is of a kind that cannot be grouped yet."),
    }
}

/// Whether `layer.group` takes an object of this payload (locks aside): the one list, shared by
/// the command and the editor.
pub fn groupable(payload: &Payload) -> bool {
    refusal(payload).is_none()
}

/// Reads and writes each named object and the core layers holding them (found in one walk), and
/// takes two ids, a group and a layer, per core layer.
fn group_deps(p: &Value, map: Option<&Map>) -> ReadWriteSet {
    let Ok(p) = parse_params::<Group>(p) else { return ReadWriteSet::default() };
    let named: BTreeSet<ObjectId> = p.ids.iter().filter_map(|&raw| id(raw).ok()).collect();
    let mut keys = Keys::NONE;
    for &o in &named {
        keys.insert(Key::Object(o));
    }
    let mut cores = 0;
    for core in map.map(Map::layers).unwrap_or_default() {
        if core.nodes.iter().flat_map(|n| n.objects()).any(|o| named.contains(o)) {
            keys.insert(Key::Core(core.kind));
            cores += 2;
        }
    }
    ReadWriteSet::edits(keys, cores)
}

/// Where a core layer's new group goes: the deepest group holding every `touched` layer (`None`:
/// the core layer itself), and the index of the last node of its branch holding the topmost
/// touched layer (that layer, or the group of it the holder holds, with all its descendants). A parent comes before its children (`doc` checks it), so each walk up ends.
fn spot(core: &CoreLayer, touched: &BTreeSet<LayerId>) -> Option<(Option<LayerId>, usize)> {
    let tree: Vec<(LayerId, Option<LayerId>)> = core.nodes.iter().map(|n| (n.id, n.parent)).collect();
    let parent: BTreeMap<LayerId, Option<LayerId>> = tree.iter().copied().collect();
    let up = |n: &LayerId| parent.get(n).copied().flatten();
    let mut common: Option<Vec<LayerId>> = None;
    for t in touched {
        // The groups `t` is in, outermost first.
        let mut groups: Vec<LayerId> = std::iter::successors(up(t), up).collect();
        groups.reverse();
        common = Some(match common {
            None => groups,
            Some(c) => c.into_iter().zip(groups).take_while(|(a, b)| a == b).map(|(a, _)| a).collect(),
        });
    }
    let holder = common?.last().copied();
    let top = tree.iter().rev().find(|(n, _)| touched.contains(n))?.0;
    let branch = std::iter::successors(Some(top), up).find(|n| up(n) == holder)?;
    Some((holder, core.block(branch)?.end.checked_sub(1)?))
}

/// Refuses an edit whose patches from `from` to `to`, as History writes them, pass `limit`.
pub(crate) fn fits(from: &Map, to: &Map, limit: usize) -> Result<(), ToolError> {
    let mut cost = EditCost::new();
    for p in &diff(from, to).map_err(|e| ToolError::from_explain(&e))? {
        cost.add(p);
    }
    cost.check(limit)
}

fn group(tx: &mut Tx<'_>, _: &Authority, params: &Value) -> Result<Outcome, ToolError> {
    let p = parse_params::<Group>(params)?;
    let name = p.name.trim().to_owned();
    let limit = tx.edit_limit();
    let before = tx.map()?.clone();
    let found = places(&before, &p.ids)?;
    // Every member checked, by name, before anything is staged.
    for &raw in &p.ids {
        let object = id(raw)?;
        let Some(&(_, core, node)) = found.get(&object) else { continue };
        let o = unlocked(&before, core, node, object, "Object {id} is locked. Unlock it to group it.")?;
        if let Some(text) = refusal(o.payload()) {
            return Err(ToolError::Failed(Message::new(text).with("id", lit(raw.to_string()))));
        }
        if tx.cancel().is_cancelled() {
            return Err(ToolError::Cancelled);
        }
    }
    // In the map's stacking order: core layers bottom first, each one's objects bottom first.
    let mut members: Vec<_> = found.iter().map(|(&o, &(order, core, node))| (order, core, node.id, o)).collect();
    members.sort_by_key(|m| m.0);
    let (mut patches, mut groups) = (Vec::new(), Vec::new());
    for chunk in members.chunk_by(|a, b| a.1.kind == b.1.kind) {
        let Some(&(_, core, ..)) = chunk.first() else { continue };
        let touched: BTreeSet<LayerId> = chunk.iter().map(|m| m.2).collect();
        let Some((holder, last)) = spot(core, &touched) else { continue };
        // Preserve the chain removed by moving into the new layer. The common holder and
        // its ancestors remain in place, and map scale is independent of grouping.
        let chain = |id| {
            let mut factor = 1.0;
            let mut at = Some(id);
            while at != holder {
                let Some(node) = at.and_then(|id| core.node(id)) else { break };
                factor *= node.size_multiplier.unwrap_or(1.0);
                at = node.parent;
            }
            factor
        };
        // Products of the same factors formed along different paths can differ in the last
        // bits, so sizes count as equal within a relative tolerance.
        let same = |a: f64, b: f64| (a - b).abs() <= 1e-9 * a.abs().max(b.abs());
        let multiplier = chain(chunk[0].2);
        if chunk.iter().any(|m| !same(chain(m.2), multiplier)) {
            return Err(ToolError::Failed(Message::new(
                "These objects have different layer or group size multipliers. Set their sizes the same first, then group them.",
            )));
        }
        let multiplier = if same(multiplier, 0.1) {
            0.1
        } else if same(multiplier, 10.0) {
            10.0
        } else {
            multiplier
        };
        if !(0.1..=10.0).contains(&multiplier) {
            return Err(ToolError::Failed(Message::new(
                "Grouping would need a size multiplier outside 0.1 to 10. Adjust the enclosing layer or group sizes first, then group them.",
            )));
        }
        // Each is added on top of the core layer's list, then moved down to just above the branch
        // (unless it is on top), the group first, so each step is a valid list.
        let down = last + 1 < core.nodes.len();
        let at = |to: usize| u32::try_from(to).map_err(|_| too_many());
        let (group, layer) = (LayerId(tx.allocate()?), LayerId(tx.allocate()?));
        patches.push(Patch::NodeAdd { core: core.kind, parent: holder, name: name.clone(), group: true, id: group });
        if down {
            patches.push(Patch::NodeMove { id: group, to: at(last + 1)? });
        }
        patches.push(Patch::NodeAdd { core: core.kind, parent: Some(group), name: name.clone(), group: false, id: layer });
        if down {
            patches.push(Patch::NodeMove { id: layer, to: at(last + 2)? });
        }
        if multiplier != 1.0 {
            patches.push(Patch::NodeSizeMultiplier { id: layer, scale: Some(multiplier) });
        }
        for (index, &(.., object)) in chunk.iter().enumerate() {
            let content =
                before.object(object).map(|o| o.content().clone()).ok_or(fantasymapcraft_engine::invalid!("ids", "names an object that does not exist"))?;
            let index = u32::try_from(index).map_err(|_| too_many())?;
            patches.push(Patch::ObjectRemove { id: object });
            patches.push(Patch::ObjectRestore { layer, index, id: object, content });
        }
        groups.push(json!({ "core": core.kind.id(), "group": group.0.raw(), "layer": layer.0.raw() }));
    }
    let mut cost = EditCost::new();
    for patch in &patches {
        cost.add(patch).check(limit)?;
    }
    for patch in patches {
        tx.apply(patch)?;
    }
    // Its undo and redo as History writes them; a refusal drops the staging whole.
    fits(tx.map()?, &before, limit)?;
    fits(&before, tx.map()?, limit)?;
    Ok(Outcome::value(json!({ "grouped": p.ids, "name": name, "groups": groups })))
}

fn too_many() -> ToolError {
    fantasymapcraft_engine::invalid!("ids", "holds more than a layer can")
}
