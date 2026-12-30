//! The sequencer's side of strokes ([`crate::stroke`]): admission, sealing, cancelling, and
//! their stored results computed inline or published from the scheduler.

use std::sync::Arc;

use fantasymapcraft_base::{Message, ObjectId, TxId};
use fantasymapcraft_brush_model::outline::OutlineCells;
use fantasymapcraft_derive::{CancelToken, NoProgress};
use fantasymapcraft_doc::{DocError, Map};

use super::schedule::FinalFeed;
use super::{Admitted, At, Env, Publication, Request, Session, outcome_value, run_edit};
use crate::error::ToolError;
use crate::stroke::{Eval, Evaluation, SealedInput, StrokeJob, StrokeStart, StrokeTarget, Waiting};
use crate::tx::{Authority, Keys, TxState, insert_lock, object_lock};

/// Refuses a stroke whose target a lock keeps from changing in `map`, the view beneath it (D54):
/// at pen-down, and again whenever it is staged (its seal, a rebase, its stored result), so a
/// stroke on a locked object or layer never applies, and never waits to fail at its commit.
pub(super) fn refuse_locked(map: &Map, start: &StrokeStart) -> Result<(), ToolError> {
    let lock = match start.target {
        StrokeTarget::Object(id) | StrokeTarget::Through(id) | StrokeTarget::Within(id) => object_lock(map, id),
        StrokeTarget::New { core, layer, .. } => insert_lock(map, core, layer),
    };
    match lock {
        Some(what) => Err(ToolError::from_explain(&DocError::Locked { what })),
        None => Ok(()),
    }
}

impl Session {
    /// Admits a stroke ([`crate::stroke`]): open while `job` has no sealed input, with the ids and
    /// seed `brush.stroke` takes.
    pub(crate) fn admit_stroke(&mut self, job: StrokeJob, authority: &Authority) -> Result<Admitted, ToolError> {
        let spec = crate::tools::brush::stroke_spec();
        let params = crate::tools::brush::start_params(&job.start);
        let cancel = CancelToken::new();
        let request = Request { authority, invocation: None, cancel: &cancel, progress: &NoProgress };
        self.admit(&spec, params, None, Some(Box::new(job)), request)
    }

    /// Seals open stroke `tx` with its conditioned input: it becomes `Sealed`, staged against the
    /// view beneath it with its ids and a placeholder, and the transactions behind it are rebased;
    /// its stored result is the scheduler's to compute ([`Session::work`]), or the commit's.
    /// Refused, and the stroke withdrawn, when it does not apply.
    pub(crate) fn seal_stroke(&mut self, tx: TxId, sealed: SealedInput, tail: Option<FinalFeed>) -> Result<serde_json::Value, ToolError> {
        let i = self.pending.iter().position(|p| p.input.tx == tx && p.state == TxState::Open).ok_or(ToolError::NotPending { tx: tx.get() })?;
        let (base, base_view) = self.base_of(i);
        let view = self.fresh_view()?;
        let Some(p) = self.pending.get_mut(i) else { return Err(ToolError::NotPending { tx: tx.get() }) };
        let mut input = p.input.clone();
        if let Some(job) = input.stroke.as_mut() {
            job.sealed = Some(sealed);
        }
        let env = Env {
            fonts: self.fonts,
            look: self.look.as_deref(),
            packs: &self.packs,
            not_offered: &self.not_offered,
            nonce: self.nonce,
            strokes: &*self.strokes,
            edit_limit: self.edit_limit,
            ladders: &self.work.ladders,
            dependents: self.dependents.as_deref(),
            new_look: self.new_look,
            watch: self.phase_watch(),
        };
        let cancel = CancelToken::new();
        let at = At { base: base.as_ref(), base_view, view, cancel: &cancel, progress: &NoProgress };
        self.measured = false;
        match run_edit(&env, &input, at, &mut self.bk.generations) {
            Ok(staged) => {
                let Some(p) = self.pending.get_mut(i) else { return Err(ToolError::NotPending { tx: tx.get() }) };
                let mut changed = p.result.writes.clone();
                changed.extend(&staged.writes);
                p.input = input;
                p.revision = p.revision.saturating_add(1);
                p.base = base_view;
                p.state = TxState::Sealed;
                p.result = staged;
                self.rebase_from(i + 1, changed, None);
                // A land stroke's tail becomes its final with wet tails on (#328 PR 3b1).
                self.seal_tail(tx, tail);
                let p = self.pending.iter().find(|p| p.input.tx == tx).ok_or(ToolError::NotPending { tx: tx.get() })?;
                Ok(outcome_value(&p.result, tx, None, TxState::Sealed, false))
            }
            Err(e) => {
                if let Some(p) = self.pending.remove(i) {
                    self.remember(tx, TxState::Failed, Some(e.clone()));
                    self.rebase_from(i, p.result.writes, None);
                }
                Err(e)
            }
        }
    }

