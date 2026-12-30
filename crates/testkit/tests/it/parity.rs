//! The wet stroke against the dry one (what spike S4 was): strokes drawn wet through `gpu` on the
//! software adapter and dry through `brush::ribbon_body` and `render`, at the drawing zoom and at
//! 4×, scored by CIEDE2000 and the Hausdorff distance of the half-coverage silhouettes.
//!
//! Three comparisons separate the causes: the wet pass against the exact area coverage of the same
//! capsules (its antialiasing alone), the dry polygon drawn by `render` against that exact area
//! (polygonisation and `render`'s own filter), and wet against dry (the contract). C5's limits
//! (coordinator call amending B.3: every pixel ΔE2000 ≤ 10, regions above 3.0 ≤ 4 px², the mean ≤
//! 0.5 per tile and border, boundary displacement ≤ 0.5 px) are asserted where they hold; where
//! they do not, the measured level is asserted as a regression bound and said so below. At 4× the
//! dry polygon is coarser by design (τ is fixed when the stroke starts); only the wet pass's own
//! error is asserted there.
//! Like the `gpu` crate's, this test is named `gpu_…`: it needs an adapter (see `crates/gpu`'s
//! tests for `FMC_GPU_ADAPTER` and `FMC_GPU_TESTS_MAY_SKIP`).

use std::io::Write as _;
use std::sync::Arc;

use fantasymapcraft_base::{Limits, Mu, ObjectId, Seed};
use fantasymapcraft_brush::{BodyBudget, Evaluator, Spine, TaperedSeg, capsule_depth, ribbon_body};
use fantasymapcraft_brush_model::recipe::{Body, Budget, Compose, Curve, EndTaper, Hand, Input, Kind, Length, Map, MouseHand, Nib, Output, Stabiliser};
use fantasymapcraft_brush_model::{BrushId, BrushRef, Device, Knot, Mode, Overrides, Part, RECIPE_FORMAT, Recipe, Ribbon};
use fantasymapcraft_derive::{Backend, CancelToken, DisplayList, Item, Lod, NoProgress, Output as Rendered, Paint, PathStyle, Pixels, RunKind, Target, ViewId};
use fantasymapcraft_geom::{GridPoint, GridRect, MultiPolygon, Polygon, Ring, Winding};
use fantasymapcraft_gpu::{AdapterChoice, Compositor, Frame, Gpu, GpuError, TargetRun, TileAtlas, WetOverlay, WetView, read_back, target_texture};
use fantasymapcraft_pack::Colour;
use fantasymapcraft_render::CpuBackend;
use fantasymapcraft_testkit::parity::{delta_e_map, hausdorff, regions_above, tile_means};

/// Map units per screen pixel when the strokes are drawn: 64 quanta a pixel.
const DRAW_SCALE: f64 = 1.0 / 16.0;
/// Quanta per pixel at the drawing zoom.
const QPP: i64 = 64;
const PAPER: [u8; 4] = [0xf0, 0xe6, 0xd2, 0xff];
const INK: [u8; 4] = [0x2a, 0x2a, 0x40, 0xff];

/// The test process's one device, opened by the first `gpu_…` test that asks and shared by all,
/// as `gpu`'s own tests do (#56): devices opened concurrently on libtest's threads crash the process
/// on D3D12 (an access violation, #53).
fn shared() -> &'static Result<Gpu, GpuError> {
    static GPU: std::sync::OnceLock<Result<Gpu, GpuError>> = std::sync::OnceLock::new();
    GPU.get_or_init(|| {
        let choice = if std::env::var("FMC_GPU_ADAPTER").as_deref() == Ok("any") { AdapterChoice::Any } else { AdapterChoice::Software };
        Gpu::headless(choice)
    })
}

/// The device, or `None` when there is no adapter and `FMC_GPU_TESTS_MAY_SKIP=1` (reported).
pub(crate) fn gpu(test: &str) -> Option<Gpu> {
    match shared() {
        Ok(gpu) => {
            eprintln!("{test}: adapter {} ({})", gpu.caps().device_name(), gpu.caps().backend());
            Some(gpu.clone())
        }
        Err(e @ GpuError::NoAdapter { .. }) if std::env::var("FMC_GPU_TESTS_MAY_SKIP").as_deref() == Ok("1") => {
            let _ = writeln!(std::io::stderr(), "SKIPPED {test}: no GPU adapter ({e})");
            None
        }
        Err(e) => panic!("{test}: no usable GPU adapter ({e}); install Mesa's lavapipe, or set FMC_GPU_TESTS_MAY_SKIP=1 (never in the merge gate)"),
    }
}

fn curve(points: &[[f64; 2]]) -> Curve {
    Curve { points: points.to_vec() }
}

/// A plain round brush of 14 px with pressure to size and a 24 px end taper: no edge, lattice
/// or deposit (lattice looks and regions have tests of their own below).
fn recipe() -> Recipe {
    Recipe {
        format: RECIPE_FORMAT,
        id: BrushId::new("parity.round").unwrap(),
        version: 1,
        name: "Round".into(),
        kind: Kind::Mark,
        hand: Hand {
            dejitter: Some(0.2),
            stabiliser: Some(Stabiliser::None),
            prediction_ms: Some(8),
            mouse: MouseHand { speed_to_pressure: curve(&[[0.0, 0.2], [1.0, 1.0]]), taper_in: Length::Px(4.0), taper_out: Length::Px(8.0) },
        },
        dynamics: vec![Map { input: Input::Pressure, output: Output::Size, curve: curve(&[[0.0, 0.3], [1.0, 1.0]]) }],
        body: Body { nib: Nib::Round, size: Length::Px(14.0), min_size_ratio: 0.2, end_taper: EndTaper { length: Length::Px(24.0) } },
        edge: vec![],
        lattice: None,
        deposit: None,
        compose: Compose::Layer,
        budget: Budget { max_vertices_per_mu: 65536, max_cells: 1 << 22, max_instances: 0 },
    }
}

