//! The region's wet edge (CONCEPT §2.4, §2.6; H2): a land stroke's outline drawn wet with its rough
//! edge displaced on the GPU, by the same integer-hash noise as `brush` (`noise.wgsl`).
//!
//! **What the GPU computes.** The host hands the outline's geometry as `brush` derives it
//! ([`brush::region::edge_geometry`](fantasymapcraft_region::edge_geometry): the rings as
//! owned pieces, each piece's sample steps, each owner's field and amplitude at the level of
//! detail). The CPU only lists where the samples are (equal steps along each piece, in `f64`),
//! makes them local to an anchor and indexes the pieces in a grid; the shader (`region.wgsl`, one
//! point per sample) does what `brush`'s displacement before validation does: the cross-fade of the
//! owners' fields within `l_j ÷ 2` of a junction, the smoothed outward normal (the chord between
//! the points `h = λ ÷ 2` before and after along the ring), the curvature limit, the clearance limit
//! (the nearest piece not adjacent within `ρ_c`, looked up in the grid as `brush` looks it up in
//! its cell index), and the owners' noise along the normal. **Validation is not done**: the wet
//! edge is the displacement before validation, as `brush::region::edge` names it the wet edge's
//! contract ([`boundary_samples`](fantasymapcraft_region::boundary_samples)); where
//! validation reduces detail (tight places), wet and dry differ, which is what H2 measures.
//!
//! **Arithmetic.** Positions are `f32` quanta local to the anchor (the first point of the outline),
//! subtracted in `f64`; noise is anchored there too ([`crate::noise`]). Every value handed to the
//! shader is checked to be within [`MAX_LOCAL`](crate::wet::MAX_LOCAL) of the anchor.
//!
//! **The fill.** The displaced rings are filled with the nonzero rule into the overlay's tail
//! layer, at each of the eight [`SAMPLES`](crate::wet::SAMPLES) of every pixel (a stencil pass per
//! sample); [`reference_samples`] is the same on the CPU from displaced rings in `f64`. An outline
//! without rings is an empty region: nothing is filled.
//!
//! **Filled rings** ([`EdgeGeometry::filled`]; P1-C2). A land stroke's wet edge is the worker's
//! validated rough edge with the smooth tip's hulls over it (`brush::region::tail`): rings drawn
//! as they are, nothing displaced, by the positive rule ([`FillRule::Positive`]: the stencil
//! starts at 128, a ring turned as an outer ring counts up, one turned the other way down, and a
//! sample is covered above 128), so an eraser's hulls take land away without a boolean. The
//! region's own rings are counted with wrapping counts, exact because their winding is 0 or 1;
//! the tip's hulls ([`EdgeGeometry::tips`]) come after them, convex and all turned one way, with
//! counts that saturate at the stencil's ends, which is exact however many overlap: past 127
//! overlapping `Add` hulls the count stays at the top (covered), past 128 `Remove` hulls it stays
//! at 0 (not covered). Tips that are not simple convex loops, are not all turned one way, or have
//! a point too far out to check exactly, are refused. The coverage rule is eight samples a pixel, not `render`'s area coverage.
//! [`reference_fill`] is the CPU reference of both rules. This is now the comparison path.
//!
//! **Land edge v2** ([`crate::WetOverlay::encode_land`]): the displacement pass above draws the
//! frame's outline near the pen, and the worker's validated rings are drawn by exact area behind it
//! ([`crate::area`]), so the displaced edge is both the feel rig's comparison path and half of
//! what a land stroke shows wet. There each sample's displacement is multiplied by the shown
//! result's factors (`brush::region::EdgeFactors`: its cell factors blended at the sample's stored
//! position, 0 everywhere when it gave its stored outline back whole), so the displaced edge
//! carries the validation the result has seen and meets its validated edge at the zone's rim. The
//! pieces on a ring the result gave back as stored are not displaced at all (the factor 0, as
//! `EdgeFactors::piece_factor` takes it). The factors are a hash table of the corners below 1
//! keyed by cell ([`FactorTable`], at most [`MAX_FACTOR_CORNERS`], or the overlay's lower cap;
//! when they do not fit ([`factors_fit`]), or classifying the frame's pieces against the stored
//! rings passes `brush`'s `MAX_KEPT_WORK` (`EdgeFactors::kept_flags`, through an index built once
//! per result), the displacement is not multiplied, the stored rings are displaced too, and
//! [`RegionReport::factored`] says so, for the host to say and measure),
//! uploaded once per result and kept by the overlay; each
//! sample finds its cell from the anchor's cell and the anchor's place in it, in `f32` (the
//! blend is continuous across cells, so a sample a rounding puts in the next cell takes the same
//! factor within that rounding).
//!
//! **Work per update, bounded before anything reaches wgpu.** The pieces are indexed in a grid of
//! square cells of side `ρ_c` of the largest amplitude, so a sample's clearance reads the pieces
//! of at most 3 × 3 cells; the walks along its ring (junctions, the normal's chord, adjacency)
//! read the pieces within `max(l_j ÷ 2, 2 ρ_c)` of it. The CPU counts both for every sample (the
//! grid's lists, and binary searches of the ring's lengths) and, when the sum passes
//! [`MAX_REGION_WORK`] piece reads or the grid passes [`MAX_REGION_CELL_ENTRIES`] entries, draws
//! the outline **undisplaced** for that update and says so ([`RegionReport::displaced`]) instead of
//! starting a pass of unbounded cost. The bound is a count of piece reads (each a few texel loads
//! and a distance or a step), not a measured time: 2²² is about 4 million reads, under the 2³⁰
//! pairs the first version allowed by a factor of 256; what it costs on a real GPU is for P1-G4 to
//! measure. A Land-rough island of 600 vertices counts about 0.18 million reads, one of 4,000
//! about 4.3 million (test `gpu_region_work_is_bounded_and_reported`).

use std::collections::BTreeMap;

