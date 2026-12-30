//! What a command runs against: the [`Tx`] its `run` receives, the caller's [`Authority`], the
//! [`ReadWriteSet`] it declares in semantic [`Keys`], and the [`TxState`]s and [`Tag`]s of the
//! transaction sequencer ([`crate::Session`], architecture §3.2, §3.6).
//!
//! - A **query** gets a `Tx` over the newest view: the committed map as if every pending
//!   transaction applied (§3.6), with that view's [`ViewId`].
//! - An **edit** gets a `Tx` over the view beneath its transaction. It stages its stored result
//!   as [`Patch`]es through [`Tx::apply`] (each applied at once through `doc`'s checked
//!   edits, so [`Tx::map`] shows the edit so far), with ids from the block reserved at admission
//!   ([`Tx::allocate`]), provisional derived ids ([`Tx::provisional_id`]) that are re-keyed when
//!   the transaction enters `Committing`, and the seed of its transaction
//!   ([`Tx::transaction_seed`]).
//! - [`Authority`] names the caller and carries its file authority, if any: a command that reads
//!   or writes files is refused before it runs without one, and opens its files through it.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::sync::Arc;

use fantasymapcraft_base::blake3::Hasher;
use fantasymapcraft_base::io;
use fantasymapcraft_base::{IdAllocator, MapId, ObjectId, Seed, TxId};
use fantasymapcraft_brush_model::{BrushRef, CheckWork, Outline, Painted, Recipe, Ribbon};
use fantasymapcraft_derive::{CancelToken, Progress, ViewId};
use fantasymapcraft_doc::{Bookkeeping, CoreKind, CoreLayer, LayerId, LayerNode, Map, MapKind};
use fantasymapcraft_format::Patch;
use fantasymapcraft_geom::GridRect;
use fantasymapcraft_pack::{Look, Mode, Pack, PackKey};
use fantasymapcraft_region::Checkpoints;
use serde_json::Value;

use crate::error::ToolError;
use crate::rekey::{self, Provisional};
use crate::session::{Phase, PhaseWatch, phases};
use crate::tool::{Caller, Status};

/// What a person asked an automation client for, as the client tells it: the edits made for it are
/// one group in History, undone together (UX concept §7).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AgentRequest {
    /// Told apart from every other request of the session.
    pub id: u64,
    /// What was asked, in the client's words; shown as it is, never translated. Empty where the client did not say.
    pub title: String,
    /// What the client calls itself, likewise; empty where it did not say.
    pub client: String,
}

/// The authority a command runs under (architecture §4.2): who called, and which files it may
/// touch, through its file [`io::Authority`](fantasymapcraft_base::io::Authority) (none: no file at
/// all). A job keeps it for every file it touches.
#[derive(Clone)]
pub struct Authority {
    caller: Caller,
    request: Option<Arc<AgentRequest>>,
    run: Option<u64>,
    files: Option<Arc<dyn io::Authority>>,
}

impl Authority {
    /// The authority of `caller`, with no file access.
    pub fn without_files(caller: Caller) -> Authority {
        Authority { caller, request: None, run: None, files: None }
    }

    /// The authority of `caller`, with the files `files` grants.
    pub fn with_files(caller: Caller, files: Arc<dyn io::Authority>) -> Authority {
        Authority { caller, request: None, run: None, files: Some(files) }
    }

    /// This authority for the edits of `request`, which History groups.
    pub fn for_request(mut self, request: Arc<AgentRequest>) -> Authority {
        self.request = Some(request);
        self
    }

    /// This authority for an edit of run `run`: edits a person makes as one (arrow presses close
    /// together), which the host undoes and shows as one step. The host numbers its runs, each once.
    pub fn for_run(mut self, run: u64) -> Authority {
        self.run = Some(run);
        self
    }

    /// The run this edit belongs to ([`Authority::for_run`]).
    pub fn run(&self) -> Option<u64> {
        self.run
    }

    /// The same caller and request, with no file access.
    pub(crate) fn without_its_files(&self) -> Authority {
        Authority { files: None, ..self.clone() }
    }

    /// The request of an automation client these edits are made for, if it is one's.
    pub fn request(&self) -> Option<&Arc<AgentRequest>> {
        self.request.as_ref()
    }

    pub fn caller(&self) -> Caller {
        self.caller
    }

    /// Whether the caller may read or write files it names (within what its file authority grants).
    pub fn may_use_files(&self) -> bool {
        self.files.is_some()
    }

    /// Whether `other` reaches files through the same file authority (the same one, not an equal one).
    pub(crate) fn same_files(&self, other: &Authority) -> bool {
        match (&self.files, &other.files) {
            (None, None) => true,
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            _ => false,
        }
    }

