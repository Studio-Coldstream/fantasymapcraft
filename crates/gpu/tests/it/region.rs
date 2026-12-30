//! The region's wet edge: the WGSL noise against `brush`'s, the displaced boundary against the
//! shared H2 vectors within their stated tolerance, and the fill against its CPU reference.

use std::collections::BTreeMap;

use fantasymapcraft_base::{Limits, ObjectId, Seed};
use fantasymapcraft_brush_model::recipe::RoughStyle;
use fantasymapcraft_brush_model::{Mode, Outline, Owner};
use fantasymapcraft_geom::{GridPoint, MultiPolygon, Polygon, Ring};
use fantasymapcraft_gpu::wet::mean;
use fantasymapcraft_gpu::{WetOverlay, WetView, probe_noise};
use fantasymapcraft_marks::noise::{Fractal, NoiseKey, Purpose};
use fantasymapcraft_region::{EdgeBudget, EdgeStyle, Lod, RegionBudget, boundary_samples, edge_geometry, stack_apply};
use serde_json::Value;

use crate::gpu;

const EDGE_VECTORS: &str = include_str!("../../../region/testdata/region_edge_vectors.json");
const BOUNDARY_VECTORS: &str = include_str!("../../../region/testdata/region_boundary_vectors.json");

/// The pitch of `Lod::FULL` (`brush` keeps every octave there).
const FULL_PITCH: f64 = 1e-9;

fn style(name: &str) -> RoughStyle {
    match name {
        "rocky" => RoughStyle::Rocky,
        "ragged" => RoughStyle::Ragged,
        _ => RoughStyle::Smooth,
    }
}

fn pair(v: &Value) -> [f64; 2] {
    [v[0].as_f64().unwrap(), v[1].as_f64().unwrap()]
}

#[test]
fn gpu_noise_hash_and_values_match_brush() {
    let Some(gpu) = gpu("gpu_noise_hash_and_values_match_brush") else { return };
    // Cell corners: a one-octave field of unit cells reads each corner's value exactly, so every
    // corner checks the 64-bit hash (through its top 24 bits), far from the origin and negative
    // too.
    let mut probes = Vec::new();
    let mut want = Vec::new();
    for seed in [0u64, 7, 99, 123_456_789, u64::MAX] {
        for purpose in [Purpose::Edge, Purpose::Tooth, Purpose::Bristles, Purpose::RegionEdge] {
            let key = NoiseKey::new(Seed(seed), purpose);
            let unit = Fractal::new(key, 1.0, 1, RoughStyle::Smooth, FULL_PITCH);
            for (x, y) in [(0i64, 0i64), (1, -1), (-7, 3), (1 << 40, -(1 << 41)), (-(1 << 52), 1 << 52), (12_345_678_901, -98_765)] {
                // As an anchor of its own, and as an offset from a nearby anchor.
                probes.push((unit, [x as f64, y as f64], [0.0, 0.0]));
                probes.push((unit, [x as f64 - 37.0, y as f64 + 12.0], [37.0, -12.0]));
                let v = key.value(0, x as f64, y as f64);
                want.extend([v, v]);
            }
        }
    }
    let got = probe_noise(&gpu, &probes).unwrap();
    for (i, (g, w)) in got.iter().zip(&want).enumerate() {
        // 24 bits of the hash: within 2⁻²³ of brush's 53.
        assert!((f64::from(*g) - w).abs() <= 1.0 / 8_388_608.0 + 1e-12, "corner probe {i}: {g} against {w}");
    }
    // The shared edge vectors: the region edge's fractal sum at their points (`Lod::FULL`),
    // anchored at the point and 5,000 quanta away.
    let vectors: Vec<Value> = serde_json::from_str(EDGE_VECTORS).unwrap();
    let mut probes = Vec::new();
    let mut want = Vec::new();
    for v in &vectors {
        let key = NoiseKey::new(Seed(v["seed"].as_u64().unwrap()), Purpose::RegionEdge);
        let octaves = v["octaves"].as_u64().unwrap() as u8;
        let fractal = Fractal::new(key, v["scale_quanta"].as_f64().unwrap(), octaves, style(v["style"].as_str().unwrap()), FULL_PITCH);
        let pos = pair(&v["pos"]);
        let noise = f64::from_bits(u64::from_str_radix(v["noise_bits"].as_str().unwrap(), 16).unwrap());
        assert_eq!(fractal.at(pos[0], pos[1]).to_bits(), noise.to_bits(), "the field is not the vector's");
        probes.push((fractal, pos, [0.0, 0.0]));
        probes.push((fractal, [pos[0] + 5000.25, pos[1] - 3000.5], [-5000.25, 3000.5]));
        // A field moved with its land (R5 CO2b) reads there what it read here.
        let by = [-700_000.0, 81_921.0];
        probes.push((fractal.moved(by), [pos[0] + by[0], pos[1] + by[1]], [0.0, 0.0]));
        want.extend([noise; 3]);
    }
    let got = probe_noise(&gpu, &probes).unwrap();
    let worst = got.iter().zip(&want).map(|(g, w)| (f64::from(*g) - w).abs()).fold(0.0, f64::max);
    eprintln!("WGSL noise against brush on the edge vectors: worst {worst:e}");
    assert!(worst <= 1e-5, "the WGSL noise differs from brush's by {worst}");
}

pub fn polygon(points: &[[i64; 2]]) -> MultiPolygon {
    let ring = Ring::new(points.iter().map(|p| GridPoint::new(p[0], p[1])).collect::<Vec<_>>(), &Limits::default()).unwrap();
    MultiPolygon::new(vec![Polygon::new(ring, vec![])])
}

