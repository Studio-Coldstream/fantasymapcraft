//! Polygon booleans on the grid: `i_overlay`'s integer engine at the grid's own scale, so the
//! same inputs give the same bits on every target (architecture §4.3). No floating point is
//! involved: inputs are grid points, intersections are snapped to the grid by the engine, and the
//! result is put in canonical form ([`crate::ring`]). Where the result's boundary passes a point
//! more than once, its edges there are paired by a rule of that point alone (`pairing`, the cell
//! index's own), not by the order the engine traced its contours in, so a ring never depends on
//! geometry far from it (plan P1b-O1b).
//!
//! An input's region is where its rings' winding number is non-zero. Before the sweep, the vertex
//! count is checked against the [`BooleanBudget`] (by counting, before anything sized by the input
//! is allocated), then every coordinate against the map's [`Limits`] and the engine's range, then
//! the pairs of edges that could cross against the budget, then the engine's working memory those
//! counts bound ([`boolean_bound`]); the operation is refused if any check fails, before any work.
//!
//! Intersection vertices are rounded to the grid, so an identity such as
//! `|A ∪ B| + |A ∩ B| = |A| + |B|` holds exactly when every crossing lies on the grid (rectilinear
//! input, for one) and within about one quantum per crossing otherwise.

use fantasymapcraft_base::Limits;
use i_overlay::core::fill_rule::FillRule;
use i_overlay::core::overlay::{IntOverlayOptions, Overlay, ShapeType};
use i_overlay::core::overlay_rule::OverlayRule;
use i_overlay::core::solver::{Precision, Solver, Strategy};
use i_overlay::i_float::int::point::IntPoint;

use crate::account::{Account, RESERVATION_REFUSED, Reserve, kept, no_reserve, reserving};
use crate::budget::{BYTES_PER_EDGE, BooleanBound, BooleanBudget, InputPoints, bound_of, edge_boxes, pairs_within, within_vertices};
use crate::grid::kernel_i32;
use crate::strips::{self, Strips};
use crate::{GeomError, GridPoint, MultiPolygon, Ring, pairing};

/// The largest coordinate magnitude, in quanta, that the boolean engine accepts: its `i32` engine
/// computes within `±2³⁰`. `base::Limits` keeps every map's extent inside it; booleans check it
/// again, so a coordinate past it is refused rather than computed wrong.
pub const KERNEL_MAX: i64 = (1 << 30) - 1;

/// A boolean operation on two regions.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BoolOp {
    /// Everything in either.
    Union,
    /// Everything in both.
    Intersection,
    /// Everything in the first and not in the second.
    Difference,
    /// Everything in exactly one.
    Xor,
}

/// The canonical result of `op` on `a` and `b`. Refused when the inputs exceed `budget`, or when
/// a coordinate is outside `limits` or the engine's range ([`KERNEL_MAX`]).
pub fn boolean(a: &MultiPolygon, b: &MultiPolygon, op: BoolOp, limits: &Limits, budget: &BooleanBudget) -> Result<MultiPolygon, GeomError> {
    boolean_with(a, b, op, limits, budget, None, &mut no_reserve)
}

/// [`boolean`], its working memory counted in `account` as it grows (the [`crate::account`]
/// module docs): the counting before the engine, a fixed size per edge, charged before it
/// allocates; the engine's bound ([`boolean_bound`]) before it runs; and once it has ended, refused
/// or not, only the result, which the caller then holds. Refused past the account's cap with
/// [`GeomError::TooMuchMemory`] before the allocation it was for, besides [`boolean`]'s refusals.
/// The same result as [`boolean`] within the cap.
pub fn boolean_counted(
    a: &MultiPolygon,
    b: &MultiPolygon,
    op: BoolOp,
    limits: &Limits,
    budget: &BooleanBudget,
    account: &mut Account,
) -> Result<MultiPolygon, GeomError> {
    kept(account, |account| boolean_with(a, b, op, limits, budget, Some(account), &mut no_reserve))
}

