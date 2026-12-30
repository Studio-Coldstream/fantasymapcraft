//! Lattice looks wet: the paged mirror of `brush`'s sample store against the store, the coverage
//! against its CPU reference (`brush`'s crossings and saddle decider), the stable and tail layers
//! under the scratch pages, and a stroke fed frame by frame against one fed at once.

use fantasymapcraft_base::{Limits, Mu, ObjectId, Seed};
use fantasymapcraft_brush::{Evaluator, Spine};
use fantasymapcraft_brush_model::recipe::{
    Body, Budget, Compose, Curve, Deposit, DepositTerm, EdgeTerm, EndTaper, Hand, Input, Kind, Lattice, Length, Level, Map, MouseHand, Nib, Output, RoughStyle,
    Stabiliser,
};
use fantasymapcraft_brush_model::{BrushId, BrushRef, Device, Knot, Mode, Overrides, Part, RECIPE_FORMAT, Recipe, Ribbon};
use fantasymapcraft_gpu::lattice::reference_samples;
use fantasymapcraft_gpu::wet::mean;
use fantasymapcraft_gpu::{Gpu, LatticeLook, LatticeUpdate, WetOverlay, WetView};
use fantasymapcraft_marks::{EMPTY, Frame as SamplerFrame, Look, PAGE_POINTS, PageKey, SampleBudget, SampleGrid, Sampler};

use crate::gpu;

const PAPER: Seed = Seed(11);
pub const BUDGET: SampleBudget = SampleBudget { max_pages: 96, max_scratch_pages: 16, max_points_per_call: u32::MAX, max_index_entries: 1 << 20 };

fn curve(points: &[[f64; 2]]) -> Curve {
    Curve { points: points.to_vec() }
}

fn hand() -> Hand {
    Hand {
        dejitter: Some(0.2),
        stabiliser: Some(Stabiliser::None),
        prediction_ms: Some(8),
        mouse: MouseHand { speed_to_pressure: curve(&[[0.0, 0.2], [1.0, 1.0]]), taper_in: Length::Px(4.0), taper_out: Length::Px(8.0) },
    }
}

/// Solid-rough and Dry as the plan's table has them (§2.2).
pub fn solid_rough() -> Recipe {
    Recipe {
        format: RECIPE_FORMAT,
        id: BrushId::new("p1.solid-rough").unwrap(),
        version: 1,
        name: "Solid rough".into(),
        kind: Kind::Mark,
        hand: hand(),
        dynamics: vec![Map { input: Input::Pressure, output: Output::Size, curve: curve(&[[0.0, 0.35], [1.0, 1.0]]) }],
        body: Body { nib: Nib::Round, size: Length::Px(6.0), min_size_ratio: 0.3, end_taper: EndTaper { length: Length::Px(12.0) } },
        edge: vec![EdgeTerm::Rough { amp: Length::Px(0.8), scale: Length::Px(6.0), octaves: 3, style: RoughStyle::Ragged }],
        lattice: Some(Lattice { cells_across: 6 }),
        deposit: None,
        compose: Compose::Layer,
        budget: Budget { max_vertices_per_mu: 65536, max_cells: 1 << 22, max_instances: 0 },
    }
}

pub fn dry() -> Recipe {
    Recipe {
        id: BrushId::new("p1.dry").unwrap(),
        name: "Dry".into(),
        dynamics: vec![
            Map { input: Input::Pressure, output: Output::Size, curve: curve(&[[0.0, 0.5], [1.0, 1.0]]) },
            Map { input: Input::Pressure, output: Output::Load, curve: curve(&[[0.0, 0.4], [1.0, 1.0]]) },
        ],
        body: Body { nib: Nib::Round, size: Length::Px(14.0), min_size_ratio: 0.4, end_taper: EndTaper { length: Length::Px(20.0) } },
        edge: vec![EdgeTerm::Rough { amp: Length::Px(0.5), scale: Length::Px(4.0), octaves: 2, style: RoughStyle::Smooth }],
        // Finer than the table's 10, so the deposit's tooth survives the band limit (plan §2.2, #51).
        lattice: Some(Lattice { cells_across: 40 }),
        deposit: Some(Deposit {
            terms: vec![
                DepositTerm::Tooth { strength: 0.6, scale: Length::Px(3.0) },
                DepositTerm::RunDry { length: Length::Px(300.0) },
                DepositTerm::Bristles { count: 12, wander: 0.3 },
            ],
            levels: vec![Level { threshold: 0.25, tone: 0.35 }, Level { threshold: 0.55, tone: 0.7 }],
        }),
        ..solid_rough()
    }
}

