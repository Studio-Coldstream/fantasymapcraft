//! Deep edits of a land stack (P1b-O5a, D124): an entry below the top deleted, or replaced by a
//! restyle that changes its body or a reshape, as an **exact ordered replay**.
//!
//! **The rule.** The stored outline after a deep edit is the fold of the base and the edited
//! entries, in stack order, by the stack rule the commit uses ([`crate::stack_apply`]): bit for bit
//! the outline a fresh fold of the edited stack gives, owner intervals included. Nothing is recomputed "around" the edit. The fold rounds every crossing to the grid,
//! so a deep edit can shift coast far from the edited body by a quantum, where a later entry cuts
//! edges the edit changed (`jobs/notes-o5.md`, "Evidence"); every such change is reported
//! ([`Edited::changed`]) so that what is derived from it is redone. A replay starts from the
//! highest valid prefix checkpoint below the edited entry ([`Checkpoints`]), else from the base.
//!
//! **Not a replay.** A restyle that keeps the body (a seed, or edge terms only, the same nib and
//! size: the caller compares the bodies) changes no stored geometry and no owner: the spans name
//! the entry's id and its body's segments, both kept. [`deep_edit`] gives the outline it was
//! handed back, the same allocation, and the bounds of the coast the entry owns
//! ([`owner_bounds`]), where its derived edge changes.
//!
//! **Entries by kind.** The replay folds [`StackOp`]s, not entries: a caller turns each entry
//! into its operation (a ribbon's dry body needs its brush, which this crate is not given; the
//! engine's `stroke::apply_entry` does it for appends). A new kind of entry (a push, R3.10) is a new
//! variant with its own application.
//!
//! **Ids.** Entry ids only: a replacement keeps the entry's id and its place, a deletion drops it
//! (and its spans with the replay). Region and ring ids are not stored (#244).
//!
//! **Through the cells** (D146). The replay builds the cell index of its start (the checkpoint, or
//! the base) once ([`crate::region_cells`], linear in it) and applies every entry from there to the
//! top in the cells its body touches ([`crate::stack_apply_in`], which equals the whole-ring path
//! bit for bit, owners included, since #263). A step the cells cannot take ([`crate::Whole`]) goes
//! through the whole outline inside it, and the index is carried to its result (built again once
//! for an outline awaiting the pairing rule); only that step costs the coast. Every entry is still
//! applied, in order: none is skipped for lying far from the edit (D124). [`ReplayWork`] says
//! which way each went.
//!
//! **Under a cap** (#271b) the index holds at most what the step's cap leaves beside what the
//! replay holds: `geom` checks every growth of it (its build included) before it allocates. The
//! cells yield to today's path: an index that cannot be built, a growth or a step's boolean past
//! the room, any refusal of a step in the cells, or an index the replay cannot hold beside a
//! step's outline drops the index, and that step and the rest go through the whole ring with the
//! room they have without one. Before copying, that path charges its input maps and owner
//! spans; after the capped boolean, it charges its output maps and outline before building them
//! (#418). The boolean and the maps run in separate phases, both beside the input copy.
//! So the cells never refuse an edit the whole ring takes; a refusal is
//! the whole ring's, a clean `TooMuchMemory` against the operation's cap. The index and a step
//! through the whole ring are held at once only where both fit (D146 PR 2): a step the cells
//! cannot take goes whole beside the index only if its copy and the larger of its bound and the
//! stack rule's maps ([`crate::WHOLE_STEP_PER_VERTEX`]) fit what the index leaves, and the index
//! is carried to its result only within its cap less the result's new nodes; else the index is
//! dropped, the step goes whole, and the index is built again before the next. A first step whose
//! body outnumbers the outline beneath (a coast's own fill over the empty base) goes whole before
//! the index is built, of its result.
//!
//! **Cost.** The index's build, then per entry from the start to the top the cells its body
//! touches, then an optional pass that shares the result's chunks with the outline before
//! ([`Outline::reshare_within`]) and one comparison through what they share. The build and the share
//! are linear in the coast; the steps grow with the entries above the start, not with the coast. A
//! deep edit shows progress and can be cancelled (D66), and §5 records its times (D124).

use fantasymapcraft_base::blake3::Hasher;
use fantasymapcraft_base::{Limits, ObjectId};
use fantasymapcraft_brush::ALGORITHM_VERSION;
use std::collections::BTreeSet;

use fantasymapcraft_brush_model::outline::{CompareWork, NodeVisit, RingRun};
use fantasymapcraft_brush_model::{Entry, Mode, Outline, Owner};
use fantasymapcraft_geom::{CellSize, GeomError, GridPoint, GridRect, MultiPolygon};

use fantasymapcraft_brush::BrushError;

use crate::cells::{CELL_LOG2, CellWork, Stepped, index_region_copy, region_cells_capped, region_copy, replay_in};
use crate::stack::RegionBudget;
use fantasymapcraft_brush_model::outline::OutlineCells;

/// One operation of a stack, bottom first: what an entry does to the outline beneath it.
#[derive(Clone, Copy, Debug)]
pub enum StackOp<'a> {
    /// An entry with a body (a ribbon's dry body, a polygon fill's polygon) united with the outline
    /// or taken from it, owned by the entry `owner`, within `budget` (as its append was). Under a
    /// byte cap (`budget.boolean.max_bytes` other than `u64::MAX`, #271b) the cap is what the replay
    /// may hold at this step, its boolean included: the step's boolean is given what is left of it
    /// once what the replay holds before the step is counted, and refused past it before it
    /// allocates, as `geom`'s `TooMuchMemory` with the step's need (what the replay held before
    /// it, and the boolean's bound or edge term) against this cap.
    Body { body: &'a MultiPolygon, mode: Mode, owner: ObjectId, budget: RegionBudget },
}

