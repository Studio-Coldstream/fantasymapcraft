//! P1b's timing budgets (plan P1b §5, its protocol and budgets table; the M1 brief's decisions 5, 6
//! and 9): a timing program, not a test (AGENTS rule 28). It prints §5's protocol header and
//! Markdown tables with a verdict per budget.
//!
//! **The stroke loop** ([`stream`]), the one workload behind every timing: a world session on
//! `tests/memory/workload.rs`'s comb coast (geom's locality comb, the generator behind #75's 14.4k case), the
//! development look and pack; land strokes of `land-rough` (radius 24 map units at 1.2 map units
//! per pixel), 200 to 600 map units long across a tooth's edge, 70 % `Add`, in §5's fixed window
//! on the first tooth (`workload::Place::Window`), so every coast size gets the same strokes. A sample
//! every 4 map units, 8 ms apart, so two per 16.7 ms frame. Per frame the host's calls on its frame
//! thread (decision 5), each timed:
//!
//! - **ingest**: `StrokeSession::push` (the Hand, the wet chain's extension, the tail fed);
//! - **bookkeeping**: `Session::work`'s own time, its jobs' excluded (they run on the calling
//!   thread here, each timed by [`Timed`], and subtracted);
//! - **draw**: `Session::open_tail` and the wet layer over it (`region::tail::Tip::fill`, the smooth
//!   tip over the result, as the feel rig draws it each frame). GPU submission is not counted.
//!
//! Apart, after each frame and outside its time: `Session::scheduler_charge`, the count of what
//! the scheduler holds that `work` makes afresh on every call (its eviction check), to show how
//! much of the bookkeeping it is; its count (the bytes held) is recorded beside the room the
//! scheduler reserved for each tail revision (`WorkReport::reserved`), since that room, not what is
//! held, is what decides whether the tail runs under the memory limits.
//!
//! The job `work` ran in a frame is the open stroke's tail: the **land worker per revision**
//! (`work` is given one job a frame; only frames whose one job was the tail's count). At pen-up,
//! **seal to acknowledged commit** (decision 6): from `StrokeSession::seal` to `commit_next`'s
//! `Committed`, the stored result computed inline and the group written and synced, with a recovery
//! folder on the real file system (`platform::AppPrivate`, under `target/p1b-budgets`) when the
//! build writes map files (while the format is a draft, with debug assertions: `--profile release-checked`; a release build
//! refuses a draft, §6.0, so it commits in memory and says so). Then the look job after the commit, apart,
//! and the ledger's walk (`Session::measure_memory`, which each commit also runs), timed apart.
//! 20 warm-up strokes, then 200 timed, 3 runs pooled, each on a fresh session (§5's samples);
//! percentiles nearest-rank.
//!
//! **Tables.** At the budgets' coast (60k): UI-thread work per frame (p95, its parts), the land
//! worker per revision on 1 worker and on `--workers` (8, and 16 as stress: the second test machine has 8 cores;
//! each worker a thread with its own session and stroke stream at once, as #75's harness ran
//! them), seal to commit (p50, max) and the look job. At each of `--coasts` (15k, 60k, 250k, §5's
//! fixed footprint): the p95 of UI-thread work, the worker and the commit, and 250k ÷ 15k. H10:
//! `reduced_cells`, `zeroed_cells`, `verify_zeroed_cells` of the first look's derivation, and per
//! later look and tail revision (p95 / max); beside the ratios, each tail revision's edge work
//! (`EdgeStats::work`, counters), and the worker's p50 early and late in a session (the window
//! fills). E3 at 60k: a stroke's body applied a hundred times as it grows (each prefix of its path
//! on the result of the one before, in the cells), against one application, as `region/it::cells::a_hundred_edits_of_one_stroke_equal_one_edit_outside_its_body`
//! does at 15k.
//!
//! ```text
//! cargo run --release -p fantasymapcraft-engine --example p1b_budgets
//! cargo run --profile release-checked -p fantasymapcraft-engine --example p1b_budgets -- --parts budgets
//! cargo run --release -p fantasymapcraft-engine --example p1b_budgets -- --warm 1 --timed 3 --runs 1 --coasts 15000 --coast 15000 --workers 2
//! ```
//!
//! **Land at scale (R5 CO1a, `--land generated`).** The same loop on `testkit::land`'s large World
//! fixture instead of the comb: land from WG2's generator (`worldgen`, fixed parameters and seeds),
//! tiles of about 8k vertices, each one generation and one polygon entry, the first tiles up to
//! `--coast`'s vertices (tile 0 is the same at every size). `--strokes window` is §5's workload on
//! it (`land::window`: `land-rough` by mouse at 1.2 map units per pixel, 200–600 map units across
//! the coast at a seeded vertex, 70 % `Add`); `--strokes torture` the 1,000-stroke torture subset
//! (`land::torture`: zooms 1/32× to 16×, cuts, fills, islands, lakes, bridges, dots, repeats,
//! contained strokes and the corpus's land gestures). Both on tile 0 (`--place window`, §5's fixed
//! footprint) or any tile (`anywhere`). Two parts for it, on either land:
//!
//! - `flat`: §5's *flat* check per counter on the streams of `--coasts` (the same strokes at each
//!   size): for each timed stroke, the look's derivation after its commit (`EdgeStats::work`:
//!   stored chunks read, segments checked, points emitted), the history it retained (the ledger's
//!   `history` after it, less before) and its tail revisions' edge work summed; the largest coast
//!   against the smallest, median within 1.10× and every stroke within 1.25× + c (64, or 4 KiB for
//!   bytes). The tail's sum depends on how often the scheduler ran it (room), so it is recorded,
//!   not judged.
//! - `h14`: `--h14-strokes` (1,000) strokes in one session on `--h14-coast` (250k): the stored
//!   outline's vertices, its coast length and vertices per map unit of coast, and the look's
//!   detailed vertices, at the start and after each of `--h14-at` (200, 1,000) strokes, with the
//!   session's times and H10 counters.
//!
//! ```text
//! cargo run --profile release-checked -p fantasymapcraft-engine --example p1b_budgets -- --land generated --parts budgets,cores,e3
//! cargo run --release -p fantasymapcraft-engine --example p1b_budgets -- --land generated --strokes torture --parts ratios,flat
//! cargo run --release -p fantasymapcraft-engine --example p1b_budgets -- --land generated --strokes torture --parts h14 --place anywhere
//! ```
//!
//! Apart (`--parts apply`): the boolean a land commit runs inline, `region::stack_apply` over the
//! whole ring, against the cell path's `stack_apply_in`, for E3's body at each of `--coasts`.
//!
//! **Shore tips (R5 CO2a a4).** `--brush ID` paints the strokes with another brush at version 1
//! (the `shores` pack's tips `land-beach`, `land-ragged`, `land-rocky`; `land-rough` when left
//! out), loading the `shores` pack beside the development pack: each tip's land worker p95 against
//! `land-rough`'s (CO2 plan §2.5's guard). `--parts tips` times the look job (the jobs the
//! scheduler runs from a look's request until it is at rest, on the calling thread) on the large
//! World at each of `--coasts`, untipped (smooth polygon entries) and tipped
//! (`testkit::land::Tipping`: every tile's edge Beach, Rocky, or the two in turn every 64 source
//! segments, at 1.2 map units a pixel), `--runs` fresh sessions each: the guard behind
//! `tools::land::MAX_TIPPED_VERTICES` (CO2 plan §2.4).
//!
//! ```text
//! cargo run --release -p fantasymapcraft-engine --example p1b_budgets -- --land generated --parts budgets --brush land-beach
//! cargo run --release -p fantasymapcraft-engine --example p1b_budgets -- --parts tips --coasts 8000,15000,30000,60000,250000 --runs 5
//! ```
//!
//! Options: `--parts budgets,cores,ratios,e3` (and `apply`, `flat`, `h14`, `tips`), `--land comb|generated`,
//! `--strokes window|torture` (generated land), `--h14-coast 250000`, `--h14-strokes 1000`,
//! `--h14-at 200,1000`, `--coast 60000`, `--coasts 15000,60000,250000`,
//! `--workers 8,16`, `--warm 20`, `--timed 200`, `--runs 3`, `--seed 0x0E14`, `--brush land-rough`, `--place window`
//! (or `anywhere`: strokes on any tooth, not §5's fixed footprint), `--budget-mib` and
//! `--derived-mib` (the session's memory budget and derived cap, the engine's defaults unless
//! given: the tail's and the looks' reservations grow with the coast's length, and past the
//! derived cap the tail pauses and is drawn plain, so a row says in how many frames it ran),
//! `--commit SHA`.

