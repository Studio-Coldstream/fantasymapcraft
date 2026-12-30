//! A boolean restricted to the cells its second operand touches: the candidate that plan P1b-O1
//! compares with the whole-ring [`crate::boolean()`] (risk K1). Nothing outside `geom` uses it.
//!
//! **The rule it follows: no edge is ever cut.** The engine rounds every crossing to the grid, and
//! a ring edge cut at the border of the cells would have a new end that is not on the grid: its
//! rounded piece is another line, and its crossings with the edit round differently. So the
//! restricted path takes **whole edges**:
//!
//! 1. *Window.* The cells of the second operand's bounds, grown by `expansion` rings; the
//!    **frame** is their square grown by half a quantum, so no vertex lies on it and no two edges
//!    cross it at the same point. The index is asked for the edges that have a point inside the
//!    square of the window and one ring of cells around it, which holds the frame
//!    (`CellIndex::edges_in`).
//! 2. *Active edges.* Every edge with a part strictly inside the frame, whole, ends outside it
//!    included.
//! 3. *Closing.* Where land meets the frame between an edge that enters and the next edge that
//!    leaves, a closing path joins the outer end of the one that leaves to the outer end of the one
//!    that enters, outside the frame, bending only at the grid points diagonal to the frame's
//!    corners, pulled taut, and at the outer ends of active edges that lie across it (an edge that
//!    leans over another's end). The active edges and the closing paths then form closed walks whose
//!    winding inside the frame is the region's. A window that no edge crosses is land or not by its
//!    cell's corner winding ([`CellIndex::corner_winding`]), with no scan; land gets a frame
//!    rectangle. The closing is **checked, not assumed**: a closing edge that crosses or overlaps an
//!    active edge or another closing edge, a bend that lies inside an active edge, or a winding at
//!    the window's corner that differs from the index's, refuses the operation
//!    ([`RestrictedRefusal::Closure`]).
//! 4. *The boolean*, by the same engine and solver as the whole-ring path, keeping
//!    straight-through vertices so that closing edges can be told from the rest.
//! 5. *Splicing.* The result's contours are cut at the closing edges into runs; each run starts and
//!    ends at an outer end of an active edge and is linked there to the edges outside, which are
//!    not read. Contours with no closing edge are new rings. The new vertices are cleaned as
//!    canonical rings are, and the index is brought up to date for the edges that changed.
//! 6. *Kept pieces* (#243). A result edge that reaches outside the frame lies on an active edge,
//!    or is a piece of one from its outer end. Where the engine rounded the cut, the piece leaves
//!    the edge's line by less than a quantum, so it sweeps a thin sliver outside the frame, as far
//!    as the edge reaches: a vertex there (or a closing point) is now on the other side of the
//!    boundary, and the
//!    whole-ring boolean changes the boundary there, which this window cannot see. The vertices in
//!    the cells along each such sliver are read (one trie range per row of cells, charged; the rows
//!    of all the edit's slivers capped together by [`MAX_WINDOW_CELLS`], counted before they are
//!    read, and the vertices they report by the budget's pairs), and one in it **refuses** the operation
//!    ([`RestrictedRefusal::Reach`]): its caller takes the whole ring. With none, nothing outside
//!    the frame meets the piece in either path (an edge that crosses the piece and not the old
//!    edge has an end in the sliver), and the result stands.
//!
//! The operation reads no edge but those that touch the square of the window and one ring of cells
//! around it, or pass within a quantum of it, and, for a kept piece the rounding turned, the
//! vertices in the cells along its sliver (its length in cells, not the region's size); every loop
//! is bounded by what it read. Whether the result equals the whole-ring one bit for bit
//! is what `tests/it/restricted.rs` and plan/jobs/p1b-o1-gate.md report.

use std::cmp::Ordering;
use std::collections::BTreeMap;

use fantasymapcraft_base::Limits;

use crate::boolean::overlay_loops;
use crate::budget::within_vertices;
use crate::error::RestrictedRefusal;
use crate::index::{Change, Face, Patch, Run, Stretch, add, count, orient, ray_crossing, visits};
use crate::{BoolOp, BooleanBudget, CellIndex, CellRange, GeomError, GridPoint, GridRect, KERNEL_MAX, MAX_WINDOW_CELLS, MultiPolygon, Ring, Work};

/// Most rings of cells beyond the edit's own that a restricted boolean may take (plan P1b-O1).
pub const MAX_EXPANSION: u32 = 2;

/// What a restricted boolean did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Restricted {
    /// The cells of the frame: the edit's cells and the expansion. `None` for an empty edit.
    pub window: Option<CellRange>,
    /// The edges of the region that took part.
    pub active_edges: usize,
    /// The work of this operation alone.
    pub work: Work,
}

/// Most bends a closing path takes around the outer ends of other active edges.
const MAX_DETOURS: usize = 64;

const CLOSURE: GeomError = GeomError::Restricted(RestrictedRefusal::Closure);
const SPLICE: GeomError = GeomError::Restricted(RestrictedRefusal::Splice);
const REACH: GeomError = GeomError::Restricted(RestrictedRefusal::Reach);

/// A fraction with a positive denominator.
#[derive(Clone, Copy, Debug)]
struct Frac {
    num: i128,
    den: i128,
}

impl Frac {
    fn cmp(&self, other: &Frac) -> Ordering {
        (self.num * other.den).cmp(&(other.num * self.den))
    }
}

/// The frame, in doubled coordinates (its sides are at half quanta), and the window's square.
struct Frame {
    x0: i128,
    y0: i128,
    x1: i128,
    y1: i128,
    /// The window's square, in quanta, corners included.
    square: GridRect,
}

/// Where an edge crosses the frame: the side (0 top, 1 right, 2 bottom, 3 left, in the order the
/// frame is walked) and how far along it.
#[derive(Clone, Copy, Debug)]
struct Crossing {
    side: u8,
    along: Frac,
    /// The active edge, by its place in the list.
    edge: usize,
    /// Whether the edge leaves the frame here (otherwise it enters).
    leaves: bool,
    /// Whether the frame after this crossing, in walking order, is land.
    land_after: bool,
}

