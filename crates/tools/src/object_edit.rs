//! `object.rename`, `object.set_locked`, `object.duplicate` and `object.move` (R5 V2a): each one
//! transaction, so one undo step. A rename and a lock write `format`'s `ObjectMeta` patch;
//! duplicates insert objects, while moves replace their content, preserving identity.
//!
//! **Locks** (D54, D94 (a)). A locked object refuses a rename and a duplicate, and so does one in a
//! locked layer, group or core layer, for every caller, before anything is staged. `set_locked` on
//! the object itself is always allowed (else nothing could be unlocked), but refused inside a
//! locked layer, group or core layer, which is the lock to undo first.
//!
//! **Duplicates.** Each copy goes into its original's own layer, on top of it, moved by the
//! offset, with the original's name and style overrides (R4 K1); copies are made in the map's
//! stacking order, so they stack as their originals do. The editor's paste and Ctrl D run this
//! command. Placed symbols, lines, labels, realms and the compass copy (a map has one scale bar):
//! - a fill's symbol copies as one placed by hand: it names no fill, and keeps no overrides, so
//!   deriving the fill again neither moves nor removes it;
//! - a line copies with both ends free and no junctions: its joins (a river's lake or coast, a
//!   road's junctions and the roads it ends on) are not copied, and the outcome says so; a river
//!   keeps its mouth's side;
//! - a realm copies with its parent, so a province stays a province of the same realm; a province
//!   copied with its realm becomes a province of the realm's copy.
//!
//! Painted land, water and marks, fill areas (fill
//! the area again instead), road junctions (they exist only where roads meet), tombstones and the
//! frame are refused for duplication by name, before anything is staged.
//!
//! **Moves (D179).** The same translation geometry moves a selection without changing ids or
//! metadata. A fill carries every child, including pins and tombstones; independently moved
//! children keep their fill association and gain the hand-moved override. All lines at a
//! junction must move together, carrying that junction; partial selections refuse naming it.
//! Joined line ends likewise require both objects to move, preserving the join.
//! Land and water move whole, exactly, with their coast's detail (R5 CO2b): each is written as the
//! step alone (`format`'s `PaintedMove`). Painted marks and the frame refuse, as do locks and coordinates outside the map's limits.
//! The whole change is checked before any patches are applied.

use std::collections::{BTreeMap, BTreeSet};

use fantasymapcraft_base::{Arg, Message, ObjectId, units::Mu};
use fantasymapcraft_doc::{CoreLayer, Decoration, LabelAnchor, LayerNode, Line, LineEnd, Map, NodeKind, Object, ObjectContent, PaintedKind, Payload};
use fantasymapcraft_engine::tool::{Area, Effects, ModeSet, Outcome, ParamLimits, ParamType, Params, Status, ToolSpec, parse_params};
use fantasymapcraft_engine::{Authority, EditCost, Key, Keys, ReadWriteSet, ToolError, Tx};
use fantasymapcraft_format::Patch;
use fantasymapcraft_geom::{GridPoint, MultiPolygon, Polygon, Ring};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::line::check_name;
use crate::object::{MAX_IDS, id, ids, is_tombstone, locate};
use crate::symbol::objects_deps;
use crate::transform::within;

pub const SPECS: &[ToolSpec] = &[
    ToolSpec {
        id: "object.move",
        title: "Move objects",
        summary: "Moves objects by an offset in map units as one undo step. Land, water, symbols, lines, labels, realms, compass, scale bar and fills move; moved land or water keeps its strokes and its coast's detail, and nothing on it moves with it unless it is named too; a fill carries all its symbols and hand edits. Painted marks, the frame, locks and positions outside map limits are refused. Joined lines must be selected together. All lines at a junction must be selected together; their junction moves with them.",
        beginner: "Move the selected objects together.",
        area: Area::Object,
        modes: ModeSet::ALL,
        effects: Effects::EDITS,
        params: Params::of::<Move>(),
        limits: ParamLimits::SMALL,
        status: Status::Ready,
        deps: move_deps,
        run: move_objects,
    },
    ToolSpec {
        id: "object.duplicate",
        title: "Duplicate objects",
        summary: "Copies objects into their own layers, moved by an offset, in one undo step, returning the new ids. Placed symbols, rivers, routes, labels, realms and the compass copy; a fill's symbol copies as placed by hand, and a line's joins and junctions are not copied (its ends are left free). Painted land, water and marks, fill areas, junctions, tombstones, the scale bar and the frame are refused, and so are locked objects and objects in locked layers.",
        beginner: "Make copies of objects next to them.",
        area: Area::Object,
        modes: ModeSet::ALL,
        effects: Effects::EDITS,
        params: Params::of::<Duplicate>(),
        limits: ParamLimits::SMALL,
        status: Status::Ready,
        deps: duplicate_deps,
        run: duplicate,
    },
    ToolSpec {
        id: "object.rename",
        title: "Rename object",
        summary: "Gives an object a new name in one undo step; a locked object, or one in a locked layer, is refused.",
        beginner: "Change an object's name.",
        area: Area::Object,
        modes: ModeSet::ALL,
        effects: Effects::EDITS,
        params: Params::of::<Rename>(),
        limits: ParamLimits::SMALL,
        status: Status::Ready,
        deps: rename_deps,
        run: rename,
    },
    ToolSpec {
        id: "object.set_locked",
        title: "Lock or unlock objects",
        summary: "Locks or unlocks objects in one undo step. A locked object can still be unlocked; an object in a locked layer, group or core layer is refused until that is unlocked.",
        beginner: "Stop objects from being changed, or allow it again.",
        area: Area::Object,
        modes: ModeSet::ALL,
        effects: Effects::EDITS,
        params: Params::of::<SetLocked>(),
        limits: ParamLimits::SMALL,
        status: Status::Ready,
        deps: set_locked_deps,
        run: set_locked,
    },
];

