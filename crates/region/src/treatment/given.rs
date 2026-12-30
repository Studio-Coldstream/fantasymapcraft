//! A whole coast's treatment given to windows ([`super::GivenTreatment`], [`super::treated_in`]):
//! what [`super::treat_in`] keeps of a window, cut from the whole coast's treatment at what the
//! window costs, not what the coast costs.
//!
//! **The index.** Made once with the treatment, and paid for then: every area cut to a window
//! (the shallows' areas, the hatching's and the ripples' spines and inks, in [`super::trim`]'s
//! order) gets a tree over its rings, and every ring a tree over its edges in runs of [`LEAF`],
//! each node with the box of what is under it and its longest edge (on its larger axis). The
//! land's bounds are kept too, so a window reads nothing of the land.
//!
//! **A window.** Where [`super::treat_in`] would cut its areas to what it keeps (`keep`, the
//! window grown by the ink's reach), an area whose box misses `keep` is empty, one whose box lies
//! in it is kept as it is, and only one across its side is cut. The cut is the whole area's
//! boolean with `keep`, the same bits, made from what of the area lies near `keep`: let `l1` be
//! the longest edge of a run that meets `keep` grown by a quantum, `Z` be `keep` grown by
//! `l1 + 2` and `l2` the longest edge of a run that meets `Z`, and `R` be `Z` grown by `l2 + 2`.
//! Each ring whose box meets `R` is walked down its tree: a node whose box misses `R` stands for
//! one edge from its first point to its last, which lies in that box, as the edges it stands for
//! do, so it winds the same round every point of `R` (the box is convex and misses `R`); a run
//! whose box meets `R` is read whole. A ring whose box misses `R` winds 0 in it and is left out.
//! The loops are then made a region (`geom`'s non-zero union) and cut to `keep`. Every edge that
//! comes within a quantum of `keep` is read whole (it lies in `Z`), and every edge that meets `Z`
//! lies inside `R` (it is at most `l2` long), so nothing that stands for a node, which lies
//! outside `R`, crosses it: where the engine rounds a crossing, only an edge that misses `Z` is
//! turned, by under half a quantum, which keeps it more than a quantum from every edge near
//! `keep`. Near `keep` the two booleans see the same edges, whole, and the same winding, so they
//! give the same region in it. A node is read for a step, and a run's points for a step each
//! before they are kept: a window's cut reads the trees down to it and the runs near it (long
//! edges near it widen `R`, so more), not the coast.

use std::sync::Arc;

use fantasymapcraft_base::Limits;
use fantasymapcraft_brush::BrushError;
use fantasymapcraft_geom::{BoolOp, BooleanBudget, GridPoint, GridRect, MultiPolygon, Polygon, Ring};

use super::window::{first_slack, grown, holds, kept, near_the_edge};
use super::{CoastTreatment, Meter, Op, Treated, TreatmentBudget, count, pay, run_op, treat_metered};
use crate::Lod;

/// Edges in a run of a ring's tree.
const LEAF: usize = 32;

/// What is under a node: its box and its longest edge, on its larger axis.
#[derive(Clone, Copy, Debug)]
struct Node {
    bounds: GridRect,
    long: i64,
}

impl Node {
    fn merge(self, other: Node) -> Node {
        Node { bounds: self.bounds.union(other.bounds), long: self.long.max(other.long) }
    }
}

/// A tree over a sequence of leaves, made in pairs from the bottom: `levels[0]` are the leaves,
/// the last level the root.
#[derive(Clone, Debug, Default)]
struct Tree {
    levels: Vec<Vec<Node>>,
}

/// What [`Tree::walk`] meets, in order: the leaves under a node whose box misses the rectangle, or a
/// leaf whose box meets it.
enum Visit {
    Missed { last: usize },
    Leaf(usize),
}

impl Tree {
    /// The bytes its levels keep, by capacity.
    fn heap_bytes(&self) -> Option<u64> {
        let mut total = self.levels.capacity().checked_mul(size_of::<Vec<Node>>())?;
        for level in &self.levels {
            total = total.checked_add(level.capacity().checked_mul(size_of::<Node>())?)?;
        }
        u64::try_from(total).ok()
    }

