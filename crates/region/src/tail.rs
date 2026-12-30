//! The worker-computed rough tail of a land stroke (CONCEPT §2.8 "Answer to D-l", §9 item 2;
//! P1-C2): H2's fallback, since the GPU's displacement before validation could not preview a
//! rough coast closely enough (P1-G4).
//!
//! **The worker** ([`TailWorker`]) computes, for each revision of an open stroke's input, what
//! the dry side would draw: the speculative outline ([`super::Speculative`]) and its rough edge,
//! limited and validated ([`super::derive_calmed`]), by the same code that makes the dry edge.
//! A result ([`TailResult`]) is a function of the committed outline, the stroke's stable
//! vertices and its provisional tail at that revision, and nothing else: the speculative
//! outline is the same for any batching, and an incremental derivation is the same, bit for bit,
//! as a fresh one. So one worker or N give identical results, whichever revisions each computed.
//! A worker only moves forward: a revision at or below one it computed is refused
//! ([`BrushError::StaleRevision`]).
//!
//! **Calmed near the pen.** A result's detail is calmed ([`super::Calm`]) inside discs on the
//! provisional tail's vertices (each the nib's radius at that vertex), fading in linearly over
//! [`CALM_FADE_AMPS`] amplitudes of the stroke's own edge beyond them. There the result is the
//! stored speculative outline exactly, and it is what validation checked. The fade adds at most
//! `1 ÷ CALM_FADE_AMPS` to the edge's slope. A result with no provisional tail (after the chain's
//! `finish`) is not calmed at all: it is the dry edge of the speculative outline.
//!
//! **What the UI draws** ([`TailBoard`], [`Tip`]). Each frame the UI shows the newest result whose
//! revision is at most the displayed frame's ([`TailBoard::show`]); a result for a revision at or
//! below the one shown is dropped when it arrives ([`TailBoard::offer`]), so a late result for an
//! old revision is never drawn over newer geometry. Over it, the **smooth tip**: the capsule
//! hulls of the displayed chain from the result's last stable vertex on (the hulls whose union is
//! the stroke's body there, with no boolean), filled together with the result's rings by the
//! positive winding rule ([`super::FillRule::Positive`]): an `Add` stroke's hulls turned like
//! outer rings unite with the land, a `Remove` stroke's turned the other way take it away. The
//! hulls are convex and all turned one way, so however many overlap (a dense retrace, a long tip
//! while the worker lags) a fill that saturates their counts stays exact
//! ([`EdgeGeometry::filled_with_tips`]).
//!
//! **The join.** The smooth tip starts at the result's last stable vertex, inside the result's
//! calm discs, where the result is the stored outline: the tip's hulls and the result's rings
//! meet on the same smooth boundary (both are the union of the same hulls there, up to the
//! boolean's rounding of about a quantum per crossing), so there is no step. Behind the tip the
//! rough edge fades in over [`CALM_FADE_AMPS`] amplitudes. Where the displayed chain has moved on
//! from the result's provisional tail (the Hand's provisional knots become final, the pen turns),
//! the result can still show its own smooth tail beside the new hulls for as many frames as the
//! worker is behind: that is the lag, and it is measured.
//!
//! **Cost.** A result costs one speculative frame (the blocks sealed so far kept) and one edge
//! derivation from the one before, local to the area the change and the calm reach
//! ([`super::edge_influence`]; [`super::derive_calmed`] says when it goes through the whole
//! outline). The first result derives from the committed outline's edge when the host hands it
//! over ([`TailWorker::with_edge`], P1b-O4c-c), else through the whole outline. The UI's share is
//! the hulls of the tip and one fill.

use std::collections::{BTreeMap, VecDeque};

use fantasymapcraft_base::{Limits, ObjectId, QUANTA_PER_MU, canon};
use fantasymapcraft_brush_model::outline::{OutlineCells, OutlineRing};
use fantasymapcraft_brush_model::{Mode, Outline, Owner, Recipe};
use fantasymapcraft_geom::{CellId, CellSize, GridPoint, GridRect, MultiPolygon, Ring};

use super::edge::{ADJACENT_RHO, Calm, Detailed, EdgeBudget, EdgeGeometry, EdgeStyle, Lod, RHO_C_AMPS, derive_calmed, derive_local};
use super::styles::{EdgeStyles, OwnerStyles};
use fantasymapcraft_brush::body::hull_loops;
use fantasymapcraft_brush::{BodyBudget, BrushError, ChainVertex, Evaluator};

use super::{BLOCK, CellWork, Speculative, SpeculativeFrame};

/// The length over which a result's detail fades in behind its calm discs, in amplitudes of the
/// stroke's own edge (its slope-limited amplitude).
pub const CALM_FADE_AMPS: f64 = 2.0;

/// One revision's rough edge, computed on the worker (see the [module](self) docs).
#[derive(Clone, Debug, PartialEq)]
pub struct TailResult {
    /// The revision of the stroke's input it was computed from.
    pub revision: u64,
    /// How many stable vertices it covers: the UI's smooth tip starts at the last of them.
    pub stable: usize,
    /// The speculative outline (stored, smooth).
    pub outline: Outline,
    /// Its rough edge, calmed near the pen, limited and validated.
    pub detailed: Detailed,
    /// Whether any of it was calmed (a provisional tail was there).
    pub calmed: bool,
    /// The edges of `outline` that differ from the committed outline's.
    pub changed: Option<GridRect>,
    /// The provisional tail it was computed with (its calm): a frame that shows it draws the
    /// displaced edge there ([`Join`]).
    pub provisional: Vec<ChainVertex>,
}

impl TailResult {
    /// The result that stands before any revision: the committed outline and its dry edge
    /// (`detailed`, derived with no calm), covering no stable vertex.
    pub fn base(committed: Outline, detailed: Detailed) -> TailResult {
        TailResult { revision: 0, stable: 0, outline: committed, detailed, calmed: false, changed: None, provisional: Vec::new() }
    }

    /// The rough region.
    pub fn region(&self) -> MultiPolygon {
        self.detailed.region_in(None)
    }
}

/// What made the result before, for the next derivation's cache: its edge (or the committed
/// outline's, handed over: [`TailWorker::with_edge`]), where its outline differed from the committed
/// one, and its calm's bounds.
#[derive(Clone, Debug)]
struct Last {
    detailed: Detailed,
    changed: Option<GridRect>,
    calm: Option<GridRect>,
}

/// One worker's state for one open land stroke (see the [module](self) docs).
#[derive(Clone, Debug)]
pub struct TailWorker {
    speculative: Speculative,
    styles: EdgeStyles,
    lod: Lod,
    limits: Limits,
    edge: EdgeBudget,
    fade: f64,
    newest: Option<u64>,
    last: Option<Last>,
    /// Whether results are calmed over their provisional tail (P1-C2's smooth tip; not land edge v2).
    calm: bool,
    /// What it holds on the heap, counted when it last changed ([`TailWorker::retained_bytes`]).
    retained: u64,
}

fn union(a: Option<GridRect>, b: Option<GridRect>) -> Option<GridRect> {
    match (a, b) {
        (Some(a), Some(b)) => Some(a.union(b)),
        (a, b) => a.or(b),
    }
}

