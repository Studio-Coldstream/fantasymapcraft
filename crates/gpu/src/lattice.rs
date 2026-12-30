//! Lattice looks on the GPU (CONCEPT §2.4, B.3): the two mark brushes' rough edge and deposit drawn
//! wet from `brush`'s sample store, the one source of lattice samples both evaluators read.
//!
//! **The mirror** ([`PageMirror`]). The store's pages (64 × 64 lattice points of `f32`) are copied
//! bit for bit into an `R32Float` texture array, one page per layer, and found through a **page
//! table**: an open-addressed hash of page keys with linear probing (an `Rgba32Uint` table texture:
//! the key, the page's stable layer and its scratch layer, each plus one). A point in no page reads
//! [`EMPTY`] (−1.25), as in `brush`. Pages have no border texels, so a cell on a page's edge reads
//! its neighbour through the table. Stable pages are uploaded when new or dirty and keep their
//! layer for the stroke; **scratch pages** (the provisional tail and predicted tip) are replaced as
//! a set every update, in layers of their own after the stable ones. Uploads go through the queue,
//! so draws submitted after an update see it.
//!
//! **The draw.** Each page drawn is one quad over the pixels whose lattice cell has a corner in
//! the page. Each of the eight [`SAMPLES`] of a pixel reads its cell's four corners through the
//! table (`textureLoad`, never the hardware sampler) and is inside a level as `brush::contour`
//! bounds it: the straight segments between the crossings on the cell's edges, saddles joined or
//! separated by the bilinear decider (`brush::saddle_joins`), the silhouette strict (`> 0`), deposit
//! levels not (`≥ threshold`). A sample keeps its **opacity**, `1 − Π (1 − alpha × tone)` over the
//! levels it is inside, `alpha` the ink's ([`LatticeLook::with_ink_alpha`]): the levels' paths laid
//! over each other, lowest first, each at its tone of the ink's opacity, as `derive` draws them dry
//! (coordinator call C10). A target run of a lattice look is therefore tinted by its colour made
//! opaque (the colour divided by its alpha), and its alpha must be the look's. [`reference_samples`] is the same on the CPU, with `brush`'s own crossing
//! and decider, in `f64`.
//!
//! **Stable and tail layers stay exact.** A cell with a corner in a scratch page is drawn in the
//! tail layer from the shown values (scratch over stable) and written as 0 in the stable layer; any
//! other cell is drawn in the stable layer only. So `max(stable, tail)` is the shown coverage
//! everywhere, also where the tail lowers a value. On an update the stable layer is redrawn over
//! the dirty pages and the previous and current scratch pages; the tail layer is cleared and drawn
//! over the scratch pages. A segment the sampler could not sample in time (its flat body, R16) is
//! drawn into the tail layer as its capsule.

use std::collections::BTreeMap;

use fantasymapcraft_marks::contour::Samples;
use fantasymapcraft_marks::{Level, Look, PAGE, PAGE_POINTS, PageKey, SampleBudget, SampleStore, crossing, saddle_joins};

use crate::data::{self, f};
use crate::wet::{MAX_LOCAL, SAMPLES, WetView, quantise};
use crate::{Gpu, GpuError};

/// The most levels a lattice look may have.
pub const MAX_LEVELS: usize = 8;
/// The most layers a mirror may have (stable and scratch pages together).
pub const MAX_MIRROR_LAYERS: u32 = 2048;
/// The bytes of one quad instance: rect (4 × f32), the page measured from (2 × i32), the target's
/// corner in cells from it (2 × f32).
const QUAD_BYTES: u64 = 32;

/// What the wet pass draws from a mark's lattice: the pitch, the levels and their tones, and the
/// store's page budgets.
#[derive(Clone, Debug, PartialEq)]
pub struct LatticeLook {
    pitch: u32,
    levels: Vec<(f32, f64)>,
    strict: bool,
    /// The ink's opacity, applied per level (coordinator call C10).
    ink_alpha: u8,
    max_pages: u32,
    max_scratch_pages: u32,
}

