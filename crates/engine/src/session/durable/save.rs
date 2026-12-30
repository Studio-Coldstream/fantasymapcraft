//! Saving to the user's file, resolving an in-doubt commit, rotating the journal, and the close
//! barrier.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, PoisonError, RwLock};

use fantasymapcraft_base::io::{Access, Found, IoRefusal, Name, OwnedDir, RefusalKind, ReplaceTarget};
use fantasymapcraft_base::{MapId, Message, blake3};
use fantasymapcraft_doc::{Bookkeeping, Map};
use fantasymapcraft_format::bundle;
use fantasymapcraft_format::{Build, BundleLimits, FileFormat, Stamp, zip};
use fantasymapcraft_journal as journal;
use fantasymapcraft_journal::{CloseBarrier, Closing, Ended, Seq};

use super::super::Phase;
use super::super::kept::{KEPT_NAME, Kept};
use super::apart::{MARK_REFUSED, Owed, edits_refused};
use super::strokes::flush_endings;
use super::{
    Attached, Closed, Journal, LOCK_NAME, Recovery, Saved, checkpoint, checkpoint_size, folder_error, io_not_saved, journal_detail, journal_tx, not_saved,
};
use super::{Session, Settled, TxState};

/// Why a close is refused while a stroke is being drawn: it waits for pen-up, or for "Close
/// anyway" ([`Session::close_anyway`]).
pub const CLOSE_WAITS_FOR_PEN_UP: &str = "A stroke is being drawn: the map closes once the pen is lifted, or choose Close anyway.";

/// Why a close is refused while a withdrawal or failure is not durable
/// ([`Session::undurable_decisions`]).
pub const CLOSE_WAITS_FOR_RECORDS: &str = "The map was not closed: the disk refused to record that strokes {strokes} were cancelled or failed. Close again once the disk error is resolved, or close anyway: they may then be offered again.";

/// What "Close anyway" says when it closed over unrecorded withdrawals or failures.
const CLOSED_WITH_UNRECORDED: &str =
    "Closed anyway: that strokes {strokes} were cancelled or failed was never recorded, so they may be offered again when the map is opened.";
use crate::error::{ToolError, echo};

/// Why [`Session::mark_saved`] refuses a write: the snapshot was of another map or session.
pub const SAVE_OF_ANOTHER_MAP: &str = "That save was of another map, or of this map as another session had it: it is not recorded here.";

/// The committed map as a save writes it ([`Session::save_snapshot`]): owned, so it can be written
/// on another thread while the session goes on; its map's id and last durable `Seq` say what it is.
/// The session's memory ledger counts its map and reserves two uncompressed buffers (JSON
/// and ZIP) while it lives: last encoded size plus 100% growth and 64 KiB, capped per copy at
/// the archive limit; before the first encoding, four times measured committed ownership
/// plus 64 KiB per copy (the archive limit if measurement is incomplete). This estimates
/// the peak, not a hard growth bound.
pub struct SaveSnapshot {
    id: MapId,
    session: u64,
    map: Map,
    bk: Bookkeeping,
    watermark: u64,
    limits: BundleLimits,
    _hold: Arc<Option<Map>>,
    _reservation: Arc<super::super::jobs::Reservation>,
    writing: AtomicBool,
    in_doubt: Arc<RwLock<Vec<[u8; 32]>>>,
}

/// How many writes in doubt are remembered ([`Session::writes_in_doubt`]).
const MOST_IN_DOUBT: usize = 16;

/// Releases the single-writer claim on every return path.
struct Writing<'a>(&'a AtomicBool);

/// Where a close writes the file, and over what: anything, where that is not said.
type Over<'a> = (&'a ReplaceTarget, Option<Found>);

impl Drop for Writing<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}

/// A snapshot's file, written and durable: what [`Session::mark_saved`] records. Only
/// [`SaveSnapshot::write`] makes one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Written {
    id: MapId,
    session: u64,
    watermark: u64,
    /// The file's size unpacked: what encoding the map takes.
    unpacked: u64,
    /// The hash of the file's bytes.
    digest: [u8; 32],
    /// Who may open it now.
    access: Access,
}

impl Written {
    /// The id of the map written.
    pub fn map_id(&self) -> MapId {
        self.id
    }

    /// The last `Seq` (command) the file includes.
    pub fn watermark(&self) -> u64 {
        self.watermark
    }
}

impl SaveSnapshot {
    /// The id of the map it holds.
    pub fn map_id(&self) -> MapId {
        self.id
    }

    /// The last `Seq` (command) it includes: the file's `seq_high_water`.
    pub fn watermark(&self) -> u64 {
        self.watermark
    }

    /// The format its file will have ([`crate::destination::Raise`]).
    pub fn file_format(&self) -> FileFormat {
        FileFormat::written(&self.map)
    }

    /// Writes it to `target` as a bundle, through the target's atomic durable write, on
    /// any thread: the expensive part of a save (the bundle, its encoding, the write and the
    /// folder's sync). `Ok` only once the file is durable; a failed write leaves the old file
    /// ([`ToolError::NotSaved`]). Nothing is recorded on the session: [`Session::mark_saved`] does
    /// that with the result.
    ///
    /// It replaces whatever is at `target`: [`SaveSnapshot::write_over`] is for a file others may write too.
    pub fn write(&self, target: &ReplaceTarget, stamp: &Stamp) -> Result<Written, ToolError> {
        self.write_by(stamp, |bytes| target.write_durable(bytes))
    }

