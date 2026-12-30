//! Canonical flattening of curves and discs (CONCEPT B.6).

use fantasymapcraft_base::{Limits, Mu};
use fantasymapcraft_geom::{GeomError, GridPoint, MAX_CURVE_POINTS, Winding, disc, flatten_cubic, flatten_quadratic};

use crate::{Rng, pt};

/// Distance from `p` to the polyline `line`, in quanta.
fn distance_to_polyline(p: [f64; 2], line: &[GridPoint]) -> f64 {
    line.windows(2)
        .map(|w| {
            let (a, b) = ([w[0].x as f64, w[0].y as f64], [w[1].x as f64, w[1].y as f64]);
            let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
            let len2 = dx * dx + dy * dy;
            let t = if len2 == 0.0 { 0.0 } else { (((p[0] - a[0]) * dx + (p[1] - a[1]) * dy) / len2).clamp(0.0, 1.0) };
            let (ex, ey) = (a[0] + t * dx - p[0], a[1] + t * dy - p[1]);
            (ex * ex + ey * ey).sqrt()
        })
        .fold(f64::INFINITY, f64::min)
}

fn cubic_at(c: [GridPoint; 4], t: f64) -> [f64; 2] {
    let m = 1.0 - t;
    let w = [m * m * m, 3.0 * m * m * t, 3.0 * m * t * t, t * t * t];
    [(0..4).map(|i| w[i] * c[i].x as f64).sum(), (0..4).map(|i| w[i] * c[i].y as f64).sum()]
}

fn random_cubic(rng: &mut Rng, span: i64) -> [GridPoint; 4] {
    [(); 4].map(|_| pt(rng.int(-span, span), rng.int(-span, span)))
}

/// Grid rounding moves a point by at most half a quantum per axis.
const ROUNDING: f64 = std::f64::consts::FRAC_1_SQRT_2;

#[test]
fn flattened_curves_stay_within_tolerance_and_keep_their_ends() {
    let mut rng = Rng::new(4);
    for _ in 0..300 {
        let c = random_cubic(&mut rng, 50_000);
        let tol = Mu(0.5);
        let line = flatten_cubic(c, tol, 10_000, &Limits::default()).unwrap();
        assert_eq!((line.first(), line.last()), (Some(&c[0]), Some(&c[3])));
        let tq = tol.0 * 1024.0;
        for k in 0..=400 {
            let d = distance_to_polyline(cubic_at(c, f64::from(k) / 400.0), &line);
            assert!(d <= tq + ROUNDING + 1e-6, "{d} quanta off at t = {k}/400 for {c:?}");
        }
        // The quadratic through the same ends with the first inner control point.
        let q = [c[0], c[1], c[3]];
        let qline = flatten_quadratic(q, tol, 10_000, &Limits::default()).unwrap();
        for k in 0..=400 {
            let t = f64::from(k) / 400.0;
            let m = 1.0 - t;
            let p = [
                m * m * q[0].x as f64 + 2.0 * m * t * q[1].x as f64 + t * t * q[2].x as f64,
                m * m * q[0].y as f64 + 2.0 * m * t * q[1].y as f64 + t * t * q[2].y as f64,
            ];
            assert!(distance_to_polyline(p, &qline) <= tq + ROUNDING + 1e-6);
        }
    }
}

/// A tighter tolerance never gives fewer points, and the points run along the curve: for a curve
/// whose x only grows, so do theirs.
#[test]
fn flattening_is_monotone() {
    let mut rng = Rng::new(5);
    for _ in 0..200 {
        let mut xs = [rng.int(0, 100_000), rng.int(0, 100_000), rng.int(0, 100_000), rng.int(0, 100_000)];
        xs.sort();
        let c = [0, 1, 2, 3].map(|i| pt(xs[i], rng.int(-100_000, 100_000)));
        let mut last = 0;
        for tol in [64.0, 16.0, 4.0, 1.0, 0.25] {
            let line = flatten_cubic(c, Mu(tol), 100_000, &Limits::default()).unwrap();
            assert!(line.len() >= last, "fewer points at a tighter tolerance");
            assert!(line.windows(2).all(|w| w[0].x <= w[1].x), "points out of order");
            last = line.len();
        }
    }
}

#[test]
fn curves_over_budget_and_bad_tolerances_are_refused() {
    let c = [pt(0, 0), pt(0, 1_000_000), pt(1_000_000, 1_000_000), pt(1_000_000, 0)];
    let l = Limits::default();
    let q = [c[0], c[1], c[2]];
    assert_eq!(flatten_cubic(c, Mu(0.001), 64, &l), Err(GeomError::CurveOverBudget { cap: 64 }));
    assert_eq!(flatten_quadratic(q, Mu(0.001), 64, &l), Err(GeomError::CurveOverBudget { cap: 64 }));
    for bad in [0.0, -1.0, f64::NAN, f64::INFINITY] {
        assert_eq!(flatten_cubic(c, Mu(bad), 64, &l), Err(GeomError::InvalidTolerance));
        assert_eq!(flatten_quadratic(q, Mu(bad), 64, &l), Err(GeomError::InvalidTolerance));
    }
    // A budget of zero, or one whose over-budget sentinel or points would not fit, is refused
    // before any work, however curved the input.
    for n_max in [0, MAX_CURVE_POINTS + 1, u32::MAX] {
        assert_eq!(flatten_cubic(c, Mu(1e-300), n_max, &l), Err(GeomError::InvalidBudget { n_max }));
        assert_eq!(flatten_quadratic(q, Mu(1e-300), n_max, &l), Err(GeomError::InvalidBudget { n_max }));
        assert_eq!(disc(c[0], Mu(1.0), Mu(0.25), n_max, &l), Err(GeomError::InvalidBudget { n_max }));
    }
    // At the largest budget, a curve that needs more is still refused.
    assert_eq!(flatten_cubic(c, Mu(1e-300), MAX_CURVE_POINTS, &l), Err(GeomError::CurveOverBudget { cap: MAX_CURVE_POINTS }));
    assert_eq!(flatten_quadratic(q, Mu(1e-300), MAX_CURVE_POINTS, &l), Err(GeomError::CurveOverBudget { cap: MAX_CURVE_POINTS }));
}