    /// The caller's file authority; [`ToolError::NoFileAccess`] for `tool` without one.
    pub fn files(&self, tool: &'static str) -> Result<&dyn io::Authority, ToolError> {
        self.files.as_deref().ok_or(ToolError::NoFileAccess { tool })
    }
}

impl fmt::Debug for Authority {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Authority")
            .field("caller", &self.caller)
            .field("request", &self.request)
            .field("run", &self.run)
            .field("files", &self.files.as_ref().map(|a| a.describe()))
            .finish()
    }
}

/// Equal callers, requests and runs with the same file authority (the same one, not an equal one).
impl PartialEq for Authority {
    fn eq(&self, other: &Self) -> bool {
        self.caller == other.caller && self.request == other.request && self.run == other.run && self.same_files(other)
    }
}

impl Eq for Authority {}

/// One part of the document a transaction reads or writes (§3.6). Spatial refinement (cells,
/// grown bodies) comes with the brush engine.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Key {
    /// A core layer: its visibility and lock, and its tree of user layers and groups with the
    /// objects each holds.
    Core(CoreKind),
    /// One object's content.
    Object(ObjectId),
    /// The paper sheet.
    Paper,
    /// The reference picture.
    Reference,
    /// The map-wide settings.
    Settings,
    /// The map's title (R5 V3b): the one field of its meta an edit changes.
    Title,
}

/// A set of [`Key`]s, or the whole map (its meta and everything in it).
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Keys {
    whole: bool,
    keys: BTreeSet<Key>,
}

impl Keys {
    /// Nothing of the map.
    pub const NONE: Keys = Keys { whole: false, keys: BTreeSet::new() };

    /// The whole map.
    pub fn whole_map() -> Keys {
        Keys { whole: true, keys: BTreeSet::new() }
    }

    pub fn of(keys: impl IntoIterator<Item = Key>) -> Keys {
        Keys { whole: false, keys: keys.into_iter().collect() }
    }

    pub fn is_empty(&self) -> bool {
        !self.whole && self.keys.is_empty()
    }

    pub fn is_whole_map(&self) -> bool {
        self.whole
    }

    pub fn contains(&self, key: Key) -> bool {
        self.whole || self.keys.contains(&key)
    }

    /// Whether the two sets share a part of the map.
    pub fn intersects(&self, other: &Keys) -> bool {
        if self.is_empty() || other.is_empty() {
            return false;
        }
        if self.whole || other.whole {
            return true;
        }
        let (small, large) = if self.keys.len() <= other.keys.len() { (self, other) } else { (other, self) };
        small.keys.iter().any(|k| large.keys.contains(k))
    }

    pub fn insert(&mut self, key: Key) {
        if !self.whole {
            self.keys.insert(key);
        }
    }

    pub fn extend(&mut self, other: &Keys) {
        if other.whole {
            *self = Keys::whole_map();
        } else if !self.whole {
            self.keys.extend(other.keys.iter().copied());
        }
    }

    /// The keys, in order; none for the whole map ([`Keys::is_whole_map`]).
    pub fn iter(&self) -> impl Iterator<Item = &Key> {
        self.keys.iter()
    }
}

/// A command's reads and writes (§3.6), from its checked parameters and the view beneath it, and
/// how many allocated ids it takes at admission (§2.4).
///
/// The sequencer schedules by `reads`: a pending transaction is recomputed when one before it
/// changes what it reads. What a transaction **wrote** is taken from its staged patches, so it is
/// exact; `writes` is what the spec declares for interfaces.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct ReadWriteSet {
    pub reads: Keys,
    pub writes: Keys,
    /// Allocated ids reserved at admission; an edit that needs more fails.
    pub ids: u32,
}

impl ReadWriteSet {
    /// For specs that touch nothing of the map.
    pub fn none(_: &Value, _: Option<&Map>) -> ReadWriteSet {
        ReadWriteSet::default()
    }

    /// For queries of the whole map.
    pub fn reads_map(_: &Value, _: Option<&Map>) -> ReadWriteSet {
        ReadWriteSet { reads: Keys::whole_map(), ..ReadWriteSet::default() }
    }

    /// For edits of the whole map.
    pub fn writes_map(_: &Value, _: Option<&Map>) -> ReadWriteSet {
        ReadWriteSet { reads: Keys::whole_map(), writes: Keys::whole_map(), ids: 0 }
    }

    /// Reads and writes `keys`, taking `ids` allocated ids.
    pub fn edits(keys: Keys, ids: u32) -> ReadWriteSet {
        ReadWriteSet { reads: keys.clone(), writes: keys, ids }
    }
}

