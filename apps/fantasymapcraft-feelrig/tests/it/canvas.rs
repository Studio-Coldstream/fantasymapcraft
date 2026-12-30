//! The window's paint callback (`ui-egui`'s `canvas::present`, moved there from the rig, C4):
//! egui's pass shows the rig's canvas texel for texel, at the corner egui places its rect, within
//! the clip only.

use eframe::egui_wgpu::{CallbackResources, CallbackTrait, ScreenDescriptor};
use fantasymapcraft_ui_egui::canvas::present::{CanvasCallback, Presenter};
use feelrig::view::{MapRect, View, ZOOM_ONE};
use feelrig::{Rig, RigConfig, development_recipes};

use crate::gpu;

#[test]
fn gpu_the_canvas_callback_shows_the_target_texel_for_texel_within_its_clip() {
    let Some(gpu) = gpu("gpu_the_canvas_callback_shows_the_target_texel_for_texel_within_its_clip") else { return };
    // A canvas with a stroke on it, so its texels differ.
    let map = MapRect { width: 256, height: 192 };
    let view = View { quanta_per_px: ZOOM_ONE, offset: [-8, -8], width: 200, height: 150 };
    let mut rig = Rig::new(gpu.clone(), RigConfig { map, view }, feelrig::knobs::Knobs::defaults(&development_recipes().unwrap())).unwrap();
    let mut input = feelrig::live::Live::new();
    let path = [
        feelrig::input::PointerEvent::Pressed { pos: [20.0, 20.0] },
        feelrig::input::PointerEvent::Moved { pos: [180.0, 120.0] },
        feelrig::input::PointerEvent::Released { pos: [180.0, 120.0] },
    ];
    for (i, e) in path.into_iter().enumerate() {
        input.frame(&mut rig, &[e], 1000.0 + 16.0 * i as f64);
    }
    rig.settle();
    rig.composite().unwrap();
    let canvas = rig.read_target().unwrap();
    // A screen of 320 × 240 pixels at 1.5 pixels a point; the canvas at (7.3, 5.1) points, clipped
    // to its left 120 × 100 points' worth.
    let (sw, sh, ppp) = (320_u32, 240_u32, 1.5_f32);
    let rect = egui::Rect::from_min_size(egui::pos2(7.3, 5.1), egui::vec2(200.0, 150.0) / ppp);
    let clip = egui::Rect::from_min_size(rect.min, egui::vec2(80.0, 60.0));
    for format in [wgpu::TextureFormat::Rgba8Unorm, wgpu::TextureFormat::Bgra8Unorm] {
        let screen = fantasymapcraft_gpu::target_texture(&gpu, sw, sh, format).unwrap();
        let mut resources = CallbackResources::default();
        let mut c = Presenter::new(gpu.device(), format);
        c.show(gpu.device(), rig.target());
        resources.insert(c);
        let callback = CanvasCallback { rect, warp: None };
        let mut encoder = gpu.device().create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        callback.prepare(gpu.device(), gpu.queue(), &ScreenDescriptor { size_in_pixels: [sw, sh], pixels_per_point: ppp }, &mut encoder, &mut resources);
        let view = screen.texture().create_view(&wgpu::TextureViewDescriptor::default());
        let mut pass = encoder
            .begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("egui"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color { r: 1.0, g: 0.0, b: 1.0, a: 1.0 }), store: wgpu::StoreOp::Store },
                })],
                ..Default::default()
            })
            .forget_lifetime();
        let info = || egui::PaintCallbackInfo { viewport: rect, clip_rect: clip, pixels_per_point: ppp, screen_size_px: [sw, sh] };
        callback.paint(info(), &mut pass, &resources);
        drop(pass);
        gpu.queue().submit([encoder.finish()]);
        let shown = fantasymapcraft_gpu::read_back(&gpu, screen.texture()).unwrap();
        let (ox, oy) = ((rect.min.x * ppp).round() as i64, (rect.min.y * ppp).round() as i64);
        let clip_px = info().clip_rect_in_pixels();
        let mut checked = 0;
        for y in 0..i64::from(sh) {
            for x in 0..i64::from(sw) {
                let s = &shown.rgba()[((y * i64::from(sw) + x) * 4) as usize..][..4];
                let inside = (clip_px.left_px as i64..(clip_px.left_px + clip_px.width_px) as i64).contains(&x)
                    && (clip_px.top_px as i64..(clip_px.top_px + clip_px.height_px) as i64).contains(&y);
                if inside {
                    let (cx, cy) = (x - ox, y - oy);
                    let t = &canvas.rgba()[((cy * i64::from(canvas.width()) + cx) * 4) as usize..][..4];
                    assert_eq!(s, t, "{format:?}: screen ({x}, {y}) is not canvas ({cx}, {cy})");
                    checked += 1;
                } else {
                    assert_eq!(s, [255, 0, 255, 255], "{format:?}: ({x}, {y}) is outside the clip and was drawn");
                }
            }
        }
        assert!(checked > 10_000);
    }
}
