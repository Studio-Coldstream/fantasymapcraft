//! The coast synthesiser: outline to land (E2.2) and shore character (E2.3).

use fantasymapcraft_base::Limits;
use fantasymapcraft_base::seed::Seed;
use fantasymapcraft_base::units::Mu;
use fantasymapcraft_geom::{GridPoint, MultiPolygon};
use fantasymapcraft_worldgen::outline::INLET_REACH;
use fantasymapcraft_worldgen::{Coast, OutlineParams, Shore, outline_to_land};

use crate::{area, contains, digest, f, to_loop};

/// Sketches as a person might click them, in map units: a blob, an L, a crescent with a deep bay.
pub const SKETCHES: [&[(i64, i64)]; 3] = [
    &[(100, 40), (260, 60), (330, 150), (300, 260), (200, 300), (90, 270), (40, 160)],
    &[(0, 0), (120, 0), (120, 200), (300, 200), (300, 320), (0, 320)],
    &[(0, 100), (120, 0), (300, 20), (360, 150), (280, 120), (180, 110), (120, 170), (180, 260), (300, 240), (220, 330), (60, 300)],
];

pub fn sketch(i: usize) -> Vec<GridPoint> {
    SKETCHES[i].iter().map(|&(x, y)| GridPoint::new(x * 1024, y * 1024)).collect()
}

fn coast(sketch: &[GridPoint], params: &OutlineParams, seed: u64) -> Coast {
    outline_to_land(sketch, params, Seed(seed), &Limits::default()).unwrap()
}

/// The sketch's points every few map units along it.
fn along(sketch: &[GridPoint]) -> Vec<(f64, f64)> {
    let mut out = Vec::new();
    for i in 0..sketch.len() {
        let (a, b) = (f(sketch[i]), f(sketch[(i + 1) % sketch.len()]));
        for k in 0..40 {
            let t = k as f64 / 40.0;
            out.push((a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t));
        }
    }
    out
}

/// The sine of half the sharpest corner's angle, `√((1 − cos θ) / 2)`.
fn sharpest(sketch: &[GridPoint]) -> f64 {
    let n = sketch.len();
    (0..n)
        .map(|i| {
            let (a, b, c) = (f(sketch[(i + n - 1) % n]), f(sketch[i]), f(sketch[(i + 1) % n]));
            let (u, v) = ((a.0 - b.0, a.1 - b.1), (c.0 - b.0, c.1 - b.1));
            let cos = (u.0 * v.0 + u.1 * v.1) / ((u.0 * u.0 + u.1 * u.1).sqrt() * (v.0 * v.0 + v.1 * v.1).sqrt());
            ((1.0 - cos) / 2.0).sqrt()
        })
        .fold(1.0, f64::min)
}

#[test]
fn the_coast_stays_within_its_band_of_the_sketch() {
    for i in 0..SKETCHES.len() {
        let s = sketch(i);
        let polyline: Vec<(f64, f64)> = s.iter().copied().map(f).collect();
        for (rockiness, band) in [(0.0, 8.0), (0.5, 12.0), (1.0, 20.0)] {
            for seed in 1..=4 {
                let params = OutlineParams { band: Mu(band), rockiness, inlets: 0, ..OutlineParams::default() };
                let made = coast(&s, &params, seed);
                let band_q = band * 1024.0;
                assert_eq!(made.land.polygons().len(), 1, "sketch {i}, seed {seed}: one closed sketch, one landmass");
                for ring in made.land.rings() {
                    for &p in ring.points() {
                        let d = to_loop(f(p), &polyline);
                        assert!(d <= band_q, "sketch {i}, seed {seed}: a coast point {d} quanta from the sketch, past the band {band_q}");
                    }
                }
                let coast_rings: Vec<Vec<(f64, f64)>> = made.land.rings().map(|r| r.points().iter().copied().map(f).collect()).collect();
                // The other way round, a corner is cut back: with both its sides moved up to a
                // band inland, its tip moves up to a band over the sine of half its angle.
                let reach = band_q / sharpest(&s);
                for p in along(&s) {
                    let d = coast_rings.iter().map(|r| to_loop(p, r)).fold(f64::INFINITY, f64::min);
                    assert!(d <= reach, "sketch {i}, seed {seed}: the sketch passes {d} quanta from the coast, past {reach}");
                }
            }
        }
    }
}

