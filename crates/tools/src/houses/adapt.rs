//! When the houses follow (R6 C4, C7): the engine's [`Dependents`] for a town's rows and quarters, beside those for
//! fills ([`crate::scatter::adapt`]).
//!
//! **Due.** A town with rows or quarters, or with what they left, is worked out again when an edit changed,
//! added or took away a street, a quarter, an open area, water, or a symbol of the Buildings or Walls layers,
//! a house among them. It is laid out again only about what the edit changed ([`dirty`]: the old and new bounds of
//! each such object; `city::rederive_near`, `city::fill_near`), which gives what laying out the whole town gives, as
//! `city` leaves every house beyond its reach of the change as it was. It is laid out whole when the buildings are drawn
//! at other sizes, when a quarter changed (its style goes to whole stretches of street, as far as they run), when a wall
//! changed earlier in the step (its towers and gates moved where the edit cannot tell: each wall is the houses' upstream), when discovery ran out of work, and when the town is not *settled*
//! (`MapSettings::houses_settled`): a step that left the houses as they were (the Buildings layer locked, the work's budget,
//! a failure, a cancel) clears that mark, as does a map stored before it, so the next plan lays out the whole town and sets it
//! again, as does one that let a house go (an ordinary building now, in the way of the houses about it) or in which a lock
//! held a house it laid out, kept, changed or let go (lifting it may change no object, so no edit would lay that one out again). The mark keeps the
//! farthest a building's drawing reached when it was set, so a building deleted or drawn smaller since still grows the ground
//! laid out again by as far as it reached. A size or a look that changed how large the buildings
//! are drawn makes it due too. A street or a quarter deleted takes its houses with it, but for those changed by
//! hand. Houses come before fills, so a fill that is due in the same step sees them. The report's counts are the whole
//! town's; its `in_the_way` names only what stands in the way about the edit (all of it when laid out whole).
//!
//! **What cannot be done is said, never half done.** When the houses cannot be worked out, or the
//! Buildings layer is locked, they stay as they were and the outcome says why; the next edit that
//! makes them due tries again, laying out the whole town. Nothing is switched off. A town with a kind that wants its pack, and a wall
//! whose tower or gate does, wait for it (`dependents::Waits`): said once, and again when the edit asked for houses (`town::asks`) or
//! changed the wall. A town that lacks something else (a building by hand without a drawing) is laid out about each edit as ever, and
//! whole once that is here (`MapSettings::houses_lacking`).
//!
//! **Step keys** ([`super::keys`]) are stored on a street when a quarter first lines it, in the same step. A locked
//! street is not changed, its keys neither: it takes keys for each plan alone, which stay the same while it is locked.
//! Once it is unlocked and edited, it stores keys of its own; houses along it are then matched to them as to a new step's,
//! by where they stand, so some may be laid anew: said when the houses come.
//!
//! **Joined water first**: rivers and roads whose joined water changed or went ([`crate::joins`]) are candidates of their own, before
//! anything that keeps off them.
//!
//! **Walls first** (R6 C5): each town wall is a candidate of its own ([`crate::walls::plan`]), visited before the
//! houses, so the houses planned after it keep off its towers, gates and body as they now stand.

use std::collections::BTreeSet;
use std::sync::Arc;

use fantasymapcraft_base::{Message, ObjectId};
use fantasymapcraft_doc::{CoreKind, LayerId, LineShape, Map, MapKind, Payload};
use fantasymapcraft_engine::ToolError;
use fantasymapcraft_engine::dependents::{Adapted, Candidate, Dependents, IdBlock, PlanAt, Planned, Reason, Waits, Work};
use fantasymapcraft_format::Patch;
use fantasymapcraft_geom::GridRect;
use serde_json::{Value, json};

use super::town::{Built, Done, home, left_behind, objects_of, plan, quarters, without};
use crate::joins;
use crate::line::lit;
use crate::walls::plan as walls;

