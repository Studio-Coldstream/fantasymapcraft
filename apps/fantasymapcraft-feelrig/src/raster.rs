//! The raster side (K11): a plain round dab brush on the same Hand and the same chain as the vector
//! side, drawn on the GPU by the rig's own pipelines (`dab.wgsl`, `show.wgsl`, `commit.wgsl`).
//!
//! - **The canvas** is an `Rgba8Unorm` texture of [`TEXELS_PER_MU`] texels per map unit over the
//!   map rectangle, premultiplied. Zooming and panning **resample** it (bilinear) into the view; the
//!   status line says so.
//! - **A stroke** is drawn into two `R8Unorm` layers at canvas resolution, **max-blended**: the
//!   stable layer takes the dabs of stable chain segments once ([`DabWalker`]); the tail layer is
//!   cleared and takes the provisional tail's dabs every frame. Max blending is order-free and the
//!   stable dabs depend on the stable vertices alone, so the final layer is the same bytes for any
//!   batching. A dab's coverage is `clamp((r − d) / ramp + ½, 0, 1)` with `ramp = max(1, (1 −
//!   hardness) · r)` texels, times its opacity from pressure.
//! - **Pen-up**: the rest of the chain walked into the stable layer, then the layer composited onto
//!   the canvas (source-over, the ink times the coverage times the stroke's opacity, 1) within the
//!   stroke's rectangle.
//! - **History**: before- and after-images of the canvas tiles ([`UNDO_TILE`] texels) the stroke
//!   touched, kept on the GPU; undo copies the before-images back, redo the after-images.

use fantasymapcraft_brush::{Chain, MonotoneCurve};
use fantasymapcraft_gpu::{CanvasTarget, Gpu};
use wgpu::util::DeviceExt as _;

use crate::Colours;
use crate::dabs::{Dab, DabWalker};
use crate::knobs::RasterKnobs;
use crate::view::{MapRect, View};

/// Canvas texels per map unit.
pub const TEXELS_PER_MU: f64 = 1.0;
/// The side of an undo tile, in texels.
pub const UNDO_TILE: u32 = 256;
/// The most dabs drawn in one call.
const MAX_DABS_PER_DRAW: usize = 1 << 14;
/// The bytes of one dab instance: centre, radius, ramp (4 × f32), opacity (f32).
const DAB_BYTES: u64 = 20;

const DAB_SHADER: &str = include_str!("dab.wgsl");
const SHOW_SHADER: &str = include_str!("show.wgsl");
const COMMIT_SHADER: &str = include_str!("commit.wgsl");

/// The canvas tiles one stroke changed.
#[derive(Debug)]
struct Step {
    tiles: Vec<UndoTile>,
}

#[derive(Debug)]
struct UndoTile {
    x: u32,
    y: u32,
    width: u32,
    height: u32,
    before: wgpu::Texture,
    after: wgpu::Texture,
}

/// The live stroke's dab state.
#[derive(Debug)]
struct Live {
    walker: DabWalker,
    /// Chain vertices fed to the walker.
    fed: usize,
    opacity: MonotoneCurve,
    hardness: f64,
    /// The stroke's rectangle in texels: min x, min y, max x, max y.
    bounds: Option<[f64; 4]>,
}

/// The raster side (see the [module](self) docs).
#[derive(Debug)]
pub struct RasterSide {
    width: u32,
    height: u32,
    canvas: wgpu::Texture,
    canvas_view: wgpu::TextureView,
    stable_view: wgpu::TextureView,
    tail_view: wgpu::TextureView,
    dab_layout: wgpu::BindGroupLayout,
    dab_pipeline: wgpu::RenderPipeline,
    show_layout: wgpu::BindGroupLayout,
    show_pipeline: wgpu::RenderPipeline,
    commit_layout: wgpu::BindGroupLayout,
    commit_pipeline: wgpu::RenderPipeline,
    sampler: wgpu::Sampler,
    history: Vec<Step>,
    redo: Vec<Step>,
    live: Option<Live>,
    /// Messages for the status line.
    pub messages: Vec<String>,
}

fn layer(device: &wgpu::Device, label: &str, width: u32, height: u32, format: wgpu::TextureFormat, extra: wgpu::TextureUsages) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING | extra,
        view_formats: &[],
    })
}

fn uniform_entry(binding: u32) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
        ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None },
        count: None,
    }
}

fn texture_entry(binding: u32, filterable: bool) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty: wgpu::BindingType::Texture {
            sample_type: wgpu::TextureSampleType::Float { filterable },
            view_dimension: wgpu::TextureViewDimension::D2,
            multisampled: false,
        },
        count: None,
    }
}

