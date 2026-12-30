//! A region's cell index: its rings as linked vertices, and what finds the edges near a few cells
//! and the winding at a cell corner without reading the rest, so that the part of a region inside
//! a few cells can be found, changed and put back (plan P1b-O1; CONCEPT §2.11).
//!
//! **Vertices.** Every vertex has a slot with its point and its neighbours along its ring; an
//! edge is named by the slot of its first vertex. Replacing a run of a ring relinks the slots at
//! the run's ends, so the slots of every other edge keep their names, and with them the index.
//! Each vertex is also kept in the cells whose closed squares hold it (two or four for a vertex on
//! their sides), in a trie over the cells' rows and columns, so the vertices in a square of cells
//! are one range of the trie per row.
//!
//! **Blocks of grid lines.** The cells' sides lie on grid lines, `x = k · side` and
//! `y = k · side`. An edge **crosses** the vertical line `x = k · side` when one end is at or left
//! of it and the other right of it (it crosses the line moved by an infinitesimal ε towards `+x`);
//! the same for horizontal lines. The lines an edge crosses are consecutive, and are cut into
//! canonical blocks of `2^j` lines starting at a multiple of `2^j`, at most two of each size `j`
//! (as a segment tree cuts an interval), so an edge is in at most `2 · log2(lines + 1) + 2`
//! blocks of each axis however long it is, and in none when it crosses no line. Every edge in a
//! block crosses every line of it, and no two edges of a well-formed region cross, so the edges in
//! a block have one order along all of its lines (below to above for vertical lines, left to right
//! for horizontal ones). Each block keeps them in that order with counts and sums: in a trie over
//! the cell (along the block's first line) where each crosses that line, whose nodes carry their
//! subtree's count, sum and first and last edge, and, among the edges that cross it in one cell,
//! in an AVL tree (`crate::sums`). The blocks of an axis are the nodes of a trie over the lines
//! (a segment tree, made only where blocks are): the blocks that hold a line are the blocks on that
//! line's path, so a lookup meets only blocks whose edges cross the line it reads, and none of the
//! sizes used elsewhere. **Edges far along the line cost one descent together, not one each, and
//! edges that cross other lines cost nothing.**
//!
//! **Depth.** The tries are as deep as the bits of a position (`index/radix.rs`: 32 for cells of one
//! quantum, 16 for cells of 64 map units), fixed by the cell size, and a walk down one is charged
//! that depth whatever it finds below, so its cost does not depend on what the index holds
//! elsewhere. The AVL trees hold the edges of one block that cross its first line in one cell, and
//! are charged the nodes they read.
//!
//! **Corner windings.** The winding number of the region at `p⁺`, a grid point moved by an
//! infinitesimal `(ε, ε²)` (which lies on no edge), is the signed count of the edges that cross the
//! vertical line through `p` above `p⁺` ([`CellIndex::corner_winding`]): in each block of that line
//! the edges above `p⁺` are a run at the end of the block's order, whose signed count is its sum.
//! One walk down the line's trie, one descent in each block on it, and no walk along any edge. A
//! corner beyond every vertex the index has held is not land, and is answered so before any edge
//! is tested (its coordinates could overflow the tests' arithmetic). A window with no
//! edge near it is land or not by this alone. Land is on the same side of every edge of a
//! canonical region (the side where `(b − a) × (w − a) < 0` for a point `w`, [`crate::ring`]).
//!
//! **The edges near a square of cells** (`CellIndex::edges_in`): an edge that has a point inside
//! the square either has an end in the closed square or leaves it across one of its sides, so it
//! crosses the grid line of that side within the side's span. The vertices in the closed square
//! (one range per row of cells) and the edges that cross the four sides' lines within a quantum of
//! the sides (one walk per line, one descent per block on it, then the edges reported) give every
//! such edge, and only edges that touch the square or pass within a quantum of it.
//!
//! **Rings that touch.** Where the region's boundary passes a point more than once, the index
//! pairs the edges there by a rule that looks only at that point (`crate::pairing`: the two edges of
//! each wedge of land follow each other), at build for the whole region and after an edit for the
//! new vertices. The whole-ring [`crate::boolean()`] pairs by the same rule, so the region the index
//! gives back is the one it was built from (a well-formed result of a boolean), rings included.
//!
//! **What costs the region's size.** [`CellIndex::build`], [`CellIndex::rings`] and
//! [`CellIndex::region`] read everything. The last two exist to compare the result with the
//! whole-ring [`crate::boolean()`]; a caller that works by cells does not need them.
//! [`Work`] counts what the other operations read and write: `lookups` and `maintenance` count
//! operations (a walk, a descent, an insertion or a removal, and what they report), and `depth`
//! counts their steps down the tries and trees, as charged above.

use std::cmp::Ordering;
use std::collections::BTreeMap;

use fantasymapcraft_base::{Limits, Quanta};

use crate::error::RestrictedRefusal;
use crate::{CellId, CellRange, CellSize, GeomError, GridPoint, MultiPolygon, Ring, Winding};
use grow::Grow;

/// Most cells one lookup, and so one restricted boolean's window with its ring of reading, covers.
pub const MAX_WINDOW_CELLS: u64 = 1 << 18;

mod carry;
mod face;
pub(crate) mod grow;
mod pair;
mod radix;
mod trace;

pub use carry::Stretch;
pub use face::Face;
pub use trace::Change;

use radix::{Cells, Lines, Places, bits_for, key};

/// No slot.
const NONE: u32 = u32::MAX;

