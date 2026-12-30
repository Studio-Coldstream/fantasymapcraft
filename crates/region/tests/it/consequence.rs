//! Consequences (P1 PR 6): the water line against its definition (distance, side, merging,
//! bays and lakes), one set per outline revision that changes only where the outline in its
//! influence changed, final equality after commit, and determinism across targets.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use fantasymapcraft_base::{Limits, Mu, ObjectId, Seed, blake3};
use fantasymapcraft_brush::{BodyBudget, BrushError, Evaluator, IncrementalChain, Spine};
use fantasymapcraft_brush_model::{Device, Mode, Outline, Overrides, Owner};
use fantasymapcraft_geom::{BooleanBudget, GridPoint, GridRect, MultiPolygon, Ring};
use fantasymapcraft_region::{ConsequenceSet, Revision, SetChange, WaterBudget, WaterLine, water_line, water_line_beside};
use fantasymapcraft_region::{Detailed, EdgeBudget, EdgeStyle, Lod, RegionBudget, Speculative, apply_ribbon, derive, stack_apply};

use crate::{Q, inside, knots, land_rough, ribbon};

fn id(n: u64) -> ObjectId {
    ObjectId::from_raw(n).unwrap()
}

fn poly(points: &[(i64, i64)]) -> MultiPolygon {
    let ring: Vec<GridPoint> = points.iter().map(|&(x, y)| GridPoint::new(x, y)).collect();
    MultiPolygon::from_loops(&[ring], &Limits::default(), &BooleanBudget::default()).unwrap()
}

fn rect(x0: i64, y0: i64, x1: i64, y1: i64) -> MultiPolygon {
    poly(&[(x0, y0), (x1, y0), (x1, y1), (x0, y1)])
}

/// The plan's line: 1.5 map units out, 0.15 wide.
fn plan_line() -> WaterLine {
    WaterLine::new(Mu(1.5), Mu(0.15)).unwrap()
}

fn line_of(land: &MultiPolygon) -> MultiPolygon {
    water_line(land, &plan_line(), &Limits::default(), &WaterBudget::default()).unwrap()
}

/// The distance from `p` to the nearest edge of `region`, in quanta.
fn distance(region: &MultiPolygon, p: GridPoint) -> f64 {
    region
        .rings()
        .flat_map(Ring::edges)
        .map(|(a, b)| {
            let (ex, ey, px, py) = ((b.x - a.x) as f64, (b.y - a.y) as f64, (p.x - a.x) as f64, (p.y - a.y) as f64);
            let t = ((px * ex + py * ey) / (ex * ex + ey * ey)).clamp(0.0, 1.0);
            let (dx, dy) = (px - t * ex, py - t * ey);
            (dx * dx + dy * dy).sqrt()
        })
        .fold(f64::INFINITY, f64::min)
}

/// Every vertex of the line of `land` lies in the water, between `d − τ` and `d` from the coast
/// (a few quanta of rounding and snapping either way).
fn assert_at_distance(name: &str, land: &MultiPolygon, line: &MultiPolygon) {
    let style = plan_line();
    let (lo, hi) = (style.distance() - style.tolerance() - 4.0, style.distance() + 4.0);
    assert!(!line.is_empty(), "{name}: no line");
    for p in line.rings().flat_map(|r| r.points()) {
        assert!(!inside(land, *p), "{name}: the line enters the land at {p:?}");
        let d = distance(land, *p);
        assert!((lo..=hi).contains(&d), "{name}: a line vertex is {d} quanta from the coast, not {lo} to {hi}");
    }
}

