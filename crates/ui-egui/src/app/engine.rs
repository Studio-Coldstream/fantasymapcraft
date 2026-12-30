//! The engine's lanes in the editor (#328 PR 3a): the scheduler's work runs on threads of its
//! own. Only the oldest stored result, when a pick has just failed to reserve it, is computed on
//! a frame (#327): once the canvas painted, gave its room back and fed the pen, with the pen up
//! and no batch or final out on any lane. While the start screen covers the map it waits. The
//! frame takes a lane's batch (`Session::take_work`), hands it to a
//! thread that runs it (`WorkBatch::run`) and sends its results back, and finishes it on a later
//! frame (`Session::finish_work`), where the results are published. The tail lane (the open land
//! stroke's tail) runs while the pen is down, one batch at a time; the bulk lane (stored results,
//! deep edits, looks) runs as the scheduler always ran in the editor: while something waits to
//! commit, the pen is up and every pending edit was shown. One job of it also runs outside that,
//! under the pen too: the look of the land the last stroke painted (`Session::take_warm_look`,
//! #592; wet tails on only).
//!
//! A batch whose thread panicked never hands its results back: its channel ends, and the session
//! recovers what it held at its next take (`Session::finish_abandoned`); work lost so three times
//! in a row is given up, and the editor says so (`LaneCounts::given_up`). A batch taken from a
//! session the editor has since replaced (another map opened) is refused by the new one and
//! dropped; nothing of it is used, and nothing is said, since nothing the user asked failed.
//!
//! A thread that cannot be started runs nothing, so nothing of its batch is lost: the batch is
//! handed back unstarted (`WorkBatch::unstarted`), its work due again, and the editor takes it
//! again after a few frames, longer after each failure in a row (fix round 2).
//!
//! Save and close wait for the batches out (fix round 1): a commit never computes inline what a
//! batch is computing (`Session::settle` stops before it), so the frame waits there until they
//! are back, all within one deadline ([`EngineLanes::wait`]); the editor says
//! so first, on a frame of its own where it can (fix round 2).

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64};
use std::sync::mpsc::{Receiver, RecvTimeoutError, TryRecvError, channel};
use std::time::Duration;

use fantasymapcraft_base::Clock;
use fantasymapcraft_engine::{Lane, WorkBatch, WorkDone};

use crate::threads;

/// The batches the editor has out, each on a thread of its own.
#[derive(Default)]
pub(crate) struct EngineLanes {
    /// Where each batch out hands its results back, with its run time when timed.
    running: Vec<Running>,
    /// Results a wait took ([`EngineLanes::wait`]), finished by the next frame or the save.
    ready: Vec<WorkDone>,
    /// The clock each batch's run is timed on, when set (the canvas budgets program only: a
    /// test's clock steps at each reading), and the times (lane, milliseconds) of the batches
    /// handed back since they were taken, at most [`MAX_TIMES`].
    pub timer: Option<Arc<dyn Clock>>,
    pub times: Vec<(Lane, f64)>,
    /// Whether the last start failed: said once, until a start succeeds again.
    pub start_failed: bool,
    /// Frames to let pass before the next take, after a start failed; and how many the next
    /// failure in a row waits (doubled each time, at most [`MAX_BACKOFF`]).
    pub backoff: u32,
    pub backoff_next: u32,
    /// A save or close that waits for the batches out, said on an earlier frame ([`Deferred`]).
    pub after_wait: Option<Deferred>,
    /// The 5 ms slices [`EngineLanes::wait`] has waited, counted as it waits (tests: another
    /// thread sees the frame waiting, and a test counts one wait's slices against its deadline).
    pub waited: Arc<AtomicU64>,
    /// How long a save or close waits for the batches out, at most, when the host set it (tests).
    pub wait_within: Option<Duration>,
    /// The frames counted so far ([`EngineLanes::next_frame`], once a settle).
    frame: u64,
    /// Tests (#552): each bulk batch taken from now on has its results handed to the frame exactly
    /// this many frames after the one that took it, waited for then (1: on time, as on an idle
    /// machine; 2: a frame late, as under load); `None`: whenever they are back, as in the app.
    /// Set through [`EngineLanes::set_bulk_pace`], within 1 to [`MAX_BULK_PACE`].
    bulk_pace: Option<u64>,
    /// Tests: how many frames after it was taken each paced bulk batch handed its results over.
    pub held_frames: Vec<u64>,
    /// The work given up the editor has said (`LaneCounts::given_up`).
    pub given_up_said: u64,
    /// Tests, development builds only: while set, a lane's thread waits before it runs its batch.
    pub hold: Arc<AtomicBool>,
    /// Tests, development builds only: how many of the next batches' threads end, as a panic
    /// ends them, before they hand anything back.
    pub panics: Arc<AtomicU32>,
    /// Tests, development builds only: how many of the next starts fail as a thread that cannot
    /// be started fails.
    pub spawn_fails: Arc<AtomicU32>,
    /// Tests, development builds only: how many of the next started threads end before they
    /// receive their batch (the start waits for them to end, so its send fails).
    pub ends_early: Arc<AtomicU32>,
}