/// A ribbon of `recipe` without knots at one map unit to the pixel, with its lattice pitch.
pub fn blank(recipe: &Recipe) -> Ribbon {
    Ribbon {
        id: ObjectId::from_raw(1).unwrap(),
        brush: BrushRef { id: BrushId::new("p1.any").unwrap(), version: 1 },
        seed: Seed(7),
        hand_version: 1,
        mode: Mode::Add,
        draw_scale: 1.0,
        lattice_pitch: recipe.lattice_pitch(1.0).unwrap(),
        device: Device::Pen,
        parts: vec![Part { knots: Vec::new() }],
        overrides: Overrides::default(),
    }
}

pub fn sampler(recipe: &Recipe) -> Sampler {
    sampler_with(recipe, BUDGET)
}

pub fn sampler_with(recipe: &Recipe, budget: SampleBudget) -> Sampler {
    let ribbon = blank(recipe);
    let evaluator = Evaluator::new(recipe, 1.0, &ribbon.overrides, Mu(0.0)).unwrap();
    let spine = Spine::new(evaluator.tolerance(), 1 << 16, &Limits::default()).unwrap();
    Sampler::new(evaluator, spine, Look::new(recipe, &ribbon, PAPER).unwrap(), budget)
}

/// Knots through `points` (quanta), with `u` the length along them and pressure from `pressure`.
pub fn knots(points: &[(i64, i64)], pressure: impl Fn(usize) -> u16) -> Vec<Knot> {
    let mut u = 0.0f64;
    let mut prev = None;
    points
        .iter()
        .enumerate()
        .map(|(i, &(x, y))| {
            if let Some((px, py)) = prev {
                u += (((x - px) * (x - px) + (y - py) * (y - py)) as f64).sqrt();
            }
            prev = Some((x, y));
            Knot { x, y, u: u.round() as i64, dt_ms: 8, pressure: pressure(i), tilt_x: 0, tilt_y: 0, twist: 0, speed: 400_000 }
        })
        .collect()
}

/// A wave of `n` knots across about 180 px that turns back on itself, with pressure swinging.
pub fn wave(n: usize) -> Vec<Knot> {
    let points: Vec<(i64, i64)> = (0..n)
        .map(|i| {
            let t = i as f64 / (n - 1) as f64;
            let (s, _) = fantasymapcraft_base::canon::canon_sin_cos(t * 2.5);
            (((20.0 + 170.0 * t) * 1024.0).round() as i64, ((60.0 + 35.0 * s) * 1024.0).round() as i64)
        })
        .collect();
    knots(&points, |i| [20_000, 45_000, 65_000][i % 3])
}

/// A view of the wave at `zoom` pixels to the map unit: 220 × 120 map units.
pub fn wave_view(zoom: f64) -> (WetView, u32, u32) {
    (WetView::new([0.0, 0.0], 1024.0 / zoom).unwrap(), (220.0 * zoom) as u32, (120.0 * zoom) as u32)
}

fn update(gpu: &Gpu, overlay: &mut WetOverlay, look: &LatticeLook, sampler: &mut Sampler, frame: &SamplerFrame) {
    let dirty = sampler.store_mut().drain_dirty();
    overlay.update_lattice(gpu, &LatticeUpdate::of_sampler(look, sampler, frame, &dirty)).unwrap();
}

/// Pixels whose coverage differs, and the largest difference.
fn differ(a: &[u8], b: &[u8]) -> (usize, u8) {
    let d: Vec<u8> = a.iter().zip(b).map(|(x, y)| x.abs_diff(*y)).collect();
    (d.iter().filter(|v| **v > 1).count(), d.into_iter().max().unwrap_or(0))
}

fn reference(look: &LatticeLook, sampler: &Sampler, view: &WetView, w: u32, h: u32) -> Vec<u8> {
    reference_samples(look, sampler.store(), view, w, h).unwrap().into_iter().map(mean).collect()
}

