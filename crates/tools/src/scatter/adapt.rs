//! Adaptive fills (R5 AD1a, D109, D110, D117): the engine's [`Dependents`] for fill areas. A fill
//! that adapts (`doc::FillArea::adapts`) is derived again in the same transaction and undo
//! step as an edit that changed what it reads: an object of a source it keeps to or off (by
//! object, layer or core layer, with what is added to them later), the object its area was made
//! from, and, kept on land, the land and water regions. The engine runs it once, as the edit
//! commits ([`fantasymapcraft_engine::dependents`]); this module says what is due and plans it.
//!
//! **In a window where proved, else whole** (R5 AD1c). A plan is what SC4's `scatter.rederive`
//! of the whole fill gives on the map as it is then, pins and tombstones kept. When the fill is
//! due only for what it reads, it is worked out in a window ([`plan_local`],
//! `scatter::rederive_within`) around where the edit changed that ([`super::local`]: a painted
//! region by its chunks, anything else, a route included, whole), its sources read for the
//! window only; it falls back to the whole fill when the window cannot be closed. A window equals
//! the whole fill only on a fill that is what deriving it whole gives (*settled*), so every edit
//! keeps it so: hand edits of an adapting fill's instances (moves, swaps, pins, deletions and their
//! release) are causes too, and re-arrange their neighbourhood at once, in their own undo step.
//! What a lock leaves as it was is not settled, until "re-arrange now" (D117 (2)).
//!
//! **Due.** A fill is due when the objects it reads differ between the committed map and the map
//! with the edit (by content, or by membership: an object moved into or out of a layer it reads),
//! when the edit changed its instances by hand, or when a fill it reads changed its shape earlier
//! in the step (then derived whole). A change to the fill itself is not a cause: the commands that
//! change a fill's settings or links derive it themselves. Visibility and opacity are not read.
//!
//! **Order, cycles, depth.** A fill reads another when one of its sources holds it. The graph of
//! adapting fills (switched-off fills never re-derive, so they carry no change and are not in it)
//! is built on the map with the edit, from the membership before and after it; it is visited in
//! topological order, ties by the least id. A cycle whose members all have areas of their own
//! cannot carry a change (#224, [`fixed`]): it adapts, its members in id order. The members of any
//! other cycle and every fill that reads one are switched off together when any of them is due
//! (`cycle`), and a fill more than four edges from the edit is switched off (`depth`).
//!
//! **Locks** (D54, D117 (2)). A locked fill (itself, its layer, a group it is in or its core
//! layer) is left as it is and named; the edit goes ahead. An instance in a locked layer, or
//! locked itself, is held: kept bit for bit, an obstacle like a pin.
//!
//! **A drawing that is not here.** A fill whose mix has a symbol no loaded pack draws, and another could (`crate::wanting`), waits: it stays as it stands, goes on
//! adapting, is no longer settled, and the user is told once (`Reason::Pack`). The first edit it is due in once the pack is
//! here derives it whole. One that keeps off a symbol without a drawing is arranged as if that were not there, and derived
//! whole by the next edit near it once it has one (`super::settled_against`).

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use fantasymapcraft_base::units::QUANTA_PER_MU;
use fantasymapcraft_base::{Message, ObjectId};
use fantasymapcraft_doc::{FillArea, Map, ObjectContent, Payload, PlacementOverrides, SourceRef, SourceRole, WallPlan, Xform};
use fantasymapcraft_engine::ToolError;
use fantasymapcraft_engine::dependents::{Adapted, Candidate, Dependents, IdBlock, PlanAt, Planned, Reason, Waits, Work};
use fantasymapcraft_format::Patch;
use fantasymapcraft_geom::{GridPoint, GridRect};
use fantasymapcraft_scatter::ScatterBudget;
use serde_json::{Value, json};

use super::local;
use super::sources::{Cause, Free, Members, Meter, Seen, members};
use super::stands;
use super::{Again, Locks, UpdateScatter, again_patches, budget, compute_again, digest, encode, locked_among, resolve_again_indexed, standing};
use crate::line::lit;
use crate::object::region_contains;

/// The engine's dependents for fill areas: what [`crate::registry`] registers.
pub fn dependents() -> Arc<dyn Dependents> {
    Arc::new(Fills)
}

/// Fill areas that adapt (see the [module](self) docs).
#[derive(Debug)]
struct Fills;

fn over() -> ToolError {
    ToolError::Failed(Message::new("Re-arranging this fill would take more work than this edit has left."))
}

/// The step's one work allowance, as source reads charge it ([`Meter`]): `over` once it ran out.
pub(crate) struct Metered<'a> {
    pub(crate) work: &'a mut Work,
    pub(crate) over: bool,
}

impl Meter for Metered<'_> {
    fn charge(&mut self, units: usize) -> Result<(), ToolError> {
        if self.over || self.work.charge(count(units)).is_err() {
            self.over = true;
            return Err(over());
        }
        Ok(())
    }

    fn remaining(&self) -> usize {
        if self.over { 0 } else { usize::try_from(self.work.remaining()).unwrap_or(usize::MAX) }
    }

    fn exhaust(&mut self) -> ToolError {
        self.over = true;
        over()
    }
}

/// Whether a fill that read `old` before the edit and `new` after it is due: what any source
/// holds changed, compared by role and source, so an object moved from what it stays on to what
/// it keeps off makes it due though the same objects are read; or one of them changed.
fn due(old: &Members, new: &Members, changed: &BTreeSet<ObjectId>) -> bool {
    old != new || new.all().iter().chain(&old.all()).any(|o| changed.contains(o))
}

fn count(n: usize) -> u64 {
    u64::try_from(n).unwrap_or(u64::MAX)
}

/// Whether `map` or what `patches` put on it has a fill that adapts: without one there is none an edit re-arranges.
pub(crate) fn any(map: &Map, patches: &[Patch]) -> bool {
    let adapts = |p: &Payload| matches!(p, Payload::FillArea(f) if f.adapts);
    patches.iter().any(|p| matches!(p, Patch::ObjectInsert { content, .. } if adapts(&content.payload))) || map.objects().iter().any(|o| adapts(o.payload()))
}

/// The adapting fills of `map`, by id.
fn adapting(map: &Map) -> BTreeMap<ObjectId, &FillArea> {
    map.objects()
        .iter()
        .filter_map(|o| match o.payload() {
            Payload::FillArea(f) if f.adapts => Some((o.id(), f)),
            _ => None,
        })
        .collect()
}

// A rigidly translated fill already carries its placements. Do not scatter it again on
// the world-anchored lattice in the same transaction. The next source edit may adapt it.
fn translated_fills(
    before: &Map,
    after: &Map,
    fills: &BTreeMap<ObjectId, &FillArea>,
    changed: &BTreeSet<ObjectId>,
    meter: &mut dyn Meter,
) -> Result<BTreeSet<ObjectId>, ToolError> {
    let mut offsets = BTreeMap::new();
    for (&id, area) in fills {
        if !changed.contains(&id) {
            continue;
        }
        let Some(Payload::FillArea(old)) = before.object(id).map(|o| o.payload()) else { continue };
        let (Some(a), Some(b)) = (old.shape.rings().next(), area.shape.rings().next()) else { continue };
        let (Some(a), Some(b)) = (a.points().first(), b.points().first()) else { continue };
        let (dx, dy) = (b.x - a.x, b.y - a.y);
        if dx == 0 && dy == 0 {
            continue;
        }
        let mut old_rings = old.shape.rings();
        let mut new_rings = area.shape.rings();
        let translated = loop {
            match (old_rings.next(), new_rings.next()) {
                (None, None) => break true,
                (Some(a), Some(b)) => {
                    meter.charge(a.points().len().saturating_add(b.points().len()))?;
                    if a.points().len() != b.points().len() || !a.points().iter().zip(b.points()).all(|(p, q)| q.x - p.x == dx && q.y - p.y == dy) {
                        break false;
                    }
                }
                _ => break false,
            }
        };
        if translated {
            offsets.insert(id, (dx, dy));
        }
    }
    if offsets.is_empty() {
        return Ok(BTreeSet::new());
    }
    meter.charge(before.objects().len())?;
    for object in before.objects().iter() {
        let Payload::Instance { area: Some((fill, slot)), xform, .. } = object.payload() else { continue };
        let Some(&(dx, dy)) = offsets.get(fill) else { continue };
        let moved = matches!(after.object(object.id()).map(|o| o.payload()),
            Some(Payload::Instance { xform: to, area: Some((new_fill, new_slot)), .. })
                if new_fill == fill && new_slot == slot && to.x - xform.x == dx && to.y - xform.y == dy);
        if !moved {
            offsets.remove(fill);
        }
    }
    Ok(offsets.into_keys().collect())
}

/// What fill `id` (`area` as it is after the edit) reads on `map`, its scans charged to `meter`; `seen` is what was
/// looked at of that map.
fn reads(map: &Map, id: ObjectId, area: &FillArea, seen: &mut Seen, meter: &mut dyn Meter) -> Result<Members, ToolError> {
    members(map, area.keep_on_land, &area.sources, Some(id), seen, meter)
}

/// Whether the thing `id`, which an edit changed, takes the ground it took: a road given other bridges or colours, a symbol painted, anything
/// renamed. Asked before the rivers that others are drawn by are looked up (`joins::redrawn`).
fn stands_the_same(before: &Map, after: &Map, id: ObjectId) -> bool {
    match (before.object(id).map(|o| o.payload()), after.object(id).map(|o| o.payload())) {
        (Some(Payload::Line(a)), Some(Payload::Line(b))) => a == b || crate::line::same_band(a, b),
        (Some(a @ (Payload::Instance { .. } | Payload::Label(_))), Some(b)) => a == b,
        _ => false,
    }
}

/// Which dirty bounds discovery gives, for tests to compare them.
#[cfg(test)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Bounds {
    /// A painted region by its chunks.
    Local,
    /// Each changed shape's whole old and new bounds.
    Whole,
    /// None: every plan derives the whole fill (AD1a).
    None,
}

#[cfg(test)]
thread_local! {
    pub(crate) static BOUNDS: std::cell::Cell<Bounds> = const { std::cell::Cell::new(Bounds::Local) };
}

/// Whether discovery gives any bounds.
#[cfg(test)]
fn windowed() -> bool {
    BOUNDS.with(std::cell::Cell::get) != Bounds::None
}

#[cfg(not(test))]
fn windowed() -> bool {
    true
}

fn overridden(p: &PlacementOverrides) -> bool {
    p.any()
}

/// The instances of adapting fills `fills` that the edit changed by hand (D110 (1)): added,
/// changed or removed with an override (a tombstone too), or their overrides changed, or added
/// or removed outright when the edit did not write their fill; by fill, where (their old and new
/// places, and their slots' cells). Every derivation writes its fill, and changes none of the
/// others but the overrides `scatter.release` clears, so a fill an edit derived is not made due
/// by it, but for those. Hand edits re-arrange their neighbourhood at once (R5 AD1c): a fill stays what
/// deriving it whole gives, which a window needs.
fn by_hand(before: &Map, after: &Map, changed: &BTreeSet<ObjectId>, fills: &BTreeMap<ObjectId, &FillArea>) -> BTreeMap<ObjectId, Vec<GridRect>> {
    let mut out: BTreeMap<ObjectId, Vec<GridRect>> = BTreeMap::new();
    let of = |map: &Map, id: ObjectId| match map.object(id).map(|o| o.payload()) {
        // Colours move nothing.
        Some(Payload::Instance { area: Some((f, slot)), xform, placement, .. }) => {
            Some((*f, *slot, *xform, PlacementOverrides { coloured: false, ..*placement }))
        }
        _ => None,
    };
    for &id in changed {
        let (b, a) = (of(before, id), of(after, id));
        // An instance added or removed outright, without an override, by anything but a derivation
        // of its fill (which writes the fill itself): a paste, a duplicate, a raw removal.
        let outright = |f: &ObjectId| !changed.contains(f);
        let cause = match (b, a) {
            (Some((fb, _, _, pb)), Some((fa, _, _, pa))) => fb != fa || pb != pa || overridden(&pa),
            (Some((fb, _, _, pb)), None) => overridden(&pb) || outright(&fb),
            (None, Some((fa, _, _, pa))) => overridden(&pa) || outright(&fa),
            (None, None) => false,
        };
        if !cause {
            continue;
        }
        for (f, slot, x, _) in b.into_iter().chain(a) {
            let Some(area) = fills.get(&f) else { continue };
            let Ok((_, _, _, _, layer)) = super::fill_of(after, f.raw()) else { continue };
            let s = fantasymapcraft_base::canon::to_grid(area.spacing_mu * after.effective_scale(layer, false) * QUANTA_PER_MU as f64).unwrap_or(1).max(1);
            let (cx, cy) = (i64::from(slot.cell[0]), i64::from(slot.cell[1]));
            let cell = GridRect::new(
                fantasymapcraft_geom::GridPoint::new(cx.saturating_mul(s), cy.saturating_mul(s)),
                fantasymapcraft_geom::GridPoint::new(cx.saturating_add(1).saturating_mul(s) - 1, cy.saturating_add(1).saturating_mul(s) - 1),
            );
            out.entry(f).or_default().extend([GridRect::new(x.point(), x.point()), cell]);
        }
    }
    out
}

/// The settled fills among `fills` (`FillArea::settled`) that the edit unlocked, or whose
/// instances it unlocked: what a lock kept as it was (a fill left as it was, an instance held) may
/// not be what deriving the fill whole now gives (R5 AD1c). Unlocking re-arranges nothing (D117
/// (2)); the fill only stops being settled, so its next adapting edit derives it whole. Read only
/// when something was unlocked; the walks are charged.
fn unlocked(before: &Map, after: &Map, changed: &BTreeSet<ObjectId>, fills: &BTreeMap<ObjectId, &FillArea>, m: &mut Metered<'_>) -> BTreeSet<ObjectId> {
    // Something was unlocked, or left a lock: an object's own lock cleared, or a locked node
    // unlocked, taken away or holding other objects than it did.
    let object = changed.iter().any(|&o| before.object(o).is_some_and(|x| x.locked()) && !after.object(o).is_some_and(|x| x.locked()));
    let node = || {
        before.layers().iter().any(|c| {
            let now = after.layer(c.kind);
            c.nodes.iter().filter(|n| c.is_locked(n.id)).any(|n| match now.and_then(|a| a.node(n.id).map(|m| (a, m))) {
                Some((a, m)) => !a.is_locked(n.id) || m.objects() != n.objects(),
                None => true,
            })
        })
    };
    let settled: BTreeSet<ObjectId> = fills.iter().filter(|(_, a)| a.settled.is_some()).map(|(&id, _)| id).collect();
    if settled.is_empty() || !(object || node()) || m.charge(after.objects().len().saturating_mul(3)).is_err() {
        return BTreeSet::new();
    }
    let mut of: BTreeMap<ObjectId, ObjectId> = BTreeMap::new();
    for o in after.objects().iter() {
        if let Payload::Instance { area: Some((f, _)), .. } = o.payload()
            && settled.contains(f)
        {
            of.insert(o.id(), *f);
        }
    }
    let ids: BTreeSet<ObjectId> = settled.iter().chain(of.keys()).copied().collect();
    let (was, now) = (locked_among(before, &ids), locked_among(after, &ids));
    was.difference(&now).filter_map(|o| if settled.contains(o) { Some(*o) } else { of.get(o).copied() }).collect()
}

