//! One stroke's conditioning, without a device: land draws at a set width (D60).

use fantasymapcraft_base::{Limits, ObjectId, Sample, Tool};
use fantasymapcraft_brush::hand as adapter;
use fantasymapcraft_brush_model::Recipe;
use fantasymapcraft_stroke::Device;
use feelrig::development_recipes;
use feelrig::knobs::Knobs;
use feelrig::stroke::{Finished, StrokeCore};

/// A straight mouse stroke, one map unit per pixel: slow, then much faster, then slow again.
fn slow_fast_slow() -> Vec<Sample> {
    let mut out = Vec::new();
    let (mut t, mut x) = (0.0, 100.0);
    for (px_per_s, len) in [(150.0, 160.0), (5000.0, 600.0), (150.0, 160.0)] {
        let end = x + len;
        while x < end {
            out.push(Sample { t_ms: t, x, y: 200.0, scale: 1.0, pressure: None, tilt: None, twist: None, tool: Tool::Mouse });
            t += 4.0;
            x += px_per_s * 0.004;
        }
    }
    out
}

fn recipe(recipes: &[Recipe], id: &str) -> Recipe {
    recipes.iter().find(|r| r.id.as_str() == id).unwrap().clone()
}

/// The stroke through the rig's conditioning with `knobs`.
fn drawn(recipe: &Recipe, knobs: &Knobs, samples: &[Sample]) -> Finished {
    let mut core = StrokeCore::new(knobs.tuned(recipe), knobs, Device::Mouse, 1.0).unwrap();
    for frame in samples.chunks(4) {
        core.push(frame).unwrap();
    }
    core.finish(ObjectId::from_raw(1).unwrap()).unwrap().unwrap()
}

/// The largest over the smallest radius of the chain, away from the tapers at both ends.
fn spread(f: &Finished, ends_px: f64) -> f64 {
    let q = fantasymapcraft_base::QUANTA_PER_MU as f64;
    let end = f.chain.vertices.last().unwrap().u;
    let radii: Vec<f64> = f.chain.vertices.iter().filter(|v| v.u > ends_px * q && end - v.u > ends_px * q).map(|v| v.radius).collect();
    assert!(radii.len() > 20, "the middle of the stroke has vertices");
    radii.iter().copied().fold(f64::MIN, f64::max) / radii.iter().copied().fold(f64::MAX, f64::min)
}

/// D60: a mouse land stroke keeps the brush's set width whatever its speed, in the rig as with the
/// recipe's own Hand (the engine's), while a mark brush follows the speed.
#[test]
fn a_mouse_land_stroke_keeps_its_width_at_any_speed() {
    let recipes = development_recipes().unwrap();
    let knobs = Knobs::defaults(&recipes);
    let samples = slow_fast_slow();
    let land = recipe(&recipes, "land-rough");
    let ends = 4.0 * knobs.taper_in_px.max(knobs.taper_out_px).max(knobs.recipes["land-rough"].end_taper_px);

    let painted = drawn(&land, &knobs, &samples);
    assert!(spread(&painted, ends) < 1.001, "land keeps its width: {}", spread(&painted, ends));
    let mark = drawn(&recipe(&recipes, "solid-rough"), &knobs, &samples);
    assert!(spread(&mark, ends) > 1.1, "a mark brush follows the speed: {}", spread(&mark, ends));

    // The rig's speed knob does not reach land: a steeper curve leaves it as it was.
    let steeper = Knobs { speed_to_pressure: vec![[0.0, 1.0], [1.0, 0.1]], ..knobs.clone() };
    assert_eq!(drawn(&land, &steeper, &samples).knots, painted.knots);

    // The recipe's own Hand, as the engine makes it, gives the rig's knots.
    let params = adapter::hand_params(&land.hand, Device::Mouse, 1.0, |_| {});
    let mut hand = adapter::new_hand(&land.hand, params, Device::Mouse, Limits::default()).unwrap();
    let mut knots = Vec::new();
    for frame in samples.chunks(4) {
        knots.extend(hand.push(frame).unwrap().final_knots.into_iter().map(adapter::knot));
    }
    knots.extend(hand.flush().into_iter().map(adapter::knot));
    assert_eq!(knots, painted.knots);
}

