//! Dependents (R5 AD1a, D109, D110, D117): objects that re-arrange themselves when what they read
//! changes, in the same transaction and undo step as the edit that changed it.
//!
//! The engine cannot name the crates that know what a dependent is (`tools`, `scatter`): a host
//! gives it a [`Dependents`] ([`crate::Session::with_dependents`], or the [`crate::Registry`] it
//! was assembled with), which says what is due and plans one dependent. The engine owns the
//! timing, the order, the budgets and the reports ([`run`]).
//!
//! **When.** Once, as a transaction commits: in `prepare_front`, on the committed map with the
//! transaction's staged result laid on it, for commands and strokes alike. No earlier edit is
//! still pending there, so what is due is exact. The plan is kept with the transaction and reused
//! if the commit is prepared again (a journal rotation moved its command id): the same patches,
//! re-keyed. Undo, redo and recovery never re-derive: the step's patches are in the edit's group
//! and its history step. A transaction whose commit differs from its staged result rebases the
//! later pending ones, as a re-keyed one does. An edit that only changes by what name the map calls what it shows has none
//! ([`crate::Tx::changes_nothing_drawn`]).
//!
//! **Ids.** Dependents cannot take provisional ids (objects cannot), so every edit but an undo or
//! a redo reserves a fixed block of [`DEPENDENT_IDS`] ids at admission, after its own: a constant,
//! so it holds across every rebase. Dependents take them in order; what is left is skipped. A
//! dependent that needs more than remain is left for another time instead ([`Reason::Ids`]).
//!
//! **Order and depth.** Candidates come in an order the [`Dependents`] gives (sorted
//! topologically, ties by id). One is due when the edit changed what it reads ([`Candidate::direct`])
//! or a dependent it reads changed its shape earlier in the step, or when it says so on the map as they left it
//! ([`Candidate::later`], [`Dependents::due`]: a fill keeps off houses that follow a street); one more than [`MAX_DEPTH`]
//! edges from the edit is switched off ([`Reason::Depth`]), and the members of a cycle and what
//! reads them are switched off together ([`Reason::Cycle`]). A locked one is left as it is and
//! named ([`Reason::Locked`]).
//!
//! **What waits.** One that cannot be planned for want of a drawing whose pack is not here ([`Dependents::waits`]) is never switched
//! off, whatever else is short (the work, its place in a cycle), or a map opened without one of its packs would lose it for good: it
//! stays as it stands, marked as no longer what its last plan gave ([`Dependents::unsettle`]), so the first edit it is due in once the
//! pack is here plans it whole. The outcome lists it every time ([`Reason::Pack`]); the user is told once in a session, and again when
//! the edit asked for just what does not come ([`Waiting`]).
//!
//! **Budgets** (D117 (3)). Deterministic work units, never time: one cumulative [`Work`] allowance
//! ([`WORK_ALLOWANCE`]) over discovery and every plan, charged inside them. Each due dependent is
//! planned whole, then staged only if its forward patches and the undo of the whole edit with it
//! (`format::diff` of the result back to the committed map, as History writes it) both fit the
//! edit's limit and a group's records ([`crate::EditCost`]), the primary edit counted first.
//! Otherwise it is left as it stands and marked to be planned whole another time ([`Reason::Budget`], [`Dependents::leave`]), if the mark
//! fits; if even that does not, the whole edit is refused by name and nothing is committed.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::sync::Arc;

use fantasymapcraft_base::{IdAllocator, Message, ObjectId};
use fantasymapcraft_derive::CancelToken;
use fantasymapcraft_doc::{Bookkeeping, Generations, Map};
use fantasymapcraft_format::Patch;
use fantasymapcraft_pack::Pack;
use serde_json::{Value, json};

mod instances;
pub use instances::InstanceIndex;

use crate::error::ToolError;
use crate::rekey::Remap;
use crate::session::EditCost;

/// The ids every edit but an undo or a redo reserves for its dependents, after its own.
pub const DEPENDENT_IDS: u64 = 16_384;
/// The most edges a due dependent may be from the edit; past it, it is switched off.
pub const MAX_DEPTH: u32 = 4;
/// The work units one step may spend: discovery, the graph, sources read and every plan
/// together (proposed in the design note: eight whole fills of 16,384 instances).
pub const WORK_ALLOWANCE: u64 = 8 * WHOLE_FILL;
/// What one whole fill of the largest size costs, in work units: the lattice cells scatter
/// visits at its default budget, the instances matched, and the sources read.
pub const WHOLE_FILL: u64 = (1 << 18) + 2 * 16_384 + 4096;