impl LatticeLook {
    /// The look of `look` (`brush::Look::levels`: the silhouette, strict, without a deposit, else the
    /// deposit's levels) for a sampler with `budget`. Refused: more than [`MAX_LEVELS`] levels, a
    /// tone outside 0 to 1 or a threshold that is not finite, and page budgets past
    /// [`MAX_MIRROR_LAYERS`] together.
    pub fn new(look: &Look, budget: SampleBudget) -> Result<LatticeLook, GpuError> {
        let levels = look.levels();
        if levels.len() > MAX_LEVELS || levels.iter().any(|(c, t)| !c.is_finite() || !(0.0..=1.0).contains(t)) {
            return Err(GpuError::OutOfRange { field: "lattice levels" });
        }
        if u64::from(budget.max_pages) + u64::from(budget.max_scratch_pages) > u64::from(MAX_MIRROR_LAYERS) {
            return Err(GpuError::TooMany { what: "mirrored pages", max: MAX_MIRROR_LAYERS });
        }
        Ok(LatticeLook {
            pitch: look.pitch(),
            levels,
            strict: !look.has_deposit(),
            ink_alpha: 255,
            max_pages: budget.max_pages,
            max_scratch_pages: budget.max_scratch_pages,
        })
    }

    /// The look for ink of opacity `alpha` (the alpha of the target run's colour; 255 by default):
    /// each level is drawn at `alpha × tone`, so a sample's opacity is `1 − Π (1 − alpha × tone)`,
    /// as the dry levels are drawn (`derive` paints each level's path in the ink colour at its tone
    /// of the ink's opacity). The target run's colour must have this alpha.
    pub fn with_ink_alpha(mut self, alpha: u8) -> LatticeLook {
        self.ink_alpha = alpha;
        self
    }

    /// The ink's opacity the levels are drawn with.
    pub fn ink_alpha(&self) -> u8 {
        self.ink_alpha
    }

    /// Level `k`'s opacity, `alpha × tone` (0 past the last level).
    pub fn level_opacity(&self, k: usize) -> f64 {
        self.levels.get(k).map_or(0.0, |(_, tone)| self.opacity(*tone))
    }

    /// Each level's opacity: `alpha × tone`.
    fn opacity(&self, tone: f64) -> f64 {
        f64::from(self.ink_alpha) / 255.0 * tone
    }

    /// The lattice pitch in quanta.
    pub fn pitch(&self) -> u32 {
        self.pitch
    }

    /// The levels, lowest first: threshold and tone.
    pub fn levels(&self) -> &[(f32, f64)] {
        &self.levels
    }

    /// Whether the levels are strict (`> threshold`: the silhouette of a brush without a deposit).
    pub fn strict(&self) -> bool {
        self.strict
    }

    fn level(&self, threshold: f32) -> Level {
        Level { value: threshold, strict: self.strict }
    }
}

/// The store's pages on the GPU (see the [module](self) docs).
#[derive(Debug)]
pub struct PageMirror {
    pages: wgpu::Texture,
    pages_view: wgpu::TextureView,
    table: wgpu::TextureView,
    slots: u32,
    probes: u32,
    max_pages: u32,
    max_scratch: u32,
    stable: BTreeMap<PageKey, u32>,
    scratch: BTreeMap<PageKey, u32>,
}

