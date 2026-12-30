//! The scheduler's calls on the session: [`Session::work`], the open stroke's feed and its shown
//! tail, and the derived looks with their state.

use std::collections::BTreeSet;
use std::num::NonZeroUsize;
use std::sync::Arc;

use fantasymapcraft_base::{ObjectId, Parallel, TxId};
use fantasymapcraft_doc::Object;
use fantasymapcraft_region::Lod;
use fantasymapcraft_region::tail::TailResult;

use std::sync::PoisonError;

use fantasymapcraft_base::Message;
use fantasymapcraft_brush_model::outline::OutlineCells;

use super::lanes::FOREIGN_BATCH;
use super::{
    BatchToken, Fate, Job, Lane, LaneCounts, LookState, MAX_JOBS_PER_CALL, ObjectLook, OpenFeed, OpenLand, Overload, Session, TailStart, WORK_OUT, WorkBatch,
    WorkBudget, WorkDone, WorkReport, WorkTrace, current,
};
use crate::error::ToolError;
use crate::session::Phase;
use crate::stroke::{painted_of, same_target};
use crate::tx::TxState;

impl Session {
    /// This session deriving land edges at `lod` ([`Lod::FULL`] otherwise).
    pub fn with_edge_lod(mut self, lod: Lod) -> Session {
        self.work.lod = lod;
        self
    }

    /// This session deriving land looks with their style's coast treatment (R5 CO1b B2), or not
    /// (the default): see the [module](super) docs. Off, a look's water set is its water line
    /// alone and the style's coast table is not read.
    pub fn with_coast_treatments(mut self, on: bool) -> Session {
        self.work.coast_treatments = on;
        self
    }

    /// Whether this session derives coast treatments ([`Session::with_coast_treatments`]).
    pub fn coast_treatments(&self) -> bool {
        self.work.coast_treatments
    }

    /// This session running at most `workers` scheduler jobs at once (see [`Session::work`]): the
    /// host gives its core count. Without it, jobs run as the host's `Parallel` runs them.
    pub fn with_workers(mut self, workers: NonZeroUsize) -> Session {
        self.work.workers = Some(workers);
        self
    }

    /// The most scheduler jobs that run at once, if bounded ([`Session::with_workers`]).
    pub fn workers(&self) -> Option<NonZeroUsize> {
        self.work.workers
    }

    /// How far the overload ladder has risen.
    pub fn overload(&self) -> Overload {
        self.work.overload
    }

    /// The scheduler's counters.
    pub fn work_trace(&self) -> WorkTrace {
        self.work.trace
    }

    /// The allocations the scheduler has counted into what it keeps alive on the threads that
    /// called [`Session::work`] (the jobs run there included): what it keeps alive is counted
    /// once, when it is made (a look when it is published, a tail result and its worker's edge in
    /// the job that made them, the object beneath a stroke when its tail is set up over it), so a
    /// call while a stroke is drawn counts nothing however large the coast (P1b-M1c, F1). Not in
    /// [`WorkTrace`]: it depends on where the host runs the jobs.
    pub fn scheduler_counted(&self) -> u64 {
        self.work.counted
    }

    /// How many deep edits were staged again with the need their replay met past their estimate
    /// (#271b, `stroke::deep`).
    pub fn restaged_edits(&self) -> u64 {
        self.work.restaged
    }

    /// How many times a call left a job waiting because its reservation did not fit the room
    /// (a sealed stroke, or a look neither admitted nor evicted). In a call that ran nothing, a
    /// count that grew says the work waits for room, not that the scheduler stalled.
    pub fn waits_for_room(&self) -> u64 {
        self.work.unfit
    }

    /// What is drawn from painted object `object` of the newest view, as last derived; `None`
    /// before its first derivation. Whether it is current, [`Session::look_state`] tells: its [`ObjectLook::object`] tells of a
    /// change of the object alone, not of other packs or styles.
    pub fn look_of(&self, object: ObjectId) -> Option<&ObjectLook> {
        self.work.looks.get(&object)
    }

    /// What there is of painted object `object`'s look ([`LookState`]); `None` when the newest
    /// view has no painted object of that id.
    pub fn look_state(&self, object: ObjectId) -> Option<LookState> {
        let now = self.view().0?.object(object).filter(|o| painted_of(o).is_some_and(|p| !p.entries.is_empty()))?;
        if self.work.evicted.contains(&object) {
            let at_this_revision = self.work.evictions.get(&object).is_some_and(|e| e.generation == now.generation());
            return Some(if at_this_revision { LookState::Evicted } else { LookState::Pending });
        }
        // As `need_look` has it.
        let made = |look: &ObjectLook| current(look, now) && look.brushes == self.brush_inputs() && look.styles == self.style_inputs();
        Some(match self.work.looks.get(&object) {
            Some(look) if made(look) && look.water_left_out.is_some() => LookState::WithoutWaterLine,
            Some(look) if made(look) => LookState::Ready,
            Some(_) => LookState::Stale,
            None => LookState::Pending,
        })
    }

