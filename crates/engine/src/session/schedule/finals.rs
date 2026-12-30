//! Sealed land strokes' final revisions (#328 PR 3b1): with wet tails on
//! ([`Session::set_wet_tails`]), a land stroke's tail worker is not dropped at its seal but moves
//! into a [`Final`], which the tail lane computes once more over the finished chain (the flush
//! included, without calm) and keeps, charged, while the stroke is pending. Its stored result
//! waits for it only while a local run of it is due or out (it then takes the worker's cell
//! index); a whole run, or a retry, never holds it back. At the stroke's commit a final that a
//! host claimed ([`Session::claim_sealed_tail`]) becomes a [`Claim`], kept until released or until
//! the next commit that writes its object. Nothing here changes what is committed: the canvas
//! still draws the stored outline (D196).

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use fantasymapcraft_base::{Mu, ObjectId, Seed, TxId};
use fantasymapcraft_brush::ChainVertex;
use fantasymapcraft_brush_model::outline::OutlineCells;
use fantasymapcraft_brush_model::{Mode, Overrides, Recipe};
use fantasymapcraft_doc::{Map, Object};
use fantasymapcraft_region::Lod;
use fantasymapcraft_region::tail::{TailResult, TailWorker};

use super::hold::Held;
use super::{Board, BrushInputs, Fate, OpenLand, Session, TailFailure, TailOutcome, TailStart};
use crate::rekey::Remap;
use crate::stroke::{Waiting, same_target};
use crate::tx::{Key, Keys, TxState};

/// What becomes of a sealed land stroke's final revision ([`Session::final_state`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FinalState {
    /// Waiting for the tail lane.
    Due,
    /// The open stroke's revision taken before the seal is still out: it comes home into this.
    AwaitsOpen,
    /// Out in a tail batch.
    Out,
    /// Left unmade for room, and due again now that the room it needed is free; it never holds
    /// back its stored result.
    Retry,
    /// Computed: [`Session::sealed_tail`] gives it while its base and brushes are current.
    Published,
    /// Not made, and not taken again unless the room frees ([`FinalUnmade::Room`]).
    Unmade(FinalUnmade),
    /// The tail refused it.
    Refused(FinalRefused),
}

/// Why a final was not made.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FinalUnmade {
    /// Its run did not fit the room, even as a whole one.
    Room,
    /// Its work was lost [`super::LOST_LIMIT`] times in a row.
    Lost,
}

/// Why a final was refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FinalRefused {
    /// One of the rough edge's budget limits (`BrushError::is_edge_budget`).
    EdgeBudget,
    /// Its worker could not be made, or any other refusal.
    Other,
}

/// Why a final went whole and was left unmade for room (#328 PR 3b2a, part 4): the first local
/// test of its take, before any fallback ([`super::LaneCounts::finals_unmade_room_by`],
/// [`UnmadeRecord`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum UnmadeWhy {
    /// Not local from the start: its last local attempt made nothing (`whole_next`).
    WholeNext,
    /// Not local from the start: no worker, and no look edge to hand a new one (a cold look).
    NoWorkerNoHandedEdge,
    /// Not local from the start: a worker that keeps no edge.
    WorkerNoEdge,
    /// Not local from the start: its worker's edge cache does not apply at the top amplitude (the
    /// first rough stroke on a coast).
    EdgeNotApplicable,
    /// Local at first: the local run did not fit the room, and not only for a bulk batch out.
    LocalDidNotFit,
    /// Local at first: an eviction took the edge or look it was to derive from (after a pin
    /// yielded).
    EdgeEvicted,
    /// Local at first: the worker made at its take did not derive locally.
    BuiltNotLocal,
}

impl UnmadeWhy {
    /// How many there are.
    pub const COUNT: usize = 7;

    /// Its place in [`super::LaneCounts::finals_unmade_room_by`].
    pub fn index(self) -> usize {
        match self {
            UnmadeWhy::WholeNext => 0,
            UnmadeWhy::NoWorkerNoHandedEdge => 1,
            UnmadeWhy::WorkerNoEdge => 2,
            UnmadeWhy::EdgeNotApplicable => 3,
            UnmadeWhy::LocalDidNotFit => 4,
            UnmadeWhy::EdgeEvicted => 5,
            UnmadeWhy::BuiltNotLocal => 6,
        }
    }
}

/// The state of a final's target's look at its take, as a new worker over it would be handed its
/// edge (#592's diagnostics): recorded in [`UnmadeRecord::look`] for the canvas budgets program, and
/// read by nothing that decides anything. Judged in `Session::look_edge_of`'s order: a target, a
/// look, of the object beneath the stroke, of the brushes, then its drawing.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum LookAtTake {
    /// It gives the edge a new worker is handed: of the object beneath the stroke, under the
    /// brushes as they are, a rough edge at the level of detail lands are derived at.
    Handed,
    /// The stroke has no object beneath it (it makes a new one): there is no look to hand.
    NoObject,
    /// None, and none evicted at the revision beneath the stroke: not derived at it yet (one evicted
    /// at an earlier revision, or given up to be derived afresh, is due again), as
    /// [`super::LookState::Pending`] says.
    Missing,
    /// None: evicted for memory at the revision beneath the stroke, or found too large for the
    /// room there ([`super::LookState::Evicted`]).
    Evicted,
    /// A look of another revision of the object than the one beneath the stroke, or of an object
    /// no longer beneath it.
    OtherRevision,
    /// A look made under other brush inputs (the packs loaded or the map's pins).
    OtherBrushes,
    /// Drawn smooth: the simplified look made under `Overload::Bodies` while a stroke is open.
    Smooth,
    /// A rough edge at another level of detail.
    OtherLod,
    /// Its edge was refused (`Drawing::Refused`; drawn plain). One whose water line alone was refused
    /// is [`LookAtTake::Handed`] (#609).
    Refused,
    /// Another drawing: ink or bodies (not a land's).
    Other,
}

/// One final left unmade for room (#328 PR 3b2a, part 4), for the canvas budgets program
/// ([`Session::take_unmade_records`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UnmadeRecord {
    pub tx: TxId,
    pub why: UnmadeWhy,
    /// What its whole run needed.
    pub need: u64,
    /// The free room at the pick's start (the allowance less everything charged, the kept index
    /// counted free).
    pub free: u64,
    pub allowance: u64,
    /// What could not be evicted: the mandatory charge, the reservations and the pins.
    pub mandatory: u64,
    /// The pins' share of it.
    pub pinned: u64,
    /// A retry that failed again (not counted again in [`super::LaneCounts::finals_unmade_room`]).
    pub retry: bool,
    /// Whether its land had a worker at the take (one without, local at first, is a stroke whose
    /// final was never computed: a first rough stroke's or a cold look's).
    pub had_worker: bool,
    /// Its target's look at the take, before anything the take evicted (#592).
    pub look: LookAtTake,
}