fn floats(device: &wgpu::Device, values: &[f32]) -> wgpu::Buffer {
    let bytes: Vec<u8> = values.iter().flat_map(|v| v.to_le_bytes()).collect();
    device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("feelrig raster uniforms"),
        contents: &bytes,
        usage: wgpu::BufferUsages::UNIFORM,
    })
}

struct PipelineSpec<'a> {
    source: &'a str,
    vs: &'a str,
    fs: &'a str,
    layout: &'a wgpu::BindGroupLayout,
    buffers: &'a [Option<wgpu::VertexBufferLayout<'a>>],
    format: wgpu::TextureFormat,
    blend: wgpu::BlendState,
}

fn pipeline(device: &wgpu::Device, spec: PipelineSpec<'_>) -> wgpu::RenderPipeline {
    let module =
        device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("feelrig raster"), source: wgpu::ShaderSource::Wgsl(spec.source.into()) });
    let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("feelrig raster"),
        bind_group_layouts: &[Some(spec.layout)],
        immediate_size: 0,
    });
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("feelrig raster"),
        layout: Some(&layout),
        vertex: wgpu::VertexState { module: &module, entry_point: Some(spec.vs), compilation_options: Default::default(), buffers: spec.buffers },
        primitive: wgpu::PrimitiveState::default(),
        depth_stencil: None,
        multisample: wgpu::MultisampleState::default(),
        fragment: Some(wgpu::FragmentState {
            module: &module,
            entry_point: Some(spec.fs),
            compilation_options: Default::default(),
            targets: &[Some(wgpu::ColorTargetState { format: spec.format, blend: Some(spec.blend), write_mask: wgpu::ColorWrites::ALL })],
        }),
        multiview_mask: None,
        cache: None,
    })
}

fn clear_pass(encoder: &mut wgpu::CommandEncoder, view: &wgpu::TextureView) {
    let _pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some("feelrig raster clear"),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view,
            depth_slice: None,
            resolve_target: None,
            ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT), store: wgpu::StoreOp::Store },
        })],
        ..Default::default()
    });
}

fn unit(c: [u8; 4]) -> [f32; 4] {
    c.map(|v| f32::from(v) / 255.0)
}

