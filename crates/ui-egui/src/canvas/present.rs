//! The canvas on screen: an `egui_wgpu::CallbackTrait` paint callback that draws the composited
//! target into egui's own render pass, texel for texel (architecture §5.2: the canvas back end is a
//! paint callback; resources live in egui-wgpu's `callback_resources`). Moved from the feel rig
//! (R5 V4b, decision C4), which shows its own target with it.
//!
//! The pattern is PhotoCraft's `gpu_canvas/callback.rs` (Apache-2.0, storytold/photocraft): the
//! callback holds its rect in points; `prepare` writes the pixel origin, rounded as egui rounds a
//! viewport, to a uniform; `paint` sets a whole-screen viewport and the clip as the scissor and
//! draws one quad. The code here is our own, written for the rig.
//!
//! The host composites first (the editor's GPU canvas, `Rig::composite`: submitted before egui's
//! frame on the same queue), so the target holds this frame's canvas when egui's pass reads it. The target holds sRGB-encoded
//! values (architecture §5.4); into an `…Srgb` surface they are decoded first, since the surface
//! encodes on write.

use egui_wgpu::{CallbackResources, CallbackTrait, ScreenDescriptor};
use fantasymapcraft_gpu::CanvasTarget;

const SHADER: &str = "
// The canvas into egui's pass (crates/ui-egui/src/canvas/present.rs). Original code
// written for FantasyMapCraft.
@group(0) @binding(0) var canvas: texture_2d<f32>;
struct View {
    // The target's top-left corner, in screen pixels.
    origin: vec4<i32>,
    // A warp (w = 1): the target texel whose centre lies at canvas pixel centre `rel` is
    // `rel · x + (y, z)`, sampled bilinearly; otherwise (w = 0) texel for texel.
    warp: vec4<f32>,
}

@group(0) @binding(1) var<uniform> view: View;

@vertex
fn vs(@builtin(vertex_index) vi: u32) -> @builtin(position) vec4<f32> {
    var corners = array<vec2<f32>, 6>(
        vec2<f32>(-1.0, -1.0), vec2<f32>(1.0, -1.0), vec2<f32>(-1.0, 1.0),
        vec2<f32>(-1.0, 1.0), vec2<f32>(1.0, -1.0), vec2<f32>(1.0, 1.0),
    );
    return vec4<f32>(corners[vi], 0.0, 1.0);
}

// The texel at `p`, transparent outside the target.
fn at(p: vec2<i32>) -> vec4<f32> {
    if any(p < vec2<i32>(0)) || any(p >= vec2<i32>(textureDimensions(canvas))) {
        return vec4<f32>(0.0);
    }
    return textureLoad(canvas, p, 0);
}

fn texel(pos: vec4<f32>) -> vec4<f32> {
    if view.warp.w == 0.0 {
        let p = vec2<i32>(floor(pos.xy)) - view.origin.xy;
        if any(p < vec2<i32>(0)) || any(p >= vec2<i32>(textureDimensions(canvas))) {
            discard;
        }
        return textureLoad(canvas, p, 0);
    }
    // An older picture shown at this view (a zoom while the new tiles are drawn): bilinear
    // between the four texels around, in the target's premultiplied values.
    let t = (pos.xy - vec2<f32>(view.origin.xy)) * view.warp.x + view.warp.yz;
    let f = floor(t);
    let w = t - f;
    let i = vec2<i32>(f);
    let top = mix(at(i), at(i + vec2<i32>(1, 0)), w.x);
    let bottom = mix(at(i + vec2<i32>(0, 1)), at(i + vec2<i32>(1, 1)), w.x);
    let c = mix(top, bottom, w.y);
    if c.a <= 0.0 {
        discard;
    }
    return c;
}

@fragment
fn fs_encoded(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    return texel(pos);
}

fn linear(c: f32) -> f32 {
    if c <= 0.04045 {
        return c / 12.92;
    }
    return pow((c + 0.055) / 1.055, 2.4);
}

@fragment
fn fs_decoded(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let t = texel(pos);
    if t.a <= 0.0 {
        return vec4<f32>(0.0);
    }
    let c = t.rgb / t.a;
    return vec4<f32>(vec3<f32>(linear(c.r), linear(c.g), linear(c.b)) * t.a, t.a);
}
";

/// What the callback draws with, kept in egui-wgpu's `callback_resources`.
pub struct Presenter {
    pipeline: wgpu::RenderPipeline,
    layout: wgpu::BindGroupLayout,
    origin: wgpu::Buffer,
    /// The target's bind group and size, once shown.
    bound: Option<(wgpu::BindGroup, [u32; 2])>,
}

