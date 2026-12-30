//! Land strokes (Land-rough) on the vector side, with the worker-computed rough tail (P1-C2;
//! `brush::region::tail`), so the owner's feel review of CONCEPT §9 item 2 runs on it.
//!
//! **Live.** Each frame the stroke's chain (its stable vertices and its provisional tail) goes to
//! the [`TailThread`] as a new revision; the thread takes the newest revision whenever it is free
//! (older ones queued behind it are skipped), computes the speculative outline's validated rough
//! edge ([`TailWorker`]) and sends it back. Each frame the UI shows the newest result at or below
//! its revision ([`TailBoard`]) with the smooth tip over it ([`Tip`]), filled by `gpu`'s region
//! pass; no boolean runs on the UI thread. A frame notes its lag: how many revisions, and how many
//! milliseconds, the rough edge shown is behind the frame.
//!
//! **Land edge v2** ([`LandWet::Joined`]; R3.8, D63): rough to the pen, validated behind it. The
//! worker runs as above; each frame the UI also computes the speculative outline and has the GPU
//! displace it, and draws it near the pen (the zone, `brush::region::tail::Join`: the chain the
//! result shown has not validated, hulls grown by `ρ_c`), with the result's validated edge by
//! exact area behind it (`gpu::WetOverlay::encode_land`). No smooth tip: the edge is rough right
//! up to the pen, and the validated edge replaces the displaced one as soon as its result comes.
//!
//! **The comparison** ([`LandWet::Displaced`]): the speculative outline computed on the UI thread
//! and its edge displaced on the GPU before validation (P1-G2b), as P1-G4 measured it. The window
//! switches between land edge v2 and it with a key and calls them A and B only, in an order drawn
//! at random when the rig starts (the recording and the trace record which is which), so the
//! review is blind. [`LandWet::Worker`] (the smooth tip, P1-C2) is no longer in the A/B (D63);
//! replay still draws it, and recordings that name it still read.
//!
//! **Drying.** At pen-up the thread is sent the finished chain, and its last result (no tip)
//! replaces the smooth tip while the stroke dries; the drying thread applies the ribbon to the land
//! (`brush::region::apply_ribbon`) and derives the land's rough edge (`derive`); the canvas tiles
//! draw the land under the marks. The land's rough edge is derived at full detail
//! (`Lod::FULL`), the same on both sides at every zoom. A land stroke begins only once the land
//! stroke before it has dried, since it is painted over that land.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread::JoinHandle;
use std::time::Instant;

use fantasymapcraft_base::{Limits, ObjectId};
use fantasymapcraft_brush::{BodyBudget, ChainVertex, Evaluator};
use fantasymapcraft_brush_model::recipe::Kind;
use fantasymapcraft_brush_model::{Mode, Outline, Owner, Recipe};
use fantasymapcraft_geom::MultiPolygon;
use fantasymapcraft_gpu::{Gpu, LandFrame, RegionReport, WetOverlay};
use fantasymapcraft_region::tail::{Join, Offer, TailBoard, TailResult, TailSetup, TailWorker, Tip};
use fantasymapcraft_region::{Detailed, EdgeBudget, EdgeFactors, EdgeGeometry, EdgeStyle, Lod, Speculative, edge_geometry};
use serde::{Deserialize, Serialize};

use crate::say;

/// The level of detail land's edge is derived at, wet and dry.
pub const LAND_LOD: Lod = Lod::FULL;

/// How a land stroke is drawn wet (in a recording: `worker`, `displaced`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LandWet {
    /// The worker's validated rough edge behind a smooth tip (P1-C2).
    Worker,
    /// The edge displaced on the GPU before validation (P1-G2b), for comparison.
    Displaced,
    /// Land edge v2: displaced near the pen, the worker's validated edge behind it.
    Joined,
}

impl LandWet {
    pub fn name(self) -> &'static str {
        match self {
            LandWet::Worker => "worker",
            LandWet::Displaced => "displaced",
            LandWet::Joined => "joined",
        }
    }

    /// Whether strokes drawn this way take the worker's results (and have a lag).
    pub fn uses_worker(self) -> bool {
        matches!(self, LandWet::Worker | LandWet::Joined)
    }
}

