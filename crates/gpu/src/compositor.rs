//! The compositor (architecture §5.3): a [`Frame`] of ordered runs drawn into the host's target
//! view from the [`TileAtlas`], the target runs' wet overlays and offscreen surfaces.
//!
//! Per frame: the paper mask's tiles are drawn into an `R8Unorm` texture the size of the target,
//! keeping the larger coverage where they overlap (blend `Max`). Then each target or consequence
//! run's **surface** is composed offscreen, in an `Rgba8Unorm` texture the size of the target:
//!
//! - a target run's consequence sets beneath ([`crate::TargetRun::with_beneath`]), added as a
//!   consequence run's are; then its own tiles, one instance each, where their cell starts from them, then each wet
//!   contribution in admission order, drawn over the whole surface from its [`WetOverlay`]'s layers
//!   where its cell takes it (a small `R32Uint` table, one texel per cell of the run's grid: the
//!   first contribution the cell takes, and whether its own tile is left out): an `Add` blends its
//!   coverage (the mean of `max(stable, tail)` plus the area layer, at most 1) times its colour
//!   source-over, a `Remove` multiplies what is there by `1 − coverage` (blend `Zero`,
//!   `OneMinusSrcAlpha`);
//! - a consequence run's two sets, each tile times its set's weight, added (blend `One`, `One`;
//!   a set's tiles lie in distinct cells, so they never overlap).
//!
//! Then the content pass draws the runs into the target in order, with premultiplied source-over
//! blending (`One`, `OneMinusSrcAlpha`): each stretch of consecutive static runs as one draw call
//! of tile instances, each surface as one full-target draw at its run's opacity (a target run's,
//! decision C9; 1 for a consequence run), a masked tile or surface multiplied by the mask's factor. The GPU blends draws and instances in submission order, so order is exact.
//!
//! **Memory** (§5.3: pending surfaces are on the ledger). The compositor keeps exactly the surfaces
//! the last frame it encoded used, one per target or consequence run, each `4 · width · height`
//! bytes. A surface (or paper mask) it lets go, because the view's size changed or fewer runs
//! need one, may still be read by frames encoded but not yet done on the GPU: it stays held and
//! charged as **retired** until the GPU has finished every frame encoded before the host calls
//! [`Compositor::submitted`] after its submission ([`Compositor::draw`] does). From that call on
//! the retired textures are owned by the work-done callback, which lets them go when it runs, so
//! the charge ends exactly when they are freed, also on a compositor that is not used again
//! (#87). So encoding
//! several frames of different sizes before one submission cannot hold more than the budget.
//! "Finished" is wgpu's work-done callback, which runs on whichever thread's poll or submission
//! first sees the work done: on a shared device that may be another thread, after this thread's
//! own wait for the device has returned (#221). A callback wgpu drops without running it (the rest
//! of a batch, when an earlier user callback panics) releases its textures too: the submission was
//! triaged, so the work is done (#223). [`Compositor::settle`] waits for the callbacks themselves,
//! for a host that needs the retired bytes back now.
//! [`Compositor::surface_bytes`] is what the surfaces and retired textures hold, for the host's
//! memory ledger; a frame that would take them past [`Compositor::surface_budget`] is refused
//! before anything is made ([`GpuError::OverBudget`]). The surfaces cover the view, not the map,
//! and are composed again every frame from the tiles and overlays, so they need no margin beyond
//! it. The host reports them, with the atlas, the target and the mask ([`Compositor::mask_bytes`]),
//! to the engine's account for GPU textures (`Session::set_surface_bytes`, #86).
//!
//! The target is `Rgba8Unorm` or `Bgra8Unorm` (§5.4: blending in sRGB-encoded values, never an
//! `…Srgb` format, which would blend in linear light); the CPU [`reference`](crate::reference)
//! is what it must draw.

use fantasymapcraft_brush_model::Mode;

use crate::atlas::Slot;
use crate::frame::{Run, overlay_of, tint};
use crate::{Frame, Gpu, GpuError, Placed, TILE, TileAtlas, WetOverlay};
use wgpu::util::DeviceExt as _;

/// The bytes of one placed tile in the instance buffer: origin (2 × i32), size (2 × u32), slot,
/// flags (bit 0: masked; bits 16 to 31: a static run's opacity in 65,535ths) or, for a consequence
/// set's tile, its weight's `f32` bits.
const INSTANCE_BYTES: u64 = 24;
/// The bytes of one wet contribution's instance: colour (4 × f32), index (u32).
const WET_BYTES: u64 = 20;
/// The bytes of one surface's instance in the content pass: masked (u32), opacity (f32).
const BLIT_BYTES: u64 = 8;
/// The format of the offscreen surfaces: 8 bits a channel, blended in sRGB-encoded values (§5.4).
const SURFACE: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;
/// A cell table's bit saying the cell's own tile is left out (a whole contribution starts it).
const SKIP_OWN: u32 = 1 << 31;
/// The default most the surfaces may hold, in bytes: 256 MiB (32 surfaces of 1,448 × 1,448).
pub const DEFAULT_SURFACE_BUDGET: u64 = 256 << 20;

const SHADER: &str = include_str!("composite.wgsl");

/// A texture the compositor draws into: 2D, one layer, one sample, `Rgba8Unorm` or `Bgra8Unorm`,
/// usable as a render attachment; drawn into at its first mip level, in its own format. The host
/// wraps its texture (eframe's, or the surface's) once; [`crate::target_texture`] makes one.
#[derive(Clone, Debug)]
pub struct CanvasTarget {
    texture: wgpu::Texture,
    view: wgpu::TextureView,
}