impl StackOp<'_> {
    /// The entry it belongs to.
    pub fn owner(&self) -> ObjectId {
        match self {
            StackOp::Body { owner, .. } => *owner,
        }
    }

    /// The body's vertices: its edges over all its rings, the segments a span may name.
    pub(crate) fn vertices(&self) -> u64 {
        match self {
            StackOp::Body { body, .. } => body.rings().map(|r| r.points().len() as u64).sum(),
        }
    }

    /// The byte cap of the step it is in a replay (`u64::MAX`: none).
    fn max_bytes(&self) -> u64 {
        match self {
            StackOp::Body { budget, .. } => budget.boolean.max_bytes,
        }
    }

    /// The operation applied to `outline` through the whole ring, its copy, boolean,
    /// owner maps and sharing build capped at `room` bytes (`u64::MAX`: no cap).
    fn apply(&self, outline: &Outline, limits: &Limits, room: u64) -> Result<Outline, BrushError> {
        match self {
            StackOp::Body { body, mode, owner, budget } => {
                let mut budget = *budget;
                budget.boolean.max_bytes = room;
                Ok(crate::stack::replay_whole(outline, body, *mode, *owner, limits, &budget)?.outline)
            }
        }
    }

    /// The operation applied to `cells`' outline in the cells its body touches, capped at `room`
    /// bytes (`u64::MAX`: no cap), `cells` then describing the result unless the step yields
    /// ([`Stepped`]).
    fn apply_in(&self, cells: &mut OutlineCells, limits: &Limits, room: u64) -> Result<Stepped, BrushError> {
        match self {
            StackOp::Body { body, mode, owner, budget } => {
                let mut budget = *budget;
                budget.boolean.max_bytes = room;
                replay_in(cells, body, *mode, *owner, limits, &budget)
            }
        }
    }

    /// Whether `self` and `other` do the same to any outline: the same kind, owner, mode and body,
    /// bit for bit (the budget only decides what is refused).
    fn same_effect(&self, other: &StackOp<'_>) -> bool {
        match (self, other) {
            (StackOp::Body { body: a, mode: ma, owner: oa, .. }, StackOp::Body { body: b, mode: mb, owner: ob, .. }) => oa == ob && ma == mb && a == b,
        }
    }

    /// Its part of a stack key by what it is: its kind, owner, mode and body, for a caller whose
    /// operations are what it keys them by ([`deep_edit`], [`Checkpoints::appended`]; a host that
    /// keys its entries by their content uses [`deep_edit_keyed`] instead). Linear in the body.
    pub fn key(&self) -> OpKey {
        let mut h = Hasher::new();
        h.update(b"fantasymapcraft region operation by body");
        self.hash_into(&mut h);
        h.finalize()
    }

    /// The operation's part of a stack key: its kind, owner, mode and body.
    fn hash_into(&self, h: &mut Hasher) {
        match self {
            StackOp::Body { body, mode, owner, .. } => {
                h.update(b"body");
                h.update(&owner.raw().to_le_bytes());
                h.update(&[u8::from(*mode == Mode::Remove)]);
                hash_region(h, body);
            }
        }
    }
}

fn hash_region(h: &mut Hasher, region: &MultiPolygon) {
    h.update(&(region.rings().count() as u64).to_le_bytes());
    for ring in region.rings() {
        h.update(&(ring.points().len() as u64).to_le_bytes());
        for p in ring.points() {
            h.update(&p.x.to_le_bytes()).update(&p.y.to_le_bytes());
        }
    }
}

/// What a set holds of its base outline to name it ([`Checkpoints::key_of`]): none of an empty one.
fn held_base(base: &Outline) -> Option<Outline> {
    (!base.is_empty()).then(|| base.clone())
}

/// A stack's key up to some length: a hash of the algorithm's version, the base, and each
/// operation's key ([`OpKey`]) in order. Equal keys mean equal folds.
pub type StackKey = [u8; 32];

/// One operation's part of a stack key (D146 PR 3): equal parts must mean operations that do the
/// same to any outline (the same owner, mode and body). [`StackOp::key`] keys an operation by
/// what it is; a host may key it instead by what its body is a pure function of (an entry's
/// content, its brush, the map's limits: the engine's), so that it is keyed without being made.
/// Keys are held in memory only, by the host's [`Checkpoints`], never stored.
pub type OpKey = [u8; 32];

/// The key of a stack with no operation over `base`.
pub fn base_key(base: &Outline) -> StackKey {
    let mut h = Hasher::new();
    h.update(b"fantasymapcraft region stack key").update(&ALGORITHM_VERSION.to_le_bytes());
    hash_region(&mut h, &base.to_region());
    for ring in base.spans() {
        for s in ring {
            let owner = match s.interval.owner {
                Owner::Entry(id) => (0u8, id.raw()),
                Owner::BaseRun(id) => (1, id.raw()),
            };
            h.update(&s.from.x.to_le_bytes()).update(&s.from.y.to_le_bytes()).update(&[owner.0]).update(&owner.1.to_le_bytes());
            h.update(&s.interval.segment.to_le_bytes()).update(&s.interval.t[0].to_bits().to_le_bytes()).update(&s.interval.t[1].to_bits().to_le_bytes());
        }
    }
    h.finalize()
}

/// The key of a stack one operation longer than the stack keyed `key`, the operation keyed `op`.
pub fn next_key(key: &StackKey, op: &OpKey) -> StackKey {
    let mut h = Hasher::new();
    h.update(key).update(op);
    h.finalize()
}

/// The key of every prefix of the stack over the base keyed `base` whose operations are keyed
/// `ops`, bottom first: `ops.len() + 1` keys, the base's first.
pub fn prefix_keys(base: StackKey, ops: &[OpKey]) -> Vec<StackKey> {
    let mut keys = Vec::with_capacity(ops.len() + 1);
    keys.push(base);
    let mut key = base;
    for op in ops {
        key = next_key(&key, op);
        keys.push(key);
    }
    keys
}

/// The stored outline after the first `len` operations of a stack, with that prefix's key.
#[derive(Clone, Debug)]
pub struct Checkpoint {
    pub len: usize,
    pub key: StackKey,
    pub outline: Outline,
}

/// Most checkpoints kept for one object: the top, and one for each power-of-two depth below it up
/// to the most entries a stack holds (`brush_model::painted::MAX_ENTRIES`, 4096 = 2¹²).
pub const MAX_CHECKPOINTS: usize = 14;

/// The prefix checkpoints of one object's stack, held by its host (not in the document, the
/// history or the journal). Bounded ([`MAX_CHECKPOINTS`]: the top, and one per band of depth
/// `2ⁱ ≤ d < 2ⁱ⁺¹` below it, the deepest of the band), so a deep edit `d` entries down replays at
/// most about `4·d` of them. Invalidated by an edit below them ([`Checkpoints::invalidate_from`]),
/// by settling and on load (a new set). A checkpoint is used only when its key equals the key of
/// the stack the replay is given ([`deep_edit`] checks it), so a stale one is never used.
///
/// Each checkpoint's outline shares the chunks its later versions did not change; a host counts
/// them by address with its other outlines ([`Checkpoints::outlines`]), and may drop the set at
/// any time ([`Checkpoints::clear`]) at the cost of a longer replay.
#[derive(Clone, Debug)]
pub struct Checkpoints {
    base: StackKey,
    /// The base outline `base` keys, held (a strong reference) so that its allocation names it:
    /// [`Checkpoints::key_of`] gives `base` for that very outline without hashing it again (D146
    /// PR 3). None for the empty outline, which is keyed in constant time.
    base_outline: Option<Outline>,
    /// The key of the whole stack, and its length.
    top: (usize, StackKey),
    /// By length, increasing.
    kept: Vec<Checkpoint>,
    /// The stack its host last brought the set up to, by handle ([`Checkpoints::set_stack`]).
    stack: Option<(Outline, Vec<Entry>)>,
}