/// Whether `recipe` paints land.
pub fn is_land(recipe: &Recipe) -> bool {
    recipe.kind == Kind::Region
}

/// The land after a stroke dried: its stored outline, every owner's edge style, its rough region,
/// and the same edge as the result a land stroke starts from (computed on the drying thread, so a
/// pen-down derives nothing on the UI thread).
#[derive(Clone, Debug)]
pub struct LandAfter {
    pub outline: Outline,
    pub styles: BTreeMap<Owner, EdgeStyle>,
    pub region: Arc<MultiPolygon>,
    pub base: Arc<TailResult>,
    /// The coast's water line (`brush::water_line` of `region`): empty until the drier derives it.
    pub water: Arc<MultiPolygon>,
    /// Why the water line could not be built, when it could not (the coast is drawn without it).
    pub water_refused: Option<String>,
}

impl LandAfter {
    /// No land.
    pub fn empty() -> LandAfter {
        let detailed = Detailed::default();
        LandAfter {
            outline: Outline::empty(),
            styles: BTreeMap::new(),
            region: Arc::new(MultiPolygon::empty()),
            base: Arc::new(TailResult::base(Outline::empty(), detailed)),
            water: Arc::new(MultiPolygon::empty()),
            water_refused: None,
        }
    }

    /// The land of `outline` with `styles`, its edge `detailed` (derived at [`LAND_LOD`]).
    pub fn of(outline: Outline, styles: BTreeMap<Owner, EdgeStyle>, detailed: Detailed) -> LandAfter {
        let region = Arc::new(detailed.region_in(None));
        LandAfter {
            base: Arc::new(TailResult::base(outline.clone(), detailed)),
            outline,
            styles,
            region,
            water: Arc::new(MultiPolygon::empty()),
            water_refused: None,
        }
    }
}

/// What the worker needs for one stroke.
pub struct Begin {
    pub stroke: u64,
    pub committed: Outline,
    pub owner: ObjectId,
    pub mode: Mode,
    pub recipe: Recipe,
    pub evaluator: Evaluator,
    pub styles: BTreeMap<Owner, EdgeStyle>,
    /// Whether results are calmed near the pen (the smooth-tip variant only).
    pub calm: bool,
}

enum Msg {
    Begin(Box<Begin>),
    Frame { stroke: u64, revision: u64, stable: Arc<Vec<ChainVertex>>, tail: Vec<ChainVertex> },
}

/// A result from the thread.
pub struct TailDone {
    pub stroke: u64,
    pub revision: u64,
    pub result: Result<TailResult, String>,
    pub compute_ms: f64,
}

/// The worker thread (see the [module](self) docs).
pub struct TailThread {
    tx: Option<Sender<Msg>>,
    rx: Receiver<TailDone>,
    thread: Option<JoinHandle<()>>,
}

impl std::fmt::Debug for TailThread {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TailThread").finish_non_exhaustive()
    }
}

fn work(rx: &Receiver<Msg>, tx: &Sender<TailDone>) {
    let mut worker: Option<(u64, TailWorker)> = None;
    while let Ok(first) = rx.recv() {
        // Everything queued: a new stroke replaces the old; only the newest frame is computed.
        let mut frame = None;
        for msg in std::iter::once(first).chain(rx.try_iter()) {
            match msg {
                Msg::Begin(b) => {
                    frame = None;
                    let Begin { stroke, committed, owner, mode, recipe, evaluator, styles, calm } = *b;
                    let setup = TailSetup {
                        committed,
                        owner,
                        mode,
                        recipe: &recipe,
                        evaluator: &evaluator,
                        styles: styles.into(),
                        lod: LAND_LOD,
                        limits: Limits::default(),
                        body: BodyBudget::of(&recipe.budget),
                        edge: EdgeBudget::default(),
                    };
                    match TailWorker::new(setup) {
                        Ok(w) => worker = Some((stroke, if calm { w } else { w.without_calm() })),
                        Err(e) => {
                            worker = None;
                            if tx.send(TailDone { stroke, revision: 0, result: Err(say(&e)), compute_ms: 0.0 }).is_err() {
                                return;
                            }
                        }
                    }
                }
                Msg::Frame { stroke, revision, stable, tail } => frame = Some((stroke, revision, stable, tail)),
            }
        }
        let Some((stroke, revision, stable, tail)) = frame else { continue };
        let Some((current, w)) = worker.as_mut() else { continue };
        if *current != stroke {
            continue;
        }
        let t = Instant::now();
        let result = w.compute(revision, &stable, &tail).map_err(|e| say(&e));
        let compute_ms = t.elapsed().as_secs_f64() * 1000.0;
        if tx.send(TailDone { stroke, revision, result, compute_ms }).is_err() {
            return;
        }
    }
}

