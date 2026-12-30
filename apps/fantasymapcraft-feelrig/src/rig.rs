//! The rig: both sides behind one frame loop (CONCEPT §2.8's per-frame steps, without the engine).
//!
//! Per frame the window (or `replay`) hands [`Rig::feed`] the samples it drained, as late as it
//! can; the rig runs them through the open stroke's Hand and chain and draws the live stroke (the
//! vector side's wet overlay, or the raster side's dabs); [`Rig::poll`] takes what the drying thread
//! finished; [`Rig::composite`] draws the active side into the offscreen target the window shows
//! (the vector side as architecture §5.3's ordered runs, `crate::vector`).
//! Every stroke is recorded in [`Rig::recording`] with the knobs, view, side, recipe, samples and
//! frame boundaries it was drawn with; the recording also says which land wet edge is A and B.

use std::time::Instant;

use fantasymapcraft_base::{ObjectId, Sample};
use fantasymapcraft_brush_model::{Knot, Recipe, StrokeInput};
use fantasymapcraft_derive::Pixels;
use fantasymapcraft_gpu::{CanvasTarget, Gpu, TILE, read_back};
use fantasymapcraft_stroke::{Device, Lag};

use crate::knobs::Knobs;
use crate::land::{LandWet, TailLag, is_land};
use crate::raster::RasterSide;
use crate::record::{RecordedStroke, Recording, StrokeEnd};
use crate::stroke::StrokeCore;
use crate::vector::VectorSide;
use crate::view::{MapRect, View, ZOOM_ONE};
use crate::{Colours, RECIPES, Side, development_recipes, development_water, knots_hash, say};

/// The format of the offscreen target the window shows.
pub const TARGET_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;

/// What the rig is made with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RigConfig {
    pub map: MapRect,
    pub view: View,
}

/// When the window draws its next frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Repaint {
    /// At once.
    Now,
    /// After this many milliseconds.
    After(f64),
    /// Only when input comes.
    OnInput,
}

/// The window's next frame, at `now_ms` for a frame begun at `frame_start_ms`: while a stroke is
/// drawn (`drawing`) or the canvas animates (a water line fading), as soon as `frame_cap_hz`
/// allows; while the drier owes answers, every 4 ms to take them; otherwise on input.
pub fn repaint(rig: &Rig, drawing: bool, frame_cap_hz: Option<f64>, frame_start_ms: f64, now_ms: f64) -> Repaint {
    if drawing || rig.stroke_open() || rig.animating() {
        match frame_cap_hz {
            Some(hz) if hz > 0.0 => {
                let wait = frame_start_ms + 1000.0 / hz - now_ms;
                if wait > 0.0 { Repaint::After(wait) } else { Repaint::Now }
            }
            _ => Repaint::Now,
        }
    } else if rig.busy() {
        Repaint::After(4.0)
    } else {
        Repaint::OnInput
    }
}

/// What a stroke is drawn with, fixed at its press.
#[derive(Clone, Debug, PartialEq)]
pub struct StrokeConfig {
    pub side: Side,
    /// An index into [`RECIPES`].
    pub recipe: usize,
    pub knobs: Knobs,
}

/// What one frame of the live stroke did.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FrameReport {
    /// The stroke's number (1 is the first), when one is open.
    pub stroke: Option<u64>,
    /// The side the stroke draws on (its press's, which may not be the side shown).
    pub side: Option<Side>,
    pub samples: usize,
    pub hand_ms: f64,
    pub chain_ms: f64,
    /// The overlay update (vector) or the dabs (raster).
    pub draw_ms: f64,
    pub stable_segments: usize,
    pub tail_segments: usize,
    pub lag: Option<Lag>,
    /// A land stroke's wet variant, and how far its rough edge was behind the frame.
    pub land_wet: Option<LandWet>,
    pub tail_lag: Option<TailLag>,
}

/// A stroke the rig finished.
#[derive(Clone, Debug, PartialEq)]
pub struct Finished {
    pub stroke: u64,
    pub side: Side,
    pub knots: Vec<Knot>,
}

impl Finished {
    pub fn knots_hash(&self) -> String {
        knots_hash(&self.knots)
    }
}

