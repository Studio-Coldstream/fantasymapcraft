//! A deep edit as a scheduled job (P1b-T3; D66, plan §4 row 13): `stroke.delete`,
//! `stroke.restyle` and `stroke.reshape` stage what they read and wait, `Sealed`, for the
//! scheduler (or their commit) to replay the stack ([`super::edit_entry`]), as a sealed stroke waits
//! for its stored result; `painted.settle` waits the same way for its fold ([`super::settle_stack`],
//! P1b-T4).
//!
//! **Progress and Cancel.** Each waiting edit has an [`EditProgress`]: the replay's steps done of
//! those to do, written by the worker as it goes and readable from any thread
//! ([`crate::Session::edit_progress`]), and a cancel a host can set while the job runs. A cancelled
//! edit is withdrawn when its result comes back, never failed; `Session::withdraw` cancels the
//! running replay too.
//!
//! **Its reservation** (#271b) is first the session's estimate (`hold::deep`, `hold::settle`), which runs at its
//! commit even past the room (T3's rule, kept). A replay refused past it is not refused to the
//! caller: the edit is staged again, once ([`DeepAwaiting::restaged`]), its reservation the
//! estimate with its allowance for the refused body's union or step's boolean replaced by what
//! that part really needed, never less than the estimate. A worker admits it against the room as
//! any job; its commit runs it only within the session's budget less what the committed document
//! holds (`Session::committed_room`, a function of the document and the configuration, so the
//! outcome does not depend on workers or timing), and otherwise refuses it with its real need
//! ([`REPLAY_PAST_ROOM`]). A replay past the raised reservation (a later, larger part: rare) is
//! refused with its real need ([`super::REPLAY_PAST_RESERVATION`]).
//!
//! **What it reads.** The object as the edit read it ([`DeepAwaiting::before`]), the session's
//! prefix checkpoints of it at that time (a copy, sharing their outlines), the packs and the
//! map's limits: a pure function of them, so any worker gives the same.
//!
//! **The kept cell index** (D146 PR 4). A deep edit of an entry is handed the cell index the
//! scheduler keeps for its object, as a sealed stroke is (P1b-M1c): its replay carries it to its
//! start instead of building one, and carries it on to the outline it publishes. Its reservation is
//! then [`DeepAwaiting::with_index`]'s, the index's own bytes in place of the estimate for one
//! built. Admission reserves the job beside that index and takes it in the same step, so the job
//! never runs without the index it was reserved less (review of PR 4, P3-3). The index comes back
//! with the result, and the scheduler keeps it again only when that result is staged and the index
//! describes the very outline it stages; or, for an edit cancelled before its replay started, when
//! the index, carried to the outline the edit read, describes the object's stored outline. A
//! refused or restaged edit, one cancelled during its replay, or one whose result is dropped (a
//! rebase, packs reloaded since) drops it. It is the same result with or without it (`region`'s
//! invariant 6).
//!
//! **An index the replay built** (#341). Handed none (none is kept for the object, or the edit was
//! admitted without it), the replay builds one of its start, and hands it back too where `region`
//! can hold it through the final sharing within the reservation; it is kept again as above, and
//! only where no index is kept, or the one kept is the object's: never in place of the index of
//! another object, the one being painted. So session (g) and a loaded coast, whose strokes keep no
//! index, have one from their first deep edit on. The reservation does not change: the index is
//! kept only where it fits.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use fantasymapcraft_base::{Limits, Mu, ObjectId};
use fantasymapcraft_brush_model::BrushRef;
use fantasymapcraft_brush_model::outline::OutlineCells;
use fantasymapcraft_derive::{Budget, CancelToken, Progress, Work};
use fantasymapcraft_doc::Object;
use fantasymapcraft_pack::{Pack, PackKey};
use fantasymapcraft_region::Checkpoints;

use super::edit::{EditRefusal, EntryContext, EntryEdit, EntryEdited, brush_recipe, edit_entry_within};
use super::settle::{SettleReport, settle_stack_within};
use super::{painted_of, same_target};
use crate::error::ToolError;

