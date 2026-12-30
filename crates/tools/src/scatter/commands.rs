//! The adaptive fills' commands (R5 AD1a, D110, D117): `scatter.adapt` (switch fills, or every
//! fill in a layer, on or off: the layer row's switch), `scatter.adapting` (whether a layer's fills
//! are on, off or mixed), `scatter.link` and `scatter.unlink` (one source more or less), and
//! `scatter.release` ("let it adapt again": overrides and tombstones cleared). Each is one
//! transaction and one undo step and refuses a lock (D54) by name. Switching a fill on, linking
//! or unlinking an adapting one and releasing derive it again whole, keeping pins and tombstones;
//! switched off, a fill only stores what changed. "Re-arrange now" is `scatter.rederive`.

use std::collections::BTreeSet;

use fantasymapcraft_base::{Message, ObjectId};
use fantasymapcraft_doc::{FillArea, FillSource, LayerId, Map, ObjectContent, Payload, PlacementOverrides, SourceRef, SourceRole};
use fantasymapcraft_engine::tool::{Outcome, ParamType, parse_params};
use fantasymapcraft_engine::{Authority, Key, Keys, ReadWriteSet, ToolError, Tx};
use fantasymapcraft_format::Patch;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::sources::{check_given, in_layer};
use super::{
    Locks, MAX_PLACED, MAX_SOURCES, SourceParam, UpdateScatter, adapt, again_keys, again_patches, again_said, budget, check_sources, compute_again, deps_of,
    fill_of, given_sources, instances_of, object_lock, resolve_again,
};
use crate::line::lit;
use crate::object::id;

/// The most fills one `scatter.adapt` switches.
pub const MAX_ADAPT: usize = 64;

/// `scatter.adapt`'s parameters: some fills, or every fill in a layer, switched on or off.
#[derive(Clone, Debug, Default, PartialEq, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AdaptScatter {
    /// 1 to 64 fill areas. Give this or `layer`.
    #[serde(default)]
    pub fills: Option<Vec<u64>>,
    /// A user layer or group: every fill in it and below it (at most 64).
    #[serde(default)]
    pub layer: Option<u64>,
    /// On: the fills re-arrange when what they keep to or off changes, and are derived again once
    /// now, keeping pins and tombstones. Off: they are frozen as they are.
    pub on: bool,
}

/// `scatter.adapting`'s parameters.
#[derive(Clone, Debug, Default, PartialEq, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AdaptingScatter {
    /// A user layer or group.
    pub layer: u64,
}

/// How a linked source is read.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum LinkRole {
    /// Symbols stay on it.
    Bound,
    /// Symbols keep off it.
    Avoid,
}

/// `scatter.link`'s and `scatter.unlink`'s parameters.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LinkScatter {
    /// The fill area.
    pub fill: u64,
    /// Source role: bound to stay on its shapes, avoid to keep off them.
    pub role: LinkRole,
    /// The source: an object, a user layer or group, or a core layer.
    pub of: SourceParam,
}

/// `scatter.release`'s parameters.
#[derive(Clone, Debug, Default, PartialEq, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ReleaseScatter {
    /// The fill area.
    pub fill: u64,
    /// Its instances to release, 1 to 16,384; every instance it has kept by hand when left out.
    #[serde(default)]
    pub instances: Option<Vec<u64>>,
}

impl ParamType for AdaptScatter {
    fn check(&self) -> Result<(), ToolError> {
        match (&self.fills, self.layer) {
            (Some(f), None) => {
                if !(1..=MAX_ADAPT).contains(&f.len()) {
                    return Err(fantasymapcraft_engine::invalid!("fills", "must name 1 to 64 fills"));
                }
                f.iter().try_for_each(|&raw| id(raw).map(drop))
            }
            (None, Some(raw)) => id(raw).map(drop),
            _ => Err(fantasymapcraft_engine::invalid!("fills", "or `layer` must be given, one of them")),
        }
    }
}

impl ParamType for AdaptingScatter {
    fn check(&self) -> Result<(), ToolError> {
        id(self.layer).map(drop)
    }
}

impl ParamType for LinkScatter {
    fn check(&self) -> Result<(), ToolError> {
        id(self.fill)?;
        check_sources(std::slice::from_ref(&self.of), &[])
    }
}

