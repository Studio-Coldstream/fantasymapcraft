//! The capsule wet pass: the shader's depth against `brush`'s shared vectors, the coverage it
//! draws, its independence of batching, position and view changes, and target runs in a frame.

use std::collections::BTreeMap;

use fantasymapcraft_base::canon::canon_sin_cos;
use fantasymapcraft_base::{Limits, Mu, ObjectId};
use fantasymapcraft_brush::{BodyBudget, DEFAULT_MAX_DISC_VERTICES, body};
use fantasymapcraft_brush::{Chain, ChainVertex, TaperedSeg, capsule_depth};
use fantasymapcraft_brush_model::Mode;
use fantasymapcraft_brush_model::recipe::Nib;
use fantasymapcraft_derive::RunKind;
use fantasymapcraft_geom::BooleanBudget;
use fantasymapcraft_geom::GridPoint;
use fantasymapcraft_gpu::wet::{SAMPLES, coverage, quantise, reference_coverage};
use fantasymapcraft_gpu::{
    Compositor, Frame, Gpu, GpuError, MAX_SEGMENTS_PER_FRAME, PaperMask, Placed, StaticRun, TILE, TargetRun, TileKey, WetOverlay, WetView, probe_depths,
    read_back, reference, target_texture,
};

use crate::{Tiles, at, gpu, premul, tile};

/// How far the shader's `f32` depth may be from the `f64` one, relative to the segment's size
/// (2⁻¹⁸, about 32 units in the last place of an `f32`: llvmpipe and RADV stay below 2⁻²³).
const F32_BOUND: f64 = 1.0 / 262_144.0;

/// The strokes' flattening tolerance: 16 quanta.
const TAU: Mu = Mu(1.0 / 64.0);

const VECTORS: &str = include_str!("../../../brush/testdata/capsule_vectors.json");

fn id(n: u64) -> ObjectId {
    ObjectId::from_raw(n).unwrap()
}

fn view(origin: [f64; 2], scale: f64) -> WetView {
    WetView::new(origin, scale).unwrap()
}

fn vertex(x: i64, y: i64, radius: f64) -> ChainVertex {
    ChainVertex { pos: GridPoint::new(x, y), u: 0.0, t_ms: 0.0, pressure: 1.0, speed: 0.0, size: 1.0, load: 1.0, roughness: 0.0, radius }
}

/// A chain through `vertices` whose first `stable` segments are stable.
fn chain(vertices: &[ChainVertex], stable: usize) -> Chain {
    Chain { vertices: vertices.to_vec(), stable_segments: stable }
}

/// A stroke of `n` vertices in quanta, offset by `(dx, dy)`: a wave that turns tightly and crosses
/// itself, with the radius swelling and thinning to a tapered end.
fn wavy(n: usize, dx: i64, dy: i64) -> Vec<ChainVertex> {
    (0..n)
        .map(|i| {
            let t = i as f64 / (n - 1) as f64;
            // Turns, so the positions are the same on every target.
            let (s3, _) = canon_sin_cos(t * 3.0);
            let (_, c1) = canon_sin_cos(t * 1.1);
            let (s05, _) = canon_sin_cos(t * 0.5);
            let x = 400.0 + 2600.0 * t + 700.0 * s3;
            let y = 1200.0 + 800.0 * c1 * (1.0 - t);
            let r = 40.0 + 120.0 * s05 * (1.0 - t) + 6.0;
            vertex(x.round() as i64 + dx, y.round() as i64 + dy, r)
        })
        .collect()
}

/// An overlay of `w × h` in `v` with `chain` drawn in one update.
fn drawn(gpu: &Gpu, w: u32, h: u32, v: WetView, chain: &Chain, predicted: Option<[f64; 2]>) -> WetOverlay {
    let mut o = WetOverlay::new(gpu, id(1), w, h, v).unwrap();
    o.update(gpu, chain, TAU, predicted).unwrap();
    o
}

/// The f64 value of a JSON bit pattern ("0x…", f64::to_bits).
fn bits(v: &serde_json::Value) -> f64 {
    f64::from_bits(u64::from_str_radix(v.as_str().unwrap().trim_start_matches("0x"), 16).unwrap())
}