impl Checkpoints {
    /// None yet, over `base` (the settled base's outline, or the empty outline).
    pub fn new(base: &Outline) -> Self {
        let key = base_key(base);
        Self { base: key, base_outline: held_base(base), top: (0, key), kept: Vec::new(), stack: None }
    }

    /// The key of the base `base` ([`base_key`]): the set's own when `base` is the very outline the
    /// set was made over (the same allocation, which the set holds, so it cannot have been freed
    /// and reused), else hashed (linear in it).
    pub fn key_of(&self, base: &Outline) -> StackKey {
        match &self.base_outline {
            Some(held) if std::sync::Arc::ptr_eq(base.shared_index(), held.shared_index()) => self.base,
            _ => base_key(base),
        }
    }

    /// The base outline the set holds to name its base by allocation (none for an empty base), for
    /// a host's memory accounting (by address).
    pub fn base_outline(&self) -> Option<&Outline> {
        self.base_outline.as_ref()
    }

    /// Records the stack the set was just brought up to (its appends, a deep edit): its base
    /// outline and its entries, by handle (D146 PR 2). Never read here: a host that cannot hash the
    /// bodies (a reservation made before they are) may take a checkpoint of length `c` as the
    /// prefix of a stack whose first `c` entries are these very handles over the same base
    /// ([`Checkpoints::stack`]). The keys still decide which checkpoint a replay uses.
    pub fn set_stack(&mut self, base: &Outline, entries: &[Entry]) {
        self.stack = Some((base.clone(), entries.to_vec()));
    }

    /// The stack [`Checkpoints::set_stack`] last recorded: its base outline and entries.
    pub fn stack(&self) -> Option<(&Outline, &[Entry])> {
        self.stack.as_ref().map(|(b, e)| (b, e.as_slice()))
    }

    /// After an append of `op` (the stack's new top), whose stored outline is `outline`: it becomes
    /// the top checkpoint, and the rest are thinned. Linear in `op`'s body.
    pub fn appended(&mut self, op: &StackOp<'_>, outline: &Outline) {
        self.appended_keyed(&op.key(), outline);
    }

    /// [`Checkpoints::appended`] for an operation its host keys ([`OpKey`]; D146 PR 3): constant
    /// time.
    pub fn appended_keyed(&mut self, op: &OpKey, outline: &Outline) {
        let key = next_key(&self.top.1, op);
        self.top = (self.top.0 + 1, key);
        self.kept.push(Checkpoint { len: self.top.0, key, outline: outline.clone() });
        self.thin();
    }

    /// Drops every checkpoint that holds operation `k` or one above it (each of length `> k`).
    pub fn invalidate_from(&mut self, k: usize) {
        self.kept.retain(|c| c.len <= k);
        if self.top.0 > k {
            let (len, key) = self.kept.last().map_or((0, self.base), |c| (c.len, c.key));
            self.top = (len, key);
        }
    }

    /// Drops them all (the replay then starts from the base).
    pub fn clear(&mut self) {
        self.kept.clear();
        self.top = (0, self.base);
    }

    /// The checkpoints' outlines, for a host's memory accounting (by address, with its others).
    pub fn outlines(&self) -> impl Iterator<Item = &Outline> {
        self.kept.iter().map(|c| &c.outline)
    }

    /// The checkpoints, by length.
    pub fn kept(&self) -> &[Checkpoint] {
        &self.kept
    }

    /// The length of the stack these were last brought up to ([`Checkpoints::appended`], a deep
    /// edit, or [`Checkpoints::invalidate_from`]): the next append makes a checkpoint one longer.
    pub fn len(&self) -> usize {
        self.top.0
    }

    /// Whether none is kept.
    pub fn is_empty(&self) -> bool {
        self.kept.is_empty()
    }

    /// The highest checkpoint holding at most the first `k` operations.
    fn best(&self, k: usize) -> Option<&Checkpoint> {
        self.kept.iter().rev().find(|c| c.len <= k)
    }

    /// The length of the highest checkpoint holding at most the first `k` operations of the stack
    /// whose prefixes are keyed `prefix` ([`prefix_keys`]) over the base keyed `prefix[0]`, its
    /// key that prefix's; 0 (the base) when none is. Where [`deep_edit_keyed`] can start.
    pub fn start(&self, prefix: &[StackKey], k: usize) -> usize {
        if prefix.first() != Some(&self.base) {
            return 0;
        }
        self.kept.iter().rev().find(|c| c.len <= k && prefix.get(c.len) == Some(&c.key)).map_or(0, |c| c.len)
    }

    /// Drops every checkpoint whose key is not that of the stack's own prefix of its length (the
    /// stack's prefixes keyed `prefix`, [`prefix_keys`]): one made for another stack (an undo, a
    /// redo or another edit since). A key chains its prefix's, so the first that differs and every
    /// longer one go. A set over another base is left as it is (it is not used).
    pub fn keep_prefixes(&mut self, prefix: &[StackKey]) {
        if prefix.first() != Some(&self.base) {
            return;
        }
        let stale = self.kept.iter().find(|c| prefix.get(c.len) != Some(&c.key)).map(|c| c.len);
        if let Some(len) = stale {
            self.invalidate_from(len.saturating_sub(1));
        }
    }

    /// After a replacement of operation `k` that does the same as the operation it replaces (a
    /// restyle that keeps the body): the checkpoints above it hold the folds of the edited stack
    /// too, so they are keyed by its prefixes (`edited`) where they were keyed by the old stack's
    /// (`old`); any other above it goes.
    fn rekeyed(&mut self, k: usize, old: &[StackKey], edited: &[StackKey]) {
        if old.first() != Some(&self.base) {
            return;
        }
        let same = |len: usize, key: &StackKey| old.get(len) == Some(key);
        self.kept.retain(|c| c.len <= k || same(c.len, &c.key));
        for c in self.kept.iter_mut().filter(|c| c.len > k) {
            if let Some(key) = edited.get(c.len) {
                c.key = *key;
            }
        }
        if self.top.0 > k {
            match edited.get(self.top.0) {
                Some(key) if same(self.top.0, &self.top.1) => self.top.1 = *key,
                _ => self.invalidate_from(k),
            }
        }
    }

    /// [`Checkpoints::best`] when these were made over the base keyed `base` (else none).
    pub(crate) fn best_over(&self, base: &StackKey, k: usize) -> Option<&Checkpoint> {
        if *base == self.base { self.best(k) } else { None }
    }