/// A case of the boundary vectors as `brush` builds it: the outline of its stack and its owners'
/// styles.
fn case_outline(case: &Value) -> (Outline, BTreeMap<Owner, EdgeStyle>, Lod) {
    let mut outline = Outline::default();
    let mut styles = BTreeMap::new();
    for e in case["entries"].as_array().unwrap() {
        let n = e["owner"].as_u64().unwrap();
        let id = ObjectId::from_raw(n).unwrap();
        let points: Vec<[i64; 2]> = e["polygon"].as_array().unwrap().iter().map(|p| [p[0].as_i64().unwrap(), p[1].as_i64().unwrap()]).collect();
        outline = stack_apply(&outline, &polygon(&points), Mode::Add, id, &Limits::default(), &RegionBudget::default()).unwrap().outline;
        let draw = e["draw_scale"].as_f64().unwrap() * 1024.0;
        styles.insert(
            Owner::Entry(id),
            EdgeStyle {
                steepest: fantasymapcraft_region::edge::SLOPE_MAX,
                moved: [0; 2],
                amp: e["amp_px"].as_f64().unwrap() * draw,
                scale: e["scale_px"].as_f64().unwrap() * draw,
                octaves: e["octaves"].as_u64().unwrap() as u8,
                style: style(e["style"].as_str().unwrap()),
                seed: Seed(e["seed"].as_u64().unwrap()),
            },
        );
    }
    (outline, styles, Lod { mu_per_px: case["mu_per_px"].as_f64().unwrap() })
}

/// A view of `outline` with a margin, at `quanta_per_px`.
pub fn view_of(outline: &Outline, quanta_per_px: f64) -> (WetView, u32, u32) {
    let b = outline.bounds().unwrap();
    let margin = 12.0 * 1024.0;
    let origin = [b.min().x as f64 - margin, b.min().y as f64 - margin];
    let w = ((b.max().x - b.min().x) as f64 + 2.0 * margin) / quanta_per_px;
    let h = ((b.max().y - b.min().y) as f64 + 2.0 * margin) / quanta_per_px;
    (WetView::new(origin, quanta_per_px).unwrap(), w.ceil() as u32, h.ceil() as u32)
}

#[test]
fn gpu_region_edge_meets_the_boundary_vectors() {
    let Some(gpu) = gpu("gpu_region_edge_meets_the_boundary_vectors") else { return };
    let file: Value = serde_json::from_str(BOUNDARY_VECTORS).unwrap();
    let (tol_px, tol_normal) = (file["gpu_tolerance"]["displaced_px"].as_f64().unwrap(), file["gpu_tolerance"]["normal"].as_f64().unwrap());
    for case in file["cases"].as_array().unwrap() {
        let name = case["name"].as_str().unwrap();
        let (outline, styles, lod) = case_outline(case);
        let qpp = case["quanta_per_px"].as_f64().unwrap();
        let geometry = edge_geometry(&outline, &styles, lod, &EdgeBudget::default()).unwrap();
        let (view, w, h) = view_of(&outline, qpp);
        let mut overlay = WetOverlay::new(&gpu, ObjectId::from_raw(5).unwrap(), w, h, view).unwrap();
        let report = overlay.update_region(&gpu, &geometry).unwrap();
        assert!(report.displaced, "{name}: not displaced ({report:?})");
        let got = overlay.read_region(&gpu).unwrap();
        let want = case["samples"].as_array().unwrap();
        assert_eq!(got.len(), want.len(), "{name}: sample count");
        let (mut worst_px, mut worst_normal, mut moved) = (0.0f64, 0.0f64, 0);
        for (i, (g, v)) in got.iter().zip(want).enumerate() {
            // serde_json reads a decimal to within an ulp, without its float_roundtrip feature.
            let p = pair(&v["pos"]);
            assert!((g.pos[0] - p[0]).abs() <= 1e-6 && (g.pos[1] - p[1]).abs() <= 1e-6, "{name}: sample {i} at {:?} is not where brush puts it, {p:?}", g.pos);
            let d = pair(&v["displaced"]);
            let (dx, dy) = (g.displaced[0] - d[0], g.displaced[1] - d[1]);
            let off = (dx * dx + dy * dy).sqrt() / qpp;
            worst_px = worst_px.max(off);
            match (g.normal, v["normal"].is_null()) {
                (None, true) => {}
                (Some(n), false) => {
                    let m = pair(&v["normal"]);
                    worst_normal = worst_normal.max((n[0] - m[0]).abs().max((n[1] - m[1]).abs()));
                    moved += 1;
                }
                (n, _) => panic!("{name}: sample {i}: normal {n:?} against {}", v["normal"]),
            }
        }
        eprintln!("H2 vectors, {name}: {} samples ({moved} displaced), worst point {worst_px:.2e} px, worst normal component {worst_normal:.2e}", got.len());
        assert!(moved > 0, "{name}: nothing was displaced");
        assert!(worst_px <= tol_px, "{name}: a displaced point is {worst_px} px from the vector's (tolerance {tol_px})");
        assert!(worst_normal <= tol_normal, "{name}: a normal differs by {worst_normal} (tolerance {tol_normal})");
    }
}

