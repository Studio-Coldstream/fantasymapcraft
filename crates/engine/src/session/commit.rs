//! Commits in admission order: settlements, the commit of the front transaction, its
//! publication, and delivery of outcomes.
//!
//! **The stack's budget** (P1b-T4). A commit that takes a land object's stack to 4,096 entries
//! admits its settle ([`AUTOMATIC_SETTLE`]); past it, strokes on the object are refused
//! (`stroke::STACK_FULL`) until it is settled, and stroke results warn from 256 entries
//! (`region::settle_advice`).

use fantasymapcraft_base::{Arg, Explain, Message, ObjectId, TxId};
use fantasymapcraft_doc::{Map, PaintedKind, Payload};
use fantasymapcraft_format::Patch;

use std::sync::Arc;

use super::{Committed, NOT_SAVED, Pending, Phase, Prepared, Session, Settled, durable, extend, outcome_value, reapply};
use crate::dependents::{IdBlock, StepInput};
use crate::history::Moved;
use crate::rekey::Remap;
use crate::tool::Outcome;
use crate::tx::{Keys, TxState};

/// What a commit that took land object {object} to its budget says: its settle is admitted.
pub const AUTOMATIC_SETTLE: &str = "Land object {object} reached the most strokes it can hold, so its oldest strokes are being settled now, all but the latest 64 (transaction {tx}): their edges keep their look, and Undo brings them back.";
/// What it says when that settle could not be admitted: new strokes on it are refused until it is
/// settled (`stroke::STACK_FULL`).
pub const AUTOMATIC_SETTLE_REFUSED: &str = "Land object {object} reached the most strokes it can hold, and its oldest strokes could not be settled: {reason} New strokes on it are refused until its older strokes are settled (`painted.settle`).";

/// What a host's result says when the automatic settle it set off failed.
pub const AUTOMATIC_SETTLE_FAILED: &str = "The oldest strokes could not be settled automatically: {reason} New strokes on this land object are refused until its older strokes are settled (`painted.settle`).";

/// The land objects a commit of `patches` took from below their stack's budget (`MAX_ENTRIES`) to
/// it: `before` is the committed map before, `after` after; in id order.
fn at_budget(before: Option<&Map>, after: Option<&Map>, patches: &[Patch]) -> Vec<ObjectId> {
    let depth = |m: Option<&Map>, id: ObjectId| {
        m.and_then(|m| m.object(id)).and_then(|o| match o.payload() {
            Payload::Painted { kind: PaintedKind::Region, painted } => Some(painted.entries.len() as u64),
            _ => None,
        })
    };
    let mut out: Vec<ObjectId> = patches
        .iter()
        .filter_map(|p| match p {
            Patch::StackEdit { id, .. }
            | Patch::PaintedEdit { id, .. }
            | Patch::StackEntryEdit { id, .. }
            | Patch::StackSettle { id, .. }
            | Patch::ObjectReplace { id, .. }
            | Patch::ObjectInsert { id, .. }
            | Patch::ObjectRestore { id, .. } => Some(*id),
            _ => None,
        })
        .filter(|&id| {
            let max = fantasymapcraft_brush_model::painted::MAX_ENTRIES;
            depth(after, id) == Some(max) && depth(before, id).is_none_or(|n| n < max)
        })
        .collect();
    out.sort_unstable();
    out.dedup();
    out
}

/// What [`Session::commit_front`] did.
enum Step {
    Committed(Committed),
    /// The front transaction failed; its failure is queued.
    Failed,
    /// The front transaction's group was written, but whether it is durable is unknown.
    InDoubt(Settled),
    /// Nothing to commit.
    Idle,
}

/// Why the oldest pending transaction did not enter `Committing`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Halt {
    /// It is not sealed (or nothing is pending).
    Idle,
    /// It failed; its failure is queued.
    Failed,
    /// Its stored result is a lane's work: a batch's now ([`crate::session::schedule::lanes`]), so
    /// it waits for that batch's finish, never computed here beside it; or, with writes apart, the
    /// next one's, since nothing is computed on the frame then.
    Lent,
}