#[test]
fn the_water_line_lies_at_its_distance_outside_the_land() {
    let d = plan_line().distance() as i64;
    // A star with sharp tips and bends.
    let star: Vec<(i64, i64)> = (0..14)
        .map(|i| {
            let (sin, cos) = fantasymapcraft_base::canon::canon_sin_cos(i as f64 / 14.0);
            let r = if i % 2 == 0 { 30.0 } else { 9.0 } * Q as f64;
            ((r * cos).round() as i64, (r * sin).round() as i64)
        })
        .collect();
    let star = poly(&star);
    assert_at_distance("a star", &star, &line_of(&star));

    // An island with a lake far wider than 2d: the lake keeps a ring of its own, inside it.
    let island = rect(0, 0, 40 * Q, 40 * Q);
    let atoll = fantasymapcraft_geom::boolean(
        &island,
        &rect(10 * Q, 10 * Q, 30 * Q, 30 * Q),
        fantasymapcraft_geom::BoolOp::Difference,
        &Limits::default(),
        &BooleanBudget::default(),
    )
    .unwrap();
    let line = line_of(&atoll);
    assert_at_distance("an atoll", &atoll, &line);
    assert_eq!(line.polygons().len(), 1);
    assert_eq!(line.polygons()[0].holes().len(), 1, "the lake's line");
    assert!(line.polygons()[0].holes()[0].points().iter().all(|p| (10 * Q..=30 * Q).contains(&p.x) && (10 * Q..=30 * Q).contains(&p.y)));

    // A pond narrower than 2d is closed over: no ring inside it, and nothing turned inside out.
    let pond = fantasymapcraft_geom::boolean(
        &island,
        &rect(19 * Q, 10 * Q, 19 * Q + 2 * d - 200, 30 * Q),
        fantasymapcraft_geom::BoolOp::Difference,
        &Limits::default(),
        &BooleanBudget::default(),
    )
    .unwrap();
    let line = line_of(&pond);
    assert_eq!((line.polygons().len(), line.polygons()[0].holes().len()), (1, 0), "a pond narrower than 2d keeps no ring");
    assert!(line.twice_area() > island.twice_area());

    // Two islands closer than 2d share one ring; farther apart, each has its own.
    let near = MultiPolygon::new(rect(0, 0, 10 * Q, 10 * Q).polygons().iter().chain(rect(10 * Q + 3 * d / 2, 0, 20 * Q, 10 * Q).polygons()).cloned());
    let far = MultiPolygon::new(rect(0, 0, 10 * Q, 10 * Q).polygons().iter().chain(rect(10 * Q + 3 * d, 0, 20 * Q, 10 * Q).polygons()).cloned());
    for (name, land, rings) in [("near islands", &near, 1), ("far islands", &far, 2)] {
        let line = line_of(land);
        assert_at_distance(name, land, &line);
        assert_eq!(line.rings().count(), rings, "{name}");
    }

    // Wider and farther lines lie farther out.
    let wide = water_line(&star, &WaterLine::new(Mu(4.0), Mu(0.5)).unwrap(), &Limits::default(), &WaterBudget::default()).unwrap();
    assert!(wide.twice_area() > line_of(&star).twice_area());
    assert!(line_of(&MultiPolygon::empty()).is_empty());
}

/// A long coast's line is the same, and is refused the same, however many threads it is worked out on.
#[test]
fn a_long_coasts_water_line_does_not_hang_on_how_many_threads_make_it() {
    // Four toothed sides of 2,000 teeth, 1,800 map units long.
    let (half, teeth) = (900 * Q, 2_000);
    let side = |k: i64, i: i64| {
        let along = -half + i * 2 * half / teeth;
        let out = half + (i % 2) * Q;
        [(along, -out), (out, along), (-along, out), (-out, -along)][k as usize]
    };
    let points: Vec<(i64, i64)> = (0..4).flat_map(|k| (0..teeth).map(move |i| (k, i))).map(|(k, i)| side(k, i)).collect();
    let land = poly(&points);
    let line = |budget: &WaterBudget, workers| water_line_beside(&land, &plan_line(), &Limits::default(), budget, workers);
    let one = line(&WaterBudget::default(), 1).unwrap();
    assert_at_distance("a long coast", &land, &one);
    assert_eq!(line(&WaterBudget::default(), 3).unwrap(), one);
    // Room for neither way.
    let tight = WaterBudget { boolean: BooleanBudget { max_bytes: 1 << 16, ..BooleanBudget::default() }, ..WaterBudget::default() };
    assert_eq!(line(&tight, 3), line(&tight, 1));
    assert!(line(&tight, 1).is_err());
}

