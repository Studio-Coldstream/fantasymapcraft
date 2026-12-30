//! The vector side: the live stroke in `gpu`'s wet overlay, drying into real vectors.
//!
//! **Live.** Each frame the stroke's chain goes to a [`WetOverlay`] (stable segments drawn once, the
//! tail and the predicted tip redrawn), composited as a target run over the canvas's tiles. A
//! frame with more new segments than the overlay draws in one update (a stall's backlog) is handed
//! over in bounded chunks of stable segments, then the tail; a tail alone over the budget is drawn
//! as far as the budget reaches for that frame. So the overlay never refuses a frame for its size,
//! and every sample the Hand took dries.
//!
//! **Drying.** At pen-up the overlay is drawn from the finished chain and kept; the ribbon goes to
//! the [`Drier`] thread for its dry body (`brush::ribbon_body`). When the body is back, the canvas
//! version moves on and the visible tiles it meets are drawn again (by `render`, on the thread)
//! from every committed body. **The handoff is per tile** (architecture §5.3): answers are kept on
//! the CPU, staged, and shown as they come; a tile shows a stroke dry once it is published (drawn
//! and uploaded) at a version that includes its body, and from that frame on the stroke's wet
//! contribution is left out there. So a stroke is drawn once in every tile, never wet over its own
//! dry tile, never missing. Every overlay whose stroke all its visible tiles show is dropped.
//! **Capacity**: a staged tile takes no atlas slot; at the handoff every staged tile's old slot is
//! freed before any new one is taken, so the atlas holds only the tiles shown, at most one per visible
//! tile (more for the water line while a new set fades in: one set more per retarget, at most
//! `gpu::MAX_SETS`). A tile the atlas cannot take (a view
//! with more inked tiles than slots) is shown empty, and the status line says so: the handoff never
//! waits on it. An answer that failed to draw is staged as empty too, with a message. At most
//! [`MAX_DRYING`] strokes wait to dry; the next gesture waits for one of them (`crate::live`).
//!
//! **The frame** (architecture §5.3, ordered runs), bottom first: the coast's water line, the land,
//! the marks. A layer with a pending stroke is a target run: its tiles are its own tiles, each
//! stroke's overlay a wet contribution in admission order, and each tile takes only the
//! contributions its tile does not show dry yet; a land overlay holds the whole land, so a land
//! tile that takes it starts from it. Otherwise the layer is a static run of its tiles. The water
//! line is published as one set per revision of the land: once every visible tile has come back,
//! all are uploaded beside the set shown and published together, or, if the atlas cannot take
//! them all, not at all (the set shown stays whole, said). The new set cross-fades in over the
//! picture shown (`T_form`; the first from transparent; one arriving mid-fade starts again from the
//! picture displayed), as a consequence run while the land is pending or the fade runs. A pan keeps
//! the fade; a zoom drops the old zoom's sets and fades the new zoom's in from transparent.
//!
//! **Tiles.** One state per visible tile of the current zoom: the version last asked for, the
//! version shown and a staged answer. An answer older than the last request for its tile is
//! dropped (a newer one is on its way), so an undone stroke never comes back for a frame. Panning
//! keeps the tiles of the same zoom; a zoom draws them all again; tiles that leave the view are
//! dropped.
//!
//! **History.** The committed strokes in order. Undo removes the last (withdrawing it if it is
//! still drying: its overlay goes at once) and draws the tiles its body met again from the rest;
//! redo puts it back. A stroke undone before its body came back gets it later, wherever it is.

use std::collections::BTreeMap;
use std::sync::Arc;

use fantasymapcraft_base::{Mu, ObjectId};
use fantasymapcraft_brush::Chain;
use fantasymapcraft_brush_model::{Mode, Recipe, Ribbon};
use fantasymapcraft_derive::{Pixels, RunKind};
use fantasymapcraft_geom::{GridRect, MultiPolygon};
use fantasymapcraft_gpu::{
    Cells, Compositor, ConsequenceRun, Fade, Frame, Gpu, MAX_SEGMENTS_PER_FRAME, Placed, Run, SetTile, StaticRun, TargetRun, TileAtlas, TileKey, Wet,
    WetOverlay,
};

use crate::drier::{Done, DrawnTiles, Drier, Job, TileLayer};
use crate::land::{LandAfter, LandLive, LandWet, TailLag, TailThread};
use crate::stroke::{Finished, Step, StrokeCore};
use crate::view::{MapRect, View};
use crate::{Colours, Water, say};

/// The most strokes that wait to dry, each with its overlay.
pub const MAX_DRYING: usize = 4;

/// The ids of the canvas's two pending targets in a frame: the land (one region) and the marks
/// (one mark group). Overlays are named by their own ids, from 1 up.
const LAND_TARGET: u64 = 1 << 62;
const MARKS_TARGET: u64 = (1 << 62) + 1;

fn target(raw: u64) -> Result<ObjectId, String> {
    ObjectId::from_raw(raw).ok_or_else(|| "no target id".into())
}

/// What the canvas tiles draw: the land's region and its colour (none without land), then the
/// marks' bodies in order.
pub type Layers = (Option<(Arc<MultiPolygon>, [u8; 4])>, Vec<Arc<MultiPolygon>>);

/// A committed stroke.
#[derive(Debug)]
struct Committed {
    id: u64,
    ribbon: Ribbon,
    /// A mark's dry body, or the land's rough region after a land stroke; `None` while drying.
    body: Option<Arc<MultiPolygon>>,
    /// A land stroke: the land after it, once dried.
    land: Option<Option<Arc<LandAfter>>>,
}

impl Committed {
    fn bounds(&self) -> Option<GridRect> {
        self.body.as_ref().and_then(|b| b.bounds())
    }
}

/// A stroke whose overlay is still shown.
#[derive(Debug)]
struct Drying {
    id: u64,
    overlay: WetOverlay,
    /// The canvas version that first included its body.
    included: Option<u64>,
    /// A land stroke's worker tail, until its last result is drawn.
    land: Option<LandLive>,
    /// A land overlay kept because the land tiles after it could not all be published (an atlas
    /// full, a tile that failed to draw): it goes on drawing the land in their place, said once,
    /// and no longer holds back the next land stroke (fix round 7).
    kept: bool,
}

