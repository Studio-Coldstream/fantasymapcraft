//! A region grown by a distance with round joins: a label's halo, and any other band round a
//! shape. `i_overlay`'s integer outline (the engine under [`crate::boolean()`]), in its integer
//! arithmetic mode, so the points are the same on every target; its arcs are stepped finely enough
//! that no chord cuts more than the tolerance inside the round, and the result is resolved into a
//! canonical region.

use fantasymapcraft_base::canon::to_grid;
use fantasymapcraft_base::{Limits, Mu, QUANTA_PER_MU};
use i_overlay::i_float::int::angle::Angle;
use i_overlay::i_float::int::point::IntPoint;
use i_overlay::i_float::int::unit_vector::UnitIntVector;
use i_overlay::i_float::int::vector::IntVector;
use i_overlay::mesh::int::arc::{ArcBuilder, ArcDirection, ArcOptions};
use i_overlay::mesh::int::outline::offset::IntOutlineOffset;
use i_overlay::mesh::int::style::{IntLineJoin, IntOutlineStyle};

use crate::account::{Account, RESERVATION_REFUSED, Reserve, kept, no_reserve, reserving};
use crate::budget::{BYTES_PER_EDGE, BooleanBound, FRAGMENT_MIN_SEGMENTS, Segment, pairs_within, segments_bound, weighted_pairs};
use crate::{BooleanBudget, GeomError, GridPoint, GridRect, KERNEL_MAX, MultiPolygon};

/// `region` grown by `by` (round joins), its rounds within `tolerance` of true circles.
///
/// Refused when `by` is not finite and non-negative, the tolerance is not finite and positive, the
/// region, or the points its round corners would add (counted as the engine will go round each,
/// the long way too where its rounded offset points pass each other, #488), has more vertices
/// than `budget` allows, or its grown edges and corners could cross in more pairs than it allows
/// (a round taken the long way counted as its segments), or the outline's working memory could
/// pass `budget.max_outline_bytes` ([`grow_bound`]; all checked before the engine runs), a grown
/// coordinate would leave the engine's range or `limits`, or the result is over budget (the one
/// union after the outline, of its loops and the triangles that close its notches at nearly
/// straight concave corners, #481, `budget.max_bytes` included). `by` of less than half a quantum
/// gives the region back unchanged.
pub fn grow(region: &MultiPolygon, by: Mu, tolerance: Mu, limits: &Limits, budget: &BooleanBudget) -> Result<MultiPolygon, GeomError> {
    grow_with(region, by, tolerance, limits, budget, None, &mut no_reserve)
}

/// [`grow`], its working memory counted in `account` as it grows (the [`crate::account`] module
/// docs): the checks before the engine, a fixed size per vertex of the region
/// ([`BYTES_PER_GROWN_VERTEX`]), charged before they allocate; the counting of the outline's own
/// segments, a fixed size per segment ([`crate::BYTES_PER_EDGE`]), before it; the outline's working
/// memory by its own bound (below) before the engine runs; the outline's loops by their size before
/// they are made; then the union of them as [`crate::MultiPolygon::from_loops_counted`] counts it;
/// and once it has ended, refused or not, only the result, which the caller then holds. Refused
/// past the account's cap with [`GeomError::TooMuchMemory`] before the allocation it was for,
/// besides [`grow`]'s refusals. The same result as [`grow`] within the cap.
///
/// **The outline's bound.** [`grow_bound`] bounds the outline's segments by the corners' boxes,
/// unweighted by where they lie, and is hundreds of times what it uses. Here the segments
/// themselves are made first, as the engine makes them on the contours it is given (each edge's
/// offset, each concave corner's two segments down to the corner and back, and each convex
/// corner's round from the engine's own integer arc, `ArcBuilder`, at the step it is given): the
/// engine's outline then works one path at a time in an overlay of that path's segments, gathering
/// what each leaves into a last overlay of them all, whose split it runs once they are in. So its
/// working memory is the larger of: a path's overlay (a boolean's bound of its segments,
/// [`crate::boolean_bound`]'s counting on them, the largest path's) beside what the paths before
/// left ([`OUTLINE_BYTES_PER_PIECE`] for every segment and mark of them all); and the last
/// overlay's, whose segments are the pieces of all the paths' segments (each segment and each mark
/// of all of them together, counted at [`crate::BYTES_PER_EDGE`]), whose crossings are those of the
/// pieces of different paths (within the marks of all of them, and their near misses), and whose
/// fragments are at most the segments' and one more for each piece. Each is counted with the
/// constants of a boolean's bound, whose working memory is the engine's same overlay; the margin
/// is measured (`testkit`'s `geom_memory`), as the boolean constants' are.
pub fn grow_counted(
    region: &MultiPolygon,
    by: Mu,
    tolerance: Mu,
    limits: &Limits,
    budget: &BooleanBudget,
    account: &mut Account,
) -> Result<MultiPolygon, GeomError> {
    kept(account, |account| grow_with(region, by, tolerance, limits, budget, Some(account), &mut no_reserve))
}

/// [`grow_counted`], telling `reserve` the estimate of the vertices it gives ([`grow_vertex_estimate`]'s,
/// the same number) once its checks before the engine have run, counted in the account, and before
/// the engine runs; refused with `reserve`'s error where it refuses, nothing of the grow left
/// counted. For a caller that reserves the result's size from that estimate first: the checks are
/// counted once, in the account, not once more before it uncounted.
pub fn grow_counted_reserving<E: From<GeomError>>(
    region: &MultiPolygon,
    by: Mu,
    tolerance: Mu,
    limits: &Limits,
    budget: &BooleanBudget,
    account: &mut Account,
    reserve: impl FnOnce(u64) -> Result<(), E>,
) -> Result<MultiPolygon, E> {
    reserving(reserve, |hook| kept(account, |account| grow_with(region, by, tolerance, limits, budget, Some(account), hook)))
}

/// What [`grow_counted`] charges for each vertex of the region while [`grow`]'s checks run before
/// the engine (the engine's contours, each ring's segments and their offsets, each corner's count,
/// the grown boxes and their weights, and the pair sweeps over them), and again while it finds the
/// notches after it; measured at under half of it on the memory corpus.
pub const BYTES_PER_GROWN_VERTEX: u64 = 512;

