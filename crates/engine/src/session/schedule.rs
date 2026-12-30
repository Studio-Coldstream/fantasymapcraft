//! The bounded scheduler (P1-8; CONCEPT §2.8, §2.11; HP-11, HP-13 §5): the work that runs off the
//! session's own bookkeeping, on the host's workers (`base::Parallel`), and how its results come
//! back.
//!
//! **One call, [`Session::work`].** The host calls it as often as it likes (a frame loop, a
//! background thread holding the session between frames). Each call picks at most
//! [`WorkBudget::max_jobs`] jobs, **in order of priority**:
//!
//! 1. [`Class::Open`]: the open land stroke's worker tail (`brush::region::tail::TailWorker`), for
//!    the newest revision fed so far (older ones are skipped: latest wins). The worker moves
//!    through the job and back, never copied, and the chain is shared; the outline beneath the
//!    stroke is checked before anything else, so a change there makes the newest revision due again
//!    even with no new sample;
//! 2. [`Class::Sealed`]: sealed strokes waiting for their stored result, **in admission order**; a
//!    stroke whose target an earlier waiting stroke paints waits for that one, so every result is
//!    computed on the outline it will be committed on;
//! 3. [`Class::Derived`]: what is drawn from the newest view's painted objects, in id order: a
//!    land object's rough edge and its water line with its coast treatment, when its style has
//!    them (one consequence set per outline revision), a mark group's dry ink composed in stack
//!    order ([`ObjectLook`]).
//!
//! It runs them with `base::parallel::map`, which returns the results in job order, and
//! publishes them **in that order** (the canonical merge), so one worker and many give the same
//! session, look for look and bit for bit: every job is a pure function of what it was given.
//! **Concurrency is bounded** (architecture §3.6): with [`Session::with_workers`] (the host gives
//! its core count) at most that many jobs run at once, however many threads the host's
//! `Parallel` would start; each of that many slots takes the next job in order until none is left.
//! Stale work is dropped before it runs: every call picks its jobs afresh from the session as it
//! stands, so nothing queued outlives its tag (a withdrawn or rebased stroke's old input, an open
//! tail's older revisions, a look of an older revision is never picked).
//!
//! **Tags: per object and revision** (HP-13 seam F4). A result names what it read and is dropped
//! at publication, never applied, when that moved on: a stroke's stored result its transaction,
//! its input's revision and the target object as it read it (the revision, or failing that the
//! content: a rebase that applied the same patches again keeps it); a derived look the object's
//! revision; a tail result its transaction, its revision and the outline beneath the stroke, checked
//! against that outline as it stands both when it is published and when it is shown
//! ([`Session::open_tail`] drops the results held when it changed). A later revision of the same
//! object always wins. [`Session::look_of`] gives the last look derived, which may be of an
//! earlier revision while the current one waits to be derived; [`Session::look_state`] says
//! which.
//!
//! **Incremental and fresh agree.** A land look's edge is derived from the previous look's
//! validation cache, its cell factors redone only where the stored outline's edges (with their
//! owner spans) differ between the two revisions, and equals deriving afresh, bit for bit
//! (`brush`'s invariant 13). The difference is taken between outlines, not from a log of edits, so
//! it holds after an undo or a redo too. The water line is not incremental: `ConsequenceSet::next`
//! keeps the previous line when the edge did not change and derives it whole when it did, and so
//! is the coast treatment (`region::ConsequenceSet::next_or_line`: derived whole, its unchanged
//! areas shared with the set before).
//!
//! **Coast treatments** (R5 CO1b part B2, HP-02, D187), only in a session that asks for them
//! ([`Session::with_coast_treatments`]; off by default, so a look's water set is its water line
//! alone, no room is reserved for a treatment and nothing is said: no host draws a look's treatment
//! yet, and part B2's canvas run turns it on in the editor with drawing it). A land look whose layer's style has a
//! coast table (pack format 2) and a water line gets the treatment in its water set
//! ([`ConsequenceSet::coast`]): `derive::coast_treatment` of the table and the map's seed, at the
//! scheduler's level of detail, derived with the water line (whole, metered: below). Its lines
//! are kept without the regions they were drawn along (`TreatedLine::spine`, empty: nothing that
//! reads a look draws them), so a look holds what is drawn. When the treatment is refused (its
//! meter's room spent, an operation past its byte cap, its own budget, its checks), the look
//! keeps its edge and its water line, the set has no treatment, and [`ObjectLook::coast_left_out`]
//! says why, as a translatable message. It is tried again when the object changes; one left out
//! past its room only when the room it would be given is larger or the room it asks for smaller
//! (`State::coast_past_room`), so a coast too large for the room does not pay for the attempt
//! stroke after stroke, and its water line goes on from the previous set. A look whose edge did
//! not change keeps its water set, treatment and all, and is reserved no room for one. A coast
//! table beside no water line is not drawn here (a set is a water line's), and the look says so.
//! No host reads [`ObjectLook::coast_left_out`] yet: the editor does not draw looks' treatments
//! (part B2's canvas run will, and say it); the CLI and MCP do not run the scheduler, and their
//! exports draw the treatment through `derive`, which says in its own notices when it cannot.
//!
//! **A refused water line** (#609) leaves the look its rough edge: a large coast (or one at the
//! edge of the map's limits) passes the water line's limits before the edge's. The look has no
//! water set, so no coast treatment either, [`ObjectLook::water_left_out`] says why, as a
//! translatable message, and [`Session::look_state`] says [`LookState::WithoutWaterLine`]. The edge
//! is what the next stroke's worker and final are handed, and what the next look is derived from;
//! the line is tried again when the look is next derived, on another edge or in another line style
//! (a change of the session's look alone derives nothing again), and not on the same edge in the
//! same style. A look held back by the ladder says nothing of a line refused on the edge before: it
//! is [`ObjectLook::simplified`], and the line is tried on its edge once the ladder is down. A
//! refused edge still refuses the whole look ([`Drawing::Refused`]). No host reads
//! `water_left_out` yet, as none draws a look's water line: the canvas and the exports draw
//! `derive`'s list, which works the water line out itself and says in its own notices when it
//! could not be drawn.
//!
//! **The overload ladder** (CONCEPT §2.11). The backlog is the jobs still waiting after a call.
//! Above [`WorkBudget::backlog`] the ladder rises one step per call, at or below half of it it
//! falls one step: (1) [`Overload::Consequences`], water lines and coast treatments update only
//! every fourth call; (2)
//! [`Overload::Deposits`], mark groups dry as their plain bodies composed in stack order (erasers
//! too), without their texture; (3)
//! [`Overload::Bodies`], while a stroke is open land is drawn smooth too. Every look drawn so is
//! marked `simplified`, the session says "simplified" ([`Overload::notice`]), and once the ladder
//! is back to [`Overload::Normal`] each is derived again in full. Input is never dropped, and the
//! commit still waits for the stored outline: only derived looks are simplified.
//!
//! **Memory** ([`crate::Accounts::derived`], in `held`, so the host's cache allowance and job
//! admission leave room for it). What is enforced, and what is an estimate:
//!
//! - **Charged** (see [`hold`]): the looks, the open tail and the pending strokes' inputs and
//!   stored results; what each owns alone by capacity, and the shared objects and regions it keeps
//!   alive, which the ledger's walk counts once with the maps and history. An edge's state and
//!   validation cache are shared allocations, counted once by address. The tail worker is charged
//!   what it holds alone, measured (`TailWorker::retained_bytes`, #74: its preview's cell index,
//!   sealed blocks and styles), and the edge it keeps for its next derivation by address with the
//!   outline it pins (P1b-O4c-c); so is the cell index kept from the last land stroke for the same
//!   object's next one (P1b-O4b). When the room is short the kept index goes first, then the tail's
//!   edge (when that frees anything: never while its worker is out in a job), then looks.
//! - **The committed edge handed over** (P1b-O4c-c): a land stroke's worker is made with the edge
//!   of its object's look, when the look is of the object beneath the stroke at the level of
//!   detail drawn, so its first result is derived from it, locally, instead of through the whole
//!   outline; the result is the same, bit for bit. It shares the look's allocations.
//! - **The room**: [`crate::MemoryLimits::derived_cap`], and no more than the budget leaves
//!   beside the other accounts (caches aside).
//! - **Admission**: a job runs only once its reservation fits the room beside everything
//!   charged and the reservations already admitted, evicting looks if need be (oldest derived
//!   first, in an ordered queue). A look's own previous look, the input of an incremental
//!   derivation, is spared by that eviction; when the room fits only without it, or when
//!   mandatory memory plus the incremental reservation exceeds the room while a fresh derivation
//!   fits, it is given up and the look derived afresh, never left waiting or evicted needlessly
//!   (#473, #484); as that happens inside the call that publishes the fresh look, no reader sees
//!   the object without one. A land look beside its previous one at the level of detail drawn is
//!   reserved by the samples a local derivation reads around the change (`hold::look_local`: the
//!   rings the change rewrote, the stretch near it, the rings' bookkeeping, what the new look holds
//!   that the old one does not) when that is less than the whole reservation (twice the previous
//!   look, or the estimate from the object); its edge is then derived locally, reading no more
//!   samples than reserved, or not at all, and a look that cannot be local comes back unmade and
//!   the object's next looks are admitted whole, without the local attempt, whatever their
//!   revision (#485). A look whose water line the call derives takes the whole room: the water
//!   line's working memory is not bounded by any reservation yet (#508). A look whose coast
//!   treatment the call derives (always beside its water line) is reserved, beside the look's room
//!   without the previous look's treatment (which it replaces), the room `hold::treatment`
//!   estimates for it: on the incremental route when that fits, else afresh, the previous look
//!   given up, when that fits, else what is left beside a fresh derivation's room on either
//!   route. Its meter may keep that room's worth of steps charged (`hold::TREATMENT_STEP_BYTES` a
//!   step) and each `geom` operation of it is capped at that room; see `hold::treatment` for what
//!   that bounds and what it does not. Everything charged
//!   is one union in which each shared allocation's owners are counted, so evicting a look takes
//!   away only what no other owner (the open tail, a pending stroke) still holds; what cannot be
//!   evicted is counted from those mandatory structures themselves. Reservations are generous
//!   estimates from the geometry the job reads (the committed outline's length, the chain with
//!   its provisional tail and radii, the knots at the brush's full size, the previous result),
//!   not proofs: after a call, looks are evicted until everything charged fits.
//! - **The open tail degrades, never refused**: its worker is charged what it holds, measured
//!   after each result, and a computation is admitted with room for it to grow (its reservation
//!   less what it holds) and for its result; this is checked every call, also when no revision is
//!   due.
//!   When the worker and its results (and a due result) do not fit even with every look evicted,
//!   the tail pauses: worker and results released, the stroke drawn by its plain edge, the ladder
//!   at its last step with its "simplified" notice; it resumes from the newest revision fed when
//!   room returns. Its chain stays charged (the stroke's own input, bounded by one stroke's
//!   limits).
//! - **Sealed strokes come first**: they are admitted before the open stroke's preview, which
//!   yields to them: when a stored result fits only without the preview's worker and results, the
//!   preview pauses (plain edge, "simplified") and resumes into what is left after it. A stored
//!   result that still does not fit stays pending (and the ones behind it), with the ladder at
//!   its last step, until room returns. A commit that
//!   needs it ([`Session::commit_next`], [`Session::settle`]) computes it on the calling thread:
//!   one stroke at a time, within its own budgets (body, boolean, edge), not within the room.
//!   With writes apart nothing computes it there: [`Session::take_front_result`] hands the oldest
//!   one to the bulk lane instead ([`front`]).
//! - **Eviction is visible** ([`Session::look_state`]: [`LookState::Evicted`]). An evicted look is
//!   derived again when its object changes, or when the host shows it
//!   ([`Session::request_looks`]), the free room has grown past what was left when it was evicted
//!   (or the demand changed), and its reservation fits the free room without evicting another
//!   look; never eagerly, and an oversized result cannot cycle.
//! - The open tail holds at most two results (the shown one and the newest), however often it is
//!   fed without a display.
//!
//! **The warm look** ([`warm`], #592; only with wet tails on): the look of the land the last stroke
//! painted is asked for as that stroke commits, and [`Session::take_warm_look`] takes that one job
//! on the bulk lane, also while the pen is down.
//!
//! **Trace counters** ([`WorkTrace`]) count calls, jobs by class, publications, stale drops,
//! failures, evictions, paused tails, the simplified calls, and the looks admitted for a local
//! derivation and those that could not be local.