/// How far a waiting deep edit's replay is, and its Cancel (see the [module](self) docs). Shared
/// between the session, the worker that runs it and any host thread.
#[derive(Debug, Default)]
pub struct EditProgress {
    done: AtomicU64,
    total: AtomicU64,
    /// The cancel token of the call that admitted the edit, kept through every staging after: the
    /// replay's meter checks it at every step, and [`EditProgress::cancel`] sets it (review of T3).
    cancel: CancelToken,
}

impl EditProgress {
    /// Progress for an edit admitted by a call with cancel token `caller`: cancelling either
    /// cancels the replay.
    pub(crate) fn linked(caller: CancelToken) -> EditProgress {
        EditProgress { cancel: caller, ..EditProgress::default() }
    }

    /// The replay's steps done and the steps it has to do; `(0, 0)` before it starts.
    pub fn get(&self) -> (u64, u64) {
        (self.done.load(Ordering::Relaxed), self.total.load(Ordering::Relaxed))
    }

    /// Asks the replay to stop at its next step: the edit is then withdrawn, and changes nothing.
    pub fn cancel(&self) {
        self.cancel.cancel();
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancel.is_cancelled()
    }
}

impl Progress for EditProgress {
    fn report(&self, done: u64, total: u64) {
        self.total.store(total, Ordering::Relaxed);
        self.done.store(done, Ordering::Relaxed);
    }
}

/// What a deep job does to its object's stack.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum DeepJob {
    /// The entry at `index` edited (P1b-T3).
    Entry { index: usize, edit: EntryEdit },
    /// The oldest `len` entries settled into the base (P1b-T4; `region::settle` may settle fewer).
    Settle { len: usize },
}

/// A deep edit waiting for its replay: everything the replay reads (see the [module](self) docs).
#[derive(Clone, Debug)]
pub(crate) struct DeepAwaiting {
    pub object: ObjectId,
    /// The object as the edit read it.
    pub before: Arc<Object>,
    /// What is done to its stack.
    pub job: DeepJob,
    /// The session's prefix checkpoints of the object when it was staged.
    pub checkpoints: Checkpoints,
    pub packs: Vec<Arc<Pack>>,
    /// The packs the map pinned as the edit read it (`derive::pinned_packs`): its brushes are
    /// resolved among `packs` beside them (`pack::resolve_brush`).
    pub pinned: Vec<PackKey>,
    pub limits: Limits,
    pub min_feature: Mu,
    pub progress: Arc<EditProgress>,
    /// The most its replay may hold as it goes: its reservation (`hold::deep`'s estimate, or
    /// raised once, [`DeepAwaiting::restaged`]).
    pub max_bytes: u64,
    /// The part of it for one body union's or step's bound ([`EntryContext::bounds`]).
    pub bounds: u64,
    /// Whether it was staged again with the need a replay met past its estimate (at most once).
    pub restaged: bool,
    /// When staged again: what the replay really needed when it was refused (the bytes it held and
    /// the refused part's need), the figure a refusal past the room states.
    pub needed: u64,
    /// Its first reservation, the estimate.
    pub estimated: u64,
    /// Its reservation's terms for a replay handed the scheduler's kept index of the object (D146
    /// PR 4, [`DeepAwaiting::with_index`]); `None` when it takes none.
    pub handed: Option<crate::session::schedule::WithIndex>,
}

/// What a deep edit says when the need its replay met does not fit the session's room.
pub const REPLAY_PAST_ROOM: &str = "This edit needs more working memory than this session's budget leaves it ({needed} bytes, {room} at most); nothing was changed. Split the edit or settle the stack.";

pub(crate) fn past_room(needed: u64, room: u64) -> ToolError {
    ToolError::Failed(
        fantasymapcraft_base::Message::new(REPLAY_PAST_ROOM)
            .with("needed", fantasymapcraft_base::Arg::Literal(needed.to_string()))
            .with("room", fantasymapcraft_base::Arg::Literal(room.to_string())),
    )
}