/// What the index and the restricted boolean visited, in segments (or cells): the deterministic
/// measure of §5 "Locality of work". Each counter only grows and saturates; [`Work::since`] gives
/// one operation's share. The boolean engine and the pair-counting sweep of the budget are not
/// instrumented: `engine_given` and `engine_returned` are the sizes of what the engine was given
/// and gave back, not its visits.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Work {
    /// Lookups (a row of cells' vertices, a corner, a line's blocks, a descent in a block), and
    /// the vertices and edges they report.
    pub lookups: u64,
    /// Edges tested against the frame, crossings ordered, closing paths pulled taut and led round
    /// edges, closing edges searched for their reverse and checked against edges.
    pub clipping: u64,
    /// Vertices read by the checks before the engine (the edit's, and three passes over what the
    /// engine is given).
    pub budget: u64,
    /// Vertices given to the boolean engine: a size, not counted in [`Work::total`].
    pub engine_given: u64,
    /// Vertices the boolean engine returned: a size, not counted in [`Work::total`].
    pub engine_returned: u64,
    /// Contour vertices tested against the closing edges, vertices unlinked, linked, paired
    /// (with the searches of the pairing) or cleaned away, and runs joined.
    pub splicing: u64,
    /// Insertions and removals of an edge's vertex and of its parts in blocks of grid lines.
    pub maintenance: u64,
    /// Steps down the index's tries and trees in those lookups, insertions and removals (the
    /// "index depth" of plan P1b §5): each trie walk is charged the trie's depth, fixed by the
    /// cell size, and each tree the nodes it read.
    pub depth: u64,
    /// Vertices added to the region (also counted in `splicing`).
    pub emitted: u64,
}

impl Work {
    /// Every visit made outside the engine: lookups, clipping, the checks before the engine,
    /// splicing, index maintenance, and the index's depth.
    pub fn total(&self) -> u64 {
        [self.lookups, self.clipping, self.budget, self.splicing, self.maintenance, self.depth].into_iter().fold(0, u64::saturating_add)
    }

    /// The work done after `earlier` was read.
    pub fn since(&self, earlier: &Work) -> Work {
        Work {
            lookups: self.lookups.saturating_sub(earlier.lookups),
            clipping: self.clipping.saturating_sub(earlier.clipping),
            budget: self.budget.saturating_sub(earlier.budget),
            engine_given: self.engine_given.saturating_sub(earlier.engine_given),
            engine_returned: self.engine_returned.saturating_sub(earlier.engine_returned),
            splicing: self.splicing.saturating_sub(earlier.splicing),
            maintenance: self.maintenance.saturating_sub(earlier.maintenance),
            depth: self.depth.saturating_sub(earlier.depth),
            emitted: self.emitted.saturating_sub(earlier.emitted),
        }
    }
}

/// `a × b` as a count of visits, in `u64` whatever the target's `usize`, saturating.
pub(crate) fn visits(a: usize, b: usize) -> u64 {
    count(a).saturating_mul(count(b))
}

/// A length as a count of visits.
pub(crate) fn count(n: usize) -> u64 {
    u64::try_from(n).unwrap_or(u64::MAX)
}

/// The bytes of `count` things of `each` bytes, saturating.
pub(crate) fn bytes(count: usize, each: usize) -> u64 {
    visits(count, each)
}

/// Adds visits to a counter, saturating.
pub(crate) fn add(counter: &mut u64, visits: u64) {
    *counter = counter.saturating_add(visits);
}

/// The cell index of a region (see the [module](self) documentation).
#[derive(Debug)]
pub struct CellIndex {
    size: CellSize,
    points: Vec<GridPoint>,
    next: Vec<u32>,
    prev: Vec<u32>,
    listed: Vec<bool>,
    free: Vec<u32>,
    live: usize,
    /// The bits of a position (line, row, column, place along a line) in the tries.
    bits: u32,
    /// Each listed vertex, with its slot, in the cells whose closed squares hold it.
    vertices: Cells<(GridPoint, u32)>,
    /// The blocks of each axis by their lines.
    lines: [Lines; 2],
    /// The blocks: the parts of the edges across them, in their order along the lines.
    blocks: Vec<Option<BlockSet>>,
    free_blocks: Vec<u32>,
    /// What the blocks' sets hold on the heap, kept as they change ([`CellIndex::heap_bytes`]).
    block_bytes: u64,
    /// The largest coordinate magnitude of any vertex ever held.
    extent: i64,
    pub(crate) work: Work,
    /// What the operation under way changed, slot by slot, when one is traced ([`trace`]).
    trace: Option<Box<trace::Trace>>,
    /// The most bytes the index may hold on the heap ([`CellIndex::set_cap`]; `None`: no cap).
    cap: Option<u64>,
    /// What the operation under way may still allocate ([`grow`]).
    grow: Grow,
    /// The refusal that left the index part way through an operation, if one did: it can no
    /// longer be used ([`CellIndex::is_spoiled`]).
    spoiled: Option<GeomError>,
}

impl Clone for CellIndex {
    /// A copy, its heap counted again: a cloned buffer's capacity need not be the original's.
    fn clone(&self) -> Self {
        let blocks = self.blocks.clone();
        let block_bytes = blocks.iter().flatten().map(|b| b.set.heap_bytes()).fold(0, u64::saturating_add);
        Self {
            size: self.size,
            points: self.points.clone(),
            next: self.next.clone(),
            prev: self.prev.clone(),
            listed: self.listed.clone(),
            free: self.free.clone(),
            live: self.live,
            bits: self.bits,
            vertices: self.vertices.clone(),
            lines: self.lines.clone(),
            blocks,
            free_blocks: self.free_blocks.clone(),
            block_bytes,
            extent: self.extent,
            work: self.work,
            trace: None,
            cap: self.cap,
            grow: Grow::unlimited(),
            spoiled: self.spoiled,
        }
    }
}

