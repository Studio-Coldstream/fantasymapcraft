//! A wall read as `city` takes it, and `city`'s plan for its towers and gates as patches (R6 C5).
//!
//! **What a wall reads**: its own steps, thickness and drawings, the streets of the Streets layer (their
//! lines as they are drawn), the water (water areas, rivers and painted water) and its towers and gates
//! as they stand, with what was done to them by hand. **What it writes**: its towers and gates, symbols of
//! its layer that name it and a slot ([`PartKey::slot`]), and its own body.
//!
//! **What was done by hand** is the placement's: pinned, deleted (a tombstone), moved, resized, another
//! drawing. Colours of its own count as another drawing, and a lock as a pin. One whose place is gone
//! stays where it stands as an ordinary symbol (one deleted by hand goes), as a house does.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use fantasymapcraft_base::{Message, Mu, ObjectId};
use fantasymapcraft_city::{CityBudget, GateStyle, PartKey, Rederived, Standing, Step, StepKey, Street, TowerStyle, Wall, rewall};
use fantasymapcraft_derive::CancelToken;
use fantasymapcraft_doc::{
    CoreKind, LayerId, LineShape, Map, ObjectContent, PaintedKind, Payload, PlacementOverrides, SurfaceKind, SymbolChoice, TownWall, Xform,
};
use fantasymapcraft_engine::ToolError;
use fantasymapcraft_engine::dependents::{Adapted, Candidate, IdBlock, Planned, Reason, Work};
use fantasymapcraft_format::Patch;
use fantasymapcraft_geom::{BooleanBudget, GridPoint, GridRect, MultiPolygon};
use fantasymapcraft_pack::Pack;
use serde_json::{Value, json};

use crate::houses::town::{Built, Drawer, by_hand, let_go, name_of, objects_of, wide};
use crate::line::{budget, failed, lit};

const WALLS: &[CoreKind] = &[CoreKind::CityWalls];
/// `city`'s numbers for the wall's own drawings; any other one a part shows is numbered after them.
const TOWER: u32 = 0;
const GATE: u32 = 1;

/// The walls of `map`, each with its layer.
pub(crate) fn walls(map: &Map) -> impl Iterator<Item = (ObjectId, LayerId, &TownWall)> {
    objects_of(map, WALLS).filter_map(|(id, layer, _)| match map.object(id).map(|o| o.payload()) {
        Some(Payload::Wall(w)) => Some((id, layer, w)),
        _ => None,
    })
}

/// The wall that symbol `id` is a tower or gate of, and which.
pub(crate) fn part_of(map: &Map, id: ObjectId) -> Option<(ObjectId, PartKey)> {
    let Some(Payload::Instance { area: Some((owner, slot)), .. }) = map.object(id).map(|o| o.payload()) else { return None };
    match map.object(*owner).map(|o| o.payload()) {
        Some(Payload::Wall(_)) => PartKey::from_slot(*slot).map(|k| (*owner, k)),
        _ => None,
    }
}

/// Whether `id` is a tower or gate of a wall.
pub fn is_part(map: &Map, id: ObjectId) -> bool {
    part_of(map, id).is_some()
}

/// The towers and gates whose wall the map no longer has, each with that wall's id.
pub(crate) fn left_behind(map: &Map) -> impl Iterator<Item = (ObjectId, ObjectId)> + '_ {
    objects_of(map, WALLS).filter_map(|(id, _, _)| match map.object(id).map(|o| o.payload()) {
        Some(Payload::Instance { area: Some((owner, slot)), .. }) if map.object(*owner).is_none() && PartKey::from_slot(*slot).is_some() => Some((id, *owner)),
        _ => None,
    })
}

/// Whether the towers and gates of walls depend on object `id` of `map`.
pub(crate) fn stands_by(map: &Map, id: ObjectId) -> bool {
    let core = || fantasymapcraft_engine::tx::core_of_object(map, id);
    match map.object(id).map(|o| o.payload()) {
        Some(Payload::Wall(_)) => true,
        Some(Payload::Line(l)) => matches!(l.shape, LineShape::River { .. } | LineShape::Route { .. }),
        Some(Payload::Surface(s)) => s.kind == SurfaceKind::Water,
        Some(Payload::Painted { .. }) => core() == Some(CoreKind::CityWater),
        Some(Payload::Instance { .. }) => core() == Some(CoreKind::CityWalls),
        _ => false,
    }
}

