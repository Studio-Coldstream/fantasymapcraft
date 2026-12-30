//! Architecture §5.3's ordered runs: display-list order kept at every extracted position, a
//! target's surface composed from its own tiles and its pending strokes in admission order, the
//! consequence sets' cross-fade, the run budget and the surfaces' memory.

use fantasymapcraft_base::ObjectId;
use fantasymapcraft_brush::{Chain, ChainVertex};
use fantasymapcraft_brush_model::Mode;
use fantasymapcraft_derive::{Pixels, RunKind};
use fantasymapcraft_geom::GridPoint;
use fantasymapcraft_gpu::{
    Cells, Compositor, ConsequenceRun, Fade, Frame, Gpu, GpuError, MAX_RUNS, MAX_WET, Placed, Run, SetTile, StaticRun, T_FORM_MS, TILE, TargetRun, TileKey,
    Wet, WetOverlay, WetView, read_back, reference, target_texture,
};

use crate::{Tiles, at, gpu, premul, tile};

const PAPER: [u8; 4] = [0xf0, 0xe6, 0xd2, 0xff];

fn id(n: u64) -> ObjectId {
    ObjectId::from_raw(n).unwrap()
}

fn key(surface: u32, col: i32, row: i32) -> TileKey {
    TileKey { surface, col, row }
}

fn placed(key: TileKey, x: i32, y: i32) -> Placed {
    Placed { key, x, y }
}

/// 16 quanta a pixel.
fn view() -> WetView {
    WetView::new([0.0, 0.0], 16.0).unwrap()
}

/// An overlay `n` of `w × h` holding one straight stroke from pixel `a` to pixel `b`, `r` pixels
/// in radius.
fn stroke(gpu: &Gpu, n: u64, w: u32, h: u32, a: [i64; 2], b: [i64; 2], r: f64) -> WetOverlay {
    let v = |p: [i64; 2]| ChainVertex {
        pos: GridPoint::new(p[0] * 16, p[1] * 16),
        u: 0.0,
        t_ms: 0.0,
        pressure: 1.0,
        speed: 0.0,
        size: 1.0,
        load: 1.0,
        roughness: 0.0,
        radius: r * 16.0,
    };
    let mut o = WetOverlay::new(gpu, id(n), w, h, view()).unwrap();
    o.update(gpu, &Chain { vertices: vec![v(a), v(b)], stable_segments: 1 }, fantasymapcraft_base::Mu(1.0 / 64.0), None).unwrap();
    o
}

/// `frame` drawn by a fresh compositor from `tiles` and `wet`, read back.
fn paint(gpu: &Gpu, tiles: &Tiles, wet: &[&WetOverlay], frame: &Frame) -> Pixels {
    let target = target_texture(gpu, frame.width(), frame.height(), wgpu::TextureFormat::Rgba8Unorm).unwrap();
    let mut c = Compositor::new(gpu, wgpu::TextureFormat::Rgba8Unorm).unwrap();
    c.draw(gpu, &tiles.atlas, wet, frame, &target).unwrap();
    read_back(gpu, target.texture()).unwrap()
}

/// Asserts the GPU's picture of `frame` is the reference's: within 1 a channel, or 30 on a pixel
/// some stroke's outline crosses (one sample within `f32` of it).
fn matches(gpu: &Gpu, tiles: &Tiles, wet: &[&WetOverlay], frame: &Frame) -> Pixels {
    let got = paint(gpu, tiles, wet, frame);
    let want = reference(frame, &tiles.cpu, wet).unwrap();
    let covs: Vec<Vec<u8>> = wet.iter().map(|o| o.reference().unwrap()).collect();
    for y in 0..frame.height() {
        for x in 0..frame.width() {
            let i = (y * frame.width() + x) as usize;
            let edge = covs.iter().any(|c| c[i] != 0 && c[i] != 255);
            let slack = if edge { 30 } else { 1 };
            let (g, r) = (at(&got, x, y), at(&want, x, y));
            assert!((0..4).all(|k| g[k].abs_diff(r[k]) <= slack), "({x}, {y}): {g:?} against the reference's {r:?}");
        }
    }
    got
}

/// `src` (premultiplied) over `dst`, in 8 bits.
fn over(src: [u8; 4], dst: [u8; 4]) -> [u8; 4] {
    std::array::from_fn(|i| {
        let (s, d, a) = (f32::from(src[i]) / 255.0, f32::from(dst[i]) / 255.0, f32::from(src[3]) / 255.0);
        ((s + d * (1.0 - a)) * 255.0).round() as u8
    })
}

fn near(a: [u8; 4], b: [u8; 4], by: u8) -> bool {
    (0..4).all(|i| a[i].abs_diff(b[i]) <= by)
}

