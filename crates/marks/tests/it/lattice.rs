//! The incremental chain, the noise, the lattice samples and their store (P1 PR 3).

use std::collections::BTreeMap;

use fantasymapcraft_base::{Limits, Mu, Seed};
use fantasymapcraft_brush::{BrushError, Evaluator, IncrementalChain, OutTaper, Spine, capsule_depth};
use fantasymapcraft_brush_model::recipe::{DepositTerm, EdgeTerm, Lattice, Length, RoughStyle};
use fantasymapcraft_brush_model::{Device, Knot, Recipe, Ribbon};
use fantasymapcraft_marks::{
    EMPTY, Fractal, Frame, LatticeSeg, Look, NoiseKey, PAGE, PageKey, Pass, Purpose, SampleBudget, Sampler, band_weight, deepest_pass,
};

use crate::{Q, dry, knots, land_rough, line, ribbon, solid_rough, spiral, zigzag};

pub const ROOMY: SampleBudget = SampleBudget { max_pages: 4096, max_scratch_pages: 64, max_points_per_call: u32::MAX, max_index_entries: 1 << 24 };
pub const PAPER: Seed = Seed(11);

/// A ribbon without knots for `recipe` at `draw_scale`, with the lattice pitch the recipe gives it.
pub fn blank(recipe: &Recipe, draw_scale: f64) -> Ribbon {
    let mut r = ribbon(Vec::new(), draw_scale, Device::Pen);
    r.lattice_pitch = recipe.lattice_pitch(draw_scale).unwrap();
    r
}

pub fn sampler(recipe: &Recipe, draw_scale: f64, budget: SampleBudget) -> Sampler {
    let ribbon = blank(recipe, draw_scale);
    let evaluator = Evaluator::new(recipe, draw_scale, &ribbon.overrides, Mu(0.0)).unwrap();
    let spine = Spine::new(evaluator.tolerance(), 1 << 16, &Limits::default()).unwrap();
    Sampler::new(evaluator, spine, Look::new(recipe, &ribbon, PAPER).unwrap(), budget)
}

/// Sizes of consecutive pushes that add up to `n`, from a small generator seeded by `seed`.
fn splits(n: usize, seed: u64) -> Vec<usize> {
    let mut state = seed;
    let mut left = n;
    let mut out = Vec::new();
    while left > 0 {
        state = state.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        let take = (((state >> 33) % 5) as usize).min(left);
        out.push(take);
        left -= take;
    }
    out
}

type Samples = BTreeMap<(PageKey, usize), u32>;

/// Every stored stable value that is not empty, by page and index, as bits.
pub fn stable(s: &Sampler) -> Samples {
    s.store().pages().flat_map(|(key, page)| page.iter().enumerate().filter(|(_, v)| **v != EMPTY).map(move |(at, v)| ((key, at), v.to_bits()))).collect()
}

/// Feeds `knots` in pushes of the given sizes, each until nothing waits, then finishes; returns
/// the stable samples before the finish and the sampler after it.
fn feed(mut s: Sampler, knots: &[Knot], sizes: &[usize], taper: Option<&OutTaper<'_>>) -> (Samples, Sampler) {
    let mut rest = knots;
    for &n in sizes {
        let (now, later) = rest.split_at(n);
        rest = later;
        // The knots still to come stand in for the Hand's provisional knots.
        let mut frame = s.push(now, &later[..later.len().min(2)], taper).unwrap();
        while !frame.flat_body.is_empty() {
            frame = s.push(&[], &[], taper).unwrap();
            assert!(frame.points > 0 || !frame.sampled.is_empty(), "a call with a budget must go on with what waits");
            assert!(frame.points <= u64::from(s.budget().max_points_per_call), "a call computed more points than its budget");
        }
    }
    let before = stable(&s);
    // Every non-final call must consume work; cap calls by the admitted index and point work.
    let bound = s.budget().max_index_entries.saturating_add(u64::from(s.budget().max_pages).saturating_mul((PAGE * PAGE) as u64));
    let mut calls = 0_u64;
    loop {
        let frame = s.finish(taper).unwrap();
        if frame.flat_body.is_empty() {
            break;
        }
        calls += 1;
        assert!(calls <= bound, "sampler exceeded its admitted work without finishing");
        assert!(frame.points > 0 || !frame.sampled.is_empty(), "finishing sampler made no progress");
    }
    (before, s)
}

fn whole(recipe: &Recipe, knots: &[Knot]) -> Sampler {
    feed(sampler(recipe, 1.0, ROOMY), knots, &[knots.len()], None).1
}

/// The value of lattice point `(i, j)` straight from the definition: every segment, in order.
fn defined(s: &Sampler, i: i64, j: i64) -> Option<f32> {
    let h = f64::from(s.look().pitch());
    let p = [i as f64 * h, j as f64 * h];
    let reached = s.segments().iter().any(|seg| capsule_depth(&seg.capsule, p).0 >= -s.look().halo());
    reached.then(|| s.look().value(&deepest_pass(s.segments(), p).unwrap(), p))
}

