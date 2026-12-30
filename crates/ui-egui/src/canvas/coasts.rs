//! Coast treatments on the canvas (R5 CO1b B2 step 5a-ii): each land region's whole treatment
//! (ripples, shallows, hatching; D187) worked out on a [`Worker`], off the frame, once per stored
//! outline, and kept for the tiles, the navigator and [`super::draw`]'s lists, which draw them
//! through `derive::build_display_list_given` and never work one out themselves
//! ([`GivenCoasts::only_given`]): a pan or a zoom costs nothing new, and a frame never waits for
//! a treatment.
//!
//! **One at a time.** The lands to treat are `derive::coast_lands` of the view drawn; those whose
//! treatment can draw on screen first, then the rest in drawing order. The first without a
//! treatment a flat list takes for its stored outline (`GivenCoasts::for_land`: one made
//! otherwise is worked out again) runs, under [`COAST_STEPS`] and cancelled when its land is
//! edited again or leaves the map. The next one starts once the cancelled worker has ended, at its
//! next check, so edits quickly after each other never have two at work. A finished treatment is kept by its
//! object and outline; a refused one (past its steps, or `region`'s own budget) is kept as
//! refused for that outline, said once, and not tried again until the land changes (then a new
//! refusal is said again).
//!
//! **Again near an edit** (#513, second step): an edited land's treatment for its earlier outline
//! is kept (and counted) until its new one arrives, and the worker first works the new one out
//! only near the edit and joins it to that one (`derive::GivenCoast::again_flat_within`, the same
//! treatment as the whole, never an approximation); where that cannot be promised or would not be
//! quicker, it works out the whole. Past [`MAX_SHARE`] these earlier treatments go first, unsaid.
//!
//! **A new view** ([`Coasts::holding`]): while a land whose treatment can draw on screen has none
//! yet, the tiles wait (the canvas keeps the old picture and the wet ink) for at most
//! [`COAST_WAIT_MS`]; then they are drawn without it and the canvas says so. Treatments arriving
//! for lands a list was drawn without are drawn in one redraw ([`Coasts::generation`]): once none
//! of those lands is left, or [`COAST_WAIT_MS`] after the first arrived.
//!
//! **Counted** with the canvas's caches ([`Coasts::bytes`]); past [`MAX_SHARE`] of their allowance
//! the largest treatments go, refused for want of room, so they never take the tiles' room; one
//! is tried again once the allowance has room for it.
//!
//! **Working memory** (#673): a treatment being worked out holds its working memory to an
//! allowance from the session's budget, what the treatments' share of the canvas's allowance has
//! left beside those kept (at most `derive::COAST_MAX_BYTES`), by its run's byte account
//! (`derive::GivenCoast::work_out_flat_within`). The allowance is counted with the caches
//! ([`Coasts::bytes`], so in the session's ledger) from the worker's start until it has ended: a
//! cancelled one until it stops, one whose result is thrown away too. A treatment past it is
//! refused and said, as one past its steps is, and tried again once a good deal more is left it
//! ([`again_in`]): an export beside the canvas takes nearly all there is, and gives it back. One
//! refused only as that memory comes back is tried again at once, and nothing is said.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use fantasymapcraft_base::{Explain, ObjectId};
use fantasymapcraft_derive::{
    Budget, COAST_MAX_BYTES, CancelToken, CoastLand, DeriveError, GivenCoast, GivenCoasts, GivenFor, NoProgress, Notice, ViewId, Work, coast_lands,
    memory_lacked,
};
use fantasymapcraft_doc::{CoreKind, Map, Object};
use fantasymapcraft_geom::GridRect;
use fantasymapcraft_pack::{CoastStyle, Look};

use crate::i18n::{message, tr};
use crate::jobs::Worker;

/// The most steps one land's treatment may take on the worker: what it makes, not what each
/// operation might have made before it ran. A land of 64,500 coast vertices, four times the most
/// detailed of the start screen, takes 9.3 million. Steps do not bound working memory (on the
/// start screen's lands it peaks at 5 to 21 MB, 95 MB on the largest map, little more than under
/// 2 million steps, 84 MB): a byte allowance does (#673, the module docs). The retained treatment
/// still has to fit [`MAX_SHARE`] of the caches.
pub const COAST_STEPS: u64 = 16_000_000;

/// How long a new view's tiles wait for the coast treatments it changed before they are drawn
/// without them, in milliseconds (the owner's answer to the plan's question 5 is pending, N132:
/// this is its recommendation).
pub const COAST_WAIT_MS: f64 = 250.0;

/// Whether a wet Land or Sea stroke covers or erases the coast's water line and treatment under
/// the pen (they go with the painted layer's own items in a split tile, `tiles::split_of`), the
/// new shore staying bare until the pen lifts; `false` keeps them below, where they show through
/// a Sea stroke's bay until the pen lifts, as before. The owner's answer to the plan's question 2
/// is pending (N132): this is its recommendation.
pub const COVER_UNDER_THE_PEN: bool = true;

