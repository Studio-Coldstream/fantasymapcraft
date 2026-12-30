//! Writes apart from the frame (#328 3c-2b): the journal's disk wait on a host's thread.
//!
//! Everything the journal takes beside commits is a [`Owed`]: a seal, a tombstone, a save's mark,
//! a restored stroke's new ids. [`Journal::put`] is the only place where the two modes part:
//!
//! - **inline** (the default, every host that asks for nothing): the request is written and synced
//!   where it is made, and a commit where it settles;
//! - **apart** ([`Session::set_writes_apart`]): the request joins a list. [`Session::take_write`]
//!   submits what waits, in order, and one commit behind it, and hands the write out; the host runs
//!   it on a thread ([`DiskWrite::run`]) and gives the result back ([`Session::finish_write`]),
//!   which alone acknowledges, publishes the commit and reports it. Nothing else commits.
//!
//! **One write at a time**: it owns the journal's open file. While it is out its commit is the oldest
//! pending edit, `Committing`, and nothing changes or undoes it ([`ToolError::StillSaving`]).
//!
//! **Order.** A request's place in the list is its place in the file. A restored stroke's new ids
//! must come before everything that uses them, so nothing passes them: should they ever be refused,
//! all behind them waits. What a failed write leaves in doubt is decided by the restart
//! ([`Journal::restart`]): what is not in the file goes back to the front of the list, in order,
//! but a seal, whose stroke commits without it, as after a seal refused inline.
//!
//! **After a restart that failed** writes are halted: nothing is taken, nothing fails, what waits
//! keeps waiting, and edits are refused until [`Session::resolve`] succeeds; so is a close while an
//! edit's stored result is missing, which a close never computes on the frame (3c-2c).
//!
//! **A stored result too large for the room** is the host's to run on the bulk lane
//! ([`Session::take_front_result`], 3c-2c): nothing here computes one.
//!
//! **The backlog** of seals not decided yet (waiting, being written, in doubt) is at most
//! [`MAX_BACKLOG`]: a stroke is drawn only with room for the longest one, so its seal always fits.
//! The session's memory budget is never asked: the ledger counts what the backlog holds, and looks
//! and history give way to it.

use std::collections::VecDeque;
use std::sync::Arc;

use fantasymapcraft_base::io::LockGuard;
use fantasymapcraft_base::{Arg, Message};
use fantasymapcraft_format::patch::{MAX_RECOVERY_SAMPLES, max_envelope_bytes};
use fantasymapcraft_journal as journal;
use fantasymapcraft_journal::ledger::INPUT_COST;
use fantasymapcraft_journal::{Group, GroupSpan, JournalError, Kind, Resolved, Seq};

use super::super::{Phase, Session, Settled, TxState};
use super::strokes::{Ending, flush_endings};
use super::{Journal, NEEDS_WITHIN, REKEYED, SAVED, app_kind, journal_detail, not_saved};
use crate::error::ToolError;

/// The most bytes of seals not decided yet, as the journal counts them.
pub const MAX_BACKLOG: u64 = 64_000_000;
/// What the longest stroke's seal counts for: what drawing one needs of the backlog's room.
pub const STROKE_RESERVE: u64 = seal_cost(MAX_RECOVERY_SAMPLES);

const _: () = assert!(STROKE_RESERVE <= MAX_BACKLOG, "with nothing waiting, a stroke can always be drawn");

/// At most what the seal of a stroke of `samples` samples counts for.
pub(crate) const fn seal_cost(samples: usize) -> u64 {
    max_envelope_bytes(samples) as u64 + INPUT_COST as u64
}

/// Something beside a commit that the journal must hold.
pub(super) enum Owed {
    /// A stroke's recovery envelope. Its bytes go to the journal as it is submitted; a lost one is
    /// not written again. `needs`: the record that goes before it, where an older program must not go on from it ([`super::NEEDS`]).
    Seal { tx: journal::TxId, key: Option<journal::InvocationKey>, input: Vec<u8>, cost: u64, needs: Option<Kind> },
    /// The tombstone of a stroke withdrawn, failed or discarded.
    Ending(Ending),
    /// A restored stroke's new ids ([`super::Rekeys`]).
    Rekeyed(Kind, Vec<u8>),
    /// The mark of a save of everything up to this watermark.
    Saved(Kind, u64),
}

