//! The journal's disk wait off the frame (#328 3c-2c): the engine hands each write to the recovery
//! folder out ([`Session::take_write`]), a thread runs it ([`DiskWrite::run`]), and a later frame
//! gives it back ([`Session::finish_write`]), which alone acknowledges it. One write at a time.
//!
//! **In a frame.** [`Editor::settle`] turns the mode on (a session without a recovery folder stays
//! as it was) and takes back what came back; the frame's end takes the next write
//! ([`Editor::send_write`]): the oldest edit once every edit was shown, else only what waits beside
//! edits, so a pen-up's seal leaves on its own frame. A thread that cannot be started leaves the
//! write here, and it runs on this frame. A thread that ended without a result is told to the engine
//! ([`Session::write_lost`]), which decides it by the file.
//!
//! **Save and close** wait for what is on its way ([`Editor::drain`]): they start the next write or
//! the batch of the oldest edit's result and wait for whichever is out, within two totals for the
//! whole close, one for results ([`ENGINE_DRAIN_WITHIN`]) and one for the disk
//! ([`Editor::write_wait`]). Past either, the close is refused and the next try goes on from there.
//!
//! **A slow disk** (a write out for [`SLOW_AFTER`] seconds) is said, and nothing else changes: every
//! edit goes on until the engine's own caps refuse one (D215). Its time is the window's frame time,
//! not the host's clock, which stamps brush samples.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32};
use std::sync::mpsc::{Receiver, RecvTimeoutError, TryRecvError, channel};
use std::time::Duration;

use fantasymapcraft_base::Explain;
use fantasymapcraft_engine::{DiskDone, DiskWrite, Lane, SaveState, Settled, TakeWrite, ToolError, TxState, WorkBudget};

use super::engine::{WAIT_SLICE, spawn_fails};
use super::{ENGINE_DRAIN_WITHIN, Editor};
use crate::i18n::{message, tr, trf};
use crate::threads;

/// After how many seconds a write out is called slow.
pub(crate) const SLOW_AFTER: f64 = 2.0;

/// The longest a frame waits for edits on their way to the disk before an undo of the last of them
/// or a save (Ctrl S), which is to hold what the person sees.
const SHORT_WAIT: Duration = Duration::from_millis(250);

/// What a write that is out came to.
enum Back {
    Done(DiskDone),
    /// Its thread ended without handing it back.
    Lost,
}

/// The journal write the editor has out, on a thread of its own.
#[derive(Default)]
pub(crate) struct DiskLane {
    running: Option<Receiver<DiskDone>>,
    /// What a wait took, for the next [`Editor::adopt_write`].
    ready: Option<Back>,
    /// The frame time the write out was first seen by a frame's end, and whether it is slow.
    since: Option<f64>,
    pub slow: bool,
    /// A quit was refused because the disk or a result did not come in time: the next one asks
    /// whether to leave anyway.
    pub quit_refused: bool,
    /// Tests: each write is waited for by the frame after the one that sent it, as a quick disk's
    /// would be back by then; off: whenever it is back, as in the app.
    pub paced: bool,
    /// Tests, development builds only: while set, a write's thread waits before it writes.
    pub hold: Arc<AtomicBool>,
    /// Tests only, `None` in the app: a [`DiskLane::hold`] that the next wait lets go as it begins, so
    /// the write comes back within that wait however busy the computer is.
    pub release_on_wait: Option<Arc<AtomicBool>>,
    /// Tests, development builds only: how many of the next threads end, as a panic ends them,
    /// before they write, or after the sync.
    pub panics: Arc<AtomicU32>,
    pub panics_after: Arc<AtomicU32>,
    /// Tests, development builds only: how many of the next threads cannot be started.
    pub spawn_fails: Arc<AtomicU32>,
    /// Writes handed to a thread, and writes run on a frame (tests).
    pub sent: u64,
    pub on_frame: u64,
}

impl DiskLane {
    /// Whether a write is out or waits to be given back.
    pub fn busy(&self) -> bool {
        self.running.is_some() || self.ready.is_some()
    }