use std::collections::{BTreeMap, BTreeSet};
use std::num::NonZeroUsize;
use std::sync::{Arc, PoisonError, RwLock};

use fantasymapcraft_base::{Explain, Message, Mu, ObjectId, Seed, TxId};
use fantasymapcraft_brush::ChainVertex;
use fantasymapcraft_brush_model::outline::OutlineCells;
use fantasymapcraft_brush_model::{BrushRef, Mode, Overrides, Recipe};
use fantasymapcraft_doc::{Generation, Object};
use fantasymapcraft_geom::MultiPolygon;
use fantasymapcraft_marks::InkPath;
use fantasymapcraft_pack::{Pack, PackKey};
use fantasymapcraft_region::tail::{TailResult, TailWorker};
use fantasymapcraft_region::{Checkpoints, ConsequenceSet, SetStyle};
use fantasymapcraft_region::{Detailed, Lod, WaterLine};

use super::Session;

mod derived;
mod evict;
mod finals;
mod front;
pub(super) use evict::PendingQueue;
mod hold;
mod ladder;
mod lanes;
mod pick;
mod pins;
mod warm;
mod work;

pub(crate) use finals::FinalFeed;
pub use finals::{FinalRefused, FinalState, FinalUnmade, LookAtTake, UnmadeRecord, UnmadeWhy};
pub use lanes::{BatchToken, FOREIGN_BATCH, LOOK_LOST, LOST_LIMIT, Lane, LaneCounts, NO_SUCH_BATCH, WORK_LOST, WORK_OUT, WorkBatch, WorkDone, jobs_run_here};
pub use pins::PinsView;

use crate::error::ToolError;
use crate::stroke::{Evaluation, StrokeEvaluator, Waiting};
pub(crate) use hold::WithIndex;
use hold::{Held, Holding};

/// What a deep edit `edit`'s replay is reserved before it runs (P1b-T3; see `hold::deep`), the
/// most it may hold as it goes; `checkpoints` are the object's as the replay is given them, and
/// `recipes` the brushes of the session's packs.
pub(crate) fn deep_reservation<'r>(
    before: &Object,
    job: &crate::stroke::deep::DeepJob,
    checkpoints: &fantasymapcraft_region::Checkpoints,
    recipes: &dyn Fn(&fantasymapcraft_brush_model::BrushRef) -> Option<&'r fantasymapcraft_brush_model::Recipe>,
    min_feature: fantasymapcraft_base::Mu,
    limits: &fantasymapcraft_base::Limits,
) -> hold::DeepReservation {
    match job {
        crate::stroke::deep::DeepJob::Entry { index, edit } => hold::deep(before, *index, edit, checkpoints, recipes, min_feature, limits),
        crate::stroke::deep::DeepJob::Settle { len } => hold::settle(before, *len, checkpoints, recipes, min_feature, limits),
    }
}