impl TailThread {
    pub fn spawn() -> Result<TailThread, String> {
        let (tx, jobs) = channel::<Msg>();
        let (done, rx) = channel::<TailDone>();
        let thread = std::thread::Builder::new()
            .name("feelrig-land-tail".into())
            .spawn(move || work(&jobs, &done))
            .map_err(|e| format!("the land tail thread could not start: {e}"))?;
        Ok(TailThread { tx: Some(tx), rx, thread: Some(thread) })
    }

    fn send(&self, msg: Msg) -> Result<(), String> {
        if self.tx.as_ref().is_some_and(|t| t.send(msg).is_ok()) { Ok(()) } else { Err("the land tail thread has stopped".into()) }
    }

    /// The results so far, waiting up to `wait` for one when given.
    fn take(&self, wait: Option<std::time::Duration>) -> Vec<TailDone> {
        let mut out: Vec<TailDone> = Vec::new();
        if let Some(d) = wait
            && let Ok(first) = self.rx.recv_timeout(d)
        {
            out.push(first);
        }
        out.extend(self.rx.try_iter());
        out
    }
}

impl Drop for TailThread {
    fn drop(&mut self) {
        self.tx = None;
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// One frame's lag: revisions behind, and milliseconds since the revision shown was displayed.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct TailLag {
    pub frames: u64,
    pub ms: f64,
    /// The compute time of the newest result taken this frame, if one came.
    pub compute_ms: Option<f64>,
    /// Land edge v2: the edge near the pen is drawn without the shown result's validation (its
    /// factors did not fit the GPU), so it may step where it meets the validated edge.
    pub unfactored: bool,
    /// Land edge v2: capsules of the zone counted as changing the land unclassified, past the
    /// zone's work budget (`brush::region::tail::MAX_ZONE_WORK`).
    pub zone_unchecked: usize,
    /// The edge drawn undisplaced, past the GPU's work bound (said once on the status line).
    pub undisplaced: bool,
}

/// A land stroke while it is drawn and until its last result is shown (see the [module](self) docs).
pub struct LandLive {
    stroke: u64,
    variant: LandWet,
    tip: Tip,
    /// Land edge v2's join, and the frame's speculative outline the UI computed last.
    join: Join,
    outline: Outline,
    /// The factors of the result last drawn (its validation, carried by the displaced edge), by revision.
    factors: Option<(u64, EdgeFactors)>,
    /// Whether the frame last drawn showed the edge near the pen without them, and whether the
    /// stroke has said so.
    unfactored: bool,
    told_unfactored: bool,
    /// The last zone's capsules counted as changing past its work budget.
    zone_unchecked: usize,
    board: TailBoard<Arc<TailResult>>,
    /// When each revision was displayed, from revision 1.
    shown_at: Vec<Instant>,
    /// The displaced variant's speculative outline and the styles.
    speculative: Speculative,
    styles: BTreeMap<Owner, EdgeStyle>,
    /// The chain of the last frame drawn: its stable vertices and its tail.
    last: (Arc<Vec<ChainVertex>>, Vec<ChainVertex>),
    /// The revision of the finished chain, once sent.
    finished: Option<u64>,
    /// Whether the last result (no tip) has been drawn.
    pub settled: bool,
    /// Whether the overlay holds the whole land as last drawn (fix round 6: it then takes the land
    /// tiles' place; after a failed draw the land tiles show instead).
    pub drew: bool,
    /// Whether a draw was refused (fix round 7): said once, and the stroke draws no more; its
    /// overlay drops out of the frame and the land tiles show until it has dried.
    failed: bool,
    /// For tests: the draws allowed before one is refused.
    pub fail_after: Option<u64>,
    /// Whether the edge was drawn undisplaced (past the GPU's work bound), and whether that was said.
    undisplaced: bool,
    told_undisplaced: bool,
    /// The revision of the result last drawn.
    drawn: u64,
    pub messages: Vec<String>,
}

impl std::fmt::Debug for LandLive {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LandLive").field("stroke", &self.stroke).field("variant", &self.variant).finish_non_exhaustive()
    }
}

