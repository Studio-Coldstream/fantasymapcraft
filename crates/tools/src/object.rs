//! Object queries and bounded, atomic deletion. Queries inspect the newest transaction view.
//!
//! **Status** (moved from the card). P1b-D3a: a deletion is bounded by the edit limit per batch,
//! its undo counted as written (#198); since SC4 the whole deletion (tombstones, instances with
//! their fill, the network's clean-ups) is checked before staging, and its undo and redo on the
//! staged map (#214). P1b-D3b: generators write an object they change by what changed
//! (`src/world.rs`). R5 V2b2: `object.within` selects as a shape on the canvas does. History is
//! process-local: recovery replays committed patches, not undo history.
use std::collections::{BTreeMap, BTreeSet};

use unicode_segmentation::UnicodeSegmentation;

use fantasymapcraft_base::{Message, ObjectId, QUANTA_PER_MU, Quanta, units::Mu};
use fantasymapcraft_derive::{Budget, Work};
use fantasymapcraft_doc::{CoreKind, CoreLayer, LayerId, LayerNode, Map, Object, Payload};
use fantasymapcraft_engine::tool::{Area, Effects, ModeSet, Outcome, ParamLimits, ParamType, Params, Status, ToolSpec, parse_params};
use fantasymapcraft_engine::tools::rect_json;
use fantasymapcraft_engine::{Authority, EditCost, Key, Keys, ReadWriteSet, ToolError, Tx};
use fantasymapcraft_format::patch::MAX_PATCH_BYTES;
use fantasymapcraft_format::{Patch, diff, locks_around_restore};
use fantasymapcraft_geom::{GridPoint, GridRect, MultiPolygon};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::object_bounds::Boxes;

/// Maximum ids or layer filters per call; parameter bytes and depth are bounded before parsing.
pub const MAX_IDS: usize = 1024;

pub const SPECS: &[ToolSpec] = &[
    ToolSpec {
        id: "object.at",
        title: "Find objects at a point",
        summary: "Lists every object drawn at a point, or within `tolerance_mu` of it (0, the default, to 1024 map units), in visible layers, topmost first (core layer, user layer, stacking), locked ones included and flagged, each with `object.describe`'s detail (its restore size and `deletable` cover the object alone). Hits are what the canvas draws, with the inputs named in `inputs`: the session's look, packs and fonts, painted areas flat. Painted marks are not drawn there, so they are not tested: counted in `skipped_marks`.",
        beginner: "See what lies at a point of the map.",
        area: Area::Object,
        modes: ModeSet::ALL,
        effects: Effects::DRAWS,
        params: Params::of::<At>(),
        limits: ParamLimits::SMALL,
        status: Status::Ready,
        deps: query_deps,
        run: at,
    },
    ToolSpec {
        id: "object.delete",
        title: "Delete objects",
        summary: "Removes unlocked objects in one undo step; refuses a deletion or a batch whose undo is too large to store. An instance of a fill area is left as a tombstone (`object.describe` reports `tombstone: true`), so deriving the fill again keeps its place empty; deleting a tombstone clears it, so the next derivation of the fill may place a symbol there again. Deleting a fill removes all its placed symbols and clears its tombstones too.",
        beginner: "Take things off the map.",
        area: Area::Object,
        modes: ModeSet::ALL,
        effects: Effects::EDITS.union(Effects::DESTRUCTIVE),
        params: Params::of::<Delete>(),
        limits: ParamLimits::SMALL,
        status: Status::Ready,
        deps: delete_deps,
        run: delete,
    },
    ToolSpec {
        id: "object.describe",
        title: "Describe object",
        summary: "Shows an object's kind, name, layer, bounds, lock and restore size, the size of a label's letters as label.edit takes it, and whether it is a tombstone (a deleted symbol of a fill). `settings` of a fill, a quarter, a town wall, a river or a road is all scatter.update, houses.quarter, walls.edit, river.edit or route.edit can change, in that command's words, and `steps` what their step edits count from 0; `houses` of a street its rows, each in houses.row's. `left_out` counts points or rows too many to tell. `fill` names the fill of a symbol, `part_of` its street, quarter or wall. `bounds`, in map units, are of what is drawn of a symbol, a name, a title, a key or a scale bar, and of the outline or steps of anything else; null for one that is not drawn, and with `bounds_unknown` where that could not be worked out, and why. The restore size and `deletable` cover the object alone: what goes with a fill, a road or a junction counts too, so deleting one can still be refused as too large.",
        beginner: "See what one thing on the map is and how it is set.",
        area: Area::Object,
        modes: ModeSet::ALL,
        effects: Effects::DRAWS,
        params: Params::of::<Describe>(),
        limits: ParamLimits::SMALL,
        status: Status::Ready,
        deps: query_deps,
        run: describe,
    },
    ToolSpec {
        id: "object.list",
        title: "List objects",
        summary: "Lists objects, optionally filtered by core or user layer, with each fill as one named object, its number of live children (`child_count`) and the first 64 of their ids (all of them with `include_children`). Children and grouped objects show hand-specialised objects first, by number of changed properties, then latest retained session edit, with stable stacking order for ties and generic objects. Recency is lost on reopen or history eviction. `include_children` also lists individual fill symbols and tombstones, with tombstones after live objects in their prior order. Restore size and `deletable` cover each record alone.",
        beginner: "See a list of the things on the map.",
        area: Area::Object,
        modes: ModeSet::ALL,
        effects: Effects::DRAWS,
        params: Params::of::<List>(),
        limits: ParamLimits::SMALL,
        status: Status::Ready,
        deps: query_deps,
        run: list,
    },
    ToolSpec {
        id: "object.within",
        title: "Find objects inside a shape",
        summary: "Lists what selecting with a shape selects: the unlocked objects drawn wholly inside a `box` ([x0, y0, x1, y1]) or a `ring` (a polygon or lasso of 3 to 4096 points, closed and filled by the non-zero rule), grown by `tolerance_mu` (0, the default, to 1024 map units), in visible layers, topmost first, each with `object.describe`'s detail. Each object is checked against its whole drawing, wherever it lies (a realm's land on a distant island too), not what is drawn near the shape. Locked objects inside are left out and listed in `locked`; an object that could not be checked is left out and listed in `unchecked` with why. Hits are what the canvas draws, with the inputs named in `inputs`, as `object.at`'s.",
        beginner: "See what lies inside a shape you give.",
        area: Area::Object,
        modes: ModeSet::ALL,
        effects: Effects::DRAWS,
        params: Params::of::<Within>(),
        limits: ParamLimits::SMALL,
        status: Status::Ready,
        deps: query_deps,
        run: within,
    },
];

pub(crate) fn id(raw: u64) -> Result<ObjectId, ToolError> {
    ObjectId::from_raw(raw).ok_or(fantasymapcraft_engine::invalid!("id", "must be nonzero"))
}
pub(crate) fn ids(raw: &[u64], empty: bool) -> Result<(), ToolError> {
    if raw.len() > MAX_IDS || (!empty && raw.is_empty()) {
        return Err(fantasymapcraft_engine::invalid!("ids", "must hold 1 to 1024 ids"));
    }
    all_different(raw)
}

/// [`ids`] for a command that takes up to `most`, at least one.
pub(crate) fn ids_up_to(raw: &[u64], most: usize) -> Result<(), ToolError> {
    if raw.is_empty() || raw.len() > most {
        return Err(fantasymapcraft_engine::invalid!("ids", "must hold at least one id and no more than the command takes"));
    }
    all_different(raw)
}

