//! Durability: the session's map in its recovery folder, through `journal` and `format` 0
//! (architecture §3.5, §6.0–6.3; engine PR 4 of 4).
//!
//! **Committed means durable.** With a recovery folder attached ([`Session::attach`] for a new map
//! or a map opened from a file, [`Session::recover`] after a crash), a transaction entering
//! `Committing` takes the `Seq` its journal group's first record will get as its `CommandId`; its
//! group (a header record, then its patches, the invocation's ledger entry first when it
//! has an invocation id) is written and synced by one group commit; and only then is the committed
//! map replaced and the outcome reported, with `"saved": true` (invariant A). Undo and redo journal
//! their patches the same way, so replay never needs history.
//!
//! **Any edit in one group** (P1b-D3a). A patch past one record ([`DurableOptions::part_bytes`])
//! is written as its parts (`format::parts`), consecutive records of the same group in place of
//! its one record, whatever its kind; one transaction is never split across groups. An edit whose
//! [`EditCost`] would pass [`EDIT_LIMIT`] (or the session's lower limit,
//! [`Session::with_edit_limit`]) or a group's record count is refused before anything is
//! submitted, with the reason, and so is it without a journal. Recovery assembles each patch from its parts, checked as
//! `format::parts` says, before it decodes and applies it once; a group that ends inside a patch
//! is damage, and refused. Checkpoints stay at group boundaries: a rotation snapshots the
//! committed map at [`Writer::durable`], the end of the last whole group, before a commit and never
//! between a group's write and its outcome, so no part of a patch is ever checkpointed or applied
//! alone.
//!
//! **In doubt.** If the write or sync fails, the transaction is `InDoubt` ([`Settled::InDoubt`]),
//! not committed: it stays pending and flagged, the map turns read-only ("Not saved: the disk
//! reported an error"), and [`Session::resolve`] reads the journal back and decides it by its
//! group's presence. Nothing is retried silently.
//!
//! **Exactly once across processes.** Committed invocations are in the journal's ledger (its
//! books, carried into every checkpoint): a retry in a later process returns the original result
//! (the journal keeps up to 512 bytes of it; past that, its command id and a notice) and applies
//! nothing.
//!
//! **Checkpoints** are bundles of the committed map at the journal's watermark (its id
//! floor, as of the committed map, and `Seq` high water inside), or no bundle before the first map,
//! in an envelope with the last save's watermark. The journal rotates
//! after [`DurableOptions::rotate_records`] records or [`DurableOptions::rotate_bytes`] bytes of
//! transaction groups, so while rotations succeed a recovery reads about that much journal and one
//! group past it (and the sealed inputs beside them).
//!
//! **Recovery** loads the checkpoint, replays the patches after it in order (stopping at a torn
//! tail, never applying a partial group), continues the journal ([`journal::Writer::start`], which
//! checks that `HEAD` is the one read) and reports what it restored, what the dead process may not
//! have confirmed, whether a torn tail was dropped, and the last save it found ([`Recovered`]).
//!
//! **Saving** writes the committed map as a bundle to the user's file through
//! [`ReplaceTarget::write_durable`](fantasymapcraft_base::io::ReplaceTarget::write_durable) (a temporary file, synced, renamed over the file, the folder
//! synced), then journals a `Saved` mark. **Closing** stops admission, commits everything admitted
//! through the journal's [`CloseBarrier`](journal::CloseBarrier), saves, and removes the map from the recovery folder,
//! `HEAD` first, only once the user's file is durable.
//!
//! **One writer per map.** The recovery folder's advisory lock ([`LOCK_NAME`]) is taken before
//! anything is read or written and held while the session keeps the folder: a second session or
//! process is refused ([`ToolError::Locked`]).
//!
//! **After a clean close** the invocation ledger is kept in the folder for 24 hours
//! ([`kept`](super::kept)), bound to its map, so a retry after the map is opened again from its
//! file still returns its original result.
//!
//! **Unconfirmed outcomes are never under-reported.** The session counts a commit as delivered only
//! once a call returns its outcome (`commit_next`, `settle`, a registry call, `close`, `resolve`),
//! and tells the journal the watermark of delivered commands with its next write: in every
//! transaction header, every save mark and every checkpoint (which also lists the undelivered
//! commits it holds). Recovery reports every committed transaction above the highest watermark it
//! finds as unconfirmed, whatever group commits, save marks and checkpoints came after it: at
//! worst it over-reports. Rotation runs before a commit, never between a commit and its outcome.
//! The checkpoint also carries the last save's watermark.
//!
//! **Sealed strokes** ([`strokes`], P1b-D1): a stroke's recovery envelope is journalled at its
//! seal as the transaction's sealed input, settled by its commit or a tombstone; after a crash the
//! unfinished ones are offered (Restore or Discard), never applied silently. A save writes the
//! committed map and leaves an open stroke open; a close waits for pen-up
//! ([`Session::close`] refuses while a stroke is open) or is told "Close anyway"
//! ([`Session::close_anyway`]).
//!
//! Not here yet: threads (the writer is driven inline, one transaction per group commit),
//! scheduled saves, "Save a copy" of an in-doubt view.

use std::fmt;
use std::sync::Arc;
use std::sync::atomic::{AtomicI64, Ordering as AtomicOrdering};

use fantasymapcraft_base::io::{IoRefusal, LockGuard, Name, OwnedDir, RefusalKind};
use fantasymapcraft_base::{CommandId, InvocationId, Message, ObjectId, TxId, WallClock};
use fantasymapcraft_doc::{Bookkeeping, Map};
use fantasymapcraft_format::Patch;
use fantasymapcraft_format::bundle;
use fantasymapcraft_format::parts::{PART_HEADER, Records, stored_len};
use fantasymapcraft_format::patch::MAX_PATCH_BYTES;
use fantasymapcraft_format::{Build, BundleLimits, Stamp};
use fantasymapcraft_journal as journal;
use fantasymapcraft_journal::{Group, Invocation, Invoked, JournalError, Kind, Seq, Writer};
use serde_json::{Value, json};

use super::kept::Kept;
use super::{Input, Prepared, Session, Settled, TxState};
use crate::error::{ToolError, echo};
use crate::history::Direction;
use crate::ledger::{InvocationKey, InvocationStatus, Seen};
use crate::tool::Outcome;
use apart::{Apart, Owed};

mod apart;
#[cfg(test)]
mod apart_tests;
mod in_file;
mod recover;
mod save;
mod strokes;

