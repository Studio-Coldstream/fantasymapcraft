//! The work split (#328 PR 3a, plan §2.2): the scheduler's jobs taken from the session on the
//! frame ([`Session::take_work`]), run on a lane's own worker ([`WorkBatch::run`]) and finished on
//! the frame again ([`Session::finish_work`]), on two lanes, so the open stroke's tail never waits
//! behind a slow batch of stored results and looks.
//!
//! **The lanes.** [`Lane::Tail`]: the open land stroke's worker tail, one job a batch. (PR 3b adds
//! a sealed stroke's final revision here, ahead of any open one: see [`Lanes::closing`] for the
//! hook it extends.) [`Lane::Bulk`]: sealed strokes' stored results and deep edits, and the looks
//! derived from the newest view. [`Session::work`] is take, run and finish for both lanes in one
//! call, its jobs picked together in the order a call has always picked them (sealed strokes, the
//! open tail, looks), so the CLI, MCP, the tests and the determinism corpus see what they saw.
//!
//! **The contract** (plan §2.2), point by point, and what keeps it:
//! 1. **Token.** Every batch carries a [`BatchToken`]: the session's nonce (new for every
//!    session value, clones included: [`Lanes`]' `Clone`), its lane and its sequence number.
//!    [`Session::finish_work`] refuses a token that is not the lane's one batch out in this
//!    session: it publishes nothing, releases nothing of this session's, and the batch is dropped
//!    there (its memory freed with it; dropped unfinished, its guard tells the session it came
//!    from, which recovers it).
//! 2. **Reservations** are made by the take and held in the lane's record ([`Out`]) until the
//!    batch is finished or recovered, never earlier and never twice: every later take reserves
//!    beside them ([`Lanes::reserved`]), and the ledger counts them in the scheduler's account.
//! 3. **Lent items stay owned and counted.** What a job takes out of the session (the tail's
//!    worker; a cell index kept for the next stroke) is charged to its lane's record while it is
//!    out ([`Out::owned`], with the edge and the object beneath the tail by address), and the slot
//!    it came from keeps a marker (`OpenLand::lent`; the looks a batch derives from, in
//!    [`Out::looks`]): nothing picks, evicts or re-runs a lent item. Whatever would touch it while
//!    it is out (a seal or withdrawal, a changed outline beneath the tail or a pack reload, a
//!    sealed stroke that needs the tail's room) leaves it to its return, and its result is then
//!    dropped by the existing tags ([`Lanes::closing`], `OpenLand::fresh`,
//!    `OpenLand::yield_on_return`), its reservation released.
//! 4. **No overlap.** While a lane has a batch out, [`Session::take_work`] for that lane gives
//!    `None` and [`Session::work`] refuses with [`WORK_OUT`]. Input, sealing, withdrawal,
//!    admission and [`Session::commit_ready`] go on.
//! 5. **Cancel and abandonment.** [`Session::cancel_work`] sets the batch's cancel token: a job
//!    not started by then is not run, and its lent items come home at finish; a deep edit's
//!    replay already running stops at its next step (the token is its batch's, beside the edit's
//!    own Cancel, so the edit is due again, never withdrawn), and is handed back as unrun. Stored
//!    results and looks have no step to stop at and finish as they run. A batch dropped
//!    without being finished (its worker panicked, or the host let it go) tells its session
//!    through its guard; [`Session::finish_abandoned`] (also run by every take and by
//!    [`Session::work`]) then releases its reservations and treats each lent item as lost: a lost
//!    tail worker restarts fresh at the newest revision under a new reservation, a look given up
//!    for a fresh derivation is derived again, a lost cell index is built again. Work lost so
//!    [`LOST_LIMIT`] times in a row is given up ([`LaneCounts::given_up`]): a sealed edit fails
//!    with [`WORK_LOST`], a look is refused, an open stroke's tail is no longer made; until then
//!    the lane takes one job a batch, so the job that is lost is found alone.
//! 6. **The sequencer stays on the frame.** A batch is `Send + 'static` (asserted below): it
//!    borrows nothing of the session, and the journal is owned by the session alone (a clone of
//!    it holds none), so a batch cannot write the journal, assign a `CommandId`, re-key or
//!    deliver: those take `&mut Session`, in [`Session::commit_ready`] and
//!    [`Session::commit_next`] only.
//! 7. **Cross-lane order.** A stroke's stored result is not picked while the tail batch still
//!    holds that stroke's worker ([`Lanes::closing`]): the cell index passes from the tail to the
//!    stored result when the worker comes home, as it does at the seal today. Each lane publishes
//!    in its own job order; tail results are display-only and never enter a stored result, so the
//!    committed state does not depend on how the lanes interleave (the determinism corpus runs
//!    under both lanes).