#[test]
fn the_same_sketch_and_seed_give_the_same_coast() {
    let params = OutlineParams::default();
    for i in 0..SKETCHES.len() {
        let s = sketch(i);
        let reference = coast(&s, &params, 5);
        assert_eq!(coast(&s, &params, 5), reference);
        // The same outline, started elsewhere and drawn the other way round.
        let mut turned = s.clone();
        turned.rotate_left(2);
        turned.reverse();
        assert_eq!(coast(&turned, &params, 5), reference, "sketch {i}: where the sketch starts changes nothing");
        assert_ne!(coast(&s, &params, 6).land, reference.land, "sketch {i}: another seed, another coast");
    }
}

/// How rough a run is: the mean turn at each point (1 − cos of the angle between its edges), and
/// the mean distance of each point from the midpoint of its neighbours two apart, in quanta.
fn roughness(points: &[GridPoint]) -> (f64, f64) {
    let p: Vec<(f64, f64)> = points.iter().copied().map(f).collect();
    let (mut turn, mut wobble, mut n) = (0.0, 0.0, 0.0);
    for k in 2..p.len().saturating_sub(2) {
        let (a, b, c) = (p[k - 1], p[k], p[k + 1]);
        let (u, v) = ((b.0 - a.0, b.1 - a.1), (c.0 - b.0, c.1 - b.1));
        let (lu, lv) = ((u.0 * u.0 + u.1 * u.1).sqrt(), (v.0 * v.0 + v.1 * v.1).sqrt());
        if lu > 0.0 && lv > 0.0 {
            turn += 1.0 - (u.0 * v.0 + u.1 * v.1) / (lu * lv);
            let (l, r) = (p[k - 2], p[k + 2]);
            wobble += crate::to_segment(b, l, r);
            n += 1.0;
        }
    }
    if n > 0.0 { (turn / n, wobble / n) } else { (0.0, 0.0) }
}

#[test]
fn beach_runs_are_smoother_than_rocky_runs() {
    let params = OutlineParams { rockiness: 0.5, inlets: 0, ..OutlineParams::default() };
    for i in 0..SKETCHES.len() {
        let s = sketch(i);
        let (mut beach, mut rocky) = ((0.0, 0.0, 0.0), (0.0, 0.0, 0.0));
        for seed in 1..=6 {
            let made = coast(&s, &params, seed);
            let vertices: std::collections::BTreeSet<GridPoint> = made.land.rings().flat_map(|r| r.points().iter().copied()).collect();
            let rings: Vec<Vec<(f64, f64)>> = made.land.rings().map(|r| r.points().iter().copied().map(f).collect()).collect();
            for run in &made.runs {
                // The run is the coast: nearly all its points lie on the land's boundary.
                let on = run.coast.iter().filter(|&&p| vertices.contains(&p) || rings.iter().any(|r| to_loop(f(p), r) <= 2.0)).count();
                assert!(on * 10 >= run.coast.len() * 9, "sketch {i}, seed {seed}: a run is not the land's coast");
                let (t, w) = roughness(&run.coast);
                let into = if run.shore == Shore::Beach { &mut beach } else { &mut rocky };
                let k = run.coast.len() as f64;
                *into = (into.0 + t * k, into.1 + w * k, into.2 + k);
            }
        }
        assert!(beach.2 > 0.0 && rocky.2 > 0.0, "sketch {i}: a coast that mixes beach and rocky runs");
        let (bt, bw, rt, rw) = (beach.0 / beach.2, beach.1 / beach.2, rocky.0 / rocky.2, rocky.1 / rocky.2);
        assert!(bt * 2.0 < rt, "sketch {i}: beaches turn {bt}, rocky runs {rt}");
        assert!(bw * 2.0 < rw, "sketch {i}: beaches wobble {bw}, rocky runs {rw}");
    }
}