pub(crate) use apart::seal_cost;
pub use apart::{DiskDone, DiskWrite, MAX_BACKLOG, STROKE_RESERVE, TakeWrite, Taken};
pub use in_file::{InFile, LeftNote};
pub use recover::Readied;
pub use save::{CLOSE_WAITS_FOR_PEN_UP, CLOSE_WAITS_FOR_RECORDS, SAVE_OF_ANOTHER_MAP, SaveSnapshot, Written};
pub use strokes::{RESTORED, RecoveredStroke};

/// The recovery folder's advisory lock (§3.5 "lock").
pub const LOCK_NAME: &str = "lock";

/// The records a transaction's group holds, after the journal's own ledger entry: one header,
/// then its patches, in order. A save's group is one mark.
const HEADER: u8 = Kind::FIRST_APP;
const PATCH: u8 = Kind::FIRST_APP + 1;
const SAVED: u8 = Kind::FIRST_APP + 2;
/// A restore that gave a stroke new ids, in a group of its own written and synced before
/// [`Session::restore_stroke`] returns, so before any stroke can be sealed onto what it makes:
/// see [`Rekeys`].
const REKEYED: u8 = Kind::FIRST_APP + 3;
/// A part of a patch past one record (`format::parts`), in its transaction's group: the parts of
/// one patch follow each other, in place of its [`PATCH`] record.
const PART: u8 = Kind::FIRST_APP + 4;
/// What a program must know to go on from what follows ([`NEEDS_WITHIN`]), before the first thing that needs it, in one write with it. A
/// program that does not know this record, or what it asks for, refuses the folder whole and leaves it as it is, for one that does: without
/// it, it would go on, and its next checkpoint would leave out what a stroke it cannot read still needs ([`Rekeys::kept_for`]).
const NEEDS: u8 = Kind::FIRST_APP + 5;
/// Strokes through the land of one layer (`format::RecoveryTarget::Within`).
const NEEDS_WITHIN: u8 = 1;

/// The most bytes one edit's patches may take in the journal, as the records they are written in
/// (each patch whole, or its parts with their headers): one journal group's payload, less room
/// for the group's header record and the invocation's ledger entry. Past it an edit is refused
/// with the reason, before anything is written; a session may set a lower limit
/// ([`Session::with_edit_limit`]).
pub const EDIT_LIMIT: usize = journal::MAX_GROUP_BYTES - EDIT_RESERVE;

/// What an edit's header record counts for in its [`EditCost`]: the longest header, whatever the
/// edit, so a check before staging counts what the write will.
pub const EDIT_HEADER: usize = MAX_HEADER;

/// What one edit costs against its limit ([`EDIT_LIMIT`], or the session's,
/// [`Session::with_edit_limit`]): [`EDIT_HEADER`] for its header record, then each patch's
/// records as a journal writes them by default (whole, or its parts with their headers past one
/// record: `format::parts::stored_len` at `format::patch::MAX_PATCH_BYTES`), and how many records
/// those are.
///
/// The one count of an edit's size. Every commit is checked with it before anything is published,
/// journalled or not; and the checks made before staging (a stroke's records, `tools`'
/// `object.delete` for the deletion and for its undo) use it too, so an edit they let through is
/// never refused for its size when it is written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EditCost {
    bytes: usize,
    records: usize,
}

impl Default for EditCost {
    fn default() -> EditCost {
        EditCost::new()
    }
}

impl EditCost {
    /// An edit of no patches: its header alone.
    pub fn new() -> EditCost {
        EditCost { bytes: EDIT_HEADER, records: 0 }
    }

    /// Adds `patch`, counted without being kept (the count stops just past [`EDIT_LIMIT`]).
    pub fn add(&mut self, patch: &Patch) -> &mut EditCost {
        self.add_stored(crate::stroke::record_bytes(patch, EDIT_LIMIT))
    }

    /// Adds a patch whose records take `stored` bytes (`format::parts::stored_len` at
    /// `MAX_PATCH_BYTES`): every record but the last of a patch in parts is one record's bytes, so
    /// their count follows from `stored`.
    pub fn add_stored(&mut self, stored: usize) -> &mut EditCost {
        self.bytes = self.bytes.saturating_add(stored);
        self.records = self.records.saturating_add(stored.div_ceil(MAX_PATCH_BYTES).max(1));
        self
    }

    /// The bytes the edit costs, its header included.
    pub fn bytes(&self) -> usize {
        self.bytes
    }

    /// Refuses the edit, with the reason, when it costs more than `limit` bytes or more records
    /// than one group holds beside its header and ledger entry.
    pub fn check(&self, limit: usize) -> Result<(), ToolError> {
        if self.bytes > limit {
            return Err(too_large(limit));
        }
        if self.records > EDIT_RECORDS {
            return Err(too_many_records());
        }
        Ok(())
    }
}

fn too_many_records() -> ToolError {
    ToolError::Failed(Message::new("This edit is too large to store: it would take more records than one edit can hold. Make it in smaller steps."))
}

/// Room in a group beside its patches: the header (at most [`MAX_HEADER`]) and a ledger entry
/// (at most `journal::ledger::MAX_ENTRY_COST`), with margin.
const EDIT_RESERVE: usize = 64 * 1024;

/// The most records one edit's patches may take: a group's, less its header and ledger entry.
const EDIT_RECORDS: usize = journal::MAX_GROUP_RECORDS as usize - 2;

/// The magic of a checkpoint's envelope.
const CHECKPOINT_MAGIC: &[u8; 4] = b"FMEC";
const CHECKPOINT_VERSION: u8 = 3;

/// The longest header record: a command id, a transaction id and an undo or redo's step.
const MAX_HEADER: usize = 512;

/// How a session keeps its recovery folder.
#[derive(Clone)]
pub struct DurableOptions {
    /// The host's wall clock: when a closed map's kept invocation ledger expires (§3.2).
    pub clock: Arc<dyn WallClock>,
    /// What checkpoints say wrote them, and when.
    pub stamp: Stamp,
    /// Rotate (checkpoint and compact) once this many records follow the checkpoint (§3.5: 2,000).
    pub rotate_records: u64,
    /// Rotate once the transaction groups written since the checkpoint hold this many payload
    /// bytes (256 MiB, a group's limit), so a recovery reads about this and one group past it.
    pub rotate_bytes: u64,
    /// Roll the active segment over at this many bytes (§3.5: 16 MB).
    pub segment_limit: u64,
    /// Write a patch longer than this many bytes in parts (`format::parts`): one record,
    /// `format::patch::MAX_PATCH_BYTES`, by default; smaller only to test the layout, within
    /// `format::parts::record_limit`.
    pub part_bytes: usize,
    /// The caps a checkpoint is written within (and read back with).
    pub limits: BundleLimits,
}

