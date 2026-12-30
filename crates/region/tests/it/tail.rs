//! The worker-computed rough tail (P1-C2): one worker or many give the same results, a worker
//! only moves forward, a result is the stored outline at the pen and fades in behind it, and the
//! end of the stroke is the dry edge.

use std::collections::BTreeMap;

use fantasymapcraft_base::{Explain, Limits, Mu, ObjectId, Seed};
use fantasymapcraft_brush::{BodyBudget, BrushError, ChainVertex, Evaluator, IncrementalChain, Spine};
use fantasymapcraft_brush_model::{Mode, Outline, Overrides, Owner};
use fantasymapcraft_geom::{BoolOp, BooleanBudget, GridPoint, MultiPolygon, Ring, boolean};
use fantasymapcraft_region::tail::{CALM_FADE_AMPS, Join, TailResult, TailSetup, TailWorker, Tip, rim_jumps};
use fantasymapcraft_region::{EdgeBudget, EdgeStyle, FillRule, Lod, RegionBudget, boundary_samples, derive, stack_apply};

use crate::{Q, land_rough, spiral};

const STROKE: u64 = 9;

fn id(n: u64) -> ObjectId {
    ObjectId::from_raw(n).unwrap()
}

/// Land under the stroke: a square whose coast the stroke crosses, with a narrow inlet.
fn committed() -> Outline {
    let poly = |points: &[(i64, i64)]| {
        let ring: Vec<GridPoint> = points.iter().map(|&(x, y)| GridPoint::new(x, y)).collect();
        MultiPolygon::from_loops(&[ring], &Limits::default(), &BooleanBudget::default()).unwrap()
    };
    let land = poly(&[(-100 * Q, -100 * Q), (100 * Q, -100 * Q), (100 * Q, 100 * Q), (-100 * Q, 100 * Q)]);
    let inlet = poly(&[(60 * Q, -2 * Q), (101 * Q, -2 * Q), (101 * Q, 2 * Q), (60 * Q, 2 * Q)]);
    let mut outline = Outline::empty();
    for (n, (body, mode)) in [(land, Mode::Add), (inlet, Mode::Remove)].into_iter().enumerate() {
        outline = stack_apply(&outline, &body, mode, id(n as u64 + 1), &Limits::default(), &RegionBudget::default()).unwrap().outline;
    }
    outline
}

fn styles(outline: &Outline) -> BTreeMap<Owner, EdgeStyle> {
    let rough = |seed| EdgeStyle::of(&land_rough(), Seed(seed), 1.0, &Overrides::default()).unwrap();
    let mut s: BTreeMap<Owner, EdgeStyle> = outline.owners().map(|o| (o, rough(o.id().raw()))).collect();
    s.insert(Owner::Entry(id(STROKE)), rough(STROKE));
    s
}

/// One revision's chain: its stable vertices and its provisional tail.
struct Revision {
    stable: Vec<ChainVertex>,
    tail: Vec<ChainVertex>,
}

/// The revisions of a stroke fed `chunk` knots at a time, the last after the chain's finish.
fn revisions(chunk: usize) -> (Evaluator, Vec<Revision>) {
    revisions_swerving(chunk, 0)
}

/// [`revisions`] with each provisional knot `swerve` quanta to the side of the knot that comes:
/// a predicted tip the pen does not follow.
fn revisions_swerving(chunk: usize, swerve: i64) -> (Evaluator, Vec<Revision>) {
    let (recipe, limits) = (land_rough(), Limits::default());
    let evaluator = Evaluator::new(&recipe, 1.0, &Overrides::default(), Mu(0.0)).unwrap();
    let spine = Spine::new(evaluator.tolerance(), BodyBudget::of(&recipe.budget).max_chain_vertices, &limits).unwrap();
    let mut chain = IncrementalChain::new(evaluator.clone(), spine);
    // Across the coast and the inlet, out to sea and back.
    let path = spiral(48, 0.9, 130.0 * Q as f64);
    let mut out = Vec::new();
    for (n, knots) in path.chunks(chunk).enumerate() {
        chain.push(knots, None).unwrap();
        // A provisional knot past the final ones, as the Hand gives.
        let provisional: Vec<_> = path
            .get((n + 1) * chunk)
            .copied()
            .map(|mut k| {
                k.x += swerve;
                k.y -= swerve;
                k
            })
            .into_iter()
            .collect();
        out.push(Revision { stable: chain.stable_vertices().to_vec(), tail: chain.tail(&provisional, None).unwrap() });
    }
    chain.finish(None).unwrap();
    out.push(Revision { stable: chain.stable_vertices().to_vec(), tail: Vec::new() });
    (evaluator, out)
}

/// The revisions of a stroke along `path`, fed `chunk` knots at a time (a provisional knot past
/// them, as the Hand gives), the last after the chain's finish.
fn revisions_along(path: &[fantasymapcraft_brush_model::Knot], chunk: usize) -> (Evaluator, Vec<Revision>) {
    let (recipe, limits) = (land_rough(), Limits::default());
    let evaluator = Evaluator::new(&recipe, 1.0, &Overrides::default(), Mu(0.0)).unwrap();
    let spine = Spine::new(evaluator.tolerance(), BodyBudget::of(&recipe.budget).max_chain_vertices, &limits).unwrap();
    let mut chain = IncrementalChain::new(evaluator.clone(), spine);
    let mut out = Vec::new();
    for (n, knots) in path.chunks(chunk).enumerate() {
        chain.push(knots, None).unwrap();
        let provisional: Vec<_> = path.get((n + 1) * chunk).copied().into_iter().collect();
        out.push(Revision { stable: chain.stable_vertices().to_vec(), tail: chain.tail(&provisional, None).unwrap() });
    }
    chain.finish(None).unwrap();
    out.push(Revision { stable: chain.stable_vertices().to_vec(), tail: Vec::new() });
    (evaluator, out)
}

