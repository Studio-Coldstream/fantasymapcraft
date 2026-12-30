//! The session and its transaction sequencer (architecture §3.2, §3.6; engine PR 2 of 4).
//!
//! **One sequence.** Every edit, from any origin, is admitted with a [`TxId`] from a counter that
//! never rewinds, takes its allocated ids at admission (§2.4), and has its stored result computed
//! at once against the view beneath it: the committed map with every earlier pending transaction
//! applied. The result is kept as that transaction's own speculative view (patches and the
//! map they give, sharing `doc`'s `Arc` chunks with the view beneath, §3.4); nothing pending is
//! mixed into the committed map. Queries read the newest view.
//!
//! **Commit order is admission order.** [`Session::commit_next`] takes the oldest transaction,
//! assigns its `CommandId`, re-keys its provisional ids through one remap table, publishes the
//! committed map and hands back its patch group. A failed or withdrawn transaction leaves a gap in
//! `TxId`s and consumes no `CommandId`.
//!
//! **Rebase.** When a transaction is withdrawn, fails, or commits with a result other than its
//! speculative one (re-keyed ids), every later pending transaction gets a new base view. One whose
//! read set does not meet what changed keeps its patches, re-applied on the new base; one whose
//! read set does is recomputed from its parameters, and fails (with its reason) only if it no
//! longer applies. Worker results carry a [`Tag`] and are dropped when stale ([`Session::publish`]).
//!
//! **Durability** ([`durable`], engine PR 4): with a recovery folder, a `CommandId` is the `Seq`
//! of its journal group's first record, and "committed" means durable (invariant A): the group is
//! written and synced before the committed map is replaced. A failed write leaves the transaction
//! `InDoubt` and the map read-only until [`Session::resolve`]. Without a recovery folder, `CommandId`s
//! come from a counter and every outcome says the edit lives in memory only.
//!
//! **Work off the sequencer** ([`schedule`], engine PR 6): sealed strokes' stored results, the
//! open land stroke's worker tail and the derived looks run on the host's workers when it calls
//! [`Session::work`], and re-enter through their tags; a commit computes a stroke's stored result
//! itself if no worker has yet. The session has no thread of its own, and each commit is its own
//! group commit.
//!
//! **Strokes** ([`crate::stroke`], engine PR 5): a stroke is admitted `Open` at pen-down and
//! sealed at pen-up; nothing behind an open transaction commits, undo is refused while one is
//! open, a save leaves it open and a close waits for its pen-up (or "Close anyway").
//!
//! **History** (engine PR 3, [`crate::history`]): every committed edit that wrote something becomes
//! a step holding the committed map before and after it; undo and redo are transactions of their
//! own whose patches are computed from those snapshots, and commit like any edit. After every
//! commit the memory ledger measures what the session holds and drops history steps, oldest
//! first and each announced in the outcome, to keep within its limits ([`crate::memory`]).

use std::collections::{BTreeMap, VecDeque};
use std::sync::{Arc, PoisonError, RwLock, Weak};

use fantasymapcraft_base::{CommandId, InvocationId, Message, ObjectId, Seed, TxId};
use fantasymapcraft_derive::{CancelToken, NoProgress, Progress, ViewId};
use fantasymapcraft_doc::{Bookkeeping, Map};
use fantasymapcraft_format::Patch;
use fantasymapcraft_pack::{Look, Pack};
use serde_json::Value;

use crate::dependents::{Dependents, Step};
use crate::error::ToolError;
use crate::history::{Direction, History, Moved};
use crate::ledger::{InvocationKey, InvocationStatus, Ledger};
use crate::memory::{Accounts, MemoryLimits};
use crate::rekey::{Provisional, Remap};
use crate::stroke::{BrushEvaluator, StrokeEvaluator, StrokeJob, Waiting};
use crate::tool::{Outcome, ToolSpec};
use crate::tools::brush::token::{Bound, Previews};
use crate::tx::{Authority, Key, Keys, Tag, Tx, TxState, mode_of};

mod budget;
mod commit;
mod durable;
mod jobs;
mod kept;
mod packs;
pub(crate) mod phases;
mod preview;
pub mod schedule;
mod staging;
mod strokes;
mod undo;

pub use commit::{AUTOMATIC_SETTLE, AUTOMATIC_SETTLE_FAILED, AUTOMATIC_SETTLE_REFUSED};
pub(crate) use durable::seal_cost;
pub use durable::{
    AttachReport, CLOSE_WAITS_FOR_PEN_UP, CLOSE_WAITS_FOR_RECORDS, Closed, DiskDone, DiskWrite, DurableOptions, EDIT_HEADER, EDIT_LIMIT, EditCost, InFile,
    LOCK_NAME, LeftMap, LeftNote, MAX_BACKLOG, RESTORED, Readied, Recovered, RecoveredStroke, Recovery, SAVE_OF_ANOTHER_MAP, STROKE_RESERVE, SaveSnapshot,
    SaveState, Saved, TORN_TAIL, TakeWrite, Taken, UNCONFIRMED, Unconfirmed, Written,
};
pub use jobs::{DEFERRED_JOB_ALLOWANCE, HostWatch, HostWork, Pin, Pinned, PreparedJob, Reservation};
pub use kept::{KEEP_MS, KEPT_NAME, folder_is_spent};
pub use packs::{Loaded, NotOffered};
#[doc(hidden)]
pub use phases::{Phase, PhaseWatch};
use staging::{At, extend, outcome_value, reapply, run_edit};

/// The most transactions pending at once; admission is refused past it.
pub const MAX_PENDING: usize = 256;
/// How many settled transactions [`Session::state`] remembers.
pub const MAX_SETTLED: usize = 4096;
/// The most unreported failures and pending transactions together: past it, admission is refused
/// until [`Session::settle`] reports the failures, so no failure is ever dropped unreported.
pub const MAX_UNREPORTED: usize = 4096;

/// What every committed outcome of a session without a recovery folder says (AGENTS.md rule 15):
/// see [`Session::attach`] and [`Session::recover`].
pub const NOT_SAVED: &str = "Applied in memory only: this map has no recovery folder, so its edits are not saved to disk.";