    /// Runs `write` on a thread; on this frame when none can be started, since nothing may be
    /// taken before this write is given back.
    fn start(&mut self, write: DiskWrite) {
        // The write is sent once the thread runs, so a thread that cannot be started leaves it here.
        let (give, take) = channel::<DiskWrite>();
        let (send, arrive) = channel();
        let (hold, panics, after) = (Arc::clone(&self.hold), Arc::clone(&self.panics), Arc::clone(&self.panics_after));
        let started = !spawn_fails(&self.spawn_fails)
            && threads::start("map journal", move || {
                let Ok(write) = take.recv() else { return };
                super::engine::test_hooks(&hold, &panics);
                let done = write.run();
                super::engine::test_hooks(&AtomicBool::new(false), &after);
                // The editor may have gone: nobody to tell.
                let _ = send.send(done);
            })
            .is_ok();
        let unsent = if started { give.send(write).err().map(|e| e.0) } else { Some(write) };
        match unsent {
            None => {
                self.sent += 1;
                self.running = Some(arrive);
            }
            Some(write) => {
                self.on_frame += 1;
                self.ready = Some(Back::Done(write.run()));
            }
        }
    }

    /// Waits at most `within` for the write out: whether none is out now.
    pub(super) fn wait(&mut self, within: Duration) -> bool {
        let Some(arrive) = &self.running else { return true };
        let within = if let Some(held) = self.release_on_wait.take() {
            held.store(false, std::sync::atomic::Ordering::SeqCst);
            // The write is on its way: this only ends a test that would hang.
            Duration::from_secs(60)
        } else {
            within
        };
        let back = match threads::receive(arrive, within) {
            Ok(done) => Back::Done(done),
            Err(RecvTimeoutError::Disconnected) => Back::Lost,
            Err(RecvTimeoutError::Timeout) => return false,
        };
        self.running = None;
        self.ready = Some(back);
        true
    }

    /// What came back since the last call.
    fn take(&mut self) -> Option<Back> {
        if self.ready.is_none()
            && let Some(arrive) = &self.running
        {
            self.ready = match arrive.try_recv() {
                Ok(done) => Some(Back::Done(done)),
                Err(TryRecvError::Disconnected) => Some(Back::Lost),
                Err(TryRecvError::Empty) => None,
            };
            if self.ready.is_some() {
                self.running = None;
            }
        }
        self.ready.take()
    }

    /// Lets go what belongs to a map that is open no more.
    pub fn forget(&mut self) {
        (self.running, self.ready, self.since) = (None, None, None);
        (self.slow, self.quit_refused) = (false, false);
    }
}

/// What a save or close waits for in vain.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Behind {
    /// The disk has not answered.
    Disk,
    /// An edit's stored result is not computed yet.
    Results,
}

impl Behind {
    /// Why a close was refused.
    pub fn not_closed(self) -> String {
        tr(match self {
            Behind::Disk => "The map was not closed: the disk is not answering. It stays open with all your edits; close again in a moment.",
            Behind::Results => "The map was not closed: the last edits are not finished yet. It stays open with all your edits; close again in a moment.",
        })
        .to_owned()
    }

    /// Why a save was refused.
    pub fn not_saved(self) -> String {
        tr(match self {
            Behind::Disk => "The map was not saved: the disk is not answering. Try again in a moment.",
            Behind::Results => "The map was not saved: the last edits are not finished yet. Try again in a moment.",
        })
        .to_owned()
    }
}

/// What [`Editor::drain`] came to: what settled, in order, for the caller to report, and what it
/// gave up waiting for.
pub(crate) struct Drained {
    pub settled: Vec<Settled>,
    pub behind: Option<Behind>,
}

impl Drained {
    /// Why an edit failed or is in doubt, the last one's.
    pub fn failure(&self) -> Option<String> {
        self.settled.iter().rev().find_map(|s| match s {
            Settled::Failed { error, .. } | Settled::InDoubt { error, .. } => Some(message(&error.message())),
            Settled::Committed(_) => None,
        })
    }
}

impl Editor {
    /// Turns writes apart from the frame on for the open session (each settle: a session opened
    /// since follows), and takes back the write that ended: what settled.
    pub(super) fn adopt_write(&mut self) -> Vec<Settled> {
        // Never refused: only turning it off is.
        let _ = self.session.set_writes_apart(true);
        if !self.session.write_out() {
            if self.disk.busy() {
                self.disk.forget();
            }
            return Vec::new();
        }
        match self.disk.take() {
            // Refused only when taken from another session, which this one cannot be.
            Some(Back::Done(done)) => {
                self.disk.since = None;
                self.session.finish_write(done).unwrap_or_default()
            }
            Some(Back::Lost) => {
                self.disk.since = None;
                self.session.write_lost().unwrap_or_default()
            }
            None => Vec::new(),
        }
    }