/// A stack's own buffers (its entries and their knots and polygons): what a copy of its entries
/// allocates (`hold::painted_own`).
pub(crate) fn stack_own_bytes(p: &fantasymapcraft_brush_model::Painted) -> u64 {
    hold::painted_own(p)
}

/// What a copy of `entries` allocates (`hold::entries_own`).
pub(crate) fn entries_own_bytes(entries: &[fantasymapcraft_brush_model::Entry]) -> u64 {
    hold::entries_own(entries)
}

/// The most jobs one call may run.
pub const MAX_JOBS_PER_CALL: usize = 256;
/// How often water lines and coast treatments update while the ladder is at
/// [`Overload::Consequences`] or above: every this many calls.
pub const SLOW_CONSEQUENCE_CALLS: u64 = 4;
/// What the session says while its drawing is simplified.
pub const SIMPLIFIED: &str = "Drawing is simplified while it catches up with painting: {what}.";

/// What one call may do (see the [module](self) docs).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WorkBudget {
    /// Jobs per call: 1 to [`MAX_JOBS_PER_CALL`].
    pub max_jobs: usize,
    /// The backlog above which the overload ladder rises.
    pub backlog: usize,
}

impl Default for WorkBudget {
    fn default() -> Self {
        WorkBudget { max_jobs: 8, backlog: 32 }
    }
}

/// The three kinds of work, in order of priority.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Class {
    Open,
    Sealed,
    Derived,
}

/// How far the overload ladder has risen (see the [module](self) docs).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Overload {
    #[default]
    Normal,
    /// Water lines and coast treatments update less often.
    Consequences,
    /// And mark groups dry as their bodies.
    Deposits,
    /// And land is drawn smooth while a stroke is open.
    Bodies,
}

impl Overload {
    /// Whether drawing is simplified at this step.
    pub fn is_simplified(self) -> bool {
        self != Overload::Normal
    }

    /// What the session says at this step (AGENTS.md rule 15); `None` at [`Overload::Normal`].
    pub fn notice(self) -> Option<Message> {
        let what = match self {
            Overload::Normal => return None,
            Overload::Consequences => "water lines and coast treatments update less often",
            Overload::Deposits => "water lines and coast treatments update less often and marks show without their texture",
            Overload::Bodies => "water lines and coast treatments update less often, marks show without their texture and land is smooth until the pen lifts",
        };
        Some(Message::new(SIMPLIFIED).with("what", fantasymapcraft_base::Arg::Text(what.to_owned())))
    }

    fn up(self) -> Overload {
        match self {
            Overload::Normal => Overload::Consequences,
            Overload::Consequences => Overload::Deposits,
            Overload::Deposits | Overload::Bodies => Overload::Bodies,
        }
    }

    fn down(self) -> Overload {
        match self {
            Overload::Normal | Overload::Consequences => Overload::Normal,
            Overload::Deposits => Overload::Consequences,
            Overload::Bodies => Overload::Deposits,
        }
    }
}

/// What one call did.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WorkReport {
    /// Jobs run, by class.
    pub ran: [usize; 3],
    /// Results applied.
    pub published: usize,
    /// Results dropped because what they read moved on.
    pub stale: usize,
    /// Results that were refusals: a stroke that failed with its reason, a look that could not be
    /// derived (counted, and tried again only once its object changes).
    pub failed: usize,
    /// Jobs still waiting after the call, at the ladder's step after it.
    pub backlog: usize,
    pub overload: Overload,
    /// Bytes reserved for the jobs this call admitted.
    pub reserved: u64,
    /// What the open land tail's worker is charged after the call (its reservation, grown with
    /// the geometry fed); 0 without one.
    pub open_worker: u64,
}

/// The scheduler's counters since the session began (see the [module](self) docs).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WorkTrace {
    pub calls: u64,
    /// Jobs run, by class.
    pub jobs: [u64; 3],
    pub published: u64,
    pub stale: u64,
    pub failed: u64,
    /// Stored results a commit computed itself because no worker had yet.
    pub inline: u64,
    /// Calls that ended with drawing simplified.
    pub simplified_calls: u64,
    pub peak_backlog: u64,
    /// Looks evicted to keep within the derived allowance ([`crate::MemoryLimits::derived_cap`]).
    pub evicted: u64,
    /// Times an open land tail paused because its mandatory state did not fit the room.
    pub paused: u64,
    /// Land looks admitted for a local derivation beside their previous look, reserved by what
    /// it makes around the change (#485).
    pub local_looks: u64,
    /// Of those, the ones that could not be local: nothing made, admitted again as whole.
    pub not_local: u64,
}

/// What a look's (or a tail's) brushes were resolved from (CO2 plan §2.1): the loaded packs' keys
/// and the packs the map pins, as one digest, independent of load order. A look or tail made
/// under other inputs is made again, and a job made under them is not published.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct BrushInputs([u8; 32]);

impl BrushInputs {
    pub(crate) fn of(packs: &[Arc<Pack>], pinned: &[PackKey]) -> BrushInputs {
        let mut loaded: Vec<PackKey> = packs.iter().map(|p| p.key()).collect();
        loaded.sort();
        loaded.dedup();
        let mut pins = pinned.to_vec();
        pins.sort();
        pins.dedup();
        let mut h = fantasymapcraft_base::blake3::Hasher::new_derive_key(b"fantasymapcraft 2026-12 brush inputs v1");
        for (tag, keys) in [(0u8, &loaded), (1u8, &pins)] {
            h.update(&[tag]);
            h.update(&(keys.len() as u64).to_le_bytes());
            for k in keys {
                h.update(&(k.id.as_str().len() as u64).to_le_bytes());
                h.update(k.id.as_str().as_bytes());
                h.update(&k.version.to_le_bytes());
                h.update(&k.content_hash);
            }
        }
        BrushInputs(h.finalize())
    }
}

/// The styles a look was drawn in, as one digest: a land's water line and coast are held with it,
/// so a map drawn in another look (R4 K2) has its looks made again, each beside the one held.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct StyleInputs([u8; 32]);

impl StyleInputs {
    pub(crate) fn of(look: Option<&fantasymapcraft_pack::Look>) -> StyleInputs {
        let mut h = fantasymapcraft_base::blake3::Hasher::new_derive_key(b"fantasymapcraft 2026-12 style inputs v1");
        h.update(&look.and_then(|l| serde_json::to_vec(&l.styles).ok()).unwrap_or_default());
        StyleInputs(h.finalize())
    }
}

