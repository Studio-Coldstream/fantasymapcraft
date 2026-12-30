//! Canonical noise on the GPU: `marks::noise` written again in WGSL (`noise.wgsl`), for the parts
//! of a look the shaders compute themselves (the region's wet edge, H2).
//!
//! **The hash is the same 64 bits.** WGSL has no 64-bit integers, so a `u64` is two `u32` and
//! SplitMix64's wrapping multiplications are made of 16-bit pieces; the key is `marks`'
//! ([`NoiseKey::bits`]). **The value is `f32`.** A corner keeps the hash's top 24 bits (`marks`
//! keeps 53), and the quintic fade and the interpolations run in `f32`: a value differs from
//! `marks`' by a few units in the last place of an `f32`.
//!
//! **Anchored cells.** A shader cannot hold a map position in quanta exactly (`f32` has 24 bits), so
//! a field is handed with an **anchor**, a map position near where it is read: for each octave the
//! integer cell of the anchor (64 bits, as `marks` computes it in `f64`) and the anchor's
//! fraction in it. A point is then given as its offset from the anchor, and the shader finds its
//! cell as the anchor's cell plus a small integer: exact far from the map's origin, with the
//! offset's `f32` rounding the only error.

use fantasymapcraft_brush_model::recipe::RoughStyle;
use fantasymapcraft_marks::Fractal;
use fantasymapcraft_marks::noise::MAX_OCTAVES;

use crate::data::{f, split};
#[cfg(not(target_arch = "wasm32"))]
use crate::{Gpu, GpuError};

/// The texels of one field's record.
pub(crate) const FIELD_TEXELS: usize = 1 + 2 * MAX_OCTAVES;

/// The record of `fractal` (scaled by `amp`) anchored at `anchor` (quanta), as `noise.wgsl` reads
/// it.
pub(crate) fn field_texels(fractal: &Fractal, amp: f64, anchor: [f64; 2]) -> [[u32; 4]; FIELD_TEXELS] {
    let mut out = [[0; 4]; FIELD_TEXELS];
    let [klo, khi] = split(fractal.key().bits());
    let origin = fractal.origin();
    let style = match fractal.style() {
        RoughStyle::Smooth => 0,
        RoughStyle::Ragged => 1,
        RoughStyle::Rocky => 2,
    };
    out[0] = [f(amp as f32), style, klo, khi];
    for k in 0..MAX_OCTAVES {
        let (side, share) = fractal.octave(k).unwrap_or((1.0, 0.0));
        if !(share > 0.0 && side > 0.0) {
            continue;
        }
        // As `NoiseKey::value` finds the cell: the coordinate in cells, floored, cast (saturating).
        let cell = |v: f64| {
            let c = v / side;
            let fl = c.floor();
            (split(fl as i64 as u64), f((c - fl) as f32))
        };
        let ((bx, fx), (by, fy)) = (cell(anchor[0] - origin[0]), cell(anchor[1] - origin[1]));
        out[1 + 2 * k] = [f(side as f32), f(share as f32), bx[0], bx[1]];
        out[2 + 2 * k] = [by[0], by[1], fx, fy];
    }
    out
}

/// The most probes [`probe_noise`] evaluates in one call.
#[cfg(not(target_arch = "wasm32"))]
pub const MAX_NOISE_PROBES: u32 = 1 << 16;

