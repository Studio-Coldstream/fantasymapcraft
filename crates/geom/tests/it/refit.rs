//! The refit of a region for close views: rounder where it runs smoothly, whole and the same from
//! every area, and untouched elsewhere.

use std::collections::BTreeSet;

use fantasymapcraft_base::{Limits, Mu};
use fantasymapcraft_geom::{BooleanBudget, GridPoint, GridRect, MultiPolygon, Refit, Ring, disc, refit};

use crate::Rng;

fn whole(region: &MultiPolygon) -> GridRect {
    region.bounds().unwrap()
}

fn refitted(region: &MultiPolygon, area: GridRect, tolerance: f64, most: f64) -> Option<MultiPolygon> {
    refit(region, &Refit { area, tolerance, most }, &Limits::default(), &mut |_| true)
}

/// Coasts of overlapping discs and blobs of many sizes, stepped coarsely: lakes, channels, points
/// that touch, corners where two meet.
fn coast(rng: &mut Rng) -> MultiPolygon {
    let limits = Limits::default();
    let loops: Vec<Vec<GridPoint>> = (0..40)
        .map(|_| {
            let at = GridPoint::new(rng.int(-30_000, 30_000), rng.int(-30_000, 30_000));
            let (r, t) = (rng.int(2, 9) as f64, rng.int(2, 40) as f64 / 100.0);
            let ring = disc(at, Mu(r), Mu(t), 4096, &limits).unwrap();
            let shake = rng.int(1, 600);
            ring.points().iter().map(|p| GridPoint::new(p.x + rng.int(0, shake), p.y + rng.int(0, shake))).collect()
        })
        .collect();
    MultiPolygon::from_loops(&loops, &limits, &BooleanBudget::default()).unwrap()
}

/// Every pair of edges that meet anywhere but at a vertex both end at.
fn crossings(region: &MultiPolygon) -> usize {
    let edges: Vec<(GridPoint, GridPoint)> = region.rings().flat_map(Ring::edges).collect();
    let side =
        |o: GridPoint, u: GridPoint, v: GridPoint| (i128::from(u.x - o.x) * i128::from(v.y - o.y) - i128::from(u.y - o.y) * i128::from(v.x - o.x)).signum();
    let on = |p: GridPoint, (a, b): (GridPoint, GridPoint)| side(a, b, p) == 0 && GridRect::new(a, b).contains(p) && p != a && p != b;
    let mut n = 0;
    for (i, &e) in edges.iter().enumerate() {
        for &f in edges.iter().skip(i + 1) {
            if !GridRect::new(e.0, e.1).intersects(&GridRect::new(f.0, f.1)) {
                continue;
            }
            let proper = side(e.0, e.1, f.0) * side(e.0, e.1, f.1) < 0 && side(f.0, f.1, e.0) * side(f.0, f.1, e.1) < 0;
            n += usize::from(proper || on(e.0, f) || on(e.1, f) || on(f.0, e) || on(f.1, e));
        }
    }
    n
}

/// CO2c (E2.8): seen close, a round coast stored as a polygon is drawn nearly round, through every
/// point it had.
#[test]
fn a_round_coast_is_drawn_rounder_through_its_own_points() {
    let limits = Limits::default();
    let radius = 20.0 * 1024.0;
    let ring = disc(GridPoint::new(0, 0), Mu(20.0), Mu(0.25), 4096, &limits).unwrap();
    let region = MultiPolygon::from_loops(&[ring.points().to_vec()], &limits, &BooleanBudget::default()).unwrap();
    let off = |r: &MultiPolygon| {
        let middle = |(a, b): (GridPoint, GridPoint)| {
            let (x, y) = ((a.x + b.x) as f64 / 2.0, (a.y + b.y) as f64 / 2.0);
            (x * x + y * y).sqrt()
        };
        r.rings().flat_map(Ring::edges).map(|e| (middle(e) - radius).abs()).fold(0.0, f64::max)
    };
    let close = refitted(&region, whole(&region), 8.0, 400.0).unwrap();
    assert!(off(&close) * 5.0 < off(&region), "{} {}", off(&close), off(&region));
    let points: BTreeSet<GridPoint> = close.rings().flat_map(|r| r.points().to_vec()).collect();
    assert!(ring.points().iter().all(|p| points.contains(p)));
}

