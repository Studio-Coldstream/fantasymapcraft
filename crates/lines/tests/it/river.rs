//! The river line tool's river (E4.1's geometry, HP-06 §3.1–3.2 and §3.6).

use fantasymapcraft_base::{Explain, Limits, Mu, Seed, parallel};
use fantasymapcraft_geom::{GridPoint, Ring};
use fantasymapcraft_lines::river::{INLET_LENGTH, MIN_HALF, SAG};
use fantasymapcraft_lines::{LinesBudget, LinesError, MAX_JOINT_ROUNDS, Mouth, RECIPE_VERSION, River, RiverPreset, river};

use crate::{Q, Stream, Threads, irregular, preset, steps, to_steps, to_steps_at};

fn make(steps: &[GridPoint], mouth: Mouth, preset: &RiverPreset) -> River {
    river(steps, mouth, preset, &Limits::default(), &LinesBudget::default()).unwrap()
}

/// 200 seeded rivers: each one's steps, mouth end and preset; 100 by recipe version 1, then 100
/// by version 2 at every irregularity.
fn cases() -> Vec<(Vec<GridPoint>, Mouth, RiverPreset)> {
    let mut s = Stream::new(0x5eed_0001);
    let mut out: Vec<_> = (0..100)
        .map(|i| {
            let mouth = if i % 3 == 0 { Mouth::Last } else { Mouth::First };
            (steps(&mut s), mouth, preset(&mut s))
        })
        .collect();
    let mut s = Stream::new(0x5eed_0002);
    out.extend((0..100).map(|i| {
        let mouth = if i % 3 == 0 { Mouth::Last } else { Mouth::First };
        (steps(&mut s), mouth, irregular(&mut s))
    }));
    out
}

/// The recipes the tests with set presets run under: version 1, and version 2 at irregularity
/// 0, ½ and 1.
const RECIPES: [(f64, u32); 4] = [(0.0, 1), (0.0, RECIPE_VERSION), (0.5, RECIPE_VERSION), (1.0, RECIPE_VERSION)];

fn bank_gap(r: &River, i: usize) -> f64 {
    let (a, b) = (r.left[i], r.right[i]);
    let (dx, dy) = ((a.x - b.x) as f64, (a.y - b.y) as f64);
    (dx * dx + dy * dy).sqrt()
}

#[test]
fn a_river_stays_within_its_amplitude_of_each_step() {
    let mut wandered = 0;
    let mut meandering = 0;
    for (steps, mouth, preset) in cases() {
        let r = make(&steps, mouth, &preset);
        let (mouth_step, source_step) = match mouth {
            Mouth::First => (steps[0], steps[steps.len() - 1]),
            Mouth::Last => (steps[steps.len() - 1], steps[0]),
        };
        assert_eq!(r.centreline.first(), Some(&mouth_step), "the river starts on its mouth step");
        assert_eq!(r.centreline.last(), Some(&source_step), "the river ends on its source step");
        let amplitude = preset.amplitude.0 * Q as f64;
        let farthest = r.centreline.iter().map(|&p| to_steps(p, &steps)).fold(0.0, f64::max);
        assert!(farthest <= amplitude + 1.0, "a centreline vertex is {farthest} quanta from the steps, past the amplitude {amplitude}");
        assert!(r.meander.0 <= preset.amplitude.0);
        if preset.amplitude.0 > 2.0 {
            meandering += 1;
            if farthest > amplitude / 4.0 {
                wandered += 1;
            }
        }
    }
    assert!(wandered * 10 >= meandering * 9, "only {wandered} of {meandering} meandering rivers left their line");
}

#[test]
fn width_grows_toward_the_mouth() {
    for (steps, mouth, preset) in cases() {
        let r = make(&steps, mouth, &preset);
        assert!(r.half_widths.windows(2).all(|w| w[0] >= w[1]), "the width shrinks downstream");
        assert_eq!(r.half_widths.last().map(|w| w.0), Some(0), "the source is a point");
        assert!(r.half_widths[0].0 > r.half_widths[r.half_widths.len() / 2].0, "the mouth is wider than the middle");
        // The banks, roughness and all, are wider apart near the mouth than near the source.
        let n = r.left.len();
        let tenth = (n / 10).max(1);
        let mean = |range: std::ops::Range<usize>| range.clone().map(|i| bank_gap(&r, i)).sum::<f64>() / range.len() as f64;
        assert!(mean(0..tenth) > mean(n - tenth..n), "the banks are no wider at the mouth than at the source");
        // The outline is one simple region with no holes, between the banks.
        assert_eq!(r.outline.polygons().len(), 1, "the outline is not one region");
        assert!(r.outline.polygons()[0].holes().is_empty(), "the outline has a hole");
    }
}

/// Whether `r`'s outline is one region without holes.
fn one_region(r: &River) -> bool {
    r.outline.polygons().len() == 1 && r.outline.polygons()[0].holes().is_empty()
}

#[test]
fn a_version_2_river_has_no_hole_where_its_pieces_leave_a_gap() {
    // A wide river with tight bends (the 37th of the seeded version-2 rivers): where its strip of
    // hulls folds over itself it left a gap between the banks, a hole in the outline.
    let steps = [
        GridPoint::new(368159, -171151),
        GridPoint::new(485473, -162496),
        GridPoint::new(526504, -149699),
        GridPoint::new(586879, -149302),
        GridPoint::new(629303, -99260),
    ];
    let p = RiverPreset {
        amplitude: Mu(2.440345543352468),
        wavelength: Mu(12.074698064551843),
        mouth_width: Mu(9.829461018277414),
        taper: 0.2836210931377686,
        jaggedness: 0.789524792780649,
        seed: Seed(12342979332030101342),
        irregularity: 0.7754027834886617,
        recipe: RECIPE_VERSION,
    };
    assert!(one_region(&make(&steps, Mouth::Last, &p)), "the outline has a hole");
}