    /// [`SaveSnapshot::write`] over what the caller `found` at `target` and nothing else ([`crate::destination::claim`]):
    /// refused with [`ToolError::File`], the file there left as it is, when it has changed since or a new name is taken by now;
    /// [`ToolError::FileInDoubt`] when it changed at the very moment and is not surely as it was.
    pub fn write_over(&self, target: &ReplaceTarget, stamp: &Stamp, found: Found) -> Result<Written, ToolError> {
        self.write_by(stamp, |bytes| target.write_durable_over(found, bytes))
    }

    fn write_by(&self, stamp: &Stamp, put: impl FnOnce(&[u8]) -> Result<Access, IoRefusal>) -> Result<Written, ToolError> {
        // A shared snapshot has room for only one encoding at a time.
        if self.writing.compare_exchange(false, true, Ordering::Acquire, Ordering::Relaxed).is_err() {
            return Err(ToolError::Failed(Message::new("This save snapshot is already being written.")));
        }
        let _writing = Writing(&self.writing);
        let bytes =
            bundle::write(&self.map, &self.bk, Seq::new(self.watermark), stamp, &self.limits, Build::CURRENT).map_err(|e| ToolError::from_explain(&e))?;
        let unpacked = zip::unpacked_size(&bytes, &self.limits).map_err(|e| ToolError::from_explain(&e))?;
        let digest = blake3::hash(&bytes);
        let put = put(&bytes);
        {
            let mut in_doubt = self.in_doubt.write().unwrap_or_else(PoisonError::into_inner);
            match &put {
                Ok(_) => in_doubt.clear(),
                Err(e) if matches!(e.kind(), RefusalKind::DurabilityUnknown | RefusalKind::InDoubt) => {
                    in_doubt.push(digest);
                    let over = in_doubt.len().saturating_sub(MOST_IN_DOUBT);
                    in_doubt.drain(..over);
                }
                // What was there is there still.
                Err(_) => {}
            }
        }
        let access = put.map_err(|e| match e.kind() {
            RefusalKind::AlreadyExists | RefusalKind::Changed | RefusalKind::InDoubt => ToolError::file(&e),
            _ => io_not_saved(&e),
        })?;
        Ok(Written { id: self.id, session: self.session, watermark: self.watermark, unpacked, digest, access })
    }
}

impl Session {
    /// Saves the committed map (§3.5 "save", N5): a bundle at the last durable `Seq`,
    /// written to `target` through its atomic durable write, then a `Saved` mark in the journal.
    /// It never waits for pending work: `Open`, `Sealed` and `Committing` transactions are not in
    /// the file (a sealed stroke is in the journal; all of them are in the next save), and a stroke
    /// being drawn stays open. Refused, the file untouched, when there is no map or the bundle
    /// cannot be written; a failed write leaves the old file ([`ToolError::NotSaved`]).
    ///
    /// It is [`Session::save_snapshot`], [`SaveSnapshot::write`] and [`Session::mark_saved`] in a
    /// row; a host that writes off its frame calls the three itself (R5 V3c2).
    pub fn save_to(&mut self, target: &ReplaceTarget, stamp: &Stamp) -> Result<Saved, ToolError> {
        let snapshot = self.save_snapshot()?;
        let written = snapshot.write(target, stamp)?;
        drop(snapshot);
        self.mark_saved(written)
    }

    /// [`Session::save_to`] over what the caller `found` at `target` and nothing else ([`SaveSnapshot::write_over`]).
    pub fn save_over(&mut self, target: &ReplaceTarget, stamp: &Stamp, found: Found) -> Result<Saved, ToolError> {
        let written = self.save_snapshot()?.write_over(target, stamp, found)?;
        self.mark_saved(written)
    }

    /// The committed map as a save writes it, taken now and cheaply (the map shares its parts with
    /// the session's): the map, its bookkeeping, the last durable `Seq` and the bundle's limits,
    /// tagged with the map's id and this session's identity (R5 V3c2, C4's snapshot identity). Later commits do not change it.
    /// The memory ledger counts the map and reserves estimated JSON and ZIP buffers while the snapshot lives.
    /// Refused with no map or a complete measurement showing insufficient memory after eviction.
    pub fn save_snapshot(&mut self) -> Result<SaveSnapshot, ToolError> {
        let map = self.committed.clone().ok_or(ToolError::NoMap)?;
        let (watermark, limits) = match &self.journal.0 {
            Some(j) => (j.writer.durable().get().max(self.last_command), j.options.limits),
            None => (self.last_command, BundleLimits::default()),
        };
        let peak = self.bundle_peak(limits.max_archive_bytes(), 2);
        let reservation = self.reserve_bundle(peak, false)?;
        self.measured = false;
        let hold = Arc::new(Some(map.clone()));
        self.pins.retain(|w| w.strong_count() > 0);
        self.pins.push(Arc::downgrade(&hold));
        Ok(SaveSnapshot {
            id: map.meta().id,
            session: self.identity.0,
            map,
            bk: self.bk.clone(),
            watermark,
            limits,
            _hold: hold,
            _reservation: reservation,
            writing: AtomicBool::new(false),
            in_doubt: Arc::clone(&self.in_doubt_writes),
        })
    }

    /// The format of the file a save of the committed map writes ([`crate::destination::Raise`]); `None` with no map.
    pub fn file_format(&self) -> Option<FileFormat> {
        self.committed.as_ref().map(FileFormat::written)
    }

