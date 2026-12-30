//! Picking a call's jobs in order of priority, each admitted into the room (the open tail
//! yielding to sealed strokes), and publishing their results.

use std::collections::BTreeSet;
use std::sync::{Arc, RwLock};

use fantasymapcraft_base::{Explain, Message, Mu, ObjectId, TxId};
use fantasymapcraft_brush::{BodyBudget, Evaluator};
use fantasymapcraft_brush_model::outline::OutlineCells;
use fantasymapcraft_brush_model::{Outline, Owner};
use fantasymapcraft_doc::{CoreKind, Object};
use fantasymapcraft_pack::{Look, Pack, PackKey, StyleKey};
use fantasymapcraft_region::tail::{TailSetup, TailWorker};
use fantasymapcraft_region::{EdgeBudget, EdgeStyle, EdgeStyles, Lod, edge_styles};
use fantasymapcraft_region::{SetStyle, WaterLine};

use super::derived::{keeps_water_set, water_set_of};
use super::finals::{FinalRefused, FinalState, FinalUnmade, Home, LookAtTake, Return, UNMADE_RECORDS, UnmadeRecord, UnmadeWhy};
use super::hold::{self, Held};
use super::pins::{Pins, Spare};
use super::warm::{WarmCoast, WarmNeeds, WarmPlan};
use super::{
    BrushInputs, COAST_PAST_ITS_ROOM, COAST_WITHOUT_WATER_LINE, CoastRoom, DerivedJob, Done, Drawing, EdgeWay, Fate, Job, Lane, ObjectLook, OpenJob, Overload,
    SLOW_CONSEQUENCE_CALLS, Session, StyleInputs, TailStart, coast_refused, current, recipe_in,
};
use crate::session::Phase;
use crate::stroke::{Waiting, painted_of, same_target};
use crate::tx::TxState;

/// The room of one call: what is charged (each shared allocation's owners counted) and the
/// reservations of the jobs admitted so far.
struct Room {
    allowance: u64,
    union: Held,
    reserved: u64,
    mandatory_reserved: u64,
    /// The mandatory part of what the batches out reserved when the pick started: beside the
    /// mandatory charge, the floor the pins are fitted to (#328 PR 3b2a).
    out_mandatory: u64,
    /// What land strokes with a local path pin ([`super::pins`]).
    pins: Pins,
    /// The bulk hold (#328 PR 3b2a): what the bulk lane's batch out holds that cannot be evicted,
    /// its mandatory reservation and what its jobs were lent (a cell index, what the session no
    /// longer charges itself). 0 with none out, as in every pick of the bulk lane.
    bulk_out: u64,
    /// A final waits for the bulk hold (part 3): the open revision is held back this pick, so its
    /// reservation is not what the final waits for.
    final_waiting: bool,
}

impl Room {
    /// Whether a job needing `need` would be past the allowance beside all that is held and
    /// reserved, looks included.
    fn full(&self, need: u64) -> bool {
        self.held().saturating_add(need) > self.allowance
    }

    fn held(&self) -> u64 {
        self.union.upper().saturating_add(self.reserved)
    }

    /// What cannot be evicted, taken from the mandatory structures themselves, the mandatory
    /// reservations admitted, and what the pins keep (#328 PR 3b2a).
    fn mandatory(&self, session: &Session) -> u64 {
        session.mandatory_charge().saturating_add(self.mandatory_reserved).saturating_add(self.pins.bytes)
    }

    /// Whether `need` (with `handed`, the kept index a new worker takes when the pins do not count
    /// it already) would fit once the bulk lane's batch out is home (#328 PR 3b2a): optimistic, so
    /// it never refuses; it only chooses between waiting and today's path. With the bulk lane idle
    /// it is the take's own fit.
    fn idle_fits(&self, session: &Session, need: u64, handed: u64) -> bool {
        self.mandatory(session).saturating_sub(self.bulk_out).saturating_add(need).saturating_add(handed) <= self.allowance
    }

    /// `handed`, the kept index of `target` a new worker takes, as a fit test adds it: 0 when the
    /// pins already count that index (#328 PR 3b2a, Ember 6).
    fn handed_term(&self, target: Option<ObjectId>, handed: u64) -> u64 {
        if self.pins.index().is_some_and(|(o, _)| Some(o) == target) { 0 } else { handed }
    }
}

/// What one pick took: its jobs, in the order a call publishes them (the open tail's first), and
/// what it reserved for the tail lane's job and for the bulk lane's, each with its mandatory part.
pub(super) struct Picked {
    pub jobs: Vec<Job>,
    pub tail: (u64, u64),
    pub bulk: (u64, u64),
}

/// Why a look is derived.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Need {
    No,
    /// New, changed, simplified or at another level of detail.
    Derive,
    /// Evicted at this revision, and demanded by the host.
    Demanded,
}

impl Session {
    pub(in crate::session) fn fallback_idle(&self, tx: TxId) -> bool {
        !self.work.lanes.busy() && !self.work.finals.any_out() && !self.work.finals.blocks(tx)
    }

    /// Room the host's surfaces must leave for one waiting stored result, beyond batches
    /// already charged. Estimates are cached until the pending inputs change. An estimate is
    /// never a refusal: [`Session::commit_ready_with_fallback`] can compute a blocked result inline
    /// after the host has returned surfaces.
    pub fn stored_result_room(&self) -> u64 {
        self.pending
            .stored_needs()
            .iter()
            .filter(|(tx, _)| !self.work_lends(*tx))
            .map(|(tx, need)| match self.pending.iter().find(|p| p.input.tx == *tx).and_then(|p| p.result.awaiting.as_deref()) {
                Some(Waiting::Deep(d)) => self
                    .work
                    .kept_cells
                    .as_ref()
                    .filter(|(o, _)| *o == d.object)
                    .and_then(|(_, c)| d.with_index(c.heap_bytes()).map(|n| n.saturating_sub(c.heap_bytes())))
                    .map_or(*need, |n| (*need).min(n)),
                _ => *need,
            })
            .max()
            .unwrap_or(0)
    }

    /// The painted objects of the newest view, in id order, with their core layers.
    fn painted_objects(&self) -> Vec<(Arc<Object>, CoreKind)> {
        let Some(map) = self.view().0 else { return Vec::new() };
        let mut out: Vec<(Arc<Object>, CoreKind)> = map
            .layers()
            .iter()
            .flat_map(|c| c.nodes.iter().flat_map(|n| n.objects().iter()).map(move |id| (*id, c.kind)))
            .filter_map(|(id, core)| map.object(id).filter(|o| painted_of(o).is_some_and(|p| !p.entries.is_empty())).map(|o| (Arc::clone(o), core)))
            .collect();
        out.sort_by_key(|(o, _)| o.id());
        out
    }

    /// The targets of sealed strokes still waiting for their stored result.
    fn waiting_targets(&self) -> BTreeSet<ObjectId> {
        self.pending.iter().filter_map(|p| p.result.awaiting.as_ref()).flat_map(|a| a.objects()).collect()
    }

    fn open_stroke(&self) -> bool {
        self.pending.iter().any(|p| p.state == TxState::Open)
    }

    /// Whether `object`'s look must be derived (again), and why.
    fn need_look(&self, object: &Arc<Object>, open_stroke: bool, (inputs, styles): (BrushInputs, StyleInputs)) -> Need {
        let id = object.id();
        if self.work.evicted.contains(&id) {
            return match self.work.evictions.get(&id) {
                Some(e) if e.generation == object.generation() => {
                    let same_conditions = self.work.free <= e.free && e.demand_epoch == self.work.demand_epoch;
                    if self.work.demand.contains(&id) && !same_conditions { Need::Demanded } else { Need::No }
                }
                _ => Need::Derive,
            };
        }
        let Some(look) = self.work.looks.get(&id) else { return Need::Derive };
        // Its brushes resolved from other packs or pins (CO2 plan §2.1): what export and edits
        // resolve now may differ.
        if look.brushes != inputs {
            return Need::Derive;
        }
        if look.styles != styles {
            return Need::Derive;
        }
        if !current(look, object) {
            return if look.object.content() != object.content() { Need::Derive } else { Need::No };
        }
        let due = match &look.drawing {
            Drawing::Refused { .. } => false,
            Drawing::Smooth { .. } if !open_stroke => true,
            Drawing::Region { lod_bits, .. } if *lod_bits != self.work.lod.mu_per_px.to_bits() => true,
            _ => look.simplified && self.work.overload == Overload::Normal,
        };
        if due { Need::Derive } else { Need::No }
    }

