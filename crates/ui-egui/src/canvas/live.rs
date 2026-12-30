//! The live coast under a wet land stroke (R5 CO1b B2 step 5b): while a Land or Sea stroke into
//! a land object is wet, the coast's ripples and shallows move with it, before the pen lifts.
//!
//! **The update.** Off the frame, on one [`Worker`], the stroke's chain so far (its stable
//! vertices and provisional tail; at pen-up its sealed chain) is made into its dry body
//! (`brush::body`, the function the commit's `brush::ribbon_body` makes its body with) and
//! applied to the land's
//! stored outline at pen-down (`region::stack_apply`, as the stroke's commit will). The flat,
//! full-detail edge of that outline updates the consequence set of the stored outline
//! (`region::ConsequenceSet::next_styled_metered`), which gives the areas where the set changed;
//! the cells of the tile grid on screen that those areas meet are drawn from a list of a map
//! holding the outline, given the set's treatment (`derive::GivenCoast::of_treated`, so a build
//! draws it as the canvas's dry tiles will, river mouths' cuts and all), keeping only the land's
//! coast groups. The same cells of the stored outline's coast are drawn once each, so a cell
//! the newest set did not change shows the stored coast. The stored outline's treatment is the
//! canvas's coast treatments' (5a-ii); while they still work it out (the stroke before has just
//! committed), the first update works it out from its set. Each update is cancellable
//! (`CancelToken`); at most one is in flight; a newer batch cancels the one running (after
//! [`PATIENCE`] cancels in a row the running one finishes, so continuous input still shows
//! updates) and the newest batch wins. The frame never waits for one.
//!
//! **Drawing.** The cells a set covers are split with the land's coast groups out of the land
//! layer's parts (`Split::out`), and the sets are drawn there inside the land's target run,
//! beneath its own tiles (`gpu::TargetRun::with_beneath`), so the wet stroke erases them (Sea)
//! or covers them (Land) as it does the land's own ink: no stored or stale coast ink shows inside
//! its coverage in any frame (N132 Q2). Inside a Sea stroke's coverage nothing of the coast is
//! drawn until the stroke is dry, as in 5a-ii: it erases every ripple there, the unchanged coast's
//! it crosses in open water too, though the dry result keeps them; those and the bay's own come
//! back with the dry tiles at the hand-off.
//! With no wet stroke the sets are a `gpu::ConsequenceRun` between what lies below the layer and
//! the layer. Each new set fades in over what was shown through `gpu::Fade` in
//! `gpu::T_FORM_MS` (0 when egui's animations are off: reduced motion); its tiles go into the
//! atlas a few a frame first ([`UPLOADS_PER_FRAME`]). A set that cannot be held in the atlas
//! leaves the frame simplified and said; the cells already out keep the sets held, so nothing is
//! drawn blank. At pen-up the sealed chain's set is the last. The cells drawn out keep their
//! tiles of the view beneath the stroke, the wet stroke on them, until the hand-off
//! ([`Canvas::live_holds`]): once the sealed set is shown whole, the stroke has committed and the
//! canvas's coast treatments ([`super::coasts`]) hold the new outline's, the cells are drawn
//! whole again a few a frame (5a-ii's dry tiles), the run drawing in those not yet drawn. An undo
//! before then (the editor's `history.undo` admitted, [`Canvas::live_undone`], or the session's
//! redo list grown) ends the live coast, and the cells are drawn whole from the map restored; so
//! does the stored land gone, another map, or a frame with no land layer. A new map, an opened
//! one or a close replaces the canvas, and the live coast with it.
//!
//! **Refused, said.** A coast over [`LIVE_MAX_VERTICES`] gets no live treatment
//! ([`live_admits`]), and neither does one the canvas's coast treatments refused (past 5a-ii's
//! [`super::coasts::COAST_STEPS`], which each update's work is metered by too): the bound is the
//! smaller of the two. The canvas then behaves as in 5a-ii and says ripples follow when the pen
//! lifts. So, without a word, does every stroke in a browser, where each update would hold the pen up ([`crate::threads`]),
//! and a stroke that makes new land, a map whose land layer is translucent or shares
//! the land core layer with another (the coast groups stay below the layer there), the CPU path,
//! and a stroke continued at the per-stroke limit. An update that could hold more than the memory
//! left beside the canvas's caches (a set's and the stored coast's tile in every cell on screen,
//! counted before it starts) is not started; one that fails, past its steps, ends the live coast
//! for the stroke. Each is said once in the live region and stays in the status line while the
//! stroke is drawn.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use fantasymapcraft_base::units::Mu;
use fantasymapcraft_base::{Explain, Limits, ObjectId, Quanta, Seed, TxId};
use fantasymapcraft_brush::{BodyBudget, Chain, ChainVertex, DEFAULT_MAX_CHAIN_VERTICES, DEFAULT_MAX_DISC_VERTICES};
use fantasymapcraft_brush_model::recipe::Nib;
use fantasymapcraft_brush_model::{BrushId, BrushRef, Entry, Mode, Outline, Owner, Painted, PolygonEntry};
use fantasymapcraft_derive::{
    Budget, CancelToken, DisplayList, GivenCoast, GivenCoasts, GivenFor, Item, Lod, NoProgress, Partition, Pixels, View, ViewId, Work,
    build_display_list_given, coast_treatment, refit_area, refit_list,
};
use fantasymapcraft_doc::{Bookkeeping, CoreKind, LayerId, Map, ObjectContent, Payload};
use fantasymapcraft_geom::{BooleanBudget, GridPoint, GridRect, MultiPolygon};
use fantasymapcraft_gpu::{Fade, SetTile};
use fantasymapcraft_pack::{Look, Pack, StyleKey};
use fantasymapcraft_region::{
    CoastTreatment, ConsequenceSet, Detailed, EdgeBudget, EdgeStyle, Lod as EdgeLod, Meter, RegionBudget, Revision, SetBudget, SetChanges, SetStyle, WaterLine,
    stack_apply,
};

use super::gpu::{self, PixelGrid};
use super::{Canvas, Grid, Held, TILE, TileKey};
use crate::app::FramePart;
use crate::app::parts::within;
use crate::i18n::{message, tr};
use crate::jobs::Worker;

/// The largest coast, in its stored outline's vertices, a wet stroke's coast is treated live on:
/// past it the canvas behaves as before the live coast (step 5a-ii) and says the ripples follow
/// when the pen lifts. Each live update re-treats the whole coast (`region`'s consequence set
/// works the treatment out whole, #513), so its time grows with the coast. Measured in a release
/// build on a 12-core desktop (a Ryzen 9 5900X, 5b's PR): an update took about 0.3 s on a default
/// generated World map (1,488 vertices) and 0.5 s at 3,326 (roughness and detail at their
/// highest); this bound keeps one to about 0.6 s there, and a slower machine sees 1 to 2 s. The
/// coast must also be one the canvas's coast treatments take (5a-ii's steps).
pub const LIVE_MAX_VERTICES: usize = 4_000;

/// Whether a coast whose stored outline has `vertices` vertices is treated live under a wet
/// stroke (see [`LIVE_MAX_VERTICES`]).
pub fn live_admits(vertices: usize) -> bool {
    vertices <= LIVE_MAX_VERTICES
}

