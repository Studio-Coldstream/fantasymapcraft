//! What the scheduler holds and charges, and the eviction of derived looks to fit the room.

use std::collections::VecDeque;
use std::ops::{Deref, DerefMut};
use std::sync::{Arc, OnceLock};

use fantasymapcraft_base::{ObjectId, TxId};
use fantasymapcraft_doc::{Generation, Object};

use super::hold::{self, Held, Holding};
use super::pins::Spare;
use super::{Eviction, Session, State};
use crate::session::Phase;
use crate::stroke::{Awaiting, Evaluated, Waiting};

/// Pending edits and their memoized mandatory holdings. All mutable access invalidates the
/// count *before* handing out access, including mutation through indexing or `iter_mut`.
/// Keeping this boundary at the container covers admission, publication, rebase, removal and
/// clear alike; read-only scheduler calls reuse the same address-deduplicated total.
#[derive(Debug, Default)]
pub(in crate::session) struct PendingQueue {
    edits: VecDeque<crate::session::Pending>,
    held: OnceLock<Held>,
    /// The oldest transaction/revision whose bulk reservation failed after all yields.
    /// Mutable queue access invalidates this observation along with the cached holdings.
    pub(in crate::session) blocked: Option<(TxId, u64)>,
    stored_needs: OnceLock<Vec<(TxId, u64)>>,
    #[cfg(test)]
    walks: std::sync::atomic::AtomicU64,
}

impl Clone for PendingQueue {
    fn clone(&self) -> Self {
        // Cloning owned inputs can change their capacities. Count the clone's actual holdings.
        Self { edits: self.edits.clone(), ..Self::default() }
    }
}

impl Deref for PendingQueue {
    type Target = VecDeque<crate::session::Pending>;

    fn deref(&self) -> &Self::Target {
        &self.edits
    }
}

impl DerefMut for PendingQueue {
    fn deref_mut(&mut self) -> &mut Self::Target {
        self.held.take();
        self.blocked = None;
        self.stored_needs.take();
        &mut self.edits
    }
}

impl PendingQueue {
    pub(super) fn stored_needs(&self) -> &[(TxId, u64)] {
        self.stored_needs
            .get_or_init(|| self.edits.iter().filter_map(|p| p.result.awaiting.as_ref().map(|a| (p.input.tx, super::pick::stored_need(a)))).collect())
    }

    pub(super) fn held(&self) -> &Held {
        self.held.get_or_init(|| self.walk_held().freeze_kept_compact())
    }
}

impl State {
    fn record_eviction(&mut self, id: ObjectId, generation: Generation, free: u64) {
        self.evictions.insert(id, Eviction { generation, free, demand_epoch: self.demand_epoch });
        self.evicted.insert(id);
        self.trace.evicted = self.trace.evicted.saturating_add(1);
    }

    /// Evicts `id`'s look, taking what it held out of `union`; whether it had one. It is recorded
    /// with the free room left once `reserved` more is counted beside the union.
    pub(super) fn evict_id(&mut self, id: ObjectId, union: &mut Held, allowance: u64, reserved: u64) -> bool {
        if let Some(at) = self.derived_at.remove(&id) {
            self.order.remove(&at);
        }
        let Some((look, held)) = self.remove_look(id) else { return false };
        union.remove(&held);
        let free = allowance.saturating_sub(union.upper().saturating_add(reserved));
        self.record_eviction(id, look.object.generation(), free);
        true
    }

    /// Takes `id`'s look out, and what it held out of `union`, without recording an eviction:
    /// its object's look is about to be derived afresh ([`Session::reserve_afresh`]).
    pub(super) fn give_up_look(&mut self, id: ObjectId, union: &mut Held) {
        if let Some(at) = self.derived_at.remove(&id) {
            self.order.remove(&at);
        }
        if let Some((_, held)) = self.remove_look(id) {
            union.remove(&held);
        }
    }

    /// Marks `object` evicted without a look (too large for the free room `free`).
    pub(super) fn evict_unfit(&mut self, object: &Object, free: u64) {
        self.record_eviction(object.id(), object.generation(), free);
    }