use std::collections::{BTreeMap, BTreeSet};
use std::num::NonZeroUsize;
use std::sync::atomic::{AtomicU8, AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};

use fantasymapcraft_base::{Message, ObjectId, Parallel, TxId};
use fantasymapcraft_brush::ChainVertex;
use fantasymapcraft_derive::CancelToken;
use fantasymapcraft_doc::Object;

use super::hold::{self, Held, Holding};
use super::{BrushInputs, Done, Job, StyleInputs};
use crate::stroke::Waiting;

/// What [`crate::Session::work`] says while a lane has a batch out.
pub const WORK_OUT: &str = "Engine work is under way on a lane: the scheduler cannot also run here until that batch is finished.";
/// What [`crate::Session::finish_work`] says of a batch that is not the lane's batch out in this
/// session (another session's, or one already finished or recovered).
pub const FOREIGN_BATCH: &str = "This engine work is not the batch out in this session: it was dropped, and nothing of it was used.";
/// What [`crate::Session::cancel_work`] says of a token that names no batch out in this session.
pub const NO_SUCH_BATCH: &str = "No engine work with this token is out in this session.";
/// Why a sealed stroke or deep edit failed whose work was lost [`LOST_LIMIT`] times in a row (its
/// batch dropped unfinished: a worker that panicked, every time).
pub const WORK_LOST: &str = "This edit was not kept: the work that makes it stopped unexpectedly three times in a row.";
/// Why a look is refused whose derivation was lost [`LOST_LIMIT`] times in a row (tried again once
/// its object changes).
pub const LOOK_LOST: &str = "the work that draws it stopped unexpectedly three times in a row";
/// How many times in a row the same work may be lost (its batch dropped unfinished) before the
/// session stops taking it (contract point 5): a stored result then fails, a look is refused, and
/// the open stroke's tail is no longer computed; each counted in [`LaneCounts::given_up`]. Until
/// then, a lane that lost work takes one job a batch, so the job that is lost is found alone.
pub const LOST_LIMIT: u32 = 3;

/// One of the two lanes engine work runs on (see the [module](self) docs).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Lane {
    /// The open land stroke's worker tail.
    Tail,
    /// Sealed strokes' stored results, deep edits, and the looks derived from the newest view.
    Bulk,
}

impl Lane {
    pub(super) fn index(self) -> usize {
        match self {
            Lane::Tail => 0,
            Lane::Bulk => 1,
        }
    }
}

/// Which batch a [`WorkBatch`] or [`WorkDone`] is: its session, its lane and its sequence.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct BatchToken {
    session: u64,
    lane: Lane,
    seq: u64,
}

impl BatchToken {
    /// The lane it runs on.
    pub fn lane(&self) -> Lane {
        self.lane
    }
}

/// The last session nonce handed out: a counter, not a clock or a random number.
static NONCES: AtomicU64 = AtomicU64::new(0);

fn next_nonce() -> u64 {
    NONCES.fetch_add(1, Ordering::Relaxed).wrapping_add(1)
}

/// A batch's state, shared by the session's record and the batch's guard.
const OUT: u8 = 0;
const RETURNED: u8 = 1;
const ABANDONED: u8 = 2;

/// Tells the session a batch was dropped without being finished (contract point 5).
#[derive(Debug)]
struct Guard(Arc<AtomicU8>);

impl Drop for Guard {
    fn drop(&mut self) {
        let _ = self.0.compare_exchange(OUT, ABANDONED, Ordering::AcqRel, Ordering::Acquire);
    }
}