/// Why a due dependent was not re-arranged.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Reason {
    /// It, its layer, a group it is in or its core layer is locked: left as it was.
    Locked,
    /// It is in a cycle of dependents, or reads one: switched off.
    Cycle,
    /// It is more than [`MAX_DEPTH`] edges from the edit: switched off.
    Depth,
    /// It needs more ids than the edit's reservation has left: left as it was, to be planned whole another time.
    Ids,
    /// Its work or its patches do not fit what the edit has left: the same.
    Budget,
    /// It could not be planned (its message says why): switched off.
    Failed,
    /// A symbol it places has no drawing here, its pack not being loaded: left as it was, waiting for it.
    Pack,
}

impl Reason {
    /// The reason's machine name.
    pub fn id(self) -> &'static str {
        match self {
            Reason::Locked => "locked",
            Reason::Cycle => "cycle",
            Reason::Depth => "depth",
            Reason::Ids => "ids",
            Reason::Budget => "budget",
            Reason::Failed => "failed",
            Reason::Pack => "pack",
        }
    }
}

/// The step's work so far against its allowance.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Work {
    used: u64,
    allowance: u64,
}

/// Work past the allowance.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OverBudget;

impl Work {
    pub fn new(allowance: u64) -> Work {
        Work { used: 0, allowance }
    }

    /// Charges `units`; refused, charging nothing, past the allowance.
    pub fn charge(&mut self, units: u64) -> Result<(), OverBudget> {
        let used = self.used.saturating_add(units);
        if used > self.allowance {
            return Err(OverBudget);
        }
        self.used = used;
        Ok(())
    }

    pub fn used(&self) -> u64 {
        self.used
    }

    /// What is left.
    pub fn remaining(&self) -> u64 {
        self.allowance.saturating_sub(self.used)
    }
}

/// The ids left for dependents: `[next, end)`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct IdBlock {
    pub next: u64,
    pub end: u64,
}

impl IdBlock {
    /// No ids at all.
    pub const NONE: IdBlock = IdBlock { next: 0, end: 0 };

    pub fn remaining(&self) -> u64 {
        self.end.saturating_sub(self.next)
    }

    /// The `n`th id of the block, if it has one.
    pub fn id(&self, n: u64) -> Option<ObjectId> {
        let raw = self.next.checked_add(n)?;
        (raw < self.end).then(|| ObjectId::from_raw(raw)).flatten()
    }
}

/// A dependent that may be due, in the order the step visits it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Candidate {
    pub id: ObjectId,
    /// The edit changed something it reads.
    pub direct: bool,
    /// The dependents it reads: a change of their shape earlier in the step makes it due.
    pub upstream: Vec<ObjectId>,
    /// The cycle it is in or reads, if any: every candidate of a cycle is switched off together.
    pub cycle: Option<u32>,
    /// It is locked (D54): never touched.
    pub locked: bool,
    /// Discovery ran out of work before it could tell whether it is due: left for another time
    /// ([`Reason::Budget`]), the bounded, conservative answer (D117 (3)).
    pub overflow: bool,
    /// Where the edit changed what it reads (R5 AD1c), for a plan that works there only; `None`:
    /// anywhere. The step plans with `None` whenever a dependent it reads changed its shape
    /// earlier in the step, which no discovery can see.
    pub dirty: Option<Vec<fantasymapcraft_geom::GridRect>>,
    /// What its last plan assumed no longer holds (an unlock: R5 AD1c). Due for nothing else, it
    /// is marked so ([`Dependents::unsettle`]), moving nothing; due, it is planned as usual, which
    /// sees the flag. Never when locked.
    pub stale: bool,
    /// Whether it is due hangs on the map as earlier dependents of the step leave it, or on what discovery cannot read:
    /// the step asks ([`Dependents::due`]) when it comes to it, unless it is due anyway.
    pub later: bool,
}

/// Where a dependent is planned: the map with the edit and every earlier dependent staged.
pub struct PlanAt<'a> {
    /// A step-local membership table, current through earlier accepted plans; absent when not needed.
    pub instances: Option<&'a InstanceIndex>,
    pub map: &'a Map,
    /// The committed map, before the edit.
    pub before: &'a Map,
    pub packs: &'a [Arc<Pack>],
    pub cancel: &'a CancelToken,
}