    /// Evicts until `union` (everything charged, its owners counted) and `reserved` more fit
    /// `allowance`, sparing what `spare` names (the pins of #328 PR 3b2a, and the caller's own look
    /// and index: review of #167, N1). The kept index goes first, then the prefix checkpoints, then
    /// the open tail's edge, then looks, oldest first.
    pub(super) fn evict_sparing(&mut self, allowance: u64, union: &mut Held, reserved: u64, spare: &Spare) {
        // The kept cell index goes first: it only spares the object's next stroke a build.
        if union.upper().saturating_add(reserved) > allowance
            && self.kept_cells.as_ref().is_some_and(|(object, _)| Some(*object) != spare.index)
            && let Some((_, cells)) = self.kept_cells.take()
        {
            union.owned = union.owned.saturating_sub(cells.heap_bytes());
        }
        // Then the prefix checkpoints of land objects (P1b-O5b), least recently fed first: they
        // only spare a deep edit part of its replay.
        while union.upper().saturating_add(reserved) > allowance && self.evict_ladder(union) {}
        // Then the open tail's edge kept for its next derivation (P1b-O4c-c): it only spares the
        // next result a derivation through the whole outline. Not while it is pinned.
        if union.upper().saturating_add(reserved) > allowance
            && !spare.open_edge
            && let Some(open) = self.open.as_mut()
        {
            open.release_edge(union);
        }
        // A look a batch out derives from is lent (#328 PR 3a, contract point 3): never evicted
        // while it is out (its job holds it, so its eviction would free nothing). A pinned look
        // is not evicted either.
        while union.upper().saturating_add(reserved) > allowance {
            let Some(id) = self.order.values().copied().find(|id| !spare.looks.contains(id) && !self.lanes.look_lent(*id)) else { break };
            self.evict_id(id, union, allowance, reserved);
        }
    }
}

impl Session {
    /// Gives way for `need` more bytes within the derived allowance, as an admitted job's room is
    /// made: the kept cell index, prefix checkpoints, the open tail's edge and looks go, oldest
    /// first, as far as they free it (what cannot be evicted stays). Whether the job runs is not
    /// decided here ([`Session::committed_room`]).
    ///
    /// The job is of transaction `tx`: the pins of younger strokes yield to it, as they do to every
    /// older mandatory job (#328 PR 3b2a, review: a deep edit staged again and computed at its
    /// commit is the oldest pending, so nothing of the pins is spared for it).
    pub(crate) fn room_for(&mut self, need: u64, tx: TxId) {
        let allowance = self.derived_allowance();
        let mut union = self.scheduler_held();
        let pins = self.pins_at(allowance);
        let pins = self.pins_yielding(&pins, tx).unwrap_or(pins);
        self.work.evict_sparing(allowance, &mut union, need, &pins.spare());
    }

    /// What the session's budget leaves beside the committed document (#271b): the configured
    /// budget less the committed map's bytes, as the ledger's walk counts them. A function of the
    /// document and the configuration only, not of what workers or pending results hold, so a
    /// deep edit staged again past its estimate is refused against it the same way however the
    /// work was scheduled.
    pub(crate) fn committed_room(&self) -> u64 {
        let committed = self.map().map_or(0, |m| {
            crate::memory::measure(Some(m), std::iter::empty(), std::iter::empty(), &[], &std::collections::BTreeMap::new(), self.limits.max_visits)
                .accounts
                .committed
        });
        self.limits.budget.saturating_sub(committed)
    }

    /// What the scheduler holds now, counted afresh: everything it keeps alive, each shared
    /// allocation once (its upper count; [`crate::Accounts::derived`] is the last one recorded).
    pub fn scheduler_charge(&self) -> u64 {
        self.scheduler_held().upper()
    }

    /// What the scheduler may hold ([`crate::memory`]): the derived cap, and no more than the
    /// budget leaves beside everything else the session held when last measured (caches aside:
    /// the host evicts those first).
    pub(crate) fn derived_allowance(&self) -> u64 {
        let others = self.accounts.fixed().saturating_add(self.accounts.history);
        self.limits.derived_cap.min(self.limits.budget.saturating_sub(others))
    }

    /// Evicts looks, oldest first, until what the scheduler holds (its upper count) fits the
    /// allowance, and records that count until the next measurement.
    pub(crate) fn evict_derived(&mut self) {
        self.in_phase(Phase::Evict, Session::evict_to_room);
    }

    fn evict_to_room(&mut self) {
        let allowance = self.derived_allowance();
        let mut union = self.scheduler_held();
        // Beside what the batches still out reserved (#328 PR 3a): none after a `work` call.
        let reserved = self.work.lanes.reserved().0;
        let spare = self.pins_at(allowance).spare();
        self.work.evict_sparing(allowance, &mut union, reserved, &spare);
        self.accounts.derived = union.upper().saturating_add(reserved);
    }

