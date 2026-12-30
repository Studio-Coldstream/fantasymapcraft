//! The hostile-input sweep: whatever arrives, nothing panics or hangs, and what is accepted is
//! canonical.

use craft_testkit::hostile::{HammerConfig, hammer};
use fantasymapcraft_base::{Limits, Mu};
use fantasymapcraft_brush::{BodyBudget, Chain, ChainVertex, OutTaper, TaperedSeg, body, capsule_depth, ribbon_body};
use fantasymapcraft_brush_model::recipe::{Length, Nib};
use fantasymapcraft_brush_model::{Device, Knot, Part};
use fantasymapcraft_geom::{BooleanBudget, GridPoint, Ring};

use crate::{ribbon, solid_rough};

fn budget() -> BodyBudget {
    BodyBudget {
        max_chain_vertices: 512,
        max_disc_vertices: 64,
        max_vertices_per_mu: 65_536,
        boolean: BooleanBudget { max_vertices: 20_000, max_segment_pairs: 200_000, ..BooleanBudget::default() },
    }
}

/// Bytes as numbers of every kind: raw bit patterns (NaN, infinities and subnormals included).
fn floats(bytes: &[u8]) -> Vec<f64> {
    bytes.as_chunks::<8>().0.iter().map(|c| f64::from_bits(u64::from_le_bytes(*c))).collect()
}

fn canonical(region: &fantasymapcraft_geom::MultiPolygon) {
    let limits = Limits::default();
    region.rings().for_each(|r| assert_eq!(Ring::new(r.points().iter().copied(), &limits).as_ref(), Ok(r), "body ring not canonical"));
}

#[test]
fn capsule_depth_and_body_from_hostile_numbers() {
    let seed: Vec<u8> = [0.0f64, 0.0, 10.0, 0.0, 1.0, 5.0, 0.0, 1.05, 2048.0, -4096.0, 300.0, 0.25].iter().flat_map(|v| v.to_le_bytes()).collect();
    hammer(&HammerConfig::new("brush capsule and body", 3000), &seed, |bytes| {
        let f = floats(bytes);
        if let [ax, ay, bx, by, r0, r1, px, py, ..] = f[..] {
            let _ = capsule_depth(&TaperedSeg { a: [ax, ay], b: [bx, by], r0, r1 }, [px, py]);
            // The same numbers at a readable scale, as a chain of raw vertices.
            let grid = |v: f64| (v % 1e7) as i64;
            let vertices: Vec<ChainVertex> = f
                .as_chunks::<3>()
                .0
                .iter()
                .take(40)
                .map(|c| ChainVertex {
                    pos: GridPoint::new(grid(c[0]), grid(c[1])),
                    u: 0.0,
                    t_ms: 0.0,
                    pressure: 1.0,
                    speed: 0.0,
                    size: 1.0,
                    load: 1.0,
                    roughness: 1.0,
                    radius: c[2],
                })
                .collect();
            let tolerance = Mu(f.last().copied().unwrap_or(0.25));
            for chain in [
                Chain { vertices: vertices.clone(), stable_segments: 0 },
                Chain { vertices: vertices.iter().map(|v| ChainVertex { radius: v.radius.abs() % 5000.0, ..*v }).collect(), stable_segments: 7 },
            ] {
                for tolerance in [tolerance, Mu(0.25)] {
                    if let Ok(region) = body(&chain, Nib::Round, tolerance, &Limits::default(), &budget()) {
                        canonical(&region);
                    }
                }
            }
        }
    });
}

