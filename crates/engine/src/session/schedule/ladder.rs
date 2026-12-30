//! The prefix checkpoints of land objects (P1b-O5b; `region::Checkpoints`): what a deep edit
//! replays from instead of the base, kept per object by the session, never in the document, the
//! history or the journal.
//!
//! **Fed** by commits: a land stroke that appended an entry onto the set's top checkpoint (the
//! fold of the stack beneath, the very outline it was applied to) makes the committed outline the
//! new top (`Checkpoints::appended`, thinned to one per power-of-two depth), and a deep edit hands
//! back the set its replay brought up to the edited stack. Only folds are held: a loaded outline is
//! not known to be one, so it seeds nothing until the object's first deep edit replays it. **Kept honest** by keys: a checkpoint is
//! used only when its key is the key of the stack's own prefix (`region::deep_edit` checks it, and
//! `stroke::edit_entry` drops the stale ones first), so an undo, a redo, a rebase or any other
//! edit since never makes a replay wrong, only longer. An object that is gone, or no longer land,
//! loses its set. **Counted** by address with the looks ([`super::hold`]), and evicted before
//! them, the least recently fed first ([`super::State::evict_sparing`]). Load starts with none.

use fantasymapcraft_base::ObjectId;
use fantasymapcraft_brush_model::Outline;
use fantasymapcraft_doc::{Map, PaintedKind, Payload};
use fantasymapcraft_region::Checkpoints;

use super::State;
use super::hold::{Held, Holding};
use crate::rekey::Remap;
use crate::tx::LadderStep;

impl State {
    /// After a commit whose committed map is `map` (`remap` re-keyed its provisional ids): applies
    /// its `steps`, then drops the sets of objects that are no longer land objects of `map`.
    pub(crate) fn commit_ladders(&mut self, steps: &[LadderStep], before: Option<&Map>, map: Option<&Map>, remap: &Remap) {
        // A set over a base the object no longer has (a settle, its undo or redo, P1b-T4) can
        // never be used again (keys chain from the base's): dropped now, so its memory goes at
        // once; a settle's own set over its new base is put in by its step below.
        if !self.ladders.is_empty() {
            fn base_of(o: &fantasymapcraft_doc::Object) -> Option<&fantasymapcraft_brush_model::Base> {
                match o.payload() {
                    Payload::Painted { painted, .. } => painted.base.as_ref(),
                    _ => None,
                }
            }
            let moved: Vec<ObjectId> = self
                .ladders
                .keys()
                .copied()
                .filter(|&id| match (before.and_then(|m| m.object(id)), map.and_then(|m| m.object(id))) {
                    (Some(a), Some(b)) => !std::sync::Arc::ptr_eq(a, b) && base_of(a) != base_of(b),
                    _ => false,
                })
                .collect();
            for id in moved {
                self.ladders.remove(&id);
                self.ladder_used.remove(&id);
            }
        }
        for step in steps {
            let object = remap.id(step.object());
            let Some(painted) = map.and_then(|m| m.object(object)).and_then(|o| match o.payload() {
                Payload::Painted { kind: PaintedKind::Region, painted } => Some(painted),
                _ => None,
            }) else {
                continue;
            };
            self.ladder_clock = self.ladder_clock.saturating_add(1);
            self.ladder_used.insert(object, self.ladder_clock);
            match step {
                LadderStep::Edited { checkpoints, .. } => {
                    // Brought up to the stack as committed, its handles recorded (D146 PR 2).
                    let mut set = checkpoints.clone();
                    let base = painted.base.as_ref().map_or_else(Outline::empty, |b| b.outline.clone());
                    set.set_stack(&base, &painted.entries);
                    self.ladders.insert(object, set);
                }
                LadderStep::Appended { context, .. } => {
                    let n = painted.entries.len();
                    // Keyed as a deep edit keys it: the entry as committed (D146 PR 3).
                    let Some(key) = painted.entries.last().and_then(|e| crate::stroke::keyed(e, context).ok()) else { continue };
                    let base = painted.base.as_ref().map_or_else(Outline::empty, |b| b.outline.clone());
                    // The outline the stroke was applied to: the object's before the commit (none
                    // for a new object, whose stack beneath is empty).
                    let beneath = match before.and_then(|m| m.object(object)) {
                        Some(o) => match o.payload() {
                            Payload::Painted { kind: PaintedKind::Region, painted } => Some((painted.entries.len(), painted.outline.clone())),
                            _ => None,
                        },
                        None => Some((0, Outline::empty())),
                    };
                    let ladder = self.ladders.entry(object).or_insert_with(|| Checkpoints::new(&base));
                    // Whatever the set held above the stack beneath the new entry is gone (an undo
                    // before this stroke).
                    ladder.invalidate_from(n.saturating_sub(1));
                    // The new top is a fold only when what the stroke was applied to is one: the
                    // set's top checkpoint of the stack beneath, the very outline (or, beneath the
                    // first entry, the base). A loaded outline is not known to be the fold of its
                    // stack (one stored before `geom`'s pairing rule is not), so it seeds nothing:
                    // the object's first deep edit replays from the base and starts the set (review
                    // of O5b, P2).
                    let backed = beneath.is_some_and(|(m, outline)| m + 1 == n && is_top_fold(ladder, m, &outline, &base));
                    if backed {
                        ladder.appended_keyed(&key, &painted.outline);
                        ladder.set_stack(&base, &painted.entries);
                    }
                }
            }
        }
        if !self.ladders.is_empty() {
            let land =
                |id: &ObjectId| map.and_then(|m| m.object(*id)).is_some_and(|o| matches!(o.payload(), Payload::Painted { kind: PaintedKind::Region, .. }));
            self.ladders.retain(|id, _| land(id));
            let ladders = &self.ladders;
            self.ladder_used.retain(|id, _| ladders.contains_key(id));
        }
        self.ladders_charge = self.ladders_held();
    }