    /// The objects the host shows, replacing the ones it gave before. An evicted look of one of
    /// them is derived again when it fits the free room without evicting another look (and not
    /// under the very room and demand it was evicted under); evicted looks of the others are not,
    /// until their object changes.
    pub fn request_looks(&mut self, visible: impl IntoIterator<Item = ObjectId>) {
        let demand: BTreeSet<ObjectId> = visible.into_iter().collect();
        if demand != self.work.demand {
            self.work.demand = demand;
            self.work.demand_epoch = self.work.demand_epoch.saturating_add(1);
        }
    }

    /// The open land stroke's tail to draw at displayed revision `tag.revision`: the newest
    /// result at or below it, with its revision; `None` for another transaction, before any, and
    /// when the outline beneath the stroke, or the brush inputs (the loaded packs, the map's pins:
    /// CO2 plan §2.1), have changed since it was computed (the results held are dropped then, and
    /// the next [`Session::work`] computes the newest revision again).
    pub fn open_tail(&mut self, tag: crate::stroke::TailTag) -> Option<(u64, Arc<TailResult>)> {
        let base = self.open_base(tag.tx)?.0;
        let inputs = self.brush_inputs();
        let open = self.work.open.as_mut().filter(|o| o.tx == tag.tx && !o.paused)?;
        if !open.fresh && (!same_target(open.base.as_ref(), base.as_ref()) || open.brushes != inputs) {
            let kept = open.invalidate();
            if kept.is_some() {
                self.work.kept_cells = kept;
            }
            return None;
        }
        open.board.show(tag.revision)
    }

    /// The target object beneath open stroke `tx` as it stands now (`None` inside for a new
    /// object), and the map's limits; `None` when `tx` is not an open stroke with a worker tail.
    pub(super) fn open_base(&self, tx: TxId) -> Option<(Option<Arc<Object>>, fantasymapcraft_base::Limits)> {
        let target = self.work.open.as_ref().filter(|o| o.tx == tx)?.setup.target;
        let i = self.pending.iter().position(|p| p.input.tx == tx && p.state == TxState::Open)?;
        let (map, _) = self.base_of(i);
        let limits = map.as_ref().map(|m| m.meta().limits).unwrap_or_default();
        Some((target.and_then(|id| map.as_ref().and_then(|m| m.object(id).cloned())), limits))
    }

    /// Feeds open land stroke `tx`'s worker tail with revision `revision` of its chain.
    pub(crate) fn feed_open(&mut self, tx: TxId, revision: u64, feed: OpenFeed<'_>) {
        if self.work.open.as_ref().is_none_or(|o| o.tx != tx) {
            if !self.pending.iter().any(|p| p.input.tx == tx && p.state == TxState::Open) {
                return;
            }
            let Some((owner, seed)) = self.tail_owner(tx, feed.seed) else { return };
            let setup = TailStart {
                target: feed.target,
                owner,
                mode: feed.mode,
                recipe: feed.recipe.clone(),
                seed,
                draw_scale: feed.draw_scale,
                min_feature: feed.min_feature,
                overrides: feed.overrides,
            };
            self.work.open = Some(OpenLand::new(tx, setup, Arc::new(Vec::new())));
        }
        if let Some(open) = self.work.open.as_mut() {
            // In place when no job holds the chain; while a tail batch out holds it (#328 PR 3a),
            // the first feed after the take copies it (its job keeps the chain it read).
            Arc::make_mut(&mut open.stable).extend_from_slice(feed.stable);
            open.tail = feed.tail.to_vec();
            open.fed = open.fed.max(revision);
        }
    }