fn all_different(raw: &[u64]) -> Result<(), ToolError> {
    let mut seen = BTreeSet::new();
    for &raw in raw {
        if !seen.insert(id(raw)?) {
            return Err(fantasymapcraft_engine::invalid!("ids", "must not contain duplicates"));
        }
    }
    Ok(())
}
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct At {
    /// Horizontal coordinate in map units, relative to the map's origin; positive values go right.
    pub x: f64,
    /// Vertical coordinate in map units, relative to the map's origin; positive values go down.
    pub y: f64,
    /// How far from the point what is drawn may be and still be hit, in map units: 0 (the
    /// default, the point itself) to 1024.
    pub tolerance_mu: Option<f64>,
    /// Only search these user layers; every visible layer when left out. A group holds nothing itself: name the layers in it.
    pub layers: Option<Vec<u64>>,
}
impl ParamType for At {
    fn check(&self) -> Result<(), ToolError> {
        if !self.x.is_finite() || !self.y.is_finite() {
            return Err(fantasymapcraft_engine::invalid!("point", "must be finite"));
        }
        if self.tolerance_mu.is_some_and(|t| !(0.0..=crate::interact::select::MAX_TOLERANCE_MU).contains(&t)) {
            return Err(fantasymapcraft_engine::invalid!("tolerance_mu", "must be from 0 to 1024 map units"));
        }
        if let Some(layers) = &self.layers {
            ids(layers, true)?;
        }
        Ok(())
    }
}
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Within {
    /// A box, `[x0, y0, x1, y1]` in map units (corners in either order); or give `ring`.
    #[serde(rename = "box")]
    pub rect: Option<[f64; 4]>,
    /// A polygon or lasso, 3 to 4096 points in map units, closed from the last back to the first.
    pub ring: Option<Vec<[f64; 2]>>,
    /// How far the shape is grown, in map units: 0 (the default) to 1024.
    pub tolerance_mu: Option<f64>,
    /// Only search these user layers; every visible layer when left out. A group holds nothing itself: name the layers in it.
    pub layers: Option<Vec<u64>>,
}
impl ParamType for Within {
    fn check(&self) -> Result<(), ToolError> {
        let points: Vec<f64> = match (&self.rect, &self.ring) {
            (Some(r), None) => r.to_vec(),
            (None, Some(ring)) if (3..=crate::interact::shape::MAX_POINTS).contains(&ring.len()) => ring.iter().flatten().copied().collect(),
            (None, Some(_)) => return Err(fantasymapcraft_engine::invalid!("ring", "must hold 3 to 4096 points")),
            _ => return Err(fantasymapcraft_engine::invalid!("shape", "give exactly one of box and ring")),
        };
        if points.iter().any(|v| !v.is_finite()) {
            return Err(fantasymapcraft_engine::invalid!("shape", "must be finite"));
        }
        if self.tolerance_mu.is_some_and(|t| !(0.0..=crate::interact::select::MAX_TOLERANCE_MU).contains(&t)) {
            return Err(fantasymapcraft_engine::invalid!("tolerance_mu", "must be from 0 to 1024 map units"));
        }
        if let Some(layers) = &self.layers {
            ids(layers, true)?;
        }
        Ok(())
    }
}
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Delete {
    /// Object IDs to delete, 1 to 1024 distinct IDs; locked objects are refused.
    pub ids: Vec<u64>,
}
impl ParamType for Delete {
    fn check(&self) -> Result<(), ToolError> {
        ids(&self.ids, false)
    }
}
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Describe {
    /// Object ID to describe, from object-list or object-at.
    pub id: u64,
}
impl ParamType for Describe {
    fn check(&self) -> Result<(), ToolError> {
        id(self.id).map(|_| ())
    }
}
/// The most child ids a fill's row lists without `include_children`: the hand-changed come first.
const MAX_CHILD_IDS: usize = 64;

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct List {
    /// Include live individual fill symbols as well as their owning fill rows, and every child id in a fill's row.
    #[serde(default)]
    pub include_children: bool,
    /// Only list objects in this core layer; omitted, include all core layers.
    pub core: Option<String>,
    /// Only list objects in this user layer; all when left out. A group holds nothing itself: name a layer in it.
    pub layer: Option<u64>,
}
impl ParamType for List {
    fn check(&self) -> Result<(), ToolError> {
        if let Some(core) = &self.core {
            core_kind(core)?;
        }
        if let Some(layer) = self.layer {
            id(layer)?;
        }
        Ok(())
    }
}
fn core_kind(s: &str) -> Result<CoreKind, ToolError> {
    CoreKind::from_id(s).ok_or(fantasymapcraft_engine::invalid!("core", "is not a core layer"))
}
pub(crate) fn query_deps(_: &Value, map: Option<&Map>) -> ReadWriteSet {
    let mut reads = Keys::NONE;
    if let Some(map) = map {
        for core in map.layers() {
            reads.insert(Key::Core(core.kind));
            for node in &core.nodes {
                for &id in node.objects() {
                    reads.insert(Key::Object(id));
                }
            }
        }
    }
    ReadWriteSet { reads, ..ReadWriteSet::default() }
}
pub(crate) fn delete_deps(p: &Value, map: Option<&Map>) -> ReadWriteSet {
    let mut keys = Keys::NONE;
    if let Ok(p) = parse_params::<Delete>(p) {
        let named: BTreeSet<ObjectId> = p.ids.iter().filter_map(|&raw| id(raw).ok()).collect();
        let mut network = false;
        for &id in &named {
            keys.insert(Key::Object(id));
            if let Some((core, _, _)) = map.and_then(|m| locate(m, id).ok()) {
                keys.insert(Key::Core(core.kind));
            }
            let payload = map.and_then(|m| m.object(id)).map(|o| o.payload());
            // An instance of a fill reads the fill: whether it stays decides its tombstone.
            if let Some(Payload::Instance { area: Some((fill, _)), .. }) = payload {
                keys.insert(Key::Object(*fill));
            }
            network |= matches!(payload, Some(Payload::Line(_) | Payload::Junction(_)));
        }
        // A fill's symbols and tombstones go with it.
        if let Some(map) = map {
            let members: BTreeSet<_> = members_of(map, &named).into_iter().collect();
            for &member in &members {
                keys.insert(Key::Object(member));
            }
            for core in map.layers() {
                if core.nodes.iter().flat_map(|n| n.objects()).any(|id| members.contains(id)) {
                    keys.insert(Key::Core(core.kind));
                }
            }
        }
        // Deleting a road or junction may clean up the network map-wide (R5 LI5a).
        if network {
            keys.extend(&crate::junction::network_keys(map));
        }
    }
    ReadWriteSet::edits(keys, 0)
}
/// Where an object sits: its core layer, its layer node and its index in that node.
pub(crate) type Place<'a> = (&'a CoreLayer, &'a LayerNode, usize);

#[cfg(test)]
thread_local! {
    static LOCATES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}
// Scans every layer's object list: callers that already walk the layers pass the place instead.
pub(crate) fn locate(map: &Map, id: ObjectId) -> Result<Place<'_>, ToolError> {
    #[cfg(test)]
    LOCATES.with(|n| n.set(n.get() + 1));
    for core in map.layers() {
        for node in &core.nodes {
            if let Some(index) = node.objects().iter().position(|&i| i == id) {
                return Ok((core, node, index));
            }
        }
    }
    Err(ToolError::Failed(Message::new("Object {id} does not exist.").with("id", id.raw().to_string())))
}

// Count bytes without allocating the whole serialized object. Use the patch's serde codec and
// header constants; deletion then runs Patch::check_records as the final journal-codec check.
// What undoing a deletion costs against the edit limit besides its restores, counted as the
// write counts an edit (`EditCost`): its header, and the locks `format` takes off before the
// restores and puts back after them, the same for any objects of `map`.
fn undo_base(map: &Map) -> EditCost {
    let (unlock, relock) = locks_around_restore(map);
    let mut cost = EditCost::new();
    for p in unlock.iter().chain(&relock) {
        cost.add(p);
    }
    cost
}
// The restore patch for an object at `index` in `node`, and what undoing its deletion alone costs:
// `base` (`undo_base`) and the restore, whole or in parts past one record. The undo of deleting
// this object alone, with no tombstones or network clean-ups, writes exactly these patches
// (`format::restore_patches`, tested equal to the undo's `format::diff`); a live instance of a
// fill, which the deletion tombstones, is undone by a replace, a few bytes less. It is the figure
// `delete`'s per-object check counts: a deletion that also clears a fill's tombstones, or cleans up
// roads and junctions, costs more to undo, and `delete` checks that whole (#214).
fn restore((_, node, index): Place<'_>, object: &Object, base: EditCost) -> Result<(Patch, EditCost), ToolError> {
    let patch = Patch::ObjectRestore {
        layer: node.id,
        index: u32::try_from(index).map_err(|_| fantasymapcraft_engine::invalid!("index", "is too large"))?,
        id: object.id(),
        content: object.content().clone(),
    };
    let mut cost = base;
    cost.add(&patch);
    Ok((patch, cost))
}
/// [`slot_label`] on a map of `kind`: what is a marsh among a World map's signs is a clump of reeds seen from above on a Battle map.
pub fn slot_label_on(kind: fantasymapcraft_doc::MapKind, slot: &str) -> String {
    if kind == fantasymapcraft_doc::MapKind::Battle && slot == "terrain.marsh" { "Reeds".to_owned() } else { slot_label(slot) }
}