#[derive(Debug, Default)]
struct TileState {
    key: Option<TileKey>,
    shown: u64,
    asked: u64,
    /// An answer not shown yet, kept on the CPU: its version and pixels (`None`: empty).
    staged: Option<(u64, Option<Pixels>)>,
    /// Whether the staged answer was drawn (a tile that failed to draw is staged empty).
    staged_ok: bool,
    /// Whether the tile shown was published as drawn: drawn and uploaded (fix round 7; a tile
    /// shown empty for a failure is not).
    ok: bool,
}

impl TileState {
    /// Whether the tile is still waiting for the answer to its last request.
    fn waiting(&self) -> bool {
        self.asked > self.shown && self.staged.as_ref().is_none_or(|(v, _)| *v < self.asked)
    }
}

/// The new segments one overlay update may draw, with room for a tap and the predicted tip.
const OVERLAY_BUDGET: usize = MAX_SEGMENTS_PER_FRAME as usize - 2;

/// Hands `chain` to `overlay` in updates of at most [`OVERLAY_BUDGET`] new segments: chunks of the
/// stable segments not drawn yet (`drawn` of them are), then the tail with the predicted tip; a tail
/// alone over the budget is drawn as far as the budget reaches, without the tip.
fn feed_overlay(gpu: &Gpu, overlay: &mut WetOverlay, drawn: &mut usize, chain: &Chain, tolerance: Mu, predicted: Option<[f64; 2]>) -> Result<(), String> {
    let total = chain.vertices.len().saturating_sub(1);
    let stable = chain.stable_segments.min(total);
    let part = |end: usize, stable_segments: usize| Chain { vertices: chain.vertices.get(..=end).unwrap_or_default().to_vec(), stable_segments };
    while stable > *drawn && total - *drawn > OVERLAY_BUDGET {
        let k = (*drawn + OVERLAY_BUDGET).min(stable);
        overlay.update(gpu, &part(k, k), tolerance, None).map_err(|e| say(&e))?;
        *drawn = k;
    }
    if total - *drawn > OVERLAY_BUDGET {
        // Only the tail is left, and it is over the budget on its own: this frame shows its start.
        overlay.update(gpu, &part(*drawn + OVERLAY_BUDGET, stable), tolerance, None).map_err(|e| say(&e))?;
    } else {
        overlay.update(gpu, chain, tolerance, predicted).map_err(|e| say(&e))?;
        *drawn = stable;
    }
    Ok(())
}

/// What the vector side holds (see the [module](self) docs).
#[derive(Debug)]
pub struct VectorSide {
    strokes: Vec<Committed>,
    redo: Vec<Committed>,
    version: u64,
    /// The canvas's tiles, by layer: the land, then the marks (fix round 6).
    tiles: BTreeMap<(TileLayer, (i32, i32)), TileState>,
    tiles_q: u32,
    next_surface: u32,
    atlas: TileAtlas,
    compositor: Compositor,
    pool: Vec<WetOverlay>,
    active: Option<WetOverlay>,
    /// The live stroke's stable segments handed to its overlay.
    drawn: usize,
    drying: Vec<Drying>,
    drier: Drier,
    next_overlay: u64,
    /// The worker of land strokes' rough tails.
    tail: TailThread,
    /// The open stroke is land, drawn wet this way; its tail once its first sample came.
    live_land: Option<(LandWet, Option<LandLive>)>,
    /// Messages for the status line, oldest first.
    pub messages: Vec<String>,
    /// The most corners a land result's factors may have on the GPU (lower only in tests).
    pub factor_cap: usize,
    /// For tests: a land stroke's overlay draws this many times, then refuses.
    pub land_fail_after: Option<u64>,
    /// The water line's style and ink.
    water: Water,
    /// The water line's sets fading out, by cell, oldest first, while a new one fades in (one for
    /// each of the fade's outgoing weights).
    water_out: Vec<Vec<SetTile>>,
    /// A zoom came mid-fade: the new zoom's set fades in from transparent when it comes.
    water_refade: bool,
    /// A water set the atlas could not take, said once: its version and the free slots then (it
    /// is tried again once there are more).
    water_refused: Option<(u64, u32)>,
    /// The canvas version of the water set shown, and the version the land last changed at.
    water_shown: u64,
    water_changed: u64,
    fade: Fade,
    /// A new water set was shown: its fade starts at the next frame.
    fade_due: bool,
    /// The time of the last frame, in milliseconds.
    last_now: f64,
}

impl VectorSide {
    /// The vector side, its canvas tiles in an atlas of `slots` tiles, the coast's water line drawn
    /// as `water` and faded in over `form_ms` milliseconds.
    pub fn new(gpu: &Gpu, format: wgpu::TextureFormat, slots: u32, water: Water, form_ms: f64) -> Result<VectorSide, String> {
        Ok(VectorSide {
            strokes: Vec::new(),
            redo: Vec::new(),
            version: 0,
            tiles: BTreeMap::new(),
            tiles_q: 0,
            next_surface: 1,
            atlas: TileAtlas::new(gpu, slots).map_err(|e| say(&e))?,
            compositor: Compositor::new(gpu, format).map_err(|e| say(&e))?,
            pool: Vec::new(),
            active: None,
            drawn: 0,
            drying: Vec::new(),
            drier: Drier::spawn()?,
            next_overlay: 1,
            tail: TailThread::spawn()?,
            live_land: None,
            messages: Vec::new(),
            factor_cap: fantasymapcraft_gpu::region::MAX_FACTOR_CORNERS,
            land_fail_after: None,
            water,
            water_out: Vec::new(),
            water_refade: false,
            water_refused: None,
            water_shown: 0,
            water_changed: 0,
            fade: Fade::new(form_ms).map_err(|e| say(&e))?,
            fade_due: false,
            last_now: 0.0,
        })
    }

    /// Strokes waiting to dry.
    pub fn drying(&self) -> usize {
        self.drying.len()
    }