#[test]
fn gpu_display_list_order_is_kept_at_every_extracted_position() {
    let Some(gpu) = gpu("gpu_display_list_order_is_kept_at_every_extracted_position") else { return };
    let (w, h) = (320, 160);
    // Target X: a stroke along y = 60. U: an unrelated item over the middle. C: X's consequence (a
    // band over y 40..90), at its own position.
    let x_stroke = stroke(&gpu, 1, w, h, [20, 60], [300, 60], 12.0);
    let below = tile(TILE, h, |x, y| premul([(x * 3) as u8, (y * 5) as u8, 0x60], 0x90));
    let unrelated = tile(120, h, |_, _| premul([0x20, 0x90, 0x30], 0xa0));
    let line = tile(TILE, h, |_, y| if (40..90).contains(&y) { premul([0x10, 0x30, 0xb0], 0x80) } else { [0; 4] });
    let tiles = Tiles::new(&gpu, vec![(key(0, 0, 0), below.clone()), (key(0, 1, 0), below), (key(1, 0, 0), unrelated), (key(2, 0, 0), line)]);
    let ink = premul([0x6a, 0x20, 0x10], 0xff);
    let runs = |unrelated_first: bool| {
        let bottom: Run = StaticRun::new(RunKind::Static, vec![placed(key(0, 0, 0), 0, 0), placed(key(0, 1, 0), 256, 0)], false).unwrap().into();
        let target: Run = TargetRun::new(RunKind::Target(id(1)), Mode::Add, ink, false).unwrap().into();
        let u: Run = StaticRun::new(RunKind::Static, vec![placed(key(1, 0, 0), 100, 0)], false).unwrap().into();
        let c: Run = ConsequenceRun::new([0, 0], Vec::new(), vec![SetTile { col: 0, row: 0, key: key(2, 0, 0) }], 1.0, false).unwrap().into();
        let mut v = vec![bottom, target];
        v.extend(if unrelated_first { [u, c] } else { [c, u] });
        v
    };
    let between = Frame::new(w, h, Some(PAPER), None, runs(true)).unwrap();
    let swapped = Frame::new(w, h, Some(PAPER), None, runs(false)).unwrap();
    let got = matches(&gpu, &tiles, &[&x_stroke], &between);
    let other = matches(&gpu, &tiles, &[&x_stroke], &swapped);
    // Where all three lie, the unrelated item is over the stroke and under its consequence.
    let (x, y) = (150, 60);
    assert_eq!(x_stroke.reference().unwrap()[(y * w + x) as usize], 255);
    let bottom = at(&tiles.cpu[&key(0, 0, 0)], x, y);
    let want = over(at(&tiles.cpu[&key(2, 0, 0)], x, y), over(at(&tiles.cpu[&key(1, 0, 0)], x - 100, y), over(ink, over(bottom, PAPER))));
    assert!(near(at(&got, x, y), want, 2), "{:?} against {want:?}", at(&got, x, y));
    assert_ne!(at(&got, x, y), at(&other, x, y), "the order of the runs above the target shows");
}

#[test]
fn gpu_pending_strokes_compose_from_the_newest_dry_tile_and_a_remove_erases_only_the_targets_ink() {
    let Some(gpu) = gpu("gpu_pending_strokes_compose_from_the_newest_dry_tile_and_a_remove_erases_only_the_targets_ink") else { return };
    let (w, h) = (512, 128);
    // Two cells. Another object's ink below everything; the target's own tiles: a wash in each cell.
    // The right cell's tile is newer: it already holds stroke A, dry.
    let below = tile(TILE, h, |x, y| premul([(x * 3) as u8, (y * 5) as u8, 0x60], 0x90));
    let wash = tile(TILE, h, |x, _| premul([0x60, 0x40, (x / 2) as u8], 0xa0));
    let tiles = Tiles::new(&gpu, vec![(key(0, 0, 0), below.clone()), (key(0, 1, 0), below), (key(1, 0, 0), wash.clone()), (key(1, 1, 0), wash)]);
    // A adds along y = 60 across both cells; B, after it, erases along y = 60 from x = 80 to 430,
    // wider than A; C, in another frame, holds the target's whole surface (a land stroke).
    let a = stroke(&gpu, 10, w, h, [10, 60], [500, 60], 5.0);
    let b = stroke(&gpu, 11, w, h, [80, 60], [430, 60], 12.0);
    let c = stroke(&gpu, 12, w, h, [40, 20], [470, 20], 6.0);
    let ink_a = premul([0x90, 0x20, 0x10], 0x90);
    let bottom: Run = StaticRun::new(RunKind::Static, vec![placed(key(0, 0, 0), 0, 0), placed(key(0, 1, 0), 256, 0)], false).unwrap().into();
    let own = vec![placed(key(1, 0, 0), 0, 0), placed(key(1, 1, 0), 256, 0)];
    let mut cells = Cells::new([0, 0]);
    cells.set(0, 0, 0);
    cells.set(1, 0, 1);
    let wet = vec![Wet::new(id(10), Mode::Add, ink_a).unwrap(), Wet::new(id(11), Mode::Remove, [0; 4]).unwrap()];
    let run = TargetRun::pending(RunKind::Target(id(1)), false, wet).unwrap().with_own(own.clone()).with_cells(cells).unwrap();
    let frame = Frame::new(w, h, Some(PAPER), None, vec![bottom.clone(), run.into()]).unwrap();
    let got = matches(&gpu, &tiles, &[&a, &b], &frame);
    let bare = paint(&gpu, &tiles, &[], &Frame::new(w, h, Some(PAPER), None, vec![bottom.clone()]).unwrap());
    let with_own = |x: u32, y: u32| over(at(&tiles.cpu[&key(1, 0, 0)], x % TILE, y), at(&bare, x, y));
    // Left cell, beyond B: A drawn once over the own tile.
    assert!(near(at(&got, 30, 60), over(ink_a, with_own(30, 60)), 1), "A over the left cell's own tile");
    // Under B: A's pending ink and the own tile erased, the other object's ink below untouched.
    for x in [150, 400] {
        assert!(near(at(&got, x, 60), at(&bare, x, 60), 1), "({x}, 60): B erases the target's ink only");
    }
    // Right cell, beyond B: its own tile already holds A, so A is not drawn again.
    assert!(near(at(&got, 470, 60), with_own(470, 60), 1), "the right cell starts from its newer tile");
    // Away from the strokes, the own tiles as they are.
    assert!(near(at(&got, 300, 110), with_own(300, 110), 1));

    // A whole contribution starts every cell that takes it: the own tile and A are left out there.
    let mut cells = Cells::new([0, 0]);
    cells.set(1, 0, 2);
    let wet = vec![Wet::new(id(10), Mode::Add, ink_a).unwrap(), Wet::new(id(12), Mode::Add, premul([0x30, 0x50, 0x20], 0xff)).unwrap().whole()];
    let run = TargetRun::pending(RunKind::Target(id(1)), false, wet).unwrap().with_own(own).with_cells(cells).unwrap();
    let frame = Frame::new(w, h, Some(PAPER), None, vec![bottom, run.into()]).unwrap();
    let got = matches(&gpu, &tiles, &[&a, &c], &frame);
    assert!(near(at(&got, 100, 60), at(&bare, 100, 60), 1), "left cell: neither the own tile nor A under a whole contribution");
    assert!(near(at(&got, 100, 20), over(premul([0x30, 0x50, 0x20], 0xff), at(&bare, 100, 20)), 1), "left cell: the whole contribution itself");
    assert!(near(at(&got, 300, 110), with_own(300, 110), 1), "right cell, past it: its own tile");
}