impl CanvasTarget {
    /// Refused ([`GpuError::TargetMismatch`] or [`GpuError::TargetFormat`]) unless `texture` is as
    /// above. The texture must stay live (not destroyed) and belong to the device it is drawn with:
    /// wgpu panics otherwise, and neither can be checked here.
    pub fn new(texture: wgpu::Texture) -> Result<CanvasTarget, GpuError> {
        if !matches!(texture.format(), wgpu::TextureFormat::Rgba8Unorm | wgpu::TextureFormat::Bgra8Unorm) {
            return Err(GpuError::TargetFormat { format: format!("{:?}", texture.format()) });
        }
        if texture.dimension() != wgpu::TextureDimension::D2
            || texture.depth_or_array_layers() != 1
            || texture.sample_count() != 1
            || !texture.usage().contains(wgpu::TextureUsages::RENDER_ATTACHMENT)
        {
            return Err(GpuError::TargetMismatch);
        }
        let view = texture.create_view(&wgpu::TextureViewDescriptor {
            label: Some("fantasymapcraft-gpu target"),
            format: Some(texture.format()),
            dimension: Some(wgpu::TextureViewDimension::D2),
            base_mip_level: 0,
            mip_level_count: Some(1),
            base_array_layer: 0,
            array_layer_count: Some(1),
            ..Default::default()
        });
        Ok(CanvasTarget { texture, view })
    }

    pub fn texture(&self) -> &wgpu::Texture {
        &self.texture
    }

    /// What the target holds on the GPU, in bytes: four a pixel (both formats), for the host's
    /// memory ledger (D135: every GPU texture counts at its size).
    pub fn bytes(&self) -> u64 {
        surface_bytes(self.texture.width(), self.texture.height())
    }
}

/// The compositor for one target format on one device. It keeps the mask texture between frames
/// of the same size, and the surfaces of the last frame (see the [module](self) docs).
#[derive(Debug)]
pub struct Compositor {
    format: wgpu::TextureFormat,
    layout: wgpu::BindGroupLayout,
    overlay_layout: wgpu::BindGroupLayout,
    cells_layout: wgpu::BindGroupLayout,
    surface_layout: wgpu::BindGroupLayout,
    content: wgpu::RenderPipeline,
    mask: wgpu::RenderPipeline,
    /// A surface drawn into the target.
    blit: wgpu::RenderPipeline,
    /// A target run's own tiles into its surface.
    start: wgpu::RenderPipeline,
    /// A contribution that adds, and one that erases.
    add: wgpu::RenderPipeline,
    remove: wgpu::RenderPipeline,
    /// A consequence set's tiles at their weight.
    weighted: wgpu::RenderPipeline,
    mask_texture: Option<(u32, u32, wgpu::TextureView)>,
    /// Bound in place of the mask while the mask itself is drawn (a texture cannot be read and
    /// drawn into in one pass); the mask shader does not read it.
    no_mask: wgpu::TextureView,
    surfaces: Vec<(u32, u32, wgpu::TextureView)>,
    surface_budget: u64,
    /// Textures let go since the last [`Compositor::submitted`], with their bytes.
    retiring: Vec<(u64, wgpu::TextureView)>,
    /// Textures let go before a submission, held until the GPU has finished it.
    in_flight: Vec<InFlight>,
    /// Whether a frame was encoded since the last [`Compositor::submitted`], and whether the
    /// GPU has done the work submitted by then: while either holds, a texture let go may still be
    /// read.
    encoded: bool,
    last_done: Option<std::sync::Arc<std::sync::atomic::AtomicBool>>,
    /// Whether an entry let go since the last [`Compositor::settle`] had its callback dropped by
    /// wgpu unrun, for `settle` to report (#223).
    #[cfg(not(target_arch = "wasm32"))]
    dropped: bool,
}

/// Retired textures held until the GPU has done the work submitted before them. Natively the
/// textures themselves are owned by the work-done callback ([`Finished`]), so they are let go the
/// moment the GPU is done, whether or not the compositor is used again: what [`charged`] stops
/// counting is already freed (#87). In a browser a texture cannot be sent to the callback (wgpu
/// asks `Send` of it), so the entry holds them until it is pruned. Generic over what is held, for
/// the unit tests.
#[derive(Debug)]
struct InFlight {
    bytes: u64,
    /// Set when wgpu is through with the work-done callback: it has run it, or dropped it unrun
    /// (#223). Either way the submission was triaged, so its work is done: a callback wgpu drops
    /// (another user callback of its batch panicked, say) must not keep the entry charged forever.
    /// Natively set only after the textures are let go.
    done: std::sync::Arc<std::sync::atomic::AtomicBool>,
    /// Set when the callback ran: `done` without `ran` is a callback wgpu dropped.
    ran: std::sync::Arc<std::sync::atomic::AtomicBool>,
    /// The other end is owned by the work-done callback: a send ends when wgpu has run the
    /// callback (or dropped it), never before ([`Compositor::settle`]).
    #[cfg(not(target_arch = "wasm32"))]
    wait: std::sync::mpsc::SyncSender<()>,
    /// In a browser, the textures, until the entry is pruned.
    #[cfg(target_arch = "wasm32")]
    _held: Box<dyn std::any::Any>,
}

/// What the work-done callback owns: natively the retired textures, dropped when the callback has
/// run or when wgpu drops it unrun, and it marks the entry done either way, after letting them go.
struct Finished<T> {
    done: std::sync::Arc<std::sync::atomic::AtomicBool>,
    held: Vec<T>,
    /// Dropped after `done` is set ([`Drop`] runs before the fields drop), so a send that ends
    /// sees the entry done.
    #[cfg(not(target_arch = "wasm32"))]
    _gone: std::sync::mpsc::Receiver<()>,
}

impl<T> Drop for Finished<T> {
    fn drop(&mut self) {
        // The textures go first: an entry seen done holds nothing.
        self.held.clear();
        self.done.store(true, std::sync::atomic::Ordering::Release);
    }
}