#[test]
fn gpu_wet_capsule_depth_matches_the_shared_vectors() {
    let Some(gpu) = gpu("gpu_wet_capsule_depth_matches_the_shared_vectors") else { return };
    let file: serde_json::Value = serde_json::from_str(VECTORS).unwrap();
    let vectors = file["vectors"].as_array().unwrap();
    let mut probes = Vec::new();
    let mut want = Vec::new();
    for v in vectors {
        let b = &v["bits"];
        let pair = |k: &str| [bits(&b[k][0]), bits(&b[k][1])];
        let seg = TaperedSeg { a: pair("a"), b: pair("b"), r0: bits(&b["r0"]), r1: bits(&b["r1"]) };
        let p = pair("p");
        // The vectors are what `capsule_depth` gives (brush's own test keeps them so).
        assert_eq!(capsule_depth(&seg, p).0.to_bits(), bits(&b["depth"]).to_bits());
        probes.push((seg, p));
        want.push((v["name"].as_str().unwrap().to_owned(), bits(&b["depth"])));
    }
    let got = probe_depths(&gpu, &probes).unwrap();
    assert_eq!(got.len(), probes.len());
    let mut worst = 0.0_f64;
    for (((seg, p), (name, depth)), d) in probes.iter().zip(&want).zip(&got) {
        // The f32 bound, relative to the segment's size: its length, radii and the point's
        // distance from its start, all stroke-local (relative to `a`).
        let dist = |x: f64, y: f64| (x * x + y * y).sqrt();
        let len = dist(seg.b[0] - seg.a[0], seg.b[1] - seg.a[1]);
        let size = [len, seg.r0, seg.r1, dist(p[0] - seg.a[0], p[1] - seg.a[1])].into_iter().fold(0.0, f64::max);
        let err = (f64::from(*d) - depth).abs();
        worst = worst.max(err / size);
        assert!(err <= size * F32_BOUND, "{name}: shader {d}, f64 {depth}, {:e} of the size {size}", err / size);
        // Inside and outside agree wherever the point is clearly away from the outline.
        if depth.abs() > size * 16.0 * F32_BOUND {
            assert_eq!(*d > 0.0, *depth > 0.0, "{name}: shader {d}, f64 {depth}");
        }
    }
    eprintln!("worst relative error of the shader's depth: {worst:e}");
    // B.1's counter-example (the first vector) is inside on the GPU too.
    assert!(got[0] > 0.0);
}

#[test]
fn gpu_wet_coverage_follows_the_depth() {
    let Some(gpu) = gpu("gpu_wet_coverage_follows_the_depth") else { return };
    // A straight, tapering segment along x at a slope, and a tap, at 6.5 quanta per pixel.
    let (w, h) = (220, 120);
    let v = view([-150.0, -300.0], 6.5);
    let line = chain(&[vertex(0, 0, 60.0), vertex(1200, 0, 230.0)], 1);
    let o = drawn(&gpu, w, h, v, &line, None);
    let got = o.read_coverage(&gpu).unwrap();
    let seg = TaperedSeg { a: [0.0, 0.0], b: [1200.0, 0.0], r0: 60.0, r1: 230.0 };
    let (mut full, mut empty) = (0, 0);
    // Past the farthest sample, every sample is inside (or outside).
    let reach = SAMPLES.iter().map(|[x, y]| (x * x + y * y).sqrt()).fold(0.0, f64::max);
    for y in 0..h {
        for x in 0..w {
            let depth_px = capsule_depth(&seg, v.centre(x, y)).0 / v.quanta_per_px();
            let c = got[(y * w + x) as usize];
            // Depth changes by at most the distance moved.
            if depth_px > reach + 1e-3 {
                assert_eq!(c, 255, "({x}, {y}) is {depth_px} px inside");
                full += 1;
            } else if depth_px < -reach - 1e-3 {
                assert_eq!(c, 0, "({x}, {y}) is {} px outside", -depth_px);
                empty += 1;
            } else {
                // Near the outline: the rule's value, to the GPU's f32 and rounding.
                let want = quantise(coverage(&seg, &v, x, y));
                // One sample may fall the other way within f32 rounding of the outline.
                assert!(c.abs_diff(want) <= 33, "({x}, {y}): {c} against {want} at depth {depth_px} px");
            }
        }
    }
    assert!(full > 1000 && empty > 1000);
    // Coverage never decreases toward the spine (y of the segment is pixel row 300 / 6.5 ≈ 46).
    for x in 0..w {
        let col: Vec<u8> = (0..h).map(|y| got[(y * w + x) as usize]).collect();
        let spine = (300.0 / 6.5_f64).floor() as usize;
        assert!(col[..=spine].windows(2).all(|p| p[0] <= p[1]), "column {x} above the spine");
        assert!(col[spine + 1..].windows(2).all(|p| p[0] >= p[1]), "column {x} below the spine");
    }
}

