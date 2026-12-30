//! **The pairing rule** at a point where a region's boundary passes more than once (it touches
//! itself there), shared by the whole-ring [`crate::boolean()`] and the cell index
//! ([`crate::CellIndex`]), so both store the same rings (plan P1b-O1b, decision D71's narrowed F1).
//!
//! Where the boundary passes a point more than once, each edge that arrives there goes on along
//! the edge that leaves on the far side of the land beside it: the two edges of every wedge of
//! land at the point follow each other. So two islands that touch are two rings, and a lake that
//! touches the coast, or another lake, is part of one ring that passes the point twice. The rule
//! reads only the directions of the edges at the point, in exact integers, and does not depend on
//! the order they are given in.
//!
//! Why the boolean needs it: `i_overlay` pairs the edges at such a point by which contour it
//! traces through it first, an outer ring (land kept together, as here) or a hole (water kept
//! together). Which comes first is a property of the whole region, so an edit could re-pair a
//! touching point far away from it (plan/jobs/p1b-o1-gate.md, "Failure, minimised"). With the
//! rule applied to the engine's result, a ring is what the edges at its own points make it.

use fantasymapcraft_base::Limits;

use crate::index::{orient, ray_crossing};
use std::collections::BTreeMap;

use crate::{BooleanBudget, GeomError, GridPoint, GridRect, Polygon, Ring, Winding};

/// For a point `at` where the boundary passes `n` times, given the start of each edge that arrives
/// (`arriving`) and the end of each edge that leaves (`leaving`), the leaving edge that each
/// arriving one goes on along: `onward[i]` is an index into `leaving`.
///
/// Turning from an arriving edge (seen from the point) towards its land, the first edge met is the
/// one it goes on along: the edges are sorted by their direction around the point, exactly, and
/// each arriving edge takes the edge after it. `None` when an arriving edge is followed by another
/// arriving one (the edges do not alternate around the point: not the boundary of a well-formed
/// region), when two edges leave or arrive in one direction (they would overlap), or when the
/// lists differ in length. Work: a sort of the `2n` edges.
pub(crate) fn rule(at: GridPoint, arriving: &[GridPoint], leaving: &[GridPoint]) -> Option<Vec<usize>> {
    if arriving.len() != leaving.len() {
        return None;
    }
    let ray = |p: GridPoint| (i128::from(p.x) - i128::from(at.x), i128::from(p.y) - i128::from(at.y));
    // Each edge as its direction from the point and whether it leaves, with its index.
    let mut around: Vec<((i128, i128), bool, usize)> =
        arriving.iter().enumerate().map(|(i, &p)| (ray(p), false, i)).chain(leaving.iter().enumerate().map(|(j, &p)| (ray(p), true, j))).collect();
    // By angle from the +x axis, counter-clockwise as the axes are drawn with `y` up (the side a
    // positive cross product turns to), exactly.
    let half = |v: (i128, i128)| v.1 < 0 || (v.1 == 0 && v.0 < 0);
    let cross = |u: (i128, i128), v: (i128, i128)| u.0 * v.1 - u.1 * v.0;
    around.sort_unstable_by(|a, b| half(a.0).cmp(&half(b.0)).then_with(|| 0.cmp(&cross(a.0, b.0))).then_with(|| (a.1, a.2).cmp(&(b.1, b.2))));
    let n = around.len();
    let mut onward = vec![usize::MAX; arriving.len()];
    for (k, &(u, leaves, i)) in around.iter().enumerate() {
        let &(v, next_leaves, j) = around.get((k + 1) % n)?;
        // One direction twice (a zero vector included): edges that overlap.
        if n > 1 && half(u) == half(v) && cross(u, v) == 0 {
            return None;
        }
        if !leaves {
            if !next_leaves {
                return None;
            }
            *onward.get_mut(i)? = j;
        }
    }
    Some(onward)
}

/// A ring with its bounds and area, read once.
struct Placed {
    ring: Ring,
    bounds: GridRect,
    area: i128,
}