/// What an undo that withdrew a sealed stroke says while the disk still refuses the tombstone
/// recording that withdrawal: the stroke is gone here, but a crash would offer it again. Only
/// while its record is owed (see [`Session::undurable_decisions`]).
pub const UNDO_NOT_SAVED: &str = "The undo is not saved yet: the disk refused it. A crash now would offer the stroke again.";

/// A transaction the sequencer admitted and staged, not yet committed: **not** success.
#[derive(Clone, Debug, PartialEq)]
pub struct Admitted {
    pub tx: TxId,
    /// Its speculative view.
    pub view: ViewId,
    /// Its speculative result, with `"state": "sealed"`.
    pub value: Value,
}

/// A committed transaction and its patch group, in order, as the journal holds it.
#[derive(Clone, Debug, PartialEq)]
pub struct Committed {
    pub tx: TxId,
    pub command: CommandId,
    pub patches: Vec<Patch>,
    pub outcome: Outcome,
    /// For an undo or a redo: which step it moved (the journal writes `Revert` or `Reapply`).
    pub moved: Option<Moved>,
    /// What the engine admitted right after it, behind every edit pending then: the automatic
    /// settle of each land object it took to its budget (D22, P1b-T4), a transaction and undo step
    /// of its own.
    pub follow_ons: Vec<TxId>,
}

/// How a transaction left the sequence, or stopped in it.
#[derive(Clone, Debug, PartialEq)]
pub enum Settled {
    Committed(Committed),
    Failed {
        tx: TxId,
        error: ToolError,
    },
    /// The write or sync of its journal group failed, so whether it is saved is unknown (§3.2
    /// `InDoubt`): not success. It stays pending, flagged, and the map is read-only until
    /// [`Session::resolve`] reads the journal back and decides it by the group's presence (or the
    /// next recovery of the folder does).
    InDoubt {
        tx: TxId,
        command: CommandId,
        error: ToolError,
    },
}

impl Settled {
    pub fn tx(&self) -> TxId {
        match self {
            Settled::Committed(c) => c.tx,
            Settled::Failed { tx, .. } | Settled::InDoubt { tx, .. } => *tx,
        }
    }
}

/// A result computed for a pending transaction, with its [`Tag`]; [`Session::publish`] applies it
/// or drops it.
#[derive(Clone, Debug)]
pub struct Computed {
    tag: Tag,
    result: Result<Staged, ToolError>,
}

impl Computed {
    pub fn tag(&self) -> Tag {
        self.tag
    }
}

/// What became of a published result.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Publication {
    Applied,
    /// Stale: its transaction is no longer pending, or its base view or input moved on.
    Dropped,
}

/// A transaction ready to publish: its `CommandId`, the re-keying of its provisional ids and its
/// final result.
#[derive(Clone, Debug)]
struct Prepared {
    command: CommandId,
    remap: Remap,
    staged: Staged,
    /// Its committed outcome's value, as the journal's ledger keeps it.
    value: Value,
    /// What its dependents wrote beside its staged result: the later views rebase on it.
    dependents: Option<Keys>,
}

/// What a transaction was admitted with: enough to compute it again.
#[derive(Clone, Debug)]
struct Input {
    tx: TxId,
    spec: ToolSpec,
    params: Value,
    authority: Authority,
    /// The ids reserved at admission: `[first, end)`.
    reserved: Option<(u64, u64)>,
    /// The ids reserved at admission for its dependents, after its own ([`crate::dependents`]).
    dependent_ids: Option<(u64, u64)>,
    /// For an undo or a redo: the step and the map it goes back or forward to.
    history: Option<Move>,
    /// For a stroke: its start and, once sealed, its conditioned input ([`crate::stroke`]).
    stroke: Option<Box<StrokeJob>>,
    /// For a `brush.stroke` sent with a preview token: what its preview bound, checked whenever it
    /// is staged and on entering `Committing` ([`crate::tools::brush::token`]).
    preview: Option<Arc<Bound>>,
    /// For a deep edit (P1b-T3): its replay, once the scheduler or its commit has done it; the
    /// command stages it while it holds for the object as it stands.
    deep: Option<Arc<crate::stroke::deep::DeepDone>>,
    /// For a deep edit: its progress and Cancel, made at its admission (linked to the admitting
    /// call's cancel token) and kept through every staging and replay after (review of T3).
    deep_progress: Option<Arc<crate::stroke::EditProgress>>,
}

impl Input {
    /// The first id reserved at admission, its own or its dependents'.
    fn first_id(&self) -> Option<u64> {
        self.reserved.or(self.dependent_ids).map(|r| r.0)
    }

    /// The end of every id reserved at admission, its dependents' included.
    fn ids_end(&self) -> Option<u64> {
        match (self.reserved, self.dependent_ids) {
            (None, None) => None,
            (a, b) => Some(a.map_or(0, |r| r.1).max(b.map_or(0, |r| r.1))),
        }
    }
}

/// An undo or redo transaction's input: its stored result is the patches from the view beneath
/// it to `target`, and its view is `target` itself, sharing its nodes with the history.
#[derive(Clone, Debug)]
pub(crate) struct Move {
    direction: Direction,
    of: CommandId,
    name: &'static str,
    target: Map,
    /// How many steps it moves over, `of` the furthest.
    steps: usize,
}

/// Who asks for an admission, and how: the caller's authority, its request id with the
/// parameters' fingerprint, and the job's cancellation and progress.
pub(crate) struct Request<'a> {
    pub authority: &'a Authority,
    pub invocation: Option<InvocationKey>,
    pub cancel: &'a CancelToken,
    pub progress: &'a dyn Progress,
}

/// What an undo or redo request came to.
#[derive(Debug)]
pub(crate) enum HistoryAdmission {
    /// Done at once: an undo that withdrew a pending transaction.
    Done(Box<Outcome>),
    /// A transaction, staged and pending.
    Pending(Admitted),
}

