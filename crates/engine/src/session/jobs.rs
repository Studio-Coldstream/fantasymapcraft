//! Jobs on the committed map: pins, reservations and prepared jobs that run off the session.

use std::sync::Arc;

use fantasymapcraft_derive::{CancelToken, Progress, ViewId};
use fantasymapcraft_doc::Map;
use fantasymapcraft_pack::{Look, Pack};
use serde_json::Value;

use super::Session;
use crate::error::ToolError;
use crate::tool::{Outcome, ToolSpec};
use crate::tx::{Authority, Keys, Tx};

/// A job's or preview's hold on the committed map: what it reads, and the last command it saw.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pin {
    reads: Keys,
    watermark: u64,
}

/// The committed map pinned for a job, with its view and [`Pin`].
#[derive(Clone, Debug)]
pub struct Pinned {
    pub map: Option<Map>,
    pub view: ViewId,
    pub pin: Pin,
    /// The session's memory ledger counts the snapshot while any clone of this is alive.
    hold: Arc<Option<Map>>,
}

/// What a job off the session's thread may draw with at first, beside what it was admitted for:
/// its reservation is this plus the admitted bytes ([`Registry::prepare_job`](crate::Registry::prepare_job)).
/// What an export draws with is known only once its display list is built: one that needs more is
/// refused with [`ToolError::OverBudget`], and [`Session::widen_job`] may then give it that much.
pub const DEFERRED_JOB_ALLOWANCE: u64 = 256 << 20;

/// Working memory reserved for a job or bundle buffer, counted by its session while this lives.
#[derive(Debug)]
pub struct Reservation(pub(super) u64);

/// What a host works out beside the session for itself, its canvas say: the map it reads and the memory it may take, both
/// counted by the session while any clone lives ([`Session::reserve_for_host`]). The work holds it until it has ended, so one
/// that was cancelled is counted as long as it runs.
#[derive(Clone, Debug)]
pub struct HostWork {
    room: Arc<Reservation>,
    _map: Arc<Option<Map>>,
}

impl HostWork {
    /// The memory reserved for it.
    pub fn bytes(&self) -> u64 {
        self.room.0
    }

    /// To tell whether it is still going on, without holding it.
    pub fn watch(&self) -> HostWatch {
        HostWatch { room: Arc::downgrade(&self.room), bytes: self.room.0 }
    }
}

/// Tells whether a [`HostWork`] is still going on.
#[derive(Clone, Debug)]
pub struct HostWatch {
    room: std::sync::Weak<Reservation>,
    bytes: u64,
}

impl HostWatch {
    pub fn running(&self) -> bool {
        self.room.strong_count() > 0
    }

    /// The memory reserved for it, while it goes on.
    pub fn bytes(&self) -> u64 {
        if self.running() { self.bytes } else { 0 }
    }
}

/// A job admitted against its session's budget, with the committed map pinned and its memory
/// reserved there (counted while this lives), ready to run on another thread: it holds only what
/// the job reads, never the session ([`Registry::prepare_job`](crate::Registry::prepare_job)).
pub struct PreparedJob {
    spec: ToolSpec,
    params: Value,
    pinned: Pinned,
    fonts: &'static fantasymapcraft_derive::Fonts,
    look: Option<Arc<Look>>,
    packs: Vec<Arc<Pack>>,
    memory: crate::tx::JobMemory,
    /// Its working memory in its session's ledger; none for a job run inline.
    reservation: Option<Arc<Reservation>>,
    /// The session's last exports, of which this job replaces its caller's when it is an export and succeeds.
    last: Option<crate::tools::export::Last>,
    /// The session's edit limit, which the job's `Tx` reports.
    edit_limit: usize,
}

impl PreparedJob {
    /// The job's command id.
    pub fn tool(&self) -> &'static str {
        self.spec.id
    }

    /// What it was admitted for.
    pub fn memory(&self) -> crate::tx::JobMemory {
        self.memory
    }

    /// Runs the job over the pinned map. It may be run again, over the same map, after a refusal;
    /// the pin and the reservation are released when the job is dropped. Exclusive: its reservation
    /// pays for one run at a time.
    pub fn run(&mut self, authority: &Authority, cancel: &CancelToken, progress: &dyn Progress) -> Result<Outcome, crate::Refusal> {
        let status = self.spec.status;
        let mut tx = Tx {
            history: None,
            tool: self.spec.id,
            status,
            map: self.pinned.map.clone(),
            view: self.pinned.view,
            fonts: self.fonts,
            look: self.look.as_deref(),
            packs: &self.packs,
            not_offered: &super::packs::NOTHING,
            cancel,
            progress,
            edit: None,
            job: Some(self.memory),
            strokes: None,
            edit_limit: self.edit_limit,
            ladders: None,
            deep: None,
            deep_progress: None,
            watch: None,
            new_look: None,
            room: None,
        };
        let mut outcome = (self.spec.run)(&mut tx, authority, &self.params).map_err(|error| crate::Refusal { error, status: Some(status) })?;
        outcome.status = status;
        if let Some(last) = &self.last {
            last.record(authority, self.spec.id, self.params.clone());
        }
        Ok(outcome)
    }
}