    /// Withdraws every open stroke ("Close anyway": an open stroke's input is not kept) and says
    /// so.
    pub(crate) fn cancel_open_strokes(&mut self) -> Vec<Message> {
        let open: Vec<TxId> = self.pending.iter().filter(|p| p.state == TxState::Open).map(|p| p.input.tx).collect();
        open.into_iter()
            .filter(|tx| self.withdraw(*tx).is_ok())
            .map(|_| Message::new("The stroke being drawn was cancelled: a stroke is kept only once the pen is lifted."))
            .collect()
    }

    /// The progress and Cancel of pending deep edit `tx` while it waits for its replay (P1b-T3,
    /// D66): readable and cancellable from any thread, also while [`Session::work`] runs it.
    /// `None` when `tx` is not a deep edit waiting for its replay.
    pub fn edit_progress(&self, tx: TxId) -> Option<Arc<crate::stroke::EditProgress>> {
        self.pending.iter().find(|p| p.input.tx == tx).and_then(|p| p.result.awaiting.as_ref()).and_then(|w| w.progress().cloned())
    }

    /// Whether pending transaction `tx` is a sealed stroke still waiting for its stored result.
    pub fn is_evaluating(&self, tx: TxId) -> bool {
        self.pending.iter().any(|p| p.input.tx == tx && p.result.awaiting.is_some())
    }

    /// Computes the stored result of pending stroke `tx` on this thread if it is waiting for one,
    /// and publishes it. `false` when the stroke failed (its failure is queued, as a published
    /// failure's is) or is no longer pending.
    pub(crate) fn evaluate_now(&mut self, tx: TxId) -> bool {
        // Twice for a stroke (a rebase may stage it again), once more for a deep edit staged
        // again past its estimate (#271b).
        for _ in 0..3 {
            let Some(p) = self.pending.iter().find(|p| p.input.tx == tx) else { return false };
            let Some(awaiting) = p.result.awaiting.clone() else { return true };
            let revision = p.revision;
            let mut deep_cells = None;
            // A deep edit staged again runs here only within the budget the committed document
            // leaves, its reservation at most that (#271b); looks give way for it first.
            let result = match &*awaiting {
                Waiting::Deep(d) if d.restaged => {
                    let room = self.committed_room();
                    if d.needed > room {
                        Err(crate::stroke::deep::past_room(d.needed, room))
                    } else {
                        let d = crate::stroke::deep::DeepAwaiting { max_bytes: d.max_bytes.min(room), ..(**d).clone() };
                        self.room_for(d.max_bytes, tx);
                        let (object, mut cells) = (d.object, None);
                        let result = Waiting::Deep(Box::new(d)).evaluate(&*self.strokes, &mut cells, &CancelToken::new());
                        deep_cells = cells.map(|c| (object, c));
                        result
                    }
                }
                Waiting::Stroke(a) => {
                    // In the cell index kept for its target, which then describes its result (P1b-M1c):
                    // its final's first (#328 PR 3b1).
                    // Counted once, as a batch's stored result is (#328 PR 3b2a, Spark 1). The
                    // stroke a commit computes is the oldest pending: no pin keeps an index from it.
                    let mut cells = self.stored_cells(tx, a.object, None);
                    let result = awaiting.evaluate(&*self.strokes, &mut cells, &CancelToken::new());
                    if let Some(cells) = cells {
                        self.work.keep_cells(a.object, cells);
                    }
                    result
                }
                Waiting::Deep(d) => {
                    // In the cell index kept for its object (D146 PR 4), kept again only for the
                    // stack its result stages.
                    let mut cells = if d.takes_index() { self.work.take_cells_of(d.object) } else { None };
                    let result = awaiting.evaluate(&*self.strokes, &mut cells, &CancelToken::new());
                    deep_cells = cells.map(|c| (d.object, c));
                    result
                }
            };
            self.work.count_inline();
            self.publish_evaluation(tx, revision, &awaiting, result);
            if let Some((object, cells)) = deep_cells {
                self.keep_deep_cells(tx, object, cells);
            }
        }
        self.pending.iter().any(|p| p.input.tx == tx && p.result.awaiting.is_none())
    }