/// The most unmade records kept between reads, the oldest dropped first.
pub(super) const UNMADE_RECORDS: usize = 4096;

/// What a sealed land stroke hands its final (#328 PR 3b1, S11): its finished chain and what its
/// worker is made from when the stroke never fed one. Owned, unlike [`super::OpenFeed`], and
/// kept only in the final, which charges the chain.
pub(crate) struct FinalFeed {
    pub target: Option<ObjectId>,
    pub mode: Mode,
    pub recipe: Recipe,
    pub seed: Option<Seed>,
    pub draw_scale: f64,
    pub min_feature: Mu,
    pub overrides: Overrides,
    /// The whole stable chain after the chain's finish.
    pub chain: Arc<Vec<ChainVertex>>,
}

/// A sealed land stroke's final revision.
#[derive(Debug)]
pub(super) struct Final {
    /// The stroke's tail state, moved in whole at the seal; its `stable` is the finished chain and
    /// its `tail` is empty.
    pub land: OpenLand,
    /// The object its stored result paints (`Awaiting::object`, for a new one the id it was
    /// given), re-keyed as the commits before it re-key it: a claim's object.
    pub object: Option<ObjectId>,
    /// The worker revision of its next take (E1, S1): above every revision its worker has seen,
    /// and one more after each take, so no take reuses one.
    pub revision: u64,
    pub state: FinalState,
    /// Whether the run due or out is local: only then does it hold back its stored result.
    pub local_run: bool,
    /// Taken as a retry ([`FinalState::Retry`]): it holds nothing back, and a return that is not
    /// a result leaves it a retry.
    pub retried: bool,
    /// Its worker's cell index once it is published or refused: its stored result's.
    pub cells: Option<OutlineCells>,
    pub result: Option<(Arc<TailResult>, Arc<Held>)>,
    pub claimed: bool,
    /// What its last take needed, and the free room then, while [`FinalUnmade::Room`].
    pub unmade_need: u64,
    pub unmade_free: u64,
    /// It waits for the bulk lane's batch out (#328 PR 3b2a, part 3), since the epoch named
    /// ([`super::State::wait_epoch`]): not tried again until that changes.
    pub waited_at: Option<(u64, bool, u64)>,
}

impl Final {
    /// Whether a batch out holds its worker.
    pub fn out(&self) -> bool {
        self.state == FinalState::Out || (self.state == FinalState::AwaitsOpen && self.land.lent)
    }

    /// Whether its stored result waits for it: a local run due or out.
    pub fn blocks(&self) -> bool {
        matches!(self.state, FinalState::Due | FinalState::AwaitsOpen | FinalState::Out) && self.local_run
    }

    /// Its worker, out in a batch, is lost (the batch abandoned, or finished without handing it
    /// back) or came back stale: the one reset of every such homecoming (`finish_abandoned`, the
    /// publish epilogue, [`Session::final_home`]'s stale arm). Its land is made again; out or
    /// waiting for the open revision, it is due again, as a first take (not a retry), whole until
    /// a new worker says otherwise; given up meanwhile, it stays as it was left.
    pub fn worker_lost(&mut self) {
        self.land.lent = false;
        self.land.lent_local = false;
        self.land.yield_on_return = false;
        drop(self.land.invalidate());
        self.local_run = false;
        if matches!(self.state, FinalState::Out | FinalState::AwaitsOpen) {
            self.state = FinalState::Due;
            self.retried = false;
        }
    }

    /// What it keeps alive: its land as an open stroke's (the chain, the object beneath it, the
    /// worker while home, its edge and board), its cell index and its result.
    fn held(&self) -> Held {
        let mut h = self.land.held();
        h.owned = h.owned.saturating_add(self.cells.as_ref().map_or(0, OutlineCells::heap_bytes));
        if let Some((_, held)) = &self.result {
            h.add(held);
        }
        h
    }
}

/// A published final kept past its stroke's commit for a host that claimed it (#328 PR 3b1).
#[derive(Clone, Debug)]
pub(super) struct Claim {
    /// The committed object it is of.
    pub object: ObjectId,
    /// The brush inputs it was computed under: served only while they are in force.
    pub brushes: BrushInputs,
    pub result: Arc<TailResult>,
    pub held: Arc<Held>,
}

/// The finals of the pending strokes and the claims kept past their commits.
#[derive(Debug, Default)]
pub(super) struct Finals {
    pub map: BTreeMap<TxId, Final>,
    pub claims: BTreeMap<TxId, Claim>,
}

impl Clone for Finals {
    /// A clone is another session (S12): its finals have no worker and none out (out or awaiting
    /// the open revision, they are due again), keep their results, and lose their claims and
    /// cell indexes (a claim is the host's of this session).
    fn clone(&self) -> Self {
        let map = self
            .map
            .iter()
            .map(|(tx, f)| {
                let state = match f.state {
                    FinalState::Out | FinalState::AwaitsOpen => FinalState::Due,
                    s => s,
                };
                let copy = Final {
                    land: f.land.without_worker(),
                    object: f.object,
                    revision: f.revision,
                    state,
                    local_run: f.local_run && state == FinalState::Due && f.land.worker.is_none(),
                    retried: f.retried,
                    cells: None,
                    result: f.result.clone(),
                    claimed: false,
                    unmade_need: f.unmade_need,
                    unmade_free: f.unmade_free,
                    waited_at: None,
                };
                (*tx, copy)
            })
            .collect();
        Finals { map, claims: BTreeMap::new() }
    }
}

impl Finals {
    pub fn is_empty(&self) -> bool {
        self.map.is_empty() && self.claims.is_empty()
    }

    /// What every final and claim keeps alive.
    pub fn held(&self) -> Held {
        let mut h = Held::default();
        for f in self.map.values() {
            h.add(&f.held());
        }
        for c in self.claims.values() {
            h.add(&c.held);
        }
        h
    }

    pub(super) fn any_out(&self) -> bool {
        self.map.values().any(Final::out)
    }

