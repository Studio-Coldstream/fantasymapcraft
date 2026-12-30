//! Rough edges on the canvas (#328 PR 4a): each visible land region's whole rough edge worked out
//! on a [`Worker`], off the frame, by `derive::GivenEdge::work_out` at the export's settings
//! ([`LandSettings::painted`]), and kept for the tiles, the navigator and [`super::draw`]'s lists,
//! which draw them through `derive::build_host_list` and never work one out themselves.
//!
//! **Three states per land**, read from what is kept against the land's key as it is now
//! (`derive::land_keys`): *missing or stale*, drawn flat from the stored outline while its edge
//! is worked out (said, [`Edges::notes`]); *current and refused* (past the edge's budget, or a
//! brush refused), drawn flat for good and said by the list; *ready*, drawn rough, with the water
//! line and ripples made from its edge (`derive::GivenSet`, worked out next, under
//! [`super::coasts::COAST_STEPS`]), so they follow the coast drawn. A kept edge
//! whose land has changed is never drawn (a list takes an edge only for its key) and goes.
//!
//! **One at a time**, as [`super::coasts`]: the lands on screen first, then the rest in drawing
//! order. The worker is cancelled when its land is edited again or goes, and the next starts once
//! it has ended, so edits quickly after each other never have two at work; its result is then
//! thrown away. An edge under way runs to its end, within its budget: about 2 ms for each 1,000
//! points of rough coast (12 ms for 6,000).
//!
//! **After an edit** the ripples of the land as it was, with the edge they were made from, are kept until the new ones
//! arrive ([`Earlier`]): only those near where the two rough coasts differ are worked out again
//! (`derive::GivenSet::again_within`, the same to the bit), or all where that cannot be. Never drawn, and the first to go when
//! room is short.
//!
//! **Drawn again where it lands**: each edge kept bumps [`Edges::generation`] (in the kept list's
//! key, `tiles::Listed`) and hands the frame the area it changes (the land as stored and as drawn
//! rough, grown by the water line's reach): only the tiles that meet it are drawn again
//! (`Canvas::lands_arrived`).
//!
//! **A new view waits** ([`Edges::holding`]): while an edge that can show on screen is worked out,
//! at most [`EDGE_WAIT_MS`] (its ripples alone at most [`super::coasts::COAST_WAIT_MS`], as they
//! can take seconds on a large coast), its tiles are not drawn and the old picture stays, the wet stroke
//! over it: at pen-up a stroke keeps its painted look until its land is drawn rough, never smooth
//! between (D196). Past the wait the land is drawn flat, said, then rough.
//!
//! **Counted** with the canvas's caches ([`Edges::bytes`]); past [`EDGE_SHARE`] of their
//! allowance the largest goes, a land's ripples or its edge with them, and it is drawn without
//! for want of room, said, until there is room for it again (an export beside the canvas takes
//! nearly all there is, and gives it back). So are ripples that lacked working memory
//! ([`super::coasts::again_in`]).

use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use fantasymapcraft_base::{Explain, ObjectId};
use fantasymapcraft_derive::{
    Brushes, Budget, COAST_MAX_BYTES, CancelToken, ConsequenceKey, DeriveError, EdgeKey, GivenEdge, GivenLands, GivenSet, LandKeys, LandSettings, NoProgress,
    ViewId, Work, land_keys, pinned_packs,
};
use fantasymapcraft_doc::{Map, NodeKind, Object, PaintedKind, Payload};
use fantasymapcraft_geom::{BooleanBudget, GridPoint, GridRect};
use fantasymapcraft_pack::{Look, Pack, PackKey, Style, StyleKey};

use crate::i18n::{message, tr};
use crate::jobs::Worker;

/// Whether the editor's canvas draws lands rough, as exports do: a stroke's tip is smooth under the
/// pen, and its land turns rough once, when it dries (D196). Tests turn it off
/// (`Editor::set_rough_canvas`): every land is then drawn smooth, and the lists say so.
pub const ROUGH_CANVAS: bool = true;

/// The share of the canvas's cache allowance the rough edges may keep; past it the largest goes.
/// (One over this: a quarter, beside the coast treatments' half.)
pub const EDGE_SHARE: u64 = 4;

/// How long a new view's tiles wait for the rough edges it changed before they are drawn without
/// them, in milliseconds (D197: a land drawn within 0.6 s of pen-up on the largest map).
pub const EDGE_WAIT_MS: f64 = 500.0;