impl LandLive {
    /// Pen-down of land stroke `stroke` over `land`, made at `draw_scale` (its first sample's),
    /// drawn wet as `variant`; the worker is told.
    pub fn begin(
        thread: &TailThread,
        stroke: u64,
        land: &LandAfter,
        recipe: &Recipe,
        evaluator: &Evaluator,
        draw_scale: f64,
        variant: LandWet,
    ) -> Result<LandLive, String> {
        let owner = ObjectId::from_raw(stroke).ok_or("no stroke id")?;
        let mut styles = land.styles.clone();
        // The rig's ribbons have seed 0 and no override (`StrokeCore::finish`).
        styles.insert(Owner::Entry(owner), EdgeStyle::of(recipe, fantasymapcraft_base::Seed(0), draw_scale, &Default::default()).map_err(|e| say(&e))?);
        let limits = Limits::default();
        let budget = BodyBudget::of(&recipe.budget);
        let speculative = Speculative::new(land.outline.clone(), owner, Mode::Add, recipe, evaluator, &limits, budget).map_err(|e| say(&e))?;
        let join = Join::new(evaluator, &styles, &land.outline, Mode::Add, &limits, budget);
        if variant.uses_worker() {
            thread.send(Msg::Begin(Box::new(Begin {
                stroke,
                committed: land.outline.clone(),
                owner,
                mode: Mode::Add,
                recipe: recipe.clone(),
                evaluator: evaluator.clone(),
                styles: styles.clone(),
                calm: variant == LandWet::Worker,
            })))?;
        }
        Ok(LandLive {
            stroke,
            variant,
            tip: Tip::new(owner, Mode::Add, evaluator, &limits, budget),
            join,
            outline: land.outline.clone(),
            factors: None,
            unfactored: false,
            told_unfactored: false,
            zone_unchecked: 0,
            board: TailBoard::with_base(Arc::clone(&land.base)),
            shown_at: Vec::new(),
            speculative,
            styles,
            last: (Arc::new(Vec::new()), Vec::new()),
            finished: None,
            settled: false,
            drew: false,
            failed: false,
            fail_after: None,
            undisplaced: false,
            told_undisplaced: false,
            drawn: 0,
            messages: Vec::new(),
        })
    }

    pub fn variant(&self) -> LandWet {
        self.variant
    }

    /// Results from the thread for this stroke offered to the board; the compute time of the
    /// newest one.
    fn take(&mut self, thread: &TailThread, wait: Option<std::time::Duration>) -> Option<f64> {
        let mut newest = None;
        for d in thread.take(wait) {
            if d.stroke != self.stroke {
                continue;
            }
            match d.result {
                Ok(r) => {
                    if self.board.offer(d.revision, Arc::new(r)) == Offer::Kept {
                        newest = Some(d.compute_ms);
                    }
                }
                Err(e) => self.messages.push(format!("The land's rough edge could not be computed while painting: {e}")),
            }
        }
        newest
    }

