//! The capsule wet pass (CONCEPT §2.3, §2.4, §2.8; architecture §5.3): the live stroke under the
//! pen, drawn on the GPU from the same tapered capsules as `brush`'s dry body.
//!
//! A [`WetOverlay`] holds one pending stroke's coverage at the size of the canvas, for one target
//! (a [`TargetRun`](crate::TargetRun) tints it with the target's colour when composited). It is two
//! layers of two `Rgba8Unorm` textures each, one channel for each of the eight [`SAMPLES`] of every
//! pixel:
//!
//! - **stable**: the segments that no longer change as the stroke grows
//!   (`brush::Segment::provisional == false`, always a prefix of the chain), each drawn once and
//!   kept;
//! - **tail**: the provisional segments, a one-vertex chain's disc (a tap) and the predicted tip,
//!   cleared and drawn again on every update.
//!
//! The visible coverage is `max(stable, tail)` per sample, averaged over the eight samples. Each
//! sample is kept in 8 bits: blendable with `Max` on every back end (WebGL2 included), and rounding
//! is monotone, so the maximum of rounded values is the rounded maximum and drawing order and
//! batching never change a byte. Keeping the samples apart, rather than one averaged coverage per
//! pixel, makes the `Max` over capsules exact for their union at every sample ([`ramp`]). Memory: 8
//! bytes a pixel per layer.
//!
//! **The shader** (`wet.wgsl`) draws one instance per segment: a quad over the capsule's bounding
//! box grown by one pixel, whose fragments evaluate B.1 exactly as [`capsule_depth`] does (the
//! `|k| ≥ 1` branch with ties to the later end, `sqrt((1 − k)·(1 + k))`, a zero-length segment as its
//! larger end disc), in **stroke-local `f32` coordinates**: positions relative to the stroke's first
//! vertex, subtracted on the CPU in `f64`, so a stroke at the edge of the largest map is drawn as
//! precisely as one at the origin. The pixel → stroke-local affine (the stroke-local position of the
//! target's top-left corner and the quanta per pixel) is uploaded as `f32`. Coverage follows
//! [`sample_coverage`]: eight multisample positions, each an inside test ([`ramp`]), one channel
//! each, written with `Max` blending, which is exact for the union at every sample
//! (§2.3: `D = max d_seg`). Segments and taps whose dry body has no area
//! on the grid ([`has_area`], `brush::body`'s rule) are not drawn, so no ink is wet only.
//! Radii come from the [`Chain`] as `brush` computed them (end taper, smallest size, the Hand's
//! out-taper), so the shader has no recipe logic.
//!
//! **The view** ([`WetView`]) maps pixels to the map: the overlay is drawn at whole pixels of the
//! canvas. A zoom or pan redraws both layers from the segments kept on the CPU
//! ([`WetOverlay::set_view`]; CONCEPT §2.8 "on a view change the overlay is re-rendered"). There are
//! no per-target tiles yet (P1-G3).
//!
//! **Budgets.** At most [`MAX_SEGMENTS_PER_DRAW`] instances per draw call, [`MAX_SEGMENTS_PER_FRAME`]
//! new stable and tail segments per update, and [`MAX_STROKE_SEGMENTS`] stable segments per stroke
//! (`brush`'s default chain budget), each refused when passed, before anything reaches wgpu.
//!
//! **Lattice looks and regions** (P1-G2b). The same overlay draws a mark with a lattice look from
//! `brush`'s sample store ([`WetOverlay::encode_lattice`], [`crate::lattice`]) or a region's outline
//! with its rough edge displaced on the GPU ([`WetOverlay::encode_region`], [`crate::region`]),
//! into the same two layers, so a target run composites any of the three alike. An overlay holds
//! one stroke of one kind; another kind needs a [`WetOverlay::clear`] first.
//!
//! **The area layer and dried tiles** (P1-C1). Every overlay also has an area layer, one
//! `Rgba8Unorm` texture drawn by exact area ([`crate::area`]). For a lattice-look stroke, a tile
//! whose dry ink the host has (when `brush::ready` holds for it) is handed over with its ink shapes
//! ([`WetOverlay::encode_dry_tiles`]): from then on the overlay draws those polygons, the ones the
//! painted builder hands `render`, by area and composed by area (`1 − Π (1 − opacity × area)`, as
//! `render` lays one fill per level), in place of the samples that lie in the tile. So wet and dry
//! are the same polygons there, at any view, and differ only in how each rasterises them. The
//! provisional tail and the tip keep the lattice pass. A pixel on the line between a dried tile and
//! a wet one is the two parts weighted by their areas, each composed by its own rule
//! ([`combine`]), so ink that is the same on both sides neither gaps nor darkens there. Such a
//! pixel follows that rule, not C10's whole-pixel rule: with more than one level the two differ,
//! by at most the bound [`combine`] states, on pixels some level's edge crosses. The area
//! layer is drawn from every dried tile's shapes together, so a pixel on a line between two dried
//! tiles sums both sides' edges (the shared cut edges cancel) and has the whole shape's area. The
//! sample layers go on being drawn under dried tiles, so a tile handed back as wet (the tail came
//! back over it) shows its lattice at once, as if it had never dried. A stroke without a lattice
//! look may lay a fill of its own over its samples ([`WetOverlay::encode_area_fill`]).
//!
//! **Land edge v2** ([`WetOverlay::encode_land`], [`LandFrame`]). A land stroke's frame is its
//! outline displaced on the GPU in the sample layers and the worker's validated rings in the area
//! layer as a fill whose domain is the canvas less the zone near the pen: [`combine`] shows the
//! validated rings by area outside the zone, the displaced samples inside it, and a pixel the
//! zone's rim crosses as the two weighted by their areas (the rule of a dried tile's line). The
//! validated rings are not clipped to the domain, so on a pixel both the rim and the validated edge
//! cross, the validated part is its area over the whole pixel, capped at the domain's: off by at most
//! the zone's area in that pixel, on a few edge pixels a frame.

use fantasymapcraft_base::canon;
use fantasymapcraft_base::{Mu, ObjectId, QUANTA_PER_MU};
use fantasymapcraft_brush::{
    BodyBudget, Chain, ChainVertex, DEFAULT_MAX_CHAIN_VERTICES, DEFAULT_MAX_DISC_VERTICES, TaperedSeg, capsule_depth, segment_has_area,
};
use fantasymapcraft_derive::MAX_RASTER_SIDE;
use fantasymapcraft_geom::{BooleanBudget, GridPoint, MultiPolygon};
use fantasymapcraft_marks::TileKey as MapTile;
use fantasymapcraft_marks::contour::Samples;
use fantasymapcraft_marks::{Frame as SamplerFrame, PageKey, SampleStore, Sampler};
use fantasymapcraft_region::EdgeGeometry;

use crate::area::{AreaFill, AreaLevel, AreaPipelines, FillRule};
use crate::lattice::{LatticeDraw, LatticeLook, Mode as LatticeMode, PageMirror};
use crate::region::{FactorTable, RegionDraw, RegionPipelines, RegionReport};
use crate::{Gpu, GpuError};

/// The format of both layers: one channel per sample.
pub const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;
/// The most segments one draw call draws.
pub const MAX_SEGMENTS_PER_DRAW: u32 = 4096;
/// The most segments one update draws: the new stable ones and the whole tail.
pub const MAX_SEGMENTS_PER_FRAME: u32 = 16384;
/// The most stable segments a stroke may have: `brush`'s default chain budget.
pub const MAX_STROKE_SEGMENTS: u32 = fantasymapcraft_brush::DEFAULT_MAX_CHAIN_VERTICES;

/// The largest magnitude, in quanta, of any value the shader is handed (stroke-local coordinates,
/// radii, the view's corner): 2³², twice the largest map's span, so squares and their sums stay far
/// inside `f32` (2³² squared is 2⁶⁴, against `f32`'s 2¹²⁸) and every value is representable.
pub const MAX_LOCAL: f64 = 4_294_967_296.0;
/// The fewest quanta per pixel a view may have (2⁻¹⁶): a quantum then spans 65 536 pixels.
pub const MIN_QUANTA_PER_PX: f64 = 1.0 / 65_536.0;
/// The most quanta per pixel a view may have (2²⁴): the largest map is then a few hundred pixels.
pub const MAX_QUANTA_PER_PX: f64 = 16_777_216.0;
/// The most bytes [`reference_coverage`] allocates.
pub const MAX_REFERENCE_BYTES: u64 = 1 << 27;

/// The samples of every pixel, relative to its centre, in pixels: the standard eight-sample
/// pattern of multisampling (positions in sixteenths, as Direct3D and Vulkan place them).
pub const SAMPLES: [[f64; 2]; 8] = [
    [1.0 / 16.0, -3.0 / 16.0],
    [-1.0 / 16.0, 3.0 / 16.0],
    [5.0 / 16.0, 1.0 / 16.0],
    [-3.0 / 16.0, -5.0 / 16.0],
    [-5.0 / 16.0, 5.0 / 16.0],
    [-7.0 / 16.0, -1.0 / 16.0],
    [3.0 / 16.0, 7.0 / 16.0],
    [7.0 / 16.0, -7.0 / 16.0],
];
/// The bytes of one segment instance: its quad (4 × f32), its ends (4 × f32), its radii (2 × f32).
const INSTANCE_BYTES: u64 = 40;
/// The bytes of one probe instance: ends (4 × f32), radii (2 × f32), point (2 × f32).
#[cfg(not(target_arch = "wasm32"))]
const PROBE_BYTES: u64 = 32;

const SHADER: &str = include_str!("wet.wgsl");

/// How the canvas's pixels lie on the map: pixel (`x`, `y`) covers the square of side
/// `quanta_per_px` whose top-left corner is `origin + (x, y) · quanta_per_px`, in grid quanta, `y`
/// down on both (as `render` maps them).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WetView {
    origin: [f64; 2],
    quanta_per_px: f64,
}

impl WetView {
    /// Refused unless `origin` is finite and `quanta_per_px` from [`MIN_QUANTA_PER_PX`] to
    /// [`MAX_QUANTA_PER_PX`].
    pub fn new(origin: [f64; 2], quanta_per_px: f64) -> Result<WetView, GpuError> {
        if origin.iter().all(|v| v.is_finite()) && (MIN_QUANTA_PER_PX..=MAX_QUANTA_PER_PX).contains(&quanta_per_px) {
            Ok(WetView { origin, quanta_per_px })
        } else {
            Err(GpuError::OutOfRange { field: "wet view" })
        }
    }

