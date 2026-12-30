//! The journal's **books** (§3.2, §3.5 invariant C, §3.6): the **invocation ledger**, which maps
//! each committed invocation id to its result, and the **sealed inputs** of long edits, with the
//! invocation each was sealed for and how each one ended.
//!
//! **Where they live.** Every entry is a record of a reserved kind, in the same journal and the
//! same group commits as everything else, so it shares the contiguous `Seq` and the fencing:
//!
//! - a **ledger entry** ([`Kind::INVOCATION`]) is the first record of the group of the transaction
//!   it records, so the entry is durable exactly when the transaction is, and its `Seq` is the
//!   transaction's `CommandId`;
//! - a **sealed input** ([`Kind::SEALED_INPUT`]) is a group of its own, of the input's
//!   transaction, appended at seal, with its invocation's id and fingerprint: until the transaction
//!   ends, a retry of that invocation attaches to it;
//! - a **tombstone** ([`Kind::INPUT_TERMINAL`]) is a group of its own, of the input's transaction,
//!   appended when the input is withdrawn or fails. A commit is recognised by any other group of the
//!   same transaction, as the design recognises it by the ledger header's `TxId`.
//!
//! Recovery checks each such record's shape and place (a misplaced or malformed one stops it, like
//! a torn record, [`crate::Torn::BadBooks`]). A checkpoint carries the books as they were at its
//! watermark, in a versioned section beside the caller's payload in the checkpoint file: the
//! ledger, and only the inputs that were unfinished at the watermark, with their invocations. So
//! rotation never forgets an invocation whose segment it retired, committed or still unfinished,
//! and a finished input is compacted away.
//!
//! **Lifetime (§3.2).** An entry is kept for the life of the map's recovery folder, plus 24 hours
//! after a clean close; only the count expires entries within the folder's life: beyond
//! [`MAX_LEDGER_ENTRIES`] (100,000) the oldest (lowest `CommandId`) is dropped, [`Ledger::forgotten`]
//! then says so, and the status of an id the ledger does not hold turns from
//! [`InvocationStatus::NotCommitted`] to [`InvocationStatus::Unknown`], never "not committed". The
//! 24 hours after a clean close belong to the close procedure, which will keep the encoded ledger
//! as a small file when it deletes the folder; it is not built yet.
//!
//! **Memory, bounded by structure.** Each entry's fields are bounded: the id
//! ([`MAX_INVOCATION_ID`], 128 bytes), the fingerprint ([`MAX_FINGERPRINT`], 64 bytes; a blake3
//! digest is 32) and the outcome the ledger retains ([`MAX_RETAINED_OUTCOME`], 512 bytes). A larger
//! outcome is kept as [`Outcome::Elided`] (its length and a check value): the invocation is still
//! remembered as committed, so a retry is never applied again; it only does not get the result
//! back. So one entry takes at most [`MAX_ENTRY_COST`] = 1 + 128 (id) + 8 (`CommandId`) + 8
//! (`TxId`) + 1 + 64 (fingerprint) + 1 + 4 + 512 (outcome) = 727 encoded bytes, and the whole
//! ledger at most 100,000 × 727 = 72,700,000 bytes (69.3 MiB, [`MAX_LEDGER_BYTES`]), plus the maps'
//! own overhead in memory.
//!
//! Unfinished inputs are bounded by [`MAX_UNFINISHED_BYTES`] encoded bytes: a seal past it is
//! refused. So every checkpoint's books section is bounded too, and reading one checks each bound
//! before it copies a field.

use std::collections::BTreeMap;
use std::fmt;

use crate::codec::{Decoder, Encoder};
use crate::crc::Crc32c;
use crate::record::{Kind, MAX_PAYLOAD, Torn};
use crate::recover::RecoveredGroup;
use crate::seq::{Seq, TxId};
use crate::writer::GroupSpan;

/// The longest invocation id, in bytes.
pub const MAX_INVOCATION_ID: usize = 128;

/// The longest parameter fingerprint, in bytes.
pub const MAX_FINGERPRINT: usize = 64;

/// The longest outcome summary the ledger retains, in bytes; a longer one is
/// [`Outcome::Elided`].
pub const MAX_RETAINED_OUTCOME: usize = 512;

/// The most entries the ledger keeps (§3.2); beyond it the oldest are dropped.
pub const MAX_LEDGER_ENTRIES: usize = 100_000;

/// The most encoded bytes of an outcome: a tag, then a retained one's length and bytes or an
/// elided one's length and check value.
const MAX_OUTCOME_COST: usize = 1 + 4 + MAX_RETAINED_OUTCOME;

/// The most encoded bytes of one ledger entry, with its id.
pub const MAX_ENTRY_COST: usize = 1 + MAX_INVOCATION_ID + 8 + 8 + 1 + MAX_FINGERPRINT + MAX_OUTCOME_COST;

/// The most encoded bytes of a full ledger: not a bound that drops entries (only the count does),
/// a consequence of the per-entry bounds.
pub const MAX_LEDGER_BYTES: usize = MAX_LEDGER_ENTRIES * MAX_ENTRY_COST;

/// The longest reason a failed input's tombstone carries, in bytes.
pub const MAX_REASON: usize = 4096;

/// The most encoded bytes of unfinished sealed inputs; a seal past it is refused.
pub const MAX_UNFINISHED_BYTES: usize = 256 * 1024 * 1024;

/// The version of the books section of a checkpoint.
const VERSION: u32 = 1;