    fn new(leaves: Vec<Node>) -> Tree {
        let mut levels = vec![leaves];
        while let Some(level) = levels.last().filter(|l| l.len() > 1) {
            let up = level.chunks(2).filter_map(|pair| pair.iter().copied().reduce(Node::merge)).collect();
            levels.push(up);
        }
        Tree { levels }
    }

    fn root(&self) -> Option<Node> {
        self.levels.last().and_then(|l| l.first()).copied()
    }

    /// Every node down to `r`, in order: a node whose box misses `r` or a leaf whose box meets it,
    /// given to `visit`; each node read paid for, a step, before it is read.
    fn walk(&self, r: GridRect, meter: &mut dyn Meter, visit: &mut dyn FnMut(Visit, &mut dyn Meter) -> Result<(), BrushError>) -> Result<(), BrushError> {
        let Some(top) = self.levels.len().checked_sub(1) else { return Ok(()) };
        self.down(top, 0, r, meter, visit)
    }

    fn down(
        &self,
        level: usize,
        at: usize,
        r: GridRect,
        meter: &mut dyn Meter,
        visit: &mut dyn FnMut(Visit, &mut dyn Meter) -> Result<(), BrushError>,
    ) -> Result<(), BrushError> {
        let Some(node) = self.levels.get(level).and_then(|l| l.get(at)) else { return Ok(()) };
        pay(meter, 1)?;
        if !node.bounds.intersects(&r) {
            let leaves = self.levels.first().map_or(0, Vec::len);
            let last = ((at + 1) << level).min(leaves).saturating_sub(1);
            return visit(Visit::Missed { last }, meter);
        }
        if level == 0 {
            return visit(Visit::Leaf(at), meter);
        }
        self.down(level - 1, 2 * at, r, meter, visit)?;
        self.down(level - 1, 2 * at + 1, r, meter, visit)
    }

    /// The longest edge under the leaves whose box meets `r`; read as [`Tree::walk`] reads.
    fn longest(&self, r: GridRect, meter: &mut dyn Meter, leaf: &mut dyn FnMut(usize, &mut dyn Meter) -> Result<i64, BrushError>) -> Result<i64, BrushError> {
        let mut long = 0;
        self.walk(r, meter, &mut |v, meter| {
            if let Visit::Leaf(i) = v {
                long = long.max(leaf(i, meter)?);
            }
            Ok(())
        })?;
        Ok(long)
    }
}

/// The longest edge `a`–`b` on its larger axis.
fn length(a: GridPoint, b: GridPoint) -> i64 {
    a.x.abs_diff(b.x).max(a.y.abs_diff(b.y)).try_into().unwrap_or(i64::MAX)
}

/// One ring's tree: its runs of [`LEAF`] edges, the last closing it.
fn ring_tree(ring: &Ring) -> Tree {
    let points = ring.points();
    let n = points.len();
    let at = |i: usize| points[i % n];
    let leaves = (0..n)
        .step_by(LEAF)
        .map(|start| {
            let end = (start + LEAF).min(n);
            let bounds = GridRect::bounding((start..=end).map(at)).unwrap_or_else(|| GridRect::new(at(start), at(start)));
            let long = (start..end).map(|i| length(at(i), at(i + 1))).max().unwrap_or(0);
            Node { bounds, long }
        })
        .collect();
    Tree::new(leaves)
}

/// One area's trees: over its rings (in [`MultiPolygon::rings`] order), and each ring's, with
/// where each ring is (its polygon, and 0 for the outer ring or a hole's place from 1).
#[derive(Clone, Debug, Default)]
struct AreaIndex {
    rings: Tree,
    each: Vec<Tree>,
    at: Vec<(usize, usize)>,
}

impl AreaIndex {
    /// The bytes its trees and ring places keep, by capacity.
    fn heap_bytes(&self) -> Option<u64> {
        let mut total = self.rings.heap_bytes()?;
        total = total.checked_add(u64::try_from(self.each.capacity().checked_mul(size_of::<Tree>())?).ok()?)?;
        for tree in &self.each {
            total = total.checked_add(tree.heap_bytes()?)?;
        }
        total.checked_add(u64::try_from(self.at.capacity().checked_mul(size_of::<(usize, usize)>())?).ok()?)
    }

