//! Pins (#328 PR 3b2a, part 1): what a land stroke with a local path needs to stay local is not
//! given up for another job's room. A pin is read from state at each pick, never kept: there is no
//! bookkeeping to release, and a pin ends with the state that made it (publish, unmade, refused,
//! withdraw, commit, rebase, wet tails off, a lost local path).
//!
//! **What is pinned.** For each pinned stroke, oldest transaction first: the open land stroke while
//! it has a local path, and each final due or retried whose land has one. A land whose worker is
//! out in a batch (lent) pins nothing: its worker, edge and index are the batch's, charged to its
//! lane's record, and nothing evicts them. Of a pinned stroke:
//! - the open land's own edge, from other work's evictions (its own take may still release it as
//!   its fallback, plan §2.2; a final's edge is never released by eviction);
//! - its target's look, while that look is current for the stroke's base and brushes at the level
//!   of detail drawn, and the land has no worker (a worker that derives locally holds its edge);
//! - the kept cell index, when it is the target's and the land has no worker: the one its take
//!   hands over. Its owner is the oldest stroke pinning it: older work that consumes it (a stored
//!   result, a deep edit) takes it and the pin yields; younger work is refused it.
//!
//! **What it costs.** Nothing more is held: pinned items are charged already. What a pin costs is
//! room eviction can no longer free, so every fit test counts it as unevictable
//! (`Room::mandatory`): [`Pins::bytes`] is the set marginal of the pinned looks and index over
//! what is mandatory (the union of the pinned looks with the mandatory holdings, less the
//! mandatory holdings, plus the index's heap). Measured against the mandatory holdings rather
//! than the whole union (Ember 3's suggestion), it stays exact while other looks are evicted
//! around it: what eviction leaves is the mandatory holdings and the pins. It is recomputed when
//! the mandatory holdings change in a pick (an invalidation, a pause, a worker made, an index
//! consumed) and when a pin yields.
//!
//! **When the pins do not fit.** At a pick's start strokes are pinned oldest first while the floor
//! (the mandatory charge and the reservations of the batches out) and their bytes fit the
//! allowance; the first that does not, and every younger one, are left unpinned for the pick.
//! Pins yield, youngest first, to older mandatory work: a stored result, a deep edit or a final of
//! transaction T that does not fit drops the pins of strokes younger than T for the rest of the
//! pick when that lets it fit. Pins never yield to looks. Nothing is ever refused: a stroke whose
//! pin yielded may go whole, or its final unmade, as before 3b2a.

use std::collections::BTreeSet;
use std::sync::Arc;

use fantasymapcraft_base::{ObjectId, TxId};
use fantasymapcraft_doc::Object;
use fantasymapcraft_region::Lod;

use super::finals::FinalState;
use super::{BrushInputs, OpenLand, Session};
use crate::stroke::same_target;

/// What one stroke pins.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Pinned {
    pub tx: TxId,
    /// Its target's look, the edge a new worker is handed.
    pub look: Option<ObjectId>,
    /// The kept cell index, of its target.
    pub index: Option<ObjectId>,
    /// The open land's own edge.
    pub open_edge: bool,
}

impl Pinned {
    fn is_empty(&self) -> bool {
        self.look.is_none() && self.index.is_none() && !self.open_edge
    }
}

/// The pins of one pick (see the [module](self) docs).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Pins {
    /// The pinned strokes, oldest first.
    strokes: Vec<Pinned>,
    /// What eviction can no longer free for them ([`Session::pins_bytes`]).
    pub bytes: u64,
    /// Strokes from this transaction on are left unpinned for the pick: the first the allowance
    /// did not fit, and every younger one.
    from: Option<TxId>,
    /// Strokes above this transaction yielded to older mandatory work.
    above: Option<TxId>,
}

impl Pins {
    fn admits(&self, tx: TxId) -> bool {
        self.from.is_none_or(|f| tx < f) && self.above.is_none_or(|a| tx <= a)
    }

    /// Whether `id`'s look is pinned.
    pub fn look(&self, id: ObjectId) -> bool {
        self.strokes.iter().any(|p| p.look == Some(id))
    }

    /// The kept index pinned, with its owner: the oldest stroke that pins it.
    pub fn index(&self) -> Option<(ObjectId, TxId)> {
        self.strokes.iter().find_map(|p| p.index.map(|i| (i, p.tx)))
    }

    /// Whether work of transaction `tx` may take the kept index of `object`: it is not pinned, or
    /// its owner is not older than `tx` (the pin then yields to it).
    pub fn index_free_for(&self, object: ObjectId, tx: TxId) -> bool {
        self.index().is_none_or(|(o, owner)| o != object || owner >= tx)
    }