/// A batch out: where it hands its results back, and the frame they are handed to when it is a
/// paced bulk batch (tests, #552), fixed when it was taken; `None`: whenever they are back, as in
/// the app (and for a paced batch whose wait at that frame ran out: it is polled from then on).
struct Running {
    arrive: Receiver<(WorkDone, Option<f64>)>,
    due: Option<u64>,
    /// The frame it was taken on.
    taken: u64,
}

/// The most frames a paced bulk batch is held ([`EngineLanes::set_bulk_pace`]).
pub(crate) const MAX_BULK_PACE: u64 = 8;

/// The most frames the editor lets pass before taking a lane's batch again after its thread could
/// not be started (about a second at 60 Hz).
pub(crate) const MAX_BACKOFF: u32 = 64;

/// The most batch times [`EngineLanes::times`] keeps before they are taken.
const MAX_TIMES: usize = 65_536;

/// The slice [`EngineLanes::wait`] waits in: a deadline is so many of them.
pub(crate) const WAIT_SLICE: Duration = Duration::from_millis(5);

/// A save or close said to wait for the engine's batches out: what it goes on with, on the map it
/// was asked on (the editor's adoption number then: another map adopted since drops it), and the
/// frames left before it does (the one saying it is drawn first).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Deferred {
    pub then: AfterWait,
    pub adoption: u64,
    pub frames: u8,
}

/// What a save or close that waits for the engine's batches out goes on with, a frame after the
/// wait is said.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum AfterWait {
    /// Save (`as_new`: Save as…) with a label draft to add first.
    Save { as_new: bool },
    /// The close prompt's Save.
    CloseSave,
}

impl EngineLanes {
    /// How many batches are out.
    pub fn out(&self) -> usize {
        self.running.len()
    }

    /// Whether a batch is out or its results wait to be finished.
    pub fn busy(&self) -> bool {
        !self.running.is_empty() || !self.ready.is_empty()
    }

    /// Runs `batch` on a thread of its own. When no thread can be started, the batch is handed
    /// back, never run, with why (fix round 2, Codex 1): the caller returns it to its session
    /// unstarted, so nothing of it counts as lost.
    pub fn start(&mut self, batch: WorkBatch) -> Result<(), (String, WorkBatch)> {
        let lane = batch.token().lane();
        let name = match lane {
            Lane::Tail => "engine tail lane",
            Lane::Bulk => "engine bulk lane",
        };
        if spawn_fails(&self.spawn_fails) {
            return Err(("a test's thread could not be started".to_owned(), batch));
        }
        // The batch is sent once the thread runs, so a thread that cannot be started leaves it here.
        let (give, take) = channel::<WorkBatch>();
        let (send, arrive) = channel();
        let (hold, panics) = (Arc::clone(&self.hold), Arc::clone(&self.panics));
        let timer = self.timer.clone();
        let ends_early = spawn_fails(&self.ends_early);
        let started = threads::start(name, move || {
            if ends_early {
                return;
            }
            let Ok(batch) = take.recv() else { return };
            test_hooks(&hold, &panics);
            let began = timer.as_ref().map(|c| c.now());
            let done = batch.run(&fantasymapcraft_derive::InOrder);
            let took = timer.as_ref().zip(began).map(|(c, b)| c.now().saturating_sub(b).as_secs_f64() * 1000.0);
            // The frame may have gone (the editor closed): its results are then dropped.
            let _ = send.send((done, took));
        });
        match started {
            Err(e) => return Err((e.to_string(), batch)),
            Ok(thread) if ends_early => {
                thread.join();
            }
            Ok(_) => {}
        }
        // The thread waits for it: a send fails only if the thread ended before it received the
        // batch, which then never ran and is handed back as unstarted (fix round 3, Ember 6).
        if let Err(unsent) = give.send(batch) {
            return Err(("the lane's thread ended before it started".to_owned(), unsent.0));
        }
        // A paced bulk batch's frame is fixed now: a pace set or cleared later leaves it as it is.
        let due = self.bulk_pace.filter(|_| lane == Lane::Bulk).map(|p| self.frame.saturating_add(p));
        self.running.push(Running { arrive, due, taken: self.frame });
        Ok(())
    }

    /// A new frame (once a settle, before it finishes what arrived).
    pub fn next_frame(&mut self) {
        self.frame = self.frame.saturating_add(1);
    }

    /// Tests (#552): each bulk batch taken from now on has its results handed to the frame exactly
    /// `frames` frames after the one that took it, and that frame waits for them
    /// ([`EngineLanes::arrived`]); `None`: whenever they are back, as in the app. The accepted
    /// range is 1 (on time) to [`MAX_BULK_PACE`]: 0 is taken as 1, more as [`MAX_BULK_PACE`].
    /// Batches already out keep the frame they were given when taken.
    pub fn set_bulk_pace(&mut self, frames: Option<u64>) {
        self.bulk_pace = frames.map(|f| f.clamp(1, MAX_BULK_PACE));
    }