/// Whether all that changed of object `id` is the houses its street keeps (`houses.row`), which no wall reads:
/// such an edit leaves the wall alone, and does not say its problems again (#872). Those stay said by every edit
/// the wall reads.
fn only_houses(before: &Map, after: &Map, id: ObjectId) -> bool {
    let (Some(was), Some(now)) = (before.object(id), after.object(id)) else { return false };
    let (Payload::Line(a), Payload::Line(b)) = (was.payload(), now.payload()) else { return false };
    if a.houses == b.houses || fantasymapcraft_engine::tx::core_of_object(before, id) != fantasymapcraft_engine::tx::core_of_object(after, id) {
        return false;
    }
    let mut content = now.content().clone();
    if let Payload::Line(line) = &mut content.payload {
        line.houses.clone_from(&a.houses);
    }
    content == *was.content()
}

/// Whether towers and gates are drawn at other sizes, with no object changed.
fn resized(a: &Map, b: &Map) -> bool {
    let sizes = |m: &Map| -> Vec<(LayerId, f64)> {
        let nodes = m.layers().iter().filter(|c| c.kind == CoreKind::CityWalls).flat_map(|c| &c.nodes);
        nodes.map(|n| (n.id, m.effective_scale(n.id, false))).collect()
    };
    a.look() != b.look() || sizes(a) != sizes(b)
}

/// The walls an edit makes due, and those gone with towers or gates left: each its own candidate.
pub(crate) fn due(before: &Map, after: &Map, work: &mut Work) -> Vec<Candidate> {
    if after.kind() != fantasymapcraft_doc::MapKind::City {
        return Vec::new();
    }
    let now: Vec<ObjectId> = walls(after).map(|(id, _, _)| id).collect();
    let gone: BTreeSet<ObjectId> = left_behind(after).map(|(_, wall)| wall).collect();
    if now.is_empty() && gone.is_empty() {
        return Vec::new();
    }
    let objects = u64::try_from(after.objects().len()).unwrap_or(u64::MAX);
    let cost = before.objects().changed_cost(after.objects());
    let over = work.charge(objects.saturating_mul(2)).and_then(|()| work.charge(cost)).is_err();
    let mut scanned = 0;
    let changed = if over { Default::default() } else { before.objects().changed_ids_counting(after.objects(), &mut scanned) };
    let read = |id: ObjectId| (stands_by(before, id) || stands_by(after, id)) && !only_houses(before, after, id);
    if !over && !resized(before, after) && !changed.iter().any(|&id| read(id)) {
        return Vec::new();
    }
    let candidate = |id: ObjectId, locked: bool| Candidate {
        id,
        direct: true,
        upstream: Vec::new(),
        cycle: None,
        locked,
        overflow: over,
        dirty: None,
        stale: false,
        later: false,
    };
    let parts_locked = |wall: ObjectId| {
        let parts: BTreeSet<ObjectId> = left_behind(after).filter(|(_, w)| *w == wall).map(|(p, _)| p).collect();
        !crate::scatter::locked_among(after, &parts).is_empty()
    };
    let mut out: Vec<Candidate> = gone.into_iter().map(|wall| candidate(wall, parts_locked(wall))).collect();
    for id in now {
        let locked = !crate::scatter::locked_among(after, &[id].into()).is_empty();
        out.push(candidate(id, locked));
    }
    out
}

/// Whether candidate `id` on `map` is a wall's: a wall, or one gone that left towers or gates.
pub(crate) fn owns(map: &Map, id: ObjectId) -> bool {
    match map.object(id).map(|o| o.payload()) {
        Some(Payload::Wall(_)) => true,
        Some(_) => false,
        None => left_behind(map).any(|(_, wall)| wall == id),
    }
}

/// What a plan did, for its report.
#[derive(Debug, Default)]
pub(crate) struct Done {
    pub patches: Vec<Built>,
    pub created: usize,
    pub updated: usize,
    pub kept: usize,
    pub removed: usize,
    pub orphaned: Vec<ObjectId>,
    pub in_the_way: Vec<ObjectId>,
    pub held: Vec<ObjectId>,
    pub shut: usize,
    pub narrow: usize,
    /// The streets a wall or tower stands in.
    pub over: BTreeSet<ObjectId>,
    /// Whether the towers stand farther apart than the wall asks, as they are too large for it.
    pub spread: bool,
    /// The layer new towers and gates go into.
    pub layer: Option<LayerId>,
}