/// The bytes of a books section around its entries and inputs: version, forgotten, two counts.
const SECTION_OVERHEAD: usize = 4 + 8 + 4 + 4;

/// The largest books section of a checkpoint.
pub(crate) const MAX_BOOKS: usize = SECTION_OVERHEAD + MAX_LEDGER_BYTES + MAX_UNFINISHED_BYTES;

/// The bytes a sealed input's record payload holds besides the input: its invocation's id and
/// fingerprint.
const SEAL_OVERHEAD: usize = 1 + MAX_INVOCATION_ID + 1 + MAX_FINGERPRINT;

/// The largest input one seal takes: what fits in one record with its invocation.
pub const MAX_INPUT: usize = MAX_PAYLOAD - SEAL_OVERHEAD;

/// The id a caller gives an invocation (§3.2): what deduplication keys on, opaque to the journal
/// (a UUID from the GUI, a client's request id). 1 to [`MAX_INVOCATION_ID`] bytes.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct InvocationId(Vec<u8>);

impl InvocationId {
    /// The id with these bytes, or `None` if there are none or more than [`MAX_INVOCATION_ID`].
    pub fn new(bytes: impl Into<Vec<u8>>) -> Option<Self> {
        let bytes = bytes.into();
        (1..=MAX_INVOCATION_ID).contains(&bytes.len()).then_some(Self(bytes))
    }

    pub fn as_bytes(&self) -> &[u8] {
        &self.0
    }
}

impl fmt::Debug for InvocationId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "InvocationId({self})")
    }
}

impl fmt::Display for InvocationId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&String::from_utf8_lossy(&self.0))
    }
}

/// An invocation's identity: its id and the fingerprint of its canonical parameters (at most
/// [`MAX_FINGERPRINT`] bytes), which the journal compares byte for byte. A long edit is sealed with
/// one ([`crate::Writer::seal`]), so a retry attaches to it before it commits.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InvocationKey {
    pub id: InvocationId,
    pub fingerprint: Vec<u8>,
}

/// An invocation as the caller submits it with its transaction ([`crate::Writer::invoke`]): its
/// identity, and the summary of its result that a retry gets back. The journal never reads the
/// outcome; it retains up to [`MAX_RETAINED_OUTCOME`] bytes of it, and elides a longer one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Invocation {
    pub id: InvocationId,
    pub fingerprint: Vec<u8>,
    pub outcome: Vec<u8>,
}

/// A committed invocation's result, as the ledger keeps it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// The outcome summary, whole: at most [`MAX_RETAINED_OUTCOME`] bytes.
    Retained(Vec<u8>),
    /// "Result not retained": the summary was longer than [`MAX_RETAINED_OUTCOME`]. The invocation
    /// is committed all the same, and a retry is never applied again. `len` is its length and
    /// `digest` its CRC-32C, a check value to tell results apart, not a cryptographic digest.
    Elided { len: u64, digest: u32 },
}

const RETAINED: u8 = 0;
const ELIDED: u8 = 1;

impl Outcome {
    /// How the ledger keeps the outcome summary `full`.
    pub fn of(full: &[u8]) -> Outcome {
        if full.len() <= MAX_RETAINED_OUTCOME {
            return Outcome::Retained(full.to_vec());
        }
        let mut crc = Crc32c::new();
        crc.update(full);
        Outcome::Elided { len: u64::try_from(full.len()).unwrap_or(u64::MAX), digest: crc.finish() }
    }

    /// The summary, if the ledger retained it.
    pub fn retained(&self) -> Option<&[u8]> {
        match self {
            Outcome::Retained(bytes) => Some(bytes),
            Outcome::Elided { .. } => None,
        }
    }

    /// Tag 0, then the length (u32) and the bytes; or tag 1, then the length (u64) and the
    /// CRC-32C (u32).
    fn encode(&self, out: &mut Encoder) {
        match self {
            Outcome::Retained(bytes) => {
                out.u8(RETAINED);
                out.long(bytes);
            }
            Outcome::Elided { len, digest } => {
                out.u8(ELIDED);
                out.u64(*len);
                out.u32(*digest);
            }
        }
    }

    /// The outcome, borrowed from `d` until the caller copies it: an elided one must really have
    /// been too long to retain.
    fn decode<'a>(d: &mut Decoder<'a>) -> Option<Borrowed<'a>> {
        match d.u8()? {
            RETAINED => d.long(MAX_RETAINED_OUTCOME).map(Borrowed::Retained),
            ELIDED => {
                let len = d.u64()?;
                let digest = d.u32()?;
                (len > MAX_RETAINED_OUTCOME as u64).then_some(Borrowed::Elided { len, digest })
            }
            _ => None,
        }
    }
}

/// An outcome read but not copied yet.
enum Borrowed<'a> {
    Retained(&'a [u8]),
    Elided { len: u64, digest: u32 },
}

impl Borrowed<'_> {
    fn cost(&self) -> usize {
        1 + match self {
            Borrowed::Retained(bytes) => 4 + bytes.len(),
            Borrowed::Elided { .. } => 8 + 4,
        }
    }

    fn to_owned(&self) -> Outcome {
        match self {
            Borrowed::Retained(bytes) => Outcome::Retained(bytes.to_vec()),
            Borrowed::Elided { len, digest } => Outcome::Elided { len: *len, digest: *digest },
        }
    }
}