/// [`boolean_counted`], telling `reserve` the estimate of the vertices it gives
/// ([`BooleanBound::vertex_estimate`] of [`boolean_bound`], the same number) once its bound is
/// counted and charged, before its engine runs; refused with `reserve`'s error where it refuses,
/// nothing of the operation left counted. For a caller that reserves the result's size from that
/// estimate first: the bound is counted once, in the account, not once more before it uncounted.
pub fn boolean_counted_reserving<E: From<GeomError>>(
    a: &MultiPolygon,
    b: &MultiPolygon,
    op: BoolOp,
    limits: &Limits,
    budget: &BooleanBudget,
    account: &mut Account,
    reserve: impl FnOnce(u64) -> Result<(), E>,
) -> Result<MultiPolygon, E> {
    reserving(reserve, |hook| kept(account, |account| boolean_with(a, b, op, limits, budget, Some(account), hook)))
}

fn boolean_with(
    a: &MultiPolygon,
    b: &MultiPolygon,
    op: BoolOp,
    limits: &Limits,
    budget: &BooleanBudget,
    mut account: Option<&mut Account>,
    reserve: Reserve<'_>,
) -> Result<MultiPolygon, GeomError> {
    let rule = match op {
        BoolOp::Union => OverlayRule::Union,
        BoolOp::Intersection => OverlayRule::Intersect,
        BoolOp::Difference => OverlayRule::Difference,
        BoolOp::Xor => OverlayRule::Xor,
    };
    within_vertices(a.rings().chain(b.rings()).map(Ring::points), budget)?;
    if let Some(account) = account.as_deref_mut() {
        account.charge(ring_lists(a.rings().count().saturating_add(b.rings().count())))?;
    }
    let a: Vec<&[GridPoint]> = a.rings().map(Ring::points).collect();
    let b: Vec<&[GridPoint]> = b.rings().map(Ring::points).collect();
    run(&[(a, ShapeType::Subject), (b, ShapeType::Clip)], rule, limits, budget, account, reserve)
}

/// The bytes of the lists of `rings` loops an operation hands the engine: a slice each, a list up
/// to twice as long as it holds.
fn ring_lists(rings: usize) -> u64 {
    u64::try_from(rings).unwrap_or(u64::MAX).saturating_mul(2 * size_of::<&[GridPoint]>() as u64)
}

/// The bound on the working memory [`boolean`] needs for `a` and `b`, whatever the operation,
/// counted as [`boolean`] counts it before its sweep (`budget`'s module docs): a caller can reserve
/// it first. Refused as [`boolean`] refuses past the vertex and pair caps; `budget.max_bytes` is
/// not applied (it is what the bound is compared with). Coordinates are not checked.
pub fn boolean_bound(a: &MultiPolygon, b: &MultiPolygon, budget: &BooleanBudget) -> Result<BooleanBound, GeomError> {
    within_vertices(a.rings().chain(b.rings()).map(Ring::points), budget)?;
    let a: Vec<&[GridPoint]> = a.rings().map(Ring::points).collect();
    let b: Vec<&[GridPoint]> = b.rings().map(Ring::points).collect();
    bound(&[a.as_slice(), b.as_slice()], budget)
}

/// [`boolean_bound`] for [`MultiPolygon::from_loops`] of `loops`.
pub fn loops_bound<L: AsRef<[GridPoint]>>(loops: &[L], budget: &BooleanBudget) -> Result<BooleanBound, GeomError> {
    within_vertices(loops.iter().map(AsRef::as_ref), budget)?;
    let loops: Vec<&[GridPoint]> = loops.iter().map(AsRef::as_ref).collect();
    bound(&[loops.as_slice()], budget)
}

/// The bound of `operands`, refused past the pair cap; the vertex cap is checked by the caller.
/// Its counting allocates up to about 200 B an edge before it returns, which no caller has reserved
/// yet: it is within the edge term (`BYTES_PER_EDGE`), which a caller reserves first (#271b).
fn bound(operands: &[&[&[GridPoint]]], budget: &BooleanBudget) -> Result<BooleanBound, GeomError> {
    let boxes = edge_boxes(operands.iter().flat_map(|o| o.iter().copied()));
    pairs_within(&boxes, budget)?;
    let edges = u64::try_from(boxes.len()).unwrap_or(u64::MAX);
    drop(boxes);
    Ok(bound_of(operands, edges, InputPoints::DropCollinear, u64::MAX))
}

