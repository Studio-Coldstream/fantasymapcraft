//! A kept treatment worked out again near an edit ([`super::treat_again`], #513): the whole
//! coast's treatment of the land after an edit, from the one kept for the land before and a window
//! around the change, never an approximation of it.
//!
//! **The design.** Let `changed` hold every land edge the edit changed and `C` be it grown by
//! [`CoastTreatment::change_reach_over`] the kept treatment's [`Treated::long_edge`]: outside `C`
//! the old and new treatments are the same point sets, so an edge of either that lies outside `C`
//! is an edge of both (its ends are turns of both boundaries). Let `S` be `C` grown by an edge's
//! reach (and the long edge) and two quanta, and `W` be `S` grown by two: [`super::treat_in`] of
//! the land after in `W` gives every area cut to `W` grown by the ink's reach, the whole
//! coast's bits there, so its edges whose box lies in `S` (none touch that cut) are the new
//! area's there. Every new edge is then either one of those or, its box not in `S`, an old edge,
//! as long as no edge of either whose box is not in `S` comes within a quantum of `C` (checked on
//! every edge read; a cut piece's rounding turns it by less than a quantum). So each area is
//! **made of edges, not cut**: the old area's polygons whose box misses `S` are kept as they are;
//! the rest of its rings, less their edges in `S`, and the window's edges in `S` are joined end to
//! end into loops and made a region by `geom`'s non-zero union, which is canonical: the whole
//! coast's area, the same bits, with no seam and no point added, however many edits follow.
//!
//! **When it works it all out instead** ([`Again::WorkItOut`], never an approximate answer): land
//! within the treatment's reach of the map's edge (before or after; [`super::treat_in`] works it
//! out under other limits there), a coarsened treatment before or in the window (a cell's plan
//! may then depend on what lies outside it), a window whose long edges pass the reach it was
//! made for, again and again ([`REACHES`]), an edge of either near `C` that does not lie in `S` (a long edge along an
//! axis), loops that do not close, a part drawn otherwise, and a window too wide to be worth it
//! (measured, [`WORTH`]).
//!
//! **What it reads.** The window's treatment reads the land's rings once for their bounds (as
//! [`super::treat_in`] does) and the coast near the window; the join reads, once each, every
//! ring of a polygon whose box meets `S` (on a coast with one long ripple round it, that ripple
//! whole), makes them one region, and indexes the areas it made again
//! ([`GivenTreatment::work_out`]'s index): those three follow the polygons the change touches, not
//! the window. Areas it leaves alone keep their allocation and their index.

use std::collections::BTreeMap;
use std::sync::Arc;

use fantasymapcraft_brush::BrushError;
use fantasymapcraft_geom::{GridPoint, GridRect, MultiPolygon, Polygon, Ring};

use super::given::parts;
use super::window::{Asked, covered, first_slack, grown, holds, near_the_edge, treat_near};
use super::{CoastTreatment, GivenTreatment, Meter, Op, Treated, Worked, count, edge_reach, pay, run_op};

/// The most a window may cover of the land's box, by area, for a treatment worked out again near
/// an edit to be worth it, measured: past it the whole coast is worked out ([`Whole::Wide`]). On a
/// generated tile of 7,370 vertices (World Parchment, release) a window covering 6 % of its box
/// took 0.64 s against the whole's 0.75 s, and more as it grew (1.8 s at 58 %); at 1 to 2 % (15k
/// vertices) 0.7 s against 1.8 s. The box's share stands in for the coast's: on land sparser in
/// its box than generated land it lets wider windows through.
pub const WORTH: f64 = 0.05;

/// How many reaches a window is tried at, each made for the long edge the one before found.
const REACHES: usize = 3;

/// What [`super::treat_again`] gives: the whole coast's treatment of the land after the edit, or
/// that it must be worked out whole, and why.
#[derive(Debug)]
pub enum Again {
    /// The kept treatment joined to the window's: what [`GivenTreatment::work_out`] of the land
    /// after gives, the same bits in every area and spine.
    Joined(Box<GivenTreatment>),
    /// Not done here: work it all out ([`GivenTreatment::work_out`]).
    WorkItOut(Whole),
}

/// Why a treatment must be worked out whole ([`Again::WorkItOut`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Whole {
    /// Land within the treatment's reach of the map's edge, before or after.
    NearTheEdge,
    /// A treatment coarsened somewhere, before or in the window.
    Coarsened,
    /// The window's long edges pass the reach it was made for, again and again, or the coast near it for them is the whole coast.
    LongEdge,
    /// The window covers more of the land's box than [`WORTH`], or the land cut for it holds the
    /// whole land.
    Wide,
    /// An edge near the change does not lie in the window (a long edge along an axis), or the
    /// loops do not close.
    Seam,
    /// A part drawn otherwise in the window (another number of bands or ripples).
    Parts,
}