/// A committed invocation, as the ledger remembers it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LedgerEntry {
    /// The transaction's `CommandId`: the `Seq` of its group's first record, this entry.
    pub command: Seq,
    pub tx: Option<TxId>,
    pub fingerprint: Vec<u8>,
    /// The result a retry gets back, or the mark that it was not retained.
    pub outcome: Outcome,
}

/// The bytes an entry takes in a books section, with its id: at most [`MAX_ENTRY_COST`].
fn entry_cost(id: &[u8], fingerprint: &[u8], outcome_cost: usize) -> usize {
    1 + id.len() + 8 + 8 + 1 + fingerprint.len() + outcome_cost
}

/// What is known about an invocation id (§3.2 `invocation.status`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum InvocationStatus {
    /// Committed: durable. Its entry's outcome is the original result, or
    /// [`Outcome::Elided`] ("committed, result not retained"); either way a retry is never applied
    /// again.
    Committed(LedgerEntry),
    /// Submitted to this writer and not committed yet: its transaction's group, or the seal of its
    /// input.
    Pending(GroupSpan),
    /// Its group commit failed: it may or may not be durable until [`crate::Writer::restart`] (or
    /// the next recovery) resolves it by its presence.
    InDoubt(GroupSpan),
    /// Pending: the input of its transaction `tx` is sealed and durable, and the transaction has
    /// not committed, been withdrawn or failed. A retry attaches to `tx`.
    Sealed(TxId),
    /// Not in the books, whose ledger has forgotten nothing: no durable record of it exists. For an
    /// id that was in doubt, it was lost.
    NotCommitted,
    /// Not in the books, whose ledger has dropped old entries for its bound: it may have committed
    /// long ago. Never reported as not committed.
    Unknown,
}

/// The invocation ledger: invocation id → its committed result, for the newest
/// [`MAX_LEDGER_ENTRIES`] ids.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Ledger {
    by_command: BTreeMap<Seq, (InvocationId, LedgerEntry)>,
    by_id: BTreeMap<InvocationId, Seq>,
    /// The `CommandId` of the newest entry dropped for the bound.
    forgotten: Option<Seq>,
}

impl Ledger {
    pub fn get(&self, id: &InvocationId) -> Option<&LedgerEntry> {
        let command = self.by_id.get(id)?;
        self.by_command.get(command).map(|(_, entry)| entry)
    }

    /// The status of `id` as far as the ledger knows: committed, or else not committed or unknown.
    pub fn status(&self, id: &InvocationId) -> InvocationStatus {
        match (self.get(id), self.forgotten) {
            (Some(entry), _) => InvocationStatus::Committed(entry.clone()),
            (None, None) => InvocationStatus::NotCommitted,
            (None, Some(_)) => InvocationStatus::Unknown,
        }
    }

    /// The entries, oldest first.
    pub fn iter(&self) -> impl Iterator<Item = (&InvocationId, &LedgerEntry)> {
        self.by_command.values().map(|(id, entry)| (id, entry))
    }

    pub fn len(&self) -> usize {
        self.by_command.len()
    }

    pub fn is_empty(&self) -> bool {
        self.by_command.is_empty()
    }

    /// The `CommandId` of the newest entry dropped for the bound, if any was.
    pub fn forgotten(&self) -> Option<Seq> {
        self.forgotten
    }

    /// Records `entry`, then drops the oldest entries while the ledger holds more than
    /// [`MAX_LEDGER_ENTRIES`]. An id already present (only when replay meets an id the journal
    /// accepted again after forgetting it, which cannot happen within the bound) keeps its newer
    /// entry.
    fn insert(&mut self, id: InvocationId, entry: LedgerEntry) {
        if let Some(old) = self.by_id.remove(&id) {
            self.by_command.remove(&old);
        }
        self.by_id.insert(id.clone(), entry.command);
        self.by_command.insert(entry.command, (id, entry));
        while self.by_command.len() > MAX_LEDGER_ENTRIES {
            let Some((command, (id, _))) = self.by_command.pop_first() else {
                break;
            };
            self.by_id.remove(&id);
            self.forgotten = self.forgotten.max(Some(command));
        }
    }

    /// The ledger as it was at `watermark`: its entries up to it.
    fn at(&self, watermark: Seq) -> Ledger {
        let mut out = Ledger { forgotten: self.forgotten, ..Ledger::default() };
        for (command, (id, entry)) in self.by_command.range(..=watermark) {
            out.by_id.insert(id.clone(), *command);
            out.by_command.insert(*command, (id.clone(), entry.clone()));
        }
        out
    }
}

/// A long edit's complete input, logged when it was sealed (§3.6 "Sealed-input tail").
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SealedInput {
    /// The input's transaction.
    pub tx: TxId,
    /// The `Seq` of its record.
    pub sealed: Seq,
    /// The invocation it was sealed for, if the caller gave one: until the transaction ends a retry
    /// of it attaches to `tx`, and re-applying the input after recovery under this id keeps a
    /// client's retry deduplicated.
    pub invocation: Option<InvocationKey>,
    pub input: Vec<u8>,
}

/// The most bytes a sealed input takes in a books section beside its `input`
/// ([`MAX_UNFINISHED_BYTES`] counts them).
pub const INPUT_COST: usize = 8 + 8 + 1 + MAX_INVOCATION_ID + 1 + MAX_FINGERPRINT + 4;

