//! One case: a scene painted with one brush at one zoom, replayed frame by frame, with every
//! handoff measured.
//!
//! **Marks** (Solid-rough, Dry: lattice looks). The gesture goes through the Hand and `brush`'s
//! [`Sampler`] (the predicted tip sampled with the tail as a scratch-only knot, never stored); every
//! frame the wet overlay is updated from the sample store (dirty and scratch pages, flat body) as a
//! live stroke's is, and one more overlay per tone level draws that level alone, for its coverage
//! mask. **Drying is a model of P1-G3's per-tile swaps, not P1-G3 itself**: after each frame's
//! samples every tile they reach is asked the ink-swap predicate (`brush::ready`: no provisional
//! segment and no unsampled final segment reaches it, outside the tip zone). **The wet pass draws
//! the dry contours (P1-C1)**: a tile that becomes ready **dries** on the overlay itself, which
//! from then on draws the tile's ink shapes from the stable samples (`brush::ink_shapes`, what the
//! painted builder hands `render`) by exact area instead of its lattice
//! (`gpu::WetOverlay::encode_dry_tiles`), measured after the overlays draw the frame's samples. One
//! that is no longer ready **re-wets** (the overlay shows its lattice again), measured on the frame
//! shown before the overlays draw the new samples, so new ink is not counted as the handoff's. A
//! dry tile whose pages were written is given its new shapes. A tile that changed state less than
//! `T_min` ago is held wet and dries later (B.3 item 4 as the swap policy; after seal, in frames of
//! its own as the holds pass). Each is a handoff in the tile and a
//! one-pixel border. The swap of a dried tile from the overlay to `render`'s tile is the commit
//! below (and, per tile, the isolation's rasterisation row). An eraser (`Remove`) has no look: its wet stroke is the capsule pass taking
//! `× (1 − coverage)` from the target's dry tiles (each level's mask taken the same way on the CPU),
//! and it dries as a whole at seal (the rig's whole-stroke handoff). At seal each side is also
//! measured against an exact-area reference of the contour both draw, in that side's composition
//! of the levels, and the two compositions against each other ([`CaseResult::isolation`],
//! [`super::reference`]; not judged): the lattice as the wet pass draws it before a tile dries
//! (an overlay of its own fed the whole store), the dried tiles' contours on the GPU, and the same
//! shapes drawn by `render`, also against each other (rasterisation alone).
//!
//! **Land** (Land-rough), as land edge v2 draws it ([`LandWet::Joined`], the default): as P1-C2
//! below, but with no smooth tip. Each frame the UI's speculative outline is displaced on the GPU
//! inside the zone near the pen (`brush::region::tail::Join`) and the result shown is drawn by
//! exact area outside it (`gpu::WetOverlay::encode_land`); the tiles the zone reaches stay wet when
//! tiles dry; the seal is the zone settling to the last result; and every frame records the
//! zone's cost, the UI's outline cost and the jumps of the coastline at the zone's rim
//! ([`TailStats`]).
//!
//! **Land** as P1-C2 draws it ([`LandWet::WorkerTail`]). Each frame's
//! chain is a revision of the stroke's input; a worker (`brush::region::tail::TailWorker`)
//! computes the speculative outline's validated rough edge per revision, simulated as one thread
//! that takes the newest revision whenever it is free, at the compute times measured in the run
//! (or a fixed number of frames behind). Each frame shows the newest result ready by its time,
//! with the smooth tip's hulls over it (`Tip`), filled by `gpu`'s region pass. Three times while
//! the pen moves the frame is compared with the same result drawn dry by `render` in the tiles
//! that dry, the tiles the tip and the result's calmed zone reach staying wet (the ink-swap rule
//! for land). Then pen-up as below: the seal is the pen-up frame against the worker's last result
//! (the smooth tip roughened), the commit the speculative outline's edge against the committed
//! outline's (both the worker's), the wet→dry handoff the committed outline's edge drawn wet
//! against the painted builder's, and a view change derives the edge again at the new level of
//! detail. Two diagnostics apportion that handoff ([`LAND_SAME`], [`LAND_COVERAGE`]). The lag
//! per frame and each result's compute time go into [`CaseResult::tail`].
//! [`LandWet::Displaced`] is P1-G4's measurement: the speculative outline displaced on the GPU
//! before validation, compared with the dry edge of the same outline.
//!
//! **Pen-up**, for every case: *flush* (the Hand's flush: the frame before against the frame
//! after, bounded by the lag distance the Hand reported, CONCEPT §2.8), *seal* (the chain
//! finished: B.3, the pen-up frame against the frame after seal, every tile dry for marks), then
//! *commit* (marks: the tiles dried incrementally against the painted builder's whole-ribbon dry
//! ink; land: the speculative outline's wet edge against the committed outline's), the land's and
//! the eraser's *wet → dry* (the committed wet frame against the painted builder), and a *view
//! change*: the view zoomed in four times about the stroke's middle, the wet overlay redrawn
//! (`WetOverlay::set_view`; a region's edge geometry rebuilt at the new level of detail, as a host
//! does) against the dry frame drawn afresh at the new view.

use std::collections::{BTreeMap, BTreeSet};

use fantasymapcraft_base::{Limits, Mu, ObjectId, QUANTA_PER_MU, Seed};
use fantasymapcraft_brush::ChainVertex;
use fantasymapcraft_brush::hand::{self as adapter, MouseOutTaper};
use fantasymapcraft_brush::{BodyBudget, Evaluator, IncrementalChain, Spine};
use fantasymapcraft_brush_model::ribbon::MAX_KNOTS_PER_PART;
use fantasymapcraft_brush_model::{BrushRef, Entry, Knot, Mode, Outline, Owner, Part, Recipe, Ribbon};
use fantasymapcraft_doc::PaintedKind;
use fantasymapcraft_geom::MultiPolygon;
use fantasymapcraft_geom::{GridPoint, GridRect};
use fantasymapcraft_gpu::region::{factors_drawn, factors_fit};
use fantasymapcraft_gpu::{LandFrame, LatticeLook, LatticeUpdate, Placed, WetOverlay};
use fantasymapcraft_marks::{
    DryBudget, DryStats, DryTile, InkShapes, Look, SampleBudget, Sampler, SwapView, TileKey as BrushTile, TipZone, ink_shapes, ready, tiles_reading,
};
use fantasymapcraft_pack::{Look as PackLook, Pack};
use fantasymapcraft_region::edge::MAX_KEPT_WORK;
use fantasymapcraft_region::tail::{Join, TailBoard, TailResult, TailSetup, TailWorker, Tip, Zone, parts_touching, rim_jumps};
use fantasymapcraft_region::{
    EdgeBudget, EdgeFactors, EdgeStyle, Lod as EdgeLod, Speculative, apply_ribbon, boundary_samples, derive as derive_edge, edge_geometry,
};
use fantasymapcraft_stroke::{HAND_VERSION, Hand, HandParams, Point};

use super::consequence::{Cell, ConsequenceStats, LandTiles, Layer, Presentations, TemporalStats, cells_of};
use super::corpus::{Gesture, HandKnobs, Scene};
use super::draw::{Colours, MIN_FEATURE_MU, Object, PAPER_SEED, ViewRect, Wet, dry_layer, dry_picture, ink_picture, level_masks, patch, region_picture};
use super::measure::{BOUNDARY_PX, Criterion, Measures, Picture, Rect, Tiles, measure};
use super::reference::{Composition, reference_picture};
use super::stack::{Stack, StackReport};

/// A handoff event (B.3).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Event {
    /// An ink tile switching from wet to dry (while the stroke is open, or at pen-up).
    WetToDry,
    /// An ink tile switching from dry back to wet (re-wetting: the tail came back over it).
    DryToWet,
    Flush,
    Seal,
    Commit,
    /// A redraw after a view change.
    ViewChange,
    /// Land edge v2: a frame whose drawn land has a part or a hole that neither edge has alone
    /// ([`judge_join`]).
    Join,
}

impl Event {
    pub const ALL: [Event; 7] = [Event::WetToDry, Event::DryToWet, Event::Flush, Event::Seal, Event::Commit, Event::ViewChange, Event::Join];

    pub fn name(self) -> &'static str {
        match self {
            Event::WetToDry => "wet→dry",
            Event::DryToWet => "dry→wet",
            Event::Flush => "flush",
            Event::Seal => "seal",
            Event::Commit => "commit",
            Event::ViewChange => "view change",
            Event::Join => "join (drawn)",
        }
    }
}

/// One measured handoff.
#[derive(Clone, Debug)]
pub struct Handoff {
    pub event: Event,
    /// What it compared, in words.
    pub what: String,
    /// The frame it happened after (0 is the first), for one while the pen moves.
    pub frame: Option<usize>,
    /// Quanta per pixel of the view it was measured in.
    pub view_qpp: i64,
    pub rect: Rect,
    pub measures: Measures,
    /// The boundary bound in pixels of this view: B.3's 0.5 px at the drawing zoom; for a flush,
    /// the lag distance the Hand reported, at the drawing zoom.
    pub boundary_bound: f64,
    /// The criteria it fails (for a flush only its distance bound counts, as CONCEPT §2.8 states it;
    /// the colour measures are reported).
    pub failures: Vec<Criterion>,
}

/// One case's outcome.
#[derive(Clone, Debug)]
pub struct CaseResult {
    /// The worker tail of a land case ([`LandWet::WorkerTail`]): its lag and costs.
    pub tail: Option<TailStats>,
    pub scene: String,
    pub brush: String,
    pub zoom: u32,
    pub handoffs: Vec<Handoff>,
    /// The dry side's notices and anything else worth saying.
    pub notes: Vec<String>,
    /// Why the case could not be measured, if it could not.
    pub error: Option<String>,
    /// The worst failing handoff's two frames (within its rectangle), when pictures are kept.
    pub evidence: Option<Evidence>,
    /// Diagnostics, not judged: for a mark brush at seal, each side's frame against the exact-area
    /// reference in its own composition of the levels, and the two compositions against each other
    /// ([`super::reference`]), as `(what, measures)`.
    pub isolation: Vec<(String, Measures)>,
    /// A land case (joined or displaced): the existing coast on the frames right after the press.
    pub press: Option<PressStats>,
    /// A land case drawn from the worker's results (joined or worker tail): B.3a on its water line
    /// (and its coast treatment, a case's coast table's).
    pub consequence: Option<ConsequenceStats>,
    /// B.3 item 4 on the case's ink tiles (marks and land drawn from the worker's results).
    pub temporal: Option<TemporalStats>,
    /// A land case: the stack its stroke was painted onto ([`super::stack`]), or the step not
    /// built yet, in which case nothing was painted and the case does not pass.
    pub stack: Option<StackReport>,
}

/// How many frames with input after a press a land case measures the existing coast on.
pub const PRESS_FRAMES: usize = 6;

/// The existing coast right after a land stroke's press (D64, fix round 4): on each of the first
/// [`PRESS_FRAMES`] frames with input, the drawn frame against the land drawn dry before the stroke,
/// outside the land the stroke changes (its speculative outline against the committed one) grown by
/// the stroke's amplitude and a pixel: how far the coast moved there (the silhouettes' Hausdorff
/// distance, px) and its parts and holes on one side only.
#[derive(Clone, Debug, Default)]
pub struct PressStats {
    pub moved_px: Vec<f64>,
    pub topology: Vec<usize>,
    /// The same of the frame as the feel rig shows it: the overlay laid over the dry canvas
    /// (`Add`, the land's coverage the larger of the two).
    pub shown_moved_px: Vec<f64>,
    pub shown_topology: Vec<usize>,
}

/// One frame of [`PressStats`]: `drawn` against `before` outside `changed` grown by `grow_px` pixels.
fn coast_moved(
    drawn: &Picture,
    before: &Picture,
    changed: MultiPolygon,
    grow_px: i64,
    view: &ViewRect,
    colours: ([u8; 4], [u8; 4]),
) -> Result<(f64, usize), String> {
    let whole = Rect::whole(view.width, view.height);
    let touched = region_picture(changed, colours.0, colours.1, view, whole)?;
    let (w, h) = (i64::from(view.width), i64::from(view.height));
    let cover = touched.levels.first().ok_or("no coverage")?;
    let mut mask = vec![false; cover.len()];
    for (i, _) in cover.iter().enumerate().filter(|(_, c)| **c > 0) {
        let (x, y) = (i as i64 % w, i as i64 / w);
        for yy in (y - grow_px).max(0)..=(y + grow_px).min(h - 1) {
            for xx in (x - grow_px).max(0)..=(x + grow_px).min(w - 1) {
                if let Some(m) = mask.get_mut((yy * w + xx) as usize) {
                    *m = true;
                }
            }
        }
    }
    let mut masked = drawn.clone();
    for (i, m) in mask.iter().enumerate() {
        if !m {
            continue;
        }
        for (level, theirs) in masked.levels.iter_mut().zip(&before.levels) {
            if let (Some(v), Some(t)) = (level.get_mut(i), theirs.get(i)) {
                *v = *t;
            }
        }
        for k in 0..4 {
            if let (Some(v), Some(t)) = (masked.rgba.get_mut(4 * i + k), before.rgba.get(4 * i + k)) {
                *v = *t;
            }
        }
    }
    let m = measure(&masked, before, whole, tiles_of(view));
    Ok((m.boundary(), m.one_sided.components + m.one_sided.holes))
}

/// `drawn` (a land overlay's frame) laid over `dry` (the dry canvas) as the feel rig and `gpu`'s
/// compositor lay it (fix round 5): source-over, the overlay's land colour `land` premultiplied by
/// its coverage. A pixel's land coverage is then `w + d · (1 − a·w)` for the overlay's coverage
/// `w`, the canvas's `d` and the land colour's alpha `a` (both layers are the same land), and its
/// colour the same blend of the two (in the frame's bytes; the silhouettes read the coverage).
pub fn over_canvas(drawn: &Picture, dry: &Picture, land: [u8; 4]) -> Picture {
    let a = f64::from(land[3]) / 255.0;
    let mut over = dry.clone();
    for (level, (mine, theirs)) in over.levels.iter_mut().zip(drawn.levels.iter().zip(&dry.levels)) {
        for (i, v) in level.iter_mut().enumerate() {
            let (w, d) = (mine.get(i).map_or(0.0, |v| f64::from(*v) / 255.0), theirs.get(i).map_or(0.0, |v| f64::from(*v) / 255.0));
            *v = ((w + d * (1.0 - a * w)).clamp(0.0, 1.0) * 255.0).round() as u8;
        }
    }
    let cover = drawn.levels.first();
    for (i, px) in over.rgba.chunks_mut(4).enumerate() {
        let w = cover.and_then(|c| c.get(i)).map_or(0.0, |v| f64::from(*v) / 255.0);
        for (k, c) in px.iter_mut().enumerate().take(3) {
            *c = (f64::from(*c) * (1.0 - a * w) + f64::from(land[k]) * a * w).round().clamp(0.0, 255.0) as u8;
        }
    }
    over
}

