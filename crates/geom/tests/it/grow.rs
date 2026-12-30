//! `grow`: a region grown with round joins holds the region, and every point of its boundary is
//! the distance away from it, within the tolerance, round sharp corners too.

use fantasymapcraft_base::{Limits, Mu};
use fantasymapcraft_geom::{BoolOp, BooleanBudget, GeomError, GridPoint, MultiPolygon, Polygon, Ring, boolean, grow};

/// The distance in quanta from `p` to the boundary of `region`.
fn to_boundary(p: [f64; 2], region: &MultiPolygon) -> f64 {
    region
        .rings()
        .flat_map(|r| r.edges())
        .map(|(a, b)| {
            let (a, b) = ([a.x as f64, a.y as f64], [b.x as f64, b.y as f64]);
            let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
            let len2 = dx * dx + dy * dy;
            let t = if len2 > 0.0 { (((p[0] - a[0]) * dx + (p[1] - a[1]) * dy) / len2).clamp(0.0, 1.0) } else { 0.0 };
            let (x, y) = (a[0] + t * dx - p[0], a[1] + t * dy - p[1]);
            (x * x + y * y).sqrt()
        })
        .fold(f64::INFINITY, f64::min)
}

fn region(points: &[(i64, i64)]) -> MultiPolygon {
    let ring = Ring::new(points.iter().map(|&(x, y)| GridPoint::new(x, y)), &Limits::default()).unwrap();
    MultiPolygon::new([Polygon::new(ring, [])])
}

#[test]
fn a_grown_region_holds_the_region_and_keeps_its_distance_within_the_tolerance() {
    let (limits, budget) = (Limits::default(), BooleanBudget::default());
    // A square, a sharp spike and a ring with a hole; radii small and large against the tolerance.
    let square = region(&[(0, 0), (40_000, 0), (40_000, 40_000), (0, 40_000)]);
    let spike = region(&[(0, 0), (90_000, 2_000), (0, 4_000)]);
    let holed =
        boolean(&square, &region(&[(10_000, 10_000), (30_000, 10_000), (30_000, 30_000), (10_000, 30_000)]), BoolOp::Difference, &limits, &budget).unwrap();
    for shape in [&square, &spike, &holed] {
        for (by, tolerance) in [(2.0, 0.05), (40.0, 0.05), (400.0, 2.0)] {
            let grown = grow(shape, Mu(by), Mu(tolerance), &limits, &budget).unwrap();
            assert!(boolean(shape, &grown, BoolOp::Difference, &limits, &budget).unwrap().is_empty(), "the grown region holds the region");
            let (r, t) = (by * 1024.0, tolerance * 1024.0);
            for ring in grown.rings() {
                for (a, b) in ring.edges() {
                    // Every vertex and every chord's middle is the distance away, within the
                    // tolerance (and a few quanta of rounding).
                    let mid = [(a.x + b.x) as f64 / 2.0, (a.y + b.y) as f64 / 2.0];
                    for p in [[a.x as f64, a.y as f64], mid] {
                        let d = to_boundary(p, shape);
                        assert!(d >= r - t - 3.0 && d <= r + 3.0, "a point {d} quanta from the region, grown by {r} within {t}");
                    }
                }
            }
        }
    }
    // Nothing to grow by gives the region back; bad numbers are refused.
    assert_eq!(grow(&square, Mu(0.0), Mu(0.1), &limits, &budget).unwrap(), square);
    assert_eq!(grow(&square, Mu(-1.0), Mu(0.1), &limits, &budget), Err(GeomError::InvalidRadius));
    assert_eq!(grow(&square, Mu(1.0), Mu(f64::NAN), &limits, &budget), Err(GeomError::InvalidTolerance));
    assert!(matches!(grow(&square, Mu(1.0), Mu(0.1), &limits, &BooleanBudget { max_vertices: 3, ..budget }), Err(GeomError::TooManyVertices { .. })));
    assert!(grow(&square, Mu(2e6), Mu(0.1), &limits, &budget).is_err(), "past the map's extent");
}

#[test]
fn the_rounds_a_jagged_ring_would_add_are_refused_before_the_engine_runs() {
    // Deep, narrow teeth turn back on themselves at every tip: grown far with a fine tolerance,
    // each tip would take hundreds of points. The ring is well under the budget, its rounds are
    // not, and it is refused before any is made (whatever little survives the union).
    let (limits, budget) = (Limits::default(), BooleanBudget::default());
    let mut points = vec![(0, -10_000)];
    for k in 0..400 {
        points.push((k * 40, 0));
        points.push((k * 40 + 20, 50_000));
    }
    points.push((16_000, 0));
    points.push((16_000, -10_000));
    let saw = region(&points);
    assert!(saw.rings().map(|r| r.points().len()).sum::<usize>() < 1_000);
    let tight = BooleanBudget { max_vertices: 50_000, ..budget };
    assert!(matches!(grow(&saw, Mu(200.0), Mu(0.01), &limits, &tight), Err(GeomError::TooManyVertices { .. })));
    // A coarser tolerance makes fewer, longer steps, and the same ring fits.
    assert!(grow(&saw, Mu(200.0), Mu(20.0), &limits, &tight).is_ok());
}

