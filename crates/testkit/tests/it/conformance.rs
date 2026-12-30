//! The conformance harness (P1-G4): its topology clause and boundary measure, and one scripted case
//! of each kind replayed end to end on the software adapter (the GPU test is named `gpu_…`, as the
//! parity tests are).

use std::sync::Arc;

use fantasymapcraft_testkit::conformance::measure::{self, BOUNDARY_PX, Criterion, Picture, Rect, Tiles, fast_hausdorff, measure, one_sided_parts};
use fantasymapcraft_testkit::conformance::run::{self, Event, LandWet};
use fantasymapcraft_testkit::conformance::{self, corpus};
use fantasymapcraft_testkit::parity::hausdorff;

/// `cov` with the pixels where `cut(x, y)` (pixel centres) set to no ink.
fn cut(w: u32, cov: &[u8], cut: impl Fn(f64, f64) -> bool) -> Vec<u8> {
    cov.iter()
        .enumerate()
        .map(|(i, v)| {
            let (x, y) = (f64::from(i as u32 % w) + 0.5, f64::from(i as u32 / w) + 0.5);
            if cut(x, y) { 0 } else { *v }
        })
        .collect()
}

/// A `w × h` coverage with discs of radius `r` at `centres` (pixels), antialiased by distance.
fn discs(w: u32, h: u32, centres: &[[f64; 3]]) -> Vec<u8> {
    (0..w * h)
        .map(|i| {
            let (x, y) = (f64::from(i % w) + 0.5, f64::from(i / w) + 0.5);
            let c = centres.iter().map(|[cx, cy, r]| (r - (x - cx).hypot(y - cy) + 0.5).clamp(0.0, 1.0)).fold(0.0, f64::max);
            (c * 255.0).round() as u8
        })
        .collect()
}

#[test]
fn an_island_or_a_lake_on_one_side_only_is_one_sided_and_a_moved_edge_is_not() {
    let (w, h) = (64, 48);
    let base = discs(w, h, &[[20.0, 24.0, 10.0]]);
    let moved = discs(w, h, &[[20.6, 24.0, 10.0]]);
    assert_eq!(one_sided_parts(w, h, &base, &moved), Default::default(), "an edge moved by less than a pixel changes no component");
    let island = discs(w, h, &[[20.0, 24.0, 10.0], [50.0, 24.0, 3.0]]);
    let o = one_sided_parts(w, h, &base, &island);
    assert_eq!((o.components, o.holes), (1, 0), "a small island on one side only: {o:?}");
    // A lake: the disc with a hole punched in it.
    let lake = cut(w, &base, |x, y| (x - 20.0).hypot(y - 24.0) < 3.0);
    let o = one_sided_parts(w, h, &base, &lake);
    assert_eq!((o.components, o.holes), (0, 1), "a lake on one side only: {o:?}");
}

#[test]
fn a_lake_opened_into_a_bay_and_a_bridge_removed_change_the_topology() {
    let (w, h) = (64, 48);
    let base = discs(w, h, &[[24.0, 24.0, 14.0]]);
    // The lake, and the same lake with a slit a pixel and a half wide out to the edge of the land.
    let lake = cut(w, &base, |x, y| (x - 24.0).hypot(y - 24.0) < 5.0);
    let bay = cut(w, &lake, |x, y| (y - 24.0).abs() < 0.8 && x > 24.0);
    let o = one_sided_parts(w, h, &lake, &bay);
    assert_eq!(o.holes, 1, "a lake that is a bay on the other side: {o:?}");
    assert_eq!(one_sided_parts(w, h, &lake, &lake), Default::default());
    // Two islands joined by a bridge, and the same with the bridge gone: one component splits in two.
    let joined: Vec<u8> = discs(w, h, &[[16.0, 24.0, 8.0], [48.0, 24.0, 8.0]])
        .iter()
        .enumerate()
        .map(|(i, v)| {
            let (x, y) = (f64::from(i as u32 % w) + 0.5, f64::from(i as u32 / w) + 0.5);
            if (16.0..48.0).contains(&x) && (y - 24.0).abs() < 1.5 { 255 } else { *v }
        })
        .collect();
    let apart = cut(w, &joined, |x, y| (30.0..34.0).contains(&x) && (y - 24.0).abs() < 2.0);
    let o = one_sided_parts(w, h, &joined, &apart);
    assert!(o.components >= 2 && o.holes == 0, "a bridge removed splits one component into two: {o:?}");
}

#[test]
fn the_grid_hausdorff_distance_is_the_parity_measures() {
    let (w, h) = (96, 64);
    let a = discs(w, h, &[[30.0, 30.0, 12.0], [70.0, 20.0, 5.0]]);
    let b = discs(w, h, &[[31.0, 29.5, 12.5], [62.0, 44.0, 4.0]]);
    let (fast, slow) = (fast_hausdorff(w, h, &a, &b), hausdorff(w, h, &a, &b));
    assert!((fast - slow).abs() < 1e-9, "the grid search changed the distance: {fast} against {slow}");
}

#[test]
fn equal_frames_pass_and_a_frame_with_ink_moved_fails_on_its_boundary() {
    let (w, h) = (64, 48);
    let paint = |cov: &[u8]| -> Picture {
        let rgba = cov
            .iter()
            .flat_map(|c| {
                let c = f64::from(*c) / 255.0;
                [0x30, 0x28, 0x20].map(|ink: u8| (f64::from(ink) * c + 240.0 * (1.0 - c)).round() as u8).into_iter().chain([255])
            })
            .collect();
        Picture { width: w, height: h, rgba, levels: vec![cov.to_vec()] }
    };
    let a = paint(&discs(w, h, &[[30.0, 24.0, 10.0]]));
    let m = measure(&a, &a, Rect::whole(w, h), Tiles { anchor: [0, 0] });
    assert!(m.failures(0.5).is_empty() && m.changed == 0, "a frame against itself: {m:?}");
    let b = paint(&discs(w, h, &[[32.0, 24.0, 10.0]]));
    let m = measure(&a, &b, Rect::whole(w, h), Tiles { anchor: [0, 0] });
    assert!(m.boundary() > 1.5 && m.failures(0.5).contains(&Criterion::Boundary), "ink moved by 2 px: {m:?}");
}

/// A disc of ink over paper, its colour from its coverage, the one level its coverage.
fn painted(w: u32, h: u32, cov: &[u8]) -> Picture {
    let rgba = cov
        .iter()
        .flat_map(|c| {
            let c = f64::from(*c) / 255.0;
            [0x30, 0x28, 0x20].map(|ink: u8| (f64::from(ink) * c + 240.0 * (1.0 - c)).round() as u8).into_iter().chain([255])
        })
        .collect();
    Picture { width: w, height: h, rgba, levels: vec![cov.to_vec()] }
}

#[test]
fn edge_pixels_are_judged_by_position_and_interior_pixels_by_colour() {
    // D58: an antialiased edge's colour may change as long as its silhouette stays within 0.5 px.
    let (w, h) = (64, 48);
    let cov = discs(w, h, &[[30.2, 24.3, 10.0]]);
    let a = painted(w, h, &cov);
    // Every partly covered pixel a quarter of the way toward its own side of half coverage's
    // opposite: up to about 30 ΔE at this contrast, the silhouette at half coverage unmoved.
    let shifted: Vec<u8> = cov.iter().map(|&c| if (1..=254).contains(&c) { if c >= 128 { 128 + (c - 128) / 4 } else { 1 + c / 4 } } else { c }).collect();
    let b = painted(w, h, &shifted);
    let m = measure(&a, &b, Rect::whole(w, h), Tiles { anchor: [0, 0] });
    assert!(m.edge_worst > 10.0 && m.edges > 0, "the edge's colour changed: {m:?}");
    assert!(m.worst == 0.0 && m.region == 0 && m.boundary() <= BOUNDARY_PX, "{m:?}");
    assert!(m.failures(BOUNDARY_PX).is_empty(), "an edge-only colour change passes: {:?}", m.failures(BOUNDARY_PX));
    // The same colour change on interior pixels (fully covered on both sides) fails.
    let mut c = a.clone();
    for (x, y) in [(29, 23), (30, 23), (29, 24), (30, 24), (31, 24)] {
        let i = ((y * w + x) * 4) as usize;
        c.rgba[i..i + 3].copy_from_slice(&[0x90, 0x80, 0x70]);
    }
    let m = measure(&a, &c, Rect::whole(w, h), Tiles { anchor: [0, 0] });
    let f = m.failures(BOUNDARY_PX);
    assert!(f.contains(&Criterion::Worst) && f.contains(&Criterion::Region), "an interior change fails: {m:?}");
    // A silhouette moved by more than half a pixel still fails, by its boundary.
    let moved = painted(w, h, &discs(w, h, &[[31.0, 24.3, 10.0]]));
    let m = measure(&a, &moved, Rect::whole(w, h), Tiles { anchor: [0, 0] });
    assert!(m.boundary() > BOUNDARY_PX && m.failures(BOUNDARY_PX).contains(&Criterion::Boundary), "ink moved by 0.8 px: {m:?}");
}

/// A picture of `levels` (coverage masks, lowest first) laid over paper at `opacities`, by area.
fn layered(w: u32, h: u32, levels: Vec<Vec<u8>>, opacities: &[f64]) -> Picture {
    let rgba = (0..(w * h) as usize)
        .flat_map(|i| {
            let clear: f64 = levels.iter().zip(opacities).map(|(l, a)| 1.0 - a * f64::from(l[i]) / 255.0).product();
            let o = 1.0 - clear;
            [0x30, 0x28, 0x20].map(|ink: u8| (f64::from(ink) * o + 240.0 * (1.0 - o)).round() as u8).into_iter().chain([255])
        })
        .collect();
    Picture { width: w, height: h, rgba, levels }
}

