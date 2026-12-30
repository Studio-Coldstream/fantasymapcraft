//! The hostile sweep of the generators' parameters: whatever arrives, nothing panics or hangs, a
//! parameter out of bounds is refused before any work, and accepted output is canonical land
//! inside the map's limits.

use craft_testkit::hostile::{HammerConfig, hammer};
use fantasymapcraft_base::Limits;
use fantasymapcraft_base::seed::Seed;
use fantasymapcraft_base::units::Mu;
use fantasymapcraft_geom::{GridPoint, MultiPolygon, Ring};
use fantasymapcraft_worldgen::{LandParams, MAX_RINGS, MAX_VERTICES, OutlineParams, WorldgenError, generate_land, outline_to_land};

use crate::InOrder;

fn f64_at(bytes: &[u8], k: usize) -> f64 {
    let mut b = [0u8; 8];
    for (i, slot) in b.iter_mut().enumerate() {
        *slot = bytes.get(k * 8 + i).copied().unwrap_or(0);
    }
    f64::from_le_bytes(b)
}

fn u32_at(bytes: &[u8], k: usize) -> u32 {
    let mut b = [0u8; 4];
    for (i, slot) in b.iter_mut().enumerate() {
        *slot = bytes.get(k * 4 + i).copied().unwrap_or(0);
    }
    u32::from_le_bytes(b)
}

fn valid(region: &MultiPolygon, limits: &Limits) {
    for r in region.rings() {
        assert_eq!(Ring::new(r.points().iter().copied(), limits).as_ref(), Ok(r), "not canonical");
        assert!(r.points().iter().all(|p| p.check(limits).is_ok()));
    }
}

fn seed_bytes(values: &[f64], counts: &[u32]) -> Vec<u8> {
    values.iter().flat_map(|v| v.to_le_bytes()).chain(counts.iter().flat_map(|c| c.to_le_bytes())).collect()
}

#[test]
fn land_parameters_from_hostile_bytes_are_refused_or_make_valid_land() {
    let seed = seed_bytes(&[300.0, 200.0, 0.4, 0.5, 0.5], &[3, 1]);
    hammer(&HammerConfig::new("worldgen land", 200), &seed, |bytes| {
        let limits = Limits::default();
        let counts = &bytes[bytes.len().min(40)..];
        let p = LandParams {
            width: Mu(f64_at(bytes, 0)),
            height: Mu(f64_at(bytes, 1)),
            land_share: f64_at(bytes, 2),
            roughness: f64_at(bytes, 3),
            size_spread: f64_at(bytes, 4),
            landmasses: u32_at(counts, 0),
            // Detail 0 to 10 in the sweep; the seeded
            // extent is small, so accepted runs stay quick even at the finest detail.
            detail: u32_at(counts, 1) % 11,
        };
        let checked = p.check(&limits);
        match generate_land(&p, Seed(u64::from(u32_at(counts, 2))), &limits, &InOrder) {
            Ok(land) => {
                assert!(checked.is_ok());
                valid(&land.land, &limits);
                assert!((0.0..=1.0).contains(&land.report.land_share));
            }
            Err(_) => assert!(checked.is_err(), "refused only for a parameter out of bounds"),
        }
    });
    let limits = Limits::default();
    for bad in [
        LandParams { detail: 0, ..LandParams::default() },
        LandParams { detail: 11, ..LandParams::default() },
        LandParams { landmasses: 0, ..LandParams::default() },
        LandParams { landmasses: 65, ..LandParams::default() },
        LandParams { land_share: f64::NAN, ..LandParams::default() },
        LandParams { roughness: 1.5, ..LandParams::default() },
        LandParams { width: Mu(f64::INFINITY), ..LandParams::default() },
        LandParams { width: Mu(2_000_000.0), ..LandParams::default() },
        LandParams { width: Mu(16.0), height: Mu(1000.0), ..LandParams::default() },
    ] {
        assert!(generate_land(&bad, Seed(1), &limits, &InOrder).is_err(), "{bad:?} is refused");
    }
}