#[test]
fn what_the_water_line_refuses() {
    for (d, w) in [(0.0, 0.1), (-1.0, 0.1), (f64::NAN, 0.1), (65.0, 0.1), (1.0, 0.0), (1.0, f64::INFINITY), (1.0, 17.0)] {
        assert!(matches!(WaterLine::new(Mu(d), Mu(w)), Err(BrushError::Model(_))), "{d}, {w}");
    }
    let star = rect(0, 0, 10 * Q, 10 * Q);
    let tight = WaterBudget { max_vertices: 3, ..WaterBudget::default() };
    assert_eq!(water_line(&star, &plan_line(), &Limits::default(), &tight), Err(BrushError::TooManyVertices { cap: 3 }));
    let tiny = WaterBudget { boolean: BooleanBudget { max_vertices: 20, ..BooleanBudget::default() }, ..WaterBudget::default() };
    assert!(matches!(water_line(&star, &plan_line(), &Limits::default(), &tiny), Err(BrushError::Geom(_))));
    // Land at the map's edge: its line would leave the map.
    let max = Limits::default().max_extent_quanta();
    assert!(matches!(water_line(&rect(max - 10 * Q, 0, max, 10 * Q), &plan_line(), &Limits::default(), &WaterBudget::default()), Err(BrushError::Geom(_))));
}

/// Every owner with the Land-rough edge, seeded by its place.
fn styles(outline: &Outline) -> BTreeMap<Owner, EdgeStyle> {
    let owners: BTreeSet<Owner> = outline.owners().collect();
    owners.into_iter().zip(1..).map(|(o, n)| (o, EdgeStyle::of(&land_rough(), Seed(n), 1.0, &Overrides::default()).unwrap())).collect()
}

fn detail(outline: &Outline) -> Detailed {
    derive(outline, &styles(outline), Lod::FULL, &Limits::default(), &EdgeBudget::default(), None).unwrap()
}

/// The body of a Land-rough stroke through `points` (quanta).
fn stroke(points: &[(i64, i64)], n: u64) -> fantasymapcraft_brush_model::Ribbon {
    let mut r = ribbon(knots(points, |_| 50_000), 1.0, Device::Pen);
    r.id = id(n);
    r
}

/// The vertices of `line` outside `area`.
fn outside(line: &MultiPolygon, area: GridRect) -> BTreeSet<GridPoint> {
    line.rings().flat_map(|r| r.points()).filter(|p| !area.contains(**p)).copied().collect()
}

