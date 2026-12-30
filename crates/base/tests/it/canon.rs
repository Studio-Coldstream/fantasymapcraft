use fantasymapcraft_base::canon::{DiscRefusal, canon_sin_cos, disc_vertex_count, to_grid, tolerance, wang_cubic_steps};
use fantasymapcraft_base::{Mu, Quanta};

use crate::Rng;

/// Within this of the true value; a few units in the last place of values up to 1.
const TOL: f64 = 1e-15;

#[test]
fn rounding_ties_go_to_the_even_neighbour() {
    for (x, even) in [(0.5, 0), (1.5, 2), (2.5, 2), (-0.5, 0), (-1.5, -2), (-2.5, -2), (1023.5, 1024)] {
        assert_eq!(to_grid(x), Some(even), "{x}");
    }
    // Just past a tie is not a tie.
    assert_eq!(to_grid(2.5 + f64::EPSILON * 2.0), Some(3));
    // Onto the stored grid: half a quantum rounds to the even quantum.
    assert_eq!(Mu(0.5 / 1024.0).to_quanta(), Some(Quanta(0)));
    assert_eq!(Mu(1.5 / 1024.0).to_quanta(), Some(Quanta(2)));
    for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, 1e300] {
        assert_eq!(to_grid(bad), None, "{bad}");
        assert_eq!(Mu(bad).to_quanta(), None, "{bad}");
    }
}

#[test]
fn sine_and_cosine_agree_with_exact_values_in_every_octant() {
    let r2 = 0.5f64.sqrt();
    let r3 = 3f64.sqrt() / 2.0;
    let r5 = 5f64.sqrt();
    let (r6, rr2) = (6f64.sqrt(), 2f64.sqrt());
    // (turn, sin, cos) in the first octant and its mirror; all four quadrants follow by symmetry.
    let first = [
        (1.0 / 24.0, (r6 - rr2) / 4.0, (r6 + rr2) / 4.0),
        (1.0 / 20.0, (r5 - 1.0) / 4.0, (10.0 + 2.0 * r5).sqrt() / 4.0),
        (1.0 / 12.0, 0.5, r3),
        (1.0 / 10.0, (10.0 - 2.0 * r5).sqrt() / 4.0, (1.0 + r5) / 4.0),
        (1.0 / 8.0, r2, r2),
        (1.0 / 6.0, r3, 0.5),
        (1.0 / 5.0, (10.0 + 2.0 * r5).sqrt() / 4.0, (r5 - 1.0) / 4.0),
    ];
    for (t, s, c) in first {
        for (q, (qs, qc)) in [(0.0, (s, c)), (0.25, (c, -s)), (0.5, (-s, -c)), (0.75, (-c, s))] {
            let (gs, gc) = canon_sin_cos(t + q);
            assert!((gs - qs).abs() < TOL && (gc - qc).abs() < TOL, "turn {}: ({gs}, {gc}) vs ({qs}, {qc})", t + q);
        }
    }
    // Quarter turns are exact, with no negative zero.
    for (t, s, c) in [(0.0, 0.0, 1.0), (0.25, 1.0, 0.0), (0.5, 0.0, -1.0), (0.75, -1.0, 0.0), (1.0, 0.0, 1.0), (-0.25, -1.0, 0.0)] {
        let (gs, gc) = canon_sin_cos(t);
        assert_eq!((gs.to_bits(), gc.to_bits()), (f64::to_bits(s), f64::to_bits(c)), "turn {t}");
    }
}

#[test]
fn sine_and_cosine_keep_their_identities() {
    let mut rng = Rng::new(1);
    for _ in 0..20_000 {
        let a = rng.range(-3.0, 3.0);
        let b = rng.range(-3.0, 3.0);
        let (sa, ca) = canon_sin_cos(a);
        let (sb, cb) = canon_sin_cos(b);
        assert!(sa.abs() <= 1.0 && ca.abs() <= 1.0, "bounded at {a}");
        assert!((sa * sa + ca * ca - 1.0).abs() < TOL, "sin² + cos² at {a}");
        // Odd and even, exactly.
        let (sn, cn) = canon_sin_cos(-a);
        assert_eq!(((sn + sa).to_bits(), cn.to_bits()), (0.0f64.to_bits(), ca.to_bits()), "symmetry at {a}");
        // Angle addition ties every octant's polynomials together.
        let (ss, cs) = canon_sin_cos(a + b);
        assert!((ss - (sa * cb + ca * sb)).abs() < 4.0 * TOL, "sin({a} + {b})");
        assert!((cs - (ca * cb - sa * sb)).abs() < 4.0 * TOL, "cos({a} + {b})");
    }
    assert!(canon_sin_cos(f64::NAN).0.is_nan() && canon_sin_cos(f64::INFINITY).1.is_nan());
}