#[test]
fn edge_pixels_follow_every_level_and_translucent_ink_does_not_make_an_edge() {
    use fantasymapcraft_testkit::conformance::measure::edge_pixels;
    let (w, h) = (32, 16);
    let rect = Rect::whole(w, h);
    let tiles = Tiles { anchor: [0, 0] };
    // The lower level covers columns 4..28 fully; the upper one columns 10..20, with partly covered
    // pixels at 10 and 19 only. Both levels translucent (0.35 and 0.7).
    let low: Vec<u8> = (0..w * h).map(|i| if (4..28).contains(&(i % w)) { 255 } else { 0 }).collect();
    let high: Vec<u8> = (0..w * h)
        .map(|i| match i % w {
            10 => 90,
            19 => 200,
            11..=18 => 255,
            _ => 0,
        })
        .collect();
    let a = layered(w, h, vec![low.clone(), high.clone()], &[0.35, 0.7]);
    let edges = edge_pixels(&a, &a, rect);
    let column = |x: u32| edges[(5 * w + x) as usize];
    // Multi-level: a pixel the upper level crosses is an edge although the lower covers it fully;
    // translucent ink fully covering a pixel, at either level, is not.
    assert!(column(10) && column(19), "the upper level's partly covered pixels are edge pixels");
    assert!(!column(5) && !column(14) && !column(25) && !column(0), "fully covered or empty pixels are not, whatever the tone");
    // So a colour change on the upper level's edge passes, and one inside the translucent ink fails.
    let recolour = |p: &Picture, x: u32| {
        let mut q = p.clone();
        let i = ((5 * w + x) * 4) as usize;
        q.rgba[i..i + 3].copy_from_slice(&[0xe0, 0xd8, 0xd0]);
        q
    };
    let m = measure(&a, &recolour(&a, 10), rect, tiles);
    assert!(m.failures(BOUNDARY_PX).is_empty() && m.edge_worst > 10.0, "a colour change on a level's edge: {m:?}");
    let m = measure(&a, &recolour(&a, 14), rect, tiles);
    assert!(m.failures(BOUNDARY_PX).contains(&Criterion::Worst), "a colour change inside translucent ink: {m:?}");
}

#[test]
fn a_thin_stroke_is_all_edge_and_a_faint_speck_may_vanish_unjudged() {
    let (w, h) = (40, 20);
    let rect = Rect::whole(w, h);
    let tiles = Tiles { anchor: [0, 0] };
    // A hairline across the frame, half a pixel wide: every pixel it touches is an edge pixel, so
    // under D58 its colour is not judged at all, only its silhouette (at half coverage) and topology.
    let line: Vec<u8> = (0..w * h).map(|i| if i / w == 10 { 140 } else { 0 }).collect();
    let fainter: Vec<u8> = line.iter().map(|&c| if c > 0 { 130 } else { 0 }).collect();
    let (a, b) = (painted(w, h, &line), painted(w, h, &fainter));
    let m = measure(&a, &b, rect, tiles);
    assert_eq!(m.edges, w as usize, "the whole hairline is edge pixels");
    assert!(m.worst == 0.0 && m.failures(BOUNDARY_PX).is_empty(), "its colour is unjudged: {m:?}");
    // Thinned below half coverage the hairline is gone at half coverage on one side: the topology
    // clause catches it.
    let gone: Vec<u8> = line.iter().map(|&c| if c > 0 { 100 } else { 0 }).collect();
    let m = measure(&a, &painted(w, h, &gone), rect, tiles);
    assert!(m.failures(BOUNDARY_PX).contains(&Criterion::OneSided) || m.boundary().is_infinite(), "a hairline lost at half coverage: {m:?}");
    // A known limitation of D58 as approved: a speck below half coverage on one side and absent on
    // the other is an edge pixel (colour unjudged) with no silhouette at half coverage on either
    // side, so no clause sees it vanish, and one pixel moves a tile's mean little.
    let mut speck = vec![0u8; (w * h) as usize];
    speck[(5 * w + 7) as usize] = 110;
    let m = measure(&painted(w, h, &speck), &painted(w, h, &vec![0u8; (w * h) as usize]), rect, tiles);
    assert!(m.edge_worst > 10.0 && m.failures(BOUNDARY_PX).is_empty(), "a faint speck vanishing passes D58: {m:?}");
}

#[test]
fn a_sixteenth_of_coverage_at_full_ink_contrast_stays_within_c5() {
    // `gpu::wet::SLIVER_CAP`: a sliver's estimate may move an interior pixel's coverage by a
    // sixteenth. At the corpus look's darkest ink over its paper (each level's ink, and the land),
    // that is within C5's every-pixel ΔE.
    use fantasymapcraft_gpu::wet::SLIVER_CAP;
    use fantasymapcraft_testkit::parity::delta_e;
    let paper = [0xf0, 0xe6, 0xd0];
    for ink in [[0x3b, 0x2f, 0x22], [0x5a, 0x46, 0x30]] {
        let px =
            |o: f64| -> Vec<u8> { ink.iter().zip(paper).map(|(i, p)| (f64::from(*i) * o + f64::from(p) * (1.0 - o)).round() as u8).chain([255]).collect() };
        let worst =
            (0..=240).map(|k| f64::from(k) / 240.0).map(|o| delta_e(1, 1, &px(o), &px((o + SLIVER_CAP).min(1.0))).unwrap().max_delta_e).fold(0.0, f64::max);
        assert!(worst <= measure::WORST, "a sixteenth of {ink:?} over paper is {worst} ΔE");
    }
}

#[test]
fn the_tile_mean_is_over_the_whole_tile_however_little_of_it_the_handoff_covers() {
    // A 10 × 10 patch differs inside a 256 px tile: compared in a rectangle that holds only the
    // patch, the mean is still the whole tile's (and its border's), not the patch's.
    let (w, h) = (300, 300);
    let paper = [240u8, 230, 210, 255];
    let rgba: Vec<u8> = (0..w * h).flat_map(|_| paper).collect();
    let a = Picture { width: w, height: h, rgba: rgba.clone(), levels: vec![vec![0; (w * h) as usize]] };
    let mut b = a.clone();
    for y in 100..110 {
        for x in 100..110 {
            let i = ((y * w + x) * 4) as usize;
            b.rgba[i..i + 3].copy_from_slice(&[200, 190, 170]);
        }
    }
    let m = measure(&a, &b, Rect { x0: 98, y0: 98, x1: 112, y1: 112 }, Tiles { anchor: [0, 0] });
    assert!(m.worst > 5.0 && m.tile_mean < m.worst * 100.0 / (257.0 * 257.0) + 1e-9, "the patch's mean, not the tile's: {m:?}");
}

#[test]
fn gpu_conformance_replays_scripted_strokes_through_every_handoff() {
    let Some(gpu) = crate::parity::gpu("gpu_conformance_replays_scripted_strokes_through_every_handoff") else { return };
    let pack = Arc::new(fantasymapcraft_engine::looks::development_pack().unwrap());
    let recipes = conformance::recipes(&pack).unwrap();
    let scenes: Vec<corpus::Scene> =
        corpus::scripted(&recipes[0]).into_iter().filter(|s| s.name.contains("tight turn") || s.name.contains("erasing a bay")).collect();
    let cases = conformance::cases(&scenes, &pack, &recipes, &[1]);
    let results = conformance::run_all(gpu, &cases, false, |_| {}).unwrap();
    assert_eq!(results.len(), 4, "the tight turn with three brushes, the bay with Land-rough");
    for r in &results {
        assert!(r.error.is_none(), "{} with {}: {:?}", r.scene, r.brush, r.error);
        let events: Vec<Event> = r.handoffs.iter().map(|h| h.event).collect();
        for e in [Event::Flush, Event::Seal, Event::Commit, Event::ViewChange, Event::WetToDry] {
            assert!(events.contains(&e), "{} with {}: no {} handoff", r.scene, r.brush, e.name());
        }
        // The commit of a mark stroke compares the tiles dried while it was painted with the painted
        // builder's whole-ribbon ink: the same contours, so within C5; a land stroke's compares
        // its speculative outline's wet edge with the committed one's.
        // B.3 item 4 runs on every stroke but the eraser (which dries whole at seal).
        let temporal = r.temporal.as_ref().filter(|t| t.frames > 0);
        assert!(r.scene.contains("erasing") || temporal.is_some_and(|t| t.flips.is_empty()), "{} with {}: {:?}", r.scene, r.brush, r.temporal);
        let commit = r.handoffs.iter().find(|h| h.event == Event::Commit).unwrap();
        assert!(commit.failures.is_empty(), "{} with {}: the commit moved the ink: {:?}", r.scene, r.brush, commit.measures);
        if r.brush == "land-rough" {
            continue;
        }
        // P1-C1: the overlay draws a dried tile's own contours by area, so against `render`'s
        // drawing of the same shapes only rasterisation differs, within C5; and after a view change
        // both draw those polygons at the new zoom, so the redraw is within C5 too.
        let (_, raster) = r.isolation.iter().find(|(what, _)| what.contains("rasterisation alone")).unwrap();
        assert!(raster.failures(BOUNDARY_PX).is_empty(), "{} with {}: the dried tiles on the GPU against render: {raster:?}", r.scene, r.brush);
        let view = r.handoffs.iter().find(|h| h.event == Event::ViewChange).unwrap();
        assert!(view.failures.is_empty(), "{} with {}: the view change: {:?}", r.scene, r.brush, view.measures);
    }
}