/// [`super::treat_again`] (see the [module](self) docs). In the run's byte account (#673), once
/// it has ended, only what the result does not share with `before` stays charged.
pub(super) fn treat_again(before: &GivenTreatment, land: &MultiPolygon, changed: GridRect, worth: f64, meter: &mut dyn Meter) -> Result<Again, BrushError> {
    let kept = |out: &Again| match out {
        Again::Joined(given) => joined_bytes(before, given),
        Again::WorkItOut(_) => 0,
    };
    super::balanced(meter, kept, |meter| again_counted(before, land, changed, worth, meter))
}

/// The bytes `given` keeps that `before` does not share with it.
fn joined_bytes(before: &GivenTreatment, given: &GivenTreatment) -> u64 {
    let shared = parts(given.treated()).zip(parts(before.treated())).filter(|(a, b)| Arc::ptr_eq(a, b)).map(|(a, _)| super::bytes_of(a));
    given.retained_bytes().unwrap_or(u64::MAX).saturating_sub(shared.fold(0, u64::saturating_add))
}

fn again_counted(before: &GivenTreatment, land: &MultiPolygon, changed: GridRect, worth: f64, meter: &mut dyn Meter) -> Result<Again, BrushError> {
    let (t, lod, limits, budget) = (before.treatment(), before.lod(), before.limits(), before.budget());
    let coast = count(land);
    if coast > u64::from(budget.max_vertices) {
        // What the whole treatment answers.
        return Err(BrushError::TooManyVertices { cap: budget.max_vertices });
    }
    pay(meter, coast)?;
    let Some(bounds) = land.rings().map(Ring::bounds).reduce(GridRect::union) else {
        // No land after: no treatment.
        return Ok(Again::Joined(Box::new(GivenTreatment::indexed(None, Treated::default(), t, lod, limits, budget))));
    };
    if before.near_limits() || near_the_edge(bounds, t, limits) {
        return Ok(Again::WorkItOut(Whole::NearTheEdge));
    }
    if before.treated().coarsened > 0 {
        return Ok(Again::WorkItOut(Whole::Coarsened));
    }
    let mut long = before.treated().long_edge.max(edge_reach(t.reach()));
    for _ in 0..REACHES {
        let c = grown(changed, t.change_reach_over(long));
        let s = grown(c, long.saturating_add(2));
        let w = grown(s, 2);
        if !worth_it(w, bounds, t, worth) {
            return Ok(Again::WorkItOut(Whole::Wide));
        }
        let window = match treat_near(&Asked { land, window: w, t, lod, limits, budget }, long, meter)? {
            Some(Worked::Out(window)) => window,
            Some(Worked::LongEdge(found)) => {
                long = found;
                continue;
            }
            None => break,
        };
        let held = super::treated_bytes(&window);
        let out = if window.coarsened > 0 { Again::WorkItOut(Whole::Coarsened) } else { join(before, &window, (bounds, coast), s, grown(c, 1), meter)? };
        super::let_go(meter, held);
        return Ok(out);
    }
    Ok(Again::WorkItOut(Whole::LongEdge))
}

/// Whether a window `w` is worth working out instead of the land within `bounds`: it covers at
/// most `worth` of their box ([`WORTH`]), and the land [`super::treat_in`] cuts for it does not
/// hold all of the land (it would work the whole coast out).
fn worth_it(w: GridRect, bounds: GridRect, t: &CoastTreatment, worth: f64) -> bool {
    let cut = grown(grown(grown(w, t.ink_reach()), t.change_reach()), first_slack(t));
    covered(w, bounds) <= worth && !holds(cut, bounds)
}