#[test]
fn gpu_lattice_mirror_reads_back_the_store_bit_for_bit() {
    let Some(gpu) = gpu("gpu_lattice_mirror_reads_back_the_store_bit_for_bit") else { return };
    for recipe in [solid_rough(), dry()] {
        let mut s = sampler(&recipe);
        let look = LatticeLook::new(s.look(), BUDGET).unwrap();
        let (view, w, h) = wave_view(1.0);
        let mut overlay = WetOverlay::new(&gpu, ObjectId::from_raw(3).unwrap(), w, h, view).unwrap();
        let all = wave(48);
        let mut checked_scratch = 0;
        for (start, end) in [(0, 10), (10, 25), (25, 40)] {
            // The last few knots of each frame are provisional: they fill the scratch pages.
            let frame = s.push(&all[start..end - 3], &all[end - 3..end], None).unwrap();
            update(&gpu, &mut overlay, &look, &mut s, &frame);
            let mirror = overlay.mirror().unwrap();
            assert_eq!(mirror.stable_pages().collect::<Vec<_>>(), s.store().pages().map(|(k, _)| k).collect::<Vec<_>>());
            for (key, page) in s.store().pages() {
                let got = mirror.read_page(&gpu, key, false).unwrap().unwrap();
                assert!(got.iter().zip(page).all(|(a, b)| a.to_bits() == b.to_bits()), "stable page {key:?} differs from the store");
            }
            for (key, page) in s.store().scratch_pages() {
                let got = mirror.read_page(&gpu, key, true).unwrap().unwrap();
                assert!(got.iter().zip(page).all(|(a, b)| a.to_bits() == b.to_bits()), "scratch page {key:?} differs from the store");
                checked_scratch += 1;
            }
            // Through the page table, as the shader reads it: across page edges, inside and
            // outside the stroke, stable and shown.
            let pitch = i64::from(look.pitch());
            let points: Vec<(i64, i64)> =
                (-2..260).step_by(3).flat_map(|i| (20..110).step_by(7).map(move |j| (i, j))).map(|(i, j)| (i * 1024 / pitch, j * 1024 / pitch)).collect();
            for shown in [false, true] {
                let got = overlay.probe_lattice(&gpu, &points, shown).unwrap();
                for (&(i, j), v) in points.iter().zip(&got) {
                    let want = if shown { s.store().shown(i, j) } else { s.store().get(i, j) };
                    assert_eq!(v.to_bits(), want.to_bits(), "lattice point ({i}, {j}) through the table (shown: {shown})");
                }
            }
        }
        assert!(checked_scratch > 0 && s.store().page_count() > 2, "the stroke spans several pages and has a tail");
    }
}

#[test]
fn gpu_lattice_coverage_equals_the_cpu_reference() {
    let Some(gpu) = gpu("gpu_lattice_coverage_equals_the_cpu_reference") else { return };
    for (name, recipe) in [("solid-rough", solid_rough()), ("dry", dry())] {
        for zoom in [1.0, 4.0] {
            let mut s = sampler(&recipe);
            let look = LatticeLook::new(s.look(), BUDGET).unwrap();
            let (view, w, h) = wave_view(zoom);
            let mut overlay = WetOverlay::new(&gpu, ObjectId::from_raw(3).unwrap(), w, h, view).unwrap();
            let all = wave(48);
            // With a provisional tail, then finished.
            let frame = s.push(&all[..40], &all[40..], None).unwrap();
            update(&gpu, &mut overlay, &look, &mut s, &frame);
            let tail = overlay.read_coverage(&gpu).unwrap();
            let want = reference(&look, &s, &view, w, h);
            let (n, worst) = differ(&tail, &want);
            eprintln!("{name} at {zoom}x with a tail: {n} pixels differ by more than 1, by at most {worst}");
            // f32 against f64 moves a sample across an edge now and then: one sample is 1/8.
            assert!(n * 500 <= tail.len() && worst <= 64, "{name} at {zoom}x: {n} pixels differ, by up to {worst}");
            let frame = s.finish(None).unwrap();
            update(&gpu, &mut overlay, &look, &mut s, &frame);
            let done = overlay.read_coverage(&gpu).unwrap();
            let want = reference(&look, &s, &view, w, h);
            let (n, worst) = differ(&done, &want);
            eprintln!("{name} at {zoom}x finished: {n} pixels differ by more than 1, by at most {worst}");
            assert!(n * 500 <= done.len() && worst <= 64, "{name} at {zoom}x: {n} pixels differ, by up to {worst}");
            assert!(done.contains(&255) || name == "dry", "{name}: no solid ink");
            if name == "dry" {
                // The deposit's levels: partial tones, the deeper level over the lighter one.
                let light = mean([fantasymapcraft_gpu::wet::quantise(0.35); 8]);
                assert!(done.iter().any(|c| (light - 1..=light + 1).contains(c)), "dry: no pixel of the light level alone");
                assert!(done.iter().any(|c| *c > light + 20), "dry: no pixel of the deep level");
            }
            // A view change redraws every page.
            let (other, _, _) = (WetView::new([3.5 * 1024.0, -2.25 * 1024.0], 1024.0 / zoom).unwrap(), 0, 0);
            overlay.set_view(&gpu, other).unwrap();
            let moved = overlay.read_coverage(&gpu).unwrap();
            let (n, worst) = differ(&moved, &reference(&look, &s, &other, w, h));
            assert!(n * 500 <= moved.len() && worst <= 64, "{name} at {zoom}x after a view change: {n} pixels differ, by up to {worst}");
        }
    }
}