impl MultiPolygon {
    /// The region where the winding number of `loops` is non-zero, in canonical form. A loop is
    /// any closed polyline (it closes from its last point back to its first): loops that cross
    /// themselves or each other are resolved, nested ones become holes and islands, and loops
    /// that enclose nothing add nothing. [`Ring`]s are loops too. Refused like [`boolean`].
    pub fn from_loops<L: AsRef<[GridPoint]>>(loops: &[L], limits: &Limits, budget: &BooleanBudget) -> Result<Self, GeomError> {
        within_vertices(loops.iter().map(AsRef::as_ref), budget)?;
        run(&[(loops.iter().map(AsRef::as_ref).collect(), ShapeType::Subject)], OverlayRule::Subject, limits, budget, None, &mut no_reserve)
    }

    /// [`MultiPolygon::from_loops`], its working memory counted in `account` as
    /// [`boolean_counted`] counts a boolean's: the same result within the cap, refused past it
    /// before the allocation it was for. `loops` are the caller's, not charged here.
    pub fn from_loops_counted<L: AsRef<[GridPoint]>>(loops: &[L], limits: &Limits, budget: &BooleanBudget, account: &mut Account) -> Result<Self, GeomError> {
        from_loops_with(loops, limits, budget, account, &mut no_reserve)
    }

    /// [`MultiPolygon::from_loops_counted`], telling `reserve` the estimate of the vertices it
    /// gives ([`loops_bound`]'s) before its engine runs, as [`boolean_counted_reserving`] does.
    pub fn from_loops_counted_reserving<L: AsRef<[GridPoint]>, E: From<GeomError>>(
        loops: &[L],
        limits: &Limits,
        budget: &BooleanBudget,
        account: &mut Account,
        reserve: impl FnOnce(u64) -> Result<(), E>,
    ) -> Result<Self, E> {
        reserving(reserve, |hook| from_loops_with(loops, limits, budget, account, hook))
    }

    /// [`MultiPolygon::from_loops_counted_reserving`] of many loops with short edges, made strip by strip on up to `workers`
    /// threads (`src/strips.rs`): the same region, in less memory, and the same one, or the same refusal, however many there
    /// are. `budget` is each strip's, so loops too many for one operation can still be made. What `reserve` is told is the
    /// loops' points. Loops of too few points or too long edges are made at once, as are
    /// those whose strips do not agree. The points a straight line goes on through are taken out of `loops`.
    pub fn from_loops_beside<E: From<GeomError>>(
        loops: &mut [Vec<GridPoint>],
        limits: &Limits,
        budget: &BooleanBudget,
        account: &mut Account,
        workers: usize,
        reserve: impl FnOnce(u64) -> Result<(), E>,
    ) -> Result<Self, E> {
        reserve(loops.iter().map(|l| u64::try_from(l.len()).unwrap_or(u64::MAX)).fold(0, u64::saturating_add))?;
        Ok(match strips::from_loops(loops, limits, budget, account, workers)? {
            Strips::Made(region) => region,
            Strips::AtOnce => from_loops_with(loops, limits, budget, account, &mut no_reserve)?,
        })
    }
}

/// [`MultiPolygon::from_loops_counted`], its estimate told to `reserve`.
fn from_loops_with<L: AsRef<[GridPoint]>>(
    loops: &[L],
    limits: &Limits,
    budget: &BooleanBudget,
    account: &mut Account,
    reserve: Reserve<'_>,
) -> Result<MultiPolygon, GeomError> {
    kept(account, |account| {
        within_vertices(loops.iter().map(AsRef::as_ref), budget)?;
        account.charge(ring_lists(loops.len()))?;
        run(&[(loops.iter().map(AsRef::as_ref).collect(), ShapeType::Subject)], OverlayRule::Subject, limits, budget, Some(account), reserve)
    })
}

impl AsRef<[GridPoint]> for Ring {
    fn as_ref(&self) -> &[GridPoint] {
        self.points()
    }
}

/// Single-threaded, so the engine's work never depends on scheduling. The whole-ring path and
/// the restricted one ([`crate::restricted`]) use the same solver.
const SOLVER: Solver = Solver { strategy: Strategy::Auto, precision: Precision::HIGH, multithreading: None };

