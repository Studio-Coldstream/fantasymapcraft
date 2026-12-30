//! What the compositor draws: a [`Frame`] of ordered runs and the paper mask, and the CPU
//! reference of the same composition ([`reference`]) — architecture §5.3.
//!
//! **Ordered runs.** A frame's runs are the display list's, in its order, bottom first: compositing
//! walks them in that order, so an item between a target and its consequence stays between them.
//! There are three kinds, and overlays (footprint, selection) are the host's, drawn on top.
//!
//! - **Static runs** are stretches of the display list that are neither a pending target nor
//!   consequence items, each drawn by the CPU (`render`) into tiles once; the combined run of the
//!   run budget ([`RunKind::Combined`], [`Frame::simplified`]) is drawn the same way. The host
//!   uploads their tiles to the [`TileAtlas`](crate::TileAtlas) and places them, in pixels of the
//!   target.
//! - **Target runs** ([`TargetRun`]) are one pending target each: a Region object or a mark group
//!   with pending transactions. Its surface is composed offscreen, tile by tile, from its
//!   **complete predecessor view** (§5.3, N6): each tile starts from the target's **own tiles**
//!   ([`TargetRun::with_own`]: the newest valid dry tile there, or the committed one), and then
//!   each later transaction's wet contribution ([`Wet`]), read from its [`WetOverlay`], is applied
//!   in admission order: an `Add` draws its coverage tinted by its colour over what is
//!   accumulated; a `Remove` multiplies what is accumulated by `1 − coverage`, so it erases the
//!   target's earlier ink, pending strokes' included, and nothing of other runs (D24). Which
//!   contributions a tile has already taken in is said per cell of the tile grid ([`Cells`]):
//!   a tile whose dry tile includes transactions `0..k` starts from it and takes contributions
//!   `k..` only, so a transaction is never drawn both wet and dry (atomic per-tile swaps). A
//!   contribution that holds the target's **whole** surface after its transaction
//!   ([`Wet::whole`]: a land stroke's overlay draws the land as it is after the stroke) is itself a
//!   complete predecessor view: a tile that takes it starts from it, its own tile and earlier
//!   contributions left out. A target run may hold consequence sets **beneath** its own tiles
//!   ([`TargetRun::with_beneath`]), added into its surface first, so its contributions erase or
//!   cover them as they do its own ink. The composed surface is then drawn as the run, under the
//!   mask.
//! - **Consequence runs** ([`ConsequenceRun`]) are stretches of consecutive consequence items
//!   (a coast's water line), at their own position, drawn from the **consequence sets**: tiles
//!   published together per outline revision, the new set cross-faded in over the picture shown
//!   ([`Fade`], `T_form`; a retarget starts again from the picture displayed, so up to
//!   [`MAX_SETS`] sets are mixed by their weights), so a line is continuous across tile borders
//!   whatever runs it spans (B.3a).
//!
//! **Run budget.** A frame holds at most [`MAX_RUNS`] runs; past it the host draws everything from
//! the lowest target or consequence up on the CPU into one combined run, in exact order, and says
//! "simplified" ([`Frame::simplified`]).
//!
//! **The paper mask** applies to every content surface (§5.3): the sheet's coverage, given as
//! tiles whose alpha is the coverage (the sheet drawn by the CPU in any opaque colour), placed like
//! a run's. A masked run is multiplied by `coverage + (1 − coverage) · outside`: ink beyond the
//! sheet shows at the `outside` opacity (0 hides it; a reduced opacity while a stroke is in
//! progress, CONCEPT §2.10). Where no mask tile lies, the coverage is 0; where mask tiles overlap,
//! the larger coverage counts. A run that is not masked (the paper itself) is drawn as it is.
//!
//! **Compositing** is premultiplied source-over in sRGB-encoded values (§5.4, as `render` and
//! SVG viewers blend), each tile over what is already drawn, in order, the result kept in 8 bits
//! per channel after every tile, contribution or run as the GPU's textures keep it.

use std::collections::BTreeMap;

use fantasymapcraft_base::ObjectId;
use fantasymapcraft_brush_model::Mode;
use fantasymapcraft_derive::{MAX_RASTER_SIDE, Pixels, RunKind};

use crate::{GpuError, TILE, TileKey, WetOverlay};

/// The most tiles, mask tiles included, one frame places.
pub const MAX_PLACEMENTS: u32 = 1 << 16;
/// The most runs in one frame: §5.3's run budget (proposal 32). Past it the host combines the runs
/// from the lowest target or consequence up into one CPU-drawn run ([`RunKind::Combined`]).
pub const MAX_RUNS: u32 = 32;
/// The most target runs in one frame: every run may be one, so the run budget.
pub const MAX_TARGET_RUNS: u32 = MAX_RUNS;
/// The most wet contributions (pending transactions drawn wet) one target run composes.
pub const MAX_WET: u32 = 64;
/// How long a new consequence set takes to cross-fade in, in milliseconds (`T_form`, §5.3 and
/// CONCEPT B.3a; 0 with reduced motion).
pub const T_FORM_MS: f64 = 120.0;
/// The longest cross-fade a host may ask for, in milliseconds.
pub const MAX_FORM_MS: f64 = 10_000.0;