/// What is drawn from one painted object of the newest view, at one revision of it.
#[derive(Clone, Debug, PartialEq)]
pub struct ObjectLook {
    /// The object it was derived from (its revision: [`Object::generation`]).
    pub object: Arc<Object>,
    pub drawing: Drawing,
    /// Drawn plainer than its brushes ask, by the overload ladder; derived again in full once the
    /// ladder is back to normal.
    pub simplified: bool,
    /// Why a land look has no coast treatment though its layer's style has a coast table, for the
    /// person (AGENTS.md rules 15, 16): [`COAST_PAST_ITS_ROOM`], [`COAST_REFUSED`] (refused by its
    /// own budget or checks, or a table that could not be made into one) or
    /// [`COAST_WITHOUT_WATER_LINE`] (see the [module](self) docs). `None` otherwise. Tried again
    /// when the object changes.
    pub coast_left_out: Option<Message>,
    /// Why a land look has no water line though its layer's style has one ([`WaterLeftOut`]): the
    /// look is its rough edge alone, and [`Session::look_state`] says
    /// [`LookState::WithoutWaterLine`]. Always of this look's own edge: `None` with a water line,
    /// in a style without one, and for a look whose line the overload ladder held back
    /// (`simplified`: not tried on this edge yet), though one was refused on the edge before.
    pub water_left_out: Option<WaterLeftOut>,
    /// Its brushes no recipe was resolved for (`pack::resolve_brush`: none at the version named,
    /// or candidate packs that define one differently), each said as `derive`'s list says it
    /// ([`fantasymapcraft_derive::Notice::of_refusal`]): a land stroke's edge is drawn smooth, a
    /// mark stroke left out. Then a land's shore tips (R5 CO2a) whose recipe was found but whose
    /// edge is refused (`region::RefusedTip`), each run drawn smooth. Empty when every brush was
    /// found and drawn.
    pub brushes_refused: Vec<Message>,
    /// What its brushes were resolved from: derived again when that changes.
    pub(crate) brushes: BrushInputs,
    /// The styles it was drawn in: derived again when they change.
    pub(crate) styles: StyleInputs,
}

/// [`ObjectLook::coast_left_out`] for a treatment that needs more memory than its room.
pub const COAST_PAST_ITS_ROOM: &str = "This land's coast treatment is left out: it needs more memory than the room it was given. It is tried again when there is more room or the coast is smaller.";
/// [`ObjectLook::coast_left_out`] for a treatment refused by its own budget or checks (or a coast
/// table that could not be made into one): `{reason}` says why.
pub const COAST_REFUSED: &str = "This land's coast treatment is left out: {reason}";
/// [`ObjectLook::coast_left_out`] for a coast table in a style with no water line.
pub const COAST_WITHOUT_WATER_LINE: &str = "This land's coast treatment is left out: it is drawn beside a water line, and its style has none.";

/// [`COAST_REFUSED`] for `e`.
fn coast_refused(e: &dyn Explain) -> Message {
    Message::new(COAST_REFUSED).with("reason", fantasymapcraft_base::Arg::Literal(e.message().english()))
}

/// [`ObjectLook::coast_left_out`] for a treatment of a land whose water line is refused
/// ([`ObjectLook::water_left_out`]).
pub const COAST_BESIDE_A_REFUSED_LINE: &str = "This land's coast treatment is left out: it is drawn beside the water line, which is left out too.";
/// [`WaterLeftOut::why`]: `{reason}` is the refusal.
pub const WATER_LINE_REFUSED: &str = "This land's water line is left out: {reason}";

/// A land's water line refused by its budget or its checks (a coast of too many points, or too near
/// the edge of the map's limits) while its rough edge was made (#609).
#[derive(Clone, Debug, PartialEq)]
pub struct WaterLeftOut {
    /// For the person ([`WATER_LINE_REFUSED`]; AGENTS.md rules 15, 16).
    pub why: Message,
    /// The line refused: a look next derived on the same edge tries it again only in another style.
    pub line: WaterLine,
}

impl WaterLeftOut {
    fn new(e: &dyn Explain, line: WaterLine) -> WaterLeftOut {
        WaterLeftOut { why: Message::new(WATER_LINE_REFUSED).with("reason", fantasymapcraft_base::Arg::Literal(e.message().english())), line }
    }
}

/// An object's derived drawing.
#[derive(Clone, Debug, PartialEq)]
pub enum Drawing {
    /// A land object: its rough edge, and its water line when its layer's style has one, with the
    /// coast treatment when the style has one too and it was derived (its lines without their
    /// spines: see the [module](self) docs). No water line also when the style has one: refused
    /// ([`ObjectLook::water_left_out`] says why) or held back ([`ObjectLook::simplified`]).
    Region { detailed: Arc<Detailed>, water: Option<Arc<ConsequenceSet>>, lod_bits: u64 },
    /// A land object drawn smooth (the ladder's last step).
    Smooth { region: Arc<MultiPolygon> },
    /// A mark group's composed dry ink, and why it is drawn plainer than its brushes ask (a
    /// brush missing from the packs, a drying limit), if it is.
    Ink { paths: Arc<Vec<InkPath<()>>>, plain: Option<String> },
    /// A mark group as its strokes' plain bodies composed in stack order, erasers included (the
    /// ladder's second step): what its ink covers, without texture.
    Bodies { body: Arc<MultiPolygon> },
    /// It could not be derived: the reason (tried again once the object changes).
    Refused { reason: String },
}

impl ObjectLook {
    /// What it keeps alive (see [`hold`]): its drawing, and the object it was derived from with
    /// its outline region (shared: the ledger counts those once, with the maps and history). A
    /// water set is counted by address, with its treatment's lists, and each of its regions.
    fn held(&self) -> Holding {
        let mut h = Holding::default();
        h.owned = (std::mem::size_of::<ObjectLook>() as u64)
            .saturating_add(self.coast_left_out.as_ref().map_or(0, message_bytes))
            .saturating_add(self.water_left_out.as_ref().map_or(0, |w| message_bytes(&w.why)))
            .saturating_add((self.brushes_refused.capacity() * std::mem::size_of::<Message>()) as u64)
            .saturating_add(self.brushes_refused.iter().map(message_bytes).sum::<u64>());
        h.object(&self.object);
        match &self.drawing {
            Drawing::Region { detailed, water, .. } => {
                hold::detailed_arc(&mut h, detailed);
                if let Some(w) = water {
                    hold::water_set(&mut h, w);
                }
            }
            Drawing::Smooth { region } => h.region(region),
            Drawing::Ink { paths, plain } => {
                let own = paths.iter().fold((paths.capacity() * std::mem::size_of::<InkPath<()>>()) as u64, |t, p| t.saturating_add(hold::heap(&p.shape)));
                h.owned = h.owned.saturating_add(own).saturating_add(plain.as_ref().map_or(0, |t| t.capacity() as u64));
            }
            Drawing::Bodies { body } => h.region(body),
            Drawing::Refused { reason } => h.owned = h.owned.saturating_add(reason.capacity() as u64),
        }
        h
    }
}