/// A deep edit's replay: done, or past its estimate and to be staged again with this reservation.
#[derive(Clone, Debug)]
pub(crate) enum DeepOutcome {
    Done(Box<DeepDone>),
    Restage { max_bytes: u64, bounds: u64, needed: u64 },
}

/// A deep edit's replay, done: what it read and what it gave.
#[derive(Clone, Debug)]
pub(crate) struct DeepDone {
    pub before: Arc<Object>,
    pub job: DeepJob,
    /// The stack it gives (for a settle: `changed` empty, the fold's work and peak).
    pub edited: EntryEdited,
    /// For a settle: how many entries were settled and why fewer than asked.
    pub settled: Option<SettleReport>,
    /// The checkpoints brought up to the edited stack, kept by the session at commit.
    pub checkpoints: Checkpoints,
    /// What its replay was reserved.
    pub max_bytes: u64,
    /// Whether it was staged again past its estimate first.
    pub restaged: bool,
    /// Its first reservation, the estimate.
    pub estimated: u64,
    /// What its bodies were made with (its keys say so too): the packs, the map's limits and
    /// smallest feature as the edit read them, and the packs the map pinned.
    pub packs: Vec<Arc<Pack>>,
    pub pinned: Vec<PackKey>,
    pub limits: Limits,
    pub min_feature: Mu,
}

impl DeepDone {
    /// Whether this result holds for `job` on `object` as it stands, its bodies made with `packs`
    /// (the very ones, by allocation) beside the map's `pinned` packs, `limits` and `min_feature`:
    /// a result made with packs reloaded or pinned otherwise since is computed again, never
    /// published under packs it was not made with (review of D146 PR 3, P1).
    pub(crate) fn holds_for(&self, object: &Arc<Object>, job: &DeepJob, (packs, pinned): (&[Arc<Pack>], &[PackKey]), limits: &Limits, min_feature: Mu) -> bool {
        self.job == *job
            && same_target(Some(&self.before), Some(object))
            && self.packs.len() == packs.len()
            && self.packs.iter().zip(packs).all(|(a, b)| Arc::ptr_eq(a, b))
            && self.pinned == pinned
            && self.limits == *limits
            && self.min_feature == min_feature
    }
}

impl DeepAwaiting {
    /// Whether a result computed from `read` holds for this: the same object as it read it, the
    /// same entry and edit.
    pub(crate) fn same_reads(&self, read: &DeepAwaiting) -> bool {
        self.object == read.object && self.job == read.job && same_target(Some(&self.before), Some(&read.before))
    }

    /// Its reservation when handed a cell index of `index` bytes (see the [module](self) docs):
    /// `None` when it takes none (a settle, or an edit staged again past its estimate).
    pub(crate) fn with_index(&self, index: u64) -> Option<u64> {
        match (&self.job, self.handed) {
            (DeepJob::Entry { .. }, Some(terms)) if !self.restaged => Some(terms.bytes(index)),
            _ => None,
        }
    }

    /// Whether it takes the index kept for its object ([`DeepAwaiting::with_index`]).
    pub(crate) fn takes_index(&self) -> bool {
        self.with_index(0).is_some()
    }

    /// Whether `result`, this edit's replay's, was stopped by its batch's cancel `stop` and not by
    /// the edit's own Cancel: then nothing of it holds, and the edit is due again.
    pub(crate) fn stopped_by(&self, result: &Result<super::Evaluation, ToolError>, stop: bool) -> bool {
        stop && matches!(result, Err(ToolError::Cancelled)) && !self.progress.is_cancelled()
    }