    /// The frame's results: those handed back since the last call ([`EngineLanes::polled`]), and a
    /// paced bulk batch's (tests, #552) at its frame, waited for there, every batch due now within
    /// `within` together. A paced batch still out after that is polled on later frames, never
    /// waited for again. With no pace set this is [`EngineLanes::polled`]: it never blocks.
    pub fn arrived(&mut self, within: Duration) -> Vec<WorkDone> {
        let mut out = self.polled();
        let frame = self.frame;
        let is_due = |r: &Running| r.due.is_some_and(|d| d <= frame);
        let mut left = within;
        while let Some(i) = self.running.iter().position(is_due) {
            if left.is_zero() {
                for r in self.running.iter_mut().filter(|r| is_due(r)) {
                    r.due = None;
                }
                break;
            }
            let step = left.min(WAIT_SLICE);
            let Some(r) = self.running.get(i) else { break };
            let held = frame.saturating_sub(r.taken);
            match threads::receive(&r.arrive, step) {
                Ok((done, took)) => {
                    note(&mut self.times, &done, took);
                    self.held_frames.push(held);
                    out.push(done);
                    self.running.remove(i);
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => {
                    self.running.remove(i);
                }
            }
            left = left.saturating_sub(step);
        }
        out
    }

    /// The results handed back since the last call, for the frame, a save or a close to finish,
    /// never waiting; a batch whose thread ended without handing any back is let go. A paced bulk
    /// batch (tests, #552) is held until its frame.
    pub fn polled(&mut self) -> Vec<WorkDone> {
        let mut out = std::mem::take(&mut self.ready);
        let times = &mut self.times;
        let (frame, held) = (self.frame, &mut self.held_frames);
        self.running.retain(|r| {
            if r.due.is_some_and(|d| frame < d) {
                return true;
            }
            match r.arrive.try_recv() {
                Ok((done, took)) => {
                    note(times, &done, took);
                    if r.due.is_some() {
                        held.push(frame.saturating_sub(r.taken));
                    }
                    out.push(done);
                    false
                }
                Err(TryRecvError::Empty) => true,
                Err(TryRecvError::Disconnected) => false,
            }
        });
        out
    }

    /// Waits for every batch out to hand its results back (kept for [`EngineLanes::polled`]), paced
    /// or not, all within `within` together, however many are out (fix round 2: one deadline, not
    /// one a batch); whether none is still out. Blocks the calling thread: tests, and the editor's save
    /// and close only. The time is counted in the slices it waits, so it needs no clock.
    pub fn wait(&mut self, within: Duration) -> bool {
        const SLICE: Duration = WAIT_SLICE;
        let mut left = within;
        loop {
            let mut still = Vec::new();
            for r in std::mem::take(&mut self.running) {
                match r.arrive.try_recv() {
                    Ok((done, took)) => {
                        note(&mut self.times, &done, took);
                        self.ready.push(done);
                    }
                    Err(TryRecvError::Empty) => still.push(r),
                    Err(TryRecvError::Disconnected) => {}
                }
            }
            self.running = still;
            let Some(first) = self.running.first() else { return true };
            if left.is_zero() {
                return false;
            }
            let step = left.min(SLICE);
            self.waited.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            match threads::receive(&first.arrive, step) {
                Ok((done, took)) => {
                    note(&mut self.times, &done, took);
                    self.ready.push(done);
                    self.running.remove(0);
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => {
                    self.running.remove(0);
                }
            }
            left = left.saturating_sub(step);
        }
    }
}

/// Keeps a timed batch's run time, bounded.
fn note(times: &mut Vec<(Lane, f64)>, done: &WorkDone, took: Option<f64>) {
    if let Some(ms) = took
        && times.len() < MAX_TIMES
    {
        times.push((done.token().lane(), ms));
    }
}

/// What a test asked of a lane's thread before it runs its batch: wait while `hold` is set, then
/// end as a panic ends it if `panics` asks for it.
#[cfg(debug_assertions)]
pub(super) fn test_hooks(hold: &AtomicBool, panics: &AtomicU32) {
    use std::sync::atomic::Ordering;
    while hold.load(Ordering::Relaxed) {
        std::thread::park_timeout(Duration::from_millis(2));
    }
    if panics.try_update(Ordering::AcqRel, Ordering::Acquire, |n| n.checked_sub(1)).is_ok() {
        // The thread unwinds here: its batch is dropped unfinished, as a job that panics drops it.
        std::panic::resume_unwind(Box::new("a test's engine lane panicked"));
    }
}

#[cfg(not(debug_assertions))]
pub(super) fn test_hooks(_: &AtomicBool, _: &AtomicU32) {}

/// Whether a test asked the next start to fail as a thread that cannot be started fails.
#[cfg(debug_assertions)]
pub(super) fn spawn_fails(fails: &AtomicU32) -> bool {
    use std::sync::atomic::Ordering;
    fails.try_update(Ordering::AcqRel, Ordering::Acquire, |n| n.checked_sub(1)).is_ok()
}

#[cfg(not(debug_assertions))]
pub(super) fn spawn_fails(_: &AtomicU32) -> bool {
    false
}
