//! The hostile-input and limits sweep: every setting is bounded before work; whatever arrives,
//! nothing panics or hangs, and what is accepted is canonical.

use craft_testkit::hostile::{HammerConfig, hammer};
use fantasymapcraft_base::Explain;
use fantasymapcraft_base::{Limits, Mu, Seed};
use fantasymapcraft_geom::{GridPoint, MultiPolygon, Ring};
use fantasymapcraft_lines::{
    DashPattern, LinesBudget, LinesError, MAX_SPAN_SEGMENTS, MAX_STEPS, Mouth, RECIPE_VERSION, RiverPreset, RouteStyle, curved_route, river, route, route_spans,
};

use crate::Q;

const CALM: RiverPreset =
    RiverPreset { amplitude: Mu(3.0), wavelength: Mu(20.0), mouth_width: Mu(4.0), taper: 0.5, jaggedness: 0.5, seed: Seed(1), irregularity: 0.0, recipe: 1 };

fn line() -> Vec<GridPoint> {
    vec![GridPoint::new(0, 0), GridPoint::new(100 * Q, 0), GridPoint::new(150 * Q, 40 * Q)]
}

fn canonical(region: &MultiPolygon) {
    let limits = Limits::default();
    region.rings().for_each(|r| assert_eq!(Ring::new(r.points().iter().copied(), &limits).as_ref(), Ok(r), "ring not canonical"));
}

fn refused_as(result: Result<impl std::fmt::Debug, LinesError>, setting: &str) {
    match result {
        Err(LinesError::Parameter { name, .. }) => assert_eq!(name, setting),
        other => panic!("{setting}: expected a refusal naming it, got {other:?}"),
    }
}

#[test]
fn every_setting_out_of_range_is_refused_by_name() {
    let (limits, budget) = (Limits::default(), LinesBudget::default());
    let bad = [f64::NAN, f64::INFINITY, -1.5, 1e12];
    for v in bad {
        for (name, p) in [
            ("amplitude", RiverPreset { amplitude: Mu(v), ..CALM }),
            ("wavelength", RiverPreset { wavelength: Mu(v), ..CALM }),
            ("mouth_width", RiverPreset { mouth_width: Mu(v), ..CALM }),
            ("taper", RiverPreset { taper: v, ..CALM }),
            ("jaggedness", RiverPreset { jaggedness: v, ..CALM }),
            ("irregularity", RiverPreset { irregularity: v, recipe: RECIPE_VERSION, ..CALM }),
            // Version 1 has no irregularity.
            ("irregularity", RiverPreset { irregularity: v.abs().min(1.0), ..CALM }),
        ] {
            refused_as(river(&line(), Mouth::First, &p, &limits, &budget), name);
        }
        let dash = DashPattern { width: Mu(0.3), on: Mu(1.0), off: Mu(1.0) };
        for (name, s) in [
            ("casing", RouteStyle { casing: Mu(v), ..RouteStyle::ROAD }),
            ("fill", RouteStyle { fill: Mu(v), ..RouteStyle::ROAD }),
            ("dash.width", RouteStyle { dash: Some(DashPattern { width: Mu(v), ..dash }), ..RouteStyle::TRAIL }),
            ("dash.on", RouteStyle { dash: Some(DashPattern { on: Mu(v), ..dash }), ..RouteStyle::TRAIL }),
            ("dash.off", RouteStyle { dash: Some(DashPattern { off: Mu(v), ..dash }), ..RouteStyle::TRAIL }),
        ] {
            refused_as(route(&line(), &s, &limits, &budget), name);
        }
        refused_as(route(&line(), &RouteStyle::ROAD, &limits, &LinesBudget { tolerance: Mu(v), ..budget }), "tolerance");
    }
}