    /// Writes the committed map to `target`, where no file may be, as a file of its own, atomically, and records nothing: the
    /// session goes on as it was, with its own file. Refused with [`ToolError::File`] when a file is there.
    pub fn save_copy_to(&mut self, target: &ReplaceTarget, stamp: &Stamp) -> Result<(), ToolError> {
        // It tells nothing of the session's own file.
        let snapshot = SaveSnapshot { in_doubt: Arc::default(), ..self.save_snapshot()? };
        snapshot.write_over(target, stamp, Found::Nothing).map(drop)
    }

    /// Records that a snapshot's file is durable (§3.5 "save", the `Saved` mark): call it only with
    /// what [`SaveSnapshot::write`] returned, after it returned. Refused, nothing recorded, when the
    /// snapshot was taken of another session (another, or a reopened, recovered or newly attached
    /// one, though of the same map), of another map, or past this session's last command.
    /// With a recovery folder, a mark older than the last one recorded is not written again
    /// and keeps the newer size estimate, so the journal's last save never goes back;
    /// the outcome says what the file holds either way.
    pub fn mark_saved(&mut self, written: Written) -> Result<Saved, ToolError> {
        let map = self.committed.as_ref().ok_or(ToolError::NoMap)?;
        let last = match &self.journal.0 {
            Some(j) => j.writer.durable().get().max(self.last_command),
            None => self.last_command,
        };
        if written.session != self.identity.0 || map.meta().id != written.id || written.watermark > last {
            return Err(ToolError::Failed(Message::new(SAVE_OF_ANOTHER_MAP)));
        }
        let watermark = written.watermark;
        let mut notices = std::mem::take(&mut self.bundle_notices);
        notices.extend(written.access.told());
        let delivered = self.delivered_watermark();
        if let Some(j) = self.journal.0.as_mut() {
            if j.saved.is_some_and(|s| s > watermark) {
                // A later save is marked already.
            } else {
                self.bundle_size = Some(written.unpacked);
                j.saved = Some(watermark);
                // With writes apart it waits, also for a writer to restart.
                if j.writer.fenced().is_none() || j.apart.is_on() {
                    let marked = Owed::saved(watermark).and_then(|mark| j.put(mark, delivered).map_err(|e| not_saved(&e)));
                    if marked.is_err() {
                        // Only the informational mark is in doubt: no transaction depends on it.
                        notices.push(Message::new(MARK_REFUSED));
                        notices.extend(restart(j));
                    }
                }
            }
        } else {
            self.bundle_size = Some(written.unpacked);
            notices.push(Message::new(super::super::NOT_SAVED));
        }
        Ok(Saved { watermark, pending: self.pending.len(), digest: written.digest, notices })
    }

    /// Decides the transaction in doubt, if any, and lifts the journal's fence (§3.2): reads the
    /// active segment back and publishes a new epoch ([`journal::Writer::restart`]). A transaction
    /// whose group was found whole is committed after all; one whose group was not is failed, and
    /// the later pending ones are rebased. Refused, nothing changed, while the disk still fails, and
    /// with [`ToolError::StillSaving`] while a write is out.
    pub fn resolve(&mut self) -> Result<Vec<Settled>, ToolError> {
        if self.write_out() {
            return Err(ToolError::StillSaving);
        }
        let j = self.journal.0.as_mut().ok_or_else(|| folder_error("this session has no recovery folder"))?;
        let resolved = j.restart().map_err(|e| not_saved(&e))?;
        // Tombstones the disk refused are written now (their inputs as the restart found them).
        flush_endings(j);
        let mut out = Vec::new();
        if self.pending.front().is_some_and(|p| p.state == TxState::InDoubt) {
            let Some(mut p) = self.pending.pop_front() else { return Ok(out) };
            let Some(prepared) = p.prepared.take() else { return Err(ToolError::internal("A transaction in doubt lost what it wrote.")) };
            // Its in-doubt report, if one is still queued, is replaced by what this decides.
            let tx = p.input.tx;
            self.failures.retain(|f| f.tx() != tx);
            let found = resolved.committed.iter().any(|g| g.first.get() == prepared.command.get());
            if found {
                let notice = Message::new("Saved after all: the disk reported an error while this edit was being saved, and reading it back found it whole.");
                out.push(Settled::Committed(self.publish_commit(p, *prepared, vec![notice])));
            } else {
                let error = ToolError::NotSaved { detail: echo("the disk reported an error, and this edit was not saved") };
                self.fail(&p, error.clone());
                // Reported here, not again by `settle`.
                self.failures.retain(|f| f.tx() != tx);
                self.rebase_from(0, p.result.writes.clone(), None);
                out.push(Settled::Failed { tx: p.input.tx, error });
            }
        }
        self.deliver(&out);
        Ok(out)
    }

    /// [`Session::rotate_if_due`], a rotation that is due told to the phase watcher with its result.
    /// With no watcher nothing more is asked than that.
    pub(crate) fn rotate_watched(&mut self) -> Vec<Message> {
        let Some(watch) = self.phase_watch() else { return self.rotate_if_due() };
        if !self.journal.0.as_ref().is_some_and(|j| j.writer.fenced().is_none() && rotation_due(j)) {
            return self.rotate_if_due();
        }
        let notices = self.in_phase(Phase::Rotate, Session::rotate_if_due);
        // Not read from the notices: a refusal repeated is said once, and kept until one works.
        watch.rotated(self.journal.0.as_ref().is_some_and(|j| j.rotation_refusal.is_none()));
        notices
    }