fn run(
    inputs: &[(Vec<&[GridPoint]>, ShapeType)],
    rule: OverlayRule,
    limits: &Limits,
    budget: &BooleanBudget,
    account: Option<&mut Account>,
    reserve: Reserve<'_>,
) -> Result<MultiPolygon, GeomError> {
    let (polygons, _) = pairing::polygons(engine_shapes(inputs, rule, limits, budget, account, reserve)?, limits, budget)?;
    Ok(MultiPolygon::new(polygons))
}

/// The engine's shapes for `inputs`, checked as [`boolean`] checks them: each an outer contour,
/// then its holes, wound as the map's canonical rings are, straight-through vertices kept. With
/// `account`, the counting and the engine's bound are charged to it before they allocate and left
/// charged: the bound covers the shapes and what the caller makes of them, so the caller lets it go
/// once it is done with them; then `reserve` is told the estimate of the result's vertices
/// ([`checked_bound`]).
pub(crate) fn engine_shapes(
    inputs: &[(Vec<&[GridPoint]>, ShapeType)],
    rule: OverlayRule,
    limits: &Limits,
    budget: &BooleanBudget,
    account: Option<&mut Account>,
    reserve: Reserve<'_>,
) -> Result<Vec<Vec<Vec<GridPoint>>>, GeomError> {
    let loops = || inputs.iter().flat_map(|(loops, _)| loops.iter().copied());
    for &p in loops().flatten() {
        p.check(limits)?;
        for c in [p.x, p.y] {
            if !(-KERNEL_MAX..=KERNEL_MAX).contains(&c) {
                return Err(GeomError::OutsideKernel { value: c });
            }
        }
    }
    let operands: Vec<&[&[GridPoint]]> = inputs.iter().map(|(loops, _)| loops.as_slice()).collect();
    let edges = checked_bound(&operands, InputPoints::DropCollinear, budget, account, reserve)?;
    // Straight-through vertices are kept, so every point the result's boundary passes more than
    // once is a vertex of every pass, for the pairing rule; canonical rings drop the rest.
    let options = IntOverlayOptions { preserve_output_collinear: true, ..IntOverlayOptions::default() };
    let mut overlay = Overlay::<i32>::new_custom(edges, options, SOLVER);
    for (loops, shape_type) in inputs {
        for l in loops {
            // Every coordinate was checked against KERNEL_MAX, which fits in an i32.
            let contour: Vec<IntPoint<i32>> =
                l.iter().map(|p| IntPoint::new(i32::try_from(p.x).unwrap_or_default(), i32::try_from(p.y).unwrap_or_default())).collect();
            overlay.add_contour(&contour, *shape_type);
        }
    }
    let shapes = overlay.overlay(rule, FillRule::NonZero);
    // The engine winds outer contours counter-clockwise with `y` up, which is clockwise as the map
    // is seen: reversed, every contour has its land on the side canonical rings have it.
    let back = |contour: Vec<IntPoint<i32>>| contour.into_iter().rev().map(|p| GridPoint::new(p.x.into(), p.y.into())).collect::<Vec<_>>();
    Ok(shapes.into_iter().map(|shape| shape.into_iter().map(back).collect()).collect())
}