#[test]
fn gpu_lattice_stroke_fed_frame_by_frame_equals_one_feed() {
    let Some(gpu) = gpu("gpu_lattice_stroke_fed_frame_by_frame_equals_one_feed") else { return };
    let recipe = solid_rough();
    let (view, w, h) = wave_view(2.0);
    let all = wave(60);
    let draw = |batches: &[usize], budget: u32| {
        let mut s = sampler_with(&recipe, SampleBudget { max_points_per_call: budget, ..BUDGET });
        let look = LatticeLook::new(s.look(), BUDGET).unwrap();
        let mut overlay = WetOverlay::new(&gpu, ObjectId::from_raw(3).unwrap(), w, h, view).unwrap();
        let mut at = 0;
        let mut flat_seen = false;
        for &n in batches {
            let end = (at + n).min(all.len());
            // Two knots of every frame but the last are provisional.
            let tail = (end + 2).min(all.len());
            let frame = s.push(&all[at..end], &all[end..tail], None).unwrap();
            flat_seen |= !frame.flat_body.is_empty();
            update(&gpu, &mut overlay, &look, &mut s, &frame);
            at = end;
        }
        loop {
            let frame = s.finish(None).unwrap();
            update(&gpu, &mut overlay, &look, &mut s, &frame);
            if frame.flat_body.is_empty() {
                break;
            }
        }
        (overlay.read_coverage(&gpu).unwrap(), flat_seen)
    };
    let (once, _) = draw(&[all.len()], u32::MAX);
    let (frames, _) = draw(&[3, 1, 7, 2, 5, 11, 4, 9, 18], u32::MAX);
    assert!(once == frames, "a stroke fed frame by frame draws differently from one fed at once");
    // Over budget, segments show as a flat body for a while; the end is the same.
    let (tight, flat) = draw(&[3, 1, 7, 2, 5, 11, 4, 9, 18], 400);
    assert!(flat, "the tight budget never overflowed");
    assert!(once == tight, "a stroke sampled over budget ends differently");
    assert!(once.contains(&255));
}

fn grid_update<'a>(look: &'a LatticeLook, grid: &'a SampleGrid, scratch: Vec<(PageKey, &'a [f32])>) -> LatticeUpdate<'a, SampleGrid> {
    LatticeUpdate { look, stable: grid, dirty: &[], scratch, flat: vec![], tolerance: Mu(1.0 / 64.0) }
}

