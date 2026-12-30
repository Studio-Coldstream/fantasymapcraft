//! The spine and the chain: independent of how knots arrive, stable where they say they are.

use fantasymapcraft_base::{Limits, Mu};
use fantasymapcraft_brush::{BodyBudget, BrushError, Evaluator, OutTaper, Spine, body, ribbon_body};
use fantasymapcraft_brush_model::{Device, Knot, Overrides, Part};

use crate::{Q, build, dry, line, ribbon, solid_rough, spiral, zigzag};

fn spine_of(batches: &[&[Knot]], evaluator: &Evaluator) -> Spine {
    let mut spine = Spine::new(evaluator.tolerance(), 1 << 16, &Limits::default()).unwrap();
    for b in batches {
        spine.push(b).unwrap();
    }
    spine
}

/// Batching invariance: however the knots are split into calls, the spine, the chain and the body
/// are those of all the knots at once.
#[test]
fn any_split_of_the_knots_gives_the_same_spine_chain_and_body() {
    let limits = Limits::default();
    for knots in [zigzag(14), spiral(30, 1.3, 40.0 * Q as f64)] {
        let recipe = solid_rough();
        let evaluator = Evaluator::new(&recipe, 1.0, &Overrides::default(), Mu(0.0)).unwrap();
        let budget = BodyBudget::of(&recipe.budget);
        let whole = spine_of(&[&knots], &evaluator);
        let whole_chain = evaluator.chain(&whole, None).unwrap();
        let whole_body = body(&whole_chain, recipe.body.nib, evaluator.tolerance(), &limits, &budget).unwrap();
        assert!(whole.points().unwrap().len() > knots.len(), "the spans are curved enough to be subdivided");

        let singly: Vec<&[Knot]> = knots.chunks(1).collect();
        let mut splits: Vec<Vec<&[Knot]>> = (0..=knots.len()).map(|k| vec![&knots[..k], &knots[k..]]).collect();
        splits.push(singly);
        splits.push(knots.chunks(5).collect());
        for split in splits {
            let spine = spine_of(&split, &evaluator);
            assert_eq!(spine.points().unwrap(), whole.points().unwrap());
            assert_eq!(spine.defined_points(), whole.defined_points());
            let chain = evaluator.chain(&spine, None).unwrap();
            assert_eq!(chain, whole_chain);
            assert_eq!(body(&chain, recipe.body.nib, evaluator.tolerance(), &limits, &budget).unwrap(), whole_body);
        }
    }
}

/// While a stroke grows, only its provisional tail may change: every stable segment of a prefix
/// of the knots is the same segment, with the same radii, in the finished stroke.
#[test]
fn stable_segments_never_change_as_the_stroke_grows() {
    let knots = spiral(40, 1.3, 60.0 * Q as f64);
    let recipe = dry();
    let evaluator = Evaluator::new(&recipe, 1.0, &Overrides::default(), Mu(0.0)).unwrap();
    let factor = |d: Mu| d.0 / 8.0;
    let taper = OutTaper { length: Mu(8.0), factor: &factor };
    let whole = evaluator.chain(&spine_of(&[&knots], &evaluator), Some(&taper)).unwrap();
    let mut stable_seen = 0;
    for k in 1..knots.len() {
        let spine = spine_of(&[&knots[..k]], &evaluator);
        let chain = evaluator.chain(&spine, Some(&taper)).unwrap();
        assert!(chain.stable_segments < chain.vertices.len().max(1), "the tail is never stable");
        assert_eq!(chain.vertices[..chain.stable_segments.min(chain.vertices.len())], whole.vertices[..chain.stable_segments.min(chain.vertices.len())]);
        if chain.stable_segments > 0 {
            assert_eq!(chain.vertices[chain.stable_segments], whole.vertices[chain.stable_segments], "the far end of the last stable segment");
        }
        assert_eq!(chain.segments().filter(|s| !s.provisional).count(), chain.stable_segments);
        // The defined spans are a prefix of the finished spine's points.
        assert_eq!(spine.defined_points(), &spine_of(&[&knots], &evaluator).points().unwrap()[..spine.defined_points().len()]);
        stable_seen = stable_seen.max(chain.stable_segments);
    }
    assert!(stable_seen > 50, "most of a long stroke is stable: {stable_seen}");
}