impl Owed {
    pub(super) fn seal(tx: journal::TxId, key: Option<journal::InvocationKey>, input: Vec<u8>, needs: Option<Kind>) -> Owed {
        let cost = u64::try_from(input.len().saturating_add(INPUT_COST)).unwrap_or(u64::MAX);
        Owed::Seal { tx, key, input, cost, needs }
    }

    pub(super) fn rekeyed(record: Vec<u8>) -> Result<Owed, ToolError> {
        Ok(Owed::Rekeyed(app_kind(REKEYED)?, record))
    }

    pub(super) fn saved(watermark: u64) -> Result<Owed, ToolError> {
        Ok(Owed::Saved(app_kind(SAVED)?, watermark))
    }

    fn ending(&self) -> Option<&Ending> {
        if let Owed::Ending(e) = self { Some(e) } else { None }
    }

    fn seal_bytes(&self) -> u64 {
        if let Owed::Seal { cost, .. } = self { *cost } else { 0 }
    }
}

/// A journal's writes apart from the frame; as [`Default`] gives it, the mode is off.
#[derive(Default)]
pub(super) struct Apart {
    on: bool,
    /// What waits to be written, in order, without numbers.
    list: VecDeque<Owed>,
    out: Option<Out>,
    /// What went along with a write that failed, with the number each was given: in doubt until a
    /// restart.
    unsure: Vec<(Seq, Owed)>,
    /// Why writes are halted, after a restart that failed (see the [module](self)).
    halted: Option<ToolError>,
    /// What to say with the next write taken.
    notices: Vec<Message>,
    /// A close runs inline for this session ([`Session::closing_inline`]): still, no stored result
    /// is computed on the frame.
    closing: bool,
    /// Makes [`Journal::submit`] refuse these requests for good: no input does it to new ids.
    #[cfg(test)]
    pub(super) refuses: Option<fn(&Owed) -> bool>,
    /// Another cap than [`MAX_BACKLOG`].
    #[cfg(test)]
    pub(super) cap: Option<u64>,
}

/// What went with the write that is out.
struct Out {
    sent: Vec<(Seq, Owed)>,
    /// Whether the oldest pending edit did, with what its outcome says first (the rotation's).
    commit: Option<Vec<Message>>,
}

impl Apart {
    pub(super) fn is_on(&self) -> bool {
        self.on
    }

    pub(super) fn halted(&self) -> Option<&ToolError> {
        self.halted.as_ref()
    }

    /// Every request not known to be written: in doubt, being written, waiting.
    fn undecided(&self) -> impl Iterator<Item = &Owed> {
        let numbered = self.unsure.iter().chain(self.out.iter().flat_map(|o| &o.sent));
        numbered.map(|(_, r)| r).chain(&self.list)
    }

    /// The tombstones waiting or being written.
    fn waiting_endings(&self) -> impl Iterator<Item = &Ending> {
        self.out.iter().flat_map(|o| &o.sent).map(|(_, r)| r).chain(&self.list).filter_map(Owed::ending)
    }

    /// Takes the waiting seal of `tx` off the list: whether it was there, and so never reached the
    /// journal.
    pub(super) fn unseal(&mut self, tx: journal::TxId) -> bool {
        let at = self.list.iter().position(|r| matches!(r, Owed::Seal { tx: t, .. } if *t == tx));
        at.and_then(|i| self.list.remove(i)).is_some()
    }

    /// What the seals not decided yet count for, at most [`MAX_BACKLOG`].
    pub(super) fn held(&self) -> u64 {
        self.undecided().fold(0, |sum, r| sum.saturating_add(r.seal_bytes()))
    }