thread_local! {
    /// Scheduler jobs run on this thread ([`jobs_run_here`]).
    static JOBS_HERE: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// How many scheduler jobs this thread has run, for a host to check that its frame thread runs
/// none (#328 PR 3a): a stored result a commit computed inline is one (fix round 1).
pub fn jobs_run_here() -> u64 {
    JOBS_HERE.with(std::cell::Cell::get)
}

pub(super) fn count_job_here() {
    JOBS_HERE.with(|c| c.set(c.get().saturating_add(1)));
}

/// Jobs taken from a session for one lane, to run on that lane's worker ([`WorkBatch::run`]).
#[must_use = "a batch dropped unrun is recovered by its session as abandoned"]
pub struct WorkBatch {
    pub(super) token: BatchToken,
    pub(super) jobs: Vec<Job>,
    pub(super) workers: Option<NonZeroUsize>,
    cancel: CancelToken,
    guard: Guard,
}

impl std::fmt::Debug for WorkBatch {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WorkBatch").field("token", &self.token).field("jobs", &self.jobs.len()).finish()
    }
}

impl WorkBatch {
    pub(super) fn new(token: BatchToken, jobs: Vec<Job>, workers: Option<NonZeroUsize>, out: &Out) -> WorkBatch {
        WorkBatch { token, jobs, workers, cancel: out.cancel.clone(), guard: Guard(Arc::clone(&out.state)) }
    }

    pub fn token(&self) -> BatchToken {
        self.token
    }

    /// How many jobs it holds.
    pub fn len(&self) -> usize {
        self.jobs.len()
    }

    pub fn is_empty(&self) -> bool {
        self.jobs.is_empty()
    }

    /// Its jobs, none run, to hand back to its session with [`crate::Session::finish_work`]: a
    /// host that could not start the lane's worker (fix round 2, Codex 1). Its lent items come
    /// home, its reservations are released and its work is due again, never counted as lost
    /// ([`LaneCounts::unstarted`]). Runs nothing, so it may be called on the frame.
    pub fn unstarted(self) -> WorkDone {
        let done = self.jobs.iter().map(|_| None).collect();
        WorkDone { token: self.token, jobs: self.jobs, done, counted: 0, unstarted: true, guard: self.guard }
    }

    /// Runs its jobs on `parallel` (at most the session's [`crate::Session::with_workers`] at
    /// once), each a pure function of what it was given; a job not started when the batch was
    /// cancelled is not run. Call it on the lane's worker, never on the frame.
    pub fn run(self, parallel: &dyn Parallel) -> WorkDone {
        let mut done = run_together(vec![self], parallel);
        done.pop().unwrap_or_else(unreachable_done)
    }
}

/// Never reached: [`run_together`] gives one result a batch.
#[cold]
fn unreachable_done() -> WorkDone {
    let state = Arc::new(AtomicU8::new(RETURNED));
    WorkDone {
        token: BatchToken { session: 0, lane: Lane::Tail, seq: 0 },
        jobs: Vec::new(),
        done: Vec::new(),
        counted: 0,
        unstarted: false,
        guard: Guard(state),
    }
}

/// Runs the jobs of `batches` together on `parallel`, as one call of the scheduler has always run
/// its jobs (all at once, at most the session's workers), each batch's results handed back apart.
/// [`crate::Session::work`] runs both lanes' batches so.
pub(super) fn run_together(batches: Vec<WorkBatch>, parallel: &dyn Parallel) -> Vec<WorkDone> {
    run_jobs(batches, parallel, true)
}

#[cfg(test)]
impl WorkBatch {
    /// [`WorkBatch::run`] with every job started before any cancel: one that comes later stops
    /// a job only at its next step (tests of contract point 5).
    pub(crate) fn run_started(self, parallel: &dyn Parallel) -> WorkDone {
        run_jobs(vec![self], parallel, false).pop().unwrap_or_else(unreachable_done)
    }
}

/// [`run_together`]; with `check_start`, a job not started when its batch is cancelled is not run.
fn run_jobs(batches: Vec<WorkBatch>, parallel: &dyn Parallel, check_start: bool) -> Vec<WorkDone> {
    let counted = hold::counted_here();
    let workers = batches.iter().find_map(|b| b.workers);
    let jobs: Vec<(&CancelToken, &Job)> = batches.iter().flat_map(|b| b.jobs.iter().map(move |j| (&b.cancel, j))).collect();
    let run = |(cancel, job): &(&CancelToken, &Job)| if check_start && cancel.is_cancelled() { None } else { Some(job.run(cancel)) };
    let mut done = match workers {
        Some(workers) => fantasymapcraft_base::parallel::map(&fantasymapcraft_base::parallel::Bounded { inner: parallel, workers: workers.get() }, &jobs, run),
        None => fantasymapcraft_base::parallel::map(parallel, &jobs, run),
    }
    .into_iter();
    drop(jobs);
    let mut counted = hold::counted_here().saturating_sub(counted);
    batches
        .into_iter()
        .map(|b| {
            let done: Vec<Option<Done>> = done.by_ref().take(b.jobs.len()).collect();
            WorkDone { token: b.token, jobs: b.jobs, done, counted: std::mem::take(&mut counted), unstarted: false, guard: b.guard }
        })
        .collect()
}