    pub fn origin(&self) -> [f64; 2] {
        self.origin
    }

    pub fn quanta_per_px(&self) -> f64 {
        self.quanta_per_px
    }

    /// The map position, in quanta, of the centre of pixel (`x`, `y`).
    pub fn centre(&self, x: u32, y: u32) -> [f64; 2] {
        [self.origin[0] + (f64::from(x) + 0.5) * self.quanta_per_px, self.origin[1] + (f64::from(y) + 0.5) * self.quanta_per_px]
    }
}

/// One sample of the antialiasing rule: inside (1) where the pass depth is positive (B.1: `D > 0`
/// is exactly the body), else 0. As a multisampled pixel's samples are, so the `Max` over
/// capsules is the union's inside test at every sample: overlapping, crossing and tangent strokes
/// are exact there (a soft ramp of `D` is not: `D` is a pass depth, near 0 where two passes meet
/// inside the union, B.2).
pub fn ramp(depth_px: f64) -> f64 {
    if depth_px > 0.0 { 1.0 } else { 0.0 }
}

/// The antialiasing rule for one capsule at pixel (`x`, `y`): [`ramp`] at each of the eight
/// [`SAMPLES`], as eight-sample multisampling resolves. Its error against the pixel's area
/// inside the body is that of eight point samples: in steps of 1/8, and a stroke much thinner
/// than a pixel shows only through the samples that fall inside it (1/8 each). The shader computes
/// the same in `f32`; a sample within `f32` rounding of the outline may differ.
pub fn sample_coverage(seg: &TaperedSeg, view: &WetView, x: u32, y: u32) -> [f64; 8] {
    let [cx, cy] = view.centre(x, y);
    let s = view.quanta_per_px;
    SAMPLES.map(|[ox, oy]| ramp(capsule_depth(seg, [cx + ox * s, cy + oy * s]).0 / s))
}

/// The antialiasing rule as one pixel's coverage by one capsule: the mean of [`sample_coverage`].
/// The overlay keeps the samples apart and takes their `Max` over capsules.
pub fn coverage(seg: &TaperedSeg, view: &WetView, x: u32, y: u32) -> f64 {
    sample_coverage(seg, view, x, y).iter().sum::<f64>() / 8.0
}

/// A pixel's coverage, 0 to 255, from its eight samples as the layers keep them: their mean,
/// rounded to nearest.
pub fn mean(samples: [u8; 8]) -> u8 {
    // At most 8 × 255 + 4.
    ((samples.iter().map(|s| u16::from(*s)).sum::<u16>() + 4) / 8) as u8
}

/// Whether the dry body gives a segment from `a` (radius `ra`) to `b` (radius `rb`) any area, at
/// flattening tolerance `tolerance` in quanta: `brush::body::segment_has_area`, the one rule for
/// this (issue #55), within `brush`'s default disc budget. A tap is `a = b`. A segment that rule
/// refuses (a disc over its budget or off the grid, a radius or tolerance that is not a usable
/// number) is not degenerate here: it is drawn, and the dry side refuses it as a whole.
pub fn has_area(a: [i64; 2], ra: f64, b: [i64; 2], rb: f64, tolerance: f64) -> bool {
    let budget = BodyBudget {
        max_chain_vertices: DEFAULT_MAX_CHAIN_VERTICES,
        max_disc_vertices: DEFAULT_MAX_DISC_VERTICES,
        max_vertices_per_mu: u32::MAX,
        boolean: BooleanBudget::default(),
    };
    // Quanta to map units and back are exact: a quantum is a power of two of a map unit.
    let tolerance = Mu(tolerance / QUANTA_PER_MU as f64);
    segment_has_area(GridPoint::new(a[0], a[1]), ra, GridPoint::new(b[0], b[1]), rb, tolerance, &budget).unwrap_or(true)
}

/// `c` (0 to 1) as the 8-bit value a unorm channel keeps, rounded to nearest. A GPU may round
/// differently by one.
pub fn quantise(c: f64) -> u8 {
    (c.clamp(0.0, 1.0) * 255.0).round() as u8
}

/// The whole pixels a segment can cover in a `width × height` target: its bounding box grown by one
/// pixel, clipped to the target, as `[left, top, right, bottom)`; `None` when nothing is left.
fn pixel_rect(seg: &TaperedSeg, view: &WetView, width: u32, height: u32) -> Option<[u32; 4]> {
    let r = seg.r0.max(seg.r1);
    let s = view.quanta_per_px;
    let to_px = |v: f64, o: f64, max: u32| ((v - o) / s).clamp(-1.0, f64::from(max) + 1.0);
    let x0 = (to_px(seg.a[0].min(seg.b[0]) - r, view.origin[0], width) - 1.0).floor().max(0.0) as u32;
    let y0 = (to_px(seg.a[1].min(seg.b[1]) - r, view.origin[1], height) - 1.0).floor().max(0.0) as u32;
    let x1 = ((to_px(seg.a[0].max(seg.b[0]) + r, view.origin[0], width) + 1.0).ceil().min(f64::from(width))).max(0.0) as u32;
    let y1 = ((to_px(seg.a[1].max(seg.b[1]) + r, view.origin[1], height) + 1.0).ceil().min(f64::from(height))).max(0.0) as u32;
    (x0 < x1 && y0 < y1).then_some([x0, y0, x1, y1])
}

/// Refused unless a reference raster of `width × height` fits: a side from 1 to `derive`'s raster
/// ceiling, at most [`MAX_REFERENCE_BYTES`].
pub(crate) fn check_reference(width: u32, height: u32) -> Result<(), GpuError> {
    if !(1..=MAX_RASTER_SIDE).contains(&width) || !(1..=MAX_RASTER_SIDE).contains(&height) || u64::from(width) * u64::from(height) * 8 > MAX_REFERENCE_BYTES {
        return Err(GpuError::TooLarge { what: "reference raster", width, height, max: MAX_RASTER_SIDE });
    }
    Ok(())
}

/// The CPU reference of the layers: the samples of every pixel of a `width × height` target in
/// `view` from `segments`, each the largest over segments of its [`sample_coverage`] in `f64`,
/// rounded by [`quantise`]; rows top to bottom. Refused if a side is 0
/// or past `derive`'s raster ceiling, or the raster would pass [`MAX_REFERENCE_BYTES`].
pub fn reference_samples(segments: &[TaperedSeg], view: &WetView, width: u32, height: u32) -> Result<Vec<[u8; 8]>, GpuError> {
    check_reference(width, height)?;
    let stride = width as usize;
    let mut out = vec![[0_u8; 8]; stride * height as usize];
    for seg in segments {
        let Some([x0, y0, x1, y1]) = pixel_rect(seg, view, width, height) else { continue };
        for y in y0..y1 {
            for x in x0..x1 {
                let c = sample_coverage(seg, view, x, y).map(quantise);
                let px = &mut out[y as usize * stride + x as usize];
                *px = std::array::from_fn(|i| px[i].max(c[i]));
            }
        }
    }
    Ok(out)
}

/// [`reference_samples`] as each pixel's coverage, their [`mean`].
pub fn reference_coverage(segments: &[TaperedSeg], view: &WetView, width: u32, height: u32) -> Result<Vec<u8>, GpuError> {
    Ok(reference_samples(segments, view, width, height)?.into_iter().map(mean).collect())
}

/// A segment for the shader: its ends local to `origin` (subtracted in `f64`) and its radii, as
/// `f32`; `None` unless every value is within [`MAX_LOCAL`].
fn localised(seg: &TaperedSeg, origin: [f64; 2]) -> Option<[f32; 6]> {
    let v = [seg.a[0] - origin[0], seg.a[1] - origin[1], seg.b[0] - origin[0], seg.b[1] - origin[1], seg.r0, seg.r1];
    v.iter().all(|x| x.is_finite() && x.abs() <= MAX_LOCAL).then(|| v.map(|x| x as f32))
}

/// The view's corner local to `origin`, as `f32`; `None` past [`MAX_LOCAL`].
fn corner(view: &WetView, origin: [f64; 2]) -> Option<[f32; 2]> {
    let c = [view.origin[0] - origin[0], view.origin[1] - origin[1]];
    c.iter().all(|x| x.abs() <= MAX_LOCAL).then(|| c.map(|x| x as f32))
}

/// One pending stroke's coverage for one target (see the [module](self) docs).
#[derive(Debug)]
pub struct WetOverlay {
    target: ObjectId,
    width: u32,
    height: u32,
    view: WetView,
    /// The stroke's first vertex, in quanta: the stroke-local origin. `None` before a stroke.
    origin: Option<[f64; 2]>,
    /// The stroke's flattening tolerance τ, in quanta, which decides degenerate segments.
    tolerance: Option<f64>,
    /// How many of the chain's segments are stable and handled (drawn, or dropped as degenerate).
    stable_seen: usize,
    /// The stable segments drawn (those with area in the dry body).
    stable: Vec<TaperedSeg>,
    tail: Vec<TaperedSeg>,
    layout: wgpu::BindGroupLayout,
    pipeline: wgpu::RenderPipeline,
    /// Each layer is two textures, samples 0–3 and 4–7.
    stable_layer: [(wgpu::Texture, wgpu::TextureView); 2],
    tail_layer: [(wgpu::Texture, wgpu::TextureView); 2],
    /// What the stroke is drawn from besides capsules.
    content: Content,
    /// The region pass's pipelines, made at the first region update and kept.
    region_pipelines: Option<RegionPipelines>,
    /// The area layer: one opacity a pixel (in every channel), exact area coverage
    /// ([`crate::area`]), added to the samples' mean.
    area_layer: (wgpu::Texture, wgpu::TextureView),
    /// The area pass's pipelines, made at its first use and kept.
    area_pipelines: Option<AreaPipelines>,
    /// A lattice-look stroke's dried tiles: each level's ink shapes in the tile, lowest first.
    dry: std::collections::BTreeMap<MapTile, Vec<MultiPolygon>>,
    /// A fill handed over with [`WetOverlay::encode_area_fill`].
    area_fill: Option<AreaFill>,
    /// Land edge v2: the factors of the result last shown, by the key the host gave them
    /// ([`LandFrame::factors`]); `None` inside when they could not go to the GPU.
    factors: Option<(u64, Option<FactorTable>)>,
    /// The most corners a result's factors may have here ([`WetOverlay::set_factor_cap`]).
    factor_cap: usize,
}