#[test]
fn tiny_negative_turns_keep_their_sine() {
    // −2⁻⁵⁵, a tiny normal, and two subnormals: sin(2π·t) ≈ 2π·t, negative, and the cosine is 1.
    for t in [-f64::from_bits((1023 - 55) << 52), -1e-300, -f64::from_bits(1), -f64::from_bits(1 << 40)] {
        let (s, c) = canon_sin_cos(t);
        assert!(s < 0.0, "sin of {t:e} is {s:e}");
        let expected = std::f64::consts::TAU * t;
        assert!((s - expected).abs() <= expected.abs() * 1e-15 + f64::from_bits(8), "sin of {t:e} is {s:e}, not {expected:e}");
        assert_eq!(c, 1.0);
    }
}

#[test]
fn octant_boundaries_land_on_their_exact_values() {
    let r2 = 0.5f64.sqrt();
    for k in -16i32..=16 {
        let t = f64::from(k) / 8.0;
        let (s, c) = canon_sin_cos(t);
        let quadrant = k.rem_euclid(8);
        let (es, ec) = match quadrant {
            0 => (0.0, 1.0),
            1 => (r2, r2),
            2 => (1.0, 0.0),
            3 => (r2, -r2),
            4 => (0.0, -1.0),
            5 => (-r2, -r2),
            6 => (-1.0, 0.0),
            _ => (-r2, r2),
        };
        if quadrant % 2 == 0 {
            assert_eq!((s.to_bits(), c.to_bits()), (f64::to_bits(es), f64::to_bits(ec)), "turn {t} is exact");
        } else {
            assert!((s - es).abs() < TOL && (c - ec).abs() < TOL, "turn {t}: ({s}, {c})");
        }
        // Just either side of the boundary stays continuous.
        for side in [t - 1e-12, t + 1e-12] {
            let (ss, sc) = canon_sin_cos(side);
            assert!((ss - s).abs() < 1e-11 && (sc - c).abs() < 1e-11, "turn {side} jumps");
        }
    }
}

/// The determinism contract: these bits were recorded from this implementation once; a target or a
/// change that computes others breaks every stored and derived geometry that used them.
#[test]
fn sine_and_cosine_bits_are_the_recorded_ones() {
    let golden: [(f64, u64, u64); 9] = [
        (0.01, 0x3fb0130a1be09379, 0x3fefefd5bfe443fe),
        (0.1, 0x3fe2cf2304755a5e, 0x3fe9e3779b97f4a8),
        (0.125, 0x3fe6a09e667f3bcd, 0x3fe6a09e667f3bcc),
        (1.0 / 3.0, 0x3febb67ae8584cab, 0xbfdffffffffffffe),
        (0.3, 0x3fee6f0e13445500, 0xbfd3c6ef372fe94e),
        (0.6, 0xbfe2cf2304755a5c, 0xbfe9e3779b97f4a8),
        (0.77, 0xbfefbf675480d902, 0x3fc00aeb5da15be3),
        (-0.2, 0xbfee6f0e13445500, 0x3fd3c6ef372fe94e),
        (12345.678, 0xbfecc7ed85aa7580, 0xbfdbf9b468956943),
    ];
    for (t, s, c) in golden {
        let (gs, gc) = canon_sin_cos(t);
        assert_eq!((gs.to_bits(), gc.to_bits()), (s, c), "turn {t}");
    }
    assert_eq!(wang_cubic_steps([[0.0, 0.0], [10.0, 40.0], [30.0, -20.0], [40.0, 0.0]], 0.25, 1000), 18);
    assert_eq!(disc_vertex_count(100.0, 0.25, 4096), Ok(48));
}

fn cubic(p: [[f64; 2]; 4], t: f64) -> [f64; 2] {
    let u = 1.0 - t;
    let w = [u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t];
    [0, 1].map(|k| w[0] * p[0][k] + w[1] * p[1][k] + w[2] * p[2][k] + w[3] * p[3][k])
}

fn random_cubic(rng: &mut Rng, size: f64) -> [[f64; 2]; 4] {
    std::array::from_fn(|_| [rng.range(-size, size), rng.range(-size, size)])
}

#[test]
fn wang_steps_keep_the_flattened_cubic_within_tolerance() {
    let mut rng = Rng::new(2);
    for _ in 0..500 {
        let size = rng.range(1.0, 1000.0);
        let p = random_cubic(&mut rng, size);
        let tol = rng.range(0.01, 2.0);
        let n = wang_cubic_steps(p, tol, u32::MAX);
        // Between consecutive step points, the curve stays within τ of the chord at the same parameter.
        for i in 0..n {
            let (t0, t1) = (f64::from(i) / f64::from(n), f64::from(i + 1) / f64::from(n));
            let (a, b) = (cubic(p, t0), cubic(p, t1));
            for k in 1..16 {
                let s = f64::from(k) / 16.0;
                let on = cubic(p, t0 + (t1 - t0) * s);
                let chord = [a[0] + (b[0] - a[0]) * s, a[1] + (b[1] - a[1]) * s];
                let (dx, dy) = (on[0] - chord[0], on[1] - chord[1]);
                let d = (dx * dx + dy * dy).sqrt();
                assert!(d <= tol * (1.0 + 1e-9), "n {n}, deviation {d} > {tol}");
            }
        }
    }
}