impl Frame {
    /// The part of `a → b` strictly inside the frame, as the parameters where it enters and
    /// leaves with their sides; `None` when no part is.
    fn clip(&self, a: GridPoint, b: GridPoint) -> Option<((Frac, u8), (Frac, u8))> {
        let (px, py) = (2 * i128::from(a.x), 2 * i128::from(a.y));
        let (dx, dy) = (2 * (i128::from(b.x) - i128::from(a.x)), 2 * (i128::from(b.y) - i128::from(a.y)));
        let mut enter = (Frac { num: 0, den: 1 }, 0u8);
        let mut leave = (Frac { num: 1, den: 1 }, 0u8);
        for (p, q, side) in [(-dx, px - self.x0, 3u8), (dx, self.x1 - px, 1), (-dy, py - self.y0, 0), (dy, self.y1 - py, 2)] {
            match p.cmp(&0) {
                // Parallel to this side: `q` is odd, so the edge is on one side of it.
                Ordering::Equal if q < 0 => return None,
                Ordering::Equal => {}
                Ordering::Less => {
                    let t = Frac { num: -q, den: -p };
                    if t.cmp(&enter.0) == Ordering::Greater {
                        enter = (t, side);
                    }
                }
                Ordering::Greater => {
                    let t = Frac { num: q, den: p };
                    if t.cmp(&leave.0) == Ordering::Less {
                        leave = (t, side);
                    }
                }
            }
        }
        (enter.0.cmp(&leave.0) == Ordering::Less).then_some((enter, leave))
    }

    /// Where the ray from `a` through `b` first meets the inside of the frame, as a parameter
    /// along `a → b` (past `b` too); `None` when it never does.
    fn entry(&self, a: GridPoint, b: GridPoint) -> Option<Frac> {
        let (px, py) = (2 * i128::from(a.x), 2 * i128::from(a.y));
        let (dx, dy) = (2 * (i128::from(b.x) - i128::from(a.x)), 2 * (i128::from(b.y) - i128::from(a.y)));
        let mut enter = Frac { num: 0, den: 1 };
        let mut leave: Option<Frac> = None;
        for (p, q) in [(-dx, px - self.x0), (dx, self.x1 - px), (-dy, py - self.y0), (dy, self.y1 - py)] {
            match p.cmp(&0) {
                Ordering::Equal if q < 0 => return None,
                Ordering::Equal => {}
                Ordering::Less => {
                    let t = Frac { num: -q, den: -p };
                    if t.cmp(&enter) == Ordering::Greater {
                        enter = t;
                    }
                }
                Ordering::Greater => {
                    let t = Frac { num: q, den: p };
                    if leave.is_none_or(|l| t.cmp(&l) == Ordering::Less) {
                        leave = Some(t);
                    }
                }
            }
        }
        leave.is_none_or(|l| enter.cmp(&l) == Ordering::Less).then_some(enter)
    }

    fn enters(&self, a: GridPoint, b: GridPoint) -> bool {
        self.clip(a, b).is_some()
    }

    /// How far along `side` the point of `a → b` at parameter `t` lies, growing in walking order.
    fn along(&self, a: GridPoint, b: GridPoint, t: Frac, side: u8) -> Frac {
        let at = |p: i64, q: i64| 2 * i128::from(p) * t.den + t.num * 2 * (i128::from(q) - i128::from(p));
        let num = match side {
            0 => at(a.x, b.x),
            1 => at(a.y, b.y),
            2 => -at(a.x, b.x),
            _ => -at(a.y, b.y),
        };
        Frac { num, den: t.den }
    }

    /// The grid point diagonal to corner `k` (the end of side `k`) outside the frame, and the one
    /// inside it.
    fn corner(&self, k: u8) -> (GridPoint, GridPoint) {
        let (lo, hi) = (self.square.min(), self.square.max());
        match k % 4 {
            0 => (GridPoint::new(hi.x + 1, lo.y - 1), GridPoint::new(hi.x, lo.y)),
            1 => (GridPoint::new(hi.x + 1, hi.y + 1), GridPoint::new(hi.x, hi.y)),
            2 => (GridPoint::new(lo.x - 1, hi.y + 1), GridPoint::new(lo.x, hi.y)),
            _ => (GridPoint::new(lo.x - 1, lo.y - 1), GridPoint::new(lo.x, lo.y)),
        }
    }
}

/// Whether `p` lies on the segment `a → b`, ends included.
fn on_segment(a: GridPoint, b: GridPoint, p: GridPoint) -> bool {
    orient(a, b, p) == 0 && GridRect::new(a, b).contains(p)
}

/// Whether two segments cross at a point inside both, or lie along each other for a length.
fn cross_or_overlap(a: (GridPoint, GridPoint), b: (GridPoint, GridPoint)) -> bool {
    let (o1, o2) = (orient(a.0, a.1, b.0).signum(), orient(a.0, a.1, b.1).signum());
    let (o3, o4) = (orient(b.0, b.1, a.0).signum(), orient(b.0, b.1, a.1).signum());
    if o1 == 0 && o2 == 0 {
        // On one line: they overlap when their bounds share more than a point.
        let (ra, rb) = (GridRect::new(a.0, a.1), GridRect::new(b.0, b.1));
        let lo = GridPoint::new(ra.min().x.max(rb.min().x), ra.min().y.max(rb.min().y));
        let hi = GridPoint::new(ra.max().x.min(rb.max().x), ra.max().y.min(rb.max().y));
        return lo.x <= hi.x && lo.y <= hi.y && lo != hi;
    }
    o1 * o2 < 0 && o3 * o4 < 0
}