/// The revisions of a stroke along `path`, fed `chunk` knots at a time, the last after the chain's
/// finish; every other revision predicts the knot `ahead` knots on (a long predicted tip the next
/// revision takes back), the others none.
fn revisions_predicting(path: &[fantasymapcraft_brush_model::Knot], chunk: usize, ahead: usize) -> (Evaluator, Vec<Revision>) {
    let (recipe, limits) = (land_rough(), Limits::default());
    let evaluator = Evaluator::new(&recipe, 1.0, &Overrides::default(), Mu(0.0)).unwrap();
    let spine = Spine::new(evaluator.tolerance(), BodyBudget::of(&recipe.budget).max_chain_vertices, &limits).unwrap();
    let mut chain = IncrementalChain::new(evaluator.clone(), spine);
    let mut out = Vec::new();
    for (n, knots) in path.chunks(chunk).enumerate() {
        chain.push(knots, None).unwrap();
        let provisional: Vec<_> = if n % 2 == 0 { path.get((n + 1) * chunk + ahead).copied().into_iter().collect() } else { Vec::new() };
        out.push(Revision { stable: chain.stable_vertices().to_vec(), tail: chain.tail(&provisional, None).unwrap() });
    }
    chain.finish(None).unwrap();
    out.push(Revision { stable: chain.stable_vertices().to_vec(), tail: Vec::new() });
    (evaluator, out)
}

fn worker(evaluator: &Evaluator, committed: &Outline, lod: Lod) -> TailWorker {
    worker_in(evaluator, committed, lod, Mode::Add)
}

fn worker_in(evaluator: &Evaluator, committed: &Outline, lod: Lod, mode: Mode) -> TailWorker {
    let recipe = land_rough();
    TailWorker::new(TailSetup {
        committed: committed.clone(),
        owner: id(STROKE),
        mode,
        recipe: &recipe,
        evaluator,
        styles: styles(committed).into(),
        lod,
        limits: Limits::default(),
        body: BodyBudget::of(&recipe.budget),
        edge: EdgeBudget::default(),
    })
    .unwrap()
}

/// The same result, but for whether its cell factors were reused and what finding them read.
fn same(a: &TailResult, b: &TailResult) -> bool {
    let mut b = b.clone();
    b.detailed.stats.fresh = a.detailed.stats.fresh;
    // What finding the reused state read follows the derivation before, which differs by worker.
    b.detailed.stats.compared_nodes = a.detailed.stats.compared_nodes;
    b.detailed.stats.work = a.detailed.stats.work;
    *a == b
}

/// Criterion 9: whichever worker computes a revision, and whichever revisions it computed before,
/// the result is the same; and the result after the chain's finish is the dry edge of the
/// speculative outline (no calm). With the calm (P1-C2) and without it (land edge v2; fix round 5).
#[test]
fn one_worker_or_many_give_identical_results() {
    let committed = committed();
    let lod = Lod { mu_per_px: 1.0 };
    let (evaluator, revs) = revisions(3);
    assert!(revs.len() > 10);
    for calm in [true, false] {
        let make = || {
            let w = worker(&evaluator, &committed, lod);
            if calm { w } else { w.without_calm() }
        };
        let mut one = make();
        let all: Vec<TailResult> = revs.iter().enumerate().map(|(r, v)| one.compute(r as u64 + 1, &v.stable, &v.tail).unwrap()).collect();
        assert!(all.iter().any(|r| r.calmed) == calm, "calm {calm}");
        assert!(all.iter().any(|r| r.detailed.stats.reduced_cells > 0 || r.detailed.stats.zeroed_cells > 0));

        // Three workers taking revisions in turn, and one taking only every fourth.
        let mut many: Vec<TailWorker> = (0..3).map(|_| make()).collect();
        let mut sparse = make();
        for (r, v) in revs.iter().enumerate() {
            let revision = r as u64 + 1;
            let theirs = many[r % 3].compute(revision, &v.stable, &v.tail).unwrap();
            assert!(same(&theirs, &all[r]), "calm {calm}: revision {revision} differs between one worker and three");
            // Land edge v2: the factors a host hands the GPU are the same too.
            assert!(theirs.detailed.factors() == all[r].detailed.factors(), "calm {calm}: revision {revision}: the factors differ");
            if r % 4 == 3 || r + 1 == revs.len() {
                assert!(
                    same(&sparse.compute(revision, &v.stable, &v.tail).unwrap(), &all[r]),
                    "calm {calm}: revision {revision} differs for a worker that skipped"
                );
            }
        }
        // The last result has no provisional tail: it is the dry edge of its outline.
        let last = all.last().unwrap();
        let dry = derive(&last.outline, &styles(&last.outline), lod, &Limits::default(), &EdgeBudget::default(), None).unwrap();
        assert!(!last.calmed && last.detailed.rings().eq(dry.rings()));
        if !calm {
            // Uncalmed, every result is the dry edge of its own speculative outline.
            for r in &all {
                let dry = derive(&r.outline, &styles(&r.outline), lod, &Limits::default(), &EdgeBudget::default(), None).unwrap();
                assert!(r.detailed.rings().eq(dry.rings()), "revision {}: an uncalmed result is not its outline's dry edge", r.revision);
            }
        }
    }
}

fn len(x: f64, y: f64) -> f64 {
    (x * x + y * y).sqrt()
}