    /// What the sets keep alive: each checkpoint's outline, node by node (shared with the maps,
    /// the history and the looks where they hold the same nodes), counted afresh. The scheduler's
    /// charge reads it as counted when the sets last changed ([`State::ladders_charge`], F1).
    pub(super) fn ladders_held(&self) -> Held {
        let mut h = Holding::default();
        for ladder in self.ladders.values() {
            h.add(&ladder_held(ladder));
        }
        h.freeze_kept(false)
    }

    /// Drops the least recently fed set, taking what only it held out of `union`; whether there
    /// was one.
    pub(super) fn evict_ladder(&mut self, union: &mut Held) -> bool {
        let Some((&id, _)) = self.ladder_used.iter().min_by_key(|(id, t)| (**t, **id)) else {
            if self.ladders.pop_first().is_none() {
                return false;
            }
            self.recharge_ladders(union);
            return true;
        };
        self.ladder_used.remove(&id);
        self.ladders.remove(&id);
        self.recharge_ladders(union);
        true
    }

    /// Counts the sets again after one went, putting the new count in `union` for the old.
    fn recharge_ladders(&mut self, union: &mut Held) {
        let new = self.ladders_held();
        let old = std::mem::replace(&mut self.ladders_charge, new);
        union.remove(&old);
        union.add(&self.ladders_charge);
    }
}

/// Whether `outline` is the fold of the first `len` operations as `ladder` holds it: its top
/// checkpoint of that length, the same allocation or equal; for no operation, the base.
fn is_top_fold(ladder: &Checkpoints, len: usize, outline: &Outline, base: &Outline) -> bool {
    if ladder.len() != len {
        return false;
    }
    if len == 0 {
        return outline == base;
    }
    ladder
        .kept()
        .last()
        .filter(|c| c.len == len)
        .is_some_and(|c| std::sync::Arc::ptr_eq(c.outline.shared_index(), outline.shared_index()) || c.outline == *outline)
}

