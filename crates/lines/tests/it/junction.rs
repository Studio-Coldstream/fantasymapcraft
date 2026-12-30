//! Where a point meets a route: the nearest point is no farther than any step or any point of a
//! segment (up to the grid's rounding), and crossings lie on both segments.

use fantasymapcraft_geom::GridPoint;
use fantasymapcraft_lines::junction::{Place, crossing, d2, nearest, project};

use crate::{Q, Stream, steps, to_steps};

/// Half a quantum's diagonal: how far rounding to the grid moves a point.
const ROUNDING: f64 = 0.7072;

#[test]
fn the_nearest_point_on_a_route_is_no_farther_than_any_step_or_segment() {
    let mut stream = Stream::new(0x11_5a);
    for case in 0..400 {
        let route = steps(&mut stream);
        let near = route[stream.word() as usize % route.len()];
        let off = |s: &mut Stream| (s.range(-30.0, 30.0) * Q as f64) as i64;
        let p = if case % 4 == 0 { near } else { GridPoint::new(near.x + off(&mut stream), near.y + off(&mut stream)) };
        let n = nearest(&route, p).unwrap();
        let dist = (n.d2 as f64).sqrt();
        // No step is nearer, and no point of any segment is nearer than the grid's rounding.
        assert!(route.iter().all(|&s| n.d2 <= d2(s, p)), "case {case}: a step is nearer");
        assert!(dist <= to_steps(p, &route) + ROUNDING, "case {case}: {dist} past the polyline's {}", to_steps(p, &route));
        match n.place {
            Place::Step(i) => assert_eq!(n.at, route[i], "case {case}"),
            Place::Segment(i) => {
                assert!(n.at != route[i] && n.at != route[i + 1], "case {case}: a projection onto a step is that step");
                assert!(to_steps(n.at, &route[i..=i + 1]) <= ROUNDING, "case {case}: the point is on its segment");
            }
        }
        // A step asked about is found as itself.
        if p == near {
            assert_eq!(n.d2, 0, "case {case}");
            assert!(matches!(n.place, Place::Step(_)), "case {case}");
        }
    }
}

#[test]
fn projections_clamp_to_the_segment_and_crossings_lie_on_both() {
    let p = |x: i64, y: i64| GridPoint::new(x * Q, y * Q);
    // Past either end, a projection is that end; across the middle, the foot of the perpendicular.
    assert_eq!(project(p(0, 0), p(10, 0), p(-5, 3)), p(0, 0));
    assert_eq!(project(p(0, 0), p(10, 0), p(15, -3)), p(10, 0));
    assert_eq!(project(p(0, 0), p(10, 0), p(4, 7)), p(4, 0));
    // An X crosses where both segments are; parallel and apart segments do not.
    assert_eq!(crossing(p(-5, 0), p(5, 0), p(0, -5), p(0, 5)), Some(p(0, 0)));
    assert_eq!(crossing(p(0, 0), p(10, 0), p(0, 1), p(10, 1)), None);
    assert_eq!(crossing(p(0, 0), p(10, 0), p(11, -5), p(11, 5)), None);
    let mut stream = Stream::new(7);
    for case in 0..300 {
        let mut q = || GridPoint::new((stream.range(-200.0, 200.0) * Q as f64) as i64, (stream.range(-200.0, 200.0) * Q as f64) as i64);
        let (a0, a1, b0, b1) = (q(), q(), q(), q());
        if let Some(x) = crossing(a0, a1, b0, b1) {
            assert!(to_steps(x, &[a0, a1]) <= ROUNDING && to_steps(x, &[b0, b1]) <= ROUNDING, "case {case}: {x:?} off a segment");
            assert_eq!(crossing(b0, b1, a0, a1).map(|y| d2(x, y) <= 2), Some(true), "case {case}: the crossing moved with the order of its segments");
        }
    }
}

/// A point exactly half a quantum off the grid rounds once, as a coordinate (half to even), so a
/// segment and its reverse, or two crossing segments in either order and direction, give the same
/// point (#186 review).
#[test]
fn half_quanta_round_as_coordinates_whatever_the_order_of_the_ends() {
    let g = GridPoint::new;
    // The foot of the perpendicular is (2.5, 1.5) quanta: (2, 2) half to even.
    let (a, b, p) = (g(1, 0), g(4, 3), g(1, 3));
    assert_eq!(project(a, b, p), g(2, 2));
    assert_eq!(project(b, a, p), g(2, 2));
    // Diagonals crossing at (2.5, 2.5) and at (3.5, -0.5) quanta.
    for (a0, a1, b0, b1, x) in [(g(0, 0), g(5, 5), g(0, 5), g(5, 0), g(2, 2)), (g(2, -2), g(5, 1), g(2, 1), g(5, -2), g(4, 0))] {
        for (s, t) in [((a0, a1), (b0, b1)), ((b0, b1), (a0, a1))] {
            for (s, t) in [(s, t), ((s.1, s.0), t), (s, (t.1, t.0)), ((s.1, s.0), (t.1, t.0))] {
                assert_eq!(crossing(s.0, s.1, t.0, t.1), Some(x), "{s:?} {t:?}");
            }
        }
    }
}