impl DurableOptions {
    /// The defaults of §3.5, with `stamp` and the host's wall `clock`.
    pub fn new(stamp: Stamp, clock: Arc<dyn WallClock>) -> DurableOptions {
        DurableOptions {
            clock,
            stamp,
            rotate_records: 2000,
            rotate_bytes: journal::MAX_GROUP_BYTES as u64,
            segment_limit: journal::SEGMENT_LIMIT,
            part_bytes: fantasymapcraft_format::patch::MAX_PATCH_BYTES,
            limits: BundleLimits::default(),
        }
    }
}

impl Journal {
    /// The wall clock's time, never earlier than a time this session has already seen.
    fn now_ms(&self) -> i64 {
        let now = self.options.clock.unix_ms();
        self.seen_ms.fetch_max(now, AtomicOrdering::SeqCst).max(now)
    }
}

impl fmt::Debug for DurableOptions {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DurableOptions")
            .field("stamp", &self.stamp)
            .field("rotate_records", &self.rotate_records)
            .field("rotate_bytes", &self.rotate_bytes)
            .field("segment_limit", &self.segment_limit)
            .field("part_bytes", &self.part_bytes)
            .field("limits", &self.limits)
            .finish_non_exhaustive()
    }
}

/// A recovery folder in use: its writer, the lock that makes it this session's, and the last save.
struct Journal {
    writer: Writer,
    options: DurableOptions,
    /// The watermark of the last save this session made or recovery found, if any.
    saved: Option<u64>,
    /// The invocation ledger an earlier clean close kept in the folder (§3.2).
    kept: Option<Kept>,
    /// The latest wall-clock time this session has seen: expiry is judged by it, so setting the
    /// clock back never brings an expired entry back.
    seen_ms: AtomicI64,
    /// When the map was last edited, as its folder says it: setting the clock back never makes an edit older.
    edited_ms: i64,
    /// The kept ledger's undelivered commits were reported (by the attach or recovery that
    /// returned them): the next write rewrites the file without them.
    reported: bool,
    /// Last rotation refusal announced; cleared only by a successful checkpoint.
    rotation_refusal: Option<String>,
    /// Recovered strokes being restored ([`strokes`]): this session's transaction, and the one its
    /// envelope was sealed as, which its commit is written as.
    restored: std::collections::BTreeMap<TxId, journal::TxId>,
    /// Transactions whose sealed input this session submitted and that have not ended: their
    /// tombstone is owed if they end uncommitted, even while the seal is in doubt.
    sealing: std::collections::BTreeSet<journal::TxId>,
    /// Tombstones owed and not durable yet ([`strokes`]).
    endings: Vec<strokes::Ending>,
    /// At least the id floor a recovery's replay of this folder reaches at its end: the
    /// checkpoint's, raised past the ids every group written since reserved. A patch replays only
    /// if each id it gives is at or past the floor the groups before it reached
    /// ([`format::Patch`](fantasymapcraft_format::Patch)), so a restored stroke keeps the ids
    /// reserved when it was drawn only while they are past this ([`strokes`]).
    replay_floor: u64,
    /// Restored strokes given new ids: the ids each now reserves, and the objects' aliases.
    rekeys: Rekeys,
    /// The payload bytes of the transaction groups submitted since the checkpoint (those a
    /// recovery replays): a rotation is due past [`DurableOptions::rotate_bytes`].
    since_checkpoint: u64,
    /// The requests that wait for a write of the host's, and that write ([`apart`]).
    apart: Apart,
    /// Dropped last, after the writer: the folder stays this session's until nothing writes it. A
    /// write that is out has a share of it.
    lock: Arc<dyn LockGuard>,
}

/// The session's recovery folder, if it has one. A clone has none: it is an in-memory session,
/// and says so in every outcome.
#[derive(Default)]
pub(crate) struct Attached(Option<Box<Journal>>);

impl Clone for Attached {
    fn clone(&self) -> Self {
        Attached(None)
    }
}

impl fmt::Debug for Attached {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.0 {
            None => f.write_str("in memory"),
            Some(j) => write!(f, "journal at {} (epoch {}, fenced: {})", j.writer.durable().get(), j.writer.head().epoch, j.writer.fenced().is_some()),
        }
    }
}

/// Why a transaction's group was not acknowledged.
pub(crate) enum Unwritten {
    /// Refused before anything was written: no `Seq` is consumed, the transaction fails.
    Refused(ToolError),
    /// Written, perhaps: the write or sync failed (§3.2 `InDoubt`).
    InDoubt(ToolError),
}

/// The title bar's state (§6.3).
#[derive(Clone, Debug, PartialEq)]
pub enum SaveState {
    /// Every committed edit is durable in the recovery folder.
    Saved,
    /// Edits are pending, or (with writes apart) a stroke's withdrawal waits: saved once written.
    Saving,
    /// Edits are not being saved, with the reason.
    NotSaved(Message),
}

impl SaveState {
    /// The state's machine name.
    pub fn id(&self) -> &'static str {
        match self {
            SaveState::Saved => "saved",
            SaveState::Saving => "saving",
            SaveState::NotSaved(_) => "not_saved",
        }
    }
}

/// What a save wrote.
#[derive(Clone, Debug, PartialEq)]
pub struct Saved {
    /// The last `Seq` (command) the file includes: its `seq_high_water`.
    pub watermark: u64,
    /// Pending edits not in the file (saved later).
    pub pending: usize,
    /// The BLAKE3 hash of the file's bytes.
    pub digest: [u8; 32],
    /// What did not go as it should beside the file itself (the journal's mark).
    pub notices: Vec<Message>,
}

/// A transaction recovered from the last group commit of the dead process: saved, but the process
/// may not have confirmed it (§3.2 "Durable but unconfirmed").
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unconfirmed {
    pub command: CommandId,
    pub tx: Option<TxId>,
    /// Its invocation id, if it had one: `invocation.status` now answers committed.
    pub invocation: Option<InvocationId>,
}

