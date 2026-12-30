//! The land generator: parameters mean what they say (E7.2), the result is reproducible (E7.1).

use fantasymapcraft_base::seed::Seed;
use fantasymapcraft_base::units::Mu;
use fantasymapcraft_base::{Limits, Parallel};
use fantasymapcraft_geom::{BoolOp, BooleanBudget, GridPoint, MultiPolygon, boolean};
use fantasymapcraft_worldgen::land::SHARE_TOLERANCE;
use fantasymapcraft_worldgen::{Land, LandParams, MAX_RINGS, MAX_VERTICES, generate_land, generate_land_within};

use crate::{InOrder, Reversed, Threads, area, digest};

fn land(params: &LandParams, seed: u64) -> Land {
    land_on(params, seed, &InOrder)
}

fn land_on(params: &LandParams, seed: u64, parallel: &dyn Parallel) -> Land {
    generate_land(params, Seed(seed), &Limits::default(), parallel).unwrap()
}

/// Small enough to run quickly in a debug build.
fn quick() -> LandParams {
    LandParams { width: Mu(600.0), height: Mu(400.0), detail: 2, ..LandParams::default() }
}

fn map_area(p: &LandParams) -> f64 {
    p.width.0 * p.height.0 * 1024.0 * 1024.0
}

fn xor_share(a: &MultiPolygon, b: &MultiPolygon, p: &LandParams) -> f64 {
    area(&boolean(a, b, BoolOp::Xor, &Limits::default(), &BooleanBudget::default()).unwrap()) / map_area(p)
}

#[test]
fn land_share_is_within_its_tolerance() {
    for (share, roughness, landmasses) in [(0.1, 0.2, 1), (0.3, 0.8, 4), (0.45, 0.5, 3), (0.7, 1.0, 7), (0.9, 0.3, 2)] {
        for seed in 1..=8 {
            let p = LandParams { land_share: share, roughness, landmasses, ..quick() };
            let made = land(&p, seed);
            let measured = area(&made.land) / map_area(&p);
            assert!((measured - share).abs() <= 0.02, "seed {seed}: asked {share}, made {measured}");
            assert!((made.report.land_share - measured).abs() < 1e-9, "the report says what was made");
            assert!(made.report.share_met(), "seed {seed}: asked {share}, made {measured}, and the report does not say the share is met");
        }
    }
    // At a zero share every seed makes the same empty land, and the report says the share is met.
    let none = land(&LandParams { land_share: 0.0, ..quick() }, 1);
    assert!(none.land.is_empty());
    assert!(none.report.share_met());
    for seed in 2..=3 {
        assert_eq!(land(&LandParams { land_share: 0.0, ..quick() }, seed).land, none.land, "seed {seed}: a new seed at zero share moves nothing");
    }
    let all = land(&LandParams { land_share: 1.0, ..quick() }, 1);
    assert!(area(&all.land) / map_area(&quick()) > 0.999, "all land fills the map");
}

#[test]
fn land_stays_inside_the_map() {
    for seed in 1..=6 {
        let p = LandParams { land_share: 0.6, roughness: 1.0, ..quick() };
        let made = land(&p, seed);
        let (w, h) = (p.width.0 as i64 * 1024, p.height.0 as i64 * 1024);
        for ring in made.land.rings() {
            assert!(ring.points().iter().all(|q| (0..=w).contains(&q.x) && (0..=h).contains(&q.y)));
        }
    }
}

#[test]
fn a_small_change_moves_the_coast_a_little() {
    let p = LandParams { land_share: 0.40, ..quick() };
    for seed in 1..=5 {
        let base_made = land(&p, seed);
        assert!(base_made.report.share_met(), "seed {seed}: the base settings meet their share");
        let base = base_made.land;
        let reseeded = xor_share(&base, &land(&p, seed + 100).land, &p);
        for nudged in
            [LandParams { land_share: 0.41, ..p }, LandParams { roughness: p.roughness + 0.01, ..p }, LandParams { size_spread: p.size_spread + 0.01, ..p }]
        {
            let nudged_made = land(&nudged, seed);
            assert!(nudged_made.report.share_met(), "seed {seed}: the nudged settings meet their share");
            let moved = xor_share(&base, &nudged_made.land, &p);
            assert!(moved > 0.0, "seed {seed}: the change changed nothing");
            assert!(moved < 0.05 && moved < reseeded / 6.0, "seed {seed}: a 1-point change moved {moved} of the map; a new seed moves {reseeded}");
        }
    }
}