#[test]
fn gpu_region_fill_equals_its_cpu_reference() {
    let Some(gpu) = gpu("gpu_region_fill_equals_its_cpu_reference") else { return };
    let file: Value = serde_json::from_str(BOUNDARY_VECTORS).unwrap();
    for case in file["cases"].as_array().unwrap() {
        let name = case["name"].as_str().unwrap();
        let (outline, styles, lod) = case_outline(case);
        let geometry = edge_geometry(&outline, &styles, lod, &EdgeBudget::default()).unwrap();
        for qpp in [256.0, 1024.0] {
            let (view, w, h) = view_of(&outline, qpp);
            let mut overlay = WetOverlay::new(&gpu, ObjectId::from_raw(5).unwrap(), w, h, view).unwrap();
            overlay.update_region(&gpu, &geometry).unwrap();
            let got = overlay.read_coverage(&gpu).unwrap();
            // The reference: brush's displaced samples (f64), filled by the nonzero rule.
            let samples = boundary_samples(&outline, &styles, lod, &EdgeBudget::default()).unwrap();
            let mut rings: BTreeMap<(usize, usize), Vec<[f64; 2]>> = BTreeMap::new();
            for s in &samples {
                rings.entry((s.polygon, s.ring)).or_default().push([s.pos[0] + s.displacement[0], s.pos[1] + s.displacement[1]]);
            }
            let rings: Vec<Vec<[f64; 2]>> = rings.into_values().collect();
            let want: Vec<u8> = fantasymapcraft_gpu::region::reference_samples(&rings, &view, w, h).unwrap().into_iter().map(mean).collect();
            let differ = got.iter().zip(&want).filter(|(a, b)| a.abs_diff(**b) > 1).count();
            let worst = got.iter().zip(&want).map(|(a, b)| a.abs_diff(*b)).max().unwrap_or(0);
            let edge = want.iter().filter(|c| **c != 0 && **c != 255).count();
            eprintln!("region fill, {name} at {qpp} quanta/px: {differ} of {} pixels differ (edge pixels {edge}), by at most {worst}", got.len());
            assert!(got.contains(&255) && got.contains(&0), "{name}: nothing or everything is filled");
            // Only where the f32 outline passes within a hair of a sample: a few edge pixels, by
            // a sample or two.
            assert!(differ * 20 <= edge.max(20) && worst <= 64, "{name}: {differ} pixels differ, by up to {worst}");
            // A view change fills again.
            let other = WetView::new([view.origin()[0] + 3.0 * qpp, view.origin()[1] - 2.0 * qpp], qpp).unwrap();
            overlay.set_view(&gpu, other).unwrap();
            let moved = overlay.read_coverage(&gpu).unwrap();
            let want: Vec<u8> = fantasymapcraft_gpu::region::reference_samples(&rings, &other, w, h).unwrap().into_iter().map(mean).collect();
            let differ = moved.iter().zip(&want).filter(|(a, b)| a.abs_diff(**b) > 1).count();
            assert!(differ * 20 <= edge.max(20), "{name}: after a view change {differ} pixels differ");
        }
    }
}

#[test]
fn gpu_region_empty_update_clears_and_the_next_draws_again() {
    let Some(gpu) = gpu("gpu_region_empty_update_clears_and_the_next_draws_again") else { return };
    let file: Value = serde_json::from_str(BOUNDARY_VECTORS).unwrap();
    let case = &file["cases"][1];
    let (outline, styles, lod) = case_outline(case);
    let geometry = edge_geometry(&outline, &styles, lod, &EdgeBudget::default()).unwrap();
    let (view, w, h) = view_of(&outline, 512.0);
    let mut overlay = WetOverlay::new(&gpu, ObjectId::from_raw(5).unwrap(), w, h, view).unwrap();
    overlay.update_region(&gpu, &geometry).unwrap();
    let first = overlay.read_coverage(&gpu).unwrap();
    assert!(first.contains(&255));
    // The speculative outline of a stroke that erased everything: no rings.
    let empty = edge_geometry(&Outline::default(), &BTreeMap::new(), lod, &EdgeBudget::default()).unwrap();
    assert!(empty.rings.iter().all(|r| r.pieces.is_empty()));
    let report = overlay.update_region(&gpu, &empty).unwrap();
    assert_eq!(report.samples, 0);
    assert!(overlay.read_coverage(&gpu).unwrap().iter().all(|c| *c == 0), "the previous region stays after an empty one");
    assert!(overlay.read_region(&gpu).unwrap().is_empty());
    overlay.set_view(&gpu, view).unwrap();
    assert!(overlay.read_coverage(&gpu).unwrap().iter().all(|c| *c == 0));
    overlay.update_region(&gpu, &geometry).unwrap();
    assert!(overlay.read_coverage(&gpu).unwrap() == first, "the region drawn after an empty one differs");
}

/// A round island of `n` vertices and `radius` map units, one owner of a rocky edge of `amp_px`.
pub fn island(n: usize, radius: f64, amp_px: f64) -> (Outline, BTreeMap<Owner, EdgeStyle>) {
    let points: Vec<[i64; 2]> = (0..n)
        .map(|i| {
            let (s, c) = fantasymapcraft_base::canon::canon_sin_cos(i as f64 / n as f64);
            [(radius * 1024.0 * c).round() as i64, (radius * 1024.0 * s).round() as i64]
        })
        .collect();
    let id = ObjectId::from_raw(1).unwrap();
    let outline = stack_apply(&Outline::default(), &polygon(&points), Mode::Add, id, &Limits::default(), &RegionBudget::default()).unwrap().outline;
    let style = EdgeStyle {
        steepest: fantasymapcraft_region::edge::SLOPE_MAX,
        moved: [0; 2],
        amp: amp_px * 1024.0,
        scale: 28.0 * 1024.0,
        octaves: 4,
        style: RoughStyle::Rocky,
        seed: Seed(3),
    };
    (outline, BTreeMap::from([(Owner::Entry(id), style)]))
}