    /// Rotates the journal when enough records follow its checkpoint (§3.5 "rotate"): the
    /// committed map at the last durable `Seq` becomes the checkpoint, and the segments before it
    /// are retired. A fenced writer (a failed rollover or rotation, no transaction in doubt) is
    /// restarted. Returns what to say about failures.
    pub(crate) fn rotate_if_due(&mut self) -> Vec<Message> {
        let delivery = self.delivery();
        let Some(j) = self.journal.0.as_mut() else { return Vec::new() };
        let mut notices = std::mem::take(&mut self.bundle_notices);
        if j.reported {
            // After the attach or recovery that reported them returned: now consumed, durably.
            if let Some(k) = j.kept.as_mut() {
                k.clear_undelivered();
                if k.write(j.writer.dir().dir()).is_err() {
                    notices.push(Message::new("Edits reported as possibly unconfirmed may be reported again when the map is next opened."));
                }
            }
            j.reported = false;
        }
        if j.writer.fenced().is_none() && rotation_due(j) {
            let limit = j.options.limits.max_archive_bytes();
            let peak = self.bundle_peak(limit, 3);
            let admission = self.reserve_bundle(peak, true);
            notices.append(&mut self.bundle_notices);
            let Some(j) = self.journal.0.as_mut() else { return notices };
            let durable = j.writer.durable();
            // The id floor as of the committed map: not past the ids pending transactions reserved
            // at admission, which their patches, replayed after this checkpoint, will name.
            let reserved = self.pending.iter().filter_map(|p| p.input.first_id()).min();
            let mut at = Bookkeeping::default();
            at.ids.raise_floor(reserved.map_or(self.bk.ids.floor(), |r| r.min(self.bk.ids.floor())));
            // What strokes still waiting to be restored need of the rekeys: their records retire.
            let mut within = false;
            let waiting: Vec<_> = j
                .writer
                .books()
                .inputs()
                .unfinished()
                .map(|i| {
                    let target = fantasymapcraft_format::StrokeRecovery::decode(&i.input, fantasymapcraft_format::Build::CURRENT).ok().map(|e| e.target);
                    within |= matches!(target, Some(fantasymapcraft_format::RecoveryTarget::Within(_)));
                    let target = target.and_then(|t| match t {
                        fantasymapcraft_format::RecoveryTarget::Object(id)
                        | fantasymapcraft_format::RecoveryTarget::Through(id)
                        | fantasymapcraft_format::RecoveryTarget::Within(id) => Some(id),
                        fantasymapcraft_format::RecoveryTarget::New { .. } => None,
                    });
                    (i.tx, target)
                })
                .collect();
            let rekeys = j.rekeys.kept_for(&waiting);
            let payload = admission
                .as_ref()
                .map_err(Clone::clone)
                .and_then(|_| checkpoint(self.committed.as_ref(), &at, (durable, j.edited_ms), j.saved, &delivery, (&rekeys, within), &j.options));
            match payload {
                Ok(payload) => {
                    self.bundle_size = self.committed.as_ref().map(|_| checkpoint_size(&payload, &j.options.limits));
                    // The checkpoint's floor is where a replay starts, whether or not its
                    // publication turns out durable.
                    j.replay_floor = j.replay_floor.max(at.ids.floor());
                    if j.writer.checkpoint(durable, &payload).is_err() {
                        rotation_notice(j, "The recovery folder could not be compacted; it will be tried again.".into(), &mut notices);
                    } else {
                        j.since_checkpoint = 0;
                        j.rotation_refusal = None;
                    }
                }
                Err(e) => rotation_notice(j, e.to_string(), &mut notices),
            }
        }
        if let Some(j) = self.journal.0.as_mut() {
            if j.writer.fenced().is_some() {
                notices.extend(restart(j));
            }
            flush_endings(j);
        }
        notices
    }

    /// Rotates the journal whether or not it is due ([`Session::rotate_if_due`]), or refuses: the folder is then as it was.
    pub(super) fn rotate_now(&mut self) -> Result<Vec<Message>, ToolError> {
        let Some(j) = self.journal.0.as_mut() else { return Ok(Vec::new()) };
        // What the caller has not been given yet stays to be reported.
        let reported = std::mem::replace(&mut j.reported, false);
        j.since_checkpoint = u64::MAX;
        let notices = self.rotate_if_due();
        let Some(j) = self.journal.0.as_mut() else { return Ok(notices) };
        j.reported = reported;
        if j.since_checkpoint != 0 {
            return Err(notices.last().cloned().map_or_else(|| folder_error("the recovery folder could not be compacted"), ToolError::Failed));
        }
        Ok(notices)
    }

