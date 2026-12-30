//! Budgets, cancellation and progress for derivations and back ends (HP-11 rule 11, §5.7).
//!
//! No threads here: scheduling is the engine's (through `base::Parallel` where it helps). A
//! derivation receives a [`Work`] meter and charges it **before** the work it measures, so a
//! derivation over budget stops before doing what it cannot afford.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use crate::DeriveError;

/// The default budget: 2²⁴ steps (a step is about one emitted vertex or item).
pub const DEFAULT_STEPS: u64 = 1 << 24;
/// The largest budget [`Budget::new`] accepts.
pub const MAX_STEPS: u64 = 1 << 40;

/// How many steps a piece of work may take: 1 to [`MAX_STEPS`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Budget {
    steps: u64,
}

impl Default for Budget {
    fn default() -> Self {
        Self { steps: DEFAULT_STEPS }
    }
}

impl Budget {
    pub fn new(steps: u64) -> Result<Self, DeriveError> {
        if (1..=MAX_STEPS).contains(&steps) { Ok(Self { steps }) } else { Err(DeriveError::OutOfRange { field: "budget.steps" }) }
    }

    pub fn steps(&self) -> u64 {
        self.steps
    }
}

/// A shared flag that asks running work to stop. Clones share the flag; work checks it at every
/// charge ([`Work::spend`]) and a back end at least as often as it reports progress.
#[derive(Clone, Debug, Default)]
pub struct CancelToken(Arc<AtomicBool>);

impl CancelToken {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn cancel(&self) {
        self.0.store(true, Ordering::Relaxed);
    }

    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::Relaxed)
    }
}

/// Where long work reports how far it has come: `done` of `total` units of its own choosing.
pub trait Progress: Sync {
    fn report(&self, done: u64, total: u64);
}

/// Progress that goes nowhere.
#[derive(Clone, Copy, Debug, Default)]
pub struct NoProgress;

impl Progress for NoProgress {
    fn report(&self, _done: u64, _total: u64) {}
}

/// The meter one piece of work runs against: its budget, its cancel token and its progress sink.
pub struct Work<'a> {
    budget: Budget,
    spent: u64,
    cancel: &'a CancelToken,
    /// A second token it also stops for ([`Work::or_cancelled_by`]).
    also: Option<&'a CancelToken>,
    progress: &'a dyn Progress,
    /// The most bytes what it keeps may take, and what it keeps so far; without the first nothing is counted.
    room: Option<u64>,
    /// Whether an object without room is left out, and the rest drawn ([`Work::leaving_out`]).
    leaves_out: bool,
    held: u64,
    /// The most that was needed at once so far.
    needed: u64,
}

impl<'a> Work<'a> {
    pub fn new(budget: Budget, cancel: &'a CancelToken, progress: &'a dyn Progress) -> Self {
        Self { budget, spent: 0, cancel, also: None, progress, room: None, leaves_out: false, held: 0, needed: 0 }
    }

    /// The same meter, also stopped by `also`: work a caller's token and its host's both may
    /// cancel (a deep edit's own Cancel, and the engine batch it runs in).
    #[must_use]
    pub fn or_cancelled_by(self, also: &'a CancelToken) -> Self {
        Self { also: Some(also), ..self }
    }

    /// The same meter, what the work keeps held to `bytes`: a display list's build counts each object's drawing as it is added
    /// ([`Work::hold`]) and stops at the first that does not fit, so it never keeps more. What the next takes in the making is
    /// asked for before it is begun ([`Work::has_room_for`]).
    #[must_use]
    pub fn in_room(self, bytes: u64) -> Self {
        Self { room: Some(bytes), ..self }
    }

    /// The same meter, for a display list that leaves out each object there is no room for, says so
    /// ([`Notice::NoRoom`](crate::Notice::NoRoom)) and goes on. It would have drawn more in [`Work::room_needed`] bytes.
    #[must_use]
    pub fn leaving_out(self) -> Self {
        Self { leaves_out: true, ..self }
    }

    /// Whether what there is no room for is left out.
    pub(crate) fn is_leaving_out(&self) -> bool {
        self.leaves_out
    }

    /// Whether what stopped with `why` is left out, and the rest drawn.
    pub(crate) fn leaves_out(&self, why: &DeriveError) -> bool {
        self.leaves_out && matches!(why, DeriveError::OutOfRoom { .. })
    }

    /// The smallest room it would have come as far in.
    pub fn room_needed(&self) -> u64 {
        self.needed
    }

    /// Whether what it keeps is counted.
    pub fn in_a_room(&self) -> bool {
        self.room.is_some()
    }

    /// Counts `bytes` kept (`None`: more than can be counted): [`DeriveError::OutOfRoom`] when they do not fit what is left of
    /// its room. Without a room nothing is counted.
    pub fn hold(&mut self, bytes: Option<u64>) -> Result<(), DeriveError> {
        if self.room.is_some() {
            let bytes = bytes.unwrap_or(u64::MAX);
            self.has_room_for(bytes)?;
            self.held = self.held.saturating_add(bytes);
        }
        Ok(())
    }

    /// Whether what one step takes while it is made, `bytes` of it, fits beside what is kept: [`DeriveError::OutOfRoom`] when it
    /// does not. Nothing is counted: it is gone once the step is done.
    pub fn has_room_for(&mut self, bytes: u64) -> Result<(), DeriveError> {
        let needed = self.held.saturating_add(bytes);
        self.needed = self.needed.max(needed);
        match self.room {
            Some(max) if needed > max => Err(DeriveError::OutOfRoom { needed, max }),
            _ => Ok(()),
        }
    }

    fn cancelled(&self) -> bool {
        self.cancel.is_cancelled() || self.also.is_some_and(CancelToken::is_cancelled)
    }

    /// Charges `steps` before doing them: [`DeriveError::Cancelled`] if the token is set,
    /// [`DeriveError::OverBudget`] if they do not fit what is left (nothing is charged then).
    pub fn spend(&mut self, steps: u64) -> Result<(), DeriveError> {
        if self.cancelled() {
            return Err(DeriveError::Cancelled);
        }
        let max = self.budget.steps();
        match self.spent.checked_add(steps) {
            Some(total) if total <= max => {
                self.spent = total;
                Ok(())
            }
            _ => Err(DeriveError::OverBudget { max }),
        }
    }

    /// Gives back `steps` of a reservation charged by [`Work::spend`] and not used (an operation
    /// that reserved a bound on its work and did less); never below nothing spent.
    pub fn refund(&mut self, steps: u64) {
        self.spent = self.spent.saturating_sub(steps);
    }

    /// [`DeriveError::Cancelled`] if the token is set; charges nothing.
    pub fn check(&self) -> Result<(), DeriveError> {
        if self.cancelled() { Err(DeriveError::Cancelled) } else { Ok(()) }
    }

    /// The steps charged so far.
    pub fn spent(&self) -> u64 {
        self.spent
    }

    pub fn budget(&self) -> Budget {
        self.budget
    }

    pub fn cancel(&self) -> &CancelToken {
        self.cancel
    }

    pub fn report(&self, done: u64, total: u64) {
        self.progress.report(done, total);
    }
}