#[test]
fn a_set_changes_only_where_the_outline_in_its_influence_changed() {
    let (limits, recipe) = (Limits::default(), land_rough());
    let budget = BodyBudget::of(&recipe.budget);
    let base = stack_apply(&Outline::empty(), &rect(-200 * Q, -60 * Q, 200 * Q, 60 * Q), Mode::Add, id(1), &limits, &RegionBudget::default()).unwrap().outline;
    let first = detail(&base);
    let set = ConsequenceSet::derive(id(50), 1, &first, plan_line(), &limits, &WaterBudget::default()).unwrap();
    assert_at_distance("the first revision", &first.region_in(None), &set.line);

    // A stroke inside the land changes no edge: the same set, under the new revision.
    let inland = apply_ribbon(&base, &stroke(&[(-50 * Q, 0), (0, 10 * Q), (50 * Q, 0)], 2), &recipe, Mu(0.0), None, &limits, &budget).unwrap();
    assert!(!inland.geometry_changed);
    let detailed = detail(&inland.outline);
    let step = Revision {
        revision: 2,
        previous: &first,
        detailed: &detailed,
        dirty: inland.changed.unwrap_or(GridRect::new(GridPoint::new(0, 0), GridPoint::new(0, 0))),
    };
    let (same, change) = set.next(&step, plan_line(), &limits, &WaterBudget::default()).unwrap();
    assert_eq!(change, SetChange::None);
    assert!(Arc::ptr_eq(&same.line, &set.line) && same.revision == 2);

    // A cape at the east end: the line changes there, and only within the area the set reports.
    let cape =
        apply_ribbon(&inland.outline, &stroke(&[(190 * Q, -20 * Q), (240 * Q, 0), (260 * Q, 30 * Q)], 3), &recipe, Mu(0.0), None, &limits, &budget).unwrap();
    let after = detail(&cape.outline);
    let step = Revision { revision: 3, previous: &detailed, detailed: &after, dirty: cape.changed.unwrap() };
    let (next, change) = same.next(&step, plan_line(), &limits, &WaterBudget::default()).unwrap();
    let SetChange::Within(area) = change else { panic!("{change:?}") };
    assert!(next.line != same.line && next.revision == 3);
    assert!(area.min().x > -150 * Q, "the area reaches the far coast: {area:?}");
    let (was, now) = (outside(&same.line, area), outside(&next.line, area));
    assert!(was.len() > 100 && was == now, "the line changed outside the area the set reported");
    // And the reported area is where it changed: the new cape's line is in it.
    assert!(next.line.rings().flat_map(|r| r.points()).any(|p| p.x > 250 * Q && area.contains(*p)));

    // A coarser level of detail is another field: the whole set.
    let coarse = derive(&cape.outline, &styles(&cape.outline), Lod { mu_per_px: 6.0 }, &limits, &EdgeBudget::default(), None).unwrap();
    let step = Revision { revision: 4, previous: &after, detailed: &coarse, dirty: cape.changed.unwrap() };
    assert_eq!(next.next(&step, plan_line(), &limits, &WaterBudget::default()).unwrap().1, SetChange::Whole);
    // So is another line.
    let step = Revision { revision: 4, previous: &after, detailed: &after, dirty: cape.changed.unwrap() };
    let wider = WaterLine::new(Mu(1.5), Mu(0.3)).unwrap();
    assert_eq!(next.next(&step, wider, &limits, &WaterBudget::default()).unwrap().1, SetChange::Whole);
}

