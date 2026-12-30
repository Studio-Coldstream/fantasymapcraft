//! A small tile atlas: CPU tiles uploaded once and drawn by the compositor from their slots.
//!
//! The atlas is one `Rgba8Unorm` array texture (architecture §5.4: never `…Srgb`, so blending
//! stays in sRGB-encoded values as in every back end), one layer of [`TILE`] × [`TILE`] pixels per
//! slot. A tile is a [`Pixels`] of at most [`TILE`] each way, premultiplied sRGB, as `render`
//! draws them (its `TILE` is the same 256); a smaller one (at the map's right or bottom edge)
//! takes the top-left of its slot. Tiles are named by a [`TileKey`] the host chooses.
//!
//! **Memory.** The atlas holds every slot at its size whether a tile is in it or not
//! ([`TileAtlas::bytes`], D135); the host sizes it from what its memory ledger leaves
//! ([`TileAtlas::bytes_of`]) and reports it. Residency is the host's: a full atlas refuses the
//! upload, and the host removes tiles itself (`ui-egui`'s canvas evicts the tile used longest ago
//! that is not on screen).

use std::collections::BTreeMap;

use fantasymapcraft_derive::Pixels;

use crate::{Gpu, GpuError};

/// The side of an atlas slot, and the largest tile, in pixels: `render`'s tile side.
pub const TILE: u32 = 256;
/// The most slots an atlas has (at most what the device allows for array layers).
pub const MAX_SLOTS: u32 = 256;

/// A tile's name: the static run (or other surface) it belongs to and its column and row in
/// that surface's tile grid. The compositor places tiles by pixel position, not by this key.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct TileKey {
    pub surface: u32,
    pub col: i32,
    pub row: i32,
}

/// Where a tile sits in the atlas.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Slot {
    pub layer: u32,
    pub width: u32,
    pub height: u32,
}

/// The tile atlas on one device.
#[derive(Debug)]
pub struct TileAtlas {
    texture: wgpu::Texture,
    view: wgpu::TextureView,
    slots: u32,
    tiles: BTreeMap<TileKey, Slot>,
    /// Free layers, lowest last, so the lowest free layer is reused first.
    free: Vec<u32>,
}

impl TileAtlas {
    /// An atlas of `slots` tiles: refused if `slots` is 0 or more than [`MAX_SLOTS`] or the
    /// device's array layers.
    pub fn new(gpu: &Gpu, slots: u32) -> Result<TileAtlas, GpuError> {
        gpu.usable()?;
        let max = MAX_SLOTS.min(gpu.caps().max_array_layers());
        if slots == 0 || slots > max {
            return Err(GpuError::TooMany { what: "tile slots", max });
        }
        if gpu.caps().max_texture_side() < TILE {
            return Err(GpuError::TooLarge { what: "tile", width: TILE, height: TILE, max: gpu.caps().max_texture_side() });
        }
        let texture = gpu.device().create_texture(&wgpu::TextureDescriptor {
            label: Some("fantasymapcraft-gpu tile atlas"),
            size: wgpu::Extent3d { width: TILE, height: TILE, depth_or_array_layers: slots },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor {
            label: Some("fantasymapcraft-gpu tile atlas"),
            dimension: Some(wgpu::TextureViewDimension::D2Array),
            ..Default::default()
        });
        Ok(TileAtlas { texture, view, slots, tiles: BTreeMap::new(), free: (0..slots).rev().collect() })
    }

    /// Uploads `tile` as `key`, replacing a tile of that key in its slot. Refused if a side is
    /// past [`TILE`] or every slot is taken ([`GpuError::AtlasFull`]).
    pub fn upload(&mut self, gpu: &Gpu, key: TileKey, tile: &Pixels) -> Result<(), GpuError> {
        gpu.usable()?;
        let (width, height) = (tile.width(), tile.height());
        if width > TILE || height > TILE {
            return Err(GpuError::TooLarge { what: "tile", width, height, max: TILE });
        }
        let layer = match self.tiles.get(&key) {
            Some(slot) => slot.layer,
            None => self.free.pop().ok_or(GpuError::AtlasFull { slots: self.slots })?,
        };
        gpu.queue().write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &self.texture,
                mip_level: 0,
                origin: wgpu::Origin3d { x: 0, y: 0, z: layer },
                aspect: wgpu::TextureAspect::All,
            },
            tile.rgba(),
            // A side is at most TILE (256), so a row is at most 1 KiB.
            wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(width * 4), rows_per_image: Some(height) },
            wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
        );
        self.tiles.insert(key, Slot { layer, width, height });
        Ok(())
    }

    /// Frees `key`'s slot; whether it was held.
    pub fn remove(&mut self, key: TileKey) -> bool {
        match self.tiles.remove(&key) {
            Some(slot) => {
                self.free.push(slot.layer);
                self.free.sort_unstable_by(|a, b| b.cmp(a));
                true
            }
            None => false,
        }
    }

    /// Frees every slot.
    pub fn clear(&mut self) {
        self.tiles.clear();
        self.free = (0..self.slots).rev().collect();
    }

    pub fn contains(&self, key: TileKey) -> bool {
        self.tiles.contains_key(&key)
    }

    /// How many tiles the atlas holds.
    pub fn len(&self) -> usize {
        self.tiles.len()
    }

    pub fn is_empty(&self) -> bool {
        self.tiles.is_empty()
    }

    pub fn slots(&self) -> u32 {
        self.slots
    }

    /// What an atlas of `slots` slots holds on the GPU, in bytes: four a pixel of every slot.
    pub const fn bytes_of(slots: u32) -> u64 {
        slots as u64 * TILE as u64 * TILE as u64 * 4
    }

    /// What this atlas holds on the GPU, in bytes, taken slots or not.
    pub fn bytes(&self) -> u64 {
        TileAtlas::bytes_of(self.slots)
    }

    pub(crate) fn slot(&self, key: TileKey) -> Option<Slot> {
        self.tiles.get(&key).copied()
    }

    pub(crate) fn view(&self) -> &wgpu::TextureView {
        &self.view
    }
}