/// What every host registers: the houses of rows and quarters, then the fills.
pub fn dependents() -> Arc<dyn Dependents> {
    Arc::new(Everything { fills: crate::scatter::adapt::dependents() })
}

#[derive(Debug)]
struct Everything {
    fills: Arc<dyn Dependents>,
}

const HOUSES: &[CoreKind] = &[CoreKind::CityBuildings];
const STREETS: &[CoreKind] = &[CoreKind::CityStreets];

fn is_fill(map: &Map, id: ObjectId) -> bool {
    matches!(map.object(id).map(|o| o.payload()), Some(Payload::FillArea(_)))
}

/// The streets of `map` with rows, and its quarters.
fn bearers(map: &Map) -> BTreeSet<ObjectId> {
    objects_of(map, STREETS)
        .map(|(id, _, _)| id)
        .filter(|&id| matches!(map.object(id).map(|o| o.payload()), Some(Payload::Line(l)) if l.houses.as_ref().is_some_and(|h| !h.rows.is_empty())))
        .chain(quarters(map).map(|q| q.0))
        .collect()
}

/// Whether what stands in rows and quarters depends on object `id` of `map`.
fn stands_by(map: &Map, id: ObjectId) -> bool {
    let core = || fantasymapcraft_engine::tx::core_of_object(map, id);
    match map.object(id).map(|o| o.payload()) {
        Some(Payload::Line(l)) => matches!(l.shape, LineShape::River { .. } | LineShape::Route { .. }),
        Some(Payload::Surface(_) | Payload::Quarter(_) | Payload::Wall(_)) => true,
        Some(Payload::Painted { .. }) => core() == Some(CoreKind::CityWater),
        Some(Payload::Instance { .. }) => matches!(core(), Some(CoreKind::CityBuildings | CoreKind::CityWalls)),
        _ => false,
    }
}

/// Whether the buildings of `a` and `b` are drawn at other sizes, with no object changed.
fn resized(a: &Map, b: &Map) -> bool {
    let sizes = |m: &Map| -> Vec<(LayerId, f64)> {
        let nodes = m.layers().iter().filter(|c| matches!(c.kind, CoreKind::CityBuildings | CoreKind::CityWalls)).flat_map(|c| &c.nodes);
        nodes.map(|n| (n.id, m.effective_scale(n.id, false))).collect()
    };
    a.look() != b.look() || sizes(a) != sizes(b)
}