    /// Runs one round of work on `parallel` (see the [module](super) docs): at most
    /// `budget.max_jobs` jobs, by priority, published in order; then the overload ladder moves.
    /// Refused for a budget of no jobs or more than [`MAX_JOBS_PER_CALL`], and while a lane has a
    /// batch out ([`WORK_OUT`]). It is take, run and finish for both lanes in one call
    /// ([`Session::take_work`], [`WorkBatch::run`], [`Session::finish_work`]), the jobs of both
    /// picked together in the order a call has always picked them (#328 PR 3a).
    pub fn work(&mut self, parallel: &dyn Parallel, budget: WorkBudget) -> Result<WorkReport, ToolError> {
        if !(1..=MAX_JOBS_PER_CALL).contains(&budget.max_jobs) {
            return Err(crate::invalid!("max_jobs", "must be 1 to 256"));
        }
        self.finish_abandoned();
        if self.work.lanes.busy() {
            return Err(ToolError::Failed(Message::new(WORK_OUT)));
        }
        // Lost counts whose work is gone go here too, as at a take (fix round 3, Ember 1).
        self.forget_lost_gone();
        self.work.trace.calls = self.work.trace.calls.saturating_add(1);
        let counted = super::hold::counted_here();
        let (tail, bulk) = self.take_lanes(true, true, budget.max_jobs, None);
        let mut report = WorkReport { reserved: self.work.reserved, ..WorkReport::default() };
        // Both lanes' jobs at once, as a call has always run them; published tail first. (What
        // they count here is in this call's own count, below.)
        for done in super::lanes::run_together([tail, bulk].into_iter().flatten().collect(), parallel) {
            self.publish_batch(done, &mut report);
        }
        self.end_call(Some(budget), &mut report);
        self.work.counted = self.work.counted.saturating_add(super::hold::counted_here().saturating_sub(counted));
        Ok(report)
    }

    /// Takes the next batch of `lane`'s work on the frame (#328 PR 3a; see [`lanes`](super::lanes)):
    /// its jobs picked and admitted as [`Session::work`] picks them (at most `budget.max_jobs`),
    /// their reservations and the items they take out of the session held until
    /// [`Session::finish_work`]. `Ok(None)` while the lane has a batch out, and when nothing is due
    /// (then, for [`Lane::Bulk`], the call ends here: looks evicted to the room and the overload
    /// ladder moved, as a call that runs nothing does). Refused, as [`Session::work`] refuses it,
    /// for a budget of no jobs or more than [`MAX_JOBS_PER_CALL`]. A batch abandoned since the last
    /// take is recovered first ([`Session::finish_abandoned`]); while work the lane lost is not
    /// yet finished, it takes one job a batch ([`super::lanes::LOST_LIMIT`]).
    pub fn take_work(&mut self, lane: Lane, budget: WorkBudget) -> Result<Option<WorkBatch>, ToolError> {
        self.in_phase(Phase::Take, |s| s.take_batch(lane, budget))
    }

    fn take_batch(&mut self, lane: Lane, budget: WorkBudget) -> Result<Option<WorkBatch>, ToolError> {
        if !(1..=MAX_JOBS_PER_CALL).contains(&budget.max_jobs) {
            return Err(crate::invalid!("max_jobs", "must be 1 to 256"));
        }
        self.finish_abandoned();
        if self.work.lanes.out(lane).is_some() {
            return Ok(None);
        }
        // Finals of strokes no longer pending as sealed go before anything reads them (E6).
        self.sweep_finals();
        if lane == Lane::Tail && self.tail_quiet() {
            // Nothing due on the pen's tail: no pick (a frame while the pen is down pays nothing).
            self.work.tail_squeezed = false;
            return Ok(None);
        }
        let counted = super::hold::counted_here();
        self.forget_lost_gone();
        let alone = self.work.lanes.lost.keys().any(|k| k.lane() == lane);
        let budget = WorkBudget { max_jobs: if alone { 1 } else { budget.max_jobs }, ..budget };
        if lane == Lane::Bulk {
            self.work.trace.calls = self.work.trace.calls.saturating_add(1);
            self.work.bulk_backlog = budget.backlog;
        }
        let (tail, bulk) = self.take_lanes(lane == Lane::Tail, lane == Lane::Bulk, budget.max_jobs, None);
        let batch = match lane {
            Lane::Tail => tail,
            Lane::Bulk => bulk,
        };
        if batch.is_none() {
            let mut report = WorkReport::default();
            match lane {
                Lane::Bulk => self.end_call(Some(budget), &mut report),
                Lane::Tail if self.work.tail_squeezed => self.work.overload = Overload::Bodies,
                Lane::Tail => {}
            }
        }
        self.work.counted = self.work.counted.saturating_add(super::hold::counted_here().saturating_sub(counted));
        Ok(batch)
    }