    /// The jobs of one call, by priority, each admitted only once its reservation fits the room
    /// (see the [module](super) docs): the tail lane's (the open tail) when `tail`, the bulk
    /// lane's (sealed strokes and deep edits, then looks) when `bulk`; in the order a call has
    /// always picked them. The room counts what the batches already out reserved (#328 PR 3a).
    /// With `warm`, the bulk lane's pick is that land's look alone, whatever else is due, drawn in
    /// full whatever the ladder's step (a smooth one hands no edge), and admitted by
    /// [`Session::reserve_warm`] ([`super::warm`], #592).
    pub(super) fn pick(&mut self, tail: bool, bulk: bool, max: usize, warm: Option<ObjectId>) -> Picked {
        // Looks: drop those of objects gone from the view; refresh those whose content did not
        // change under a new revision. (A take of the tail lane alone leaves them as they are.)
        let objects = if bulk { self.painted_objects() } else { Vec::new() };
        // The packs the newest view's map pins: its brushes are resolved beside them.
        let pinned = self.pinned_packs();
        let (inputs, styles) = (self.brush_inputs(), self.style_inputs());
        let live: BTreeSet<ObjectId> = objects.iter().map(|(o, _)| o.id()).collect();
        let freeing = self.phase(Phase::TakeEvict);
        let w = &mut self.work;
        if bulk {
            w.looks.retain(|id, _| live.contains(id));
            w.look_held.retain(|id, _| live.contains(id));
            let gone: Vec<u64> = w.derived_at.iter().filter(|(id, _)| !live.contains(id)).map(|(_, at)| *at).collect();
            for at in gone {
                w.order.remove(&at);
            }
            w.derived_at.retain(|id, _| live.contains(id));
            w.evicted.retain(|id| live.contains(id));
            w.evictions.retain(|id, _| live.contains(id));
            w.whole_next.retain(|id| live.contains(id));
            w.coast_past_room.retain(|id, _| live.contains(id));
            w.demand.retain(|id| live.contains(id));
            for (o, _) in &objects {
                if let Some(look) = w.looks.get_mut(&o.id())
                    && !current(look, o)
                    && look.object.content() == o.content()
                {
                    look.object = Arc::clone(o);
                    w.look_held.insert(o.id(), look.held().freeze_kept(false));
                }
            }
        }
        drop(freeing);
        // A warm take says nothing of the sealed strokes: it does not look at them.
        let sealed_too = bulk && warm.is_none();
        if sealed_too {
            self.pending.blocked = None;
            self.work.squeezed = false;
        }
        if tail {
            self.work.tail_squeezed = false;
        }
        // Everything charged, each shared allocation's owners counted, and the reservations of
        // the jobs admitted so far; looks give way, oldest first, to mandatory work. The union's
        // own table is in this call's room while it is counted: twice it, as a merge holds the
        // table before it and the one it makes (review of M1c, P2-2; the call's other counting is
        // measured in `engine/memory::a_land_tail_revision_peaks_within_the_room_reserved_for_it`).
        let mut room = self.room();
        let (out, out_mandatory, allowance) = (room.reserved, room.mandatory_reserved, room.allowance);
        // The free room, the kept cell index counted as free (it goes first when room is needed).
        let kept = self.work.kept_cells.as_ref().map_or(0, |(_, c)| c.heap_bytes());
        self.work.free = allowance.saturating_sub(room.held().saturating_sub(kept));
        let mut jobs = Vec::new();
        // Sealed strokes first, in admission order: one whose target an earlier waiting one
        // paints waits. They come before the open stroke's preview, which yields to them: when a
        // stroke's reservation fits only without the preview's worker and results, the preview
        // pauses, and resumes only into the room left once the strokes before it are admitted. A stroke that still does not fit stays
        // pending (its commit computes it if asked to), with the ladder at its last step; none is
        // admitted past the room.
        // A stroke whose worker a tail batch out still holds waits for it to come home (#328 PR
        // 3a, contract point 7), as one waits for an earlier stroke on its target.
        let closing = self.work.lanes.closing.map(|(tx, _)| tx);
        let mut waiting: BTreeSet<ObjectId> = BTreeSet::new();
        let mut sealed = Vec::new();
        for p in self.pending.iter().filter(|_| sealed_too) {
            let Some(a) = &p.result.awaiting else { continue };
            // Every object it paints is free of earlier waiting strokes (HP-13 F4: a gesture may
            // paint several).
            let free = a.objects().iter().all(|o| !waiting.contains(o));
            waiting.extend(a.objects());
            // With wet tails on, one whose final runs locally waits for it instead (#328 PR 3b1):
            // the final's worker holds the cell index it would take.
            if free && p.state == TxState::Sealed && closing != Some(p.input.tx) && !self.work.finals.blocks(p.input.tx) {
                sealed.push((p.input.tx, p.revision, Arc::clone(a)));
            }
        }
        let mut blocked = false;
        for (tx, revision, awaiting) in sealed {
            if jobs.len() >= max || blocked {
                break;
            }
            // A deep edit of an entry is handed the cell index kept for its object, as a stroke is
            // (D146 PR 4): reserved as replayed in that index, which the scheduler holds already, so
            // only the rest is reserved here (the index term is 0) and this call's eviction spares
            // the index. If that does not fit, it is admitted as without the index, which then goes
            // first.
            // Not an index pinned for an older stroke's take; one pinned for a younger stroke's
            // yields to this older work (#328 PR 3b2a, Ember 1).
            let handed = match &*awaiting {
                Waiting::Deep(d) => self
                    .work
                    .kept_cells
                    .as_ref()
                    .filter(|(o, _)| *o == d.object && room.pins.index_free_for(*o, tx))
                    .and_then(|(o, c)| d.with_index(c.heap_bytes()).map(|m| (*o, c.heap_bytes(), m))),
                Waiting::Stroke(_) => None,
            };
            if let Some((object, _, _)) = handed
                && room.pins.index().is_some_and(|(o, _)| o == object)
                && let Some(p) = self.pins_yielding(&room.pins, tx)
            {
                room.pins = p;
            }
            // What cannot be evicted, read once for both tries. Unchanged pending edits reuse
            // their cached mandatory total, including while a deep edit waits for room.
            let floor = handed.is_some().then(|| room.mandatory(self));
            // The index comes out of the same step that reserved beside it (review of PR 4, P3-3):
            // the job is never reserved less the index and then run without it.
            let handed = handed
                .and_then(|(object, index, bytes)| self.reserve_sparing(&mut room, floor.unwrap_or_default(), bytes.saturating_sub(index), (object, index)));
            let estimating = self.phase(Phase::TakeEstimate);
            let need = self.pending.stored_needs().iter().find(|(t, _)| *t == tx).map_or_else(|| stored_need(&awaiting), |(_, n)| *n);
            drop(estimating);
            let hopeless = floor.is_some_and(|f| f.saturating_add(need) > room.allowance);
            // Pins of strokes younger than this one yield to it (#328 PR 3b2a), before the preview.
            if handed.is_none()
                && (hopeless || !self.reserve_in(&mut room, need, None, true))
                && !(self.yield_pins(&mut room, tx, need) && self.reserve_in(&mut room, need, None, true))
                && !(self.yield_preview(&mut room, need) && self.reserve_in(&mut room, need, None, true))
            {
                // In admission order: the ones behind it wait too.
                self.work.squeezed = true;
                self.work.count_unfit();
                blocked = true;
                if self.pending.front().is_some_and(|p| p.input.tx == tx && p.revision == revision) {
                    self.pending.blocked = Some((tx, revision));
                }
                continue;
            }
            let cells = match &*awaiting {
                // Its final's index first (published or refused), then the one kept for its target
                // unless it is pinned for an older stroke's take.
                Waiting::Stroke(a) => self.stored_cells(tx, a.object, Some(&room.pins)),
                Waiting::Deep(_) => handed,
            };
            // An index taken out of the pins' reach changes what they keep.
            if cells.is_some() {
                self.repin(&mut room);
            }
            jobs.push(Job::Sealed { tx, revision, awaiting, evaluator: Arc::clone(&self.strokes), cells: Box::new(RwLock::new(cells)) });
        }
        if sealed_too {
            self.work.lanes.sealed_blocked = blocked;
        }
        let before = (room.reserved, room.mandatory_reserved);
        // Taken alone, the tail lane does not resume a tail paused for a sealed stroke that still
        // waits for room: that stroke's reservation comes first (the module docs).
        let held_back = !bulk && self.work.lanes.sealed_blocked && self.work.open.as_ref().is_some_and(|o| o.paused);
        // A sealed stroke's final first (#328 PR 3b1, N2), then the open revision: one job a batch.
        let job = if tail && jobs.len() < max { self.final_job(&mut room) } else { None };
        // While a final waits for the bulk hold, the open revision is held back too (#328 PR
        // 3b2a, part 3, Ember 8): its reservation would be the room the final waits for.
        let job = match job {
            Some(job) => Some(job),
            None if tail && !held_back && !room.final_waiting && jobs.len() < max => self.open_job(&mut room),
            None => None,
        };
        if let Some(job) = job {
            jobs.insert(0, job);
        }
        let tail_share = (room.reserved.saturating_sub(before.0), room.mandatory_reserved.saturating_sub(before.1));
        let picked = |room: &Room, jobs: Vec<Job>| {
            let taken = (room.reserved.saturating_sub(out), room.mandatory_reserved.saturating_sub(out_mandatory));
            Picked { jobs, tail: tail_share, bulk: (taken.0.saturating_sub(tail_share.0), taken.1.saturating_sub(tail_share.1)) }
        };
        let open_stroke = warm.is_none() && self.open_stroke();
        let overload = if warm.is_some() { Overload::Normal } else { self.work.overload };
        // Give the oldest blocked edit the next idle opportunity. Starting looks here would keep
        // handing its room away before the host can use the fallback. (A warm take is never due
        // with the pen up while a stored result waits.)
        let map = if bulk && (warm.is_some() || self.pending.blocked.is_none()) { self.view().0 } else { None };
        let Some(map) = map else {
            self.work.reserved = room.reserved.saturating_sub(out);
            return picked(&room, jobs);
        };
        let (limits, min_feature) = (map.meta().limits, Mu(map.meta().min_feature_mu));
        let paper = map.paper().map_or(map.meta().seed, |p| p.seed);
        let seed = map.meta().seed;
        let water_turn = self.work.trace.calls.is_multiple_of(SLOW_CONSEQUENCE_CALLS);
        for (object, core) in objects {
            if jobs.len() >= max {
                break;
            }
            let id = object.id();
            let need_look = match warm {
                // Its look read again: the refresh above may have made it current.
                Some(w) if w != id || self.warm_satisfied(&object, inputs) => Need::No,
                Some(_) => Need::Derive,
                None if waiting.contains(&id) => Need::No,
                None => self.need_look(&object, open_stroke, (inputs, styles)),
            };
            if need_look == Need::No {
                continue;
            }
            // A look of other brush inputs is no start for this one: its edges and ink were made
            // with recipes that may no longer be the ones resolved.
            let mut previous = self.work.looks.get(&id).filter(|l| l.brushes == inputs).cloned();
            let estimating = self.phase(Phase::TakeEstimate);
            let whole = hold::look(&object, previous.as_ref().and(self.work.look_held.get(&id)).map(Held::upper));
            // A land look beside its previous one at this level of detail, derived locally or not
            // at all, is reserved by what it makes around the change (#485), when that is less.
            // Not a look whose water line this call derives (#508), nor one whose last local
            // attempt made nothing (`whole_next`).
            let (mut water, mut coast) = set_style(self.look(), core, seed, self.work.lod, self.work.coast_treatments);
            let water_due = water.is_some() && !(overload >= Overload::Consequences && !water_turn);
            let whole_after = self.work.whole_next.contains(&id);
            let mut local = match (&previous, self.work.look_held.get(&id)) {
                (Some(ObjectLook { object: before, drawing: Drawing::Region { detailed, lod_bits, .. }, .. }), Some(held))
                    if *lod_bits == self.work.lod.mu_per_px.to_bits() && !(overload == Overload::Bodies && open_stroke) && !whole_after && !water_due =>
                {
                    hold::look_local(&object, (before, detailed), held, |b| recipe_in(&self.packs, &pinned, b), min_feature, self.work.lod)
                        .filter(|(room, _)| *room < whole)
                }
                _ => None,
            };
            let mut need = local.map_or(whole, |(room, _)| room);
            // The room of the look derived afresh, its previous look given up (#473, #484).
            let mut fresh = hold::look(&object, None);
            drop(estimating);
            // A coast treatment this call derives, beside its water line (so with the whole room:
            // never local), unless the job keeps the previous look's water set as it is. Reserved
            // its estimate (`hold::treatment`) beside the look's room without the previous look's
            // treatment, which it replaces: by the incremental route when that fits, else afresh
            // when that fits, else what is left beside a fresh derivation's room on either route
            // (none when nothing is: its meter then refuses it at once, and it says why).
            let mut afresh_first = false;
            // A warm look's treatment is sized where it is admitted (`Session::warm_room`).
            let mut warm_coast = None;
            if water_due
                && let Some((t, _)) = water.and_then(|w| w.coast)
                && !keeps_water_set(previous.as_ref(), &object, water, (&self.packs, &pinned), self.work.lod)
            {
                let estimating = self.phase(Phase::TakeEstimate);
                let estimate = hold::treatment(&object, &t);
                let replaced = previous.as_ref().and_then(water_set_of).map_or(0, hold::coast_held);
                let base = hold::look(&object, previous.as_ref().and(self.work.look_held.get(&id)).map(|h| h.upper().saturating_sub(replaced)));
                drop(estimating);
                warm_coast = Some((base, estimate));
                let beside = if need_look == Need::Demanded { room.held() } else { room.mandatory(self) };
                let fits = |room: u64| beside.saturating_add(room).saturating_add(estimate) <= allowance;
                let (treatment, afresh) = if fits(base) {
                    (estimate, false)
                } else if need_look != Need::Demanded && previous.is_some() && fits(fresh) {
                    (estimate, true)
                } else {
                    (estimate.min(allowance.saturating_sub(beside.saturating_add(fresh))), false)
                };
                if warm.is_some() {
                    // Left to its admission, below.
                } else if self.work.past_room(id, treatment, estimate) {
                    // Left out past its room last time, with no more room now and a coast no
                    // smaller: not tried again (its water line derived as without a treatment,
                    // from the previous set where it can), and still said.
                    water = water.map(|w| SetStyle { coast: None, ..w });
                    coast = Some(CoastRoom::Left(Message::new(COAST_PAST_ITS_ROOM)));
                } else {
                    afresh_first = afresh;
                    need = base.saturating_add(treatment);
                    fresh = fresh.saturating_add(treatment);
                    coast = Some(CoastRoom::Bytes { room: treatment, asked: estimate });
                }
            }
            if warm.is_some() {
                // Beside what it may not evict, its stale look kept or (#473) given up; else it waits.
                let needs = WarmNeeds { stale: need, fresh, coast: warm_coast };
                let Some((stays, treated)) = self.reserve_warm(&mut room, id, needs) else {
                    self.work.count_unfit();
                    self.work.warm_short(needs);
                    continue;
                };
                if !stays {
                    let _freeing = self.phase(Phase::TakeEvict);
                    (previous, local) = (None, None);
                }
                match treated {
                    WarmCoast::AsStyled => {}
                    WarmCoast::Room(treatment) => coast = warm_coast.map(|(_, asked)| CoastRoom::Bytes { room: treatment, asked }),
                    WarmCoast::Left => {
                        water = water.map(|w| SetStyle { coast: None, ..w });
                        coast = Some(CoastRoom::Left(Message::new(COAST_PAST_ITS_ROOM)));
                    }
                }
            } else if need_look == Need::Demanded {
                // Derived again only into free room: never by evicting another look, but the kept
                // cell index gives way when that makes the room (#472: never for nothing, as a look
                // as large as the whole allowance would have it, every later stroke then committed
                // without an index).
                let index = self.work.kept_cells.as_ref().map_or(0, |(_, cells)| cells.heap_bytes());
                if room.held().saturating_add(need) > allowance
                    && room.held().saturating_sub(index).saturating_add(need) <= allowance
                    && !self.work.kept_cells.as_ref().is_some_and(|(o, _)| room.pins.index().is_some_and(|(p, _)| p == *o))
                    && let Some((_, cells)) = self.work.kept_cells.take()
                {
                    let _freeing = self.phase(Phase::TakeEvict);
                    room.union.owned = room.union.owned.saturating_sub(cells.heap_bytes());
                    drop(cells);
                }
                if room.held().saturating_add(need) > allowance {
                    self.work.count_unfit();
                    continue;
                }
                room.reserved = room.reserved.saturating_add(need);
            } else if afresh_first {
                // Its treatment fits whole only with the previous look given up: derived afresh,
                // or next call when the jobs admitted already leave no room for that.
                if !self.reserve_afresh(&mut room, id, fresh) {
                    self.work.count_unfit();
                    continue;
                }
                let _freeing = self.phase(Phase::TakeEvict);
                (previous, local) = (None, None);
            } else if room.mandatory(self).saturating_add(need) > allowance {
                // Twice the previous look may exceed the room even when a fresh derivation fits
                // (#484): try deriving afresh (giving up the stale look) before evicting. When
                // the fresh need fits beside mandatory memory but not beside jobs already admitted
                // in this call, wait for the next call rather than evicting.
                if let Some(fresh) = previous.as_ref().map(|_| fresh)
                    && room.mandatory(self).saturating_add(fresh) <= allowance
                {
                    if !self.reserve_afresh(&mut room, id, fresh) {
                        self.work.count_unfit();
                        continue;
                    }
                    let _freeing = self.phase(Phase::TakeEvict);
                    (previous, local) = (None, None);
                } else if room.pins.look(id) {
                    // A pinned look is neither evicted nor marked so (#328 PR 3b2a, Ember 1): its
                    // job waits for the pin to end.
                    self.work.count_unfit();
                    continue;
                } else {
                    // It does not fit even with every look evicted: evicted itself, said so by its
                    // state, and not tried again until it changes or (demanded) the room does.
                    // Short only by what the commits of this land's strokes release with their
                    // finals (#592): counted, and asked for again then (`super::warm`).
                    let freed = self.finals_freed(id);
                    if freed > 0 && room.mandatory(self).saturating_sub(freed).saturating_add(need) <= allowance {
                        self.work.lanes.counts.looks_unfit_beside_finals = self.work.lanes.counts.looks_unfit_beside_finals.saturating_add(1);
                    }
                    let freeing = self.phase(Phase::TakeEvict);
                    let evicted = self.work.evict_id(id, &mut room.union, allowance, room.reserved);
                    drop(freeing);
                    if !evicted {
                        self.work.evict_unfit(&object, allowance.saturating_sub(room.held()));
                    }
                    continue;
                }
            } else if !self.reserve_in(&mut room, need, Some(id), false) {
                // Everything else that may give way has: what is left beside the room it needs is
                // the look it would be derived from, which its own eviction spares (#473). Derived
                // afresh instead, that look given up, when that fits; otherwise the room is taken
                // by the jobs already admitted: next call.
                if previous.is_none() || !self.reserve_afresh(&mut room, id, fresh) {
                    self.work.count_unfit();
                    continue;
                }
                let _freeing = self.phase(Phase::TakeEvict);
                (previous, local) = (None, None);
            }
            let edge = match local {
                Some((_, reads)) => EdgeWay::Local(reads),
                None if whole_after => EdgeWay::Whole,
                None => EdgeWay::Either,
            };
            if local.is_some() {
                self.work.trace.local_looks = self.work.trace.local_looks.saturating_add(1);
            }
            self.work.whole_next.remove(&id);
            jobs.push(Job::Derived(Box::new(DerivedJob {
                previous,
                object,
                packs: self.packs.clone(),
                pinned: pinned.clone(),
                brushes: inputs,
                styles,
                water,
                coast,
                paper,
                limits,
                min_feature,
                lod: self.work.lod,
                overload,
                open_stroke,
                water_turn,
                edge,
            })));
        }
        self.work.reserved = room.reserved.saturating_sub(out);
        picked(&room, jobs)
    }