/// Newer batches that cancel the update running, in a row, before one is let finish.
const PATIENCE: u32 = 3;

/// The owner the stroke's body is applied under: the last id the allocator could give (never
/// reached by a map), so the live map's stack is a valid one.
const OWNER: u64 = (1 << 63) - 1;

/// The atlas surfaces of the live sets' tiles: above every tile part's (`gpu::atlas_key` keeps
/// below 2²²).
const FIRST_SURFACE: u32 = 1 << 31;

/// What a wet stroke's coast does on this map, as the canvas and its notes say it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Verdict {
    /// Treated live, under the pen.
    Live,
    /// Past [`LIVE_MAX_VERTICES`]: ripples follow when the pen lifts.
    Large,
    /// Left out near the map's limits, as the canvas's own notice says: nothing to redraw.
    LeftOut,
    /// Redrawn when the pen lifts (new land, no coast table or water line, the CPU path).
    PenUp,
    /// The old coast may show through the stroke (5a-ii's `shows_through`).
    ShowsThrough,
}

/// A stroke's chain as it stands, for the live coast.
#[derive(Clone)]
pub(crate) struct Batch {
    pub tx: TxId,
    pub target: ObjectId,
    pub erase: bool,
    pub vertices: Arc<[ChainVertex]>,
    pub tolerance: Mu,
    /// The stroke's sealed chain (pen-up): the last batch.
    pub sealed: bool,
    /// The engine's revision of the open stroke's output it was read from (0 when sealed).
    pub from: u64,
}

/// For tests: what the live coast did.
#[derive(Clone, Debug, Default)]
pub struct LiveCounts {
    /// The revisions of the batches whose updates were started, and how many were cancelled.
    pub started: Vec<u64>,
    pub cancelled: u64,
    /// The batches whose sets were shown, by their revision (the n-th batch fed is n).
    pub published: Vec<u64>,
    /// The revision of the newest batch fed.
    pub fed: u64,
    /// Strokes the guard refused.
    pub refused: u64,
    /// Updates not started because they could hold more than the memory left (checked before).
    pub memory_refused: u64,
}

/// The stored outline's coast at pen-down, kept for the stroke's updates.
struct Base {
    map: Map,
    outline: Outline,
    detailed: Detailed,
    set: ConsequenceSet,
    style: SetStyle,
    treatment: CoastTreatment,
    coast: GivenCoast,
    bytes: u64,
}

/// A finished update.
struct Done {
    revision: u64,
    sealed: bool,
    q: u32,
    base: Arc<Base>,
    set: BTreeMap<(i64, i64), Option<Pixels>>,
    base_tiles: BTreeMap<(i64, i64), Option<Pixels>>,
}

impl Done {
    fn bytes(&self) -> u64 {
        let pixels = |m: &BTreeMap<(i64, i64), Option<Pixels>>| m.values().flatten().map(|p| p.rgba().len() as u64).sum::<u64>();
        pixels(&self.set).saturating_add(pixels(&self.base_tiles))
    }
}

/// Why an update ended without a set.
enum Stop {
    Cancelled,
    Failed(String),
}

struct Running {
    worker: Worker<Result<Done, Stop>>,
    revision: u64,
}

/// A set shown: the base's (the stored coast: no tiles of its own) or an update's, its tile in
/// each cell it covers (`None`: nothing drawn there); a cell it does not cover shows the base's.
struct Set {
    tiles: BTreeMap<(i64, i64), Option<fantasymapcraft_gpu::TileKey>>,
}

/// A staged update's tiles in the atlas so far: its set's surface, the set's tiles and the stored
/// coast's new ones.
struct Uploading {
    surface: u32,
    set: Set,
    base: Vec<((i64, i64), Option<fantasymapcraft_gpu::TileKey>)>,
}

impl Uploading {
    fn keys(&self) -> impl Iterator<Item = fantasymapcraft_gpu::TileKey> + '_ {
        self.set.tiles.values().flatten().chain(self.base.iter().filter_map(|(_, k)| k.as_ref())).copied()
    }
}

/// The live tiles put in the atlas in a frame, as many as the dry tiles drawn in one.
const UPLOADS_PER_FRAME: usize = super::TILES_PER_FRAME;

/// One stroke's live coast.
struct Stroke {
    tx: TxId,
    target: ObjectId,
    /// The map at the stroke's first frame: its stored outline is the one the stroke applies to.
    map0: Option<Map>,
    /// The look at its first frame, shared with its updates.
    look: Option<Arc<Look>>,
    /// The history moved back (an undo) since it began: its live coast ends.
    undone: bool,
    /// The newest batch fed and its revision; the revision of the one last started.
    batch: Option<Batch>,
    revision: u64,
    started: u64,
    running: Option<Running>,
    patience: u32,
    base: Option<Arc<Base>>,
    /// The tile grid the sets are drawn for.
    q: Option<u32>,
    /// The stored coast's tiles, by cell: every cell a set covers has one.
    base_tiles: BTreeMap<(i64, i64), Option<fantasymapcraft_gpu::TileKey>>,
    /// Shown, oldest first: during a fade the outgoing and the incoming, otherwise one.
    sets: Vec<Set>,
    staged: Option<Done>,
    /// The staged update's tiles put in the atlas so far, a few a frame, before its set is shown.
    uploading: Option<Uploading>,
    fade: Option<Fade>,
    /// The sealed chain's set was published; and a frame drew it (the hand-off waits for one, so
    /// the dry tiles take over from it, not from an older set).
    last_shown: bool,
    last_drawn: bool,
    /// No cell is wanted out any more (settled at pen-up, cancelled, refused or failed): the run
    /// draws in the cells still out until they are drawn whole again.
    ended: bool,
    /// Why no live update is made for it, if one is not.
    off: Option<String>,
    /// Why the frame is simplified for it (a set the atlas could not hold).
    overflow: Option<String>,
}

impl Stroke {
    fn new(tx: TxId, target: ObjectId) -> Stroke {
        Stroke {
            tx,
            target,
            map0: None,
            look: None,
            undone: false,
            batch: None,
            revision: 0,
            started: 0,
            running: None,
            patience: 0,
            base: None,
            q: None,
            base_tiles: BTreeMap::new(),
            sets: Vec::new(),
            staged: None,
            uploading: None,
            fade: None,
            last_shown: false,
            last_drawn: false,
            ended: false,
            off: None,
            overflow: None,
        }
    }

    /// Ends its updates: none wanted, the running one stopped.
    fn stop(&mut self, why: Option<String>) {
        self.running = None;
        self.staged = None;
        self.ended = true;
        if self.off.is_none() {
            self.off = why;
        }
    }

    fn keys(&self) -> Vec<fantasymapcraft_gpu::TileKey> {
        let mut keys: BTreeSet<fantasymapcraft_gpu::TileKey> = self.base_tiles.values().flatten().copied().collect();
        keys.extend(self.sets.iter().flat_map(|s| s.tiles.values().flatten().copied()));
        keys.extend(self.uploading.iter().flat_map(Uploading::keys));
        keys.into_iter().collect()
    }