/// The checks of the closing, counted in `u64` whatever the target's `usize`, saturating: each
/// closing edge against every active edge and every closing edge (twice: the search for its
/// reverse, and the crossing check), and each bend against every active edge.
fn closing_checks(closing: usize, active: usize, bends: usize) -> u64 {
    visits(closing, active).saturating_add(visits(closing, closing).saturating_mul(2)).saturating_add(visits(bends, active))
}

/// Whether `near` lies along the active edge `e`: within two quanta of its line and its box (an
/// edge the edit split ends at a rounded point).
fn along(e: &Active, near: GridPoint) -> bool {
    let (o, (dx, dy)) = (orient(e.a, e.b, near), (i128::from(e.b.x) - i128::from(e.a.x), i128::from(e.b.y) - i128::from(e.a.y)));
    let reach = GridRect::new(GridPoint::new(e.a.x.min(e.b.x) - 2, e.a.y.min(e.b.y) - 2), GridPoint::new(e.a.x.max(e.b.x) + 2, e.a.y.max(e.b.y) + 2));
    o * o <= 4 * (dx * dx + dy * dy) && reach.contains(near)
}

/// The winding number of closed walks at `corner⁺` (as the index defines it).
fn winding_at(loops: &[Vec<GridPoint>], corner: GridPoint) -> i32 {
    let (x, y) = (i128::from(corner.x), i128::from(corner.y));
    loops.iter().flat_map(|l| l.iter().zip(l.iter().cycle().skip(1))).map(|(&a, &b)| ray_crossing(a, b, x, y)).sum()
}

/// Twice the signed area, positive for a ring that turns as an outer ring does ([`crate::ring`]).
fn twice_area(points: &[GridPoint]) -> i128 {
    points.iter().zip(points.iter().cycle().skip(1)).map(|(p, q)| i128::from(q.x) * i128::from(p.y) - i128::from(p.x) * i128::from(q.y)).sum()
}

/// A kept piece: a result edge between `z`, the outer end of the active edge between `z` and `o`,
/// and `q`, along that edge but off its line (the rounding of the cut turned it). `q` is inside
/// the frame, or outside it where the piece ends on another active edge it was rounded onto.
struct Kept {
    z: GridPoint,
    o: GridPoint,
    q: GridPoint,
}

impl Kept {
    /// Whether `x` lies in the closed wedge at `z` between the rays to `o` and to `q` (not `z`).
    fn wedge(&self, x: GridPoint) -> bool {
        let side = orient(self.z, self.o, self.q).signum();
        let (s1, s2) = (orient(self.z, self.o, x).signum(), orient(self.z, self.q, x).signum());
        x != self.z && (s1 == 0 || s1 == side) && (s2 == 0 || s2 == -side)
    }

    /// Whether `x` lies where the piece swept outside the frame: between the old edge and the
    /// piece, before either enters the frame (`x` outside it, and `z → x` not entering it).
    fn swept(&self, frame: &Frame, x: GridPoint) -> bool {
        self.wedge(x) && !frame.square.contains(x) && !frame.enters(self.z, x)
    }

    /// The rows of cells that may hold a point the piece swept, read one at a time
    /// ([`Sliver::row`]): the swept part lies in the triangle of `z` and the points where the old
    /// edge and the ray of the piece enter the frame (the frame is convex), so in that triangle's
    /// box, and in each row's band in the wedge. `None` when the ray of the piece misses the frame
    /// (the wedge is not closed). Nothing is made per row: the caller counts them first.
    fn sliver(&self, frame: &Frame, log2: u32) -> Option<Sliver> {
        let (z, o, q) = (self.z, self.o, self.q);
        let (enter, enter_n) = (frame.entry(z, o)?, frame.entry(z, q)?);
        let (zx, zy) = (i128::from(z.x), i128::from(z.y));
        let (ex, ey) = (i128::from(o.x) - zx, i128::from(o.y) - zy);
        let (nx, ny) = (i128::from(q.x) - zx, i128::from(q.y) - zy);
        // Where the old edge and the ray of the piece enter the frame, rounded outwards.
        let at = |t: Frac, c: i128, d: i128| (c * t.den + t.num * d, t.den);
        let ends = [at(enter, zx, ex), at(enter_n, zx, nx)];
        let (x0, x1) =
            (ends.iter().map(|&p| lo(p)).fold(zx.min(i128::from(q.x)), i128::min), ends.iter().map(|&p| hi(p)).fold(zx.max(i128::from(q.x)), i128::max));
        let ends = [at(enter, zy, ey), at(enter_n, zy, ny)];
        let (y0, y1) =
            (ends.iter().map(|&p| lo(p)).fold(zy.min(i128::from(q.y)), i128::min), ends.iter().map(|&p| hi(p)).fold(zy.max(i128::from(q.y)), i128::max));
        Some(Sliver { side: 1i128 << log2, z: (zx, zy), e: (ex, ey), n: (nx, ny), x: (x0, x1), y: (y0, y1) })
    }
}

/// `n / d` rounded down and up, for `d > 0`.
fn lo((n, d): (i128, i128)) -> i128 {
    n.div_euclid(d)
}

fn hi((n, d): (i128, i128)) -> i128 {
    -(-n).div_euclid(d)
}

/// The box of a kept piece's sliver (outward to the grid) and its wedge: the apex `z`, the old
/// edge's direction `e` and the piece's `n`; cells of `side` quanta.
struct Sliver {
    side: i128,
    z: (i128, i128),
    e: (i128, i128),
    n: (i128, i128),
    x: (i128, i128),
    y: (i128, i128),
}

impl Sliver {
    /// The rows of cells of the box, first and last.
    fn rows(&self) -> (i128, i128) {
        (self.y.0.div_euclid(self.side), self.y.1.div_euclid(self.side))
    }

    /// How many rows of cells the box has.
    fn count(&self) -> u64 {
        let (first, last) = self.rows();
        u64::try_from(last - first + 1).unwrap_or(u64::MAX)
    }