/// P1-C2: land is drawn wet from the worker's validated edge, so wet and dry draw the same
/// polygons and only the coverage rule differs; a fixed lag is the lag every frame shows; the
/// worker's costs are recorded.
#[test]
fn gpu_conformance_land_draws_the_workers_edge_at_its_lag() {
    let Some(gpu) = crate::parity::gpu("gpu_conformance_land_draws_the_workers_edge_at_its_lag") else { return };
    let pack = Arc::new(fantasymapcraft_engine::looks::development_pack().unwrap());
    let recipes = conformance::recipes(&pack).unwrap();
    let land: Vec<_> = recipes.iter().filter(|r| r.id.as_str() == "land-rough").cloned().collect();
    let scenes: Vec<corpus::Scene> =
        corpus::scripted(&recipes[0]).into_iter().filter(|s| s.name.contains("in and out of a coast") || s.name.contains("channel")).collect();
    let cases = conformance::cases(&scenes, &pack, &land, &[1]);
    assert_eq!(cases.len(), 2);
    let lag = 2;
    let results = conformance::run_all_with(gpu, &cases, false, LandWet::WorkerTail { lag: Some(lag) }, |_| {}).unwrap();
    for r in &results {
        assert!(r.error.is_none(), "{}: {:?}", r.scene, r.error);
        let tail = r.tail.as_ref().unwrap();
        assert!(tail.lags.len() > 4 && tail.penup_ms.is_some() && !tail.compute_ms.is_empty());
        // Every frame from the lag on shows exactly the result `lag` frames behind it.
        assert!(tail.lags.iter().skip(lag as usize).all(|(f, _)| *f == u64::from(lag)), "{}: {:?}", r.scene, tail.lags);
        // Wet and dry draw the same polygons: the worker's edge drawn by `render` is the painted
        // builder's dry edge. What is left between wet and dry is the coverage rule (eight samples
        // against area), which moves to P1-C1's exact-area pass.
        let same = &r.isolation.iter().find(|(what, _)| what == run::LAND_SAME).unwrap().1;
        assert!(same.one_sided.components + same.one_sided.holes == 0 && same.boundary() == 0.0 && same.worst < 2.0, "{}: {same:?}", r.scene);
        let h2 = r.handoffs.iter().find(|h| h.event == Event::WetToDry && h.what.contains("(H2)")).unwrap();
        let coverage = &r.isolation.iter().find(|(what, _)| what == run::LAND_COVERAGE).unwrap().1;
        assert!((h2.measures.worst - coverage.worst).abs() < 2.0, "{}: the H2 handoff is not the coverage rule's alone", r.scene);
    }
}

/// Land edge v2: behind the displaced edge near the pen the wet frame is the worker's validated
/// edge by exact area, so at the end of the stroke (the committed edge, no zone) wet and dry agree
/// on colour, position and topology (H2) and the wet fill is `render`'s; the join records its
/// zone, its costs and its rim.
#[test]
fn gpu_conformance_land_v2_is_the_validated_edge_by_area_behind_the_pen() {
    let Some(gpu) = crate::parity::gpu("gpu_conformance_land_v2_is_the_validated_edge_by_area_behind_the_pen") else { return };
    let pack = Arc::new(fantasymapcraft_engine::looks::development_pack().unwrap());
    let recipes = conformance::recipes(&pack).unwrap();
    let land: Vec<_> = recipes.iter().filter(|r| r.id.as_str() == "land-rough").cloned().collect();
    let scenes: Vec<corpus::Scene> =
        corpus::scripted(&recipes[0]).into_iter().filter(|s| s.name.contains("in and out of a coast") || s.name.contains("channel")).collect();
    let cases = conformance::cases(&scenes, &pack, &land, &[1]);
    assert_eq!(cases.len(), 2);
    let results = conformance::run_all_with(gpu, &cases, false, LandWet::Joined { lag: Some(2) }, |_| {}).unwrap();
    for r in &results {
        assert!(r.error.is_none(), "{}: {:?}", r.scene, r.error);
        let tail = r.tail.as_ref().unwrap();
        assert!(tail.zone_ms.len() > 4 && tail.zone_ms.len() == tail.ui_ms.len() && tail.rim_frames > 0 && !tail.rim_px.is_empty(), "{}", r.scene);
        let h2 = r.handoffs.iter().find(|h| h.event == Event::WetToDry && h.what.contains("(H2)")).unwrap();
        assert!(h2.failures.is_empty(), "{}: H2: {:?}", r.scene, h2.failures);
        let coverage = &r.isolation.iter().find(|(what, _)| what == run::LAND_COVERAGE_AREA).unwrap().1;
        assert!(coverage.one_sided.components + coverage.one_sided.holes == 0 && coverage.boundary() < 0.25, "{}: {coverage:?}", r.scene);
        assert_eq!(tail.unfactored, 0, "{}: frames drawn unfactored with room for every factor", r.scene);
        // B.3a on G3's compositor: the water line follows the results as sets that fade in, with
        // no seam, no change away from an outline change, and the dry derivation's line once
        // settled; B.3 item 4 over the zone's tiles.
        let c = r.consequence.as_ref().unwrap();
        assert!(c.error.is_none() && c.published > 1 && c.frames > c.published && c.changed_tiles > 0, "{}: {c:?}", r.scene);
        assert!(c.passes(), "{}: {:?} {:?} {:?}", r.scene, c.seam, c.spontaneous, c.settled);
        let t = r.temporal.as_ref().unwrap();
        assert!(t.changes > 0 && t.flips.is_empty(), "{}: {t:?}", r.scene);
    }
}

/// Fix round 2 (review of #73): where the zone's rim runs along a coast, the joined land's
/// polygons (validated outside the zone, displaced inside) can split a piece off at a pinch: it
/// touches the rest at a point. The drawn frame keeps it joined (the same parts at half coverage as
/// either edge alone), so it is counted as a pinch, not as a part of the rim's. The owner's stroke
/// #7 at 4× pinched only with land's old narrowing ends (D80 draws land at its set width), so the
/// scene is scripted: a looping mouse stroke across a straight coast, at 4×, pinching at frame 24.
#[test]
fn gpu_conformance_land_v2_a_pinch_at_the_rim_is_not_a_part() {
    use fantasymapcraft_base::{Sample, Tool};
    use fantasymapcraft_stroke::Device;
    let Some(gpu) = crate::parity::gpu("gpu_conformance_land_v2_a_pinch_at_the_rim_is_not_a_part") else { return };
    let pack = Arc::new(fantasymapcraft_engine::looks::development_pack().unwrap());
    let recipes = conformance::recipes(&pack).unwrap();
    let land: Vec<_> = recipes.iter().filter(|r| r.id.as_str() == "land-rough").cloned().collect();
    // `ms` of samples 4 ms apart along `path`, drained 4 per frame; a pen at full pressure.
    let gesture = |device: Device, ms: f64, path: &dyn Fn(f64) -> [f64; 2]| {
        let n = (ms / 4.0).round() as usize + 1;
        let tool = if device == Device::Pen { Tool::Pen } else { Tool::Mouse };
        let samples: Vec<Sample> = (0..n)
            .map(|i| {
                let [x, y] = path(i as f64 / (n - 1) as f64);
                // On a 1/64 map unit grid, so a platform's last-bit sin and cos do not move them.
                let [x, y] = [(x * 64.0).round() / 64.0, (y * 64.0).round() / 64.0];
                Sample { t_ms: 1000.0 + i as f64 * 4.0, x, y, scale: 1.0, pressure: (device == Device::Pen).then_some(1.0), tilt: None, twist: None, tool }
            })
            .collect();
        let frames = samples.chunks(4).map(|c| c.len() as u32).collect();
        corpus::Gesture { device, samples, frames, mode: fantasymapcraft_brush_model::Mode::Add }
    };
    let tau = std::f64::consts::TAU;
    let coast = gesture(Device::Pen, 600.0, &|t| [600.0 + 300.0 * t, 600.0]);
    // Found by a search; the pinch is sensitive to the path, so its numbers are kept as found.
    let loops = gesture(Device::Mouse, 871.6931720264256, &|t| {
        let s = t * t * (3.0 - 2.0 * t);
        let (a, b) = (3.189216387923807 * tau * s + 5.358980389963835, 6.502454701811075 * tau * s + 2.0403222443070264);
        [600.0 + 341.75288756377995 * s + 54.297062531113625 * b.cos(), 600.0 + 79.9551085010171 * a.sin() + 54.297062531113625 * b.sin()]
    });
    let scene = corpus::Scene {
        name: "scripted: loops across a coast".to_owned(),
        source: corpus::Source::Scripted,
        targets: vec![corpus::Target::Land],
        before: vec![coast],
        stack: Vec::new(),
        gesture: loops,
        hand: corpus::HandKnobs::defaults(&recipes[0]),
        coast: None,
    };
    let cases = conformance::cases(&[scene], &pack, &land, &[4]);
    assert_eq!(cases.len(), 1);
    let results = conformance::run_all_with(gpu, &cases, false, LandWet::Joined { lag: Some(2) }, |_| {}).unwrap();
    let r = results.first().unwrap();
    assert!(r.error.is_none(), "{:?}", r.error);
    let tail = r.tail.as_ref().unwrap();
    assert!(tail.rim_pinches >= 1, "the pinch at frame 24 is gone: {:?}", tail.rim_events);
    assert!(tail.rim_topology == 0 && tail.rim_drawn_parts == 0, "{:?}", tail.rim_events);
}