/// What a [`TailWorker`] is made with: the stroke and the outline it is painted over.
#[derive(Clone, Debug)]
pub struct TailSetup<'a> {
    /// The committed outline the stroke is painted over.
    pub committed: Outline,
    /// The stroke's entry.
    pub owner: ObjectId,
    pub mode: Mode,
    pub recipe: &'a Recipe,
    pub evaluator: &'a Evaluator,
    /// Every owner's edge style, the stroke's own (`Owner::Entry(owner)`) among them, with the
    /// runs of those whose edge changes along it (shore tips; [`EdgeStyles::from`] a map has none).
    pub styles: EdgeStyles,
    /// The level of detail of the edge.
    pub lod: Lod,
    pub limits: Limits,
    pub body: BodyBudget,
    pub edge: EdgeBudget,
}

impl TailWorker {
    /// A worker for the stroke of `setup`. Refused for a brush that is not a region brush, and
    /// when the stroke's own style is missing.
    pub fn new(setup: TailSetup<'_>) -> Result<TailWorker, BrushError> {
        let TailSetup { committed, owner, mode, recipe, evaluator, styles, lod, limits, body, edge } = setup;
        let speculative = Speculative::new(committed, owner, mode, recipe, evaluator, &limits, body)?;
        let own = styles.get(&Owner::Entry(owner)).ok_or(fantasymapcraft_brush_model::BrushModelError::UnknownOwner { id: owner })?;
        let fade = (CALM_FADE_AMPS * own.limited_amp()).max(1.0);
        if !fade.is_finite() {
            return Err(BrushError::BadCalm);
        }
        Ok(TailWorker { speculative, styles, lod, limits, edge, fade, newest: None, last: None, calm: true, retained: 0 }.recounted())
    }

    /// The same worker computing its results without calm (land edge v2, fix round 4): each
    /// result's edge is the validated edge of its speculative outline to the pen, so its factors
    /// validate the whole displacement a host draws near the pen, and its validated edge is the
    /// land as it will dry wherever the stroke does not change it.
    pub fn without_calm(mut self) -> TailWorker {
        self.calm = false;
        self
    }

    /// The same worker with `cells` as the committed outline's cell index (an index of an earlier
    /// version of the object's outline, carried at the first result instead of built:
    /// [`Speculative::with_cells`]).
    pub fn with_cells(mut self, cells: OutlineCells) -> TailWorker {
        self.speculative = self.speculative.with_cells(cells);
        self.recounted()
    }

    /// The same worker with `committed` as the committed outline's dry edge (P1b-O4c-c): the edge a
    /// host already holds of the outline the worker was made over, derived without calm at the
    /// worker's level of detail and limits, its owners' styles the worker's. The first result is
    /// then derived from it, locally ([`super::derive_calmed`]), instead of through the whole outline,
    /// and is the same, bit for bit. Ignored once the worker has computed, and when `committed` is
    /// not of the committed outline (another outline or other limits): the first result is then
    /// derived as without it. It shares its allocations with `committed`.
    pub fn with_edge(mut self, committed: &Detailed) -> TailWorker {
        if self.newest.is_none() && committed.cache.limits() == &self.limits && committed.outline() == self.speculative.committed() {
            self.last = Some(Last { detailed: committed.clone(), changed: None, calm: None });
            self.retained = self.count();
        }
        self
    }

    /// The edge the worker keeps for its next derivation, if any: the last result's (handed over,
    /// the committed outline's: [`TailWorker::with_edge`]). It is not in
    /// [`TailWorker::retained_bytes`]: it shares its edge state with the newest result and the
    /// committed edge, and pins the outline it was derived from (the last revision's speculative
    /// outline), so a host counts it by address ([`Detailed::visit_shared`] and that outline's
    /// nodes), once with those.
    pub fn edge(&self) -> Option<&Detailed> {
        self.last.as_ref().map(|l| &l.detailed)
    }

    /// Drops the edge kept for the next derivation ([`TailWorker::edge`]): memory is short. The
    /// next result is derived through the whole outline, the same, bit for bit.
    pub fn release_edge(&mut self) -> Option<Detailed> {
        let edge = self.last.take().map(|l| l.detailed);
        self.retained = self.count();
        edge
    }

    /// The cell index, for the object's next stroke ([`Speculative::take_cells`]).
    pub fn take_cells(&mut self) -> Option<OutlineCells> {
        let cells = self.speculative.take_cells();
        self.retained = self.count();
        cells
    }

    /// The bytes the worker holds on the heap alone, beside the outlines it reads (which the
    /// document and the results hold), by capacity (#74): its preview's cell index and sealed
    /// blocks and its edge styles. Not counted here: the edge it keeps for the next derivation
    /// ([`TailWorker::edge`]), whose allocations it shares, and the outline that edge pins; a host
    /// counts those by address (P1b-O4c-c). Counted when the worker changes (made, given or giving
    /// an index or an edge, after each computation, refused or not, on the thread that ran it), so
    /// reading it is constant time.
    pub fn retained_bytes(&self) -> u64 {
        self.retained
    }

    /// [`TailWorker::retained_bytes`] counted again: constant but for the preview's index.
    fn count(&self) -> u64 {
        const MAP_ENTRY: u64 = 32;
        let entries = (self.styles.len() as u64).saturating_add(self.styles.run_count() as u64);
        let styles = entries.saturating_mul((size_of::<Owner>() + size_of::<EdgeStyle>()) as u64 + MAP_ENTRY);
        let last = if self.last.is_some() { size_of::<Last>() as u64 } else { 0 };
        [size_of::<TailWorker>() as u64, self.speculative.heap_bytes(), styles, last].into_iter().fold(0, u64::saturating_add)
    }

    fn recounted(mut self) -> TailWorker {
        self.retained = self.count();
        self
    }

    /// What the last result's edit of the committed outline cost ([`Speculative::last_work`]).
    pub fn last_work(&self) -> CellWork {
        self.speculative.last_work()
    }

    /// The newest revision computed.
    pub fn newest(&self) -> Option<u64> {
        self.newest
    }

    /// The result for `revision`, whose chain has the stable vertices `stable` (they only ever
    /// grow) and the provisional tail `tail` (from the last stable vertex; empty after the
    /// chain's `finish`). Refused for a revision at or below one computed before, and as the
    /// speculative frame and the edge's derivation refuse (budgets, with their reasons).
    pub fn compute(&mut self, revision: u64, stable: &[ChainVertex], tail: &[ChainVertex]) -> Result<TailResult, BrushError> {
        if let Some(newest) = self.newest.filter(|&n| revision <= n) {
            return Err(BrushError::StaleRevision { revision, newest });
        }
        let result = self.frame(stable, tail).and_then(|f| {
            let detailed = derive_calmed(&f.outline, &self.styles, self.lod, &self.limits, &self.edge, self.reuse(&f), f.calm.as_ref())?;
            Ok(self.finish(revision, stable, tail, f, detailed))
        });
        // Counted whether or not it succeeded: a frame may have built the index or grown the
        // sealed blocks before a later step refused (review of #167, N2).
        self.retained = self.count();
        result
    }

    /// Whether its next revision can be derived locally ([`TailWorker::compute_local`]): it keeps an
    /// edge whose cache applies at the largest amplitude of its styles. A host gives such a
    /// revision a local one's room; `false` may still be local (an owner whose style it holds may
    /// be gone), and `true` may not be after all (`compute_local` then gives nothing).
    pub fn derives_locally(&self) -> bool {
        let top = self.styles.values().map(EdgeStyle::limited_amp).filter(|a| a.is_finite()).fold(0.0, f64::max);
        self.last.as_ref().is_some_and(|l| l.detailed.cache.applies(top, self.lod))
    }