/// The lattice indices around every stored page, with a page of margin.
fn around(s: &Sampler) -> impl Iterator<Item = (i64, i64)> {
    let keys: Vec<PageKey> = s.store().pages().map(|(k, _)| k).collect();
    let (x0, x1) = (keys.iter().map(|k| k.x).min().unwrap() - 1, keys.iter().map(|k| k.x).max().unwrap() + 1);
    let (y0, y1) = (keys.iter().map(|k| k.y).min().unwrap() - 1, keys.iter().map(|k| k.y).max().unwrap() + 1);
    let side = PAGE as i64;
    (i64::from(y0) * side..i64::from(y1 + 1) * side).flat_map(move |j| (i64::from(x0) * side..i64::from(x1 + 1) * side).map(move |i| (i, j)))
}

#[test]
fn one_long_segment_is_sampled_over_several_calls_within_the_budget() {
    // Two spans of 60 map units, each one straight chord: thousands of lattice points a segment.
    let knots = line(3, 60 * Q, |_| 50_000);
    let roomy = whole(&dry(), &knots);
    let budget = SampleBudget { max_points_per_call: 100, ..ROOMY };
    let mut s = sampler(&dry(), 1.0, budget);
    let mut frame = s.push(&knots, &[], None).unwrap();
    let (mut calls, mut resumed) = (1, 0);
    loop {
        assert!(frame.points <= 100, "a call computed {} points on a budget of 100", frame.points);
        if frame.flat_body.is_empty() {
            break;
        }
        let waiting = frame.flat_body.clone();
        frame = s.finish(None).unwrap();
        // The same segment is still first in line: the call stopped inside it.
        resumed += usize::from(frame.flat_body.start == waiting.start && s.chain().is_finished() && frame.newly_stable.is_empty());
        calls += 1;
    }
    assert!(resumed > 5 && calls > 8, "{resumed} calls went on inside a segment, of {calls}");
    assert!(stable(&s) == stable(&roomy), "the budget changed the samples");
    // A budget of nothing computes nothing and says so.
    let mut none = sampler(&dry(), 1.0, SampleBudget { max_points_per_call: 0, ..ROOMY });
    let frame = none.push(&knots, &[], None).and_then(|_| none.finish(None)).unwrap();
    assert!(frame.points == 0 && !frame.flat_body.is_empty() && none.store().page_count() == 0);
}

#[test]
fn a_tail_without_room_for_its_scratch_pages_is_flat_before_it_is_sampled() {
    let knots = zigzag(12);
    for max_scratch_pages in [0, 1] {
        // Provisional knots only, across a page border: nothing stable, a tail in several pages.
        let mut s = sampler(&dry(), 1.0, SampleBudget { max_scratch_pages, ..ROOMY });
        let frame = s.push(&[], &knots, None).unwrap();
        assert!(frame.tail_flat && frame.points == 0, "{max_scratch_pages} scratch pages: {frame:?}");
        assert_eq!(s.store().scratch_pages().count(), 0);
    }
    let mut s = sampler(&dry(), 1.0, ROOMY);
    let frame = s.push(&[], &knots, None).unwrap();
    assert!(!frame.tail_flat && frame.points > 0 && s.store().scratch_pages().count() > 1);
}

#[test]
fn an_out_taper_of_another_length_is_refused() {
    let recipe = solid_rough();
    let evaluator = Evaluator::new(&recipe, 1.0, &Default::default(), Mu(0.0)).unwrap();
    let mut chain = IncrementalChain::new(evaluator.clone(), Spine::new(evaluator.tolerance(), 1 << 16, &Limits::default()).unwrap());
    let factor = |_: Mu| 1.0;
    chain.push(&zigzag(10), Some(&OutTaper { length: Mu(4.0), factor: &factor })).unwrap();
    assert_eq!(chain.push(&[], Some(&OutTaper { length: Mu(5.0), factor: &factor })), Err(BrushError::TaperChanged));
    assert_eq!(chain.push(&[], None), Err(BrushError::TaperChanged));
}

#[test]
fn the_samples_do_not_depend_on_batching_or_budget() {
    let tight = SampleBudget { max_points_per_call: 150, ..ROOMY };
    for (name, recipe, knots) in [("solid rough spiral", solid_rough(), spiral(50, 2.2, 40.0 * Q as f64)), ("dry zigzag", dry(), zigzag(30))] {
        let (before, done) = feed(sampler(&recipe, 1.0, ROOMY), &knots, &[knots.len()], None);
        let after = stable(&done);
        assert!(!before.is_empty() && before.len() < after.len(), "{name}: pen-up adds the tail's samples");
        for seed in 1..5 {
            for budget in [ROOMY, tight] {
                let (b, s) = feed(sampler(&recipe, 1.0, budget), &knots, &splits(knots.len(), seed), None);
                assert!(b == before, "{name}: seed {seed}, {budget:?}: stable samples before pen-up");
                assert!(stable(&s) == after, "{name}: seed {seed}, {budget:?}: samples after pen-up");
            }
        }
    }
}