#[test]
fn gpu_lattice_saddles_follow_the_decider_and_the_tail_replaces_the_stable_values() {
    let Some(gpu) = gpu("gpu_lattice_saddles_follow_the_decider_and_the_tail_replaces_the_stable_values") else { return };
    let recipe = solid_rough();
    let look_of = |pitch: u32| Look::new(&recipe, &Ribbon { lattice_pitch: pitch, ..blank(&recipe) }, PAPER).unwrap();
    // A pitch of 1024 quanta, drawn at 32 pixels to the cell.
    let look = LatticeLook::new(&look_of(1024), BUDGET).unwrap();
    let view = WetView::new([0.0, 0.0], 32.0).unwrap();
    let (w, h) = (6 * 32, 2 * 32);
    // Two saddle cells side by side: cell (1, 0) joined (its inside diagonal's product beats the
    // outside one's), cell (4, 0) separated (equal products: the strict silhouette separates).
    let mut grid = SampleGrid::new();
    for (i, j, v) in [(1, 0, 1.0), (2, 0, -0.5), (1, 1, -0.5), (2, 1, 1.0), (4, 0, 1.0), (5, 0, -1.0), (4, 1, -1.0), (5, 1, 1.0)] {
        grid.set(i, j, v);
    }
    let mut overlay = WetOverlay::new(&gpu, ObjectId::from_raw(3).unwrap(), w, h, view).unwrap();
    overlay.update_lattice(&gpu, &grid_update(&look, &grid, vec![])).unwrap();
    let got = overlay.read_coverage(&gpu).unwrap();
    let at = |x: u32, y: u32| got[(y * w + x) as usize];
    // The saddle point of each cell, its centre.
    assert_eq!(at(32 + 16, 16), 255, "the joined saddle is not joined");
    assert_eq!(at(4 * 32 + 16, 16), 0, "the separated saddle is joined");
    // Inside near the inside corners in both.
    assert!(at(32 + 3, 3) == 255 && at(4 * 32 + 3, 3) == 255);
    // Against `brush`'s crossings and decider, in f64.
    let key = PageKey { x: 0, y: 0 };
    let want: Vec<u8> = (0..h)
        .flat_map(|y| (0..w).map(move |x| (x, y)))
        .map(|(x, y)| {
            let c = view.centre(x, y);
            let s = fantasymapcraft_gpu::wet::SAMPLES.map(|[ox, oy]| {
                let (lx, ly) = ((c[0] + ox * 32.0) / 1024.0, (c[1] + oy * 32.0) / 1024.0);
                let (i, j) = (lx.floor() as i64, ly.floor() as i64);
                let level = fantasymapcraft_marks::Level { value: 0.0, strict: true };
                let v = |i, j| grid.get(i, j);
                let inside = fantasymapcraft_gpu::lattice::cell_inside(v(i, j), v(i + 1, j), v(i, j + 1), v(i + 1, j + 1), level, lx - i as f64, ly - j as f64);
                if inside { 255 } else { 0 }
            });
            mean(s)
        })
        .collect();
    let (n, worst) = differ(&got, &want);
    assert!(n * 100 <= got.len() && worst <= 32, "{n} pixels differ from the reference, by up to {worst}");

    // A scratch page that lowers every value (the tail can): the shown coverage is the tail's,
    // not the larger of the two layers.
    let empty = vec![EMPTY; PAGE_POINTS];
    overlay.update_lattice(&gpu, &grid_update(&look, &grid, vec![(key, &empty)])).unwrap();
    assert!(overlay.read_coverage(&gpu).unwrap().iter().all(|c| *c == 0), "the stable layer shows through a scratch page");
    // The scratch page gone, the stable values show again.
    overlay.update_lattice(&gpu, &grid_update(&look, &grid, vec![])).unwrap();
    assert!(overlay.read_coverage(&gpu).unwrap() == got, "the stable layer was not restored where the scratch page was");
    // Another kind of stroke needs a clear first.
    assert!(overlay.update(&gpu, &fantasymapcraft_brush::Chain { vertices: vec![], stable_segments: 0 }, Mu(1.0 / 64.0), None).is_err());
    overlay.clear(&gpu).unwrap();
    assert!(overlay.mirror().is_none() && overlay.read_coverage(&gpu).unwrap().iter().all(|c| *c == 0));
}