/// Whether the end of `f` narrows steadily over its last `stretch_px` and stays above the recipe's
/// smallest size there (no stub held at `min_size_ratio`).
fn ends_without_a_stub(f: &Finished, stretch_px: f64, min_size_ratio: f64) -> bool {
    let q = fantasymapcraft_base::QUANTA_PER_MU as f64;
    let end = f.chain.vertices.last().unwrap().u;
    let tail: Vec<_> = f.chain.vertices.iter().filter(|v| end - v.u <= stretch_px * q).collect();
    assert!(tail.len() > 3, "the end has vertices");
    tail.windows(2).all(|w| w[1].radius <= w[0].radius) && tail.iter().all(|v| v.size > min_size_ratio)
}

/// The radius at the start, in the middle and at the end of `f`'s chain.
fn start_middle_end(f: &Finished) -> (f64, f64, f64) {
    let v = &f.chain.vertices;
    let mid = v.last().unwrap().u / 2.0;
    let middle = v.iter().min_by(|a, b| (a.u - mid).abs().total_cmp(&(b.u - mid).abs())).unwrap();
    (v[0].radius, middle.radius, v.last().unwrap().radius)
}

/// D60's "knob": a mouse land stroke narrows steadily to its end without a stub at the recipe's
/// smallest size. With an end taper on top of the mouse's out-taper (the old 30 px), the last
/// pixels were held at the smallest size. D74's bead: land draws at its set width to both ends,
/// so the mouse's tapers do not shrink its start or end into a bead below the middle's width.
#[test]
fn a_mouse_land_stroke_ends_without_a_stub() {
    let recipes = development_recipes().unwrap();
    let knobs = Knobs::defaults(&recipes);
    let land = recipe(&recipes, "land-rough");
    let samples = slow_fast_slow();
    let stretch = 2.0 * knobs.taper_out_px;
    let painted = drawn(&land, &knobs, &samples);
    assert!(ends_without_a_stub(&painted, stretch, land.body.min_size_ratio));
    let (start, middle, end) = start_middle_end(&painted);
    assert!(start >= middle && end >= middle, "land keeps its set width to its ends: start {start}, middle {middle}, end {end}");

    let mut old = knobs.clone();
    old.recipes.get_mut("land-rough").unwrap().end_taper_px = 30.0;
    assert!(!ends_without_a_stub(&drawn(&land, &old, &samples), stretch, land.body.min_size_ratio), "the old end taper left a stub");
}

/// The size a recipe's pressure → size maps give at no pressure: where the mouse's out-taper ends.
fn size_at_no_pressure(r: &Recipe) -> f64 {
    r.dynamics.iter().filter(|m| m.output == fantasymapcraft_brush_model::recipe::Output::Size).map(|m| m.curve.points[0][1]).product()
}

/// D80: a mouse Dry stroke ends in the mouse out-taper's round end, at the size its pressure map
/// gives at no pressure, with no narrower stub before it (an end taper on top of the out-taper
/// took the last pixels below that, the "shoelace tip").
#[test]
fn a_mouse_dry_stroke_ends_without_a_narrower_stub() {
    let recipes = development_recipes().unwrap();
    let knobs = Knobs::defaults(&recipes);
    let dry = recipe(&recipes, "dry");
    let floor = size_at_no_pressure(&dry);
    assert!(floor > dry.body.min_size_ratio, "the out-taper's floor is above the smallest size");
    let painted = drawn(&dry, &knobs, &slow_fast_slow());
    let q = fantasymapcraft_base::QUANTA_PER_MU as f64;
    let end = painted.chain.vertices.last().unwrap().u;
    let tail: Vec<_> = painted.chain.vertices.iter().filter(|v| end - v.u <= 2.0 * knobs.taper_out_px * q).collect();
    assert!(tail.len() > 3, "the end has vertices");
    let narrowest = tail.iter().map(|v| v.size).fold(f64::MAX, f64::min);
    assert!(narrowest >= floor - 1e-9, "Dry's end stays at or above the out-taper's floor {floor}: narrowest {narrowest}");
}