/// The open land stroke's worker tail.
#[derive(Clone, Debug)]
struct OpenLand {
    tx: TxId,
    setup: TailStart,
    /// The brush inputs its worker and results were made under (the base's other strokes' edge
    /// styles): made again when they change.
    brushes: BrushInputs,
    /// The target as it stood beneath the stroke when its worker was made, what it keeps alive
    /// and its sizes, counted once when it is set ([`OpenLand::set_base`]).
    base: Option<Arc<Object>>,
    base_held: Held,
    base_size: hold::BaseSize,
    worker: Option<TailWorker>,
    /// What its worker is charged while it has one: what it holds alone, measured when it was made
    /// and after each result ([`TailWorker::retained_bytes`], #74).
    worker_bytes: u64,
    /// The edge its worker keeps for its next derivation ([`TailWorker::edge`]: the committed
    /// outline's, handed over at the first, then its last result's), held here too so that it is
    /// counted by address while the worker is out in a job (P1b-O4c-c). It shares its edge state
    /// with the results and the look; what it holds alone (the outline near the pen once the
    /// results are dropped) is charged to the tail, and released first when room is short.
    edge: Option<Detailed>,
    /// What `edge` keeps alive, counted once when it was set (on the thread that computed it).
    edge_held: Arc<Held>,
    /// What the newest result made beside the edge it was derived from (F2: its own bytes), and
    /// the bytes of its count's table.
    newest_own: Option<u64>,
    newest_table: u64,
    /// Its last revision, admitted as local, could not be: the next is admitted as a whole one.
    whole_next: bool,
    /// Its worker could not be made, or refused a revision: no tail is drawn for it.
    broken: bool,
    /// Paused for memory: its mandatory state does not fit the room (see the [module](self)
    /// docs). No worker, no results; the stroke is drawn by its plain edge until it fits again.
    paused: bool,
    /// Not yet set up over the outline beneath it.
    fresh: bool,
    /// Its worker is out in a tail batch (#328 PR 3a, contract point 3): the lane's record is
    /// charged what it holds until it comes home, and nothing here picks or replaces it.
    lent: bool,
    /// Whether the revision out in that batch was admitted local (#328 PR 3b1, S5): a final made
    /// from this land while it is out blocks its stored result only then.
    lent_local: bool,
    /// A sealed stroke needed its worker's room while it was out: it pauses when the worker comes
    /// home, as it would have paused for that stroke had the worker been here.
    yield_on_return: bool,
    /// The stable chain so far, shared with the job that reads it (fed by increments).
    stable: Arc<Vec<ChainVertex>>,
    tail: Vec<ChainVertex>,
    fed: u64,
    computed: u64,
    board: Board,
}

impl OpenLand {
    /// Forgets everything computed over the outline beneath the stroke: its worker and its
    /// results. The chain fed so far is kept, so the next call computes its newest revision.
    fn invalidate(&mut self) -> Option<(ObjectId, OutlineCells)> {
        let kept = self.take_cells();
        self.worker = None;
        self.worker_bytes = 0;
        self.edge = None;
        self.edge_held = Arc::default();
        self.newest_own = None;
        self.newest_table = 0;
        self.whole_next = false;
        self.broken = false;
        self.fresh = true;
        self.computed = 0;
        self.board = Board::default();
        kept
    }

    /// Its worker's cell index of the object it paints, for the object's next stroke.
    fn take_cells(&mut self) -> Option<(ObjectId, OutlineCells)> {
        let target = self.setup.target?;
        self.worker.as_mut()?.take_cells().map(|c| (target, c))
    }

    /// What it keeps alive (see [`hold`]): its chain (by capacity), its provisional tail, its
    /// results, and its worker, charged what it holds alone and its edge by address; merged from
    /// what each part was counted when it was set, never counted again here (F1).
    fn held(&self) -> Held {
        let mut h = self.held_released();
        // A worker out in a batch is charged to the lane's record until it comes home.
        if !self.lent {
            h.owned = h.owned.saturating_add(self.worker_bytes);
        }
        for (_, _, held) in [&self.board.shown, &self.board.newest].into_iter().flatten() {
            h.add(held);
        }
        h.add(&self.edge_held);
        h
    }

    /// Sets the object beneath the stroke, counting what it keeps alive and its sizes once.
    fn set_base(&mut self, base: Option<Arc<Object>>) {
        let mut h = Holding::default();
        if let Some(b) = &base {
            h.object(b);
        }
        self.base_held = h.freeze_kept(false);
        self.base_size = hold::BaseSize::of(base.as_deref().and_then(crate::stroke::painted_of));
        self.base = base;
    }

    /// Sets the worker's edge with what it keeps alive (`held`, counted on the thread that made it,
    /// or here when `None`).
    fn set_edge(&mut self, edge: Option<Detailed>, held: Option<Held>) {
        self.edge_held = Arc::new(held.unwrap_or_else(|| edge_held(edge.as_ref())));
        self.edge = edge;
    }

    /// Releases its worker's edge for room (P1b-O4c-c) when that frees something in `union` (an
    /// allocation no other holder keeps), taking it out: the next result is derived through the
    /// whole outline, the same. Whether it was released. Only through the worker itself: while the
    /// worker is out in a job (`Job::Open`) it still holds the edge, so nothing would be freed, and
    /// the edge stays charged until it comes back (review of O4c-c, P2-1).
    fn release_edge(&mut self, union: &mut Held) -> bool {
        let Some(w) = self.worker.as_mut() else { return false };
        let alone = &self.edge_held;
        // Only when it frees something: an edge the newest result or the look still holds whole
        // costs nothing, and spares the next result a whole derivation.
        let frees = alone.shared().any(|(a, _, n)| union.get(a).is_some_and(|(_, m)| m <= n));
        if self.edge.is_none() || !frees {
            return false;
        }
        union.remove(alone);
        self.edge = None;
        self.edge_held = Arc::default();
        drop(w.release_edge());
        let bytes = w.retained_bytes();
        union.owned = union.owned.saturating_sub(self.worker_bytes.saturating_sub(bytes));
        self.worker_bytes = bytes;
        true
    }

    /// What it would keep alive once [`OpenLand::invalidate`] released its worker and results:
    /// its chain, its provisional tail and the object beneath it (read in place, never by a copy
    /// of the worker, whose cell index can be tens of megabytes).
    fn held_released(&self) -> Held {
        let owned = hold::chain(self.stable.capacity()).saturating_add(hold::chain(self.tail.capacity()));
        let mut h = self.base_held.clone();
        h.owned = h.owned.saturating_add(owned);
        h
    }
}

/// What a tail worker's edge keeps alive ([`OpenLand::edge`]).
fn edge_held(edge: Option<&Detailed>) -> Held {
    let mut h = Holding::default();
    if let Some(e) = edge {
        hold::detailed_shared(&mut h, e);
    }
    h.freeze_kept(false)
}

/// What a tail result keeps alive, counted once (on the thread that computed it).
fn result_held(result: &Arc<TailResult>) -> Arc<Held> {
    let mut h = Holding::default();
    hold::tail_result_held(&mut h, result);
    Arc::new(h.freeze_kept(true))
}

/// The open stroke's tail results (see the [module](self) docs): the one shown and the newest one
/// not shown yet, no more. A newer result replaces an undisplayed older one (latest wins), so
/// however often the chain is fed and computed without a display, at most two are held.
#[derive(Clone, Debug, Default)]
struct Board {
    shown: Option<(u64, Arc<TailResult>, Arc<Held>)>,
    newest: Option<(u64, Arc<TailResult>, Arc<Held>)>,
}

impl Board {
    /// Offers `result` for `revision`, with what it keeps alive.
    fn offer(&mut self, revision: u64, result: Arc<TailResult>, held: Arc<Held>) {
        let older = |held: &Option<(u64, Arc<TailResult>, Arc<Held>)>| held.as_ref().is_none_or(|(r, _, _)| *r < revision);
        if older(&self.newest) && older(&self.shown) {
            self.newest = Some((revision, result, held));
        }
    }

    /// The newest result at or below `displayed`, among those held.
    fn show(&mut self, displayed: u64) -> Option<(u64, Arc<TailResult>)> {
        if self.newest.as_ref().is_some_and(|(r, _, _)| *r <= displayed) {
            self.shown = self.newest.take();
        }
        self.shown.as_ref().filter(|(r, _, _)| *r <= displayed).map(|(r, t, _)| (*r, Arc::clone(t)))
    }
}