#[test]
fn gpu_lattice_refused_update_leaves_the_overlay_as_it_was() {
    let Some(gpu) = gpu("gpu_lattice_refused_update_leaves_the_overlay_as_it_was") else { return };
    let look = LatticeLook::new(&look_at_1024(&solid_rough()), BUDGET).unwrap();
    let view = WetView::new([0.0, 0.0], 32.0).unwrap();
    let (w, h) = (4 * 32, 2 * 32);
    let mut grid = SampleGrid::new();
    for (i, j) in [(1, 0), (2, 0), (1, 1), (2, 1)] {
        grid.set(i, j, 1.0);
    }
    let key = PageKey { x: 0, y: 0 };
    let (whole, short) = (vec![1.0f32; PAGE_POINTS], vec![1.0f32; PAGE_POINTS - 1]);
    let pages: Vec<PageKey> = (0..=BUDGET.max_scratch_pages as i32).map(|x| PageKey { x, y: 1 }).collect();
    let refused = [vec![(key, &short[..])], pages.iter().map(|k| (*k, &whole[..])).collect()];
    let tau = Mu(1.0 / 64.0);
    let empty_chain = fantasymapcraft_brush::Chain { vertices: vec![], stable_segments: 0 };

    // A fresh overlay's first update refused: still no lattice stroke, nothing drawn, and the
    // overlay takes a stroke of another kind.
    let fresh = || WetOverlay::new(&gpu, ObjectId::from_raw(3).unwrap(), w, h, view).unwrap();
    for scratch in &refused {
        let mut overlay = fresh();
        let blank = overlay.read_coverage(&gpu).unwrap();
        assert!(overlay.update_lattice(&gpu, &grid_update(&look, &grid, scratch.clone())).is_err());
        assert!(overlay.mirror().is_none() && overlay.ink_alpha().is_none(), "a refused first update made the overlay a lattice stroke");
        assert!(overlay.read_coverage(&gpu).unwrap() == blank, "a refused first update drew");
        assert!(overlay.update(&gpu, &empty_chain, tau, None).is_ok(), "a refused lattice update kept the overlay from a capsule stroke");
        // And the lattice stroke afterwards draws as on an overlay that never saw the refusal.
        let mut clean = fresh();
        clean.update_lattice(&gpu, &grid_update(&look, &grid, vec![])).unwrap();
        overlay.update_lattice(&gpu, &grid_update(&look, &grid, vec![])).unwrap();
        let drawn = clean.read_coverage(&gpu).unwrap();
        assert!(drawn.contains(&255) && overlay.read_coverage(&gpu).unwrap() == drawn);
    }

    // A lattice stroke's update refused: its mirror, layers and flat body as they were. The stroke
    // has a flat body drawn over a lowering scratch page, and each refused update carries another.
    let mut overlay = fresh();
    let lowered = vec![EMPTY; PAGE_POINTS];
    let flat = fantasymapcraft_brush::TaperedSeg { a: [512.0, 1024.0], b: [3584.0, 1024.0], r0: 300.0, r1: 300.0 };
    let with_flat = |scratch, flat| LatticeUpdate { flat: vec![flat], ..grid_update(&look, &grid, scratch) };
    overlay.update_lattice(&gpu, &with_flat(vec![(key, &lowered)], flat)).unwrap();
    assert!(!overlay.tail_segments().is_empty() && overlay.read_coverage(&gpu).unwrap().contains(&255), "the flat body was not drawn");
    let mirror = |o: &WetOverlay| {
        let m = o.mirror().unwrap();
        (m.stable_pages().collect::<Vec<_>>(), m.scratch_pages().collect::<Vec<_>>())
    };
    let (pages_before, coverage, tail) = (mirror(&overlay), overlay.read_coverage(&gpu).unwrap(), overlay.tail_segments().to_vec());
    let shown = overlay.probe_lattice(&gpu, &[(1, 0), (2, 1)], true).unwrap();
    for scratch in &refused {
        let other = fantasymapcraft_brush::TaperedSeg { a: [512.0, 512.0], b: [512.0, 1536.0], ..flat };
        assert!(overlay.update_lattice(&gpu, &with_flat(scratch.clone(), other)).is_err());
        assert!(mirror(&overlay) == pages_before, "a refused update changed the mirror's pages");
        assert!(overlay.probe_lattice(&gpu, &[(1, 0), (2, 1)], true).unwrap() == shown, "a refused update changed the values shown");
        assert!(overlay.read_coverage(&gpu).unwrap() == coverage && overlay.tail_segments() == tail, "a refused update drew or changed the flat body");
    }
}

