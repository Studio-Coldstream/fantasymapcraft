//! The stack rule in the cells an entry's body touches (plan P1b-O4b, CONCEPT §2.11): the same
//! [`Applied`] as [`stack_apply`](crate::stack_apply), bit for bit and owners included, for work
//! that follows the cells the body touches instead of the outline's size.
//!
//! **How.** The caller holds the outline's cell index ([`OutlineCells`], carried from version to
//! version). `geom`'s restricted boolean applies the body in the body's cells and [`EXPANSION`]
//! rings around them, and reads back what it changed as the region's own geometry: the old
//! stretches of boundary that went (each between two edges that stay), the new stretches in their
//! place, and the rings made or lost whole ([`fantasymapcraft_geom::RestrictedEdit`]). The edges
//! at the ends of the old stretches are found in the outline by their points, all in one descent
//! ([`Outline::find_edges`]: through the tree nodes whose boxes hold a point), which places every
//! stretch in its ring; the vertices and spans of the old stretches are read there. Stretches the
//! restricted boolean gave back as they were (it takes every edge that enters its window), owners
//! included, are left out: a ring whose every stretch came back stays, and the others' old runs go
//! on through them. The new rings are the new stretches joined by the runs of old rings between
//! them, each run named by its ring and vertex range, and the outline's next version is spliced
//! from them ([`Outline::splice`]): only the chunks and tree nodes near the change are new.
//!
//! **Owners.** Every new edge gets its owners by the rule the whole-ring path applies
//! (`stack::Owners`), over the same sources near the dirty area: the body's edges, and the old
//! edges the edit changed or ran along, in the outline's order. An old edge that stays keeps its
//! spans. The whole-ring path also reads again every edge whose bounds touch the dirty area; one
//! that the body does not reach (it does not enter the restricted window, which with one ring of
//! cells holds the dirty area with a cell to spare) has itself as its only source there and keeps
//! its spans, so the two agree (`tests/it/cells.rs` holds them to it). The old edges by line, for
//! the edges that reach beyond the dirty area, are those the change read, never the outline's
//! (#155).
//!
//! **Polygons.** A new ring's role is the sign of its area (an old ring's runs summed as the ring
//! less its old stretches when they all went into one new ring, else from the trees' sums run by
//! run). Each old polygon the edit reached keeps a main part: itself when its outer ring did not
//! change, else the new outer ring with the largest box made of its outer ring's runs, which takes
//! the old ring's place (of several, the one with the most holes; the others' holes move to it).
//! Its other parts are the other new outer rings made of its runs or its holes' runs (a polygon cut
//! in two, an island cut out of its land through a lake); of its holes that stay, those whose boxes
//! meet another part are tested with a ray against that part's ring (`RingAt::crossings`, reading
//! only the nodes that reach the ray) and move there when inside. A hole made of runs of old holes
//! stays in their polygon, in the part that holds it; one made only of runs of outer rings belongs
//! to the new outer ring made of the same rings (or, of several, the one a ray finds it in). A ring
//! made wholly in the window is a new polygon if it is an outer ring; a hole belongs to the polygon
//! whose boundary bounds the face just outside it, which the index finds near the hole
//! ([`fantasymapcraft_geom::CellIndex::face_edge`]).
//!
//! **The whole outline**, where the cells cannot say ([`Whole`]): the restricted boolean refuses,
//! finding the old stretches passes its cap (rings nested around the edit), a polygon is lost
//! with holes that stay, a ray meets a ring at one of its points, a hole's polygon
//! is not settled, or the change does not fit the outline as found. Then the edit is taken back
//! from the index, [`stack_apply`](crate::stack_apply)'s whole-ring path gives the result, and the
//! index is carried to it: the same result, at the whole outline's cost ([`CellWork::whole`]). The
//! E2 and work tests' edits go there only where the restricted boolean refuses because the kept
//! piece of a cut edge, turned by the cut's rounding, sweeps past a vertex outside its window
//! (#243: the whole-ring boolean changes the boundary there).
//!
//! **Under a byte cap** (`budget.boolean.max_bytes` other than `u64::MAX`: a deep edit's replay,
//! #271b): a restricted boolean refused for its memory is refused, its window's need stated, and
//! not tried through the whole outline here: the caller decides (a replay drops its index and
//! takes the step through the whole outline with the room the index held). The whole outline is
//! given the cap less its copy of the outline as a region; a refusal for memory states its need
//! against the cap, the copy included. The index's own growth is held by its cap
//! ([`OutlineCells::set_cap`]), which the caller sets. The splice that makes the next version is
//! given what is left of the cap beside what the step holds then (#402): the index's growth in the
//! edit, the change, and the maps that placed it and gave it its owners ([`WHOLE_STEP_PER_VERTEX`]
//! per vertex of the change, as for the stack rule's own maps, and each span they copy); it is
//! charged before it allocates and refused past that (`Outline::splice_within`). In a replay that
//! refusal is the step's, like the boolean's, its need stated with what the step held beside it,
//! and the edit is taken back from the index; a commit or a preview goes through the whole outline
//! instead ([`Whole::Refused`]), as the charge is an estimate above the splice's need, not a bound
//! on the whole outline's. A replay's step ([`replay_in`]) goes through the whole outline beside
//! the index only where that fits, and carries the index to its result only within the index's cap
//! less the result's new nodes; else it says so ([`Stepped`]), and the replay drops the index.
//! The replay whole-ring paths (`apply_in`'s yielding branch and `StackOp::apply`) charge their
//! input copy, maps and owner spans before allocating them, and their output maps and outline
//! after the boolean gives its vertex count (#418).

use std::cell::Cell;
use std::collections::{BTreeMap, BTreeSet};

use fantasymapcraft_base::{Limits, ObjectId};
use fantasymapcraft_brush_model::outline::{CarryWork, FindWork, Home, OutlineCells, OutlineEdit, Piece, RingAt, RingEdit, RingRef, SpliceWork, ray_crossing};
use fantasymapcraft_brush_model::{BrushModelError, Mode, Outline, OwnerSpan};
use fantasymapcraft_geom::{BYTES_PER_EDGE, BoolOp, CellSize, Face, GeomError, GridPoint, GridRect, MultiPolygon, RestrictedEdit, Stretch, Work};

use fantasymapcraft_brush::BrushError;

use super::stack::{Applied, Owners, RegionBudget, dirty_of, reads_cap, stack_apply_over};

/// The side of a region index's cells: `2^16` quanta, 64 map units.
pub const CELL_LOG2: u32 = 16;
/// The rings of cells around a body's own that its restricted boolean takes: one, so the window
/// holds the dirty area with a cell to spare.
pub const EXPANSION: u32 = 1;
/// What a step through the whole ring holds besides its copy of the outline, per vertex of the
/// outline beneath and of the body: the stack rule's own maps (every old edge by its ends, the
/// kept edges, the output's edges and spans) and the outline it makes, which follow its boolean
/// (so a step holds the larger of these and the boolean's bound, not both). Measured (D146 PR 2) on
/// §5's combs of 15k to 250k vertices: 285–288 bytes a vertex beside the copy for a paired outline,
/// 619–623 for one awaiting the pairing rule (its every chunk new); with a margin.
pub const WHOLE_STEP_PER_VERTEX: u64 = 640;
/// What finding the old stretches in the outline may read per stretch (tree nodes and chunk
/// vertices, `FindWork`): a descent through the nodes whose boxes hold its first vertex, a few
/// per level, and the chunks there (at most `CHUNK_WINDOW` vertices each). Past it (many rings
/// nested around the edit, each read), the edit goes through the whole outline
/// ([`Whole::Crowded`]).
pub const FIND_PER_EDGE: u64 = 2048;