impl InFlight {
    /// An entry for `held` (`bytes` of them) and the work-done callback that owns them natively
    /// and releases them.
    #[cfg(not(target_arch = "wasm32"))]
    fn new<T: Send + 'static>(bytes: u64, held: Vec<T>) -> (InFlight, impl FnOnce() + Send + 'static) {
        let done = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let ran = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let (wait, gone) = std::sync::mpsc::sync_channel::<()>(0);
        let finished = Finished { done: std::sync::Arc::clone(&done), held, _gone: gone };
        let flag = std::sync::Arc::clone(&ran);
        let callback = move || {
            flag.store(true, std::sync::atomic::Ordering::Release);
            drop(finished);
        };
        (InFlight { bytes, done, ran, wait }, callback)
    }

    /// An entry holding `held` (`bytes` of them) until pruned, and the work-done callback that
    /// marks it done.
    #[cfg(target_arch = "wasm32")]
    fn new<T: 'static>(bytes: u64, held: Vec<T>) -> (InFlight, impl FnOnce() + Send + 'static) {
        let done = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let ran = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let finished = Finished::<()> { done: std::sync::Arc::clone(&done), held: Vec::new() };
        let flag = std::sync::Arc::clone(&ran);
        let callback = move || {
            flag.store(true, std::sync::atomic::Ordering::Release);
            drop(finished);
        };
        (InFlight { bytes, done, ran, _held: Box::new(held) }, callback)
    }

    fn done(&self) -> bool {
        self.done.load(std::sync::atomic::Ordering::Acquire)
    }

    fn ran(&self) -> bool {
        self.ran.load(std::sync::atomic::Ordering::Acquire)
    }
}

/// Lets go of the entries wgpu is through with; whether any of them had its callback dropped unrun.
/// Each entry is read once, `done` before `ran` (the callback stores `ran` before it marks the
/// entry done), so one that finishes meanwhile is either kept or judged as it ended.
fn prune(in_flight: &mut Vec<InFlight>) -> bool {
    let mut dropped = false;
    in_flight.retain(|f| {
        let done = f.done();
        if done && !f.ran() {
            dropped = true;
        }
        !done
    });
    dropped
}

/// What the entries wgpu is not yet through with hold, in bytes.
fn charged(in_flight: &[InFlight]) -> u64 {
    in_flight.iter().filter(|f| !f.done()).fold(0_u64, |t, f| t.saturating_add(f.bytes))
}