#[test]
fn a_tight_budget_leaves_the_newest_segments_flat_for_a_call() {
    let knots = zigzag(30);
    let mut s = sampler(&dry(), 1.0, SampleBudget { max_points_per_call: 150, ..ROOMY });
    let frame = s.push(&knots, &[], None).unwrap();
    assert!(!frame.flat_body.is_empty() && frame.tail_flat, "over budget: {frame:?}");
    assert_eq!(frame.sampled.end, frame.flat_body.start, "the oldest waiting segments are sampled first");
    assert_eq!(frame.flat_body.end, frame.newly_stable.end);
    assert_eq!(s.store().scratch_pages().count(), 0, "a flat tail has no scratch pages");
    let roomy = sampler(&dry(), 1.0, ROOMY).push(&knots, &[], None).unwrap();
    assert!(roomy.flat_body.is_empty() && !roomy.tail_flat && roomy.points > frame.points);
}

#[test]
fn every_sample_is_the_deepest_pass_of_the_whole_stroke_and_nothing_else_is_written() {
    for (name, recipe, knots) in [
        ("solid rough spiral", solid_rough(), spiral(50, 2.2, 40.0 * Q as f64)),
        ("dry zigzag", dry(), zigzag(24)),
        ("dry tap", dry(), zigzag(1)),
        ("dry, there and back", dry(), there_and_back()),
    ] {
        let s = whole(&recipe, &knots);
        let chain = crate::build(&ribbon(knots.clone(), 1.0, Device::Pen), &recipe, None).chain;
        let expected: Vec<LatticeSeg> = chain.vertices.windows(2).map(|w| LatticeSeg::between(&w[0], &w[1])).collect();
        if knots.len() > 1 {
            assert_eq!(s.segments(), expected, "{name}: the sampler's segments are the ribbon's chain");
        }
        let (mut inked, mut outside) = (0, 0);
        for (i, j) in around(&s) {
            match defined(&s, i, j) {
                Some(v) => {
                    assert_eq!(s.store().get(i, j).to_bits(), v.to_bits(), "{name}: ({i}, {j})");
                    inked += usize::from(v > 0.0);
                }
                None => {
                    assert_eq!(s.store().get(i, j), EMPTY, "{name}: ({i}, {j}) is outside every halo");
                    outside += 1;
                }
            }
        }
        assert!(inked > 5 && outside > 1000, "{name}: {inked} inked, {outside} outside");
    }
}

#[test]
fn only_points_a_newly_sampled_segment_reaches_change() {
    let knots = zigzag(40);
    let mut s = sampler(&dry(), 1.0, ROOMY);
    s.push(&knots[..20], &[], None).unwrap();
    let before = stable(&s);
    let frame = s.push(&knots[20..], &[], None).unwrap();
    let after = stable(&s);
    let h = f64::from(s.look().pitch());
    let new = &s.segments()[frame.sampled.clone()];
    let mut changed = 0;
    for (&(key, at), bits) in &after {
        if before.get(&(key, at)) != Some(bits) {
            let (x, y) = key.origin();
            let p = [(x + (at % PAGE) as i64) as f64 * h, (y + (at / PAGE) as i64) as f64 * h];
            assert!(new.iter().any(|seg| capsule_depth(&seg.capsule, p).0 >= -s.look().halo()), "a point far from the new segments changed");
            changed += 1;
        }
    }
    assert!(changed > 100 && before.keys().all(|k| after.contains_key(k)));
    // Far behind the pen the samples are final.
    let behind = |samples: &Samples| samples.iter().filter(|((key, _), _)| key.x < 1).map(|(k, v)| (*k, *v)).collect::<Samples>();
    assert!(!behind(&before).is_empty() && behind(&before) == behind(&after));
}

/// A straight stroke that returns along itself: 0 → 120 → 0 map units, at one pressure.
fn there_and_back() -> Vec<Knot> {
    let out: Vec<(i64, i64)> = (0..=12).map(|i| (i * 10 * Q, 0)).collect();
    let back = out.iter().rev().skip(1).copied();
    knots(&out.iter().copied().chain(back).collect::<Vec<_>>(), |_| 50_000)
}