#[path = "../tests/memory/protocol.rs"]
mod protocol;
#[path = "../tests/memory/workload.rs"]
mod workload;

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use fantasymapcraft_base::io::Name;
use fantasymapcraft_base::{Clock, Explain, Limits, Mu, ObjectId, Parallel, Sample, Tool, WallClock};
use fantasymapcraft_brush::{BodyBudget, Evaluator};
use fantasymapcraft_brush_model::{BrushId, BrushRef, Device, Mode, Outline, Overrides};
use fantasymapcraft_doc::{Map, Payload};
use fantasymapcraft_engine::looks;
use fantasymapcraft_engine::memory::MemoryLimits;
use fantasymapcraft_engine::{
    Authority, Caller, Class, Drawing, DurableOptions, Session, Settled, StrokeSession, StrokeStart, StrokeTarget, TailTag, ToolError, WorkBudget, brush_recipe,
};
use fantasymapcraft_format::Stamp;
use fantasymapcraft_geom::{BooleanBudget, GridPoint, GridRect, MultiPolygon};
use fantasymapcraft_platform::authority::AppPrivate;
use fantasymapcraft_platform::{SystemClock, SystemWallClock};
use fantasymapcraft_region::tail::Tip;
use fantasymapcraft_region::{RegionBudget, region_cells, stack_apply, stack_apply_in};
use fantasymapcraft_testkit::conformance::corpus::Gesture;
use fantasymapcraft_testkit::land::{self, LARGE, Place, Tipping};

/// Bytes in a MiB.
const MIB: f64 = (1u64 << 20) as f64;
/// One frame at 60 Hz, in milliseconds.
const FRAME_MS: f64 = 1000.0 / 60.0;
/// The frame thread's `work`: one job, the open tail first by priority.
const FRAME_WORK: WorkBudget = WorkBudget { max_jobs: 1, backlog: 64 };
/// Between strokes: until nothing waits.
const IDLE_WORK: WorkBudget = WorkBudget { max_jobs: 8, backlog: 1024 };

#[derive(Clone)]
struct Args {
    parts: Vec<String>,
    coast: usize,
    coasts: Vec<usize>,
    workers: Vec<usize>,
    warm: usize,
    timed: usize,
    runs: usize,
    seed: u64,
    /// Strokes anywhere on the coast instead of in §5's window.
    anywhere: bool,
    /// The comb (P1b) or the generated large World (CO1a).
    land: Land,
    /// On generated land: §5's strokes or the torture subset.
    torture: bool,
    h14_coast: usize,
    h14_strokes: usize,
    h14_at: Vec<usize>,
    /// The strokes' brush, at version 1.
    brush: String,
    /// Generated land's maps by coast size, made once ([`prepare`]), and the corpus's land gestures.
    maps: std::collections::BTreeMap<usize, (Map, ObjectId, Arc<land::World>)>,
    corpus: Vec<Gesture>,
    /// The session's memory limits (the engine's defaults unless raised).
    limits: MemoryLimits,
    commit: Option<String>,
}

fn number(v: &str) -> Result<u64, String> {
    let v = v.replace('_', "");
    match v.strip_prefix("0x") {
        Some(hex) => u64::from_str_radix(hex, 16),
        None => v.parse(),
    }
    .map_err(|e| format!("{v}: {e}"))
}

fn args() -> Result<Args, String> {
    let mut a = Args {
        parts: ["budgets", "cores", "ratios", "e3"].map(str::to_owned).to_vec(),
        coast: 60_000,
        coasts: vec![15_000, 60_000, 250_000],
        workers: vec![8, 16],
        warm: 20,
        timed: 200,
        runs: 3,
        seed: 0x0E14,
        anywhere: false,
        land: Land::Comb,
        torture: false,
        h14_coast: 250_000,
        h14_strokes: 1000,
        h14_at: vec![200, 1000],
        brush: "land-rough".to_owned(),
        maps: std::collections::BTreeMap::new(),
        corpus: Vec::new(),
        limits: MemoryLimits::default(),
        commit: None,
    };
    let mut it = std::env::args().skip(1);
    while let Some(flag) = it.next() {
        let value = it.next().ok_or_else(|| format!("{flag} needs a value"))?;
        let size = |v: &str| number(v).map(|n| n as usize);
        let sizes = |v: &str| v.split(',').map(size).collect::<Result<Vec<_>, _>>();
        match flag.as_str() {
            "--parts" => a.parts = value.split(',').map(|p| p.trim().to_owned()).collect(),
            "--coast" => a.coast = size(&value)?,
            "--coasts" => a.coasts = sizes(&value)?,
            "--workers" => a.workers = sizes(&value)?,
            "--warm" => a.warm = size(&value)?,
            "--timed" => a.timed = size(&value)?,
            "--runs" => a.runs = size(&value)?,
            "--seed" => a.seed = number(&value)?,
            "--place" => {
                a.anywhere = match value.as_str() {
                    "window" => false,
                    "anywhere" => true,
                    other => return Err(format!("--place {other}: window or anywhere")),
                }
            }
            "--land" => {
                a.land = match value.as_str() {
                    "comb" => Land::Comb,
                    "generated" => Land::Generated,
                    other => return Err(format!("--land {other}: comb or generated")),
                }
            }
            "--strokes" => {
                a.torture = match value.as_str() {
                    "window" => false,
                    "torture" => true,
                    other => return Err(format!("--strokes {other}: window or torture")),
                }
            }
            "--h14-coast" => a.h14_coast = size(&value)?,
            "--h14-strokes" => a.h14_strokes = size(&value)?,
            "--h14-at" => a.h14_at = sizes(&value)?,
            "--budget-mib" => a.limits.budget = number(&value)? << 20,
            "--derived-mib" => a.limits.derived_cap = number(&value)? << 20,
            "--commit" => a.commit = Some(value),
            "--brush" => a.brush = value,
            other => return Err(format!("unknown option {other}")),
        }
    }
    Ok(a)
}

/// Which coast the strokes are painted on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Land {
    /// `tests/memory/workload.rs`'s comb (P1b §5).
    Comb,
    /// `testkit::land`'s large World fixture (R5 CO1a).
    Generated,
}

/// One stroke to paint: its mode, device, scale (map units per pixel), samples by frame, and its
/// kind (the torture subset's, or §5's).
struct Plan {
    mode: Mode,
    device: Device,
    scale: f64,
    frames: Vec<Vec<Sample>>,
}

impl Plan {
    fn of(g: &Gesture) -> Plan {
        let mut frames = Vec::with_capacity(g.frames.len());
        let mut at = 0usize;
        for &f in &g.frames {
            let end = (at + f as usize).min(g.samples.len());
            frames.push(g.samples[at..end].to_vec());
            at = end;
        }
        frames.retain(|f| !f.is_empty());
        Plan { mode: g.mode, device: fantasymapcraft_brush::hand::model_device(g.device), scale: g.draw_scale(), frames }
    }
}

/// Makes generated land's maps for `coasts` once, and reads the corpus's land gestures.
fn prepare(a: &mut Args, coasts: &[usize]) -> Result<(), String> {
    if a.land != Land::Generated {
        return Ok(());
    }
    let pack = fantasymapcraft_testkit::determinism::pack()?;
    a.corpus = land::corpus_gestures(&fantasymapcraft_testkit::conformance::recipes(&pack)?)?;
    for &coast in coasts {
        if a.maps.contains_key(&coast) {
            continue;
        }
        eprintln!("generating the large World at {coast} vertices");
        let limits = Limits::default();
        let world = Arc::new(LARGE.world(coast, &limits)?);
        let mut made = Err(String::new());
        let (map, id) = workload::map_of(|bk, limits| {
            made = world.painted(bk, limits, Mu(0.5));
            made.clone().unwrap_or_else(|_| fantasymapcraft_brush_model::Painted { base: None, entries: Vec::new(), outline: Outline::empty() })
        });
        made?;
        a.maps.insert(coast, (map, id, world));
    }
    Ok(())
}

/// The session of `coast` vertices and its land's id, with `count` strokes from `seed`.
fn workload_of(a: &Args, coast: usize, seed: u64, count: usize) -> Result<(Session, ObjectId, Vec<Plan>), String> {
    let place = if a.anywhere { Place::Anywhere } else { Place::Window };
    match a.land {
        Land::Comb => {
            let (s, id) = workload::world(coast);
            let mut rng = workload::Rng::new(seed);
            let plans = (0..count)
                .map(|_| {
                    let mode = if rng.unit() < 0.7 { Mode::Add } else { Mode::Remove };
                    let place = if a.anywhere { workload::Place::Anywhere { teeth: workload::teeth(coast) } } else { workload::Place::Window };
                    let path = workload::land_path(&mut rng, place);
                    Plan { mode, device: Device::Mouse, scale: workload::LAND_SCALE, frames: frames(&path) }
                })
                .collect();
            Ok((s, id, plans))
        }
        Land::Generated => {
            let (map, id, world) = a.maps.get(&coast).ok_or_else(|| format!("no generated land of {coast} vertices"))?;
            let strokes = if a.torture { land::torture(world, place, &a.corpus, count, seed) } else { land::window(world, place, count, seed) };
            if strokes.len() < count {
                return Err(format!("only {} of {count} strokes could be drawn", strokes.len()));
            }
            Ok((workload::session(map.clone()), *id, strokes.iter().map(|s| Plan::of(&s.gesture)).collect()))
        }
    }
}

/// The session's land: its stored outline.
fn outline_of(s: &Session, id: ObjectId) -> Result<Outline, String> {
    match s.map().ok_or("no map")?.object(id).map(|o| o.payload()) {
        Some(Payload::Painted { painted, .. }) => Ok(painted.outline.clone()),
        _ => Err("the coast is not painted".to_owned()),
    }
}