    fn new(area: &MultiPolygon) -> AreaIndex {
        let at: Vec<(usize, usize)> = area.polygons().iter().enumerate().flat_map(|(p, polygon)| (0..=polygon.holes().len()).map(move |k| (p, k))).collect();
        let each: Vec<Tree> = area.rings().map(ring_tree).collect();
        // A ring has at least three points, so a tree of at least one run.
        let none = Node { bounds: GridRect::new(GridPoint::new(0, 0), GridPoint::new(0, 0)), long: 0 };
        let rings = Tree::new(each.iter().map(|t| t.root().unwrap_or(none)).collect());
        AreaIndex { rings, each, at }
    }

    /// Ring `i` of `area`, found without reading the rings before it.
    fn ring<'a>(&self, area: &'a MultiPolygon, i: usize) -> Option<&'a Ring> {
        let &(p, k) = self.at.get(i)?;
        let polygon = area.polygons().get(p)?;
        match k.checked_sub(1) {
            None => Some(polygon.outer()),
            Some(h) => polygon.holes().get(h),
        }
    }

    /// The longest edge of a run whose box meets `r`.
    fn longest(&self, r: GridRect, meter: &mut dyn Meter) -> Result<i64, BrushError> {
        self.rings.longest(r, meter, &mut |ring, meter| match self.each.get(ring) {
            Some(tree) => tree.longest(r, meter, &mut |run, _| Ok(tree.levels.first().and_then(|l| l.get(run)).map_or(0, |n| n.long))),
            None => Ok(0),
        })
    }

    /// The loops of `area` (the area this was made from) that wind in `r` as it does there (the
    /// [module](self) docs), each point paid for before it is kept, and charged to the run's byte
    /// account before it is (#673): each point and each loop at twice its size (a list up to twice
    /// as long as it holds). With the bytes so charged, which the caller lets go.
    fn loops(&self, area: &MultiPolygon, r: GridRect, meter: &mut dyn Meter) -> Result<(Vec<Vec<GridPoint>>, u64), BrushError> {
        let (point, list) = (2 * size_of::<GridPoint>() as u64, 2 * size_of::<Vec<GridPoint>>() as u64);
        let mut loops = Vec::new();
        let mut held = 0u64;
        let mut hold = |meter: &mut dyn Meter, bytes: u64| -> Result<(), BrushError> {
            super::hold(meter, bytes)?;
            held = held.saturating_add(bytes);
            Ok(())
        };
        self.rings.walk(r, meter, &mut |v, meter| {
            let Visit::Leaf(i) = v else { return Ok(()) };
            let (Some(ring), Some(tree)) = (self.ring(area, i), self.each.get(i)) else { return Ok(()) };
            let points = ring.points();
            let n = points.len();
            if n == 0 {
                return Ok(());
            }
            let at = |i: usize| points[i % n];
            hold(meter, list.saturating_add(point))?;
            let mut kept = vec![at(0)];
            tree.walk(r, meter, &mut |v, meter| {
                match v {
                    Visit::Missed { last } => {
                        pay(meter, 1)?;
                        hold(meter, point)?;
                        kept.push(at(((last + 1) * LEAF).min(n)));
                    }
                    Visit::Leaf(run) => {
                        let (start, end) = (run * LEAF, ((run + 1) * LEAF).min(n));
                        pay(meter, (end - start) as u64)?;
                        hold(meter, point.saturating_mul((end - start) as u64))?;
                        kept.extend((start + 1..=end).map(at));
                    }
                }
                Ok(())
            })?;
            // The last point closes the ring: its first.
            kept.pop();
            if kept.len() >= 3 {
                loops.push(kept);
            }
            Ok(())
        })?;
        Ok((loops, held))
    }
}

/// The most bytes [`Tree::new`] of `leaves` leaves holds, counted before it is made (#673): its
/// nodes (40 B; the leaves, and above them at most twice what each level holds, at least four),
/// and its levels' list (24 B a level, a level a leaf at most and one more, the list up to twice
/// as long, at least four): within 400 B a leaf and one more.
fn tree_most(leaves: usize) -> u64 {
    u64::try_from(leaves).unwrap_or(u64::MAX).saturating_add(1).saturating_mul(400)
}