/// Knots through `points` (in pixels at the drawing zoom, then offset by `at` quanta) with a
/// pressure per knot.
fn knots(points: &[(f64, f64)], at: (i64, i64), pressure: impl Fn(usize) -> u16) -> Vec<Knot> {
    let mut u = 0.0_f64;
    let mut prev: Option<(i64, i64)> = None;
    points
        .iter()
        .enumerate()
        .map(|(i, &(x, y))| {
            let (x, y) = ((x * QPP as f64).round() as i64 + at.0, (y * QPP as f64).round() as i64 + at.1);
            if let Some((px, py)) = prev {
                u += ((x - px) as f64).hypot((y - py) as f64);
            }
            prev = Some((x, y));
            Knot { x, y, u: u.round() as i64, dt_ms: 8, pressure: pressure(i), tilt_x: 0, tilt_y: 0, twist: 0, speed: 400_000 }
        })
        .collect()
}

fn ribbon(knots: Vec<Knot>) -> Ribbon {
    Ribbon {
        id: ObjectId::from_raw(1).unwrap(),
        brush: BrushRef { id: BrushId::new("parity.round").unwrap(), version: 1 },
        seed: Seed(7),
        hand_version: 1,
        mode: Mode::Add,
        draw_scale: DRAW_SCALE,
        lattice_pitch: 0,
        device: Device::Pen,
        parts: vec![Part { knots }],
        overrides: Overrides::default(),
    }
}

/// The strokes: straight, a tight turn, self-crossing, a pressure ramp, a tap, and the straight
/// one far from the origin (near the edge of the largest map).
fn strokes() -> Vec<(&'static str, Ribbon)> {
    let far = (900_000_000, -900_000_000);
    let line: Vec<(f64, f64)> = (0..12).map(|i| (f64::from(i) * 14.0, 0.0)).collect();
    let hairpin: Vec<(f64, f64)> =
        [(0.0, 0.0), (40.0, 0.0), (80.0, 2.0), (100.0, 10.0), (104.0, 20.0), (96.0, 28.0), (70.0, 30.0), (30.0, 31.0), (0.0, 32.0)].to_vec();
    let looped: Vec<(f64, f64)> = (0..40)
        .map(|i| {
            let t = f64::from(i) / 39.0 * 1.6 * std::f64::consts::TAU;
            (60.0 * t.cos() + 18.0 * t, 45.0 * t.sin())
        })
        .collect();
    let full = |_| 60_000;
    vec![
        ("straight", ribbon(knots(&line, (0, 0), full))),
        ("tight turn", ribbon(knots(&hairpin, (0, 0), full))),
        ("self-crossing", ribbon(knots(&looped, (0, 0), |i| if i % 3 == 0 { 30_000 } else { 60_000 }))),
        ("pressure ramp", ribbon(knots(&line, (0, 0), |i| (4_000 + i * 5_000) as u16))),
        ("tap", ribbon(knots(&[(0.0, 0.0)], (0, 0), full))),
        ("far from the origin", ribbon(knots(&line, far, full))),
    ]
}

fn fill(geom: Arc<MultiPolygon>, c: [u8; 4]) -> Item {
    Item::Path { geom, style: PathStyle::Fill, paint: Paint::Solid(Colour(c)) }
}

fn render(items: Vec<Item>, area: GridRect, w: u32, h: u32) -> Pixels {
    let dl = DisplayList::new(items, Default::default(), ViewId(1), Lod::FULL).unwrap();
    match CpuBackend.render(&dl, Target::raster(area, w, h).unwrap(), &CancelToken::new(), &NoProgress).unwrap() {
        Rendered::Pixels(p) => p,
        other => panic!("not pixels: {other:?}"),
    }
}

fn rect(area: GridRect) -> Arc<MultiPolygon> {
    let (a, b) = (area.min(), area.max());
    let ring = Ring::new([(a.x, a.y), (b.x, a.y), (b.x, b.y), (a.x, b.y)].map(|(x, y)| GridPoint::new(x, y)), &Limits::default()).unwrap();
    Arc::new(MultiPolygon::new([Polygon::new(ring.with_winding(Winding::CounterClockwise), [])]))
}

/// The share of each pixel's area inside the union of `segments`, integrated adaptively: a square
/// is wholly inside when the pass depth at its centre exceeds its half-diagonal (a disc of that
/// radius lies in one capsule), wholly outside when minus the depth does (outside, −D is the
/// distance to the body, B.2), and otherwise split in four, down to 1/64 px; an undecided leaf
/// counts half its area. Returns the coverages and the largest error bound of any pixel (half its
/// undecided area).
fn area_coverage(segments: &[TaperedSeg], view: &WetView, w: u32, h: u32) -> (Vec<f64>, f64) {
    const LEVELS: u32 = 6;
    let s = view.quanta_per_px();
    let [ox, oy] = view.origin();
    let near: Vec<Vec<usize>> = {
        let mut near = vec![Vec::new(); (w * h) as usize];
        for (k, seg) in segments.iter().enumerate() {
            let r = seg.r0.max(seg.r1) + 2.0 * s;
            let px = |v: f64, o: f64, max: u32| ((v - o) / s).clamp(0.0, f64::from(max));
            let (x0, x1) = (px(seg.a[0].min(seg.b[0]) - r, ox, w) as u32, px(seg.a[0].max(seg.b[0]) + r, ox, w).ceil() as u32);
            let (y0, y1) = (px(seg.a[1].min(seg.b[1]) - r, oy, h) as u32, px(seg.a[1].max(seg.b[1]) + r, oy, h).ceil() as u32);
            for y in y0..y1 {
                for x in x0..x1 {
                    near[(y * w + x) as usize].push(k);
                }
            }
        }
        near
    };
    let mut worst_bound = 0.0_f64;
    let cov = (0..w * h)
        .map(|i| {
            let (x, y) = (i % w, i / w);
            let segs = &near[i as usize];
            let depth = |p: [f64; 2]| segs.iter().map(|&k| capsule_depth(&segments[k], p).0).fold(f64::NEG_INFINITY, f64::max) / s;
            // (covered area, undecided area) of the square of half-side `half` px centred at `c`.
            fn square(depth: &dyn Fn([f64; 2]) -> f64, c: [f64; 2], half: f64, s: f64, level: u32) -> (f64, f64) {
                let d = depth(c);
                let reach = half * std::f64::consts::SQRT_2;
                let area = 4.0 * half * half;
                if d > reach {
                    (area, 0.0)
                } else if -d > reach {
                    (0.0, 0.0)
                } else if level == 0 {
                    (area / 2.0, area / 2.0)
                } else {
                    let q = half / 2.0;
                    [[-q, -q], [q, -q], [-q, q], [q, q]].iter().fold((0.0, 0.0), |(a, u), [dx, dy]| {
                        let (ca, cu) = square(depth, [c[0] + dx * s, c[1] + dy * s], q, s, level - 1);
                        (a + ca, u + cu)
                    })
                }
            }
            let (area, undecided) = square(&depth, view.centre(x, y), 0.5, s, LEVELS);
            worst_bound = worst_bound.max(undecided);
            area
        })
        .collect();
    (cov, worst_bound)
}