/// Whether the engine's own coast treatments are derived in the editor's sessions
/// (`Session::with_coast_treatments`): off, as the plan's question 3 recommends (N132 pending),
/// until the canvas draws the rough edge (#328); the canvas works its own out ([`Coasts`]).
pub const ENGINE_COAST_TREATMENTS: bool = false;

/// The share of the canvas's cache allowance the treatments may keep; past it the largest goes.
/// (One over this: half.)
pub const MAX_SHARE: u64 = 2;

/// What a worker gives: the treatment, and whether it was joined to an earlier one.
type Outcome = Result<(GivenCoast, bool), DeriveError>;

/// A treatment being worked out: the land, the map it was read from and the object as it was
/// there (an edit replaces it), its worker, the working memory it was allowed, and the earlier
/// treatment it works from, which the worker keeps alive until it ends.
struct Running {
    land: CoastLand,
    map: Map,
    object: Arc<Object>,
    worker: Worker<Outcome>,
    allowed: u64,
    earlier: Option<GivenCoast>,
}

/// The canvas's coast treatments (see the [module](self) docs).
pub(crate) struct Coasts {
    given: GivenCoasts,
    /// Lands' treatments for an earlier outline, kept until the new one arrives: what it is
    /// worked out again from (the module docs).
    earlier: BTreeMap<ObjectId, GivenCoast>,
    /// What `given` and `earlier` keep, in bytes.
    bytes: u64,
    /// The lands to treat for the view `wanted_for` (and the coast tables it was read for).
    wanted: Vec<CoastLand>,
    wanted_for: Option<(ViewId, Vec<(CoreKind, CoastStyle)>)>,
    running: Option<Running>,
    /// The cancelled worker of a land edited since, until it has ended: nothing starts beside it.
    /// With the working memory it was allowed and the earlier treatment it holds, counted until then.
    stopping: Option<(Worker<Outcome>, u64, Option<GivenCoast>)>,
    /// The canvas's cache allowance, as of the last frame: a worker's allowance is a share of it.
    allowance: u64,
    /// The view whose tiles began waiting for a treatment, and when (the host's monotonic
    /// milliseconds).
    since: Option<(ViewId, f64)>,
    /// Whether it has waited past [`COAST_WAIT_MS`] (tiles are drawn without it).
    late: bool,
    /// Counts the treatments that arrived after a list was drawn without them: a tile or the
    /// navigator drawn at another count is drawn again.
    generation: u64,
    /// Lands drawn without their treatment while it was worked out.
    left_out: BTreeSet<ObjectId>,
    /// Treatments that arrived for lands in `left_out` since the last redraw, and when the first
    /// did (`None` without the host's clock).
    arrived: bool,
    arrived_at: Option<f64>,
    /// Lands whose last treatment was refused, and refusals not yet said.
    refused: BTreeSet<ObjectId>,
    fresh: Vec<String>,
    /// Lands refused for want of room, and the bytes their treatment kept: tried again once the
    /// allowance has room for them.
    roomless: std::collections::BTreeMap<ObjectId, u64>,
    /// Lands refused past the working memory they were allowed, and what they are tried again in ([`again_in`]).
    starved: BTreeMap<ObjectId, u64>,
    /// Tests: how many treatments were joined to an earlier one.
    pub(crate) joined: u64,
    /// Steps a treatment may take ([`COAST_STEPS`]; tests make it smaller).
    pub(crate) steps: u64,
    /// Tests: the worker waits before it starts while this is set (development builds only).
    pub(crate) hold: Arc<AtomicBool>,
}

impl Default for Coasts {
    fn default() -> Coasts {
        Coasts {
            // The canvas's tiles keep the paper sheet they make, and make it once (#784).
            given: GivenCoasts::only_given().with_sheets(Arc::default()),
            earlier: BTreeMap::new(),
            bytes: 0,
            wanted: Vec::new(),
            wanted_for: None,
            running: None,
            stopping: None,
            allowance: u64::MAX,
            since: None,
            late: false,
            generation: 0,
            left_out: BTreeSet::new(),
            arrived: false,
            arrived_at: None,
            refused: BTreeSet::new(),
            fresh: Vec::new(),
            roomless: std::collections::BTreeMap::new(),
            starved: BTreeMap::new(),
            joined: 0,
            steps: COAST_STEPS,
            hold: Arc::new(AtomicBool::new(false)),
        }
    }
}

/// The coast tables `look` gives `map`'s core layers.
fn tables(map: &Map, look: &Look) -> Vec<(CoreKind, CoastStyle)> {
    map.layers()
        .iter()
        .filter_map(|c| {
            let key = fantasymapcraft_pack::StyleKey::new(c.kind.id()).ok()?;
            Some((c.kind, look.styles.get(&key)?.coast?))
        })
        .collect()
}

/// Why a treatment was not worked out, in the reader's words; `None` when it was stopped
/// (cancelled), which says nothing.
/// Whether `land`'s treatment can draw in `area` (`None`: anywhere).
fn meets(land: &CoastLand, area: Option<GridRect>) -> bool {
    match (land.reach, area) {
        (Some(reach), Some(area)) => reach.intersects(&area),
        _ => true,
    }
}