#[test]
fn ribbons_from_hostile_knots() {
    let seed: Vec<u8> = (0..20u32)
        .flat_map(|i| [(i * 3000).to_le_bytes(), ((i % 2) * 5000).to_le_bytes(), (i * 3100).to_le_bytes(), (40_000 + i).to_le_bytes()].concat())
        .collect();
    hammer(&HammerConfig::new("brush ribbons", 2000), &seed, |bytes| {
        let word = |c: &[u8]| i32::from_le_bytes([c[0], c[1], c[2], c[3]]);
        let head = bytes.first().copied().unwrap_or(0);
        let shift = u32::from(head & 7) * 3;
        // u follows the bytes, so it sometimes runs backwards; coordinates sometimes leave the map.
        let knots: Vec<Knot> = bytes
            .as_chunks::<16>()
            .0
            .iter()
            .map(|c| Knot {
                x: i64::from(word(&c[0..4])) << shift,
                y: i64::from(word(&c[4..8])) << shift,
                u: i64::from(word(&c[8..12])),
                dt_ms: u32::from(c[12]),
                pressure: u16::from_le_bytes([c[12], c[13]]),
                tilt_x: 0,
                tilt_y: 0,
                twist: 0,
                speed: u32::from_le_bytes([c[12], c[13], c[14], c[15]]),
            })
            .collect();
        let mut sorted = knots.clone();
        sorted.sort_by_key(|k| k.u.abs());
        sorted.iter_mut().for_each(|k| k.u = k.u.abs());
        let scales = [1.0, 0.001, 1e-9, 4096.0, 1e300, f64::NAN, 0.0, -2.0];
        let draw_scale = scales[usize::from(head >> 3) % scales.len()];
        let factor = move |d: Mu| if head & 64 == 0 { d.0 / 16.0 } else { f64::from(head) - 100.0 };
        let taper = OutTaper { length: Mu(16.0), factor: &factor };
        let mut recipe = solid_rough();
        if head & 128 != 0 {
            recipe.body.size = Length::MapUnits(f64::from(head) * 1000.0);
            recipe.body.end_taper.length = Length::MapUnits(1_000_000.0);
        }
        for knots in [knots, sorted] {
            let mut r = ribbon(knots.clone(), draw_scale, if head & 32 == 0 { Device::Mouse } else { Device::Pen });
            r.parts.push(Part { knots: knots.iter().rev().take(3).copied().collect() });
            r.parts.push(Part { knots: vec![] });
            for r in [&r, &ribbon(knots.clone(), draw_scale, Device::Touch)] {
                if let Ok(region) = ribbon_body(r, &recipe, Mu(f64::from(head & 3)), Some(&taper), &Limits::default(), &budget()) {
                    canonical(&region);
                }
            }
        }
    });
}

/// Curves from raw numbers: whatever the recipe's rules accept is either refused here or gives
/// finite outputs, in range, that never turn back.
#[test]
fn curves_from_hostile_numbers() {
    use fantasymapcraft_brush::MonotoneCurve;
    use fantasymapcraft_brush_model::recipe::Curve;
    let seed: Vec<u8> = [0.0f64, 0.0, 1e-310, 0.5, 2e-310, 1.0, 0.5, 1.0, 1.0, 1.0].iter().flat_map(|v| v.to_le_bytes()).collect();
    hammer(&HammerConfig::new("brush curves", 4000), &seed, |bytes| {
        let f = floats(bytes);
        // The raw numbers, and the same folded into 0..1 and sorted so that many pass validation,
        // with steps from far below the smallest representable slope's to ordinary ones.
        let raw: Vec<[f64; 2]> = f.as_chunks::<2>().0.iter().take(8).copied().collect();
        let fold = |v: f64| if v.is_finite() { v.abs() % 1.0 } else { 0.5 };
        let mut xs: Vec<f64> = raw.iter().map(|p| fold(p[0])).collect();
        let mut ys: Vec<f64> = raw.iter().map(|p| fold(p[1])).collect();
        xs.sort_by(f64::total_cmp);
        xs.dedup();
        ys.sort_by(f64::total_cmp);
        let sorted: Vec<[f64; 2]> = xs.iter().zip(&ys).map(|(&x, &y)| [x, y]).collect();
        let tiny: Vec<[f64; 2]> = sorted.iter().map(|&[x, y]| [x * 1e-300, y]).collect();
        for points in [raw, sorted, tiny] {
            let Ok(c) = MonotoneCurve::new(&Curve { points: points.clone() }) else { continue };
            let rising = points[points.len() - 1][1] >= points[0][1];
            for piece in points.windows(2) {
                let values: Vec<f64> = (0..=32).map(|i| c.eval(piece[0][0] + (piece[1][0] - piece[0][0]) * f64::from(i) / 32.0)).collect();
                assert!(values.iter().all(|v| (0.0..=1.0).contains(v)), "not a number in range: {points:?}");
                assert!(values.windows(2).all(|w| if rising { w[1] >= w[0] - 1e-12 } else { w[1] <= w[0] + 1e-12 }), "turns back: {points:?}");
            }
        }
    });
}