/// [`coast_moved`] of `drawn` as the feel rig shows it (fix round 6): laid source-over
/// ([`over_canvas`]) on the canvas without the target land (its tiles leave the land out while a
/// land stroke's overlay draws it), here paper alone (no marks in a land case).
fn coast_shown(
    drawn: &Picture,
    before: &Picture,
    changed: MultiPolygon,
    grow_px: i64,
    view: &ViewRect,
    colours: ([u8; 4], [u8; 4]),
) -> Result<(f64, usize), String> {
    let canvas = Picture {
        width: before.width,
        height: before.height,
        rgba: colours.1.iter().copied().cycle().take(before.rgba.len()).collect(),
        levels: before.levels.iter().map(|l| vec![0; l.len()]).collect(),
    };
    let over = over_canvas(drawn, &canvas, colours.0);
    coast_moved(&over, before, changed, grow_px, view, colours)
}

/// A failing handoff's frames, for review.
#[derive(Clone, Debug)]
pub struct Evidence {
    pub event: Event,
    pub before: Picture,
    pub after: Picture,
    /// How bad it is: criteria failed, then the boundary over its bound.
    severity: (usize, f64),
}

impl CaseResult {
    pub fn passes(&self) -> bool {
        self.error.is_none() && self.stack.as_ref().is_none_or(StackReport::built) && self.handoffs.iter().all(|h| h.failures.is_empty())
    }
}

/// How a land stroke's wet edge is drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LandWet {
    /// Land edge v2 (R3.8, D63): rough to the pen, validated behind it. Near the pen (the zone,
    /// `brush::region::tail::Join`) the frame's speculative outline displaced on the GPU; behind
    /// it the worker's validated rough edge of the result shown, by exact area
    /// (`gpu::WetOverlay::encode_land`). `lag` as for [`LandWet::WorkerTail`].
    Joined { lag: Option<u32> },
    /// P1-C2: the worker's validated rough edge (`brush::region::tail`) behind a smooth tip.
    /// `lag: None` simulates one worker thread at the compute times measured in this run (it takes
    /// the newest revision whenever it is free, and a frame shows the newest result ready by its
    /// time); `Some(n)` shows each frame the result `n` frames behind, whatever it cost. With `None` a busy machine makes a
    /// result later, and what is measured with it: for reports. A test that judges gives the lag.
    WorkerTail { lag: Option<u32> },
    /// P1-G2b, as P1-G4 measured it: the speculative outline displaced on the GPU before
    /// validation. The comparison path.
    Displaced,
}

impl Default for LandWet {
    fn default() -> Self {
        LandWet::Joined { lag: None }
    }
}

/// A land case's worker tail.
#[derive(Clone, Debug, Default)]
pub struct TailStats {
    /// The lag mode it ran with ([`LandWet::WorkerTail`]'s `lag`).
    pub lag: Option<Option<u32>>,
    /// Per frame while the pen moved, then the flush: how far behind the result shown was, in
    /// frames and in milliseconds of the recording's clock.
    pub lags: Vec<(u64, f64)>,
    /// Each result's compute time on the worker, ms (this build, this machine).
    pub compute_ms: Vec<f64>,
    /// From pen-up to the worker's last result (the tip roughened), ms.
    pub penup_ms: Option<f64>,
    /// Per frame while the pen moved: the length of the smooth tip, from the shown result's last
    /// stable vertex to the pen, in pixels at the drawing zoom (the result is calmed over its own
    /// provisional tail, at least a taper's length, and fades in over two amplitudes behind it).
    /// For [`LandWet::Joined`], the same length: how far the displaced edge reaches back from the pen.
    pub tip_px: Vec<f64>,
    /// [`LandWet::Joined`], per frame while the pen moved: the zone's union on the UI thread, ms,
    /// and the chain vertices it was built from; how many were capped to a rectangle.
    pub zone_ms: Vec<f64>,
    pub zone_vertices: Vec<usize>,
    pub zone_capped: usize,
    /// Capsules counted as changing the land unclassified, past the zone's work budget.
    pub zone_unchecked: usize,
    /// [`LandWet::Joined`]: each frame drawn, the overlay's update with the whole land (the
    /// validated edge by area outside the zone, the displaced edge inside it), CPU and GPU, ms.
    pub land_draw_ms: Vec<f64>,
    /// [`LandWet::Joined`]: the speculative outline and its edge geometry for the GPU on the UI
    /// thread per frame, ms.
    pub ui_ms: Vec<f64>,
    /// [`LandWet::Joined`]: every jump of the coastline at the zone's rim
    /// (`brush::region::tail::rim_jumps`), in pixels at the drawing zoom, over every frame while
    /// the pen moved.
    pub rim_px: Vec<f64>,
    /// [`LandWet::Joined`]: the frames with a zone, and those whose joined land (validated outside
    /// the zone, displaced inside) has more parts or holes than either edge alone.
    pub rim_frames: usize,
    pub rim_topology: usize,
    /// [`LandWet::Joined`]: the frames whose joined land had more polygons than either edge only
    /// because two of them touch at a pinch (one part as drawn; not in `rim_topology`).
    pub rim_pinches: usize,
    /// [`LandWet::Joined`]: of the frames the polygons flag, those whose drawn frame has more parts
    /// at half coverage (4-connected pixels) than either edge drawn alone by `render`.
    pub rim_drawn_parts: usize,
    /// [`LandWet::Joined`]: the frames whose result's factors did not fit the GPU, so the displaced
    /// edge was drawn (and measured) without them.
    pub unfactored: usize,
    /// Each frame counted in `rim_topology`, in words (its frame, the counts, the smallest part
    /// and hole).
    pub rim_events: Vec<String>,
}

/// What every case shares.
pub struct Context<'a> {
    pub wet: &'a mut Wet,
    /// The pack the case's brush is resolved in (the development pack, or a probe's).
    pub pack: std::sync::Arc<Pack>,
    pub look: &'a PackLook,
    pub colours: Colours,
    pub limits: Limits,
    /// Keep each case's worst failing handoff's frames ([`CaseResult::evidence`]).
    pub pictures: bool,
    /// How land is drawn wet.
    pub land: LandWet,
    /// The most corners a land result's factors may have on the GPU
    /// (`gpu::region::MAX_FACTOR_CORNERS`; lower only to test the unfactored fallback).
    pub factor_cap: usize,
    /// B.3a's look: the corpus's with the development water line ([`super::draw::water_look`]); a
    /// case with a coast table draws it in this look with the table ([`super::draw::with_coast`]).
    pub water: &'a PackLook,
    /// The hooks each case's stack is built with ([`super::stack::Hooks::default`], or a test's).
    pub hooks: super::stack::Hooks,
}

/// Generous sampling budgets: the harness measures the look, not the overload ladder (the flat
/// body is a declared state of its own, criterion 8). Stable and scratch pages together within the
/// device's array layers and `gpu`'s mirror.
fn sample_budget(ctx: &Context<'_>) -> SampleBudget {
    let layers = ctx.wet.gpu.caps().max_array_layers().min(fantasymapcraft_gpu::lattice::MAX_MIRROR_LAYERS);
    let scratch = (layers / 8).max(1);
    SampleBudget { max_pages: layers.saturating_sub(scratch).max(1), max_scratch_pages: scratch, max_points_per_call: u32::MAX, max_index_entries: 1 << 22 }
}

/// The Hand of a gesture painted with `recipe`, as the feel rig makes it (`knobs` over the
/// recipe's hand: `feelrig::knobs::Knobs::hand_params` and `speed_map`; a recipe that draws at a
/// set width keeps its own curve).
fn hand_of(recipe: &Recipe, g: &Gesture, knobs: &HandKnobs, limits: &Limits) -> Result<(Hand, HandParams), String> {
    let params = knobs.params(recipe, g.device, g.draw_scale());
    let points = if adapter::speed_sets_pressure(&recipe.hand) { knobs.speed_to_pressure.clone() } else { recipe.hand.mouse.speed_to_pressure.points.clone() };
    let curve = fantasymapcraft_brush::MonotoneCurve::new(&fantasymapcraft_brush_model::recipe::Curve { points }).map_err(|e| e.message().english())?;
    let full = knobs.full_speed_px_per_s;
    let hand = Hand::new(params, g.device)
        .map_err(|e| e.message().english())?
        .with_limits(*limits)
        .with_speed_to_pressure(Box::new(move |v: f64| curve.eval(v / full)));
    Ok((hand, params))
}

use fantasymapcraft_base::Explain as _;

/// The ribbon of a gesture's `knots`, as the rig and the engine build it.
pub(crate) fn ribbon_of(recipe: &Recipe, g: &Gesture, id: ObjectId, knots: Vec<Knot>) -> Result<Ribbon, String> {
    let per_part = usize::try_from(MAX_KNOTS_PER_PART).unwrap_or(usize::MAX);
    Ok(Ribbon {
        id,
        brush: BrushRef { id: recipe.id.clone(), version: recipe.version },
        seed: Seed(id.raw()),
        hand_version: HAND_VERSION,
        mode: g.mode,
        draw_scale: g.draw_scale(),
        lattice_pitch: recipe.lattice_pitch(g.draw_scale()).map_err(|e| e.message().english())?,
        device: adapter::model_device(g.device),
        parts: knots.chunks(per_part.max(1)).map(|c| Part { knots: c.to_vec() }).collect(),
        overrides: Default::default(),
    })
}

/// A gesture's knots, its whole Hand at once (for the strokes before the measured one).
pub(crate) fn knots_of(recipe: &Recipe, g: &Gesture, knobs: &HandKnobs, limits: &Limits) -> Result<Vec<Knot>, String> {
    let (mut hand, _) = hand_of(recipe, g, knobs, limits)?;
    let mut knots = Vec::new();
    let mut at = 0usize;
    for &f in &g.frames {
        let end = (at + f as usize).min(g.samples.len());
        if end > at {
            let tail = hand.push(&g.samples[at..end]).map_err(|e| e.message().english())?;
            knots.extend(tail.final_knots.into_iter().map(adapter::knot));
        }
        at = end;
    }
    knots.extend(hand.flush().into_iter().map(adapter::knot));
    Ok(knots)
}

/// Ribbon ids far above those the map's own bookkeeping gives its layers and objects.
pub(crate) fn id(n: u64) -> Result<ObjectId, String> {
    ObjectId::from_raw((1 << 40) + n).ok_or_else(|| format!("no object id {n}"))
}

/// The view of a case: the gesture's samples (and, for marks, the strokes before it) with a margin
/// of the brush's half-width, its roughness and lattice halo and eight pixels.
fn view_of(scene: &Scene, recipe: &Recipe, zoom: f64, marks: bool) -> ViewRect {
    let s = scene.gesture.draw_scale() / zoom;
    let mut b = scene.gesture.at_zoom(zoom).bounds();
    if marks {
        for g in &scene.before {
            let c = g.at_zoom(zoom).bounds();
            b = [b[0].min(c[0]), b[1].min(c[1]), b[2].max(c[2]), b[3].max(c[3])];
        }
    }
    let px = |l: fantasymapcraft_brush_model::recipe::Length| match l {
        fantasymapcraft_brush_model::recipe::Length::Px(v) | fantasymapcraft_brush_model::recipe::Length::MapUnits(v) => v,
    };
    let amp: f64 = recipe
        .edge
        .iter()
        .map(|e| match e {
            fantasymapcraft_brush_model::recipe::EdgeTerm::Rough { amp, .. } => px(*amp),
            fantasymapcraft_brush_model::recipe::EdgeTerm::Feather { width, .. } => px(*width),
        })
        .sum();
    let margin = (px(recipe.body.size) / 2.0 + amp + 4.0 + 8.0) * s;
    let q = QUANTA_PER_MU as f64;
    let qpp = (q * s).round() as i64;
    ViewRect::around([((b[0] - margin) * q) as i64, ((b[1] - margin) * q) as i64, ((b[2] + margin) * q) as i64, ((b[3] + margin) * q) as i64], qpp.max(1))
}

/// Runs one case (see the [module](self) docs).
pub fn run_case(ctx: &mut Context<'_>, scene: &Scene, recipe: &Recipe, zoom: u32) -> CaseResult {
    let mut out = CaseResult {
        scene: scene.name.clone(),
        brush: recipe.id.as_str().to_owned(),
        zoom,
        handoffs: Vec::new(),
        notes: Vec::new(),
        error: None,
        evidence: None,
        isolation: Vec::new(),
        tail: None,
        press: None,
        consequence: None,
        temporal: None,
        stack: None,
    };
    let r = if recipe.lattice.is_some() && !scene.stack.is_empty() {
        Err("a stack is built under land only".to_owned())
    } else if recipe.lattice.is_some() {
        if scene.gesture.mode == Mode::Remove { eraser(ctx, scene, recipe, zoom, &mut out) } else { marks(ctx, scene, recipe, zoom, &mut out) }
    } else {
        land(ctx, scene, recipe, zoom, &mut out)
    };
    if let Err(e) = r {
        out.error = Some(e);
    }
    // A case that ended early leaves no consequence tiles in the atlas.
    ctx.wet.release();
    out
}

/// A scratch-only knot at the Hand's predicted tip (map units), after `last` (the newest
/// provisional or final knot): `Sampler::push` and the chain's tail take the predicted tip after
/// the provisional knots, and it is never stored.
fn predicted_knot(last: Option<&Knot>, predicted: &[Point]) -> Option<Knot> {
    let (k, p) = (last?, predicted.first()?);
    let q = QUANTA_PER_MU as f64;
    let (x, y) = ((p.x * q).round() as i64, (p.y * q).round() as i64);
    if (x, y) == (k.x, k.y) {
        return None;
    }
    let d = ((x - k.x) as f64).hypot((y - k.y) as f64).round().max(1.0) as i64;
    Some(Knot { x, y, u: k.u + d, ..*k })
}

/// The provisional knots of one frame with the predicted tip after them.
fn provisional(tail: fantasymapcraft_stroke::Tail, fresh: &[Knot], stored: &[Knot]) -> Vec<Knot> {
    let mut prov: Vec<Knot> = tail.provisional.into_iter().map(adapter::knot).collect();
    let last = prov.last().or(fresh.last()).or(stored.last()).copied();
    if let Some(k) = predicted_knot(last.as_ref(), &tail.predicted) {
        prov.push(k);
    }
    prov
}