    fn fading(&self, now: f64) -> bool {
        self.fade.as_ref().is_some_and(|f| f.fading(now))
    }
}

/// The canvas's live coast (see the [module](self) docs).
pub(crate) struct Live {
    stroke: Option<Stroke>,
    /// Tests: an update waits before it starts while this is set (development builds only).
    pub(crate) hold: Arc<AtomicBool>,
    /// Tests: no tile is put in the atlas while this is set (development builds only).
    pub(crate) upload_hold: bool,
    /// The newest update whose worker ended (tests).
    pub(crate) completed: Arc<std::sync::atomic::AtomicU64>,
    /// The guard ([`LIVE_MAX_VERTICES`]; tests make it smaller).
    pub(crate) max_vertices: usize,
    pub(crate) counts: LiveCounts,
    /// Tests: the cells the last frame showed drawn out, where the run drew.
    pub(crate) shown: Vec<(i64, i64)>,
    /// Tests: the cells the last frame wanted drawn out for the run.
    pub(crate) wanted: Vec<(i64, i64)>,
    /// Said once each in the live region (rule 21).
    fresh: Vec<String>,
    /// The land last said to be too large for a live coast, so it is said once.
    said_large: Option<ObjectId>,
    /// The last stroke forgotten: batches of it start nothing more.
    done: Option<TxId>,
    next_surface: u32,
    steps: u64,
    /// The session's redo list's length last frame.
    redo: usize,
    /// Why the stroke forgotten last had no live coast, said until the next stroke begins.
    said_off: Option<String>,
}

impl Default for Live {
    fn default() -> Live {
        Live {
            stroke: None,
            hold: Arc::new(AtomicBool::new(false)),
            upload_hold: false,
            completed: Arc::new(std::sync::atomic::AtomicU64::new(0)),
            max_vertices: LIVE_MAX_VERTICES,
            counts: LiveCounts::default(),
            shown: Vec::new(),
            wanted: Vec::new(),
            fresh: Vec::new(),
            said_large: None,
            done: None,
            next_surface: 0,
            steps: super::coasts::COAST_STEPS,
            redo: 0,
            said_off: None,
        }
    }
}

#[cfg(debug_assertions)]
fn wait_while_held(hold: &AtomicBool, cancel: &CancelToken) {
    while hold.load(std::sync::atomic::Ordering::Relaxed) && !cancel.is_cancelled() {
        std::thread::park_timeout(std::time::Duration::from_millis(2));
    }
}

#[cfg(not(debug_assertions))]
fn wait_while_held(_: &AtomicBool, _: &CancelToken) {}

/// The stored outline of land region `id` of `map`.
fn outline_of(map: &Map, id: ObjectId) -> Option<&Outline> {
    match map.object(id)?.payload() {
        Payload::Painted { painted, .. } => Some(&painted.outline),
        _ => None,
    }
}

/// The water line and coast table `look` gives the land core layer, when it has both.
fn styles(look: &Look) -> Option<(WaterLine, fantasymapcraft_pack::CoastStyle)> {
    let style = StyleKey::new(CoreKind::WorldLand.id()).ok().and_then(|k| look.styles.get(&k))?;
    let line = style.water_line.and_then(|w| WaterLine::new(Mu(w.distance), Mu(w.width)).ok())?;
    Some((line, style.coast?))
}

/// What a wet stroke's coast does on `map` drawn in `look` (on the GPU path), with the guard at
/// `max` vertices.
pub(crate) fn verdict((map, own): (&Map, Option<(LayerId, bool)>), look: &Look, max: usize) -> Verdict {
    if super::tiles::shows_through(map, own) {
        return Verdict::ShowsThrough;
    }
    let Some(outline) = super::brush::land_target(map, own.map(|o| o.0)).and_then(|id| outline_of(map, id)) else { return Verdict::PenUp };
    if styles(look).is_none() {
        return Verdict::PenUp;
    }
    if outline.vertex_count() > max { Verdict::Large } else { Verdict::Live }
}

/// [`verdict`], and [`Verdict::Large`] where the canvas's coast treatments refused the land's
/// coast past 5a-ii's steps ([`super::coasts::COAST_STEPS`]): the live coast is admitted only
/// where 5a-ii's treatment also fits, so its bound is the smaller of the two. One refused for want
/// of room is not too large: the live coast's own memory check says what it can hold.
/// [`Verdict::LeftOut`] where the land is too near the map's limits for a treatment (#619).
pub(crate) fn verdict_given((map, own): (&Map, Option<(LayerId, bool)>), look: &Look, max: usize, coasts: &super::coasts::Coasts) -> Verdict {
    match verdict((map, own), look, max) {
        Verdict::Live if super::brush::land_target(map, own.map(|o| o.0)).is_some_and(|id| coasts.refused_as_large(map, id)) => Verdict::Large,
        Verdict::Live if super::brush::land_target(map, own.map(|o| o.0)).is_some_and(|id| coasts.near_limits(map, id)) => Verdict::LeftOut,
        v => v,
    }
}

/// What the canvas says of a coast past the guard (or past 5a-ii's steps).
fn large() -> &'static str {
    tr("Coast ripples follow when the pen lifts on a coast this large.")
}

/// What it says when an update would hold more than the memory left.
fn no_memory() -> &'static str {
    tr("Coast ripples follow when the pen lifts: too little memory is left to redraw them under it.")
}

/// Why the frame is simplified when the atlas cannot hold an update's tiles.
fn no_slots() -> &'static str {
    tr("the canvas's memory holds too few tiles to redraw the coast's ripples under the pen")
}

/// The text the canvas says for `v` while a Land or Sea brush is in hand, if any (rule 15).
pub(crate) fn said(v: Verdict) -> Option<&'static str> {
    match v {
        Verdict::Live | Verdict::LeftOut => None,
        Verdict::Large => Some(large()),
        Verdict::PenUp => Some(tr("Coast ripples and shallows are redrawn when the pen lifts.")),
        Verdict::ShowsThrough => Some(tr("Coast ripples and shallows are redrawn when the pen lifts; until then the old ones may show through the stroke.")),
    }
}

/// A meter for the treatment: at most `left` steps, stopped by the token.
struct Steps<'a> {
    left: u64,
    cancel: &'a CancelToken,
}

impl Meter for Steps<'_> {
    fn spend(&mut self, steps: u64) -> bool {
        if self.cancel.is_cancelled() || steps > self.left {
            return false;
        }
        self.left -= steps;
        true
    }

    fn refund(&mut self, steps: u64) {
        self.left = self.left.saturating_add(steps);
    }
}

/// What an update reads, taken on the frame.
struct Job {
    map: Map,
    look: Arc<Look>,
    packs: Vec<Arc<Pack>>,
    fonts: &'static fantasymapcraft_derive::Fonts,
    view: ViewId,
    target: ObjectId,
    q: u32,
    /// The cells on screen: columns and rows, inclusive.
    window: [i64; 4],
    base: Option<Arc<Base>>,
    /// The stored outline's treatment as the canvas's coast treatments hold it; `None` while they
    /// work it out (the first update works it out from the base set's).
    base_coast: Option<GivenCoast>,
    drawn: BTreeSet<(i64, i64)>,
    batch: Batch,
    revision: u64,
    steps: u64,
    hold: Arc<AtomicBool>,
    /// Where the canvas's builds keep the paper sheet: an update's are among them.
    sheets: Option<Arc<fantasymapcraft_derive::Sheets>>,
}