impl Everything {
    /// The town, and the streets and quarters that went; nothing when its houses stand as they should.
    fn due(before: &Map, after: &Map, work: &mut Work) -> Vec<Candidate> {
        if after.kind() != MapKind::City {
            return Vec::new();
        }
        let (was, now) = (bearers(before), bearers(after));
        // One candidate for everything that is gone, with what an earlier edit could not clear.
        let gone = left_behind(after).map(|(_, street)| street).next();
        if was.is_empty() && now.is_empty() && gone.is_none() {
            return Vec::new();
        }
        let candidate = |id: ObjectId, locked: bool, overflow: bool| Candidate {
            id,
            direct: true,
            upstream: Vec::new(),
            cycle: None,
            locked,
            overflow,
            dirty: None,
            stale: false,
            later: false,
        };
        let objects = u64::try_from(after.objects().len()).unwrap_or(u64::MAX);
        let cost = before.objects().changed_cost(after.objects());
        let over = work.charge(objects.saturating_mul(2)).and_then(|()| work.charge(cost)).is_err();
        let mut scanned = 0;
        let mut changed = || before.objects().changed_ids_counting(after.objects(), &mut scanned);
        let mut changed = if over { Default::default() } else { changed() };
        let over = over || crate::joins::redrawn(after, &mut changed, |n| work.charge(u64::try_from(n).unwrap_or(u64::MAX))).is_err();
        if !over && !resized(before, after) && !changed.iter().any(|&id| stands_by(before, id) || stands_by(after, id)) {
            return Vec::new();
        }
        let locked = home(after).is_none_or(|l| after.layer(CoreKind::CityBuildings).is_none_or(|c| c.is_locked(l)));
        // About the edit only on a town settled before it; `town::plan` reads the mark again, as staged.
        let settled = before.settings().houses_settled.is_some();
        let near = if over || whole() || !settled { None } else { dirty(before, after, &changed) };
        // What is gone first, so what it leaves behind is there to keep off. Where neither may
        // change, one says so for both. A quarter drawn or changed speaks for the town: it says when nothing stands in it.
        // Any other object speaks for it, so an empty quarter is said only when it changed.
        let quarter = |id: &&ObjectId| matches!(after.object(**id).map(|o| o.payload()), Some(Payload::Quarter(_)));
        let drawn = changed.iter().find(quarter);
        // Never a wall: a wall's id is its own candidate, planned as the wall's.
        let other =
            now.iter().find(|id| !quarter(id)).or_else(|| changed.iter().find(|id| stands_by(after, **id) && !quarter(id) && !walls::owns(after, **id)));
        let street = || objects_of(after, STREETS).map(|(id, _, _)| id).next();
        let town = drawn.or(other).copied().or_else(street).or_else(|| now.first().copied());
        let each = if locked || over { [town.or(gone), None] } else { [gone, town] };
        // A wall planned before the houses whose towers or gates moved makes them laid out whole.
        let upstream: Vec<ObjectId> = walls::walls(after).map(|(id, _, _)| id).collect();
        let town_too =
            |c: Candidate| if Some(c.id) == town && !(locked || over) { Candidate { dirty: near.clone(), upstream: upstream.clone(), ..c } } else { c };
        // A lock is the plan's to say (`Everything::plan`), so that the step clears the town's mark (`Everything::freeze`).
        each.into_iter().flatten().map(|id| town_too(candidate(id, false, over))).collect()
    }
}