#[test]
fn an_unknown_recipe_is_refused_by_name() {
    let (limits, budget) = (Limits::default(), LinesBudget::default());
    for version in [0, RECIPE_VERSION + 1, u32::MAX] {
        let p = RiverPreset { recipe: version, ..CALM };
        match river(&line(), Mouth::First, &p, &limits, &budget) {
            Err(e @ LinesError::Recipe { version: got }) => {
                assert_eq!(got, version);
                assert!(e.message().english().contains(&version.to_string()), "the refusal does not name version {version}");
            }
            other => panic!("recipe {version}: expected a refusal naming it, got {other:?}"),
        }
    }
}

#[test]
fn lines_past_the_budget_are_refused_before_work() {
    let (limits, budget) = (Limits::default(), LinesBudget::default());
    let many: Vec<GridPoint> = (0..2000).map(|i| GridPoint::new(i * Q, 0)).collect();
    assert!(matches!(river(&many, Mouth::First, &CALM, &limits, &budget), Err(LinesError::TooManySteps { .. })));
    assert!(matches!(route(&many, &RouteStyle::ROAD, &limits, &budget), Err(LinesError::TooManySteps { .. })));
    let far = [GridPoint::new(-900_000 * Q, 0), GridPoint::new(900_000 * Q, 0)];
    let fine = RiverPreset { wavelength: Mu(1.0), ..CALM };
    assert!(matches!(river(&far, Mouth::First, &fine, &limits, &budget), Err(LinesError::TooLong { .. })));
    let dashed = RouteStyle { dash: Some(DashPattern { width: Mu(0.1), on: Mu(0.05), off: Mu(0.05) }), ..RouteStyle::TRAIL };
    assert!(matches!(route(&far, &dashed, &limits, &budget), Err(LinesError::TooManyDashes { .. })));
    for one in [vec![], vec![GridPoint::new(5, 5)], vec![GridPoint::new(5, 5); 3]] {
        assert!(matches!(river(&one, Mouth::First, &CALM, &limits, &budget), Err(LinesError::TooFewSteps)));
        assert!(matches!(route(&one, &RouteStyle::ROAD, &limits, &budget), Err(LinesError::TooFewSteps)));
    }
    let outside = [GridPoint::new(0, 0), GridPoint::new(2_000_000 * Q, 0)];
    assert!(matches!(river(&outside, Mouth::First, &CALM, &limits, &budget), Err(LinesError::Geom(_))));
}

/// Bytes as numbers of every kind: raw bit patterns (NaN, infinities and subnormals included).
fn floats(bytes: &[u8]) -> Vec<f64> {
    bytes.as_chunks::<8>().0.iter().map(|c| f64::from_bits(u64::from_le_bytes(*c))).collect()
}