/// H14's counts of the land: stored vertices, coast length (map units), detailed vertices (of
/// its look, when it is a rough edge).
#[derive(Clone, Copy, Debug, Default)]
struct Vertices {
    stored: usize,
    length: f64,
    detailed: Option<usize>,
}

fn vertices_of(s: &Session, id: ObjectId) -> Result<Vertices, String> {
    let o = outline_of(s, id)?;
    let q = fantasymapcraft_base::units::QUANTA_PER_MU as f64;
    let length = o
        .rings()
        .flat_map(|r| r.edges())
        .map(|(a, b)| {
            let (dx, dy) = ((b.x - a.x) as f64, (b.y - a.y) as f64);
            (dx * dx + dy * dy).sqrt() / q
        })
        .sum();
    let detailed = match s.look_of(id).map(|l| &l.drawing) {
        Some(Drawing::Region { detailed, .. }) => Some(detailed.rings().map(|r| r.len()).sum()),
        _ => None,
    };
    Ok(Vertices { stored: o.vertex_count(), length, detailed })
}

/// One timed stroke's counters for §5's *flat* check: the look's edge work after the commit
/// (chunks, segments, emitted), the history it retained (bytes), its tail revisions' edge work.
#[derive(Clone, Copy, Debug, Default)]
struct Counters {
    /// None when the stroke's look is no rough edge derived after it: paused for room, refused or
    /// smooth.
    look: Option<[u64; 3]>,
    history: i64,
    tail: [u64; 3],
}

fn explain(e: &ToolError) -> String {
    Explain::message(e).english()
}

fn ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1000.0
}

/// Runs a session's jobs on the calling thread, one after another, and adds up their time.
struct Timed<'c> {
    clock: &'c dyn Clock,
    nanos: AtomicU64,
    jobs: AtomicU64,
}

impl Timed<'_> {
    /// The jobs' milliseconds and count since the last call.
    fn take(&self) -> (f64, u64) {
        (self.nanos.swap(0, Ordering::Relaxed) as f64 / 1e6, self.jobs.swap(0, Ordering::Relaxed))
    }
}

impl Parallel for Timed<'_> {
    fn for_each_index(&self, n: usize, job: &(dyn Fn(usize) + Sync)) {
        for i in 0..n {
            let t = self.clock.now();
            job(i);
            let took = u64::try_from(self.clock.now().saturating_sub(t).as_nanos()).unwrap_or(u64::MAX);
            self.nanos.fetch_add(took, Ordering::Relaxed);
            self.jobs.fetch_add(1, Ordering::Relaxed);
        }
    }
}

/// H10's counters of one derivation: `reduced_cells`, `zeroed_cells`, `verify_zeroed_cells`.
type H10 = [u64; 3];

fn h10(stats: &fantasymapcraft_region::EdgeStats) -> H10 {
    [stats.reduced_cells, stats.zeroed_cells, stats.verify_zeroed_cells]
}

/// What one or more stroke streams measured, in milliseconds.
#[derive(Default)]
struct Times {
    ingest: Vec<f64>,
    bookkeeping: Vec<f64>,
    draw: Vec<f64>,
    /// The three together, per frame.
    frame: Vec<f64>,
    /// `Session::scheduler_charge`, timed apart after each frame (not in `frame`): the count of
    /// what the scheduler holds that `work` makes afresh on every call, a part of `bookkeeping`.
    charge: Vec<f64>,
    /// The open tail's job, per revision, and the room reserved for it (MiB).
    worker: Vec<f64>,
    reserved: Vec<f64>,
    /// The stroke (its index in its session) of each `worker` sample.
    worker_stroke: Vec<usize>,
    /// What `scheduler_charge` counted after each frame (MiB): what the scheduler holds.
    held: Vec<f64>,
    /// Seal to acknowledged commit, per stroke, and the look job after it.
    commit: Vec<f64>,
    look: Vec<f64>,
    /// The ledger's walk (`Session::measure_memory`), timed apart after each look job: the
    /// measurement each commit runs inside its own time, at this session's steps and depth.
    walk: Vec<f64>,
    /// H10: the first look's derivation, each later look's, each tail revision's.
    first_look: Option<H10>,
    looks: Vec<H10>,
    /// After each timed commit, the look of the stroke's object: derived afresh or from its
    /// previous look (its edge's cell factors reused), refused (no edge), evicted, or not derived
    /// (no job ran); and the jobs admitted for a local derivation (#485, `WorkTrace::local_looks`
    /// less `not_local`), whatever their result.
    look_fresh: usize,
    look_incremental: usize,
    look_refused: usize,
    look_evicted: usize,
    look_no_job: usize,
    look_local: usize,
    /// The look job's time by that kind.
    look_by_kind: std::collections::BTreeMap<&'static str, Vec<f64>>,
    /// The later looks that were not a rough edge, by kind (smooth, refused with its reason, none).
    other_looks: std::collections::BTreeMap<String, usize>,
    tails: Vec<H10>,
    /// Each tail revision's edge work (`EdgeStats::work`: stored chunks read, segments checked,
    /// points emitted), and how many were derived afresh (no cache applied).
    tail_work: Vec<[u64; 3]>,
    fresh: usize,
    /// Why tail revisions whose cache applied went through the whole outline (`EdgeWork::whole`).
    whole: std::collections::BTreeMap<&'static str, usize>,
    /// Frames, and those whose one job was the open tail's (the others: paused for room, or
    /// nothing due); `WorkTrace::paused` summed over the sessions.
    frames: usize,
    tail_ran: usize,
    paused: u64,
    /// Whether the commits had a recovery folder.
    folder: bool,
    /// Timed strokes (and first looks) after which a job was left waiting for room ([`idle`]).
    held_back: usize,
    /// Per timed stroke, in order: §5's *flat* counters.
    counters: Vec<Counters>,
    /// H14: the land at the start (0) and after each of `--h14-at` strokes, of the first run.
    vertices: Vec<(usize, Vertices)>,
}

impl Times {
    fn merge(&mut self, o: Times) {
        self.ingest.extend(o.ingest);
        self.bookkeeping.extend(o.bookkeeping);
        self.draw.extend(o.draw);
        self.frame.extend(o.frame);
        self.charge.extend(o.charge);
        self.worker.extend(o.worker);
        self.reserved.extend(o.reserved);
        self.worker_stroke.extend(o.worker_stroke);
        self.held.extend(o.held);
        self.commit.extend(o.commit);
        self.look.extend(o.look);
        self.walk.extend(o.walk);
        self.first_look = self.first_look.or(o.first_look);
        self.looks.extend(o.looks);
        self.look_fresh += o.look_fresh;
        self.look_incremental += o.look_incremental;
        self.look_refused += o.look_refused;
        self.look_evicted += o.look_evicted;
        self.look_no_job += o.look_no_job;
        self.look_local += o.look_local;
        for (k, v) in o.look_by_kind {
            self.look_by_kind.entry(k).or_default().extend(v);
        }
        for (k, n) in o.other_looks {
            *self.other_looks.entry(k).or_default() += n;
        }
        self.tails.extend(o.tails);
        self.tail_work.extend(o.tail_work);
        self.fresh += o.fresh;
        for (k, n) in o.whole {
            *self.whole.entry(k).or_default() += n;
        }
        self.frames += o.frames;
        self.tail_ran += o.tail_ran;
        self.paused += o.paused;
        self.folder |= o.folder;
        self.counters.extend(o.counters);
        self.held_back += o.held_back;
        if self.vertices.is_empty() {
            self.vertices = o.vertices;
        }
    }
}

/// The nearest-rank percentile `p` (0 to 1] of `v`; 0 for none.
fn pct(v: &[f64], p: f64) -> f64 {
    let mut v = v.to_vec();
    v.sort_by(f64::total_cmp);
    v.get(((p * v.len() as f64).ceil() as usize).clamp(1, v.len().max(1)) - 1).copied().unwrap_or(0.0)
}

/// Samples every 4 map units, 8 ms apart, along `path` (map units), as `workload::samples` makes them,
/// grouped by the 16.7 ms frame each falls in.
fn frames(path: &[(f64, f64)]) -> Vec<Vec<Sample>> {
    let sample = |t_ms: f64, x: f64, y: f64| Sample { t_ms, x, y, scale: workload::LAND_SCALE, pressure: None, tilt: None, twist: None, tool: Tool::Mouse };
    let mut all = vec![sample(0.0, path[0].0, path[0].1)];
    for w in path.windows(2) {
        let ((x0, y0), (x1, y1)) = (w[0], w[1]);
        let n = ((x1 - x0).abs().max((y1 - y0).abs()) / 4.0).ceil().max(1.0) as usize;
        for k in 1..=n {
            let f = k as f64 / n as f64;
            all.push(sample(8.0 * all.len() as f64, x0 + (x1 - x0) * f, y0 + (y1 - y0) * f));
        }
    }
    let mut out: Vec<Vec<Sample>> = Vec::new();
    for s in all {
        let frame = (s.t_ms / FRAME_MS) as usize;
        if out.len() <= frame {
            out.resize_with(frame + 1, Vec::new);
        }
        out[frame].push(s);
    }
    out.retain(|f| !f.is_empty());
    out
}