/// What a recovery found (§3.5 "Recovery", step 4).
#[derive(Clone, Debug, PartialEq)]
pub struct Recovered {
    /// Transactions replayed after the checkpoint.
    pub restored: usize,
    /// The last `Seq` recovered: the session continues after it.
    pub last: u64,
    /// The transactions of the last group commit before the crash.
    pub unconfirmed: Vec<Unconfirmed>,
    /// Whether a torn tail (a group commit cut short, never acknowledged) was dropped.
    pub torn_tail: bool,
    /// The watermark of the last save recorded after the checkpoint, if any: the user's file holds
    /// everything up to it, and nothing after.
    pub saved_at: Option<u64>,
    /// What did not go as it should (a kept invocation ledger that could not be read).
    pub notices: Vec<Message>,
    /// The strokes sealed and never committed, withdrawn or failed, in the order they were sealed:
    /// offered with Restore or Discard (D66), never applied silently.
    /// [`Session::recovered_strokes`] says which can be restored with the packs then loaded.
    pub strokes: Vec<TxId>,
}

/// The map a recovery folder holds, as far as a person needs to tell it from another ([`Session::left_in`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LeftMap {
    pub title: String,
    pub kind: fantasymapcraft_doc::MapKind,
    /// When it was last edited, or opened if it was not edited since: Unix time, in milliseconds.
    pub edited_ms: i64,
}

/// What a recovery says when it dropped a group commit cut short ([`Recovered::torn_tail`]).
pub const TORN_TAIL: &str = "The last write before the crash was cut short and never confirmed; it was dropped.";

/// What a recovery says of edits saved just before the crash whose callers may not have been told
/// ([`Recovered::unconfirmed`]). `{edits}`: their commands, with their request ids.
pub const UNCONFIRMED: &str =
    "Edits saved just before the editor stopped may not have been reported as saved: {edits}. They are in the map; check it before sending them again.";

impl Recovered {
    /// What a host tells its caller about this recovery (rule 15), in the words every host uses:
    /// its notices, the dropped torn tail ([`TORN_TAIL`]) and the unconfirmed edits
    /// ([`UNCONFIRMED`]).
    pub fn report(&self) -> Vec<Message> {
        let mut out = self.notices.clone();
        if self.torn_tail {
            out.push(Message::new(TORN_TAIL));
        }
        if !self.unconfirmed.is_empty() {
            let edits: Vec<String> = self
                .unconfirmed
                .iter()
                .map(|u| match &u.invocation {
                    Some(id) => format!("{} (request {})", u.command, echo(id.as_str())),
                    None => u.command.to_string(),
                })
                .collect();
            out.push(Message::new(UNCONFIRMED).with("edits", fantasymapcraft_base::Arg::Literal(edits.join(", "))));
        }
        out
    }
}

/// What a close left in the recovery folder: whether the next start offers the map from it.
///
/// Clearing a folder removes `HEAD` first and durably, then the map's other files (`remove_map`
/// in `save`). A failure before `HEAD` goes leaves the folder offering the map; a failure after
/// `HEAD` is gone cannot: the offer needs `HEAD`, however many files remain. One status tells
/// those apart, because a single "kept" answer would promise recovery in the second case.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Recovery {
    /// The folder was cleared: `HEAD` and the map's files are gone (the lock and the kept
    /// invocation ledger may remain), so nothing is offered at the next start.
    #[default]
    Cleared,
    /// The folder still holds the map with its `HEAD`, so the map is offered at the next start:
    /// clearing was not tried (no file was given, or strokes still wait), or it was refused
    /// before `HEAD` went (restarting the writer, writing the kept ledger, or removing `HEAD`).
    Kept,
    /// Clearing began but did not finish: `HEAD` is gone, so nothing is offered at the next
    /// start, but files may remain. Clearing stops at the failure, so what `HEAD` named is
    /// still beside a `HEAD` whose removal was never synced, which a power loss may bring back.
    Incomplete,
}

/// What a close did.
#[derive(Clone, Debug, PartialEq)]
pub struct Closed {
    /// How each transaction the close barrier waited for settled, in order, with its outcome.
    pub settled: Vec<Settled>,
    /// The final save, when the close was given the user's file.
    pub saved: Option<Saved>,
    /// What the close left in the recovery folder ([`Recovery`]): only [`Recovery::Kept`] is
    /// offered again at the next start. A clearing that stopped after `HEAD` went is
    /// [`Recovery::Incomplete`] (said in `notices`), never `Kept`.
    pub recovery: Recovery,
    /// Whether closing discarded work, with deliberately cautious answers from `close_discard`:
    /// an opened map with a recovery folder and no committed edits since opening reports `false`
    /// without writing a kept ledger. Undo back to the opened state and a recovered, unedited
    /// session report `true` unless a successful save covers their commits. A session without
    /// a recovery folder reports `true` even for an opened, unedited map.
    pub discarded: bool,
    pub notices: Vec<Message>,
}

fn journal_detail(e: &JournalError) -> String {
    echo(&e.to_string())
}

fn not_saved(e: &JournalError) -> ToolError {
    ToolError::NotSaved { detail: journal_detail(e) }
}

fn io_not_saved(e: &IoRefusal) -> ToolError {
    ToolError::NotSaved { detail: echo(e.detail()) }
}

fn folder_error(detail: impl AsRef<str>) -> ToolError {
    ToolError::RecoveryFolder { detail: echo(detail.as_ref()) }
}

fn lock_name() -> Result<Name, ToolError> {
    Name::new(LOCK_NAME).map_err(|e| folder_error(e.detail()))
}

/// Takes the folder's lock: [`ToolError::Locked`] while another session or process holds it.
fn take_lock(folder: &OwnedDir) -> Result<Arc<dyn LockGuard>, ToolError> {
    folder.dir().try_lock(&lock_name()?).map(Arc::from).map_err(|e| if e.kind() == RefusalKind::Locked { ToolError::Locked } else { folder_error(e.detail()) })
}

fn journal_tx(tx: TxId) -> Option<journal::TxId> {
    journal::TxId::new(tx.get())
}

fn journal_id(id: &InvocationId) -> Result<journal::InvocationId, ToolError> {
    journal::InvocationId::new(id.as_str().as_bytes().to_vec()).ok_or_else(|| ToolError::bad_params("the request id is too long for the journal"))
}

impl Journal {
    /// Journals and syncs a restore's new ids and alias ([`REKEYED`], [`Rekeys`]), then keeps them;
    /// with writes apart ([`apart`]) they wait, before everything that will use them.
    fn write_rekeyed(&mut self, tx: journal::TxId, reserved: (u64, u64), alias: Option<(ObjectId, ObjectId)>) -> Result<(), ToolError> {
        if let Some(e) = self.writer.fenced() {
            return Err(not_saved(e));
        }
        self.put(Owed::rekeyed(Rekeys::record(tx, reserved, alias))?, 0).map_err(|e| not_saved(&e))?;
        self.rekeys.reserved.insert(tx, reserved);
        if let Some((from, to)) = alias {
            self.rekeys.aliases.insert(from, to);
        }
        Ok(())
    }
}