#[test]
fn gpu_region_work_is_bounded_and_reported() {
    use fantasymapcraft_gpu::region::MAX_REGION_WORK;
    let Some(gpu) = gpu("gpu_region_work_is_bounded_and_reported") else { return };
    let mut over_seen = false;
    for (n, radius) in [(600, 80.0), (4000, 80.0)] {
        let (outline, styles) = island(n, radius, 4.0);
        let geometry = edge_geometry(&outline, &styles, Lod::FULL, &EdgeBudget::default()).unwrap();
        let (view, w, h) = view_of(&outline, 2048.0);
        let mut overlay = WetOverlay::new(&gpu, ObjectId::from_raw(5).unwrap(), w, h, view).unwrap();
        let report = overlay.update_region(&gpu, &geometry).unwrap();
        let got = overlay.read_coverage(&gpu).unwrap();
        eprintln!(
            "region work: {n} vertices, {} samples, {} piece reads (bound {MAX_REGION_WORK}), displaced {}",
            report.samples, report.work, report.displaced
        );
        let samples = overlay.read_region(&gpu).unwrap();
        if report.work > MAX_REGION_WORK {
            over_seen = true;
            // Over the bound: drawn as stored, and said so.
            assert!(
                !report.displaced
                    && samples.iter().all(|s| s.normal.is_none() && (s.displaced[0] - s.pos[0]).abs() < 0.01 && (s.displaced[1] - s.pos[1]).abs() < 0.01),
                "{n}: displaced past the work bound"
            );
            let stored: Vec<Vec<[f64; 2]>> = outline.rings().map(|r| r.points().map(|p| [p.x as f64, p.y as f64]).collect()).collect();
            let want: Vec<u8> = fantasymapcraft_gpu::region::reference_samples(&stored, &view, w, h).unwrap().into_iter().map(mean).collect();
            let differ = got.iter().zip(&want).filter(|(a, b)| a.abs_diff(**b) > 1).count();
            assert!(differ * 100 <= got.len(), "{n}: the undisplaced fill differs from the stored outline at {differ} pixels");
        } else {
            assert!(report.displaced && samples.iter().any(|s| s.normal.is_some()), "{n}: not displaced within the work bound");
        }
    }
    assert!(over_seen, "no case passed the work bound");
}

/// P1-C2: rings filled as they are by the positive rule, as a land stroke's wet edge is (the
/// worker's rings with the smooth tip's hulls over them). Land with a lake; an `Add` hull turned
/// as an outer ring over the lake and out to sea fills both; an eraser's hull turned the other way
/// takes land away and adds nothing at sea, where the nonzero rule would fill it. The GPU fill
/// equals its CPU reference.
#[test]
fn gpu_region_filled_rings_unite_and_take_away_by_the_positive_rule() {
    let Some(gpu) = gpu("gpu_region_filled_rings_unite_and_take_away_by_the_positive_rule") else { return };
    let limits = Limits::default();
    let ring = |pts: &[[i64; 2]]| Ring::new(pts.iter().map(|p| GridPoint::new(p[0], p[1])), &limits).unwrap();
    let outward =
        |r: Ring, out: bool| r.with_winding(if out { fantasymapcraft_geom::Winding::CounterClockwise } else { fantasymapcraft_geom::Winding::Clockwise });
    let q = 1024;
    let land = outward(ring(&[[0, 0], [40 * q, 0], [40 * q, 40 * q], [0, 40 * q]]), true);
    let lake = outward(ring(&[[10 * q, 10 * q], [20 * q, 10 * q], [20 * q, 20 * q], [10 * q, 20 * q]]), false);
    let add = outward(ring(&[[15 * q, 14 * q], [50 * q, 14 * q], [50 * q, 16 * q], [15 * q, 16 * q]]), true);
    let erase = outward(ring(&[[30 * q, 25 * q], [50 * q, 25 * q], [50 * q, 30 * q], [30 * q, 30 * q]]), false);
    let loops: Vec<Vec<GridPoint>> = [&land, &lake, &add, &erase].iter().map(|r| r.points().to_vec()).collect();
    let owner = Owner::Entry(ObjectId::from_raw(3).unwrap());
    let geometry = fantasymapcraft_region::EdgeGeometry::filled(&loops, owner, fantasymapcraft_region::FillRule::Positive);
    let (w, h) = (60, 50);
    let view = WetView::new([-5.0 * q as f64, -5.0 * q as f64], q as f64).unwrap();
    let mut overlay = WetOverlay::new(&gpu, ObjectId::from_raw(5).unwrap(), w, h, view).unwrap();
    overlay.update_region(&gpu, &geometry).unwrap();
    let got = overlay.read_coverage(&gpu).unwrap();
    let rings: Vec<Vec<[f64; 2]>> = loops.iter().map(|l| l.iter().map(|p| [p.x as f64, p.y as f64]).collect()).collect();
    let fill = |rule| -> Vec<u8> { fantasymapcraft_gpu::region::reference_fill(&rings, rule, &view, w, h).unwrap().into_iter().map(mean).collect() };
    let want = fill(fantasymapcraft_region::FillRule::Positive);
    assert!(got == want, "the positive fill differs from its reference in {} pixels", got.iter().zip(&want).filter(|(a, b)| a != b).count());
    // Pixel (x, y) of the map point (mu).
    let at = |c: &[u8], x: i64, y: i64| c[((y + 5) * w as i64 + x + 5) as usize];
    assert_eq!(at(&got, 5, 5), 255, "land");
    assert_eq!(at(&got, 12, 12), 0, "the lake beside the stroke");
    assert_eq!(at(&got, 17, 15), 255, "the stroke over the lake");
    assert_eq!(at(&got, 45, 15), 255, "the stroke out at sea");
    assert_eq!(at(&got, 35, 27), 0, "land the eraser took");
    assert_eq!(at(&got, 45, 27), 0, "sea under the eraser");
    assert_eq!(at(&fill(fantasymapcraft_region::FillRule::NonZero), 45, 27), 255, "the nonzero rule would fill the eraser at sea");
}