    /// Row `row` of cells and the columns in it that may hold a point the piece swept.
    fn row(&self, row: i128) -> Option<(i64, i64, i64)> {
        let (side, (zx, zy), (ex, ey), (nx, ny), (x0, x1), (y0, y1)) = (self.side, self.z, self.e, self.n, self.x, self.y);
        let (b0, b1) = ((row * side).max(y0), ((row + 1) * side).min(y1));
        // Both rays climb or both fall: the wedge's columns in the band are between the rays'
        // points at its two lines. Otherwise (a ray level with z) the box's.
        let (mut c0, mut c1) = (x0, x1);
        if ey != 0 && ny != 0 && ey.signum() == ny.signum() {
            let at = |dx: i128, dy: i128, y: i128| ((y - zy) * dx * dy.signum(), dy.abs());
            let points = [at(ex, ey, b0), at(ex, ey, b1), at(nx, ny, b0), at(nx, ny, b1)].map(|(n, d)| (zx * d + n, d));
            c0 = points.iter().map(|&p| lo(p)).min().unwrap_or(x0).max(x0);
            c1 = points.iter().map(|&p| hi(p)).max().unwrap_or(x1).min(x1);
        }
        let cell = |v: i128| i64::try_from(v.div_euclid(side)).ok();
        Some((i64::try_from(row).ok()?, cell(c0)?, cell(c1)?))
    }
}

/// One active edge: its slot, ends, and the closing path that follows it when it leaves the frame
/// (the bends, and the edge the path arrives at).
struct Active {
    slot: u32,
    a: GridPoint,
    b: GridPoint,
    /// Where along the edge its part inside the frame begins.
    inside_from: Frac,
    leaves: bool,
    path: Option<(Vec<GridPoint>, usize)>,
}