fn why_not(e: &DeriveError) -> Option<String> {
    match e {
        DeriveError::Cancelled => None,
        DeriveError::OverBudget { .. } => Some(tr("this coast is too large to work them out within the canvas's budget").to_owned()),
        e if memory_lacked(e).is_some() => Some(tr("this coast is too large to work them out within the canvas's memory").to_owned()),
        other => Some(message(&other.message())),
    }
}

/// The working memory a treatment refused in `allowed` bytes, where it lacked `lacked`, is tried again in: an eighth more at
/// least, so that an allowance that wavers does not have it made again and again. `None` where it had the most there is.
pub(super) fn again_in(lacked: u64, allowed: u64) -> Option<u64> {
    (allowed < COAST_MAX_BYTES).then(|| lacked.max(allowed.saturating_add(allowed / 8)).min(COAST_MAX_BYTES))
}

#[cfg(debug_assertions)]
fn wait_while_held(hold: &AtomicBool, cancel: &CancelToken) {
    while hold.load(std::sync::atomic::Ordering::Relaxed) && !cancel.is_cancelled() {
        std::thread::park_timeout(std::time::Duration::from_millis(2));
    }
}

#[cfg(not(debug_assertions))]
fn wait_while_held(_: &AtomicBool, _: &CancelToken) {}

impl Coasts {
    /// What a list of `map`'s view draws only from: the treatments given.
    pub(crate) fn given(&self) -> &GivenCoasts {
        &self.given
    }

    /// Whether land `id`'s treatment on `map` was refused past its steps (or `region`'s budget),
    /// not for want of room: what the live coast follows ([`super::live`]).
    pub(crate) fn refused_as_large(&self, map: &Map, id: ObjectId) -> bool {
        !self.roomless.contains_key(&id) && matches!(self.given.for_object(map, id), Some(GivenFor::Refused(_)))
    }

    /// Whether land `id` of `map` is too near the map's limits for a coast treatment to be drawn
    /// (its list says so).
    pub(crate) fn near_limits(&self, map: &Map, id: ObjectId) -> bool {
        matches!(self.given.for_object(map, id), Some(GivenFor::Coast(c)) if c.near_limits())
    }

    /// What the treatments keep and the working memory a worker was allowed, in bytes, until it has
    /// ended (counted with the canvas's caches, so in the session's ledger).
    pub(crate) fn bytes(&self) -> u64 {
        self.bytes.saturating_add(self.working_bytes())
    }

    /// What the treatments keep, in bytes: what their share of the allowance holds.
    pub(crate) fn retained(&self) -> u64 {
        self.bytes
    }

    /// The working memory allowed the worker under way and a cancelled one not ended yet, and the
    /// earlier treatments they hold that `earlier` no longer counts (let go to make room, or their
    /// land edited away).
    pub(crate) fn working_bytes(&self) -> u64 {
        let held = |e: Option<&GivenCoast>| match e {
            Some(e) if !self.earlier.values().any(|k| k.shares(e)) => e.retained_bytes().unwrap_or(u64::MAX),
            _ => 0,
        };
        let running = self.running.as_ref().map_or(0, |r| r.allowed.saturating_add(held(r.earlier.as_ref())));
        let stopping = self.stopping.as_ref().map_or(0, |s| s.1.saturating_add(held(s.2.as_ref())));
        running.saturating_add(stopping)
    }

    /// The count a tile or the navigator drawn now is drawn at (see [`Coasts::generation`]).
    pub(crate) fn generation(&self) -> u64 {
        self.generation
    }

    /// Whether a worker is busy, a cancelled one too: the editor asks for frames to see it finish.
    pub(crate) fn working(&self) -> bool {
        self.running.is_some() || self.stopping.is_some()
    }

