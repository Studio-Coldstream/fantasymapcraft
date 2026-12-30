//! A lake's ragged bank (`lake`): within the band of its sketch, its corners rounded and moved.

use fantasymapcraft_base::{Limits, Seed, units::Mu};
use fantasymapcraft_geom::{GridPoint, MultiPolygon};
use fantasymapcraft_worldgen::{OutlineParams, WorldgenError, ragged_lake};

use crate::{area, f, to_loop};

const BAND: f64 = 30.0;

/// A lake's five corners.
fn sketch() -> Vec<GridPoint> {
    [[-200, 50], [100, 20], [220, 180], [60, 300], [-180, 260]].map(|[x, y]| GridPoint::new(x * 1024, y * 1024)).to_vec()
}

fn lake(sketch: &[GridPoint], band: f64, rockiness: f64, seed: u64) -> Result<MultiPolygon, WorldgenError> {
    let params = OutlineParams { band: Mu(band), rockiness, inlets: 0, ..OutlineParams::default() };
    ragged_lake(sketch, &params, Seed(seed), &Limits::default())
}

fn length(ring: &[(f64, f64)]) -> f64 {
    let far = |(a, b): (&(f64, f64), &(f64, f64))| ((b.0 - a.0) * (b.0 - a.0) + (b.1 - a.1) * (b.1 - a.1)).sqrt();
    ring.iter().zip(ring.iter().cycle().skip(1)).map(far).sum()
}

#[test]
fn a_ragged_bank_keeps_to_its_band_and_leaves_the_straight_sides_and_corners() {
    let corners = sketch();
    let drawn: Vec<(f64, f64)> = corners.iter().map(|p| f(*p)).collect();
    let band = BAND * 1024.0;
    for seed in 1..=8 {
        let mut last = 0.0;
        for rockiness in [0.5, 1.0] {
            let made = lake(&corners, BAND, rockiness, seed).unwrap();
            assert_eq!(made.polygons().len(), 1, "seed {seed}: one lake");
            let bank: Vec<(f64, f64)> = made.polygons()[0].outer().points().iter().map(|p| f(*p)).collect();
            assert!(bank.iter().all(|p| to_loop(*p, &drawn) <= band), "seed {seed}: within its band");
            // Most corners are gone, and the bank is seldom along the straight side drawn.
            let kept = drawn.iter().filter(|c| to_loop(**c, &bank) < band / 8.0).count();
            assert!(kept <= 2, "seed {seed}, {rockiness}: {kept} corners stay");
            let along = bank.iter().filter(|p| to_loop(**p, &drawn) < band / 16.0).count();
            assert!(2 * along < bank.len(), "seed {seed}, {rockiness}: {along} of {} points on the sides", bank.len());
            let long = length(&bank);
            assert!(long > last, "seed {seed}: more ragged is longer");
            last = long;
        }
    }
    assert_eq!(lake(&corners, BAND, 1.0, 3).unwrap(), lake(&corners, BAND, 1.0, 3).unwrap());
    assert_ne!(lake(&corners, BAND, 1.0, 3).unwrap(), lake(&corners, BAND, 1.0, 4).unwrap());
}

#[test]
fn hostile_lakes_are_refused_or_keep_to_the_limits() {
    let corners = sketch();
    let limits = Limits::default();
    let most = limits.max_extent_quanta();
    let past: Vec<GridPoint> = vec![GridPoint::new(most + 1, 0); 3];
    let flat = [GridPoint::new(0, 0), GridPoint::new(1024, 0), GridPoint::new(4096, 0)];
    let long: Vec<GridPoint> = corners.iter().map(|p| GridPoint::new(p.x * 1000, p.y * 1000)).collect();
    assert!(lake(&corners[..2], BAND, 1.0, 1).is_err() && lake(&past, BAND, 1.0, 1).is_err() && lake(&flat, BAND, 1.0, 1).is_err());
    assert!(lake(&corners, BAND, 1.5, 1).is_err() && lake(&corners, f64::NAN, 1.0, 1).is_err() && lake(&long, 0.25, 1.0, 1).is_err());
    // A sketch that crosses itself, one at the limits, and a band far wider than the lake.
    let crossed = [corners[0], corners[2], corners[1], corners[3], corners[4]];
    let corner = [[most, most], [most - 200_000, most], [most - 100_000, most - 200_000]].map(|[x, y]| GridPoint::new(x, y));
    for (sketch, band) in [(&crossed[..], BAND), (&corner[..], BAND), (&corners[..], 10_000.0)] {
        if let Ok(made) = lake(sketch, band, 1.0, 5) {
            assert!(area(&made) > 0.0 && made.rings().flat_map(|r| r.points()).all(|p| p.check(&limits).is_ok()));
        }
    }
}