impl Compositor {
    /// A compositor drawing into `format`; refused unless it is `Rgba8Unorm` or `Bgra8Unorm`.
    pub fn new(gpu: &Gpu, format: wgpu::TextureFormat) -> Result<Compositor, GpuError> {
        gpu.usable()?;
        if !matches!(format, wgpu::TextureFormat::Rgba8Unorm | wgpu::TextureFormat::Bgra8Unorm) {
            return Err(GpuError::TargetFormat { format: format!("{format:?}") });
        }
        let device = gpu.device();
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("fantasymapcraft-gpu composite"),
            source: wgpu::ShaderSource::Wgsl(SHADER.into()),
        });
        let texture = |binding, view_dimension, sample_type| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture { sample_type, view_dimension, multisampled: false },
            count: None,
        };
        let float = wgpu::TextureSampleType::Float { filterable: false };
        let uniform = |binding| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
            ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None },
            count: None,
        };
        let group =
            |label, entries: &[wgpu::BindGroupLayoutEntry]| device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: Some(label), entries });
        let layout = group(
            "fantasymapcraft-gpu composite",
            &[uniform(0), texture(1, wgpu::TextureViewDimension::D2Array, float), texture(2, wgpu::TextureViewDimension::D2, float)],
        );
        let overlay_layout =
            group("fantasymapcraft-gpu wet overlay", &std::array::from_fn::<_, 5, _>(|i| texture(i as u32, wgpu::TextureViewDimension::D2, float)));
        let cells_layout = group("fantasymapcraft-gpu target cells", &[texture(0, wgpu::TextureViewDimension::D2, wgpu::TextureSampleType::Uint), uniform(1)]);
        let surface_layout = group("fantasymapcraft-gpu surface", &[texture(2, wgpu::TextureViewDimension::D2, float)]);
        let pipeline_layout = |groups: &[Option<&wgpu::BindGroupLayout>]| {
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("fantasymapcraft-gpu composite"),
                bind_group_layouts: groups,
                immediate_size: 0,
            })
        };
        let tiles_layout = pipeline_layout(&[Some(&layout)]);
        let start_layout = pipeline_layout(&[Some(&layout), None, Some(&cells_layout)]);
        let wet_layout = pipeline_layout(&[Some(&layout), Some(&overlay_layout), Some(&cells_layout)]);
        let blit_layout = pipeline_layout(&[Some(&layout), None, Some(&surface_layout)]);
        let placed = wgpu::vertex_attr_array![0 => Sint32x2, 1 => Uint32x2, 2 => Uint32, 3 => Uint32];
        let wet_attributes = wgpu::vertex_attr_array![0 => Float32x4, 1 => Uint32];
        let blit_attributes = wgpu::vertex_attr_array![0 => Uint32, 1 => Float32];
        let pipeline = |(vs, fs): (&str, &str), layout: &wgpu::PipelineLayout, stride, attributes: &[wgpu::VertexAttribute], format, blend| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("fantasymapcraft-gpu composite"),
                layout: Some(layout),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some(vs),
                    compilation_options: Default::default(),
                    buffers: &[Some(wgpu::VertexBufferLayout { array_stride: stride, step_mode: wgpu::VertexStepMode::Instance, attributes })],
                },
                primitive: wgpu::PrimitiveState::default(),
                depth_stencil: None,
                multisample: wgpu::MultisampleState::default(),
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some(fs),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState { format, blend: Some(blend), write_mask: wgpu::ColorWrites::ALL })],
                }),
                multiview_mask: None,
                cache: None,
            })
        };
        let premultiplied = wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING;
        let component = |src_factor, dst_factor, operation| wgpu::BlendComponent { src_factor, dst_factor, operation };
        let max = component(wgpu::BlendFactor::One, wgpu::BlendFactor::One, wgpu::BlendOperation::Max);
        let erase = component(wgpu::BlendFactor::Zero, wgpu::BlendFactor::OneMinusSrcAlpha, wgpu::BlendOperation::Add);
        let sum = component(wgpu::BlendFactor::One, wgpu::BlendFactor::One, wgpu::BlendOperation::Add);
        let content = pipeline(("vs", "fs_content"), &tiles_layout, INSTANCE_BYTES, &placed, format, premultiplied);
        let mask =
            pipeline(("vs", "fs_mask"), &tiles_layout, INSTANCE_BYTES, &placed, wgpu::TextureFormat::R8Unorm, wgpu::BlendState { color: max, alpha: max });
        let blit = pipeline(("vs_blit", "fs_blit"), &blit_layout, BLIT_BYTES, &blit_attributes, format, premultiplied);
        let start = pipeline(("vs", "fs_start"), &start_layout, INSTANCE_BYTES, &placed, SURFACE, premultiplied);
        let add = pipeline(("vs_wet", "fs_wet_add"), &wet_layout, WET_BYTES, &wet_attributes, SURFACE, premultiplied);
        let remove = pipeline(("vs_wet", "fs_wet_remove"), &wet_layout, WET_BYTES, &wet_attributes, SURFACE, wgpu::BlendState { color: erase, alpha: erase });
        let weighted = pipeline(("vs", "fs_weighted"), &tiles_layout, INSTANCE_BYTES, &placed, SURFACE, wgpu::BlendState { color: sum, alpha: sum });
        let no_mask = mask_texture(device, 1, 1);
        Ok(Compositor {
            format,
            layout,
            overlay_layout,
            cells_layout,
            surface_layout,
            content,
            mask,
            blit,
            start,
            add,
            remove,
            weighted,
            mask_texture: None,
            no_mask,
            surfaces: Vec::new(),
            surface_budget: DEFAULT_SURFACE_BUDGET,
            retiring: Vec::new(),
            in_flight: Vec::new(),
            encoded: false,
            last_done: None,
            #[cfg(not(target_arch = "wasm32"))]
            dropped: false,
        })
    }

    pub fn format(&self) -> wgpu::TextureFormat {
        self.format
    }

    /// What the surfaces of the last frame and the retired textures not yet released hold, in
    /// bytes: the pending surfaces' charge on the host's memory ledger.
    pub fn surface_bytes(&self) -> u64 {
        self.live_bytes().saturating_add(self.retired_bytes())
    }

    /// What the paper mask's texture of the last frame holds, in bytes (one a pixel, made for
    /// every frame whether it has a mask or not): beside [`Compositor::surface_bytes`] on the
    /// host's ledger. A mask texture let go is counted there, as retired, until the GPU is done.
    pub fn mask_bytes(&self) -> u64 {
        self.mask_texture.as_ref().map_or(0, |(w, h, _)| u64::from(*w) * u64::from(*h))
    }

    fn live_bytes(&self) -> u64 {
        self.surfaces.iter().fold(0_u64, |t, (w, h, _)| t.saturating_add(surface_bytes(*w, *h)))
    }

    fn retired_bytes(&self) -> u64 {
        let retiring = self.retiring.iter().fold(0_u64, |t, (b, _)| t.saturating_add(*b));
        retiring.saturating_add(charged(&self.in_flight))
    }

    /// The host submitted everything it encoded with this compositor so far: the textures retired
    /// since are released once the GPU has finished that work (see the [module](self) docs).
    pub fn submitted(&mut self, gpu: &Gpu) {
        self.prune();
        if !self.encoded && self.retiring.is_empty() {
            return;
        }
        self.encoded = false;
        let retiring = std::mem::take(&mut self.retiring);
        let bytes = retiring.iter().fold(0_u64, |t, (b, _)| t.saturating_add(*b));
        let (entry, callback) = InFlight::new(bytes, retiring.into_iter().map(|(_, v)| v).collect());
        gpu.queue().on_submitted_work_done(callback);
        self.last_done = Some(std::sync::Arc::clone(&entry.done));
        self.in_flight.push(entry);
    }

    /// Lets go of the retired textures whose work is done, noting a dropped callback for `settle`.
    fn prune(&mut self) {
        let _dropped = prune(&mut self.in_flight);
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.dropped |= _dropped;
        }
    }

    /// Waits until the GPU has finished the work submitted so far and wgpu has run this
    /// compositor's work-done callbacks for it, then gives back the textures retired before the
    /// last [`Compositor::submitted`]: for a host whose ledger needs those bytes now (a frame
    /// refused over budget, shutting down) rather than when the callbacks next run. Waiting on
    /// the device is not enough on a shared device: another thread's poll or submission may have
    /// collected the callbacks and not run them yet (#221). Textures let go since the last
    /// `submitted` stay charged. Fails ([`GpuError::Wait`]) if its poll returns an error, or if
    /// wgpu dropped a callback without running it since the last `settle` (even one whose
    /// textures `encode` or `submitted` already let go), after giving back that callback's textures
    /// all the same (their work is done: #223); a device lost, before or meanwhile, is
    /// [`GpuError::DeviceLost`] when it is watched. The wait has no bound: it lasts until the GPU's work is
    /// done and the thread holding the callbacks has run them, so calling it from inside a wgpu
    /// callback deadlocks. Native only: a browser runs the callbacks from its event loop.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn settle(&mut self, gpu: &Gpu) -> Result<(), GpuError> {
        gpu.usable()?;
        gpu.wait()?;
        // Every callback was registered before that wait, so its work is done and it was collected
        // by this poll (and has run) or by another thread, which runs it next. A rendezvous send
        // ends only when the callback has dropped its receiver: it has run (or wgpu dropped it).
        for f in &self.in_flight {
            let _ = f.wait.send(());
        }
        let dropped = std::mem::take(&mut self.dropped) | self.in_flight.iter().any(|f| !f.ran());
        self.in_flight.clear();
        if dropped {
            return Err(GpuError::Wait { detail: "wgpu dropped a work-done callback without running it".into() });
        }
        Ok(())
    }

    /// Whether a texture the compositor lets go now may still be read by work encoded or not yet
    /// done on the GPU.
    fn in_use(&self) -> bool {
        self.encoded || self.last_done.as_ref().is_some_and(|d| !d.load(std::sync::atomic::Ordering::Acquire))
    }

    /// The most the surfaces may hold, in bytes.
    pub fn surface_budget(&self) -> u64 {
        self.surface_budget
    }

    /// Sets the most the surfaces may hold (what the host's memory ledger leaves them), from the
    /// next frame.
    pub fn set_surface_budget(&mut self, bytes: u64) {
        self.surface_budget = bytes;
    }

    /// Records `frame` into `encoder`, drawing into `target`, its target runs' contributions from
    /// `wet` (one overlay per contribution, of the frame's size, on this device): refused if
    /// `target` is not of this compositor's format and the frame's size, a side is past the
    /// device's texture side, the frame places a tile `atlas` does not hold, a contribution has no
    /// overlay ([`GpuError::MissingOverlay`]), two, or one of another size
    /// ([`GpuError::TargetMismatch`]), or the frame's surfaces would pass the budget
    /// ([`GpuError::OverBudget`]). Nothing is recorded or made when refused. Each call has its own
    /// uniforms, instances and cell tables, so several frames may be encoded before one submission.
    pub fn encode(
        &mut self,
        gpu: &Gpu,
        encoder: &mut wgpu::CommandEncoder,
        atlas: &TileAtlas,
        wet: &[&WetOverlay],
        frame: &Frame,
        target: &CanvasTarget,
    ) -> Result<(), GpuError> {
        gpu.usable()?;
        let (width, height) = (frame.width(), frame.height());
        let max = gpu.caps().max_texture_side();
        if width > max || height > max {
            return Err(GpuError::TooLarge { what: "canvas", width, height, max });
        }
        let t = &target.texture;
        if (t.width(), t.height()) != (width, height) || t.format() != self.format {
            return Err(GpuError::TargetMismatch);
        }
        let masked = frame.mask().is_some();
        let mask_tiles = instances(atlas, frame.mask().map_or(&[][..], |m| m.tiles()).iter().map(|p| (p, 0)))?;

        // Everything checked and laid out before anything is recorded or made.
        let mut content: Vec<u8> = Vec::new();
        let mut tiles: u32 = 0;
        let mut steps: Vec<Step> = Vec::new();
        let mut blits: Vec<u8> = Vec::new();
        let mut surfaces: Vec<Surface> = Vec::new();
        for run in frame.runs() {
            match run {
                Run::Static(r) => {
                    let Some((bytes, n)) = instances(atlas, r.tiles().iter().map(|p| (p, r.flags(masked))))? else { continue };
                    content.extend_from_slice(&bytes);
                    match steps.last_mut() {
                        Some(Step::Tiles(range)) => range.end += n,
                        _ => steps.push(Step::Tiles(tiles..tiles + n)),
                    }
                    tiles += n;
                }
                Run::Target(r) => {
                    let beneath = match r.beneath() {
                        Some(sets) => weighted(atlas, sets)?,
                        None => None,
                    };
                    let own = instances(atlas, r.own().iter().map(|p| (p, 0)))?;
                    let mut wets = Vec::with_capacity(r.wet().len());
                    let mut bytes = Vec::with_capacity(r.wet().len() * WET_BYTES as usize);
                    for (j, w) in r.wet().iter().enumerate() {
                        let overlay = overlay_of(w.overlay(), wet, width, height)?;
                        for c in tint(w, overlay)? {
                            bytes.extend_from_slice(&c.to_le_bytes());
                        }
                        // At most MAX_WET contributions, checked by `TargetRun::pending`.
                        bytes.extend_from_slice(&(j as u32).to_le_bytes());
                        wets.push((overlay, w.mode()));
                    }
                    let table = cell_table(r, width, height)?;
                    blits.extend_from_slice(&u32::from(masked && r.masked()).to_le_bytes());
                    blits.extend_from_slice(&r.opacity().to_le_bytes());
                    steps.push(Step::Surface(surfaces.len() as u32));
                    surfaces.push(Surface::Target { beneath, own, wet: wets, instances: bytes, table });
                }
                Run::Consequence(r) => {
                    let instances = weighted(atlas, r)?;
                    blits.extend_from_slice(&u32::from(masked && r.masked()).to_le_bytes());
                    blits.extend_from_slice(&1.0_f32.to_le_bytes());
                    steps.push(Step::Surface(surfaces.len() as u32));
                    surfaces.push(Surface::Consequence { instances });
                }
            }
        }
        self.prune();
        // What this frame's surfaces take, and what the surfaces it lets go stay charged for.
        let size = surface_bytes(width, height);
        let kept = self.surfaces.iter().take(surfaces.len()).filter(|(w, h, _)| (*w, *h) == (width, height)).count() as u64;
        // Textures let go stay charged only while work may still read them.
        let held = u64::from(self.in_use());
        let leaving = self.live_bytes().saturating_sub(kept.saturating_mul(size)) * held;
        let mask_leaving =
            self.mask_texture.as_ref().filter(|(w, h, _)| (*w, *h) != (width, height)).map_or(0, |(w, h, _)| u64::from(*w) * u64::from(*h)) * held;
        let needed = (surfaces.len() as u64).saturating_mul(size).saturating_add(leaving).saturating_add(mask_leaving).saturating_add(self.retired_bytes());
        if needed > self.surface_budget {
            return Err(GpuError::OverBudget { what: "pending surfaces", needed, budget: self.surface_budget });
        }

        let device = gpu.device();
        self.keep_surfaces(device, surfaces.len(), width, height);
        let mask_view = self.mask_view(device, width, height);
        let outside = frame.mask().map_or(1.0, |m| m.outside());
        let mut g = Vec::with_capacity(16);
        for v in [width as f32, height as f32, outside, 0.0] {
            g.extend_from_slice(&v.to_le_bytes());
        }
        // This frame's own uniforms: a queue write to a shared buffer would land before the whole
        // submission, so every frame encoded into it would see the last one's.
        let globals = crate::data::filled(gpu, "fantasymapcraft-gpu composite globals", g, wgpu::BufferUsages::UNIFORM);
        let bind = |mask: &wgpu::TextureView| {
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("fantasymapcraft-gpu composite"),
                layout: &self.layout,
                entries: &[
                    wgpu::BindGroupEntry { binding: 0, resource: globals.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(atlas.view()) },
                    wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::TextureView(mask) },
                ],
            })
        };
        let buffer = |bytes: &[u8]| crate::data::filled(gpu, "fantasymapcraft-gpu composite instances", bytes.to_vec(), wgpu::BufferUsages::VERTEX);

        // The mask pass always runs, so the mask texture never holds another frame's sheet.
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("fantasymapcraft-gpu paper mask"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &mask_view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT), store: wgpu::StoreOp::Store },
            })],
            ..Default::default()
        });
        if let Some((bytes, n)) = &mask_tiles {
            let b = buffer(bytes);
            pass.set_pipeline(&self.mask);
            pass.set_bind_group(0, &bind(&self.no_mask), &[]);
            pass.set_vertex_buffer(0, b.slice(..));
            pass.draw(0..6, 0..*n);
        }
        drop(pass);

        let globals_bind = bind(&mask_view);
        // Each run's surface, composed offscreen.
        for (surface, (_, _, view)) in surfaces.iter().zip(&self.surfaces) {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("fantasymapcraft-gpu run surface"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT), store: wgpu::StoreOp::Store },
                })],
                ..Default::default()
            });
            pass.set_bind_group(0, &globals_bind, &[]);
            match surface {
                Surface::Target { beneath, own, wet, instances, table } => {
                    // The consequence sets beneath the own tiles, added, before anything else.
                    if let Some((bytes, n)) = beneath {
                        let b = buffer(bytes);
                        pass.set_pipeline(&self.weighted);
                        pass.set_vertex_buffer(0, b.slice(..));
                        pass.draw(0..6, 0..*n);
                    }
                    let cells = device.create_texture_with_data(
                        gpu.queue(),
                        &wgpu::TextureDescriptor {
                            label: Some("fantasymapcraft-gpu target cells"),
                            size: wgpu::Extent3d { width: table.cols, height: table.rows, depth_or_array_layers: 1 },
                            mip_level_count: 1,
                            sample_count: 1,
                            dimension: wgpu::TextureDimension::D2,
                            format: wgpu::TextureFormat::R32Uint,
                            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                            view_formats: &[],
                        },
                        wgpu::util::TextureDataOrder::LayerMajor,
                        &table.bytes,
                    );
                    let mut u = Vec::with_capacity(16);
                    for v in [table.origin[0], table.origin[1], 0, 0] {
                        u.extend_from_slice(&v.to_le_bytes());
                    }
                    let run_uniform = crate::data::filled(gpu, "fantasymapcraft-gpu target cells", u, wgpu::BufferUsages::UNIFORM);
                    let cells_view = cells.create_view(&wgpu::TextureViewDescriptor::default());
                    let cells_bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
                        label: Some("fantasymapcraft-gpu target cells"),
                        layout: &self.cells_layout,
                        entries: &[
                            wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&cells_view) },
                            wgpu::BindGroupEntry { binding: 1, resource: run_uniform.as_entire_binding() },
                        ],
                    });
                    pass.set_bind_group(2, &cells_bind, &[]);
                    if let Some((bytes, n)) = own {
                        let b = buffer(bytes);
                        pass.set_pipeline(&self.start);
                        pass.set_vertex_buffer(0, b.slice(..));
                        pass.draw(0..6, 0..*n);
                    }
                    if !wet.is_empty() {
                        let b = buffer(instances);
                        pass.set_vertex_buffer(0, b.slice(..));
                        for (j, (overlay, mode)) in wet.iter().enumerate() {
                            let entries: Vec<_> = overlay
                                .layers()
                                .iter()
                                .enumerate()
                                .map(|(i, v)| wgpu::BindGroupEntry { binding: i as u32, resource: wgpu::BindingResource::TextureView(v) })
                                .collect();
                            let layers = device.create_bind_group(&wgpu::BindGroupDescriptor {
                                label: Some("fantasymapcraft-gpu wet overlay"),
                                layout: &self.overlay_layout,
                                entries: &entries,
                            });
                            pass.set_pipeline(if *mode == Mode::Remove { &self.remove } else { &self.add });
                            pass.set_bind_group(1, &layers, &[]);
                            pass.draw(0..6, j as u32..j as u32 + 1);
                        }
                    }
                }
                Surface::Consequence { instances } => {
                    if let Some((bytes, n)) = instances {
                        let b = buffer(bytes);
                        pass.set_pipeline(&self.weighted);
                        pass.set_vertex_buffer(0, b.slice(..));
                        pass.draw(0..6, 0..*n);
                    }
                }
            }
        }

        let load = match frame.clear() {
            Some(c) => wgpu::LoadOp::Clear(wgpu::Color {
                r: f64::from(c[0]) / 255.0,
                g: f64::from(c[1]) / 255.0,
                b: f64::from(c[2]) / 255.0,
                a: f64::from(c[3]) / 255.0,
            }),
            None => wgpu::LoadOp::Load,
        };
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("fantasymapcraft-gpu runs"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &target.view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations { load, store: wgpu::StoreOp::Store },
            })],
            ..Default::default()
        });
        let content = (!content.is_empty()).then(|| buffer(&content));
        let blits = (!blits.is_empty()).then(|| buffer(&blits));
        pass.set_bind_group(0, &globals_bind, &[]);
        for step in steps {
            match step {
                Step::Tiles(range) => {
                    if let Some(b) = content.as_ref().filter(|_| !range.is_empty()) {
                        pass.set_pipeline(&self.content);
                        pass.set_vertex_buffer(0, b.slice(..));
                        pass.draw(0..6, range);
                    }
                }
                Step::Surface(k) => {
                    let (Some(b), Some((_, _, view))) = (blits.as_ref(), self.surfaces.get(k as usize)) else { continue };
                    let surface = device.create_bind_group(&wgpu::BindGroupDescriptor {
                        label: Some("fantasymapcraft-gpu surface"),
                        layout: &self.surface_layout,
                        entries: &[wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::TextureView(view) }],
                    });
                    pass.set_pipeline(&self.blit);
                    pass.set_bind_group(2, &surface, &[]);
                    pass.set_vertex_buffer(0, b.slice(..));
                    pass.draw(0..6, k..k + 1);
                }
            }
        }
        self.encoded = true;
        Ok(())
    }

    /// [`Compositor::encode`] in an encoder of its own, submitted.
    pub fn draw(&mut self, gpu: &Gpu, atlas: &TileAtlas, wet: &[&WetOverlay], frame: &Frame, target: &CanvasTarget) -> Result<(), GpuError> {
        gpu.usable()?;
        let mut encoder = gpu.device().create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("fantasymapcraft-gpu composite") });
        self.encode(gpu, &mut encoder, atlas, wet, frame, target)?;
        gpu.queue().submit([encoder.finish()]);
        self.submitted(gpu);
        Ok(())
    }

    /// The mask texture for a `width × height` target, made anew when the size changed.
    fn mask_view(&mut self, device: &wgpu::Device, width: u32, height: u32) -> wgpu::TextureView {
        if let Some((w, h, view)) = &self.mask_texture
            && (*w, *h) == (width, height)
        {
            return view.clone();
        }
        let view = mask_texture(device, width, height);
        if let Some((w, h, old)) = self.mask_texture.replace((width, height, view.clone()))
            && self.in_use()
        {
            self.retiring.push((u64::from(w) * u64::from(h), old));
        }
        view
    }

    /// Keeps exactly `n` surfaces of `width × height`: those of another size made anew, the rest
    /// let go (a texture an encoded frame still reads lives until that frame is done).
    fn keep_surfaces(&mut self, device: &wgpu::Device, n: usize, width: u32, height: u32) {
        let in_use = self.in_use();
        let mut leaving: Vec<(u32, u32, wgpu::TextureView)> = self.surfaces.drain(n.min(self.surfaces.len())..).collect();
        for s in &mut self.surfaces {
            if (s.0, s.1) != (width, height) {
                leaving.push(std::mem::replace(s, (width, height, surface_texture(device, width, height))));
            }
        }
        if in_use {
            self.retiring.extend(leaving.into_iter().map(|(w, h, v)| (surface_bytes(w, h), v)));
        }
        while self.surfaces.len() < n {
            self.surfaces.push((width, height, surface_texture(device, width, height)));
        }
    }
}

