//! The two numbers of a transaction (architecture §2.4): the admission id [`TxId`] and the durable
//! sequence number [`Seq`].

use std::fmt;
use std::num::NonZeroU64;

use crate::JournalError;

/// The **contiguous durable journal sequence**: every record the writer appends gets the next one,
/// so durable records carry `Seq`s with no gaps, across groups, segments and sessions
/// (invariant B, §3.5). A transaction's `CommandId` is the `Seq` of its group's first record.
///
/// [`Seq::ZERO`] is no record's: it is the watermark of a map with no records, and the first record
/// is `Seq::ZERO.next()`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Seq(u64);

impl Seq {
    /// Before the first record: the watermark of a new map.
    pub const ZERO: Seq = Seq(0);

    pub const fn new(value: u64) -> Self {
        Self(value)
    }

    pub const fn get(self) -> u64 {
        self.0
    }

    /// The `Seq` after this one, or `None` when the sequence is exhausted.
    pub fn next(self) -> Option<Seq> {
        self.0.checked_add(1).map(Seq)
    }

    /// The `Seq` `n` records after this one, or `None` when the sequence is exhausted.
    pub fn plus(self, n: u64) -> Option<Seq> {
        self.0.checked_add(n).map(Seq)
    }
}

impl fmt::Display for Seq {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

/// A transaction's **admission id**: assigned when the engine admits it, in admission order, from a
/// counter that never rewinds ([`TxIds`]). A transaction that fails or is withdrawn leaves a gap in
/// `TxId`s and consumes no [`Seq`]. A group of records names the transaction it belongs to, so
/// recovery can restore the counter's floor ([`crate::Recovery::tx_floor`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct TxId(NonZeroU64);

impl TxId {
    /// The id with this value; there is no id 0, which the record format uses for "no transaction".
    pub fn new(value: u64) -> Option<Self> {
        NonZeroU64::new(value).map(Self)
    }

    pub fn get(self) -> u64 {
        self.0.get()
    }
}

impl fmt::Display for TxId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "t{}", self.0)
    }
}

/// Where a journal stands: the last durable `Seq` and the `TxId` floor, the highest admission id
/// that anything durable records. Recovery returns it ([`crate::Recovery::position`]), and
/// [`crate::Writer::start`] continues from it and writes the floor into its segment's session
/// header and its `HEAD`. A checkpoint carries one (its watermark and the floor), and `HEAD` its
/// watermark with the floor at publication ([`crate::Head::replay_from`]), from which
/// [`crate::recover`] starts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Position {
    pub seq: Seq,
    pub tx_floor: Option<TxId>,
}

impl Position {
    /// A new map: no record, no transaction.
    pub const ORIGIN: Position = Position { seq: Seq::ZERO, tx_floor: None };
}

/// The never-rewinding admission counter (§2.4).
///
/// **What "never rewinds" covers.** The floor is durable: every journalled group names its
/// transaction, and every segment starts with a session header carrying the floor at its start, so
/// a recovered floor never falls below an id that any record recovery has read, in this session or
/// an earlier one, refers to, even when the record's group was dropped as incomplete. An id
/// admitted but never journalled (the app stopped before its group was written) is not covered: it
/// may be handed out again after a crash. That is safe because nothing durable refers to it and it
/// was never reported committed; its admission-time seed and provisional ids were never saved. A
/// client that saw it in a pending reply (`Accepted { tx }`) must identify its request by its
/// invocation id, which is what deduplication uses (§3.2), not by the `TxId`. The floor is persisted (in records, and later in
/// checkpoints) and restored on recovery as the highest id seen, so an id that reached the journal is
/// never handed out twice in a map's life.
#[derive(Clone, Debug, Default)]
pub struct TxIds {
    last: Option<TxId>,
}

impl TxIds {
    /// A counter whose next id is above `floor`, the highest id already used (none for a new map).
    pub fn after(floor: Option<TxId>) -> Self {
        Self { last: floor }
    }

    /// Admits a transaction: the next id, above every id this counter or its floor handed out.
    pub fn admit(&mut self) -> Result<TxId, JournalError> {
        let next = self.last.map_or(Some(1), |t| t.get().checked_add(1)).and_then(TxId::new).ok_or(JournalError::Exhausted)?;
        self.last = Some(next);
        Ok(next)
    }

    /// The highest id handed out so far, or the floor.
    pub fn floor(&self) -> Option<TxId> {
        self.last
    }
}