/// Consequence sets beneath a target's own tiles (the canvas's live coast, R5 CO1b B2 step 5b)
/// are part of its surface: an erasing stroke erases them with its own ink, an adding one covers
/// them, and elsewhere they show under the own tiles at their weights, as the reference draws them.
#[test]
fn gpu_consequence_sets_beneath_a_target_are_erased_and_covered_by_its_strokes() {
    let Some(gpu) = gpu("gpu_consequence_sets_beneath_a_target_are_erased_and_covered_by_its_strokes") else { return };
    let (w, h) = (512, 128);
    let below = tile(TILE, h, |_, _| premul([0x20, 0x40, 0x60], 0xff));
    // The target's own tile: land in the top half only. The sets: a line at y = 60 to 63 (old)
    // and at y = 90 to 93 (new), across both cells.
    let land = tile(TILE, h, |_, y| if y < 40 { premul([0xc0, 0xa0, 0x60], 0xff) } else { [0; 4] });
    let line = |y0: u32| move |_: u32, y: u32| if (y0..y0 + 4).contains(&y) { premul([0x10, 0x30, 0x30], 0xc0) } else { [0; 4] };
    let tiles = Tiles::new(
        &gpu,
        vec![
            (key(0, 0, 0), below.clone()),
            (key(0, 1, 0), below),
            (key(1, 0, 0), land.clone()),
            (key(1, 1, 0), land),
            (key(2, 0, 0), tile(TILE, h, line(60))),
            (key(2, 1, 0), tile(TILE, h, line(60))),
            (key(3, 0, 0), tile(TILE, h, line(90))),
            (key(3, 1, 0), tile(TILE, h, line(90))),
        ],
    );
    let bottom: Run = StaticRun::new(RunKind::Static, vec![placed(key(0, 0, 0), 0, 0), placed(key(0, 1, 0), 256, 0)], false).unwrap().into();
    let own = vec![placed(key(1, 0, 0), 0, 0), placed(key(1, 1, 0), 256, 0)];
    let set = |s| (0..2).map(|col| SetTile { col, row: 0, key: key(s, col, 0) }).collect::<Vec<_>>();
    // An erasing stroke across the old line in the left cell, an adding one over it in the right.
    let erase = stroke(&gpu, 10, w, h, [20, 62], [220, 62], 10.0);
    let add = stroke(&gpu, 11, w, h, [290, 62], [490, 62], 10.0);
    let ink = premul([0xc0, 0xa0, 0x60], 0xff);
    let wet = vec![Wet::new(id(10), Mode::Remove, [0; 4]).unwrap(), Wet::new(id(11), Mode::Add, ink).unwrap()];
    let sets = ConsequenceRun::mixed([0, 0], vec![(set(2), 0.5), (set(3), 0.5)], false).unwrap();
    let run = TargetRun::pending(RunKind::Target(id(1)), false, wet.clone()).unwrap().with_own(own.clone()).with_beneath(sets).unwrap();
    let frame = Frame::new(w, h, Some(PAPER), None, vec![bottom.clone(), run.into()]).unwrap();
    let got = matches(&gpu, &tiles, &[&erase, &add], &frame);
    let bare = paint(&gpu, &tiles, &[], &Frame::new(w, h, Some(PAPER), None, vec![bottom.clone()]).unwrap());
    // Under the erasing stroke: what lies below the target, the old line gone with it.
    assert!(near(at(&got, 120, 62), at(&bare, 120, 62), 1), "the erasing stroke erases the sets beneath");
    // Under the adding stroke: the stroke's ink, the old line covered.
    assert!(near(at(&got, 390, 62), over(ink, at(&bare, 390, 62)), 1), "the adding stroke covers them");
    // Away from the strokes, both sets at half weight show over what is below.
    assert!(at(&got, 120, 91) != at(&bare, 120, 91) && at(&got, 390, 91) != at(&bare, 390, 91), "the new line shows away from the strokes");
    // Under the own tile's land, the sets beneath do not show.
    assert!(near(at(&got, 120, 20), over(ink, at(&bare, 120, 20)), 1), "the own tile covers the sets");
    // A whole contribution cannot have sets beneath it.
    let whole = vec![Wet::new(id(11), Mode::Add, ink).unwrap().whole()];
    let sets = ConsequenceRun::mixed([0, 0], vec![(set(3), 1.0)], false).unwrap();
    assert!(TargetRun::pending(RunKind::Target(id(1)), false, whole).unwrap().with_beneath(sets).is_err());
}