/// Where the edit changed what a fill reads, `old` before it and `new` after it (R5 AD1c; the
/// bounds and why each holds: [`super::local`]); `None` when its area changed (derived whole).
fn dirty_of(
    (before, after): (&Map, &Map),
    old: &Members,
    new: &Members,
    changed: &BTreeSet<ObjectId>,
    (near, rooms, by_outline): (Option<GridRect>, super::sources::Rooms, bool),
    within: &Reached,
    m: &mut Metered<'_>,
) -> Result<Option<Vec<GridRect>>, ToolError> {
    if old.area != new.area || new.area.is_some_and(|a| changed.contains(&a)) {
        return Ok(None);
    }
    // A road, or water, kept off is swept by how far the fill's symbols are drawn, which only its plan knows
    // (`plan_local` grows the bounds by it while the fill keeps off one). When the last
    // it kept off is gone, that plan grows nothing, and the old one's swept strip would stay
    // empty: the fill is derived whole instead (#894's review). One whose symbols keep off by their outlines grows them always.
    let swept = |map: &Map, x: &Members| {
        let off = x.sources.iter().filter(|(s, _)| s.role == SourceRole::Avoid).flat_map(|(_, v)| v);
        off.chain(&x.water).any(|&o| rooms.sweeps(map, o))
    };
    if !by_outline && swept(before, old) && !swept(after, new) {
        return Ok(None);
    }
    let mut out = Vec::new();
    let bound = |x: &Members| -> Vec<ObjectId> { x.sources.iter().filter(|(s, _)| s.role == SourceRole::Bound).flat_map(|(_, v)| v.iter().copied()).collect() };
    let (old_bound, new_bound) = (bound(old), bound(new));
    let union = !old_bound.is_empty()
        || !new_bound.is_empty()
        || old.sources.iter().any(|(s, _)| s.role == SourceRole::Bound)
        || old.land.len() > 1
        || new.land.len() > 1;
    let moved = |a: &[ObjectId], b: &[ObjectId]| a != b || a.iter().chain(b).any(|o| changed.contains(o));
    if union {
        // A union or a cut rounds where edges cross, anywhere along them: every member, old and new.
        if moved(&old.land, &new.land) || moved(&old_bound, &new_bound) {
            for &o in old.land.iter().chain(&old_bound) {
                out.extend(local::bounds_of(before, o, m)?);
            }
            for &o in new.land.iter().chain(&new_bound) {
                out.extend(local::bounds_of(after, o, m)?);
            }
        }
    } else {
        each((before, after), &old.land, &new.land, changed, (near, Default::default()), m, &mut out)?;
    }
    each((before, after), &old.water, &new.water, changed, (near, rooms), m, &mut out)?;
    if old.open != new.open || new.open.iter().any(|o| changed.contains(o)) {
        out.extend(super::open::changed((before, &old.open), (after, &new.open), near, m)?);
    }
    for ((source, was), (_, now)) in old.sources.iter().zip(&new.sources) {
        if source.role == SourceRole::Avoid {
            let changed: BTreeSet<ObjectId> = was.iter().chain(now).filter(|o| changed.contains(o) || was.contains(o) != now.contains(o)).copied().collect();
            let kept = |ids: &[ObjectId], far: &BTreeSet<ObjectId>| ids.iter().filter(|o| !far.contains(o)).copied().collect::<Vec<_>>();
            m.charge(changed.len())?;
            let mut far = BTreeSet::new();
            for &o in &changed {
                if within.passes((before, was.contains(&o)), (after, now.contains(&o)), o, m)? {
                    far.insert(o);
                }
            }
            each((before, after), &kept(was, &far), &kept(now, &far), &changed, (near, rooms), m, &mut out)?;
        }
    }
    Ok(Some(within.kept(out, m)?))
}

/// How far the symbols of a fill come from its area: what changes farther off changes none of them, whatever hangs on what in the fill, as
/// each asks only whether something is in its own way.
struct Reached {
    /// The edges of the area by the rows of `side` quanta from its top that they come into, the rows' bounds and what they are.
    bounds: Option<GridRect>,
    side: i64,
    rows: Vec<Vec<(GridPoint, GridPoint)>>,
    /// From what is kept off to where an anchor is kept off by it, `[left, up, right, down]`; `None` where the drawings that tell are not here:
    /// everything counts.
    by: Option<[i64; 4]>,
}

/// How many edges looked at are one unit of work, as `stands` counts what it walks.
const LOOKED: usize = 8;
/// The most rows of [`Reached`].
const ROWS: i64 = 1024;

