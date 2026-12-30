//! Tables for shaders as textures: records of `[u32; 4]` texels in an `Rgba32Uint` texture read with
//! `textureLoad`, since the WebGL2 downlevel has no storage buffers. Texel `i` is at
//! `(i mod DATA_WIDTH, i div DATA_WIDTH)`; the shaders' `data(i)` reads it.

use crate::{Gpu, GpuError};

/// The texels in one row of a table.
pub const DATA_WIDTH: u32 = 1024;
/// The texels in one row of a pass's output (points drawn one per texel).
pub const OUT_WIDTH: u32 = 256;

/// The texel of an `f32`, bit for bit.
pub(crate) fn f(v: f32) -> u32 {
    v.to_bits()
}

/// A 64-bit integer as its low and high 32 bits.
pub(crate) fn split(v: u64) -> [u32; 2] {
    [v as u32, (v >> 32) as u32]
}

/// The most texels a table may have on `gpu`.
pub(crate) fn max_texels(gpu: &Gpu) -> u64 {
    u64::from(DATA_WIDTH) * u64::from(gpu.caps().max_texture_side())
}

/// A table texture of `texels` (at least one texel, so it can always be bound). Refused past
/// [`max_texels`].
/// What `texture` holds on the GPU, in bytes: every texel of its first mip level (the crate makes
/// no other) in every layer, at its format's size (one byte for a format without a copy size, such
/// as a stencil): for the host's memory ledger (D135).
pub(crate) fn texture_bytes(texture: &wgpu::Texture) -> u64 {
    let texel = u64::from(texture.format().block_copy_size(None).unwrap_or(1));
    u64::from(texture.width()) * u64::from(texture.height()) * u64::from(texture.depth_or_array_layers()) * texel
}

pub(crate) fn table(gpu: &Gpu, label: &str, texels: &[[u32; 4]]) -> Result<wgpu::TextureView, GpuError> {
    let n = texels.len().max(1) as u64;
    if n > max_texels(gpu) {
        return Err(GpuError::TooMany { what: "table texels for one pass", max: u32::try_from(max_texels(gpu)).unwrap_or(u32::MAX) });
    }
    // At most max_texture_side rows, checked above.
    let rows = n.div_ceil(u64::from(DATA_WIDTH)) as u32;
    let width = if rows == 1 { n as u32 } else { DATA_WIDTH };
    let mut bytes = Vec::with_capacity((u64::from(width) * u64::from(rows) * 16) as usize);
    for t in texels {
        for v in t {
            bytes.extend_from_slice(&v.to_le_bytes());
        }
    }
    bytes.resize((u64::from(width) * u64::from(rows) * 16) as usize, 0);
    let texture = gpu.device().create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d { width, height: rows, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba32Uint,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    gpu.queue().write_texture(
        texture.as_image_copy(),
        &bytes,
        wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(width * 16), rows_per_image: Some(rows) },
        wgpu::Extent3d { width, height: rows, depth_or_array_layers: 1 },
    );
    Ok(texture.create_view(&wgpu::TextureViewDescriptor::default()))
}

/// An output texture for `n` points, one `format` texel each, [`OUT_WIDTH`] to a row; refused
/// past the device's texture side.
pub(crate) fn points_target(gpu: &Gpu, label: &str, n: u32, format: wgpu::TextureFormat) -> Result<wgpu::Texture, GpuError> {
    let rows = n.max(1).div_ceil(OUT_WIDTH);
    let max = gpu.caps().max_texture_side();
    if rows > max {
        return Err(GpuError::TooMany { what: "points in one pass", max: OUT_WIDTH.saturating_mul(max) });
    }
    Ok(gpu.device().create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d { width: OUT_WIDTH, height: rows, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    }))
}

/// A bind group layout entry for a texture at `binding`, unfilterable, of `sample_type`.
pub(crate) fn texture_entry(binding: u32, sample_type: wgpu::TextureSampleType, dimension: wgpu::TextureViewDimension) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
        ty: wgpu::BindingType::Texture { sample_type, view_dimension: dimension, multisampled: false },
        count: None,
    }
}

/// A bind group layout entry for a uniform buffer at `binding`.
pub(crate) fn uniform_entry(binding: u32) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
        ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None },
        count: None,
    }
}

/// A uniform buffer of `words` (each 4 bytes, `f32` or `u32` bits).
pub(crate) fn uniform(gpu: &Gpu, label: &str, words: &[u32]) -> wgpu::Buffer {
    let mut bytes = Vec::with_capacity(words.len() * 4);
    for w in words {
        bytes.extend_from_slice(&w.to_le_bytes());
    }
    // Uniform blocks are padded to 16 bytes.
    bytes.resize(bytes.len().div_ceil(16).max(1) * 16, 0);
    filled(gpu, label, bytes, wgpu::BufferUsages::UNIFORM)
}

/// A buffer of `bytes`, written through the queue: before the next submission. (wgpu's `create_buffer_init` maps the
/// buffer it made, and panics when the device was lost under it.)
pub(crate) fn filled(gpu: &Gpu, label: &str, mut bytes: Vec<u8>, usage: wgpu::BufferUsages) -> wgpu::Buffer {
    bytes.resize(bytes.len().next_multiple_of(wgpu::COPY_BUFFER_ALIGNMENT as usize), 0);
    let size = bytes.len() as u64;
    let buffer = gpu.device().create_buffer(&wgpu::BufferDescriptor {
        label: Some(label),
        size,
        usage: usage | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    if size > 0 {
        gpu.queue().write_buffer(&buffer, 0, &bytes);
    }
    buffer
}

/// The most probes a key of a [`hash_table`] may need (the table grows until it holds).
pub(crate) const MAX_TABLE_PROBES: u32 = 32;

/// The hash of a key of two `i32` in a [`hash_table`], as the shaders compute it (`page_hash`,
/// `cell_hash`).
pub(crate) fn hash2(x: i32, y: i32) -> u32 {
    let mut h = (x as u32).wrapping_mul(0x9e37_79b1) ^ (y as u32).wrapping_mul(0x85eb_ca77);
    h ^= h >> 15;
    h = h.wrapping_mul(0x2c1b_3c6d);
    h ^ (h >> 12)
}

/// An open-addressed hash table with linear probing of `entries` (a key and two values, not both
/// 0): a power of two of slots, at least twice the keys, grown until no key needs more than
/// [`MAX_TABLE_PROBES`] probes or the table would pass `max` texels. Each slot is `[x, y, value 0,
/// value 1]`, both values 0 when empty. Returns the slots, their count and the most probes a key
/// needs.
pub(crate) fn hash_table(entries: &[([i32; 2], [u32; 2])], max: u64) -> (Vec<[u32; 4]>, u32, u32) {
    let mut slots = (entries.len() as u32).saturating_mul(2).max(16).next_power_of_two();
    loop {
        let mut table = vec![[0u32; 4]; slots as usize];
        let mut worst = 0;
        for ([x, y], [s, t]) in entries {
            let h = hash2(*x, *y);
            let mut p = 0;
            while table[(h.wrapping_add(p) & (slots - 1)) as usize][2..] != [0u32, 0] {
                p += 1;
            }
            table[(h.wrapping_add(p) & (slots - 1)) as usize] = [*x as u32, *y as u32, *s, *t];
            worst = worst.max(p + 1);
        }
        if worst <= MAX_TABLE_PROBES || u64::from(slots) * 2 > max {
            return (table, slots, worst);
        }
        slots *= 2;
    }
}