/// What an open land stroke's worker is made from, besides the outline beneath it.
#[derive(Clone, Debug)]
pub(crate) struct TailStart {
    pub target: Option<ObjectId>,
    pub owner: ObjectId,
    pub mode: Mode,
    pub recipe: Recipe,
    pub seed: Seed,
    pub draw_scale: f64,
    pub min_feature: Mu,
    /// The stroke's own settings, as its ribbon will store them.
    pub overrides: Overrides,
}

/// What a host can know of a painted object's look ([`Session::look_state`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum LookState {
    /// [`Session::look_of`] gives the look of the object as it stands.
    Ready,
    /// It gives the look of the object as it stands, without the water line its style asks for,
    /// which was refused ([`ObjectLook::water_left_out`] says why): its rough edge alone. Tried
    /// again once the object changes.
    WithoutWaterLine,
    /// It gives a look of an earlier revision, or one made with other packs or styles; the current one waits to be derived.
    Stale,
    /// None yet: it waits to be derived.
    Pending,
    /// Evicted for memory (or too large for the room): none is kept, and none is derived again
    /// until the object changes, or while the host demands it ([`Session::request_looks`]) and it
    /// fits the free room. Draw it plain meanwhile (its stored outline or bodies).
    Evicted,
}

/// The scheduler's state in a session (see the [module](self) docs).
#[derive(Clone, Debug)]
pub(crate) struct State {
    /// Deep edits staged again with the need their replay met past their estimate (#271b); kept
    /// apart from the scheduler's counters ([`WorkTrace`]), which do not depend on reservations.
    restaged: u64,
    /// Jobs left waiting by a call because their reservation did not fit the room
    /// ([`Session::waits_for_room`]); apart from [`WorkTrace`] too, since it depends on reservations.
    unfit: u64,
    /// Allocations counted on the calling thread of [`Session::work`] ([`Session::scheduler_counted`]);
    /// apart from [`WorkTrace`] too, since it depends on where the host runs the jobs.
    counted: u64,
    open: Option<OpenLand>,
    /// The cell index of the land object last painted, from its last stroke's worker, kept for
    /// its next stroke's (P1b-O4b): charged its bytes, and dropped first when the room is short.
    kept_cells: Option<(ObjectId, OutlineCells)>,
    /// The prefix checkpoints of land objects (P1b-O5b, `region::Checkpoints`): fed by the commits
    /// that append to them and by deep edits, counted by address with the looks, evicted before
    /// them, oldest used first (`ladder_used`).
    pub(crate) ladders: BTreeMap<ObjectId, Checkpoints>,
    /// What `ladders` keep alive, counted when they last changed (F1).
    ladders_charge: Held,
    ladder_used: BTreeMap<ObjectId, u64>,
    ladder_clock: u64,
    looks: BTreeMap<ObjectId, ObjectLook>,
    /// What each look keeps alive, counted once when it is published (F1).
    look_held: BTreeMap<ObjectId, Held>,
    /// Each look's place in the eviction order (the derivation count when it was published).
    derived_at: BTreeMap<ObjectId, u64>,
    /// The looks in eviction order, oldest first.
    order: BTreeMap<u64, ObjectId>,
    /// Objects whose look is evicted now.
    evicted: BTreeSet<ObjectId>,
    /// Objects whose look was admitted for a local derivation that could not be local: their next
    /// look is admitted whole, whatever its revision, so an edit that lands between the attempt
    /// and its retry does not send it back to a local attempt that fails again (#485).
    whole_next: BTreeSet<ObjectId>,
    /// Objects whose coast treatment was last tried and left out past its room: the room it was
    /// given and the room it asked for (`hold::treatment`). Not tried again until the room it
    /// would be given is larger or it asks for less (its coast is smaller).
    coast_past_room: BTreeMap<ObjectId, (u64, u64)>,
    /// When each object was evicted: its revision, the free room left then, and the demand. A
    /// demanded object is derived again once the free room has grown past that, or the demand
    /// changed, so an oversized result cannot cycle while either recovery stays possible.
    evictions: BTreeMap<ObjectId, Eviction>,
    /// The objects the host shows ([`Session::request_looks`]), and a count of their changes.
    demand: BTreeSet<ObjectId>,
    demand_epoch: u64,
    /// The free room at the start of the last call: the allowance less everything charged.
    free: u64,
    /// What the last call reserved for the jobs it admitted.
    reserved: u64,
    derivations: u64,
    overload: Overload,
    /// A call could not fit the mandatory work (a stroke's stored result; in a call that picks
    /// both lanes, the pen's tail too) in the room: the ladder stands at its last step while it
    /// lasts.
    squeezed: bool,
    /// The last take of the tail lane alone could not fit the pen's tail: as `squeezed`.
    tail_squeezed: bool,
    /// The backlog the last take of the bulk lane was given ([`WorkBudget::backlog`]): its
    /// finish moves the ladder by it.
    bulk_backlog: usize,
    /// The lanes (#328 PR 3a): the batches out, and what waits for their return.
    lanes: lanes::Lanes,
    trace: WorkTrace,
    lod: Lod,
    /// The most jobs that run at once ([`Session::with_workers`]); `None`: as the host's
    /// `Parallel` runs them.
    workers: Option<NonZeroUsize>,
    /// Whether land looks get their style's coast treatment ([`Session::with_coast_treatments`]);
    /// off by default.
    coast_treatments: bool,
    /// Whether sealed land strokes get a final revision of their tail ([`Session::set_wet_tails`],
    /// #328 PR 3b1); off by default, and then nothing of it is kept.
    wet_tails: bool,
    /// The sealed land strokes' final revisions and the results claimed past their commits.
    finals: finals::Finals,
    /// The edge budget a land tail's worker is made with ([`Session::set_tail_edge_budget`], a
    /// test hook); `None`: [`State::tail_edge_budget`]'s.
    tail_edge_budget: Option<fantasymapcraft_region::EdgeBudget>,
    /// Local tail jobs taken while set make nothing, as a local miss does
    /// ([`Session::set_tail_local_miss`], a test hook).
    tail_local_miss: bool,
    /// Local tail jobs taken while set fail ([`Session::set_tail_local_fail`], a test hook).
    tail_local_fail: bool,
    /// The look asked for the land the last stroke painted (#592, [`warm`]); only with wet tails on.
    warm: Option<warm::Warm>,
    /// The finals left unmade for room since the last [`Session::take_unmade_records`], at most
    /// `finals::UNMADE_RECORDS`, the oldest dropped first (#328 PR 3b2a).
    unmade_records: std::collections::VecDeque<UnmadeRecord>,
}

/// The conditions a look was evicted under (see [`State::evictions`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Eviction {
    generation: Generation,
    free: u64,
    demand_epoch: u64,
}

impl Default for State {
    fn default() -> Self {
        State {
            restaged: 0,
            unfit: 0,
            counted: 0,
            open: None,
            kept_cells: None,
            ladders: BTreeMap::new(),
            ladders_charge: Held::default(),
            ladder_used: BTreeMap::new(),
            ladder_clock: 0,
            looks: BTreeMap::new(),
            look_held: BTreeMap::new(),
            derived_at: BTreeMap::new(),
            order: BTreeMap::new(),
            evicted: BTreeSet::new(),
            whole_next: BTreeSet::new(),
            coast_past_room: BTreeMap::new(),
            evictions: BTreeMap::new(),
            demand: BTreeSet::new(),
            demand_epoch: 0,
            free: 0,
            reserved: 0,
            derivations: 0,
            overload: Overload::Normal,
            squeezed: false,
            tail_squeezed: false,
            bulk_backlog: WorkBudget::default().backlog,
            lanes: lanes::Lanes::default(),
            trace: WorkTrace::default(),
            lod: Lod::FULL,
            workers: None,
            coast_treatments: false,
            wet_tails: false,
            finals: finals::Finals::default(),
            tail_edge_budget: None,
            tail_local_miss: false,
            tail_local_fail: false,
            warm: None,
            unmade_records: std::collections::VecDeque::new(),
        }
    }
}