/// `object.rename`'s parameters.
#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Rename {
    /// The object.
    pub id: u64,
    /// Its new name: 1 to 256 bytes, not only spaces.
    #[schemars(transform = fantasymapcraft_engine::tools::describe_name)]
    pub name: String,
}

impl ParamType for Rename {
    fn check(&self) -> Result<(), ToolError> {
        id(self.id)?;
        check_name(Some(&self.name), true)
    }
}

/// `object.set_locked`'s parameters.
#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SetLocked {
    /// 1 to 1024 objects.
    pub ids: Vec<u64>,
    /// Locked (`true`) or unlocked (`false`).
    pub locked: bool,
}

impl ParamType for SetLocked {
    fn check(&self) -> Result<(), ToolError> {
        ids(&self.ids, false)
    }
}

/// How far to move, by the two names the object commands have for it: `offset` here, `move_by` in `object.transform`.
pub(crate) fn one_offset(offset: Option<[f64; 2]>, move_by: Option<[f64; 2]>) -> Result<Option<[f64; 2]>, ToolError> {
    if offset.is_some() && move_by.is_some() {
        return Err(fantasymapcraft_engine::invalid!("offset", "and `move_by` are the same: give one of them"));
    }
    let by = offset.or(move_by);
    if by.is_some_and(|by| !by.iter().all(|&v| within(v))) {
        let field = if offset.is_some() { "offset" } else { "move_by" };
        return Err(fantasymapcraft_engine::invalid!(field, "must be finite and within the widest map"));
    }
    Ok(by)
}

/// [`one_offset`], which must be given.
fn an_offset(offset: Option<[f64; 2]>, move_by: Option<[f64; 2]>) -> Result<[f64; 2], ToolError> {
    one_offset(offset, move_by)?.ok_or(fantasymapcraft_engine::invalid!("offset", "must be given, `[dx, dy]` in map units"))
}

/// `object.duplicate`'s parameters.
#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Duplicate {
    /// 1 to 1024 objects.
    pub ids: Vec<u64>,
    /// How far the copies are moved from their originals, `[dx, dy]` in map units (`y` down);
    /// `[0, 0]` puts them on top of them.
    #[serde(default)]
    pub offset: Option<[f64; 2]>,
    /// The same as `offset`, as `object.transform` names it.
    #[serde(default)]
    pub move_by: Option<[f64; 2]>,
}

impl ParamType for Duplicate {
    fn check(&self) -> Result<(), ToolError> {
        ids(&self.ids, false)?;
        an_offset(self.offset, self.move_by).map(drop)
    }
}

/// Rigid translation of one selection, in a single undo step.
#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Move {
    /// 1 to 1024 selected objects; fill children and junctions are included automatically.
    pub ids: Vec<u64>,
    /// Translation `[dx, dy]` in map units (`y` down). Zero changes nothing.
    #[serde(default)]
    pub offset: Option<[f64; 2]>,
    /// The same as `offset`, as `object.transform` names it.
    #[serde(default)]
    pub move_by: Option<[f64; 2]>,
    /// The same as `offset`, a number each: how far right, 0 when only `dy` is given.
    #[serde(default)]
    pub dx: Option<f64>,
    /// How far down, 0 when only `dx` is given.
    #[serde(default)]
    pub dy: Option<f64>,
}
impl Move {
    fn by(&self) -> Result<[f64; 2], ToolError> {
        let apart = (self.dx.is_some() || self.dy.is_some()).then(|| [self.dx.unwrap_or(0.0), self.dy.unwrap_or(0.0)]);
        if apart.is_some() && (self.offset.is_some() || self.move_by.is_some()) {
            return Err(fantasymapcraft_engine::invalid!("dx", "and `dy` are the same as `offset`: give one of them"));
        }
        an_offset(self.offset.or(apart), self.move_by)
    }
}
impl ParamType for Move {
    fn check(&self) -> Result<(), ToolError> {
        ids(&self.ids, false)?;
        self.by().map(drop)
    }
}