/// The streets of `map` as `city` takes them: each step keyed by its place in the street, which a wall does
/// not read. A street that is not drawn is left out.
/// Every 64 objects read, whether to stop: a curved street or a river is laid out to be read.
const CANCEL_EVERY: usize = 64;

fn streets(map: &Map, cancel: &CancelToken) -> Result<Vec<Street>, ToolError> {
    let mut out = Vec::new();
    for (i, (id, _, _)) in objects_of(map, &[CoreKind::CityStreets]).enumerate() {
        if i % CANCEL_EVERY == 0 && cancel.is_cancelled() {
            return Err(ToolError::Cancelled);
        }
        let Some(Payload::Line(line)) = map.object(id).map(|o| o.payload()) else { continue };
        let LineShape::Route { style, .. } = &line.shape else { continue };
        if wide(style) <= 0.0 {
            continue;
        }
        let drawn = if fantasymapcraft_derive::build::route_smooth(line) {
            let Ok(spans) = fantasymapcraft_lines::route_spans(&line.steps, true, &map.meta().limits, &budget()) else { continue };
            fantasymapcraft_city::Line::Curved(spans)
        } else {
            fantasymapcraft_city::Line::Straight
        };
        let steps = line.steps.iter().zip(1u32..).map(|(&at, key)| Step { key: StepKey(key), at }).collect();
        out.push(Street { id, steps, width: Mu(wide(style)), line: drawn });
    }
    Ok(out)
}

/// The water of `map`: water areas, rivers as they are drawn and painted water.
fn water(map: &Map, cancel: &CancelToken) -> Result<Vec<MultiPolygon>, ToolError> {
    let mut out = Vec::new();
    for (i, (id, _, core)) in objects_of(map, &[CoreKind::CityGround, CoreKind::CityWater, CoreKind::CityStreets]).enumerate() {
        if i % CANCEL_EVERY == 0 && cancel.is_cancelled() {
            return Err(ToolError::Cancelled);
        }
        match map.object(id).map(|o| o.payload()) {
            Some(Payload::Surface(s)) if s.kind == SurfaceKind::Water => out.push(s.area.clone()),
            Some(Payload::Line(l)) if matches!(l.shape, LineShape::River { .. }) => out.extend(crate::line::band_within(map, l, &budget()).ok()),
            Some(Payload::Painted { kind: PaintedKind::Region, painted }) if core == CoreKind::CityWater => out.push(painted.outline.to_region()),
            _ => {}
        }
    }
    Ok(out)
}

/// The drawings by `city`'s number for them: the wall's tower and gate, then any other a part shows.
struct Kinds {
    choices: Vec<SymbolChoice>,
}

impl Kinds {
    fn of(&mut self, choice: &SymbolChoice) -> u32 {
        let at = self.choices.iter().position(|c| c == choice).unwrap_or_else(|| {
            self.choices.push(choice.clone());
            self.choices.len() - 1
        });
        u32::try_from(at).unwrap_or(u32::MAX)
    }

    fn get(&self, kind: u32) -> Option<&SymbolChoice> {
        usize::try_from(kind).ok().and_then(|k| self.choices.get(k))
    }
}

/// What stands in for the footprint of a part no pack draws any more: a point of ground.
fn speck() -> GridRect {
    GridRect::new(GridPoint::new(-512, -512), GridPoint::new(512, 512))
}

/// The ground of the gate `choice` shows in `layer`, even about its way ([`Gateway::even`](crate::houses::town::Gateway::even)); `None` when no
/// pack draws it.
fn gate_ground(drawer: &mut Drawer<'_>, choice: &SymbolChoice, layer: LayerId) -> Result<Option<GridRect>, ToolError> {
    let Some((_, footprint)) = drawer.drawing(choice, layer)? else { return Ok(None) };
    Ok(Some(drawer.gateway(choice, layer)?.map_or(footprint, |g| g.even(footprint))))
}

/// Why wall `id` of `map` waits: its tower or its gate is not drawn for want of its pack.
pub(crate) fn wanting(map: &Map, packs: &[Arc<Pack>], id: ObjectId) -> Option<Message> {
    let Some(Payload::Wall(wall)) = map.object(id).map(|o| o.payload()) else { return None };
    [&wall.tower, &wall.gate].into_iter().find_map(|c| crate::wanting::waits(map, packs, c))
}