/// Remembers `one` in `told`, the oldest forgotten past [`super::MAX_WAITING_TOLD`].
fn remember(told: &mut std::collections::VecDeque<[u8; 32]>, one: [u8; 32]) {
    if !told.contains(&one) {
        told.push_back(one);
    }
    while told.len() > super::MAX_WAITING_TOLD {
        told.pop_front();
    }
}

/// What a message is remembered as once it was said.
fn told_as(message: &Message) -> [u8; 32] {
    fantasymapcraft_base::blake3::hash(message.english().as_bytes())
}

impl Session {
    /// The next settlement: first any failure not yet reported (a transaction a rebase or a
    /// published result failed, in the order they failed), then the commit of the oldest pending
    /// transaction if it is sealed. `None` when there is neither, and while the oldest's stored
    /// result is a batch's work out on a lane (#328 PR 3a): it commits once that batch is
    /// finished ([`Session::finish_work`]); a host with batches out finishes them first. With writes
    /// apart ([`Session::set_writes_apart`]) it, and every call here that commits, only reports
    /// failures: an edit commits through [`Session::take_write`] and nowhere else.
    ///
    /// A commit prepares everything that can fail while the transaction is still `Sealed`: its
    /// candidate `CommandId`, the re-keying of its provisional ids and the application of its
    /// final patches to the committed map. Only then does it enter `Committing` (§3.2: from there
    /// on it will be written), and then `Committed`, the committed map replaced.
    pub fn commit_next(&mut self) -> Option<Settled> {
        let s = self.next_settlement();
        if let Some(s) = &s {
            self.deliver(std::slice::from_ref(s));
        }
        s
    }

    /// [`Session::commit_next`] without returning its outcome to a caller yet.
    pub(crate) fn next_settlement(&mut self) -> Option<Settled> {
        if let Some(f) = self.failures.pop_front() {
            return Some(f);
        }
        match self.commit_front() {
            Step::Committed(c) => Some(Settled::Committed(c)),
            Step::Failed => self.failures.pop_front(),
            Step::InDoubt(s) => Some(s),
            Step::Idle => None,
        }
    }

    /// Settles until transaction `tx` has settled, and returns its settlement; every other
    /// failure stays queued for [`Session::settle`] to report. `None` if `tx` is not pending and
    /// has no failure waiting to be reported.
    pub(crate) fn settle_until(&mut self, tx: TxId) -> Option<Settled> {
        loop {
            if let Some(i) = self.failures.iter().position(|f| f.tx() == tx) {
                return self.failures.remove(i);
            }
            if !self.pending.iter().any(|p| p.input.tx == tx) {
                return None;
            }
            match self.commit_front() {
                Step::Committed(c) if c.tx == tx => return Some(Settled::Committed(c)),
                Step::Committed(_) | Step::Failed => {}
                Step::InDoubt(s) if s.tx() == tx => return Some(s),
                Step::InDoubt(s) => {
                    // Reported by `settle`; `tx`, behind it, waits.
                    self.failures.push_back(s);
                    return None;
                }
                Step::Idle => return None,
            }
        }
    }

    /// Takes the oldest pending transaction into `Committing` (§3.2) and leaves it there: its
    /// stored result final (computed here if no worker has yet), its `CommandId` assigned and its
    /// provisional ids re-keyed, so nothing can withdraw it any more; [`Session::commit_next`] (or
    /// [`Session::settle`]) then writes it and reports its outcome. What a host whose journal
    /// writer runs apart from the sequencer does at hand-off. `None`, entering nothing, when the
    /// oldest is not sealed or is already `Committing`, when it failed here (its failure is
    /// queued, as a commit's is), or while its stored result is a batch's work out on a lane.
    pub fn begin_commit(&mut self) -> Option<TxId> {
        if self.writes_apart() || self.pending.front().is_some_and(|p| p.state == TxState::Committing) {
            return None;
        }
        self.enter_committing().ok()
    }

