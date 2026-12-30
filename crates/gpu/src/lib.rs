//! FantasyMapCraft `gpu` (layer 6): the wgpu canvas compositor (architecture §5.2, §5.3).
//!
//! - [`device`]: [`Gpu`], the host's device and queue or a headless one for tests, with its
//!   [`Caps`] (`craft-gpu`'s `DeviceCaps` behind our own type);
//! - [`atlas`]: the [`TileAtlas`] of CPU tiles (premultiplied sRGB [`fantasymapcraft_derive::Pixels`]
//!   of at most [`TILE`] pixels a side);
//! - [`wet`]: the capsule wet pass, a [`WetOverlay`] holding one pending stroke's coverage (stable
//!   and tail layers) drawn from `brush`'s chain in stroke-local `f32`, redrawn on a view change,
//!   with its CPU reference and, natively, the shader's depth probe ([`probe_depths`]);
//! - [`lattice`]: lattice looks wet, the [`PageMirror`] of `brush`'s sample store (an `r32float`
//!   texture array with a page table) read by manual bilinear `textureLoad` with the saddle
//!   decider and the tone levels ([`LatticeLook`]), with its CPU reference;
//! - [`area`]: exact-area polygon fills: closed rings in quanta at their opacities, by the nonzero
//!   or even-odd rule, each pixel's coverage the area `render` gives it (P1-C1), with its CPU
//!   reference; a lattice stroke's dried tiles drawn from their dry contours with it
//!   ([`WetOverlay::encode_dry_tiles`]), and any other fill ([`WetOverlay::encode_area_fill`]);
//! - [`region`]: a region's wet edge: rings filled as they are by the positive winding rule (a
//!   land stroke's worker-computed rough edge with its smooth tip, P1-C2), or its outline displaced
//!   on the GPU before validation (H2; the comparison path), filled at eight samples a pixel, with
//!   their CPU references;
//! - [`noise`]: `brush`'s canonical noise in WGSL (the same 64-bit hash), and its probe;
//! - [`frame`]: a [`Frame`] of ordered runs (static, target and consequence, architecture §5.3) and
//!   the paper mask, and its CPU [`reference`];
//! - [`compositor`]: the [`Compositor`] that draws a frame into the host's target view, composing
//!   target and consequence runs offscreen first;
//! - [`readback`]: target textures and, natively, reading their pixels back.
//!
//! **Boundary.** This crate never depends on egui, eframe, egui-wgpu or `render`: the host (the
//! desktop app, later the rig) hands it plain wgpu handles (device, queue, target view and
//! format) and tile bytes it drew with `render`. It never creates a window or surface.
//!
//! **Status: P1-G3.** The device, the atlas, the static-run compositor with the paper mask,
//! readback (P1-G1); the capsule wet pass for the round nib and target runs that composite it,
//! tinted by one colour, between the static runs (P1-G2a); lattice looks from the mirrored sample
//! store with scratch pages per frame, the region's wet edge, and erasing while wet as
//! `× (1 − coverage)` of the target's own tiles (P1-G2b); the wet pass drawing a lattice stroke's
//! dried tiles from their dry contours by exact area, the same polygons `render` draws, in an area
//! layer every overlay has, standing in for the lattice's samples there (a pixel a tile line
//! cuts weighted by the parts' areas) and giving them back when one wets again, redrawn from the kept shapes on a view change (P1-C1). The display does not yet re-derive
//! contours at a finer tolerance when the view zooms in past the drawing zoom. Filled rings by the
//! positive rule for the worker-computed rough tail of a land stroke (P1-C2; still eight samples a
//! pixel, to move to the exact-area pass). Tiles are placed at whole pixels at their
//! own resolution; the overlay covers the canvas at whole pixels. The §5.3 compositor (P1-G3):
//! ordered runs, each target's surface composed from its own tiles and its pending strokes in
//! admission order per tile, consequence sets cross-faded, the run budget, the surfaces' memory
//! counted and bounded; the atlas, target and mask counted for the host's ledger (`ui-egui`'s GPU canvas, which sizes the atlas and evicts). The crate does not implement
//! `derive::Backend`: it composites tiles a back end drew and draws no display list items itself.
//!
//! wgpu reports invalid use by panicking from its default error handler. Every size, slot,
//! format, usage, dimension and sample count this crate is handed (tiles, frames, targets through
//! [`CanvasTarget`], textures to read back, overlays, chains and segment counts) is checked before
//! it reaches wgpu, so a refusal is a
//! [`GpuError`]. That holds for live resources of the [`Gpu`]'s own device only: a texture the
//! caller destroyed or a handle from another device still reaches wgpu; keeping them live and on one
//! device is the caller's part. A device that is watched ([`Gpu::watched`]) and lost is refused too
//! ([`GpuError::DeviceLost`]), wherever in a frame it goes; one that is not is wgpu's to panic on.

#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::unimplemented, clippy::todo, clippy::unreachable)]

pub mod area;
pub mod atlas;
pub mod compositor;
mod data;
pub mod device;
mod error;
pub mod frame;
mod health;
pub mod lattice;
pub mod noise;
pub mod readback;
pub mod region;
pub mod wet;

pub use area::{AreaFill, AreaLevel, FillRule};
pub use atlas::{MAX_SLOTS, TILE, TileAtlas, TileKey};
pub use compositor::{CanvasTarget, Compositor, DEFAULT_SURFACE_BUDGET};
pub use device::{AdapterChoice, Caps, Gpu};
pub use error::{GpuError, MAX_DETAIL};
pub use frame::{
    Cells, ConsequenceRun, Fade, Frame, MAX_FORM_MS, MAX_PLACEMENTS, MAX_RUNS, MAX_SETS, MAX_TARGET_RUNS, MAX_WET, PaperMask, Placed, Run, SetTile, StaticRun,
    T_FORM_MS, TargetRun, Wet, reference,
};
pub use health::{DeviceHealth, Fault, Recovery, RecoveryPolicy};
pub use lattice::{LatticeLook, PageMirror};
#[cfg(not(target_arch = "wasm32"))]
pub use noise::probe_noise;
#[cfg(not(target_arch = "wasm32"))]
pub use readback::read_back;
pub use readback::target_texture;
pub use region::{RegionReport, RegionSample};
#[cfg(not(target_arch = "wasm32"))]
pub use wet::probe_depths;
pub use wet::{LandFrame, LatticeUpdate, MAX_SEGMENTS_PER_DRAW, MAX_SEGMENTS_PER_FRAME, MAX_STROKE_SEGMENTS, WetOverlay, WetView};