/// One set's outlines, node by node.
pub(super) fn ladder_held(ladder: &Checkpoints) -> Holding {
    let mut h = Holding::default();
    for o in ladder.outlines() {
        h.outline(o);
    }
    // The stack it was brought up to, by handle (D146 PR 2): its list, and its entries and base by
    // address (shared with the maps that hold them).
    if let Some((base, entries)) = ladder.stack() {
        h.owned = h.owned.saturating_add(std::mem::size_of_val(entries) as u64);
        for e in entries {
            h.at(e.addr(), e.bytes());
        }
        h.outline(base);
    }
    // The base it was made over, kept so its allocation names it (D146 PR 3).
    if let Some(base) = ladder.base_outline() {
        h.outline(base);
    }
    h
}

#[cfg(test)]
mod tests {
    use fantasymapcraft_base::{CommandId, Limits, MapId, ObjectId, Seed};
    use fantasymapcraft_brush_model::{BrushId, BrushRef, Entry, Mode, Outline, Painted, PolygonEntry};
    use fantasymapcraft_doc::{Bookkeeping, CoreKind, Map, MapKind, MapMeta, ObjectContent, PaintedKind, Payload};
    use fantasymapcraft_geom::{BooleanBudget, GridPoint, GridRect, MultiPolygon};
    use fantasymapcraft_region::{Checkpoints, RegionBudget, StackOp, stack_apply};

    use super::super::State;
    use crate::rekey::Remap;

    /// A commit drops the prefix checkpoints of an object that is no longer a land object of the
    /// committed map (deleted), and keeps those of one that still is.
    #[test]
    fn a_deleted_objects_checkpoints_are_dropped_at_commit() {
        let limits = Limits::default();
        let mut bk = Bookkeeping::default();
        let extent = GridRect::new(GridPoint::new(-(1 << 20), -(1 << 20)), GridPoint::new(1 << 20, 1 << 20));
        let meta = MapMeta {
            id: MapId::from_bytes([7; 16]),
            kind: MapKind::World,
            title: "Test".into(),
            extent,
            seed: Seed(42),
            grid: None,
            min_feature_mu: 0.5,
            limits,
        };
        let map = Map::new(meta, &mut bk).unwrap();
        let entry = bk.ids.allocate().unwrap();
        let ring = [(0, 0), (90_000, 0), (90_000, 90_000), (0, 90_000)].map(|(x, y)| GridPoint::new(x, y)).to_vec();
        let body = MultiPolygon::from_loops(&[ring], &limits, &BooleanBudget::default()).unwrap();
        let outline = stack_apply(&Outline::empty(), &body, Mode::Add, entry, &limits, &RegionBudget::default()).unwrap().outline;
        let fill = Entry::polygon(PolygonEntry {
            id: entry,
            brush: BrushRef { id: BrushId::new("land.fill").unwrap(), version: 1 },
            seed: Seed(9),
            mode: Mode::Add,
            body: body.clone(),
            tips: None,
        })
        .unwrap();
        let content = ObjectContent::new(
            "Area",
            Payload::Painted { kind: PaintedKind::Region, painted: Painted { base: None, entries: vec![fill], outline: outline.clone() } },
        );
        let (map, kept) = map.with_new_object(CoreKind::WorldLand, None, content, &mut bk).unwrap();
        let gone = ObjectId::from_raw(kept.raw() + 100).unwrap();
        let mut set = Checkpoints::new(&Outline::empty());
        set.appended(&StackOp::Body { body: &body, mode: Mode::Add, owner: entry, budget: RegionBudget::default() }, &outline);
        let mut state = State::default();
        state.ladders.insert(kept, set.clone());
        state.ladders.insert(gone, set);
        state.ladder_used.insert(gone, 1);
        state.commit_ladders(&[], None, Some(&map), &Remap::new(&[], CommandId::new(1).unwrap()));
        assert!(state.ladders.contains_key(&kept), "the land object's checkpoints were dropped");
        assert!(!state.ladders.contains_key(&gone) && !state.ladder_used.contains_key(&gone), "a deleted object's checkpoints were kept");
    }