/// The bytes a sealed input takes in a books section.
fn input_cost(invocation: Option<&InvocationKey>, input_len: usize) -> usize {
    let (id, fingerprint) = invocation.map_or((0, 0), |k| (k.id.0.len(), k.fingerprint.len()));
    8 + 8 + 1 + id + 1 + fingerprint + 4 + input_len
}

impl SealedInput {
    pub(crate) fn cost(&self) -> usize {
        input_cost(self.invocation.as_ref(), self.input.len())
    }
}

/// How a sealed input ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Settlement {
    /// A group of its transaction committed.
    Committed,
    /// Withdrawn (cancelled): never applied, never offered again.
    Withdrawn,
    /// Refused, with the caller's reason (at most [`MAX_REASON`] bytes): never applied, never
    /// offered again.
    Failed(Vec<u8>),
}

/// The sealed inputs: the unfinished ones, which recovery offers again and whose invocations a
/// retry attaches to, and those settled since the last checkpoint, kept until a checkpoint covers
/// their settlement.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Inputs {
    by_tx: BTreeMap<TxId, (SealedInput, Option<(Seq, Settlement)>)>,
    /// The unfinished inputs' invocations.
    by_invocation: BTreeMap<InvocationId, TxId>,
    /// The encoded bytes of the unfinished ones.
    unfinished_bytes: usize,
}

impl Inputs {
    /// The unfinished inputs, sealed and neither committed, withdrawn nor failed, in `TxId` order:
    /// what recovery offers for re-application (never applies silently, §3.5 step 3).
    pub fn unfinished(&self) -> impl Iterator<Item = &SealedInput> {
        self.by_tx.values().filter(|(_, settled)| settled.is_none()).map(|(input, _)| input)
    }

    /// The unfinished input of `tx`, if it has one.
    pub fn get(&self, tx: TxId) -> Option<&SealedInput> {
        self.by_tx.get(&tx).filter(|(_, settled)| settled.is_none()).map(|(input, _)| input)
    }

    /// The unfinished input sealed for invocation `id`, if there is one.
    pub fn of_invocation(&self, id: &InvocationId) -> Option<&SealedInput> {
        self.by_invocation.get(id).and_then(|tx| self.get(*tx))
    }

    /// How the input of `tx` ended, while the books still hold it: until a checkpoint after its
    /// settlement compacts it away.
    pub fn settlement(&self, tx: TxId) -> Option<&Settlement> {
        self.by_tx.get(&tx).and_then(|(_, settled)| settled.as_ref()).map(|(_, how)| how)
    }

    /// The encoded bytes of the unfinished inputs, at most [`MAX_UNFINISHED_BYTES`].
    pub fn unfinished_bytes(&self) -> usize {
        self.unfinished_bytes
    }

    /// Whether the books hold an input for `tx`, unfinished or settled.
    pub(crate) fn knows(&self, tx: TxId) -> bool {
        self.by_tx.contains_key(&tx)
    }

    fn seal(&mut self, input: SealedInput) {
        self.unfinished_bytes = self.unfinished_bytes.saturating_add(input.cost());
        if let Some(key) = &input.invocation {
            self.by_invocation.insert(key.id.clone(), input.tx);
        }
        self.by_tx.insert(input.tx, (input, None));
    }

    /// Settles the unfinished input of `tx`, if it has one, at `at`: its invocation is no longer
    /// pending through it.
    fn settle(&mut self, tx: TxId, at: Seq, how: Settlement) {
        if let Some((input, settled @ None)) = self.by_tx.get_mut(&tx) {
            self.unfinished_bytes = self.unfinished_bytes.saturating_sub(input.cost());
            if let Some(key) = &input.invocation {
                self.by_invocation.remove(&key.id);
            }
            *settled = Some((at, how));
        }
    }

    /// The inputs that were unfinished at `watermark`: sealed at or before it and not settled by it.
    fn at(&self, watermark: Seq) -> Inputs {
        let mut out = Inputs::default();
        for (input, settled) in self.by_tx.values() {
            if input.sealed <= watermark && settled.as_ref().is_none_or(|(at, _)| *at > watermark) {
                out.seal(input.clone());
            }
        }
        out
    }

    /// Drops the inputs settled at or before `watermark`: a durable checkpoint there no longer
    /// carries them, and nothing after it refers to them.
    fn prune(&mut self, watermark: Seq) {
        self.by_tx.retain(|_, (_, settled)| settled.as_ref().is_none_or(|(at, _)| *at > watermark));
    }
}

/// The bounds a books section is read within.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Limits {
    pub entries: usize,
    pub ledger_bytes: usize,
    pub unfinished_bytes: usize,
}

impl Limits {
    /// The journal's own bounds.
    pub(crate) const BOOKS: Limits = Limits { entries: MAX_LEDGER_ENTRIES, ledger_bytes: MAX_LEDGER_BYTES, unfinished_bytes: MAX_UNFINISHED_BYTES };
}

/// The journal's books: the invocation ledger and the sealed inputs.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Books {
    ledger: Ledger,
    inputs: Inputs,
}

impl Books {
    pub fn ledger(&self) -> &Ledger {
        &self.ledger
    }

    pub fn inputs(&self) -> &Inputs {
        &self.inputs
    }