/// A land whose edge the view wants: its keys as it is now and its stored outline's bounds.
struct Land {
    id: ObjectId,
    keys: LandKeys,
    bounds: Option<GridRect>,
}

/// What a worker makes of a land: its edge, then what is drawn from it.
enum Made {
    Edge(Arc<GivenEdge>),
    Set(Arc<GivenSet>),
}

type Job = Worker<Result<(Made, bool), DeriveError>>;

/// A land's set from before its last edit and the edge it was made from, with what they keep in bytes.
#[derive(Clone)]
struct Earlier {
    edge: Arc<GivenEdge>,
    set: Arc<GivenSet>,
    bytes: u64,
}

/// A cancelled worker that has not ended: what it was allowed and what it works from stay counted.
struct Stopping {
    worker: Job,
    allowed: u64,
    earlier: Option<Earlier>,
}

/// A worker under way: the land, the object as it was read (an edit replaces it), whether it makes
/// its set, the working memory it was allowed, and the earlier set it works from.
struct Running {
    id: ObjectId,
    object: Arc<Object>,
    set: bool,
    allowed: u64,
    earlier: Option<Earlier>,
    worker: Job,
}

/// What a land is drawn without: for which key, why, and the bytes there must be room for until it is tried again (`None`:
/// never).
struct Left<K> {
    key: K,
    why: String,
    needs: Option<u64>,
}

/// What the lands wanted were read for: the view, the packs (their storage) and the look's styles.
type ReadFor = (ViewId, Vec<usize>, BTreeMap<StyleKey, Style>);

/// The canvas's rough edges (see the [module](self) docs).
pub(crate) struct Edges {
    /// What the lists are built with ([`LandSettings::painted`]; tests may change its budget).
    settings: LandSettings,
    /// The edges kept, by land, and what each keeps in bytes.
    kept: BTreeMap<ObjectId, (Arc<GivenEdge>, u64)>,
    /// Their water lines and ripples, alike.
    sets: BTreeMap<ObjectId, (Arc<GivenSet>, u64)>,
    /// The sets of lands edited since, until their new ones arrive.
    earlier: BTreeMap<ObjectId, Earlier>,
    /// `kept` and `sets` as the lists take them.
    lands: Arc<GivenLands>,
    bytes: u64,
    wanted: Vec<Land>,
    wanted_for: Option<ReadFor>,
    running: Option<Running>,
    /// The cancelled worker of a land edited since, until it has ended: nothing starts beside it.
    stopping: Option<Stopping>,
    /// Counts what is kept or let go: a list built at another count is built again.
    generation: u64,
    /// The areas edges kept or let go change, not yet taken by the frame.
    touched: Vec<GridRect>,
    /// Lands drawn flat, for their key as it was, and why: until there is room for them, or for good (the worker failed).
    flat: BTreeMap<ObjectId, Left<EdgeKey>>,
    /// Rough lands drawn without their ripples, alike.
    bare: BTreeMap<ObjectId, Left<ConsequenceKey>>,
    /// Lands whose ripples were refused past the working memory they were allowed, for their key as it was, and what they are
    /// tried again in.
    starved: BTreeMap<ObjectId, (ConsequenceKey, u64)>,
    /// The canvas's cache allowance, as of the last frame, and the working memory ripples begun now are allowed of it.
    allowance: u64,
    allowed: u64,
    /// When the tiles began waiting for an edge (the host's monotonic milliseconds), kept while
    /// edits follow each other with one always awaited; and whether that is past its wait.
    since: Option<f64>,
    late: bool,
    /// Tests: how many sets were joined to the one before.
    joined: u64,
    /// Tests: the worker waits before it starts while this is set (development builds only).
    pub(crate) hold: Arc<AtomicBool>,
    /// Whether lands are drawn rough ([`ROUGH_CANVAS`]; tests turn it on).
    on: bool,
}

impl Default for Edges {
    fn default() -> Edges {
        let settings = LandSettings::painted();
        Edges {
            settings,
            kept: BTreeMap::new(),
            sets: BTreeMap::new(),
            earlier: BTreeMap::new(),
            lands: Arc::new(GivenLands::new(settings)),
            bytes: 0,
            wanted: Vec::new(),
            wanted_for: None,
            running: None,
            stopping: None,
            generation: 0,
            touched: Vec::new(),
            flat: BTreeMap::new(),
            bare: BTreeMap::new(),
            starved: BTreeMap::new(),
            allowance: u64::MAX,
            allowed: 0,
            since: None,
            late: false,
            joined: 0,
            hold: Arc::new(AtomicBool::new(false)),
            on: ROUGH_CANVAS,
        }
    }
}