/// Why an edit whose records would take more than `limit` bytes is not stored.
pub(crate) fn too_large(limit: usize) -> ToolError {
    let mib = fantasymapcraft_base::Arg::Number(((limit as f64) / f64::from(1u32 << 20) * 10.0).round() / 10.0);
    ToolError::Failed(
        Message::new("This edit is too large to store: writing it would take more than {limit} MiB, the most one edit holds. Make it in smaller steps.")
            .with("limit", mib),
    )
}

fn app_kind(kind: u8) -> Result<Kind, ToolError> {
    Kind::app(kind).ok_or(ToolError::internal("A journal record kind is reserved."))
}

/// Restored strokes given new ids ([`REKEYED`]; architecture §3.5 "Sealed inputs").
///
/// A stroke restored after edits took ids past the ones its envelope reserved cannot have those
/// again (a recovery's replay could not give them), so it takes new ids. Strokes sealed onto what
/// it makes name the new object, and strokes sealed earlier name the old one. Both must find it
/// after any later crash, so the restore itself journals the new reservation and the alias from
/// the old object to the new one, synced before the restore returns: before any stroke can be
/// sealed onto it, so a recovery that finds such a stroke's envelope finds the alias too (the
/// journal recovers a prefix). A recovery keeps the new ids free and restores the stroke with them
/// again; when even those have been passed, it takes newer ones and adds an alias, so aliases form
/// chains. Checkpoints carry the reservations of unfinished strokes and the aliases their targets
/// reach.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Rekeys {
    /// The ids `[first, end)` an unfinished restored stroke reserves now, by the transaction it was
    /// sealed as.
    pub reserved: std::collections::BTreeMap<journal::TxId, (u64, u64)>,
    /// An object id an envelope or an earlier restore named, and the one a restore made instead.
    pub aliases: std::collections::BTreeMap<ObjectId, ObjectId>,
}

/// The most entries of each kind a checkpoint carries.
const MAX_REKEYS: u32 = 65_536;

impl Rekeys {
    /// The object `id` names now: its aliases followed to the end.
    pub(crate) fn resolve(&self, mut id: ObjectId) -> ObjectId {
        for _ in 0..self.aliases.len() {
            match self.aliases.get(&id) {
                Some(next) => id = *next,
                None => break,
            }
        }
        id
    }

    /// A [`REKEYED`] record: the transaction, its new ids, and the alias (`0, 0` without one).
    pub(crate) fn record(tx: journal::TxId, reserved: (u64, u64), alias: Option<(ObjectId, ObjectId)>) -> Vec<u8> {
        let (from, to) = alias.map_or((0, 0), |(f, t)| (f.raw(), t.raw()));
        [tx.get(), reserved.0, reserved.1, from, to].iter().flat_map(|w| w.to_le_bytes()).collect()
    }

    /// Applies a [`REKEYED`] record.
    pub(crate) fn apply(&mut self, payload: &[u8]) -> Result<(), ToolError> {
        let malformed = || folder_error("a restored stroke's new ids are malformed");
        let words: Vec<u64> = payload.as_chunks::<8>().0.iter().map(|c| u64::from_le_bytes(*c)).collect();
        let [tx, first, end, from, to] = words.as_slice() else { return Err(malformed()) };
        if payload.len() != 40 || first > end {
            return Err(malformed());
        }
        self.reserved.insert(journal::TxId::new(*tx).ok_or_else(malformed)?, (*first, *end));
        if let (Some(from), Some(to)) = (ObjectId::from_raw(*from), ObjectId::from_raw(*to)) {
            self.aliases.insert(from, to);
        }
        Ok(())
    }

    /// What a checkpoint must carry for the unfinished inputs `unfinished` (each with the object
    /// its envelope paints on, if it paints on one): their reservations, and every alias their
    /// targets reach.
    pub(crate) fn kept_for(&self, unfinished: &[(journal::TxId, Option<ObjectId>)]) -> Rekeys {
        let mut kept = Rekeys::default();
        for (tx, target) in unfinished {
            if let Some(r) = self.reserved.get(tx) {
                kept.reserved.insert(*tx, *r);
            }
            let mut id = *target;
            for _ in 0..self.aliases.len() {
                let Some(next) = id.and_then(|i| self.aliases.get(&i).map(|n| (i, *n))) else { break };
                kept.aliases.insert(next.0, next.1);
                id = Some(next.1);
            }
        }
        kept
    }

    fn encode(&self, out: &mut Vec<u8>) -> Result<(), ToolError> {
        let too_many = || ToolError::internal("Too many restored strokes were given new ids.");
        let count = |n: usize| u32::try_from(n).ok().filter(|&n| n <= MAX_REKEYS).ok_or_else(too_many);
        out.extend_from_slice(&count(self.reserved.len())?.to_le_bytes());
        for (tx, (first, end)) in &self.reserved {
            for w in [tx.get(), *first, *end] {
                out.extend_from_slice(&w.to_le_bytes());
            }
        }
        out.extend_from_slice(&count(self.aliases.len())?.to_le_bytes());
        for (from, to) in &self.aliases {
            out.extend_from_slice(&from.raw().to_le_bytes());
            out.extend_from_slice(&to.raw().to_le_bytes());
        }
        Ok(())
    }
}

