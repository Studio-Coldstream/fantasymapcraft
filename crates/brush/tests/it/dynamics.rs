//! Curves and maps: monotone, through their points, and refused when not built.

use fantasymapcraft_base::{Limits, Mu};
use fantasymapcraft_brush::{BodyBudget, BrushError, Evaluator, MonotoneCurve, ribbon_body};
use fantasymapcraft_brush_model::recipe::{Input, Length, Nib, Output};
use fantasymapcraft_brush_model::{Device, Overrides};

use crate::{Q, build, curve, inside, line, map, ribbon, solid_rough, zigzag};
use fantasymapcraft_geom::GridPoint;

#[test]
fn curves_pass_through_their_points_and_never_turn_back() {
    let curves: [&[[f64; 2]]; 6] = [
        &[[0.0, 0.35], [1.0, 1.0]],
        &[[0.0, 0.0], [0.5, 0.7], [1.0, 1.0]],
        &[[0.0, 1.0], [0.1, 0.9], [0.5, 0.2], [1.0, 0.0]],
        &[[0.0, 0.0], [0.1, 0.0], [0.2, 0.9], [0.3, 0.9], [0.9, 1.0]],
        &[[0.1, 0.0], [0.11, 0.5], [0.5, 0.51], [0.52, 0.99], [0.6, 0.99], [0.7, 0.99], [0.95, 1.0], [1.0, 1.0]],
        &[[0.2, 0.3], [0.8, 0.3]],
    ];
    for points in curves {
        let c = MonotoneCurve::new(&curve(points)).unwrap();
        for &[x, y] in points {
            assert_eq!(c.eval(x), y, "at its own point {x}");
        }
        let (first, last) = (points[0], points[points.len() - 1]);
        let rising = last[1] >= first[1];
        let values: Vec<f64> = (0..=4000).map(|i| c.eval(f64::from(i) / 4000.0)).collect();
        for w in values.windows(2) {
            let step = if rising { w[1] - w[0] } else { w[0] - w[1] };
            assert!(step >= -1e-12, "turns back by {step} in {points:?}");
        }
        // Outside its points the curve holds their outputs; it never leaves their range.
        assert_eq!((c.eval(-1.0), c.eval(2.0)), (first[1], last[1]));
        let (lo, hi) = (first[1].min(last[1]), first[1].max(last[1]));
        assert!(values.iter().all(|v| (lo..=hi).contains(v)));
    }
}

/// A curve whose slopes cannot be represented is refused, never evaluated to NaN; the steepest
/// curve that is accepted still gives finite outputs that never turn back, in every piece.
#[test]
fn curves_too_steep_to_evaluate_are_refused() {
    use fantasymapcraft_brush::MIN_CURVE_STEP;
    for points in [
        vec![[0.0, 0.0], [1e-310, 0.5], [2e-310, 1.0]],
        vec![[0.0, 0.0], [5e-324, 1.0]],
        vec![[0.0, 1.0], [0.5, 0.5], [0.5 + MIN_CURVE_STEP / 2.0, 0.0]],
        vec![[0.0, 0.0], [1e-20, 0.0], [1.0, 1.0]],
    ] {
        let c = curve(&points);
        assert!(c.validate().is_ok(), "the recipe's own rules accept {points:?}");
        assert_eq!(MonotoneCurve::new(&c), Err(BrushError::CurveTooSteep), "{points:?}");
        let mut recipe = solid_rough();
        recipe.dynamics = vec![map(Input::Pressure, Output::Size, &points)];
        assert_eq!(Evaluator::new(&recipe, 1.0, &Overrides::default(), Mu(0.0)).err(), Some(BrushError::CurveTooSteep));
        let pressure = Overrides { pressure: Some(c), ..Overrides::default() };
        assert_eq!(Evaluator::new(&solid_rough(), 1.0, &pressure, Mu(0.0)).err(), Some(BrushError::CurveTooSteep), "as a stroke's override");
    }
    let s = MIN_CURVE_STEP;
    for points in [
        vec![[0.0, 0.0], [s, 0.5], [2.0 * s, 1.0]],
        vec![[0.0, 1.0], [s, 0.0], [1.0, 0.0]],
        vec![[0.0, 0.0], [0.5, 5e-324], [0.5 + s, 1.0], [1.0, 1.0]],
        vec![[0.0, 0.0], [s, 1e-300], [2.0 * s, 2e-300], [3.0 * s, 1.0]],
    ] {
        let c = MonotoneCurve::new(&curve(&points)).unwrap();
        let rising = points[points.len() - 1][1] >= points[0][1];
        for piece in points.windows(2) {
            let values: Vec<f64> = (0..=512).map(|i| c.eval(piece[0][0] + (piece[1][0] - piece[0][0]) * f64::from(i) / 512.0)).collect();
            assert!(values.iter().all(|v| v.is_finite() && (0.0..=1.0).contains(v)), "{points:?}");
            assert!(values.windows(2).all(|w| if rising { w[1] >= w[0] } else { w[1] <= w[0] }), "turns back within {piece:?} of {points:?}");
        }
    }
}