/// The bytes a [`Base`] keeps on the heap, measured: the stored outline's edge cache, its set's
/// water line and treatment, and the treatment as the canvas's coast treatments index it (counted
/// even when it is theirs, shared, so the sum can only overstate). The map and the outline are the
/// session's, shared.
fn base_bytes(detailed: &Detailed, set: &ConsequenceSet, coast: &GivenCoast) -> u64 {
    let area = |a: &MultiPolygon| a.heap_bytes().unwrap_or(u64::MAX);
    let mut total = detailed.cache.heap_bytes().saturating_add(area(&set.line));
    if let Some(c) = &set.coast {
        let t = &c.treated;
        let lines = t.hatching.iter().chain(&t.ripples).flat_map(|l| [&l.spine, &l.ink]);
        for a in t.shallows.iter().map(|b| &b.area).chain(lines) {
            total = total.saturating_add(area(a));
        }
    }
    total.saturating_add(coast.retained_bytes().unwrap_or(u64::MAX))
}

/// The area of cell (`x`, `y`) of the grid of `q` quanta per pixel.
fn cell_area(q: u32, (x, y): (i64, i64)) -> Option<GridRect> {
    let side = gpu::SIDE.checked_mul(i64::from(q))?;
    Some(GridRect::new(GridPoint::new(x.checked_mul(side)?, y.checked_mul(side)?), GridPoint::new((x + 1).checked_mul(side)?, (y + 1).checked_mul(side)?)))
}

/// The flat, full-detail edge of `outline`: its rings as stored (what a flat list draws).
fn flat_detailed(outline: &Outline, seed: Seed, limits: &Limits) -> Result<Detailed, Stop> {
    let styles = outline.owners().map(|o| (o, EdgeStyle::smooth(seed))).collect::<BTreeMap<Owner, EdgeStyle>>();
    fantasymapcraft_region::derive(outline, &styles, EdgeLod::FULL, limits, &EdgeBudget::default(), None).map_err(|e| Stop::Failed(message(&e.message())))
}

fn failed(e: &dyn Explain) -> Stop {
    Stop::Failed(message(&e.message()))
}

/// `items`' coast groups of land `id`, at any depth, in order.
fn coast_groups(items: &[Item], id: ObjectId, out: &mut Vec<Item>) {
    for item in items {
        if let Item::Group { object, consequence, items, .. } = item {
            if *consequence && *object == Some(id) {
                out.push(item.clone());
            } else if object.is_none() {
                coast_groups(items, id, out);
            }
        }
    }
}

impl Job {
    fn checked(&self, cancel: &CancelToken) -> Result<(), Stop> {
        if cancel.is_cancelled() { Err(Stop::Cancelled) } else { Ok(()) }
    }

    /// The stored outline's coast set (the first update works it out).
    fn base(&self, cancel: &CancelToken) -> Result<Arc<Base>, Stop> {
        if let Some(b) = &self.base {
            return Ok(Arc::clone(b));
        }
        let limits = self.map.meta().limits;
        let outline = outline_of(&self.map, self.target).ok_or_else(|| Stop::Failed(tr("The land painted is gone.").to_owned()))?.clone();
        let (line, coast) = styles(&self.look).ok_or_else(|| Stop::Failed(tr("This look draws no water line beside the coast.").to_owned()))?;
        let treatment = coast_treatment(&coast, self.map.meta().seed).map_err(|e| failed(&e))?;
        let detailed = flat_detailed(&outline, self.map.meta().seed, &limits)?;
        self.checked(cancel)?;
        let style = SetStyle { line, coast: Some((treatment, EdgeLod::FULL)) };
        let mut meter = Steps { left: self.steps, cancel };
        let set = ConsequenceSet::derive_styled_metered(self.target, 1, &detailed, &style, &limits, &SetBudget::default(), &mut meter)
            .map_err(|e| self.why(cancel, &e))?;
        let coast = match &self.base_coast {
            Some(c) => c.clone(),
            None => {
                let treated = set.coast.as_ref().map(|c| c.treated.clone()).ok_or_else(|| Stop::Failed(tr("The coast treatment was left out.").to_owned()))?;
                GivenCoast::of_treated(&outline, treatment, treated, EdgeLod::FULL, limits, &mut meter).map_err(|e| self.why(cancel, &e))?
            }
        };
        let bytes = base_bytes(&detailed, &set, &coast);
        Ok(Arc::new(Base { map: self.map.clone(), outline, detailed, set, style, treatment, coast, bytes }))
    }

    fn why(&self, cancel: &CancelToken, e: &fantasymapcraft_brush::BrushError) -> Stop {
        if cancel.is_cancelled() {
            Stop::Cancelled
        } else if matches!(e, fantasymapcraft_brush::BrushError::OverVertexBudget { .. }) {
            Stop::Failed(tr("this coast is too large to redraw its ripples under the pen within the canvas's budget").to_owned())
        } else {
            failed(e)
        }
    }