/// A tile placed with its top-left corner at pixel (`x`, `y`) of the target (either may be
/// negative or past the target: what falls outside is not drawn).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Placed {
    pub key: TileKey,
    pub x: i32,
    pub y: i32,
}

/// A run drawn from CPU tiles: a static run, or the combined run of the run budget.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StaticRun {
    tiles: Vec<Placed>,
    masked: bool,
    combined: bool,
    /// The opacity its tiles are drawn at, in 65,535ths (see [`StaticRun::with_opacity`]).
    opacity: u16,
}

/// The steps of a static run's opacity: it travels to the shader in 16 bits.
const OPACITY_STEPS: f32 = 65_535.0;

impl StaticRun {
    /// The run of `kind` from `tiles`, multiplied by the paper mask if `masked`. A
    /// [`RunKind::Target`] run is refused: it is drawn from its target's surface ([`TargetRun`]).
    pub fn new(kind: RunKind, tiles: Vec<Placed>, masked: bool) -> Result<StaticRun, GpuError> {
        match kind {
            RunKind::Static | RunKind::Combined => Ok(StaticRun { tiles, masked, combined: kind == RunKind::Combined, opacity: u16::MAX }),
            RunKind::Target(_) => Err(GpuError::OutOfRange { field: "run kind (a target's run is a TargetRun)" }),
        }
    }

    pub fn tiles(&self) -> &[Placed] {
        &self.tiles
    }

    pub fn masked(&self) -> bool {
        self.masked
    }

    /// Whether this is the run budget's combined run.
    pub fn combined(&self) -> bool {
        self.combined
    }

    /// The run with each tile drawn at `opacity` (decision C9): tiles of a translucent layer drawn
    /// at full opacity, so that its opacity is applied once, as `render` applies a layer's to the
    /// composed layer (exact where the run's tiles do not overlap). Kept to 16 bits. 1 by default.
    /// Refused outside 0 to 1.
    pub fn with_opacity(mut self, opacity: f32) -> Result<StaticRun, GpuError> {
        if !(0.0..=1.0).contains(&opacity) {
            return Err(GpuError::OutOfRange { field: "static run opacity" });
        }
        self.opacity = (opacity * OPACITY_STEPS).round() as u16;
        Ok(self)
    }

    /// The opacity its tiles are drawn at, as kept.
    pub fn opacity(&self) -> f32 {
        f32::from(self.opacity) / OPACITY_STEPS
    }

    /// The flags of its tiles' instances: bit 0 masked, bits 16 to 31 the opacity.
    pub(crate) fn flags(&self, masked: bool) -> u32 {
        u32::from(masked && self.masked) | (u32::from(self.opacity) << 16)
    }
}

/// One pending transaction's wet contribution to its target's surface: the [`WetOverlay`] it is
/// read from (by the overlay's id, [`WetOverlay::target`]), whether it adds or erases, and the
/// premultiplied sRGB RGBA8 colour its coverage is tinted with when it adds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Wet {
    overlay: ObjectId,
    mode: Mode,
    colour: [u8; 4],
    whole: bool,
}

impl Wet {
    /// The contribution of `overlay` in `mode` with `colour` (unused when erasing). Refused: a
    /// colour that is not premultiplied (a channel above alpha).
    pub fn new(overlay: ObjectId, mode: Mode, colour: [u8; 4]) -> Result<Wet, GpuError> {
        if colour[..3].iter().any(|c| *c > colour[3]) {
            return Err(GpuError::OutOfRange { field: "target colour (premultiplied)" });
        }
        Ok(Wet { overlay, mode, colour, whole: false })
    }

    /// The contribution holds the target's whole surface after its transaction (a land stroke's
    /// overlay draws the whole land): a tile that takes it starts from it (see the
    /// [module](self) docs). Only an adding contribution can be whole; an erasing one stays as it
    /// is.
    pub fn whole(mut self) -> Wet {
        self.whole = self.mode == Mode::Add;
        self
    }

    pub fn overlay(&self) -> ObjectId {
        self.overlay
    }

    pub fn mode(&self) -> Mode {
        self.mode
    }

    pub fn colour(&self) -> [u8; 4] {
        self.colour
    }

    pub fn is_whole(&self) -> bool {
        self.whole
    }
}

/// Which of a target run's contributions each cell of a tile grid has already taken in: the cells
/// are [`TILE`] pixels a side, cell (0, 0)'s top-left corner at pixel `origin` of the target. A
/// cell given `first = k` starts from the run's own tiles there (which include transactions
/// `0..k`) and takes contributions `k..`; a cell not given takes them all.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Cells {
    origin: [i32; 2],
    first: BTreeMap<(i32, i32), u32>,
}

