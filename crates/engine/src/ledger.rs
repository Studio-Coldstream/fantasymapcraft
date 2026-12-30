//! The invocation ledger (architecture §3.2, invariant C): what became of each request a caller
//! named with an `InvocationId`, so a retry never applies an edit twice.
//!
//! **Every outcome is final.** A retry of a committed invocation returns its original outcome; a
//! retry of a failed or withdrawn one returns that failure or withdrawal again, and applies
//! nothing. Trying again takes a new invocation id. A retry while the original is pending attaches
//! to it.
//!
//! **The session's own, backed by the journal's.** This ledger lives as long as the
//! [`crate::Session`] and knows every state (pending, failed, withdrawn). When the map has a recovery
//! folder, every committed invocation is also in the journal's durable ledger (its entry is the
//! first record of the transaction's group, carried into every checkpoint), which the session
//! consults for ids this ledger does not know: a retry in a later process returns the original
//! result and applies nothing. Failures and withdrawals are not durable: after a restart their ids
//! are unknown.
//!
//! **Bounded, never forgetting a pending invocation.** It holds at most its capacity
//! ([`MAX_ENTRIES`] unless the host sets less). To make room, the oldest *settled* entry is dropped,
//! and its id then reports [`InvocationStatus::Unknown`], never "not committed". A pending entry is
//! never dropped: when every entry is pending, a new named invocation is refused
//! ([`ToolError::LedgerFull`]) before it is admitted.

use std::collections::{BTreeMap, VecDeque};

use fantasymapcraft_base::blake3::Hasher;
use fantasymapcraft_base::{CommandId, InvocationId, TxId};
use serde_json::Value;

use crate::error::ToolError;
use crate::tool::Outcome;

/// The most entries the ledger keeps (§3.2).
pub const MAX_ENTRIES: usize = 100_000;

/// The BLAKE3 key-derivation context of parameter fingerprints.
const FINGERPRINT_CONTEXT: &[u8] = b"FantasyMapCraft 2026-11-21 invocation fingerprints.";

/// BLAKE3 of a command id and its parameters in canonical JSON (object keys sorted).
pub(crate) fn fingerprint(tool: &str, params: &Value) -> Result<[u8; 32], ToolError> {
    let json = serde_json::to_vec(params).map_err(|e| ToolError::bad_params(&e.to_string()))?;
    let mut h = Hasher::new_derive_key(FINGERPRINT_CONTEXT);
    h.update(&u64::try_from(tool.len()).unwrap_or(u64::MAX).to_le_bytes()).update(tool.as_bytes()).update(&json);
    Ok(h.finalize())
}

/// What became of an invocation.
#[derive(Clone, Debug, PartialEq)]
pub enum InvocationStatus {
    /// Admitted and not settled yet.
    Pending(TxId),
    Committed(CommandId),
    /// Refused or failed after admission, with the reason.
    Failed(ToolError),
    /// Withdrawn before it committed.
    Cancelled(TxId),
    /// Done without a commit of its own: an undo that withdrew a pending transaction.
    Done,
    /// Never seen, or dropped from the ledger.
    Unknown,
}

#[derive(Clone, Debug)]
enum State {
    Pending(TxId),
    Committed(CommandId, Box<Outcome>),
    Failed(ToolError),
    Cancelled(TxId),
    Done(Box<Outcome>),
}

#[derive(Clone, Debug)]
struct Entry {
    fingerprint: [u8; 32],
    state: State,
}

/// What a resubmission comes to.
#[derive(Debug)]
pub(crate) enum Seen {
    /// Not in the ledger: run it.
    Fresh,
    /// Committed (or done without a commit): return the original outcome, apply nothing.
    Committed(Box<Outcome>),
    /// Failed or withdrawn: return that again, apply nothing.
    Refused(ToolError),
    /// Still pending: attach to it.
    Pending(TxId),
}

/// See the [module](self) docs.
#[derive(Clone, Debug)]
pub(crate) struct Ledger {
    capacity: usize,
    entries: BTreeMap<InvocationId, Entry>,
    /// Settled ids, oldest first: the only ones that may be dropped.
    settled: VecDeque<InvocationId>,
}