    /// One frame: the chain (`stable` vertices and `tail`) sent as the next revision, the newest
    /// result at or below it drawn with the smooth tip into `overlay`; the frame's lag.
    pub fn frame(
        &mut self,
        gpu: &Gpu,
        thread: &TailThread,
        overlay: &mut WetOverlay,
        stable: &[ChainVertex],
        tail: Vec<ChainVertex>,
    ) -> Result<TailLag, String> {
        self.shown_at.push(Instant::now());
        let revision = self.shown_at.len() as u64;
        let stable = Arc::new(stable.to_vec());
        self.last = (Arc::clone(&stable), tail.clone());
        match self.variant {
            LandWet::Worker | LandWet::Joined => {
                thread.send(Msg::Frame { stroke: self.stroke, revision, stable: Arc::clone(&stable), tail: tail.clone() })?;
                if self.variant == LandWet::Joined {
                    self.outline = self.speculative.frame(&stable, &tail).map_err(|e| say(&e))?.applied.outline;
                }
                let compute_ms = self.take(thread, None);
                let lag = self.draw(gpu, overlay, revision)?;
                Ok(TailLag { compute_ms, ..lag })
            }
            LandWet::Displaced => {
                let t = Instant::now();
                let frame = self.speculative.frame(&stable, &tail).map_err(|e| say(&e))?;
                let geometry = edge_geometry(&frame.applied.outline, &self.styles, LAND_LOD, &EdgeBudget::default()).map_err(|e| say(&e))?;
                self.publish(|| overlay.update_region(gpu, &geometry))?;
                Ok(TailLag { compute_ms: Some(t.elapsed().as_secs_f64() * 1000.0), undisplaced: self.undisplaced, ..TailLag::default() })
            }
        }
    }

    /// One draw of the land into the overlay (fix round 7): none after a refused one; a refusal
    /// marks the overlay as not drawn (it drops out of the frame, the land tiles show) and is said
    /// by the caller; an edge drawn undisplaced, past the GPU's work bound, is said once and noted
    /// on the frame. `None` when no draw was made.
    fn publish(&mut self, draw: impl FnOnce() -> Result<RegionReport, fantasymapcraft_gpu::GpuError>) -> Result<Option<RegionReport>, String> {
        if self.failed {
            return Ok(None);
        }
        self.drew = false;
        if let Some(n) = self.fail_after.as_mut() {
            if *n == 0 {
                self.failed = true;
                return Err("the land's overlay refused the frame (a test's refusal)".into());
            }
            *n -= 1;
        }
        let report = draw().map_err(|e| {
            self.failed = true;
            say(&e)
        })?;
        self.drew = true;
        self.undisplaced = !report.displaced;
        if self.undisplaced && !self.told_undisplaced {
            self.told_undisplaced = true;
            self.messages.push(
                "The land's wet edge is drawn without its roughness (the land is past the GPU's work bound for it); it shows rough once the stroke dries."
                    .into(),
            );
        }
        Ok(Some(report))
    }

    fn draw(&mut self, gpu: &Gpu, overlay: &mut WetOverlay, revision: u64) -> Result<TailLag, String> {
        let (shown, result) = self.board.show(revision).map(|(r, t)| (r, Arc::clone(t))).ok_or("no land result to show")?;
        let (stable, tail) = (Arc::clone(&self.last.0), self.last.1.clone());
        if self.variant == LandWet::Joined {
            let zone = self.join.zone(&result, &stable, &tail).map_err(|e| say(&e))?;
            self.zone_unchecked = zone.unchecked;
            // With no zone the displaced edge is not shown: nothing to displace.
            let source = if zone.region.is_empty() { Outline::empty() } else { self.outline.clone() };
            let displaced: EdgeGeometry = edge_geometry(&source, &self.styles, LAND_LOD, &EdgeBudget::default()).map_err(|e| say(&e))?;
            let validated = result.region();
            if self.factors.as_ref().is_none_or(|(r, _)| *r != shown) {
                self.factors = Some((shown, result.detailed.factors()));
            }
            // A clone (its tables are shared): the draw below borrows `self`.
            let held = self.factors.clone();
            let factors = held.as_ref().map(|(r, f)| (*r, f));
            let Some(report) =
                self.publish(|| overlay.update_land(gpu, &LandFrame { displaced: &displaced, validated: &validated, zone: &zone.region, factors }))?
            else {
                return Ok(self.lag(revision, shown));
            };
            // Review of #73, finding 3: the fallback is said, not silent.
            self.unfactored = !zone.region.is_empty() && report.displaced && !report.factored;
            if self.unfactored && !self.told_unfactored {
                self.told_unfactored = true;
                self.messages.push(
                    "The land's edge near the pen is drawn without the checks already done behind it (too many to hand the GPU), so it may step where it meets the checked edge until the stroke dries."
                        .into(),
                );
            }
        } else {
            let geometry = self.tip.fill(&result, &stable, &tail).map_err(|e| say(&e))?;
            self.publish(|| overlay.update_region(gpu, &geometry))?;
        }
        self.drawn = shown;
        Ok(self.lag(revision, shown))
    }

