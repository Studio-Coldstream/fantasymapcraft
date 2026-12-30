//! The GPU canvas (architecture §5.2, §5.3; R5 V4b, V4c): the tiles `render` draws, uploaded to
//! `gpu`'s tile atlas on the host's device, composited into a target the size of the canvas in
//! physical pixels, and shown by the paint callback ([`super::present`]) in egui's own pass, texel
//! for texel. At rest the tiles are one static run; while strokes are wet the land layer is a
//! target run between the layers below and above it ([`GpuCanvas::composite`], [`super::wet`]).
//!
//! **The pixel grid.** The compositor places tiles at whole pixels at their own resolution, so
//! this path draws its tiles at the screen's: the zoom is snapped to a whole number of quanta per
//! physical pixel (`q`), tile corners are grid points, and the view's centre is snapped so that
//! the map's zoomed pixels fall on the screen's (the canvas's `snap`). Tiles are [`TILE`] zoomed
//! pixels a side, keyed by `q` and their column and row; a pan moves them by whole pixels and
//! keeps them, a zoom draws new ones.
//!
//! **While a zoom's tiles are drawn** (a wheel or touchpad zoom changes `q` every frame), the
//! target keeps the last complete picture and the paint callback shows it scaled and moved to the
//! view (a warp, bilinear: transient, not texel for texel), as the CPU path keeps a stale tile on
//! screen until its replacement is ready. The new grid is composited, and shown texel for texel,
//! once every tile it shows is held (or could not be: a failed tile, a full atlas, said). Before
//! the first complete picture, what is held is composited as it comes.
//!
//! **Memory (D135).** The atlas (every slot at its size), the target, the compositor's mask and
//! surfaces and the wet strokes' overlays are the session's GPU surfaces
//! (`Session::set_surface_bytes`, never evicted). The
//! atlas has as many slots as what the ledger leaves the surfaces (`Session::surface_allowance`)
//! holds beside the target and the mask, at most [`MAX_SLOTS`]; it is made again smaller when that
//! falls below it, and larger when tiles on screen did not fit and the allowance has grown. Before
//! the target or the atlas is made again, the canvas waits for the GPU to finish the frames that
//! read the old ones (`Compositor::settle`), so the old textures and paper mask are freed at once,
//! never held as retired beside the new ones on an adapter that runs wgpu's callbacks late. Its
//! residency is the canvas's, as for egui textures: the tile used longest ago that is not on screen
//! makes room (a tile split at the land layer takes a slot per part). A tile on screen the atlas
//! cannot take is left empty, and the status line says the canvas reached its memory limit. The
//! atlas is sized first: the wet strokes' overlays and the target run's surface take what is left,
//! and when that is too little the frame is drawn simplified (§5.3's combined run) and said.
//!
//! **The CPU path** ([`Route::Cpu`]) is the canvas before V4b: tiles at a power-of-two resolution
//! as egui textures, within the cache allowance. It is taken, and the reason said, with no adapter
//! (no [`GpuHost`]: OpenGL, or no wgpu device), for a view or a window wider or taller than the device's
//! texture side, when the memory left cannot hold the target and one tile, or once the device
//! failed.

use std::sync::Arc;

use std::collections::BTreeMap;

use egui::mutex::RwLock;
use fantasymapcraft_base::ObjectId;
use fantasymapcraft_derive::{MAX_RASTER_SIDE, Pixels, RunKind, ViewId};
use fantasymapcraft_gpu::{
    CanvasTarget, Cells, Compositor, ConsequenceRun, Frame, Gpu, MAX_SLOTS, PaperMask, Placed, Run, StaticRun, TILE, TargetRun, TileAtlas, TileKey, WetView,
};

use super::present::Presenter;
use super::wet::WetStrokes;
use crate::i18n::{tr, trf};

/// The target's format: blended in sRGB-encoded values, never `…Srgb` (§5.4); the paint callback
/// decodes it for an sRGB window.
const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;

/// The host's GPU, for the canvas: the device eframe draws with (`Gpu::from_host`) or a headless
/// one in tests, and where the canvas is shown.
#[derive(Clone)]
pub struct GpuHost {
    pub gpu: Gpu,
    /// egui-wgpu's renderer and the window's format, where the paint callback registers its
    /// resources; `None` draws the canvas without showing it (tests read it back).
    pub present: Option<Present>,
}

/// Where the canvas is shown: egui-wgpu's renderer and the format of the window's surface.
#[derive(Clone)]
pub struct Present {
    pub renderer: Arc<RwLock<egui_wgpu::Renderer>>,
    pub format: wgpu::TextureFormat,
}

impl GpuHost {
    /// The device and renderer of eframe's wgpu window.
    pub fn of_window(state: &egui_wgpu::RenderState) -> GpuHost {
        GpuHost {
            gpu: Gpu::from_host(state.device.clone(), state.queue.clone(), &state.adapter.get_info()),
            present: Some(Present { renderer: Arc::clone(&state.renderer), format: state.target_format }),
        }
    }

    /// The same with the device's health watched ([`Gpu::watched`]), for a program that opens the window again when it is lost.
    pub fn watched(state: &egui_wgpu::RenderState, wake: impl Fn() + Send + Sync + 'static) -> GpuHost {
        let host = GpuHost::of_window(state);
        GpuHost { gpu: host.gpu.watched(wake), ..host }
    }
}