/// Decision C9: a target run in a translucent layer is composed whole (its own tile and its wet
/// stroke at full opacity) and drawn at the layer's opacity once, as `render` draws the layer: so
/// the wet stroke over the target's own ink is the colour the dry layer will have, not the stroke
/// at full strength over the translucent layer (which would jump at commit).
#[test]
fn gpu_a_target_run_in_a_translucent_layer_is_drawn_at_its_opacity_once() {
    let Some(gpu) = gpu("gpu_a_target_run_in_a_translucent_layer_is_drawn_at_its_opacity_once") else { return };
    let (w, h) = (256, 128);
    let below = tile(TILE, h, |x, y| premul([(x * 3) as u8, (y * 5) as u8, 0x60], 0xff));
    let own = tile(TILE, h, |_, _| premul([0x30, 0x70, 0x20], 0xff));
    let tiles = Tiles::new(&gpu, vec![(key(0, 0, 0), below), (key(1, 0, 0), own)]);
    let a = stroke(&gpu, 10, w, h, [10, 60], [240, 60], 8.0);
    let ink = premul([0x90, 0x20, 0x10], 0xff);
    let bottom: Run = StaticRun::new(RunKind::Static, vec![placed(key(0, 0, 0), 0, 0)], false).unwrap().into();
    let frame = |opacity: f32| {
        let run = TargetRun::pending(RunKind::Target(id(1)), false, vec![Wet::new(id(10), Mode::Add, ink).unwrap()])
            .unwrap()
            .with_own(vec![placed(key(1, 0, 0), 0, 0)])
            .with_opacity(opacity)
            .unwrap();
        Frame::new(w, h, Some(PAPER), None, vec![bottom.clone(), run.into()]).unwrap()
    };
    let half = matches(&gpu, &tiles, &[&a], &frame(0.5));
    let full = matches(&gpu, &tiles, &[&a], &frame(1.0));
    let bare = paint(&gpu, &tiles, &[], &Frame::new(w, h, Some(PAPER), None, vec![bottom.clone()]).unwrap());
    let scaled = |c: [u8; 4], f: f32| c.map(|v| (f32::from(v) * f).round() as u8);
    // On the stroke: the stroke over the own tile, then the whole at half, over what is below.
    let (x, y) = (120, 60);
    let whole = over(ink, at(&tiles.cpu[&key(1, 0, 0)], x, y));
    assert!(near(at(&half, x, y), over(scaled(whole, 0.5), at(&bare, x, y)), 2), "{:?}: the composed layer at half", at(&half, x, y));
    let jumping = over(ink, over(scaled(at(&tiles.cpu[&key(1, 0, 0)], x, y), 0.5), at(&bare, x, y)));
    assert!(!near(at(&half, x, y), jumping, 8), "not the stroke at full over the translucent layer");
    // Off the stroke: the own tile at half; and at opacity 1 the run as before.
    assert!(near(at(&half, 120, 110), over(scaled(at(&tiles.cpu[&key(1, 0, 0)], 120, 110), 0.5), at(&bare, 120, 110)), 2));
    assert!(near(at(&full, x, y), over(whole, at(&bare, x, y)), 1));
    assert!(TargetRun::new(RunKind::Target(id(1)), Mode::Add, ink, false).unwrap().with_opacity(1.5).is_err(), "an opacity past 1 is refused");
    // A static run of the layer's tiles at the same opacity (the layer at rest, or simplified).
    let layer = StaticRun::new(RunKind::Static, vec![placed(key(1, 0, 0), 0, 0)], false).unwrap().with_opacity(0.5).unwrap();
    let rest = matches(&gpu, &tiles, &[], &Frame::new(w, h, Some(PAPER), None, vec![bottom, layer.into()]).unwrap());
    assert!(near(at(&rest, x, y), over(scaled(at(&tiles.cpu[&key(1, 0, 0)], x, y), 0.5), at(&bare, x, y)), 2), "a static run at half");
    assert!(StaticRun::new(RunKind::Static, Vec::new(), false).unwrap().with_opacity(-0.1).is_err());
}