    /// Finishes `done` on the frame (#328 PR 3a): its results published in job order, as
    /// [`Session::work`] publishes them, its reservations released and what it was lent taken
    /// back; then, for [`Lane::Bulk`], looks are evicted to the room and the overload ladder moves.
    /// Refused ([`FOREIGN_BATCH`]) when its token is not the batch out on its lane in this session
    /// (another session's, or one already finished or recovered): nothing is published or
    /// released here, and the batch is dropped. Dropping it abandons it: if it is another live
    /// session's, that session recovers it as abandoned at its next take (its lent items lost,
    /// its work counted as lost once), so a host that mixes sessions finishes each batch in the
    /// session it came from.
    ///
    /// Its report is the lane's own: `reserved` is what this batch reserved, and `backlog`,
    /// `overload`'s step and the counters are a bulk finish's; a tail finish leaves `backlog` 0
    /// (counting the backlog walks every look, which a frame while the pen is down does not pay), and
    /// so does the finish of a warm look ([`Session::take_warm_look`]) or of the oldest edit's result
    /// ([`Session::take_front_result`]), which leave the ladder as it is.
    pub fn finish_work(&mut self, done: WorkDone) -> Result<WorkReport, ToolError> {
        self.in_phase(Phase::Finish, |s| s.finish_batch(done))
    }

    fn finish_batch(&mut self, done: WorkDone) -> Result<WorkReport, ToolError> {
        if !self.work.lanes.is_out(done.token) {
            self.work.lanes.counts.refused = self.work.lanes.counts.refused.saturating_add(1);
            drop(done);
            return Err(ToolError::Failed(Message::new(FOREIGN_BATCH)));
        }
        let counted = super::hold::counted_here();
        let lane = done.token.lane();
        self.work.counted = self.work.counted.saturating_add(done.counted);
        let mut report = WorkReport { reserved: self.work.lanes.out(lane).map_or(0, |o| o.reserved), ..WorkReport::default() };
        let alone = self.work.lanes.out(lane).is_some_and(|o| o.warm || o.front);
        self.in_phase(Phase::Publish, |s| s.publish_batch(done, &mut report));
        self.sweep_finals();
        match lane {
            Lane::Bulk if alone => self.end_warm(&mut report),
            Lane::Bulk => self.end_call(Some(WorkBudget { max_jobs: 1, backlog: self.work.bulk_backlog }), &mut report),
            Lane::Tail => self.end_call(None, &mut report),
        }
        self.work.counted = self.work.counted.saturating_add(super::hold::counted_here().saturating_sub(counted));
        Ok(report)
    }

    /// Asks the batch `token` names to stop (#328 PR 3a, contract point 5): a job not started yet
    /// is not run, and [`Session::finish_work`] takes back what it was lent. Refused when `token`
    /// is not a batch out in this session.
    pub fn cancel_work(&self, token: BatchToken) -> Result<(), ToolError> {
        self.work.lanes.cancel(token).map_err(ToolError::Failed)
    }

    /// Recovers every batch dropped without being finished (its worker panicked, or the host let
    /// it go; in a clone, every batch the original had out), the next frame (#328 PR 3a, contract
    /// point 5): its reservations are released and what it was lent is lost (a tail worker is made
    /// again at the newest revision, under a new reservation; a look given up for a fresh
    /// derivation is derived again; a cell index is built again). How many were recovered.
    ///
    /// Work lost so, and lost again each time it is taken, is given up after
    /// [`super::lanes::LOST_LIMIT`] times in a row (a job whose worker panics every time would
    /// otherwise be taken again every frame and its edit never committed): a stored result fails
    /// with [`super::lanes::WORK_LOST`], a look is refused ([`super::lanes::LOOK_LOST`]), an open
    /// stroke's tail is no longer computed; [`LaneCounts::given_up`] counts each.
    pub fn finish_abandoned(&mut self) -> usize {
        let lanes = self.work.lanes.abandoned_lanes();
        for &lane in &lanes {
            let out = self.work.lanes.close(lane);
            let lost = out.as_ref().is_some_and(|o| o.lost(self.work.lanes.nonce()));
            let tail = out.as_ref().and_then(|o| o.tail);
            if lane == Lane::Tail {
                // Its worker is lost: a stroke closed meanwhile builds its own index.
                self.work.lanes.closing = None;
                let tx = out.as_ref().and_then(|o| o.tail);
                if let Some(open) = self.work.open.as_mut().filter(|o| Some(o.tx) == tx && o.lent) {
                    open.lent = false;
                    open.yield_on_return = false;
                    drop(open.invalidate());
                }
            }
            // A copy of another session's batch (a clone's) lost nothing of this one's work.
            if lost && let Some(out) = out {
                for lent in out.lent {
                    // Work staged afresh since (a reload, a rebase that ran the edit again) is
                    // other work: the loss counts toward nothing now due (fix round 2, Codex 2).
                    // This check, not the publication's, keeps restaged work from being failed.
                    if !self.lent_current(&lent) {
                        continue;
                    }
                    let count = self.work.lanes.lost.entry(lent.key()).or_insert_with(|| lent.counted());
                    count.n = count.n.saturating_add(1);
                    if count.n >= super::lanes::LOST_LIMIT {
                        self.work.lanes.lost.remove(&lent.key());
                        self.give_up(lent);
                    }
                }
            }
            // A final whose worker it held (its own job's, or the open revision it awaited) is due
            // again with no worker; one its loss gave up stays unmade (#328 PR 3b1, E11).
            if lane == Lane::Tail
                && let Some(f) = tail.and_then(|tx| self.work.finals.map.get_mut(&tx)).filter(|f| f.land.lent)
            {
                f.worker_lost();
            }
            self.work.lanes.counts.abandoned = self.work.lanes.counts.abandoned.saturating_add(1);
        }
        if !lanes.is_empty() {
            self.pending.blocked = None;
            self.measured = false;
        }
        lanes.len()
    }