/// Review of #66, finding 1: a tip's hulls may overlap any number of times (a dense retrace, a
/// long tip while the worker lags). Over land with a lake, `Add` hulls stacked 127, 128, 129 and
/// 300 deep still fill, and `Remove` hulls stacked as deep over land and over the sea take the
/// land away and add nothing at sea: the GPU equals its exact CPU reference at every depth. Tips
/// that are not convex, or not all turned one way, are refused with their reason before drawing.
#[test]
fn gpu_region_tips_overlapping_at_any_depth_fill_as_their_reference() {
    use fantasymapcraft_base::Explain;
    use fantasymapcraft_gpu::GpuError;
    use fantasymapcraft_region::{EdgeGeometry, FillRule};
    let Some(gpu) = gpu("gpu_region_tips_overlapping_at_any_depth_fill_as_their_reference") else { return };
    let limits = Limits::default();
    let q = 1024;
    let ring = |pts: &[[i64; 2]], out: bool| {
        Ring::new(pts.iter().map(|p| GridPoint::new(p[0] * q, p[1] * q)), &limits)
            .unwrap()
            .with_winding(if out { fantasymapcraft_geom::Winding::CounterClockwise } else { fantasymapcraft_geom::Winding::Clockwise })
            .points()
            .to_vec()
    };
    let region = vec![ring(&[[0, 0], [40, 0], [40, 40], [0, 40]], true), ring(&[[10, 10], [20, 10], [20, 20], [10, 20]], false)];
    // A hull across the lake and out to sea, and one across land and sea.
    let across = [[15, 14], [50, 14], [50, 16], [15, 16]];
    let erase = [[30, 25], [50, 25], [50, 30], [30, 30]];
    let owner = Owner::Entry(ObjectId::from_raw(3).unwrap());
    let (w, h) = (60, 50);
    let view = WetView::new([-5.0 * q as f64, -5.0 * q as f64], q as f64).unwrap();
    let mut overlay = WetOverlay::new(&gpu, ObjectId::from_raw(5).unwrap(), w, h, view).unwrap();
    let at = |c: &[u8], x: i64, y: i64| c[((y + 5) * w as i64 + x + 5) as usize];
    for depth in [1usize, 127, 128, 129, 300] {
        for (add, hull) in [(true, across), (false, erase)] {
            let tips = vec![ring(&hull, add); depth];
            let geometry = EdgeGeometry::filled_with_tips(&region, &tips, owner);
            overlay.update_region(&gpu, &geometry).unwrap();
            let got = overlay.read_coverage(&gpu).unwrap();
            let rings: Vec<Vec<[f64; 2]>> = region.iter().chain(&tips).map(|l| l.iter().map(|p| [p.x as f64, p.y as f64]).collect()).collect();
            let want: Vec<u8> = fantasymapcraft_gpu::region::reference_fill(&rings, FillRule::Positive, &view, w, h).unwrap().into_iter().map(mean).collect();
            assert!(
                got == want,
                "{depth} {} hulls: {} pixels differ from the reference",
                if add { "Add" } else { "Remove" },
                got.iter().zip(&want).filter(|(a, b)| a != b).count()
            );
            if add {
                assert!(at(&got, 17, 15) == 255 && at(&got, 45, 15) == 255 && at(&got, 12, 12) == 0, "{depth} Add hulls");
            } else {
                assert!(at(&got, 35, 27) == 0 && at(&got, 45, 27) == 0 && at(&got, 5, 5) == 255, "{depth} Remove hulls");
            }
        }
    }
    // Refused before drawing: a tip that is not convex, tips turned both ways, and (fix round 2)
    // a self-crossing star whose turns all go one way but add up to two revolutions.
    let notch = ring(&[[0, 0], [10, 0], [5, 3], [10, 10], [0, 10]], true);
    let star: Vec<GridPoint> = [[0, 3], [2, -3], [-3, 1], [3, 1], [-2, -3]].iter().map(|p| GridPoint::new(p[0] * q + 20 * q, p[1] * q + 20 * q)).collect();
    for tips in [vec![notch], vec![ring(&across, true), ring(&erase, false)], vec![star.clone()], vec![star.into_iter().rev().collect()]] {
        let e = overlay.update_region(&gpu, &EdgeGeometry::filled_with_tips(&region, &tips, owner)).unwrap_err();
        assert_eq!(e, GpuError::TipNotConvex);
        assert!(!e.message().english().is_empty());
    }
}

/// Verification of #66, finding 1: a tip whose points are at the ends of `i64` is refused with its
/// reason before any difference is taken, without a panic (the fill's own check would come too
/// late).
#[test]
fn gpu_region_tips_at_the_ends_of_the_coordinates_are_refused_without_a_panic() {
    use fantasymapcraft_base::Explain;
    use fantasymapcraft_region::EdgeGeometry;
    let Some(gpu) = gpu("gpu_region_tips_at_the_ends_of_the_coordinates_are_refused_without_a_panic") else { return };
    let owner = Owner::Entry(ObjectId::from_raw(3).unwrap());
    let region = vec![vec![GridPoint::new(0, 0), GridPoint::new(1024, 0), GridPoint::new(1024, 1024), GridPoint::new(0, 1024)]];
    let view = WetView::new([0.0, 0.0], 64.0).unwrap();
    let mut overlay = WetOverlay::new(&gpu, ObjectId::from_raw(5).unwrap(), 32, 32, view).unwrap();
    for tip in [
        vec![GridPoint::new(i64::MIN, 0), GridPoint::new(i64::MAX, 0), GridPoint::new(0, 1)],
        vec![GridPoint::new(0, i64::MIN), GridPoint::new(1, i64::MAX), GridPoint::new(i64::MAX, i64::MAX)],
    ] {
        let e = overlay.update_region(&gpu, &EdgeGeometry::filled_with_tips(&region, &[tip], owner)).unwrap_err();
        assert!(matches!(e, fantasymapcraft_gpu::GpuError::OutOfRange { .. }), "{e:?}");
        assert!(!e.message().english().is_empty());
    }
}