struct Recorder<'a> {
    out: &'a mut CaseResult,
    draw_qpp: i64,
    pictures: bool,
}

/// The view's tile grid, anchored at the map's zoomed pixel grid as the canvas's tiles are.
fn tiles_of(view: &ViewRect) -> Tiles {
    Tiles { anchor: [view.origin[0].div_euclid(view.qpp), view.origin[1].div_euclid(view.qpp)] }
}

impl Recorder<'_> {
    /// Measures the handoff from `pair.0` to `pair.1` inside `pair.2`, made after `frame`, in
    /// `view`; `flush_px` is a flush's lag distance.
    fn add(&mut self, event: Event, what: impl Into<String>, frame: Option<usize>, view: &ViewRect, pair: (&Picture, &Picture, Rect), flush_px: Option<f64>) {
        let (before, after, rect) = pair;
        let measures = measure(before, after, rect, tiles_of(view));
        // B.3: 0.5 device px at the drawing zoom, in pixels of this view.
        let scale = self.draw_qpp as f64 / view.qpp as f64;
        let (boundary_bound, failures) = match flush_px {
            Some(lag) => {
                let bound = (lag + BOUNDARY_PX) * scale;
                (bound, if measures.boundary() > bound { vec![Criterion::Boundary] } else { Vec::new() })
            }
            None => (BOUNDARY_PX * scale, measures.failures(BOUNDARY_PX * scale)),
        };
        if self.pictures && !failures.is_empty() {
            let severity = (failures.len(), measures.boundary() / boundary_bound.max(1e-9));
            if self.out.evidence.as_ref().is_none_or(|e| e.severity < severity) {
                self.out.evidence = Some(Evidence { event, before: super::draw::crop(before, rect), after: super::draw::crop(after, rect), severity });
            }
        }
        self.out.handoffs.push(Handoff { event, what: what.into(), frame, view_qpp: view.qpp, rect, measures, boundary_bound, failures });
    }
}

fn shapes_empty() -> InkShapes {
    InkShapes { silhouette: MultiPolygon::empty(), levels: Vec::new(), stats: DryStats::default() }
}

/// The wet pass's look for each tone level alone (that level at tone 1), for its coverage mask;
/// empty when the look has one level at tone 1, whose opacity is its coverage. The samples do not
/// depend on the levels, so every overlay reads the same store.
fn level_looks(recipe: &Recipe, template: &Ribbon, budget: SampleBudget) -> Result<Vec<LatticeLook>, String> {
    let look = Look::new(recipe, template, PAPER_SEED).map_err(|e| e.message().english())?;
    let levels = look.levels();
    let Some(deposit) = recipe.deposit.as_ref() else { return Ok(Vec::new()) };
    if levels.len() == 1 && levels.first().is_some_and(|l| l.1 == 1.0) {
        return Ok(Vec::new());
    }
    deposit
        .levels
        .iter()
        .map(|l| {
            let mut alone = recipe.clone();
            let mut d = deposit.clone();
            d.levels = vec![fantasymapcraft_brush_model::recipe::Level { threshold: l.threshold, tone: 1.0 }];
            alone.deposit = Some(d);
            let look = Look::new(&alone, template, PAPER_SEED).map_err(|e| e.message().english())?;
            LatticeLook::new(&look, budget).map_err(|e| e.to_string())
        })
        .collect()
}

/// A mark stroke's drying while it is painted: its sampler, overlays and tiles.
struct MarkState<'a> {
    rid: ObjectId,
    look: Look,
    wet_look: LatticeLook,
    sampler: Sampler,
    /// The stroke as the canvas shows it (the levels at their tones).
    overlay: WetOverlay,
    /// One overlay per tone level alone (none for a single level at tone 1).
    level_overlays: Vec<(LatticeLook, WetOverlay)>,
    view: ViewRect,
    limits: Limits,
    dry_budget: DryBudget,
    /// The tip zone's reach, in quanta.
    reach: f64,
    ink: [u8; 4],
    paper: [u8; 4],
    touched: BTreeSet<BrushTile>,
    /// The tiles the overlays draw from their dry contours, with those shapes.
    dry: BTreeMap<BrushTile, InkShapes>,
    /// The overlays as last read back; `None` once they are drawn again.
    wet_now: Option<Picture>,
    rec: Recorder<'a>,
    /// The last frame's input: its final segments' count, its provisional segments and its tip
    /// (B.3 item 4 counts only what a frame adds to them as new input).
    final_before: usize,
    tail_before: Vec<fantasymapcraft_marks::LatticeSeg>,
    tip_before: Option<[f64; 2]>,
    /// B.3 item 4: what each presentation showed, and the time of the frame being drawn (a tile
    /// is held wet until `T_min` after its last change: the swap policy).
    shown: Presentations,
    now_ms: f64,
}

impl MarkState<'_> {
    /// The overlays' frame as drawn now: the canvas's colour and each level's coverage.
    fn wet(&mut self, wet: &mut Wet) -> Result<Picture, String> {
        if let Some(p) = &self.wet_now {
            return Ok(p.clone());
        }
        let rgba = wet.colour(&self.overlay, Mode::Add, self.ink, &[], self.paper)?;
        let levels = if self.level_overlays.is_empty() {
            vec![wet.coverage(&self.overlay)?]
        } else {
            self.level_overlays.iter().map(|(_, o)| wet.coverage(o)).collect::<Result<_, _>>()?
        };
        let p = Picture { width: self.view.width, height: self.view.height, rgba, levels };
        self.wet_now = Some(p.clone());
        Ok(p)
    }

    /// The frame shown now: the overlays, dried tiles drawn from their contours by the overlays
    /// themselves.
    fn shown(&mut self, wet: &mut Wet) -> Result<Picture, String> {
        self.wet(wet)
    }

    /// Every overlay told which tiles show their dry contours from now on (`dry`, with their
    /// shapes) and which their lattice again (`wet`).
    fn swap(&mut self, wet: &Wet, dry: &[(BrushTile, InkShapes)], rewet: &[BrushTile]) -> Result<(), String> {
        let all: Vec<Vec<fantasymapcraft_geom::MultiPolygon>> = dry.iter().map(|(_, s)| s.levels.iter().map(|l| l.shape.clone()).collect()).collect();
        let refs: Vec<(BrushTile, &[fantasymapcraft_geom::MultiPolygon])> = dry.iter().zip(&all).map(|((t, _), l)| (*t, l.as_slice())).collect();
        self.overlay.update_dry_tiles(&wet.gpu, &refs, rewet).map_err(|e| e.to_string())?;
        for (k, (_, o)) in self.level_overlays.iter_mut().enumerate() {
            let alone: Vec<(BrushTile, &[fantasymapcraft_geom::MultiPolygon])> =
                dry.iter().zip(&all).map(|((t, _), l)| (*t, l.get(k..k + 1).unwrap_or(&[]))).collect();
            o.update_dry_tiles(&wet.gpu, &alone, rewet).map_err(|e| e.to_string())?;
        }
        for t in rewet {
            self.dry.remove(t);
        }
        for (t, s) in dry {
            self.dry.insert(*t, s.clone());
        }
        self.wet_now = None;
        Ok(())
    }

    /// The lattice of the whole store as the wet pass draws it before any tile dries: overlays of
    /// their own, fed every stable page at once.
    fn lattice(&self, wet: &mut Wet) -> Result<Picture, String> {
        let tolerance = self.sampler.chain().evaluator().tolerance();
        let gpu = wet.gpu.clone();
        let fresh = |look: &LatticeLook, target: ObjectId| -> Result<WetOverlay, String> {
            let mut o = WetOverlay::new(&gpu, target, self.view.width, self.view.height, self.view.wet()?).map_err(|e| e.to_string())?;
            let update = LatticeUpdate { look, stable: self.sampler.store(), dirty: &[], scratch: Vec::new(), flat: Vec::new(), tolerance };
            o.update_lattice(&gpu, &update).map_err(|e| e.to_string())?;
            Ok(o)
        };
        let overlay = fresh(&self.wet_look, self.rid)?;
        let rgba = wet.colour(&overlay, Mode::Add, self.ink, &[], self.paper)?;
        let levels = if self.level_overlays.is_empty() {
            vec![wet.coverage(&overlay)?]
        } else {
            self.level_overlays.iter().map(|(look, o)| wet.coverage(&fresh(look, o.target())?)).collect::<Result<_, _>>()?
        };
        Ok(Picture { width: self.view.width, height: self.view.height, rgba, levels })
    }

    /// The dried tiles' shapes drawn by `render`, each over its own pixels, over `base`.
    fn rendered(&self, base: &Picture) -> Result<Picture, String> {
        let mut out = base.clone();
        for (t, shapes) in &self.dry {
            let rect = self.view.tile(*t);
            if !rect.is_empty() {
                out = patch(&out, &ink_picture(shapes, self.ink, self.paper, &self.view, rect)?, rect);
            }
        }
        Ok(out)
    }

    /// One frame after the sampler moved (`frame`), in the order a host follows: the ink-swap
    /// predicate asked of every touched tile on the new samples; tiles that are no longer ready
    /// wet again **before** the overlays draw the new samples (the handoff measured on the frame
    /// shown until then, so new ink is not counted as the handoff's); dry tiles whose pages were
    /// written dry again; then the overlays drawn, and tiles that became ready dry (measured on the
    /// new frame). `sealed` drops the tip zone and the tail.
    fn step(&mut self, frame: &fantasymapcraft_marks::Frame, n: Option<usize>, sealed: bool, wet: &mut Wet) -> Result<(), String> {
        let dirty = self.sampler.store_mut().drain_dirty();
        let fresh: BTreeSet<BrushTile> = tiles_reading(dirty.iter().copied(), self.look.pitch());
        self.touched.extend(fresh.iter().copied());
        let tip = if sealed {
            None
        } else {
            let at = self
                .sampler
                .tail()
                .last()
                .map(|s| s.capsule.b)
                .or_else(|| self.sampler.chain().stable_vertices().last().map(|v| [v.pos.x as f64, v.pos.y as f64]));
            at.map(|at| TipZone { at, reach: self.reach })
        };
        let sampled = self.sampler.waiting().start;
        let (mut rewet, mut redry, mut dries) = (Vec::new(), Vec::new(), Vec::new());
        let mut reached: BTreeSet<Cell> = BTreeSet::new();
        {
            let provisional = if sealed { &[][..] } else { self.sampler.tail() };
            let swap = SwapView { ribbon: self.rid, base: 0, segments: self.sampler.segments(), provisional, halo: self.look.halo(), tip };
            // B.3 item 4's new input, apart from readiness: the segments that became final in this
            // frame, the provisional segments the last frame did not have, and the tip zone if the
            // tip moved. A tail or tip that stayed as it was is not new input.
            let finals = self.sampler.segments().get(self.final_before..).unwrap_or(&[]);
            let moved = super::consequence::new_segments(&self.tail_before, provisional);
            let new_tip = tip.filter(|z| self.tip_before != Some(z.at));
            let input = SwapView { ribbon: self.rid, base: 0, segments: finals, provisional: &moved, halo: self.look.halo(), tip: new_tip };
            for &t in &self.touched {
                let now_ready = ready(&DryTile { tile: t, ribbon: self.rid, segments: sampled, base: 0, shapes: shapes_empty() }, &swap);
                // New input reached the tile: the predicate asked of this frame's new input alone.
                if !ready(&DryTile { tile: t, ribbon: self.rid, segments: 0, base: 0, shapes: shapes_empty() }, &input) {
                    reached.insert((t.x, t.y));
                }
                match (self.dry.contains_key(&t), now_ready) {
                    (true, false) => rewet.push(t),
                    (true, true) if fresh.contains(&t) => redry.push(t),
                    // B.3 item 4: a tile that changed state less than `T_min` ago stays wet (a
                    // re-wetting is never held: the tile's ink may change).
                    (false, true) if self.held(t) => {}
                    (false, true) => dries.push(t),
                    _ => {}
                }
            }
        }
        self.final_before = self.sampler.segments().len();
        self.tail_before = if sealed { Vec::new() } else { self.sampler.tail().to_vec() };
        self.tip_before = tip.map(|z| z.at);
        self.shown.reach(reached);
        for t in rewet {
            let rect = self.view.tile(t);
            let before = self.shown(wet)?;
            self.swap(wet, &[], &[t])?;
            let after = self.shown(wet)?;
            let area = rect.grown(1, self.view.width, self.view.height);
            self.rec.add(
                Event::DryToWet,
                "a dry tile is wet again (the tail or the tip reaches it): its contours give way to the lattice",
                n,
                &self.view,
                (&before, &after, area),
                None,
            );
        }
        let mut new_shapes = Vec::new();
        for t in redry {
            let shapes = ink_shapes(self.sampler.store(), &self.look, t, &self.limits, &self.dry_budget)
                .map_err(|e| format!("tile {t:?}: {}", e.message().english()))?;
            new_shapes.push((t, shapes));
        }
        if !new_shapes.is_empty() {
            self.swap(wet, &new_shapes, &[])?;
        }
        self.overlay.update_lattice(&wet.gpu, &LatticeUpdate::of_sampler(&self.wet_look, &self.sampler, frame, &dirty)).map_err(|e| e.to_string())?;
        for (look, o) in &mut self.level_overlays {
            o.update_lattice(&wet.gpu, &LatticeUpdate::of_sampler(look, &self.sampler, frame, &dirty)).map_err(|e| e.to_string())?;
        }
        self.wet_now = None;
        for t in dries {
            let rect = self.view.tile(t);
            if rect.is_empty() {
                continue;
            }
            let shapes = ink_shapes(self.sampler.store(), &self.look, t, &self.limits, &self.dry_budget)
                .map_err(|e| format!("tile {t:?}: {}", e.message().english()))?;
            let before = self.shown(wet)?;
            self.swap(wet, &[(t, shapes)], &[])?;
            let after = self.shown(wet)?;
            let area = rect.grown(1, self.view.width, self.view.height);
            self.rec.add(
                Event::WetToDry,
                "an ink tile dries: the overlay draws its dry contours instead of its lattice",
                n,
                &self.view,
                (&before, &after, area),
                None,
            );
        }
        Ok(())
    }

    /// B.3 item 4: the frame is presented at `t_ms` ([`Presentations::present`]).
    fn present(&mut self, t_ms: f64) {
        let cell = |t: &BrushTile| (t.x, t.y);
        self.shown.present(t_ms, self.dry.keys().map(cell).collect(), self.touched.iter().map(cell).collect());
    }

    /// Whether `tile` changed state less than `T_min` before the frame being drawn.
    fn held(&self, tile: BrushTile) -> bool {
        self.shown.held((tile.x, tile.y), self.now_ms)
    }

    /// After seal: when the next tile still held wet may dry, if any (every other tile is dry).
    fn next_release(&self) -> Option<f64> {
        self.touched
            .iter()
            .filter(|t| !self.dry.contains_key(t) && !self.view.tile(**t).is_empty())
            .filter_map(|t| self.shown.release((t.x, t.y)))
            .reduce(f64::min)
    }

    /// After seal, at `now_ms`: the tiles whose hold has passed dry, each a handoff.
    fn dry_held(&mut self, wet: &mut Wet) -> Result<(), String> {
        let due: Vec<BrushTile> =
            self.touched.iter().copied().filter(|t| !self.dry.contains_key(t) && !self.view.tile(*t).is_empty() && !self.held(*t)).collect();
        for t in due {
            let rect = self.view.tile(t);
            let shapes = ink_shapes(self.sampler.store(), &self.look, t, &self.limits, &self.dry_budget)
                .map_err(|e| format!("tile {t:?}: {}", e.message().english()))?;
            let before = self.shown(wet)?;
            self.swap(wet, &[(t, shapes)], &[])?;
            let after = self.shown(wet)?;
            let area = rect.grown(1, self.view.width, self.view.height);
            self.rec.add(
                Event::WetToDry,
                "an ink tile held wet at seal dries once T_min has passed since its last change (B.3 item 4)",
                None,
                &self.view,
                (&before, &after, area),
                None,
            );
        }
        Ok(())
    }

    /// Every overlay redrawn in `view`.
    fn set_view(&mut self, wet: &Wet, view: &ViewRect) -> Result<(), String> {
        let v = view.wet()?;
        self.overlay.set_view(&wet.gpu, v).map_err(|e| e.to_string())?;
        for (_, o) in &mut self.level_overlays {
            o.set_view(&wet.gpu, v).map_err(|e| e.to_string())?;
        }
        self.wet_now = None;
        Ok(())
    }
}