    /// A pick's room as it starts: everything charged, the allowance less twice the union's own
    /// table, the batches out's reservations first (#328 PR 3a, contract point 2), the bulk hold
    /// and the pins (#328 PR 3b2a).
    fn room(&self) -> Room {
        let _counting = self.phase(Phase::TakeRoom);
        let union = self.scheduler_held();
        let allowance = self.derived_allowance().saturating_sub(union.table_bytes().saturating_mul(2));
        let (out, out_mandatory) = self.work.lanes.reserved();
        // The bulk hold: the bulk lane's mandatory reservation and its jobs' lent actuals (Ember 2),
        // the difference its record makes to the mandatory charge.
        let bulk_out = self.work.lanes.out(Lane::Bulk).map_or(0, |o| {
            let lent = self.mandatory_charge().saturating_sub(self.mandatory_held_but(Some(Lane::Bulk)).upper());
            o.mandatory.saturating_add(lent)
        });
        // Pinned oldest first while they fit beside what cannot be evicted.
        let pins = self.pins_gated(self.mandatory_charge().saturating_add(out_mandatory), allowance);
        Room { allowance, union, reserved: out, mandatory_reserved: out_mandatory, out_mandatory, pins, bulk_out, final_waiting: false }
    }

    /// The pins now, as a pick would start with them (#328 PR 3b2a; a hook for tests and the
    /// canvas budgets program).
    #[doc(hidden)]
    pub fn pins_now(&self) -> super::PinsView {
        self.room().pins.view()
    }

    /// Pauses the open stroke's preview for a sealed stroke when releasing its worker and results
    /// would let `need` fit; whether it did. It cannot take the room back before that stroke's
    /// stored result is in: sealed strokes are admitted first in every call, and the preview only
    /// into what is left.
    fn yield_preview(&mut self, room: &mut Room, need: u64) -> bool {
        let Some(open) = self.work.open.as_ref().filter(|o| !o.paused) else { return false };
        if open.lent {
            // Its worker is out in a tail batch (#328 PR 3a): nothing is freed before it comes
            // home, so it pauses then, and the stroke is admitted by a later take.
            if let Some(open) = self.work.open.as_mut() {
                open.yield_on_return = true;
            }
            return false;
        }
        // What releasing its worker and results would free, measured in place (review of #167,
        // P2-2: a copy of the open tail would copy its worker's cell index, uncharged).
        let freed = open.held().upper().saturating_sub(open.held_released().upper());
        if room.mandatory(self).saturating_sub(freed).saturating_add(need) > room.allowance {
            return false;
        }
        let freeing = self.phase(Phase::TakeEvict);
        if let Some(open) = self.work.open.as_mut() {
            // Released for room: its cell index goes too.
            drop(open.invalidate());
            open.fresh = false;
            open.paused = true;
            self.work.trace.paused = self.work.trace.paused.saturating_add(1);
        }
        drop(freeing);
        self.work.squeezed = true;
        self.refresh(room);
        true
    }

    /// The room's union counted afresh, and its pins read again: the mandatory holdings changed
    /// (an invalidation, a pause, a worker made, an index consumed).
    fn refresh(&self, room: &mut Room) {
        let _counting = self.phase(Phase::TakeRoom);
        room.union = self.scheduler_held();
        self.repin(room);
    }

    /// The room's pins read again from state, within their bounds, and cut, youngest first, to the
    /// allowance beside the mandatory charge and the batches out (not this pick's own admissions,
    /// which were admitted with the pins counted: Ember 4).
    fn repin(&self, room: &mut Room) {
        let floor = self.mandatory_charge().saturating_add(room.out_mandatory);
        room.pins = self.pins_within(std::mem::take(&mut room.pins), floor, room.allowance);
    }

    /// Mandatory work of transaction `tx` needing `need` more: the pins of younger strokes yield
    /// to it for the rest of the pick when that lets it fit (#328 PR 3b2a); whether they did.
    fn yield_pins(&mut self, room: &mut Room, tx: TxId, need: u64) -> bool {
        let Some(pins) = self.pins_yielding(&room.pins, tx) else { return false };
        let floor = self.mandatory_charge().saturating_add(room.mandatory_reserved);
        if floor.saturating_add(pins.bytes).saturating_add(need) > room.allowance {
            return false;
        }
        room.pins = pins;
        true
    }