use fantasymapcraft_region::edge::MAX_KEPT_WORK;
use fantasymapcraft_region::{EdgeFactors, EdgeGeometry, FillRule};

use crate::data::{self, f};
use crate::lattice::Layer;
use crate::noise::{FIELD_TEXELS, field_texels};
use crate::wet::{MAX_LOCAL, SAMPLES, WetView};
use crate::{Gpu, GpuError};

/// The most samples one outline may have on the GPU.
pub const MAX_REGION_SAMPLES: u32 = 1 << 18;
/// The most piece reads one update's displacement may make (counted on the CPU before the pass);
/// past it the outline is drawn undisplaced for that update.
pub const MAX_REGION_WORK: u64 = 1 << 22;
/// The most entries the clearance grid may hold (a piece is listed in every cell it touches); past
/// it the outline is drawn undisplaced for that update.
pub const MAX_REGION_CELL_ENTRIES: u64 = 1 << 20;

/// The most corners a result's factors may have on the GPU ([`FactorTable`]); past it the
/// displacement is not multiplied by them, and the report says so.
pub const MAX_FACTOR_CORNERS: usize = 1 << 16;

/// `ρ_c` in amplitudes and the adjacency along a ring in `ρ_c` (`brush::region::edge`).
const RHO_C_AMPS: f64 = 4.0;
const ADJACENT_RHO: f64 = 2.0;
const LAMBDA_AMPS: f64 = 4.0;

/// What one region update drew.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RegionReport {
    /// The boundary samples.
    pub samples: u64,
    /// The piece reads the displacement was counted at (0 for an empty or smooth outline).
    pub work: u64,
    /// Whether the edge was displaced: `false` when the work passed [`MAX_REGION_WORK`] or the grid
    /// [`MAX_REGION_CELL_ENTRIES`], and the outline was drawn as stored; `false` too when there
    /// was nothing to displace (no owner with an amplitude, or [`EdgeGeometry::filled`] rings).
    pub displaced: bool,
    /// Whether the displacement was multiplied by a result's factors (land edge v2,
    /// [`crate::WetOverlay::encode_land`]): `false` without factors or past [`MAX_FACTOR_CORNERS`].
    pub factored: bool,
}

/// Whether a result's factors go to the GPU with at most `cap` corners (at most
/// [`MAX_FACTOR_CORNERS`]): every corner's cell within `i32` and a cell side the shader holds.
/// When they do not, the displaced edge is drawn unmultiplied ([`RegionReport::factored`] false);
/// a host that measures the join measures that.
pub fn factors_fit(factors: &EdgeFactors, cap: usize) -> bool {
    factors.len() <= cap.min(MAX_FACTOR_CORNERS)
        && factors.cell_log2() <= 40
        && factors.corners().all(|(c, _)| i32::try_from(c.x).is_ok() && i32::try_from(c.y).is_ok())
}

/// Whether a land frame of `geometry` is drawn with the result's `factors` on an overlay whose
/// cap is `cap`: they fit ([`factors_fit`]) and the frame's pieces are classified against the
/// stored rings within `MAX_KEPT_WORK`. A host measures the frame as drawn by this rule.
pub fn factors_drawn(factors: &EdgeFactors, cap: usize, geometry: &EdgeGeometry) -> bool {
    factors_fit(factors, cap) && factors.kept_flags(geometry.rings.iter().flat_map(|r| &r.pieces).map(|p| (p.a, p.b)), MAX_KEPT_WORK).is_some()
}

/// A result's factors on the GPU (land edge v2): the corners below 1 in a hash table keyed by
/// their cell, uploaded once per result and kept by the overlay until the next (see
/// [`crate::WetOverlay::encode_land`]).
#[derive(Debug)]
pub(crate) struct FactorTable {
    view: wgpu::TextureView,
    slots: u32,
    probes: u32,
    log2: u32,
    all_zero: bool,
    /// The rings the result gave back as stored: a piece on one is not displaced.
    factors: EdgeFactors,
}

impl FactorTable {
    /// What the table holds on the GPU, in bytes.
    pub(crate) fn bytes(&self) -> u64 {
        crate::data::texture_bytes(self.view.texture())
    }

    /// The table of `factors`; `None` when they do not fit ([`factors_fit`] with `cap`).
    pub(crate) fn new(gpu: &Gpu, factors: &EdgeFactors, cap: usize) -> Result<Option<FactorTable>, GpuError> {
        if !factors_fit(factors, cap) {
            return Ok(None);
        }
        let mut entries = Vec::with_capacity(factors.len());
        for (c, f) in factors.corners() {
            let (Ok(x), Ok(y)) = (i32::try_from(c.x), i32::try_from(c.y)) else { return Ok(None) };
            entries.push(([x, y], [(f as f32).to_bits(), 1]));
        }
        let (table, slots, probes) = data::hash_table(&entries, data::max_texels(gpu));
        let view = data::table(gpu, "fantasymapcraft-gpu region factors", &table)?;
        Ok(Some(FactorTable { view, slots, probes, log2: factors.cell_log2(), all_zero: factors.all_zero(), factors: factors.clone() }))
    }
}

/// One boundary sample as the GPU displaced it, in map quanta.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RegionSample {
    /// The ring of the stored outline, its index in [`EdgeGeometry::rings`].
    pub ring: usize,
    /// The point of the stored outline.
    pub pos: [f64; 2],
    /// The displaced point.
    pub displaced: [f64; 2],
    /// The smoothed outward unit normal; `None` where nothing is displaced.
    pub normal: Option<[f64; 2]>,
    /// The cross-faded fields along the normal before the limit.
    pub raw: f64,
    /// The clearance and curvature limit; `None` where nothing is displaced.
    pub limit: Option<f64>,
}