/// The open stroke.
struct Open {
    number: u64,
    device: Device,
    side: Side,
    recipe: Recipe,
    view: View,
    knobs: Knobs,
    core: Option<StrokeCore>,
    samples: Vec<Sample>,
    frames: Vec<u32>,
}

/// The rig (see the [module](self) docs).
pub struct Rig {
    gpu: Gpu,
    map: MapRect,
    view: View,
    recipes: Vec<Recipe>,
    knobs: Knobs,
    side: Side,
    recipe: usize,
    colours: Colours,
    vector: VectorSide,
    raster: RasterSide,
    target: CanvasTarget,
    open: Option<Open>,
    strokes: u64,
    recording: Recording,
    retired: Vec<Recording>,
    messages: Vec<String>,
    /// How land strokes are drawn wet, and the two variants in the order the window names them
    /// A and B (drawn at random when the rig starts, so the comparison is blind).
    land_wet: LandWet,
    ab: [LandWet; 2],
    /// When the rig was made: the clock of the water line's fades.
    started: Instant,
}

impl std::fmt::Debug for Rig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Rig").field("side", &self.side).field("view", &self.view).field("strokes", &self.strokes).finish_non_exhaustive()
    }
}

/// The two land variants of the A/B (land edge v2 against the displaced edge alone, D63) in a
/// random order, from the clock (see [`Rig::land_wet_label`]).
fn blind_order() -> [LandWet; 2] {
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.subsec_nanos());
    if nanos.is_multiple_of(2) { [LandWet::Joined, LandWet::Displaced] } else { [LandWet::Displaced, LandWet::Joined] }
}