/// One draw of the content pass.
enum Step {
    /// A range of the static tile instances.
    Tiles(std::ops::Range<u32>),
    /// A run's surface, by index (also its blit instance).
    Surface(u32),
}

/// A run's surface, laid out before anything is recorded.
enum Surface<'a> {
    Target { beneath: Option<(Vec<u8>, u32)>, own: Option<(Vec<u8>, u32)>, wet: Vec<(&'a WetOverlay, Mode)>, instances: Vec<u8>, table: CellTable },
    Consequence { instances: Option<(Vec<u8>, u32)> },
}

/// A target run's cells over the frame: one texel per cell that meets it, its first contribution
/// and [`SKIP_OWN`]; `origin` is the pixel of texel (0, 0)'s cell's top-left corner.
struct CellTable {
    cols: u32,
    rows: u32,
    origin: [i32; 2],
    bytes: Vec<u8>,
}

/// The cell table of `run` over a `width × height` frame (at most `width / TILE + 2` cells a row).
fn cell_table(run: &crate::TargetRun, width: u32, height: u32) -> Result<CellTable, GpuError> {
    let cells = run.cells();
    let t = i64::from(TILE);
    let (c0, r0) = cells.cell_of(0, 0);
    let (c1, r1) = cells.cell_of(i64::from(width) - 1, i64::from(height) - 1);
    let (cols, rows) = (c1 - c0 + 1, r1 - r0 + 1);
    let origin = [i64::from(cells.origin()[0]) + c0 * t, i64::from(cells.origin()[1]) + r0 * t];
    let fit = |v: i64| i32::try_from(v).map_err(|_| GpuError::OutOfRange { field: "target cells' origin" });
    let origin = [fit(origin[0])?, fit(origin[1])?];
    let side = |v: i64| u32::try_from(v).map_err(|_| GpuError::OutOfRange { field: "target cells" });
    let (cols, rows) = (side(cols)?, side(rows)?);
    let mut bytes = Vec::with_capacity(cols as usize * rows as usize * 4);
    for r in r0..=r1 {
        for c in c0..=c1 {
            let first = match (i32::try_from(c), i32::try_from(r)) {
                (Ok(c), Ok(r)) => cells.first(c, r),
                _ => 0,
            };
            let (own, from) = run.start(first);
            bytes.extend_from_slice(&(from | if own { 0 } else { SKIP_OWN }).to_le_bytes());
        }
    }
    Ok(CellTable { cols, rows, origin, bytes })
}

/// The bytes of a `width × height` surface.
fn surface_bytes(width: u32, height: u32) -> u64 {
    u64::from(width) * u64::from(height) * 4
}

/// A paper-mask texture of `width × height`.
fn mask_texture(device: &wgpu::Device, width: u32, height: u32) -> wgpu::TextureView {
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("fantasymapcraft-gpu paper mask"),
        size: wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::R8Unorm,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    });
    texture.create_view(&wgpu::TextureViewDescriptor::default())
}