/// How many ids an edit that puts something in `core` takes for the layer itself ([`Tx::map_with`]): one for a layer that comes when it is
/// needed, also where the map has it: an edit pending before this one may have brought it, and be withdrawn.
pub fn core_ids(core: CoreKind) -> u32 {
    u32::from(core.is_later())
}

/// The core layer that holds user layer or group `id` in `map`.
pub fn core_of_node(map: &Map, id: LayerId) -> Option<CoreKind> {
    map.layers().iter().find(|c| c.node(id).is_some()).map(|c| c.kind)
}

/// The core layer that holds object `id` in `map`.
pub fn core_of_object(map: &Map, id: ObjectId) -> Option<CoreKind> {
    map.layers().iter().find(|c| c.nodes.iter().any(|n| n.objects().contains(&id))).map(|c| c.kind)
}

/// Whether the map's drawing shows what is in the core layer `core`'s node holding object `id`.
pub(crate) fn shown(map: &Map, core: CoreKind, id: ObjectId) -> bool {
    let Some(core) = map.layer(core) else { return false };
    core.nodes.iter().find(|n| n.objects().contains(&id)).is_none_or(|n| node_shown(core, n))
}

/// Whether the map's drawing shows what is in `node` of `core`: it, the groups it is in and the core layer.
pub(crate) fn node_shown(core: &CoreLayer, node: &LayerNode) -> bool {
    if !core.visible {
        return false;
    }
    let mut at = Some(node);
    while let Some(node) = at {
        if !node.visible || node.opacity == 0 {
            return false;
        }
        at = node.parent.and_then(|p| core.nodes.iter().find(|n| n.id == p));
    }
    true
}

/// What a lock refuses (D54) of an edit of object `id` in `map`: `"layer"` when its user layer, a
/// group it is in or its core layer is locked, `"object"` when the object is; `None` when it may
/// be edited (or is not in `map`, which the edit refuses itself).
pub(crate) fn object_lock(map: &Map, id: ObjectId) -> Option<&'static str> {
    let place = map.layers().iter().find_map(|c| c.nodes.iter().find(|n| n.objects().contains(&id)).map(|n| (c, n.id)));
    if place.is_some_and(|(c, layer)| c.is_locked(layer)) {
        return Some("layer");
    }
    map.object(id).filter(|o| o.locked()).map(|_| "object")
}

/// What a lock refuses (D54) of a new object in core layer `core`, in user layer `layer` or the
/// one the core layer adds to: `"layer"` when that layer, a group it is in or the core layer is
/// locked.
pub(crate) fn insert_lock(map: &Map, core: CoreKind, layer: Option<LayerId>) -> Option<&'static str> {
    let c = map.layer(core)?;
    c.is_locked(layer.unwrap_or(c.insert_into)).then_some("layer")
}

/// Where a transaction is (§3.2). `Open` is a stroke with the pen down ([`crate::stroke`]);
/// `InDoubt` a failed journal write.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TxState {
    /// Input still arriving: strokes only, from pen-down to pen-up.
    Open,
    /// Input complete, its stored result staged as a speculative view; withdrawable.
    Sealed,
    /// Stored result final, `CommandId` assigned, ids re-keyed, patch group handed on; not
    /// withdrawable.
    Committing,
    Committed,
    /// Withdrawn while `Open` or `Sealed`.
    Cancelled,
    /// Refused with a reason; nothing of it is applied.
    Failed,
    /// Its journal group's write failed and whether it is durable is unknown (engine PR 4).
    InDoubt,
}

impl TxState {
    /// The state's machine name.
    pub fn id(self) -> &'static str {
        match self {
            TxState::Open => "open",
            TxState::Sealed => "sealed",
            TxState::Committing => "committing",
            TxState::Committed => "committed",
            TxState::Cancelled => "cancelled",
            TxState::Failed => "failed",
            TxState::InDoubt => "in_doubt",
        }
    }
}

/// What a worker result is for (§3.6): its transaction, how much of the transaction's input it
/// covers and the view it was computed on. A result whose transaction is no longer pending, whose
/// input moved on or whose base view changed is dropped, never applied.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Tag {
    pub tx: TxId,
    /// The revision of the transaction's input the result was computed from: 0 at admission,
    /// raised each time the input changes (a stroke's seal). A command's input is complete at
    /// admission, so it stays 0.
    pub input: u64,
    pub base: ViewId,
}

/// The mode of looks that draw maps of `kind`.
pub(crate) fn mode_of(kind: MapKind) -> Mode {
    match kind {
        MapKind::World => Mode::World,
        MapKind::City => Mode::City,
        MapKind::Battle => Mode::Battle,
    }
}

/// The BLAKE3 key-derivation context of new maps' ids and seeds.
const NEW_MAP_CONTEXT: &[u8] = b"FantasyMapCraft 2026-11-21 new map identity.";