fn lit(s: impl Into<String>) -> Arg {
    Arg::Literal(s.into())
}

pub(crate) fn raw_of(id: ObjectId) -> Arg {
    lit(id.raw().to_string())
}

// ---- reading the map ---------------------------------------------------------------------------

/// Where each of `wanted` sits, found in one walk of the layers, with its position in the map's
/// stacking order (bottom first); an id not in the map is refused by name.
pub(crate) fn places<'a>(map: &'a Map, wanted: &[u64]) -> Result<BTreeMap<ObjectId, (usize, &'a CoreLayer, &'a LayerNode)>, ToolError> {
    let set: BTreeSet<ObjectId> = wanted.iter().map(|&raw| id(raw)).collect::<Result<_, _>>()?;
    let mut found = BTreeMap::new();
    let mut order = 0usize;
    for core in map.layers() {
        for node in &core.nodes {
            for &o in node.objects() {
                if set.contains(&o) {
                    found.insert(o, (order, core, node));
                }
                order += 1;
            }
        }
    }
    for &raw in wanted {
        if !found.contains_key(&id(raw)?) {
            return Err(ToolError::Failed(Message::new("Object {id} does not exist.").with("id", lit(raw.to_string()))));
        }
    }
    Ok(found)
}

/// The refusal of an edit of object `object`, in `node` of `core`, when that layer, a group it is
/// in or the core layer is locked (D54), naming the one that is.
fn layer_lock(core: &CoreLayer, node: &LayerNode, object: ObjectId) -> Option<ToolError> {
    let text = |m: Message| Some(ToolError::Failed(m.with("id", raw_of(object))));
    if core.locked {
        return text(Message::new("Object {id} is in the {core} layer, which is locked. Unlock the layer first.").with("core", lit(core.kind.english_name())));
    }
    let mut at = Some(node);
    // A node is inside at most MAX_GROUP_DEPTH groups; the bound only keeps the walk finite.
    for _ in 0..=fantasymapcraft_doc::layer::MAX_GROUP_DEPTH {
        let n = at?;
        if n.locked {
            let m = match n.kind {
                NodeKind::Group => Message::new("Object {id} is in the group “{name}”, which is locked. Unlock the group first."),
                NodeKind::Layer { .. } => Message::new("Object {id} is in the layer “{name}”, which is locked. Unlock the layer first."),
            };
            return text(m.with("name", Arg::Text(n.name.clone())).with("layer", raw_of(n.id.0)));
        }
        at = n.parent.and_then(|p| core.node(p));
    }
    None
}

/// What keeps `object` as it is (D54), named: its own lock, its fill's, or that of its layer, of a group it is in or of the core layer. `None` when
/// nothing does.
pub(crate) fn lock_on(map: &Map, object: ObjectId) -> Option<ToolError> {
    let of = |m: Message| Some(ToolError::Failed(m.with("id", raw_of(object))));
    let o = map.object(object)?;
    if o.locked() {
        return of(Message::new("Object {id} is locked."));
    }
    if let Some(fill) = crate::object::fill_owner(map, o).filter(|f| map.object(*f).is_some_and(|f| f.locked())) {
        return of(Message::new("Object {id} is one of the symbols of fill {fill}, which is locked.").with("fill", raw_of(fill)));
    }
    let (core, node, _) = locate(map, object).ok()?;
    layer_lock(core, node, object)
}

/// The object `id`, refused when it or its layer is locked; `locked` is the refusal of the
/// object's own lock (with `{id}`).
pub(crate) fn unlocked<'a>(map: &'a Map, core: &CoreLayer, node: &LayerNode, id: ObjectId, locked: &'static str) -> Result<&'a Object, ToolError> {
    let object = map.object(id).ok_or_else(|| ToolError::Failed(Message::new("Object {id} does not exist.").with("id", raw_of(id))))?;
    if object.locked() || crate::object::fill_owner(map, object).and_then(|f| map.object(f)).is_some_and(|f| f.locked()) {
        return Err(ToolError::Failed(Message::new(locked).with("id", raw_of(id))));
    }
    match layer_lock(core, node, id) {
        Some(e) => Err(e),
        None => Ok(object),
    }
}

/// The refusal of a tombstone (a deleted symbol of a fill, never shown as an object), with `text`
/// (naming it by `{id}`).
fn tombstone(o: &Object, text: &'static str) -> Result<(), ToolError> {
    if is_tombstone(o) { Err(ToolError::Failed(Message::new(text).with("id", raw_of(o.id())))) } else { Ok(()) }
}