impl Placed {
    fn new(ring: Ring) -> Self {
        Self { bounds: ring.bounds(), area: ring.twice_area(), ring }
    }
}

/// The reads of containment tests, against a cap: every bounds check, every edge visited.
struct Reads {
    done: u64,
    cap: u64,
}

impl Reads {
    fn charge(&mut self, n: usize) -> Result<(), GeomError> {
        self.done = self.done.saturating_add(u64::try_from(n).unwrap_or(u64::MAX));
        if self.done > self.cap { Err(GeomError::RegroupOverBudget { cap: usize::try_from(self.cap).unwrap_or(usize::MAX) }) } else { Ok(()) }
    }
}

/// Whether `p` lies inside the ring of `edges` (taken alone): `None` when it lies on an edge.
/// Every edge visited is charged.
fn inside(edges: impl Iterator<Item = (GridPoint, GridPoint)>, p: GridPoint, reads: &mut Reads) -> Result<Option<bool>, GeomError> {
    let mut winding = 0;
    let mut visited = 0;
    for (a, b) in edges {
        visited += 1;
        if orient(a, b, p) == 0 && GridRect::new(a, b).contains(p) {
            reads.charge(visited)?;
            return Ok(None);
        }
        winding += ray_crossing(a, b, i128::from(p.x), i128::from(p.y));
    }
    reads.charge(visited)?;
    Ok(Some(winding != 0))
}

/// Whether the hole lies inside the outer ring, by a vertex of the hole that is off the outer
/// ring's edges, or, when every vertex is on them, by the middle of a hole edge that is off them
/// (asked at doubled coordinates, so exactly): the holes and outer rings of a well-formed region do
/// not overlap along an edge, so one such middle exists. A hole outside the outer ring's bounds
/// costs one read; otherwise each point tried reads the outer ring's edges up to the one it lies
/// on, or all of them.
fn holds(outer: &Placed, hole: &Placed, reads: &mut Reads) -> Result<bool, GeomError> {
    reads.charge(1)?;
    if !(outer.bounds.contains(hole.bounds.min()) && outer.bounds.contains(hole.bounds.max())) {
        return Ok(false);
    }
    for &p in hole.ring.points() {
        if let Some(found) = inside(outer.ring.edges(), p, reads)? {
            return Ok(found);
        }
    }
    // Coordinates are within the engine's range (2³⁰), so doubled ones fit.
    let twice = |p: GridPoint| GridPoint::new(p.x.saturating_mul(2), p.y.saturating_mul(2));
    for (a, b) in hole.ring.edges() {
        let middle = GridPoint::new(a.x.saturating_add(b.x), a.y.saturating_add(b.y));
        if let Some(found) = inside(outer.ring.edges().map(|(a, b)| (twice(a), twice(b))), middle, reads)? {
            return Ok(found);
        }
    }
    Ok(true)
}

/// The outer ring of `outers` that `hole` belongs to: the smallest that holds it (the first of
/// equal ones); refused once the tests have read more than the cap of `reads`.
fn parent_of(outers: &[Placed], hole: &Placed, reads: &mut Reads) -> Result<Option<usize>, GeomError> {
    let mut best: Option<(i128, usize)> = None;
    for (i, outer) in outers.iter().enumerate() {
        if holds(outer, hole, reads)? && best.is_none_or(|(area, _)| outer.area < area) {
            best = Some((outer.area, i));
        }
    }
    Ok(best.map(|(_, i)| i))
}

/// `outers` as polygons with each of `holes` in the smallest that holds it (the first of equal
/// ones), with no cap (the cell index's whole-region comparison); `None` for a hole that no outer
/// ring holds.
pub(crate) fn group(outers: Vec<Ring>, holes: Vec<Ring>) -> Option<Vec<Polygon>> {
    let outers: Vec<Placed> = outers.into_iter().map(Placed::new).collect();
    let mut theirs: Vec<Vec<Ring>> = vec![Vec::new(); outers.len()];
    let mut reads = Reads { done: 0, cap: u64::MAX };
    for hole in holes {
        let hole = Placed::new(hole);
        let i = parent_of(&outers, &hole, &mut reads).ok().flatten()?;
        theirs.get_mut(i)?.push(hole.ring);
    }
    Some(outers.into_iter().zip(theirs).map(|(outer, holes)| Polygon::new(outer.ring, holes)).collect())
}