#[test]
fn a_version_2_hairpin_a_few_quanta_wide_stays_one_region() {
    // Loops at full irregularity: a kink near the source turns the river, a few quanta wide
    // there, through a hairpin, where its two pieces met only along their shared bank pair and
    // came apart on the grid.
    let steps = [GridPoint::new(27830, -148697), GridPoint::new(164435, -186758)];
    let p = RiverPreset {
        amplitude: Mu(9.506842121529644),
        wavelength: Mu(17.30294263291934),
        mouth_width: Mu(1.3650041053442505),
        taper: 0.6905170703972177,
        jaggedness: 0.6851098953605619,
        seed: Seed(7651814571706593290),
        irregularity: 1.0,
        recipe: RECIPE_VERSION,
    };
    assert!(one_region(&make(&steps, Mouth::First, &p)), "the outline is in {} parts", make(&steps, Mouth::First, &p).outline.polygons().len());
    // With no joint rounds left the outline stays in two parts: refused by name, never returned.
    let none = LinesBudget { joint_rounds: 0, ..LinesBudget::default() };
    match river(&steps, Mouth::First, &p, &Limits::default(), &none) {
        Err(e @ LinesError::InPieces { parts }) => {
            assert!(parts > 1);
            assert!(e.message().english().contains("folds onto itself"), "{}", e.message().english());
        }
        other => panic!("expected the river refused as in pieces, got {other:?}"),
    }
}

#[test]
fn a_version_2_river_that_crosses_itself_is_one_region_without_holes() {
    // Steps that cross: version 1 leaves the land the river closes off as a hole; version 2
    // draws it as water, so its outline stays one region without holes.
    let steps =
        [GridPoint::new(0, 0), GridPoint::new(100 * Q, 0), GridPoint::new(100 * Q, 40 * Q), GridPoint::new(50 * Q, 40 * Q), GridPoint::new(50 * Q, -20 * Q)];
    let p = RiverPreset {
        amplitude: Mu(2.0),
        wavelength: Mu(20.0),
        mouth_width: Mu(4.0),
        taper: 0.5,
        jaggedness: 0.3,
        seed: Seed(5),
        irregularity: 0.0,
        recipe: 1,
    };
    assert!(!one_region(&make(&steps, Mouth::First, &p)), "version 1 has no hole here: the case shows nothing");
    for irregularity in [0.0, 0.6, 1.0] {
        assert!(one_region(&make(&steps, Mouth::First, &RiverPreset { irregularity, recipe: RECIPE_VERSION, ..p })), "irregularity {irregularity}");
    }
}

#[test]
fn a_longer_taper_is_thinner_upstream() {
    let mut s = Stream::new(7);
    for k in 0..30 {
        let steps = steps(&mut s);
        let p = if k < 20 { preset(&mut s) } else { irregular(&mut s) };
        let short = make(&steps, Mouth::First, &RiverPreset { taper: 0.0, ..p });
        let long = make(&steps, Mouth::First, &RiverPreset { taper: 1.0, ..p });
        assert_eq!(short.centreline, long.centreline, "the taper moves no centreline vertex");
        let sum = |r: &River| r.half_widths.iter().map(|w| w.0).sum::<i64>();
        assert!(sum(&long) < sum(&short), "a long taper is not thinner overall");
        assert_eq!(short.half_widths[0], long.half_widths[0], "the taper changes the mouth's width");
    }
}

/// A taper below 0: the river starts with that share of its mouth's width, −1 one width all along, on the same line and
/// to the same mouth.
#[test]
fn below_no_taper_a_river_starts_as_wide_as_asked() {
    let mut s = Stream::new(11);
    for k in 0..30 {
        let steps = steps(&mut s);
        let p = RiverPreset { jaggedness: 0.0, ..if k < 20 { preset(&mut s) } else { irregular(&mut s) } };
        let made = |taper: f64| make(&steps, Mouth::First, &RiverPreset { taper, ..p });
        let (point, half, even) = (made(0.0), made(-0.5), made(-1.0));
        assert_eq!(point.centreline, even.centreline);
        let source = |r: &River| r.half_widths.last().unwrap().0;
        assert!(source(&point) < source(&half));
        assert!((2 * source(&half) - half.half_widths[0].0).abs() <= 2, "half its mouth: {} of {}", source(&half), half.half_widths[0].0);
        assert!(even.half_widths.iter().all(|w| (w.0 - even.half_widths[0].0).abs() <= 1), "one width all along");
        assert!((even.half_widths[0].0 - point.half_widths[0].0).abs() <= 1, "the same mouth");
        assert!(one_region(&even));
    }
}

#[test]
fn rougher_banks_stray_further_from_the_profile() {
    let mut s = Stream::new(8);
    for k in 0..30 {
        let steps = steps(&mut s);
        let p = if k < 20 { preset(&mut s) } else { irregular(&mut s) };
        let stray = |r: &River| (0..r.left.len()).map(|i| (bank_gap(r, i) - 2.0 * r.half_widths[i].0 as f64).abs()).sum::<f64>();
        let smooth = make(&steps, Mouth::First, &RiverPreset { jaggedness: 0.0, ..p });
        let rough = make(&steps, Mouth::First, &RiverPreset { jaggedness: 1.0, ..p });
        assert!(stray(&rough) > stray(&smooth), "full jaggedness strays no further than none");
    }
}