/// Mirrors `update`'s pages into `lattice` ([`PageMirror::sync`], which refuses with nothing
/// changed); the pages the stable layer is redrawn over (the uploaded ones and the previous and
/// current scratch pages) and the current scratch pages.
fn sync_pages<S: Samples>(gpu: &Gpu, lattice: &mut LatticeDraw, update: &LatticeUpdate<'_, S>) -> Result<(Vec<PageKey>, Vec<PageKey>), GpuError> {
    let before: Vec<PageKey> = lattice.mirror.scratch_pages().collect();
    let uploaded = lattice.mirror.sync(gpu, update.stable, update.dirty, &update.scratch)?;
    let now: Vec<PageKey> = lattice.mirror.scratch_pages().collect();
    let stable = uploaded.into_iter().chain(before).chain(now.iter().copied()).collect::<std::collections::BTreeSet<_>>().into_iter().collect();
    Ok((stable, now))
}

/// A region's outline from `geometry`, displaced (multiplied by `factors` when given) on the
/// GPU, and checked against `view`, with nothing recorded on the overlay; the region pipelines are
/// made at the first call and kept.
fn prepare_region(
    gpu: &Gpu,
    pipes: &mut Option<RegionPipelines>,
    view: &WetView,
    geometry: &EdgeGeometry,
    factors: Option<&FactorTable>,
) -> Result<Option<RegionDraw>, GpuError> {
    let pipes = pipes.get_or_insert_with(|| RegionPipelines::new(gpu));
    let region = RegionDraw::new(gpu, pipes, geometry, factors)?;
    if region.as_ref().is_some_and(|r| !r.fits(view)) {
        return Err(GpuError::OutOfRange { field: "view (too far from the region for the GPU)" });
    }
    Ok(region)
}

/// What an overlay's stroke is drawn from.
#[derive(Debug)]
enum Content {
    /// Capsules from a chain (the stable and tail segments kept on the overlay).
    Capsules,
    /// A lattice look from the sample store's mirror; the capsules kept are its flat segments.
    Lattice(Box<LatticeDraw>),
    /// A region's outline with its rough edge; `None` for an empty region.
    Region(Option<Box<RegionDraw>>),
}

/// One update of a lattice-look stroke ([`WetOverlay::encode_lattice`]): the store's stable pages
/// (any [`Samples`]: a `brush::SampleStore`, or a `brush::SampleGrid` for tools), the stable pages
/// changed since the last update (the store's drained dirty list), the scratch pages, and the
/// segments shown as a flat body this frame (the sampler's overflow, R16), which follow the dry
/// body's rule for a segment with area ([`has_area`]) at the stroke's flattening `tolerance`.
#[derive(Clone, Debug)]
pub struct LatticeUpdate<'a, S: Samples> {
    pub look: &'a LatticeLook,
    pub stable: &'a S,
    pub dirty: &'a [PageKey],
    pub scratch: Vec<(PageKey, &'a [f32])>,
    pub flat: Vec<TaperedSeg>,
    /// The stroke's τ (`brush::Evaluator::tolerance`).
    pub tolerance: Mu,
}

impl<'a> LatticeUpdate<'a, SampleStore> {
    /// The update after a sampler's call that returned `frame`, with the dirty pages the caller
    /// drained from its store (`brush::SampleStore::drain_dirty`; the dry side reads the same list):
    /// its stable and scratch pages, and as flat body the stable segments not sampled yet and, when
    /// the tail did not fit, the tail.
    pub fn of_sampler(look: &'a LatticeLook, sampler: &'a Sampler, frame: &SamplerFrame, dirty: &'a [PageKey]) -> Self {
        let mut flat: Vec<TaperedSeg> = sampler.segments().get(frame.flat_body.clone()).unwrap_or(&[]).iter().map(|s| s.capsule).collect();
        if frame.tail_flat {
            flat.extend(sampler.tail().iter().map(|s| s.capsule));
        }
        let tolerance = sampler.chain().evaluator().tolerance();
        LatticeUpdate { look, stable: sampler.store(), dirty, scratch: sampler.store().scratch_pages().collect(), flat, tolerance }
    }
}

/// Which layer a pass draws into.
#[derive(Clone, Copy)]
enum Layer {
    Stable,
    Tail,
}