    /// The frame's own adoption: with a test's pace it waits for the write sent on the last frame.
    pub(super) fn adopt_write_on_frame(&mut self) -> Vec<Settled> {
        if self.disk.paced {
            self.disk.wait(ENGINE_DRAIN_WITHIN);
        }
        self.adopt_write()
    }

    /// The frame's end: takes the next write, if one is due and none is out (see the
    /// [module](self)), and notes how long the one out has taken, at frame time `now` (seconds).
    pub(crate) fn send_write(&mut self, now: f64) {
        if self.session.writes_apart() && !self.session.write_out() {
            let failed = if self.pending.iter().any(|p| p.shown == 0) {
                self.start_write_of(TakeWrite::Requests);
                Vec::new()
            } else {
                self.commit_or_send()
            };
            let failed = self.setup_settled(failed);
            self.outcomes(failed);
        }
        self.note_slow(now);
    }

    /// Commits what is ready, or, with writes apart, takes the oldest ready edit's write unless one
    /// is out: what settled now, then only edits that failed as they were prepared.
    pub(super) fn commit_or_send(&mut self) -> Vec<Settled> {
        if !self.session.write_out() {
            self.start_write_of(TakeWrite::Ready);
        }
        self.session.commit_ready()
    }

    /// Takes a write and starts it; what the engine says with it is said.
    fn start_write_of(&mut self, what: TakeWrite) {
        let taken = self.session.take_write(what);
        if !taken.notices.is_empty() {
            self.warn(taken.notices.iter().map(message).collect::<Vec<_>>().join(" "));
        }
        if let Some(write) = taken.write {
            self.disk.start(write);
        }
    }

    /// Says once that the disk is slow, and once that it has caught up.
    fn note_slow(&mut self, now: f64) {
        if self.disk.running.is_none() {
            self.disk.since = None;
        } else if self.disk.since.is_none() {
            self.disk.since = Some(now);
        }
        // Not for a save's mark alone: no edit waits for it.
        let waits = self.session.save_state() == SaveState::Saving;
        let slow = waits && self.disk.since.is_some_and(|s| now - s >= SLOW_AFTER);
        if slow && !self.disk.slow {
            self.disk.slow = true;
            self.say(slow_text());
        } else if self.disk.slow && !waits {
            self.disk.slow = false;
            // An error says what it is itself.
            if self.session.save_state() == SaveState::Saved {
                self.say(tr("The disk has caught up: your edits are kept for recovery."));
            }
        }
    }

    /// Before an undo or redo the engine refused because the last edit is being written: waits for
    /// that write at most [`SHORT_WAIT`] and takes it back. Whether to ask again.
    pub(super) fn wait_for_last_edit(&mut self, tool: &str, refused: &ToolError) -> bool {
        let waits = match refused {
            ToolError::StillSaving => super::moves_history(tool),
            ToolError::RedoWaits => tool == "history.redo",
            _ => false,
        };
        if !waits || !self.session.write_out() || !self.disk.wait(SHORT_WAIT) {
            return false;
        }
        let settled = self.adopt_write();
        let settled = self.setup_settled(settled);
        self.outcomes(settled);
        true
    }

    /// Why an undo was refused while its edit is being written.
    pub(super) fn undo_waits() -> String {
        tr("Undo waits: your last edit is still being saved. Try again.").to_owned()
    }

    /// Before a save or close: writes every edit and what waits beside them, waiting on the
    /// results and the disk within their two totals (see the [module](self)). What settled is the
    /// caller's to report. An edit still open, in doubt or held by writes that are halted stays.
    pub(super) fn drain(&mut self) -> Drained {
        self.drain_within(self.engine.wait_within.unwrap_or(ENGINE_DRAIN_WITHIN), self.write_wait())
    }

    /// Before a save of the map as committed: the edits whose results are in are stored first, if
    /// the disk answers within [`SHORT_WAIT`]; what still waits after that is not in the file, and
    /// the title says so.
    pub(super) fn drain_shortly(&mut self) {
        if self.session.writes_apart() && self.session.pending().next().is_some() {
            let drained = self.drain_within(Duration::ZERO, SHORT_WAIT);
            let settled = self.setup_settled(drained.settled);
            self.outcomes(settled);
        }
    }