/// The cell index of `outline` for [`stack_apply_in`], built whole (`O(n)`): once per object, then
/// carried ([`OutlineCells::carry`]).
pub fn region_cells(outline: &Outline, limits: &Limits) -> Result<OutlineCells, BrushError> {
    Ok(OutlineCells::new(outline, CellSize::new(CELL_LOG2)?, limits)?)
}

/// [`region_cells`] holding at most `cap` bytes (`None`: no cap): every growth of the index is
/// checked against the cap before it allocates, and one past it refuses the build
/// ([`OutlineCells::new_capped`]).
pub(crate) fn region_cells_capped(outline: &Outline, limits: &Limits, cap: Option<u64>) -> Result<OutlineCells, BrushError> {
    Ok(OutlineCells::new_capped(outline, CellSize::new(CELL_LOG2)?, limits, cap)?)
}

/// Peak bytes constructing and retaining an outline's copied input region.
pub(crate) fn region_copy(vertices: usize) -> u64 {
    u64::try_from(vertices).unwrap_or(u64::MAX).saturating_mul(Outline::REGION_COPY_PER_VERTEX)
}

pub(crate) fn index_region_copy(outline: &Outline) -> u64 {
    region_copy(outline.vertex_count())
}

/// `e`, a refusal for memory under the cap `cap`, with `more` bytes added to its need and stated
/// against `cap`.
fn needing_more(e: BrushError, more: u64, cap: u64) -> BrushError {
    match e {
        BrushError::Geom(GeomError::TooMuchMemory { needed, .. }) => BrushError::Geom(GeomError::TooMuchMemory { needed: needed.saturating_add(more), cap }),
        e => e,
    }
}

/// What [`stack_apply_in`] read and made: the deterministic measure of §5 "Locality of work".
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CellWork {
    /// The restricted boolean and reading its change back.
    pub index: Work,
    /// Finding the changed stretches in the outline and reading them.
    pub find: FindWork,
    /// Making the next version.
    pub splice: SpliceWork,
    /// New edges given their owners.
    pub resolved: u64,
    /// The old edges' reads along lines (`stack::Lines`).
    pub reads: u64,
    /// The old edges indexed by line for those reads: the change's, never the outline's (#155).
    pub lines: u64,
    /// Carrying the index after the whole outline was read, or taking an edit back.
    pub carry: CarryWork,
    /// 1 when the edit went through the whole outline instead.
    pub whole: u64,
    /// Why, when it did.
    pub why: Option<Whole>,
}

/// Why an edit went through the whole outline (see the [module](self) docs).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Whole {
    /// The restricted boolean refused: a window it cannot close or join, one past its budget, or a
    /// kept piece of a cut edge turned past a vertex outside the window (#243); or, under a cap,
    /// the splice that makes the next version needs more than the step has left (#402).
    Refused,
    /// An outer ring with holes that stay was cut in two: which side holds each is far away.
    Split,
    /// An outer ring was cut out of a polygon's land through one of its holes, and the polygon has
    /// other holes, which may now lie in it.
    Carved,
    /// The outline is not as `geom`'s pairing rule leaves it (stored before P1b-O1b, or built by
    /// `Outline::new` from rings that touch where the rule joins them): its index is not its rings,
    /// so every edit goes through the whole outline until one is committed, whose result is
    /// paired ([`OutlineCells::awaits_pairing`]).
    Unpaired,
    /// Finding the old stretches in the outline passed [`FIND_PER_EDGE`]: many rings nested around
    /// the edit, whose boxes all hold it, are each read.
    Crowded,
    /// The cells do not settle a new hole's polygon: the polygon it was in was lost, or a ray from
    /// it met a ring at one of its points.
    Unhomed,
    /// The owners of a new edge were not found, or what the change says does not fit the outline as
    /// found or the splice (never seen in the tests; the whole outline gives the result or the
    /// refusal).
    Inconsistent,
}

impl CellWork {
    /// Adds a carry's work to [`CellWork::carry`].
    pub(crate) fn add_carry(&mut self, c: CarryWork) {
        self.carry = CarryWork {
            nodes: self.carry.nodes.saturating_add(c.nodes),
            vertices: self.carry.vertices.saturating_add(c.vertices),
            index: add_work(self.carry.index, c.index),
            rebuilt: self.carry.rebuilt.saturating_add(c.rebuilt),
        };
    }

    /// Adds `w`, counter by counter; `why` stays the first reason given.
    pub(crate) fn add(&mut self, w: &CellWork) {
        let s = u64::saturating_add;
        self.index = add_work(self.index, w.index);
        self.find = FindWork { nodes: s(self.find.nodes, w.find.nodes), vertices: s(self.find.vertices, w.find.vertices) };
        let mut trees = self.splice.trees;
        trees.add(w.splice.trees);
        self.splice = SpliceWork {
            vertices: s(self.splice.vertices, w.splice.vertices),
            chunks: s(self.splice.chunks, w.splice.chunks),
            trees,
            rings: s(self.splice.rings, w.splice.rings),
        };
        self.resolved = s(self.resolved, w.resolved);
        self.reads = s(self.reads, w.reads);
        self.lines = s(self.lines, w.lines);
        self.add_carry(w.carry);
        self.whole = s(self.whole, w.whole);
        self.why = self.why.or(w.why);
    }

