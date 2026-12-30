//! The vector side's background thread: a stroke's dry body (`brush::ribbon_body`, the booleans
//! that never run on the UI thread, CONCEPT §2.8), the land after a land stroke (`crate::land`)
//! with its water line, and the canvas's CPU tiles, drawn by `render` as
//! `derive::Item::Path`s. Jobs run one at a time, in the order sent, and each answer names its job.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread::JoinHandle;
use std::time::Instant;

use fantasymapcraft_base::{Limits, Mu};
use fantasymapcraft_brush::hand::{self as adapter, MouseOutTaper};
use fantasymapcraft_brush::{BodyBudget, ribbon_body};
use fantasymapcraft_brush_model::{Owner, Recipe, Ribbon};
use fantasymapcraft_derive::{CancelToken, Defs, DisplayList, Item, Lod, NoProgress, Paint, PathStyle, Pixels, Target, ViewId};
use fantasymapcraft_geom::{GridPoint, GridRect, MultiPolygon};
use fantasymapcraft_gpu::TILE;
use fantasymapcraft_pack::Colour;
use fantasymapcraft_region::{EdgeBudget, EdgeStyle, apply_ribbon, derive};
use fantasymapcraft_region::{WaterBudget, water_line};
use fantasymapcraft_render::{PixelRect, Raster};
use fantasymapcraft_stroke::HandParams;

use crate::land::{LAND_LOD, LandAfter};
use crate::stroke::MIN_FEATURE_MU;
use crate::view::tile_area;
use crate::{Water, say};

/// Work for the thread.
pub enum Job {
    /// The dry body of stroke `id`.
    Body { id: u64, ribbon: Box<Ribbon>, recipe: Box<Recipe>, params: HandParams },
    /// The land after land stroke `id`: the ribbon applied to the land before it, the rough
    /// edge derived (`crate::land`), and its water line.
    Land { id: u64, ribbon: Box<Ribbon>, recipe: Box<Recipe>, params: HandParams, before: Box<LandAfter>, water: Water },
    /// Tiles of the grid at `quanta_per_px` for one layer of the canvas, drawn from `water` (a
    /// water line, stroked), `land` (its rough region in its colour) and then `bodies` (in order,
    /// bottom first) in `ink`, for canvas `version`.
    Tiles {
        layer: TileLayer,
        version: u64,
        quanta_per_px: u32,
        tiles: Vec<(i32, i32)>,
        water: Option<(Arc<MultiPolygon>, Water)>,
        land: Option<(Arc<MultiPolygon>, [u8; 4])>,
        bodies: Vec<Arc<MultiPolygon>>,
        ink: [u8; 4],
    },
}

/// The canvas's layers of tiles, bottom first: the coast's water line (its consequence, under the
/// land as the painted builder lays it), the land, then the marks (fix round 6; architecture §5.3:
/// a pending target's run draws its layer's tiles as its own).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum TileLayer {
    Water,
    Land,
    Marks,
}

/// Each tile's pixels, `None` where no ink falls.
pub type DrawnTiles = Vec<((i32, i32), Result<Option<Pixels>, String>)>;

/// What a job gave.
pub enum Done {
    Body {
        id: u64,
        body: Result<Arc<MultiPolygon>, String>,
        ms: f64,
    },
    Land {
        id: u64,
        land: Result<Arc<LandAfter>, String>,
        ms: f64,
    },
    /// Each tile's pixels, `None` where no ink falls.
    Tiles {
        layer: TileLayer,
        version: u64,
        quanta_per_px: u32,
        tiles: DrawnTiles,
        ms: f64,
    },
}

/// The thread and its two channels.
pub struct Drier {
    jobs: Option<Sender<Job>>,
    done: Receiver<Done>,
    pending: usize,
    thread: Option<JoinHandle<()>>,
    /// Set when the rig closes: queued jobs are dropped, not run.
    closing: Arc<AtomicBool>,
}

impl std::fmt::Debug for Drier {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Drier").field("pending", &self.pending).finish_non_exhaustive()
    }
}

impl Drier {
    pub fn spawn() -> Result<Drier, String> {
        let (jobs, rx) = channel::<Job>();
        let (tx, done) = channel::<Done>();
        let closing = Arc::new(AtomicBool::new(false));
        let stop = closing.clone();
        let thread = std::thread::Builder::new()
            .name("feelrig-drier".into())
            .spawn(move || {
                while let Ok(job) = rx.recv() {
                    if stop.load(Ordering::Acquire) || tx.send(run(job, &stop)).is_err() {
                        break;
                    }
                }
            })
            .map_err(|e| format!("the drying thread could not start: {e}"))?;
        Ok(Drier { jobs: Some(jobs), done, pending: 0, thread: Some(thread), closing })
    }

    pub fn send(&mut self, job: Job) -> Result<(), String> {
        let sent = self.jobs.as_ref().is_some_and(|j| j.send(job).is_ok());
        if sent {
            self.pending += 1;
            Ok(())
        } else {
            Err("the drying thread has stopped".into())
        }
    }

    /// Jobs sent and not answered yet.
    pub fn pending(&self) -> usize {
        self.pending
    }

    /// The next answer: waiting for it if `block` and a job is pending.
    pub fn next(&mut self, block: bool) -> Option<Done> {
        let got = if block && self.pending > 0 { self.done.recv().ok() } else { self.done.try_recv().ok() };
        if got.is_some() {
            self.pending = self.pending.saturating_sub(1);
        }
        got
    }
}