/// Original geometry constructed here: clipping two offset rectangles at x = 32 leaves
/// opposite squares touching at (32, 32). No smoothing, sampling or recipe defaults are involved.
#[test]
fn gpu_conformance_constructed_rim_pinch_is_connected() {
    use fantasymapcraft_geom::{GridPoint, MultiPolygon};
    use fantasymapcraft_testkit::conformance::draw::{ViewRect, Wet};
    let Some(gpu) = crate::parity::gpu("gpu_conformance_constructed_rim_pinch_is_connected") else { return };
    let rect = |x0: i64, y0: i64, x1: i64, y1: i64| {
        let points = [(x0, y0), (x1, y0), (x1, y1), (x0, y1)].map(|(x, y)| GridPoint::new(x * 1024, y * 1024));
        MultiPolygon::from_loops(&[points.to_vec()], &Default::default(), &Default::default()).unwrap()
    };
    let (displaced, validated, zone) = (rect(16, 32, 48, 48), rect(16, 16, 48, 32), rect(32, 0, 64, 64));
    let mut wet = Wet::new(gpu).unwrap();
    let view = ViewRect { origin: [0, 0], qpp: 1024, width: 64, height: 64 };
    let mut out = run::CaseResult {
        scene: "constructed rim pinch".into(),
        brush: "land-rough".into(),
        zoom: 1,
        tail: None,
        handoffs: Vec::new(),
        notes: Vec::new(),
        error: None,
        evidence: None,
        isolation: Vec::new(),
        press: None,
        consequence: None,
        temporal: None,
        stack: None,
    };
    let (stats, drawn) = run::constructed_join(&mut wet, [&displaced, &validated, &zone], &view, &mut out).unwrap();
    assert!(stats.rim_topology == 0 && stats.rim_drawn_parts == 0, "{:?}", stats.rim_events);
    assert!(stats.rim_frames > 0 && stats.rim_pinches > 0, "{:?}", stats.rim_events);
    assert!(out.passes() && out.handoffs.is_empty(), "{:?}", out.handoffs);
    let drawn = drawn.expect("the flagged pinch must be drawn and judged");
    let coverage = &drawn.levels[0];
    // Both squares survived the real GPU join; the cross-quadrants remain water.
    for (x, y) in [(24, 24), (40, 40)] {
        assert!(coverage[y * 64 + x] > 127);
    }
    for (x, y) in [(40, 24), (24, 40)] {
        assert!(coverage[y * 64 + x] < 128);
    }
    assert_eq!(measure::half_coverage_topology(drawn.width, drawn.height, coverage), (1, 0));
}

/// Review of #73, finding 3: when a result's factors do not fit the GPU (here a cap of no corner),
/// the frames drawn without them are counted per case and said in its notes, and the join is
/// measured on the edge as drawn (the harness refuses a frame the GPU drew otherwise).
#[test]
fn gpu_conformance_land_v2_counts_and_measures_frames_drawn_unfactored() {
    let Some(gpu) = crate::parity::gpu("gpu_conformance_land_v2_counts_and_measures_frames_drawn_unfactored") else { return };
    let pack = Arc::new(fantasymapcraft_engine::looks::development_pack().unwrap());
    let recipes = conformance::recipes(&pack).unwrap();
    let land: Vec<_> = recipes.iter().filter(|r| r.id.as_str() == "land-rough").cloned().collect();
    let scenes: Vec<corpus::Scene> = corpus::scripted(&recipes[0]).into_iter().filter(|s| !s.before.is_empty()).collect();
    let cases = conformance::cases(&scenes, &pack, &land, &[1]);
    let results = conformance::run_all_capped(gpu, &cases, false, LandWet::Joined { lag: Some(2) }, 0, |_| {}).unwrap();
    let mut degraded = 0;
    for r in &results {
        assert!(r.error.is_none(), "{}: {:?}", r.scene, r.error);
        let tail = r.tail.as_ref().unwrap();
        assert!(tail.unfactored <= tail.rim_frames);
        if tail.unfactored > 0 {
            degraded += 1;
            assert!(r.notes.iter().any(|n| n.contains("without the result's validation")), "{}: {:?}", r.scene, r.notes);
        }
    }
    assert!(degraded > 0, "no scripted land stroke had factors to leave out");
}

/// Fix round 2 (B.3 item 4 on the owner's strokes): pen-up is one presentation, so a tile the
/// flush re-wets and the seal dries again at the same moment is no change (Dry #18); and the
/// drying model holds a tile wet until `T_min` after its last change, so a tile the tip zone grazes
/// for one frame does not dry again a frame later (Dry #6).
#[test]
fn gpu_conformance_ink_tiles_do_not_flip_at_pen_up_or_when_the_tip_grazes_them() {
    let Some(gpu) = crate::parity::gpu("gpu_conformance_ink_tiles_do_not_flip_at_pen_up_or_when_the_tip_grazes_them") else { return };
    let pack = Arc::new(fantasymapcraft_engine::looks::development_pack().unwrap());
    let recipes = conformance::recipes(&pack).unwrap();
    let dry: Vec<_> = recipes.iter().filter(|r| r.id.as_str() == "dry").cloned().collect();
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("testdata/conformance/owner-mouse-1.json");
    let scenes: Vec<corpus::Scene> = corpus::recording("owner-mouse-1.json", &std::fs::read(path).unwrap(), &recipes)
        .unwrap()
        .into_iter()
        .filter(|s| s.name.ends_with(" #6") || s.name.ends_with(" #18"))
        .collect();
    let cases = conformance::cases(&scenes, &pack, &dry, &[1]);
    assert_eq!(cases.len(), 2);
    for r in conformance::run_all(gpu, &cases, false, |_| {}).unwrap() {
        assert!(r.error.is_none(), "{}: {:?}", r.scene, r.error);
        let t = r.temporal.as_ref().unwrap();
        assert!(t.changes > 0, "{}: no tile changed state", r.scene);
        assert!(t.flips.is_empty(), "{}: {:?}", r.scene, t.flips);
    }
}

#[test]
fn a_recording_is_refused_for_an_unknown_ending_knobs_out_of_bounds_or_no_committed_stroke() {
    let pack = fantasymapcraft_engine::looks::development_pack().unwrap();
    let recipes = conformance::recipes(&pack).unwrap();
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("testdata/conformance/owner-mouse-1.json");
    let text = String::from_utf8(std::fs::read(path).unwrap()).unwrap();
    assert!(corpus::recording("owner", text.as_bytes(), &recipes).is_ok_and(|s| !s.is_empty()));
    let ending = text.replacen("\"end\":\"up\"", "\"end\":\"lifted\"", 1);
    assert!(corpus::recording("ending", ending.as_bytes(), &recipes).is_err(), "an ending the rig does not write");
    let speed = text.replacen("\"full_speed_px_per_s\":4096.0", "\"full_speed_px_per_s\":0.0", 1);
    assert_ne!(speed, text);
    assert!(corpus::recording("speed", speed.as_bytes(), &recipes).is_err(), "a full speed of 0");
    // The file's land knobs predate D60 (an end taper, the old speed curve): it still reads, since
    // no stroke of it painted land; one that did is refused, for the pack's land is another brush now.
    let land = text.replacen("\"recipe\":\"solid-rough\"", "\"recipe\":\"land-rough\"", 1);
    assert_ne!(land, text);
    assert!(corpus::recording("land", land.as_bytes(), &recipes).is_err(), "land knobs tuned away from the pack's");
    // An unused recipe's knobs are still checked against its bounds, as the rig checks them.
    let unused_land = r#""land-rough":{"size_px":40.0,"min_size_ratio":0.25,"end_taper_px":30.0}"#;
    assert!(text.contains(unused_land));
    for bad in [
        r#""land-rough":{"size_px":0.0,"min_size_ratio":0.25,"end_taper_px":30.0}"#,
        r#""land-rough":{"size_px":40.0,"min_size_ratio":0.25,"end_taper_px":-1.0}"#,
    ] {
        assert!(corpus::recording("unused", text.replacen(unused_land, bad, 1).as_bytes(), &recipes).is_err(), "{bad}");
    }
    let unknown = text.replacen("\"recipe\":\"solid-rough\"", "\"recipe\":\"no-such-brush\"", 1);
    assert!(corpus::recording("unknown", unknown.as_bytes(), &recipes).is_err(), "a recipe the pack does not have");
    let raster = text.replace("\"side\":\"vector\"", "\"side\":\"raster\"");
    assert!(corpus::recording("raster", raster.as_bytes(), &recipes).is_err(), "no committed vector stroke");
}