    /// Brings the oldest pending transaction into `Committing` unless it is there already; its
    /// transaction, or why not.
    fn enter_committing(&mut self) -> Result<TxId, Halt> {
        // Finals of transactions no longer pending as sealed go first (#328 PR 3b1, E6).
        self.sweep_finals();
        if self.pending.front().is_some_and(|p| p.base != self.committed_view && p.state == TxState::Sealed) {
            // Never expected: every change below the front rebases it. Rebase, to be safe.
            self.rebase_from(0, Keys::whole_map(), None);
            if !self.failures.is_empty() {
                return Err(Halt::Failed);
            }
        }
        let Some(front) = self.pending.front() else { return Err(Halt::Idle) };
        let tx = front.input.tx;
        match front.state {
            TxState::Committing => return Ok(tx),
            TxState::Sealed => {}
            _ => return Err(Halt::Idle),
        }
        // A commit waits for its stored result (CONCEPT §2.9): computed here if no worker has yet;
        // while a batch out computes it, or waits for the tail's worker it needs, it waits for
        // that batch (#328 PR 3a fix round 1: never computed twice, unreserved, beside it).
        // With writes apart it is never computed here, whatever brought it to the front (a
        // cancelled edit withdrawn below, a rebase), nor in a close such a session runs inline:
        // the host's lanes give it (`Session::take_front_result` one that fits no take).
        if front.result.awaiting.is_some() && self.results_off_frame() {
            return Err(Halt::Lent);
        }
        // Its final only due is dropped first (#328 PR 3b1, S3): a commit waits for a final out,
        // never for one not started.
        self.drop_due_final(tx);
        let Some(front) = self.pending.front() else { return Err(Halt::Idle) };
        if front.result.awaiting.is_some() && self.work_lends(tx) {
            return Err(Halt::Lent);
        }
        if front.result.awaiting.is_some() && !self.evaluate_now(tx) {
            return Err(Halt::Failed);
        }
        // A deep edit cancelled after its replay was published (P1b-T3, D66), through its progress
        // or its call's token: withdrawn, never committed; the next one is taken.
        if self.pending.front().is_some_and(|p| p.state == TxState::Sealed && p.input.deep_progress.as_ref().is_some_and(|d| d.is_cancelled())) {
            return match self.withdraw(tx) {
                Ok(()) => self.enter_committing(),
                Err(_) => Err(Halt::Idle),
            };
        }
        // A previewed stroke is checked again against the base it commits on (§3.6), and refused
        // with `base_changed` rather than commit something other than its preview.
        if let Err(e) = self.check_front_token() {
            if let Some(p) = self.pending.pop_front() {
                self.fail(&p, e);
                self.rebase_from(0, p.result.writes.clone(), None);
            }
            return Err(Halt::Failed);
        }
        // Still sealed: a CommandId is consumed only by a transaction that will be written (§2.4).
        // With a journal it is the `Seq` the group's first record will get.
        match self.prepare_front() {
            Ok(prepared) => {
                self.measured = false;
                if let Some(p) = self.pending.front_mut() {
                    p.state = TxState::Committing;
                    p.prepared = Some(Box::new(prepared));
                }
                Ok(tx)
            }
            Err(e) => {
                if let Some(p) = self.pending.pop_front() {
                    self.fail(&p, e);
                    self.rebase_from(0, p.result.writes.clone(), None);
                }
                Err(Halt::Failed)
            }
        }
    }