impl Drop for Drier {
    fn drop(&mut self) {
        // The thread finishes the body or tile it is drawing, then stops: the jobs still queued
        // are obsolete once the rig closes and are dropped unrun.
        self.closing.store(true, Ordering::Release);
        self.jobs = None;
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

fn run(job: Job, closing: &AtomicBool) -> Done {
    let t = Instant::now();
    let ms = |t: Instant| t.elapsed().as_secs_f64() * 1000.0;
    match job {
        Job::Body { id, ribbon, recipe, params } => {
            let device = adapter::device(ribbon.device);
            let taper = MouseOutTaper::new(&params, device, ribbon.draw_scale);
            let out = taper.as_ref().map(MouseOutTaper::as_out_taper);
            let body = ribbon_body(&ribbon, &recipe, Mu(MIN_FEATURE_MU), out.as_ref(), &Limits::default(), &BodyBudget::of(&recipe.budget))
                .map(Arc::new)
                .map_err(|e| say(&e));
            Done::Body { id, body, ms: ms(t) }
        }
        Job::Land { id, ribbon, recipe, params, before, water } => {
            let device = adapter::device(ribbon.device);
            let taper = MouseOutTaper::new(&params, device, ribbon.draw_scale);
            let out = taper.as_ref().map(MouseOutTaper::as_out_taper);
            let limits = Limits::default();
            let land = (|| -> Result<Arc<LandAfter>, String> {
                let applied = apply_ribbon(&before.outline, &ribbon, &recipe, Mu(MIN_FEATURE_MU), out.as_ref(), &limits, &BodyBudget::of(&recipe.budget))
                    .map_err(|e| say(&e))?;
                let mut styles = before.styles.clone();
                styles.insert(Owner::Entry(ribbon.id), EdgeStyle::of(&recipe, ribbon.seed, ribbon.draw_scale, &ribbon.overrides).map_err(|e| say(&e))?);
                let detailed = derive(&applied.outline, &styles, LAND_LOD, &limits, &EdgeBudget::default(), None).map_err(|e| say(&e))?;
                let mut after = LandAfter::of(applied.outline, styles, detailed);
                // A line that cannot be built leaves the coast without one, said (AGENTS.md rule 15).
                match water_line(&after.region, &water.line, &limits, &WaterBudget::default()) {
                    Ok(line) => after.water = Arc::new(line),
                    Err(e) => after.water_refused = Some(say(&e)),
                }
                Ok(Arc::new(after))
            })();
            Done::Land { id, land, ms: ms(t) }
        }
        Job::Tiles { layer, version, quanta_per_px, tiles, water, land, bodies, ink } => {
            let tiles = tiles
                .into_iter()
                .take_while(|_| !closing.load(Ordering::Acquire))
                .map(|(c, r)| {
                    let water = water.as_ref().map(|(l, w)| (&**l, *w));
                    ((c, r), draw_tile(quanta_per_px, c, r, water, land.as_ref().map(|(l, c)| (&**l, *c)), &bodies, ink))
                })
                .collect();
            Done::Tiles { layer, version, quanta_per_px, tiles, ms: ms(t) }
        }
    }
}

/// Tile `(col, row)` at `quanta_per_px`: the water line stroked in its ink, the land's region in
/// its colour (both straight sRGB) when they meet the tile, then every body that meets it, filled
/// with `ink`, bottom first; `None` when nothing meets it.
pub fn draw_tile(
    quanta_per_px: u32,
    col: i32,
    row: i32,
    water: Option<(&MultiPolygon, Water)>,
    land: Option<(&MultiPolygon, [u8; 4])>,
    bodies: &[Arc<MultiPolygon>],
    ink: [u8; 4],
) -> Result<Option<Pixels>, String> {
    let area = tile_area(quanta_per_px, col, row);
    let meets = |b: &MultiPolygon| b.bounds().is_some_and(|r| r.intersects(&area));
    // A line reaches half its width beyond its rings.
    let reaches = |b: &MultiPolygon, w: Water| b.bounds().is_some_and(|r| grown(r, (w.width.0 + 1) / 2 + 1).intersects(&area));
    let mut items: Vec<Item> = water
        .filter(|(l, w)| reaches(l, *w))
        .map(|(l, w)| Item::Path { geom: Arc::new(l.clone()), style: PathStyle::Stroke { width: w.width }, paint: Paint::Solid(Colour(w.ink)) })
        .into_iter()
        .collect();
    items.extend(land.filter(|(l, _)| meets(l)).map(|(l, c)| Item::Path { geom: Arc::new(l.clone()), style: PathStyle::Fill, paint: Paint::Solid(Colour(c)) }));
    items.extend(bodies.iter().filter(|b| meets(b)).map(|b| Item::Path { geom: b.clone(), style: PathStyle::Fill, paint: Paint::Solid(Colour(ink)) }));
    if items.is_empty() {
        return Ok(None);
    }
    let lod = Lod::new(0).map_err(|e| say(&e))?;
    let list = DisplayList::new(items, Defs::default(), ViewId(0), lod).map_err(|e| say(&e))?;
    let target = Target::raster(area, TILE, TILE).map_err(|e| say(&e))?;
    let never = CancelToken::new();
    let raster = Raster::prepare(&list, target, &never, &NoProgress).map_err(|e| say(&e))?;
    raster.draw(PixelRect { x: 0, y: 0, width: TILE, height: TILE }, &never).map(Some).map_err(|e| say(&e))
}

/// `r` grown by `by` quanta each way.
pub fn grown(r: GridRect, by: i64) -> GridRect {
    let (lo, hi) = (r.min(), r.max());
    GridRect::new(GridPoint::new(lo.x.saturating_sub(by), lo.y.saturating_sub(by)), GridPoint::new(hi.x.saturating_add(by), hi.y.saturating_add(by)))
}