    /// Review of O5b, P2 (the addendum): a commit appending a land stroke adds a checkpoint only
    /// on an outline the set holds as the fold of the stack beneath (its top, the very outline);
    /// on another outline of that stack (one loaded, or restored by an undo) it adds none.
    #[test]
    fn an_append_adds_a_checkpoint_only_onto_the_fold_it_holds() {
        let limits = Limits::default();
        let extent = GridRect::new(GridPoint::new(-(1 << 20), -(1 << 20)), GridPoint::new(1 << 20, 1 << 20));
        let meta = MapMeta {
            id: MapId::from_bytes([7; 16]),
            kind: MapKind::World,
            title: "Test".into(),
            extent,
            seed: Seed(42),
            grid: None,
            min_feature_mu: 0.5,
            limits,
        };
        let mut bk = Bookkeeping::default();
        let empty = Map::new(meta, &mut bk).unwrap();
        let (a, b) = (bk.ids.allocate().unwrap(), bk.ids.allocate().unwrap());
        let square = |x: i64| {
            let ring = [(x, 0), (x + 90_000, 0), (x + 90_000, 90_000), (x, 90_000)].map(|(x, y)| GridPoint::new(x, y)).to_vec();
            MultiPolygon::from_loops(&[ring], &limits, &BooleanBudget::default()).unwrap()
        };
        let fill = |id, body: &MultiPolygon| {
            Entry::polygon(PolygonEntry {
                id,
                brush: BrushRef { id: BrushId::new("land.fill").unwrap(), version: 1 },
                seed: Seed(9),
                mode: Mode::Add,
                body: body.clone(),
                tips: None,
            })
            .unwrap()
        };
        let (first, second) = (square(0), square(200_000));
        let fold = stack_apply(&Outline::empty(), &first, Mode::Add, a, &limits, &RegionBudget::default()).unwrap().outline;
        let mut set = Checkpoints::new(&Outline::empty());
        set.appended(&StackOp::Body { body: &first, mode: Mode::Add, owner: a, budget: RegionBudget::default() }, &fold);
        // The stack beneath as stored: its fold, or another outline of the same entry.
        let other = stack_apply(&fold, &square(-200_000), Mode::Add, a, &limits, &RegionBudget::default()).unwrap().outline;
        for (beneath, expected) in [(fold.clone(), 2), (other, 1)] {
            let object = |bk: &mut Bookkeeping, entries: Vec<Entry>, outline: Outline| {
                let content = ObjectContent::new("Area", Payload::Painted { kind: PaintedKind::Region, painted: Painted { base: None, entries, outline } });
                empty.with_new_object(CoreKind::WorldLand, None, content, bk).unwrap()
            };
            let (before, id) = object(&mut bk.clone(), vec![fill(a, &first)], beneath.clone());
            let after_outline = stack_apply(&beneath, &second, Mode::Add, b, &limits, &RegionBudget::default()).unwrap().outline;
            let (after, same) = object(&mut bk.clone(), vec![fill(a, &first), fill(b, &second)], after_outline);
            assert_eq!(id, same);
            let mut state = State::default();
            state.ladders.insert(id, set.clone());
            let step = crate::tx::LadderStep::Appended { object: id, context: [0; 32] };
            state.commit_ladders(&[step], Some(&before), Some(&after), &Remap::new(&[], CommandId::new(1).unwrap()));
            let kept = state.ladders.get(&id).map(|l| l.kept().iter().map(|c| c.len).collect::<Vec<_>>()).unwrap_or_default();
            assert_eq!(kept.iter().max().copied().unwrap_or(0), expected, "checkpoints {kept:?}");
        }
    }