#[test]
fn of_two_passes_of_equal_depth_the_later_one_is_read() {
    // Two crossing segments of one radius: their crossing is equally deep in both.
    let seg = |a: [f64; 2], b: [f64; 2], u: f64| LatticeSeg {
        capsule: fantasymapcraft_brush::TaperedSeg { a, b, r0: 300.0, r1: 300.0 },
        u: [u, u + 2000.0],
        load: [1.0; 2],
        roughness: [1.0; 2],
    };
    let (first, second) = (seg([-1000.0, 0.0], [1000.0, 0.0], 0.0), seg([0.0, -1000.0], [0.0, 1000.0], 5000.0));
    assert_eq!(deepest_pass(&[first, second], [0.0, 0.0]).unwrap().u, 6000.0);
    assert_eq!(deepest_pass(&[second, first], [0.0, 0.0]).unwrap().u, 1000.0);

    // In a stroke: on the centre line of a stroke that returns along itself both passes are
    // equally deep, and the brush has run drier by the second.
    let recipe =
        Recipe { edge: Vec::new(), deposit: dry().deposit.map(|d| fantasymapcraft_brush_model::recipe::Deposit { terms: vec![RUN_DRY], ..d }), ..dry() };
    let knots = there_and_back();
    let (once, twice) = (whole(&recipe, &knots[..13]), whole(&recipe, &knots));
    let i = 60 * Q / i64::from(once.look().pitch());
    let (first, second) = (once.store().get(i, 0), twice.store().get(i, 0));
    assert!(first > 0.0 && second < first, "the later pass is read: {first} then {second}");
}

/// A test-local tapered-capsule depth and its maximiser `s*`, from the definition in `brush`'s
/// capsule docs (not `capsule_depth`): the disc swept along the segment, one end disc containing
/// the other when the slope of the radius reaches 1.
fn oracle_depth(seg: &LatticeSeg, p: [f64; 2]) -> (f64, f64) {
    let c = &seg.capsule;
    let (dx, dy) = (c.b[0] - c.a[0], c.b[1] - c.a[1]);
    let len = (dx * dx + dy * dy).sqrt();
    let dist = |q: [f64; 2]| ((p[0] - q[0]) * (p[0] - q[0]) + (p[1] - q[1]) * (p[1] - q[1])).sqrt();
    if len <= 0.0 || len.is_nan() {
        return (c.r0.max(c.r1) - dist(c.a), 0.0);
    }
    let k = (c.r1 - c.r0) / len;
    if k.abs() >= 1.0 {
        let (from_a, from_b) = (c.r0 - dist(c.a), c.r1 - dist(c.b));
        return if from_b >= from_a { (from_b, len) } else { (from_a, 0.0) };
    }
    let (ex, ey) = (dx / len, dy / len);
    let (x, y) = ((p[0] - c.a[0]) * ex + (p[1] - c.a[1]) * ey, ((p[0] - c.a[0]) * ey - (p[1] - c.a[1]) * ex).abs());
    let s = (x + k * y / ((1.0 - k) * (1.0 + k)).sqrt()).clamp(0.0, len);
    (c.r0 + k * s - ((x - s) * (x - s) + y * y).sqrt(), s)
}

/// The deepest pass at `p` rebuilt here segment by segment (the later of equal depths), with the
/// pass's interpolated values from their definitions, never `deepest_pass`. The returned flag
/// says an earlier segment tied the winner's depth.
fn oracle_pass(segments: &[LatticeSeg], p: [f64; 2]) -> Option<(Pass, bool)> {
    let lerp = |ends: [f64; 2], f: f64| ends[0] + (ends[1] - ends[0]) * f;
    let mut best: Option<(usize, f64, f64)> = None;
    let mut tied = false;
    for (n, seg) in segments.iter().enumerate() {
        let (depth, s) = oracle_depth(seg, p);
        if depth.is_nan() {
            continue;
        }
        match best {
            None => best = Some((n, depth, s)),
            Some((_, deepest, _)) if depth > deepest => {
                best = Some((n, depth, s));
                tied = false;
            }
            Some((_, deepest, _)) if depth == deepest => {
                best = Some((n, depth, s));
                tied = true;
            }
            Some(_) => {}
        }
    }
    best.map(|(n, depth, s)| {
        let seg = &segments[n];
        let c = &seg.capsule;
        let (dx, dy) = (c.b[0] - c.a[0], c.b[1] - c.a[1]);
        let len = (dx * dx + dy * dy).sqrt();
        let (ex, ey, f) = if len > 0.0 { (dx / len, dy / len, s / len) } else { (1.0, 0.0, 0.0) };
        let radius = lerp([c.r0, c.r1], f);
        let across = ex * (p[1] - c.a[1]) - ey * (p[0] - c.a[0]);
        (
            Pass {
                depth,
                u: lerp(seg.u, f),
                t: if radius > 0.0 { across / radius } else { 0.0 },
                radius,
                load: lerp(seg.load, f),
                roughness: lerp(seg.roughness, f),
            },
            tied,
        )
    })
}