#[cfg(test)]
thread_local! {
    /// What [`Reached`] looked at, an edge, an entry, a row or a stretch each time, for a test to hold against what was charged.
    static VISITED: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// One look of [`Reached`]'s.
fn visited() {
    #[cfg(test)]
    VISITED.with(|v| v.set(v.get() + 1));
}

impl Reached {
    fn of(map: &Map, packs: &[Arc<fantasymapcraft_pack::Pack>], id: ObjectId, area: &FillArea, m: &mut Metered<'_>) -> Result<Reached, ToolError> {
        let by = || {
            let layer = crate::object::locate(map, id).ok()?.1.id;
            Some(super::footprints(map, layer, packs, &area.mix).ok()?.reach(area))
        };
        Reached::by(&area.shape, by(), m)
    }

    /// Of the area `shape` and symbols that reach as far as `by`. Every walk over its edges is charged before it is made, and every entry of a
    /// row before it is laid there; what is not is a look at the length of each ring.
    fn by(shape: &fantasymapcraft_geom::MultiPolygon, by: Option<[i64; 4]>, m: &mut Metered<'_>) -> Result<Reached, ToolError> {
        let edges = || shape.rings().flat_map(fantasymapcraft_geom::Ring::edges).inspect(|_| visited());
        let count: usize = shape.rings().map(|r| r.points().len()).sum();
        // For their bounds, for how tall they are, and for how many rows each comes into.
        m.charge(count.saturating_mul(3).div_ceil(LOOKED))?;
        let Some(b) = GridRect::bounding(edges().map(|(a, _)| a)) else { return Ok(Reached { bounds: None, side: 1, rows: Vec::new(), by }) };
        let high = b.max().y.saturating_sub(b.min().y).max(1);
        // As many rows as leave each edge in about two of them, however tall they are.
        let tall: i128 = edges().map(|(a, b)| i128::from((a.y - b.y).abs())).sum();
        let most = i128::from(high) * i128::try_from(count).unwrap_or(i128::MAX) / tall.max(1);
        let side = high / i64::try_from(most).unwrap_or(ROWS).clamp(1, ROWS) + 1;
        let row = |y: i64| usize::try_from((y - b.min().y) / side).unwrap_or(0);
        let across = |(p, q): (GridPoint, GridPoint)| (row(p.y.min(q.y)), row(p.y.max(q.y)));
        let entries = edges().map(across).fold(0usize, |n, (from, to)| n.saturating_add(to - from + 1));
        m.charge(count.saturating_add(entries).div_ceil(LOOKED))?;
        let mut rows = vec![Vec::new(); row(b.max().y) + 1];
        for edge in edges() {
            let (from, to) = across(edge);
            for r in rows.iter_mut().take(to + 1).skip(from) {
                visited();
                r.push(edge);
            }
        }
        Ok(Reached { bounds: Some(b), side, rows, by })
    }

    /// Whether anything in `r` can be in the way of a symbol of the fill: the rows and then the edges looked at are charged before they are.
    fn meets(&self, r: GridRect, m: &mut Metered<'_>) -> Result<bool, ToolError> {
        let (Some([left, up, right, down]), Some(b)) = (self.by, self.bounds) else { return Ok(self.by.is_none()) };
        let (lo, hi) = (r.min(), r.max());
        let r = GridRect::new(
            GridPoint::new(lo.x.saturating_sub(left), lo.y.saturating_sub(up)),
            GridPoint::new(hi.x.saturating_add(right), hi.y.saturating_add(down)),
        );
        if !b.intersects(&r) {
            return Ok(false);
        }
        let row = |y: i64| usize::try_from((y.clamp(b.min().y, b.max().y) - b.min().y) / self.side).unwrap_or(0);
        let (first, last) = (row(r.min().y), row(r.max().y));
        let rows = self.rows.get(first..=last).unwrap_or(&[]);
        m.charge(rows.len().div_ceil(LOOKED))?;
        m.charge(rows.iter().inspect(|_| visited()).map(Vec::len).sum::<usize>().div_ceil(LOOKED))?;
        // An edge through it is in one of its rows. What tells whether the area lies all round it is in the first, and there is none of that
        // where it begins above them all, so one walk over that row answers both.
        let Some((top, below)) = rows.split_first() else { return Ok(false) };
        let through = |&(a, b): &(GridPoint, GridPoint)| crate::interact::select::crosses(a, b, r);
        Ok(crate::interact::select::lies_round(top.iter().copied().inspect(|_| visited()), r) || below.iter().flatten().inspect(|_| visited()).any(through))
    }

    /// Whether the road `o`, which an edit changed, took away or brought, went by the fill before it and goes by it now, on each map where it
    /// is kept off: by its stretches, as the box about all of a road across the map is over half of it.
    fn passes(&self, (before, was): (&Map, bool), (after, is): (&Map, bool), o: ObjectId, m: &mut Metered<'_>) -> Result<bool, ToolError> {
        let mut by = |map: &Map| {
            let Some(Payload::Line(l)) = map.object(o).map(|x| x.payload()) else { return Ok(false) };
            m.charge(l.steps.len().div_ceil(LOOKED))?;
            let Some(boxes) = local::stretch_boxes(l) else { return Ok(false) };
            for b in boxes {
                visited();
                if self.meets(b, m)? {
                    return Ok(false);
                }
            }
            Ok(true)
        };
        Ok((was || is) && (!was || by(before)?) && (!is || by(after)?))
    }

    /// Those of `rects` that can be in the way of a symbol of the fill.
    fn kept(&self, rects: Vec<GridRect>, m: &mut Metered<'_>) -> Result<Vec<GridRect>, ToolError> {
        m.charge(rects.len().div_ceil(LOOKED))?;
        let mut out = Vec::with_capacity(rects.len());
        for r in rects {
            visited();
            if self.meets(r, m)? {
                out.push(r);
            }
        }
        Ok(out)
    }
}

/// The dirty bounds of one set of shapes kept to or off, each alone: what joined it (its new
/// bounds), what left (its old), and what changed in it. A Battle map's walls by those near `near`
/// ([`walls_changed`]).
fn each(
    (before, after): (&Map, &Map),
    was: &[ObjectId],
    now: &[ObjectId],
    changed: &BTreeSet<ObjectId>,
    (near, rooms): (Option<GridRect>, super::sources::Rooms),
    m: &mut Metered<'_>,
    out: &mut Vec<GridRect>,
) -> Result<(), ToolError> {
    let all: BTreeSet<ObjectId> = was.iter().chain(now).copied().collect();
    for o in all {
        if changed.contains(&o) {
            let (old, new) = (wall_plan(before, o).filter(|_| was.contains(&o)), wall_plan(after, o).filter(|_| now.contains(&o)));
            if old.is_some() || new.is_some() {
                out.extend(walls_changed(old, new, near, m)?);
                continue;
            }
        }
        match (was.contains(&o), now.contains(&o)) {
            (true, true) if changed.contains(&o) => out.extend(changed_bounds((before, after), o, rooms.sweeps(after, o), m)?),
            (true, true) => {}
            (true, false) => out.extend(local::bounds_of(before, o, m)?),
            (false, _) => out.extend(local::bounds_of(after, o, m)?),
        }
    }
    Ok(())
}

/// The user layer each of `fills` is in, from one walk of the map's layers.
fn layers_of(map: &Map, fills: &BTreeMap<ObjectId, &FillArea>) -> BTreeMap<ObjectId, fantasymapcraft_doc::LayerId> {
    let nodes = map.layers().iter().flat_map(|c| &c.nodes);
    nodes.flat_map(|n| n.objects().iter().filter(|o| fills.contains_key(o)).map(|&o| (o, n.id))).collect()
}

fn wall_plan(map: &Map, id: ObjectId) -> Option<&WallPlan> {
    match map.object(id).map(|o| o.payload()) {
        Some(Payload::WallPlan(p)) => Some(p),
        _ => None,
    }
}

/// Where the walls and doorways near `near` changed between two plans: nowhere when they are the same ones, whatever
/// changed elsewhere; else the bounds of all of them, old and new, since their union rounds where they cross.
fn walls_changed(old: Option<&WallPlan>, new: Option<&WallPlan>, near: Option<GridRect>, m: &mut Metered<'_>) -> Result<Option<GridRect>, ToolError> {
    let mut pieces = |p: Option<&WallPlan>| p.map_or(Ok(Vec::new()), |p| super::sources::wall_pieces(p, near, m));
    let (old, new) = (pieces(old)?, pieces(new)?);
    if old == new {
        return Ok(None);
    }
    let corners = old.iter().chain(&new).filter_map(|p| p.bounds()).flat_map(|b| [b.min(), b.max()]);
    Ok(GridRect::bounding(corners))
}

/// Where object `o`, read alone, changed between `before` and `after`: a painted region by its
/// chunks, anything else whole (old and new). A route is whole by design: its band is one boolean
/// of all its pieces, and how far that boolean's rounding carries a change is not bounded
/// ([`super::local`]); a lake `swept` by how far the symbols are drawn is one too.
fn changed_bounds((before, after): (&Map, &Map), o: ObjectId, swept: bool, m: &mut Metered<'_>) -> Result<Vec<GridRect>, ToolError> {
    use fantasymapcraft_doc::PaintedKind;
    let (b, a) = (before.object(o).map(|x| x.payload()), after.object(o).map(|x| x.payload()));
    #[cfg(test)]
    let (b, a) = if BOUNDS.with(std::cell::Cell::get) == Bounds::Whole { (None, None) } else { (b, a) };
    if !swept
        && let (Some(Payload::Painted { kind: PaintedKind::Region, painted: p0 }), Some(Payload::Painted { kind: PaintedKind::Region, painted: p1 })) = (b, a)
    {
        let mut work = 0u64;
        let got = local::painted(&p0.outline, &p1.outline, &mut work);
        m.charge(usize::try_from(work).unwrap_or(usize::MAX))?;
        if let Some(rects) = got {
            return Ok(rects);
        }
    }
    Ok(local::bounds_of(before, o, m)?.into_iter().chain(local::bounds_of(after, o, m)?).collect())
}

impl Dependents for Fills {
    /// What is due (see the [module](self) docs). Every scan is charged to `work` before it is
    /// made; when it runs out, the fills not yet read are left as they stand and marked (`overflow`), never
    /// passed over in silence and never refusing the edit for that alone (D117 (3)).
    fn discover(&self, before: &Map, after: &Map, packs: &[Arc<fantasymapcraft_pack::Pack>], work: &mut Work) -> Result<Vec<Candidate>, ToolError> {
        let mut m = Metered { work, over: false };
        // The scans that find the fills and their locks, and the changed objects, are charged
        // before they are made: each walk of the objects at their number, and the changed scan at
        // its exact cost, worked out first (its chunk-pair comparisons, then the entries of the
        // chunks the edit unshared, `ObjectStore::changed_cost`), so it follows the edit, not the
        // map. When even that is past the allowance, the fills are still found (the one walk made
        // without its charge, the least the conservative answer needs) and every one is
        // left for another time.
        let objects = after.objects().len();
        let changed_cost = before.objects().changed_cost(after.objects());
        let first = m.charge(objects.saturating_mul(2)).and_then(|()| m.charge(usize::try_from(changed_cost).unwrap_or(usize::MAX)));
        let fills = adapting(after);
        if fills.is_empty() {
            return Ok(Vec::new());
        }
        let locked = locked_among(after, &fills.keys().copied().collect());
        let overflowed = |ids: &mut dyn Iterator<Item = ObjectId>| -> Vec<Candidate> {
            ids.map(|id| Candidate {
                id,
                direct: false,
                upstream: Vec::new(),
                cycle: None,
                locked: locked.contains(&id),
                overflow: true,
                dirty: None,
                stale: false,
                later: false,
            })
            .collect()
        };
        if first.is_err() {
            return Ok(overflowed(&mut fills.keys().copied()));
        }
        let mut scanned = 0u64;
        let mut changed = before.objects().changed_ids_counting(after.objects(), &mut scanned);
        let hand = by_hand(before, after, &changed, &fills);
        let translated = translated_fills(before, after, &fills, &changed, &mut m)?;
        let stale = unlocked(before, after, &changed, &fills, &mut m);
        changed.retain(|&o| !stands_the_same(before, after, o));
        // Past the allowance the fills are left unread below.
        let _ = crate::joins::redrawn(after, &mut changed, |n| m.charge(n));
        let layers = if after.kind() == fantasymapcraft_doc::MapKind::Battle && m.charge(objects).is_ok() { layers_of(after, &fills) } else { BTreeMap::new() };
        let mut seen = [Seen::default(), Seen::default()];
        let mut standing = Standing::default();
        let mut later = BTreeSet::new();
        let mut direct = BTreeMap::new();
        let mut dirty: BTreeMap<ObjectId, Option<Vec<GridRect>>> = BTreeMap::new();
        let mut up: BTreeMap<ObjectId, Vec<ObjectId>> = BTreeMap::new();
        let mut unread = Vec::new();
        for (&id, area) in &fills {
            if m.over {
                unread.push(id);
                continue;
            }
            let (Ok(new), Ok(old)) = (reads(after, id, area, &mut seen[0], &mut m), reads(before, id, area, &mut seen[1], &mut m)) else {
                unread.push(id);
                continue;
            };
            // A fill the edit made derived itself.
            let made = before.object(id).is_none();
            let near = hand.get(&id);
            let read_changed = due(&old, &new, &changed);
            let is_due = !made && !translated.contains(&id) && (read_changed || near.is_some());
            direct.insert(id, is_due);
            if is_due {
                let rects = if read_changed {
                    let near = layers.get(&id).and_then(|&l| super::sources::near_of(after, l, area));
                    let dirty = Reached::of(after, packs, id, area, &mut m).and_then(|within| {
                        dirty_of((before, after), &old, &new, &changed, (near, super::sources::Rooms::of(area), super::by_outline(area)), &within, &mut m)
                    });
                    match dirty {
                        Ok(r) => r,
                        Err(_) if m.over => {
                            unread.push(id);
                            continue;
                        }
                        Err(_) => None,
                    }
                } else {
                    Some(Vec::new())
                };
                let rects = rects.map(|mut r| {
                    r.extend(near.into_iter().flatten().copied());
                    r
                });
                let rects = rects.filter(|_| windowed());
                // Nothing its symbols come to changed: it stands as it is, also when an earlier edit left it to be arranged another
                // time (not settled).
                if rects.as_ref().is_some_and(Vec::is_empty) && near.is_none() {
                    direct.insert(id, false);
                }
                dirty.insert(id, rects);
            } else {
                // Planned all the same when symbols it keeps off moved (`Candidate::later`): there alone, which the plan finds.
                dirty.insert(id, windowed().then(Vec::new));
            }
            if !made && !translated.contains(&id) {
                match standing.changed((before, after), area, &changed, &mut m) {
                    Ok(true) => _ = later.insert(id),
                    Ok(false) => {}
                    Err(_) => {
                        unread.push(id);
                        continue;
                    }
                }
            }
            // An explicit rigid move keeps its placements even if a neighbour adapts in
            // this transaction. Other fills still see the moved geometry as a source edit.
            let upstream = if translated.contains(&id) {
                Vec::new()
            } else {
                new.all().union(&old.all()).copied().filter(|o| *o != id && fills.contains_key(o)).collect()
            };
            up.insert(id, upstream);
        }
        // The graph: its nodes and edges, charged before it is ordered.
        let edges: usize = up.values().map(Vec::len).sum();
        if m.charge(up.len().saturating_add(edges)).is_err() {
            return Ok(overflowed(&mut fills.keys().copied()));
        }
        // What reads an unread fill may be due through it: the graph treats it as read, and the
        // unread one is left as it stands, so its shape stays as it is.
        up.values_mut().for_each(|u| u.retain(|o| !unread.contains(o)));
        let mut out = Vec::with_capacity(fills.len());
        for (group, ids) in order(&up, &fixed(&fills)) {
            for id in ids {
                out.push(Candidate {
                    id,
                    direct: direct.get(&id).copied().unwrap_or(false),
                    upstream: up.get(&id).cloned().unwrap_or_default(),
                    cycle: group,
                    locked: locked.contains(&id),
                    overflow: false,
                    dirty: dirty.get(&id).cloned().flatten(),
                    stale: stale.contains(&id),
                    later: later.contains(&id),
                });
            }
        }
        out.extend(overflowed(&mut unread.into_iter()));
        Ok(out)
    }

    fn plan(&self, at: &PlanAt<'_>, c: &Candidate, ids: IdBlock, work: &mut Work) -> Planned {
        let mut m = Metered { work, over: false };
        match plan(at, c, ids, &mut m) {
            Ok(p) => p,
            Err(_) if m.over => Planned::NotAdapted { reason: Reason::Budget, detail: None },
            Err(ToolError::Cancelled) => Planned::NotAdapted { reason: Reason::Budget, detail: None },
            Err(e) => Planned::NotAdapted { reason: Reason::Failed, detail: Some(fantasymapcraft_base::Explain::message(&e)) },
        }
    }

    /// Whether a symbol it keeps off came, went or changed near it, as the map now is.
    fn due(&self, at: &PlanAt<'_>, c: &Candidate, work: &mut Work) -> bool {
        // What cannot be told is the plan's to say: it fails as this did.
        !matches!(stood(at, c.id, &mut Metered { work, over: false }), Ok(moved) if moved.is_empty())
    }

    /// What its mix has that no loaded pack draws, and another could.
    fn waits(&self, at: &PlanAt<'_>, c: &Candidate) -> Option<Waits> {
        let Some(Payload::FillArea(area)) = at.map.object(c.id).map(|o| o.payload()) else { return None };
        let why = area.mix.iter().find_map(|m| crate::wanting::waits(at.map, at.packs, &m.symbol))?;
        Some(Waits { why, asked: false })
    }

    /// What there was no room for goes on adapting, no longer settled: the next edit near it, or `scatter.rederive`, derives it whole.
    fn leave(&self, map: &Map, id: ObjectId, reason: Reason) -> Result<Vec<Patch>, ToolError> {
        if matches!(reason, Reason::Budget | Reason::Ids) {
            return self.unsettle(map, id);
        }
        let o = map.object(id).ok_or_else(|| crate::symbol::not_found(id.raw()))?;
        let Payload::FillArea(area) = o.payload() else { return Ok(Vec::new()) };
        let content = ObjectContent { payload: Payload::FillArea(FillArea { adapts: false, ..area.clone() }), ..o.content().clone() };
        Ok(vec![Patch::ObjectReplace { id, content }])
    }

    /// An unlock alone, or a drawing it lacks: no longer settled, nothing moves (D117 (2)), so its next adapting edit
    /// derives it whole.
    fn unsettle(&self, map: &Map, id: ObjectId) -> Result<Vec<Patch>, ToolError> {
        let o = map.object(id).ok_or_else(|| crate::symbol::not_found(id.raw()))?;
        let Payload::FillArea(area) = o.payload() else { return Ok(Vec::new()) };
        if !area.adapts || area.settled.is_none() {
            return Ok(Vec::new());
        }
        let content = ObjectContent { payload: Payload::FillArea(FillArea { settled: None, ..area.clone() }), ..o.content().clone() };
        Ok(vec![Patch::ObjectReplace { id, content }])
    }

    fn not_adapted(&self, _: &Map, id: ObjectId, reason: Reason, detail: Option<&Message>) -> (Value, Message) {
        let fill = lit(id.raw().to_string());
        let message = match reason {
            Reason::Locked => {
                Message::new("Fill {fill} is locked, so it was left as it was. Unlock it and derive it again (scatter.rederive) to re-arrange it.")
                    .with("fill", fill)
            }
            Reason::Cycle => Message::new(
                "Fill {fill} was switched off: it keeps to or off fills that, in turn, keep to or off it, and one of them takes its area from another object, which could move what the others keep off while they re-arrange.",
            )
            .with("fill", fill),
            Reason::Depth => Message::new("Fill {fill} was switched off: it follows a chain of more than 4 fills from this edit.").with("fill", fill),
            Reason::Ids | Reason::Budget => Message::new(
                "Fill {fill} was left as it stands: re-arranging it does not fit in this edit. Re-arrange it on its own (scatter.rederive); until then the next edit near it tries again.",
            )
            .with("fill", fill),
            Reason::Failed => match detail {
                Some(d) => Message::new("Fill {fill} was switched off: {reason}").with("fill", fill).with("reason", lit(d.english())),
                None => Message::new("Fill {fill} was switched off: it could not be re-arranged.").with("fill", fill),
            },
            // Of no fill by name: one message for all that lack the same drawing, told once.
            Reason::Pack => Message::new(
                "Areas filled with symbols that are not here stay as they stand: {reason} Once they are here, the areas are arranged again at the next change near them.",
            )
            .with("reason", lit(detail.map(Message::english).unwrap_or_default())),
        };
        let mut v = json!({ "fill": id.raw(), "reason": reason.id() });
        if let Some(d) = detail {
            v["message"] = json!(d.english());
        }
        (v, message)
    }

    fn binding(&self, map: &Map, packs: &[Arc<fantasymapcraft_pack::Pack>]) -> [u8; 32] {
        binding(map, packs)
    }
}

/// Which sources' symbols (`super::stands`) the edit may have changed, each source looked at once for all the fills that name it.
#[derive(Default)]
struct Standing {
    sources: BTreeMap<SourceRef, bool>,
    /// The places and names of the map ([`stands::Off::places`]).
    places: Option<bool>,
}

impl Standing {
    /// Whether the edit changed a symbol that the fill `area` keeps off, or where one is drawn, wherever it stands.
    fn changed(&mut self, (before, after): (&Map, &Map), area: &FillArea, changed: &BTreeSet<ObjectId>, m: &mut Metered<'_>) -> Result<bool, ToolError> {
        type There = BTreeMap<ObjectId, fantasymapcraft_doc::LayerId>;
        let differ = |was: &There, now: &There| {
            let drawn = |map: &Map, s: &There| {
                let scales = |l| [false, true].map(|names| map.effective_scale(l, names).to_bits());
                s.values().copied().collect::<BTreeSet<_>>().into_iter().map(|l| (l, scales(l))).collect::<Vec<_>>()
            };
            was != now
                || !(now.is_empty() || before.look() == after.look() && drawn(before, was) == drawn(after, now))
                || changed.iter().any(|o| now.contains_key(o))
        };
        if area.off_places {
            let known = match self.places {
                Some(known) => known,
                None => {
                    let found = differ(&stands::places(before, m)?, &stands::places(after, m)?);
                    *self.places.insert(found)
                }
            };
            if known {
                return Ok(true);
            }
        }
        for source in area.sources.iter().filter(|s| s.role == SourceRole::Avoid) {
            let known = match self.sources.get(&source.of) {
                Some(&known) => known,
                None => {
                    let found = differ(&stands::kept_off(before, &[*source], m)?, &stands::kept_off(after, &[*source], m)?);
                    self.sources.insert(source.of, found);
                    found
                }
            };
            if known {
                return Ok(true);
            }
        }
        Ok(false)
    }
}

/// Marks each fill of `candidates` that keeps off what stands in one of `cores` on `map`: dependents planned before it may
/// move that, so whether it is due is asked once they are staged ([`Dependents::due`]).
pub(crate) fn follow(map: &Map, cores: &[fantasymapcraft_doc::CoreKind], candidates: &mut [Candidate]) {
    for c in candidates {
        let Some(Payload::FillArea(area)) = map.object(c.id).map(|o| o.payload()) else { continue };
        c.later |= !c.overflow
            && area.sources.iter().filter(|s| s.role == SourceRole::Avoid).any(|s| match s.of {
                SourceRef::Core(k) => cores.contains(&k),
                SourceRef::Layer(l) => fantasymapcraft_engine::tx::core_of_node(map, l).is_some_and(|k| cores.contains(&k)),
                SourceRef::Object(_) => false,
            });
    }
}

/// Adds to the upstream of each fill of `candidates` those of `lines` that it may read on `map`: dependents planned before it that
/// may change their shape.
pub(crate) fn follow_lines(map: &Map, lines: &[ObjectId], candidates: &mut [Candidate]) {
    let cores: Vec<_> = lines.iter().filter_map(|&id| Some((id, fantasymapcraft_engine::tx::core_of_object(map, id)?))).collect();
    for c in candidates.iter_mut().filter(|_| !cores.is_empty()) {
        let Some(Payload::FillArea(area)) = map.object(c.id).map(|o| o.payload()) else { continue };
        let read = |id: ObjectId, core| {
            area.sources.iter().any(|s| match s.of {
                SourceRef::Core(k) => k == core,
                SourceRef::Layer(l) => fantasymapcraft_engine::tx::core_of_node(map, l) == Some(core),
                SourceRef::Object(o) => o == id,
            })
        };
        c.upstream.extend(cores.iter().filter(|(id, core)| read(*id, *core)).map(|(id, _)| *id));
    }
}

/// Where the symbols that fill `id` keeps off changed near it since before the edit, earlier dependents' changes with it.
fn stood(at: &PlanAt<'_>, id: ObjectId, m: &mut Metered<'_>) -> Result<Vec<GridRect>, ToolError> {
    let Some(Payload::FillArea(area)) = at.map.object(id).map(|o| o.payload()) else { return Ok(Vec::new()) };
    let (_, node, _) = crate::object::locate(at.map, id)?;
    let fp = super::footprints(at.map, node.id, at.packs, &area.mix)?;
    let asks = fp.asks(area, at.map.effective_scale(node.id, false), super::sources::near_of(at.map, node.id, area));
    let moved = stands::changed(at.before, at.map, at.packs, asks, m)?;
    if moved.is_empty() { Ok(moved) } else { Reached::by(&area.shape, Some(fp.beside(area)), m)?.kept(moved, m) }
}

/// The symbols `asks` keeps off, and where they changed since before the edit.
fn stands_moved(at: &PlanAt<'_>, asks: stands::Asks<'_>, m: &mut Metered<'_>) -> Result<(stands::Near, Vec<GridRect>), ToolError> {
    Ok((stands::near(at.map, at.packs, asks, m)?, stands::changed(at.before, at.map, at.packs, asks, m)?))
}

/// The cells scatter visits for `area`: its bounds' lattice cells.
fn cells(map: &Map, layer: fantasymapcraft_doc::LayerId, area: &FillArea) -> u64 {
    let Some(b) = area.shape.bounds() else { return 0 };
    let s = fantasymapcraft_base::canon::to_grid(area.spacing_mu * map.effective_scale(layer, false) * QUANTA_PER_MU as f64).unwrap_or(1).max(1);
    let span = |a: i64, z: i64| u64::try_from(z.div_euclid(s) - a.div_euclid(s) + 1).unwrap_or(u64::MAX);
    span(b.min().x, b.max().x).saturating_mul(span(b.min().y, b.max().y))
}

fn plan(at: &PlanAt<'_>, c: &Candidate, ids: IdBlock, m: &mut Metered<'_>) -> Result<Planned, ToolError> {
    let Some(Payload::FillArea(old)) = at.map.object(c.id).map(|o| o.payload()) else { return Ok(nothing()) };
    if !old.adapts {
        return Ok(nothing());
    }
    let mut fell = None;
    // A stale fill is not settled, whatever its marker says: it derives whole.
    if let Some(dirty) = c.dirty.as_ref().filter(|_| !c.stale) {
        let saved = *m.work;
        match plan_local(at, c, ids, m, dirty) {
            Ok(Local::Planned(p)) => return Ok(p),
            // What the window charged is charged again by the whole fill: the fallback is planned
            // within the allowance as if it had been asked first, and a window past what is left
            // falls back too, so a fill is switched off only when the whole fill does not fit.
            Ok(Local::Whole(why)) => {
                *m.work = saved;
                fell = Some(why);
            }
            Err(_) if m.over => {
                *m.work = saved;
                m.over = false;
                fell = Some("budget");
            }
            Err(e) => return Err(e),
        }
    }
    // Every read is charged before it is made, the sources' geometry by its vertices
    // (`sources::ground`); the lattice and the instances once the area is known, before scatter
    // runs, which refuses past the cells charged.
    let p = UpdateScatter { fill: c.id.raw(), ..UpdateScatter::default() };
    let r = resolve_again_indexed(at.map, fantasymapcraft_engine::Loaded::all(at.packs), &p, None, at.cancel, m, at.instances)?;
    let cells = cells(at.map, r.work.layer, &r.work.area);
    let instances = r.work.existing.len();
    m.charge(usize::try_from(cells).unwrap_or(usize::MAX).saturating_add(instances.saturating_mul(2)))?;
    let limit = ScatterBudget { max_cells: cells.max(1), ..budget() };
    let notices = r.notices;
    let a = compute_again(at.cancel, at.map, r.work, (Locks::Hold, false), &limit)?;
    let created = count(a.plan.create.len());
    if created > ids.remaining() {
        return Ok(Planned::NotAdapted { reason: Reason::Ids, detail: None });
    }
    let mut n = 0u64;
    let patches = again_patches(&a, false, &mut || {
        let id = ids.id(n).ok_or_else(|| ToolError::Failed(Message::new("The fill needs more ids than the edit reserved.")))?;
        n += 1;
        Ok(id)
    })?;
    let shape_changed = a.area.shape != old.shape;
    let mut out = notices;
    out.extend(stranded(c.id, &a, &|x| stand(&a, x)));
    // Nothing moved and nothing to say: not listed (D117 (4)).
    if patches.is_empty() && out.is_empty() {
        return Ok(nothing());
    }
    let list = |v: &[ObjectId]| v.iter().map(|i| i.raw()).collect::<Vec<_>>();
    let standing = standing(&a);
    let report = json!({
        "fill": c.id.raw(),
        "kept": a.plan.keep.len(), "updated": a.plan.update.len(), "created": a.plan.create.len(),
        "removed": list(&a.plan.remove), "orphaned": list(&a.plan.orphaned), "held": list(&a.plan.held), "locked": list(&a.locked),
        "window": "whole", "fallback": fell.is_some(),
        "digest": digest(standing.iter().map(|(_, s, ch, x, pl)| encode(*s, ch, x, *pl)).collect()),
    });
    let mut report = report;
    if let Some(why) = fell {
        report["locality"] = json!({ "fallback": why });
    }
    Ok(Planned::Adapted(Adapted { patches, ids: n, shape_changed, report, notices: out }))
}

/// A windowed plan, or why the whole fill is derived instead.
enum Local {
    Planned(Planned),
    Whole(&'static str),
}

/// What a windowed re-derivation fails with: scatter's refusals or the reads'.
enum Failure {
    Scatter(fantasymapcraft_scatter::ScatterError),
    Tool(ToolError),
}

impl From<fantasymapcraft_scatter::ScatterError> for Failure {
    fn from(e: fantasymapcraft_scatter::ScatterError) -> Self {
        Failure::Scatter(e)
    }
}

/// Fill `c` re-arranged in a window around `dirty` (R5 AD1c; `scatter::rederive_within`), its
/// area and parameters as stored: it is due only for what it reads, so they did not change. The
/// fill is what deriving it whole gives before the edit (every derivation, hand edits'
/// re-arranging included, leaves it so), which the window needs; locks and pinned instances are
/// read as the whole fill reads them. The window's patches are the whole fill's.
fn plan_local(at: &PlanAt<'_>, c: &Candidate, ids: IdBlock, m: &mut Metered<'_>, dirty: &[GridRect]) -> Result<Local, ToolError> {
    use fantasymapcraft_scatter::{Dirty, Existing, Settled, Within, rederive_within};
    let (fill, content, area, core, layer) = super::fill_of(at.map, c.id.raw())?;
    let fp = super::footprints(at.map, layer, at.packs, &area.mix)?;
    super::check_reach(&fp.radii, area.size[1], area.spacing_mu * at.map.effective_scale(layer, false))?;
    // Only a settled fill, against these footprints, can be worked out in a window.
    if area.settled.is_none() {
        return Ok(Local::Whole("unsettled"));
    }
    area.validate().map_err(|e| super::failed(&e))?;
    let clear = super::Clearance::of(fp.drawn, area.size, area.rotation);
    let plan_g = super::sources::plan_ground(at.map, area.keep_on_land, &area.sources, Some(fill), None, &[], m)?
        .rooms(super::sources::Rooms::of(&area))
        .near(super::sources::near_of(at.map, layer, &area))
        .outlined(fp.outlined(&area));
    // A road swept by how far the symbols are drawn (`sources`) moves symbols that far past where
    // it changed: below it by their height, beside it by their half width, and past water as much more as its outline is followed by.
    let step = if plan_g.rooms.water == Some(fantasymapcraft_doc::RoadRoom::Whole) {
        let bank = area.bank_mu.unwrap_or(fantasymapcraft_doc::object::USUAL_BANK_MU);
        super::sources::followed(super::Clearance { side: clear.side + bank, up: clear.up + bank, down: clear.down + bank }) + bank
    } else {
        0.0
    };
    let moved_by = super::Clearance { side: clear.side + step, up: clear.up + step, down: clear.down + step };
    let mut grown: Vec<GridRect> = match &plan_g.outlined {
        // All it keeps to and off is swept, each by no more than this.
        Some(way) => {
            let [left, up, right, down] = way.reach(plan_g.rooms);
            let (lo, hi) = (|v: i64, by: i64| v.saturating_sub(by), |v: i64, by: i64| v.saturating_add(by));
            let swept =
                |r: &GridRect| GridRect::new(GridPoint::new(lo(r.min().x, left), lo(r.min().y, up)), GridPoint::new(hi(r.max().x, right), hi(r.max().y, down)));
            dirty.iter().map(swept).collect()
        }
        None if plan_g.sweeps(at.map) => dirty.iter().map(|r| local::swept_rect(*r, moved_by)).collect(),
        None => dirty.to_vec(),
    };
    // Symbols kept off are swept already, and those the houses or walls of this step moved are among them.
    let (stands::Near { stands, undrawn }, moved) = stands_moved(at, fp.asks(&area, at.map.effective_scale(layer, false), plan_g.near), m)?;
    if area.settled != Some(super::settled_against(&area, &fp, &undrawn)) {
        return Ok(Local::Whole("unsettled"));
    }
    if !moved.is_empty() {
        grown.extend(Reached::by(&area.shape, Some(fp.beside(&area)), m)?.kept(moved, m)?);
    }
    let dirty = &grown[..];
    let notices = plan_g.notices.clone();
    // Its instances: one walk of the map's objects.
    m.charge(at.map.objects().len())?;
    let existing: BTreeMap<ObjectId, ObjectContent> =
        super::instances_counting(at.map, fill, at.instances, &mut 0).into_iter().map(|(i, c)| (i, c.clone())).collect();
    if existing.len() > super::MAX_PLACED {
        return Ok(Local::Whole("instances"));
    }
    let locked = locked_among(at.map, &existing.keys().copied().collect());
    let held: Vec<Existing> = existing
        .iter()
        .filter_map(|(&id, c)| match &c.payload {
            Payload::Instance { choice, xform, area: Some((_, slot)), placement } => {
                let mut placement = *placement;
                placement.pinned |= locked.contains(&id);
                // Recoloured by hand (SC5): kept as a symbol swapped by hand is, never removed.
                placement.variant |= super::coloured_by_hand(c, area.gives_colours());
                Some(Existing { id, slot: *slot, choice: choice.clone(), xform: *xform, placement })
            }
            _ => None,
        })
        .collect();
    let bound = plan_g.read.iter().any(|(role, _, _)| *role == SourceRole::Bound);
    let scattered = FillArea { spacing_mu: area.spacing_mu * at.map.effective_scale(layer, false), keep_on_land: plan_g.keep_on_land || bound, ..area.clone() };
    let spacing = fantasymapcraft_base::canon::to_grid(scattered.spacing_mu * QUANTA_PER_MU as f64).unwrap_or(1).max(1);
    let mut reader = local::Reader::new(at.map, &plan_g, clear, stands);
    let limit = budget();
    let got = {
        let mut read = |q: GridRect| -> Result<fantasymapcraft_scatter::Shapes, Failure> {
            let span = |a: i64, b: i64| usize::try_from((b - a) / spacing + 1).unwrap_or(usize::MAX);
            m.charge(span(q.min().x, q.max().x).saturating_mul(span(q.min().y, q.max().y))).map_err(Failure::Tool)?;
            if at.cancel.is_cancelled() {
                return Err(Failure::Tool(ToolError::Cancelled));
            }
            reader.read(q, m).map_err(Failure::Tool)
        };
        rederive_within(
            Settled { area: &scattered, footprints: &fp.circles(&area), existing: &held },
            Dirty { mask: dirty, near: &[] },
            &at.map.meta().limits,
            &limit,
            &fantasymapcraft_derive::InOrder,
            &mut read,
        )
    };
    let (plan, counters) = match got {
        Ok(Within::Local { plan, counters, .. }) => (plan, counters),
        Ok(Within::Whole { why, .. }) => {
            return Ok(Local::Whole(match why {
                fantasymapcraft_scatter::Fallback::Growths => "growths",
                fantasymapcraft_scatter::Fallback::Cost => "cost",
                fantasymapcraft_scatter::Fallback::Scans => "scans",
            }));
        }
        Err(Failure::Tool(e)) => return Err(e),
        Err(Failure::Scatter(e)) => return Err(super::failed(&e)),
    };
    let merging = usize::try_from(counters.merging).unwrap_or(usize::MAX);
    let scanned = usize::try_from(counters.scanned).unwrap_or(usize::MAX);
    m.charge(usize::try_from(counters.matched).unwrap_or(usize::MAX).saturating_mul(2).saturating_add(merging).saturating_add(scanned))?;
    let stands = existing.len().saturating_sub(plan.remove.len()).saturating_add(plan.create.len());
    if stands > super::MAX_PLACED {
        return Ok(Local::Whole("instances"));
    }
    let created = count(plan.create.len());
    if created > ids.remaining() {
        return Ok(Local::Planned(Planned::NotAdapted { reason: Reason::Ids, detail: None }));
    }
    let locked: Vec<ObjectId> = locked.into_iter().collect();
    // The mix is as it was, so only what the window moves to another place of the fill can change its colours.
    let mixes = plan.update.iter().map(|(_, p)| (p.slot, p.mix)).collect();
    let colours = super::recoloured(&content, &area, &existing, &plan, &mixes, &locked);
    let (report, ground) = Default::default();
    let a = Again { fill, content, core, layer, area, names: fp.names, existing, plan, report, why: Default::default(), locked, ground, colours };
    let mut n = 0u64;
    let patches = again_patches(&a, false, &mut || {
        let id = ids.id(n).ok_or_else(|| ToolError::Failed(Message::new("The fill needs more ids than the edit reserved.")))?;
        n += 1;
        Ok(id)
    })?;
    let windows = &reader.windows;
    let why = |x: &Xform| -> &'static str {
        let p = x.point();
        if !region_contains(&a.area.shape, p) {
            return "outside its area";
        }
        let Some((_, shapes, causes)) = windows.iter().find(|(q, _, _)| q.contains(p)) else { return "where it places none" };
        if shapes.land.as_ref().is_some_and(|l| !local::inside(l, p)) {
            return "in water";
        }
        match shapes.avoid.iter().zip(causes).find(|(shape, _)| local::inside(shape, p)) {
            None if local::on_stand(&shapes.stands, p) => "on another symbol",
            Some((_, Cause::Road)) => "on a road",
            Some((_, Cause::Water | Cause::Shore)) => "in water",
            Some((_, Cause::Wall)) => "on a wall or in a doorway",
            Some((_, Cause::Floor)) => "on a floor",
            Some((_, Cause::Pit)) => "in a pit",
            Some((_, Cause::Rock)) => "on rock",
            Some((_, Cause::Fill(_) | Cause::Other)) => "on what it keeps off",
            None => "too close to what it keeps off",
        }
    };
    let mut out = notices;
    out.extend(stranded(c.id, &a, &why));
    if patches.is_empty() && out.is_empty() {
        return Ok(Local::Planned(nothing()));
    }
    let list = |v: &[ObjectId]| v.iter().map(|i| i.raw()).collect::<Vec<_>>();
    let standing = standing(&a);
    let report = json!({
        "fill": c.id.raw(),
        "kept": a.existing.len() - a.plan.update.len() - a.plan.remove.len(), "updated": a.plan.update.len(), "created": a.plan.create.len(),
        "removed": list(&a.plan.remove), "orphaned": list(&a.plan.orphaned), "held": list(&a.plan.held), "locked": list(&a.locked),
        "window": "local", "fallback": false,
        "locality": { "cells": counters.cells, "matched": counters.matched, "growths": counters.growths, "grids": counters.grids, "vertices": reader.read },
        "digest": digest(standing.iter().map(|(_, s, ch, x, pl)| encode(*s, ch, x, *pl)).collect()),
    });
    Ok(Local::Planned(Planned::Adapted(Adapted { patches, ids: n, shape_changed: false, report, notices: out })))
}

/// Where symbol `x` of re-derivation `a`, kept although its fill places none there, stands, as
/// the user is told it: outside the fill's area, off its land (in water), on what it keeps off
/// (a road, water), or only too close to it.
fn stand(a: &Again, x: &Xform) -> &'static str {
    let p = x.point();
    if !region_contains(&a.area.shape, p) {
        return "outside its area";
    }
    if a.ground.land.as_ref().is_some_and(|land| !region_contains(land, p)) {
        return "in water";
    }
    match a.ground.avoid.iter().zip(&a.ground.causes).find(|(shape, _)| region_contains(shape, p)) {
        Some((_, Cause::Road)) => "on a road",
        Some((_, Cause::Water | Cause::Shore)) => "in water",
        Some((_, Cause::Wall)) => "on a wall or in a doorway",
        Some((_, Cause::Floor)) => "on a floor",
        Some((_, Cause::Pit)) => "in a pit",
        Some((_, Cause::Rock)) => "on rock",
        Some((_, Cause::Fill(_) | Cause::Other)) => "on what it keeps off",
        None if local::on_stand(&a.ground.stands, p) => "on another symbol",
        None => "too close to what it keeps off",
    }
}