/// The checkpoint of `map` at `watermark`: a bundle, or no bytes before the first map.
/// Callers reserve an estimated three uncompressed buffers: JSON, ZIP, and this envelope's
/// copy of the ZIP (the archive limit per copy when no prior encoded size is known).
///
/// The bundle goes in an envelope with the watermark of the last save, so the relation of the
/// user's file to the recovered map survives the rotation that retires the save's mark, and with
/// what strokes still waiting to be restored need of [`Rekeys`], which survives the rotation that
/// retires its [`REKEYED`] records: `FMEC`, a version byte, a presence byte and the save
/// watermark, the delivery, the rekeys (from version 2; version 3 is that with a stroke waiting that needs [`NEEDS_WITHIN`]), then the bundle, which says when the last edit, `watermark`, was made.
fn checkpoint(
    map: Option<&Map>,
    bk: &Bookkeeping,
    (watermark, edited_ms): (Seq, i64),
    saved: Option<u64>,
    delivery: &Delivery,
    (rekeys, within): (&Rekeys, bool),
    options: &DurableOptions,
) -> Result<Vec<u8>, ToolError> {
    let mut out = CHECKPOINT_MAGIC.to_vec();
    // As older programs read it, but where a stroke waits that they do not know ([`NEEDS`]).
    out.push(if within { CHECKPOINT_VERSION } else { CHECKPOINT_VERSION - 1 });
    out.push(u8::from(saved.is_some()));
    out.extend_from_slice(&saved.unwrap_or(0).to_le_bytes());
    out.extend_from_slice(&delivery.watermark.to_le_bytes());
    let count = u32::try_from(delivery.undelivered.len())
        .ok()
        .filter(|&n| n <= MAX_UNDELIVERED)
        .ok_or(ToolError::internal("Too many outcomes wait to be returned."))?;
    out.extend_from_slice(&count.to_le_bytes());
    for (command, tx) in &delivery.undelivered {
        out.extend_from_slice(&command.to_le_bytes());
        out.extend_from_slice(&tx.get().to_le_bytes());
    }
    rekeys.encode(&mut out)?;
    if let Some(map) = map {
        let stamp = Stamp::new(options.stamp.app_version(), options.stamp.created_ms(), edited_ms).map_err(|e| ToolError::from_explain(&e))?;
        out.extend(bundle::write_checkpoint(map, bk, watermark, &stamp, &options.limits, Build::CURRENT).map_err(|e| ToolError::from_explain(&e))?);
    }
    Ok(out)
}

/// What encoding `payload`'s map takes, for the next save's estimate: a checkpoint's size, its bundle unpacked.
fn checkpoint_size(payload: &[u8], limits: &BundleLimits) -> u64 {
    let len = u64::try_from(payload.len()).unwrap_or(u64::MAX);
    open_checkpoint(payload).ok().and_then(|e| fantasymapcraft_format::zip::unpacked_size(e.bundle, limits).ok()).map_or(len, |unpacked| unpacked.max(len))
}

/// Which committed transactions' outcomes were returned: every command at or below `watermark`,
/// and none of `undelivered` (above it).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Delivery {
    pub watermark: u64,
    pub undelivered: Vec<(u64, TxId)>,
}

/// The most undelivered transactions a checkpoint lists.
const MAX_UNDELIVERED: u32 = 65_536;

/// A checkpoint's envelope read back.
struct Envelope<'a> {
    /// The last save's watermark.
    saved: Option<u64>,
    delivery: Delivery,
    /// The rekeys (none in version 1).
    rekeys: Rekeys,
    /// The bundle: empty before the first map.
    bundle: &'a [u8],
}

/// Reads a checkpoint's envelope ([`checkpoint`]).
fn open_checkpoint(payload: &[u8]) -> Result<Envelope<'_>, ToolError> {
    let malformed = || folder_error("the checkpoint's envelope is malformed or of another version");
    let mut r = payload;
    let mut take = |n: usize| -> Result<&[u8], ToolError> {
        let (head, rest) = r.split_at_checked(n).ok_or_else(malformed)?;
        r = rest;
        Ok(head)
    };
    let word = |b: &[u8]| b.try_into().map(u64::from_le_bytes).map_err(|_| malformed());
    if take(4)? != CHECKPOINT_MAGIC {
        return Err(malformed());
    }
    let version = *take(1)?.first().ok_or_else(malformed)?;
    if !(1..=CHECKPOINT_VERSION).contains(&version) {
        return Err(malformed());
    }
    let flag = take(1)?;
    let saved = word(take(8)?)?;
    let saved = match flag {
        [0] => None,
        [1] => Some(saved),
        _ => return Err(malformed()),
    };
    let watermark = word(take(8)?)?;
    let count = take(4)?.try_into().map(u32::from_le_bytes).map_err(|_| malformed())?;
    if count > MAX_UNDELIVERED {
        return Err(malformed());
    }
    let mut undelivered = Vec::new();
    for _ in 0..count {
        let command = word(take(8)?)?;
        let tx = TxId::new(word(take(8)?)?).ok_or_else(malformed)?;
        undelivered.push((command, tx));
    }
    let mut rekeys = Rekeys::default();
    if version >= 2 {
        let count = take(4)?.try_into().map(u32::from_le_bytes).map_err(|_| malformed())?;
        if count > MAX_REKEYS {
            return Err(malformed());
        }
        for _ in 0..count {
            let tx = journal::TxId::new(word(take(8)?)?).ok_or_else(malformed)?;
            let (first, end) = (word(take(8)?)?, word(take(8)?)?);
            if first > end {
                return Err(malformed());
            }
            rekeys.reserved.insert(tx, (first, end));
        }
        let count = take(4)?.try_into().map(u32::from_le_bytes).map_err(|_| malformed())?;
        if count > MAX_REKEYS {
            return Err(malformed());
        }
        for _ in 0..count {
            let from = ObjectId::from_raw(word(take(8)?)?).ok_or_else(malformed)?;
            let to = ObjectId::from_raw(word(take(8)?)?).ok_or_else(malformed)?;
            rekeys.aliases.insert(from, to);
        }
    }
    Ok(Envelope { saved, delivery: Delivery { watermark, undelivered }, rekeys, bundle: r })
}

/// A transaction's header record: what wrote it, for whoever reads the journal (replay applies
/// only the patches).
///
/// It also carries `delivered`, the watermark of returned outcomes as this write found it, so a
/// recovery knows which committed transactions may never have reached their callers, and `at`, the
/// wall clock's time, for [`LeftMap`].
fn header(input: &Input, delivered: u64, at: i64) -> Result<Vec<u8>, ToolError> {
    let mut h = json!({ "tool": input.spec.id, "tx": input.tx.get(), "delivered": delivered, "at": at });
    if let (Some(m), Value::Object(o)) = (&input.history, &mut h) {
        let direction = match m.direction {
            Direction::Undo => "revert",
            Direction::Redo => "reapply",
        };
        o.insert(direction.into(), json!(m.of.get()));
    }
    let bytes = serde_json::to_vec(&h).map_err(|_| ToolError::internal("A journal header did not encode."))?;
    if bytes.len() > MAX_HEADER {
        return Err(ToolError::internal("A journal header is over its size limit."));
    }
    Ok(bytes)
}

impl Attached {
    pub(crate) fn is_attached(&self) -> bool {
        self.0.is_some()
    }