/// Runs the scheduler until nothing waits; `true` when what waits is shown waiting for room
/// instead: three calls in a row that run nothing while the scheduler says each left its work
/// waiting because the reservation did not fit (`waits_for_room` grew, or a tail paused). Calls
/// that run nothing without that evidence are a stall, and fail as one after the bounded wait.
fn idle(s: &mut Session, jobs: &Timed<'_>) -> Result<bool, String> {
    let mut last = None;
    let mut unfit = 0;
    for _ in 0..500 {
        let (waits, paused) = (s.waits_for_room(), s.work_trace().paused);
        let r = s.work(jobs, IDLE_WORK).map_err(|e| explain(&e))?;
        if r.ran == [0, 0, 0] && r.backlog == 0 {
            return Ok(false);
        }
        let for_room = s.waits_for_room() > waits || s.work_trace().paused > paused;
        unfit = if r.ran == [0, 0, 0] && for_room { unfit + 1 } else { 0 };
        if unfit >= 3 {
            return Ok(true);
        }
        last = Some(r);
    }
    Err(format!("the scheduler did not come to rest: the last call's report {last:?}; its trace {:?}; waits for room {}", s.work_trace(), s.waits_for_room()))
}

/// Commits until `tx` is committed.
fn commit(s: &mut Session, tx: fantasymapcraft_base::TxId) -> Result<(), String> {
    loop {
        match s.commit_next() {
            Some(Settled::Committed(c)) if c.tx == tx => return Ok(()),
            Some(Settled::Committed(_)) => {}
            Some(other) => return Err(format!("the stroke did not commit: {other:?}")),
            None => return Err("the stroke was not committed".to_owned()),
        }
    }
}

/// The H10 counters of `id`'s look when it is a land object's rough edge; otherwise what it is.
fn look_h10(s: &Session, id: ObjectId) -> Result<H10, String> {
    match s.look_of(id).map(|l| &l.drawing) {
        Some(Drawing::Region { detailed, .. }) => Ok(h10(&detailed.stats)),
        Some(Drawing::Refused { reason }) => Err(format!("refused: {reason}")),
        Some(Drawing::Smooth { .. }) => Err("smooth".to_owned()),
        Some(_) => Err("another drawing".to_owned()),
        None => Err("no look".to_owned()),
    }
}

/// The stroke loop (see the [module](self) docs) on a comb coast of `coast` vertices: `a.runs`
/// fresh sessions of `a.warm` + `a.timed` strokes from `seed`, with a recovery folder in `folder`
/// when given.
fn stream(a: &Args, coast: usize, seed: u64, folder: Option<&AppPrivate>) -> Result<Times, String> {
    let clock = SystemClock::new();
    let jobs = Timed { clock: &clock, nanos: AtomicU64::new(0), jobs: AtomicU64::new(0) };
    let ui = Authority::without_files(Caller::Ui);
    let brush = BrushRef { id: BrushId::new(a.brush.as_str()).map_err(|e| format!("{e:?}"))?, version: 1 };
    let mut out = Times { folder: folder.is_some(), ..Times::default() };
    for run in 0..a.runs {
        let (s, id, plans) = workload_of(a, coast, seed ^ (run as u64) << 48, a.warm + a.timed)?;
        // Another brush than `land-rough`: the `shores` tips beside the development pack.
        let mut s = if a.brush == "land-rough" {
            s
        } else {
            s.with_packs([looks::development_pack().map_err(|e| explain(&e))?, looks::shores_pack().map_err(|e| explain(&e))?])
        };
        s.set_memory_limits(a.limits).map_err(|e| explain(&e))?;
        if let Some(app) = folder {
            let name = Name::new(&format!("p1b-budgets-{}-{coast}-{seed:x}-{run}", SystemWallClock.unix_ms())).map_err(|e| e.to_string())?;
            let dir = app.recovery(&name).map_err(|e| e.to_string())?;
            let stamp = Stamp::new("p1b-budgets", 0, 0).map_err(|e| format!("{e:?}"))?;
            s.attach(dir, DurableOptions::new(stamp, Arc::new(SystemWallClock))).map_err(|e| explain(&e))?;
        }
        s.request_looks([id]);
        out.held_back += usize::from(idle(&mut s, &jobs)?);
        out.first_look = out.first_look.or(look_h10(&s, id).ok());
        let recipe = brush_recipe(s.packs(), &[], &brush).map_err(|e| explain(&e))?.clone();
        let meta = s.map().ok_or("no map")?.meta().clone();
        let owner = ObjectId::from_raw(u64::MAX >> 1).ok_or("no id")?;
        if run == 0 && !a.h14_at.is_empty() {
            out.vertices.push((0, vertices_of(&s, id)?));
        }
        s.measure_memory();
        let mut history = s.memory().history;
        for (k, plan) in plans.iter().enumerate() {
            let timed = k >= a.warm;
            let mode = plan.mode;
            let evaluator = Evaluator::new(&recipe, plan.scale, &Overrides::default(), Mu(meta.min_feature_mu)).map_err(|e| format!("{e:?}"))?;
            let tip = Tip::new(owner, mode, &evaluator, &meta.limits, BodyBudget::of(&recipe.budget));
            let start = StrokeStart { target: StrokeTarget::Object(id), brush: brush.clone(), mode, device: plan.device, seed: None, roughness: None };
            let mut stroke = StrokeSession::begin(&mut s, start, &ui).map_err(|e| explain(&e))?;
            let mut tail_sum = [0u64; 3];
            for batch in plan.frames.iter() {
                let t0 = clock.now();
                let grew = stroke.push(&mut s, batch).map_err(|e| explain(&e))?;
                jobs.take();
                let t1 = clock.now();
                let report = s.work(&jobs, FRAME_WORK).map_err(|e| explain(&e))?;
                let t2 = clock.now();
                let (job_ms, ran) = jobs.take();
                let output = grew.open().ok_or("the stroke gave no output")?;
                let shown = s.open_tail(TailTag { tx: grew.tx, revision: output.revision });
                if let (Some((_, result)), Some(chain)) = (&shown, stroke.chain()) {
                    std::hint::black_box(tip.fill(result, chain.stable_vertices(), &output.tail).map_err(|e| format!("{e:?}"))?);
                }
                let t3 = clock.now();
                if !timed {
                    continue;
                }
                out.frames += 1;
                let (ingest, bookkeeping, draw) = (ms(t1 - t0), (ms(t2 - t1) - job_ms).max(0.0), ms(t3 - t2));
                out.ingest.push(ingest);
                out.bookkeeping.push(bookkeeping);
                out.draw.push(draw);
                out.frame.push(ingest + bookkeeping + draw);
                let t4 = clock.now();
                let held = std::hint::black_box(s.scheduler_charge());
                out.charge.push(ms(clock.now() - t4));
                out.held.push(held as f64 / MIB);
                if ran == 1 && report.ran[Class::Open as usize] == 1 {
                    out.tail_ran += 1;
                    out.worker.push(job_ms);
                    out.reserved.push(report.reserved as f64 / MIB);
                    out.worker_stroke.push(k);
                    if let Some((_, result)) = &shown {
                        let stats = &result.detailed.stats;
                        out.tails.push(h10(stats));
                        out.tail_work.push([stats.work.chunks, stats.work.segments, stats.work.emitted]);
                        for (sum, v) in tail_sum.iter_mut().zip([stats.work.chunks, stats.work.segments, stats.work.emitted]) {
                            *sum += v;
                        }
                        out.fresh += usize::from(stats.fresh);
                        if let Some(why) = stats.work.whole {
                            *out.whole.entry(why).or_default() += 1;
                        }
                    }
                }
            }
            let prev_detailed = s.look_of(id).and_then(|l| match &l.drawing {
                Drawing::Region { detailed, .. } => Some(Arc::as_ptr(detailed)),
                _ => None,
            });
            let trace_before = s.work_trace();
            let tx = stroke.tx();
            let t0 = clock.now();
            stroke.seal(&mut s).map_err(|e| explain(&e))?;
            commit(&mut s, tx)?;
            let t1 = clock.now();
            let held_back = idle(&mut s, &jobs)?;
            let t2 = clock.now();
            std::hint::black_box(s.measure_memory());
            let t3 = clock.now();
            let held = s.memory().history;
            if timed {
                let trace = s.work_trace();
                let ran_derived = trace.jobs[Class::Derived as usize] - trace_before.jobs[Class::Derived as usize];
                out.look_local += (trace.local_looks - trace_before.local_looks).saturating_sub(trace.not_local - trace_before.not_local) as usize;
                let (count, kind) = match s.look_of(id).map(|l| &l.drawing) {
                    None => (&mut out.look_evicted, "evicted"),
                    Some(_) if ran_derived == 0 => (&mut out.look_no_job, "not derived"),
                    Some(Drawing::Region { detailed, .. }) if Some(Arc::as_ptr(detailed)) == prev_detailed || !detailed.stats.fresh => {
                        (&mut out.look_incremental, "incremental")
                    }
                    Some(Drawing::Region { .. }) => (&mut out.look_fresh, "fresh"),
                    Some(_) => (&mut out.look_refused, "refused or plain"),
                };
                *count += 1;
                out.look_by_kind.entry(kind).or_default().push(ms(t2 - t1));
                out.held_back += usize::from(held_back);
                out.commit.push(ms(t1 - t0));
                out.look.push(ms(t2 - t1));
                out.walk.push(ms(t3 - t2));
                match look_h10(&s, id) {
                    Ok(h) => out.looks.push(h),
                    Err(kind) => *out.other_looks.entry(kind).or_default() += 1,
                }
                let look = match s.look_of(id).map(|l| &l.drawing) {
                    Some(Drawing::Region { detailed, .. }) if !held_back => {
                        Some([detailed.stats.work.chunks, detailed.stats.work.segments, detailed.stats.work.emitted])
                    }
                    _ => None,
                };
                out.counters.push(Counters { look, history: held as i64 - history as i64, tail: tail_sum });
            }
            history = held;
            if run == 0 && a.h14_at.contains(&(k + 1)) {
                out.vertices.push((k + 1, vertices_of(&s, id)?));
            }
        }
        out.paused += s.work_trace().paused;
    }
    Ok(out)
}