    /// The counters by name, for flatness checks (§5 "Locality of work": each on its own).
    pub fn counters(&self) -> [(&'static str, u64); 18] {
        [
            ("index lookups", self.index.lookups),
            ("index clipping", self.index.clipping),
            ("index budget", self.index.budget),
            ("index splicing", self.index.splicing),
            ("index maintenance", self.index.maintenance),
            ("index depth", self.index.depth),
            ("find nodes", self.find.nodes),
            ("find vertices", self.find.vertices),
            ("splice vertices", self.splice.vertices),
            ("splice chunks", self.splice.chunks),
            ("splice tree reads", self.splice.trees.read),
            ("splice tree nodes made", self.splice.trees.made),
            ("splice ring steps", self.splice.rings),
            ("resolved", self.resolved),
            ("line reads", self.reads),
            ("lines indexed", self.lines),
            ("carry", self.carry.total()),
            ("whole", self.whole),
        ]
    }
}

/// [`stack_apply`](crate::stack_apply) of `body` to `cells`' outline ([`OutlineCells::outline`]),
/// in the cells the body touches (see the [module](self) docs): the same result, and what it
/// cost. `cells` then describes the result's outline. Refused as `stack_apply` refuses.
pub fn stack_apply_in(
    cells: &mut OutlineCells,
    body: &MultiPolygon,
    mode: Mode,
    owner: ObjectId,
    limits: &Limits,
    budget: &RegionBudget,
) -> Result<(Applied, CellWork), BrushError> {
    apply_in(cells, body, mode, owner, limits, budget, Use::Keep).and_then(Stepped::into_applied)
}

/// What a step in the cells came to, for a replay under a cap ([`replay_in`]).
pub(crate) enum Stepped {
    /// Applied, the index describing the result.
    Applied(Applied, CellWork),
    /// The cells could not take it and the step through the whole ring does not fit beside the
    /// index (its copy of the outline and the larger of its boolean's bound and
    /// [`WHOLE_STEP_PER_VERTEX`]): nothing applied; the caller drops the index first.
    Yield,
    /// Applied through the whole ring, but the index could not be carried to the result within
    /// its cap less the result's own new nodes: the caller drops the index.
    Dropped(Applied, CellWork),
}

impl Stepped {
    /// The step's result, for a caller that never asks the cells to yield.
    fn into_applied(self) -> Result<(Applied, CellWork), BrushError> {
        match self {
            Stepped::Applied(a, w) | Stepped::Dropped(a, w) => Ok((a, w)),
            Stepped::Yield => Err(BrushError::Geom(GeomError::TooMuchMemory { needed: u64::MAX, cap: 0 })),
        }
    }
}

/// [`stack_apply_in`] for a deep edit's replay (D146 PR 2): under a cap, a step the cells cannot
/// take goes through the whole ring beside the index only when that fits beside it
/// ([`Stepped::Yield`] otherwise), and the index is carried to its result only within its cap
/// less the result's own new nodes ([`Stepped::Dropped`] otherwise), so the index and a whole
/// step are held at once only where both fit.
pub(crate) fn replay_in(
    cells: &mut OutlineCells,
    body: &MultiPolygon,
    mode: Mode,
    owner: ObjectId,
    limits: &Limits,
    budget: &RegionBudget,
) -> Result<Stepped, BrushError> {
    apply_in(cells, body, mode, owner, limits, budget, Use::Replay)
}

/// [`stack_apply_in`] for a preview (a speculative frame): `cells` describes the outline it was
/// given afterwards, the edit taken back from the index by its undo (what the edit changed, not
/// the outline).
pub(crate) fn preview_in(
    cells: &mut OutlineCells,
    body: &MultiPolygon,
    mode: Mode,
    owner: ObjectId,
    limits: &Limits,
    budget: &RegionBudget,
) -> Result<(Applied, CellWork), BrushError> {
    apply_in(cells, body, mode, owner, limits, budget, Use::Preview).and_then(Stepped::into_applied)
}

/// What a step in the cells is for: kept (a commit, a tail's stored result), taken back from the
/// index afterwards (a preview), or kept in a replay under a cap ([`replay_in`]).
#[derive(Clone, Copy, PartialEq, Eq)]
enum Use {
    Keep,
    Preview,
    Replay,
}

fn apply_in(
    cells: &mut OutlineCells,
    body: &MultiPolygon,
    mode: Mode,
    owner: ObjectId,
    limits: &Limits,
    budget: &RegionBudget,
    using: Use,
) -> Result<Stepped, BrushError> {
    let (keep, yielding) = (using != Use::Preview, using == Use::Replay);
    let outline = cells.outline().clone();
    let mut work = CellWork::default();
    let Some(dirty) = dirty_of(body) else {
        return Ok(Stepped::Applied(Applied { outline, geometry_changed: false, owners_changed: false, dirty: None, changed: None }, work));
    };
    let op = match mode {
        Mode::Add => BoolOp::Union,
        Mode::Remove => BoolOp::Difference,
    };
    let cap = budget.boolean.max_bytes;
    // Under a cap, the body's edge term of the restricted boolean's bound is refused past it before
    // the window is read (the whole-ring path checks its edge term the same way, #277): reading a
    // large body's window allocates before `geom` counts its bound.
    if cap != u64::MAX {
        let edges = body.rings().map(|r| r.points().len() as u64).fold(0u64, u64::saturating_add);
        let needed = BYTES_PER_EDGE.saturating_mul(edges);
        if needed > cap {
            return Err(BrushError::Geom(GeomError::TooMuchMemory { needed, cap }));
        }
    }
    work.why = Some(Whole::Refused);
    if cells.awaits_pairing() {
        work.why = Some(Whole::Unpaired);
    } else {
        let heap = cells.heap_bytes();
        match cells.edit(body, op, EXPANSION, &budget.boolean) {
            Ok(edit) => {
                work.index = edit.done.work;
                let grown = cells.heap_bytes().saturating_sub(heap);
                let local = Local { outline: &outline, edit: &edit, body, mode, owner, dirty, budget, grown, refused: Cell::new(None) };
                match local.apply(&mut work) {
                    Ok(Ok(applied)) => {
                        work.why = None;
                        if keep {
                            cells.commit(&applied.outline);
                        } else {
                            work.carry.index = cells.abandon()?;
                        }
                        return Ok(Stepped::Applied(applied, work));
                    }
                    // In a replay, the splice's need past what the step has left is the step's
                    // refusal, as the boolean's is, and the edit is taken back from the index (the
                    // replay drops it); a commit or a preview goes through the whole outline.
                    Ok(Err(why)) => {
                        if let Some(e) = local.refused.take()
                            && yielding
                        {
                            cells.abandon()?;
                            return Err(e);
                        }
                        work.why = Some(why);
                    }
                    Err(_) => work.why = Some(Whole::Inconsistent),
                }
            }
            // Under a cap, the window's need past it is the step's refusal: the whole outline would
            // need at least as much (see the [module](self) docs). The index is as it was.
            Err(BrushModelError::Geom(e @ GeomError::TooMuchMemory { .. })) if cap != u64::MAX => return Err(BrushError::Geom(e)),
            Err(_) => {}
        }
    }
    // The whole outline, under a cap given what is left of it beside its copy of the outline.
    work.whole = 1;
    work.carry.index = cells.abandon()?;
    let mut whole = *budget;
    let copy = if cap == u64::MAX { 0 } else { region_copy(outline.vertex_count()) };
    if cap != u64::MAX {
        // For a replay, the step beside the index only if its copy and the larger of its bound and
        // its maps fit what the index leaves (D146 PR 2); else the index goes first.
        let vertices = (outline.vertex_count() as u64).saturating_add(body.rings().map(|r| r.points().len() as u64).sum());
        if yielding && copy.saturating_add(WHOLE_STEP_PER_VERTEX.saturating_mul(vertices)) > cap {
            return Ok(Stepped::Yield);
        }
        if copy > cap {
            return Err(BrushError::Geom(GeomError::TooMuchMemory { needed: copy, cap }));
        }
        if !yielding {
            whole.boolean.max_bytes = cap - copy;
        }
    }
    let result = if yielding {
        super::stack::replay_whole(&outline, body, mode, owner, limits, budget)
    } else {
        stack_apply_over(&outline, &outline.to_region(), body, mode, owner, limits, &whole)
    };
    let applied = match result {
        Err(BrushError::Geom(GeomError::TooMuchMemory { .. })) if yielding => return Ok(Stepped::Yield),
        r => r.map_err(|e| needing_more(e, copy, cap))?,
    };
    if keep {
        // For a replay, carried within the index's cap less the result's own new nodes, alive
        // beside it; one that does not fit is dropped, the step kept.
        let held = cells.index().cap();
        if yielding && let Some(c) = held {
            cells.set_cap(Some(c.saturating_sub(fresh_bytes(&applied.outline, &outline))));
        }
        let carried = cells.carry(&applied.outline);
        cells.set_cap(held);
        match carried {
            Ok(c) => work.add_carry(c),
            Err(_) if yielding => return Ok(Stepped::Dropped(applied, work)),
            Err(e) => return Err(e.into()),
        }
    }
    Ok(Stepped::Applied(applied, work))
}

/// The bytes of the nodes `after` holds that `before` does not (its own new chunks and tree
/// nodes), each once: linear in the two outlines' nodes, not their vertices.
fn fresh_bytes(after: &Outline, before: &Outline) -> u64 {
    use fantasymapcraft_brush_model::outline::NodeVisit;
    let mut held = BTreeSet::new();
    before.visit_nodes(&mut |n| {
        held.insert(n.addr());
        NodeVisit::Descend
    });
    let mut bytes = 0u64;
    after.visit_nodes(&mut |n| {
        if held.contains(&n.addr()) {
            return NodeVisit::Skip;
        }
        bytes = bytes.saturating_add(n.bytes());
        NodeVisit::Descend
    });
    bytes
}

fn add_work(a: Work, b: Work) -> Work {
    let s = u64::saturating_add;
    Work {
        lookups: s(a.lookups, b.lookups),
        clipping: s(a.clipping, b.clipping),
        budget: s(a.budget, b.budget),
        engine_given: s(a.engine_given, b.engine_given),
        engine_returned: s(a.engine_returned, b.engine_returned),
        splicing: s(a.splicing, b.splicing),
        maintenance: s(a.maintenance, b.maintenance),
        depth: s(a.depth, b.depth),
        emitted: s(a.emitted, b.emitted),
    }
}

/// Edges by their ends, each with its ring and the place of its first vertex.
type Places = BTreeMap<(GridPoint, GridPoint), (usize, usize)>;

/// An old edge the edit changed or that bounds a change: where it is and its spans.
struct OldEdge {
    ring: usize,
    place: usize,
    spans: Vec<OwnerSpan>,
}

/// A new ring as it is made: its pieces, the old rings its runs come from, and whether it was made
/// wholly in the window (a closed stretch, by its place among the change's stretches).
struct Made {
    pieces: Vec<Piece>,
    from: BTreeSet<usize>,
    closed: Option<usize>,
    area: i128,
    outer: bool,
    /// Its box, and each piece's first and last vertices.
    bounds: Option<GridRect>,
    ends: Vec<(GridPoint, GridPoint)>,
}

/// What an old polygon's outer ring becomes.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Fate {
    /// Unchanged, or replaced by a new ring (which its holes follow).
    Stays,
    /// Taken into new outer ring `k`, which replaces another: its holes move there.
    Into(usize),
    /// Gone, with no new outer ring made of its runs.
    Lost,
}