#[test]
fn a_river_mouth_opens_an_inlet() {
    for i in 0..SKETCHES.len() {
        let s = sketch(i);
        // A mouth just off the middle of the sketch's first edge.
        let (a, b) = (s[0], s[1]);
        let mouth = GridPoint::new((a.x + b.x) / 2, (a.y + b.y) / 2);
        for seed in 1..=4 {
            let params = OutlineParams { mouths: vec![mouth], inlets: 0, ..OutlineParams::default() };
            let made = coast(&s, &params, seed);
            let inlet = made.inlets.first().copied().expect("the mouth's inlet");
            assert_eq!(made.inlets.len(), 1);
            let band_q = params.band.0 * 1024.0;
            let sketch_region = MultiPolygon::from_loops(&[&s[..]], &Limits::default(), &Default::default()).unwrap();
            assert!(contains(&sketch_region, f(inlet.head)), "sketch {i}, seed {seed}: the inlet's head lies inland");
            let depth = to_loop(f(inlet.head), &s.iter().copied().map(f).collect::<Vec<_>>());
            assert!(depth > band_q, "sketch {i}, seed {seed}: the inlet reaches only {depth} quanta inland, not past the band");
            assert!(depth <= INLET_REACH * band_q, "sketch {i}, seed {seed}: the inlet reaches {depth} quanta inland, past its reach");
            // Halfway between the mouth and the head is water.
            let mid = ((inlet.mouth.x + inlet.head.x) as f64 / 2.0, (inlet.mouth.y + inlet.head.y) as f64 / 2.0);
            assert!(!contains(&made.land, mid), "sketch {i}, seed {seed}: the inlet is open water");
        }
        let far = GridPoint::new(-200 * 1024, -200 * 1024);
        let refused = outline_to_land(&s, &OutlineParams { mouths: vec![far], ..OutlineParams::default() }, Seed(1), &Limits::default());
        assert!(refused.is_err(), "a mouth far from the coast is refused, not ignored");
    }
}

#[test]
fn inlets_stay_within_their_reach_of_the_sketch() {
    // Open bays dent the coast and estuaries and coves cut it; neither takes any of the coast
    // past `INLET_REACH` bands of the sketch, wherever the coast already lay.
    for i in 0..SKETCHES.len() {
        let s = sketch(i);
        let polyline: Vec<(f64, f64)> = s.iter().copied().map(f).collect();
        let (a, b) = (s[0], s[1]);
        let mouth = GridPoint::new((a.x + b.x) / 2, (a.y + b.y) / 2);
        for rockiness in [0.0, 0.6, 1.0] {
            for seed in 1..=6 {
                let params = OutlineParams { rockiness, inlets: 4, mouths: vec![mouth], ..OutlineParams::default() };
                let made = coast(&s, &params, seed);
                let reach = INLET_REACH * params.band.0 * 1024.0;
                for p in made.land.rings().flat_map(|r| r.points().iter().copied()) {
                    let d = to_loop(f(p), &polyline);
                    assert!(d <= reach, "sketch {i}, seed {seed}: a coast point {d} quanta from the sketch, past the inlets' reach {reach}");
                }
            }
        }
    }
}

/// A square of long straight shores, room for many seeded inlets.
const SQUARE: &[(i64, i64)] = &[(0, 0), (400, 0), (400, 400), (0, 400)];

#[test]
fn a_deep_bay_is_held_within_the_inlet_reach() {
    // Open bays draw their depth from their width, and now and then one draws deeper than the
    // inlets' reach: such a bay is held short of it, so the coast comes close to `INLET_REACH`
    // and never passes it.
    let s: Vec<GridPoint> = SQUARE.iter().map(|&(x, y)| GridPoint::new(x * 1024, y * 1024)).collect();
    let polyline: Vec<(f64, f64)> = s.iter().copied().map(f).collect();
    let mut deepest: f64 = 0.0;
    // Seeds whose bays include ones drawn well past the reach (by up to eight tenths of a band).
    for seed in [8, 29, 48] {
        let params = OutlineParams { rockiness: 0.0, inlets: 16, ..OutlineParams::default() };
        let made = coast(&s, &params, seed);
        let reach = INLET_REACH * params.band.0 * 1024.0;
        for p in made.land.rings().flat_map(|r| r.points().iter().copied()) {
            let d = to_loop(f(p), &polyline);
            assert!(d <= reach, "seed {seed}: a coast point {d} quanta from the sketch, past the inlets' reach {reach}");
            deepest = deepest.max(d / reach);
        }
    }
    assert!(deepest > 0.85, "no bay came near the inlets' reach (deepest {deepest} of it): the case does not test the hold");
}

/// A blob with a long arm about a band and a half wide: the displaced shores of the arm's two sides
/// overlap, so stretches of them, and pieces of the arm, do not survive.
const ARM: &[(i64, i64)] = &[(0, 0), (120, 0), (120, 50), (330, 54), (330, 72), (120, 76), (120, 160), (0, 160)];

