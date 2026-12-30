//! Static runs and the paper mask, against the CPU reference.

use fantasymapcraft_derive::RunKind;
use fantasymapcraft_gpu::{Compositor, Frame, GpuError, PaperMask, Placed, StaticRun, TILE, TileAtlas, TileKey, read_back, reference, target_texture};

use crate::{Tiles, assert_matches_reference, at, draw, gpu, max_diff, premul, tile};

const PAPER: [u8; 4] = [0xf0, 0xe6, 0xd2, 0xff];

fn key(surface: u32, col: i32, row: i32) -> TileKey {
    TileKey { surface, col, row }
}

fn placed(key: TileKey, x: i32, y: i32) -> Placed {
    Placed { key, x, y }
}

/// A translucent pattern that changes in both directions, so a misplaced or misread texel shows.
fn pattern(seed: u32) -> impl Fn(u32, u32) -> [u8; 4] {
    move |x, y| {
        let a = ((x * 7 + y * 13 + seed * 31) % 256) as u8;
        premul([(x * 3 + seed) as u8, (y * 5) as u8, ((x ^ y) + seed * 17) as u8], a)
    }
}

#[test]
fn gpu_static_runs_equal_the_cpu_reference() {
    let Some(gpu) = gpu("gpu_static_runs_equal_the_cpu_reference") else { return };
    // A 600 × 400 canvas: a full grid of the land run (partial tiles at the right and bottom),
    // translucent tiles straddling tile borders and the canvas's edges, then a combined run.
    let (w, h) = (600, 400);
    let mut tiles = Vec::new();
    let mut land = Vec::new();
    for row in 0..2 {
        for col in 0..3 {
            let tw = TILE.min(w - col * TILE);
            let th = TILE.min(h - row * TILE);
            let k = key(0, col as i32, row as i32);
            tiles.push((k, tile(tw, th, pattern(col + 3 * row))));
            land.push(placed(k, (col * TILE) as i32, (row * TILE) as i32));
        }
    }
    let overlays = [(-37, 51), (200, 130), (480, 300)];
    let mut over = Vec::new();
    for (i, (x, y)) in overlays.into_iter().enumerate() {
        let k = key(1, i as i32, 0);
        tiles.push((k, tile(TILE, 180, pattern(40 + i as u32))));
        over.push(placed(k, x, y));
    }
    let k = key(2, 0, 0);
    tiles.push((k, tile(100, 100, |_, _| premul([0x20, 0x40, 0xc0], 0x80))));
    let combined = vec![placed(k, 250, 150)];
    let tiles = Tiles::new(&gpu, tiles);
    let runs = vec![
        StaticRun::new(RunKind::Static, land, false).unwrap().into(),
        StaticRun::new(RunKind::Static, over, false).unwrap().into(),
        StaticRun::new(RunKind::Combined, combined, false).unwrap().into(),
    ];
    let frame = Frame::new(w, h, Some(PAPER), None, runs).unwrap();
    let got = assert_matches_reference(&gpu, &tiles, &frame);
    // Order matters: the last run is on top where it lies.
    let under = reference(&Frame::new(w, h, Some(PAPER), None, frame.runs()[..2].to_vec()).unwrap(), &tiles.cpu, &[]).unwrap();
    assert_ne!(at(&got, 300, 200), at(&under, 300, 200));
}