    /// One per band of depth below the top, the deepest; the top itself always.
    fn thin(&mut self) {
        let n = self.top.0;
        let band = |len: usize| match n.saturating_sub(len) {
            0 => 0,
            d => usize::BITS - d.leading_zeros(),
        };
        let mut kept: Vec<Checkpoint> = Vec::with_capacity(self.kept.len());
        for c in self.kept.drain(..) {
            if kept.last().is_some_and(|last: &Checkpoint| band(last.len) == band(c.len)) {
                continue;
            }
            kept.push(c);
        }
        let excess = kept.len().saturating_sub(MAX_CHECKPOINTS);
        kept.drain(..excess);
        self.kept = kept;
    }

    /// After a deep edit at `k` replayed into `edited` (its checkpoints, by length).
    fn replaced(&mut self, k: usize, edited: &Edited) {
        self.invalidate_from(k);
        self.kept.extend(edited.checkpoints.iter().filter(|c| c.len > k).cloned());
        self.kept.sort_by_key(|c| c.len);
        self.top = edited.top;
        self.thin();
    }
}

/// A stack as a deep edit reads it: its base (the settled base's outline, or the empty outline)
/// and its operations, bottom first.
#[derive(Clone, Copy, Debug)]
pub struct StackOps<'a> {
    pub base: &'a Outline,
    pub ops: &'a [StackOp<'a>],
}

/// A stack as [`deep_edit_keyed`] reads it (D146 PR 3): its base, every operation's key bottom
/// first, and the operations from `from` up only (`ops[i]` is operation `from + i`, keyed
/// `keys[from + i]`). Those beneath `from` are not needed: the replay starts from the checkpoint of
/// length `from` ([`Checkpoints::start`]), or `from` is 0.
///
/// `cells` (D146 PR 4): a cell index of a version of the stack's outline, the one its host keeps
/// for the object (by [`crate::region_cells`]'s cell size), or `None`. Given one, the replay carries
/// it to its start by what differs ([`OutlineCells::carry`]) instead of building one, and hands it
/// back carried to the outline it publishes ([`Edited::cells`]). One it cannot use (another cell
/// size, a carry refused within the first step's room, or beneath a first step that goes through
/// the whole ring before any index is built, as without one) is dropped, and the replay builds its
/// own as it does without one; so is one a step drops (a step through the whole ring it does not fit
/// beside, a growth past the room), which is built again before the next step. The index the replay
/// holds at the end comes back, whichever it is: the one handed, one built in its place, or, with
/// none handed over, the one it built of its start (#341), a fresh index of the result either way;
/// but only where it fits through the final sharing within the last step's cap (what that step
/// held, the index with it, and [`SHARE_PER_VERTEX`] a vertex of the result; with no step, a delete
/// of the top entry from the checkpoint beneath it, what it holds after the carry, within the
/// deleted operation's cap). Otherwise it is dropped before the sharing.
#[derive(Clone, Debug)]
pub struct KeyedOps<'a> {
    pub base: &'a Outline,
    pub keys: &'a [OpKey],
    pub from: usize,
    pub ops: &'a [StackOp<'a>],
    pub cells: Option<OutlineCells>,
}

/// The stack a keyed settle reads ([`settle_keyed`](crate::settle_keyed)): its operations from the
/// bottom up to at least the prefix to settle, and their keys.
#[derive(Clone, Copy, Debug)]
pub struct SettleOps<'a> {
    pub keys: &'a [OpKey],
    pub ops: &'a [StackOp<'a>],
}

/// A deep edit of the entry at index `k` of a keyed stack ([`deep_edit_keyed`]): as [`DeepEdit`],
/// a replacement with its key.
#[derive(Clone, Copy, Debug)]
pub enum KeyedEdit<'a> {
    Delete,
    Replace(StackOp<'a>, OpKey),
}

/// A deep edit of the entry at index `k` of a stack (bottom first).
#[derive(Clone, Copy, Debug)]
pub enum DeepEdit<'a> {
    /// The entry is taken out of the stack.
    Delete,
    /// The entry is replaced: a restyle or a reshape, the same entry (same owner) with a new
    /// operation. A replacement that does the same as the old one (a restyle that keeps the body)
    /// is not replayed.
    Replace(StackOp<'a>),
}

/// What the set of node addresses a replay holds costs per address, at most: a B-tree of
/// `usize` keys, its nodes at least half full.
const ADDRESS_BYTES: u64 = 32;

/// The final sharing of a deep edit's result with the outline before it
/// estimated per vertex for the host reservation and index-retention heuristic (#341).
/// Actual sharing is optional and charged before allocation by
/// `Outline::reshare_within`, without copying vertices or spans (#419).
pub const SHARE_PER_VERTEX: u64 = 160;

/// How far a replay is: operations applied of those to apply.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Progress {
    pub done: usize,
    pub total: usize,
    /// The bytes the replay holds of its own after this step (P1b-T3): the outline nodes its steps
    /// made that the start (the base, or the checkpoint it began from) does not hold, kept by the
    /// checkpoints it makes and by the step's outline, each node once, by address; the set of those
    /// addresses (`ADDRESS_BYTES` each, at most); its cell index (`OutlineCells::heap_bytes`); and,
    /// for a step that went through the whole outline, the copy of the outline beneath it that its
    /// whole-ring boolean read.
    pub held: u64,
}

/// What a replay's caller says after each step.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Flow {
    Continue,
    Cancel,
}

/// Why a deep edit gave no result. Nothing was changed: the caller's outline and checkpoints are as
/// they were.
#[derive(Clone, Debug, PartialEq)]
pub enum ReplayError {
    /// No entry at that index, or a replacement owned by another entry.
    NoEntry { index: usize },
    /// The operation at `step` (an index of the edited stack) was refused.
    Refused { step: usize, error: BrushError },
    /// The caller cancelled after `step` operations of the edited stack were applied.
    Cancelled { step: usize },
    /// A keyed stack ([`KeyedOps`]) whose operations begin at `from` but no checkpoint of that
    /// length holds its prefix, or whose operations and keys do not make one stack.
    NoStart { from: usize },
}