/// Every land region `map` draws: in a visible core layer, not in a hidden layer or group or one
/// at 0 % opacity, in drawing order (as `derive`'s layer walk finds them).
pub(super) fn drawn_regions(map: &Map) -> Vec<ObjectId> {
    let mut out = Vec::new();
    for layer in map.layers().iter().filter(|c| c.visible) {
        let mut hidden = std::collections::BTreeSet::new();
        for node in &layer.nodes {
            if !node.visible || node.opacity == 0 || node.parent.is_some_and(|p| hidden.contains(&p)) {
                hidden.insert(node.id);
                continue;
            }
            if let NodeKind::Layer { objects } = &node.kind {
                out.extend(objects.iter().copied().filter(|&id| outline_bounds(map, id).is_some()));
            }
        }
    }
    out
}

/// The bounds of region `id`'s stored outline; `None` when it is not a painted region (or empty).
fn outline_bounds(map: &Map, id: ObjectId) -> Option<GridRect> {
    match map.object(id)?.payload() {
        Payload::Painted { kind: PaintedKind::Region, painted } => painted.outline.bounds(),
        _ => None,
    }
}

/// The brushes the canvas draws edges with: the export's (`engine::tools`), at full detail.
pub(crate) fn brushes<'a>(packs: &'a [Arc<Pack>], pinned: &'a [PackKey]) -> Brushes<'a> {
    Brushes { packs, pinned, edge_lod: fantasymapcraft_region::Lod::FULL, compose: BooleanBudget::default() }
}

impl Land {
    /// The area it draws in, its edge reaching to `edge`: its water line and ripples too.
    fn area(&self, edge: Option<GridRect>) -> Option<GridRect> {
        let drawn = [self.bounds, edge].into_iter().flatten().reduce(GridRect::union)?;
        Some(grown(drawn, self.keys.consequence.set().reach().saturating_add(8)))
    }

    /// Whether it can show in `area`.
    fn shows(&self, area: Option<GridRect>) -> bool {
        matches!((self.area(None), area), (Some(b), Some(area)) if b.intersects(&area))
    }
}

fn grown(r: GridRect, by: i64) -> GridRect {
    let (a, b) = (r.min(), r.max());
    GridRect::new(GridPoint::new(a.x.saturating_sub(by), a.y.saturating_sub(by)), GridPoint::new(b.x.saturating_add(by), b.y.saturating_add(by)))
}

#[cfg(debug_assertions)]
fn wait_while_held(hold: &AtomicBool, cancel: &CancelToken) {
    while hold.load(std::sync::atomic::Ordering::Relaxed) && !cancel.is_cancelled() {
        std::thread::park_timeout(std::time::Duration::from_millis(2));
    }
}

#[cfg(not(debug_assertions))]
fn wait_while_held(_: &AtomicBool, _: &CancelToken) {}

impl Edges {
    /// What the lists are given: the edges kept, at the canvas's settings; `None` while lands are
    /// drawn flat ([`ROUGH_CANVAS`]).
    pub(crate) fn lands(&self) -> Option<Arc<GivenLands>> {
        self.on.then(|| Arc::clone(&self.lands))
    }

    /// What the edges and sets keep and the working memory a worker was allowed, until it has
    /// ended, in bytes (counted with the canvas's caches).
    pub(crate) fn bytes(&self) -> u64 {
        // An earlier set let go stays counted while its worker holds it.
        let held = |e: &Option<Earlier>| e.as_ref().filter(|e| !self.earlier.values().any(|k| Arc::ptr_eq(&k.set, &e.set))).map_or(0, |e| e.bytes);
        let running = self.running.as_ref().map_or(0, |r| r.allowed.saturating_add(held(&r.earlier)));
        let stopping = self.stopping.as_ref().map_or(0, |s| s.allowed.saturating_add(held(&s.earlier)));
        self.bytes.saturating_add(running).saturating_add(stopping)
    }

    /// The count a list drawn now is drawn at (see the [module](self) docs).
    pub(crate) fn generation(&self) -> u64 {
        self.generation
    }