/// A shape that means its corners and straight sides keeps them, and a view that cannot show the
/// difference gets the stored region.
#[test]
fn corners_straight_shapes_and_far_views_are_left_alone() {
    let limits = Limits::default();
    let square = [(0, 0), (9000, 0), (9000, 9000), (0, 9000)].map(|(x, y)| GridPoint::new(x, y));
    let square = MultiPolygon::from_loops(&[square], &limits, &BooleanBudget::default()).unwrap();
    assert_eq!(refitted(&square, whole(&square), 1.0, 1e9), None);
    // A hexadecagon some 60 units across: its curves would leave the sides by more than `most`.
    let wide = disc(GridPoint::new(0, 0), Mu(30.0), Mu(0.6), 4096, &limits).unwrap();
    let wide = MultiPolygon::from_loops(&[wide.points().to_vec()], &limits, &BooleanBudget::default()).unwrap();
    assert_eq!(refitted(&wide, whole(&wide), 1.0, 100.0), None);
    assert!(refitted(&wide, whole(&wide), 1.0, 2000.0).is_some());
    assert_eq!(refitted(&wide, whole(&wide), 2000.0, 2000.0), None);
}

/// Over coasts with channels, lakes and points that touch: the refit crosses itself nowhere the
/// stored region does not, and every area draws the boundary in it as the whole does.
#[test]
fn a_refit_never_crosses_itself_and_every_area_draws_it_alike() {
    let mut rng = Rng::new(0xC02C);
    let mut curved = 0;
    for round in 0..60 {
        let region = coast(&mut rng);
        assert_eq!(crossings(&region), 0, "the stored coast of round {round}");
        let Some(all) = refitted(&region, whole(&region), 4.0, 600.0) else { continue };
        curved += 1;
        assert_eq!(crossings(&all), 0, "round {round}");
        assert_eq!(all.rings().count(), region.rings().count());
        let corner = GridPoint::new(rng.int(-30_000, 10_000), rng.int(-30_000, 10_000));
        let area = GridRect::new(corner, GridPoint::new(corner.x + 20_000, corner.y + 20_000));
        let part = refitted(&region, area, 4.0, 600.0).unwrap_or_else(|| region.clone());
        let within = |r: &MultiPolygon| -> BTreeSet<(GridPoint, GridPoint)> {
            r.rings().flat_map(Ring::edges).filter(|(a, b)| GridRect::new(*a, *b).intersects(&area)).collect()
        };
        assert_eq!(within(&all), within(&part), "round {round}");
    }
    assert!(curved > 50, "{curved}");
}

/// A coast that reaches the farthest place a map may have is drawn straight where its curve would
/// go past it, and as curves elsewhere.
#[test]
fn a_coast_at_the_limit_keeps_the_rest_of_the_land_curved() {
    let limits = Limits::default();
    let far = limits.max_extent_quanta();
    let ring = disc(GridPoint::new(0, 0), Mu(5.0), Mu(0.25), 4096, &limits).unwrap();
    // The outline through the middles of its sides has a side, not a corner, farthest right.
    let points = ring.points();
    let turned: Vec<GridPoint> = points.iter().zip(points.iter().cycle().skip(1)).map(|(a, b)| GridPoint::new(a.x + b.x, a.y + b.y)).collect();
    let right = turned.iter().map(|p| p.x).max().unwrap();
    let edge: Vec<GridPoint> = turned.iter().map(|p| GridPoint::new(p.x + far - right, p.y)).collect();
    let both = MultiPolygon::from_loops(&[turned.clone(), edge], &limits, &BooleanBudget::default()).unwrap();
    let alone = MultiPolygon::from_loops(&[turned], &limits, &BooleanBudget::default()).unwrap();
    let all = refitted(&both, whole(&both), 8.0, 1000.0).unwrap();
    let inland = refitted(&alone, whole(&alone), 8.0, 1000.0).unwrap();
    assert!(all.polygons().contains(&inland.polygons()[0]));
    assert_eq!(whole(&all).max().x, far);
}