/// What a deep edit did.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ReplayWork {
    /// The length of the prefix the replay started from (0: the base).
    pub from: usize,
    /// The operations applied.
    pub steps: usize,
    /// Whether a checkpoint was given but its key did not match (it was not used).
    pub stale: bool,
    /// What the comparison with the outline before read (tree nodes and chunks).
    pub compared: u64,
    /// The segments the whole-ring applications read (P1b-O5b, §5's counter): each step that went
    /// through the whole outline reads every edge of the outline beneath, of the body and of the
    /// outline it makes. A step in the cells adds nothing here (its reads are in `cells`).
    pub segments: u64,
    /// The vertices the whole-ring applications made: each such step's outline, summed.
    pub emitted: u64,
    /// The steps that went through the whole outline: all of them without an index, else those the
    /// cells could not take (`cells.why` says why the first did).
    pub whole: u64,
    /// The vertices indexed whole: the start's when its index was built, and the result's of each
    /// step after which the index was built again (`cells.carry.rebuilt`).
    pub indexed: u64,
    /// What the steps in the cells read and made ([`crate::stack_apply_in`]'s counters), summed.
    pub cells: CellWork,
}

/// The result of a deep edit.
#[derive(Clone, Debug)]
pub struct Edited {
    /// The new stored outline, shared with the outline before where final sharing fits.
    /// Otherwise the folded outline as allocated; a restyle keeping the body keeps the old outline.
    pub outline: Outline,
    /// Whether it was replayed (a restyle that keeps the body is not).
    pub replayed: bool,
    /// Where the stored outline differs from the outline before, or, for a restyle that keeps the
    /// body, where the entry's coast is: every edge added, removed or given other spans lies within
    /// one of them, far ones included (see the [module](self) docs). Rectangles, not their union, so
    /// what is derived is redone around each.
    pub changed: Vec<GridRect>,
    pub work: ReplayWork,
    /// Additional working memory charged for final sharing, including what the fold still held.
    /// Zero for a restyle that keeps the body; step peaks are reported through `Progress`.
    /// A bound including scratch, rather than a measured allocator peak.
    pub sharing_bytes: u64,
    /// The cell index the replay held at its end ([`KeyedOps::cells`]: the one the host handed over,
    /// or one it built), describing [`Edited::outline`]: what a fresh [`crate::region_cells`] of it
    /// holds. `None` when the replay could not keep one through the final sharing. A refused or
    /// cancelled edit gives no [`Edited`], so the index is dropped with it: it is never handed back
    /// describing another outline.
    pub cells: Option<OutlineCells>,
    /// Checkpoints made on the way (the band positions of the edited stack), by length.
    checkpoints: Vec<Checkpoint>,
    /// The edited stack's length and key.
    top: (usize, StackKey),
}

/// The bounds of every run of coast `owner` owns in `outline`: one rectangle per span, the piece of
/// its edge it covers (a span runs from its `from` to the next span's, or to the edge's end).
pub fn owner_bounds(outline: &Outline, owner: Owner) -> Vec<GridRect> {
    let mut out: Vec<GridRect> = Vec::new();
    for ring in outline.rings() {
        for (a, b, spans) in ring.edge_spans() {
            for (i, s) in spans.iter().enumerate() {
                if s.interval.owner != owner {
                    continue;
                }
                let end = spans.get(i + 1).map_or(b, |n| n.from);
                let piece = GridRect::new(s.from, end);
                // Adjoining pieces of one edge are one rectangle.
                match out.last_mut() {
                    Some(last) if last.intersects(&piece) && GridRect::new(a, b).intersects(last) => *last = last.including(piece.min()).including(piece.max()),
                    _ => out.push(piece),
                }
            }
        }
    }
    out
}

/// Where `after` differs from `before` ([`Edited::changed`]'s rule, for any two outlines): every
/// edge one has and the other lacks, or has with other spans, lies in one of the rectangles. Found
/// through what they share ([`Outline::compare`]), so the work follows the chunks that differ when
/// `after` was made sharing `before`'s (an edit, an undo to an earlier version); outlines that share
/// nothing give each ring's bounds. `work` counts what the comparison read.
pub fn changed_areas(after: &Outline, before: &Outline, work: &mut u64) -> Vec<GridRect> {
    changed_between(after, before, work)
}

/// Where `after` differs from `before`, through what they share: per changed ring, each stretch of
/// chunks only one of them holds, with the vertices on either side of it (the edges that join it to
/// the shared runs), and each edge that joins two shared runs (a ring can be made of runs both
/// versions hold, joined otherwise) unless the other version joins the same shared run, by its
/// address, to a shared run by an edge of the same ends too: that is the same edge, its spans held
/// by that run, which both versions hold (#513: a small edit of a long coast leaves such joins all
/// along it). Both outlines whole when the comparison is refused.
fn changed_between(after: &Outline, before: &Outline, work: &mut u64) -> Vec<GridRect> {
    let mut w = CompareWork::default();
    let mut out = Vec::new();
    // The edges joining two shared runs, by the address of the run they start in and their ends,
    // in the older version's rings and the newer's.
    let mut joins: [Vec<(usize, GridPoint, GridPoint)>; 2] = [Vec::new(), Vec::new()];
    match after.compare(before, &mut w) {
        Some(c) => {
            let older = c.older_rings().len();
            for (k, ring) in c.older_rings().iter().chain(c.newer_rings()).enumerate() {
                let side = usize::from(k >= older);
                let runs = c.runs(ring, &mut w);
                let n = runs.len();
                let at = |i: usize| runs.get(i % n.max(1));
                let own = |i: usize| matches!(at(i), Some(RingRun::Own(_)));
                let edge = |i: usize| match (at(i + n - 1), at(i)) {
                    (Some(p), Some(q)) => Some(GridRect::new(p.sum().last, q.sum().first)),
                    _ => None,
                };
                if (0..n).all(own) {
                    // Wholly this version's: the ring's bounds.
                    let rect = runs.iter().map(|r| r.sum().bounds.rect()).reduce(|a, b| a.including(b.min()).including(b.max()));
                    out.extend(rect);
                    continue;
                }
                // Start after a shared run, so that every stretch of own chunks is met whole.
                let Some(first) = (0..n).find(|&i| !own(i)) else { continue };
                let mut i = first + 1;
                while i <= first + n {
                    if own(i) {
                        // A stretch of own chunks, and the edges joining it to the runs either side.
                        let mut rect = edge(i);
                        while own(i) {
                            let b = at(i).map(|r| r.sum().bounds.rect());
                            rect = match (rect, b) {
                                (Some(r), Some(b)) => Some(r.including(b.min()).including(b.max())),
                                (r, b) => r.or(b),
                            };
                            i += 1;
                        }
                        if let (Some(r), Some(e)) = (rect, edge(i)) {
                            rect = Some(r.including(e.min()).including(e.max()));
                        }
                        out.extend(rect);
                    } else {
                        // A shared run after another: the edge between them (below).
                        if !own(i + n - 1)
                            && let (Some(p), Some(q)) = (at(i + n - 1), at(i))
                        {
                            joins[side].push((p.addr(), p.sum().last, q.sum().first));
                        }
                        i += 1;
                    }
                }
            }
            // A join only one version has.
            let [old, new] = &mut joins;
            old.sort_unstable();
            new.sort_unstable();
            for (mine, theirs) in [(&*old, &*new), (&*new, &*old)] {
                out.extend(mine.iter().filter(|e| theirs.binary_search(e).is_err()).map(|&(_, p, q)| GridRect::new(p, q)));
            }
        }
        None => out.extend(after.bounds().into_iter().chain(before.bounds())),
    }
    *work = work.saturating_add(w.nodes);
    out
}