    /// [`TailWorker::compute`] local or nothing (P1b-M1c): the result when its edge is derived
    /// locally from the edge the worker keeps ([`super::derive_local`]); `Ok(None)`, with nothing
    /// made through the whole outline, when it cannot be (no edge kept, or the derivation cannot
    /// be local), so a host that gave it room only for a local revision can give it the room of a
    /// whole one and ask again ([`TailWorker::compute`]).
    pub fn compute_local(&mut self, revision: u64, stable: &[ChainVertex], tail: &[ChainVertex]) -> Result<Option<TailResult>, BrushError> {
        if let Some(newest) = self.newest.filter(|&n| revision <= n) {
            return Err(BrushError::StaleRevision { revision, newest });
        }
        if self.last.is_none() {
            return Ok(None);
        }
        let result = self.frame(stable, tail).and_then(|f| {
            let Some(previous) = self.reuse(&f) else {
                // Nothing changed since the edge kept, nor calmed: that edge is the derivation,
                // when the outline is the very one it was derived from; otherwise nothing.
                let kept =
                    self.last.as_ref().map(|l| l.detailed.clone()).filter(|d| std::sync::Arc::ptr_eq(d.outline().shared_index(), f.outline.shared_index()));
                return Ok(kept.map(|d| self.finish(revision, stable, tail, f, d)));
            };
            match derive_local(&f.outline, &self.styles, self.lod, &self.limits, &self.edge, previous, f.calm.as_ref())? {
                Ok(detailed) => Ok(Some(self.finish(revision, stable, tail, f, detailed))),
                Err(_) => Ok(None),
            }
        });
        self.retained = self.count();
        result
    }

    /// The speculative outline of a revision and its calm.
    fn frame(&mut self, stable: &[ChainVertex], tail: &[ChainVertex]) -> Result<Frame, BrushError> {
        let SpeculativeFrame { applied, .. } = self.speculative.frame(stable, tail)?;
        let calm = if self.calm { calm_of(tail, self.fade)? } else { None };
        let calm_bounds = calm.as_ref().and_then(Calm::bounds);
        Ok(Frame { outline: applied.outline, changed: applied.changed, calm, calm_bounds })
    }

    /// The edge before and the area to derive again in, when the worker keeps an edge: where this
    /// revision's outline differs from the one that edge was derived from ([`edges_changed`]: the
    /// stroke's tip, not its whole body, P1b-M1c), and both calms. When the two cannot be compared,
    /// or nothing differs, where each differs from the committed outline (which holds both).
    fn reuse(&self, f: &Frame) -> Option<(&super::EdgeCache, GridRect)> {
        self.last.as_ref().and_then(|l| {
            let calms = union(l.calm, f.calm_bounds);
            let near = edges_changed(&f.outline, l.detailed.outline()).map(|c| union(c, calms)).filter(Option::is_some).flatten();
            near.or_else(|| union(union(l.changed, f.changed), calms)).map(|dirty| (&l.detailed.cache, dirty))
        })
    }

    /// Keeps `detailed` as the edge for the next revision, and gives the result.
    fn finish(&mut self, revision: u64, stable: &[ChainVertex], tail: &[ChainVertex], f: Frame, detailed: Detailed) -> TailResult {
        self.newest = Some(revision);
        self.last = Some(Last { detailed: detailed.clone(), changed: f.changed, calm: f.calm_bounds });
        TailResult { revision, stable: stable.len(), outline: f.outline, detailed, calmed: f.calm.is_some(), changed: f.changed, provisional: tail.to_vec() }
    }
}

/// Where `newer` differs from `older` (P1b-M1c): the bounds of every piece of an edge (its ends and
/// its owner, what a derivation reads of it) that one holds and the other does not, `Some(None)`
/// when none; `None` when they cannot be compared. Read only below the nodes they do not share:
/// each changed ring's chunks only one holds, piece by piece, and the last edge of each run of
/// chunks both hold (it runs to the next run's first vertex, which may differ; its spans are the
/// run's). Two revisions of a stroke share every node its body does not reach, and the pieces of
/// their body's boundary away from the pen are the same, so this is about the stroke's tip, not
/// its whole body.
pub(crate) fn edges_changed(newer: &Outline, older: &Outline) -> Option<Option<GridRect>> {
    use fantasymapcraft_brush_model::outline::{CompareWork, RingNode, RingRun};
    /// A piece: its ends, and its owner (in a chunk only one holds) or the run both hold whose last
    /// edge it is.
    #[derive(PartialEq, Eq, PartialOrd, Ord)]
    enum Of {
        Owner(Owner),
        Run(usize),
    }
    type Piece = (GridPoint, GridPoint, Of);
    let mut work = CompareWork::default();
    let compared = newer.compare(older, &mut work)?;
    let pieces = |rings: &[&std::sync::Arc<RingNode>], work: &mut CompareWork| -> Vec<Piece> {
        let mut out = Vec::new();
        for ring in rings {
            let runs = compared.runs(ring, work);
            for (k, run) in runs.iter().enumerate() {
                let next = runs.get((k + 1) % runs.len()).map_or(run.sum().first, |r| r.sum().first);
                match run {
                    // An edge's spans run from its first vertex to the next edge's, each from its
                    // own point along it (as the derivation reads them).
                    RingRun::Own(c) => {
                        let (points, spans) = (c.points(), c.spans());
                        let mut at = 0usize;
                        for k in 0..points.len() {
                            let b = points.get(k + 1).copied().unwrap_or(next);
                            let end = match points.get(k + 1) {
                                Some(_) => spans.iter().skip(at + 1).position(|s| s.from == b).map_or(spans.len(), |p| at + 1 + p),
                                None => spans.len(),
                            };
                            let owned = spans.get(at..end).unwrap_or(&[]);
                            at = end;
                            for (i, span) in owned.iter().enumerate() {
                                out.push((span.from, owned.get(i + 1).map_or(b, |n| n.from), Of::Owner(span.interval.owner)));
                            }
                        }
                    }
                    RingRun::Shared(_) => out.push((run.sum().last, next, Of::Run(run.addr()))),
                }
            }
        }
        out.sort_unstable();
        out
    };
    let (a, b) = (pieces(compared.older_rings(), &mut work), pieces(compared.newer_rings(), &mut work));
    // What one holds and the other does not.
    let mut changed: Option<GridRect> = None;
    let mut add = |p: &Piece| changed = union(changed, Some(GridRect::new(p.0, p.1)));
    let (mut i, mut j) = (0, 0);
    loop {
        match (a.get(i), b.get(j)) {
            (Some(x), Some(y)) if x == y => (i, j) = (i + 1, j + 1),
            (Some(x), Some(y)) if x < y => {
                add(x);
                i += 1;
            }
            (Some(x), None) => {
                add(x);
                i += 1;
            }
            (_, Some(y)) => {
                add(y);
                j += 1;
            }
            (None, None) => break,
        }
    }
    Some(changed)
}

/// A revision's speculative outline, where it changed, and its calm ([`TailWorker::frame`]).
struct Frame {
    outline: Outline,
    changed: Option<GridRect>,
    calm: Option<Calm>,
    calm_bounds: Option<GridRect>,
}

/// The calm of a provisional tail: a disc per vertex at its nib's radius. `None` without a tail.
fn calm_of(tail: &[ChainVertex], fade: f64) -> Result<Option<Calm>, BrushError> {
    if tail.is_empty() {
        return Ok(None);
    }
    let discs = tail.iter().map(|v| ([v.pos.x as f64, v.pos.y as f64], v.radius)).collect();
    Calm::new(discs, fade).map(Some)
}

/// Which results the UI shows (see the [module](self) docs): offered as they arrive, in any
/// order; the newest at or below the displayed revision is shown.
#[derive(Clone, Debug)]
pub struct TailBoard<T> {
    /// Results not shown yet, by revision.
    held: BTreeMap<u64, T>,
    shown: Option<(u64, T)>,
}