/// Original synthetic geometry: a ten-unit segment whose radius rises from 2 to 8.
/// At (x, ±4), the maximum is at x + 3: the centre-to-query triangle is 3-4-5,
/// so the distance derivative is 3/5, exactly the radius slope. Concavity makes this
/// stationary point the global maximum. These chosen x values keep it off both caps.
/// Rotating by a quarter turn checks the transverse convention without recomputing a cross
/// product. Distinct attributes identify the selected pass, including the later equal-depth one.
fn check_analytic_passes() {
    use fantasymapcraft_brush::TaperedSeg;

    for vertical in [false, true] {
        let rotate = |[x, y]: [f64; 2]| if vertical { [-y, x] } else { [x, y] };
        let winner = LatticeSeg {
            capsule: TaperedSeg { a: rotate([0.0, 0.0]), b: rotate([10.0, 0.0]), r0: 2.0, r1: 8.0 },
            u: [10.0, 30.0],
            load: [0.2, 0.8],
            roughness: [0.9, 0.4],
        };
        let earlier = LatticeSeg { u: [100.0, 200.0], load: [0.0, 0.0], roughness: [0.0, 0.0], ..winner };
        let shallower = LatticeSeg { capsule: TaperedSeg { r0: 1.0, r1: 7.0, ..winner.capsule }, ..earlier };
        for x in [0.0, 2.0, 4.0] {
            for side in [-1.0, 1.0] {
                let p = rotate([x, side * 4.0]);
                let fraction = (x + 3.0) / 10.0;
                let radius = 2.0 + 6.0 * fraction;
                let expected = [radius - 5.0, 10.0 + 20.0 * fraction, side * 4.0 / radius, radius, 0.2 + 0.6 * fraction, 0.9 - 0.5 * fraction];
                for segments in [[winner, shallower, shallower], [shallower, winner, shallower], [earlier, shallower, winner]] {
                    let actual = deepest_pass(&segments, p).unwrap();
                    for (field, (got, want)) in
                        [actual.depth, actual.u, actual.t, actual.radius, actual.load, actual.roughness].into_iter().zip(expected).enumerate()
                    {
                        // Coordinates and attributes are O(100); 1e-12 permits floating-point
                        // rounding of the 3-4-5 solution, far below a geometric change.
                        assert!((got - want).abs() < 1e-12, "vertical={vertical}, p={p:?}, field={field}: {got} != {want}");
                    }
                }
            }
        }
    }
}

/// Every stored sample equals the look of a test-local deepest-pass oracle over all the stroke's
/// segments (ties to the later segment), and nothing outside every halo is written. The oracle
/// mirrors the closed-form depth and interpolation formulas; the analytic cases above check
/// pass selection and interpolation independently before this separate stored-sample check.
#[test]
fn every_sample_matches_a_test_local_deepest_pass_oracle() {
    check_analytic_passes();
    let (mut inked, mut outside, mut ties) = (0, 0, 0);
    for (name, recipe, knots) in [
        ("dry spiral", dry(), spiral(50, 2.2, 40.0 * Q as f64)),
        ("solid rough zigzag", solid_rough(), zigzag(24)),
        ("dry, there and back", dry(), there_and_back()),
    ] {
        let s = whole(&recipe, &knots);
        let h = f64::from(s.look().pitch());
        for (i, j) in around(&s) {
            let p = [i as f64 * h, j as f64 * h];
            let expected = match oracle_pass(s.segments(), p) {
                Some((pass, tied)) if pass.depth >= -s.look().halo() => {
                    ties += usize::from(tied);
                    inked += usize::from(s.look().value(&pass, p) > 0.0);
                    s.look().value(&pass, p)
                }
                _ => {
                    outside += 1;
                    EMPTY
                }
            };
            assert_eq!(s.store().get(i, j).to_bits(), expected.to_bits(), "{name}: ({i}, {j})");
        }
    }
    assert!(inked > 100 && outside > 1000 && ties > 0, "{inked} inked, {outside} outside, {ties} tied passes");
}

const RUN_DRY: DepositTerm = DepositTerm::RunDry { length: Length::Px(600.0) };