    /// [`Work::evict_sparing`] for a take's job.
    fn evict_taking(&mut self, allowance: u64, union: &mut Held, reserved: u64, spare: &Spare) {
        let _freeing = self.phase(Phase::TakeEvict);
        self.work.evict_sparing(allowance, union, reserved, spare);
    }

    /// [`Work::give_up_look`] for a take's job.
    fn give_up_taking(&mut self, id: ObjectId, room: &mut Room) {
        let _freeing = self.phase(Phase::TakeEvict);
        self.work.give_up_look(id, &mut room.union);
    }

    /// Reserves `need` more bytes in `room`, evicting looks but `keep`'s and the pinned ones,
    /// oldest first; `false` (nothing reserved) when it still does not fit.
    fn reserve_in(&mut self, room: &mut Room, need: u64, keep: Option<ObjectId>, mandatory: bool) -> bool {
        if room.mandatory(self).saturating_add(need) > room.allowance {
            return false;
        }
        self.evict_taking(room.allowance, &mut room.union, room.reserved.saturating_add(need), &room.pins.spare().look(keep));
        if room.held().saturating_add(need) > room.allowance {
            return false;
        }
        room.reserved = room.reserved.saturating_add(need);
        if mandatory {
            room.mandatory_reserved = room.mandatory_reserved.saturating_add(need);
        }
        true
    }

    /// Reserves `need`, the room of `id`'s look derived afresh, by giving up the look it has (its
    /// previous one, which [`Session::reserve_in`] spares as the input of an incremental
    /// derivation: a fresh one equals it, the module's "incremental and fresh agree"); `false`,
    /// with the look kept and nothing reserved, when the fresh room does not fit beside what
    /// cannot be evicted and the reservations admitted. The look given up is not recorded as
    /// evicted, and nothing keeps it: the job is handed none, so what it held is free before the
    /// job runs. It is given up and the fresh look published within the same
    /// [`Session::work`] call, so between calls the object has a look, stale or fresh.
    fn reserve_afresh(&mut self, room: &mut Room, id: ObjectId, need: u64) -> bool {
        // A pinned look is never given up (#328 PR 3b2a, Ember 1).
        if room.pins.look(id) {
            return false;
        }
        let others = room.reserved.saturating_sub(room.mandatory_reserved);
        if room.mandatory(self).saturating_add(others).saturating_add(need) > room.allowance {
            return false;
        }
        self.give_up_taking(id, room);
        self.reserve_in(room, need, Some(id), false)
    }

    /// Reserves the room of `id`'s warm look (#592) as [`Session::warm_room`] finds it; whether its
    /// stale look was kept, and its treatment; `None` (nothing evicted or reserved) when it does not
    /// fit. Looks of other lands give way, oldest first, but those it spares.
    fn reserve_warm(&mut self, room: &mut Room, id: ObjectId, needs: WarmNeeds) -> Option<(bool, WarmCoast)> {
        let WarmPlan { need, stays, coast, spare } = self.warm_room(room, id, needs)?;
        if !stays {
            self.give_up_taking(id, room);
        }
        self.evict_taking(room.allowance, &mut room.union, room.reserved.saturating_add(need), &spare.look(Some(id)));
        if room.full(need) {
            return None;
        }
        room.reserved = room.reserved.saturating_add(need);
        Some((stays, coast))
    }

    /// Whether `id`'s warm look, needing `needs`, would be admitted now, read without a pick: by the
    /// same calculation as the pick's.
    pub(super) fn warm_fits(&self, id: ObjectId, needs: WarmNeeds) -> bool {
        self.warm_room(&self.room(), id, needs).is_some()
    }

    /// How `id`'s warm look is admitted (#592): what it needs beside its stale look, else with that
    /// look given up; `None` when neither fits. Its coast treatment gets the room it asks for when the
    /// look fits with that, else what is left beside the look derived afresh, as any look's
    /// (`Session::pick`), but beside everything this admission spares; one left out in no less room
    /// before is not tried again. It spares a pinned look, one the host asked for
    /// ([`Session::request_looks`]) and the open land's edge: what those hold, and every reservation
    /// of the batches out, is counted as held, so a look that fits is not refused after an eviction.
    fn warm_room(&self, room: &Room, id: ObjectId, needs: WarmNeeds) -> Option<WarmPlan> {
        let mut spare = room.pins.spare();
        spare.open_edge = true;
        spare.looks.extend(self.work.demand.iter().copied().filter(|d| *d != id));
        // A look lent to a batch out frees nothing either.
        spare.looks.extend(self.work.looks.keys().copied().filter(|l| self.work.lanes.look_lent(*l)));
        let index = room.pins.index().and(self.work.kept_cells.as_ref()).map_or(0, |(_, c)| c.heap_bytes());
        let mut kept = self.mandatory_held();
        for held in spare.looks.iter().filter_map(|l| self.work.look_held.get(l)) {
            kept.add(held);
        }
        let left = |held: &Held| room.allowance.checked_sub(held.upper().saturating_add(index).saturating_add(room.reserved));
        // What is left without its stale look (`None` while that is pinned), and beside it.
        let without = left(&kept).filter(|_| !spare.looks.contains(&id));
        if let Some(own) = self.work.look_held.get(&id) {
            kept.add(own);
        }
        let beside = left(&kept);
        let route = |stale: u64, fresh: u64| {
            if beside.is_some_and(|left| stale <= left) { Some((stale, true)) } else { without.filter(|left| fresh <= *left).map(|_| (fresh, false)) }
        };
        let (way, coast) = match needs.coast {
            None => (route(needs.stale, needs.fresh), WarmCoast::AsStyled),
            Some((base, asked)) => {
                let with = |treatment: u64| route(base.saturating_add(treatment), needs.fresh.saturating_add(treatment));
                let treatment = if with(asked).is_some() { asked } else { asked.min(without.or(beside).unwrap_or(0).saturating_sub(needs.fresh)) };
                if self.work.past_room(id, treatment, asked) {
                    (route(needs.stale, needs.fresh), WarmCoast::Left)
                } else {
                    (with(treatment), WarmCoast::Room(treatment))
                }
            }
        };
        way.map(|(need, stays)| WarmPlan { need, stays, coast, spare })
    }

    /// [`Session::reserve_in`] for a mandatory job handed the cell index kept for `spare.0`, of
    /// `spare.1` bytes (D146 PR 4): charged already, as kept, so `need` is the job's room beside it;
    /// both must fit beside `floor` (`Room::mandatory`, read by the caller), and this call's
    /// eviction spares that index. The index, taken once the room is reserved: the job's from then
    /// on, which this call counts as mandatory. `None`, with nothing reserved, when it does not fit
    /// or the index is not there to take.
    fn reserve_sparing(&mut self, room: &mut Room, floor: u64, need: u64, spare: (ObjectId, u64)) -> Option<OutlineCells> {
        // An index the pins count is in `floor` already (#328 PR 3b2a, Ember 6).
        if floor.saturating_add(need).saturating_add(room.handed_term(Some(spare.0), spare.1)) > room.allowance {
            return None;
        }
        self.evict_taking(room.allowance, &mut room.union, room.reserved.saturating_add(need), &room.pins.spare().index(Some(spare.0)));
        if room.held().saturating_add(need) > room.allowance {
            return None;
        }
        let cells = self.work.take_cells_of(spare.0)?;
        room.reserved = room.reserved.saturating_add(need);
        room.mandatory_reserved = room.mandatory_reserved.saturating_add(need).saturating_add(spare.1);
        Some(cells)
    }