/// Opaque `INK` over `PAPER` at `coverage`, rounded to 8 bits.
fn picture(coverage: &[f64]) -> Vec<u8> {
    coverage.iter().flat_map(|c| (0..4).map(move |i| (f64::from(INK[i]) * c + f64::from(PAPER[i]) * (1.0 - c)).round() as u8)).collect()
}

/// C5's measures of `actual` against `expected` (pictures) and their silhouettes (coverages).
#[derive(Debug)]
struct Measured {
    worst: f64,
    tile_mean: f64,
    region: usize,
    hausdorff: f64,
}

fn measure(w: u32, h: u32, expected: (&[u8], &[u8]), actual: (&[u8], &[u8])) -> Measured {
    let map = delta_e_map(w, h, expected.0, actual.0).unwrap();
    Measured {
        worst: map.iter().copied().fold(0.0, f64::max),
        tile_mean: tile_means(w, h, &map, 256).into_iter().fold(0.0, f64::max),
        region: regions_above(w, h, &map, 3.0).first().copied().unwrap_or(0),
        hausdorff: hausdorff(w, h, expected.1, actual.1),
    }
}

impl std::fmt::Display for Measured {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "ΔE worst {:.2}, tile mean {:.3}, largest region > 3: {} px, Hausdorff {:.3} px", self.worst, self.tile_mean, self.region, self.hausdorff)
    }
}

#[test]
fn gpu_parity_wet_stroke_matches_the_dry_body() {
    let Some(gpu) = gpu("gpu_parity_wet_stroke_matches_the_dry_body") else { return };
    let limits = Limits::default();
    let recipe = recipe();
    let budget = BodyBudget::of(&recipe.budget);
    let atlas = TileAtlas::new(&gpu, 1).unwrap();
    let format = wgpu::TextureFormat::Rgba8Unorm;
    let mut compositor = Compositor::new(&gpu, format).unwrap();
    let target = ObjectId::from_raw(9).unwrap();
    for (name, ribbon) in strokes() {
        let evaluator = Evaluator::new(&recipe, ribbon.draw_scale, &ribbon.overrides, Mu(0.0)).unwrap();
        let spine = Spine::of_ribbon(&ribbon, evaluator.tolerance(), budget.max_chain_vertices, &limits).unwrap();
        let chain = evaluator.chain(&spine, None).unwrap();
        let body = Arc::new(ribbon_body(&ribbon, &recipe, Mu(0.0), None, &limits, &budget).unwrap());
        let bounds = body.bounds().unwrap();
        for zoom in [1, 4] {
            let qpp = QPP / zoom;
            // The body's bounds with a margin of 4 px, on whole pixels.
            let margin = 4 * qpp;
            let x0 = (bounds.min().x - margin).div_euclid(qpp) * qpp;
            let y0 = (bounds.min().y - margin).div_euclid(qpp) * qpp;
            let w = ((bounds.max().x + margin - x0) / qpp + 1) as u32;
            let h = ((bounds.max().y + margin - y0) / qpp + 1) as u32;
            let area = GridRect::new(GridPoint::new(x0, y0), GridPoint::new(x0 + i64::from(w) * qpp, y0 + i64::from(h) * qpp));

            // Wet: the chain into an overlay, composited as a target run over the paper.
            let view = WetView::new([x0 as f64, y0 as f64], qpp as f64).unwrap();
            let mut overlay = WetOverlay::new(&gpu, target, w, h, view).unwrap();
            overlay.update(&gpu, &chain, evaluator.tolerance(), None).unwrap();
            let wet_coverage = overlay.read_coverage(&gpu).unwrap();
            let run = TargetRun::new(RunKind::Target(target), Mode::Add, INK, false).unwrap();
            let frame = Frame::new(w, h, Some(PAPER), None, vec![run.into()]).unwrap();
            let canvas = target_texture(&gpu, w, h, format).unwrap();
            compositor.draw(&gpu, &atlas, &[&overlay], &frame, &canvas).unwrap();
            let wet = read_back(&gpu, canvas.texture()).unwrap();

            // Dry: the body drawn by `render` over the paper, and alone for its coverage.
            let dry = render(vec![fill(rect(area), PAPER), fill(body.clone(), INK)], area, w, h);
            let dry_alone = render(vec![fill(body.clone(), [0xff; 4])], area, w, h);
            let dry_coverage: Vec<u8> = dry_alone.rgba().chunks(4).map(|p| p[3]).collect();

            // Exact: the chain's own capsules (not the wet pass's, so a segment it dropped shows as
            // wet error), under an area filter integrated to a stated bound.
            let mut segments: Vec<TaperedSeg> = chain.segments().map(|g| g.capsule).collect();
            if let [only] = chain.vertices[..] {
                let at = [only.pos.x as f64, only.pos.y as f64];
                segments.push(TaperedSeg { a: at, b: at, r0: only.radius, r1: only.radius });
            }
            let (exact_cov, bound) = area_coverage(&segments, &view, w, h);
            assert!(bound <= 0.02, "{name} at {zoom}x: the exact area is only known to {bound}");
            let exact = picture(&exact_cov);
            let exact_cov: Vec<u8> = exact_cov.iter().map(|c| (c * 255.0).round() as u8).collect();

            let aa = measure(w, h, (&exact, &exact_cov), (wet.rgba(), &wet_coverage));
            let polygon = measure(w, h, (&exact, &exact_cov), (dry.rgba(), &dry_coverage));
            let total = measure(w, h, (dry.rgba(), &dry_coverage), (wet.rgba(), &wet_coverage));
            eprintln!(
                "parity {name} at {zoom}x ({w} x {h} px)\n  wet AA vs exact area:      {aa}\n  dry polygon vs exact area: {polygon}\n  wet vs dry (C5):           {total}"
            );
            assert!(wet_coverage.contains(&255), "{name}: the wet stroke is empty");
            // The wet pass's own error (eight hard samples, exact for unions and hairlines, against
            // the exact area of the chain's capsules): C5's tile mean and boundary displacement hold
            // at both zooms. C5's worst pixel (ΔE ≤ 10) and regions above 3.0 (≤ 4 px²) do NOT: eight
            // point samples step coverage by 1/8 along every outline. Regression bounds at the
            // measured level (llvmpipe, RADV; worst 17.3, region 129 px), citing C5 and H1.
            // Margins over the measured maxima (llvmpipe and RADV): about 7 % on ΔE and regions, 0.03 on
            // the tile mean (0.40 for the 4x tap, a 20 px picture), 0.04 on
            // the Hausdorff distance.
            assert!(aa.tile_mean <= 0.43 && aa.hausdorff <= 0.45, "{name} at {zoom}x: wet AA against the exact area: {aa}");
            assert!(aa.worst <= 18.5 && aa.region <= 140, "{name} at {zoom}x: wet AA against the exact area: {aa}");
            if zoom == 1 {
                // Wet against dry at the drawing zoom (C5, the coordinator call amending B.3): the
                // tile mean and the boundary displacement hold.
                assert!(total.tile_mean <= 0.36, "{name}: wet against dry: {total}");
                assert!(total.hausdorff <= 0.45, "{name}: the silhouettes are {} px apart, more than C5's 0.5 px", total.hausdorff);
                // C5's worst pixel and regions do NOT hold: the dry polygon lies up to τ = 0.25 px
                // inside the capsules (B.6; ΔE ≈ 20 against the exact area on its own) and the wet
                // samples add their 1/8 steps. An H1 data point for P1-G4 / P1-C1; regression bounds
                // at the measured level (worst 27.4, region 42 px).
                assert!(total.worst <= 29.0 && total.region <= 45, "{name}: wet against dry: {total}");
            }
        }
    }
}