    /// The room left for seals.
    fn room(&self) -> u64 {
        let cap = MAX_BACKLOG;
        #[cfg(test)]
        let cap = self.cap.unwrap_or(cap);
        cap.saturating_sub(self.held())
    }

    /// The bytes of seals kept in memory: twice while written (the record and the writer's copy).
    pub(super) fn bytes(&self) -> u64 {
        let sent = self.out.iter().flat_map(|o| &o.sent).map(|(_, r)| r);
        self.undecided().chain(sent).fold(0, |sum, r| sum.saturating_add(r.seal_bytes()))
    }
}

impl Journal {
    /// Makes `request`: written and synced now, or, with writes apart, put on the list. One mark
    /// waits at most, the newest: [`Session::mark_saved`] makes none older than the last.
    pub(super) fn put(&mut self, mut request: Owed, delivered: u64) -> Result<(), JournalError> {
        if !self.apart.on {
            return self.submit(&mut request, delivered).and_then(|_| self.writer.commit()).map(drop);
        }
        if matches!(request, Owed::Saved(..)) {
            self.apart.list.retain(|r| !matches!(r, Owed::Saved(..)));
        }
        self.apart.list.push_back(request);
        Ok(())
    }

    /// Queues `request` in the writer for its next commit.
    fn submit(&mut self, request: &mut Owed, delivered: u64) -> Result<GroupSpan, JournalError> {
        #[cfg(test)]
        if self.apart.refuses.is_some_and(|refuses| refuses(request)) {
            return Err(JournalError::Exhausted);
        }
        match request {
            Owed::Seal { tx, key, input, needs, .. } => {
                if let Some(kind) = needs {
                    self.writer.submit(Group::new(None).record(*kind, vec![NEEDS_WITHIN]))?;
                }
                self.writer.seal(*tx, key.take(), std::mem::take(input))
            }
            Owed::Ending(e) => match &e.reason {
                None => self.writer.withdraw(e.tx),
                Some(reason) => self.writer.fail(e.tx, reason.clone()),
            },
            Owed::Rekeyed(kind, record) => self.writer.submit(Group::new(None).record(*kind, record.clone())),
            Owed::Saved(kind, watermark) => self.writer.submit(Group::new(None).record(*kind, [watermark.to_le_bytes(), delivered.to_le_bytes()].concat())),
        }
    }

    /// The tombstones the disk refused: owed, or written and in doubt.
    pub(super) fn refused_endings(&self) -> impl Iterator<Item = &Ending> {
        self.endings.iter().chain(self.apart.unsure.iter().filter_map(|(_, r)| r.ending()))
    }

    /// Every tombstone not durable yet, refused or only waiting.
    pub(super) fn undurable_endings(&self) -> impl Iterator<Item = &Ending> {
        self.refused_endings().chain(self.apart.waiting_endings())
    }

    /// Restarts the writer ([`journal::Writer::restart`]) and settles what a failed write left in
    /// doubt beside its commit: what the file does not hold waits again, before everything else.
    pub(super) fn restart(&mut self) -> Result<Resolved, JournalError> {
        let resolved = self.writer.restart()?;
        self.apart.halted = None;
        for (seq, request) in std::mem::take(&mut self.apart.unsure).into_iter().rev() {
            if resolved.committed.iter().any(|g| g.first == seq) {
                continue;
            }
            match request {
                Owed::Seal { tx, .. } => {
                    // Said only of a stroke that is still to be saved.
                    if self.sealing.contains(&tx) {
                        self.apart.notices.push(not_kept("the disk reported an error while it was written"));
                    }
                }
                // While a close writes inline, a tombstone is owed as it is there.
                Owed::Ending(e) if !self.apart.on => self.endings.insert(0, e),
                request => self.apart.list.push_front(request),
            }
        }
        if self.apart.on {
            // Those the journal refused are tried again.
            self.apart.list.extend(std::mem::take(&mut self.endings).into_iter().map(Owed::Ending));
        }
        Ok(resolved)
    }