/// The most bytes [`AreaIndex::new`] of `area` holds, counted before it is made: each ring's place
/// and tree (16 B and 24 B, the lists up to twice as long, at least four), the tree over its rings
/// and each ring's tree over its runs.
pub(super) fn index_most(area: &MultiPolygon) -> u64 {
    let rings = area.rings().count();
    let each = size_of::<(usize, usize)>() + size_of::<Tree>();
    let lists = u64::try_from(rings.saturating_mul(2).max(4).saturating_mul(each)).unwrap_or(u64::MAX);
    area.rings().map(|r| tree_most(r.points().len().div_ceil(LEAF))).fold(lists.saturating_add(tree_most(rings)), u64::saturating_add)
}

/// The most bytes the indexes of `treated`'s areas hold, counted before they are made: each
/// area's, and their list (up to twice as long as it holds, at least four).
fn indexes_most(treated: &Treated) -> u64 {
    let list = u64::try_from(parts(treated).count().saturating_mul(2).max(4).saturating_mul(size_of::<AreaIndex>())).unwrap_or(u64::MAX);
    parts(treated).map(|a| index_most(a)).fold(list, u64::saturating_add)
}

/// A coast's whole treatment, worked out ahead with an index that cuts a window's part from it at
/// what the window costs ([`super::treated_in`]); with what it was worked out from but the land:
/// the treatment, level of detail, limits and budget, and the land's bounds.
#[derive(Clone, Debug)]
pub struct GivenTreatment {
    treated: Treated,
    treatment: CoastTreatment,
    lod: Lod,
    limits: Limits,
    budget: TreatmentBudget,
    land: Option<GridRect>,
    index: Vec<AreaIndex>,
}

/// The areas a window's treatment is cut to, in [`super::trim`]'s order.
pub(super) fn parts(t: &Treated) -> impl Iterator<Item = &Arc<MultiPolygon>> {
    t.shallows.iter().map(|b| &b.area).chain(t.hatching.iter().chain(t.ripples.iter()).flat_map(|l| [&l.spine, &l.ink]))
}

pub(super) fn parts_mut(t: &mut Treated) -> impl Iterator<Item = &mut Arc<MultiPolygon>> {
    t.shallows.iter_mut().map(|b| &mut b.area).chain(t.hatching.iter_mut().chain(t.ripples.iter_mut()).flat_map(|l| [&mut l.spine, &mut l.ink]))
}

impl GivenTreatment {
    /// [`treat_metered`] of `land`, then indexed: reading the land's bounds and every area's
    /// points is paid to `meter` first, a step a vertex. Near the limits only land bounds are
    /// retained: `treated_in` returns `None`, so a caller can fall back or report the omission.
    pub fn work_out(
        land: &MultiPolygon,
        t: &CoastTreatment,
        lod: Lod,
        limits: &Limits,
        budget: &TreatmentBudget,
        meter: &mut dyn Meter,
    ) -> Result<GivenTreatment, BrushError> {
        // In the run's byte account (#673): the treatment's areas as the treatment left them, its
        // index by its bound before it is made; once it has ended, what it gives
        // ([`GivenTreatment::retained_bytes`]), and on a refusal nothing.
        let kept = |given: &GivenTreatment| given.retained_bytes().unwrap_or(u64::MAX);
        super::balanced(meter, kept, |meter| {
            // Windows already refuse to take a whole treatment near the limits (`given_in`).
            // Keep only its land bounds there: generating offsets first can exceed the extent
            // before the caller gets the chance to fall back or report the omission.
            pay(meter, count(land))?;
            let bounds = land.rings().map(Ring::bounds).reduce(GridRect::union);
            let near = bounds.is_some_and(|b| near_the_edge(b, t, limits));
            let treated = if near { Treated::default() } else { treat_metered(land, t, lod, limits, budget, meter)? };
            pay(meter, parts(&treated).map(|a| count(a)).fold(0, u64::saturating_add))?;
            super::hold(meter, indexes_most(&treated))?;
            Ok(GivenTreatment::indexed(bounds, treated, t, lod, limits, budget))
        })
    }