/// What became of an offered result.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Offer {
    /// Kept, to be shown once the display reaches its revision.
    Kept,
    /// Dropped: a result for the same or a newer revision is shown already.
    Stale,
}

impl<T> Default for TailBoard<T> {
    fn default() -> Self {
        TailBoard { held: BTreeMap::new(), shown: None }
    }
}

impl<T> TailBoard<T> {
    pub fn new() -> Self {
        Self::default()
    }

    /// A board showing `base` (revision 0, such as [`TailResult::base`]).
    pub fn with_base(base: T) -> Self {
        TailBoard { held: BTreeMap::new(), shown: Some((0, base)) }
    }

    /// Offers the result for `revision`: dropped if one for it or a newer one is shown.
    pub fn offer(&mut self, revision: u64, result: T) -> Offer {
        if self.shown.as_ref().is_some_and(|(r, _)| revision <= *r) {
            return Offer::Stale;
        }
        self.held.insert(revision, result);
        Offer::Kept
    }

    /// The result to draw under a frame of revision `displayed`: the newest at or below it. Held
    /// results older than it are dropped; newer ones wait.
    pub fn show(&mut self, displayed: u64) -> Option<(u64, &T)> {
        let newer = self.held.split_off(&displayed.saturating_add(1));
        let older = std::mem::replace(&mut self.held, newer);
        if let Some((r, t)) = older.into_iter().next_back() {
            self.shown = Some((r, t));
        }
        self.shown.as_ref().map(|(r, t)| (*r, t))
    }

    /// The result shown, with its revision.
    pub fn shown(&self) -> Option<(u64, &T)> {
        self.shown.as_ref().map(|(r, t)| (*r, t))
    }

    /// How many results wait for the display.
    pub fn waiting(&self) -> usize {
        self.held.len()
    }
}

/// The lag of what a UI showed: per displayed revision, how far behind the shown result was.
#[derive(Clone, Debug, Default)]
pub struct TailLag {
    /// `(displayed, shown)` revision pairs, most recent last; at most `cap`.
    pairs: VecDeque<(u64, u64)>,
}

impl TailLag {
    /// Notes that a frame of revision `displayed` drew the result of revision `shown`.
    pub fn note(&mut self, displayed: u64, shown: u64) {
        const CAP: usize = 1 << 16;
        if self.pairs.len() == CAP {
            self.pairs.pop_front();
        }
        self.pairs.push_back((displayed, shown));
    }

    /// The lags in revisions (frames, when a revision is a frame), in the order noted.
    pub fn frames(&self) -> impl Iterator<Item = u64> + '_ {
        self.pairs.iter().map(|(d, s)| d.saturating_sub(*s))
    }
}

/// The smooth tip the UI draws over a result (see the [module](self) docs): the hulls of the
/// displayed chain from the result's last stable vertex on, and the fill of both.
#[derive(Clone, Debug)]
pub struct Tip {
    owner: Owner,
    mode: Mode,
    tau: f64,
    limits: Limits,
    budget: BodyBudget,
}

/// Twice the signed area, positive for a ring turned as an outer ring is (`geom`'s rule).
fn turn(points: &[GridPoint]) -> i128 {
    points.iter().zip(points.iter().cycle().skip(1)).map(|(p, q)| i128::from(q.x) * i128::from(p.y) - i128::from(p.x) * i128::from(q.y)).sum()
}

impl Tip {
    /// The tip of a stroke painted as entry `owner` in `mode` through `evaluator`.
    pub fn new(owner: ObjectId, mode: Mode, evaluator: &Evaluator, limits: &Limits, budget: BodyBudget) -> Tip {
        Tip { owner: Owner::Entry(owner), mode, tau: evaluator.tolerance().0 * QUANTA_PER_MU as f64, limits: *limits, budget }
    }

    /// The loops of the tip: the hulls of `stable[from − 1..]` followed by `tail` (whose first
    /// vertex is the last stable one), each turned as an outer ring for `Add` and the other way
    /// for `Remove`. `from` is the result's [`TailResult::stable`]. Empty when nothing is past it.
    pub fn loops(&self, from: usize, stable: &[ChainVertex], tail: &[ChainVertex]) -> Result<Vec<Vec<GridPoint>>, BrushError> {
        let start = from.saturating_sub(1).min(stable.len());
        let mut vertices: Vec<ChainVertex> = stable.get(start..).unwrap_or(&[]).to_vec();
        vertices.extend(tail.iter().skip(usize::from(!stable.is_empty())));
        // Nothing, or only the result's last stable vertex: nothing has moved past the result.
        if vertices.is_empty() || (vertices.len() < 2 && from > 0) {
            return Ok(Vec::new());
        }
        let (mut loops, _) = hull_loops(&vertices, self.tau, &self.limits, &self.budget)?;
        let outward = self.mode == Mode::Add;
        for l in &mut loops {
            if (turn(l) > 0) != outward {
                l.reverse();
            }
        }
        Ok(loops)
    }

    /// What the wet pass fills for a frame whose chain is `stable` and `tail` over `result`: the
    /// result's rings and the tip's hulls, by the positive winding rule.
    pub fn fill(&self, result: &TailResult, stable: &[ChainVertex], tail: &[ChainVertex]) -> Result<EdgeGeometry, BrushError> {
        let rings: Vec<Vec<GridPoint>> = result.detailed.rings().map(|r| r.points().collect()).collect();
        Ok(EdgeGeometry::filled_with_tips(&rings, &self.loops(result.stable, stable, tail)?, self.owner))
    }
}

/// The margin of the zone near the pen beyond the stroke's hulls, in amplitudes of the largest
/// edge style the hulls can affect: `ADJACENT_RHO · ρ_c`, the farthest a sample's displacement
/// before validation reads the outline (its adjacency walk along the ring; its clearance reads
/// `ρ_c`, its junctions `l_j ÷ 2` and its normal `λ ÷ 2`, all nearer). A sample farther than that
/// from every change is displaced the same at the frame and at the result.
pub const ZONE_MARGIN_AMPS: f64 = ADJACENT_RHO * RHO_C_AMPS;
/// The most chain vertices a zone is built from as hulls; past it the zone is their bounding
/// rectangle, grown by the largest radius and the margin.
pub const MAX_ZONE_VERTICES: usize = 512;

/// The zone near the pen ([`Join::zone`]): where a frame draws the displaced edge instead of a
/// result's validated one.
#[derive(Clone, Debug, PartialEq)]
pub struct Zone {
    /// The zone as a canonical region (empty when the result shown is the frame's own and has no
    /// provisional tail: the stroke's end).
    pub region: MultiPolygon,
    /// How many chain vertices it was built from.
    pub vertices: usize,
    /// Whether there were more than [`MAX_ZONE_VERTICES`], so the zone is a rectangle.
    pub capped: bool,
    /// The comparisons its classification made, and the capsules counted as changing the land
    /// unclassified because they passed [`MAX_ZONE_WORK`] (conservative: they are in the zone).
    pub work: u64,
    pub unchecked: usize,
}