/// HP-00 test 5: with a pressure ramp, and with a speed ramp, the stroke's width follows the
/// brush's curve, in the chain and in the body's polygons.
#[test]
fn widths_follow_the_curve_for_pressure_and_speed_ramps() {
    // Curve points at inputs the knots hit exactly: 0.2 = 13107/65535, 0.6 = 39321/65535.
    let points = [[0.0, 0.35], [0.2, 0.5], [0.6, 0.6], [1.0, 1.0]];
    let stops = [0u16, 13107, 39321, 65535];
    let step = 60 * Q;
    let at = |i: usize| i / 3;

    let mut by_pressure = solid_rough();
    by_pressure.dynamics = vec![map(Input::Pressure, Output::Size, &points)];
    let mut pressure_knots = line(12, step, |i| stops[at(i)]);
    pressure_knots.iter_mut().for_each(|k| k.speed = 0);

    // Speed is read as a fraction of 4096 px/s at the draw scale (1 mu per px here).
    let mut by_speed = solid_rough();
    by_speed.dynamics = vec![map(Input::Speed, Output::Size, &points)];
    let full = 4096.0 * Q as f64;
    let mut speed_knots = line(12, step, |_| 0);
    speed_knots.iter_mut().enumerate().for_each(|(i, k)| k.speed = (f64::from(stops[at(i)]) / 65535.0 * full) as u32);

    for (recipe, knots) in [(by_pressure, pressure_knots), (by_speed, speed_knots)] {
        let built = build(&ribbon(knots.clone(), 1.0, Device::Pen), &recipe, None);
        let tau = built.evaluator.tolerance().0 * Q as f64;
        let half = built.evaluator.reference_diameter().0 * Q as f64 / 2.0;
        let mut widths = Vec::new();
        // The second knot of each plateau, clear of the end taper: its neighbours share its input.
        for (stop, want) in points.iter().enumerate().take(3) {
            let k = &knots[stop * 3 + 1];
            let v = built.chain.vertices.iter().find(|v| v.pos == k.pos()).unwrap();
            // (A stored speed is a whole number of quanta per second, so it is a hair off its stop.)
            assert!((v.radius - half * want[1]).abs() < 0.01, "radius {} for curve output {}", v.radius, want[1]);
            // The body is that wide there, within τ: probe across the stroke.
            let reach = (0..).map(|i| i * 4).find(|&y| !inside(&built.body, GridPoint::new(k.x, y))).unwrap() as f64;
            assert!(reach >= v.radius - tau - 8.0 && reach <= v.radius + 8.0, "half-width {reach} against radius {}", v.radius);
            widths.push(reach);
        }
        assert!(widths.windows(2).all(|w| w[1] > w[0]), "wider with more input: {widths:?}");
    }
}

/// A pixel size is fixed on the map by the ribbon's draw scale and nothing else: the radii come
/// from the stored ribbon, which carries no per-sample scale, so they scale with `draw_scale` for
/// pixel lengths and not at all for map-unit lengths.
#[test]
fn pixel_lengths_follow_the_draw_scale_and_map_lengths_do_not() {
    let knots = line(40, 20 * Q, |_| 50_000);
    let radii = |recipe: &fantasymapcraft_brush_model::Recipe, draw_scale: f64| -> (f64, Vec<f64>) {
        let built = build(&ribbon(knots.clone(), draw_scale, Device::Pen), recipe, None);
        // At the knots, which every draw scale's flattening shares.
        let at_knots = knots.iter().map(|k| built.chain.vertices.iter().find(|v| v.pos == k.pos()).unwrap().radius).collect();
        (built.evaluator.reference_diameter().0, at_knots)
    };
    let px = solid_rough();
    let (d1, r1) = radii(&px, 1.0);
    let (d2, r2) = radii(&px, 2.0);
    assert_eq!(d2, 2.0 * d1);
    // Clear of the end taper (12 px, so twice as long on the map at twice the scale).
    assert!(r1.iter().zip(&r2).take(30).all(|(a, b)| *b == 2.0 * *a), "{r1:?} {r2:?}");
    assert!(r2[38] > r1[38] && r2[38] < 2.0 * r1[38] + 1.0);

    let mut mu = solid_rough();
    mu.body.size = Length::MapUnits(6.0);
    mu.body.end_taper.length = Length::MapUnits(12.0);
    assert_eq!(radii(&mu, 1.0), radii(&mu, 2.0));
    assert_eq!(radii(&mu, 1.0), radii(&px, 1.0), "6 px at one map unit per pixel is 6 map units");
}