/// Solid-rough and Dry (plan §2.2), Dry at 40 cells across so its deposit survives the band limit.
fn lattice_recipes() -> Vec<(&'static str, Recipe)> {
    use fantasymapcraft_brush_model::recipe::{Deposit, DepositTerm, EdgeTerm, Lattice, Level, RoughStyle};
    let solid = Recipe {
        id: BrushId::new("parity.solid-rough").unwrap(),
        dynamics: vec![Map { input: Input::Pressure, output: Output::Size, curve: curve(&[[0.0, 0.35], [1.0, 1.0]]) }],
        body: Body { nib: Nib::Round, size: Length::Px(6.0), min_size_ratio: 0.3, end_taper: EndTaper { length: Length::Px(12.0) } },
        edge: vec![EdgeTerm::Rough { amp: Length::Px(0.8), scale: Length::Px(6.0), octaves: 3, style: RoughStyle::Ragged }],
        lattice: Some(Lattice { cells_across: 6 }),
        ..recipe()
    };
    let dry = Recipe {
        id: BrushId::new("parity.dry").unwrap(),
        dynamics: vec![
            Map { input: Input::Pressure, output: Output::Size, curve: curve(&[[0.0, 0.5], [1.0, 1.0]]) },
            Map { input: Input::Pressure, output: Output::Load, curve: curve(&[[0.0, 0.4], [1.0, 1.0]]) },
        ],
        body: Body { nib: Nib::Round, size: Length::Px(14.0), min_size_ratio: 0.4, end_taper: EndTaper { length: Length::Px(20.0) } },
        edge: vec![EdgeTerm::Rough { amp: Length::Px(0.5), scale: Length::Px(4.0), octaves: 2, style: RoughStyle::Smooth }],
        lattice: Some(Lattice { cells_across: 40 }),
        deposit: Some(Deposit {
            terms: vec![
                DepositTerm::Tooth { strength: 0.6, scale: Length::Px(3.0) },
                DepositTerm::RunDry { length: Length::Px(300.0) },
                DepositTerm::Bristles { count: 12, wander: 0.3 },
            ],
            levels: vec![Level { threshold: 0.25, tone: 0.35 }, Level { threshold: 0.55, tone: 0.7 }],
        }),
        ..recipe()
    };
    vec![("solid-rough", solid), ("dry", dry)]
}

/// `c` at straight alpha `tone`.
fn toned(c: [u8; 4], tone: f64) -> [u8; 4] {
    // As `derive`'s painted builder: the level at its tone of the ink's opacity.
    [c[0], c[1], c[2], (f64::from(c[3]) * tone).round() as u8]
}

/// Straight `c` premultiplied, rounded.
fn premultiplied(c: [u8; 4]) -> [u8; 4] {
    let a = f64::from(c[3]) / 255.0;
    [(f64::from(c[0]) * a).round() as u8, (f64::from(c[1]) * a).round() as u8, (f64::from(c[2]) * a).round() as u8, c[3]]
}