/// A batch's results, to finish on the frame ([`crate::Session::finish_work`]).
#[must_use = "results dropped unfinished are recovered by their session as abandoned"]
pub struct WorkDone {
    pub(super) token: BatchToken,
    pub(super) jobs: Vec<Job>,
    /// Each job's result; `None` for a job a cancel kept from running.
    pub(super) done: Vec<Option<Done>>,
    /// Allocations counted on the threads that ran it ([`crate::Session::scheduler_counted`]).
    pub(super) counted: u64,
    /// Handed back unstarted ([`WorkBatch::unstarted`]).
    pub(super) unstarted: bool,
    guard: Guard,
}

impl std::fmt::Debug for WorkDone {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WorkDone").field("token", &self.token).field("jobs", &self.jobs.len()).finish()
    }
}

impl WorkDone {
    pub fn token(&self) -> BatchToken {
        self.token
    }

    /// Marks it finished: its guard no longer reports it abandoned.
    pub(super) fn returned(&self) {
        self.guard.0.store(RETURNED, Ordering::Release);
    }
}

/// Contract point 6: a batch borrows nothing of the session and may cross to a worker.
const _: () = {
    const fn send_static<T: Send + 'static>() {}
    send_static::<WorkBatch>();
    send_static::<WorkDone>();
};

/// A batch out, as its session keeps it (contract points 2 and 3).
#[derive(Clone, Debug)]
pub(super) struct Out {
    seq: u64,
    /// The session's nonce when it was taken: another in a clone, whose copy of this record is
    /// recovered as abandoned.
    nonce: u64,
    state: Arc<AtomicU8>,
    cancel: CancelToken,
    /// What its take reserved, and the part of it that is mandatory work's.
    pub reserved: u64,
    pub mandatory: u64,
    /// What its jobs hold that the session no longer counts itself: the tail's worker (what it
    /// holds alone) and a cell index lent to a stored result or a deep edit.
    pub owned: u64,
    /// What its jobs hold by address: the tail worker's edge and the object beneath it.
    pub held: Held,
    /// The chain the tail's job reads, counted while the open stroke's own chain is another (a
    /// feed while it was out made a new one).
    pub chain: Option<Arc<Vec<ChainVertex>>>,
    /// The looks its jobs derive from: no eviction takes them while it is out.
    pub looks: BTreeSet<ObjectId>,
    /// The open stroke whose worker it holds.
    pub tail: Option<TxId>,
    /// The look asked for at a commit, taken alone (#592, [`super::warm`]): its take read neither the
    /// sealed strokes nor a host's backlog, so its finish moves no step of the overload ladder.
    pub warm: bool,
    /// The oldest edit's stored result taken alone ([`crate::Session::take_front_result`]): its
    /// take read no backlog either, and its finish moves no step of the ladder.
    pub front: bool,
    /// Each job's work and what it reads (contract points 2, 3 and 5): kept charged while the
    /// session no longer charges it itself, deferred from an inline commit, counted when lost.
    pub lent: Vec<Lent>,
}

/// One job of a batch out, as its session keeps it.
#[derive(Clone, Debug)]
pub(super) enum Lent {
    /// The open stroke `tx`'s tail.
    Tail(TxId),
    /// Sealed stroke `tx`'s final revision (#328 PR 3b1).
    Final(TxId),
    /// Pending stroke or deep edit `tx`'s stored result, from `awaiting`: the ribbon, the objects
    /// and the checkpoints it reads stay the job's until the batch is finished, also once a
    /// withdrawal or a rebase took the pending entry that charged them; then they are charged here
    /// (counted once, when first needed).
    Sealed { tx: TxId, revision: u64, awaiting: Arc<Waiting>, held: OnceLock<Held> },
    /// A look of `object` under `brushes` and `styles`: the object stays the job's, also once no view holds it
    /// (then it is charged here).
    Look { object: Arc<Object>, brushes: BrushInputs, styles: StyleInputs, held: OnceLock<Held> },
}