impl RasterSide {
    /// The raster side of `map`: refused when its canvas is larger than the device's textures.
    pub fn new(gpu: &Gpu, map: &MapRect, target_format: wgpu::TextureFormat) -> Result<RasterSide, String> {
        let (width, height) = ((f64::from(map.width) * TEXELS_PER_MU) as u32, (f64::from(map.height) * TEXELS_PER_MU) as u32);
        let max = gpu.caps().max_texture_side();
        if width > max || height > max {
            return Err(format!("the raster canvas of {width} × {height} texels is larger than this device's {max}"));
        }
        let device = gpu.device();
        let copy = wgpu::TextureUsages::COPY_SRC | wgpu::TextureUsages::COPY_DST;
        let canvas = layer(device, "feelrig raster canvas", width, height, wgpu::TextureFormat::Rgba8Unorm, copy);
        let stable = layer(device, "feelrig raster stroke", width, height, wgpu::TextureFormat::R8Unorm, wgpu::TextureUsages::empty());
        let tail = layer(device, "feelrig raster tail", width, height, wgpu::TextureFormat::R8Unorm, wgpu::TextureUsages::empty());
        let dab_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: Some("feelrig dab"), entries: &[uniform_entry(0)] });
        let show_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("feelrig show"),
            entries: &[
                uniform_entry(0),
                texture_entry(1, true),
                texture_entry(2, true),
                texture_entry(3, true),
                wgpu::BindGroupLayoutEntry {
                    binding: 4,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let commit_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("feelrig commit"),
            entries: &[uniform_entry(0), texture_entry(1, false)],
        });
        let max_blend = wgpu::BlendComponent { src_factor: wgpu::BlendFactor::One, dst_factor: wgpu::BlendFactor::One, operation: wgpu::BlendOperation::Max };
        let dab_attributes = wgpu::vertex_attr_array![0 => Float32x4, 1 => Float32];
        let dab_buffer = wgpu::VertexBufferLayout { array_stride: DAB_BYTES, step_mode: wgpu::VertexStepMode::Instance, attributes: &dab_attributes };
        let dab_pipeline = pipeline(
            device,
            PipelineSpec {
                source: DAB_SHADER,
                vs: "vs_dab",
                fs: "fs_dab",
                layout: &dab_layout,
                buffers: &[Some(dab_buffer)],
                format: wgpu::TextureFormat::R8Unorm,
                blend: wgpu::BlendState { color: max_blend, alpha: max_blend },
            },
        );
        let show_pipeline = pipeline(
            device,
            PipelineSpec {
                source: SHOW_SHADER,
                vs: "vs_full",
                fs: "fs_show",
                layout: &show_layout,
                buffers: &[],
                format: target_format,
                blend: wgpu::BlendState::REPLACE,
            },
        );
        let commit_pipeline = pipeline(
            device,
            PipelineSpec {
                source: COMMIT_SHADER,
                vs: "vs_full",
                fs: "fs_commit",
                layout: &commit_layout,
                buffers: &[],
                format: wgpu::TextureFormat::Rgba8Unorm,
                blend: wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING,
            },
        );
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("feelrig raster"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let canvas_view = canvas.create_view(&Default::default());
        let stable_view = stable.create_view(&Default::default());
        let tail_view = tail.create_view(&Default::default());
        let side = RasterSide {
            width,
            height,
            canvas,
            canvas_view,
            stable_view,
            tail_view,
            dab_layout,
            dab_pipeline,
            show_layout,
            show_pipeline,
            commit_layout,
            commit_pipeline,
            sampler,
            history: Vec::new(),
            redo: Vec::new(),
            live: None,
            messages: Vec::new(),
        };
        let mut encoder = device.create_command_encoder(&Default::default());
        for v in [&side.canvas_view, &side.stable_view, &side.tail_view] {
            clear_pass(&mut encoder, v);
        }
        gpu.queue().submit([encoder.finish()]);
        Ok(side)
    }

    /// The canvas texture (premultiplied RGBA8 over the map, transparent where nothing is drawn).
    pub fn canvas(&self) -> &wgpu::Texture {
        &self.canvas
    }

    /// Pen-down: a walker with the knobs.
    pub fn begin(&mut self, gpu: &Gpu, knobs: &RasterKnobs, opacity: MonotoneCurve) {
        self.live = Some(Live { walker: DabWalker::new(knobs.spacing, TEXELS_PER_MU), fed: 0, opacity, hardness: knobs.hardness, bounds: None });
        let mut encoder = gpu.device().create_command_encoder(&Default::default());
        clear_pass(&mut encoder, &self.stable_view);
        clear_pass(&mut encoder, &self.tail_view);
        gpu.queue().submit([encoder.finish()]);
    }

    /// One frame of the live stroke: the new stable vertices' dabs into the stable layer, the tail's
    /// into the cleared tail layer. `finished` walks every vertex as stable (pen-up). Returns the
    /// dabs drawn.
    pub fn update(&mut self, gpu: &Gpu, chain: &Chain, finished: bool) -> Result<usize, String> {
        let live = self.live.as_mut().ok_or("no raster stroke is open")?;
        let stable_vertices = if finished {
            chain.vertices.len()
        } else if chain.stable_segments > 0 {
            chain.stable_segments + 1
        } else {
            0
        };
        let mut stable = Vec::new();
        for v in chain.vertices.iter().take(stable_vertices).skip(live.fed) {
            live.walker.push(v, &mut stable);
        }
        live.fed = live.fed.max(stable_vertices);
        let mut tail = Vec::new();
        let mut ahead = live.walker.clone();
        for v in chain.vertices.iter().skip(live.fed) {
            ahead.push(v, &mut tail);
        }
        if live.walker.capped() {
            self.messages.push("The raster stroke reached its dab limit: the rest of it is not drawn.".into());
        }
        for d in &stable {
            // As far as `dab.wgsl` gives coverage, and a pixel more for rounding.
            let r = reach(d.radius, live.hardness) + 1.0;
            let b = live.bounds.get_or_insert([d.x - r, d.y - r, d.x + r, d.y + r]);
            *b = [b[0].min(d.x - r), b[1].min(d.y - r), b[2].max(d.x + r), b[3].max(d.y + r)];
        }
        let stable_bytes = instances(&stable, &live.opacity, live.hardness);
        let tail_bytes = instances(&tail, &live.opacity, live.hardness);
        let mut encoder = gpu.device().create_command_encoder(&Default::default());
        self.draw_dabs(gpu, &mut encoder, &self.stable_view, &stable_bytes, false);
        self.draw_dabs(gpu, &mut encoder, &self.tail_view, &tail_bytes, true);
        gpu.queue().submit([encoder.finish()]);
        Ok(stable.len() + tail.len())
    }

    fn draw_dabs(&self, gpu: &Gpu, encoder: &mut wgpu::CommandEncoder, target: &wgpu::TextureView, bytes: &[u8], clear: bool) {
        let device = gpu.device();
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("feelrig dabs"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: target,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: if clear { wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT) } else { wgpu::LoadOp::Load },
                    store: wgpu::StoreOp::Store,
                },
            })],
            ..Default::default()
        });
        if bytes.is_empty() {
            return;
        }
        let uniforms = floats(device, &[self.width as f32, self.height as f32, 0.0, 0.0]);
        let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("feelrig dabs"),
            layout: &self.dab_layout,
            entries: &[wgpu::BindGroupEntry { binding: 0, resource: uniforms.as_entire_binding() }],
        });
        let buffer =
            device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: Some("feelrig dabs"), contents: bytes, usage: wgpu::BufferUsages::VERTEX });
        pass.set_pipeline(&self.dab_pipeline);
        pass.set_bind_group(0, &bind, &[]);
        pass.set_vertex_buffer(0, buffer.slice(..));
        let n = bytes.len() / DAB_BYTES as usize;
        let mut start = 0;
        while start < n {
            let end = (start + MAX_DABS_PER_DRAW).min(n);
            pass.draw(0..6, start as u32..end as u32);
            start = end;
        }
    }

    /// Esc: the live stroke is dropped.
    pub fn cancel(&mut self, gpu: &Gpu) {
        self.live = None;
        let mut encoder = gpu.device().create_command_encoder(&Default::default());
        clear_pass(&mut encoder, &self.stable_view);
        clear_pass(&mut encoder, &self.tail_view);
        gpu.queue().submit([encoder.finish()]);
    }

    fn tile_texture(&self, gpu: &Gpu, width: u32, height: u32) -> wgpu::Texture {
        gpu.device().create_texture(&wgpu::TextureDescriptor {
            label: Some("feelrig raster undo tile"),
            size: wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::COPY_SRC | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        })
    }

    fn copy(encoder: &mut wgpu::CommandEncoder, from: &wgpu::Texture, from_at: [u32; 2], to: &wgpu::Texture, to_at: [u32; 2], size: [u32; 2]) {
        encoder.copy_texture_to_texture(
            wgpu::TexelCopyTextureInfo {
                texture: from,
                mip_level: 0,
                origin: wgpu::Origin3d { x: from_at[0], y: from_at[1], z: 0 },
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyTextureInfo {
                texture: to,
                mip_level: 0,
                origin: wgpu::Origin3d { x: to_at[0], y: to_at[1], z: 0 },
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::Extent3d { width: size[0], height: size[1], depth_or_array_layers: 1 },
        );
    }

    /// Pen-up: the rest of `chain` (finished) walked, then the stroke composited onto the canvas,
    /// one history step. Returns the dabs drawn in this call.
    pub fn commit(&mut self, gpu: &Gpu, chain: &Chain, colours: &Colours) -> Result<usize, String> {
        let drawn = self.update(gpu, chain, true)?;
        let live = self.live.take().ok_or("no raster stroke is open")?;
        let Some(b) = live.bounds else { return Ok(drawn) };
        let clamp = |v: f64, hi: u32| v.floor().clamp(0.0, f64::from(hi)) as u32;
        let (x0, y0, x1, y1) = (clamp(b[0], self.width), clamp(b[1], self.height), clamp(b[2] + 1.0, self.width), clamp(b[3] + 1.0, self.height));
        if x1 <= x0 || y1 <= y0 {
            return Ok(drawn);
        }
        let device = gpu.device();
        let mut encoder = device.create_command_encoder(&Default::default());
        let mut tiles = Vec::new();
        for ty in (y0 / UNDO_TILE)..y1.div_ceil(UNDO_TILE) {
            for tx in (x0 / UNDO_TILE)..x1.div_ceil(UNDO_TILE) {
                let (x, y) = (tx * UNDO_TILE, ty * UNDO_TILE);
                let (w, h) = (UNDO_TILE.min(self.width - x), UNDO_TILE.min(self.height - y));
                let before = self.tile_texture(gpu, w, h);
                Self::copy(&mut encoder, &self.canvas, [x, y], &before, [0, 0], [w, h]);
                tiles.push(UndoTile { x, y, width: w, height: h, before, after: self.tile_texture(gpu, w, h) });
            }
        }
        let uniforms = floats(device, &show_values([0.0, 0.0], 1.0, [self.width, self.height], colours));
        let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("feelrig commit"),
            layout: &self.commit_layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: uniforms.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&self.stable_view) },
            ],
        });
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("feelrig commit"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &self.canvas_view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store },
                })],
                ..Default::default()
            });
            pass.set_pipeline(&self.commit_pipeline);
            pass.set_bind_group(0, &bind, &[]);
            pass.set_scissor_rect(x0, y0, x1 - x0, y1 - y0);
            pass.draw(0..3, 0..1);
        }
        for t in &tiles {
            Self::copy(&mut encoder, &self.canvas, [t.x, t.y], &t.after, [0, 0], [t.width, t.height]);
        }
        clear_pass(&mut encoder, &self.stable_view);
        clear_pass(&mut encoder, &self.tail_view);
        gpu.queue().submit([encoder.finish()]);
        self.history.push(Step { tiles });
        self.redo.clear();
        Ok(drawn)
    }

    /// Undo: the last stroke's before-images copied back.
    pub fn undo(&mut self, gpu: &Gpu) -> Result<(), String> {
        let step = self.history.pop().ok_or("nothing to undo on the raster side")?;
        let mut encoder = gpu.device().create_command_encoder(&Default::default());
        for t in &step.tiles {
            Self::copy(&mut encoder, &t.before, [0, 0], &self.canvas, [t.x, t.y], [t.width, t.height]);
        }
        gpu.queue().submit([encoder.finish()]);
        self.redo.push(step);
        Ok(())
    }

    /// Redo: the last undone stroke's after-images copied back.
    pub fn redo(&mut self, gpu: &Gpu) -> Result<(), String> {
        let step = self.redo.pop().ok_or("nothing to redo on the raster side")?;
        let mut encoder = gpu.device().create_command_encoder(&Default::default());
        for t in &step.tiles {
            Self::copy(&mut encoder, &t.after, [0, 0], &self.canvas, [t.x, t.y], [t.width, t.height]);
        }
        gpu.queue().submit([encoder.finish()]);
        self.history.push(step);
        Ok(())
    }

    /// The view: the canvas resampled under it, the live stroke over the canvas.
    pub fn encode(&self, gpu: &Gpu, encoder: &mut wgpu::CommandEncoder, view: &View, colours: &Colours, target: &CanvasTarget) {
        let device = gpu.device();
        let k = view.scale() * TEXELS_PER_MU;
        let origin = [view.offset[0] as f64 * k, view.offset[1] as f64 * k];
        let uniforms = floats(device, &show_values(origin, k, [self.width, self.height], colours));
        let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("feelrig show"),
            layout: &self.show_layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: uniforms.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&self.canvas_view) },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::TextureView(&self.stable_view) },
                wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::TextureView(&self.tail_view) },
                wgpu::BindGroupEntry { binding: 4, resource: wgpu::BindingResource::Sampler(&self.sampler) },
            ],
        });
        let view_of_target = target.texture().create_view(&Default::default());
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("feelrig show"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &view_of_target,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT), store: wgpu::StoreOp::Store },
            })],
            ..Default::default()
        });
        pass.set_pipeline(&self.show_pipeline);
        pass.set_bind_group(0, &bind, &[]);
        pass.draw(0..3, 0..1);
    }

    /// The canvas's history depth, for the status line.
    pub fn steps(&self) -> (usize, usize) {
        (self.history.len(), self.redo.len())
    }
}