/// The join of land edge v2 (rough to the pen, validated behind it): which part of a frame is
/// drawn from the displaced edge and which from the result shown.
///
/// **The zone** of a frame whose chain is `stable` and `tail`, over a result `r`, holds everything
/// the result has not validated for that chain, grown by the margin: the hulls of `r`'s own
/// provisional tail, and, unless the frame's chain is `r`'s own, the hulls of the
/// chain from the first vertex `r`'s speculative outline had not sealed in a block of
/// [`BLOCK`] segments (its last stable vertex, back to the block's start, since the frame's
/// outline unites those hulls in other groups and rounds their crossings otherwise) to the pen.
/// Every hull's radius is the nib's plus [`ZONE_MARGIN_AMPS`] amplitudes of the largest edge style
/// in the stack (any owner's samples near the stroke read the change, whatever the stroke's own
/// amplitude: a smooth stroke beside a rough coast changes the coast's clearance). A stroke's
/// outline at the frame and at `r` differ only inside the hulls without the margin, so the margin
/// stands between every change and the zone's rim: a sample on the rim reads no changed outline,
/// and the displaced edge meets the validated edge on outline that did not change. A
/// host multiplies the displaced edge's displacement by the result's factors
/// ([`super::Detailed::factors`]), so where the two meet both carry the same validation and the
/// coastline steps only by what still differs there (a clearance read across the change, the
/// GPU's `f32`; measured by [`rim_jumps`]).
///
/// **Only where the stroke changes the land** (fix round 4, D64, D65): a capsule of those paths
/// that leaves the committed land as it was (an `Add` capsule wholly on land, a `Remove` capsule
/// wholly at sea: not within its radius of the coast) is left out, since every outline the
/// stroke makes is the committed one there. A press on land beside a narrow channel then has no
/// zone, and the coast shows the result's validated edge by area, as it dried. A host computes
/// results without calm ([`TailWorker::without_calm`]), so a result's validated edge near the pen
/// is the land as it will dry, not smoothed, and its factors validate the whole displacement.
///
/// **Cost on the UI thread:** one union of the hulls of at most [`MAX_ZONE_VERTICES`] vertices
/// (the chain past the result, which grows with the worker's lag, and the result's provisional
/// tail); past that, a rectangle, which holds them all and costs nothing, and the frame shows more
/// of the displaced edge. Before it, each capsule's test: the coast's edges in the cells it meets
/// (an index of the committed coast built once a stroke, at most [`MAX_COAST_ENTRIES`] entries,
/// past which every capsule counts), and for a run of capsules clear of the coast, which side it
/// is on (one ray through the index's row). Every cell and edge visited is charged to
/// [`MAX_ZONE_WORK`] a zone; past it the capsules left count as changing the land (in the zone,
/// conservatively), and [`Zone::unchecked`] says how many.
#[derive(Clone, Debug)]
pub struct Join {
    tau: f64,
    margin: f64,
    limits: Limits,
    budget: BodyBudget,
    /// The committed land's coast, to leave out of the zone the parts of the stroke that do not
    /// change the land (fix round 4); `None` past [`MAX_COAST_ENTRIES`], when every part counts.
    coast: Option<Coast>,
    mode: Mode,
    /// The classification budget of one zone ([`MAX_ZONE_WORK`]).
    zone_work: u64,
}

/// The most entries the index of the committed coast may have (an edge in every cell its bounds
/// meet); past it a join counts every part of the stroke as changing the land.
pub const MAX_COAST_ENTRIES: u64 = 1 << 20;

/// The most comparisons one zone's classification may make (a coast edge or a cell visited by a
/// capsule's distance test or an inside test); past it the capsules not yet classified count as
/// changing the land, and [`Zone::unchecked`] says how many.
pub const MAX_ZONE_WORK: u64 = 1 << 20;

/// The committed land's coast: its edges by cells of side `2^log2`.
#[derive(Clone, Debug)]
struct Coast {
    size: CellSize,
    cells: BTreeMap<CellId, Vec<(GridPoint, GridPoint)>>,
    /// The cells' columns, for the inside test's ray.
    max_x: i64,
}

impl Coast {
    /// The coast of `land`, in cells about `side` quanta wide; `None` past [`MAX_COAST_ENTRIES`]
    /// (counted before any edge is listed).
    fn new(land: &Outline, side: f64) -> Option<Coast> {
        // The smallest power of two at least `side` (and a map unit), up to 2⁴⁰.
        let want = side.max(1024.0);
        let log2 = (10u32..=40).find(|k| (1u64 << k) as f64 >= want).unwrap_or(40);
        let size = CellSize::new(log2).ok()?;
        let mut entries = 0u64;
        for (a, b) in land.rings().flat_map(OutlineRing::edges) {
            let r = size.cells_of(GridRect::new(a, b));
            let n = (r.max.x.saturating_sub(r.min.x).saturating_add(1)).saturating_mul(r.max.y.saturating_sub(r.min.y).saturating_add(1));
            entries = entries.saturating_add(u64::try_from(n).unwrap_or(u64::MAX));
            if entries > MAX_COAST_ENTRIES {
                return None;
            }
        }
        let mut cells: BTreeMap<CellId, Vec<(GridPoint, GridPoint)>> = BTreeMap::new();
        for (a, b) in land.rings().flat_map(OutlineRing::edges) {
            for c in size.cells_of(GridRect::new(a, b)).iter() {
                cells.entry(c).or_default().push((a, b));
            }
        }
        let max_x = cells.keys().map(|c| c.x).max().unwrap_or(0);
        Some(Coast { size, cells, max_x })
    }

    /// Whether `p` is on the land (even-odd over every ring: holes are water), by a ray to the
    /// right through the cells of `p`'s row: each edge counted in the cell its crossing lies in.
    /// `None` when `work` runs out.
    fn holds(&self, p: GridPoint, work: &mut Work) -> Option<bool> {
        let (px, py) = (p.x as f64, p.y as f64);
        let row = self.size.cell_of(p);
        let mut inside = false;
        for x in row.x..=self.max_x.max(row.x) {
            if !work.take(1) {
                return None;
            }
            let Some(edges) = self.cells.get(&CellId { x, y: row.y }) else { continue };
            if !work.take(edges.len() as u64) {
                return None;
            }
            for (a, b) in edges {
                let (ax, ay, bx, by) = (a.x as f64, a.y as f64, b.x as f64, b.y as f64);
                if (ay > py) == (by > py) {
                    continue;
                }
                let cx = ax + (py - ay) * (bx - ax) / (by - ay);
                let in_cell = canon::to_grid(cx.floor()).map(|g| self.size.cell_of(GridPoint::new(g, p.y)).x == x).unwrap_or(false);
                if px < cx && in_cell {
                    inside = !inside;
                }
            }
        }
        Some(inside)
    }

    /// Whether a capsule from `a` to `b` of radius `r` quanta comes within `r` of the coast; `None`
    /// when its cells are too many to look at or `work` runs out.
    fn meets(&self, a: GridPoint, b: GridPoint, r: f64, work: &mut Work) -> Option<bool> {
        let reach = canon::to_grid(r.ceil()).unwrap_or(i64::MAX).saturating_add(1);
        let range = self.size.cells_of(super::stack::grow(GridRect::new(a, b), reach));
        let n = (range.max.x.saturating_sub(range.min.x).saturating_add(1)).saturating_mul(range.max.y.saturating_sub(range.min.y).saturating_add(1));
        if n > 4096 || !work.take(u64::try_from(n).unwrap_or(u64::MAX)) {
            return None;
        }
        for edges in range.iter().filter_map(|c| self.cells.get(&c)) {
            if !work.take(edges.len() as u64) {
                return None;
            }
            if edges.iter().any(|&(p, q)| segment_distance(a, b, p, q) <= r) {
                return Some(true);
            }
        }
        Some(false)
    }
}

/// A zone's classification budget ([`MAX_ZONE_WORK`]).
#[derive(Clone, Copy, Debug)]
struct Work {
    used: u64,
    max: u64,
}