impl Cells {
    /// No cells given yet: every cell takes every contribution.
    pub fn new(origin: [i32; 2]) -> Cells {
        Cells { origin, first: BTreeMap::new() }
    }

    /// Cell (`col`, `row`) has taken contributions `0..first` in through its own tile.
    pub fn set(&mut self, col: i32, row: i32, first: u32) {
        self.first.insert((col, row), first);
    }

    pub fn origin(&self) -> [i32; 2] {
        self.origin
    }

    /// The first contribution cell (`col`, `row`) takes.
    pub fn first(&self, col: i32, row: i32) -> u32 {
        self.first.get(&(col, row)).copied().unwrap_or(0)
    }

    /// The cell of target pixel (`x`, `y`).
    pub fn cell_of(&self, x: i64, y: i64) -> (i64, i64) {
        let t = i64::from(TILE);
        ((x - i64::from(self.origin[0])).div_euclid(t), (y - i64::from(self.origin[1])).div_euclid(t))
    }
}

/// A pending target's run (see the [module](self) docs): its own tiles, its wet contributions in
/// admission order, which of them each cell has taken in already, and the opacity its surface is
/// drawn at.
#[derive(Clone, Debug, PartialEq)]
pub struct TargetRun {
    target: ObjectId,
    masked: bool,
    /// Consequence sets drawn into the surface beneath the own tiles, so its contributions erase or
    /// cover them too ([`TargetRun::with_beneath`]).
    beneath: Option<ConsequenceRun>,
    own: Vec<Placed>,
    wet: Vec<Wet>,
    cells: Cells,
    opacity: f32,
}

impl TargetRun {
    /// The run of a [`RunKind::Target`] with one pending stroke, drawn from the overlay whose id is
    /// the target's own, in `mode` with `colour` (unused when erasing), multiplied by the paper mask
    /// if `masked`, without own tiles. Refused: another kind of run, and a colour that is not
    /// premultiplied (a channel above alpha).
    pub fn new(kind: RunKind, mode: Mode, colour: [u8; 4], masked: bool) -> Result<TargetRun, GpuError> {
        let RunKind::Target(target) = kind else { return Err(GpuError::OutOfRange { field: "run kind (only a target's run is a TargetRun)" }) };
        TargetRun::pending(kind, masked, vec![Wet::new(target, mode, colour)?])
    }

    /// The run of a [`RunKind::Target`] whose pending transactions draw `wet`, in admission order.
    /// Refused: another kind of run, more than [`MAX_WET`] contributions, or one overlay twice.
    pub fn pending(kind: RunKind, masked: bool, wet: Vec<Wet>) -> Result<TargetRun, GpuError> {
        let RunKind::Target(target) = kind else { return Err(GpuError::OutOfRange { field: "run kind (only a target's run is a TargetRun)" }) };
        if wet.len() > MAX_WET as usize {
            return Err(GpuError::TooMany { what: "wet contributions to one target", max: MAX_WET });
        }
        let mut seen = std::collections::BTreeSet::new();
        if !wet.iter().all(|w| seen.insert(w.overlay)) {
            return Err(GpuError::OutOfRange { field: "wet contributions (one overlay twice)" });
        }
        Ok(TargetRun { target, masked, beneath: None, own: Vec::new(), wet, cells: Cells::default(), opacity: 1.0 })
    }

    /// The run with the target's own tiles: the newest valid dry tile of each part of it (or the
    /// committed one), drawn beneath its wet contributions, or erased by them.
    pub fn with_own(mut self, tiles: Vec<Placed>) -> TargetRun {
        self.own = tiles;
        self
    }

    /// The run with `sets`' consequence sets (at their weights, added, as a [`ConsequenceRun`]'s
    /// surface is) drawn into its surface first, beneath its own tiles, in every cell: so the
    /// target's wet contributions erase (`Remove`) or cover (`Add`) them as they do its own ink.
    /// What a host draws there is the target's own consequences as they will be after its pending
    /// strokes (the canvas's live coast, R5 CO1b B2 step 5b): ink a stroke has since cut away or
    /// covered never shows under it. `sets`' own paper-mask flag is not read; the run's applies to
    /// the whole surface. Refused when a contribution is whole (which starts its cells without
    /// what lies beneath it).
    pub fn with_beneath(mut self, sets: ConsequenceRun) -> Result<TargetRun, GpuError> {
        if self.wet.iter().any(|w| w.whole) {
            return Err(GpuError::OutOfRange { field: "consequence sets beneath a whole contribution" });
        }
        self.beneath = Some(sets);
        Ok(self)
    }

    /// The consequence sets drawn beneath its own tiles, if any.
    pub fn beneath(&self) -> Option<&ConsequenceRun> {
        self.beneath.as_ref()
    }