impl WetOverlay {
    /// An empty overlay of `width × height` pixels for `target`, drawn in `view`. Refused if a side
    /// is 0 or past the device's texture side or `derive`'s raster ceiling.
    pub fn new(gpu: &Gpu, target: ObjectId, width: u32, height: u32, view: WetView) -> Result<WetOverlay, GpuError> {
        gpu.usable()?;
        let max = gpu.caps().max_texture_side().min(MAX_RASTER_SIDE);
        if !(1..=max).contains(&width) || !(1..=max).contains(&height) {
            return Err(GpuError::TooLarge { what: "wet overlay", width, height, max });
        }
        let device = gpu.device();
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: Some("fantasymapcraft-gpu wet"), entries: &[uniform_entry()] });
        let attributes = wgpu::vertex_attr_array![0 => Float32x4, 1 => Float32x4, 2 => Float32x2];
        let max_blend = wgpu::BlendComponent { src_factor: wgpu::BlendFactor::One, dst_factor: wgpu::BlendFactor::One, operation: wgpu::BlendOperation::Max };
        let pipeline = pipeline(
            device,
            &layout,
            ("vs_segment", "fs_segment"),
            wgpu::VertexBufferLayout { array_stride: INSTANCE_BYTES, step_mode: wgpu::VertexStepMode::Instance, attributes: &attributes },
            wgpu::PrimitiveTopology::TriangleList,
            &std::array::from_fn::<_, 2, _>(|_| wgpu::ColorTargetState {
                format: FORMAT,
                blend: Some(wgpu::BlendState { color: max_blend, alpha: max_blend }),
                write_mask: wgpu::ColorWrites::ALL,
            }),
        );
        let layer = |label| {
            let texture = device.create_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size: wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: FORMAT,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_SRC,
                view_formats: &[],
            });
            let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
            (texture, view)
        };
        let overlay = WetOverlay {
            target,
            width,
            height,
            view,
            origin: None,
            tolerance: None,
            stable_seen: 0,
            stable: Vec::new(),
            tail: Vec::new(),
            layout,
            pipeline,
            stable_layer: [layer("fantasymapcraft-gpu wet stable"), layer("fantasymapcraft-gpu wet stable")],
            tail_layer: [layer("fantasymapcraft-gpu wet tail"), layer("fantasymapcraft-gpu wet tail")],
            content: Content::Capsules,
            region_pipelines: None,
            area_layer: layer("fantasymapcraft-gpu wet area"),
            area_pipelines: None,
            dry: std::collections::BTreeMap::new(),
            area_fill: None,
            factors: None,
            factor_cap: crate::region::MAX_FACTOR_CORNERS,
        };
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("fantasymapcraft-gpu wet") });
        overlay.encode_layer(gpu, &mut encoder, Layer::Stable, true, &[]);
        overlay.encode_layer(gpu, &mut encoder, Layer::Tail, true, &[]);
        overlay.encode_clear_area(&mut encoder);
        gpu.queue().submit([encoder.finish()]);
        Ok(overlay)
    }

    /// What the overlay holds on the GPU, in bytes (D135: every texture at its size, for the
    /// host's memory ledger): its four sample textures and its area layer (20 bytes a pixel), and
    /// what its content keeps there: a lattice look's page mirror, a region's displaced points and
    /// tables, a land frame's factor table.
    pub fn bytes(&self) -> u64 {
        let layers = self.stable_layer.iter().chain(&self.tail_layer).chain(std::iter::once(&self.area_layer));
        let mut total = layers.fold(0_u64, |t, (texture, _)| t.saturating_add(crate::data::texture_bytes(texture)));
        total = total.saturating_add(match &self.content {
            Content::Capsules | Content::Region(None) => 0,
            Content::Lattice(l) => l.mirror.bytes(),
            Content::Region(Some(r)) => r.bytes(),
        });
        if let Some((_, Some(table))) = &self.factors {
            total = total.saturating_add(table.bytes());
        }
        total
    }

    /// The target whose run this overlay is.
    pub fn target(&self) -> ObjectId {
        self.target
    }

    pub fn width(&self) -> u32 {
        self.width
    }

    pub fn height(&self) -> u32 {
        self.height
    }

    pub fn view(&self) -> WetView {
        self.view
    }

    /// The stable segments drawn so far, in quanta.
    pub fn stable_segments(&self) -> &[TaperedSeg] {
        &self.stable
    }

    /// The tail's segments as last drawn, in quanta (the predicted tip last).
    pub fn tail_segments(&self) -> &[TaperedSeg] {
        &self.tail
    }

    /// Records the stroke as `chain` now stands into `encoder`: its stable segments not handled yet
    /// into the stable layer, and the tail layer cleared and drawn from the provisional segments
    /// (or a one-vertex chain's disc) and, if given, the `predicted` tip (`stroke::Tail::predicted`,
    /// in quanta) as one segment from the chain's last vertex with its radius at both ends.
    /// `tolerance` is the stroke's τ (`brush::Evaluator::tolerance`): a segment or tap whose dry
    /// body has no area ([`has_area`]) is not drawn, so no ink is wet only.
    ///
    /// The first non-empty chain fixes the stroke's first vertex (the stroke-local origin) and its
    /// tolerance until [`WetOverlay::clear`]. Refused, with nothing recorded: a chain that starts
    /// elsewhere or a tolerance that changed (a new stroke needs a clear first), a tolerance that is
    /// not finite and positive, fewer stable segments than already handled, a radius that is not
    /// finite and from 0 to [`MAX_LOCAL`], a predicted tip that is not finite, a value for the shader past
    /// [`MAX_LOCAL`] once local, more than [`MAX_STROKE_SEGMENTS`] stable segments, or more than
    /// [`MAX_SEGMENTS_PER_FRAME`] to draw. The overlay's state assumes the encoder is submitted.
    pub fn encode_update(
        &mut self,
        gpu: &Gpu,
        encoder: &mut wgpu::CommandEncoder,
        chain: &Chain,
        tolerance: Mu,
        predicted: Option<[f64; 2]>,
    ) -> Result<(), GpuError> {
        gpu.usable()?;
        if !matches!(self.content, Content::Capsules) {
            return Err(GpuError::OutOfRange { field: "stroke kind (a new stroke needs a clear)" });
        }
        // × 1024 is exact (a power of two).
        let tau = tolerance.0 * QUANTA_PER_MU as f64;
        if !(tau.is_finite() && tau > 0.0) || self.tolerance.is_some_and(|t| t != tau) {
            return Err(GpuError::OutOfRange { field: "stroke tolerance" });
        }
        if chain.vertices.iter().any(|v| !(v.radius.is_finite() && (0.0..=MAX_LOCAL).contains(&v.radius))) {
            return Err(GpuError::OutOfRange { field: "chain radius" });
        }
        if predicted.is_some_and(|p| !p.iter().all(|v| v.is_finite())) {
            return Err(GpuError::OutOfRange { field: "predicted tip" });
        }
        let Some(first) = chain.vertices.first() else {
            // Nothing of the stroke yet: only the tail is cleared.
            self.tail.clear();
            self.encode_layer(gpu, encoder, Layer::Tail, true, &[]);
            return Ok(());
        };
        let start = [first.pos.x as f64, first.pos.y as f64];
        if self.origin.is_some_and(|o| o != start) {
            return Err(GpuError::OutOfRange { field: "chain start (a new stroke needs a clear)" });
        }
        let segments: Vec<_> = chain.segments().collect();
        let stable = segments.iter().take_while(|s| !s.provisional).count();
        if stable > MAX_STROKE_SEGMENTS as usize {
            return Err(GpuError::TooMany { what: "segments in one stroke", max: MAX_STROKE_SEGMENTS });
        }
        if stable < self.stable_seen {
            return Err(GpuError::OutOfRange { field: "stable segments (fewer than already drawn)" });
        }
        // The new stable and provisional segments, a tap and the predicted tip.
        if segments.len() - self.stable_seen + 2 > MAX_SEGMENTS_PER_FRAME as usize {
            return Err(GpuError::TooMany { what: "stroke segments to draw in one frame", max: MAX_SEGMENTS_PER_FRAME });
        }
        let grid = |v: &fantasymapcraft_brush::ChainVertex| [v.pos.x, v.pos.y];
        let vertices = &chain.vertices;
        // Segment i runs from vertex i to i + 1; only those with area in the dry body are drawn.
        let drawn = |range: std::ops::Range<usize>| -> Vec<TaperedSeg> {
            range
                .filter_map(|i| {
                    let (a, b, seg) = (vertices.get(i)?, vertices.get(i + 1)?, segments.get(i)?);
                    has_area(grid(a), a.radius, grid(b), b.radius, tau).then_some(seg.capsule)
                })
                .collect()
        };
        let fresh = drawn(self.stable_seen..stable);
        let mut tail = drawn(stable..segments.len());
        if let [only] = vertices[..] {
            let at = [only.pos.x as f64, only.pos.y as f64];
            if has_area(grid(&only), only.radius, grid(&only), only.radius, tau) {
                tail.push(TaperedSeg { a: at, b: at, r0: only.radius, r1: only.radius });
            }
        }
        if let (Some(p), Some(last)) = (predicted, vertices.last()) {
            // The tip on the grid, as the dry body would have it once written.
            let on_grid = canon::to_grid(p[0]).zip(canon::to_grid(p[1]));
            if on_grid.is_none_or(|(x, y)| has_area(grid(last), last.radius, [x, y], last.radius, tau)) {
                tail.push(TaperedSeg { a: [last.pos.x as f64, last.pos.y as f64], b: p, r0: last.radius, r1: last.radius });
            }
        }
        if fresh.iter().chain(&tail).any(|seg| localised(seg, start).is_none()) || corner(&self.view, start).is_none() {
            return Err(GpuError::OutOfRange { field: "stroke position (too far from its start for the GPU)" });
        }
        self.origin = Some(start);
        self.tolerance = Some(tau);
        if !fresh.is_empty() {
            self.encode_layer(gpu, encoder, Layer::Stable, false, &fresh);
        }
        self.encode_layer(gpu, encoder, Layer::Tail, true, &tail);
        self.stable_seen = stable;
        self.stable.extend(fresh);
        self.tail = tail;
        Ok(())
    }

    /// [`WetOverlay::encode_update`] in an encoder of its own, submitted.
    pub fn update(&mut self, gpu: &Gpu, chain: &Chain, tolerance: Mu, predicted: Option<[f64; 2]>) -> Result<(), GpuError> {
        gpu.usable()?;
        let mut encoder = gpu.device().create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("fantasymapcraft-gpu wet") });
        self.encode_update(gpu, &mut encoder, chain, tolerance, predicted)?;
        gpu.queue().submit([encoder.finish()]);
        Ok(())
    }

    /// [`WetOverlay::update`] from a stroke as a host's stroke session holds it: the chain's
    /// `stable` vertices (`brush::IncrementalChain::stable_vertices`) and its provisional `tail`,
    /// which starts at the last stable vertex (empty once the stroke is finished), joined as
    /// `IncrementalChain::chain` joins them.
    pub fn update_parts(
        &mut self,
        gpu: &Gpu,
        stable: &[ChainVertex],
        tail: &[ChainVertex],
        tolerance: Mu,
        predicted: Option<[f64; 2]>,
    ) -> Result<(), GpuError> {
        gpu.usable()?;
        let stable_segments = stable.len().saturating_sub(1);
        let vertices = if tail.is_empty() { stable.to_vec() } else { stable.iter().take(stable_segments).chain(tail).copied().collect() };
        self.update(gpu, &Chain { vertices, stable_segments }, tolerance, predicted)
    }

    /// Records a view change: both layers cleared and drawn again in `view` from the segments kept
    /// (every stable segment, then the tail as last drawn), in draws of at most
    /// [`MAX_SEGMENTS_PER_DRAW`]. Refused, with nothing recorded, if the view's corner is past
    /// [`MAX_LOCAL`] from the stroke's start.
    pub fn encode_set_view(&mut self, gpu: &Gpu, encoder: &mut wgpu::CommandEncoder, view: WetView) -> Result<(), GpuError> {
        gpu.usable()?;
        if let Some(o) = self.origin
            && corner(&view, o).is_none()
        {
            return Err(GpuError::OutOfRange { field: "view (too far from the stroke for the GPU)" });
        }
        if let Content::Region(Some(region)) = &self.content
            && !region.fits(&view)
        {
            return Err(GpuError::OutOfRange { field: "view (too far from the region for the GPU)" });
        }
        // A fill past its budgets at the new view is refused before anything is recorded.
        if let Some(fill) = self.current_fill()? {
            crate::area::check(gpu, &fill, &view, self.width, self.height)?;
        }
        self.view = view;
        match &self.content {
            Content::Capsules => {
                self.encode_layer(gpu, encoder, Layer::Stable, true, &self.stable);
                self.encode_layer(gpu, encoder, Layer::Tail, true, &self.tail);
            }
            Content::Lattice(_) => self.encode_lattice_layers(gpu, encoder),
            Content::Region(region) => {
                self.encode_layer(gpu, encoder, Layer::Stable, true, &[]);
                self.encode_layer(gpu, encoder, Layer::Tail, true, &[]);
                if let (Some(region), Some(pipes)) = (region, &self.region_pipelines) {
                    region.encode_fill(gpu, pipes, encoder, self.layer_of(Layer::Tail));
                }
            }
        }
        // The area layer at the new view, from the shapes kept: the same as drawn there afresh.
        self.encode_area(gpu, encoder)
    }

    /// Records one update of a lattice-look stroke (see [`crate::lattice`]): the store's pages
    /// mirrored (new and dirty stable pages, the scratch set replaced), the stable layer redrawn over
    /// the dirty pages and the previous and current scratch pages, the tail layer cleared and drawn
    /// over the scratch pages, then the flat segments with area into it as capsules at the ink's alpha
    /// (the layers hold opacity). The first update fixes the
    /// look until [`WetOverlay::clear`]. Refused, with nothing recorded and the overlay as it was
    /// (a fresh overlay still takes a stroke of any kind): an overlay holding a stroke of another
    /// kind or look, a look the device cannot mirror, pages past the look's budgets or not whole,
    /// and more than [`MAX_SEGMENTS_PER_FRAME`] flat segments.
    pub fn encode_lattice<S: Samples>(&mut self, gpu: &Gpu, encoder: &mut wgpu::CommandEncoder, update: &LatticeUpdate<'_, S>) -> Result<(), GpuError> {
        gpu.usable()?;
        let busy = match &self.content {
            // A fill handed over earlier belongs to another stroke: it would lie over this one,
            // and a lattice stroke's area layer holds its dried tiles.
            Content::Capsules => self.origin.is_some() || self.area_fill.is_some(),
            Content::Lattice(l) => &l.look != update.look,
            Content::Region(_) => true,
        };
        if busy {
            return Err(GpuError::OutOfRange { field: "stroke kind or look (a new stroke needs a clear)" });
        }
        if update.flat.len() > MAX_SEGMENTS_PER_FRAME as usize {
            return Err(GpuError::TooMany { what: "flat segments in one frame", max: MAX_SEGMENTS_PER_FRAME });
        }
        if update.flat.iter().any(|seg| ![seg.a[0], seg.a[1], seg.b[0], seg.b[1], seg.r0, seg.r1].iter().all(|v| v.is_finite())) {
            return Err(GpuError::OutOfRange { field: "flat segment" });
        }
        // × 1024 is exact (a power of two).
        let tau = update.tolerance.0 * QUANTA_PER_MU as f64;
        if !(tau.is_finite() && tau > 0.0) {
            return Err(GpuError::OutOfRange { field: "stroke tolerance" });
        }
        // A flat segment is drawn only where the dry body gives it area, as a capsule stroke's are; a
        // tip off the grid is judged where it would be written.
        let on_grid = |p: [f64; 2]| canon::to_grid(p[0]).zip(canon::to_grid(p[1])).map(|(x, y)| [x, y]);
        let flat: Vec<TaperedSeg> = update
            .flat
            .iter()
            .copied()
            .filter(|s| match (on_grid(s.a), on_grid(s.b)) {
                (Some(a), Some(b)) => has_area(a, s.r0, b, s.r1, tau),
                _ => true,
            })
            .collect();
        // The mirror refuses with nothing changed, and the first update's lattice is kept only once
        // its mirror has taken the pages: a refused update leaves the overlay as it was.
        let (stable, now) = match &mut self.content {
            Content::Lattice(lattice) => sync_pages(gpu, lattice, update)?,
            _ => {
                let mut lattice = Box::new(LatticeDraw::new(gpu, update.look)?);
                let pages = sync_pages(gpu, &mut lattice, update)?;
                self.content = Content::Lattice(lattice);
                pages
            }
        };
        let Content::Lattice(lattice) = &self.content else { return Ok(()) };
        lattice.encode(gpu, encoder, self.layer_of(Layer::Stable), LatticeMode::Stable, &stable);
        self.encode_layer(gpu, encoder, Layer::Tail, true, &[]);
        lattice.encode(gpu, encoder, self.layer_of(Layer::Tail), LatticeMode::Tail, &now);
        // Flat segments are drawn relative to the view's corner (`encode_layer`, no stroke origin).
        self.encode_layer(gpu, encoder, Layer::Tail, false, &flat);
        self.tail = flat;
        Ok(())
    }

    /// [`WetOverlay::encode_lattice`] in an encoder of its own, submitted.
    pub fn update_lattice<S: Samples>(&mut self, gpu: &Gpu, update: &LatticeUpdate<'_, S>) -> Result<(), GpuError> {
        gpu.usable()?;
        let mut encoder = gpu.device().create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("fantasymapcraft-gpu wet lattice") });
        self.encode_lattice(gpu, &mut encoder, update)?;
        gpu.queue().submit([encoder.finish()]);
        Ok(())
    }

    /// Records a region's wet outline (see [`crate::region`]): `geometry`'s samples displaced on
    /// the GPU (submitted at once), and both layers cleared and the displaced rings filled into the
    /// tail layer. Each call replaces the outline drawn before (a land stroke's speculative outline
    /// changes every frame); an outline without rings is an empty region and leaves both layers
    /// clear. Past the work bound the outline is drawn undisplaced, and the report says so.
    /// Refused, with nothing recorded: an overlay holding a stroke of another kind, and what
    /// [`crate::region`] refuses.
    pub fn encode_region(&mut self, gpu: &Gpu, encoder: &mut wgpu::CommandEncoder, geometry: &EdgeGeometry) -> Result<RegionReport, GpuError> {
        gpu.usable()?;
        self.check_region_kind()?;
        let region = prepare_region(gpu, &mut self.region_pipelines, &self.view, geometry, None)?;
        Ok(self.record_region(gpu, encoder, region))
    }

    /// Refuses an overlay holding a stroke of another kind than a region.
    fn check_region_kind(&self) -> Result<(), GpuError> {
        let busy = match &self.content {
            Content::Capsules => self.origin.is_some(),
            Content::Lattice(_) => true,
            Content::Region(_) => false,
        };
        if busy {
            return Err(GpuError::OutOfRange { field: "stroke kind (a new stroke needs a clear)" });
        }
        Ok(())
    }

    /// Records `region` (from [`prepare_region`]) as the overlay's content: both layers cleared
    /// and its displaced rings filled into the tail layer.
    fn record_region(&mut self, gpu: &Gpu, encoder: &mut wgpu::CommandEncoder, region: Option<RegionDraw>) -> RegionReport {
        let report = region.as_ref().map_or(RegionReport { samples: 0, work: 0, displaced: true, factored: false }, |r| r.report);
        self.encode_layer(gpu, encoder, Layer::Stable, true, &[]);
        self.encode_layer(gpu, encoder, Layer::Tail, true, &[]);
        if let (Some(region), Some(pipes)) = (&region, &self.region_pipelines) {
            region.encode_fill(gpu, pipes, encoder, self.layer_of(Layer::Tail));
        }
        self.content = Content::Region(region.map(Box::new));
        report
    }

    /// Records one frame of a land stroke drawn **rough to the pen, validated behind it** (P1
    /// land edge v2; see [`LandFrame`]): the frame's outline displaced on the GPU into the sample
    /// layers ([`WetOverlay::encode_region`]), and the result's validated rings by exact area into
    /// the area layer, standing for the canvas outside the zone near the pen
    /// ([`AreaFill::outside_zone`]). The compositor ([`combine`]) shows the validated rings by area
    /// where a pixel lies outside the zone, the displaced edge's samples inside it, and a pixel the
    /// zone's rim crosses as the two weighted by their areas. Kept and drawn again on a view
    /// change, like any fill. Refused, with nothing recorded, as [`WetOverlay::encode_region`] and
    /// [`WetOverlay::encode_area_fill`] refuse.
    pub fn encode_land(&mut self, gpu: &Gpu, encoder: &mut wgpu::CommandEncoder, frame: &LandFrame<'_>) -> Result<RegionReport, GpuError> {
        gpu.usable()?;
        self.check_region_kind()?;
        let fill = frame.fill()?;
        crate::area::check(gpu, &fill, &self.view, self.width, self.height)?;
        // The result's factors go to the GPU once per result: kept while the key stays. A new
        // result's table replaces the kept one only once the frame is accepted.
        let fresh = match frame.factors {
            Some((key, factors)) if self.factors.as_ref().is_none_or(|(k, _)| *k != key) => Some((key, FactorTable::new(gpu, factors, self.factor_cap)?)),
            _ => None,
        };
        let factors = match (&fresh, frame.factors) {
            (Some((_, table)), _) => table.as_ref(),
            (None, Some(_)) => self.factors.as_ref().and_then(|(_, table)| table.as_ref()),
            (None, None) => None,
        };
        let region = prepare_region(gpu, &mut self.region_pipelines, &self.view, frame.displaced, factors)?;
        // Nothing below refuses: the fill passed `area::check` at this view and size.
        match (fresh, frame.factors) {
            (Some(fresh), _) => self.factors = Some(fresh),
            (None, Some(_)) => {}
            (None, None) => self.factors = None,
        }
        let report = self.record_region(gpu, encoder, region);
        self.area_fill = Some(fill);
        self.encode_area(gpu, encoder)?;
        Ok(report)
    }

    /// Lowers the most corners a result's factors may have on this overlay below
    /// [`crate::region::MAX_FACTOR_CORNERS`] (never above it), from the next result: for tests and
    /// tools that need the unfactored fallback. Past it a land frame is drawn unfactored and its
    /// [`RegionReport::factored`] is false.
    pub fn set_factor_cap(&mut self, cap: usize) {
        self.factor_cap = cap.min(crate::region::MAX_FACTOR_CORNERS);
        self.factors = None;
    }

    /// The most corners a result's factors may have on this overlay.
    pub fn factor_cap(&self) -> usize {
        self.factor_cap
    }

    /// [`WetOverlay::encode_land`] in an encoder of its own, submitted.
    pub fn update_land(&mut self, gpu: &Gpu, frame: &LandFrame<'_>) -> Result<RegionReport, GpuError> {
        gpu.usable()?;
        let mut encoder = gpu.device().create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("fantasymapcraft-gpu wet land") });
        let report = self.encode_land(gpu, &mut encoder, frame)?;
        gpu.queue().submit([encoder.finish()]);
        Ok(report)
    }

    /// [`WetOverlay::encode_region`] in an encoder of its own, submitted.
    pub fn update_region(&mut self, gpu: &Gpu, geometry: &EdgeGeometry) -> Result<RegionReport, GpuError> {
        gpu.usable()?;
        let mut encoder = gpu.device().create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("fantasymapcraft-gpu wet region") });
        let report = self.encode_region(gpu, &mut encoder, geometry)?;
        gpu.queue().submit([encoder.finish()]);
        Ok(report)
    }

    /// The ink alpha a lattice-look stroke's opacity already holds; `None` for another kind, whose
    /// layers hold coverage.
    pub fn ink_alpha(&self) -> Option<u8> {
        match &self.content {
            Content::Lattice(l) => Some(l.look.ink_alpha()),
            _ => None,
        }
    }

    /// The mirror of a lattice-look stroke's sample store; `None` for another kind.
    pub fn mirror(&self) -> Option<&PageMirror> {
        match &self.content {
            Content::Lattice(l) => Some(&l.mirror),
            _ => None,
        }
    }

    /// The values the lattice shader reads at lattice points `(i, j)` through the page table:
    /// stable, or shown (scratch over stable); for tests and tools. Refused for another kind of
    /// stroke. Native only.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn probe_lattice(&self, gpu: &Gpu, points: &[(i64, i64)], shown: bool) -> Result<Vec<f32>, GpuError> {
        gpu.usable()?;
        match &self.content {
            Content::Lattice(l) => l.probe(gpu, points, shown),
            _ => Err(GpuError::Unsupported { what: "a lattice probe of a stroke without a lattice look" }),
        }
    }

    /// A region stroke's boundary samples as the GPU displaced them, in ring order. Refused for
    /// another kind of stroke. Native only.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn read_region(&self, gpu: &Gpu) -> Result<Vec<crate::region::RegionSample>, GpuError> {
        gpu.usable()?;
        match &self.content {
            Content::Region(Some(r)) => r.read(gpu),
            Content::Region(None) => Ok(Vec::new()),
            _ => Err(GpuError::Unsupported { what: "the displaced edge of a stroke that is not a region" }),
        }
    }

    fn layer_of(&self, layer: Layer) -> crate::lattice::Layer<'_> {
        crate::lattice::Layer { views: self.views(layer), view: &self.view, size: [self.width, self.height] }
    }

    fn views(&self, layer: Layer) -> [&wgpu::TextureView; 2] {
        let l = match layer {
            Layer::Stable => &self.stable_layer,
            Layer::Tail => &self.tail_layer,
        };
        [&l[0].1, &l[1].1]
    }

    /// [`WetOverlay::encode_set_view`] in an encoder of its own, submitted.
    pub fn set_view(&mut self, gpu: &Gpu, view: WetView) -> Result<(), GpuError> {
        gpu.usable()?;
        let mut encoder = gpu.device().create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("fantasymapcraft-gpu wet") });
        self.encode_set_view(gpu, &mut encoder, view)?;
        gpu.queue().submit([encoder.finish()]);
        Ok(())
    }

    /// Forgets the stroke and clears both layers, ready for the next stroke. On a device that is gone it is refused and forgets nothing.
    pub fn clear(&mut self, gpu: &Gpu) -> Result<(), GpuError> {
        gpu.usable()?;
        self.origin = None;
        self.tolerance = None;
        self.stable_seen = 0;
        self.stable.clear();
        self.tail.clear();
        self.content = Content::Capsules;
        self.dry.clear();
        self.area_fill = None;
        self.factors = None;
        let mut encoder = gpu.device().create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("fantasymapcraft-gpu wet") });
        self.encode_layer(gpu, &mut encoder, Layer::Stable, true, &[]);
        self.encode_layer(gpu, &mut encoder, Layer::Tail, true, &[]);
        self.encode_clear_area(&mut encoder);
        gpu.queue().submit([encoder.finish()]);
        Ok(())
    }

    /// The CPU reference of the visible samples, `max(stable, tail)`: [`reference_samples`] of the
    /// segments kept, in the overlay's view.
    /// Refused for a lattice look or a region, whose references need their sources
    /// ([`crate::lattice::reference_samples`], [`crate::region::reference_samples`]).
    pub fn reference_samples(&self) -> Result<Vec<[u8; 8]>, GpuError> {
        self.samples_past(0)
    }

    /// [`WetOverlay::reference_samples`] of the overlay and `past` pixels more on every side.
    fn samples_past(&self, past: u32) -> Result<Vec<[u8; 8]>, GpuError> {
        if !matches!(self.content, Content::Capsules) || self.area_fill.is_some() {
            return Err(GpuError::Unsupported { what: "the overlay's own reference for a lattice look, a region or an area fill" });
        }
        let mut all = self.stable.clone();
        all.extend_from_slice(&self.tail);
        let ([x, y], q) = (self.view.origin(), self.view.quanta_per_px());
        let back = f64::from(past) * q;
        let view = WetView::new([x - back, y - back], q)?;
        reference_samples(&all, &view, self.width.saturating_add(2 * past), self.height.saturating_add(2 * past))
    }

    /// [`WetOverlay::reference`] of the overlay and `past` pixels more on every side: what lies just outside it, which no
    /// picture of it shows.
    pub fn reference_past(&self, past: u32) -> Result<Vec<u8>, GpuError> {
        Ok(self.samples_past(past)?.into_iter().map(mean).collect())
    }

    /// The CPU reference of the visible coverage: [`WetOverlay::reference_samples`] by [`mean`].
    pub fn reference(&self) -> Result<Vec<u8>, GpuError> {
        Ok(self.reference_samples()?.into_iter().map(mean).collect())
    }

    /// The visible coverage read back, rows top to bottom: each pixel's samples
    /// (`max(stable, tail)`) and area layer by [`combine`], as the compositor takes them, after all
    /// work submitted so far; waits for the device (native only).
    #[cfg(not(target_arch = "wasm32"))]
    pub fn read_coverage(&self, gpu: &Gpu) -> Result<Vec<u8>, GpuError> {
        gpu.usable()?;
        let read = |l: &[(wgpu::Texture, wgpu::TextureView); 2]| -> Result<Vec<[u8; 8]>, GpuError> {
            let (lo, hi) = (crate::readback::read_texture(gpu, &l[0].0, 4)?, crate::readback::read_texture(gpu, &l[1].0, 4)?);
            Ok(lo.as_chunks::<4>().0.iter().zip(hi.as_chunks::<4>().0).map(|(a, b)| std::array::from_fn(|i| if i < 4 { a[i] } else { b[i - 4] })).collect())
        };
        let (stable, tail) = (read(&self.stable_layer)?, read(&self.tail_layer)?);
        let area = crate::readback::read_texture(gpu, &self.area_layer.0, 4)?;
        let texels = area.as_chunks::<4>().0;
        let (w, h) = (i64::from(self.width), i64::from(self.height));
        let at = |x: i64, y: i64| -> Option<([u8; 8], [u8; 4])> {
            if !(0..w).contains(&x) || !(0..h).contains(&y) {
                return None;
            }
            let i = (y * w + x) as usize;
            let (a, b) = (stable.get(i)?, tail.get(i)?);
            Some((std::array::from_fn(|k| a[k].max(b[k])), *texels.get(i)?))
        };
        Ok((0..h).flat_map(|y| (0..w).map(move |x| (x, y))).map(|(x, y)| combine(at, x, y)).collect())
    }

    /// The fill handed over with [`WetOverlay::encode_area_fill`] read back, its opacity one byte a
    /// pixel (native only).
    #[cfg(not(target_arch = "wasm32"))]
    pub fn read_area(&self, gpu: &Gpu) -> Result<Vec<u8>, GpuError> {
        gpu.usable()?;
        Ok(crate::readback::read_texture(gpu, &self.area_layer.0, 4)?.as_chunks::<4>().0.iter().map(|c| c[3]).collect())
    }

    /// The layers' views, for the compositor: stable (samples 0–3, 4–7), tail (the same), area.
    pub(crate) fn layers(&self) -> [&wgpu::TextureView; 5] {
        [&self.stable_layer[0].1, &self.stable_layer[1].1, &self.tail_layer[0].1, &self.tail_layer[1].1, &self.area_layer.1]
    }

    /// The tiles of a lattice-look stroke that show their dry contours, in key order.
    pub fn dry_tiles(&self) -> impl Iterator<Item = MapTile> + '_ {
        self.dry.keys().copied()
    }

    /// Records a change of which tiles of a lattice-look stroke show their **dry contours**
    /// (P1-C1; see the [module](self) docs): each tile of `dry` (with one shape per level of the
    /// look, lowest first: `brush::ink_shapes`'s levels in the tile, as the painted builder draws
    /// them) is drawn from those polygons by exact area from now on, replacing what it showed
    /// before (its lattice, or older shapes of the same tile); each tile of `wet` shows the lattice
    /// again (re-wetting: the sample layers, drawn all along, show again). The area layer is
    /// redrawn from every dried tile's shapes together, so a pixel on a tile line has the area of
    /// the shapes on both sides, with the dried tiles' samples and area for [`combine`]. A tile in
    /// both lists is dried. Refused, with nothing recorded: an overlay that
    /// holds no lattice-look stroke, shapes whose levels differ from the look's, a tile off the
    /// grid, and a fill past [`crate::area`]'s budgets.
    pub fn encode_dry_tiles(
        &mut self,
        gpu: &Gpu,
        encoder: &mut wgpu::CommandEncoder,
        dry: &[(MapTile, &[MultiPolygon])],
        wet: &[MapTile],
    ) -> Result<(), GpuError> {
        gpu.usable()?;
        let Content::Lattice(lattice) = &self.content else {
            return Err(GpuError::Unsupported { what: "dry contours on a stroke without a lattice look" });
        };
        let levels = lattice.look.levels().len();
        if dry.iter().any(|(t, shapes)| shapes.len() != levels || t.rect().is_none()) {
            return Err(GpuError::OutOfRange { field: "dry tile (its levels or place)" });
        }
        let mut next = self.dry.clone();
        for t in wet {
            next.remove(t);
        }
        for (t, shapes) in dry {
            next.insert(*t, shapes.to_vec());
        }
        let fill = dry_fill(&lattice.look, &next)?;
        crate::area::check(gpu, &fill, &self.view, self.width, self.height)?;
        self.dry = next;
        self.encode_area(gpu, encoder)
    }

    /// [`WetOverlay::encode_dry_tiles`] in an encoder of its own, submitted.
    pub fn update_dry_tiles(&mut self, gpu: &Gpu, dry: &[(MapTile, &[MultiPolygon])], wet: &[MapTile]) -> Result<(), GpuError> {
        gpu.usable()?;
        let mut encoder = gpu.device().create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("fantasymapcraft-gpu wet dry tiles") });
        self.encode_dry_tiles(gpu, &mut encoder, dry, wet)?;
        gpu.queue().submit([encoder.finish()]);
        Ok(())
    }

    /// Records `fill` (closed rings in quanta at their opacities, [`crate::area`]) into the area
    /// layer by exact area, replacing what it held; kept and drawn again on a view change until
    /// the next fill or [`WetOverlay::clear`]. `None` empties the layer. The general entry point
    /// for any polygon fill (a region's validated outline, P1-C2): not tied to tiles or levels.
    /// Refused, with nothing recorded, for a lattice-look stroke (its area layer holds its dried
    /// tiles, [`WetOverlay::encode_dry_tiles`]) and past [`crate::area`]'s budgets; and a lattice
    /// stroke is refused on an overlay holding a fill (a [`WetOverlay::clear`] first).
    pub fn encode_area_fill(&mut self, gpu: &Gpu, encoder: &mut wgpu::CommandEncoder, fill: Option<AreaFill>) -> Result<(), GpuError> {
        gpu.usable()?;
        if matches!(self.content, Content::Lattice(_)) {
            return Err(GpuError::Unsupported { what: "an area fill over a stroke with a lattice look" });
        }
        if let Some(fill) = &fill {
            crate::area::check(gpu, fill, &self.view, self.width, self.height)?;
        }
        self.area_fill = fill;
        self.encode_area(gpu, encoder)
    }

    /// [`WetOverlay::encode_area_fill`] in an encoder of its own, submitted.
    pub fn update_area_fill(&mut self, gpu: &Gpu, fill: Option<AreaFill>) -> Result<(), GpuError> {
        gpu.usable()?;
        let mut encoder = gpu.device().create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("fantasymapcraft-gpu wet area") });
        self.encode_area_fill(gpu, &mut encoder, fill)?;
        gpu.queue().submit([encoder.finish()]);
        Ok(())
    }

    /// Records both layers of a lattice-look stroke cleared and drawn again from the mirror (the
    /// stable layer over every page, the tail layer over the scratch pages) and the flat body as
    /// last drawn; nothing for another kind.
    fn encode_lattice_layers(&self, gpu: &Gpu, encoder: &mut wgpu::CommandEncoder) {
        let Content::Lattice(lattice) = &self.content else { return };
        let scratch: Vec<PageKey> = lattice.mirror.scratch_pages().collect();
        let all: Vec<PageKey> = lattice.mirror.stable_pages().chain(scratch.iter().copied()).collect();
        self.encode_layer(gpu, encoder, Layer::Stable, true, &[]);
        lattice.encode(gpu, encoder, self.layer_of(Layer::Stable), LatticeMode::Stable, &all);
        self.encode_layer(gpu, encoder, Layer::Tail, true, &[]);
        lattice.encode(gpu, encoder, self.layer_of(Layer::Tail), LatticeMode::Tail, &scratch);
        self.encode_layer(gpu, encoder, Layer::Tail, false, &self.tail);
    }

    /// What the area layer shows: a lattice stroke's dried tiles, or the fill handed over.
    fn current_fill(&self) -> Result<Option<AreaFill>, GpuError> {
        match &self.content {
            Content::Lattice(l) if !self.dry.is_empty() => dry_fill(&l.look, &self.dry).map(Some),
            Content::Lattice(_) => Ok(None),
            _ => Ok(self.area_fill.clone()),
        }
    }

    /// Records the area layer cleared and drawn from [`WetOverlay::current_fill`].
    fn encode_area(&mut self, gpu: &Gpu, encoder: &mut wgpu::CommandEncoder) -> Result<(), GpuError> {
        let Some(fill) = self.current_fill()? else {
            self.encode_clear_area(encoder);
            return Ok(());
        };
        let pipes = self.area_pipelines.get_or_insert_with(|| AreaPipelines::new(gpu));
        crate::area::encode_fill(gpu, pipes, encoder, &self.area_layer.1, &self.view, [self.width, self.height], &fill)
    }

    fn encode_clear_area(&self, encoder: &mut wgpu::CommandEncoder) {
        encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("fantasymapcraft-gpu wet area"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &self.area_layer.1,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT), store: wgpu::StoreOp::Store },
            })],
            ..Default::default()
        });
    }

    /// Records one pass into `layer`: cleared first if `clear`, then `segments` drawn with `Max`
    /// blending, those that fall off the target skipped.
    fn encode_layer(&self, gpu: &Gpu, encoder: &mut wgpu::CommandEncoder, layer: Layer, clear: bool, segments: &[TaperedSeg]) {
        let device = gpu.device();
        let origin = self.origin.unwrap_or(self.view.origin);
        let mut bytes = Vec::with_capacity(segments.len() * INSTANCE_BYTES as usize);
        let mut n: u32 = 0;
        for seg in segments {
            let Some(rect) = pixel_rect(seg, &self.view, self.width, self.height) else { continue };
            // Stroke-local, subtracted in f64, then rounded to f32 for the shader; checked by
            // `encode_update` before a segment is kept.
            let Some(local) = localised(seg, origin) else { continue };
            for v in rect.map(|v| v as f32).into_iter().chain(local) {
                bytes.extend_from_slice(&v.to_le_bytes());
            }
            n = n.saturating_add(1);
        }
        // Checked by the callers; before a stroke the corner is the origin itself.
        let [cx, cy] = corner(&self.view, origin).unwrap_or([0.0, 0.0]);
        // A lattice look's layers hold opacity, so its flat body is drawn at the ink's alpha.
        let ink = self.ink_alpha().map_or(1.0, |a| f32::from(a) / 255.0);
        let globals = uniform(gpu, [cx, cy, self.width as f32, self.height as f32, self.view.quanta_per_px as f32, ink, 0.0, 0.0]);
        let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("fantasymapcraft-gpu wet"),
            layout: &self.layout,
            entries: &[wgpu::BindGroupEntry { binding: 0, resource: globals.as_entire_binding() }],
        });
        let views = match layer {
            Layer::Stable => &self.stable_layer,
            Layer::Tail => &self.tail_layer,
        };
        let attachment = |view| {
            Some(wgpu::RenderPassColorAttachment {
                view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: if clear { wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT) } else { wgpu::LoadOp::Load },
                    store: wgpu::StoreOp::Store,
                },
            })
        };
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("fantasymapcraft-gpu wet"),
            color_attachments: &[attachment(&views[0].1), attachment(&views[1].1)],
            ..Default::default()
        });
        if n == 0 {
            return;
        }
        let buffer = crate::data::filled(gpu, "fantasymapcraft-gpu wet segments", bytes, wgpu::BufferUsages::VERTEX);
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &bind, &[]);
        pass.set_vertex_buffer(0, buffer.slice(..));
        let mut start = 0;
        while start < n {
            let end = start.saturating_add(MAX_SEGMENTS_PER_DRAW).min(n);
            pass.draw(0..6, start..end);
            start = end;
        }
    }
}