impl PageMirror {
    /// An empty mirror for `max_pages` stable and `max_scratch_pages` scratch pages; refused past
    /// the device's array layers or [`MAX_MIRROR_LAYERS`], or with no layer at all.
    pub fn new(gpu: &Gpu, max_pages: u32, max_scratch_pages: u32) -> Result<PageMirror, GpuError> {
        gpu.usable()?;
        let layers = u64::from(max_pages) + u64::from(max_scratch_pages);
        let max = gpu.caps().max_array_layers().min(MAX_MIRROR_LAYERS);
        if layers == 0 || layers > u64::from(max) {
            return Err(GpuError::TooMany { what: "mirrored pages", max });
        }
        let side = PAGE as u32;
        let pages = gpu.device().create_texture(&wgpu::TextureDescriptor {
            label: Some("fantasymapcraft-gpu sample pages"),
            size: wgpu::Extent3d { width: side, height: side, depth_or_array_layers: layers as u32 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::R32Float,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let pages_view = pages.create_view(&wgpu::TextureViewDescriptor { dimension: Some(wgpu::TextureViewDimension::D2Array), ..Default::default() });
        let (stable, scratch) = (BTreeMap::new(), BTreeMap::new());
        let (table, slots, probes) = table_of(gpu, &stable, &scratch)?;
        Ok(PageMirror { pages, pages_view, table, slots, probes, max_pages, max_scratch: max_scratch_pages, stable, scratch })
    }

    /// What the mirror holds on the GPU, in bytes: its page array and its page table (D135).
    pub fn bytes(&self) -> u64 {
        crate::data::texture_bytes(&self.pages).saturating_add(crate::data::texture_bytes(self.table.texture()))
    }

    /// The stable pages mirrored, with their layers.
    pub fn stable_pages(&self) -> impl Iterator<Item = PageKey> + '_ {
        self.stable.keys().copied()
    }

    /// The scratch pages of the last update.
    pub fn scratch_pages(&self) -> impl Iterator<Item = PageKey> + '_ {
        self.scratch.keys().copied()
    }

    /// Uploads `stable`'s pages that are new here or listed in `dirty`, and replaces the scratch set
    /// with `scratch` (every page whole). Refused, with nothing changed (no page written, the table
    /// kept), past either budget, for a page that is not [`PAGE_POINTS`] values, or for a table
    /// past the device's texels.
    /// Returns the stable pages uploaded.
    pub fn sync<S: Samples>(&mut self, gpu: &Gpu, stable: &S, dirty: &[PageKey], scratch: &[(PageKey, &[f32])]) -> Result<Vec<PageKey>, GpuError> {
        gpu.usable()?;
        let mut uploads: Vec<(PageKey, &[f32])> = Vec::new();
        let mut fresh = 0u32;
        for key in stable.page_keys() {
            let Some(page) = stable.page(key) else { continue };
            if !self.stable.contains_key(&key) {
                fresh = fresh.saturating_add(1);
                uploads.push((key, page));
            } else if dirty.contains(&key) {
                uploads.push((key, page));
            }
        }
        if self.stable.len() as u64 + u64::from(fresh) > u64::from(self.max_pages) {
            return Err(GpuError::TooMany { what: "stable pages in the mirror", max: self.max_pages });
        }
        if scratch.len() as u64 > u64::from(self.max_scratch) {
            return Err(GpuError::TooMany { what: "scratch pages in the mirror", max: self.max_scratch });
        }
        if uploads.iter().chain(scratch).any(|(_, p)| p.len() != PAGE_POINTS) {
            return Err(GpuError::OutOfRange { field: "sample page" });
        }
        // The layers and the table are worked out before anything is written, so a table the
        // device refuses leaves the mirror as it was.
        let mut stable_layers = self.stable.clone();
        let mut writes: Vec<(u32, &[f32])> = Vec::with_capacity(uploads.len() + scratch.len());
        for (key, page) in &uploads {
            let next = stable_layers.len() as u32;
            writes.push((*stable_layers.entry(*key).or_insert(next), page));
        }
        let mut scratch_layers = BTreeMap::new();
        for (i, (key, page)) in scratch.iter().enumerate() {
            let layer = self.max_pages + i as u32;
            scratch_layers.insert(*key, layer);
            writes.push((layer, page));
        }
        let (table, slots, probes) = table_of(gpu, &stable_layers, &scratch_layers)?;
        for (layer, page) in writes {
            self.write(gpu, layer, page);
        }
        (self.stable, self.scratch) = (stable_layers, scratch_layers);
        (self.table, self.slots, self.probes) = (table, slots, probes);
        Ok(uploads.into_iter().map(|(k, _)| k).collect())
    }

    fn write(&self, gpu: &Gpu, layer: u32, page: &[f32]) {
        let mut bytes = Vec::with_capacity(PAGE_POINTS * 4);
        for v in page {
            bytes.extend_from_slice(&v.to_le_bytes());
        }
        let side = PAGE as u32;
        gpu.queue().write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &self.pages,
                mip_level: 0,
                origin: wgpu::Origin3d { x: 0, y: 0, z: layer },
                aspect: wgpu::TextureAspect::All,
            },
            &bytes,
            wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(side * 4), rows_per_image: Some(side) },
            wgpu::Extent3d { width: side, height: side, depth_or_array_layers: 1 },
        );
    }

    /// One mirrored page read back from its layer, stable or scratch, bit for bit; `None` when it
    /// is not mirrored (native only).
    #[cfg(not(target_arch = "wasm32"))]
    pub fn read_page(&self, gpu: &Gpu, key: PageKey, scratch: bool) -> Result<Option<Vec<f32>>, GpuError> {
        gpu.usable()?;
        let layer = if scratch { self.scratch.get(&key) } else { self.stable.get(&key) };
        let Some(&layer) = layer else { return Ok(None) };
        let raw = crate::readback::read_layer(gpu, &self.pages, 4, layer)?;
        Ok(Some(raw.as_chunks::<4>().0.iter().map(|b| f32::from_le_bytes(*b)).collect()))
    }
}