#[test]
fn the_reference_areas_are_the_shaders_contour_integrated() {
    use fantasymapcraft_gpu::lattice::cell_inside;
    use fantasymapcraft_marks::Level;
    use fantasymapcraft_testkit::conformance::reference::cell_coverage;
    // Cells of every kind (corners in and out, saddles joined and apart, values on the levels), at
    // two deposit levels, against `gpu`'s inside test at the centres of a fine grid of points.
    let levels = [(Level::at_least(0.25), 0.35), (Level::at_least(0.55), 0.7)];
    let cells: [[f32; 4]; 8] = [
        [0.9, 0.1, 0.1, 0.1],
        [0.9, 0.6, 0.3, 0.0],
        [0.9, 0.0, 0.0, 0.9],
        [0.0, 0.8, 0.8, 0.0],
        [0.6, 0.2, 0.1, 0.56],
        [0.25, 0.55, 0.55, 0.25],
        [1.0, 1.0, 1.0, 0.3],
        [-1.25, 0.7, 0.4, 0.9],
    ];
    // A window cutting the cell, as a pixel smaller than a cell does.
    let window = [[0.1, 0.05], [0.85, 0.05], [0.85, 0.9], [0.1, 0.9]];
    let n = 400;
    for [tl, tr, bl, br] in cells {
        let (cov, pointwise) = cell_coverage([tl, tr, bl, br], &levels, &window);
        let (mut sampled, mut sampled_pointwise, mut count) = ([0.0; 2], 0.0, 0.0);
        for sy in 0..n {
            for sx in 0..n {
                let (fx, fy) = (0.1 + 0.75 * (f64::from(sx) + 0.5) / f64::from(n), 0.05 + 0.85 * (f64::from(sy) + 0.5) / f64::from(n));
                let mut clear = 1.0;
                for (k, (level, tone)) in levels.iter().enumerate() {
                    if cell_inside(tl, tr, bl, br, *level, fx, fy) {
                        sampled[k] += 1.0;
                        clear *= 1.0 - tone;
                    }
                }
                sampled_pointwise += 1.0 - clear;
                count += 1.0;
            }
        }
        let area = 0.75 * 0.85;
        for k in 0..2 {
            assert!(
                (cov[k] - sampled[k] / count * area).abs() < 0.005,
                "level {k} of {:?}: {} against {}",
                [tl, tr, bl, br],
                cov[k],
                sampled[k] / count * area
            );
        }
        assert!((pointwise - sampled_pointwise / count * area).abs() < 0.005, "the pointwise composite of {:?}", [tl, tr, bl, br]);
    }
    // Where two levels cover the same part of a pixel, composing them at each point is not composing
    // their areas: over the same half, 1 − 0.75 · 0.55 of it pointwise, less than by area.
    let same = [(Level::at_least(0.5), 0.25), (Level::at_least(0.5), 0.45)];
    let (cov, pointwise) = cell_coverage([1.0, 1.0, 0.0, 0.0], &same, &[[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]]);
    let by_area = 1.0 - (1.0 - 0.25 * cov[0]) * (1.0 - 0.45 * cov[1]);
    assert!((cov[0] - 0.5).abs() < 1e-9 && pointwise < by_area, "pointwise {pointwise} against by area {by_area}");
}

/// Fix round 3 (review of #73): a drawn land frame with a part or a hole that neither edge has
/// alone fails its case, a handoff of its own with the frame and its evidence; an island split
/// off and an inlet closed at the rim (land still one part, the water gaining a hole) both flip
/// the verdict, and a frame with the edges' own topology does not.
#[test]
fn a_drawn_join_defect_fails_the_case() {
    use fantasymapcraft_testkit::conformance::draw::ViewRect;
    use fantasymapcraft_testkit::conformance::measure::Picture;
    let (w, h) = (40u32, 30u32);
    // Land: the left half, with an inlet cut into it from the left edge at rows 12 to 17.
    let land = |island: bool, closed: bool| {
        let c: Vec<u8> = (0..h)
            .flat_map(|y| (0..w).map(move |x| (x, y)))
            .map(|(x, y)| {
                let inlet = (12..18).contains(&y) && x < 15 && (!closed || x > 0);
                let ground = x < 20 && !inlet;
                let isle = island && (28..32).contains(&x) && (10..14).contains(&y);
                if ground || isle { 255 } else { 0 }
            })
            .collect();
        Picture { width: w, height: h, rgba: c.iter().flat_map(|&v| [v, v, v, 255]).collect(), levels: vec![c] }
    };
    let view = ViewRect { origin: [0, 0], qpp: 1024, width: w, height: h };
    let (a, b) = (land(false, false), land(false, false));
    let case = || run::CaseResult {
        tail: None,
        scene: "synthetic".into(),
        brush: "land-rough".into(),
        zoom: 1,
        handoffs: Vec::new(),
        notes: Vec::new(),
        error: None,
        evidence: None,
        isolation: Vec::new(),
        press: None,
        consequence: None,
        temporal: None,
        stack: None,
    };
    let mut same = case();
    assert!(!run::judge_join(&mut same, 7, 1024, &view, &land(false, false), &[&a, &b], true) && same.passes());
    for (what, drawn) in [("an island split off", land(true, false)), ("an inlet closed at the rim", land(false, true))] {
        let mut r = case();
        assert!(r.passes());
        assert!(run::judge_join(&mut r, 7, 1024, &view, &drawn, &[&a, &b], true), "{what}");
        assert!(!r.passes(), "{what}: the case still passes");
        let j = r.handoffs.iter().find(|h| h.event == Event::Join).unwrap();
        assert_eq!(j.frame, Some(7));
        assert!(j.measures.one_sided.components + j.measures.one_sided.holes == 1, "{what}: {:?}", j.measures.one_sided);
        assert!(r.evidence.as_ref().is_some_and(|e| e.event == Event::Join), "{what}: no evidence kept");
    }
}

/// Fix round 4 (D65, D64): a press on land next to a channel 3 map units wide (wide land on one
/// side, a stroke 3 units off on the other) leaves the existing coast as it dried: on the first
/// frames after the press, the drawn frame equals the land drawn dry before the stroke outside the
/// stroke's own land, in position and topology, alone and as the rig shows it.
#[test]
fn gpu_conformance_land_v2_a_press_beside_a_channel_leaves_the_coast_as_it_dried() {
    use fantasymapcraft_base::{Sample, Tool};
    use fantasymapcraft_brush_model::Mode;
    use fantasymapcraft_stroke::Device;
    let Some(gpu) = crate::parity::gpu("gpu_conformance_land_v2_a_press_beside_a_channel_leaves_the_coast_as_it_dried") else { return };
    let pack = Arc::new(fantasymapcraft_engine::looks::development_pack().unwrap());
    let recipes = conformance::recipes(&pack).unwrap();
    let land: Vec<_> = recipes.iter().filter(|r| r.id.as_str() == "land-rough").cloned().collect();
    let channel = corpus::scripted(&recipes[0]).into_iter().find(|s| s.name.contains("channel")).unwrap();
    // A straight pen stroke in map units, 4 ms a sample, 16 ms a frame.
    let line = |from: [f64; 2], to: [f64; 2], ms: f64| {
        let n = (ms / 4.0) as usize + 1;
        let samples: Vec<Sample> = (0..n)
            .map(|i| {
                let t = i as f64 / (n - 1) as f64;
                let (x, y) = (from[0] + (to[0] - from[0]) * t, from[1] + (to[1] - from[1]) * t);
                Sample { t_ms: 1000.0 + i as f64 * 4.0, x, y, scale: 1.0, pressure: Some(1.0), tilt: None, twist: None, tool: Tool::Pen }
            })
            .collect();
        let frames = samples.chunks(4).map(|c| c.len() as u32).collect();
        corpus::Gesture { device: Device::Pen, samples, frames, mode: Mode::Add }
    };
    // Land from y = -100 to 20 (map units about (600, 600)); the stroke beyond the channel at 43.
    let mut before: Vec<corpus::Gesture> = (0..4).map(|k| line([600.0, 600.0 - 25.0 * k as f64], [900.0, 600.0 - 25.0 * k as f64], 600.0)).collect();
    before.push(channel.gesture.clone());
    let press = line([740.0, 592.0], [752.0, 591.0], 160.0);
    let scene = corpus::Scene { name: "a press beside a channel".into(), gesture: press, before, ..channel };
    let cases = conformance::cases(&[scene], &pack, &land, &[1]);
    assert_eq!(cases.len(), 1);
    let results = conformance::run_all_with(gpu, &cases, false, LandWet::Joined { lag: Some(1) }, |_| {}).unwrap();
    let r = results.first().unwrap();
    assert!(r.error.is_none(), "{:?}", r.error);
    let p = r.press.as_ref().unwrap();
    assert_eq!(p.moved_px.len(), run::PRESS_FRAMES);
    // The overlay alone (what the join draws), and as the rig shows it (fix round 6: laid
    // source-over on the canvas tiles without the land, which the overlay draws in their place).
    let worst = p.moved_px.iter().chain(&p.shown_moved_px).copied().fold(0.0, f64::max);
    assert!(
        worst < 0.25 && p.topology.iter().chain(&p.shown_topology).all(|t| *t == 0),
        "the existing coast moved {worst} px; topology {:?} / {:?}",
        p.topology,
        p.shown_topology
    );
}

/// Fix round 5 (review of #73): "as the rig shows it" is the overlay laid source-over on the dry
/// canvas, as the compositor lays it. Where both cover an unchanged coast pixel by 40%, the pixel
/// is 64% land and crosses half coverage, so redrawing the same antialiased coast moves the
/// half-coverage contour into it; taking the larger coverage of the two (40%) would hide it.
#[test]
fn a_land_overlay_over_the_dry_canvas_is_source_over() {
    let (w, h) = (8u32, 8u32);
    // Land in columns 0 to 3, the coast pixel column 4 at 40%, water beyond.
    let c: Vec<u8> = (0..w * h)
        .map(|i| match i % w {
            0..=3 => 255,
            4 => 102,
            _ => 0,
        })
        .collect();
    let picture = Picture { width: w, height: h, rgba: c.iter().flat_map(|&v| [255 - v, 255 - v, 255 - v, 255]).collect(), levels: vec![c] };
    let land = [40, 40, 40, 255];
    let over = run::over_canvas(&picture, &picture, land);
    assert!(
        over.levels[0].iter().enumerate().all(|(i, v)| if i as u32 % w == 4 { *v == 163 } else { *v == picture.levels[0][i] }),
        "{:?}",
        &over.levels[0][..8]
    );
    let m = measure(&over, &picture, Rect::whole(w, h), Tiles { anchor: [0, 0] });
    // The half-coverage contour (interpolated) moves into the coast pixel by about 0.38 px; with
    // the larger of the two coverages it would not move at all.
    assert!(m.boundary() > 0.3, "the silhouette did not move: {}", m.boundary());
}