/// A block of grid lines: its axis (0 for vertical lines `x = k · side`, 1 for horizontal ones),
/// its size `j` (it holds `2^j` lines) and its place `m` (the lines `k` with `k >> j == m`), and
/// the parts of the edges across it by where they cross its first line, then in order.
#[derive(Clone, Debug)]
struct BlockSet {
    axis: u8,
    j: u32,
    m: i64,
    set: Places<Piece>,
}

/// The axes of grid lines.
const VERTICAL: u8 = 0;
const HORIZONTAL: u8 = 1;

/// A point as `(u, v)`: `u` across the lines of `axis`, `v` along them.
fn uv(p: GridPoint, axis: u8) -> (i128, i128) {
    if axis == VERTICAL { (i128::from(p.x), i128::from(p.y)) } else { (i128::from(p.y), i128::from(p.x)) }
}

/// An edge's part across a block of grid lines. Pieces of one block are ordered by where they
/// cross the block's first line (moved by ε across the lines), then by slope, then by their ends
/// and slot; for edges that do not cross each other, that is their order along every line of the
/// block. The order is a total order whatever the edges, so a region that is not well formed can
/// make a lookup wrong but never breaks the set.
#[derive(Clone, Copy, Debug)]
struct Piece {
    /// The block's first line, `u` in quanta.
    line: i128,
    /// The edge's ends, as `(u, v)`.
    a: (i128, i128),
    b: (i128, i128),
    /// The edge's ends as points, and its slot.
    ends: (GridPoint, GridPoint),
    slot: u32,
}

impl Piece {
    fn new(axis: u8, line: i128, ends: (GridPoint, GridPoint), slot: u32) -> Self {
        Self { line, a: uv(ends.0, axis), b: uv(ends.1, axis), ends, slot }
    }

    fn du(&self) -> i128 {
        self.b.0 - self.a.0
    }

    fn dv(&self) -> i128 {
        self.b.1 - self.a.1
    }

    /// `v` where the edge crosses the block's first line, as a fraction over `|du|`.
    fn at_line(&self) -> (i128, i128) {
        let (du, dv) = (self.du(), self.dv());
        ((self.a.1 * du + (self.line - self.a.0) * dv) * du.signum(), du.abs())
    }

    /// Whether the edge crosses the line `u` (moved by ε) beyond `v` (moved by ε²): the edge's
    /// `v` there, less `v`, is positive, or is zero and the edge climbs.
    fn beyond(&self, u: i128, v: i128) -> bool {
        let (du, dv) = (self.du(), self.dv());
        let over = ((self.a.1 - v) * du + (u - self.a.0) * dv) * du.signum();
        over > 0 || (over == 0 && dv * du > 0)
    }

    /// The place of the piece along the block's first line: the cell (along the line) where the
    /// edge crosses it. Pieces in a lower place come first in the order.
    fn place(&self, log2: u32) -> i128 {
        let (num, den) = self.at_line();
        num.div_euclid(den) >> log2
    }

    /// The signed count the edge adds to a winding where it crosses a vertical line beyond a
    /// point: `−1` for an edge towards `+x`, `+1` for one towards `−x`.
    fn sign(&self) -> i32 {
        if self.du() > 0 { -1 } else { 1 }
    }
}

impl Ord for Piece {
    fn cmp(&self, other: &Self) -> Ordering {
        let ((n1, d1), (n2, d2)) = (self.at_line(), other.at_line());
        let slope = |p: &Piece, q: &Piece| p.dv() * p.du().signum() * q.du().abs();
        self.line
            .cmp(&other.line)
            .then_with(|| (n1 * d2).cmp(&(n2 * d1)))
            .then_with(|| slope(self, other).cmp(&slope(other, self)))
            .then_with(|| self.ends.cmp(&other.ends))
            .then_with(|| self.slot.cmp(&other.slot))
    }
}

impl PartialOrd for Piece {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl PartialEq for Piece {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other) == Ordering::Equal
    }
}

impl Eq for Piece {}

/// A run of new vertices between two slots that stay.
pub(crate) struct Run {
    pub start: u32,
    pub end: u32,
    pub inner: Vec<GridPoint>,
}

/// A change to the index: the edges to remove, the runs that replace them, and new rings.
pub(crate) struct Patch {
    pub removed: Vec<u32>,
    pub runs: Vec<Run>,
    pub rings: Vec<Vec<GridPoint>>,
    /// The window's square: new vertices lie in it, and only there are edges paired again.
    pub inside: crate::GridRect,
}

fn wide(p: GridPoint) -> (i128, i128) {
    (i128::from(p.x), i128::from(p.y))
}

/// `(b − a) × (c − a)`, exact.
pub(crate) fn orient(a: GridPoint, b: GridPoint, c: GridPoint) -> i128 {
    let ((ax, ay), (bx, by), (cx, cy)) = (wide(a), wide(b), wide(c));
    (bx - ax) * (cy - ay) - (by - ay) * (cx - ax)
}

pub(crate) fn ceil_div(n: i128, d: i128) -> i128 {
    -(-n).div_euclid(d)
}

pub(crate) fn cell(x: i128, y: i128) -> CellId {
    let clamp = |v: i128| i64::try_from(v).unwrap_or(if v < 0 { i64::MIN } else { i64::MAX });
    CellId { x: clamp(x), y: clamp(y) }
}