#[test]
fn gpu_wet_stroke_drawn_frame_by_frame_equals_one_draw() {
    let Some(gpu) = gpu("gpu_wet_stroke_drawn_frame_by_frame_equals_one_draw") else { return };
    let (w, h) = (300, 200);
    let v = view([0.0, 0.0], 12.0);
    let all = wavy(160, 0, 0);
    // Frame by frame: the stroke grows by a few vertices a frame, the last four segments stay
    // provisional, and a predicted tip runs ahead; then pen-up with everything stable.
    let mut live = WetOverlay::new(&gpu, id(1), w, h, v).unwrap();
    let mut n = 1;
    let mut frames = 0;
    while n < all.len() {
        let segments = n - 1;
        let tip = all[n - 1].pos;
        live.update(&gpu, &chain(&all[..n], segments.saturating_sub(4)), TAU, Some([tip.x as f64 + 90.0, tip.y as f64 - 40.0])).unwrap();
        n = (n + 1 + frames % 4).min(all.len());
        frames += 1;
    }
    let done = chain(&all, all.len() - 1);
    live.update(&gpu, &done, TAU, None).unwrap();
    assert!(frames > 30);
    let once = drawn(&gpu, w, h, v, &done, None);
    let got = live.read_coverage(&gpu).unwrap();
    assert_eq!(got, once.read_coverage(&gpu).unwrap(), "frame by frame differs from one draw");
    assert!(got.iter().filter(|c| **c == 255).count() > 1000);
    // Both are the union of the capsules (the deepest pass), not the last segment drawn.
    let union = live.reference().unwrap();
    assert!(got.iter().zip(&union).all(|(g, r)| g.abs_diff(*r) <= 33), "the overlay is not the union of the capsules");
}

#[test]
fn gpu_wet_stroke_far_from_the_origin_draws_the_same() {
    let Some(gpu) = gpu("gpu_wet_stroke_far_from_the_origin_draws_the_same") else { return };
    // Near the edge of the largest map (base::Limits: 10⁶ map units of 1024 quanta).
    const FAR: i64 = 1_000_000_000;
    let (w, h) = (300, 200);
    let s = 12.0;
    let near = drawn(&gpu, w, h, view([0.0, 0.0], s), &chain(&wavy(120, 0, 0), 100), Some([3000.0, 1300.0]));
    let far = drawn(&gpu, w, h, view([FAR as f64, -FAR as f64], s), &chain(&wavy(120, FAR, -FAR), 100), Some([3000.0 + FAR as f64, 1300.0 - FAR as f64]));
    assert_eq!(near.read_coverage(&gpu).unwrap(), far.read_coverage(&gpu).unwrap());
}

#[test]
fn gpu_wet_view_change_redraws_the_overlay() {
    let Some(gpu) = gpu("gpu_wet_view_change_redraws_the_overlay") else { return };
    let (w, h) = (300, 200);
    let (at_rest, zoomed) = (view([0.0, 0.0], 12.0), view([700.0, 500.0], 3.0));
    let stroke = chain(&wavy(120, 0, 0), 90);
    let tip = Some([3100.0, 1250.0]);
    let mut o = drawn(&gpu, w, h, at_rest, &stroke, tip);
    let before = o.read_coverage(&gpu).unwrap();
    o.set_view(&gpu, zoomed).unwrap();
    assert_eq!(o.read_coverage(&gpu).unwrap(), drawn(&gpu, w, h, zoomed, &stroke, tip).read_coverage(&gpu).unwrap());
    o.set_view(&gpu, at_rest).unwrap();
    assert_eq!(o.read_coverage(&gpu).unwrap(), before);
    // And the stroke goes on growing in the restored view as if nothing had happened.
    let grown = chain(&wavy(120, 0, 0), 110);
    o.update(&gpu, &grown, TAU, None).unwrap();
    assert_eq!(o.read_coverage(&gpu).unwrap(), drawn(&gpu, w, h, at_rest, &grown, None).read_coverage(&gpu).unwrap());
}