impl Work {
    /// Charges `n`; whether it is still within the budget.
    fn take(&mut self, n: u64) -> bool {
        self.used = self.used.saturating_add(n);
        self.used <= self.max
    }
}

/// The distance between the segments `a → b` and `p → q`, in quanta (`f64`).
fn segment_distance(a: GridPoint, b: GridPoint, p: GridPoint, q: GridPoint) -> f64 {
    let f = |g: GridPoint| [g.x as f64, g.y as f64];
    let (a, b, p, q) = (f(a), f(b), f(p), f(q));
    let cross = |o: [f64; 2], u: [f64; 2], v: [f64; 2]| (u[0] - o[0]) * (v[1] - o[1]) - (u[1] - o[1]) * (v[0] - o[0]);
    let (d1, d2, d3, d4) = (cross(p, q, a), cross(p, q, b), cross(a, b, p), cross(a, b, q));
    if ((d1 > 0.0) != (d2 > 0.0)) && ((d3 > 0.0) != (d4 > 0.0)) && d1 != 0.0 && d2 != 0.0 && d3 != 0.0 && d4 != 0.0 {
        return 0.0;
    }
    let to = |x: [f64; 2], u: [f64; 2], v: [f64; 2]| {
        let (ex, ey) = (v[0] - u[0], v[1] - u[1]);
        let l2 = ex * ex + ey * ey;
        let t = if l2 > 0.0 { (((x[0] - u[0]) * ex + (x[1] - u[1]) * ey) / l2).clamp(0.0, 1.0) } else { 0.0 };
        let (dx, dy) = (x[0] - u[0] - t * ex, x[1] - u[1] - t * ey);
        (dx * dx + dy * dy).sqrt()
    };
    to(a, p, q).min(to(b, p, q)).min(to(p, a, b)).min(to(q, a, b))
}

impl Join {
    /// The join of a stroke drawn through `evaluator` over land whose owners' edges are `styles`
    /// (the stroke's own among them): the margin is taken from the largest amplitude of them all.
    /// `committed` is the land the stroke is painted over and `mode` the stroke's: a part of the
    /// stroke that leaves the land as it was (a capsule of an `Add` stroke wholly on land, of a
    /// `Remove` stroke wholly at sea) is not in the zone.
    pub fn new(evaluator: &Evaluator, styles: &dyn OwnerStyles, committed: &Outline, mode: Mode, limits: &Limits, budget: BodyBudget) -> Join {
        let tau = evaluator.tolerance().0 * QUANTA_PER_MU as f64;
        let top = crate::styles::styles_of(styles, styles.styled_owners()).map(EdgeStyle::limited_amp).filter(|a| a.is_finite()).fold(0.0, f64::max);
        let margin = (ZONE_MARGIN_AMPS * top + 2.0).max(1.0);
        Join { tau, margin, limits: *limits, budget, coast: Coast::new(committed, margin), mode, zone_work: MAX_ZONE_WORK }
    }

    /// Whether the capsule of the chain from `a` to `b` can change the committed land: it comes
    /// within its radius (and the flattening tolerance and two quanta) of the coast, or lies at sea
    /// for an `Add` stroke, on land for a `Remove` one. Any outline the stroke makes is the
    /// committed one where none of its capsules changes it. `side` carries which side the last
    /// capsule clear of the coast ended on: a capsule clear of the coast starting there is on the
    /// same side, with no inside test. `None` when `work` runs out (the capsule counts as changing).
    fn changes(&self, a: &ChainVertex, b: &ChainVertex, work: &mut Work, side: &mut Option<(GridPoint, bool)>) -> Option<bool> {
        let Some(coast) = &self.coast else { return Some(true) };
        let r = a.radius.max(b.radius) + self.tau + 2.0;
        let meets = coast.meets(a.pos, b.pos, r, work);
        if meets != Some(false) {
            *side = None;
            return meets.map(|_| true);
        }
        let inside = match *side {
            Some((at, inside)) if at == a.pos => inside,
            _ => coast.holds(a.pos, work)?,
        };
        *side = Some((b.pos, inside));
        Some(inside != (self.mode == Mode::Add))
    }

    /// The runs of `path` whose capsules change the land (each at least one vertex; a capsule is
    /// two consecutive vertices, a lone vertex its disc), counting in `unchecked` those taken as
    /// changing because `work` ran out.
    fn changing_runs(&self, path: &[ChainVertex], work: &mut Work, unchecked: &mut usize) -> Vec<Vec<ChainVertex>> {
        let mut side = None;
        let mut changes = |a: &ChainVertex, b: &ChainVertex| {
            self.changes(a, b, work, &mut side).unwrap_or_else(|| {
                *unchecked += 1;
                true
            })
        };
        if path.len() == 1 {
            return path.first().filter(|v| changes(v, v)).map(|v| vec![vec![*v]]).unwrap_or_default();
        }
        let mut runs: Vec<Vec<ChainVertex>> = Vec::new();
        let mut open = false;
        for pair in path.windows(2) {
            let (Some(a), Some(b)) = (pair.first(), pair.get(1)) else { continue };
            if changes(a, b) {
                match runs.last_mut() {
                    Some(run) if open => run.push(*b),
                    _ => runs.push(vec![*a, *b]),
                }
                open = true;
            } else {
                open = false;
            }
        }
        runs
    }

    /// The same join with a classification budget of `max` comparisons instead of
    /// [`MAX_ZONE_WORK`] (tests of the fallback).
    pub fn with_zone_work(mut self, max: u64) -> Join {
        self.zone_work = max;
        self
    }

    /// The margin beyond the hulls, in quanta.
    pub fn margin(&self) -> f64 {
        self.margin
    }

    /// The zone of a frame whose chain is `stable` and `tail` (from the last stable vertex) over
    /// `result` (see the [type](Join) docs). Refused as the hulls' union refuses (its budgets).
    pub fn zone(&self, result: &TailResult, stable: &[ChainVertex], tail: &[ChainVertex]) -> Result<Zone, BrushError> {
        let own = stable.len() == result.stable && tail == result.provisional.as_slice();
        let mut paths: Vec<Vec<ChainVertex>> = Vec::new();
        if !result.provisional.is_empty() {
            paths.push(result.provisional.clone());
        }
        if !own {
            let from = (result.stable.saturating_sub(1) / BLOCK) * BLOCK;
            let mut path: Vec<ChainVertex> = stable.get(from.min(stable.len())..).unwrap_or(&[]).to_vec();
            path.extend(tail.iter().skip(usize::from(!stable.is_empty())));
            if !path.is_empty() {
                paths.push(path);
            }
        }
        let vertices: usize = paths.iter().map(Vec::len).sum();
        if vertices == 0 {
            return Ok(Zone { region: MultiPolygon::empty(), vertices, capped: false, work: 0, unchecked: 0 });
        }
        let grown = |v: &ChainVertex| ChainVertex { radius: v.radius + self.margin, ..*v };
        if vertices > MAX_ZONE_VERTICES {
            let reach = paths.iter().flatten().map(|v| v.radius).fold(0.0, f64::max) + self.margin;
            let r = canon::to_grid(reach.ceil()).unwrap_or(i64::MAX).saturating_add(1);
            let b = paths.iter().flatten().map(|v| v.pos).fold(None::<GridRect>, |b, p| Some(b.map_or(GridRect::new(p, p), |b| b.union(GridRect::new(p, p)))));
            let Some(b) = b else { return Ok(Zone { region: MultiPolygon::empty(), vertices, capped: true, work: 0, unchecked: 0 }) };
            let (lo, hi) = (b.min(), b.max());
            let ring = [
                GridPoint::new(lo.x.saturating_sub(r), lo.y.saturating_sub(r)),
                GridPoint::new(hi.x.saturating_add(r), lo.y.saturating_sub(r)),
                GridPoint::new(hi.x.saturating_add(r), hi.y.saturating_add(r)),
                GridPoint::new(lo.x.saturating_sub(r), hi.y.saturating_add(r)),
            ];
            let region = MultiPolygon::from_loops(&[ring], &self.limits, &self.budget.boolean)?;
            return Ok(Zone { region, vertices, capped: true, work: 0, unchecked: 0 });
        }
        let (mut work, mut unchecked) = (Work { used: 0, max: self.zone_work }, 0usize);
        let mut loops = Vec::new();
        for path in &paths {
            for run in self.changing_runs(path, &mut work, &mut unchecked) {
                let run: Vec<ChainVertex> = run.iter().map(grown).collect();
                loops.extend(hull_loops(&run, self.tau, &self.limits, &self.budget)?.0);
            }
        }
        let work = work.used.min(work.max);
        if loops.is_empty() {
            return Ok(Zone { region: MultiPolygon::empty(), vertices, capped: false, work, unchecked });
        }
        let region = MultiPolygon::from_loops(&loops, &self.limits, &self.budget.boolean)?;
        Ok(Zone { region, vertices, capped: false, work, unchecked })
    }
}