/// The sign of the edge `a → b` where it crosses the ray from `(px, y)⁺` towards `+x`, or 0 when
/// it does not. An edge through `(px, y)` itself passes on the ray's near side and does not count.
pub(crate) fn ray_crossing(a: GridPoint, b: GridPoint, px: i128, y: i128) -> i32 {
    let ((ax, ay), (bx, by)) = (wide(a), wide(b));
    if (ay <= y) == (by <= y) {
        return 0;
    }
    let dy = by - ay;
    let ahead = ((ax - px) * dy + (y - ay) * (bx - ax)) * dy.signum() > 0;
    if !ahead {
        0
    } else if dy > 0 {
        1
    } else {
        -1
    }
}

impl CellIndex {
    /// The index of `region` over cells of `size`. `region` is well formed, as [`crate::boolean()`]
    /// and [`MultiPolygon::from_loops`] return it: land on one side of every edge, no edges that
    /// cross. Refused when a vertex is outside `limits`, or past 2³⁰ vertices.
    pub fn build(region: &MultiPolygon, size: CellSize, limits: &Limits) -> Result<Self, GeomError> {
        Self::build_telling(region, size, limits).map(|(index, _)| index)
    }

    /// [`CellIndex::build`], and whether `region` was already as the pairing rule
    /// ([`crate::pairing`]) leaves it: `false` when the build changed which edge follows which
    /// somewhere (rings that touch where the rule joins them, as `boolean` would return them
    /// joined), so the index's rings are not `region`'s there.
    pub fn build_telling(region: &MultiPolygon, size: CellSize, limits: &Limits) -> Result<(Self, bool), GeomError> {
        Self::build_capped(region, size, limits, None)
    }

    /// [`CellIndex::build_telling`] holding at most `cap` bytes on the heap ([`CellIndex::set_cap`],
    /// which the index keeps): every growth of its arenas is checked against the cap before it is
    /// reserved, and the first that would pass it refuses the build with
    /// [`GeomError::TooMuchMemory`], with nothing allocated past the cap. With `None`, the build is
    /// [`CellIndex::build_telling`]'s.
    pub fn build_capped(region: &MultiPolygon, size: CellSize, limits: &Limits, cap: Option<u64>) -> Result<(Self, bool), GeomError> {
        let bits = bits_for(size.log2());
        let mut grow = Grow::new(cap, 0);
        let refused = |grow: &Grow| GeomError::TooMuchMemory { needed: grow.held().saturating_add(1), cap: cap.unwrap_or(u64::MAX) };
        let vertices = Cells::new(bits, &mut grow).ok_or_else(|| refused(&grow))?;
        let lines = [Lines::new(bits, &mut grow), Lines::new(bits, &mut grow)];
        let [Some(across), Some(along)] = lines else { return Err(refused(&grow)) };
        let mut index = Self {
            size,
            points: Vec::new(),
            next: Vec::new(),
            prev: Vec::new(),
            listed: Vec::new(),
            free: Vec::new(),
            live: 0,
            bits,
            vertices,
            lines: [across, along],
            blocks: Vec::new(),
            free_blocks: Vec::new(),
            block_bytes: 0,
            extent: 0,
            work: Work::default(),
            trace: None,
            cap,
            grow,
            spoiled: None,
        };
        let total: usize = region.rings().map(|r| r.points().len()).sum();
        if total >= NONE as usize / 2 {
            return Err(GeomError::TooManyVertices { cap: NONE as usize / 2 });
        }
        for ring in region.rings() {
            for p in ring.points() {
                p.check(limits)?;
            }
            let slots = index.add_ring(ring.points());
            index.grow.give(slots);
            index.grown()?;
        }
        for slot in 0..index.points.len() {
            index.list(u32::try_from(slot).unwrap_or(NONE));
            index.grown()?;
        }
        let relinked = index.pair_everywhere();
        index.grown()?;
        index.work = Work::default();
        Ok((index, !relinked))
    }

    /// The most bytes the index may hold on the heap from its next operation on ([`grow`]): an
    /// operation whose growth would pass it is refused with [`GeomError::TooMuchMemory`] before it
    /// allocates past it, and leaves the index part way through ([`CellIndex::is_spoiled`]).
    /// `None` (the default): no cap, and nothing is counted.
    pub fn set_cap(&mut self, cap: Option<u64>) {
        self.cap = cap;
    }

    /// Its cap ([`CellIndex::set_cap`]).
    pub fn cap(&self) -> Option<u64> {
        self.cap
    }

    /// Whether an operation was refused part way for its cap ([`CellIndex::set_cap`]): the index
    /// no longer describes a region, every later edit is refused, and its holder drops it.
    pub fn is_spoiled(&self) -> bool {
        self.spoiled.is_some()
    }

    /// Starts an operation that may grow the index: its allowance under the cap. Refused when the
    /// index is spoiled.
    pub(crate) fn begin(&mut self) -> Result<(), GeomError> {
        if let Some(e) = self.spoiled {
            return Err(e);
        }
        self.grow = Grow::new(self.cap, self.heap_bytes());
        Ok(())
    }

    /// `Ok` while the operation under way has grown within its cap; else the refusal, and the
    /// index is spoiled.
    pub(crate) fn grown(&mut self) -> Result<(), GeomError> {
        if !self.grow.refused {
            return Ok(());
        }
        let e = GeomError::TooMuchMemory { needed: self.grow.held().saturating_add(1), cap: self.cap.unwrap_or(u64::MAX) };
        let e = self.grow.refusal.unwrap_or(e);
        self.spoiled = Some(e);
        Err(e)
    }

    pub fn size(&self) -> CellSize {
        self.size
    }

    /// How many vertices the region has.
    pub fn len(&self) -> usize {
        self.live
    }

    pub fn is_empty(&self) -> bool {
        self.live == 0
    }