/// P1 land edge v2: a land stroke drawn rough to the pen and validated behind it. The frame's
/// outline (a stroke added to an island with a narrow inlet, or an eraser taken from it) is
/// displaced on the GPU, its displacement multiplied by the result's factors (the validation that
/// reduced the inlet's detail) as `brush` takes them, and shown inside the zone near the pen; the
/// result's validated edge (the island's, from before the stroke) is drawn by exact area outside
/// it. The overlay equals its CPU reference (brush's validated rings by area, the GPU's displaced
/// points by eight samples, joined by `combine`): outside the zone it is the validated edge's
/// exact area, inside it the displaced edge alone.
#[test]
fn gpu_land_joined_fill_equals_its_cpu_reference() {
    use fantasymapcraft_geom::GridRect;
    use fantasymapcraft_gpu::area::{AreaFill, coverage};
    use fantasymapcraft_gpu::wet::land_reference;
    use fantasymapcraft_gpu::{AreaLevel, FillRule, LandFrame};
    use fantasymapcraft_region::derive;
    let Some(gpu) = gpu("gpu_land_joined_fill_equals_its_cpu_reference") else { return };
    let limits = Limits::default();
    let q = 1024;
    let (island, mut styles) = island(48, 60.0, 4.0);
    let inlet_id = ObjectId::from_raw(3).unwrap();
    let inlet = polygon(&[[20 * q, 30 * q], [62 * q, 30 * q], [62 * q, 33 * q], [20 * q, 33 * q]]);
    let before = stack_apply(&island, &inlet, Mode::Remove, inlet_id, &limits, &RegionBudget::default()).unwrap().outline;
    styles.insert(Owner::Entry(inlet_id), EdgeStyle { seed: Seed(4), ..*styles.values().next().unwrap() });
    let detailed = derive(&before, &styles, Lod::FULL, &limits, &EdgeBudget::default(), None).unwrap();
    let (validated, factors) = (detailed.region_in(None), detailed.factors());
    assert!(!factors.is_empty(), "the inlet reduced no detail: {:?}", detailed.stats);
    let stroke = ObjectId::from_raw(2).unwrap();
    styles.insert(Owner::Entry(stroke), EdgeStyle { seed: Seed(9), ..*styles.values().next().unwrap() });
    // Across the island's eastern coast, and the zone around it.
    let body = polygon(&[[50 * q, -8 * q], [75 * q, -8 * q], [75 * q, 8 * q], [50 * q, 8 * q]]);
    let zone = polygon(&[[34 * q, -24 * q], [91 * q, -24 * q], [91 * q, 24 * q], [34 * q, 24 * q]]);
    let mut checked = 0;
    for mode in [Mode::Add, Mode::Remove] {
        let frame_outline = stack_apply(&before, &body, mode, stroke, &limits, &RegionBudget::default()).unwrap().outline;
        let geometry = edge_geometry(&frame_outline, &styles, Lod::FULL, &EdgeBudget::default()).unwrap();
        let frame = LandFrame { displaced: &geometry, validated: &validated, zone: &zone, factors: Some((1, &factors)) };
        // The GPU's displacement carries the factors as brush takes them.
        let cpu = boundary_samples(&frame_outline, &styles, Lod::FULL, &EdgeBudget::default()).unwrap();
        for qpp in [512.0, 1024.0] {
            let (view, w, h) = view_of(&frame_outline, qpp);
            let mut overlay = WetOverlay::new(&gpu, ObjectId::from_raw(5).unwrap(), w, h, view).unwrap();
            let report = overlay.update_land(&gpu, &frame).unwrap();
            assert!(report.displaced && report.factored);
            let got = overlay.read_coverage(&gpu).unwrap();
            let read = overlay.read_region(&gpu).unwrap();
            assert_eq!(read.len(), cpu.len());
            let (mut reduced, mut worst) = (0, 0.0f64);
            for (g, c) in read.iter().zip(&cpu) {
                let f = factors.piece_factor(c.piece[0], c.piece[1], c.pos);
                let want = [c.pos[0] + f * c.displacement[0], c.pos[1] + f * c.displacement[1]];
                let (dx, dy) = (g.displaced[0] - want[0], g.displaced[1] - want[1]);
                worst = worst.max((dx * dx + dy * dy).sqrt());
                reduced += usize::from(f < 1.0 && c.displacement != [0.0; 2]);
            }
            assert!(reduced > 10 && worst <= qpp / 8.0, "{mode:?} at {qpp}: {reduced} reduced samples, the GPU {worst} quanta from brush");
            let mut rings: BTreeMap<usize, Vec<[f64; 2]>> = BTreeMap::new();
            for s in read {
                rings.entry(s.ring).or_default().push(s.displaced);
            }
            let rings: Vec<Vec<[f64; 2]>> = rings.into_values().collect();
            let want = land_reference(&frame, &rings, &view, w, h).unwrap();
            let differ = got.iter().zip(&want).filter(|(a, b)| a.abs_diff(**b) > 2).count();
            let edge = want.iter().filter(|c| **c != 0 && **c != 255).count();
            assert!(differ * 20 <= edge.max(20), "{mode:?} at {qpp}: {differ} pixels differ from the reference");
            // Outside the zone (whole pixels clear of it), the validated edge by exact area.
            let area = AreaFill::new(vec![AreaLevel::of_region(&validated, 1.0).unwrap()], FillRule::NonZero).unwrap();
            let zb = zone.bounds().unwrap();
            let px = |x: u32, y: u32| {
                GridRect::new(
                    GridPoint::new((view.origin()[0] + f64::from(x) * qpp) as i64 - 1, (view.origin()[1] + f64::from(y) * qpp) as i64 - 1),
                    GridPoint::new((view.origin()[0] + f64::from(x + 1) * qpp) as i64 + 1, (view.origin()[1] + f64::from(y + 1) * qpp) as i64 + 1),
                )
            };
            let mut outside = 0;
            for y in 0..h {
                for x in 0..w {
                    let i = (y * w + x) as usize;
                    if px(x, y).intersects(&zb) {
                        continue;
                    }
                    outside += 1;
                    let exact = fantasymapcraft_gpu::wet::quantise(coverage(&area, &view, x, y));
                    assert!(got[i].abs_diff(exact) <= 1, "{mode:?} at {qpp}: pixel ({x}, {y}) outside the zone is {} for the validated edge's {exact}", got[i]);
                }
            }
            // Inside the zone, the displaced edge: the frame's stroke shows (or the eraser's gap).
            let inside: Vec<u8> = fantasymapcraft_gpu::region::reference_samples(&rings, &view, w, h).unwrap().into_iter().map(mean).collect();
            let at =
                |c: &[u8], x: f64, y: f64| c[(((y * 1024.0 - view.origin()[1]) / qpp) as u32 * w + ((x * 1024.0 - view.origin()[0]) / qpp) as u32) as usize];
            let (deep, expected) = (at(&got, 68.0, 0.0), if mode == Mode::Add { 255 } else { 0 });
            assert!(deep == expected && at(&inside, 68.0, 0.0) == expected, "{mode:?} at {qpp}: the stroke's middle is {deep}");
            assert!(outside > 100);
            // Review of #73, finding 3: past the overlay's factor cap the frame is drawn
            // unfactored, the whole displacement, and the report says so.
            assert!(!fantasymapcraft_gpu::region::factors_fit(&factors, 0) && fantasymapcraft_gpu::region::factors_fit(&factors, usize::MAX));
            overlay.set_factor_cap(0);
            let report = overlay.update_land(&gpu, &frame).unwrap();
            assert!(report.displaced && !report.factored, "{report:?}");
            let unfactored = overlay.read_region(&gpu).unwrap();
            let worst = unfactored
                .iter()
                .zip(&cpu)
                .map(|(g, c)| (g.displaced[0] - c.pos[0] - c.displacement[0]).abs().max((g.displaced[1] - c.pos[1] - c.displacement[1]).abs()))
                .fold(0.0, f64::max);
            assert!(worst <= qpp / 8.0, "{mode:?} at {qpp}: unfactored, the GPU is {worst} quanta from brush's whole displacement");
            checked += 1;
        }
    }
    assert_eq!(checked, 4);
}