    /// The run with `cells`: which contributions each cell's own tile already holds. Refused when a
    /// cell's first contribution is past the run's contributions.
    pub fn with_cells(mut self, cells: Cells) -> Result<TargetRun, GpuError> {
        if cells.first.values().any(|f| *f as usize > self.wet.len()) {
            return Err(GpuError::OutOfRange { field: "a cell's first contribution" });
        }
        self.cells = cells;
        Ok(self)
    }

    /// The run with its composed surface drawn at `opacity` (decision C9): the opacity of the
    /// translucent layer the target is in, so its own tiles, drawn at full opacity, and its wet
    /// contributions are composed first and the layer's opacity applied once to the whole, as
    /// `render` applies a layer's opacity to the composed layer (wet ink in a translucent layer then
    /// does not jump at commit). 1 by default. Refused outside 0 to 1.
    pub fn with_opacity(mut self, opacity: f32) -> Result<TargetRun, GpuError> {
        if !(0.0..=1.0).contains(&opacity) {
            return Err(GpuError::OutOfRange { field: "target run opacity" });
        }
        self.opacity = opacity;
        Ok(self)
    }

    pub fn target(&self) -> ObjectId {
        self.target
    }

    /// The opacity its surface is drawn at.
    pub fn opacity(&self) -> f32 {
        self.opacity
    }

    pub fn own(&self) -> &[Placed] {
        &self.own
    }

    pub fn wet(&self) -> &[Wet] {
        &self.wet
    }

    pub fn cells(&self) -> &Cells {
        &self.cells
    }

    pub fn masked(&self) -> bool {
        self.masked
    }

    /// For a cell whose first contribution is `first`: whether its own tile is drawn, and the
    /// first contribution drawn over it (the last whole one from `first` on starts it).
    pub(crate) fn start(&self, first: u32) -> (bool, u32) {
        let from = first as usize;
        match self.wet.iter().enumerate().skip(from).rev().find(|(_, w)| w.whole) {
            Some((i, _)) => (false, i as u32),
            None => (true, first),
        }
    }
}

/// A tile of a consequence set: grid cell (`col`, `row`) of its run's grid.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SetTile {
    pub col: i32,
    pub row: i32,
    pub key: TileKey,
}

/// A consequence run (see the [module](self) docs): up to [`MAX_SETS`] consequence sets, each at
/// its weight, added: during a cross-fade the sets fading out and the one fading in ([`Fade`]),
/// otherwise the one shown at weight 1. Each set's tiles lie in cells of a [`TILE`]-pixel grid whose
/// cell (0, 0) lies at pixel `origin`, at most one a cell.
#[derive(Clone, Debug, PartialEq)]
pub struct ConsequenceRun {
    origin: [i32; 2],
    sets: Vec<(Vec<SetTile>, f32)>,
    masked: bool,
}

/// The most consequence sets one consequence run mixes: the one fading in and those a retarget left
/// fading out ([`Fade`]).
pub const MAX_SETS: usize = 4;

impl ConsequenceRun {
    /// Two sets mixed as `(1 − mix) · from + mix · to`. Refused as [`ConsequenceRun::mixed`].
    pub fn new(origin: [i32; 2], from: Vec<SetTile>, to: Vec<SetTile>, mix: f32, masked: bool) -> Result<ConsequenceRun, GpuError> {
        if !(0.0..=1.0).contains(&mix) {
            return Err(GpuError::OutOfRange { field: "consequence fade" });
        }
        ConsequenceRun::mixed(origin, vec![(from, 1.0 - mix), (to, mix)], masked)
    }

    /// `sets`, each at its weight. Refused: more than [`MAX_SETS`] sets, a weight outside 0 to 1
    /// or weights that add up to more than 1, or two tiles of one set in one cell.
    pub fn mixed(origin: [i32; 2], sets: Vec<(Vec<SetTile>, f32)>, masked: bool) -> Result<ConsequenceRun, GpuError> {
        if sets.len() > MAX_SETS {
            return Err(GpuError::TooMany { what: "consequence sets in one run", max: MAX_SETS as u32 });
        }
        if sets.iter().any(|(_, w)| !(0.0..=1.0).contains(w)) || sets.iter().map(|(_, w)| f64::from(*w)).sum::<f64>() > 1.0 + 1e-4 {
            return Err(GpuError::OutOfRange { field: "consequence fade" });
        }
        for (set, _) in &sets {
            let mut seen = std::collections::BTreeSet::new();
            if !set.iter().all(|t| seen.insert((t.col, t.row))) {
                return Err(GpuError::OutOfRange { field: "consequence set (two tiles in one cell)" });
            }
        }
        Ok(ConsequenceRun { origin, sets, masked })
    }

    pub fn origin(&self) -> [i32; 2] {
        self.origin
    }

    /// The sets and their weights, oldest first.
    pub fn sets(&self) -> &[(Vec<SetTile>, f32)] {
        &self.sets
    }

    pub fn masked(&self) -> bool {
        self.masked
    }