/// One dependent re-arranged.
#[derive(Clone, Debug, PartialEq)]
pub struct Adapted {
    /// Its patches, in order; the ids its new objects take are the block's first, in order.
    pub patches: Vec<Patch>,
    /// How many of the block's ids it took.
    pub ids: u64,
    /// Whether its own shape changed, so dependents that read it are due.
    pub shape_changed: bool,
    /// What the outcome lists for it.
    pub report: Value,
    /// What the user is told (D117 (4)): nothing for ordinary moves.
    pub notices: Vec<Message>,
}

/// A plan for one dependent.
#[derive(Clone, Debug, PartialEq)]
pub enum Planned {
    Adapted(Adapted),
    /// It cannot be re-arranged; the step switches it off (or leaves it, when locked).
    NotAdapted {
        reason: Reason,
        detail: Option<Message>,
    },
}

/// What a dependent waits for.
#[derive(Clone, Debug, PartialEq)]
pub struct Waits {
    /// The drawing that is not here, and why.
    pub why: Message,
    /// The edit asked for just what does not come: said though it was said before.
    pub asked: bool,
}

/// What is said of dependents that wait: each once in a session, unless the edit asked for what does not come.
#[derive(Clone, Debug, PartialEq)]
pub struct Waiting {
    pub message: Message,
    pub asked: bool,
}

/// What a host's dependents are: see the [module](self) docs.
pub trait Dependents: Send + Sync + fmt::Debug {
    /// The candidates `before` (the committed map) and `after` (it with the edit staged) give, in
    /// the order the step visits them, charging what it reads to `work`. `packs` are those loaded.
    fn discover(&self, before: &Map, after: &Map, packs: &[Arc<Pack>], work: &mut Work) -> Result<Vec<Candidate>, ToolError>;
    /// Candidate `c`'s patches on `at`, with new ids from `ids`, charging `work` inside the
    /// operations it runs; never a refusal of the edit, only of the candidate.
    fn plan(&self, at: &PlanAt<'_>, c: &Candidate, ids: IdBlock, work: &mut Work) -> Planned;
    /// Whether a candidate that is due only perhaps ([`Candidate::later`]) is, on `at`, charging `work`.
    fn due(&self, at: &PlanAt<'_>, c: &Candidate, work: &mut Work) -> bool {
        let _ = (at, c, work);
        false
    }
    /// What due candidate `c` waits for on `at`: a drawing whose pack is not here. Asked before it is planned or switched off.
    fn waits(&self, at: &PlanAt<'_>, c: &Candidate) -> Option<Waits> {
        let _ = (at, c);
        None
    }
    /// The patches that leave dependent `id` of `map` as it stands for `reason`: marked as no longer what its last plan gave where this edit had
    /// no room for it ([`Reason::Budget`], [`Reason::Ids`]), so the next edit it is due in, or a person, has it planned whole; else switched off.
    fn leave(&self, map: &Map, id: ObjectId, reason: Reason) -> Result<Vec<Patch>, ToolError>;
    /// The patches that mark [`Candidate::stale`] dependent `id`, due for nothing else, as no
    /// longer what its last plan gave, moving nothing: none unless a host keeps such a mark. One that waits ([`Reason::Pack`])
    /// is marked so too.
    fn unsettle(&self, map: &Map, id: ObjectId) -> Result<Vec<Patch>, ToolError> {
        let _ = (map, id);
        Ok(Vec::new())
    }
    /// What the outcome lists, and the user is told, of dependent `id` not re-arranged on `map`.
    fn not_adapted(&self, map: &Map, id: ObjectId, reason: Reason, detail: Option<&Message>) -> (Value, Message);
    /// A digest of everything the step reads on `map` with `packs` loaded (what is due and every plan's inputs): a
    /// preview binds it, so its Keep is refused when any of it changed.
    fn binding(&self, map: &Map, packs: &[Arc<Pack>]) -> [u8; 32];
}

/// The step's result, when anything was due.
#[derive(Clone, Debug)]
pub struct Step {
    /// Every dependent's patches, in order, after the edit's.
    pub patches: Vec<Patch>,
    /// The reports of the dependents re-arranged.
    pub adapted: Vec<Value>,
    /// Those not re-arranged.
    pub not_adapted: Vec<Value>,
    pub notices: Vec<Message>,
    /// What is said of those that wait for a pack, each once.
    pub waiting: Vec<Waiting>,
    /// The work units spent.
    pub work: u64,
    /// The ids taken from the block.
    pub ids: u64,
}

impl Step {
    /// `value` (an edit's outcome) with the step's reports, when it has any.
    pub fn report_into(&self, value: &mut Value) {
        if value.is_null() {
            *value = json!({});
        }
        if let Value::Object(m) = value {
            if !self.adapted.is_empty() {
                m.insert("adapted".into(), Value::Array(self.adapted.clone()));
            }
            if !self.not_adapted.is_empty() {
                m.insert("not_adapted".into(), Value::Array(self.not_adapted.clone()));
            }
        }
    }
}

/// What the step runs on.
pub struct StepInput<'a> {
    /// The committed map.
    pub before: &'a Map,
    /// It with the edit staged.
    pub after: &'a Map,
    /// The edit's patches, charged first.
    pub primary: &'a [Patch],
    /// The edit's name, for a refusal.
    pub tool: &'static str,
    /// The ids reserved for dependents.
    pub ids: IdBlock,
    /// The edit's limit in bytes ([`crate::Session::with_edit_limit`]).
    pub limit: usize,
    pub packs: &'a [Arc<Pack>],
    pub cancel: &'a CancelToken,
    pub allowance: u64,
}