/// How the canvas draws, and why on the CPU (rule 15: said in the status line and the canvas's
/// accessible name).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Route {
    /// The GPU canvas, on the device named.
    Gpu {
        device: String,
        software: bool,
    },
    Cpu(CpuWhy),
}

/// Why the canvas draws on the CPU.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CpuWhy {
    /// No graphics device: the window draws with OpenGL, or wgpu found no adapter.
    NoAdapter,
    /// The canvas is wider or taller, in pixels, than the device's textures.
    TooLarge { width: u32, height: u32, max: u32 },
    /// The window is: it is then drawn smaller than it is and enlarged (`egui_wgpu::winit::surface_fit`), and a picture laid pixel
    /// for pixel would lie beside its place.
    WindowTooLarge { width: u32, height: u32, max: u32 },
    /// The memory left for the GPU's textures cannot hold the target and one tile.
    Memory,
    /// The device failed (said once; the canvas does not try it again).
    Failed(String),
}

impl Route {
    pub fn is_gpu(&self) -> bool {
        matches!(self, Route::Gpu { .. })
    }

    /// What is said of it, in the status line and in Help's About: what draws, and what that means for who paints. `brush`: a brush is in hand.
    pub fn sentence(&self, brush: bool) -> String {
        let without = |why: String| trf("{why}: what you paint shows a moment later.", &[("why", &why)]);
        match self {
            Route::Gpu { device, software } => {
                let device = if device.is_empty() { &tr("the browser's").to_owned() } else { device };
                let on = if *software { trf("{device}, in software", &[("device", device)]) } else { device.clone() };
                if brush {
                    trf("Drawn with the graphics device ({on}): what you paint shows at once.", &[("on", &on)])
                } else {
                    trf("Drawn with the graphics device ({on}).", &[("on", &on)])
                }
            }
            Route::Cpu(CpuWhy::NoAdapter) => without(tr("Drawn without a graphics device").to_owned()),
            Route::Cpu(CpuWhy::TooLarge { width, height, max }) => without(trf(
                "Drawn without the graphics device, as the map's view is {width} × {height} pixels and it draws {max} a side at most",
                &[("width", &width.to_string()), ("height", &height.to_string()), ("max", &max.to_string())],
            )),
            Route::Cpu(CpuWhy::WindowTooLarge { width, height, max }) => without(trf(
                "Drawn without the graphics device, as the window is {width} × {height} pixels and it draws {max} a side at most",
                &[("width", &width.to_string()), ("height", &height.to_string()), ("max", &max.to_string())],
            )),
            Route::Cpu(CpuWhy::Memory) => without(tr("Drawn without the graphics device, as too little memory is left for it").to_owned()),
            Route::Cpu(CpuWhy::Failed(e)) => without(trf("Drawn without the graphics device, as it failed ({error})", &[("error", e)])),
        }
    }
}

/// What a view of `width × height` pixels needs on a device whose textures are at most
/// `max_side` a side with at most `max_layers` array layers, when the GPU's textures may hold
/// `allowance` bytes: the atlas's slots, at most [`MAX_SLOTS`], or why it takes the CPU path. The
/// target (four bytes a pixel) and the compositor's paper mask (one) come first.
pub fn slots_for(max_side: u32, max_layers: u32, width: u32, height: u32, allowance: u64) -> Result<u32, CpuWhy> {
    let max = max_side.min(MAX_RASTER_SIDE);
    if width > max || height > max {
        return Err(CpuWhy::TooLarge { width, height, max });
    }
    let view = u64::from(width).saturating_mul(u64::from(height)).saturating_mul(5);
    let room = allowance.saturating_sub(view) / TileAtlas::bytes_of(1);
    let slots = u32::try_from(room).unwrap_or(u32::MAX).min(MAX_SLOTS).min(max_layers);
    if slots == 0 { Err(CpuWhy::Memory) } else { Ok(slots) }
}

/// The GPU path's pixel grid: `q` quanta per physical pixel, and the zoomed pixel (in units of `q`
/// quanta from the map's origin) at the target's top-left corner.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct PixelGrid {
    pub q: u32,
    pub offset: [i64; 2],
}

/// What the target holds: a picture of `grid`, with every tile it shows (`complete`) or not.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Picture {
    pub grid: PixelGrid,
    pub complete: bool,
}

/// The warp that shows a picture of `from` at the view of `to` (see [`super::present::CanvasCallback`]):
/// canvas pixel centre `rel` lies at quanta `(rel + to.offset) · to.q`, which is target coordinate
/// `(rel + to.offset) · s − from.offset` with `s = to.q / from.q`, whose texel centre is half a texel
/// before it. `None` when the grids are the same (texel for texel).
pub(super) fn warp(from: PixelGrid, to: PixelGrid) -> Option<[f32; 3]> {
    if from == to {
        return None;
    }
    let s = f64::from(to.q) / f64::from(from.q);
    let shift = |a: usize| to.offset[a] as f64 * s - from.offset[a] as f64 - 0.5;
    Some([s as f32, shift(0) as f32, shift(1) as f32])
}