/// [`slot_label_on`], and for a kind the program has no word for the one `pack` gives it: a stranger's word, where others made the pack.
pub fn slot_label_of(pack: &fantasymapcraft_pack::Pack, kind: fantasymapcraft_doc::MapKind, slot: &fantasymapcraft_pack::SlotId) -> String {
    let theirs = pack.about().and_then(|about| about.slot_names.get(slot)).filter(|_| known_label(slot.as_str()).is_none());
    theirs.map_or_else(|| slot_label_on(kind, slot.as_str()), |name| name.name.clone())
}

/// English display label for a symbol slot, shared with the Symbols sheet.
pub fn slot_label(slot: &str) -> String {
    if let Some(en) = known_label(slot) {
        return en.to_owned();
    }
    let tail = slot.split_once('.').map_or(slot, |(_, rest)| rest);
    let spaced = tail.replace(['.', '_', '-'], " ");
    let mut chars = spaced.chars();
    match chars.next() {
        Some(first) => format!("{}{}", first.to_uppercase(), chars.as_str()),
        None => slot.to_owned(),
    }
}

/// Whether the program has a word of its own for `slot`.
pub fn has_label(slot: &str) -> bool {
    known_label(slot).is_some()
}

/// The program's own word for `slot`.
fn known_label(slot: &str) -> Option<&'static str> {
    match slot {
        "terrain.mountain" => Some("Mountain"),
        "terrain.hill" => Some("Hill"),
        "terrain.range.left" => Some("Range left"),
        "terrain.range.middle" => Some("Range middle"),
        "terrain.range.right" => Some("Range right"),
        "terrain.mountain.low" => Some("Low mountain"),
        // The second is what the packs offer now; the first they keep for maps that have it.
        "terrain.mountain.low.hatched" | "terrain.mountain.low.hatched.short" => Some("Hatched low mountain"),
        "terrain.mountain.low.fine" => Some("Fine low mountain"),
        "terrain.hill.soft" => Some("Soft hill"),
        "terrain.hill.bold" => Some("Bold hill"),
        "terrain.plain" => Some("Open ground"),
        "terrain.marsh" => Some("Marsh"),
        "terrain.boulder" => Some("Boulder"),
        "terrain.rocks" => Some("Rocks"),
        "terrain.field" => Some("Ploughed field"),
        "tree.broadleaf" => Some("Broadleaf"),
        "tree.broadleaf.open" => Some("Branching tree"),
        "tree.conifer" => Some("Conifer"),
        "tree.conifer.slender" => Some("Slender conifer"),
        "tree.pine" => Some("Pine"),
        "tree.dry" => Some("Dry tree"),
        "tree.bare" => Some("Bare tree"),
        "tree.bush" => Some("Bush"),
        "forest.tree" => Some("Tree"),
        "settlement.hamlet" => Some("Hamlet"),
        "settlement.hamlet.loose" => Some("Loose hamlet"),
        "settlement.hamlet.clustered" => Some("Clustered hamlet"),
        "settlement.village" => Some("Village"),
        "settlement.village.loose" => Some("Loose village"),
        "settlement.village.clustered" => Some("Clustered village"),
        "settlement.village.close" => Some("Close village"),
        "settlement.town" => Some("Town"),
        "settlement.town.loose" => Some("Loose town"),
        "settlement.town.clustered" => Some("Clustered town"),
        "settlement.town.close" => Some("Close town"),
        "settlement.walled" => Some("Walled town"),
        "settlement.city" => Some("City"),
        "landmark.castle" => Some("Castle"),
        "landmark.tower" => Some("Tower"),
        "landmark.temple" => Some("Temple"),
        "landmark.ruin" => Some("Ruin"),
        "landmark.port" => Some("Port"),
        "landmark.windmill" => Some("Windmill"),
        "landmark.bridge" => Some("Stone bridge"),
        "landmark.bridge.timber" => Some("Wooden bridge"),
        "landmark.cave" => Some("Cave"),
        "landmark.stones" => Some("Standing stones"),
        "landmark.stones.ring" => Some("Stone circle"),
        "landmark.tents" => Some("Tents"),
        "landmark.lighthouse" => Some("Lighthouse"),
        "landmark.temple.columns" => Some("Temple site"),
        "landmark.pyramid" => Some("Pyramid"),
        "landmark.dam" => Some("Dam"),
        "landmark.arches" => Some("Stone arches"),
        "landmark.keep" => Some("Keep"),
        "ornament.arrow" => Some("Arrow"),
        "ornament.compass.plain" => Some("Plain compass"),
        "ornament.compass.ornate" => Some("Ornate compass"),
        "ornament.compass.lettered" => Some("Lettered compass"),
        "ornament.compass.star" => Some("Star compass"),
        "ornament.corner" => Some("Corner ornament"),
        "ornament.corner.stepped" => Some("Stepped corner"),
        "ornament.corner.stepped.double" => Some("Stepped corner, double"),
        "ornament.sea.serpent" => Some("Sea serpent"),
        "ornament.sea.leviathan" => Some("Leviathan"),
        "ornament.sea.kraken" => Some("Kraken"),
        "ornament.land.elk" => Some("Elk"),
        "ornament.land.stag" => Some("Stag"),
        "ornament.land.camel" => Some("Camel"),
        "ornament.land.elephant" => Some("Elephant"),
        "ornament.land.bear" => Some("Bear"),
        "ornament.land.lion" => Some("Lion"),
        "ornament.land.kangaroo" => Some("Kangaroo"),
        "ornament.land.llama" => Some("Llama"),
        "ornament.land.penguin" => Some("Penguin"),
        "ornament.creature.dragon" => Some("Dragon"),
        "ornament.creature.centaur" => Some("Centaur"),
        "ornament.creature.golem" => Some("Stone golem"),
        "ornament.creature.warg" => Some("Warg"),
        "ornament.creature.cyclops" => Some("Cyclops"),
        "ornament.creature.mimic" => Some("Mimic"),
        "ornament.creature.watcher" => Some("Watcher"),
        "town.house.small" => Some("Small house"),
        "town.house.medium" => Some("House"),
        "town.house.large" => Some("Large house"),
        "town.row" => Some("Row of houses"),
        "town.church" => Some("Church"),
        "town.hall" => Some("Market hall"),
        "town.cross" => Some("Market cross"),
        "town.rotunda" => Some("Round building"),
        "town.wall" => Some("Town wall"),
        "town.wall.corner" => Some("Wall corner"),
        "town.tower" => Some("Wall tower"),
        "town.gate" => Some("Town gate"),
        _ => None,
    }
}

/// Other English words a symbol slot is looked for by, which its label and its id do not say.
pub fn slot_words(slot: &str) -> &'static [&'static str] {
    match slot {
        "ornament.sea.serpent" => &["Nessie", "Sea monster"],
        "ornament.sea.leviathan" => &["Whale", "Sea monster"],
        "ornament.sea.kraken" => &["Octopus", "Squid", "Sea monster"],
        "ornament.land.elk" => &["Moose"],
        "ornament.land.stag" => &["Deer", "Red deer"],
        "ornament.creature.warg" => &["Wolf"],
        "ornament.creature.mimic" => &["Chest"],
        "ornament.creature.watcher" => &["Eye", "Ophan", "Wheel"],
        "landmark.temple.columns" => &["Pillars", "Greek temple"],
        "landmark.arches" => &["Aqueduct", "Ruined arches", "Viaduct"],
        "landmark.dam" => &["Reservoir", "Weir"],
        "landmark.keep" => &["Castle", "Fortress"],
        "settlement.village.close" | "settlement.town.close" => &["Houses close together"],
        "terrain.mountain.low.fine" => &["Sketched mountain"],
        "tree.broadleaf.open" => &["Open tree"],
        "terrain.marsh" => &["Reeds", "Bulrushes", "Marsh"],
        "terrain.rocks" => &["Boulders", "Stones"],
        "tree.bush" => &["Shrub", "Undergrowth"],
        "tree.pine" => &["Scots pine", "Stone pine", "Umbrella pine"],
        "ornament.compass.star" => &["Compass rose", "Plain star"],
        "ornament.corner.stepped" | "ornament.corner.stepped.double" => &["Frame corner"],
        _ => &[],
    }
}