#[test]
fn gpu_target_run_lies_between_static_runs_as_the_reference_has_it() {
    let Some(gpu) = gpu("gpu_target_run_lies_between_static_runs_as_the_reference_has_it") else { return };
    let (w, h) = (300, 200);
    let v = view([0.0, 0.0], 12.0);
    let stroke = chain(&wavy(120, 0, 0), 100);
    let o = drawn(&gpu, w, h, v, &stroke, Some([3100.0, 1250.0]));
    // Below: a translucent pattern over everything. Above: an opaque block over the right part.
    let key = |s| TileKey { surface: s, col: 0, row: 0 };
    let below = tile(TILE, TILE, |x, y| premul([(x * 3) as u8, (y * 5) as u8, 0x60], 0xc0));
    let above = tile(90, 200, |_, _| [0x20, 0x30, 0x90, 0xff]);
    let sheet = tile(TILE, TILE, |x, _| if x < 150 { [0xff; 4] } else { [0; 4] });
    let tiles = Tiles::new(&gpu, vec![(key(0), below), (key(1), above), (key(2), sheet)]);
    let placed = |s, x, y| Placed { key: key(s), x, y };
    let ink = premul([0x6a, 0x20, 0x10], 0xe0);
    let frame = |masked: bool, with_stroke: bool| {
        let mut runs = vec![StaticRun::new(RunKind::Static, vec![placed(0, 0, 0), placed(0, 256, 0)], false).unwrap().into()];
        if with_stroke {
            runs.push(TargetRun::new(RunKind::Target(id(1)), Mode::Add, ink, masked).unwrap().into());
        }
        runs.push(StaticRun::new(RunKind::Static, vec![placed(1, 210, 0)], false).unwrap().into());
        let mask = PaperMask::new(vec![placed(2, 0, 0)], 0.25).unwrap();
        Frame::new(w, h, Some([0xf0, 0xe6, 0xd2, 0xff]), Some(mask), runs).unwrap()
    };
    let paint = |f: &Frame| {
        let target = target_texture(&gpu, w, h, wgpu::TextureFormat::Rgba8Unorm).unwrap();
        let mut c = Compositor::new(&gpu, wgpu::TextureFormat::Rgba8Unorm).unwrap();
        c.draw(&gpu, &tiles.atlas, &[&o], f, &target).unwrap();
        read_back(&gpu, target.texture()).unwrap()
    };
    let without = paint(&frame(false, false));
    let cov = o.reference().unwrap();
    for masked in [false, true] {
        let f = frame(masked, true);
        let got = paint(&f);
        let want = reference(&f, &tiles.cpu, &[&o]).unwrap();
        for y in 0..h {
            for x in 0..w {
                let (g, r) = (at(&got, x, y), at(&want, x, y));
                let depth_px = o.stable_segments().iter().chain(o.tail_segments()).map(|s| capsule_depth(s, v.centre(x, y)).0).fold(f64::MIN, f64::max)
                    / v.quanta_per_px();
                // Away from the outline the GPU's own rounding; at it, one sample within f32 of the outline.
                let slack = if depth_px.abs() > 0.62 { 1 } else { 30 };
                assert!((0..4).all(|i| g[i].abs_diff(r[i]) <= slack), "({x}, {y}) masked {masked}: {g:?} against {r:?}");
            }
        }
        // The static run above covers the stroke; the one below shows through its gaps.
        for y in 0..h {
            for x in 0..w {
                let c = cov[(y * w + x) as usize];
                if x >= 210 {
                    assert_eq!(at(&got, x, y), at(&without, x, y), "the run above hides the stroke at ({x}, {y})");
                } else if c == 0 {
                    assert_eq!(at(&got, x, y), at(&without, x, y), "the run below shows through at ({x}, {y})");
                } else if c == 255 && (!masked || x < 150) {
                    let (g, want) = (at(&got, x, y), blend(ink, at(&without, x, y)));
                    assert!((0..4).all(|i| g[i].abs_diff(want[i]) <= 1), "the stroke lies over the run below at ({x}, {y}): {g:?}");
                }
            }
        }
    }
    // Ink on the stroke beyond the sheet is dimmed when masked.
    let dimmed = paint(&frame(true, true));
    let full = paint(&frame(false, true));
    let p = (0..w * h).map(|i| (i % w, i / w)).find(|&(x, y)| (150..210).contains(&x) && cov[(y * w + x) as usize] == 255).unwrap();
    assert_ne!(at(&dimmed, p.0, p.1), at(&full, p.0, p.1));
}

/// `src` (premultiplied) over `dst`, in 8 bits.
fn blend(src: [u8; 4], dst: [u8; 4]) -> [u8; 4] {
    std::array::from_fn(|i| {
        let (s, d, a) = (f32::from(src[i]) / 255.0, f32::from(dst[i]) / 255.0, f32::from(src[3]) / 255.0);
        ((s + d * (1.0 - a)) * 255.0).round() as u8
    })
}