    /// Evicts object `id`'s look as the room rule would, whether it had one (a hook for the
    /// canvas budgets program's cold looks, #328 PR 3b1: the next stroke on it derives afresh).
    /// Deliberately not spared by the pins (#328 PR 3b2a): it is the caller's own choice.
    #[doc(hidden)]
    pub fn evict_look(&mut self, id: ObjectId) -> bool {
        let allowance = self.derived_allowance();
        let mut union = self.scheduler_held();
        let reserved = self.work.lanes.reserved().0;
        let evicted = self.work.evict_id(id, &mut union, allowance, reserved);
        self.accounts.derived = union.upper().saturating_add(reserved);
        evicted
    }

    /// What the scheduler keeps alive ([`crate::Accounts::derived`], see [`hold`]): the looks,
    /// the open tail, and the pending strokes' inputs and stored results (the speculative views
    /// they stage are measured with the maps), each shared allocation's owners counted.
    pub(crate) fn scheduler_held(&self) -> Held {
        let mut h = Held::union(self.work.look_held.values());
        // The cell index kept for the next stroke of the object last painted (P1b-O4b).
        if let Some((_, cells)) = &self.work.kept_cells {
            h.owned = h.owned.saturating_add(cells.heap_bytes());
        }
        // The prefix checkpoints of land objects (P1b-O5b), by address.
        h.add(&self.work.ladders_charge);
        h.add(&self.mandatory_held());
        h
    }

    /// What the scheduler cannot evict: the open tail and the pending strokes' inputs and stored
    /// results.
    pub(in crate::session) fn mandatory_held(&self) -> Held {
        self.mandatory_held_but(None)
    }

    /// [`Session::mandatory_held`] without what the batch out on `but`'s lane holds.
    pub(super) fn mandatory_held_but(&self, but: Option<super::Lane>) -> Held {
        let mut h = self.work.open.as_ref().map_or_else(Held::default, |o| o.held());
        h.add(self.pending.held());
        // The sealed land strokes' finals and the claims past their commits (#328 PR 3b1, N1).
        h.add(&self.work.finals.held());
        // What the batches out hold that the session no longer counts itself (#328 PR 3a): a
        // lent worker or cell index, and the job's chain once a feed made the stroke another.
        // Since fix round 1: also what a job reads once no pending entry or view holds it (a
        // withdrawal or a rebase took the entry that charged it), until the batch is finished.
        let open = self.work.open.as_ref();
        let charges = |tx: TxId, awaiting: &Arc<Waiting>| {
            self.pending.iter().any(|p| p.input.tx == tx && p.result.awaiting.as_ref().is_some_and(|a| Arc::ptr_eq(a, awaiting)))
        };
        let viewed = |object: &Arc<Object>| {
            let held_by = |m: Option<&fantasymapcraft_doc::Map>| m.and_then(|m| m.object(object.id())).is_some_and(|o| Arc::ptr_eq(o, object));
            held_by(self.view().0) || held_by(self.committed.as_ref())
        };
        // A tail job's chain is still charged by its stroke while it is the open stroke's, or its
        // final's.
        let chain_of = |tx: TxId| open.filter(|o| o.tx == tx).map(|o| Arc::as_ptr(&o.stable)).or_else(|| self.work.finals.chain(tx));
        if let Some(lent) = self.work.lanes.held_but(but, chain_of, charges, viewed) {
            h.add(&lent);
        }
        h
    }

    /// The common waiting-edit case has no open tail and no batch out: its fit check reads only
    /// the cached sum.
    pub(super) fn mandatory_charge(&self) -> u64 {
        // Not with a final or a claim kept (E5, S6): they are walked, never the cached sum alone.
        if self.work.open.is_none() && !self.work.lanes.busy() && self.work.finals.is_empty() {
            self.pending.held().upper()
        } else {
            self.mandatory_held().upper()
        }
    }
}

