//! Which part of its work the session is in, told to a watcher the host gives it (#328 3c-1): what
//! the canvas budgets program times a frame's engine work with. The engine reads no clock: the
//! watcher does, on the host's. Nothing is told, and nothing is paid but one test of an `Option`
//! at each part, while no watcher is set (the app, the CLI, MCP and every test that sets none).
//!
//! Parts nest (a publish rebases what is behind it, a commit writes the journal), so a watcher
//! that wants each part's own time stops the outer one's while an inner one runs.

use std::fmt;
use std::sync::Arc;

use super::Session;

/// A part of the session's work on the calling thread.
#[doc(hidden)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    /// [`Session::finish_work`] beside its publications, rebases and eviction: the finals retried,
    /// the backlog counted (a walk of every look), the ladder.
    Finish,
    /// A batch's results applied, in [`Session::finish_work`].
    Publish,
    /// The transactions behind a change staged again, wherever the change came from.
    Rebase,
    /// Looks evicted to the room at the end of a call, the union of what is held included. (What a
    /// take evicts to admit a job is [`Phase::TakeEvict`].)
    Evict,
    /// The ledger measured for the host's allowances and job checks, outside a commit.
    Measure,
    /// [`Session::take_work`], [`Session::take_warm_look`] and [`Session::take_front_result`] beside
    /// the three parts below: the pick, what is due read, its admissions.
    Take,
    /// A take's room read: everything the scheduler holds counted, as a pick starts (or the host
    /// asks whether a warm look fits) and after a change to what cannot be evicted.
    TakeRoom,
    /// What a take's jobs may need, estimated from their coasts.
    TakeEstimate,
    /// What a take gives up for the room of a job, or because its object is gone, and the memory of
    /// it freed.
    TakeEvict,
    /// An object a staged patch changes checked and put in the map
    /// ([`fantasymapcraft_doc::Map::with_object_edited`]), wherever an edit is staged or rebased.
    Object,
    /// [`Session::commit_ready`] beside the parts below: preparing the result, the history step.
    Commit,
    /// A commit's group encoded, written and synced; without a recovery folder, its size counted.
    Append,
    /// A rotation that was due: the checkpoint written and the journal compacted.
    Rotate,
    /// The ledger measured and enforced at a commit.
    CommitMemory,
    /// A sealed stroke's recovery envelope encoded, written and synced, at pen-up.
    Seal,
}

impl Phase {
    /// Every part, in [`Phase::index`]'s order.
    pub const ALL: [Phase; 15] = [
        Phase::Finish,
        Phase::Publish,
        Phase::Rebase,
        Phase::Evict,
        Phase::Measure,
        Phase::Take,
        Phase::TakeRoom,
        Phase::TakeEstimate,
        Phase::TakeEvict,
        Phase::Object,
        Phase::Commit,
        Phase::Append,
        Phase::Rotate,
        Phase::CommitMemory,
        Phase::Seal,
    ];

    /// Its place in [`Phase::ALL`].
    pub fn index(self) -> usize {
        self as usize
    }
}

/// Told as the session enters and leaves each [`Phase`], always in pairs, on the calling thread.
#[doc(hidden)]
pub trait PhaseWatch: fmt::Debug + Send + Sync {
    fn enter(&self, phase: Phase);
    fn leave(&self, phase: Phase);
    /// After a [`Phase::Rotate`]: whether the rotation compacted the journal, or was refused.
    fn rotated(&self, compacted: bool);
}

/// Tells the watcher the phase is left when it is dropped, so also when the work in it panics.
pub(crate) struct Within(Arc<dyn PhaseWatch>, Phase);

impl Drop for Within {
    fn drop(&mut self) {
        self.0.leave(self.1);
    }
}

/// Enters `phase` until what it gives is dropped; nothing without a watcher.
pub(crate) fn within(watch: Option<&Arc<dyn PhaseWatch>>, phase: Phase) -> Option<Within> {
    let watch = watch?;
    watch.enter(phase);
    Some(Within(Arc::clone(watch), phase))
}

/// The session's watcher, if any. A clone has none: it is another session.
#[derive(Debug, Default)]
pub(super) struct Watch(Option<Arc<dyn PhaseWatch>>);

impl Clone for Watch {
    fn clone(&self) -> Self {
        Watch(None)
    }
}

impl Session {
    /// Tells `watch` each [`Phase`] from now on, or nobody (`None`, the default). It changes
    /// nothing the session does. For the canvas budgets program.
    #[doc(hidden)]
    pub fn watch_phases(&mut self, watch: Option<Arc<dyn PhaseWatch>>) {
        self.watch = Watch(watch);
    }

    /// Runs `f` as `phase`.
    pub(in crate::session) fn in_phase<T>(&mut self, phase: Phase, f: impl FnOnce(&mut Session) -> T) -> T {
        let _within = self.phase(phase);
        f(self)
    }

    /// Enters `phase` until what it gives is dropped.
    pub(in crate::session) fn phase(&self, phase: Phase) -> Option<Within> {
        within(self.watch.0.as_ref(), phase)
    }

    /// The watcher, if any.
    pub(in crate::session) fn phase_watch(&self) -> Option<Arc<dyn PhaseWatch>> {
        self.watch.0.clone()
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicI32, Ordering};

    use super::*;

    #[derive(Debug, Default)]
    struct Depth(AtomicI32);

    impl PhaseWatch for Depth {
        fn enter(&self, _: Phase) {
            self.0.fetch_add(1, Ordering::Relaxed);
        }
        fn leave(&self, _: Phase) {
            self.0.fetch_sub(1, Ordering::Relaxed);
        }
        fn rotated(&self, _: bool) {}
    }

    #[test]
    fn a_phase_whose_work_panics_is_left() {
        let depth = Arc::new(Depth::default());
        let mut s = Session::new();
        s.watch_phases(Some(Arc::<Depth>::clone(&depth)));
        let work = std::panic::AssertUnwindSafe(|| s.in_phase(Phase::Take, |_| std::panic::resume_unwind(Box::new(()))));
        assert!(std::panic::catch_unwind(work).is_err());
        assert_eq!(depth.0.load(Ordering::Relaxed), 0);
    }
}