    /// The update (see the [module](self) docs).
    fn run(self, cancel: &CancelToken) -> Result<Done, Stop> {
        wait_while_held(&self.hold, cancel);
        self.checked(cancel)?;
        let base = self.base(cancel)?;
        let limits = self.map.meta().limits;
        // The stroke's dry body so far, by the function the engine's commit makes its stored body
        // with (`brush::body`, through `brush::ribbon_body`), under the default budgets but the
        // recipe's vertices a map unit (the commit's check, not the shape's).
        let budget = BodyBudget {
            max_chain_vertices: DEFAULT_MAX_CHAIN_VERTICES,
            max_disc_vertices: DEFAULT_MAX_DISC_VERTICES,
            max_vertices_per_mu: u32::MAX,
            boolean: BooleanBudget::default(),
        };
        let chain = Chain { vertices: self.batch.vertices.to_vec(), stable_segments: 0 };
        let body = fantasymapcraft_brush::body(&chain, Nib::Round, self.batch.tolerance, &limits, &budget).map_err(|e| failed(&e))?;
        self.checked(cancel)?;
        let mode = if self.batch.erase { Mode::Remove } else { Mode::Add };
        let owner = ObjectId::from_raw(OWNER).ok_or_else(|| Stop::Failed(tr("The land painted is gone.").to_owned()))?;
        let applied = stack_apply(&base.outline, &body, mode, owner, &limits, &RegionBudget { boolean: BooleanBudget::default() }).map_err(|e| failed(&e))?;
        self.checked(cancel)?;
        let detailed = flat_detailed(&applied.outline, self.map.meta().seed, &limits)?;
        let dirty = applied.dirty.unwrap_or_else(|| GridRect::new(GridPoint::new(0, 0), GridPoint::new(0, 0)));
        let step = Revision { revision: self.revision.saturating_add(1), previous: &base.detailed, detailed: &detailed, dirty };
        let mut meter = Steps { left: self.steps, cancel };
        let (set, changes) =
            base.set.next_styled_metered(&step, &[dirty], &base.style, &limits, &SetBudget::default(), &mut meter).map_err(|e| self.why(cancel, &e))?;
        self.checked(cancel)?;
        // The cells on screen the set changed in (a pixel's margin, for the ink's edge).
        let window = (|| {
            let lo = cell_area(self.q, (self.window[0], self.window[1]))?;
            let hi = cell_area(self.q, (self.window[2], self.window[3]))?;
            Some(lo.union(hi))
        })();
        let areas: Vec<GridRect> = match changes {
            SetChanges::None => Vec::new(),
            SetChanges::Within(areas) => areas,
            SetChanges::Whole => window.into_iter().collect(),
        };
        let margin = 2 * i64::from(self.q);
        let grow = |r: GridRect| GridRect::new(GridPoint::new(r.min().x - margin, r.min().y - margin), GridPoint::new(r.max().x + margin, r.max().y + margin));
        let mut cells = BTreeSet::new();
        for y in self.window[1]..=self.window[3] {
            for x in self.window[0]..=self.window[2] {
                if cell_area(self.q, (x, y)).is_some_and(|c| areas.iter().any(|a| grow(*a).intersects(&c))) {
                    cells.insert((x, y));
                }
            }
        }
        let mut drawn = BTreeMap::new();
        if !cells.is_empty() {
            // A map holding the new outline, as the stroke's commit will (its body as a polygon
            // entry, so the stack is a valid one), given the set's treatment.
            let live = self.with_outline(&base.map, &applied.outline, body, mode)?;
            let treated = set.coast.map(|c| c.treated).ok_or_else(|| Stop::Failed(tr("The coast treatment was left out.").to_owned()))?;
            let coast =
                GivenCoast::of_treated(&applied.outline, base.treatment, treated, EdgeLod::FULL, limits, &mut meter).map_err(|e| self.why(cancel, &e))?;
            drawn = self.draw(&live, coast, &cells, cancel)?;
        }
        let fresh: BTreeSet<(i64, i64)> = cells.difference(&self.drawn).copied().collect();
        let base_tiles = self.draw(&base.map, base.coast.clone(), &fresh, cancel)?;
        Ok(Done { revision: self.revision, sealed: self.batch.sealed, q: self.q, base, set: drawn, base_tiles })
    }

    /// `map` with the land's stored outline `outline`, its stack given `body` as a polygon entry.
    fn with_outline(&self, map: &Map, outline: &Outline, body: MultiPolygon, mode: Mode) -> Result<Map, Stop> {
        let gone = || Stop::Failed(tr("The land painted is gone.").to_owned());
        let content = map.object(self.target).ok_or_else(gone)?.content().clone();
        let Payload::Painted { kind, painted } = content.payload else { return Err(gone()) };
        let brush = BrushRef {
            id: BrushId::new(fantasymapcraft_engine::tools::land::FILL_BRUSH).map_err(|e| failed(&e))?,
            version: fantasymapcraft_engine::tools::land::FILL_BRUSH_VERSION,
        };
        let id = ObjectId::from_raw(OWNER).ok_or_else(gone)?;
        let entry = Entry::polygon(PolygonEntry { id, brush, seed: Seed(0), mode, body, tips: None }).map_err(|e| failed(&e))?;
        let mut entries = painted.entries;
        entries.push(entry);
        let painted = Painted { base: painted.base, entries, outline: outline.clone() };
        let content = ObjectContent { payload: Payload::Painted { kind, painted }, ..content };
        map.with_object(self.target, content, &mut Bookkeeping::default()).map_err(|e| failed(&e))
    }

    /// The land's coast groups of `map` drawn in each of `cells`, given `coast`; `None` where
    /// nothing is drawn.
    fn draw(&self, map: &Map, coast: GivenCoast, cells: &BTreeSet<(i64, i64)>, cancel: &CancelToken) -> Result<BTreeMap<(i64, i64), Option<Pixels>>, Stop> {
        let mut out = BTreeMap::new();
        let Some(area) = cells.iter().filter_map(|c| cell_area(self.q, *c)).reduce(GridRect::union) else { return Ok(out) };
        let mut given = GivenCoasts::only_given();
        if let Some(sheets) = &self.sheets {
            given = given.with_sheets(Arc::clone(sheets));
        }
        given.insert(self.target, coast);
        let mut work = Work::new(Budget::default(), cancel, &NoProgress);
        let view = View { id: self.view, map, packs: &self.packs, fonts: self.fonts, workers: &fantasymapcraft_derive::InOrder };
        let pixel = Quanta(i64::from(self.q));
        let built = build_display_list_given(view, &self.look, &given, Lod::FULL, refit_area(area, pixel, map), &Partition::none(), &mut work)
            .map_err(|e| if cancel.is_cancelled() { Stop::Cancelled } else { failed(&e) })?;
        let mut items = Vec::new();
        coast_groups(built.list.items(), self.target, &mut items);
        let list = DisplayList::new(items, built.list.defs().clone(), built.list.view_id(), built.list.lod())
            .and_then(|list| refit_list(list, area, pixel, map, &mut work))
            .map_err(|e| if cancel.is_cancelled() { Stop::Cancelled } else { failed(&e) })?;
        for cell in cells {
            self.checked(cancel)?;
            let Some(a) = cell_area(self.q, *cell) else { continue };
            let pixels = super::tiles::render(&list, a, TILE, TILE, cancel).map_err(Stop::Failed)?;
            let inked = pixels.rgba().as_chunks::<4>().0.iter().any(|p| p[3] != 0);
            out.insert(*cell, inked.then_some(pixels));
        }
        Ok(out)
    }
}

/// What the frame draws of the live coast: the run's sets over the cells drawn out, each at its
/// weight, and the newest set whole (a simplified frame's).
pub(super) struct LiveRun {
    pub origin: [i32; 2],
    pub sets: Vec<(Vec<SetTile>, f32)>,
    pub newest: Vec<SetTile>,
}

impl Live {
    /// Whether an update runs or waits to be shown: the editor asks for frames to see it.
    pub(crate) fn working(&self) -> bool {
        self.stroke.as_ref().is_some_and(|s| s.running.is_some() || s.staged.is_some())
    }

    /// What it keeps, in bytes, counted with the canvas's caches: the stored outline's set and the
    /// updates' pixels not yet in the atlas.
    pub(crate) fn bytes(&self) -> u64 {
        self.stroke.as_ref().map_or(0, |s| s.base.as_ref().map_or(0, |b| b.bytes).saturating_add(s.staged.as_ref().map_or(0, Done::bytes)))
    }

    /// The atlas slots its tiles take.
    pub(crate) fn slots(&self) -> usize {
        self.stroke.as_ref().map_or(0, |s| s.keys().len())
    }

    /// Said once each in the live region (rule 21).
    pub(crate) fn take_fresh(&mut self) -> Vec<String> {
        std::mem::take(&mut self.fresh)
    }

    /// Why the frame is simplified for it, if it is.
    pub(crate) fn overflow(&self) -> Option<&str> {
        self.stroke.as_ref().and_then(|s| s.overflow.as_deref())
    }