/// D117 (4): nothing for ordinary moves; the symbols kept by hand that now stand where fill `fill`
/// places none, by id (so they can be selected), worded by why: on a road, in water, outside its
/// area. Locked symbols kept as they are are said apart.
fn stranded(fill: ObjectId, a: &Again, why: &dyn Fn(&Xform) -> &'static str) -> Vec<Message> {
    let mut by: BTreeMap<&'static str, Vec<u64>> = BTreeMap::new();
    let mut locked = Vec::new();
    for id in &a.plan.orphaned {
        let Some(Payload::Instance { xform, placement, .. }) = a.existing.get(id).map(|c| &c.payload) else { continue };
        if placement.tombstone {
            continue;
        }
        if a.locked.contains(id) {
            locked.push(id.raw());
        } else {
            by.entry(why(xform)).or_default().push(id.raw());
        }
    }
    let ids = |v: &[u64]| lit(v.iter().map(u64::to_string).collect::<Vec<_>>().join(", "));
    let mut out: Vec<Message> = by
        .iter()
        .map(|(at, v)| {
            Message::new("Fill {fill} was re-arranged; symbols {ids}, kept by hand, now stand {where}.")
                .with("fill", lit(fill.raw().to_string()))
                .with("ids", ids(v))
                .with("where", lit(*at))
        })
        .collect();
    if !locked.is_empty() {
        out.push(
            Message::new("Fill {fill} was re-arranged; symbols {ids} are locked, so they were kept as they are, where it places none.")
                .with("fill", lit(fill.raw().to_string()))
                .with("ids", ids(&locked)),
        );
    }
    out
}