/// One frame of a land stroke for [`WetOverlay::encode_land`] (P1 land edge v2: rough to the pen,
/// validated behind it; `brush::region::tail::Join`).
#[derive(Clone, Copy, Debug)]
pub struct LandFrame<'a> {
    /// The frame's speculative outline, as [`brush::region::edge_geometry`] gives it: displaced
    /// on the GPU, its displacement multiplied by `factors`, shown inside the zone.
    ///
    /// [`brush::region::edge_geometry`]: fantasymapcraft_region::edge_geometry
    pub displaced: &'a EdgeGeometry,
    /// The validated rough edge of the result shown (its rings, a region), shown outside the zone.
    pub validated: &'a MultiPolygon,
    /// The zone near the pen, where the result has not validated the frame's outline (a region).
    pub zone: &'a MultiPolygon,
    /// The result's validation (`brush::region::Detailed::factors`) with a key that names the
    /// result (its revision): the displaced edge carries the validation the result has seen, so
    /// it meets the validated edge at the zone's rim. Uploaded when the key changes, kept until it
    /// does again or [`WetOverlay::clear`]; past [`crate::region::MAX_FACTOR_CORNERS`] corners the
    /// displacement is not multiplied, and [`RegionReport::factored`] says so.
    pub factors: Option<(u64, &'a fantasymapcraft_region::EdgeFactors)>,
}

