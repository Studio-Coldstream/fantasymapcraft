//! Canonical form of rings and polygons (CONCEPT B.6, "Order").

use fantasymapcraft_base::Limits;
use fantasymapcraft_geom::{GeomError, GridPoint, Polygon, Ring, Winding};

use crate::{Rng, pt, ring, star};

/// Every vertex of a canonical ring turns (no repeats, nothing collinear) and the first is the
/// smallest.
pub fn assert_canonical(r: &Ring) {
    let p = r.points();
    let n = p.len();
    assert!(n >= 3);
    for i in 0..n {
        let (a, b, c) = (p[(i + n - 1) % n], p[i], p[(i + 1) % n]);
        assert_ne!(a, b, "repeated vertex in {p:?}");
        let cross = i128::from(b.x - a.x) * i128::from(c.y - a.y) - i128::from(b.y - a.y) * i128::from(c.x - a.x);
        assert_ne!(cross, 0, "collinear vertex {b:?} in {p:?}");
    }
    assert_eq!(p.iter().min(), p.first(), "does not start at its smallest vertex");
}

/// An input padded with what canonical form removes: repeats, straight-through points, spikes
/// and a closing repeat.
fn padded(points: &[GridPoint], rng: &mut Rng) -> Vec<GridPoint> {
    let mut out = Vec::new();
    for (i, &p) in points.iter().enumerate() {
        let q = points[(i + 1) % points.len()];
        out.push(p);
        match rng.next_u64() % 4 {
            0 => out.push(p),
            1 if (q.x - p.x) % 2 == 0 && (q.y - p.y) % 2 == 0 => out.push(pt((p.x + q.x) / 2, (p.y + q.y) / 2)),
            // Past q along the edge and back to it: a spike of zero width.
            2 => {
                out.push(pt(p.x + 2 * (q.x - p.x), p.y + 2 * (q.y - p.y)));
                out.push(q);
            }
            _ => {}
        }
    }
    out.push(points[0]);
    out
}

#[test]
fn canonical_form_does_not_depend_on_start_direction_or_padding() {
    let mut rng = Rng::new(7);
    for _ in 0..200 {
        let (cx, cy) = (rng.int(-5000, 5000), rng.int(-5000, 5000));
        let base = star(&mut rng, cx, cy, 3000).with_winding(Winding::CounterClockwise);
        assert_canonical(&base);
        let points = base.points().to_vec();
        for k in 0..points.len() {
            let mut rotated = points.clone();
            rotated.rotate_left(k);
            for reverse in [false, true] {
                let mut input = padded(&rotated, &mut rng);
                if reverse {
                    input.reverse();
                }
                let r = Ring::new(input, &Limits::default()).unwrap();
                assert_canonical(&r);
                assert_eq!(r.with_winding(Winding::CounterClockwise), base, "rotation {k}, reversed {reverse}");
            }
        }
    }
}

#[test]
fn canonical_form_is_idempotent() {
    let mut rng = Rng::new(8);
    for _ in 0..200 {
        let r = star(&mut rng, 0, 0, 10_000);
        assert_eq!(Ring::new(r.points().iter().copied(), &Limits::default()).unwrap(), r);
        let w = r.clone().with_winding(Winding::Clockwise);
        assert_eq!(w.clone().with_winding(Winding::Clockwise), w);
        assert_eq!(Ring::new(w.points().iter().copied(), &Limits::default()).unwrap(), w);
    }
}

#[test]
fn a_ring_touching_itself_starts_at_the_same_place_from_every_rotation() {
    // Two squares sharing the corner (10, 10); then a keyhole whose smallest vertex, (−10, 0),
    // is unique while (0, 0) occurs twice; then one whose smallest vertex occurs twice.
    let shapes: [&[(i64, i64)]; 3] = [
        &[(0, 0), (10, 0), (10, 10), (20, 10), (20, 20), (10, 20), (10, 10), (0, 10)],
        &[(0, 0), (5, -5), (10, 0), (0, 0), (-5, 5), (-10, 0)],
        &[(0, 0), (5, -5), (10, 0), (0, 0), (5, 10), (0, 5)],
    ];
    for shape in shapes {
        let first = ring(shape);
        for k in 0..shape.len() {
            let mut s = shape.to_vec();
            s.rotate_left(k);
            assert_eq!(ring(&s), first, "rotation {k} of {shape:?}");
        }
    }
}

#[test]
fn degenerate_and_out_of_extent_rings_are_refused() {
    let limits = Limits::default();
    let line = [pt(0, 0), pt(5, 5), pt(10, 10), pt(3, 3)];
    assert_eq!(Ring::new(line, &limits), Err(GeomError::TooFewVertices));
    // A symmetric bow tie: its two loops cancel.
    let bow = [pt(0, 0), pt(10, 10), pt(10, 0), pt(0, 10)];
    assert_eq!(Ring::new(bow, &limits), Err(GeomError::ZeroArea));
    let far = limits.max_extent_quanta() + 1;
    assert!(matches!(Ring::new([pt(0, 0), pt(far, 0), pt(0, 1)], &limits), Err(GeomError::OutsideExtent(_))));
}

#[test]
fn polygons_wind_and_sort_their_rings_whatever_the_input() {
    let outer = ring(&[(0, 0), (0, 100), (100, 100), (100, 0)]);
    let h1 = ring(&[(10, 10), (20, 10), (20, 20), (10, 20)]);
    let h2 = ring(&[(50, 50), (50, 60), (60, 60), (60, 50)]);
    let a = Polygon::new(outer.clone(), [h2.clone(), h1.clone()]);
    let b = Polygon::new(outer.with_winding(Winding::Clockwise), [h1.with_winding(Winding::CounterClockwise), h2]);
    assert_eq!(a, b);
    assert_eq!(a.outer().winding(), Winding::CounterClockwise);
    assert!(a.holes().iter().all(|h| h.winding() == Winding::Clockwise));
    assert!(a.holes().windows(2).all(|w| w[0] < w[1]));
    assert!(a.twice_area() < a.outer().twice_area());
}

/// Counter-clockwise is as the map is seen, `y` down: right, then up the screen (smaller `y`).
#[test]
fn counter_clockwise_is_as_seen_with_y_down() {
    let r = ring(&[(0, 0), (10, 0), (10, -10)]);
    assert_eq!(r.winding(), Winding::CounterClockwise);
    assert!(r.twice_area() > 0);
}