#[test]
fn wang_steps_grow_with_curvature_and_shrink_with_tolerance() {
    let mut rng = Rng::new(3);
    let line = [[0.0, 0.0], [1.0, 1.0], [2.0, 2.0], [3.0, 3.0]];
    assert_eq!(wang_cubic_steps(line, 0.25, 100), 1, "a straight, evenly parametrised span needs one step");
    for _ in 0..500 {
        let p = random_cubic(&mut rng, 100.0);
        let tol = rng.range(0.01, 1.0);
        let n = wang_cubic_steps(p, tol, u32::MAX);
        assert!(wang_cubic_steps(p, tol * 2.0, u32::MAX) <= n, "looser tolerance, fewer steps");
        let bent = p.map(|q| [q[0] * 3.0, q[1] * 3.0]);
        assert!(wang_cubic_steps(bent, tol, u32::MAX) >= n, "more curvature, more steps");
        assert!(wang_cubic_steps(p, tol, 4) <= 4, "capped");
    }
    for bad in [0.0, -1.0, f64::NAN, f64::INFINITY] {
        assert_eq!(wang_cubic_steps(line, bad, 64), 64, "a bad tolerance gives the cap ({bad})");
    }
    for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        for (i, k) in [(0, 0), (1, 1), (3, 0)] {
            let mut p = line;
            p[i][k] = bad;
            assert_eq!(wang_cubic_steps(p, 0.25, 64), 64, "a control point {bad} gives the cap");
        }
    }
    let huge = [[0.0, 0.0], [f64::MAX, 0.0], [-f64::MAX, 0.0], [0.0, 0.0]];
    assert_eq!(wang_cubic_steps(huge, 0.25, 64), 64, "a curvature past f64 gives the cap");
}

#[test]
fn disc_polygons_stay_within_tolerance_and_grow_with_the_radius() {
    let mut rng = Rng::new(4);
    for _ in 0..2000 {
        let r = rng.range(0.001, 10_000.0);
        let tol = rng.range(0.01, 2.0);
        let n = disc_vertex_count(r, tol, u32::MAX).unwrap();
        assert!(n >= 8 && n.is_multiple_of(4), "{n}");
        // Sagitta of one edge: r · (1 − cos(π/n)), with cos(π/n) = cos of 1/(2n) turn.
        let sagitta = r * (1.0 - canon_sin_cos(1.0 / (2.0 * f64::from(n))).1);
        assert!(sagitta <= tol * (1.0 + 1e-9), "r {r}, τ {tol}, n {n}: sagitta {sagitta}");
        assert!(disc_vertex_count(r * 2.0, tol, u32::MAX).unwrap() >= n, "larger disc, more vertices");
        // Within a budget the count is the same; past it the caller is told, never given fewer.
        match disc_vertex_count(r, tol, 30) {
            Ok(m) => assert_eq!(m, n),
            Err(DiscRefusal::OverBudget { cap }) => assert!(n > cap && cap == 28, "needs {n}, cap {cap}"),
            Err(e) => panic!("{e:?}"),
        }
    }
}

#[test]
fn disc_counts_refuse_invalid_inputs_before_anything_else() {
    for (r, tol) in [
        (f64::NAN, 0.25),
        (f64::INFINITY, 0.25),
        (f64::NEG_INFINITY, 0.25),
        (1.0, f64::NAN),
        (1.0, f64::INFINITY),
        (1.0, 0.0),
        (1.0, -1.0),
        (-1.0, 0.0),
        (0.0, f64::NAN),
    ] {
        assert_eq!(disc_vertex_count(r, tol, 64), Err(DiscRefusal::InvalidInput), "r {r}, τ {tol}");
    }
    for r in [0.0, -0.0, -5.0] {
        assert_eq!(disc_vertex_count(r, 0.25, 64), Ok(8), "a point disc, r {r}");
    }
    assert_eq!(disc_vertex_count(100.0, 0.25, 8), Err(DiscRefusal::OverBudget { cap: 8 }), "8 vertices would miss τ by far");
}

/// Golden cases for the flattening tolerance, one per arm of its `max` (values exact in `f64`):
/// the draw-scale arm wins here, the minimum-feature arm there, and equal arms and zeroes agree.
#[test]
fn tolerance_golden_cases_take_the_larger_arm() {
    for (draw_scale, min_feature, golden) in [(8.0, 4.0, 2.0), (1.0, 8.0, 2.0), (4.0, 4.0, 1.0), (0.0, 0.0, 0.0)] {
        let tol = tolerance(draw_scale, min_feature);
        assert_eq!(tol, golden, "draw {draw_scale}, feature {min_feature}");
        assert!(tol >= 0.25 * draw_scale && tol >= min_feature / 4.0, "below an arm");
        assert!(tol == 0.25 * draw_scale || tol == min_feature / 4.0, "neither arm");
    }
    // Relations off the goldens: growing either input never lowers the tolerance.
    assert!(tolerance(9.0, 4.0) > tolerance(8.0, 4.0), "more draw scale, more tolerance");
    assert!(tolerance(1.0, 9.0) > tolerance(1.0, 8.0), "a larger smallest feature, more tolerance");
}