    /// The oldest pending transaction's final result as it will be written: the next
    /// `CommandId`, the re-keying of its provisional ids, what its dependents re-arrange
    /// ([`crate::dependents`]: planned once, reused when it is prepared again) and its outcome.
    fn prepare_front(&mut self) -> Result<Prepared, crate::error::ToolError> {
        let command = self.journal.next_command(self.last_command)?;
        let lost = || crate::error::ToolError::internal("Nothing is pending to commit.");
        let step = match self.pending.front().ok_or_else(lost)?.step.clone() {
            Some(step) => step,
            None => {
                let step = Arc::new(self.plan_dependents()?);
                if let Some(p) = self.pending.front_mut() {
                    p.step = Some(Arc::clone(&step));
                }
                step
            }
        };
        let (tx, remap) = self.pending.front().map(|p| (p.input.tx, Remap::new(&p.result.provisional, command))).ok_or_else(lost)?;
        let mut staged = if remap.is_empty() {
            self.pending.front().ok_or_else(lost)?.result.clone()
        } else {
            let base = self.committed.clone();
            let view = self.fresh_view()?;
            let watch = self.phase_watch();
            let p = self.pending.front().ok_or_else(lost)?;
            reapply(&p.input, &p.result, Some(&remap), base.as_ref(), &mut self.bk.generations, view, watch.as_ref())?
        };
        let mut dependents = None;
        if let Some(step) = step.as_ref() {
            if !step.patches.is_empty() {
                let view = self.fresh_view()?;
                let first = self.pending.front().and_then(|p| p.input.dependent_ids).map(|r| r.0);
                dependents = Some(extend(&mut staged, &step.patches, &remap, first, &mut self.bk.generations, view)?);
            }
            step.report_into(&mut staged.value);
            staged.notices.extend(step.notices.iter().cloned());
            staged.notices.extend(self.untold(step));
        }
        let value = outcome_value(&staged, tx, Some(command), TxState::Committed, self.journal.is_attached());
        Ok(Prepared { command, remap, staged, value, dependents })
    }

    /// What `step` says of the dependents that wait for a pack: what this session has not said yet, or what the edit asked for.
    pub(super) fn untold(&self, step: &crate::dependents::Step) -> Vec<Message> {
        step.waiting.iter().filter(|w| w.asked || !self.waiting_told.contains(&told_as(&w.message))).map(|w| w.message.clone()).collect()
    }

    /// The dependents' plan for the oldest pending transaction, on the committed map with its
    /// staged result laid on it: `None` when nothing is due. Never for an undo or a redo, nor for an edit that says it changes
    /// nothing drawn.
    fn plan_dependents(&mut self) -> Result<Option<crate::dependents::Step>, crate::error::ToolError> {
        let (Some(dependents), Some(p)) = (self.dependents.clone(), self.pending.front()) else { return Ok(None) };
        if p.result.still {
            return Ok(None);
        }
        let (Some(before), Some(after), None) = (self.committed.as_ref(), p.result.map.as_ref(), p.input.history.as_ref()) else { return Ok(None) };
        let ids = p.input.dependent_ids.map_or(IdBlock::NONE, |(next, end)| IdBlock { next, end });
        let cancel = fantasymapcraft_derive::CancelToken::new();
        let input = StepInput {
            before,
            after,
            primary: &p.result.patches,
            tool: p.input.spec.id,
            ids,
            limit: self.edit_limit,
            packs: &self.packs,
            cancel: &cancel,
            allowance: crate::dependents::WORK_ALLOWANCE,
        };
        // Counted with every provisional id at its widest, so the commit's re-keying, now or after
        // a rotation, never takes the group past what was charged.
        let widen = Remap::widest(&p.result.provisional);
        crate::dependents::run_widened(dependents.as_ref(), input, &mut self.bk.generations, Some(&widen))
    }

    /// Commits the oldest pending transaction if it is sealed or `Committing` (see
    /// [`Session::commit_next`]). A failure is queued, not returned.
    fn commit_front(&mut self) -> Step {
        if self.writes_apart() {
            return Step::Idle;
        }
        match self.enter_committing() {
            Ok(_) => {}
            Err(Halt::Idle | Halt::Lent) => return Step::Idle,
            Err(Halt::Failed) => return Step::Failed,
        }
        // Rotation, when due, comes before a commit, never between a commit and its outcome: a
        // checkpoint then holds only transactions whose outcomes were returned, so a recovery's
        // unconfirmed transactions are always among the groups it replays.
        let rotation = self.rotate_watched();
        let Some((p, prepared)) = self.take_prepared() else { return Step::Failed };
        // The group is written and synced before anything is published (invariant A).
        let delivered = self.delivered_watermark();
        match self.in_phase(Phase::Append, |s| s.journal.write(&p.input, p.invocation.as_ref(), &prepared, delivered, s.edit_limit)) {
            Ok(()) => Step::Committed(self.publish_commit(p, prepared, rotation)),
            Err(durable::Unwritten::Refused(e)) => {
                // Nothing was written and no `Seq` was consumed: it fails as a refusal does.
                self.fail_front(&p, e);
                Step::Failed
            }
            Err(durable::Unwritten::InDoubt(error)) => Step::InDoubt(self.leave_in_doubt(p, prepared, error)),
        }
    }