fn distance_to(edges: &[(GridPoint, GridPoint)], p: GridPoint) -> f64 {
    edges.iter().fold(f64::INFINITY, |least, &(a, b)| {
        let (ex, ey, px, py) = ((b.x - a.x) as f64, (b.y - a.y) as f64, (p.x - a.x) as f64, (p.y - a.y) as f64);
        let t = ((px * ex + py * ey) / (ex * ex + ey * ey)).clamp(0.0, 1.0);
        least.min(len(px - t * ex, py - t * ey))
    })
}

/// The join's bound: inside the provisional tail's discs a result is the stored outline; behind
/// them its distance from the stored outline grows at most linearly over the fade, and it is
/// whole beyond. Not calmed, the same revision is rough at the pen.
#[test]
fn a_result_is_smooth_at_the_pen_and_fades_in_behind_it() {
    let committed = committed();
    let (evaluator, revs) = revisions(4);
    let mut w = worker(&evaluator, &committed, Lod { mu_per_px: 1.0 });
    let amp = styles(&committed).get(&Owner::Entry(id(STROKE))).unwrap().limited_amp();
    let fade = CALM_FADE_AMPS * amp;
    let mut checked = 0;
    for (r, v) in revs.iter().enumerate() {
        let result = w.compute(r as u64 + 1, &v.stable, &v.tail).unwrap();
        if v.tail.is_empty() {
            continue;
        }
        let edges: Vec<(GridPoint, GridPoint)> = result.outline.rings().flat_map(|r| r.edges()).collect();
        // How far `p` is past the tail's discs (negative inside one).
        let past = |p: GridPoint| v.tail.iter().map(|t| len((p.x - t.pos.x) as f64, (p.y - t.pos.y) as f64) - t.radius).fold(f64::INFINITY, f64::min);
        let (mut near, mut far) = (0, 0.0f64);
        for p in result.detailed.rings().flat_map(|r| r.points()) {
            let off = distance_to(&edges, p);
            // A point a displacement moved can lie up to `amp` from the sample it came from.
            let allowed = amp * ((past(p) + amp) / fade).clamp(0.0, 1.0) + 1.5;
            assert!(off <= allowed, "revision {r}: a point {off} quanta off the stored outline, {} past the pen's discs (allowed {allowed})", past(p));
            if past(p) <= 0.0 {
                near += 1;
            } else if past(p) > fade + amp {
                far = far.max(off);
            }
        }
        // Not calmed, the same outline is rough at the pen.
        let rough = derive(&result.outline, &styles(&result.outline), Lod { mu_per_px: 1.0 }, &Limits::default(), &EdgeBudget::default(), None).unwrap();
        let at_pen = |pts: &mut dyn Iterator<Item = GridPoint>| pts.filter(|p| past(*p) <= 0.0).map(|p| distance_to(&edges, p)).fold(0.0f64, f64::max);
        let (calmed, uncalmed) = (at_pen(&mut result.detailed.rings().flat_map(|r| r.points())), at_pen(&mut rough.rings().flat_map(|r| r.points())));
        if near > 0 && far > amp / 4.0 && uncalmed > calmed + amp / 4.0 {
            checked += 1;
        }
    }
    assert!(checked > 3, "too few revisions had points both at the pen and rough behind it ({checked})");
}

/// A worker never goes back; budgets refuse with their reasons; the tip is turned for its mode.
#[test]
fn what_a_worker_and_a_tip_refuse_and_how_a_tip_turns() {
    let committed = committed();
    let (evaluator, revs) = revisions(5);
    let mut w = worker(&evaluator, &committed, Lod { mu_per_px: 1.0 });
    let v = &revs[2];
    w.compute(3, &v.stable, &v.tail).unwrap();
    for stale in [3, 1] {
        let e = w.compute(stale, &v.stable, &v.tail).unwrap_err();
        assert_eq!(e, BrushError::StaleRevision { revision: stale, newest: 3 });
        assert!(e.message().english().contains("older"));
    }
    // The edge's budget, refused with its reason.
    let recipe = land_rough();
    let setup = |edge: EdgeBudget, styles: BTreeMap<Owner, EdgeStyle>| TailSetup {
        committed: committed.clone(),
        owner: id(STROKE),
        mode: Mode::Add,
        recipe: &recipe,
        evaluator: &evaluator,
        styles: styles.into(),
        lod: Lod::FULL,
        limits: Limits::default(),
        body: BodyBudget::of(&recipe.budget),
        edge,
    };
    let mut tight = TailWorker::new(setup(EdgeBudget { max_samples: 10, ..EdgeBudget::default() }, styles(&committed))).unwrap();
    let e = tight.compute(1, &v.stable, &v.tail).unwrap_err();
    assert_eq!(e, BrushError::TooManyEdgeSamples { cap: 10 });
    assert!(!e.message().english().is_empty());
    // A worker without the stroke's own style is refused.
    let mut without = styles(&committed);
    without.remove(&Owner::Entry(id(STROKE)));
    assert!(TailWorker::new(setup(EdgeBudget::default(), without)).is_err());

    // The tip: hulls from the result's last stable vertex, turned as outer rings for `Add` and
    // the other way for `Remove`, filled by the positive rule; nothing past a finished result.
    let result = w.compute(4, &revs[3].stable, &revs[3].tail).unwrap();
    let later = &revs[6];
    let turn = |l: &Vec<GridPoint>| Ring::new(l.iter().copied(), &Limits::default()).unwrap().twice_area();
    for (mode, sign) in [(Mode::Add, 1), (Mode::Remove, -1)] {
        let tip = Tip::new(id(STROKE), mode, &evaluator, &Limits::default(), BodyBudget::of(&recipe.budget));
        let loops = tip.loops(result.stable, &later.stable, &later.tail).unwrap();
        assert!(!loops.is_empty() && loops.iter().all(|l| turn(l).signum() == sign), "{mode:?}");
        let fill = tip.fill(&result, &later.stable, &later.tail).unwrap();
        assert!(fill.rule == FillRule::Positive && fill.tips == loops.len() && fill.rings.len() == result.detailed.rings().len() + loops.len());
        let done = revs.last().unwrap();
        assert!(tip.loops(done.stable.len(), &done.stable, &done.tail).unwrap().is_empty());
    }
}