    /// What the index has visited since it was built.
    pub fn work(&self) -> Work {
        self.work
    }

    /// The bytes the index holds on the heap: every arena, list and buffer, by capacity. Constant
    /// time: what the blocks and cells hold below their arenas is kept as it changes. The index is
    /// derived (built again on load, never stored), so whoever holds one charges this to its
    /// working memory.
    pub fn heap_bytes(&self) -> u64 {
        [
            bytes(self.points.capacity(), size_of::<GridPoint>()),
            bytes(self.next.capacity(), size_of::<u32>()),
            bytes(self.prev.capacity(), size_of::<u32>()),
            bytes(self.listed.capacity(), size_of::<bool>()),
            bytes(self.free.capacity(), size_of::<u32>()),
            self.vertices.heap_bytes(),
            self.lines[0].heap_bytes(),
            self.lines[1].heap_bytes(),
            bytes(self.blocks.capacity(), size_of::<Option<BlockSet>>()),
            bytes(self.free_blocks.capacity(), size_of::<u32>()),
            self.block_bytes,
        ]
        .into_iter()
        .fold(0, u64::saturating_add)
    }

    /// [`CellIndex::heap_bytes`] counted again from every block and cell: what the kept counts
    /// must equal.
    #[cfg(test)]
    pub(crate) fn recount_heap_bytes(&self) -> u64 {
        let blocks: u64 = self.blocks.iter().flatten().map(|b| b.set.recount()).sum();
        self.heap_bytes() - self.block_bytes - self.vertices.heap_bytes() + self.vertices.recount() + blocks
    }

    /// The winding number of the region at the smallest corner of `cell`, moved by `(ε, ε²)`: not
    /// zero where that point is land. The signed count of the edges that cross the vertical line
    /// through the corner above it: one walk down the line's trie, and one descent in each block
    /// of that line, wherever the region's edges are, however many and however long. A corner
    /// beyond every vertex the index has held is outside the region, and is answered so at once.
    pub fn corner_winding(&mut self, cell: CellId) -> i32 {
        let log2 = self.size.log2();
        let (u, v) = (i128::from(cell.x) << log2, i128::from(cell.y) << log2);
        add(&mut self.work.lookups, 1);
        let extent = i128::from(self.extent);
        if u.abs() > extent || v.abs() > extent {
            return 0;
        }
        let Some(line) = key(i128::from(cell.x), self.bits) else { return 0 };
        let (found, steps) = self.lines[usize::from(VERTICAL)].along(line);
        add(&mut self.work.depth, steps);
        let mut winding = 0i64;
        for (_, id) in found {
            let Some(block) = self.blocks.get(id as usize).and_then(Option::as_ref) else { continue };
            let (_, below, steps) = block.set.prefix(&|piece: &Piece| !piece.beyond(u, v));
            winding += block.set.total().1 - below;
            add(&mut self.work.lookups, 1);
            add(&mut self.work.depth, steps);
        }
        i32::try_from(winding).unwrap_or(0)
    }

    /// The blocks of `axis` whose lines the edge `a → b` crosses, as `(size, place)`: the lines
    /// `k` with `min ≤ k · side < max` of the ends' `u`, cut into canonical blocks, at most two of
    /// each size (sizes below the line trie's depth).
    fn blocks_of(&self, a: GridPoint, b: GridPoint, axis: u8) -> Vec<(u32, i64)> {
        let side = 1i128 << self.size.log2();
        let ((ua, _), (ub, _)) = (uv(a, axis), uv(b, axis));
        let (mut k, last) = (ceil_div(ua.min(ub), side), ceil_div(ua.max(ub), side) - 1);
        let mut out = Vec::new();
        // Each block is the largest that starts at `k` and ends by `last`; at most two of a size.
        while k <= last {
            let mut j = 0u32;
            while j + 1 < self.bits && k & ((2 << j) - 1) == 0 && k + (2 << j) - 1 <= last {
                j += 1;
            }
            out.push((j, i64::try_from(k >> j).unwrap_or(i64::MAX)));
            k += 1 << j;
        }
        out
    }

    /// The cells whose closed squares hold `p`: its own, and the ones to its left and below when it
    /// lies on their sides (four at a cell corner).
    fn cells_of(&self, p: GridPoint) -> Vec<(i64, i64)> {
        let log2 = self.size.log2();
        let (row, column) = (p.y >> log2, p.x >> log2);
        let on = |at: i64, c: i64| i128::from(c) << log2 == i128::from(at);
        let rows: &[i64] = if on(p.y, row) { &[row, row - 1] } else { &[row] };
        let columns: &[i64] = if on(p.x, column) { &[column, column - 1] } else { &[column] };
        rows.iter().flat_map(|&r| columns.iter().map(move |&c| (r, c))).collect()
    }

    /// The block of size `j` and place `m` of an axis, made if `make`; the steps, charged two
    /// walks to the block (finding it, and making it or taking it away) whether or not either is
    /// needed, so that the charge does not depend on whether other edges share the block.
    fn block_id(&mut self, axis: u8, j: u32, m: i64, make: bool) -> (Option<u32>, u64) {
        let charge = 2 * u64::from(self.bits.saturating_sub(j));
        let Some(start) = key(i128::from(m) << j, self.bits) else { return (None, charge) };
        let lines = &mut self.lines[usize::from(axis)];
        let (found, _) = lines.block(j, start);
        if found.is_some() || !make {
            return (found, charge);
        }
        let Some(set) = Places::new(self.bits, &mut self.grow) else { return (None, charge) };
        let fresh = BlockSet { axis, j, m, set };
        let made = fresh.set.heap_bytes();
        let id = match self.free_blocks.pop() {
            Some(id) => {
                if let Some(b) = self.blocks.get_mut(id as usize) {
                    *b = Some(fresh);
                }
                id
            }
            None => {
                if self.grow.push(&mut self.blocks, Some(fresh)).is_err() {
                    return (None, charge);
                }
                u32::try_from(self.blocks.len() - 1).unwrap_or(NONE)
            }
        };
        self.block_bytes = self.block_bytes.saturating_add(made);
        self.lines[usize::from(axis)].attach(j, start, id, &mut self.grow);
        (Some(id), charge)
    }