/// A look of `recipe` at a pitch of 1024 quanta.
fn look_at_1024(recipe: &Recipe) -> Look {
    Look::new(recipe, &Ribbon { lattice_pitch: 1024, ..blank(recipe) }, PAPER).unwrap()
}

/// `src` (straight RGB at `alpha` of 255) over opaque `dst`, in f64.
fn over(rgb: [u8; 3], alpha: f64, dst: [f64; 3]) -> [f64; 3] {
    std::array::from_fn(|i| f64::from(rgb[i]) * alpha + dst[i] * (1.0 - alpha))
}

#[test]
fn gpu_lattice_translucent_ink_takes_each_levels_tone_of_its_opacity() {
    use fantasymapcraft_brush_model::Mode as BrushMode;
    use fantasymapcraft_derive::RunKind;
    use fantasymapcraft_gpu::{Compositor, Frame, TargetRun, TileAtlas, read_back, target_texture};
    let Some(gpu) = gpu("gpu_lattice_translucent_ink_takes_each_levels_tone_of_its_opacity") else { return };
    // Dry's two levels, (0.25 → 0.35) and (0.55 → 0.7); every sample deep inside both.
    let alpha = 128u8;
    let look = LatticeLook::new(&look_at_1024(&dry()), BUDGET).unwrap().with_ink_alpha(alpha);
    let mut grid = SampleGrid::new();
    for i in -2..12 {
        for j in -2..12 {
            grid.set(i, j, 1.0);
        }
    }
    let view = WetView::new([0.0, 0.0], 128.0).unwrap();
    let (w, h) = (64, 64);
    let target = ObjectId::from_raw(3).unwrap();
    let mut overlay = WetOverlay::new(&gpu, target, w, h, view).unwrap();
    overlay.update_lattice(&gpu, &grid_update(&look, &grid, vec![])).unwrap();
    let rgb = [0x20, 0x40, 0xa0];
    let colour = crate::premul(rgb, alpha);
    let paper = [0xff; 4];
    let atlas = TileAtlas::new(&gpu, 1).unwrap();
    let draw = |colour: [u8; 4]| {
        let frame = Frame::new(w, h, Some(paper), None, vec![TargetRun::new(RunKind::Target(target), BrushMode::Add, colour, false).unwrap().into()]).unwrap();
        let canvas = target_texture(&gpu, w, h, wgpu::TextureFormat::Rgba8Unorm).unwrap();
        Compositor::new(&gpu, wgpu::TextureFormat::Rgba8Unorm)
            .unwrap()
            .draw(&gpu, &atlas, &[&overlay], &frame, &canvas)
            .map(|()| read_back(&gpu, canvas.texture()).unwrap())
    };
    let got = draw(colour).unwrap();
    // Dry draws each level's path in the ink colour at its tone of the ink's opacity (`derive`'s
    // painted builder, coordinator call C10): 1 − Π(1 − alpha × tone) over the paper, not
    // alpha × (1 − Π(1 − tone)).
    let level = |tone: f64| (f64::from(alpha) * tone).round() / 255.0;
    let want = over(rgb, level(0.7), over(rgb, level(0.35), [255.0; 3]));
    let px = crate::at(&got, 32, 32);
    assert!((0..3).all(|i| (f64::from(px[i]) - want[i]).abs() <= 2.0), "translucent ink over both levels: {px:?}, dry gives {want:?}");
    // The run's colour must carry the look's ink alpha.
    assert!(draw(crate::premul(rgb, 200)).is_err(), "a colour of another alpha than the look's ink was drawn");
}