/// The page table of `stable` and `scratch` pages at their layers, its slots and the most probes a
/// key needs: a power of two of slots, at least twice the keys, grown until no key needs more than
/// 32 probes (`data::hash_table`).
fn table_of(gpu: &Gpu, stable: &BTreeMap<PageKey, u32>, scratch: &BTreeMap<PageKey, u32>) -> Result<(wgpu::TextureView, u32, u32), GpuError> {
    let mut entries: BTreeMap<PageKey, [u32; 2]> = BTreeMap::new();
    for (k, l) in stable {
        entries.entry(*k).or_default()[0] = l + 1;
    }
    for (k, l) in scratch {
        entries.entry(*k).or_default()[1] = l + 1;
    }
    let entries: Vec<([i32; 2], [u32; 2])> = entries.into_iter().map(|(k, v)| ([k.x, k.y], v)).collect();
    let (table, slots, probes) = data::hash_table(&entries, data::max_texels(gpu));
    Ok((data::table(gpu, "fantasymapcraft-gpu page table", &table)?, slots, probes))
}

/// The CPU reference: whether `(fx, fy)` of the cell with corners `tl`, `tr`, `bl`, `br` is inside
/// `level`, by `brush`'s crossings and decider (see the [module](self) docs).
pub fn cell_inside(tl: f32, tr: f32, bl: f32, br: f32, level: Level, fx: f64, fy: f64) -> bool {
    let inside = [tl, tr, bl, br].map(|v| level.inside(v));
    let n = inside.iter().filter(|i| **i).count();
    if n == 0 || n == 4 {
        return n == 4;
    }
    let t = |a: f32, b: f32| crossing(a, b, level).unwrap_or(0.0);
    let (pt, pb, pl, pr) = ([t(tl, tr), 0.0], [t(bl, br), 1.0], [0.0, t(tl, bl)], [1.0, t(tr, br)]);
    let cross = |a: [f64; 2], b: [f64; 2], o: [f64; 2]| (b[0] - a[0]) * (fy - o[1]) - (b[1] - a[1]) * (fx - o[0]);
    // Whether the point is on the side of the corner each segment cuts off.
    let cut = [cross(pt, pl, pt) > 0.0, cross(pr, pt, pr) > 0.0, cross(pl, pb, pl) > 0.0, cross(pb, pr, pb) > 0.0];
    let [itl, itr, ibl, ibr] = inside;
    match n {
        1 => (0..4).any(|k| inside[k] && cut[k]),
        3 => !(0..4).any(|k| !inside[k] && cut[k]),
        _ => {
            let above = cross(pr, pl, pr);
            let left = cross(pt, pb, pt);
            if itl && itr {
                above > 0.0
            } else if ibl && ibr {
                above < 0.0
            } else if itl && ibl {
                left > 0.0
            } else if itr && ibr {
                left < 0.0
            } else {
                let joins = saddle_joins(tl, tr, bl, br, level);
                let [ctl, ctr, cbl, cbr] = cut;
                match (itl, joins) {
                    (true, true) => !ctr && !cbl,
                    (true, false) => ctl || cbr,
                    (false, true) => !ctl && !cbr,
                    (false, false) => ctr || cbl,
                }
            }
        }
    }
}