/// `show.wgsl`'s and `commit.wgsl`'s uniform block.
fn show_values(origin: [f64; 2], texels_per_px: f64, size: [u32; 2], colours: &Colours) -> Vec<f32> {
    let mut v = vec![origin[0] as f32, origin[1] as f32, texels_per_px as f32, 1.0, size[0] as f32, size[1] as f32, 0.0, 0.0];
    v.extend(unit(colours.paper));
    v.extend(unit(colours.ink_premultiplied()));
    v
}

/// The width of a dab's edge ramp, in texels: `max(1, (1 − hardness) · r)`.
fn ramp(radius: f64, hardness: f64) -> f64 {
    ((1.0 - hardness) * radius).max(1.0)
}

/// How far from its centre a dab has coverage in `dab.wgsl` (`clamp((r − d) / ramp + ½, 0, 1)` is 0
/// from `d = r + ramp / 2`).
fn reach(radius: f64, hardness: f64) -> f64 {
    radius + ramp(radius, hardness) / 2.0
}

/// The dabs as `dab.wgsl`'s instances.
fn instances(dabs: &[Dab], opacity: &MonotoneCurve, hardness: f64) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(dabs.len() * DAB_BYTES as usize);
    for d in dabs {
        let ramp = ramp(d.radius, hardness);
        let alpha = opacity.eval(d.pressure).clamp(0.0, 1.0);
        for v in [d.x, d.y, d.radius, ramp, alpha] {
            bytes.extend_from_slice(&(v as f32).to_le_bytes());
        }
    }
    bytes
}