    /// `Ok` if every vertex the index has held lies within `limits`.
    pub(crate) fn check_extent(&self, limits: &Limits) -> Result<(), GeomError> {
        Ok(limits.check_coordinate(Quanta(self.extent))?)
    }

    pub(crate) fn point(&self, slot: u32) -> GridPoint {
        self.points.get(slot as usize).copied().unwrap_or_default()
    }

    pub(crate) fn next(&self, slot: u32) -> u32 {
        self.next.get(slot as usize).copied().unwrap_or(NONE)
    }

    pub(crate) fn prev(&self, slot: u32) -> u32 {
        self.prev.get(slot as usize).copied().unwrap_or(NONE)
    }

    fn alive(&self, slot: u32) -> bool {
        self.next(slot) != NONE
    }

    /// The ends of the edge that starts at `slot`.
    pub(crate) fn edge(&self, slot: u32) -> (GridPoint, GridPoint) {
        (self.point(slot), self.point(self.next(slot)))
    }

    fn alloc(&mut self, p: GridPoint) -> u32 {
        self.live += 1;
        self.extent = self.extent.max(p.x.abs()).max(p.y.abs());
        let slot = match self.free.pop() {
            Some(slot) => {
                if let Some(q) = self.points.get_mut(slot as usize) {
                    *q = p;
                }
                slot
            }
            None => {
                let grow = &mut self.grow;
                if grow.room(&mut self.points).and(grow.room(&mut self.next)).and(grow.room(&mut self.prev)).and(grow.room(&mut self.listed)).is_err() {
                    self.live -= 1;
                    return NONE;
                }
                self.points.push(p);
                self.next.push(NONE);
                self.prev.push(NONE);
                self.listed.push(false);
                u32::try_from(self.points.len() - 1).unwrap_or(NONE)
            }
        };
        if let Some(t) = &mut self.trace {
            t.born(slot);
        }
        slot
    }

    /// Notes, when an operation is traced, the edge leaving `slot` before it first changes.
    fn note(&mut self, slot: u32) {
        if self.trace.is_some() && self.alive(slot) {
            let (point, next) = (self.point(slot), self.next(slot));
            if let Some(t) = &mut self.trace {
                t.before(slot, point, next);
            }
        }
    }

    fn link(&mut self, from: u32, to: u32) {
        self.note(from);
        if let Some(n) = self.next.get_mut(from as usize) {
            *n = to;
        }
        if let Some(p) = self.prev.get_mut(to as usize) {
            *p = from;
        }
    }

    fn release(&mut self, slot: u32) {
        self.note(slot);
        if self.alive(slot) {
            self.live -= 1;
            if self.grow.push(&mut self.free, slot).is_err() {
                return;
            }
        }
        for links in [&mut self.next, &mut self.prev] {
            if let Some(l) = links.get_mut(slot as usize) {
                *l = NONE;
            }
        }
    }

    /// A ring of new vertices, linked; their slots, in a buffer taken within the cap (empty when it
    /// was refused).
    fn add_ring(&mut self, points: &[GridPoint]) -> Vec<u32> {
        let Ok(mut slots) = self.grow.take::<u32>(points.len()) else { return Vec::new() };
        slots.extend(points.iter().map(|&p| self.alloc(p)));
        for (&from, &to) in slots.iter().zip(slots.iter().cycle().skip(1)) {
            self.link(from, to);
        }
        slots
    }

    fn set_listed(&mut self, slot: u32, listed: bool) {
        if let Some(l) = self.listed.get_mut(slot as usize) {
            *l = listed;
        }
    }

    /// Lists the edge that starts at `slot`: its first vertex, and its parts in the blocks of grid
    /// lines it crosses.
    fn list(&mut self, slot: u32) {
        let (a, b) = self.edge(slot);
        let log2 = self.size.log2();
        for (row, column) in self.cells_of(a) {
            add(&mut self.work.maintenance, 1);
            let steps = self.vertices.insert(row, column, (a, slot), &mut self.grow);
            add(&mut self.work.depth, steps);
        }
        for axis in [VERTICAL, HORIZONTAL] {
            for (j, m) in self.blocks_of(a, b, axis) {
                add(&mut self.work.maintenance, 1);
                let piece = Piece::new(axis, i128::from(m) << j << log2, (a, b), slot);
                let (id, mut steps) = self.block_id(axis, j, m, true);
                let bits = self.bits;
                if let (Some(block), Some(place)) = (id.and_then(|id| self.blocks.get_mut(id as usize)).and_then(Option::as_mut), key(piece.place(log2), bits))
                {
                    let held = block.set.heap_bytes();
                    steps += block.set.insert(place, piece, piece.sign(), &mut self.grow);
                    self.block_bytes = self.block_bytes.saturating_sub(held).saturating_add(block.set.heap_bytes());
                }
                add(&mut self.work.depth, steps);
            }
        }
        self.set_listed(slot, true);
    }