    /// Whether the open land's edge is pinned.
    pub fn open_edge(&self) -> bool {
        self.strokes.iter().any(|p| p.open_edge)
    }

    /// Whether a stroke younger than `tx` is pinned.
    fn younger_than(&self, tx: TxId) -> bool {
        self.strokes.iter().any(|p| p.tx > tx)
    }

    /// What eviction spares for them.
    pub fn spare(&self) -> Spare {
        Spare { looks: self.strokes.iter().filter_map(|p| p.look).collect(), index: self.index().map(|(o, _)| o), open_edge: self.open_edge() }
    }

    /// The objects whose looks are pinned, and the index's object (the hidden observation).
    pub fn view(&self) -> PinsView {
        PinsView {
            looks: self.strokes.iter().filter_map(|p| p.look).collect::<BTreeSet<_>>().into_iter().collect(),
            index: self.index().map(|(o, _)| o),
            open_edge: self.open_edge(),
            strokes: self.strokes.iter().map(|p| p.tx).collect(),
            bytes: self.bytes,
        }
    }
}

/// What the pins name, read by tests and the canvas budgets program ([`Session::pins_now`]).
#[doc(hidden)]
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PinsView {
    /// The objects whose looks are pinned.
    pub looks: Vec<ObjectId>,
    /// The object whose kept cell index is pinned.
    pub index: Option<ObjectId>,
    /// Whether the open land stroke's edge is pinned.
    pub open_edge: bool,
    /// The pinned strokes, oldest first.
    pub strokes: Vec<TxId>,
    /// What eviction can no longer free for them.
    pub bytes: u64,
}

/// What an eviction spares: the pins, and the caller's own `keep` and index (D146 PR 4, review of
/// #167 N1), which are one-element cases of it.
#[derive(Clone, Debug, Default)]
pub(crate) struct Spare {
    pub looks: BTreeSet<ObjectId>,
    pub index: Option<ObjectId>,
    pub open_edge: bool,
}

impl Spare {
    /// Sparing `look` too.
    pub fn look(mut self, look: Option<ObjectId>) -> Spare {
        self.looks.extend(look);
        self
    }

    /// Sparing the kept index of `object` too.
    pub fn index(mut self, object: Option<ObjectId>) -> Spare {
        if object.is_some() {
            self.index = object;
        }
        self
    }
}

impl Session {
    /// Whether `land`, over `now` (the object beneath its stroke as it stands), has a local path
    /// (plan §2.3, terms): not admitted whole next, and either a worker that derives locally or no
    /// worker and its target's look edge to be handed. A land whose base, brushes or setup will be
    /// made again at its next take is read as having no worker. With it, whether its worker is
    /// current.
    pub(super) fn land_local(&self, land: &OpenLand, now: Option<&Arc<Object>>, inputs: BrushInputs, lod: Lod) -> (bool, bool) {
        let current = !land.fresh && same_target(land.base.as_ref(), now) && land.brushes == inputs;
        let worker = land.worker.as_ref().filter(|_| current);
        let local = !(current && land.whole_next)
            && match worker {
                Some(w) => w.derives_locally(),
                None => self.look_edge_of(land.setup.target, now, lod).is_some(),
            };
        (local, worker.is_some())
    }

    /// What `land` of stroke `tx` pins, over `now`, when it has a local path and is not lent.
    fn pinned_of(&self, tx: TxId, land: &OpenLand, now: Option<&Arc<Object>>, inputs: BrushInputs, open: bool) -> Option<Pinned> {
        // Lent, its batch holds it; paused or broken, it has nothing to keep local for until it is
        // made again (review: such a pin would never end while the pen is down).
        if land.lent || land.paused || land.broken {
            return None;
        }
        let (local, has_worker) = self.land_local(land, now, inputs, self.work.lod);
        if !local {
            return None;
        }
        let target = land.setup.target;
        let look = target.filter(|_| !has_worker);
        let index = target.filter(|t| !has_worker && self.work.kept_cells.as_ref().is_some_and(|(o, _)| o == t));
        let open_edge = open && has_worker && land.edge.is_some();
        let p = Pinned { tx, look, index, open_edge };
        (!p.is_empty()).then_some(p)
    }