/// The region pass's pipelines, made once per overlay.
#[derive(Debug)]
pub(crate) struct RegionPipelines {
    layout: wgpu::BindGroupLayout,
    eval: wgpu::RenderPipeline,
    stencil: wgpu::RenderPipeline,
    /// The stencil pass of a tip's hulls: counts that saturate (see [`EdgeGeometry::tips`]).
    stencil_tips: wgpu::RenderPipeline,
    cover: wgpu::RenderPipeline,
    /// The cover of the positive rule: the stencil starts at [`POSITIVE_BASE`], and a sample is
    /// covered where its count is above it.
    cover_positive: wgpu::RenderPipeline,
    /// Bound where the displaced points are not read.
    dummy: wgpu::TextureView,
    /// Bound where no factors are read.
    no_factors: wgpu::TextureView,
}

impl RegionPipelines {
    pub(crate) fn new(gpu: &Gpu) -> RegionPipelines {
        let device = gpu.device();
        let float = wgpu::TextureSampleType::Float { filterable: false };
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("fantasymapcraft-gpu region"),
            entries: &[
                data::uniform_entry(0),
                data::texture_entry(1, wgpu::TextureSampleType::Uint, wgpu::TextureViewDimension::D2),
                data::texture_entry(2, float, wgpu::TextureViewDimension::D2),
                data::texture_entry(3, wgpu::TextureSampleType::Uint, wgpu::TextureViewDimension::D2),
            ],
        });
        let format = wgpu::TextureFormat::Rgba32Float;
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("fantasymapcraft-gpu region"),
            source: wgpu::ShaderSource::Wgsl(source().into()),
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("fantasymapcraft-gpu region"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let plain = |format| Some(wgpu::ColorTargetState { format, blend: None, write_mask: wgpu::ColorWrites::ALL });
        let eval = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("fantasymapcraft-gpu region displacement"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState { module: &module, entry_point: Some("vs_point"), compilation_options: Default::default(), buffers: &[] },
            primitive: wgpu::PrimitiveState { topology: wgpu::PrimitiveTopology::PointList, ..Default::default() },
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some("fs_eval"),
                compilation_options: Default::default(),
                targets: &[plain(format), plain(format)],
            }),
            multiview_mask: None,
            cache: None,
        });
        let max = wgpu::BlendComponent { src_factor: wgpu::BlendFactor::One, dst_factor: wgpu::BlendFactor::One, operation: wgpu::BlendOperation::Max };
        let layer =
            |mask| Some(wgpu::ColorTargetState { format: crate::wet::FORMAT, blend: Some(wgpu::BlendState { color: max, alpha: max }), write_mask: mask });
        let face = |pass_op| wgpu::StencilFaceState {
            compare: wgpu::CompareFunction::Always,
            fail_op: wgpu::StencilOperation::Keep,
            depth_fail_op: wgpu::StencilOperation::Keep,
            pass_op,
        };
        let stencil_state = |front, back| wgpu::DepthStencilState {
            format: wgpu::TextureFormat::Stencil8,
            depth_write_enabled: Some(false),
            depth_compare: Some(wgpu::CompareFunction::Always),
            stencil: wgpu::StencilState { front, back, read_mask: 0xff, write_mask: 0xff },
            bias: wgpu::DepthBiasState::default(),
        };
        let fill_pipeline = |entries: (&str, &str), buffers: &[Option<wgpu::VertexBufferLayout<'_>>], stencil, mask| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("fantasymapcraft-gpu region fill"),
                layout: Some(&pipeline_layout),
                vertex: wgpu::VertexState { module: &module, entry_point: Some(entries.0), compilation_options: Default::default(), buffers },
                primitive: wgpu::PrimitiveState { topology: wgpu::PrimitiveTopology::TriangleList, cull_mode: None, ..Default::default() },
                depth_stencil: Some(stencil),
                multisample: wgpu::MultisampleState::default(),
                fragment: Some(wgpu::FragmentState {
                    module: &module,
                    entry_point: Some(entries.1),
                    compilation_options: Default::default(),
                    targets: &[layer(mask), layer(mask)],
                }),
                multiview_mask: None,
                cache: None,
            })
        };
        let fan = wgpu::VertexBufferLayout { array_stride: 8, step_mode: wgpu::VertexStepMode::Instance, attributes: &wgpu::vertex_attr_array![0 => Uint32x2] };
        let stencil = fill_pipeline(
            ("vs_fan", "fs_cover"),
            &[Some(fan.clone())],
            stencil_state(face(wgpu::StencilOperation::IncrementWrap), face(wgpu::StencilOperation::DecrementWrap)),
            wgpu::ColorWrites::empty(),
        );
        let stencil_tips = fill_pipeline(
            ("vs_fan", "fs_cover"),
            &[Some(fan)],
            stencil_state(face(wgpu::StencilOperation::IncrementClamp), face(wgpu::StencilOperation::DecrementClamp)),
            wgpu::ColorWrites::empty(),
        );
        let covered = wgpu::StencilFaceState {
            compare: wgpu::CompareFunction::NotEqual,
            fail_op: wgpu::StencilOperation::Keep,
            depth_fail_op: wgpu::StencilOperation::Keep,
            pass_op: wgpu::StencilOperation::Keep,
        };
        let cover = fill_pipeline(("vs_cover", "fs_cover"), &[], stencil_state(covered, covered), wgpu::ColorWrites::ALL);
        // A ring turned as an outer ring (positive in `geom`, counter-clockwise as the map is
        // seen) is counter-clockwise in clip space too, a front face, so it counts up: covered
        // where the reference (the base) is below the count.
        let above = wgpu::StencilFaceState { compare: wgpu::CompareFunction::Less, ..covered };
        let cover_positive = fill_pipeline(("vs_cover", "fs_cover"), &[], stencil_state(above, above), wgpu::ColorWrites::ALL);
        let no_factors = data::table(gpu, "fantasymapcraft-gpu region no factors", &[[0u32; 4]]).unwrap_or_else(|_| dummy_u32(gpu));
        RegionPipelines { layout, eval, stencil, stencil_tips, cover, cover_positive, dummy: dummy_view(gpu), no_factors }
    }
}