    /// Whether `lent` is the work due now: an open stroke's tail while it is open; a stored result
    /// at the pending entry's revision, reading what the entry reads; a look of the object the
    /// newest view holds, made with the packs and styles of now.
    fn lent_current(&self, lent: &super::lanes::Lent) -> bool {
        use super::lanes::Lent;
        match lent {
            Lent::Tail(tx) => self.work.open.as_ref().is_some_and(|o| o.tx == *tx),
            Lent::Final(tx) => self.work.finals.map.get(tx).is_some_and(|f| f.state == super::FinalState::Out),
            Lent::Sealed { tx, revision, awaiting, .. } => self
                .pending
                .iter()
                .any(|p| p.input.tx == *tx && p.revision == *revision && p.result.awaiting.as_ref().is_some_and(|a| Arc::ptr_eq(a, awaiting))),
            Lent::Look { object, brushes, styles, .. } => {
                self.view().0.and_then(|m| m.object(object.id())).is_some_and(|o| Arc::ptr_eq(o, object))
                    && (*brushes, *styles) == (self.brush_inputs(), self.style_inputs())
            }
        }
    }

    /// Stops taking `lent`'s work, lost [`super::lanes::LOST_LIMIT`] times in a row (checked
    /// current by [`Session::lent_current`] as each loss was counted).
    pub(super) fn give_up(&mut self, lent: super::lanes::Lent) {
        use super::lanes::Lent;
        match lent {
            Lent::Tail(tx) => {
                if let Some(open) = self.work.open.as_mut().filter(|o| o.tx == tx) {
                    // Not made again: the stroke is still sealed and committed as drawn.
                    open.broken = true;
                }
            }
            Lent::Final(tx) => {
                // Not taken again (its stroke still commits, drawn flat): unmade.
                if let Some(f) = self.work.finals.map.get_mut(&tx) {
                    // Nothing of its last take is left (Spark 2): not a retry, nothing lent.
                    f.land.lent = false;
                    f.land.lent_local = false;
                    f.land.yield_on_return = false;
                    drop(f.land.invalidate());
                    f.state = super::FinalState::Unmade(super::FinalUnmade::Lost);
                    f.local_run = false;
                    f.retried = false;
                    self.work.lanes.counts.finals_unmade_lost = self.work.lanes.counts.finals_unmade_lost.saturating_add(1);
                }
            }
            Lent::Sealed { tx, revision, awaiting, .. } => {
                // The work lost, at its revision and reads: dropped if no longer the work due.
                let lost = ToolError::Failed(Message::new(super::lanes::WORK_LOST));
                if !matches!(self.publish_evaluation(tx, revision, &awaiting, Err(lost)), crate::Publication::Applied) {
                    return;
                }
            }
            Lent::Look { object, brushes, styles, .. } => {
                let look = ObjectLook {
                    object,
                    drawing: super::Drawing::Refused { reason: super::lanes::LOOK_LOST.to_owned() },
                    simplified: false,
                    coast_left_out: None,
                    water_left_out: None,
                    brushes_refused: Vec::new(),
                    brushes,
                    styles,
                };
                let held = look.held().freeze_kept(false);
                self.work.insert_held(look, held);
            }
        }
        self.work.lanes.counts.given_up = self.work.lanes.counts.given_up.saturating_add(1);
    }