    /// Strokes that can be undone and redone.
    pub fn steps(&self) -> (usize, usize) {
        (self.strokes.len(), self.redo.len())
    }

    /// Jobs the drying thread has not answered yet.
    pub fn pending(&self) -> usize {
        self.drier.pending()
    }

    /// Whether answers from the drying thread are still to come.
    pub fn busy(&self) -> bool {
        // A water tile counts only while the drier owes its answer: a whole set staged but not
        // shown waits for room in the atlas or for the fade (see `animating`), not for a worker.
        let owed = |l: &TileLayer, t: &TileState| if *l == TileLayer::Water { t.waiting() } else { t.asked > t.shown };
        self.drier.pending() > 0 || !self.drying.is_empty() || self.tiles.iter().any(|((l, _), t)| owed(l, t))
    }

    /// Whether a whole water set is staged but held back while the fade has its most sets (not
    /// one the atlas refused, which waits for room).
    fn water_held(&self) -> bool {
        let water = |l: &TileLayer| *l == TileLayer::Water;
        self.water_refused.is_none()
            && !self.tiles.iter().any(|((l, _), s)| water(l) && s.waiting())
            && self.tiles.iter().any(|((l, _), s)| water(l) && s.staged.is_some())
    }

    /// The committed strokes' bodies so far, in order (`None` while drying).
    pub fn bodies(&self) -> Vec<Option<Arc<MultiPolygon>>> {
        self.strokes.iter().map(|s| s.body.clone()).collect()
    }

    pub fn ribbons(&self) -> impl Iterator<Item = &Ribbon> {
        self.strokes.iter().map(|s| &s.ribbon)
    }

    fn overlay(&mut self, gpu: &Gpu, view: &View) -> Result<WetOverlay, String> {
        let wet = view.wet_view()?;
        if let Some(mut o) = self.pool.pop()
            && (o.width(), o.height()) == (view.width, view.height)
        {
            o.clear(gpu).map_err(|e| say(&e))?;
            o.set_view(gpu, wet).map_err(|e| say(&e))?;
            o.set_factor_cap(self.factor_cap);
            return Ok(o);
        }
        let id = ObjectId::from_raw(self.next_overlay).ok_or("no overlay id")?;
        self.next_overlay += 1;
        let mut o = WetOverlay::new(gpu, id, view.width, view.height, wet).map_err(|e| say(&e))?;
        o.set_factor_cap(self.factor_cap);
        Ok(o)
    }

    /// Whether a land stroke is still drying (the next land stroke is painted over its land).
    pub fn land_drying(&self) -> bool {
        // Until its overlay has handed the land to the tiles (fix round 7: two land overlays would
        // both draw the land), unless that overlay is kept for tiles that could not be published.
        self.strokes.iter().any(|s| matches!(s.land, Some(None))) || self.drying.iter().any(|d| d.land.is_some() && !d.kept)
    }

    /// The land as the committed land strokes left it (none before the first).
    pub fn land(&self) -> Arc<LandAfter> {
        self.strokes.iter().rev().find_map(|s| s.land.clone().flatten()).unwrap_or_else(|| Arc::new(LandAfter::empty()))
    }

    /// The committed marks' dry bodies, in order (land strokes left out).
    fn mark_bodies(&self) -> Vec<Arc<MultiPolygon>> {
        self.strokes.iter().filter(|s| s.land.is_none()).filter_map(|s| s.body.clone()).collect()
    }

    /// What the canvas tiles draw: the land's region in its colour, then the marks.
    pub fn layers(&self, land: [u8; 4]) -> Layers {
        let region = Arc::clone(&self.land().region);
        ((!region.is_empty()).then_some((region, land)), self.mark_bodies())
    }

    /// The coast's water line and its style, when there is one.
    pub fn water_line(&self) -> Option<(Arc<MultiPolygon>, Water)> {
        let line = Arc::clone(&self.land().water);
        (!line.is_empty()).then_some((line, self.water))
    }

    /// How long a new water set takes to fade in, in milliseconds (0: at once), from the next
    /// set on (a fade under way keeps its own).
    pub fn set_form_ms(&mut self, form_ms: f64) -> Result<(), String> {
        self.fade.set_form_ms(form_ms).map_err(|e| say(&e))
    }

    /// Whether the canvas is still changing with time though no worker owes an answer: a water
    /// line's fade under way, due to start, its outgoing sets not yet freed, or a set held back
    /// until it ends. The window keeps drawing frames (and polling) while it is shown and this is.
    pub fn animating(&self) -> bool {
        self.fade_due || self.fade.fading(self.last_now) || !self.water_out.is_empty() || self.water_held()
    }

    /// At rest: every fade ended, and a water set held back at the fade's most sets published,
    /// whole, with no fade.
    pub fn settle_water(&mut self, gpu: &Gpu) {
        self.finish_fade();
        self.promote_water(gpu);
        self.finish_fade();
    }

    /// Ends a water line's fade: the new set shown alone, the outgoing sets' slots freed.
    pub fn finish_fade(&mut self) {
        for t in std::mem::take(&mut self.water_out).into_iter().flatten() {
            self.atlas.remove(t.key);
        }
        self.fade.finish();
        self.fade_due = false;
    }

    /// Pen-down: an overlay for the stroke; `land` when it paints land, drawn wet that way.
    pub fn begin(&mut self, gpu: &Gpu, view: &View, land: Option<LandWet>) -> Result<(), String> {
        if self.drying.len() >= MAX_DRYING {
            return Err(format!("{MAX_DRYING} strokes are still drying; the next stroke waits for one of them"));
        }
        if land.is_some() && self.land_drying() {
            return Err("The land is still drying; the next land stroke waits for it.".into());
        }
        let o = self.overlay(gpu, view)?;
        self.active = Some(o);
        self.drawn = 0;
        self.live_land = land.map(|v| (v, None));
        Ok(())
    }