/// `workers` stroke streams at once, each on a thread of its own with its own session, pooled.
fn streams(a: &Args, coast: usize, workers: usize) -> Result<Times, String> {
    let parts: Vec<Result<Times, String>> = std::thread::scope(|scope| {
        let handles: Vec<_> = (0..workers).map(|t| scope.spawn(move || stream(a, coast, a.seed ^ (t as u64) << 32, None))).collect();
        handles.into_iter().map(|h| h.join().unwrap_or_else(|_| Err("a stream panicked".to_owned()))).collect()
    });
    let mut all = Times::default();
    for p in parts {
        all.merge(p?);
    }
    Ok(all)
}

fn verdict(pass: bool) -> &'static str {
    if pass { "pass" } else { "**miss: a finding**" }
}

/// The land worker rows of `many` streams at once (the core-count rows).
fn cores_rows(many: &[(usize, Times)]) -> String {
    let mut t = String::new();
    for (n, m) in many {
        t.push_str(&format!(
            "| Land worker per revision, {n} workers at once{} | ≤ 16.7 ms p95 | p95 {:.2} ms; p50 {:.2}, max {:.2} | {} revisions | {} |\n",
            if *n > std::thread::available_parallelism().map_or(1, |c| c.get()) { " (stress: more than the cores)" } else { "" },
            pct(&m.worker, 0.95),
            pct(&m.worker, 0.5),
            pct(&m.worker, 1.0),
            m.worker.len(),
            if m.worker.is_empty() { "**not measured: the tail never ran**" } else { verdict(pct(&m.worker, 0.95) <= FRAME_MS) },
        ));
    }
    t
}

/// The p50 of the tail's revisions in the strokes `from..to` of each session, in milliseconds.
fn worker_in(t: &Times, from: usize, to: usize) -> f64 {
    let v: Vec<f64> = t.worker.iter().zip(&t.worker_stroke).filter(|(_, k)| (from..to).contains(*k)).map(|(w, _)| *w).collect();
    pct(&v, 0.5)
}

/// §5's budgets at the budgets' coast: `one` is the single stream, `many` the streams at once.
fn budgets_table(a: &Args, one: &Times, many: &[(usize, Times)]) -> String {
    let f = &one.frame;
    let mut t = format!(
        "## Budgets at {} vertices (§5)\n\n| budget | target | measured | samples | verdict |\n|---|---|---|---|---|\n| UI-thread brush work per frame (decision 5) | ≤ 2 ms p95 | p95 {:.3} ms (ingest {:.3}, bookkeeping {:.3}, draw {:.3}; `scheduler_charge` alone, timed apart: {:.3}); p50 {:.3}, max {:.3} | {} frames | {} |\n| Land worker per revision, 1 worker | ≤ 16.7 ms p95 | p95 {:.2} ms; p50 {:.2}, max {:.2} (p50 in a session's first 50 timed strokes {:.2}, in its last 50 {:.2}; reserved for a revision p95 {:.0} MiB; the scheduler held p95 {:.0} MiB) | {} revisions (the tail ran in {} of {} frames; paused for room {} times) | {} |\n",
        a.coast,
        pct(f, 0.95),
        pct(&one.ingest, 0.95),
        pct(&one.bookkeeping, 0.95),
        pct(&one.draw, 0.95),
        pct(&one.charge, 0.95),
        pct(f, 0.5),
        pct(f, 1.0),
        f.len(),
        verdict(pct(f, 0.95) <= 2.0),
        pct(&one.worker, 0.95),
        pct(&one.worker, 0.5),
        pct(&one.worker, 1.0),
        worker_in(one, a.warm, a.warm + 50),
        worker_in(one, (a.warm + a.timed).saturating_sub(50), a.warm + a.timed),
        pct(&one.reserved, 0.95),
        pct(&one.held, 0.95),
        one.worker.len(),
        one.tail_ran,
        one.frames,
        one.paused,
        if one.worker.is_empty() { "**not measured: the tail never ran**" } else { verdict(pct(&one.worker, 0.95) <= FRAME_MS) },
    );
    t.push_str(&cores_rows(many));
    let c = &one.commit;
    t.push_str(&format!(
        "| Seal to acknowledged commit (decision 6), {} | p50 ≤ 100 ms, max ≤ 250 ms | p50 {:.1} ms, max {:.1} ms (p95 {:.1}) | {} strokes | {} |\n| The look job after the commit (apart, not on that path) | — | p50 {:.1} ms, p95 {:.1} ms, max {:.1} ms (looks after a commit: {} fresh, {} incremental, {} refused or plain, {} evicted, {} not derived; {} jobs derived locally; by kind: {}); after {} strokes a job was left waiting for room | {} | recorded |\n| Of the commit: the ledger's walk (`measure_memory`, timed apart after it) | — | p50 {:.2} ms, max {:.2} ms (in the first 50 timed strokes p50 {:.2}, in the last 50 {:.2}) | {} | recorded |\n",
        if one.folder { "recovery folder on the real file system" } else { "**in memory**: this build refuses a draft format, so no recovery folder (run with `--profile release-checked`)" },
        pct(c, 0.5),
        pct(c, 1.0),
        pct(c, 0.95),
        c.len(),
        if one.folder { verdict(pct(c, 0.5) <= 100.0 && pct(c, 1.0) <= 250.0) } else { "not a verdict" },
        pct(&one.look, 0.5),
        pct(&one.look, 0.95),
        pct(&one.look, 1.0),
        one.look_fresh,
        one.look_incremental,
        one.look_refused,
        one.look_evicted,
        one.look_no_job,
        one.look_local,
        one.look_by_kind.iter().map(|(k, v)| format!("{k} p50 {:.1} ms, p95 {:.1} ms", pct(v, 0.5), pct(v, 0.95))).collect::<Vec<_>>().join("; "),
        one.held_back,
        one.look.len(),
        pct(&one.walk, 0.5),
        pct(&one.walk, 1.0),
        pct(&one.walk[..one.walk.len().min(50)], 0.5),
        pct(&one.walk[one.walk.len().saturating_sub(50)..], 0.5),
        one.walk.len(),
    ));
    t
}

/// The p95 time ratios across coast sizes on §5's fixed footprint, and H10's counters.
fn ratios_table(sizes: &[(usize, Times)]) -> String {
    let mut t = String::from("## Scaling of time on the fixed footprint (§5: a ratio 250k ÷ 15k above 1.25 is a finding)\n\n| measure (p95) |");
    for (coast, _) in sizes {
        t.push_str(&format!(" {coast} |"));
    }
    t.push_str(" largest ÷ smallest | finding |\n|---|");
    t.push_str(&"---|".repeat(sizes.len() + 2));
    t.push('\n');
    let rows = [
        ("UI-thread work per frame (ms)", 0),
        ("of it, `work`'s bookkeeping (ms)", 1),
        ("`scheduler_charge` alone, timed apart (ms)", 2),
        ("land worker per revision (ms)", 3),
        ("seal to commit (ms)", 4),
        ("of it, the ledger's walk, timed apart (ms)", 7),
        ("reserved for a tail revision (MiB)", 5),
        ("the scheduler held, per frame (MiB)", 6),
    ];
    for (name, k) in rows {
        t.push_str(&format!("| {name} |"));
        let p: Vec<f64> =
            sizes.iter().map(|(_, x)| pct([&x.frame, &x.bookkeeping, &x.charge, &x.worker, &x.commit, &x.reserved, &x.held, &x.walk][k], 0.95)).collect();
        for v in &p {
            t.push_str(&format!(" {v:.3} |"));
        }
        let ratio = p.last().copied().unwrap_or(0.0) / p.first().copied().unwrap_or(0.0).max(f64::MIN_POSITIVE);
        t.push_str(&format!(" {ratio:.2} | {} |\n", if ratio > 1.25 { "**above 1.25: to explain**" } else { "" }));
    }
    // The tail's edge work, counters (no timing): what a revision's derivation read and made.
    for (name, i) in
        [("tail revision: stored chunks read (count)", 0), ("tail revision: segments checked (count)", 1), ("tail revision: points emitted (count)", 2)]
    {
        let p: Vec<f64> = sizes.iter().map(|(_, x)| pct(&x.tail_work.iter().map(|w| w[i] as f64).collect::<Vec<_>>(), 0.95)).collect();
        t.push_str(&format!("| {name} |"));
        for v in &p {
            t.push_str(&format!(" {v:.0} |"));
        }
        t.push_str(&format!(" {:.2} | counters |\n", p.last().copied().unwrap_or(0.0) / p.first().copied().unwrap_or(0.0).max(1.0)));
    }
    t.push_str("| tail revisions derived afresh (of all) |");
    for (_, x) in sizes {
        t.push_str(&format!(" {} of {} |", x.fresh, x.tail_work.len()));
    }
    t.push_str(" — | counters |\n| tail revisions through the whole outline (why) |");
    for (_, x) in sizes {
        t.push_str(&format!(" {} |", if x.whole.is_empty() { "none".to_owned() } else { format!("{:?}", x.whole) }));
    }
    t.push_str(" — | counters |\n");
    t.push_str("\n## H10 (recorded only): reduced, zeroed and verify-zeroed cells per derivation\n\n| coast | the first look | later looks p95 / max | tail revisions p95 / max | later looks not a rough edge |\n|---|---|---|---|---|\n");
    let col = |v: &[H10], i: usize, p: f64| pct(&v.iter().map(|h| h[i] as f64).collect::<Vec<_>>(), p);
    let both = |v: &[H10]| (0..3).map(|i| format!("{:.0} / {:.0}", col(v, i, 0.95), col(v, i, 1.0))).collect::<Vec<_>>().join(", ");
    for (coast, x) in sizes {
        let other = if x.other_looks.is_empty() { "none".to_owned() } else { format!("{:?}", x.other_looks) };
        t.push_str(&format!(
            "| {coast} | {:?} | {} | {} | {other} of {} |\n",
            x.first_look.unwrap_or_default(),
            both(&x.looks),
            both(&x.tails),
            x.commit.len()
        ));
    }
    t
}