    /// Once a frame, for `map`'s view `view` drawn in `look`, `on` the map area on screen, with the
    /// canvas's cache `allowance`: takes what the worker finished, and starts the next land's
    /// treatment (one on screen first).
    pub(crate) fn frame(&mut self, map: &Map, view: ViewId, look: &Look, on: Option<GridRect>, allowance: u64) {
        self.allowance = allowance;
        let tables = tables(map, look);
        if self.wanted_for.as_ref().is_none_or(|(v, t)| *v != view || *t != tables) {
            self.wanted = if tables.is_empty() { Vec::new() } else { coast_lands(map, look) };
            self.wanted_for = Some((view, tables));
            // Only this view's lands, with their stored outlines as they are now, are kept; an
            // edited land's treatment, until its next arrives, as where that starts from.
            let keep: BTreeSet<ObjectId> = self.wanted.iter().filter(|l| self.given.for_object(map, l.id).is_some()).map(|l| l.id).collect();
            let wanted: BTreeSet<ObjectId> = self.wanted.iter().map(|l| l.id).collect();
            for id in &wanted {
                if let Some(coast) = self.given.get(*id).filter(|_| !keep.contains(id)) {
                    self.earlier.insert(*id, coast.clone());
                }
            }
            self.earlier.retain(|id, _| wanted.contains(id));
            self.given.retain(|id| keep.contains(&id));
            // A land edited since its refusal is said again if refused again.
            let given = &self.given;
            self.refused.retain(|id| wanted.contains(id) && matches!(given.for_object(map, *id), Some(GivenFor::Refused(_))));
            self.roomless.retain(|id, _| given.get(*id).is_none() && matches!(given.for_object(map, *id), Some(GivenFor::Refused(_))));
            self.starved.retain(|id, _| matches!(given.for_object(map, *id), Some(GivenFor::Refused(_))));
            self.left_out.retain(|id| wanted.contains(id));
            self.count();
        }
        self.poll();
        // A land edited again or gone: its treatment stops.
        if let Some(r) = &self.running
            && !map.object(r.land.id).is_some_and(|o| Arc::ptr_eq(o, &r.object) && self.wanted.contains(&r.land))
        {
            self.stopping = self.running.take().map(|r| (r.worker, r.allowed, r.earlier));
            if let Some((worker, ..)) = &self.stopping {
                worker.cancel();
            }
        }
        if self.stopping.as_ref().is_some_and(|(w, ..)| w.poll().is_some()) {
            self.stopping = None;
        }
        self.ask_again();
        let allowed = self.allowed();
        let next = self.pending(map).min_by_key(|l| !meets(l, on));
        if !self.working()
            && let Some(land) = next
            && let Some(object) = map.object(land.id)
        {
            let (snapshot, steps, hold) = (map.clone(), self.steps, Arc::clone(&self.hold));
            let earlier = self.earlier.get(&land.id).cloned();
            let held = earlier.clone();
            let started = Worker::start("coast treatment", move |cancel| {
                wait_while_held(&hold, cancel);
                let mut work = Work::new(Budget::new(steps)?, cancel, &NoProgress);
                if let Some(earlier) = &earlier
                    && let Some(joined) = GivenCoast::again_flat_within(&snapshot, &land, earlier, &mut work, allowed)?
                {
                    return Ok((joined, true));
                }
                GivenCoast::work_out_flat_within(&snapshot, &land, &mut work, allowed).map(|c| (c, false))
            });
            match started {
                Ok(worker) => self.running = Some(Running { land, map: map.clone(), object: Arc::clone(object), worker, allowed, earlier: held }),
                Err(why) => self.refuse(map, land.id, why),
            }
        }
    }

    /// The working memory the next treatment may hold: what the treatments' share of the allowance
    /// has left beside those kept, at most `derive::COAST_MAX_BYTES` (the module docs).
    fn allowed(&self) -> u64 {
        (self.allowance / MAX_SHARE).saturating_sub(self.bytes).min(COAST_MAX_BYTES)
    }

    /// Lands refused for want of memory are worked out after all where there is room now: for what their treatment kept, beside
    /// the others, or for the working memory it lacked. What was drawn without it meanwhile is drawn again once it arrives.
    /// Refused again, it is not said again.
    fn ask_again(&mut self) {
        let allowed = self.allowed();
        let mut left = (self.allowance / MAX_SHARE).saturating_sub(self.bytes);
        let mut again: Vec<ObjectId> = self.starved.extract_if(.., |_, least| *least <= allowed).map(|(id, _)| id).collect();
        again.extend(
            self.roomless
                .extract_if(.., |_, need| {
                    let fits = *need <= left;
                    left = left.saturating_sub(if fits { *need } else { 0 });
                    fits
                })
                .map(|(id, _)| id),
        );
        for id in again {
            self.given.remove(id);
            self.left_out.insert(id);
        }
    }

    /// The lands of the view drawn still without a treatment (or a refusal) for their stored
    /// outlines.
    fn pending<'a>(&'a self, map: &'a Map) -> impl Iterator<Item = CoastLand> + 'a {
        self.wanted.iter().filter(move |l| self.given.for_land(map, l).is_none()).copied()
    }

    /// Takes the worker's result, if it has finished.
    fn poll(&mut self) {
        if let Some(result) = self.running.as_ref().and_then(|r| r.worker.poll()) {
            self.take(result);
        }
    }

    /// Keeps the running worker's `result`.
    fn take(&mut self, result: Result<Outcome, String>) {
        let Some(Running { land, map: read, allowed, .. }) = self.running.take() else { return };
        match result {
            Ok(Ok((coast, joined))) => {
                self.given.insert(land.id, coast);
                self.refused.remove(&land.id);
                self.starved.remove(&land.id);
                self.joined += u64::from(joined);
            }
            Ok(Err(e)) => {
                let Some(why) = why_not(&e) else { return };
                if let Some(least) = memory_lacked(&e).and_then(|lacked| again_in(lacked, allowed)) {
                    // The memory it lacked has come back since: it is worked out again.
                    if least <= self.allowed() {
                        return;
                    }
                    self.starved.insert(land.id, least);
                }
                self.refuse(&read, land.id, why);
            }
            Err(why) => self.refuse(&read, land.id, why),
        }
        self.earlier.remove(&land.id);
        // Drawn again with the others arriving soon (see `holding`).
        self.arrived |= self.left_out.remove(&land.id);
        self.count();
    }