/// A transaction's stored result: its speculative view.
#[derive(Clone, Debug)]
pub(crate) struct Staged {
    view: ViewId,
    map: Option<Map>,
    patches: Vec<Patch>,
    writes: Keys,
    /// What staging read past the declared reads ([`Tx::read`](crate::tx::Tx::read)): kept by a
    /// re-application, chosen afresh by a new staging.
    reads: Keys,
    provisional: Vec<Provisional>,
    reported: Vec<(&'static str, ObjectId)>,
    seed: Option<Seed>,
    value: Value,
    notices: Vec<Message>,
    /// A sealed stroke staged before its stored result is in ([`crate::stroke`]): it does not
    /// commit until the scheduler (or the commit itself) has computed it.
    awaiting: Option<Arc<Waiting>>,
    /// No dependent is due for it ([`crate::Tx::changes_nothing_drawn`]).
    still: bool,
    /// What History calls it ([`crate::Tx::call_it`]); its command's title when `None`.
    step: Option<&'static str>,
    /// What its commit does to the prefix checkpoints of the land objects it writes (P1b-O5b).
    ladders: Vec<crate::tx::LadderStep>,
}

#[derive(Clone, Debug)]
struct Pending {
    input: Input,
    /// The input's revision ([`Tag::input`]): raised whenever `input` changes, so a result
    /// computed from an earlier input is dropped at publication.
    revision: u64,
    invocation: Option<InvocationKey>,
    reads: Keys,
    state: TxState,
    base: ViewId,
    result: Staged,
    /// Set while it is `Committing` or `InDoubt`: what it writes (or wrote, to publish if the
    /// journal finds it whole); measured with the views.
    prepared: Option<Box<Prepared>>,
    /// Its dependents' plan, made once when its commit is first prepared and reused when it is
    /// prepared again ([`crate::dependents`]); `Some(None)` when nothing was due.
    step: Option<Arc<Option<Step>>>,
}

/// The last command that wrote each key, for [`Pin`]s.
#[derive(Clone, Debug, Default)]
struct Writers {
    last: u64,
    whole: u64,
    keys: BTreeMap<Key, u64>,
}

impl Writers {
    fn record(&mut self, writes: &Keys, command: u64) {
        self.last = command;
        if writes.is_whole_map() {
            self.whole = command;
            self.keys.clear();
        } else {
            self.keys.extend(writes.iter().map(|k| (*k, command)));
        }
    }

    fn changed_since(&self, reads: &Keys, watermark: u64) -> bool {
        if reads.is_empty() {
            false
        } else if reads.is_whole_map() {
            self.last > watermark
        } else {
            self.whole > watermark || reads.iter().any(|k| self.keys.get(k).is_some_and(|&c| c > watermark))
        }
    }
}

/// Whether what pending transaction `p` reads changed: its declared reads, what its staging read
/// besides (a stroke's discovery of the other objects it paints, HP-13 F4), what it wrote (a
/// write over an object that changed beneath it is never applied again blindly) and every object
/// a stroke waiting for its stored result reads (its target and the other objects it paints),
/// against `changed`.
fn reads_changed(p: &Pending, changed: &Keys) -> bool {
    p.reads.intersects(changed)
        || p.result.reads.intersects(changed)
        || p.result.writes.intersects(changed)
        || p.result.awaiting.as_ref().is_some_and(|a| a.objects().into_iter().any(|o| changed.contains(Key::Object(o))))
}

/// What a command computes with besides its input.
struct Env<'a> {
    fonts: &'static fantasymapcraft_derive::Fonts,
    look: Option<&'a Look>,
    packs: &'a [Arc<Pack>],
    not_offered: &'a NotOffered,
    nonce: [u8; 16],
    strokes: &'a dyn StrokeEvaluator,
    /// The most bytes an edit's records may take ([`Session::with_edit_limit`]).
    edit_limit: usize,
    /// The session's prefix checkpoints of its land objects (P1b-O5b).
    ladders: &'a BTreeMap<ObjectId, fantasymapcraft_region::Checkpoints>,
    /// What re-arranges as edits commit: a previewed stroke's token binds what it reads.
    dependents: Option<&'a dyn Dependents>,
    /// The look `map.new` gives a new map.
    new_look: Option<crate::looks::NewLook>,
    /// Who times the edit's checks, if anyone.
    watch: Option<Arc<dyn PhaseWatch>>,
}