impl Presenter {
    /// The presenter for egui's pass into `format` (one sample, no depth, as eframe's window has).
    pub fn new(device: &wgpu::Device, format: wgpu::TextureFormat) -> Presenter {
        let shader = device
            .create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("fantasymapcraft canvas"), source: wgpu::ShaderSource::Wgsl(SHADER.into()) });
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("fantasymapcraft canvas"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: false },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None },
                    count: None,
                },
            ],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("fantasymapcraft canvas"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("fantasymapcraft canvas"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState { module: &shader, entry_point: Some("vs"), compilation_options: Default::default(), buffers: &[] },
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some(if format.is_srgb() { "fs_decoded" } else { "fs_encoded" }),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            multiview_mask: None,
            cache: None,
        });
        let origin = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("fantasymapcraft canvas origin"),
            size: 32,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        Presenter { pipeline, layout, origin, bound: None }
    }

    /// Shows `target` from now on (again whenever the host makes it anew).
    pub fn show(&mut self, device: &wgpu::Device, target: &CanvasTarget) {
        let t = target.texture();
        let view = t.create_view(&wgpu::TextureViewDescriptor::default());
        let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("fantasymapcraft canvas"),
            layout: &self.layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&view) },
                wgpu::BindGroupEntry { binding: 1, resource: self.origin.as_entire_binding() },
            ],
        });
        self.bound = Some((bind, [t.width(), t.height()]));
    }

    /// The size of the target shown.
    pub fn shown(&self) -> Option<[u32; 2]> {
        self.bound.as_ref().map(|(_, s)| *s)
    }

    /// Shows nothing from now on, and lets go of the target (its bind group holds it alive).
    pub fn hide(&mut self) {
        self.bound = None;
    }
}

/// One frame's paint callback: the canvas with its top-left corner at `rect.min` (in points).
/// `warp`: the target holds an older view's picture, shown at this one: the target texel whose
/// centre lies at the canvas's pixel centre `rel` (in pixels from its corner) is
/// `rel · warp[0] + (warp[1], warp[2])`, sampled bilinearly; `None` shows it texel for texel.
pub struct CanvasCallback {
    pub rect: egui::Rect,
    pub warp: Option<[f32; 3]>,
}

impl CallbackTrait for CanvasCallback {
    fn prepare(
        &self,
        _device: &wgpu::Device,
        queue: &wgpu::Queue,
        screen: &ScreenDescriptor,
        _encoder: &mut wgpu::CommandEncoder,
        resources: &mut CallbackResources,
    ) -> Vec<wgpu::CommandBuffer> {
        if let Some(canvas) = resources.get::<Presenter>() {
            // Rounded as egui rounds a viewport's corner (`ViewportInPixels::from_points`).
            let ppp = screen.pixels_per_point;
            let origin = [(self.rect.min.x * ppp).round() as i32, (self.rect.min.y * ppp).round() as i32, 0, 0];
            let warp = self.warp.map_or([0.0; 4], |[s, x, y]| [s, x, y, 1.0]);
            let bytes: Vec<u8> = origin.iter().flat_map(|v| v.to_le_bytes()).chain(warp.iter().flat_map(|v| v.to_le_bytes())).collect();
            queue.write_buffer(&canvas.origin, 0, &bytes);
        }
        Vec::new()
    }

    fn paint(&self, info: egui::PaintCallbackInfo, pass: &mut wgpu::RenderPass<'static>, resources: &CallbackResources) {
        let Some(canvas) = resources.get::<Presenter>() else { return };
        let Some((bind, _)) = &canvas.bound else { return };
        let [sw, sh] = info.screen_size_px;
        let clip = info.clip_rect_in_pixels();
        if sw == 0 || sh == 0 || clip.width_px <= 0 || clip.height_px <= 0 {
            return;
        }
        // Whole-screen pixel coordinates; the scissor clips (both within the screen, as egui gives them).
        let (x0, y0) = (clip.left_px.clamp(0, sw as i32) as u32, clip.top_px.clamp(0, sh as i32) as u32);
        let (w, h) = ((clip.width_px as u32).min(sw - x0), (clip.height_px as u32).min(sh - y0));
        if w == 0 || h == 0 {
            return;
        }
        pass.set_viewport(0.0, 0.0, sw as f32, sh as f32, 0.0, 1.0);
        pass.set_scissor_rect(x0, y0, w, h);
        pass.set_pipeline(&canvas.pipeline);
        pass.set_bind_group(0, bind, &[]);
        pass.draw(0..6, 0..1);
    }
}