impl Session {
    /// Pins the committed map for a job that reads `reads` (§3.6): [`Session::check_pin`] later
    /// says whether a commit since changed what it reads.
    ///
    /// The memory ledger counts the snapshot while the job holds the [`Pinned`] (or a clone).
    pub fn pin(&mut self, reads: Keys) -> Pinned {
        self.measured = false;
        let hold = Arc::new(self.committed.clone());
        self.pins.retain(|w| w.strong_count() > 0);
        self.pins.push(Arc::downgrade(&hold));
        Pinned { map: self.committed.clone(), view: self.committed_view, pin: Pin { reads, watermark: self.last_command }, hold }
    }

    /// Reserves `bytes` of working memory for a job that runs elsewhere: counted in
    /// [`Accounts::reserved`](crate::Accounts::reserved) while the returned reservation lives.
    fn reserve(&mut self, bytes: u64) -> Arc<Reservation> {
        self.measured = false;
        let r = Arc::new(Reservation(bytes));
        self.reservations.retain(|w| w.strong_count() > 0);
        self.reservations.push(Arc::downgrade(&r));
        r
    }

    /// Reserves `bytes` for what the host is to work out beside the session on `map` (the session's, at whatever view), and counts
    /// that map as long: refused with [`ToolError::OverBudget`] when they do not fit beside everything the session holds and
    /// the `caches` the host keeps, none of which gives way, and with [`ToolError::MemoryUnknown`] when that is not known.
    pub fn reserve_for_host(&mut self, map: &Map, bytes: u64, caches: u64) -> Result<HostWork, ToolError> {
        let map = Arc::new(Some(map.clone()));
        self.measured = false;
        self.pins.retain(|w| w.strong_count() > 0);
        self.pins.push(Arc::downgrade(&map));
        // With the map counted: one no longer the session's own is held by this work alone.
        self.check_job(bytes.saturating_add(caches)).map_err(|e| match e {
            ToolError::OverBudget { budget, .. } => ToolError::OverBudget { needed: bytes, budget },
            e => e,
        })?;
        Ok(HostWork { room: self.reserve(bytes), _map: map })
    }

    /// Estimated uncompressed encoding peak: JSON plus ZIP, and for checkpoints the
    /// envelope's copy too. Last encoding plus 100% growth and 64 KiB of overhead,
    /// capped per copy at the unchanged archive limit. Before the first encoding, use
    /// four times the committed map's measured ownership plus 64 KiB: room for JSON's
    /// numeric/text expansion and archive metadata without encoding on the session thread.
    /// The content-rich regression measures JSON at 0.889 times ownership: four times
    /// ownership leaves over 4.4 times that measured ratio, before the overhead allowance.
    /// An incomplete walk still falls back to the archive limit.
    /// This is an estimate, not a bound on growth since the last encoding.
    pub(super) fn bundle_peak(&mut self, limit: u64, copies: u64) -> u64 {
        if self.committed.is_none() {
            return 0;
        }
        let estimate = match self.bundle_size {
            Some(n) => n.saturating_mul(2),
            None => {
                self.cache_allowance(); // Fresh, non-evicting measurement of the committed map.
                if self.memory_known() { self.accounts.committed.saturating_mul(4) } else { limit }
            }
        };
        estimate.saturating_add(64 << 10).min(limit).saturating_mul(copies)
    }

    /// Count encoding buffers even when the map walk is incomplete. Only a complete
    /// measurement can refuse a save; rotation may refuse an incomplete measurement.
    pub(super) fn reserve_bundle(&mut self, bytes: u64, rotation: bool) -> Result<Arc<Reservation>, ToolError> {
        let reservation = self.reserve(bytes);
        let report = self.admit_bundle_memory();
        self.bundle_notices.extend(report.notices());
        if !report.complete {
            if rotation {
                return Err(ToolError::MemoryUnknown);
            }
        } else if self.accounts.held() > self.limits.budget {
            return Err(ToolError::Failed(fantasymapcraft_base::Message::new("The save needs more working memory than is free.")));
        }
        Ok(reservation)
    }