    /// Takes the front transaction, `Committing`, off the queue with what it writes. Records the
    /// journal took since it entered `Committing` moved the `Seq` its group gets: its command id
    /// (and the ids re-keyed by it) follow. `None` when it failed instead, its failure queued.
    fn take_prepared(&mut self) -> Option<(Pending, Prepared)> {
        let moved = match (self.journal.next_command(self.last_command), self.pending.front().and_then(|p| p.prepared.as_ref())) {
            (Ok(next), Some(prepared)) => next != prepared.command,
            _ => false,
        };
        let again = if moved { Some(self.prepare_front()) } else { None };
        let mut p = self.pending.pop_front()?;
        match (again, p.prepared.take()) {
            (Some(Ok(prepared)), _) => Some((p, prepared)),
            (None, Some(prepared)) => Some((p, *prepared)),
            (again, _) => {
                let lost = crate::error::ToolError::internal("A committing transaction lost what it writes.");
                self.fail_front(&p, again.and_then(Result::err).unwrap_or(lost));
                None
            }
        }
    }

    /// The front transaction `p`, taken off the queue, fails with `error`.
    fn fail_front(&mut self, p: &Pending, error: crate::error::ToolError) {
        self.fail(p, error);
        self.rebase_from(0, p.result.writes.clone(), None);
    }

    /// Puts the front transaction back `InDoubt`: its group was written, perhaps.
    pub(super) fn leave_in_doubt(&mut self, mut p: Pending, prepared: Prepared, error: crate::error::ToolError) -> Settled {
        let (tx, command) = (p.input.tx, prepared.command);
        self.measured = false;
        p.state = TxState::InDoubt;
        p.prepared = Some(Box::new(prepared));
        if let Some(k) = &p.invocation {
            self.ledger.pending(k, tx);
        }
        self.remember(tx, TxState::InDoubt, Some(error.clone()));
        self.pending.push_front(p);
        Settled::InDoubt { tx, command, error }
    }

    /// Brings the oldest pending transaction into `Committing` and submits its group behind what
    /// the writer was given, for a write apart ([`Session::take_write`]). `false`, its failure
    /// queued if it failed, when there is none to write.
    pub(super) fn submit_front(&mut self) -> bool {
        if self.enter_committing().is_err() {
            return false;
        }
        let Some((mut p, prepared)) = self.take_prepared() else { return false };
        let delivered = self.delivered_watermark();
        match self.journal.submit(&p.input, p.invocation.as_ref(), &prepared, delivered, self.edit_limit) {
            Ok(()) => {
                p.prepared = Some(Box::new(prepared));
                self.pending.push_front(p);
                true
            }
            Err(e) => {
                self.fail_front(&p, e);
                false
            }
        }
    }