struct Local<'a> {
    outline: &'a Outline,
    edit: &'a RestrictedEdit,
    body: &'a MultiPolygon,
    mode: Mode,
    owner: ObjectId,
    dirty: GridRect,
    budget: &'a RegionBudget,
    /// The bytes the index grew by in the edit, held beside the splice under a cap.
    grown: u64,
    /// The splice's refusal under a cap, past what the step has left ([`Whole::Refused`] says
    /// so): a replay's step refuses with it, a commit or a preview goes through the whole outline.
    refused: Cell<Option<BrushError>>,
}

/// `q.x · p.y − p.x · q.y`: an edge's part of a ring's twice signed area (positive for an outer
/// ring), as `brush-model` and `geom` count it.
fn area_term(p: GridPoint, q: GridPoint) -> i128 {
    i128::from(q.x) * i128::from(p.y) - i128::from(p.x) * i128::from(q.y)
}

impl Local<'_> {
    /// The result, or why the whole outline must give it (see the [module](self) docs).
    fn apply(&self, work: &mut CellWork) -> Result<Result<Applied, Whole>, BrushError> {
        let outline = self.outline;
        let find = &mut work.find;
        // 1. The old stretches, found in the outline and read; the edges that bound them.
        let mut old: BTreeMap<(GridPoint, GridPoint), OldEdge> = BTreeMap::new();
        // The edges the old stretches start and end on, by their ends: their rings and places.
        let (mut starts, mut ends): (Places, Places) = (BTreeMap::new(), BTreeMap::new());
        let mut changed: BTreeSet<usize> = BTreeSet::new();
        // Each changed ring, found once; the twice area of the edges of its old stretches.
        let mut rings: BTreeMap<usize, RingAt<'_>> = BTreeMap::new();
        let mut stretch_areas: Vec<(usize, i128)> = Vec::new();
        // The vertex at each place where an old stretch starts or ends.
        let mut anchor_at: BTreeMap<(usize, usize), GridPoint> = BTreeMap::new();
        let firsts: Vec<(GridPoint, GridPoint)> = self
            .edit
            .undo
            .stretches
            .iter()
            .filter_map(|s| match s {
                Stretch::Open(p) | Stretch::Closed(p) => Some((*p.first()?, *p.get(1)?)),
            })
            .collect();
        if firsts.len() != self.edit.undo.stretches.len() {
            return Ok(Err(Whole::Inconsistent));
        }
        let Some(places) = outline.find_edges(&firsts, FIND_PER_EDGE.saturating_mul(firsts.len() as u64 + 1), find) else {
            return Ok(Err(Whole::Crowded));
        };
        for (s, &at) in self.edit.undo.stretches.iter().zip(&places) {
            let (points, closed) = match s {
                Stretch::Open(p) => (p, false),
                Stretch::Closed(p) => (p, true),
            };
            let (Some(&a), Some(&b)) = (points.first(), points.get(1)) else { return Ok(Err(Whole::Inconsistent)) };
            let Some((ring, place)) = at else { return Ok(Err(Whole::Inconsistent)) };
            let r = match rings.get(&ring) {
                Some(&r) => r,
                None => {
                    let Some(r) = outline.ring_at(ring, find) else { return Ok(Err(Whole::Inconsistent)) };
                    rings.insert(ring, r);
                    r
                }
            };
            let len = r.len();
            // An open stretch's vertices but its last (the far end of the edge it ends on), which
            // come round to the first once when it starts and ends on one edge; a closed one's,
            // all of its ring.
            let count = if closed { points.len() } else { points.len() - 1 };
            if count > len + usize::from(!closed) || (closed && count != len) {
                return Ok(Err(Whole::Inconsistent));
            }
            let Some(run) = r.run(place, count.min(len), find) else { return Ok(Err(Whole::Inconsistent)) };
            let mut area = 0i128;
            for k in 0..count {
                let (Some(&at), Some(&next), Some((p, spans))) = (points.get(k), points.get((k + 1) % points.len()), run.get(k % len.max(1)).cloned()) else {
                    return Ok(Err(Whole::Inconsistent));
                };
                if p != at {
                    return Ok(Err(Whole::Inconsistent));
                }
                old.insert((at, next), OldEdge { ring, place: (place + k) % len, spans });
                if k + 1 < count || closed {
                    area += area_term(at, next);
                }
            }
            stretch_areas.push((ring, area));
            if !closed {
                let (Some(&z), Some(&w)) = (points.get(count - 1), points.get(count)) else { return Ok(Err(Whole::Inconsistent)) };
                starts.insert((a, b), (ring, place));
                ends.insert((z, w), (ring, (place + count - 1) % len));
                anchor_at.insert((ring, place), a);
                anchor_at.insert((ring, (place + count - 1) % len), z);
            }
            changed.insert(ring);
        }

        // 2. The new edges and their owners, by the whole-ring path's rule.
        let mut output: Vec<(GridPoint, GridPoint)> = Vec::new();
        for s in &self.edit.change.stretches {
            match s {
                Stretch::Open(p) => output.extend(p.windows(2).skip(1).take(p.len().saturating_sub(3)).filter_map(|w| Some((*w.first()?, *w.get(1)?)))),
                Stretch::Closed(p) => output.extend((0..p.len()).filter_map(|i| Some((*p.get(i)?, *p.get((i + 1) % p.len())?)))),
            }
        }
        let mut by_place: Vec<(&(GridPoint, GridPoint), &OldEdge)> = old.iter().collect();
        by_place.sort_by_key(|(_, e)| (e.ring, e.place));
        let sources: Vec<(GridPoint, GridPoint, &[OwnerSpan])> =
            by_place.iter().filter(|((a, b), _)| GridRect::new(*a, *b).intersects(&self.dirty)).map(|&(&(a, b), e)| (a, b, e.spans.as_slice())).collect();
        let old_edges: BTreeMap<(GridPoint, GridPoint), &[OwnerSpan]> = old.iter().map(|(&k, e)| (k, e.spans.as_slice())).collect();
        let owners = Owners::new((self.body, self.mode, self.owner), self.dirty, old_edges, sources, &output, (reads_cap(self.budget), None))?;
        let mut spans: BTreeMap<(GridPoint, GridPoint), Vec<OwnerSpan>> = BTreeMap::new();
        let mut touched: Option<GridRect> = None;
        let mut touch = |a: GridPoint, b: GridPoint| touched = Some(touched.map_or(GridRect::new(a, b), |r| r.including(a).including(b)));
        let mut owners_changed = false;
        for &(a, b) in &output {
            let (found, _, t) = owners.resolve(a, b)?;
            work.resolved += 1;
            if t {
                touch(a, b);
                owners_changed |= owners.is_old(a, b);
            }
            spans.insert((a, b), found);
        }
        work.reads = owners.reads();
        work.lines = owners.indexed();
        let came: BTreeSet<(GridPoint, GridPoint)> = output.iter().copied().collect();
        for &(a, b) in self.edit.change.removed.iter().filter(|e| !came.contains(e)) {
            touch(a, b);
        }
        let geometry_changed = !self.edit.change.is_identity(&self.edit.undo);
        if !geometry_changed && !owners_changed {
            return Ok(Ok(Applied { outline: outline.clone(), geometry_changed, owners_changed, dirty: Some(self.dirty), changed: None }));
        }

        // A ring whose every old stretch came back as it was, owners included (the restricted
        // boolean takes every edge that enters its window and gives back those the body did not
        // reach), did not change: it stays.
        let same_spans = |p: &[GridPoint], closed: bool| {
            let n = p.len();
            // An open stretch's own edges: all but the two it starts and ends on.
            let edges = if closed { n } else { n.saturating_sub(3) };
            (0..edges).all(|i| {
                let (a, b) = if closed { (p.get(i), p.get((i + 1) % n)) } else { (p.get(i + 1), p.get(i + 2)) };
                match (a, b) {
                    (Some(&a), Some(&b)) => spans.get(&(a, b)).zip(old.get(&(a, b))).is_some_and(|(now, was)| *now == was.spans),
                    _ => false,
                }
            })
        };
        // A ring wholly in the window that came back as it was stays only where nothing new can
        // have taken it into another polygon: an outer ring is its own polygon; a hole, when the
        // face just outside it is bounded by a ring of its own polygon that was there before.
        let mut kept_stretches: BTreeSet<usize> = BTreeSet::new();
        for (k, s) in self.edit.change.stretches.iter().enumerate() {
            if !self.edit.undo.stretches.contains(s) {
                continue;
            }
            let keep = match s {
                Stretch::Open(p) => same_spans(p, false),
                Stretch::Closed(p) if !same_spans(p, true) => false,
                Stretch::Closed(p) => {
                    let ring = p.first().zip(p.get(1)).and_then(|(&a, &b)| old.get(&(a, b))).map(|e| e.ring);
                    match ring.and_then(|h| outline.ring_at(h, find).map(|r| (h, r.is_outer()))) {
                        Some((_, true)) => true,
                        Some((h, false)) => match self.edit.faces.get(&k).copied() {
                            Some(Face::Edge(a, b)) if !old.contains_key(&(a, b)) => {
                                let polygon = outline.outer_of(h, find);
                                let around = outline.find_edge(a, b, find).map(|(x, _)| x);
                                let around_polygon = around.and_then(|x| outline.outer_of(x, find));
                                polygon.is_some() && polygon == around_polygon
                            }
                            _ => false,
                        },
                        None => false,
                    }
                }
            };
            if keep {
                kept_stretches.insert(k);
            }
        }
        let ring_of_old = |s: &Stretch| -> Option<usize> {
            let p = match s {
                Stretch::Open(p) | Stretch::Closed(p) => p,
            };
            old.get(&(*p.first()?, *p.get(1)?)).map(|e| e.ring)
        };
        let mut stays: BTreeSet<usize> = changed.clone();
        for s in &self.edit.undo.stretches {
            let back = self.edit.change.stretches.iter().position(|n| n == s).is_some_and(|k| kept_stretches.contains(&k));
            if !back && let Some(o) = ring_of_old(s) {
                stays.remove(&o);
            }
        }
        changed.retain(|o| !stays.contains(o));
        // A stretch that came back as it was is left out of the rings that changed too: their old
        // runs go on through it, so that only what changed meets the splice.
        let stretches: Vec<(usize, &Stretch)> = self.edit.change.stretches.iter().enumerate().filter(|(k, _)| !kept_stretches.contains(k)).collect();
        let mut stretch_area: BTreeMap<usize, i128> = BTreeMap::new();
        for (s, &(ring, area)) in self.edit.undo.stretches.iter().zip(&stretch_areas) {
            let back = self.edit.change.stretches.iter().position(|n| n == s).is_some_and(|k| kept_stretches.contains(&k));
            if !back {
                *stretch_area.entry(ring).or_default() += area;
            }
        }

        // 3. The new rings: new stretches joined by the old runs between them. A new piece's points
        // with the spans of the edges that leave them, the last one's to `next`.
        let mut ring_of_new: BTreeMap<(GridPoint, GridPoint), usize> = BTreeMap::new();
        let mut new_piece = |points: &[GridPoint], next: GridPoint, ring: usize| -> Option<Piece> {
            let mut s = Vec::new();
            for (i, &p) in points.iter().enumerate() {
                let q = points.get(i + 1).copied().unwrap_or(next);
                s.extend(spans.get(&(p, q))?.iter().copied());
                ring_of_new.insert((p, q), ring);
            }
            Some(Piece::New { points: points.to_vec(), spans: s })
        };
        let mut made: Vec<Made> = Vec::new();
        let opens: Vec<&Vec<GridPoint>> = stretches.iter().filter_map(|(_, s)| if let Stretch::Open(p) = s { Some(p) } else { None }).collect();
        // Each open stretch by the place of the edge it starts on, ring by ring.
        let mut by_start: BTreeMap<usize, BTreeMap<usize, usize>> = BTreeMap::new();
        for (k, p) in opens.iter().enumerate() {
            let (Some(&a), Some(&b)) = (p.first(), p.get(1)) else { return Ok(Err(Whole::Inconsistent)) };
            let Some(&(ring, place)) = starts.get(&(a, b)) else { return Ok(Err(Whole::Inconsistent)) };
            by_start.entry(ring).or_default().insert(place, k);
        }
        let lengths: BTreeMap<usize, usize> = rings.iter().map(|(&o, r)| (o, r.len())).collect();
        let mut used = vec![false; opens.len()];
        for first in 0..opens.len() {
            if used.get(first).copied().unwrap_or(true) {
                continue;
            }
            let index = made.len();
            let mut ring = Made { pieces: Vec::new(), from: BTreeSet::new(), closed: None, area: 0, outer: false, bounds: None, ends: Vec::new() };
            let mut k = first;
            loop {
                let (Some(p), Some(mark)) = (opens.get(k), used.get_mut(k)) else { return Ok(Err(Whole::Inconsistent)) };
                if std::mem::replace(mark, true) || ring.pieces.len() > 2 * opens.len() {
                    return Ok(Err(Whole::Inconsistent));
                }
                // The stretch's own vertices: all but the ends of the edges it starts and ends on.
                let m = p.len() - 1;
                let (Some(inner), Some(&z), Some(&w)) = (p.get(1..m - 1), p.get(m - 1), p.get(m)) else { return Ok(Err(Whole::Inconsistent)) };
                let Some(piece) = new_piece(inner, z, index) else { return Ok(Err(Whole::Inconsistent)) };
                ring.pieces.push(piece);
                let Some(&(o, from)) = ends.get(&(z, w)) else { return Ok(Err(Whole::Inconsistent)) };
                let (Some(&len), Some(list)) = (lengths.get(&o), by_start.get(&o)) else { return Ok(Err(Whole::Inconsistent)) };
                let Some((&to, &next)) = list.range(from..).next().or_else(|| list.iter().next()) else { return Ok(Err(Whole::Inconsistent)) };
                ring.pieces.push(Piece::Old { ring: o, from, len: (to + len - from) % len + 1 });
                ring.from.insert(o);
                k = next;
                if k == first {
                    break;
                }
            }
            made.push(ring);
        }
        for &(k, s) in &stretches {
            if let Stretch::Closed(p) = s {
                let Some(&first) = p.first() else { return Ok(Err(Whole::Inconsistent)) };
                let Some(piece) = new_piece(p, first, made.len()) else { return Ok(Err(Whole::Inconsistent)) };
                made.push(Made { pieces: vec![piece], from: BTreeSet::new(), closed: Some(k), area: 0, outer: false, bounds: None, ends: Vec::new() });
            }
        }
        // Their roles, by the sign of their areas, and their boxes. The old runs of a ring that all
        // went into one new ring are summed as the ring less its old stretches (no descent); those of
        // a ring cut among new rings, run by run.
        let mut gaps_of: BTreeMap<usize, BTreeSet<usize>> = BTreeMap::new();
        for (k, m) in made.iter().enumerate() {
            for piece in &m.pieces {
                if let Piece::Old { ring, .. } = piece {
                    gaps_of.entry(*ring).or_default().insert(k);
                }
            }
        }
        let whole_ring = |o: usize| gaps_of.get(&o).is_some_and(|ks| ks.len() == 1);
        for m in &mut made {
            let mut area = 0i128;
            let mut ends: Vec<(GridPoint, GridPoint)> = Vec::new();
            let grow = |b: Option<GridRect>, r: GridRect| Some(b.map_or(r, |b| b.union(r)));
            let mut bounds = None;
            let mut summed: BTreeSet<usize> = BTreeSet::new();
            for piece in &m.pieces {
                match piece {
                    Piece::New { points, .. } => {
                        area += points.windows(2).filter_map(|w| Some(area_term(*w.first()?, *w.get(1)?))).sum::<i128>();
                        let (Some(&f), Some(&l), Some(r)) = (points.first(), points.last(), GridRect::bounding(points.iter().copied())) else {
                            return Ok(Err(Whole::Inconsistent));
                        };
                        ends.push((f, l));
                        bounds = grow(bounds, r);
                    }
                    Piece::Old { ring, from, len } => {
                        let Some(r) = rings.get(ring) else { return Ok(Err(Whole::Inconsistent)) };
                        let n = r.len().max(1);
                        if whole_ring(*ring) {
                            if summed.insert(*ring) {
                                let sum = r.sum();
                                area += sum.area + area_term(sum.last, sum.first) - stretch_area.get(ring).copied().unwrap_or(0);
                                bounds = grow(bounds, sum.bounds.rect());
                            }
                            // Its ends: where the edge it starts on leaves, and where the next stretch starts.
                            let (Some(&f), Some(&l)) = (anchor_at.get(&(*ring, *from)), anchor_at.get(&(*ring, (from + len - 1) % n))) else {
                                return Ok(Err(Whole::Inconsistent));
                            };
                            ends.push((f, l));
                        } else {
                            let Some(sum) = r.run_sum(*from, *len, find) else { return Ok(Err(Whole::Inconsistent)) };
                            area += sum.area;
                            ends.push((sum.first, sum.last));
                            bounds = grow(bounds, sum.bounds.rect());
                        }
                    }
                }
            }
            for (i, &(_, last)) in ends.iter().enumerate() {
                let Some(&(first, _)) = ends.get((i + 1) % ends.len()) else { return Ok(Err(Whole::Inconsistent)) };
                area += area_term(last, first);
            }
            m.area = area;
            m.outer = area > 0;
            m.bounds = bounds;
            m.ends = ends;
        }

        // 4. Polygons. Each old polygon (by its outer ring) the edit reached, and the new outer rings
        // its land went to: those made of runs of its outer ring or of its holes.
        let mut polygon: BTreeMap<usize, usize> = BTreeMap::new();
        let mut outer_now: BTreeMap<usize, bool> = BTreeMap::new();
        for &o in changed.iter().chain(made.iter().flat_map(|m| m.from.iter())) {
            let Some(is) = rings.get(&o).map(RingAt::is_outer) else { return Ok(Err(Whole::Inconsistent)) };
            outer_now.insert(o, is);
            let p = if is { Some(o) } else { outline.outer_of(o, find) };
            let Some(p) = p else { return Ok(Err(Whole::Inconsistent)) };
            polygon.insert(o, p);
        }
        let is_outer = |o: usize| outer_now.get(&o).copied().unwrap_or(false);
        let mut parts: BTreeMap<usize, BTreeSet<usize>> = BTreeMap::new();
        for (k, m) in made.iter().enumerate().filter(|(_, m)| m.outer) {
            for o in &m.from {
                if let Some(&p) = polygon.get(o) {
                    parts.entry(p).or_default().insert(k);
                }
            }
        }
        for &o in changed.iter().filter(|&&o| is_outer(o)) {
            parts.entry(o).or_default();
        }
        // Each such polygon's main part: itself when its outer ring did not change; else of the new
        // outer rings made of its outer ring's runs, the one with the largest box.
        let area_of = |m: &Made| m.bounds.map_or(0i128, |b| i128::from(b.max().x - b.min().x) * i128::from(b.max().y - b.min().y));
        let mut main: BTreeMap<usize, Option<usize>> = BTreeMap::new();
        for (&p, ks) in &parts {
            let pick = if changed.contains(&p) {
                ks.iter()
                    .copied()
                    .filter(|&k| made.get(k).is_some_and(|m| m.from.contains(&p)))
                    .max_by_key(|&k| (made.get(k).map_or(0, area_of), std::cmp::Reverse(k)))
            } else {
                None
            };
            main.insert(p, pick);
        }
        // The old outer ring each new outer ring replaces: of the polygons it is the main part of,
        // the one with the most holes; the others go into it.
        let mut holes: BTreeMap<usize, std::ops::Range<usize>> = BTreeMap::new();
        for &p in parts.keys() {
            holes.insert(p, outline.holes_of(p, find));
        }
        let mut replaces: BTreeMap<usize, usize> = BTreeMap::new();
        let mut fate: BTreeMap<usize, Fate> = BTreeMap::new();
        for (&p, &k) in main.iter() {
            match k {
                Some(k) => {
                    let best = replaces.get(&k).copied();
                    let more = |q: usize| (holes.get(&q).map_or(0, |r| r.len()), std::cmp::Reverse(q));
                    if best.is_none_or(|b| more(p) > more(b)) {
                        if let Some(b) = best {
                            fate.insert(b, Fate::Into(k));
                        }
                        replaces.insert(k, p);
                        fate.insert(p, Fate::Stays);
                    } else {
                        fate.insert(p, Fate::Into(k));
                    }
                }
                None if changed.contains(&p) => {
                    fate.insert(p, Fate::Lost);
                }
                None => {
                    fate.insert(p, Fate::Stays);
                }
            }
        }
        // Whether `p` lies inside new ring `m`, by the crossings of a ray (its runs read only near the
        // ray); `None` when `p` is on the ring.
        let inside = |m: &Made, p: GridPoint, find: &mut FindWork| -> Option<bool> {
            if m.bounds.is_none_or(|b| !b.contains(p)) {
                return Some(false);
            }
            let mut count = 0i64;
            for piece in &m.pieces {
                match piece {
                    Piece::New { points, .. } => {
                        if points.contains(&p) {
                            return None;
                        }
                        for w in points.windows(2) {
                            count += ray_crossing(*w.first()?, *w.get(1)?, p)?;
                        }
                    }
                    Piece::Old { ring, from, len } => count += rings.get(ring)?.crossings(*from, *len, p, find)?,
                }
            }
            for (i, &(_, last)) in m.ends.iter().enumerate() {
                let &(first, _) = m.ends.get((i + 1) % m.ends.len())?;
                count += ray_crossing(last, first, p)?;
            }
            Some(count % 2 == 1)
        };
        // The part of polygon `p` that holds the point `at`: one of its other parts if one holds it,
        // else its main part (`Some(None)`: the polygon's own outer ring, kept or replaced).
        let part_holding = |p: usize, at: GridPoint, find: &mut FindWork| -> Result<Option<usize>, Whole> {
            let others: Vec<usize> = parts.get(&p).map(|ks| ks.iter().copied().filter(|&k| main.get(&p) != Some(&Some(k))).collect()).unwrap_or_default();
            let mut found = None;
            for k in others {
                let m = made.get(k).ok_or(Whole::Inconsistent)?;
                if inside(m, at, find).ok_or(Whole::Unhomed)? {
                    if found.is_some() {
                        return Err(Whole::Inconsistent);
                    }
                    found = Some(k);
                }
            }
            Ok(found)
        };
        // Where a hole of old polygon `p` lying at `at` belongs now.
        let home_in = |p: usize, at: GridPoint, find: &mut FindWork| -> Result<RingRef, Whole> {
            if let Some(k) = part_holding(p, at, find)? {
                return Ok(RingRef::New(k));
            }
            match fate.get(&p).copied().unwrap_or(Fate::Stays) {
                Fate::Stays => Ok(RingRef::Old(p)),
                Fate::Into(k) => Ok(RingRef::New(k)),
                Fate::Lost => Err(Whole::Unhomed),
            }
        };
        // The old holes that stay as they are but now lie in another part: found by the boxes of the
        // other parts, then by a ray; and every hole that stays of a polygon gone into another.
        let mut moved: BTreeMap<usize, RingRef> = BTreeMap::new();
        for (&p, ks) in &parts {
            let others: Vec<usize> = ks.iter().copied().filter(|&k| main.get(&p) != Some(&Some(k))).collect();
            let mut near: BTreeSet<usize> = BTreeSet::new();
            for &k in &others {
                if let Some(b) = made.get(k).and_then(|m| m.bounds) {
                    let range = holes.get(&p).cloned().unwrap_or(0..0);
                    near.extend(outline.holes_meeting(range, b, find).into_iter().filter(|h| !changed.contains(h)));
                }
            }
            for h in near {
                let Some(at) = outline.ring_at(h, find).and_then(|r| r.vertex(0, find)) else { return Ok(Err(Whole::Inconsistent)) };
                match part_holding(p, at, find) {
                    Ok(Some(k)) => {
                        moved.insert(h, RingRef::New(k));
                    }
                    Ok(None) => {}
                    Err(why) => return Ok(Err(why)),
                }
            }
            match fate.get(&p).copied().unwrap_or(Fate::Stays) {
                Fate::Into(k) => {
                    for h in holes.get(&p).cloned().unwrap_or(0..0).filter(|h| !changed.contains(h)) {
                        moved.entry(h).or_insert(RingRef::New(k));
                    }
                }
                Fate::Lost if holes.get(&p).cloned().unwrap_or(0..0).any(|h| !changed.contains(&h) && !moved.contains_key(&h)) => {
                    return Ok(Err(Whole::Unhomed));
                }
                _ => {}
            }
        }
        // The homes of the new holes. One made of runs of old holes stays in their polygon (in the
        // part that holds it); one made only of runs of outer rings belongs to the new outer ring
        // around it made of the same rings; one wholly in the window, to the polygon whose boundary
        // bounds the face just outside it, which can name another new hole (whose own home comes
        // first, at most as many rounds as holes).
        let first_point = |m: &Made, find: &mut FindWork| -> Option<GridPoint> {
            match m.pieces.first()? {
                Piece::New { points, .. } => points.first().copied(),
                Piece::Old { ring, from, .. } => rings.get(ring)?.vertex(*from, find),
            }
        };
        let mut homes: BTreeMap<usize, RingRef> = BTreeMap::new();
        let mut waiting: Vec<(usize, usize)> = Vec::new();
        for (k, m) in made.iter().enumerate().filter(|(_, m)| !m.outer) {
            let Some(at) = first_point(m, find) else { return Ok(Err(Whole::Inconsistent)) };
            if let Some(c) = m.closed {
                let Some(Face::Edge(a, b)) = self.edit.faces.get(&c).copied() else { return Ok(Err(Whole::Unhomed)) };
                if let Some(&r) = ring_of_new.get(&(a, b)) {
                    match made.get(r) {
                        Some(x) if x.outer => {
                            homes.insert(k, RingRef::New(r));
                        }
                        Some(_) => waiting.push((k, r)),
                        None => return Ok(Err(Whole::Inconsistent)),
                    }
                    continue;
                }
                let Some((o, place)) = outline.find_edge(a, b, find) else { return Ok(Err(Whole::Inconsistent)) };
                if changed.contains(&o) {
                    // In an old run of a new ring.
                    let n = lengths.get(&o).copied().unwrap_or(1).max(1);
                    let holder = made.iter().position(|x| {
                        x.pieces.iter().any(|piece| matches!(piece, Piece::Old { ring, from, len } if *ring == o && (place + n - from) % n < *len))
                    });
                    match holder.and_then(|r| made.get(r).map(|x| (r, x.outer))) {
                        Some((r, true)) => {
                            homes.insert(k, RingRef::New(r));
                        }
                        Some((r, false)) => waiting.push((k, r)),
                        None => return Ok(Err(Whole::Inconsistent)),
                    }
                    continue;
                }
                let Some(o_outer) = outline.ring_at(o, find).map(|r| r.is_outer()) else { return Ok(Err(Whole::Inconsistent)) };
                let home = if o_outer {
                    // An outer ring that did not change: it is its own polygon's main part.
                    Ok(RingRef::Old(o))
                } else if let Some(&to) = moved.get(&o) {
                    Ok(to)
                } else {
                    let Some(p) = outline.outer_of(o, find) else { return Ok(Err(Whole::Inconsistent)) };
                    match fate.get(&p).copied().unwrap_or(Fate::Stays) {
                        Fate::Stays => Ok(RingRef::Old(p)),
                        Fate::Into(r) => Ok(RingRef::New(r)),
                        Fate::Lost => Err(Whole::Unhomed),
                    }
                };
                match home {
                    Ok(h) => {
                        homes.insert(k, h);
                    }
                    Err(why) => return Ok(Err(why)),
                }
                continue;
            }
            let hole_runs: BTreeSet<usize> = m.from.iter().filter(|&&o| !is_outer(o)).filter_map(|o| polygon.get(o).copied()).collect();
            if let (Some(&p), 1) = (hole_runs.first(), hole_runs.len()) {
                match home_in(p, at, find) {
                    Ok(h) => {
                        homes.insert(k, h);
                    }
                    Err(why) => return Ok(Err(why)),
                }
            } else if hole_runs.is_empty() {
                let around: Vec<usize> = made.iter().enumerate().filter(|(_, x)| x.outer && !x.from.is_disjoint(&m.from)).map(|(r, _)| r).collect();
                let holder = if let [r] = around.as_slice() {
                    Some(*r)
                } else {
                    let mut found = None;
                    for &r in &around {
                        match made.get(r).and_then(|x| inside(x, at, find)) {
                            Some(true) if found.is_none() => found = Some(r),
                            Some(false) => {}
                            _ => return Ok(Err(Whole::Unhomed)),
                        }
                    }
                    found
                };
                let Some(r) = holder else { return Ok(Err(Whole::Unhomed)) };
                homes.insert(k, RingRef::New(r));
            } else {
                return Ok(Err(Whole::Unhomed));
            }
        }
        for _ in 0..=waiting.len() {
            waiting.retain(|&(k, r)| match homes.get(&r).copied() {
                Some(home) => {
                    homes.insert(k, home);
                    false
                }
                None => true,
            });
        }
        if !waiting.is_empty() {
            return Ok(Err(Whole::Unhomed));
        }

        // 5. The edit, and the splice.
        let replaced: BTreeSet<usize> = replaces.values().copied().collect();
        let mut edit = OutlineEdit::default();
        for (k, m) in made.into_iter().enumerate() {
            let home = if m.outer {
                Home::Outer
            } else {
                match homes.get(&k) {
                    Some(&h) => Home::HoleOf(h),
                    None => return Ok(Err(Whole::Unhomed)),
                }
            };
            edit.rings.push(RingEdit { replaces: replaces.get(&k).copied(), home, pieces: m.pieces });
        }
        edit.removed = changed.iter().copied().filter(|o| !replaced.contains(o)).collect();
        edit.moved = moved.into_iter().map(|(h, to)| (h, Home::HoleOf(to))).collect();
        // Under a cap, the splice gets what is left beside what the step holds now (see the
        // [module](self) docs): the index's growth, the change, and the maps that placed it and
        // gave it its owners, per vertex of the change and per span they copy (the old edges' and
        // the new edges' own, and the new pieces').
        let cap = self.budget.boolean.max_bytes;
        let held = if cap == u64::MAX {
            0
        } else {
            let vertices = self
                .edit
                .change
                .stretches
                .iter()
                .chain(&self.edit.undo.stretches)
                .map(|s| match s {
                    Stretch::Open(p) | Stretch::Closed(p) => p.len() as u64,
                })
                .fold(0u64, u64::saturating_add);
            let copied = old.values().map(|e| e.spans.len()).chain(spans.values().map(Vec::len)).fold(0usize, usize::saturating_add);
            vertices
                .saturating_mul(WHOLE_STEP_PER_VERTEX)
                .saturating_add((copied as u64).saturating_mul(2 * size_of::<OwnerSpan>() as u64))
                .saturating_add(self.grown)
        };
        if held > cap {
            self.refused.set(Some(BrushError::Geom(GeomError::TooMuchMemory { needed: held, cap })));
            return Ok(Err(Whole::Refused));
        }
        let (next, splice) = match outline.splice_within(&edit, cap - held) {
            Ok(done) => done,
            Err(BrushModelError::Geom(e @ GeomError::TooMuchMemory { .. })) => {
                self.refused.set(Some(needing_more(e.into(), held, cap)));
                return Ok(Err(Whole::Refused));
            }
            Err(_) => return Ok(Err(Whole::Inconsistent)),
        };
        work.splice = splice;
        Ok(Ok(Applied { outline: next, geometry_changed, owners_changed: true, dirty: Some(self.dirty), changed: touched }))
    }
}