    /// Forgets lost work that is gone: a stroke no longer pending or open, an object no longer in
    /// the newest view (a lane that lost work takes one job a batch until it is finished).
    fn forget_lost_gone(&mut self) {
        use super::lanes::Lost;
        if self.work.lanes.lost.is_empty() {
            return;
        }
        let open = self.work.open.as_ref().map(|o| o.tx);
        let view = self.view().0;
        let made = (self.brush_inputs(), self.style_inputs());
        // Work staged afresh since its losses (a reload, a rebase that ran the edit again) starts
        // again from none: what the count holds must be what is due now.
        let keep = |k: &Lost, count: &super::lanes::LostCount| match (*k, count.pin()) {
            (Lost::Tail(tx), _) => open == Some(tx),
            (Lost::Final(tx), _) => {
                self.work.finals.map.get(&tx).is_some_and(|f| matches!(f.state, super::FinalState::Due | super::FinalState::Retry | super::FinalState::Out))
            }
            (Lost::Sealed { tx, revision, .. }, super::lanes::Pin::Reads(read)) => {
                self.pending.iter().any(|p| p.input.tx == tx && p.revision == revision && p.result.awaiting.as_ref().is_some_and(|a| Arc::ptr_eq(a, read)))
            }
            (Lost::Look { id, made: with, .. }, super::lanes::Pin::Object(object)) => {
                with == made && view.and_then(|m| m.object(id)).is_some_and(|o| Arc::ptr_eq(o, object))
            }
            _ => false,
        };
        let kept = self.work.lanes.lost.iter().filter(|(k, n)| keep(k, n)).map(|(k, n)| (*k, n.clone())).collect();
        self.work.lanes.lost = kept;
    }

    /// Whether pending transaction `tx`'s stored result is a batch's work now (a commit waits for
    /// it: [`super::lanes::Lanes::lends`]).
    pub(crate) fn work_lends(&self, tx: TxId) -> bool {
        // Or its final out (#328 PR 3b1, E2): never computed inline beside a running final.
        self.work.lanes.lends(tx) || self.work.finals.out(tx)
    }

    /// Whether a pending edit waits for a batch out: a commit stops before it until that batch is
    /// finished ([`Session::settle`]), so a host that settles everything (a save, a close) waits
    /// for its batches first (fix round 2: only then, and saying so).
    pub fn awaits_work_out(&self) -> bool {
        self.pending.iter().any(|p| self.work_lends(p.input.tx))
    }

    /// What became of this session's batches beyond the ordinary finish (#328 PR 3a).
    pub fn lane_counts(&self) -> LaneCounts {
        self.work.lanes.counts
    }

    /// Whether the open land stroke's tail has nothing due: none open, or its newest revision
    /// computed over the outline beneath it as it stands and the brushes resolved now (what
    /// `open_job` checks before it reserves anything).
    fn tail_quiet(&self) -> bool {
        // A final due, or a retry that fits the free room, is the tail lane's (#328 PR 3b1, E10).
        if self.finals_to_take() {
            return false;
        }
        let Some(open) = self.work.open.as_ref() else { return true };
        if open.broken && open.worker.is_none() {
            // No worker, and none made: nothing to compute (a tail given up, or one that failed).
            return true;
        }
        if open.fresh || open.paused || open.lent || open.fed > open.computed {
            return false;
        }
        let Some((base, _)) = self.open_base(open.tx) else { return false };
        same_target(open.base.as_ref(), base.as_ref()) && open.brushes == self.brush_inputs()
    }

    /// The batch out on `lane`, if any.
    pub fn work_out(&self, lane: Lane) -> Option<BatchToken> {
        self.work.lanes.token(lane)
    }

    /// The bytes the batches out reserved (contract point 2): 0 with none out.
    pub fn work_reserved(&self) -> u64 {
        self.work.reserved_out()
    }

    /// The jobs waiting now: sealed strokes without their stored result, and looks out of date
    /// ([`WorkReport::backlog`] as a call would end).
    pub fn work_backlog(&self) -> usize {
        self.backlog()
    }