    /// Closes the map (§3.5 "close", N5): stops admission, commits every admitted transaction
    /// through the journal's close barrier, saves to `target` and, once that file is durable,
    /// removes the map from the recovery folder (`HEAD` first) and releases its lock. The session
    /// is then empty.
    ///
    /// **It waits for pen-up.** While a stroke is being drawn it is refused with
    /// [`CLOSE_WAITS_FOR_PEN_UP`], changing nothing: the stroke goes on, and the host closes again
    /// at pen-up, or after the user chose "Close anyway" ([`Session::close_anyway`]).
    ///
    /// **It waits for recorded decisions.** While a stroke's withdrawal or failure is not durable
    /// (the disk refused its record, [`Session::undurable_decisions`]) it is refused too, changing
    /// nothing: closing would lose the decision, and the stroke would be offered again. The host
    /// closes again once [`Session::resolve`] has recorded it, or closes anyway.
    ///
    /// Without a `target`, the recovery folder keeps the map (offered at the next start), or, in a
    /// session without one, the edits are dropped (said in [`Closed::discarded`]). A transaction
    /// in doubt, or a save that fails, cancels the close: editing resumes, nothing is removed. The
    /// folder is cleared only once `HEAD` is durable as the session knows it (a fenced writer is
    /// restarted first); a failure before `HEAD` goes keeps it ([`Recovery::Kept`], offered
    /// again), and one after `HEAD` went leaves it [`Recovery::Incomplete`] — files may remain,
    /// nothing is offered again — with [`Closed::notices`] saying which.
    pub fn close(&mut self, target: Option<&ReplaceTarget>, stamp: &Stamp) -> Result<Closed, ToolError> {
        if self.pending.iter().any(|p| p.state == TxState::Open) {
            return Err(ToolError::Failed(Message::new(CLOSE_WAITS_FOR_PEN_UP)));
        }
        self.check_not_saving()?;
        self.closing_inline(|s| {
            s.check_decisions_recorded()?;
            s.close_now(target.map(|t| (t, None)), stamp, Vec::new(), false)
        })
    }

    /// [`Session::close`] with the file written over what the caller `found` at `target` and nothing else
    /// ([`SaveSnapshot::write_over`]). Refused when it has changed since: the close is cancelled as by any save that fails, and
    /// the recovery folder keeps the map.
    pub fn close_over(&mut self, target: &ReplaceTarget, stamp: &Stamp, found: Found) -> Result<Closed, ToolError> {
        if self.pending.iter().any(|p| p.state == TxState::Open) {
            return Err(ToolError::Failed(Message::new(CLOSE_WAITS_FOR_PEN_UP)));
        }
        self.check_not_saving()?;
        self.closing_inline(|s| {
            s.check_decisions_recorded()?;
            s.close_now(Some((target, Some(found))), stamp, Vec::new(), false)
        })
    }

    /// "Close anyway" (§3.5 "close", step 2): cancels the stroke being drawn, if any (its input is
    /// not kept, and the outcome says so), then closes as [`Session::close`] does, also with
    /// withdrawals or failures not recorded yet, which the outcome says may be offered again.
    pub fn close_anyway(&mut self, target: Option<&ReplaceTarget>, stamp: &Stamp) -> Result<Closed, ToolError> {
        self.check_not_saving()?;
        let cancelled = self.cancel_open_strokes();
        self.closing_inline(|s| s.close_now(target.map(|t| (t, None)), stamp, cancelled, true))
    }

    /// Closes the map without writing a file and clears its recovery folder (D170): for a clean
    /// close of a map whose file is already current, or closing a settled map without writing it.
    ///
    /// **Safe by construction.** Refused, changing nothing and deleting nothing, while any
    /// transaction is pending (open, sealed, committing, or in doubt), while unreported failures
    /// wait, while a stroke's withdrawal or failure is not durable
    /// ([`Session::undurable_decisions`]), or while recovered strokes still await Restore or
    /// Discard ([`Session::recovered_strokes`]). To drop those explicitly (the user's "Don't save"),
    /// call [`Session::close_discard_anyway`].
    ///
    /// When every committed edit was already saved to a file, the 24-hour kept invocation ledger
    /// is written before `HEAD` is removed (if restarting a fenced writer or writing the ledger
    /// fails, the recovery folder is kept instead of cleared: [`Recovery::Kept`], offered again;
    /// a failure once removing `HEAD` has begun is [`Recovery::Incomplete`] instead), and
    /// [`Closed::discarded`] is `false`. An opened map with a recovery folder and no committed edits since opening also
    /// reports `false`, without writing a kept ledger. Undo back to the opened state and a
    /// recovered, unedited session deliberately report `true` cautiously unless a successful
    /// save covers their commits. A session without a recovery folder also keeps the cautious
    /// `true` answer, even for an opened, unedited map. Otherwise committed unsaved edits are
    /// dropped (`discarded: true`) and not recorded in the kept ledger. The session is then empty.
    pub fn close_discard(&mut self) -> Result<Closed, ToolError> {
        self.check_settled()?;
        self.closing_inline(Session::close_discard_settled)
    }

    /// Refuses a clean close while an edit is pending, open, in doubt or failed and not reported.
    pub(super) fn check_settled(&mut self) -> Result<(), ToolError> {
        if self.in_doubt().is_some() {
            return Err(ToolError::Failed(Message::new(
                "The map was not closed: an edit is in doubt because the disk reported an error. Resolve it before closing, or choose Don't save.",
            )));
        }
        if self.pending.iter().any(|p| p.state == TxState::Open) {
            return Err(ToolError::Failed(Message::new(CLOSE_WAITS_FOR_PEN_UP)));
        }
        self.check_not_saving()?;
        if !self.pending.is_empty() {
            return Err(ToolError::Failed(Message::new(
                "The map was not closed: edits are still pending. Finish or withdraw them before closing, or choose Don't save.",
            )));
        }
        if !self.failures.is_empty() {
            return Err(ToolError::Failed(Message::new(
                "The map was not closed: failed edits have not been reported yet. Settle them before closing, or choose Don't save.",
            )));
        }
        Ok(())
    }