    /// Whether `tx`'s final is out on the tail lane.
    pub fn out(&self, tx: TxId) -> bool {
        self.map.get(&tx).is_some_and(Final::out)
    }

    /// Whether `tx`'s stored result waits for its final.
    pub fn blocks(&self, tx: TxId) -> bool {
        self.map.get(&tx).is_some_and(Final::blocks)
    }

    /// The chain `tx`'s final reads, if it has one.
    pub fn chain(&self, tx: TxId) -> Option<*const Vec<ChainVertex>> {
        self.map.get(&tx).map(|f| Arc::as_ptr(&f.land.stable))
    }
}

impl OpenLand {
    /// A land of stroke `tx` made from `setup`, with chain `stable` and nothing computed.
    pub(super) fn new(tx: TxId, setup: TailStart, stable: Arc<Vec<ChainVertex>>) -> OpenLand {
        OpenLand {
            tx,
            setup,
            brushes: BrushInputs::default(),
            base: None,
            base_held: Held::default(),
            base_size: super::hold::BaseSize::default(),
            worker: None,
            worker_bytes: 0,
            edge: None,
            edge_held: Arc::default(),
            newest_own: None,
            newest_table: 0,
            whole_next: false,
            broken: false,
            paused: false,
            fresh: true,
            lent: false,
            lent_local: false,
            yield_on_return: false,
            stable,
            tail: Vec::new(),
            fed: 0,
            computed: 0,
            board: Board::default(),
        }
    }

    /// The same land with no worker, nothing out and nothing computed (a clone's: the worker,
    /// whose cell index can be tens of megabytes, is never copied), over the same object beneath
    /// it and brush inputs, so a published final's result stays servable (Ember 3).
    fn without_worker(&self) -> OpenLand {
        let mut land = OpenLand::new(self.tx, self.setup.clone(), Arc::clone(&self.stable));
        land.fed = self.fed;
        land.broken = self.broken && self.worker.is_none();
        land.base = self.base.clone();
        land.base_held = self.base_held.clone();
        land.base_size = self.base_size;
        land.brushes = self.brushes;
        land.fresh = self.fresh;
        land
    }
}

/// Puts `worker`, back from a job, into `f`'s land, with what its edge keeps alive (`edge`,
/// counted on the job's thread, or here when `None`).
fn restore(f: &mut Final, worker: Option<TailWorker>, edge: Option<Held>) {
    f.land.worker_bytes = worker.as_ref().map_or(0, TailWorker::retained_bytes);
    f.land.set_edge(worker.as_ref().and_then(TailWorker::edge).cloned(), edge);
    f.land.worker = worker;
}

/// How a final's (or an awaited open revision's) job came back.
pub(super) enum Return {
    /// Not run: a cancel, or a batch handed back unstarted.
    Unrun,
    /// Run: its result, and what the worker's edge keeps alive.
    Done(TailOutcome, Held),
}

/// What a tail job names of the stroke it ran for.
pub(super) struct Home {
    pub tx: TxId,
    pub base: Option<Arc<Object>>,
    pub brushes: BrushInputs,
    pub target: Option<ObjectId>,
    pub revision: u64,
}

impl Session {
    /// Turns wet tails on or off (#328 PR 3b1): on, each sealed land stroke gets a final revision
    /// of its tail, kept while it is pending ([`Session::final_state`]); off (the default), none,
    /// and turning them off drops every final and claim (a final out is dropped when its batch is
    /// finished). The editor turns them on where it draws wet strokes; the CLI and MCP leave them
    /// off. A clone keeps the setting.
    pub fn set_wet_tails(&mut self, on: bool) {
        self.work.wet_tails = on;
        if !on {
            let all: Vec<TxId> = self.work.finals.map.keys().copied().collect();
            for tx in all {
                self.drop_final(tx);
            }
            self.work.finals.claims.clear();
            self.work.warm = None;
            self.measured = false;
        }
    }

    /// Whether wet tails are on ([`Session::set_wet_tails`]).
    pub fn wet_tails(&self) -> bool {
        self.work.wet_tails
    }

    /// Whether a final is due on the tail lane ([`FinalState::Due`] or [`FinalState::Retry`]): a
    /// host takes the tail lane then, also with no stroke open.
    pub fn finals_due(&self) -> bool {
        self.work.finals.map.values().any(|f| matches!(f.state, FinalState::Due | FinalState::Retry))
    }

    /// What became of sealed stroke `tx`'s final, while it is pending; `None` without one.
    pub fn final_state(&self, tx: TxId) -> Option<FinalState> {
        self.work.finals.map.get(&tx).map(|f| f.state)
    }

    /// Whether pending stroke `tx`'s stored result waits for its final (a local run of it is due
    /// or out).
    pub fn final_blocks(&self, tx: TxId) -> bool {
        self.work.finals.blocks(tx)
    }

    /// Sealed stroke `tx`'s final revision: from its published final while the object beneath the
    /// stroke and the brush inputs are still the ones it was computed over, else from its claim
    /// once it committed. `None` otherwise.
    pub fn sealed_tail(&self, tx: TxId) -> Option<Arc<TailResult>> {
        match self.work.finals.map.get(&tx) {
            Some(f) => self.published(tx, f).map(|(r, _)| Arc::clone(r)),
            // A claim is served only under the brush inputs it was computed under (S2, Ember 4).
            None => self.work.finals.claims.get(&tx).filter(|c| c.brushes == self.brush_inputs()).map(|c| Arc::clone(&c.result)),
        }
    }

    /// Claims pending stroke `tx`'s published final, to keep it past the stroke's commit until
    /// [`Session::release_sealed_tail`] or the next commit that writes its object. `false`, and
    /// nothing claimed, unless [`Session::sealed_tail`] would give it from the final and it knows
    /// its object (a claim its commit would drop is never reported, rule 15).
    pub fn claim_sealed_tail(&mut self, tx: TxId) -> bool {
        let current = self.work.finals.map.get(&tx).is_some_and(|f| f.object.is_some() && self.published(tx, f).is_some());
        if let Some(f) = self.work.finals.map.get_mut(&tx).filter(|_| current) {
            f.claimed = true;
        }
        current
    }

    /// Releases what [`Session::claim_sealed_tail`] claimed for `tx`.
    pub fn release_sealed_tail(&mut self, tx: TxId) {
        if self.work.finals.claims.remove(&tx).is_some() {
            self.measured = false;
        }
        if let Some(f) = self.work.finals.map.get_mut(&tx) {
            f.claimed = false;
        }
    }

