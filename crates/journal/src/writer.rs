//! The single writer and group commit (§3.5 "One owner, one order", "append").
//!
//! [`Writer`] is a plain state machine, not a thread: it owns the recovery folder and the active
//! segment, and only its methods append. The journal writer thread (§7.3) is a loop in whatever
//! owns threads (the engine, through `platform`; the kill-test harness in `testkit`) that drives it:
//!
//! ```text
//! loop {
//!     wait for the first message; take every further one already queued (one frame's worth);
//!     for each Append(group): writer.submit(group) -> its GroupSpan (Seqs, CommandId)
//!         or Invoke(invocation, group): writer.invoke(..) -> Submitted(span), or Known(status)
//!         or Seal / Withdraw / Fail(tx, ..): writer.seal / withdraw / fail(..) -> its GroupSpan
//!     writer.commit() -> Ok(spans): reply Committed to each; Err(InDoubt): reply InDoubt to each
//!     Rotate(snapshot at W): writer.checkpoint(W, snapshot)
//!     after any failure: writer.restart(), which publishes a new epoch, before anything else
//! }
//! ```
//!
//! **A commit in three steps.** [`Writer::commit`] is [`Writer::begin`], [`JournalWrite::run`] and
//! [`Writer::finish`] in a row. Only `run` waits for the disk, and it needs neither the writer nor the
//! folder, so a host may run it on another thread. While a write is out the writer takes nothing
//! ([`JournalError::Writing`]), still answers for the write's groups as submitted ones, and
//! acknowledges none of them; `finish` does, with the books and a rollover, in one call. A write that
//! never comes back leaves its groups in doubt ([`Writer::lost`]).
//!
//! Keeping the thread out of this crate keeps every step deterministic and testable without timing,
//! keeps the crate building for the browser (where there are no threads), and leaves the choice of
//! channel and lock to `platform`. The single-owner guarantee is a Rust one: a `Writer` is not
//! `Clone`, every append needs `&mut Writer`, and it holds the folder's [`OwnedDir`] for good.
//!
//! **Lifecycle (§3.5 "The protocol").** A writer exists only once `HEAD` lists its active segment:
//! [`Writer::create`] (a new map, or a map opened for editing) writes the first checkpoint,
//! creates the first segment and publishes `HEAD` epoch 1; [`Writer::start`] continues a folder
//! that [`crate::open`] read, sealing a durable copy of the active segment at the recovered end and
//! publishing the next epoch with a new segment. Rollover ([`Writer::rollover`], and after a commit
//! that takes the segment to [`Writer::segment_limit`]) and rotation ([`Writer::checkpoint`])
//! publish before anything is appended to the new segment. So every acknowledged group is in a
//! segment that a durable `HEAD` lists: invariant A.
//!
//! **Exactly once (invariant C).** The writer keeps the journal's books ([`Books`]) as of the
//! acknowledged groups: the invocation ledger and the sealed inputs. [`Writer::invoke`] writes a
//! transaction's ledger entry as the first record of its group, so the entry is durable exactly when
//! the transaction is; an invocation id it already knows (committed, pending, in doubt, or sealed
//! and unfinished) is not submitted again, and the caller gets its status back ([`Invoked::Known`]),
//! with the original result once it is committed (or the mark that it was too long to retain).
//! [`Writer::seal`], [`Writer::withdraw`] and [`Writer::fail`] log a long edit's input, with its
//! invocation, and its tombstone; a commit of the input's transaction settles it. A checkpoint
//! carries the books at its watermark, so retiring a segment forgets nothing.
//!
//! **Fencing.** Any failure, of a commit, a rollover, a checkpoint or a `HEAD` publication
//! (including one whose folder sync failed, [`RefusalKind::DurabilityUnknown`], which leaves the
//! procedure in doubt), fences the writer: it takes and commits nothing, and only
//! [`Writer::restart`], which reads the segment back, seals it at its last whole group (resolving
//! the groups in doubt by their presence) and publishes a new epoch with a new segment, lifts the
//! fence. Each publication first checks that `HEAD` still
//! has the epoch this writer last published; another epoch means another writer took the folder
//! over ([`JournalError::Superseded`]), and the writer stays fenced for good. That check narrows
//! the window but does not close it: two processes are kept apart by the folder's advisory lock,
//! which `platform` takes before it hands the folder out (§3.5 "Other journals"), not by this
//! crate.

use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};
use std::sync::atomic::{Ordering, fence};
use std::sync::{Arc, Weak};

use fantasymapcraft_base::io::{IoRefusal, Name, OwnedDir, RefusalKind, write_durable};

use crate::JournalError;
use crate::checkpoint::{Checkpoint, MAX_CHECKPOINT, checkpoint_name};
use crate::folder::{Opened, Unpublished, check_epoch, publish, read_head, retire};
use crate::head::Head;
use crate::ledger::{
    Books, Effect, Invocation, InvocationId, InvocationKey, InvocationStatus, LedgerEntry, MAX_FINGERPRINT, MAX_INPUT, MAX_REASON, MAX_UNFINISHED_BYTES,
    Outcome, SealedInput, Settlement, invocation_payload, seal_payload, terminal_payload,
};
use crate::record::{Frame, Kind, MAX_GROUP_BYTES, MAX_GROUP_RECORDS, MAX_PAYLOAD, frame_len};
use crate::recover::{Stop, recover};
use crate::segment::{ActiveSegment, SegmentRef, copy_sealed};
use crate::seq::{Position, Seq, TxId};
use crate::write::{JournalWrite, WriteDone};

/// The size at which a commit rolls the active segment over (§3.5 "rollover").
pub const SEGMENT_LIMIT: u64 = 16 * 1024 * 1024;

/// One transaction's records, written and acknowledged together: recovery keeps a group only if
/// every record of it is whole (§3.5 "Bounded").
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Group {
    tx: Option<TxId>,
    records: Vec<(Kind, Vec<u8>)>,
}

impl Group {
    /// An empty group for transaction `tx` (none for records that belong to no transaction).
    pub fn new(tx: Option<TxId>) -> Self {
        Self { tx, records: Vec::new() }
    }

    /// Adds a record; its payload must be at most [`MAX_PAYLOAD`] bytes.
    pub fn record(mut self, kind: Kind, payload: Vec<u8>) -> Self {
        self.records.push((kind, payload));
        self
    }

    pub fn tx(&self) -> Option<TxId> {
        self.tx
    }

    pub fn len(&self) -> usize {
        self.records.len()
    }