/// Land edge v2's zone near the pen: whatever result a frame shows, however old, every part of
/// the frame's speculative outline that the result did not validate (where the two outlines
/// differ) lies inside the zone, as far inside its rim as a sample's displacement reads (fix
/// round 2: a margin of 4 amplitudes fails here); a remove stroke's too, with the calm and
/// without it (fix round 5).
/// A frame showing its own finished result has no zone.
#[test]
fn a_stale_result_leaves_no_unvalidated_outline_outside_the_zone() {
    let committed = committed();
    let lod = Lod { mu_per_px: 1.0 };
    let (evaluator, revs) = revisions_swerving(2, 40 * Q);
    let (limits, recipe) = (Limits::default(), land_rough());
    let budget = BodyBudget::of(&recipe.budget);
    let top = styles(&committed).values().map(EdgeStyle::limited_amp).fold(0.0, f64::max);
    let base = derive(&committed, &styles(&committed), lod, &limits, &EdgeBudget::default(), None).unwrap();
    let mut checked = 0;
    for (mode, calm) in [(Mode::Add, true), (Mode::Add, false), (Mode::Remove, true), (Mode::Remove, false)] {
        let join = Join::new(&evaluator, &styles(&committed), &committed, mode, &limits, budget);
        let w = TailWorker::new(TailSetup {
            committed: committed.clone(),
            owner: id(STROKE),
            mode,
            recipe: &recipe,
            evaluator: &evaluator,
            styles: styles(&committed).into(),
            lod,
            limits,
            body: budget,
            edge: EdgeBudget::default(),
        })
        .unwrap();
        let mut w = if calm { w } else { w.without_calm() };
        let mut results = vec![TailResult::base(committed.clone(), base.clone())];
        results.extend(revs.iter().enumerate().map(|(r, v)| w.compute(r as u64 + 1, &v.stable, &v.tail).unwrap()));
        for (now, v) in revs.iter().enumerate().map(|(r, v)| (r + 1, v)) {
            let frame = &results[now].outline.to_region();
            for back in [0usize, 1, 2, 5, 9, now] {
                let Some(shown) = now.checked_sub(back).and_then(|r| results.get(r)) else { continue };
                let zone = join.zone(shown, &v.stable, &v.tail).unwrap();
                assert!(!zone.capped);
                let differ = boolean(frame, &shown.outline.to_region(), BoolOp::Xor, &limits, &BooleanBudget::default()).unwrap();
                let outside = boolean(&differ, &zone.region, BoolOp::Difference, &limits, &BooleanBudget::default()).unwrap();
                assert!(outside.is_empty(), "{mode:?}, calm {calm}: revision {now} over result {}: unvalidated outline outside the zone", shown.revision);
                let rim: Vec<(GridPoint, GridPoint)> = zone.region.rings().flat_map(Ring::edges).collect();
                for p in differ.rings().flat_map(|r| r.points()) {
                    // Every change at least as far from the rim as a sample's displacement reads (its
                    // adjacency walk, 2 ρ_c: 8 amplitudes of the largest style), less an eighth of
                    // an amplitude for the hulls' polygons: a sample on the rim reads no change.
                    assert!(distance_to(&rim, *p) >= 7.875 * top, "{mode:?}: a change {} quanta from the zone's rim", distance_to(&rim, *p));
                }
                checked += usize::from(!differ.is_empty());
            }
        }
        // The stroke's end, over its own result: nothing left unvalidated.
        let (last, done) = (results.last().unwrap(), revs.last().unwrap());
        assert!(join.zone(last, &done.stable, &done.tail).unwrap().region.is_empty());
    }
    assert!(checked > 80, "too few frames differed from the result they showed ({checked})");
}

/// Components and holes of a region.
fn topology(r: &MultiPolygon) -> (usize, usize) {
    (r.polygons().len(), r.polygons().iter().map(|p| p.holes().len()).sum())
}

/// The displaced edge as the GPU draws it for a frame's `samples` over a result's `factors`: each
/// displacement times the factor of its piece and place.
fn factored(samples: &[fantasymapcraft_region::BoundarySample], factors: &fantasymapcraft_region::EdgeFactors) -> Vec<Vec<[f64; 2]>> {
    let mut rings: BTreeMap<(usize, usize), Vec<[f64; 2]>> = BTreeMap::new();
    for s in samples {
        let f = factors.piece_factor(s.piece[0], s.piece[1], s.pos);
        rings.entry((s.polygon, s.ring)).or_default().push([s.pos[0] + f * s.displacement[0], s.pos[1] + f * s.displacement[1]]);
    }
    rings.into_values().collect()
}

/// The land's styles with the stroke's amplitude scaled by `scale` (a smooth stroke beside a rough
/// coast for a small one).
fn styles_scaled(outline: &Outline, scale: f64) -> BTreeMap<Owner, EdgeStyle> {
    let mut s = styles(outline);
    if let Some(own) = s.get_mut(&Owner::Entry(id(STROKE))) {
        own.amp *= scale;
    }
    s
}