#[test]
fn the_band_limit_removes_octaves_finer_than_four_cells() {
    let key = NoiseKey::new(Seed(3), Purpose::Edge);
    let fractal = |pitch: f64| Fractal::new(key, 64.0, 4, RoughStyle::Ragged, pitch);
    // Octave k has cells of 64 / 2ᵏ and wavelength twice that: 128, 64, 32, 16.
    let fine = fractal(1.0);
    assert!((0..4).all(|k| fine.octave_share(k) > 0.0));
    let coarse = fractal(9.0); // 4h = 36: the last two octaves are under it
    assert!(coarse.octave_share(0) > 0.0 && coarse.octave_share(1) > 0.0);
    assert_eq!((coarse.octave_share(2), coarse.octave_share(3)), (0.0, 0.0));
    // What is left is the first two octaves alone: a sum of two octaves with the same shares.
    let two = Fractal::new(key, 64.0, 2, RoughStyle::Ragged, 9.0);
    let scale = coarse.octave_share(0) / two.octave_share(0);
    let silent = fractal(40.0);
    assert!(silent.is_silent());
    let mut differs = false;
    for n in 0..400 {
        let (x, y) = (n as f64 * 7.3 - 900.0, n as f64 * -3.1 + 55.0);
        assert!((coarse.at(x, y) - scale * two.at(x, y)).abs() < 1e-12);
        assert_eq!(silent.at(x, y), 0.0);
        assert!((-1.0..=1.0).contains(&fine.at(x, y)));
        differs |= fine.at(x, y) != coarse.at(x, y);
    }
    assert!(differs);
    assert!(band_weight(4.0, 1.0) == 0.0 && band_weight(8.0, 1.0) == 1.0 && band_weight(5.0, 1.0) < band_weight(7.0, 1.0));
}

#[test]
fn noise_is_seeded_per_purpose_and_continuous() {
    let key = NoiseKey::new(Seed(3), Purpose::Edge);
    for other in [NoiseKey::new(Seed(4), Purpose::Edge), NoiseKey::new(Seed(3), Purpose::Tooth)] {
        assert!((0..50).any(|n| key.value(0, n as f64 * 0.37, 1.5) != other.value(0, n as f64 * 0.37, 1.5)));
    }
    // Across a cell border the value moves by little: the cells share their corners.
    for n in -20..20 {
        let x = f64::from(n);
        assert!((key.value(0, x - 1e-9, 0.3) - key.value(0, x + 1e-9, 0.3)).abs() < 1e-6, "at x = {x}");
        assert!((key.value(0, 0.3, x - 1e-9) - key.value(0, 0.3, x + 1e-9)).abs() < 1e-6, "at y = {x}");
    }
    assert_eq!(key.value(0, f64::NAN, 0.0), 0.0);
}

/// Every pair of purposes of one seed is a different field: distinct keys, and values that differ
/// somewhere (a purpose added or merged with another would repeat its pattern).
#[test]
fn noise_seeding_differs_for_every_pair_of_purposes() {
    let purposes = [Purpose::Edge, Purpose::Tooth, Purpose::Bristles, Purpose::RegionEdge];
    let points: Vec<(u32, f64, f64)> = (0..240).map(|n| ((n % 3) as u32, n as f64 * 0.371 - 40.0, f64::from((n * 37) % 29) - 14.0 + n as f64 * 0.11)).collect();
    for seed in [3_u64, 999] {
        let keys: Vec<NoiseKey> = purposes.iter().map(|&p| NoiseKey::new(Seed(seed), p)).collect();
        for (a, &key) in keys.iter().enumerate() {
            for &other in &keys[a + 1..] {
                assert_ne!(key.bits(), other.bits(), "seed {seed}: two purposes share a key");
                assert!(
                    points.iter().any(|&(oct, x, y)| key.value(oct, x, y) != other.value(oct, x, y)),
                    "seed {seed}: two purposes are the same field everywhere sampled"
                );
            }
        }
    }
}

#[test]
fn a_brush_runs_dry_along_the_stroke_and_never_fills_again() {
    let recipe =
        Recipe { edge: Vec::new(), deposit: dry().deposit.map(|d| fantasymapcraft_brush_model::recipe::Deposit { terms: vec![RUN_DRY], ..d }), ..dry() };
    let s = whole(&recipe, &line(60, 8 * Q, |_| 50_000));
    let h = i64::from(s.look().pitch());
    // Along the centre line, clear of both ends: the value is the ink.
    let along: Vec<f32> = (30 * Q / h..430 * Q / h).map(|i| s.store().get(i, 0)).collect();
    assert!(along.windows(2).all(|w| w[1] <= w[0]), "the ink rose along the stroke");
    assert!(along[0] > *along.last().unwrap() && *along.last().unwrap() > 0.0);
    let look = s.look();
    assert!(look.run_dry(0.0) == 1.0 && look.run_dry(1e9) == 0.0);
}