    /// Nothing more is written until [`Session::resolve`]; what the person is told.
    fn halt(&mut self, why: &JournalError) -> Message {
        self.apart.halted = Some(not_saved(why));
        edits_refused(why)
    }
}

/// What a stroke says whose envelope could not be journalled.
pub(super) fn not_kept(why: &str) -> Message {
    Message::new("This stroke is not kept for recovery until it is saved: {reason}").with("reason", Arg::Literal(crate::error::echo(why)))
}

/// What a writer that could not be restarted says.
pub(super) fn edits_refused(why: &JournalError) -> Message {
    Message::new("Not saved: the disk reported an error ({reason}). Edits are refused until it is resolved.").with("reason", Arg::Literal(journal_detail(why)))
}

/// What [`Session::take_write`] may take.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TakeWrite {
    /// What waits beside commits: seals, tombstones, marks, new ids.
    Requests,
    /// That, and behind it the oldest pending edit, if it is sealed and its stored result is in.
    Ready,
}

/// What [`Session::take_write`] gave.
#[must_use = "the write must be run and given back (`Session::finish_write`)"]
#[derive(Default)]
pub struct Taken {
    /// The write to run on a thread; `None` with nothing to write, while one is out, while an edit
    /// is in doubt and while writes are halted.
    pub write: Option<DiskWrite>,
    /// What to tell the person of requests made earlier (a refused seal, a restart that failed).
    pub notices: Vec<Message>,
}

/// A journal write taken out of a session, to run on any thread. Dropped without being finished,
/// it is lost ([`Session::write_lost`]). It holds the recovery folder's lock with the session, so a
/// folder stays locked until nothing can write to it any more.
#[must_use = "run it and give what it returns to `Session::finish_write`"]
pub struct DiskWrite {
    // The file before the lock: fields drop in this order.
    write: journal::JournalWrite,
    lock: Arc<dyn LockGuard>,
}

/// A [`DiskWrite`] that has ended, with what the disk said.
#[must_use = "nothing of it is saved until `Session::finish_write` has it"]
pub struct DiskDone {
    done: journal::WriteDone,
    _lock: Arc<dyn LockGuard>,
}

/// Both cross to a host's thread and back.
const fn crosses<T: Send + 'static>() {}
const _: () = (crosses::<DiskWrite>(), crosses::<DiskDone>()).0;

impl DiskWrite {
    /// Writes and syncs: what takes the disk's time.
    pub fn run(self) -> DiskDone {
        let DiskWrite { write, lock } = self;
        DiskDone { done: write.run(), _lock: lock }
    }
}

impl Session {
    /// Turns writes apart from the frame on or off (see the [module](self)); off in every new
    /// session, and while a map has no recovery folder there is nothing to turn on. Off is refused
    /// with [`ToolError::StillSaving`] while anything waits, is being written or is in doubt.
    pub fn set_writes_apart(&mut self, on: bool) -> Result<(), ToolError> {
        let Some(j) = self.journal.0.as_mut() else { return Ok(()) };
        if on && !j.apart.on {
            j.apart.on = true;
            // What the disk refused earlier waits its turn like the rest.
            j.apart.list.extend(std::mem::take(&mut j.endings).into_iter().map(Owed::Ending));
        } else if !on && j.apart.on {
            if j.apart.out.is_some() || j.apart.halted.is_some() || j.apart.undecided().next().is_some() {
                return Err(ToolError::StillSaving);
            }
            j.apart.on = false;
        }
        Ok(())
    }

    /// Whether this session's journal writes are the host's to run ([`Session::set_writes_apart`]).
    pub fn writes_apart(&self) -> bool {
        self.journal.0.as_ref().is_some_and(|j| j.apart.on)
    }

    /// Whether a write is out: taken, and neither finished nor lost.
    pub fn write_out(&self) -> bool {
        self.journal.0.as_ref().is_some_and(|j| j.apart.out.is_some())
    }