/// `before`'s treatment joined to `window`'s (the [module](self) docs): `None` of a part where
/// the seam's check fails.
fn join(
    before: &GivenTreatment,
    window: &Treated,
    (bounds, coast): (GridRect, u64),
    s: GridRect,
    c: GridRect,
    meter: &mut dyn Meter,
) -> Result<Again, BrushError> {
    let old = before.treated();
    let same_lines = |a: &[super::TreatedLine], b: &[super::TreatedLine]| {
        a.len() == b.len() && a.iter().zip(b).all(|(x, y)| x.distance == y.distance && x.opacity == y.opacity)
    };
    // No land in the window's cut: nothing drawn in it, every part empty there.
    let none = window.shallows.is_empty() && window.hatching.is_none() && window.ripples.is_empty();
    let same = old.thinned == window.thinned
        && old.shallows.len() == window.shallows.len()
        && old.shallows.iter().zip(&window.shallows).all(|(x, y)| x.distance == y.distance && x.alpha == y.alpha)
        && same_lines(old.hatching.as_slice(), window.hatching.as_slice())
        && same_lines(&old.ripples, &window.ripples);
    if !same && !none {
        return Ok(Again::WorkItOut(Whole::Parts));
    }
    let empty = Arc::new(MultiPolygon::empty());
    let cuts: Vec<&Arc<MultiPolygon>> = if same { parts(window).collect() } else { parts(old).map(|_| &empty).collect() };
    let (limits, budget) = (before.limits(), &before.budget().boolean);
    let mut out = old.clone();
    let mut made = Vec::new();
    for (area, cut) in super::given::parts_mut(&mut out).zip(cuts) {
        match joined(area, cut, s, c, limits, budget, meter)? {
            Joined::Seam => {
                made.iter().for_each(|a: &Arc<MultiPolygon>| super::let_go(meter, super::bytes_of(a)));
                return Ok(Again::WorkItOut(Whole::Seam));
            }
            Joined::Same => {}
            Joined::Made(region) => {
                *area = Arc::new(region);
                made.push(Arc::clone(area));
            }
        }
    }
    out.long_edge = old.long_edge.max(window.long_edge);
    out.coast_vertices = coast;
    out.vertices = out.areas().map(|a| count(a)).sum();
    let rebuilt: Vec<bool> = parts(&out).zip(parts(old)).map(|(a, b)| !Arc::ptr_eq(a, b)).collect();
    let again = || parts(&out).zip(&rebuilt).filter(|(_, r)| **r).map(|(a, _)| a);
    pay(meter, again().map(|a| count(a)).fold(0, u64::saturating_add))?;
    // The indexes made anew; those kept are copied with their trees.
    let copied = before.index_bytes(&rebuilt);
    super::hold(meter, again().map(|a| super::given::index_most(a)).fold(copied, u64::saturating_add))?;
    Ok(Again::Joined(Box::new(before.rejoined(Some(bounds), out, &rebuilt))))
}

/// One area joined.
enum Joined {
    /// The old area as it is.
    Same,
    Made(MultiPolygon),
    Seam,
}

/// What a ring's edges taken from it make: how many points, in how many paths and loops.
#[derive(Clone, Copy, Default)]
struct Taken {
    points: u64,
    paths: u64,
    loops: u64,
}

/// The old area `area` with its edges in `s` replaced by `cut`'s (the [module](self) docs);
/// [`Joined::Seam`] where an edge of either not in `s` comes within `c` (the change's reach grown
/// by a quantum) or the loops do not close. Every point read or copied is paid for first, and
/// every buffer charged to the run's byte account before it is made; of those only what the area
/// made holds stays charged.
fn joined(
    area: &MultiPolygon,
    cut: &MultiPolygon,
    s: GridRect,
    c: GridRect,
    limits: &fantasymapcraft_base::Limits,
    budget: &fantasymapcraft_geom::BooleanBudget,
    meter: &mut dyn Meter,
) -> Result<Joined, BrushError> {
    let touched = |p: &Polygon| p.outer().bounds().intersects(&s);
    let size = |p: &Polygon| p.rings().map(|r| r.points().len() as u64).sum::<u64>();
    // The window's edges in `s`, and then the old area's outside it: counted, its others checked.
    pay(meter, count(cut))?;
    let mut taken = Taken::default();
    if !cut.rings().all(|ring| tally(ring, s, c, true, &mut taken)) {
        return Ok(Joined::Seam);
    }
    if taken.points == 0 && !area.polygons().iter().any(touched) {
        return Ok(Joined::Same);
    }
    for polygon in area.polygons().iter().filter(|p| touched(p)) {
        pay(meter, size(polygon))?;
        if !polygon.rings().all(|ring| tally(ring, s, c, false, &mut taken)) {
            return Ok(Joined::Seam);
        }
    }
    // The paths and loops, and the loops linked from the paths beside them, with the starts they
    // are found by.
    let lists = taken.paths.saturating_add(taken.loops);
    let found = super::map_bytes(usize::try_from(taken.paths).unwrap_or(usize::MAX), size_of::<(GridPoint, Vec<usize>)>());
    let each = (4 * size_of::<usize>() + size_of::<bool>()) as u64;
    let held = super::loop_bytes(taken.points, lists).saturating_mul(2).saturating_add(found).saturating_add(taken.paths.saturating_mul(each));
    super::hold(meter, held)?;
    let loops = {
        let mut paths: Vec<Vec<GridPoint>> = Vec::new();
        let mut loops: Vec<Vec<GridPoint>> = Vec::new();
        cut.rings().for_each(|ring| runs(ring, s, true, &mut paths, &mut loops));
        area.polygons().iter().filter(|p| touched(p)).flat_map(Polygon::rings).for_each(|ring| runs(ring, s, false, &mut paths, &mut loops));
        link(paths).map(|linked| {
            loops.extend(linked);
            loops
        })
    };
    let Some(loops) = loops else {
        super::let_go(meter, held);
        return Ok(Joined::Seam);
    };
    let region = run_op(meter, Op::Loops(&loops), limits, budget);
    drop(loops);
    super::let_go(meter, held);
    let region = region?;
    // The polygons the change does not touch, copied beside the region's: both lists and their
    // points, at most, while the region's own are still held. The list is charged three times
    // over: grown by doubling, and the scratch space of `MultiPolygon::new`'s stable sort, which
    // may be as long as the list.
    let untouched = || area.polygons().iter().filter(|p| !touched(p));
    pay(meter, untouched().map(size).fold(0, u64::saturating_add))?;
    let own = super::bytes_of(&region);
    let list = ((untouched().count() + region.polygons().len()).max(2) * 3 * size_of::<Polygon>()) as u64;
    let copies = untouched().map(|p| p.heap_bytes().unwrap_or(u64::MAX)).fold(own.saturating_add(list), u64::saturating_add);
    super::hold(meter, copies)?;
    let made = MultiPolygon::new(untouched().chain(region.polygons()).cloned());
    drop(region);
    // What was charged becomes what the area made holds (never more).
    super::let_go(meter, own.saturating_add(copies).saturating_sub(super::bytes_of(&made)));
    Ok(Joined::Made(made))
}