/// The GPU canvas's resources on the host's device (see the [module](self) docs).
pub(super) struct GpuCanvas {
    gpu: Gpu,
    present: Option<Present>,
    compositor: Compositor,
    atlas: Option<TileAtlas>,
    target: Option<CanvasTarget>,
    /// The placements the target shows; `None` when it must be composited again.
    shown: Option<Vec<Placed>>,
    /// What the target holds.
    picture: Option<Picture>,
    /// The land layer's opacity the target shows (with `shown`).
    shown_opacity: f32,
    /// A cap on the atlas's slots (tests).
    slot_cap: Option<u32>,
    /// The strokes drawn wet ([`super::wet`]).
    pub wet: WetStrokes,
    /// Why the last frame was simplified (§5.3's combined run: the wet strokes not drawn), if it was.
    simplified: Option<String>,
    /// For tests: each tile's pixels as uploaded and the last frame composited ([`GpuCanvas::check`]).
    record: Option<Record>,
}

/// What the test hook keeps (see [`GpuCanvas::check`]).
#[derive(Default)]
struct Record {
    tiles: BTreeMap<TileKey, Pixels>,
    /// Whether each frame composited is checked (a read-back and a reference: slow).
    checking: bool,
    /// Every frame checked since the last [`GpuCanvas::checks`] (egui may run a frame in passes).
    checks: Vec<Result<FrameCheck, String>>,
}

/// The last frame the GPU canvas composited, checked (a test hook, E1.7): the target read back,
/// `gpu::reference` of the frame it built from the same tiles and overlays, and the frame.
pub struct FrameCheck {
    pub got: Pixels,
    pub reference: Pixels,
    pub frame: Frame,
    /// The target's pixel grid: quanta per pixel, and the zoomed pixel of its top-left corner.
    pub q: u32,
    pub origin: [i64; 2],
    /// Per pixel, whether a wet stroke's outline crosses it (some overlay's reference coverage
    /// strictly between 0 and 1): there the GPU's `f32` depth may differ from the reference's.
    /// With one pixel more on every side ([`FrameCheck::crossed`]).
    edges: Vec<bool>,
}

impl FrameCheck {
    /// Whether a wet stroke's outline crosses the pixel at (`x`, `y`) of the frame, or of the ring of pixels just outside it.
    pub fn crossed(&self, x: i64, y: i64) -> bool {
        let wide = i64::from(self.got.width()) + 2;
        let at = |v: i64| usize::try_from(v + 1).ok();
        let (Some(x), Some(y), Ok(wide)) = (at(x).filter(|_| x + 1 < wide), at(y), usize::try_from(wide)) else { return false };
        self.edges.get(y * wide + x).copied().unwrap_or(false)
    }
}

impl GpuCanvas {
    /// The canvas on `host`'s device, its paint callback's resources registered with the host's
    /// renderer.
    pub fn new(host: &GpuHost) -> Result<GpuCanvas, String> {
        let compositor = Compositor::new(&host.gpu, FORMAT).map_err(|e| e.to_string())?;
        if let Some(p) = &host.present {
            p.renderer.write().callback_resources.insert(Presenter::new(host.gpu.device(), p.format));
        }
        Ok(GpuCanvas {
            gpu: host.gpu.clone(),
            present: host.present.clone(),
            compositor,
            atlas: None,
            target: None,
            shown: None,
            picture: None,
            shown_opacity: 1.0,
            slot_cap: None,
            wet: WetStrokes::default(),
            simplified: None,
            record: None,
        })
    }

    /// The route on this device.
    pub fn route(&self) -> Route {
        let caps = self.gpu.caps();
        Route::Gpu { device: caps.device_name().to_owned(), software: caps.is_software() }
    }

    /// Readies the target and the atlas for a view of `width × height` pixels with `allowance`
    /// bytes for the GPU's textures; `grow`: tiles on screen did not fit last frame. Whether the
    /// atlas was made anew (every tile it held is gone), or why the view takes the CPU path (the
    /// target and the atlas are let go then).
    pub fn prepare(&mut self, width: u32, height: u32, allowance: u64, grow: bool) -> Result<bool, CpuWhy> {
        let caps = self.gpu.caps();
        let max_layers = caps.max_array_layers().min(self.slot_cap.unwrap_or(u32::MAX));
        let slots = match slots_for(caps.max_texture_side(), max_layers, width, height, allowance) {
            Ok(s) => s,
            Err(why) => {
                self.release();
                return Err(why);
            }
        };
        // A new or larger atlas is sized beside every live surface (D135): the wet strokes'
        // overlays and the target run's surface while strokes are wet, as well as the target and
        // the mask. An atlas already held is not shrunk for them: the frame is simplified instead.
        let wet = self.live_wet_bytes(width, height);
        let beside = slots_for(caps.max_texture_side(), max_layers, width, height, allowance.saturating_sub(wet)).unwrap_or(0);
        let resize = self.target.as_ref().is_none_or(|t| (t.texture().width(), t.texture().height()) != (width, height));
        let held = self.atlas.as_ref().map(TileAtlas::slots);
        let (remake, slots) = match held {
            None => (true, if beside > 0 { beside } else { slots }),
            Some(h) if h > slots => (true, slots),
            Some(h) => (grow && h < beside, beside),
        };
        if (resize || remake) && (self.target.is_some() || self.atlas.is_some()) {
            // What is let go now (the target, the atlas, and at the next composite the paper mask
            // of the old size) may still be read by frames the GPU has not finished. The compositor
            // charges such a mask as retired until wgpu runs its work-done callback, which some
            // adapters do only when the device is polled again: the slots, sized beside the target
            // and mask alone, would share the budget with it (D135). Waiting for those frames
            // first frees the old textures at once, so the new ones hold the budget alone.
            // A browser runs the callbacks between frames: until then the old ones are charged.
            #[cfg(not(target_arch = "wasm32"))]
            self.compositor.settle(&self.gpu).map_err(|e| CpuWhy::Failed(e.to_string()))?;
        }
        if resize {
            let target = self.make_target(width, height).map_err(CpuWhy::Failed)?;
            if let Some(p) = &self.present
                && let Some(presenter) = p.renderer.write().callback_resources.get_mut::<Presenter>()
            {
                presenter.show(self.gpu.device(), &target);
            }
            self.target = Some(target);
            self.shown = None;
            self.picture = None;
        }
        if remake {
            // The old atlas goes first, so the two are never held at once.
            self.atlas = None;
            if let Some(r) = &mut self.record {
                r.tiles.clear();
            }
            self.atlas = Some(TileAtlas::new(&self.gpu, slots).map_err(|e| CpuWhy::Failed(e.to_string()))?);
            self.shown = None;
        }
        Ok(remake)
    }