    /// Takes in an acknowledged (or recovered) group's effect.
    pub(crate) fn apply(&mut self, span: GroupSpan, effect: &Effect) {
        match (effect, span.tx) {
            (Effect::Plain, Some(tx)) => self.inputs.settle(tx, span.first, Settlement::Committed),
            (Effect::Plain, None) => {}
            (Effect::Invoked(id, entry), tx) => {
                self.ledger.insert(id.clone(), entry.clone());
                if let Some(tx) = tx {
                    self.inputs.settle(tx, span.first, Settlement::Committed);
                }
            }
            (Effect::Seal(input), _) => self.inputs.seal(input.clone()),
            (Effect::Terminal(how), Some(tx)) => self.inputs.settle(tx, span.first, how.clone()),
            (Effect::Terminal(_), None) => {}
        }
    }

    /// The books as they were at `watermark`: what a checkpoint there carries.
    pub(crate) fn at(&self, watermark: Seq) -> Books {
        Books { ledger: self.ledger.at(watermark), inputs: self.inputs.at(watermark) }
    }

    /// Compacts what a durable checkpoint at `watermark` made unnecessary.
    pub(crate) fn prune(&mut self, watermark: Seq) {
        self.inputs.prune(watermark);
    }

    /// The books section of a checkpoint:
    ///
    /// ```text
    /// version u32 (1) | forgotten CommandId u64 (0 for none)
    /// entry count u32, then per entry, oldest first:
    ///     id (u8 length, bytes) | CommandId u64 | TxId u64 (0 for none)
    ///     | fingerprint (u8 length, bytes) | outcome (tag u8: 0, u32 length, bytes; or 1, length
    ///       u64, CRC-32C u32)
    /// input count u32, then per unfinished input, in TxId order:
    ///     TxId u64 | sealed Seq u64 | invocation id (u8 length, 0 for none; bytes)
    ///     | fingerprint (u8 length, bytes) | input (u32 length, bytes)
    /// ```
    pub(crate) fn encode(&self) -> Vec<u8> {
        let mut out = Encoder::plain();
        out.u32(VERSION);
        out.u64(self.ledger.forgotten.map_or(0, Seq::get));
        out.u32(u32::try_from(self.ledger.len()).unwrap_or(u32::MAX));
        for (id, entry) in self.ledger.iter() {
            out.short(&id.0);
            out.u64(entry.command.get());
            out.u64(entry.tx.map_or(0, TxId::get));
            out.short(&entry.fingerprint);
            entry.outcome.encode(&mut out);
        }
        let unfinished: Vec<&SealedInput> = self.inputs.unfinished().collect();
        out.u32(u32::try_from(unfinished.len()).unwrap_or(u32::MAX));
        for input in unfinished {
            out.u64(input.tx.get());
            out.u64(input.sealed.get());
            encode_key(&mut out, input.invocation.as_ref());
            out.long(&input.input);
        }
        out.into_bytes()
    }

    /// The books section `bytes` of a checkpoint at `watermark`, if it is one this version wrote
    /// and holds together within the journal's bounds.
    pub(crate) fn decode(bytes: &[u8], watermark: Seq) -> Option<Books> {
        Self::decode_within(bytes, watermark, Limits::BOOKS)
    }

    /// [`Books::decode`] within `limits`: at most `limits.entries` entries and
    /// `limits.ledger_bytes` of them, unfinished inputs of at most `limits.unfinished_bytes`; each
    /// bound is checked before the field that would cross it is copied. Entries come in `CommandId`
    /// order with distinct ids, all after the forgotten one and at or before the watermark; inputs
    /// in `TxId` order, sealed at or before it, with distinct invocations.
    pub(crate) fn decode_within(bytes: &[u8], watermark: Seq, limits: Limits) -> Option<Books> {
        let mut d = Decoder::body(bytes);
        if d.u32()? != VERSION {
            return None;
        }
        let forgotten = Some(Seq::new(d.u64()?)).filter(|s| *s > Seq::ZERO);
        let mut books = Books { ledger: Ledger { forgotten, ..Ledger::default() }, inputs: Inputs::default() };
        let entries = usize::try_from(d.u32()?).ok().filter(|&n| n <= limits.entries)?;
        let mut floor = forgotten.unwrap_or(Seq::ZERO);
        let mut ledger_bytes = 0usize;
        for _ in 0..entries {
            let id = d.short(MAX_INVOCATION_ID)?;
            let command = Seq::new(d.u64()?);
            let tx = TxId::new(d.u64()?);
            let fingerprint = d.short(MAX_FINGERPRINT)?;
            let outcome = Outcome::decode(&mut d)?;
            ledger_bytes = ledger_bytes.checked_add(entry_cost(id, fingerprint, outcome.cost()))?;
            if ledger_bytes > limits.ledger_bytes || command <= floor || command > watermark {
                return None;
            }
            let id = InvocationId::new(id)?;
            if books.ledger.by_id.contains_key(&id) {
                return None;
            }
            floor = command;
            let entry = LedgerEntry { command, tx, fingerprint: fingerprint.to_vec(), outcome: outcome.to_owned() };
            books.ledger.by_id.insert(id.clone(), command);
            books.ledger.by_command.insert(command, (id, entry));
        }
        let inputs = usize::try_from(d.u32()?).ok()?;
        let mut last_tx = None;
        for _ in 0..inputs {
            let tx = TxId::new(d.u64()?)?;
            let sealed = Seq::new(d.u64()?);
            let invocation = decode_key(&mut d)?;
            let input = d.long(MAX_INPUT)?;
            let bytes = books.inputs.unfinished_bytes.checked_add(input_cost(invocation.as_ref(), input.len()))?;
            if bytes > limits.unfinished_bytes || Some(tx) <= last_tx || sealed == Seq::ZERO || sealed > watermark {
                return None;
            }
            if invocation.as_ref().is_some_and(|k| books.inputs.by_invocation.contains_key(&k.id)) {
                return None;
            }
            last_tx = Some(tx);
            books.inputs.seal(SealedInput { tx, sealed, invocation, input: input.to_vec() });
        }
        d.is_done().then_some(books)
    }
}