    /// Keeps land `id`'s refusal (for its outline in `map`) and says it once while the land stays
    /// refused.
    fn refuse(&mut self, map: &Map, id: ObjectId, why: String) {
        self.given.refuse_in(map, id, why.clone());
        if self.refused.insert(id) {
            let layer = self.wanted.iter().find(|l| l.id == id).map_or(CoreKind::WorldLand, |l| l.layer);
            self.fresh.push(message(&Notice::CoastLeftOut { layer, count: 1, reason: why }.message()));
        }
    }

    /// What the treatments keep, counted again.
    fn count(&mut self) {
        let earlier = self.earlier.values().try_fold(0u64, |total, c| total.checked_add(c.retained_bytes()?));
        self.bytes = self.given.retained_bytes().zip(earlier).and_then(|(a, b)| a.checked_add(b)).unwrap_or(u64::MAX);
    }

    /// Keeps what the treatments hold within [`MAX_SHARE`] of `allowance`: the largest go,
    /// refused for want of room (said), until they fit. `map` is the map whose lands they are.
    pub(crate) fn fit(&mut self, allowance: u64, map: &Map) {
        let room = allowance / MAX_SHARE;
        while self.bytes > room {
            // Earlier treatments go first, unsaid: the land is worked out whole instead.
            let earliest = self.earlier.iter().map(|(id, c)| (c.retained_bytes().unwrap_or(u64::MAX), *id)).max();
            if let Some((_, id)) = earliest {
                self.earlier.remove(&id);
                self.count();
                continue;
            }
            let largest = self.given.ids().filter_map(|id| Some((self.given.get(id)?.retained_bytes().unwrap_or(u64::MAX), id))).max();
            let Some((need, id)) = largest else { break };
            self.given.remove(id);
            self.roomless.insert(id, need);
            self.refuse(map, id, tr("the canvas's memory has no room for them").to_owned());
            // Tiles drawn with it are drawn again without it, and say so.
            self.generation = self.generation.wrapping_add(1);
            self.count();
        }
    }

    /// Whether tiles of view `view` showing `area` wait for a treatment now (`now`: the host's
    /// monotonic milliseconds, read only while one is awaited; `None`: nothing waits): while a
    /// land whose treatment can draw there has none and the view has waited less than
    /// [`COAST_WAIT_MS`]. `view` is the stored view: a scale candidate's tiles (D217) wait as
    /// those of the view it is of, so changing the candidate does not wait again. Also redraws,
    /// once, what treatments arrived for (module docs).
    pub(crate) fn holding(&mut self, map: &Map, view: ViewId, area: Option<GridRect>, mut now: Option<&mut dyn FnMut() -> f64>) -> bool {
        if self.arrived {
            let more = self.pending(map).any(|l| self.left_out.contains(&l.id));
            let due = match (more, now.as_mut()) {
                (true, Some(now)) => {
                    let at = now();
                    at - *self.arrived_at.get_or_insert(at) >= COAST_WAIT_MS
                }
                _ => true,
            };
            if due {
                self.generation = self.generation.wrapping_add(1);
                (self.arrived, self.arrived_at) = (false, None);
            }
        }
        let Some(now) = now.filter(|_| self.pending(map).any(|l| meets(&l, area))) else {
            (self.since, self.late) = (None, false);
            return false;
        };
        let at = now();
        let since = match self.since {
            Some((v, since)) if v == view => since,
            _ => {
                self.since = Some((view, at));
                at
            }
        };
        self.late = at - since >= COAST_WAIT_MS;
        !self.late
    }

    /// Notes that a list of `map` over `area` was drawn now: the lands it drew without a
    /// treatment being worked out are drawn again once it arrives.
    pub(crate) fn drawn(&mut self, map: &Map, area: GridRect) {
        let pending: Vec<ObjectId> = self.pending(map).filter(|l| meets(l, Some(area))).map(|l| l.id).collect();
        self.left_out.extend(pending);
    }

    /// Whether the view's tiles are drawn without a treatment still being worked out (past the
    /// wait), as of the last [`Coasts::holding`].
    pub(crate) fn late(&self) -> bool {
        self.late
    }

    /// The refusals of the view's lands, one sentence per layer (`derive`'s notice for them all).
    pub(crate) fn refusals(&self, map: &Map) -> Vec<String> {
        let mut by_layer: std::collections::BTreeMap<CoreKind, (u64, String)> = std::collections::BTreeMap::new();
        for land in &self.wanted {
            if let Some(GivenFor::Refused(why)) = self.given.for_land(map, land) {
                let entry = by_layer.entry(land.layer).or_insert((0, why.to_owned()));
                entry.0 += 1;
            }
        }
        by_layer.into_iter().map(|(layer, (count, reason))| message(&Notice::CoastLeftOut { layer, count, reason }.message())).collect()
    }

    /// The refusals not said yet, each once.
    pub(crate) fn take_fresh(&mut self) -> Vec<String> {
        std::mem::take(&mut self.fresh)
    }