/// §5's *flat* check per counter (see the [module](self) docs): each coast's timed strokes against
/// the smallest coast's, stroke by stroke.
fn flat_table(sizes: &[(usize, Times)]) -> String {
    let mut t = String::from(
        "## Work per stroke against coast size (§5 *flat*: median ≤ 1.10×, every stroke ≤ 1.25× + c)\n\n| counter (per timed stroke) | coast | median | its median ÷ the smallest coast's | strokes past 1.25× + c (worst ratio) | verdict |\n|---|---|---|---|---|---|\n",
    );
    let Some((small_coast, small)) = sizes.first() else { return t };
    // A counter of a stroke, or NaN where there is none (no rough edge derived after it).
    type Read = fn(&Counters) -> f64;
    let rows: [(&str, Read, f64, bool); 7] = [
        ("look: stored chunks read", |c| c.look.map_or(f64::NAN, |l| l[0] as f64), 64.0, true),
        ("look: segments checked", |c| c.look.map_or(f64::NAN, |l| l[1] as f64), 64.0, true),
        ("look: points emitted", |c| c.look.map_or(f64::NAN, |l| l[2] as f64), 64.0, true),
        ("history retained (bytes)", |c| c.history as f64, 4096.0, true),
        ("tail revisions: stored chunks read, summed", |c| c.tail[0] as f64, 64.0, false),
        ("tail revisions: segments checked, summed", |c| c.tail[1] as f64, 64.0, false),
        ("tail revisions: points emitted, summed", |c| c.tail[2] as f64, 64.0, false),
    ];
    for (name, read, c, judged) in rows {
        let all: Vec<f64> = small.counters.iter().map(read).collect();
        let m0 = pct(&all.iter().copied().filter(|v| !v.is_nan()).collect::<Vec<_>>(), 0.5);
        t.push_str(&format!("| {name} | {small_coast} | {m0:.0} | 1.00 | — | — |\n"));
        for (coast, x) in &sizes[1..] {
            let paired = x.counters.len() == all.len();
            // Strokes measured at both sizes.
            let (v, base): (Vec<f64>, Vec<f64>) = x.counters.iter().map(read).zip(all.iter().copied()).filter(|(l, s)| !l.is_nan() && !s.is_nan()).unzip();
            let left_out = all.len().max(x.counters.len()) - v.len();
            let (m, m0) = (pct(&v, 0.5), pct(&base, 0.5));
            let past: Vec<f64> = v.iter().zip(&base).filter(|(l, s)| **l > 1.25 * **s + c).map(|(l, s)| *l / s.max(1.0)).collect();
            let worst = past.iter().copied().fold(0.0, f64::max);
            // The subset's own result: the workload's verdict only when no stroke is left out.
            let within = m <= 1.10 * m0.max(0.0) + if m0 == 0.0 { c } else { 0.0 } && past.is_empty();
            let n = all.len().max(x.counters.len());
            t.push_str(&format!(
                "| {name} | {coast} | {m:.0} | {:.3} | {} of {}{}{} | {} |\n",
                m / m0.max(1.0),
                past.len(),
                v.len(),
                if past.is_empty() { String::new() } else { format!(" ({worst:.2}×)") },
                if left_out > 0 {
                    format!("; {left_out} strokes left out: no rough edge derived after them (paused for room, refused or smooth)")
                } else {
                    String::new()
                },
                if !paired {
                    "**not paired: the stroke counts differ**".to_owned()
                } else if v.is_empty() {
                    "**not measured: no stroke has it at both sizes**".to_owned()
                } else if left_out > 0 {
                    format!(
                        "**partial: {} of {n} strokes measured; that subset is {}; no verdict for the workload**",
                        v.len(),
                        if within { "within" } else { "past" }
                    )
                } else if judged {
                    verdict(within).to_owned()
                } else if within {
                    "recorded (within)".to_owned()
                } else {
                    "recorded (past; depends on room)".to_owned()
                },
            ));
        }
    }
    t
}

/// H14 (recorded only): the land's vertices at the start and after each of `--h14-at` strokes,
/// and the session's times.
fn h14_table(a: &Args, x: &Times) -> String {
    let mut t = format!(
        "## H14 at {} vertices: {} {} strokes ({}), one session\n\n| strokes | stored vertices | growth from the start | coast length (map units) | stored vertices per map unit of coast | detailed vertices (the look) |\n|---|---|---|---|---|---|\n",
        a.h14_coast,
        a.h14_strokes,
        if a.torture { "torture" } else { "§5" },
        if a.anywhere { "anywhere on the coast" } else { "on tile 0, the fixed footprint" },
    );
    let start = x.vertices.first().map(|(_, v)| *v).unwrap_or_default();
    for (k, v) in &x.vertices {
        t.push_str(&format!(
            "| {k} | {} | {:+} ({:+.2} %) | {:.0} | {:.4} | {} |\n",
            v.stored,
            v.stored as i64 - start.stored as i64,
            100.0 * (v.stored as f64 / start.stored.max(1) as f64 - 1.0),
            v.length,
            v.stored as f64 / v.length.max(f64::MIN_POSITIVE),
            v.detailed.map_or("—".to_owned(), |d| d.to_string()),
        ));
    }
    let hist: Vec<f64> = x.counters.iter().map(|c| c.history as f64).collect();
    t.push_str(&format!(
        "\n| over the session | p50 | p95 | max | samples |\n|---|---|---|---|---|\n| UI-thread work per frame (ms) | {:.3} | {:.3} | {:.3} | {} |\n| land worker per revision (ms) | {:.2} | {:.2} | {:.2} | {} |\n| seal to commit (ms; {}) | {:.1} | {:.1} | {:.1} | {} |\n| the look job after it (ms) | {:.1} | {:.1} | {:.1} | {} |\n| history retained per stroke (KiB) | {:.1} | {:.1} | {:.1} | {} |\n",
        pct(&x.frame, 0.5), pct(&x.frame, 0.95), pct(&x.frame, 1.0), x.frame.len(),
        pct(&x.worker, 0.5), pct(&x.worker, 0.95), pct(&x.worker, 1.0), x.worker.len(),
        if x.folder { "recovery folder" } else { "in memory" },
        pct(&x.commit, 0.5), pct(&x.commit, 0.95), pct(&x.commit, 1.0), x.commit.len(),
        pct(&x.look, 0.5), pct(&x.look, 0.95), pct(&x.look, 1.0), x.look.len(),
        pct(&hist, 0.5) / 1024.0, pct(&hist, 0.95) / 1024.0, pct(&hist, 1.0) / 1024.0, hist.len(),
    ));
    let col = |v: &[H10], i: usize, p: f64| pct(&v.iter().map(|h| h[i] as f64).collect::<Vec<_>>(), p);
    t.push_str(&format!(
        "\nH10: the first look {:?}; later looks p95 / max: reduced {:.0} / {:.0}, zeroed {:.0} / {:.0}, verify-zeroed {:.0} / {:.0}; looks not a rough edge: {:?}; tail revisions through the whole outline: {:?}; the tail ran in {} of {} frames (paused for room {} times); after {} strokes a job was left waiting for room.\n",
        x.first_look.unwrap_or_default(),
        col(&x.looks, 0, 0.95), col(&x.looks, 0, 1.0), col(&x.looks, 1, 0.95), col(&x.looks, 1, 1.0), col(&x.looks, 2, 0.95), col(&x.looks, 2, 1.0),
        x.other_looks, x.whole, x.tail_ran, x.frames, x.paused, x.held_back,
    ));
    t
}