    fn close_discard_settled(&mut self) -> Result<Closed, ToolError> {
        self.check_decisions_recorded()?;
        if self.journal.0.as_ref().is_some_and(|j| j.writer.books().inputs().unfinished().next().is_some()) {
            return Err(ToolError::Failed(Message::new(
                "The map was not closed: strokes caught when the editor stopped still wait to be restored or discarded.",
            )));
        }
        self.close_discard_inner()
    }

    /// Explicit "Don't save" (D170): abandons any pending transactions, open strokes, unreported
    /// failures, in-doubt edits, unrecorded stroke decisions and waiting recovered strokes, clears
    /// the recovery folder (`HEAD` first, durably) without writing any file, and leaves the
    /// session empty. Use [`Session::close_discard`] for a clean close. Refused only with
    /// [`ToolError::StillSaving`], while a write is out: it could still reach the folder.
    pub fn close_discard_anyway(&mut self) -> Result<Closed, ToolError> {
        if self.write_out() {
            return Err(ToolError::StillSaving);
        }
        self.close_discard_inner()
    }

    fn close_discard_inner(&mut self) -> Result<Closed, ToolError> {
        let had_uncommitted = !self.pending.is_empty()
            || !self.failures.is_empty()
            || self.journal.0.as_ref().is_some_and(|j| j.writer.books().inputs().unfinished().next().is_some() || j.undurable_endings().next().is_some());
        let _ = self.cancel_open_strokes();
        let mut notices = Vec::new();
        let mut recovery = Recovery::Cleared;
        // Compare against `last_command` (the last map-changing commit), not `writer.durable()`,
        // which informational `SAVED` marks advance past the saved watermark.
        let all_saved = self.journal.0.as_ref().is_some_and(|j| j.saved.is_some_and(|s| s >= self.last_command));
        // A file opened without edits lost nothing. Keep this baseline out of recovery metadata
        // and the kept-ledger decision below: only the close's report changes.
        let opened_unchanged = self.journal.is_attached() && self.opened_saved.is_some_and(|s| s >= self.last_command);
        let discarded = self.committed.is_some() && (!(all_saved || opened_unchanged) || had_uncommitted);
        let undelivered: Vec<(u64, u64)> = self.undelivered.iter().map(|(c, t)| (*c, t.get())).collect();
        if let Some(j) = self.journal.0.as_mut() {
            // Only preserve this session's invocation ledger when every committed edit was
            // saved and nothing uncommitted/in-doubt is being dropped; if restarting a fenced
            // writer or writing the kept ledger fails, `HEAD` has not gone, so the folder is
            // kept intact ([`Recovery::Kept`]) and clearing is not tried.
            let removed = if all_saved && !had_uncommitted {
                let published = match j.writer.fenced() {
                    None => Ok(()),
                    Some(_) => j.writer.restart().map(drop).map_err(|e| journal_detail(&e)),
                };
                let kept = self.committed.as_ref().map(|m| Kept::closing(m.meta().id, j.writer.books().ledger(), j.kept.as_ref(), j.now_ms(), undelivered));
                let written = published.and_then(|()| kept.map_or(Ok(()), |k| k.write(j.writer.dir().dir()).map_err(|e| e.to_string())));
                match written {
                    Ok(()) => remove_map(j.writer.dir()),
                    Err(e) => (Recovery::Kept, Some(e)),
                }
            } else {
                remove_map(j.writer.dir())
            };
            recovery = removed.0;
            if let Some(e) = &removed.1 {
                notices.push(clearing_notice(recovery, e));
            }
        }
        self.journal = Attached(None);
        let (look, packs, nonce, limits) = (self.look.take(), std::mem::take(&mut self.packs), self.nonce, self.limits);
        *self = Session { look, packs, nonce, limits, ..Session::new() };
        Ok(Closed { settled: Vec::new(), saved: None, recovery, discarded, notices })
    }

    /// Refuses, with the strokes it names, while a withdrawal or failure is not durable.
    fn check_decisions_recorded(&mut self) -> Result<(), ToolError> {
        if let Some(j) = self.journal.0.as_mut() {
            flush_endings(j);
        }
        let open = self.undurable_decisions();
        if open.is_empty() {
            return Ok(());
        }
        let strokes = open.iter().map(|t| format!("t{}", t.get())).collect::<Vec<_>>().join(", ");
        Err(ToolError::Failed(Message::new(CLOSE_WAITS_FOR_RECORDS).with("strokes", fantasymapcraft_base::Arg::Literal(strokes))))
    }

    fn close_now(&mut self, target: Option<Over<'_>>, stamp: &Stamp, cancelled: Vec<Message>, anyway: bool) -> Result<Closed, ToolError> {
        self.closing = true;
        let result = self.close_inner(target, stamp, cancelled, anyway);
        self.closing = false;
        let closed = result?;
        let (look, packs, nonce, limits) = (self.look.take(), std::mem::take(&mut self.packs), self.nonce, self.limits);
        *self = Session { look, packs, nonce, limits, ..Session::new() };
        Ok(closed)
    }