mod stack;

mod consequence {
    //! B.3a's three mechanical checks and B.3 item 4, each on a deliberately broken input.

    use std::collections::{BTreeMap, BTreeSet};
    use std::sync::Arc;

    use fantasymapcraft_base::{Limits, Mu, ObjectId, Quanta};
    use fantasymapcraft_brush_model::Outline;
    use fantasymapcraft_derive::Pixels;
    use fantasymapcraft_doc::PaintedKind;
    use fantasymapcraft_geom::{BooleanBudget, GridPoint, MultiPolygon};
    use fantasymapcraft_gpu::TILE;
    use fantasymapcraft_region::{WaterBudget, WaterLine, water_line};
    use fantasymapcraft_testkit::conformance::consequence::{
        self, Cell, FINAL_TOLERANCE, SEAM_TOLERANCE, T_MIN_MS, TileFrame, cell_area, changed_cells, set_cells, spontaneous,
    };
    use fantasymapcraft_testkit::conformance::draw::{self, Object, ViewRect, line_pixels};

    const INK: [u8; 4] = [0x3d, 0x64, 0x70, 0xff];
    /// Four pixels a map unit, so the line (0.5 wide) is two pixels wide.
    const QPP: i64 = 256;

    /// A land polygon of map-unit corners (`[x, y]`).
    fn land(corners: &[[i64; 2]]) -> MultiPolygon {
        let ring: Vec<GridPoint> = corners.iter().map(|c| GridPoint::new(c[0] * 1024, c[1] * 1024)).collect();
        MultiPolygon::from_loops(&[ring], &Limits::default(), &BooleanBudget::default()).unwrap()
    }

    fn style() -> (WaterLine, Quanta) {
        (WaterLine::new(Mu(1.5), Mu(0.5)).unwrap(), Quanta(512))
    }

    fn line_of(region: &MultiPolygon) -> Arc<MultiPolygon> {
        Arc::new(water_line(region, &style().0, &Limits::default(), &WaterBudget::default()).unwrap())
    }

    /// A view over map units 0..160 × 0..120 whose tile grid is offset from its corner.
    fn view() -> ViewRect {
        ViewRect { origin: [-37 * QPP, -53 * QPP], qpp: QPP, width: 160 * 4, height: 120 * 4 }
    }

    const ISLAND: [[i64; 2]; 5] = [[20, 20], [130, 30], [140, 100], [60, 110], [25, 80]];

    /// The cells laid side by side over the view, as the compositor places them at weight 1.
    fn assembled(cells: &BTreeMap<Cell, Pixels>, view: &ViewRect) -> Vec<u8> {
        let (w, h) = (view.width as i64, view.height as i64);
        let anchor = [view.origin[0] / view.qpp, view.origin[1] / view.qpp];
        let mut out = vec![0u8; (w * h * 4) as usize];
        let t = i64::from(TILE);
        for (&(c, r), p) in cells {
            for y in 0..t {
                for x in 0..t {
                    let (vx, vy) = (c * t + x - anchor[0], r * t + y - anchor[1]);
                    if (0..w).contains(&vx) && (0..h).contains(&vy) {
                        let (i, j) = (((vy * w + vx) * 4) as usize, ((y * t + x) * 4) as usize);
                        out[i..i + 4].copy_from_slice(&p.rgba()[j..j + 4]);
                    }
                }
            }
        }
        out
    }

    fn anchor(view: &ViewRect) -> [i64; 2] {
        [view.origin[0] / view.qpp, view.origin[1] / view.qpp]
    }

    /// B.3a.1: the line drawn tile by tile meets itself at every border, within the antialiasing
    /// tolerance; a tile of the next revision beside tiles of the last is a seam.
    #[test]
    fn a_water_line_drawn_tile_by_tile_has_no_seam_and_a_tile_of_another_revision_does() {
        let view = view();
        let (_, width) = style();
        let line = line_of(&land(&ISLAND));
        let whole = line_pixels(&line, width, INK, view.area(), view.width, view.height).unwrap();
        let mut cells = set_cells(&line, width, INK, &view).unwrap();
        assert!(cells.len() > 4, "the line crosses several tile borders");
        let tiled = assembled(&cells, &view);
        let d = consequence::seam(&tiled, whole.rgba(), view.width, view.height, anchor(&view), SEAM_TOLERANCE);
        assert_eq!(d.pixels, 0, "the line drawn tile by tile steps at a border: {d:?}");
        // The next revision moved the coast a map unit; one tile shows it already.
        let moved: Vec<[i64; 2]> = ISLAND.iter().map(|c| [c[0] + 1, c[1]]).collect();
        let next = set_cells(&line_of(&land(&moved)), width, INK, &view).unwrap();
        let (cell, tile) = next.iter().find(|(c, _)| cells.contains_key(c)).map(|(c, p)| (*c, p.clone())).unwrap();
        cells.insert(cell, tile);
        let d = consequence::seam(&assembled(&cells, &view), whole.rgba(), view.width, view.height, anchor(&view), SEAM_TOLERANCE);
        assert!(d.pixels > 0 && d.worst > SEAM_TOLERANCE, "a tile of another revision is not a seam: {d:?}");
    }

    /// B.3a.2: a set's tiles change only within the line's reach of an outline change; a tile that
    /// changes away from it, or any change with no outline change, is spontaneous.
    #[test]
    fn a_water_set_changing_away_from_any_outline_change_is_spontaneous() {
        let view = view();
        let (line, width) = style();
        let reach = line.reach() + view.qpp;
        let before = land(&ISLAND);
        // One corner pushed out: the far side of the island keeps its edges.
        let after = land(&[[20, 20], [130, 30], [150, 110], [60, 110], [25, 80]]);
        let (a, b) = (set_cells(&line_of(&before), width, INK, &view).unwrap(), set_cells(&line_of(&after), width, INK, &view).unwrap());
        let changed = changed_cells(&a, &b);
        assert!(!changed.is_empty() && changed.len() < b.len(), "only the tiles near the corner change: {changed:?}");
        let area = |c: Cell| cell_area(&view, c);
        assert!(spontaneous(&before, &after, &changed, area, reach).is_empty(), "a change near the moved corner counted as spontaneous");
        // The same tiles changed with no outline change: every one is spontaneous.
        assert_eq!(spontaneous(&before, &before, &changed, area, reach), changed);
        // A far tile re-drawn differently beside the real change.
        let far = *a.keys().find(|c| !changed.contains(c) && c.0 <= a.keys().map(|k| k.0).min().unwrap()).unwrap();
        let mut jittered = b.clone();
        let mut rgba = jittered[&far].rgba().to_vec();
        let lit = rgba.iter().position(|v| *v > 0).unwrap();
        rgba[lit] -= 1;
        jittered.insert(far, Pixels::new(TILE, TILE, rgba).unwrap());
        let changed = changed_cells(&a, &jittered);
        assert_eq!(spontaneous(&before, &after, &changed, area, reach), vec![far], "the far tile's change is not caught");
    }

    /// Fix round 1: a changed diagonal edge excuses only the tiles within reach of the edge itself,
    /// not every tile of its bounding box.
    #[test]
    fn a_tile_inside_a_changed_diagonals_bounds_but_out_of_its_reach_is_spontaneous() {
        let view = view();
        let reach = style().0.reach() + view.qpp;
        // A triangle whose hypotenuse, (0, 0) to (1000, 1000) map units, gains a vertex at its middle.
        let before = land(&[[0, 0], [1000, 0], [1000, 1000]]);
        let after = land(&[[0, 0], [1000, 0], [1000, 1000], [499, 501]]);
        let tile = i64::from(TILE) * view.qpp;
        let cell_at = |x: i64, y: i64| ((x * 1024).div_euclid(tile), (y * 1024).div_euclid(tile));
        let (on, far) = (cell_at(500, 500), cell_at(100, 900));
        let found = spontaneous(&before, &after, &[on, far], |c| cell_area(&view, c), reach);
        assert_eq!(found, vec![far], "the tile far from the diagonal, inside its bounds, was excused (or the one on it was not)");
    }