/// What [`polygons`] did beyond the engine: the hole and outer-ring pairs it considered when
/// regrouping (one per hole where its component has a single outer ring), and the reads its
/// containment tests made (bounds read once per ring, bounds checks, edges visited).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Regrouped {
    pub candidates: u64,
    pub reads: u64,
}

/// The engine's result (`shapes`: each an outer contour, then its holes; straight-through
/// vertices kept, so every point the boundary passes more than once is a vertex of every pass) as
/// canonical polygons, with the edges at every such point paired by the [rule](self). Contours
/// that pass no point the rule re-pairs keep the engine's grouping. The rings the rule makes are
/// grouped again with the other rings of the shapes they came from, **component by component**: a
/// component is the shapes joined by the rings the rule made through them, and each of its holes
/// goes in the smallest of its outer rings that holds it (a hole's land beside it is land of the
/// shapes its edges came from, so its outer ring is among theirs). A hole made only of holes of one
/// shape has a **home**: that shape's outer ring as kept, or the one ring the rule made of it (it
/// holds the hole, which lay inside it). Only rings the rule made that are smaller than the home
/// are tested then (kept outer rings were grouped by the engine and the home beats any larger
/// one); a hole without a home is tested against every outer ring of its component.
///
/// Refused if a hole has no outer ring there ([`GeomError::Unpaired`], which a well-formed result
/// never gives), and as soon as the containment tests have read more than
/// `budget.max_segment_pairs` ([`GeomError::RegroupOverBudget`]): the rings' bounds, read once per
/// ring of a component with more than one outer ring, one bounds check per hole and outer ring,
/// and every edge visited, a hole vertex that lies on an outer ring and is followed by another
/// included.
///
/// Work: a sort of the vertices; then, only where the rule changed a pairing, a walk of the rings
/// it touched and, per component with more than one outer ring, the containment tests (the budget
/// above).
pub(crate) fn polygons(shapes: Vec<Vec<Vec<GridPoint>>>, limits: &Limits, budget: &BooleanBudget) -> Result<(Vec<Polygon>, Regrouped), GeomError> {
    let to_ring = |points: Vec<GridPoint>| Ring::new(points, limits).ok();
    // The engine's grouping, for shapes the rule leaves alone. A contour that degenerates on
    // cleaning encloses nothing; if it is the outer one, neither do its holes.
    let as_given = |shape: Vec<Vec<GridPoint>>| {
        let mut contours = shape.into_iter();
        let outer = to_ring(contours.next()?)?;
        Some(Polygon::new(outer, contours.filter_map(to_ring)))
    };

    // Every vertex is a slot; `next` follows each contour.
    let mut points: Vec<GridPoint> = Vec::new();
    let mut next: Vec<usize> = Vec::new();
    let mut contour_of: Vec<usize> = Vec::new();
    let mut shape_of: Vec<usize> = Vec::new();
    // Each shape's outer contour.
    let mut outer_contour: Vec<usize> = Vec::new();
    for (s, shape) in shapes.iter().enumerate() {
        outer_contour.push(shape_of.len());
        for contour in shape {
            let (start, n) = (points.len(), contour.len());
            points.extend_from_slice(contour);
            next.extend((0..n).map(|i| start + (i + 1) % n));
            contour_of.extend(std::iter::repeat_n(shape_of.len(), n));
            shape_of.push(s);
        }
    }
    let mut prev = vec![0; next.len()];
    for (slot, &to) in next.iter().enumerate() {
        if let Some(p) = prev.get_mut(to) {
            *p = slot;
        }
    }
    let point = |slot: usize| points.get(slot).copied().unwrap_or_default();
    let mut order: Vec<usize> = (0..points.len()).collect();
    order.sort_unstable_by_key(|&slot| (point(slot), slot));

    // The rule at every point passed more than once; `onward` is the new `next`.
    let mut onward = next.clone();
    let mut touched = vec![false; shape_of.len()];
    let mut start = 0;
    while start < order.len() {
        let at = point(order.get(start).copied().unwrap_or_default());
        let end = order.iter().skip(start).position(|&slot| point(slot) != at).map_or(order.len(), |k| start + k);
        let group = order.get(start..end).unwrap_or_default();
        start = end;
        if group.len() < 2 {
            continue;
        }
        let arriving: Vec<GridPoint> = group.iter().map(|&s| point(prev.get(s).copied().unwrap_or(s))).collect();
        let leaving: Vec<GridPoint> = group.iter().map(|&s| point(next.get(s).copied().unwrap_or(s))).collect();
        let Some(pairs) = rule(at, &arriving, &leaving) else { continue };
        for (&slot, &j) in group.iter().zip(&pairs) {
            let Some(&from) = group.get(j) else { continue };
            let to = next.get(from).copied().unwrap_or(from);
            if onward.get(slot) != Some(&to) {
                if let Some(o) = onward.get_mut(slot) {
                    *o = to;
                }
                for c in [contour_of.get(slot), contour_of.get(from)].into_iter().flatten() {
                    if let Some(t) = touched.get_mut(*c) {
                        *t = true;
                    }
                }
            }
        }
    }
    if !touched.contains(&true) {
        return Ok((shapes.into_iter().filter_map(as_given).collect(), Regrouped::default()));
    }

    // The shapes with a re-paired contour, joined into components by the rings the rule makes.
    let mut regroup = vec![false; shapes.len()];
    for (c, &t) in touched.iter().enumerate() {
        if t && let Some(r) = shape_of.get(c).and_then(|&s| regroup.get_mut(s)) {
            *r = true;
        }
    }
    let mut root: Vec<usize> = (0..shapes.len()).collect();
    let find = |root: &mut Vec<usize>, mut i: usize| {
        // Halving the path: each step moves `i` up, so this ends within the shape count.
        while let Some(&up) = root.get(i)
            && up != i
        {
            let above = root.get(up).copied().unwrap_or(up);
            if let Some(r) = root.get_mut(i) {
                *r = above;
            }
            i = above;
        }
        i
    };
    // The rings the rule makes, each with a shape it passes and the contours it is made of.
    let mut made: Vec<(usize, Ring, Vec<usize>)> = Vec::new();
    let mut seen = vec![false; points.len()];
    for first in 0..points.len() {
        if seen.get(first).copied().unwrap_or(true) || !contour_of.get(first).and_then(|&c| touched.get(c)).copied().unwrap_or(false) {
            continue;
        }
        let mut walk = Vec::new();
        let mut from: Vec<usize> = Vec::new();
        let mut slot = first;
        let home = contour_of.get(first).and_then(|&c| shape_of.get(c)).copied().unwrap_or(0);
        // Each step marks a slot, and `onward` is a permutation, so the walk closes.
        while let Some(false) = seen.get(slot).copied() {
            if let Some(s) = seen.get_mut(slot) {
                *s = true;
            }
            walk.push(point(slot));
            from.extend(contour_of.get(slot));
            if let Some(&shape) = contour_of.get(slot).and_then(|&c| shape_of.get(c)) {
                let (a, b) = (find(&mut root, home), find(&mut root, shape));
                if let Some(r) = root.get_mut(a.max(b)) {
                    *r = a.min(b);
                }
            }
            slot = onward.get(slot).copied().unwrap_or(first);
        }
        from.sort_unstable();
        from.dedup();
        made.extend(to_ring(walk).map(|ring| (home, ring, from)));
    }

    // Every component's outer rings and holes, each with the contours it is made of: the rings the
    // rule made, and the other rings of its shapes as they are.
    let mut parts: BTreeMap<usize, Part> = BTreeMap::new();
    let mut put = |root: &mut Vec<usize>, shape: usize, ring: Ring, from: Vec<usize>, outer: bool| {
        let part = parts.entry(find(root, shape)).or_default();
        if outer { part.outers.push((ring, from)) } else { part.holes.push((ring, from)) }
    };
    let mut kept = Vec::new();
    let mut c = 0;
    for (s, shape) in shapes.into_iter().enumerate() {
        let n = shape.len();
        if !regroup.get(s).copied().unwrap_or(false) {
            kept.extend(as_given(shape));
            c += n;
            continue;
        }
        for (k, contour) in shape.into_iter().enumerate() {
            if !touched.get(c + k).copied().unwrap_or(false)
                && let Some(ring) = to_ring(contour)
            {
                put(&mut root, s, ring, vec![c + k], k == 0);
            }
        }
        c += n;
    }
    for (shape, ring, from) in made {
        let outer = ring.winding() == Winding::CounterClockwise;
        put(&mut root, shape, ring, from, outer);
    }

    // The holes placed, charged as they read: a component with one outer ring needs no test.
    let mut reads = Reads { done: 0, cap: u64::try_from(budget.max_segment_pairs).unwrap_or(u64::MAX) };
    let mut candidates: u64 = 0;
    let outer_of = |c: usize| shape_of.get(c).and_then(|&s| outer_contour.get(s)).copied();
    for part in parts.into_values() {
        let (outers, holes) = (part.outers, part.holes);
        if outers.len() <= 1 {
            candidates = candidates.saturating_add(u64::try_from(holes.len()).unwrap_or(u64::MAX));
            let Some((outer, _)) = outers.into_iter().next() else {
                if holes.is_empty() {
                    continue;
                }
                return Err(GeomError::Unpaired);
            };
            kept.push(Polygon::new(outer, holes.into_iter().map(|(h, _)| h)));
            continue;
        }
        for (ring, _) in &outers {
            reads.charge(ring.points().len())?;
        }
        // Where each contour's ring went: an outer contour kept as it was, or the rings the rule
        // made of it.
        let mut kept_as: BTreeMap<usize, usize> = BTreeMap::new();
        let mut heirs: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
        let mut made_outers: Vec<usize> = Vec::new();
        for (i, (_, from)) in outers.iter().enumerate() {
            match from.as_slice() {
                [c] if outer_of(*c) == Some(*c) && !touched.get(*c).copied().unwrap_or(true) => {
                    kept_as.insert(*c, i);
                }
                _ => {
                    made_outers.push(i);
                    for &c in from {
                        heirs.entry(c).or_default().push(i);
                    }
                }
            }
        }
        let outers: Vec<(Placed, Vec<usize>)> = outers.into_iter().map(|(r, from)| (Placed::new(r), from)).collect();
        let placed: Vec<&Placed> = outers.iter().map(|(p, _)| p).collect();
        let mut theirs: Vec<Vec<Ring>> = vec![Vec::new(); outers.len()];
        for (ring, from) in holes {
            // The outer ring the hole had before the rule, where that is known: every contour it
            // is made of a hole of one shape, whose outer contour was kept or went into one ring.
            let shapes_of: Vec<Option<usize>> = from.iter().map(|&c| outer_of(c)).collect();
            let home = match shapes_of.first() {
                Some(&Some(o)) if shapes_of.iter().all(|&s| s == Some(o)) && from.iter().all(|&c| c != o) => {
                    kept_as.get(&o).copied().or_else(|| heirs.get(&o).filter(|h| h.len() == 1).and_then(|h| h.first().copied()))
                }
                _ => None,
            };
            // Without one, every outer ring of the component is a candidate. With one, only the
            // rings the rule made that are smaller can hold the hole more closely: the land beside
            // the hole was its home ring's, and kept outer rings were grouped by the engine.
            let tried: Vec<usize> = match home {
                Some(h) => {
                    made_outers.iter().copied().filter(|&i| i != h && placed.get(i).zip(placed.get(h)).is_some_and(|(o, home)| o.area < home.area)).collect()
                }
                None => (0..outers.len()).collect(),
            };
            candidates = candidates.saturating_add(u64::try_from(tried.len().max(1)).unwrap_or(u64::MAX));
            let parent = if tried.is_empty() {
                home
            } else {
                reads.charge(ring.points().len())?;
                let hole = Placed::new(ring.clone());
                let mut best: Option<(i128, usize)> = home.and_then(|h| placed.get(h).map(|o| (o.area, h)));
                for i in tried {
                    let Some(outer) = placed.get(i) else { continue };
                    if best.is_none_or(|(area, at)| outer.area < area || (outer.area == area && i < at)) && holds(outer, &hole, &mut reads)? {
                        best = Some((outer.area, i));
                    }
                }
                best.map(|(_, i)| i)
            };
            theirs.get_mut(parent.ok_or(GeomError::Unpaired)?).ok_or(GeomError::Unpaired)?.push(ring);
        }
        kept.extend(outers.into_iter().zip(theirs).map(|((outer, _), holes)| Polygon::new(outer.ring, holes)));
    }
    Ok((kept, Regrouped { candidates, reads: reads.done }))
}