/// The deep edit `edit` of the entry at index `k` of `stack`, whose stored outline is `before`
/// (see the [module](self) docs), each operation keyed by what it is ([`StackOp::key`]).
/// `checkpoints` are the stack's (or a new set over its base); a set made over another base is not
/// used, and on success is replaced by one over this base. On success they are brought up to the
/// edited stack, and on any refusal or cancellation they are as they were. `progress` is told
/// after each operation, the last one included, and may cancel at any of them.
///
/// Refused: an index past the stack or a replacement owned by another entry
/// ([`ReplayError::NoEntry`]); an operation the stack rule refuses ([`ReplayError::Refused`],
/// with its index in the edited stack); a cancellation ([`ReplayError::Cancelled`]).
pub fn deep_edit(
    stack: StackOps<'_>,
    k: usize,
    edit: DeepEdit<'_>,
    before: &Outline,
    checkpoints: &mut Checkpoints,
    limits: &Limits,
    progress: &mut dyn FnMut(Progress) -> Flow,
) -> Result<Edited, ReplayError> {
    let StackOps { base, ops } = stack;
    if k >= ops.len() {
        return Err(ReplayError::NoEntry { index: k });
    }
    let keys: Vec<OpKey> = ops.iter().map(StackOp::key).collect();
    let edit = match edit {
        DeepEdit::Delete => KeyedEdit::Delete,
        DeepEdit::Replace(op) => KeyedEdit::Replace(op, op.key()),
    };
    edit_keyed(KeyedOps { base, keys: &keys, from: 0, ops, cells: None }, k, edit, before, checkpoints, limits, progress)
}

/// [`deep_edit`] of a stack whose host keys its operations ([`OpKey`], D146 PR 3: the engine keys
/// an entry by what its body is a pure function of, so it can choose the start and drop stale
/// checkpoints without making any body), given only the operations from `stack.from` up: the
/// replay starts from the checkpoint of that length, which must hold the stack's prefix
/// ([`Checkpoints::start`]), or from the base when it is 0. A replacement that does the same as
/// the operation it replaces (a restyle that keeps the body) is not replayed, and the checkpoints
/// above it are keyed by the edited stack, since they hold its folds too.
///
/// Refused as [`deep_edit`], and with [`ReplayError::NoStart`] when the operations begin above the
/// entry edited, do not reach the top (a replacement that keeps the body reads only its own
/// operation), or begin where no checkpoint holds the prefix.
pub fn deep_edit_keyed(
    stack: KeyedOps<'_>,
    k: usize,
    edit: KeyedEdit<'_>,
    before: &Outline,
    checkpoints: &mut Checkpoints,
    limits: &Limits,
    progress: &mut dyn FnMut(Progress) -> Flow,
) -> Result<Edited, ReplayError> {
    if k >= stack.keys.len() {
        return Err(ReplayError::NoEntry { index: k });
    }
    edit_keyed(stack, k, edit, before, checkpoints, limits, progress)
}

fn edit_keyed(
    stack: KeyedOps<'_>,
    k: usize,
    edit: KeyedEdit<'_>,
    before: &Outline,
    checkpoints: &mut Checkpoints,
    limits: &Limits,
    progress: &mut dyn FnMut(Progress) -> Flow,
) -> Result<Edited, ReplayError> {
    let KeyedOps { base, keys, from, ops, cells } = stack;
    let Some(old) = k.checked_sub(from).and_then(|i| ops.get(i)) else { return Err(ReplayError::NoStart { from }) };
    let mut edited: Vec<StackOp<'_>> = ops.to_vec();
    let mut edited_keys: Vec<OpKey> = keys.to_vec();
    // The keys are seeded from the base given, never from the one the checkpoints were made over:
    // checkpoints of another base are not used, and are replaced by the edit's own.
    let key0 = checkpoints.key_of(base);
    match edit {
        KeyedEdit::Delete => {
            edited.remove(k - from);
            edited_keys.remove(k);
        }
        KeyedEdit::Replace(op, _) if op.owner() != old.owner() => return Err(ReplayError::NoEntry { index: k }),
        KeyedEdit::Replace(op, key) if op.same_effect(old) => {
            // A restyle that keeps the body: nothing stored changes, so nothing is replayed. The
            // checkpoints above the entry hold the edited stack's folds too: keyed by its prefixes.
            if key != keys[k] {
                edited_keys[k] = key;
                checkpoints.rekeyed(k, &prefix_keys(key0, keys), &prefix_keys(key0, &edited_keys));
            }
            let changed = owner_bounds(before, Owner::Entry(old.owner()));
            // The index handed over, carried to the outline before (within the step's room), which
            // is the outline published.
            let cap = op.max_bytes();
            let cells = cells.and_then(|mut c| {
                c.set_cap((cap != u64::MAX).then_some(cap));
                c.carry(before).ok()?;
                (!c.is_spoiled()).then_some(c)
            });
            return Ok(Edited {
                outline: before.clone(),
                replayed: false,
                changed,
                work: ReplayWork::default(),
                sharing_bytes: 0,
                cells,
                checkpoints: Vec::new(),
                top: checkpoints.top,
            });
        }
        KeyedEdit::Replace(op, key) => {
            if let Some(slot) = edited.get_mut(k - from) {
                *slot = op;
            }
            edited_keys[k] = key;
        }
    }
    // A replay reads every operation from `from` up (a replacement that keeps the body, only its
    // own).
    if from.saturating_add(ops.len()) != keys.len() {
        return Err(ReplayError::NoStart { from });
    }
    let ours = key0 == checkpoints.base;
    // From the base, the highest checkpoint at or below the edit (its key checked by the replay);
    // from above it, the checkpoint of that very length.
    let start = match (ours, from) {
        (false, _) => None,
        (true, 0) => checkpoints.best(k),
        (true, f) => checkpoints.kept.iter().find(|c| c.len == f),
    };
    let fold = Fold { keys: &edited_keys, from, ops: &edited, keep_from: usize::MAX };
    // With no step to replay (a delete of the top entry from the checkpoint beneath it), the
    // carry and the sharing are held within the edited operation's cap, as any step's are.
    let Folded { outline, mut work, made, key, mut cells, mut held, cap } = replay(base, fold, start, key0, limits, progress, (cells, old.max_bytes()))?;
    // Share existing immutable chunks: copying the region and spans here used to allocate
    // coast-sized buffers after the last capped step (#419). Charge all sharing scratch first.
    let mut shared = outline.reshare_within(before, cap.saturating_sub(held));
    if shared.is_err() && cells.is_some() {
        held = held.saturating_sub(cells.as_ref().map_or(0, OutlineCells::heap_bytes));
        cells = None;
        shared = outline.reshare_within(before, cap.saturating_sub(held));
    }
    let (outline, sharing) = match shared {
        Ok(shared) => shared,
        // The fold already owns a valid result. Sharing is only an optimisation; a cap
        // that funds the fold need not also fund rebuilding its trees and lookup maps.
        Err(fantasymapcraft_brush_model::BrushModelError::Geom(GeomError::TooMuchMemory { .. })) => (outline, 0),
        Err(error) => return Err(ReplayError::Refused { step: edited_keys.len(), error: error.into() }),
    };
    let changed = changed_between(&outline, before, &mut work.compared);
    // The index the replay held, moved from its result to the same outline as published: the very
    // region in other allocations, so the index is kept as it is (read once against it, never
    // re-indexed; #341: a carry by what they do not share went through every edge of a replay from
    // the base). Should they differ after all, it is carried by what differs, within the last
    // step's room.
    let cells = cells.and_then(|mut c| {
        if c.carry_to_same(&outline).ok()? {
            return (!c.is_spoiled()).then_some(c);
        }
        let w = c.carry(&outline).ok()?;
        work.indexed = work.indexed.saturating_add((outline.vertex_count() as u64).saturating_mul(w.rebuilt));
        work.cells.add_carry(w);
        (!c.is_spoiled()).then_some(c)
    });
    // The top checkpoint is the result as shared, not the replay's own copy of what it left alone.
    let mut made = made;
    if let Some(top) = made.last_mut().filter(|c| c.len == edited_keys.len()) {
        top.outline = outline.clone();
    }
    let done =
        Edited { outline, replayed: true, changed, work, sharing_bytes: held.saturating_add(sharing), cells, checkpoints: made, top: (edited_keys.len(), key) };
    if !ours {
        *checkpoints = Checkpoints { base: key0, base_outline: held_base(base), top: (0, key0), kept: Vec::new(), stack: None };
    }
    checkpoints.replaced(k, &done);
    Ok(done)
}