#[test]
fn the_same_inputs_give_the_same_river_and_a_new_seed_another() {
    for (steps, mouth, preset) in cases().into_iter().step_by(10) {
        let a = make(&steps, mouth, &preset);
        assert_eq!(a, make(&steps, mouth, &preset));
        if preset.amplitude.0 > 2.0 {
            let b = make(&steps, mouth, &RiverPreset { seed: Seed(preset.seed.0 ^ 1), ..preset });
            assert_ne!(a.centreline, b.centreline, "reseeding left the meanders as they were");
            assert_eq!((a.centreline.first(), a.centreline.last()), (b.centreline.first(), b.centreline.last()), "reseeding moved an end");
        }
    }
}

#[test]
fn one_worker_or_many_give_the_same_rivers() {
    let cases = cases();
    let one: Vec<River> = cases.iter().map(|(s, m, p)| make(s, *m, p)).collect();
    for workers in [2, 5] {
        let many = parallel::map(&Threads(workers), &cases, |(s, m, p)| make(s, *m, p));
        assert!(one == many, "{workers} workers gave other rivers than one");
    }
}

#[test]
fn a_bend_tighter_than_the_half_width_is_relaxed_and_reported() {
    let steps = [GridPoint::new(0, 0), GridPoint::new(200 * Q, 0)];
    for (irregularity, recipe) in RECIPES {
        let tight =
            RiverPreset { amplitude: Mu(10.0), wavelength: Mu(14.0), mouth_width: Mu(18.0), taper: 0.0, jaggedness: 0.3, seed: Seed(3), irregularity, recipe };
        let r = make(&steps, Mouth::First, &tight);
        assert!(r.relaxed > 0, "no bank point was relaxed in bends tighter than the river is wide");
        assert!(!r.outline.is_empty());
        for ring in r.outline.rings() {
            assert_eq!(Ring::new(ring.points().iter().copied(), &Limits::default()).as_ref(), Ok(ring), "outline ring not canonical");
        }
        let calm = make(&steps, Mouth::First, &RiverPreset { amplitude: Mu(0.0), mouth_width: Mu(4.0), jaggedness: 0.0, ..tight });
        assert_eq!(calm.relaxed, 0, "a straight river reports relaxation");
    }
}

/// The largest distance from the steps of any point along the centreline's segments, sampled
/// within each segment as well as at its ends.
fn farthest_along(r: &River, steps: &[GridPoint]) -> f64 {
    let mut farthest = 0.0f64;
    for w in r.centreline.windows(2) {
        for k in 0..=8 {
            let t = f64::from(k) / 8.0;
            let p = [w[0].x as f64 + (w[1].x - w[0].x) as f64 * t, w[0].y as f64 + (w[1].y - w[0].y) as f64 * t];
            farthest = farthest.max(to_steps_at(p, steps));
        }
    }
    farthest
}

#[test]
fn the_centreline_between_its_vertices_stays_within_the_amplitude() {
    // A sharp corner with samples spaced wider than its short first leg.
    let corner = [GridPoint::new(0, 0), GridPoint::new(Q, 0), GridPoint::new(Q, 100 * Q)];
    for (amplitude, (irregularity, recipe)) in [0.0, 0.25, 1.0].into_iter().flat_map(|a| RECIPES.map(|r| (a, r))) {
        let p = RiverPreset {
            amplitude: Mu(amplitude),
            wavelength: Mu(100_000.0),
            mouth_width: Mu(2.0),
            taper: 0.5,
            jaggedness: 0.0,
            seed: Seed(1),
            irregularity,
            recipe,
        };
        let r = make(&corner, Mouth::First, &p);
        let farthest = farthest_along(&r, &corner);
        // Without an amplitude the newest recipe curves through its steps, a third of a leg from it at most.
        let curve = if amplitude == 0.0 && recipe >= fantasymapcraft_lines::river::SMOOTH_RECIPE { 100.0 / 3.0 } else { 0.0 };
        assert!(farthest <= (amplitude + curve) * Q as f64 + 1.0, "amplitude {amplitude}: the centreline cuts {farthest} quanta from the steps");
    }
    for (steps, mouth, preset) in cases() {
        let r = make(&steps, mouth, &preset);
        let farthest = farthest_along(&r, &steps);
        let amplitude = preset.amplitude.0 * Q as f64;
        assert!(farthest <= amplitude + 1.0, "a centreline segment strays {farthest} quanta from the steps, past the amplitude {amplitude}");
    }
}

#[test]
fn a_narrow_river_reaches_its_source() {
    let straight = [GridPoint::new(0, 0), GridPoint::new(100 * Q, 0)];
    let bent = [GridPoint::new(0, 0), GridPoint::new(60 * Q, 10 * Q), GridPoint::new(100 * Q, -20 * Q)];
    for steps in [&straight[..], &bent[..]] {
        let source = steps[steps.len() - 1];
        for (amplitude, jaggedness) in [(0.0, 0.0), (4.0, 1.0)] {
            for mouth_width in [0.01, 0.05, 0.3] {
                for (taper, (irregularity, recipe)) in [0.0, 0.5, 1.0].into_iter().flat_map(|t| RECIPES.map(|r| (t, r))) {
                    let p = RiverPreset {
                        amplitude: Mu(amplitude),
                        wavelength: Mu(25.0),
                        mouth_width: Mu(mouth_width),
                        taper,
                        jaggedness,
                        seed: Seed(9),
                        irregularity,
                        recipe,
                    };
                    let r = make(steps, Mouth::First, &p);
                    let nearest =
                        r.outline.rings().flat_map(|ring| ring.points().iter()).map(|q| to_steps(*q, &[source, source])).fold(f64::INFINITY, f64::min);
                    assert!(nearest <= 2.0, "mouth {mouth_width}, taper {taper}: the outline stops {nearest} quanta short of the source");
                }
            }
        }
    }
}