impl Lent {
    /// Which work it is, as lost work is counted.
    pub(super) fn key(&self) -> Lost {
        match self {
            Lent::Tail(tx) => Lost::Tail(*tx),
            Lent::Final(tx) => Lost::Final(*tx),
            Lent::Sealed { tx, revision, awaiting, .. } => Lost::Sealed { tx: *tx, revision: *revision, reads: reads_of(awaiting) },
            Lent::Look { object, brushes, styles, .. } => Lost::Look { id: object.id(), reads: object_of(object), made: (*brushes, *styles) },
        }
    }
}

/// The identity of what a stored result's job reads (fix round 2, Codex 2): a reload, or a rebase
/// that runs the edit again, stages it afresh, so lost work counted before it is other work. A
/// rebase that keeps the staged result (`reapply`) keeps its `awaiting`, whose reads did not
/// change: its losses rightly carry over. Each count keeps what it names alive ([`Pin`]), so the
/// address is never another allocation's while the count exists (fix round 3, Ember 1).
pub(super) fn reads_of(awaiting: &Arc<Waiting>) -> usize {
    Arc::as_ptr(awaiting) as usize
}

/// The identity of the object a look's job reads (as [`reads_of`]).
pub(super) fn object_of(object: &Arc<Object>) -> usize {
    Arc::as_ptr(object) as usize
}

/// Work lost with a batch dropped unfinished, as [`Lanes::lost`] counts it: the work itself, its
/// revision and what it reads (fix round 2, Codex 2), not only its transaction or object, so a
/// loss of work since staged afresh never counts toward giving up the work now due. An open
/// stroke's tail is keyed by its stroke: its inputs change with every sample, and giving it up
/// only stops its preview.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Lost {
    Tail(TxId),
    /// A sealed stroke's final revision, keyed by its stroke as the tail is: counted apart from
    /// the open job that may have been out at the seal (E11).
    Final(TxId),
    Sealed {
        tx: TxId,
        revision: u64,
        reads: usize,
    },
    Look {
        id: ObjectId,
        reads: usize,
        /// The packs and styles it is made with: with others it is other work.
        made: (BrushInputs, StyleInputs),
    },
}

/// What a lost count's key names, kept alive beside the count (fix round 3, Ember 1): a key holds
/// an address, which a later allocation could take once what it named was freed and so inherit
/// an old count. Held only while the count is (a finish, a give-up or a sweep at the next take or
/// `work` call ends it).
#[derive(Clone, Debug)]
pub(super) enum Pin {
    Tail,
    Reads(Arc<Waiting>),
    Object(Arc<Object>),
}

/// A lost count: how many times in a row, and what its key names.
#[derive(Clone, Debug)]
pub(super) struct LostCount {
    pub n: u32,
    pin: Pin,
}

impl LostCount {
    /// What its key names.
    pub(super) fn pin(&self) -> &Pin {
        &self.pin
    }
}

impl Lent {
    /// What [`Lent::key`] names, to keep alive beside its count.
    pub(super) fn counted(&self) -> LostCount {
        let pin = match self {
            Lent::Tail(_) | Lent::Final(_) => Pin::Tail,
            Lent::Sealed { awaiting, .. } => Pin::Reads(Arc::clone(awaiting)),
            Lent::Look { object, .. } => Pin::Object(Arc::clone(object)),
        };
        LostCount { n: 0, pin }
    }
}

impl Lost {
    pub(super) fn lane(self) -> Lane {
        match self {
            Lost::Tail(_) | Lost::Final(_) => Lane::Tail,
            Lost::Sealed { .. } | Lost::Look { .. } => Lane::Bulk,
        }
    }
}

impl Out {
    fn new(seq: u64, nonce: u64) -> Out {
        Out {
            seq,
            nonce,
            state: Arc::new(AtomicU8::new(OUT)),
            cancel: CancelToken::new(),
            reserved: 0,
            mandatory: 0,
            owned: 0,
            held: Held::default(),
            chain: None,
            looks: BTreeSet::new(),
            tail: None,
            warm: false,
            front: false,
            lent: Vec::new(),
        }
    }