    /// Tests: lets a cancelled worker end, or takes the running one's result, waiting at most
    /// `within`, starting nothing; whether a result was taken.
    pub(crate) fn wait_running(&mut self, within: std::time::Duration) -> bool {
        if self.stopping.as_ref().is_some_and(|(w, ..)| w.wait(within).is_some()) {
            self.stopping = None;
        }
        let Some(result) = self.running.as_ref().and_then(|r| r.worker.wait(within)) else { return false };
        self.take(result);
        true
    }

    /// Tests: the lands whose treatment is kept.
    pub(crate) fn kept(&self) -> Vec<ObjectId> {
        self.given.ids().filter(|id| self.given.get(*id).is_some()).collect()
    }

    /// Tests: works out every land of `map`'s view `view` in `look` still without a treatment,
    /// waiting at most `within` for each; whether none is left.
    pub(crate) fn wait(&mut self, map: &Map, view: ViewId, look: &Look, within: std::time::Duration) -> bool {
        let allowance = self.allowance;
        self.frame(map, view, look, None, allowance);
        if let Some(cancelled) = self.stopping.take() {
            if cancelled.0.wait(within).is_none() {
                self.stopping = Some(cancelled);
                return false;
            }
            self.frame(map, view, look, None, allowance);
        }
        // Each land once, and once more where its worker was begun in less memory than there is now (a refusal in as much is kept).
        let mut left = self.wanted.len() * 2;
        while let Some(r) = &self.running {
            let Some(result) = r.worker.wait(within).filter(|_| left > 0) else { return false };
            left -= 1;
            self.take(result);
            self.frame(map, view, look, None, allowance);
        }
        true
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    /// #649: a cancelled worker may be deep in one geometry step. Until it has ended, the land's
    /// next treatment waits, so edits quickly after each other never have two at work.
    #[test]
    fn an_edited_lands_next_treatment_waits_for_the_cancelled_one() {
        let registry = fantasymapcraft_tools::registry().unwrap();
        let look = fantasymapcraft_tools::packs::host_look(fantasymapcraft_doc::MapKind::World).unwrap();
        let mut session = fantasymapcraft_engine::Session::new().with_packs(fantasymapcraft_tools::packs::host_packs().unwrap()).with_look(look.clone());
        let run = |session: &mut fantasymapcraft_engine::Session, tool: &str, params: serde_json::Value| {
            let authority = fantasymapcraft_engine::Authority::without_files(fantasymapcraft_engine::Caller::Ui);
            registry.invoke(session, tool, params, &authority, &CancelToken::new(), &NoProgress).unwrap();
        };
        run(&mut session, "map.new", crate::app::StartRecipe::empty(fantasymapcraft_doc::MapKind::World, None).map_params());
        run(&mut session, "land.fill_polygon", serde_json::json!({ "rings": [[[0.0, 0.0], [300.0, 0.0], [0.0, 300.0]]] }));
        let mut coasts = Coasts::default();
        let frame = |coasts: &mut Coasts, session: &fantasymapcraft_engine::Session| {
            let (map, view) = session.view();
            coasts.frame(map.unwrap(), view, &look, None, u64::MAX);
        };
        frame(&mut coasts, &session);
        let (let_go, held) = std::sync::mpsc::channel::<()>();
        let stuck = Worker::start("stuck", move |_| {
            let _ = held.recv();
            Err(DeriveError::Cancelled)
        });
        coasts.running.as_mut().unwrap().worker = stuck.unwrap();
        // The land goes and comes back: its treatment is wanted again.
        for tool in ["history.undo", "history.redo"] {
            run(&mut session, tool, serde_json::Value::Null);
            frame(&mut coasts, &session);
            assert!(coasts.running.is_none() && coasts.working(), "{tool}: nothing starts beside the cancelled worker, and frames are asked for");
        }
        drop(let_go);
        while coasts.running.is_none() {
            frame(&mut coasts, &session);
            std::thread::yield_now();
        }
    }

    /// A World map in the host's look with one triangle of land 300 map units across, and a way to
    /// run a command on it.
    fn triangle() -> (fantasymapcraft_engine::Session, Look, impl Fn(&mut fantasymapcraft_engine::Session, &str, serde_json::Value)) {
        let registry = fantasymapcraft_tools::registry().unwrap();
        let look = fantasymapcraft_tools::packs::host_look(fantasymapcraft_doc::MapKind::World).unwrap();
        let mut session = fantasymapcraft_engine::Session::new().with_packs(fantasymapcraft_tools::packs::host_packs().unwrap()).with_look(look.clone());
        let run = move |session: &mut fantasymapcraft_engine::Session, tool: &str, params: serde_json::Value| {
            let authority = fantasymapcraft_engine::Authority::without_files(fantasymapcraft_engine::Caller::Ui);
            registry.invoke(session, tool, params, &authority, &CancelToken::new(), &NoProgress).unwrap();
        };
        run(&mut session, "map.new", crate::app::StartRecipe::empty(fantasymapcraft_doc::MapKind::World, None).map_params());
        run(&mut session, "land.fill_polygon", serde_json::json!({ "rings": [[[0.0, 0.0], [300.0, 0.0], [0.0, 300.0]]] }));
        (session, look, run)
    }

    /// #673: the working memory a treatment is allowed is counted with the caches, so in the
    /// session's ledger, from its worker's start until the worker has ended: its land edited away,
    /// the cancelled worker still counts while it runs on, and nothing does once it has stopped
    /// (its result thrown away).
    #[test]
    fn a_treatments_allowance_is_counted_until_its_worker_has_ended() {
        let (mut session, look, run) = triangle();
        let mut coasts = Coasts::default();
        let frame = |coasts: &mut Coasts, session: &fantasymapcraft_engine::Session| {
            let (map, view) = session.view();
            coasts.frame(map.unwrap(), view, &look, None, 256 << 20);
        };
        frame(&mut coasts, &session);
        let allowed = coasts.working_bytes();
        assert!(coasts.running.is_some() && allowed > 0 && coasts.bytes() >= allowed, "counted from the start: {allowed}");
        // A worker that runs on until it is let go, in the real one's place.
        let (let_go, held) = std::sync::mpsc::channel::<()>();
        let stuck = Worker::start("stuck", move |_| {
            let _ = held.recv();
            Err(DeriveError::Cancelled)
        });
        coasts.running.as_mut().unwrap().worker = stuck.unwrap();
        run(&mut session, "history.undo", serde_json::Value::Null);
        frame(&mut coasts, &session);
        assert!(coasts.running.is_none(), "the land is gone: its treatment is cancelled");
        assert_eq!(coasts.working_bytes(), allowed, "still counted while the cancelled worker runs on");
        drop(let_go);
        while coasts.working() {
            frame(&mut coasts, &session);
            std::thread::yield_now();
        }
        assert_eq!(coasts.bytes(), 0, "nothing counted once it has ended");
    }

    /// #673: a land whose treatment needs more working memory than its share of the canvas's
    /// allowance leaves it is refused cleanly, said once as one past its steps is (in the
    /// canvas's words, naming its memory), kept refused, and leaves nothing of its allowance
    /// counted; with room, the same land's treatment is worked out and kept.
    #[test]
    fn a_treatment_past_its_working_memory_is_refused_said_and_leaves_nothing_counted() {
        let (session, look, _) = triangle();
        let within = std::time::Duration::from_secs(60);
        let worked = |allowance: u64| {
            let mut coasts = Coasts::default();
            let (map, view) = session.view();
            coasts.frame(map.unwrap(), view, &look, None, allowance);
            assert!(coasts.working_bytes() > 0, "a worker started");
            assert!(coasts.wait_running(within), "the worker ended");
            coasts
        };
        let mut small = worked(1 << 20);
        let said = small.take_fresh();
        assert!(small.kept().is_empty() && said.len() == 1 && said[0].contains("memory"), "refused and said: {said:?}");
        assert_eq!(small.working_bytes(), 0, "nothing of its allowance counted once refused");
        let (map, view) = session.view();
        small.frame(map.unwrap(), view, &look, None, 1 << 20);
        assert!(!small.working() && small.take_fresh().is_empty(), "kept refused, said once");
        let roomy = worked(256 << 20);
        assert_eq!(roomy.kept().len(), 1, "with room, the same land's treatment is kept");
    }

    /// Refused for want of working memory, a land's treatment is worked out once there is a good deal more, and what was
    /// drawn without it is drawn again; one whose memory came back before its refusal was read is never said to be left out.
    #[test]
    fn a_treatment_that_lacked_memory_is_made_once_there_is_more() {
        let (session, look, _) = triangle();
        let (map, view) = session.view();
        let map = map.unwrap();
        let within = std::time::Duration::from_secs(60);
        for late in [false, true] {
            let mut coasts = Coasts::default();
            coasts.frame(map, view, &look, None, 1 << 20);
            if !late {
                assert!(coasts.wait_running(within) && coasts.take_fresh().len() == 1, "refused, and said");
                coasts.frame(map, view, &look, None, (1 << 20) + 4096);
                assert!(!coasts.working(), "not begun again for a little more");
            }
            let drawn = coasts.generation();
            coasts.drawn(map, map.meta().extent);
            coasts.frame(map, view, &look, None, 256 << 20);
            while coasts.running.is_some() {
                assert!(coasts.wait_running(within) || coasts.kept().is_empty(), "the worker ended");
                coasts.frame(map, view, &look, None, 256 << 20);
            }
            coasts.holding(map, view, None, None);
            assert_eq!((coasts.kept().len(), coasts.take_fresh()), (1, Vec::new()), "late: {late}: made, and no more said");
            assert!(coasts.generation() != drawn, "late: {late}: drawn again with it");
        }
    }

    /// A World map in the host's look, a way to run a command on it (giving the map after), and
    /// one square island 3,200 map units across, toothed all round (no long edge), with its
    /// treatment worked out and kept: the map and the island.
    pub(in crate::canvas) fn toothed_island() -> (Look, impl FnMut(&str, serde_json::Value) -> Map, Coasts, Map, ObjectId) {
        let registry = fantasymapcraft_tools::registry().unwrap();
        let look = fantasymapcraft_tools::packs::host_look(fantasymapcraft_doc::MapKind::World).unwrap();
        let mut session = fantasymapcraft_engine::Session::new().with_packs(fantasymapcraft_tools::packs::host_packs().unwrap()).with_look(look.clone());
        let mut run = move |tool: &str, params: serde_json::Value| {
            let authority = fantasymapcraft_engine::Authority::without_files(fantasymapcraft_engine::Caller::Ui);
            registry.invoke(&mut session, tool, params, &authority, &CancelToken::new(), &NoProgress).unwrap();
            session.view().0.unwrap().clone()
        };
        run("map.new", crate::app::StartRecipe::empty(fantasymapcraft_doc::MapKind::World, None).map_params());
        // A square island 3,200 map units across, toothed all round (no long edge).
        let (half, teeth) = (1600.0, 800);
        let step = 2.0 * half / f64::from(teeth);
        let mut ring = Vec::new();
        for side in 0..4 {
            for i in 0..teeth {
                let along = -half + f64::from(i) * step;
                let (a, b) = [
                    ([along, -half], [along + step / 2.0, -half + 1.0]),
                    ([half, along], [half - 1.0, along + step / 2.0]),
                    ([-along, half], [-along - step / 2.0, half - 1.0]),
                    ([-half, -along], [-half + 1.0, -along - step / 2.0]),
                ][side];
                ring.extend([a, b]);
            }
        }
        let map = run("land.fill_polygon", serde_json::json!({ "rings": [ring] }));
        let mut coasts = Coasts::default();
        assert!(coasts.wait(&map, ViewId(1), &look, std::time::Duration::from_secs(120)), "the island's treatment");
        let id = coasts.kept()[0];
        (look, run, coasts, map, id)
    }

    /// A short stroke of land on the toothed island's south coast, as the Land brush paints it.
    pub(in crate::canvas) fn headland(id: ObjectId) -> serde_json::Value {
        let samples = serde_json::json!([{"t_ms": 0.0, "x": -10.0, "y": -1602.0, "scale": 0.3}, {"t_ms": 8.0, "x": 10.0, "y": -1602.0, "scale": 0.3}]);
        serde_json::json!({"brush": {"id": "land-rocky", "version": 1}, "mode": "add", "target": id.raw(), "input": {"device": "mouse", "samples": samples}})
    }

    /// #513, second step: after a small edit of a long coast, the land's next treatment is worked
    /// out again from the one kept for its earlier outline, not whole, and is the one a list takes
    /// for the outline as it is now; the earlier one is let go once it has.
    #[test]
    fn an_edited_coasts_treatment_is_worked_out_again_from_the_one_before() {
        let (look, mut run, mut coasts, _, id) = toothed_island();
        let map = run("brush.stroke", headland(id));
        assert!(coasts.wait(&map, ViewId(2), &look, std::time::Duration::from_secs(120)), "the edited island's treatment");
        assert_eq!(coasts.joined, 1, "worked out again from the one before");
        let land = coast_lands(&map, &look).into_iter().find(|l| l.id == id).unwrap();
        assert!(matches!(coasts.given().for_land(&map, &land), Some(GivenFor::Coast(_))), "the one the list takes now");
        assert!(coasts.earlier.is_empty(), "the one before is let go");
    }

    /// Codex's review of #748: the earlier treatment a worker works from stays counted until the
    /// worker ends, though it is let go to make room while the worker runs, or its land is edited
    /// again and the worker cancelled.
    #[test]
    fn an_earlier_treatment_stays_counted_while_its_worker_holds_it() {
        let (look, mut run, mut coasts, _, id) = toothed_island();
        let map = run("brush.stroke", headland(id));
        coasts.frame(&map, ViewId(2), &look, None, u64::MAX);
        let earlier = coasts.earlier[&id].retained_bytes().unwrap();
        // A worker that runs on until it is let go, in the real one's place.
        let (let_go, held) = std::sync::mpsc::channel::<()>();
        let stuck = Worker::start("stuck", move |_| {
            let _ = held.recv();
            Err(DeriveError::Cancelled)
        });
        let running = coasts.running.as_mut().unwrap();
        assert!(running.earlier.is_some(), "the worker works from the earlier treatment");
        running.worker = stuck.unwrap();
        let allowed = coasts.working_bytes();
        coasts.fit(0, &map);
        assert!(coasts.earlier.is_empty(), "let go to make room");
        assert_eq!(coasts.working_bytes(), allowed + earlier, "still counted while its worker holds it");
        let map = run("history.undo", serde_json::Value::Null);
        coasts.frame(&map, ViewId(3), &look, None, 0);
        assert!(coasts.running.is_none() && coasts.working_bytes() >= earlier, "the land edited again: still counted while the cancelled worker runs on");
        drop(let_go);
        coasts.wait_running(std::time::Duration::from_secs(60));
        assert_eq!(coasts.working_bytes(), 0, "nothing once it has ended");
    }
}