    /// Why the stroke drawn has no live coast after all, if it has none (said while it is
    /// drawn, and once it is forgotten until the next stroke begins; the guard's own text is the
    /// brush's note).
    pub(crate) fn note(&self) -> Option<&str> {
        self.stroke.as_ref().map_or(self.said_off.as_deref(), |s| s.off.as_deref())
    }

    /// The run's sets over `out` (the cells shown drawn out) at `now`.
    pub(super) fn run(&self, grid: PixelGrid, out: &[(i64, i64)], now: f64) -> Option<LiveRun> {
        let s = self.stroke.as_ref()?;
        if s.sets.is_empty() || out.is_empty() || s.q != Some(grid.q) {
            return None;
        }
        let tiles = |set: &Set| -> Vec<SetTile> {
            out.iter()
                .filter_map(|c| {
                    let key = set.tiles.get(c).or_else(|| s.base_tiles.get(c))?.as_ref()?;
                    Some(SetTile { col: i32::try_from(c.0).ok()?, row: i32::try_from(c.1).ok()?, key: *key })
                })
                .collect()
        };
        // Sets are shown one at a time, so a fade has one outgoing set: the one before.
        let sets: Vec<(Vec<SetTile>, f32)> = match (&s.fade, s.sets.as_slice()) {
            (Some(f), [.., before, newest]) if f.fading(now) => {
                let (out, m) = f.weights(now);
                vec![(tiles(before), out.first().copied().unwrap_or(0.0)), (tiles(newest), m)]
            }
            (_, [.., newest]) => vec![(tiles(newest), 1.0)],
            (_, []) => Vec::new(),
        };
        let newest = s.sets.last().map(tiles).unwrap_or_default();
        let origin = [-grid.offset[0], -grid.offset[1]].map(|v| i32::try_from(v).unwrap_or(0));
        Some(LiveRun { origin, sets, newest })
    }
}

/// What [`Canvas::live_frame`] reads of the frame.
pub(super) struct LiveFrame<'a> {
    pub map: &'a Map,
    pub look: &'a Look,
    pub packs: &'a [Arc<Pack>],
    pub fonts: &'static fantasymapcraft_derive::Fonts,
    pub view: ViewId,
    pub grid: PixelGrid,
    pub window: [i64; 4],
    pub now: f64,
    pub form_ms: f64,
}

impl Canvas {
    /// The open stroke's chain as it stands (or its sealed chain), on the GPU path: a batch of
    /// another stroke ends the one before, whose cells are drawn whole again.
    pub(crate) fn live_feed(&mut self, batch: Batch) {
        if !self.route.is_gpu() || self.live.done == Some(batch.tx) {
            return;
        }
        if self.live.stroke.as_ref().is_some_and(|s| s.tx != batch.tx) {
            self.live_drop();
        }
        let live = &mut self.live;
        if live.stroke.is_none() {
            live.said_off = None;
        }
        let s = live.stroke.get_or_insert_with(|| Stroke::new(batch.tx, batch.target));
        if s.batch.as_ref().is_some_and(|b| b.sealed || (b.from == batch.from && !batch.sealed)) {
            return;
        }
        s.revision += 1;
        live.counts.fed = s.revision;
        s.batch = Some(batch);
    }

    /// An undo was admitted (the editor's `history.undo`, from any of its controls): the
    /// stroke's live coast ends at the next frame, its cells drawn whole from the map restored.
    pub(crate) fn live_undone(&mut self) {
        self.drop_lifted_sweeps();
        if let Some(s) = self.live.stroke.as_mut() {
            s.undone = true;
        }
    }

    /// The length of the session's redo list, once a frame before the canvas is drawn: when it
    /// grew (an undo by a path that is not the editor's command) the stroke's live coast ends
    /// as at [`Canvas::live_undone`].
    pub(crate) fn live_note_history(&mut self, redo: usize) {
        if redo > self.live.redo {
            self.live_undone();
        }
        self.live.redo = redo;
    }

    /// The stroke `tx` was withdrawn (Escape): its cells show the stored coast again at once,
    /// and are drawn whole.
    pub(crate) fn live_cancel(&mut self, tx: TxId) {
        let Some(s) = self.live.stroke.as_mut().filter(|s| s.tx == tx) else { return };
        s.stop(None);
        if let (Some(up), Some(g)) = (s.uploading.take(), self.gpu.as_mut()) {
            for k in up.keys() {
                g.remove(k);
            }
        }
        if !s.sets.is_empty() {
            let gone: Vec<fantasymapcraft_gpu::TileKey> = s.sets.iter().flat_map(|set| set.tiles.values().flatten().copied()).collect();
            s.sets = vec![Set { tiles: BTreeMap::new() }];
            s.fade = None;
            if let Some(g) = self.gpu.as_mut() {
                for k in gone {
                    g.remove(k);
                }
            }
        }
    }

    /// The stroke `tx` went on as another at the per-stroke limit: its coast follows at pen-up,
    /// said once.
    pub(crate) fn live_continued(&mut self, tx: TxId, continuation: TxId) {
        if let Some(s) = self.live.stroke.as_mut().filter(|s| s.tx == tx) {
            let why = tr("Coast ripples follow when the pen lifts on a stroke this long.").to_owned();
            if s.off.is_none() {
                self.live.fresh.push(why.clone());
            }
            s.stop(Some(why));
        }
        // Its continuation is another stroke, over the land as it was before this one commits:
        // it gets no live coast either.
        self.live.done = Some(continuation);
    }

    /// The live sets' tiles let go (the atlas was made again, the tiles forgotten, another zoom):
    /// the newest batch's update runs again and its sets are drawn anew.
    pub(super) fn live_reset(&mut self) {
        let Some(s) = self.live.stroke.as_mut() else { return };
        let keys = s.keys();
        s.base_tiles.clear();
        s.sets.clear();
        s.staged = None;
        s.uploading = None;
        s.fade = None;
        s.running = None;
        s.started = 0;
        if let Some(g) = self.gpu.as_mut() {
            for k in keys {
                g.remove(k);
            }
        }
    }

    /// A frame with no land layer to draw in: a stroke's live coast ends at once, forgotten.
    pub(super) fn live_abandon(&mut self) {
        if self.live.stroke.is_some() {
            self.live_drop();
        }
    }

    /// Forgets the stroke now: its tiles freed, every tile drawn out forgotten (drawn again).
    fn live_drop(&mut self) {
        let Some(s) = self.live.stroke.take() else { return };
        self.live.done = Some(s.tx);
        self.live.said_off.clone_from(&s.off);
        if let Some(g) = self.gpu.as_mut() {
            for k in s.keys() {
                g.remove(k);
            }
        }
        let out: Vec<TileKey> =
            self.tiles.iter().filter(|(k, t)| matches!(k.grid, Grid::Quanta(_)) && matches!(t.held, Held::Atlas(Some(s)) if s.out)).map(|(k, _)| *k).collect();
        for k in out {
            self.forget(k);
        }
    }