/// The half-bends of a river along a straight line: each one's length along the line and its
/// reach from it, in quanta, without the eased ends.
fn half_bends(r: &River) -> (Vec<f64>, Vec<f64>) {
    let (mut spans, mut reaches) = (Vec::new(), Vec::new());
    let (mut start, mut peak) = (None::<i64>, 0i64);
    for w in r.centreline.windows(2) {
        if (w[0].y > 0) != (w[1].y > 0) {
            if let Some(s) = start {
                spans.push((w[1].x - s) as f64);
                reaches.push(peak as f64);
            }
            start = Some(w[1].x);
            peak = 0;
        }
        peak = peak.max(w[1].y.abs());
    }
    let trim = |v: Vec<f64>| v.get(1..v.len().saturating_sub(1)).unwrap_or(&[]).to_vec();
    (trim(spans), trim(reaches))
}

/// The mean change from one value to the next, over the mean value.
fn jitter(v: &[f64]) -> f64 {
    let mean = v.iter().sum::<f64>() / v.len() as f64;
    v.windows(2).map(|w| (w[1] - w[0]).abs()).sum::<f64>() / (v.len() - 1) as f64 / mean
}

#[test]
fn bends_vary_from_one_to_the_next() {
    let line = [GridPoint::new(0, 0), GridPoint::new(400 * Q, 0)];
    for ((amplitude, wavelength), (irregularity, recipe)) in [(3.0, 40.0), (8.0, 30.0), (10.0, 20.0)].into_iter().flat_map(|a| RECIPES.map(|r| (a, r))) {
        for seed in 1..=4 {
            let p = RiverPreset {
                amplitude: Mu(amplitude),
                wavelength: Mu(wavelength),
                mouth_width: Mu(2.0),
                taper: 0.5,
                jaggedness: 0.0,
                seed: Seed(seed),
                irregularity,
                recipe,
            };
            let (spans, reaches) = half_bends(&make(&line, Mouth::First, &p));
            assert!(spans.len() >= 8, "too few bends to judge: {}", spans.len());
            let (s, r) = (jitter(&spans), jitter(&reaches));
            // A slowly drifting sine changes by a few hundredths from one bend to the next.
            assert!(s > 0.12, "amplitude {amplitude}, seed {seed}: the bends are evenly spaced (jitter {s:.3})");
            assert!(r > 0.12, "amplitude {amplitude}, seed {seed}: the bends reach evenly far (jitter {r:.3})");
        }
    }
}

/// The band the banks span along the centreline, per segment: the segment and its allowed
/// distance. The outline is a union of hulls, each of three consecutive bank pairs `a..=a + 2`,
/// and (version 2, when they came apart) of joint squares. Such a hull lies within
/// `w(a, a + 2) = max R + SAG · min R` of the centreline over its own vertices: its points are
/// within the farthest bank distance `R` of the centres' triangle, and the library's `thin` rule
/// keeps that triangle within `SAG` times the least of them of the polyline (#128). A segment is
/// measured against the two hulls that touch it, so it allows the larger of their two bounds.
/// When the outline took joints in round `joints` (counted from 0), each vertex but the ends
/// adds a disc round it through the corners of a square of that round's least half side,
/// `MIN_HALF · 2^joints` (#187). A square may be larger, its half side the vertex's nearer bank
/// distance over the library's `JOINT`, but then its corners lie inside the banks by design, so the
/// band admits only what lies outside them by design, and a larger square shows.
fn bank_band(r: &River, joints: Option<u32>) -> Vec<([GridPoint; 2], f64)> {
    let f = |g: GridPoint| [g.x as f64, g.y as f64];
    let n = r.centreline.len();
    let reach: Vec<f64> =
        (0..n).map(|i| [r.left[i], r.right[i]].map(|b| to_steps_at(f(b), &[r.centreline[i], r.centreline[i]])).into_iter().fold(0.0, f64::max)).collect();
    let w = |a: usize, b: usize| {
        let near = &reach[a..=b.min(n - 1)];
        near.iter().copied().fold(0.0, f64::max) + SAG * near.iter().copied().fold(f64::INFINITY, f64::min)
    };
    let mut band: Vec<_> = (0..n - 1).map(|i| ([r.centreline[i], r.centreline[i + 1]], w(i.saturating_sub(1), i + 1).max(w(i, i + 2)))).collect();
    if let Some(round) = joints {
        let least = MIN_HALF * f64::from(1u32 << round);
        for &c in r.centreline.iter().take(n.saturating_sub(1)).skip(1) {
            band.push(([c, c], least * std::f64::consts::SQRT_2));
        }
    }
    band
}

/// The river along `steps`, and the joint round its outline took (version 2: `None` when its hulls
/// were one region without joints): the fewest joint rounds a budget can allow for it to be drawn,
/// less one, as the rounds run in order and stop at the first that joins it.
fn make_with_joints(steps: &[GridPoint], mouth: Mouth, preset: &RiverPreset) -> (River, Option<u32>) {
    let r = make(steps, mouth, preset);
    let drawn = |rounds| river(steps, mouth, preset, &Limits::default(), &LinesBudget { joint_rounds: rounds, ..LinesBudget::default() });
    let joints = (0..=MAX_JOINT_ROUNDS).find(|&k| drawn(k).is_ok()).and_then(|k| k.checked_sub(1));
    assert_eq!(drawn(joints.map_or(0, |j| j + 1)).ok().as_ref(), Some(&r), "the same river with the rounds it needs");
    (r, joints)
}