    /// The tiles of every set, placed, each with its set's weight.
    pub(crate) fn weighted(&self) -> impl Iterator<Item = (Placed, f32)> + '_ {
        let origin = self.origin;
        self.sets.iter().flat_map(move |(set, weight)| {
            set.iter().filter_map(move |t| {
                let at = |o: i32, c: i32| i64::from(o) + i64::from(c) * i64::from(TILE);
                Some((Placed { key: t.key, x: i32::try_from(at(origin[0], t.col)).ok()?, y: i32::try_from(at(origin[1], t.row)).ok()? }, *weight))
            })
        })
    }

    fn placed(&self) -> usize {
        self.sets.iter().fold(0_usize, |n, (set, _)| n.saturating_add(set.len()))
    }
}

/// The cross-fade of a consequence set (§5.3, CONCEPT B.3a.3): a newly published set fades in over
/// what was shown in `form_ms` milliseconds (instant at 0, with reduced motion). What was shown is
/// the set shown whole, nothing (the first set, which fades in from transparent), or, mid-fade,
/// the picture displayed at that moment: the sets fading out and the one fading in, each at its
/// weight then. So a retarget restarts the fade from the displayed picture, never jumping. The
/// host keeps the time (the crate reads no clock) and every outgoing set's tiles while the fade
/// runs, one set more than [`Fade::outgoing`] has weights for; at most [`MAX_SETS`] sets at once.
#[derive(Clone, Debug, PartialEq)]
pub struct Fade {
    /// The time of fades published from now on, and of the one under way.
    form_ms: f64,
    running_ms: f64,
    started: Option<f64>,
    /// The outgoing sets' weights when the fade started, oldest first.
    outgoing: Vec<f32>,
}

impl Fade {
    /// A fade of `form_ms` ([`T_FORM_MS`], or 0 with reduced motion). Refused outside 0 to
    /// [`MAX_FORM_MS`].
    pub fn new(form_ms: f64) -> Result<Fade, GpuError> {
        if !(0.0..=MAX_FORM_MS).contains(&form_ms) {
            return Err(GpuError::OutOfRange { field: "consequence fade time" });
        }
        Ok(Fade { form_ms, running_ms: form_ms, started: None, outgoing: Vec::new() })
    }

    /// Whether a set may be published at `now_ms` without passing [`MAX_SETS`] (otherwise the host
    /// holds it until the fade has finished).
    pub fn can_publish(&self, now_ms: f64) -> bool {
        !self.fading(now_ms) || self.outgoing.len() + 2 <= MAX_SETS
    }

    /// A new set was published at `now_ms` over the set shown whole (`shown`) or over nothing; mid-
    /// fade, over the picture displayed. Refused when [`Fade::can_publish`] is not.
    pub fn publish(&mut self, now_ms: f64, shown: bool) -> Result<(), GpuError> {
        if !self.can_publish(now_ms) {
            return Err(GpuError::TooMany { what: "consequence sets in one run", max: MAX_SETS as u32 });
        }
        self.outgoing = if self.fading(now_ms) {
            let (mut out, incoming) = self.weights(now_ms);
            out.push(incoming);
            out
        } else if shown {
            vec![1.0]
        } else {
            Vec::new()
        };
        self.started = Some(now_ms);
        self.running_ms = self.form_ms;
        Ok(())
    }

    /// The incoming set's weight at `now_ms`: from 0 at publication to 1 after `form_ms` (1 with no
    /// fade, and at once when `form_ms` is 0 or the clock went back).
    pub fn mix(&self, now_ms: f64) -> f32 {
        match self.started {
            Some(t) if self.running_ms > 0.0 && now_ms >= t => ((now_ms - t) / self.running_ms).clamp(0.0, 1.0) as f32,
            _ => 1.0,
        }
    }

    /// The outgoing sets' weights at `now_ms`, oldest first, and the incoming set's.
    pub fn weights(&self, now_ms: f64) -> (Vec<f32>, f32) {
        let m = self.mix(now_ms);
        (self.outgoing.iter().map(|w| w * (1.0 - m)).collect(), m)
    }

    /// How many outgoing sets the host keeps.
    pub fn outgoing(&self) -> usize {
        self.outgoing.len()
    }

    /// Whether a fade is under way at `now_ms`, with or without outgoing sets.
    pub fn fading(&self, now_ms: f64) -> bool {
        self.started.is_some() && self.mix(now_ms) < 1.0
    }

    /// Moves the start of the fade under way to `now_ms` (the first frame that shows it): the
    /// picture at its start is the same, the incoming set at weight 0.
    pub fn restart(&mut self, now_ms: f64) {
        if self.started.is_some() {
            self.started = Some(now_ms);
        }
    }

    /// Ends the fade: the incoming set shown whole, no outgoing set.
    pub fn finish(&mut self) {
        self.started = None;
        self.outgoing.clear();
    }

    pub fn form_ms(&self) -> f64 {
        self.form_ms
    }