    /// The edge budget land tails' workers are made with (a test hook: a small one makes a final
    /// refused by an edge limit); `None`, the default.
    #[doc(hidden)]
    pub fn set_tail_edge_budget(&mut self, budget: Option<fantasymapcraft_region::EdgeBudget>) {
        self.work.tail_edge_budget = budget;
    }

    /// Local tail jobs taken from now on make nothing, as a worker whose local derivation misses
    /// (a test hook: `final_home`'s and `awaited_home`'s local-miss arms); off, the default.
    #[doc(hidden)]
    pub fn set_tail_local_miss(&mut self, on: bool) {
        self.work.tail_local_miss = on;
    }

    /// Local tail jobs taken from now on fail (a test hook: `awaited_home`'s error arm with a
    /// local job, Spark 10); off, the default.
    #[doc(hidden)]
    pub fn set_tail_local_fail(&mut self, on: bool) {
        self.work.tail_local_fail = on;
    }

    /// `f`'s result if it is published over the object beneath stroke `tx` as it stands and the
    /// brush inputs in force (S7).
    fn published<'f>(&self, tx: TxId, f: &'f Final) -> Option<&'f (Arc<TailResult>, Arc<Held>)> {
        let current = f.state == FinalState::Published
            && f.land.brushes == self.brush_inputs()
            && self.final_base(tx).is_some_and(|(now, _)| same_target(f.land.base.as_ref(), now.as_ref()));
        f.result.as_ref().filter(|_| current)
    }

    /// The target object beneath pending stroke `tx` (sealed or committing) as it stands now
    /// (`None` inside for a new object), and the map's limits; `None` when `tx` has no final or is
    /// not pending so.
    pub(super) fn final_base(&self, tx: TxId) -> Option<(Option<Arc<Object>>, fantasymapcraft_base::Limits)> {
        let target = self.work.finals.map.get(&tx)?.land.setup.target;
        let i = self.pending.iter().position(|p| p.input.tx == tx && matches!(p.state, TxState::Sealed | TxState::Committing))?;
        let (map, _) = self.base_of(i);
        let limits = map.as_ref().map(|m| m.meta().limits).unwrap_or_default();
        Some((target.and_then(|id| map.as_ref().and_then(|m| m.object(id).cloned())), limits))
    }

    /// The tail worker's owner and seed for stroke `tx` (its seed given, or the transaction's).
    pub(super) fn tail_owner(&self, tx: TxId, seed: Option<Seed>) -> Option<(ObjectId, Seed)> {
        let p = self.pending.iter().find(|p| p.input.tx == tx)?;
        // The ribbon takes the last of the ids reserved for the stroke ([`crate::stroke`]).
        let owner = p.input.reserved.and_then(|(_, end)| ObjectId::from_raw(end.saturating_sub(1)))?;
        let map_seed = self.view().0.map_or(Seed(0), |m| m.meta().seed);
        Some((owner, seed.unwrap_or_else(|| Seed::for_transaction(map_seed, tx))))
    }

    /// Whether a run of `land`'s final, taken now over `base`, would be local (take step 2): its
    /// worker derives locally, or a worker yet to be made is handed its target's look edge.
    pub(super) fn final_local(&self, land: &OpenLand, base: Option<&Arc<Object>>, lod: Lod) -> bool {
        !land.whole_next
            && match &land.worker {
                Some(w) => w.derives_locally(),
                None => self.look_edge_of(land.setup.target, base, lod).is_some(),
            }
    }

    /// Stroke `tx` is sealed (#328 PR 3b1): with wet tails on, a land stroke (`feed`, its finished
    /// chain and start) gets a final, its open tail moved into it; otherwise its tail is closed as
    /// before ([`super::State::closed`]).
    pub(crate) fn seal_tail(&mut self, tx: TxId, feed: Option<FinalFeed>) {
        let Some(feed) = feed.filter(|_| self.work.wet_tails) else {
            self.work.closed(tx);
            return;
        };
        let object = self.pending.iter().find(|p| p.input.tx == tx).and_then(|p| p.result.awaiting.as_deref()).and_then(|w| match w {
            Waiting::Stroke(a) => Some(a.object),
            Waiting::Deep(_) => None,
        });
        let open = if self.work.open.as_ref().is_some_and(|o| o.tx == tx) { self.work.open.take() } else { None };
        let (land, revision) = match open {
            Some(mut land) => {
                // A final never pauses (S12): it is taken whole or left unmade instead.
                land.paused = false;
                land.yield_on_return = false;
                land.stable = feed.chain;
                land.tail = Vec::new();
                let revision = land.fed.saturating_add(1);
                (land, revision)
            }
            None => {
                let Some((owner, seed)) = self.tail_owner(tx, feed.seed) else { return };
                let setup = TailStart {
                    target: feed.target,
                    owner,
                    mode: feed.mode,
                    recipe: feed.recipe,
                    seed,
                    draw_scale: feed.draw_scale,
                    min_feature: feed.min_feature,
                    overrides: feed.overrides,
                };
                (OpenLand::new(tx, setup, feed.chain), 1)
            }
        };
        let (state, local_run) = if land.lent {
            (FinalState::AwaitsOpen, land.lent_local)
        } else if land.broken && land.worker.is_none() {
            self.work.lanes.counts.finals_refused_other = self.work.lanes.counts.finals_refused_other.saturating_add(1);
            (FinalState::Refused(FinalRefused::Other), false)
        } else {
            let base = self.pending_target(tx, land.setup.target);
            (FinalState::Due, self.final_local(&land, base.as_ref(), self.work.lod))
        };
        let f = Final {
            land,
            object,
            revision,
            state,
            local_run,
            retried: false,
            cells: None,
            result: None,
            claimed: false,
            unmade_need: 0,
            unmade_free: 0,
            waited_at: None,
        };
        self.work.finals.map.insert(tx, f);
        self.measured = false;
    }

    /// The object `target` beneath pending stroke `tx` as it stands now.
    fn pending_target(&self, tx: TxId, target: Option<ObjectId>) -> Option<Arc<Object>> {
        let i = self.pending.iter().position(|p| p.input.tx == tx)?;
        let (map, _) = self.base_of(i);
        target.and_then(|id| map.as_ref().and_then(|m| m.object(id).cloned()))
    }

    /// The bytes the commits of the pending strokes on `object` release with their finals: what those
    /// finals alone keep alive, but one that becomes a claim ([`Session::commit_claims`]). A
    /// diagnostic's ([`super::LaneCounts::looks_unfit_beside_finals`], #592).
    pub(super) fn finals_freed(&self, object: ObjectId) -> u64 {
        let mut held = self.mandatory_held();
        let before = held.upper();
        for f in self.work.finals.map.values().filter(|f| f.object == Some(object) && !(f.claimed && f.state == FinalState::Published)) {
            held.remove(&f.held());
        }
        before.saturating_sub(held.upper())
    }

    /// Stroke `tx` was withdrawn: its tail closed, its final dropped.
    pub(crate) fn withdrawn_tail(&mut self, tx: TxId) {
        self.work.closed(tx);
        self.drop_final(tx);
    }

    /// Drops `tx`'s final, its cell index kept for its target (a worker out is dropped when its
    /// batch is finished, and its index kept then).
    fn drop_final(&mut self, tx: TxId) {
        let Some(mut f) = self.work.finals.map.remove(&tx) else { return };
        let target = f.land.setup.target;
        let cells = f.cells.take().or_else(|| f.land.take_cells().map(|(_, c)| c));
        if let (Some(object), Some(cells)) = (target, cells) {
            self.work.kept_cells = Some((object, cells));
        }
        self.measured = false;
    }

    /// Removes the finals of transactions no longer sealed or committing (E6): failed, rebased
    /// into a failure, given up, withdrawn, reloaded, in doubt. Claims are not touched.
    pub(crate) fn sweep_finals(&mut self) {
        if self.work.finals.map.is_empty() {
            return;
        }
        let live: BTreeSet<TxId> = self.pending.iter().filter(|p| matches!(p.state, TxState::Sealed | TxState::Committing)).map(|p| p.input.tx).collect();
        let gone: Vec<TxId> = self.work.finals.map.keys().filter(|tx| !live.contains(tx)).copied().collect();
        for tx in gone {
            self.drop_final(tx);
        }
    }

    /// Before the front transaction `tx` commits: its final is dropped if it is only due (S3), so
    /// a commit never waits for a run not started.
    pub(crate) fn drop_due_final(&mut self, tx: TxId) {
        let due = self
            .work
            .finals
            .map
            .get(&tx)
            .is_some_and(|f| matches!(f.state, FinalState::Due | FinalState::Retry) || (f.state == FinalState::AwaitsOpen && !f.land.lent));
        if due {
            // Counted (#328 PR 3b2a): a waiting final dropped so is not silent.
            self.work.lanes.counts.finals_dropped_due = self.work.lanes.counts.finals_dropped_due.saturating_add(1);
            self.drop_final(tx);
        }
    }

    /// The cell index `tx`'s final keeps for its stored result: its own once published or
    /// refused, or an unmade or refused final's worker's (that land is then given up).
    pub(crate) fn final_cells(&mut self, tx: TxId) -> Option<OutlineCells> {
        let f = self.work.finals.map.get_mut(&tx)?;
        let done = matches!(f.state, FinalState::Unmade(_) | FinalState::Refused(_));
        // Keyed by the transaction, so a new object's (no target) is handed too (Ember 2).
        let cells = f.cells.take().or_else(|| if done && !f.land.lent { f.land.worker.as_mut().and_then(TailWorker::take_cells) } else { None });
        if done && !f.land.lent {
            drop(f.land.invalidate());
        }
        cells
    }

    /// Stroke `tx` was staged again over `base` (S7, E7): a final computed over another object
    /// beneath it is given up (its result dropped, its land made again, its index kept for its
    /// target), a published one due again; one out is checked when it comes home. `remap`, a
    /// commit's re-keying, re-keys its object and target.
    pub(crate) fn rebase_final(&mut self, tx: TxId, base: Option<&Map>, remap: Option<&Remap>) {
        let Some(f) = self.work.finals.map.get_mut(&tx) else { return };
        if let Some(remap) = remap {
            f.object = f.object.map(|o| remap.id(o));
            f.land.setup.target = f.land.setup.target.map(|o| remap.id(o));
        }
        if f.land.fresh || matches!(f.state, FinalState::Unmade(_) | FinalState::Refused(_)) {
            return;
        }
        let now = f.land.setup.target.and_then(|t| base.and_then(|m| m.object(t)));
        if same_target(f.land.base.as_ref(), now) {
            return;
        }
        f.result = None;
        if f.state == FinalState::Published {
            f.state = FinalState::Due;
            f.local_run = false;
        }
        if f.land.lent {
            return;
        }
        let kept = f.land.invalidate();
        // Its worker gone, it no longer waits, nor holds back its stored result (review).
        f.waited_at = None;
        f.local_run = false;
        let cells = f.cells.take().or(kept.map(|(_, c)| c));
        if let (Some(object), Some(cells)) = (f.land.setup.target, cells) {
            self.work.kept_cells = Some((object, cells));
        }
        self.measured = false;
    }

    /// At stroke `tx`'s commit (E4, S9), which writes `writes` with ids re-keyed by `remap`: every
    /// claim on an object it writes dies, then its own final becomes a claim if it is claimed and
    /// published, and is dropped otherwise.
    pub(crate) fn commit_claims(&mut self, tx: TxId, writes: &Keys, remap: &Remap) {
        let inputs = self.brush_inputs();
        let finals = &mut self.work.finals;
        let before = finals.claims.len();
        finals.claims.retain(|_, c| !writes.contains(Key::Object(c.object)));
        let changed = before != finals.claims.len();
        let Some(f) = finals.map.remove(&tx) else {
            if changed {
                self.measured = false;
            }
            return;
        };
        // Converted only under the brush inputs it was computed under; `sealed_tail` checks them
        // again at each read (S2, Ember 4). An object id is never re-keyed today (a patch refuses a
        // derived object id); the remap is applied all the same.
        if f.claimed
            && f.state == FinalState::Published
            && f.land.brushes == inputs
            && let (Some((result, held)), Some(object)) = (f.result, f.object)
        {
            finals.claims.insert(tx, Claim { object: remap.id(object), brushes: inputs, result, held });
        }
        // A cell index its stored result did not take (a whole final published after it) is
        // dropped with the final, not kept for its target: kept, the session would hold an index
        // it does not hold with wet tails off (`with_wet_tails_off_nothing_is_retained`).
        self.measured = false;
    }

    /// At the end of a call (N15): each final left unmade for room whose need now fits the free
    /// room, grown since, is due again as a retry.
    pub(super) fn retry_unmade(&mut self) {
        let free = self.work.free;
        for f in self.work.finals.map.values_mut() {
            if f.state == FinalState::Unmade(FinalUnmade::Room) && free > f.unmade_free && f.unmade_need <= free {
                f.state = FinalState::Retry;
                f.retried = true;
                f.local_run = false;
            }
        }
    }

    /// Whether a final is due that the tail lane would take now: one due, or a retry whose need
    /// fits the free room; not one that waits for the bulk lane's batch out while nothing it waits
    /// on changed (#328 PR 3b2a, part 3), so a frame pays no pick for it.
    pub(super) fn finals_to_take(&self) -> bool {
        let free = self.work.free;
        let epoch = self.work.wait_epoch();
        self.work
            .finals
            .map
            .values()
            .any(|f| f.waited_at != Some(epoch) && (f.state == FinalState::Due || (f.state == FinalState::Retry && f.unmade_need <= free)))
    }

    /// The cell index stroke `tx`'s stored result is applied in (#328 PR 3b2a, Spark 1): its
    /// final's (published, refused or unmade), then the one kept for `object` unless `pins` keep
    /// that for an older stroke's take; counted once in [`super::LaneCounts::stored_with_cells`],
    /// whether a batch or a commit computes it.
    pub(crate) fn stored_cells(&mut self, tx: TxId, object: ObjectId, pins: Option<&super::pins::Pins>) -> Option<OutlineCells> {
        let free = pins.is_none_or(|p| p.index_free_for(object, tx));
        let cells = self.final_cells(tx).or_else(|| if free { self.work.take_cells_of(object) } else { None });
        if cells.is_some() {
            self.work.lanes.counts.stored_with_cells = self.work.lanes.counts.stored_with_cells.saturating_add(1);
        }
        cells
    }

    /// The unmade records since the last read, oldest first (#328 PR 3b2a; read by the canvas
    /// budgets program each frame, as it reads the lanes' times).
    #[doc(hidden)]
    pub fn take_unmade_records(&mut self) -> Vec<UnmadeRecord> {
        self.work.unmade_records.drain(..).collect()
    }

    /// Keeps the cell index of `worker`, back from a job no stroke takes back, for `target`.
    pub(super) fn keep_worker_cells(&mut self, target: Option<ObjectId>, worker: Option<TailWorker>) {
        if let (Some(object), Some(mut w)) = (target, worker)
            && let Some(cells) = w.take_cells()
        {
            self.work.kept_cells = Some((object, cells));
        }
    }

    /// Whether the job `home` names came back stale for its final (E3): the final gone, the
    /// object beneath the stroke not the one it ran over, or other brush inputs.
    fn final_stale(&self, home: &Home) -> bool {
        let inputs = self.brush_inputs();
        let Some(f) = self.work.finals.map.get(&home.tx) else { return true };
        let now = self.final_base(home.tx).map(|(b, _)| b);
        !now.is_some_and(|now| same_target(now.as_ref(), home.base.as_ref()))
            || !same_target(f.land.base.as_ref(), home.base.as_ref())
            || home.brushes != inputs
            || f.land.brushes != inputs
    }

    /// A final's job back (S2, E3): see the table in the plan, §2.3. Stale, its result is dropped
    /// and the final is due again with no worker; else published, due again whole, refused, or
    /// (not run) due as it was, its worker restored.
    pub(super) fn final_home(&mut self, home: Home, worker: Option<TailWorker>, ret: Return) -> Fate {
        let stale = self.final_stale(&home);
        let Some(f) = self.work.finals.map.get_mut(&home.tx) else {
            self.keep_worker_cells(home.target, worker);
            return Fate::Stale;
        };
        self.measured = false;
        f.land.lent = false;
        f.land.lent_local = false;
        let again = if f.retried { FinalState::Retry } else { FinalState::Due };
        if stale {
            f.result = None;
            f.worker_lost();
            f.state = FinalState::Due;
            f.retried = false;
            self.keep_worker_cells(home.target, worker);
            return Fate::Stale;
        }
        let (result, edge) = match ret {
            Return::Unrun => {
                // Not a loss: due as it was, holding back what it held back; its worker's edge is
                // the one its land kept, as counted then.
                f.land.worker_bytes = worker.as_ref().map_or(0, TailWorker::retained_bytes);
                f.land.worker = worker;
                f.state = again;
                return Fate::Stale;
            }
            Return::Done(result, edge) => (result, edge),
        };
        let counts = &mut self.work.lanes.counts;
        // Kept by the transaction, a new object's too: its stored result takes it (Ember 2).
        let keep_cells = |f: &mut Final, worker: Option<TailWorker>| {
            if let Some(cells) = worker.and_then(|mut w| w.take_cells()) {
                f.cells = Some(cells);
            }
            f.land.worker = None;
            f.land.worker_bytes = 0;
            f.land.edge = None;
            f.land.edge_held = Arc::default();
            f.land.board = Board::default();
            f.local_run = false;
            f.retried = false;
        };
        match result {
            Ok(Some((r, held, _))) => {
                keep_cells(f, worker);
                f.land.computed = f.land.computed.max(home.revision);
                f.result = Some((r, held));
                f.state = FinalState::Published;
                counts.finals_published = counts.finals_published.saturating_add(1);
                Fate::Applied
            }
            Ok(None) => {
                // Not local after all: the next take is whole, at its next revision.
                restore(f, worker, Some(edge));
                f.land.whole_next = true;
                f.local_run = false;
                f.state = again;
                Fate::Stale
            }
            Err(e) => {
                // `NoWorker` (a take always hands its worker, so never seen) is refused as other.
                keep_cells(f, worker);
                let budget = matches!(&e, TailFailure::Brush(b) if b.is_edge_budget());
                f.state = FinalState::Refused(if budget { FinalRefused::EdgeBudget } else { FinalRefused::Other });
                if budget {
                    counts.finals_refused_edge_budget = counts.finals_refused_edge_budget.saturating_add(1);
                } else {
                    counts.finals_refused_other = counts.finals_refused_other.saturating_add(1);
                }
                Fate::Failed
            }
        }
    }

    /// Whether `tx`'s final waits for the open revision out at its seal.
    pub(super) fn awaits_open(&self, tx: TxId) -> bool {
        self.work.finals.map.get(&tx).is_some_and(|f| f.state == FinalState::AwaitsOpen)
    }

    /// The open revision out at stroke `tx`'s seal, back into its final (`tail_home`'s third
    /// branch, Codex 3): its worker comes home into the final's land, which is then due. A result
    /// stays on the board, charged, never published as the final (it lacks the flush); a local
    /// miss makes the final's run whole; a refusal drops the worker (a fresh one is made); lost,
    /// it is due with no worker and counts nothing (E11).
    pub(super) fn awaited_home(&mut self, home: Home, worker: Option<TailWorker>, ret: Return) -> Fate {
        let stale = self.final_stale(&home);
        let Some(f) = self.work.finals.map.get_mut(&home.tx) else {
            self.keep_worker_cells(home.target, worker);
            return Fate::Stale;
        };
        self.measured = false;
        f.land.lent = false;
        f.land.lent_local = false;
        f.land.yield_on_return = false;
        f.state = FinalState::Due;
        if stale {
            drop(f.land.invalidate());
            f.local_run = false;
            self.keep_worker_cells(home.target, worker);
            return Fate::Stale;
        }
        match ret {
            Return::Unrun => {
                // As `final_home`'s: its worker's edge is the one its land kept, as counted then
                // (Ember 1).
                f.land.worker_bytes = worker.as_ref().map_or(0, TailWorker::retained_bytes);
                f.land.worker = worker;
                Fate::Stale
            }
            Return::Done(Ok(Some((r, held, own))), edge) => {
                restore(f, worker, Some(edge));
                f.land.computed = f.land.computed.max(home.revision);
                f.land.whole_next = false;
                f.land.newest_own = Some(own);
                f.land.newest_table = held.table_bytes();
                f.land.board.offer(home.revision, r, held);
                Fate::Applied
            }
            Return::Done(Ok(None), edge) => {
                restore(f, worker, Some(edge));
                f.land.computed = f.land.computed.max(home.revision);
                f.land.whole_next = true;
                f.local_run = false;
                Fate::Stale
            }
            Return::Done(Err(_), _) => {
                drop(worker);
                drop(f.land.invalidate());
                f.local_run = false;
                Fate::Failed
            }
        }
    }
}