    /// `treated`, the whole treatment of `land` already worked out under `t`, `lod`, `limits` and
    /// `budget`, with every line's spine intact (engine consequence sets strip them), indexed as
    /// [`GivenTreatment::work_out`] indexes its own, without working it out again: reading the
    /// land's bounds and every area's points is paid to `meter` first, a step a vertex. The caller
    /// vouches that `treated` is that treatment; nothing here checks it.
    pub fn of_treated(
        land: &MultiPolygon,
        treated: Treated,
        t: &CoastTreatment,
        lod: Lod,
        limits: &Limits,
        budget: &TreatmentBudget,
        meter: &mut dyn Meter,
    ) -> Result<GivenTreatment, BrushError> {
        pay(meter, count(land).saturating_add(parts(&treated).map(|a| count(a)).fold(0, u64::saturating_add)))?;
        let bounds = land.rings().map(Ring::bounds).reduce(GridRect::union);
        Ok(GivenTreatment::indexed(bounds, treated, t, lod, limits, budget))
    }

    /// `treated` of a land within `land`, indexed; its reading is already paid for.
    pub(super) fn indexed(land: Option<GridRect>, treated: Treated, t: &CoastTreatment, lod: Lod, limits: &Limits, budget: &TreatmentBudget) -> GivenTreatment {
        let index = parts(&treated).map(|a| AreaIndex::new(a)).collect();
        GivenTreatment { treated, treatment: *t, lod, limits: *limits, budget: *budget, land, index }
    }

    /// `treated`, of a land within `land`, under this one's treatment, level of detail, limits
    /// and budget, its areas indexed: those not `rebuilt` (`rebuilt` runs in [`parts`]' order)
    /// with this one's index for them (they are this one's areas), the others anew.
    pub(super) fn rejoined(&self, land: Option<GridRect>, treated: Treated, rebuilt: &[bool]) -> GivenTreatment {
        let index = parts(&treated).zip(&self.index).zip(rebuilt).map(|((area, old), &again)| if again { AreaIndex::new(area) } else { old.clone() }).collect();
        GivenTreatment { treated, treatment: self.treatment, lod: self.lod, limits: self.limits, budget: self.budget, land, index }
    }

    /// The bytes its list of indexes and the indexes of the areas not `rebuilt` hold: what
    /// [`GivenTreatment::rejoined`] copies.
    pub(super) fn index_bytes(&self, rebuilt: &[bool]) -> u64 {
        let list = u64::try_from(self.index.len().saturating_mul(2).max(4).saturating_mul(size_of::<AreaIndex>())).unwrap_or(u64::MAX);
        let kept = self.index.iter().zip(rebuilt).filter(|(_, again)| !**again);
        kept.map(|(index, _)| index.heap_bytes().unwrap_or(u64::MAX)).fold(list, u64::saturating_add)
    }

    /// Whether the land is so near the coordinate limits that `treated_in` returns `None` for
    /// every window near it: what [`GivenTreatment::work_out`] keeps is then empty.
    pub fn near_limits(&self) -> bool {
        self.land.is_some_and(|b| near_the_edge(b, &self.treatment, &self.limits))
    }

    /// The whole coast's treatment; empty when [`GivenTreatment::work_out`] made it
    /// [near the limits](GivenTreatment::near_limits).
    pub fn treated(&self) -> &Treated {
        &self.treated
    }

    pub fn treatment(&self) -> &CoastTreatment {
        &self.treatment
    }

    pub fn lod(&self) -> Lod {
        self.lod
    }

    pub fn limits(&self) -> &Limits {
        &self.limits
    }

    pub fn budget(&self) -> &TreatmentBudget {
        &self.budget
    }

    /// The bytes it keeps on the heap, by capacity: the treatment's areas (spines too) and their
    /// index; `None` past `u64::MAX`. What a host keeping it counts.
    pub fn retained_bytes(&self) -> Option<u64> {
        let mut total = u64::try_from(self.index.capacity().checked_mul(size_of::<AreaIndex>())?).ok()?;
        for area in parts(&self.treated) {
            total = total.checked_add(area.heap_bytes()?)?;
        }
        for index in &self.index {
            total = total.checked_add(index.heap_bytes()?)?;
        }
        let lists = self.treated.shallows.capacity() * size_of::<super::TreatedBand>() + self.treated.ripples.capacity() * size_of::<super::TreatedLine>();
        total.checked_add(u64::try_from(lists).ok()?)
    }
}

