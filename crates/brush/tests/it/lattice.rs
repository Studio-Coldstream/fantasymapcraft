//! The incremental chain (P1 PR 3): the same chain as the evaluator's, however the knots arrive.

use fantasymapcraft_base::{Limits, Mu};
use fantasymapcraft_brush::{BrushError, Evaluator, IncrementalChain, OutTaper, Spine};
use fantasymapcraft_brush_model::Knot;

use crate::{Q, dry, spiral, zigzag};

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

#[test]
fn the_incremental_chain_is_the_evaluators_chain_after_every_push() {
    let factor = |d: Mu| d.0 / 6.0;
    let taper = OutTaper { length: Mu(6.0), factor: &factor };
    for (name, knots, taper) in [("zigzag", zigzag(40), None), ("spiral, out-taper", spiral(60, 2.2, 70.0 * Q as f64), Some(&taper)), ("tap", zigzag(1), None)]
    {
        for seed in 1..6 {
            let recipe = dry();
            let evaluator = Evaluator::new(&recipe, 1.0, &Default::default(), Mu(0.0)).unwrap();
            let fresh = || Spine::new(evaluator.tolerance(), 1 << 16, &Limits::default()).unwrap();
            let mut chain = IncrementalChain::new(evaluator.clone(), fresh());
            let (mut fed, mut stable_before) = (0, Vec::new());
            let mut next_stable = 0;
            for n in splits(knots.len(), seed) {
                let newly = chain.push(&knots[fed..fed + n], taper).unwrap();
                fed += n;
                assert_eq!(newly.start, next_stable, "{name}: the newly stable segments follow the earlier ones");
                next_stable = newly.end;
                let provisional = &knots[fed..knots.len().min(fed + 3)];
                let mut finals = fresh();
                finals.push(&knots[..fed]).unwrap();
                let mut with_provisional = finals.clone();
                with_provisional.push(provisional).unwrap();
                let got = chain.chain(provisional, taper).unwrap();
                assert_eq!(bits(&got.vertices), bits(&evaluator.chain(&with_provisional, taper).unwrap().vertices), "{name}: {fed} knots, seed {seed}");
                assert_eq!(got.stable_segments, evaluator.chain(&finals, taper).unwrap().stable_segments, "{name}: stable segments");
                assert_eq!(chain.stable_segments(), next_stable);
                assert!(chain.stable_vertices().starts_with(&stable_before), "{name}: a stable vertex changed");
                stable_before = chain.stable_vertices().to_vec();
            }
            chain.finish(taper).unwrap();
            let mut all = fresh();
            all.push(&knots).unwrap();
            assert_eq!(bits(chain.stable_vertices()), bits(&evaluator.chain(&all, taper).unwrap().vertices), "{name}: after pen-up");
            assert_eq!(chain.push(&knots[..1], taper), Err(BrushError::StrokeFinished));
        }
    }
}

/// Chain vertices as bit patterns, so `-0.0`, `0.0` and NaN payloads cannot hide a difference.
fn bits(vertices: &[fantasymapcraft_brush::ChainVertex]) -> Vec<[u64; 10]> {
    let b = f64::to_bits;
    vertices
        .iter()
        .map(|v| [v.pos.x as u64, v.pos.y as u64, b(v.u), b(v.t_ms), b(v.pressure), b(v.speed), b(v.size), b(v.load), b(v.roughness), b(v.radius)])
        .collect()
}

