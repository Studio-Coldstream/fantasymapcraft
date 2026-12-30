//! Coast treatments (HP-02, R5 CO1b): ripples at their distance on the water side, merging and
//! vanishing as offsets do, never in land (lakes and islands in them too), shallow bands nested
//! so they tile, the geometry far from a stroke the same bits, a set per outline revision that
//! changes only where it says, a restyle that changes every ripple and no coast, and refusals.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use fantasymapcraft_base::{Limits, Mu, ObjectId, Seed, blake3};
use fantasymapcraft_brush::{BodyBudget, BrushError};
use fantasymapcraft_brush_model::{Device, Mode, Outline, Overrides, Owner};
use fantasymapcraft_geom::{BoolOp, BooleanBudget, GridPoint, GridRect, MultiPolygon, Ring, boolean};
use fantasymapcraft_region::treatment::smooth::smoothed;
use fantasymapcraft_region::treatment::{Again, LINE_TOLERANCE_MU, WORTH, Whole};
use fantasymapcraft_region::{
    CoastTreatment, ConsequenceSet, Detailed, EdgeBudget, EdgeStyle, GivenTreatment, Hatching, Lod, Meter, Pen, RegionBudget, Revision, Ripples, SetBudget,
    SetChanges, SetStyle, Shallows, Treated, TreatmentBudget, Unmetered, WaterLine, apply_ribbon, derive, stack_apply, treat, treat_again, treat_in,
    treat_metered, treated_in,
};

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

fn op(a: &MultiPolygon, b: &MultiPolygon, op: BoolOp) -> MultiPolygon {
    boolean(a, b, op, &Limits::default(), &BooleanBudget::default()).unwrap()
}

/// A many-sided disc, its radius stepping in and out a little so it has corners both ways.
fn disc(cx: i64, cy: i64, r: f64) -> MultiPolygon {
    let points: Vec<(i64, i64)> = (0..48)
        .map(|i| {
            let (sin, cos) = fantasymapcraft_base::canon::canon_sin_cos(i as f64 / 48.0);
            let rr = r * if i % 2 == 0 { 1.0 } else { 0.97 };
            (cx + (rr * cos).round() as i64, cy + (rr * sin).round() as i64)
        })
        .collect();
    poly(&points)
}

fn pen() -> Pen {
    Pen::new(Mu(0.3), 0.4, Mu(0.3), 0.0).unwrap()
}

/// Three ripples 3 map units apart, from 3 map units out.
fn three(pen: Pen) -> Ripples {
    Ripples::new(3, Mu(3.0), Mu(3.0), 1.2, 0.5, pen).unwrap()
}

fn treatment() -> CoastTreatment {
    let hatching = Hatching::new(Mu(2.0), Mu(6.0), Mu(1.0), 0.5, Pen::new(Mu(0.25), 0.3, Mu(0.1), 0.0).unwrap()).unwrap();
    CoastTreatment::new(Mu(0.5), Some(three(pen())), Some(Shallows::new(Mu(8.0), 4, 0.6).unwrap()), Some(hatching), Seed(5)).unwrap()
}