/// A capsule body of radius `r` quanta along `path`: a disc at each point and a band between each
/// two (no taper, so a path's prefixes have nested bodies), as region's E3 test makes it.
fn capsules(path: &[(i64, i64)], r: i64, limits: &Limits) -> Result<MultiPolygon, String> {
    let mut loops: Vec<Vec<GridPoint>> = Vec::new();
    for &(x, y) in path {
        let disc = fantasymapcraft_geom::disc(GridPoint::new(x, y), Mu(r as f64 / workload::MU as f64), Mu(0.25), 256, limits).map_err(|e| format!("{e:?}"))?;
        loops.push(disc.points().to_vec());
    }
    for w in path.windows(2) {
        let ((x0, y0), (x1, y1)) = (w[0], w[1]);
        let (dx, dy) = (x1 - x0, y1 - y0);
        let length = ((dx * dx + dy * dy) as f64).sqrt().max(1.0);
        let (nx, ny) = ((-(dy * r) as f64 / length) as i64, ((dx * r) as f64 / length) as i64);
        let mut band = vec![(x0 + nx, y0 + ny), (x0 - nx, y0 - ny), (x1 - nx, y1 - ny), (x1 + nx, y1 + ny)];
        let turn: i128 = band.iter().zip(band.iter().cycle().skip(1)).map(|(p, q)| i128::from(q.0) * i128::from(p.1) - i128::from(p.0) * i128::from(q.1)).sum();
        if turn < 0 {
            band.reverse();
        }
        loops.push(band.into_iter().map(|(x, y)| GridPoint::new(x, y)).collect());
    }
    MultiPolygon::from_loops(&loops, limits, &BooleanBudget::default()).map_err(|e| format!("{e:?}"))
}

/// Every edge with its spans, as text, of those whose bounds do not meet `rect`.
fn outside(o: &Outline, rect: GridRect) -> Vec<String> {
    let mut out: Vec<String> = o
        .rings()
        .flat_map(|r| r.edge_spans().collect::<Vec<_>>())
        .filter(|(a, b, _)| !GridRect::new(*a, *b).intersects(&rect))
        .map(|e| format!("{e:?}"))
        .collect();
    out.sort();
    out
}

/// E3 at `coast` vertices (see the [module](self) docs): per mode, the vertices after one
/// application and after a hundred, and whether the outline outside the body is the same.
fn e3_table(a: &Args, coast: usize) -> Result<String, String> {
    let (s, id, _) = workload_of(a, coast, a.seed, 0)?;
    let map = s.map().ok_or("no map")?;
    let limits = map.meta().limits;
    let Some(Payload::Painted { painted, .. }) = map.object(id).map(|o| o.payload()) else { return Err("the coast is not painted".to_owned()) };
    let start = painted.outline.clone();
    let budget = RegionBudget::default();
    let owner = ObjectId::from_raw(1 << 40).ok_or("no id")?;
    let mu = workload::MU;
    let path = e3_path(a)?;
    let mut t = format!(
        "## E3 at {coast} vertices: a hundred edits of one stroke against one (≤ 5 % more vertices)\n\n| mode | vertices after one | after a hundred | growth | outside the body the same (edges) | edits through the whole outline | verdict |\n|---|---|---|---|---|---|---|\n"
    );
    for mode in [Mode::Add, Mode::Remove] {
        let whole = capsules(&path, 24 * mu, &limits)?;
        let once = stack_apply(&start, &whole, mode, owner, &limits, &budget).map_err(|e| format!("{e:?}"))?.outline;
        let mut cells = region_cells(&start, &limits).map_err(|e| format!("{e:?}"))?;
        let (mut many, mut through) = (start.clone(), 0);
        for k in 1..=100 {
            let (applied, work) =
                stack_apply_in(&mut cells, &capsules(&path[..=k], 24 * mu, &limits)?, mode, owner, &limits, &budget).map_err(|e| format!("{e:?}"))?;
            through += work.whole;
            many = applied.outline;
        }
        let b = whole.bounds().ok_or("an empty body")?;
        let bound = GridRect::new(GridPoint::new(b.min().x - 8, b.min().y - 8), GridPoint::new(b.max().x + 8, b.max().y + 8));
        let (x, y) = (outside(&many, bound), outside(&once, bound));
        let growth = many.vertex_count() as f64 / once.vertex_count().max(1) as f64 - 1.0;
        t.push_str(&format!(
            "| {mode:?} | {} | {} | {:+.2} % | {} ({}) | {through} | {} |\n",
            once.vertex_count(),
            many.vertex_count(),
            100.0 * growth,
            x == y,
            x.len(),
            verdict(growth <= 0.05 && x == y),
        ));
    }
    Ok(t)
}

/// E3's stroke path (quanta), 101 points: on the comb across the first tooth's edge; on generated
/// land along §5's first stroke on tile 0 (`land::window`, from `--seed`), resampled to 101 points.
fn e3_path(a: &Args) -> Result<Vec<(i64, i64)>, String> {
    let mu = workload::MU;
    match a.land {
        Land::Comb => Ok((0..=100).map(|k| (3800 * mu + k * 3 * mu, -100 * mu + k * 7 * mu)).collect()),
        Land::Generated => {
            let (_, _, world) = a.maps.values().next().ok_or("no generated land")?;
            let stroke = land::window(world, Place::Window, 1, a.seed).pop().ok_or("no stroke")?;
            let points: Vec<(f64, f64)> = stroke.gesture.samples.iter().map(|s| (s.x, s.y)).collect();
            let mut at = vec![0.0];
            for w in points.windows(2) {
                at.push(
                    at.last().copied().unwrap_or(0.0) + {
                        let (dx, dy) = (w[1].0 - w[0].0, w[1].1 - w[0].1);
                        (dx * dx + dy * dy).sqrt()
                    },
                );
            }
            let total = at.last().copied().unwrap_or(0.0);
            Ok((0..=100)
                .map(|k| {
                    let d = total * k as f64 / 100.0;
                    let i = at.partition_point(|&x| x <= d).clamp(1, points.len().max(2) - 1);
                    let ((x0, y0), (x1, y1), (l0, l1)) = (points[i - 1], points[i], (at[i - 1], at[i]));
                    let f = if l1 > l0 { ((d - l0) / (l1 - l0)).clamp(0.0, 1.0) } else { 0.0 };
                    (((x0 + (x1 - x0) * f) * mu as f64).round() as i64, ((y0 + (y1 - y0) * f) * mu as f64).round() as i64)
                })
                .collect())
        }
    }
}

/// The boolean a land commit runs inline (its stored result: `region::stack_apply`, the whole
/// ring), against the cell path the open tail uses (`stack_apply_in`), for E3's stroke body in §5's
/// window at each of `coasts`: p50 and max of `reps` calls, in milliseconds.
fn apply_table(a: &Args, coasts: &[usize], reps: usize) -> Result<String, String> {
    let clock = SystemClock::new();
    let mut t = String::from(
        "## The commit's inline boolean (a part of seal to commit): the whole ring against the cells\n\n| coast | `stack_apply`, whole ring, p50 / max (ms) | `stack_apply_in`, cells, p50 / max (ms) | calls |\n|---|---|---|---|\n",
    );
    for &coast in coasts {
        let (s, id, _) = workload_of(a, coast, a.seed, 0)?;
        let map = s.map().ok_or("no map")?;
        let limits = map.meta().limits;
        let Some(Payload::Painted { painted, .. }) = map.object(id).map(|o| o.payload()) else { return Err("the coast is not painted".to_owned()) };
        let mu = workload::MU;
        let path = e3_path(a)?;
        let body = capsules(&path, 24 * mu, &limits)?;
        let (budget, owner) = (RegionBudget::default(), ObjectId::from_raw(1 << 40).ok_or("no id")?);
        let cells = region_cells(&painted.outline, &limits).map_err(|e| format!("{e:?}"))?;
        let (mut whole, mut local) = (Vec::new(), Vec::new());
        for _ in 0..reps {
            let t0 = clock.now();
            std::hint::black_box(stack_apply(&painted.outline, &body, Mode::Add, owner, &limits, &budget).map_err(|e| format!("{e:?}"))?);
            whole.push(ms(clock.now() - t0));
            let mut c = cells.clone();
            let t0 = clock.now();
            std::hint::black_box(stack_apply_in(&mut c, &body, Mode::Add, owner, &limits, &budget).map_err(|e| format!("{e:?}"))?);
            local.push(ms(clock.now() - t0));
        }
        t.push_str(&format!("| {coast} | {:.1} / {:.1} | {:.1} / {:.1} | {reps} |\n", pct(&whole, 0.5), pct(&whole, 1.0), pct(&local, 0.5), pct(&local, 1.0)));
    }
    Ok(t)
}