    /// Picks the jobs of the lanes asked in one pick, in the order a call picks them, and makes a
    /// batch of each lane's (none for a lane with no job): lent items marked and charged to the
    /// lane's record, the reservations split between them (#328 PR 3a). With `warm`, the bulk lane's
    /// one job is that land's look and nothing else ([`super::warm`]).
    pub(super) fn take_lanes(&mut self, tail: bool, bulk: bool, max: usize, warm: Option<ObjectId>) -> (Option<WorkBatch>, Option<WorkBatch>) {
        // Covers `work` and `take_work` alike (E6: the CLI's path is `work` alone).
        self.sweep_finals();
        let tokens = (tail.then(|| self.work.lanes.open(Lane::Tail)), bulk.then(|| self.work.lanes.open(Lane::Bulk)));
        let picked = self.pick(tail, bulk, max, warm);
        let (tail_jobs, bulk_jobs): (Vec<Job>, Vec<Job>) = picked.jobs.into_iter().partition(|j| matches!(j, Job::Open(_)));
        // What each lane's jobs take out of the session, marked and charged to its record (the
        // pick ran as a call always has: nothing changes its room before it ends).
        for job in &tail_jobs {
            if let Job::Open(job) = job
                && job.is_final
                && let Some(f) = self.work.finals.map.get_mut(&job.tx)
            {
                // A final's job (#328 PR 3b1): out, its worker and what it reads the record's.
                f.land.lent = true;
                f.state = super::FinalState::Out;
                let land = &f.land;
                let (bytes, edge, base, chain) = (land.worker_bytes, &land.edge_held, &land.base_held, Arc::clone(&land.stable));
                if let Some(out) = self.work.lanes.out_mut(Lane::Tail) {
                    out.owned = out.owned.saturating_add(bytes);
                    out.held = super::hold::Held::shared_union(edge, base);
                    out.chain = Some(chain);
                    out.tail = Some(job.tx);
                    out.lent.push(super::lanes::Lent::Final(job.tx));
                }
            } else if let Job::Open(job) = job
                && let Some(open) = self.work.open.as_mut().filter(|o| o.tx == job.tx)
            {
                open.lent = true;
                let (bytes, edge, base, chain) = (open.worker_bytes, &open.edge_held, &open.base_held, Arc::clone(&open.stable));
                if let Some(out) = self.work.lanes.out_mut(Lane::Tail) {
                    out.owned = out.owned.saturating_add(bytes);
                    out.held = super::hold::Held::shared_union(edge, base);
                    out.chain = Some(chain);
                    out.tail = Some(job.tx);
                    out.lent.push(super::lanes::Lent::Tail(job.tx));
                }
            }
        }
        for job in &bulk_jobs {
            let Some(out) = self.work.lanes.out_mut(Lane::Bulk) else { break };
            match job {
                Job::Sealed { tx, revision, awaiting, cells, .. } => {
                    let bytes = cells.read().unwrap_or_else(PoisonError::into_inner).as_ref().map_or(0, OutlineCells::heap_bytes);
                    out.owned = out.owned.saturating_add(bytes);
                    out.lent.push(super::lanes::Lent::Sealed { tx: *tx, revision: *revision, awaiting: Arc::clone(awaiting), held: Default::default() });
                }
                Job::Derived(d) => {
                    if d.previous.is_some() {
                        out.looks.insert(d.object.id());
                    }
                    out.lent.push(super::lanes::Lent::Look { object: Arc::clone(&d.object), brushes: d.brushes, styles: d.styles, held: Default::default() });
                }
                Job::Open(_) => {}
            }
        }
        let workers = self.work.workers;
        let mut batch = |lane: Lane, token: Option<BatchToken>, jobs: Vec<Job>, (reserved, mandatory): (u64, u64)| {
            let token = token?;
            if jobs.is_empty() {
                self.work.lanes.close(lane);
                return None;
            }
            let out = self.work.lanes.out_mut(lane)?;
            // The pick reserved the held-by-address table too (#593). Its allocation is now
            // charged as held by Lanes::held, so transfer those bytes out of the reservation.
            let table = out.held.table_bytes();
            out.reserved = reserved.saturating_sub(table);
            out.mandatory = mandatory.saturating_sub(table);
            Some(WorkBatch::new(token, jobs, workers, out))
        };
        let tail = batch(Lane::Tail, tokens.0, tail_jobs, picked.tail);
        let bulk = batch(Lane::Bulk, tokens.1, bulk_jobs, picked.bulk);
        let counts = &mut self.work.lanes.counts;
        for (lane, taken) in [(Lane::Tail, tail.is_some()), (Lane::Bulk, bulk.is_some())] {
            if let Some(n) = counts.taken.get_mut(lane.index()).filter(|_| taken) {
                *n = n.saturating_add(1);
            }
        }
        (tail, bulk)
    }

