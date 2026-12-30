//! The oldest edit's stored result as a bulk batch of its own (#328 3c-2c), for a host whose
//! journal writes are apart from the frame ([`Session::set_writes_apart`]).
//!
//! **Why.** A stored result whose reservation does not fit the room is taken by no
//! [`Session::take_work`]: it waits, and the edits behind it with it. Inline, the commit then
//! computes it on the frame (`Session::evaluate_now`, through [`Session::settle`] or
//! [`Session::commit_ready_with_fallback`]). With writes apart nothing computes on the frame, so
//! that edit would wait for ever, and a close with it.
//!
//! **The job.** [`Session::take_front_result`] is that fallback moved to the bulk lane, with its
//! rules: the oldest pending edit's result, as the commit would compute it (in its final's cell
//! index or the one kept for its target, no pin keeping either from it), whatever the room. A deep
//! edit staged again past its estimate keeps its own limit, the budget less the committed document
//! (`Session::committed_room`): past it, it is refused by name here, as at its commit, and the next
//! edit is looked at. Its reservation is the batch's while it is out, so every take, eviction and
//! the ledger count it; it is released however the batch ends (finished, cancelled, handed back
//! unstarted, or lost and recovered). The batch is run and finished as any other, and its finish
//! leaves the overload ladder as it is: its take read no backlog.
//!
//! **What it never does.** It takes nothing while the bulk lane has a batch out, while the oldest
//! edit is not sealed or has its result, or while that result is a batch's work already (a tail
//! batch holds its worker, or its final is out). A final only due is dropped first, as at a commit.
//! A result that comes back late (its edit withdrawn meanwhile, or staged again) is dropped by the
//! tags every stored result has.

use std::sync::{Arc, RwLock};

use super::lanes::Lent;
use super::pick::stored_need;
use super::{Job, Lane, Session, WorkBatch};
use crate::session::Phase;
use crate::stroke::Waiting;
use crate::stroke::deep::{DeepAwaiting, past_room};
use crate::tx::TxState;

impl Session {
    /// Takes the oldest pending edit's missing stored result as a batch of the bulk lane, its only
    /// job (see the [module](super::front) docs), for a host with writes apart whose
    /// [`Session::take_work`] gives nothing for it: its drain takes a write, or else starts a batch
    /// (`take_work`, or this when that gives none), waits for whichever is out, and again. Run and
    /// finished as any batch. `None` while the bulk lane has a batch out, with nothing pending,
    /// when the oldest edit is not sealed or already has its result, and while a lane computes it.
    pub fn take_front_result(&mut self) -> Option<WorkBatch> {
        self.in_phase(Phase::Take, Session::take_front)
    }

    fn take_front(&mut self) -> Option<WorkBatch> {
        self.finish_abandoned();
        if self.work.lanes.out(Lane::Bulk).is_some() {
            return None;
        }
        self.sweep_finals();
        // Again after an edit refused past its room: the next one is the oldest then.
        loop {
            let p = self.pending.front().filter(|p| p.state == TxState::Sealed)?;
            let (tx, revision, awaiting) = (p.input.tx, p.revision, Arc::clone(p.result.awaiting.as_ref()?));
            // As at its commit: a final only due goes, one out is waited for.
            self.drop_due_final(tx);
            if self.work_lends(tx) {
                return None;
            }
            let need = |s: &Session| s.pending.stored_needs().iter().find(|(t, _)| *t == tx).map_or_else(|| stored_need(&awaiting), |(_, n)| *n);
            let (job, need, cells) = match &*awaiting {
                Waiting::Deep(d) if d.restaged => {
                    let room = self.committed_room();
                    if d.needed > room {
                        self.publish_evaluation(tx, revision, &awaiting, Err(past_room(d.needed, room)));
                        continue;
                    }
                    let max_bytes = d.max_bytes.min(room);
                    self.room_for(max_bytes, tx);
                    let job = if max_bytes < d.max_bytes {
                        Arc::new(Waiting::Deep(Box::new(DeepAwaiting { max_bytes, ..(**d).clone() })))
                    } else {
                        Arc::clone(&awaiting)
                    };
                    (job, max_bytes, None)
                }
                Waiting::Deep(d) => {
                    let cells = if d.takes_index() { self.work.take_cells_of(d.object) } else { None };
                    // Handed its object's index, it is reserved beside it, as a take reserves it.
                    let handed = cells.as_ref().and_then(|c| d.with_index(c.heap_bytes()).map(|n| n.saturating_sub(c.heap_bytes())));
                    (Arc::clone(&awaiting), handed.unwrap_or_else(|| need(self)), cells)
                }
                Waiting::Stroke(a) => {
                    let need = need(self);
                    (Arc::clone(&awaiting), need, self.stored_cells(tx, a.object, None))
                }
            };
            self.measured = false;
            let token = self.work.lanes.open(Lane::Bulk);
            let workers = self.work.workers;
            let out = self.work.lanes.out_mut(Lane::Bulk)?;
            out.owned = cells.as_ref().map_or(0, |c| c.heap_bytes());
            out.reserved = need;
            out.mandatory = need;
            out.front = true;
            // The entry's own reads, so the record charges them only once the entry no longer does.
            out.lent.push(Lent::Sealed { tx, revision, awaiting, held: Default::default() });
            let jobs = vec![Job::Sealed { tx, revision, awaiting: job, evaluator: Arc::clone(&self.strokes), cells: Box::new(RwLock::new(cells)) }];
            let batch = WorkBatch::new(token, jobs, workers, out);
            if let Some(n) = self.work.lanes.counts.taken.get_mut(Lane::Bulk.index()) {
                *n = n.saturating_add(1);
            }
            return Some(batch);
        }
    }
}