#[test]
fn gpu_wet_refusals_leave_the_device_usable() {
    let Some(gpu) = gpu("gpu_wet_refusals_leave_the_device_usable") else { return };
    let (w, h) = (64, 48);
    let v = view([0.0, 0.0], 8.0);
    let target = |n| RunKind::Target(id(n));

    // A colour that is not premultiplied, also when erasing, and the wrong kinds of run.
    assert!(matches!(TargetRun::new(target(1), Mode::Remove, [0x90, 0, 0, 0x80], false), Err(GpuError::OutOfRange { .. })));
    assert!(matches!(TargetRun::new(target(1), Mode::Add, [0x90, 0, 0, 0x80], false), Err(GpuError::OutOfRange { .. })));
    assert!(TargetRun::new(RunKind::Static, Mode::Add, [0, 0, 0, 0xff], false).is_err());
    assert!(StaticRun::new(target(1), Vec::new(), false).is_err());
    assert!(WetView::new([f64::NAN, 0.0], 1.0).is_err() && WetView::new([0.0, 0.0], 0.0).is_err());
    assert!(matches!(WetOverlay::new(&gpu, id(1), 0, h, v), Err(GpuError::TooLarge { .. })));

    // Over the frame's budget, a chain that starts elsewhere, fewer stable segments than drawn,
    // a radius or tip that is not a number.
    let mut o = WetOverlay::new(&gpu, id(1), w, h, v).unwrap();
    let long: Vec<_> = (0..=i64::from(MAX_SEGMENTS_PER_FRAME) + 1).map(|i| vertex(i, 0, 3.0)).collect();
    assert!(matches!(o.update(&gpu, &chain(&long, 0), TAU, None), Err(GpuError::TooMany { .. })));
    let stroke = chain(&[vertex(10, 10, 30.0), vertex(200, 120, 30.0), vertex(400, 100, 20.0)], 1);
    o.update(&gpu, &stroke, TAU, None).unwrap();
    let before = o.read_coverage(&gpu).unwrap();
    assert!(o.update(&gpu, &chain(&[vertex(11, 10, 30.0), vertex(200, 120, 30.0)], 1), TAU, None).is_err());
    assert!(o.update(&gpu, &chain(&stroke.vertices, 0), TAU, None).is_err());
    assert!(o.update(&gpu, &chain(&[vertex(10, 10, f64::NAN), vertex(200, 120, 30.0)], 1), TAU, None).is_err());
    assert!(o.update(&gpu, &stroke, TAU, Some([f64::INFINITY, 0.0])).is_err());
    // Values that are finite but past what the shader takes, and a changed tolerance.
    assert!(o.update(&gpu, &chain(&[vertex(10, 10, 1e300), vertex(200, 120, 30.0)], 1), TAU, None).is_err());
    assert!(o.update(&gpu, &stroke, TAU, Some([1e300, 0.0])).is_err());
    assert!(o.update(&gpu, &stroke, Mu(1.0 / 32.0), None).is_err());
    assert!(o.set_view(&gpu, view([1e300, 0.0], 8.0)).is_err());
    let huge = TaperedSeg { a: [0.0, 0.0], b: [1e300, 0.0], r0: 1.0, r1: 1.0 };
    assert!(probe_depths(&gpu, &[(huge, [0.0, 0.0])]).is_err());
    assert!(probe_depths(&gpu, &[(TaperedSeg { b: [1.0, 0.0], ..huge }, [1e300, 0.0])]).is_err());
    assert_eq!(o.read_coverage(&gpu).unwrap(), before, "a refused update changed the overlay");

    // A target run without its overlay, with two, or with one of another size.
    let frame = |n| Frame::new(w, h, Some([0; 4]), None, vec![TargetRun::new(target(n), Mode::Add, [0, 0, 0, 0xff], false).unwrap().into()]).unwrap();
    let atlas = fantasymapcraft_gpu::TileAtlas::new(&gpu, 1).unwrap();
    let canvas = target_texture(&gpu, w, h, wgpu::TextureFormat::Rgba8Unorm).unwrap();
    let mut c = Compositor::new(&gpu, wgpu::TextureFormat::Rgba8Unorm).unwrap();
    let small = WetOverlay::new(&gpu, id(2), w - 1, h, v).unwrap();
    let twin = WetOverlay::new(&gpu, id(1), w, h, v).unwrap();
    assert_eq!(c.draw(&gpu, &atlas, &[&o], &frame(3), &canvas), Err(GpuError::MissingOverlay));
    assert_eq!(c.draw(&gpu, &atlas, &[&small], &frame(2), &canvas), Err(GpuError::TargetMismatch));
    assert!(c.draw(&gpu, &atlas, &[&o, &twin], &frame(1), &canvas).is_err());
    assert_eq!(reference(&frame(3), &BTreeMap::new(), &[&o]), Err(GpuError::MissingOverlay));
    // What was refused leaves the device usable.
    c.draw(&gpu, &atlas, &[&o], &frame(1), &canvas).unwrap();
    assert!(read_back(&gpu, canvas.texture()).unwrap().rgba().chunks(4).any(|p| p[3] == 0xff));
}