    /// Once a frame on the GPU path, before its tiles are drawn: the update finished taken and its
    /// set shown (its tiles put in the atlas), the next one started, the stroke settled at pen-up;
    /// the cells to draw out.
    pub(super) fn live_frame(&mut self, f: &LiveFrame<'_>) -> BTreeSet<(i64, i64)> {
        let Some(s) = self.live.stroke.as_mut() else { return BTreeSet::new() };
        // The guard, and what else gives no live coast, at the stroke's first frame.
        if s.map0.is_none() && !s.ended {
            match verdict_given((f.map, self.own_land), f.look, self.live.max_vertices, &self.coasts) {
                Verdict::Live if !crate::threads::none_beside() => {}
                Verdict::Large => {
                    self.live.counts.refused += 1;
                    if self.live.said_large != Some(s.target) {
                        self.live.said_large = Some(s.target);
                        self.live.fresh.push(large().to_owned());
                    }
                    s.stop(None);
                }
                _ => s.stop(None),
            }
            if !s.ended && super::brush::land_target(f.map, self.own_land.map(|o| o.0)) != Some(s.target) {
                s.stop(None);
            }
            if !s.ended {
                self.live.said_large = None;
                s.map0 = Some(f.map.clone());
                s.look = Some(Arc::new(f.look.clone()));
            }
        }
        // Another zoom: the sets are of the old grid, drawn again for the new one.
        if s.q.is_some_and(|q| q != f.grid.q) {
            self.live_reset();
        }
        let Some(s) = self.live.stroke.as_mut() else { return BTreeSet::new() };
        s.q = Some(f.grid.q);
        // The update finished. While a set is put in the atlas the next result waits for it: replaced
        // each time, no set would be shown under steady input, also past PATIENCE. Only the sealed
        // update, the stroke's last, replaces it, so that pen-up waits for no older set.
        let last = s.batch.as_ref().is_some_and(|b| b.sealed) && s.running.as_ref().is_some_and(|r| r.revision == s.revision);
        if (s.uploading.is_none() || last)
            && let Some(result) = s.running.as_ref().and_then(|r| r.worker.poll())
        {
            s.running = None;
            match result {
                Ok(Ok(done)) => {
                    s.patience = 0;
                    s.base = Some(Arc::clone(&done.base));
                    if done.q == f.grid.q && !s.ended {
                        // The sealed update replaces the one being put in the atlas: its tiles go.
                        if let (Some(up), Some(g)) = (s.uploading.take(), self.gpu.as_mut()) {
                            for k in up.keys() {
                                g.remove(k);
                            }
                        }
                        s.staged = Some(done);
                    }
                }
                Ok(Err(Stop::Cancelled)) => {}
                Ok(Err(Stop::Failed(why))) | Err(why) => {
                    let said = crate::i18n::trf("Coast ripples follow when the pen lifts: {why}", &[("why", why.as_str())]);
                    self.live.fresh.push(said.clone());
                    s.stop(Some(said));
                }
            }
        }
        // Past the memory left beside the canvas's other caches: refused, said.
        let room = (self.allowance / super::coasts::MAX_SHARE).saturating_sub(self.coasts.retained());
        let held = s.base.as_ref().map_or(0, |b| b.bytes).saturating_add(s.staged.as_ref().map_or(0, Done::bytes));
        if !s.ended && held > room {
            let said = no_memory().to_owned();
            self.live.fresh.push(said.clone());
            s.stop(Some(said));
            s.base = None;
        }
        // A fade finished: the outgoing sets go.
        if !s.fading(f.now) && s.sets.len() > 1 {
            let gone: Vec<Set> = s.sets.drain(..s.sets.len() - 1).collect();
            let kept: BTreeSet<fantasymapcraft_gpu::TileKey> = s.keys().into_iter().collect();
            if let Some(g) = self.gpu.as_mut() {
                for k in gone.iter().flat_map(|set| set.tiles.values().flatten()).filter(|k| !kept.contains(k)) {
                    g.remove(*k);
                }
            }
            if let Some(fade) = &mut s.fade {
                fade.finish();
            }
        }
        // The newest update put in the atlas a few tiles a frame once no fade runs, then shown.
        if !s.fading(f.now) && !s.ended && s.staged.is_some() {
            if s.uploading.is_none() {
                let need = s.staged.as_ref().map_or(0, |d| {
                    d.set.values().flatten().count() + d.base_tiles.iter().filter(|(c, p)| p.is_some() && !s.base_tiles.contains_key(c)).count()
                });
                let slots = self.gpu.as_ref().map_or(0, gpu::GpuCanvas::slots);
                let used =
                    self.tiles.values().map(|t| if let Held::Atlas(split) = t.held { gpu::parts_of(split).len() } else { 0 }).sum::<usize>() + s.keys().len();
                if used.saturating_add(need) <= slots {
                    let surface = FIRST_SURFACE | (self.live.next_surface & (FIRST_SURFACE - 1));
                    self.live.next_surface = self.live.next_surface.wrapping_add(1);
                    s.uploading = Some(Uploading { surface, set: Set { tiles: BTreeMap::new() }, base: Vec::new() });
                } else {
                    s.staged = None;
                    s.overflow = Some(no_slots().to_owned());
                }
            }
            let mut failed = false;
            if let (Some(up), Some(done), Some(g)) = (s.uploading.as_mut(), s.staged.as_mut(), self.gpu.as_mut()) {
                let _part = within(self.parts.as_ref(), FramePart::Uploads);
                let mut put = 0;
                while put < UPLOADS_PER_FRAME && !failed && !(cfg!(debug_assertions) && self.live.upload_hold) {
                    let (cell, pixels, base) = if let Some((cell, p)) = done.base_tiles.pop_first() {
                        if s.base_tiles.contains_key(&cell) {
                            continue;
                        }
                        (cell, p, true)
                    } else if let Some((cell, p)) = done.set.pop_first() {
                        (cell, p, false)
                    } else {
                        break;
                    };
                    let key = pixels.map(|p| {
                        let surface = if base { FIRST_SURFACE - 1 } else { up.surface };
                        let key = fantasymapcraft_gpu::TileKey { surface, col: i32::try_from(cell.0).unwrap_or(0), row: i32::try_from(cell.1).unwrap_or(0) };
                        put += 1;
                        failed |= g.upload(key, &p).is_err();
                        key
                    });
                    if base {
                        up.base.push((cell, key));
                    } else {
                        up.set.tiles.insert(cell, key);
                    }
                }
            }
            let finished = s.staged.as_ref().is_some_and(|d| d.set.is_empty() && d.base_tiles.is_empty());
            if failed {
                // The atlas cannot hold the set: what is uploaded goes, and the frame says so.
                if let (Some(up), Some(g)) = (s.uploading.take(), self.gpu.as_mut()) {
                    for k in up.keys() {
                        g.remove(k);
                    }
                }
                s.staged = None;
                s.overflow = Some(no_slots().to_owned());
            } else if finished && let (Some(up), Some(done)) = (s.uploading.take(), s.staged.take()) {
                if s.fade.is_none() {
                    s.fade = Fade::new(f.form_ms).ok();
                }
                // Without a fade (none could be made) the set is shown whole at once.
                if s.fade.as_mut().is_none_or(|fade| fade.publish(f.now, true).is_ok()) {
                    s.base_tiles.extend(up.base);
                    if s.sets.is_empty() {
                        s.sets.push(Set { tiles: BTreeMap::new() });
                    }
                    s.sets.push(up.set);
                    s.last_shown |= done.sealed;
                    self.live.counts.published.push(done.revision);
                    s.overflow = None;
                } else if let Some(g) = self.gpu.as_mut() {
                    // Not shown: its tiles go with it.
                    for k in up.keys() {
                        g.remove(k);
                    }
                }
            }
            if s.overflow.is_some() && s.batch.as_ref().is_some_and(|b| b.sealed) {
                s.stop(None);
            }
        }
        // The next update: the newest batch, one at a time.
        let newer = s.batch.as_ref().filter(|_| s.revision > s.started && !s.ended && s.off.is_none()).cloned();
        if let Some(batch) = newer {
            if let Some(r) = &s.running
                && r.revision < s.revision
                && (batch.sealed || s.patience < PATIENCE)
            {
                r.worker.cancel();
                s.running = None;
                s.patience += 1;
                self.live.counts.cancelled += 1;
            }
            // The stored outline's treatment, as the canvas's coast treatments hold it; while they
            // work it out, or refused it for want of room, the update works it out itself. One they
            // refused past 5a-ii's steps gives no live coast either: said, as the guard is.
            let base_coast = match s.map0.as_ref().and_then(|m| self.coasts.given().for_object(m, s.target)) {
                Some(GivenFor::Coast(c)) => Some(c.clone()),
                Some(GivenFor::Refused(_)) if s.map0.as_ref().is_some_and(|m| self.coasts.refused_as_large(m, s.target)) => {
                    self.live.counts.refused += 1;
                    if self.live.said_large != Some(s.target) {
                        self.live.said_large = Some(s.target);
                        self.live.fresh.push(large().to_owned());
                    }
                    s.stop(Some(large().to_owned()));
                    None
                }
                Some(GivenFor::Refused(_)) | None => None,
            };
            // What the update will hold at most, checked before it starts: a set's and the stored
            // coast's tile in every cell on screen, beside what is held already.
            let cells = u64::try_from((f.window[2] - f.window[0] + 1).max(0).saturating_mul((f.window[3] - f.window[1] + 1).max(0))).unwrap_or(u64::MAX);
            let tile = u64::from(TILE) * u64::from(TILE) * 4;
            let most = cells.saturating_mul(2).saturating_mul(tile).saturating_add(s.base.as_ref().map_or(0, |b| b.bytes));
            if !s.ended && s.running.is_none() && most > room {
                self.live.counts.memory_refused += 1;
                let said = no_memory().to_owned();
                self.live.fresh.push(said.clone());
                s.stop(Some(said));
            }
            if !s.ended
                && s.running.is_none()
                && let (Some(base_map), Some(look)) = (s.map0.clone(), s.look.clone())
            {
                let job = Job {
                    map: base_map,
                    look,
                    packs: f.packs.to_vec(),
                    fonts: f.fonts,
                    view: f.view,
                    target: s.target,
                    q: f.grid.q,
                    window: f.window,
                    base: s.base.clone(),
                    base_coast: s.base.as_ref().map(|b| b.coast.clone()).or(base_coast),
                    drawn: s.base_tiles.keys().copied().collect(),
                    batch,
                    revision: s.revision,
                    steps: self.live.steps,
                    hold: Arc::clone(&self.live.hold),
                    sheets: self.coasts.given().shared_sheets(),
                };
                let completed = Arc::clone(&self.live.completed);
                let revision = s.revision;
                match Worker::start("live coast", move |cancel| {
                    let result = job.run(cancel);
                    completed.fetch_max(revision, std::sync::atomic::Ordering::SeqCst);
                    result
                }) {
                    Ok(worker) => {
                        s.running = Some(Running { worker, revision: s.revision });
                        s.started = s.revision;
                        self.live.counts.started.push(s.revision);
                    }
                    Err(why) => {
                        self.live.fresh.push(why.clone());
                        s.stop(Some(why));
                    }
                }
            }
        }
        // Settled: the sealed chain's set drawn whole on an earlier frame, the stroke committed
        // (the stored outline is another) and the canvas's coast treatments hold the new
        // outline's. A stroke whose land changed otherwise ends too.
        let stored = outline_of(f.map, s.target);
        let moved = match (s.map0.as_ref().and_then(|m| outline_of(m, s.target)), stored) {
            (Some(b), Some(o)) => !Arc::ptr_eq(b.shared_index(), o.shared_index()),
            (Some(_), None) => true,
            (None, _) => false,
        };
        let sealed = s.batch.as_ref().is_some_and(|b| b.sealed);
        // Another map (one opened or read again: its identity differs), or the land gone: the
        // stroke's live coast ends, whatever its commit does (it would wait for a treatment of a
        // land that is not there).
        let other_map = s.map0.as_ref().is_some_and(|m| m.meta().id != f.map.meta().id);
        let gone = s.map0.is_some() && stored.is_none();
        // Undone before the hand-off (the history's redo list grew, [`Canvas::live_note_history`]):
        // the stored outline may be the one beneath the stroke again, the same storage, so the
        // outline's identity alone cannot tell.
        if !s.ended
            && (s.undone
                || other_map
                || gone
                || (moved && (!sealed || (s.last_drawn && !s.fading(f.now) && self.coasts.given().for_object(f.map, s.target).is_some()))))
        {
            s.stop(None);
        }
        if s.ended || s.sets.is_empty() {
            return BTreeSet::new();
        }
        s.last_drawn = s.last_shown;
        s.base_tiles.keys().copied().filter(|(x, y)| (f.window[0]..=f.window[2]).contains(x) && (f.window[1]..=f.window[3]).contains(y)).collect()
    }