    /// `cancelled` says what "Close anyway" cancelled: no stroke is open by now, so the barrier
    /// waits only for sealed work.
    fn close_inner(&mut self, target: Option<Over<'_>>, stamp: &Stamp, cancelled: Vec<Message>, anyway: bool) -> Result<Closed, ToolError> {
        let waiting: Vec<journal::TxId> = self.pending.iter().filter_map(|p| journal_tx(p.input.tx)).collect();
        let mut barrier = CloseBarrier::begin(waiting, None);
        let mut settled = Vec::new();
        let result = self.close_steps(&mut barrier, &mut settled, target, stamp, anyway);
        match result {
            Ok(mut closed) => {
                self.deliver(&closed.settled);
                closed.notices.splice(0..0, cancelled);
                Ok(closed)
            }
            Err(e) => {
                // The close is cancelled and editing resumes; what settled on the way is not
                // lost: `settle` reports it, in order, before anything else.
                let _ = barrier.cancel();
                for s in settled.into_iter().rev() {
                    self.failures.push_front(s);
                }
                Err(e)
            }
        }
    }

    /// The close's steps after admission stopped: the barrier's settlements (into `settled`), the
    /// final save, the kept ledger and the folder's removal.
    fn close_steps(
        &mut self,
        barrier: &mut CloseBarrier,
        settled: &mut Vec<Settled>,
        target: Option<Over<'_>>,
        stamp: &Stamp,
        anyway: bool,
    ) -> Result<Closed, ToolError> {
        while let Some(s) = self.next_settlement() {
            let (tx, how) = match &s {
                Settled::Committed(c) => (c.tx, Ended::Committed),
                Settled::Failed { tx, .. } => (*tx, Ended::Failed),
                Settled::InDoubt { error, .. } => {
                    // Reported again by `settle` once the close is cancelled.
                    let error = error.clone();
                    settled.push(s);
                    return Err(error);
                }
            };
            settled.push(s);
            // A failure reported late may be of a transaction admitted before the barrier began
            // and settled already; only the barrier's own are reported to it.
            if let Some(t) = journal_tx(tx) {
                match barrier.ended(t, how) {
                    Ok(()) | Err(journal::BarrierError::NotWaiting(_)) => {}
                    Err(e) => {
                        return Err(ToolError::Failed(
                            Message::new("The close could not finish: {reason}").with("reason", fantasymapcraft_base::Arg::Text(e.to_string())),
                        ));
                    }
                }
            }
        }
        // A deep edit cancelled through its progress is withdrawn as it would commit, with no
        // settlement to report (#686): it ended all the same.
        if let Closing::Draining { left } = barrier.state() {
            for t in left {
                if fantasymapcraft_base::TxId::new(t.get()).is_some_and(|tx| self.state(tx) == Some(TxState::Cancelled)) {
                    let _ = barrier.ended(t, Ended::Withdrawn);
                }
            }
        }
        if barrier.state() != Closing::Done {
            return Err(self.left_to_lanes().unwrap_or_else(|| ToolError::internal("The close barrier did not finish.")));
        }
        // A failure the barrier met may owe a tombstone the disk refuses: not closed over it.
        if !anyway {
            self.check_decisions_recorded()?;
        }
        let saved = match (target, self.committed.is_some()) {
            (Some((t, None)), true) => Some(self.save_to(t, stamp)?),
            (Some((t, Some(found))), true) => Some(self.save_over(t, stamp, found)?),
            _ => None,
        };
        let mut notices = Vec::new();
        let discarded = saved.is_none() && !self.journal.is_attached() && self.committed.is_some();
        let mut recovery = Recovery::Cleared;
        // Close's own commits are not returned yet: the kept ledger carries them past the journal.
        let undelivered: Vec<(u64, u64)> = self.undelivered.iter().map(|(c, t)| (*c, t.get())).collect();
        if let Some(j) = self.journal.0.as_mut() {
            flush_endings(j);
            // Recovered strokes waiting for Restore or Discard (or kept for a mismatch), and
            // tombstones the disk refused, live only in the folder: it is kept for them.
            let waiting = j.writer.books().inputs().unfinished().next().is_some() || !j.endings.is_empty();
            if !j.endings.is_empty() {
                let strokes = j.endings.iter().map(|e| format!("t{}", e.tx.get())).collect::<Vec<_>>().join(", ");
                notices.push(Message::new(CLOSED_WITH_UNRECORDED).with("strokes", fantasymapcraft_base::Arg::Literal(strokes)));
            }
            if waiting {
                recovery = Recovery::Kept;
                notices.push(Message::new(
                    "Strokes caught when the editor stopped still wait to be restored or discarded: the recovery folder keeps them and offers them again.",
                ));
            } else if saved.is_some() || self.committed.is_none() {
                // A fenced writer met a write or sync the disk refused, perhaps the folder sync after
                // `HEAD` was replaced, which drops the replacement for good: the `HEAD` on disk may
                // be the earlier one, naming files the removal below takes. A new `HEAD` is
                // published durably first; if it cannot be, the folder is kept.
                let published = match j.writer.fenced() {
                    None => Ok(()),
                    Some(_) => j.writer.restart().map(drop).map_err(|e| journal_detail(&e)),
                };
                // The ledger outlives the folder's map by 24 hours (§3.2): durable before `HEAD`
                // goes, or the map stays in the folder.
                let kept =
                    self.committed.as_ref().map(|m| Kept::closing(m.meta().id, j.writer.books().ledger(), j.kept.as_ref(), j.now_ms(), undelivered.clone()));
                let written = published.and_then(|()| kept.map_or(Ok(()), |k| k.write(j.writer.dir().dir()).map_err(|e| e.to_string())));
                // A failure before clearing is tried leaves `HEAD` in place ([`Recovery::Kept`],
                // offered again); [`remove_map`] says which side of `HEAD` its failure fell on.
                let removed = match written {
                    Ok(()) => remove_map(j.writer.dir()),
                    Err(e) => (Recovery::Kept, Some(e)),
                };
                recovery = removed.0;
                if let Some(e) = &removed.1 {
                    notices.push(clearing_notice(recovery, e));
                }
            } else {
                recovery = Recovery::Kept;
            }
        }
        self.journal = Attached(None);
        Ok(Closed { settled: std::mem::take(settled), saved, recovery, discarded, notices })
    }
}