/// The join of a stroke in `mode` whose amplitude is `scale` of the coast's, shown over results
/// one and three revisions old: every rim jump in quanta, the crossings by reduced detail, and
/// each frame whose joined land has a part or hole neither edge has.
fn join_case(mode: Mode, scale: f64) -> (Vec<f64>, usize, Vec<String>) {
    let committed = committed();
    let lod = Lod { mu_per_px: 1.0 };
    let (evaluator, revs) = revisions(2);
    let (limits, recipe) = (Limits::default(), land_rough());
    let all = styles_scaled(&committed, scale);
    let join = Join::new(&evaluator, &all, &committed, mode, &limits, BodyBudget::of(&recipe.budget));
    let mut w = TailWorker::new(TailSetup {
        committed: committed.clone(),
        owner: id(STROKE),
        mode,
        recipe: &recipe,
        evaluator: &evaluator,
        styles: all.clone().into(),
        lod,
        limits,
        body: BodyBudget::of(&recipe.budget),
        edge: EdgeBudget::default(),
    })
    .unwrap()
    .without_calm();
    let results: Vec<TailResult> = revs.iter().enumerate().map(|(r, v)| w.compute(r as u64 + 1, &v.stable, &v.tail).unwrap()).collect();
    let amp = all.values().map(EdgeStyle::limited_amp).fold(0.0, f64::max);
    let bb = BooleanBudget::default();
    let (mut jumps, mut reduced, mut topology_failures) = (Vec::new(), 0, Vec::new());
    for (now, v) in revs.iter().enumerate() {
        let frame = &results[now].outline;
        let samples = boundary_samples(frame, &styles_scaled(frame, scale), lod, &EdgeBudget::default()).unwrap();
        for back in [1usize, 3] {
            let Some(shown) = now.checked_sub(back).and_then(|r| results.get(r)) else { continue };
            let displaced = factored(&samples, &shown.detailed.factors());
            let loops: Vec<Vec<GridPoint>> =
                displaced.iter().map(|r| r.iter().map(|p| GridPoint::new(p[0].round() as i64, p[1].round() as i64)).collect()).collect();
            let wet = MultiPolygon::from_loops(&loops, &limits, &bb).unwrap();
            let zone = join.zone(shown, &v.stable, &v.tail).unwrap().region;
            let dry = shown.region();
            let found = rim_jumps(&zone, &displaced, &dry, 8.0 * amp);
            reduced += usize::from(shown.detailed.stats.reduced_cells + shown.detailed.stats.zeroed_cells > 0 && !found.is_empty());
            jumps.extend(found);
            let joined = boolean(
                &boolean(&dry, &zone, BoolOp::Difference, &limits, &bb).unwrap(),
                &boolean(&wet, &zone, BoolOp::Intersection, &limits, &bb).unwrap(),
                BoolOp::Union,
                &limits,
                &bb,
            )
            .unwrap();
            let ((jc, jh), (wc, wh), (dc, dh)) = (topology(&joined), topology(&wet), topology(&dry));
            if jc > wc.max(dc) || jh > wh.max(dh) {
                topology_failures.push(format!("revision {now} over {back} back: joined {jc}/{jh}, wet {wc}/{wh}, validated {dc}/{dh}"));
            }
        }
    }
    (jumps, reduced, topology_failures)
}

/// Land edge v2's join is bounded: where the displaced edge (inside the zone, its displacement
/// multiplied by the result's factors) meets the validated edge of an older result (outside it),
/// the coastline steps by under half a pixel, also by the narrow inlet where validation reduces
/// the detail; and on this stroke the joined land has no component or hole that neither edge has
/// on its own (the corpus has two frames where it does: plan/jobs/p1-land-v2-rerun.md). A stroke
/// and an eraser, as rough as the coast and smooth beside it (review of #73, finding 2: the
/// zone's margin comes from the largest amplitude, since the coast's samples read the change).
#[test]
fn the_join_steps_under_half_a_pixel_and_makes_no_component_or_hole() {
    for (mode, scale) in [(Mode::Add, 1.0), (Mode::Add, 0.05), (Mode::Remove, 1.0), (Mode::Remove, 0.05)] {
        let (jumps, reduced, topology) = join_case(mode, scale);
        let worst = jumps.iter().copied().fold(0.0, f64::max);
        eprintln!("rim jumps, {mode:?} at {scale}: {} crossings, worst {worst:.0} quanta; {reduced} by reduced detail", jumps.len());
        assert!(jumps.len() > 40 && reduced > 0, "{mode:?} at {scale}: too few crossings of the rim, or none where validation reduced the detail");
        // D58's boundary bound: half a pixel, 512 quanta at this level of detail.
        assert!(worst <= 512.0, "{mode:?} at {scale}: the coastline steps {worst} quanta at the rim");
        assert!(topology.is_empty(), "{mode:?} at {scale}: {topology:?}");
    }
}

/// Fix round 2: the join's topology measure counts polygons that only touch (a pinch, which a
/// boolean keeps apart) as one part, and polygons apart as two.
#[test]
fn polygons_that_only_touch_are_one_part() {
    use fantasymapcraft_region::tail::parts_touching;
    let square = |x: i64, y: i64| vec![GridPoint::new(x, y), GridPoint::new(x + 100, y), GridPoint::new(x + 100, y + 100), GridPoint::new(x, y + 100)];
    let region = |loops: &[Vec<GridPoint>]| MultiPolygon::from_loops(loops, &Limits::default(), &BooleanBudget::default()).unwrap();
    let pinched = region(&[square(0, 0), square(100, 100)]);
    assert_eq!((pinched.polygons().len(), parts_touching(&pinched, 1.0)), (2, 1));
    let apart = region(&[square(0, 0), square(102, 100)]);
    assert_eq!((apart.polygons().len(), parts_touching(&apart, 1.0)), (2, 2));
    assert_eq!(parts_touching(&MultiPolygon::empty(), 1.0), 0);
}

