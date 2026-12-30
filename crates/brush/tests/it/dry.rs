//! The body's rule for a segment with area, which the wet pass follows (P1 PR 4).

use fantasymapcraft_base::{Limits, Mu};
use fantasymapcraft_brush::{BodyBudget, BrushError, Chain, ChainVertex, body, segment_has_area};
use fantasymapcraft_brush_model::recipe::Nib;
use fantasymapcraft_geom::GridPoint;

use crate::solid_rough;

fn limits() -> Limits {
    Limits::default()
}

#[test]
fn segment_has_area_is_the_bodys_rule() {
    let tolerance = Mu(0.25);
    let budget = BodyBudget::of(&solid_rough().budget);
    let tau = 256.0;
    // Radii around the disc-count steps of B.6 and below a quantum, where discs collapse.
    let step = |k: f64| 2.0 * tau * (4.0 * k / std::f64::consts::PI) * (4.0 * k / std::f64::consts::PI);
    let mut radii = vec![0.0, 0.3, 0.49, 0.5, 0.51, 0.7, 0.71, 0.75, 1.0, 1.2, 1.5, 2.0, 3.0];
    for k in [2.0, 3.0] {
        radii.extend([step(k) - 0.5, step(k), step(k) + 0.5]);
    }
    let mut state = 99u64;
    let mut next = |m: u64| {
        state = state.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (state >> 33) % m
    };
    let mut cases = Vec::new();
    for _ in 0..600 {
        let ra = radii[next(radii.len() as u64) as usize];
        let rb = if next(3) == 0 { ra } else { radii[next(radii.len() as u64) as usize] };
        let a = GridPoint::new(next(7) as i64 - 3, next(7) as i64 - 3);
        // Collinear runs, taps and short hops.
        let b = match next(4) {
            0 => a,
            1 => GridPoint::new(a.x + next(4) as i64, a.y),
            2 => GridPoint::new(a.x + next(3) as i64, a.y + next(3) as i64),
            _ => GridPoint::new(a.x + next(40) as i64 - 20, a.y + next(40) as i64 - 20),
        };
        cases.push((a, ra, b, rb));
    }
    let (mut with, mut without) = (0, 0);
    for (a, ra, b, rb) in cases {
        let v = |pos, radius| ChainVertex { pos, u: 0.0, t_ms: 0.0, pressure: 1.0, speed: 0.0, size: 1.0, load: 1.0, roughness: 1.0, radius };
        let chain = Chain { vertices: if a == b && ra == rb { vec![v(a, ra)] } else { vec![v(a, ra), v(b, rb)] }, stable_segments: 0 };
        let region = body(&chain, Nib::Round, tolerance, &limits(), &budget).unwrap();
        let has = segment_has_area(a, ra, b, rb, tolerance, &budget).unwrap();
        assert_eq!(has, !region.is_empty(), "{a:?} r {ra} → {b:?} r {rb}");
        if has { with += 1 } else { without += 1 }
    }
    assert!(with > 20 && without > 20, "both sides of the rule are exercised: {with} with, {without} without");
    assert_eq!(segment_has_area(GridPoint::new(0, 0), f64::NAN, GridPoint::new(1, 0), 1.0, tolerance, &budget), Err(BrushError::BadRadius));
}