/// A mark stroke with a lattice look (see the [module](self) docs).
fn marks(ctx: &mut Context<'_>, scene: &Scene, recipe: &Recipe, zoom: u32, out: &mut CaseResult) -> Result<(), String> {
    let z = f64::from(zoom);
    let g = scene.gesture.at_zoom(z);
    let limits = ctx.limits;
    let view = view_of(scene, recipe, z, true);
    let rid = id(100)?;
    let template = ribbon_of(recipe, &g, rid, Vec::new())?;
    let look = Look::new(recipe, &template, PAPER_SEED).map_err(|e| e.message().english())?;
    let evaluator = Evaluator::new(recipe, g.draw_scale(), &Default::default(), Mu(MIN_FEATURE_MU)).map_err(|e| e.message().english())?;
    let body_budget = BodyBudget::of(&recipe.budget);
    let spine = Spine::new(evaluator.tolerance(), body_budget.max_chain_vertices, &limits).map_err(|e| e.message().english())?;
    let budget = sample_budget(ctx);
    let (mut hand, params) = hand_of(recipe, &g, &scene.hand, &limits)?;
    let taper = MouseOutTaper::new(&params, g.device, g.draw_scale());
    let out_taper = taper.as_ref().map(MouseOutTaper::as_out_taper);
    let reach = match recipe.body.end_taper.length {
        fantasymapcraft_brush_model::recipe::Length::Px(v) => v * g.draw_scale(),
        fantasymapcraft_brush_model::recipe::Length::MapUnits(v) => v,
    } * QUANTA_PER_MU as f64;
    let mut level_overlays = Vec::new();
    for (k, l) in level_looks(recipe, &template, budget)?.into_iter().enumerate() {
        let target = id(200 + k as u64)?;
        level_overlays.push((l, WetOverlay::new(&ctx.wet.gpu, target, view.width, view.height, view.wet()?).map_err(|e| e.to_string())?));
    }
    let nlevels = look.levels().len();
    let mut st = MarkState {
        rid,
        wet_look: LatticeLook::new(&look, budget).map_err(|e| e.to_string())?,
        sampler: Sampler::new(evaluator, spine, look.clone(), budget),
        overlay: WetOverlay::new(&ctx.wet.gpu, rid, view.width, view.height, view.wet()?).map_err(|e| e.to_string())?,
        level_overlays,
        view,
        limits,
        dry_budget: DryBudget::of(&recipe.budget),
        reach,
        ink: ctx.colours.ink,
        paper: ctx.colours.paper,
        touched: BTreeSet::new(),
        dry: BTreeMap::new(),
        wet_now: None,
        rec: Recorder { out, draw_qpp: view.qpp, pictures: ctx.pictures },
        look,
        final_before: 0,
        tail_before: Vec::new(),
        tip_before: None,
        shown: Presentations::default(),
        now_ms: 0.0,
    };
    let times = frame_times(&g);
    let mut knots: Vec<Knot> = Vec::new();
    let mut at = 0usize;
    for (n, &f) in g.frames.iter().enumerate() {
        let end = (at + f as usize).min(g.samples.len());
        if end == at {
            continue;
        }
        let tail = hand.push(&g.samples[at..end]).map_err(|e| e.message().english())?;
        at = end;
        let fresh: Vec<Knot> = tail.final_knots.iter().copied().map(adapter::knot).collect();
        let prov = provisional(tail, &fresh, &knots);
        let frame = st.sampler.push(&fresh, &prov, out_taper.as_ref()).map_err(|e| e.message().english())?;
        knots.extend(fresh);
        st.now_ms = times.get(n).copied().unwrap_or(0.0);
        st.step(&frame, Some(n), false, ctx.wet)?;
        st.present(st.now_ms);
    }
    let pen_up = times.last().copied().unwrap_or(0.0);
    st.now_ms = pen_up;
    // Pen-up: the flush (the predicted tip dropped, the Hand's held knots final).
    let lag = hand.lag().distance_px;
    let live = st.shown(ctx.wet)?;
    let flush: Vec<Knot> = hand.flush().into_iter().map(adapter::knot).collect();
    let frame = st.sampler.push(&flush, &[], out_taper.as_ref()).map_err(|e| e.message().english())?;
    knots.extend(flush);
    st.step(&frame, None, false, ctx.wet)?;
    let flushed = st.shown(ctx.wet)?;
    let whole = Rect::whole(view.width, view.height);
    st.rec.add(Event::Flush, "the Hand's flush at pen-up", None, &view, (&live, &flushed, whole), Some(lag));
    // Seal: the chain finished, every sample final, every tile dry.
    let mut frame = st.sampler.finish(out_taper.as_ref()).map_err(|e| e.message().english())?;
    st.step(&frame, None, true, ctx.wet)?;
    while !frame.flat_body.is_empty() {
        frame = st.sampler.finish(out_taper.as_ref()).map_err(|e| e.message().english())?;
        st.step(&frame, None, true, ctx.wet)?;
    }
    // Pen-up is one presentation: a host flushes and finishes the stroke in one step; the flush's
    // frame above is a handoff snapshot only.
    st.present(pen_up);
    let sealed = st.shown(ctx.wet)?;
    st.rec.add(Event::Seal, "pen-up frame against the frame after seal", None, &view, (&flushed, &sealed, whole), None);
    // Tiles held wet at seal (B.3 item 4) dry as their holds pass, each a frame of its own.
    while let Some(at) = st.next_release() {
        st.now_ms = at;
        st.dry_held(ctx.wet)?;
        st.present(at);
    }
    st.rec.out.temporal = Some(TemporalStats::of(&st.shown.frames));
    let sealed = st.shown(ctx.wet)?;
    // The diagnostic: each side against the exact-area reference in its own composition, and the
    // two compositions against each other. Once the holds have passed every tile is dry, so the
    // overlay shows the contours; the lattice is drawn on overlays of its own.
    let lattice = st.lattice(ctx.wet)?;
    let rendered = st.rendered(&sealed)?;
    let near = [&lattice, &sealed, &rendered];
    let pointwise = reference_picture(st.sampler.store(), &st.look, &view, st.ink, st.paper, &near, Composition::Pointwise);
    let by_area = reference_picture(st.sampler.store(), &st.look, &view, st.ink, st.paper, &near, Composition::ByArea);
    for (what, reference, side) in [
        ("the lattice (wet before a tile dries) against the pointwise reference (its antialiasing)", &pointwise, &lattice),
        ("the dry contours on the GPU against the by-area reference (fitting, grid and its area coverage)", &by_area, &sealed),
        ("the dry contours drawn by render against the by-area reference (fitting, grid and area antialiasing)", &by_area, &rendered),
        ("the dry contours on the GPU against render's drawing of them (rasterisation alone)", &rendered, &sealed),
        ("the by-area reference against the pointwise one (composition alone)", &pointwise, &by_area),
    ] {
        st.rec.out.isolation.push((what.to_owned(), measure(reference, side, whole, tiles_of(&view))));
    }
    // Commit: the tiles dried as painted against the painted builder's whole ribbon.
    let ribbon = ribbon_of(recipe, &g, rid, knots)?;
    let object = Object { kind: PaintedKind::MarkGroup, base: None, entries: vec![entry(ribbon)?], outline: Outline::empty() };
    let (committed, notices) = dry_picture(&object, &ctx.pack, ctx.look, &view, nlevels)?;
    st.rec.out.notes.extend(notices);
    st.rec.add(Event::Commit, "tiles dried while painting against the whole ribbon's dry ink", None, &view, (&sealed, &committed, whole), None);
    // A view change: zoomed in four times about the stroke's middle.
    let zoomed = view.zoomed((view.qpp / 4).max(1), middle(&g));
    st.set_view(ctx.wet, &zoomed)?;
    let redrawn = st.wet(ctx.wet)?;
    let (dry, notices) = dry_picture(&object, &ctx.pack, ctx.look, &zoomed, nlevels)?;
    st.rec.out.notes.extend(notices.into_iter().map(|n| format!("(after the view change) {n}")));
    st.rec.add(Event::ViewChange, VIEW_CHANGE, None, &zoomed, (&redrawn, &dry, Rect::whole(zoomed.width, zoomed.height)), None);
    Ok(())
}

/// The land's isolation entries (P1-C2), at the committed wet→dry handoff.
pub const LAND_SAME: &str = "land: the worker's edge drawn by render against the painted builder's";
pub const LAND_COVERAGE: &str = "land: the wet fill (8 samples) against the worker's edge drawn by render (area)";
/// Land edge v2's: the wet fill of the committed edge (by exact area, no zone) against `render`'s.
pub const LAND_COVERAGE_AREA: &str = "land: the wet fill (exact area) against the worker's edge drawn by render (area)";

const VIEW_CHANGE: &str = "zoomed in 4×: the wet overlay redrawn against the dry frame drawn afresh";

/// The middle of a gesture, in quanta: its middle sample.
fn middle(g: &Gesture) -> [f64; 2] {
    let q = QUANTA_PER_MU as f64;
    g.samples.get(g.samples.len() / 2).map_or([0.0, 0.0], |s| [s.x * q, s.y * q])
}

/// The eraser's frame: the target's dry tiles taken `× (1 − coverage)` by the overlay, over the
/// paper, with each level of the target's dry ink (`before_levels`) taken the same way on the CPU,
/// as the compositor takes the own tiles.
fn erased(wet: &mut Wet, overlay: &WetOverlay, own: &[Placed], paper: [u8; 4], before_levels: &[Vec<u8>]) -> Result<Picture, String> {
    let rgba = wet.colour(overlay, Mode::Remove, [0; 4], own, paper)?;
    let cov = wet.coverage(overlay)?;
    let levels =
        before_levels.iter().map(|l| l.iter().zip(&cov).map(|(v, c)| (f64::from(*v) * (1.0 - f64::from(*c) / 255.0)).round() as u8).collect()).collect();
    Ok(Picture { width: overlay.width(), height: overlay.height(), rgba, levels })
}