#[test]
fn gpu_paper_mask_keeps_ink_on_the_sheet_and_dims_it_beyond() {
    let Some(gpu) = gpu("gpu_paper_mask_keeps_ink_on_the_sheet_and_dims_it_beyond") else { return };
    let (w, h) = (TILE, 200);
    // The sheet covers x in 40..220, y in 30..170, with a half-covered column at x = 219.
    let sheet = tile(w, h, |x, y| {
        let inside = (40..220).contains(&x) && (30..170).contains(&y);
        match (inside, x) {
            (true, 219) => [0x80; 4],
            (true, _) => [0xff; 4],
            (false, _) => [0; 4],
        }
    });
    let ink = tile(w, h, |_, _| premul([0x30, 0x60, 0x20], 0xff));
    let paper = tile(w, h, |x, y| if (40..220).contains(&x) && (30..170).contains(&y) { PAPER } else { [0; 4] });
    let tiles = Tiles::new(&gpu, vec![(key(0, 0, 0), sheet), (key(1, 0, 0), paper), (key(2, 0, 0), ink)]);
    let runs = |masked| {
        vec![
            StaticRun::new(RunKind::Static, vec![placed(key(1, 0, 0), 0, 0)], false).unwrap().into(),
            StaticRun::new(RunKind::Static, vec![placed(key(2, 0, 0), 0, 0)], masked).unwrap().into(),
        ]
    };
    let background = [0x10, 0x10, 0x10, 0xff];
    let frame = |outside, masked| {
        let mask = PaperMask::new(vec![placed(key(0, 0, 0), 0, 0)], outside).unwrap();
        Frame::new(w, h, Some(background), Some(mask), runs(masked)).unwrap()
    };
    let unmasked = assert_matches_reference(&gpu, &tiles, &frame(0.25, false));
    let dimmed = assert_matches_reference(&gpu, &tiles, &frame(0.25, true));
    let hidden = assert_matches_reference(&gpu, &tiles, &frame(0.0, true));

    // On the sheet, ink is as it is without the mask.
    assert_eq!(at(&dimmed, 150, 100), at(&unmasked, 150, 100));
    assert_eq!(at(&hidden, 150, 100), at(&unmasked, 150, 100));
    // Beyond it, dimmed ink lies between the background and full ink, and hidden ink is gone.
    let (bg, full, dim) = (at(&hidden, 10, 10), at(&unmasked, 10, 10), at(&dimmed, 10, 10));
    assert_eq!(bg, background);
    assert!(dim != bg && dim != full && (0..3).all(|i| dim[i].clamp(bg[i].min(full[i]), bg[i].max(full[i])) == dim[i]));
    // The half-covered edge is between the two.
    let edge = at(&hidden, 219, 100);
    assert!(edge != bg && edge != at(&unmasked, 219, 100));
}

#[test]
fn gpu_bgra_targets_draw_the_same_picture() {
    let Some(gpu) = gpu("gpu_bgra_targets_draw_the_same_picture") else { return };
    let tiles = Tiles::new(&gpu, vec![(key(0, 0, 0), tile(TILE, TILE, pattern(5))), (key(0, 1, 0), tile(70, TILE, pattern(9)))]);
    let run = StaticRun::new(RunKind::Static, vec![placed(key(0, 0, 0), 0, 0), placed(key(0, 1, 0), 200, 0)], false).unwrap().into();
    let frame = Frame::new(300, 256, Some(PAPER), None, vec![run]).unwrap();
    let rgba = draw(&gpu, &tiles.atlas, &frame, wgpu::TextureFormat::Rgba8Unorm);
    let bgra = draw(&gpu, &tiles.atlas, &frame, wgpu::TextureFormat::Bgra8Unorm);
    assert_eq!(max_diff(&rgba, &bgra), 0);
}