#[test]
fn gpu_wet_ink_exists_only_where_the_dry_body_has_area() {
    let Some(gpu) = gpu("gpu_wet_ink_exists_only_where_the_dry_body_has_area") else { return };
    // Sixteen pixels a quantum, so any disc the wet pass drew would show.
    let (w, h) = (160, 160);
    let v = view([-4.0, -4.0], 1.0 / 16.0);
    let budget =
        BodyBudget { max_chain_vertices: 16, max_disc_vertices: DEFAULT_MAX_DISC_VERTICES, max_vertices_per_mu: 1 << 20, boolean: BooleanBudget::default() };
    let (mut empty, mut inked) = (0, 0);
    for r in [0.0, 0.25, 0.49, 0.5, 0.51, 0.7, 0.75, 1.0, 1.5, 3.0] {
        // A tap, a segment of that radius, and one along a diagonal.
        for stroke in [vec![vertex(0, 0, r)], vec![vertex(0, 0, r), vertex(5, 0, r)], vec![vertex(0, 0, r), vertex(4, 3, r)]] {
            let c = chain(&stroke, stroke.len() - 1);
            let dry = body(&c, Nib::Round, TAU, &Limits::default(), &budget).unwrap();
            let wet = drawn(&gpu, w, h, v, &c, None).read_coverage(&gpu).unwrap();
            let has_dry = dry.rings().next().is_some();
            assert_eq!(wet.iter().any(|c| *c > 0), has_dry, "radius {r}, {} vertices: wet and dry disagree on whether there is ink", stroke.len());
            if has_dry { inked += 1 } else { empty += 1 }
        }
    }
    // Both cases occur.
    assert!(empty > 0 && inked > 0);
}

#[test]
fn wet_reference_refuses_rasters_it_cannot_hold() {
    let v = view([0.0, 0.0], 1.0);
    assert!(reference_coverage(&[], &v, u32::MAX, u32::MAX).is_err());
    assert!(reference_coverage(&[], &v, 16_384, 16_384).is_err());
    assert!(reference_coverage(&[], &v, 0, 4).is_err());
    assert!(WetView::new([0.0, 0.0], 1e-300).is_err() && WetView::new([0.0, 0.0], 1e300).is_err());
    assert_eq!(reference_coverage(&[], &v, 4, 4).unwrap(), vec![0; 16]);
}

#[test]
fn gpu_wet_unions_and_hairlines_have_bounded_error() {
    let Some(gpu) = gpu("gpu_wet_unions_and_hairlines_have_bounded_error") else { return };
    let rule_of_union = |segs: &[TaperedSeg], v: &WetView, x: u32, y: u32| {
        let [cx, cy] = v.centre(x, y);
        let s = v.quanta_per_px();
        let d = |p: [f64; 2]| segs.iter().map(|g| capsule_depth(g, p).0).fold(f64::MIN, f64::max);
        SAMPLES.iter().map(|[ox, oy]| fantasymapcraft_gpu::wet::ramp(d([cx + ox * s, cy + oy * s]) / s)).sum::<f64>() / 8.0
    };

    // Two tangent capsules (radius 100 quanta, centre lines at y = −99 and y = 101, touching along
    // y = 1) at 4 quanta a pixel: every pixel along the tangent is deep inside the union.
    let (w, h) = (100, 120);
    let v = view([-200.0, -241.0], 4.0);
    let mut o = WetOverlay::new(&gpu, id(1), w, h, v).unwrap();
    o.update(&gpu, &chain(&[vertex(-500, -99, 100.0), vertex(500, -99, 100.0)], 1), TAU, None).unwrap();
    let low = o.read_coverage(&gpu).unwrap();
    o.clear(&gpu).unwrap();
    o.update(&gpu, &chain(&[vertex(-500, 101, 100.0), vertex(500, 101, 100.0)], 1), TAU, None).unwrap();
    let high = o.read_coverage(&gpu).unwrap();
    // Both strokes in one overlay, as one stroke would hold them: a chain through both.
    let both = chain(&[vertex(-500, -99, 100.0), vertex(500, -99, 100.0), vertex(500, 101, 100.0), vertex(-500, 101, 100.0)], 3);
    let union = drawn(&gpu, w, h, v, &both, None).read_coverage(&gpu).unwrap();
    let tangent_row = 60; // centre y = −241 + 60.5 · 4 = 1, on the tangent line
    for x in 10..90 {
        let i = (tangent_row * w + x) as usize;
        assert!(
            (1..255).contains(&low[i]) && (1..255).contains(&high[i]),
            "each capsule alone covers part of the pixel at x = {x}: {} and {}",
            low[i],
            high[i]
        );
        assert!(union[i] == 255, "the union at the tangent is {} at x = {x} (alone: {} and {})", union[i], low[i], high[i]);
    }

    // Crossing strokes: the overlay is the rule applied to the union's depth at every sample.
    let (w, h) = (120, 120);
    let v = view([-240.0, -240.0], 4.0);
    let cross = chain(&[vertex(-200, -200, 30.0), vertex(200, 200, 60.0), vertex(200, -200, 20.0), vertex(-200, 200, 45.0)], 3);
    let got = drawn(&gpu, w, h, v, &cross, None).read_coverage(&gpu).unwrap();
    let segs: Vec<TaperedSeg> = cross.segments().map(|s| s.capsule).collect();
    for y in 0..h {
        for x in 0..w {
            let want = quantise(rule_of_union(&segs, &v, x, y));
            assert!(got[(y * w + x) as usize].abs_diff(want) <= 33, "crossing at ({x}, {y})");
        }
    }

    // A hairline: radius 1 quantum at 1000 quanta a pixel (exact coverage 0.002). Only a sample
    // inside it counts (1/8): at these offsets none, or one where it passes through a sample.
    let (w, h) = (40, 12);
    for offset in [0.0, 62.5, 125.0, 250.0, 437.5] {
        let v = view([-1000.0, -6000.0 + offset], 1000.0);
        let line = chain(&[vertex(0, 0, 1.0), vertex(30_000, 0, 1.0)], 1);
        let got = drawn(&gpu, w, h, v, &line, None).read_coverage(&gpu).unwrap();
        let worst = got.iter().copied().max().unwrap();
        assert!(f64::from(worst) <= 255.0 / 8.0 + 1.0, "a hairline pixel at offset {offset} shows {worst} of 255");
    }
}