/// `cost` with `patch` added, as it is written: re-keyed by `widen` when the edit holds
/// provisional ids, each then counted at the widest final id ([`Remap::widest`]), so no re-keying
/// at commit (or again after a rotation) can take a group past what was charged.
fn charge(cost: &mut EditCost, patch: &Patch, widen: Option<&Remap>) -> Result<(), ToolError> {
    match widen {
        Some(r) => cost.add(&r.patch(patch)?),
        None => cost.add(patch),
    };
    Ok(())
}

/// The undo of everything staged so far: what History writes to go back to `before`.
fn undo_cost(staged: &Map, before: &Map, widen: Option<&Remap>) -> Result<EditCost, ToolError> {
    let undo = fantasymapcraft_format::diff(staged, before).map_err(|e| ToolError::from_explain(&e))?;
    let mut cost = EditCost::new();
    for p in &undo {
        charge(&mut cost, p, widen)?;
    }
    Ok(cost)
}

/// `patches` applied to `map`, new objects taking ids from `ids`; generations from `generations`.
fn apply(map: &Map, patches: &[Patch], ids: IdBlock, generations: &mut Generations) -> Result<Map, ToolError> {
    let mut bk = Bookkeeping { ids: IdAllocator::from_floor(ids.next.max(1)), generations: std::mem::take(generations) };
    let mut out = map.clone();
    let result = patches.iter().try_for_each(|p| {
        out = crate::tx::apply_live(p, Some(&out), &mut bk, None).map_err(|e| ToolError::from_explain(&e))?;
        Ok::<(), ToolError>(())
    });
    *generations = bk.generations;
    result.map(|()| out)
}

/// What the step has staged so far, with its forward cost; each dependent's patches are staged
/// only when they, and the undo of everything staged with them, fit the edit's limit.
struct Staging<'a> {
    before: &'a Map,
    limit: usize,
    widen: Option<&'a Remap>,
    map: Map,
    forward: EditCost,
    patches: Vec<Patch>,
}

impl Staging<'_> {
    fn try_stage(&mut self, patches: &[Patch], ids: IdBlock, generations: &mut Generations) -> Result<bool, ToolError> {
        let mut forward = self.forward;
        for p in patches {
            charge(&mut forward, p, self.widen)?;
        }
        if forward.check(self.limit).is_err() {
            return Ok(false);
        }
        let map = apply(&self.map, patches, ids, generations)?;
        if undo_cost(&map, self.before, self.widen)?.check(self.limit).is_err() {
            return Ok(false);
        }
        self.map = map;
        self.forward = forward;
        self.patches.extend(patches.iter().cloned());
        Ok(true)
    }
}

fn refused(tool: &str, id: ObjectId) -> ToolError {
    ToolError::Failed(
        Message::new(
            "{tool} is too large to store together with the fills it would re-arrange: even marking fill {id} to be arranged later does not fit. Nothing was changed; make the edit in smaller steps.",
        )
        .with("tool", fantasymapcraft_base::Arg::Literal(tool.to_owned()))
        .with("id", fantasymapcraft_base::Arg::Literal(id.raw().to_string())),
    )
}

/// The step as it goes: what is staged, the ids left and the reports.
struct Run<'a> {
    s: Staging<'a>,
    ids: IdBlock,
    taken: u64,
    adapted: Vec<Value>,
    not_adapted: Vec<Value>,
    notices: Vec<Message>,
    waiting: Vec<Waiting>,
    tool: &'static str,
}