impl LandFrame<'_> {
    /// The area fill this frame draws: the validated rings outside the zone, over an extent that
    /// holds the validated rings, the zone and the displaced outline grown by twice its largest
    /// amplitude (beyond it neither edge has ink).
    pub fn fill(&self) -> Result<AreaFill, GpuError> {
        let amp = self.displaced.fields.iter().map(|f| f.amp).fold(0.0, f64::max);
        let pad = if amp.is_finite() { (2.0 * amp).ceil().min(MAX_LOCAL) as i64 + 2 } else { 2 };
        let pieces = self.displaced.rings.iter().flat_map(|r| &r.pieces).flat_map(|p| [p.a, p.b]);
        let points = pieces.chain(self.validated.rings().chain(self.zone.rings()).flat_map(|r| r.points().iter().copied()));
        let Some(b) = fantasymapcraft_geom::GridRect::bounding(points) else {
            return AreaFill::new(vec![AreaLevel::new(Vec::new(), 1.0)?], FillRule::NonZero);
        };
        let (lo, hi) = (b.min(), b.max());
        let extent = fantasymapcraft_geom::GridRect::new(
            GridPoint::new(lo.x.saturating_sub(pad), lo.y.saturating_sub(pad)),
            GridPoint::new(hi.x.saturating_add(pad), hi.y.saturating_add(pad)),
        );
        AreaFill::outside_zone(self.validated, self.zone, extent)
    }
}