    /// The open land stroke's tail job, for the newest revision fed, if one is due.
    fn open_job(&mut self, room: &mut Room) -> Option<Job> {
        let tx = self.work.open.as_ref()?.tx;
        let pinned = self.pinned_packs();
        let inputs = self.brush_inputs();
        // The outline beneath the stroke is checked before anything else: a change there makes
        // the newest revision due again, even with no new sample.
        let Some((base, limits)) = self.open_base(tx) else {
            self.work.open = None;
            self.refresh(room);
            return None;
        };
        let lod = self.work.lod;
        let open = self.work.open.as_mut()?;
        if open.fresh || !same_target(open.base.as_ref(), base.as_ref()) || open.brushes != inputs {
            // Made, or made again over the outline beneath the stroke as it stands now, or with
            // the brushes resolved now (its cell index kept, to be carried there).
            let kept = open.invalidate();
            open.set_base(base);
            open.brushes = inputs;
            open.fresh = false;
            if kept.is_some() {
                self.work.kept_cells = kept;
            }
        }
        // What it pins as it stands now (#328 PR 3b2a).
        self.repin(room);
        // Whether the next revision derives locally (F2): from the worker's edge, or for a worker
        // yet to be made, from the look's edge it will be handed.
        // A revision that could not be local after all is admitted whole next (`OpenLand::whole_next`).
        let handed_edge = self.look_edge(lod).is_some();
        // What the object's look holds, as counted, when that look is of the outline beneath the
        // stroke, its region drawn at this level of detail (the look whose edge a worker is
        // handed): a whole revision beside it is reserved by it (an estimate; eviction and refusal
        // guard it). Any other look says nothing of a whole revision (review of M1c, m1cv P2-1).
        let look =
            if handed_edge { self.work.open.as_ref().and_then(|o| o.setup.target).and_then(|t| self.work.look_held.get(&t)).map(Held::upper) } else { None };
        let open = self.work.open.as_mut()?;
        let mut local = !open.whole_next
            && match &open.worker {
                Some(w) => w.derives_locally(),
                None => handed_edge,
            };
        // The pen's mandatory state, from the geometry fed so far (the committed outline, the
        // stable chain and the provisional tail), read without copying: its worker, charged what
        // it holds (`TailWorker::retained_bytes`, #74), and, when a revision is due, room for the
        // worker to grow as it computes (its reservation less what it holds) and one more result.
        let due = open.fed > open.computed || open.paused;
        // A worker yet to be made over the object whose index is kept takes that index (charged
        // already, as kept): its room is not reserved twice (review of #167, P3-4). That index is
        // then spared by this call's eviction (N1), and becomes the open tail's: the fit below
        // counts it as mandatory. Not an index pinned for an older final's take (#328 PR 3b2a).
        let target = open.setup.target;
        let handed = match (&open.worker, &self.work.kept_cells) {
            (None, Some((object, cells))) if due && Some(*object) == target && room.pins.index_free_for(*object, tx) => cells.heap_bytes(),
            _ => 0,
        };
        let spare = if handed > 0 { target } else { None };
        let tail_need = TailNeed::of(open, due, handed, look);
        let need_of = |local: bool| tail_need.need(local);
        let mut need = need_of(local);
        // The handed index is counted once: by the pins when they keep it (Ember 6).
        let fits =
            |s: &Session, room: &Room, need: u64| room.mandatory(s).saturating_add(need).saturating_add(room.handed_term(target, handed)) <= room.allowance;
        let mut fit = fits(self, room, need);
        // Short only by the bulk lane's batch out (#328 PR 3b2a, part 2): the revision is skipped,
        // still due, its worker, edge and index kept; never paused or its edge released for a hold
        // that ends when that batch is home.
        if !fit && local && room.idle_fits(self, need, room.handed_term(target, handed)) {
            self.work.lanes.counts.tail_skips = self.work.lanes.counts.tail_skips.saturating_add(1);
            return None;
        }
        // Its target's look is on its way on the bulk lane (#592), and only a whole revision could be
        // taken before it, which does not fit: skipped, still due, and local once the look is home.
        if due && !local && (!fit || room.full(need)) && self.work.open.as_ref().is_some_and(|o| self.look_on_its_way(o, inputs)) {
            self.work.lanes.counts.tail_skips = self.work.lanes.counts.tail_skips.saturating_add(1);
            return None;
        }
        // Its worker's edge goes first (P1b-O4c-c): it only spares the next result a whole
        // derivation, so the revision is then reserved as a whole one (review of M1c, P2-1). Its
        // pin keeps the edge from other work, not from its own fallback (#328 PR 3b2a, review):
        // released, then whole, then paused, as plan §2.2 has it.
        if !fit
            && let Some(open) = self.work.open.as_mut()
            && open.release_edge(&mut room.union)
        {
            self.refresh(room);
            local = false;
            need = need_of(false);
            fit = fits(self, room, need);
        }
        if !fit {
            return self.pause_open(room);
        }
        // A new worker's look, whose edge it is handed, is kept: a local revision derives from it.
        let keep = match self.work.open.as_ref() {
            Some(o) if local && o.worker.is_none() => o.setup.target,
            _ => None,
        };
        if need > 0 {
            self.evict_taking(room.allowance, &mut room.union, room.reserved.saturating_add(need), &room.pins.spare().look(keep).index(spare));
        }
        // The eviction may have taken the edge a local revision was to derive from (the worker's,
        // or the look a new worker is handed): it is then admitted as a whole one, or pauses. With
        // the open land pinned, only after its pin yielded.
        if local
            && let Some(open) = self.work.open.as_ref()
            && !(open.edge.is_some() || (open.worker.is_none() && self.look_edge(lod).is_some()))
        {
            local = false;
            need = need_of(false);
            if !fits(self, room, need) {
                return self.pause_open(room);
            }
            self.evict_taking(room.allowance, &mut room.union, room.reserved.saturating_add(need), &room.pins.spare().index(spare));
        }
        // What eviction could not free, read from what is held (as `reserve_in` does): the fit
        // above counts what cannot be evicted from the structures, which may miss an allocation a
        // pinned look shares with something released meanwhile, or a look lent to a batch out
        // (#328 PR 3b2a, review). The kept index a new worker takes is held already.
        if need > 0 && room.held().saturating_add(need) > room.allowance {
            return self.pause_open(room);
        }
        let budget = self.work.tail_edge_budget();
        let open = self.work.open.as_mut()?;
        if !due {
            return None;
        }
        if open.paused {
            // Room again: resume from the newest input revision fed.
            open.paused = false;
            open.computed = 0;
        }
        let built = open.worker.is_none() && !open.broken;
        if built {
            match tail_worker(&open.setup, open.base.as_ref(), (&self.packs, &pinned), lod, limits, budget) {
                Ok(w) => {
                    // The cell index kept from the object's last stroke, carried at the first result
                    // instead of built (its charge moves into the worker's). Another object's is
                    // dropped: the scheduler holds one land index at a time (review of #167, P2-3);
                    // not one an older final's pin keeps (#328 PR 3b2a).
                    let w = match self.work.kept_cells.take() {
                        Some((object, cells)) if Some(object) == target && room.pins.index_free_for(object, tx) => w.with_cells(cells),
                        Some(kept) if !room.pins.index_free_for(kept.0, tx) => {
                            self.work.kept_cells = Some(kept);
                            w
                        }
                        _ => w,
                    };
                    // The committed outline's edge, from its look of the object as it stands
                    // beneath the stroke (P1b-O4c-c): the first result is derived from it, locally.
                    // Shared with the look, so it adds nothing to the charge while the look stays.
                    let w = match self.look_edge(lod) {
                        Some(detailed) => w.with_edge(&detailed),
                        None => w,
                    };
                    let open = self.work.open.as_mut()?;
                    open.worker_bytes = w.retained_bytes();
                    open.set_edge(w.edge().cloned(), None);
                    open.worker = Some(w);
                }
                Err(_) => open.broken = true,
            }
            self.refresh(room);
            // Made, the worker says whether its first revision can be local (its edge handed over,
            // the field the same); if not, it is admitted as a whole one, or pauses.
            if local && !self.work.open.as_ref().and_then(|o| o.worker.as_ref()).is_some_and(TailWorker::derives_locally) {
                need = need_of(false);
                if !fits(self, room, need) {
                    return self.pause_open(room);
                }
                self.evict_taking(room.allowance, &mut room.union, room.reserved.saturating_add(need), &room.pins.spare());
            }
        }
        let local = local && self.work.open.as_ref().and_then(|o| o.worker.as_ref()).is_some_and(TailWorker::derives_locally);
        // A worker made in this call is held now, as it is (`refresh`): its reservation is what it
        // still needs beside what it holds, read from it, not the estimate it was admitted by.
        if built && let Some(open) = self.work.open.as_ref().filter(|o| o.worker.is_some()) {
            need = TailNeed::of(open, true, 0, look).need(local);
        }
        // What is held now, after the build and every eviction, beside that reservation (#328 PR
        // 3b2a, verify round): the last check before it is reserved.
        if room.held().saturating_add(need) > room.allowance {
            return self.pause_open(room);
        }
        // Its growth and its result are this call's reservation.
        let result_need = need;
        room.reserved = room.reserved.saturating_add(result_need);
        room.mandatory_reserved = room.mandatory_reserved.saturating_add(result_need);
        let open = self.work.open.as_mut()?;
        let worker = open.worker.take()?;
        open.lent_local = local;
        Some(Job::Open(Box::new(OpenJob {
            tx,
            base: open.base.clone(),
            revision: open.fed,
            worker: RwLock::new(Some(worker)),
            stable: Arc::clone(&open.stable),
            tail: open.tail.clone(),
            edge_held: Arc::clone(&open.edge_held),
            local,
            brushes: open.brushes,
            target: open.setup.target,
            is_final: false,
            miss: local && self.work.tail_local_miss,
            fail: local && self.work.tail_local_fail,
        })))
    }

    /// The oldest sealed land stroke's final that is taken now (#328 PR 3b1, N2), among those due
    /// or retried: each one tried that is not taken is left unmade or refused. One that waits for
    /// the bulk hold stops the search (#328 PR 3b2a, part 3): a younger final does not take the
    /// room it waits for.
    fn final_job(&mut self, room: &mut Room) -> Option<Job> {
        let epoch = self.work.wait_epoch();
        let due: Vec<(TxId, bool)> = self
            .work
            .finals
            .map
            .iter()
            .filter(|(_, f)| matches!(f.state, FinalState::Due | FinalState::Retry))
            .map(|(tx, f)| (*tx, f.waited_at == Some(epoch)))
            .collect();
        for (tx, waiting) in due {
            // Still waiting on what it waited on (review): not tried again, and nothing younger
            // takes the room it waits for.
            if waiting {
                room.final_waiting = true;
                return None;
            }
            if let Some(job) = self.take_final(tx, room) {
                return Some(job);
            }
            if room.final_waiting {
                return None;
            }
        }
        None
    }