/// Reads each named object and the core layer that holds it (its locks); writes those core
/// layers, which the copies go into, and takes an id per copy.
fn duplicate_deps(p: &Value, map: Option<&Map>) -> ReadWriteSet {
    let Ok(p) = parse_params::<Duplicate>(p) else { return ReadWriteSet::default() };
    let (mut reads, mut writes) = (Keys::NONE, Keys::NONE);
    for &raw in &p.ids {
        if let Ok(id) = id(raw) {
            reads.insert(Key::Object(id));
            if let Some((core, _, _)) = map.and_then(|m| locate(m, id).ok()) {
                reads.insert(Key::Core(core.kind));
                writes.insert(Key::Core(core.kind));
            }
        }
    }
    // At most MAX_IDS (1024), checked before deps are read; a longer list reserves none and fails.
    let count = if p.ids.len() <= MAX_IDS { u32::try_from(p.ids.len()).unwrap_or(0) } else { 0 };
    let cores = map.into_iter().flat_map(Map::layers).map(|c| c.kind).filter(|c| writes.contains(Key::Core(*c))).collect::<Vec<_>>();
    for key in crate::surface::paint::rocks_and_waters(map, cores).iter() {
        reads.insert(*key);
        writes.insert(*key);
    }
    ReadWriteSet { reads, writes, ids: count }
}

fn rename_deps(p: &Value, map: Option<&Map>) -> ReadWriteSet {
    parse_params::<Rename>(p).map_or_else(|_| ReadWriteSet::default(), |p| objects_deps(&[p.id], map))
}

fn set_locked_deps(p: &Value, map: Option<&Map>) -> ReadWriteSet {
    parse_params::<SetLocked>(p).map_or_else(|_| ReadWriteSet::default(), |p| objects_deps(&p.ids, map))
}

// ---- object.rename and object.set_locked -------------------------------------------------------

fn rename(tx: &mut Tx<'_>, _: &Authority, params: &Value) -> Result<Outcome, ToolError> {
    let p = parse_params::<Rename>(params)?;
    let map = tx.map()?;
    let object = id(p.id)?;
    let (core, node, _) = locate(map, object)?;
    let o = unlocked(map, core, node, object, "Object {id} is locked. Unlock it to rename it.")?;
    tombstone(o, "Object {id} is a tombstone (a deleted symbol of a fill), which cannot be renamed.")?;
    let changed = o.name() != p.name;
    if changed {
        let patch = Patch::ObjectMeta { id: object, name: p.name.clone(), locked: o.locked() };
        tx.apply(patch)?;
    }
    let mut outcome = Outcome::value(json!({ "id": p.id, "name": p.name, "changed": changed }));
    if !changed {
        outcome.notices.push(Message::new("Object {id} already has that name; nothing changed.").with("id", lit(p.id.to_string())));
    }
    Ok(outcome)
}

fn set_locked(tx: &mut Tx<'_>, _: &Authority, params: &Value) -> Result<Outcome, ToolError> {
    let p = parse_params::<SetLocked>(params)?;
    let map = tx.map()?;
    let found = places(map, &p.ids)?;
    let (mut patches, mut changed, mut unchanged) = (Vec::new(), Vec::new(), Vec::new());
    for &raw in &p.ids {
        let object = id(raw)?;
        let Some(&(_, core, node)) = found.get(&object) else { continue };
        // The object's own lock never stops this; its layer's does (D54).
        if let Some(e) = layer_lock(core, node, object) {
            return Err(e);
        }
        let o = map.object(object).ok_or_else(|| ToolError::Failed(Message::new("Object {id} does not exist.").with("id", lit(raw.to_string()))))?;
        // A locked tombstone would stop its fill's deletion where no one sees it: one is never
        // locked, but one locked already (by an older build or a file) can still be unlocked.
        if p.locked {
            tombstone(o, "Object {id} is a tombstone (a deleted symbol of a fill), which cannot be locked.")?;
        }
        if o.locked() == p.locked {
            unchanged.push(raw);
        } else {
            patches.push(Patch::ObjectMeta { id: object, name: o.name().to_owned(), locked: p.locked });
            changed.push(raw);
        }
    }
    for patch in patches {
        tx.apply(patch)?;
    }
    let mut outcome = Outcome::value(json!({ "locked": p.locked, "changed": changed, "unchanged": unchanged }));
    if changed.is_empty() {
        let text = if p.locked { "Every object named is locked already; nothing changed." } else { "No object named is locked; nothing changed." };
        outcome.notices.push(Message::new(text));
    }
    Ok(outcome)
}