/// Lattice looks wet against dry (H1 for the two mark brushes): the stroke sampled once by
/// `brush`'s sampler, drawn wet from the mirrored store by `gpu` and dry from `brush::ink_shapes_in`
/// (contours of the same samples, fitted within a quarter cell) by `render`, each level at its tone.
#[test]
fn gpu_parity_lattice_looks_wet_match_dry() {
    use fantasymapcraft_gpu::{LatticeLook, LatticeUpdate};
    use fantasymapcraft_marks::{DryBudget, Look, SampleBudget, Sampler, TileKey as BrushTile, TileRange, ink_shapes_in};
    let Some(gpu) = gpu("gpu_parity_lattice_looks_wet_match_dry") else { return };
    let limits = Limits::default();
    let atlas = TileAtlas::new(&gpu, 1).unwrap();
    let format = wgpu::TextureFormat::Rgba8Unorm;
    let mut compositor = Compositor::new(&gpu, format).unwrap();
    let target = ObjectId::from_raw(9).unwrap();
    let budget = SampleBudget { max_pages: 128, max_scratch_pages: 16, max_points_per_call: u32::MAX, max_index_entries: 1 << 20 };
    for (brush, recipe) in lattice_recipes() {
        for (name, ribbon) in strokes().into_iter().filter(|(n, _)| ["tight turn", "self-crossing", "pressure ramp"].contains(n)) {
            let ribbon = Ribbon { lattice_pitch: recipe.lattice_pitch(DRAW_SCALE).unwrap(), ..ribbon };
            let evaluator = Evaluator::new(&recipe, DRAW_SCALE, &ribbon.overrides, Mu(0.0)).unwrap();
            let spine = Spine::new(evaluator.tolerance(), 1 << 16, &limits).unwrap();
            let look = Look::new(&recipe, &ribbon, Seed(11)).unwrap();
            let mut sampler = Sampler::new(evaluator, spine, look.clone(), budget);
            sampler.push(&ribbon.parts[0].knots, &[], None).unwrap();
            let mut frame = sampler.finish(None).unwrap();
            while !frame.flat_body.is_empty() {
                frame = sampler.finish(None).unwrap();
            }
            let dirty = sampler.store_mut().drain_dirty();
            // The ink's bounds: the lattice points stored, with a cell to spare.
            let h = i64::from(look.pitch());
            let (mut lo, mut hi) = ([i64::MAX; 2], [i64::MIN; 2]);
            for (key, page) in sampler.store().pages() {
                let (i0, j0) = key.origin();
                for (n, v) in page.iter().enumerate() {
                    if *v > -1.25 {
                        let (i, j) = (i0 + n as i64 % 64, j0 + n as i64 / 64);
                        lo = [lo[0].min(i * h), lo[1].min(j * h)];
                        hi = [hi[0].max(i * h), hi[1].max(j * h)];
                    }
                }
            }
            let range = TileRange::around([BrushTile::of(GridPoint::new(lo[0], lo[1])), BrushTile::of(GridPoint::new(hi[0], hi[1]))]).unwrap();
            let shapes = ink_shapes_in(sampler.store(), &look, range, &limits, &DryBudget::of(&recipe.budget)).unwrap();
            // Opaque ink at 1× and 4×, and translucent ink (half opaque) at 1×: the levels then lie
            // over each other at their tones of the ink's opacity on both sides (coordinator call C10).
            let mut opaque_apart = f64::NAN;
            for (zoom, alpha) in [(1, 0xff_u8), (4, 0xff), (1, 0x80)] {
                let ink = [INK[0], INK[1], INK[2], alpha];
                let qpp = QPP / zoom;
                let margin = 4 * qpp;
                let x0 = (lo[0] - margin).div_euclid(qpp) * qpp;
                let y0 = (lo[1] - margin).div_euclid(qpp) * qpp;
                let w = ((hi[0] + margin - x0) / qpp + 1) as u32;
                let h_px = ((hi[1] + margin - y0) / qpp + 1) as u32;
                let area = GridRect::new(GridPoint::new(x0, y0), GridPoint::new(x0 + i64::from(w) * qpp, y0 + i64::from(h_px) * qpp));
                let view = WetView::new([x0 as f64, y0 as f64], qpp as f64).unwrap();
                let mut overlay = WetOverlay::new(&gpu, target, w, h_px, view).unwrap();
                let wet_look = LatticeLook::new(&look, budget).unwrap().with_ink_alpha(alpha);
                overlay.update_lattice(&gpu, &LatticeUpdate::of_sampler(&wet_look, &sampler, &frame, &dirty)).unwrap();
                let wet_coverage = overlay.read_coverage(&gpu).unwrap();
                let run = TargetRun::new(RunKind::Target(target), Mode::Add, premultiplied(ink), false).unwrap();
                let frame_px = Frame::new(w, h_px, Some(PAPER), None, vec![run.into()]).unwrap();
                let canvas = target_texture(&gpu, w, h_px, format).unwrap();
                compositor.draw(&gpu, &atlas, &[&overlay], &frame_px, &canvas).unwrap();
                let wet = read_back(&gpu, canvas.texture()).unwrap();

                let levels = |c: [u8; 4]| -> Vec<Item> {
                    shapes.levels.iter().filter(|l| !l.shape.is_empty()).map(|l| fill(Arc::new(l.shape.clone()), toned(c, l.tone))).collect()
                };
                let mut items = vec![fill(rect(area), PAPER)];
                items.extend(levels(ink));
                let dry = render(items, area, w, h_px);
                // The ink's opacity alone, as the wet layers keep it.
                let dry_alone = render(levels([0xff, 0xff, 0xff, alpha]), area, w, h_px);
                let dry_coverage: Vec<u8> = dry_alone.rgba().chunks(4).map(|p| p[3]).collect();
                let total = measure(w, h_px, (dry.rgba(), &dry_coverage), (wet.rgba(), &wet_coverage));
                eprintln!("parity lattice {brush}, {name} at {zoom}x, ink alpha {alpha} ({w} x {h_px} px): wet vs dry (C5): {total}");
                assert!(wet_coverage.iter().any(|c| *c > 0), "{brush} {name}: the wet stroke is empty");
                // Regression bounds at the measured level (llvmpipe), citing C5 and H1, not
                // conformance (the verdict is P1-G4's): the wet pass thresholds the reconstruction's
                // piecewise-linear contours with eight samples, dry fits them within a quarter cell
                // and `render` antialiases by area.
                let [mean, haus, worst, region] = LATTICE_BOUNDS[if alpha < 0xff { 2 } else { usize::from(zoom == 4) }];
                assert!(total.tile_mean <= mean && total.hausdorff <= haus, "{brush} {name} at {zoom}x: wet against dry: {total}");
                assert!(total.worst <= worst && total.region as f64 <= region, "{brush} {name} at {zoom}x: wet against dry: {total}");
                {
                    // The shape, whatever the opacity: each side's opacity over the opacity of the
                    // lowest level's interior (alpha × its tone), at most 1, is the coverage of the
                    // outermost ink, whose half-coverage silhouettes must agree.
                    let lowest = f64::from(alpha) / 255.0 * look.levels().iter().map(|l| l.1).fold(f64::INFINITY, f64::min);
                    let shape = |c: &[u8]| -> Vec<u8> { c.iter().map(|v| ((f64::from(*v) / 255.0 / lowest).min(1.0) * 255.0).round() as u8).collect() };
                    let apart = hausdorff(w, h_px, &shape(&dry_coverage), &shape(&wet_coverage));
                    eprintln!("parity lattice {brush}, {name} at {zoom}x, ink alpha {alpha}: the outermost ink's silhouettes are {apart:.3} px apart");
                    let bound = SHAPE_BOUNDS[usize::from(brush == "dry")][usize::from(zoom == 4)];
                    assert!(apart <= bound, "{brush} {name} at {zoom}x, ink alpha {alpha}: the outermost ink's silhouettes are {apart} px apart");
                    // The shape does not depend on the ink's opacity: half-opaque ink keeps the
                    // opaque ink's distance.
                    if zoom == 1 && alpha == 0xff {
                        opaque_apart = apart;
                    } else if alpha < 0xff {
                        assert!(
                            (apart - opaque_apart).abs() <= 0.1,
                            "{brush} {name}: translucent ink's shape is {apart} px off dry, opaque ink's {opaque_apart}"
                        );
                    }
                }
            }
        }
    }
}