/// The pairs of `operands`' edges checked against the budget, then, under a byte cap, the working
/// memory they bound ([`boolean_bound`]; without one, nothing is counted, so callers that set none
/// pay nothing for it); the number of edges, for the engine's capacity. The edges' bounds are freed
/// here, before the engine allocates.
///
/// With `account`, the bound is counted whatever the cap: its edge term, which holds the counting's
/// own buffers (the edges' bounds, the segments and the sweeps), charged before they are made, then
/// the rest of it before the engine runs, all left charged for the caller to let go
/// ([`engine_shapes`]); then `reserve` is told the bound's [`BooleanBound::vertex_estimate`],
/// which is [`boolean_bound`]'s: a bound whose near misses were counted no further (past the
/// account's room, `sweep_within`) is past that room, so refused before it.
fn checked_bound(
    operands: &[&[&[GridPoint]]],
    points: InputPoints,
    budget: &BooleanBudget,
    account: Option<&mut Account>,
    reserve: Reserve<'_>,
) -> Result<usize, GeomError> {
    if let Some(account) = account {
        // A loop of one vertex is one edge, as `edge_boxes` makes it.
        let edges = operands.iter().flat_map(|o| o.iter()).map(|l| u64::try_from(l.len()).unwrap_or(u64::MAX)).fold(0, u64::saturating_add);
        let counting = BYTES_PER_EDGE.saturating_mul(edges);
        account.charge(counting)?;
        let boxes = edge_boxes(operands.iter().flat_map(|o| o.iter().copied()));
        pairs_within(&boxes, budget)?;
        drop(boxes);
        let bound = bound_of(operands, edges, points, budget.max_bytes.min(counting.saturating_add(account.room())));
        if budget.max_bytes != u64::MAX {
            bound.within(budget)?;
        }
        account.charge(bound.bytes().saturating_sub(counting))?;
        if !reserve(bound.vertex_estimate()) {
            return Err(RESERVATION_REFUSED);
        }
        return Ok(usize::try_from(edges).unwrap_or(usize::MAX));
    }
    let boxes = edge_boxes(operands.iter().flat_map(|o| o.iter().copied()));
    pairs_within(&boxes, budget)?;
    let edges = boxes.len();
    drop(boxes);
    if budget.max_bytes != u64::MAX {
        bound_of(operands, u64::try_from(edges).unwrap_or(u64::MAX), points, budget.max_bytes).within(budget)?;
    }
    Ok(edges)
}

/// The engine on loops that are not canonical rings, for the restricted path
/// ([`crate::restricted`]): `subject` are closed walks made of whole edges of a region and of
/// closing edges, `clip` the rings of the other operand. It returns every contour of the result
/// with whether it is a hole, **keeping straight-through vertices** on both sides of the engine, so
/// the caller can tell which edges are the closing ones before it cleans the rest. Coordinates are
/// checked against the engine's range only (the closing edges may lie past the map's edge; the
/// caller checks the real ones against [`Limits`]); the budget is checked as [`boolean`] does.
pub(crate) fn overlay_loops(
    subject: &[Vec<GridPoint>],
    clip: &[&[GridPoint]],
    op: BoolOp,
    budget: &BooleanBudget,
) -> Result<Vec<(bool, Vec<GridPoint>)>, GeomError> {
    let rule = match op {
        BoolOp::Union => OverlayRule::Union,
        BoolOp::Intersection => OverlayRule::Intersect,
        BoolOp::Difference => OverlayRule::Difference,
        BoolOp::Xor => OverlayRule::Xor,
    };
    let loops = || subject.iter().map(Vec::as_slice).chain(clip.iter().copied());
    within_vertices(loops(), budget)?;
    for &p in loops().flatten() {
        for c in [p.x, p.y] {
            if !(-KERNEL_MAX..=KERNEL_MAX).contains(&c) {
                return Err(GeomError::OutsideKernel { value: c });
            }
        }
    }
    let subject: Vec<&[GridPoint]> = subject.iter().map(Vec::as_slice).collect();
    let edges = checked_bound(&[subject.as_slice(), clip], InputPoints::KeepCollinear, budget, None, &mut no_reserve)?;
    let mut overlay = Overlay::<i32>::new_custom(edges, IntOverlayOptions::keep_all_points(), SOLVER);
    for (l, shape_type) in subject.iter().map(|l| (*l, ShapeType::Subject)).chain(clip.iter().map(|l| (*l, ShapeType::Clip))) {
        let contour: Vec<IntPoint<i32>> = l.iter().map(|p| IntPoint::new(kernel_i32(p.x), kernel_i32(p.y))).collect();
        overlay.add_contour(&contour, shape_type);
    }
    let shapes = overlay.overlay(rule, FillRule::NonZero);
    let back = |contour: Vec<IntPoint<i32>>| contour.into_iter().map(|p| GridPoint::new(p.x.into(), p.y.into())).collect::<Vec<_>>();
    Ok(shapes.into_iter().flat_map(|shape| shape.into_iter().enumerate().map(move |(i, contour)| (i > 0, back(contour)))).collect())
}