/// The existing fill owning an instance; dangling legacy references remain standalone.
pub fn fill_owner(map: &Map, object: &Object) -> Option<ObjectId> {
    match object.payload() {
        Payload::Instance { area: Some((fill, _)), .. } if matches!(map.object(*fill).map(|o| o.payload()), Some(Payload::FillArea(_))) => Some(*fill),
        _ => None,
    }
}

/// Whether this fill, or the fill owning this symbol, is hidden.
pub fn fill_hidden(map: &Map, object: &Object) -> bool {
    let payload = fill_owner(map, object).and_then(|id| map.object(id)).map_or_else(|| object.payload(), |o| o.payload());
    matches!(payload, Payload::FillArea(f) if f.hidden)
}

/// Whether `name`, stored on an object with `payload`, stands for no name of its own, so what is
/// shown follows the object ([`resolved_name`]): empty or the legacy generic `Fill` on a fill, empty
/// or the legacy generic `Label` on a label.
pub fn is_no_name(payload: &Payload, name: &str) -> bool {
    match payload {
        Payload::FillArea(_) => matches!(name, "" | "Fill"),
        Payload::Label(_) => matches!(name, "" | "Label"),
        _ => false,
    }
}

/// The name shown by queries and editors, without changing document content.
/// A fill without a name of its own ([`is_no_name`]) follows the mix’s symbol labels, and such
/// a label its text. Other names are explicit. Whitespace is collapsed and long names end at a
/// word boundary;
/// a single long word is cut at a grapheme boundary (`label_name`).
pub fn resolved_name(object: &Object) -> std::borrow::Cow<'_, str> {
    if !is_no_name(object.payload(), object.name()) {
        return object.name().into();
    }
    if let Payload::FillArea(fill) = object.payload() {
        let slots: std::collections::BTreeSet<_> = fill
            .mix
            .iter()
            .map(|m| match &m.symbol {
                fantasymapcraft_doc::SymbolChoice::Slot { slot, .. } => slot.as_str(),
                fantasymapcraft_doc::SymbolChoice::Pinned { symbol, .. } => symbol.as_str(),
            })
            .collect();
        return label_name(slots.into_iter().map(slot_label).collect::<Vec<_>>().join(", ").chars()).into();
    }
    let Payload::Label(label) = object.payload() else { return object.name().into() };
    label_name(label.text.chars()).into()
}

/// A derived name keeps at most this many characters as people see them (grapheme clusters).
const NAME_GRAPHEMES: usize = 32;
/// The most characters read of a text to derive its name: enough for every cluster the name keeps
/// and the one after it, however long the text (a row's work never grows with the whole label).
const NAME_READ: usize = 1024;

/// The name a text gives: whitespace collapsed, and past [`NAME_GRAPHEMES`] cut at the last word
/// boundary, or for one long word at a grapheme boundary, so a letter keeps its marks and an emoji
/// sequence or flag stays whole (#442); `…` marks a cut. Reads at most [`NAME_READ`] characters.
fn label_name(chars: impl Iterator<Item = char>) -> String {
    let mut text = String::new();
    let (mut space, mut read) = (false, 0);
    for c in chars.take(NAME_READ) {
        read += 1;
        if c.is_whitespace() {
            space = !text.is_empty();
            continue;
        }
        if space {
            text.push(' ');
            space = false;
        }
        text.push(c);
    }
    if text.is_empty() {
        return "Label".into();
    }
    // Read to the limit: there may be more (a text of exactly the limit is cut too, conservatively).
    let more = read == NAME_READ;
    if more && space {
        // Segmented with the whitespace read after it, which a mark before it can join.
        text.push(' ');
    }
    let clusters: Vec<(usize, &str)> = text.grapheme_indices(true).take(NAME_GRAPHEMES + 1).collect();
    // `end` is where the name stops, at a cluster's start; `next` is the cluster there.
    let (end, next) = match clusters.get(NAME_GRAPHEMES) {
        Some(&(end, next)) => (end, next),
        None if !more => return text,
        // At the limit the last cluster may be cut, so it goes: a lone space read after the text
        // (the text then ends whole, at a word), or a cluster that spans what was read.
        None => clusters.last().map_or((0, ""), |&(start, last)| (start, last)),
    };
    // A word boundary is a cluster that is one space (a mark joined to a space stays with it).
    let end = if next == " " {
        end
    } else {
        clusters.iter().take_while(|&&(start, _)| start < end).filter(|&&(_, g)| g == " ").last().map_or(end, |&(start, _)| start)
    };
    format!("{}…", &text[..end])
}

/// Whether `object` is a tombstone: a deleted instance of a fill, kept so its slot stays empty.
pub fn is_tombstone(object: &Object) -> bool {
    matches!(object.payload(), Payload::Instance { placement, .. } if placement.tombstone)
}
/// What `object.describe`, `object.list` and `object.at` show of an object. `restore_bytes` is what
/// `restore` counts for it alone, and `deletable` says that a deletion of it is not refused for the
/// object itself (its lock, its layer's, or its own restore past `limit`): one that clears
/// tombstones or cleans up roads with it can still be refused by its whole cost (#214). `boxes` are those drawn of at least it.
fn detail(tx: &Tx<'_>, place: Place<'_>, object: &Object, (limit, base): (usize, EditCost), boxes: &Boxes) -> Result<Value, ToolError> {
    let map = tx.map()?;
    let (core, node, _) = place;
    let bytes = restore(place, object, base)?.1.bytes();
    let bounds = boxes.bounds(map, object).map(rect_json);
    let mut size_chain = Vec::new();
    let mut at = Some(node);
    for _ in 0..=fantasymapcraft_doc::layer::MAX_GROUP_DEPTH {
        let Some(n) = at else { break };
        size_chain.push(json!({"layer": n.id.0.raw(), "multiplier": n.size_multiplier.unwrap_or(1.0)}));
        at = n.parent.and_then(|id| core.node(id));
    }
    // A tombstone is not drawn and stands for no symbol: it is never shown as one.
    let tombstone = is_tombstone(object);
    let kind = if tombstone { "tombstones" } else { object.payload().kind().english() };
    let mut v = json!({ "id": object.id().raw(), "kind": kind, "tombstone": tombstone, "name": resolved_name(object),
        "core": core.kind.id(), "layer": node.id.0.raw(), "bounds": bounds,
        "size_multiplier": node.size_multiplier.unwrap_or(1.0), "size_chain": size_chain,
        "effective_scale": map.effective_scale(node.id, matches!(object.payload(), Payload::Label(_))) * match object.payload() {
            Payload::Instance { xform, .. } => f64::from(xform.scale) / f64::from(fantasymapcraft_doc::object::SCALE_ONE),
            Payload::Label(label) => label.overrides.size_scale.unwrap_or(1.0),
            _ => 1.0,
        },
        "bounds_supported": bounds.is_some(),
        "locked": object.locked() || core.is_locked(node.id), "restore_bytes": bytes, "restore_limit": limit, "deletable": bytes <= limit && !object.locked() && !core.is_locked(node.id) });
    if let Some(why) = boxes.unknown(object.id()) {
        v["bounds_unknown"] = json!(why.english());
    }
    // What placed it, which has it in its own arrangement.
    if let Payload::Instance { area: Some((of, _)), .. } = object.payload()
        && let Some(of) = map.object(*of)
    {
        let fill = matches!(of.payload(), Payload::FillArea(_));
        v[if fill { "fill" } else { "part_of" }] = json!({ "id": of.id().raw(), "name": resolved_name(of) });
    }
    if let Payload::Line(l) = object.payload()
        && matches!(l.shape, fantasymapcraft_doc::LineShape::Route { .. })
    {
        v["curve"] = json!(if fantasymapcraft_derive::build::route_smooth(l) { "smooth" } else { "straight" });
        if l.bridges.is_some() {
            v["bridges"] = crate::route::bridges_json(l);
        }
    }
    if let Payload::Line(l) = object.payload()
        && let fantasymapcraft_doc::LineShape::River { preset, .. } = &l.shape
    {
        v["ends"] = json!(l.ends.map(crate::line::end_json));
        if let Some(bank) = preset.bank_mu {
            v["bank"] = json!(bank);
        }
    }
    // Its letters' size as `label.add` and `label.edit` take it.
    if let Payload::Label(l) = object.payload() {
        v["size"] = json!(crate::label::drawn_size(tx, l, map.effective_scale(node.id, true)));
    }
    // A fill says whether it adapts and what it is linked to (R5 AD1a).
    if let Payload::FillArea(f) = object.payload() {
        v["visible"] = json!(!f.hidden);
        v["adapts"] = json!(f.adapts);
        v["keep_on_land"] = json!(f.keep_on_land);
        if let Some(roads) = f.roads {
            v["roads"] = json!(roads);
        }
        if let Some(water) = f.water {
            v["water"] = json!(water);
        }
        if let Some(bank) = f.bank_mu {
            v["bank_mu"] = json!(bank);
        }
        if f.off_places {
            v["places"] = json!(true);
        }
        v["sources"] = crate::scatter::sources_json(&f.sources);
    }
    Ok(v)
}
fn describe(tx: &mut Tx<'_>, _: &Authority, p: &Value) -> Result<Outcome, ToolError> {
    let p = parse_params::<Describe>(p)?;
    let limit = tx.edit_limit();
    let map = tx.map()?;
    let object = map.object(id(p.id)?).ok_or(fantasymapcraft_engine::invalid!("id", "object does not exist"))?;
    let place = locate(map, object.id())?;
    let boxes = Boxes::of(tx, map, std::iter::once((place.0.kind, object)))?;
    let mut value = detail(tx, place, object, (limit, undo_base(map)), &boxes)?;
    crate::object_settings::tell(&mut value, map, object);
    Ok(Outcome { notices: boxes.notices(), ..Outcome::value(value) })
}
/// Stable view order: hand specialisation count, then latest retained committed edit.
/// Generic objects never use recency. No map, stacking or history is changed.
pub fn important_first(map: &Map, ids: impl IntoIterator<Item = ObjectId>, history: Option<&fantasymapcraft_engine::history::History>) -> Vec<ObjectId> {
    ListOrder::default().important(map, ids, history)
}