/// What [`grow_counted`] charges, in the outline's bound, for each segment and mark of the outline
/// while a path's overlay works beside what the paths before it left: the segments those paths'
/// contours added to the last overlay (24 B, their list up to twice as long), the path's own
/// segments (the same) and the contours it leaves (8 B a point), with room.
pub const OUTLINE_BYTES_PER_PIECE: u64 = 128;

fn grow_with(
    region: &MultiPolygon,
    by: Mu,
    tolerance: Mu,
    limits: &Limits,
    budget: &BooleanBudget,
    mut account: Option<&mut Account>,
    reserve: Reserve<'_>,
) -> Result<MultiPolygon, GeomError> {
    let cap = budget.max_outline_bytes;
    let vertices = region.rings().map(|r| u64::try_from(r.points().len()).unwrap_or(u64::MAX)).fold(0, u64::saturating_add);
    let before = account.as_deref().map_or(0, Account::held);
    if let Some(account) = account.as_deref_mut() {
        account.charge(BYTES_PER_GROWN_VERTEX.saturating_mul(vertices))?;
    }
    // With an account, the pairs are counted for the caller's reservation too.
    let prepared = prepare(region, by, tolerance, budget, cap != u64::MAX || account.is_some())?;
    if account.is_some() && !reserve(estimate(prepared.as_ref(), vertices)) {
        return Err(RESERVATION_REFUSED);
    }
    let Some(prepared) = prepared else {
        // Copied while the checks' charge still covers it.
        let same = region.clone();
        if let Some(account) = account {
            account.back_to(before);
        }
        return Ok(same);
    };
    if cap != u64::MAX {
        let needed = prepared.bytes();
        if needed > cap {
            return Err(GeomError::TooMuchMemory { needed, cap });
        }
    }
    let Prepared { r, t, contours, segments, .. } = prepared;
    let contours = contours?;
    let options = ArcOptions { max_step: step(r as f64, t).1, rotation_precision: 32 };
    let style = IntOutlineStyle::new(i32::try_from(r).unwrap_or(i32::MAX)).line_join(IntLineJoin::Round(options));
    contours.validate_outline(&style).map_err(|_| GeomError::OutsideKernel { value: KERNEL_MAX })?;
    // What stays held through the engine: the contours it is given.
    let given = contours.iter().map(|c| points_bytes(c.capacity(), size_of::<IntPoint<i32>>())).fold(vec_bytes(contours.capacity()), u64::saturating_add);
    if let Some(account) = account.as_deref_mut() {
        account.back_to(before);
        account.charge(given)?;
        let counting = BYTES_PER_EDGE.saturating_mul(segments);
        account.charge(counting)?;
        let bound = outline_bound(&contours, style.outer_offset, options, segments, counting.saturating_add(account.room()));
        account.release(counting);
        account.charge(bound)?;
    }
    let shapes = contours.outline(&style).map_err(|_| GeomError::OutsideKernel { value: KERNEL_MAX })?;
    let points = shapes.iter().flatten().map(Vec::len).fold(0usize, usize::saturating_add);
    let held =
        shapes.iter().map(|s| s.iter().map(|c| points_bytes(c.capacity(), size_of::<IntPoint<i32>>())).fold(vec_bytes(s.capacity()), u64::saturating_add));
    let held = held.fold(vec_bytes(shapes.capacity()), u64::saturating_add);
    let contours_out = shapes.iter().map(Vec::len).fold(0usize, usize::saturating_add);
    if let Some(account) = account.as_deref_mut() {
        // The engine is done: its output stays, and the loops are made of it (a list up to twice as
        // long as it holds, for the notches it takes after).
        account.back_to(before.saturating_add(given));
        account.charge(held)?;
        account.charge(points_bytes(points, size_of::<GridPoint>()).saturating_add(vec_bytes(contours_out).saturating_mul(2)))?;
    }
    let loops: Vec<Vec<GridPoint>> = shapes.into_iter().flatten().map(|c| c.into_iter().map(|p| GridPoint::new(p.x.into(), p.y.into())).collect()).collect();
    if let Some(account) = account.as_deref_mut() {
        account.release(held);
        account.charge(BYTES_PER_GROWN_VERTEX.saturating_mul(vertices))?;
    }
    // Each notch's triangle is wound as the engine's outer contours are, so the non-zero rule
    // takes it in with them in one pass, a union.
    let mut loops = loops;
    let notches = notches(&contours, style.outer_offset);
    drop(contours);
    if let Some(account) = account.as_deref_mut() {
        account.release(BYTES_PER_GROWN_VERTEX.saturating_mul(vertices).saturating_add(given));
        let each = points_bytes(3, size_of::<GridPoint>()).saturating_add(vec_bytes(2));
        account.charge(each.saturating_mul(u64::try_from(notches.len()).unwrap_or(u64::MAX)))?;
    }
    loops.extend(notches.into_iter().map(Vec::from));
    match account {
        Some(account) => MultiPolygon::from_loops_counted(&loops, limits, budget, account),
        None => MultiPolygon::from_loops(&loops, limits, budget),
    }
}

/// The bytes of `count` items of `size` bytes.
fn points_bytes(count: usize, size: usize) -> u64 {
    u64::try_from(count).unwrap_or(u64::MAX).saturating_mul(u64::try_from(size).unwrap_or(u64::MAX))
}

/// The bytes of a list's `count` entries that are lists themselves.
fn vec_bytes(count: usize) -> u64 {
    points_bytes(count, size_of::<Vec<GridPoint>>())
}