/// A run's surface of `width × height`.
fn surface_texture(device: &wgpu::Device, width: u32, height: u32) -> wgpu::TextureView {
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("fantasymapcraft-gpu run surface"),
        size: wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: SURFACE,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    });
    texture.create_view(&wgpu::TextureViewDescriptor::default())
}

/// The instance bytes and count of `sets`' tiles, each with its set's weight, or `None` when there
/// are none; refused if one is not in `atlas`.
fn weighted(atlas: &TileAtlas, sets: &crate::ConsequenceRun) -> Result<Option<(Vec<u8>, u32)>, GpuError> {
    let mut bytes = Vec::new();
    let mut n: u32 = 0;
    for (p, weight) in sets.weighted() {
        let Slot { layer, width: w, height: h } = atlas.slot(p.key).ok_or(GpuError::MissingTile)?;
        for v in [p.x.to_le_bytes(), p.y.to_le_bytes(), w.to_le_bytes(), h.to_le_bytes(), layer.to_le_bytes(), weight.to_bits().to_le_bytes()] {
            bytes.extend_from_slice(&v);
        }
        n = n.saturating_add(1);
    }
    Ok((n > 0).then_some((bytes, n)))
}

/// The instance bytes and count of `placed` (each with its flags: bit 0 masked), or `None` when
/// there are none; refused if one is not in `atlas`.
fn instances<'a>(atlas: &TileAtlas, placed: impl Iterator<Item = (&'a Placed, u32)>) -> Result<Option<(Vec<u8>, u32)>, GpuError> {
    let mut bytes = Vec::new();
    let mut n: u32 = 0;
    for (p, masked) in placed {
        let Slot { layer, width, height } = atlas.slot(p.key).ok_or(GpuError::MissingTile)?;
        for v in [p.x.to_le_bytes(), p.y.to_le_bytes(), width.to_le_bytes(), height.to_le_bytes(), layer.to_le_bytes(), masked.to_le_bytes()] {
            bytes.extend_from_slice(&v);
        }
        n = n.saturating_add(1);
    }
    Ok((n > 0).then_some((bytes, n)))
}