    /// Publishes `done`'s results in job order, counting them into `report`, takes back what a
    /// cancelled job was lent, and closes its lane's record (its reservations released).
    fn publish_batch(&mut self, done: WorkDone, report: &mut WorkReport) {
        self.pending.blocked = None;
        done.returned();
        let lane = done.token.lane();
        let cancelled = self.work.lanes.out(lane).is_some_and(super::lanes::Out::cancelled);
        let WorkDone { jobs, done: results, unstarted, .. } = done;
        if unstarted {
            self.work.lanes.counts.unstarted = self.work.lanes.counts.unstarted.saturating_add(1);
        }
        for (job, done) in jobs.into_iter().zip(results) {
            let Some(done) = done else {
                if !unstarted {
                    self.work.lanes.counts.cancelled = self.work.lanes.counts.cancelled.saturating_add(1);
                }
                self.unrun(job);
                continue;
            };
            // A replay the cancel stopped at a step: nothing of it holds, the edit is due again
            // (contract point 5; never failed or withdrawn, as the edit's own Cancel would).
            let done = match (job, done) {
                (Job::Sealed { tx, revision, awaiting, evaluator, .. }, super::Done::Sealed(d)) if awaiting.stopped_by(&d.0, cancelled) => {
                    self.work.lanes.counts.cancelled = self.work.lanes.counts.cancelled.saturating_add(1);
                    let (_, cells) = *d;
                    self.unrun(Job::Sealed { tx, revision, awaiting, evaluator, cells: Box::new(std::sync::RwLock::new(cells)) });
                    continue;
                }
                (job, done) => (job, done),
            };
            let (job, done) = done;
            // Finished: lost no longer (#328 PR 3a fix round 1).
            if let Some(key) = job.lost_key() {
                self.work.lanes.lost.remove(&key);
            }
            let class = job.class() as usize;
            if let (Some(r), Some(t)) = (report.ran.get_mut(class), self.work.trace.jobs.get_mut(class)) {
                *r += 1;
                *t = t.saturating_add(1);
            }
            match self.publish_done(job, done) {
                Fate::Applied => report.published += 1,
                Fate::Stale => report.stale += 1,
                Fate::Failed => report.failed += 1,
                // Counted by `WorkTrace::not_local`: due again, neither stale nor failed.
                Fate::Unmade => {}
            }
        }
        // A tail worker not handed back by any job (none can be: one job a batch) stays lent no
        // longer than its record.
        if lane == Lane::Tail
            && let Some(open) = self.work.open.as_mut().filter(|o| o.lent)
        {
            open.lent = false;
            drop(open.invalidate());
        }
        // So does a final's (#328 PR 3b1, S2): due again, with no worker.
        let tail = self.work.lanes.out(lane).and_then(|o| o.tail);
        if lane == Lane::Tail
            && let Some(f) = tail.and_then(|tx| self.work.finals.map.get_mut(&tx)).filter(|f| f.land.lent)
        {
            f.worker_lost();
        }
        self.work.lanes.close(lane);
    }

    /// Ends the finish of a warm look (#592), or of the oldest edit's result taken alone (#328
    /// 3c-2c): as any call but for the overload ladder, which stays where it is, whatever flag an
    /// ordinary take of either lane left.
    fn end_warm(&mut self, report: &mut WorkReport) {
        self.account_call(report);
        report.overload = self.work.overload;
        report.open_worker = self.work.open.as_ref().map_or(0, |o| o.worker_bytes);
        self.measured = false;
    }

    /// What ends every call: looks evicted to the room, the finals that fit now due again, the
    /// counters.
    fn account_call(&mut self, report: &WorkReport) {
        self.evict_derived();
        // Finals left unmade for room that fit the room now are due again (N15).
        self.retry_unmade();
        let t = &mut self.work.trace;
        t.published = t.published.saturating_add(report.published as u64);
        t.stale = t.stale.saturating_add(report.stale as u64);
        t.failed = t.failed.saturating_add(report.failed as u64);
    }

    /// Ends a call: looks evicted to the room (beside what the batches still out reserved), the
    /// counters, and with `budget` (a call that took the bulk lane) the backlog and the overload
    /// ladder's step; without it (the tail lane alone) only the last step while the pen's tail does
    /// not fit.
    fn end_call(&mut self, budget: Option<WorkBudget>, report: &mut WorkReport) {
        self.account_call(report);
        match budget {
            Some(budget) => {
                self.work.bulk_backlog = budget.backlog;
                report.backlog = self.backlog();
                let w = &mut self.work;
                w.trace.peak_backlog = w.trace.peak_backlog.max(report.backlog as u64);
                if w.squeezed || w.tail_squeezed {
                    // Mandatory work did not fit the room: the last step, said so, until it does.
                    w.overload = Overload::Bodies;
                } else if report.backlog > budget.backlog {
                    w.overload = w.overload.up();
                } else if report.backlog <= budget.backlog / 2 {
                    w.overload = w.overload.down();
                }
                if w.overload.is_simplified() {
                    w.trace.simplified_calls = w.trace.simplified_calls.saturating_add(1);
                }
                report.overload = w.overload;
                report.open_worker = w.open.as_ref().map_or(0, |o| o.worker_bytes);
                if report.overload == Overload::Normal {
                    // Back to normal: what was drawn plainer is due again.
                    report.backlog = self.backlog();
                }
            }
            None => {
                let w = &mut self.work;
                if w.tail_squeezed {
                    w.overload = Overload::Bodies;
                }
                report.overload = w.overload;
                report.open_worker = w.open.as_ref().map_or(0, |o| o.worker_bytes);
            }
        }
        self.measured = false;
    }
}

impl super::State {
    /// What the batches out reserved ([`Session::work_reserved`]).
    pub(crate) fn reserved_out(&self) -> u64 {
        self.lanes.reserved().0
    }
}