/// An optional invocation key: id (u8 length, 0 for none; bytes) | fingerprint (u8 length, bytes;
/// empty for none).
fn encode_key(out: &mut Encoder, key: Option<&InvocationKey>) {
    out.short(key.map_or(&[][..], |k| &k.id.0));
    out.short(key.map_or(&[][..], |k| &k.fingerprint));
}

fn decode_key(d: &mut Decoder<'_>) -> Option<Option<InvocationKey>> {
    let id = d.short(MAX_INVOCATION_ID)?;
    let fingerprint = d.short(MAX_FINGERPRINT)?;
    match id {
        [] => fingerprint.is_empty().then_some(None),
        id => Some(Some(InvocationKey { id: InvocationId::new(id)?, fingerprint: fingerprint.to_vec() })),
    }
}

/// What a group does to the books.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Effect {
    /// Only the caller's records: a commit of its transaction, if it has one.
    Plain,
    /// A ledger entry and the caller's records: a commit that records its invocation.
    Invoked(InvocationId, LedgerEntry),
    /// A sealed input.
    Seal(SealedInput),
    /// A sealed input's tombstone: never [`Settlement::Committed`].
    Terminal(Settlement),
}

impl Effect {
    /// The effect of a whole group read back, if its books' records are well formed and in place:
    /// a ledger entry only first, a sealed input or tombstone only alone and with a transaction, and
    /// no other reserved kind.
    pub(crate) fn of(group: &RecoveredGroup) -> Result<Effect, Torn> {
        let (first, rest) = group.records.split_first().ok_or(Torn::BadBooks)?;
        if rest.iter().any(|r| r.kind.is_reserved()) {
            return Err(Torn::BadBooks);
        }
        let alone = |tx: Option<TxId>| tx.filter(|_| rest.is_empty()).ok_or(Torn::BadBooks);
        match first.kind {
            Kind::INVOCATION => {
                let (key, outcome) = decode_invocation(&first.payload).ok_or(Torn::BadBooks)?;
                let entry = LedgerEntry { command: first.seq, tx: group.tx, fingerprint: key.fingerprint, outcome };
                Ok(Effect::Invoked(key.id, entry))
            }
            Kind::SEALED_INPUT => {
                let tx = alone(group.tx)?;
                let (invocation, input) = decode_seal(&first.payload).ok_or(Torn::BadBooks)?;
                Ok(Effect::Seal(SealedInput { tx, sealed: first.seq, invocation, input }))
            }
            Kind::INPUT_TERMINAL => {
                alone(group.tx)?;
                Ok(Effect::Terminal(decode_terminal(&first.payload).ok_or(Torn::BadBooks)?))
            }
            kind if kind.is_reserved() => Err(Torn::BadBooks),
            _ => Ok(Effect::Plain),
        }
    }
}

/// A ledger entry's record payload: id (u8 length, bytes) | fingerprint (u8 length, bytes) |
/// outcome (as in the books section). The caller checked the bounds.
pub(crate) fn invocation_payload(id: &InvocationId, fingerprint: &[u8], outcome: &Outcome) -> Vec<u8> {
    let mut out = Encoder::plain();
    out.short(&id.0);
    out.short(fingerprint);
    outcome.encode(&mut out);
    out.into_bytes()
}

fn decode_invocation(payload: &[u8]) -> Option<(InvocationKey, Outcome)> {
    let mut d = Decoder::body(payload);
    let id = InvocationId::new(d.short(MAX_INVOCATION_ID)?)?;
    let fingerprint = d.short(MAX_FINGERPRINT)?.to_vec();
    let outcome = Outcome::decode(&mut d)?.to_owned();
    d.is_done().then_some((InvocationKey { id, fingerprint }, outcome))
}

/// A sealed input's record payload: its invocation (id: u8 length, 0 for none, bytes; fingerprint:
/// u8 length, bytes) | the input, to the end of the record.
pub(crate) fn seal_payload(invocation: Option<&InvocationKey>, input: &[u8]) -> Vec<u8> {
    let mut out = Encoder::plain();
    encode_key(&mut out, invocation);
    out.bytes(input);
    out.into_bytes()
}

fn decode_seal(payload: &[u8]) -> Option<(Option<InvocationKey>, Vec<u8>)> {
    let mut d = Decoder::body(payload);
    let invocation = decode_key(&mut d)?;
    Some((invocation, d.rest().to_vec()))
}

const WITHDRAWN: u8 = 0;
const FAILED: u8 = 1;

/// A tombstone's record payload: 0 (withdrawn), or 1 (failed) and the reason, to the end of the
/// record. The caller checked the reason's bound and that `how` is not a commit.
pub(crate) fn terminal_payload(how: &Settlement) -> Vec<u8> {
    match how {
        Settlement::Failed(reason) => [&[FAILED][..], reason].concat(),
        Settlement::Withdrawn | Settlement::Committed => vec![WITHDRAWN],
    }
}