/// The bound of the working memory of the engine's outline of `contours` at `offset` with round
/// joins of `options` ([`grow_counted`]'s docs), counting at most `segments` segments, its near
/// misses' list kept within `room` bytes; `u64::MAX` where it cannot be counted.
fn outline_bound(contours: &[Vec<IntPoint<i32>>], offset: i32, options: ArcOptions, segments: u64, room: u64) -> u64 {
    let mut arc = ArcBuilder::<i32>::new(options);
    let mut all: Vec<Segment> = Vec::with_capacity(usize::try_from(segments).unwrap_or(0));
    let mut paths = Vec::with_capacity(contours.len());
    for contour in contours {
        let start = all.len();
        outline_segments(contour, offset, &mut arc, &mut all);
        paths.push(start..all.len());
    }
    let n = u64::try_from(all.len()).unwrap_or(u64::MAX);
    let whole = segments_bound(&all, n, room);
    let largest = match paths.as_slice() {
        [_] => whole.bytes(),
        _ => paths
            .iter()
            .filter_map(|p| all.get(p.clone()))
            .map(|s| segments_bound(s, u64::try_from(s.len()).unwrap_or(u64::MAX), room).bytes())
            .max()
            .unwrap_or(0),
    };
    let pieces = n.saturating_add(whole.marks);
    let beside = largest.saturating_add(OUTLINE_BYTES_PER_PIECE.saturating_mul(pieces));
    let last = BooleanBound { edges: pieces, fragments: whole.fragments.saturating_add(whole.marks), ..whole }.bytes();
    beside.max(last)
}

/// The segments the engine's outline makes of `contour` at the positive `offset` (`i_overlay`
/// 9.2.0's `OutlineBuilder::build`, its round `Join::add` with `arc`), pushed onto `out`: each
/// segment's offset edge, and at each corner, where it is concave, the segments down to the corner
/// and back up, and where it is convex and its offset points differ, the round from the end of
/// the edge in to the start of the edge out, by the engine's own arc's directions scaled by the
/// offset (or one straight segment where either is not a direction). Zero-length segments are not
/// made, as the engine makes none.
fn outline_segments(contour: &[IntPoint<i32>], offset: i32, arc: &mut ArcBuilder<i32>, out: &mut Vec<Segment>) {
    // The engine leaves out a path of fewer than three points or no area.
    let area =
        contour.iter().zip(contour.iter().cycle().skip(1)).fold(0i128, |a, (p, q)| a + i128::from(p.x) * i128::from(q.y) - i128::from(q.x) * i128::from(p.y));
    if contour.len() < 3 || area == 0 {
        return;
    }
    let grid = |p: IntPoint<i32>| GridPoint::new(p.x.into(), p.y.into());
    let mut push = |a: IntPoint<i32>, b: IntPoint<i32>| {
        if a != b {
            out.push(Segment::new(0, grid(a), grid(b)));
        }
    };
    let sections = sections(contour, offset);
    for s in &sections {
        push(s.a_top, s.b_top);
    }
    for (previous, next, cross) in joins(&sections, offset) {
        if cross.is_some() {
            push(previous.b_top, previous.b);
            push(next.a, next.a_top);
            continue;
        }
        if previous.b_top == next.a_top {
            continue;
        }
        let center = previous.b;
        let (Some(from), Some(to)) = (direction(previous.b_top - center), direction(next.a_top - center)) else {
            push(previous.b_top, next.a_top);
            continue;
        };
        let mut last = previous.b_top;
        for d in arc.build(from, to, ArcDirection::Counterclockwise) {
            let v = d.scale(offset);
            let at = |c: i32, d: i64| i32::try_from(i64::from(c) + d).unwrap_or_default();
            let p = IntPoint::new(at(center.x, v.x), at(center.y, v.y));
            push(last, p);
            last = p;
        }
        push(last, next.a_top);
    }
}

/// The contours the engine is given: each ring's points, which with the distance `r` must lie
/// within the engine's range, in the engine's winding.
fn contours(region: &MultiPolygon, r: i64) -> Result<Vec<Vec<IntPoint<i32>>>, GeomError> {
    let mut contours: Vec<Vec<IntPoint<i32>>> = Vec::with_capacity(region.rings().count());
    for ring in region.rings() {
        let mut contour = Vec::with_capacity(ring.points().len());
        for p in ring.points() {
            for c in [p.x, p.y] {
                if c.saturating_abs().saturating_add(r) > KERNEL_MAX {
                    return Err(GeomError::OutsideKernel { value: c.saturating_abs().saturating_add(r) });
                }
            }
            // Within ±KERNEL_MAX, which fits an i32.
            contour.push(IntPoint::new(i32::try_from(p.x).unwrap_or_default(), i32::try_from(p.y).unwrap_or_default()));
        }
        // The engine winds an outer contour the other way from our counter-clockwise rings as the
        // map sees them (y down).
        contour.reverse();
        contours.push(contour);
    }
    Ok(contours)
}

/// How far short of the step asked for the engine's integer arcs (`ArcBuilder`, `i_overlay`
/// 9.2.0) may step, in binary angle (2³² to the turn): it reserves `2 · 4 · 1537 + 2 · 32` =
/// 12,360 units for the rounding of its rotations, its request loses at most one more to its
/// precision (full, 32 bits, for [`grow`]), and its rotation's angle lies within 5 of the request.
/// 2¹⁴ is more than their sum, and less than a 256th of the finest step.
const ARC_RESERVE: u32 = 1 << 14;

/// The segments the engine's round join adds at each convex corner of `contour`, at most, with
/// the index of the corner in `contour`, for the positive `offset` [`grow`] gives it.
///
/// The join runs round the corner from the end of the offset of the edge in, `b_top`, to the start
/// of the offset of the edge out, `a_top`, counter-clockwise in the engine's frame, one segment
/// for each step of its arc and one more (`Join::add`). Each offset point is rounded to the grid
/// from a direction normalised to about 14 bits (#481), so at a nearly straight convex corner the
/// two points can pass each other, and the arc from one to the other is then nearly a full turn,
/// not the corner's own small turn: the engine draws a whole circle round the corner (#488). The
/// sweep is measured here as the engine measures it (`Angle::between` on the two directions, made
/// as it makes them), and the arc's steps counted at the step asked for less [`ARC_RESERVE`]: the
/// engine's points are at most the sweep over that, its segments one more, and one is spared.
fn rounds(contour: &[IntPoint<i32>], offset: i32, step: Angle) -> Vec<(usize, u64)> {
    let step = u64::from(step.bits().saturating_sub(ARC_RESERVE).max(1));
    let sections = sections(contour, offset);
    let mut rounds = Vec::new();
    for (previous, next, cross) in joins(&sections, offset) {
        if cross.is_some() || previous.b_top == next.a_top {
            continue;
        }
        let corner = previous.b;
        let from = direction(previous.b_top - corner);
        let to = direction(next.a_top - corner);
        let segments = match (from, to) {
            (Some(from), Some(to)) => u64::from(Angle::between(from, to).bits()) / step + 2,
            _ => 1,
        };
        rounds.push((previous.at, segments));
    }
    rounds
}