    pub fn is_empty(&self) -> bool {
        self.records.is_empty()
    }
}

/// Where a submitted group's records go: its transaction and the `Seq`s of its first and last
/// records. `first` is the transaction's `CommandId`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct GroupSpan {
    pub tx: Option<TxId>,
    pub first: Seq,
    pub last: Seq,
}

/// What [`Writer::invoke`] did with an invocation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Invoked {
    /// A new invocation: its group is submitted, for the next commit.
    Submitted(GroupSpan),
    /// An invocation the journal already knows, with the same fingerprint: nothing was submitted.
    /// Its status is [`InvocationStatus::Committed`] (with the original result, or the mark that it
    /// was not retained), [`InvocationStatus::Pending`], [`InvocationStatus::InDoubt`] or
    /// [`InvocationStatus::Sealed`] (pending through its sealed input: the retry attached to it).
    Known(InvocationStatus),
}

/// How [`Writer::restart`] resolved the groups that failed commits left in doubt (§3.2), by their
/// presence: a group whole on the disk when the restart read the segment back is now durable and
/// listed, so committed; any other is not, and its `Seq`s go to later groups.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Resolved {
    /// In submission order: a prefix of the groups in doubt.
    pub committed: Vec<GroupSpan>,
    /// The rest of them.
    pub lost: Vec<GroupSpan>,
    /// The invocations of those groups, in submission order: [`InvocationStatus::Committed`] with
    /// its ledger entry, or [`InvocationStatus::NotCommitted`] for a lost one, which may be
    /// submitted again.
    pub invocations: Vec<(InvocationId, InvocationStatus)>,
}

/// What a writer knows of an invocation id: its status, the fingerprint it was given with, and the
/// transaction whose sealed input it is pending through, if it is.
struct Known<'a> {
    status: InvocationStatus,
    fingerprint: Option<&'a [u8]>,
    sealed: Option<TxId>,
}

/// A submitted group, not yet committed: its encoded frames (empty once its write has them), and
/// what it does to the books.
struct Pending {
    span: GroupSpan,
    bytes: Vec<u8>,
    effect: Effect,
}

/// The single owner of all appends to a recovery folder.
pub struct Writer {
    dir: OwnedDir,
    segment: ActiveSegment,
    /// The sealed segments `HEAD` lists before the active one.
    sealed: Vec<SegmentRef>,
    /// The checkpoint `HEAD` names, and its watermark.
    checkpoint: Name,
    watermark: Seq,
    /// The epoch of the `HEAD` this writer last published, or of one it may have published (a
    /// publication in doubt): the epoch it expects to find when it publishes again.
    epoch: u64,
    /// The `Seq` the next submitted record gets.
    next: Seq,
    /// The last acknowledged `Seq`: every record up to it is durable.
    durable: Seq,
    /// Submitted groups not yet committed; while a write is out, exactly that write's.
    pending: Vec<Pending>,
    /// The marker of the write that is out, if one is ([`crate::write`]).
    out: Option<Weak<()>>,
    /// The failure that fenced the writer, if one did.
    fenced: Option<JournalError>,
    /// The groups of failed commits, with their effects, in doubt until [`Writer::restart`]
    /// resolves them.
    in_doubt: Vec<(GroupSpan, Effect)>,
    /// The highest `TxId` the writer started with or was given in a group.
    tx_floor: Option<TxId>,
    segment_limit: u64,
    /// The books as of the acknowledged groups.
    books: Books,
}

/// What the next `HEAD` names besides the new active segment.
struct Base {
    checkpoint: Name,
    watermark: Seq,
    sealed: Vec<SegmentRef>,
}

/// A segment listed as active by a `HEAD` just published.
struct Launched {
    segment: ActiveSegment,
    head: Head,
}

/// A failed [`launch`]: the error, and whether the new `HEAD` may have been published.
struct Failed {
    error: JournalError,
    maybe_published: bool,
}

impl<E: Into<JournalError>> From<E> for Failed {
    fn from(e: E) -> Self {
        Failed { error: e.into(), maybe_published: false }
    }
}

/// Creates the segment after `at` (its session header carrying `at`'s floor, durable with its
/// name), publishes `HEAD` epoch `expected + 1` listing `base.sealed` and the new segment (the
/// commit point), and then retires what that `HEAD` does not name.
fn launch(dir: &OwnedDir, expected: u64, base: Base, at: Position) -> Result<Launched, Failed> {
    let first = at.seq.next().ok_or(JournalError::Exhausted)?;
    first.next().ok_or(JournalError::Exhausted)?;
    let epoch = expected.checked_add(1).ok_or(JournalError::Exhausted)?;
    // Checked again at the publication; checked first so a superseded writer writes nothing.
    check_epoch(dir, expected)?;
    let segment = ActiveSegment::create(dir.dir(), first, at.tx_floor)?;
    let mut segments = base.sealed;
    segments.push(segment.segment_ref());
    let head = Head { epoch, checkpoint: base.checkpoint, watermark: base.watermark, tx_floor: at.tx_floor, segments };
    match publish(dir, expected, &head) {
        Ok(()) => {}
        Err(Unpublished::No(error)) => return Err(Failed { error, maybe_published: false }),
        Err(Unpublished::Maybe(error)) => return Err(Failed { error, maybe_published: true }),
    }
    // A failed retirement leaves only files the published HEAD does not need; the next
    // publication retires them.
    let _ = retire(dir, &head);
    Ok(Launched { segment, head })
}

impl Writer {
    /// A writer whose new `HEAD` lists its new segment as active.
    fn assemble(dir: OwnedDir, launched: Launched, books: Books) -> Self {
        let mut writer = Writer {
            dir,
            segment: launched.segment,
            sealed: Vec::new(),
            checkpoint: launched.head.checkpoint.clone(),
            watermark: Seq::ZERO,
            epoch: 0,
            next: Seq::ZERO,
            durable: Seq::ZERO,
            pending: Vec::new(),
            out: None,
            fenced: None,
            in_doubt: Vec::new(),
            tx_floor: None,
            segment_limit: SEGMENT_LIMIT,
            books,
        };
        writer.take(launched.head);
        writer
    }

    /// Takes on `head`, just published, whose active segment is `self.segment`: nothing is pending
    /// and the next record follows the segment's session header.
    fn take(&mut self, head: Head) {
        let mut sealed = head.segments;
        sealed.pop();
        self.sealed = sealed;
        self.checkpoint = head.checkpoint;
        self.watermark = head.watermark;
        self.epoch = head.epoch;
        self.tx_floor = head.tx_floor;
        self.durable = self.segment.first;
        self.next = self.segment.first.next().unwrap_or(self.segment.first);
        self.pending.clear();
        self.in_doubt.clear();
        self.fenced = None;
    }