/// A region outline made ready on the GPU: its tables, its displaced samples and the fans that fill
/// it.
#[derive(Debug)]
pub(crate) struct RegionDraw {
    anchor: [f64; 2],
    /// Per sample: its ring and its point of the stored outline (read back natively).
    #[cfg(not(target_arch = "wasm32"))]
    samples: Vec<(usize, [f64; 2])>,
    /// Per ring: its first sample and its sample count.
    fans: Vec<[u32; 2]>,
    /// The displaced points and normals, and the raw sums and limits, one texel per sample.
    points: wgpu::Texture,
    parts: wgpu::Texture,
    data: wgpu::TextureView,
    /// The table's starts: fields, pieces, rings, samples.
    at: [u32; 4],
    /// The grid: its table's start, its lists' start, its slots and most probes.
    grid: [u32; 4],
    rings: u32,
    pieces: u32,
    fade: f32,
    /// The grid's cell side, quanta.
    cell: f32,
    /// Filled by the positive rule ([`FillRule::Positive`]), not the nonzero one.
    positive: bool,
    /// The first fan of a tip's hulls ([`EdgeGeometry::tips`]): those from it on are drawn with
    /// saturating counts.
    tips_from: usize,
    /// The factors' uniform words: slots, probes, flags (1: factors, 2: all zero); the anchor's
    /// cell (`i32` bits); the cell side, the anchor's place in its cell (`f32` bits).
    factor_words: [u32; 12],
    pub(crate) report: RegionReport,
}

/// Where the stencil count of the positive rule starts: up to 127 rings turned the other way can
/// be drawn over a sample and 127 the outer way before it wraps.
const POSITIVE_BASE: u32 = 128;

fn source() -> String {
    format!("{}\n{}", include_str!("noise.wgsl"), include_str!("region.wgsl"))
}

/// The largest coordinate magnitude a tip's points may have for [`check_tips`]' integer
/// arithmetic: differences then fit in 63 bits and cross products in `i128` with room to spare.
/// Far beyond any map (and beyond what the fill accepts anyway, [`MAX_LOCAL`] from its anchor).
const TIP_COORD_MAX: i64 = 1 << 61;

/// Refuses tips ([`EdgeGeometry::tips`]) that could not be counted exactly with saturating counts:
/// more tips than rings, tips under the nonzero rule, a coordinate past [`TIP_COORD_MAX`], and a
/// tip that is not a simple convex loop, or tips not all turned one way. A simple convex loop's fan
/// covers each of its points once, with one sign, so clamping its counts at the stencil's ends
/// changes nothing the positive rule reads.
///
/// A loop is taken as simple and convex when it has at least three edges, each of non-zero length
/// and starting where the one before ends; every turn between consecutive edges goes the same way
/// (a straight continuation allowed, a fold back refused); and its edge directions turn exactly one
/// revolution in all. The last rules out a star, whose turns all go one way but add up to two or
/// more revolutions: with every turn under half a revolution, the directions pass the reference
/// direction once per revolution, which is counted exactly.
fn check_tips(geometry: &EdgeGeometry) -> Result<(), GpuError> {
    if geometry.tips == 0 {
        return Ok(());
    }
    if geometry.tips > geometry.rings.len() || geometry.rule != FillRule::Positive {
        return Err(GpuError::TipNotConvex);
    }
    let tips = &geometry.rings[geometry.rings.len() - geometry.tips..];
    // Bounds first, so no difference below can overflow.
    let inside = |v: i64| (-TIP_COORD_MAX..=TIP_COORD_MAX).contains(&v);
    if tips.iter().flat_map(|r| &r.pieces).any(|p| ![p.a.x, p.a.y, p.b.x, p.b.y].into_iter().all(inside)) {
        return Err(GpuError::OutOfRange { field: "region tip (a point too far out)" });
    }
    // Which half of the circle a direction lies in: 0 for angles in [0, π), 1 for [π, 2π).
    let half = |d: (i128, i128)| u8::from(!(d.1 > 0 || (d.1 == 0 && d.0 > 0)));
    let mut sign = 0i32;
    for ring in tips {
        let n = ring.pieces.len();
        if n < 3 {
            return Err(GpuError::TipNotConvex);
        }
        let dir = |p: &fantasymapcraft_region::EdgePiece| (i128::from(p.b.x) - i128::from(p.a.x), i128::from(p.b.y) - i128::from(p.a.y));
        let (mut turn, mut revolutions) = (0i32, 0u32);
        for (i, p) in ring.pieces.iter().enumerate() {
            let q = ring.pieces.get((i + 1) % n).ok_or(GpuError::TipNotConvex)?;
            let (a, b) = (dir(p), dir(q));
            if q.a != p.b || a == (0, 0) || b == (0, 0) {
                return Err(GpuError::TipNotConvex);
            }
            let cross = a.0 * b.1 - a.1 * b.0;
            let dot = a.0 * b.0 + a.1 * b.1;
            if cross == 0 && dot < 0 {
                return Err(GpuError::TipNotConvex);
            }
            let c = cross.signum() as i32;
            if c != 0 {
                if turn != 0 && c != turn {
                    return Err(GpuError::TipNotConvex);
                }
                turn = c;
            }
            if half(a) == 1 && half(b) == 0 {
                revolutions += 1;
            }
        }
        if turn == 0 || revolutions != 1 || (sign != 0 && turn != sign) {
            return Err(GpuError::TipNotConvex);
        }
        sign = turn;
    }
    Ok(())
}

/// The grid cell of a local position `v` (quanta) for cells of side `side`.
fn cell_of(v: f64, side: f64) -> i64 {
    (v / side).floor() as i64
}