/// What a stored result waiting to be computed reads, into `hp`: a stroke's ribbons and the
/// objects beneath them; a deep edit's (P1b-T3) object and the checkpoints it replays from. A
/// pending entry charges it, and a batch out whose job reads it once no entry does (#328 PR 3a).
pub(super) fn waiting_holding(hp: &mut Holding, awaiting: &Arc<Waiting>) {
    match &**awaiting {
        Waiting::Stroke(a) => {
            hp.arc(awaiting, || {
                a.others.iter().fold((std::mem::size_of::<Awaiting>() as u64).saturating_add(hold::ribbon_own(&a.ribbon)), |n, o| {
                    n.saturating_add(hold::ribbon_own(&o.ribbon))
                })
            });
            if let Some(o) = &a.before {
                hp.object(o);
            }
            for o in &a.others {
                hp.object(&o.before);
            }
        }
        Waiting::Deep(d) => {
            hp.object(&d.before);
            hp.add(&super::ladder::ladder_held(&d.checkpoints));
        }
    }
}

impl PendingQueue {
    pub(super) fn walk_held(&self) -> Holding {
        #[cfg(test)]
        self.walks.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        Self::walk_edits(&self.edits)
    }

    fn walk_edits<'a>(edits: impl IntoIterator<Item = &'a crate::session::Pending>) -> Holding {
        let mut hp = Holding::default();
        for p in edits {
            if let Some(job) = &p.input.stroke {
                if let Some(sealed) = &job.sealed {
                    hp.arc(&sealed.knots, || (sealed.knots.capacity() * std::mem::size_of::<fantasymapcraft_brush_model::Knot>()) as u64);
                }
                if let crate::stroke::Eval::Deferred(Some(e)) = &job.eval {
                    hp.arc(e, || {
                        let body = e.painting.body.as_ref().map_or(0, |(b, _)| hold::heap(b));
                        e.others.iter().fold(
                            (std::mem::size_of::<Evaluated>() as u64).saturating_add(hold::painted_lists(&e.painting.painted)).saturating_add(body),
                            |n, o| n.saturating_add(hold::painted_lists(&o.painting.painted)),
                        )
                    });
                    hp.painted(&e.painting.painted);
                    for o in &e.others {
                        hp.painted(&o.painting.painted);
                        hp.object(&o.before);
                    }
                    if let Some(o) = &e.before {
                        hp.object(o);
                    }
                }
            }
            // What a pending edit will hand the prefix checkpoints when it commits (P1b-O5b): a
            // deep edit's checkpoints (an appended stroke's is a key, held inline).
            for step in &p.result.ladders {
                if let crate::tx::LadderStep::Edited { checkpoints, .. } = step {
                    hp.add(&super::ladder::ladder_held(checkpoints));
                }
            }
            if let Some(awaiting) = &p.result.awaiting {
                waiting_holding(&mut hp, awaiting);
            }
            // A deep edit's replay, done: its result's stack (entries, runs, outlines) and the
            // checkpoints it made.
            if let Some(d) = &p.input.deep {
                hp.owned = hp.owned.saturating_add(hold::painted_lists(&d.edited.painted));
                hp.painted(&d.edited.painted);
                hp.add(&super::ladder::ladder_held(&d.checkpoints));
            }
        }
        hp
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::Ordering;

    use fantasymapcraft_base::{ObjectId, Parallel, TxId};
    use fantasymapcraft_derive::{CancelToken, NoProgress};
    use fantasymapcraft_doc::{MapKind, Payload};
    use serde_json::{Value, json};

    use super::*;
    use crate::{Admission, Authority, Call, Caller, Registry, WorkBudget};

    struct InOrder;
    impl Parallel for InOrder {
        fn for_each_index(&self, n: usize, job: &(dyn Fn(usize) + Sync)) {
            for i in 0..n {
                job(i);
            }
        }
    }

    fn invoke(r: &Registry, s: &mut Session, name: &str, params: Value) -> Value {
        r.invoke(s, name, params, &Authority::without_files(Caller::Cli), &CancelToken::new(), &NoProgress).unwrap().value
    }

    fn fixture() -> (Registry, Session, ObjectId, ObjectId) {
        let r = Registry::with_all_tools().unwrap();
        let mut s = Session::new().with_look(crate::looks::development(MapKind::World).unwrap()).with_packs([crate::looks::development_pack().unwrap()]);
        invoke(&r, &mut s, "map.new", json!({"kind": "world"}));
        let mut objects = Vec::new();
        for x in [0.0, 400.0] {
            let mut object = None;
            for y in [0.0, 10.0, 20.0] {
                let mut params = json!({
                    "brush": {"id": "land-rough", "version": 1}, "mode": "add",
                    "input": {"device": "mouse", "samples": [
                        {"t_ms": 0.0, "x": x, "y": y, "scale": 0.5},
                        {"t_ms": 8.0, "x": x + 80.0, "y": y, "scale": 0.5}
                    ]}
                });
                if let Some(id) = object {
                    params["target"] = json!(id);
                } else {
                    params["new"] = json!({"kind": "region", "core": "world.land"});
                }
                let out = invoke(&r, &mut s, "brush.stroke", params);
                object = Some(out["ids"]["object"].as_u64().unwrap());
            }
            objects.push(ObjectId::from_raw(object.unwrap()).unwrap());
        }
        (r, s, objects[0], objects[1])
    }

    fn admit(r: &Registry, s: &mut Session, object: ObjectId) -> TxId {
        let Payload::Painted { painted, .. } = s.map().unwrap().object(object).unwrap().payload() else { panic!("not painted") };
        let stroke = painted.entries[0].id().raw();
        let authority = Authority::without_files(Caller::Ui);
        let cancel = CancelToken::new();
        let call = Call { invocation: None, authority: &authority, cancel: &cancel, progress: &NoProgress };
        let Admission::Pending { admitted, .. } =
            r.admit(s, "stroke.reshape", json!({"object": object.raw(), "stroke": stroke, "offset": [1.0, 0.0]}), &call).unwrap()
        else {
            panic!("not pending")
        };
        admitted.tx
    }

    fn waiting_pair() -> (Session, TxId, TxId) {
        let (r, mut s, first, second) = fixture();
        let waiting = admit(&r, &mut s, first);
        let released = admit(&r, &mut s, second);
        let need = match s.pending.front().unwrap().result.awaiting.as_deref().unwrap() {
            Waiting::Deep(d) => d.max_bytes,
            _ => panic!("not deep"),
        };
        // Choose room that fits exactly the first edit after the unrelated second one leaves.
        let extra = s.pending.pop_back().unwrap();
        let after = s.mandatory_charge();
        s.pending.push_back(extra);
        let tables = s.scheduler_held().table_bytes().saturating_mul(2);
        let cap = after + need + tables;
        assert!(s.mandatory_charge() + need > cap - tables);
        let limits = s.memory_limits();
        s.set_memory_limits(crate::MemoryLimits { derived_cap: cap, ..limits }).unwrap();
        (s, waiting, released)
    }

    fn seal(s: &mut Session, object: ObjectId, y: f64) -> TxId {
        let start = crate::StrokeStart {
            target: crate::StrokeTarget::Object(object),
            brush: fantasymapcraft_brush_model::BrushRef { id: fantasymapcraft_brush_model::BrushId::new("land-rough").unwrap(), version: 1 },
            mode: fantasymapcraft_brush_model::Mode::Add,
            device: fantasymapcraft_brush_model::Device::Mouse,
            seed: None,
            roughness: None,
        };
        let mut pen = crate::StrokeSession::begin(s, start, &Authority::without_files(Caller::Ui)).unwrap();
        let samples: Vec<_> = (0..40)
            .map(|i| fantasymapcraft_base::Sample {
                t_ms: i as f64 * 8.0,
                x: i as f64 * 10.0,
                y: y + (i % 2) as f64 * 2.0,
                scale: 0.5,
                pressure: None,
                tilt: None,
                twist: None,
                tool: fantasymapcraft_base::Tool::Mouse,
            })
            .collect();
        pen.push(s, &samples).unwrap();
        let tx = pen.tx();
        pen.seal(s).unwrap();
        tx
    }

    #[test]
    fn three_quick_strokes_commit_when_only_the_oldest_fits_alone() {
        let (_, mut s, object, _) = fixture();
        let first = seal(&mut s, object, 30.0);
        let alone = s.clone();
        let txs = [first, seal(&mut s, object, 40.0), seal(&mut s, object, 50.0)];
        let mut normal = s.clone();
        let expected = normal.settle();
        assert_eq!(expected.iter().map(crate::Settled::tx).collect::<Vec<_>>(), txs);
        // Find the actual scheduler's smallest single-stroke cap, without predicting its sum.
        let (mut lo, mut hi) = (0, s.memory_limits().derived_cap);
        while lo < hi {
            let mid = lo + (hi - lo) / 2;
            let mut probe = alone.clone();
            probe.set_memory_limits(crate::MemoryLimits { derived_cap: mid, ..probe.memory_limits() }).unwrap();
            let picked = probe.pick(false, true, 1, None);
            if picked.jobs.iter().any(|j| matches!(j, super::super::Job::Sealed { tx, .. } if *tx == first)) {
                hi = mid;
            } else {
                lo = mid + 1;
            }
        }
        s.set_memory_limits(crate::MemoryLimits { derived_cap: hi, ..s.memory_limits() }).unwrap();
        let budget = WorkBudget { max_jobs: 1, backlog: 64 };
        assert!(s.take_work(super::super::Lane::Bulk, budget).unwrap().is_none(), "younger holdings must block the oldest");
        let mut committed = Vec::new();
        for _ in 0..txs.len() {
            if let Some(batch) = s.take_work(super::super::Lane::Bulk, budget).unwrap() {
                s.finish_work(batch.run(&InOrder)).unwrap();
            }
            committed.extend(s.commit_ready_with_fallback());
        }
        assert!(committed.iter().all(|x| matches!(x, crate::Settled::Committed(_))), "{committed:?}");
        assert_eq!(committed.iter().map(crate::Settled::tx).collect::<Vec<_>>(), txs);
        assert_eq!(s.map().unwrap().semantic_hash(), normal.map().unwrap().semantic_hash());
    }

    #[test]
    fn history_cannot_leave_the_oldest_stroke_waiting_for_its_own_commit() {
        let (_, mut s, object, _) = fixture();
        let tx = seal(&mut s, object, 30.0);
        let mut normal = s.clone();
        assert!(normal.settle().iter().all(|x| matches!(x, crate::Settled::Committed(_))));
        let accounts = s.measure_memory().accounts;
        assert!(accounts.history > 0);
        let need = s.stored_result_room();
        let tables = s.scheduler_held().table_bytes().saturating_mul(2);
        let budget = accounts.fixed() + need + s.mandatory_charge() + tables;
        assert!(accounts.history + s.mandatory_charge() + need > budget.saturating_sub(accounts.fixed()).saturating_sub(tables));
        s.set_memory_limits(crate::MemoryLimits { budget, history_cap: budget, derived_cap: budget, ..s.memory_limits() }).unwrap();
        assert!(s.take_work(super::super::Lane::Bulk, WorkBudget { max_jobs: 1, backlog: 64 }).unwrap().is_none());
        let committed = s.commit_ready_with_fallback();
        assert!(committed.iter().any(|x| x.tx() == tx && matches!(x, crate::Settled::Committed(_))), "{committed:?}");
        assert_eq!(s.map().unwrap().semantic_hash(), normal.map().unwrap().semantic_hash());
    }

    #[test]
    fn blocked_fallback_waits_for_a_look_batch_and_requires_a_new_pick_after_surfaces_shrink() {
        let (r, mut s, object, _) = fixture();
        let small = invoke(
            &r,
            &mut s,
            "brush.stroke",
            json!({
                "new": {"kind": "region", "core": "world.land"},
                "brush": {"id": "land-rough", "version": 1}, "mode": "add",
                "input": {"device": "mouse", "samples": [
                    {"t_ms": 0.0, "x": 800.0, "y": 0.0, "scale": 0.5},
                    {"t_ms": 8.0, "x": 801.0, "y": 0.0, "scale": 0.5}
                ]}
            }),
        );
        let small = ObjectId::from_raw(small["ids"]["object"].as_u64().unwrap()).unwrap();
        let budget = WorkBudget { max_jobs: 1, backlog: 64 };
        let batch = s.take_work(super::super::Lane::Bulk, budget).unwrap().expect("a look is due");
        let tx = seal(&mut s, object, 30.0);
        let look = hold::look(s.map().unwrap().object(small).unwrap(), None);
        let cap = s.mandatory_charge() + look + s.scheduler_held().table_bytes() * 2 + hold::SLACK;
        assert!(cap < s.mandatory_charge() + s.stored_result_room(), "a look fits but the stored result does not");
        s.set_memory_limits(crate::MemoryLimits { derived_cap: cap, ..s.memory_limits() }).unwrap();
        // A pick on an idle bulk lane cannot run while that lane is out; use the
        // same scheduler fit with no jobs lent to make the blocked observation.
        s.pick(false, true, 1, None);
        let inline = s.work_trace().inline;
        assert!(s.commit_ready_with_fallback().is_empty());
        assert_eq!(s.work_trace().inline, inline);
        s.finish_work(batch.run(&InOrder)).unwrap();
        assert!(s.commit_ready_with_fallback().is_empty(), "finish invalidates the observation");
        s.set_surface_bytes(100);
        assert!(s.take_work(super::super::Lane::Bulk, budget).unwrap().is_none());
        s.set_surface_bytes(0);
        assert!(s.commit_ready_with_fallback().is_empty(), "returned surfaces need a fresh pick");
        s.request_looks([small]);
        assert!(s.take_work(super::super::Lane::Bulk, budget).unwrap().is_none(), "looks cannot starve the fallback");
        assert!(s.commit_ready_with_fallback().iter().any(|x| x.tx() == tx && matches!(x, crate::Settled::Committed(_))));
        assert!(s.work_trace().inline > inline);
    }

    #[test]
    fn a_waiting_edits_cached_table_is_charged_by_the_ledger() {
        let (r, mut s, first, _) = fixture();
        admit(&r, &mut s, first);
        // The same pending inputs, counted by a temporary walk with no kept table charge.
        s.pending.held.take();
        s.pending.held.set(s.pending.walk_held().freeze()).unwrap();
        let without = s.measure_memory().accounts.derived;
        s.pending.held.take();
        let table = s.pending.held().table_bytes();
        assert!(table > 0, "the waiting edit must hold shared allocations");
        let with = s.measure_memory().accounts.derived;
        assert!(with >= without + table, "the ledger omitted the kept table: {with} vs {without}, table {table}");
    }

    #[test]
    fn waiting_calls_reuse_the_mandatory_walk() {
        let (mut s, _, released) = waiting_pair();
        let walks = s.pending.walks.load(Ordering::Relaxed);
        for _ in 0..64 {
            let report = s.work(&InOrder, WorkBudget { max_jobs: 1, backlog: 64 }).unwrap();
            assert_eq!(report.ran[1], 0);
            assert!(s.commit_ready().is_empty());
        }
        assert_eq!(s.pending.walks.load(Ordering::Relaxed), walks, "waiting calls must not walk unchanged holdings");
        s.withdraw(released).unwrap();
        let walks = s.pending.walks.load(Ordering::Relaxed);
        for _ in 0..64 {
            s.mandatory_charge();
        }
        assert!(s.pending.walks.load(Ordering::Relaxed) - walks <= 1, "at most one walk after release");
    }

    #[test]
    fn a_waiting_edit_is_admitted_on_the_first_call_after_release() {
        let (mut s, waiting, released) = waiting_pair();
        let report = s.work(&InOrder, WorkBudget { max_jobs: 1, backlog: 64 }).unwrap();
        assert_eq!(report.ran[1], 0);
        s.withdraw(released).unwrap();
        let report = s.work(&InOrder, WorkBudget { max_jobs: 1, backlog: 64 }).unwrap();
        assert_eq!(report.ran[1], 1, "the first call after release admits the waiting edit");
        assert!(!s.is_evaluating(waiting));
    }

    #[test]
    fn cached_holdings_equal_the_walk_across_random_pending_lifecycles() {
        let (r, original, first, second) = fixture();
        let mut s = original.clone();
        let mut seed = 0x339_u64;
        let mut actions = [0; 8];
        for _ in 0..140 {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            let action = (seed % 8) as usize;
            actions[action] += 1;
            match action {
                0 | 1 => {
                    admit(&r, &mut s, if action == 0 { first } else { second });
                }
                2 => {
                    if let Some(tx) = s.pending.back().map(|p| p.input.tx) {
                        s.withdraw(tx).unwrap();
                    }
                }
                3 => {
                    if let Some(p) = s.pending.front() {
                        let (tx, revision, read) = (p.input.tx, p.revision, p.result.awaiting.clone());
                        if let Some(read) = read {
                            s.publish_evaluation(tx, revision, &read, Err(crate::invalid!("test", "injected job failure")));
                        }
                    }
                }
                4 => {
                    if let Some(tx) = s.pending.front().map(|p| p.input.tx) {
                        s.evaluate_now(tx);
                    }
                }
                5 => {
                    s = s.clone();
                }
                6 => {
                    s.close_discard_anyway().unwrap();
                    assert_eq!(s.mandatory_charge(), 0);
                    s = original.clone();
                }
                _ => {
                    while let Some(tx) = s.pending.back().map(|p| p.input.tx) {
                        s.withdraw(tx).unwrap();
                    }
                    s.close_discard_anyway().unwrap();
                    invoke(&r, &mut s, "map.new", json!({"kind": "world"}));
                    assert_eq!(s.mandatory_charge(), 0);
                    s = original.clone();
                }
            }
            let cached = s.pending.held().clone();
            assert_eq!(cached, s.pending.walk_held().freeze_kept_compact(), "action {action}, seed {seed:#x}");
            assert_eq!(s.mandatory_charge(), cached.upper());
        }
        assert!(actions.into_iter().all(|n| n > 0));
    }

    /// Fix round 1 (Ember 2, contract point 5): a cancel that comes while a deep edit's replay
    /// runs stops it at its next step; nothing of it is published, its reservation is released,
    /// and the edit (not cancelled itself) is due again and commits.
    #[test]
    fn a_cancel_stops_a_running_replay_and_the_edit_is_due_again() {
        use crate::Lane;
        let (r, mut s, a, _) = fixture();
        let tx = admit(&r, &mut s, a);
        let budget = WorkBudget { max_jobs: 1, backlog: 64 };
        let batch = s.take_work(Lane::Bulk, budget).unwrap().expect("the replay is due");
        s.cancel_work(batch.token()).unwrap();
        let report = s.finish_work(batch.run_started(&InOrder)).unwrap();
        assert_eq!((report.published, report.failed), (0, 0), "a stopped replay was published: {report:?}");
        assert_eq!(s.work_reserved(), 0, "its reservation was not released");
        assert_eq!(s.lane_counts().cancelled, 1);
        assert!(s.is_evaluating(tx), "the edit is not due again");
        assert!(s.edit_progress(tx).is_some_and(|p| !p.is_cancelled()), "the batch's cancel cancelled the edit itself");
        s.work(&InOrder, budget).unwrap();
        assert!(!s.is_evaluating(tx), "the edit was not computed again");
        assert!(s.settle().iter().any(|x| x.tx() == tx && matches!(x, crate::Settled::Committed(_))), "the edit did not commit");
    }

    /// Fix round 2 (Codex 3): what a batch out reads, once no pending entry charges it, is charged
    /// to its lane's record with the table that counts it, and the table stays charged while it
    /// is kept, also once the session charges what it counts again.
    #[test]
    fn a_lane_records_kept_table_is_charged_with_what_it_counts() {
        use crate::Lane;
        let (r, mut s, a, _) = fixture();
        admit(&r, &mut s, a);
        let awaiting = s.pending.front().and_then(|p| p.result.awaiting.clone()).expect("the edit waits");
        let budget = WorkBudget { max_jobs: 1, backlog: 64 };
        let batch = s.take_work(Lane::Bulk, budget).unwrap().expect("the replay is due");
        let mut hp = Holding::default();
        waiting_holding(&mut hp, &awaiting);
        let contents = hp.freeze();
        assert!(contents.table_bytes() > 0);
        let held = |s: &Session, charged: bool| s.work.lanes.held(|_| None, |_, _| charged, |_| true).expect("a batch is out").owned;
        let base = held(&s, true);
        let alone = held(&s, false);
        assert!(
            alone >= base + contents.owned + contents.table_bytes(),
            "the record's table is not charged: {alone} against {base} + {} + {}",
            contents.owned,
            contents.table_bytes()
        );
        assert!(held(&s, true) >= base + contents.table_bytes(), "the table kept is not charged once the session charges what it counts");
        s.finish_work(batch.run(&InOrder)).unwrap();
    }

    /// Fix round 3 (Ember 5): the record's own merged `held` (a tail worker's edge and the object
    /// beneath it, by address, with no bytes of its own) is charged with its table.
    #[test]
    fn a_lane_records_held_table_is_charged() {
        use crate::Lane;
        let (_, s, a, _) = fixture();
        let object = s.map().and_then(|m| m.object(a)).cloned().expect("the object");
        let mut hp = Holding::default();
        hp.object(&object);
        let shared = hp.freeze().shared_part();
        assert!(shared.table_bytes() > 0 && shared.owned == 0);
        let mut lanes = super::super::lanes::Lanes::default();
        lanes.open(Lane::Tail);
        let out = lanes.out_mut(Lane::Tail).expect("the record");
        out.held = shared.clone();
        let (owned, mut alone) = (out.owned, Held::default());
        alone.add(&shared);
        let held = lanes.held(|_| None, |_, _| true, |_| true).expect("a batch is out");
        assert!(
            held.owned >= owned + alone.owned + shared.table_bytes(),
            "the record's table is not charged: {} against {owned} + {}",
            held.owned,
            shared.table_bytes()
        );
    }
}