    /// Starts a map in an empty recovery folder (§3.5 "create", "open for editing"): writes the
    /// checkpoint `payload` at `at` (its watermark and `TxId` floor; [`Position::ORIGIN`] for a
    /// new map) with empty books, creates the first segment after it, and publishes `HEAD` epoch 1,
    /// the commit point. Until it returns `Ok`, no map exists in the folder and nothing was
    /// acknowledged; what a failure leaves behind is retired by the next publication.
    ///
    /// Refuses a folder that has a `HEAD` ([`RefusalKind::AlreadyExists`]): [`crate::open`] it.
    pub fn create(dir: OwnedDir, payload: &[u8], at: Position) -> Result<Self, JournalError> {
        if read_head(&dir)?.is_some() {
            return Err(JournalError::Io(IoRefusal::new(RefusalKind::AlreadyExists, "the recovery folder already holds a map (HEAD exists)")));
        }
        if payload.len() > MAX_CHECKPOINT {
            return Err(JournalError::CheckpointTooLarge { len: payload.len() });
        }
        let books = Books::default();
        let checkpoint = checkpoint_name(at.seq, 1)?;
        write_durable(dir.dir(), &checkpoint, &Checkpoint::encode(at, &books.encode(), payload))?;
        let base = Base { checkpoint, watermark: at.seq, sealed: Vec::new() };
        let launched = launch(&dir, 0, base, at).map_err(|f| f.error)?;
        Ok(Self::assemble(dir, launched, books))
    }

    /// Continues the journal of a folder that [`crate::open`] read (`opened`), as a new session:
    /// copies the active segment, as recovery read it up to its last whole group, into a new file
    /// and makes it durable; seals that copy at the recovered end ([`crate::Recovery::last`]);
    /// creates the next segment, whose session header carries the recovered `TxId` floor; and
    /// publishes the next epoch of `HEAD`, which lists both. The writer is usable only once that
    /// `HEAD` is durable; everything `HEAD` no longer names, the original active segment included,
    /// is then retired. The writer's books are the ones recovery rebuilt ([`Opened::books`]).
    ///
    /// **Why a copy.** The previous process may have ended between a write and its sync, or after a
    /// sync that failed: records it wrote can be readable here and yet not on the disk, and after a
    /// failed sync the system may never write them, while reporting a later sync of the same file
    /// as successful. Sealing the segment past them and acknowledging groups after them would lose
    /// those groups in the next crash (the sealed segment would end short of its `last`). Freshly
    /// written bytes in a new file are synced like any others, so the copy closes that gap, as
    /// [`Writer::restart`] does in the process that saw the failure. It costs reading and writing
    /// the active segment once per start (at most [`Writer::segment_limit`] and the last group
    /// commit's bytes) and one file and one folder sync; a segment that holds only its session
    /// header, durable since its creation, is sealed as it is. Measured once (Linux, xfs on an
    /// NVMe drive, `platform::fs`, the segment in the page cache, median of 5): a start took 8.7 ms
    /// with a header-only segment, 11.7 ms with 1 MiB of groups, 18.0 ms with 16 MiB; a segment
    /// read from a cold cache adds its read time.
    ///
    /// Groups recovery dropped (a torn tail, an incomplete group) are never read again: they are
    /// past the sealed copy's end, and their `Seq`s go to this session's records (invariant B). It
    /// refuses a folder whose recovery is not [`Opened::is_intact`], and, before it reads or copies
    /// anything, an `opened` that is not `dir`'s current read: [`JournalError::Superseded`] if
    /// `HEAD` changed since it was read, [`JournalError::Unvalidated`] if `opened` was changed or
    /// read from another folder (issue #14).
    pub fn start(dir: OwnedDir, opened: &Opened) -> Result<Self, JournalError> {
        let unrecoverable = || JournalError::Unrecoverable(opened.recovery.stop.clone());
        if !opened.is_intact() {
            return Err(unrecoverable());
        }
        // Before anything is copied (issue #14): `opened` is this folder's read, unchanged, and
        // `HEAD` is still the one it read. Checked again at the publication.
        opened.check_current(&dir)?;
        let Some((active, sealed)) = opened.head.segments.split_last() else {
            return Err(unrecoverable());
        };
        let last = opened.recovery.last();
        let mut sealed = sealed.to_vec();
        if last > active.first {
            let whole = match &opened.recovery.stop {
                Stop::Torn { valid_len, .. } => *valid_len,
                _ => u64::MAX,
            };
            sealed.push(copy_sealed(dir.dir(), active, whole, last)?);
        } else if last == active.first {
            sealed.push(SegmentRef { last: Some(last), ..active.clone() });
        }
        let base = Base { checkpoint: opened.head.checkpoint.clone(), watermark: opened.head.watermark, sealed };
        let launched = launch(&dir, opened.head.epoch, base, opened.recovery.position()).map_err(|f| f.error)?;
        Ok(Self::assemble(dir, launched, opened.books.clone()))
    }

    /// The highest `TxId` this writer started with or was given in a submitted group: what the next
    /// segment's session header and the next `HEAD` carry.
    pub fn tx_floor(&self) -> Option<TxId> {
        self.tx_floor
    }

    /// The next `Seq` to assign: the first of the next submitted group (its `CommandId`), or, when
    /// nothing is submitted, the mark of the commit that group starts, with the group after it.
    pub fn next_seq(&self) -> Seq {
        self.next
    }

    /// The `Seq` the next submitted group's first record gets: its `CommandId` (after the mark of
    /// the commit it starts, when nothing is submitted).
    pub fn next_group(&self) -> Result<Seq, JournalError> {
        if self.pending.is_empty() { self.next.next().ok_or(JournalError::Exhausted) } else { Ok(self.next) }
    }

    /// The last acknowledged `Seq`.
    pub fn durable(&self) -> Seq {
        self.durable
    }

    /// The active segment, as recovery reads it.
    pub fn segment(&self) -> SegmentRef {
        self.segment.segment_ref()
    }

    /// The `HEAD` this writer last published, but with the writer's current `TxId` floor (which
    /// groups submitted since may have raised). After a publication in doubt (the writer is then
    /// fenced), the epoch is the doubtful one's and the rest the last one certainly published.
    pub fn head(&self) -> Head {
        let mut segments = self.sealed.clone();
        segments.push(self.segment.segment_ref());
        Head { epoch: self.epoch, checkpoint: self.checkpoint.clone(), watermark: self.watermark, tx_floor: self.tx_floor, segments }
    }