    /// [`Editor::drain`], within these totals for the results and the disk.
    fn drain_within(&mut self, mut results: Duration, mut disk: Duration) -> Drained {
        self.finish_engine_work();
        let mut settled = self.adopt_write();
        if !self.session.writes_apart() {
            self.drain_engine();
            settled.extend(self.session.settle());
            return Drained { settled, behind: None };
        }
        let mut said = results.is_zero();
        let behind = loop {
            self.finish_engine_work();
            settled.extend(self.adopt_write());
            let waiting = self.session.pending().count();
            if !self.session.write_out() {
                self.start_write_of(TakeWrite::Ready);
            }
            settled.extend(self.session.commit_ready());
            // An edit that could not be prepared is gone: the next one is the oldest.
            let failed = self.session.pending().count() < waiting;
            let computing = self.start_front_result();
            if computing && !said {
                said = true;
                self.say_engine_wait();
            }
            let writing = self.session.write_out();
            if !computing && !writing && failed {
                continue;
            }
            if !computing && !writing {
                // Nothing is on its way: all is written, or what is left is the caller's to refuse.
                break None;
            }
            if computing && results.is_zero() {
                break Some(Behind::Results);
            }
            if writing && disk.is_zero() {
                break Some(Behind::Disk);
            }
            let slice = [WAIT_SLICE].into_iter().chain(computing.then_some(results)).chain(writing.then_some(disk)).min().unwrap_or(WAIT_SLICE);
            // A slice counts whole also when something came back within it, so many quick writes
            // cannot add up past the totals.
            let _ = if writing { self.disk.wait(slice) } else { self.engine.wait(slice) };
            results = if computing { results.saturating_sub(slice) } else { results };
            disk = if writing { disk.saturating_sub(slice) } else { disk };
        };
        Drained { settled, behind }
    }

    /// Whether the oldest edit's stored result is being computed, starting its batch if none is
    /// ([`Session::take_work`], or [`Session::take_front_result`] when that gives nothing for it).
    /// A batch no thread can be started for runs on this frame.
    fn start_front_result(&mut self) -> bool {
        let oldest = self.session.pending().next();
        if !oldest.is_some_and(|(tx, s)| s == TxState::Sealed && self.session.is_evaluating(tx)) {
            return false;
        }
        if !self.engine.busy() {
            let due = self.session.take_work(Lane::Bulk, WorkBudget::default()).ok().flatten();
            let Some(batch) = due.or_else(|| self.session.take_front_result()) else { return false };
            if let Err((_, batch)) = self.engine.start(batch) {
                // Refused only for a batch of another session, which this one cannot be.
                let _ = self.session.finish_work(batch.run(&fantasymapcraft_derive::InOrder));
            }
        }
        true
    }

    /// On a frame, after the canvas gave its room back: the oldest result no take has room for, as
    /// a batch of its own ([`Session::take_front_result`]); without writes apart the engine computes
    /// it at the commit.
    pub(crate) fn take_blocked_result(&mut self) {
        let oldest = self.session.pending().next();
        let waits = oldest.is_some_and(|(tx, s)| s == TxState::Sealed && self.session.is_evaluating(tx));
        if !waits || self.painting.is_open() || self.engine.busy() || self.engine.backoff > 0 {
            return;
        }
        // Another pick first: what the canvas gave back may be room enough.
        self.take_engine_work(Lane::Bulk);
        if !self.engine.busy()
            && self.engine.backoff == 0
            && let Some(batch) = self.session.take_front_result()
        {
            self.start_engine_batch(batch);
        }
    }

    /// Before Don't save: waits for the write out, which could still reach the folder, and starts
    /// none. What it settled, which goes with the map if that closes; `Err` while it is still out.
    pub(super) fn drain_write_out(&mut self) -> Result<Vec<Settled>, Behind> {
        if self.session.write_out() && !self.disk.wait(self.write_wait()) {
            return Err(Behind::Disk);
        }
        Ok(self.adopt_write())
    }

    /// How many edits are not in the recovery folder yet.
    pub(crate) fn edits_not_kept(&self) -> usize {
        self.session.pending().count()
    }

    /// What the prompt of a second quit asks.
    pub(crate) fn quit_anyway_text(&self) -> String {
        let n = self.edits_not_kept();
        let rest = tr("Everything else is offered when the editor starts.");
        let head = match n {
            0 => tr("The disk is not answering, so the map could not be closed.").to_owned(),
            1 => tr("1 edit is not saved yet. If you quit now it may be lost.").to_owned(),
            n => trf("{count} edits are not saved yet. If you quit now they may be lost.", &[("count", &n.to_string())]),
        };
        format!("{head} {rest}")
    }
}

/// The title while the disk is slow.
pub(crate) fn slow_text() -> String {
    tr("The disk is slow: your latest edits are not saved yet").to_owned()
}