    /// Every stroke that would pin now, oldest first: the finals due or retried, then the open
    /// land (the youngest).
    pub(super) fn pin_candidates(&self) -> Vec<Pinned> {
        if self.work.finals.map.is_empty() && self.work.open.is_none() {
            return Vec::new();
        }
        let inputs = self.brush_inputs();
        let mut out = Vec::new();
        for (tx, f) in &self.work.finals.map {
            if !matches!(f.state, FinalState::Due | FinalState::Retry | FinalState::AwaitsOpen | FinalState::Out) {
                continue;
            }
            let Some((now, _)) = self.final_base(*tx) else { continue };
            out.extend(self.pinned_of(*tx, &f.land, now.as_ref(), inputs, false));
        }
        if let Some(open) = self.work.open.as_ref()
            && let Some((now, _)) = self.open_base(open.tx)
        {
            out.extend(self.pinned_of(open.tx, open, now.as_ref(), inputs, true));
        }
        out.sort_by_key(|p| p.tx);
        out
    }

    /// What eviction can no longer free for `strokes`' pins: the pinned looks' allocations that
    /// no mandatory holder keeps (the set's marginal, each allocation once however many pinned
    /// looks or mandatory holders share it), and the pinned index's heap. The open land's edge is
    /// mandatory already (`OpenLand::held`).
    pub(super) fn pins_bytes(&self, strokes: &[Pinned]) -> u64 {
        let looks: BTreeSet<ObjectId> = strokes.iter().filter_map(|p| p.look).collect();
        let index = strokes.iter().any(|p| p.index.is_some());
        let index = if index { self.work.kept_cells.as_ref().map_or(0, |(_, c)| c.heap_bytes()) } else { 0 };
        if looks.is_empty() {
            return index;
        }
        let mut union = self.mandatory_held();
        let before = union.upper();
        for held in looks.iter().filter_map(|id| self.work.look_held.get(id)) {
            union.add(held);
        }
        union.upper().saturating_sub(before).saturating_add(index)
    }

    /// The pins of a pick's start: strokes pinned oldest first while `floor` and their bytes fit
    /// `allowance` (see the [module](self) docs).
    pub(super) fn pins_gated(&self, floor: u64, allowance: u64) -> Pins {
        self.pins_within(Pins::default(), floor, allowance)
    }

    /// `pins` read again from state (its bounds kept), and cut, youngest first, to what fits
    /// `allowance` beside `floor`.
    pub(super) fn pins_within(&self, pins: Pins, floor: u64, allowance: u64) -> Pins {
        let candidates: Vec<Pinned> = self.pin_candidates().into_iter().filter(|p| pins.admits(p.tx)).collect();
        let mut out = Pins { strokes: Vec::new(), bytes: 0, from: pins.from, above: pins.above };
        if candidates.is_empty() {
            return out;
        }
        // The whole set first: in the common case it fits, and one count is enough.
        let bytes = self.pins_bytes(&candidates);
        if floor.saturating_add(bytes) <= allowance {
            out.strokes = candidates;
            out.bytes = bytes;
            return out;
        }
        // Prefix by prefix, the union of the mandatory holdings and the pinned looks grown one
        // stroke at a time (`pins_bytes`, counted incrementally).
        let mut union = self.mandatory_held();
        let before = union.upper();
        let mut looks: BTreeSet<ObjectId> = BTreeSet::new();
        let mut index = 0;
        for p in &candidates {
            if let Some(id) = p.look
                && looks.insert(id)
                && let Some(held) = self.work.look_held.get(&id)
            {
                union.add(held);
            }
            if p.index.is_some() {
                index = self.work.kept_cells.as_ref().map_or(0, |(_, c)| c.heap_bytes());
            }
            let bytes = union.upper().saturating_sub(before).saturating_add(index);
            if floor.saturating_add(bytes) > allowance {
                out.from = Some(out.from.map_or(p.tx, |f| f.min(p.tx)));
                break;
            }
            out.strokes.push(p.clone());
            out.bytes = bytes;
        }
        out
    }

    /// `pins` with every stroke younger than `tx` yielded, its bytes counted again; `None` when no
    /// younger stroke is pinned.
    pub(super) fn pins_yielding(&self, pins: &Pins, tx: TxId) -> Option<Pins> {
        if !pins.younger_than(tx) {
            return None;
        }
        let strokes: Vec<Pinned> = pins.strokes.iter().filter(|p| p.tx <= tx).cloned().collect();
        let bytes = self.pins_bytes(&strokes);
        Some(Pins { strokes, bytes, from: pins.from, above: Some(pins.above.map_or(tx, |a| a.min(tx))) })
    }

    /// The pins now, outside a pick (`room_for`, `evict_derived`): gated against the mandatory
    /// charge and the reservations of the batches out, within `allowance`.
    pub(super) fn pins_at(&self, allowance: u64) -> Pins {
        let floor = self.mandatory_charge().saturating_add(self.work.lanes.reserved().1);
        self.pins_gated(floor, allowance)
    }
}