impl ParamType for ReleaseScatter {
    fn check(&self) -> Result<(), ToolError> {
        id(self.fill)?;
        if let Some(ids) = &self.instances {
            if !(1..=MAX_PLACED).contains(&ids.len()) {
                return Err(fantasymapcraft_engine::invalid!("instances", "must name 1 to 16384 instances"));
            }
            ids.iter().try_for_each(|&raw| id(raw).map(drop))?;
        }
        Ok(())
    }
}

/// The fills in user layer or group `raw`, and below it, by id.
fn fills_in(map: &Map, raw: u64) -> Result<Vec<ObjectId>, ToolError> {
    let layer = LayerId(id(raw)?);
    let objects =
        in_layer(map, layer).ok_or_else(|| ToolError::Failed(Message::new("Layer {layer} is not in this map.").with("layer", lit(raw.to_string()))))?;
    let mut fills: Vec<ObjectId> = objects.into_iter().filter(|&o| matches!(map.object(o).map(|o| o.payload()), Some(Payload::FillArea(_)))).collect();
    fills.sort();
    Ok(fills)
}

fn targets(map: &Map, p: &AdaptScatter) -> Result<Vec<ObjectId>, ToolError> {
    let mut out = match (&p.fills, p.layer) {
        (Some(f), _) => f.iter().map(|&raw| id(raw)).collect::<Result<Vec<_>, _>>()?,
        (None, Some(raw)) => fills_in(map, raw)?,
        (None, None) => Vec::new(),
    };
    out.sort();
    out.dedup();
    if out.len() > MAX_ADAPT {
        return Err(ToolError::Failed(
            Message::new("This layer holds {count} fills, more than one switch sets ({max}): switch its groups or fills one by one.")
                .with("count", lit(out.len().to_string()))
                .with("max", lit(MAX_ADAPT.to_string())),
        ));
    }
    Ok(out)
}

/// Fill `fill` derived again whole on the map `tx` stages, keeping pins and tombstones: its
/// report, and what to say.
fn rederive_whole(tx: &mut Tx<'_>, fill: ObjectId) -> Result<(Value, Vec<Message>), ToolError> {
    let map = tx.map()?.clone();
    let r = resolve_again(&map, tx.loaded(), &UpdateScatter { fill: fill.raw(), ..UpdateScatter::default() }, None, tx.cancel(), &mut super::sources::Free)?;
    // Locked instances held as they are, as adapting and "re-arrange now" hold them (D117 (2)).
    let a = compute_again(tx.cancel(), &map, r.work, (Locks::Hold, true), &budget())?;
    // The fill is always written: what the derivation adds and removes is then no cause of its
    // own adapting (`adapt::by_hand`).
    for p in again_patches(&a, true, &mut || tx.allocate())? {
        tx.apply(p)?;
    }
    Ok(again_said(&a, r.notices))
}

/// `content` (fill `fill`'s) with its area changed by `f`, staged.
fn replace_area(tx: &mut Tx<'_>, fill: ObjectId, content: &ObjectContent, f: impl FnOnce(&mut FillArea)) -> Result<(), ToolError> {
    let Payload::FillArea(area) = &content.payload else { return Err(fantasymapcraft_engine::invalid!("fill", "is not a fill area")) };
    let mut area = area.clone();
    f(&mut area);
    area.validate().map_err(|e| crate::line::failed(&e))?;
    tx.apply(Patch::ObjectReplace { id: fill, content: ObjectContent { payload: Payload::FillArea(area), ..content.clone() } })
}

pub(super) fn adapt_run(tx: &mut Tx<'_>, _: &Authority, params: &Value) -> Result<Outcome, ToolError> {
    let p = parse_params::<AdaptScatter>(params)?;
    let map = tx.map()?.clone();
    let fills = targets(&map, &p)?;
    let (mut switched, mut unchanged, mut rederived, mut notices) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    for &fill in &fills {
        let (fill, content, area, _, _) = fill_of(&map, fill.raw())?;
        if area.adapts == p.on {
            unchanged.push(fill.raw());
            continue;
        }
        replace_area(tx, fill, &content, |a| a.adapts = p.on)?;
        switched.push(fill.raw());
        // D110 (3): on derives it again once, keeping pins and tombstones.
        if p.on {
            let (report, said) = rederive_whole(tx, fill)?;
            rederived.push(report);
            notices.extend(said);
        }
    }
    if p.on {
        for &raw in &switched {
            adapt::refuse_cycle(tx.map()?, id(raw)?)?;
        }
    }
    if fills.is_empty() {
        notices.push(Message::new("This layer holds no fills: nothing was switched."));
    }
    let mut outcome = Outcome::value(json!({ "on": p.on, "switched": switched, "unchanged": unchanged, "rederived": rederived }));
    outcome.notices = notices;
    Ok(outcome)
}