/// How far `p` lies outside the band: for each segment, its distance to the segment less its
/// allowed distance; the least of these.
fn outside_banks(band: &[([GridPoint; 2], f64)], p: [f64; 2]) -> f64 {
    band.iter().map(|(seg, allowed)| to_steps_at(p, seg) - allowed).fold(f64::INFINITY, f64::min)
}

/// An upper bound on [`outside_banks`] over the whole edge from `a` to `b`, not only at samples.
/// `outside_banks` is 1-Lipschitz in `p`, as the least of distances less constants. So over a
/// piece of length `l` whose ends give `fa` and `fb`, it is at most `(fa + fb + l) / 2`. A piece
/// whose bound exceeds `limit` is halved until it is at most one quantum long, so the bound is
/// within half a quantum of the truth wherever it matters.
fn outside_banks_edge(band: &[([GridPoint; 2], f64)], a: [f64; 2], b: [f64; 2], limit: f64) -> f64 {
    let mut worst = f64::NEG_INFINITY;
    let mut todo = vec![(a, outside_banks(band, a), b, outside_banks(band, b))];
    while let Some((a, fa, b, fb)) = todo.pop() {
        let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
        let l = (dx * dx + dy * dy).sqrt();
        let bound = (fa + fb + l) / 2.0;
        if bound <= limit - 0.5 || l <= 1.0 {
            worst = worst.max(bound);
        } else {
            let m = [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0];
            let fm = outside_banks(band, m);
            todo.push((a, fa, m, fm));
            todo.push((m, fm, b, fb));
        }
    }
    worst
}

#[test]
fn the_outline_stays_within_the_banks_round_a_corner() {
    // A right-angle corner far coarser than the river is wide: samples 6.25 MU apart round it, a
    // half width of two quanta.
    let corner = [GridPoint::new(0, 0), GridPoint::new(100 * Q, 0), GridPoint::new(100 * Q, 100 * Q)];
    let narrow = RiverPreset {
        amplitude: Mu(0.0),
        wavelength: Mu(100_000.0),
        mouth_width: Mu(0.01),
        taper: 0.5,
        jaggedness: 0.0,
        seed: Seed(1),
        irregularity: 0.0,
        recipe: 1,
    };
    // --- Case 1: narrow river round a right-angle corner ---
    let mut rivers: Vec<(&str, (River, Option<u32>))> = vec![("narrow corner", make_with_joints(&corner, Mouth::First, &narrow))];

    // --- Case 2: varying widths — a narrow stretch beside a wide one ---
    // Three steps in a straight line, a wide mouth and full jaggedness: the bank distance changes
    // sharply from one vertex to the next (up to about 2.8 times), so narrow vertices sit beside
    // wide ones.
    let straight3 = [GridPoint::new(0, 0), GridPoint::new(80 * Q, 0), GridPoint::new(200 * Q, 0)];
    for (irregularity, recipe) in RECIPES {
        let wide_then_narrow = RiverPreset {
            amplitude: Mu(0.0),
            wavelength: Mu(100_000.0),
            mouth_width: Mu(8.0),
            taper: 1.0,
            jaggedness: 1.0,
            seed: Seed(42),
            irregularity,
            recipe,
        };
        rivers.push(("wide-then-narrow", make_with_joints(&straight3, Mouth::First, &wide_then_narrow)));
    }

    // --- Case 3: a sharp corner (turning 135°, an interior angle of 45°) with meanders ---
    let sharp = [GridPoint::new(0, 0), GridPoint::new(80 * Q, 0), GridPoint::new(20 * Q, 60 * Q)];
    for (irregularity, recipe) in RECIPES {
        let sharp_preset =
            RiverPreset { amplitude: Mu(2.0), wavelength: Mu(30.0), mouth_width: Mu(4.0), taper: 0.5, jaggedness: 0.5, seed: Seed(7), irregularity, recipe };
        rivers.push(("sharp corner with meanders", make_with_joints(&sharp, Mouth::First, &sharp_preset)));
    }

    // --- Case 4: the seeded sweep (every 16th of the 200 cases) ---
    rivers.extend(cases().into_iter().step_by(16).map(|(s, m, p)| ("seeded", make_with_joints(&s, m, &p))));

    // --- Case 5: version 2's hairpin a few quanta wide, whose pieces came apart: joints join them ---
    let hairpin = [GridPoint::new(27830, -148697), GridPoint::new(164435, -186758)];
    let looped = RiverPreset {
        amplitude: Mu(9.506842121529644),
        wavelength: Mu(17.30294263291934),
        mouth_width: Mu(1.3650041053442505),
        taper: 0.6905170703972177,
        jaggedness: 0.6851098953605619,
        seed: Seed(7651814571706593290),
        irregularity: 1.0,
        recipe: RECIPE_VERSION,
    };
    rivers.push(("hairpin with joints", make_with_joints(&hairpin, Mouth::First, &looped)));
    assert!(rivers.iter().any(|(_, (_, joints))| joints.is_some()), "a river checked took joints");

    // The slack: the boolean that builds the outline rounds crossings onto the grid, which moves a
    // vertex by up to √2 quanta; the edge bound adds at most half a quantum.
    let slack = 2.0;

    for (k, (label, (r, joints))) in rivers.iter().enumerate() {
        // For every outline edge, a bound over the whole edge, not point samples.
        let band = bank_band(r, *joints);
        let mut worst = f64::NEG_INFINITY;
        for ring in r.outline.rings() {
            let pts = ring.points();
            for (i, a) in pts.iter().enumerate() {
                let b = pts[(i + 1) % pts.len()];
                let excursion = outside_banks_edge(&band, [a.x as f64, a.y as f64], [b.x as f64, b.y as f64], slack);
                worst = worst.max(excursion);
            }
        }
        assert!(
            worst <= slack,
            "river {k} ({label}): the outline may run up to {worst:.2} quanta outside the banks (a bound within half a quantum; slack {slack})"
        );
    }
}