/// [`super::treated_in`] (see there and the [module](self) docs). In the run's byte account
/// (#673), once it has ended, only the areas it cut stay charged (the rest are `given`'s), and on a
/// refusal nothing.
pub(super) fn given_in(given: &GivenTreatment, window: GridRect, meter: &mut dyn Meter) -> Result<Option<Treated>, BrushError> {
    let kept = |out: &Option<Treated>| out.as_ref().map_or(0, |out| cut_bytes(given, out));
    super::balanced(meter, kept, |meter| given_in_counted(given, window, meter))
}

/// The bytes of the areas of `out` that are not `given`'s own: those a window cut.
fn cut_bytes(given: &GivenTreatment, out: &Treated) -> u64 {
    let cut = parts(out).zip(parts(&given.treated)).filter(|(a, g)| !Arc::ptr_eq(a, g));
    cut.map(|(a, _)| super::bytes_of(a)).fold(0, u64::saturating_add)
}

/// [`given_in`], what it holds charged to the meter's byte account as it goes.
fn given_in_counted(given: &GivenTreatment, window: GridRect, meter: &mut dyn Meter) -> Result<Option<Treated>, BrushError> {
    let (t, limits) = (&given.treatment, &given.limits);
    // `treat_in`'s decisions, in its order, from the land's bounds kept.
    let Some(bounds) = given.land else { return Ok(Some(Treated::default())) };
    let Some(keep) = kept(window, t, limits) else { return Ok(Some(Treated::default())) };
    if near_the_edge(bounds, t, limits) {
        return Ok(None);
    }
    let whole = &given.treated;
    if holds(grown(grown(keep, t.change_reach()), first_slack(t)), bounds) {
        // `treat_in`'s whole coast, uncut.
        return Ok(Some(whole.clone()));
    }
    // `treat_in` keeps only `keep`: from the land near it, the same bits as the whole coast's
    // there (`src/treatment/window.rs`), or from the whole land, cut to it.
    let (lo, hi) = (keep.min(), keep.max());
    let ring = Ring::new([lo, GridPoint::new(hi.x, lo.y), hi, GridPoint::new(lo.x, hi.y)], limits)?;
    let rect = MultiPolygon::new([Polygon::new(ring, [])]);
    let mut out = whole.clone();
    for (area, index) in parts_mut(&mut out).zip(&given.index) {
        *area = cut(area, index, keep, &rect, limits, &given.budget.boolean, meter)?;
    }
    out.vertices = out.areas().map(|a| count(a)).sum();
    Ok(Some(out))
}

/// `area` cut to `keep` (`rect`, its ring), as [`super::trim`] cuts it, from what of it lies near
/// `keep` (the [module](self) docs); the loops and each boolean's estimate paid first.
fn cut(
    area: &Arc<MultiPolygon>,
    index: &AreaIndex,
    keep: GridRect,
    rect: &MultiPolygon,
    limits: &Limits,
    budget: &BooleanBudget,
    meter: &mut dyn Meter,
) -> Result<Arc<MultiPolygon>, BrushError> {
    let Some(root) = index.rings.root() else { return Ok(Arc::clone(area)) };
    if !root.bounds.intersects(&keep) {
        return Ok(Arc::new(MultiPolygon::empty()));
    }
    if holds(keep, root.bounds) {
        return Ok(Arc::clone(area));
    }
    let l1 = index.longest(grown(keep, 1), meter)?;
    let z = grown(keep, l1.saturating_add(2));
    let l2 = index.longest(z, meter)?;
    // The loops, charged to the run's byte account as they are read (`AreaIndex::loops`), let go
    // once the region near the window is made of them, and that region once the cut is made of it.
    let (loops, held) = index.loops(area, grown(z, l2.saturating_add(2)), meter)?;
    if loops.is_empty() {
        super::let_go(meter, held);
        return Ok(Arc::new(MultiPolygon::empty()));
    }
    let near = run_op(meter, Op::Loops(&loops), limits, budget)?;
    super::let_go(meter, held);
    drop(loops);
    let out = run_op(meter, Op::Boolean { a: &near, b: rect, op: BoolOp::Intersection }, limits, budget)?;
    super::let_go(meter, super::bytes_of(&near));
    Ok(Arc::new(out))
}