#[test]
fn gpu_a_consequence_set_fades_in_whole_and_its_line_is_continuous_across_tile_borders() {
    let Some(gpu) = gpu("gpu_a_consequence_set_fades_in_whole_and_its_line_is_continuous_across_tile_borders") else { return };
    let (w, h) = (512, 200);
    // A water line crossing the tile border at x = 256: at y 100..103 in the set shown, at y
    // 110..113 in the one fading in, each cut into the two cells' tiles.
    let line = |y0: u32| move |_: u32, y: u32| if (y0..y0 + 3).contains(&y) { premul([0x30, 0x60, 0x70], 0xc0) } else { [0; 4] };
    let tiles = Tiles::new(
        &gpu,
        vec![
            (key(0, 0, 0), tile(TILE, h, line(100))),
            (key(0, 1, 0), tile(TILE, h, line(100))),
            (key(1, 0, 0), tile(TILE, h, line(110))),
            (key(1, 1, 0), tile(TILE, h, line(110))),
        ],
    );
    let set = |s| (0..2).map(|col| SetTile { col, row: 0, key: key(s, col, 0) }).collect::<Vec<_>>();
    let frame = |mix| Frame::new(w, h, Some(PAPER), None, vec![ConsequenceRun::new([0, 0], set(0), set(1), mix, false).unwrap().into()]).unwrap();
    let alone = |s| {
        let placed = (0..2).map(|col| placed(key(s, col, 0), col * TILE as i32, 0)).collect();
        paint(&gpu, &tiles, &[], &Frame::new(w, h, Some(PAPER), None, vec![StaticRun::new(RunKind::Static, placed, false).unwrap().into()]).unwrap())
    };
    let (old, new) = (alone(0), alone(1));
    let mut fade = Fade::new(T_FORM_MS).unwrap();
    fade.publish(1000.0, true).unwrap();
    for now in [1000.0, 1000.0 + T_FORM_MS * 0.3, 1000.0 + T_FORM_MS * 0.6, 1000.0 + T_FORM_MS * 2.0] {
        let mix = fade.mix(now);
        let got = matches(&gpu, &tiles, &[], &frame(mix));
        // The same set on both sides of the border, in every frame.
        for y in 0..h {
            assert_eq!(at(&got, 255, y), at(&got, 256, y), "mix {mix}: the line steps at the tile border at y = {y}");
        }
        let (a, b, g) = (at(&old, 10, 101), at(&new, 10, 111), (at(&got, 10, 101), at(&got, 10, 111)));
        if mix == 0.0 {
            assert!(near(g.0, a, 1) && near(g.1, PAPER, 1), "before the fade, the set shown");
        } else if mix == 1.0 {
            assert!(near(g.0, PAPER, 1) && near(g.1, b, 1), "after it, the new set");
        } else {
            assert!(g.0 != a && g.0 != PAPER && g.1 != b && g.1 != PAPER, "mix {mix}: both lines part of the way");
        }
    }
}

/// What a fade shows at `now`, of sets whose value at a pixel is `values` (oldest first, the
/// incoming one last).
fn shown(fade: &Fade, now: f64, values: &[f32]) -> f32 {
    let (out, incoming) = fade.weights(now);
    out.iter().zip(values).map(|(w, v)| w * v).sum::<f32>() + incoming * values[out.len()]
}

#[test]
fn a_fade_rises_over_t_form_retargets_from_the_displayed_picture_and_is_instant_with_reduced_motion() {
    let mut fade = Fade::new(T_FORM_MS).unwrap();
    assert_eq!(fade.mix(0.0), 1.0, "no fade: the set shown");
    // The first set fades in from nothing.
    fade.publish(0.0, false).unwrap();
    assert!(fade.fading(1.0) && fade.outgoing() == 0 && fade.mix(T_FORM_MS * 0.5) == 0.5, "the first set fades in from transparent");
    fade.finish();
    fade.publish(100.0, true).unwrap();
    let (a, b) = (fade.mix(100.0 + T_FORM_MS * 0.25), fade.mix(100.0 + T_FORM_MS * 0.5));
    assert!(0.0 < a && a < b && b < 1.0 && fade.fading(100.0 + T_FORM_MS * 0.5));
    // A set arriving mid-fade restarts the fade from the picture displayed: at the moment of the
    // retarget, every pixel shows what it showed, whatever the three sets hold there.
    let t = 100.0 + T_FORM_MS * 0.75;
    let sets = [[1.0, 0.0, 0.3], [0.0, 1.0, 0.9], [0.5, 0.2, 0.0]];
    let before: Vec<f32> = sets.iter().map(|v| shown(&fade, t, &v[..2])).collect();
    fade.publish(t, true).unwrap();
    assert_eq!(fade.outgoing(), 2);
    for (v, b) in sets.iter().zip(&before) {
        assert!((shown(&fade, t, v) - b).abs() < 1e-6, "the retarget jumped from {b} to {}", shown(&fade, t, v));
        assert!((shown(&fade, t + T_FORM_MS, v) - v[2]).abs() < 1e-6, "and ends on the new set");
    }
    assert!(fade.fading(t + T_FORM_MS * 0.9) && !fade.fading(t + T_FORM_MS), "a full T_form from the retarget");
    // At most MAX_SETS sets: past them a set waits for the fade to finish.
    fade.publish(t + 1.0, true).unwrap();
    assert!(!fade.can_publish(t + 2.0) && fade.publish(t + 2.0, true).is_err());
    assert!(fade.can_publish(t + 1.0 + T_FORM_MS));
    let mut instant = Fade::new(0.0).unwrap();
    instant.publish(5.0, true).unwrap();
    assert_eq!(instant.mix(5.0), 1.0, "reduced motion: at once");
    for bad in [-1.0, f64::NAN, f64::INFINITY, fantasymapcraft_gpu::MAX_FORM_MS + 1.0] {
        assert!(Fade::new(bad).is_err(), "{bad}");
    }
}