#[test]
fn the_landmass_count_is_as_asked_or_reported() {
    let mut met = 0;
    let mut runs = 0;
    for landmasses in [1, 2, 3, 5, 8] {
        for seed in 1..=6 {
            let p = LandParams { landmasses, land_share: 0.35, roughness: 0.3, ..quick() };
            let report = land(&p, seed).report;
            runs += 1;
            assert_eq!(report.asked, landmasses);
            if report.landmasses == landmasses {
                met += 1;
                assert!(report.note().is_none(), "nothing to report when the count is met");
            } else {
                assert!(report.note().is_some(), "seed {seed}: asked {landmasses}, made {}, and not reported", report.landmasses);
            }
        }
    }
    assert!(met * 4 >= runs * 3, "the count was met in only {met} of {runs} generations");
}

#[test]
fn rougher_land_has_a_longer_coast() {
    let coast = |roughness: f64| -> f64 {
        (1..=4)
            .map(|seed| {
                land(&LandParams { roughness, ..quick() }, seed)
                    .land
                    .rings()
                    .flat_map(|r| r.edges().map(|(a, b)| crate::to_segment(crate::f(a), crate::f(b), crate::f(b))).collect::<Vec<_>>())
                    .sum::<f64>()
            })
            .sum()
    };
    let (smooth, middling, rough) = (coast(0.0), coast(0.5), coast(1.0));
    assert!(smooth < middling && middling < rough, "coast lengths {smooth}, {middling}, {rough}");
}

/// A landmass has gulfs and peninsulas, not only a rough rim: even at no roughness its coast is far
/// longer than a round one's about as much land.
#[test]
fn a_smooth_landmass_still_has_gulfs_and_peninsulas() {
    let p = LandParams { width: Mu(600.0), height: Mu(600.0), landmasses: 1, land_share: 0.35, roughness: 0.0, ..quick() };
    let seeds = 12u64;
    let longer = |seed| {
        let made = land(&p, seed).land;
        let coast: f64 = made.rings().flat_map(|r| r.edges()).map(|(a, b)| crate::to_segment(crate::f(a), crate::f(b), crate::f(b))).sum();
        coast / (4.0 * std::f64::consts::PI * area(&made)).sqrt()
    };
    let longer = (1..=seeds).map(longer).sum::<f64>() / seeds as f64;
    assert!(longer > 1.3, "the coast is only {longer} times a round one's");
}

#[test]
fn the_same_seed_gives_the_same_land_on_any_worker_count() {
    let p = LandParams { landmasses: 4, roughness: 0.7, ..quick() };
    let reference = land_on(&p, 7, &InOrder);
    for parallel in [&Reversed as &dyn Parallel, &Threads(1), &Threads(8)] {
        assert_eq!(land_on(&p, 7, parallel), reference);
    }
    assert_ne!(land(&p, 8).land, reference.land, "another seed, other land");
}

/// BLAKE3 of the land for seeds 1 to 3 at three settings, the last one many small landmasses at
/// low detail, where the share is fitted again after cleanup. A change of output must come with a
/// new `LAND_RECIPE` version and this digest; a difference on another target is a determinism bug.
const EXPECTED: &str = "99f58a85d68397b4ea6a23641f9bf816419953fdf559f9bc9617821b9575de1a";
const EXPECTED_WITHIN: &str = "9187a0442088dc07a1d2c2813f5ccca3a94107ba8a844a983c48e4a20999d4b8";

#[test]
fn the_land_recipe_matches_its_recorded_digest() {
    let refitted = LandParams { detail: 1, landmasses: 32, land_share: 0.1, roughness: 0.8, ..quick() };
    let lands: Vec<Land> = (1..=3)
        .flat_map(|seed| {
            [
                land(&quick(), seed),
                land(&LandParams { land_share: 0.6, roughness: 0.9, landmasses: 6, size_spread: 1.0, ..quick() }, seed),
                land(&refitted, seed),
            ]
        })
        .collect();
    let regions: Vec<&MultiPolygon> = lands.iter().map(|l| &l.land).collect();
    assert_eq!(digest(&regions), EXPECTED, "the land generator's output changed: on another target, or without a new LAND_RECIPE version");
}

/// Many small landmasses at low detail lose much of their land to the cleanup of specks; the
/// share is fitted against the cleaned land, so it is still met, or the report says it is not.
#[test]
fn the_land_share_is_met_after_cleanup_or_reported() {
    let (mut met, mut runs) = (0, 0);
    for (detail, landmasses, share) in [(1, 16, 0.1), (1, 32, 0.06), (1, 32, 0.2), (1, 64, 0.1), (1, 64, 0.2), (2, 64, 0.1)] {
        for seed in 1..=3 {
            let p = LandParams { detail, landmasses, land_share: share, roughness: 0.8, ..quick() };
            let made = land(&p, seed);
            let measured = area(&made.land) / map_area(&p);
            assert!((made.report.land_share - measured).abs() < 1e-9, "the report says what was made");
            runs += 1;
            if (measured - share).abs() <= SHARE_TOLERANCE {
                met += 1;
                assert!(made.report.share_met());
            } else {
                assert!(
                    !made.report.share_met() && made.report.note().is_some(),
                    "detail {detail}, {landmasses} landmasses, seed {seed}: asked {share}, made {measured}, not reported"
                );
            }
        }
    }
    assert!(met * 4 >= runs * 3, "the share was met in only {met} of {runs} generations");
}

