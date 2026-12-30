//! The kurbo adapters.

use fantasymapcraft_base::{Limits, Mu};
use fantasymapcraft_geom::{BooleanBudget, DEFAULT_MAX_VERTICES, GeomError, MAX_CURVE_POINTS, MultiPolygon, loops_from_bezpath};
use kurbo::{BezPath, Shape};

use crate::{Rng, region, star};

#[test]
fn regions_survive_a_round_trip_through_kurbo_exactly() {
    let mut rng = Rng::new(9);
    for _ in 0..100 {
        let m = region(&[star(&mut rng, 0, 0, 1_000_000), star(&mut rng, 200_000, 0, 300_000)]);
        let back = MultiPolygon::from_bezpath(&m.to_bezpath(), Mu(0.25), 1000, &Limits::default(), &BooleanBudget::default()).unwrap();
        assert_eq!(back, m);
    }
}

#[test]
fn curves_are_flattened_and_nested_subpaths_become_holes() {
    let limits = Limits::default();
    let mut path = kurbo::Circle::new((0.0, 0.0), 100.0).to_path(1e-3);
    // A square hole, drawn the other way round, and a lone point and a line that enclose nothing.
    path.extend(BezPath::from_svg("M-10,-10 L-10,10 L10,10 L10,-10 Z M500,500 M0,200 L50,200").unwrap());
    let loops = loops_from_bezpath(&path, Mu(0.01), 10_000, &limits, 1_000_000).unwrap();
    let m = MultiPolygon::from_loops(&loops, &limits, &BooleanBudget::default()).unwrap();
    assert_eq!(m.polygons().len(), 1);
    assert_eq!(m.polygons()[0].holes().len(), 1);
    // π·100² − 20², in quanta², within the tolerances.
    let want = (std::f64::consts::PI * 100.0 * 100.0 - 400.0) * 1024.0 * 1024.0;
    let got = m.twice_area() as f64 / 2.0;
    assert!((got - want).abs() / want < 1e-3, "area {got}, want {want}");
}

#[test]
fn a_segment_after_a_close_starts_where_the_subpath_did() {
    let path = BezPath::from_svg("M0,0 L10,0 L10,10 Z L-10,0 L-10,-10 Z").unwrap();
    let loops = loops_from_bezpath(&path, Mu(0.25), 100, &Limits::default(), 1000).unwrap();
    assert_eq!(loops.len(), 2);
    assert!(loops.iter().all(|l| l.contains(&crate::pt(0, 0))));
}

#[test]
fn points_off_the_map_or_not_finite_are_refused() {
    let limits = Limits::default();
    let far = BezPath::from_svg("M0,0 L2000000,0 L0,1 Z").unwrap();
    assert!(loops_from_bezpath(&far, Mu(0.25), 100, &limits, 1000).is_err());
    let mut nan = BezPath::new();
    nan.move_to((0.0, 0.0));
    nan.line_to((f64::NAN, 1.0));
    nan.line_to((1.0, 1.0));
    assert!(loops_from_bezpath(&nan, Mu(0.25), 100, &limits, 1000).is_err());
}

/// Closes with nothing to close store nothing: a point followed by a million closes is one
/// point within a budget of one, and repeated closes after a subpath give that one loop.
/// (kurbo will not build a path that starts with a close.)
#[test]
fn empty_subpaths_store_nothing() {
    let limits = Limits::default();
    let mut closes = BezPath::new();
    closes.move_to((0.0, 0.0));
    for _ in 0..1_000_000 {
        closes.close_path();
    }
    assert_eq!(loops_from_bezpath(&closes, Mu(0.25), 100, &limits, 1), Ok(vec![vec![crate::pt(0, 0)]]));
    assert_eq!(loops_from_bezpath(&closes, Mu(0.25), 100, &limits, 0), Err(GeomError::TooManyVertices { cap: 0 }));
    let one = BooleanBudget { max_vertices: 1, ..BooleanBudget::default() };
    assert_eq!(MultiPolygon::from_bezpath(&closes, Mu(0.25), 100, &limits, &one), Ok(MultiPolygon::empty()));
    let mut repeated = BezPath::new();
    repeated.move_to((0.0, 0.0));
    repeated.line_to((10.0, 0.0));
    repeated.line_to((0.0, 10.0));
    (0..3).for_each(|_| repeated.close_path());
    assert_eq!(loops_from_bezpath(&repeated, Mu(0.25), 100, &limits, 3).map(|l| l.len()), Ok(1));
    assert_eq!(loops_from_bezpath(&repeated, Mu(0.25), 100, &limits, 2), Err(GeomError::TooManyVertices { cap: 2 }));
}

/// The whole path's point budget is checked by counting before any curve is sampled: ten
/// thousand curves of about 866,000 steps each (each within the per-curve budget) would be
/// billions of points, so sampling first would exhaust memory; and a tiny budget refuses a few
/// small curves.
#[test]
fn a_path_over_its_point_budget_is_refused_before_any_curve_is_sampled() {
    let limits = Limits::default();
    let mut path = BezPath::new();
    path.move_to((0.0, 0.0));
    for _ in 0..5000 {
        path.curve_to((0.0, 1000.0), (1000.0, 1000.0), (1000.0, 0.0));
        path.curve_to((1000.0, -1000.0), (0.0, -1000.0), (0.0, 0.0));
    }
    let budget = BooleanBudget::default();
    assert_eq!(MultiPolygon::from_bezpath(&path, Mu(1e-9), MAX_CURVE_POINTS, &limits, &budget), Err(GeomError::TooManyVertices { cap: DEFAULT_MAX_VERTICES }));
    let small = BezPath::from_svg("M0,0 C0,10 10,10 10,0 C10,-10 0,-10 0,0 Z").unwrap();
    assert!(loops_from_bezpath(&small, Mu(0.25), 1000, &limits, 1000).is_ok());
    assert_eq!(loops_from_bezpath(&small, Mu(0.25), 1000, &limits, 3), Err(GeomError::TooManyVertices { cap: 3 }));
    let tiny = BooleanBudget { max_vertices: 3, ..BooleanBudget::default() };
    assert_eq!(MultiPolygon::from_bezpath(&small, Mu(0.25), 1000, &limits, &tiny), Err(GeomError::TooManyVertices { cap: 3 }));
}