/// An eraser across a mark group (see the [module](self) docs).
fn eraser(ctx: &mut Context<'_>, scene: &Scene, recipe: &Recipe, zoom: u32, out: &mut CaseResult) -> Result<(), String> {
    let z = f64::from(zoom);
    let g = scene.gesture.at_zoom(z);
    let limits = ctx.limits;
    let view = view_of(scene, recipe, z, true);
    let mut entries = Vec::new();
    for (n, b) in scene.before.iter().enumerate() {
        let b = b.at_zoom(z);
        let k = knots_of(recipe, &b, &scene.hand, &limits)?;
        entries.push(entry(ribbon_of(recipe, &b, id(10 + n as u64)?, k)?)?);
    }
    let template = ribbon_of(recipe, &scene.before.first().map_or(g.clone(), |b| b.at_zoom(z)), id(10)?, Vec::new())?;
    let look = Look::new(recipe, &template, PAPER_SEED).map_err(|e| e.message().english())?;
    let nlevels = look.levels().len();
    let before = Object { kind: PaintedKind::MarkGroup, base: None, entries: entries.clone(), outline: Outline::empty() };
    let layer = dry_layer(&before, &ctx.pack, ctx.look, &view)?;
    let own: Vec<Placed> = ctx.wet.own_tiles(&layer)?;
    let before_levels = level_masks(&before, &ctx.pack, ctx.look, &view, nlevels)?;
    let rid = id(100)?;
    let evaluator = Evaluator::new(recipe, g.draw_scale(), &Default::default(), Mu(MIN_FEATURE_MU)).map_err(|e| e.message().english())?;
    let body_budget = BodyBudget::of(&recipe.budget);
    let spine = Spine::new(evaluator.tolerance(), body_budget.max_chain_vertices, &limits).map_err(|e| e.message().english())?;
    let tolerance = evaluator.tolerance();
    let mut chain = IncrementalChain::new(evaluator, spine);
    let (mut hand, params) = hand_of(recipe, &g, &scene.hand, &limits)?;
    let taper = MouseOutTaper::new(&params, g.device, g.draw_scale());
    let out_taper = taper.as_ref().map(MouseOutTaper::as_out_taper);
    let mut overlay = WetOverlay::new(&ctx.wet.gpu, rid, view.width, view.height, view.wet()?).map_err(|e| e.to_string())?;
    let mut rec = Recorder { out, draw_qpp: view.qpp, pictures: ctx.pictures };
    let mut knots = Vec::new();
    let mut at = 0usize;
    let paper = ctx.colours.paper;
    for &f in &g.frames {
        let end = (at + f as usize).min(g.samples.len());
        if end == at {
            continue;
        }
        let tail = hand.push(&g.samples[at..end]).map_err(|e| e.message().english())?;
        at = end;
        let fresh: Vec<Knot> = tail.final_knots.into_iter().map(adapter::knot).collect();
        let prov: Vec<Knot> = tail.provisional.into_iter().map(adapter::knot).collect();
        let (_, tail_vertices) = chain.push_with_tail(&fresh, &prov, out_taper.as_ref()).map_err(|e| e.message().english())?;
        knots.extend(fresh);
        let stable = chain.stable_vertices();
        let mut vertices = stable.get(..stable.len().saturating_sub(1)).unwrap_or_default().to_vec();
        vertices.extend(tail_vertices);
        let q = QUANTA_PER_MU as f64;
        let predicted = tail.predicted.first().map(|p| [p.x * q, p.y * q]);
        overlay
            .update(&ctx.wet.gpu, &fantasymapcraft_brush::Chain { vertices, stable_segments: chain.stable_segments() }, tolerance, predicted)
            .map_err(|e| e.to_string())?;
    }
    let lag = hand.lag().distance_px;
    let live = erased(ctx.wet, &overlay, &own, paper, &before_levels)?;
    let flush: Vec<Knot> = hand.flush().into_iter().map(adapter::knot).collect();
    chain.push(&flush, out_taper.as_ref()).map_err(|e| e.message().english())?;
    knots.extend(flush);
    let c = chain.chain(&[], out_taper.as_ref()).map_err(|e| e.message().english())?;
    overlay.update(&ctx.wet.gpu, &c, tolerance, None).map_err(|e| e.to_string())?;
    let flushed = erased(ctx.wet, &overlay, &own, paper, &before_levels)?;
    let whole = Rect::whole(view.width, view.height);
    rec.add(Event::Flush, "the Hand's flush at pen-up", None, &view, (&live, &flushed, whole), Some(lag));
    chain.finish(out_taper.as_ref()).map_err(|e| e.message().english())?;
    let c = chain.chain(&[], out_taper.as_ref()).map_err(|e| e.message().english())?;
    overlay.update(&ctx.wet.gpu, &c, tolerance, None).map_err(|e| e.to_string())?;
    let sealed = erased(ctx.wet, &overlay, &own, paper, &before_levels)?;
    rec.add(Event::Seal, "pen-up frame against the frame after seal", None, &view, (&flushed, &sealed, whole), None);
    entries.push(entry(ribbon_of(recipe, &g, rid, knots)?)?);
    let object = Object { kind: PaintedKind::MarkGroup, base: None, entries, outline: Outline::empty() };
    let (dry, notices) = dry_picture(&object, &ctx.pack, ctx.look, &view, nlevels)?;
    rec.out.notes.extend(notices);
    rec.add(Event::WetToDry, "the erased target's tiles dry (whole stroke)", None, &view, (&sealed, &dry, whole), None);
    // A view change: the target's own tiles drawn afresh at the new view, the eraser redrawn.
    let zoomed = view.zoomed((view.qpp / 4).max(1), middle(&g));
    overlay.set_view(&ctx.wet.gpu, zoomed.wet()?).map_err(|e| e.to_string())?;
    let own = ctx.wet.own_tiles(&dry_layer(&before, &ctx.pack, ctx.look, &zoomed)?)?;
    let before_levels = level_masks(&before, &ctx.pack, ctx.look, &zoomed, nlevels)?;
    let redrawn = erased(ctx.wet, &overlay, &own, paper, &before_levels)?;
    let (dry, notices) = dry_picture(&object, &ctx.pack, ctx.look, &zoomed, nlevels)?;
    rec.out.notes.extend(notices.into_iter().map(|n| format!("(after the view change) {n}")));
    rec.add(Event::ViewChange, VIEW_CHANGE, None, &zoomed, (&redrawn, &dry, Rect::whole(zoomed.width, zoomed.height)), None);
    Ok(())
}

/// A land stroke over the strokes before it, with the wet edge `ctx.land` says.
fn land(ctx: &mut Context<'_>, scene: &Scene, recipe: &Recipe, zoom: u32, out: &mut CaseResult) -> Result<(), String> {
    match ctx.land {
        LandWet::Displaced => land_displaced(ctx, scene, recipe, zoom, out),
        LandWet::WorkerTail { lag } => land_tail(ctx, scene, recipe, zoom, lag, false, out),
        LandWet::Joined { lag } => land_tail(ctx, scene, recipe, zoom, lag, true, out),
    }
}

/// The stack a land gesture is painted onto ([`super::stack::build`]), its report kept in `out`;
/// `None` when a step is not built yet.
fn land_before(ctx: &Context<'_>, scene: &Scene, recipe: &Recipe, z: f64, out: &mut CaseResult) -> Result<Option<Stack>, String> {
    let (stack, report) = super::stack::build_with(scene, recipe, z, &ctx.limits, &ctx.hooks)?;
    if stack.is_none() {
        out.notes.push(format!("not yet: {}", report.not_yet().join("; ")));
    }
    out.stack = Some(report);
    Ok(stack)
}

/// Records in `out`'s stack report the land of `dry`, the committed scene drawn dry.
fn painted(out: &mut CaseResult, dry: &Picture) {
    if let Some(stack) = out.stack.as_mut() {
        stack.painted = Some(dry.levels.first().map_or(0, |l| l.iter().map(|v| u64::from(*v)).sum()));
    }
}

/// The time of each frame of `g`: its last sample's, in milliseconds.
///
/// A frame without samples (the pen held still) is spread evenly between the frames with samples
/// around it, and after the last one at the median interval between frames with samples (the feel
/// rig's paced replay does the same, `feelrig::replay::frame_times`).
fn frame_times(g: &Gesture) -> Vec<f64> {
    let mut at = 0usize;
    let known: Vec<Option<f64>> = g
        .frames
        .iter()
        .map(|&f| {
            let end = (at + f as usize).min(g.samples.len());
            let t = if end > at { g.samples.get(end - 1).map(|s| s.t_ms) } else { None };
            at = end;
            t
        })
        .collect();
    let mut steps: Vec<f64> = known.iter().flatten().zip(known.iter().flatten().skip(1)).map(|(a, b)| b - a).collect();
    steps.sort_by(f64::total_cmp);
    let step = steps.get(steps.len() / 2).copied().unwrap_or(16.0);
    let first = g.samples.first().map_or(0.0, |s| s.t_ms);
    let mut out: Vec<f64> = Vec::with_capacity(known.len());
    let mut i = 0;
    while i < known.len() {
        if let Some(Some(t)) = known.get(i) {
            out.push(*t);
            i += 1;
            continue;
        }
        let before = out.last().copied().unwrap_or(first);
        let j = (i..known.len()).find(|&j| known.get(j).is_some_and(Option::is_some)).unwrap_or(known.len());
        let after = known.get(j).copied().flatten();
        for k in 1..=(j - i) {
            out.push(match after {
                Some(b) => before + (b - before) * k as f64 / ((j - i) as f64 + 1.0),
                None => before + step * k as f64,
            });
        }
        i = j;
    }
    out
}

/// One revision's input to the worker: its frame's time, how many stable vertices, its tail.
struct TailInput {
    t_ms: f64,
    stable: usize,
    tail: Vec<ChainVertex>,
}

/// The worker of a case as it is simulated: one thread taking the newest revision whenever it is
/// free ([`LandWet::WorkerTail`] with no fixed lag), or each revision `lag` frames late.
struct Sim {
    worker: TailWorker,
    lag: Option<u32>,
    /// When the worker is free next, ms.
    free: f64,
    done: u64,
    /// Results computed and when they are ready, not offered yet.
    pending: Vec<(f64, TailResult)>,
    board: TailBoard<std::sync::Arc<TailResult>>,
    stats: TailStats,
}

impl Sim {
    fn compute(&mut self, revision: u64, input: &TailInput, stable: &[ChainVertex]) -> Result<(TailResult, f64), String> {
        let started = std::time::Instant::now();
        let r = self.worker.compute(revision, stable.get(..input.stable).unwrap_or(stable), &input.tail).map_err(|e| e.message().english())?;
        let ms = started.elapsed().as_secs_f64() * 1000.0;
        self.stats.compute_ms.push(ms);
        Ok((r, ms))
    }

    /// Runs the worker up to the display of revision `now` (inputs `1..=now`), and shows.
    fn run_to(&mut self, now: u64, t_now: f64, inputs: &[TailInput], stable: &[ChainVertex]) -> Result<std::sync::Arc<TailResult>, String> {
        match self.lag {
            Some(lag) => {
                let want = now.saturating_sub(u64::from(lag));
                if want > self.done
                    && let Some(input) = inputs.get(want as usize - 1)
                {
                    let (r, _) = self.compute(want, input, stable)?;
                    self.done = want;
                    self.pending.push((t_now, r));
                }
            }
            None => {
                while self.done < now {
                    let Some(next) = inputs.get(self.done as usize) else { break };
                    let start = self.free.max(next.t_ms);
                    if start > t_now {
                        break;
                    }
                    // The newest revision there is when the worker starts.
                    let j = (self.done as usize..now as usize).rev().find(|&k| inputs.get(k).is_some_and(|i| i.t_ms <= start)).unwrap_or(self.done as usize);
                    let Some(input) = inputs.get(j) else { break };
                    let (r, ms) = self.compute(j as u64 + 1, input, stable)?;
                    self.free = start + ms;
                    self.done = j as u64 + 1;
                    self.pending.push((self.free, r));
                }
            }
        }
        let (ready, later): (Vec<_>, Vec<_>) = std::mem::take(&mut self.pending).into_iter().partition(|(t, _)| *t <= t_now);
        self.pending = later;
        for (_, r) in ready {
            let revision = r.revision;
            self.board.offer(revision, std::sync::Arc::new(r));
        }
        let (shown, result) = self.board.show(now).map(|(r, t)| (r, std::sync::Arc::clone(t))).ok_or("no result to show")?;
        let t_shown = if shown == 0 { inputs.first().map_or(0.0, |i| i.t_ms) } else { inputs.get(shown as usize - 1).map_or(0.0, |i| i.t_ms) };
        self.stats.lags.push(if shown >= now { (0, 0.0) } else { (now - shown, t_now - t_shown) });
        Ok(result)
    }
}

// Shared by stroke replay and the constructed geometry test entry below.
fn account_rim(
    wet: &MultiPolygon,
    validated: &MultiPolygon,
    zone: &MultiPolygon,
    view: &ViewRect,
    rings_kept: u64,
    stats: &mut TailStats,
    limits: &Limits,
) -> Result<bool, String> {
    let bb = fantasymapcraft_geom::BooleanBudget::default();
    let geom = |e: fantasymapcraft_geom::GeomError| e.to_string();
    let outside = fantasymapcraft_geom::boolean(validated, zone, fantasymapcraft_geom::BoolOp::Difference, limits, &bb).map_err(geom)?;
    let inside = fantasymapcraft_geom::boolean(wet, zone, fantasymapcraft_geom::BoolOp::Intersection, limits, &bb).map_err(geom)?;
    let joined = fantasymapcraft_geom::boolean(&outside, &inside, fantasymapcraft_geom::BoolOp::Union, limits, &bb).map_err(geom)?;
    let topology = |r: &MultiPolygon| (r.polygons().len(), r.polygons().iter().map(|p| p.holes().len()).sum::<usize>());
    let ((mut jc, jh), (mut wc, wh), (mut vc, vh)) = (topology(&joined), topology(wet), topology(validated));
    stats.rim_frames += 1;
    // Polygons that only touch (a pinch where the rim meets a coast it nearly follows, which a
    // boolean keeps apart) are one part in the drawn frame: counted so (fix round 2).
    let flagged = jc > wc.max(vc) || jh > wh.max(vh);
    if jc > wc.max(vc) {
        let tol = 1.0;
        let plain = jc;
        (jc, wc, vc) = (parts_touching(&joined, tol), parts_touching(wet, tol), parts_touching(validated, tol));
        if jc <= wc.max(vc) && jh <= wh.max(vh) {
            stats.rim_pinches += 1;
            stats
                .rim_events
                .push(format!("frame {}: a pinch, not a part: {plain} polygons of the joined land, {jc} parts once touching ones are one", stats.lags.len()));
        }
    }
    if jc > wc.max(vc) || jh > wh.max(vh) {
        stats.rim_topology += 1;
        // The smallest part and hole of the joined land, in px² at the drawing zoom.
        let px2 = (view.qpp as f64).powi(2);
        let area = |r: &fantasymapcraft_geom::Ring| (r.twice_area().unsigned_abs() as f64) / 2.0 / px2;
        let part = joined.polygons().iter().map(|p| area(p.outer())).fold(f64::INFINITY, f64::min);
        let hole = joined.polygons().iter().flat_map(|p| p.holes()).map(area).fold(f64::INFINITY, f64::min);
        stats.rim_events.push(format!(
                "frame {}: joined {jc} parts {jh} holes, displaced {wc}/{wh}, validated {vc}/{vh}; smallest part {part:.1} px², smallest hole {hole:.1} px²; the result gave back {} rings as stored",
                stats.lags.len(),
                rings_kept
            ));
    }
    Ok(flagged)
}

/// Test support for deliberate rim geometry, bypassing the Hand and recipe-dependent outline.
/// `edges` are the displaced edge, validated edge and zone, in that order.
// Integration tests cannot reach the private accounting closure through a constructed outline.
#[doc(hidden)]
pub fn constructed_join(wet: &mut Wet, edges: [&MultiPolygon; 3], view: &ViewRect, out: &mut CaseResult) -> Result<(TailStats, Option<Picture>), String> {
    let [displaced, validated, zone] = edges;
    let mut stats = TailStats::default();
    let flagged = account_rim(displaced, validated, zone, view, 0, &mut stats, &Limits::default())?;
    if flagged {
        let loops: Vec<_> = displaced.rings().map(|r| r.points().to_vec()).collect();
        let geometry = fantasymapcraft_region::EdgeGeometry::filled(&loops, Owner::Entry(id(10_000)?), fantasymapcraft_region::FillRule::NonZero);
        let mut overlay = WetOverlay::new(&wet.gpu, id(10_000)?, view.width, view.height, view.wet()?).map_err(|e| e.to_string())?;
        overlay.update_land(&wet.gpu, &LandFrame { displaced: &geometry, validated, zone, factors: None }).map_err(|e| e.to_string())?;
        let (colour, paper) = ([90, 70, 48, 255], [240, 230, 208, 255]);
        let drawn = Picture {
            width: view.width,
            height: view.height,
            rgba: wet.colour(&overlay, Mode::Add, colour, &[], paper)?,
            levels: vec![wet.coverage(&overlay)?],
        };
        let whole = Rect::whole(view.width, view.height);
        let alone = [region_picture(validated.clone(), colour, paper, view, whole)?, region_picture(displaced.clone(), colour, paper, view, whole)?];
        if judge_join(out, 0, view.qpp, view, &drawn, &[&alone[0], &alone[1]], true) {
            stats.rim_drawn_parts += 1;
            stats.rim_events.push("frame 0: the drawn frame has a part or a hole neither edge has alone (a failing handoff)".into());
        }
        return Ok((stats, Some(drawn)));
    }
    Ok((stats, None))
}