    /// Takes the next journal write, with writes apart: what waits, in order, and with
    /// [`TakeWrite::Ready`] the commit of the oldest pending edit behind it. Touches the disk only
    /// for a rotation that is due before a commit, and to restart a writer a failure fenced. An edit
    /// that cannot be prepared fails as in [`Session::commit_next`], its failure queued.
    pub fn take_write(&mut self, what: TakeWrite) -> Taken {
        self.in_phase(Phase::Commit, |s| s.take_next(what))
    }

    fn take_next(&mut self, what: TakeWrite) -> Taken {
        let front = self.pending.front();
        let in_doubt = front.is_some_and(|p| p.state == TxState::InDoubt);
        let ready = front.is_some_and(|p| matches!(p.state, TxState::Sealed | TxState::Committing) && p.result.awaiting.is_none());
        let ready = ready && what == TakeWrite::Ready;
        let Some(j) = self.journal.0.as_mut().filter(|j| j.apart.on && j.apart.out.is_none() && j.apart.halted.is_none() && !in_doubt) else {
            return Taken::default();
        };
        // 1. A fence with no edit in doubt is lifted once; if that fails, nothing goes on.
        let refused = if j.writer.fenced().is_some() { j.restart().err().map(|e| j.halt(&e)) } else { None };
        let mut notices = std::mem::take(&mut j.apart.notices);
        if let Some(why) = refused {
            notices.push(why);
            return Taken { write: None, notices };
        }
        // 2. A rotation due comes before a commit's group, and before its number is chosen.
        let mut first = if ready { self.rotate_watched() } else { Vec::new() };
        let delivered = self.delivered_watermark();
        let Some(j) = self.journal.0.as_mut() else { return Taken { write: None, notices } };
        if let Some(e) = j.writer.fenced().cloned() {
            // The rotation failed, and so did its restart, which said so.
            j.apart.halted = Some(not_saved(&e));
            notices.append(&mut first);
            return Taken { write: None, notices };
        }
        // 3. What waits, in order.
        let mut sent = Vec::new();
        while let Some(mut request) = j.apart.list.pop_front() {
            // A tombstone whose seal is not there is owed to nobody. The books know: a seal cannot
            // wait behind its tombstone ([`Apart::unseal`]), and none is out or in doubt here.
            if request.ending().is_some_and(|e| j.writer.books().inputs().get(e.tx).is_none()) {
                continue;
            }
            match (j.submit(&mut request, delivered), request) {
                (Ok(span), request) => sent.push((span.first, request)),
                (Err(e), request @ Owed::Rekeyed(..)) => {
                    // Nothing that may use the new ids passes them.
                    j.apart.list.push_front(request);
                    notices.push(j.halt(&e));
                    break;
                }
                (Err(e), Owed::Seal { .. }) => notices.push(not_kept(&journal_detail(&e))),
                (Err(_), Owed::Ending(ending)) => j.endings.push(ending),
                (Err(_), Owed::Saved(..)) => notices.push(Message::new(MARK_REFUSED)),
            }
        }
        // 4. The commit, its number behind theirs.
        let go = ready && j.apart.halted.is_none();
        let commit = if go && self.submit_front() {
            Some(first)
        } else {
            notices.append(&mut first);
            None
        };
        // 5. The bytes and the file go out.
        self.measured = false;
        let Some(j) = self.journal.0.as_mut() else { return Taken { write: None, notices } };
        let write = match j.writer.begin() {
            Ok(Some(write)) => {
                j.apart.out = Some(Out { sent, commit });
                Some(DiskWrite { write, lock: Arc::clone(&j.lock) })
            }
            Ok(None) => None,
            // Never expected: nothing is out and nothing is fenced here.
            Err(e) => {
                notices.push(j.halt(&e));
                None
            }
        };
        Taken { write, notices }
    }