/// The shader's value of each `(fractal, anchor, offset)`: `fractal` at `anchor + offset`
/// (quanta), as the region's wet edge reads its fields (see the [module](self) docs), for tests and
/// tools. Native only; refused for more than [`MAX_NOISE_PROBES`] probes or values that are not
/// finite.
#[cfg(not(target_arch = "wasm32"))]
pub fn probe_noise(gpu: &Gpu, probes: &[(Fractal, [f64; 2], [f64; 2])]) -> Result<Vec<f32>, GpuError> {
    gpu.usable()?;
    use crate::data;
    let n = u32::try_from(probes.len())
        .ok()
        .filter(|n| (1..=MAX_NOISE_PROBES).contains(n))
        .ok_or(GpuError::TooMany { what: "noise probes", max: MAX_NOISE_PROBES })?;
    if !probes.iter().all(|(_, a, o)| a.iter().chain(o).all(|v| v.is_finite())) {
        return Err(GpuError::OutOfRange { field: "noise probe" });
    }
    let mut texels = Vec::with_capacity(probes.len() * (FIELD_TEXELS + 1));
    for (fractal, anchor, offset) in probes {
        texels.extend_from_slice(&field_texels(fractal, 1.0, *anchor));
        texels.push([f(offset[0] as f32), f(offset[1] as f32), 0, 0]);
    }
    let table = data::table(gpu, "fantasymapcraft-gpu noise probes", &texels)?;
    let format = wgpu::TextureFormat::R32Float;
    let target = data::points_target(gpu, "fantasymapcraft-gpu noise probe", n, format)?;
    let source = format!("{}\n{}", include_str!("noise.wgsl"), include_str!("noise_probe.wgsl"));
    let layout = gpu.device().create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("fantasymapcraft-gpu noise probe"),
        entries: &[data::uniform_entry(0), data::texture_entry(1, wgpu::TextureSampleType::Uint, wgpu::TextureViewDimension::D2)],
    });
    let pipeline = points_pipeline(gpu, &source, &layout, "fs_noise", format);
    let globals = data::uniform(gpu, "fantasymapcraft-gpu noise probe", &[target.height(), 0, 0, 0]);
    let bind = gpu.device().create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("fantasymapcraft-gpu noise probe"),
        layout: &layout,
        entries: &[
            wgpu::BindGroupEntry { binding: 0, resource: globals.as_entire_binding() },
            wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&table) },
        ],
    });
    let out = run_points(gpu, &pipeline, &[&bind], &target, n)?;
    Ok(out.as_chunks::<4>().0.iter().take(probes.len()).map(|b| f32::from_le_bytes(*b)).collect())
}

/// A pipeline drawing one point per vertex with `vs_point` and `fragment` of `source` into one
/// `format` target.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn points_pipeline(gpu: &Gpu, source: &str, layout: &wgpu::BindGroupLayout, fragment: &str, format: wgpu::TextureFormat) -> wgpu::RenderPipeline {
    let device = gpu.device();
    let module = device
        .create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("fantasymapcraft-gpu points"), source: wgpu::ShaderSource::Wgsl(source.into()) });
    let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("fantasymapcraft-gpu points"),
        bind_group_layouts: &[Some(layout)],
        immediate_size: 0,
    });
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("fantasymapcraft-gpu points"),
        layout: Some(&pipeline_layout),
        vertex: wgpu::VertexState { module: &module, entry_point: Some("vs_point"), compilation_options: Default::default(), buffers: &[] },
        primitive: wgpu::PrimitiveState { topology: wgpu::PrimitiveTopology::PointList, ..Default::default() },
        depth_stencil: None,
        multisample: wgpu::MultisampleState::default(),
        fragment: Some(wgpu::FragmentState {
            module: &module,
            entry_point: Some(fragment),
            compilation_options: Default::default(),
            targets: &[Some(wgpu::ColorTargetState { format, blend: None, write_mask: wgpu::ColorWrites::ALL })],
        }),
        multiview_mask: None,
        cache: None,
    })
}

/// Draws `n` points with `pipeline` into `target` (cleared) and reads its texels back (native).
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn run_points(gpu: &Gpu, pipeline: &wgpu::RenderPipeline, binds: &[&wgpu::BindGroup], target: &wgpu::Texture, n: u32) -> Result<Vec<u8>, GpuError> {
    let view = target.create_view(&wgpu::TextureViewDescriptor::default());
    let mut encoder = gpu.device().create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("fantasymapcraft-gpu points") });
    {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("fantasymapcraft-gpu points"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT), store: wgpu::StoreOp::Store },
            })],
            ..Default::default()
        });
        pass.set_pipeline(pipeline);
        for (i, b) in binds.iter().enumerate() {
            pass.set_bind_group(i as u32, *b, &[]);
        }
        pass.draw(0..n, 0..1);
    }
    gpu.queue().submit([encoder.finish()]);
    let texel = target.format().block_copy_size(None).unwrap_or(4);
    crate::readback::read_texture(gpu, target, texel)
}