/// Regression bounds for lattice looks, at 1× and 4×: tile mean, Hausdorff (px), worst ΔE, largest
/// region above 3 (px). Measured on llvmpipe (P1-G2b): at 1× tile mean ≤ 0.522 (Solid-rough,
/// pressure ramp: C5's 0.5 does NOT hold), Hausdorff ≤ 1.141 (Dry: islands of the deep level
/// that one side keeps, so C5's 0.5 px does NOT hold), worst ΔE ≤ 23.8 and regions ≤ 14 px (C5's 10
/// and 4 px² do NOT hold); at 4× tile mean ≤ 0.775, Hausdorff ≤ 1.148, worst ≤ 67.5, regions ≤
/// 81 px; with translucent ink (alpha 128) at 1× tile mean ≤ 0.316, worst ΔE ≤ 9.41, regions ≤ 8 px,
/// the Hausdorff distance of the opacity's half-coverage silhouette not bounded (it is
/// opacity-sensitive, sometimes absent: measured up to 1.39 px); its shape is bounded instead by
/// [`SHAPE_BOUNDS`]. Margins of about 7 %.
const LATTICE_BOUNDS: [[f64; 4]; 3] = [[0.56, 1.23, 25.5, 16.0], [0.83, 1.23, 72.5, 87.0], [0.34, f64::INFINITY, 10.1, 9.0]];

/// The shape of the ink whatever its opacity: the Hausdorff distance (px) between the half-coverage
/// silhouettes of the outermost ink, each side's opacity divided by the opacity of the lowest
/// level's interior (alpha × its tone) and kept at most 1; for Solid-rough and Dry, at 1× and 4×.
/// Measured on llvmpipe: Solid-rough ≤ 0.382 at 1× and ≤ 1.005 at 4×; Dry ≤ 4.67 at 1× and ≤ 6.53
/// at 4×, the same for half-opaque ink as for opaque (to 0.03 px). The Dry distances are an H1
/// data point for P1-G4: its lowest level (0.25 → 0.35) breaks into small islands near its
/// threshold that one side keeps and the other does not, so C5's 0.5 px does NOT hold there.
const SHAPE_BOUNDS: [[f64; 2]; 2] = [[0.41, 1.08], [5.0, 7.0]];