    /// Sets the fade's time from the next publication on (a fade under way keeps its own).
    pub fn set_form_ms(&mut self, form_ms: f64) -> Result<(), GpuError> {
        if !(0.0..=MAX_FORM_MS).contains(&form_ms) {
            return Err(GpuError::OutOfRange { field: "consequence fade time" });
        }
        // The fade under way keeps its own time, so its weights never jump.
        self.form_ms = form_ms;
        Ok(())
    }
}

/// A run of a frame.
#[derive(Clone, Debug, PartialEq)]
pub enum Run {
    Static(StaticRun),
    Target(TargetRun),
    Consequence(ConsequenceRun),
}

impl From<StaticRun> for Run {
    fn from(run: StaticRun) -> Run {
        Run::Static(run)
    }
}

impl From<TargetRun> for Run {
    fn from(run: TargetRun) -> Run {
        Run::Target(run)
    }
}

impl From<ConsequenceRun> for Run {
    fn from(run: ConsequenceRun) -> Run {
        Run::Consequence(run)
    }
}

impl Run {
    /// Whether the run is composed offscreen first (a target or consequence run's surface).
    pub(crate) fn has_surface(&self) -> bool {
        !matches!(self, Run::Static(_))
    }

    fn placed(&self) -> usize {
        match self {
            Run::Static(r) => r.tiles.len(),
            Run::Target(r) => r.own.len().saturating_add(r.beneath.as_ref().map_or(0, ConsequenceRun::placed)),
            Run::Consequence(r) => r.placed(),
        }
    }
}

/// The sheet's coverage and what opacity ink beyond it keeps (see the [module](self) docs).
#[derive(Clone, Debug, PartialEq)]
pub struct PaperMask {
    tiles: Vec<Placed>,
    outside: f32,
}

impl PaperMask {
    /// Refused unless `outside` is from 0 to 1.
    pub fn new(tiles: Vec<Placed>, outside: f32) -> Result<PaperMask, GpuError> {
        if (0.0..=1.0).contains(&outside) { Ok(PaperMask { tiles, outside }) } else { Err(GpuError::OutOfRange { field: "paper mask opacity" }) }
    }

    pub fn tiles(&self) -> &[Placed] {
        &self.tiles
    }

    pub fn outside(&self) -> f32 {
        self.outside
    }
}

/// One composition: a target of `width × height` pixels, cleared to `clear` (premultiplied
/// RGBA8) or, with `None`, drawn over what it holds; then the runs, bottom first.
#[derive(Clone, Debug, PartialEq)]
pub struct Frame {
    width: u32,
    height: u32,
    clear: Option<[u8; 4]>,
    mask: Option<PaperMask>,
    runs: Vec<Run>,
}

impl Frame {
    /// Refused if a side is 0 or past `derive`'s raster ceiling, the runs and mask together
    /// place more than [`MAX_PLACEMENTS`] tiles, or there are more than [`MAX_RUNS`] runs (the
    /// host combines them: see the [module](self) docs).
    pub fn new(width: u32, height: u32, clear: Option<[u8; 4]>, mask: Option<PaperMask>, runs: Vec<Run>) -> Result<Frame, GpuError> {
        if !(1..=MAX_RASTER_SIDE).contains(&width) || !(1..=MAX_RASTER_SIDE).contains(&height) {
            return Err(GpuError::TooLarge { what: "canvas", width, height, max: MAX_RASTER_SIDE });
        }
        let placed = runs.iter().map(Run::placed).chain(mask.iter().map(|m| m.tiles.len())).try_fold(0_usize, usize::checked_add);
        if placed.is_none_or(|n| n > MAX_PLACEMENTS as usize) {
            return Err(GpuError::TooMany { what: "tiles placed in one frame", max: MAX_PLACEMENTS });
        }
        if runs.len() > MAX_RUNS as usize {
            return Err(GpuError::TooMany { what: "runs in one frame (past the run budget, the runs from the lowest target up are combined)", max: MAX_RUNS });
        }
        Ok(Frame { width, height, clear, mask, runs })
    }

    pub fn width(&self) -> u32 {
        self.width
    }

    pub fn height(&self) -> u32 {
        self.height
    }

    pub fn clear(&self) -> Option<[u8; 4]> {
        self.clear
    }

    pub fn mask(&self) -> Option<&PaperMask> {
        self.mask.as_ref()
    }

    pub fn runs(&self) -> &[Run] {
        &self.runs
    }

    /// Whether the frame draws a combined run (§5.3's run budget): slower, order exact, and the
    /// host's status line says "simplified" (AGENTS.md rule 15).
    pub fn simplified(&self) -> bool {
        self.runs.iter().any(|r| matches!(r, Run::Static(s) if s.combined))
    }

    /// The offscreen surfaces drawing it takes: one per target or consequence run.
    pub fn surfaces(&self) -> usize {
        self.runs.iter().filter(|r| r.has_surface()).count()
    }
}