    /// The active segment's length as the writer counts it: its header, and every group of every
    /// write begun on it. A write counts whole from [`Writer::begin`] on, so while one is out, and
    /// after one that failed or was lost, the file may be shorter; a restart counts again from what
    /// the file holds.
    pub fn segment_len(&self) -> u64 {
        self.segment.len
    }

    /// The size at which a commit rolls the active segment over ([`SEGMENT_LIMIT`] unless set).
    pub fn segment_limit(&self) -> u64 {
        self.segment_limit
    }

    pub fn set_segment_limit(&mut self, bytes: u64) {
        self.segment_limit = bytes;
    }

    /// The failure that fenced this writer, if one did.
    pub fn fenced(&self) -> Option<&JournalError> {
        self.fenced.as_ref()
    }

    pub fn dir(&self) -> &OwnedDir {
        &self.dir
    }

    /// The books as of the acknowledged groups: the invocation ledger, and the sealed inputs
    /// (the unfinished ones are what a recovery would offer again).
    pub fn books(&self) -> &Books {
        &self.books
    }

    /// What this writer knows of invocation `id` (§3.2 `invocation.status`): submitted and not
    /// committed yet (its group, or its input's seal), in doubt after a failed commit, committed
    /// (with its result, or the mark that it was not retained), pending through its durable sealed
    /// input, or else not committed or, once the ledger has dropped old entries for its bound,
    /// unknown.
    ///
    /// In a new process, after [`Writer::start`], this is how the caller learns the outcome of
    /// the invocations an earlier process left in doubt: each is committed, pending through its
    /// sealed input, or not committed (lost), durably either way, or unknown if it is older than
    /// what the ledger keeps.
    pub fn status(&self, id: &InvocationId) -> InvocationStatus {
        self.known(id).status
    }

