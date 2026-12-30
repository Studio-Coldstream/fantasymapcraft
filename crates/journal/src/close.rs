//! The close barrier (§3.5 "Saving and pending work", N5), as a state machine with no UI.
//!
//! A clean close must neither lose a transaction the user made nor wait forever. The design's
//! finite barrier:
//!
//! 1. stop admitting new transactions, and fix the set to wait for: every admitted transaction
//!    that has not ended ([`CloseBarrier::begin`]). Admission is the engine's; it admits nothing
//!    while it holds a barrier. The set never grows, so the barrier is finite;
//! 2. if a stroke is open, wait for pen-up ([`CloseBarrier::pen_up`]: it is sealed, and then waits
//!    like the others), the window staying interactive, or withdraw it if the user chooses "Close
//!    anyway" ([`CloseBarrier::close_anyway`]), the one loss the user chose;
//! 3. wait for every transaction of the set to end ([`CloseBarrier::ended`]): committed, withdrawn
//!    or failed, with progress ([`CloseBarrier::state`]). Cancelling the close
//!    ([`CloseBarrier::cancel`]) resumes editing, with nothing ended by it.
//!
//! Transactions behind the open stroke (a batch an agent sent during the stroke, sequenced after
//! it) cannot commit before it ends; ones before it may end at any time, also while the barrier
//! waits for pen-up. Either way every step ends a stroke or a transaction of the fixed set, so
//! the barrier reaches [`Closing::Done`] after at most one pen-up or "Close anyway" and one end per
//! transaction. It refuses a step that does not fit ([`BarrierError`]): an end of a transaction
//! outside the set, or a commit of the stroke while it is still open.
//!
//! A transaction ends for the barrier when the engine has its outcome: a commit once its group is
//! acknowledged; a withdrawal or failure of a sealed input once its tombstone is
//! ([`crate::Writer::withdraw`]). A transaction left in doubt by a failed commit has not ended
//! until [`crate::Writer::restart`] resolves it.

use std::collections::BTreeSet;
use std::fmt;

use crate::seq::TxId;

/// How a transaction of the barrier's set ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ended {
    Committed,
    Withdrawn,
    Failed,
}

/// Where a close stands.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Closing {
    /// A stroke is open: waiting for pen-up, or for the user to choose "Close anyway".
    PenUp { stroke: TxId },
    /// Waiting for these transactions to end, in admission order.
    Draining { left: Vec<TxId> },
    /// Every transaction of the set ended: the close goes on (final save, §3.5 "close").
    Done,
}

/// A barrier step that does not fit the close.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BarrierError {
    /// The transaction is not one the barrier waits for: admitted after it began, or ended already.
    NotWaiting(TxId),
    /// Pen-up of a transaction that is not the open stroke.
    NotTheOpenStroke(TxId),
    /// A commit of the stroke while it is still open: it commits only after pen-up.
    StrokeStillOpen(TxId),
}

impl fmt::Display for BarrierError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            BarrierError::NotWaiting(tx) => write!(f, "closing: transaction {tx} is not one the close waits for"),
            BarrierError::NotTheOpenStroke(tx) => write!(f, "closing: transaction {tx} is not the open stroke"),
            BarrierError::StrokeStillOpen(tx) => write!(f, "closing: stroke {tx} cannot commit while the pen is down"),
        }
    }
}

impl std::error::Error for BarrierError {}

/// A close in progress: the fixed set of transactions it waits for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CloseBarrier {
    /// The open stroke, until pen-up or its end.
    open: Option<TxId>,
    /// Whether the user chose "Close anyway" for the open stroke.
    abandoned: bool,
    waiting: BTreeSet<TxId>,
    ended: Vec<(TxId, Ended)>,
}

impl CloseBarrier {
    /// Step 1: the close waits for `admitted`, every admitted transaction that has not ended, and
    /// for `open`, the stroke whose pen is down, if one is (one of them or not).
    pub fn begin(admitted: impl IntoIterator<Item = TxId>, open: Option<TxId>) -> Self {
        let waiting = admitted.into_iter().chain(open).collect();
        Self { open, abandoned: false, waiting, ended: Vec::new() }
    }

    pub fn state(&self) -> Closing {
        match self.open {
            Some(stroke) if !self.abandoned => Closing::PenUp { stroke },
            _ if self.waiting.is_empty() => Closing::Done,
            _ => Closing::Draining { left: self.waiting.iter().copied().collect() },
        }
    }

    /// Pen-up: the open stroke is sealed, and now waits to commit like the others.
    pub fn pen_up(&mut self, stroke: TxId) -> Result<(), BarrierError> {
        if self.open != Some(stroke) {
            return Err(BarrierError::NotTheOpenStroke(stroke));
        }
        self.open = None;
        self.abandoned = false;
        Ok(())
    }

    /// "Close anyway": the open stroke, which the engine now withdraws (and reports as
    /// [`Ended::Withdrawn`]); `None` when no stroke is open.
    pub fn close_anyway(&mut self) -> Option<TxId> {
        self.abandoned = self.open.is_some();
        self.open
    }

    /// A transaction of the set ended.
    pub fn ended(&mut self, tx: TxId, how: Ended) -> Result<(), BarrierError> {
        if !self.waiting.contains(&tx) {
            return Err(BarrierError::NotWaiting(tx));
        }
        if self.open == Some(tx) {
            if how == Ended::Committed {
                return Err(BarrierError::StrokeStillOpen(tx));
            }
            self.open = None;
            self.abandoned = false;
        }
        self.waiting.remove(&tx);
        self.ended.push((tx, how));
        Ok(())
    }

    /// The transactions that ended while the barrier waited, in the order they ended.
    pub fn outcomes(&self) -> &[(TxId, Ended)] {
        &self.ended
    }

    /// Cancels the close: editing resumes, and the transactions still waited for (the open stroke
    /// among them, if it is still open) go on as before. Returns them.
    pub fn cancel(self) -> Vec<TxId> {
        self.waiting.into_iter().collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tx(n: u64) -> TxId {
        TxId::new(n).unwrap()
    }

    /// Steps that do not fit are refused and change nothing: an end of a transaction outside the
    /// set or ended already, pen-up of another transaction, a commit of the stroke while it is open.
    #[test]
    fn steps_that_do_not_fit_are_refused() {
        let mut barrier = CloseBarrier::begin([tx(1)], Some(tx(2)));
        let before = barrier.clone();
        assert_eq!(barrier.ended(tx(9), Ended::Committed), Err(BarrierError::NotWaiting(tx(9))));
        assert_eq!(barrier.pen_up(tx(1)), Err(BarrierError::NotTheOpenStroke(tx(1))));
        assert_eq!(barrier.ended(tx(2), Ended::Committed), Err(BarrierError::StrokeStillOpen(tx(2))));
        assert_eq!(barrier, before);
        barrier.ended(tx(1), Ended::Committed).unwrap();
        assert_eq!(barrier.ended(tx(1), Ended::Committed), Err(BarrierError::NotWaiting(tx(1))), "ended once");
    }

    /// Cancelling the close hands back every transaction still waited for, the open stroke too.
    #[test]
    fn cancelling_hands_back_what_is_still_waited_for() {
        let mut barrier = CloseBarrier::begin([tx(1), tx(3)], Some(tx(4)));
        barrier.ended(tx(1), Ended::Committed).unwrap();
        assert_eq!(barrier.cancel(), [tx(3), tx(4)]);
    }
}