    /// Takes back a write that ended: acknowledges what it wrote, publishes its commit and returns
    /// its settlement, or leaves the edit in doubt and the journal fenced, as
    /// [`Session::commit_next`] does. Refused, changing nothing, with a write that is not the one
    /// this session has out.
    pub fn finish_write(&mut self, done: DiskDone) -> Result<Vec<Settled>, ToolError> {
        let foreign = ToolError::internal("A journal write came back to a session it was not taken from.");
        let Some(j) = self.journal.0.as_mut() else { return Err(foreign) };
        match j.writer.finish(done.done) {
            Err(JournalError::ForeignWrite) => Err(foreign),
            ended => Ok(self.in_phase(Phase::Commit, |s| s.adopt(ended.map(drop)))),
        }
    }

    /// Ends the write that is out once nobody has it any more (its thread ended without a result):
    /// as [`Session::finish_write`] ends one that failed. [`ToolError::StillSaving`], changing
    /// nothing, while somebody has it; nothing with none out.
    pub fn write_lost(&mut self) -> Result<Vec<Settled>, ToolError> {
        let Some(j) = self.journal.0.as_mut().filter(|j| j.apart.out.is_some()) else { return Ok(Vec::new()) };
        match j.writer.lost() {
            Err(JournalError::Writing) => Err(ToolError::StillSaving),
            ended => Ok(self.adopt(ended)),
        }
    }

    /// The write that was out `ended`: books, map and History in one call, since a snapshot or a
    /// checkpoint taken between them would claim an edit the map does not hold.
    fn adopt(&mut self, ended: Result<(), JournalError>) -> Vec<Settled> {
        self.measured = false;
        let Some(j) = self.journal.0.as_mut() else { return Vec::new() };
        let Some(Out { sent, commit }) = j.apart.out.take() else { return Vec::new() };
        if ended.is_err() {
            j.apart.unsure = sent;
        }
        let Some(first) = commit else { return Vec::new() };
        let Some(mut p) = self.pending.pop_front() else { return Vec::new() };
        let Some(prepared) = p.prepared.take() else {
            // Never expected: nothing takes it from a `Committing` edit.
            self.pending.push_front(p);
            return Vec::new();
        };
        let settled = match ended {
            Ok(()) => {
                self.journal.committed(p.input.tx);
                Settled::Committed(self.publish_commit(p, *prepared, first))
            }
            Err(e) => {
                let error = ToolError::InDoubt { tx: p.input.tx.get(), detail: journal_detail(&e) };
                self.leave_in_doubt(p, *prepared, error)
            }
        };
        self.deliver(std::slice::from_ref(&settled));
        vec![settled]
    }

    /// Refuses a close while what it would lose is on its way to the disk: a write out, or an edit
    /// or a tombstone still to be written. Not once writes are halted or an edit is in doubt: then
    /// nothing is on its way, and the close decides as it does inline.
    pub(super) fn check_not_saving(&self) -> Result<(), ToolError> {
        let Some(j) = self.journal.0.as_ref().filter(|j| j.apart.on) else { return Ok(()) };
        let going = j.apart.halted.is_none() && self.in_doubt().is_none();
        let waits = self.pending.iter().any(|p| matches!(p.state, TxState::Sealed | TxState::Committing)) || j.apart.waiting_endings().next().is_some();
        if j.apart.out.is_some() || going && waits { Err(ToolError::StillSaving) } else { Ok(()) }
    }