/// `v`'s direction, normalised as the engine normalises it (`i_overlay` 9.2.0's `direction`): the
/// axis directions exactly.
fn direction(v: IntVector<i32>) -> Option<UnitIntVector<i32>> {
    if v.x == 0 {
        IntVector::<i32>::new(0, v.y.signum()).fast_normalize()
    } else if v.y == 0 {
        IntVector::<i32>::new(v.x.signum(), 0).fast_normalize()
    } else {
        v.fast_normalize()
    }
}

/// The notches the engine's outline leaves open at nearly straight concave corners (#481), each
/// as the triangle that closes it.
///
/// At a concave corner the engine runs from the end of the offset of the edge in, `b_top`, down to
/// the corner itself and back up to the start of the offset of the edge out, `a_top`: where the
/// two offset edges cross, that excursion folds into the band (wound the way the contour is) and
/// adds nothing. Each offset point is rounded to the grid from a direction normalised to about 14
/// bits, so at a corner that turns by less than that the two points can pass each other: the
/// offset edges no longer cross, the excursion is wound against the contour, and the outline has a
/// notch in to the corner, a sliver as long as the distance, whose tip lies on the region itself.
/// The notch is the triangle `b_top`, corner, `a_top`, which closes it exactly. Each offset point
/// lies within `r + √½` quanta of the corner (`r` scaled by a direction of length at most one,
/// each coordinate rounded), and that disc round the corner is convex, so the whole triangle lies
/// within the region grown by `r` with that rounding allowance: closing a notch never grows the
/// region past its distance.
///
/// The engine's own steps are repeated here, with its own integer functions, on the contours it
/// was given: its run of distinct segments (repeated points and points straight through dropped,
/// `i_overlay` 9.2.0's `UniqueSegmentsIter`), each segment's offset edge (`OffsetSection`), and
/// its test of which corners are concave (`OutlineBuilder::feed_join`). A notch is open where the
/// triangle `b_top`, corner, `a_top` turns against the corner's turn: the excursion folds into the
/// band only when the two agree. Integers throughout, so the result is the same on every target.
fn notches(contours: &[Vec<IntPoint<i32>>], offset: i32) -> Vec<[GridPoint; 3]> {
    let mut notches = Vec::new();
    for contour in contours {
        if contour.len() < 3 {
            continue;
        }
        let sections = sections(contour, offset);
        for (previous, next, cross) in joins(&sections, offset) {
            if cross.is_none() {
                continue;
            }
            let corner = previous.b;
            let wide = |p: IntPoint<i32>| (i128::from(p.x), i128::from(p.y));
            let ((bx, by), (cx, cy), (ax, ay)) = (wide(previous.b_top), wide(corner), wide(next.a_top));
            let turn = (cx - bx) * (ay - cy) - (cy - by) * (ax - cx);
            // Proper: the triangle turns as the corner does (cross > 0 here, for the positive
            // offset `grow` uses).
            if turn.signum() == -cross.unwrap_or_default().signum() {
                let g = |p: IntPoint<i32>| GridPoint::new(p.x.into(), p.y.into());
                notches.push([g(next.a_top), g(corner), g(previous.b_top)]);
            }
        }
    }
    notches
}

/// The engine's join at each corner of a contour's `sections` (its `OutlineBuilder::build`: each
/// section with the next, the last with the first), with the cross product of the two segments
/// where the corner is concave (`OutlineBuilder::feed_join`'s test; the engine joins a concave
/// corner through the corner itself) and `None` where it is convex (a round join, `Join::add`).
fn joins(sections: &[Section], offset: i32) -> impl Iterator<Item = (&Section, &Section, Option<i128>)> {
    sections.iter().zip(sections.iter().skip(1).chain(sections.first())).map(move |(previous, next)| {
        let (vi, vp) = (next.b - next.a, previous.b - previous.a);
        let cross = vi.cross_product(vp);
        let outer = if cross != 0 { (cross > 0) == (offset < 0) } else { vi.dot_product(vp) < 0 };
        (previous, next, (!outer).then_some(i128::from(cross)))
    })
}

/// The segments of a contour and their offset edges, as the engine makes them.
fn sections(contour: &[IntPoint<i32>], offset: i32) -> Vec<Section> {
    unique_segments(contour).into_iter().filter_map(|(a, b)| Section::new(a, b, offset)).collect()
}

/// A segment of a contour and its edge offset by the distance, as the engine makes it; `at` is
/// the index of its end in the contour.
struct Section {
    at: usize,
    a: IntPoint<i32>,
    b: IntPoint<i32>,
    a_top: IntPoint<i32>,
    b_top: IntPoint<i32>,
}

impl Section {
    /// `i_overlay` 9.2.0's `OffsetSection::new` with its integer maths: the segment's direction
    /// normalised (axis directions exactly), scaled by the offset and turned a quarter to the
    /// right.
    fn new((_, a): At, (at, b): At, offset: i32) -> Option<Self> {
        let scaled = direction(b - a)?.scale(offset);
        let top = |p: IntPoint<i32>| {
            let (x, y) = (i64::from(p.x) + scaled.y, i64::from(p.y) - scaled.x);
            IntPoint::new(i32::try_from(x).unwrap_or_default(), i32::try_from(y).unwrap_or_default())
        };
        Some(Self { at, a, b, a_top: top(a), b_top: top(b) })
    }
}

/// A point of a path, with its index there.
type At = (usize, IntPoint<i32>);

/// The segments of a closed `path` as `i_overlay` 9.2.0's `UniqueSegmentsIter` gives them:
/// repeated points dropped, and points the path goes straight on through (collinear, onwards).
/// Each end with its index in `path`.
fn unique_segments(path: &[IntPoint<i32>]) -> Vec<(At, At)> {
    let include = |(_, p0): At, (_, p1): At, (_, p2): At| {
        let (a, b) = (p1 - p0, p1 - p2);
        a.cross_product(b) != 0 || a.dot_product(b) > 0
    };
    let mut segments = Vec::with_capacity(path.len());
    let mut iter = path.iter().copied().enumerate();
    let Some(mut p0) = iter.next() else { return segments };
    let Some(mut p1) = iter.find(|p| p.1 != p0.1) else { return segments };
    let q0 = p0;
    for p2 in &mut iter {
        if include(p0, p1, p2) {
            (p0, p1) = (p1, p2);
            break;
        }
        p1 = p2;
    }
    for p2 in iter.chain([q0, p0]) {
        if include(p0, p1, p2) {
            segments.push((p0, p1));
            p0 = p1;
        }
        p1 = p2;
    }
    if p1.1 != p0.1 {
        segments.push((p0, p1));
    }
    segments
}