/// The region's wet edge against its dry derivation (H2): the outline displaced on the GPU before
/// validation (`gpu::region`) against `brush::region::derive` (displaced, limited and validated)
/// drawn by `render`, for the shared boundary vectors' cases.
#[test]
fn gpu_parity_region_wet_edge_matches_the_dry_outline() {
    use std::collections::BTreeMap;

    use fantasymapcraft_brush_model::Owner;
    use fantasymapcraft_brush_model::recipe::RoughStyle;
    use fantasymapcraft_region::{EdgeBudget, EdgeStyle, Lod, RegionBudget, derive, edge_geometry, stack_apply};
    let Some(gpu) = gpu("gpu_parity_region_wet_edge_matches_the_dry_outline") else { return };
    let limits = Limits::default();
    let atlas = TileAtlas::new(&gpu, 1).unwrap();
    let format = wgpu::TextureFormat::Rgba8Unorm;
    let mut compositor = Compositor::new(&gpu, format).unwrap();
    let target = ObjectId::from_raw(9).unwrap();
    const Q: i64 = 1024;
    let poly = |x0: i64, y0: i64, x1: i64, y1: i64| (*rect(GridRect::new(GridPoint::new(x0 * Q, y0 * Q), GridPoint::new(x1 * Q, y1 * Q)))).clone();
    let land = |seed| EdgeStyle {
        steepest: fantasymapcraft_region::edge::SLOPE_MAX,
        moved: [0; 2],
        amp: 4.0 * 1024.0,
        scale: 28.0 * 1024.0,
        octaves: 4,
        style: RoughStyle::Rocky,
        seed: Seed(seed),
    };
    let reed = |seed| EdgeStyle {
        steepest: fantasymapcraft_region::edge::SLOPE_MAX,
        moved: [0; 2],
        amp: 2.0 * 1024.0,
        scale: 12.0 * 1024.0,
        octaves: 3,
        style: RoughStyle::Ragged,
        seed: Seed(seed),
    };
    let cases: Vec<(&str, Vec<(MultiPolygon, EdgeStyle)>)> = vec![
        ("a square of one owner", vec![(poly(0, 0, 24, 24), land(11))]),
        ("two owners: junctions", vec![(poly(0, 0, 24, 24), land(11)), (poly(12, 8, 40, 20), reed(23))]),
        ("a channel 3 mu wide", vec![(poly(0, 0, 20, 12), land(11)), (poly(0, 15, 20, 27), land(11))]),
    ];
    for (name, entries) in cases {
        let mut outline = fantasymapcraft_brush_model::Outline::default();
        let mut styles = BTreeMap::new();
        for (n, (body, style)) in (1..).zip(entries) {
            let id = ObjectId::from_raw(n).unwrap();
            outline = stack_apply(&outline, &body, Mode::Add, id, &limits, &RegionBudget::default()).unwrap().outline;
            styles.insert(Owner::Entry(id), style);
        }
        let b = outline.bounds().unwrap();
        for qpp in [1024_i64, 256] {
            let lod = Lod { mu_per_px: qpp as f64 / 1024.0 };
            let margin = 12 * Q;
            let (x0, y0) = ((b.min().x - margin).div_euclid(qpp) * qpp, (b.min().y - margin).div_euclid(qpp) * qpp);
            let w = ((b.max().x + margin - x0) / qpp + 1) as u32;
            let h = ((b.max().y + margin - y0) / qpp + 1) as u32;
            let area = GridRect::new(GridPoint::new(x0, y0), GridPoint::new(x0 + i64::from(w) * qpp, y0 + i64::from(h) * qpp));
            let view = WetView::new([x0 as f64, y0 as f64], qpp as f64).unwrap();
            let mut overlay = WetOverlay::new(&gpu, target, w, h, view).unwrap();
            overlay.update_region(&gpu, &edge_geometry(&outline, &styles, lod, &EdgeBudget::default()).unwrap()).unwrap();
            let wet_coverage = overlay.read_coverage(&gpu).unwrap();
            let run = TargetRun::new(RunKind::Target(target), Mode::Add, INK, false).unwrap();
            let frame = Frame::new(w, h, Some(PAPER), None, vec![run.into()]).unwrap();
            let canvas = target_texture(&gpu, w, h, format).unwrap();
            compositor.draw(&gpu, &atlas, &[&overlay], &frame, &canvas).unwrap();
            let wet = read_back(&gpu, canvas.texture()).unwrap();

            let detailed = derive(&outline, &styles, lod, &limits, &EdgeBudget::default(), None).unwrap();
            let shape = Arc::new(detailed.region_in(None));
            let dry = render(vec![fill(rect(area), PAPER), fill(shape.clone(), INK)], area, w, h);
            let dry_alone = render(vec![fill(shape, [0xff; 4])], area, w, h);
            let dry_coverage: Vec<u8> = dry_alone.rgba().chunks(4).map(|p| p[3]).collect();
            let total = measure(w, h, (dry.rgba(), &dry_coverage), (wet.rgba(), &wet_coverage));
            let s = detailed.stats;
            eprintln!(
                "parity region {name} at {qpp} quanta/px ({w} x {h} px; validation reduced {} cells, zeroed {} + {}, rings kept as stored {}, whole outline as stored: {}): wet vs dry (H2, C5): {total}",
                s.reduced_cells, s.zeroed_cells, s.verify_zeroed_cells, s.rings_kept, s.stored_fallback
            );
            // Regression bounds at the measured level (llvmpipe), citing C5 and H2: the wet edge is
            // the displacement before validation, the dry one is validated and on the grid. The
            // H2 verdict is P1-G4's.
            let [mean, mut haus, worst, region] = REGION_BOUNDS;
            if name.starts_with("a channel") && qpp == 1024 {
                // The channel left between the two limited edges is under a pixel wide: the
                // half-coverage silhouettes close it on one side only (validation changed nothing).
                haus = 3.75;
            }
            assert!(total.tile_mean <= mean && total.hausdorff <= haus, "{name} at {qpp} quanta/px: wet against dry: {total}");
            assert!(total.worst <= worst && total.region as f64 <= region, "{name} at {qpp} quanta/px: wet against dry: {total}");
        }
    }
}

/// Regression bounds for the region edge: tile mean, Hausdorff (px), worst ΔE, largest region above
/// 3 (px). Measured on llvmpipe (P1-G2b): tile mean ≤ 0.199, Hausdorff ≤ 0.217 px but 3.51 px for
/// the 3 mu channel at 1 mu a pixel, worst ΔE ≤ 10.64 (C5's 10 does NOT hold), regions ≤ 22 px
/// (C5's 4 px² does NOT hold). Margins of about 7 %.
const REGION_BOUNDS: [f64; 4] = [0.22, 0.24, 11.4, 24.0];

/// A region painted as one polygon fill of `points` (map units), for the layer opacity scene.
fn area_fill(bk: &mut fantasymapcraft_doc::Bookkeeping, points: &[(i64, i64)]) -> fantasymapcraft_doc::ObjectContent {
    use fantasymapcraft_brush_model::outline::OwnerInterval;
    use fantasymapcraft_brush_model::{Entry, Outline, Owner, OwnerSpan, Painted, PolygonEntry};
    let ring = Ring::new(points.iter().map(|&(x, y)| GridPoint::new(x << 10, y << 10)), &Limits::default()).unwrap();
    let body = MultiPolygon::new([Polygon::new(ring, [])]);
    let entry = bk.ids.allocate().unwrap();
    let spans = body
        .rings()
        .map(|r| {
            (0..r.points().len())
                .map(|i| OwnerSpan { from: r.points()[i], interval: OwnerInterval { owner: Owner::Entry(entry), segment: i as u32, t: [0.0, 1.0] } })
                .collect()
        })
        .collect();
    let outline = Outline::new(body.clone(), spans).unwrap();
    let fill =
        PolygonEntry { id: entry, brush: BrushRef { id: BrushId::new("land.fill").unwrap(), version: 1 }, seed: Seed(9), mode: Mode::Add, body, tips: None };
    let painted = Painted { base: None, entries: vec![Entry::polygon(fill).unwrap()], outline };
    fantasymapcraft_doc::ObjectContent::new("Land", fantasymapcraft_doc::Payload::Painted { kind: fantasymapcraft_doc::PaintedKind::Region, painted })
}