/// The pixels of `t` that fall inside a `width × height` target: `(target x, target y, tile x,
/// tile y)` per pixel, rows top to bottom.
fn covered(p: Placed, t: &Pixels, width: u32, height: u32) -> impl Iterator<Item = (usize, usize, usize, usize)> {
    let x0 = i64::from(p.x).max(0);
    let y0 = i64::from(p.y).max(0);
    let x1 = (i64::from(p.x) + i64::from(t.width())).min(i64::from(width));
    let y1 = (i64::from(p.y) + i64::from(t.height())).min(i64::from(height));
    let (px, py) = (i64::from(p.x), i64::from(p.y));
    (y0..y1.max(y0))
        .flat_map(move |y| (x0..x1.max(x0)).map(move |x| (x, y)))
        .filter_map(move |(x, y)| Some((usize::try_from(x).ok()?, usize::try_from(y).ok()?, usize::try_from(x - px).ok()?, usize::try_from(y - py).ok()?)))
}

/// The tint of an adding contribution drawn from `overlay`, as `f32` premultiplied channels: its
/// colour, or for a lattice look (whose layers hold opacity with the ink's alpha applied) its colour
/// made opaque. Refused when a lattice look's ink alpha is not the colour's alpha.
pub(crate) fn tint(wet: &Wet, overlay: &WetOverlay) -> Result<[f32; 4], GpuError> {
    if wet.mode == Mode::Remove {
        return Ok([0.0; 4]);
    }
    let c = wet.colour.map(|v| f32::from(v) / 255.0);
    match overlay.ink_alpha() {
        None => Ok(c),
        Some(alpha) if alpha != wet.colour[3] => Err(GpuError::OutOfRange { field: "target colour (its alpha is not the lattice look's ink alpha)" }),
        Some(0) => Ok([0.0; 4]),
        Some(_) => Ok(c.map(|v| v / c[3])),
    }
}

/// The overlay a contribution is drawn from: the one of `wet` whose id is `id`, refused when there
/// is none ([`GpuError::MissingOverlay`]), more than one, or it is not the frame's size.
pub(crate) fn overlay_of<'a>(id: ObjectId, wet: &[&'a WetOverlay], width: u32, height: u32) -> Result<&'a WetOverlay, GpuError> {
    let mut found = wet.iter().filter(|o| o.target() == id);
    let overlay = found.next().ok_or(GpuError::MissingOverlay)?;
    if found.next().is_some() {
        return Err(GpuError::OutOfRange { field: "wet overlays (two for one target)" });
    }
    if (overlay.width(), overlay.height()) != (width, height) {
        return Err(GpuError::TargetMismatch);
    }
    Ok(overlay)
}

/// `src` over `dst` (premultiplied, `f32` source), kept in 8 bits.
fn over(dst: &mut [u8], src: [f32; 4]) {
    for i in 0..4 {
        let d = f32::from(dst[i]) / 255.0;
        dst[i] = ((src[i] + d * (1.0 - src[3])).clamp(0.0, 1.0) * 255.0).round() as u8;
    }
}