/// What an edit stages, for the sequencer to keep.
#[derive(Debug)]
pub(crate) struct Staging {
    pub tx: TxId,
    pub nonce: [u8; 16],
    /// The first id after the block reserved at admission, and the next one to hand out.
    pub end: u64,
    pub cursor: u64,
    /// The allocator `doc`'s edits draw from: at the reserved block, so they give the ids the
    /// patches name; and the session's generations.
    pub bk: Bookkeeping,
    pub patches: Vec<Patch>,
    /// What the patches write, each taken against the map before it.
    pub writes: Keys,
    /// What staging read past the command's declared reads ([`Tx::read`]).
    pub reads: Keys,
    pub provisional: Vec<Provisional>,
    pub reported: Vec<(&'static str, ObjectId)>,
    pub seed: Option<Seed>,
    /// A sealed stroke staged before its stored result is in: what the scheduler computes it from.
    pub awaiting: Option<Arc<crate::stroke::Waiting>>,
    /// What the commit does to the session's prefix checkpoints of the land objects it writes.
    pub ladders: Vec<LadderStep>,
    /// Nothing re-arranges itself for it ([`Tx::changes_nothing_drawn`]).
    pub still: bool,
    /// What History and an undo call this edit, where its command does several things ([`Tx::call_it`]).
    pub step: Option<&'static str>,
}

/// What a commit does to the session's prefix checkpoints of a land object (P1b-O5b; see
/// [`Tx::checkpoints`]). Applied when the edit commits, never while it is pending: a withdrawn
/// or failed edit leaves them as they were.
#[derive(Clone, Debug)]
pub(crate) enum LadderStep {
    /// A land stroke appended an entry on top, its body made from what `context` keys
    /// (`stroke::edit::body_context`: its brush, the map's limits; D146 PR 3): the committed
    /// outline becomes the top checkpoint, keyed by the entry as committed (re-keyed).
    Appended { object: ObjectId, context: [u8; 32] },
    /// A deep edit brought them up to the edited stack.
    Edited { object: ObjectId, checkpoints: Checkpoints },
}

impl LadderStep {
    pub(crate) fn object(&self) -> ObjectId {
        match self {
            LadderStep::Appended { object, .. } | LadderStep::Edited { object, .. } => *object,
        }
    }
}

impl Staging {
    pub(crate) fn new(tx: TxId, nonce: [u8; 16], first: u64, end: u64, bk: Bookkeeping) -> Staging {
        Staging {
            tx,
            nonce,
            end,
            cursor: first,
            bk,
            patches: Vec::new(),
            writes: Keys::NONE,
            reads: Keys::NONE,
            provisional: Vec::new(),
            reported: Vec::new(),
            seed: None,
            awaiting: None,
            ladders: Vec::new(),
            still: false,
            step: None,
        }
    }
}

/// What a command's `run` works against (see the [module](self) docs).
pub struct Tx<'a> {
    pub(crate) history: Option<&'a crate::history::History>,
    pub(crate) tool: &'static str,
    pub(crate) status: Status,
    pub(crate) map: Option<Map>,
    pub(crate) view: ViewId,
    pub(crate) fonts: &'static fantasymapcraft_derive::Fonts,
    pub(crate) look: Option<&'a Look>,
    pub(crate) packs: &'a [Arc<Pack>],
    /// The packs whose things a list does not offer ([`crate::Session::set_not_offered`]).
    pub(crate) not_offered: &'a crate::NotOffered,
    pub(crate) cancel: &'a CancelToken,
    pub(crate) progress: &'a dyn Progress,
    pub(crate) edit: Option<Staging>,
    /// A job's memory: what admission granted (§3.3).
    pub(crate) job: Option<JobMemory>,
    /// How strokes are evaluated, for an edit ([`crate::stroke`]); `None` for queries and jobs.
    pub(crate) strokes: Option<&'a dyn crate::stroke::StrokeEvaluator>,
    /// The most bytes an edit's records may take in the journal ([`crate::Session::with_edit_limit`]).
    pub(crate) edit_limit: usize,
    /// The session's prefix checkpoints of its land objects, for an edit (P1b-O5b).
    pub(crate) ladders: Option<&'a BTreeMap<ObjectId, Checkpoints>>,
    /// A deep edit's replay, once done (P1b-T3).
    pub(crate) deep: Option<&'a crate::stroke::deep::DeepDone>,
    /// A deep edit's progress and Cancel, once its admission made them (review of T3).
    pub(crate) deep_progress: Option<&'a Arc<crate::stroke::EditProgress>>,
    /// Who times an edit's checks ([`Phase::Object`]), if anyone.
    pub(crate) watch: Option<Arc<dyn PhaseWatch>>,
    /// The look `map.new` gives a new map ([`crate::looks::NewLook`]), for an edit.
    pub(crate) new_look: Option<crate::looks::NewLook>,
    /// For a query that draws ([`Effects::DRAWS`](crate::Effects::DRAWS)): the bytes the session's budget leaves free, or why
    /// that is not known.
    pub(crate) room: Option<Result<u64, ToolError>>,
}