/// R5 LO1 (E1.4's canvas half): a half-opaque user layer of two overlapping areas over an opaque
/// one, drawn as the canvas draws it (tiles from `render`, composited by `gpu` as a static run),
/// is the PNG's picture: the layer is composed whole in every tile, across tile borders too.
#[test]
fn gpu_parity_a_half_opaque_layer_on_the_canvas_matches_the_png() {
    use fantasymapcraft_doc::{Bookkeeping, CoreKind, MapKind, MapMeta};
    use fantasymapcraft_gpu::{Placed, StaticRun, TileKey};
    let Some(gpu) = gpu("gpu_parity_a_half_opaque_layer_on_the_canvas_matches_the_png") else { return };
    let mut bk = Bookkeeping::default();
    let meta = MapMeta {
        id: fantasymapcraft_base::MapId::from_bytes([9; 16]),
        kind: MapKind::World,
        title: "Opacity".into(),
        extent: GridRect::new(GridPoint::new(0, 0), GridPoint::new(75 << 10, 50 << 10)),
        seed: Seed(7),
        grid: None,
        min_feature_mu: 0.5,
        limits: Limits::default(),
    };
    let map = fantasymapcraft_doc::Map::new(meta, &mut bk).unwrap();
    let (map, _) = map.with_new_object(CoreKind::WorldLand, None, area_fill(&mut bk, &[(2, 25), (73, 25), (73, 48), (2, 48)]), &mut bk).unwrap();
    let (map, wash) = map.with_new_node(CoreKind::WorldLand, None, "Wash", false, &mut bk).unwrap();
    // Two areas overlapping across the tile borders (256 px is 32 map units at 8 px each).
    let (map, _) = map.with_new_object(CoreKind::WorldLand, Some(wash), area_fill(&mut bk, &[(5, 5), (40, 5), (40, 40), (5, 40)]), &mut bk).unwrap();
    let (map, _) = map.with_new_object(CoreKind::WorldLand, Some(wash), area_fill(&mut bk, &[(25, 15), (70, 15), (70, 45), (25, 45)]), &mut bk).unwrap();
    let map = map.with_node_opacity(wash, 50).unwrap();
    let look = fantasymapcraft_pack::read_look(
        b"id = \"plain\"\nname = \"Plain\"\nmode = \"world\"\n[styles.\"world.land\"]\nfill = \"#8a6a3a\"\n",
        &fantasymapcraft_pack::PackLimits::default(),
    )
    .unwrap();
    let cancel = CancelToken::new();
    let mut work = fantasymapcraft_derive::Work::new(fantasymapcraft_derive::Budget::default(), &cancel, &NoProgress);
    let view = fantasymapcraft_derive::View {
        id: ViewId(1),
        map: &map,
        packs: &[],
        fonts: fantasymapcraft_derive::Fonts::none(),
        workers: &fantasymapcraft_derive::InOrder,
    };
    let area = map.meta().extent;
    let dl = fantasymapcraft_derive::build_display_list(view, &look, Lod::FULL, area, &fantasymapcraft_derive::Partition::none(), &mut work).unwrap().list;
    let faded = |i: &Item| matches!(i, Item::Group { items, .. } if items.iter().any(|i| matches!(i, Item::Group { object: None, opacity, .. } if opacity.get() == 0.5)));
    assert!(dl.items().iter().any(faded), "the scene has a half-opaque layer");

    let (w, h) = (600, 400);
    let target = Target::raster(area, w, h).unwrap();
    let png = match CpuBackend.render(&dl, target, &cancel, &NoProgress).unwrap() {
        Rendered::Pixels(p) => p,
        other => panic!("not pixels: {other:?}"),
    };
    let raster = fantasymapcraft_render::Raster::prepare(&dl, target, &cancel, &NoProgress).unwrap();
    let mut atlas = TileAtlas::new(&gpu, w.div_ceil(fantasymapcraft_render::TILE) * h.div_ceil(fantasymapcraft_render::TILE)).unwrap();
    let mut placed = Vec::new();
    for row in 0..h.div_ceil(fantasymapcraft_render::TILE) {
        for col in 0..w.div_ceil(fantasymapcraft_render::TILE) {
            let rect = raster.tile_rect(col, row).unwrap();
            let key = TileKey { surface: 0, col: col as i32, row: row as i32 };
            atlas.upload(&gpu, key, &raster.draw(rect, &cancel).unwrap()).unwrap();
            placed.push(Placed { key, x: rect.x as i32, y: rect.y as i32 });
        }
    }
    let frame = Frame::new(w, h, Some([0; 4]), None, vec![StaticRun::new(RunKind::Static, placed, false).unwrap().into()]).unwrap();
    let canvas = target_texture(&gpu, w, h, wgpu::TextureFormat::Rgba8Unorm).unwrap();
    Compositor::new(&gpu, wgpu::TextureFormat::Rgba8Unorm).unwrap().draw(&gpu, &atlas, &[], &frame, &canvas).unwrap();
    let got = read_back(&gpu, canvas.texture()).unwrap();
    // `render`'s tiles may differ from its whole raster by 1 past the first column, and the
    // compositor from its tiles by 1 more.
    let worst = got.rgba().iter().zip(png.rgba()).map(|(a, b)| a.abs_diff(*b)).max().unwrap();
    assert!(worst <= 2, "the canvas differs from the PNG by {worst} in a channel");
    // The overlap looks like either area alone: the layer was composed before it was faded.
    let at = |p: &Pixels, x: u32, y: u32| -> [u8; 4] { p.rgba()[((y * w + x) * 4) as usize..][..4].try_into().unwrap() };
    assert_eq!(at(&got, 15 * 8, 10 * 8), at(&got, 32 * 8, 20 * 8), "the overlap does not show through on the canvas");
}