/// Whether the edge from `a` to `b` lies in `s` (`inner`) or not (else).
fn takes(a: GridPoint, b: GridPoint, s: GridRect, inner: bool) -> bool {
    holds(s, GridRect::new(a, b)) == inner
}

/// Counts what [`runs`] takes from `ring` into `taken`; `false` where an edge not in `s` comes
/// within `c`.
fn tally(ring: &Ring, s: GridRect, c: GridRect, inner: bool, taken: &mut Taken) -> bool {
    let points = ring.points();
    let edges = || points.iter().zip(points.iter().cycle().skip(1)).map(|(a, b)| (*a, *b));
    let Some(last) = edges().last() else { return true };
    let mut before = takes(last.0, last.1, s, inner);
    let (mut own, mut paths) = (0u64, 0u64);
    for (a, b) in edges() {
        let e = GridRect::new(a, b);
        if !holds(s, e) && e.intersects(&c) {
            return false;
        }
        let now = takes(a, b, s, inner);
        own += u64::from(now);
        paths += u64::from(now && !before);
        before = now;
    }
    if own == points.len() as u64 {
        taken.loops += 1;
    }
    // A path has a point more than its edges.
    taken.points += own + paths;
    taken.paths += paths;
    true
}

/// The runs of `ring`'s edges that lie in `s` (`inner`) or not (else), as paths, a ring taken
/// whole as a loop.
fn runs(ring: &Ring, s: GridRect, inner: bool, paths: &mut Vec<Vec<GridPoint>>, loops: &mut Vec<Vec<GridPoint>>) {
    let points = ring.points();
    let n = points.len();
    let at = |i: usize| points[i % n];
    // Edge `i` runs from point `i` to the next.
    let taken = |i: usize| takes(at(i), at(i + 1), s, inner);
    let Some(first_left) = (0..n).find(|&i| !taken(i)) else {
        loops.push(points.to_vec());
        return;
    };
    let mut run: Vec<GridPoint> = Vec::new();
    for k in 1..=n {
        let i = first_left + k;
        if taken(i) {
            if run.is_empty() {
                run.push(at(i));
            }
            run.push(at(i + 1));
        } else if !run.is_empty() {
            paths.push(std::mem::take(&mut run));
        }
    }
}

/// The paths joined end to start into closed loops; `None` where one ends where none starts.
fn link(paths: Vec<Vec<GridPoint>>) -> Option<Vec<Vec<GridPoint>>> {
    let mut starts: BTreeMap<GridPoint, Vec<usize>> = BTreeMap::new();
    for (i, p) in paths.iter().enumerate() {
        starts.entry(*p.first()?).or_default().push(i);
    }
    let mut used = vec![false; paths.len()];
    let mut loops = Vec::new();
    for i in 0..paths.len() {
        if used[i] {
            continue;
        }
        used[i] = true;
        let mut lp = paths[i].clone();
        let start = *lp.first()?;
        loop {
            let end = *lp.last()?;
            if end == start {
                lp.pop();
                break;
            }
            let next = starts.get_mut(&end)?.iter().copied().find(|&j| !used[j])?;
            used[next] = true;
            lp.extend_from_slice(paths[next].get(1..)?);
        }
        loops.push(lp);
    }
    Some(loops)
}