#[test]
fn what_is_not_built_is_refused_before_any_work() {
    let limits = Limits::default();
    // A ribbon that could not be drawn in this budget anyway: the refusal is about the recipe, so
    // it came before the spine was flattened.
    let stroke = ribbon(zigzag(40), 1.0, Device::Pen);
    let tiny = BodyBudget { max_chain_vertices: 2, ..BodyBudget::of(&solid_rough().budget) };
    assert!(matches!(ribbon_body(&stroke, &solid_rough(), Mu(0.0), None, &limits, &tiny), Err(BrushError::TooManyVertices { .. })));

    let mut elliptical = solid_rough();
    elliptical.body.nib = Nib::Ellipse { aspect: 0.5, angle: 0.125 };
    assert_eq!(ribbon_body(&stroke, &elliptical, Mu(0.0), None, &limits, &tiny), Err(BrushError::UnsupportedNib));
    assert_eq!(Evaluator::new(&elliptical, 1.0, &Overrides::default(), Mu(0.0)).err(), Some(BrushError::UnsupportedNib));

    for input in [Input::TiltAltitude, Input::TiltAzimuth, Input::Direction, Input::Twist, Input::Distance, Input::Random] {
        let mut r = solid_rough();
        r.dynamics.push(map(input, Output::Size, &[[0.0, 0.0], [1.0, 1.0]]));
        assert_eq!(ribbon_body(&stroke, &r, Mu(0.0), None, &limits, &tiny), Err(BrushError::UnsupportedInput(input)));
    }
    for output in [Output::NibAngle, Output::Softness, Output::Scatter] {
        let mut r = solid_rough();
        r.dynamics.push(map(Input::Pressure, output, &[[0.0, 0.0], [1.0, 1.0]]));
        assert_eq!(ribbon_body(&stroke, &r, Mu(0.0), None, &limits, &tiny), Err(BrushError::UnsupportedOutput(output)));
    }
    // The supported ones are accepted.
    for (input, output) in [(Input::Speed, Output::Load), (Input::Pressure, Output::Roughness), (Input::Speed, Output::Size)] {
        let mut r = solid_rough();
        r.dynamics.push(map(input, output, &[[0.0, 0.2], [1.0, 1.0]]));
        assert!(Evaluator::new(&r, 1.0, &Overrides::default(), Mu(0.0)).is_ok());
    }
}

/// Load and roughness reach the chain, and a stroke's overrides stand in for the brush's own.
#[test]
fn outputs_and_overrides_reach_the_chain() {
    let mut recipe = crate::dry();
    recipe.dynamics.push(map(Input::Pressure, Output::Roughness, &[[0.0, 1.0], [1.0, 0.2]]));
    let mut stroke = ribbon(line(30, 20 * Q, |i| (i * 2000) as u16), 1.0, Device::Pen);
    let plain = build(&stroke, &recipe, None).chain;
    assert!(plain.vertices.windows(2).all(|w| w[1].load >= w[0].load && w[1].roughness <= w[0].roughness));
    assert!(plain.vertices[0].load < plain.vertices[29].load && plain.vertices[0].roughness > plain.vertices[29].roughness);

    stroke.overrides =
        Overrides { moved: [0; 2], size_scale: Some(2.0), roughness: Some(0.25), softness: None, pressure: Some(curve(&[[0.0, 1.0], [1.0, 1.0]])) };
    let changed = build(&stroke, &recipe, None).chain;
    assert!(changed.vertices.iter().all(|v| v.roughness == 0.25 && v.load == 1.0));
    // Twice the size, and full size at every pressure.
    assert!(changed.vertices.iter().zip(&plain.vertices).take(10).all(|(c, p)| c.radius > 2.0 * p.radius));
}

/// The `softness` override is read by nothing here: absent, 0 and 1 give the same chain.
#[test]
fn softness_changes_nothing() {
    let recipe = solid_rough();
    let knots = zigzag(12);
    let chain = |softness: Option<f64>| {
        let mut r = ribbon(knots.clone(), 1.0, Device::Pen);
        r.overrides = Overrides { softness, ..Overrides::default() };
        build(&r, &recipe, None).chain
    };
    let (absent, zero, full) = (chain(None), chain(Some(0.0)), chain(Some(1.0)));
    assert_eq!(zero, absent);
    assert_eq!(full, absent);
    assert!(!absent.vertices.is_empty());
}