/// `a op b` where `a` is the region `index` holds, computed in the cells `b` touches and
/// `expansion` rings around them, and written back into the index. The edges of `a` outside those
/// cells are neither read nor changed.
///
/// Refused, with the index as it was: as [`crate::boolean()`] refuses, for `b` and the edges that
/// take part (the budget counts those, not the whole region); for an intersection, whose result
/// is not confined to `b`'s cells; for more than [`MAX_EXPANSION`] rings; when the active edges
/// cannot be closed or joined ([`RestrictedRefusal`]); when the window and the ring read around it
/// hold more than [`crate::MAX_WINDOW_CELLS`] cells; and when closing the active edges, or telling
/// the closing edges in the result, would take more checks than `budget.max_segment_pairs`
/// ([`GeomError::TooComplex`]: a window crossed by thousands of edges); and when a kept piece of a
/// cut edge, turned by the rounding, sweeps past a vertex outside the window
/// ([`RestrictedRefusal::Reach`], step 6 of the [module](self) docs), when the slivers of such
/// pieces span more than [`MAX_WINDOW_CELLS`] rows of cells together
/// ([`GeomError::TooManyCells`]), or when their cells report more vertices than
/// `budget.max_segment_pairs`.
pub fn restricted_boolean(
    index: &mut CellIndex,
    b: &MultiPolygon,
    op: BoolOp,
    expansion: u32,
    limits: &Limits,
    budget: &BooleanBudget,
) -> Result<Restricted, GeomError> {
    if expansion > MAX_EXPANSION {
        return Err(GeomError::Restricted(RestrictedRefusal::Expansion { rings: expansion }));
    }
    if op == BoolOp::Intersection {
        return Err(GeomError::Restricted(RestrictedRefusal::Operation));
    }
    within_vertices(b.rings().map(Ring::points), budget)?;
    for &p in b.rings().flat_map(Ring::points) {
        p.check(limits)?;
        for c in [p.x, p.y] {
            if !(-KERNEL_MAX..=KERNEL_MAX).contains(&c) {
                return Err(GeomError::OutsideKernel { value: c });
            }
        }
    }
    index.check_extent(limits)?;
    let before = index.work;
    add(&mut index.work.budget, count(b.rings().map(|r| r.points().len()).sum()).saturating_mul(2));
    let most = count(budget.max_segment_pairs);
    let too_complex = GeomError::TooComplex { cap: budget.max_segment_pairs };
    let Some(bounds) = b.bounds() else {
        return Ok(Restricted { window: None, active_edges: 0, work: Work::default() });
    };

    // 1. The window and its frame.
    let size = index.size();
    let window = size.cells_of(bounds).grown(expansion);
    let side = size.side();
    let corner = |x: i64, y: i64| Some(GridPoint::new(x.checked_mul(side)?, y.checked_mul(side)?));
    let outside = GeomError::OutsideKernel { value: i64::MAX };
    let lo = corner(window.min.x, window.min.y).ok_or(outside)?;
    let hi = corner(window.max.x.saturating_add(1), window.max.y.saturating_add(1)).ok_or(outside)?;
    for c in [lo.x, lo.y, hi.x, hi.y] {
        // The frame's corner points lie a quantum further out.
        if !(-KERNEL_MAX + 2..=KERNEL_MAX - 2).contains(&c) {
            return Err(GeomError::OutsideKernel { value: c });
        }
    }
    let square = GridRect::new(lo, GridPoint::new(hi.x - 1, hi.y - 1));
    let frame = Frame { x0: 2 * i128::from(lo.x) - 1, y0: 2 * i128::from(lo.y) - 1, x1: 2 * i128::from(hi.x) - 1, y1: 2 * i128::from(hi.y) - 1, square };

    // 2. The active edges and where they cross the frame.
    let candidates = index.edges_in(window.grown(1))?;
    add(&mut index.work.clipping, count(candidates.len()));
    let mut active: Vec<Active> = Vec::new();
    let mut crossings: Vec<Crossing> = Vec::new();
    for slot in candidates {
        let (a, b) = index.edge(slot);
        let Some((enter, leave)) = frame.clip(a, b) else { continue };
        let edge = active.len();
        let (dx, dy) = (i128::from(b.x) - i128::from(a.x), i128::from(b.y) - i128::from(a.y));
        // Land is where `d × w < 0`; `w` is the walking direction of the side.
        let land_after = |side: u8| match side {
            0 => -dy < 0,
            1 => dx < 0,
            2 => dy < 0,
            _ => -dx < 0,
        };
        let enters = enter.0.num > 0;
        let leaves = leave.0.cmp(&Frac { num: 1, den: 1 }) == Ordering::Less;
        if enters {
            crossings.push(Crossing { side: enter.1, along: frame.along(a, b, enter.0, enter.1), edge, leaves: false, land_after: land_after(enter.1) });
        }
        if leaves {
            crossings.push(Crossing { side: leave.1, along: frame.along(a, b, leave.0, leave.1), edge, leaves: true, land_after: land_after(leave.1) });
        }
        active.push(Active { slot, a, b, inside_from: enter.0, leaves, path: None });
    }
    crossings.sort_by(|p, q| p.side.cmp(&q.side).then_with(|| p.along.cmp(&q.along)));
    add(&mut index.work.clipping, count(crossings.len()));
    // Before any work that grows with the square of what crosses the frame: every closing path is
    // led past every active edge.
    if closing_checks(crossings.len(), active.len(), 0) > most {
        return Err(too_complex);
    }

    // 3. Closing paths: for each stretch of the frame that is land, from the edge that leaves at
    //    its end back to the edge that enters at its start.
    let mut closing: Vec<(GridPoint, GridPoint)> = Vec::new();
    let mut bends: Vec<GridPoint> = Vec::new();
    for (i, start) in crossings.iter().enumerate() {
        let Some(end) = crossings.get((i + 1) % crossings.len()) else { return Err(CLOSURE) };
        if start.land_after == end.land_after {
            return Err(CLOSURE);
        }
        if !start.land_after {
            continue;
        }
        if start.leaves || !end.leaves {
            return Err(CLOSURE);
        }
        let (Some(from), Some(to)) = (active.get(end.edge).map(|e| e.b), active.get(start.edge).map(|e| e.a)) else { return Err(CLOSURE) };
        // The corners the stretch passes, last first.
        let passed = if start.side == end.side { if start.along.cmp(&end.along) == Ordering::Less { 0 } else { 4 } } else { (end.side + 4 - start.side) % 4 };
        let mut path: Vec<(GridPoint, Option<GridPoint>)> = vec![(from, None)];
        path.extend((0..passed).rev().map(|n| frame.corner(start.side + n)).map(|(out, inner)| (out, Some(inner))));
        path.push((to, None));
        // Pull it taut: a bend goes when the straight way past it stays outside the frame and
        // on the same side of it. At most four bends, each removed once.
        while let Some(at) = (1..path.len().saturating_sub(1)).find(|&at| match (path.get(at - 1), path.get(at), path.get(at + 1)) {
            (Some(&(u, _)), Some(&(k, Some(inner))), Some(&(v, _))) => {
                let turns = [orient(u, k, inner).signum(), orient(k, v, inner).signum(), orient(v, u, inner).signum()];
                let holds_frame = turns.iter().all(|&t| t >= 0) || turns.iter().all(|&t| t <= 0);
                !frame.enters(u, v) && !holds_frame
            }
            _ => false,
        }) {
            path.remove(at);
        }
        // An active edge that reaches past the end of another can still lie across the path
        // (its outer part leans over the path's end): the path then goes by that edge's outer
        // end. Each step adds a bend, and at most `MAX_DETOURS` are added.
        let mut detours = 0;
        while let Some((at, tip)) = (0..path.len().saturating_sub(1)).find_map(|at| {
            let (&(u, _), &(v, _)) = (path.get(at)?, path.get(at + 1)?);
            add(&mut index.work.clipping, count(active.len()));
            active.iter().find_map(|e| {
                let (ou, ov) = (orient(e.a, e.b, u).signum(), orient(e.a, e.b, v).signum());
                let (oa, ob) = (orient(u, v, e.a), orient(u, v, e.b));
                if ou * ov >= 0 || oa.signum() * ob.signum() >= 0 {
                    return None;
                }
                // The crossing is at `oa / (oa − ob)` along the edge, outside the frame: before the
                // edge's inner part it is on the side of the edge's start, otherwise of its end.
                let along = Frac { num: oa.abs(), den: (oa - ob).abs() };
                Some((at, if along.cmp(&e.inside_from) == Ordering::Less { e.a } else { e.b }))
            })
        }) {
            detours += 1;
            if detours > MAX_DETOURS {
                return Err(CLOSURE);
            }
            path.insert(at + 1, (tip, None));
        }
        let points: Vec<GridPoint> = path.iter().map(|&(p, _)| p).collect();
        for w in points.windows(2) {
            if let [u, v] = *w {
                if frame.enters(u, v) {
                    return Err(CLOSURE);
                }
                if u != v {
                    closing.push((u, v));
                }
            }
        }
        let inner: Vec<GridPoint> = points.iter().skip(1).take(points.len().saturating_sub(2)).copied().collect();
        bends.extend(path.iter().filter(|(_, corner)| corner.is_some()).map(|&(p, _)| p));
        if let Some(e) = active.get_mut(end.edge) {
            e.path = Some((inner, start.edge));
        }
    }
    // Two closing edges that are each other's reverse (land that wraps round an edge pair which
    // leaves the frame and comes straight back, inside another such pair) cancel in the engine
    // before it looks for crossings: they are not there to cross or to find in the result.
    // The searches for reverses, and the checks below, are bounded before they are made.
    let checks = closing_checks(closing.len(), active.len(), bends.len());
    if checks > most {
        return Err(too_complex);
    }
    add(&mut index.work.clipping, checks);
    let mut at = 0;
    while let Some(&(u, v)) = closing.get(at) {
        match closing.iter().position(|&c| c == (v, u)) {
            Some(twin) => {
                closing.remove(twin.max(at));
                closing.remove(twin.min(at));
            }
            None => at += 1,
        }
    }
    // The closing is checked against every active edge and against itself.
    for (i, &c) in closing.iter().enumerate() {
        if active.iter().any(|e| cross_or_overlap(c, (e.a, e.b))) || closing.iter().skip(i + 1).any(|&d| cross_or_overlap(c, d)) {
            return Err(CLOSURE);
        }
    }
    if bends.iter().any(|&k| active.iter().any(|e| on_segment(e.a, e.b, k) && k != e.a && k != e.b)) {
        return Err(CLOSURE);
    }

    // The closed walks: along a ring while it stays inside, along a closing path where it leaves.
    let place: BTreeMap<u32, usize> = active.iter().enumerate().map(|(i, e)| (e.slot, i)).collect();
    let mut walked = vec![false; active.len()];
    let mut loops: Vec<Vec<GridPoint>> = Vec::new();
    for first in 0..active.len() {
        if walked.get(first).copied().unwrap_or(true) {
            continue;
        }
        let mut walk = Vec::new();
        let mut at = first;
        // Each step marks an edge, so the walk ends.
        loop {
            let (Some(e), Some(mark)) = (active.get(at), walked.get_mut(at)) else { return Err(CLOSURE) };
            if std::mem::replace(mark, true) {
                return Err(CLOSURE);
            }
            walk.push(e.a);
            at = if e.leaves {
                let Some((inner, to)) = &e.path else { return Err(CLOSURE) };
                walk.push(e.b);
                walk.extend(inner);
                *to
            } else {
                *place.get(&index.next(e.slot)).ok_or(CLOSURE)?
            };
            if at == first {
                break;
            }
        }
        walk.dedup();
        while walk.len() > 1 && walk.first() == walk.last() {
            walk.pop();
        }
        loops.push(walk);
    }

    // The winding the walks give the window's corner against the index's: they differ only for a
    // window that no edge crosses and that lies in land, which gets a rectangle of land.
    let around = [frame.corner(3).0, frame.corner(2).0, frame.corner(1).0, frame.corner(0).0];
    add(&mut index.work.clipping, count(loops.iter().map(Vec::len).sum()));
    let missing = index.corner_winding(window.min) - winding_at(&loops, lo);
    if missing != 0 {
        let mut land = around.to_vec();
        if winding_at(std::slice::from_ref(&land), lo) != missing {
            land.reverse();
        }
        if !crossings.is_empty() || winding_at(std::slice::from_ref(&land), lo) != missing {
            return Err(CLOSURE);
        }
        closing.extend(land.iter().copied().zip(land.iter().copied().cycle().skip(1)));
        loops.push(land);
    }

    // 4. The boolean.
    let clip: Vec<&[GridPoint]> = b.rings().map(Ring::points).collect();
    let given: usize = loops.iter().map(Vec::len).sum::<usize>() + clip.iter().map(|l| l.len()).sum::<usize>();
    let contours = overlay_loops(&loops, &clip, op, budget)?;
    let returned: usize = contours.iter().map(|(_, c)| c.len()).sum();
    add(&mut index.work.budget, count(given).saturating_mul(3));
    add(&mut index.work.engine_given, count(given));
    add(&mut index.work.engine_returned, count(returned));
    // Every vertex of the result is tested against every closing edge.
    if visits(returned, closing.len()) > most {
        return Err(too_complex);
    }
    add(&mut index.work.splicing, visits(returned, closing.len().max(1)));

    // 5. Runs between closing edges, and new rings.
    let mut tails: BTreeMap<GridPoint, Vec<usize>> = BTreeMap::new();
    let mut heads: BTreeMap<GridPoint, Vec<usize>> = BTreeMap::new();
    for (i, e) in active.iter().enumerate() {
        tails.entry(e.a).or_default().push(i);
        heads.entry(e.b).or_default().push(i);
    }
    let is_closing = |p: GridPoint, q: GridPoint| closing.iter().any(|&(u, v)| on_segment(u, v, p) && on_segment(u, v, q));
    let held: std::collections::BTreeSet<(GridPoint, GridPoint)> = active.iter().map(|e| (e.a, e.b)).collect();
    let mut kept: Vec<Kept> = Vec::new();
    let mut patch = Patch { removed: active.iter().map(|e| e.slot).collect(), runs: Vec::new(), rings: Vec::new(), inside: square };
    for (hole, mut points) in contours {
        // Land on the same side as in the region's rings.
        let area = twice_area(&points);
        if (area < 0) != hole {
            points.reverse();
        }
        let n = points.len();
        let at = |i: usize| points.get(i % n.max(1)).copied().unwrap_or_default();
        let artificial: Vec<bool> = (0..n).map(|i| is_closing(at(i), at(i + 1))).collect();
        if artificial.iter().all(|&c| c) {
            continue;
        }
        let is_art = |i: usize| artificial.get(i % n).copied().unwrap_or(false);
        // A run starts on the active edge that begins at its first point, and ends on the one that
        // ends at its last: the edge the run's first or last edge lies along. An edge the edit
        // split ends at a rounded point, so "along" allows two quanta; where several edges fit
        // (rings that touch there), the one the point lies on exactly.
        let pick = |list: Option<&Vec<usize>>, near: GridPoint| -> Option<usize> {
            let fits: Vec<usize> = list?.iter().copied().filter(|&e| active.get(e).is_some_and(|e| along(e, near))).collect();
            let mut exact = fits.iter().copied().filter(|&e| active.get(e).is_some_and(|e| on_segment(e.a, e.b, near)));
            match (fits.as_slice(), exact.next(), exact.next()) {
                ([only], _, _) => Some(*only),
                (_, Some(one), None) => Some(one),
                _ => None,
            }
        };
        // A run also ends where it passes the outer end of two active edges, one arriving and one
        // leaving: rings that touch there are joined in the result, and each goes on outside
        // along its own edges.
        let cut = |k: usize| !square.contains(at(k)) && pick(heads.get(&at(k)), at(k + n - 1)).is_some() && pick(tails.get(&at(k)), at(k + 1)).is_some();
        // A result edge that reaches outside the frame lies on an active edge (given back, or split
        // where another edge ends on it), or is a piece of one from its outer end to a point
        // inside the frame. Off the edge's line (the cut's rounding turned it), the piece sweeps
        // a sliver outside the frame, whose vertices the engine was not given: they are looked
        // for below (#243). Where several active edges leave that end along the piece (rings
        // that touch there), the sliver of each.
        for k in (0..n).filter(|&k| !is_art(k)) {
            let (u, w) = (at(k), at(k + 1));
            let (u_in, w_in) = (square.contains(u), square.contains(w));
            if (u_in && w_in) || held.contains(&(u, w)) {
                continue;
            }
            add(&mut index.work.clipping, count(active.len()));
            if active.iter().any(|e| on_segment(e.a, e.b, u) && on_segment(e.a, e.b, w)) {
                continue;
            }
            // From an outer end that starts an active edge, or to one that ends one.
            let from = (!u_in).then(|| tails.get(&u)).flatten().into_iter().flatten().filter_map(|&e| active.get(e)).filter(|e| along(e, w));
            let to = (!w_in).then(|| heads.get(&w)).flatten().into_iter().flatten().filter_map(|&e| active.get(e)).filter(|e| along(e, u));
            let fits: Vec<Kept> = from.map(|e| Kept { z: u, o: e.b, q: w }).chain(to.map(|e| Kept { z: w, o: e.a, q: u })).collect();
            if fits.is_empty() {
                return Err(REACH);
            }
            kept.extend(fits.into_iter().filter(|k| orient(k.z, k.o, k.q) != 0));
        }
        let Some(start) = (0..n).find(|&i| is_art(i)).map(|i| i + 1).or_else(|| (0..n).find(|&k| cut(k))) else {
            patch.rings.push(points);
            continue;
        };
        let mut i = start;
        while i < start + n {
            if is_art(i) {
                i += 1;
                continue;
            }
            // Edges i..j are real; the run is the points i..=j.
            let mut j = i + 1;
            while j < start + n && !is_art(j) && !cut(j) {
                j += 1;
            }
            let (first, second, last, before_last) = (at(i), at(i + 1), at(j), at(j + n - 1));
            let (start_edge, end_edge) = (pick(tails.get(&first), second), pick(heads.get(&last), before_last));
            let (Some(start_edge), Some(end_edge)) = (start_edge.and_then(|e| active.get(e)), end_edge.and_then(|e| active.get(e))) else { return Err(SPLICE) };
            patch.runs.push(Run { start: start_edge.slot, end: index.next(end_edge.slot), inner: (i + 1..j).map(at).collect() });
            i = j;
        }
    }
    // Every slot the removed edges leave open is the end of exactly one run: where the ring goes
    // on outside the window, and where two runs meet.
    let mut open: BTreeMap<u32, (i32, i32)> = BTreeMap::new();
    for e in &active {
        if !place.contains_key(&index.prev(e.slot)) {
            open.entry(e.slot).or_default().0 += 1;
        }
        if !place.contains_key(&index.next(e.slot)) {
            open.entry(index.next(e.slot)).or_default().1 += 1;
        }
    }
    for run in &patch.runs {
        open.entry(run.start).or_default().0 -= 1;
        open.entry(run.end).or_default().1 -= 1;
    }
    // Two active edges within a quantum of each other can be rounded onto each other by the edit
    // and cancel, outer parts included. If one arrived at a point outside and the other left it,
    // the boundary that came to that point from outside now goes straight on from it.
    let mut vanished: Vec<(u32, u32)> = Vec::new();
    for (&from, _) in open.iter().filter(|&(_, &left)| left == (1, 0)) {
        let mut onward = open.iter().filter(|&(&to, &left)| left == (0, 1) && index.point(to) == index.point(from)).map(|(&to, _)| to);
        match (onward.next(), onward.next()) {
            (Some(to), None) => vanished.push((from, to)),
            _ => return Err(SPLICE),
        }
    }
    vanished.sort_unstable();
    for (from, to) in vanished {
        open.remove(&from);
        if open.remove(&to).is_none() {
            return Err(SPLICE);
        }
        patch.runs.push(Run { start: from, end: to, inner: Vec::new() });
    }
    add(&mut index.work.splicing, count(active.len()).saturating_add(count(patch.runs.len())).saturating_mul(2).saturating_add(count(open.len())));
    if open.values().any(|&(starts, ends)| starts != ends || !(-1..=0).contains(&starts)) {
        return Err(SPLICE);
    }
    // The slivers the kept pieces swept outside the frame: no vertex of the region, and no point
    // of the closing, may lie in one (#243). One that does is on the other side of the boundary
    // now, so the whole-ring boolean changes the boundary there, which this window cannot see.
    // Read by rows of the cells along each sliver, every row and
    // vertex charged; the rows of all the edit's slivers share one cap, [`MAX_WINDOW_CELLS`],
    // counted together before any row is made or read.
    let log2 = size.log2();
    let mut reported = 0usize;
    let slivers: Vec<(&Kept, Sliver)> = kept.iter().map(|piece| piece.sliver(&frame, log2).map(|s| (piece, s))).collect::<Option<_>>().ok_or(REACH)?;
    if slivers.iter().map(|(_, s)| s.count()).fold(0, u64::saturating_add) > MAX_WINDOW_CELLS {
        return Err(GeomError::TooManyCells { cap: usize::try_from(MAX_WINDOW_CELLS).unwrap_or(usize::MAX) });
    }
    for (piece, sliver) in slivers {
        let (first, last) = sliver.rows();
        for row in first..=last {
            let (row, from, to) = sliver.row(row).ok_or(REACH)?;
            let found = index.vertices_in_row(row, from, to);
            reported = reported.saturating_add(found.len());
            if count(reported) > most {
                return Err(too_complex);
            }
            // An edge the engine was not given that leaves the piece's end into the wedge (where
            // the boundary touches itself there) does not enter the frame, so its far end is in
            // the sliver and found here as well.
            if found.iter().any(|&(x, _)| piece.swept(&frame, x)) {
                return Err(REACH);
            }
        }
        // The closing's points are outer ends of active edges, found above, and the bends at the
        // frame's corners, which only this finds. A bend in the wedge needs the closing path to
        // double back along the edge to its outer end; kept as a guard, it was not met by a
        // search of edges passing within a quantum of a corner's bend (review of #243).
        add(&mut index.work.clipping, count(closing.len()).saturating_mul(2));
        if closing.iter().any(|&(u, v)| piece.swept(&frame, u) || piece.swept(&frame, v)) {
            return Err(REACH);
        }
    }
    add(&mut index.work.clipping, count(reported));
    let active_edges = active.len();
    index.apply(patch)?;
    Ok(Restricted { window: Some(window), active_edges, work: index.work.since(&before) })
}