/// One open map (or none), its pending transactions and the bookkeeping that is not undoable
/// content: see the [module](self) docs. Cheap to clone (maps share their chunks); a clone is an
/// independent session.
#[derive(Clone, Debug)]
pub struct Session {
    fonts: &'static fantasymapcraft_derive::Fonts,
    look: Option<Arc<Look>>,
    packs: Vec<Arc<Pack>>,
    /// The packs loaded before that somebody may still hold ([`Session::set_packs`]), counted while they do.
    packs_before: Vec<Weak<Pack>>,
    /// See [`Session::set_not_offered`].
    not_offered: Arc<NotOffered>,
    nonce: [u8; 16],
    committed: Option<Map>,
    committed_view: ViewId,
    /// The view the last commit made ([`Session::committed_revision`]).
    committed_revision: ViewId,
    bk: Bookkeeping,
    pending: schedule::PendingQueue,
    next_tx: u64,
    next_view: u64,
    /// The last `CommandId` issued (with a recovery folder, the journal's last recovered or
    /// committed `Seq`); 0 before the first.
    last_command: u64,
    /// The file opened by `from_bundle` already holds this command; never recovery metadata.
    opened_saved: Option<u64>,
    /// The BLAKE3 hash of that file.
    opened_digest: Option<[u8; 32]>,
    writers: Writers,
    ledger: Ledger,
    /// Settled transactions with the reason of each failure, at most [`MAX_SETTLED`].
    settled: BTreeMap<TxId, (TxState, Option<ToolError>)>,
    /// Failures from rebases and published results not yet reported by `commit_next`.
    failures: VecDeque<Settled>,
    history: History,
    limits: MemoryLimits,
    /// The last measurement, with the caches as the host last reported them.
    accounts: Accounts,
    /// Whether the last measurement completed; until one has, `accounts` is no basis for a
    /// budget decision.
    measured: bool,
    /// Job snapshots handed out, counted while their holders keep them.
    pins: Vec<Weak<Option<Map>>>,
    /// Working memory reserved for jobs running elsewhere ([`Reservation`]), counted while held.
    reservations: Vec<Weak<Reservation>>,
    /// The current map's size as last encoded and unpacked, used with a growth margin.
    /// With a recovery folder, older save marks keep the newer estimate.
    bundle_size: Option<u64>,
    /// What was last said of the map's dependents that wait for a pack ([`crate::dependents::Waiting`]), as digests of the messages,
    /// at most [`MAX_WAITING_TOLD`]: past that the oldest is forgotten, and said again if it comes again.
    waiting_told: VecDeque<[u8; 32]>,
    /// What a person is told of how the map changed as its file was opened ([`Session::regrouped`]).
    regrouped: Option<Message>,
    /// Memory enforcement notices delivered by the next save, attach or rotation report.
    bundle_notices: Vec<Message>,
    /// The recovery folder's journal, when the map has one ([`durable`]). Not cloned: a clone is
    /// an in-memory session.
    journal: durable::Attached,
    /// A close is under way: admission is stopped (§3.5 close barrier).
    closing: bool,
    /// Committed transactions whose outcomes have not been returned to a caller yet, by command:
    /// what the journal records as possibly unconfirmed until a later write says otherwise.
    undelivered: BTreeMap<u64, TxId>,
    /// How strokes are evaluated ([`crate::stroke`]).
    strokes: Arc<dyn StrokeEvaluator>,
    /// The scheduler's state: the open land stroke's tail, derived looks, the overload ladder and
    /// its trace ([`schedule`]).
    work: schedule::State,
    /// The last export that succeeded, for `export.again`.
    exports: crate::tools::export::Last,
    /// What `map.save` writes map files with ([`Session::with_saving`]), and what it last wrote
    /// to each file, as the file was named.
    saving: Option<crate::tools::save::Saving>,
    written: BTreeMap<String, crate::destination::Known>,
    /// The hashes of the map files whose writes are in doubt ([`Session::writes_in_doubt`]).
    pub(crate) in_doubt_writes: Arc<RwLock<Vec<[u8; 32]>>>,
    /// What the last previews bound, by their tokens' handles ([`Previews`]).
    previews: Previews,
    /// The most bytes one edit's records may take in the journal ([`Session::with_edit_limit`]).
    edit_limit: usize,
    /// What re-arranges itself when an edit changes what it reads ([`crate::dependents`]).
    dependents: Option<Arc<dyn Dependents>>,
    /// The look `map.new` gives a new map ([`crate::looks::NewLook`]).
    new_look: Option<crate::looks::NewLook>,
    /// Which session this is, for a save written elsewhere ([`SaveSnapshot`]): new for every
    /// session made, every clone (an independent history), and again at each attach and recovery
    /// (R5 V3c2).
    identity: Identity,
    /// Who is told which part of its work the session is in ([`Session::watch_phases`]): nobody but
    /// in the canvas budgets program and its tests.
    watch: phases::Watch,
}

/// A session's identity ([`Session`]'s `identity`): a clone gets a new one, so a save of a clone's
/// history is never marked on the session it was cloned from.
#[derive(Debug, PartialEq, Eq)]
struct Identity(u64);

impl Identity {
    fn new() -> Identity {
        Identity(next_identity())
    }
}

impl Clone for Identity {
    fn clone(&self) -> Identity {
        Identity::new()
    }
}

/// The most messages about dependents that wait for a pack a session remembers having said.
const MAX_WAITING_TOLD: usize = 64;

/// The last session identity handed out ([`Session::identity`]): a counter, not a clock or a
/// random number, so nothing derived from it depends on when or where the process runs.
static IDENTITIES: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// A new session identity.
fn next_identity() -> u64 {
    IDENTITIES.fetch_add(1, std::sync::atomic::Ordering::Relaxed).wrapping_add(1)
}

impl Default for Session {
    fn default() -> Self {
        Session::new()
    }
}

/// A look for another kind of map than the one it is given with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LookMismatch {
    pub map: fantasymapcraft_doc::MapKind,
    pub look: fantasymapcraft_pack::Mode,
}

impl fantasymapcraft_base::Explain for LookMismatch {
    fn message(&self) -> Message {
        Message::new("A look for {look} maps cannot draw a {kind} map.")
            .with("look", fantasymapcraft_base::Arg::Literal(self.look.id().to_owned()))
            .with("kind", self.map.english())
    }
}

impl Session {
    /// A session with no map open, an all-zero nonce, no look and no packs.
    pub fn new() -> Session {
        Session {
            fonts: fantasymapcraft_derive::Fonts::none(),
            look: None,
            packs: Vec::new(),
            not_offered: Arc::default(),
            packs_before: Vec::new(),
            nonce: [0; 16],
            committed: None,
            committed_view: ViewId(1),
            committed_revision: ViewId(1),
            bk: Bookkeeping::default(),
            pending: schedule::PendingQueue::default(),
            next_tx: 1,
            next_view: 2,
            last_command: 0,
            opened_saved: None,
            opened_digest: None,
            writers: Writers::default(),
            ledger: Ledger::default(),
            settled: BTreeMap::new(),
            failures: VecDeque::new(),
            history: History::default(),
            limits: MemoryLimits::default(),
            accounts: Accounts::default(),
            measured: false,
            pins: Vec::new(),
            reservations: Vec::new(),
            bundle_size: None,
            waiting_told: VecDeque::new(),
            regrouped: None,
            bundle_notices: Vec::new(),
            journal: durable::Attached::default(),
            closing: false,
            undelivered: BTreeMap::new(),
            strokes: Arc::new(BrushEvaluator),
            work: schedule::State::default(),
            exports: crate::tools::export::Last::default(),
            saving: None,
            written: BTreeMap::new(),
            in_doubt_writes: Arc::default(),
            previews: Previews::default(),
            edit_limit: EDIT_LIMIT,
            dependents: None,
            new_look: None,
            identity: Identity::new(),
            watch: phases::Watch::default(),
        }
    }

    /// A session with `map` open, drawn in `look` (resolved from the map's packs by the host);
    /// refused if the look is for another kind of map. Its id allocator starts past every id the
    /// map uses. A map from a file: [`Session::from_bundle`].
    pub fn with_map(map: Map, look: Option<Look>) -> Result<Session, LookMismatch> {
        if let Some(l) = &look
            && l.mode != mode_of(map.kind())
        {
            return Err(LookMismatch { map: map.kind(), look: l.mode });
        }
        let mut s = Session::new();
        s.bk.ids.raise_floor(map.max_id().map_or(0, |id| id.raw()).saturating_add(1));
        s.committed = Some(map);
        s.look = look.map(Arc::new);
        Ok(s)
    }