#[test]
fn gpu_atlas_slots_are_reused_and_unheld_tiles_refused() {
    let Some(gpu) = gpu("gpu_atlas_slots_are_reused_and_unheld_tiles_refused") else { return };
    let red = tile(16, 16, |_, _| [0xff, 0, 0, 0xff]);
    let blue = tile(16, 16, |_, _| [0, 0, 0xff, 0xff]);
    let green = tile(8, 8, |_, _| [0, 0xff, 0, 0xff]);
    let mut atlas = TileAtlas::new(&gpu, 2).unwrap();
    atlas.upload(&gpu, key(0, 0, 0), &red).unwrap();
    atlas.upload(&gpu, key(0, 1, 0), &blue).unwrap();
    assert!(matches!(atlas.upload(&gpu, key(0, 2, 0), &green), Err(GpuError::AtlasFull { .. })));

    // The freed slot takes the new tile, smaller than the one it held.
    assert!(atlas.remove(key(0, 0, 0)));
    atlas.upload(&gpu, key(0, 2, 0), &green).unwrap();
    let run = |k| StaticRun::new(RunKind::Static, vec![placed(k, 0, 0)], false).unwrap().into();
    let frame = Frame::new(16, 16, Some([0; 4]), None, vec![run(key(0, 2, 0))]).unwrap();
    let got = draw(&gpu, &atlas, &frame, wgpu::TextureFormat::Rgba8Unorm);
    assert_eq!(at(&got, 3, 3), [0, 0xff, 0, 0xff]);
    // Only the new tile's own size is drawn, none of the old tile's texels beyond it.
    assert_eq!(at(&got, 12, 12), [0; 4]);

    // Uploading under a held key replaces the tile in place.
    atlas.upload(&gpu, key(0, 1, 0), &red).unwrap();
    let frame = Frame::new(16, 16, Some([0; 4]), None, vec![run(key(0, 1, 0))]).unwrap();
    assert_eq!(at(&draw(&gpu, &atlas, &frame, wgpu::TextureFormat::Rgba8Unorm), 3, 3), [0xff, 0, 0, 0xff]);

    // A frame that places a removed tile is refused.
    let frame = Frame::new(16, 16, Some([0; 4]), None, vec![run(key(0, 0, 0))]).unwrap();
    let target = target_texture(&gpu, 16, 16, wgpu::TextureFormat::Rgba8Unorm).unwrap();
    let mut compositor = Compositor::new(&gpu, wgpu::TextureFormat::Rgba8Unorm).unwrap();
    let refused = compositor.draw(&gpu, &atlas, &[], &frame, &target);
    assert_eq!(refused, Err(GpuError::MissingTile));
}

#[test]
fn gpu_frames_encoded_before_one_submission_keep_their_own_size_and_mask() {
    let Some(gpu) = gpu("gpu_frames_encoded_before_one_submission_keep_their_own_size_and_mask") else { return };
    let sheet = tile(TILE, TILE, |x, y| if (30..150).contains(&x) && (20..100).contains(&y) { [0xff; 4] } else { [0; 4] });
    let ink = tile(TILE, TILE, pattern(3));
    let tiles = Tiles::new(&gpu, vec![(key(0, 0, 0), sheet), (key(1, 0, 0), ink)]);
    let frame = |w, h, outside| {
        let mask = PaperMask::new(vec![placed(key(0, 0, 0), 0, 0)], outside).unwrap();
        let run = StaticRun::new(RunKind::Static, vec![placed(key(1, 0, 0), 0, 0)], true).unwrap().into();
        Frame::new(w, h, Some(PAPER), Some(mask), vec![run]).unwrap()
    };
    // Different canvas sizes and opacities beyond the sheet, encoded into one submission.
    let frames = [frame(200, 120, 0.0), frame(TILE, 200, 0.6)];
    let format = wgpu::TextureFormat::Rgba8Unorm;
    let mut compositor = Compositor::new(&gpu, format).unwrap();
    let mut encoder = gpu.device().create_command_encoder(&Default::default());
    let targets: Vec<_> = frames
        .iter()
        .map(|f| {
            let t = target_texture(&gpu, f.width(), f.height(), format).unwrap();
            compositor.encode(&gpu, &mut encoder, &tiles.atlas, &[], f, &t).unwrap();
            t
        })
        .collect();
    gpu.queue().submit([encoder.finish()]);
    for (f, t) in frames.iter().zip(&targets) {
        let got = read_back(&gpu, t.texture()).unwrap();
        let d = max_diff(&got, &reference(f, &tiles.cpu, &[]).unwrap());
        assert!(d <= 1, "a frame encoded before another differs from its reference by {d}");
    }
}