/// Fix round 4 (D65): the zone holds only the parts of the stroke that change the land. A press
/// on land beside the committed land's narrow inlet has no zone (the inlet shows the validated
/// edge, as it dried), whatever result is shown; once the stroke leaves the land, its zone holds
/// it; an eraser at sea has none either.
#[test]
fn the_zone_holds_only_the_parts_of_the_stroke_that_change_the_land() {
    let committed = committed();
    let (recipe, limits) = (land_rough(), Limits::default());
    let budget = BodyBudget::of(&recipe.budget);
    let evaluator = Evaluator::new(&recipe, 1.0, &Overrides::default(), Mu(0.0)).unwrap();
    let base =
        TailResult::base(committed.clone(), derive(&committed, &styles(&committed), Lod { mu_per_px: 1.0 }, &limits, &EdgeBudget::default(), None).unwrap());
    // A chain along a path, its tail empty: the press, then a stroke out of the land to sea.
    let chain_of = |points: &[(i64, i64)]| {
        let spine = Spine::new(evaluator.tolerance(), budget.max_chain_vertices, &limits).unwrap();
        let mut chain = IncrementalChain::new(evaluator.clone(), spine);
        chain.push(&crate::knots(points, |_| 60_000), None).unwrap();
        (chain.stable_vertices().to_vec(), chain.tail(&[], None).unwrap())
    };
    // The inlet runs from x = 60 to the coast at y = 0; the press (a nib 5 units across) 7 units
    // beside it, on land, well inside the old zone (the margin is 32 units).
    let press = chain_of(&[(70 * Q, -14 * Q), (72 * Q, -14 * Q), (74 * Q, -14 * Q)]);
    let out = chain_of(&[(70 * Q, -40 * Q), (100 * Q, -40 * Q), (130 * Q, -40 * Q)]);
    for mode in [Mode::Add, Mode::Remove] {
        let join = Join::new(&evaluator, &styles(&committed), &committed, mode, &limits, budget);
        let zone = |c: &(Vec<ChainVertex>, Vec<ChainVertex>)| join.zone(&base, &c.0, &c.1).unwrap().region;
        let (pressed, left) = (zone(&press), zone(&out));
        if mode == Mode::Add {
            assert!(pressed.is_empty(), "a press on land has a zone");
            assert!(!left.is_empty() && inside_region(&left, GridPoint::new(130 * Q, -40 * Q)), "a stroke out to sea has no zone there");
        } else {
            // An eraser on land changes it (its zone holds the press); one at sea does not.
            assert!(!pressed.is_empty());
            let sea = chain_of(&[(160 * Q, 0), (170 * Q, 0)]);
            assert!(zone(&sea).is_empty(), "an eraser at sea has a zone");
        }
    }
}

fn inside_region(r: &MultiPolygon, p: GridPoint) -> bool {
    crate::inside(r, p)
}

/// Fix round 5 (review of #73): a zone's classification is budgeted. Over a detailed coast (40,000
/// vertices), an inland stroke of nearly 512 pending vertices is classified within
/// `MAX_ZONE_WORK` (each capsule's nearby cells, and one indexed inside test for the run of
/// capsules clear of the coast), so it has no zone; with too small a budget the capsules left over
/// count as changing the land (in the zone, conservatively) and the zone says how many.
#[test]
fn a_zone_is_classified_within_its_budget_over_a_detailed_coast() {
    use fantasymapcraft_base::canon::canon_sin_cos;
    use fantasymapcraft_region::tail::MAX_ZONE_WORK;
    let (recipe, limits) = (land_rough(), Limits::default());
    let budget = BodyBudget::of(&recipe.budget);
    let n = 40_000;
    let ring: Vec<GridPoint> = (0..n)
        .map(|i| {
            let (s, c) = canon_sin_cos(i as f64 / n as f64);
            let r = 900.0 * Q as f64 * (1.0 + 0.01 * ((i % 13) as f64 - 6.0) / 6.0);
            GridPoint::new((r * c).round() as i64, (r * s).round() as i64)
        })
        .collect();
    let land = MultiPolygon::from_loops(&[ring], &limits, &BooleanBudget::default()).unwrap();
    let committed = stack_apply(&Outline::empty(), &land, Mode::Add, id(1), &limits, &RegionBudget::default()).unwrap().outline;
    let evaluator = Evaluator::new(&recipe, 1.0, &Overrides::default(), Mu(0.0)).unwrap();
    // A zig-zag inland: every turn a chain vertex.
    let points: Vec<(i64, i64)> = (0..48).map(|i| (-300 * Q + 10 * i * Q, if i % 2 == 0 { 0 } else { 30 * Q })).collect();
    let spine = Spine::new(evaluator.tolerance(), budget.max_chain_vertices, &limits).unwrap();
    let mut chain = IncrementalChain::new(evaluator.clone(), spine);
    chain.push(&crate::knots(&points, |_| 60_000), None).unwrap();
    let (stable, tail) = (chain.stable_vertices().to_vec(), chain.tail(&[], None).unwrap());
    let pending = stable.len() + tail.len().saturating_sub(1);
    assert!((400..=512).contains(&pending), "{pending} pending vertices");
    let base =
        TailResult::base(committed.clone(), derive(&committed, &styles(&committed), Lod { mu_per_px: 1.0 }, &limits, &EdgeBudget::default(), None).unwrap());
    let join = Join::new(&evaluator, &styles(&committed), &committed, Mode::Add, &limits, budget);
    let zone = join.zone(&base, &stable, &tail).unwrap();
    assert!(!zone.capped && zone.unchecked == 0 && zone.region.is_empty(), "{:?}", (zone.capped, zone.unchecked, zone.work));
    assert!(zone.work <= MAX_ZONE_WORK / 4, "the classification made {} comparisons", zone.work);
    let starved = join.with_zone_work(64).zone(&base, &stable, &tail).unwrap();
    assert!(starved.unchecked > 0 && !starved.region.is_empty() && starved.work <= 64, "{:?}", (starved.unchecked, starved.work));
}