    /// B.3a.6: the settled line (the commit's set: the water line of the committed outline's
    /// rough edge, drawn tile by tile) equals the painted builder's water line of the committed
    /// document; a set left from an earlier outline does not.
    #[test]
    fn the_settled_water_line_equals_the_dry_derivation_and_a_stale_set_does_not() {
        use fantasymapcraft_brush_model::{BrushRef, Entry, Knot, Mode, Owner, Part, Ribbon};
        use fantasymapcraft_region::{EdgeBudget, EdgeStyle, Lod, apply_ribbon, derive};
        let pack = fantasymapcraft_engine::looks::development_pack().unwrap();
        let recipe = pack.brush("land-rough").unwrap().clone();
        let look = fantasymapcraft_pack::read_look(draw::water_look().as_bytes(), &Default::default()).unwrap();
        let (line, width, ink) = consequence::water_style(&look).unwrap();
        let limits = Limits::default();
        let view = ViewRect { origin: [0, 0], qpp: 1024 / 4, width: 600, height: 300 };
        let id = ObjectId::from_raw(1 << 41).unwrap();
        // A land stroke from (20, 30) to (120, 40) map units, at a draw scale of 1.
        let ribbon = |to: i64| {
            let knot = |x: i64, y: i64, u: i64| Knot {
                x: x * 1024,
                y: y * 1024,
                u: u * 1024,
                dt_ms: 16,
                pressure: 40_000,
                tilt_x: 0,
                tilt_y: 0,
                twist: 0,
                speed: 1 << 18,
            };
            let knots: Vec<Knot> = (0..=to).step_by(5).map(|x| knot(20 + x, 30 + x / 10, x)).collect();
            Ribbon {
                id,
                brush: BrushRef { id: recipe.id.clone(), version: recipe.version },
                seed: fantasymapcraft_base::Seed(7),
                hand_version: fantasymapcraft_stroke::HAND_VERSION,
                mode: Mode::Add,
                draw_scale: 1.0,
                lattice_pitch: recipe.lattice_pitch(1.0).unwrap(),
                device: fantasymapcraft_brush_model::Device::Mouse,
                parts: vec![Part { knots }],
                overrides: Default::default(),
            }
        };
        let budget = fantasymapcraft_brush::BodyBudget::of(&recipe.budget);
        let outline_of = |r: &Ribbon| apply_ribbon(&Outline::empty(), r, &recipe, Mu(draw::MIN_FEATURE_MU), None, &limits, &budget).unwrap().outline;
        let committed = ribbon(100);
        let styles: BTreeMap<Owner, EdgeStyle> =
            [(Owner::Entry(id), EdgeStyle::of(&recipe, committed.seed, committed.draw_scale, &committed.overrides).unwrap())].into_iter().collect();
        let shown_of = |outline: &Outline| {
            let detailed = derive(outline, &styles, Lod { mu_per_px: view.qpp as f64 / 1024.0 }, &limits, &EdgeBudget::default(), None).unwrap();
            let l = Arc::new(water_line(&detailed.region_in(None), &line, &limits, &WaterBudget::default()).unwrap());
            assembled(&set_cells(&l, width, ink, &view).unwrap(), &view)
        };
        let outline = outline_of(&committed);
        let object = Object { kind: PaintedKind::Region, base: None, entries: vec![Entry::ribbon(committed).unwrap()], outline: outline.clone() };
        let fresh = draw::water_picture(&object, &pack, &look, &view).unwrap();
        assert!(fresh.rgba().iter().any(|v| *v > 0), "the dry derivation draws a line");
        let settled = consequence::difference(&shown_of(&outline), fresh.rgba(), FINAL_TOLERANCE);
        assert_eq!(settled.pixels, 0, "the settled line is not the dry derivation's: {settled:?}");
        // The set of the outline before the stroke's last ten map units.
        let stale = consequence::difference(&shown_of(&outline_of(&ribbon(90))), fresh.rgba(), FINAL_TOLERANCE);
        assert!(stale.pixels > 0, "a set of an earlier outline passes: {stale:?}");
    }

    /// R5 CO1b B2: a coast case's treatment (World Parchment's ripples; the shallows' four
    /// translucent bands with the hatching) drawn tile by tile as the layer draws its sets
    /// (`set_tiles`) meets itself at every tile border and equals the painted builder's
    /// consequences of the same land in the case's look; drawn without the set's style (the line
    /// alone) it does not. An island laid in the sea a few map units from a tile border changes
    /// the tile across it by its treatment alone, farther from every changed edge than the water
    /// line's reach (a check at that radius calls it spontaneous) and within the style's change
    /// reach. The land: each case's stack at zoom 4, then with the island.
    #[test]
    fn a_coast_cases_treatment_is_judged_in_its_style_and_within_its_change_reach() {
        use fantasymapcraft_region::{ConsequenceSet, EdgeBudget, Lod, SetBudget, derive};
        use fantasymapcraft_testkit::conformance::{consequence::LayerStyle, corpus, coverage, stack};
        let pack = fantasymapcraft_engine::looks::development_pack().unwrap();
        let recipes = fantasymapcraft_testkit::conformance::recipes(&pack).unwrap();
        let recipe = recipes.iter().find(|r| r.id.as_str() == "land-rough").unwrap();
        let water = fantasymapcraft_pack::read_look(draw::water_look().as_bytes(), &Default::default()).unwrap();
        let limits = Limits::default();
        // At zoom 4 (the case's land a quarter the size, four pixels a map unit): map units
        // 160..224 × 38..102, the coasts' top shore on a tile corner.
        let zoom = 4.0;
        let view = ViewRect { origin: [160 * 1024, 38 * 1024], qpp: 256, width: 256, height: 256 };
        let lod = Lod { mu_per_px: 0.25 };
        let id = ObjectId::from_raw(1 << 41).unwrap();
        for name in ["coast-ripples", "coast-shallows"] {
            let file = format!("{name}.json");
            let bytes = std::fs::read(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(coverage::CASES_DIR).join(&file)).unwrap();
            let case = coverage::read(&file, &bytes, recipe).unwrap();
            let look = draw::with_coast(&water, case.scene.coast).unwrap();
            let style = consequence::layer_style(&look, draw::PAPER_SEED, lod).unwrap();
            assert!(style.coast.is_some(), "{name}: its look has no treatment");
            // The stack, and the stack with an island 5.5 map units right of the border at x =
            // 192 (zoom 1's 768; a dab 10 wide, its edge 1 rough), north of the coast.
            let island = stack::Stroke { path: vec![[810.0, 178.0], [810.0, 182.0]], ms: 120.0, device: stack::Pointer::Pen, erase: false, pressure: 1.0 };
            let mut steps = case.scene.stack.clone();
            steps.push(stack::Step::Append(vec![island]));
            let committed = corpus::Scene { stack: steps, ..case.scene.clone() };
            let built = |scene: &corpus::Scene| stack::build(scene, recipe, zoom, &limits).unwrap().0.unwrap();
            let (before, after) = (built(&case.scene), built(&committed));
            let set = |s: &stack::Stack| {
                let detailed = derive(&s.outline, &s.styles, lod, &limits, &EdgeBudget::default(), None).unwrap();
                let set = ConsequenceSet::derive_styled(id, 0, &detailed, &style.set_style(), &limits, &SetBudget::default()).unwrap();
                (set, detailed.region_in(None))
            };
            let ((set_before, land_before), (set_after, land_after)) = (set(&before), set(&after));
            let tiles = consequence::set_tiles(&set_after, &style, &view).unwrap();
            assert!(tiles.len() == 4, "{name}: the treatment crosses both tile borders: {:?}", tiles.keys());
            // Seam: the tiles side by side against the set drawn whole.
            let whole = consequence::draw_set(&set_after, &style, view.area(), view.width, view.height).unwrap();
            let line = LayerStyle { coast: None, ..style };
            let line_whole = consequence::draw_set(&set_after, &line, view.area(), view.width, view.height).unwrap();
            assert!(consequence::difference(whole.rgba(), line_whole.rgba(), 0).pixels > 0, "{name}: the treatment draws nothing here");
            let d = consequence::seam(&assembled(&tiles, &view), whole.rgba(), view.width, view.height, anchor(&view), SEAM_TOLERANCE);
            assert_eq!(d.pixels, 0, "{name}: the treatment drawn tile by tile steps at a border: {d:?}");
            // Final: the painted builder's consequences of the same land, in the case's look.
            let object = Object { kind: PaintedKind::Region, base: after.base.clone(), entries: after.entries.clone(), outline: after.outline.clone() };
            let fresh = draw::water_picture(&object, &pack, &look, &view).unwrap();
            let settled = consequence::difference(&assembled(&tiles, &view), fresh.rgba(), FINAL_TOLERANCE);
            assert_eq!(settled.pixels, 0, "{name}: the tiles are not the dry derivation's: {settled:?}");
            let alone = consequence::difference(&assembled(&set_tiles(&set_after, &line, &view), &view), fresh.rgba(), FINAL_TOLERANCE);
            assert!(alone.pixels > 0, "{name}: the line drawn alone passes as the treatment: {alone:?}");
            // Spontaneous: the tiles the island changed, at the line's reach and at the style's.
            let changed = changed_cells(&consequence::set_tiles(&set_before, &style, &view).unwrap(), &tiles);
            let area = |c: Cell| cell_area(&view, c);
            let at_line = spontaneous(&land_before, &land_after, &changed, area, style.line.reach() + view.qpp);
            assert!(!at_line.is_empty(), "{name}: every changed tile lies within the water line's reach of a changed edge: {changed:?}");
            let long_edge = [&set_before, &set_after].iter().filter_map(|s| s.coast.as_ref()).map(|c| c.treated.long_edge).fold(0, i64::max);
            let found = spontaneous(&land_before, &land_after, &changed, area, style.change_reach_over(long_edge) + view.qpp);
            assert!(found.is_empty(), "{name}: tiles changed beyond the style's change reach: {found:?}");
        }
    }

    fn set_tiles(set: &fantasymapcraft_region::ConsequenceSet, style: &consequence::LayerStyle, view: &ViewRect) -> BTreeMap<Cell, Pixels> {
        consequence::set_tiles(set, style, view).unwrap()
    }

    fn frame(t_ms: f64, changed: &[Cell], reached: &[Cell]) -> TileFrame {
        TileFrame { t_ms, changed: changed.iter().copied().collect::<BTreeSet<_>>(), reached: reached.iter().copied().collect() }
    }