    /// One frame of the live stroke: its chain into the overlay. A land stroke's goes to its
    /// worker tail (`core` is its stroke, `tail` the provisional tail), and the frame's lag is
    /// given back.
    pub fn update(&mut self, gpu: &Gpu, number: u64, core: &StrokeCore, recipe: &Recipe, step: &Step) -> Result<Option<TailLag>, String> {
        let o = self.active.as_mut().ok_or("no stroke is open")?;
        let Some((variant, live)) = self.live_land.as_mut() else {
            feed_overlay(gpu, o, &mut self.drawn, &step.chain, core.tolerance(), step.predicted)?;
            return Ok(None);
        };
        if live.is_none() {
            let land = self.strokes.iter().rev().find_map(|s| s.land.clone().flatten()).unwrap_or_else(|| Arc::new(LandAfter::empty()));
            let mut begun = LandLive::begin(&self.tail, number, &land, recipe, core.evaluator(), core.draw_scale(), *variant)?;
            begun.fail_after = self.land_fail_after;
            *live = Some(begun);
        }
        let live = live.as_mut().ok_or("no land stroke")?;
        let lag = live.frame(gpu, &self.tail, o, core.stable_vertices(), step.tail.clone())?;
        self.messages.append(&mut live.messages);
        Ok(Some(lag))
    }

    /// A frame without input: the open land stroke takes the worker's results, redraws when a newer
    /// one is shown, and notes its lag; its input revision does not change. `None` for a stroke
    /// that is not land, or before its first sample.
    pub fn refresh(&mut self, gpu: &Gpu) -> Result<Option<TailLag>, String> {
        let (Some(o), Some((_, Some(live)))) = (self.active.as_mut(), self.live_land.as_mut()) else { return Ok(None) };
        let lag = live.refresh(gpu, &self.tail, o)?;
        self.messages.append(&mut live.messages);
        Ok(lag)
    }

    /// The open land stroke's wet variant, if the open stroke paints land.
    pub fn live_land(&self) -> Option<LandWet> {
        self.live_land.as_ref().map(|(v, _)| *v)
    }

    /// Esc: the live stroke is dropped.
    pub fn cancel(&mut self) {
        self.live_land = None;
        if let Some(o) = self.active.take() {
            self.pool.push(o);
        }
    }

    /// Pen-up: the finished chain drawn, the stroke committed and sent to dry. A stroke whose
    /// overlay cannot show it still dries (said on the status line), without a wet preview.
    pub fn commit(&mut self, gpu: &Gpu, id: u64, stroke: Finished, recipe: Recipe) -> Result<(), String> {
        let mut o = self.active.take().ok_or("no stroke is open")?;
        let mut land = self.live_land.take().and_then(|(_, l)| l);
        let wet = match land.as_mut() {
            Some(live) => live.finish(gpu, &self.tail, &mut o, &stroke.stable),
            None => feed_overlay(gpu, &mut o, &mut self.drawn, &stroke.chain, stroke.tolerance, None),
        };
        let ribbon = stroke.ribbon;
        let is_land = land.is_some();
        if is_land {
            let before = Box::new((*self.land()).clone());
            self.drier.send(Job::Land { id, ribbon: Box::new(ribbon.clone()), recipe: Box::new(recipe), params: stroke.params, before, water: self.water })?;
        } else {
            self.drier.send(Job::Body { id, ribbon: Box::new(ribbon.clone()), recipe: Box::new(recipe), params: stroke.params })?;
        }
        self.redo.clear();
        self.strokes.push(Committed { id, ribbon, body: None, land: is_land.then_some(None) });
        match wet {
            Ok(()) => self.drying.push(Drying { id, overlay: o, included: None, land, kept: false }),
            Err(e) => {
                self.messages.push(format!("The stroke shows once it has dried: its wet preview could not be drawn ({e})."));
                self.pool.extend(o.clear(gpu).is_ok().then_some(o));
            }
        }
        Ok(())
    }

    /// Asks for `tiles` of `layers` at the current version: those nothing of the layer meets are
    /// empty at once, the rest are drawn on the thread, a job a layer.
    fn ask(&mut self, view: &View, tiles: &[(i32, i32)], colours: &Colours, layers: &[TileLayer]) -> Result<(), String> {
        let (land, bodies) = self.layers(colours.land);
        let water = self.water_line();
        let ink = colours.ink;
        for &layer in layers {
            let (water, land, bodies) = match layer {
                TileLayer::Water => (water.clone(), None, Vec::new()),
                TileLayer::Land => (None, land.clone(), Vec::new()),
                TileLayer::Marks => (None, None, bodies.clone()),
            };
            let mut draw = Vec::new();
            for &(c, r) in tiles {
                let area = crate::view::tile_area(view.quanta_per_px, c, r);
                let state = self.tiles.entry((layer, (c, r))).or_default();
                state.asked = self.version;
                let meets = |b: &MultiPolygon| b.bounds().is_some_and(|x| x.intersects(&area));
                let line = |(l, w): &(Arc<MultiPolygon>, Water)| l.bounds().is_some_and(|b| crate::drier::grown(b, (w.width.0 + 1) / 2 + 1).intersects(&area));
                if water.as_ref().is_some_and(line) || land.as_ref().is_some_and(|(l, _)| meets(l)) || bodies.iter().any(|b| meets(b)) {
                    draw.push((c, r));
                } else {
                    // Empty from this version on, shown with the other tiles' answers.
                    state.staged = Some((self.version, None));
                    state.staged_ok = true;
                }
            }
            if !draw.is_empty() {
                self.drier.send(Job::Tiles { layer, version: self.version, quanta_per_px: view.quanta_per_px, tiles: draw, water, land, bodies, ink })?;
            }
        }
        Ok(())
    }