#[test]
fn what_is_reported_is_on_the_final_coast() {
    let s: Vec<GridPoint> = ARM.iter().map(|&(x, y)| GridPoint::new(x * 1024, y * 1024)).collect();
    // Mouths along the arm, where an inlet can cut it through or lose its land.
    let mouths: Vec<GridPoint> = [160, 220, 280, 320].iter().map(|&x| GridPoint::new(x * 1024, 52 * 1024)).collect();
    let (mut lost, mut kept) = (0, 0);
    // Detail 1 spaces the samples widely enough that an estuary's narrow head, poking through
    // the arm's far shore, can cut the coast between two samples that both survive.
    for detail in [1, 4] {
        for seed in 1..=8 {
            for rockiness in [0.0, 0.7, 1.0] {
                let params = OutlineParams { band: Mu(12.0), rockiness, detail, inlets: 3, mouths: mouths.clone() };
                let made = coast(&s, &params, seed);
                let vertices: std::collections::BTreeSet<GridPoint> = made.land.rings().flat_map(|r| r.points().iter().copied()).collect();
                let rings: Vec<Vec<(f64, f64)>> = made.land.rings().map(|r| r.points().iter().copied().map(f).collect()).collect();
                for run in &made.runs {
                    assert!(run.coast.iter().all(|p| vertices.contains(p)), "detail {detail}, seed {seed}: a reported run leaves the land's coast");
                    // Between its points too: no stretch of a run bridges coast that was cut away.
                    for pair in run.coast.windows(2) {
                        let (a, b) = (f(pair[0]), f(pair[1]));
                        for k in 1..16 {
                            let t = k as f64 / 16.0;
                            let m = (a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t);
                            let off = rings.iter().map(|r| to_loop(m, r)).fold(f64::INFINITY, f64::min);
                            assert!(
                                off <= 2.0,
                                "detail {detail}, seed {seed}, rockiness {rockiness}: a reported run bridges {off} quanta off the land's coast"
                            );
                        }
                    }
                }
                for inlet in &made.inlets {
                    assert!(vertices.contains(&inlet.head), "detail {detail}, seed {seed}: a reported inlet's head is not on the land's coast");
                }
                // Every mouth is accounted for: an inlet on the coast, or reported lost.
                let mut rivers: Vec<usize> = made.inlets.iter().filter_map(|i| i.river).chain(made.lost_mouths.iter().copied()).collect();
                rivers.sort_unstable();
                assert_eq!(rivers, (0..mouths.len()).collect::<Vec<_>>(), "detail {detail}, seed {seed}: each mouth has an inlet or is reported lost");
                lost += made.lost_mouths.len();
                kept += made.inlets.iter().filter(|i| i.river.is_some()).count();
            }
        }
    }
    assert!(lost > 0 && kept > 0, "the arm both keeps and loses inlets ({kept} kept, {lost} lost)");
}

#[test]
fn more_rockiness_makes_more_rocky_coast() {
    let s = sketch(0);
    let rocky_share = |rockiness: f64| -> f64 {
        let (mut r, mut all) = (0usize, 0usize);
        for seed in 1..=6 {
            for run in coast(&s, &OutlineParams { rockiness, ..OutlineParams::default() }, seed).runs {
                all += run.coast.len();
                if run.shore == Shore::Rocky {
                    r += run.coast.len();
                }
            }
        }
        r as f64 / all.max(1) as f64
    };
    let (none, some, all) = (rocky_share(0.0), rocky_share(0.5), rocky_share(1.0));
    assert!(none == 0.0 && none < some && some < all && all == 1.0, "rocky shares {none}, {some}, {all}");
}

/// BLAKE3 of the land for each sketch and seeds 1 to 2. A change of output must come with a new
/// `OUTLINE_RECIPE` version and this digest; a difference on another target is a determinism bug.
const EXPECTED: &str = "9060799bf02f2f9a7e0c23a9e0de6d7b7409e1aba19127625a499fa7f06dcf4c";

#[test]
fn the_outline_recipe_matches_its_recorded_digest() {
    let params = OutlineParams { inlets: 2, ..OutlineParams::default() };
    let coasts: Vec<Coast> = (0..SKETCHES.len()).flat_map(|i| (1..=2).map(move |seed| (i, seed))).map(|(i, seed)| coast(&sketch(i), &params, seed)).collect();
    let regions: Vec<&MultiPolygon> = coasts.iter().map(|c| &c.land).collect();
    assert!(coasts.iter().all(|c| area(&c.land) > 0.0));
    assert_eq!(digest(&regions), EXPECTED, "the coast synthesiser's output changed: on another target, or without a new OUTLINE_RECIPE version");
}