/// At the finest detail, settings that make much land and much coast stay within
/// `land.fill_polygon`'s caps, and the report counts the vertices it made and the polygons
/// it kept. Dropped-islet accounting is exercised at the internal cleanup boundary.
#[test]
fn the_finest_detail_land_stays_within_its_caps_and_reports_its_vertices() {
    let params = [
        LandParams { width: Mu(100.0), height: Mu(100.0), detail: 10, landmasses: 64, roughness: 1.0, land_share: 0.5, size_spread: 1.0 },
        LandParams { detail: 10, ..quick() },
    ];
    for p in &params {
        for seed in 1..=2 {
            let made = land(p, seed);
            let vertices: usize = made.land.rings().map(|r| r.points().len()).sum();
            assert!(vertices > 0, "seed {seed}: the finest detail makes land");
            assert_eq!(made.report.vertices, vertices, "seed {seed}: the report counts the land's vertices");
            assert!(vertices <= MAX_VERTICES, "seed {seed}: {vertices} vertices past the cap {MAX_VERTICES}");
            assert!(made.land.rings().count() <= MAX_RINGS, "seed {seed}: past the ring cap {MAX_RINGS}");
            assert_eq!(
                made.report.landmasses + made.report.islets,
                u32::try_from(made.land.polygons().len()).unwrap_or(u32::MAX),
                "seed {seed}: landmasses and islets count the polygons kept"
            );
        }
    }
}

/// The report classifies every kept polygon as a landmass or an islet, at moderate and at
/// speck-losing settings alike, and both kinds occur.
#[test]
fn the_reported_landmasses_and_islets_count_every_polygon() {
    let (mut saw_landmass, mut saw_islet) = (false, false);
    for (detail, landmasses, share, roughness) in
        [(2, 1, 0.35, 0.3), (2, 3, 0.4, 0.5), (2, 8, 0.35, 0.3), (2, 6, 0.6, 0.9), (1, 32, 0.1, 0.8), (1, 64, 0.2, 0.8)]
    {
        for seed in 1..=3 {
            let p = LandParams { detail, landmasses, land_share: share, roughness, ..quick() };
            let made = land(&p, seed);
            let (report, polygons) = (&made.report, made.land.polygons().len());
            assert_eq!(
                report.landmasses + report.islets,
                u32::try_from(polygons).unwrap_or(u32::MAX),
                "detail {detail}, {landmasses} landmasses asked, seed {seed}: {} landmasses and {} islets for {polygons} polygons",
                report.landmasses,
                report.islets
            );
            saw_landmass |= report.landmasses > 0;
            saw_islet |= report.islets > 0;
        }
    }
    assert!(saw_landmass && saw_islet, "both landmasses and islets occur");
}

/// Areas in a box of [`quick`]'s sides: an L, a ring with a hole, and a long bent strip.
fn areas() -> Vec<MultiPolygon> {
    let rings = |rings: &[&[(i64, i64)]]| {
        let loops: Vec<Vec<GridPoint>> = rings.iter().map(|r| r.iter().map(|&(x, y)| GridPoint::new(x * 1024, y * 1024)).collect()).collect();
        MultiPolygon::from_loops(&loops, &Limits::default(), &BooleanBudget::default()).unwrap()
    };
    vec![
        rings(&[&[(0, 0), (240, 0), (240, 230), (600, 230), (600, 400), (0, 400)]]),
        rings(&[&[(0, 0), (600, 0), (600, 400), (0, 400)], &[(220, 140), (220, 260), (380, 260), (380, 140)]]),
        rings(&[&[(0, 0), (90, 0), (120, 300), (600, 280), (600, 390), (20, 400)]]),
    ]
}