/// A component's outer rings and holes, each with the contours it is made of.
#[derive(Default)]
struct Part {
    outers: Vec<(Ring, Vec<usize>)>,
    holes: Vec<(Ring, Vec<usize>)>,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(x: i64, y: i64) -> GridPoint {
        GridPoint::new(x, y)
    }

    /// Two squares that touch at a corner, `[0, 10]²` and `[−10, 0]²` (land counter-clockwise,
    /// `y` down): each arriving edge goes on along its own square's leaving edge, in whatever
    /// order the edges are given.
    #[test]
    fn the_rule_keeps_each_wedge_of_land_together_in_any_order() {
        let at = p(0, 0);
        let (a_in, a_out) = (p(10, 0), p(0, 10));
        let (b_in, b_out) = (p(-10, 0), p(0, -10));
        let own = |from: GridPoint| if from == a_in { a_out } else { b_out };
        for arriving in [[a_in, b_in], [b_in, a_in]] {
            for leaving in [[a_out, b_out], [b_out, a_out]] {
                let onward = rule(at, &arriving, &leaving).unwrap_or_default();
                let ends: Vec<GridPoint> = onward.iter().filter_map(|&j| leaving.get(j).copied()).collect();
                assert_eq!(ends, [own(arriving[0]), own(arriving[1])]);
            }
        }
    }