#[test]
fn gpu_erasing_while_wet_takes_away_the_targets_own_layer_only() {
    let Some(gpu) = gpu("gpu_erasing_while_wet_takes_away_the_targets_own_layer_only") else { return };
    let (w, h) = (300, 200);
    let v = view([0.0, 0.0], 12.0);
    let eraser = drawn(&gpu, w, h, v, &chain(&wavy(120, 0, 0), 100), None);
    let key = |s| TileKey { surface: s, col: 0, row: 0 };
    // Below: another run's pattern. The target's own layer: a translucent ink wash over its left
    // part.
    let below = tile(TILE, TILE, |x, y| premul([(x * 3) as u8, (y * 5) as u8, 0x60], 0xc0));
    let own = tile(220, 200, |x, _| premul([0x6a, 0x20, (x / 2) as u8], 0xd0));
    let sheet = tile(TILE, TILE, |x, _| if x < 150 { [0xff; 4] } else { [0; 4] });
    let tiles = Tiles::new(&gpu, vec![(key(0), below), (key(1), own), (key(2), sheet)]);
    let placed = |s, x, y| Placed { key: key(s), x, y };
    let paper = [0xf0, 0xe6, 0xd2, 0xff];
    let frame = |mode: Mode, masked: bool| {
        let run = TargetRun::new(RunKind::Target(id(1)), mode, premul([0x10, 0x60, 0x20], 0xff), masked).unwrap().with_own(vec![placed(1, 20, 0)]);
        let runs = vec![StaticRun::new(RunKind::Static, vec![placed(0, 0, 0), placed(0, 256, 0)], false).unwrap().into(), run.into()];
        Frame::new(w, h, Some(paper), Some(PaperMask::new(vec![placed(2, 0, 0)], 0.25).unwrap()), runs).unwrap()
    };
    let paint = |f: &Frame| {
        let target = target_texture(&gpu, w, h, wgpu::TextureFormat::Rgba8Unorm).unwrap();
        let mut c = Compositor::new(&gpu, wgpu::TextureFormat::Rgba8Unorm).unwrap();
        c.draw(&gpu, &tiles.atlas, &[&eraser], f, &target).unwrap();
        read_back(&gpu, target.texture()).unwrap()
    };
    let cov = eraser.reference().unwrap();
    // The run below alone, and with the target's own layer untouched (an Add run of an empty
    // stroke is its own tiles).
    let bare = paint(
        &Frame::new(w, h, Some(paper), None, vec![StaticRun::new(RunKind::Static, vec![placed(0, 0, 0), placed(0, 256, 0)], false).unwrap().into()]).unwrap(),
    );
    for masked in [false, true] {
        let f = frame(Mode::Remove, masked);
        let got = paint(&f);
        let want = reference(&f, &tiles.cpu, &[&eraser]).unwrap();
        for y in 0..h {
            for x in 0..w {
                let (g, r) = (at(&got, x, y), at(&want, x, y));
                let c = cov[(y * w + x) as usize];
                // At the outline, one sample within f32 of it.
                let slack = if c == 0 || c == 255 { 1 } else { 30 };
                assert!((0..4).all(|i| g[i].abs_diff(r[i]) <= slack), "({x}, {y}) masked {masked}: {g:?} against {r:?}");
                if c == 255 || !(20..240).contains(&x) {
                    // Erased (or never there): the run below shows as it is, never erased itself.
                    assert!((0..4).all(|i| g[i].abs_diff(at(&bare, x, y)[i]) <= 1), "({x}, {y}): the eraser reaches below the target's own layer");
                } else if c == 0 && (!masked || x < 150) {
                    let want = blend(at(&tiles.cpu[&key(1)], x - 20, y), at(&bare, x, y));
                    assert!((0..4).all(|i| g[i].abs_diff(want[i]) <= 1), "({x}, {y}): the own layer is not there where nothing is erased");
                }
            }
        }
    }
    // Adding draws the own layer and the stroke's colour over it.
    let f = frame(Mode::Add, false);
    let (got, want) = (paint(&f), reference(&f, &tiles.cpu, &[&eraser]).unwrap());
    let worst = (0..w * h).map(|i| (0..4).map(|k| at(&got, i % w, i / w)[k].abs_diff(at(&want, i % w, i / w)[k])).max().unwrap()).filter(|d| *d > 1).count();
    assert!(worst * 50 <= (w * h) as usize, "{worst} pixels of the adding run differ from the reference");
}

