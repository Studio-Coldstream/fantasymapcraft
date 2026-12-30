//! A cell index carried with an outline from version to version (plan P1b-O4a): [`OutlineCells`].
//!
//! **Where it lives.** An index is per outline version but not per stored version: it is a cache
//! keyed by the version it describes, held by whoever works on that outline (in P1b-O4b the land
//! worker beside its tail), and moved to another version by what differs between the two. One
//! index per object, not one per history step: an index per step would cost a coast-sized copy
//! each, unless the index itself were made of shared nodes (every trie and tree of `geom`'s
//! index), a far larger change. Carrying it costs what changed, whichever way the versions lie
//! (an edit, an undo, a redo, a speculative frame and back). It is derived, never stored: not in
//! the outline, the serialized form or the semantic hash (an outline's `Debug`, equality and
//! bytes do not know it exists), and its holder charges [`OutlineCells::heap_bytes`] (constant
//! time) to its working memory.
//!
//! **How it moves.** Two versions share every chunk and tree node an edit did not reach. The
//! trees of both are compared from the top, by node, height by height, going below a node only
//! where it is not in the other version: what is found in both is kept whole, never read. The
//! changed rings are then seen as runs of kept subtrees and new chunks; their edges go to the
//! index ([`CellIndex::replace`]) as the edges that went and stretches of new boundary between
//! kept edges, so the index reads the cells of the changed edges and nothing else. Should the
//! index refuse the change (it never does for outlines the stack makes; tests hold it to that),
//! the index is built again whole, and [`CarryWork::rebuilt`] says so.
//!
//! **Under a byte cap** ([`OutlineCells::set_cap`]: a deep edit's replay) the index holds at most
//! the cap ([`CellIndex::set_cap`]): an edit, an undo or a carry that would grow it past the cap is
//! refused with `geom`'s `TooMuchMemory` before it allocates past it, and leaves the index spoiled
//! ([`OutlineCells::is_spoiled`]): its holder drops it. An index built again (after a carry it
//! cannot take, or for an outline awaiting the pairing rule) is built within the cap less the one
//! it replaces and the copy of the outline it is built from, all alive at once; one that does not
//! fit is refused, and the index is as it was.

use std::collections::BTreeMap;
use std::sync::Arc;

use fantasymapcraft_base::Limits;
use fantasymapcraft_geom::{BoolOp, BooleanBudget, CellIndex, CellSize, GeomError, GridPoint, MultiPolygon, RestrictedEdit, Stretch, Work, restricted_edit};

use super::Outline;
use super::chunk::ChunkSum;
use super::compare::{CompareWork, RingRun, SharedRun};
use crate::BrushModelError;

/// What carrying an index did.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CarryWork {
    /// Tree nodes and items compared or read to find what changed.
    pub nodes: u64,
    /// Vertices read from the chunks that changed.
    pub vertices: u64,
    /// The index's own work ([`CellIndex::replace`]).
    pub index: Work,
    /// Times the index was built whole instead.
    pub rebuilt: u64,
}

impl CarryWork {
    /// Everything read and changed, in one count.
    pub fn total(&self) -> u64 {
        [self.nodes, self.vertices, self.index.total(), self.rebuilt].into_iter().fold(0, u64::saturating_add)
    }
}

/// Adds `w` to `to`, counter by counter.
fn add_work(to: &mut Work, w: Work) {
    let sum = |a: u64, b: u64| a.saturating_add(b);
    *to = Work {
        lookups: sum(to.lookups, w.lookups),
        clipping: sum(to.clipping, w.clipping),
        budget: sum(to.budget, w.budget),
        engine_given: sum(to.engine_given, w.engine_given),
        engine_returned: sum(to.engine_returned, w.engine_returned),
        splicing: sum(to.splicing, w.splicing),
        maintenance: sum(to.maintenance, w.maintenance),
        depth: sum(to.depth, w.depth),
        emitted: sum(to.emitted, w.emitted),
    };
}