/// `patch`, made in this process and for `map`, applied to it: of a painted stack it changes only
/// what it changes is checked ([`Map::with_object_edited`], where `map` being a `Map` is what says
/// the old stack is valid). A patch read back from a journal is applied whole
/// ([`Patch::apply`], in recovery).
pub(crate) fn apply_live(
    patch: &Patch,
    map: Option<&Map>,
    bk: &mut Bookkeeping,
    watch: Option<&Arc<dyn PhaseWatch>>,
) -> Result<Map, fantasymapcraft_format::FormatError> {
    patch.apply_with(map, bk, &mut |map, id, content, bk| {
        let _checked = phases::within(watch, Phase::Object);
        map.with_object_edited(id, content, bk, &mut CheckWork::default())
    })
}

/// What a job was admitted for: `admitted` bytes counted before it ran (the display list and what
/// it is prepared into, from the map's measured size), and `allowance` bytes free beside them for
/// the drawing it plans itself (a PNG's bands).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct JobMemory {
    pub admitted: u64,
    pub allowance: u64,
}

/// Why nothing is drawn to answer a query: the session's memory is taken.
pub const NO_ROOM: &str = "the map's undo history and other work leave too little memory free to work it out";

impl Tx<'_> {
    /// Retained committed edit history for a session query; absent for edits and jobs.
    pub fn history(&self) -> Option<&crate::history::History> {
        self.history
    }

    /// A job's admitted memory; `None` outside a job.
    pub fn job_memory(&self) -> Option<JobMemory> {
        self.job
    }

    /// The budget of one display list a query works out to answer ([`Effects::DRAWS`](crate::Effects::DRAWS)): the usual, or
    /// as many steps as there is room for in the memory the session has free, since a list charges a step for every item and
    /// vertex before it holds it. Refused when there is none, or the session could not be measured. The session does nothing
    /// else until the query has answered, so nothing else takes that room: the query drops one list before it makes the next.
    /// Outside such a query the usual.
    pub fn drawing_budget(&self) -> Result<fantasymapcraft_derive::Budget, ToolError> {
        let usual = fantasymapcraft_derive::Budget::default();
        let Some(room) = &self.room else { return Ok(usual) };
        let steps = crate::tools::export::list_steps(room.clone()?);
        fantasymapcraft_derive::Budget::new(steps.min(usual.steps())).map_err(|_| ToolError::Failed(fantasymapcraft_base::Message::new(NO_ROOM)))
    }

    /// The most bytes an edit's records may take in the journal (its patches, each whole or in
    /// parts): [`crate::EDIT_LIMIT`] or the session's lower limit. An edit that knows its records
    /// are large (a deletion's undo, a stroke's object) refuses past it when it is staged.
    pub fn edit_limit(&self) -> usize {
        self.edit_limit
    }

    /// The id of the command being run.
    pub fn tool(&self) -> &'static str {
        self.tool
    }

    /// The map as the command sees it (a query: the newest view; an edit: the view beneath it
    /// with what it has staged), or [`ToolError::NoMap`].
    pub fn map(&self) -> Result<&Map, ToolError> {
        self.map.as_ref().ok_or(ToolError::NoMap)
    }

    /// The look the map is drawn in ([`crate::looks::drawn`]: its own, or the session's), or
    /// [`ToolError::NoLook`] when there is none or it draws another kind of map.
    pub fn look(&self) -> Result<&Look, ToolError> {
        let kind = self.map.as_ref().map(Map::kind);
        crate::looks::drawn(self.map.as_ref(), self.packs, self.look).filter(|l| kind.is_none_or(|k| l.mode == mode_of(k))).ok_or(ToolError::NoLook)
    }

    /// Host-supplied fonts shared by the session’s drawing commands.
    pub fn fonts(&self) -> Result<&'static fantasymapcraft_derive::Fonts, fantasymapcraft_derive::DeriveError> {
        Ok(self.fonts)
    }

    /// The packs the session has loaded.
    pub fn packs(&self) -> &[Arc<Pack>] {
        self.packs
    }

    /// The packs the session has loaded, with which of them are offered: for a command that takes something from a pack it is given by name, and
    /// for a list. What a map is drawn from does not go by it.
    pub fn loaded(&self) -> crate::Loaded<'_> {
        crate::Loaded { packs: self.packs, not_offered: self.not_offered }
    }

    /// The packs the map the command sees pins, exactly (`derive::pinned_packs`); none without a
    /// map.
    pub fn pinned_packs(&self) -> Vec<PackKey> {
        self.map.as_ref().map(fantasymapcraft_derive::pinned_packs).unwrap_or_default()
    }

    /// The recipe `brush` names for the map the command sees: `pack::resolve_brush` over the
    /// session's packs, the map's pinned packs first (CO2 plan §2.1). Refused, with why, when no
    /// pack has it at its version or the candidate packs define it differently.
    pub fn brush_recipe(&self, brush: &BrushRef) -> Result<&Recipe, ToolError> {
        crate::stroke::recipe(self.packs, &self.pinned_packs(), brush)
    }

    /// As [`Tx::brush_recipe`], for a new stroke.
    pub(crate) fn new_brush_recipe(&self, brush: &BrushRef) -> Result<&Recipe, ToolError> {
        crate::stroke::new_recipe(self.map()?, self.packs, brush)
    }

    /// The bounds of everything a move of `painted` must keep on the map: what it stores
    /// ([`Painted::extent`]) and its strokes' bodies, which an edit of an older stroke makes again,
    /// also where the land no longer shows them (an eraser's, or under one). Of a stroke whose
    /// brush no pack here has, only its knots count: land that needs a missing pack can still be
    /// moved, and an edit of an older stroke that then finds no room is refused, changing nothing.
    pub fn painted_extent(&self, painted: &Painted) -> Option<GridRect> {
        let map = self.map.as_ref()?;
        let min_feature = fantasymapcraft_base::Mu(map.meta().min_feature_mu);
        let bounds = |r: &Ribbon| crate::stroke::body_bounds(r, self.brush_recipe(&r.brush).ok()?, min_feature);
        crate::stroke::extent(painted, map.meta().limits.max_extent_quanta(), bounds)
    }

    /// The view the command reads: its results are tagged with it.
    pub fn view(&self) -> ViewId {
        self.view
    }

    pub fn cancel(&self) -> &CancelToken {
        self.cancel
    }

    pub fn progress(&self) -> &dyn Progress {
        self.progress
    }

    fn staging(&mut self) -> Result<&mut Staging, ToolError> {
        self.edit.as_mut().ok_or(ToolError::internal("A query tried to change the map."))
    }

    /// The edit's transaction.
    pub fn tx_id(&self) -> Result<TxId, ToolError> {
        self.edit.as_ref().map(|s| s.tx).ok_or(ToolError::internal("A query has no transaction."))
    }

    /// The seed this edit uses where it is given none: from the map seed and the transaction
    /// (§2.4), so a preview and its commit agree.
    pub fn transaction_seed(&self) -> Result<Seed, ToolError> {
        Ok(Seed::for_transaction(self.map()?.meta().seed, self.tx_id()?))
    }

    /// The identity and default seed of a map this edit creates: from the session's nonce and the
    /// transaction, never from a clock.
    pub fn new_map_identity(&self) -> Result<(MapId, Seed), ToolError> {
        let s = self.edit.as_ref().ok_or(ToolError::internal("A query has no transaction."))?;
        let mut h = Hasher::new_derive_key(NEW_MAP_CONTEXT);
        h.update(&s.nonce).update(&s.tx.get().to_le_bytes());
        let mut out = [0u8; 24];
        h.finalize_xof(&mut out);
        let (id, seed) = out.split_at(16);
        let id: [u8; 16] = id.try_into().map_err(|_| ToolError::internal("A map id has 16 bytes."))?;
        let seed: [u8; 8] = seed.try_into().map_err(|_| ToolError::internal("A seed has 8 bytes."))?;
        Ok((MapId::from_bytes(id), Seed(u64::from_le_bytes(seed))))
    }

    /// The map with the core layer `core`, which a map gets with the edit that first needs it (docs/map-format.md §5.2): where it lacks the
    /// layer an edit adds it here, as a step of its own before what goes in it, and a query answers as if it were there, empty. The edit's ids
    /// count it ([`core_ids`]). A layer of another kind of map is left to the edit to refuse.
    pub fn map_with(&mut self, core: CoreKind) -> Result<Map, ToolError> {
        let map = self.map()?;
        if !map.lacks_core(core) {
            return Ok(map.clone());
        }
        if self.edit.is_some() {
            let id = LayerId(self.allocate()?);
            self.apply(Patch::CoreAdd { core, id })?;
            return Ok(self.map()?.clone());
        }
        // Past every id the map uses, so it names nothing there is.
        let past = map.max_id().map_or(1, |id| id.raw().saturating_add(1));
        let id = ObjectId::from_raw(past).ok_or(ToolError::internal("A map uses its last id."))?;
        map.with_core(core, LayerId(id)).map_err(|e| ToolError::from_explain(&e))
    }

    /// The next id of the block reserved at admission; refused past it (the spec's read/write set
    /// declares how many ids it takes).
    pub fn allocate(&mut self) -> Result<ObjectId, ToolError> {
        let s = self.staging()?;
        if s.cursor >= s.end {
            return Err(ToolError::internal("The command needs more ids than it reserved."));
        }
        let id = ObjectId::from_raw(s.cursor).ok_or(ToolError::internal("Id 0 was reserved."))?;
        s.cursor += 1;
        Ok(id)
    }

    /// A provisional derived id: the `ordinal`th thing this transaction derives from `cause`,
    /// re-keyed to `ObjectId::derived(cause, CommandId, ordinal)` when the transaction enters
    /// `Committing` (§2.4).
    pub fn provisional_id(&mut self, cause: ObjectId, ordinal: u64) -> Result<ObjectId, ToolError> {
        let s = self.staging()?;
        if s.provisional.iter().any(|p| p.cause == cause && p.ordinal == ordinal) {
            return Err(ToolError::internal("A provisional id was derived twice."));
        }
        let id = rekey::provisional_id(cause, s.tx, ordinal);
        s.provisional.push(Provisional { cause, ordinal, id });
        Ok(id)
    }

    /// Stages `patch`: applied to the map at once through `doc`'s checked edits, refused as the
    /// edit would be.
    pub fn apply(&mut self, patch: Patch) -> Result<(), ToolError> {
        let map = self.map.take();
        let s = match self.edit.as_mut() {
            Some(s) => s,
            None => {
                self.map = map;
                return Err(ToolError::internal("A query tried to change the map."));
            }
        };
        match apply_live(&patch, map.as_ref(), &mut s.bk, self.watch.as_ref()) {
            Ok(next) => {
                s.writes.extend(&rekey::writes(&patch, map.as_ref()));
                s.patches.push(patch);
                self.map = Some(next);
                // With no block (`end` 0) the allocator is exhausted, so nothing was allocated.
                if s.end > 0 {
                    s.cursor = s.cursor.max(s.bk.ids.floor());
                    if s.cursor > s.end {
                        return Err(ToolError::internal("The command needs more ids than it reserved."));
                    }
                }
                Ok(())
            }
            Err(e) => {
                self.map = map;
                Err(ToolError::from_explain(&e))
            }
        }
    }

    /// Applies `patches` one after the other, as [`Tx::apply`] each, symbols that follow one another put on the map together
    /// ([`Patch::apply_all`]).
    pub fn apply_all(&mut self, patches: Vec<Patch>) -> Result<(), ToolError> {
        let Some(map) = self.map.clone() else { return patches.into_iter().try_for_each(|p| self.apply(p)) };
        let watch = self.watch.clone();
        let s = self.staging()?;
        let mut put = |map: &Map, id, content, bk: &mut Bookkeeping| {
            let _checked = phases::within(watch.as_ref(), Phase::Object);
            map.with_object_edited(id, content, bk, &mut CheckWork::default())
        };
        let mut writes = Keys::NONE;
        if !patches.iter().all(|p| matches!(p, Patch::ObjectInsert { .. })) {
            // What another writes hangs on the map before it.
            return patches.into_iter().try_for_each(|p| self.apply(p));
        }
        for p in &patches {
            writes.extend(&rekey::writes(p, Some(&map)));
        }
        let next = Patch::apply_all(&patches, &map, &mut s.bk, &mut put).map_err(|e| ToolError::from_explain(&e))?;
        s.writes.extend(&writes);
        s.patches.extend(patches);
        if s.end > 0 {
            s.cursor = s.cursor.max(s.bk.ids.floor());
            if s.cursor > s.end {
                return Err(ToolError::internal("The command needs more ids than it reserved."));
            }
        }
        self.map = Some(next);
        Ok(())
    }

    /// Names an id the edit made, for its outcome (re-keyed with the map when provisional).
    pub fn report_id(&mut self, name: &'static str, id: ObjectId) -> Result<(), ToolError> {
        self.staging()?.reported.push((name, id));
        Ok(())
    }

    /// The seed the edit resolved, for its outcome.
    pub fn report_seed(&mut self, seed: Seed) -> Result<(), ToolError> {
        self.staging()?.seed = Some(seed);
        Ok(())
    }

    /// What History and an undo call this edit instead of its command's title: "Paint water" where the command paints several things. English,
    /// a translation key as titles are.
    pub fn call_it(&mut self, step: &'static str) -> Result<(), ToolError> {
        self.staging()?.step = Some(step);
        Ok(())
    }

    /// Says that the edit changes only by what name the map calls what it shows, so everything stands, is as large and is drawn
    /// as before: no dependent is due for it ([`crate::dependents`]), and what one has left undone stays so.
    pub fn changes_nothing_drawn(&mut self) -> Result<(), ToolError> {
        self.staging()?.still = true;
        Ok(())
    }

    /// Records that staging read `keys` beyond the command's declared reads (what it discovered
    /// in the map, such as the other objects a stroke writes): a rebase stages it again when any
    /// of them changes, instead of re-applying its patches.
    pub(crate) fn read(&mut self, keys: &Keys) -> Result<(), ToolError> {
        self.staging()?.reads.extend(keys);
        Ok(())
    }

    /// The prefix checkpoints the session keeps for land object `object` (P1b-O5b), for a deep
    /// edit of its stack (`stroke::edit_entry`): those this edit handed back already
    /// ([`Tx::keep_checkpoints`]), else a copy of the session's (sharing their outlines), else none
    /// yet over `base` (the object's settled base outline, or the empty outline).
    pub fn checkpoints(&self, object: ObjectId, base: &Outline) -> Checkpoints {
        let staged = self.edit.as_ref().and_then(|s| {
            s.ladders.iter().rev().find_map(|l| match l {
                LadderStep::Edited { object: o, checkpoints } if *o == object => Some(checkpoints.clone()),
                _ => None,
            })
        });
        staged.or_else(|| self.ladders.and_then(|l| l.get(&object)).cloned()).unwrap_or_else(|| Checkpoints::new(base))
    }

    /// Hands back `checkpoints` of land object `object`, brought up to the stack this edit leaves
    /// (`stroke::edit_entry`): the session keeps them once the edit commits, and drops them if it
    /// is withdrawn or fails.
    pub fn keep_checkpoints(&mut self, object: ObjectId, checkpoints: Checkpoints) -> Result<(), ToolError> {
        self.staging()?.ladders.push(LadderStep::Edited { object, checkpoints });
        Ok(())
    }

    /// Records that a land stroke appended an entry on top of `object`'s stack, its body made from
    /// what `context` keys (`stroke::edit::body_context`).
    pub(crate) fn appended_land(&mut self, object: ObjectId, context: [u8; 32]) -> Result<(), ToolError> {
        self.staging()?.ladders.push(LadderStep::Appended { object, context });
        Ok(())
    }

    /// Marks a sealed stroke as staged without its stored result: the session does not commit it
    /// until the scheduler has computed `awaiting` ([`crate::stroke`]).
    pub(crate) fn await_evaluation(&mut self, awaiting: crate::stroke::Awaiting) -> Result<(), ToolError> {
        self.staging()?.awaiting = Some(Arc::new(crate::stroke::Waiting::Stroke(Box::new(awaiting))));
        Ok(())
    }

    /// Marks a deep edit as staged without its replay (P1b-T3): the session does not commit it
    /// until the scheduler, or its commit, has replayed the stack; it stays `Sealed` meanwhile.
    pub(crate) fn await_deep(&mut self, awaiting: crate::stroke::deep::DeepAwaiting) -> Result<(), ToolError> {
        self.staging()?.awaiting = Some(Arc::new(crate::stroke::Waiting::Deep(Box::new(awaiting))));
        Ok(())
    }

    /// The replay of this deep edit, once the scheduler or its commit has done it; `None` before.
    pub(crate) fn deep_result(&self) -> Option<&crate::stroke::deep::DeepDone> {
        self.deep
    }

    /// The progress and Cancel of this deep edit: those its admission made, kept through every
    /// staging after (a rebase stages it with a token of its own), else new ones linked to this
    /// call's cancel token.
    pub(crate) fn deep_progress(&self) -> Arc<crate::stroke::EditProgress> {
        self.deep_progress.cloned().unwrap_or_else(|| Arc::new(crate::stroke::EditProgress::linked(self.cancel.clone())))
    }

    /// The refusal of a command that cannot change anything yet: [`ToolError::NotYet`] with its
    /// partial status's reason.
    pub fn cannot_edit_yet(&self) -> ToolError {
        let what = match self.status {
            Status::Partial { what } => what,
            Status::Ready => "This command cannot change anything yet.",
        };
        ToolError::NotYet { tool: self.tool, what }
    }
}

/// An allocator for staging from `first`: the block reserved at admission, or none.
pub(crate) fn scratch_allocator(first: Option<u64>) -> IdAllocator {
    // With no block, every allocation fails: the floor is past the allocated namespace.
    IdAllocator::from_floor(first.unwrap_or(u64::MAX))
}