#[cfg(test)]
mod tests {
    //! What a final is charged (N1, E5, S6), against a walk made afresh of what it holds.

    use fantasymapcraft_base::{Parallel, Sample, Tool};
    use fantasymapcraft_brush_model::{BrushId, BrushRef, Device};
    use fantasymapcraft_derive::{CancelToken, NoProgress};
    use fantasymapcraft_doc::MapKind;
    use serde_json::json;

    use super::super::hold::{self, Holding};
    use super::super::{Lane, WorkBudget};
    use super::*;
    use crate::{Authority, Caller, Registry, StrokeSession, StrokeStart, StrokeTarget};

    struct InOrder;
    impl Parallel for InOrder {
        fn for_each_index(&self, n: usize, job: &(dyn Fn(usize) + Sync)) {
            for i in 0..n {
                job(i);
            }
        }
    }

    const BUDGET: WorkBudget = WorkBudget { max_jobs: 8, backlog: 1024 };

    /// A session with wet tails on, a land object, and a land stroke on it sealed after its tail
    /// was computed as it was drawn: its transaction.
    fn sealed_on_land() -> (Session, TxId) {
        let (s, tx, _) = sealed_on_land_with(|_| {}, true, false);
        (s, tx)
    }

    /// [`sealed_on_land`], `before` run on the session before the stroke begins, its tail computed
    /// as it is drawn when `warm`, and with `held` its last revision taken out on the tail lane
    /// before the seal (the batch returned): its transaction.
    fn sealed_on_land_with(before: impl FnOnce(&mut Session), warm: bool, held: bool) -> (Session, TxId, Option<super::super::WorkBatch>) {
        let r = Registry::with_all_tools().unwrap();
        let mut s = Session::new().with_look(crate::looks::development(MapKind::World).unwrap()).with_packs([crate::looks::development_pack().unwrap()]);
        let authority = Authority::without_files(Caller::Cli);
        let invoke =
            |s: &mut Session, name: &str, params: serde_json::Value| r.invoke(s, name, params, &authority, &CancelToken::new(), &NoProgress).unwrap().value;
        invoke(&mut s, "map.new", json!({"kind": "world"}));
        let samples = json!([{"t_ms": 0.0, "x": 0.0, "y": 0.0, "scale": 0.5}, {"t_ms": 8.0, "x": 120.0, "y": 40.0, "scale": 0.5}]);
        let made = invoke(
            &mut s,
            "brush.stroke",
            json!({"brush": {"id": "land-rough", "version": 1}, "mode": "add", "new": {"kind": "region", "core": "world.land"}, "input": {"device": "mouse", "samples": samples}}),
        );
        let object = ObjectId::from_raw(made["ids"]["object"].as_u64().unwrap()).unwrap();
        s.set_wet_tails(true);
        s.work(&InOrder, BUDGET).unwrap();
        before(&mut s);
        let brush = BrushRef { id: BrushId::new("land-rough").unwrap(), version: 1 };
        let start = StrokeStart { target: StrokeTarget::Object(object), brush, mode: Mode::Add, device: Device::Mouse, seed: None, roughness: None };
        let mut b = StrokeSession::begin(&mut s, start, &Authority::without_files(Caller::Ui)).unwrap();
        let samples: Vec<Sample> = (0..36)
            .map(|i| {
                let t = f64::from(i);
                Sample { t_ms: 8.0 * t, x: 40.0 + 2.0 * t, y: 30.0 + 0.5 * t, scale: 0.5, pressure: None, tilt: None, twist: None, tool: Tool::Mouse }
            })
            .collect();
        let (rest, last) = samples.split_at(samples.len() - 6);
        for chunk in rest.chunks(6) {
            b.push(&mut s, chunk).unwrap();
            if warm {
                s.work(&InOrder, BUDGET).unwrap();
            }
        }
        b.push(&mut s, last).unwrap();
        let batch = if held { s.take_work(Lane::Tail, BUDGET).unwrap() } else { None };
        if !held && warm {
            s.work(&InOrder, BUDGET).unwrap();
        }
        let tx = b.tx();
        b.seal(&mut s).unwrap();
        (s, tx, batch)
    }