/// The jumps of the coastline at a zone's rim (the join's measure): where the displaced edge
/// (`displaced`, closed rings in quanta, drawn inside the zone) and the validated edge
/// (`validated`, drawn outside it) cross the rim, each crossing's distance to the other edge, in
/// quanta, both ways: how far the coastline steps where the two meet. The other edge is looked for
/// within `reach` quanta of the rim's bounds; a crossing with none there reports `reach`. Empty
/// when neither edge crosses the rim.
pub fn rim_jumps(zone: &MultiPolygon, displaced: &[Vec<[f64; 2]>], validated: &MultiPolygon, reach: f64) -> Vec<f64> {
    let Some(bounds) = zone.bounds() else { return Vec::new() };
    let (lo, hi) = ([bounds.min().x as f64 - reach, bounds.min().y as f64 - reach], [bounds.max().x as f64 + reach, bounds.max().y as f64 + reach]);
    let rim: Vec<([f64; 2], [f64; 2])> = zone.rings().flat_map(|r| r.edges()).map(|(a, b)| ([a.x as f64, a.y as f64], [b.x as f64, b.y as f64])).collect();
    let near = |(a, b): &([f64; 2], [f64; 2])| a[0].max(b[0]) >= lo[0] && a[0].min(b[0]) <= hi[0] && a[1].max(b[1]) >= lo[1] && a[1].min(b[1]) <= hi[1];
    let segments = |rings: &mut dyn Iterator<Item = Vec<[f64; 2]>>| -> Vec<([f64; 2], [f64; 2])> {
        rings.flat_map(|ring| ring.iter().zip(ring.iter().cycle().skip(1)).map(|(a, b)| (*a, *b)).collect::<Vec<_>>()).filter(near).collect()
    };
    let wet = segments(&mut displaced.iter().cloned());
    let dry = segments(&mut validated.rings().map(|r| r.points().iter().map(|p| [p.x as f64, p.y as f64]).collect()));
    let crossings = |segs: &[([f64; 2], [f64; 2])]| -> Vec<[f64; 2]> {
        segs.iter().flat_map(|(a, b)| rim.iter().filter_map(move |(c, d)| cross_point(*a, *b, *c, *d))).collect()
    };
    let distance = |p: &[f64; 2], segs: &[([f64; 2], [f64; 2])]| -> f64 {
        segs.iter()
            .map(|(a, b)| {
                let (ex, ey) = (b[0] - a[0], b[1] - a[1]);
                let l2 = ex * ex + ey * ey;
                let t = if l2 > 0.0 { (((p[0] - a[0]) * ex + (p[1] - a[1]) * ey) / l2).clamp(0.0, 1.0) } else { 0.0 };
                let (dx, dy) = (p[0] - a[0] - t * ex, p[1] - a[1] - t * ey);
                (dx * dx + dy * dy).sqrt()
            })
            .fold(reach, f64::min)
    };
    let (wet_x, dry_x) = (crossings(&wet), crossings(&dry));
    wet_x.iter().map(|p| distance(p, &dry)).chain(dry_x.iter().map(|p| distance(p, &wet))).collect()
}

/// The parts of `region` counted as a drawing sees them (the join's topology measure): two
/// polygons whose boundaries come within `tol` quanta of each other (a pinch at a point, where a
/// boolean keeps them apart) count as one. Exact distances in `f64`; the work is the vertices of
/// each polygon against the edges of each other one whose bounds, grown by `tol`, it meets, so a
/// host asks it only of the frames the plain count flags.
pub fn parts_touching(region: &MultiPolygon, tol: f64) -> usize {
    let polys = region.polygons();
    let reach = canon::to_grid(tol.ceil()).unwrap_or(i64::MAX).max(0);
    let bounds: Vec<GridRect> = polys.iter().map(|p| super::stack::grow(p.outer().bounds(), reach)).collect();
    let near = |i: usize, j: usize| -> bool {
        let (Some(a), Some(b)) = (polys.get(i), polys.get(j)) else { return false };
        let edges: Vec<(GridPoint, GridPoint)> = b.rings().flat_map(Ring::edges).collect();
        a.rings().flat_map(|r| r.points().iter()).any(|q| edges.iter().any(|&(e0, e1)| point_segment(*q, e0, e1) <= tol))
    };
    let mut parent: Vec<usize> = (0..polys.len()).collect();
    fn root(parent: &mut [usize], mut i: usize) -> usize {
        while let Some(&p) = parent.get(i) {
            if p == i {
                break;
            }
            i = p;
        }
        i
    }
    for i in 0..polys.len() {
        for j in i + 1..polys.len() {
            let (Some(bi), Some(bj)) = (bounds.get(i), bounds.get(j)) else { continue };
            if !bi.intersects(bj) || root(&mut parent, i) == root(&mut parent, j) {
                continue;
            }
            if near(i, j) || near(j, i) {
                let (ri, rj) = (root(&mut parent, i), root(&mut parent, j));
                if let Some(p) = parent.get_mut(ri) {
                    *p = rj;
                }
            }
        }
    }
    (0..polys.len()).filter(|&i| root(&mut parent, i) == i).count()
}

/// The distance from `q` to the segment `a → b`, in quanta.
fn point_segment(q: GridPoint, a: GridPoint, b: GridPoint) -> f64 {
    let (ex, ey) = (b.x as f64 - a.x as f64, b.y as f64 - a.y as f64);
    let (px, py) = (q.x as f64 - a.x as f64, q.y as f64 - a.y as f64);
    let l2 = ex * ex + ey * ey;
    let t = if l2 > 0.0 { ((px * ex + py * ey) / l2).clamp(0.0, 1.0) } else { 0.0 };
    let (dx, dy) = (px - t * ex, py - t * ey);
    (dx * dx + dy * dy).sqrt()
}