/// Review of #73, finding 1: a ring the result gave back as stored (a sliver lake whose detail
/// would turn it over) is not displaced on the GPU either, inside the zone as outside it, so the
/// displaced edge meets the validated (stored) lake where the zone's rim crosses it.
#[test]
fn gpu_land_a_ring_given_back_as_stored_is_not_displaced() {
    use fantasymapcraft_gpu::LandFrame;
    use fantasymapcraft_region::derive;
    let Some(gpu) = gpu("gpu_land_a_ring_given_back_as_stored_is_not_displaced") else { return };
    let (limits, q) = (Limits::default(), 1024);
    let style = EdgeStyle {
        steepest: fantasymapcraft_region::edge::SLOPE_MAX,
        moved: [0; 2],
        amp: 4.0 * 1024.0,
        scale: 28.0 * 1024.0,
        octaves: 4,
        style: RoughStyle::Rocky,
        seed: Seed(3),
    };
    let (land, lake) = (ObjectId::from_raw(1).unwrap(), ObjectId::from_raw(2).unwrap());
    let mut outline = Outline::default();
    for (id, body, mode) in [
        (land, polygon(&[[-900 * q, -900 * q], [900 * q, -900 * q], [900 * q, 900 * q], [-900 * q, 900 * q]]), Mode::Add),
        (lake, polygon(&[[100 * q, 100 * q], [105 * q, 100 * q], [105 * q, 101 * q], [100 * q, 101 * q]]), Mode::Remove),
    ] {
        outline = stack_apply(&outline, &body, mode, id, &limits, &RegionBudget::default()).unwrap().outline;
    }
    let styles = BTreeMap::from([(Owner::Entry(land), style), (Owner::Entry(lake), style)]);
    let detailed = derive(&outline, &styles, Lod::FULL, &limits, &EdgeBudget::default(), None).unwrap();
    assert!(detailed.stats.rings_kept == 1 && !detailed.stats.stored_fallback, "{:?}", detailed.stats);
    let (validated, factors) = (detailed.region_in(None), detailed.factors());
    let geometry = edge_geometry(&outline, &styles, Lod::FULL, &EdgeBudget::default()).unwrap();
    let zone = polygon(&[[90 * q, 80 * q], [102 * q + q / 2, 80 * q], [102 * q + q / 2, 120 * q], [90 * q, 120 * q]]);
    let frame = LandFrame { displaced: &geometry, validated: &validated, zone: &zone, factors: Some((1, &factors)) };
    let view = WetView::new([95.0 * q as f64, 95.0 * q as f64], 256.0).unwrap();
    let mut overlay = WetOverlay::new(&gpu, ObjectId::from_raw(5).unwrap(), 64, 48, view).unwrap();
    let report = overlay.update_land(&gpu, &frame).unwrap();
    assert!(report.displaced && report.factored);
    let cpu = boundary_samples(&outline, &styles, Lod::FULL, &EdgeBudget::default()).unwrap();
    let read = overlay.read_region(&gpu).unwrap();
    assert_eq!(read.len(), cpu.len());
    let mut lake_moved = 0;
    for (g, c) in read.iter().zip(&cpu).filter(|(_, c)| factors.on_kept_ring(c.piece[0], c.piece[1])) {
        lake_moved += usize::from(c.displacement != [0.0; 2]);
        let off = (g.displaced[0] - c.pos[0]).abs().max((g.displaced[1] - c.pos[1]).abs());
        // Within the f32 rounding of a local position (the anchor is 900 map units away).
        assert!(off <= 1.0, "a sample of the stored lake moved {off} quanta on the GPU");
    }
    assert!(lake_moved > 4, "the lake's samples have no displacement to suppress ({lake_moved})");
}