impl RegionDraw {
    /// What the draw keeps on the GPU, in bytes: its displaced points, parts and data table.
    pub(crate) fn bytes(&self) -> u64 {
        [&self.points, &self.parts, self.data.texture()].into_iter().fold(0_u64, |t, x| t.saturating_add(crate::data::texture_bytes(x)))
    }

    /// The tables of `geometry`, and its samples displaced on the GPU (submitted); `None` for an
    /// outline without rings (an empty region). Refused: more than [`MAX_REGION_SAMPLES`] samples,
    /// a point past [`MAX_LOCAL`] from the first, fields that are not usable numbers. Past the work
    /// bounds (see the [module](self) docs) the samples are not displaced.
    ///
    /// With `factors` (land edge v2), each sample's displacement is multiplied by the factor at its
    /// stored position, as `brush::region::EdgeFactors::at` takes it.
    pub(crate) fn new(gpu: &Gpu, pipes: &RegionPipelines, geometry: &EdgeGeometry, factors: Option<&FactorTable>) -> Result<Option<RegionDraw>, GpuError> {
        check_tips(geometry)?;
        let Some(first) = geometry.rings.iter().flat_map(|r| r.pieces.first()).next() else { return Ok(None) };
        // Which pieces lie on a ring the result gave back as stored, each once through the
        // result's index, within its work budget; past it the frame is drawn unfactored and the
        // report says so (fix round 2).
        let (factors, kept_flags) = match factors {
            Some(t) => match t.factors.kept_flags(geometry.rings.iter().flat_map(|r| &r.pieces).map(|p| (p.a, p.b)), MAX_KEPT_WORK) {
                Some(flags) => (Some(t), flags),
                None => (None, Vec::new()),
            },
            None => (None, Vec::new()),
        };
        let mut kept_flags = kept_flags.into_iter();
        let anchor = [first.a.x as f64, first.a.y as f64];
        let local = |v: [f64; 2]| -> Result<[f32; 2], GpuError> {
            let l = [v[0] - anchor[0], v[1] - anchor[1]];
            if l.iter().all(|x| x.abs() <= MAX_LOCAL) {
                Ok(l.map(|x| x as f32))
            } else {
                Err(GpuError::OutOfRange { field: "region outline (too wide for the GPU)" })
            }
        };
        let pieces: u64 = geometry.rings.iter().map(|r| r.pieces.len() as u64).sum();
        let count: u64 = geometry.rings.iter().flat_map(|r| &r.pieces).map(|p| p.steps.max(1)).sum();
        if count > u64::from(MAX_REGION_SAMPLES) || pieces > u64::from(MAX_REGION_SAMPLES) {
            return Err(GpuError::TooMany { what: "region edge samples", max: MAX_REGION_SAMPLES });
        }
        if geometry.fields.iter().any(|fl| !(fl.amp.is_finite() && fl.amp >= 0.0)) || !(geometry.fade.is_finite() && geometry.fade >= 0.0) {
            return Err(GpuError::OutOfRange { field: "region edge field" });
        }
        if geometry.fields.len() > u32::MAX as usize / FIELD_TEXELS {
            return Err(GpuError::TooMany { what: "region edge owners", max: u32::MAX / FIELD_TEXELS as u32 });
        }
        let mut field_table = Vec::with_capacity(geometry.fields.len() * FIELD_TEXELS);
        for fl in &geometry.fields {
            field_table.extend_from_slice(&field_texels(&fl.fractal, fl.amp, anchor));
        }
        let (mut piece_table, mut ring_table, mut sample_table) = (Vec::new(), Vec::new(), Vec::new());
        let (mut samples, mut fans) = (Vec::new(), Vec::new());
        // For the work count: per sample its ring, its piece and its arc position; per ring the
        // arc position of each piece's start.
        let mut arcs: Vec<(usize, usize, f64)> = Vec::new();
        let mut starts: Vec<Vec<f64>> = Vec::new();
        // Per piece: its local ends, in f64.
        let mut ends: Vec<([f64; 2], [f64; 2])> = Vec::new();
        for (ri, ring) in geometry.rings.iter().enumerate() {
            let first_piece = (piece_table.len() / 2) as u32;
            let first_sample = samples.len() as u32;
            let mut perimeter = 0.0;
            let mut ring_starts = Vec::with_capacity(ring.pieces.len());
            for (k, p) in ring.pieces.iter().enumerate() {
                // Both ends within MAX_LOCAL of the anchor first (review of #73): then the
                // differences are under 2³³ and their squares cannot overflow.
                let (pa, pb) = ([p.a.x as f64, p.a.y as f64], [p.b.x as f64, p.b.y as f64]);
                let (a, b) = (local(pa)?, local(pb)?);
                let (dx, dy) = (i128::from(p.b.x) - i128::from(p.a.x), i128::from(p.b.y) - i128::from(p.a.y));
                let len = ((dx * dx + dy * dy) as f64).sqrt();
                ring_starts.push(perimeter);
                ends.push(([pa[0] - anchor[0], pa[1] - anchor[1]], [pb[0] - anchor[0], pb[1] - anchor[1]]));
                piece_table.push([f(a[0]), f(a[1]), f(b[0]), f(b[1])]);
                // Land edge v2: a piece on a ring the result gave back as stored is not displaced.
                let kept = kept_flags.next().unwrap_or(false);
                piece_table.push([f(len as f32), u32::try_from(p.field).unwrap_or(u32::MAX), ri as u32, u32::from(kept)]);
                // As `brush` places them: equal steps from the piece's start.
                let steps = p.steps.max(1);
                for i in 0..steps {
                    let off = len * (i as f64 / steps as f64);
                    let t = if len > 0.0 { off / len } else { 0.0 };
                    let pos = [pa[0] + (pb[0] - pa[0]) * t, pa[1] + (pb[1] - pa[1]) * t];
                    let l = local(pos)?;
                    sample_table.push([ri as u32, k as u32, f(off as f32), 0]);
                    sample_table.push([f(l[0]), f(l[1]), 0, 0]);
                    samples.push((ri, pos));
                    arcs.push((ri, k, perimeter + off));
                }
                perimeter += len;
            }
            ring_table.push([first_piece, ring.pieces.len() as u32, f(perimeter as f32), 0]);
            fans.push([first_sample, samples.len() as u32 - first_sample]);
            ring_starts.push(perimeter);
            starts.push(ring_starts);
        }

        // The grid, and the work, counted before the pass.
        let amp = geometry.fields.iter().map(|fl| fl.amp).fold(0.0, f64::max);
        let rho = RHO_C_AMPS * amp;
        let mut displaced = amp > 0.0 && rho.is_finite();
        let mut cells: BTreeMap<[i32; 2], Vec<u32>> = BTreeMap::new();
        let mut work = 0u64;
        let side = rho.max(1.0);
        if displaced {
            let margin = side * 1e-3 + 1.0;
            let mut entries = 0u64;
            'pieces: for (j, (a, b)) in ends.iter().enumerate() {
                let range = |lo: f64, hi: f64| cell_of(lo - margin, side)..=cell_of(hi + margin, side);
                let (xs, ys) = (range(a[0].min(b[0]), a[0].max(b[0])), range(a[1].min(b[1]), a[1].max(b[1])));
                let touched = (xs.end() - xs.start() + 1).saturating_mul(ys.end() - ys.start() + 1);
                entries = entries.saturating_add(u64::try_from(touched).unwrap_or(u64::MAX));
                if entries > MAX_REGION_CELL_ENTRIES {
                    displaced = false;
                    break 'pieces;
                }
                for y in ys {
                    for x in xs.clone() {
                        // Within ±2³² / ρ_c cells of the anchor: fits i32 for any ρ_c of a quantum or more.
                        cells.entry([x as i32, y as i32]).or_default().push(j as u32);
                    }
                }
            }
        }
        if displaced {
            // Along a ring: the pieces within the farthest walk (the cross-fade, the adjacency, the
            // normal's chord), each way, read by each of the walks, about six.
            let reach = geometry.fade.max(ADJACENT_RHO * rho).max(LAMBDA_AMPS * amp / 2.0);
            let within = |ri: usize, k: usize, s: f64| -> u64 {
                let st = &starts[ri];
                let (n, perimeter) = (st.len() - 1, st[st.len() - 1]);
                // Starts within reach ahead and behind, with the ring wrapped once.
                let ahead =
                    |to: f64| st.partition_point(|v| *v <= to) as u64 + if to > perimeter { st.partition_point(|v| *v <= to - perimeter) as u64 } else { 0 };
                let behind = |from: f64| {
                    (n as u64 - st.partition_point(|v| *v < from) as u64)
                        + if from < 0.0 { n as u64 - st.partition_point(|v| *v < from + perimeter) as u64 } else { 0 }
                };
                let fwd = ahead(s + reach).saturating_sub(k as u64 + 1);
                let back = behind(s - reach).saturating_sub(n as u64 - k as u64);
                (fwd + back + 2).min(2 * n as u64 + 2)
            };
            for (&(ri, k, s), &(_, pos)) in arcs.iter().zip(&samples) {
                let l = [pos[0] - anchor[0], pos[1] - anchor[1]];
                let (cx, cy) = (cell_of(l[0] - rho, side), cell_of(l[1] - rho, side));
                let mut near = 0u64;
                for y in cy..=cell_of(l[1] + rho, side) {
                    for x in cx..=cell_of(l[0] + rho, side) {
                        near += cells.get(&[x as i32, y as i32]).map_or(0, |v| v.len() as u64);
                    }
                }
                work = work.saturating_add(near).saturating_add(3 * within(ri, k, s));
            }
            if work > MAX_REGION_WORK {
                displaced = false;
            }
        }
        let mut texels = field_table;
        let at_pieces = texels.len() as u32;
        texels.extend(piece_table);
        let at_rings = texels.len() as u32;
        texels.extend(ring_table);
        let at_samples = texels.len() as u32;
        texels.extend(sample_table);
        let mut grid = [0u32; 4];
        if displaced {
            let mut lists: Vec<u32> = Vec::new();
            let mut keys = Vec::with_capacity(cells.len());
            for (key, list) in &cells {
                keys.push((*key, [lists.len() as u32 + 1, list.len() as u32]));
                lists.extend(list);
            }
            let (table, slots, probes) = data::hash_table(&keys, data::max_texels(gpu));
            grid[0] = texels.len() as u32;
            texels.extend(table);
            grid[1] = texels.len() as u32;
            texels.extend(lists.chunks(4).map(|c| std::array::from_fn(|i| c.get(i).copied().unwrap_or(0))));
            grid[2] = slots;
            grid[3] = probes;
        }
        let table = data::table(gpu, "fantasymapcraft-gpu region tables", &texels)?;