/// The operations a replay folds: every one's key, and the operations from `from` up (`ops[i]` is
/// operation `from + i`); checkpoints are made at every length from `keep_from` on (settling's
/// candidates, P1b-O6), besides the band positions.
#[derive(Clone, Copy)]
pub(crate) struct Fold<'a> {
    pub keys: &'a [OpKey],
    pub from: usize,
    pub ops: &'a [StackOp<'a>],
    pub keep_from: usize,
}

/// What a [`replay`] gives: the outline, what it did, the checkpoints it made, the stack's key, and
/// the index it holds at the end, describing the outline: the one handed over, or one it built
/// (`None` when it holds none then, or cannot hold it through the final sharing; #341).
pub(crate) struct Folded {
    pub outline: Outline,
    pub work: ReplayWork,
    pub made: Vec<Checkpoint>,
    pub key: StackKey,
    pub cells: Option<OutlineCells>,
    pub held: u64,
    pub cap: u64,
}

/// The ordered fold of `fold` over `base`, from `start` when its key is the key of the stack's
/// prefix of its length: the outline, what it did, the checkpoints at the band positions of the
/// stack and at every length from `fold.keep_from` on, and the stack's key. A fold given only the
/// operations from `fold.from` up must start at or above that ([`ReplayError::NoStart`]
/// otherwise). `cells`, an index handed over, is used as [`KeyedOps::cells`] says, with the cap
/// beside it standing for the first step's where no step runs.
pub(crate) fn replay(
    base: &Outline,
    fold: Fold<'_>,
    start: Option<&Checkpoint>,
    base_key: StackKey,
    limits: &Limits,
    progress: &mut dyn FnMut(Progress) -> Flow,
    (mut cells, no_step_cap): (Option<OutlineCells>, u64),
) -> Result<Folded, ReplayError> {
    let mut work = ReplayWork::default();
    let Fold { keys: op_keys, from, ops, keep_from } = fold;
    let n = op_keys.len();
    if from.saturating_add(ops.len()) != n {
        return Err(ReplayError::NoStart { from });
    }
    // The key of every prefix, so that a checkpoint is checked against the stack it is used on.
    let keys = prefix_keys(base_key, op_keys);
    let (mut at, mut outline) = (0, base.clone());
    if let Some(c) = start {
        if c.len >= from && c.len <= n && keys.get(c.len) == Some(&c.key) {
            (at, outline) = (c.len, c.outline.clone());
        } else {
            work.stale = true;
        }
    }
    if at < from {
        return Err(ReplayError::NoStart { from });
    }
    work.from = at;
    // The band positions of the edited stack: one checkpoint per power-of-two depth.
    let wanted = |len: usize| len > 0 && (n - len).is_power_of_two();
    let mut made = Vec::new();
    // The nodes the replay holds for good (the start's, not charged; then its checkpoints'), and
    // the bytes of those it made.
    let mut kept: BTreeSet<usize> = BTreeSet::new();
    outline.visit_nodes(&mut |n| {
        kept.insert(n.addr());
        NodeVisit::Descend
    });
    let mut kept_bytes = 0u64;
    // The nodes of the outline beneath the next step that the replay made and keeps for no
    // checkpoint: alive while the step runs.
    let mut unkept = 0u64;
    // The cell index of the outline beneath the steps, built before the first step that uses it
    // (D146 PR 2): within what is left of that step's cap beside what the replay holds and the copy
    // of the outline it is built from (`geom` checks every growth before it allocates). Under a
    // cap, a step whose body has more vertices than the outline beneath (a coast's own fill over
    // the empty base) goes through the whole ring first, and the index is built of its result:
    // the larger of the two is held, not both. An index that cannot be built leaves the rest to
    // today's whole-ring path; one dropped because a step through the whole ring did not fit beside
    // it, or could not be carried to its result, is built again after that step.
    // An index handed over (D146 PR 4) is carried to the start instead, within the first step's
    // room (with no step, the cap given for that) beside the set of the start's nodes; one of
    // another cell size, one the carry refuses, or one beneath a first step that goes through the
    // whole ring before any index is built (as above) is dropped, and the replay builds its own as
    // without one.
    // What the replay held at its last step, its index with it, and that step's cap; with no step,
    // what it holds after the carry, within the cap given for that.
    let mut last = (0u64, no_step_cap);
    if let Some(c) = cells.as_mut() {
        let first = ops.get(at - from);
        let cap = first.map_or(no_step_cap, StackOp::max_bytes);
        let beneath = outline.vertex_count() as u64;
        let whole_first = first.is_some_and(|op| cap != u64::MAX && op.vertices() > beneath);
        let set = (kept.len() as u64).saturating_mul(ADDRESS_BYTES);
        let ours = CellSize::new(CELL_LOG2).is_ok_and(|size| c.index().size() == size);
        c.set_cap((cap != u64::MAX).then(|| cap.saturating_sub(set)));
        match (ours && !whole_first).then(|| c.carry(&outline)) {
            Some(Ok(w)) if !c.is_spoiled() => {
                work.indexed = work.indexed.saturating_add(beneath.saturating_mul(w.rebuilt));
                work.cells.add_carry(w);
                last = (set.saturating_add(c.heap_bytes()), cap);
            }
            _ => cells = None,
        }
    }
    let mut build = true;
    for (i, op) in ops.iter().enumerate().skip(at - from) {
        let step = from + i;
        let beneath = outline.vertex_count() as u64;
        let copy = region_copy(outline.vertex_count());
        let set = (kept.len() as u64).saturating_mul(ADDRESS_BYTES);
        let cap = op.max_bytes();
        // What the replay holds as the step starts beside its index, and the room it gives the
        // step: what is left of its operation's cap.
        let others = kept_bytes.saturating_add(unkept).saturating_add(set);
        let room = |before: u64| if cap == u64::MAX { u64::MAX } else { cap.saturating_sub(before) };
        // A refusal for memory says what the step needed against its operation's cap: what the
        // replay held before it, and what the step would have needed.
        let refused = |before: u64, error: BrushError| {
            let error = match error {
                BrushError::Geom(GeomError::TooMuchMemory { needed, .. }) if cap != u64::MAX => {
                    BrushError::Geom(GeomError::TooMuchMemory { needed: before.saturating_add(needed), cap })
                }
                e => e,
            };
            ReplayError::Refused { step, error }
        };
        if cells.is_none() && build && !(cap != u64::MAX && op.vertices() > beneath) {
            build = false;
            let input = index_region_copy(&outline);
            if cap == u64::MAX || input <= room(others) {
                let within = (cap != u64::MAX).then(|| room(others).saturating_sub(input));
                if let Ok(c) = region_cells_capped(&outline, limits, within) {
                    work.indexed = work.indexed.saturating_add(beneath);
                    cells = Some(c);
                }
            }
        }
        // In the cells: the index may grow within the room beside what else the replay holds, and
        // the step's boolean within what is left beside the index. Anything the cells cannot do (a
        // growth or a boolean past the room, or any refusal) drops the index: the step and the rest
        // go through today's whole-ring path with today's room, so the cells never refuse an edit
        // it takes. A step through the whole ring that does not fit beside the index drops it, and
        // the index is built again before the next step.
        let mut whole = true;
        let mut applied = false;
        if let Some(c) = cells.as_mut() {
            c.set_cap((cap != u64::MAX).then(|| cap.saturating_sub(others)));
            let before = others.saturating_add(c.heap_bytes());
            match op.apply_in(c, limits, room(before)) {
                Ok(Stepped::Applied(next, w)) => {
                    outline = next.outline;
                    work.cells.add(&w);
                    work.indexed = work.indexed.saturating_add((outline.vertex_count() as u64).saturating_mul(w.carry.rebuilt));
                    whole = w.whole > 0;
                    applied = true;
                }
                Ok(Stepped::Dropped(next, w)) => {
                    outline = next.outline;
                    work.cells.add(&w);
                    applied = true;
                    cells = None;
                    build = true;
                }
                Ok(Stepped::Yield) => {
                    cells = None;
                    build = true;
                }
                Err(_) => cells = None,
            }
        }
        if !applied {
            let before = others;
            outline = op.apply(&outline, limits, room(before)).map_err(|e| refused(before, e))?;
        }
        work.steps += 1;
        if whole {
            let emitted = outline.vertex_count() as u64;
            work.whole += 1;
            work.segments = work.segments.saturating_add(beneath).saturating_add(op.vertices()).saturating_add(emitted);
            work.emitted = work.emitted.saturating_add(emitted);
        }
        let len = step + 1;
        // What the step's outline holds that the replay did not hold already.
        let mut fresh = 0u64;
        outline.visit_nodes(&mut |node| {
            if kept.contains(&node.addr()) {
                return NodeVisit::Skip;
            }
            fresh = fresh.saturating_add(node.bytes());
            NodeVisit::Descend
        });
        // Under a cap, an index the replay cannot hold beside the step's outline is dropped.
        let mut held = kept_bytes.saturating_add(fresh).saturating_add(set).saturating_add(if whole { copy } else { 0 });
        if let Some(c) = &cells {
            if cap != u64::MAX && held.saturating_add(c.heap_bytes()) > cap {
                cells = None;
            } else {
                held = held.saturating_add(c.heap_bytes());
            }
        }
        last = (held, cap);
        if wanted(len) || len == n || len >= keep_from {
            outline.visit_nodes(&mut |node| if kept.insert(node.addr()) { NodeVisit::Descend } else { NodeVisit::Skip });
            kept_bytes = kept_bytes.saturating_add(fresh);
            made.push(Checkpoint { len, key: keys.get(len).copied().unwrap_or(base_key), outline: outline.clone() });
            unkept = 0;
        } else {
            unkept = fresh;
        }
        // A cancellation is honoured at every step, the last one included: nothing is shared or
        // published after it.
        if progress(Progress { done: len - at, total: n - at, held }) == Flow::Cancel {
            return Err(ReplayError::Cancelled { step: len });
        }
    }
    let key = keys.get(n).copied().unwrap_or(base_key);
    // Whatever index the replay holds now (the one handed over, one built after it was dropped, or
    // one built with none handed over) describes the result and goes back (#341), but only where it
    // can be held through the final sharing: what the last step held, the index with it, and the
    // sharing's new nodes within that step's cap. Otherwise it is dropped here, before the sharing,
    // as an index the replay built was before #341.
    let share = (outline.vertex_count() as u64).saturating_mul(SHARE_PER_VERTEX);
    if last.1 != u64::MAX && last.0.saturating_add(share) > last.1 {
        last.0 = last.0.saturating_sub(cells.as_ref().map_or(0, OutlineCells::heap_bytes));
        cells = None;
    }
    Ok(Folded { outline, work, made, key, cells, held: last.0, cap: last.1 })
}