    /// The `CommandId` of the next transaction to commit: the `Seq` its group's first record gets,
    /// or, without a journal, the one after `last`.
    pub(crate) fn next_command(&self, last: u64) -> Result<CommandId, ToolError> {
        let next = match &self.0 {
            Some(j) => j.writer.next_group().map_err(|e| not_saved(&e))?.get(),
            None => last.checked_add(1).ok_or(ToolError::internal("The session has used every command id."))?,
        };
        CommandId::new(next).ok_or(ToolError::internal("The session has used every command id."))
    }

    /// Writes and syncs a transaction's group (one group commit): `Ok` once it is durable and
    /// listed (invariant A). Its patches are written whole or in parts (`format::parts`), all in
    /// this one group. Journalled or not, an edit whose [`EditCost`] passes `limit` or a group's
    /// records is refused first, with the reason, before anything is submitted or published;
    /// without a journal that check is all, its patches counted without being encoded.
    pub(crate) fn write(
        &mut self,
        input: &Input,
        invocation: Option<&InvocationKey>,
        prepared: &Prepared,
        delivered: u64,
        limit: usize,
    ) -> Result<(), Unwritten> {
        self.submit(input, invocation, prepared, delivered, limit).map_err(Unwritten::Refused)?;
        let Some(j) = self.0.as_mut() else { return Ok(()) };
        j.writer.commit().map_err(|e| Unwritten::InDoubt(ToolError::InDoubt { tx: input.tx.get(), detail: journal_detail(&e) }))?;
        self.committed(input.tx);
        Ok(())
    }

    /// Transaction `tx`'s group is durable: its sealed input, if it had one, is settled.
    fn committed(&mut self, tx: TxId) {
        let Some(j) = self.0.as_mut() else { return };
        if let Some(sealed) = j.restored.remove(&tx).or_else(|| journal_tx(tx)) {
            j.sealing.remove(&sealed);
        }
    }

    /// The first half of [`Attached::write`]: everything that can refuse the group, and its
    /// submission to the writer, which the next commit (or write apart) writes.
    pub(crate) fn submit(
        &mut self,
        input: &Input,
        invocation: Option<&InvocationKey>,
        prepared: &Prepared,
        delivered: u64,
        limit: usize,
    ) -> Result<(), ToolError> {
        let Some(j) = self.0.as_mut() else {
            let mut cost = EditCost::new();
            for p in &prepared.staged.patches {
                cost.add(p).check(limit)?;
            }
            return Ok(());
        };
        if let Some(e) = j.writer.fenced() {
            return Err(not_saved(e));
        }
        // Checked before anything is submitted, so the outcome's command is the group's.
        if j.writer.next_group().ok().map(|s| s.get()) != Some(prepared.command.get()) {
            return Err(ToolError::internal("The journal's next Seq is not the transaction's command id."));
        }
        // Never a group a recovery could not replay: ids below the floor the groups before it
        // reach (nothing but a restored stroke's reserved ids could be).
        if let (Some(first), Some(end)) = (input.first_id(), input.ids_end())
            && first < end
            && first < j.replay_floor
        {
            return Err(ToolError::internal("This edit's ids could not be replayed after the edits before it; nothing was applied."));
        }
        // A restored stroke commits as the transaction its envelope was sealed as, which settles it.
        let tx = j.restored.get(&input.tx).copied().or_else(|| journal_tx(input.tx));
        let split = j.options.part_bytes;
        let edited_ms = j.now_ms().max(j.edited_ms);
        let records = (|| {
            let header = header(input, delivered, edited_ms)?;
            let mut bytes = header.len();
            let mut cost = EditCost::new();
            let mut group = Group::new(tx).record(app_kind(HEADER)?, header);
            for p in &prepared.staged.patches {
                let records = p.encode_records(Build::CURRENT, split).map_err(|e| match e {
                    fantasymapcraft_format::FormatError::TooLarge { .. } => too_large(limit),
                    e => ToolError::from_explain(&e),
                })?;
                // Counted as written at one record's split, whatever `part_bytes` is, so the
                // checks before staging count the same bytes.
                let encoded = match &records {
                    Records::Whole(b) => b.len(),
                    Records::Parts(_) => records.bytes().saturating_sub(records.count().saturating_mul(PART_HEADER)),
                };
                cost.add_stored(stored_len(encoded, MAX_PATCH_BYTES)).check(limit)?;
                bytes = bytes.saturating_add(records.bytes());
                // Only smaller test parts can take more than that; never past a group.
                if bytes > EDIT_LIMIT {
                    return Err(too_large(EDIT_LIMIT));
                }
                group = match records {
                    Records::Whole(b) => group.record(app_kind(PATCH)?, b),
                    Records::Parts(parts) => parts.into_iter().try_fold(group, |g, part| Ok::<_, ToolError>(g.record(app_kind(PART)?, part)))?,
                };
                if group.len() > EDIT_RECORDS + 1 {
                    return Err(too_many_records());
                }
            }
            Ok((group, bytes))
        })();
        let (group, bytes) = records?;
        let submitted = match invocation {
            None => j.writer.submit(group).map(|_| ()),
            Some(k) => {
                let id = journal_id(&k.id)?;
                let outcome = serde_json::to_vec(&prepared.value).map_err(|_| ToolError::internal("An outcome did not encode."))?;
                match j.writer.invoke(Invocation { id, fingerprint: k.fingerprint.to_vec(), outcome }, group) {
                    Ok(Invoked::Submitted(_)) => Ok(()),
                    Ok(Invoked::Known(_)) => return Err(ToolError::internal("The journal already knew this request; nothing was applied.")),
                    Err(e) => Err(e),
                }
            }
        };
        submitted.map_err(|e| not_saved(&e))?;
        // Submitted: a recovery may replay it, committed or in doubt.
        j.edited_ms = edited_ms;
        // Its dependents' block too, used or not (R5 AD1a).
        j.replay_floor = j.replay_floor.max(input.ids_end().unwrap_or(0));
        j.since_checkpoint = j.since_checkpoint.saturating_add(u64::try_from(bytes).unwrap_or(u64::MAX));
        Ok(())
    }
}

impl Session {
    /// The delivery state as the journal is told it: see [`Delivery`].
    fn delivery(&self) -> Delivery {
        Delivery { watermark: self.delivered_watermark(), undelivered: self.undelivered.iter().map(|(c, t)| (*c, *t)).collect() }
    }

    /// Whether this session's map has a recovery folder: its committed edits are durable.
    pub fn is_durable(&self) -> bool {
        self.journal.is_attached()
    }