    /// The view changed (or is set the first time): tiles of another zoom dropped, tiles that left
    /// it dropped, the missing ones asked for, the drying overlays redrawn in it.
    pub fn set_view(&mut self, gpu: &Gpu, view: &View, map: &MapRect, colours: &Colours) -> Result<(), String> {
        if self.tiles_q != view.quanta_per_px {
            // A line shown (or forming) at the old zoom fades in again at the new one, from
            // transparent, when its tiles come: never at full opacity at once.
            let line = self.tiles.iter().any(|((l, _), s)| *l == TileLayer::Water && s.key.is_some());
            self.water_refade |= line || self.fade.fading(self.last_now) || self.fade_due;
            for (_, s) in std::mem::take(&mut self.tiles) {
                if let Some(k) = s.key {
                    self.atlas.remove(k);
                }
            }
            // The outgoing water sets are of the old zoom and cannot be placed.
            self.finish_fade();
            self.tiles_q = view.quanta_per_px;
        }
        // A pan keeps a fade under way: the sets lie on cells of the map's grid at this zoom.
        let visible = view.visible_tiles(map);
        let gone: Vec<(TileLayer, (i32, i32))> = self.tiles.keys().copied().filter(|(_, t)| !visible.contains(t)).collect();
        for t in gone {
            if let Some(k) = self.tiles.remove(&t).and_then(|s| s.key) {
                self.atlas.remove(k);
            }
        }
        for layer in [TileLayer::Water, TileLayer::Land, TileLayer::Marks] {
            let missing: Vec<(i32, i32)> = visible.iter().copied().filter(|t| !self.tiles.contains_key(&(layer, *t))).collect();
            self.ask(view, &missing, colours, &[layer])?;
        }
        let wet = view.wet_view()?;
        for d in &mut self.drying {
            d.overlay.set_view(gpu, wet).map_err(|e| say(&e))?;
        }
        // Overlays of another size are made anew when next needed.
        self.pool.retain(|o| (o.width(), o.height()) == (view.width, view.height));
        Ok(())
    }

    /// Undo: the last committed stroke removed (withdrawn if drying), its tiles drawn again.
    pub fn undo(&mut self, gpu: &Gpu, view: &View, map: &MapRect, colours: &Colours) -> Result<(), String> {
        let s = self.strokes.pop().ok_or("nothing to undo on the vector side")?;
        if let Some(i) = self.drying.iter().position(|d| d.id == s.id) {
            let mut d = self.drying.remove(i);
            self.pool.extend(d.overlay.clear(gpu).is_ok().then_some(d.overlay));
        }
        self.version += 1;
        // Land changes as a whole: every visible tile of the land layer is drawn again.
        let tiles = if s.land.is_some() { Some(view.visible_tiles(map)) } else { s.bounds().map(|b| view.tiles_meeting(&b, &view.visible_tiles(map))) };
        if s.land.is_some() {
            self.water_changed = self.version;
        }
        if let Some(tiles) = tiles {
            self.ask(view, &tiles, colours, layers_of(&s))?;
        }
        self.redo.push(s);
        Ok(())
    }

    /// Redo: the last undone stroke back, its tiles drawn again.
    pub fn redo(&mut self, view: &View, map: &MapRect, colours: &Colours) -> Result<(), String> {
        let s = self.redo.pop().ok_or("nothing to redo on the vector side")?;
        let tiles = if s.land.is_some() { Some(view.visible_tiles(map)) } else { s.bounds().map(|b| view.tiles_meeting(&b, &view.visible_tiles(map))) };
        let layers = layers_of(&s);
        if s.land.is_some() {
            self.water_changed = self.version + 1;
        }
        self.strokes.push(s);
        self.version += 1;
        if let Some(tiles) = tiles {
            self.ask(view, &tiles, colours, layers)?;
        }
        Ok(())
    }

    /// Takes the thread's answers (waiting for one if `block`), and lets go of the overlays whose
    /// stroke every visible tile now shows.
    pub fn poll(&mut self, gpu: &Gpu, view: &View, map: &MapRect, colours: &Colours, block: bool) -> Result<(), String> {
        self.poll_at_most(gpu, view, map, colours, block, usize::MAX)
    }

    /// [`VectorSide::poll`], taking at most `most` answers.
    pub fn poll_at_most(&mut self, gpu: &Gpu, view: &View, map: &MapRect, colours: &Colours, block: bool, most: usize) -> Result<(), String> {
        // Land strokes drying: their last result, when it has come (waited for when blocking).
        for d in &mut self.drying {
            if let Some(live) = d.land.as_mut() {
                let wait = (block && !live.settled).then_some(std::time::Duration::from_secs(5));
                // A refused draw is said once (`LandLive` does not draw again after one); the
                // overlay drops out of the frame, the land tiles come back, and drying goes on.
                if let Err(e) = live.poll(gpu, &self.tail, &mut d.overlay, wait) {
                    self.messages.push(format!("The land stroke's wet edge could not be drawn; it shows once it has dried: {e}"));
                }
                self.messages.append(&mut live.messages);
            }
        }
        let mut wait = block;
        let mut taken = 0;
        while taken < most
            && let Some(done) = self.drier.next(wait)
        {
            taken += 1;
            wait = false;
            match done {
                Done::Body { id, body, .. } => self.body_done(gpu, view, map, colours, id, body)?,
                Done::Land { id, land, .. } => self.land_done(gpu, view, map, colours, id, land)?,
                Done::Tiles { layer, version, quanta_per_px, tiles, .. } => self.tiles_done(layer, version, quanta_per_px, tiles),
            }
        }
        self.promote(gpu);
        let visible = view.visible_tiles(map);
        let mut i = 0;
        while let Some(d) = self.drying.get(i) {
            // A land stroke's overlay draws the whole land in the land layer's place: it goes in
            // the frame every visible land tile shows the land after it, published as drawn (fix
            // round 7). A land tile shown but not published (the atlas full, a failed draw) keeps
            // the overlay, said once; it no longer holds back the next land stroke.
            let layer = if d.land.is_some() { TileLayer::Land } else { TileLayer::Marks };
            let mut unpublished = false;
            let shown = d.included.is_some_and(|v| {
                let bounds = self.strokes.iter().find(|s| s.id == d.id).and_then(Committed::bounds);
                let tiles = if layer == TileLayer::Land { Some(visible.clone()) } else { bounds.map(|b| view.tiles_meeting(&b, &visible)) };
                tiles.is_none_or(|ts| {
                    ts.iter().all(|t| {
                        let state = self.tiles.get(&(layer, *t));
                        let current = state.is_some_and(|s| s.shown >= v);
                        unpublished |= layer == TileLayer::Land && current && state.is_some_and(|s| !s.ok);
                        current
                    })
                })
            });
            let shown = shown && !unpublished;
            if unpublished && !d.kept {
                self.messages.push("Some land tiles could not be shown (the canvas's tiles are full or one failed to draw), so the land stays drawn from the stroke's wet overlay.".into());
                if let Some(k) = self.drying.get_mut(i) {
                    k.kept = true;
                }
            }
            if shown {
                let mut d = self.drying.remove(i);
                self.pool.extend(d.overlay.clear(gpu).is_ok().then_some(d.overlay));
            } else {
                i += 1;
            }
        }
        Ok(())
    }