    /// What the wet strokes hold beside the target, atlas and mask while any is wet, in bytes: their
    /// overlays, and the target run's surface for a `width × height` view.
    fn live_wet_bytes(&self, width: u32, height: u32) -> u64 {
        if self.wet.is_empty() {
            return 0;
        }
        self.wet.bytes().saturating_add(u64::from(width) * u64::from(height) * 4)
    }

    /// Caps the atlas's slots below what the memory allows (tests: a small atlas without a small
    /// budget); from its next remake.
    pub fn cap_slots(&mut self, cap: Option<u32>) {
        self.slot_cap = cap;
    }

    fn make_target(&self, width: u32, height: u32) -> Result<CanvasTarget, String> {
        let texture = self.gpu.device().create_texture(&wgpu::TextureDescriptor {
            label: Some("fantasymapcraft canvas"),
            size: wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: FORMAT,
            // Drawn by the compositor, read by the paint callback, read back by tests.
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        CanvasTarget::new(texture).map_err(|e| e.to_string())
    }

    /// Lets the target and the atlas go (the canvas draws on the CPU): the paint callback lets go of
    /// the target too, so its texture is freed, not only left uncounted (D135).
    pub fn release(&mut self) {
        if let Some(p) = &self.present
            && let Some(presenter) = p.renderer.write().callback_resources.get_mut::<Presenter>()
        {
            presenter.hide();
        }
        self.atlas = None;
        self.target = None;
        self.shown = None;
        self.picture = None;
        self.wet.clear();
        self.simplified = None;
    }

    /// The atlas's slots (0 before it is made).
    pub fn slots(&self) -> usize {
        self.atlas.as_ref().map_or(0, |a| a.slots() as usize)
    }

    /// Uploads `pixels` as tile `key`, replacing it in its slot.
    pub fn upload(&mut self, key: TileKey, pixels: &Pixels) -> Result<(), String> {
        let atlas = self.atlas.as_mut().ok_or_else(|| tr("The graphics canvas has no tile atlas.").to_owned())?;
        atlas.upload(&self.gpu, key, pixels).map_err(|e| e.to_string())?;
        self.shown = None;
        if let Some(r) = &mut self.record {
            r.tiles.insert(key, pixels.clone());
        }
        Ok(())
    }

    /// Frees tile `key`'s slot.
    pub fn remove(&mut self, key: TileKey) {
        if let Some(a) = self.atlas.as_mut()
            && a.remove(key)
        {
            self.shown = None;
        }
        if let Some(r) = &mut self.record {
            r.tiles.remove(&key);
        }
    }

    /// The wet overlays follow the view as drawn: `px` the target's size, `grid` its pixel grid.
    pub fn set_wet_view(&mut self, px: [u32; 2], grid: PixelGrid) {
        let q = f64::from(grid.q);
        if let Ok(view) = WetView::new([grid.offset[0] as f64 * q, grid.offset[1] as f64 * q], q) {
            self.wet.set_view(&self.gpu, px, view);
        }
    }

    /// The wet strokes and the device, for the editor to feed.
    pub fn wet_parts(&mut self) -> (&mut WetStrokes, &Gpu) {
        (&mut self.wet, &self.gpu)
    }

    /// Why the last frame was simplified (the wet strokes not drawn), if it was.
    pub fn simplified(&self) -> Option<&str> {
        self.simplified.as_deref()
    }

    /// Keeps (or stops keeping) what [`GpuCanvas::check`] needs: a copy of every tile uploaded
    /// from now on, and the last frame. For tests.
    pub fn set_recording(&mut self, on: bool) {
        self.record = on.then(Record::default);
        self.shown = None;
    }

    /// While recording, whether each frame composited from now on is checked.
    pub fn set_checking(&mut self, on: bool) {
        if let Some(r) = &mut self.record {
            r.checking = on;
        }
    }

    /// Every frame checked since the last call, in order; empty when not recording.
    pub fn checks(&mut self) -> Vec<Result<FrameCheck, String>> {
        self.record.as_mut().map(|r| std::mem::take(&mut r.checks)).unwrap_or_default()
    }

    /// The last frame checked (see [`FrameCheck`]), the others since dropped; `None` when not
    /// recording or nothing was composited since.
    pub fn check(&mut self) -> Option<Result<FrameCheck, String>> {
        self.checks().pop()
    }

    /// Checks `frame`, just composited, while recording: the target read back (waits for the
    /// device), and the reference of the frame from the tiles' copies and the overlays it read.
    fn checked(&self, frame: Frame, grid: PixelGrid) -> Option<Result<FrameCheck, String>> {
        let record = self.record.as_ref().filter(|r| r.checking)?;
        let target = self.target.as_ref()?;
        let run = || -> Result<FrameCheck, String> {
            let got = pixels_of(&self.gpu, target)?;
            let overlays = self.wet.contributions([0; 4])?.overlays;
            let mut edges = vec![false; (got.width() as usize + 2) * (got.height() as usize + 2)];
            for o in &overlays {
                let c = o.reference_past(1).map_err(|e| e.to_string())?;
                edges.iter_mut().zip(c).for_each(|(e, v)| *e |= v != 0 && v != 255);
            }
            let reference = fantasymapcraft_gpu::reference(&frame, &record.tiles, &overlays).map_err(|e| e.to_string())?;
            Ok(FrameCheck { got, reference, frame, q: grid.q, origin: grid.offset, edges })
        };
        Some(run())
    }

    /// Composites the tiles on screen (`cells`, at target pixels of `grid`) and the wet strokes
    /// into the target, submitted at once, before egui's pass reads it. `complete`: every tile on
    /// screen is placed (or could not be). `asks`: the land fill, the land layer's opacity, and a
    /// reason to simplify; `allowance` what the GPU's textures may hold.
    ///
    /// A tile split at the land layer is placed in three runs: below (with the whole tiles), the
    /// land part (masked by the sheet when the layers are clipped to it, at the land layer's
    /// opacity: both applied once, C9), above. With no wet stroke these are static runs, and
    /// nothing is done when the target shows them already. With wet strokes, the land run is a
    /// target run ([`super::wet`]): its own tiles beneath the strokes' contributions, each cell
    /// taking the contributions its tile's view does not hold. When that frame cannot be drawn (a
    /// stroke without an overlay, a tile a stroke lies over that could not be split, the surfaces
    /// past what the ledger leaves them, the overlays refused), the frame is §5.3's combined run:
    /// the same three runs, combined, the strokes showing as their tiles are drawn, "simplified"
    /// and why kept for the status line; never blank.
    pub fn composite(&mut self, cells: &[CellShown], grid: PixelGrid, complete: bool, asks: &FrameAsks, allowance: u64) -> Result<(), String> {
        let picture = Picture { grid, complete };
        let (Some(atlas), Some(target)) = (&self.atlas, &self.target) else { return Ok(()) };
        let (width, height) = (target.texture().width(), target.texture().height());
        let key = |part: u32, c: &CellShown| atlas_key(grid.q, part, c.col, c.row, c.bank).map(|key| Placed { key, x: c.x, y: c.y });
        let all: Vec<Placed> = cells.iter().flat_map(|c| parts_of(c.split).into_iter().filter(|p| *p != SHEET).filter_map(move |p| key(p, c))).collect();
        // The three runs' tiles, and the sheet's mask: each cell's lowest part.
        let (mut below, mut own, mut above, mut mask) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
        let (mut clipped, mut mixed) = (false, false);
        for c in cells {
            match c.split {
                Some(s) if !s.mixed => {
                    clipped |= s.clipped;
                    for (part, on, run) in [(BELOW, s.below, &mut below), (LAND, s.land, &mut own), (ABOVE, s.above, &mut above)] {
                        if on {
                            run.extend(key(part, c));
                        }
                    }
                    if s.sheet {
                        mask.extend(key(SHEET, c));
                    }
                }
                split => {
                    mixed |= split.is_some();
                    below.extend(key(WHOLE, c));
                    mask.extend(key(WHOLE, c));
                }
            }
        }
        let opacity = asks.opacity;
        // The live coast: its sets faded, beneath the layer's own tiles in the land's target run
        // while a stroke is wet (so the stroke erases or covers them: nothing floats under the
        // pen), a consequence run between what lies below the layer and the layer otherwise; in a
        // simplified frame, its newest set whole, as a static run there.
        let sets = |masked: bool| -> Result<Option<ConsequenceRun>, String> {
            let Some(l) = &asks.live else { return Ok(None) };
            ConsequenceRun::mixed(l.origin, l.sets.clone(), masked).map(Some).map_err(|e| e.to_string())
        };
        let consequence = |masked: bool| -> Result<Option<Run>, String> { Ok(sets(masked)?.map(Run::Consequence)) };
        let newest = |kind: RunKind| -> Result<Option<Run>, String> {
            let Some(l) = &asks.live else { return Ok(None) };
            let placed = l
                .newest
                .iter()
                .filter_map(|t| {
                    let at = |o: i32, c: i32| i32::try_from(i64::from(o) + i64::from(c) * SIDE).ok();
                    Some(Placed { key: t.key, x: at(l.origin[0], t.col)?, y: at(l.origin[1], t.row)? })
                })
                .collect();
            StaticRun::new(kind, placed, clipped).map(|r| Some(Run::Static(r))).map_err(|e| e.to_string())
        };
        let paper = || if clipped { PaperMask::new(mask.clone(), 0.0).map(Some).map_err(|e| e.to_string()) } else { Ok(None) };
        let statics = |kind: RunKind| -> Result<Vec<Run>, String> {
            let e = |e: fantasymapcraft_gpu::GpuError| e.to_string();
            if own.is_empty() && above.is_empty() && asks.live.is_none() {
                return Ok(vec![Run::Static(StaticRun::new(kind, all.clone(), false).map_err(e)?)]);
            }
            let mut runs = vec![Run::Static(StaticRun::new(kind, below.clone(), false).map_err(e)?)];
            runs.extend(newest(kind)?);
            runs.push(Run::Static(StaticRun::new(kind, own.clone(), clipped).and_then(|r| r.with_opacity(opacity)).map_err(e)?));
            runs.push(Run::Static(StaticRun::new(kind, above.clone(), false).map_err(e)?));
            Ok(runs)
        };
        if self.wet.is_empty() && asks.live.is_some() {
            // The live coast with no stroke wet (its sets still fading, its cells being drawn
            // whole again): composited every frame.
            let mut runs = vec![Run::Static(StaticRun::new(RunKind::Static, below.clone(), false).map_err(|e| e.to_string())?)];
            runs.extend(consequence(clipped)?);
            runs.push(Run::Static(StaticRun::new(RunKind::Static, own.clone(), clipped).and_then(|r| r.with_opacity(opacity)).map_err(|e| e.to_string())?));
            runs.push(Run::Static(StaticRun::new(RunKind::Static, above.clone(), false).map_err(|e| e.to_string())?));
            let frame = Frame::new(width, height, Some([0, 0, 0, 0]), paper()?, runs).map_err(|e| e.to_string())?;
            let others = self.bytes().saturating_sub(self.compositor.surface_bytes());
            self.compositor.set_surface_budget(allowance.saturating_sub(others));
            let drawn = match &asks.simplify {
                Some(why) => Err(Some(why.clone())),
                None => self.compositor.draw(&self.gpu, atlas, &[], &frame, target).map_err(|e| match e {
                    fantasymapcraft_gpu::GpuError::OverBudget { .. } => Some(tr("too little memory is left for the coast's ripples under the pen").to_owned()),
                    other => Some(other.to_string()),
                }),
            };
            let frame = match drawn {
                Ok(()) => {
                    self.simplified = None;
                    frame
                }
                Err(why) => {
                    self.simplified = why;
                    let frame = Frame::new(width, height, Some([0, 0, 0, 0]), paper()?, statics(RunKind::Combined)?).map_err(|e| e.to_string())?;
                    self.compositor.draw(&self.gpu, atlas, &[], &frame, target).map_err(|e| e.to_string())?;
                    frame
                }
            };
            self.shown_opacity = opacity;
            self.done(Vec::new(), picture, frame);
            return Ok(());
        }
        if self.wet.is_empty() {
            let shown = all.clone();
            if self.shown.as_ref() == Some(&shown) && self.picture == Some(picture) && self.shown_opacity == opacity {
                return Ok(());
            }
            let frame = Frame::new(width, height, Some([0, 0, 0, 0]), paper()?, statics(RunKind::Static)?).map_err(|e| e.to_string())?;
            self.compositor.draw(&self.gpu, atlas, &[], &frame, target).map_err(|e| e.to_string())?;
            self.simplified = None;
            self.shown_opacity = opacity;
            self.done(shown, picture, frame);
            return Ok(());
        }
        let wet = self.wet.contributions(asks.colour)?;
        let simplify = if let Some(why) = &asks.simplify {
            Some(why.clone())
        } else if mixed {
            Some(tr("the land layer painted is grouped with another here").to_owned())
        } else if !wet.whole {
            Some(self.wet.failure().filter(|w| !w.is_empty()).map_or_else(|| tr("a wet stroke could not be drawn").to_owned(), str::to_owned))
        } else {
            None
        };
        let drawn = match simplify {
            Some(why) => {
                self.simplified = Some(why);
                None
            }
            None => {
                let table = cell_table(cells, grid, |v| self.wet.first_for(v));
                let target_run = ObjectId::from_raw(LAND_RUN).ok_or_else(|| "no run id".to_owned())?;
                let beneath = sets(clipped)?;
                let run = TargetRun::pending(RunKind::Target(target_run), clipped, wet.wet)
                    .and_then(|r| r.with_own(own.clone()).with_cells(table))
                    .and_then(|r| r.with_opacity(opacity))
                    .and_then(|r| match beneath {
                        Some(b) => r.with_beneath(b),
                        None => Ok(r),
                    })
                    .map_err(|e| e.to_string())?;
                let mut runs = vec![Run::Static(StaticRun::new(RunKind::Static, below.clone(), false).map_err(|e| e.to_string())?)];
                runs.push(Run::Target(run));
                runs.push(Run::Static(StaticRun::new(RunKind::Static, above.clone(), false).map_err(|e| e.to_string())?));
                let frame = Frame::new(width, height, Some([0, 0, 0, 0]), paper()?, runs).map_err(|e| e.to_string())?;
                // The surfaces take what the ledger leaves beside the atlas, target, mask and overlays.
                let others = self.bytes().saturating_sub(self.compositor.surface_bytes());
                self.compositor.set_surface_budget(allowance.saturating_sub(others));
                match self.compositor.draw(&self.gpu, atlas, &wet.overlays, &frame, target) {
                    Ok(()) => Some(frame),
                    Err(fantasymapcraft_gpu::GpuError::OverBudget { .. }) => {
                        self.simplified = Some(tr("too little memory is left for the wet strokes").to_owned());
                        None
                    }
                    Err(e) => {
                        self.simplified = Some(e.to_string());
                        None
                    }
                }
            }
        };
        match drawn {
            Some(frame) => {
                self.simplified = None;
                self.done(Vec::new(), picture, frame);
            }
            None => {
                let frame = Frame::new(width, height, Some([0, 0, 0, 0]), paper()?, statics(RunKind::Combined)?).map_err(|e| e.to_string())?;
                self.compositor.draw(&self.gpu, atlas, &[], &frame, target).map_err(|e| e.to_string())?;
                self.done(Vec::new(), picture, frame);
            }
        }
        Ok(())
    }

    /// The target now shows `frame`: `placed` (a static frame's, to skip it next time; empty for a
    /// wet or combined frame, composited again every frame) and `picture`.
    fn done(&mut self, placed: Vec<Placed>, picture: Picture, frame: Frame) {
        self.shown = (!placed.is_empty()).then_some(placed);
        self.picture = Some(picture);
        if let Some(check) = self.checked(frame, picture.grid)
            && let Some(r) = &mut self.record
        {
            r.checks.push(check);
        }
    }

    /// What the target holds, if it was composited.
    pub fn picture(&self) -> Option<Picture> {
        self.target.as_ref().and(self.picture)
    }

    /// Whether the paint callback has somewhere to show the target.
    pub fn presents(&self) -> bool {
        self.present.is_some()
    }

    /// What the GPU's textures hold, in bytes (D135): the atlas, the target, the compositor's paper
    /// mask and surfaces (retired ones until the GPU is done with them), and the wet strokes'
    /// overlays.
    pub fn bytes(&self) -> u64 {
        let atlas = self.atlas.as_ref().map_or(0, TileAtlas::bytes);
        let target = self.target.as_ref().map_or(0, CanvasTarget::bytes);
        [atlas, target, self.compositor.mask_bytes(), self.compositor.surface_bytes(), self.wet.bytes()].into_iter().fold(0, u64::saturating_add)
    }

    /// The target's pixels, after everything submitted (waits for the device): for tests and
    /// tools.
    pub fn read_back(&self) -> Option<Result<Pixels, String>> {
        let target = self.target.as_ref()?;
        Some(pixels_of(&self.gpu, target))
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn pixels_of(gpu: &Gpu, target: &CanvasTarget) -> Result<Pixels, String> {
    fantasymapcraft_gpu::read_back(gpu, target.texture()).map_err(|e| e.to_string())
}

#[cfg(target_arch = "wasm32")]
fn pixels_of(_: &Gpu, _: &CanvasTarget) -> Result<Pixels, String> {
    Err("a browser lets a page read the canvas only between frames".to_owned())
}

/// A tile's parts in the atlas: the whole tile, or the parts of a tile split at the land layer.
pub(super) const WHOLE: u32 = 0;
pub(super) const BELOW: u32 = 1;
pub(super) const LAND: u32 = 2;
pub(super) const ABOVE: u32 = 3;
/// The sheet's coverage, the land part's mask.
pub(super) const SHEET: u32 = 4;

/// The atlas's key of `part` of the tile in column `x`, row `y` of the grid of `q` quanta per
/// pixel, in `bank` (0 or 1: a tile drawn again is uploaded to the other bank, beside the one
/// shown, until it is swapped in). `q` is at most 2¹⁸, so eight parts in two banks fit the key's
/// surface below 2²².
pub(super) fn atlas_key(q: u32, part: u32, x: i64, y: i64, bank: u8) -> Option<TileKey> {
    let surface = q.checked_mul(8)?.checked_add(part)?.checked_mul(2)?.checked_add(u32::from(bank & 1))?;
    Some(TileKey { surface, col: i32::try_from(x).ok()?, row: i32::try_from(y).ok()? })
}

/// Which parts a tile split at the land layer has (see [`super::tiles::SplitDrawing`]), whether
/// its layers are clipped to the sheet, and the land layer's opacity (decision C9).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Split {
    pub below: bool,
    pub land: bool,
    pub above: bool,
    pub sheet: bool,
    pub clipped: bool,
    /// The land core layer mixes the layer painted with another here: the tile is held whole,
    /// and a frame that needs it split is simplified.
    pub mixed: bool,
    /// Drawn without the land's coast groups, which the live coast's run draws here
    /// ([`super::live`]).
    pub out: bool,
}

/// The parts a tile holds in the atlas, bottom first.
pub(super) fn parts_of(split: Option<Split>) -> Vec<u32> {
    match split {
        None | Some(Split { mixed: true, .. }) => vec![WHOLE],
        Some(s) => [(BELOW, s.below), (LAND, s.land), (ABOVE, s.above), (SHEET, s.sheet)].into_iter().filter(|(_, on)| *on).map(|(p, _)| p).collect(),
    }
}

/// What a frame needs besides its tiles: the land fill a wet Land stroke is drawn in
/// (premultiplied), the opacity of the land layer strokes paint into (C9, decided once a frame from
/// the map), and why the frame must be simplified anyway, if it must (a tile a stroke lies over
/// could not be split).
pub(super) struct FrameAsks {
    pub colour: [u8; 4],
    pub opacity: f32,
    pub simplify: Option<String>,
    /// The live coast's sets over the cells drawn out ([`super::live`]), if any.
    pub live: Option<super::live::LiveRun>,
}

/// The cell table of a frame of `grid` showing `cells` (tiles of the grid's columns and rows),
/// each cell given the first contribution `first` says its tile's view takes. Its origin comes from
/// the grid, so it is right whichever cells are on screen (a tile missing or not drawn included).
pub(super) fn cell_table(cells: &[CellShown], grid: PixelGrid, first: impl Fn(ViewId) -> u32) -> Cells {
    let (c0, r0) = (cells.iter().map(|c| c.col).min().unwrap_or(0), cells.iter().map(|c| c.row).min().unwrap_or(0));
    let origin = [c0 * SIDE - grid.offset[0], r0 * SIDE - grid.offset[1]].map(|v| i32::try_from(v).unwrap_or(0));
    let mut table = Cells::new(origin);
    for c in cells {
        if let (Ok(col), Ok(row)) = (i32::try_from(c.col - c0), i32::try_from(c.row - r0)) {
            table.set(col, row, first(c.view));
        }
    }
    table
}

/// A tile on screen, for the frame: its column and row in the grid, its pixel in the target, the
/// view it was drawn from, and its parts.
#[derive(Clone, Copy, Debug)]
pub(super) struct CellShown {
    pub col: i64,
    pub row: i64,
    pub x: i32,
    pub y: i32,
    pub view: ViewId,
    pub split: Option<Split>,
    /// The atlas bank its parts are in ([`atlas_key`]).
    pub bank: u8,
}

/// The target run's id in a frame (the land layer; the contributions name their overlays).
const LAND_RUN: u64 = 1 << 62;

/// The side of a tile, in zoomed pixels: the atlas's slot.
pub(super) const SIDE: i64 = TILE as i64;

#[cfg(test)]
mod tests {
    use super::*;

    /// Review round 1, finding 5: the cell table's grid comes from the view, so it is right when
    /// the top-left tile on screen is missing (failed, or not taken by a full atlas): each tile's
    /// pixels are its own cell, with its own first contribution.
    #[test]
    fn the_cell_table_follows_the_view_when_the_top_left_tile_is_missing() {
        let grid = PixelGrid { q: 64, offset: [-100, 37] };
        let cell = |col: i64, row: i64, view: u64| CellShown {
            col,
            row,
            x: (col * SIDE - grid.offset[0]) as i32,
            y: (row * SIDE - grid.offset[1]) as i32,
            view: ViewId(view),
            split: None,
            bank: 0,
        };
        // Tiles (0, 0) to (1, 1) on screen, (0, 0) missing.
        let cells = [cell(1, 0, 2), cell(0, 1, 3), cell(1, 1, 4)];
        let table = cell_table(&cells, grid, |v| v.0 as u32);
        for c in &cells {
            // A pixel inside the tile, near each of its corners.
            for (dx, dy) in [(1, 1), (SIDE - 2, 1), (1, SIDE - 2), (SIDE - 2, SIDE - 2)] {
                let (col, row) = table.cell_of(i64::from(c.x) + dx, i64::from(c.y) + dy);
                let (col, row) = (i32::try_from(col).unwrap(), i32::try_from(row).unwrap());
                assert_eq!(table.first(col, row), c.view.0 as u32, "tile ({}, {}) at ({dx}, {dy}) is its own cell", c.col, c.row);
            }
        }
    }

    #[test]
    fn a_view_past_the_texture_side_or_the_memory_left_takes_the_cpu_path() {
        let gib = 1_u64 << 30;
        // Room for everything: the most slots, or as many as the device has layers.
        assert_eq!(slots_for(8192, 2048, 1920, 1080, 2 * gib), Ok(MAX_SLOTS));
        assert_eq!(slots_for(8192, 16, 1920, 1080, 2 * gib), Ok(16));
        // Past the texture side, either way.
        assert_eq!(slots_for(2048, 2048, 2049, 600, 2 * gib), Err(CpuWhy::TooLarge { width: 2049, height: 600, max: 2048 }));
        assert!(matches!(slots_for(2048, 2048, 600, 4000, 2 * gib), Err(CpuWhy::TooLarge { .. })));
        // The target and mask come first; the slots are what is left, whole.
        let view = 1000 * 500 * 5;
        let slot = TileAtlas::bytes_of(1);
        assert_eq!(slots_for(8192, 2048, 1000, 500, view + 3 * slot + slot / 2), Ok(3));
        assert_eq!(slots_for(8192, 2048, 1000, 500, view + slot - 1), Err(CpuWhy::Memory));
        assert_eq!(slots_for(8192, 2048, 1000, 500, 0), Err(CpuWhy::Memory));
    }
}