impl State {
    /// The edge budget a land tail's worker is made with: the painted list's
    /// (`derive::LandSettings::painted`, which the canvas and the export draw with, #328 PR 4a),
    /// so a final, a given edge and an export refuse the same land; a test hook's when set.
    pub(crate) fn tail_edge_budget(&self) -> fantasymapcraft_region::EdgeBudget {
        self.tail_edge_budget.unwrap_or(fantasymapcraft_derive::LandSettings::painted().edge_budget)
    }

    /// Stroke `tx` is no longer open (sealed, cancelled, failed): its tail is dropped.
    pub(crate) fn closed(&mut self, tx: TxId) {
        if let Some(mut open) = self.open.take() {
            if open.tx != tx {
                self.open = Some(open);
            } else if open.lent {
                // Its worker is out in a tail batch: its index is kept for the target when it comes
                // home, and the stroke's stored result waits for that (contract point 7).
                self.lanes.closing = Some((tx, open.setup.target));
            } else if let Some(kept) = open.take_cells() {
                self.kept_cells = Some(kept);
            }
        }
    }

    /// The cell index kept for `object`, taken (P1b-M1c: a stroke's stored result is applied in
    /// it); `None` when the index kept is another object's (it stays).
    pub(crate) fn take_cells_of(&mut self, object: ObjectId) -> Option<OutlineCells> {
        if self.kept_cells.as_ref().is_some_and(|(o, _)| *o == object) { self.kept_cells.take().map(|(_, c)| c) } else { None }
    }

    /// The cell index kept, with its object.
    pub(crate) fn kept_cells(&self) -> Option<(ObjectId, &OutlineCells)> {
        self.kept_cells.as_ref().map(|(o, c)| (*o, c))
    }

    /// Keeps `cells` as the index of `object`'s outline for its next stroke, in place of any other.
    pub(crate) fn keep_cells(&mut self, object: ObjectId, cells: OutlineCells) {
        self.kept_cells = Some((object, cells));
    }

    /// A stored result a commit computed on its own thread: counted there too ([`jobs_run_here`]).
    pub(crate) fn count_inline(&mut self) {
        self.trace.inline = self.trace.inline.saturating_add(1);
        lanes::count_job_here();
    }

    pub(crate) fn count_restaged(&mut self) {
        self.restaged = self.restaged.saturating_add(1);
    }

    pub(crate) fn count_unfit(&mut self) {
        self.unfit = self.unfit.saturating_add(1);
    }

    /// What a final waiting for the bulk lane's batch out waits on (#328 PR 3b2a, part 3): the
    /// bulk batches taken, whether one is out, and the free room at the last pick's start. A final
    /// that waits is tried again only once it changes.
    pub(super) fn wait_epoch(&self) -> (u64, bool, u64) {
        (self.lanes.counts.taken[Lane::Bulk.index()], self.lanes.out(Lane::Bulk).is_some(), self.free)
    }

    /// Every look evicted or without room for its coast treatment is due again: with other packs it is another look, of another size.
    pub(crate) fn forget_evictions(&mut self) {
        self.evicted.clear();
        self.evictions.clear();
        self.coast_past_room.clear();
    }

    /// Publishes `look` for its object, last in the eviction order, counting what it keeps alive.
    #[cfg(test)]
    fn insert(&mut self, look: ObjectLook) {
        let held = look.held().freeze_kept(false);
        self.insert_held(look, held);
    }

    /// Publishes `look` for its object, last in the eviction order, with what it keeps alive
    /// (counted on the thread that derived it).
    fn insert_held(&mut self, look: ObjectLook, held: Held) {
        let id = look.object.id();
        self.warmed(&look);
        if let Some(at) = self.derived_at.remove(&id) {
            self.order.remove(&at);
        }
        self.derivations = self.derivations.saturating_add(1);
        self.derived_at.insert(id, self.derivations);
        self.order.insert(self.derivations, id);
        self.evicted.remove(&id);
        self.evictions.remove(&id);
        self.look_held.insert(id, held);
        self.looks.insert(id, look);
    }

    /// Takes `id`'s look out, with what it held.
    fn remove_look(&mut self, id: ObjectId) -> Option<(ObjectLook, Held)> {
        let look = self.looks.remove(&id)?;
        Some((look, self.look_held.remove(&id).unwrap_or_default()))
    }
}

/// What an open land stroke feeds its worker tail with ([`Session::feed_open`]).
pub(crate) struct OpenFeed<'a> {
    pub target: Option<ObjectId>,
    pub mode: Mode,
    pub recipe: &'a Recipe,
    pub seed: Option<Seed>,
    pub draw_scale: f64,
    pub min_feature: Mu,
    pub overrides: Overrides,
    /// The stable chain vertices that are new in this revision.
    pub stable: &'a [ChainVertex],
    /// The provisional tail of this revision.
    pub tail: &'a [ChainVertex],
}

/// One job, as picked.
enum Job {
    Open(Box<OpenJob>),
    /// With the cell index kept for its target, if any (P1b-M1c): it moves into the job's slot
    /// and back with the result, as the tail's worker does.
    Sealed {
        tx: TxId,
        revision: u64,
        awaiting: Arc<Waiting>,
        evaluator: Arc<dyn StrokeEvaluator>,
        cells: Box<RwLock<Option<OutlineCells>>>,
    },
    Derived(Box<DerivedJob>),
}

/// The open land stroke's tail for one revision. The worker is the stroke's own: it moves into
/// the job's slot, out of it on the one thread that runs the job, and back with the result, never
/// copied. The slot is taken once, by one thread, so it never waits (a `RwLock` taken for
/// writing: `std::sync::Mutex` is banned here and `platform::sync::Mutex` does not exist yet).
/// The chain is shared, not copied.
struct OpenJob {
    tx: TxId,
    base: Option<Arc<Object>>,
    revision: u64,
    worker: RwLock<Option<TailWorker>>,
    stable: Arc<Vec<ChainVertex>>,
    tail: Vec<ChainVertex>,
    /// What the worker's edge keeps alive as the job starts: its result's own bytes are counted
    /// beside it (F2).
    edge_held: Arc<Held>,
    /// Admitted with room for a local revision: derived locally or not at all
    /// (`TailWorker::compute_local`), never through the whole outline on that room.
    local: bool,
    /// The brush inputs its worker was made under: its result is published only while they are
    /// the inputs in force.
    brushes: BrushInputs,
    /// The object it paints (`None`: a new one), where its worker's cell index goes when no stroke
    /// takes the worker back.
    target: Option<ObjectId>,
    /// A sealed stroke's final revision (#328 PR 3b1), not an open stroke's preview: its worker
    /// comes home through `final_home`.
    is_final: bool,
    /// Local, and made to miss ([`Session::set_tail_local_miss`]): it computes nothing.
    miss: bool,
    /// Local, and made to fail ([`Session::set_tail_local_fail`]).
    fail: bool,
}

/// Why a tail job made nothing (#328 PR 3b1, E9): kept as the brush's error, so a host and the
/// final's state can tell an edge budget's refusal from others; its text is made where it is shown.
#[derive(Clone, Debug)]
pub(crate) enum TailFailure {
    Brush(fantasymapcraft_brush::BrushError),
    /// The job's worker was not in its slot (never expected: a take always hands one).
    NoWorker,
}