/// Shared, lazy recency lookup for one view's ordering pass.
#[derive(Default)]
pub struct ListOrder {
    recent: Option<BTreeMap<ObjectId, usize>>,
}
impl ListOrder {
    fn important(&mut self, map: &Map, ids: impl IntoIterator<Item = ObjectId>, history: Option<&fantasymapcraft_engine::history::History>) -> Vec<ObjectId> {
        let mut ids: Vec<_> = ids.into_iter().filter(|id| map.object(*id).is_some_and(|o| !is_tombstone(o))).collect();
        if !ids.iter().any(|id| map.object(*id).is_some_and(|o| specialisation(map, o) > 0)) {
            return ids;
        }
        let recent = self.recent.get_or_insert_with(|| {
            let mut recent = BTreeMap::new();
            if let Some(history) = history {
                for (i, step) in history.undo_steps().enumerate() {
                    for key in step.touched.iter() {
                        if let Key::Object(id) = key {
                            recent.insert(*id, i + 1);
                        }
                    }
                }
            }
            recent
        });
        ids.sort_by_cached_key(|id| {
            let count = map.object(*id).map_or(0, |o| specialisation(map, o));
            std::cmp::Reverse((count, if count == 0 { 0 } else { recent.get(id).copied().unwrap_or(0) }))
        });
        ids
    }

    /// Orders one node, sharing the history scan with other nodes in this pass.
    pub fn layer(&mut self, map: &Map, node: &LayerNode, history: Option<&fantasymapcraft_engine::history::History>) -> Vec<ObjectId> {
        let ids: Vec<_> = node.objects().iter().rev().copied().filter(|id| map.object(*id).is_some_and(|o| !is_tombstone(o))).collect();
        let owner = |id| map.object(id).and_then(|o| fill_owner(map, o));
        let mut groups: BTreeMap<Option<ObjectId>, Vec<ObjectId>> = BTreeMap::new();
        for &id in &ids {
            groups.entry(owner(id)).or_default().push(id);
        }
        let mut ordered: BTreeMap<_, _> = groups
            .into_iter()
            .map(|(fill, group)| {
                let sorted = if fill.is_some() || node.parent.is_some() { self.important(map, group, history) } else { group };
                (fill, sorted.into_iter())
            })
            .collect();
        ids.into_iter().filter_map(|id| ordered.get_mut(&owner(id)).and_then(Iterator::next)).collect()
    }
}

/// A layer's display order; tombstones are hidden from editor rows.
pub fn layer_list_order(map: &Map, node: &LayerNode, history: Option<&fantasymapcraft_engine::history::History>) -> Vec<ObjectId> {
    ListOrder::default().layer(map, node, history)
}

fn specialisation(map: &Map, object: &Object) -> usize {
    let flags: Vec<bool> = match object.payload() {
        // Own colours (R5 SC5) are a hand change like the others: one flag, whatever the roles. Those its fill's mix gives are not.
        Payload::Instance { area: Some(_), placement: p, .. } => {
            let coloured = crate::scatter::coloured_by_hand(object.content(), crate::scatter::in_coloured_mix(map, object));
            vec![p.moved, p.scaled, p.variant, p.pinned, coloured]
        }
        Payload::Instance { xform: x, .. } => {
            vec![x.scale != fantasymapcraft_doc::object::SCALE_ONE, x.rotation != 0, x.flip, !object.content().style.is_empty()]
        }
        Payload::Label(l) => vec![
            l.overrides.rotation != 0,
            l.overrides.size_scale.is_some_and(|s| s != 1.0),
            l.overrides.flip,
            l.overrides.letter_spacing.is_some(),
            l.overrides.weight.is_some(),
            l.overrides.bare || l.overrides.halo.is_some(),
            l.overrides.offset_mu != 0.0,
            l.align != fantasymapcraft_doc::label::Align::Centre,
        ],
        _ => vec![],
    };
    flags.into_iter().filter(|v| *v).count()
}

fn list(tx: &mut Tx<'_>, _: &Authority, p: &Value) -> Result<Outcome, ToolError> {
    let p = parse_params::<List>(p)?;
    let limit = tx.edit_limit();
    let map = tx.map()?;
    let base = undo_base(map);
    let core = p.core.as_deref().map(core_kind).transpose()?;
    if core.is_some_and(|k| !map.layers().iter().any(|c| c.kind == k)) {
        return Err(fantasymapcraft_engine::invalid!("core", "is not in this map"));
    }
    if let Some(raw) = p.layer {
        check_layer(map, raw)?;
    }
    let mut ordering = ListOrder::default();
    let mut orders = BTreeMap::new();
    let mut children: BTreeMap<ObjectId, Vec<u64>> = BTreeMap::new();
    for c in map.layers() {
        for n in &c.nodes {
            let ids = ordering.layer(map, n, tx.history());
            for &id in &ids {
                if let Some(fill) = map.object(id).and_then(|o| fill_owner(map, o)) {
                    children.entry(fill).or_default().push(id.raw());
                }
            }
            orders.insert(n.id, ids);
        }
    }
    let mut found = Vec::new();
    for c in map.layers().iter().rev().filter(|c| core.is_none_or(|k| c.kind == k)) {
        for n in c.nodes.iter().rev().filter(|n| p.layer.is_none_or(|raw| n.id.0.raw() == raw)) {
            let mut ids = orders.remove(&n.id).unwrap_or_default();
            ids.extend(n.objects().iter().rev().copied().filter(|id| map.object(*id).is_some_and(|o| is_tombstone(o))));
            let indices: BTreeMap<_, _> = n.objects().iter().enumerate().map(|(i, id)| (*id, i)).collect();
            for id in ids {
                let index = indices.get(&id).copied().ok_or_else(|| ToolError::Failed(Message::new("An object left its layer.")))?;
                if let Some(o) = map.object(id).filter(|o| p.include_children || fill_owner(map, o).is_none()) {
                    found.push(((c, n, index), o));
                }
            }
        }
    }
    let boxes = Boxes::of(tx, map, found.iter().map(|((c, ..), o)| (c.kind, *o)))?;
    let mut objects = Vec::new();
    let mut tombstones = Vec::new();
    for (place, o) in found {
        let mut value = detail(tx, place, o, (limit, base), &boxes)?;
        if matches!(o.payload(), Payload::FillArea(_)) {
            let all = children.get(&o.id()).map_or(&[][..], Vec::as_slice);
            let shown = if p.include_children { all } else { &all[..all.len().min(MAX_CHILD_IDS)] };
            value["children"] = json!(shown);
            value["child_count"] = json!(all.len());
        }
        if is_tombstone(o) {
            tombstones.push(value);
        } else {
            objects.push(value);
        }
    }
    objects.extend(tombstones);
    Ok(Outcome { notices: boxes.notices(), ..Outcome::value(json!({ "objects": objects })) })
}
fn check_layer(map: &Map, raw: u64) -> Result<(), ToolError> {
    let layer = LayerId(id(raw)?);
    if map.layers().iter().any(|c| c.node(layer).is_some()) { Ok(()) } else { Err(fantasymapcraft_engine::invalid!("layer", "is not in this map")) }
}
// Integer winding over a region's directed edges, with the boundary included. Canonical rings
// orient holes oppositely.
pub(crate) fn contains(edges: impl Iterator<Item = (GridPoint, GridPoint)>, p: GridPoint) -> bool {
    let mut winding = 0i64;
    for (a, b) in edges {
        match crate::interact::select::winding_step(a, b, p) {
            None => return true,
            Some(w) => winding += w,
        }
    }
    winding != 0
}