    /// After the frame: a stroke whose cells are all drawn whole again (none of those shown is
    /// drawn out) is forgotten, its tiles freed, and the tiles drawn out off screen go.
    pub(super) fn live_end(&mut self, shown_out: usize) {
        if self.live.stroke.as_ref().is_some_and(|s| s.ended && shown_out == 0) {
            self.live_drop();
        }
    }

    /// Whether the live coast wants another frame: an update running or waiting, a fade, cells
    /// still drawn out.
    pub(super) fn live_busy(&self, now: f64) -> bool {
        self.live
            .stroke
            .as_ref()
            .is_some_and(|s| s.running.is_some() || s.staged.is_some() || s.fading(now) || s.ended || (s.revision > s.started && s.off.is_none()))
    }

    /// Whether the cells drawn out keep their tiles of the view beneath the stroke: until the
    /// stroke has handed off (settled, or ended otherwise), so its wet ink still erases or covers
    /// the sets beneath it there, whatever set they show. Taking the committed view's tiles
    /// earlier would drop the wet stroke in those cells and show a set an update behind the
    /// sealed chain inside its coverage.
    pub(super) fn live_holds(&self) -> bool {
        self.live.stroke.as_ref().is_some_and(|s| !s.ended && !s.sets.is_empty())
    }

    /// The land whose coast groups the tiles drawn out leave out.
    pub(super) fn live_target(&self) -> Option<ObjectId> {
        self.live.stroke.as_ref().map(|s| s.target)
    }
}