/// The opacity of one point at map position `p` (quanta) from the values `value(i, j)` of lattice
/// points: `1 − Π (1 − alpha × tone)` over the levels it is inside.
fn point_coverage(look: &LatticeLook, value: &impl Fn(i64, i64) -> f32, p: [f64; 2]) -> f64 {
    let h = f64::from(look.pitch);
    let (lx, ly) = (p[0] / h, p[1] / h);
    let (i, j) = (lx.floor(), ly.floor());
    let (fx, fy) = (lx - i, ly - j);
    let (i, j) = (i as i64, j as i64);
    let (tl, tr, bl, br) = (value(i, j), value(i + 1, j), value(i, j + 1), value(i + 1, j + 1));
    let clear: f64 =
        look.levels.iter().filter(|(c, _)| cell_inside(tl, tr, bl, br, look.level(*c), fx, fy)).map(|(_, tone)| 1.0 - look.opacity(*tone)).product();
    1.0 - clear
}

/// The CPU reference of a lattice look's wet coverage: every pixel's eight [`SAMPLES`] of a
/// `width × height` target in `view`, from the values a reader shows (`brush::SampleStore::shown`:
/// scratch over stable), each rounded by [`quantise`]; rows top to bottom. Refused as
/// [`crate::wet::reference_samples`] refuses.
pub fn reference_samples(look: &LatticeLook, store: &SampleStore, view: &WetView, width: u32, height: u32) -> Result<Vec<[u8; 8]>, GpuError> {
    crate::wet::check_reference(width, height)?;
    let shown = |i: i64, j: i64| store.shown(i, j);
    let s = view.quanta_per_px();
    let mut out = Vec::with_capacity(width as usize * height as usize);
    for y in 0..height {
        for x in 0..width {
            let [cx, cy] = view.centre(x, y);
            out.push(SAMPLES.map(|[ox, oy]| quantise(point_coverage(look, &shown, [cx + ox * s, cy + oy * s]))));
        }
    }
    Ok(out)
}

/// A lattice-look stroke on the GPU: its mirror, its pipelines and what was drawn last.
#[derive(Debug)]
pub(crate) struct LatticeDraw {
    pub(crate) look: LatticeLook,
    pub(crate) mirror: PageMirror,
    layout: wgpu::BindGroupLayout,
    quads: wgpu::RenderPipeline,
    /// Bound for the probe table where none is read.
    no_probes: wgpu::TextureView,
}

/// The overlay layer a pass draws into: its two textures, the view and the target's size.
pub(crate) struct Layer<'a> {
    pub(crate) views: [&'a wgpu::TextureView; 2],
    pub(crate) view: &'a WetView,
    pub(crate) size: [u32; 2],
}

/// Which layer a lattice pass draws.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Mode {
    Stable,
    Tail,
}

fn source() -> &'static str {
    include_str!("lattice.wgsl")
}

fn layout(gpu: &Gpu) -> wgpu::BindGroupLayout {
    let float = wgpu::TextureSampleType::Float { filterable: false };
    gpu.device().create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("fantasymapcraft-gpu lattice"),
        entries: &[
            data::uniform_entry(0),
            data::texture_entry(1, float, wgpu::TextureViewDimension::D2Array),
            data::texture_entry(2, wgpu::TextureSampleType::Uint, wgpu::TextureViewDimension::D2),
            data::texture_entry(3, wgpu::TextureSampleType::Uint, wgpu::TextureViewDimension::D2),
        ],
    })
}