    /// P1b-T4: a commit that changes a land object's base (a settle, its undo or redo) drops the
    /// object's set at once, so what only it kept alive is no longer charged; a commit that keeps
    /// the base keeps it; and a settle's own set over its new base (its step) is what stays.
    #[test]
    fn a_set_is_dropped_when_its_objects_base_changes() {
        let limits = Limits::default();
        let mut bk = Bookkeeping::default();
        let extent = GridRect::new(GridPoint::new(-(1 << 20), -(1 << 20)), GridPoint::new(1 << 20, 1 << 20));
        let meta = MapMeta {
            id: MapId::from_bytes([7; 16]),
            kind: MapKind::World,
            title: "Test".into(),
            extent,
            seed: Seed(42),
            grid: None,
            min_feature_mu: 0.5,
            limits,
        };
        let empty = Map::new(meta, &mut bk).unwrap();
        let entry = bk.ids.allocate().unwrap();
        let ring = [(0, 0), (90_000, 0), (90_000, 90_000), (0, 90_000)].map(|(x, y)| GridPoint::new(x, y)).to_vec();
        let body = MultiPolygon::from_loops(&[ring], &limits, &BooleanBudget::default()).unwrap();
        let outline = stack_apply(&Outline::empty(), &body, Mode::Add, entry, &limits, &RegionBudget::default()).unwrap().outline;
        let fill = Entry::polygon(PolygonEntry {
            id: entry,
            brush: BrushRef { id: BrushId::new("land.fill").unwrap(), version: 1 },
            seed: Seed(9),
            mode: Mode::Add,
            body: body.clone(),
            tips: None,
        })
        .unwrap();
        let painted = Painted { base: None, entries: vec![fill.clone()], outline: outline.clone() };
        let content = |p: Painted| ObjectContent::new("Area", Payload::Painted { kind: PaintedKind::Region, painted: p });
        let (before, id) = empty.with_new_object(CoreKind::WorldLand, None, content(painted.clone()), &mut bk).unwrap();
        // The same stack renamed (a seed changed), and the stack settled: its base set.
        let reseeded = Entry::polygon(PolygonEntry {
            id: entry,
            brush: BrushRef { id: BrushId::new("land.fill").unwrap(), version: 1 },
            seed: Seed(10),
            mode: Mode::Add,
            body: body.clone(),
            tips: None,
        })
        .unwrap();
        let kept = before.with_object(id, content(Painted { entries: vec![reseeded], ..painted.clone() }), &mut bk).unwrap();
        let renamed = outline.with_owners(&|_| fantasymapcraft_brush_model::Owner::BaseRun(entry));
        let run = fantasymapcraft_brush_model::BaseRun::new(fantasymapcraft_brush_model::BaseRunContent {
            id: entry,
            brush: BrushRef { id: BrushId::new("land.fill").unwrap(), version: 1 },
            seed: Seed(9),
            overrides: Default::default(),
            channels: Vec::new(),
            settled: None,
        })
        .unwrap();
        let base = fantasymapcraft_brush_model::Base { outline: renamed.clone(), runs: vec![run] };
        let settled = before.with_object(id, content(Painted { base: Some(base), entries: Vec::new(), outline: renamed }), &mut bk).unwrap();
        let mut set = Checkpoints::new(&Outline::empty());
        set.appended(&StackOp::Body { body: &body, mode: Mode::Add, owner: entry, budget: RegionBudget::default() }, &outline);
        let remap = Remap::new(&[], CommandId::new(1).unwrap());
        let mut state = State::default();
        state.ladders.insert(id, set.clone());
        state.ladder_used.insert(id, 1);
        state.commit_ladders(&[], Some(&before), Some(&kept), &remap);
        assert!(state.ladders.contains_key(&id), "a commit that keeps the base keeps the set");
        assert!(!state.ladders_held().addresses().is_empty());
        state.commit_ladders(&[], Some(&kept), Some(&settled), &remap);
        assert!(!state.ladders.contains_key(&id) && !state.ladder_used.contains_key(&id), "the set over the old base was kept");
        assert!(state.ladders_held().addresses().is_empty(), "what only it held is still charged");
        // The settle's own set, over its new base, is what the commit keeps.
        state.ladders.insert(id, set);
        let fresh = Checkpoints::new(&outline);
        state.commit_ladders(&[crate::tx::LadderStep::Edited { object: id, checkpoints: fresh.clone() }], Some(&kept), Some(&settled), &remap);
        assert!(state.ladders.get(&id).is_some_and(|l| l.kept().len() == fresh.kept().len()), "the settle's set over its new base stays");
    }
}