/// A change as [`CellIndex::replace`] takes it: the edges that go, and the stretches of new
/// boundary.
type Change = (Vec<(GridPoint, GridPoint)>, Vec<Stretch>);

/// A cell index of an outline version, carried to other versions by what differs (see the
/// [module](self) docs).
#[derive(Clone, Debug)]
pub struct OutlineCells {
    outline: Outline,
    index: CellIndex,
    limits: Limits,
    /// An edit made in the index whose outline is not known yet ([`OutlineCells::edit`]): what
    /// takes it back.
    pending: Option<fantasymapcraft_geom::Change>,
    /// Whether the outline is as `geom`'s pairing rule leaves it, so the index's rings are its
    /// rings ([`OutlineCells::awaits_pairing`]).
    paired: bool,
}

/// A run of a changed ring, as the comparison left it ([`RingRun`]), read by place.
fn run_len(r: &RingRun<'_>) -> usize {
    r.sum().vertices
}

/// Its vertex `k`: the first and last from the sums, a chunk's from its points, any other of a
/// subtree by one descent (counted in `nodes`).
fn run_vertex(r: &RingRun<'_>, k: usize, nodes: &mut u64) -> GridPoint {
    let found = match r {
        RingRun::Shared(SharedRun::Node(t)) if k == 0 => Some(t.sum.first),
        RingRun::Shared(SharedRun::Node(t)) if k + 1 == t.sum.vertices => Some(t.sum.last),
        RingRun::Shared(SharedRun::Node(t)) => {
            *nodes += t.height() as u64;
            t.find(k, &|s: &ChunkSum| s.vertices).and_then(|(c, _, start)| c.points().get(k - start).copied())
        }
        RingRun::Shared(SharedRun::Chunk(c)) | RingRun::Own(c) => c.points().get(k).copied(),
    };
    found.unwrap_or_default()
}

fn kept_addr(r: &RingRun<'_>) -> Option<usize> {
    matches!(r, RingRun::Shared(_)).then(|| r.addr())
}

/// What follows each kept run in a version's changed rings: the next kept run's address, or
/// `None` for one of the version's own chunks.
type Follows = BTreeMap<usize, Option<usize>>;

fn follows(covers: &[Vec<RingRun<'_>>], into: &mut Follows) {
    for runs in covers {
        let n = runs.len();
        for (i, r) in runs.iter().enumerate() {
            if let Some(addr) = kept_addr(r) {
                into.insert(addr, runs.get((i + 1) % n).and_then(kept_addr));
            }
        }
    }
}

/// A place in a ring's runs: (run, vertex in it).
type At = (usize, usize);

/// Reads a changed ring's points by place, stepping from run to run.
struct Cover<'r, 'a> {
    runs: &'r [RingRun<'a>],
}

impl Cover<'_, '_> {
    fn next(&self, (i, k): At) -> At {
        let n = self.runs.len().max(1);
        if k + 1 < self.runs.get(i).map_or(0, run_len) { (i, k + 1) } else { ((i + 1) % n, 0) }
    }

    fn prev(&self, (i, k): At) -> At {
        let n = self.runs.len().max(1);
        if k > 0 {
            (i, k - 1)
        } else {
            let j = (i + n - 1) % n;
            (j, self.runs.get(j).map_or(0, |r| run_len(r).saturating_sub(1)))
        }
    }

    fn point(&self, (i, k): At, nodes: &mut u64) -> GridPoint {
        self.runs.get(i).map_or(GridPoint::default(), |r| run_vertex(r, k, nodes))
    }

    /// The edge leaving `at` with the points before it and after it: (p, a, b, q).
    fn around(&self, at: At, nodes: &mut u64) -> (GridPoint, GridPoint, GridPoint, GridPoint) {
        let b = self.next(at);
        (self.point(self.prev(at), nodes), self.point(at, nodes), self.point(b, nodes), self.point(self.next(b), nodes))
    }
}