fn nothing() -> Planned {
    Planned::Adapted(Adapted { patches: Vec::new(), ids: 0, shape_changed: false, report: Value::Null, notices: Vec::new() })
}

/// The packs loaded, in order, into `h`.
pub(crate) fn loaded(h: &mut fantasymapcraft_base::blake3::Hasher, packs: &[Arc<fantasymapcraft_pack::Pack>]) {
    h.update(&count(packs.len()).to_le_bytes());
    for p in packs {
        h.update(&p.as_loaded());
    }
}

/// What adapting reads of `map`, as one digest a stamp binds (P2-2): every adapting fill by id
/// and generation (the set recorded even when it is empty, so a fill that adapts afterwards
/// changes it), and for each, what it reads by role (each source's reference and members), the
/// land and water it keeps to and off, and its instances, each object with its generation, the
/// layer it is in and whether a lock holds it, its fill's own lock too. With any, the loaded packs too, in order: what each is
/// arranged from and keeps off is drawn by them, or waits for one that is not here.
pub(crate) fn binding(map: &Map, packs: &[Arc<fantasymapcraft_pack::Pack>]) -> [u8; 32] {
    let fills = adapting(map);
    let mut place: BTreeMap<ObjectId, u64> = BTreeMap::new();
    for core in map.layers() {
        for node in &core.nodes {
            for &o in node.objects() {
                place.insert(o, node.id.0.raw());
            }
        }
    }
    // Every adapting fill's instances, in one walk of the objects.
    let mut owned: BTreeMap<ObjectId, Vec<ObjectId>> = BTreeMap::new();
    for o in map.objects().iter() {
        if let Payload::Instance { area: Some((f, _)), .. } = o.payload()
            && fills.contains_key(f)
        {
            owned.entry(*f).or_default().push(o.id());
        }
    }
    let mut wanted: BTreeSet<ObjectId> = fills.keys().copied().collect();
    let mut per: Vec<(ObjectId, Members, Vec<ObjectId>)> = Vec::with_capacity(fills.len());
    let mut seen = Seen::default();
    for (&id, area) in &fills {
        let m = reads(map, id, area, &mut seen, &mut Free).unwrap_or_default();
        let own = owned.remove(&id).unwrap_or_default();
        wanted.extend(m.all());
        wanted.extend(&own);
        per.push((id, m, own));
    }
    let locked = locked_among(map, &wanted);
    let mut h = fantasymapcraft_base::blake3::Hasher::new_derive_key(b"FantasyMapCraft 2026-12-19 adapting fills binding.");
    let object = |h: &mut fantasymapcraft_base::blake3::Hasher, o: ObjectId| {
        h.update(&o.raw().to_le_bytes());
        h.update(&map.object(o).map_or(0, |x| x.generation().get()).to_le_bytes());
        h.update(&place.get(&o).copied().unwrap_or(0).to_le_bytes());
        h.update(&[u8::from(locked.contains(&o))]);
        if let Some(layer) = place.get(&o).and_then(|raw| ObjectId::from_raw(*raw)) {
            h.update(&map.effective_scale(fantasymapcraft_doc::LayerId(layer), false).to_bits().to_le_bytes());
        }
    };
    // The symbols kept off, each source's once for all the fills that name it.
    let sources: BTreeSet<_> = per.iter().flat_map(|(_, m, _)| m.sources.iter().map(|(s, _)| *s)).collect();
    let mut stands = stands::kept_off(map, &sources.into_iter().collect::<Vec<_>>(), &mut Free).unwrap_or_default();
    if fills.values().any(|area| area.off_places) {
        stands.extend(stands::places(map, &mut Free).unwrap_or_default());
    }
    h.update(&count(stands.len()).to_le_bytes());
    stands.keys().for_each(|&o| object(&mut h, o));
    h.update(&count(per.len()).to_le_bytes());
    if !per.is_empty() {
        loaded(&mut h, packs);
    }
    for (id, m, own) in &per {
        object(&mut h, *id);
        h.update(&[u8::from(m.area.is_some())]);
        if let Some(a) = m.area {
            object(&mut h, a);
        }
        h.update(&count(m.sources.len()).to_le_bytes());
        for (source, members) in &m.sources {
            h.update(&[source.role as u8]);
            match source.of {
                SourceRef::Object(o) => h.update(&[0]).update(&o.raw().to_le_bytes()),
                SourceRef::Layer(l) => h.update(&[1]).update(&l.0.raw().to_le_bytes()),
                SourceRef::Core(k) => h.update(&[2]).update(&count(k.id().len()).to_le_bytes()).update(k.id().as_bytes()),
            };
            h.update(&count(members.len()).to_le_bytes());
            members.iter().for_each(|&o| object(&mut h, o));
        }
        for list in [&m.land, &m.water, &m.open, own] {
            h.update(&count(list.len()).to_le_bytes());
            list.iter().for_each(|&o| object(&mut h, o));
        }
    }
    h.finalize()
}

/// The fills a cycle through `fill` holds on `map`, if `fill` adapts and is in one: what
/// `scatter.fill`, `scatter.update`, `scatter.link` and `scatter.adapt` refuse, naming them.
pub(crate) fn cycle_through(map: &Map, fill: ObjectId) -> Option<Vec<ObjectId>> {
    let fills = adapting(map);
    fills.get(&fill)?;
    let mut seen = Seen::default();
    let up: BTreeMap<ObjectId, Vec<ObjectId>> = fills
        .iter()
        .map(|(&id, area)| {
            (id, reads(map, id, area, &mut seen, &mut Free).unwrap_or_default().all().into_iter().filter(|o| *o != id && fills.contains_key(o)).collect())
        })
        .collect();
    let fixed = fixed(&fills);
    order(&up, &fixed).into_iter().map(|(_, m)| m).find(|m| m.len() > 1 && m.contains(&fill) && !m.iter().all(|f| fixed.contains(f)))
}

/// The fills among `fills` whose shape no re-arranging can change: those with no area source, whose
/// area is their own (R5 AD1c, #224). A fill reads another fill's area, never its instances, and
/// re-arranging a fill changes its instances, and its area only through its area source. So in a
/// cycle of these fills nothing one re-arranges is read by another: each is planned on what the
/// edit left, in any order, and is what deriving it whole gives.
fn fixed(fills: &BTreeMap<ObjectId, &FillArea>) -> BTreeSet<ObjectId> {
    fills.iter().filter(|(_, a)| a.area_source().is_none()).map(|(&id, _)| id).collect()
}

/// Refuses a fill in a cycle of adapting fills, naming them.
pub(crate) fn refuse_cycle(map: &Map, fill: ObjectId) -> Result<(), ToolError> {
    let Some(ids) = cycle_through(map, fill) else { return Ok(()) };
    // A cycle is refused only for a member that takes its area from an object (see `fixed`).
    let taker = ids.iter().find_map(|&f| match map.object(f).map(|o| o.payload()) {
        Some(Payload::FillArea(a)) => a.area_source().map(|o| (f, o)),
        _ => None,
    });
    let (taker, object) = taker.unwrap_or((fill, fill));
    Err(ToolError::Failed(
        Message::new(
            "Fills {ids} would each keep to or off another of them in a circle, and fill {fill} takes its area from object {object}: an edit to that object would move what the others keep off while they re-arrange around it, so none could adapt first. Give fill {fill} an area of its own (scatter.update with a polygon), link fewer of them, or switch one off.",
        )
        .with("ids", lit(ids.iter().map(|i| i.raw().to_string()).collect::<Vec<_>>().join(", ")))
        .with("fill", lit(taker.raw().to_string()))
        .with("object", lit(object.raw().to_string())),
    ))
}

/// A copy of the map a preview stages its edit on, as its Keep would stage it (R5 AD1a): new
/// objects take ids past every id the map uses, generations are its own.
pub(crate) struct Scratch {
    map: Map,
    bk: fantasymapcraft_doc::Bookkeeping,
    patches: Vec<Patch>,
    next: u64,
    cancel: fantasymapcraft_derive::CancelToken,
    packs: Vec<Arc<fantasymapcraft_pack::Pack>>,
}

impl Scratch {
    pub(crate) fn new(map: &Map, cancel: &fantasymapcraft_derive::CancelToken, packs: &[Arc<fantasymapcraft_pack::Pack>]) -> Scratch {
        let next = map.max_id().map_or(1, |i| i.raw().saturating_add(1));
        let bk = fantasymapcraft_doc::Bookkeeping { ids: fantasymapcraft_base::IdAllocator::from_floor(next), ..Default::default() };
        Scratch { map: map.clone(), bk, patches: Vec::new(), next, cancel: cancel.clone(), packs: packs.to_vec() }
    }

    /// The map, the patches that made it and the next id free.
    pub(crate) fn parts(self) -> (Map, Vec<Patch>, u64) {
        (self.map, self.patches, self.next)
    }

    /// Applies `patches` one after the other, as [`Stager::apply`](crate::world::Stager::apply) each.
    pub(crate) fn apply_all(&mut self, patches: Vec<Patch>) -> Result<(), ToolError> {
        self.map = Patch::apply_all(&patches, &self.map, &mut self.bk, &mut Map::with_object).map_err(|e| ToolError::from_explain(&e))?;
        self.patches.extend(patches);
        Ok(())
    }
}

impl crate::world::Stager for Scratch {
    fn map(&self) -> Result<&Map, ToolError> {
        Ok(&self.map)
    }
    fn allocate(&mut self) -> Result<ObjectId, ToolError> {
        let id = ObjectId::from_raw(self.next).ok_or_else(|| ToolError::Failed(Message::new("A preview ran out of ids.")))?;
        self.next = self.next.saturating_add(1);
        Ok(id)
    }
    fn apply(&mut self, patch: Patch) -> Result<(), ToolError> {
        self.map = patch.apply(Some(&self.map), &mut self.bk).map_err(|e| ToolError::from_explain(&e))?;
        self.patches.push(patch);
        Ok(())
    }
    fn report_id(&mut self, _: &'static str, _: ObjectId) -> Result<(), ToolError> {
        Ok(())
    }
    fn report_seed(&mut self, _: fantasymapcraft_base::Seed) -> Result<(), ToolError> {
        Ok(())
    }
    fn cancel(&self) -> &fantasymapcraft_derive::CancelToken {
        &self.cancel
    }
    fn packs(&self) -> &[Arc<fantasymapcraft_pack::Pack>] {
        &self.packs
    }
}

/// What a preview's edit, staged on `s` from `before`, would re-arrange as it commits: the fills'
/// step run as the commit runs it. Its `adapted` and `not_adapted` (an object, empty when
/// nothing), and what the user is told.
pub(crate) fn rearranged(tx: &fantasymapcraft_engine::Tx<'_>, before: &Map, s: Scratch) -> Result<(Value, Vec<Message>), ToolError> {
    let ids = IdBlock { next: s.next, end: s.next.saturating_add(fantasymapcraft_engine::DEPENDENT_IDS) };
    let input = fantasymapcraft_engine::dependents::StepInput {
        before,
        after: &s.map,
        primary: &s.patches,
        tool: tx.tool(),
        ids,
        limit: tx.edit_limit(),
        packs: tx.packs(),
        cancel: tx.cancel(),
        allowance: fantasymapcraft_engine::dependents::WORK_ALLOWANCE,
    };
    let mut generations = fantasymapcraft_doc::Generations::default();
    let mut value = json!({});
    let notices = match fantasymapcraft_engine::dependents::run(&Fills, input, &mut generations)? {
        Some(step) => {
            step.report_into(&mut value);
            step.notices.into_iter().chain(step.waiting.into_iter().map(|w| w.message)).collect()
        }
        None => Vec::new(),
    };
    Ok((value, notices))
}