impl Default for Ledger {
    fn default() -> Self {
        Ledger::with_capacity(MAX_ENTRIES)
    }
}

impl Ledger {
    /// A ledger of at most `capacity` entries (1 to [`MAX_ENTRIES`]).
    pub(crate) fn with_capacity(capacity: usize) -> Ledger {
        Ledger { capacity: capacity.clamp(1, MAX_ENTRIES), entries: BTreeMap::new(), settled: VecDeque::new() }
    }

    /// What `id` with parameters `fingerprint` comes to; refused when the id was used with other
    /// parameters.
    pub(crate) fn seen(&self, id: &InvocationId, fingerprint: &[u8; 32]) -> Result<Seen, ToolError> {
        let Some(e) = self.entries.get(id) else { return Ok(Seen::Fresh) };
        if e.fingerprint != *fingerprint {
            return Err(ToolError::InvocationReused { invocation: crate::error::echo(id.as_str()) });
        }
        Ok(match &e.state {
            State::Committed(_, outcome) | State::Done(outcome) => Seen::Committed(outcome.clone()),
            State::Pending(tx) => Seen::Pending(*tx),
            State::Failed(error) => Seen::Refused(error.clone()),
            State::Cancelled(tx) => Seen::Refused(ToolError::Withdrawn { tx: tx.get() }),
        })
    }

    pub(crate) fn status(&self, id: &InvocationId) -> InvocationStatus {
        match self.entries.get(id).map(|e| &e.state) {
            None => InvocationStatus::Unknown,
            Some(State::Pending(tx)) => InvocationStatus::Pending(*tx),
            Some(State::Committed(c, _)) => InvocationStatus::Committed(*c),
            Some(State::Failed(e)) => InvocationStatus::Failed(e.clone()),
            Some(State::Cancelled(tx)) => InvocationStatus::Cancelled(*tx),
            Some(State::Done(_)) => InvocationStatus::Done,
        }
    }

    /// `Ok` if a new id can be recorded: there is room, or a settled entry to drop for it.
    pub(crate) fn check_room(&self) -> Result<(), ToolError> {
        if self.entries.len() < self.capacity || !self.settled.is_empty() {
            Ok(())
        } else {
            Err(ToolError::LedgerFull { max: u32::try_from(self.capacity).unwrap_or(u32::MAX) })
        }
    }

    /// Records `state` for `key`: a new id takes room (dropping the oldest settled entries); a
    /// settled entry joins the droppable ones.
    fn set(&mut self, key: &InvocationKey, state: State) {
        let settles = !matches!(state, State::Pending(_));
        let was_pending = match self.entries.insert(key.id.clone(), Entry { fingerprint: key.fingerprint, state }) {
            None => {
                while self.entries.len() > self.capacity {
                    let Some(old) = self.settled.pop_front() else { break };
                    self.entries.remove(&old);
                }
                true
            }
            Some(old) => matches!(old.state, State::Pending(_)),
        };
        if settles && was_pending {
            self.settled.push_back(key.id.clone());
        }
    }

    pub(crate) fn pending(&mut self, key: &InvocationKey, tx: TxId) {
        self.set(key, State::Pending(tx));
    }

    pub(crate) fn committed(&mut self, key: &InvocationKey, command: CommandId, outcome: &Outcome) {
        self.set(key, State::Committed(command, Box::new(outcome.clone())));
    }

    pub(crate) fn failed(&mut self, key: &InvocationKey, error: &ToolError) {
        self.set(key, State::Failed(error.clone()));
    }

    /// `key` was done at once, with `outcome`, without a transaction of its own.
    pub(crate) fn done(&mut self, key: &InvocationKey, outcome: &Outcome) {
        self.set(key, State::Done(Box::new(outcome.clone())));
    }

    pub(crate) fn cancelled(&mut self, key: &InvocationKey, tx: TxId) {
        self.set(key, State::Cancelled(tx));
    }
}

/// An invocation id with its parameters' fingerprint.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct InvocationKey {
    pub id: InvocationId,
    pub fingerprint: [u8; 32],
}