    /// Publishes a transaction whose group is durable (or that has no journal): the committed map,
    /// its history step, the memory ledger's measurement, the invocation ledger. `first` is
    /// said first in its outcome.
    pub(super) fn publish_commit(&mut self, mut p: Pending, prepared: Prepared, first: Vec<Message>) -> Committed {
        let Prepared { command, remap, staged, value, dependents } = prepared;
        let tx = p.input.tx;
        // Claims on what it writes die; its own final becomes a claim if one was made (E4, S9).
        self.commit_claims(tx, &staged.writes, &remap);
        p.state = TxState::Committing;
        self.last_command = command.get();
        self.undelivered.insert(command.get(), tx);
        let before = std::mem::replace(&mut self.committed, staged.map.clone());
        if before.as_ref().map(|m| m.meta().id) != self.committed.as_ref().map(|m| m.meta().id) {
            self.bundle_size = None;
            self.waiting_told.clear();
        }
        // Said with this outcome, so not again with the next.
        if let Some(step) = p.step.as_deref().and_then(Option::as_ref) {
            step.waiting.iter().for_each(|w| remember(&mut self.waiting_told, told_as(&w.message)));
        }
        let full = if p.input.history.is_none() && p.input.spec.id != crate::tools::settle::SETTLE {
            at_budget(before.as_ref(), self.committed.as_ref(), &staged.patches)
        } else {
            Vec::new()
        };
        self.committed_view = staged.view;
        self.committed_revision = staged.view;
        // The land it painted: its look, now that the stroke's final has gone (#592).
        self.ask_warm_look(&p, &staged);
        self.writers.record(&staged.writes, command.get());
        self.work.commit_ladders(&staged.ladders, before.as_ref(), self.committed.as_ref(), &remap);
        let mut notices = first;
        notices.extend(staged.notices.iter().cloned());
        if !self.journal.is_attached() {
            notices.push(Message::new(NOT_SAVED));
        }
        let moved = p.input.history.as_ref().map(|m| Moved { direction: m.direction, of: m.of });
        match moved {
            Some(m) => {
                if !self.history.moved(m) {
                    notices.push(Message::new("The step this undid or redid had already been dropped from History."));
                }
            }
            None => self.record_step(&p, before, &staged, command),
        }
        // Whenever the commit differs from the result the later views were staged on: re-keyed
        // ids, or dependents re-arranged beside it (with no remap at all).
        if !remap.is_empty() || dependents.is_some() {
            let changed = if remap.is_empty() { dependents.unwrap_or_default() } else { staged.writes.clone() };
            self.rebase_from(0, changed, Some(&remap));
        }
        let follow_ons = self.settle_at_budget(&p, &full, &mut notices);
        // After the rebase, so the measurement sees the pending views as they now are.
        let report = self.in_phase(Phase::CommitMemory, Session::enforce_memory);
        notices.extend(report.notices());
        let outcome = Outcome { value, image: None, notices, status: p.input.spec.status };
        if let Some(k) = &p.invocation {
            self.ledger.committed(k, command, &outcome);
        }
        self.remember(tx, TxState::Committed, None);
        Committed { tx, command, patches: staged.patches, outcome, moved, follow_ons }
    }

    /// Admits the automatic settle of each land object in `full` (D22, P1b-T4: a commit, not an
    /// undo, a redo or a settle, took its stack to its budget): `painted.settle` of all but the
    /// latest 64, as the engine's own transaction behind every edit pending now, with the caller
    /// (and its request) of the commit `p` and no file authority. Each admission, or why there was none, is said in
    /// `notices`; the transactions admitted.
    fn settle_at_budget(&mut self, p: &Pending, full: &[ObjectId], notices: &mut Vec<Message>) -> Vec<TxId> {
        let mut out = Vec::new();
        for &id in full {
            let authority = p.input.authority.without_its_files();
            let cancel = fantasymapcraft_derive::CancelToken::new();
            let request = super::Request { authority: &authority, invocation: None, cancel: &cancel, progress: &fantasymapcraft_derive::NoProgress };
            let params = serde_json::json!({ "object": id.raw(), "keep_latest": fantasymapcraft_region::SETTLE_KEEP });
            let object = Arg::Literal(id.raw().to_string());
            match self.admit(&crate::tools::settle::SPEC, params, None, None, request) {
                Ok(admitted) => {
                    out.push(admitted.tx);
                    notices.push(Message::new(AUTOMATIC_SETTLE).with("object", object).with("tx", Arg::Literal(admitted.tx.get().to_string())));
                }
                Err(e) => notices.push(Message::new(AUTOMATIC_SETTLE_REFUSED).with("object", object).with("reason", Arg::Text(e.message().english()))),
            }
        }
        out
    }