/// P1b-O4c-c: a worker handed the committed outline's dry edge (what a host's look holds) derives
/// its first result from it, locally, and every result is what a worker without it gives, calmed
/// and not. An edge released for memory makes the next result whole, the same again; an edge of
/// another outline is not taken.
#[test]
fn a_worker_handed_the_committed_edge_starts_local_and_gives_the_same_results() {
    let (limits, lod) = (Limits::default(), Lod { mu_per_px: 1.0 });
    let comb = stack_apply(&Outline::empty(), &crate::cells::comb(15_000, 8), Mode::Add, id(1), &limits, &RegionBudget::default()).unwrap().outline;
    let dry = derive(&comb, &styles(&comb), lod, &limits, &EdgeBudget::default(), None).unwrap();
    // Across the tip of the comb's second tooth, out to sea and back.
    let points: Vec<(i64, i64)> = (0..30)
        .map(|i| {
            let f = f64::from(i) / 29.0;
            (3900 * Q + (f * 400.0 * Q as f64) as i64, 170 * Q + (fantasymapcraft_base::canon::canon_sin_cos(f / 2.0).0 * 200.0 * Q as f64) as i64)
        })
        .collect();
    let (evaluator, revs) = revisions_along(&crate::knots(&points, |_| 50_000), 3);
    assert!(revs.len() > 8);
    for calm in [true, false] {
        let make = || {
            let w = worker(&evaluator, &comb, lod);
            if calm { w } else { w.without_calm() }
        };
        let (mut plain, mut handed) = (make(), make().with_edge(&dry));
        assert!(handed.edge().is_some_and(|e| e == &dry) && plain.edge().is_none());
        for (r, v) in revs.iter().enumerate() {
            let revision = r as u64 + 1;
            if r == revs.len() / 2 {
                assert!(handed.release_edge().is_some() && handed.edge().is_none());
            }
            let (a, b) = (plain.compute(revision, &v.stable, &v.tail).unwrap(), handed.compute(revision, &v.stable, &v.tail).unwrap());
            assert!(same(&a, &b), "calm {calm}: revision {revision} differs with the committed edge handed over");
            let (wa, wb) = (a.detailed.stats.work, b.detailed.stats.work);
            if r == 0 {
                assert!(a.detailed.stats.fresh, "calm {calm}: the first result without the edge is not fresh");
                assert!(!b.detailed.stats.fresh && wb.whole.is_none(), "calm {calm}: the first result is not derived from the edge handed over: {wb:?}");
                assert!(wb.chunks * 8 < wa.chunks && wb.samples * 8 < wa.samples, "calm {calm}: the first result read the coast: {wb:?} against {wa:?}");
            }
            if r == revs.len() / 2 {
                assert!(b.detailed.stats.fresh, "calm {calm}: an edge released for memory was still used");
            }
            assert!(handed.edge().is_some_and(|e| e == &b.detailed), "calm {calm}: the worker keeps its result's edge");
        }
    }
    // Another outline's edge (the square's) is not taken: the first result is derived afresh.
    let square = committed();
    let theirs = derive(&square, &styles(&square), lod, &limits, &EdgeBudget::default(), None).unwrap();
    let mut w = worker(&evaluator, &comb, lod).with_edge(&theirs);
    assert!(w.edge().is_none(), "an edge of another outline was taken");
    assert!(w.compute(1, &revs[0].stable, &revs[0].tail).unwrap().detailed.stats.fresh);
}

/// P1b-M1c (review P2-1): `TailWorker::compute_local` derives locally or not at all. A worker
/// keeping no edge (none handed over, or released for memory) gives `None` and computes nothing,
/// so the same revision can then be computed whole (`compute`); a worker keeping one gives the
/// result `compute` gives, bit for bit, derived locally.
#[test]
fn a_worker_asked_for_a_local_revision_derives_locally_or_not_at_all() {
    let (limits, lod) = (Limits::default(), Lod { mu_per_px: 1.0 });
    let comb = stack_apply(&Outline::empty(), &crate::cells::comb(15_000, 8), Mode::Add, id(1), &limits, &RegionBudget::default()).unwrap().outline;
    let dry = derive(&comb, &styles(&comb), lod, &limits, &EdgeBudget::default(), None).unwrap();
    let points: Vec<(i64, i64)> = (0..30)
        .map(|i| {
            let f = f64::from(i) / 29.0;
            (3900 * Q + (f * 400.0 * Q as f64) as i64, 170 * Q + (fantasymapcraft_base::canon::canon_sin_cos(f / 2.0).0 * 200.0 * Q as f64) as i64)
        })
        .collect();
    let (evaluator, revs) = revisions_along(&crate::knots(&points, |_| 50_000), 3);
    // No edge kept: nothing, nothing computed; then the same revision whole.
    let mut bare = worker(&evaluator, &comb, lod);
    assert!(bare.compute_local(1, &revs[0].stable, &revs[0].tail).unwrap().is_none(), "a worker with no edge derived");
    assert_eq!(bare.newest(), None, "a revision not derived was counted as computed");
    let whole = bare.compute(1, &revs[0].stable, &revs[0].tail).unwrap();
    assert!(whole.detailed.stats.fresh);
    // An edge kept: the local result is the whole one's, bit for bit.
    let mut handed = worker(&evaluator, &comb, lod).with_edge(&dry);
    let mut reference = worker(&evaluator, &comb, lod);
    for (r, v) in revs.iter().enumerate() {
        let revision = r as u64 + 1;
        let local = handed.compute_local(revision, &v.stable, &v.tail).unwrap().expect("a worker keeping an edge derives locally here");
        assert!(local.detailed.stats.work.whole.is_none() && !local.detailed.stats.fresh, "revision {revision}: not local");
        assert!(same(&local, &reference.compute(revision, &v.stable, &v.tail).unwrap()), "revision {revision}: the local result differs");
    }
    // Released for memory: nothing again.
    assert!(handed.release_edge().is_some());
    let next = revs.len() as u64 + 1;
    let last = revs.last().unwrap();
    assert!(handed.compute_local(next, &last.stable, &last.tail).unwrap().is_none(), "a worker whose edge was released derived");
}