/// Control points outside the map are refused before they are converted to `f64`, where
/// coordinates past 2⁵³ would lose quanta.
#[test]
fn control_points_off_the_map_are_refused() {
    let l = Limits::default();
    let far = pt((1 << 53) + 1, 0);
    let o = pt(0, 0);
    assert!(matches!(flatten_cubic([o, far, far, o], Mu(0.25), 64, &l), Err(GeomError::OutsideExtent(_))));
    assert!(matches!(flatten_quadratic([o, far, o], Mu(0.25), 64, &l), Err(GeomError::OutsideExtent(_))));
    assert!(matches!(disc(far, Mu(1.0), Mu(0.25), 64, &l), Err(GeomError::OutsideExtent(_))));
}

#[test]
fn discs_lie_on_their_circle_and_turn_counter_clockwise() {
    let limits = Limits::default();
    let mut rng = Rng::new(6);
    for _ in 0..100 {
        let center = pt(rng.int(-1_000_000, 1_000_000), rng.int(-1_000_000, 1_000_000));
        let r = rng.int(64, 200_000) as f64 / 1024.0;
        let tol = 0.25;
        let ring = disc(center, Mu(r), Mu(tol), 4096, &limits).unwrap();
        assert_eq!(ring.winding(), Winding::CounterClockwise);
        let (rq, tq) = (r * 1024.0, tol * 1024.0);
        for p in ring.points() {
            let (dx, dy) = ((p.x - center.x) as f64, (p.y - center.y) as f64);
            let d = (dx * dx + dy * dy).sqrt();
            assert!((d - rq).abs() <= ROUNDING + 1e-9, "vertex {d} from the centre, radius {rq}");
        }
        // Every point of the circle is within the tolerance of the polygon.
        let mut closed = ring.points().to_vec();
        closed.push(closed[0]);
        for k in 0..64 {
            // Points on the circle from a vertex direction table of a regular 64-gon, by rotation.
            let (s, c) = fantasymapcraft_base::canon::canon_sin_cos(f64::from(k) / 64.0 + 0.003);
            let q = [center.x as f64 + rq * c, center.y as f64 + rq * s];
            assert!(distance_to_polyline(q, &closed) <= tq + ROUNDING + 1e-6);
        }
    }
}

#[test]
fn bad_discs_are_refused() {
    let limits = Limits::default();
    let o = pt(0, 0);
    assert_eq!(disc(o, Mu(0.0), Mu(0.25), 4096, &limits), Err(GeomError::InvalidRadius));
    assert_eq!(disc(o, Mu(f64::NAN), Mu(0.25), 4096, &limits), Err(GeomError::InvalidRadius));
    assert!(matches!(disc(o, Mu(100_000.0), Mu(0.001), 4096, &limits), Err(GeomError::Disc(_))));
    // A disc below a quantum encloses no grid area.
    assert!(disc(o, Mu(0.0001), Mu(0.25), 4096, &limits).is_err());
    // A budget below a canonical disc's 8 vertices.
    assert!(matches!(disc(o, Mu(1.0), Mu(0.25), 7, &limits), Err(GeomError::Disc(_))));
    // A disc reaching past the map's edge.
    let edge = pt(limits.max_extent_quanta(), 0);
    assert!(matches!(disc(edge, Mu(1.0), Mu(0.25), 4096, &limits), Err(GeomError::OutsideExtent(_))));
}

/// Goldens: these exact points must come out on every target (architecture §4.3).
#[test]
fn goldens() {
    let line = flatten_cubic([pt(0, 0), pt(1000, 3000), pt(4000, -2000), pt(5000, 1000)], Mu(0.5), 1000, &Limits::default()).unwrap();
    let got: Vec<(i64, i64)> = line.iter().map(|p| (p.x, p.y)).collect();
    assert_eq!(got, vec![(0, 0), (1062, 1000), (2500, 500), (3938, 0), (5000, 1000)]);
    let d = disc(pt(100, -100), Mu(2.0), Mu(0.25), 1000, &Limits::default()).unwrap();
    let got: Vec<(i64, i64)> = d.points().iter().map(|p| (p.x, p.y)).collect();
    assert_eq!(got, vec![(-1948, -100), (-1348, 1348), (100, 1948), (1548, 1348), (2148, -100), (1548, -1548), (100, -2148), (-1348, -1548)]);
}