    /// The lag of a frame of revision `revision` showing the result of `shown`: none when they are
    /// the same, else the revisions between and the time since `shown` was displayed.
    fn lag(&self, revision: u64, shown: u64) -> TailLag {
        if shown >= revision {
            return TailLag { unfactored: self.unfactored, zone_unchecked: self.zone_unchecked, undisplaced: self.undisplaced, ..TailLag::default() };
        }
        let since = shown.checked_sub(1).and_then(|i| self.shown_at.get(i as usize)).or(self.shown_at.first());
        TailLag {
            frames: revision - shown,
            ms: since.map_or(0.0, |t| t.elapsed().as_secs_f64() * 1000.0),
            compute_ms: None,
            unfactored: self.unfactored,
            zone_unchecked: self.zone_unchecked,
            undisplaced: self.undisplaced,
        }
    }

    /// A frame without input (the pen held still): the results that came are taken, the newest at
    /// or below the current revision drawn if it is newer than the one drawn, and the frame's lag
    /// noted. The revision does not change. `None` for the displaced variant, which has no lag.
    pub fn refresh(&mut self, gpu: &Gpu, thread: &TailThread, overlay: &mut WetOverlay) -> Result<Option<TailLag>, String> {
        if !self.variant.uses_worker() || self.finished.is_some() {
            return Ok(None);
        }
        let revision = self.shown_at.len() as u64;
        let compute_ms = self.take(thread, None);
        let shown = self.board.show(revision).map_or(0, |(r, _)| r);
        let lag = if shown != self.drawn { self.draw(gpu, overlay, revision)? } else { self.lag(revision, shown) };
        Ok(Some(TailLag { compute_ms, ..lag }))
    }

    /// Pen-up: the finished chain (`stable`, every vertex) sent as the last revision; until its
    /// result comes, the overlay keeps the last frame's.
    pub fn finish(&mut self, gpu: &Gpu, thread: &TailThread, overlay: &mut WetOverlay, stable: &[ChainVertex]) -> Result<(), String> {
        match self.variant {
            LandWet::Worker | LandWet::Joined => {
                self.shown_at.push(Instant::now());
                let revision = self.shown_at.len() as u64;
                self.finished = Some(revision);
                self.last = (Arc::new(stable.to_vec()), Vec::new());
                thread.send(Msg::Frame { stroke: self.stroke, revision, stable: Arc::clone(&self.last.0), tail: Vec::new() })
            }
            LandWet::Displaced => {
                let frame = self.speculative.frame(stable, &[]).map_err(|e| say(&e))?;
                let geometry = edge_geometry(&frame.applied.outline, &self.styles, LAND_LOD, &EdgeBudget::default()).map_err(|e| say(&e))?;
                self.settled = true;
                self.publish(|| overlay.update_region(gpu, &geometry))?;
                Ok(())
            }
        }
    }

    /// While the stroke dries: draws its last result once it comes (waiting up to `wait`).
    pub fn poll(&mut self, gpu: &Gpu, thread: &TailThread, overlay: &mut WetOverlay, wait: Option<std::time::Duration>) -> Result<(), String> {
        let Some(last) = self.finished.filter(|_| !self.settled) else { return Ok(()) };
        if self.failed {
            // A refused draw was said once; the land tiles show until the stroke has dried.
            self.settled = true;
            return Ok(());
        }
        self.take(thread, wait);
        if self.board.show(last).is_some_and(|(r, _)| r == last) {
            self.settled = true;
            self.draw(gpu, overlay, last)?;
        }
        Ok(())
    }
}