    /// Takes the edge that starts at `slot` out of the index, if it is listed.
    fn unlist(&mut self, slot: u32) {
        if !self.listed.get(slot as usize).copied().unwrap_or(false) {
            return;
        }
        let (a, b) = self.edge(slot);
        let log2 = self.size.log2();
        for (row, column) in self.cells_of(a) {
            add(&mut self.work.maintenance, 1);
            let steps = self.vertices.remove(row, column, (a, slot), &mut self.grow);
            add(&mut self.work.depth, steps);
        }
        for axis in [VERTICAL, HORIZONTAL] {
            for (j, m) in self.blocks_of(a, b, axis) {
                add(&mut self.work.maintenance, 1);
                let piece = Piece::new(axis, i128::from(m) << j << log2, (a, b), slot);
                let (id, mut steps) = self.block_id(axis, j, m, false);
                let Some(id) = id else {
                    add(&mut self.work.depth, steps);
                    continue;
                };
                let bits = self.bits;
                let mut emptied = false;
                if let (Some(block), Some(place)) = (self.blocks.get_mut(id as usize).and_then(Option::as_mut), key(piece.place(log2), bits)) {
                    let held = block.set.heap_bytes();
                    steps += block.set.remove(place, &piece, &mut self.grow);
                    self.block_bytes = self.block_bytes.saturating_sub(held).saturating_add(block.set.heap_bytes());
                    emptied = block.set.is_empty();
                }
                if emptied && let Some(start) = key(i128::from(m) << j, bits) {
                    // Charged by `block_id`.
                    self.lines[usize::from(axis)].detach(j, start, &mut self.grow);
                    if let Some(b) = self.blocks.get_mut(id as usize) {
                        if let Some(gone) = b.as_ref() {
                            self.block_bytes = self.block_bytes.saturating_sub(gone.set.heap_bytes());
                        }
                        *b = None;
                    }
                    if self.grow.push(&mut self.free_blocks, id).is_err() {
                        return;
                    }
                }
                add(&mut self.work.depth, steps);
            }
        }
        self.set_listed(slot, false);
    }

    /// The edges that have a point inside the square of the cells over `range`, each once, in slot
    /// order, with at most a few more that touch the closed square or pass within a quantum of it
    /// (see the [module](self) documentation): the vertices in the closed square, one ordered range
    /// per row of cells, and the edges that cross the lines of its four sides there, one descent per
    /// block. Refused when the range has more than [`MAX_WINDOW_CELLS`] cells.
    pub(crate) fn edges_in(&mut self, range: CellRange) -> Result<Vec<u32>, GeomError> {
        if range.count().is_none_or(|n| n > MAX_WINDOW_CELLS) {
            return Err(GeomError::TooManyCells { cap: usize::try_from(MAX_WINDOW_CELLS).unwrap_or(usize::MAX) });
        }
        let log2 = self.size.log2();
        let (x0, y0) = (i128::from(range.min.x) << log2, i128::from(range.min.y) << log2);
        let (x1, y1) = ((i128::from(range.max.x) + 1) << log2, (i128::from(range.max.y) + 1) << log2);
        let mut out = Vec::new();
        for row in range.min.y..=range.max.y {
            let mut entries = Vec::new();
            let steps = self.vertices.row(row, range.min.x, range.max.x, &mut entries);
            add(&mut self.work.lookups, 1 + count(entries.len()));
            add(&mut self.work.depth, steps);
            out.extend(entries.iter().flat_map(|&(_, slot)| [slot, self.prev(slot)]));
        }
        // The lines of the four sides, and the span of each side along its line, a quantum wider.
        let sides = [
            (VERTICAL, i128::from(range.min.x), y0, y1),
            (VERTICAL, i128::from(range.max.x) + 1, y0, y1),
            (HORIZONTAL, i128::from(range.min.y), x0, x1),
            (HORIZONTAL, i128::from(range.max.y) + 1, x0, x1),
        ];
        let mut found: Vec<Piece> = Vec::new();
        for (axis, k, from, to) in sides {
            let u = k << log2;
            add(&mut self.work.lookups, 1);
            let Some(line) = key(k, self.bits) else { continue };
            let (blocks, steps) = self.lines[usize::from(axis)].along(line);
            add(&mut self.work.depth, steps);
            for (_, id) in blocks {
                let Some(block) = self.blocks.get(id as usize).and_then(Option::as_ref) else { continue };
                let before = found.len();
                let steps = block.set.between(&|piece: &Piece| !piece.beyond(u, from - 1), &|piece: &Piece| !piece.beyond(u, to + 1), &mut found);
                add(&mut self.work.lookups, 1 + count(found.len() - before));
                add(&mut self.work.depth, steps);
            }
        }
        out.extend(found.iter().map(|piece| piece.slot));
        out.sort_unstable();
        out.dedup();
        Ok(out)
    }

    /// The vertices in the closed squares of the cells of `row` from column `from` to `to`, each
    /// with its slot: one range of the vertex trie, charged as a row of [`CellIndex::edges_in`].
    pub(crate) fn vertices_in_row(&mut self, row: i64, from: i64, to: i64) -> Vec<(GridPoint, u32)> {
        let mut entries = Vec::new();
        let steps = self.vertices.row(row, from, to, &mut entries);
        add(&mut self.work.lookups, 1 + count(entries.len()));
        add(&mut self.work.depth, steps);
        entries
    }