#[cfg(test)]
thread_local! {
    /// Lays every town out whole, as the plan that a plan near the edit is checked against.
    pub(crate) static WHOLE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// How many plans were made about an edit only, so a test can tell that it compared them.
    pub(crate) static NEAR: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[cfg(test)]
fn whole() -> bool {
    WHOLE.with(std::cell::Cell::get)
}

#[cfg(not(test))]
fn whole() -> bool {
    false
}

/// The work the bounds of what an edit changed may take, apart from the step's: past it the town is laid out whole, never
/// switched off for want of the step's work.
const DIRTY_WORK: u64 = fantasymapcraft_engine::dependents::WORK_ALLOWANCE / 8;

/// Where the edit of `before` into `after` changed what the town reads: the old and new bounds of each object of
/// `changed` that houses stand by (a street or a river at its width and bends, water, an open area, a wall, a building at
/// its anchor, which the plan grows by the largest drawing). `None` (laid out whole) when the buildings are drawn at other
/// sizes, when a quarter changed (it gives its style to whole stretches of street, which may run far past its ground: #867
/// review), or the bounds of one cannot be told or read within [`DIRTY_WORK`].
fn dirty(before: &Map, after: &Map, changed: &BTreeSet<ObjectId>) -> Option<Vec<GridRect>> {
    if resized(before, after) {
        return None;
    }
    let mut work = Work::new(DIRTY_WORK);
    let mut m = crate::scatter::adapt::Metered { work: &mut work, over: false };
    let mut out = Vec::new();
    for &id in changed {
        for map in [before, after] {
            let Some(o) = map.object(id).filter(|_| stands_by(map, id)) else { continue };
            let bounds = match o.payload() {
                Payload::Quarter(_) => return None,
                Payload::Wall(w) => w.body.bounds().or_else(|| GridRect::bounding(w.steps.iter().copied())),
                Payload::Instance { xform, .. } => Some(GridRect::new(xform.point(), xform.point())),
                _ => crate::scatter::local::bounds_of(map, id, &mut m).ok()?,
            };
            out.push(bounds?);
        }
    }
    Some(out)
}

/// Whether nothing of `quarter`'s own stands on `map` once `done` is carried out: no house, back building or tree. Those of a
/// street's own row on its ground are the street's.
fn bare(map: &Map, quarter: ObjectId, done: &Done) -> bool {
    let its = |c: &fantasymapcraft_doc::ObjectContent| matches!(&c.payload, Payload::Instance { area: Some((of, _)), placement, .. } if *of == quarter && !placement.tombstone);
    let mut changed = BTreeSet::new();
    for built in &done.patches {
        match built {
            Built::Insert(_, content) if its(content) => return false,
            Built::Replace(_, content) if its(content) => return false,
            Built::Replace(id, _) | Built::Remove(id) => {
                changed.insert(*id);
            }
            Built::Insert(..) => {}
        }
    }
    !objects_of(map, HOUSES).any(|(id, _, _)| !changed.contains(&id) && map.object(id).is_some_and(|o| its(o.content())))
}

/// `done` as the engine takes it, with new ids from `ids`. `bare`: that it leaves nothing of the quarter `town`'s own.
fn staged(town: ObjectId, done: Done, bare: bool, ids: IdBlock) -> Planned {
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
                Patch::ObjectInsert { core: CoreKind::CityBuildings, layer: Some(layer), id, content }
            }
        });
    }
    let empty = done.sizes.iter().any(|&(id, n)| id == town && (n == 0 || bare));
    patches.extend(done.settle.map(|settings| Patch::Settings { settings }));
    if patches.is_empty() && !empty {
        return Planned::Adapted(Adapted { patches, ids: 0, shape_changed: false, report: Value::Null, notices: Vec::new() });
    }
    let raw = |v: &[ObjectId]| v.iter().map(|i| i.raw()).collect::<Vec<_>>();
    let report = json!({
        "houses": town.raw(), "kept": done.kept, "updated": done.updated, "created": done.created, "removed": done.removed,
        "orphaned": raw(&done.orphaned), "in_the_way": raw(&done.in_the_way),
    });
    let mut notices = Vec::new();
    if !done.orphaned.is_empty() {
        notices.push(Message::plural(
            "{n} house or tree changed by hand has no place in its row or quarter any more: it stays where it stands, as an ordinary building or tree.",
            "{n} houses or trees changed by hand have no place in their row or quarter any more: they stay where they stand, as ordinary buildings and trees.",
            u64::try_from(done.orphaned.len()).unwrap_or(u64::MAX),
        ));
    }
    if empty {
        notices.push(Message::new(
            "This quarter has no houses of its own yet: they stand along streets without a row of houses, in the blocks that streets and walls enclose. They come as you draw streets.",
        ));
    }
    if done.passing > 0 {
        notices.push(Message::plural(
            "{n} street a quarter lines is locked, so it keeps no numbers for its steps: once it is unlocked and edited, some of its houses may be laid anew.",
            "{n} streets a quarter lines are locked, so they keep no numbers for their steps: once they are unlocked and edited, some of their houses may be laid anew.",
            u64::try_from(done.passing).unwrap_or(u64::MAX),
        ));
    }
    if done.undrawn > 0 {
        notices.push(Message::plural(
            "{n} street with houses is too thin to be drawn now, or its line cannot be: its houses went. Houses come back when it is drawn again.",
            "{n} streets with houses are too thin to be drawn now, or their lines cannot be: their houses went. Houses come back when they are drawn again.",
            u64::try_from(done.undrawn).unwrap_or(u64::MAX),
        ));
    }
    Planned::Adapted(Adapted { patches, ids: taken, shape_changed: false, report, notices })
}