#[test]
fn a_star_whose_bands_cross_in_too_many_pairs_is_refused_before_the_engine_runs() {
    // Spikes 2000 map units long round a hub of one, grown by 300: every spike's band crosses
    // every other's near the hub, so the engine's crossings grow with the square of the spikes
    // (minutes at a few thousand). Few vertices and a coarse tolerance, so only the pairs refuse.
    use fantasymapcraft_base::canon::canon_sin_cos;
    let (limits, budget) = (Limits::default(), BooleanBudget::default());
    let star = |n: usize| {
        let mut points = Vec::new();
        for k in 0..n {
            for (turn, radius) in [(k as f64 / n as f64, 1.0), ((k as f64 + 0.5) / n as f64, 2000.0)] {
                let (sin, cos) = canon_sin_cos(turn);
                points.push(((radius * cos * 1024.0).round() as i64, (radius * sin * 1024.0).round() as i64));
            }
        }
        region(&points)
    };
    let many = star(2000);
    assert!(many.rings().map(|r| r.points().len()).sum::<usize>() < budget.max_vertices);
    assert!(matches!(grow(&many, Mu(300.0), Mu(10.0), &limits, &budget), Err(GeomError::TooComplex { .. })));
    // A few spikes cross in few pairs, and grow.
    let few = star(12);
    let grown = grow(&few, Mu(300.0), Mu(10.0), &limits, &budget).unwrap();
    assert!(boolean(&few, &grown, BoolOp::Difference, &limits, &budget).unwrap().is_empty());
}

/// Under a cap of its own (`max_outline_bytes`), `grow` refuses past its bound on the outline's
/// working memory before the engine runs (#271, #277 P2b): at the bound it gives what no cap
/// gives, one byte under it it is refused with the outline's bound as the need (not the union's
/// after it). A boolean's cap (`max_bytes`) near the union's own bound refuses no halo.
#[test]
fn a_halo_past_its_byte_cap_is_refused_before_the_engine_runs() {
    let (limits, budget) = (Limits::default(), BooleanBudget::default());
    let square = region(&[(0, 0), (100_000, 0), (100_000, 100_000), (0, 100_000)]);
    let free = grow(&square, Mu(10.0), Mu(0.1), &limits, &budget).unwrap();
    let bound = fantasymapcraft_geom::grow_bound(&square, Mu(10.0), Mu(0.1), &budget).unwrap();
    assert!(bound > 0);
    let at = BooleanBudget { max_outline_bytes: bound, ..budget };
    assert_eq!(grow(&square, Mu(10.0), Mu(0.1), &limits, &at).unwrap(), free);
    let under = BooleanBudget { max_outline_bytes: bound - 1, ..budget };
    assert_eq!(grow(&square, Mu(10.0), Mu(0.1), &limits, &under), Err(GeomError::TooMuchMemory { needed: bound, cap: bound - 1 }));
    assert_eq!(fantasymapcraft_geom::grow_bound(&square, Mu(0.0), Mu(0.1), &budget), Ok(0), "nothing grown");
    // The union after the outline is a boolean's: a cap at twice its bound passes, whatever the
    // outline's bound.
    let rings: Vec<&Ring> = free.rings().collect();
    let union = fantasymapcraft_geom::loops_bound(&rings, &budget).unwrap().bytes();
    let shared = BooleanBudget { max_bytes: 2 * union, ..budget };
    assert!(2 * union < bound, "the outline's bound is the looser");
    assert_eq!(grow(&square, Mu(10.0), Mu(0.1), &limits, &shared).unwrap(), free);
}

/// The distance in quanta from `p` to the segment `a`–`b`.
fn to_segment(p: [f64; 2], a: GridPoint, b: GridPoint) -> f64 {
    let (a, b) = ([a.x as f64, a.y as f64], [b.x as f64, b.y as f64]);
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let len2 = dx * dx + dy * dy;
    let t = if len2 > 0.0 { (((p[0] - a[0]) * dx + (p[1] - a[1]) * dy) / len2).clamp(0.0, 1.0) } else { 0.0 };
    let (x, y) = (a[0] + t * dx - p[0], a[1] + t * dy - p[1]);
    (x * x + y * y).sqrt()
}