// ---- object.duplicate --------------------------------------------------------------------------

/// What a copy changed that the outcome says.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Said {
    Nothing,
    /// A fill's symbol, now placed by hand.
    FromFill,
    /// A line whose joins or junctions were dropped.
    Unjoined,
}

/// The refusal of a kind that is not copied, naming the object and why.
fn not_copied(id: ObjectId, text: &'static str) -> ToolError {
    ToolError::Failed(Message::new(text).with("id", raw_of(id)))
}

/// `p` moved by `by`, inside the map's limits; refused naming object `id`.
fn moved(p: GridPoint, by: GridPoint, map: &Map, id: ObjectId) -> Result<GridPoint, ToolError> {
    let outside = || ToolError::Failed(Message::new("Object {id} would lie outside the map's limits. Use a smaller offset.").with("id", raw_of(id)));
    let q = GridPoint::new(p.x.checked_add(by.x).ok_or_else(outside)?, p.y.checked_add(by.y).ok_or_else(outside)?);
    q.check(&map.meta().limits).map_err(|_| outside())?;
    Ok(q)
}

/// Shared relative translation for the symbols both move commands support.
pub(crate) fn translate_instance(map: &Map, id: ObjectId, payload: &mut Payload, by: GridPoint) -> Result<(), ToolError> {
    if let Payload::Instance { xform, area, placement, .. } = payload {
        let at = moved(xform.point(), by, map, id)?;
        (xform.x, xform.y) = (at.x, at.y);
        placement.moved |= area.is_some();
    }
    Ok(())
}

/// `region` moved by `by`. A move keeps a ring's order and turning, so the moved rings are the
/// canonical rings of the moved region.
fn moved_region(region: &MultiPolygon, by: GridPoint, map: &Map, id: ObjectId) -> Result<MultiPolygon, ToolError> {
    let limits = map.meta().limits;
    let ring = |r: &Ring| -> Result<Ring, ToolError> {
        let points = r.points().iter().map(|&p| moved(p, by, map, id)).collect::<Result<Vec<_>, _>>()?;
        Ring::new(points, &limits).map_err(|e| ToolError::from_explain(&e))
    };
    let polygons = region
        .polygons()
        .iter()
        .map(|p| Ok(Polygon::new(ring(p.outer())?, p.holes().iter().map(ring).collect::<Result<Vec<_>, ToolError>>()?)))
        .collect::<Result<Vec<_>, ToolError>>()?;
    Ok(MultiPolygon::new(polygons))
}