    /// Commits ready transactions, allowing the oldest stored result inline only after
    /// a bulk pick failed to reserve it after eviction and pin/preview yields. No pen,
    /// batch on either lane, or final may be out. Hosts must first apply the current
    /// stored-result surface allowance and report surfaces; a changed report requires
    /// another failed pick. Evaluation and commit checks can still refuse actual work.
    pub fn commit_ready_with_fallback(&mut self) -> Vec<Settled> {
        if let Some(tx) = self.pending.front().filter(|p| p.state == TxState::Sealed && p.result.awaiting.is_some()).map(|p| p.input.tx)
            && !self.pending.iter().any(|p| p.state == TxState::Open)
            && self.fallback_idle(tx)
            && self.pending.front().is_some_and(|p| self.pending.blocked == Some((tx, p.revision)))
        {
            self.begin_commit();
        }
        self.commit_ready()
    }

    /// Commits in admission order what is ready, without computing anything: every failure not
    /// yet reported, then each sealed transaction whose stored result is in, stopping at the first
    /// one still waiting for the scheduler ([`Session::work`]) or still open. Hosts that allow an
    /// unreservable result to block one frame call [`Session::commit_ready_with_fallback`];
    /// [`Session::settle`] commits everything, computing what it must.
    pub fn commit_ready(&mut self) -> Vec<Settled> {
        self.in_phase(Phase::Commit, Session::commit_what_is_ready)
    }

    fn commit_what_is_ready(&mut self) -> Vec<Settled> {
        let mut out = Vec::new();
        loop {
            if let Some(f) = self.failures.pop_front() {
                out.push(f);
                continue;
            }
            if self.pending.front().is_some_and(|p| p.result.awaiting.is_some()) {
                break;
            }
            match self.commit_front() {
                Step::Committed(c) => out.push(Settled::Committed(c)),
                Step::Failed => {}
                Step::InDoubt(s) => {
                    out.push(s);
                    break;
                }
                Step::Idle => break,
            }
        }
        self.deliver(&out);
        out
    }

    /// Commits every pending transaction, in admission order, and reports every failure not yet
    /// reported. It stops before one whose stored result is a batch's work out on a lane (#328 PR
    /// 3a): what is behind it stays pending until that batch is finished and `settle` is called
    /// again. A host that runs lanes finishes its batches before it settles (the editor waits for
    /// them at save and close).
    pub fn settle(&mut self) -> Vec<Settled> {
        let settled: Vec<Settled> = std::iter::from_fn(|| self.next_settlement()).collect();
        self.deliver(&settled);
        settled
    }

    /// Records that these settlements are being returned to a caller: their commits are delivered
    /// (the journal learns it with its next write, never before the return).
    pub(crate) fn deliver(&mut self, settled: &[Settled]) {
        for s in settled {
            if let Settled::Committed(c) = s {
                self.undelivered.remove(&c.command.get());
            }
        }
    }

    /// Every command at or below this has had its outcome returned to a caller.
    pub(crate) fn delivered_watermark(&self) -> u64 {
        self.undelivered.keys().next().map_or(self.last_command, |c| c.saturating_sub(1))
    }
}

#[cfg(test)]
mod tests {
    /// However many drawings a map comes to want, what was told of them stays a short list: the last ones, each once.
    #[test]
    fn what_was_told_stays_bounded_and_keeps_the_last() {
        let one = |k: usize| super::told_as(&fantasymapcraft_base::Message::new("{k}").with("k", k as i64));
        let mut told = std::collections::VecDeque::new();
        let most = super::super::MAX_WAITING_TOLD;
        for k in (0..3 * most).flat_map(|k| [k, k]) {
            super::remember(&mut told, one(k));
            assert!(told.len() <= most);
        }
        assert!(told.len() == most && told.contains(&one(3 * most - 1)) && !told.contains(&one(0)));
    }
}