/// The CPU reference of what [`WetOverlay::encode_land`] shows for `frame` in a `width × height`
/// target in `view`, as [`WetOverlay::read_coverage`] reads it: `displaced` (the displaced rings in
/// quanta, such as the GPU's own points from [`WetOverlay::read_region`] grouped by ring) filled
/// by [`crate::region::reference_samples`], the area texels by [`crate::area::texel`], and each
/// pixel by [`combine`]. Refused as [`reference_samples`] refuses.
pub fn land_reference(frame: &LandFrame<'_>, displaced: &[Vec<[f64; 2]>], view: &WetView, width: u32, height: u32) -> Result<Vec<u8>, GpuError> {
    let samples = crate::region::reference_samples(displaced, view, width, height)?;
    let fill = frame.fill()?;
    let texels: Vec<[u8; 4]> = (0..height).flat_map(|y| (0..width).map(move |x| (x, y))).map(|(x, y)| crate::area::texel(&fill, view, x, y)).collect();
    let (w, h) = (i64::from(width), i64::from(height));
    let at = |x: i64, y: i64| -> Option<([u8; 8], [u8; 4])> {
        if !(0..w).contains(&x) || !(0..h).contains(&y) {
            return None;
        }
        let i = (y * w + x) as usize;
        Some((*samples.get(i)?, *texels.get(i)?))
    };
    Ok((0..h).flat_map(|y| (0..w).map(move |x| (x, y))).map(|(x, y)| combine(at, x, y)).collect())
}

/// The area fill of a lattice look's dried tiles: per level, every tile's rings together, at the
/// level's opacity (its tone of the ink's alpha), by the nonzero rule.
fn dry_fill(look: &LatticeLook, dry: &std::collections::BTreeMap<MapTile, Vec<MultiPolygon>>) -> Result<AreaFill, GpuError> {
    let levels = (0..look.levels().len())
        .map(|k| {
            let rings = dry.values().filter_map(|shapes| shapes.get(k)).flat_map(|s| s.rings().map(|r| r.points().to_vec())).collect();
            AreaLevel::new(rings, look.level_opacity(k))
        })
        .collect::<Result<Vec<_>, _>>()?;
    // The tiles' rectangles, all turning the same way, so a side two tiles share cancels.
    let domain = dry
        .keys()
        .filter_map(|t| t.rect())
        .map(|r| {
            let (a, b) = (r.min(), r.max());
            vec![a, GridPoint::new(b.x, a.y), b, GridPoint::new(a.x, b.y)]
        })
        .collect();
    AreaFill::new(levels, FillRule::NonZero)?.with_domain(domain)
}

/// The most a sliver's estimate may move a pixel's coverage from the dried part's value: a
/// sixteenth (see [`combine`]).
pub const SLIVER_CAP: f64 = 0.0625;

/// The neighbour on each side the area layer names (1 to 8: right, left, down, up, then the
/// corners), in pixels.
const SIDES: [[i64; 2]; 8] = [[1, 0], [-1, 0], [0, 1], [0, -1], [1, 1], [-1, 1], [1, -1], [-1, -1]];

