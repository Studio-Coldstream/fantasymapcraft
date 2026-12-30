//! Targets to draw into without a window, and reading their pixels back (native only).
//!
//! A browser maps buffers only from its event loop, so [`read_back`] waits on the device and is
//! not built for wasm32; the canvas never reads back, tests and tools do.

use fantasymapcraft_derive::MAX_RASTER_SIDE;
#[cfg(not(target_arch = "wasm32"))]
use fantasymapcraft_derive::Pixels;

use crate::{CanvasTarget, Gpu, GpuError};

/// A target of `width × height` in `format` that the compositor can draw into and [`read_back`]
/// can read: refused unless `format` is `Rgba8Unorm` or `Bgra8Unorm` and each side is from 1 to the
/// device's texture side and `derive`'s raster ceiling.
pub fn target_texture(gpu: &Gpu, width: u32, height: u32, format: wgpu::TextureFormat) -> Result<CanvasTarget, GpuError> {
    gpu.usable()?;
    if !matches!(format, wgpu::TextureFormat::Rgba8Unorm | wgpu::TextureFormat::Bgra8Unorm) {
        return Err(GpuError::TargetFormat { format: format!("{format:?}") });
    }
    let max = gpu.caps().max_texture_side().min(MAX_RASTER_SIDE);
    if !(1..=max).contains(&width) || !(1..=max).contains(&height) {
        return Err(GpuError::TooLarge { what: "canvas", width, height, max });
    }
    CanvasTarget::new(gpu.device().create_texture(&wgpu::TextureDescriptor {
        label: Some("fantasymapcraft-gpu target"),
        size: wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    }))
}

/// How long [`read_back`] waits for its mapping once the device has finished the copy.
#[cfg(not(target_arch = "wasm32"))]
const MAP_WAIT: std::time::Duration = std::time::Duration::from_secs(60);

/// The pixels of `texture`'s first mip level as RGBA8 rows top to bottom, after all work submitted
/// so far; waits for the device, and may be called from several threads on one shared device.
/// Refused unless `texture` is 2D, one layer, one sample, `Rgba8Unorm` or `Bgra8Unorm`, made with
/// `COPY_SRC`.
#[cfg(not(target_arch = "wasm32"))]
pub fn read_back(gpu: &Gpu, texture: &wgpu::Texture) -> Result<Pixels, GpuError> {
    gpu.usable()?;
    let fail = |detail: String| GpuError::Readback { detail };
    let swap = match texture.format() {
        wgpu::TextureFormat::Rgba8Unorm => false,
        wgpu::TextureFormat::Bgra8Unorm => true,
        other => return Err(GpuError::TargetFormat { format: format!("{other:?}") }),
    };
    if texture.dimension() != wgpu::TextureDimension::D2
        || texture.depth_or_array_layers() != 1
        || texture.sample_count() != 1
        || !texture.usage().contains(wgpu::TextureUsages::COPY_SRC)
    {
        return Err(GpuError::TargetMismatch);
    }
    let mut rgba = read_texture(gpu, texture, 4)?;
    if swap {
        for px in rgba.as_chunks_mut::<4>().0 {
            px.swap(0, 2);
        }
    }
    Pixels::new(texture.width(), texture.height(), rgba).map_err(|e| fail(e.to_string()))
}

/// The texels of `texture`'s first mip level, `texel` bytes each, rows top to bottom without
/// padding, after all work submitted so far; waits for the device. The caller has checked the
/// format (`texel` bytes per texel), dimension, layers, samples and `COPY_SRC`; refused here if a
/// side is past `derive`'s raster ceiling or the copy would pass the device's buffer size.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn read_texture(gpu: &Gpu, texture: &wgpu::Texture, texel: u32) -> Result<Vec<u8>, GpuError> {
    read_layer(gpu, texture, texel, 0)
}

/// [`read_texture`] of array layer `layer`; refused past the texture's layers.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn read_layer(gpu: &Gpu, texture: &wgpu::Texture, texel: u32, layer: u32) -> Result<Vec<u8>, GpuError> {
    if layer >= texture.depth_or_array_layers() {
        return Err(GpuError::OutOfRange { field: "read-back layer" });
    }
    let fail = |detail: String| GpuError::Readback { detail };
    let (width, height) = (texture.width(), texture.height());
    if !(1..=MAX_RASTER_SIDE).contains(&width) || !(1..=MAX_RASTER_SIDE).contains(&height) || !(1..=16).contains(&texel) {
        return Err(GpuError::TooLarge { what: "read-back", width, height, max: MAX_RASTER_SIDE });
    }
    // Both sides are at most 2¹⁴ and a texel at most 16 bytes, so these fit.
    let row = width * texel;
    let padded = row.div_ceil(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT) * wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
    let size = u64::from(padded) * u64::from(height);
    if size > gpu.caps().max_buffer_size() {
        return Err(GpuError::TooLarge { what: "read-back", width, height, max: MAX_RASTER_SIDE });
    }
    let buffer = gpu.device().create_buffer(&wgpu::BufferDescriptor {
        label: Some("fantasymapcraft-gpu read-back"),
        size,
        usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let mut encoder = gpu.device().create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("fantasymapcraft-gpu read-back") });
    encoder.copy_texture_to_buffer(
        wgpu::TexelCopyTextureInfo { texture, mip_level: 0, origin: wgpu::Origin3d { x: 0, y: 0, z: layer }, aspect: wgpu::TextureAspect::All },
        wgpu::TexelCopyBufferInfo {
            buffer: &buffer,
            layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(padded), rows_per_image: Some(height) },
        },
        wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
    );
    gpu.queue().submit([encoder.finish()]);
    let (tx, rx) = std::sync::mpsc::channel();
    buffer.map_async(wgpu::MapMode::Read, .., move |r| {
        // The receiver outlives the wait below; a send can fail only if it was dropped.
        let _ = tx.send(r);
    });
    gpu.wait()?;
    // On a shared device, another thread's poll may be the one that runs this callback: the wait
    // above ends when the copy is done, but the callback can still be on its way from there.
    rx.recv_timeout(MAP_WAIT).map_err(|e| fail(e.to_string()))?.map_err(|e| fail(e.to_string()))?;
    let mut out = Vec::with_capacity(row as usize * height as usize);
    {
        let view = buffer.get_mapped_range(..).map_err(|e| fail(e.to_string()))?;
        for line in view.chunks(padded as usize) {
            let line = line.get(..row as usize).ok_or_else(|| fail("a row is short".into()))?;
            out.extend_from_slice(line);
        }
    }
    buffer.unmap();
    Ok(out)
}