    /// The sort is exact and the old rule's answer: for edges at a point in every order, each
    /// arriving edge takes the first edge turning towards its land, which must leave.
    #[test]
    fn the_rule_takes_the_next_edge_around_the_point() {
        let at = p(0, 0);
        // Three wedges of land between six edges, alternating: arriving at angles 0, 120, 240 (in
        // turns of the sort), leaving just before the next arriving one.
        let arriving = [p(1_000_000, 0), p(-500_000, 866_025), p(-500_000, -866_025)];
        let leaving = [p(-1, 1_000_000), p(-1_000_000, -1), p(1, -1_000_000)];
        let onward = rule(at, &arriving, &leaving).unwrap_or_default();
        assert_eq!(onward, [0, 1, 2]);
        // Two arriving edges in a row: not a boundary of land on one side.
        assert_eq!(rule(at, &[p(10, 0), p(0, 10)], &[p(-10, 0), p(0, -10)]), None);
        // An edge that would overlap another.
        assert_eq!(rule(at, &[p(10, 0), p(0, 10)], &[p(20, 0), p(-10, 0)]), None);
    }

    /// `n` islands apart from each other, each with two lakes that touch at a point (which the
    /// engine traces as two holes and the rule joins into one ring), through the engine.
    fn islands_with_touching_lakes(n: i64) -> Vec<Vec<Vec<GridPoint>>> {
        use i_overlay::core::overlay::ShapeType;
        use i_overlay::core::overlay_rule::OverlayRule;
        let limits = Limits::default();
        let turned = |points: &[(i64, i64)], dx: i64, winding: Winding| {
            Ring::new(points.iter().map(|&(x, y)| p(x + dx, y)), &limits).map(|r| r.with_winding(winding).points().to_vec()).unwrap_or_default()
        };
        let mut loops: Vec<Vec<GridPoint>> = Vec::new();
        for k in 0..n {
            let dx = k * 10_000;
            loops.push(turned(&[(-4000, -2000), (4000, -2000), (4000, 1000), (-4000, 1000)], dx, Winding::CounterClockwise));
            loops.push(turned(&[(0, 0), (-3000, 0), (-3000, -1000)], dx, Winding::Clockwise));
            loops.push(turned(&[(0, 0), (3000, -1000), (3000, 0)], dx, Winding::Clockwise));
        }
        let inputs = [(loops.iter().map(Vec::as_slice).collect::<Vec<_>>(), ShapeType::Subject)];
        crate::boolean::engine_shapes(&inputs, OverlayRule::Subject, &limits, &BooleanBudget::default(), None, &mut crate::account::no_reserve)
            .unwrap_or_default()
    }