/// B.3a.3 on the GPU: a set retargeted mid-fade leaves the picture as it was at that moment, then
/// moves to the new set.
#[test]
fn gpu_a_consequence_set_retargeted_mid_fade_does_not_jump() {
    let Some(gpu) = gpu("gpu_a_consequence_set_retargeted_mid_fade_does_not_jump") else { return };
    let (w, h) = (256, 160);
    let line = |y0: u32| move |_: u32, y: u32| if (y0..y0 + 3).contains(&y) { premul([0x30, 0x60, 0x70], 0xc0) } else { [0; 4] };
    let tiles = Tiles::new(&gpu, (0..3).map(|i| (key(i, 0, 0), tile(TILE, h, line(40 + 30 * i)))).collect());
    let set = |i| vec![SetTile { col: 0, row: 0, key: key(i, 0, 0) }];
    let frame = |fade: &Fade, now: f64, held: &[u32]| {
        let (out, incoming) = fade.weights(now);
        let mut sets: Vec<(Vec<SetTile>, f32)> = out.iter().zip(held).map(|(wt, i)| (set(*i), *wt)).collect();
        sets.push((set(held[out.len()]), incoming));
        Frame::new(w, h, Some(PAPER), None, vec![ConsequenceRun::mixed([0, 0], sets, false).unwrap().into()]).unwrap()
    };
    let mut fade = Fade::new(T_FORM_MS).unwrap();
    fade.publish(0.0, true).unwrap();
    let t = T_FORM_MS * 0.6;
    let before = matches(&gpu, &tiles, &[], &frame(&fade, t, &[0, 1]));
    fade.publish(t, true).unwrap();
    let after = matches(&gpu, &tiles, &[], &frame(&fade, t, &[0, 1, 2]));
    let worst = before.rgba().iter().zip(after.rgba()).map(|(a, b)| a.abs_diff(*b)).max().unwrap();
    assert!(worst <= 1, "the retarget changed a pixel by {worst}");
    let later = matches(&gpu, &tiles, &[], &frame(&fade, t + T_FORM_MS * 0.5, &[0, 1, 2]));
    assert!(at(&later, 10, 101) != at(&before, 10, 101), "then the new set comes in");
    let done = matches(&gpu, &tiles, &[], &frame(&fade, t + T_FORM_MS, &[0, 1, 2]));
    assert!(near(at(&done, 10, 41), PAPER, 1) && near(at(&done, 10, 71), PAPER, 1) && !near(at(&done, 10, 101), PAPER, 1));
}

/// Several frames encoded before one submission, of different sizes: the surfaces the first lets
/// go stay charged until the GPU has done that work, so together they cannot pass the budget.
#[test]
fn gpu_surfaces_let_go_before_a_submission_stay_charged_until_the_gpu_is_done() {
    let Some(gpu) = gpu("gpu_surfaces_let_go_before_a_submission_stay_charged_until_the_gpu_is_done") else { return };
    let tiles = Tiles::new(&gpu, vec![(key(0, 0, 0), tile(64, 64, |_, _| premul([0x40, 0x40, 0x40], 0x80)))]);
    let run = || -> Run { ConsequenceRun::new([0, 0], Vec::new(), vec![SetTile { col: 0, row: 0, key: key(0, 0, 0) }], 1.0, false).unwrap().into() };
    let frame = |w, h| Frame::new(w, h, Some(PAPER), None, vec![run(), run()]).unwrap();
    let mut c = Compositor::new(&gpu, wgpu::TextureFormat::Rgba8Unorm).unwrap();
    // Room for one frame's two surfaces of 256 × 128 (and its paper mask), not for two frames'.
    let one = 2 * 4 * 256 * 128;
    c.set_surface_budget(one + 2 * 256 * 128);
    let wide = target_texture(&gpu, 256, 128, wgpu::TextureFormat::Rgba8Unorm).unwrap();
    let tall = target_texture(&gpu, 128, 256, wgpu::TextureFormat::Rgba8Unorm).unwrap();
    let mut encoder = gpu.device().create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
    c.encode(&gpu, &mut encoder, &tiles.atlas, &[], &frame(256, 128), &wide).unwrap();
    let refused = c.encode(&gpu, &mut encoder, &tiles.atlas, &[], &frame(128, 256), &tall);
    assert!(matches!(refused, Err(GpuError::OverBudget { .. })), "a second size before the submission passed the budget: {refused:?}");
    assert_eq!(c.surface_bytes(), one, "the refusal made and let go nothing");
    gpu.queue().submit([encoder.finish()]);
    c.submitted(&gpu);
    c.settle(&gpu).unwrap();
    // Once the GPU has done the first frame, nothing reads its surfaces: the second size fits, the
    // first's let go at once.
    let mut encoder = gpu.device().create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
    c.encode(&gpu, &mut encoder, &tiles.atlas, &[], &frame(128, 256), &tall).unwrap();
    assert_eq!(c.surface_bytes(), one);
    // Submitted but not yet waited for, a frame of fewer surfaces keeps the others charged until
    // the GPU is done.
    gpu.queue().submit([encoder.finish()]);
    c.submitted(&gpu);
    let mut encoder = gpu.device().create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
    c.encode(&gpu, &mut encoder, &tiles.atlas, &[], &Frame::new(128, 256, Some(PAPER), None, vec![run()]).unwrap(), &tall).unwrap();
    gpu.queue().submit([encoder.finish()]);
    c.submitted(&gpu);
    c.settle(&gpu).unwrap();
    // The callbacks have run: a frame now sees them released.
    let mut encoder = gpu.device().create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
    c.encode(&gpu, &mut encoder, &tiles.atlas, &[], &Frame::new(128, 256, Some(PAPER), None, vec![run()]).unwrap(), &tall).unwrap();
    gpu.queue().submit([encoder.finish()]);
    c.submitted(&gpu);
    assert_eq!(c.surface_bytes(), one / 2, "released once the GPU is done");
}