/// The spine goes through the knots in order, exactly, with their stored values; in between, `u`
/// and the inputs run from one knot's value to the next.
#[test]
fn the_spine_passes_through_the_knots_with_their_values() {
    let knots = zigzag(12);
    let built = build(&ribbon(knots.clone(), 1.0, Device::Pen), &solid_rough(), None);
    let points = built.spine.points().unwrap();
    let mut next = 0;
    for w in points.windows(2) {
        assert!(w[1].u >= w[0].u && w[1].t_ms >= w[0].t_ms && w[0].pos != w[1].pos);
    }
    for p in &points {
        if p.pos == knots[next].pos() {
            assert_eq!((p.u, p.pressure, p.speed), (knots[next].u as f64, f64::from(knots[next].pressure) / 65535.0, f64::from(knots[next].speed)));
            assert_eq!(p.t_ms, 8.0 * next as f64);
            next += 1;
            if next == knots.len() {
                break;
            }
        } else {
            let (a, b) = (&knots[next - 1], &knots[next]);
            assert!(p.u > a.u as f64 && p.u < b.u as f64);
            let p16 = p.pressure * 65535.0;
            assert!(p16 >= f64::from(a.pressure.min(b.pressure)) - 1e-6 && p16 <= f64::from(a.pressure.max(b.pressure)) + 1e-6);
        }
    }
    assert_eq!(next, knots.len(), "every knot is a point of the spine, in order");
}

/// Collinear, evenly spaced knots flatten to themselves: no span is subdivided, nothing strays.
#[test]
fn a_straight_stroke_stays_straight() {
    let knots = line(10, 20 * Q, |_| 40_000);
    let built = build(&ribbon(knots.clone(), 1.0, Device::Pen), &solid_rough(), None);
    let points = built.spine.points().unwrap();
    assert!(points.iter().all(|p| p.pos.y == 0));
    assert!(points.windows(2).all(|w| w[1].pos.x > w[0].pos.x));
}

#[test]
fn degenerate_ribbons_are_defined() {
    let limits = Limits::default();
    let recipe = solid_rough();
    let budget = BodyBudget::of(&recipe.budget);
    let stroke = |knots: Vec<Knot>| ribbon(knots, 1.0, Device::Pen);
    let body_of = |r: &fantasymapcraft_brush_model::Ribbon| ribbon_body(r, &recipe, Mu(0.0), None, &limits, &budget).unwrap();

    // One knot: the canonical disc of its radius (B.6), exactly as `geom` makes it.
    let tap = stroke(zigzag(1));
    let built = build(&tap, &recipe, None);
    let [v] = built.chain.vertices[..] else { panic!("one knot is one vertex") };
    let disc = fantasymapcraft_geom::disc(v.pos, Mu(v.radius / Q as f64), built.evaluator.tolerance(), 4096, &limits).unwrap();
    assert_eq!(built.body.rings().collect::<Vec<_>>(), vec![&disc]);
    assert_eq!(body_of(&tap), built.body);

    // Duplicate knots and zero-length spans add nothing, wherever they are.
    let plain = zigzag(9);
    let mut doubled = Vec::new();
    for (i, k) in plain.iter().enumerate() {
        doubled.push(*k);
        if i % 2 == 0 {
            doubled.push(Knot { dt_ms: 0, pressure: 1, ..*k });
            doubled.push(Knot { dt_ms: 0, speed: 9, ..*k });
        }
    }
    assert_eq!(body_of(&stroke(doubled)), body_of(&stroke(plain.clone())));
    let mut tapped = stroke(vec![plain[0]; 5]);
    assert_eq!(body_of(&tapped), body_of(&stroke(vec![plain[0]])));
    tapped.parts.push(Part { knots: vec![plain[0]] });
    assert_eq!(body_of(&tapped), body_of(&stroke(vec![plain[0]])));

    // Linked parts are one ribbon: the same body as one part, and a repeated join knot is one knot.
    let one = body_of(&stroke(plain.clone()));
    for at in [1, 4, 8] {
        let mut two = stroke(plain[..at].to_vec());
        two.parts.push(Part { knots: plain[at..].to_vec() });
        assert_eq!(body_of(&two), one, "split after {at} knots");
        let mut joined = stroke(plain[..=at].to_vec());
        joined.parts.push(Part { knots: plain[at..].to_vec() });
        assert_eq!(body_of(&joined), one, "join knot repeated after {at} knots");
    }
}