/// N-W-17: land made in an area is all in it, meets the share of its ground, and has a coast of its own, which follows the
/// area's edge no more than land does the map's border.
#[test]
fn land_within_an_area_keeps_to_it_with_a_coast_of_its_own() {
    for (i, ground) in areas().iter().enumerate() {
        for share in [0.25, 0.5, 0.8] {
            for seed in 1..=6 {
                let p = LandParams { land_share: share, landmasses: 1 + seed as u32 % 3, ..quick() };
                let made = generate_land_within(&p, ground, Seed(seed), &Limits::default(), &InOrder).unwrap();
                let outside = boolean(&made.land, ground, BoolOp::Difference, &Limits::default(), &BooleanBudget::default()).unwrap();
                // A corner put on the grid may lie a step of it past a slanted edge.
                assert!(area(&outside) < 1e-6 * area(ground), "area {i}, seed {seed}: {}", area(&outside));
                let measured = area(&made.land) / area(ground);
                assert!((measured - share).abs() <= SHARE_TOLERANCE, "area {i}, seed {seed}: {measured} of {share}");
                assert!((made.report.land_share - measured).abs() < 1e-9);
                let same = generate_land_within(&p, ground, Seed(seed), &Limits::default(), &Threads(3)).unwrap();
                assert_eq!(same, made, "on any workers");
                if share <= 0.5 {
                    let (along, all) = coast_along(&made.land, ground);
                    assert!(along < 0.1 * all, "area {i}, share {share}, seed {seed}: {along} of {all} is the area's edge");
                }
            }
        }
    }
    let p = LandParams { land_share: 1.0, ..quick() };
    for ground in areas() {
        let all = generate_land_within(&p, &ground, Seed(1), &Limits::default(), &InOrder).unwrap();
        assert!(area(&all.land) > 0.99 * area(&ground), "all land fills the area");
    }
    // Holes far smaller than what cleanup fills in the land's own noise stay without land.
    let mu = |x: i64, y: i64| GridPoint::new(x * 1024, y * 1024);
    let hole = |x: i64, y: i64| vec![mu(x, y), mu(x, y + 1), mu(x + 1, y + 1), mu(x + 1, y)];
    let mut rings = vec![vec![mu(0, 0), mu(600, 0), mu(600, 400), mu(0, 400)]];
    rings.extend((1..6).flat_map(|i| (1..4).map(move |j| (i, j))).map(|(i, j)| hole(i * 100, j * 100)));
    let ground = MultiPolygon::from_loops(&rings, &Limits::default(), &BooleanBudget::default()).unwrap();
    assert_eq!(ground.rings().count(), 16);
    let all = generate_land_within(&LandParams { detail: 1, ..p }, &ground, Seed(1), &Limits::default(), &InOrder).unwrap();
    let outside = boolean(&all.land, &ground, BoolOp::Difference, &Limits::default(), &BooleanBudget::default()).unwrap();
    assert!(outside.is_empty() && !all.land.is_empty());
}

/// How much of `land`'s coast lies on `ground`'s edge, and how long it is.
fn coast_along(land: &MultiPolygon, ground: &MultiPolygon) -> (f64, f64) {
    let edges = |m: &MultiPolygon| -> Vec<(GridPoint, GridPoint)> {
        m.rings().flat_map(|r| r.points().iter().zip(r.points().iter().cycle().skip(1)).map(|(a, b)| (*a, *b)).collect::<Vec<_>>()).collect()
    };
    let near = |p: (f64, f64), (a, b): &(GridPoint, GridPoint)| {
        let (dx, dy) = ((b.x - a.x) as f64, (b.y - a.y) as f64);
        let (ex, ey) = (p.0 - a.x as f64, p.1 - a.y as f64);
        let t = ((ex * dx + ey * dy) / (dx * dx + dy * dy)).clamp(0.0, 1.0);
        (ex - t * dx).abs() + (ey - t * dy).abs() < 1024.0
    };
    let (border, mut along, mut all) = (edges(ground), 0.0, 0.0);
    for (a, b) in edges(land) {
        let (dx, dy) = ((b.x - a.x) as f64, (b.y - a.y) as f64);
        let long = (dx * dx + dy * dy).sqrt();
        all += long;
        if border.iter().any(|e| near(((a.x + b.x) as f64 / 2.0, (a.y + b.y) as f64 / 2.0), e)) {
            along += long;
        }
    }
    (along, all)
}

/// The same land in the same area on every target, as the whole map's ([`the_land_recipe_matches_its_recorded_digest`]).
#[test]
fn land_within_an_area_matches_its_recorded_digest() {
    let lands: Vec<Land> = areas().iter().map(|ground| generate_land_within(&quick(), ground, Seed(1), &Limits::default(), &InOrder).unwrap()).collect();
    let regions: Vec<&MultiPolygon> = lands.iter().map(|l| &l.land).collect();
    assert_eq!(digest(&regions), EXPECTED_WITHIN, "the output changed: on another target, or without a new LAND_RECIPE version");
}