/// The CPU reference of [`Frame`]: what the compositor must draw, from the same tiles (`tiles`
/// holds every tile the frame places) and wet overlays (`wet`, one per contribution), over a target
/// that starts transparent when the frame does not clear it. A target run's surface starts
/// transparent; its consequence sets beneath, if any, are added into it as a consequence run's
/// are; its own tiles are drawn over them where their cell starts from them, then each
/// contribution where its cell takes it (adding over what is accumulated, or erasing it by
/// `1 − coverage`), and the surface is drawn as a static run's tile at the run's opacity
/// ([`TargetRun::with_opacity`]). A consequence run's surface
/// is each set's tiles at its weight, added. A contribution's coverage is its overlay's
/// [`WetOverlay::reference_samples`] (`brush::capsule_depth` in `f64`, the same antialiasing rule,
/// each sample rounded to 8 bits as the overlay keeps it, then averaged). Arithmetic in `f32`,
/// each channel rounded to 8 bits after every tile, contribution or run, as the GPU's blending
/// does; a GPU may differ from it by its own rounding (1 in a channel), and at a stroke's outline
/// by its `f32` depth.
pub fn reference(frame: &Frame, tiles: &BTreeMap<TileKey, Pixels>, wet: &[&WetOverlay]) -> Result<Pixels, GpuError> {
    let (w, h) = (frame.width, frame.height);
    let stride = w as usize;
    let mut out: Vec<u8> = frame.clear.unwrap_or([0; 4]).repeat(stride * h as usize);
    let tile = |key: TileKey| tiles.get(&key).ok_or(GpuError::MissingTile);
    // The sheet's coverage per pixel, only when there is a mask.
    let mut coverage = vec![0.0_f32; if frame.mask.is_some() { stride * h as usize } else { 0 }];
    if let Some(mask) = &frame.mask {
        for &p in &mask.tiles {
            let t = tile(p.key)?;
            for (x, y, tx, ty) in covered(p, t, w, h) {
                let a = f32::from(t.rgba()[(ty * t.width() as usize + tx) * 4 + 3]) / 255.0;
                let c = &mut coverage[y * stride + x];
                *c = c.max(a);
            }
        }
    }
    let outside = frame.mask.as_ref().map_or(1.0, |m| m.outside);
    let factor = |masked: bool, i: usize| {
        if masked && frame.mask.is_some() {
            let c = coverage[i];
            c + (1.0 - c) * outside
        } else {
            1.0
        }
    };
    let texel = |t: &Pixels, tx: usize, ty: usize| -> [f32; 4] {
        let at = (ty * t.width() as usize + tx) * 4;
        std::array::from_fn(|i| f32::from(t.rgba()[at + i]) / 255.0)
    };
    // A surface drawn as a run at `opacity`: each pixel over the target, times the mask's factor.
    let draw_surface = |out: &mut Vec<u8>, surface: &[u8], masked: bool, opacity: f32| {
        for i in 0..stride * h as usize {
            let f = factor(masked, i) * opacity;
            over(&mut out[i * 4..][..4], std::array::from_fn(|k| f32::from(surface[i * 4 + k]) / 255.0 * f));
        }
    };
    for run in &frame.runs {
        match run {
            Run::Static(run) => {
                let opacity = run.opacity();
                for &p in &run.tiles {
                    let t = tile(p.key)?;
                    for (x, y, tx, ty) in covered(p, t, w, h) {
                        let f = factor(run.masked, y * stride + x) * opacity;
                        over(&mut out[(y * stride + x) * 4..][..4], texel(t, tx, ty).map(|v| v * f));
                    }
                }
            }
            Run::Target(run) => {
                // Each pixel's start: whether its own tile is drawn, and its first contribution.
                let starts: Vec<(bool, u32)> = (0..stride * h as usize)
                    .map(|i| {
                        let (c, r) = run.cells.cell_of((i % stride) as i64, (i / stride) as i64);
                        let first = match (i32::try_from(c), i32::try_from(r)) {
                            (Ok(c), Ok(r)) => run.cells.first(c, r),
                            _ => 0,
                        };
                        run.start(first)
                    })
                    .collect();
                let mut surface = vec![0_u8; stride * h as usize * 4];
                if let Some(beneath) = &run.beneath {
                    add_sets(&mut surface, beneath, &tile, w, h)?;
                }
                for &p in &run.own {
                    let t = tile(p.key)?;
                    for (x, y, tx, ty) in covered(p, t, w, h) {
                        let i = y * stride + x;
                        if starts[i].0 {
                            over(&mut surface[i * 4..][..4], texel(t, tx, ty));
                        }
                    }
                }
                for (j, contribution) in run.wet.iter().enumerate() {
                    let overlay = overlay_of(contribution.overlay, wet, w, h)?;
                    let colour = tint(contribution, overlay)?;
                    let samples = overlay.reference_samples()?;
                    let erase = contribution.mode == Mode::Remove;
                    for (i, s) in samples.iter().enumerate() {
                        if (j as u32) < starts[i].1 {
                            continue;
                        }
                        // The mean of the samples, unrounded, as the shader takes it.
                        let cov = s.iter().map(|v| f32::from(*v) / 255.0).sum::<f32>() * 0.125;
                        let px = &mut surface[i * 4..][..4];
                        if erase {
                            for v in px.iter_mut() {
                                *v = ((f32::from(*v) / 255.0 * (1.0 - cov)).clamp(0.0, 1.0) * 255.0).round() as u8;
                            }
                        } else {
                            over(px, colour.map(|c| c * cov));
                        }
                    }
                }
                draw_surface(&mut out, &surface, run.masked, run.opacity);
            }
            Run::Consequence(run) => {
                let mut surface = vec![0_u8; stride * h as usize * 4];
                add_sets(&mut surface, run, &tile, w, h)?;
                draw_surface(&mut out, &surface, run.masked, 1.0);
            }
        }
    }
    Pixels::new(w, h, out).map_err(|_| GpuError::Readback { detail: "the reference raster does not match its frame".into() })
}

/// `run`'s sets added into `surface` (`w` pixels a row), each tile times its set's weight, as the
/// GPU adds them.
fn add_sets<'a>(surface: &mut [u8], run: &ConsequenceRun, tile: &impl Fn(TileKey) -> Result<&'a Pixels, GpuError>, w: u32, h: u32) -> Result<(), GpuError> {
    let stride = w as usize;
    for (p, weight) in run.weighted() {
        let t = tile(p.key)?;
        for (x, y, tx, ty) in covered(p, t, w, h) {
            let px = &mut surface[(y * stride + x) * 4..][..4];
            let at = (ty * t.width() as usize + tx) * 4;
            let src: [f32; 4] = std::array::from_fn(|i| f32::from(t.rgba()[at + i]) / 255.0);
            for k in 0..4 {
                px[k] = ((f32::from(px[k]) / 255.0 + src[k] * weight).clamp(0.0, 1.0) * 255.0).round() as u8;
            }
        }
    }
    Ok(())
}