/// A land stroke whose wet edge is the worker's rough edge behind a smooth tip (P1-C2), or, when
/// `joined`, rough to the pen and validated behind it (land edge v2; see the [module](self) docs).
fn land_tail(ctx: &mut Context<'_>, scene: &Scene, recipe: &Recipe, zoom: u32, lag: Option<u32>, joined: bool, out: &mut CaseResult) -> Result<(), String> {
    let z = f64::from(zoom);
    let g = scene.gesture.at_zoom(z);
    let limits = ctx.limits;
    let view = view_of(scene, recipe, z, false);
    let body_budget = BodyBudget::of(&recipe.budget);
    let Some(Stack { mut entries, base: stack_base, outline, mut styles }) = land_before(ctx, scene, recipe, z, out)? else { return Ok(()) };
    let rid = id(10_000)?;
    let template = ribbon_of(recipe, &g, rid, Vec::new())?;
    styles.insert(Owner::Entry(rid), EdgeStyle::of(recipe, template.seed, template.draw_scale, &template.overrides).map_err(|e| e.message().english())?);
    let evaluator = Evaluator::new(recipe, g.draw_scale(), &Default::default(), Mu(MIN_FEATURE_MU)).map_err(|e| e.message().english())?;
    let spine = Spine::new(evaluator.tolerance(), body_budget.max_chain_vertices, &limits).map_err(|e| e.message().english())?;
    let lod = EdgeLod { mu_per_px: view.qpp as f64 / 1024.0 };
    let say = |e: fantasymapcraft_brush::BrushError| e.message().english();
    let base = derive_edge(&outline, &styles, lod, &limits, &EdgeBudget::default(), None).map_err(say)?;
    let worker = TailWorker::new(TailSetup {
        committed: outline.clone(),
        owner: rid,
        mode: g.mode,
        recipe,
        evaluator: &evaluator,
        styles: styles.clone().into(),
        lod,
        limits,
        body: body_budget,
        edge: EdgeBudget::default(),
    })
    .map_err(say)?
    // The committed edge handed over, as the engine hands its look's (P1b-O4c-c).
    .with_edge(&base);
    // Land edge v2's results are not calmed (fix round 4): P1-C2's smooth tip needs the calm.
    let worker = if joined { worker.without_calm() } else { worker };
    let tip = Tip::new(rid, g.mode, &evaluator, &limits, body_budget);
    let own = styles.get(&Owner::Entry(rid)).copied().ok_or("no style for the stroke")?;
    let join = Join::new(&evaluator, &styles, &outline, g.mode, &limits, body_budget);
    // The largest amplitude of the stack: how far a rim crossing looks for the other edge.
    let top = styles.values().map(EdgeStyle::limited_amp).filter(|a| a.is_finite()).fold(0.0, f64::max);
    let factor_cap = ctx.factor_cap;
    // The UI thread's speculative outline (land edge v2): what the GPU displaces near the pen.
    let mut ui = Speculative::new(outline.clone(), rid, g.mode, recipe, &evaluator, &limits, body_budget).map_err(say)?;
    // The land drawn dry before the stroke: what the existing coast must look like (D64).
    let land_before = region_picture(base.region_in(None), ctx.colours.land, ctx.colours.paper, &view, Rect::whole(view.width, view.height))?;
    let mut press = PressStats::default();
    // B.3a: the water line (and coast treatment) of the land shown, as a consequence layer on the
    // compositor.
    // The base set is revision 0, the board's result before any input.
    let mut b3a = B3a { revision: Some(0), ..B3a::default() };
    // The case's look: its coast table, if it has one, round the land (R5 CO1b B2).
    let water_look = super::draw::with_coast(ctx.water, scene.coast)?;
    match super::consequence::layer_style(&water_look, PAPER_SEED, lod).and_then(|style| Layer::new(ctx.wet, view, style, rid, &base)) {
        Ok(layer) => b3a.layer = Some(layer),
        Err(e) => b3a.failed = Some(ConsequenceStats { error: Some(e), ..ConsequenceStats::default() }),
    }
    let board = TailBoard::with_base(std::sync::Arc::new(TailResult::base(outline.clone(), base)));
    let mut sim = Sim { worker, lag, free: f64::NEG_INFINITY, done: 0, pending: Vec::new(), board, stats: TailStats::default() };
    let mut chain = IncrementalChain::new(evaluator.clone(), spine);
    let (mut hand, params) = hand_of(recipe, &g, &scene.hand, &limits)?;
    let taper = MouseOutTaper::new(&params, g.device, g.draw_scale());
    let out_taper = taper.as_ref().map(MouseOutTaper::as_out_taper);
    let mut overlay = WetOverlay::new(&ctx.wet.gpu, rid, view.width, view.height, view.wet()?).map_err(|e| e.to_string())?;
    overlay.set_factor_cap(factor_cap);
    let (colour, paper) = (ctx.colours.land, ctx.colours.paper);
    let whole = Rect::whole(view.width, view.height);
    let amp = own.limited_amp();
    let no_edge = edge_geometry(&Outline::empty(), &styles, lod, &EdgeBudget::default()).map_err(say)?;
    let land_draw_ms = std::cell::RefCell::new(Vec::<f64>::new());
    // What the wet pass draws for a frame whose chain is `stable` and `tail` over `result`: the tip
    // over it (P1-C2), or (land edge v2) the frame's outline `frame` displaced inside the zone and
    // the result's edge by area outside it.
    let fill = |result: &TailResult,
                stable: &[ChainVertex],
                tail: &[ChainVertex],
                frame: Option<(&Outline, &MultiPolygon)>,
                overlay: &mut WetOverlay,
                wet: &mut Wet|
     -> Result<Picture, String> {
        if joined {
            let validated = result.region();
            let (displaced, zone) = match frame {
                Some((o, z)) if !z.is_empty() => (edge_geometry(o, &styles, lod, &EdgeBudget::default()).map_err(say)?, z.clone()),
                _ => (no_edge.clone(), MultiPolygon::empty()),
            };
            let factors = result.detailed.factors();
            let frame = LandFrame { displaced: &displaced, validated: &validated, zone: &zone, factors: Some((result.revision, &factors)) };
            // The whole land drawn in the overlay (fix round 6: it takes the land tiles' place):
            // its cost, the CPU's preparation and the GPU's work, waited for.
            let started = std::time::Instant::now();
            let report = overlay.update_land(&wet.gpu, &frame).map_err(|e| e.to_string())?;
            wet.gpu.device().poll(wgpu::PollType::wait_indefinitely()).map_err(|e| e.to_string())?;
            land_draw_ms.borrow_mut().push(started.elapsed().as_secs_f64() * 1000.0);
            if !report.displaced && !zone.is_empty() {
                return Err("the wet edge was drawn undisplaced (past its work bound)".into());
            }
            // The rim is measured on what is drawn: factored exactly when the factors fit.
            if !zone.is_empty() && report.factored != factors_drawn(&factors, overlay.factor_cap(), &displaced) {
                return Err(format!("the GPU drew the frame {}factored, unlike the measure", if report.factored { "" } else { "un" }));
            }
        } else {
            let geometry = tip.fill(result, stable, tail).map_err(say)?;
            overlay.update_region(&wet.gpu, &geometry).map_err(|e| e.to_string())?;
        }
        let rgba = wet.colour(overlay, Mode::Add, colour, &[], paper)?;
        Ok(Picture { width: overlay.width(), height: overlay.height(), rgba, levels: vec![wet.coverage(overlay)?] })
    };
    // Where the frame stays wet: the tip and the result's calmed zone (or the join's zone), grown
    // by an amplitude and rounded out to the canvas's tiles.
    let tiles = tiles_of(&view);
    let snap_rect = |zone: GridRect| -> Rect {
        let px = view.pixels_of(zone);
        let snap = |v: u32, a: i64, up: bool| -> u32 {
            let t = i64::from(super::measure::TILE_PX);
            let g = i64::from(v) + a;
            let s = if up { (g + t - 1).div_euclid(t) * t } else { g.div_euclid(t) * t };
            (s - a).clamp(0, i64::from(u32::MAX)) as u32
        };
        Rect {
            x0: snap(px.x0, tiles.anchor[0], false).min(view.width),
            y0: snap(px.y0, tiles.anchor[1], false).min(view.height),
            x1: snap(px.x1, tiles.anchor[0], true).min(view.width),
            y1: snap(px.y1, tiles.anchor[1], true).min(view.height),
        }
    };
    let wet_zone = |result: &TailResult, calm: &[ChainVertex], stable: &[ChainVertex], tail: &[ChainVertex]| -> Result<Option<Rect>, String> {
        let loops = tip.loops(result.stable, stable, tail).map_err(say)?;
        let mut zone = loops.iter().flatten().fold(None::<GridRect>, |b, p| Some(b.map_or(GridRect::new(*p, *p), |b| b.union(GridRect::new(*p, *p)))));
        // The result's own calm: its provisional tail as computed (its calm discs and fade).
        let fade = fantasymapcraft_region::tail::CALM_FADE_AMPS * amp;
        for v in calm {
            let r = (v.radius + fade + amp).ceil() as i64;
            let b = GridRect::new(GridPoint::new(v.pos.x - r, v.pos.y - r), GridPoint::new(v.pos.x + r, v.pos.y + r));
            zone = Some(zone.map_or(b, |z| z.union(b)));
        }
        Ok(zone.map(snap_rect))
    };
    let mut rec = Recorder { out, draw_qpp: view.qpp, pictures: ctx.pictures };
    let frames = g.frames.clone();
    let times = frame_times(&g);
    let measured: BTreeSet<usize> = [frames.len() / 4, frames.len() / 2, frames.len() * 3 / 4].into_iter().collect();
    let mut inputs: Vec<TailInput> = Vec::new();
    let (mut knots, mut at, mut last_prov) = (Vec::<Knot>::new(), 0usize, Vec::<Knot>::new());
    // Land edge v2: the frame's outline and the zone over the result shown, as the UI computes them.
    let mut frame_of = |shown: &TailResult, stable: &[ChainVertex], tail: &[ChainVertex], stats: &mut TailStats| -> Result<(Outline, Zone), String> {
        let started = std::time::Instant::now();
        let spec = ui.frame(stable, tail).map_err(say)?;
        let geometry_ms = {
            let t = std::time::Instant::now();
            edge_geometry(&spec.applied.outline, &styles, lod, &EdgeBudget::default()).map_err(say)?;
            t.elapsed().as_secs_f64() * 1000.0
        };
        let spec_ms = started.elapsed().as_secs_f64() * 1000.0 - geometry_ms;
        let t = std::time::Instant::now();
        let zone = join.zone(shown, stable, tail).map_err(say)?;
        stats.zone_ms.push(t.elapsed().as_secs_f64() * 1000.0);
        stats.zone_vertices.push(zone.vertices);
        stats.zone_capped += usize::from(zone.capped);
        stats.zone_unchecked += zone.unchecked;
        stats.ui_ms.push(spec_ms + geometry_ms);
        Ok((spec.applied.outline, zone))
    };
    let rim = |frame: &Outline, zone: &Zone, shown: &TailResult, stats: &mut TailStats| -> Result<Option<MultiPolygon>, String> {
        if zone.region.is_empty() {
            return Ok(None);
        }
        let samples = boundary_samples(frame, &styles, lod, &EdgeBudget::default()).map_err(say)?;
        // The displaced edge as the GPU draws it: the displacement times the result's factors and
        // undisplaced on its rings given back as stored, or, when the factors do not fit the GPU
        // (review of #73, finding 3), the whole displacement, as drawn, counted as degraded.
        let mut factors = shown.detailed.factors();
        let geometry = edge_geometry(frame, &styles, lod, &EdgeBudget::default()).map_err(say)?;
        // Classify each piece once within the same kept-edge budget as the GPU. Samples
        // reuse these flags instead of repeating the kept-ring search at every position.
        let pieces: Vec<_> = geometry.rings.iter().flat_map(|r| &r.pieces).map(|p| (p.a, p.b)).collect();
        let flags = factors_fit(&factors, factor_cap).then(|| factors.kept_flags(pieces.iter().copied(), MAX_KEPT_WORK)).flatten();
        let flags = match flags {
            Some(flags) => flags,
            None => {
                stats.unfactored += 1;
                factors = EdgeFactors::default();
                vec![false; pieces.len()]
            }
        };
        let kept: BTreeMap<_, _> = pieces.into_iter().zip(flags).collect();
        let mut rings: BTreeMap<(usize, usize), Vec<[f64; 2]>> = BTreeMap::new();
        for s in &samples {
            let on_kept = kept.get(&(s.piece[0], s.piece[1])).ok_or("a boundary sample has no classified piece")?;
            let f = if *on_kept { 0.0 } else { factors.at(s.pos) };
            rings.entry((s.polygon, s.ring)).or_default().push([s.pos[0] + f * s.displacement[0], s.pos[1] + f * s.displacement[1]]);
        }
        let displaced: Vec<Vec<[f64; 2]>> = rings.into_values().collect();
        let validated = shown.region();
        let jumps = rim_jumps(&zone.region, &displaced, &validated, 8.0 * top);
        stats.rim_px.extend(jumps.into_iter().map(|j| j / view.qpp as f64));
        // The joined land (validated outside the zone, displaced inside) against each alone: a part
        // or a hole neither has is the rim's.
        let bb = fantasymapcraft_geom::BooleanBudget::default();
        let loops: Vec<Vec<GridPoint>> =
            displaced.iter().map(|r| r.iter().map(|p| GridPoint::new(p[0].round() as i64, p[1].round() as i64)).collect()).collect();
        let geom = |e: fantasymapcraft_geom::GeomError| e.to_string();
        let wet = MultiPolygon::from_loops(&loops, &limits, &bb).map_err(geom)?;
        let flagged = account_rim(&wet, &validated, &zone.region, &view, shown.detailed.stats.rings_kept, stats, &limits)?;
        Ok(flagged.then_some(wet))
    };
    let mut current: Option<(Outline, Zone)> = None;
    let mut land_tiles = LandTiles::default();
    for (n, &f) in frames.iter().enumerate() {
        let end = (at + f as usize).min(g.samples.len());
        let t_frame = times.get(n).copied().unwrap_or(0.0);
        if end == at {
            // The pen held still: the worker runs on and the frame shows the newest result, with
            // no new revision.
            if !inputs.is_empty() {
                let shown = sim.run_to(inputs.len() as u64, t_frame, &inputs, chain.stable_vertices())?;
                b3a.show(ctx.wet, t_frame, &shown);
            }
            continue;
        }
        let tail = hand.push(&g.samples[at..end]).map_err(|e| e.message().english())?;
        at = end;
        let fresh: Vec<Knot> = tail.final_knots.iter().copied().map(adapter::knot).collect();
        let prov = provisional(tail, &fresh, &knots);
        chain.push(&fresh, out_taper.as_ref()).map_err(say)?;
        knots.extend(fresh);
        let t = chain.tail(&prov, out_taper.as_ref()).map_err(say)?;
        inputs.push(TailInput { t_ms: t_frame, stable: chain.stable_vertices().len(), tail: t.clone() });
        let revision = inputs.len() as u64;
        let shown = sim.run_to(revision, t_frame, &inputs, chain.stable_vertices())?;
        b3a.show(ctx.wet, t_frame, &shown);
        let from = chain.stable_vertices().get(shown.stable.saturating_sub(1)).or(t.first()).map_or(0.0, |v| v.u);
        let end = t.last().or(chain.stable_vertices().last()).map_or(from, |v| v.u);
        sim.stats.tip_px.push((end - from).max(0.0) / view.qpp as f64);
        if joined {
            let (frame, zone) = frame_of(&shown, chain.stable_vertices(), &t, &mut sim.stats)?;
            if let Some(wet_region) = rim(&frame, &zone, &shown, &mut sim.stats)? {
                // A frame the polygons flag (a pinch, a part or a hole): its drawn frame against each
                // edge drawn alone by `render`, judged (fix round 3).
                let drawn = fill(&shown, chain.stable_vertices(), &t, Some((&frame, &zone.region)), &mut overlay, ctx.wet)?;
                let alone = [region_picture(shown.region(), colour, paper, &view, whole)?, region_picture(wet_region, colour, paper, &view, whole)?];
                if judge_join(rec.out, n, view.qpp, &view, &drawn, &[&alone[0], &alone[1]], ctx.pictures) {
                    sim.stats.rim_drawn_parts += 1;
                    sim.stats.rim_events.push(format!("frame {n}: the drawn frame has a part or a hole neither edge has alone (a failing handoff)"));
                }
            }
            if press.moved_px.len() < PRESS_FRAMES {
                let drawn = fill(&shown, chain.stable_vertices(), &t, Some((&frame, &zone.region)), &mut overlay, ctx.wet)?;
                let changed =
                    fantasymapcraft_geom::boolean(&frame.to_region(), &outline.to_region(), fantasymapcraft_geom::BoolOp::Xor, &limits, &Default::default())
                        .map_err(|e| e.to_string())?;
                let grow = (amp / view.qpp as f64).ceil() as i64 + 1;
                let (moved, topology) = coast_moved(&drawn, &land_before, changed.clone(), grow, &view, (colour, paper))?;
                let (shown, shown_topology) = coast_shown(&drawn, &land_before, changed, grow, &view, (colour, paper))?;
                press.moved_px.push(moved);
                press.topology.push(topology);
                press.shown_moved_px.push(shown);
                press.shown_topology.push(shown_topology);
            }
            current = Some((frame, zone));
        }
        let stays = match &current {
            Some((_, zone)) => zone.region.bounds().map(snap_rect),
            None => {
                let calm = if shown.revision == 0 { &[][..] } else { inputs.get(shown.revision as usize - 1).map_or(&[][..], |i| i.tail.as_slice()) };
                wet_zone(&shown, calm, chain.stable_vertices(), &t)?
            }
        };
        let wet_cells = wet_cells(current.as_ref().map(|(_, z)| &z.region), stays, &view, &limits)?;
        land_tiles.record(t_frame, wet_cells, chain.stable_vertices(), &t, &view, join.margin());
        if measured.contains(&n) {
            let framed = current.as_ref().map(|(o, z)| (o, &z.region));
            let wet = fill(&shown, chain.stable_vertices(), &t, framed, &mut overlay, ctx.wet)?;
            // The tiles that dry show the shown result drawn dry; the others stay wet.
            let mut dry = region_picture(shown.region(), colour, paper, &view, whole)?;
            if let Some(zone) = stays {
                dry = patch(&dry, &super::draw::crop(&wet, zone), zone);
            }
            let what = if joined {
                "the joined edge (displaced near the pen, the worker's validated edge behind it) against the same result drawn dry, outside the zone's tiles"
            } else {
                "the worker's edge behind the smooth tip against the same result drawn dry, outside the tip's tiles"
            };
            rec.add(Event::WetToDry, what, Some(n), &view, (&wet, &dry, whole), None);
        }
        last_prov = prov;
    }
    // The last live frame (with the predicted tip), then the flush.
    let lag_px = hand.lag().distance_px;
    let now = inputs.len() as u64;
    let t = chain.tail(&last_prov, out_taper.as_ref()).map_err(say)?;
    let shown = sim.board.shown().map(|(_, r)| std::sync::Arc::clone(r)).ok_or("no result shown")?;
    let mut stats_scratch = TailStats::default();
    let live_frame = if joined { Some(frame_of(&shown, chain.stable_vertices(), &t, &mut stats_scratch)?) } else { None };
    let live = fill(&shown, chain.stable_vertices(), &t, live_frame.as_ref().map(|(o, z)| (o, &z.region)), &mut overlay, ctx.wet)?;
    let flush: Vec<Knot> = hand.flush().into_iter().map(adapter::knot).collect();
    chain.push(&flush, out_taper.as_ref()).map_err(say)?;
    knots.extend(flush);
    let t = chain.tail(&[], out_taper.as_ref()).map_err(say)?;
    let pen_up = inputs.last().map_or(0.0, |i| i.t_ms);
    inputs.push(TailInput { t_ms: pen_up, stable: chain.stable_vertices().len(), tail: t.clone() });
    let shown = sim.run_to(now + 1, pen_up, &inputs, chain.stable_vertices())?;
    b3a.show(ctx.wet, pen_up, &shown);
    let flushed_frame = if joined { Some(frame_of(&shown, chain.stable_vertices(), &t, &mut stats_scratch)?) } else { None };
    let flushed = fill(&shown, chain.stable_vertices(), &t, flushed_frame.as_ref().map(|(o, z)| (o, &z.region)), &mut overlay, ctx.wet)?;
    rec.add(Event::Flush, "the Hand's flush at pen-up", None, &view, (&live, &flushed, whole), Some(lag_px));
    // Seal: the chain finished; the worker's last result (no provisional tail, so no calm, no
    // tip and no zone) replaces the smooth tip (or the displaced edge near the pen) when it arrives.
    chain.finish(out_taper.as_ref()).map_err(say)?;
    // B.3 item 4: pen-up is one presentation, as a host flushes and finishes the chain in one step
    // (the flush frame above is a handoff snapshot): the finished chain over the result shown.
    let zone = if joined { Some(join.zone(&shown, chain.stable_vertices(), &[]).map_err(say)?.region) } else { None };
    let stays = match &zone {
        Some(region) => region.bounds().map(snap_rect),
        None => {
            let calm = if shown.revision == 0 { &[][..] } else { inputs.get(shown.revision as usize - 1).map_or(&[][..], |i| i.tail.as_slice()) };
            wet_zone(&shown, calm, chain.stable_vertices(), &[])?
        }
    };
    let pen_up_cells = wet_cells(zone.as_ref(), stays, &view, &limits)?;
    land_tiles.record(pen_up, pen_up_cells, chain.stable_vertices(), &[], &view, join.margin());
    let finished = TailInput { t_ms: pen_up, stable: chain.stable_vertices().len(), tail: Vec::new() };
    let started = sim.free.max(pen_up);
    let (last, ms) = sim.compute(now + 2, &finished, chain.stable_vertices())?;
    sim.stats.penup_ms = Some(started + ms - pen_up);
    // At a fixed lag the case's clock has nothing of this machine's in it.
    let sealed_ms = started + lag.map_or(ms, |n| f64::from(n) * super::consequence::SETTLE_FRAME_MS);
    b3a.show(ctx.wet, sealed_ms, &last);
    // Sealed: no zone, every land tile dry but those still held wet (B.3 item 4), which dry as
    // their holds pass, each a frame of its own.
    land_tiles.record(sealed_ms, BTreeSet::new(), chain.stable_vertices(), &[], &view, join.margin());
    while let Some(at) = land_tiles.next_release() {
        land_tiles.record(at, BTreeSet::new(), chain.stable_vertices(), &[], &view, join.margin());
    }
    rec.out.temporal = Some(TemporalStats::of(&land_tiles.frames));
    let sealed_frame = if joined { Some(frame_of(&last, chain.stable_vertices(), &[], &mut stats_scratch)?) } else { None };
    let sealed = fill(&last, chain.stable_vertices(), &[], sealed_frame.as_ref().map(|(o, z)| (o, &z.region)), &mut overlay, ctx.wet)?;
    let what = if joined {
        "pen-up frame (displaced near the pen, validated behind) against the worker's last result (validated to the pen)"
    } else {
        "pen-up frame (smooth tip over the shown result) against the worker's last result (the tip roughened)"
    };
    rec.add(Event::Seal, what, None, &view, (&flushed, &sealed, whole), None);
    // Commit: the whole ribbon's body applied once, and its edge derived on the worker.
    let ribbon = ribbon_of(recipe, &g, rid, knots)?;
    let committed =
        apply_ribbon(&outline, &ribbon, recipe, Mu(MIN_FEATURE_MU), out_taper.as_ref(), &limits, &body_budget).map_err(|e| e.message().english())?.outline;
    let edge_of = |o: &Outline, lod: EdgeLod| -> Result<TailResult, String> {
        let d = derive_edge(o, &styles, lod, &limits, &EdgeBudget::default(), None).map_err(say)?;
        Ok(TailResult::base(o.clone(), d))
    };
    let committed_edge = edge_of(&committed, lod)?;
    let committed_ms = sealed_ms + super::consequence::SETTLE_FRAME_MS;
    // The committed outline differs from the base where the speculative one did.
    b3a.revise(ctx.wet, committed_ms, now + 3, &committed_edge.detailed, None);
    let wet_committed = fill(&committed_edge, &[], &[], None, &mut overlay, ctx.wet)?;
    rec.add(Event::Commit, "the worker's edge of the speculative outline against the committed outline's", None, &view, (&sealed, &wet_committed, whole), None);
    entries.push(entry(ribbon)?);
    let object = Object { kind: PaintedKind::Region, base: stack_base, entries, outline: committed.clone() };
    let (dry, notices) = dry_picture(&object, &ctx.pack, ctx.look, &view, 1)?;
    rec.out.notes.extend(notices);
    painted(rec.out, &dry);
    let mut consequence = b3a.settle(ctx.wet, committed_ms, &object, &ctx.pack, &water_look, &view);
    consequence.coast_asked = scene.coast.is_some();
    rec.out.consequence = Some(consequence);
    rec.add(
        Event::WetToDry,
        "the committed outline's edge drawn wet against the painted builder's dry edge (H2)",
        None,
        &view,
        (&wet_committed, &dry, whole),
        None,
    );
    // Apportioning (not judged): the worker's rings drawn by `render` against the painted
    // builder's (the same polygons?), and the wet fill against them (the coverage rule alone).
    let drawn = region_picture(committed_edge.region(), colour, paper, &view, whole)?;
    rec.out.isolation.push((LAND_SAME.to_owned(), measure(&drawn, &dry, whole, tiles_of(&view))));
    rec.out.isolation.push((if joined { LAND_COVERAGE_AREA } else { LAND_COVERAGE }.to_owned(), measure(&wet_committed, &drawn, whole, tiles_of(&view))));
    // A view change: the edge derived again at the new level of detail, as the worker does.
    let zoomed = view.zoomed((view.qpp / 4).max(1), middle(&g));
    overlay.set_view(&ctx.wet.gpu, zoomed.wet()?).map_err(|e| e.to_string())?;
    let zoomed_edge = edge_of(&committed, EdgeLod { mu_per_px: zoomed.qpp as f64 / 1024.0 })?;
    let redrawn = fill(&zoomed_edge, &[], &[], None, &mut overlay, ctx.wet)?;
    let (dry, notices) = dry_picture(&object, &ctx.pack, ctx.look, &zoomed, 1)?;
    rec.out.notes.extend(notices.into_iter().map(|n| format!("(after the view change) {n}")));
    rec.add(Event::ViewChange, VIEW_CHANGE, None, &zoomed, (&redrawn, &dry, Rect::whole(zoomed.width, zoomed.height)), None);
    if joined {
        rec.out.press = Some(press);
    }
    sim.stats.land_draw_ms = land_draw_ms.take();
    sim.stats.lag = Some(lag);
    if sim.stats.unfactored > 0 {
        rec.out.notes.push(format!(
            "{} of {} frames drew the edge near the pen without the result's validation (its factors did not fit the GPU); measured as drawn",
            sim.stats.unfactored, sim.stats.rim_frames
        ));
    }
    rec.out.tail = Some(std::mem::take(&mut sim.stats));
    Ok(())
}