#[test]
fn gpu_lattice_flat_body_follows_the_dry_area_rule() {
    let Some(gpu) = gpu("gpu_lattice_flat_body_follows_the_dry_area_rule") else { return };
    let look = LatticeLook::new(&look_at_1024(&solid_rough()), BUDGET).unwrap();
    let grid = SampleGrid::new();
    let tolerance = Mu(1.0 / 64.0);
    let tau = tolerance.0 * 1024.0;
    // A segment thinner than the flattening tolerance: its discs flatten to nothing on the grid,
    // so the dry body has no area there; and one that has.
    let thin = fantasymapcraft_brush::TaperedSeg { a: [0.0, 40.0], b: [64.0, 40.0], r0: 0.4, r1: 0.4 };
    let wide = fantasymapcraft_brush::TaperedSeg { r0: 30.0, r1: 30.0, ..thin };
    assert!(!fantasymapcraft_gpu::wet::has_area([0, 40], 0.4, [64, 40], 0.4, tau) && fantasymapcraft_gpu::wet::has_area([0, 40], 30.0, [64, 40], 30.0, tau));
    // 10 pixels to the quantum: the thin segment would cover samples.
    let view = WetView::new([-4.0, 36.0], 0.1).unwrap();
    let mut overlay = WetOverlay::new(&gpu, ObjectId::from_raw(3).unwrap(), 200, 160, view).unwrap();
    let update = |flat: Vec<fantasymapcraft_brush::TaperedSeg>| LatticeUpdate { look: &look, stable: &grid, dirty: &[], scratch: vec![], flat, tolerance };
    overlay.update_lattice(&gpu, &update(vec![thin])).unwrap();
    assert!(overlay.read_coverage(&gpu).unwrap().iter().all(|c| *c == 0), "a flat segment without dry area was drawn wet");
    overlay.update_lattice(&gpu, &update(vec![thin, wide])).unwrap();
    assert!(overlay.read_coverage(&gpu).unwrap().contains(&255), "a flat segment with dry area was not drawn");
}

#[test]
fn gpu_lattice_translucent_flat_body_keeps_the_inks_opacity() {
    use fantasymapcraft_brush_model::Mode as BrushMode;
    use fantasymapcraft_derive::RunKind;
    use fantasymapcraft_gpu::{Compositor, Frame, TargetRun, TileAtlas, read_back, target_texture};
    let Some(gpu) = gpu("gpu_lattice_translucent_flat_body_keeps_the_inks_opacity") else { return };
    let alpha = 128u8;
    let look = LatticeLook::new(&look_at_1024(&solid_rough()), BUDGET).unwrap().with_ink_alpha(alpha);
    let grid = SampleGrid::new();
    // Only a flat body (the sampler's overflow): a wide segment across the view.
    let wide = fantasymapcraft_brush::TaperedSeg { a: [-4096.0, 4096.0], b: [12288.0, 4096.0], r0: 2048.0, r1: 2048.0 };
    let update = LatticeUpdate { look: &look, stable: &grid, dirty: &[], scratch: vec![], flat: vec![wide], tolerance: Mu(1.0 / 64.0) };
    let (w, h) = (64, 64);
    let target = ObjectId::from_raw(3).unwrap();
    let mut overlay = WetOverlay::new(&gpu, target, w, h, WetView::new([0.0, 0.0], 128.0).unwrap()).unwrap();
    overlay.update_lattice(&gpu, &update).unwrap();
    let rgb = [0x20, 0x40, 0xa0];
    let atlas = TileAtlas::new(&gpu, 1).unwrap();
    let draw = |overlay: &WetOverlay| {
        let run = TargetRun::new(RunKind::Target(target), BrushMode::Add, crate::premul(rgb, alpha), false).unwrap();
        let frame = Frame::new(w, h, Some([0xff; 4]), None, vec![run.into()]).unwrap();
        let canvas = target_texture(&gpu, w, h, wgpu::TextureFormat::Rgba8Unorm).unwrap();
        Compositor::new(&gpu, wgpu::TextureFormat::Rgba8Unorm).unwrap().draw(&gpu, &atlas, &[overlay], &frame, &canvas).unwrap();
        read_back(&gpu, canvas.texture()).unwrap()
    };
    // The flat body is the ink at its own opacity over the paper, as dry would draw the body.
    let want = over(rgb, f64::from(alpha) / 255.0, [255.0; 3]);
    let check = |what: &str, overlay: &WetOverlay| {
        let px = crate::at(&draw(overlay), 32, 32);
        assert!((0..3).all(|i| (f64::from(px[i]) - want[i]).abs() <= 2.0), "{what}: half-opaque ink's flat body drawn as {px:?}, want {want:?}");
    };
    check("first draw", &overlay);
    overlay.set_view(&gpu, WetView::new([64.0, -32.0], 128.0).unwrap()).unwrap();
    check("after a view change", &overlay);
}