/// Whether `region` holds `p`, its boundary included.
pub(crate) fn region_contains(region: &MultiPolygon, p: GridPoint) -> bool {
    contains(region.rings().flat_map(|r| r.edges()), p)
}
// What is drawn at the point (`interact::select`, C3): an index of the point alone, built past
// it by the widest tolerance as the canvas's is, so both answer alike.
fn at(tx: &mut Tx<'_>, _: &Authority, p: &Value) -> Result<Outcome, ToolError> {
    use crate::interact::select::{HitIndex, Inputs};
    let p = parse_params::<At>(p)?;
    let limit = tx.edit_limit();
    let map = tx.map()?;
    let base = undo_base(map);
    let point = GridPoint::from_mu(Mu(p.x), Mu(p.y)).map_err(|e| ToolError::from_explain(&e))?;
    point.check(&map.meta().limits).map_err(|e| ToolError::from_explain(&e))?;
    if let Some(layers) = &p.layers {
        for &raw in layers {
            check_layer(map, raw)?;
        }
    }
    let tolerance_mu = p.tolerance_mu.unwrap_or(0.0);
    let tolerance = Quanta((tolerance_mu * QUANTA_PER_MU as f64).round() as i64);
    let inputs = Inputs::of_tx(tx)?;
    let index = {
        let mut work = Work::new(Budget::default(), tx.cancel(), tx.progress());
        HitIndex::build(&inputs, GridRect::new(point, point), &mut work).map_err(|e| ToolError::from_explain(&e))?
    };
    let layers: Option<Vec<LayerId>> = p.layers.as_ref().map(|l| l.iter().filter_map(|&raw| ObjectId::from_raw(raw).map(LayerId)).collect());
    let picked = index.pick(point, tolerance, layers.as_deref()).ok_or(fantasymapcraft_engine::invalid!("point", "is outside the area searched"))?;
    let mut objects = Vec::new();
    let placed = |hit: &crate::interact::select::Hit| Some((hit.place(map)?, map.object(hit.object)?));
    let boxes = Boxes::of(tx, map, picked.hits.iter().filter_map(placed).map(|((c, ..), o)| (c.kind, o)))?;
    for hit in &picked.hits {
        let Some((place, o)) = placed(hit) else { continue };
        let mut d = detail(tx, place, o, (limit, base), &boxes)?;
        // A Battle plan's door, window or arch hit: which, and whether its layer is locked.
        if let (Some((id, locked)), Some(d)) = (hit.opening, d.as_object_mut()) {
            d.insert("opening".into(), json!({ "id": id, "locked": locked }));
        }
        objects.push(d);
    }
    let mut outcome =
        Outcome::value(json!({ "objects": objects, "tolerance_mu": tolerance_mu, "inputs": inputs.to_json(), "skipped_marks": picked.skipped_marks }));
    outcome.notices = boxes.notices();
    if picked.skipped_marks > 0 {
        outcome.notices.push(Message::plural(
            "{n} group of painted marks in a visible layer was not tested: marks are not drawn here yet.",
            "{n} groups of painted marks in visible layers were not tested: marks are not drawn here yet.",
            picked.skipped_marks,
        ));
    }
    Ok(outcome)
}
/// What a shape selects (`interact::select`, C4): an index of the shape's bounds, built past them by
/// the widest tolerance as the canvas's is, so both answer alike.
fn within(tx: &mut Tx<'_>, _: &Authority, p: &Value) -> Result<Outcome, ToolError> {
    use crate::interact::select::{Extents, HitIndex, Inputs, allowance};
    use crate::interact::shape::Shape;
    let p = parse_params::<Within>(p)?;
    let limit = tx.edit_limit();
    let map = tx.map()?;
    let base = undo_base(map);
    let limits = map.meta().limits;
    let point = |x: f64, y: f64| -> Result<GridPoint, ToolError> {
        let q = GridPoint::from_mu(Mu(x), Mu(y)).map_err(|e| ToolError::from_explain(&e))?;
        q.check(&limits).map_err(|e| ToolError::from_explain(&e))?;
        Ok(q)
    };
    let shape = match (&p.rect, &p.ring) {
        (Some([x0, y0, x1, y1]), None) => Shape::rect(GridRect::new(point(*x0, *y0)?, point(*x1, *y1)?), &limits)?,
        (None, Some(ring)) => Shape::ring(&ring.iter().map(|[x, y]| point(*x, *y)).collect::<Result<Vec<_>, _>>()?, &limits)?,
        _ => return Err(fantasymapcraft_engine::invalid!("shape", "give exactly one of box and ring")),
    };
    if let Some(layers) = &p.layers {
        for &raw in layers {
            check_layer(map, raw)?;
        }
    }
    let tolerance_mu = p.tolerance_mu.unwrap_or(0.0);
    let shape = shape.grown(Quanta((tolerance_mu * QUANTA_PER_MU as f64).round() as i64), &limits)?;
    let inputs = Inputs::of_tx(tx)?;
    let layers: Option<Vec<LayerId>> = p.layers.as_ref().map(|l| l.iter().filter_map(|&raw| ObjectId::from_raw(raw).map(LayerId)).collect());
    let found = match shape.bounds() {
        // The build and the query each on a meter of their own, as the canvas runs them.
        Some(bounds) => {
            let index = HitIndex::build(&inputs, bounds, &mut Work::new(allowance(), tx.cancel(), tx.progress())).map_err(|e| ToolError::from_explain(&e))?;
            index
                .within(&inputs, &shape, layers.as_deref(), &mut Extents::new(), &mut Work::new(allowance(), tx.cancel(), tx.progress()))
                .map_err(|e| ToolError::from_explain(&e))?
                .ok_or(fantasymapcraft_engine::invalid!("shape", "is outside the area searched"))?
        }
        // A shape that encloses nothing holds nothing.
        None => crate::interact::select::Within::default(),
    };
    let placed = |hit: &crate::interact::select::Hit| Some((hit.place(map)?, map.object(hit.object)?));
    let boxes = Boxes::of(tx, map, found.inside.iter().chain(&found.locked).filter_map(placed).map(|((c, ..), o)| (c.kind, o)))?;
    let detailed = |hits: &[crate::interact::select::Hit]| -> Result<Vec<Value>, ToolError> {
        hits.iter().filter_map(placed).map(|(place, o)| detail(tx, place, o, (limit, base), &boxes)).collect()
    };
    let objects = detailed(&found.inside)?;
    let locked = detailed(&found.locked)?;
    let name = |id: ObjectId| format!("{} ({})", map.object(id).map(|o| resolved_name(o)).unwrap_or_default(), id.raw());
    let unchecked: Vec<Value> = found
        .unchecked
        .iter()
        .map(|(hit, why)| json!({ "id": hit.object.raw(), "name": map.object(hit.object).map(|o| resolved_name(o)), "why": why.english() }))
        .collect();
    let mut outcome = Outcome::value(json!({ "objects": objects, "locked": locked, "unchecked": unchecked, "tolerance_mu": tolerance_mu,
        "inputs": inputs.to_json(), "skipped_marks": found.skipped_marks }));
    outcome.notices = boxes.notices();
    let names = |hits: &mut dyn Iterator<Item = ObjectId>| {
        let all: Vec<String> = hits.map(name).collect();
        if all.len() > 32 { format!("{}, and {} more", all[..32].join(", "), all.len() - 32) } else { all.join(", ") }
    };
    if !found.locked.is_empty() {
        outcome.notices.push(
            Message::plural(
                "{n} locked object inside the shape was left out: {names}.",
                "{n} locked objects inside the shape were left out: {names}.",
                u64::try_from(found.locked.len()).unwrap_or(u64::MAX),
            )
            .with("names", names(&mut found.locked.iter().map(|h| h.object))),
        );
    }
    if !found.unchecked.is_empty() {
        outcome.notices.push(
            Message::plural(
                "{n} object inside the shape's bounds could not be checked against its whole drawing and was left out: {names}.",
                "{n} objects inside the shape's bounds could not be checked against their whole drawing and were left out: {names}.",
                u64::try_from(found.unchecked.len()).unwrap_or(u64::MAX),
            )
            .with("names", names(&mut found.unchecked.iter().map(|(h, _)| h.object))),
        );
    }
    if found.skipped_marks > 0 {
        outcome.notices.push(Message::plural(
            "{n} group of painted marks in a visible layer was not tested: marks are not drawn here yet.",
            "{n} groups of painted marks in visible layers were not tested: marks are not drawn here yet.",
            found.skipped_marks,
        ));
    }
    Ok(outcome)
}
/// The most instances one deletion removes with the fills it deletes.
pub const MAX_CLEARED: usize = crate::scatter::MAX_PLACED;