    /// Stroke `tx`'s final, taken as `open_job` takes the open revision (N2): its land checked
    /// against the object beneath the stroke and the brushes (step 1), local as the open revision
    /// is (2), reserved so (3) or whole, or left unmade for room, never paused and its edge never
    /// released (4), its worker made if it has none (5), without calm (6), at its own revision (7).
    /// A local run short only by the bulk hold waits instead, still due (#328 PR 3b2a, part 3).
    fn take_final(&mut self, tx: TxId, room: &mut Room) -> Option<Job> {
        let pinned = self.pinned_packs();
        let inputs = self.brush_inputs();
        let lod = self.work.lod;
        let Some((base, limits)) = self.final_base(tx) else {
            // No longer pending as sealed: swept.
            self.sweep_finals();
            self.refresh(room);
            return None;
        };
        let f = self.work.finals.map.get_mut(&tx)?;
        f.waited_at = None;
        // Read before step 1 changes anything (Ember 5): only a land found current may wait, since
        // one made again has no worker to keep.
        let current = !(f.land.fresh || !same_target(f.land.base.as_ref(), base.as_ref()) || f.land.brushes != inputs);
        if !current {
            let kept = f.land.invalidate();
            f.land.set_base(base);
            f.land.brushes = inputs;
            f.land.fresh = false;
            if kept.is_some() {
                self.work.kept_cells = kept;
            }
            self.refresh(room);
        } else {
            // What it pins as it stands now (an earlier final's take may have changed that).
            self.repin(room);
        }
        let f = self.work.finals.map.get(&tx)?;
        let target = f.land.setup.target;
        // Refused before any wait: a broken land with no worker has nothing to wait for.
        if f.land.broken && f.land.worker.is_none() {
            return self.refuse_final(tx, room);
        }
        let handed_edge = self.look_edge_of(target, f.land.base.as_ref(), lod).is_some();
        // Recorded with an unmade final only (#592): nothing below reads it.
        let look_at_take = self.look_at_take(target, f.land.base.as_ref(), lod, inputs);
        let look = if handed_edge { target.and_then(|t| self.work.look_held.get(&t)).map(Held::upper) } else { None };
        let mut local = self.final_local(&f.land, f.land.base.as_ref(), lod);
        // Why its run would not be local, read before anything changes the land (part 4).
        let mut why = if f.land.whole_next {
            UnmadeWhy::WholeNext
        } else {
            match f.land.worker.as_ref() {
                None if !handed_edge => UnmadeWhy::NoWorkerNoHandedEdge,
                Some(w) if w.edge().is_none() => UnmadeWhy::WorkerNoEdge,
                Some(w) if !w.derives_locally() => UnmadeWhy::EdgeNotApplicable,
                _ => UnmadeWhy::LocalDidNotFit,
            }
        };
        let handed = match (&f.land.worker, &self.work.kept_cells) {
            (None, Some((object, cells))) if Some(*object) == target && room.pins.index_free_for(*object, tx) => cells.heap_bytes(),
            _ => 0,
        };
        let spare = if handed > 0 { target } else { None };
        let has_worker = f.land.worker.is_some();
        let tail_need = TailNeed::of(&f.land, true, handed, look);
        let need_of = |local: bool| tail_need.need(local);
        let fits =
            |s: &Session, room: &Room, need: u64| room.mandatory(s).saturating_add(need).saturating_add(room.handed_term(target, handed)) <= room.allowance;
        let mut need = need_of(local);
        // Its target's look is on its way on the bulk lane (#592), and only a whole run could be taken
        // before it, which does not fit: it waits for that batch, and is local once it is home.
        if !local && self.look_on_its_way(&f.land, inputs) && (!fits(self, room, need) || room.full(need)) {
            return self.wait_final(tx, room);
        }
        // The pins of younger strokes yield to this final (Ember 4), before it waits or goes whole.
        if !fits(self, room, need) {
            self.yield_pins(room, tx, need.saturating_add(room.handed_term(target, handed)));
        }
        if !fits(self, room, need) && local {
            if current && room.idle_fits(self, need, room.handed_term(target, handed)) {
                return self.wait_final(tx, room);
            }
            local = false;
            why = UnmadeWhy::LocalDidNotFit;
            need = need_of(false);
            if !fits(self, room, need) {
                self.yield_pins(room, tx, need.saturating_add(room.handed_term(target, handed)));
            }
        }
        if !fits(self, room, need) {
            return self.unmade_final(tx, need, why, (has_worker, look_at_take), room);
        }
        let keep = if local && !has_worker { target } else { None };
        if need > 0 {
            self.evict_taking(room.allowance, &mut room.union, room.reserved.saturating_add(need), &room.pins.spare().look(keep).index(spare));
        }
        // The eviction may have taken the edge a local run was to derive from (only after a pin
        // yielded).
        let edge = self.work.finals.map.get(&tx).is_some_and(|f| f.land.edge.is_some());
        if local && !(edge || (!has_worker && self.look_edge_of(target, base_of_final(self, tx).as_ref(), lod).is_some())) {
            local = false;
            why = UnmadeWhy::EdgeEvicted;
            need = need_of(false);
            if !fits(self, room, need) {
                return self.unmade_final(tx, need, why, (has_worker, look_at_take), room);
            }
            self.evict_taking(room.allowance, &mut room.union, room.reserved.saturating_add(need), &room.pins.spare().index(spare));
        }
        // What eviction could not free, read from what is held, as in `open_job`.
        if need > 0 && room.held().saturating_add(need) > room.allowance {
            return self.unmade_final(tx, need, why, (has_worker, look_at_take), room);
        }
        if !has_worker {
            let budget = self.work.tail_edge_budget();
            let f = self.work.finals.map.get(&tx)?;
            match tail_worker(&f.land.setup, f.land.base.as_ref(), (&self.packs, &pinned), lod, limits, budget) {
                Ok(w) => {
                    let w = match self.work.kept_cells.take() {
                        Some((object, cells)) if Some(object) == target && room.pins.index_free_for(object, tx) => w.with_cells(cells),
                        other => {
                            self.work.kept_cells = other;
                            w
                        }
                    };
                    let w = match self.look_edge_of(target, base_of_final(self, tx).as_ref(), lod) {
                        Some(detailed) => w.with_edge(&detailed),
                        None => w,
                    };
                    let f = self.work.finals.map.get_mut(&tx)?;
                    f.land.worker_bytes = w.retained_bytes();
                    f.land.set_edge(w.edge().cloned(), None);
                    f.land.worker = Some(w);
                }
                Err(_) => return self.refuse_final(tx, room),
            }
            self.refresh(room);
            if local && !self.work.finals.map.get(&tx).and_then(|f| f.land.worker.as_ref()).is_some_and(TailWorker::derives_locally) {
                why = UnmadeWhy::BuiltNotLocal;
                need = need_of(false);
                if !fits(self, room, need) {
                    return self.unmade_final(tx, need, why, (has_worker, look_at_take), room);
                }
                self.evict_taking(room.allowance, &mut room.union, room.reserved.saturating_add(need), &room.pins.spare());
            }
        }
        let local = local && self.work.finals.map.get(&tx).and_then(|f| f.land.worker.as_ref()).is_some_and(TailWorker::derives_locally);
        // A worker made in this call is held now: reserved what it still needs beside what it
        // holds, then checked against what is held after the build and every eviction, as in
        // `open_job` (#328 PR 3b2a, verify round).
        if !has_worker && let Some(f) = self.work.finals.map.get(&tx).filter(|f| f.land.worker.is_some()) {
            need = TailNeed::of(&f.land, true, 0, look).need(local);
        }
        if room.held().saturating_add(need) > room.allowance {
            return self.unmade_final(tx, need, why, (has_worker, look_at_take), room);
        }
        let f = self.work.finals.map.get_mut(&tx)?;
        room.reserved = room.reserved.saturating_add(need);
        room.mandatory_reserved = room.mandatory_reserved.saturating_add(need);
        // A retry never holds back its stored result (N15).
        f.local_run = local && !f.retried;
        // Compared with the stored result and with dry: no calm.
        let worker = f.land.worker.take()?.without_calm();
        // Above every revision its worker computed (E1, S1), so it is never refused as stale: the
        // revision kept is that already, and the newest is read in case it is not.
        let revision = f.revision.max(worker.newest().map_or(0, |n| n.saturating_add(1)));
        f.revision = revision.saturating_add(1);
        Some(Job::Open(Box::new(OpenJob {
            tx,
            base: f.land.base.clone(),
            revision,
            worker: RwLock::new(Some(worker)),
            stable: Arc::clone(&f.land.stable),
            tail: Vec::new(),
            edge_held: Arc::clone(&f.land.edge_held),
            local,
            brushes: f.land.brushes,
            target,
            is_final: true,
            miss: local && self.work.tail_local_miss,
            fail: local && self.work.tail_local_fail,
        })))
    }

    /// Stroke `tx`'s final waits for the bulk hold (#328 PR 3b2a, part 3), or for its target's look,
    /// out on that lane (#592): nothing changes but the
    /// epoch it waits since, and (a `Due` one) that it holds back its stored result, which would
    /// otherwise take the index its worker is to keep and build a second beside it (Ember 5). A
    /// `Retry` never holds back its stored result (N15), waiting or not. Not taken; nothing is
    /// counted unmade, evicted, built, invalidated or reserved.
    fn wait_final(&mut self, tx: TxId, room: &mut Room) -> Option<Job> {
        let epoch = self.work.wait_epoch();
        if let Some(f) = self.work.finals.map.get_mut(&tx) {
            f.waited_at = Some(epoch);
            if f.state == FinalState::Due {
                f.local_run = true;
            }
        }
        self.work.lanes.counts.final_waits = self.work.lanes.counts.final_waits.saturating_add(1);
        room.final_waiting = true;
        None
    }

    /// Stroke `tx`'s final does not fit the room even as a whole run, needing `need`, gone whole
    /// for `why`: unmade for room until it fits (N15), counted by why and recorded with the room
    /// (#328 PR 3b2a, part 4). Not taken.
    fn unmade_final(&mut self, tx: TxId, need: u64, why: UnmadeWhy, (had_worker, look): (bool, LookAtTake), room: &Room) -> Option<Job> {
        let free = self.work.free;
        let mandatory = room.mandatory(self);
        let counts = &mut self.work.lanes.counts;
        let f = self.work.finals.map.get_mut(&tx)?;
        let retry = f.retried;
        if !retry {
            counts.finals_unmade_room = counts.finals_unmade_room.saturating_add(1);
            if let Some(n) = counts.finals_unmade_room_by.get_mut(why.index()) {
                *n = n.saturating_add(1);
            }
        }
        f.state = FinalState::Unmade(FinalUnmade::Room);
        f.unmade_need = need;
        f.unmade_free = free;
        f.local_run = false;
        f.retried = false;
        let records = &mut self.work.unmade_records;
        if records.len() >= UNMADE_RECORDS {
            records.pop_front();
        }
        records.push_back(UnmadeRecord { tx, why, need, free, allowance: room.allowance, mandatory, pinned: room.pins.bytes, retry, had_worker, look });
        None
    }

    /// Stroke `tx`'s final has no worker and none can be made: refused. Not taken.
    fn refuse_final(&mut self, tx: TxId, room: &mut Room) -> Option<Job> {
        if let Some(f) = self.work.finals.map.get_mut(&tx) {
            f.state = FinalState::Refused(FinalRefused::Other);
            f.local_run = false;
            f.retried = false;
            self.work.lanes.counts.finals_refused_other = self.work.lanes.counts.finals_refused_other.saturating_add(1);
        }
        self.refresh(room);
        None
    }

    /// The open tail does not fit even without any look: it pauses, its worker and results
    /// released (drawn by its plain edge, the ladder at its last step), until it does.
    fn pause_open(&mut self, room: &mut Room) -> Option<Job> {
        let freeing = self.phase(Phase::TakeEvict);
        let open = self.work.open.as_mut()?;
        if !open.paused {
            // Released for room: its cell index goes too.
            drop(open.invalidate());
            open.fresh = false;
            open.paused = true;
            self.work.trace.paused = self.work.trace.paused.saturating_add(1);
        }
        drop(freeing);
        self.work.tail_squeezed = true;
        self.refresh(room);
        None
    }

    /// The edge of the open stroke's target's look, when the look is of the object as it stands
    /// beneath the stroke at level of detail `lod` (P1b-O4c-c): what a new worker is handed.
    fn look_edge(&self, lod: Lod) -> Option<Arc<fantasymapcraft_region::Detailed>> {
        let open = self.work.open.as_ref()?;
        self.look_edge_of(open.setup.target, open.base.as_ref(), lod)
    }

    /// The edge of `target`'s look when the look is of `base`, the object as it stands beneath a
    /// stroke, at level of detail `lod`: what a new worker over it is handed.
    pub(super) fn look_edge_of(&self, target: Option<ObjectId>, base: Option<&Arc<Object>>, lod: Lod) -> Option<Arc<fantasymapcraft_region::Detailed>> {
        let look = self.work.looks.get(&target?)?;
        if !current(look, base?) || look.brushes != self.brush_inputs() {
            return None;
        }
        match &look.drawing {
            Drawing::Region { detailed, lod_bits, .. } if *lod_bits == lod.mu_per_px.to_bits() => Some(Arc::clone(detailed)),
            _ => None,
        }
    }