    /// The scheduler's mandatory memory walked afresh (the pending edits', and each final's parts
    /// counted from what it holds, its worker once whether home or out), and the tables the
    /// cached counts keep beside it: a charge is between the walk and the walk with its tables.
    fn fresh_walk(s: &Session) -> (u64, u64) {
        let mut hp = s.pending.walk_held();
        let mut tables = s.pending.held().table_bytes();
        for f in s.work.finals.map.values() {
            let land = &f.land;
            hp.owned = hp.owned.saturating_add(hold::chain(land.stable.capacity())).saturating_add(hold::chain(land.tail.capacity()));
            if let Some(b) = &land.base {
                hp.object(b);
            }
            tables = tables.saturating_add(land.base_held.table_bytes());
            hp.owned = hp.owned.saturating_add(land.worker_bytes);
            if let Some(e) = &land.edge {
                hold::detailed_shared(&mut hp, e);
            }
            tables = tables.saturating_add(land.edge_held.table_bytes());
            hp.owned = hp.owned.saturating_add(f.cells.as_ref().map_or(0, OutlineCells::heap_bytes));
            let results = f.result.iter().map(|(r, h)| (r, h)).chain([&land.board.shown, &land.board.newest].into_iter().flatten().map(|(_, r, h)| (r, h)));
            for (r, held) in results {
                let mut one = Holding::default();
                hold::tail_result_held(&mut one, r);
                hp.add(&one);
                tables = tables.saturating_add(held.table_bytes()).saturating_add(fantasymapcraft_doc::memory::ARC_HEADER);
            }
        }
        for c in s.work.finals.claims.values() {
            let mut one = Holding::default();
            hold::tail_result_held(&mut one, &c.result);
            hp.add(&one);
            tables = tables.saturating_add(c.held.table_bytes()).saturating_add(fantasymapcraft_doc::memory::ARC_HEADER);
        }
        if let Some(out) = s.work.lanes.out(Lane::Tail) {
            tables = tables.saturating_add(out.held.table_bytes());
            // The job's chain once the final's is another (the seal finished a new one).
            if let Some(chain) = out.chain.as_ref().filter(|c| s.work.finals.map.values().all(|f| !Arc::ptr_eq(c, &f.land.stable))) {
                hp.owned = hp.owned.saturating_add(hold::chain(chain.capacity()));
            }
        }
        (hp.freeze().upper(), tables)
    }