    /// Admits job `spec` against this session's budget (§3.3) and pins the committed map for it.
    /// `deferred`: the job runs off this session's thread while the session goes on, so what it
    /// may draw is capped at [`DEFERRED_JOB_ALLOWANCE`] and its whole working memory is reserved
    /// here until the job is dropped; inline, the job has the whole allowance and nothing can
    /// happen beside it.
    pub(crate) fn prepare_job(&mut self, spec: &ToolSpec, params: Value, deferred: bool) -> Result<PreparedJob, ToolError> {
        self.check_job(0)?;
        let admitted = crate::tools::export::job_bytes(spec.id, &params, self.map(), self.memory().committed);
        if matches!(self.check_job(admitted), Err(ToolError::OverBudget { .. })) {
            // The scheduler's looks, made again when they are needed, give way first (§3.3).
            drop(self.make_room(admitted)?);
        }
        self.check_job(admitted)?;
        let free = self.limits.budget.saturating_sub(self.memory().held()).saturating_sub(admitted);
        let allowance = if deferred { free.min(DEFERRED_JOB_ALLOWANCE) } else { free };
        let pinned = self.pin((spec.deps)(&params, self.map()).reads);
        let reservation = deferred.then(|| self.reserve(admitted.saturating_add(allowance)));
        Ok(PreparedJob {
            spec: *spec,
            params,
            pinned,
            fonts: self.fonts,
            look: self.look.clone(),
            packs: self.packs.clone(),
            memory: crate::tx::JobMemory { admitted, allowance },
            reservation,
            last: self.exports.share_for(spec.id),
            edit_limit: self.edit_limit,
        })
    }

    /// Reserves `bytes` for a job within the budget: beside everything the session holds but the
    /// host's caches and, when it does not fit beside them either, the scheduler's looks, which are
    /// evicted. History and the GPU's surfaces stay. Refused as [`Session::check_job`] refuses.
    fn make_room(&mut self, bytes: u64) -> Result<Arc<Reservation>, ToolError> {
        let room = self.reserve(bytes);
        // The reservation is in what is held: nothing more is asked for beside it.
        match self.check_job(0) {
            Err(ToolError::OverBudget { .. }) => self.evict_derived(),
            fits => return fits.map(|()| room),
        }
        match self.check_job(0) {
            Err(ToolError::OverBudget { budget, .. }) => Err(ToolError::OverBudget { needed: bytes, budget }),
            fits => fits.map(|()| room),
        }
    }

    /// Gives `job`, which this session prepared and whose run was refused with
    /// [`ToolError::OverBudget`], the `needed` bytes it asked for to draw with, in place of its
    /// allowance, so that it can run again over the map it pinned. The session's budget decides,
    /// not [`DEFERRED_JOB_ALLOWANCE`]: the host's caches give way (the host drops them to
    /// [`Session::cache_allowance`] before it runs the job), then the scheduler's looks; past
    /// that the job is refused and dropped, and its reservation with it. So is a job whose pinned
    /// map this session's ledger does not count: another session prepared it, and beside that map
    /// the budget here would not be what it says.
    pub fn widen_job(&mut self, mut job: PreparedJob, needed: u64) -> Result<PreparedJob, ToolError> {
        // The pin itself is the job's identity: while the job holds it, no other has its address.
        if !self.pins.iter().any(|pin| std::ptr::eq(pin.as_ptr(), Arc::as_ptr(&job.pinned.hold))) {
            return Err(ToolError::Failed(fantasymapcraft_base::Message::new(
                "It needs more memory than it was given, and its map is no longer the open one: open that map and start it again.",
            )));
        }
        // What it held already is part of what it will hold.
        job.reservation = None;
        job.reservation = Some(self.make_room(job.memory.admitted.saturating_add(needed))?);
        job.memory.allowance = needed;
        Ok(job)
    }

    /// The command and parameters of the last export that succeeded in this session for the caller
    /// `authority` is.
    pub(crate) fn last_export(&self, authority: &Authority) -> Option<(&'static str, Value)> {
        self.exports.get(authority)
    }

    /// [`ToolError::BaseChanged`] if a transaction committed since `pin` wrote something it reads.
    pub fn check_pin(&self, pin: &Pin) -> Result<(), ToolError> {
        if self.writers.changed_since(&pin.reads, pin.watermark) { Err(ToolError::BaseChanged) } else { Ok(()) }
    }
}