/// Where segment `a → b` crosses segment `c → d` (a touch at an end counts once, at the start).
fn cross_point(a: [f64; 2], b: [f64; 2], c: [f64; 2], d: [f64; 2]) -> Option<[f64; 2]> {
    let (r, s) = ([b[0] - a[0], b[1] - a[1]], [d[0] - c[0], d[1] - c[1]]);
    let den = r[0] * s[1] - r[1] * s[0];
    if den == 0.0 {
        return None;
    }
    let (qx, qy) = (c[0] - a[0], c[1] - a[1]);
    let t = (qx * s[1] - qy * s[0]) / den;
    let u = (qx * r[1] - qy * r[0]) / den;
    ((0.0..1.0).contains(&t) && (0.0..1.0).contains(&u)).then(|| [a[0] + t * r[0], a[1] + t * r[1]])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_late_result_for_an_old_revision_is_dropped() {
        let mut board: TailBoard<&str> = TailBoard::with_base("base");
        assert_eq!(board.offer(3, "r3"), Offer::Kept);
        assert_eq!(board.offer(5, "r5"), Offer::Kept);
        // The display is at revision 4: r5 waits, r3 is shown.
        assert_eq!(board.show(4), Some((3, &"r3")));
        // r2 arrives late: never drawn over r3.
        assert_eq!(board.offer(2, "r2"), Offer::Stale);
        assert_eq!(board.offer(3, "r3 again"), Offer::Stale);
        assert_eq!(board.show(4), Some((3, &"r3")));
        assert_eq!(board.show(6), Some((5, &"r5")));
        assert_eq!(board.waiting(), 0);
        // Results arriving out of order: the newest at or below the display wins, the older one
        // is dropped with it.
        board.offer(8, "r8");
        board.offer(7, "r7");
        assert_eq!(board.show(9), Some((8, &"r8")));
        assert_eq!(board.offer(7, "r7 late"), Offer::Stale);
    }

    /// Every piece (ends and owner) of every edge of `outline`, ring by ring, as a derivation reads
    /// them: through every chunk, not only what differs.
    fn all_pieces(outline: &Outline) -> Vec<(GridPoint, GridPoint, Owner)> {
        let mut out = Vec::new();
        for ring in outline.ring_tree().items() {
            let chunks: Vec<_> = ring.chunk_tree().items().collect();
            for (n, c) in chunks.iter().enumerate() {
                let next = chunks.get(n + 1).map_or(ring.chunk_tree().sum().first, |d| d.points().first().copied().unwrap_or(ring.chunk_tree().sum().first));
                let (points, spans) = (c.points(), c.spans());
                let mut at = 0usize;
                for k in 0..points.len() {
                    let b = points.get(k + 1).copied().unwrap_or(next);
                    let end = if points.get(k + 1).is_some() {
                        spans.iter().skip(at + 1).position(|s| s.from == b).map_or(spans.len(), |p| at + 1 + p)
                    } else {
                        spans.len()
                    };
                    let owned = spans.get(at..end).unwrap_or(&[]);
                    at = end;
                    for (i, span) in owned.iter().enumerate() {
                        out.push((span.from, owned.get(i + 1).map_or(b, |n| n.from), span.interval.owner));
                    }
                }
            }
        }
        out.sort_unstable();
        out
    }

    /// P1b-M1c: what two outlines a stroke's revisions can be differs in lies within
    /// `edges_changed`'s bounds, read only where they share no node: every piece one holds and the
    /// other does not, against all their pieces compared. Over a land whose top coast has many
    /// chunks: a finger far out to sea (its far end only in the one), the same finger owned by
    /// another entry (only its spans differ), a notch, a lake, and the finger made again (the same
    /// pieces in other allocations: nothing differs).
    #[test]
    fn what_two_outlines_differ_in_is_within_the_bounds_of_the_pieces_only_one_holds() {
        use fantasymapcraft_geom::BooleanBudget;
        let limits = Limits::default();
        let q = QUANTA_PER_MU;
        let id = |n: u64| ObjectId::from_raw(n).unwrap_or_else(|| panic!("an id"));
        let rect = |x0: i64, y0: i64, x1: i64, y1: i64| {
            MultiPolygon::from_loops(
                &[vec![GridPoint::new(x0 * q, y0 * q), GridPoint::new(x1 * q, y0 * q), GridPoint::new(x1 * q, y1 * q), GridPoint::new(x0 * q, y1 * q)]],
                &limits,
                &BooleanBudget::default(),
            )
        };
        let mut ring = vec![GridPoint::new(-1000 * q, -1000 * q), GridPoint::new(1000 * q, -1000 * q)];
        ring.extend((0..=250).map(|i| GridPoint::new((1000 - i * 8) * q, 1000 * q - i % 2)));
        let (Ok(land), Ok(finger), Ok(notch), Ok(lake)) = (
            MultiPolygon::from_loops(&[ring], &limits, &BooleanBudget::default()),
            rect(900, 0, 3000, 40),
            rect(-50, 950, 50, 1100),
            rect(-300, -50, -100, 50),
        ) else {
            panic!("the shapes");
        };
        let Ok(land) = crate::stack_apply(&Outline::empty(), &land, Mode::Add, id(1), &limits, &crate::RegionBudget::default()) else { panic!("the land") };
        let land = land.outline;
        let Ok(cells) = crate::region_cells(&land, &limits) else { panic!("the cells") };
        let apply = |body: &MultiPolygon, mode: Mode, owner: u64| {
            let mut c = cells.clone();
            match crate::stack_apply_in(&mut c, body, mode, id(owner), &limits, &crate::RegionBudget::default()) {
                Ok((applied, _)) => applied.outline,
                Err(e) => panic!("{e:?}"),
            }
        };
        let made = [
            land.clone(),
            apply(&finger, Mode::Add, 2),
            apply(&finger, Mode::Add, 3),
            apply(&notch, Mode::Remove, 2),
            apply(&lake, Mode::Remove, 2),
            apply(&finger, Mode::Add, 2),
        ];
        let mut compared = 0;
        for (i, older) in made.iter().enumerate() {
            for (j, newer) in made.iter().enumerate() {
                let Some(got) = edges_changed(newer, older) else { panic!("{i} against {j}: not compared") };
                let (a, b) = (all_pieces(older), all_pieces(newer));
                let only: Vec<_> = a.iter().filter(|p| b.binary_search(p).is_err()).chain(b.iter().filter(|p| a.binary_search(p).is_err())).collect();
                if only.is_empty() {
                    assert_eq!(got, None, "{j} against {i}: nothing differs");
                }
                for p in &only {
                    assert!(got.is_some_and(|r| r.contains(p.0) && r.contains(p.1)), "{j} against {i}: {p:?} differs outside {got:?}");
                }
                compared += only.len();
            }
        }
        assert!(compared > 0);
        // The finger made twice holds the same pieces in other allocations.
        assert_eq!(edges_changed(&made[5], &made[1]), Some(None));
    }

    #[test]
    fn a_calm_is_whole_away_from_its_discs_and_refuses_what_is_not_a_number() {
        let calm = Calm::new(vec![([0.0, 0.0], 100.0)], 50.0);
        assert!(calm.is_ok(), "a usable calm was refused");
        let Ok(calm) = calm else { return };
        assert_eq!(calm.factor([50.0, 0.0]), 0.0);
        assert!((calm.factor([125.0, 0.0]) - 0.5).abs() < 1e-12);
        assert_eq!(calm.factor([1000.0, 0.0]), 1.0);
        assert!(calm.bounds().is_some_and(|b| b.contains(GridPoint::new(149, 0)) && !b.contains(GridPoint::new(200, 0))));
        for bad in [Calm::new(vec![([f64::NAN, 0.0], 1.0)], 1.0), Calm::new(vec![([0.0, 0.0], -1.0)], 1.0), Calm::new(Vec::new(), 0.0)] {
            let e = bad.err();
            assert_eq!(e, Some(BrushError::BadCalm));
            assert!(e.is_some_and(|e| !fantasymapcraft_base::Explain::message(&e).english().is_empty()));
        }
    }
}