/// A derived look to compute: a pure function of what it holds.
struct DerivedJob {
    object: Arc<Object>,
    previous: Option<ObjectLook>,
    packs: Vec<Arc<Pack>>,
    /// The packs the map pins (`derive::pinned_packs`), beside which its brushes are resolved.
    pinned: Vec<PackKey>,
    /// `packs` and `pinned` as one digest: the look is published only while they are the inputs
    /// in force.
    brushes: BrushInputs,
    /// The styles it is drawn in, as the look it makes is marked.
    styles: StyleInputs,
    /// A land look's water line, with its coast treatment when the style has one.
    water: Option<SetStyle>,
    /// What its coast treatment may spend, or why it has none; `None` without one asked for.
    coast: Option<CoastRoom>,
    paper: Seed,
    limits: fantasymapcraft_base::Limits,
    min_feature: Mu,
    lod: Lod,
    overload: Overload,
    open_stroke: bool,
    /// At [`Overload::Consequences`] and above, whether this call updates water lines.
    water_turn: bool,
    /// How a land look's edge is derived beside `previous` (#485).
    edge: EdgeWay,
}

/// What a land look's coast treatment may spend (R5 CO1b B2), or why it is left out.
#[derive(Clone, Debug, PartialEq)]
enum CoastRoom {
    /// The bytes reserved for it, `room` (its meter's steps, at [`hold::TREATMENT_STEP_BYTES`] a
    /// step, and each `geom` operation's byte cap), and the bytes it asked for, `asked`
    /// (`hold::treatment`).
    Bytes { room: u64, asked: u64 },
    /// Its look's style asks for one that is not derived here: why.
    Left(Message),
}

/// What `m` holds on the heap, at most: its placeholders' list (never past four entries here) and
/// their text.
fn message_bytes(m: &Message) -> u64 {
    let text = m.args().map(|(_, a)| match a {
        fantasymapcraft_base::Arg::Text(t) | fantasymapcraft_base::Arg::Literal(t) => t.capacity() as u64,
        _ => 0,
    });
    (4 * std::mem::size_of::<(std::borrow::Cow<'static, str>, fantasymapcraft_base::Arg)>() as u64).saturating_add(text.sum())
}

/// How a land look's edge is derived beside its previous look (#485).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum EdgeWay {
    /// Locally where the cache allows, else through the whole outline (`region::derive_in`), on a
    /// whole look's room.
    Either,
    /// Locally or not at all (`region::derive_local_in`), reading at most this many samples: the
    /// room reserved is for that ([`hold::look_local`]), never for the whole outline.
    Local(u64),
    /// Through the whole outline, without the local attempt (`region::derive_whole_in`): a recent
    /// local attempt for this object made nothing.
    Whole,
}

/// An open tail job's result ([`Done::Open`]).
type OpenDone = (Option<TailWorker>, TailOutcome, Held);

/// What an open tail job made: its result, with what the result keeps alive and its own bytes, or
/// nothing (a local miss), or why not.
type TailOutcome = Result<Option<(Arc<TailResult>, Arc<Held>, u64)>, TailFailure>;

/// A job's result.
enum Done {
    /// The worker, its result with what the result keeps alive, and what its edge keeps alive:
    /// counted on the thread that ran the job (F1).
    Open(Box<OpenDone>),
    Sealed(Box<(Result<Evaluation, ToolError>, Option<OutlineCells>)>),
    /// `None`: a local derivation that could not be local, nothing made. With what the look keeps
    /// alive, counted on the thread that derived it.
    Derived(Box<Option<(ObjectLook, Held)>>),
}

impl Job {
    /// Which work it is, as lost work is counted ([`lanes::Lost`]).
    fn lost_key(&self) -> Option<lanes::Lost> {
        Some(match self {
            Job::Open(job) if job.is_final => lanes::Lost::Final(job.tx),
            Job::Open(job) => lanes::Lost::Tail(job.tx),
            Job::Sealed { tx, revision, awaiting, .. } => lanes::Lost::Sealed { tx: *tx, revision: *revision, reads: lanes::reads_of(awaiting) },
            Job::Derived(job) => lanes::Lost::Look { id: job.object.id(), reads: lanes::object_of(&job.object), made: (job.brushes, job.styles) },
        })
    }

    fn class(&self) -> Class {
        match self {
            Job::Open(_) => Class::Open,
            Job::Sealed { .. } => Class::Sealed,
            Job::Derived(_) => Class::Derived,
        }
    }

    /// Runs it; `stop`, its batch's cancel, also stops a deep edit's replay at its next step
    /// (contract point 5; nothing else a job runs has a step to stop at).
    fn run(&self, stop: &fantasymapcraft_derive::CancelToken) -> Done {
        lanes::count_job_here();
        match self {
            Job::Open(job) => {
                let mut worker = job.worker.write().unwrap_or_else(PoisonError::into_inner).take();
                let result = match worker.as_mut() {
                    Some(_) if job.local && job.miss => Ok(None),
                    // The test hook's failure: as a job handed no worker.
                    Some(_) if job.local && job.fail => Err(TailFailure::NoWorker),
                    Some(w) if job.local => w.compute_local(job.revision, &job.stable, &job.tail).map_err(TailFailure::Brush),
                    Some(w) => w.compute(job.revision, &job.stable, &job.tail).map(Some).map_err(TailFailure::Brush),
                    None => Err(TailFailure::NoWorker),
                };
                let result = result.map(|r| {
                    r.map(|r| {
                        let r = Arc::new(r);
                        let held = result_held(&r);
                        let own = held.bytes_beyond(&job.edge_held);
                        (r, held, own)
                    })
                });
                // The worker keeps its result's edge for the next one: what the result holds but
                // the result itself, not counted again.
                let edge = match (&result, worker.as_ref().and_then(TailWorker::edge)) {
                    (Ok(Some((r, held, _))), Some(e)) if std::ptr::eq(e.outline(), r.detailed.outline()) => held.but(Arc::as_ptr(r).cast::<()>().addr()),
                    (_, e) => edge_held(e),
                };
                Done::Open(Box::new((worker, result, edge)))
            }
            Job::Sealed { awaiting, evaluator, cells, .. } => {
                let mut cells = cells.write().unwrap_or_else(PoisonError::into_inner).take();
                let result = awaiting.evaluate(&**evaluator, &mut cells, stop);
                Done::Sealed(Box::new((result, cells)))
            }
            Job::Derived(job) => Done::Derived(Box::new(job.run().map(|look| {
                let held = look.held().freeze_kept(false);
                (look, held)
            }))),
        }
    }
}

/// What became of one result.
enum Fate {
    Applied,
    Stale,
    Failed,
    /// Nothing made: a local derivation that could not be local, due again as a whole one (#485).
    Unmade,
}

/// Whether `look` was derived from `object` as it stands: the same revision.
fn current(look: &ObjectLook, object: &Arc<Object>) -> bool {
    Arc::ptr_eq(&look.object, object) || look.object.generation() == object.generation()
}

/// The recipe `brush` names in `packs` beside the map's `pinned` packs (`pack::resolve_brush`, as
/// every consumer finds a brush), or none when it is refused: a land stroke's edge is then drawn
/// smooth, a mark's left out, as derive draws and reports them.
fn recipe_in<'a>(packs: &'a [Arc<Pack>], pinned: &[PackKey], brush: &BrushRef) -> Option<&'a Recipe> {
    fantasymapcraft_pack::resolve_brush(pinned, packs, brush).ok()
}