/// The adapting fills in the order the step visits them: the strongly connected components of the
/// graph (`up`: each fill's upstream fills), in topological order, ties by their least id, each
/// with its members by id; with the cycle each belongs to or reads (`None` for none).
/// A cycle all of whose members are `fixed` cannot carry a change and gets no group (#224).
fn order(up: &BTreeMap<ObjectId, Vec<ObjectId>>, fixed: &BTreeSet<ObjectId>) -> Vec<(Option<u32>, Vec<ObjectId>)> {
    let nodes: Vec<ObjectId> = up.keys().copied().collect();
    let mut down: BTreeMap<ObjectId, Vec<ObjectId>> = nodes.iter().map(|&n| (n, Vec::new())).collect();
    for (&f, us) in up {
        for u in us {
            if let Some(d) = down.get_mut(u) {
                d.push(f);
            }
        }
    }
    // Kosaraju: finishing order on the downstream edges, then components on the upstream ones.
    let mut seen = BTreeSet::new();
    let mut finished = Vec::with_capacity(nodes.len());
    for &start in &nodes {
        if !seen.insert(start) {
            continue;
        }
        let mut stack = vec![(start, 0usize)];
        while let Some((n, i)) = stack.pop() {
            match down.get(&n).and_then(|d| d.get(i)) {
                Some(&next) => {
                    stack.push((n, i + 1));
                    if seen.insert(next) {
                        stack.push((next, 0));
                    }
                }
                None => finished.push(n),
            }
        }
    }
    let mut comp: BTreeMap<ObjectId, usize> = BTreeMap::new();
    let mut comps: Vec<Vec<ObjectId>> = Vec::new();
    for &start in finished.iter().rev() {
        if comp.contains_key(&start) {
            continue;
        }
        let k = comps.len();
        let mut members = Vec::new();
        let mut stack = vec![start];
        comp.insert(start, k);
        while let Some(n) = stack.pop() {
            members.push(n);
            for &u in up.get(&n).into_iter().flatten() {
                if up.contains_key(&u) && !comp.contains_key(&u) {
                    comp.insert(u, k);
                    stack.push(u);
                }
            }
        }
        members.sort();
        comps.push(members);
    }
    // The condensation, visited by Kahn's rule with the least id first.
    let mut indegree = vec![0usize; comps.len()];
    let mut edges: Vec<BTreeSet<usize>> = vec![BTreeSet::new(); comps.len()];
    for (&f, us) in up {
        for u in us {
            if let (Some(&a), Some(&b)) = (comp.get(u), comp.get(&f))
                && a != b
                && edges.get_mut(a).is_some_and(|e| e.insert(b))
                && let Some(d) = indegree.get_mut(b)
            {
                *d += 1;
            }
        }
    }
    let least: Vec<Option<ObjectId>> = comps.iter().map(|c| c.first().copied()).collect();
    let key = |k: usize| (least.get(k).copied().flatten(), k);
    let mut ready: BTreeSet<(Option<ObjectId>, usize)> = (0..comps.len()).filter(|&k| indegree.get(k) == Some(&0)).map(key).collect();
    let mut cycle: Vec<Option<u32>> = vec![None; comps.len()];
    let mut next_group = 0u32;
    let mut out = Vec::with_capacity(comps.len());
    while let Some((_, k)) = ready.pop_first() {
        let members = comps.get_mut(k).map(std::mem::take).unwrap_or_default();
        let mut group = cycle.get(k).copied().flatten();
        if members.len() > 1 && group.is_none() && !members.iter().all(|m| fixed.contains(m)) {
            group = Some(next_group);
            next_group += 1;
        }
        for &b in edges.get(k).into_iter().flatten() {
            // What reads a cycle is switched off with it.
            if let Some(c) = cycle.get_mut(b)
                && c.is_none()
            {
                *c = group;
            }
            if let Some(d) = indegree.get_mut(b) {
                *d = d.saturating_sub(1);
                if *d == 0 {
                    ready.insert(key(b));
                }
            }
        }
        out.push((group, members));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn indexed_plans_match_scans_through_seeded_edits_and_allowance_exhaustion() {
        use fantasymapcraft_derive::{CancelToken, NoProgress};
        use fantasymapcraft_engine::dependents::{StepInput, WORK_ALLOWANCE};
        use fantasymapcraft_engine::{Authority, Caller, Session};
        let registry = crate::registry().unwrap();
        let packs = crate::packs::host_packs().unwrap();
        let mut session = Session::new().with_packs(packs.clone()).with_look(crate::packs::host_look(fantasymapcraft_doc::MapKind::World).unwrap());
        let authority = Authority::without_files(Caller::Ui);
        let cancel = CancelToken::new();
        let call = |s: &mut Session, tool, args| registry.invoke(s, tool, args, &authority, &cancel, &NoProgress).unwrap();
        call(&mut session, "map.new", json!({"kind":"world"}));
        let road = call(&mut session, "route.draw", json!({"class":"road","steps":[[0,64],[396,64]]})).value["ids"]["object"].as_u64().unwrap();
        let mut fills = Vec::new();
        for i in 0..3 {
            let made = call(
                &mut session,
                "scatter.fill",
                json!({"polygon":[[[i*132,0],[i*132+112,0],[i*132+112,128],[i*132,128]]],
                "mix":[{"slot":"tree.conifer"}],"spacing":0.3,"keep_on_land":false,"places":false,"avoid":[{"object":road}],"adapts":true,"seed":i}),
            );
            fills.push(made.value["fill"].as_u64().unwrap());
        }
        let before = session.map().unwrap().clone();
        let mut seed = 0x5eed_u64;
        let mut parted = 0;
        for round in 0..12 {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
            // The edit alone, as a command stages it before what depends on it: the road moved, a tree of some wood gone, and in some
            // rounds a whole wood with its trees.
            let mut bk = fantasymapcraft_doc::Bookkeeping::default();
            let mut content = before.object(id(road)).unwrap().content().clone();
            let Payload::Line(line) = &mut content.payload else { panic!("a road") };
            let by = ((seed >> 40) % 40) as i64 * 64 + 640;
            line.steps.iter_mut().for_each(|p| p.y += if seed & 1 == 0 { by } else { -by });
            let mut after = before.with_object(id(road), content, &mut bk).unwrap();
            let trees: Vec<ObjectId> = fills.iter().flat_map(|&f| super::super::instances_of(&before, id(f)).into_iter().map(|(i, _)| i)).collect();
            after = after.without_object(trees[(seed >> 20) as usize % trees.len()]).unwrap();
            if round % 4 == 3 {
                let gone = id(fills[1]);
                let mut all: Vec<ObjectId> = super::super::instances_of(&after, gone).into_iter().map(|(i, _)| i).collect();
                all.push(gone);
                after = after.without_objects(&all).unwrap();
            }
            let primary = fantasymapcraft_format::diff(&before, &after).unwrap();
            // All it may, then from nothing to what the whole step took, close enough together that some end between two of the fills.
            let mut took = 0;
            for part in (0..=24).rev() {
                let allowance = if part == 24 { WORK_ALLOWANCE } else { took * part / 23 };
                let run = |old| {
                    super::super::OLD_INSTANCE_SCAN.with(|mode| mode.set(old));
                    let mut generations = fantasymapcraft_doc::Generations::default();
                    let result = fantasymapcraft_engine::dependents::run(
                        &Fills,
                        StepInput {
                            before: &before,
                            after: &after,
                            primary: &primary,
                            tool: "object.move",
                            ids: IdBlock { next: 1 << 60, end: (1 << 60) + 16384 },
                            limit: fantasymapcraft_engine::EDIT_LIMIT,
                            packs: &packs,
                            cancel: &cancel,
                            allowance,
                        },
                        &mut generations,
                    );
                    super::super::OLD_INSTANCE_SCAN.with(|mode| mode.set(false));
                    (result, generations.issue().unwrap().get())
                };
                let (indexed, a) = run(false);
                let (scanned, b) = run(true);
                assert_eq!(a, b, "generation progress, round {round}, allowance {allowance}");
                match (indexed, scanned) {
                    (Ok(Some(a)), Ok(Some(b))) => {
                        assert_eq!(serde_json::to_vec(&a.patches).unwrap(), serde_json::to_vec(&b.patches).unwrap());
                        let encoded =
                            |patches: &[Patch]| patches.iter().map(|p| p.encode(fantasymapcraft_format::Build::Development).unwrap()).collect::<Vec<_>>();
                        assert_eq!(encoded(&a.patches), encoded(&b.patches), "journal patch bytes");
                        took = took.max(a.work);
                        parted += usize::from(!a.adapted.is_empty() && !a.not_adapted.is_empty());
                        assert_eq!(
                            (a.adapted, a.not_adapted, a.notices, a.waiting, a.work, a.ids),
                            (b.adapted, b.not_adapted, b.notices, b.waiting, b.work, b.ids)
                        );
                    }
                    (Ok(None), Ok(None)) => {}
                    (Err(a), Err(b)) => assert_eq!(fantasymapcraft_base::Explain::message(&a), fantasymapcraft_base::Explain::message(&b)),
                    pair => panic!("indexed and scanned plans differ: {pair:?}"),
                }
            }
        }
        assert!(parted > 0, "an allowance that ends between two fills");
    }

    #[test]
    fn all_fills_share_one_membership_walk() {
        use fantasymapcraft_base::{Limits, MapId, Seed};
        use fantasymapcraft_doc::{Bookkeeping, CoreKind, MapKind, MapMeta, RefId, SlotKey, SymbolChoice};
        use fantasymapcraft_engine::dependents::InstanceIndex;
        let mut bk = Bookkeeping::default();
        let map = Map::new(
            MapMeta {
                id: MapId::from_bytes([6; 16]),
                kind: MapKind::World,
                title: "Test".into(),
                extent: GridRect::new(GridPoint::new(-100000, -100000), GridPoint::new(100000, 100000)),
                seed: Seed(5),
                grid: None,
                min_feature_mu: 0.5,
                limits: Limits::default(),
            },
            &mut bk,
        )
        .unwrap();
        let n = 1_000;
        let contents = (0..n)
            .map(|i| {
                ObjectContent::new(
                    "Tree",
                    Payload::Instance {
                        choice: SymbolChoice::Slot { slot: RefId::new("tree.conifer").unwrap(), variant_seed: Seed(5) },
                        xform: Xform::at(GridPoint::new(i, 0)),
                        area: Some((id(1_000_000 + i as u64 % 10), SlotKey { cell: [i as i32, 0], ordinal: 0 })),
                        placement: PlacementOverrides::default(),
                    },
                )
            })
            .collect();
        let map = map.with_new_objects(CoreKind::WorldTerrain, None, contents, &mut bk).unwrap().0;
        let mut visits = 0;
        let index = InstanceIndex::new_counting(&map, &mut visits);
        for i in 0..10 {
            let fill = id(1_000_000 + i);
            let got: BTreeMap<_, _> = super::super::instances_counting(&map, fill, Some(&index), &mut visits).into_iter().collect();
            let old: BTreeMap<_, _> = super::super::instances_of(&map, fill).into_iter().collect();
            assert_eq!(got, old);
        }
        assert!(visits <= 3 * n as u64, "one shared scan plus members, not a scan per fill: {visits}");
    }

    fn id(n: u64) -> ObjectId {
        ObjectId::from_raw(n).unwrap()
    }

    /// A closed line of `n` points round the origin, `far` from it and in and out by `wild`, in map units.
    fn round(n: usize, far: f64, wild: f64) -> Vec<GridPoint> {
        let at = |i: usize| {
            let (sin, cos) = fantasymapcraft_base::canon::canon_sin_cos(i as f64 / n as f64);
            let r = far + if i.is_multiple_of(2) { wild } else { -wild };
            GridPoint::new((r * cos * QUANTA_PER_MU as f64) as i64, (r * sin * QUANTA_PER_MU as f64) as i64)
        };
        (0..n).map(at).collect()
    }

    fn area_round(lines: &[Vec<GridPoint>]) -> fantasymapcraft_geom::MultiPolygon {
        fantasymapcraft_geom::MultiPolygon::from_loops(lines, &Default::default(), &Default::default()).unwrap()
    }

    /// What may be in the way of a fill's symbols is told from its rows as from all its edges, inside it, in a hole of it, across its edge and
    /// beside it; and only the edges near by are looked at.
    #[test]
    fn a_fills_rows_tell_what_all_its_edges_do() {
        let mut hole = round(60, 90.0, 10.0);
        hole.reverse();
        let shapes = [area_round(&[round(200, 300.0, 40.0), hole]), area_round(&[round(4, 300.0, 0.0)]), area_round(&[round(3, 5.0, 0.0)])];
        let (mut work, mut met) = (Work::new(u64::MAX), [0usize; 2]);
        for shape in &shapes {
            let mut m = Metered { work: &mut work, over: false };
            let rows = Reached::by(shape, Some([1024, 2048, 0, 512]), &mut m).unwrap();
            for i in 0..2_000i64 {
                let (x, y) = ((i * 7919 % 800 - 400) * 1024 + i, (i * 104_729 % 800 - 400) * 1024 - i);
                let (w, h) = ((i % 7) * 9_000, (i % 11) * 6_000);
                let r = GridRect::new(GridPoint::new(x, y), GridPoint::new(x + w, y + h));
                let grown = GridRect::new(GridPoint::new(x - 1024, y - 2048), GridPoint::new(x + w, y + h + 512));
                let all = crate::interact::select::lies_round(shape.rings().flat_map(fantasymapcraft_geom::Ring::edges), grown);
                assert_eq!(rows.meets(r, &mut m).unwrap(), all, "{r:?}");
                met[usize::from(all)] += 1;
            }
        }
        assert!(met[0] > 500 && met[1] > 500, "{met:?}");
    }

    /// A long road winding round an intricate fill, within its box and clear of it, is told apart for a part of what a step may spend
    /// and a small one of looking at every edge; with too little left it is given up for that, not looked through. Each look is paid for before it
    /// is made: those of laying the outline in rows, and of each stretch of the road, which runs in a hole, so no edge ends a walk early.
    #[test]
    fn a_long_road_round_an_intricate_fill_is_looked_at_within_the_budget() {
        use fantasymapcraft_engine::dependents::WORK_ALLOWANCE;
        let mut hole = round(4_000, 420.0, 2.0);
        hole.reverse();
        // A ring: the road runs in its empty middle.
        let shape = area_round(&[round(4_000, 480.0, 2.0), hole]);
        let mut s = scene(&|_, _| {});
        let r = crate::registry().unwrap();
        // More steps than one call draws at once.
        let road = call(&r, &mut s, "route.draw", json!({ "class": "trail", "steps": [[0, 0], [9, 9]] }))["ids"]["object"].as_u64().unwrap();
        let drawn = s.map().unwrap().object(id(road)).unwrap().content().clone();
        let Payload::Line(line) = drawn.payload else { panic!("a road") };
        let payload = Payload::Line(fantasymapcraft_doc::Line { steps: round(4_000, 390.0, 4.0), ..line });
        let map = &s.map().unwrap().with_object(id(road), ObjectContent::new("Winding", payload), &mut Default::default()).unwrap();
        let look = |allowance: u64| {
            let mut work = Work::new(allowance);
            let mut m = Metered { work: &mut work, over: false };
            VISITED.with(|v| v.set(0));
            let far = Reached::by(&shape, Some([1024; 4]), &mut m).and_then(|within| within.passes((map, true), (map, true), id(road), &mut m));
            let (over, used, seen) = (m.over, work.used(), VISITED.with(std::cell::Cell::get));
            // Counted where they are made, the walks are never past what was paid: whatever the step had left, and wherever it ran out.
            assert!(seen <= used * LOOKED as u64, "{seen} looks for {used} units of {allowance}");
            (far, over, used, seen)
        };
        let (far, over, used, seen) = look(WORK_ALLOWANCE);
        let every = 4_000 * 8_000 / LOOKED as u64;
        assert!(far.unwrap() && !over && used * 10 < every && used * 4 < WORK_ALLOWANCE, "{used} of {WORK_ALLOWANCE}, {every} for every edge at each step");
        // Most of what is paid for is looked at: nothing met, so nothing ended a walk early.
        assert!(seen * 2 > used * LOOKED as u64, "{seen} looks for {used} units");
        for part in 1..=20 {
            let (far, over, spent, _) = look(used * part / 21);
            assert!(far.is_err() && over && spent <= used * part / 21);
        }
    }

    #[test]
    fn translation_discovery_refuses_when_its_meter_is_exhausted() {
        let mut s = scene(&|_, _| {});
        let r = crate::registry().unwrap();
        let fill = s.map().unwrap().objects().iter().find(|o| matches!(o.payload(), Payload::FillArea(_))).unwrap().id();
        let before = s.map().unwrap().clone();
        call(&r, &mut s, "object.move", json!({"ids":[fill.raw()],"offset":[5,7]}));
        let after = s.map().unwrap();
        let preflight = count(after.objects().len()) * 2 + before.objects().changed_cost(after.objects());
        let mut work = Work::new(preflight);
        let error = Fills.discover(&before, after, &[], &mut work).unwrap_err();
        assert_eq!(error, over());
        let mut enough = Work::new(fantasymapcraft_engine::dependents::WORK_ALLOWANCE);
        assert!(Fills.discover(&before, after, &[], &mut enough).unwrap().iter().all(|c| !c.direct && !c.overflow), "a rigid translation must not re-scatter");
    }

    /// P2-1: an object moved from what a fill stays on to what it keeps off, the objects and
    /// every member list as a whole unchanged, makes the fill due; flattening the roles would not.
    #[test]
    fn an_object_moved_between_roles_makes_a_fill_due_though_no_object_changed() {
        use fantasymapcraft_doc::{FillSource, LayerId, SourceRole};
        let source = |role, layer: u64| FillSource { role, of: SourceRef::Layer(LayerId(id(layer))) };
        let (bound, avoid) = (source(SourceRole::Bound, 10), source(SourceRole::Avoid, 11));
        let old = Members { sources: vec![(avoid, vec![]), (bound, vec![id(5)])], ..Members::default() };
        let new = Members { sources: vec![(avoid, vec![id(5)]), (bound, vec![])], ..Members::default() };
        assert_eq!(old.all(), new.all(), "the same objects are read");
        assert!(due(&old, &new, &BTreeSet::new()), "yet the fill is due");
        assert!(!due(&old, &old, &BTreeSet::new()));
        assert!(due(&old, &old, &BTreeSet::from([id(5)])));
    }

    use fantasymapcraft_derive::{CancelToken, NoProgress};
    use fantasymapcraft_engine::{Authority, Caller, Registry, Session, Settled};

    fn call(r: &Registry, s: &mut Session, name: &str, p: Value) -> Value {
        r.invoke(s, name, p, &Authority::without_files(Caller::Mcp), &CancelToken::new(), &NoProgress).unwrap().value
    }

    // Existing small synthetic scenes explicitly retain the legacy document sizing.
    fn legacy_scene(s: Session) -> Session {
        let mut settings = s.map().unwrap().settings().clone();
        (settings.content_scale, settings.symbol_scale) = (None, None);
        Session::with_map(s.map().unwrap().with_settings(settings).unwrap(), s.look().cloned()).unwrap().with_packs(s.packs().iter().cloned())
    }

    /// A world map with land over (0, 0)–(400, 400) and the development packs, a small fill on it
    /// with the defaults by role (kept on land, off roads and water), and `then` drawn.
    fn scene(then: &dyn Fn(&Registry, &mut Session)) -> Session {
        let r = crate::registry().unwrap();
        let look = fantasymapcraft_engine::looks::development(fantasymapcraft_doc::MapKind::World).unwrap();
        let mut s = Session::new().with_look(look).with_packs(crate::packs::development_packs().unwrap());
        call(&r, &mut s, "map.new", json!({"kind":"world"}));
        s = legacy_scene(s);
        call(&r, &mut s, "land.fill_polygon", json!({"rings":[[[0,0],[400,0],[400,400],[0,400]]]}));
        then(&r, &mut s);
        call(&r, &mut s, "scatter.fill", json!({"polygon":[[[20,20],[60,20],[60,60],[20,60]]],"mix":[{"slot":"terrain.hill"}],"spacing":8,"seed":1}));
        s
    }

    /// The fills' step on `s`'s map and that map with more land far away (committed with no
    /// dependents), with `allowance`: whether a fill was switched off for its budget, and the step.
    fn stepped(s: &Session) -> impl Fn(u64) -> (bool, u64) + '_ {
        let (name, params) = ("land.fill_polygon", json!({"rings":[[[500,500],[520,500],[520,520],[500,520]]]}));
        let before = s.map().unwrap().clone();
        let engine = Registry::with_all_tools().unwrap();
        let mut copy = Session::with_map(before.clone(), None).unwrap();
        let (authority, cancel) = (Authority::without_files(Caller::Mcp), CancelToken::new());
        let call_ = fantasymapcraft_engine::Call { invocation: None, authority: &authority, cancel: &cancel, progress: &NoProgress };
        engine.admit(&mut copy, name, params, &call_).unwrap();
        let Some(Settled::Committed(c)) = copy.commit_next() else { panic!("it commits") };
        let after = copy.map().unwrap().clone();
        move |allowance| {
            let next = after.max_id().unwrap().raw() + 1;
            let input = fantasymapcraft_engine::dependents::StepInput {
                before: &before,
                after: &after,
                primary: &c.patches,
                tool: name,
                ids: IdBlock { next, end: next + fantasymapcraft_engine::DEPENDENT_IDS },
                limit: fantasymapcraft_engine::EDIT_LIMIT,
                packs: s.packs(),
                cancel: &CancelToken::new(),
                allowance,
            };
            let step = fantasymapcraft_engine::dependents::run(&Fills, input, &mut Default::default()).unwrap();
            let off = step.as_ref().is_some_and(|st| st.not_adapted.iter().any(|n| n["reason"] == json!("budget")));
            (off, step.map_or(0, |st| st.work))
        }
    }

    /// The least allowance at which no fill of `s` is switched off for its budget.
    fn least(s: &Session) -> u64 {
        least_of(&stepped(s))
    }

    /// The least allowance at which `run` switches no fill off for its budget.
    fn least_of(run: &dyn Fn(u64) -> (bool, u64)) -> u64 {
        let (mut lo, mut hi) = (1u64, fantasymapcraft_engine::dependents::WORK_ALLOWANCE);
        while lo < hi {
            let mid = lo + (hi - lo) / 2;
            if run(mid).0 { lo = mid + 1 } else { hi = mid }
        }
        lo
    }

    /// V-1: a river kept off is built only within what the step has left. With too little left,
    /// `lines` refuses it for its samples (`TooLong`) before any work, and the fill is switched
    /// off with the river unbuilt (a probe counts the vertices built for sources), whatever the
    /// allowance; with room, it is built.
    #[test]
    fn a_long_river_is_not_built_when_the_allowance_left_is_short() {
        let s = scene(&|r, s| {
            call(
                r,
                s,
                "river.draw",
                json!({"steps":[[10,64],[390,74]],"seed":3,"preset":{"amplitude":4,"wavelength":6,"mouth_width":2,"taper":0.5,"jaggedness":0.2}}),
            );
        });
        let map = s.map().unwrap();
        let line = map.objects().iter().find_map(|o| match o.payload() {
            Payload::Line(l) => Some(l.clone()),
            _ => None,
        });
        let size: usize = crate::line::built(map, &line.unwrap()).unwrap().rings().map(|g| g.points().len()).sum();
        assert!(size > 2_000, "a long river: {size} vertices");
        let step = stepped(&s);
        let run = |allowance: u64| {
            super::super::sources::BUILT.with(|b| b.set(0));
            super::super::sources::REFUSED.with(|r| *r.borrow_mut() = None);
            let (off, _) = step(allowance);
            let refused = super::super::sources::REFUSED.with(|r| r.borrow().clone());
            (off, super::super::sources::BUILT.with(std::cell::Cell::get), refused)
        };
        let mut reached = false;
        for allowance in (1..400).map(|k| k * 100) {
            let (off, built, refused) = run(allowance);
            if off {
                assert!(built < size, "allowance {allowance}: switched off after building the river ({built} vertices)");
            }
            if let Some(why) = refused {
                assert!(why.starts_with("TooLong"), "allowance {allowance}: the river is refused before any work, not by {why}");
                reached = true;
            }
        }
        assert!(reached, "some allowance let the plan reach the river and refuse it for its samples");
        let (off, built, _) = run(fantasymapcraft_engine::dependents::WORK_ALLOWANCE);
        assert!(!off && built >= size, "with room, the river is built: {built}");
    }

    /// Round 3 P2-1: a source route is built as its band alone: its dashes are never built, so the
    /// allowance a fill needs does not grow with them.
    #[test]
    fn a_source_routes_dashes_are_never_built_and_cost_nothing() {
        let roads = |dash: Value| {
            move |r: &Registry, s: &mut Session| {
                for k in 0..4 {
                    let y = 100 + 50 * k;
                    let steps: Vec<Value> = (0..60).map(|i| json!([10 + 6 * i, y + if i % 2 == 0 { 0 } else { 8 }])).collect();
                    call(r, s, "route.draw", json!({"class":"road","steps":steps,"style":{"casing":1.6,"fill":1.0,"dash":dash.clone()}}));
                }
            }
        };
        let dense = scene(&roads(json!({"width":0.25,"on":0.1,"off":0.1})));
        let sparse = scene(&roads(json!({"width":0.25,"on":40,"off":40})));
        super::super::super::line::DASHES.with(|d| d.set(0));
        let (needed_dense, needed_sparse) = (least(&dense), least(&sparse));
        assert_eq!(super::super::super::line::DASHES.with(std::cell::Cell::get), 0, "no dash is built for a source");
        assert!(needed_dense <= needed_sparse, "dense dashes need {needed_dense}, sparse ones {needed_sparse}");
    }

    /// Round 3 P2-2: discovery charges the changed scan at its exact cost, which follows the edit,
    /// not the map: with an allowance under the old per-object bound (six times the map's objects)
    /// but over what discovery really costs, the fill is read and re-derived, not switched off. On a
    /// map of 400,000 objects the old bound passed the whole step's allowance.
    #[test]
    fn discovery_on_a_map_of_many_objects_is_charged_what_it_costs_not_per_object() {
        // Two frozen forests of thousands of trees: many objects, nothing to re-arrange.
        let s = scene(&|r, s| {
            for (x0, x1) in [(100, 245), (245, 390)] {
                call(
                    r,
                    s,
                    "scatter.fill",
                    json!({"polygon":[[[x0,100],[x1,100],[x1,390],[x0,390]]],"mix":[{"slot":"terrain.hill"}],"spacing":2.5,"seed":2,"adapts":false}),
                );
            }
        });
        let objects = s.map().unwrap().objects().len() as u64;
        assert!(objects > 5_000, "{objects} objects");
        let needed = least(&s);
        assert!(needed < 5 * objects, "needs {needed}, under the old bound of {}", 6 * objects + 2);
        let (off, work) = stepped(&s)(5 * objects);
        assert!(!off && work <= 5 * objects);
    }

    /// AD1c: chunk-local bounds for painted regions (routes are bounded whole) give what each
    /// changed shape's whole bounds give, and both what deriving the whole fill gives (AD1a),
    /// edit after edit: roads drawn and edited (a middle step moved, a step added at an end), the
    /// coast eroded and grown by brush strokes, a pond painted, a river drawn and edited, trees
    /// moved and deleted by hand, and an edit far from the forest. The map, ids and all, is the
    /// same after each edit; local windows were used, and so were windows from whole bounds.
    #[test]
    fn local_bounds_equal_whole_bounds_and_the_whole_fill() {
        use fantasymapcraft_base::{Sample, Tool};
        use fantasymapcraft_brush_model::{BrushId, BrushRef, Device, Mode};
        use fantasymapcraft_doc::{CoreKind, PaintedKind};
        use fantasymapcraft_engine::{StrokeSession, StrokeStart, StrokeTarget};
        let stroke = |s: &mut Session, target: StrokeTarget, mode: Mode, at: (f64, f64)| {
            let start = StrokeStart {
                target,
                brush: BrushRef { id: BrushId::new("land-rough").unwrap(), version: 1 },
                mode,
                device: Device::Mouse,
                seed: None,
                roughness: None,
            };
            let ui = Authority::without_files(Caller::Ui);
            let mut st = StrokeSession::begin(s, start, &ui).unwrap();
            let pts: Vec<Sample> = (0..24)
                .map(|i| {
                    let (sin, cos) = fantasymapcraft_base::canon::canon_sin_cos(f64::from(i) / 23.0);
                    Sample {
                        t_ms: 8.0 * f64::from(i),
                        x: at.0 + 9.0 * cos,
                        y: at.1 + 9.0 * sin,
                        scale: 0.5,
                        pressure: None,
                        tilt: None,
                        twist: None,
                        tool: Tool::Mouse,
                    }
                })
                .collect();
            for c in pts.chunks(6) {
                st.push(s, c).unwrap();
            }
            st.seal(s).unwrap();
            let settled = s.settle();
            settled
                .into_iter()
                .map(|x| match x {
                    Settled::Committed(c) => c.outcome.value,
                    other => panic!("{other:?}"),
                })
                .collect::<Vec<_>>()
        };
        type Step = Box<dyn Fn(&Registry, &mut Session, u64, u64) -> Vec<Value>>;
        let one = |v: Value| vec![v];
        let steps: Vec<(&str, Step)> = vec![
            (
                "road",
                Box::new(move |r, s, _, _| one(call(r, s, "route.draw", json!({"class":"road","steps":[[10,150],[100,140],[200,150],[300,160],[390,150]]})))),
            ),
            (
                "road step moved",
                Box::new(move |r, s, _, _| {
                    let id = s.map().unwrap().objects().iter().find(|o| matches!(o.payload(), Payload::Line(_))).unwrap().id().raw();
                    one(call(r, s, "route.edit", json!({"id":id,"steps":[{"move":{"index":2,"x":200,"y":120}}]})))
                }),
            ),
            (
                "road step added",
                Box::new(move |r, s, _, _| {
                    let id = s.map().unwrap().objects().iter().find(|o| matches!(o.payload(), Payload::Line(_))).unwrap().id().raw();
                    one(call(r, s, "route.edit", json!({"id":id,"steps":[{"insert":{"at":5,"x":395,"y":200}}]})))
                }),
            ),
            ("coast eroded", Box::new(move |_, s, land, _| stroke(s, StrokeTarget::Object(ObjectId::from_raw(land).unwrap()), Mode::Remove, (398.0, 60.0)))),
            ("coast grown", Box::new(move |_, s, land, _| stroke(s, StrokeTarget::Object(ObjectId::from_raw(land).unwrap()), Mode::Add, (402.0, 260.0)))),
            (
                "pond",
                Box::new(move |_, s, _, _| {
                    stroke(s, StrokeTarget::New { kind: PaintedKind::Region, core: CoreKind::WorldWater, layer: None }, Mode::Add, (300.0, 300.0))
                }),
            ),
            (
                "pond grown",
                Box::new(move |_, s, _, _| {
                    let pond = s.map().unwrap().layer(CoreKind::WorldWater).unwrap().nodes.iter().flat_map(|n| n.objects().iter().copied()).next().unwrap();
                    stroke(s, StrokeTarget::Object(pond), Mode::Add, (322.0, 305.0))
                }),
            ),
            ("river", Box::new(move |r, s, _, _| one(call(r, s, "river.draw", json!({"steps":[[250,390],[260,300],[240,210]],"seed":4}))))),
            (
                "hand",
                Box::new(move |r, s, _, fill| {
                    let trees: Vec<(u64, (f64, f64))> = s
                        .map()
                        .unwrap()
                        .objects()
                        .iter()
                        .filter_map(|o| match o.payload() {
                            Payload::Instance { area: Some((f, _)), placement, xform, .. } if f.raw() == fill && *placement == Default::default() => {
                                let (x, y) = xform.point().to_mu();
                                Some((o.id().raw(), (x.0, y.0)))
                            }
                            _ => None,
                        })
                        .collect();
                    let ids: Vec<u64> = trees.iter().map(|t| t.0).collect();
                    // One tree moved next to another: the other makes room.
                    let (a, b) = (trees[trees.len() / 3], trees[trees.len() / 3 + 1]);
                    let by = [b.1.0 - a.1.0 + 1.0, b.1.1 - a.1.1];
                    let mut out = one(call(r, s, "object.transform", json!({"ids":[a.0],"move_by":by})));
                    out.push(call(r, s, "object.delete", json!({"ids":[ids[ids.len() / 2]]})));
                    out
                }),
            ),
            ("far road", Box::new(move |r, s, _, _| one(call(r, s, "route.draw", json!({"class":"road","steps":[[900,900],[950,920]]}))))),
            (
                // #894's review: the last roads the fill keeps off go, and their swept strips fill again.
                "roads deleted",
                Box::new(move |r, s, _, _| {
                    let map = s.map().unwrap();
                    let ids: Vec<u64> = map.objects().iter().filter(|o| super::super::sources::is_route(map, o.id())).map(|o| o.id().raw()).collect();
                    assert!(!ids.is_empty());
                    one(call(r, s, "object.delete", json!({ "ids": ids })))
                }),
            ),
        ];
        let run = |mode: Bounds| {
            BOUNDS.with(|b| b.set(mode));
            let r = crate::registry().unwrap();
            let look = fantasymapcraft_engine::looks::development(fantasymapcraft_doc::MapKind::World).unwrap();
            let mut s = Session::new().with_look(look).with_packs(crate::packs::development_packs().unwrap());
            call(&r, &mut s, "map.new", json!({"kind":"world"}));
            s = legacy_scene(s);
            let land = call(&r, &mut s, "land.fill_polygon", json!({"rings":[[[0,0],[400,0],[400,400],[0,400]]]}))["bounds"].clone();
            assert!(land.is_object());
            let land = s.map().unwrap().objects().iter().find(|o| matches!(o.payload(), Payload::Painted { .. })).unwrap().id().raw();
            let fill = call(
                &r,
                &mut s,
                "scatter.fill",
                json!({"polygon":[[[20,20],[620,20],[620,580],[20,580]]],"mix":[{"slot":"terrain.hill"}],"spacing":6,"seed":7}),
            )["fill"]
                .as_u64()
                .unwrap();
            let mut seen = Vec::new();
            for (what, step) in &steps {
                let outs = step(&r, &mut s, land, fill);
                let windows: Vec<String> = outs
                    .iter()
                    .flat_map(|v| v["adapted"].as_array().cloned().unwrap_or_default())
                    .map(|a| a["window"].as_str().unwrap_or("").to_owned())
                    .collect();
                seen.push((*what, s.map().unwrap().semantic_hash(), windows));
            }
            BOUNDS.with(|b| b.set(Bounds::Local));
            seen
        };
        let local = run(Bounds::Local);
        let whole_bounds = run(Bounds::Whole);
        let whole = run(Bounds::None);
        for ((l, w), a) in local.iter().zip(&whole_bounds).zip(&whole) {
            assert_eq!(l.1, w.1, "{}: chunk bounds differ from whole bounds", l.0);
            assert_eq!(l.1, a.1, "{}: a window differs from the whole fill", l.0);
        }
        let used = |seen: &[(&str, _, Vec<String>)], what: &str| seen.iter().find(|x| x.0 == what).is_some_and(|x| x.2.iter().any(|w| w == "local"));
        for what in ["road", "road step moved", "road step added", "coast eroded", "coast grown", "pond", "pond grown", "hand"] {
            assert!(used(&local, what), "{what}: no local window: {local:?}");
        }
        assert!(whole.iter().all(|x| x.2.iter().all(|w| w == "whole")));
    }

    /// #894's review: while a fill keeps off a road, its window grows by how far its symbols are
    /// drawn, which only its plan knows; when the last road it keeps off goes, nothing would grow
    /// it, so the fill is derived whole. With a road left, the window stays. One whose symbols keep off by their outlines
    /// grows its window always, and is worked out in one either way, as deriving it whole gives it.
    #[test]
    fn deleting_the_last_road_a_fill_keeps_off_derives_it_whole() {
        let r = crate::registry().unwrap();
        let look = fantasymapcraft_engine::looks::development(fantasymapcraft_doc::MapKind::World).unwrap();
        let mut s = Session::new().with_look(look).with_packs(crate::packs::development_packs().unwrap());
        call(&r, &mut s, "map.new", json!({"kind":"world"}));
        s = legacy_scene(s);
        call(&r, &mut s, "land.fill_polygon", json!({"rings":[[[0,0],[400,0],[400,400],[0,400]]]}));
        let fill = call(
            &r,
            &mut s,
            "scatter.fill",
            json!({"polygon":[[[20,20],[620,20],[620,580],[20,580]]],"mix":[{"slot":"terrain.hill"}],"spacing":6,"seed":7}),
        )["fill"]
            .as_u64()
            .unwrap();
        let road = |s: &mut Session, y: i64| call(&r, s, "route.draw", json!({"class":"road","steps":[[10, y],[390, y]]}))["ids"]["object"].as_u64().unwrap();
        let (a, b) = (road(&mut s, 120), road(&mut s, 260));
        let id = ObjectId::from_raw(fill).unwrap();
        let with = |s: &Session, recipe: u32| {
            let map = s.map().unwrap();
            let Payload::FillArea(area) = map.object(id).unwrap().payload() else { panic!("a fill") };
            let content =
                ObjectContent { payload: Payload::FillArea(FillArea { recipe_version: recipe, ..area.clone() }), ..map.object(id).unwrap().content().clone() };
            let map = map.with_object(id, content, &mut Default::default()).unwrap();
            Session::with_map(map, None).unwrap().with_packs(s.packs().to_vec())
        };
        let mut new = with(&s, fantasymapcraft_doc::object::FILL_BY_OUTLINE);
        let mut s = with(&s, 1);
        let dirty = |s: &mut Session, id: u64| {
            let before = s.map().unwrap().clone();
            call(&r, s, "object.delete", json!({ "ids": [id] }));
            let mut work = Work::new(fantasymapcraft_engine::dependents::WORK_ALLOWANCE);
            let found = Fills.discover(&before, s.map().unwrap(), s.packs(), &mut work).unwrap();
            found.into_iter().find(|c| c.id.raw() == fill).unwrap().dirty
        };
        assert!(dirty(&mut s, a).is_some(), "a road left: worked out in a window");
        assert!(dirty(&mut s, b).is_none(), "the last road gone: derived whole");
        assert!(dirty(&mut new, a).is_some() && dirty(&mut new, b).is_some());
        let again = call(&r, &mut new, "scatter.rederive", json!({ "fill": fill }));
        assert!(again["created"] == json!(0) && again["updated"] == json!(0) && again["removed"] == json!([]), "{again}");
    }

    /// Codex verify finding 2, as ruled: a route's bounds are whole by design, so a window does
    /// not rest on how far the band's boolean carries a change. A road of hairpins that cross
    /// each other at shallow angles (near-degenerate crossings the boolean splits and snaps round
    /// after round), its last step moved far from them: both bands, every vertex, lie in the
    /// dirty bounds, and the window gives what deriving the whole fill gives.
    #[test]
    fn a_road_of_near_degenerate_crossings_edited_far_from_them_is_bounded_whole() {
        let hairpins = json!([[40, 80], [300, 80.5], [40, 81.1], [300, 81.4], [40, 82.2], [300, 82.3], [40, 83.5], [60, 200], [150, 330]]);
        let run = |mode: Bounds| {
            BOUNDS.with(|b| b.set(mode));
            let r = crate::registry().unwrap();
            let look = fantasymapcraft_engine::looks::development(fantasymapcraft_doc::MapKind::World).unwrap();
            let mut s = Session::new().with_look(look).with_packs(crate::packs::development_packs().unwrap());
            call(&r, &mut s, "map.new", json!({"kind":"world"}));
            s = legacy_scene(s);
            call(&r, &mut s, "land.fill_polygon", json!({"rings":[[[0,0],[400,0],[400,400],[0,400]]]}));
            call(&r, &mut s, "scatter.fill", json!({"polygon":[[[20,20],[620,20],[620,580],[20,580]]],"mix":[{"slot":"terrain.hill"}],"spacing":6,"seed":5}));
            let road = call(&r, &mut s, "route.draw", json!({"class":"road","steps":hairpins}))["ids"]["object"].as_u64().unwrap();
            let before = s.map().unwrap().clone();
            let out = call(&r, &mut s, "route.edit", json!({"id":road,"steps":[{"move":{"index":8,"x":160,"y":335}}]}));
            BOUNDS.with(|b| b.set(Bounds::Local));
            (before, s.map().unwrap().clone(), ObjectId::from_raw(road).unwrap(), out["adapted"][0]["window"].clone())
        };
        let (before, after, road, window) = run(Bounds::Local);
        assert_eq!(window, json!("local"), "the edit is worked out in a window");
        let mut work = Work::new(fantasymapcraft_engine::dependents::WORK_ALLOWANCE);
        let dirty = changed_bounds((&before, &after), road, false, &mut Metered { work: &mut work, over: false }).unwrap();
        for map in [&before, &after] {
            let Some(Payload::Line(line)) = map.object(road).map(|o| o.payload()) else { panic!("the road") };
            let band = crate::line::band_within(map, line, &crate::line::budget()).unwrap();
            for q in band.rings().flat_map(|g| g.points().iter().copied()) {
                assert!(dirty.iter().any(|d| d.contains(q)), "{q:?} of the band lies outside the dirty bounds {dirty:?}");
            }
        }
        let (_, whole, _, whole_window) = run(Bounds::None);
        assert_eq!(whole_window, json!("whole"));
        assert_eq!(after.semantic_hash(), whole.semantic_hash(), "the window differs from the whole fill");
    }

    /// Proof 2's extra path (review finding 11): an instance taken away outright, with no
    /// override and without its fill being written (a raw removal; a paste or duplicate adds one
    /// the same way), makes its fill due, so the fill stays settled: the step puts a tree back in
    /// that slot.
    #[test]
    fn an_instance_removed_outright_is_put_back_as_the_fill_adapts() {
        let s = scene(&|_, _| {});
        let before = s.map().unwrap().clone();
        let (gone, slot) = before
            .objects()
            .iter()
            .find_map(|o| match o.payload() {
                Payload::Instance { area: Some((_, slot)), placement, .. } if *placement == Default::default() => Some((o.id(), *slot)),
                _ => None,
            })
            .unwrap();
        let after = before.without_object(gone).unwrap();
        let next = before.max_id().unwrap().raw() + 1;
        let input = fantasymapcraft_engine::dependents::StepInput {
            before: &before,
            after: &after,
            primary: &[Patch::ObjectRemove { id: gone }],
            tool: "object.remove",
            ids: IdBlock { next, end: next + fantasymapcraft_engine::DEPENDENT_IDS },
            limit: fantasymapcraft_engine::EDIT_LIMIT,
            packs: s.packs(),
            cancel: &CancelToken::new(),
            allowance: fantasymapcraft_engine::dependents::WORK_ALLOWANCE,
        };
        let step = fantasymapcraft_engine::dependents::run(&Fills, input, &mut Default::default()).unwrap().expect("the fill is due");
        let put_back = step.patches.iter().any(
            |p| matches!(p, Patch::ObjectInsert { content, .. } if matches!(&content.payload, Payload::Instance { area: Some((_, k)), .. } if *k == slot)),
        );
        assert!(put_back, "{:?}", step.adapted);
    }

    /// Review finding 10: a hand move in a small forest, whose window costs more than deriving the
    /// forest whole, re-arranges within the allowance the whole fill needs: a window that runs out
    /// falls back, its work not charged twice, so one moved tree switches a forest off only when
    /// deriving it whole does not fit either.
    #[test]
    fn a_window_that_falls_back_needs_no_more_than_the_whole_fill() {
        let s = scene(&|_, _| {});
        let before = s.map().unwrap().clone();
        let o = before
            .objects()
            .iter()
            .find(|o| matches!(o.payload(), Payload::Instance { area: Some(_), placement, .. } if *placement == Default::default()))
            .unwrap();
        let mut content = o.content().clone();
        if let Payload::Instance { xform, placement, .. } = &mut content.payload {
            xform.x += 3 * 1024;
            placement.moved = true;
        }
        let mut bk = fantasymapcraft_doc::Bookkeeping::default();
        bk.ids.raise_floor(before.max_id().unwrap().raw() + 1);
        let after = before.with_object(o.id(), content.clone(), &mut bk).unwrap();
        let primary = [Patch::ObjectReplace { id: o.id(), content }];
        let run = |allowance: u64| {
            let next = after.max_id().unwrap().raw() + 1;
            let input = fantasymapcraft_engine::dependents::StepInput {
                before: &before,
                after: &after,
                primary: &primary,
                tool: "object.transform",
                ids: IdBlock { next, end: next + fantasymapcraft_engine::DEPENDENT_IDS },
                limit: fantasymapcraft_engine::EDIT_LIMIT,
                packs: s.packs(),
                cancel: &CancelToken::new(),
                allowance,
            };
            let step = fantasymapcraft_engine::dependents::run(&Fills, input, &mut Default::default()).unwrap();
            let off = step.as_ref().is_some_and(|st| st.not_adapted.iter().any(|n| n["reason"] == json!("budget")));
            (off, step.map_or(0, |st| st.work))
        };
        let local = least_of(&run);
        BOUNDS.with(|b| b.set(Bounds::None));
        let whole = least_of(&run);
        BOUNDS.with(|b| b.set(Bounds::Local));
        assert!(local <= whole, "the fallback needs {local}, the whole fill {whole}");
    }

    /// Topological order with the least id first, cycles grouped with what reads them.
    #[test]
    fn fills_are_ordered_upstream_first_and_cycles_carry_what_reads_them() {
        let up: BTreeMap<ObjectId, Vec<ObjectId>> =
            [(id(1), vec![id(5)]), (id(2), vec![]), (id(3), vec![id(4)]), (id(4), vec![id(3)]), (id(5), vec![id(2)]), (id(6), vec![id(4)]), (id(7), vec![])]
                .into_iter()
                .collect();
        let got = order(&up, &BTreeSet::new());
        let flat: Vec<u64> = got.iter().flat_map(|(_, m)| m.iter().map(|i| i.raw())).collect();
        assert_eq!(flat, vec![2, 3, 4, 5, 1, 6, 7]);
        let group = |n: u64| got.iter().find(|(_, m)| m.contains(&id(n))).and_then(|(g, _)| *g);
        assert!(group(3).is_some() && group(3) == group(4) && group(6) == group(3), "{got:?}");
        assert!(group(1).is_none() && group(2).is_none() && group(7).is_none());
    }
}