/// B.3a.6: the set published after a stroke commits equals a fresh derivation from the committed
/// outline, after a set per speculative frame, and the change it reports from the last frame's
/// covers every difference.
#[test]
fn the_set_after_commit_equals_a_fresh_derivation() {
    let (limits, recipe) = (Limits::default(), land_rough());
    let budget = BodyBudget::of(&recipe.budget);
    let committed =
        stack_apply(&Outline::empty(), &rect(-100 * Q, -60 * Q, 100 * Q, 60 * Q), Mode::Add, id(1), &limits, &RegionBudget::default()).unwrap().outline;
    let points: Vec<(i64, i64)> = (0..40).map(|i| (60 * Q + i * 4 * Q, ((i % 7) - 3) * 6 * Q)).collect();
    let all = knots(&points, |i| (30_000 + i * 700) as u16);

    let evaluator = Evaluator::new(&recipe, 1.0, &Overrides::default(), Mu(0.0)).unwrap();
    let spine = Spine::new(evaluator.tolerance(), budget.max_chain_vertices, &limits).unwrap();
    let mut chain = IncrementalChain::new(evaluator.clone(), spine);
    let mut speculative = Speculative::new(committed.clone(), id(9), Mode::Add, &recipe, &evaluator, &limits, budget).unwrap();
    let mut previous = detail(&committed);
    let mut set = ConsequenceSet::derive(id(50), 0, &previous, plan_line(), &limits, &WaterBudget::default()).unwrap();
    let mut dirty: Option<GridRect> = None;
    let mut revision = 0;
    let mut frames = 0;
    for chunk in all.chunks(6) {
        chain.push(chunk, None).unwrap();
        let tail = chain.tail(&[], None).unwrap();
        let frame = speculative.frame(chain.stable_vertices(), &tail).unwrap();
        let Some(changed) = frame.applied.changed else { continue };
        // A frame differs from the one before within both their changes from the committed outline.
        let area = dirty.map_or(changed, |d| d.union(changed));
        dirty = Some(changed);
        let detailed = detail(&frame.applied.outline);
        revision += 1;
        let (next, _) =
            set.next(&Revision { revision, previous: &previous, detailed: &detailed, dirty: area }, plan_line(), &limits, &WaterBudget::default()).unwrap();
        (set, previous, frames) = (next, detailed, frames + 1);
    }
    assert!(frames > 3);

    let mut whole = ribbon(all, 1.0, Device::Pen);
    whole.id = id(9);
    let commit = apply_ribbon(&committed, &whole, &recipe, Mu(0.0), None, &limits, &budget).unwrap();
    let after = detail(&commit.outline);
    let area = commit.changed.unwrap().union(dirty.unwrap());
    let (published, change) = set
        .next(&Revision { revision: revision + 1, previous: &previous, detailed: &after, dirty: area }, plan_line(), &limits, &WaterBudget::default())
        .unwrap();
    let fresh = ConsequenceSet::derive(id(50), revision + 1, &after, plan_line(), &limits, &WaterBudget::default()).unwrap();
    assert_eq!(published, fresh, "the set after commit is not a fresh derivation");
    match change {
        SetChange::None => assert_eq!(set.line, fresh.line),
        SetChange::Within(area) => assert_eq!(outside(&set.line, area), outside(&fresh.line, area), "a difference outside the reported area"),
        SetChange::Whole => {}
    }
}

fn hash(region: &MultiPolygon) -> String {
    let mut h = blake3::Hasher::new();
    for ring in region.rings() {
        h.update(&(ring.points().len() as u64).to_le_bytes());
        for p in ring.points() {
            h.update(&p.x.to_le_bytes()).update(&p.y.to_le_bytes());
        }
    }
    h.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

/// The water lines of a fixed corpus hash to the same bytes on every target (recorded once on
/// Linux x86_64): the discs, hulls and booleans are canonical arithmetic.
#[test]
fn the_corpus_hashes_to_the_recorded_water_lines() {
    let (limits, recipe) = (Limits::default(), land_rough());
    let budget = BodyBudget::of(&recipe.budget);
    let base = stack_apply(&Outline::empty(), &rect(-80 * Q, -30 * Q, 80 * Q, 30 * Q), Mode::Add, id(1), &limits, &RegionBudget::default()).unwrap().outline;
    let cape = apply_ribbon(&base, &stroke(&[(70 * Q, -10 * Q), (110 * Q, 5 * Q), (130 * Q, 30 * Q)], 2), &recipe, Mu(0.0), None, &limits, &budget).unwrap();
    let corpus = [
        ("a rectangle", line_of(&rect(0, 0, 20 * Q, 12 * Q))),
        ("a rough coast with a cape", line_of(&detail(&cape.outline).region_in(None))),
        (
            "the same, four units out",
            water_line(&detail(&cape.outline).region_in(None), &WaterLine::new(Mu(4.0), Mu(0.5)).unwrap(), &limits, &WaterBudget::default()).unwrap(),
        ),
    ];
    let recorded = [
        "43bb4910a4ee71f325e1ac4135b9d194a55166e5f68f2311af6756b4a7768985",
        "4c626fdaebf2faf392713c519bb65e329e1ed0a2b745ee8950f28028ff2af200",
        "b75e451a13d60391eb541227242199e23a7e678fec68bf15b588f1b40ebcb95d",
    ];
    let found: Vec<String> = corpus.iter().map(|(_, l)| hash(l)).collect();
    for ((name, _), (got, want)) in corpus.iter().zip(found.iter().zip(recorded)) {
        assert_eq!(got, want, "{name}; all hashes now: {found:#?}");
    }
}