impl Run<'_> {
    fn named(&mut self, dependents: &dyn Dependents, id: ObjectId, reason: Reason, detail: Option<&Message>) {
        let (v, m) = dependents.not_adapted(&self.s.map, id, reason, detail);
        self.not_adapted.push(v);
        self.notices.push(m);
    }

    /// Leaves dependent `id` as it stands for `reason` ([`Dependents::leave`]), or refuses the edit when even the mark does not fit.
    fn leave(
        &mut self,
        dependents: &dyn Dependents,
        id: ObjectId,
        reason: Reason,
        detail: Option<Message>,
        generations: &mut Generations,
    ) -> Result<(), ToolError> {
        let patches = dependents.leave(&self.s.map, id, reason)?;
        if !(patches.is_empty() || self.s.try_stage(&patches, self.ids, generations)?) {
            return Err(refused(self.tool, id));
        }
        self.named(dependents, id, reason, detail.as_ref());
        Ok(())
    }

    /// Leaves dependent `id` as it stands, marked as no longer what its last plan gave: a symbol it places has no drawing here.
    /// The edit is refused when even the mark does not fit: without it, what the edit changed would never be followed.
    fn wait(&mut self, dependents: &dyn Dependents, id: ObjectId, waits: &Waits, generations: &mut Generations) -> Result<(), ToolError> {
        let patches = dependents.unsettle(&self.s.map, id)?;
        if !(patches.is_empty() || self.s.try_stage(&patches, self.ids, generations)?) {
            return Err(refused(self.tool, id));
        }
        let (v, message) = dependents.not_adapted(&self.s.map, id, Reason::Pack, Some(&waits.why));
        self.not_adapted.push(v);
        match self.waiting.iter_mut().find(|w| w.message == message) {
            Some(w) => w.asked |= waits.asked,
            None => self.waiting.push(Waiting { message, asked: waits.asked }),
        }
        Ok(())
    }

    /// Marks candidate `c`, due for nothing else, when it is stale and not locked
    /// ([`Dependents::unsettle`]); switches it off when that fails.
    fn unsettle(&mut self, dependents: &dyn Dependents, c: &Candidate, generations: &mut Generations) -> Result<(), ToolError> {
        if !c.stale || c.locked {
            return Ok(());
        }
        match dependents.unsettle(&self.s.map, c.id) {
            Ok(p) if p.is_empty() || self.s.try_stage(&p, self.ids, generations)? => Ok(()),
            Ok(_) => self.leave(dependents, c.id, Reason::Budget, None, generations),
            Err(e) => self.leave(dependents, c.id, Reason::Failed, Some(fantasymapcraft_base::Explain::message(&e)), generations),
        }
    }
}

/// Runs the step (see the [module](self) docs): `None` when nothing is due and nothing is said.
pub fn run(dependents: &dyn Dependents, input: StepInput<'_>, generations: &mut Generations) -> Result<Option<Step>, ToolError> {
    run_widened(dependents, input, generations, None)
}