/// A land case's consequence layer (B.3a), or what it found before it failed.
#[derive(Default)]
struct B3a {
    layer: Option<Layer>,
    failed: Option<ConsequenceStats>,
    /// The revision of the result last given to the layer, and the edges it changed.
    revision: Option<u64>,
    changed: Option<GridRect>,
}

impl B3a {
    /// `f` on the layer; on a refusal the layer is let go and its findings kept with the reason.
    fn run(&mut self, wet: &mut Wet, f: impl FnOnce(&mut Layer, &mut Wet) -> Result<(), String>) {
        let Some(layer) = self.layer.as_mut() else { return };
        if let Err(e) = f(layer, wet)
            && let Some(layer) = self.layer.take()
        {
            let mut stats = layer.stats.clone();
            stats.error = Some(e);
            layer.release(wet);
            self.failed = Some(stats);
        }
    }

    /// The outline of a new revision.
    fn revise(&mut self, wet: &mut Wet, now_ms: f64, revision: u64, detailed: &fantasymapcraft_region::Detailed, changed: Option<GridRect>) {
        let dirty = match (self.changed, changed) {
            (Some(a), Some(b)) => Some(a.union(b)),
            (a, b) => a.or(b),
        };
        self.revision = Some(revision);
        self.changed = changed;
        self.run(wet, |l, w| l.revise(w, now_ms, revision, detailed, dirty));
    }