#[cfg(test)]
mod tests {
    use super::{InFlight, charged, prune};

    /// A work-done callback wgpu drops without running it (as it does with the rest of a batch
    /// when an earlier user callback panics) releases its entry's charge, as one that runs does,
    /// and the entry tells the two apart (#223).
    #[test]
    fn a_dropped_work_done_callback_releases_its_charge() {
        let (dropped, callback) = InFlight::new(64, Vec::<()>::new());
        let (run, other) = InFlight::new(32, Vec::<()>::new());
        let entries = [dropped, run];
        assert_eq!(charged(&entries), 96, "both charged until wgpu is through with their callbacks");
        drop(callback);
        assert_eq!(charged(&entries), 32, "the dropped callback's entry is released");
        other();
        assert_eq!(charged(&entries), 0, "and the one that ran");
        assert!(!entries[0].ran() && entries[1].ran(), "the entries say which callback ran");
    }

    /// The retired textures are let go when the GPU is done, by the work-done callback, not when
    /// the compositor next prunes: an entry seen done holds nothing, so an idle compositor holds no
    /// texture it no longer reports (#87).
    #[test]
    fn retired_textures_go_when_the_work_done_callback_runs() {
        let texture = std::sync::Arc::new(());
        let (entry, callback) = InFlight::new(16, vec![std::sync::Arc::clone(&texture)]);
        assert_eq!(std::sync::Arc::strong_count(&texture), 2, "held while the GPU may read it");
        callback();
        assert!(entry.done(), "the entry is done");
        assert_eq!(std::sync::Arc::strong_count(&texture), 1, "and holds nothing, though nothing pruned it");
        let (entry, callback) = InFlight::new(16, vec![std::sync::Arc::clone(&texture)]);
        drop(callback);
        assert!(entry.done() && !entry.ran(), "a dropped callback lets go too");
        assert_eq!(std::sync::Arc::strong_count(&texture), 1);
    }

    /// Letting go of finished entries says whether one of them had its callback dropped, so
    /// `settle` reports it even after `encode` or `submitted` let it go (#223).
    #[test]
    fn letting_go_of_a_dropped_callbacks_entry_is_noted() {
        let (ran, callback) = InFlight::new(8, Vec::<()>::new());
        let (waiting, _pending) = InFlight::new(8, Vec::<()>::new());
        let mut entries = vec![ran, waiting];
        callback();
        assert!(!prune(&mut entries), "a callback that ran is not reported");
        assert_eq!(entries.len(), 1, "its entry is let go, the waiting one kept");
        let (dropped, callback) = InFlight::new(8, Vec::<()>::new());
        entries.push(dropped);
        drop(callback);
        assert!(prune(&mut entries), "a dropped callback is reported");
        assert_eq!(entries.len(), 1, "and its entry let go");
    }
}
