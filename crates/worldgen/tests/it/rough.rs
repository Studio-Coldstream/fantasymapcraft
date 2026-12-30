//! A rough edge (`rough`): an outline moved in and out by noise fixed on the map.

use fantasymapcraft_base::Limits;
use fantasymapcraft_geom::{BooleanBudget, GridPoint, MultiPolygon};
use fantasymapcraft_worldgen::{RoughEdge, WorldgenError, rough_edge};

use crate::{area, contains, f, to_loop};

const Q: i64 = 1024;
const EDGE: RoughEdge = RoughEdge { out: 20.0 * Q as f64, inward: 12.0 * Q as f64, notch: 60.0 * Q as f64, beyond: 0.0, seed: 7 };

/// The box from (`x0`, `y0`) to (`x1`, `y1`) map units.
fn block(x0: i64, y0: i64, x1: i64, y1: i64) -> MultiPolygon {
    let ring = [[x0, y0], [x1, y0], [x1, y1], [x0, y1]].map(|[x, y]| GridPoint::new(x * Q, y * Q));
    MultiPolygon::from_loops(&[ring], &Limits::default(), &BooleanBudget::default()).unwrap()
}

fn rough(of: &MultiPolygon, edge: &RoughEdge) -> Result<MultiPolygon, WorldgenError> {
    rough_edge(of, edge, &Limits::default(), &BooleanBudget::default())
}

fn length(of: &MultiPolygon) -> f64 {
    let far = |(a, b): (GridPoint, GridPoint)| {
        let (dx, dy) = ((b.x - a.x) as f64, (b.y - a.y) as f64);
        (dx * dx + dy * dy).sqrt()
    };
    of.rings().flat_map(|r| r.edges()).map(far).sum()
}

#[test]
fn a_rough_edge_wanders_both_ways_about_the_outline_and_no_farther_than_asked() {
    let plain = block(-300, -200, 300, 200);
    let ring: Vec<_> = plain.rings().next().unwrap().points().iter().map(|p| f(*p)).collect();
    let made = rough(&plain, &EDGE).unwrap();
    let (mut out, mut inward) = (0.0_f64, 0.0_f64);
    for p in made.rings().flat_map(|r| r.points()) {
        let far = to_loop(f(*p), &ring);
        if contains(&plain, f(*p)) { inward = inward.max(far) } else { out = out.max(far) }
    }
    assert!(out <= EDGE.out + 2.0 && inward <= EDGE.inward + 2.0, "{out} out, {inward} in");
    assert!(out > EDGE.out / 3.0 && inward > EDGE.inward / 3.0, "{out} out, {inward} in: it moves visibly");
    assert!(length(&made) > 1.1 * length(&plain));
    assert!((area(&made) / area(&plain) - 1.0).abs() < 0.1, "about where it was");
    assert_eq!(rough(&plain, &EDGE).unwrap(), made);
    assert_ne!(rough(&plain, &RoughEdge { seed: 8, ..EDGE }).unwrap(), made);
}

/// Two outlines that share a stretch of edge have the same rough edge there, and one a little wider,
/// said to be so, a parallel one.
#[test]
fn outlines_agree_where_their_edges_meet() {
    let near = |of: &MultiPolygon, y: i64, to: &MultiPolygon| {
        let rings: Vec<Vec<_>> = to.rings().map(|r| r.points().iter().map(|p| f(*p)).collect()).collect();
        let along = of.rings().flat_map(|r| r.points()).filter(|p| p.x.abs() < 150 * Q && (p.y - y * Q).abs() < 40 * Q);
        let far: Vec<f64> = along.map(|p| rings.iter().map(|r| to_loop(f(*p), r)).fold(f64::MAX, f64::min)).collect();
        assert!(far.len() > 20);
        (far.iter().copied().fold(f64::MAX, f64::min), far.iter().copied().fold(0.0, f64::max))
    };
    let made = rough(&block(-300, -200, 300, 200), &EDGE).unwrap();
    let beside = rough(&block(-260, -200, 420, 90), &EDGE).unwrap();
    assert!(near(&beside, -200, &made).1 < 3.0 * Q as f64);
    let wider = rough(&block(-310, -210, 310, 210), &RoughEdge { beyond: 10.0 * Q as f64, ..EDGE }).unwrap();
    let (least, most) = near(&wider, -210, &made);
    assert!(least > 0.0 && most <= 11.0 * Q as f64, "{least} to {most} quanta apart");
}

#[test]
fn an_outline_too_long_for_its_notches_is_refused_and_one_at_the_limits_stays_in_them() {
    let long = block(-900_000, 0, 900_000, 10);
    assert!(matches!(rough(&long, &RoughEdge { notch: 5.0 * Q as f64, ..EDGE }), Err(WorldgenError::TooDetailed { .. })));
    let most = Limits::default().max_extent_quanta();
    let at_edge = rough(&block(most / Q - 200, 0, most / Q, 200), &EDGE).unwrap();
    assert!(at_edge.rings().flat_map(|r| r.points()).all(|p| p.x <= most));
}