fn treated(land: &MultiPolygon, t: &CoastTreatment) -> Treated {
    treat(land, t, Lod::FULL, &Limits::default(), &TreatmentBudget::default()).unwrap()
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

/// Whether two segments cross at a point inside both (touching at an end does not count).
fn cross(a: GridPoint, b: GridPoint, c: GridPoint, d: GridPoint) -> bool {
    let o = |p: GridPoint, q: GridPoint, r: GridPoint| (i128::from(q.x - p.x) * i128::from(r.y - p.y) - i128::from(q.y - p.y) * i128::from(r.x - p.x)).signum();
    let (d1, d2, d3, d4) = (o(a, b, c), o(a, b, d), o(c, d, a), o(c, d, b));
    d1 * d2 < 0 && d3 * d4 < 0
}

/// No edge of `region` crosses another (its rings neither cross themselves nor each other).
fn assert_no_crossings(name: &str, region: &MultiPolygon) {
    let edges: Vec<(GridPoint, GridPoint)> = region.rings().flat_map(Ring::edges).collect();
    for (i, &(a, b)) in edges.iter().enumerate() {
        for &(c, d) in &edges[i + 1..] {
            assert!(!cross(a, b, c, d), "{name}: edges {a:?}–{b:?} and {c:?}–{d:?} cross");
        }
    }
}

/// HP-02 test 1 and requirement 3: every ripple's line lies at its distance from the coast, on
/// the water side, within the smoothing and the grow's tolerance (and a few quanta of snapping);
/// its ink never enters land; no ring crosses itself or another.
fn assert_ripples_at_distance(name: &str, land: &MultiPolygon, t: &CoastTreatment) {
    let out = treated(land, t);
    let r = t.ripples().unwrap();
    assert_eq!(out.ripples.len(), r.distances().len(), "{name}: a ripple is missing");
    let tolerance = LINE_TOLERANCE_MU * Q as f64;
    for line in &out.ripples {
        let (lo, hi) = (line.distance - t.smoothing() - tolerance - 8.0, line.distance + t.smoothing() + 8.0);
        assert!(!line.spine.is_empty(), "{name}: no line at {}", line.distance);
        for p in line.spine.rings().flat_map(|r| r.points()) {
            assert!(!inside(land, *p), "{name}: the line at {} enters land at {p:?}", line.distance);
            let d = distance(land, *p);
            assert!((lo..=hi).contains(&d), "{name}: a vertex of the line at {} is {d} from the coast, not {lo} to {hi}", line.distance);
        }
        let reach = r.pen().reach() + 8.0;
        for p in line.ink.rings().flat_map(|r| r.points()) {
            assert!(!inside(land, *p), "{name}: the ink of the line at {} enters land at {p:?}", line.distance);
            let d = distance(land, *p);
            assert!(d >= lo - reach && d <= hi + reach, "{name}: ink of the line at {} is {d} from the coast", line.distance);
        }
        assert_no_crossings(name, &line.spine);
        assert_no_crossings(name, &line.ink);
    }
}

/// A rough coast: a long block with a cape painted on its east end with Land-rough, its edge
/// derived; `with_cape: false` gives the block alone.
fn rough_coast(with_cape: bool) -> MultiPolygon {
    detail(&coast_outline(with_cape)).region_in(None)
}

fn coast_outline(with_cape: bool) -> Outline {
    let (limits, recipe) = (Limits::default(), land_rough());
    let base = stack_apply(&Outline::empty(), &rect(-200 * Q, -40 * Q, 200 * Q, 40 * Q), Mode::Add, id(1), &limits, &RegionBudget::default()).unwrap().outline;
    if !with_cape {
        return base;
    }
    let mut r = ribbon(knots(&[(170 * Q, -20 * Q), (220 * Q, 0), (240 * Q, 30 * Q)], |_| 50_000), 1.0, Device::Pen);
    r.id = id(3);
    apply_ribbon(&base, &r, &recipe, Mu(0.0), None, &limits, &BodyBudget::of(&recipe.budget)).unwrap().outline
}

fn detail(outline: &Outline) -> Detailed {
    let owners: BTreeSet<Owner> = outline.owners().collect();
    let styles: BTreeMap<Owner, EdgeStyle> =
        owners.into_iter().zip(1..).map(|(o, n)| (o, EdgeStyle::of(&land_rough(), Seed(n), 1.0, &Overrides::default()).unwrap())).collect();
    derive(outline, &styles, Lod::FULL, &Limits::default(), &EdgeBudget::default(), None).unwrap()
}

/// A star with sharp tips and bends.
fn star() -> MultiPolygon {
    let points: Vec<(i64, i64)> = (0..14)
        .map(|i| {
            let (sin, cos) = fantasymapcraft_base::canon::canon_sin_cos(i as f64 / 14.0);
            let r = if i % 2 == 0 { 30.0 } else { 9.0 } * Q as f64;
            ((r * cos).round() as i64, (r * sin).round() as i64)
        })
        .collect();
    poly(&points)
}

#[test]
fn every_ripple_lies_at_its_distance_on_the_water_side_and_never_crosses_itself() {
    let t = CoastTreatment::new(Mu(0.5), Some(three(pen())), None, None, Seed(5)).unwrap();
    assert_ripples_at_distance("a star", &star(), &t);
    assert_ripples_at_distance("a rough coast with a cape", &rough_coast(true), &t);
    // An island with a lake far wider than the ripples: the lake keeps rings of its own, inside it.
    let atoll = op(&rect(0, 0, 60 * Q, 60 * Q), &rect(15 * Q, 15 * Q, 45 * Q, 45 * Q), BoolOp::Difference);
    assert_ripples_at_distance("an atoll", &atoll, &t);
    let out = treated(&atoll, &t);
    for line in &out.ripples {
        let holes: Vec<&Ring> = line.spine.polygons().iter().flat_map(|p| p.holes()).collect();
        assert_eq!(holes.len(), 1, "the lake's ring at {}", line.distance);
        assert!(holes[0].points().iter().all(|p| (15 * Q..=45 * Q).contains(&p.x) && (15 * Q..=45 * Q).contains(&p.y)));
    }
    // A dry, broken pen stays as close to its line and as far from land.
    let dry = CoastTreatment::new(Mu(0.5), Some(three(Pen::new(Mu(0.3), 0.8, Mu(0.3), 0.5).unwrap())), None, None, Seed(5)).unwrap();
    assert_ripples_at_distance("a dry pen", &rough_coast(true), &dry);
}

/// HP-02 test 2: two islands a gap of 1.5 d apart share one ring at d, and farther apart each
/// keeps its own; a bay narrower than 2d gets no line inside it and nothing turned inside out.
#[test]
fn ripples_merge_between_close_islands_and_vanish_in_a_narrow_bay() {
    let t = CoastTreatment::new(Mu(0.0), Some(Ripples::new(1, Mu(3.0), Mu(3.0), 1.0, 0.0, pen()).unwrap()), None, None, Seed(1)).unwrap();
    let d = 3 * Q;
    let islands = |gap: i64| {
        let a = disc(0, 0, 10.0 * Q as f64);
        let b = disc(20 * Q + gap, 0, 10.0 * Q as f64);
        MultiPolygon::new(a.polygons().iter().chain(b.polygons()).cloned())
    };
    let near = treated(&islands(3 * d / 2), &t);
    assert_eq!(near.ripples[0].spine.rings().count(), 1, "islands 1.5d apart do not share one ring");
    let far = treated(&islands(3 * d), &t);
    assert_eq!(far.ripples[0].spine.rings().count(), 2, "islands 3d apart share a ring");

    // A bay 1.5d wide and deep: its line does not go in; one 4d wide keeps one going in.
    let block = rect(0, 0, 60 * Q, 40 * Q);
    for (width, enters) in [(3 * d / 2, false), (4 * d, true)] {
        let bay = rect(30 * Q - width / 2, 10 * Q, 30 * Q + width / 2, 40 * Q);
        let land = op(&block, &bay, BoolOp::Difference);
        let out = treated(&land, &t);
        let line = &out.ripples[0].spine;
        assert_eq!((line.polygons().len(), line.polygons()[0].holes().len()), (1, 0), "a bay {width} wide turned the line inside out");
        let deep = line.rings().flat_map(|r| r.points()).any(|p| p.y < 36 * Q && (30 * Q - width / 2..=30 * Q + width / 2).contains(&p.x));
        assert_eq!(deep, enters, "a bay {width} wide: the line goes in: {deep}");
        assert!(line.twice_area() > land.twice_area());
        assert_ripples_at_distance("a bay", &land, &t);
    }
}

/// HP-02 test 3: around a lake in an island in a lake in an island, no water treatment's ink
/// lies in land, and every shallow area holds the land it is painted under.
#[test]
fn water_treatments_never_enter_land_round_a_lake_in_an_island_in_a_lake() {
    let island = op(&disc(0, 0, 90.0 * Q as f64), &disc(0, 0, 60.0 * Q as f64), BoolOp::Difference);
    let inner = op(&disc(0, 0, 35.0 * Q as f64), &disc(0, 0, 14.0 * Q as f64), BoolOp::Difference);
    let land = op(&island, &inner, BoolOp::Union);
    assert_eq!(land.rings().count(), 4);
    let t = treatment();
    let out = treated(&land, &t);
    assert!(out.marks > 100, "too few hatch marks: {}", out.marks);
    for (name, ink) in out.ripples.iter().map(|r| ("a ripple", &r.ink)).chain(out.hatching.iter().map(|h| ("the hatching", &h.ink))) {
        assert!(!ink.is_empty(), "{name}: nothing drawn");
        for p in ink.rings().flat_map(|r| r.points()) {
            assert!(!inside(&land, *p), "{name} enters land at {p:?}");
        }
        // Each lake holds some of it: the water side of every coast is treated.
        for r in [12.0, 50.0] {
            let found = ink.rings().flat_map(|r| r.points()).any(|p| {
                let (x, y) = (p.x as f64 / Q as f64, p.y as f64 / Q as f64);
                (x * x + y * y).sqrt() < r
            });
            assert!(found, "{name}: nothing inside radius {r}");
        }
    }
    for band in &out.shallows {
        assert!(op(&land, &band.area, BoolOp::Difference).is_empty(), "a shallow area does not hold the land at {}", band.distance);
    }
}

/// HP-02 requirement 4: each shallow area holds the one inside it, so the bands painted outermost
/// first leave no gap and paint nothing twice by accident, and the stack reads denser towards the
/// coast.
#[test]
fn shallow_areas_nest_and_their_stack_reads_denser_towards_the_coast() {
    let t = CoastTreatment::new(Mu(0.5), None, Some(Shallows::new(Mu(12.0), 5, 0.7).unwrap()), None, Seed(5)).unwrap();
    for (name, land) in [("a rough coast", rough_coast(true)), ("a star", star())] {
        let out = treated(&land, &t);
        assert_eq!(out.shallows.len(), 5, "{name}");
        // Outermost first.
        for pair in out.shallows.windows(2) {
            let (outer, inner) = (&pair[0], &pair[1]);
            assert!(outer.distance > inner.distance);
            assert!(
                op(&inner.area, &outer.area, BoolOp::Difference).is_empty(),
                "{name}: the area at {} pokes out of the one at {}",
                inner.distance,
                outer.distance
            );
        }
        // What each band reads as: 1 − Π(1 − alpha) over the areas that cover it.
        let mut covered = 1.0;
        let mut reads = Vec::new();
        for band in &out.shallows {
            covered *= 1.0 - band.alpha;
            reads.push(1.0 - covered);
        }
        assert!(reads.windows(2).all(|w| w[1] > w[0]), "{name}: bands nearer the coast do not read denser: {reads:?}");
        assert!((reads.last().unwrap() - 0.7).abs() < 1e-9, "{name}: the nearest band reads {}", reads.last().unwrap());
    }
}

/// Every edge of `region` lying in `area` (both ends).
fn edges_in(region: &MultiPolygon, area: GridRect) -> BTreeSet<(GridPoint, GridPoint)> {
    region.rings().flat_map(Ring::edges).filter(|(a, b)| area.contains(*a) && area.contains(*b)).collect()
}

/// HP-02 test 5 and requirement 6: after a stroke at the east end of a long coast, everything
/// drawn at its west end (ripple ink, hatch marks with their places, shallow areas) is the same
/// bits.
#[test]
fn a_stroke_at_one_end_leaves_the_treatment_at_the_other_bit_identical() {
    let t = treatment();
    let (before, after) = (treated(&rough_coast(false), &t), treated(&rough_coast(true), &t));
    let west = GridRect::new(GridPoint::new(-300 * Q, -100 * Q), GridPoint::new(0, 100 * Q));
    let mut compared = 0;
    for (k, (a, b)) in before.areas().zip(after.areas()).enumerate() {
        let (was, is) = (edges_in(a, west), edges_in(b, west));
        assert!(!was.is_empty());
        if was != is {
            let gone: Vec<_> = was.difference(&is).take(6).collect();
            let came: Vec<_> = is.difference(&was).take(6).collect();
            panic!("part {k}: the west end changed: gone {gone:?} came {came:?} ({} vs {})", was.len(), is.len());
        }
        compared += was.len();
    }
    assert!(compared > 1000, "compared only {compared} edges");
    // And the east end did change.
    let east = GridRect::new(GridPoint::new(150 * Q, -100 * Q), GridPoint::new(300 * Q, 100 * Q));
    assert!(before.areas().zip(after.areas()).any(|(a, b)| edges_in(a, east) != edges_in(b, east)));
    // The smoothed copy too: its west end is the same.
    let (ca, cb) = (
        smoothed(&rough_coast(false), 512.0, &Limits::default(), &BooleanBudget::default(), u64::MAX).unwrap(),
        smoothed(&rough_coast(true), 512.0, &Limits::default(), &BooleanBudget::default(), u64::MAX).unwrap(),
    );
    assert_eq!(edges_in(&ca, west), edges_in(&cb, west));
}

fn style(t: CoastTreatment) -> SetStyle {
    SetStyle { line: WaterLine::new(Mu(1.5), Mu(0.15)).unwrap(), coast: Some((t, Lod::FULL)) }
}

/// Every edge of every area of the set (water line included) outside all of `areas`.
fn outside(set: &ConsequenceSet, areas: &[GridRect]) -> BTreeSet<(u8, GridPoint, GridPoint)> {
    let coast = set.coast.as_ref().map(|c| c.treated.areas().cloned().collect::<Vec<_>>()).unwrap_or_default();
    std::iter::once(&set.line)
        .chain(&coast)
        .enumerate()
        .flat_map(|(k, a)| a.rings().flat_map(Ring::edges).map(move |(p, q)| (k as u8, p, q)))
        .filter(|(_, p, q)| !areas.iter().any(|r| r.contains(*p) || r.contains(*q)))
        .collect()
}

/// B.3a on the treatment: one set per outline revision; a stroke changes it only inside the areas
/// it reports, which lie near the stroke; a stroke that changes no edge changes nothing; after
/// commit the set equals a fresh derivation, whatever the sets before it.
#[test]
fn a_treated_set_changes_only_where_it_says_and_equals_a_fresh_one_after_commit() {
    let (limits, budget) = (Limits::default(), SetBudget::default());
    let s = style(treatment());
    let (plain, caped) = (coast_outline(false), coast_outline(true));
    let (first, second) = (detail(&plain), detail(&caped));
    let set = ConsequenceSet::derive_styled(id(50), 1, &first, &s, &limits, &budget).unwrap();

    // The same outline again: the same set, shared.
    let step = Revision { revision: 2, previous: &first, detailed: &first, dirty: GridRect::new(GridPoint::new(0, 0), GridPoint::new(0, 0)) };
    let (same, change) = set.next_styled(&step, &[step.dirty], &s, &limits, &budget).unwrap();
    assert_eq!(change, SetChanges::None);
    assert!(Arc::ptr_eq(&same.coast.as_ref().unwrap().treated.ripples[0].ink, &set.coast.as_ref().unwrap().treated.ripples[0].ink));

    // The cape: changes only inside what is reported, and that lies at the east end.
    let dirty = GridRect::new(GridPoint::new(140 * Q, -60 * Q), GridPoint::new(280 * Q, 60 * Q));
    let step = Revision { revision: 3, previous: &first, detailed: &second, dirty };
    let (next, change) = same.next_styled(&step, &[dirty], &s, &limits, &budget).unwrap();
    let SetChanges::Within(areas) = change else { panic!("{change:?}") };
    assert!(areas.iter().all(|a| a.min().x > -150 * Q), "a reported area reaches the far coast: {areas:?}");
    assert_eq!(outside(&same, &areas), outside(&next, &areas), "the set changed outside what it reported");
    let fresh = ConsequenceSet::derive_styled(id(50), 3, &second, &s, &limits, &budget).unwrap();
    assert_eq!(next, fresh, "the set after the stroke is not a fresh derivation");

    // A stroke at the closed end of a notch 10 map units wide: the areas 6 map units and more out
    // close over the notch and do not change, so they keep their allocations; the nearer ones do.
    let (limits_, region) = (Limits::default(), RegionBudget::default());
    let block = stack_apply(&Outline::empty(), &rect(-60 * Q, -40 * Q, 60 * Q, 40 * Q), Mode::Add, id(1), &limits_, &region).unwrap().outline;
    let notched = stack_apply(&block, &rect(-5 * Q, -10 * Q, 5 * Q, 41 * Q), Mode::Remove, id(2), &limits_, &region).unwrap().outline;
    let filled = stack_apply(&notched, &rect(-6 * Q, -11 * Q, 6 * Q, -6 * Q), Mode::Add, id(3), &limits_, &region).unwrap().outline;
    let (before, after) = (detail(&notched), detail(&filled));
    let set = ConsequenceSet::derive_styled(id(51), 1, &before, &s, &limits, &budget).unwrap();
    let dirty = GridRect::new(GridPoint::new(-7 * Q, -12 * Q), GridPoint::new(7 * Q, -5 * Q));
    let step = Revision { revision: 2, previous: &before, detailed: &after, dirty };
    let (next, change) = set.next_styled(&step, &[dirty], &s, &limits, &budget).unwrap();
    assert!(matches!(change, SetChanges::Within(_)), "{change:?}");
    let (was, now) = (&set.coast.as_ref().unwrap().treated, &next.coast.as_ref().unwrap().treated);
    let shared = now.areas().zip(was.areas()).filter(|(a, b)| Arc::ptr_eq(a, b)).count();
    let total = now.areas().count();
    assert!(shared > 0 && shared < total, "{shared} of {total} areas shared");
    assert_eq!(next, ConsequenceSet::derive_styled(id(51), 2, &after, &s, &limits, &budget).unwrap());
}

/// HP-02 test 8: switching the ripples from a fine pen to a dry, broken one changes every ripple
/// and nothing of the coast or of where the lines run: one new set, the whole of it.
#[test]
fn restyling_the_ripples_changes_every_ripple_and_no_line_they_follow() {
    let (limits, budget) = (Limits::default(), SetBudget::default());
    let fine = CoastTreatment::new(Mu(0.5), Some(three(Pen::new(Mu(0.2), 0.0, Mu(0.0), 0.0).unwrap())), None, None, Seed(5)).unwrap();
    let dry = CoastTreatment::new(Mu(0.5), Some(three(Pen::new(Mu(0.4), 0.8, Mu(0.4), 0.45).unwrap())), None, None, Seed(5)).unwrap();
    let edge = detail(&coast_outline(true));
    let set = ConsequenceSet::derive_styled(id(50), 1, &edge, &style(fine), &limits, &budget).unwrap();
    let step = Revision { revision: 2, previous: &edge, detailed: &edge, dirty: GridRect::new(GridPoint::new(0, 0), GridPoint::new(0, 0)) };
    let (next, change) = set.next_styled(&step, &[step.dirty], &style(dry), &limits, &budget).unwrap();
    assert_eq!(change, SetChanges::Whole);
    let (a, b) = (&set.coast.as_ref().unwrap().treated, &next.coast.as_ref().unwrap().treated);
    for (x, y) in a.ripples.iter().zip(&b.ripples) {
        assert_eq!(x.spine, y.spine, "the line a ripple follows moved");
        assert_ne!(x.ink, y.ink, "a ripple kept its ink");
    }
    // The dry pen breaks: more pieces of ink than a fine pen's two sides a ring.
    let pieces = |t: &Treated| t.ripples.iter().map(|r| r.ink.polygons().len()).sum::<usize>();
    assert!(pieces(b) > pieces(a), "the dry pen did not break: {} pieces, fine {}", pieces(b), pieces(a));
    assert_eq!(next.line, set.line, "the water line changed");
}

/// The level of detail: zoomed out, ripples closer than a few pixels are left out, so the
/// treatment draws fewer and says so; at full detail none is.
#[test]
fn zoomed_out_close_ripples_are_left_out_and_counted() {
    let t = treatment();
    let land = rough_coast(true);
    let full = treated(&land, &t);
    assert_eq!((full.ripples.len(), full.thinned), (3, 0));
    let far = treat(&land, &t, Lod { mu_per_px: 2.0 }, &Limits::default(), &TreatmentBudget::default()).unwrap();
    assert!(far.ripples.len() < 3 && usize::from(far.thinned) == 3 - far.ripples.len(), "{} ripples, {} thinned", far.ripples.len(), far.thinned);
    assert!(far.marks < full.marks, "hatching was not thinned");
    assert!(far.vertices < full.vertices);
}

#[test]
fn what_a_treatment_refuses() {
    fn model<T>(r: Result<T, BrushError>) -> bool {
        matches!(r, Err(BrushError::Model(_)))
    }
    // §4.9: fifty ripples, a spacing below the line width, a negative or zero offset, numbers that
    // are not numbers.
    assert!(model(Ripples::new(50, Mu(3.0), Mu(3.0), 1.0, 0.0, pen())));
    assert!(model(Ripples::new(0, Mu(3.0), Mu(3.0), 1.0, 0.0, pen())));
    assert!(model(Ripples::new(3, Mu(3.0), Mu(0.2), 1.0, 0.0, pen())));
    for first in [-1.0, 0.0, f64::NAN, 65.0] {
        assert!(model(Ripples::new(3, Mu(first), Mu(3.0), 1.0, 0.0, pen())), "{first}");
    }
    assert!(model(Ripples::new(3, Mu(3.0), Mu(3.0), 2.5, 0.0, pen())));
    assert!(model(Ripples::new(10, Mu(3.0), Mu(8.0), 2.0, 0.0, pen())), "the last ripple past 64 map units");
    for (w, s, wob, b) in
        [(0.0, 0.0, 0.0, 0.0), (5.0, 0.0, 0.0, 0.0), (0.3, 1.5, 0.0, 0.0), (0.3, 0.0, -1.0, 0.0), (0.3, 0.0, 0.0, 0.9), (f64::INFINITY, 0.0, 0.0, 0.0)]
    {
        assert!(model(Pen::new(Mu(w), s, Mu(wob), b)), "{w} {s} {wob} {b}");
    }
    // Ripples closer than twice the pen's reach and the grow's tolerance (2.07 map units here).
    assert!(model(Ripples::new(3, Mu(3.0), Mu(1.05), 1.0, 0.0, pen())));
    assert!(Ripples::new(3, Mu(3.0), Mu(1.1), 1.0, 0.0, pen()).is_ok());
    // A first shallow band no wider than the smoothing: a sliver of sea between land and band.
    assert!(model(CoastTreatment::new(Mu(2.0), None, Some(Shallows::new(Mu(4.0), 4, 0.5).unwrap()), None, Seed(1))));
    assert!(model(Shallows::new(Mu(8.0), 0, 0.5)));
    assert!(model(Shallows::new(Mu(8.0), fantasymapcraft_region::MAX_BANDS + 1, 0.5)));
    assert!(model(Shallows::new(Mu(8.0), 3, 0.0)));
    assert!(model(Hatching::new(Mu(2.0), Mu(2.5), Mu(1.0), 0.5, pen())), "a band too thin for its pen");
    // A first ripple whose pen and smoothing would reach the coast; nothing at all.
    assert!(model(CoastTreatment::new(Mu(0.5), Some(Ripples::new(3, Mu(0.9), Mu(3.0), 1.0, 0.0, pen()).unwrap()), None, None, Seed(1))));
    assert!(model(CoastTreatment::new(Mu(0.5), None, None, None, Seed(1))));
    assert!(model(CoastTreatment::new(Mu(5.0), None, Some(Shallows::new(Mu(8.0), 3, 0.5).unwrap()), None, Seed(1))));
    // Land over its vertex cap, output over its vertex budget, land at the map's edge: refused,
    // never a panic.
    let t = treatment();
    let star = star();
    let tight = TreatmentBudget { max_vertices: 3, ..TreatmentBudget::default() };
    assert_eq!(treat(&star, &t, Lod::FULL, &Limits::default(), &tight), Err(BrushError::TooManyVertices { cap: 3 }));
    let small = TreatmentBudget { per_level: 0, ..TreatmentBudget::default() };
    assert!(matches!(treat(&star, &t, Lod::FULL, &Limits::default(), &small), Err(BrushError::OverVertexBudget { .. })));
    let max = Limits::default().max_extent_quanta();
    assert!(treat(&rect(max - 10 * Q, 0, max, 10 * Q), &t, Lod::FULL, &Limits::default(), &TreatmentBudget::default()).is_err());
    assert_eq!(treat(&MultiPolygon::empty(), &t, Lod::FULL, &Limits::default(), &TreatmentBudget::default()), Ok(Treated::default()));
}

fn hash(t: &Treated) -> String {
    let mut h = blake3::Hasher::new();
    for area in t.areas() {
        for ring in area.rings() {
            h.update(&(ring.points().len() as u64).to_le_bytes());
            for p in ring.points() {
                h.update(&p.x.to_le_bytes()).update(&p.y.to_le_bytes());
            }
        }
    }
    h.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

/// The treatments of a fixed corpus hash to the same bytes on every target (recorded once on
/// Linux x86_64): smoothing, grows, unions, the pen's noise and the hatch stations are canonical
/// arithmetic.
#[test]
fn the_corpus_hashes_to_the_recorded_treatments() {
    let corpus = [("a star", treated(&star(), &treatment())), ("a rough coast with a cape", treated(&rough_coast(true), &treatment()))];
    let recorded = ["9f412c2b5867c4dfa41a5182a1a906f2deae2ffa63b2b0d2c5e906cdb024dffc", "55846bdc1e55338128f04db64214fe48d493d739a1afce88807fe0e5080472e0"];
    let found: Vec<String> = corpus.iter().map(|(_, t)| hash(t)).collect();
    for ((name, _), (got, want)) in corpus.iter().zip(found.iter().zip(recorded)) {
        assert_eq!(got, want, "{name}; all hashes now: {found:#?}");
    }
}

/// Codex's case: a lake 4.1 map units wide, hatched from 2 to 6 map units out with a pen 0.3 wide
/// and no smoothing, leaves a slit of water 0.1 wide inside the band's inner edge. No mark may
/// jump it into the land across: no ink lies in land.
#[test]
fn hatching_never_crosses_a_nearly_closed_lake_into_land() {
    let land = op(&rect(-30 * Q, -30 * Q, 30 * Q, 30 * Q), &poly(&[(-2099, -20 * Q), (2099, -20 * Q), (2099, 20 * Q), (-2099, 20 * Q)]), BoolOp::Difference);
    let pen = Pen::new(Mu(0.3), 0.0, Mu(0.0), 0.0).unwrap();
    let t = CoastTreatment::new(Mu(0.0), None, None, Some(Hatching::new(Mu(2.0), Mu(6.0), Mu(1.0), 0.0, pen).unwrap()), Seed(2)).unwrap();
    let out = treated(&land, &t);
    let ink = &out.hatching.as_ref().unwrap().ink;
    assert!(!ink.is_empty(), "nothing hatched round the block");
    assert!(op(ink, &land, BoolOp::Intersection).is_empty(), "hatch ink lies in land");
    for p in ink.rings().flat_map(|r| r.points()) {
        assert!(!inside(&land, *p), "hatch ink enters land at {p:?}");
    }
}

/// HP-02 requirements 5–6 on a coast stored sparsely: lengthening its long edges at their east ends
/// along their own lines (one level, one slanting) leaves every edge drawn in the west half the
/// same bits: the anchors, the pen's samples and the hatch stations are phased from the map, not
/// from where an edge ends.
#[test]
fn lengthening_a_long_edge_at_one_end_leaves_the_far_end_bit_identical() {
    let short = poly(&[(0, 0), (100 * Q, 0), (100 * Q, 40 * Q), (0, 30 * Q)]);
    let long = poly(&[(0, 0), (110 * Q, 0), (110 * Q, 41 * Q), (0, 30 * Q)]);
    let t = treatment();
    let (before, after) = (treated(&short, &t), treated(&long, &t));
    let west = GridRect::new(GridPoint::new(-100 * Q, -100 * Q), GridPoint::new(50 * Q, 100 * Q));
    let mut compared = 0;
    for (k, (a, b)) in before.areas().zip(after.areas()).enumerate() {
        let (was, is) = (edges_in(a, west), edges_in(b, west));
        assert!(!was.is_empty(), "part {k} draws nothing in the west");
        assert_eq!(was, is, "part {k} changed in the west");
        compared += was.len();
    }
    assert!(compared > 500, "compared only {compared} edges");
    assert!(before.marks > 50);
}

/// Zoomed out, the copy is smoothed past a narrow first band: the first shallow area then holds
/// the land itself, so no sliver of sea shows between land and band. (What is left is the union's
/// snapping, slivers along the coast far under a quarter of a quantum wide; without the union a
/// band some map units wide.)
#[test]
fn the_first_shallow_area_holds_the_land_when_zoomed_out() {
    let t = CoastTreatment::new(Mu(0.3), None, Some(Shallows::new(Mu(1.5), 1, 0.6).unwrap()), None, Seed(5)).unwrap();
    for land in [rough_coast(true), star()] {
        let length: f64 = land
            .rings()
            .flat_map(Ring::edges)
            .map(|(a, b)| {
                let (dx, dy) = ((b.x - a.x) as f64, (b.y - a.y) as f64);
                (dx * dx + dy * dy).sqrt()
            })
            .sum();
        for mu_per_px in [0.0, 1.0, 6.0] {
            let out = treat(&land, &t, Lod { mu_per_px }, &Limits::default(), &TreatmentBudget::default()).unwrap();
            for band in &out.shallows {
                let left = op(&land, &band.area, BoolOp::Difference);
                assert!(
                    (left.twice_area() as f64) < length / 2.0,
                    "at {mu_per_px} map units a pixel the area at {} leaves {} square quanta of land out",
                    band.distance,
                    left.twice_area() / 2
                );
            }
        }
    }
}
/// Requirement 6 at a budget threshold: fine teeth on one 32 mu cell of a long straight coast,
/// too small to survive the smoothing (the copy is the same), raise that cell's budget past what
/// its ripples need, so its plan tips from coarsened to full. The ripples change (only the plan
/// can have changed them), and nowhere beyond the stated neighbourhood: three times the cells a
/// cell looks out for its payer (the treatment's reach in cells, plus two) and one more.
#[test]
fn a_cell_tipped_over_its_budget_changes_the_treatment_only_near_it() {
    let t = CoastTreatment::new(Mu(0.5), Some(three(pen())), None, None, Seed(5)).unwrap();
    let base = [(800 * Q, 10 * Q), (800 * Q, 100 * Q), (0, 100 * Q), (0, 10 * Q)];
    let before = poly(&base);
    let copy = |l: &MultiPolygon| smoothed(l, 0.5 * Q as f64, &Limits::default(), &BooleanBudget::default(), u64::MAX).unwrap();
    // Teeth a quantum high in the cell from 384 to 416 map units, placed where none is a hashed
    // anchor, so the smoothed copy is unchanged.
    let after = (0..200)
        .map(|o| {
            let mut points: Vec<(i64, i64)> = (0..25).map(|i| (390 * Q + o * 7 + i * 800, 10 * Q + (i % 2))).collect();
            points.extend(base);
            poly(&points)
        })
        .find(|after| copy(after) == copy(&before))
        .unwrap();
    let budget = TreatmentBudget { cell_floor: 16, ..TreatmentBudget::default() };
    let (was, is) = (treat(&before, &t, Lod::FULL, &Limits::default(), &budget).unwrap(), treat(&after, &t, Lod::FULL, &Limits::default(), &budget).unwrap());
    assert!(was.coarsened > 0, "nothing was coarsened");
    assert_ne!(was.ripples, is.ripples, "the teeth's cell did not tip");
    // The reach (9.6 map units and the pen's) is under a cell: a cell looks two cells out for its
    // payer, so the neighbourhood is 3·2 + 1 = 7 cells either side of the cell at 384.
    let cells = 7 * 32 * Q;
    for area in [
        GridRect::new(GridPoint::new(-100 * Q, -100 * Q), GridPoint::new(384 * Q - cells, 200 * Q)),
        GridRect::new(GridPoint::new(416 * Q + cells, -100 * Q), GridPoint::new(900 * Q, 200 * Q)),
    ] {
        for (a, b) in was.ripples.iter().zip(&is.ripples) {
            let (x, y) = (edges_in(&a.ink, area), edges_in(&b.ink, area));
            assert!(x.len() > 100, "too little drawn far away to compare");
            assert_eq!(x, y, "a ripple changed far from the tipped cell");
        }
    }
}

/// A long edge lengthened along its own line (the review's counterexample: `(0, 0) → (3145728,
/// 144)` lengthened to `(3211264, 147)`, on either axis): where it crosses the grid thousands of
/// map units from the change, the anchor is the same point, rounded exactly from the line.
#[test]
fn a_grid_anchor_is_where_its_line_crosses_the_grid_whatever_the_edge_s_ends() {
    for swap in [false, true] {
        let at = |x: i64, y: i64| if swap { (y, x) } else { (x, y) };
        let shape = |end: (i64, i64)| poly(&[at(0, 0), at(end.0, end.1), at(end.0, 1_000_000), at(0, 1_000_000)]);
        let copy = |l: &MultiPolygon| -> BTreeSet<GridPoint> {
            let near = |p: &GridPoint| if swap { p.y < 1_000_000 && p.x < 1_000 } else { p.x < 1_000_000 && p.y < 1_000 };
            smoothed(l, 0.5 * Q as f64, &Limits::default(), &BooleanBudget::default(), u64::MAX)
                .unwrap()
                .rings()
                .flat_map(|r| r.points().to_vec())
                .filter(near)
                .collect()
        };
        let (was, is) = (copy(&shape((3_145_728, 144))), copy(&shape((3_211_264, 147))));
        assert!(was.len() > 10, "too few anchors to compare");
        assert_eq!(was, is, "an anchor moved far from the change (swapped: {swap})");
    }
}

/// A slanted edge lengthened along its own line, at no smoothing and at some: the hatching near
/// its other end is the same bits (the copy is cut at the grid even unsmoothed, and where a mark
/// meets the band is computed from the band edge's line, not its ends).
#[test]
fn lengthening_a_slanted_edge_along_its_line_leaves_the_hatching_at_its_other_end_bit_identical() {
    let near = GridRect::new(GridPoint::new(-60 * Q, -60 * Q), GridPoint::new(60 * Q, 60 * Q));
    for smoothing in [0.0, 0.5] {
        let hatching = Hatching::new(Mu(2.0), Mu(6.0), Mu(1.0), 0.0, Pen::new(Mu(0.25), 0.3, Mu(0.1), 0.0).unwrap()).unwrap();
        let t = CoastTreatment::new(Mu(smoothing), None, None, Some(hatching), Seed(5)).unwrap();
        for (p, q) in [(5_i64, 2_i64), (27_376, 37_973)] {
            let len = (p * p + q * q).isqrt();
            // A band 40 map units wide along the edge from the origin to `k·(p, q)`.
            let (vx, vy) = (-q * 40 * Q / len, p * 40 * Q / len);
            let shape = |k: i64| poly(&[(0, 0), (p * k, q * k), (p * k + vx, q * k + vy), (vx, vy)]);
            let k = 400 * Q / len;
            let ink = |k: i64| edges_in(&treated(&shape(k), &t).hatching.unwrap().ink, near);
            let was = ink(k);
            assert!(was.len() > 100, "too little drawn near the origin");
            for i in 1..20 {
                assert_eq!(ink(k + i * k / 37), was, "lengthened {i}/37 ({p}, {q}) at smoothing {smoothing}: the hatching moved");
            }
        }
    }
}

/// Requirement 6 at a budget threshold, for the hatching: as for the ripples, teeth too small to
/// survive the smoothing tip one cell's plan, on a coast of bays where marks cross at their heads
/// and run 38 map units out. The marks change, and nowhere beyond the stated neighbourhood:
/// `3R + H` cells (`R` = 1 + 2 for a reach of 40.8 map units, `H` = ⌈3 · 38.25 / 32⌉ + 1 = 5).
#[test]
fn a_cell_tipped_over_its_budget_changes_the_hatching_only_near_it() {
    let hatching = Hatching::new(Mu(2.0), Mu(40.0), Mu(1.0), 0.5, Pen::new(Mu(0.25), 0.3, Mu(0.1), 0.0).unwrap()).unwrap();
    let t = CoastTreatment::new(Mu(0.5), None, None, Some(hatching), Seed(5)).unwrap();
    // The coast along y = 10 map units, with a bay 12 deep every 96 map units (the land above).
    let bays = (0..17).flat_map(|i| {
        let x = 96 * i * Q;
        [(x + 40 * Q, 10 * Q), (x + 48 * Q, 22 * Q), (x + 56 * Q, 10 * Q)]
    });
    let base: Vec<(i64, i64)> = [(1632 * Q, 10 * Q), (1632 * Q, 200 * Q), (-10 * Q, 200 * Q), (-10 * Q, 10 * Q)].into_iter().chain(bays).collect();
    let before = poly(&base);
    let copy = |l: &MultiPolygon| smoothed(l, 0.5 * Q as f64, &Limits::default(), &BooleanBudget::default(), u64::MAX).unwrap();
    // Teeth a quantum high in the cell from 768 to 800 map units (between the bays at 712–728 and
    // 808–824), placed where none is a hashed anchor.
    let after = (0..200)
        .map(|o| {
            let mut points = base.clone();
            let at = points.iter().position(|&p| p == (808 * Q, 10 * Q)).unwrap();
            for i in (0..25).rev() {
                points.insert(at, (772 * Q + o * 7 + i * 800, 10 * Q + (i % 2)));
            }
            poly(&points)
        })
        .find(|after| copy(after) == copy(&before))
        .unwrap();
    let budget = TreatmentBudget { cell_floor: 8, ..TreatmentBudget::default() };
    let (was, is) = (treat(&before, &t, Lod::FULL, &Limits::default(), &budget).unwrap(), treat(&after, &t, Lod::FULL, &Limits::default(), &budget).unwrap());
    assert!(was.coarsened > 0, "nothing was coarsened");
    assert_ne!(was.hatching, is.hatching, "the teeth's cell did not tip");
    let cells = 14 * 32 * Q;
    let (a, b) = (was.hatching.unwrap(), is.hatching.unwrap());
    for area in [
        GridRect::new(GridPoint::new(-100 * Q, -100 * Q), GridPoint::new(768 * Q - cells, 300 * Q)),
        GridRect::new(GridPoint::new(800 * Q + cells, -100 * Q), GridPoint::new(1800 * Q, 300 * Q)),
    ] {
        let (x, y) = (edges_in(&a.ink, area), edges_in(&b.ink, area));
        assert!(x.len() > 100, "too little drawn far away to compare");
        assert_eq!(x, y, "the hatching changed far from the tipped cell");
    }
}

/// A meter that allows `left` steps outstanding: what it holds now and at most, every charge and
/// refund in order, and whether it was called again after it said no.
struct Allowance {
    left: u64,
    paid: u64,
    peak: u64,
    events: Vec<i128>,
    refused: bool,
    after: bool,
}

impl Allowance {
    fn new(left: u64) -> Self {
        Allowance { left, paid: 0, peak: 0, events: Vec::new(), refused: false, after: false }
    }
}

impl Meter for Allowance {
    fn spend(&mut self, steps: u64) -> bool {
        self.after |= self.refused;
        if steps > self.left {
            self.refused = true;
            return false;
        }
        self.left -= steps;
        self.paid += steps;
        self.peak = self.peak.max(self.paid);
        self.events.push(i128::from(steps));
        true
    }

    fn refund(&mut self, steps: u64) {
        self.after |= self.refused;
        let back = steps.min(self.paid);
        self.paid -= back;
        self.left += back;
        self.events.push(-i128::from(back));
    }
}

/// Codex's reviews of #499: a metered treatment pays as it goes, at least the vertices it makes,
/// and draws what the unmetered one draws. Each grow, union and region from loops reserves its
/// bound on the vertices it can give before it runs and settles after (so some is given back).
/// A meter that says no to any charge, a reservation as large as any among them, stops the
/// treatment there: refused, never holding more than it allowed, and never called again (so the
/// operation the charge was for never ran).
#[test]
fn a_meter_pays_for_a_treatment_as_it_goes_and_stops_it_where_it_says_no() {
    let (land, t) = (disc(0, 0, 40.0 * Q as f64), treatment());
    let metered = |left: u64| {
        let mut meter = Allowance::new(left);
        let got = treat_metered(&land, &t, Lod::FULL, &Limits::default(), &TreatmentBudget::default(), &mut meter);
        (got, meter)
    };
    let (whole, meter) = metered(u64::MAX);
    let whole = whole.unwrap();
    assert_eq!(hash(&whole), hash(&treated(&land, &t)), "the meter changes nothing drawn");
    assert!(meter.paid >= whole.vertices, "{} paid for {} vertices made", meter.paid, whole.vertices);
    assert!(meter.events.iter().any(|&e| e < 0) && meter.peak > meter.paid, "reservations were made ahead and settled");
    assert!(metered(meter.peak).0.is_ok(), "the most it held at once is enough");
    // The charges that take what is held to a new peak, each with what was held just before it:
    // a meter allowing one step less than that peak stops at that charge and no earlier.
    let (mut held, mut peak, mut peaks) = (0i128, 0i128, Vec::new());
    for (k, &e) in meter.events.iter().enumerate() {
        if e > 0 && held + e > peak {
            peaks.push((k, held + e - 1));
        }
        held += e;
        peak = peak.max(held);
    }
    // A reservation is a charge given back in part right after: at least one is among them.
    assert!(peaks.iter().any(|&(k, _)| meter.events.get(k + 1).is_some_and(|&e| e < 0)), "a reservation sets a peak: {:?}", meter.events);
    for (k, short) in peaks {
        let left = u64::try_from(short).unwrap();
        let (got, stopped) = metered(left);
        assert!(matches!(got, Err(BrushError::OverVertexBudget { .. })), "a meter short of charge {k} refuses it");
        assert!(stopped.refused && !stopped.after, "stopped at charge {k}, never called again");
        assert_eq!(stopped.events, meter.events[..k], "everything before charge {k} done as unmetered, nothing after");
        assert!(stopped.peak <= left, "never held more than it allowed: {} of {left}", stopped.peak);
    }
    let (got, stopped) = metered(0);
    assert!(got.is_err() && stopped.events.is_empty(), "nothing allowed, nothing done");
}

/// `r` grown by `by` on every side.
fn grow(r: GridRect, by: i64) -> GridRect {
    GridRect::new(GridPoint::new(r.min().x - by, r.min().y - by), GridPoint::new(r.max().x + by, r.max().y + by))
}

/// `area` cut to `r`: a boolean with its box.
fn cut_to(area: &MultiPolygon, r: GridRect) -> MultiPolygon {
    if area.is_empty() {
        return area.clone();
    }
    let (lo, hi) = (r.min(), r.max());
    op(area, &poly(&[(lo.x, lo.y), (hi.x, lo.y), (hi.x, hi.y), (lo.x, hi.y)]), BoolOp::Intersection)
}

/// Every area a treatment draws and every line's spine, in order.
fn everything(t: &Treated) -> Vec<&Arc<MultiPolygon>> {
    t.areas().chain(t.hatching.iter().chain(&t.ripples).map(|l| &l.spine)).collect()
}

/// A rough coast 2000 map units long (a block with its Land-rough edge derived), with a cape
/// painted on its east end.
fn long_coast() -> MultiPolygon {
    let (limits, recipe) = (Limits::default(), land_rough());
    let base =
        stack_apply(&Outline::empty(), &rect(-1000 * Q, -40 * Q, 1000 * Q, 40 * Q), Mode::Add, id(1), &limits, &RegionBudget::default()).unwrap().outline;
    let mut r = ribbon(knots(&[(970 * Q, -20 * Q), (1020 * Q, 0), (1040 * Q, 30 * Q)], |_| 50_000), 1.0, Device::Pen);
    r.id = id(3);
    detail(&apply_ribbon(&base, &r, &recipe, Mu(0.0), None, &limits, &BodyBudget::of(&recipe.budget)).unwrap().outline).region_in(None)
}

/// `coast` with a stroke across it at its west end whose sides run 130 map units along an exact diagonal: they meet the
/// grid on lattice points, so its smoothed copy keeps each as one edge, longer than an edge's own reach.
fn straight_stroke(coast: &MultiPolygon) -> MultiPolygon {
    op(coast, &poly(&[(-900 * Q, -90 * Q), (-880 * Q, -90 * Q), (-750 * Q, 40 * Q), (-770 * Q, 40 * Q)]), BoolOp::Union)
}

/// Islands along a line 1500 map units long, some 4.5 map units apart (their offsets merge),
/// beside a block with notches narrower and wider than twice the first ripple's distance, and a
/// lake in an island in a lake.
fn archipelago() -> MultiPolygon {
    let islands = (0..30)
        .map(|i| disc(-750 * Q + i * 49 * Q + (i % 3) * 300, 60 * Q + (i % 4) * 7 * Q, 22.0 * Q as f64))
        .fold(MultiPolygon::empty(), |a, b| op(&a, &b, BoolOp::Union));
    let block = rect(-750 * Q, -60 * Q, 750 * Q, 0);
    let notches = (0..12)
        .map(|i| rect(-700 * Q + i * 120 * Q, -30 * Q, -700 * Q + i * 120 * Q + (2 + i % 5) * 1500, 1))
        .fold(MultiPolygon::empty(), |a, b| op(&a, &b, BoolOp::Union));
    let land = op(&op(&block, &notches, BoolOp::Difference), &rect(200 * Q, -55 * Q, 300 * Q, -5 * Q), BoolOp::Difference);
    let island_in_the_lake = op(&rect(230 * Q, -40 * Q, 270 * Q, -20 * Q), &rect(240 * Q, -35 * Q, 260 * Q, -25 * Q), BoolOp::Difference);
    op(&op(&land, &islands, BoolOp::Union), &island_in_the_lake, BoolOp::Union)
}

/// Seeded numbers for the windows.
struct Rng(u64);

impl Rng {
    fn range(&mut self, lo: i64, hi: i64) -> i64 {
        self.0 = self.0.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        lo + ((self.0 >> 33) % (hi - lo) as u64) as i64
    }
}

/// HP-02 at a tile: a window's treatment, worked out from the coast near it, is what the whole
/// coast draws there, the same bits (every area and spine cut to the window grown by the ink's
/// reach), for windows across cell borders (32 map units), over notches, merged islands and a
/// lake in an island in a lake, at seeded places along a rough coast and along a coast that
/// crosses the grid through its own vertices; and the window did not work from the whole coast.
#[test]
fn a_window_draws_what_the_whole_coast_draws_in_it() {
    let (limits, budget, t) = (Limits::default(), TreatmentBudget::default(), treatment());
    let at = |x: i64, y: i64, w: i64, h: i64| GridRect::new(GridPoint::new(x, y), GridPoint::new(x + w, y + h));
    let mut rng = Rng(11);
    let seeded: Vec<GridRect> =
        (0..8).map(|_| at(rng.range(-1100 * Q, 1000 * Q), rng.range(-90 * Q, 60 * Q), rng.range(Q, 300 * Q), rng.range(Q, 120 * Q))).collect();
    let cases = [
        (
            "a long rough coast",
            long_coast(),
            [
                vec![at(-900 * Q - 77, -60 * Q + 13, 60 * Q, 120 * Q), at(-1030 * Q, -50 * Q, 64 * Q, 100 * Q), at(950 * Q + 511, -30 * Q, 33 * Q, 80 * Q)],
                seeded,
            ]
            .concat(),
        ),
        (
            "a straight-sided stroke on a long rough coast",
            // With an island far off: a wider window is worth it only while it covers little of the land.
            op(&straight_stroke(&long_coast()), &disc(6_000 * Q, 0, 10.0 * Q as f64), BoolOp::Union),
            vec![at(-910 * Q, -100 * Q, 64 * Q, 64 * Q), at(-860 * Q + 13, -70 * Q, 90 * Q, 100 * Q), at(-980 * Q, -60 * Q, 80 * Q, 120 * Q)],
        ),
        (
            "islands, notches and a lake in an island in a lake",
            archipelago(),
            vec![
                at(-640 * Q + 3, 40 * Q - 5, 100 * Q, 60 * Q),
                at(-700 * Q, -40 * Q, 255 * Q, 45 * Q),
                at(190 * Q + 700, -60 * Q, 120 * Q, 60 * Q),
                at(-760 * Q, 30 * Q, 30 * Q, 30 * Q),
            ],
        ),
        (
            "a coast through the grid's lines",
            through_the_grid(0),
            vec![at(10 * Q + 5, 300 * Q, 100 * Q, 60 * Q), at(450 * Q + 77, 290 * Q, 200 * Q, 80 * Q), at(1100 * Q, 310 * Q, 120 * Q, 40 * Q)],
        ),
    ];
    for (name, land, windows) in cases {
        let whole = treated(&land, &t);
        let mut compared = 0;
        for w in windows {
            let local = treat_in(&land, w, &t, Lod::FULL, &limits, &budget, &mut Unmetered).unwrap();
            assert!(local.coast_vertices < whole.coast_vertices, "{name}, {w:?}: worked from the whole coast");
            let keep = grow(w, t.ink_reach());
            let (a, b) = (everything(&local), everything(&whole));
            assert_eq!(a.len(), b.len(), "{name}, {w:?}: another number of parts");
            for (k, (x, y)) in a.into_iter().zip(b).enumerate() {
                let (x, y) = (cut_to(x, keep), cut_to(y, keep));
                assert!(x == y, "{name}, {w:?}: part {k} differs in the window");
                compared += x.rings().map(|r| r.points().len()).sum::<usize>();
            }
        }
        assert!(compared > 5_000, "{name}: only {compared} vertices compared");
    }
}

/// A treatment worked out once for the whole coast and given to a window (`treated_in`, what a
/// host that keeps treatments hands a tile) is what `treat_in` works out for that window, area for
/// area and bit for bit: the whole coast uncut where the window holds it, cut to what the window
/// keeps elsewhere (across cells, notches, merged islands and a lake in an island in a lake; inside
/// a big island, where the shallows' rings go round the window far from it and every node of
/// their trees stands for its edges; a tile whose corner the coast passes; and a window off the
/// map, which keeps nothing). Land within the treatment's reach of the map's edge is not given
/// (`treat_in` works it out under other limits there).
#[test]
fn a_whole_treatment_given_to_a_window_is_what_the_window_works_out() {
    let (limits, budget, t) = (Limits::default(), TreatmentBudget::default(), treatment());
    let at = |x: i64, y: i64, w: i64, h: i64| GridRect::new(GridPoint::new(x, y), GridPoint::new(x + w, y + h));
    let parts = |t: &Treated| t.areas().chain(t.hatching.iter().chain(&t.ripples).map(|l| &l.spine)).map(|a| (**a).clone()).collect::<Vec<_>>();
    let max = limits.max_extent_quanta();
    let cases = [
        (
            "a long rough coast",
            long_coast(),
            vec![at(-900 * Q - 77, -60 * Q + 13, 60 * Q, 120 * Q), at(950 * Q + 511, -30 * Q, 33 * Q, 80 * Q), at(-2000 * Q, -500 * Q, 4000 * Q, 1000 * Q)],
        ),
        (
            "islands, notches and a lake in an island in a lake",
            archipelago(),
            vec![at(-640 * Q + 3, 40 * Q - 5, 100 * Q, 60 * Q), at(190 * Q + 700, -60 * Q, 120 * Q, 60 * Q)],
        ),
        (
            "a big island",
            disc(0, 0, 400.0 * Q as f64),
            vec![at(-20 * Q, -20 * Q, 40 * Q, 40 * Q), at(224 * Q, 224 * Q, 64 * Q, 64 * Q), at(max + Q, 0, 40 * Q, 40 * Q)],
        ),
    ];
    let mut inside = false;
    for (name, land, windows) in cases {
        let given = GivenTreatment::work_out(&land, &t, Lod::FULL, &limits, &budget, &mut Unmetered).unwrap();
        for w in windows {
            let worked = treat_in(&land, w, &t, Lod::FULL, &limits, &budget, &mut Unmetered).unwrap();
            let taken = treated_in(&given, w, &mut Unmetered).unwrap().expect("given away from the map's edge");
            assert!(parts(&taken) == parts(&worked), "{name}, {w:?}: the given treatment differs from the one worked out");
            assert_eq!(taken.thinned, worked.thinned, "{name}, {w:?}");
            let filled =
                |t: &Treated| t.shallows.iter().any(|b| b.area.polygons().iter().any(|p| p.holes().is_empty() && p.outer().bounds().contains(w.min())));
            inside |= filled(&taken);
        }
    }
    assert!(inside, "no window lies inside the shallows' area: the case tells nothing");
    let edge = rect(max - 40 * Q, 0, max - 10 * Q, 30 * Q);
    let given = GivenTreatment::work_out(&edge, &t, Lod::FULL, &limits, &budget, &mut Unmetered).unwrap();
    let w = at(max - 60 * Q, -10 * Q, 30 * Q, 30 * Q);
    assert!(treated_in(&given, w, &mut Unmetered).unwrap().is_none(), "land at the map's edge is worked out, not given");
}

/// A straight coast up a square's side keeps its ripples there, with its working memory counted as a drawn map counts it (512 MiB): the
/// long edge that stands for what lies outside the square, beside the chain of short ones up the coast, does not end the counting. In the
/// four squares of a square island's corners, with pens that wander so that such an edge lies in the chain's own width.
#[test]
fn a_straight_coast_keeps_its_ripples_in_every_square_with_its_memory_counted() {
    let (limits, budget) = (Limits::default(), TreatmentBudget::default());
    let (land, side) = (rect(-900 * Q, -900 * Q, 900 * Q, 900 * Q), 966_912);
    for seed in [146, 295, 349, 686] {
        let t = CoastTreatment::new(Mu(0.5), Some(three(pen())), None, None, Seed(seed)).unwrap();
        let given = GivenTreatment::work_out(&land, &t, Lod::FULL, &limits, &budget, &mut Unmetered).unwrap();
        for (x, y) in [(-1, -1), (-1, 0), (0, -1), (0, 0)] {
            let window = GridRect::new(GridPoint::new(x * side, y * side), GridPoint::new((x + 1) * side, (y + 1) * side));
            let taken = treated_in(&given, window, &mut Held::new(0, 512 << 20, u64::MAX, u64::MAX));
            let taken = taken.unwrap_or_else(|e| panic!("pen {seed}, square {x}, {y}: {e:?}")).unwrap();
            assert!(taken.ripples.iter().all(|r| !r.ink.is_empty()), "pen {seed}, square {x}, {y}");
        }
    }
}

/// HP-02 at a tile on a given coast: cutting a window's part from a whole treatment given ahead
/// costs what the window costs. The same window on the comb coast at 3k and 30k vertices (its
/// first teeth, where the window is, are the same; every ripple goes round the whole coast) is
/// given the same and charges a meter about the same, far below what cutting every area whole
/// would read (the larger coast's treated vertices).
#[test]
fn a_window_given_its_treatment_costs_what_the_window_costs_however_large_the_coast() {
    let (limits, budget) = (Limits::default(), TreatmentBudget::default());
    let t = CoastTreatment::new(Mu(0.5), Some(three(pen())), None, None, Seed(5)).unwrap();
    let window = GridRect::new(GridPoint::new(2_000 * Q + 17, 200 * Q), GridPoint::new(2_100 * Q + 17, 450 * Q));
    let taken = |land: &MultiPolygon| {
        let given = GivenTreatment::work_out(land, &t, Lod::FULL, &limits, &budget, &mut Unmetered).unwrap();
        let mut meter = Counted(0);
        let out = treated_in(&given, window, &mut meter).unwrap().unwrap();
        (out, meter.0, given.treated().vertices)
    };
    let (small, big) = (crate::cells::comb(3_000, 64), crate::cells::comb(30_000, 64));
    let ((a, work, _), (b, large, whole)) = (taken(&small), taken(&big));
    assert!(!a.ripples.iter().all(|r| r.ink.is_empty()), "nothing drawn in the window");
    let parts = |t: &Treated| t.areas().chain(t.ripples.iter().map(|l| &l.spine)).map(|a| (**a).clone()).collect::<Vec<_>>();
    assert!(parts(&a) == parts(&b), "the window draws the same on both coasts");
    assert!(parts(&a) == parts(&treat_in(&small, window, &t, Lod::FULL, &limits, &budget, &mut Unmetered).unwrap()), "what the window works out");
    assert!(large < work + work / 2, "the window's cost grew from {work} to {large} with the coast");
    assert!(large * 10 < whole, "a window costs {large}, cutting the whole coast's areas reads {whole}");
}

/// The edges of every area of `t`, part by part.
fn part_edges(t: &Treated) -> Vec<BTreeSet<(GridPoint, GridPoint)>> {
    t.areas().map(|a| a.rings().flat_map(Ring::edges).collect()).collect()
}

/// [`CoastTreatment::change_reach_over`] the two treatments' longest slanted edge: after an edit,
/// every edge of the treatment that changed lies within it of where the land changed (the
/// vertices one has and the other not: the teeth split a long edge along an axis, whose pieces
/// keep its line). A cell tipped over its budget that pays for a ripple 30 map units out in the
/// next row of cells (the nearest coast cell, the least first, is a cell west) changes it farther
/// than the treatment's reach; the hatching of the tipped cell above; a cape on a rough coast; the
/// far end of a coast that steps from cell to cell through its own vertices on the grid's lines
/// (each an anchor, so the piece at the other end stays); an island beside a straight slanted
/// coast, whose copy is one long edge (the island's ripples cut it and turn all of it, farther
/// than [`CoastTreatment::change_reach`], within the reach over its length); the same beside a
/// slanted coast whose copy's edges are short (inlets cut it in every cell) but whose first
/// ripple's spine is one long edge (the offset closes the inlets and the offsets either side line
/// up), which the treatment counts where it is made.
#[test]
fn an_edit_changes_the_treatment_only_within_its_change_reach() {
    let bays: Vec<(i64, i64)> = [(1632 * Q, 10 * Q), (1632 * Q, 200 * Q), (-10 * Q, 200 * Q), (-10 * Q, 10 * Q)]
        .into_iter()
        .chain((0..17).flat_map(|i| {
            let x = 96 * i * Q;
            [(x + 40 * Q, 10 * Q), (x + 48 * Q, 22 * Q), (x + 56 * Q, 10 * Q)]
        }))
        .collect();
    let ripples = far_ripple();
    let hatching = CoastTreatment::new(
        Mu(0.5),
        None,
        None,
        Some(Hatching::new(Mu(2.0), Mu(40.0), Mu(1.0), 0.5, Pen::new(Mu(0.25), 0.3, Mu(0.1), 0.0).unwrap()).unwrap()),
        Seed(5),
    )
    .unwrap();
    let plain = CoastTreatment::new(Mu(0.5), Some(three(pen())), None, None, Seed(5)).unwrap();
    let cases = [
        ("a tipped cell's ripples", teeth(&STRAIGHT, 390 * Q, None), ripples, 17, Some(ripples.reach())),
        ("a tipped cell's hatching", teeth(&bays, 772 * Q, Some((808 * Q, 10 * Q))), hatching, 8, None),
        ("a cape", (rough_coast(false), rough_coast(true)), treatment(), 32, None),
        ("a coast through the grid's lines", (through_the_grid(0), through_the_grid(1400)), plain, 32, None),
        ("an island by a straight slanted coast", (slanted(false), slanted(true)), plain, 32, Some(plain.change_reach())),
        ("an island by a slanted coast whose offsets line up", (notched(false), notched(true)), plain, 32, Some(plain.change_reach())),
    ];
    for (name, (before, after), t, floor, farther) in cases {
        let budget = TreatmentBudget { cell_floor: floor, ..TreatmentBudget::default() };
        let (was, is) =
            (treat(&before, &t, Lod::FULL, &Limits::default(), &budget).unwrap(), treat(&after, &t, Lod::FULL, &Limits::default(), &budget).unwrap());
        assert_ne!(was, is, "{name}: the edit changed nothing drawn");
        let land = |m: &MultiPolygon| -> BTreeSet<GridPoint> { m.rings().flat_map(|r| r.points().to_vec()).collect() };
        let (a, b) = (land(&before), land(&after));
        let edited = GridRect::bounding(a.symmetric_difference(&b).copied()).unwrap();
        let within = grow(edited, t.change_reach_over(was.long_edge.max(is.long_edge)));
        let reach = grow(edited, farther.unwrap_or(0));
        let mut beyond = 0;
        for (k, (x, y)) in part_edges(&was).into_iter().zip(part_edges(&is)).enumerate() {
            for &(p, q) in x.symmetric_difference(&y) {
                assert!(within.contains(p) && within.contains(q), "{name}: part {k} changed at {p:?}–{q:?}, past the change reach of {edited:?}");
                beyond += usize::from(!(reach.contains(p) && reach.contains(q)));
            }
        }
        assert!(farther.is_none() || beyond > 0, "{name}: nothing changed beyond {farther:?}, so the case tells nothing");
    }
}

/// Land whose level south coast steps 40 cells east through its own vertices on the grid's
/// vertical lines, its ends level and hashed anchors, the vertices between half a map unit (less
/// than the smoothing) either side of them and none hashed: only the grid's lines anchor them. Its
/// last vertex `moved` quanta up, so the copy between its ends is no longer one straight edge.
fn through_the_grid(moved: i64) -> MultiPolygon {
    let (g, c) = (32 * Q, 332_014);
    let off = |k: i64| match k {
        0 => 0,
        40 => moved,
        _ => 500 - (k % 2) * 1000,
    };
    let mut points: Vec<(i64, i64)> = (0..=40).map(|k| (k * g, c + off(k))).collect();
    points.extend([(40 * g, c + 6 * g + 7), (0, c + 6 * g + 7)]);
    poly(&points)
}

/// Land north of a coast 30 cells long along `y = x / 2`, a tooth 20 quanta high in each cell
/// (less than the smoothing), its edges crossing the grid on lattice points: its smoothed copy is
/// one edge 950 map units long. With `island`, an island 6 by 8 map units 4 map units off its east
/// end, placed where its ripples cut the coast's long one off its line.
fn slanted(island: bool) -> MultiPolygon {
    let g = 32 * Q;
    let mut points: Vec<(i64, i64)> =
        (0..30).flat_map(|m| [(g / 4, 0), (g / 2, 20), (3 * g / 4, 0)].map(|(f, up)| (m * g + f, (m * g + f) / 2 + up))).collect();
    points.extend([(30 * g, 15 * g + 100 * Q), (0, 15 * g + 100 * Q)]);
    let coast = poly(&points);
    if !island {
        return coast;
    }
    let i = island_by_the_slant();
    op(&coast, &rect(i.min().x, i.min().y, i.max().x, i.max().y), BoolOp::Union)
}

/// [`slanted`]'s coast with an inlet 2 quanta wide and 2 map units deep in every cell: its copy's
/// edges are no longer than a cell, but growing it closes the inlets and the offsets on either
/// side lie on one line, so its first ripple's spine is one edge 960 map units long. With
/// `island`, [`island_by_the_slant`] off its east end.
fn notched(island: bool) -> MultiPolygon {
    let g = 32 * Q;
    let mut points: Vec<(i64, i64)> = vec![(0, 0)];
    for m in 0..30 {
        let (a, x, b) = (m * g + g / 4, m * g + g / 2, m * g + 3 * g / 4);
        points.extend([(a, a / 2), (x, x / 2), (x, x / 2 + 2 * Q), (x + 2, x / 2 + 2 * Q), (x + 2, x / 2 + 1), (b, b / 2)]);
    }
    points.extend([(30 * g, 15 * g), (30 * g, 15 * g + 100 * Q), (0, 15 * g + 100 * Q)]);
    let coast = poly(&points);
    if !island {
        return coast;
    }
    let i = island_by_the_slant();
    op(&coast, &rect(i.min().x, i.min().y, i.max().x, i.max().y), BoolOp::Union)
}

/// [`slanted`]'s island: where its ripples cut the coast's long one off its line.
fn island_by_the_slant() -> GridRect {
    GridRect::new(GridPoint::new(932 * Q + 333, 454 * Q + 211), GridPoint::new(938 * Q + 333, 462 * Q + 211))
}

/// Land along `base` and the same with teeth a quantum high from `from` map units along its edge
/// at `y` = 10 map units (before the point `at`, or at its end), placed where none is a hashed
/// anchor, so the smoothed copy is the same: they change only a cell's budget.
fn teeth(base: &[(i64, i64)], from: i64, at: Option<(i64, i64)>) -> (MultiPolygon, MultiPolygon) {
    let copy = |l: &MultiPolygon| smoothed(l, 0.5 * Q as f64, &Limits::default(), &BooleanBudget::default(), u64::MAX).unwrap();
    let before = poly(base);
    (0..200)
        .map(|o| {
            let mut points = base.to_vec();
            let i = at.and_then(|p| points.iter().position(|&q| q == p)).unwrap_or(points.len());
            for k in (0..25).rev() {
                points.insert(i, (from + o * 7 + k * 800, 10 * Q + (k % 2)));
            }
            poly(&points)
        })
        .find(|after| copy(after) == copy(&before))
        .map(|after| (before, after))
        .unwrap()
}

/// A long straight coast at `y` = 10 map units, the land above it.
const STRAIGHT: [(i64, i64); 4] = [(800 * Q, 10 * Q), (800 * Q, 100 * Q), (0, 100 * Q), (0, 10 * Q)];

/// One ripple 30 map units out: in the next row of cells from `STRAIGHT`'s coast, each paid for
/// by the coast cell a cell west of it (the nearest, the least first).
fn far_ripple() -> CoastTreatment {
    CoastTreatment::new(Mu(0.5), Some(Ripples::new(1, Mu(30.0), Mu(3.0), 1.0, 0.0, pen()).unwrap()), None, None, Seed(5)).unwrap()
}

/// B.3a with a tipped plan: a set grows the area each edit is in by the treatment's change reach,
/// so a ripple a tipped cell pays for, past the treatment's reach from the edit, is reported in
/// the edit's area, not in one left over: one area for the water line's change, one for the
/// treatment's. Unchanged outside them, and the metered set is the unmetered one; a meter that
/// allows nothing refuses it.
#[test]
fn a_set_reports_a_tipped_plan_in_the_area_of_the_edit_that_tipped_it() {
    let (limits, t) = (Limits::default(), far_ripple());
    let budget = SetBudget { treatment: TreatmentBudget { cell_floor: 17, ..TreatmentBudget::default() }, ..SetBudget::default() };
    let flat = |land: &MultiPolygon| {
        let outline = stack_apply(&Outline::empty(), land, Mode::Add, id(1), &limits, &RegionBudget::default()).unwrap().outline;
        let styles: BTreeMap<Owner, EdgeStyle> = [(Owner::Entry(id(1)), EdgeStyle::smooth(Seed(1)))].into_iter().collect();
        derive(&outline, &styles, Lod::FULL, &limits, &EdgeBudget::default(), None).unwrap()
    };
    let (before, after) = teeth(&STRAIGHT, 390 * Q, None);
    let (first, second) = (flat(&before), flat(&after));
    // Where the stored outline changed: the teeth.
    let points = |m: &MultiPolygon| -> BTreeSet<GridPoint> { m.rings().flat_map(|r| r.points().to_vec()).collect() };
    let dirty = GridRect::bounding(points(&after).difference(&points(&before)).copied()).unwrap();
    let step = Revision { revision: 2, previous: &first, detailed: &second, dirty };
    let (styled, plain) = (style(t), SetStyle { line: style(t).line, coast: None });
    let set = ConsequenceSet::derive_styled(id(52), 1, &first, &styled, &limits, &budget).unwrap();
    let (next, change) = set.next_styled(&step, &[dirty], &styled, &limits, &budget).unwrap();
    let SetChanges::Within(areas) = change else { panic!("{change:?}") };
    let line = ConsequenceSet::derive_styled(id(52), 1, &first, &plain, &limits, &budget).unwrap();
    let lines = match line.next_styled(&step, &[dirty], &plain, &limits, &budget).unwrap().1 {
        SetChanges::Within(a) => a.len(),
        _ => 0,
    };
    assert_eq!(areas.len(), lines + 1, "the treatment's change is not one area with the edit's: {areas:?}");
    assert_eq!(outside(&set, &areas), outside(&next, &areas), "the set changed outside what it reported");
    // What changed reaches past the treatment's reach from the edit.
    let (was, is) = (part_edges(&set.coast.as_ref().unwrap().treated), part_edges(&next.coast.as_ref().unwrap().treated));
    let reach = grow(dirty, t.reach());
    let past =
        was.iter().zip(&is).flat_map(|(x, y)| x.symmetric_difference(y).copied().collect::<Vec<_>>()).any(|(p, q)| !reach.contains(p) || !reach.contains(q));
    assert!(past, "nothing changed past the treatment's reach: the case tells nothing");
    let mut meter = Counted(0);
    let (metered, _) = set.next_styled_metered(&step, &[dirty], &styled, &limits, &budget, &mut meter).unwrap();
    assert_eq!(metered, next, "the meter changes nothing drawn");
    assert!(meter.0 >= next.coast.as_ref().unwrap().treated.vertices, "{} paid for {} vertices", meter.0, next.coast.as_ref().unwrap().treated.vertices);
    assert!(set.next_styled_metered(&step, &[dirty], &styled, &limits, &budget, &mut Allowance::new(0)).is_err(), "a meter allowing nothing refuses it");
}

/// HP-02 at a tile on a large coast: on the comb coast at 15k and 250k vertices (its first teeth,
/// where the window is, are the same) the window draws the same, and what it charges a meter grows
/// only by reading the coast (at most four reads a vertex: the rings' bounds, the edges near the
/// window, the two passes of a cut over the ring that meets it), far below what the whole 15k
/// coast costs.
#[test]
fn a_window_works_from_the_coast_near_it_however_large_the_coast() {
    let (limits, budget) = (Limits::default(), TreatmentBudget::default());
    let t = CoastTreatment::new(Mu(0.5), Some(three(pen())), None, None, Seed(5)).unwrap();
    let window = GridRect::new(GridPoint::new(2_000 * Q + 17, 200 * Q), GridPoint::new(2_100 * Q + 17, 450 * Q));
    let worked = |land: &MultiPolygon| {
        let mut meter = Counted(0);
        let out = treat_in(land, window, &t, Lod::FULL, &limits, &budget, &mut meter).unwrap();
        (out, meter.0)
    };
    let (small, big) = (crate::cells::comb(15_000, 64), crate::cells::comb(250_000, 64));
    let ((a, work), (b, large)) = (worked(&small), worked(&big));
    assert!(!a.ripples.iter().all(|r| r.ink.is_empty()), "nothing drawn in the window");
    assert_eq!(a, b, "the window draws the same on both coasts");
    let vertices = |m: &MultiPolygon| m.rings().map(|r| r.points().len() as u64).sum::<u64>();
    let reads = 4 * (vertices(&big) - vertices(&small));
    assert!(work < large && large - work <= reads, "the window's work grew from {work} to {large}, more than reading the coast ({reads})");
    let mut meter = Counted(0);
    treat_metered(&small, &t, Lod::FULL, &limits, &budget, &mut meter).unwrap();
    assert!(work * 10 < meter.0, "a window costs {work}, the whole 15k coast {}", meter.0);
}

/// A meter that allows everything and counts what it holds.
struct Counted(u64);

impl Meter for Counted {
    fn spend(&mut self, steps: u64) -> bool {
        self.0 += steps;
        true
    }

    fn refund(&mut self, steps: u64) {
        self.0 -= steps;
    }
}

/// A coast within the treatment's reach of the map's edge: the whole coast is refused (its lines
/// would leave the map), a window there draws it, cut where it would leave the map: its west
/// coast's ripples, ripples in the open water beside it that run on to the map's edge (no shore
/// made up short of it), and nothing past the map's edge.
#[test]
fn a_coast_at_the_map_s_edge_is_cut_there_instead_of_refused() {
    let (limits, budget) = (Limits::default(), TreatmentBudget::default());
    let t = CoastTreatment::new(Mu(0.5), Some(three(pen())), None, None, Seed(5)).unwrap();
    let max = limits.max_extent_quanta();
    let land = rect(max - 100 * Q, 0, max, 40 * Q);
    assert!(treat(&land, &t, Lod::FULL, &limits, &budget).is_err(), "the whole coast is refused");
    let window = GridRect::new(GridPoint::new(max - 150 * Q, -20 * Q), GridPoint::new(max, 60 * Q));
    let out = treat_in(&land, window, &t, Lod::FULL, &limits, &budget, &mut Unmetered).unwrap();
    let ink: Vec<GridPoint> = out.ripples.iter().flat_map(|r| r.ink.rings().flat_map(|r| r.points().to_vec())).collect();
    assert!(ink.iter().any(|p| p.x < max - 100 * Q), "no ripple off its west coast");
    let first: Vec<GridPoint> = out.ripples.first().map(|r| r.ink.rings().flat_map(|r| r.points().to_vec()).collect()).unwrap_or_default();
    assert!(first.iter().any(|p| p.x > max - 2 * Q && p.y < 0), "the first ripple does not run on to the map's edge south of the land");
    assert!(ink.iter().all(|p| p.x <= max), "ink past the map's edge");
}

/// A styled set stepped from `before` to `after` (flat edges): the areas it reports, how many the
/// water line alone reports, and the sets before and after.
fn set_step(before: &MultiPolygon, after: &MultiPolygon, t: CoastTreatment) -> (Vec<GridRect>, usize, ConsequenceSet, ConsequenceSet) {
    let (limits, budget) = (Limits::default(), SetBudget::default());
    let flat = |land: &MultiPolygon| {
        let outline = stack_apply(&Outline::empty(), land, Mode::Add, id(1), &limits, &RegionBudget::default()).unwrap().outline;
        let styles: BTreeMap<Owner, EdgeStyle> = [(Owner::Entry(id(1)), EdgeStyle::smooth(Seed(1)))].into_iter().collect();
        derive(&outline, &styles, Lod::FULL, &limits, &EdgeBudget::default(), None).unwrap()
    };
    let (first, second) = (flat(before), flat(after));
    let points = |m: &MultiPolygon| -> BTreeSet<GridPoint> { m.rings().flat_map(|r| r.points().to_vec()).collect() };
    let dirty = GridRect::bounding(points(after).symmetric_difference(&points(before)).copied()).unwrap();
    let step = Revision { revision: 2, previous: &first, detailed: &second, dirty };
    let (styled, plain) = (style(t), SetStyle { line: style(t).line, coast: None });
    let set = ConsequenceSet::derive_styled(id(52), 1, &first, &styled, &limits, &budget).unwrap();
    let (next, change) = set.next_styled(&step, &[dirty], &styled, &limits, &budget).unwrap();
    let SetChanges::Within(areas) = change else { panic!("{change:?}") };
    let line = ConsequenceSet::derive_styled(id(52), 1, &first, &plain, &limits, &budget).unwrap();
    let lines = match line.next_styled(&step, &[dirty], &plain, &limits, &budget).unwrap().1 {
        SetChanges::Within(a) => a.len(),
        _ => 0,
    };
    assert_eq!(outside(&set, &areas), outside(&next, &areas), "the set changed outside what it reported");
    (areas, lines, set, next)
}

/// A set grows an edit's area by the reach over its treatments' longest slanted edge: an island
/// beside a straight slanted coast (its copy one long edge, which the island's ripples cut and
/// turn along all its length) is reported in one area with the edit, none left over.
#[test]
fn a_set_reports_a_change_carried_along_a_long_slanted_edge_with_the_edit() {
    let t = CoastTreatment::new(Mu(0.5), Some(three(pen())), None, None, Seed(5)).unwrap();
    let (areas, lines, set, next) = set_step(&slanted(false), &slanted(true), t);
    assert_eq!(areas.len(), lines + 1, "the treatment's change is not one area with the edit's: {areas:?}");
    let reach = grow(island_by_the_slant(), t.change_reach());
    let (was, is) = (part_edges(&set.coast.as_ref().unwrap().treated), part_edges(&next.coast.as_ref().unwrap().treated));
    let past =
        was.iter().zip(&is).flat_map(|(x, y)| x.symmetric_difference(y).copied().collect::<Vec<_>>()).any(|(p, q)| !reach.contains(p) || !reach.contains(q));
    assert!(past, "nothing changed past the change reach of a short-edged copy: the case tells nothing");
}

/// A set reports an edge along an axis cut short on its own line only where its end moved: a cape
/// at the east end of a straight coast 800 map units long shortens the shallow band's edge, and
/// what is reported stays near the cape, none of it at the coast's far end.
#[test]
fn a_set_reports_an_edge_cut_short_on_its_line_only_where_its_end_moved() {
    let t = CoastTreatment::new(Mu(0.5), None, Some(Shallows::new(Mu(10.0), 1, 0.5).unwrap()), None, Seed(5)).unwrap();
    let before = poly(&STRAIGHT);
    let after = op(&before, &rect(792 * Q, 4 * Q, 799 * Q, 10 * Q), BoolOp::Union);
    let (areas, lines, set, next) = set_step(&before, &after, t);
    assert_ne!(set.coast, next.coast, "the cape changed nothing drawn");
    // The water line's areas first, then the treatment's.
    let coast = areas.get(lines..).unwrap_or_default();
    assert!(!coast.is_empty() && coast.iter().all(|a| a.min().x > 400 * Q), "the treatment's change reported at the far end: {areas:?}");
}

/// A window that meets the map only along its edge (grown by the ink's reach) has nothing to keep:
/// no treatment, not a refusal.
#[test]
fn a_window_touching_the_map_only_along_its_edge_draws_nothing() {
    let (limits, budget) = (Limits::default(), TreatmentBudget::default());
    let t = CoastTreatment::new(Mu(0.5), Some(three(pen())), None, None, Seed(5)).unwrap();
    let (max, ink) = (limits.max_extent_quanta(), t.ink_reach());
    let land = rect(max - 2000 * Q, 0, max - 20 * Q, 40 * Q);
    for window in [
        GridRect::new(GridPoint::new(max + ink, 0), GridPoint::new(max + ink + 10 * Q, 40 * Q)),
        GridRect::new(GridPoint::new(max + ink, max + ink), GridPoint::new(max + ink + 10 * Q, max + ink + 10 * Q)),
    ] {
        let out = treat_in(&land, window, &t, Lod::FULL, &limits, &budget, &mut Unmetered);
        assert_eq!(out, Ok(Treated::default()), "{window:?}");
    }
}

/// A long slanted edge, in the copy or made later, sends a window back to the whole land; what it
/// gives is still cut to the window grown by the ink's reach, and is what the whole coast draws
/// there: a continent with a slanted corner (a long edge in its copy), and [`notched`]'s coast,
/// whose copy's edges are short but whose first ripple's spine is one long edge.
#[test]
fn a_window_worked_out_from_the_whole_land_still_keeps_only_the_window() {
    let (limits, budget) = (Limits::default(), TreatmentBudget::default());
    let t = CoastTreatment::new(Mu(0.5), Some(three(pen())), None, None, Seed(5)).unwrap();
    let at = |x: i64, y: i64, side: i64| GridRect::new(GridPoint::new(x, y), GridPoint::new(x + side, y + side));
    let cases = [
        // A continent 3000 map units wide, its south-west corner cut by a slanted edge 100 long.
        (poly(&[(100 * Q, 0), (3000 * Q, 0), (3000 * Q, 3000 * Q), (0, 3000 * Q), (0, 100 * Q)]), at(40 * Q, 40 * Q, 32 * Q)),
        (notched(false), at(470 * Q + 13, 220 * Q, 40 * Q)),
    ];
    for (n, (land, window)) in cases.into_iter().enumerate() {
        let local = treat_in(&land, window, &t, Lod::FULL, &limits, &budget, &mut Unmetered).unwrap();
        let whole = treated(&land, &t);
        assert!(whole.long_edge > 32 * Q, "case {n}: no long slanted edge: the case tells nothing");
        assert_eq!(local.coast_vertices, whole.coast_vertices, "case {n}: not worked out from the whole land");
        let keep = grow(window, t.ink_reach());
        let mut drawn = 0;
        for (k, (x, y)) in everything(&local).into_iter().zip(everything(&whole)).enumerate() {
            assert!(
                x.bounds().is_none_or(|b| keep.contains(b.min()) && keep.contains(b.max())),
                "case {n}: part {k} reaches past the window: {:?}",
                x.bounds()
            );
            assert!(**x == cut_to(y, keep), "case {n}: part {k} is not the whole coast's in the window");
            drawn += usize::from(!x.is_empty());
        }
        assert!(drawn > 0, "case {n}: nothing drawn in the window");
    }
}

/// D189 (N129): under World Parchment's coast treatment and the default budget, ordinary coasts
/// (a 32 mu diagonal, a sharp convex cape paying for off-coast sea cells, a rough coast with a
/// cape, a star) draw at full detail (`coarsened == 0`), while a very dense comb of narrow
/// peninsulas packed inside one cell is still coarsened (`coarsened > 0`) and an even denser one
/// is refused past `MAX_COARSENING`.
#[test]
fn ordinary_coasts_draw_at_full_detail_and_dense_coasts_still_coarsen() {
    let wp = CoastTreatment::new(Mu(0.5), Some(three(pen())), None, None, Seed(7)).unwrap();
    let diagonal = poly(&[(0, 0), (128 * Q, 128 * Q), (128 * Q, 200 * Q), (0, 72 * Q)]);
    let cape = poly(&[(0, 0), (80 * Q, 16 * Q), (0, 32 * Q)]);
    for (name, land) in [("32 mu diagonal", diagonal), ("convex cape", cape), ("rough coast", rough_coast(true)), ("star", star())] {
        let out = treated(&land, &wp);
        assert_eq!(out.coarsened, 0, "{name} was coarsened ({}) under World Parchment", out.coarsened);
    }

    // Parallel thin peninsulas at 7 mu pitch (6.5 mu bays, wide enough for the 3 mu first ripple
    // to enter every bay): packs ~240 mu of ripple into one 32 mu cell -> coarsened honestly.
    let comb = |pitch_q: i64, tooth_q: i64, depth_q: i64, count: i64| {
        let mut pts = vec![(0, -20 * Q), (pitch_q * count + 10 * Q, -20 * Q), (pitch_q * count + 10 * Q, 0)];
        for i in (0..count).rev() {
            let x = i * pitch_q + 2 * Q;
            pts.extend([(x + tooth_q, 0), (x + tooth_q, depth_q), (x, depth_q), (x, 0)]);
        }
        pts.push((0, 0));
        poly(&pts)
    };
    let dense = treated(&comb(7 * Q, Q / 2, 28 * Q, 6), &wp);
    assert!(dense.coarsened > 0, "dense comb coast should still coarsen under the new allowance");

    // Tighter comb with a closer first ripple: exceeds MAX_COARSENING and is refused.
    let tight = CoastTreatment::new(
        Mu(0.0),
        Some(Ripples::new(1, Mu(0.5), Mu(1.0), 1.0, 0.0, Pen::new(Mu(0.1), 0.0, Mu(0.0), 0.0).unwrap()).unwrap()),
        None,
        None,
        Seed(7),
    )
    .unwrap();
    let extreme = comb(14 * Q / 10, Q / 5, 30 * Q, 22);
    assert!(
        matches!(treat(&extreme, &tight, Lod::FULL, &Limits::default(), &TreatmentBudget::default()), Err(BrushError::OverVertexBudget { .. })),
        "extreme comb coast should still be refused past MAX_COARSENING"
    );
}

/// #510's review: a dense coast with open sea all round is held to its own cell's allowance. A
/// comb of four thin teeth, all inside one grid cell, packs more of World Parchment's first ripple
/// into the cell than its allowance; its ripples also run into the empty sea cells around it, and
/// what those cells' shares do not use is not lent to the comb, so it is drawn coarser.
#[test]
fn a_dense_coast_with_open_sea_round_it_still_coarsens() {
    let wp = CoastTreatment::new(Mu(0.5), Some(three(pen())), None, None, Seed(7)).unwrap();
    // Teeth half a map unit wide and 7 apart (bays the first ripple enters) on a base, in the
    // cell [0, 32 mu)².
    let (x0, y0, base, top, pitch, tooth) = (2 * Q, 2 * Q, 5 * Q, 30 * Q, 7 * Q, Q / 2);
    let right = x0 + 3 * pitch + tooth;
    let mut pts = vec![(x0, y0), (right, y0), (right, base)];
    for i in (1..4).rev() {
        let x = x0 + i * pitch;
        pts.extend([(x + tooth, base), (x + tooth, top), (x, top), (x, base)]);
    }
    pts.extend([(x0 + tooth, base), (x0 + tooth, top), (x0, top)]);
    let land = poly(&pts);
    let cell = rect(0, 0, 32 * Q, 32 * Q);
    let out = treated(&land, &wp);
    assert!(out.ripples.iter().any(|r| r.ink.rings().flat_map(|x| x.points()).any(|p| !inside(&cell, *p))), "no ripple reaches the sea cells round the comb");
    assert!(out.coarsened > 0, "a comb dense in one cell borrowed the open sea's allowance");
}

/// A meter that keeps a run's byte account, already holding something, and says no past an
/// allowance of steps or, as a cancelled run's meter does, to every charge after a number of them.
struct Held {
    account: fantasymapcraft_geom::Account,
    allowance: u64,
    paid: u64,
    peak: u64,
    calls: u64,
    cancel_after: u64,
    at_once: usize,
    /// What is reserved is not charged, only what is made, as working side by side asks (`Meter::at_once`).
    charges_made: bool,
}

impl Held {
    fn new(entry: u64, cap: u64, allowance: u64, cancel_after: u64) -> Self {
        let mut account = fantasymapcraft_geom::Account::new(cap);
        account.charge(entry).unwrap();
        Held { account, allowance, paid: 0, peak: 0, calls: 0, cancel_after, at_once: 1, charges_made: false }
    }
}

impl Meter for Held {
    fn spend(&mut self, steps: u64) -> bool {
        self.calls += 1;
        if self.calls > self.cancel_after || self.paid.saturating_add(steps) > self.allowance {
            return false;
        }
        self.paid += steps;
        self.peak = self.peak.max(self.paid);
        true
    }

    fn refund(&mut self, steps: u64) {
        self.paid -= steps.min(self.paid);
    }

    fn account(&mut self) -> Option<&mut fantasymapcraft_geom::Account> {
        Some(&mut self.account)
    }

    fn reserve(&mut self, steps: u64) -> bool {
        self.spend(if self.charges_made { 0 } else { steps })
    }

    fn settle(&mut self, reserved: u64, made: u64) -> bool {
        if self.charges_made {
            return self.spend(made);
        }
        self.refund(reserved.saturating_sub(made));
        self.spend(made.saturating_sub(reserved))
    }

    fn at_once(&self) -> usize {
        self.at_once
    }
}

/// The ripples worked out side by side are those worked out one after another, and cost and keep the same: with all the room
/// there is, and with no more steps or bytes than one after another needs, where they can't all run at once. With fewer they
/// are refused as those are, the same steps paid.
#[test]
fn ripples_side_by_side_are_the_ones_worked_out_one_after_another() {
    let (limits, budget, t, land) = (Limits::default(), TreatmentBudget::default(), treatment(), rough_coast(true));
    let run = |mut meter: Held| {
        let treated = treat_metered(&land, &t, Lod::FULL, &limits, &budget, &mut meter).unwrap();
        (treated, meter)
    };
    let (alone, one) = run(Held::new(0, u64::MAX, u64::MAX, u64::MAX));
    let (bytes, steps) = (one.account.peak(), one.paid);
    assert_eq!(alone.ripples.len(), 3);
    for (cap, allowance) in [(u64::MAX, u64::MAX), (bytes, u64::MAX), (u64::MAX, steps), (bytes, steps)] {
        let mut meter = Held::new(0, cap, allowance, u64::MAX);
        (meter.at_once, meter.charges_made) = (3, true);
        let (beside, three) = run(meter);
        assert_eq!(beside, alone, "within {cap} bytes and {allowance} steps");
        assert_eq!((three.paid, three.account.held()), (one.paid, one.account.held()), "within {cap} bytes and {allowance} steps");
    }
    for (cap, allowance) in [(bytes - 1, u64::MAX), (u64::MAX, steps - 1), (u64::MAX, steps / 2)] {
        let refused = |at_once| {
            // What is reserved is charged on neither.
            let mut meter = Held { charges_made: true, at_once, ..Held::new(0, cap, allowance, u64::MAX) };
            let out = treat_metered(&land, &t, Lod::FULL, &limits, &budget, &mut meter);
            (out.unwrap_err(), meter.paid, meter.account.held())
        };
        assert_eq!(refused(3), refused(1), "within {cap} bytes and {allowance} steps");
    }
}

/// #673 (Codex's review of #684): every public operation counted in a run's byte account gives
/// back all it charged when it is refused, whatever refuses it: the account past its cap, the
/// meter past its steps, or a cancellation (the meter saying no from some charge on). An account
/// that held something on entry holds exactly that after, at points through each operation, the
/// last charge included (a given treatment's last step comes after its treatment is made).
#[test]
fn a_refused_operation_leaves_a_held_account_as_it_found_it() {
    let (limits, budget, t) = (Limits::default(), TreatmentBudget::default(), treatment());
    let land = disc(0, 0, 400.0 * Q as f64);
    let window = GridRect::new(GridPoint::new(224 * Q, 224 * Q), GridPoint::new(288 * Q, 288 * Q));
    let given = GivenTreatment::work_out(&land, &t, Lod::FULL, &limits, &budget, &mut Unmetered).unwrap();
    let smoothed =
        |m: &mut dyn Meter| fantasymapcraft_region::treatment::smooth::smoothed_metered(&land, 512.0, &limits, &BooleanBudget::default(), u64::MAX, m);
    // An island the edit does not touch, so its ink is copied beside what is made again.
    let coast = op(&long_coast(), &disc(700 * Q, 700 * Q, 60.0 * Q as f64), BoolOp::Union);
    let kept = GivenTreatment::work_out(&coast, &t, Lod::FULL, &limits, &budget, &mut Unmetered).unwrap();
    let edited = op(&coast, &disc(0, -40 * Q, 20.0 * Q as f64), BoolOp::Union);
    let where_ = changed(&coast, &edited);
    let joins = |m: &mut dyn Meter| {
        let out = treat_again(&kept, &edited, where_, 1.0, m)?;
        assert!(matches!(out, Again::Joined(_)), "worked out whole: {out:?}");
        Ok(())
    };
    type Run<'a> = Box<dyn Fn(&mut dyn Meter) -> Result<(), BrushError> + 'a>;
    let runs: [(&str, Run<'_>); 6] = [
        ("treat_again", Box::new(joins)),
        ("treat_metered", Box::new(|m| treat_metered(&land, &t, Lod::FULL, &limits, &budget, m).map(drop))),
        ("treat_in", Box::new(|m| treat_in(&land, window, &t, Lod::FULL, &limits, &budget, m).map(drop))),
        ("treated_in", Box::new(|m| treated_in(&given, window, m).map(drop))),
        ("work_out", Box::new(|m| GivenTreatment::work_out(&land, &t, Lod::FULL, &limits, &budget, m).map(drop))),
        ("smoothed_metered", Box::new(|m| smoothed(m).map(drop))),
    ];
    let entry = 12_345;
    for ((name, run), at_once) in runs.iter().flat_map(|run| [(run, 1), (run, 3)]) {
        let free = |at_once| {
            let mut free = Held::new(entry, u64::MAX, u64::MAX, u64::MAX);
            (free.at_once, free.charges_made) = (at_once, at_once > 1);
            run(&mut free).unwrap();
            free
        };
        // One after another is what the fewest bytes do: with no room side by side, that is what is done.
        let (steps, calls, bytes) = (free(at_once).peak, free(at_once).calls, free(1).account.peak() - entry);
        assert!(steps > 0 && calls > 1 && bytes > 0, "{name}: nothing charged, the case tells nothing");
        let at = |n: u64| [n / 4, n / 2, 3 * n / 4, n - 1];
        let refused = at(steps)
            .map(|s| ("steps", Held::new(entry, u64::MAX, s, u64::MAX)))
            .into_iter()
            .chain(at(calls).map(|c| ("a cancellation", Held::new(entry, u64::MAX, u64::MAX, c))))
            .chain(at(bytes).map(|b| ("bytes", Held::new(entry, entry + b, u64::MAX, u64::MAX))));
        for (why, mut meter) in refused {
            (meter.at_once, meter.charges_made) = (at_once, at_once > 1);
            assert!(run(&mut meter).is_err(), "{name}: not refused by {why}");
            assert_eq!(meter.account.held(), entry, "{name}: refused by {why}, the account does not hold what it held on entry");
        }
    }
}

/// The box of every land edge one of `before` and `after` has and the other not.
fn changed(before: &MultiPolygon, after: &MultiPolygon) -> GridRect {
    let edges = |m: &MultiPolygon| -> BTreeSet<(GridPoint, GridPoint)> { m.rings().flat_map(Ring::edges).collect() };
    let (a, b) = (edges(before), edges(after));
    GridRect::bounding(a.symmetric_difference(&b).flat_map(|&(p, q)| [p, q])).unwrap()
}

/// `treat_again` from `given` (the land before's) to `after`: the joined treatment checked against
/// the whole one worked out afresh, every area and spine the same area (their exclusive or
/// empty, exact booleans) and as many vertices (no seam points gathered); `None` for a fallback,
/// with why.
fn again(name: &str, given: &GivenTreatment, before: &MultiPolygon, after: &MultiPolygon) -> (GivenTreatment, Option<Whole>) {
    let (limits, budget) = (Limits::default(), TreatmentBudget::default());
    let whole = GivenTreatment::work_out(after, given.treatment(), Lod::FULL, &limits, &budget, &mut Unmetered).unwrap();
    // Any window short of the land: these coasts are too small for `WORTH`, the join's equality
    // does not depend on it.
    match treat_again(given, after, changed(before, after), 1.0, &mut Unmetered).unwrap() {
        Again::WorkItOut(why) => (whole, Some(why)),
        Again::Joined(joined) => {
            let (a, b) = (everything(joined.treated()), everything(whole.treated()));
            assert_eq!(a.len(), b.len(), "{name}: another number of parts");
            for (k, (x, y)) in a.into_iter().zip(b).enumerate() {
                assert!(x == y, "{name}: part {k} is not the whole treatment's, ring for ring and point for point");
            }
            assert_eq!(joined.treated().thinned, whole.treated().thinned, "{name}");
            (*joined, None)
        }
    }
}

/// #513: a kept treatment worked out again near an edit is the whole treatment of the land after
/// it (every area and spine), for land added on a rough coast, a bay cut, a lake opened and closed
/// again, two islands joined, an island removed, edits near a straight slanted coast (one long
/// edge) and a slanted coast whose ripple's spine is one long edge, at seeded places; and the edit
/// did work out locally.
#[test]
fn a_treatment_worked_out_again_near_an_edit_is_the_whole_one() {
    let (limits, budget, t) = (Limits::default(), TreatmentBudget::default(), treatment());
    let plain = CoastTreatment::new(Mu(0.5), Some(three(pen())), None, None, Seed(5)).unwrap();
    let mut rng = Rng(513);
    let coast = long_coast();
    let mut edits: Vec<(String, MultiPolygon, MultiPolygon, CoastTreatment)> = Vec::new();
    for i in 0..3 {
        let (x, y) = (rng.range(-900 * Q, 900 * Q), rng.range(-45 * Q, -35 * Q));
        let blob = disc(x, y, rng.range(8 * Q, 30 * Q) as f64);
        edits.push((format!("land added {i}"), coast.clone(), op(&coast, &blob, BoolOp::Union), t));
        let (x, y) = (rng.range(-900 * Q, 900 * Q), rng.range(35 * Q, 45 * Q));
        edits.push((format!("a bay cut {i}"), coast.clone(), op(&coast, &disc(x, y, 15.0 * Q as f64), BoolOp::Difference), t));
    }
    // A round mainland with islands off it (no long edge along an axis, whose offsets would pass
    // through every window: those are worked out whole), and one far off, so the land the window
    // cuts is not all of it (else the whole coast is worked out).
    let isles = [(330, 40), (330, -40), (-340, 0), (0, 340), (2500, 0)]
        .into_iter()
        .fold(disc(0, 0, 300.0 * Q as f64), |land, (x, y)| op(&land, &disc(x * Q, y * Q, 15.0 * Q as f64), BoolOp::Union));
    let lake = op(&isles, &disc(100 * Q, 100 * Q, 20.0 * Q as f64), BoolOp::Difference);
    edits.push(("a lake opened".into(), isles.clone(), lake.clone(), t));
    edits.push(("a lake closed".into(), lake, isles.clone(), t));
    // The 1 mu hatching coarsens in the strait between the islands, which is worked out whole.
    let wet = CoastTreatment::new(Mu(0.5), Some(three(pen())), t.shallows().copied(), None, Seed(5)).unwrap();
    let bridge = rect(326 * Q, -30 * Q, 334 * Q, 30 * Q);
    edits.push(("two islands joined".into(), isles.clone(), op(&isles, &bridge, BoolOp::Union), wet));
    let gone = rect(-360 * Q, -20 * Q, -320 * Q, 20 * Q);
    edits.push(("an island removed".into(), isles.clone(), op(&isles, &gone, BoolOp::Difference), wet));
    // Their long edges widen the window past the coast: an island far off keeps the land it cuts
    // short of all of it.
    let far = |land: MultiPolygon| op(&land, &disc(20_000 * Q, 0, 10.0 * Q as f64), BoolOp::Union);
    edits.push(("a straight-sided stroke".into(), far(coast.clone()), far(straight_stroke(&coast)), plain));
    edits.push(("an island by a straight slanted coast".into(), far(slanted(false)), far(slanted(true)), plain));
    edits.push(("an island by a slanted coast whose offsets line up".into(), far(notched(false)), far(notched(true)), plain));
    let mut joined = 0;
    for (name, before, after, t) in &edits {
        let given = GivenTreatment::work_out(before, t, Lod::FULL, &limits, &budget, &mut Unmetered).unwrap();
        let (_, why) = again(name, &given, before, after);
        joined += usize::from(why.is_none());
        assert!(why.is_none(), "{name}: worked out whole ({why:?})");
    }
    assert!(joined >= edits.len() - 2, "only {joined} of {} edits joined", edits.len());
}

/// After a stroke whose side is one long slanted edge the treatment is worked out again from the coast near it, never from
/// the whole land inside the window: for less than the whole costs.
#[test]
fn a_straight_stroke_is_worked_out_again_for_less_than_the_whole_coast() {
    let (limits, budget) = (Limits::default(), TreatmentBudget::default());
    let t = CoastTreatment::new(Mu(0.5), Some(three(pen())), None, None, Seed(5)).unwrap();
    // Eight long coasts one below another, the stroke on the first.
    let coasts = [0, 1, 2, 3, 4, 5, 6, 7].map(|k| long_coast().moved(GridPoint::new(0, k * 3_000 * Q), &limits).unwrap());
    let land = |first: &MultiPolygon| coasts.iter().skip(1).fold(first.clone(), |all, c| op(&all, c, BoolOp::Union));
    let (before, after) = (land(&coasts[0]), land(&straight_stroke(&coasts[0])));
    let given = GivenTreatment::work_out(&before, &t, Lod::FULL, &limits, &budget, &mut Unmetered).unwrap();
    let (mut again, mut whole) = (Counted(0), Counted(0));
    let out = treat_again(&given, &after, changed(&before, &after), 1.0, &mut again).unwrap();
    assert!(matches!(out, Again::Joined(_)), "{out:?}");
    GivenTreatment::work_out(&after, &t, Lod::FULL, &limits, &budget, &mut whole).unwrap();
    assert!(again.0 < whole.0, "near the stroke {}, the whole coast {}", again.0, whole.0);
}

/// #513: twenty edits in a row, each joined to the treatment the one before gave, stay the whole
/// treatment and gather no seam points.
#[test]
fn twenty_treatments_worked_out_again_in_a_row_stay_the_whole_one() {
    let (limits, budget, t) = (Limits::default(), TreatmentBudget::default(), treatment());
    let mut land = long_coast();
    let mut given = GivenTreatment::work_out(&land, &t, Lod::FULL, &limits, &budget, &mut Unmetered).unwrap();
    let mut rng = Rng(20);
    let mut joined = 0;
    for i in 0..20 {
        let (x, y) = (rng.range(-900 * Q, 900 * Q), rng.range(35 * Q, 45 * Q) * if i % 3 == 0 { -1 } else { 1 });
        let blob = disc(x, y, rng.range(5 * Q, 20 * Q) as f64);
        let after = op(&land, &blob, if i % 2 == 0 { BoolOp::Union } else { BoolOp::Difference });
        if after == land {
            continue;
        }
        let (next, why) = again(&format!("edit {i}"), &given, &land, &after);
        joined += usize::from(why.is_none());
        (given, land) = (next, after);
    }
    assert!(joined >= 15, "only {joined} of twenty edits joined");
}

/// #513: where the join cannot be promised, the whole coast is worked out instead: land within
/// the treatment's reach of the map's edge, a treatment coarsened before, a change whose window's
/// cut holds the whole land, and a window past [`WORTH`] of the land's box.
#[test]
fn a_treatment_is_worked_out_whole_where_a_join_cannot_be_promised() {
    let (limits, budget, t) = (Limits::default(), TreatmentBudget::default(), treatment());
    let max = limits.max_extent_quanta();
    let at_edge = rect(max - 300 * Q, 0, max - 5 * Q, 40 * Q);
    let grown_there = op(&at_edge, &disc(max - 200 * Q, 40 * Q, 10.0 * Q as f64), BoolOp::Union);
    let coast = long_coast();
    let wide = op(&coast, &rect(-990 * Q, -50 * Q, 990 * Q, -38 * Q), BoolOp::Union);
    let blob = op(&coast, &disc(0, -40 * Q, 20.0 * Q as f64), BoolOp::Union);
    let tipped = TreatmentBudget { cell_floor: 17, ..budget };
    let cases = [
        ("an edit at the map's edge", at_edge, grown_there.clone(), budget, 1.0, Whole::NearTheEdge),
        ("a change as wide as the land", coast.clone(), wide, budget, 1.0, Whole::Wide),
        ("a coarsened treatment", coast.clone(), blob.clone(), tipped, 1.0, Whole::Coarsened),
        ("a window past the measured share", coast, blob, budget, WORTH, Whole::Wide),
    ];
    // Land past the budget's vertices is refused as the whole treatment refuses it.
    let (land, more) = (&cases[2].1, &cases[2].2);
    let tight = TreatmentBudget { max_vertices: u32::try_from(land.rings().map(|r| r.points().len()).sum::<usize>()).unwrap(), ..budget };
    let given = GivenTreatment::work_out(land, &t, Lod::FULL, &limits, &tight, &mut Unmetered).unwrap();
    let whole = GivenTreatment::work_out(more, &t, Lod::FULL, &limits, &tight, &mut Unmetered).unwrap_err();
    assert_eq!(treat_again(&given, more, changed(land, more), 1.0, &mut Unmetered).unwrap_err(), whole);
    for (name, before, after, budget, worth, expected) in cases {
        let given = GivenTreatment::work_out(&before, &t, Lod::FULL, &limits, &budget, &mut Unmetered).unwrap();
        let got = treat_again(&given, &after, changed(&before, &after), worth, &mut Unmetered).unwrap();
        assert!(matches!(got, Again::WorkItOut(why) if why == expected), "{name}: {got:?}");
    }
}

/// #513: a change that touches nothing drawn (an edit far out at sea) gives the kept areas back
/// as they are and costs only reading the land's rings for their bounds (twice: here and the
/// window's), far less than working the whole coast out.
#[test]
fn a_treatment_worked_out_again_where_nothing_is_drawn_costs_little() {
    let (limits, budget, t) = (Limits::default(), TreatmentBudget::default(), treatment());
    let coast = long_coast();
    let mut whole = Counted(0);
    let given = GivenTreatment::work_out(&coast, &t, Lod::FULL, &limits, &budget, &mut whole).unwrap();
    let far = GridRect::new(GridPoint::new(0, 1500 * Q), GridPoint::new(10 * Q, 1510 * Q));
    let mut meter = Counted(0);
    let Again::Joined(out) = treat_again(&given, &coast, far, WORTH, &mut meter).unwrap() else { panic!("worked out whole") };
    assert!(everything(out.treated()).into_iter().zip(everything(given.treated())).all(|(a, b)| Arc::ptr_eq(a, b)), "an area made again");
    let read = given.treated().coast_vertices;
    assert!(meter.0 <= 3 * read && meter.0 * 3 < whole.0, "a change far out at sea costs {}, the land {read}, the whole coast {}", meter.0, whole.0);
}