    /// This session drawing in `look`, used for maps of its mode that name no look of their own.
    pub fn with_look(mut self, look: Look) -> Session {
        self.look = Some(Arc::new(look));
        self
    }

    /// This session with `packs` loaded. One given as an [`Arc`] is shared with whoever has it too, not copied.
    pub fn with_packs(mut self, packs: impl IntoIterator<Item = impl Into<Arc<Pack>>>) -> Session {
        self.packs = packs.into_iter().map(Into::into).collect();
        self
    }

    /// This session with an invocation ledger of at most `capacity` entries (1 to
    /// [`crate::ledger::MAX_ENTRIES`], the default). An empty ledger: set it before any call.
    pub fn with_invocation_capacity(mut self, capacity: usize) -> Session {
        self.ledger = Ledger::with_capacity(capacity);
        self
    }

    /// This session with a nonce that new maps' ids and default seeds derive from: the host draws
    /// it from the operating system's randomness (`platform`), so no two sessions make the same
    /// map id. The all-zero nonce of [`Session::new`] is deterministic, for tests and replays
    /// only: two such sessions make maps with the same id.
    pub fn with_nonce(mut self, nonce: [u8; 16]) -> Session {
        self.nonce = nonce;
        self
    }

    /// This session able to write map files by command (`map.save`), which is refused without it.
    pub fn with_saving(mut self, saving: crate::tools::save::Saving) -> Session {
        self.saving = Some(saving);
        self
    }

    pub(crate) fn saves_with(&self) -> Option<&crate::tools::save::Saving> {
        self.saving.as_ref()
    }

    /// The hashes of the map files this session wrote without the disk confirming it, the newest last: a write that failed may
    /// have put its file in place all the same, and what is there is then this session's own. None from the next save that is
    /// confirmed on: what was saved before and is there again was put there by another program.
    pub fn writes_in_doubt(&self) -> Vec<[u8; 32]> {
        self.in_doubt_writes.read().unwrap_or_else(PoisonError::into_inner).clone()
    }

    /// What `map.save` last wrote to the file it was given as `out`.
    pub(crate) fn written_at(&self, out: &str) -> Option<crate::destination::Known> {
        self.written.get(out).copied()
    }

    /// At most 64 files, any more forgetting them: a file forgotten is written over only when that is asked.
    pub(crate) fn remember_written(&mut self, out: &str, wrote: crate::destination::Known) {
        if self.written.len() >= 64 {
            self.written.clear();
        }
        self.written.insert(out.to_owned(), wrote);
    }

    /// This session with other memory limits ([`MemoryLimits::default`] otherwise); refused when
    /// they are not valid.
    pub fn with_memory_limits(mut self, limits: MemoryLimits) -> Result<Session, ToolError> {
        limits.validate()?;
        self.limits = limits;
        Ok(self)
    }

    /// This session refusing edits whose records would take more than `bytes` bytes in the
    /// journal, at most [`EDIT_LIMIT`] (the default): a host that wants smaller groups, and tests
    /// of the refusal. Strokes and deletions are refused when they are staged, other edits when
    /// they are written; an in-memory session refuses them too, so attaching a folder later
    /// changes nothing. Refused outside `1..=EDIT_LIMIT`.
    pub fn with_edit_limit(mut self, bytes: usize) -> Result<Session, ToolError> {
        if !(1..=EDIT_LIMIT).contains(&bytes) {
            return Err(ToolError::bad_params("the edit limit is outside 1 byte to the journal's group limit"));
        }
        self.edit_limit = bytes;
        Ok(self)
    }

    /// This session evaluating strokes with `evaluator` ([`BrushEvaluator`] otherwise).
    pub fn with_stroke_evaluator(mut self, evaluator: Arc<dyn StrokeEvaluator>) -> Session {
        self.strokes = evaluator;
        self
    }

    /// This session re-arranging `dependents` as edits commit ([`crate::dependents`]): every edit
    /// but an undo or a redo admitted from now on reserves their ids.
    pub fn with_dependents(mut self, dependents: Arc<dyn Dependents>) -> Session {
        self.dependents = Some(dependents);
        self
    }

    /// Sets the session's dependents, as [`Session::with_dependents`] does (a registry assembled
    /// with them sets them on the sessions it admits to).
    pub(crate) fn set_dependents(&mut self, dependents: &Arc<dyn Dependents>) {
        if !self.dependents.as_ref().is_some_and(|d| Arc::ptr_eq(d, dependents)) {
            self.dependents = Some(Arc::clone(dependents));
        }
    }

    /// Sets the look `map.new` gives a new map of each kind ([`crate::looks::NewLook`]; a registry assembled with one
    /// sets it on the sessions it admits to).
    pub(crate) fn set_new_look(&mut self, new_look: crate::looks::NewLook) {
        self.new_look = Some(new_look);
    }

    /// How the session evaluates strokes.
    pub(crate) fn stroke_evaluator(&self) -> Arc<dyn StrokeEvaluator> {
        Arc::clone(&self.strokes)
    }

    /// Installs host-parsed faces, shared with preview and export jobs. No faces are embedded by the engine.
    pub fn with_fonts(mut self, fonts: &'static fantasymapcraft_derive::Fonts) -> Self {
        self.fonts = fonts;
        self
    }