/// The copy of `o`, object `id`'s content, moved by `by`: unlocked, with its name and style overrides, and what
/// the outcome says of it; refused by name for the kinds that are not copied (see the [module](self) docs).
pub(crate) fn copy_of(map: &Map, id: ObjectId, o: &ObjectContent, by: GridPoint) -> Result<(ObjectContent, Said), ToolError> {
    let mut said = Said::Nothing;
    let payload = match &o.payload {
        Payload::Painted { kind: PaintedKind::Region, .. } => {
            return Err(not_copied(id, "Object {id} is painted land or water, which cannot be duplicated yet. Paint the copy instead."));
        }
        Payload::Painted { kind: PaintedKind::MarkGroup, .. } => {
            return Err(not_copied(id, "Object {id} is a group of painted marks, which cannot be duplicated yet. Paint the copy instead."));
        }
        Payload::FillArea(_) => {
            return Err(not_copied(id, "Object {id} is a fill area, which cannot be duplicated. Fill the new area with symbols instead."));
        }
        Payload::Junction(_) => {
            return Err(not_copied(id, "Object {id} is a road junction, which cannot be duplicated: it exists only where roads meet."));
        }
        Payload::Decoration(Decoration::Frame(_)) => {
            return Err(not_copied(id, "Object {id} is the map's frame, which cannot be duplicated: a map has one frame."));
        }
        Payload::Instance { placement, .. } if placement.tombstone => {
            return Err(not_copied(id, "Object {id} is a tombstone (a deleted symbol of a fill), which cannot be duplicated."));
        }
        Payload::Instance { choice, xform, area, .. } => {
            if area.is_some() {
                said = Said::FromFill;
            }
            let mut xform = *xform;
            let at = moved(xform.point(), by, map, id)?;
            (xform.x, xform.y) = (at.x, at.y);
            // Placed by hand: it names no fill and keeps no overrides, which only a fill's symbols have.
            Payload::Instance { choice: choice.clone(), xform, area: None, placement: Default::default() }
        }
        Payload::Line(line) => {
            if line.ends.iter().any(|e| *e != LineEnd::Free) || !line.junctions.is_empty() {
                said = Said::Unjoined;
            }
            let steps = line.steps.iter().map(|&p| moved(p, by, map, id)).collect::<Result<Vec<_>, _>>()?;
            // Its bridges' size, but not one river's: it may lie where no such river is, or on another map.
            let bridges = line.bridges.as_ref().and_then(|b| b.size).map(|size| fantasymapcraft_doc::RoadBridges { size: Some(size), over: Vec::new() });
            let copy = Line { steps, ends: [LineEnd::Free; 2], junctions: Vec::new(), houses: None, bridges, ..line.clone() };
            // Built as every stored line is, within the budget it is drawn with.
            Payload::Line(crate::line::checked(map, copy)?)
        }
        Payload::Label(label) => {
            let anchor = match &label.anchor {
                LabelAnchor::Point(p) => LabelAnchor::Point(moved(*p, by, map, id)?),
                LabelAnchor::Curve(c) => LabelAnchor::Curve(c.iter().map(|&p| moved(p, by, map, id)).collect::<Result<_, _>>()?),
            };
            let mut label = label.clone();
            label.anchor = anchor;
            Payload::Label(label)
        }
        Payload::Realm(realm) => {
            // The parent is kept: a province's copy is a province of the same realm.
            let mut realm = realm.clone();
            realm.intent = moved_region(&realm.intent, by, map, id)?;
            Payload::Realm(realm)
        }
        Payload::Biome(biome) => {
            let mut biome = biome.clone();
            biome.area = moved_region(&biome.area, by, map, id)?;
            Payload::Biome(biome)
        }
        Payload::Surface(surface) => Payload::Surface(fantasymapcraft_doc::Surface { area: moved_region(&surface.area, by, map, id)?, ..surface.clone() }),
        // What stands in it stays behind: the copy fills itself.
        Payload::Quarter(quarter) => Payload::Quarter(fantasymapcraft_doc::Quarter { area: moved_region(&quarter.area, by, map, id)?, ..quarter.clone() }),
        // Its towers and gates stay behind too: the copy builds its own, and its body with them.
        Payload::Wall(wall) => Payload::Wall(fantasymapcraft_doc::TownWall {
            steps: wall.steps.iter().map(|&p| moved(p, by, map, id)).collect::<Result<_, _>>()?,
            body: MultiPolygon::default(),
            ..wall.clone()
        }),
        Payload::Decoration(Decoration::PlaceKey(key)) => {
            let mut key = key.clone();
            key.at = moved(key.at, by, map, id)?;
            Payload::Decoration(Decoration::PlaceKey(key))
        }
        Payload::Decoration(Decoration::Title(title)) => {
            let mut title = title.clone();
            title.at = moved(title.at, by, map, id)?;
            Payload::Decoration(Decoration::Title(title))
        }
        Payload::Decoration(Decoration::ScaleBar(bar)) => {
            let mut bar = bar.clone();
            // Both its ends stay on the map's grid.
            moved(crate::finish::right_end(bar.at, bar.length_mu), by, map, id)?;
            bar.at = moved(bar.at, by, map, id)?;
            Payload::Decoration(Decoration::ScaleBar(bar))
        }
        // A kind added later is refused until its copy is built.
        _ => return Err(not_copied(id, "Object {id} is of a kind that cannot be duplicated yet.")),
    };
    // Its style overrides (R4 K1) are its own look, so the copy keeps them.
    Ok((ObjectContent { style: o.style.clone(), ..ObjectContent::new(o.name.clone(), payload) }, said))
}

/// Refuses what a map has one of, which a move carries and a copy does not.
pub(crate) fn one_a_map(id: ObjectId, payload: &Payload) -> Result<(), ToolError> {
    let text = match payload {
        Payload::Decoration(Decoration::ScaleBar(_)) => "Object {id} is the map's scale bar, which cannot be duplicated: a map has one scale bar.",
        Payload::Decoration(Decoration::PlaceKey(_)) => "Object {id} is the map's key of places, which cannot be duplicated: a map has one key.",
        Payload::Decoration(Decoration::Title(_)) => "Object {id} is the map's title box, which cannot be duplicated: a map has one title box.",
        _ => return Ok(()),
    };
    Err(not_copied(id, text))
}

fn id_list(ids: &[u64]) -> String {
    const MAX: usize = 32;
    let listed = ids.iter().take(MAX).map(u64::to_string).collect::<Vec<_>>().join(", ");
    if ids.len() > MAX { format!("{listed}, and {} more", ids.len() - MAX) } else { listed }
}