    fn abandoned(&self, nonce: u64) -> bool {
        self.nonce != nonce || self.state.load(Ordering::Acquire) == ABANDONED
    }

    /// Whether it was dropped unfinished in this session (not a copy of another session's).
    pub(super) fn lost(&self, nonce: u64) -> bool {
        self.nonce == nonce && self.state.load(Ordering::Acquire) == ABANDONED
    }

    /// Whether [`crate::Session::cancel_work`] cancelled it.
    pub(super) fn cancelled(&self) -> bool {
        self.cancel.is_cancelled()
    }
}

/// The session's lanes: its nonce, the batch out on each lane, and what waits for a batch's
/// return.
#[derive(Debug)]
pub(crate) struct Lanes {
    nonce: u64,
    seq: u64,
    out: [Option<Out>; 2],
    /// A stroke sealed or withdrawn while the tail batch held its worker: its transaction and
    /// target. When the worker comes home its cell index is kept for the target (as the seal
    /// keeps it when the worker is home), and until then the stroke's stored result is not picked
    /// (contract point 7). Only with wet tails off (#328 PR 3b1, S8): with them on, the worker
    /// goes into the stroke's final revision, which keeps the stroke's place instead.
    pub closing: Option<(TxId, Option<ObjectId>)>,
    /// The last bulk pick left a sealed stroke waiting for room: a tail paused for it does not
    /// resume in a take of the tail lane alone (it would take the room back before the stroke's
    /// is reserved; a call that picks both lanes admits the sealed strokes first anyway).
    pub sealed_blocked: bool,
    /// What happened to its batches ([`crate::Session::lane_counts`]).
    pub counts: LaneCounts,
    /// Work lost with a batch dropped unfinished, and how many times in a row ([`LOST_LIMIT`]):
    /// forgotten once that work is finished, or gone.
    pub lost: BTreeMap<Lost, LostCount>,
}

/// What became of a session's batches beyond the ordinary finish, counted since it was made
/// (kept apart from [`super::WorkTrace`], which a run on [`crate::Session::work`] alone hashes
/// as it always has).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LaneCounts {
    /// Batches taken, of each lane: the tail lane's, then the bulk lane's.
    pub taken: [u64; 2],
    /// Jobs a cancel kept from running ([`crate::Session::cancel_work`]): their lent items came
    /// home.
    pub cancelled: u64,
    /// Batches dropped unfinished and recovered ([`crate::Session::finish_abandoned`]).
    pub abandoned: u64,
    /// Batches handed back unstarted ([`WorkBatch::unstarted`]: a host that could not start a
    /// thread for them): their work is due again, and never counted as lost.
    pub unstarted: u64,
    /// Batches refused at [`crate::Session::finish_work`]: another session's, or not the lane's
    /// batch out.
    pub refused: u64,
    /// Work no longer taken after it was lost [`LOST_LIMIT`] times in a row: a stored result
    /// failed ([`WORK_LOST`]), a look refused ([`LOOK_LOST`]), an open stroke's tail no longer
    /// computed. A host says so (AGENTS.md rule 15).
    pub given_up: u64,
    /// Sealed land strokes' final revisions published (#328 PR 3b1).
    pub finals_published: u64,
    /// Final revisions left unmade because their room did not fit (each time, not counting a
    /// retry that failed again).
    pub finals_unmade_room: u64,
    /// Final revisions left unmade because their work was lost [`LOST_LIMIT`] times in a row.
    pub finals_unmade_lost: u64,
    /// Final revisions refused by one of the rough edge's budget limits
    /// (`BrushError::is_edge_budget`).
    pub finals_refused_edge_budget: u64,
    /// Final revisions refused otherwise (a worker that could not be made, any other refusal).
    pub finals_refused_other: u64,
    /// Sealed strokes' stored results taken with a cell index to apply in (their final's, or
    /// the one kept for their target), so it is not built again: once each, whether a batch or a
    /// commit computes it.
    pub stored_with_cells: u64,
    /// [`LaneCounts::finals_unmade_room`] by why the final went whole (#328 PR 3b2a), indexed by
    /// [`super::UnmadeWhy::index`]: they sum to it.
    pub finals_unmade_room_by: [u64; super::UnmadeWhy::COUNT],
    /// Finals dropped at their stroke's commit before they ran (`Due`, `Retry`, or awaiting an open
    /// revision not out): a save, a close, a settle or an undo committed the stroke first.
    pub finals_dropped_due: u64,
    /// Times a take left a final due, its local run short only by the bulk lane's batch out
    /// (#328 PR 3b2a, part 3), or its target's look out in it and its whole run too large (#592):
    /// tried again once that batch starts or ends, or the free room changes.
    pub final_waits: u64,
    /// Times a take skipped the open stroke's local revision, short only by the bulk lane's batch
    /// out, its worker and edge kept (#328 PR 3b2a, part 2), or its whole one while its target's look
    /// is out there (#592): due still, and taken once there is room.
    pub tail_skips: u64,
    /// Looks taken on their own for the land the last stroke painted
    /// ([`crate::Session::take_warm_look`], #592).
    pub warm_looks: u64,
    /// Land looks evicted, or marked so, because their new derivation did not fit beside the finals
    /// of the pending strokes on that same land, and would have without what those finals alone keep
    /// alive, which goes at the strokes' commits (#592). Not counted: a look short by another land's
    /// final or by a claimed one, and one left waiting for room rather than evicted. Read by nothing
    /// that decides anything.
    pub looks_unfit_beside_finals: u64,
}