/// For each half-bend of a line running along the x axis (the eased ends left out): the turning
/// (1 − cos of the angle) over a window a quarter of its arc long centred on its apex, over the
/// most turning in any window that long within it; and, allowing a bend that turns sharper to one
/// side of its apex (as version 2's kinks and changes of swing make it), the turning of the less
/// turning of the two windows as long that end and start at the apex (each holding the apex's
/// own vertex), over the same most. A
/// curved apex turns about as much as any stretch of its bend on both sides; a flat top between
/// two shoulders turns far less, on both sides or, beside a shoulder, on the flat one.
fn apex_turning(line: &[GridPoint]) -> Vec<(f64, f64)> {
    let c: Vec<[f64; 2]> = line.iter().map(|g| [g.x as f64, g.y as f64]).collect();
    let n = c.len();
    let dir: Vec<[f64; 2]> = (0..n - 1)
        .map(|j| {
            let d = [c[j + 1][0] - c[j][0], c[j + 1][1] - c[j][1]];
            let l = (d[0] * d[0] + d[1] * d[1]).sqrt();
            [d[0] / l, d[1] / l]
        })
        .collect();
    let mut cum = vec![0.0];
    for d in c.windows(2) {
        let (dx, dy) = (d[1][0] - d[0][0], d[1][1] - d[0][1]);
        let l = (dx * dx + dy * dy).sqrt();
        cum.push(cum[cum.len() - 1] + l);
    }
    // The angle the line turns at each vertex, in radians: 2·sin(θ/2), from (1 − cos θ) =
    // 2 sin²(θ/2), within 1 % of θ for the turns of a sampled river (a sixth of a turn or less).
    let bend: Vec<f64> = (0..n)
        .map(|j| if j == 0 || j + 1 == n { 0.0 } else { 2.0 * ((1.0 - (dir[j - 1][0] * dir[j][0] + dir[j - 1][1] * dir[j][1])) / 2.0).max(0.0).sqrt() })
        .collect();
    // The turning between arc positions a and b, by the directions of the segments there.
    let seg = |s: f64| cum.partition_point(|&x| x <= s).saturating_sub(1).min(n - 2);
    let turn = |a: f64, b: f64| {
        let (u, v) = (dir[seg(a)], dir[seg(b)]);
        1.0 - (u[0] * v[0] + u[1] * v[1])
    };
    let crossings: Vec<usize> = (0..n - 1).filter(|&j| (c[j][1] > 0.0) != (c[j + 1][1] > 0.0)).collect();
    let mut out = Vec::new();
    for w in crossings.windows(2).skip(1).take(crossings.len().saturating_sub(3)) {
        let (s, e) = (w[0] + 1, w[1]);
        let apex = (s..=e).max_by(|&a, &b| c[a][1].abs().total_cmp(&c[b][1].abs())).unwrap_or(s);
        let width = (cum[e] - cum[s]) / 4.0;
        let at_apex = turn(cum[apex] - width / 2.0, cum[apex] + width / 2.0);
        let most = (s..=e).filter(|&j| cum[j] + width <= cum[e]).map(|j| turn(cum[j], cum[j] + width)).fold(at_apex, f64::max);
        // The total turning at the vertices from arc position a to b (both included).
        let total = |a: f64, b: f64| (s.max(1)..=e.min(n - 2)).filter(|&j| cum[j] >= a && cum[j] <= b).map(|j| bend[j]).sum::<f64>();
        // Each side holds half the apex's own turn.
        let own = bend[apex] / 2.0;
        let (ahead, behind) = (total(cum[apex], cum[apex] + width) - own, total(cum[apex] - width, cum[apex]) - own);
        let most_total = (s..=e).map(|j| total(cum[j], cum[j] + width)).fold(ahead.max(behind), f64::max);
        out.push((at_apex / most, ahead.min(behind) / most_total));
    }
    out
}

#[test]
fn every_bend_keeps_a_curved_apex() {
    // The sheet's "loops" and "meandering" presets along its seed row's line, at its seeds and
    // more, by version 1 and by version 2 at every irregularity. A sine-generated bend turns
    // fastest at its apex; a flat top turns a fifth as much or less there. Version 2's bends may
    // turn sharper to one side of the apex, so each side of its apex is judged on its own: the
    // less turning one turns at least a tenth as much as the most turning stretch as long (its
    // flat top controls turn a thousandth: `a_flat_top_beside_a_sharp_shoulder_is_not_a_curved_apex`).
    let line = [GridPoint::new(0, 0), GridPoint::new(106 * Q, 0)];
    for ((amplitude, wavelength), (irregularity, recipe)) in [(10.0, 20.0), (9.0, 26.0)].into_iter().flat_map(|a| RECIPES.map(|r| (a, r))) {
        for seed in (1..=8).chain(11..=14) {
            let p = RiverPreset {
                amplitude: Mu(amplitude),
                wavelength: Mu(wavelength),
                mouth_width: Mu(5.0),
                taper: 0.6,
                jaggedness: 0.2,
                seed: Seed(seed),
                irregularity,
                recipe,
            };
            for (k, (centred, sides)) in apex_turning(&make(&line, Mouth::First, &p).centreline).into_iter().enumerate() {
                let (ratio, least) = if recipe == 1 { (centred, 0.4) } else { (sides, 0.1) };
                assert!(
                    ratio >= least,
                    "amplitude {amplitude}, irregularity {irregularity}, recipe {recipe}, seed {seed}: half-bend {k} turns {ratio:.2} as much at its apex as elsewhere (a flat top)"
                );
            }
        }
    }
}