/// The least distance in quanta from the segment `p`–`q` to the boundary of `region`: zero where
/// they meet, else the least of each segment's ends' distances to the other.
fn edge_to_boundary(p: GridPoint, q: GridPoint, region: &MultiPolygon) -> f64 {
    let side =
        |o: GridPoint, a: GridPoint, b: GridPoint| (i128::from(a.x - o.x) * i128::from(b.y - o.y) - i128::from(a.y - o.y) * i128::from(b.x - o.x)).signum();
    let f = |g: GridPoint| [g.x as f64, g.y as f64];
    region
        .rings()
        .flat_map(|r| r.edges())
        .map(|(a, b)| {
            if side(p, q, a) * side(p, q, b) <= 0 && side(a, b, p) * side(a, b, q) <= 0 {
                return 0.0;
            }
            to_segment(f(p), a, b).min(to_segment(f(q), a, b)).min(to_segment(f(a), p, q)).min(to_segment(f(b), p, q))
        })
        .fold(f64::INFINITY, f64::min)
}

/// #481: at a nearly straight concave corner the engine's offset points, each rounded to the grid
/// from a direction normalised to about 14 bits, can pass each other, so its join down to the
/// corner and back no longer folds into the band: the grown ring ran in to the corner itself, a
/// sliver as long as the distance. Found on a generated coast; here that corner, closed on either
/// side (concave one way, convex the other), and a sweep of corners turned by a quantum or two at
/// the far end of edges along slopes no axis rounds exactly, either way; each as an island and as
/// a lake in a frame (the engine's hole builder), grown by several distances. The grown region
/// holds the region; every edge of it stays the distance away within the tolerance, and no point
/// along an edge lies farther than the distance and its rounding; a lake wider than twice the
/// distance is still a lake.
#[test]
fn a_nearly_straight_corner_grows_without_a_sliver_back_to_it() {
    let (limits, budget) = (Limits::default(), BooleanBudget::default());
    // Each quadrilateral with a lower bound of its inradius, in quanta.
    let corner = [(415_356, 213_656), (422_175, 196_608), (425_984, 187_086)];
    let mut quads: Vec<(MultiPolygon, f64)> =
        [(300_000, 150_000), (540_000, 250_000)].iter().map(|&far| (region(&[corner[0], corner[1], corner[2], far]), 10_000.0)).collect();
    let mut rng = crate::Rng::new(481);
    for _ in 0..200 {
        let (dx, dy) = (rng.int(-60_000, 60_000), rng.int(-60_000, 60_000));
        if dx.abs().max(dy.abs()) < 20_000 {
            continue;
        }
        let turn = [-2, -1, 1, 2][rng.int(0, 4) as usize];
        let c = (500_000, 500_000);
        let (prev, next) = ((c.0 - dx, c.1 - dy), (c.0 + dx + turn, c.1 + dy - turn));
        // A triangle, nearly, with a base of twice `(dx, dy)` and four times its length high: an
        // inradius of about 0.78 of that length.
        let wide = ((dx * dx + dy * dy) as f64).sqrt() / 2.0;
        for side in [-1i64, 1] {
            quads.push((region(&[prev, c, next, (c.0 + side * dy * 4, c.1 - side * dx * 4)]), wide));
        }
    }
    let frame = region(&[(0, 0), (1_000_000, 0), (1_000_000, 1_000_000), (0, 1_000_000)]);
    let mut shapes: Vec<(MultiPolygon, Option<f64>)> = Vec::with_capacity(2 * quads.len());
    for (quad, wide) in quads {
        shapes.push((boolean(&frame, &quad, BoolOp::Difference, &limits, &budget).unwrap(), Some(wide)));
        shapes.push((quad, None));
    }
    for (shape, lake) in &shapes {
        for (by, tolerance) in [(0.5, 0.05), (2.0, 0.05), (6.0, 0.05), (17.3, 0.1), (40.0, 0.5)] {
            let grown = grow(shape, Mu(by), Mu(tolerance), &limits, &budget).unwrap();
            let (r, t) = (by * 1024.0, tolerance * 1024.0);
            assert!(boolean(shape, &grown, BoolOp::Difference, &limits, &budget).unwrap().is_empty(), "the grown region holds the region");
            for ring in grown.rings() {
                for (a, b) in ring.edges() {
                    let d = edge_to_boundary(a, b, shape);
                    assert!(d >= r - t - 3.0, "an edge {a:?}–{b:?} of the region grown by {r} comes {d} quanta from it");
                    for k in 0..4 {
                        let p = [a.x as f64 + (b.x - a.x) as f64 * k as f64 / 4.0, a.y as f64 + (b.y - a.y) as f64 * k as f64 / 4.0];
                        let d = to_boundary(p, shape);
                        assert!(d <= r + 3.0, "a point {p:?} of the region grown by {r} lies {d} quanta from it");
                    }
                }
            }
            if lake.is_some_and(|wide| r < wide) {
                assert!(grown.polygons().iter().any(|p| !p.holes().is_empty()), "a lake wider than twice {r} is still a lake");
            }
        }
    }
}