pub(super) fn adapting_run(tx: &mut Tx<'_>, _: &Authority, params: &Value) -> Result<Outcome, ToolError> {
    let p = parse_params::<AdaptingScatter>(params)?;
    let map = tx.map()?;
    let (mut on, mut off) = (Vec::new(), Vec::new());
    for fill in fills_in(map, p.layer)? {
        match map.object(fill).map(|o| o.payload()) {
            Some(Payload::FillArea(a)) if a.adapts => on.push(fill.raw()),
            _ => off.push(fill.raw()),
        }
    }
    let state = match (on.is_empty(), off.is_empty()) {
        (true, true) => "none",
        (false, true) => "on",
        (true, false) => "off",
        (false, false) => "mixed",
    };
    Ok(Outcome::value(json!({ "layer": p.layer, "state": state, "on": on, "off": off })))
}

fn source_of(p: &LinkScatter) -> Result<FillSource, ToolError> {
    let (avoid, bound) = match p.role {
        LinkRole::Avoid => (std::slice::from_ref(&p.of), &[][..]),
        LinkRole::Bound => (&[][..], std::slice::from_ref(&p.of)),
    };
    given_sources(avoid, bound)?.into_iter().next().ok_or(fantasymapcraft_engine::invalid!("of", "names no source"))
}

/// `scatter.link` and `scatter.unlink`: one source more or less, derived again whole when the
/// fill adapts (a bound source changes where the whole fill may stand).
fn relink(tx: &mut Tx<'_>, params: &Value, add: bool) -> Result<Outcome, ToolError> {
    let p = parse_params::<LinkScatter>(params)?;
    let map = tx.map()?.clone();
    let (fill, content, area, _, _) = fill_of(&map, p.fill)?;
    let source = source_of(&p)?;
    let present = area.sources.contains(&source);
    if add && present || !add && !present {
        let text = if add { "Fill {fill} already has this source." } else { "Fill {fill} has no such source to unlink." };
        return Err(ToolError::Failed(Message::new(text).with("fill", lit(fill.raw().to_string()))));
    }
    if add {
        if source.of == SourceRef::Object(fill) {
            return Err(ToolError::Failed(Message::new("A fill cannot keep to or off its own area.")));
        }
        check_given(&map, source)?;
        super::sources::check_counts(&map, source)?;
        if area.sources.iter().filter(|s| s.role != SourceRole::Area).count() >= MAX_SOURCES {
            return Err(ToolError::Failed(
                Message::new("Fill {fill} already keeps to and off {max} sources, the most a fill keeps.")
                    .with("fill", lit(fill.raw().to_string()))
                    .with("max", lit(MAX_SOURCES.to_string())),
            ));
        }
    }
    replace_area(tx, fill, &content, |a| {
        if add {
            a.sources.push(source);
            a.sources.sort_unstable();
        } else {
            a.sources.retain(|s| *s != source);
        }
    })?;
    let mut value = json!({ "fill": fill.raw(), "sources": super::sources_json(&match tx.map()?.object(fill).map(|o| o.payload()) {
        Some(Payload::FillArea(a)) => a.sources.clone(),
        _ => Vec::new(),
    }) });
    let mut notices = Vec::new();
    if area.adapts {
        let (report, said) = rederive_whole(tx, fill)?;
        value["rederived"] = report;
        notices = said;
        adapt::refuse_cycle(tx.map()?, fill)?;
    } else {
        notices.push(Message::new("Fill {fill} is switched off, so only the link was stored: switch it on (scatter.adapt) or derive it again (scatter.rederive) to re-arrange it.").with("fill", lit(fill.raw().to_string())));
    }
    let mut outcome = Outcome::value(value);
    outcome.notices = notices;
    Ok(outcome)
}