/// The instances (including tombstones) owned by deleted fills, excluding explicitly named ids.
fn members_of(map: &Map, deleted: &BTreeSet<ObjectId>) -> Vec<ObjectId> {
    let fills = deleted.iter().any(|&id| matches!(map.object(id).map(|o| o.payload()), Some(Payload::FillArea(_))));
    if !fills {
        return Vec::new();
    }
    map.objects()
        .iter()
        .filter_map(|o| match o.payload() {
            Payload::Instance { area: Some((fill, _)), .. }
                if deleted.contains(fill) && !deleted.contains(&o.id()) && matches!(map.object(*fill).map(|f| f.payload()), Some(Payload::FillArea(_))) =>
            {
                Some(o.id())
            }
            _ => None,
        })
        .collect()
}
fn id_list(ids: &[u64]) -> String {
    const MAX: usize = 32;
    let listed = ids.iter().take(MAX).map(u64::to_string).collect::<Vec<_>>().join(", ");
    if ids.len() > MAX { format!("{listed}, and {} more", ids.len() - MAX) } else { listed }
}

pub(crate) fn delete(tx: &mut Tx<'_>, _: &Authority, p: &Value) -> Result<Outcome, ToolError> {
    remove(tx, &parse_params::<Delete>(p)?.ids)
}

/// Deletes the objects `ids`, as `object.delete` does, however many they are: all of them, or none and why.
pub(crate) fn remove(tx: &mut Tx<'_>, ids: &[u64]) -> Result<Outcome, ToolError> {
    let named: BTreeSet<ObjectId> = ids.iter().map(|&raw| id(raw)).collect::<Result<_, _>>()?;
    // A fill and its symbols are one user object: remove them in the same undo step.
    let with_fills = members_of(tx.map()?, &named);
    if with_fills.len() > MAX_CLEARED {
        return Err(ToolError::Failed(
            Message::new(concat!(
                "Deleting these fills would also remove {count} symbols, more than one deletion removes ({max}): ",
                "delete fewer fills at once.",
            ))
            .with("count", with_fills.len().to_string())
            .with("max", MAX_CLEARED.to_string()),
        ));
    }
    // Validate the entire batch before staging any removal. A failed stage never enters pending.
    // Each object alone first, by name: its lock, and what undoing its deletion alone costs.
    let limit = tx.edit_limit();
    let map = tx.map()?;
    let base = undo_base(map);
    let wanted: BTreeSet<_> = named.iter().copied().chain(with_fills.iter().copied()).collect();
    let mut located = BTreeMap::new();
    for core in map.layers() {
        for node in &core.nodes {
            for (index, &object) in node.objects().iter().enumerate() {
                if wanted.contains(&object) {
                    located.insert(object, (core, node, index));
                }
            }
        }
    }
    for raw in ids.iter().copied().chain(with_fills.iter().map(|t| t.raw())) {
        let id = id(raw)?;
        let place = located.get(&id).copied().ok_or_else(|| ToolError::Failed(Message::new("Object {id} does not exist.").with("id", raw.to_string())))?;
        let (core, node, _) = place;
        let o = map.object(id).ok_or(fantasymapcraft_engine::invalid!("id", "object does not exist"))?;
        if o.locked() || core.is_locked(node.id) || fill_owner(map, o).and_then(|f| map.object(f)).is_some_and(|f| f.locked()) {
            if let Some(fill) = fill_owner(map, o).filter(|fill| named.contains(fill)) {
                let name = map.object(fill).map(|o| resolved_name(o)).unwrap_or_default().into_owned();
                return Err(ToolError::Failed(
                    Message::new("Fill {id} ({name}) cannot be deleted because one of its symbols is locked.")
                        .with("id", fill.raw().to_string())
                        .with("name", name),
                ));
            }
            let refused = crate::object_edit::lock_on(map, id);
            return Err(refused.unwrap_or_else(|| ToolError::Failed(Message::new("Object {id} is locked.").with("id", raw.to_string()))));
        }
        let (patch, alone) = restore(place, o, base)?;
        if alone.bytes() > limit {
            return Err(ToolError::Failed(
                Message::new("Object {id} ({name}) needs {bytes} restore bytes; limit is {limit}.")
                    .with("id", raw.to_string())
                    .with("name", resolved_name(o).into_owned())
                    .with("bytes", alone.bytes().to_string())
                    .with("limit", limit.to_string()),
            ));
        }
        // The journal codec's own check, run only where deletion needs it, not per queried object;
        // not its format-0 policy, so a release build deletes in memory too (#203).
        patch.check_records(MAX_PATCH_BYTES).map_err(|e| ToolError::from_explain(&e))?;
    }
    // Decided on the map before any removal: an instance whose fill goes in the same call is
    // removed with it, whatever the order of the ids.
    let (mut tombstoned, mut cleared, mut alone, mut with_fill) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    let before = tx.map()?.clone();
    let (mut replaces, mut removes) = (BTreeMap::new(), BTreeSet::new());
    for &raw in ids {
        let id = id(raw)?;
        match tombstone(&before, id, &named) {
            Some(content) => {
                replaces.insert(id, content);
                tombstoned.push(raw);
            }
            None => {
                if let Some(o) = before.object(id)
                    && is_tombstone(o)
                {
                    cleared.push(raw);
                    if matches!(o.payload(), Payload::Instance { area: Some((fill, _)), .. } if named.contains(fill)) {
                        with_fill.push(raw);
                    } else {
                        alone.push(raw);
                    }
                }
                removes.insert(id);
            }
        }
    }
    for id in with_fills {
        removes.insert(id);
        let raw = id.raw();
        if before.object(id).is_some_and(|o| is_tombstone(o)) {
            cleared.push(raw);
            with_fill.push(raw);
        }
    }
    // A road or junction takes the whole deletion through the network's settle (R5 LI5a), the
    // tombstones it makes and clears with it, so it stays one undo step: a junction it leaves with
    // fewer than two steps goes too, and the tags to a deleted junction are dropped; no other road
    // moves. A clean-up that needs a locked object refuses the whole deletion before anything is
    // staged.
    let network = named.iter().filter_map(|&id| before.object(id)).any(|o| matches!(o.payload(), Payload::Line(_) | Payload::Junction(_)));
    let patches = if network {
        let mut work = crate::junction::Work::new();
        let net = crate::junction::Net::scan(&before, &mut work)?;
        crate::junction::settled(tx, &net, crate::junction::Plan { inserts: Vec::new(), replaces, removes })?
    } else {
        let replaced = replaces.into_iter().map(|(id, content)| Patch::ObjectReplace { id, content });
        replaced.chain(removes.into_iter().map(|id| Patch::ObjectRemove { id })).collect()
    };
    // Then the whole edit: everything the deletion stages (the tombstones it makes and clears, the
    // instances that go with their fill, the network's clean-ups) before it is staged, and its
    // undo and redo once it is, each one edit, counted as the write counts them (`EditCost`, a
    // header included). The undo and redo are what History writes, `format::diff` between the map
    // as it was and as the staging leaves it, so the patches are applied once, by the staging
    // itself; a refusal after it drops the staging whole, as any failed command's.
    let fill_size_refusal = |error: ToolError| {
        if named.iter().any(|id| before.object(*id).is_some_and(|o| matches!(o.payload(), Payload::FillArea(_)))) {
            let key = if named.len() == 1 {
                "This fill has too many symbols to keep for undo within this session's history limit ({limit} bytes). Nothing was changed."
            } else {
                "These objects together, including the fills' symbols, need more space for undo than this session's history limit ({limit} bytes). Nothing was changed. Delete fewer objects at once."
            };
            ToolError::Failed(Message::new(key).with("limit", limit.to_string()))
        } else {
            error
        }
    };
    deletion_fits(&patches, limit).map_err(&fill_size_refusal)?;
    // A quarter's buildings that wear its colours lose them with it, so those left are the ones recoloured by hand.
    for &quarter in &named {
        let Some(look) = before.object(quarter).filter(|o| matches!(o.payload(), Payload::Quarter(_))).map(|o| &o.content().style) else { continue };
        if look.is_empty() {
            continue;
        }
        for id in crate::houses::town::wearing(&before, quarter, look).into_iter().filter(|id| !named.contains(id)) {
            tx.apply(Patch::ObjectStyle { id, style: Default::default() })?;
        }
    }
    for p in patches {
        tx.apply(p)?;
    }
    history_fits(&before, tx.map()?, limit).map_err(fill_size_refusal)?;
    let mut outcome = Outcome::value(json!({ "deleted": ids, "tombstoned": tombstoned, "cleared": cleared }));
    if !alone.is_empty() {
        let msg = "Tombstones {ids} were cleared: deriving their fill again may place symbols there.";
        outcome.notices.push(Message::new(msg).with("ids", id_list(&alone)));
    }
    if !with_fill.is_empty() {
        outcome.notices.push(Message::new("Tombstones {ids} went with their fill.").with("ids", id_list(&with_fill)));
    }
    Ok(outcome)
}