/// The spread (standard deviation over mean) of `v`.
fn spread(v: &[f64]) -> f64 {
    let mean = v.iter().sum::<f64>() / v.len() as f64;
    (v.iter().map(|x| (x - mean) * (x - mean)).sum::<f64>() / v.len() as f64).sqrt() / mean
}

/// The means of each run of four consecutive values: what changes slowly along a river, the
/// changes from one bend to the next averaged out.
fn runs(v: &[f64]) -> Vec<f64> {
    v.windows(4).map(|w| w.iter().sum::<f64>() / 4.0).collect()
}

#[test]
fn irregular_bends_vary_more_along_the_river_than_version_1() {
    // Per preset, summed over seeds: the spread along a river of the half-bends' spacing and
    // reach, four bends at a time (a slow change, not one bend's), by version 1 and by version 2
    // at full irregularity.
    let line = [GridPoint::new(0, 0), GridPoint::new(600 * Q, 0)];
    for (amplitude, wavelength) in [(3.0, 40.0), (8.0, 30.0), (10.0, 20.0)] {
        let mut sums = [[0.0; 2]; 2];
        for (k, (irregularity, recipe)) in [(0.0, 1), (1.0, RECIPE_VERSION)].into_iter().enumerate() {
            for seed in 1..=8 {
                let p = RiverPreset {
                    amplitude: Mu(amplitude),
                    wavelength: Mu(wavelength),
                    mouth_width: Mu(2.0),
                    taper: 0.5,
                    jaggedness: 0.0,
                    seed: Seed(seed),
                    irregularity,
                    recipe,
                };
                let (spans, reaches) = half_bends(&make(&line, Mouth::First, &p));
                sums[k][0] += spread(&runs(&spans));
                sums[k][1] += spread(&runs(&reaches));
            }
        }
        let [[v1_spans, v1_reaches], [v2_spans, v2_reaches]] = sums;
        assert!(v2_spans > v1_spans, "amplitude {amplitude}: irregular bends are spaced no less evenly ({v2_spans:.2} against {v1_spans:.2})");
        assert!(v2_reaches > v1_reaches, "amplitude {amplitude}: irregular bends reach no less evenly ({v2_reaches:.2} against {v1_reaches:.2})");
    }
}

/// The turning (1 − cos of the angle) between the centreline's segments starting at vertices
/// `from` and `to`.
fn turning(c: &[[f64; 2]], from: usize, to: usize) -> f64 {
    let unit = |j: usize| {
        let d = [c[j + 1][0] - c[j][0], c[j + 1][1] - c[j][1]];
        let l = (d[0] * d[0] + d[1] * d[1]).sqrt();
        [d[0] / l, d[1] / l]
    };
    let (u, v) = (unit(from.min(c.len() - 2)), unit(to.min(c.len() - 2)));
    1.0 - (u[0] * v[0] + u[1] * v[1])
}

/// The half-bends of a river along a straight line that stand out from the river's others (the
/// eased ends left out): flat ones, reaching less than a fifth of the median reach (a straighter
/// stretch), and sharp ones, whose sharpest turn (the most turning over a tenth of a wavelength of
/// arc) is more than seven times the median's (a kink: (1 − cos) grows as the angle's square).
fn breaks(r: &River, wavelength: f64) -> (usize, usize) {
    let c: Vec<[f64; 2]> = r.centreline.iter().map(|g| [g.x as f64, g.y as f64]).collect();
    let crossings: Vec<usize> = (0..c.len() - 1).filter(|&j| (c[j][1] > 0.0) != (c[j + 1][1] > 0.0)).collect();
    let window = wavelength * Q as f64 / 10.0;
    let (mut reach, mut sharpest) = (Vec::new(), Vec::new());
    for w in crossings.windows(2).skip(1).take(crossings.len().saturating_sub(3)) {
        let (s, e) = (w[0] + 1, w[1]);
        reach.push((s..=e).map(|j| c[j][1].abs()).fold(0.0, f64::max));
        let most = (s..=e)
            .map(|a| {
                let (mut b, mut arc) = (a, 0.0);
                while b < e && arc < window {
                    let (dx, dy) = (c[b + 1][0] - c[b][0], c[b + 1][1] - c[b][1]);
                    arc += (dx * dx + dy * dy).sqrt();
                    b += 1;
                }
                turning(&c, a, b)
            })
            .fold(0.0, f64::max);
        sharpest.push(most);
    }
    let median = |v: &[f64]| {
        let mut v = v.to_vec();
        v.sort_by(f64::total_cmp);
        v[v.len() / 2]
    };
    let (mr, ms) = (median(&reach), median(&sharpest));
    (reach.iter().filter(|&&x| x < 0.2 * mr).count(), sharpest.iter().filter(|&&x| x > 7.0 * ms).count())
}