fn decode_terminal(payload: &[u8]) -> Option<Settlement> {
    match payload.split_first()? {
        (&WITHDRAWN, []) => Some(Settlement::Withdrawn),
        (&FAILED, reason) if reason.len() <= MAX_REASON => Some(Settlement::Failed(reason.to_vec())),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use fantasymapcraft_base::io::{IoRefusal, Source};

    use super::*;
    use crate::checkpoint::Checkpoint;
    use crate::seq::Position;

    fn id(s: &str) -> InvocationId {
        InvocationId::new(s.as_bytes()).unwrap()
    }

    fn entry(command: u64) -> LedgerEntry {
        LedgerEntry { command: Seq::new(command), tx: TxId::new(command), fingerprint: vec![1; 32], outcome: Outcome::Retained(vec![2; 10]) }
    }

    fn span(tx: u64, first: u64) -> GroupSpan {
        GroupSpan { tx: TxId::new(tx), first: Seq::new(first), last: Seq::new(first) }
    }

    fn sealed(tx: u64, at: u64) -> SealedInput {
        let invocation = Some(InvocationKey { id: id(&format!("stroke {tx}")), fingerprint: vec![tx as u8; 32] });
        SealedInput { tx: TxId::new(tx).unwrap(), sealed: Seq::new(at), invocation, input: vec![tx as u8; 50] }
    }

    /// Books with every kind of entry: ledger entries (one result elided), an unfinished input, and
    /// inputs that were committed, withdrawn and failed.
    fn sample() -> Books {
        let mut books = Books::default();
        books.apply(span(1, 2), &Effect::Seal(sealed(1, 2)));
        books.apply(span(2, 3), &Effect::Seal(sealed(2, 3)));
        books.apply(span(3, 4), &Effect::Seal(sealed(3, 4)));
        books.apply(span(4, 5), &Effect::Seal(sealed(4, 5)));
        books.apply(span(1, 6), &Effect::Invoked(id("stroke 1"), entry(6)));
        books.apply(span(2, 7), &Effect::Terminal(Settlement::Withdrawn));
        books.apply(span(3, 8), &Effect::Terminal(Settlement::Failed(b"no room".to_vec())));
        let elided = LedgerEntry { outcome: Outcome::of(&[3; MAX_RETAINED_OUTCOME + 1]), ..entry(9) };
        books.apply(span(9, 9), &Effect::Invoked(id("b"), elided));
        books
    }

    /// A checkpoint's books at a watermark read back as the books were then: the ledger up to it,
    /// and exactly the inputs unfinished then, with their invocations, including those settled
    /// after it.
    #[test]
    fn books_at_a_watermark_round_trip_as_they_were_then() {
        let books = sample();
        for w in 0..=9 {
            let at = books.at(Seq::new(w));
            assert_eq!(Books::decode(&at.encode(), Seq::new(w)), Some(at.clone()), "at {w}");
            assert!(at.ledger.iter().all(|(_, e)| e.command <= Seq::new(w)), "at {w}: no entry after the watermark");
            let unfinished: Vec<u64> = at.inputs.unfinished().map(|i| i.tx.get()).collect();
            let expected: Vec<u64> =
                [(1, 2, 6), (2, 3, 7), (3, 4, 8), (4, 5, u64::MAX)].iter().filter(|(_, seal, settle)| *seal <= w && *settle > w).map(|(tx, ..)| *tx).collect();
            assert_eq!(unfinished, expected, "at {w}: the inputs unfinished then");
            for input in at.inputs.unfinished() {
                let key = input.invocation.as_ref().unwrap();
                assert_eq!(at.inputs.of_invocation(&key.id), Some(input), "at {w}: its invocation finds it");
            }
        }
        assert!(books.inputs.of_invocation(&id("stroke 1")).is_none(), "a committed input's invocation is no longer pending through it");
        let unfinished: Vec<u64> = books.inputs.unfinished().map(|i| i.tx.get()).collect();
        assert_eq!(unfinished, [4], "committed, withdrawn and failed inputs are finished");
        let mut pruned = books.clone();
        pruned.prune(Seq::new(9));
        assert!([1, 2, 3].iter().all(|tx| pruned.inputs.settlement(TxId::new(*tx).unwrap()).is_none()), "a checkpoint compacts finished inputs");
    }

    /// An outcome over the retained bound is kept as a mark with its length, never as its bytes;
    /// one at the bound is kept whole.
    #[test]
    fn an_outcome_over_the_bound_is_elided_and_one_at_it_retained() {
        let at = [7; MAX_RETAINED_OUTCOME];
        assert_eq!(Outcome::of(&at).retained(), Some(&at[..]));
        let over = Outcome::of(&[7; MAX_RETAINED_OUTCOME + 1]);
        assert!(matches!(over, Outcome::Elided { len, .. } if len == MAX_RETAINED_OUTCOME as u64 + 1));
        assert_ne!(over, Outcome::of(&[8; MAX_RETAINED_OUTCOME + 1]), "the check value tells results apart");
    }

    /// A books section that does not hold together is refused: entries out of order, repeated or
    /// after the watermark, an input sealed after it, two inputs of one invocation, an unknown
    /// version, a byte too many.
    #[test]
    fn a_books_section_that_does_not_hold_together_is_refused() {
        let books = sample();
        let w = Seq::new(9);
        let good = books.at(w).encode();
        assert!(Books::decode(&good, Seq::new(8)).is_none(), "an entry after the watermark");
        assert!(Books::decode(&[good.clone(), vec![0]].concat(), w).is_none(), "a byte after the section");
        let mut version = good.clone();
        version[0] = 2;
        assert!(Books::decode(&version, w).is_none(), "another version");
        let mut swapped = Books::default();
        swapped.ledger.by_command.insert(Seq::new(6), (id("a"), entry(6)));
        swapped.ledger.by_command.insert(Seq::new(7), (id("a"), entry(7)));
        assert!(Books::decode(&swapped.encode(), w).is_none(), "an id twice");
        let mut late = Books::default();
        late.inputs.seal(sealed(1, 9));
        assert!(Books::decode(&late.encode(), Seq::new(8)).is_none(), "an input sealed after the watermark");
        let mut twice = Books::default();
        twice.inputs.seal(sealed(1, 2));
        twice.inputs.seal(SealedInput { invocation: sealed(1, 2).invocation, ..sealed(2, 3) });
        assert!(Books::decode(&twice.encode(), w).is_none(), "two unfinished inputs of one invocation");
    }

    fn outcome_cost(outcome: &Outcome) -> usize {
        let mut out = Encoder::plain();
        outcome.encode(&mut out);
        out.into_bytes().len()
    }

    /// A file that is exactly these bytes.
    struct Exact<'a>(&'a [u8]);

    impl Source for Exact<'_> {
        fn read(&mut self, buf: &mut [u8]) -> Result<usize, IoRefusal> {
            let n = buf.len().min(self.0.len());
            buf[..n].copy_from_slice(&self.0[..n]);
            self.0 = &self.0[n..];
            Ok(n)
        }
    }

    /// The books section of a checkpoint file written whole, with a correct checksum, as reading
    /// one returns it.
    fn through_a_checkpoint(books: &Books) -> Vec<u8> {
        let file = Checkpoint::encode(Position { seq: Seq::new(u64::MAX), tx_floor: None }, &books.encode(), b"");
        Checkpoint::read(&mut Exact(&file)).unwrap().unwrap().books
    }

    /// A structurally valid books section, in a checkpoint whose checksum matches, that holds more
    /// than a bound allows is refused: one entry over the count (with the journal's own bounds), and
    /// ledger or unfinished bytes over smaller bounds, refused at the field that crosses them.
    #[test]
    fn a_whole_books_section_over_a_bound_is_refused() {
        let w = Seq::new(u64::MAX);
        let mut full = Books::default();
        for n in 1..=MAX_LEDGER_ENTRIES as u64 + 1 {
            let entry = LedgerEntry { command: Seq::new(n), tx: None, fingerprint: Vec::new(), outcome: Outcome::Retained(Vec::new()) };
            full.ledger.by_id.insert(id(&n.to_string()), entry.command);
            full.ledger.by_command.insert(entry.command, (id(&n.to_string()), entry));
        }
        assert!(Books::decode(&through_a_checkpoint(&full), w).is_none(), "one entry over the count");
        full.ledger.by_command.pop_last();
        assert!(Books::decode(&through_a_checkpoint(&full), w).is_some(), "the count itself is within the bound");

        let books = sample().at(Seq::new(9));
        let section = through_a_checkpoint(&books);
        let exact = Limits { entries: MAX_LEDGER_ENTRIES, ledger_bytes: usize::MAX, unfinished_bytes: books.inputs.unfinished_bytes };
        assert!(Books::decode_within(&section, w, exact).is_some(), "unfinished inputs at the bound");
        let ledger_bytes: usize = books.ledger.iter().map(|(i, e)| entry_cost(&i.0, &e.fingerprint, outcome_cost(&e.outcome))).sum();
        assert!(ledger_bytes > 0 && exact.unfinished_bytes > 0, "the sample has both");
        for limits in [Limits { unfinished_bytes: exact.unfinished_bytes - 1, ..exact }, Limits { ledger_bytes: ledger_bytes - 1, ..exact }] {
            assert!(Books::decode_within(&section, w, limits).is_none(), "over {limits:?}");
        }
    }

    /// Only the count expires entries: a full ledger of entries at every field's bound forgets
    /// nothing; one entry more drops exactly the oldest, and then an id the ledger does not hold is
    /// unknown, never not committed.
    #[test]
    fn only_the_count_expires_entries() {
        let mut ledger = Ledger::default();
        let fingerprint = vec![1; MAX_FINGERPRINT];
        for n in 1..=MAX_LEDGER_ENTRIES as u64 {
            let entry =
                LedgerEntry { command: Seq::new(n), tx: TxId::new(n), fingerprint: fingerprint.clone(), outcome: Outcome::of(&[2; MAX_RETAINED_OUTCOME]) };
            ledger.insert(InvocationId::new(format!("{n:0>128}")).unwrap(), entry);
        }
        assert_eq!((ledger.len(), ledger.forgotten()), (MAX_LEDGER_ENTRIES, None), "a full ledger forgets nothing");
        assert_eq!(ledger.status(&id("never")), InvocationStatus::NotCommitted);
        let entry = LedgerEntry { command: Seq::new(MAX_LEDGER_ENTRIES as u64 + 1), ..entry(1) };
        ledger.insert(id("one more"), entry);
        assert_eq!(ledger.forgotten(), Some(Seq::new(1)), "the oldest is dropped");
        assert_eq!(ledger.len(), MAX_LEDGER_ENTRIES);
        assert_eq!(ledger.status(&InvocationId::new(format!("{:0>128}", 1)).unwrap()), InvocationStatus::Unknown);
        assert_eq!(ledger.status(&id("never")), InvocationStatus::Unknown);
    }
}