    /// A frame at `now_ms` showing `result` (a new revision revises the layer first).
    fn show(&mut self, wet: &mut Wet, now_ms: f64, result: &TailResult) {
        if self.revision.is_none_or(|r| r != result.revision) && self.layer.is_some() {
            self.revise(wet, now_ms, result.revision, &result.detailed, result.changed);
        }
        self.run(wet, |l, w| l.frame(w, now_ms).map(|_| ()));
    }

    /// The last set faded in from `now_ms` on, and the line shown then against the dry derivation
    /// of `object` in `look` (B.3a.6): the findings.
    fn settle(mut self, wet: &mut Wet, now_ms: f64, object: &Object, pack: &Pack, look: &PackLook, view: &ViewRect) -> ConsequenceStats {
        self.run(wet, |l, w| {
            let shown = l.settle(w, now_ms)?;
            let fresh = super::draw::water_picture(object, pack, look, view)?;
            l.stats.settled = Some(super::consequence::difference(&shown, fresh.rgba(), super::consequence::FINAL_TOLERANCE));
            Ok(())
        });
        match self.layer.take() {
            Some(layer) => {
                let stats = layer.stats.clone();
                layer.release(wet);
                stats
            }
            None => self.failed.unwrap_or_default(),
        }
    }
}

/// The land tiles a frame keeps wet: those the zone near the pen (`zone`, land edge v2) meets, or,
/// for P1-C2's tip, those of its rectangle `stays`.
fn wet_cells(zone: Option<&MultiPolygon>, stays: Option<Rect>, view: &ViewRect, limits: &Limits) -> Result<BTreeSet<Cell>, String> {
    let anchor = tiles_of(view).anchor;
    let Some(rect) = stays else { return Ok(BTreeSet::new()) };
    let candidates = cells_of(rect, anchor);
    let Some(zone) = zone else { return Ok(candidates) };
    let t = i64::from(super::measure::TILE_PX);
    let mut out = BTreeSet::new();
    for cell in candidates {
        let px = |c: i64, a: i64| ((c * t - a).clamp(0, i64::from(u32::MAX))) as u32;
        let r = Rect { x0: px(cell.0, anchor[0]), y0: px(cell.1, anchor[1]), x1: px(cell.0 + 1, anchor[0]), y1: px(cell.1 + 1, anchor[1]) };
        let area = view.area_of(r);
        let (a, b) = (area.min(), area.max());
        let ring = [a, GridPoint::new(b.x, a.y), b, GridPoint::new(a.x, b.y)];
        let bb = fantasymapcraft_geom::BooleanBudget::default();
        let square = MultiPolygon::from_loops(&[ring], limits, &bb).map_err(|e| e.to_string())?;
        let meets = fantasymapcraft_geom::boolean(zone, &square, fantasymapcraft_geom::BoolOp::Intersection, limits, &bb).map_err(|e| e.to_string())?;
        if !meets.is_empty() {
            out.insert(cell);
        }
    }
    Ok(out)
}

/// Land edge v2's check of a drawn frame (fix round 3): when the `drawn` frame (frame `n`, in
/// `view`) has more land parts or more holes at half coverage than every picture of `alone` (each
/// edge drawn alone), by [`super::measure::half_coverage_topology`]'s convention (8-connected
/// land, 4-connected holes), a failing handoff ([`Event::Join`], one-sided) is added to `out`, with
/// the excess as its one-sided counts and, with `pictures`, the drawn frame and the first picture
/// of `alone` as evidence. Whether it was.
pub fn judge_join(out: &mut CaseResult, n: usize, draw_qpp: i64, view: &ViewRect, drawn: &Picture, alone: &[&Picture], pictures: bool) -> bool {
    let topology = |p: &Picture| p.levels.first().map_or((0, 0), |c| super::measure::half_coverage_topology(p.width, p.height, c));
    let (parts, holes) = topology(drawn);
    let most = alone.iter().map(|p| topology(p)).fold((0, 0), |(a, b), (c, d)| (a.max(c), b.max(d)));
    if parts <= most.0 && holes <= most.1 {
        return false;
    }
    let one_sided = super::measure::OneSided { components: parts.saturating_sub(most.0), holes: holes.saturating_sub(most.1), largest: 0 };
    let measures = Measures { worst: 0.0, region: 0, edge_worst: 0.0, edges: 0, tile_mean: 0.0, hausdorff: Vec::new(), one_sided, changed: 0 };
    if pictures && let Some(after) = alone.first() {
        out.evidence = Some(Evidence { event: Event::Join, before: drawn.clone(), after: (*after).clone(), severity: (usize::MAX, f64::INFINITY) });
    }
    out.handoffs.push(Handoff {
        event: Event::Join,
        what: format!("the drawn frame ({parts} land parts, {holes} holes at half coverage) against each edge drawn alone (at most {} and {})", most.0, most.1),
        frame: Some(n),
        view_qpp: view.qpp,
        rect: Rect::whole(view.width, view.height),
        measures,
        boundary_bound: BOUNDARY_PX * draw_qpp as f64 / view.qpp as f64,
        failures: vec![Criterion::OneSided],
    });
    true
}

/// A land stroke over the strokes before it, its wet edge displaced on the GPU before validation
/// (P1-G4's measurement, kept for comparison).
fn land_displaced(ctx: &mut Context<'_>, scene: &Scene, recipe: &Recipe, zoom: u32, out: &mut CaseResult) -> Result<(), String> {
    let z = f64::from(zoom);
    let g = scene.gesture.at_zoom(z);
    let limits = ctx.limits;
    let view = view_of(scene, recipe, z, false);
    let body_budget = BodyBudget::of(&recipe.budget);
    let Some(Stack { mut entries, base: stack_base, outline, mut styles }) = land_before(ctx, scene, recipe, z, out)? else { return Ok(()) };
    let rid = id(10_000)?;
    let template = ribbon_of(recipe, &g, rid, Vec::new())?;
    styles.insert(Owner::Entry(rid), EdgeStyle::of(recipe, template.seed, template.draw_scale, &template.overrides).map_err(|e| e.message().english())?);
    let evaluator = Evaluator::new(recipe, g.draw_scale(), &Default::default(), Mu(MIN_FEATURE_MU)).map_err(|e| e.message().english())?;
    let spine = Spine::new(evaluator.tolerance(), body_budget.max_chain_vertices, &limits).map_err(|e| e.message().english())?;
    let mut speculative = Speculative::new(outline.clone(), rid, g.mode, recipe, &evaluator, &limits, body_budget).map_err(|e| e.message().english())?;
    let mut chain = IncrementalChain::new(evaluator, spine);
    let (mut hand, params) = hand_of(recipe, &g, &scene.hand, &limits)?;
    let taper = MouseOutTaper::new(&params, g.device, g.draw_scale());
    let out_taper = taper.as_ref().map(MouseOutTaper::as_out_taper);
    let mut overlay = WetOverlay::new(&ctx.wet.gpu, rid, view.width, view.height, view.wet()?).map_err(|e| e.to_string())?;
    let mut rec = Recorder { out, draw_qpp: view.qpp, pictures: ctx.pictures };
    let (colour, paper) = (ctx.colours.land, ctx.colours.paper);
    let whole = Rect::whole(view.width, view.height);
    // The wet edge of `outline` at `lod`: the canvas's colour and the region's coverage.
    let wet_of = |outline: &Outline, lod: EdgeLod, overlay: &mut WetOverlay, wet: &mut Wet| -> Result<Picture, String> {
        let geometry = edge_geometry(outline, &styles, lod, &EdgeBudget::default()).map_err(|e| e.message().english())?;
        let report = overlay.update_region(&wet.gpu, &geometry).map_err(|e| e.to_string())?;
        if !report.displaced {
            return Err("the wet edge was drawn undisplaced (past its work bound)".into());
        }
        let rgba = wet.colour(overlay, Mode::Add, colour, &[], paper)?;
        Ok(Picture { width: overlay.width(), height: overlay.height(), rgba, levels: vec![wet.coverage(overlay)?] })
    };
    let lod = EdgeLod { mu_per_px: view.qpp as f64 / 1024.0 };
    let land_before = region_picture(
        derive_edge(&outline, &styles, lod, &limits, &EdgeBudget::default(), None).map_err(|e| e.message().english())?.region_in(None),
        colour,
        paper,
        &view,
        whole,
    )?;
    let own_amp = styles.get(&Owner::Entry(rid)).map_or(0.0, EdgeStyle::limited_amp);
    let mut press = PressStats::default();
    let mut knots: Vec<Knot> = Vec::new();
    let mut at = 0usize;
    let frames = g.frames.clone();
    let measured: BTreeSet<usize> = [frames.len() / 4, frames.len() / 2, frames.len() * 3 / 4].into_iter().collect();
    let mut last_prov: Vec<Knot> = Vec::new();
    for (n, &f) in frames.iter().enumerate() {
        let end = (at + f as usize).min(g.samples.len());
        if end == at {
            continue;
        }
        let tail = hand.push(&g.samples[at..end]).map_err(|e| e.message().english())?;
        at = end;
        let fresh: Vec<Knot> = tail.final_knots.iter().copied().map(adapter::knot).collect();
        let prov = provisional(tail, &fresh, &knots);
        chain.push(&fresh, out_taper.as_ref()).map_err(|e| e.message().english())?;
        knots.extend(fresh);
        if press.moved_px.len() < PRESS_FRAMES {
            let t = chain.tail(&prov, out_taper.as_ref()).map_err(|e| e.message().english())?;
            let spec = speculative.frame(chain.stable_vertices(), &t).map_err(|e| e.message().english())?;
            let drawn = wet_of(&spec.applied.outline, lod, &mut overlay, ctx.wet)?;
            let changed = fantasymapcraft_geom::boolean(
                &spec.applied.outline.to_region(),
                &outline.to_region(),
                fantasymapcraft_geom::BoolOp::Xor,
                &limits,
                &Default::default(),
            )
            .map_err(|e| e.to_string())?;
            let grow = (own_amp / view.qpp as f64).ceil() as i64 + 1;
            let (moved, topology) = coast_moved(&drawn, &land_before, changed.clone(), grow, &view, (colour, paper))?;
            let (shown, shown_topology) = coast_shown(&drawn, &land_before, changed, grow, &view, (colour, paper))?;
            press.moved_px.push(moved);
            press.topology.push(topology);
            press.shown_moved_px.push(shown);
            press.shown_topology.push(shown_topology);
        }
        if measured.contains(&n) {
            let t = chain.tail(&prov, out_taper.as_ref()).map_err(|e| e.message().english())?;
            let spec = speculative.frame(chain.stable_vertices(), &t).map_err(|e| e.message().english())?;
            let wet = wet_of(&spec.applied.outline, lod, &mut overlay, ctx.wet)?;
            let detailed = derive_edge(&spec.applied.outline, &styles, lod, &limits, &EdgeBudget::default(), None).map_err(|e| e.message().english())?;
            let dry = region_picture(detailed.region_in(None), colour, paper, &view, whole)?;
            rec.add(Event::WetToDry, "the speculative outline's wet edge against its dry edge", Some(n), &view, (&wet, &dry, whole), None);
        }
        last_prov = prov;
    }
    // The last live frame (with the predicted tip), then the flush.
    let lag = hand.lag().distance_px;
    let t = chain.tail(&last_prov, out_taper.as_ref()).map_err(|e| e.message().english())?;
    let spec = speculative.frame(chain.stable_vertices(), &t).map_err(|e| e.message().english())?;
    let live = wet_of(&spec.applied.outline, lod, &mut overlay, ctx.wet)?;
    let flush: Vec<Knot> = hand.flush().into_iter().map(adapter::knot).collect();
    chain.push(&flush, out_taper.as_ref()).map_err(|e| e.message().english())?;
    knots.extend(flush);
    let t = chain.tail(&[], out_taper.as_ref()).map_err(|e| e.message().english())?;
    let spec = speculative.frame(chain.stable_vertices(), &t).map_err(|e| e.message().english())?;
    let flushed = wet_of(&spec.applied.outline, lod, &mut overlay, ctx.wet)?;
    rec.add(Event::Flush, "the Hand's flush at pen-up", None, &view, (&live, &flushed, whole), Some(lag));
    // Seal: the chain finished.
    chain.finish(out_taper.as_ref()).map_err(|e| e.message().english())?;
    let spec = speculative.frame(chain.stable_vertices(), &[]).map_err(|e| e.message().english())?;
    let sealed = wet_of(&spec.applied.outline, lod, &mut overlay, ctx.wet)?;
    rec.add(Event::Seal, "pen-up frame against the frame after seal (speculative)", None, &view, (&flushed, &sealed, whole), None);
    // Commit: the whole ribbon's body applied once.
    let ribbon = ribbon_of(recipe, &g, rid, knots)?;
    let committed =
        apply_ribbon(&outline, &ribbon, recipe, Mu(MIN_FEATURE_MU), out_taper.as_ref(), &limits, &body_budget).map_err(|e| e.message().english())?.outline;
    let wet_committed = wet_of(&committed, lod, &mut overlay, ctx.wet)?;
    rec.add(Event::Commit, "the speculative outline's wet edge against the committed outline's", None, &view, (&sealed, &wet_committed, whole), None);
    entries.push(entry(ribbon)?);
    let object = Object { kind: PaintedKind::Region, base: stack_base, entries, outline: committed.clone() };
    let (dry, notices) = dry_picture(&object, &ctx.pack, ctx.look, &view, 1)?;
    rec.out.notes.extend(notices);
    painted(rec.out, &dry);
    rec.add(Event::WetToDry, "the committed outline's wet edge against the painted builder's dry edge (H2)", None, &view, (&wet_committed, &dry, whole), None);
    // A view change: the edge geometry rebuilt at the new level of detail, as a host does.
    let zoomed = view.zoomed((view.qpp / 4).max(1), middle(&g));
    overlay.set_view(&ctx.wet.gpu, zoomed.wet()?).map_err(|e| e.to_string())?;
    let redrawn = wet_of(&committed, EdgeLod { mu_per_px: zoomed.qpp as f64 / 1024.0 }, &mut overlay, ctx.wet)?;
    let (dry, notices) = dry_picture(&object, &ctx.pack, ctx.look, &zoomed, 1)?;
    rec.out.notes.extend(notices.into_iter().map(|n| format!("(after the view change) {n}")));
    rec.out.press = Some(press);
    rec.add(Event::ViewChange, VIEW_CHANGE, None, &zoomed, (&redrawn, &dry, Rect::whole(zoomed.width, zoomed.height)), None);
    Ok(())
}

/// A stroke's stack entry (`brush-model`'s checked constructor), its refusal as text.
fn entry(r: Ribbon) -> Result<Entry, String> {
    Entry::ribbon(r).map_err(|e| e.message().english())
}