fn main() -> Result<(), String> {
    let mut a = args()?;
    let wants = |a: &Args, p: &str| a.parts.iter().any(|x| x == p);
    let mut coasts: Vec<usize> = Vec::new();
    if wants(&a, "ratios") || wants(&a, "flat") || wants(&a, "apply") {
        coasts.extend(&a.coasts);
    }
    if wants(&a, "budgets") || wants(&a, "cores") || wants(&a, "e3") {
        coasts.push(a.coast);
    }
    if wants(&a, "h14") {
        coasts.push(a.h14_coast);
    }
    prepare(&mut a, &coasts)?;
    let a = a;
    let has = |p: &str| wants(&a, p);
    let folder = if fantasymapcraft_format::bundle::SAVES {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/p1b-budgets");
        Some(AppPrivate::at(root).map_err(|e| e.to_string())?)
    } else {
        None
    };
    println!(
        "# P1b: §5's timing budgets\n\n{}- frame: {FRAME_MS:.1} ms; per configuration {} warm-up strokes discarded, then {} timed, {} runs pooled (each a fresh session); percentiles nearest-rank\n- workload: {}, {} {}, from seed {:#x} (SplitMix64; each worker's stream and run its own)\n- workers: 1, and {:?} at once (the core-count rows: {} cores here, §5's 12 and 24 measured as 8 and 16 on the second test machine)\n- commits: {}\n- memory limits: budget {} MiB, derived cap {} MiB{}\n- parts: {:?}; budgets' coast {}; coasts {:?}\n",
        protocol::machine(a.commit.clone()),
        a.warm,
        a.timed,
        a.runs,
        match a.land {
            Land::Comb => "comb coasts (geom's locality comb, fixed)".to_owned(),
            Land::Generated => format!(
                "the large World (`testkit::land::LARGE`: WG2's generator, recipe `worldgen.land` v{}, tiles of {:?} map units at detail {}, share {}, roughness {}, {} landmasses, seed {:#x}; {})",
                land::LAND_RECIPE.version,
                (LARGE.tile.width.0, LARGE.tile.height.0),
                LARGE.tile.detail,
                LARGE.tile.land_share,
                LARGE.tile.roughness,
                LARGE.tile.landmasses,
                LARGE.seed.0,
                a.maps.iter().map(|(c, (_, _, w))| format!("{c}: {} tiles, {} vertices", w.tiles.len(), w.vertices())).collect::<Vec<_>>().join("; ")
            ),
        },
        match (a.land, a.torture) {
            (Land::Comb, _) | (Land::Generated, false) =>
                format!("{} strokes 200–600 map units across the coast by mouse at 1.2 map units per pixel, 70 % `Add`", a.brush),
            (Land::Generated, true) =>
                format!("the torture subset (`testkit::land::torture`: zooms 1/32× to 16×, every kind, the corpus's land gestures), in {}", a.brush),
        },
        if a.anywhere {
            "anywhere on the coast"
        } else if a.land == Land::Comb {
            "in §5's window on the first tooth (fixed footprint)"
        } else {
            "on tile 0 (fixed footprint)"
        },
        a.seed,
        a.workers,
        std::thread::available_parallelism().map_or(0, |n| n.get()),
        if folder.is_some() {
            "with a recovery folder on the real file system (`target/p1b-budgets`)"
        } else {
            "in memory (a release build refuses a draft format)"
        },
        a.limits.budget >> 20,
        a.limits.derived_cap >> 20,
        if a.limits == MemoryLimits::default() {
            " (the engine's defaults)"
        } else {
            " (**raised** from the engine's defaults, so the tail and the looks are admitted: see the findings)"
        },
        a.parts,
        a.coast,
        a.coasts,
    );
    let mut sizes: Vec<(usize, Times)> = Vec::new();
    if has("budgets") || has("ratios") || has("flat") {
        let mut wanted: Vec<usize> = if has("ratios") || has("flat") { a.coasts.clone() } else { Vec::new() };
        if has("budgets") && !wanted.contains(&a.coast) {
            wanted.push(a.coast);
        }
        for coast in wanted {
            eprintln!("one stream on {coast}");
            sizes.push((coast, stream(&a, coast, a.seed, folder.as_ref())?));
        }
    }
    let mut many = Vec::new();
    if has("cores") {
        for &n in &a.workers {
            eprintln!("{n} streams at once on {}", a.coast);
            many.push((n, streams(&a, a.coast, n)?));
        }
    }
    if has("budgets") {
        let one = sizes.iter().find(|(c, _)| *c == a.coast).map(|(_, t)| t).ok_or("no stream at the budgets' coast")?;
        println!("{}", budgets_table(&a, one, &many));
    } else if !many.is_empty() {
        println!(
            "## The core-count rows at {} vertices (§5)\n\n| budget | target | measured | samples | verdict |\n|---|---|---|---|---|\n{}",
            a.coast,
            cores_rows(&many)
        );
    }
    if has("ratios") || has("flat") {
        sizes.retain(|(c, _)| a.coasts.contains(c));
        sizes.sort_by_key(|(c, _)| *c);
    }
    if has("ratios") {
        println!("{}", ratios_table(&sizes));
    }
    if has("flat") {
        println!("{}", flat_table(&sizes));
    }
    if has("h14") {
        eprintln!("H14: {} strokes on {}", a.h14_strokes, a.h14_coast);
        let one = Args { warm: 0, timed: a.h14_strokes, runs: 1, ..a.clone() };
        let x = stream(&one, a.h14_coast, a.seed, folder.as_ref())?;
        println!("{}", h14_table(&a, &x));
    }
    if has("apply") {
        eprintln!("the commit's boolean on {:?}", a.coasts);
        println!("{}", apply_table(&a, &a.coasts, a.timed.min(20))?);
    }
    if has("e3") {
        eprintln!("E3 on {}", a.coast);
        println!("{}", e3_table(&a, a.coast)?);
    }
    if has("tips") {
        println!("{}", tips_table(&a)?);
    }
    Ok(())
}

/// The look job on the large World untipped and tipped (see the [module](self) docs, "Shore
/// tips"): per coast and variant, the jobs' time from the look's request to rest, over `a.runs`
/// fresh sessions, and what was drawn.
fn tips_table(a: &Args) -> Result<String, String> {
    let tip = |id: &str| -> Result<BrushRef, String> { Ok(BrushRef { id: BrushId::new(id).map_err(|e| format!("{e:?}"))?, version: 1 }) };
    let (beach, rocky) = (tip("land-beach")?, tip("land-rocky")?);
    let variants: [(&str, Option<Tipping>); 4] = [
        ("untipped (smooth)", None),
        ("Beach", Some(Tipping::whole(beach.clone()))),
        ("Rocky", Some(Tipping::whole(rocky.clone()))),
        ("Beach and Rocky every 64 segments", Some(Tipping { first: beach, second: rocky, run_segments: 64, draw_scale: land::LAND_SCALE })),
    ];
    let packs = || -> Result<_, String> { Ok([looks::development_pack().map_err(|e| explain(&e))?, looks::shores_pack().map_err(|e| explain(&e))?]) };
    let clock = SystemClock::new();
    let jobs = Timed { clock: &clock, nanos: AtomicU64::new(0), jobs: AtomicU64::new(0) };
    let mut t = String::from(
        "## The look job on tipped land (R5 CO2a a4; CO2 plan §2.4's guard)\n\n| coast | vertices | variant | look ms p50 | max | jobs | drawn | detailed vertices |\n|---|---|---|---|---|---|---|---|\n",
    );
    for &coast in &a.coasts {
        eprintln!("tips: generating the large World at {coast} vertices");
        let limits = Limits::default();
        let world = LARGE.world(coast, &limits)?;
        for (name, tipping) in &variants {
            let mut made = Err(String::new());
            let (map, id) = workload::map_of(|bk, limits| {
                made = world.painted_tipped(bk, limits, Mu(0.5), tipping.as_ref());
                made.clone().unwrap_or_else(|_| fantasymapcraft_brush_model::Painted { base: None, entries: Vec::new(), outline: Outline::empty() })
            });
            made?;
            let mut times = Vec::new();
            let mut count = 0;
            let mut drawn = String::new();
            let mut detailed_vertices = 0usize;
            for _ in 0..a.runs.max(1) {
                let mut s = workload::session(map.clone()).with_packs(packs()?);
                s.set_memory_limits(a.limits).map_err(|e| explain(&e))?;
                jobs.take();
                s.request_looks([id]);
                let held_back = idle(&mut s, &jobs)?;
                let (ms, n) = jobs.take();
                times.push(ms);
                count = n;
                drawn = match s.look_of(id).map(|l| &l.drawing) {
                    Some(Drawing::Region { detailed, .. }) => {
                        detailed_vertices = detailed.rings().map(|r| r.len()).sum();
                        let refused = s.look_of(id).map_or(0, |l| l.brushes_refused.len());
                        format!("rough edge{}", if refused > 0 { format!(", {refused} brushes refused") } else { String::new() })
                    }
                    Some(Drawing::Smooth { .. }) => "smooth".to_owned(),
                    Some(Drawing::Refused { reason }) => format!("refused: {reason}"),
                    Some(_) => "other".to_owned(),
                    None if held_back => "held back for room".to_owned(),
                    None => "no look".to_owned(),
                };
            }
            t.push_str(&format!(
                "| {coast} | {} | {name} | {:.1} | {:.1} | {count} | {drawn} | {detailed_vertices} |\n",
                world.vertices(),
                pct(&times, 0.5),
                pct(&times, 1.0)
            ));
        }
    }
    Ok(t)
}