pub(crate) fn duplicate(tx: &mut Tx<'_>, _: &Authority, params: &Value) -> Result<Outcome, ToolError> {
    let p = parse_params::<Duplicate>(params)?;
    let [dx, dy] = an_offset(p.offset, p.move_by)?;
    let by = GridPoint::from_mu(Mu(dx), Mu(dy)).map_err(|e| ToolError::from_explain(&e))?;
    let limit = tx.edit_limit();
    let map = tx.map()?;
    let found = places(map, &p.ids)?;
    // Every object checked and copied, in the order named, before anything is staged.
    let mut copies = Vec::with_capacity(p.ids.len());
    let (mut from_fill, mut unjoined) = (Vec::new(), Vec::new());
    for &raw in &p.ids {
        let object = id(raw)?;
        let Some(&(order, core, node)) = found.get(&object) else { continue };
        let o = unlocked(map, core, node, object, "Object {id} is locked. Unlock it to duplicate it.")?;
        if tx.cancel().is_cancelled() {
            return Err(ToolError::Cancelled);
        }
        one_a_map(object, o.payload())?;
        let (content, said) = copy_of(map, object, o.content(), by)?;
        match said {
            Said::FromFill => from_fill.push(raw),
            Said::Unjoined => unjoined.push(raw),
            Said::Nothing => {}
        }
        copies.push((order, raw, core.kind, node.id, content));
    }
    // In stacking order, so the copies stack as their originals do.
    copies.sort_by_key(|c| c.0);
    // Every id first, in that order, so a province copied with its realm can name the realm's copy.
    let allocated = copies.iter().map(|_| tx.allocate()).collect::<Result<Vec<_>, _>>()?;
    let mut new_ids = BTreeMap::new();
    for ((_, raw, ..), &new) in copies.iter().zip(&allocated) {
        new_ids.insert(id(*raw)?, new);
    }
    let mut cost = EditCost::new();
    let mut patches = Vec::with_capacity(copies.len());
    for ((_, _, core, layer, mut content), new) in copies.into_iter().zip(allocated) {
        if let Payload::Realm(realm) = &mut content.payload
            && let Some(parent) = realm.parent.and_then(|p| new_ids.get(&p))
        {
            realm.parent = Some(*parent);
        }
        let patch = Patch::ObjectInsert { core, layer: Some(layer), id: new, content };
        cost.add(&patch).check(limit)?;
        patches.push(patch);
    }
    let before = tx.map()?.clone();
    for patch in patches {
        tx.apply(patch)?;
    }
    crate::surface::paint::run_through(tx, &before, &new_ids.iter().map(|(&of, &new)| (new, Some(of))).collect(), &mut cost)?;
    let copied: Vec<u64> = p.ids.iter().filter_map(|&raw| new_ids.get(&id(raw).ok()?).map(|n| n.raw())).collect();
    let mut outcome = Outcome::value(json!({ "duplicated": p.ids, "copies": copied }));
    if !from_fill.is_empty() {
        let text = "The copies of fill symbols {ids} are placed by hand: deriving their fill again does not move or remove them.";
        outcome.notices.push(Message::new(text).with("ids", lit(id_list(&from_fill))));
    }
    if !unjoined.is_empty() {
        let text = "The copies of lines {ids} meet nothing at their ends: their joins and junctions were not copied.";
        outcome.notices.push(Message::new(text).with("ids", lit(id_list(&unjoined))));
    }
    Ok(outcome)
}

// A move discovers fill children and all participants at junctions. Serialize against edits of
// that snapshot, including insertions that could change the discovered set.
fn move_deps(_: &Value, _: Option<&Map>) -> ReadWriteSet {
    ReadWriteSet::edits(Keys::whole_map(), 0)
}

/// `wanted` with what goes with it where it is carried as a whole: a fill's symbols, and the junctions of its roads. Refused where a line
/// would leave another it is joined to.
pub(crate) fn travelling(map: &Map, mut wanted: BTreeSet<ObjectId>) -> Result<BTreeSet<ObjectId>, ToolError> {
    let fills: BTreeSet<_> = wanted.iter().copied().filter(|&id| matches!(map.object(id).map(|o| o.payload()), Some(Payload::FillArea(_)))).collect();
    let mut junctions = BTreeSet::new();
    for &id in &wanted {
        if let Some(Payload::Line(line)) = map.object(id).map(|o| o.payload()) {
            junctions.extend(line.junctions.iter().map(|j| j.node));
        }
        if matches!(map.object(id).map(|o| o.payload()), Some(Payload::Junction(_))) {
            junctions.insert(id);
        }
    }
    for object in map.objects().iter() {
        let other = object.id();
        if let Payload::Line(line) = object.payload() {
            for target in line.ends.iter().filter_map(LineEnd::object) {
                // A join to a painted region or a missing target is resolved geometrically by
                // derive, wherever either is; only another line must travel with this one.
                if matches!(map.object(target).map(|o| o.payload()), Some(Payload::Line(_))) && wanted.contains(&other) != wanted.contains(&target) {
                    return Err(ToolError::Failed(
                        Message::new("Object {id} is joined to {other}; select both or move a point.").with("id", raw_of(other)).with("other", raw_of(target)),
                    ));
                }
            }
        }
        match object.payload() {
            Payload::Instance { area: Some((fill, _)), .. } if fills.contains(fill) => {
                wanted.insert(other);
            }
            Payload::Line(line) if !wanted.contains(&other) => {
                if let Some(j) = line.junctions.iter().find(|j| junctions.contains(&j.node)) {
                    return Err(ToolError::Failed(
                        Message::new("Object {id} is joined to junction {junction}; select all its lines or move a point.")
                            .with("id", raw_of(other))
                            .with("junction", raw_of(j.node)),
                    ));
                }
            }
            _ => {}
        }
    }
    wanted.extend(junctions);
    Ok(wanted)
}