/// The bound on the working memory of [`grow`]'s outline (#271), counted as [`grow`] counts it
/// before the engine runs, against `budget.max_outline_bytes`; zero where nothing is grown.
/// Refused as [`grow`] refuses before the engine (the caps are not applied). The union of the
/// outline's loops after it, with three points for each notch it closes (#481), is bounded as a
/// boolean's ([`crate::loops_bound`]) and checked against `budget.max_bytes`.
///
/// It is far looser than a boolean's (measured: 400× to 11,000× the outline's peak, on letter-sized
/// halos and a coast), so it has a cap of its own. [`grow_counted`] counts the outline on its own
/// segments instead, before the engine runs, a few times its peak (#673), and the union after it
/// once its loops are known.
///
/// The outline makes its segments inside the engine, so they are bounded, not counted: one offset
/// segment per edge, in the edge's box grown by the distance, and at each corner at most the
/// points its round adds (the turn over the step, and three more; or the engine's own sweep over
/// the step where it goes round the long way, #488), in the corner's grown box. Two segments
/// whose bounds overlap lie in boxes that overlap, or in one box, so the pairs of segments are at
/// most the pairs of boxes that overlap weighted by the segments each holds, and the pairs within
/// a box; each makes two marks at most. Two overlays hold them at once (each path's, and all the
/// paths' results), so the bound is twice a boolean's of those counts ([`crate::boolean_bound`]'s
/// constants), every segment taken to reach every column above 32,000 segments.
pub fn grow_bound(region: &MultiPolygon, by: Mu, tolerance: Mu, budget: &BooleanBudget) -> Result<u64, GeomError> {
    Ok(prepare(region, by, tolerance, budget, true)?.map_or(0, |p| p.bytes()))
}

/// An **estimate**, not a proven bound, of how many vertices [`grow`] of `region` gives, counted
/// before its engine runs (for a caller that reserves the result's size first and charges any
/// excess after): the outline's segments, two cuts for each pair of them whose bounds overlap,
/// weighted by the segments of each corner's round (two straight segments cross once, or overlap
/// at two ends), and a notch's triangle at every vertex; the region's own vertices where nothing
/// is grown. Not proven: the union of the outline's loops that follows splits in rounds whose cuts
/// at near misses are measured, not bounded (`budget`'s module docs), and past the sweep's reading
/// cap the pairs are themselves an estimate. Refused as [`grow`] refuses before its engine runs
/// (the outline's memory cap aside); counting allocates about what [`grow`]'s own checks do.
pub fn grow_vertex_estimate(region: &MultiPolygon, by: Mu, tolerance: Mu, budget: &BooleanBudget) -> Result<u64, GeomError> {
    let vertices: u64 = region.rings().map(|r| u64::try_from(r.points().len()).unwrap_or(u64::MAX)).fold(0, u64::saturating_add);
    Ok(estimate(prepare(region, by, tolerance, budget, true)?.as_ref(), vertices))
}

/// [`grow_vertex_estimate`] of what [`prepare`] counted (its pairs counted) for a region of
/// `vertices` vertices.
fn estimate(prepared: Option<&Prepared>, vertices: u64) -> u64 {
    match prepared {
        None => vertices,
        Some(p) => p.segments.saturating_add(p.segment_pairs.saturating_mul(2)).saturating_add(vertices.saturating_mul(3)),
    }
}

/// What [`grow`] has counted before its engine runs.
struct Prepared {
    /// The distance and the tolerance, in quanta.
    r: i64,
    t: f64,
    /// The outline's segments, at most, and the pairs of them whose bounds can overlap.
    segments: u64,
    segment_pairs: u64,
    /// The segments the engine's join at each corner adds, at most, ring by ring, as the region's
    /// points are (read by the tests, which compare it with the engine's joins).
    #[cfg(test)]
    corners: Vec<u64>,
    /// The contours the engine is given, or why it cannot be.
    contours: Result<Vec<Vec<IntPoint<i32>>>, GeomError>,
}

impl Prepared {
    fn bytes(&self) -> u64 {
        let marks = self.segment_pairs.saturating_mul(2);
        let (repeats, fragments) = if self.segments > FRAGMENT_MIN_SEGMENTS {
            let all = 1u64 << ((self.segments.ilog2() >> 1) + 1);
            (marks.saturating_mul(all - 1).saturating_add(self.segment_pairs), self.segments.saturating_mul(all))
        } else {
            (0, 0)
        };
        BooleanBound { edges: self.segments, pairs: self.segment_pairs, marks, repeats, fragments, sites: 0 }.bytes().saturating_mul(2)
    }
}