    /// B.3 item 4: a tile flipping twice within `T_min` with no new input reaching it after the
    /// first change fails, even when input caused the first (fix round 1: a tile re-wetted by the
    /// tip and dry again a frame later, nothing new reaching it, passed); input reaching it between
    /// the changes or at the second, or changes `T_min` apart, pass.
    #[test]
    fn a_tile_flipping_twice_within_t_min_without_input_fails() {
        let (a, b, c) = ((1, 1), (2, 1), (3, 1));
        let quick = T_MIN_MS / 2.0;
        // All three re-wet at 0 by input; a dries a frame later with nothing new reaching it, b
        // dries after input reached it at 10 ms, c is re-wetted by input again at `quick`.
        let flips =
            consequence::temporal(&[frame(0.0, &[a, b, c], &[a, b, c]), frame(10.0, &[], &[b]), frame(16.0, &[a], &[]), frame(quick, &[b, c], &[c])], T_MIN_MS);
        assert_eq!(flips.len(), 1, "{flips:?}");
        assert_eq!(flips[0].cell, a, "the re-wetting's own input excused drying again with nothing new");
        assert!(flips[0].second_ms - flips[0].first_ms < T_MIN_MS);
        let slow = consequence::temporal(&[frame(0.0, &[a], &[a]), frame(T_MIN_MS, &[a], &[])], T_MIN_MS);
        assert!(slow.is_empty(), "{slow:?}");
    }

    /// A land chain vertex at pixel (`x`, `y`) of a view at 1024 quanta a pixel, 4 pixels wide.
    fn land_vertex(x: i64, y: i64) -> fantasymapcraft_brush::ChainVertex {
        fantasymapcraft_brush::ChainVertex {
            pos: GridPoint::new(x * 1024, y * 1024),
            u: 0.0,
            t_ms: 0.0,
            pressure: 0.5,
            speed: 0.0,
            size: 1.0,
            load: 1.0,
            roughness: 0.0,
            radius: 4.0 * 1024.0,
        }
    }

    /// Fix round 2: a land frame whose stable chain and tail did not change brings no new input,
    /// so a tile by the last stable vertex flipping wet and dry is a flip (the last stable vertex
    /// counted again as a tap every frame excused it); a stable chain that grows over the tile
    /// excuses its change. The tile dries only once its hold has passed, and a re-wetting is
    /// never held.
    #[test]
    fn a_land_tile_flipping_by_an_unchanged_chain_is_a_flip() {
        let view = ViewRect { origin: [0, 0], qpp: 1024, width: 1024, height: 512 };
        let v = land_vertex;
        let margin = 8.0 * 1024.0;
        // The last stable vertex lies in cell (1, 0); the tail runs on into cell (2, 0).
        let stable = [v(100, 100), v(300, 100)];
        let tail = [v(300, 100), v(600, 100)];
        let near = (1, 0);
        let mut tiles = consequence::LandTiles::default();
        let wet = |on: bool| if on { [near].into_iter().collect() } else { BTreeSet::new() };
        tiles.record(0.0, wet(true), &stable, &tail, &view, margin);
        tiles.record(T_MIN_MS, wet(false), &stable, &tail, &view, margin);
        tiles.record(T_MIN_MS + 16.0, wet(true), &stable, &tail, &view, margin);
        let flips = consequence::temporal(&tiles.frames, T_MIN_MS);
        assert!(flips.iter().any(|f| f.cell == near), "the unchanged chain excused the tile's flips: {:?}", tiles.frames);
        // The stable chain grows over the tile: its change is excused.
        let grown = [v(100, 100), v(300, 100), v(310, 100)];
        tiles.record(2.0 * T_MIN_MS + 16.0, wet(false), &grown, &tail, &view, margin);
        let last = tiles.frames.last().unwrap();
        assert!(last.changed.contains(&near) && last.reached.contains(&near), "{last:?}");
    }

    /// Land's `T_min` hold (owner stroke #4's pattern): the zone near the pen leaves a tile on the
    /// last moving frame, the pen-up flush brings it back and the seal drops it, all within
    /// `T_min` and with no new input after the first change. The tile is held wet through them
    /// all and dries in a frame of its own after seal, so it does not flip.
    #[test]
    fn a_land_tile_the_zone_leaves_and_the_flush_rewets_is_held_wet_until_t_min() {
        let view = ViewRect { origin: [0, 0], qpp: 1024, width: 1024, height: 512 };
        let v = land_vertex;
        let margin = 8.0 * 1024.0;
        let near = (1, 0);
        let wet = |on: bool| if on { [near].into_iter().collect() } else { BTreeSet::new() };
        let stable = [v(100, 100), v(300, 100)];
        let tail = [v(300, 100), v(600, 100)];
        let mut tiles = consequence::LandTiles::default();
        // New input wets the tile; on the last moving frame (nothing new) the zone leaves it.
        tiles.record(0.0, wet(true), &stable, &tail, &view, margin);
        let last_moving = T_MIN_MS / 4.0;
        tiles.record(last_moving, wet(false), &stable, &tail, &view, margin);
        // Pen-up at the same moment: the flush brings the zone back (no new segment reaches the
        // tile); then seal.
        tiles.record(last_moving, wet(true), &stable, &[], &view, margin);
        let seal = T_MIN_MS / 2.0;
        tiles.record(seal, wet(false), &stable, &[], &view, margin);
        let sealed = tiles.frames.len();
        while let Some(at) = tiles.next_release() {
            tiles.record(at, wet(false), &stable, &[], &view, margin);
        }
        let flips = consequence::temporal(&tiles.frames, T_MIN_MS);
        assert!(flips.is_empty(), "the tile flipped within T_min: {flips:?} {:?}", tiles.frames);
        let changes: Vec<usize> = (0..tiles.frames.len()).filter(|&k| tiles.frames[k].changed.contains(&near)).collect();
        assert_eq!(changes.len(), 2, "the tile is wet once and dries once: {:?}", tiles.frames);
        assert!(changes[1] >= sealed, "the held tile dried at or before seal: {:?}", tiles.frames);
        assert!(tiles.next_release().is_none());
    }

    /// Review round 1 of the land hold: at fractional timestamps where the release minus the change
    /// rounds to just under `T_min`, a tile the hold dries exactly at its release is no flip (the
    /// check compares the same deadline as the hold).
    #[test]
    fn a_tile_dried_exactly_at_its_release_is_not_a_flip() {
        let view = ViewRect { origin: [0, 0], qpp: 1024, width: 1024, height: 512 };
        let margin = 8.0 * 1024.0;
        let near = (1, 0);
        let stable = [land_vertex(100, 100), land_vertex(300, 100)];
        let wet_at = 1015.8382870254806;
        assert!((wet_at + T_MIN_MS) - wet_at < T_MIN_MS, "these timestamps no longer round below T_min");
        let mut tiles = consequence::LandTiles::default();
        tiles.record(wet_at, [near].into_iter().collect(), &stable, &[], &view, margin);
        // Seal: the zone is gone, the tile still held; it dries at its release.
        tiles.record(wet_at + T_MIN_MS / 10.0, BTreeSet::new(), &stable, &[], &view, margin);
        while let Some(at) = tiles.next_release() {
            tiles.record(at, BTreeSet::new(), &stable, &[], &view, margin);
        }
        assert!(tiles.frames.last().unwrap().changed.contains(&near), "the tile did not dry at its release: {:?}", tiles.frames);
        let flips = consequence::temporal(&tiles.frames, T_MIN_MS);
        assert!(flips.is_empty(), "a tile dried at its release is a flip: {flips:?}");
    }

    /// Fix round 2: the flush and the seal of one pen-up are one presentation, so a tile the flush
    /// re-wets and the seal dries again shows no change and starts no hold; presented apart (as
    /// the harness did), the same tile flips at one timestamp.
    #[test]
    fn a_tile_wet_and_dry_again_within_one_pen_up_is_no_change() {
        let a: Cell = (2, 4);
        let ink: BTreeSet<Cell> = [a].into_iter().collect();
        let painting = |p: &mut consequence::Presentations| {
            p.present(0.0, BTreeSet::new(), ink.clone());
            p.present(200.0, ink.clone(), ink.clone());
        };
        // One presentation after both steps: the tile was dry and is dry.
        let mut once = consequence::Presentations::default();
        painting(&mut once);
        once.present(400.0, ink.clone(), ink.clone());
        assert!(once.frames.last().unwrap().changed.is_empty() && !once.held(a, 400.0));
        assert!(consequence::temporal(&once.frames, T_MIN_MS).is_empty());
        // Each step presented: wet at the flush, dry at the seal, at one timestamp.
        let mut apart = consequence::Presentations::default();
        painting(&mut apart);
        apart.present(400.0, BTreeSet::new(), ink.clone());
        apart.present(400.0, ink.clone(), ink.clone());
        assert_eq!(consequence::temporal(&apart.frames, T_MIN_MS).len(), 1);
        // A change presented holds the tile (it may not dry) for `T_min`.
        assert!(apart.held(a, 450.0) && !apart.held(a, 400.0 + T_MIN_MS));
    }

    /// Fix round 1: new input is what a frame adds, not its readiness: a tail recomputed the same
    /// is no input, a tail extended is only its new segments.
    #[test]
    fn a_tail_that_stays_as_it_was_is_not_new_input() {
        let seg = |x: f64| fantasymapcraft_marks::LatticeSeg {
            capsule: fantasymapcraft_brush::TaperedSeg { a: [x, 0.0], b: [x + 1.0, 0.0], r0: 2.0, r1: 2.0 },
            u: [x, x + 1.0],
            load: [1.0, 1.0],
            roughness: [0.0, 0.0],
        };
        let tail = vec![seg(0.0), seg(1.0)];
        assert!(consequence::new_segments(&tail, &tail).is_empty(), "a persisting tail counted as input");
        let longer = vec![seg(0.0), seg(1.0), seg(2.0)];
        assert_eq!(consequence::new_segments(&tail, &longer), vec![seg(2.0)]);
    }
}