#[test]
fn bristles_streak_the_ink_across_the_stroke() {
    // Enough cells across for the lattice to hold four bristles.
    let with = |terms: Vec<DepositTerm>| Recipe {
        lattice: Some(Lattice { cells_across: 64 }),
        edge: Vec::new(),
        deposit: dry().deposit.map(|d| fantasymapcraft_brush_model::recipe::Deposit { terms, ..d }),
        ..dry()
    };
    let knots = line(20, 8 * Q, |_| 50_000);
    let streaked = whole(&with(vec![DepositTerm::Bristles { count: 4, wander: 0.0 }]), &knots);
    let plain = whole(&with(Vec::new()), &knots);
    let h = i64::from(streaked.look().pitch());
    let across = |s: &Sampler, i: i64| (-4 * Q / h..4 * Q / h).map(|j| s.store().get(i, j)).collect::<Vec<f32>>();
    let (a, b) = (across(&streaked, 60 * Q / h), across(&streaked, 100 * Q / h));
    assert!(a.iter().any(|v| *v != a[0]), "bristles vary across the stroke");
    assert_eq!(a, b, "without wander a streak keeps its strength along the stroke");
    let flat = across(&plain, 60 * Q / h);
    assert!(flat.iter().all(|v| *v == flat[0]), "without bristles the ink is even across the stroke");
    assert!(a.iter().all(|v| *v <= 1.0 && *v > 0.0));
    // With wander the streaks change along the stroke.
    let wandering = whole(&with(vec![DepositTerm::Bristles { count: 4, wander: 1.0 }]), &knots);
    assert_ne!(across(&wandering, 60 * Q / h), across(&wandering, 100 * Q / h));
}

#[test]
fn the_tooth_is_the_papers_and_breaks_a_dry_brush_more_than_a_full_one() {
    let recipe = |strength: f64| Recipe {
        lattice: Some(Lattice { cells_across: 64 }),
        edge: Vec::new(),
        deposit: dry()
            .deposit
            .map(|d| fantasymapcraft_brush_model::recipe::Deposit { terms: vec![DepositTerm::Tooth { strength, scale: Length::Px(3.0) }], ..d }),
        ..dry()
    };
    let centre = |recipe: &Recipe, pressure: u16| {
        let s = whole(recipe, &line(20, 8 * Q, move |_| pressure));
        let h = i64::from(s.look().pitch());
        (40 * Q / h..110 * Q / h).map(|i| s.store().get(i, 0)).collect::<Vec<f32>>()
    };
    let (light, full, none) = (centre(&recipe(0.6), 20_000), centre(&recipe(0.6), 65_535), centre(&recipe(0.0), 20_000));
    assert!(full.iter().all(|v| *v == 1.0), "a full brush covers the tooth");
    assert!(light.iter().zip(&none).all(|(l, n)| l <= n) && light.iter().zip(&none).any(|(l, n)| l < n), "the tooth only takes ink away");
    assert!(light.iter().any(|v| *v != light[0]));
    // Another paper, another grain; the ribbon's seed does not move it.
    let ribbon = blank(&recipe(0.6), 1.0);
    let at = |paper: u64, seed: u64| Look::new(&recipe(0.6), &Ribbon { seed: Seed(seed), ..ribbon.clone() }, Seed(paper)).unwrap().tooth([5000.0, 900.0]);
    assert!(at(11, 7) == at(11, 8) && at(11, 7) != at(12, 7));
}

#[test]
fn every_level_lies_inside_the_rough_silhouette() {
    let knots = spiral(40, 1.6, 40.0 * Q as f64);
    let rough = Recipe { lattice: Some(Lattice { cells_across: 40 }), ..dry() };
    let deposit = whole(&rough, &knots);
    let silhouette = whole(&Recipe { deposit: None, ..rough.clone() }, &knots);
    let levels = deposit.look().levels();
    assert!(levels.iter().all(|(threshold, _)| *threshold > 0.0));
    let (mut lower, mut inside) = (0, 0);
    for (i, j) in around(&silhouette) {
        // Bilinear interpolation never exceeds its corners, so the relation at the lattice points
        // carries to the reconstruction: {deposit ≥ threshold} ⊆ {silhouette ≥ threshold} ⊆ {silhouette > 0}.
        let (d, s) = (deposit.store().get(i, j), silhouette.store().get(i, j));
        assert!(d <= s, "({i}, {j}): the deposit {d} is above the silhouette {s}");
        lower += usize::from(d < s);
        inside += usize::from(d >= levels[0].0);
    }
    assert!(lower > 100 && inside > 100);

    // Solid rough: the silhouette stays within the amplitude of the smooth body.
    let s = whole(&solid_rough(), &knots);
    let (h, amp) = (f64::from(s.look().pitch()), s.look().amp());
    let (mut pushed_out, mut pulled_in) = (0, 0);
    for (i, j) in around(&s) {
        let p = [i as f64 * h, j as f64 * h];
        let depth = s.segments().iter().map(|seg| capsule_depth(&seg.capsule, p).0).fold(f64::NEG_INFINITY, f64::max);
        let inked = s.store().get(i, j) > 0.0;
        assert!(if inked { depth > -amp } else { depth <= amp }, "({i}, {j}): depth {depth}, inked {inked}");
        pushed_out += usize::from(inked && depth < 0.0);
        pulled_in += usize::from(!inked && depth > 0.0);
    }
    assert!(amp > 0.0 && pushed_out > 5 && pulled_in > 5, "the edge is rough: {pushed_out} out, {pulled_in} in");
}