    /// Host-parsed faces shared by this session and its preview and export jobs.
    pub fn fonts(&self) -> Result<&'static fantasymapcraft_derive::Fonts, fantasymapcraft_derive::DeriveError> {
        Ok(self.fonts)
    }

    /// The packs the session has loaded, in order: where commands find symbols, brushes and
    /// papers, and where the display list resolves placed symbols.
    pub fn packs(&self) -> &[Arc<Pack>] {
        &self.packs
    }

    /// The packs the newest view's map pins, exactly (`derive::pinned_packs`); none without a map.
    pub(crate) fn pinned_packs(&self) -> Vec<fantasymapcraft_pack::PackKey> {
        self.view().0.map(fantasymapcraft_derive::pinned_packs).unwrap_or_default()
    }

    /// What the scheduler's looks and tails resolve their brushes from now: the loaded packs and
    /// the newest view's pins, as one digest.
    pub(crate) fn brush_inputs(&self) -> schedule::BrushInputs {
        schedule::BrushInputs::of(&self.packs, &self.pinned_packs())
    }

    /// The styles the scheduler's looks are drawn in now: the map's look's.
    pub(crate) fn style_inputs(&self) -> schedule::StyleInputs {
        schedule::StyleInputs::of(self.look())
    }

    /// The recipe `brush` names for the newest view's map: `pack::resolve_brush` over the loaded
    /// packs, the map's pinned packs first (CO2 plan §2.1); refused with why.
    pub fn brush_recipe(&self, brush: &fantasymapcraft_brush_model::BrushRef) -> Result<&fantasymapcraft_brush_model::Recipe, ToolError> {
        crate::stroke::recipe(&self.packs, &self.pinned_packs(), brush)
    }

    /// The id pending transaction `tx` reported as `name` in its result so far.
    pub(crate) fn reported(&self, tx: TxId, name: &str) -> Option<ObjectId> {
        let p = self.pending.iter().find(|p| p.input.tx == tx)?;
        p.result.reported.iter().find(|(n, _)| *n == name).map(|(_, id)| *id)
    }

    /// What to tell of how the map changed as its file was opened: some groups' layers lay apart in a draft of the format, and drawn
    /// ones changed places with others when they were put together. The host says it once.
    pub fn regrouped(&self) -> Option<&Message> {
        self.regrouped.as_ref()
    }

    /// The history of committed steps.
    pub fn history(&self) -> &History {
        &self.history
    }

    /// The committed map.
    pub fn map(&self) -> Option<&Map> {
        self.committed.as_ref()
    }

    /// The committed map's view: what is drawn from it is drawn again when this changes, by a commit or by other packs
    /// ([`Session::set_packs`]).
    pub fn committed_view(&self) -> ViewId {
        self.committed_view
    }

    /// The committed map's revision: the view its last commit made, whatever packs came or went since. Two of one session are
    /// equal only of the same content, so what a file holds is known by it.
    pub fn committed_revision(&self) -> ViewId {
        self.committed_revision
    }

    /// The newest view: the committed map with every pending transaction applied, and its id.
    pub fn view(&self) -> (Option<&Map>, ViewId) {
        match self.pending.back() {
            Some(p) => (p.result.map.as_ref(), p.result.view),
            None => (self.committed.as_ref(), self.committed_view),
        }
    }

    /// The newest view as it is drawn: [`Session::view`] without the open strokes, which stage
    /// nothing until they are sealed, so a pen put down changes no picture and a canvas keeps
    /// what it drew of the view beneath (UT3: every tile was drawn again at pen-down); and up to
    /// the first sealed edit still waiting for its stored result, whose placeholder draws nothing
    /// new (at most an empty new object), so a canvas keeps what it drew until the result comes
    /// back from the scheduler (#328 PR 3a: drawn, the placeholder's view delayed the result's by
    /// a whole build). An edit ready above a waiting one is drawn once the one below is in (fix
    /// round 1, Ember 3: drawn before, its view was built on the placeholder and again after).
    /// It moves forward as results come in; only an edit staged again, waiting again, takes it
    /// back, as it did before.
    pub fn drawn_view(&self) -> (Option<&Map>, ViewId) {
        let ready = self.pending.iter().take_while(|p| p.result.awaiting.is_none());
        match ready.filter(|p| p.state != TxState::Open).last() {
            Some(p) => (p.result.map.as_ref(), p.result.view),
            None => (self.committed.as_ref(), self.committed_view),
        }
    }

    /// Whether the map of [`Session::drawn_view`] has transaction `tx` in it.
    pub fn drawn_has(&self, tx: TxId) -> bool {
        let mut ready = self.pending.iter().take_while(|p| p.result.awaiting.is_none());
        ready.any(|p| p.input.tx == tx && p.state != TxState::Open) || self.state(tx) == Some(TxState::Committed)
    }

    /// The look the newest view is drawn in: the one its map names, or the host's
    /// ([`Session::with_look`]) for a map that names none ([`crate::looks::drawn`]).
    pub fn look(&self) -> Option<&Look> {
        self.look_for(self.view().0)
    }

    /// [`Session::look`] for `map`, another of this session's views.
    pub fn look_for(&self, map: Option<&Map>) -> Option<&Look> {
        crate::looks::drawn(map, &self.packs, self.look.as_deref())
    }

    /// The pending transactions, in admission order.
    pub fn pending(&self) -> impl Iterator<Item = (TxId, TxState)> + '_ {
        self.pending.iter().map(|p| (p.input.tx, p.state))
    }

    /// Where transaction `tx` is; `None` if it was never admitted or settled too long ago.
    pub fn state(&self, tx: TxId) -> Option<TxState> {
        self.pending.iter().find(|p| p.input.tx == tx).map(|p| p.state).or_else(|| self.settled.get(&tx).map(|s| s.0))
    }

    /// Why transaction `tx` failed, named or not; `None` if it did not fail or settled too long
    /// ago ([`MAX_SETTLED`]).
    pub fn failure(&self, tx: TxId) -> Option<&ToolError> {
        self.settled.get(&tx).and_then(|s| s.1.as_ref())
    }

    /// What became of an invocation (§3.2 `invocation.status`).
    pub fn invocation_status(&self, id: &InvocationId) -> InvocationStatus {
        match self.ledger.status(id) {
            InvocationStatus::Unknown => self.journal_status(id),
            status => status,
        }
    }

    /// A [`Tx`] over the newest view, for a query.
    pub(crate) fn query_tx<'a>(&'a self, spec: &ToolSpec, cancel: &'a CancelToken, progress: &'a dyn Progress) -> Tx<'a> {
        let (map, view) = self.view();
        Tx {
            history: Some(&self.history),
            tool: spec.id,
            status: spec.status,
            map: map.cloned(),
            view,
            fonts: self.fonts,
            look: self.look.as_deref(),
            packs: &self.packs,
            not_offered: &self.not_offered,
            cancel,
            progress,
            edit: None,
            job: None,
            strokes: None,
            edit_limit: self.edit_limit,
            ladders: None,
            deep: None,
            deep_progress: None,
            watch: None,
            new_look: None,
            room: None,
        }
    }

    fn fresh_view(&mut self) -> Result<ViewId, ToolError> {
        let v = self.next_view;
        self.next_view = v.checked_add(1).ok_or(ToolError::internal("The session has used every view id."))?;
        Ok(ViewId(v))
    }

    fn base_of(&self, i: usize) -> (Option<Map>, ViewId) {
        match i.checked_sub(1).and_then(|j| self.pending.get(j)) {
            Some(p) => (p.result.map.clone(), p.result.view),
            None => (self.committed.clone(), self.committed_view),
        }
    }

    fn remember(&mut self, tx: TxId, state: TxState, error: Option<ToolError>) {
        self.settled.insert(tx, (state, error));
        while self.settled.len() > MAX_SETTLED {
            self.settled.pop_first();
        }
    }

    /// Records that pending transaction `p` failed, with its reason, and queues the failure for
    /// [`Session::commit_next`] and [`Session::settle`] to report. Never dropped: admission keeps
    /// unreported failures plus pending transactions within [`MAX_UNREPORTED`], and each failure
    /// takes the place of a pending transaction.
    fn fail(&mut self, p: &Pending, error: ToolError) {
        self.measured = false;
        if let Some(k) = &p.invocation {
            self.ledger.failed(k, &error);
        }
        self.remember(p.input.tx, TxState::Failed, Some(error.clone()));
        self.input_ended(p.input.tx, Some(&error));
        self.failures.push_back(Settled::Failed { tx: p.input.tx, error });
    }

    /// Admits an edit: a `TxId`, its ids, and its stored result against the newest view. Refused
    /// (and recorded as failed) when the edit does not apply.
    pub(crate) fn admit(
        &mut self,
        spec: &ToolSpec,
        params: Value,
        history: Option<Move>,
        stroke: Option<Box<StrokeJob>>,
        request: Request<'_>,
    ) -> Result<Admitted, ToolError> {
        let Request { authority, invocation, cancel, progress } = request;
        self.check_writable()?;
        if self.failures.len().saturating_add(self.pending.len()) >= MAX_UNREPORTED {
            return Err(ToolError::Unreported { max: u32::try_from(MAX_UNREPORTED).unwrap_or(u32::MAX) });
        }
        if self.pending.len() >= MAX_PENDING {
            return Err(ToolError::Busy { max: u32::try_from(MAX_PENDING).unwrap_or(u32::MAX) });
        }
        // A stroke to be sealed: a pen put down, or a whole request (a restored one is sealed already).
        if stroke.as_ref().map_or(spec.id == crate::tools::brush::STROKE, |job| job.is_open()) {
            self.check_seal_room()?;
        }
        if invocation.is_some() {
            self.ledger.check_room()?;
        }
        let tx = TxId::new(self.next_tx).ok_or(ToolError::internal("The session has used every transaction id."))?;
        self.next_tx = self.next_tx.checked_add(1).ok_or(ToolError::internal("The session has used every transaction id."))?;
        let (base, base_view) = self.base_of(self.pending.len());
        let deps = (spec.deps)(&params, base.as_ref());
        let view = self.fresh_view()?;
        let result = (|| {
            // A previewed stroke: its token resolved to what its preview bound, and replaced by its seed.
            let mut params = params;
            let preview = if spec.id == crate::tools::brush::STROKE { self.previews.resolve(&self.nonce, &mut params)? } else { None };
            let reserved = match deps.ids {
                0 => None,
                n => {
                    let r = self.bk.ids.allocate_range(u64::from(n)).map_err(|e| ToolError::from_explain(&e))?;
                    Some((r.first.raw(), r.end()))
                }
            };
            // An edit that may make dependents re-arrange reserves a fixed block after its own
            // ids, so it holds whatever the edit is rebased on: every edit but an undo or a redo
            // that takes ids, writes an object or the whole map, or is a stroke. One that writes
            // only layers' visibility, locks, names, order or empty nodes, the paper, the settings
            // or the title moves nothing a dependent reads, and takes none (so a stroke's preview,
            // which binds the ids it shows, survives it).
            let moves = stroke.is_some() || deps.ids > 0 || deps.writes.is_whole_map() || deps.writes.iter().any(|k| matches!(k, Key::Object(_)));
            let dependent_ids = match (&self.dependents, &history, moves) {
                (Some(_), None, true) => {
                    let r = self.bk.ids.allocate_range(crate::dependents::DEPENDENT_IDS).map_err(|e| ToolError::from_explain(&e))?;
                    Some((r.first.raw(), r.end()))
                }
                _ => None,
            };
            let input = Input {
                tx,
                spec: *spec,
                params,
                authority: authority.clone(),
                reserved,
                dependent_ids,
                history,
                stroke,
                preview,
                deep: None,
                deep_progress: None,
            };
            let env = Env {
                fonts: self.fonts,
                look: self.look.as_deref(),
                packs: &self.packs,
                not_offered: &self.not_offered,
                nonce: self.nonce,
                strokes: &*self.strokes,
                edit_limit: self.edit_limit,
                ladders: &self.work.ladders,
                dependents: self.dependents.as_deref(),
                new_look: self.new_look,
                watch: self.phase_watch(),
            };
            let staged = run_edit(&env, &input, At { base: base.as_ref(), base_view, view, cancel, progress }, &mut self.bk.generations)?;
            Ok((input, staged))
        })();
        match result {
            Ok((mut input, staged)) => {
                // A deep edit keeps the progress its admission made, whatever stages it again.
                input.deep_progress = staged.awaiting.as_ref().and_then(|w| w.progress()).cloned();
                if let Some(k) = &invocation {
                    self.ledger.pending(k, tx);
                }
                self.measured = false;
                // A stroke is open until it is sealed; every other edit is sealed on arrival.
                let state = if input.stroke.as_ref().is_some_and(|j| j.is_open()) { TxState::Open } else { TxState::Sealed };
                let value = outcome_value(&staged, tx, None, state, false);
                self.pending.push_back(Pending {
                    input,
                    revision: 0,
                    invocation,
                    reads: deps.reads,
                    state,
                    base: base_view,
                    result: staged,
                    prepared: None,
                    step: None,
                });
                self.journal_request(tx);
                Ok(Admitted { tx, view, value })
            }
            Err(e) => {
                // The caller gets this refusal itself; it is not queued for `settle`.
                if let Some(k) = &invocation {
                    self.ledger.failed(k, &e);
                }
                self.remember(tx, TxState::Failed, Some(e.clone()));
                Err(e)
            }
        }
    }

    /// Withdraws pending transaction `tx` (§3.3: undo of a sealed transaction): `Cancelled`, its
    /// view removed, the later ones rebased. Refused unless it is `Open` or `Sealed`.
    pub fn withdraw(&mut self, tx: TxId) -> Result<(), ToolError> {
        let i = self
            .pending
            .iter()
            .position(|p| p.input.tx == tx && matches!(p.state, TxState::Open | TxState::Sealed))
            .ok_or(ToolError::NotPending { tx: tx.get() })?;
        let p = self.pending.remove(i).ok_or(ToolError::NotPending { tx: tx.get() })?;
        // A deep edit's replay still running stops at its next step (P1b-T3).
        if let Some(progress) = p.result.awaiting.as_ref().and_then(|w| w.progress()) {
            progress.cancel();
        }
        self.measured = false;
        self.withdrawn_tail(tx);
        self.remember(tx, TxState::Cancelled, None);
        self.input_ended(tx, None);
        if let Some(k) = &p.invocation {
            self.ledger.cancelled(k, tx);
        }
        self.rebase_from(i, p.result.writes, None);
        self.sweep_finals();
        Ok(())
    }

    /// Computes pending transaction `tx`'s result again against its current base, tagged; a
    /// worker's job in a threaded engine. `None` if `tx` is not pending.
    pub fn compute(&mut self, tx: TxId) -> Option<Computed> {
        let i = self.pending.iter().position(|p| p.input.tx == tx)?;
        let (base, base_view) = self.base_of(i);
        let view = self.fresh_view().ok()?;
        let p = self.pending.get(i)?;
        let env = Env {
            fonts: self.fonts,
            look: self.look.as_deref(),
            packs: &self.packs,
            not_offered: &self.not_offered,
            nonce: self.nonce,
            strokes: &*self.strokes,
            edit_limit: self.edit_limit,
            ladders: &self.work.ladders,
            dependents: self.dependents.as_deref(),
            new_look: self.new_look,
            watch: self.phase_watch(),
        };
        let cancel = CancelToken::new();
        let at = At { base: base.as_ref(), base_view, view, cancel: &cancel, progress: &NoProgress };
        let result = run_edit(&env, &p.input, at, &mut self.bk.generations);
        Some(Computed { tag: Tag { tx, input: p.revision, base: base_view }, result })
    }

    /// Applies a computed result if its tag is current; drops it, applying nothing, if its
    /// transaction is no longer pending or its base view or input moved on.
    pub fn publish(&mut self, computed: Computed) -> Publication {
        let Some(i) = self.pending.iter().position(|p| p.input.tx == computed.tag.tx) else { return Publication::Dropped };
        let current = self.pending.get(i).is_some_and(|p| p.base == computed.tag.base && p.revision == computed.tag.input);
        if !current {
            return Publication::Dropped;
        }
        self.measured = false;
        match computed.result {
            Ok(staged) => {
                let mut changed = Keys::NONE;
                if let Some(p) = self.pending.get_mut(i) {
                    if p.result.patches != staged.patches {
                        changed.extend(&p.result.writes);
                        changed.extend(&staged.writes);
                    }
                    p.result = staged;
                }
                self.rebase_from(i + 1, changed, None);
            }
            Err(e) => {
                if let Some(p) = self.pending.remove(i) {
                    self.fail(&p, e);
                    self.rebase_from(i, p.result.writes, None);
                }
            }
        }
        Publication::Applied
    }

    /// Rebases the pending transactions from index `start` on, after the views beneath them
    /// changed: `changed` is what changed (by key), `remap` the re-keying of a commit.
    fn rebase_from(&mut self, start: usize, changed: Keys, remap: Option<&Remap>) {
        self.in_phase(Phase::Rebase, |s| s.rebase_cascade(start, changed, remap));
    }

    fn rebase_cascade(&mut self, start: usize, mut changed: Keys, remap: Option<&Remap>) {
        self.measured = false;
        let mut i = start;
        while i < self.pending.len() {
            let (base, base_view) = self.base_of(i);
            if self.pending.get(i).is_none_or(|p| p.base == base_view) {
                break;
            }
            let view = self.fresh_view();
            let Some(p) = self.pending.get(i) else { break };
            let env = Env {
                fonts: self.fonts,
                look: self.look.as_deref(),
                packs: &self.packs,
                not_offered: &self.not_offered,
                nonce: self.nonce,
                strokes: &*self.strokes,
                edit_limit: self.edit_limit,
                ladders: &self.work.ladders,
                dependents: self.dependents.as_deref(),
                new_look: self.new_look,
                watch: self.phase_watch(),
            };
            let result = view.and_then(|view| {
                let kept = if reads_changed(p, &changed) {
                    None
                } else {
                    reapply(&p.input, &p.result, remap, base.as_ref(), &mut self.bk.generations, view, env.watch.as_ref()).ok()
                };
                match kept {
                    Some(s) => Ok(s),
                    None => {
                        let cancel = CancelToken::new();
                        let at = At { base: base.as_ref(), base_view, view, cancel: &cancel, progress: &NoProgress };
                        run_edit(&env, &p.input, at, &mut self.bk.generations)
                    }
                }
            });
            match result {
                Ok(staged) => {
                    if let Some(p) = self.pending.get_mut(i) {
                        if p.result.patches != staged.patches {
                            changed.extend(&p.result.writes);
                            changed.extend(&staged.writes);
                        }
                        p.base = base_view;
                        p.result = staged;
                    }
                    // Its final over the object as it now stands beneath it (#328 PR 3b1, S7).
                    if let Some(tx) = self.pending.get(i).filter(|p| p.state == TxState::Sealed).map(|p| p.input.tx) {
                        self.rebase_final(tx, base.as_ref(), remap);
                    }
                    i += 1;
                }
                Err(e) => {
                    if let Some(p) = self.pending.remove(i) {
                        changed.extend(&p.result.writes);
                        self.fail(&p, e);
                    }
                }
            }
        }
    }
}
