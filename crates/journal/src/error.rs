use std::fmt;

use fantasymapcraft_base::io::{IoRefusal, Name};

use crate::ledger::{InvocationId, MAX_UNFINISHED_BYTES};
use crate::record::{Kind, MAX_PAYLOAD};
use crate::recover::Stop;
use crate::seq::{Seq, TxId};
use crate::writer::GroupSpan;

/// Why the journal did not do what was asked.
#[non_exhaustive]
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum JournalError {
    /// A file operation outside a group commit failed (creating a segment, reading one, writing a
    /// checkpoint or `HEAD`). One of kind [`fantasymapcraft_base::io::RefusalKind::DurabilityUnknown`]
    /// from a `HEAD` publication means the new `HEAD` is in place but may not survive a crash: the
    /// procedure is in doubt and the writer is fenced.
    Io(IoRefusal),
    /// A group commit failed while writing or syncing: these groups may or may not be durable, and
    /// only the next recovery can tell (§3.2 `InDoubt`). The writer is fenced: it appends nothing
    /// more, so nothing is retried silently.
    InDoubt { groups: Vec<GroupSpan>, cause: IoRefusal },
    /// The writer was fenced by an earlier failure, given here, and accepts nothing more until
    /// [`crate::Writer::restart`] publishes a new epoch.
    Fenced { cause: Box<JournalError> },
    /// `HEAD` is not the one this writer last published (epoch `expected`; 0 for none): another
    /// writer published since (`found`; 0 if `HEAD` is gone). Nothing was written; the writer is
    /// fenced for good, because the folder is no longer its own.
    Superseded { expected: u64, found: u64 },
    /// [`crate::Writer::start`] was given a folder read that is not the current one of its folder:
    /// changed after [`crate::open`] read it, or read from another folder (issue #14). Nothing was
    /// written.
    Unvalidated { why: &'static str },
    /// Groups are submitted and not committed: commit them before a rollover or a checkpoint.
    Pending,
    /// A write is out ([`crate::Writer::begin`]): the writer takes nothing and changes nothing until
    /// it is finished or lost.
    Writing,
    /// The write given to [`crate::Writer::finish`] is not the one this writer has out. Nothing
    /// changed.
    ForeignWrite,
    /// A checkpoint's watermark must be at or after the current one and at or before the last
    /// acknowledged `Seq`.
    Watermark { watermark: Seq, current: Seq, durable: Seq },
    /// `HEAD` or the checkpoint it names is missing, torn or corrupt.
    Damaged { file: Name, why: &'static str },
    /// Recovery stopped before the end of what `HEAD` lists, other than at a torn tail of the
    /// active segment: a writer never appends after corruption.
    Unrecoverable(Stop),
    /// Segment `file` of the recovery folder was written by another version of the record format
    /// (its magic is `magic`): the journal is neither replayed nor changed, but kept to report
    /// (§3.5 "Other journals").
    OtherVersion { file: Name, magic: [u8; 4] },
    /// A group with no records.
    EmptyGroup,
    /// A record's payload is over [`MAX_PAYLOAD`]; a larger transaction is written as a group of
    /// several records.
    TooLarge { len: usize },
    /// A group over [`crate::record::MAX_GROUP_RECORDS`] records or
    /// [`crate::record::MAX_GROUP_BYTES`] payload bytes.
    GroupTooLarge { records: usize, bytes: usize },
    /// A checkpoint payload over [`crate::MAX_CHECKPOINT`] bytes.
    CheckpointTooLarge { len: usize },
    /// A record kind reserved for the journal's own records.
    ReservedKind(Kind),
    /// The `Seq`, `TxId` or group-size space is exhausted.
    Exhausted,
    /// An invocation id the journal knows (committed, pending or in doubt) came back with other
    /// parameters (another fingerprint): it is refused, not applied (§3.2).
    FingerprintMismatch { id: InvocationId },
    /// A field of an invocation or a sealed input is over its bound ([`crate::ledger`]).
    FieldTooLarge { field: &'static str, len: usize },
    /// Sealing this input would take the unfinished inputs over [`MAX_UNFINISHED_BYTES`]: finish or
    /// withdraw some first.
    InputsFull { bytes: usize },
    /// A sealed input's transaction is not in a state that allows this: sealing it twice,
    /// withdrawing or failing one that is not unfinished, or committing one that was withdrawn or
    /// failed.
    InputState { tx: TxId, why: &'static str },
    /// Transaction `tx` was sealed for invocation `id`: it commits only through
    /// [`crate::Writer::invoke`] with that invocation (id and fingerprint), never as a plain group
    /// or under another invocation, so the ledger records it and a retry is never applied again.
    SealedFor { tx: TxId, id: InvocationId },
}

impl fmt::Display for JournalError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            JournalError::Io(e) => write!(f, "journal: {e}"),
            JournalError::InDoubt { groups, cause } => {
                write!(f, "journal: {} group(s) may not be saved, because the disk reported an error: {cause}", groups.len())
            }
            JournalError::Fenced { cause } => write!(f, "journal: writing stopped after an earlier error: {cause}"),
            JournalError::Superseded { expected, found } => {
                write!(f, "journal: another writer took the recovery folder over (HEAD epoch {found}, expected {expected})")
            }
            JournalError::Unvalidated { why } => write!(f, "journal: the folder was not read as it is now: {why}"),
            JournalError::Pending => f.write_str("journal: groups are submitted but not committed"),
            JournalError::Writing => f.write_str("journal: an earlier write is still under way"),
            JournalError::ForeignWrite => f.write_str("journal: this write is not the one under way"),
            JournalError::Watermark { watermark, current, durable } => {
                write!(f, "journal: checkpoint watermark {watermark} is outside {current}..={durable}")
            }
            JournalError::Damaged { file, why } => write!(f, "journal: {file}: {why}"),
            JournalError::Unrecoverable(stop) => write!(f, "journal: recovery stopped before the end of the journal: {stop:?}"),
            JournalError::OtherVersion { file, magic } => {
                write!(f, "journal: {file} was written by another version of the journal format ({}); it is kept, not replayed", magic.escape_ascii())
            }
            JournalError::EmptyGroup => f.write_str("journal: a group has no records"),
            JournalError::TooLarge { len } => write!(f, "journal: a record of {len} bytes is over the limit of {MAX_PAYLOAD}"),
            JournalError::GroupTooLarge { records, bytes } => {
                write!(f, "journal: a group of {records} records and {bytes} bytes is over the limit")
            }
            JournalError::CheckpointTooLarge { len } => {
                write!(f, "journal: a checkpoint of {len} bytes is over the limit of {}", crate::MAX_CHECKPOINT)
            }
            JournalError::ReservedKind(kind) => write!(f, "journal: record kind {} is reserved for the journal", kind.get()),
            JournalError::Exhausted => f.write_str("journal: the sequence space is exhausted"),
            JournalError::FingerprintMismatch { id } => {
                write!(f, "journal: invocation {id} was already submitted with other parameters")
            }
            JournalError::FieldTooLarge { field, len } => write!(f, "journal: a {field} of {len} bytes is over its limit"),
            JournalError::InputsFull { bytes } => {
                write!(f, "journal: {bytes} bytes of unfinished inputs would be over the limit of {MAX_UNFINISHED_BYTES}")
            }
            JournalError::InputState { tx, why } => write!(f, "journal: the input of transaction {tx}: {why}"),
            JournalError::SealedFor { tx, id } => {
                write!(f, "journal: transaction {tx} was sealed for invocation {id} and commits only as that invocation")
            }
        }
    }
}

impl std::error::Error for JournalError {}

impl From<IoRefusal> for JournalError {
    fn from(e: IoRefusal) -> Self {
        JournalError::Io(e)
    }
}