    /// Review of #152, finding 2: shapes the rule re-pairs apart from each other are regrouped
    /// apart, so the holes and outer rings considered grow with the shapes, not with their square;
    /// and the containment tests are counted against the budget before any is made.
    #[test]
    fn regrouping_stays_within_each_component_and_its_budget() {
        let limits = Limits::default();
        let considered = |n: i64| {
            let (polygons, done) = polygons(islands_with_touching_lakes(n), &limits, &BooleanBudget::default()).unwrap_or_default();
            assert_eq!(polygons.len() as i64, n);
            // Each island's lakes are one ring that passes the touching point twice.
            assert!(polygons.iter().all(|p| p.holes().len() == 1), "{polygons:?}");
            done.candidates
        };
        let (small, large) = (considered(20), considered(80));
        assert!(small > 0, "the rule re-paired nothing");
        assert!(large <= 4 * small, "{large} pairs considered for 80 islands, {small} for 20");
        // Two squares that touch at a corner, given as one contour that crosses between them there
        // (water kept together), with a hole in one: the rule makes two outer rings of one
        // component, so the hole is tested against both, and that is counted before any test.
        let pts = |v: &[(i64, i64)]| v.iter().map(|&(x, y)| p(100 * x, 100 * y)).collect::<Vec<_>>();
        let figure = pts(&[(0, 0), (0, 10), (10, 10), (10, 0), (0, 0), (0, -10), (-10, -10), (-10, 0)]);
        let hole = pts(&[(2, 2), (4, 2), (4, 4), (2, 4)]);
        let shapes = vec![vec![figure, hole]];
        let (two, _) = polygons(shapes.clone(), &limits, &BooleanBudget::default()).unwrap_or_default();
        assert_eq!(two.len(), 2);
        assert_eq!(two.iter().map(|p| p.holes().len()).sum::<usize>(), 1);
        let tiny = BooleanBudget { max_segment_pairs: 7, ..BooleanBudget::default() };
        assert_eq!(polygons(shapes, &limits, &tiny), Err(GeomError::RegroupOverBudget { cap: 7 }));
    }

