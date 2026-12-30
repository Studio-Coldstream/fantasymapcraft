//! Textures and frames the crate cannot use are refused with a `GpuError`, never handed to wgpu
//! (whose default error handler panics).

use fantasymapcraft_derive::RunKind;
use fantasymapcraft_gpu::{CanvasTarget, Compositor, Frame, GpuError, MAX_SLOTS, StaticRun, TILE, TileAtlas, TileKey, read_back, target_texture};

use crate::{gpu, tile};

fn texture(gpu: &fantasymapcraft_gpu::Gpu, format: wgpu::TextureFormat, layers: u32, samples: u32, usage: wgpu::TextureUsages) -> wgpu::Texture {
    gpu.device().create_texture(&wgpu::TextureDescriptor {
        label: Some("hostile"),
        size: wgpu::Extent3d { width: 16, height: 16, depth_or_array_layers: layers },
        mip_level_count: 1,
        sample_count: samples,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage,
        view_formats: &[],
    })
}

#[test]
fn gpu_unusable_targets_and_read_backs_are_refused() {
    let Some(gpu) = gpu("gpu_unusable_targets_and_read_backs_are_refused") else { return };
    use wgpu::TextureFormat::{Bc1RgbaUnorm, Bgra8Unorm, Rgba8Unorm, Rgba8UnormSrgb};
    use wgpu::TextureUsages as U;

    for format in [Bc1RgbaUnorm, Rgba8UnormSrgb, wgpu::TextureFormat::R8Unorm] {
        assert!(matches!(target_texture(&gpu, 16, 16, format), Err(GpuError::TargetFormat { .. })), "{format:?}");
    }
    assert!(matches!(target_texture(&gpu, 0, 16, Rgba8Unorm), Err(GpuError::TooLarge { .. })));

    let draw = U::RENDER_ATTACHMENT | U::COPY_SRC;
    let multisampled = texture(&gpu, Rgba8Unorm, 1, 4, U::RENDER_ATTACHMENT);
    let layered = texture(&gpu, Rgba8Unorm, 2, 1, draw);
    let sampled_only = texture(&gpu, Rgba8Unorm, 1, 1, U::TEXTURE_BINDING | U::COPY_SRC);
    let srgb = texture(&gpu, Rgba8UnormSrgb, 1, 1, draw);
    let no_copy = texture(&gpu, Rgba8Unorm, 1, 1, U::RENDER_ATTACHMENT);
    for t in [&multisampled, &layered, &sampled_only, &srgb] {
        assert!(CanvasTarget::new(t.clone()).is_err(), "{:?}", t.size());
    }
    for t in [&multisampled, &layered, &srgb, &no_copy] {
        assert!(read_back(&gpu, t).is_err(), "{:?}", t.size());
    }

    // A frame of another size, or a compositor of another format, than the target's.
    let atlas = TileAtlas::new(&gpu, 1).unwrap();
    let target = target_texture(&gpu, 16, 16, Rgba8Unorm).unwrap();
    let frame = |w| Frame::new(w, 16, Some([0; 4]), None, vec![StaticRun::new(RunKind::Static, Vec::new(), false).unwrap().into()]).unwrap();
    let mut rgba = Compositor::new(&gpu, Rgba8Unorm).unwrap();
    let mut bgra = Compositor::new(&gpu, Bgra8Unorm).unwrap();
    assert_eq!(rgba.draw(&gpu, &atlas, &[], &frame(17), &target), Err(GpuError::TargetMismatch));
    assert_eq!(bgra.draw(&gpu, &atlas, &[], &frame(16), &target), Err(GpuError::TargetMismatch));
    assert!(matches!(Compositor::new(&gpu, Rgba8UnormSrgb), Err(GpuError::TargetFormat { .. })));
    // What was refused leaves the device usable.
    rgba.draw(&gpu, &atlas, &[], &frame(16), &target).unwrap();
    read_back(&gpu, target.texture()).unwrap();
}