    /// What this writer knows of `id`: its status, first the transactions that record it (pending,
    /// in doubt, committed), then the sealed inputs it is pending through (submitted, in doubt,
    /// durable and unfinished).
    fn known(&self, id: &InvocationId) -> Known<'_> {
        fn invoked<'e>(effect: &'e Effect, id: &InvocationId) -> Option<&'e [u8]> {
            match effect {
                Effect::Invoked(of, entry) if of == id => Some(entry.fingerprint.as_slice()),
                _ => None,
            }
        }
        fn sealed<'e>(effect: &'e Effect, id: &InvocationId) -> Option<&'e [u8]> {
            match effect {
                Effect::Seal(SealedInput { invocation: Some(key), .. }) if key.id == *id => Some(key.fingerprint.as_slice()),
                _ => None,
            }
        }
        let pending = |of: for<'e> fn(&'e Effect, &InvocationId) -> Option<&'e [u8]>| self.pending.iter().find_map(|p| of(&p.effect, id).map(|f| (p.span, f)));
        let in_doubt = |of: for<'e> fn(&'e Effect, &InvocationId) -> Option<&'e [u8]>| self.in_doubt.iter().find_map(|(span, e)| of(e, id).map(|f| (*span, f)));
        let ledger = self.books.ledger();
        if let Some((span, fingerprint)) = pending(invoked) {
            return Known { status: InvocationStatus::Pending(span), fingerprint: Some(fingerprint), sealed: None };
        }
        if let Some((span, fingerprint)) = in_doubt(invoked) {
            return Known { status: InvocationStatus::InDoubt(span), fingerprint: Some(fingerprint), sealed: None };
        }
        if let Some(entry) = ledger.get(id) {
            return Known { status: InvocationStatus::Committed(entry.clone()), fingerprint: Some(&entry.fingerprint), sealed: None };
        }
        if let Some((span, fingerprint)) = pending(sealed) {
            return Known { status: InvocationStatus::Pending(span), fingerprint: Some(fingerprint), sealed: span.tx };
        }
        if let Some((span, fingerprint)) = in_doubt(sealed) {
            return Known { status: InvocationStatus::InDoubt(span), fingerprint: Some(fingerprint), sealed: span.tx };
        }
        if let Some(input) = self.books.inputs().of_invocation(id) {
            let fingerprint = input.invocation.as_ref().map(|k| k.fingerprint.as_slice());
            return Known { status: InvocationStatus::Sealed(input.tx), fingerprint, sealed: Some(input.tx) };
        }
        Known { status: ledger.status(id), fingerprint: None, sealed: None }
    }

    /// Fails while the writer takes nothing: fenced, or with a write out.
    fn check_open(&self) -> Result<(), JournalError> {
        match &self.fenced {
            Some(cause) => Err(JournalError::Fenced { cause: Box::new(cause.clone()) }),
            None => self.check_not_out(),
        }
    }

    /// Fails while a write is out: its groups keep their place in `pending`, and the next `Seq` and
    /// the segment they follow are settled only when it is finished.
    fn check_not_out(&self) -> Result<(), JournalError> {
        if self.out.is_some() { Err(JournalError::Writing) } else { Ok(()) }
    }

    /// Fails unless the writer takes groups and has nothing submitted: a rollover or a checkpoint
    /// starts a segment at the next `Seq`, which a submitted group already has.
    fn check_idle(&self) -> Result<(), JournalError> {
        self.check_open()?;
        if self.pending.is_empty() { Ok(()) } else { Err(JournalError::Pending) }
    }

    /// Leaves the groups of a commit whose write failed in doubt, and fences the writer.
    fn fence_commit(&mut self, groups: Vec<Pending>, cause: IoRefusal) -> JournalError {
        let spans = groups.iter().map(|p| p.span).collect();
        self.in_doubt.extend(groups.into_iter().map(|p| (p.span, p.effect)));
        self.fence(JournalError::InDoubt { groups: spans, cause })
    }

    fn fence(&mut self, error: JournalError) -> JournalError {
        self.fenced = Some(error.clone());
        error
    }

    /// Queues `group` for the next [`Writer::commit`] and assigns its `Seq`s: contiguous, after
    /// every group submitted before it (and after the commit's mark, for the first). Nothing is written yet and nothing is acknowledged. A
    /// group of a transaction with an unfinished sealed input commits that input.
    ///
    /// Refuses, assigning nothing, an empty group, a payload over [`MAX_PAYLOAD`], a group over
    /// [`MAX_GROUP_RECORDS`] or [`MAX_GROUP_BYTES`], a reserved kind, a transaction whose sealed
    /// input was withdrawn or failed, a transaction sealed for an invocation (it commits only through
    /// [`Writer::invoke`] as that invocation, [`JournalError::SealedFor`]), and everything while a
    /// write is out ([`JournalError::Writing`]) and once the writer is fenced.
    pub fn submit(&mut self, group: Group) -> Result<GroupSpan, JournalError> {
        self.check_open()?;
        if group.records.is_empty() {
            return Err(JournalError::EmptyGroup);
        }
        self.check_app_records(&group, None)?;
        self.append(group.tx, None, group.records, Effect::Plain)
    }

    /// Submits `group`, the transaction that answers `invocation`, with its ledger entry as the
    /// group's first record (§3.2 deduplication): so the entry is durable exactly when the
    /// transaction is, and its `Seq` is the transaction's `CommandId`. The group may hold no
    /// record of the caller's (an invocation that changed nothing is still remembered).
    ///
    /// An id this writer already knows is not submitted again: with the fingerprint it was given
    /// with, the result is [`Invoked::Known`] with its status (a committed one's original result or
    /// the mark that it was not retained, the span of a pending or in-doubt one, or the transaction
    /// whose sealed input it is pending through); with another fingerprint it is refused
    /// ([`JournalError::FingerprintMismatch`]). Answering a known id needs no unfenced writer.
    ///
    /// The one exception is the commit of a sealed input's own transaction: a `group` of the
    /// transaction an unfinished seal of this invocation belongs to is submitted, settles the input
    /// and records the ledger entry. A retry with any other transaction attaches to that one. A
    /// transaction sealed for an invocation commits only that way: a group of it under another
    /// invocation id is refused ([`JournalError::SealedFor`]), as is a plain [`Writer::submit`].
    ///
    /// The outcome summary is retained up to [`crate::ledger::MAX_RETAINED_OUTCOME`] bytes and elided past it
    /// ([`Outcome::Elided`]). Otherwise it is refused as [`Writer::submit`] refuses, or for a
    /// fingerprint over [`MAX_FINGERPRINT`].
    pub fn invoke(&mut self, invocation: Invocation, group: Group) -> Result<Invoked, JournalError> {
        if invocation.fingerprint.len() > MAX_FINGERPRINT {
            return Err(JournalError::FieldTooLarge { field: "parameter fingerprint", len: invocation.fingerprint.len() });
        }
        let known = self.known(&invocation.id);
        if known.fingerprint.is_some_and(|f| f != invocation.fingerprint.as_slice()) {
            return Err(JournalError::FingerprintMismatch { id: invocation.id });
        }
        let commits_its_seal = known.sealed.is_some() && known.sealed == group.tx;
        match known.status {
            InvocationStatus::Pending(_) | InvocationStatus::Sealed(_) if commits_its_seal => {}
            status @ (InvocationStatus::Committed(_) | InvocationStatus::Pending(_) | InvocationStatus::InDoubt(_) | InvocationStatus::Sealed(_)) => {
                return Ok(Invoked::Known(status));
            }
            InvocationStatus::NotCommitted | InvocationStatus::Unknown => {}
        }
        self.check_open()?;
        self.check_app_records(&group, Some((&invocation.id, invocation.fingerprint.as_slice())))?;
        let Invocation { id, fingerprint, outcome } = invocation;
        let outcome = Outcome::of(&outcome);
        let header = (Kind::INVOCATION, invocation_payload(&id, &fingerprint, &outcome));
        let entry = LedgerEntry { command: Seq::ZERO, tx: group.tx, fingerprint, outcome };
        self.append(group.tx, Some(header), group.records, Effect::Invoked(id, entry)).map(Invoked::Submitted)
    }

    /// Logs the complete input of transaction `tx`, a long edit (a stroke) that was just sealed
    /// (§3.5 "Sealed inputs"), as a group of its own for the next commit, with the invocation it
    /// was sealed for, if any. Once acknowledged it is unfinished until a group of `tx` commits it
    /// or [`Writer::withdraw`] or [`Writer::fail`] ends it; a recovery offers it again until then,
    /// and until then a retry of its invocation attaches to `tx` ([`Writer::invoke`]).
    ///
    /// Refuses an input over [`MAX_INPUT`] bytes, a fingerprint over [`MAX_FINGERPRINT`], a
    /// transaction that already has a sealed input or a submitted group, an invocation the writer
    /// already knows ([`JournalError::FingerprintMismatch`] with other parameters), unfinished
    /// inputs that would grow over [`crate::ledger::MAX_UNFINISHED_BYTES`]
    /// ([`JournalError::InputsFull`]), and everything once the writer is fenced.
    pub fn seal(&mut self, tx: TxId, invocation: Option<InvocationKey>, input: Vec<u8>) -> Result<GroupSpan, JournalError> {
        self.check_open()?;
        if input.len() > MAX_INPUT {
            return Err(JournalError::FieldTooLarge { field: "sealed input", len: input.len() });
        }
        if self.books.inputs().knows(tx) || self.pending.iter().any(|p| p.span.tx == Some(tx)) {
            return Err(JournalError::InputState { tx, why: "it is already sealed or has a group" });
        }
        if let Some(key) = &invocation {
            if key.fingerprint.len() > MAX_FINGERPRINT {
                return Err(JournalError::FieldTooLarge { field: "parameter fingerprint", len: key.fingerprint.len() });
            }
            let known = self.known(&key.id);
            if known.fingerprint.is_some_and(|f| f != key.fingerprint.as_slice()) {
                return Err(JournalError::FingerprintMismatch { id: key.id.clone() });
            }
            if !matches!(known.status, InvocationStatus::NotCommitted | InvocationStatus::Unknown) {
                return Err(JournalError::InputState { tx, why: "its invocation is already known" });
            }
        }
        let sealed = SealedInput { tx, sealed: Seq::ZERO, invocation, input };
        let queued: usize = self.pending.iter().map(|p| if let Effect::Seal(s) = &p.effect { s.cost() } else { 0 }).sum();
        let bytes = self.books.inputs().unfinished_bytes().saturating_add(queued).saturating_add(sealed.cost());
        if bytes > MAX_UNFINISHED_BYTES {
            return Err(JournalError::InputsFull { bytes });
        }
        let payload = seal_payload(sealed.invocation.as_ref(), &sealed.input);
        self.append(Some(tx), Some((Kind::SEALED_INPUT, payload)), Vec::new(), Effect::Seal(sealed))
    }

    /// Logs the withdrawal (cancel) of the sealed input of `tx` as its tombstone, for the next
    /// commit: once acknowledged, it is never offered again. The withdrawal is complete only then
    /// (§3.5 "Sealed inputs"). Refuses a transaction without an unfinished sealed input (acknowledged
    /// or submitted), one with another group submitted, and everything once the writer is fenced.
    pub fn withdraw(&mut self, tx: TxId) -> Result<GroupSpan, JournalError> {
        self.terminate(tx, Settlement::Withdrawn)
    }

    /// Logs the failure of the sealed input of `tx`, with the caller's `reason` (at most
    /// [`MAX_REASON`] bytes), as its tombstone; otherwise as [`Writer::withdraw`].
    pub fn fail(&mut self, tx: TxId, reason: Vec<u8>) -> Result<GroupSpan, JournalError> {
        if reason.len() > MAX_REASON {
            return Err(JournalError::FieldTooLarge { field: "failure reason", len: reason.len() });
        }
        self.terminate(tx, Settlement::Failed(reason))
    }

    fn terminate(&mut self, tx: TxId, how: Settlement) -> Result<GroupSpan, JournalError> {
        self.check_open()?;
        let queued: Vec<&Effect> = self.pending.iter().filter(|p| p.span.tx == Some(tx)).map(|p| &p.effect).collect();
        let unfinished = match queued.as_slice() {
            [] => self.books.inputs().get(tx).is_some(),
            [Effect::Seal(_)] => true,
            _ => false,
        };
        if !unfinished {
            return Err(JournalError::InputState { tx, why: "it is not an unfinished sealed input" });
        }
        let payload = terminal_payload(&how);
        self.append(Some(tx), Some((Kind::INPUT_TERMINAL, payload)), Vec::new(), Effect::Terminal(how))
    }

    /// Refuses a caller's group with a reserved kind, or of a transaction whose sealed input was
    /// withdrawn or failed (acknowledged, or submitted).
    fn check_app_records(&self, group: &Group, invocation: Option<(&InvocationId, &[u8])>) -> Result<(), JournalError> {
        if let Some((kind, _)) = group.records.iter().find(|(kind, _)| kind.is_reserved()) {
            return Err(JournalError::ReservedKind(*kind));
        }
        let Some(tx) = group.tx else {
            return Ok(());
        };
        let ended = matches!(self.books.inputs().settlement(tx), Some(Settlement::Withdrawn | Settlement::Failed(_)))
            || self.pending.iter().any(|p| p.span.tx == Some(tx) && matches!(p.effect, Effect::Terminal(_)));
        if ended {
            return Err(JournalError::InputState { tx, why: "it was withdrawn or failed" });
        }
        // A transaction sealed for an invocation commits only as that invocation, so the ledger
        // records it and a retry of it is never applied again.
        if let Some(key) = self.sealed_key(tx)
            && invocation != Some((&key.id, key.fingerprint.as_slice()))
        {
            return Err(JournalError::SealedFor { tx, id: key.id.clone() });
        }
        Ok(())
    }

    /// The invocation the unfinished input of `tx` was sealed for, if it was sealed for one: a
    /// submitted seal, or an acknowledged (or recovered) one.
    fn sealed_key(&self, tx: TxId) -> Option<&InvocationKey> {
        let submitted = self.pending.iter().find_map(|p| match &p.effect {
            Effect::Seal(input) if input.tx == tx => Some(input.invocation.as_ref()),
            _ => None,
        });
        match submitted {
            Some(key) => key,
            None => self.books.inputs().get(tx).and_then(|input| input.invocation.as_ref()),
        }
    }

    /// Encodes a group (the journal's own record `own` first, if any, then `records`), assigns its
    /// `Seq`s and queues it with its `effect`, whose `Seq` the group's first record's becomes.
    fn append(&mut self, tx: Option<TxId>, own: Option<(Kind, Vec<u8>)>, records: Vec<(Kind, Vec<u8>)>, mut effect: Effect) -> Result<GroupSpan, JournalError> {
        let records: Vec<(Kind, Vec<u8>)> = own.into_iter().chain(records).collect();
        if let Some((_, payload)) = records.iter().find(|(_, payload)| payload.len() > MAX_PAYLOAD) {
            return Err(JournalError::TooLarge { len: payload.len() });
        }
        let bytes: usize = records.iter().map(|(_, p)| p.len()).sum();
        let count = u32::try_from(records.len()).ok().filter(|&n| (1..=MAX_GROUP_RECORDS).contains(&n) && bytes <= MAX_GROUP_BYTES);
        let Some(count) = count else {
            return Err(JournalError::GroupTooLarge { records: records.len(), bytes });
        };
        // The first group of a commit is preceded by the commit's mark, which takes the next `Seq`.
        let mark = self.pending.is_empty().then_some(self.next);
        let first = match mark {
            Some(mark) => mark.next().ok_or(JournalError::Exhausted)?,
            None => self.next,
        };
        let last = first.plus(u64::from(count).saturating_sub(1)).ok_or(JournalError::Exhausted)?;
        let next = last.next().ok_or(JournalError::Exhausted)?;
        let mut bytes = Vec::with_capacity(frame_len(0) + records.iter().map(|(_, p)| frame_len(p.len())).sum::<usize>());
        if let Some(seq) = mark {
            Frame { kind: Kind::COMMIT, seq, tx: None, index: 0, count: 1, payload: &[] }.encode(&mut bytes);
        }
        let mut seq = first;
        for (index, (kind, payload)) in (0..count).zip(&records) {
            Frame { kind: *kind, seq, tx, index, count, payload }.encode(&mut bytes);
            seq = seq.next().unwrap_or(seq);
        }
        match &mut effect {
            Effect::Invoked(_, entry) => entry.command = first,
            Effect::Seal(input) => input.sealed = first,
            Effect::Plain | Effect::Terminal(_) => {}
        }
        let span = GroupSpan { tx, first, last };
        self.pending.push(Pending { span, bytes, effect });
        self.next = next;
        self.tx_floor = self.tx_floor.max(tx);
        Ok(span)
    }

    /// The group commit: writes the commit's mark and every submitted group to the active segment
    /// (the mark was given its `Seq` with the first group), syncs it **once**, and
    /// only then acknowledges them all, in submission order, and takes their ledger entries, seals,
    /// tombstones and commits into the books. The active segment is listed in a durable `HEAD`
    /// (every way a writer gets a segment publishes first), so an acknowledged group is durable and
    /// registered: invariant A.
    ///
    /// If a write or the sync fails, nothing is acknowledged: every group of the commit is in doubt,
    /// and the writer is fenced (§3.2). Committing with nothing submitted does nothing.
    ///
    /// A commit that takes the segment to [`Writer::segment_limit`] then rolls it over. If that
    /// fails, the commit's groups stay acknowledged (they are durable, and listed by the `HEAD` in
    /// place, old or new) and the writer is fenced: [`Writer::fenced`] says why.
    ///
    /// It is [`Writer::begin`], [`JournalWrite::run`] and [`Writer::finish`] in a row. If the file
    /// panics while it is written or synced, the write is [`Writer::lost`] and the panic goes on: a
    /// caller that catches it has a fenced writer with the groups in doubt, as after a failure.
    pub fn commit(&mut self) -> Result<Vec<GroupSpan>, JournalError> {
        let Some(write) = self.begin()? else { return Ok(Vec::new()) };
        // Unwind safe: the closure owns all it touches, and a panic drops it.
        match catch_unwind(AssertUnwindSafe(|| write.run())) {
            Ok(done) => self.finish(done),
            Err(panic) => {
                // Its error is the fence, which the writer keeps; the caller gets the panic.
                let _ = self.lost();
                resume_unwind(panic)
            }
        }
    }

    /// The first step of a commit: hands out the write of every submitted group, with the active
    /// segment's open file; `None` with nothing submitted. Touches no file. Until
    /// [`Writer::finish`] (or [`Writer::lost`]) the groups stay submitted, acknowledged to nobody
    /// ([`Writer::status`] says pending), and the writer takes nothing, begins nothing and neither
    /// rolls over, rotates nor restarts ([`JournalError::Writing`]).
    pub fn begin(&mut self) -> Result<Option<JournalWrite>, JournalError> {
        self.check_open()?;
        if self.pending.is_empty() {
            return Ok(None);
        }
        // The file is gone only while a write is out or after one was lost, which fences.
        let Some(sink) = self.segment.sink.take() else { return Err(JournalError::Writing) };
        let groups: Vec<Vec<u8>> = self.pending.iter_mut().map(|p| std::mem::take(&mut p.bytes)).collect();
        let len = groups.iter().map(|g| u64::try_from(g.len()).unwrap_or(u64::MAX)).fold(0, u64::saturating_add);
        self.segment.len = self.segment.len.saturating_add(len);
        let marker = Arc::new(());
        self.out = Some(Arc::downgrade(&marker));
        Ok(Some(JournalWrite::new(sink, groups, marker)))
    }

    /// The last step of a commit, with what [`JournalWrite::run`] returned: acknowledges the
    /// write's groups, takes them into the books and rolls a full segment over, or leaves them all
    /// in doubt and fences the writer, as [`Writer::commit`] says.
    ///
    /// Refuses, changing nothing and closing the file, a write that is not the one out
    /// ([`JournalError::ForeignWrite`]).
    pub fn finish(&mut self, done: WriteDone) -> Result<Vec<GroupSpan>, JournalError> {
        if !self.out.as_ref().is_some_and(|out| std::ptr::eq(out.as_ptr(), Arc::as_ptr(&done.marker))) {
            return Err(JournalError::ForeignWrite);
        }
        self.out = None;
        self.segment.sink = Some(done.sink);
        // Out of `pending` before the rollover, which numbers and clears what follows them.
        let written = std::mem::take(&mut self.pending);
        if let Err(cause) = done.result {
            return Err(self.fence_commit(written, cause));
        }
        let spans: Vec<GroupSpan> = written.iter().map(|p| p.span).collect();
        for p in &written {
            self.books.apply(p.span, &p.effect);
        }
        if let Some(last) = spans.last() {
            self.durable = last.last;
        }
        if self.segment.len >= self.segment_limit {
            // A failure fences the writer and is kept in `fenced`; the groups above stay acknowledged.
            let _ = self.roll(None, self.sealed_at_durable());
        }
        Ok(spans)
    }

    /// Ends a write that will never come back: the thread that had it ended (a panic), or it was
    /// dropped. Its groups may or may not be on the disk, so they are in doubt and the writer is
    /// fenced, as after a write that failed, and that failure is returned; [`Writer::restart`]
    /// decides each by its presence. Nothing is written twice.
    ///
    /// [`JournalError::Writing`], changing nothing, while anybody still has the write or its result:
    /// a write that takes long is not lost, and may still reach the disk. With no write out it does
    /// nothing.
    pub fn lost(&mut self) -> Result<(), JournalError> {
        let Some(out) = &self.out else { return Ok(()) };
        if out.strong_count() > 0 {
            return Err(JournalError::Writing);
        }
        // The count is read relaxed, so seeing zero orders nothing by itself. The marker's drop
        // counts down with `Release` (an `Arc` can't know beforehand that it is the last), and the
        // file was dropped before it on that thread; this fence, after the read that saw that zero,
        // pairs with it. So all the write did, the end of its file included, happened before what
        // follows here and in the restart, also when nobody joined its thread.
        fence(Ordering::Acquire);
        self.out = None;
        let written = std::mem::take(&mut self.pending);
        Err(self.fence_commit(written, IoRefusal::new(RefusalKind::Io, "the write ended without a result")))
    }

    /// Rolls the active segment over (§3.5 "rollover"): seals it at the last acknowledged `Seq`,
    /// creates the next segment and publishes `HEAD` with the old one sealed and the new one
    /// active, the commit point. Commit submitted groups first ([`JournalError::Pending`]).
    pub fn rollover(&mut self) -> Result<(), JournalError> {
        self.check_idle()?;
        self.roll(None, self.sealed_at_durable())
    }

    /// Rotates (§3.5 "rotate"): writes `payload`, the caller's state at `watermark` (every group up
    /// to it applied, and no part of a later one), durably as a checkpoint, with the journal's books
    /// as they were at `watermark` (the ledger up to it, and the inputs unfinished then); rolls the
    /// active segment over; and publishes `HEAD` naming the checkpoint and listing only the
    /// segments that hold a record after `watermark`, the commit point. The checkpoint and segments
    /// that `HEAD` drops are then retired, and the inputs settled by `watermark` leave the books.
    ///
    /// `watermark` is at or after the current one and at or before [`Writer::durable`], a snapshot
    /// of acknowledged state; otherwise it fails with [`JournalError::Watermark`] and changes
    /// nothing. It is normally the end of a group ([`Writer::durable`] is). One inside a group is
    /// accepted, and that whole group is then the checkpoint's: recovery replays only the groups
    /// after it, never part of it, so `payload` must hold that group's effect whole. The journal
    /// cannot check what `payload` holds (#690).
    pub fn checkpoint(&mut self, watermark: Seq, payload: &[u8]) -> Result<(), JournalError> {
        self.check_idle()?;
        if watermark < self.watermark || watermark > self.durable {
            return Err(JournalError::Watermark { watermark, current: self.watermark, durable: self.durable });
        }
        if payload.len() > MAX_CHECKPOINT {
            return Err(JournalError::CheckpointTooLarge { len: payload.len() });
        }
        let epoch = self.epoch.checked_add(1).ok_or(JournalError::Exhausted)?;
        let name = checkpoint_name(watermark, epoch)?;
        let at = Position { seq: watermark, tx_floor: self.tx_floor };
        if let Err(e) = check_epoch(&self.dir, self.epoch) {
            return Err(self.fence(e));
        }
        let books = self.books.at(watermark).encode();
        if let Err(e) = write_durable(self.dir.dir(), &name, &Checkpoint::encode(at, &books, payload)) {
            return Err(self.fence(e.into()));
        }
        self.roll(Some((name, watermark)), self.sealed_at_durable())?;
        self.books.prune(watermark);
        Ok(())
    }

    /// Lifts the fence by publishing a new epoch, and resolves the groups in doubt by their presence
    /// (§3.2, §3.5 fencing rule 1):
    ///
    /// 1. syncs the active segment, best effort (a lost write took its open file along: not then);
    /// 2. reads it back through recovery, as [`Writer::start`] reads a folder, and keeps every
    ///    whole group up to the first torn or incomplete one;
    /// 3. if that is more than was acknowledged, copies the segment through its last whole group
    ///    into a new file and syncs it: after a failed sync the system may serve data it has
    ///    dropped from the disk, and report a later sync of the same file as successful;
    /// 4. publishes `HEAD` with that segment (or the copy) sealed at the recovered end and a new
    ///    active one, the commit point; and only then reports the outcome, groups and invocations,
    ///    and takes the committed groups into the books.
    ///
    /// Before the commit point a crash leaves the old `HEAD`, which lists the segment as active,
    /// so the next recovery resolves the groups in doubt by presence in the same way. If reading
    /// back fails, the read stops anywhere but at a torn tail, or it finds less than was
    /// acknowledged, nothing is published and the writer stays fenced. It fails for good once
    /// another writer has published ([`JournalError::Superseded`]). On a writer that is not fenced
    /// it is a [`Writer::rollover`] that resolves nothing.
    pub fn restart(&mut self) -> Result<Resolved, JournalError> {
        self.check_not_out()?;
        if !self.pending.is_empty() {
            return Err(JournalError::Pending);
        }
        // Checked again at the publication; checked first so a superseded writer writes nothing.
        let (sealed, present) = match check_epoch(&self.dir, self.epoch).and_then(|()| self.read_back()) {
            Ok(found) => found,
            Err(e) => return Err(self.fence(e)),
        };
        let in_doubt = self.in_doubt.clone();
        let split = in_doubt.iter().take_while(|(g, _)| present.contains(g)).count();
        self.roll(None, sealed)?;
        let mut resolved = Resolved::default();
        for (i, (span, effect)) in in_doubt.iter().enumerate() {
            let committed = i < split;
            if committed {
                self.books.apply(*span, effect);
                resolved.committed.push(*span);
            } else {
                resolved.lost.push(*span);
            }
            if let Effect::Invoked(id, entry) = effect {
                let status = if committed { InvocationStatus::Committed(entry.clone()) } else { InvocationStatus::NotCommitted };
                resolved.invocations.push((id.clone(), status));
            }
        }
        Ok(resolved)
    }

    /// The active segment sealed at the last acknowledged `Seq`.
    fn sealed_at_durable(&self) -> SegmentRef {
        SegmentRef { last: Some(self.durable), ..self.segment.segment_ref() }
    }

    /// Steps 1 to 3 of [`Writer::restart`]: the active segment, or its copy, sealed at the end of
    /// its whole groups, and the groups after the last acknowledged `Seq` found whole in it.
    fn read_back(&mut self) -> Result<(SegmentRef, Vec<GroupSpan>), JournalError> {
        // Best effort: the copy below, not this sync, is what makes groups in doubt durable.
        if let Some(sink) = &mut self.segment.sink {
            let _ = sink.sync_data();
        }
        let active = self.segment.segment_ref();
        let from = Position { seq: Seq::new(active.first.get().saturating_sub(1)), tx_floor: self.tx_floor };
        let recovery = recover(&self.dir, std::slice::from_ref(&active), from)?;
        let whole = match &recovery.stop {
            Stop::End => u64::MAX,
            Stop::Torn { valid_len, .. } => *valid_len,
            stop => return Err(JournalError::Unrecoverable(stop.clone())),
        };
        let last = recovery.last();
        if last < self.durable {
            return Err(JournalError::Unrecoverable(recovery.stop));
        }
        let present = recovery.groups.iter().map(|g| g.span()).filter(|g| g.first > self.durable).collect();
        let sealed = if last > self.durable { copy_sealed(self.dir.dir(), &active, whole, last)? } else { self.sealed_at_durable() };
        Ok((sealed, present))
    }

    /// Seals the active segment as `current` (it, or a copy, with its `last`), starts the next one
    /// after it and publishes `HEAD` with it, naming `checkpoint` (a new checkpoint's name and
    /// watermark) or the current one, and listing the sealed segments that hold a record after the
    /// watermark. Fences on failure; lifts the fence on success.
    fn roll(&mut self, checkpoint: Option<(Name, Seq)>, current: SegmentRef) -> Result<(), JournalError> {
        let at = Position { seq: current.last.unwrap_or(self.durable), tx_floor: self.tx_floor };
        let (checkpoint, watermark) = checkpoint.unwrap_or_else(|| (self.checkpoint.clone(), self.watermark));
        let mut sealed = self.sealed.clone();
        sealed.push(current);
        sealed.retain(|s| s.last.is_some_and(|last| last > watermark));
        match launch(&self.dir, self.epoch, Base { checkpoint, watermark, sealed }, at) {
            Ok(Launched { segment, head }) => {
                self.segment = segment;
                self.take(head);
                Ok(())
            }
            Err(Failed { error, maybe_published }) => {
                if maybe_published {
                    self.epoch = self.epoch.saturating_add(1);
                }
                Err(self.fence(error))
            }
        }
    }
}