pub(super) fn link_run(tx: &mut Tx<'_>, _: &Authority, params: &Value) -> Result<Outcome, ToolError> {
    relink(tx, params, true)
}

pub(super) fn unlink_run(tx: &mut Tx<'_>, _: &Authority, params: &Value) -> Result<Outcome, ToolError> {
    relink(tx, params, false)
}

pub(super) fn release_run(tx: &mut Tx<'_>, _: &Authority, params: &Value) -> Result<Outcome, ToolError> {
    let p = parse_params::<ReleaseScatter>(params)?;
    let map = tx.map()?.clone();
    let (fill, _, _, _, _) = fill_of(&map, p.fill)?;
    let own: Vec<(ObjectId, ObjectContent)> = instances_of(&map, fill).into_iter().map(|(i, c)| (i, c.clone())).collect();
    let chosen: BTreeSet<ObjectId> = match &p.instances {
        Some(ids) => {
            let ids = ids.iter().map(|&raw| id(raw)).collect::<Result<BTreeSet<_>, _>>()?;
            if let Some(stray) = ids.iter().find(|i| !own.iter().any(|(o, _)| o == *i)) {
                return Err(ToolError::Failed(
                    Message::new("Object {id} is not an instance of fill {fill}.")
                        .with("id", lit(stray.raw().to_string()))
                        .with("fill", lit(fill.raw().to_string())),
                ));
            }
            ids
        }
        None => own.iter().map(|(i, _)| *i).collect(),
    };
    let mut released = Vec::new();
    for (i, content) in own.iter().filter(|(i, _)| chosen.contains(i)) {
        let Payload::Instance { choice, xform, area, placement } = &content.payload else { continue };
        if *placement == PlacementOverrides::default() {
            continue;
        }
        object_lock(&map, *i, "instance")?;
        let payload = Payload::Instance { choice: choice.clone(), xform: *xform, area: *area, placement: PlacementOverrides::default() };
        tx.apply(Patch::ObjectReplace { id: *i, content: ObjectContent { payload, ..content.clone() } })?;
        released.push(i.raw());
    }
    let (report, mut notices) = rederive_whole(tx, fill)?;
    if released.is_empty() {
        notices.push(Message::new("No instance of fill {fill} was kept by hand: there was nothing to release.").with("fill", lit(fill.raw().to_string())));
    }
    let mut outcome = Outcome::value(json!({ "fill": fill.raw(), "released": released, "rederived": report }));
    outcome.notices = notices;
    Ok(outcome)
}

/// What switching fills reads and writes: each fill's sources, its instances and their layers.
pub(super) fn adapt_deps(p: &Value, map: Option<&Map>) -> ReadWriteSet {
    let (Ok(p), Some(map)) = (parse_params::<AdaptScatter>(p), map) else { return ReadWriteSet::default() };
    let fills = targets(map, &p).unwrap_or_default();
    let (mut reads, mut writes) = (Keys::NONE, Keys::NONE);
    for f in &fills {
        let (r, w) = again_keys(map, f.raw(), &[], None, (None, None));
        reads.extend(&r);
        writes.extend(&w);
    }
    // A layer's membership is its core layer's tree.
    if let Some(core) = p.layer.and_then(ObjectId::from_raw).and_then(|l| fantasymapcraft_engine::tx::core_of_node(map, LayerId(l))) {
        reads.insert(Key::Core(core));
    }
    let ids = if p.on { MAX_PLACED.saturating_mul(fills.len().max(1)) } else { 0 };
    deps_of(reads, writes, ids)
}

pub(super) fn link_deps(p: &Value, map: Option<&Map>) -> ReadWriteSet {
    let (Ok(p), Some(map)) = (parse_params::<LinkScatter>(p), map) else { return ReadWriteSet::default() };
    let given = source_of(&p).map(|s| vec![s]).unwrap_or_default();
    let (reads, writes) = again_keys(map, p.fill, &given, None, (None, None));
    deps_of(reads, writes, MAX_PLACED)
}

pub(super) fn release_deps(p: &Value, map: Option<&Map>) -> ReadWriteSet {
    let (Ok(p), Some(map)) = (parse_params::<ReleaseScatter>(p), map) else { return ReadWriteSet::default() };
    let (reads, writes) = again_keys(map, p.fill, &[], None, (None, None));
    deps_of(reads, writes, MAX_PLACED)
}