    /// Whether a worker is busy, a cancelled one too: the editor asks for frames to see it finish.
    pub(crate) fn working(&self) -> bool {
        self.running.is_some() || self.stopping.is_some()
    }

    /// The areas the edges kept or let go since last asked change: the tiles meeting them are
    /// drawn again.
    pub(crate) fn take_touched(&mut self) -> Vec<GridRect> {
        std::mem::take(&mut self.touched)
    }

    /// Land `land`'s kept edge, when it is the one for its key now.
    fn current(&self, land: &Land) -> Option<&GivenEdge> {
        self.kept.get(&land.id).map(|(e, _)| &**e).filter(|e| e.key() == &land.keys.edge)
    }

    /// Whether land `land` is drawn flat (no room, or its worker failed).
    fn left_flat(&self, land: &Land) -> bool {
        self.flat.get(&land.id).is_some_and(|l| l.key == land.keys.edge)
    }

    /// The lands of the view still to be worked out (drawn flat meanwhile).
    fn pending(&self) -> impl Iterator<Item = &Land> + '_ {
        self.wanted.iter().filter(|l| self.current(l).is_none() && !self.left_flat(l))
    }

    /// The rough lands of the view whose water line and ripples are still to be worked out.
    fn unset(&self) -> impl Iterator<Item = &Land> + '_ {
        self.wanted.iter().filter(|l| {
            self.current(l).is_some_and(|e| !e.is_refused())
                && (self.sets.get(&l.id).is_none_or(|(s, _)| s.key() != &l.keys.consequence)
                    || self.starved.get(&l.id).is_some_and(|(k, least)| *k == l.keys.consequence && *least <= self.allowed))
                && self.bare.get(&l.id).is_none_or(|b| b.key != l.keys.consequence)
        })
    }

    /// Whether the tiles showing `area` wait now, given whether they wait for a coast treatment of
    /// the stored outlines (`coasts`, [`super::coasts::Coasts::holding`]): for an edge or its set
    /// too, and for neither once one has been awaited past its wait (the module docs), whatever
    /// edits came meanwhile. `now` is the host's monotonic milliseconds (`None`: nothing waits).
    pub(crate) fn holding(&mut self, coasts: bool, area: Option<GridRect>, now: Option<&mut dyn FnMut() -> f64>) -> bool {
        let awaited = self.on && self.pending().chain(self.unset()).any(|l| l.shows(area));
        let Some(now) = now.filter(|_| awaited) else {
            (self.since, self.late) = (None, awaited);
            return coasts;
        };
        let at = now();
        let wait = if self.pending().any(|l| l.shows(area)) { EDGE_WAIT_MS } else { super::coasts::COAST_WAIT_MS };
        self.late = at - *self.since.get_or_insert(at) >= wait;
        !self.late
    }

    /// Once a frame, for `map`'s view `view` drawn in `look` with `packs`, `on` the map area on
    /// screen, with the canvas's cache `allowance`: takes what the worker finished, keeps the
    /// edges within their share, and starts the next land's edge (one on screen first).
    pub(crate) fn frame(&mut self, map: &Map, view: ViewId, look: &Look, packs: &[Arc<Pack>], on: Option<GridRect>, allowance: u64) {
        if !self.on {
            return;
        }
        self.allowance = allowance;
        self.allowed = (allowance / EDGE_SHARE).min(COAST_MAX_BYTES);
        let storage = || packs.iter().map(|p| Arc::as_ptr(p) as usize);
        if !self.wanted_for.as_ref().is_some_and(|(v, p, s)| *v == view && p.iter().copied().eq(storage()) && *s == look.styles) {
            let pinned = pinned_packs(map);
            let brushes = brushes(packs, &pinned);
            self.wanted = drawn_regions(map)
                .into_iter()
                .filter_map(|id| Some(Land { id, keys: land_keys(map, look, &brushes, &self.settings, id)?, bounds: outline_bounds(map, id) }))
                .collect();
            self.wanted_for = Some((view, storage().collect(), look.styles.clone()));
            // Only the edges of this view's lands as they are now are kept: one for an older land
            // is never drawn (its key differs), so it goes unseen.
            let now: BTreeMap<ObjectId, &LandKeys> = self.wanted.iter().map(|l| (l.id, &l.keys)).collect();
            let before = (self.kept.len(), self.sets.len());
            // Where one that goes was drawn is drawn again, also when the view is the same.
            for (id, (edge, _)) in &self.kept {
                let key = self.sets.get(id).map(|(s, _)| s.key());
                let gone = now.get(id).is_none_or(|k| k.edge != *edge.key() || key.is_some_and(|key| k.consequence != *key));
                let reach = key.map_or(0, |k| k.set().reach()).saturating_add(8);
                self.touched.extend(edge.bounds().filter(|_| gone).map(|b| grown(b, reach)));
            }
            // An edited land's set is what its next starts from: drawn otherwise, it is of no use.
            for (id, (set, bytes)) in &self.sets {
                if let Some(keys) = now.get(id)
                    && keys.consequence != *set.key()
                    && keys.consequence.set() == set.key().set()
                    && let Some((edge, kept)) = self.kept.get(id)
                {
                    self.earlier.insert(*id, Earlier { edge: Arc::clone(edge), set: Arc::clone(set), bytes: bytes.saturating_add(*kept) });
                }
            }
            self.earlier.retain(|id, e| now.get(id).is_some_and(|k| k.consequence.set() == e.set.key().set() && k.consequence != *e.set.key()));
            self.kept.retain(|id, (e, _)| now.get(id).is_some_and(|k| k.edge == *e.key()));
            self.sets.retain(|id, (s, _)| now.get(id).is_some_and(|k| k.consequence == *s.key()));
            self.flat.retain(|id, l| now.get(id).is_some_and(|n| n.edge == l.key));
            self.bare.retain(|id, l| now.get(id).is_some_and(|n| n.consequence == l.key));
            self.starved.retain(|id, (k, _)| now.get(id).is_some_and(|n| n.consequence == *k));
            if (self.kept.len(), self.sets.len()) != before {
                self.publish();
            } else {
                self.count();
            }
        }
        self.poll();
        // A land edited again or gone: its edge stops.
        if let Some(r) = &self.running
            && !map.object(r.id).is_some_and(|o| Arc::ptr_eq(o, &r.object))
        {
            self.stopping = self.running.take().map(|r| Stopping { worker: r.worker, allowed: r.allowed, earlier: r.earlier });
            if let Some(s) = &self.stopping {
                s.worker.cancel();
            }
        }
        if self.stopping.as_ref().is_some_and(|s| s.worker.poll().is_some()) {
            self.stopping = None;
        }
        self.fit(allowance);
        if self.working() {
            return;
        }
        // On screen first; of those, every edge before any ripples.
        let next = self.pending().map(|l| (l, false)).chain(self.unset().map(|l| (l, true))).min_by_key(|(l, set)| (!l.shows(on), *set));
        if let Some((land, set)) = next
            && let Some(object) = map.object(land.id)
        {
            let (id, settings, hold) = (land.id, self.settings, Arc::clone(&self.hold));
            let allowed = if set { self.allowed } else { 0 };
            let from = if set { self.kept.get(&id).map(|(e, _)| (Arc::clone(e), land.keys.consequence.set().clone())) } else { None };
            let earlier = if set { self.earlier.get(&id).cloned() } else { None };
            let held = earlier.clone();
            let (snapshot, packs) = (map.clone(), packs.to_vec());
            let started = Worker::start("rough edge", move |cancel| {
                wait_while_held(&hold, cancel);
                if cancel.is_cancelled() {
                    return Err(DeriveError::Cancelled);
                }
                if let Some((edge, set)) = from {
                    let budget = Budget::new(super::coasts::COAST_STEPS)?;
                    if let Some(before) = &earlier {
                        let mut work = Work::new(budget, cancel, &NoProgress);
                        match GivenSet::again_within((&before.edge, &before.set), &edge, &set, &mut work, allowed) {
                            Ok(Some(joined)) => return Ok((Made::Set(Arc::new(joined)), true)),
                            // Past its steps near the edit: the whole says.
                            Ok(None) | Err(DeriveError::OverBudget { .. }) => {}
                            Err(e) => return Err(e),
                        }
                    }
                    let mut work = Work::new(budget, cancel, &NoProgress);
                    return GivenSet::work_out_within(&edge, &set, &mut work, allowed).map(|s| (Made::Set(Arc::new(s)), false));
                }
                let pinned = pinned_packs(&snapshot);
                GivenEdge::work_out(&snapshot, &brushes(&packs, &pinned), &settings, id).map(|e| (Made::Edge(Arc::new(e)), false))
            });
            match started {
                Ok(worker) => self.running = Some(Running { id, object: Arc::clone(object), set, allowed, earlier: held, worker }),
                Err(why) => self.leave(id, set, why, None),
            }
        }
    }

    /// Takes the worker's result, if it has finished.
    fn poll(&mut self) {
        if let Some(result) = self.running.as_ref().and_then(|r| r.worker.poll()) {
            self.take(result);
        }
    }

    /// Keeps the running worker's `result` when it is for its land as the view has it now.
    fn take(&mut self, result: Result<Result<(Made, bool), DeriveError>, String>) {
        let Some(Running { id, set, allowed, .. }) = self.running.take() else { return };
        let Some(land) = self.wanted.iter().find(|l| l.id == id) else { return };
        match result {
            Ok(Ok((Made::Edge(edge), _))) if *edge.key() == land.keys.edge => {
                let bytes = edge.retained_bytes().unwrap_or(u64::MAX);
                self.touched.extend(land.area(edge.bounds()));
                self.kept.insert(id, (edge, bytes));
                self.publish();
            }
            Ok(Ok((Made::Set(made), joined))) if *made.key() == land.keys.consequence => {
                match made.memory_lacked().and_then(|lacked| super::coasts::again_in(lacked, allowed)) {
                    // The memory they lacked has come back since: they are worked out again.
                    Some(least) if least <= self.allowed => return,
                    Some(least) => self.starved.insert(id, (made.key().clone(), least)),
                    None => self.starved.remove(&id),
                };
                let bytes = made.retained_bytes().unwrap_or(u64::MAX);
                self.touched.extend(land.area(self.current(land).and_then(GivenEdge::bounds)));
                self.sets.insert(id, (made, bytes));
                self.earlier.remove(&id);
                self.joined += u64::from(joined);
                self.publish();
            }
            Ok(Err(e @ DeriveError::OverBudget { .. })) => self.leave(id, set, message(&e.message()), None),
            // Made for an older land, cancelled, or the land is gone: thrown away.
            Ok(_) => {}
            Err(why) => self.leave(id, set, why, None),
        }
    }

    /// Land `id` is drawn flat (or, for its `set`, without its ripples), for its key now, because of `why` (said), until
    /// there is room for `needs` bytes (`None`: for good).
    fn leave(&mut self, id: ObjectId, set: bool, why: String, needs: Option<u64>) {
        let Some(land) = self.wanted.iter().find(|l| l.id == id) else { return };
        if set {
            self.bare.insert(id, Left { key: land.keys.consequence.clone(), why, needs });
        } else {
            self.flat.insert(id, Left { key: land.keys.edge.clone(), why, needs });
        }
        self.earlier.remove(&id);
        self.count();
    }

    /// The lists' lands made again from what is kept, counted, at the next count.
    fn publish(&mut self) {
        let mut lands = GivenLands::new(self.settings);
        for (edge, _) in self.kept.values() {
            lands.give_edge(Arc::clone(edge));
        }
        for (set, _) in self.sets.values() {
            lands.give_set(Arc::clone(set));
        }
        self.lands = Arc::new(lands);
        self.count();
        self.generation = self.generation.wrapping_add(1);
    }

    /// What is kept, counted again.
    fn count(&mut self) {
        let kept = self.kept.values().map(|k| k.1).chain(self.sets.values().map(|s| s.1));
        self.bytes = kept.chain(self.earlier.values().map(|e| e.bytes)).fold(0, u64::saturating_add);
    }

    /// Keeps what is held within [`EDGE_SHARE`] of `allowance`: the earlier sets go first, unsaid; then the largest, a land's ripples
    /// or its edge with them, its land drawn without for want of room (said), until it fits. What went so is worked out again
    /// once there is room for all of it beside the others.
    fn fit(&mut self, allowance: u64) {
        let room = allowance / EDGE_SHARE;
        let mut left = room.saturating_sub(self.bytes);
        let mut stays = |needs: Option<u64>| {
            let fits = needs.filter(|n| *n <= left);
            left = left.saturating_sub(fits.unwrap_or(0));
            fits.is_none()
        };
        self.flat.retain(|_, l| stays(l.needs));
        self.bare.retain(|_, l| stays(l.needs));
        while self.bytes > room {
            if let Some((_, id)) = self.earlier.iter().map(|(id, e)| (e.bytes, *id)).max() {
                self.earlier.remove(&id);
                self.count();
                continue;
            }
            let sizes = self.sets.iter().map(|(id, s)| (s.1, true, *id)).chain(self.kept.iter().map(|(id, k)| (k.1, false, *id)));
            let Some((mut needs, set, id)) = sizes.max() else { break };
            let edge = self.kept.get(&id).and_then(|(e, _)| e.bounds());
            self.touched.extend(self.wanted.iter().find(|l| l.id == id).and_then(|l| l.area(edge)));
            let ripples = self.sets.remove(&id).map_or(0, |s| s.1);
            if !set {
                // Both, or the edge would come back only to go again for its ripples.
                needs = needs.saturating_add(ripples);
                self.kept.remove(&id);
            }
            let why = if set { tr("the canvas's memory has no room for its ripples") } else { tr("the canvas's memory has no room for its rough edge") };
            self.leave(id, set, why.to_owned(), Some(needs));
            self.publish();
        }
    }

    /// What the canvas says of the view's edges (rule 15): that lands are drawn smooth while their
    /// edges are worked out (past the wait), and why any is drawn smooth for good here (a refused edge is said by
    /// the list).
    pub(crate) fn notes(&self) -> Vec<String> {
        let mut notes = Vec::new();
        if self.late && self.pending().next().is_some() {
            notes.push(tr("Some coasts are drawn smooth while their rough edges are worked out; they appear when ready.").to_owned());
        } else if self.late {
            notes.push(tr("Coast ripples are still being worked out; they appear when ready.").to_owned());
        }
        let why = |lead: &str, reasons: std::collections::BTreeSet<&str>| reasons.into_iter().map(|r| [lead, " ", r, "."].concat()).collect::<Vec<_>>();
        notes.extend(why(tr("A coast is drawn smooth:"), self.flat.values().map(|f| f.why.as_str()).collect()));
        notes.extend(why(tr("A coast is drawn without its ripples:"), self.bare.values().map(|b| b.why.as_str()).collect()));
        notes
    }

    /// Tests: whether land `id` is drawn rough (`Some(true)`), flat for good (`Some(false)`:
    /// refused, or no room), or still to be worked out (`None`), as of the last frame.
    pub(crate) fn state(&self, id: ObjectId) -> Option<bool> {
        let land = self.wanted.iter().find(|l| l.id == id)?;
        match self.current(land) {
            Some(e) => Some(!e.is_refused()),
            None => self.left_flat(land).then_some(false),
        }
    }

    /// Tests: the edge budget the canvas draws with from now on (the lists' and the workers').
    pub(crate) fn set_edge_budget(&mut self, budget: fantasymapcraft_region::EdgeBudget) {
        self.settings.edge_budget = budget;
        self.forget();
    }

    /// Tests: whether lands are drawn rough from now on ([`ROUGH_CANVAS`]).
    pub(crate) fn set_on(&mut self, on: bool) {
        self.on = on;
        (self.running, self.stopping, self.late) = (None, None, false);
        self.forget();
    }

    /// Everything kept or wanted let go (the tiles drawn with it drawn again).
    fn forget(&mut self) {
        let drawn: Vec<GridRect> = self.wanted.iter().filter_map(|l| l.area(self.kept.get(&l.id).and_then(|(e, _)| e.bounds()))).collect();
        self.touched.extend(drawn);
        self.kept.clear();
        self.sets.clear();
        self.earlier.clear();
        self.flat.clear();
        self.bare.clear();
        self.starved.clear();
        self.wanted.clear();
        self.wanted_for = None;
        self.publish();
    }

    /// Tests: works out every edge of `map`'s view `view` in `look` with `packs` still to be
    /// worked out, waiting at most `within` for each; whether none is left. In the memory the last frame had, as a frame does.
    pub(crate) fn wait(&mut self, map: &Map, view: ViewId, look: &Look, packs: &[Arc<Pack>], within: std::time::Duration) -> bool {
        let allowance = self.allowance;
        self.frame(map, view, look, packs, None, allowance);
        if let Some(cancelled) = self.stopping.take() {
            if cancelled.worker.wait(within).is_none() {
                self.stopping = Some(cancelled);
                return false;
            }
            self.frame(map, view, look, packs, None, allowance);
        }
        // Each land's edge, its set, and its set once more where that was begun in less memory (a refusal in as much is kept).
        let mut left = self.wanted.len() * 3;
        while let Some(r) = &self.running {
            let Some(result) = r.worker.wait(within).filter(|_| left > 0) else { return false };
            left -= 1;
            self.take(result);
            self.frame(map, view, look, packs, None, allowance);
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::canvas::coasts::tests::{headland, toothed_island};

    const LONG: std::time::Duration = std::time::Duration::from_secs(120);

    /// After a small edit of a long coast its ripples are worked out again from those before, and are the ones its
    /// edge as it is now wants; those before are let go once they are there.
    #[test]
    fn an_edited_coasts_ripples_are_worked_out_again_from_those_before() {
        let (look, mut run, _, map, id) = toothed_island();
        let packs = fantasymapcraft_tools::packs::host_packs().unwrap();
        let mut edges = Edges { on: true, ..Edges::default() };
        assert!(edges.wait(&map, ViewId(1), &look, &packs, LONG), "the island's ripples");
        assert_eq!((edges.joined, edges.sets.len()), (0, 1), "worked out whole, with none before");
        let map = run("brush.stroke", headland(id));
        assert!(edges.wait(&map, ViewId(2), &look, &packs, LONG), "the edited island's ripples");
        assert_eq!((edges.joined, edges.sets.len(), edges.earlier.len()), (1, 1, 0), "worked out again from those before, which are let go");
    }

    /// A land drawn smooth, or without its ripples, for want of room is drawn as before once there is room again; in room that
    /// stays short nothing is made over and over.
    #[test]
    fn what_went_for_want_of_room_is_made_again_when_there_is_room() {
        let (look, _, _, map, id) = toothed_island();
        let packs = fantasymapcraft_tools::packs::host_packs().unwrap();
        let mut edges = Edges { on: true, ..Edges::default() };
        assert!(edges.wait(&map, ViewId(1), &look, &packs, LONG), "the island's ripples");
        let whole = edges.bytes();
        // One byte short of all of it, then short of anything.
        for room in [whole - 1, 0] {
            let mut made = 0;
            loop {
                edges.frame(&map, ViewId(1), &look, &packs, None, room * EDGE_SHARE);
                let Some(running) = &edges.running else { break };
                made += 1;
                assert!(made <= 2, "made over and over in {room} bytes");
                let result = running.worker.wait(LONG).unwrap();
                edges.take(result);
            }
            assert!(edges.bytes() < whole && !edges.notes().is_empty(), "some of it went, said");
            edges.frame(&map, ViewId(1), &look, &packs, None, u64::MAX);
            assert!(edges.wait(&map, ViewId(1), &look, &packs, LONG), "made again with room");
            assert_eq!((edges.bytes(), edges.state(id), edges.notes()), (whole, Some(true), Vec::new()), "all of it is back");
        }
    }

    /// The earlier ripples are counted with the caches, and let go first when room is short, while the edge kept beside them
    /// stays; a worker's stay counted until it has ended.
    #[test]
    fn earlier_ripples_are_counted_and_are_the_first_to_go() {
        let (look, mut run, _, map, id) = toothed_island();
        let packs = fantasymapcraft_tools::packs::host_packs().unwrap();
        let mut edges = Edges { on: true, ..Edges::default() };
        assert!(edges.wait(&map, ViewId(1), &look, &packs, LONG), "the island's ripples");
        let kept = edges.bytes();
        let map = run("brush.stroke", headland(id));
        edges.frame(&map, ViewId(2), &look, &packs, None, u64::MAX);
        assert_eq!((edges.earlier.len(), edges.sets.len(), edges.bytes()), (1, 0, kept), "those before are kept and counted");
        // The new edge, then the worker of its ripples.
        let made = edges.running.as_ref().unwrap().worker.wait(LONG).unwrap();
        edges.take(made);
        edges.frame(&map, ViewId(2), &look, &packs, None, u64::MAX);
        let running = edges.running.as_ref().unwrap();
        assert!(running.earlier.is_some(), "the worker works from them");
        let (allowed, edge) = (running.allowed, edges.kept[&id].1);
        let earlier = edges.earlier[&id].bytes;
        edges.fit(edge * EDGE_SHARE);
        assert!(edges.earlier.is_empty() && edges.kept.contains_key(&id), "the earlier go first");
        assert_eq!(edges.bytes(), edge + allowed + earlier, "still counted while the worker holds them");
        edges.running = None;
        assert_eq!(edges.bytes(), edge, "nothing once it has ended");
    }
}