    fn land_done(&mut self, gpu: &Gpu, view: &View, map: &MapRect, colours: &Colours, id: u64, land: Result<Arc<LandAfter>, String>) -> Result<(), String> {
        let land = match land {
            Ok(l) => l,
            Err(e) => return self.body_done(gpu, view, map, colours, id, Err(e)),
        };
        if let Some(why) = &land.water_refused {
            self.messages.push(format!("The coast is drawn without its water line: {why}"));
        }
        if let Some(s) = self.redo.iter_mut().chain(self.strokes.iter_mut()).find(|s| s.id == id) {
            s.body = Some(Arc::clone(&land.region));
            s.land = Some(Some(land));
        }
        if !self.strokes.iter().any(|s| s.id == id) {
            return Ok(());
        }
        self.version += 1;
        if let Some(d) = self.drying.iter_mut().find(|d| d.id == id) {
            d.included = Some(self.version);
        }
        self.water_changed = self.version;
        let tiles = view.visible_tiles(map);
        self.ask(view, &tiles, colours, &[TileLayer::Land, TileLayer::Water])
    }

    fn body_done(&mut self, gpu: &Gpu, view: &View, map: &MapRect, colours: &Colours, id: u64, body: Result<Arc<MultiPolygon>, String>) -> Result<(), String> {
        let body = match body {
            Ok(b) => b,
            Err(e) => {
                self.messages.push(format!("A stroke could not dry, so it was removed: {e}"));
                self.strokes.retain(|s| s.id != id);
                self.redo.retain(|s| s.id != id);
                if let Some(i) = self.drying.iter().position(|d| d.id == id) {
                    let mut d = self.drying.remove(i);
                    self.pool.extend(d.overlay.clear(gpu).is_ok().then_some(d.overlay));
                }
                return Ok(());
            }
        };
        if let Some(s) = self.redo.iter_mut().find(|s| s.id == id) {
            s.body = Some(body);
            return Ok(());
        }
        let Some(s) = self.strokes.iter_mut().find(|s| s.id == id) else { return Ok(()) };
        s.body = Some(body);
        let bounds = s.bounds();
        self.version += 1;
        if let Some(d) = self.drying.iter_mut().find(|d| d.id == id) {
            d.included = Some(self.version);
        }
        if let Some(b) = bounds {
            let tiles = view.tiles_meeting(&b, &view.visible_tiles(map));
            self.ask(view, &tiles, colours, &[TileLayer::Marks])?;
        }
        Ok(())
    }

    fn tiles_done(&mut self, layer: TileLayer, version: u64, quanta_per_px: u32, tiles: DrawnTiles) {
        if quanta_per_px != self.tiles_q {
            return;
        }
        for (t, px) in tiles {
            let Some(state) = self.tiles.get_mut(&(layer, t)) else { continue };
            if version < state.asked || state.staged.as_ref().is_some_and(|(v, _)| *v >= version) {
                continue;
            }
            state.staged_ok = px.is_ok();
            let px = px.unwrap_or_else(|e| {
                self.messages.push(format!("A canvas tile could not be drawn, so it shows empty: {e}"));
                None
            });
            // A newer answer replaces an older staged one; neither holds an atlas slot.
            state.staged = Some((version, px));
        }
    }

    /// Shows the staged answers (the per-tile handoff of the [module](self) docs): the old slots of
    /// every tile shown now are freed first, then the new tiles uploaded, so a slot a tile gives up
    /// is there for any other; a tile the atlas still cannot take shows empty, said once. The water
    /// line is shown by [`VectorSide::promote_water`].
    fn promote(&mut self, gpu: &Gpu) {
        self.promote_water(gpu);
        let ink = |layer: TileLayer| layer != TileLayer::Water;
        for (_, state) in self.tiles.iter_mut().filter(|((l, _), s)| ink(*l) && s.staged.is_some()) {
            if let Some(old) = state.key.take() {
                self.atlas.remove(old);
            }
        }
        let mut refused = None;
        for (&(layer, (col, row)), state) in self.tiles.iter_mut() {
            if !ink(layer) {
                continue;
            }
            let Some((version, px)) = state.staged.take() else { continue };
            state.ok = state.staged_ok;
            if let Some(p) = px {
                let key = TileKey { surface: self.next_surface, col, row };
                self.next_surface = self.next_surface.wrapping_add(1).max(1);
                match self.atlas.upload(gpu, key, &p) {
                    Ok(()) => state.key = Some(key),
                    Err(e) => {
                        refused = Some(say(&e));
                        state.ok = false;
                    }
                }
            }
            state.shown = version;
        }
        if let Some(e) = refused {
            self.messages.push(format!("Some canvas tiles show empty: {e}"));
        }
    }