impl Dependents for Everything {
    fn discover(&self, before: &Map, after: &Map, packs: &[Arc<fantasymapcraft_pack::Pack>], work: &mut Work) -> Result<Vec<Candidate>, ToolError> {
        // What meets water that changed first: the houses and the fills keep off it as it then runs.
        let joins = joins::due(before, after, work);
        let mut out = walls::due(before, after, work);
        out.extend(Self::due(before, after, work));
        let rivers: Vec<ObjectId> = joins.iter().map(|c| c.id).collect();
        if !rivers.is_empty() {
            // Due all the same, and now anywhere: no river upstream, for one may be the object that speaks for the town.
            out.iter_mut().for_each(|c| c.dirty = None);
        }
        let mut fills = self.fills.discover(before, after, packs, work)?;
        crate::scatter::adapt::follow_lines(after, &rivers, &mut fills);
        // Fills come after the walls and the houses, and keep off them as they then stand.
        if !out.is_empty() {
            crate::scatter::adapt::follow(after, &[CoreKind::CityBuildings, CoreKind::CityWalls], &mut fills);
        }
        out.extend(fills);
        out.splice(0..0, joins);
        Ok(out)
    }

    fn plan(&self, at: &PlanAt<'_>, c: &Candidate, ids: IdBlock, work: &mut Work) -> Planned {
        if joins::owns(c) {
            return joins::plan(at, c, work);
        }
        if is_fill(at.map, c.id) {
            return self.fills.plan(at, c, ids, work);
        }
        if walls::owns(at.map, c.id) {
            let parts = objects_of(at.map, &[CoreKind::CityWalls]).count();
            if work.charge(u64::try_from(at.map.objects().len().saturating_add(parts.saturating_mul(16))).unwrap_or(u64::MAX)).is_err() {
                return Planned::NotAdapted { reason: Reason::Budget, detail: None };
            }
            if at.map.object(c.id).is_none() {
                return walls::staged(c.id, walls::without(at.map, c.id), ids);
            }
            return match walls::plan(at.map, at.packs, c.id, at.cancel) {
                Ok(done) => walls::staged(c.id, done, ids),
                Err(ToolError::Cancelled) => Planned::NotAdapted { reason: Reason::Budget, detail: None },
                Err(e) => Planned::NotAdapted { reason: Reason::Failed, detail: Some(fantasymapcraft_base::Explain::message(&e)) },
            };
        }
        // Nothing stands on a locked layer as other than it is: said, and the town's mark cleared (`leave`).
        if home(at.map).is_none_or(|l| at.map.layer(CoreKind::CityBuildings).is_none_or(|c| c.is_locked(l))) {
            return Planned::NotAdapted { reason: Reason::Locked, detail: None };
        }
        // The walk over the map's objects, and the lots and houses `city` compares, by its own budget.
        let houses = objects_of(at.map, HOUSES).count();
        if work.charge(u64::try_from(at.map.objects().len().saturating_add(houses.saturating_mul(16))).unwrap_or(u64::MAX)).is_err() {
            return Planned::NotAdapted { reason: Reason::Budget, detail: None };
        }
        if at.map.object(c.id).is_none() {
            return staged(c.id, without(at.map), false, ids);
        }
        match plan(at.map, at.packs, at.cancel, c.dirty.as_deref()) {
            Ok(done) => {
                let quarter = matches!(at.map.object(c.id).map(|o| o.payload()), Some(Payload::Quarter(_)));
                let bare = quarter && bare(at.map, c.id, &done);
                staged(c.id, done, bare, ids)
            }
            Err(ToolError::Cancelled) => Planned::NotAdapted { reason: Reason::Budget, detail: None },
            Err(e) => Planned::NotAdapted { reason: Reason::Failed, detail: Some(fantasymapcraft_base::Explain::message(&e)) },
        }
    }

    fn due(&self, at: &PlanAt<'_>, c: &Candidate, work: &mut Work) -> bool {
        if joins::owns(c) {
            return joins::asked(at, c);
        }
        is_fill(at.map, c.id) && self.fills.due(at, c, work)
    }