    /// Keeps `cells`, handed back by deep edit `tx`'s replay on `object` (D146 PR 4: the index kept
    /// for the object, or one the replay built, #341), as the index kept for the object: when its
    /// result is staged and the index describes the very stack it stages; or when the edit was
    /// withdrawn (a cancel before its replay started) and the index describes the object's stored
    /// outline, the very allocation (review of PR 4, P3-5). Otherwise (the edit failed, waits again,
    /// or its result was dropped as stale) the index is dropped, never kept describing another
    /// outline. Nor is it kept in place of another object's (#341): that is the object being
    /// painted, whose next stroke would build its index again. A stated limit (#348): where an
    /// earlier job of the same batch kept an index it built, the one this edit was handed is
    /// dropped too, and its object's next edit builds one again.
    pub(crate) fn keep_deep_cells(&mut self, tx: TxId, object: ObjectId, cells: OutlineCells) {
        if self.work.kept_cells().is_some_and(|(o, _)| o != object) {
            return;
        }
        let describes = |o: &fantasymapcraft_brush_model::Outline| Arc::ptr_eq(cells.outline().shared_index(), o.shared_index());
        let keep = match self.pending.iter().find(|p| p.input.tx == tx) {
            Some(p) => p.result.awaiting.is_none() && p.input.deep.as_ref().is_some_and(|d| describes(&d.edited.painted.outline)),
            None => self.map().and_then(|m| m.object(object)).and_then(|o| crate::stroke::painted_of(o)).is_some_and(|p| describes(&p.outline)),
        };
        if keep {
            self.work.keep_cells(object, cells);
        }
    }

    /// The cell index the scheduler keeps for the land object it last painted or edited (P1b-O4b,
    /// D146 PR 4), with that object: what its next stroke or deep edit is applied in.
    pub fn kept_cells(&self) -> Option<(ObjectId, &OutlineCells)> {
        self.work.kept_cells()
    }

    /// Publishes a stroke's stored result computed from `read` for input revision `revision`
    /// (see [`schedule`](super::schedule)): dropped when the stroke is no longer pending, its input moved on, it
    /// is no longer waiting, or the target it read changed beneath it since; otherwise staged
    /// with it (a refusal fails the stroke, with its reason) and the transactions behind it
    /// rebased.
    pub(crate) fn publish_evaluation(&mut self, tx: TxId, revision: u64, read: &Waiting, result: Result<Evaluation, ToolError>) -> Publication {
        let Some(i) = self.pending.iter().position(|p| p.input.tx == tx) else { return Publication::Dropped };
        let Some(p) = self.pending.get(i) else { return Publication::Dropped };
        let current = p.revision == revision && p.result.awaiting.as_ref().is_some_and(|a| a.same_reads(read));
        if !current {
            return Publication::Dropped;
        }
        // A deep edit cancelled through its progress (P1b-T3) is withdrawn, not failed: Cancel
        // changes nothing (D66).
        if read.progress().is_some_and(|p| p.is_cancelled()) {
            return match self.withdraw(tx) {
                Ok(()) => Publication::Applied,
                Err(_) => Publication::Dropped,
            };
        }
        // Past its estimate: waits again with the need its replay met, admitted as any job is.
        if let Ok(Evaluation::Restage { max_bytes, bounds, needed }) = &result {
            if let Some(Waiting::Deep(d)) = p.result.awaiting.as_deref() {
                let again = crate::stroke::deep::DeepAwaiting { max_bytes: *max_bytes, bounds: *bounds, needed: *needed, restaged: true, ..(**d).clone() };
                if let Some(p) = self.pending.get_mut(i) {
                    p.result.awaiting = Some(Arc::new(Waiting::Deep(Box::new(again))));
                }
                self.work.count_restaged();
            }
            return Publication::Applied;
        }
        self.measured = false;
        let input = p.input.clone();
        let staged = result.and_then(|evaluated| {
            let mut input = input;
            match evaluated {
                Evaluation::Stroke(e) => {
                    if let Some(job) = input.stroke.as_mut() {
                        job.eval = Eval::Deferred(Some(Arc::new(*e)));
                    }
                }
                Evaluation::Deep(d) => input.deep = Some(Arc::new(*d)),
                Evaluation::Restage { .. } => return Err(ToolError::internal("A deep edit was staged again twice.")),
            }
            let (base, base_view) = self.base_of(i);
            let view = self.fresh_view()?;
            let env = Env {
                fonts: self.fonts,
                look: self.look.as_deref(),
                packs: &self.packs,
                not_offered: &self.not_offered,
                nonce: self.nonce,
                strokes: &*self.strokes,
                edit_limit: self.edit_limit,
                ladders: &self.work.ladders,
                dependents: self.dependents.as_deref(),
                new_look: self.new_look,
                watch: self.phase_watch(),
            };
            let cancel = CancelToken::new();
            let at = At { base: base.as_ref(), base_view, view, cancel: &cancel, progress: &NoProgress };
            run_edit(&env, &input, at, &mut self.bk.generations).map(|staged| (input, staged))
        });
        match staged {
            Ok((input, staged)) => {
                let mut changed = Keys::NONE;
                if let Some(p) = self.pending.get_mut(i) {
                    changed.extend(&p.result.writes);
                    changed.extend(&staged.writes);
                    p.input = input;
                    p.result = staged;
                }
                self.rebase_from(i + 1, changed, None);
            }
            Err(e) => {
                if let Some(p) = self.pending.remove(i) {
                    self.fail(&p, e);
                    self.rebase_from(i, p.result.writes, None);
                }
            }
        }
        Publication::Applied
    }
}