/// [`grow`]'s checks before its engine runs, and its counts (the pairs of segments only with
/// `count`); `None` where nothing is grown.
fn prepare(region: &MultiPolygon, by: Mu, tolerance: Mu, budget: &BooleanBudget, count: bool) -> Result<Option<Prepared>, GeomError> {
    if !(by.0.is_finite() && by.0 >= 0.0) {
        return Err(GeomError::InvalidRadius);
    }
    let t = tolerance.0 * QUANTA_PER_MU as f64;
    if !(t.is_finite() && t > 0.0) {
        return Err(GeomError::InvalidTolerance);
    }
    let r = to_grid(by.0 * QUANTA_PER_MU as f64).ok_or(GeomError::NotOnGrid)?;
    let vertices: usize = region.rings().map(|ring| ring.points().len()).fold(0, usize::saturating_add);
    if vertices > budget.max_vertices {
        return Err(GeomError::TooManyVertices { cap: budget.max_vertices });
    }
    if r == 0 || region.is_empty() {
        return Ok(None);
    }
    if r > KERNEL_MAX {
        return Err(GeomError::OutsideKernel { value: r });
    }
    // The engine adds a round of points at every corner: up to the turn over the step, and three
    // more (a concave corner feeds three segments). Count them (the turn bounded from above by
    // `π/2 · |d₂ − d₁|` for unit directions `d`, since `sin x ≥ 2x/π` on a quarter turn) and refuse
    // before it runs. Where the engine's rounded offset points make it go round a convex corner the
    // long way (#488), its own sweep counts instead, measured on the contours it will be given
    // ([`rounds`]). A region outside the engine's range has none: [`grow`] refuses it.
    let (radians, angle) = step(r as f64, t);
    let contours = contours(region, r);
    let (mut joins, mut corners, mut longs) = (0.0, Vec::with_capacity(vertices), Vec::with_capacity(vertices));
    for (k, ring) in region.rings().enumerate() {
        let points = ring.points();
        let n = points.len();
        // The engine's contour runs the ring backwards: its corner `at` is the ring's `n - 1 - at`.
        let mut engine = vec![0u64; n];
        if let Some(contour) = contours.as_ref().ok().and_then(|c| c.get(k)) {
            for (at, segments) in rounds(contour, i32::try_from(r).unwrap_or(i32::MAX), angle) {
                if let Some(e) = n.checked_sub(at + 1).and_then(|i| engine.get_mut(i)) {
                    *e = (*e).max(segments);
                }
            }
        }
        for (i, p) in points.iter().enumerate() {
            let (Some(prev), Some(next)) = (points.get((i + n - 1) % n), points.get((i + 1) % n)) else { continue };
            let unit = |a: &GridPoint, b: &GridPoint| {
                let (dx, dy) = ((b.x - a.x) as f64, (b.y - a.y) as f64);
                let l = (dx * dx + dy * dy).sqrt();
                if l > 0.0 { [dx / l, dy / l] } else { [0.0, 0.0] }
            };
            let (d1, d2) = (unit(prev, p), unit(p, next));
            let (cx, cy) = (d2[0] - d1[0], d2[1] - d1[1]);
            let corner = std::f64::consts::FRAC_PI_2 * (cx * cx + cy * cy).sqrt() / radians + 3.0;
            let long = engine.get(i).copied().unwrap_or_default() as f64;
            // Its rounds counted the long way round where the engine goes so (#488).
            longs.push(long > corner);
            let corner = corner.max(long);
            joins += corner;
            corners.push(if corner.is_finite() { corner.ceil() as u64 } else { u64::MAX });
        }
    }
    if !joins.is_finite() || joins > budget.max_vertices as f64 {
        return Err(GeomError::TooManyVertices { cap: budget.max_vertices });
    }
    // Overlapping offset bands cross each other: the engine's work grows with the pairs of
    // segments that may meet, not only with their number. Every segment the engine makes for an
    // edge lies in the edge's box grown by the distance, and every round of a corner in the
    // corner's box grown by it; the pairs of those boxes that overlap are counted, as the booleans
    // count theirs, and refused over budget before the engine runs.
    let grown = |a: GridPoint, b: GridPoint| {
        let (lo, hi) = (GridRect::new(a, b).min(), GridRect::new(a, b).max());
        GridRect::new(GridPoint::new(lo.x.saturating_sub(r), lo.y.saturating_sub(r)), GridPoint::new(hi.x.saturating_add(r), hi.y.saturating_add(r)))
    };
    let mut boxes = Vec::with_capacity(2 * vertices);
    let mut weights = Vec::with_capacity(2 * vertices);
    let mut long_weights = Vec::new();
    let mut corner = corners.iter().copied().zip(longs.iter().copied());
    for ring in region.rings() {
        for (a, b) in ring.edges() {
            boxes.extend([grown(a, b), grown(a, a)]);
            let (weight, long) = corner.next().unwrap_or((3, false));
            weights.extend([1, weight]);
            if long {
                long_weights.resize(boxes.len() - 1, 1);
                long_weights.push(weight);
            }
        }
    }
    let pairs = pairs_within(&boxes, budget)?;
    // Each round is one box among them, its points a handful along a corner's turn. A round the
    // engine takes the long way (#488) is not: its points, up to a full turn's, can meet those of
    // every box near the corner. Where there are such rounds, the pairs are counted again with
    // each of them weighted by its segments (the pairs within it too), and refused over the
    // budget before the engine runs.
    if !long_weights.is_empty() {
        long_weights.resize(boxes.len(), 1);
        let cap = u64::try_from(budget.max_segment_pairs).unwrap_or(u64::MAX);
        let work = pairs.saturating_add(u64::try_from(boxes.len()).unwrap_or(u64::MAX)).saturating_mul(8);
        let long_pairs = weighted_pairs(&boxes, &long_weights, work).unwrap_or_else(|| {
            let widest = long_weights.iter().copied().max().unwrap_or(1);
            pairs.saturating_add(u64::try_from(boxes.len()).unwrap_or(u64::MAX)).saturating_mul(widest.saturating_mul(widest))
        });
        if long_pairs > cap {
            return Err(GeomError::TooComplex { cap: budget.max_segment_pairs });
        }
    }
    let segments = u64::try_from(vertices).unwrap_or(u64::MAX).saturating_add(joins.ceil() as u64);
    // Counted only when asked (under a cap); past the sweep's reading cap, every overlapping pair
    // of boxes, and every box alone, is taken to hold the widest corner's segments each.
    let segment_pairs = if !count {
        0
    } else {
        let work = pairs.saturating_add(u64::try_from(boxes.len()).unwrap_or(u64::MAX)).saturating_mul(8);
        weighted_pairs(&boxes, &weights, work).unwrap_or_else(|| {
            let widest = weights.iter().copied().max().unwrap_or(1);
            pairs.saturating_add(u64::try_from(boxes.len()).unwrap_or(u64::MAX)).saturating_mul(widest.saturating_mul(widest))
        })
    };
    Ok(Some(Prepared {
        r,
        t,
        segments,
        segment_pairs,
        #[cfg(test)]
        corners,
        contours,
    }))
}