    fn assert_charged_once(s: &Session, when: &str) {
        let (walk, tables) = fresh_walk(s);
        let charge = s.mandatory_charge();
        assert!(charge >= walk, "{when}: charged {charge}, less than the walk {walk}");
        assert!(charge <= walk.saturating_add(tables), "{when}: charged {charge}, more than the walk {walk} with its tables {tables}");
        assert_eq!(charge, s.mandatory_held().upper(), "{when}: the cached sum stood in for a walk");
        assert!(s.scheduler_held().upper() >= charge, "{when}: the scheduler holds less than its mandatory part");
    }

    #[test]
    fn finals_are_charged_once_whether_due_out_or_published() {
        let (mut s, tx) = sealed_on_land();
        assert_eq!(s.final_state(tx), Some(FinalState::Due));
        assert!(s.work.open.is_none() && !s.work.lanes.busy());
        assert_charged_once(&s, "due");
        let batch = s.take_work(Lane::Tail, BUDGET).unwrap().expect("the final is due");
        assert_eq!(s.final_state(tx), Some(FinalState::Out));
        assert_charged_once(&s, "out");
        let done = batch.run(&InOrder);
        s.finish_work(done).unwrap();
        assert_eq!(s.final_state(tx), Some(FinalState::Published));
        assert!(!s.work.lanes.busy());
        assert_charged_once(&s, "published");
    }