/// Restarts a fenced writer with nothing in doubt that a transaction waits for; what to say.
fn restart(j: &mut Journal) -> Vec<Message> {
    j.restart().err().iter().map(edits_refused).collect()
}

/// What a failed clearing says, told apart by which side of `HEAD` it fell on: refused before
/// `HEAD` went, the folder is intact; after `HEAD` went, it could only be cleared in part, and
/// nothing in it is offered again (the offer needs `HEAD`).
fn clearing_notice(recovery: Recovery, reason: &str) -> Message {
    let text = match recovery {
        Recovery::Incomplete => "The map's recovery folder could not be fully cleared: {reason}",
        _ => "The map's recovery folder could not be cleared: {reason}",
    };
    Message::new(text).with("reason", fantasymapcraft_base::Arg::Literal(echo(reason)))
}

/// Removes the map from its recovery folder after the final save (§3.5 "close"): `HEAD` first and
/// durably, so a crash leaves the whole map or none of it, then every other file but the lock and
/// the kept invocation ledger. Stops at the first failure and says which side of `HEAD` it fell
/// on: [`Recovery::Kept`] only when `HEAD` itself could not be removed (the folder still holds
/// the map and offers it again), [`Recovery::Incomplete`] once `HEAD` is gone but a later sync,
/// list or remove failed (files may remain; nothing is offered again), [`Recovery::Cleared`]
/// when every step did.
pub(super) fn remove_map(folder: &OwnedDir) -> (Recovery, Option<String>) {
    let dir = folder.dir();
    let head = match Name::new("HEAD") {
        Ok(head) => head,
        Err(e) => return (Recovery::Kept, Some(e.to_string())),
    };
    match dir.remove(&head) {
        Ok(()) => {}
        Err(e) if e.kind() == RefusalKind::NotFound => {}
        Err(e) => return (Recovery::Kept, Some(e.to_string())),
    }
    if let Err(e) = dir.sync() {
        return (Recovery::Incomplete, Some(e.to_string()));
    }
    let entries = match dir.list() {
        Ok(entries) => entries,
        Err(e) => return (Recovery::Incomplete, Some(e.to_string())),
    };
    for entry in entries {
        if entry.name.as_str() == LOCK_NAME || entry.name.as_str() == KEPT_NAME {
            continue;
        }
        match dir.remove(&entry.name) {
            Ok(()) => {}
            Err(e) if e.kind() == RefusalKind::NotFound => {}
            Err(e) => return (Recovery::Incomplete, Some(e.to_string())),
        }
    }
    match dir.sync() {
        Ok(()) => (Recovery::Cleared, None),
        Err(e) => (Recovery::Incomplete, Some(e.to_string())),
    }
}

/// Both record and byte thresholds describe the same due rotation.
fn rotation_due(j: &Journal) -> bool {
    j.writer.durable().get().saturating_sub(j.writer.head().watermark.get()) >= j.options.rotate_records || j.since_checkpoint >= j.options.rotate_bytes
}

fn rotation_notice(j: &mut Journal, reason: String, notices: &mut Vec<Message>) {
    if j.rotation_refusal.as_ref() != Some(&reason) {
        notices.push(Message::new("The recovery folder could not be compacted: {reason}").with("reason", fantasymapcraft_base::Arg::Text(reason.clone())));
        j.rotation_refusal = Some(reason);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_snapshot_refuses_a_second_writer_until_the_first_releases_it() {
        use fantasymapcraft_base::{Limits, Seed};
        use fantasymapcraft_doc::{MapKind, MapMeta};
        use fantasymapcraft_geom::{GridPoint, GridRect};
        let mut bk = Bookkeeping::default();
        let map = Map::new(
            MapMeta {
                id: MapId::from_bytes([1; 16]),
                kind: MapKind::World,
                title: "Test".into(),
                extent: GridRect::new(GridPoint::new(0, 0), GridPoint::new(1024, 1024)),
                seed: Seed(1),
                grid: None,
                min_feature_mu: 0.5,
                limits: Limits::default(),
            },
            &mut bk,
        )
        .unwrap();
        let mut s = Session::with_map(map, None).unwrap();
        let snapshot = s.save_snapshot().unwrap();
        let fs = fantasymapcraft_testkit::memfs::MemFs::new();
        let target = ReplaceTarget { dir: Box::new(fs.dir("user")), name: Name::new("map.fmap").unwrap() };
        let stamp = Stamp::new("test", 0, 0).unwrap();
        // Hold the first writer at the claim boundary, independent of scheduler timing.
        snapshot.writing.store(true, Ordering::Release);
        assert!(snapshot.write(&target, &stamp).unwrap_err().to_string().contains("already being written"));
        drop(Writing(&snapshot.writing));
        snapshot.write(&target, &stamp).unwrap();
    }
}