/// P1b-M1c: a revision is derived again only where its speculative outline differs from the one
/// its worker's edge was derived from (the bounds of the edges, with their spans, only one holds,
/// and both calms), not where each differs from the committed outline. Every result equals a fresh
/// worker's, bit for bit: for `Add` and `Remove`, calmed and not, over the square whose owners the
/// stroke crosses (land and inlet) with a predicted tip the pen does not follow (it retracts), and
/// over the comb with a stroke that turns back over itself; the first revision from the committed
/// edge handed over, revisions after one refused as stale and after skipped ones (derived from the
/// last computed), and after the edge was released (whole, then local again from it).
#[test]
fn a_revision_derived_from_where_it_differs_from_the_last_equals_a_fresh_one() {
    let (limits, lod) = (Limits::default(), Lod { mu_per_px: 1.0 });
    let square = committed();
    let comb = stack_apply(&Outline::empty(), &crate::cells::comb(15_000, 8), Mode::Add, id(1), &limits, &RegionBudget::default()).unwrap().outline;
    // Out across the tip of the comb's second tooth and back over itself.
    let there_and_back: Vec<(i64, i64)> = (0..40)
        .map(|i| {
            let f = f64::from(i) / 39.0;
            let along = if f < 0.5 { 2.0 * f } else { 2.0 * (1.0 - f) };
            (3900 * Q + (along * 400.0 * Q as f64) as i64, 260 * Q + (f * 80.0 * Q as f64) as i64)
        })
        .collect();
    // A lake cut along the comb's second tooth (`Remove` inside the land); every other revision
    // predicts the pen 1,200 map units on, which the next takes back: the lake's far end, beside the
    // tooth's edges, is in the outline before only.
    let along_tooth: Vec<(i64, i64)> = (0..150).map(|i| (3800 * Q - i * 24 * Q, 320 * Q)).collect();
    // In across the coast of a large disc and along inside it, nearer it than the pen's calm
    // reaches but not touching it: the calm moves along the coast with nothing else changing there,
    // far from where the coast changed. (A disc of 1,600 vertices: its coast is read in stretches,
    // and smooth enough to be displaced.)
    let at = |radius: f64, turn: f64| {
        let (sin, cos) = fantasymapcraft_base::canon::canon_sin_cos(turn);
        ((radius * cos * Q as f64) as i64, (radius * sin * Q as f64) as i64)
    };
    let disc = {
        let ring: Vec<GridPoint> = (0..1600).map(|i| at(2000.0, f64::from(i) / 1600.0)).map(|(x, y)| GridPoint::new(x, y)).collect();
        let disc = MultiPolygon::from_loops(&[ring], &limits, &BooleanBudget::default()).unwrap();
        stack_apply(&Outline::empty(), &disc, Mode::Add, id(1), &limits, &RegionBudget::default()).unwrap().outline
    };
    let mut beside = vec![at(2100.0, 0.0), at(2040.0, 0.001)];
    beside.extend((0..70).map(|i| at(1979.0, 0.003 + f64::from(i) * 0.002)));
    let both = [Mode::Add, Mode::Remove];
    let cases = [
        ("the square", square, revisions_swerving(3, 6 * Q), &both[..]),
        ("the comb", comb.clone(), revisions_along(&crate::knots(&there_and_back, |_| 50_000), 3), &both[..]),
        ("along the tooth", comb.clone(), revisions_predicting(&crate::knots(&along_tooth, |_| 50_000), 3, 50), &both[1..]),
        ("beside the coast", disc, revisions_along(&crate::knots(&beside, |_| 50_000), 3), &both[..1]),
    ];
    for (label, outline, (evaluator, revs), modes) in &cases {
        assert!(revs.len() > 8);
        let dry = derive(outline, &styles(outline), lod, &limits, &EdgeBudget::default(), None).unwrap();
        for &mode in *modes {
            for calm in [true, false] {
                let make = || {
                    let w = worker_in(evaluator, outline, lod, mode);
                    if calm { w } else { w.without_calm() }
                };
                let mut w = make().with_edge(&dry);
                let mut local = 0;
                for (r, v) in revs.iter().enumerate() {
                    let revision = r as u64 + 1;
                    let at = format!("{label}, {mode:?}, calm {calm}, revision {revision}");
                    if r % 5 == 3 {
                        continue;
                    }
                    if r == 4 {
                        assert!(
                            matches!(w.compute(revision - 2, &v.stable, &v.tail), Err(BrushError::StaleRevision { .. })),
                            "{at}: a stale revision computed"
                        );
                    }
                    if r == revs.len() / 2 {
                        assert!(w.release_edge().is_some());
                    }
                    let got = w.compute(revision, &v.stable, &v.tail).unwrap();
                    let fresh = make().compute(revision, &v.stable, &v.tail).unwrap();
                    assert!(fresh.detailed.stats.fresh);
                    assert!(same(&got, &fresh), "{at}: differs from a fresh worker's");
                    local += usize::from(!got.detailed.stats.fresh && got.detailed.stats.work.whole.is_none());
                }
                assert!(local * 2 > revs.len(), "{label}, {mode:?}, calm {calm}: {local} of {} revisions local", revs.len());
            }
        }
    }
}