impl Default for Lanes {
    fn default() -> Self {
        Lanes { nonce: next_nonce(), seq: 0, out: [None, None], closing: None, sealed_blocked: false, counts: LaneCounts::default(), lost: BTreeMap::new() }
    }
}

impl Clone for Lanes {
    /// A clone is another session: a nonce of its own, so no batch of the original finishes in
    /// it, and its copies of the batches out are recovered as abandoned (their lent items are not
    /// in the clone).
    fn clone(&self) -> Self {
        Lanes {
            nonce: next_nonce(),
            seq: self.seq,
            out: self.out.clone(),
            closing: self.closing,
            sealed_blocked: self.sealed_blocked,
            counts: self.counts,
            lost: self.lost.clone(),
        }
    }
}

impl Lanes {
    /// This session's nonce.
    pub fn nonce(&self) -> u64 {
        self.nonce
    }

    pub fn out(&self, lane: Lane) -> Option<&Out> {
        self.out.get(lane.index()).and_then(Option::as_ref)
    }

    pub fn out_mut(&mut self, lane: Lane) -> Option<&mut Out> {
        self.out.get_mut(lane.index()).and_then(Option::as_mut)
    }

    /// Whether any lane has a batch out.
    pub fn busy(&self) -> bool {
        self.out.iter().any(Option::is_some)
    }

    /// The token of the batch out on `lane`.
    pub fn token(&self, lane: Lane) -> Option<BatchToken> {
        self.out(lane).map(|o| BatchToken { session: self.nonce, lane, seq: o.seq })
    }

    /// Starts a record for a batch on `lane` (none out there), with its token.
    pub fn open(&mut self, lane: Lane) -> BatchToken {
        self.seq = self.seq.saturating_add(1);
        if let Some(slot) = self.out.get_mut(lane.index()) {
            *slot = Some(Out::new(self.seq, self.nonce));
        }
        BatchToken { session: self.nonce, lane, seq: self.seq }
    }

    /// Takes `lane`'s record away (its batch finished, recovered, or never made).
    pub fn close(&mut self, lane: Lane) -> Option<Out> {
        self.out.get_mut(lane.index()).and_then(Option::take)
    }

    /// Whether `token` is the batch out on its lane in this session.
    pub fn is_out(&self, token: BatchToken) -> bool {
        token.session == self.nonce && self.out(token.lane).is_some_and(|o| o.seq == token.seq && o.nonce == self.nonce)
    }

    /// Asks the batch `token` names to stop.
    pub fn cancel(&self, token: BatchToken) -> Result<(), Message> {
        if !self.is_out(token) {
            return Err(Message::new(NO_SUCH_BATCH));
        }
        if let Some(o) = self.out(token.lane) {
            o.cancel.cancel();
        }
        Ok(())
    }