    /// Shows the water line's staged tiles as one set, once none is still waiting: every new tile
    /// is uploaded to a fresh slot while the set shown keeps its own, and only when all fit is the
    /// set published; otherwise the set shown stays whole, said once, and the new one is tried
    /// again at the next poll. A set of a newer land (or the first after a zoom that came mid-fade)
    /// fades in over the picture shown ([`Fade`]); a set waits while the fade holds its most sets.
    fn promote_water(&mut self, gpu: &Gpu) {
        if !self.fade.fading(self.last_now) && !self.fade_due {
            self.finish_fade();
        }
        let water = |l: &TileLayer| *l == TileLayer::Water;
        if self.tiles.iter().any(|((l, _), s)| water(l) && s.waiting()) {
            return;
        }
        let Some(v) = self.tiles.iter().filter(|((l, _), _)| water(l)).filter_map(|(_, s)| s.staged.as_ref().map(|(v, _)| *v)).max() else { return };
        let newer = v >= self.water_changed && self.water_shown < self.water_changed;
        let fade = newer || self.water_refade;
        if fade && !self.fade.can_publish(self.last_now) {
            return;
        }
        let free = self.atlas.slots().saturating_sub(u32::try_from(self.atlas.len()).unwrap_or(u32::MAX));
        if self.water_refused.is_some_and(|(r, f)| r == v && free <= f) {
            return;
        }
        // All or nothing: the new tiles into fresh slots, the set shown untouched.
        let mut fresh: Vec<((i32, i32), Option<TileKey>)> = Vec::new();
        let mut refused = None;
        for (&(_, (col, row)), state) in self.tiles.iter().filter(|((l, _), s)| water(l) && s.staged.is_some()) {
            let Some((_, px)) = &state.staged else { continue };
            let Some(p) = px else {
                fresh.push(((col, row), None));
                continue;
            };
            let key = TileKey { surface: self.next_surface, col, row };
            self.next_surface = self.next_surface.wrapping_add(1).max(1);
            match self.atlas.upload(gpu, key, p) {
                Ok(()) => fresh.push(((col, row), Some(key))),
                Err(e) => {
                    refused = Some(say(&e));
                    break;
                }
            }
        }
        if let Some(e) = refused {
            for k in fresh.into_iter().filter_map(|(_, k)| k) {
                self.atlas.remove(k);
            }
            if self.water_refused.is_none_or(|(r, _)| r != v) {
                self.messages.push(format!("The water line keeps its last form: its new tiles do not fit the canvas's tiles ({e})."));
            }
            self.water_refused = Some((v, free));
            return;
        }
        // Published: the set shown goes out (fading) or is let go.
        let mut old = Vec::new();
        let cells: std::collections::BTreeSet<(i32, i32)> = fresh.iter().map(|(c, _)| *c).collect();
        for ((col, row), key) in fresh {
            let Some(state) = self.tiles.get_mut(&(TileLayer::Water, (col, row))) else { continue };
            let Some((version, _)) = state.staged.take() else { continue };
            if let Some(k) = state.key.take() {
                old.push(SetTile { col, row, key: k });
            }
            state.key = key;
            state.ok = state.staged_ok;
            state.shown = version;
        }
        if fade {
            // Every visible tile of the old set: those not asked again leave it too.
            for (&(_, (col, row)), state) in self.tiles.iter_mut().filter(|((l, t), _)| water(l) && !cells.contains(t)) {
                if let Some(key) = state.key.take() {
                    old.push(SetTile { col, row, key });
                }
            }
            let fading = self.fade.fading(self.last_now);
            let shown = !old.is_empty();
            if self.fade.publish(self.last_now, shown).is_ok() && (fading || shown) {
                self.water_out.push(old);
            } else {
                for t in old {
                    self.atlas.remove(t.key);
                }
            }
            self.fade_due = true;
            self.water_refade = false;
        } else {
            for t in old {
                self.atlas.remove(t.key);
            }
        }
        self.water_shown = self.water_shown.max(v);
        self.water_refused = None;
    }

    /// For tests: every land overlay's next draw is refused (a drying stroke's last result too).
    pub fn fail_land_overlays_now(&mut self) {
        for live in self.drying.iter_mut().filter_map(|d| d.land.as_mut()).chain(self.live_land.as_mut().and_then(|(_, l)| l.as_mut())) {
            live.fail_after = Some(0);
        }
    }

    /// Whether a land overlay draws the whole land this frame, in the land layer's place: a land
    /// stroke drying, or the open one once it has drawn (fix round 6; a land overlay that could not
    /// draw leaves the land tiles shown).
    pub fn land_overlay_shown(&self) -> bool {
        self.drying.iter().any(|d| d.land.as_ref().is_some_and(|l| l.drew))
            || (self.active.is_some() && self.live_land.as_ref().is_some_and(|(_, l)| l.as_ref().is_some_and(|l| l.drew)))
    }