    /// T2: also waiting for the open revision lent at its seal, unmade for room, refused, and
    /// claimed past its commit.
    #[test]
    fn finals_are_charged_once_awaiting_unmade_refused_or_claimed() {
        let (mut s, tx, batch) = sealed_on_land_with(|_| {}, true, true);
        assert_eq!(s.final_state(tx), Some(FinalState::AwaitsOpen));
        assert!(s.work.lanes.busy());
        assert_charged_once(&s, "awaiting the lent open revision");
        s.finish_work(batch.expect("the open revision was taken").run(&InOrder)).unwrap();
        assert_charged_once(&s, "the open revision home");

        let (mut s, tx) = sealed_on_land();
        let limits = s.memory_limits();
        s.measure_memory();
        let charged = s.memory().derived;
        s.set_memory_limits(crate::MemoryLimits { derived_cap: charged.saturating_add(1), ..limits }).unwrap();
        assert!(s.take_work(Lane::Tail, BUDGET).unwrap().is_none(), "a final without room was taken");
        assert_eq!(s.final_state(tx), Some(FinalState::Unmade(FinalUnmade::Room)));
        assert_charged_once(&s, "unmade for room");
        s.set_memory_limits(limits).unwrap();

        let tiny = |s: &mut Session| {
            s.set_tail_edge_budget(Some(fantasymapcraft_region::EdgeBudget { max_samples: 1, ..fantasymapcraft_region::EdgeBudget::default() }))
        };
        let (mut s, tx, _) = sealed_on_land_with(tiny, false, false);
        // Its local run misses first, then the whole run is refused.
        for _ in 0..4 {
            if let Some(batch) = s.take_work(Lane::Tail, BUDGET).unwrap() {
                s.finish_work(batch.run(&InOrder)).unwrap();
            }
        }
        assert_eq!(s.final_state(tx), Some(FinalState::Refused(FinalRefused::EdgeBudget)));
        assert_charged_once(&s, "refused");

        let (mut s, tx) = sealed_on_land();
        let batch = s.take_work(Lane::Tail, BUDGET).unwrap().expect("the final is due");
        s.finish_work(batch.run(&InOrder)).unwrap();
        assert!(s.claim_sealed_tail(tx));
        while s.pending().next().is_some() {
            s.work(&InOrder, BUDGET).unwrap();
            s.commit_ready();
        }
        assert!(s.work.finals.map.is_empty() && s.work.finals.claims.contains_key(&tx));
        assert_charged_once(&s, "claimed past its commit");
    }

    /// S2 (rule 15): a final that does not know its object is never reported claimed, since its
    /// commit could not keep the claim.
    #[test]
    fn a_final_without_its_object_is_not_claimed() {
        let (mut s, tx) = sealed_on_land();
        let batch = s.take_work(Lane::Tail, BUDGET).unwrap().expect("the final is due");
        s.finish_work(batch.run(&InOrder)).unwrap();
        assert!(s.sealed_tail(tx).is_some());
        if let Some(f) = s.work.finals.map.get_mut(&tx) {
            f.object = None;
        }
        assert!(!s.claim_sealed_tail(tx), "a claim its commit drops is reported");
    }
}