    /// The replay: a pure function of what this holds. Its steps are charged to the meter
    /// before each is applied, reported to [`EditProgress`], and stop at its cancel.
    ///
    /// `cells`, the cell index the scheduler keeps for the object, or `None`: used if this takes
    /// one ([`DeepAwaiting::with_index`], its reservation then that), and on success left
    /// describing the stack it gives (`None` if the replay could not keep it). Without one used,
    /// on success it is the index the replay built, where `region` could hold it through the final
    /// sharing within the reservation (#341), or `None`. A cancellation before the replay starts
    /// leaves the index used carried to the outline the edit read, which it never edited (review of
    /// PR 4, P3-5): the scheduler keeps it again if that is still the stored outline. Dropped on any
    /// refusal, on a cancellation once the replay has started, on a restage, and when this takes
    /// none (before the replay).
    ///
    /// `stop` is the engine batch's own cancel (#328 PR 3a, contract point 5): it stops the replay
    /// at its next step as the edit's Cancel does, with [`ToolError::Cancelled`], but it is not the
    /// edit's: the scheduler hands such a stopped edit back to be picked again
    /// ([`DeepAwaiting::stopped_by`] tells the two apart), never withdrawn or failed.
    pub(crate) fn evaluate(&self, cells: &mut Option<OutlineCells>, stop: &CancelToken) -> Result<DeepOutcome, ToolError> {
        let mut handed = cells.take();
        let max_bytes = match handed.as_ref().and_then(|c| self.with_index(c.heap_bytes())) {
            Some(m) => m,
            None => {
                handed = None;
                self.max_bytes
            }
        };
        let painted = painted_of(&self.before).ok_or(ToolError::internal("A deep edit read an object that is not painted."))?;
        let (packs, pinned) = (&self.packs, &self.pinned);
        let recipes = |b: &BrushRef| brush_recipe(packs, pinned, b);
        let cx = EntryContext { recipes: &recipes, min_feature: self.min_feature, limits: self.limits, max_bytes, bounds: self.bounds };
        if self.progress.is_cancelled() || stop.is_cancelled() {
            *cells = handed.and_then(|mut c| {
                c.carry(&painted.outline).ok()?;
                (!c.is_spoiled()).then_some(c)
            });
            return Err(ToolError::Cancelled);
        }
        let mut checkpoints = self.checkpoints.clone();
        // A step is one stack operation; a stack holds at most 4096.
        let budget = Budget::new(1 << 16).map_err(|e| ToolError::from_explain(&e))?;
        let mut work = Work::new(budget, &self.progress.cancel, &*self.progress).or_cancelled_by(stop);
        let done = match &self.job {
            DeepJob::Entry { index, edit } => {
                edit_entry_within(painted, *index, edit.clone(), &cx, &mut checkpoints, &mut work, &mut handed).map(|e| (e, None))
            }
            DeepJob::Settle { len } => settle_stack_within(painted, *len, &cx, &mut checkpoints, &mut work).map(|s| (s.edited, Some(s.report))),
        };
        let (edited, settled) = match done {
            Ok(done) => done,
            // Past the estimate, the first time: staged again, the estimate's allowance for the
            // refused part replaced by what it needed (released before the next part, so the rest
            // fits beside it as before), never less than the estimate or the need.
            Err(EditRefusal::PastReservation { needed, op, .. }) if !self.restaged && !self.progress.is_cancelled() && !stop.is_cancelled() => {
                let max_bytes = max_bytes.saturating_sub(self.bounds).saturating_add(op).max(max_bytes).max(needed);
                return Ok(DeepOutcome::Restage { max_bytes, bounds: self.bounds.max(op), needed });
            }
            Err(e) => return Err(e.into_tool()),
        };
        // Cancelled after its last step (or with none to take): never given back as a success.
        if self.progress.is_cancelled() || stop.is_cancelled() {
            return Err(ToolError::Cancelled);
        }
        // The index comes back describing the stack given.
        *cells = handed.filter(|c| Arc::ptr_eq(c.outline().shared_index(), edited.painted.outline.shared_index()));
        Ok(DeepOutcome::Done(Box::new(DeepDone {
            before: Arc::clone(&self.before),
            job: self.job.clone(),
            edited,
            settled,
            checkpoints,
            max_bytes,
            restaged: self.restaged,
            estimated: self.estimated,
            packs: self.packs.clone(),
            pinned: self.pinned.clone(),
            limits: self.limits,
            min_feature: self.min_feature,
        })))
    }
}