#[test]
fn pages_stay_within_the_limit_or_the_call_is_refused() {
    let knots = line(60, 8 * Q, |_| 50_000);
    for max_pages in [1, 5] {
        let mut s = sampler(&dry(), 1.0, SampleBudget { max_pages, ..ROOMY });
        let mut refused = false;
        for chunk in knots.chunks(4) {
            let before = stable(&s);
            match s.push(chunk, &[], None) {
                Ok(_) => assert!(!refused, "a refused stroke stays refused"),
                Err(e) => {
                    assert_eq!(e, BrushError::TooManyPages { cap: max_pages });
                    assert!(stable(&s) == before, "a refused call wrote nothing");
                    refused = true;
                }
            }
            assert!(s.store().page_count() <= max_pages as usize);
        }
        assert!(refused && (max_pages == 1 || s.store().page_count() > 0), "{max_pages}: {refused} {}", s.store().page_count());
    }
    // One step of a stroke larger than the whole store: refused before any point is visited.
    let mut s = sampler(&dry(), 1.0, SampleBudget { max_pages: 2, ..ROOMY });
    let far = knots_far_apart();
    assert_eq!(s.push(&far, &[], None).and_then(|_| s.finish(None)), Err(BrushError::TooManyCells { cap: 2 * 4096 }));
}

fn knots_far_apart() -> Vec<Knot> {
    knots(&[(0, 0), (400_000 * Q, 0), (800_000 * Q, 0)], |_| 50_000)
}

#[test]
fn a_page_is_dirty_exactly_when_a_value_in_it_changed_and_scratch_pages_never_are() {
    let knots = zigzag(40);
    let mut s = sampler(&dry(), 1.0, ROOMY);
    // Provisional knots alone: scratch pages, nothing stable, nothing dirty.
    s.push(&[], &knots[..6], None).unwrap();
    assert!(s.store().scratch_pages().count() > 0 && s.store().page_count() == 0 && !s.store().has_dirty());
    let pages = |s: &Sampler| s.store().pages().map(|(k, p)| (k, p.to_vec())).collect::<BTreeMap<_, _>>();
    let mut seen = 0;
    for chunk in knots.chunks(5) {
        let before = pages(&s);
        s.push(chunk, &[], None).unwrap();
        let after = pages(&s);
        let changed: Vec<PageKey> = after.iter().filter(|(k, p)| before.get(k) != Some(p)).map(|(k, _)| *k).collect();
        assert_eq!(s.store_mut().drain_dirty(), changed);
        assert!(!s.store().has_dirty());
        seen += changed.len();
        // The scratch pages are whole: where the tail does not reach they show the stable values.
        for (key, page) in s.store().scratch_pages() {
            let (x, y) = key.origin();
            assert!(page.iter().enumerate().all(|(at, v)| *v == s.store().shown(x + (at % PAGE) as i64, y + (at / PAGE) as i64)));
        }
    }
    assert!(seen > 3);
    // The tail's samples differ from the stable ones somewhere, and pen-up empties the scratch set.
    assert!(around(&s).any(|(i, j)| s.store().shown(i, j) != s.store().get(i, j)));
    s.finish(None).unwrap();
    assert_eq!(s.store().scratch_pages().count(), 0);
}

#[test]
fn looks_that_are_not_lattice_looks_are_refused() {
    let look = |recipe: &Recipe, pitch: u32| Look::new(recipe, &Ribbon { lattice_pitch: pitch, ..blank(&solid_rough(), 1.0) }, PAPER);
    assert_eq!(look(&land_rough(), 900).unwrap_err(), BrushError::NotALatticeLook);
    assert_eq!(look(&solid_rough(), 0).unwrap_err(), BrushError::NoLattice);
    let feather = EdgeTerm::Feather { width: Length::Px(4.0), bands: 3, falloff: 1.0 };
    assert!(matches!(look(&Recipe { edge: vec![feather], ..solid_rough() }, 900), Err(BrushError::UnsupportedTerm(_))));
    let twice = Recipe { edge: [solid_rough().edge, dry().edge].concat(), ..solid_rough() };
    assert!(matches!(look(&twice, 900), Err(BrushError::UnsupportedTerm(_))));
    let mut two_teeth = dry();
    two_teeth.deposit.as_mut().unwrap().terms.push(DepositTerm::Tooth { strength: 0.1, scale: Length::Px(9.0) });
    assert!(matches!(look(&two_teeth, 900), Err(BrushError::UnsupportedTerm(_))));
}

/// A sampler's frame for tests elsewhere.
pub fn all_at_once(recipe: &Recipe, draw_scale: f64, knots: &[Knot], taper: Option<&OutTaper<'_>>) -> (Frame, Sampler) {
    let mut s = sampler(recipe, draw_scale, ROOMY);
    s.push(knots, &[], taper).unwrap();
    let frame = s.finish(taper).unwrap();
    (frame, s)
}