/// Refuses a deletion that stages `patches` when it would pass the session's edit limit.
pub(crate) fn deletion_fits(patches: &[Patch], limit: usize) -> Result<(), ToolError> {
    let mut deletion = EditCost::new();
    for p in patches {
        deletion.add(p).check(limit)?;
    }
    Ok(())
}

/// Refuses a deletion from `before` to `after` whose undo or redo would pass the session's edit
/// limit (see `delete`).
pub(crate) fn history_fits(before: &Map, after: &Map, limit: usize) -> Result<(), ToolError> {
    let cost = |from: &Map, to: &Map| -> Result<EditCost, ToolError> {
        let mut cost = EditCost::new();
        for p in &diff(from, to).map_err(|e| ToolError::from_explain(&e))? {
            cost.add(p);
        }
        Ok(cost)
    };
    let undo = cost(after, before)?;
    if undo.bytes() > limit {
        return Err(ToolError::Failed(
            Message::new("These objects together need {bytes} restore bytes; limit is {limit}. Delete them in smaller batches.")
                .with("bytes", undo.bytes().to_string())
                .with("limit", limit.to_string()),
        ));
    }
    undo.check(limit)?;
    cost(before, after)?.check(limit)
}

/// An instance its fill area still names, as deleted: a tombstone, which keeps its slot empty when
/// the fill is derived again (HP-05, R5 SC4); what stands in a street's row or a quarter the same. `None` for every other object, a tombstone included,
/// which is removed, and an instance whose fill is among `deleted` too.
fn tombstone(map: &Map, id: ObjectId, deleted: &BTreeSet<ObjectId>) -> Option<fantasymapcraft_doc::ObjectContent> {
    let mut content = map.object(id)?.content().clone();
    let Payload::Instance { area: Some((fill, _)), placement, .. } = &mut content.payload else { return None };
    if placement.tombstone
        || deleted.contains(fill)
        || !(matches!(map.object(*fill).map(|o| o.payload()), Some(Payload::FillArea(_)))
            || crate::houses::town::is_house(map, id)
            || crate::walls::plan::is_part(map, id))
    {
        return None;
    }
    placement.tombstone = true;
    Some(content)
}

#[cfg(test)]
mod tests {
    #[test]
    fn name_derivation_reads_only_the_prefix_of_a_long_label() {
        let text = "northern mountains ".repeat(10_000);
        let mut read = 0;
        let name = super::label_name(text.chars().inspect(|_| read += 1));
        assert!(name.ends_with('…'));
        assert!(read < text.len() / 100, "row work must not grow with the full label");
    }

    /// #442 review: no more than [`super::NAME_READ`] characters are read; a mark joined to a space
    /// is not cut from it by the word rule, nor at the read limit; whitespace read up to the limit
    /// keeps the last letter.
    #[test]
    fn a_name_cut_reads_within_its_bound_and_never_splits_a_cluster() {
        let mut read = 0;
        let name = super::label_name(std::iter::repeat_n('a', 5000).inspect(|_| read += 1));
        assert!(read <= super::NAME_READ && name.ends_with('…'), "read {read}");
        let joined = format!("{}\u{0600} {}", "a".repeat(30), "b".repeat(40));
        let name = super::label_name(joined.chars());
        let prefix = name.strip_suffix('…').unwrap();
        assert!(!prefix.ends_with('\u{0600}'), "the prepended mark stays with the space it joins: {prefix:?}");
        let spaced = format!("hello{}x", " ".repeat(1100));
        assert_eq!(super::label_name(spaced.chars()), "hello…", "the whitespace proves the last letter whole");
        let joined_at_limit = format!("hello\u{0600}{}x", " ".repeat(1100));
        assert_eq!(super::label_name(joined_at_limit.chars()), "hello…", "a mark joining the whitespace read goes with it");
    }

    use super::LOCATES;
    use fantasymapcraft_derive::{CancelToken, NoProgress};
    use fantasymapcraft_engine::{Authority, Caller, Session};
    use serde_json::{Value, json};

    fn call(s: &mut Session, name: &str, params: Value) -> Value {
        let r = crate::registry().unwrap();
        r.invoke(s, name, params, &Authority::without_files(Caller::Mcp), &CancelToken::new(), &NoProgress).unwrap().value
    }
    fn locates() -> usize {
        LOCATES.with(std::cell::Cell::get)
    }

    // Listing walks the layers once: a per-object `locate` would make it quadratic in the object count.
    #[test]
    fn listing_many_objects_locates_none_of_them_and_matches_describing_each() {
        let mut s = Session::new();
        call(&mut s, "map.new", json!({"kind":"world"}));
        for _ in 0..40 {
            call(&mut s, "land.fill_polygon", json!({"rings":[[[0, 0], [10, 0], [10, 10], [0, 10]]]}));
        }
        let before = locates();
        let listed = call(&mut s, "object.list", json!({}))["objects"].as_array().unwrap().clone();
        assert!(listed.len() >= 40);
        assert_eq!(locates(), before, "object.list must not locate each object");
        let before = locates();
        let hits = call(&mut s, "object.at", json!({"x":1,"y":1}))["objects"].as_array().unwrap().len();
        assert!(hits >= 40);
        assert_eq!(locates(), before, "object.at must not locate each hit");
        for object in &listed {
            let before = locates();
            let described = call(&mut s, "object.describe", json!({"id":object["id"]}));
            assert!(locates() > before, "the probe must see describe's single lookup on this thread");
            assert_eq!(&described, object);
        }
    }
}