#[test]
fn sketches_and_outline_parameters_from_hostile_bytes_are_refused_or_make_valid_land() {
    let mut seed = seed_bytes(&[4.0, 0.5], &[2, 1]);
    for &(x, y) in crate::outline::SKETCHES[2] {
        seed.extend_from_slice(&((x * 1024) as i32).to_le_bytes());
        seed.extend_from_slice(&((y * 1024) as i32).to_le_bytes());
    }
    hammer(&HammerConfig::new("worldgen outline", 300), &seed, |bytes| {
        let limits = Limits::default();
        let rest = &bytes[bytes.len().min(24)..];
        let shift = rest.first().map_or(0, |b| u32::from(b & 7));
        let sketch: Vec<GridPoint> = rest
            .as_chunks::<8>()
            .0
            .iter()
            .map(|c| {
                let [x0, x1, x2, x3, y0, y1, y2, y3] = *c;
                GridPoint::new(i64::from(i32::from_le_bytes([x0, x1, x2, x3])) << shift, i64::from(i32::from_le_bytes([y0, y1, y2, y3])) << shift)
            })
            .collect();
        let params = OutlineParams {
            band: Mu(f64_at(bytes, 0)),
            rockiness: f64_at(bytes, 1),
            // Detail 0 to 8 in the sweep (the out-of-bounds case is swept below).
            detail: u32_at(bytes, 4) % 9,
            inlets: u32_at(bytes, 5) % 20,
            mouths: sketch.iter().take(bytes.len() % 3).copied().collect(),
        };
        if let Ok(coast) = outline_to_land(&sketch, &params, Seed(7), &limits) {
            assert!(params.check(&limits).is_ok());
            valid(&coast.land, &limits);
            assert!(!coast.land.is_empty());
        }
    });
    let limits = Limits::default();
    let s = crate::outline::sketch(0);
    for bad in [
        OutlineParams { band: Mu(0.0), ..OutlineParams::default() },
        OutlineParams { band: Mu(f64::NAN), ..OutlineParams::default() },
        OutlineParams { rockiness: -0.1, ..OutlineParams::default() },
        OutlineParams { detail: 9, ..OutlineParams::default() },
        OutlineParams { inlets: 17, ..OutlineParams::default() },
        OutlineParams { mouths: vec![s[0]; 65], ..OutlineParams::default() },
    ] {
        assert!(outline_to_land(&s, &bad, Seed(1), &limits).is_err(), "{bad:?} is refused");
    }
    // So fine a band on so long a coast would pass the vertex limit.
    let big: Vec<GridPoint> = s.iter().map(|p| GridPoint::new(p.x * 8, p.y * 8)).collect();
    let fine = OutlineParams { band: Mu(0.25), detail: 8, ..OutlineParams::default() };
    assert!(outline_to_land(&big, &fine, Seed(1), &limits).is_err(), "too detailed is refused");
    assert!(outline_to_land(&s[..2], &OutlineParams::default(), Seed(1), &limits).is_err(), "two points enclose nothing");
    assert!(outline_to_land(&vec![s[0]; 4097], &OutlineParams::default(), Seed(1), &limits).is_err(), "too many points");
    // A sketch that crosses itself into more lobes than the ring limit, each large enough to keep:
    // refused, or land within the limits, never land that `land.fill_polygon` cannot take.
    let (n, w, h) = (1100i64, 12 * 1024, 24 * 1024);
    let mut chain: Vec<GridPoint> = (0..=n).map(|i| GridPoint::new(i * w, if i % 2 == 0 { 0 } else { h })).collect();
    chain.extend((0..=n).rev().map(|i| GridPoint::new(i * w, if i % 2 == 0 { h } else { 0 })));
    let coarse = OutlineParams { band: Mu(4.0), detail: 1, inlets: 0, ..OutlineParams::default() };
    match outline_to_land(&chain, &coarse, Seed(1), &limits) {
        Ok(coast) => {
            assert!(coast.land.rings().count() <= MAX_RINGS, "past the ring limit");
            assert!(coast.land.rings().map(|r| r.points().len()).sum::<usize>() <= MAX_VERTICES, "past the vertex limit");
        }
        Err(e) => assert!(matches!(e, WorldgenError::TooManyRings { .. } | WorldgenError::TooDetailed { .. }), "refused for its size, not {e:?}"),
    }
    let line = [GridPoint::new(0, 0), GridPoint::new(100_000, 0), GridPoint::new(200_000, 0)];
    assert!(outline_to_land(&line, &OutlineParams::default(), Seed(1), &limits).is_err(), "a sketch with no area");
}