    /// When the map was last edited here, as the recovery folder has it, a Unix time in milliseconds: the time it was attached
    /// before the first edit, and `None` without a recovery folder.
    pub fn last_edit_ms(&self) -> Option<i64> {
        self.journal.0.as_ref().map(|j| j.edited_ms)
    }

    /// The open map, when this session holds its lock: that of the recovery folder it is attached to.
    pub fn holds(&self) -> Option<fantasymapcraft_base::MapId> {
        self.map().filter(|_| self.is_durable()).map(|m| m.meta().id)
    }

    /// Refuses edits while a close runs, while a transaction is in doubt and while the journal is
    /// fenced (the map is read-only until [`Session::resolve`]).
    pub(crate) fn check_writable(&self) -> Result<(), ToolError> {
        if self.closing {
            return Err(ToolError::Closing);
        }
        if let Some(p) = self.pending.front().filter(|p| p.state == TxState::InDoubt) {
            return Err(ToolError::InDoubt { tx: p.input.tx.get(), detail: echo("an earlier edit is in doubt") });
        }
        match &self.journal.0 {
            Some(j) => match (j.writer.fenced(), j.apart.halted()) {
                (Some(e), _) => Err(not_saved(e)),
                (None, Some(e)) => Err(e.clone()),
                (None, None) => Ok(()),
            },
            None => Ok(()),
        }
    }

    /// The transaction in doubt, if one is (§3.2): its id, the command id it was written as, and
    /// the map it gives if its group turns out to be durable (what the view shows, flagged).
    pub fn in_doubt(&self) -> Option<(TxId, CommandId, Option<&Map>)> {
        let p = self.pending.front().filter(|p| p.state == TxState::InDoubt)?;
        let prepared = p.prepared.as_ref()?;
        Some((p.input.tx, prepared.command, prepared.staged.map.as_ref()))
    }

    /// The title bar's state (§6.3): saving while edits are pending, saved once they are durable,
    /// or not saved with the reason (no recovery folder, a transaction in doubt, a fenced journal).
    pub fn save_state(&self) -> SaveState {
        let Some(j) = &self.journal.0 else { return SaveState::NotSaved(Message::new(super::NOT_SAVED)) };
        if j.refused_endings().next().is_some() {
            return SaveState::NotSaved(Message::new(
                "Not saved: the disk refused to record that a stroke was cancelled or failed; it is recorded once the disk works again, and if the editor stops first, the stroke is offered again.",
            ));
        }
        if j.writer.fenced().is_some() || j.apart.halted().is_some() || self.pending.iter().any(|p| p.state == TxState::InDoubt) {
            return SaveState::NotSaved(Message::new("Not saved: the disk reported an error."));
        }
        if self.saving() { SaveState::Saving } else { SaveState::Saved }
    }

    /// What `id` with parameters `fingerprint` comes to: the session's own ledger first, then the
    /// journal's, which knows the invocations committed in earlier processes.
    pub(crate) fn seen(&self, id: &InvocationId, fingerprint: &[u8; 32]) -> Result<Seen, ToolError> {
        let seen = self.ledger.seen(id, fingerprint)?;
        if !matches!(seen, Seen::Fresh) {
            return Ok(seen);
        }
        // A request whose stroke a crash caught waits for Restore or Discard: never applied twice.
        if let Some(j) = self.journal.0.as_ref()
            && let Ok(jid) = journal_id(id)
            && let journal::InvocationStatus::Sealed(tx) = j.writer.status(&jid)
        {
            return Ok(Seen::Refused(ToolError::Failed(
                Message::new(
                    "This request's stroke was caught when the editor stopped, before it was saved: it waits as stroke {tx} to be restored or discarded.",
                )
                .with("tx", fantasymapcraft_base::Arg::Literal(format!("t{}", tx.get()))),
            )));
        }
        let Some(entry) = self.journal_entry(id).or_else(|| self.kept_entry(id)) else { return Ok(Seen::Fresh) };
        if entry.fingerprint.as_slice() != fingerprint.as_slice() {
            return Err(ToolError::InvocationReused { invocation: echo(id.as_str()) });
        }
        Ok(Seen::Committed(Box::new(journalled_outcome(&entry))))
    }

    /// [`Session::invocation_status`]'s answer from the journal, for an id the session's own
    /// ledger does not know.
    pub(crate) fn journal_status(&self, id: &InvocationId) -> InvocationStatus {
        match self.journal_entry(id).or_else(|| self.kept_entry(id)).and_then(|e| CommandId::new(e.command.get())) {
            Some(c) => InvocationStatus::Committed(c),
            None => InvocationStatus::Unknown,
        }
    }

    /// The entry of `id` in the ledger an earlier clean close kept, unless it has expired.
    fn kept_entry(&self, id: &InvocationId) -> Option<journal::LedgerEntry> {
        let j = self.journal.0.as_ref()?;
        let map = self.committed.as_ref()?.meta().id;
        j.kept.as_ref()?.get(map, id.as_str().as_bytes(), j.now_ms()).cloned()
    }

    fn journal_entry(&self, id: &InvocationId) -> Option<journal::LedgerEntry> {
        let j = self.journal.0.as_ref()?;
        match j.writer.status(&journal_id(id).ok()?) {
            journal::InvocationStatus::Committed(entry) => Some(entry),
            _ => None,
        }
    }
}

/// The outcome a retry of an invocation committed in an earlier process gets: its original value
/// as the journal kept it, or, when that was too long to keep, its command id.
fn journalled_outcome(entry: &journal::LedgerEntry) -> Outcome {
    let original = match &entry.outcome {
        journal::Outcome::Retained(bytes) => serde_json::from_slice::<Value>(bytes).ok(),
        journal::Outcome::Elided { .. } => None,
    };
    match original {
        Some(value) => Outcome {
            value,
            image: None,
            notices: vec![Message::new("This request was already committed; this is its original result.")],
            status: crate::tool::Status::Ready,
        },
        None => Outcome {
            value: json!({ "command": entry.command.get(), "state": "committed", "saved": true }),
            image: None,
            notices: vec![Message::new("This request was already committed; its original result was too long to keep, so only its command id is given.")],
            status: crate::tool::Status::Ready,
        },
    }
}

/// What [`Session::attach`] found in the folder.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct AttachReport {
    /// What did not go as it should (a kept ledger that could not be used).
    pub notices: Vec<Message>,
    /// Commits of an earlier clean close of this map that the close had not returned when its
    /// process ended: saved in the map, but perhaps never confirmed to their callers.
    pub unconfirmed: Vec<Unconfirmed>,
}