/// Whether the edge from kept run `addr` to the run after it is the same in both versions: the
/// same kept run follows it in each.
fn stable(addr: usize, old: &Follows, new: &Follows) -> bool {
    matches!((old.get(&addr), new.get(&addr)), (Some(Some(a)), Some(Some(b))) if a == b)
}

/// A changed ring's edges that are not inside a kept run and may have changed, each with the
/// points before and after it: an own chunk's edges, and the edge from a kept run's last vertex
/// when another run follows it than in the other version.
fn loose_edges(runs: &[RingRun<'_>], old: &Follows, new: &Follows, work: &mut CarryWork) -> Vec<(GridPoint, GridPoint, GridPoint, GridPoint)> {
    let cover = Cover { runs };
    let mut out = Vec::new();
    for (i, r) in runs.iter().enumerate() {
        match r {
            RingRun::Own(c) => {
                work.vertices += c.points().len() as u64;
                out.extend((0..c.points().len()).map(|k| cover.around((i, k), &mut work.nodes)));
            }
            RingRun::Shared(_) if !stable(r.addr(), old, new) => out.push(cover.around((i, run_len(r).saturating_sub(1)), &mut work.nodes)),
            RingRun::Shared(_) => {}
        }
    }
    out
}

/// A changed ring's stretches between its kept edges (the first and last edges inside kept runs
/// of two or more vertices), or the whole ring as one. Only stretches with an own chunk or a kept
/// run followed by another than before are read; of those, one whose every edge was already a
/// loose edge between the same neighbours is left out (nothing in it changes).
fn ring_stretches(
    runs: &[RingRun<'_>],
    old: &Follows,
    new: &Follows,
    old_around: &BTreeMap<(GridPoint, GridPoint), Vec<(GridPoint, GridPoint)>>,
    work: &mut CarryWork,
) -> Vec<Stretch> {
    let cover = Cover { runs };
    let anchored = |r: &RingRun<'_>| matches!(r, RingRun::Shared(_)) && run_len(r) >= 2;
    let n = runs.len();
    let Some(start) = (0..n).find(|&k| runs.get(k).is_some_and(anchored)) else {
        let mut points = Vec::new();
        for (i, r) in runs.iter().enumerate() {
            points.extend((0..run_len(r)).map(|k| cover.point((i, k), &mut work.nodes)));
        }
        work.vertices += points.len() as u64;
        return vec![Stretch::Closed(points)];
    };
    let mut out = Vec::new();
    let mut k = start;
    loop {
        // From kept run `k`'s last edge to the next anchored run's first.
        let mut j = k + 1;
        while runs.get(j % n).is_some_and(|r| !anchored(r)) && j < k + n {
            j += 1;
        }
        let changed = (k..j).any(|i| match runs.get(i % n) {
            Some(r @ RingRun::Shared(_)) => !stable(r.addr(), old, new),
            _ => true,
        });
        if changed {
            let a = k % n;
            let len_a = runs.get(a).map_or(0, run_len);
            let mut points = vec![cover.point((a, len_a.saturating_sub(2)), &mut work.nodes), cover.point((a, len_a.saturating_sub(1)), &mut work.nodes)];
            for i in k + 1..j {
                let r = i % n;
                points.extend((0..runs.get(r).map_or(0, run_len)).map(|v| cover.point((r, v), &mut work.nodes)));
            }
            points.extend([cover.point((j % n, 0), &mut work.nodes), cover.point((j % n, 1), &mut work.nodes)]);
            work.vertices += points.len() as u64;
            // Unchanged when every edge between the anchors had the same neighbours before.
            let m = points.len();
            let same = (1..m.saturating_sub(2)).all(|i| {
                let (Some(&p), Some(&a), Some(&b), Some(&q)) = (points.get(i - 1), points.get(i), points.get(i + 1), points.get(i + 2)) else { return false };
                old_around.get(&(a, b)).is_some_and(|v| v.contains(&(p, q)))
            });
            if !same {
                out.push(Stretch::Open(points));
            }
        }
        if j % n == start || j >= start + n {
            break;
        }
        k = j;
    }
    out
}

impl OutlineCells {
    /// The index of `outline` over cells of `size`, built whole.
    pub fn new(outline: &Outline, size: CellSize, limits: &Limits) -> Result<Self, BrushModelError> {
        Self::new_capped(outline, size, limits, None)
    }

    /// [`OutlineCells::new`] holding at most `cap` bytes ([`OutlineCells::set_cap`]): a build that
    /// would pass it is refused with `TooMuchMemory` before it allocates past it.
    pub fn new_capped(outline: &Outline, size: CellSize, limits: &Limits, cap: Option<u64>) -> Result<Self, BrushModelError> {
        let (index, paired) = CellIndex::build_capped(&outline.to_region(), size, limits, cap)?;
        Ok(OutlineCells { outline: outline.clone(), index, limits: *limits, pending: None, paired })
    }

    /// The most bytes the index may hold from now on (`None`: no cap, the default); see the
    /// [module](self) docs.
    pub fn set_cap(&mut self, cap: Option<u64>) {
        self.index.set_cap(cap);
    }

    /// Whether an edit, undo or carry was refused part way for the cap: the index describes no
    /// outline, every later edit or carry is refused, and its holder drops it.
    pub fn is_spoiled(&self) -> bool {
        self.index.is_spoiled()
    }

    /// The version the index describes.
    pub fn outline(&self) -> &Outline {
        &self.outline
    }

    pub fn index(&self) -> &CellIndex {
        &self.index
    }

    /// The bytes the index holds on the heap, and this holder's own: constant time. The outline
    /// it describes is not counted (the version is held, and counted, by the document).
    pub fn heap_bytes(&self) -> u64 {
        self.index.heap_bytes().saturating_add(size_of::<Self>() as u64)
    }

    /// `body` applied to the region by `op` in the cells it touches and `expansion` rings around
    /// them (`geom`'s [`restricted_edit`]): what changed, as the region's geometry. The index then
    /// holds the edited region while [`OutlineCells::outline`] is still the version before: the
    /// caller makes the new version of the outline from the change and gives it to
    /// [`OutlineCells::commit`], or takes the edit back with [`OutlineCells::abandon`] (a carry or
    /// another edit takes it back first). Refused as `restricted_edit` refuses, with the index as
    /// it was; should reading the change fail, the index is built again whole (counted in the
    /// next carry's [`CarryWork::rebuilt`] by the caller's own fallback) and the refusal given.
    pub fn edit(&mut self, body: &MultiPolygon, op: BoolOp, expansion: u32, budget: &BooleanBudget) -> Result<RestrictedEdit, BrushModelError> {
        self.abandon()?;
        match restricted_edit(&mut self.index, body, op, expansion, &self.limits, budget) {
            Ok(edit) => {
                self.pending = Some(edit.undo.clone());
                Ok(edit)
            }
            Err(e) => {
                // Only a change that could not be read back leaves the index changed (or one
                // refused for the cap, which spoils it).
                if matches!(e, GeomError::Mismatch) && !self.index.is_spoiled() {
                    let outline = self.outline.clone();
                    self.build_again(&outline)?;
                }
                Err(e.into())
            }
        }
    }

    /// The edit made by [`OutlineCells::edit`] is `outline`: the index now describes it.
    pub fn commit(&mut self, outline: &Outline) {
        self.pending = None;
        self.outline = outline.clone();
    }

    /// Takes back an edit made by [`OutlineCells::edit`] and not committed, if there is one: the
    /// index holds [`OutlineCells::outline`] again. Should the index refuse its own undo (never
    /// seen; tests hold it to that), it is built again whole. The index's work.
    pub fn abandon(&mut self) -> Result<Work, BrushModelError> {
        let Some(undo) = self.pending.take() else { return Ok(Work::default()) };
        match self.index.replace(&undo.removed, &undo.stretches, &self.limits) {
            Ok(w) => Ok(w),
            Err(e) if self.index.is_spoiled() => {
                self.pending = Some(undo);
                Err(e.into())
            }
            Err(_) => match self.build_again(&self.outline.clone()) {
                Ok(()) => Ok(Work::default()),
                // Still edited: kept pending, so no carry or edit trusts it as the outline's.
                Err(e) => {
                    self.pending = Some(undo);
                    Err(e)
                }
            },
        }
    }

    /// Whether the outline is not as `geom`'s pairing rule (P1b-O1b) leaves it: rings that touch
    /// where the rule joins them (holes meeting at a point, say), in an outline stored before the
    /// rule or built by [`Outline::new`] from such a region. The index is built paired, so its rings
    /// differ from the outline's there, and an edit in it, however far away, would keep the
    /// outline's old rings where the whole-ring stack re-pairs them: callers edit through the whole
    /// outline until a version made by it is carried (a carry then builds the index again).
    pub fn awaits_pairing(&self) -> bool {
        !self.paired
    }

    /// Whether an edit waits for [`OutlineCells::commit`] or [`OutlineCells::abandon`].
    pub fn is_pending(&self) -> bool {
        self.pending.is_some()
    }

    /// The face of the edited region around `p` ([`CellIndex::face_edge`]).
    pub fn face_edge(&mut self, p: GridPoint, reach: fantasymapcraft_geom::CellRange) -> Result<fantasymapcraft_geom::Face, BrushModelError> {
        Ok(self.index.face_edge(p, reach)?)
    }

    /// Carries the index to `to`, by what differs from the version it describes (see the
    /// [module](self) docs); what it did. Refused only as [`CellIndex::build`] refuses `to`. An
    /// edit not committed is taken back first.
    pub fn carry(&mut self, to: &Outline) -> Result<CarryWork, BrushModelError> {
        let mut work = CarryWork { index: self.abandon()?, ..CarryWork::default() };
        if Arc::ptr_eq(self.outline.shared_index(), to.shared_index()) {
            return Ok(work);
        }
        if !self.paired {
            // The index is not the outline's: what differs between the versions does not say
            // what to change in it.
            self.rebuild(to, &mut work)?;
            self.outline = to.clone();
            return Ok(work);
        }
        match self.change(to, &mut work) {
            // Whether `to` is as the pairing rule leaves it is read from `to` where it differs:
            // the rest is the version before, which was (Codex's verify of #167).
            Some((removed, stretches)) => match self.index.replace_telling(&removed, &stretches, &self.limits) {
                Ok((w, paired)) => {
                    self.paired = paired;
                    add_work(&mut work.index, w);
                }
                Err(e) if self.index.is_spoiled() => return Err(e.into()),
                Err(_) => self.rebuild(to, &mut work)?,
            },
            None => self.rebuild(to, &mut work)?,
        }
        self.outline = to.clone();
        Ok(work)
    }

    /// Moves the index to `to`, a version holding the very region it describes in other
    /// allocations (what [`Outline::new_sharing`] makes of it beside an older version), the index
    /// left as it is: `to`'s rings are read once against the version's, point by point (linear in
    /// the vertices, nothing allocated), where [`OutlineCells::carry`] between versions that share
    /// no node would take every edge out of the index and put it back. `false`, the index moved
    /// nowhere, when `to` holds another region or the index is spoiled (it is refused, as every
    /// carry of it is). An edit not committed is taken back first.
    pub fn carry_to_same(&mut self, to: &Outline) -> Result<bool, BrushModelError> {
        self.abandon()?;
        if self.is_spoiled() {
            return Ok(false);
        }
        let from = &self.outline;
        let same_ring = |a: super::OutlineRing<'_>, b: super::OutlineRing<'_>| a.len() == b.len() && a.points().eq(b.points());
        let same = Arc::ptr_eq(from.shared_index(), to.shared_index())
            || (from.ring_count() == to.ring_count()
                && from.vertex_count() == to.vertex_count()
                && from.polygons().len() == to.polygons().len()
                && from
                    .polygons()
                    .zip(to.polygons())
                    .all(|(a, b)| a.holes().len() == b.holes().len() && a.rings().zip(b.rings()).all(|(x, y)| same_ring(x, y))));
        if same {
            self.outline = to.clone();
        }
        Ok(same)
    }

    fn rebuild(&mut self, to: &Outline, work: &mut CarryWork) -> Result<(), BrushModelError> {
        self.build_again(to)?;
        work.rebuilt += 1;
        Ok(())
    }

    /// The index built again whole for `outline`, within its cap less the index it replaces and
    /// the copy of `outline` it is built from (all alive at once), and given the cap again; one
    /// past it is refused, with the index as it was.
    fn build_again(&mut self, outline: &Outline) -> Result<(), BrushModelError> {
        let cap = self.index.cap();
        let copy = u64::try_from(outline.vertex_count()).unwrap_or(u64::MAX).saturating_mul(Outline::REGION_COPY_PER_VERTEX);
        let within = cap.map(|c| c.saturating_sub(self.index.heap_bytes()).saturating_sub(copy));
        if let (Some(c), Some(w)) = (cap, within)
            && w == 0
        {
            return Err(GeomError::TooMuchMemory { needed: self.index.heap_bytes().saturating_add(copy).saturating_add(1), cap: c }.into());
        }
        let (mut index, paired) = CellIndex::build_capped(&outline.to_region(), self.index.size(), &self.limits, within)?;
        index.set_cap(cap);
        (self.index, self.paired) = (index, paired);
        Ok(())
    }

    /// What changed from the version the index describes to `to`, as [`CellIndex::replace`]
    /// takes it; `None` when the versions cannot be compared by their shared nodes.
    fn change(&self, to: &Outline, work: &mut CarryWork) -> Option<Change> {
        let mut seen = CompareWork::default();
        let found = to.compare(&self.outline, &mut seen);
        work.nodes += seen.nodes;
        let found = found?;
        let mut seen = CompareWork::default();
        let old_covers: Vec<Vec<RingRun<'_>>> = found.older_rings().iter().map(|r| found.runs(r, &mut seen)).collect();
        let new_covers: Vec<Vec<RingRun<'_>>> = found.newer_rings().iter().map(|r| found.runs(r, &mut seen)).collect();
        work.nodes += seen.nodes;
        let (mut old_follows, mut new_follows) = (Follows::new(), Follows::new());
        follows(&old_covers, &mut old_follows);
        follows(&new_covers, &mut new_follows);
        // The old version's loose edges that may have changed, with the points around each.
        let mut old_around: BTreeMap<(GridPoint, GridPoint), Vec<(GridPoint, GridPoint)>> = BTreeMap::new();
        for runs in &old_covers {
            for (p, a, b, q) in loose_edges(runs, &old_follows, &new_follows, work) {
                old_around.entry((a, b)).or_default().push((p, q));
            }
        }
        let mut stretches = Vec::new();
        let mut new_loose: BTreeMap<(GridPoint, GridPoint), usize> = BTreeMap::new();
        for runs in &new_covers {
            for (_, a, b, _) in loose_edges(runs, &old_follows, &new_follows, work) {
                *new_loose.entry((a, b)).or_default() += 1;
            }
            stretches.extend(ring_stretches(runs, &old_follows, &new_follows, &old_around, work));
        }
        // The old loose edges the new version does not have.
        let mut removed = Vec::new();
        for (edge, around) in &old_around {
            let left = new_loose.get(edge).copied().unwrap_or(0);
            removed.extend(std::iter::repeat_n(*edge, around.len().saturating_sub(left)));
        }
        Some((removed, stretches))
    }
}