/// The plan that brings the towers, gates and body of wall `id` on `map` to what its line, the streets and the water
/// are now.
pub(crate) fn plan(map: &Map, packs: &[Arc<Pack>], id: ObjectId, cancel: &CancelToken) -> Result<Done, ToolError> {
    let Some((_, layer, wall)) = walls(map).find(|w| w.0 == id) else { return Ok(Done::default()) };
    let mut drawer = Drawer::new(map, packs);
    let missing = |c: &SymbolChoice| ToolError::Failed(Message::new("No loaded package draws {symbol}.").with("symbol", lit(name_of(c))));
    let tower = drawer.drawing(&wall.tower, layer)?.ok_or_else(|| missing(&wall.tower))?.1;
    let gate = gate_ground(&mut drawer, &wall.gate, layer)?.ok_or_else(|| missing(&wall.gate))?;
    let gate_width = (gate.max().x - gate.min().x) as f64 / fantasymapcraft_base::QUANTA_PER_MU as f64;
    // A drawing with no way through shows one a third of its width.
    let opening = drawer.gateway(&wall.gate, layer)?.map_or(gate_width / 3.0, |g| g.opening()).min(gate_width);
    let longer = (tower.max().x - tower.min().x).max(tower.max().y - tower.min().y) as f64 / fantasymapcraft_base::QUANTA_PER_MU as f64;
    // Towers stand at least two of their lengths apart, however close the wall asks for them.
    let spacing = wall.spacing_mu.max(2.0 * longer * (1.0 + 1e-9));
    let mut done = Done { spread: spacing > wall.spacing_mu, layer: Some(layer), ..Done::default() };
    let steps = wall.steps.iter().zip(&wall.keys).map(|(&at, &key)| Step { key: StepKey(key), at }).collect();
    let city = Wall {
        steps,
        closed: wall.closed,
        width: Mu(wall.width_mu),
        towers: TowerStyle { kind: TOWER, footprint: tower, spacing: Mu(spacing) },
        gates: GateStyle { kind: GATE, footprint: gate, opening: Mu(opening) },
    };
    if cancel.is_cancelled() {
        return Err(ToolError::Cancelled);
    }

    // What stands of it, with what was done by hand.
    let mut kinds = Kinds { choices: vec![wall.tower.clone(), wall.gate.clone()] };
    let mut standing = Vec::new();
    let mine: Vec<(ObjectId, PartKey)> = objects_of(map, WALLS).filter_map(|(o, _, _)| part_of(map, o).filter(|p| p.0 == id).map(|p| (o, p.1))).collect();
    let locked = crate::scatter::locked_among(map, &mine.iter().map(|m| m.0).collect());
    for &(o, key) in &mine {
        let Some(object) = map.object(o) else { continue };
        let Payload::Instance { choice, xform, placement, .. } = object.payload() else { continue };
        let footprint = match key {
            PartKey::Gate { .. } => gate_ground(&mut drawer, choice, layer)?,
            _ => drawer.drawing(choice, layer)?.map(|d| d.1),
        }
        .unwrap_or_else(speck);
        let mut hand = *placement;
        hand.pinned |= locked.contains(&o);
        hand.variant |= !object.content().style.is_empty();
        standing.push(Standing { id: o, key, kind: kinds.of(choice), footprint, xform: *xform, by_hand: hand });
    }

    let (limits, city_budget) = (&map.meta().limits, CityBudget::default());
    let (streets, water) = (streets(map, cancel)?, water(map, cancel)?);
    let plan = rewall(&city, &streets, &water, &standing, limits, &city_budget).map_err(|e| failed(&e))?;
    if cancel.is_cancelled() {
        return Err(ToolError::Cancelled);
    }
    done.shut = plan.shut.len();
    done.narrow = plan.narrow.len();
    done.over = plan.over.iter().map(|(street, _)| *street).collect();
    let rings: Vec<&[GridPoint]> = plan.body.iter().map(|(_, r)| r.points()).collect();
    let body = MultiPolygon::from_loops(&rings, limits, &BooleanBudget::default()).map_err(|e| failed(&e))?;
    if body != wall.body
        && let Some(old) = map.object(id).map(|o| o.content())
    {
        let payload = Payload::Wall(TownWall { body, ..wall.clone() });
        done.patches.push(Built::Replace(id, ObjectContent { payload, ..old.clone() }));
    }
    carry(map, id, plan.parts, &standing, &kinds, &locked, &mut done)?;
    Ok(done)
}