    /// The lanes whose batch was dropped unfinished (or belongs to the session this one was
    /// cloned from).
    pub fn abandoned_lanes(&self) -> Vec<Lane> {
        [Lane::Tail, Lane::Bulk].into_iter().filter(|l| self.out(*l).is_some_and(|o| o.abandoned(self.nonce))).collect()
    }

    /// What the batches out reserved, and the mandatory part of it.
    pub fn reserved(&self) -> (u64, u64) {
        self.out.iter().flatten().fold((0, 0), |(r, m), o| (r.saturating_add(o.reserved), m.saturating_add(o.mandatory)))
    }

    /// Whether `id`'s look is lent to a batch out.
    pub fn look_lent(&self, id: ObjectId) -> bool {
        self.out.iter().flatten().any(|o| o.looks.contains(&id))
    }

    /// Whether pending transaction `tx`'s stored result is a batch's work now: a job out computes
    /// it, or it waits for the tail's worker to come home ([`Lanes::closing`]). Nothing computes it
    /// inline meanwhile (contract points 3 and 7): a commit waits for the batch's finish.
    pub fn lends(&self, tx: TxId) -> bool {
        self.closing.is_some_and(|(c, _)| c == tx)
            || self.out.iter().flatten().flat_map(|o| &o.lent).any(|l| matches!(l, Lent::Sealed { tx: t, .. } if *t == tx))
    }

    /// What the batches out hold that the session does not count itself (contract point 3):
    /// `chain_of(tx)`, the open stroke's own chain if `tx` is open, tells whether a tail job's
    /// chain is still the stroke's; `charges(tx, awaiting)`, whether a pending entry still charges
    /// what a stored result's job reads; `viewed(object)`, whether a view still holds the object
    /// a look's job reads. What no longer is charged so is charged here.
    #[cfg(test)]
    pub fn held(
        &self,
        chain_of: impl Fn(TxId) -> Option<*const Vec<ChainVertex>>,
        charges: impl Fn(TxId, &Arc<Waiting>) -> bool,
        viewed: impl Fn(&Arc<Object>) -> bool,
    ) -> Option<Held> {
        self.held_but(None, chain_of, charges, viewed)
    }

    /// [`Lanes::held`] without the batch out on `but`'s lane (#328 PR 3b2a: what the bulk lane's
    /// batch holds is the difference).
    pub fn held_but(
        &self,
        but: Option<Lane>,
        chain_of: impl Fn(TxId) -> Option<*const Vec<ChainVertex>>,
        charges: impl Fn(TxId, &Arc<Waiting>) -> bool,
        viewed: impl Fn(&Arc<Object>) -> bool,
    ) -> Option<Held> {
        if !self.busy() {
            return None;
        }
        let mut h = Held::default();
        let kept = [Lane::Tail, Lane::Bulk].into_iter().filter(|l| Some(*l) != but).filter_map(|l| self.out(l));
        for o in kept {
            h.add(&o.held);
            // Its table is the record's own memory too (fix round 3, Ember 5).
            h.owned = h.owned.saturating_add(o.owned).saturating_add(o.held.table_bytes());
            if let (Some(chain), Some(tx)) = (&o.chain, o.tail)
                && chain_of(tx) != Some(Arc::as_ptr(chain))
            {
                h.owned = h.owned.saturating_add(hold::chain(chain.capacity()));
            }
            for lent in &o.lent {
                // The table that counts them is the record's own memory, charged with them (fix
                // round 2, Codex 3), and charged alone once the session charges them again.
                match lent {
                    Lent::Sealed { tx, awaiting, held, .. } if !charges(*tx, awaiting) => {
                        h.add(held.get_or_init(|| {
                            let mut hp = Holding::default();
                            super::evict::waiting_holding(&mut hp, awaiting);
                            hp.freeze_kept(false)
                        }));
                    }
                    Lent::Look { object, held, .. } if !viewed(object) => {
                        h.add(held.get_or_init(|| {
                            let mut hp = Holding::default();
                            hp.object(object);
                            hp.freeze_kept(false)
                        }));
                    }
                    Lent::Sealed { held, .. } | Lent::Look { held, .. } => {
                        if let Some(table) = held.get() {
                            h.owned = h.owned.saturating_add(table.table_bytes());
                        }
                    }
                    Lent::Tail(_) | Lent::Final(_) => {}
                }
            }
        }
        Some(h)
    }
}