/// Pixel (`x`, `y`)'s visible coverage, 0 to 255, as the compositor takes it, from `at`, which gives
/// any pixel's eight samples as the layers keep them (`max(stable, tail)`) and its area layer
/// texel (`None` off the canvas). See [`crate::area`]:
///
/// - with no dried tile in the pixel (green and blue 0), the samples' [`mean`], with a fill's alpha
///   laid over it;
/// - with dried area `A` (green) holding the samples marked in blue: `(1 − A) × wet + A × red`, the
///   two parts weighted by their own areas, red the dried contours composed by area over their
///   part alone. `wet` is the mean of the unmarked samples. When every sample is marked but
///   `A < 1` (the remainder holds no sample; see the sliver term below for how large it can be),
///   `wet` is red moved toward the unmarked samples of the neighbour
///   on the side alpha names (all its samples if none) by at most [`SLIVER_CAP`]` / (1 − A)`, so
///   the pixel moves by at most a sixteenth from red; red itself when no side is named or the
///   neighbour is off the canvas.
///
/// **What this rule is, against C10's whole-pixel rule** (each level's coverage of the whole pixel,
/// then `1 − Π (1 − opacity × coverage)`): all three of it, C10's rule and the integral of each
/// point's composed opacity share the linear part `Σ opacity_k × coverage_k` (each is an area
/// average of it) and differ only in the rest, which lies in `[0, G]` for each, with
/// `G = Σ opacity_k − (1 − Π (1 − opacity_k))`; so the three differ by at most `G` (0 for one
/// level: Solid-rough and land are exact; 0.245 for the development Dry, whose levels are 0.35 and
/// 0.7). They are equal, the rest being equal, on a pixel where no level partly covers the pixel
/// (constant ink), so that difference falls only on pixels some level's edge crosses: edge pixels
/// under D58. The wet part's samples are its estimate, as on any wet pixel.
///
/// **A second, separate term: slivers.** Where the wet remainder holds no sample, its value is
/// estimated, not sampled: red, moved toward the neighbour's samples by at most
/// [`SLIVER_CAP`]` / (1 − A)`. How large `1 − A` can be (the pixel's 8-sample pattern searched
/// exhaustively; a pixel meets at most four tiles, so its remainder is one to three of the four
/// parts two tile lines cut): at most 1/16 for a strip along one side, 45/256 for one corner, 31/256
/// for three corners, and below 78/256 in all for two opposite corners, when two diagonal tiles
/// are dried and the other two are wet (tile lines at `x` just over 13/16 and `y` just under 3/16
/// of the pixel). Against the truth this costs:
///
/// - on a pixel the ink is constant over (no edge), at most `min(1 − A, SLIVER_CAP)` in coverage,
///   since the truth is red there: borrowed samples can put up to a sixteenth of ink into an
///   empty pixel next to ink, or take it from a full one. A sixteenth at the corpus's full ink
///   contrast is at most 4.8 ΔE (testkit checks it stays within C5's 10; uncapped, one corner of
///   45/256 would reach 13.0 ΔE, two opposite corners of almost 78/256 more, and 1/8 9.1);
/// - on an edge pixel, at most `1 − A`, judged by position under D58.
///
/// It exists only on a pixel a tile line between a dried tile and a wet one cuts that close to a
/// side or corner, so only while the stroke is open. In all: a mixed pixel is within `G` (edge
/// pixels, from the levels) plus the sliver term of C10's rule.
pub fn combine(at: impl Fn(i64, i64) -> Option<([u8; 8], [u8; 4])>, x: i64, y: i64) -> u8 {
    let Some((samples, area)) = at(x, y) else { return 0 };
    let [r, g, bits, a] = area;
    let unit = |v: u8| f64::from(v) / 255.0;
    if g == 0 && bits == 0 {
        if a == 0 {
            return mean(samples);
        }
        let m = samples.iter().map(|s| unit(*s)).sum::<f64>() / 8.0;
        return quantise(1.0 - (1.0 - m) * (1.0 - unit(a)));
    }
    let part = |s: &[u8; 8], bits: u8| -> (f64, u32) {
        s.iter().enumerate().filter(|(i, _)| bits & (1 << i) == 0).fold((0.0, 0), |(sum, n), (_, v)| (sum + unit(*v), n + 1))
    };
    let all = |s: &[u8; 8]| s.iter().map(|v| unit(*v)).sum::<f64>() / 8.0;
    let (sum, n) = part(&samples, bits);
    let wet = if n > 0 {
        sum / f64::from(n)
    } else if g < 255 {
        let side = usize::from(a).checked_sub(1).and_then(|k| SIDES.get(k));
        let red = unit(r);
        match side.and_then(|[dx, dy]| at(x + dx, y + dy)) {
            Some((theirs, their_area)) => {
                let borrowed = match part(&theirs, their_area[2]) {
                    (s, m) if m > 0 => s / f64::from(m),
                    _ => all(&theirs),
                };
                let k = SLIVER_CAP / (1.0 - unit(g));
                red + (borrowed - red).clamp(-k, k)
            }
            None => red,
        }
    } else {
        0.0
    };
    quantise((1.0 - unit(g)) * wet + unit(g) * unit(r))
}

/// The uniform block of `wet.wgsl` (`Wet`: origin, size, scale, padding), as its own buffer, so
/// passes recorded into one submission keep their own values.
fn uniform(gpu: &Gpu, values: [f32; 8]) -> wgpu::Buffer {
    let mut bytes = Vec::with_capacity(32);
    for v in values {
        bytes.extend_from_slice(&v.to_le_bytes());
    }
    crate::data::filled(gpu, "fantasymapcraft-gpu wet globals", bytes, wgpu::BufferUsages::UNIFORM)
}

fn uniform_entry() -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding: 0,
        visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
        ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None },
        count: None,
    }
}

/// A pipeline of `wet.wgsl`'s `entries` (vertex, fragment) drawing instances of `buffer` into
/// `target`.
fn pipeline(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    entries: (&str, &str),
    buffer: wgpu::VertexBufferLayout<'_>,
    topology: wgpu::PrimitiveTopology,
    targets: &[wgpu::ColorTargetState],
) -> wgpu::RenderPipeline {
    let shader =
        &device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("fantasymapcraft-gpu wet"), source: wgpu::ShaderSource::Wgsl(SHADER.into()) });
    let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("fantasymapcraft-gpu wet"),
        bind_group_layouts: &[Some(layout)],
        immediate_size: 0,
    });
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("fantasymapcraft-gpu wet"),
        layout: Some(&pipeline_layout),
        vertex: wgpu::VertexState { module: shader, entry_point: Some(entries.0), compilation_options: Default::default(), buffers: &[Some(buffer)] },
        primitive: wgpu::PrimitiveState { topology, ..Default::default() },
        depth_stencil: None,
        multisample: wgpu::MultisampleState::default(),
        fragment: Some(wgpu::FragmentState {
            module: shader,
            entry_point: Some(entries.1),
            compilation_options: Default::default(),
            targets: &targets.iter().cloned().map(Some).collect::<Vec<_>>(),
        }),
        multiview_mask: None,
        cache: None,
    })
}

/// The most probes [`probe_depths`] evaluates in one call.
#[cfg(not(target_arch = "wasm32"))]
pub const MAX_PROBES: u32 = 4096;

/// The shader's own pass depth (`capsule_depth` in `wet.wgsl`, the function the wet pass draws
/// with) of each point in its segment, in the segment's units, for tests and tools such as the
/// conformance harness: each segment and point made local to the segment's `a` in `f64`, then
/// evaluated in `f32` on the GPU, as the wet pass does relative to a stroke's first vertex. Native
/// only; refused for more than [`MAX_PROBES`] probes (or the device's texture side), or a value
/// that is not finite or, local to its segment's start, past [`MAX_LOCAL`].
#[cfg(not(target_arch = "wasm32"))]
pub fn probe_depths(gpu: &Gpu, probes: &[(TaperedSeg, [f64; 2])]) -> Result<Vec<f32>, GpuError> {
    gpu.usable()?;
    let max = MAX_PROBES.min(gpu.caps().max_texture_side());
    let n = u32::try_from(probes.len()).ok().filter(|n| (1..=max).contains(n)).ok_or(GpuError::TooMany { what: "depth probes", max })?;
    let local =
        |s: &TaperedSeg, p: &[f64; 2]| localised(s, s.a).is_some() && [p[0] - s.a[0], p[1] - s.a[1]].iter().all(|v| v.is_finite() && v.abs() <= MAX_LOCAL);
    if !probes.iter().all(|(s, p)| local(s, p)) {
        return Err(GpuError::OutOfRange { field: "depth probe" });
    }
    let device = gpu.device();
    let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: Some("fantasymapcraft-gpu probe"), entries: &[uniform_entry()] });
    let attributes = wgpu::vertex_attr_array![0 => Float32x4, 1 => Float32x2, 2 => Float32x2];
    // A probe that is not drawn reads as 1e30, far from any depth.
    let format = wgpu::TextureFormat::R32Float;
    let pipeline = pipeline(
        device,
        &layout,
        ("vs_probe", "fs_probe"),
        wgpu::VertexBufferLayout { array_stride: PROBE_BYTES, step_mode: wgpu::VertexStepMode::Instance, attributes: &attributes },
        wgpu::PrimitiveTopology::PointList,
        &[wgpu::ColorTargetState { format, blend: None, write_mask: wgpu::ColorWrites::ALL }],
    );
    let mut bytes = Vec::with_capacity(probes.len() * PROBE_BYTES as usize);
    for (s, p) in probes {
        let [ax, ay] = s.a;
        // The start is local to itself: (0, 0).
        for v in [0.0, 0.0, s.b[0] - ax, s.b[1] - ay, s.r0, s.r1, p[0] - ax, p[1] - ay] {
            bytes.extend_from_slice(&(v as f32).to_le_bytes());
        }
    }
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("fantasymapcraft-gpu probe"),
        size: wgpu::Extent3d { width: n, height: 1, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
    let globals = uniform(gpu, [0.0, 0.0, n as f32, 1.0, 1.0, 0.0, 0.0, 0.0]);
    let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("fantasymapcraft-gpu probe"),
        layout: &layout,
        entries: &[wgpu::BindGroupEntry { binding: 0, resource: globals.as_entire_binding() }],
    });
    let buffer = crate::data::filled(gpu, "fantasymapcraft-gpu probes", bytes, wgpu::BufferUsages::VERTEX);
    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("fantasymapcraft-gpu probe") });
    {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("fantasymapcraft-gpu probe"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color { r: 1e30, g: 0.0, b: 0.0, a: 0.0 }), store: wgpu::StoreOp::Store },
            })],
            ..Default::default()
        });
        pass.set_pipeline(&pipeline);
        pass.set_bind_group(0, &bind, &[]);
        pass.set_vertex_buffer(0, buffer.slice(..));
        pass.draw(0..1, 0..n);
    }
    gpu.queue().submit([encoder.finish()]);
    let raw = crate::readback::read_texture(gpu, &texture, 4)?;
    Ok(raw.as_chunks::<4>().0.iter().map(|b| f32::from_le_bytes(*b)).collect())
}