/// The tip is always drawn as an end: whatever the length so far, the stroke ends at its smallest
/// size and widens back over the taper's length; beyond it the taper changes nothing.
#[test]
fn a_growing_stroke_always_ends_tapered() {
    let recipe = solid_rough();
    let all = line(60, 2 * Q, |_| 65_535);
    let half = 3.0 * Q as f64;
    for n in [2, 3, 7, 30, 60] {
        let chain = build(&ribbon(all[..n].to_vec(), 1.0, Device::Pen), &recipe, None).chain;
        let end = chain.vertices.last().unwrap();
        assert_eq!(end.radius, half * recipe.body.min_size_ratio, "{n} knots");
        let back: Vec<f64> = chain.vertices.iter().rev().map(|v| v.radius).collect();
        assert!(back.windows(2).all(|w| w[1] >= w[0]), "wider away from the end: {back:?}");
        for v in &chain.vertices {
            let from_end = (end.u - v.u) / Q as f64;
            if from_end >= 12.0 {
                assert_eq!(v.radius, half, "full size beyond the 12 px taper");
            } else if from_end > 6.0 {
                assert!(v.radius < half && v.radius > half * recipe.body.min_size_ratio);
            }
        }
    }
}

/// The Hand's out-taper thins the end of a mouse or touch stroke through the pressure the dynamics
/// read; knots keep their pressure, and pen strokes are not touched.
#[test]
fn the_out_taper_thins_the_end_of_mouse_strokes_only() {
    let limits = Limits::default();
    let mut recipe = solid_rough();
    recipe.body.end_taper.length = fantasymapcraft_brush_model::recipe::Length::Px(0.0);
    let budget = BodyBudget::of(&recipe.budget);
    let knots = line(40, 2 * Q, |_| 65_535);
    let factor = |d: Mu| d.0 / 20.0;
    let taper = OutTaper { length: Mu(20.0), factor: &factor };

    let mouse = ribbon(knots.clone(), 1.0, Device::Mouse);
    let (plain, tapered) = (build(&mouse, &recipe, None).chain, build(&mouse, &recipe, Some(&taper)).chain);
    assert!(plain.vertices.iter().zip(&tapered.vertices).all(|(p, t)| t.radius <= p.radius && t.pressure == p.pressure));
    let end = tapered.vertices.last().unwrap();
    for (p, t) in plain.vertices.iter().zip(&tapered.vertices) {
        let from_end = (end.u - t.u) / Q as f64;
        assert_eq!(t.radius < p.radius, from_end < 20.0, "thinner exactly within the taper's length ({from_end} from the end)");
    }
    assert_eq!(tapered.stable_segments, tapered.vertices.iter().filter(|v| (end.u - v.u) / Q as f64 >= 20.0).count() - 1);

    for (device, tapers) in [(Device::Mouse, true), (Device::Touch, true), (Device::Pen, false), (Device::Synthetic, false)] {
        let r = ribbon(knots.clone(), 1.0, device);
        let with = ribbon_body(&r, &recipe, Mu(0.0), Some(&taper), &limits, &budget).unwrap();
        let without = ribbon_body(&r, &recipe, Mu(0.0), None, &limits, &budget).unwrap();
        assert_eq!(with != without, tapers, "{device:?}");
        assert!(with.twice_area() <= without.twice_area());
    }

    // A factor that is not a number from 0 to 1, or a length that is not a length, is refused.
    for bad in [2.0, -0.5, f64::NAN, f64::INFINITY] {
        let factor = move |_: Mu| bad;
        let taper = OutTaper { length: Mu(20.0), factor: &factor };
        assert_eq!(ribbon_body(&mouse, &recipe, Mu(0.0), Some(&taper), &limits, &budget), Err(BrushError::BadTaper), "{bad}");
    }
    for bad in [-1.0, f64::NAN, f64::INFINITY] {
        let taper = OutTaper { length: Mu(bad), factor: &factor };
        assert_eq!(ribbon_body(&mouse, &recipe, Mu(0.0), Some(&taper), &limits, &budget), Err(BrushError::BadTaper), "{bad}");
    }
}