#[test]
fn rivers_and_routes_from_hostile_numbers() {
    let seed: Vec<u8> = [3.0f64, 20.0, 4.0, 0.5, 0.5, 0.5, 0.0, 0.0, 100.0, 0.0, 150.0, 40.0, 30.0, -20.0].iter().flat_map(|v| v.to_le_bytes()).collect();
    let (limits, budget) = (Limits::default(), LinesBudget { max_samples: 20_000, ..LinesBudget::default() });
    hammer(&HammerConfig::new("lines rivers and routes", 1500), &seed, move |bytes| {
        let f = floats(bytes);
        let [amplitude, wavelength, mouth_width, taper, jaggedness, irregularity, rest @ ..] = &f[..] else { return };
        let preset = RiverPreset {
            amplitude: Mu(*amplitude),
            wavelength: Mu(*wavelength),
            mouth_width: Mu(*mouth_width),
            taper: *taper,
            jaggedness: *jaggedness,
            seed: Seed(bytes.len() as u64),
            irregularity: *irregularity,
            // Both known recipes and an unknown one.
            recipe: (bytes.len() % 3) as u32 + 1,
        };
        // Steps at a readable scale (a few thousand map units), and as the raw numbers say.
        let steps: Vec<GridPoint> =
            rest.as_chunks::<2>().0.iter().take(24).map(|c| GridPoint::new((c[0] % 4096.0 * 1024.0) as i64, (c[1] % 4096.0 * 1024.0) as i64)).collect();
        for mouth in [Mouth::First, Mouth::Last] {
            if let Ok(r) = river(&steps, mouth, &preset, &limits, &budget) {
                canonical(&r.outline);
                assert!(r.half_widths.windows(2).all(|w| w[0] >= w[1]));
                assert_eq!(r.left.len(), r.centreline.len());
            }
        }
        let style = RouteStyle {
            casing: Mu(amplitude.abs() % 50.0),
            fill: Mu(wavelength.abs() % 50.0),
            dash: Some(DashPattern { width: Mu(*mouth_width), on: Mu(*taper), off: Mu(*jaggedness) }),
        };
        if let Ok(r) = route(&steps, &style, &limits, &budget) {
            canonical(&r.casing);
            canonical(&r.fill);
            r.dashes.iter().for_each(|d| canonical(&d.region));
        }
        // The smooth spans and route, from the same numbers: whatever is accepted keeps its
        // spans' ends, stays within the span and sample caps, and is canonical.
        if let Ok(spans) = route_spans(&steps, true, &limits, &budget) {
            assert_eq!(spans.len(), steps.len() - 1, "one span per pair of steps");
            let count = 1 + spans.iter().map(|s| s.len() - 1).sum::<usize>();
            assert!(count <= budget.max_samples, "the spans pass the sample budget");
            for (span, w) in spans.iter().zip(steps.windows(2)) {
                assert_eq!(span.first(), Some(&w[0]), "a span does not start on its step");
                assert_eq!(span.last(), Some(&w[1]), "a span does not end on its step");
                assert!(span.len() <= MAX_SPAN_SEGMENTS as usize + 1, "a span passes the segment cap");
            }
        }
        if let Ok(r) = curved_route(&steps, true, &style, &limits, &budget) {
            canonical(&r.casing);
            canonical(&r.fill);
            r.dashes.iter().for_each(|d| canonical(&d.region));
        }
    });
}

#[test]
fn a_line_within_the_step_limit_is_not_refused_for_its_samples() {
    // As many steps as the budget takes, one map unit apart along a straight line: a calm river
    // needs a few dozen curve samples and one per step.
    let budget = LinesBudget::default();
    let steps: Vec<GridPoint> = (0..budget.max_steps as i64).map(|i| GridPoint::new(i * Q, 0)).collect();
    for (irregularity, recipe) in [(0.0, 1), (1.0, RECIPE_VERSION)] {
        let calm = RiverPreset {
            amplitude: Mu(0.0),
            wavelength: Mu(100_000.0),
            mouth_width: Mu(2.0),
            taper: 0.5,
            jaggedness: 0.0,
            seed: Seed(1),
            irregularity,
            recipe,
        };
        let r = river(&steps, Mouth::First, &calm, &Limits::default(), &budget);
        assert!(r.is_ok(), "recipe {recipe}: refused: {r:?}");
    }
}

/// Sixteen map widths of the widest river the window draws, as wide all along: its pieces lie over each other half a million times, and it is a river all the same.
#[test]
fn a_long_river_at_the_windows_widest_is_not_refused_for_its_overlap() {
    let steps: Vec<_> = (0..9).map(|i| GridPoint::new(1024 * i * Q, 100 * (i % 3) * Q)).collect();
    let preset =
        RiverPreset { amplitude: Mu(4.0), wavelength: Mu(24.0), mouth_width: Mu(16.0), taper: -1.0, irregularity: 0.6, recipe: RECIPE_VERSION, ..CALM };
    let r = river(&steps, Mouth::First, &preset, &Limits::default(), &LinesBudget { max_steps: MAX_STEPS, ..LinesBudget::default() });
    assert!(r.is_ok(), "{:?}", r.err());
}