    /// Applies `patch`: unlists and unlinks the removed edges, links the runs and rings, cleans
    /// repeated and straight-through vertices as canonical rings do ([`crate::ring`]), lists the
    /// new edges. The caller has checked
    /// that the runs' ends are the slots the removed edges leave open.
    pub(crate) fn apply(&mut self, patch: Patch) -> Result<(), GeomError> {
        self.begin()?;
        // Refuse before changing anything.
        let added: usize = patch.runs.iter().map(|r| r.inner.len()).chain(patch.rings.iter().map(Vec::len)).sum();
        if self.points.len().saturating_add(added) >= NONE as usize / 2 {
            return Err(GeomError::TooManyVertices { cap: NONE as usize / 2 });
        }

        // The slots of the removed edges' ends, except those a run starts or ends at, go.
        let mut gone: Vec<u32> = patch.removed.iter().flat_map(|&e| [e, self.next(e)]).collect();
        gone.sort_unstable();
        gone.dedup();
        let mut kept: Vec<u32> = patch.runs.iter().flat_map(|r| [r.start, r.end]).collect();
        kept.sort_unstable();
        kept.dedup();
        gone.retain(|s| kept.binary_search(s).is_err());
        for &e in &patch.removed {
            self.unlist(e);
        }
        add(&mut self.work.splicing, count(patch.removed.len() + gone.len() + kept.len()));
        for &slot in &gone {
            self.release(slot);
        }
        let mut fresh: Vec<u32> = kept;
        for run in patch.runs {
            let mut at = run.start;
            for p in run.inner {
                let slot = self.alloc(p);
                self.link(at, slot);
                fresh.push(slot);
                at = slot;
            }
            self.link(at, run.end);
            add(&mut self.work.splicing, 1);
        }
        for ring in patch.rings {
            fresh.extend(self.add_ring(&ring));
        }
        add(&mut self.work.splicing, count(added));
        add(&mut self.work.emitted, count(added));

        // Where new vertices meet at one point inside the window, the edges there are paired by the
        // local rule. Every edge through such a point is new, with a vertex there.
        let mut meeting: BTreeMap<GridPoint, Vec<u32>> = BTreeMap::new();
        for &slot in &fresh {
            if self.alive(slot) && patch.inside.contains(self.point(slot)) {
                meeting.entry(self.point(slot)).or_default().push(slot);
            }
        }
        let mut groups: Vec<Vec<u32>> = meeting.into_values().filter(|g| g.len() > 1).collect();
        groups.sort_unstable();
        add(&mut self.work.splicing, count(fresh.len()));
        for group in groups {
            self.pair(&group);
        }
        for slot in self.clean(fresh) {
            self.list(slot);
        }
        self.grown()
    }

    /// Every ring's vertices, in slot order of their first vertex. Reads the whole region.
    pub fn rings(&self) -> Vec<Vec<GridPoint>> {
        let mut seen = vec![false; self.points.len()];
        let mut rings = Vec::new();
        for start in 0..self.points.len() {
            let mut slot = u32::try_from(start).unwrap_or(NONE);
            if !self.alive(slot) || seen.get(start).copied().unwrap_or(true) {
                continue;
            }
            let mut ring = Vec::new();
            // Bounded by the slots: each is marked once.
            while let Some(mark) = seen.get_mut(slot as usize).filter(|m| !**m) {
                *mark = true;
                ring.push(self.point(slot));
                slot = self.next(slot);
            }
            rings.push(ring);
        }
        rings
    }

    /// The region as a canonical [`MultiPolygon`]: every ring in canonical form, each hole with
    /// the smallest outer ring that holds it. Reads the whole region, and compares every hole
    /// with every outer ring; it is how a result is compared with [`crate::boolean()`]'s.
    pub fn region(&self, limits: &Limits) -> Result<MultiPolygon, GeomError> {
        let (mut outers, mut holes) = (Vec::new(), Vec::new());
        for points in self.rings() {
            match Ring::new(points, limits) {
                Ok(ring) if ring.winding() == Winding::CounterClockwise => outers.push(ring),
                Ok(ring) => holes.push(ring),
                // What cleaning leaves of a ring that encloses nothing.
                Err(GeomError::TooFewVertices | GeomError::ZeroArea) => {}
                Err(e) => return Err(e),
            }
        }
        let polygons = crate::pairing::group(outers, holes).ok_or(GeomError::Restricted(RestrictedRefusal::Splice))?;
        Ok(MultiPolygon::new(polygons))
    }

    /// What the index holds, in an order that does not depend on how it came to hold it: each
    /// vertex with its row of cells and the edge that leaves it, and each block of grid lines with
    /// the edges across it in their order. Two indexes of the same region have the same contents,
    /// however they were built or edited.
    pub fn contents(&self) -> IndexContents {
        let mut vertices: Vec<(CellId, GridPoint, GridPoint)> =
            self.vertices.entries().into_iter().map(|(y, x, (p, slot))| (CellId { x, y }, p, self.point(self.next(slot)))).collect();
        vertices.sort_unstable();
        let mut blocks: Vec<BlockEdges> = self
            .blocks
            .iter()
            .flatten()
            .map(|b| (b.axis, b.j, b.m, b.set.entries().into_iter().map(|(piece, weight)| (piece.ends.0, piece.ends.1, weight)).collect()))
            .collect();
        blocks.sort_unstable();
        IndexContents { vertices, blocks }
    }
}

/// A block of grid lines (axis, 0 for vertical lines; size; place) and the edges across it by their
/// ends, with the signed count each adds to a winding, in their order along the lines.
pub type BlockEdges = (u8, u32, i64, Vec<(GridPoint, GridPoint, i32)>);

/// The contents of a [`CellIndex`], comparable ([`CellIndex::contents`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IndexContents {
    /// Each vertex by a cell whose closed square holds it (two or four for a vertex on the sides
    /// of cells), with the edge that leaves it.
    pub vertices: Vec<(CellId, GridPoint, GridPoint)>,
    /// Each block of grid lines that edges cross, with those edges in order.
    pub blocks: Vec<BlockEdges>,
}