impl LatticeDraw {
    pub(crate) fn new(gpu: &Gpu, look: &LatticeLook) -> Result<LatticeDraw, GpuError> {
        let mirror = PageMirror::new(gpu, look.max_pages, look.max_scratch_pages)?;
        let device = gpu.device();
        let layout = layout(gpu);
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("fantasymapcraft-gpu lattice"),
            source: wgpu::ShaderSource::Wgsl(source().into()),
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("fantasymapcraft-gpu lattice"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let attributes = wgpu::vertex_attr_array![0 => Float32x4, 1 => Sint32x2, 2 => Float32x2];
        let target = Some(wgpu::ColorTargetState { format: crate::wet::FORMAT, blend: None, write_mask: wgpu::ColorWrites::ALL });
        let quads = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("fantasymapcraft-gpu lattice"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: Some("vs_quad"),
                compilation_options: Default::default(),
                buffers: &[Some(wgpu::VertexBufferLayout { array_stride: QUAD_BYTES, step_mode: wgpu::VertexStepMode::Instance, attributes: &attributes })],
            },
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some("fs_quad"),
                compilation_options: Default::default(),
                targets: &[target.clone(), target],
            }),
            multiview_mask: None,
            cache: None,
        });
        let no_probes = data::table(gpu, "fantasymapcraft-gpu lattice probes", &[])?;
        Ok(LatticeDraw { look: look.clone(), mirror, layout, quads, no_probes })
    }

    /// The uniform block for `mode` in `view` over a `width × height` target.
    fn uniform(&self, gpu: &Gpu, mode: Mode, view: &WetView, width: u32, height: u32) -> wgpu::Buffer {
        let mut thresholds = [0.0f32; MAX_LEVELS];
        let mut tones = [0.0f32; MAX_LEVELS];
        for (k, (c, t)) in self.look.levels.iter().enumerate().take(MAX_LEVELS) {
            thresholds[k] = *c;
            tones[k] = self.look.opacity(*t) as f32;
        }
        let mut w = vec![self.mirror.slots, self.mirror.probes, u32::from(mode == Mode::Tail), self.look.levels.len() as u32];
        let cells_per_px = view.quanta_per_px() / f64::from(self.look.pitch);
        w.extend([f(cells_per_px as f32), f(if self.look.strict { 1.0 } else { 0.0 }), f(width as f32), f(height as f32)]);
        w.extend(thresholds.map(f));
        w.extend(tones.map(f));
        data::uniform(gpu, "fantasymapcraft-gpu lattice", &w)
    }

    fn bind(&self, gpu: &Gpu, uniform: &wgpu::Buffer, probes: &wgpu::TextureView) -> wgpu::BindGroup {
        gpu.device().create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("fantasymapcraft-gpu lattice"),
            layout: &self.layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: uniform.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&self.mirror.pages_view) },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::TextureView(&self.mirror.table) },
                wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::TextureView(probes) },
            ],
        })
    }

    /// The quad of page `key` in `view` over a `width × height` target: the pixels of every cell
    /// with a corner in the page, grown by a pixel, clipped; `None` when nothing is left or the page
    /// is too far from the view for `f32`.
    fn quad(&self, key: PageKey, view: &WetView, width: u32, height: u32) -> Option<[u8; QUAD_BYTES as usize]> {
        let h = f64::from(self.look.pitch);
        let side = PAGE as f64;
        let (i0, j0) = (f64::from(key.x) * side, f64::from(key.y) * side);
        let s = view.quanta_per_px();
        let o = view.origin();
        let px = |cell: f64, origin: f64| (cell * h - origin) / s;
        let x0 = (px(i0 - 1.0, o[0]) - 1.0).floor().max(0.0);
        let y0 = (px(j0 - 1.0, o[1]) - 1.0).floor().max(0.0);
        let x1 = (px(i0 + side + 1.0, o[0]) + 1.0).ceil().min(f64::from(width));
        let y1 = (px(j0 + side + 1.0, o[1]) + 1.0).ceil().min(f64::from(height));
        if !(x0 < x1 && y0 < y1) {
            return None;
        }
        // Every quad of a draw measures from one page, the one under the target's corner, so a
        // pixel two quads cover is computed the same by both: the corner in cells from that page's
        // first point, under a page.
        let base = [(o[0] / h / side).floor(), (o[1] / h / side).floor()];
        if !base.iter().all(|b| (f64::from(i32::MIN)..=f64::from(i32::MAX)).contains(b)) {
            return None;
        }
        let cells = [o[0] / h - base[0] * side, o[1] / h - base[1] * side];
        if !cells.iter().all(|c| c.abs() <= MAX_LOCAL) {
            return None;
        }
        let mut out = [0u8; QUAD_BYTES as usize];
        let (bx, by) = (base[0] as i32, base[1] as i32);
        let words = [f(x0 as f32), f(y0 as f32), f(x1 as f32), f(y1 as f32), bx as u32, by as u32, f(cells[0] as f32), f(cells[1] as f32)];
        for (chunk, w) in out.chunks_mut(4).zip(words) {
            chunk.copy_from_slice(&w.to_le_bytes());
        }
        Some(out)
    }

    /// Records `keys`' quads into `layer` in `mode` (not cleared here).
    pub(crate) fn encode(&self, gpu: &Gpu, encoder: &mut wgpu::CommandEncoder, layer: Layer<'_>, mode: Mode, keys: &[PageKey]) {
        let Layer { views: layer, view, size: [width, height] } = layer;
        let bytes: Vec<u8> = keys.iter().filter_map(|k| self.quad(*k, view, width, height)).flatten().collect();
        if bytes.is_empty() {
            return;
        }
        let n = (bytes.len() as u64 / QUAD_BYTES) as u32;
        let buffer = data::filled(gpu, "fantasymapcraft-gpu lattice quads", bytes, wgpu::BufferUsages::VERTEX);
        let uniform = self.uniform(gpu, mode, view, width, height);
        let bind = self.bind(gpu, &uniform, &self.no_probes);
        let attachment = |view| {
            Some(wgpu::RenderPassColorAttachment {
                view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store },
            })
        };
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("fantasymapcraft-gpu lattice"),
            color_attachments: &[attachment(layer[0]), attachment(layer[1])],
            ..Default::default()
        });
        pass.set_pipeline(&self.quads);
        pass.set_bind_group(0, &bind, &[]);
        pass.set_vertex_buffer(0, buffer.slice(..));
        pass.draw(0..6, 0..n);
    }

    /// The values the shader reads at lattice points `(i, j)` through the page table: stable, or
    /// shown (scratch over stable). Native only.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn probe(&self, gpu: &Gpu, points: &[(i64, i64)], shown: bool) -> Result<Vec<f32>, GpuError> {
        let n = u32::try_from(points.len()).ok().filter(|n| (1..=crate::noise::MAX_NOISE_PROBES).contains(n));
        let n = n.ok_or(GpuError::TooMany { what: "lattice probes", max: crate::noise::MAX_NOISE_PROBES })?;
        let mut texels = Vec::with_capacity(points.len());
        for &(i, j) in points {
            let (key, at) = PageKey::of(i, j).ok_or(GpuError::OutOfRange { field: "lattice probe" })?;
            texels.push([key.x as u32, key.y as u32, at as u32, u32::from(shown)]);
        }
        let probes = data::table(gpu, "fantasymapcraft-gpu lattice probes", &texels)?;
        let format = wgpu::TextureFormat::R32Float;
        let target = data::points_target(gpu, "fantasymapcraft-gpu lattice probe", n, format)?;
        let view = WetView::new([0.0; 2], 1.0)?;
        let uniform = self.uniform(gpu, Mode::Stable, &view, crate::data::OUT_WIDTH, target.height());
        let bind = self.bind(gpu, &uniform, &probes);
        let pipeline = crate::noise::points_pipeline(gpu, source(), &self.layout, "fs_probe", format);
        let raw = crate::noise::run_points(gpu, &pipeline, &[&bind], &target, n)?;
        Ok(raw.as_chunks::<4>().0.iter().take(points.len()).map(|b| f32::from_le_bytes(*b)).collect())
    }
}