    fn waits(&self, at: &PlanAt<'_>, c: &Candidate) -> Option<Waits> {
        if joins::owns(c) {
            return None;
        }
        if is_fill(at.map, c.id) {
            return self.fills.waits(at, c);
        }
        at.map.object(c.id)?;
        if walls::owns(at.map, c.id) {
            let changed = at.before.object(c.id).map(|o| o.content()) != at.map.object(c.id).map(|o| o.content());
            return walls::wanting(at.map, at.packs, c.id).map(|why| Waits { why, asked: changed });
        }
        // A lock is the plan's to say.
        if at.map.kind() != MapKind::City || home(at.map).is_none_or(|l| at.map.layer(CoreKind::CityBuildings).is_none_or(|c| c.is_locked(l))) {
            return None;
        }
        super::town::wanting(at.map, at.packs).map(|why| Waits { why, asked: super::town::asks(at.before, at.map) })
    }

    /// A fill is switched off or marked; the houses, left as they were, are no longer what laying out the town gives, so the next plan
    /// lays it out whole (`MapSettings::houses_settled` cleared); a wall is planned whole every time.
    fn leave(&self, map: &Map, id: ObjectId, reason: Reason) -> Result<Vec<Patch>, ToolError> {
        if is_fill(map, id) {
            return self.fills.leave(map, id, reason);
        }
        self.unsettle(map, id)
    }

    fn unsettle(&self, map: &Map, id: ObjectId) -> Result<Vec<Patch>, ToolError> {
        if is_fill(map, id) {
            return self.fills.unsettle(map, id);
        }
        if walls::owns(map, id) || map.settings().houses_settled.is_none() {
            return Ok(Vec::new());
        }
        Ok(vec![Patch::Settings { settings: super::town::marked(map, None) }])
    }

    fn not_adapted(&self, map: &Map, id: ObjectId, reason: Reason, detail: Option<&Message>) -> (Value, Message) {
        if is_fill(map, id) {
            return self.fills.not_adapted(map, id, reason, detail);
        }
        if walls::owns(map, id) {
            return walls::not_adapted(map, id, reason, detail);
        }
        let message = match (reason, detail) {
            _ if map.kind() != MapKind::City => {
                Message::new("Object {id} stayed as it was: following what it joins does not fit in one edit.").with("id", lit(id.raw().to_string()))
            }
            (Reason::Locked, _) => Message::new(
                "The Buildings layer is locked, so the houses along the streets stayed as they were. Unlock it, then change a street to bring them up to date.",
            ),
            (Reason::Pack, Some(d)) => Message::new(
                "The houses along the streets stay as they stand, and no new ones come: {reason} Once it is here, the next change of a street brings them up to date.",
            )
            .with("reason", lit(d.english())),
            (Reason::Failed, Some(d)) => Message::new("The houses along the streets stayed as they were: {reason}").with("reason", lit(d.english())),
            _ => Message::new("The houses along the streets stayed as they were: laying them again does not fit in one edit."),
        };
        let mut v = json!({ "houses": id.raw(), "reason": reason.id() });
        if let Some(d) = detail {
            v["message"] = json!(d.english());
        }
        (v, message)
    }

    fn binding(&self, map: &Map, packs: &[Arc<fantasymapcraft_pack::Pack>]) -> [u8; 32] {
        let fills = {
            let mut h = fantasymapcraft_base::blake3::Hasher::new();
            let none = h.finalize();
            joins::bind(map, &mut h);
            let (fills, joins) = (self.fills.binding(map, packs), h.finalize());
            if joins == none { fills } else { fantasymapcraft_base::blake3::Hasher::new().update(&fills).update(&joins).finalize() }
        };
        if map.kind() != MapKind::City || (bearers(map).is_empty() && walls::walls(map).next().is_none() && walls::left_behind(map).next().is_none()) {
            return fills;
        }
        // Houses stand by nearly all of a town.
        let mut h = fantasymapcraft_base::blake3::Hasher::new();
        h.update(&fills);
        h.update(&map.semantic_hash().0);
        crate::scatter::adapt::loaded(&mut h, packs);
        h.finalize()
    }
}