/// `reference` (the frame's and an overlay's own) supports capsule overlays only: a lattice
/// target and a capsule holding an area fill are refused `Unsupported`, theirs being the
/// lattice and area references.
#[test]
fn gpu_reference_refuses_lattice_and_area_fill_overlays() {
    let Some(gpu) = gpu("gpu_reference_refuses_lattice_and_area_fill_overlays") else { return };
    use fantasymapcraft_gpu::{AreaFill, AreaLevel, FillRule, LatticeLook, LatticeUpdate};
    // A capsule overlay's own reference works.
    let mut capsule = drawn(&gpu, 64, 64, view([0.0, 0.0], 1024.0), &chain(&wavy(8, 0, 0), 8), None);
    assert!(capsule.reference().is_ok(), "a capsule overlay has a reference");
    // The same capsule holding an area fill has none, nor has a frame drawn from it.
    let ring = [[0, 0], [4096, 0], [4096, 4096], [0, 4096]].map(|[x, y]| GridPoint::new(x, y)).to_vec();
    let fill = AreaFill::new(vec![AreaLevel::new(vec![ring], 1.0).unwrap()], FillRule::NonZero).unwrap();
    capsule.update_area_fill(&gpu, Some(fill)).unwrap();
    assert!(matches!(capsule.reference_samples(), Err(GpuError::Unsupported { .. })), "a capsule area fill");
    let frame =
        Frame::new(64, 64, Some([0; 4]), None, vec![TargetRun::new(RunKind::Target(id(1)), Mode::Add, [0, 0, 0, 0xff], false).unwrap().into()]).unwrap();
    assert!(matches!(reference(&frame, &BTreeMap::new(), &[&capsule]), Err(GpuError::Unsupported { .. })), "a frame over a capsule area fill");
    // A lattice target has none either, at either level.
    let recipe = crate::lattice::solid_rough();
    let mut sampler = crate::lattice::sampler(&recipe);
    let look = LatticeLook::new(sampler.look(), crate::lattice::BUDGET).unwrap();
    let (lview, lw, lh) = crate::lattice::wave_view(1.0);
    let mut lattice = WetOverlay::new(&gpu, id(7), lw, lh, lview).unwrap();
    let all = crate::lattice::wave(48);
    let frame = sampler.push(&all[..22], &all[22..40], None).unwrap();
    let dirty = sampler.store_mut().drain_dirty();
    lattice.update_lattice(&gpu, &LatticeUpdate::of_sampler(&look, &sampler, &frame, &dirty)).unwrap();
    assert!(matches!(lattice.reference(), Err(GpuError::Unsupported { .. })), "a lattice overlay");
    let frame =
        Frame::new(lw, lh, Some([0; 4]), None, vec![TargetRun::new(RunKind::Target(id(7)), Mode::Add, [0, 0, 0, 0xff], false).unwrap().into()]).unwrap();
    assert!(matches!(reference(&frame, &BTreeMap::new(), &[&lattice]), Err(GpuError::Unsupported { .. })), "a lattice target");
}