fn target(gpu: &Gpu, view: &View) -> Result<CanvasTarget, String> {
    let texture = gpu.device().create_texture(&wgpu::TextureDescriptor {
        label: Some("feelrig canvas"),
        size: wgpu::Extent3d { width: view.width, height: view.height, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: TARGET_FORMAT,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    CanvasTarget::new(texture).map_err(|e| say(&e))
}

impl Rig {
    /// A rig on `gpu` (the window's device through `Gpu::from_host`, or a headless one) with
    /// `knobs`, which must be valid.
    pub fn new(gpu: Gpu, config: RigConfig, knobs: Knobs) -> Result<Rig, String> {
        let slots = fantasymapcraft_gpu::MAX_SLOTS.min(gpu.caps().max_array_layers());
        Rig::with_atlas(gpu, config, knobs, slots)
    }

    /// [`Rig::new`] with a tile atlas of `slots` tiles (tests put it under pressure with few).
    pub fn with_atlas(gpu: Gpu, config: RigConfig, knobs: Knobs, slots: u32) -> Result<Rig, String> {
        config.map.validate()?;
        config.view.validate()?;
        let recipes = development_recipes()?;
        knobs.validate(&recipes)?;
        let colours = Colours::default();
        // The land's wet edges in a random order: the first stroke is drawn with A, whichever it is.
        let ab = blind_order();
        let mut vector = VectorSide::new(&gpu, TARGET_FORMAT, slots, development_water()?, fantasymapcraft_gpu::T_FORM_MS)?;
        vector.set_view(&gpu, &config.view, &config.map, &colours)?;
        let raster = RasterSide::new(&gpu, &config.map, TARGET_FORMAT)?;
        let target = target(&gpu, &config.view)?;
        Ok(Rig {
            recording: Recording::new(config.map, knobs.clone(), ab),
            retired: Vec::new(),
            gpu,
            map: config.map,
            view: config.view,
            recipes,
            knobs,
            side: Side::Vector,
            recipe: 0,
            colours,
            vector,
            raster,
            target,
            open: None,
            strokes: 0,
            messages: Vec::new(),
            land_wet: ab[0],
            ab,
            started: Instant::now(),
        })
    }

    /// The land's wet edges in the order the window names them A and B.
    pub fn land_ab(&self) -> [LandWet; 2] {
        self.ab
    }

    /// How land strokes are drawn wet from the next press.
    pub fn land_wet(&self) -> LandWet {
        self.land_wet
    }

    /// The name the window shows for the current land variant: "A" or "B" (see [`Rig::toggle_land_wet`]).
    pub fn land_wet_label(&self) -> &'static str {
        if self.ab[0] == self.land_wet { "A" } else { "B" }
    }

    /// Switches land strokes between the two of the A/B (land edge v2 and the GPU-displaced edge
    /// alone), from the next press; the window names them A and B only.
    pub fn toggle_land_wet(&mut self) {
        self.land_wet = if self.land_wet == self.ab[0] { self.ab[1] } else { self.ab[0] };
    }

    /// Caps a land result's factors on the GPU from the next stroke (tests of the unfactored
    /// fallback; never above `gpu::region::MAX_FACTOR_CORNERS`).
    pub fn set_land_factor_cap(&mut self, cap: usize) {
        self.vector.factor_cap = cap;
    }

    /// From the next land stroke, its overlay draws `n` times and then refuses (tests of the
    /// refusal: said once, the land tiles shown, drying going on).
    pub fn fail_land_overlay_after(&mut self, n: Option<u64>) {
        self.vector.land_fail_after = n;
    }

    /// Every open or drying land overlay's next draw is refused (tests).
    pub fn fail_land_overlays_now(&mut self) {
        self.vector.fail_land_overlays_now();
    }

    /// How long a new water line takes to fade in, in milliseconds (`gpu::T_FORM_MS` by default; 0
    /// at once, as with reduced motion).
    pub fn set_form_ms(&mut self, form_ms: f64) -> Result<(), String> {
        self.vector.set_form_ms(form_ms)
    }

    /// What the vector side's pending surfaces held on the GPU in the last frame, in bytes (the
    /// memory ledger's charge; none at rest).
    pub fn surface_bytes(&self) -> u64 {
        self.vector.surface_bytes()
    }

    /// Sets how land strokes are drawn wet (replay and tests).
    pub fn set_land_wet(&mut self, wet: LandWet) {
        self.land_wet = wet;
    }

    pub fn gpu(&self) -> &Gpu {
        &self.gpu
    }

    pub fn map(&self) -> MapRect {
        self.map
    }

    pub fn view(&self) -> View {
        self.view
    }

    pub fn side(&self) -> Side {
        self.side
    }

    pub fn colours(&self) -> Colours {
        self.colours
    }

    pub fn recipes(&self) -> &[Recipe] {
        &self.recipes
    }

    /// The recipe new strokes use, by index into [`RECIPES`].
    pub fn recipe(&self) -> usize {
        self.recipe
    }

    pub fn recipe_id(&self) -> &'static str {
        RECIPES.get(self.recipe).copied().unwrap_or(RECIPES[0])
    }

    pub fn knobs(&self) -> &Knobs {
        &self.knobs
    }

    /// Recordings closed because a stroke was drawn with other knobs, oldest first, not taken yet.
    pub fn retired_recordings(&self) -> &[Recording] {
        &self.retired
    }

    /// The recording so far.
    pub fn recording(&self) -> &Recording {
        &self.recording
    }

    /// Whether a stroke is open.
    pub fn stroke_open(&self) -> bool {
        self.open.is_some()
    }

    /// Strokes waiting to dry (vector side).
    pub fn drying(&self) -> usize {
        self.vector.drying()
    }

    /// Whether a pen-down now would have to wait: the vector side has [`crate::vector::MAX_DRYING`]
    /// strokes drying, or the land is still drying under a land stroke ([`Rig::must_wait_with`]).
    pub fn must_wait(&self) -> bool {
        self.must_wait_with(&self.stroke_config())
    }

    /// Whether a pen-down on `side` now would have to wait.
    pub fn must_wait_for(&self, side: Side) -> bool {
        self.open.is_none() && side == Side::Vector && self.vector.drying() >= crate::vector::MAX_DRYING
    }

    /// Whether a pen-down with `config` now would have to wait: [`Rig::must_wait_for`] its side,
    /// or a land stroke while the land before it is still drying (it is painted over that land).
    pub fn must_wait_with(&self, config: &StrokeConfig) -> bool {
        self.must_wait_for(config.side)
            || (self.open.is_none() && config.side == Side::Vector && self.recipes.get(config.recipe).is_some_and(is_land) && self.vector.land_drying())
    }

    /// The open stroke's filter lag.
    pub fn lag(&self) -> Option<Lag> {
        self.open.as_ref().and_then(|o| o.core.as_ref()).map(StrokeCore::lag)
    }

    /// Messages since the last call, oldest first.
    pub fn take_messages(&mut self) -> Vec<String> {
        let mut m = std::mem::take(&mut self.messages);
        m.append(&mut self.vector.messages);
        m.append(&mut self.raster.messages);
        m
    }

    /// The history depth of the active side (undoable, redoable), for the status line.
    pub fn steps(&self) -> (usize, usize) {
        match self.side {
            Side::Vector => self.vector.steps(),
            Side::Raster => self.raster.steps(),
        }
    }

    /// New knobs, from the next press. A recording holds one knob set: the first stroke drawn with
    /// other knobs than the recording's closes it ([`Rig::take_retired`]) and starts a new one.
    pub fn set_knobs(&mut self, knobs: Knobs) -> Result<(), String> {
        knobs.validate(&self.recipes)?;
        self.knobs = knobs;
        Ok(())
    }

    /// The recordings closed because a stroke was drawn with other knobs, oldest first.
    pub fn take_retired(&mut self) -> Vec<Recording> {
        std::mem::take(&mut self.retired)
    }

    /// What a press now would draw with: the side, the recipe and the knobs. A gesture that has to
    /// wait keeps these until it begins.
    pub fn stroke_config(&self) -> StrokeConfig {
        StrokeConfig { side: self.side, recipe: self.recipe, knobs: self.knobs.clone() }
    }

    /// Starts a new recording (`F5`), handing back the one so far.
    pub fn restart_recording(&mut self) -> Recording {
        std::mem::replace(&mut self.recording, Recording::new(self.map, self.knobs.clone(), self.ab))
    }

    /// Switches the side new strokes and the view go to; refused while a stroke is open.
    pub fn set_side(&mut self, side: Side) -> Result<(), String> {
        if self.open.is_some() && side != self.side {
            return Err("The side changes when the stroke is finished.".into());
        }
        self.side = side;
        Ok(())
    }

    /// Chooses the recipe of the next stroke.
    pub fn set_recipe(&mut self, index: usize) -> Result<(), String> {
        if index >= RECIPES.len() {
            return Err("no such recipe".into());
        }
        self.recipe = index;
        Ok(())
    }

    /// A new view (zoom, pan, or the window's size). Refused while a stroke is open (zooming during
    /// a stroke is P1-R2's), and a size change while strokes are drying; the window asks again.
    pub fn set_view(&mut self, view: View) -> Result<(), String> {
        if view == self.view {
            return Ok(());
        }
        view.validate()?;
        if self.open.is_some() {
            return Err("The view changes when the stroke is finished.".into());
        }
        let resized = (view.width, view.height) != (self.view.width, self.view.height);
        if resized && self.vector.drying() > 0 {
            return Err("The canvas is resized once the strokes have dried.".into());
        }
        if resized {
            self.target = target(&self.gpu, &view)?;
        }
        self.vector.set_view(&self.gpu, &view, &self.map, &self.colours)?;
        self.view = view;
        Ok(())
    }

    /// The offscreen target the window shows (recreated when the view's size changes).
    pub fn target(&self) -> &CanvasTarget {
        &self.target
    }

    /// Pen-down on the active side with `device`. Refused while too many strokes are drying (the
    /// pen-down waits), or while a stroke is open.
    pub fn pen_down(&mut self, device: Device) -> Result<(), String> {
        let config = self.stroke_config();
        self.pen_down_with(device, &config)
    }

    /// Pen-down with the side, recipe and knobs of `config` (a waiting gesture's, taken at its
    /// press), whatever the rig's are now.
    pub fn pen_down_with(&mut self, device: Device, config: &StrokeConfig) -> Result<(), String> {
        if self.open.is_some() {
            return Err("A stroke is already open.".into());
        }
        config.knobs.validate(&self.recipes)?;
        let base = self.recipes.get(config.recipe).ok_or("no recipe")?;
        let recipe = config.knobs.tuned(base);
        match config.side {
            Side::Vector => self.vector.begin(&self.gpu, &self.view, is_land(&recipe).then_some(self.land_wet))?,
            Side::Raster => {
                let opacity = config.knobs.opacity_map()?;
                self.raster.begin(&self.gpu, &config.knobs.raster, opacity);
            }
        }
        self.strokes += 1;
        self.open = Some(Open {
            number: self.strokes,
            device,
            side: config.side,
            recipe,
            view: self.view,
            knobs: config.knobs.clone(),
            core: None,
            samples: Vec::new(),
            frames: Vec::new(),
        });
        Ok(())
    }

    /// One frame's drained samples into the open stroke (nothing without one). When the Hand
    /// refuses them, the stroke ends at the last sample it took, with a message.
    pub fn feed(&mut self, samples: &[Sample]) -> FrameReport {
        match self.try_feed(samples) {
            Ok(r) => r,
            Err(e) => {
                self.messages.push(format!("The stroke was ended at the last sample the rig kept: {e}"));
                let (stroke, side) = (self.open.as_ref().map(|o| o.number), self.open.as_ref().map(|o| o.side));
                if let Err(e) = self.end(StrokeEnd::Cut) {
                    self.messages.push(e);
                }
                FrameReport { stroke, side, ..Default::default() }
            }
        }
    }

    fn try_feed(&mut self, samples: &[Sample]) -> Result<FrameReport, String> {
        let Some(open) = self.open.as_mut() else { return Ok(FrameReport::default()) };
        let mut report = FrameReport { stroke: Some(open.number), side: Some(open.side), samples: samples.len(), ..Default::default() };
        let Some(first) = samples.first() else {
            open.frames.push(0);
            // No input: a land stroke still takes the worker's results and notes its lag.
            if open.side == Side::Vector {
                report.tail_lag = self.vector.refresh(&self.gpu)?;
                report.land_wet = self.vector.live_land();
            }
            return Ok(report);
        };
        if open.core.is_none() {
            open.core = Some(StrokeCore::new(open.recipe.clone(), &open.knobs, open.device, first.scale)?);
        }
        let core = open.core.as_mut().ok_or("no stroke core")?;
        let step = core.push(samples)?;
        open.samples.extend_from_slice(samples);
        open.frames.push(u32::try_from(samples.len()).unwrap_or(u32::MAX));
        let t = Instant::now();
        match open.side {
            Side::Vector => {
                report.tail_lag = self.vector.update(&self.gpu, open.number, core, &open.recipe, &step)?;
                report.land_wet = self.vector.live_land();
            }
            Side::Raster => {
                self.raster.update(&self.gpu, &step.chain, false)?;
            }
        }
        report.draw_ms = t.elapsed().as_secs_f64() * 1000.0;
        report.hand_ms = step.hand_ms;
        report.chain_ms = step.chain_ms;
        report.stable_segments = step.chain.stable_segments;
        report.tail_segments = step.chain.vertices.len().saturating_sub(1).saturating_sub(step.chain.stable_segments);
        report.lag = Some(step.lag);
        Ok(report)
    }

    /// Pen-up: the stroke finished and committed (the vector side starts drying it).
    pub fn pen_up(&mut self) -> Result<Option<Finished>, String> {
        self.end(StrokeEnd::Up)
    }

    /// Ends the stroke with the last sample kept (the queue overflowed); committed like a pen-up.
    pub fn cut(&mut self, why: &str) -> Result<Option<Finished>, String> {
        self.messages.push(why.to_owned());
        self.end(StrokeEnd::Cut)
    }

    /// Esc: the open stroke dropped on both sides.
    pub fn cancel(&mut self) {
        let Some(open) = self.open.take() else { return };
        self.vector.cancel();
        self.raster.cancel(&self.gpu);
        self.record(&open, StrokeEnd::Cancelled);
    }

    fn record(&mut self, open: &Open, end: StrokeEnd) {
        if open.samples.is_empty() {
            return;
        }
        let input = StrokeInput { device: fantasymapcraft_brush::hand::model_device(open.device), samples: open.samples.clone() };
        let recipe = open.recipe.id.as_str().to_owned();
        if open.knobs != self.recording.knobs {
            let fresh = Recording::new(self.map, open.knobs.clone(), self.ab);
            let old = std::mem::replace(&mut self.recording, fresh);
            if !old.strokes.is_empty() {
                self.retired.push(old);
            }
        }
        self.recording.strokes.push(RecordedStroke { side: open.side, recipe, view: open.view, input, frames: open.frames.clone(), end });
    }

    fn end(&mut self, end: StrokeEnd) -> Result<Option<Finished>, String> {
        let Some(mut open) = self.open.take() else { return Ok(None) };
        let Some(core) = open.core.take() else {
            self.vector.cancel();
            self.raster.cancel(&self.gpu);
            return Ok(None);
        };
        self.record(&open, end);
        let id = ObjectId::from_raw(open.number).ok_or("no stroke id")?;
        let finished = match core.finish(id) {
            Ok(Some(f)) => f,
            Ok(None) => {
                self.vector.cancel();
                self.raster.cancel(&self.gpu);
                return Ok(None);
            }
            Err(e) => {
                self.vector.cancel();
                self.raster.cancel(&self.gpu);
                return Err(format!("The stroke could not be finished: {e}"));
            }
        };
        match open.side {
            Side::Vector => {
                let knots = finished.knots.clone();
                self.vector.commit(&self.gpu, open.number, finished, open.recipe)?;
                Ok(Some(Finished { stroke: open.number, side: Side::Vector, knots }))
            }
            Side::Raster => {
                self.raster.commit(&self.gpu, &finished.chain, &self.colours)?;
                Ok(Some(Finished { stroke: open.number, side: Side::Raster, knots: finished.knots }))
            }
        }
    }

    /// Undo on the active side; refused while a stroke is open.
    pub fn undo(&mut self) -> Result<(), String> {
        if self.open.is_some() {
            return Err("Undo waits until the stroke is finished.".into());
        }
        match self.side {
            Side::Vector => self.vector.undo(&self.gpu, &self.view, &self.map, &self.colours),
            Side::Raster => self.raster.undo(&self.gpu),
        }
    }

    /// Redo on the active side; refused while a stroke is open.
    pub fn redo(&mut self) -> Result<(), String> {
        if self.open.is_some() {
            return Err("Redo waits until the stroke is finished.".into());
        }
        match self.side {
            Side::Vector => self.vector.redo(&self.view, &self.map, &self.colours),
            Side::Raster => self.raster.redo(&self.gpu),
        }
    }

    /// Takes what the drying thread finished, waiting for one answer if `block`.
    pub fn poll(&mut self, block: bool) {
        if let Err(e) = self.vector.poll(&self.gpu, &self.view, &self.map, &self.colours, block) {
            self.messages.push(e);
        }
    }

    /// Takes one answer from the drying thread, waiting for it if one is owed (tests and tools
    /// step through a handoff with it).
    pub fn poll_one(&mut self) {
        let block = self.vector.pending() > 0;
        if let Err(e) = self.vector.poll_at_most(&self.gpu, &self.view, &self.map, &self.colours, block, 1) {
            self.messages.push(e);
        }
    }

    /// Whether a drying stroke shows wet over tiles that already show it dry (never, when the
    /// handoff is whole-stroke).
    pub fn shows_wet_over_dry(&self) -> bool {
        self.vector.shows_wet_over_dry(&self.view)
    }

    /// Whether the drying thread still owes answers or a stroke still shows wet.
    pub fn busy(&self) -> bool {
        self.vector.busy()
    }

    /// Whether the canvas still changes with time with nothing owed: a water line fading (the
    /// window keeps drawing frames until it has finished; see [`repaint`]). Only the side shown
    /// animates: the vector side's fade, and a set it holds back, go on when it is shown again
    /// (the raster side has no worker or animation of its own).
    pub fn animating(&self) -> bool {
        self.side == Side::Vector && self.vector.animating()
    }

    /// Waits until every stroke has dried and every tile asked for is shown, and ends a water line's
    /// fade.
    pub fn settle(&mut self) {
        while self.vector.busy() {
            let pending = self.vector.pending();
            self.poll(pending > 0);
            if pending == 0 {
                break;
            }
        }
        // A water set held back while a fade had its most sets is published now, at rest.
        self.vector.settle_water(&self.gpu);
    }

    /// Draws the active side into the target and submits it; the time it took, in milliseconds.
    pub fn composite(&mut self) -> Result<f64, String> {
        self.composite_at(self.started.elapsed().as_secs_f64() * 1000.0)
    }

    /// [`Rig::composite`] at `now_ms` after the rig was made (the water line's fade; tests).
    pub fn composite_at(&mut self, now_ms: f64) -> Result<f64, String> {
        let t = Instant::now();
        let mut encoder = self.gpu.device().create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("feelrig composite") });
        match self.side {
            Side::Vector => self.vector.encode(&self.gpu, &mut encoder, &self.view, &self.colours, &self.target, now_ms)?,
            Side::Raster => self.raster.encode(&self.gpu, &mut encoder, &self.view, &self.colours, &self.target),
        }
        self.gpu.queue().submit([encoder.finish()]);
        self.vector.submitted(&self.gpu);
        Ok(t.elapsed().as_secs_f64() * 1000.0)
    }

    /// The target's pixels after everything submitted (waits for the device).
    pub fn read_target(&self) -> Result<Pixels, String> {
        read_back(&self.gpu, self.target.texture()).map_err(|e| say(&e))
    }

    /// The committed vector strokes' dry bodies, in order (`None` while drying).
    pub fn vector_bodies(&self) -> Vec<Option<std::sync::Arc<fantasymapcraft_geom::MultiPolygon>>> {
        self.vector.bodies()
    }

    /// The live and drying overlays' coverage, read back (tests).
    pub fn overlay_coverage(&self) -> Result<Vec<Vec<u8>>, String> {
        self.vector.overlays().iter().map(|o| o.read_coverage(&self.gpu).map_err(|e| say(&e))).collect()
    }

    /// The raster canvas's bytes (premultiplied, transparent where nothing is drawn).
    pub fn raster_canvas(&self) -> Result<Pixels, String> {
        read_back(&self.gpu, self.raster.canvas()).map_err(|e| say(&e))
    }

    /// The whole map of `side` over the paper, at one map unit per pixel: the vector side drawn
    /// by `render` from the committed bodies (after [`Rig::settle`]), the raster side's canvas.
    pub fn picture(&mut self, side: Side) -> Result<Pixels, String> {
        let (w, h) = (self.map.width, self.map.height);
        let mut out = self.colours.paper.repeat((w * h) as usize);
        let paste = |out: &mut [u8], px: &Pixels, x0: u32, y0: u32| {
            for y in 0..px.height().min(h.saturating_sub(y0)) {
                for x in 0..px.width().min(w.saturating_sub(x0)) {
                    let s = ((y * px.width() + x) * 4) as usize;
                    let d = (((y0 + y) * w + x0 + x) * 4) as usize;
                    if let (Some(src), Some(dst)) = (px.rgba().get(s..s + 4), out.get_mut(d..d + 4)) {
                        let a = u16::from(src[3]);
                        for i in 0..4 {
                            dst[i] = (u16::from(src[i]) + (u16::from(dst[i]) * (255 - a) + 127) / 255).min(255) as u8;
                        }
                    }
                }
            }
        };
        match side {
            Side::Vector => {
                self.settle();
                let (land, bodies) = self.vector.layers(self.colours.land);
                let water = self.vector.water_line();
                for row in 0..h.div_ceil(TILE) {
                    for col in 0..w.div_ceil(TILE) {
                        let (c, r) = (i32::try_from(col).unwrap_or(0), i32::try_from(row).unwrap_or(0));
                        if let Some(px) = crate::drier::draw_tile(
                            ZOOM_ONE,
                            c,
                            r,
                            water.as_ref().map(|(l, w)| (&**l, *w)),
                            land.as_ref().map(|(l, c)| (&**l, *c)),
                            &bodies,
                            self.colours.ink,
                        )? {
                            paste(&mut out, &px, col * TILE, row * TILE);
                        }
                    }
                }
            }
            Side::Raster => {
                let canvas = self.raster_canvas()?;
                paste(&mut out, &canvas, 0, 0);
            }
        }
        Pixels::new(w, h, out).map_err(|e| say(&e))
    }
}