/// What [`restricted_edit`] did and changed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RestrictedEdit {
    /// What the restricted boolean did.
    pub done: Restricted,
    /// What it changed in the region (old to new), as the region's own geometry.
    pub change: Change,
    /// What takes the change back ([`CellIndex::replace`] with it gives the index as it was).
    pub undo: Change,
    /// For each new ring made wholly of changed edges that is a hole ([`Stretch::Closed`] in
    /// `change`, by its place there), the face just outside it at its greatest vertex
    /// ([`CellIndex::face_edge`] in that vertex's cell and one ring of cells around it): which
    /// polygon it belongs to can be read from that edge.
    pub faces: BTreeMap<usize, Face>,
}

/// [`restricted_boolean`], and what it changed: the edges taken away and the stretches of new
/// boundary, the change that takes it back, and the face around each new hole wholly in the window
/// (plan P1b-O4b). Refused as [`restricted_boolean`] refuses, with the index as it was (it never
/// refuses with [`GeomError::Mismatch`]); reading the change refused (`Mismatch`, never seen for a
/// well-formed region) leaves the index as the boolean left it, which the caller builds again.
/// Under the index's byte cap ([`CellIndex::set_cap`]), a change whose writing back would grow the
/// index past it is refused with [`GeomError::TooMuchMemory`] before that growth, and leaves the
/// index spoiled ([`CellIndex::is_spoiled`]): its holder drops it. The extra work, every changed slot
/// read a few times and a face lookup per new hole, is charged to the index's [`Work`].
pub fn restricted_edit(
    index: &mut CellIndex,
    b: &MultiPolygon,
    op: BoolOp,
    expansion: u32,
    limits: &Limits,
    budget: &BooleanBudget,
) -> Result<RestrictedEdit, GeomError> {
    index.start_trace();
    let done = restricted_boolean(index, b, op, expansion, limits, budget);
    // Reading the change back and finding the new holes' faces are this edit's work too.
    let before = index.work;
    let traced = index.finish_trace();
    let done = done?;
    let (change, undo) = traced?;
    let mut faces = BTreeMap::new();
    for (k, s) in change.stretches.iter().enumerate() {
        let Stretch::Closed(points) = s else { continue };
        if twice_area(points) >= 0 {
            continue;
        }
        let Some(&top) = points.iter().max() else { continue };
        // Its cell and one ring around it (a ring wholly changed can have vertices outside the
        // window, the far ends of edges across it). A lookup refused says nothing of the face.
        let reach = index.size().cells_of(GridRect::new(top, top)).grown(1);
        if let Ok(face) = index.face_edge(top, reach) {
            faces.insert(k, face);
        }
    }
    let mut done = done;
    let extra = index.work.since(&before);
    for (to, from) in [
        (&mut done.work.lookups, extra.lookups),
        (&mut done.work.clipping, extra.clipping),
        (&mut done.work.splicing, extra.splicing),
        (&mut done.work.depth, extra.depth),
    ] {
        add(to, from);
    }
    Ok(RestrictedEdit { done, change, undo, faces })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The closing's checks are counted in `u64`: tens of thousands of strips across a frame give
    /// products past `u32::MAX`, which a 32-bit `usize` (wasm32) cannot hold, and counts past
    /// `u64::MAX` saturate instead of wrapping. The expected values hold on every target: they
    /// are derived from the target's `usize::MAX`, which fits `u64` on 32 and 64 bits.
    #[test]
    fn the_closing_checks_are_counted_past_32_bits() {
        // 70,000 closing edges against 140,000 active ones, lengths a 32-bit target can have.
        let (closing, active, bends) = (70_000usize, 140_000usize, 4usize);
        assert_eq!(closing_checks(closing, active, bends), 70_000 * 140_000 + 2 * 70_000 * 70_000 + 4 * 140_000);
        assert!(closing_checks(closing, active, bends) > u64::from(u32::MAX));
        let most = u32::MAX as usize;
        assert_eq!(visits(most, most), u64::from(u32::MAX) * u64::from(u32::MAX));
        // The largest length the target has, times two: past 32 bits on wasm32 (it fits `u64`),
        // saturated on 64 bits.
        let largest = u64::try_from(usize::MAX).unwrap();
        assert_eq!(visits(usize::MAX, 2), largest.saturating_mul(2));
        assert!(visits(usize::MAX, 2) > u64::from(u32::MAX));
        // Saturation on every target: three times the square of the largest length is past
        // `u64::MAX` whether `usize` has 32 bits ((2³² − 1)² · 3 > 2⁶⁴) or 64.
        assert_eq!(closing_checks(most, most, most), u64::MAX);
        assert_eq!(closing_checks(usize::MAX, usize::MAX, 0), u64::MAX);
    }
}