    /// The pending strokes of `layer` drawn wet, in admission order (drying, then the live one), each
    /// with the canvas version that first included its dry body; for the land, only the newest land
    /// overlay that holds the land as drawn (fix round 7: never two land overlays, never a stale
    /// one).
    fn wet_of<'a>(
        drying: &'a [Drying],
        active: &'a Option<WetOverlay>,
        live_land: &Option<(LandWet, Option<LandLive>)>,
        layer: TileLayer,
    ) -> Vec<(&'a WetOverlay, Option<u64>)> {
        match layer {
            TileLayer::Land => {
                let drying = drying.iter().filter(|d| d.land.as_ref().is_some_and(|l| l.drew)).map(|d| (&d.overlay, d.included));
                let live = active.as_ref().filter(|_| live_land.as_ref().is_some_and(|(_, l)| l.as_ref().is_some_and(|l| l.drew))).map(|o| (o, None));
                drying.chain(live).last().into_iter().collect()
            }
            TileLayer::Marks => {
                let mut v: Vec<_> = drying.iter().filter(|d| d.land.is_none()).map(|d| (&d.overlay, d.included)).collect();
                v.extend(active.as_ref().filter(|_| live_land.is_none()).map(|o| (o, None)));
                v
            }
            TileLayer::Water => Vec::new(),
        }
    }

    /// Which of `pending` each tile of `layer` shows dry already: the first contribution it takes is
    /// the count of leading strokes whose body its published tile includes.
    fn cells(&self, layer: TileLayer, pending: &[(&WetOverlay, Option<u64>)], origin: [i32; 2]) -> Cells {
        let mut cells = Cells::new(origin);
        for (&(_, (c, r)), state) in self.tiles.iter().filter(|((l, _), _)| *l == layer) {
            let first = pending.iter().take_while(|(_, included)| state.ok && included.is_some_and(|v| state.shown >= v)).count();
            cells.set(c, r, u32::try_from(first).unwrap_or(u32::MAX));
        }
        cells
    }

    /// The frame at `now_ms` (see the [module](self) docs): the water line, the land, the marks,
    /// each a static run or, while pending, a consequence or target run.
    pub fn encode(
        &mut self,
        gpu: &Gpu,
        encoder: &mut wgpu::CommandEncoder,
        view: &View,
        colours: &Colours,
        target_view: &fantasymapcraft_gpu::CanvasTarget,
        now_ms: f64,
    ) -> Result<(), String> {
        self.last_now = now_ms;
        if self.fade_due {
            // The fade starts at the first frame that shows it.
            self.fade.restart(now_ms);
            self.fade_due = false;
        }
        if !self.fade.fading(now_ms) {
            self.finish_fade();
        }
        let origin = view.tile_origin(0, 0).map(|(x, y)| [x, y]).ok_or("the view is too far from the map")?;
        let placed = |layer: TileLayer| -> Vec<Placed> {
            self.tiles
                .iter()
                .filter(|((l, _), _)| *l == layer)
                .filter_map(|(&(_, (c, r)), s)| {
                    let key = s.key?;
                    let (x, y) = view.tile_origin(c, r)?;
                    Some(Placed { key, x, y })
                })
                .collect()
        };
        let land = Self::wet_of(&self.drying, &self.active, &self.live_land, TileLayer::Land);
        let marks = Self::wet_of(&self.drying, &self.active, &self.live_land, TileLayer::Marks);
        let mut runs: Vec<Run> = Vec::new();
        // The coast's water line: the land's consequence, under it.
        let to: Vec<SetTile> = self
            .tiles
            .iter()
            .filter(|((l, _), _)| *l == TileLayer::Water)
            .filter_map(|(&(_, (col, row)), s)| Some(SetTile { col, row, key: s.key? }))
            .collect();
        let fading = self.fade.fading(now_ms);
        if fading || !land.is_empty() {
            let (out, incoming) = if fading { self.fade.weights(now_ms) } else { (Vec::new(), 1.0) };
            let mut sets: Vec<(Vec<SetTile>, f32)> = self.water_out.iter().cloned().zip(out).collect();
            sets.push((to, incoming));
            runs.push(ConsequenceRun::mixed(origin, sets, false).map_err(|e| say(&e))?.into());
        } else {
            runs.push(StaticRun::new(RunKind::Static, placed(TileLayer::Water), false).map_err(|e| say(&e))?.into());
        }
        // The land: a land overlay holds the whole land, so a tile that takes it starts from it.
        if land.is_empty() {
            runs.push(StaticRun::new(RunKind::Static, placed(TileLayer::Land), false).map_err(|e| say(&e))?.into());
        } else {
            let colour = Colours::premultiplied(colours.land);
            let wet = land.iter().map(|(o, _)| Wet::new(o.target(), Mode::Add, colour).map(Wet::whole)).collect::<Result<Vec<_>, _>>().map_err(|e| say(&e))?;
            let run = TargetRun::pending(RunKind::Target(target(LAND_TARGET)?), false, wet).map_err(|e| say(&e))?;
            let run = run.with_own(placed(TileLayer::Land)).with_cells(self.cells(TileLayer::Land, &land, origin)).map_err(|e| say(&e))?;
            runs.push(run.into());
        }
        // The marks, over the land.
        if marks.is_empty() {
            runs.push(StaticRun::new(RunKind::Static, placed(TileLayer::Marks), false).map_err(|e| say(&e))?.into());
        } else {
            let ink = colours.ink_premultiplied();
            let wet = marks.iter().map(|(o, _)| Wet::new(o.target(), Mode::Add, ink)).collect::<Result<Vec<_>, _>>().map_err(|e| say(&e))?;
            let run = TargetRun::pending(RunKind::Target(target(MARKS_TARGET)?), false, wet).map_err(|e| say(&e))?;
            let run = run.with_own(placed(TileLayer::Marks)).with_cells(self.cells(TileLayer::Marks, &marks, origin)).map_err(|e| say(&e))?;
            runs.push(run.into());
        }
        let overlays: Vec<&WetOverlay> = land.iter().chain(&marks).map(|(o, _)| *o).collect();
        let frame = Frame::new(view.width, view.height, Some(colours.paper), None, runs).map_err(|e| say(&e))?;
        self.compositor.encode(gpu, encoder, &self.atlas, &overlays, &frame, target_view).map_err(|e| say(&e))
    }

    /// Whether a frame now would draw a drying stroke wet in a visible tile that already shows it
    /// dry, published (the per-tile handoff of the [module](self) docs never does).
    pub fn shows_wet_over_dry(&self, view: &View) -> bool {
        let Some(origin) = view.tile_origin(0, 0).map(|(x, y)| [x, y]) else { return false };
        [TileLayer::Land, TileLayer::Marks].into_iter().any(|layer| {
            let pending = Self::wet_of(&self.drying, &self.active, &self.live_land, layer);
            let cells = self.cells(layer, &pending, origin);
            pending.iter().enumerate().any(|(j, (_, included))| {
                let Some(v) = included else { return false };
                self.tiles.iter().filter(|((l, _), _)| *l == layer).any(|(&(_, (c, r)), s)| s.ok && s.shown >= *v && cells.first(c, r) as usize <= j)
            })
        })
    }

    /// The host submitted the frames it encoded: textures the compositor let go are released once
    /// the GPU has done them (`gpu::Compositor::submitted`).
    pub fn submitted(&mut self, gpu: &Gpu) {
        self.compositor.submitted(gpu);
    }

    /// What the pending surfaces of the last frame hold on the GPU, in bytes (the memory ledger's
    /// charge: `gpu::Compositor::surface_bytes`).
    pub fn surface_bytes(&self) -> u64 {
        self.compositor.surface_bytes()
    }

    /// The live overlay's coverage and every drying one's, for tests.
    pub fn overlays(&self) -> Vec<&WetOverlay> {
        let mut v: Vec<&WetOverlay> = self.drying.iter().map(|d| &d.overlay).collect();
        v.extend(self.active.as_ref());
        v
    }
}

/// The canvas layers a committed stroke changes: the land and its water line, or the marks.
fn layers_of(s: &Committed) -> &'static [TileLayer] {
    if s.land.is_some() { &[TileLayer::Land, TileLayer::Water] } else { &[TileLayer::Marks] }
}