#[test]
fn the_incremental_chain_follows_the_evaluator_through_awkward_knots_and_refusals() {
    let recipe = dry();
    let evaluator = Evaluator::new(&recipe, 1.0, &Default::default(), Mu(0.0)).unwrap();
    let knot = |x: i64, y: i64, u: i64, pressure: u16| Knot { x: x * Q, y: y * Q, u, dt_ms: 0, pressure, tilt_x: 0, tilt_y: 0, twist: 0, speed: 0 };
    let walk = |u: &dyn Fn(i64) -> i64| -> Vec<Knot> {
        // Every third knot repeats the position before it; one position is revisited later.
        (0..40i64).map(|i| knot((i - i % 3) * 7 % 90, (i / 3) * 5 % 40, u(i), (i * 1600) as u16)).collect()
    };
    let cases: [(&str, Vec<Knot>, u32); 6] = [
        ("repeated positions", walk(&|i| i * 6 * Q), 1 << 16),
        ("one u for every knot", walk(&|_| 0), 1 << 16),
        ("u in steps and plateaus", walk(&|i| (i / 4) * 30 * Q), 1 << 16),
        ("u at the top of its range", walk(&|i| i64::MAX - (40 - i) * 6 * Q), 1 << 16),
        ("u far beyond what f64 holds exactly", walk(&|i| (1 << 60) + i), 1 << 16),
        ("a spine one point short of its budget", zigzag(40), 37),
    ];
    for (name, knots, max_points) in cases {
        let fresh = || Spine::new(evaluator.tolerance(), max_points, &Limits::default()).unwrap();
        for seed in 1..5 {
            let mut chain = IncrementalChain::new(evaluator.clone(), fresh());
            let (mut finals, mut fed, mut refusals) = (fresh(), 0, 0);
            for n in splits(knots.len(), seed) {
                let batch = &knots[fed..fed + n];
                fed += n;
                let stable = chain.stable_vertices().to_vec();
                // The two take the same knots or refuse the same batch, and a refusal changes nothing.
                let pushed = finals.push(batch);
                assert_eq!(chain.push(batch, None).map(|_| ()), pushed, "{name}: {fed} knots, seed {seed}");
                refusals += usize::from(pushed.is_err());
                if pushed.is_err() {
                    assert_eq!(bits(chain.stable_vertices()), bits(&stable), "{name}: a refused push changed the chain");
                }
                // The whole chain, or the refusal of a last span that passes the point budget.
                let whole = |c: fantasymapcraft_brush::Chain| (bits(&c.vertices), c.stable_segments);
                assert_eq!(chain.chain(&[], None).map(whole), evaluator.chain(&finals, None).map(whole), "{name}: {fed} knots, seed {seed}");
                let provisional = &knots[fed..knots.len().min(fed + 2)];
                let mut with = finals.clone();
                let expected = with.push(provisional).and_then(|()| evaluator.chain(&with, None)).map(|c| bits(&c.vertices));
                assert_eq!(chain.chain(provisional, None).map(|c| bits(&c.vertices)), expected, "{name}: {fed} knots, seed {seed}, with provisional knots");
            }
            assert_eq!(refusals > 0, max_points < 1 << 16, "{name}: refusals");
            // Pen-up gives the whole chain, or is refused as the whole chain is and stays open.
            let finished = chain.finish(None).map(|_| bits(chain.stable_vertices()));
            assert_eq!(finished, evaluator.chain(&finals, None).map(|c| bits(&c.vertices)), "{name}: after pen-up");
            assert_eq!(chain.is_finished(), finished.is_ok());
        }
    }
}

/// A refused `push_with_tail` (its provisional knots refused after its final knots were pushed)
/// leaves the spine, the stable vertices and the stored out-taper length as they were.
#[test]
fn a_refused_push_with_tail_leaves_the_spine_and_chain_unchanged() {
    let recipe = dry();
    let evaluator = Evaluator::new(&recipe, 1.0, &Default::default(), Mu(0.0)).unwrap();
    let fresh = || Spine::new(evaluator.tolerance(), 1 << 16, &Limits::default()).unwrap();
    let knots = zigzag(16);
    // A provisional knot behind the finals in `u`: the tail refuses it.
    let backwards = |after: &Knot| Knot { u: 0, x: after.x + 50 * Q, y: after.y, ..*after };

    let mut chain = IncrementalChain::new(evaluator.clone(), fresh());
    chain.push(&knots[..8], None).unwrap();
    let spine = chain.spine();
    let (defined, points, end, count) = (spine.defined_points().to_vec(), spine.points().unwrap(), spine.end().copied(), spine.knot_count());
    let (stable, segments) = (bits(chain.stable_vertices()), chain.stable_segments());
    assert!(chain.push_with_tail(&knots[8..10], &[backwards(&knots[9])], None).is_err(), "the provisional knots refuse");
    let spine = chain.spine();
    assert_eq!(spine.defined_points(), defined.as_slice(), "defined spans unchanged");
    assert_eq!(spine.points().unwrap(), points, "spine unchanged");
    assert_eq!((spine.end().copied(), spine.knot_count()), (end, count), "spine end unchanged");
    assert_eq!(bits(chain.stable_vertices()), stable, "stable vertices unchanged");
    assert_eq!(chain.stable_segments(), segments, "stable segments unchanged");

    // The refused call's out-taper length does not stick either: a fresh chain refused with one
    // length still takes another afterwards.
    let factor = |d: Mu| d.0 / 8.0;
    let long = OutTaper { length: Mu(8.0), factor: &factor };
    let short = OutTaper { length: Mu(6.0), factor: &factor };
    // A refused tail must also preserve a length established by an earlier successful push.
    let mut established = IncrementalChain::new(evaluator.clone(), fresh());
    established.push(&knots[..8], Some(&long)).unwrap();
    assert!(established.push_with_tail(&knots[8..10], &[backwards(&knots[9])], Some(&long)).is_err());
    // Probe the changed length before a successful push could establish the original anew.
    assert_eq!(established.push(&knots[8..10], Some(&short)), Err(BrushError::TaperChanged), "the established length survives refusal");
    assert!(established.push(&knots[8..10], Some(&long)).is_ok(), "the original length is still accepted");

    let mut fresh_chain = IncrementalChain::new(evaluator.clone(), fresh());
    assert!(fresh_chain.push_with_tail(&knots[..4], &[backwards(&knots[3])], Some(&long)).is_err());
    assert_eq!(fresh_chain.spine().knot_count(), 0, "no final knot was kept");
    assert!(fresh_chain.push(&knots[..4], Some(&short)).is_ok(), "the refused length was rolled back");
}