    /// A ring through `points`, turned `winding`, as a contour.
    fn contour(points: &[GridPoint], winding: Winding) -> Vec<GridPoint> {
        Ring::new(points.iter().copied(), &Limits::default()).map(|r| r.with_winding(winding).points().to_vec()).unwrap_or_default()
    }

    /// One contour through `m` squares of side `s` on a diagonal, each touching the next at a
    /// corner and crossing over to it there (water kept together): the rule makes `m` outer rings
    /// of one component. `dense` vertices on the first square's side `x = 0`, as a fine zigzag.
    fn chain(m: i64, s: i64, dense: i64) -> Vec<GridPoint> {
        let c = |k: i64, x: i64, y: i64| p(k * s + x * s, k * s + y * s);
        let mut path = vec![c(0, 0, 0)];
        path.extend((1..dense).map(|i| p(-(i % 2), i * s / dense)));
        path.push(c(0, 0, 1));
        for k in 1..m {
            path.extend([c(k, 0, 0), c(k, 0, 1)]);
        }
        path.extend([c(m - 1, 1, 1), c(m - 1, 1, 0)]);
        for k in (0..m - 1).rev() {
            path.extend([c(k, 1, 1), c(k, 1, 0)]);
        }
        path
    }

    /// Review of #152, verify: the containment tests are charged what they read. Where the rule
    /// splits one outer contour in two (so no hole has a known home ring), a hole the large ring's
    /// bounds turn away costs one read (a 100,000-vertex ring, a small one and 50 holes in the
    /// small one pass the default budget); a large hole is read once, not once per outer ring;
    /// and a hole whose vertices lie on an outer ring is charged every edge read for each of
    /// them. Holes in the large ring itself, with a known home, are not tested against it at all
    /// (`geom/it::pairing::a_continent_with_many_lakes_and_a_touching_island_is_regrouped_within_the_budget`).
    #[test]
    fn regrouping_is_charged_what_it_reads() {
        let limits = Limits::default();
        let budget = BooleanBudget::default();
        // Two squares touching at a corner: a large detailed one and a small one with 50 holes.
        let s = 200_000;
        let mut figure = chain(1, s, 100_000);
        let small = [p(0, 0), p(0, -10_000), p(-10_000, -10_000), p(-10_000, 0)];
        figure.extend_from_slice(&small);
        let mut shape = vec![figure];
        for j in 0..50 {
            let x = -9_000 + 150 * j;
            shape.push(contour(&[p(x, -5_000), p(x + 100, -5_000), p(x + 100, -4_900), p(x, -4_900)], Winding::Clockwise));
        }
        let (two, done) = polygons(vec![shape], &limits, &budget).unwrap_or_default();
        assert_eq!(two.len(), 2);
        assert_eq!(two.iter().map(|p| p.holes().len()).max(), Some(50));
        assert!(done.reads < 2 * 100_000 + 1_000, "{} reads", done.reads);

        // M small squares in one component and one hole of 20,000 vertices in the first.
        let reads = |m: i64| {
            let mut shape = vec![chain(m, 100_000, 1)];
            let mut hole: Vec<GridPoint> = (0..20_000).map(|i| p(1_000 + 4 * i, 50_000 + (i % 2) * 100)).collect();
            hole.extend([p(1_000 + 4 * 20_000, 10_000), p(1_000, 10_000)]);
            shape.push(contour(&hole, Winding::Clockwise));
            let (polygons, done) = polygons(vec![shape], &limits, &budget).unwrap_or_default();
            assert_eq!(polygons.len() as i64, m);
            done.reads
        };
        let (ten, forty) = (reads(10), reads(40));
        assert!(forty <= ten + 30 * 16, "{forty} reads for 40 outer rings, {ten} for 10");

        // A hole along the large square's fine side, most of its vertices on it: each is tried
        // and found on the boundary before one inside decides.
        let mut shape = vec![chain(1, s, 20_000)];
        shape[0].extend_from_slice(&small);
        let on: Vec<GridPoint> = (1..2_001).map(|i| p(-(i % 2), i * s / 20_000)).collect();
        let inner = [p(5_000, 2_000 * s / 20_000), p(5_000, s / 20_000)];
        let around: Vec<GridPoint> = on.iter().copied().chain(inner).collect();
        // Turned so that its vertices on the boundary come first from its canonical start.
        let hole = [Winding::Clockwise, Winding::CounterClockwise]
            .map(|w| contour(&around, w))
            .into_iter()
            .max_by_key(|h| h.iter().take_while(|q| q.x <= 0).count())
            .unwrap_or_default();
        let tried = hole.iter().take_while(|q| q.x <= 0).count();
        assert!(tried > 1_000, "the hole's first {tried} vertices lie on the outer ring");
        shape.push(hole);
        let (_, done) = polygons(vec![shape.clone()], &limits, &budget).unwrap_or_default();
        assert!(done.reads > 1_000 * 1_000, "{} reads", done.reads);
        // What a charge of holes × outer vertices would allow refuses here.
        let cap = 4 * (20_000 + 2_100);
        assert_eq!(polygons(vec![shape], &limits, &BooleanBudget { max_segment_pairs: cap, ..budget }), Err(GeomError::RegroupOverBudget { cap }));
    }
}