/// The widest step round an arc of radius `r` whose chords stay within `t` of it (both in
/// quanta): a half-angle `x` with `r (1 − cos x) ≤ r x² / 2 = t`, so `x = sqrt(2 t / r)`, held to
/// the engine's range of steps; in radians, and as a binary angle (2³² to the turn).
fn step(r: f64, t: f64) -> (f64, Angle) {
    let x = (2.0 * t / r).sqrt();
    let turns = 2.0 * x / std::f64::consts::TAU;
    let (min, max) = (ArcOptions::MIN_STEP.bits(), ArcOptions::MAX_STEP.bits());
    let bits = turns * 4_294_967_296.0;
    let bits = if bits.is_finite() { bits.floor().clamp(f64::from(min), f64::from(max)) } else { f64::from(max) };
    (bits / 4_294_967_296.0 * std::f64::consts::TAU, Angle::from_bits(bits as u32))
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::{BoolOp, Ring, boolean};
    use fantasymapcraft_base::Limits;
    use i_overlay::mesh::int::arc::{ArcBuilder, ArcDirection};

    /// #488: at a nearly straight convex corner the engine's offset points (rounded from
    /// directions normalised to about 14 bits) can pass each other, so its round join from one to
    /// the other goes the long way, nearly a full turn, where the corner turns by a hair. The
    /// coast's corner of #481 closed so it is convex, and a sweep of corners turned by a quantum or
    /// two at the far end of edges along slopes no axis rounds exactly, either way, each as an
    /// island and as a lake in a frame (the engine's hole builder), grown by several distances and
    /// tolerances down to the engine's finest step: at every corner the segments its join adds,
    /// with the engine's own arcs (`ArcBuilder`) on the offset points it makes, are no more than
    /// [`prepare`] counts for that corner (the weight of the corner's box in the pairs behind
    /// [`grow_bound`]), and all its segments no more than [`prepare`]'s total, which [`grow`]
    /// refuses over budget. Some joins in the sweep do go the long way, the hostile sweep's convex
    /// seed's among them.
    #[test]
    fn the_rounds_counted_are_at_least_the_engines() {
        let (limits, budget) = (Limits::default(), BooleanBudget::default());
        let region = |points: &[(i64, i64)]| {
            let ring = Ring::new(points.iter().map(|&(x, y)| GridPoint::new(x, y)), &limits).unwrap();
            MultiPolygon::new([crate::Polygon::new(ring, [])])
        };
        let corner = [(415_356, 213_656), (422_175, 196_608), (425_984, 187_086)];
        let mut quads: Vec<MultiPolygon> =
            [(300_000, 150_000), (540_000, 250_000)].iter().map(|&far| region(&[corner[0], corner[1], corner[2], far])).collect();
        let mut seed = 488u64;
        let mut int = |lo: i64, hi: i64| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            lo + (seed % (hi - lo) as u64) as i64
        };
        while quads.len() < 4000 {
            let (dx, dy) = (int(-60_000, 60_000), int(-60_000, 60_000));
            if dx.abs().max(dy.abs()) < 20_000 {
                continue;
            }
            let turn = [-2, -1, 1, 2][int(0, 4) as usize];
            let c = (500_000, 500_000);
            let (prev, next) = ((c.0 - dx, c.1 - dy), (c.0 + dx + turn, c.1 + dy - turn));
            for side in [-1i64, 1] {
                quads.push(region(&[prev, c, next, (c.0 + side * dy * 4, c.1 - side * dx * 4)]));
            }
        }
        let frame = region(&[(0, 0), (1_000_000, 0), (1_000_000, 1_000_000), (0, 1_000_000)]);
        // The convex seed of the hostile sweep of `grow` (`geom/it::hostile`), at its distance
        // and tolerance.
        let seeded = quads[1].clone();
        let (mut long, mut cases) = (0, 0);
        for quad in quads {
            for shape in [boolean(&frame, &quad, BoolOp::Difference, &limits, &budget).unwrap(), quad] {
                for (by, tolerance) in [(0.5, 0.05), (2.0, 0.05), (2.0, 0.25), (6.0, 0.00001), (17.3, 0.1), (40.0, 0.5)] {
                    let prepared = prepare(&shape, Mu(by), Mu(tolerance), &budget, false).unwrap().unwrap();
                    let contours = prepared.contours.as_ref().unwrap();
                    let offset = i32::try_from(prepared.r).unwrap();
                    let max_step = step(prepared.r as f64, prepared.t).1;
                    let mut arcs = ArcBuilder::new(ArcOptions { max_step, rotation_precision: 32 });
                    let (mut all, mut first, was) = (0u64, 0, long);
                    for contour in contours {
                        let n = contour.len();
                        let sections = sections(contour, offset);
                        all += sections.len() as u64;
                        for (previous, next, cross) in joins(&sections, offset) {
                            let center = previous.b;
                            let added = if cross.is_some() {
                                2
                            } else if previous.b_top == next.a_top {
                                0
                            } else {
                                let from = direction(previous.b_top - center).unwrap();
                                let to = direction(next.a_top - center).unwrap();
                                let round = arcs.build(from, to, ArcDirection::Counterclockwise).len() as u64 + 1;
                                if i64::from(from.x()) * i64::from(to.y()) < i64::from(from.y()) * i64::from(to.x()) {
                                    long += 1;
                                }
                                round
                            };
                            all += added;
                            let counted = prepared.corners[first + n - 1 - previous.at];
                            assert!(
                                added <= counted,
                                "the engine's join at {center:?} adds {added} segments; counted {counted} (by {by}, tolerance {tolerance})"
                            );
                        }
                        first += n;
                    }
                    assert!(all <= prepared.segments, "the engine makes {all} segments; counted {}", prepared.segments);
                    if shape == seeded && (by, tolerance) == (2.0, 0.25) {
                        assert!(long > was, "the hostile sweep's convex seed goes the long way round");
                    }
                    cases += 1;
                }
            }
        }
        assert!(long > 0, "none of {cases} cases has a join the long way round");
    }

    /// #488: a round the engine takes the long way is refused by the pair budget too, before the
    /// engine runs, where its own segments could meet in more pairs than the budget allows. The
    /// coast's corner of #481, convex, on a ring otherwise of gentle corners (an arc), grown by
    /// six map units at the engine's finest step: with a pair budget one less than the pairs of
    /// the segments that corner's join makes (the engine's own `ArcBuilder`), it is refused with
    /// `TooComplex`; the same ring without the corner grows under that budget.
    #[test]
    fn a_long_way_round_past_the_pair_budget_is_refused_before_the_engine_runs() {
        let limits = Limits::default();
        let (a, b, d) = ((415_356i64, 213_656i64), (422_175, 196_608), (425_984, 187_086));
        // An arc from `d` back towards `a` on the land's side, round a centre on their bisector
        // (so through both), in steps of a 64th of a turn while it stays on that side.
        let centre = ((a.0 + d.0) / 2 + 2 * 26_570, (a.1 + d.1) / 2 + 2 * 10_628);
        let side = |p: (i64, i64)| ((d.0 - a.0) * (p.1 - a.1) - (d.1 - a.1) * (p.0 - a.0)).signum();
        let land = side((540_000, 250_000));
        let (vx, vy) = ((d.0 - centre.0) as f64, (d.1 - centre.1) as f64);
        let turned = |turn: f64| {
            let (sin, cos) = fantasymapcraft_base::canon::canon_sin_cos(turn);
            ((centre.0 as f64 + vx * cos - vy * sin).round() as i64, (centre.1 as f64 + vx * sin + vy * cos).round() as i64)
        };
        let way = if side(turned(1.0 / 64.0)) == land { 1.0 } else { -1.0 };
        let arc: Vec<(i64, i64)> = (1..64).map(|k| turned(way * f64::from(k) / 64.0)).take_while(|&p| side(p) == land).collect();
        assert!(arc.len() > 30, "the arc runs round the land's side");
        let ring = |points: Vec<(i64, i64)>| {
            let ring = Ring::new(points.into_iter().map(|(x, y)| GridPoint::new(x, y)), &limits).unwrap();
            MultiPolygon::new([crate::Polygon::new(ring, [])])
        };
        let with = ring([a, b, d].into_iter().chain(arc.iter().copied()).collect());
        let without = ring([a, d].into_iter().chain(arc.iter().copied()).collect());
        let (by, tolerance) = (Mu(6.0), Mu(0.00001));
        // The segments the engine's join at the corner makes, with its own arcs.
        let prepared = prepare(&with, by, tolerance, &BooleanBudget::default(), false).unwrap().unwrap();
        let offset = i32::try_from(prepared.r).unwrap();
        let mut arcs = ArcBuilder::new(ArcOptions { max_step: step(prepared.r as f64, prepared.t).1, rotation_precision: 32 });
        let corner = IntPoint::new(i32::try_from(b.0).unwrap(), i32::try_from(b.1).unwrap());
        let sections = sections(&prepared.contours.as_ref().unwrap()[0], offset);
        let (previous, next, _) = joins(&sections, offset).find(|(previous, _, _)| previous.b == corner).unwrap();
        let (from, to) = (direction(previous.b_top - corner).unwrap(), direction(next.a_top - corner).unwrap());
        let segments = arcs.build(from, to, ArcDirection::Counterclockwise).len() as u64 + 1;
        assert!(segments > 1000, "the engine goes the long way round the corner, in {segments} segments");
        let cap = usize::try_from(segments * (segments - 1) / 2 - 1).unwrap();
        let budget = BooleanBudget { max_segment_pairs: cap, ..BooleanBudget::default() };
        let refused = grow(&with, by, tolerance, &limits, &budget);
        assert!(matches!(refused, Err(GeomError::TooComplex { cap: c }) if c == cap), "refused by the pairs, not {:?}", refused.map(|_| ()));
        assert!(grow(&without, by, tolerance, &limits, &budget).is_ok());
    }

    /// Twice the signed area of `points` (shoelace).
    fn twice_area(points: &[GridPoint]) -> i128 {
        let n = points.len();
        (0..n).map(|i| (points[i], points[(i + 1) % n])).map(|(a, b)| i128::from(a.x) * i128::from(b.y) - i128::from(b.x) * i128::from(a.y)).sum()
    }

    /// The engine's steps repeated in [`notches`] are those of the pinned `i_overlay`, for an
    /// outer contour and a hole's (the engine's other builder): on the coast's corner of #481,
    /// closed so the corner is concave, as an island and as a lake in a frame, the notch found is
    /// one the engine's own outline has, its tip at the corner between the two offset points found;
    /// and each triangle is wound as the engine's outer contours are, so [`grow`] resolves it with
    /// them in one pass by the non-zero rule, never cancelling land it overlaps.
    #[test]
    fn the_notches_found_are_the_engines() {
        let p = |&(x, y): &(i32, i32)| IntPoint::new(x, y);
        let island: Vec<IntPoint<i32>> = [(300_000, 150_000), (425_984, 187_086), (422_175, 196_608), (415_356, 213_656)].iter().map(p).collect();
        // The lake: the corner closed on its other side, wound as a hole (the engine's negative
        // area), inside a frame.
        let lake: Vec<IntPoint<i32>> = [(540_000, 250_000), (425_984, 187_086), (422_175, 196_608), (415_356, 213_656)].iter().map(p).collect();
        let frame: Vec<IntPoint<i32>> = [(0, 0), (1_000_000, 0), (1_000_000, 1_000_000), (0, 1_000_000)].iter().map(p).collect();
        for contours in [vec![island], vec![frame, lake]] {
            let found = notches(&contours, 2048);
            let [notch @ [a_top, corner, b_top]] = found[..] else { panic!("one notch, not {found:?}") };
            assert_eq!(corner, GridPoint::new(422_175, 196_608));
            let outline = contours.outline(&IntOutlineStyle::new(2048)).unwrap();
            let outer: Vec<GridPoint> = outline[0][0].iter().map(|p| GridPoint::new(p.x.into(), p.y.into())).collect();
            assert_eq!(twice_area(&notch).signum(), twice_area(&outer).signum(), "wound as the engine's outer contours");
            let contour = outline
                .iter()
                .flatten()
                .map(|c| c.iter().map(|p| GridPoint::new(p.x.into(), p.y.into())).collect::<Vec<_>>())
                .find(|c| c.contains(&corner))
                .expect("the engine's notch reaches the corner");
            let at = contour.iter().position(|&p| p == corner).unwrap_or_default();
            let n = contour.len();
            let mut beside = [contour[(at + n - 1) % n], contour[(at + 1) % n]];
            beside.sort();
            let mut tops = [a_top, b_top];
            tops.sort();
            assert_eq!(beside, tops);
        }
    }
}