    /// The state of `target`'s look for a stroke over `base` at level of detail `lod`, under brush
    /// inputs `inputs` (the take's own): why [`Session::look_edge_of`] hands an edge or not, judged
    /// in its order (#592's diagnostics; it decides nothing). An eviction counts only at `base`'s
    /// revision, as [`Session::look_state`] counts it: one at an earlier revision is a look missing.
    fn look_at_take(&self, target: Option<ObjectId>, base: Option<&Arc<Object>>, lod: Lod, inputs: BrushInputs) -> LookAtTake {
        let Some(target) = target else { return LookAtTake::NoObject };
        let Some(look) = self.work.looks.get(&target) else {
            let evicted_now = base.is_some_and(|b| self.work.evictions.get(&target).is_some_and(|e| e.generation == b.generation()));
            return if evicted_now { LookAtTake::Evicted } else { LookAtTake::Missing };
        };
        // With no object beneath the stroke (removed), its look is of a revision that is gone.
        if !base.is_some_and(|b| current(look, b)) {
            return LookAtTake::OtherRevision;
        }
        if look.brushes != inputs {
            return LookAtTake::OtherBrushes;
        }
        match &look.drawing {
            Drawing::Region { lod_bits, .. } if *lod_bits == lod.mu_per_px.to_bits() => LookAtTake::Handed,
            Drawing::Region { .. } => LookAtTake::OtherLod,
            Drawing::Smooth { .. } => LookAtTake::Smooth,
            Drawing::Refused { .. } => LookAtTake::Refused,
            Drawing::Ink { .. } | Drawing::Bodies { .. } => LookAtTake::Other,
        }
    }

    /// The open tail's worker `worker`, back from a job of stroke `tx` over `base` under brush
    /// inputs `brushes`: `Some` with it when the stroke takes it back (its lending over), `None`
    /// when it is dropped, its cell index kept for the outline now (#328 PR 3a, contract points
    /// 3 and 7): the stroke was sealed or withdrawn while it was out, a sealed stroke needed its
    /// room meanwhile (it pauses now), or the outline beneath the stroke or the brush inputs moved
    /// on (checked against the outline as it stands, not only as last seen).
    fn tail_home(
        &mut self,
        tx: TxId,
        base: Option<&Arc<Object>>,
        brushes: BrushInputs,
        target: Option<ObjectId>,
        worker: Option<TailWorker>,
    ) -> Option<Option<TailWorker>> {
        // Closed while it was out: its index goes to the target, as the seal keeps it.
        if let Some((closed, target)) = self.work.lanes.closing
            && closed == tx
        {
            self.work.lanes.closing = None;
            if let (Some(object), Some(mut w)) = (target, worker)
                && let Some(cells) = w.take_cells()
            {
                self.work.kept_cells = Some((object, cells));
            }
            return None;
        }
        let now = self.open_base(tx).map(|(b, _)| b);
        let inputs = self.brush_inputs();
        let Some(open) = self.work.open.as_mut().filter(|o| o.tx == tx) else {
            // No stroke takes it back (#328 PR 3b1, S10): its index is kept for its target.
            self.keep_worker_cells(target, worker);
            return None;
        };
        open.lent = false;
        if std::mem::take(&mut open.yield_on_return) {
            // Released for room, as `yield_preview` releases it: its cell index goes too.
            drop(worker);
            drop(open.invalidate());
            open.fresh = false;
            open.paused = true;
            self.work.trace.paused = self.work.trace.paused.saturating_add(1);
            self.work.squeezed = true;
            return None;
        }
        if open.fresh
            || !now.is_some_and(|now| same_target(now.as_ref(), base))
            || !same_target(open.base.as_ref(), base)
            || brushes != inputs
            || open.brushes != inputs
        {
            drop(open.invalidate());
            // The returned worker's cell index, kept to be carried to the outline now.
            let target = open.setup.target;
            if let (Some(object), Some(mut w)) = (target, worker)
                && let Some(cells) = w.take_cells()
            {
                self.work.kept_cells = Some((object, cells));
            }
            return None;
        }
        Some(worker)
    }

    /// A job a cancel kept from running: what it was lent comes home (#328 PR 3a, contract
    /// point 5): the tail's worker (its revision still due), a cell index.
    pub(super) fn unrun(&mut self, job: Job) {
        match job {
            Job::Open(job) => {
                let OpenJob { tx, base, brushes, worker, target, revision, is_final, .. } = *job;
                let worker = worker.into_inner().unwrap_or_else(std::sync::PoisonError::into_inner);
                if is_final || self.awaits_open(tx) {
                    let home = Home { tx, base, brushes, target, revision };
                    if is_final {
                        self.final_home(home, worker, Return::Unrun);
                    } else {
                        self.awaited_home(home, worker, Return::Unrun);
                    }
                    return;
                }
                if let Some(worker) = self.tail_home(tx, base.as_ref(), brushes, target, worker)
                    && let Some(open) = self.work.open.as_mut().filter(|o| o.tx == tx)
                {
                    open.worker_bytes = worker.as_ref().map_or(0, TailWorker::retained_bytes);
                    open.set_edge(worker.as_ref().and_then(TailWorker::edge).cloned(), None);
                    open.worker = worker;
                }
            }
            Job::Sealed { tx, awaiting, cells, .. } => {
                let cells = (*cells).into_inner().unwrap_or_else(std::sync::PoisonError::into_inner);
                match (cells, &*awaiting) {
                    (Some(cells), Waiting::Stroke(a)) => self.work.keep_cells(a.object, cells),
                    (Some(cells), Waiting::Deep(d)) => self.keep_deep_cells(tx, d.object, cells),
                    (None, _) => {}
                }
            }
            Job::Derived(_) => {}
        }
    }

    pub(super) fn publish_done(&mut self, job: Job, done: Done) -> Fate {
        match (job, done) {
            (Job::Open(job), Done::Open(done)) => {
                let (OpenJob { tx, base, revision, brushes, target, is_final, .. }, (worker, result, edge_held)) = (*job, *done);
                // A final's, or the open revision a final waits for (#328 PR 3b1, S2, S10).
                if is_final {
                    return self.final_home(Home { tx, base, brushes, target, revision }, worker, Return::Done(result, edge_held));
                }
                if self.awaits_open(tx) {
                    return self.awaited_home(Home { tx, base, brushes, target, revision }, worker, Return::Done(result, edge_held));
                }
                let Some(worker) = self.tail_home(tx, base.as_ref(), brushes, target, worker) else { return Fate::Stale };
                let Some(open) = self.work.open.as_mut().filter(|o| o.tx == tx) else { return Fate::Stale };
                open.worker_bytes = worker.as_ref().map_or(0, TailWorker::retained_bytes);
                open.set_edge(worker.as_ref().and_then(TailWorker::edge).cloned(), Some(edge_held));
                open.worker = worker;
                if !matches!(result, Ok(None)) {
                    open.computed = open.computed.max(revision);
                }
                match result {
                    // Not local after all, nothing made: due again, admitted as a whole revision.
                    Ok(None) => {
                        open.whole_next = true;
                        Fate::Stale
                    }
                    Ok(Some((r, held, own))) => {
                        open.whole_next = false;
                        open.newest_own = Some(own);
                        open.newest_table = held.table_bytes();
                        open.board.offer(revision, r, held);
                        Fate::Applied
                    }
                    Err(_) => {
                        open.broken = true;
                        Fate::Failed
                    }
                }
            }
            (Job::Sealed { tx, revision, awaiting, .. }, Done::Sealed(done)) => {
                let (result, cells) = *done;
                let mut deep_cells = None;
                match (cells, &*awaiting) {
                    (Some(cells), Waiting::Stroke(a)) => self.work.keep_cells(a.object, cells),
                    (Some(cells), Waiting::Deep(d)) => deep_cells = Some((d.object, cells)),
                    (None, _) => {}
                }
                let result = Box::new(result);
                let failed = result.is_err();
                let fate = match self.publish_evaluation(tx, revision, &awaiting, *result) {
                    super::super::Publication::Dropped => Fate::Stale,
                    super::super::Publication::Applied if failed => Fate::Failed,
                    super::super::Publication::Applied => Fate::Applied,
                };
                // A deep edit's index, kept only for the stack its result staged (D146 PR 4).
                if let Some((object, cells)) = deep_cells {
                    self.keep_deep_cells(tx, object, cells);
                }
                fate
            }
            (Job::Derived(job), Done::Derived(look)) => {
                let Some((look, held)) = *look else {
                    // Not local after all, nothing made: due again, and the object's next looks
                    // admitted whole, whatever their revision (#485).
                    self.work.trace.not_local = self.work.trace.not_local.saturating_add(1);
                    self.work.whole_next.insert(job.object.id());
                    return Fate::Unmade;
                };
                let id = look.object.id();
                let now = self.view().0.and_then(|m| m.object(id).cloned());
                // Made of the object as it stands, and with the brushes resolved now.
                if !now.is_some_and(|o| current(&look, &o)) || job.brushes != self.brush_inputs() || job.styles != self.style_inputs() {
                    return Fate::Stale;
                }
                let refused = matches!(look.drawing, Drawing::Refused { .. });
                // A treatment tried and left out past its room is not tried again until there is
                // more room or its coast is smaller; one tried otherwise forgets that.
                if let Some(CoastRoom::Bytes { room, asked }) = job.coast {
                    if look.coast_left_out.as_ref().is_some_and(|m| m.key() == COAST_PAST_ITS_ROOM) {
                        self.work.coast_past_room.insert(id, (room, asked));
                    } else {
                        self.work.coast_past_room.remove(&id);
                    }
                }
                self.work.insert_held(look, held);
                if refused { Fate::Failed } else { Fate::Applied }
            }
            _ => Fate::Stale,
        }
    }

    /// The jobs waiting now: sealed strokes without their stored result, and looks out of date.
    pub(super) fn backlog(&self) -> usize {
        let waiting = self.waiting_targets();
        let open_stroke = self.open_stroke();
        let sealed = self.pending.iter().filter(|p| p.result.awaiting.is_some()).count();
        let (inputs, styles) = (self.brush_inputs(), self.style_inputs());
        let looks = self
            .painted_objects()
            .iter()
            .filter(|(o, _)| !waiting.contains(&o.id()) && self.need_look(o, open_stroke, (inputs, styles)) == Need::Derive)
            .count();
        sealed + looks
    }
}

/// What a stored result or deep edit waiting as `awaiting` is reserved.
pub(super) fn stored_need(awaiting: &Waiting) -> u64 {
    match awaiting {
        Waiting::Stroke(a) => {
            let radius = a.recipe.body.size.to_mu(a.ribbon.draw_scale).0 * 512.0;
            a.others.iter().fold(hold::stroke(a.before.as_ref(), &a.ribbon, radius), |n, o| n.saturating_add(hold::stroke(Some(&o.before), &o.ribbon, radius)))
        }
        // A deep edit's replay working memory (P1b-T3), reserved as a stroke's is.
        Waiting::Deep(d) => d.max_bytes,
    }
}

/// The object beneath stroke `tx`'s final as its land holds it.
fn base_of_final(s: &Session, tx: TxId) -> Option<Arc<Object>> {
    s.work.finals.map.get(&tx).and_then(|f| f.land.base.clone())
}

/// What a tail revision is reserved (P1b-M1c, #74): `open_job`'s rule, which a final's take
/// shares (#328 PR 3b1, N2 step 3).
struct TailNeed {
    size: hold::TailSize,
    look: Option<u64>,
    due: bool,
    has_worker: bool,
    worker_bytes: u64,
    handed: u64,
    newest: Option<u64>,
    table: u64,
    record_table: u64,
}