#[test]
fn gpu_past_the_run_budget_the_runs_are_combined_in_exact_order_and_said() {
    let Some(gpu) = gpu("gpu_past_the_run_budget_the_runs_are_combined_in_exact_order_and_said") else { return };
    let (w, h) = (256, 64);
    // 40 translucent bars, each a run of its own, overlapping their neighbours.
    let bars: Vec<(TileKey, Pixels)> =
        (0..40u32).map(|i| (key(i, 0, 0), tile(40, h, move |_, y| premul([(i * 6) as u8, (y * 3) as u8, 0x80], 0x70)))).collect();
    let cpu: std::collections::BTreeMap<TileKey, Pixels> = bars.iter().cloned().collect();
    let run = |i: u32| -> Run { StaticRun::new(RunKind::Static, vec![placed(key(i, 0, 0), (i * 5) as i32, 0)], false).unwrap().into() };
    assert!(matches!(Frame::new(w, h, Some(PAPER), None, (0..40).map(run).collect()), Err(GpuError::TooMany { .. })));
    // The host keeps the lowest 31 runs and draws the rest on the CPU, in order, as one combined
    // run (here the reference of those runs alone, over nothing).
    let keep = MAX_RUNS - 1;
    let upper = reference(&Frame::new(w, h, None, None, (keep..40).map(run).collect()).unwrap(), &cpu, &[]).unwrap();
    let mut all_tiles = bars;
    all_tiles.push((key(100, 0, 0), upper));
    let tiles = Tiles::new(&gpu, all_tiles);
    let mut runs: Vec<Run> = (0..keep).map(run).collect();
    runs.push(StaticRun::new(RunKind::Combined, vec![placed(key(100, 0, 0), 0, 0)], false).unwrap().into());
    let combined = Frame::new(w, h, Some(PAPER), None, runs).unwrap();
    assert!(combined.simplified(), "a combined frame says so");
    assert!(!Frame::new(w, h, Some(PAPER), None, (0..keep).map(run).collect()).unwrap().simplified());
    let got = paint(&gpu, &tiles, &[], &combined);
    // The order is exact: the picture of every run drawn one by one, in order, to the rounding of
    // drawing the upper runs together first.
    let mut one_by_one = reference(&Frame::new(w, h, Some(PAPER), None, (0..keep).map(run).collect()).unwrap(), &cpu, &[]).unwrap().rgba().to_vec();
    for i in keep..40 {
        let t = &cpu[&key(i, 0, 0)];
        for y in 0..h {
            for x in (0..40).filter(|x| i * 5 + x < w) {
                let at_px = (y as usize * w as usize + (i * 5 + x) as usize) * 4;
                let d: [u8; 4] = one_by_one[at_px..at_px + 4].try_into().unwrap();
                one_by_one[at_px..at_px + 4].copy_from_slice(&over(at(t, x, y), d));
            }
        }
    }
    let worst = got.rgba().iter().zip(&one_by_one).map(|(a, b)| a.abs_diff(*b)).max().unwrap();
    assert!(worst <= 2, "the combined run differs from the runs drawn one by one by {worst}");
}

#[test]
fn gpu_pending_surfaces_are_counted_for_the_ledger_and_bounded() {
    let Some(gpu) = gpu("gpu_pending_surfaces_are_counted_for_the_ledger_and_bounded") else { return };
    let (w, h) = (200, 100);
    let o = stroke(&gpu, 1, w, h, [10, 50], [190, 50], 6.0);
    let tiles = Tiles::new(&gpu, vec![(key(0, 0, 0), tile(w, h, |_, _| premul([0x40, 0x40, 0x40], 0x80)))]);
    let statics: Run = StaticRun::new(RunKind::Static, vec![placed(key(0, 0, 0), 0, 0)], false).unwrap().into();
    let target = |n| -> Run { TargetRun::new(RunKind::Target(id(n)), Mode::Add, [0, 0, 0, 0xff], false).unwrap().into() };
    let line: Run = ConsequenceRun::new([0, 0], Vec::new(), vec![SetTile { col: 0, row: 0, key: key(0, 0, 0) }], 1.0, false).unwrap().into();
    let target_texture = target_texture(&gpu, w, h, wgpu::TextureFormat::Rgba8Unorm).unwrap();
    let mut c = Compositor::new(&gpu, wgpu::TextureFormat::Rgba8Unorm).unwrap();
    let draw = |c: &mut Compositor, runs: Vec<Run>| c.draw(&gpu, &tiles.atlas, &[&o], &Frame::new(w, h, Some(PAPER), None, runs).unwrap(), &target_texture);
    draw(&mut c, vec![statics.clone()]).unwrap();
    assert_eq!(c.surface_bytes(), 0, "at rest, no pending surface");
    draw(&mut c, vec![statics.clone(), target(1), line.clone()]).unwrap();
    let two = c.surface_bytes();
    assert_eq!(two, 2 * 4 * u64::from(w * h), "a target and a consequence run: two surfaces of the view, what they hold");
    // Past the budget: refused before anything is made, and the charge is what it was.
    c.set_surface_budget(two + 1);
    assert!(matches!(draw(&mut c, vec![statics.clone(), target(1), line.clone(), line.clone()]), Err(GpuError::OverBudget { .. })));
    assert_eq!(c.surface_bytes(), two);
    // A frame with fewer pending runs gives the others back, once the GPU is done with them (and
    // wgpu has run the callback that says so, which `settle` waits for: #221).
    draw(&mut c, vec![statics, target(1)]).unwrap();
    c.settle(&gpu).unwrap();
    assert_eq!(c.surface_bytes(), two / 2);
}