fn move_objects(tx: &mut Tx<'_>, _: &Authority, params: &Value) -> Result<Outcome, ToolError> {
    move_but(tx, params, &BTreeSet::new())
}

/// `object.move` with `params`, but for `stay`: of a fill the symbols among them stand where they are, and are the fill's still.
pub(crate) fn move_but(tx: &mut Tx<'_>, params: &Value, stay: &BTreeSet<ObjectId>) -> Result<Outcome, ToolError> {
    let p = parse_params::<Move>(params)?;
    let offset = p.by()?;
    let by = GridPoint::from_mu(Mu(offset[0]), Mu(offset[1])).map_err(|e| ToolError::from_explain(&e))?;
    let map = tx.map()?;
    let mut wanted = travelling(map, p.ids.iter().map(|&raw| id(raw)).collect::<Result<_, _>>()?)?;
    wanted.retain(|id| !stay.contains(id));
    let fills: BTreeSet<_> = wanted.iter().copied().filter(|&id| matches!(map.object(id).map(|o| o.payload()), Some(Payload::FillArea(_)))).collect();
    let raw: Vec<_> = wanted.iter().map(|id| id.raw()).collect();
    let found = places(map, &raw)?;
    let mut patches = Vec::new();
    let mut cost = EditCost::new();
    for (&id, &(_, core, node)) in &found {
        let o = unlocked(map, core, node, id, "Object {id} is locked. Unlock it to move it.")?;
        if tx.cancel().is_cancelled() {
            return Err(ToolError::Cancelled);
        }
        if let Payload::Painted { kind: PaintedKind::Region, painted } = o.payload() {
            if by != GridPoint::new(0, 0) {
                for corner in tx.painted_extent(painted).iter().flat_map(|e| [e.min(), e.max()]) {
                    moved(corner, by, map, id)?;
                }
                let patch = Patch::PaintedMove { id, before: fantasymapcraft_format::painted::fingerprint(painted), by: [by.x, by.y] };
                cost.add(&patch).check(tx.edit_limit())?;
                patches.push(patch);
            }
            continue;
        }
        let mut content = o.content().clone();
        match &mut content.payload {
            Payload::Instance { area, placement, .. } => {
                if placement.tombstone && !area.is_some_and(|(fill, _)| fills.contains(&fill)) {
                    tombstone(o, "Object {id} is a deleted fill symbol and cannot be moved on its own.")?;
                }
                translate_instance(map, id, &mut content.payload, by)?;
            }
            Payload::Line(line) => {
                line.steps = line.steps.iter().map(|&p| moved(p, by, map, id)).collect::<Result<_, _>>()?;
                *line = crate::line::checked(map, line.clone())?;
            }
            Payload::FillArea(fill) => {
                fill.shape = moved_region(&fill.shape, by, map, id)?;
                fill.settled = None;
            }
            Payload::Junction(j) => {
                j.at = moved(j.at, by, map, id)?;
            }
            Payload::Painted { .. } => return Err(not_copied(id, "Object {id} is a group of painted marks, which cannot be moved yet.")),
            Payload::Decoration(Decoration::Frame(_)) => return Err(not_copied(id, "Object {id} is the map's frame and cannot be moved.")),
            _ => {
                content.payload = copy_of(map, id, o.content(), by)?.0.payload;
            }
        }
        if by != GridPoint::new(0, 0) {
            let patch = Patch::ObjectReplace { id, content };
            cost.add(&patch).check(tx.edit_limit())?;
            patches.push(patch);
        }
    }
    let changed = !patches.is_empty();
    let before = tx.map()?.clone();
    for patch in patches {
        tx.apply(patch)?;
    }
    crate::surface::paint::run_through(tx, &before, &p.ids.iter().map(|&raw| id(raw).map(|id| (id, Some(id)))).collect::<Result<_, _>>()?, &mut cost)?;
    Ok(Outcome::value(json!({"moved": if changed { p.ids } else { Vec::new() }, "offset": offset, "changed": changed})))
}