/// `plan` as changes to the symbols of `map`, each a part of `wall`.
fn carry(
    map: &Map,
    wall: ObjectId,
    plan: Rederived<PartKey>,
    standing: &[Standing<PartKey>],
    kinds: &Kinds,
    locked: &BTreeSet<ObjectId>,
    done: &mut Done,
) -> Result<(), ToolError> {
    let unknown = || ToolError::Failed(Message::new("A tower or gate of the wall has no drawing."));
    let updated: BTreeMap<ObjectId, _> = plan.update.iter().map(|(id, h)| (*id, h)).collect();
    for s in standing.iter().filter(|s| !locked.contains(&s.id)) {
        let now = updated.get(&s.id).copied();
        if now.is_none() && plan.keep.binary_search(&s.id).is_err() {
            continue;
        }
        let Some(old) = map.object(s.id).map(|o| o.content()) else { continue };
        let Payload::Instance { choice, xform, placement, .. } = &old.payload else { continue };
        let key = now.map_or(s.key, |h| h.key);
        let shown = now.and_then(|h| kinds.get(h.kind)).unwrap_or(choice);
        let payload = Payload::Instance {
            choice: shown.clone(),
            xform: now.map_or(*xform, |h| Xform { flip: xform.flip, ..h.xform }),
            area: Some((wall, key.slot())),
            placement: *placement,
        };
        let name = if shown == choice { old.name.clone() } else { name_of(shown).to_owned() };
        let new = ObjectContent { name, payload, ..old.clone() };
        if now.is_some() {
            done.updated += 1;
        } else {
            done.kept += 1;
        }
        if new != *old {
            done.patches.push(Built::Replace(s.id, new));
        }
    }
    for id in plan.orphaned.into_iter().filter(|id| !locked.contains(id)) {
        let built = let_go(map, id);
        if matches!(built, Some(Built::Replace(..))) {
            done.orphaned.push(id);
        }
        done.patches.extend(built);
    }
    done.removed += plan.remove.len();
    done.patches.extend(plan.remove.into_iter().map(Built::Remove));
    done.created += plan.create.len();
    let layer = done.layer.ok_or_else(unknown)?;
    for part in plan.create {
        let choice = kinds.get(part.kind).ok_or_else(unknown)?;
        let payload =
            Payload::Instance { choice: choice.clone(), xform: part.xform, area: Some((wall, part.key.slot())), placement: PlacementOverrides::default() };
        done.patches.push(Built::Insert(layer, ObjectContent::new(name_of(choice), payload)));
    }
    done.in_the_way.extend(plan.in_the_way);
    done.held.extend(plan.held);
    Ok(())
}

/// What stands of wall `id` that the map no longer has: what was changed by hand stays as ordinary symbols,
/// locked ones as they are, and the others go with it.
pub(crate) fn without(map: &Map, id: ObjectId) -> Done {
    let mut done = Done::default();
    let ids: BTreeSet<ObjectId> = left_behind(map).filter(|(_, w)| *w == id).map(|(p, _)| p).collect();
    let locked = crate::scatter::locked_among(map, &ids);
    for p in ids.into_iter().filter(|p| !locked.contains(p)) {
        let Some(o) = map.object(p) else { continue };
        let Payload::Instance { placement, .. } = o.payload() else { continue };
        let built = if by_hand(placement) || !o.content().style.is_empty() { let_go(map, p) } else { Some(Built::Remove(p)) };
        if matches!(built, Some(Built::Replace(..))) {
            done.orphaned.push(p);
        } else {
            done.removed += 1;
        }
        done.patches.extend(built);
    }
    done
}