/// Land edge v2 past the kept-classification bound: a result whose kept rings' index overflows
/// (`EdgeFactors::kept_flags` refuses) fits as factors but is drawn unfactored, the whole
/// displacement, and `RegionReport::factored` (and `region::factors_drawn`, the host's mirror)
/// say so. The result is an outline of islands against the map's extent: a sample displaced
/// past it is outside the limits, so most islands are given back as stored (kept) and the
/// index of their edges passes its entries.
#[test]
fn gpu_land_whose_kept_classification_overflows_is_drawn_unfactored() {
    use fantasymapcraft_gpu::LandFrame;
    use fantasymapcraft_region::{EdgeField, EdgeGeometry, EdgePiece, EdgeRing, derive};
    let Some(gpu) = gpu("gpu_land_whose_kept_classification_overflows_is_drawn_unfactored") else { return };
    let (limits, q) = (Limits::default(), 1024i64);
    let owner = Owner::Entry(ObjectId::from_raw(1).unwrap());
    let style = EdgeStyle {
        steepest: fantasymapcraft_region::edge::SLOPE_MAX,
        moved: [0; 2],
        amp: 4.0 * 1024.0,
        scale: 28.0 * 1024.0,
        octaves: 4,
        style: RoughStyle::Rocky,
        seed: Seed(3),
    };
    let ring = |pts: &[[i64; 2]]| Ring::new(pts.iter().map(|p| GridPoint::new(p[0], p[1])), &limits).unwrap();
    // Islands against the map's right-hand extent (1,000,000 map units): a sample displaced
    // past it is outside the limits, so the ring is given back as stored (kept).
    let islands: Vec<Polygon> = (0..26000i64)
        .map(|i| {
            let y = (10 + 16 * i) * q;
            Polygon::new(ring(&[[999999 * q, y], [1000000 * q, y], [1000000 * q, y + q], [999999 * q, y + q]]), Vec::new())
        })
        .collect();
    let outline = stack_apply(&Outline::default(), &MultiPolygon::new(islands), Mode::Add, ObjectId::from_raw(1).unwrap(), &limits, &RegionBudget::default())
        .unwrap()
        .outline;
    let styles = BTreeMap::from([(owner, style)]);
    let detailed = derive(&outline, &styles, Lod::FULL, &limits, &EdgeBudget::default(), None).unwrap();
    let factors = detailed.factors();
    eprintln!("kept rings {} (stats rings_kept {}), corners {}", factors.kept_rings().len(), detailed.stats.rings_kept, factors.len());
    // The precondition, in the open: the factors fit, but classifying one piece already refuses.
    assert!(fantasymapcraft_gpu::region::factors_fit(&factors, usize::MAX), "the factors do not fit: the unfactored draw would not be the kept path's");
    assert!(
        factors.kept_flags([(GridPoint::new(0, 0), GridPoint::new(q, 0))], fantasymapcraft_region::edge::MAX_KEPT_WORK).is_none(),
        "the kept classification did not overflow"
    );
    // A small displaced outline of a few pieces, drawn with the result's factors.
    let corners = [[0, 0], [8 * q, 0], [8 * q, 8 * q], [0, 8 * q]];
    let pieces: Vec<EdgePiece> = corners
        .iter()
        .enumerate()
        .map(|(i, a)| EdgePiece { a: GridPoint::new(a[0], a[1]), b: GridPoint::new(corners[(i + 1) % 4][0], corners[(i + 1) % 4][1]), field: 0, steps: 8 })
        .collect();
    let fractal = Fractal::new(NoiseKey::new(Seed(5), Purpose::RegionEdge), 28.0 * 1024.0, 3, RoughStyle::Rocky, FULL_PITCH);
    let geometry = EdgeGeometry {
        rings: vec![EdgeRing { polygon: 0, ring: 0, pieces }],
        fields: vec![EdgeField { owner, amp: 1024.0, fractal }],
        fade: 0.0,
        flat: false,
        rule: fantasymapcraft_region::FillRule::NonZero,
        tips: 0,
    };
    assert!(!fantasymapcraft_gpu::region::factors_drawn(&factors, usize::MAX, &geometry), "the host's mirror draws the frame factored");
    let validated = polygon(&corners);
    let zone = polygon(&[[16 * q, 0], [24 * q, 0], [24 * q, 8 * q], [16 * q, 8 * q]]);
    let frame = LandFrame { displaced: &geometry, validated: &validated, zone: &zone, factors: Some((1, &factors)) };
    let view = WetView::new([-4.0 * q as f64, -4.0 * q as f64], q as f64).unwrap();
    let mut overlay = WetOverlay::new(&gpu, ObjectId::from_raw(5).unwrap(), 32, 16, view).unwrap();
    let report = overlay.update_land(&gpu, &frame).unwrap();
    assert!(report.displaced && !report.factored, "{report:?}: drawn factored past the kept-classification bound");
    let read = overlay.read_region(&gpu).unwrap();
    assert!(read.iter().any(|s| s.displaced != s.pos), "nothing was displaced: the unfactored draw is not shown");
}