        // The factors: the anchor's cell and its place in it (the side a power of two, exact in f32).
        let mut factor_words = [0u32; 12];
        if let Some(t) = factors {
            let side = (1u64 << t.log2) as f64;
            let cell = [(anchor[0] / side).floor(), (anchor[1] / side).floor()];
            if cell.iter().all(|c| (f64::from(i32::MIN)..=f64::from(i32::MAX)).contains(c)) {
                let rem = [anchor[0] - cell[0] * side, anchor[1] - cell[1] * side];
                factor_words = [
                    t.slots,
                    t.probes,
                    1 | if t.all_zero { 2 } else { 0 },
                    0,
                    cell[0] as i32 as u32,
                    cell[1] as i32 as u32,
                    0,
                    0,
                    f(side as f32),
                    f(rem[0] as f32),
                    f(rem[1] as f32),
                    0,
                ];
            }
        }
        let factored = factor_words[2] & 1 == 1;
        let n = samples.len() as u32;
        let format = wgpu::TextureFormat::Rgba32Float;
        let points = data::points_target(gpu, "fantasymapcraft-gpu region points", n, format)?;
        let parts = data::points_target(gpu, "fantasymapcraft-gpu region parts", n, format)?;
        let draw = RegionDraw {
            anchor,
            #[cfg(not(target_arch = "wasm32"))]
            samples,
            fans,
            points,
            parts,
            data: table,
            at: [0, at_pieces, at_rings, at_samples],
            grid,
            rings: geometry.rings.len() as u32,
            pieces: pieces as u32,
            fade: geometry.fade as f32,
            cell: side as f32,
            positive: geometry.rule == FillRule::Positive,
            tips_from: geometry.rings.len().saturating_sub(geometry.tips),
            factor_words,
            report: RegionReport { samples: count, work, displaced, factored: factored && displaced },
        };
        // The displacement: one point per sample.
        let factor_view = factors.map_or(&pipes.no_factors, |t| &t.view);
        let bind = draw.bind(gpu, pipes, &draw.uniform(gpu, None, [0.0; 2], [0.0; 8]), &pipes.dummy, factor_view);
        let views = [draw.points.create_view(&Default::default()), draw.parts.create_view(&Default::default())];
        let mut encoder = gpu.device().create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("fantasymapcraft-gpu region displacement") });
        {
            let attachment = |view| {
                Some(wgpu::RenderPassColorAttachment {
                    view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT), store: wgpu::StoreOp::Store },
                })
            };
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("fantasymapcraft-gpu region displacement"),
                color_attachments: &[attachment(&views[0]), attachment(&views[1])],
                ..Default::default()
            });
            pass.set_pipeline(&pipes.eval);
            pass.set_bind_group(0, &bind, &[]);
            pass.draw(0..n, 0..1);
        }
        gpu.queue().submit([encoder.finish()]);
        Ok(Some(draw))
    }

    /// The uniform block: the view (or none), the sample's offset in pixels and its one-hot
    /// channels.
    fn uniform(&self, gpu: &Gpu, view: Option<(&WetView, u32, u32)>, offset: [f32; 2], channels: [f32; 8]) -> wgpu::Buffer {
        let (corner, scale, size) = match view {
            Some((v, w, h)) => {
                let o = v.origin();
                ([(o[0] - self.anchor[0]) as f32, (o[1] - self.anchor[1]) as f32], v.quanta_per_px() as f32, [w as f32, h as f32])
            }
            None => ([0.0; 2], 1.0, [1.0; 2]),
        };
        let mut w = vec![self.points.height(), self.rings, self.pieces, 0];
        w.extend(self.at);
        w.extend(self.grid);
        w.extend([f(self.fade), f(self.cell), f(if self.report.displaced { 0.0 } else { 1.0 }), 0]);
        w.extend([f(corner[0]), f(corner[1]), f(scale), 0]);
        w.extend([f(offset[0]), f(offset[1]), 0, 0]);
        w.extend([f(size[0]), f(size[1]), 0, 0]);
        w.extend(channels.map(f));
        w.extend(self.factor_words);
        data::uniform(gpu, "fantasymapcraft-gpu region", &w)
    }

    fn bind(&self, gpu: &Gpu, pipes: &RegionPipelines, uniform: &wgpu::Buffer, displaced: &wgpu::TextureView, factors: &wgpu::TextureView) -> wgpu::BindGroup {
        gpu.device().create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("fantasymapcraft-gpu region"),
            layout: &pipes.layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: uniform.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&self.data) },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::TextureView(displaced) },
                wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::TextureView(factors) },
            ],
        })
    }

    /// The view must keep the anchor within [`MAX_LOCAL`] of its corner.
    pub(crate) fn fits(&self, view: &WetView) -> bool {
        let o = view.origin();
        (o[0] - self.anchor[0]).abs() <= MAX_LOCAL && (o[1] - self.anchor[1]).abs() <= MAX_LOCAL
    }

    /// Records the fill of the displaced rings into `layer` (two textures, samples 0–3 and 4–7,
    /// not cleared here), one stencil pass per sample, in `view` over a `width × height` target.
    pub(crate) fn encode_fill(&self, gpu: &Gpu, pipes: &RegionPipelines, encoder: &mut wgpu::CommandEncoder, layer: Layer<'_>) {
        let Layer { views: layer, view, size: [width, height] } = layer;
        let device = gpu.device();
        // The region's fans, then the tips' (counted with saturation).
        let kept: Vec<([u32; 2], bool)> = self.fans.iter().enumerate().filter(|(_, f)| f[1] >= 3).map(|(i, f)| (*f, i >= self.tips_from)).collect();
        let tips_at = kept.iter().position(|(_, tip)| *tip).unwrap_or(kept.len());
        let fans: Vec<[u32; 2]> = kept.iter().map(|(f, _)| *f).collect();
        if fans.is_empty() {
            return;
        }
        let mut bytes = Vec::with_capacity(fans.len() * 8);
        for [a, b] in &fans {
            bytes.extend_from_slice(&a.to_le_bytes());
            bytes.extend_from_slice(&b.to_le_bytes());
        }
        let instances = data::filled(gpu, "fantasymapcraft-gpu region fans", bytes, wgpu::BufferUsages::VERTEX);
        let stencil = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("fantasymapcraft-gpu region stencil"),
            size: wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Stencil8,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        });
        let stencil_view = stencil.create_view(&wgpu::TextureViewDescriptor::default());
        let displaced = self.points.create_view(&wgpu::TextureViewDescriptor::default());
        let base = if self.positive { POSITIVE_BASE } else { 0 };
        for (k, [ox, oy]) in SAMPLES.iter().enumerate() {
            let mut channels = [0.0; 8];
            channels[k] = 1.0;
            let uniform = self.uniform(gpu, Some((view, width, height)), [*ox as f32, *oy as f32], channels);
            let bind = self.bind(gpu, pipes, &uniform, &displaced, &pipes.no_factors);
            let attachment = |view| {
                Some(wgpu::RenderPassColorAttachment {
                    view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store },
                })
            };
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("fantasymapcraft-gpu region fill"),
                color_attachments: &[attachment(layer[0]), attachment(layer[1])],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &stencil_view,
                    depth_ops: None,
                    stencil_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(base), store: wgpu::StoreOp::Discard }),
                }),
                ..Default::default()
            });
            pass.set_bind_group(0, &bind, &[]);
            pass.set_pipeline(&pipes.stencil);
            pass.set_stencil_reference(base);
            pass.set_vertex_buffer(0, instances.slice(..));
            for (i, [_, count]) in fans.iter().enumerate() {
                if i == tips_at {
                    pass.set_pipeline(&pipes.stencil_tips);
                }
                pass.draw(0..3 * (count - 2), i as u32..i as u32 + 1);
            }
            pass.set_pipeline(if self.positive { &pipes.cover_positive } else { &pipes.cover });
            pass.draw(0..3, 0..1);
        }
    }

    /// The samples as the GPU displaced them, after all work submitted so far (native only).
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn read(&self, gpu: &Gpu) -> Result<Vec<RegionSample>, GpuError> {
        let floats = |t: &wgpu::Texture| -> Result<Vec<[f32; 4]>, GpuError> {
            let raw = crate::readback::read_texture(gpu, t, 16)?;
            Ok(raw
                .as_chunks::<16>()
                .0
                .iter()
                .map(|c| std::array::from_fn(|i| f32::from_le_bytes([c[4 * i], c[4 * i + 1], c[4 * i + 2], c[4 * i + 3]])))
                .collect())
        };
        let (points, parts) = (floats(&self.points)?, floats(&self.parts)?);
        let [ax, ay] = self.anchor;
        Ok(self
            .samples
            .iter()
            .zip(points.iter().zip(&parts))
            .map(|(&(ring, pos), (p, q))| {
                let moved = q[1] >= 0.0;
                RegionSample {
                    ring,
                    pos,
                    displaced: [ax + f64::from(p[0]), ay + f64::from(p[1])],
                    normal: moved.then(|| [f64::from(p[2]), f64::from(p[3])]),
                    raw: f64::from(q[0]),
                    limit: moved.then(|| f64::from(q[1])),
                }
            })
            .collect())
    }
}