/// `done` as the engine takes it, with new ids from `ids`.
pub(crate) fn staged(wall: ObjectId, done: Done, ids: IdBlock) -> Planned {
    if u64::try_from(done.created).unwrap_or(u64::MAX) > ids.remaining() {
        return Planned::NotAdapted { reason: Reason::Ids, detail: None };
    }
    let mut taken = 0;
    let mut patches = Vec::with_capacity(done.patches.len());
    for built in done.patches {
        patches.push(match built {
            Built::Replace(id, content) => Patch::ObjectReplace { id, content },
            Built::Remove(id) => Patch::ObjectRemove { id },
            Built::Insert(layer, content) => {
                let Some(id) = ids.id(taken) else { return Planned::NotAdapted { reason: Reason::Ids, detail: None } };
                taken += 1;
                Patch::ObjectInsert { core: CoreKind::CityWalls, layer: Some(layer), id, content }
            }
        });
    }
    let n = |v: usize| u64::try_from(v).unwrap_or(u64::MAX);
    let mut notices = Vec::new();
    if !done.orphaned.is_empty() {
        notices.push(Message::plural(
            "{n} tower or gate changed by hand has no place on its wall any more: it stays where it stands, as an ordinary symbol.",
            "{n} towers or gates changed by hand have no place on their wall any more: they stay where they stand, as ordinary symbols.",
            n(done.orphaned.len()),
        ));
    }
    if done.shut > 0 {
        notices.push(Message::plural(
            "{n} street crosses the wall where no gate fits beside another: it has no gate.",
            "{n} streets cross the wall where no gate fits beside another: they have no gate.",
            n(done.shut),
        ));
    }
    if done.narrow > 0 {
        notices.push(Message::plural(
            "{n} gate is too narrow for its street, which meets the wall at a slant or runs along it.",
            "{n} gates are too narrow for their streets, which meet the wall at a slant or run along it.",
            n(done.narrow),
        ));
    }
    if !done.over.is_empty() {
        notices.push(Message::plural(
            "The wall or a tower stands in {n} street: where it ends at the wall or runs close along it, or by a gate deleted, moved or too narrow. A street carried through the wall gets a gate.",
            "The wall or a tower stands in {n} streets: where they end at the wall or run close along it, or by gates deleted, moved or too narrow. A street carried through the wall gets a gate.",
            n(done.over.len()),
        ));
    }
    if done.spread {
        notices.push(Message::new("The towers are too large to stand as close as the wall asks: they stand two of their lengths apart."));
    }
    let raw = |v: &[ObjectId]| v.iter().map(|i| i.raw()).collect::<Vec<_>>();
    let quiet = patches.is_empty() && notices.is_empty();
    let report = if quiet {
        Value::Null
    } else {
        json!({
            "wall": wall.raw(), "kept": done.kept, "updated": done.updated, "created": done.created, "removed": done.removed,
            "orphaned": raw(&done.orphaned), "in_the_way": raw(&done.in_the_way), "held": raw(&done.held),
            "shut": done.shut, "narrow": done.narrow, "over": done.over.iter().map(|i| i.raw()).collect::<Vec<_>>(),
        })
    };
    // Its towers and gates are what the houses keep off: any of them changed lays the houses out whole.
    let shape_changed = !patches.is_empty();
    Planned::Adapted(Adapted { patches, ids: taken, shape_changed, report, notices })
}

/// What the outcome lists, and the user is told, of wall `id` not brought up to date.
pub(crate) fn not_adapted(map: &Map, id: ObjectId, reason: Reason, detail: Option<&Message>) -> (Value, Message) {
    let message = match (reason, detail) {
        (Reason::Locked, _) if map.object(id).is_some_and(|o| o.locked()) => {
            Message::new("The wall is locked, so its towers and gates stayed as they were. Unlock it, then change it or a street to bring them up to date.")
        }
        (Reason::Locked, _) => Message::new(
            "The wall's layer is locked, so its towers and gates stayed as they were. Unlock the layer, then change the wall or a street to bring them up to date.",
        ),
        (Reason::Pack, Some(d)) => Message::new(
            "The wall's towers and gates stay as they stand: {reason} Once it is here, the next change of the wall or a street brings them up to date.",
        )
        .with("reason", lit(d.english())),
        (Reason::Failed, Some(d)) => Message::new("The wall's towers and gates stayed as they were: {reason}").with("reason", lit(d.english())),
        _ => Message::new("The wall's towers and gates stayed as they were: laying them again does not fit in one edit."),
    };
    let mut v = json!({ "wall": id.raw(), "reason": reason.id() });
    if let Some(d) = detail {
        v["message"] = json!(d.english());
    }
    (v, message)
}