/// Review of #73, finding 4: an area fill standing for the outside of a zone, over any rectangle
/// (the ends of the coordinates included) and any zone, is made or refused with a `GpuError`,
/// never a panic; its CPU references and an overlay take it the same way.
#[test]
fn gpu_an_extreme_zone_or_extent_is_refused_or_drawn_never_a_panic() {
    use fantasymapcraft_geom::{BooleanBudget, GridPoint, GridRect, MultiPolygon};
    use fantasymapcraft_gpu::area::{AreaFill, coverage, texel};
    use fantasymapcraft_gpu::{WetOverlay, WetView};
    let limits = fantasymapcraft_base::Limits::default();
    let square = |lo: i64, hi: i64| {
        MultiPolygon::from_loops(
            &[[GridPoint::new(lo, lo), GridPoint::new(hi, lo), GridPoint::new(hi, hi), GridPoint::new(lo, hi)]],
            &limits,
            &BooleanBudget::default(),
        )
        .unwrap()
    };
    let ends = [i64::MIN, i64::MIN + 1, -1, 0, 1, i64::MAX - 1, i64::MAX];
    let regions = [MultiPolygon::empty(), square(0, 4096), square(-(999_000 << 10), 999_000 << 10)];
    let view = WetView::new([0.0, 0.0], 1024.0).unwrap();
    let gpu = gpu("gpu_an_extreme_zone_or_extent_is_refused_or_drawn_never_a_panic");
    let mut overlay = gpu.as_ref().map(|g| WetOverlay::new(g, fantasymapcraft_base::ObjectId::from_raw(1).unwrap(), 8, 8, view).unwrap());
    let mut made = 0;
    for &x0 in &ends {
        for &y1 in &ends {
            let extent = GridRect::new(GridPoint::new(x0, i64::MIN), GridPoint::new(i64::MAX, y1));
            for validated in &regions {
                for zone in &regions {
                    let Ok(fill) = AreaFill::outside_zone(validated, zone, extent) else { continue };
                    made += 1;
                    let _ = (coverage(&fill, &view, 0, 0), texel(&fill, &view, 3, 3));
                    if let (Some(g), Some(o)) = (gpu.as_ref(), overlay.as_mut()) {
                        let _ = o.update_area_fill(g, Some(fill));
                    }
                }
            }
        }
    }
    assert!(made > 0);
    // The same pattern in the region pass: a ring at the ends of the coordinates is refused, not
    // a panic, before any length is taken.
    if let (Some(g), Some(o)) = (gpu.as_ref(), overlay.as_mut()) {
        o.clear(g).unwrap();
        let owner = fantasymapcraft_brush_model::Owner::Entry(fantasymapcraft_base::ObjectId::from_raw(2).unwrap());
        for ring in [
            vec![GridPoint::new(i64::MIN, i64::MIN), GridPoint::new(i64::MAX, i64::MIN), GridPoint::new(i64::MAX, i64::MAX)],
            vec![GridPoint::new(0, 0), GridPoint::new(i64::MAX, 0), GridPoint::new(i64::MAX, i64::MAX)],
        ] {
            for rule in [fantasymapcraft_region::FillRule::NonZero, fantasymapcraft_region::FillRule::Positive] {
                let geometry = fantasymapcraft_region::EdgeGeometry::filled(std::slice::from_ref(&ring), owner, rule);
                assert!(o.update_region(g, &geometry).is_err());
            }
        }
    }
}

/// An atlas of no slots or past the most the device allows, and a tile past `TILE` a side, are
/// refused before wgpu; the refusal takes no slot and leaves the atlas usable.
#[test]
fn gpu_tile_atlas_refuses_zero_and_too_many_slots_and_oversize_tiles() {
    let Some(gpu) = gpu("gpu_tile_atlas_refuses_zero_and_too_many_slots_and_oversize_tiles") else { return };
    assert!(matches!(TileAtlas::new(&gpu, 0), Err(GpuError::TooMany { .. })), "no slots");
    let max = MAX_SLOTS.min(gpu.caps().max_array_layers());
    assert!(matches!(TileAtlas::new(&gpu, max + 1), Err(GpuError::TooMany { .. })), "past {max} slots");
    assert!(TileAtlas::new(&gpu, max).is_ok(), "at the most the device allows");
    let mut atlas = TileAtlas::new(&gpu, 1).unwrap();
    let key = TileKey { surface: 0, col: 0, row: 0 };
    for (w, h) in [(TILE + 1, 1), (1, TILE + 1), (TILE + 1, TILE + 1)] {
        let big = tile(w, h, |_, _| [0xff; 4]);
        assert!(matches!(atlas.upload(&gpu, key, &big), Err(GpuError::TooLarge { .. })), "{w} × {h}");
        assert!(!atlas.contains(key) && atlas.is_empty(), "the refused tile took the slot");
    }
    atlas.upload(&gpu, key, &tile(1, 1, |_, _| [0xff; 4])).unwrap();
    assert!(atlas.contains(key), "a tile at the bound uploads after the refusals");
}