#[test]
fn kinks_and_straighter_stretches_come_with_irregularity() {
    // Summed over presets and seeds: none at irregularity 0 (as by version 1), more and more as
    // it rises.
    let line = [GridPoint::new(0, 0), GridPoint::new(400 * Q, 0)];
    let mut found = Vec::new();
    for (irregularity, recipe) in [(0.0, 1), (0.0, RECIPE_VERSION), (0.3, RECIPE_VERSION), (1.0, RECIPE_VERSION)] {
        let (mut flat, mut sharp) = (0, 0);
        for (amplitude, wavelength) in [(3.0, 40.0), (8.0, 30.0), (10.0, 20.0), (5.0, 25.0)] {
            for seed in 1..=10 {
                let p = RiverPreset {
                    amplitude: Mu(amplitude),
                    wavelength: Mu(wavelength),
                    mouth_width: Mu(2.0),
                    taper: 0.5,
                    jaggedness: 0.0,
                    seed: Seed(seed),
                    irregularity,
                    recipe,
                };
                let (f, s) = breaks(&make(&line, Mouth::First, &p), wavelength);
                flat += f;
                sharp += s;
            }
        }
        found.push((irregularity, recipe, flat, sharp));
    }
    let [v1, none, some, full] = found[..] else { panic!("four recipes") };
    assert!(v1.2 == 0 && v1.3 == 0 && none.2 == 0 && none.3 == 0, "breaks without irregularity: {found:?}");
    assert!(some.2 > 0 && some.3 > 0, "no straighter stretch or no kink at irregularity 0.3: {found:?}");
    assert!(full.2 > some.2 && full.3 > some.3, "no more breaks at full irregularity than at 0.3: {found:?}");
}

#[test]
fn irregular_rivers_have_rough_inlets() {
    // Straight rivers with smooth banks, so only the inlet's roughness moves a bank off the
    // profile: by version 2 at full irregularity the banks near the mouth stray from it, further
    // than at irregularity 0; beyond the inlet they stray no more than rounding onto the grid.
    let line = [GridPoint::new(0, 0), GridPoint::new(200 * Q, 0)];
    let inlet = (INLET_LENGTH * 8.0 + 30.0) * Q as f64;
    // The banks' mean distance from the profile, per vertex, near the mouth or beyond the inlet.
    let stray = |r: &River, near: bool| {
        let off: Vec<f64> = (0..r.left.len() - 1)
            .filter(|&i| ((r.centreline[i].x as f64) < inlet) == near)
            .map(|i| (bank_gap(r, i) - 2.0 * r.half_widths[i].0 as f64).abs())
            .collect();
        off.iter().sum::<f64>() / off.len() as f64
    };
    for seed in 1..=8 {
        let p = RiverPreset {
            amplitude: Mu(0.0),
            wavelength: Mu(30.0),
            mouth_width: Mu(8.0),
            taper: 0.5,
            jaggedness: 0.0,
            seed: Seed(seed),
            irregularity: 0.0,
            recipe: RECIPE_VERSION,
        };
        let (smooth, rough) = (make(&line, Mouth::First, &p), make(&line, Mouth::First, &RiverPreset { irregularity: 1.0, ..p }));
        assert!(stray(&rough, true) > stray(&smooth, true) + 0.1 * Q as f64, "seed {seed}: the inlet is no rougher at full irregularity");
        assert!(stray(&rough, false) <= 2.0, "seed {seed}: the inlet's roughness reaches past the inlet");
    }
}

/// A line along the x axis of half-bends of alternating side, each a flat top between two
/// shoulders: straight flanks at 60° that round into the top over `shoulder` samples, samples a
/// map unit apart along the axis. The top rises a quantum a sample to its highest point `gap`
/// samples before its far shoulder and falls a quantum a sample after it, so it is flat to the
/// eye and its apex lies `gap` samples from a sharp shoulder.
fn flat_topped(shoulder: i64, gap: i64) -> Vec<GridPoint> {
    let (flank, top, step, rise) = (10, 60, Q, 1774);
    let mut out = vec![GridPoint::new(0, 0)];
    let mut x = 0;
    for b in 0..8 {
        let side = if b % 2 == 0 { 1 } else { -1 };
        let mut y = 0;
        let mut push = |dy: i64, y: &mut i64| {
            x += step;
            *y += dy;
            out.push(GridPoint::new(x, side * *y));
        };
        for _ in 0..flank {
            push(rise, &mut y);
        }
        for k in 1..=shoulder {
            push(rise * (shoulder - k) / shoulder, &mut y);
        }
        for k in 0..top {
            push(if k < top - gap { 1 } else { -1 }, &mut y);
        }
        for k in 1..=shoulder {
            push(-rise * k / shoulder, &mut y);
        }
        while y > rise {
            push(-rise, &mut y);
        }
        push(-y - 1, &mut y);
    }
    out
}

#[test]
fn a_flat_top_beside_a_sharp_shoulder_is_not_a_curved_apex() {
    // The negative control of version 2's apex measure: flat tops whose apex lies a few samples
    // from a shoulder that turns over a few samples, or midway along them. The less turning side
    // of each apex turns next to nothing, however sharply the shoulder beside it turns.
    for shoulder in [1, 2, 4, 8] {
        for gap in [1, 2, 5, 30] {
            let bends = apex_turning(&flat_topped(shoulder, gap));
            assert!(bends.len() >= 4, "too few bends to judge: {}", bends.len());
            for (k, (_, sides)) in bends.into_iter().enumerate() {
                assert!(sides < 0.01, "shoulder {shoulder}, gap {gap}: flat top {k} passes as a curved apex ({sides:.3})");
            }
        }
    }
}