/// [`run`] for an edit holding provisional ids, its sizes counted re-keyed by `widen`.
pub(crate) fn run_widened(
    dependents: &dyn Dependents,
    input: StepInput<'_>,
    generations: &mut Generations,
    widen: Option<&Remap>,
) -> Result<Option<Step>, ToolError> {
    let mut work = Work::new(input.allowance);
    let candidates = dependents.discover(input.before, input.after, input.packs, &mut work)?;
    if !candidates.iter().any(|c| c.direct || c.later || c.overflow || c.stale) {
        return Ok(None);
    }
    let mut forward = EditCost::new();
    for p in input.primary {
        charge(&mut forward, p, widen)?;
    }
    let s = Staging { before: input.before, limit: input.limit, widen, map: input.after.clone(), forward, patches: Vec::new() };
    let mut r = Run { s, ids: input.ids, taken: 0, adapted: Vec::new(), not_adapted: Vec::new(), notices: Vec::new(), waiting: Vec::new(), tool: input.tool };
    // Dependents whose shape changed, with their depth from the edit.
    let mut changed: BTreeMap<ObjectId, u32> = BTreeMap::new();
    // Each cycle's decision, made at its first candidate: every member and what reads it are
    // switched off together when any of them is due.
    let mut cycles: BTreeMap<u32, bool> = BTreeMap::new();
    let mut instances = None::<InstanceIndex>;
    let mut indexed = 0;
    for c in &candidates {
        if input.cancel.is_cancelled() {
            return Err(ToolError::Cancelled);
        }
        // Discovery could not read it: left for another time, unless a lock keeps it as it is or it waits for a pack.
        if c.overflow {
            let waits = dependents.waits(&PlanAt { instances: None, map: &r.s.map, before: input.before, packs: input.packs, cancel: input.cancel }, c);
            if c.locked {
                r.named(dependents, c.id, Reason::Locked, None);
            } else if let Some(waits) = waits {
                r.wait(dependents, c.id, &waits, generations)?;
            } else {
                r.leave(dependents, c.id, Reason::Budget, None, generations)?;
            }
            continue;
        }
        let reach = c.upstream.iter().filter_map(|u| changed.get(u).copied()).min();
        let at = PlanAt { instances: None, map: &r.s.map, before: input.before, packs: input.packs, cancel: input.cancel };
        let mut asked = |c: &Candidate| c.direct || (c.later && dependents.due(&at, c, &mut work));
        let direct = asked(c);
        let due = direct || reach.is_some();
        let off = match c.cycle {
            Some(g) => {
                let group = *cycles.entry(g).or_insert_with(|| {
                    let inside: BTreeSet<ObjectId> = candidates.iter().filter(|m| m.cycle == Some(g)).map(|m| m.id).collect();
                    candidates
                        .iter()
                        .filter(|m| m.cycle == Some(g))
                        .any(|m| asked(m) || m.upstream.iter().any(|u| changed.contains_key(u) && !inside.contains(u)))
                });
                if !(group || due) {
                    r.unsettle(dependents, c, generations)?;
                    continue;
                }
                Some(Reason::Cycle)
            }
            None if !due => {
                r.unsettle(dependents, c, generations)?;
                continue;
            }
            None => None,
        };
        if c.locked {
            r.named(dependents, c.id, Reason::Locked, None);
            continue;
        }
        if let Some(waits) = dependents.waits(&at, c) {
            r.wait(dependents, c.id, &waits, generations)?;
            continue;
        }
        let depth = if direct { 0 } else { reach.unwrap_or(0).saturating_add(1) };
        if let Some(reason) = off.or((depth > MAX_DEPTH).then_some(Reason::Depth)) {
            r.leave(dependents, c.id, reason, None, generations)?;
            continue;
        }
        // Other dependents (quarters and walls, for example) do not need a fill-membership scan.
        let index = if matches!(r.s.map.object(c.id).map(|o| o.payload()), Some(fantasymapcraft_doc::Payload::FillArea(_))) {
            let index = instances.get_or_insert_with(|| {
                indexed = r.s.patches.len();
                InstanceIndex::default()
            });
            index.follow(&r.s.patches[indexed..], &r.s.map);
            indexed = r.s.patches.len();
            Some(&*index)
        } else {
            None
        };
        let at = PlanAt { instances: index, map: &r.s.map, before: input.before, packs: input.packs, cancel: input.cancel };
        let anywhere;
        let c = if reach.is_some() && c.dirty.is_some() {
            anywhere = Candidate { dirty: None, ..c.clone() };
            &anywhere
        } else {
            c
        };
        match dependents.plan(&at, c, r.ids, &mut work) {
            // Nothing moves, but what is kept may still need saying (D117 (4)).
            Planned::Adapted(a) if a.patches.is_empty() => {
                if !a.report.is_null() {
                    r.adapted.push(a.report);
                }
                r.notices.extend(a.notices);
            }
            Planned::Adapted(a) if a.ids > r.ids.remaining() => r.leave(dependents, c.id, Reason::Ids, None, generations)?,
            Planned::Adapted(a) => {
                if r.s.try_stage(&a.patches, r.ids, generations)? {
                    r.ids.next = r.ids.next.saturating_add(a.ids);
                    r.taken = r.taken.saturating_add(a.ids);
                    if a.shape_changed {
                        changed.insert(c.id, depth);
                    }
                    r.adapted.push(a.report);
                    r.notices.extend(a.notices);
                } else {
                    r.leave(dependents, c.id, Reason::Budget, None, generations)?;
                }
            }
            Planned::NotAdapted { reason, detail } => r.leave(dependents, c.id, reason, detail, generations)?,
        }
    }
    if r.s.patches.is_empty() && r.not_adapted.is_empty() && r.adapted.is_empty() && r.notices.is_empty() {
        return Ok(None);
    }
    Ok(Some(Step {
        patches: r.s.patches,
        adapted: r.adapted,
        not_adapted: r.not_adapted,
        notices: r.notices,
        waiting: r.waiting,
        work: work.used(),
        ids: r.taken,
    }))
}