/// A 1 × 1 `Rgba32Float` texture to bind where the displaced points are not read.
fn dummy_view(gpu: &Gpu) -> wgpu::TextureView {
    gpu.device()
        .create_texture(&wgpu::TextureDescriptor {
            label: Some("fantasymapcraft-gpu region dummy"),
            size: wgpu::Extent3d { width: 1, height: 1, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba32Float,
            usage: wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        })
        .create_view(&wgpu::TextureViewDescriptor::default())
}

/// A 1 × 1 `Rgba32Uint` texture, should a table fail to be made.
fn dummy_u32(gpu: &Gpu) -> wgpu::TextureView {
    gpu.device()
        .create_texture(&wgpu::TextureDescriptor {
            label: Some("fantasymapcraft-gpu region dummy table"),
            size: wgpu::Extent3d { width: 1, height: 1, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba32Uint,
            usage: wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        })
        .create_view(&wgpu::TextureViewDescriptor::default())
}

/// The nonzero winding number of `rings` (closed, without the first point repeated) at `p`.
fn winding(rings: &[Vec<[f64; 2]>], p: [f64; 2]) -> i64 {
    let mut w = 0;
    for ring in rings {
        for (i, a) in ring.iter().enumerate() {
            let b = ring[(i + 1) % ring.len()];
            let side = (b[0] - a[0]) * (p[1] - a[1]) - (b[1] - a[1]) * (p[0] - a[0]);
            if a[1] <= p[1] {
                if b[1] > p[1] && side > 0.0 {
                    w += 1;
                }
            } else if b[1] <= p[1] && side < 0.0 {
                w -= 1;
            }
        }
    }
    w
}

/// The CPU reference of a region's wet fill: for every pixel of a `width × height` target in
/// `view`, its eight [`SAMPLES`] inside `rings` by the nonzero rule (255) or not (0), rows top to
/// bottom. `rings` are displaced rings in quanta, such as [`boundary_samples`]' displaced points
/// grouped by ring (fantasymapcraft_region::boundary_samples). Refused as
/// [`crate::wet::reference_samples`] refuses.
pub fn reference_samples(rings: &[Vec<[f64; 2]>], view: &WetView, width: u32, height: u32) -> Result<Vec<[u8; 8]>, GpuError> {
    reference_fill(rings, FillRule::NonZero, view, width, height)
}

/// [`reference_samples`] by either rule: for [`FillRule::Positive`] a sample is inside where the
/// rings turned as outer rings (positive twice-area in `geom`) outnumber those turned the other
/// way.
pub fn reference_fill(rings: &[Vec<[f64; 2]>], rule: FillRule, view: &WetView, width: u32, height: u32) -> Result<Vec<[u8; 8]>, GpuError> {
    crate::wet::check_reference(width, height)?;
    let rings: Vec<Vec<[f64; 2]>> = rings.iter().filter(|r| r.len() >= 3).cloned().collect();
    let s = view.quanta_per_px();
    let mut out = Vec::with_capacity(width as usize * height as usize);
    for y in 0..height {
        for x in 0..width {
            let [cx, cy] = view.centre(x, y);
            out.push(SAMPLES.map(|[ox, oy]| {
                let w = winding(&rings, [cx + ox * s, cy + oy * s]);
                // `winding` counts as the plane is seen with `y` up: an outer ring counts −1.
                let inside = match rule {
                    FillRule::NonZero => w != 0,
                    FillRule::Positive => w < 0,
                };
                if inside { 255 } else { 0 }
            }));
        }
    }
    Ok(out)
}