    /// Runs a close with writes inline, on this frame: nothing is out ([`Session::check_not_saving`]),
    /// so at most a mark waits, or a halted writer's list. The mode comes back if the close fails.
    ///
    /// No stored result is computed on the frame here either: they are the lanes' (with
    /// [`Session::take_front_result`] for one that fits no take). While writes are halted, an edit
    /// still without its result refuses the close with why they are halted, changing nothing: the
    /// host resolves, then drains as ever. (Not "still saving": with the oldest edit's result in
    /// and a later one's too large for the room, no lane could give it before a write.) One that
    /// loses its result during the close (a rebase behind an edit withdrawn or failed as it
    /// commits) stops it there ([`Session::left_to_lanes`]).
    pub(super) fn closing_inline<T>(&mut self, close: impl FnOnce(&mut Session) -> Result<T, ToolError>) -> Result<T, ToolError> {
        let delivered = self.delivered_watermark();
        let Some(j) = self.journal.0.as_mut().filter(|j| j.apart.on) else { return close(self) };
        // What a restored stroke gave its new ids to could not be found without their record.
        if j.apart.undecided().any(|r| matches!(r, Owed::Rekeyed(..))) {
            return Err(j.apart.halted.clone().unwrap_or(ToolError::StillSaving));
        }
        if let Some(why) = j.apart.halted.as_ref().filter(|_| self.pending.iter().any(|p| p.result.awaiting.is_some())) {
            return Err(why.clone());
        }
        j.apart.on = false;
        j.apart.closing = true;
        let mut kept = VecDeque::new();
        for request in std::mem::take(&mut j.apart.list) {
            match request {
                Owed::Ending(e) => j.endings.push(e),
                // A mark nobody waits for: refused, a recovery takes the file for an older one.
                Owed::Saved(..) if j.writer.fenced().is_none() => drop(j.put(request, delivered)),
                // A seal's stroke commits now; what is left waits again if the close is refused.
                request => kept.push_back(request),
            }
        }
        flush_endings(j);
        let result = close(self);
        if let Some(j) = self.journal.0.as_mut() {
            j.apart.closing = false;
        }
        if let (Err(_), Some(j)) = (&result, self.journal.0.as_mut()) {
            j.apart.on = true;
            kept.retain(|r| !matches!(r, Owed::Seal { tx, .. } if !j.sealing.contains(tx)));
            kept.extend(std::mem::take(&mut j.endings).into_iter().map(Owed::Ending));
            j.apart.list = kept;
        }
        result
    }

    /// Whether no stored result may be computed on the frame: with writes apart, and while a close
    /// runs inline for such a session ([`Session::closing_inline`]).
    pub(crate) fn results_off_frame(&self) -> bool {
        self.journal.0.as_ref().is_some_and(|j| j.apart.on || j.apart.closing)
    }

    /// Why a close running inline for a session with writes apart stopped before the oldest edit,
    /// whose result is missing: writes halted, or else not now (its lanes give it).
    pub(super) fn left_to_lanes(&self) -> Option<ToolError> {
        let j = self.journal.0.as_ref().filter(|j| j.apart.closing)?;
        let missing = self.pending.front().is_some_and(|p| p.result.awaiting.is_some());
        missing.then(|| j.apart.halted.clone().unwrap_or(ToolError::StillSaving))
    }

    /// The room of the backlog (see the [module](self)); all of it without writes apart.
    pub(crate) fn seal_room(&self) -> u64 {
        self.journal.0.as_ref().filter(|j| j.apart.on).map_or(u64::MAX, |j| j.apart.room())
    }

    /// Refuses a stroke the backlog has no room for, beside the one being drawn.
    pub(crate) fn check_seal_room(&self) -> Result<(), ToolError> {
        let drawing = if self.pending.iter().any(|p| p.state == TxState::Open) { STROKE_RESERVE } else { 0 };
        if self.seal_room() < STROKE_RESERVE.saturating_add(drawing) { Err(ToolError::DiskBehind) } else { Ok(()) }
    }

    /// What the backlog keeps in memory, for the ledger.
    pub(crate) fn backlog_bytes(&self) -> u64 {
        self.journal.0.as_ref().map_or(0, |j| j.apart.bytes())
    }

    /// Whether `tx`'s withdrawal still waits to be written, refused by nobody.
    pub(crate) fn ending_waits(&self, sealed: journal::TxId) -> bool {
        self.journal.0.as_ref().is_some_and(|j| j.apart.waiting_endings().any(|e| e.tx == sealed))
    }

    /// Whether anything but a mark waits or is being written.
    pub(super) fn saving(&self) -> bool {
        !self.pending.is_empty() || self.journal.0.as_ref().is_some_and(|j| j.apart.waiting_endings().next().is_some())
    }
}

/// What a save says whose mark the recovery folder could not take.
pub(super) const MARK_REFUSED: &str = "The file was saved, but the recovery folder could not record the save.";