#[test]
fn gpu_retired_surfaces_settle_when_another_thread_holds_the_work_done_callbacks() {
    let Some(gpu) = gpu("gpu_retired_surfaces_settle_when_another_thread_holds_the_work_done_callbacks") else { return };
    let (w, h) = (64, 64);
    let tiles = Tiles::new(&gpu, vec![(key(0, 0, 0), tile(w, h, |_, _| premul([0x40, 0x40, 0x40], 0x80)))]);
    let run = || -> Run { ConsequenceRun::new([0, 0], Vec::new(), vec![SetTile { col: 0, row: 0, key: key(0, 0, 0) }], 1.0, false).unwrap().into() };
    let frame = |n: usize| Frame::new(w, h, Some(PAPER), None, (0..n).map(|_| run()).collect()).unwrap();
    let target_texture = target_texture(&gpu, w, h, wgpu::TextureFormat::Rgba8Unorm).unwrap();
    let one = 4 * u64::from(w * h);
    let mut c = Compositor::new(&gpu, wgpu::TextureFormat::Rgba8Unorm).unwrap();
    // Whether the compositor's callback lands behind ours depends on the other tests' submissions
    // on the shared device (it may go into a later batch, run by another thread at once), so
    // rounds run until a few holds were seen, within a bound, and at least one must be.
    const ROUNDS: u32 = 64;
    const HOLDS: u32 = 4;
    let (mut rounds, mut holds) = (0, 0);
    while rounds < ROUNDS && holds < HOLDS {
        rounds += 1;
        // Two surfaces, then one, encoded before one submission: the second is retired, charged
        // until the GPU has done the first frame.
        let mut encoder = gpu.device().create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        c.encode(&gpu, &mut encoder, &tiles.atlas, &[], &frame(2), &target_texture).unwrap();
        c.encode(&gpu, &mut encoder, &tiles.atlas, &[], &frame(1), &target_texture).unwrap();
        gpu.queue().submit([encoder.finish()]);
        // A callback ahead of the compositor's that holds the thread running it, as another user
        // of the shared device may: wgpu runs the callbacks it collects in order, on the thread
        // whose poll or submission collected them, after that thread's wait has ended.
        let (started, holding) = std::sync::mpsc::channel::<()>();
        let (release, held) = std::sync::mpsc::channel::<()>();
        gpu.queue().on_submitted_work_done(move || {
            let _ = started.send(());
            let _ = held.recv();
        });
        c.submitted(&gpu);
        // This thread neither polls nor submits until the callback has started, so another
        // thread collected it.
        let other = {
            let gpu = gpu.clone();
            std::thread::spawn(move || gpu.device().poll(wgpu::PollType::wait_indefinitely()).map(|_| ()))
        };
        holding.recv().unwrap();
        // The GPU is done and this thread's own wait has returned, yet the compositor's callback
        // has not run: the case #221 read too early. Held by ours, it stays unrun until released.
        gpu.device().poll(wgpu::PollType::wait_indefinitely()).unwrap();
        if c.surface_bytes() > one {
            holds += 1;
        }
        // `settle` must not return while our callback still holds the compositor's. It runs on a
        // thread of its own and the hold is released only once it has ended or a while has passed;
        // a `settle` that ended early reads the held charge and fails. The wait only bounds how
        // long a wrong `settle` is given to show itself: a right one passes whatever its length.
        let (ended, end) = std::sync::mpsc::channel();
        let (settled, device) = (&mut c, &gpu);
        let charged = std::thread::scope(|s| {
            let settling = s.spawn(move || {
                settled.settle(device).unwrap();
                let _ = ended.send(settled.surface_bytes());
            });
            let early = end.recv_timeout(std::time::Duration::from_millis(250)).ok();
            release.send(()).unwrap();
            settling.join().unwrap();
            early.or_else(|| end.recv().ok())
        });
        assert_eq!(charged, Some(one), "settled: only the last frame's surface is charged");
        other.join().unwrap().unwrap();
    }
    eprintln!("callbacks still unrun after this thread's wait in {holds} of {rounds} rounds");
    assert!(holds > 0, "no round held the compositor's callback past this thread's wait in {rounds}: the case was not exercised");
}

#[test]
fn target_and_consequence_runs_refuse_what_they_cannot_draw() {
    let kind = RunKind::Target(id(1));
    let add = |n| Wet::new(id(n), Mode::Add, [0, 0, 0, 0xff]).unwrap();
    assert!(Wet::new(id(1), Mode::Add, [0x90, 0, 0, 0x80]).is_err(), "not premultiplied");
    assert!(matches!(TargetRun::pending(kind, false, (1..=u64::from(MAX_WET) + 1).map(add).collect()), Err(GpuError::TooMany { .. })));
    assert!(TargetRun::pending(kind, false, vec![add(3), add(3)]).is_err(), "one overlay twice");
    assert!(TargetRun::pending(RunKind::Static, false, vec![add(3)]).is_err());
    let mut cells = Cells::new([0, 0]);
    cells.set(0, 0, 2);
    assert!(TargetRun::pending(kind, false, vec![add(3)]).unwrap().with_cells(cells).is_err(), "a first contribution past the run's");
    let t = |col| SetTile { col, row: 0, key: key(0, col, 0) };
    for mix in [f32::NAN, -0.1, 1.5] {
        assert!(ConsequenceRun::new([0, 0], vec![t(0)], vec![t(1)], mix, false).is_err(), "{mix}");
    }
    assert!(ConsequenceRun::mixed([0, 0], vec![(vec![t(0)], 0.7), (vec![t(1)], 0.7)], false).is_err(), "weights past 1");
    assert!(ConsequenceRun::mixed([0, 0], (0..=fantasymapcraft_gpu::MAX_SETS).map(|_| (vec![t(0)], 0.1)).collect(), false).is_err(), "too many sets");
    assert!(ConsequenceRun::new([0, 0], vec![t(0), t(0)], Vec::new(), 0.5, false).is_err(), "two tiles in one cell");
}