impl TailNeed {
    /// The numbers of `land`'s next revision (`due`), its worker handed an index of `handed`
    /// bytes and a look holding `look`.
    fn of(land: &super::OpenLand, due: bool, handed: u64, look: Option<u64>) -> TailNeed {
        TailNeed {
            // The take merges borrowed edge and base address lists in one allocation, at most
            // their combined lengths (also when addresses overlap); capacities bound those
            // lengths and include every allocated slot, not just distinct addresses (#593).
            record_table: land.edge_held.table_bytes().saturating_add(land.base_held.table_bytes()),
            size: hold::TailSize::of(land.base_size, &land.stable, &land.tail),
            look,
            due,
            has_worker: land.worker.is_some(),
            worker_bytes: land.worker_bytes,
            handed,
            newest: land.newest_own,
            // The table a result's count is made into: the newest's, or before any, twice the
            // object's beneath (a result holds the outline and its edge).
            table: if land.newest_table > 0 { land.newest_table } else { land.base_held.table_bytes().saturating_mul(2) },
        }
    }

    /// The reservation of a `local` (or whole) revision: room for the worker to grow as it
    /// computes (its reservation less what it holds) and one more result.
    fn need(&self, local: bool) -> u64 {
        // A worker yet to be made and handed the kept index builds none: its room is the rest,
        // and only what the index it is handed falls short of the estimate (review of M1c: the
        // handed index is no room for the rest of a new worker).
        let room = hold::worker(&self.size, local, self.look);
        let index = hold::index(&self.size);
        let grow = match (self.due, self.has_worker) {
            (false, _) => 0,
            (true, true) => room.saturating_sub(self.worker_bytes),
            (true, false) => room.saturating_sub(index).saturating_add(index.saturating_sub(self.handed)),
        };
        grow.saturating_add(if self.due { hold::tail_result(&self.size, self.newest, self.table, local, self.look) } else { 0 }).saturating_add(if self.due {
            self.record_table
        } else {
            0
        })
    }
}

/// The water set `core`'s style in `look` asks for, if any: its water line, with its coast
/// treatment (`derive::coast_treatment` of its coast table and the map's `seed`, at `lod`) when it
/// has one; and why a coast table it has is left out, if it is (it cannot be made into a
/// treatment, or there is no water line to draw it beside). Without `treatments` the coast table is
/// not read: the water line alone, as before coast treatments.
fn set_style(look: Option<&Look>, core: CoreKind, seed: fantasymapcraft_base::Seed, lod: Lod, treatments: bool) -> (Option<SetStyle>, Option<CoastRoom>) {
    let Some(style) = StyleKey::new(core.id()).ok().and_then(|key| look?.styles.get(&key)) else { return (None, None) };
    let line = style.water_line.and_then(|w| WaterLine::new(Mu(w.distance), Mu(w.width)).ok());
    let coast = style.coast.filter(|_| treatments).map(|c| fantasymapcraft_derive::coast_treatment(&c, seed));
    match (line, coast) {
        (None, None) => (None, None),
        (None, Some(_)) => (None, Some(CoastRoom::Left(Message::new(COAST_WITHOUT_WATER_LINE)))),
        (Some(line), None) => (Some(SetStyle { line, coast: None }), None),
        (Some(line), Some(Ok(t))) => (Some(SetStyle { line, coast: Some((t, lod)) }), None),
        (Some(line), Some(Err(e))) => (Some(SetStyle { line, coast: None }), Some(CoastRoom::Left(coast_refused(&e)))),
    }
}

/// The worker tail of the stroke `setup` describes, over `base` (none for a new object).
fn tail_worker(
    setup: &TailStart,
    base: Option<&Arc<Object>>,
    (packs, pinned): (&[Arc<Pack>], &[PackKey]),
    lod: Lod,
    limits: fantasymapcraft_base::Limits,
    edge: EdgeBudget,
) -> Result<TailWorker, String> {
    let say = |e: fantasymapcraft_brush::BrushError| e.message().english();
    let painted = base.and_then(|o| painted_of(o));
    let committed = painted.map_or_else(Outline::empty, |p| p.outline.clone());
    let mut styles = match painted {
        Some(p) => edge_styles(p, |b| recipe_in(packs, pinned, b)).map_err(say)?.0,
        None => EdgeStyles::new(),
    };
    styles.insert(Owner::Entry(setup.owner), EdgeStyle::of(&setup.recipe, setup.seed, setup.draw_scale, &setup.overrides).map_err(say)?);
    let evaluator = Evaluator::new(&setup.recipe, setup.draw_scale, &setup.overrides, setup.min_feature).map_err(say)?;
    TailWorker::new(TailSetup {
        committed,
        owner: setup.owner,
        mode: setup.mode,
        recipe: &setup.recipe,
        evaluator: &evaluator,
        styles,
        lod,
        limits,
        body: BodyBudget::of(&setup.recipe.budget),
        edge,
    })
    .map_err(say)
}

#[cfg(test)]
#[path = "pins_tests.rs"]
mod pins_tests;

#[cfg(test)]
mod tests {
    //! Looks follow the brush inputs (CO2 plan §2.1): a change of the map's pins alone, with the
    //! object and the packs as they were, derives its look again, and a look made under the inputs
    //! before is never published after them.

    use fantasymapcraft_base::ObjectId;
    use fantasymapcraft_derive::{CancelToken, InOrder, NoProgress};
    use fantasymapcraft_doc::{MapKind, PackRef, RefId};
    use fantasymapcraft_pack::PackLimits;
    use serde_json::{Value, json};

    use super::super::{Done, Fate, Job};
    use super::*;
    use crate::{Authority, Caller, Registry, Session, WorkBudget};

    /// A `land-rough` version 1 of our own, written for this test, rougher than the development
    /// pack's: beside it, unpinned, the brush is refused as a conflict.
    const RIVAL: &str = r#"format = 1
id = "land-rough"
version = 1
name = "Rival land"
kind = "region"
compose = "unite"

[hand]

[hand.mouse]
speed_to_pressure = { points = [[0.0, 1.0], [1.0, 1.0]] }
taper_in = { px = 24.0 }
taper_out = { px = 24.0 }

[body]
nib = "round"
size = { px = 40.0 }
min_size_ratio = 0.25
end_taper = { length = { px = 0.0 } }

[[edge]]
rough = { amp = { px = 9.0 }, scale = { px = 28.0 }, octaves = 4, style = "ragged" }

[budget]
max_vertices_per_mu = 65536
max_cells = 1
max_instances = 0
"#;

    fn rival() -> Pack {
        let manifest = "format = 1\nid = \"rival\"\nversion = 1\nname = \"Rival\"\nlicence = \"MIT OR Apache-2.0\"\nmodes = [\"world\"]\n";
        Pack::load(&[("pack.toml", manifest.as_bytes()), ("brushes/land-rough.toml", RIVAL.as_bytes())], &PackLimits::default()).unwrap()
    }

    fn invoke(r: &Registry, s: &mut Session, name: &str, params: Value) -> Value {
        r.invoke(s, name, params, &Authority::without_files(Caller::Cli), &CancelToken::new(), &NoProgress).unwrap().value
    }

    /// The committed map pinning `packs` (none: unpinned), the object and the packs unchanged.
    fn pin(s: &mut Session, packs: &[&Pack]) {
        let map = s.committed.as_ref().unwrap();
        let refs = packs
            .iter()
            .map(|p| PackRef { id: RefId::new(p.manifest().id.as_str()).unwrap(), version: p.manifest().version, content_hash: p.content_hash(), name: None })
            .collect();
        s.committed = Some(map.with_look(map.look().clone(), refs).unwrap());
    }

    /// A session with the development pack and a rival `land-rough` 1 loaded, its map pinning the
    /// development pack, and a land object painted with `land-rough`: found in the pinned pack.
    fn fixture() -> (Session, ObjectId) {
        let r = Registry::with_all_tools().unwrap();
        let development = crate::looks::development_pack().unwrap();
        let mut s = Session::new().with_look(crate::looks::development(MapKind::World).unwrap()).with_packs([development.clone(), rival()]);
        invoke(&r, &mut s, "map.new", json!({"kind": "world"}));
        pin(&mut s, &[&development]);
        let out = invoke(
            &r,
            &mut s,
            "brush.stroke",
            json!({
                "brush": {"id": "land-rough", "version": 1}, "mode": "add",
                "new": {"kind": "region", "core": "world.land"},
                "input": {"device": "mouse", "samples": [
                    {"t_ms": 0.0, "x": 100.0, "y": 100.0, "scale": 0.5},
                    {"t_ms": 8.0, "x": 160.0, "y": 110.0, "scale": 0.5},
                    {"t_ms": 16.0, "x": 220.0, "y": 100.0, "scale": 0.5}
                ]}
            }),
        );
        (s, ObjectId::from_raw(out["ids"]["object"].as_u64().unwrap()).unwrap())
    }

    fn until_idle(s: &mut Session) {
        for _ in 0..64 {
            if s.work(&InOrder, WorkBudget::default()).unwrap().backlog == 0 {
                return;
            }
        }
        panic!("the scheduler did not settle");
    }

    #[test]
    fn a_change_of_the_maps_pins_alone_derives_its_looks_again() {
        let (mut s, land) = fixture();
        until_idle(&mut s);
        assert!(s.look_of(land).unwrap().brushes_refused.is_empty(), "pinned, the development brush is found");
        // Unpinned, the two packs' `land-rough` 1 conflict: the look is made again, plain, said.
        pin(&mut s, &[]);
        until_idle(&mut s);
        let look = s.look_of(land).unwrap();
        assert!(look.brushes_refused.iter().any(|m| m.english().contains("differently")), "{:?}", look.brushes_refused);
        // Pinned again: found again.
        pin(&mut s, &[&crate::looks::development_pack().unwrap()]);
        until_idle(&mut s);
        assert!(s.look_of(land).unwrap().brushes_refused.is_empty());
    }

    #[test]
    fn a_look_made_before_the_pins_changed_is_not_published() {
        let (mut s, land) = fixture();
        let jobs = s.pick(true, true, MAX_JOBS, None).jobs;
        assert!(jobs.iter().any(|j| matches!(j, Job::Derived(d) if d.object.id() == land)), "the land's look is due");
        // The pins change while it is being derived.
        pin(&mut s, &[]);
        for job in jobs {
            let derived = matches!(&job, Job::Derived(_));
            let done: Done = job.run(&fantasymapcraft_derive::CancelToken::new());
            let fate = s.publish_done(job, done);
            if derived {
                assert!(matches!(fate, Fate::Stale), "a look of the inputs before is published");
            }
        }
        assert!(s.look_of(land).is_none(), "nothing of the inputs before is drawn");
        until_idle(&mut s);
        assert!(!s.look_of(land).unwrap().brushes_refused.is_empty(), "derived under the inputs now");
    }

    const MAX_JOBS: usize = 16;
}
