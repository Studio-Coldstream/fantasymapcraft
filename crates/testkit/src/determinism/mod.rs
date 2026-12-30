//! The determinism replay (P1-D1, architecture §4.3, criterion 9 of P1): the conformance corpus
//! painted through the engine, the samples split into batches three ways (at the recorded frames,
//! every few samples, at seeded random points) and the scheduler run on one worker and on many,
//! each run's document and derived outputs hashed and compared. Any difference fails, naming the
//! case, the run and the first output that differs. `cargo xtask determinism` runs it
//! (`src/bin/fmc-determinism.rs`) and writes [`file`]'s JSON for one target; comparing targets
//! (D45) is [`file::compare`].
//!
//! **What a case is.** The corpus's scenes are read through [`conformance::corpus`]'s public API
//! only. Every case runs at each of [`conformance::ZOOMS`].
//! - A recording: every stroke on a mark group of its own (Solid-rough, Dry); its strokes laid in
//!   order on one land object, measured [`LAND_RUN`] at a time (at the first zoom only), each run
//!   of them a case that first **preloads** the strokes before it (pushed whole, committed and
//!   settled, no tails), so every stroke meets the coast it met in the recording; and a **burst**
//!   of its first strokes.
//! - A scripted scene: its strokes before and its gesture on one object, with each brush of its target.
//! - A **deep stack** of this module's own: 12 strokes on one object, adds and erasers, land and marks.
//! - **Deep edits**: delete, restyle and reshape early, middle and late entries of a land stack,
//!   each command admitted through the engine and waited to rest.
//! - **Settle**: a land stack beyond keep_latest, painted.settle, undo and redo, each at rest.
//! - The **reference map** ([`commands`], R5 DT): the session of commands that makes a finished
//!   World map from nothing, run in its own way; and the **reference town** (#870), a City map's.
//! - A **burst** of the scripted gestures: strokes on new objects of both targets, each sealed
//!   and left to commit in the background while the next is drawn, nothing waited for until the
//!   end; so an open land tail runs beside sealed strokes and looks, and a scheduler call has
//!   several jobs. A burst case fails unless some call on many workers dispatched more than one
//!   job and more than one worker ran one.
//!
//! The engine's Hand runs with the recipe's own parameters: the rig's knobs a recording carries do
//! not reach `StrokeSession`, and determinism does not need them.
//!
//! **What a run does.** A fresh session (World map, the development look with its water line and
//! the development pack); per stroke: pen-down (`StrokeSession::begin`), each batch pushed and
//! followed by one scheduler call (`Session::work`) and `commit_ready`, as a frame does, then the
//! seal. A settled stroke is then committed and the scheduler run until it rests; a burst stroke
//! is not waited for. Many workers are [`Threads`]: jobs striped over the threads, so a call with
//! several jobs runs them on several threads, which it counts.
//!
//! **Through the lanes** ([`Config::lanes`], #328 PR 3a; `cargo xtask determinism` sets it): each
//! split runs again, on one worker and many, with every scheduler call made as the editor makes it:
//! the tail lane's batch taken (`Session::take_work`), then the bulk lane's, both run at once on
//! threads of their own, and each held out for 0 to [`MAX_HOLD`] frames (drawn from a stream
//! seeded by the case and split) before it is finished, tail first: input, seals, commits and
//! commands come while it is out, as they do in the editor. Their document and looks must equal the reference
//! run's; their tails shown and counters are compared between their own two worker counts (a frame
//! takes the tail lane first, so the room is given in another order than one `Session::work`
//! call's), and are not among the case's outputs, which stay those of `Session::work`.
//!
//! **With wet tails** ([`Config::wet_tails`], #328 PR 3b1; `cargo xtask determinism` sets it): each
//! split runs once more through the lanes, on one worker and many, with `Session::set_wet_tails`
//! on, as the editor's GPU route runs it: sealed land strokes get final revisions on the tail lane,
//! which must change nothing committed. Their document and looks must equal the reference run's;
//! their tails shown and counters are compared between their own two worker counts only (finals
//! take tail batches), and are not among the case's outputs.
//!
//! **What is hashed.** At each rest: the map's semantic hash, and for each stroke since the last
//! rest its object's stack (knots and entries), stored land outline and look (land edge rings and
//! validation cache, which carries the stored-fallback and kept-ring flags, water line, or marks
//! ink; not a derivation's stats or revision counter, which tell its history, fresh or reused,
//! not what it draws). At the end: every object's look
//! and the display list `render.preview` and the exports draw. These must be equal in every run of a case. Per split, the tails shown
//! after each batch and the scheduler's counters must be equal between one worker and many (their
//! batches are the same; across splits they differ by design). A hash is BLAKE3 of the value's
//! `Debug` text in which every float is replaced by its `f64::to_bits` (`Debug` prints the
//! shortest text that reads back to the same value, so this is the value's bits); a NaN fails the
//! run, since `Debug` drops its payload. Stable across targets for one commit, which is what D45
//! compares, not across versions.
//!
//! **Limits.** A run that passes its case's deadline fails by name at its next frame; a job that
//! never returns is reported by [`run_all`]'s watchdog, which gives up on the replay. At most
//! [`MAX_WORKERS`] workers. On give-up, cancellation stops workers from taking further cases
//! (one claimed at that very moment may still start); running jobs cannot be interrupted and
//! remain detached until they return or the process exits.

mod commands;
pub(crate) use commands::made;
pub mod file;

use std::collections::BTreeMap;
use std::fmt::{self, Write as _};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

use fantasymapcraft_base::blake3::Hasher;
use fantasymapcraft_base::canon::canon_sin_cos;
use fantasymapcraft_base::{Explain, Limits, MapId, ObjectId, Parallel, Sample, Seed, Tool, TxId};
use fantasymapcraft_brush_model::recipe::Kind;
use fantasymapcraft_brush_model::{BrushRef, Mode, Recipe};
use fantasymapcraft_derive::{Brushes, Budget, CancelToken, Lod, NoProgress, Partition, View, ViewId, Work, build_painted_list};
use fantasymapcraft_doc::{Bookkeeping, CoreKind, Map, MapKind, MapMeta, PaintedKind, Payload};
use fantasymapcraft_engine::looks::{development, development_pack};
use fantasymapcraft_engine::{
    Authority, Call, Caller, Drawing, Lane, ObjectLook, Registry, Session, Settled, StrokeSession, StrokeStart, StrokeTarget, TailTag, WorkBudget, WorkDone,
};
use fantasymapcraft_geom::{BooleanBudget, GridPoint, GridRect};
use fantasymapcraft_pack::Pack;
use fantasymapcraft_stroke::Device;

use crate::conformance::corpus::{Gesture, Scene, Source, Target};
use crate::kill::Rng;

/// The BLAKE3 key-derivation context of every output hash.
const CONTEXT: &str = "fantasymapcraft 2026-11-23 determinism output v2";

/// The map's half-width in map units: the corpus lies within (0, 0)–(1600, 1300) at zoom 1.
const EXTENT_MU: i64 = 8192;

/// One scheduler call per pushed batch, as a frame makes it (the engine's tests' frame budget).
const FRAME: WorkBudget = WorkBudget { max_jobs: 3, backlog: 64 };

/// The scheduler's calls while the session comes to rest.
const SETTLE: WorkBudget = WorkBudget { max_jobs: 8, backlog: 1024 };

/// The most scheduler calls strokes may take to commit, and the session to rest, before the run
/// fails as stuck.
const MAX_CALLS: usize = 5_000;

/// The most frames a lanes run holds a batch out before it finishes it (each batch's hold drawn
/// from the run's seeded stream, 0 to this).
const MAX_HOLD: u64 = 3;

/// A recording's strokes measured on one land object, at most this many per case: the open
/// stroke's worker tail is computed over the whole coast after every batch, so these cases are
/// the replay's cost, and shorter ones run more of it at once. Each case preloads the strokes
/// before its own. They run at the first zoom only (the scripted land and the deep stack run at
/// every zoom).
pub const LAND_RUN: usize = 4;

/// A recording's strokes in its burst case.
pub const BURST_STROKES: usize = 9;

/// The largest batch a seeded random split pushes.
pub const MAX_RANDOM_BATCH: u64 = 32;

/// The most workers a run may use.
pub const MAX_WORKERS: usize = 16;

/// How long [`run_all`] waits past a case's deadline for a run stuck in a job before it gives up.
pub const STUCK_GRACE: Duration = Duration::from_secs(60);

/// Which object a stroke paints.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum On {
    /// A new object of the target.
    New(Target),
    /// The object the step before painted (known once it committed: not after a burst stroke).
    Previous,
}

/// How a stroke is painted and waited for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pace {
    /// Before the measured strokes: pushed whole, with no scheduler call per frame, then committed
    /// and settled; the preloaded strokes are hashed once, after the last of them.
    Preload,
    /// Committed, and the scheduler run until it rests, before the next stroke; hashed then.
    Settled,
    /// Sealed and left to commit in the background while the next stroke is drawn; hashed at the
    /// next rest.
    Burst,
}

/// One stroke of a case.
#[derive(Clone, Debug, PartialEq)]
pub struct Step {
    /// Its number in the scene or recording (outputs are named by it).
    pub number: usize,
    pub gesture: Gesture,
    pub brush: BrushRef,
    pub on: On,
    pub pace: Pace,
}

/// An engine command after the strokes, with depths resolved in the current stack.
#[derive(Clone, Debug)]
pub enum Action {
    Delete(usize),
    Restyle(usize),
    Reshape(usize),
    Settle(usize),
    Undo,
    Redo,
}

/// One case: strokes painted at one zoom, followed by optional commands; or a session of commands.
#[derive(Clone, Debug)]
pub struct Case {
    pub name: String,
    pub zoom: u32,
    pub steps: Vec<Step>,
    pub actions: Vec<Action>,
    /// Instead of strokes: a session of commands (`crate::reference`), run as [`commands`] does.
    pub session: Vec<serde_json::Value>,
}

impl Case {
    /// Whether it has burst strokes, and so must show jobs run at once.
    pub fn is_burst(&self) -> bool {
        self.steps.iter().any(|s| s.pace == Pace::Burst)
    }
}

/// How a stroke's samples are split into the batches pushed between scheduler calls.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Split {
    /// The frames the gesture was recorded (or scripted) with.
    Recorded,
    /// Every `n` samples.
    Every(usize),
    /// At seeded random points: batches of 0 to [`MAX_RANDOM_BATCH`] samples (an empty one is a
    /// frame without input), the seed mixed with the case's name and the stroke's index.
    Random(u64),
}

impl Split {
    pub fn name(self) -> String {
        match self {
            Split::Recorded => "recorded frames".to_owned(),
            Split::Every(n) => format!("every {n} samples"),
            Split::Random(seed) => format!("random points (seed {seed})"),
        }
    }

    /// The batch sizes for `gesture`, stroke `step` of case `case`; they add up to its samples.
    pub fn batches(self, gesture: &Gesture, case: &str, step: usize) -> Vec<usize> {
        let n = gesture.samples.len();
        match self {
            Split::Recorded => gesture.frames.iter().map(|&f| f as usize).collect(),
            Split::Every(k) => {
                let k = k.max(1);
                (0..n).step_by(k).map(|i| k.min(n - i)).collect()
            }
            Split::Random(seed) => {
                let mut rng = Rng(seed ^ name_seed(case) ^ (step as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15));
                let mut out = Vec::new();
                let mut left = n;
                while left > 0 {
                    let b = (rng.below(MAX_RANDOM_BATCH + 1) as usize).min(left);
                    out.push(b);
                    left -= b;
                }
                out
            }
        }
    }
}

/// FNV-1a of `name`: a seed that follows the case, not its place in the list.
fn name_seed(name: &str) -> u64 {
    name.bytes().fold(0xcbf2_9ce4_8422_2325, |h, b| (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3))
}

/// What a replay runs.
#[derive(Clone, Debug)]
pub struct Config {
    /// The first is the reference run's split.
    pub splits: Vec<Split>,
    /// The many workers' count, 2 to [`MAX_WORKERS`] (one worker runs too).
    pub workers: usize,
    /// How long one case may take; a run past it fails, named.
    pub deadline: Duration,
    /// Watchdog grace after the deadline; running jobs cannot be forcibly interrupted.
    pub stuck_grace: Duration,
    /// The test hook: in the cases whose name contains this text, the runs on many workers move
    /// one sample of the last stroke by half a map unit, a nondeterminism the replay must catch.
    pub inject: Option<String>,
    /// Every split also run through the lanes, on one worker and many (see the [module](self)
    /// docs).
    pub lanes: bool,
    /// Every split also run with wet tails on (through the lanes with `lanes`), on one worker
    /// and many (see the [module](self) docs).
    pub wet_tails: bool,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            splits: vec![Split::Recorded, Split::Every(5), Split::Random(1)],
            workers: 4,
            deadline: Duration::from_secs(600),
            stuck_grace: STUCK_GRACE,
            inject: None,
            lanes: false,
            wet_tails: false,
        }
    }
}

/// One output's name and hash.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Output {
    pub name: String,
    pub hash: String,
}

/// Where a run first differed from the run it is compared with.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Difference {
    /// The run that differed ("every 5 samples, 4 workers").
    pub run: String,
    /// The run it was compared with.
    pub against: String,
    /// The first output that differs (or is missing on one side).
    pub output: String,
}

/// One case's result: the input's hash, the reference outputs, and what went wrong.
#[derive(Clone, Debug, PartialEq)]
pub struct CaseResult {
    pub name: String,
    /// The hash of the case's samples after zoom: two targets that read the corpus differently
    /// (its scripted gestures use the platform's `sin` and `cos`) differ here first.
    pub input: String,
    /// The reference run's outputs, then each split's tails and counters (its one-worker run).
    pub outputs: Vec<Output>,
    /// Runs made.
    pub runs: usize,
    pub difference: Option<Difference>,
    /// A run that could not finish: which, and why.
    pub error: Option<String>,
    /// The most jobs one scheduler call dispatched, and the most worker threads that ran them in
    /// one call, over the runs on many workers.
    pub jobs_per_call: usize,
    pub threads: usize,
    /// How long its runs took (they run at once); not compared.
    pub seconds: f64,
    /// The fewest final revisions a run with wet tails published (`LaneCounts::finals_published`;
    /// `None` without such runs): evidence the wet runs ran finals at all. Not compared.
    pub finals_published: Option<u64>,
}

impl CaseResult {
    fn failed(case: &Case, error: String) -> CaseResult {
        CaseResult {
            name: case.name.clone(),
            input: input_hash(case),
            outputs: Vec::new(),
            runs: 0,
            difference: None,
            error: Some(error),
            jobs_per_call: 0,
            threads: 0,
            seconds: 0.0,
            finals_published: None,
        }
    }

    pub fn passes(&self) -> bool {
        self.difference.is_none() && self.error.is_none()
    }
}

fn brush_of(r: &Recipe) -> BrushRef {
    BrushRef { id: r.id.clone(), version: r.version }
}

fn target_of(r: &Recipe) -> Target {
    if r.kind == Kind::Region { Target::Land } else { Target::Marks }
}

/// `gestures` on one object, numbered from `first`, all at `pace`.
fn on_one_object<'a>(gestures: impl IntoIterator<Item = &'a Gesture>, first: usize, target: Target, brush: &BrushRef, pace: Pace) -> Vec<Step> {
    gestures
        .into_iter()
        .enumerate()
        .map(|(i, g)| Step { number: first + i, gesture: g.clone(), brush: brush.clone(), on: if i == 0 { On::New(target) } else { On::Previous }, pace })
        .collect()
}

/// The cases of a run of strokes on one land object measured `run` at a time: each case preloads
/// the strokes before its own (see the [module](self) docs). `label` names the whole.
pub fn land_runs(label: &str, gestures: &[Gesture], brush: &BrushRef, run: usize) -> Vec<(String, Vec<Step>)> {
    let run = run.max(1);
    let mut out = Vec::new();
    for start in (0..gestures.len()).step_by(run) {
        let end = (start + run).min(gestures.len());
        let mut steps = on_one_object(&gestures[..end], 1, Target::Land, brush, Pace::Preload);
        for s in &mut steps[start..] {
            s.pace = Pace::Settled;
        }
        let over = if start == 0 { String::new() } else { format!(" over strokes 1–{start}") };
        out.push((format!("{label}: strokes {}–{end} on one land object{over}", start + 1), steps));
    }
    out
}

/// `gestures` as a burst on new objects, the brush going round `brushes` (each with the targets
/// its gesture may paint).
fn burst(gestures: &[(Gesture, Vec<Target>)], brushes: &[Recipe]) -> Vec<Step> {
    let mut out = Vec::new();
    let mut turn = 0;
    for (g, targets) in gestures.iter().filter(|(g, _)| g.mode == Mode::Add) {
        let Some(r) = (0..brushes.len()).map(|i| &brushes[(turn + i) % brushes.len()]).find(|r| targets.contains(&target_of(r))) else { continue };
        turn += 1;
        out.push(Step { number: out.len() + 1, gesture: g.clone(), brush: brush_of(r), on: On::New(target_of(r)), pace: Pace::Burst });
    }
    out
}

/// A mouse gesture through `path` (map units, `t` from 0 to 1) at scale 1: samples 8 ms apart,
/// frames of two. Positions from `base::canon`, so it is the same on every target.
fn canon_gesture(mode: Mode, n: usize, path: impl Fn(f64) -> [f64; 2]) -> Gesture {
    let samples: Vec<Sample> = (0..n)
        .map(|i| {
            let [x, y] = path(i as f64 / (n - 1) as f64);
            Sample { t_ms: 1000.0 + 8.0 * i as f64, x, y, scale: 1.0, pressure: None, tilt: None, twist: None, tool: Tool::Mouse }
        })
        .collect();
    let frames = samples.chunks(2).map(|c| c.len() as u32).collect();
    Gesture { device: Device::Mouse, samples, frames, mode }
}

/// Twelve strokes on one place: eight wavy adds stacked 12 mu apart, and after every second a
/// diagonal eraser across them; deeper than [`LAND_RUN`].
pub fn deep_stack() -> Vec<Gesture> {
    (0..12)
        .map(|i| {
            let f = i as f64;
            if i % 3 == 2 {
                canon_gesture(Mode::Remove, 40, move |t| [520.0 + 20.0 * f + 160.0 * t, 560.0 + 140.0 * t])
            } else {
                canon_gesture(Mode::Add, 60, move |t| [500.0 + 300.0 * t, 600.0 + 12.0 * f + 10.0 * canon_sin_cos(2.0 * t + f / 8.0).0])
            }
        })
        .collect()
}

/// The determinism cases of `scenes` with `recipes` (the development pack's brushes) at each of
/// `zooms` (see the [module](self) docs).
pub fn cases(scenes: &[Scene], recipes: &[Recipe], zooms: &[u32]) -> Vec<Case> {
    let of = |t: Target| recipes.iter().filter(move |r| target_of(r) == t);
    // (label, steps, at the first zoom only)
    let mut groups: Vec<(String, Vec<Step>, bool)> = Vec::new();
    let mut files: Vec<String> = Vec::new();
    let mut scripted_burst = Vec::new();
    for scene in scenes {
        match &scene.source {
            Source::Recorded { file, .. } => {
                if files.contains(file) {
                    continue;
                }
                files.push(file.clone());
                let mine: Vec<&Scene> = scenes.iter().filter(|s| matches!(&s.source, Source::Recorded { file: f, .. } if f == file)).collect();
                let marks: Vec<&Gesture> = mine.iter().filter(|s| s.targets.contains(&Target::Marks)).map(|s| &s.gesture).collect();
                for r in of(Target::Marks) {
                    let steps = marks
                        .iter()
                        .enumerate()
                        .map(|(i, g)| Step { number: i + 1, gesture: (*g).clone(), brush: brush_of(r), on: On::New(Target::Marks), pace: Pace::Settled })
                        .collect();
                    groups.push((format!("{file}: each stroke on its own mark group · {}", r.id.as_str()), steps, false));
                }
                if let Some(last) = mine.iter().filter(|s| s.targets.contains(&Target::Land)).max_by_key(|s| s.before.len()) {
                    let all: Vec<Gesture> = last.before.iter().chain(std::iter::once(&last.gesture)).cloned().collect();
                    for r in of(Target::Land) {
                        for (label, steps) in land_runs(file, &all, &brush_of(r), LAND_RUN) {
                            groups.push((format!("{label} · {}", r.id.as_str()), steps, true));
                        }
                    }
                }
                let first: Vec<(Gesture, Vec<Target>)> = marks.iter().take(BURST_STROKES).map(|g| ((*g).clone(), vec![Target::Marks, Target::Land])).collect();
                groups.push((format!("{file}: a burst of its first {BURST_STROKES} strokes, sealed together"), burst(&first, recipes), false));
            }
            Source::Scripted => {
                for &target in &scene.targets {
                    let what = if target == Target::Land { "land" } else { "marks" };
                    for r in of(target) {
                        let steps = on_one_object(scene.before.iter().chain(std::iter::once(&scene.gesture)), 1, target, &brush_of(r), Pace::Settled);
                        groups.push((format!("{} ({what}) · {}", scene.name, r.id.as_str()), steps, false));
                    }
                }
                scripted_burst.push((scene.gesture.clone(), scene.targets.clone()));
            }
            // The conformance harness's new-coverage cases build stacks this replay does not.
            Source::Case { .. } => {}
        }
    }
    if !scripted_burst.is_empty() {
        groups.push(("scripted: a burst of the gestures, sealed together".into(), burst(&scripted_burst, recipes), false));
        let deep = deep_stack();
        for t in [Target::Land, Target::Marks] {
            let what = if t == Target::Land { "land" } else { "marks" };
            for r in of(t) {
                groups.push((
                    format!("scripted: a deep stack of 12 with erasers ({what}) · {}", r.id.as_str()),
                    on_one_object(&deep, 1, t, &brush_of(r), Pace::Settled),
                    false,
                ));
            }
        }
    }
    let mut out = Vec::new();
    for (label, steps, first_only) in groups {
        for &zoom in zooms.iter().take(if first_only { 1 } else { zooms.len() }) {
            let z = f64::from(zoom);
            let steps = steps.iter().map(|s| Step { gesture: s.gesture.at_zoom(z), ..s.clone() }).collect();
            out.push(Case { name: format!("{label} · {zoom}×"), zoom, steps, actions: Vec::new(), session: Vec::new() });
        }
    }
    if !scripted_burst.is_empty() {
        for &zoom in zooms {
            for recipe in of(Target::Land) {
                let steps = on_one_object(&deep_stack(), 1, Target::Land, &brush_of(recipe), Pace::Settled)
                    .into_iter()
                    .map(|s| Step { gesture: s.gesture.at_zoom(f64::from(zoom)), ..s })
                    .collect::<Vec<_>>();
                out.push(Case {
                    name: format!("scripted: deep-edit commands · {} · {zoom}×", recipe.id.as_str()),
                    zoom,
                    steps: steps.clone(),
                    actions: [1, 5, 8].into_iter().flat_map(|k| [Action::Restyle(k), Action::Reshape(k), Action::Delete(k + 1)]).collect(),
                    session: Vec::new(),
                });
                out.push(Case {
                    name: format!("scripted: settle undo redo · {} · {zoom}×", recipe.id.as_str()),
                    zoom,
                    steps,
                    actions: vec![Action::Settle(3), Action::Undo, Action::Redo],
                    session: Vec::new(),
                });
            }
        }
    }
    out
}

/// The session that makes the reference World map.
pub fn reference_map() -> Result<Case, String> {
    Ok(Case { name: "commands: the reference map".into(), zoom: 1, steps: Vec::new(), actions: Vec::new(), session: crate::reference::steps()? })
}

/// The session that makes the reference town (#870, HP-09 §5 test 6): its outputs begin with every
/// object's id and footprint ([`commands`]).
pub fn reference_town() -> Result<Case, String> {
    Ok(Case { name: "commands: the reference town".into(), zoom: 1, steps: Vec::new(), actions: Vec::new(), session: crate::reference::town_steps()? })
}

/// The session that makes the reference dungeon (R7's exit check).
pub fn reference_dungeon() -> Result<Case, String> {
    Ok(Case { name: "commands: the reference dungeon".into(), zoom: 1, steps: Vec::new(), actions: Vec::new(), session: crate::reference::dungeon_steps()? })
}

/// Runs jobs on up to `workers` threads at once, job `i` on thread `i % workers` (a host's worker
/// pool, striped so that a call with several jobs runs them on several threads), and counts the
/// most jobs a call dispatched and the most threads that ran one in a call.
#[derive(Debug, Default)]
pub struct Threads {
    workers: usize,
    max_jobs: AtomicUsize,
    max_threads: AtomicUsize,
}

impl Threads {
    pub fn new(workers: usize) -> Threads {
        Threads { workers: workers.max(1), ..Threads::default() }
    }

    /// The most jobs one call dispatched, and the most threads that ran one in a call.
    pub fn most(&self) -> (usize, usize) {
        (self.max_jobs.load(Ordering::Relaxed), self.max_threads.load(Ordering::Relaxed))
    }
}

impl Parallel for Threads {
    fn for_each_index(&self, n: usize, job: &(dyn Fn(usize) + Sync)) {
        self.max_jobs.fetch_max(n, Ordering::Relaxed);
        let ran = AtomicUsize::new(0);
        let w = self.workers.min(n);
        std::thread::scope(|s| {
            for t in 0..w {
                let ran = &ran;
                s.spawn(move || {
                    let mut any = false;
                    for i in (t..n).step_by(w) {
                        job(i);
                        any = true;
                    }
                    if any {
                        ran.fetch_add(1, Ordering::Relaxed);
                    }
                });
            }
        });
        self.max_threads.fetch_max(ran.load(Ordering::Relaxed), Ordering::Relaxed);
    }
}

/// `fmt::Write` into a BLAKE3 hasher, so a value's `Debug` text is hashed without being kept,
/// each float as its `f64::to_bits` (see the [module](self) docs). Floats are found by token: a
/// run of letters, digits and `_ . + -` that reads as an `f64` and has a `.`, an exponent, or is
/// `inf` or `NaN`; `Debug` may write one in several pieces, so a token is held until it ends.
pub(crate) struct Digest {
    hasher: Hasher,
    token: String,
    nan: bool,
}

impl Digest {
    pub(crate) fn new() -> Digest {
        Digest { hasher: Hasher::new_derive_key(CONTEXT.as_bytes()), token: String::new(), nan: false }
    }

    pub(crate) fn add(&mut self, value: &dyn fmt::Debug) {
        // Writing into the hasher cannot fail; a `Debug` impl that fails would only cut the text.
        let _ = write!(self, "{value:?}\u{1e}");
        self.flush();
    }

    fn flush(&mut self) {
        if self.token.is_empty() {
            return;
        }
        let t = &self.token;
        let float = t.contains(['.', 'e', 'E']) || matches!(t.as_str(), "inf" | "-inf" | "NaN");
        match t.parse::<f64>() {
            Ok(v) if float => {
                self.nan |= v.is_nan();
                self.hasher.update(b"\x1f");
                self.hasher.update(&v.to_bits().to_le_bytes());
            }
            _ => {
                self.hasher.update(t.as_bytes());
            }
        }
        self.token.clear();
    }

    /// The hash, or why there is none: a NaN, whose payload `Debug` drops.
    pub(crate) fn finish(mut self) -> Result<String, String> {
        self.flush();
        if self.nan {
            return Err("it holds a NaN, which cannot be compared bit for bit".into());
        }
        Ok(self.hasher.finalize()[..16].iter().fold(String::with_capacity(32), |mut s, b| {
            let _ = write!(s, "{b:02x}");
            s
        }))
    }
}

impl fmt::Write for Digest {
    fn write_str(&mut self, s: &str) -> fmt::Result {
        let mut buf = [0; 4];
        for c in s.chars() {
            if c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '+' | '-') {
                self.token.push(c);
            } else {
                self.flush();
                self.hasher.update(c.encode_utf8(&mut buf).as_bytes());
            }
        }
        Ok(())
    }
}

pub(crate) fn hash_of(value: &dyn fmt::Debug) -> Result<String, String> {
    let mut d = Digest::new();
    d.add(value);
    d.finish()
}

/// The hash of the strokes, zoom and ordered commands (including their depths and keep count); of a
/// session of commands, with the label fonts this build has, since they decide what names draw.
pub fn input_hash(case: &Case) -> String {
    if !case.session.is_empty() {
        let fonts: Vec<_> = fantasymapcraft_platform::LABEL_FONTS.iter().map(|f| (f.family, f.style, Hasher::new().update(f.bytes).finalize())).collect();
        return hash_of(&(&case.session, fonts)).unwrap_or_else(|e| format!("unhashable input: {e}"));
    }
    let hash = if case.actions.is_empty() { hash_of(&(&case.steps, case.zoom)) } else { hash_of(&(&case.steps, case.zoom, &case.actions)) };
    hash.unwrap_or_else(|e| format!("unhashable input: {e}"))
}

/// What one run gave: the outputs every run of the case must share, those only runs with the
/// same split must share, and how many jobs ran at once.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Run {
    label: String,
    outputs: Vec<Output>,
    schedule: Vec<Output>,
    most: (usize, usize),
    /// Final revisions it published (wet tails on).
    finals: u64,
}

fn say(e: &dyn Explain) -> String {
    e.message().english()
}

/// A World map over ±[`EXTENT_MU`], in the development look with the development pack.
fn session(pack: &Pack) -> Result<Session, String> {
    let q = 1024;
    let meta = MapMeta {
        id: MapId::from_bytes([3; 16]),
        kind: MapKind::World,
        title: "Determinism".into(),
        extent: GridRect::new(GridPoint::new(-EXTENT_MU * q, -EXTENT_MU * q), GridPoint::new(EXTENT_MU * q, EXTENT_MU * q)),
        seed: Seed(42),
        grid: None,
        min_feature_mu: 0.5,
        limits: Limits::default(),
    };
    let map = Map::new(meta, &mut Bookkeeping::default()).map_err(|e| say(&e))?;
    let look = development(MapKind::World).map_err(|e| say(&e))?;
    Ok(Session::with_map(map, Some(look)).map_err(|e| format!("{e:?}"))?.with_packs([pack.clone()]))
}

/// One run's session and what it is waiting for.
struct Replay<'a> {
    s: Session,
    p: &'a Threads,
    /// Its scheduler calls made through the lanes.
    lanes: bool,
    /// Through the lanes: the batches run and held out, each with the frames left before its
    /// finish, tail lane's first.
    held: Vec<(u64, WorkDone)>,
    /// The hold of each batch, drawn per run from its case and split (equal for one worker and
    /// many).
    holds: Rng,
    deadline: Instant,
    /// Sealed strokes not yet committed: their step.
    waiting: BTreeMap<TxId, usize>,
    /// Each step's object, once known.
    objects: Vec<Option<ObjectId>>,
    outputs: Vec<Output>,
}

impl Replay<'_> {
    fn in_time(&self) -> Result<(), String> {
        if Instant::now() > self.deadline { Err("past the case's deadline".into()) } else { Ok(()) }
    }

    fn put(&mut self, name: String, value: &dyn fmt::Debug) -> Result<(), String> {
        let hash = hash_of(value).map_err(|e| format!("{name}: {e}"))?;
        self.outputs.push(Output { name, hash });
        Ok(())
    }

    /// Records what `commit_ready` or `settle` committed; anything else fails the run.
    fn absorb(&mut self, settled: Vec<Settled>) -> Result<(), String> {
        for x in settled {
            match x {
                Settled::Committed(c) => {
                    if let Some(k) = self.waiting.remove(&c.tx)
                        && let Some(id) = c.outcome.value["ids"]["object"].as_u64().and_then(ObjectId::from_raw)
                        && let Some(slot) = self.objects.get_mut(k)
                    {
                        *slot = Some(id);
                    }
                }
                other => return Err(format!("a stroke did not commit: {other:?}")),
            }
        }
        Ok(())
    }

    /// One scheduler call under `budget`: [`Session::work`], or through the lanes: the batches
    /// whose hold is over finished (tail lane's first), then the tail lane's batch taken, then the
    /// bulk lane's (a lane with one held out takes none), both run at once on threads of their own
    /// and held out for 0 to [`MAX_HOLD`] frames, so input, seals, commits and commands come while
    /// they are out (a held batch's results are its inputs' at its take, as a slow one's are).
    /// Whether the scheduler is at rest after it.
    fn schedule(&mut self, budget: WorkBudget) -> Result<bool, String> {
        if !self.lanes {
            let r = self.s.work(self.p, budget).map_err(|e| say(&e))?;
            return Ok(r.backlog == 0 && r.ran == [0, 0, 0] && !r.overload.is_simplified());
        }
        let mut still = Vec::new();
        for (left, done) in std::mem::take(&mut self.held) {
            if left == 0 {
                self.s.finish_work(done).map_err(|e| say(&e))?;
            } else {
                still.push((left - 1, done));
            }
        }
        self.held = still;
        let tail = self.s.take_work(Lane::Tail, budget).map_err(|e| say(&e))?;
        let bulk = self.s.take_work(Lane::Bulk, budget).map_err(|e| say(&e))?;
        let idle = tail.is_none() && bulk.is_none() && self.held.is_empty();
        self.run_batches([tail, bulk])?;
        Ok(idle && self.s.work_backlog() == 0 && !self.s.overload().is_simplified())
    }

    /// Runs the two lanes' batches at once, each finished now or held out (see
    /// [`Replay::schedule`]).
    fn run_batches(&mut self, batches: [Option<fantasymapcraft_engine::WorkBatch>; 2]) -> Result<(), String> {
        let p = self.p;
        let done = std::thread::scope(|scope| {
            let handles = batches.map(|b| b.map(|b| scope.spawn(move || b.run(p))));
            handles.map(|h| h.map(|h| h.join()))
        });
        for done in done.into_iter().flatten() {
            let done = done.map_err(|_| "a lane's worker panicked".to_owned())?;
            match self.holds.below(MAX_HOLD + 1) {
                0 => {
                    self.s.finish_work(done).map_err(|e| say(&e))?;
                }
                hold => self.held.push((hold - 1, done)),
            }
        }
        // Tail lane's first, as a frame finishes them.
        self.held.sort_by_key(|(_, d)| d.token().lane());
        Ok(())
    }

    /// One frame's scheduler call and commits.
    fn frame(&mut self) -> Result<(), String> {
        self.in_time()?;
        self.schedule(FRAME)?;
        let settled = self.s.commit_ready();
        self.absorb(settled)?;
        // The look asked for at a land stroke's commit (#592), as the editor's frame takes it: none
        // with wet tails off.
        if self.lanes
            && let Some(warm) = self.s.take_warm_look()
        {
            self.run_batches([None, Some(warm)])?;
        }
        Ok(())
    }

    /// Frames until every sealed stroke committed, then the scheduler until it rests.
    fn rest(&mut self) -> Result<(), String> {
        for _ in 0..MAX_CALLS {
            if self.s.pending().count() == 0 {
                break;
            }
            self.frame()?;
        }
        if self.s.pending().count() > 0 {
            return Err(format!("strokes did not commit in {MAX_CALLS} scheduler calls"));
        }
        for _ in 0..MAX_CALLS {
            self.in_time()?;
            if self.schedule(SETTLE)? {
                return Ok(());
            }
        }
        Err(format!("the scheduler did not come to rest in {MAX_CALLS} calls"))
    }

    /// The outputs of step `k` (stroke `n`) at a rest: its object's stack, land outline and look.
    fn report(&mut self, k: usize, n: usize) -> Result<(), String> {
        let id = self.objects.get(k).copied().flatten().ok_or_else(|| format!("stroke {n}: no object after it committed"))?;
        let map = self.s.map().ok_or("no map")?;
        let o = map.object(id).ok_or_else(|| format!("stroke {n}: its object is gone"))?;
        let mut parts: Vec<(&str, String)> = Vec::new();
        if let Payload::Painted { painted, kind } = o.payload() {
            parts.push(("stack", hash_of(&painted.entries)?));
            if *kind == PaintedKind::Region {
                parts.push(("land outline", hash_of(&painted.outline)?));
            }
        }
        match self.s.look_of(id) {
            Some(look) => parts.extend(look_hashes(look)?),
            None => parts.push(("look", hash_of(&self.s.look_state(id))?)),
        }
        for (name, hash) in parts {
            self.outputs.push(Output { name: format!("stroke {n}: {name}"), hash });
        }
        Ok(())
    }
}

/// A look's hashes, of what it draws: a land edge's rings and validation cache (which carries the
/// stored-fallback and kept-ring flags; not its stats, which say how this derivation went, fresh or
/// reused), a water line's style and line (not the revision counter it was derived at), its coast
/// treatment's areas and inks (not the lines' spines, which a look drops) and why it is left out
/// (only for a look with either), why its water line is (only for a look whose is), marks ink.
fn look_hashes(look: &ObjectLook) -> Result<Vec<(&'static str, String)>, String> {
    Ok(match &look.drawing {
        Drawing::Region { detailed, water, lod_bits } => {
            let mut parts = vec![
                ("land edge", hash_of(&(&detailed.rings().collect::<Vec<_>>(), &detailed.cache, lod_bits, look.simplified))?),
                ("water line", hash_of(&water.as_ref().map(|w| (&w.style, &w.line)))?),
            ];
            let coast = water.as_ref().and_then(|w| w.coast.as_ref());
            if coast.is_some() || look.coast_left_out.is_some() {
                let areas = coast.map(|c| (&c.treatment, c.lod, c.treated.areas().collect::<Vec<_>>()));
                parts.push(("coast treatment", hash_of(&(areas, &look.coast_left_out))?));
            }
            if look.water_left_out.is_some() {
                parts.push(("water line left out", hash_of(&look.water_left_out)?));
            }
            parts
        }
        Drawing::Ink { paths, plain } => vec![("marks ink", hash_of(&(paths, plain, look.simplified))?)],
        other => vec![("look", hash_of(&(other, look.simplified))?)],
    })
}

/// How a run makes its scheduler calls: through the lanes or `Session::work`, with wet tails on
/// or off.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Way {
    lanes: bool,
    wet: bool,
}

/// One run of `case`: its batches split by `split`, the scheduler on `p` (through the lanes with
/// `way.lanes`, wet tails on with `way.wet`); with `inject`, the test hook's nudge.
fn run(case: &Case, pack: &Pack, (split, way): (Split, Way), p: &Threads, label: String, inject: bool, deadline: Instant) -> Result<Run, String> {
    let holds = Rng(name_seed(&format!("{} {}", case.name, split.name())));
    let Way { lanes, wet } = way;
    let mut s = session(pack)?;
    s.set_wet_tails(wet);
    let mut r = Replay { s, p, lanes, held: Vec::new(), holds, deadline, waiting: BTreeMap::new(), objects: vec![None; case.steps.len()], outputs: Vec::new() };
    let authority = Authority::without_files(Caller::Ui);
    let mut tails = Digest::new();
    let mut unreported: Vec<usize> = Vec::new();
    let last = case.steps.len().saturating_sub(1);
    for (k, step) in case.steps.iter().enumerate() {
        let n = step.number;
        let at = |e: String| format!("stroke {n}: {e}");
        let target = match step.on {
            On::New(t) => {
                StrokeTarget::New { kind: if t == Target::Land { PaintedKind::Region } else { PaintedKind::MarkGroup }, core: CoreKind::WorldLand, layer: None }
            }
            On::Previous => {
                let id = k.checked_sub(1).and_then(|j| r.objects.get(j).copied().flatten()).ok_or_else(|| at("the stroke before has no object yet".into()))?;
                if let Some(slot) = r.objects.get_mut(k) {
                    *slot = Some(id);
                }
                StrokeTarget::Object(id)
            }
        };
        let start = StrokeStart {
            target,
            brush: step.brush.clone(),
            mode: step.gesture.mode,
            device: fantasymapcraft_brush::hand::model_device(step.gesture.device),
            seed: None,
            roughness: None,
        };
        let mut samples: Vec<Sample> = step.gesture.samples.clone();
        let middle = samples.len() / 2;
        if inject
            && k == last
            && let Some(sample) = samples.get_mut(middle)
        {
            sample.x += 0.5;
        }
        let mut stroke = StrokeSession::begin(&mut r.s, start, &authority).map_err(|e| at(say(&e)))?;
        if step.pace == Pace::Preload {
            stroke.push(&mut r.s, &samples).map_err(|e| at(say(&e)))?;
        } else {
            let mut from = 0;
            for size in split.batches(&step.gesture, &case.name, k) {
                let batch = samples.get(from..from + size).ok_or_else(|| at("a split past the samples".into()))?;
                from += size;
                let tail = stroke.push(&mut r.s, batch).map_err(|e| at(say(&e)))?;
                r.frame().map_err(at)?;
                let shown = tail.open().map(|o| TailTag { tx: tail.tx, revision: o.revision }).and_then(|tag| r.s.open_tail(tag));
                tails.add(&shown);
            }
            if from != samples.len() {
                return Err(at(format!("its batches cover {from} of {} samples", samples.len())));
            }
        }
        r.waiting.insert(stroke.tx(), k);
        stroke.seal(&mut r.s).map_err(|e| at(say(&e)))?;
        match step.pace {
            Pace::Burst => unreported.push(k),
            Pace::Preload => {
                let settled = r.s.settle();
                r.absorb(settled).map_err(at)?;
                if case.steps.get(k + 1).is_none_or(|next| next.pace != Pace::Preload) {
                    r.rest().map_err(at)?;
                    let map = r.s.map().ok_or("no map")?.semantic_hash().to_string();
                    r.outputs.push(Output { name: format!("stroke {n}: map"), hash: map });
                    r.report(k, n)?;
                }
            }
            Pace::Settled => {
                r.rest().map_err(at)?;
                let map = r.s.map().ok_or("no map")?.semantic_hash().to_string();
                r.outputs.push(Output { name: format!("stroke {n}: map"), hash: map });
                for j in std::mem::take(&mut unreported) {
                    r.report(j, case.steps[j].number)?;
                }
                r.report(k, n)?;
            }
        }
    }
    if !unreported.is_empty() {
        r.rest()?;
        let map = r.s.map().ok_or("no map")?.semantic_hash().to_string();
        r.outputs.push(Output { name: "at rest: map".into(), hash: map });
        for j in std::mem::take(&mut unreported) {
            r.report(j, case.steps[j].number)?;
        }
    }
    if !case.actions.is_empty() {
        let registry = Registry::with_all_tools().map_err(|e| say(&e))?;
        let k = case.steps.len().checked_sub(1).ok_or("commands need a stack")?;
        let object = r.objects[k].ok_or("commands have no object")?;
        for (i, action) in case.actions.iter().enumerate() {
            use serde_json::json;
            let entry = |depth: usize| -> Result<u64, String> {
                let o = r.s.map().and_then(|m| m.object(object)).ok_or("no object")?;
                let Payload::Painted { painted, .. } = o.payload() else { return Err("not painted".into()) };
                painted.entries.get(depth).map(|e| e.id().raw()).ok_or_else(|| format!("no depth {depth}"))
            };
            let (name, params) = match *action {
                Action::Delete(d) => ("stroke.delete", json!({"object": object.raw(), "stroke": entry(d)?})),
                Action::Restyle(d) => ("stroke.restyle", json!({"object": object.raw(), "stroke": entry(d)?, "seed": 4242, "size_scale": 1.25})),
                Action::Reshape(d) => ("stroke.reshape", json!({"object": object.raw(), "stroke": entry(d)?, "offset": [3.0, 1.0]})),
                Action::Settle(keep) => ("painted.settle", json!({"object": object.raw(), "keep_latest": keep})),
                Action::Undo => ("history.undo", json!({})),
                Action::Redo => ("history.redo", json!({})),
            };
            let cancel = CancelToken::new();
            let call = Call { invocation: None, authority: &authority, cancel: &cancel, progress: &NoProgress };
            registry.admit(&mut r.s, name, params, &call).map_err(|e| format!("{action:?}: {}", say(&e)))?;
            r.rest().map_err(|e| format!("{action:?}: {e}"))?;
            let prefix = format!("command {} {action:?}", i + 1);
            let map = r.s.map().ok_or("no map")?.semantic_hash().to_string();
            r.outputs.push(Output { name: format!("{prefix}: map"), hash: map });
            let start = r.outputs.len();
            r.report(k, case.steps[k].number)?;
            for output in &mut r.outputs[start..] {
                output.name = output.name.replacen(&format!("stroke {}", case.steps[k].number), &prefix, 1);
            }
        }
    }
    let map = r.s.map().ok_or("no map")?;
    let mut looks = Digest::new();
    if let Some(layer) = map.layer(CoreKind::WorldLand) {
        for id in layer.nodes.iter().flat_map(|n| n.objects().to_vec()) {
            let parts = r.s.look_of(id).map(look_hashes).transpose().map_err(|e| format!("every look: {e}"))?;
            looks.add(&(id, parts, r.s.look_state(id)));
        }
    }
    let looks = looks.finish().map_err(|e| format!("every look: {e}"))?;
    let look = development(MapKind::World).map_err(|e| say(&e))?;
    let brushes =
        Brushes { packs: &[std::sync::Arc::new(pack.clone())], pinned: &[], edge_lod: fantasymapcraft_region::Lod::FULL, compose: BooleanBudget::default() };
    let cancel = CancelToken::new();
    let mut work = Work::new(Budget::default(), &cancel, &NoProgress);
    let built = build_painted_list(
        View { id: ViewId(1), map, packs: &[], fonts: fantasymapcraft_derive::Fonts::none(), workers: p },
        &look,
        &brushes,
        Lod::FULL,
        map.meta().extent,
        &Partition::none(),
        &mut work,
    )
    .map_err(|e| format!("the display list: {}", say(&e)))?;
    let list = (&built.list, &built.notices);
    let trace = r.s.work_trace();
    let finals = r.s.lane_counts().finals_published;
    r.outputs.push(Output { name: "every look".into(), hash: looks });
    r.put("display list".into(), &list)?;
    let schedule = vec![
        Output { name: format!("{}: tails shown", split.name()), hash: tails.finish().map_err(|e| format!("the tails shown: {e}"))? },
        Output { name: format!("{}: scheduler counters", split.name()), hash: hash_of(&trace)? },
    ];
    Ok(Run { label, outputs: r.outputs, schedule, most: p.most(), finals })
}

/// The first output where `b` differs from `a`: a different name or hash, or one side shorter.
fn first_difference(a: &[Output], b: &[Output]) -> Option<String> {
    for i in 0..a.len().max(b.len()) {
        match (a.get(i), b.get(i)) {
            (Some(x), Some(y)) if x == y => {}
            (Some(x), Some(y)) if x.name == y.name => return Some(x.name.clone()),
            (Some(x), Some(y)) => return Some(format!("{} (the other run has {} there)", x.name, y.name)),
            (Some(x), None) => return Some(format!("{} (missing from the other run)", x.name)),
            (None, Some(y)) => return Some(format!("{} (only in the other run)", y.name)),
            (None, None) => {}
        }
    }
    None
}

/// Every run of `case` under `config`, at once on threads of their own, compared: each run's
/// outputs against the reference run's (the first split on one worker), and each split's tails and
/// counters on many workers against its run on one. A burst case must have run jobs at once.
pub fn run_case(case: &Case, pack: &Pack, config: &Config) -> CaseResult {
    let started = Instant::now();
    if !(2..=MAX_WORKERS).contains(&config.workers) {
        return CaseResult::failed(case, format!("{} workers: the replay runs 2 to {MAX_WORKERS}", config.workers));
    }
    let deadline = started + config.deadline;
    let inject = config.inject.as_deref().is_some_and(|t| case.name.contains(t));
    let mut result = CaseResult::failed(case, String::new());
    result.error = None;
    if !case.session.is_empty() {
        result = commands::run_case(&case.session, config, inject, deadline, result);
        result.seconds = started.elapsed().as_secs_f64();
        return result;
    }
    // Each split on one worker and many, then (with `lanes`) again through the lanes, then (with
    // `wet_tails`) again with wet tails on: a run on many workers right after its run on one, whose
    // tails and counters it must equal.
    let mut ways = vec![Way { lanes: false, wet: false }];
    if config.lanes {
        ways.push(Way { lanes: true, wet: false });
    }
    if config.wet_tails {
        ways.push(Way { lanes: config.lanes, wet: true });
    }
    let plan: Vec<(Split, usize, Way)> =
        ways.iter().flat_map(|&way| config.splits.iter().flat_map(move |&s| [(s, 1, way), (s, config.workers, way)])).collect();
    let label = |(split, workers, way): (Split, usize, Way)| {
        let lanes = if way.lanes { ", lanes" } else { "" };
        let wet = if way.wet { ", wet tails" } else { "" };
        format!("{}, {workers} worker{}{lanes}{wet}", split.name(), if workers == 1 { "" } else { "s" })
    };
    let runs: Vec<Result<Run, String>> = std::thread::scope(|scope| {
        let handles: Vec<_> = plan
            .iter()
            .map(|&(split, workers, way)| {
                scope.spawn(move || run(case, pack, (split, way), &Threads::new(workers), label((split, workers, way)), inject && workers > 1, deadline))
            })
            .collect();
        handles.into_iter().map(|h| h.join().unwrap_or_else(|_| Err("the run panicked".into()))).collect()
    });
    result.seconds = started.elapsed().as_secs_f64();
    let mut reference: Option<Run> = None;
    let mut one: Option<Run> = None;
    let mut schedules = Vec::new();
    for (&(split, workers, way), r) in plan.iter().zip(runs) {
        let r = match r {
            Ok(r) => r,
            Err(e) => {
                result.error = Some(format!("{}: {e}", label((split, workers, way))));
                return result;
            }
        };
        result.runs += 1;
        if way.wet {
            result.finals_published = Some(result.finals_published.map_or(r.finals, |f| f.min(r.finals)));
        }
        if workers > 1 {
            result.jobs_per_call = result.jobs_per_call.max(r.most.0);
            result.threads = result.threads.max(r.most.1);
        }
        if let Some(base) = &reference
            && let Some(output) = first_difference(&base.outputs, &r.outputs)
        {
            result.difference = Some(Difference { run: r.label, against: base.label.clone(), output });
            return result;
        }
        if reference.is_none() {
            reference = Some(r.clone());
        }
        if workers == 1 {
            if way == (Way { lanes: false, wet: false }) {
                schedules.extend(r.schedule.iter().cloned());
            }
            one = Some(r);
        } else if let Some(single) = &one
            && let Some(output) = first_difference(&single.schedule, &r.schedule)
        {
            result.difference = Some(Difference { run: r.label, against: single.label.clone(), output });
            return result;
        }
    }
    if case.is_burst() && (result.jobs_per_call < 2 || result.threads < 2) {
        result.error =
            Some(format!("a burst that never ran jobs at once: at most {} jobs in a scheduler call, on {} threads", result.jobs_per_call, result.threads));
        return result;
    }
    if let Some(r) = reference {
        result.outputs = r.outputs;
        result.outputs.extend(schedules);
    }
    result
}

/// Runs `cases` on up to `jobs` threads at once (each case's runs on threads of their own), calling
/// `done` on this thread as each finishes; the results in the order of `cases`. A case still
/// running `config.stuck_grace` past its deadline (a job that never returned) fails by name, and so
/// does every case not finished then: the replay gives up and returns, leaving the stuck threads
/// to return or the process's exit. Workers stop claiming cases on cancellation or a failed send.
pub fn run_all(cases: &[Case], pack: &Pack, config: &Config, jobs: usize, mut done: impl FnMut(&CaseResult)) -> Vec<CaseResult> {
    run_all_with(cases, pack, config, jobs, &mut done, run_case)
}

// Private callback seam lets unit tests release a stuck job without shipping a test hook.
fn run_all_with(
    cases: &[Case],
    pack: &Pack,
    config: &Config,
    jobs: usize,
    mut done: impl FnMut(&CaseResult),
    runner: impl Fn(&Case, &Pack, &Config) -> CaseResult + Send + Sync + 'static,
) -> Vec<CaseResult> {
    enum Msg {
        Started(usize),
        Done(usize, Box<CaseResult>),
    }
    let shared = Arc::new((cases.to_vec(), pack.clone(), config.clone(), AtomicUsize::new(0), AtomicBool::new(false), runner));
    let (tx, rx) = mpsc::channel();
    for _ in 0..jobs.clamp(1, cases.len().max(1)) {
        let (tx, shared) = (tx.clone(), Arc::clone(&shared));
        std::thread::spawn(move || {
            let (cases, pack, config, next, cancelled, runner) = &*shared;
            loop {
                if cancelled.load(Ordering::Acquire) {
                    break;
                }
                let i = next.fetch_add(1, Ordering::Relaxed);
                let Some(case) = cases.get(i) else { break };
                // The receiver may have given up; then nothing is listening.
                if cancelled.load(Ordering::Acquire) || tx.send(Msg::Started(i)).is_err() {
                    break;
                }
                if tx.send(Msg::Done(i, Box::new(runner(case, pack, config)))).is_err() {
                    break;
                }
            }
        });
    }
    drop(tx);
    let mut slots: Vec<Option<CaseResult>> = vec![None; cases.len()];
    let mut running: BTreeMap<usize, Instant> = BTreeMap::new();
    let limit = config.deadline + config.stuck_grace;
    loop {
        match rx.recv_timeout(limit.min(Duration::from_secs(1)).max(Duration::from_millis(1))) {
            Ok(Msg::Started(i)) => {
                running.insert(i, Instant::now());
            }
            Ok(Msg::Done(i, r)) => {
                running.remove(&i);
                done(&r);
                if let Some(slot) = slots.get_mut(i) {
                    *slot = Some(*r);
                }
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {
                if let Some((&i, _)) = running.iter().find(|(_, t)| t.elapsed() > limit) {
                    shared.4.store(true, Ordering::Release);
                    if let (Some(slot), Some(case)) = (slots.get_mut(i), cases.get(i)) {
                        let r = CaseResult::failed(case, format!("stuck: still running {:?} past its deadline (a job did not return)", config.stuck_grace));
                        done(&r);
                        *slot = Some(r);
                    }
                    break;
                }
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }
    }
    shared.4.store(true, Ordering::Release);
    // A worker that claimed a case just before the give-up finds nobody listening and stops.
    drop(rx);
    slots
        .into_iter()
        .zip(cases)
        .map(|(r, case)| r.unwrap_or_else(|| CaseResult::failed(case, "not finished: the replay gave up at a stuck case".into())))
        .collect()
}

/// The development pack, as the replay paints with it.
pub fn pack() -> Result<Pack, String> {
    development_pack().map_err(|e| say(&e))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn abandoned_workers_stop_before_the_next_case() {
        let pack = pack().unwrap();
        let cases: Vec<_> = ["blocked", "must not start", "nor this"]
            .into_iter()
            .map(|name| Case { name: name.into(), zoom: 1, steps: vec![], actions: Vec::new(), session: Vec::new() })
            .collect();
        let starts = Arc::new(AtomicUsize::new(0));
        let release = Arc::new(AtomicBool::new(false));
        let released = Arc::clone(&release);
        let (exited, exit) = mpsc::channel();
        let count = Arc::clone(&starts);
        let config = Config { deadline: Duration::ZERO, stuck_grace: Duration::from_millis(20), ..Config::default() };
        let start = Instant::now();
        let results = run_all_with(
            &cases,
            &pack,
            &config,
            1,
            |_| {},
            move |case, _, _| {
                count.fetch_add(1, Ordering::SeqCst);
                while !released.load(Ordering::Acquire) {
                    std::thread::park_timeout(Duration::from_millis(1));
                }
                exited.send(()).unwrap();
                CaseResult::failed(case, "released".into())
            },
        );
        // Generous: the guards are the start count and the disconnection below, not a timing.
        assert!(start.elapsed() < Duration::from_secs(30), "watchdog did not return promptly");
        assert_eq!(results[0].name, "blocked");
        assert!(results[0].error.as_deref().unwrap().contains("stuck:"));
        assert!(results[1..].iter().all(|r| r.error.as_deref().unwrap().contains("gave up")));
        assert_eq!(starts.load(Ordering::SeqCst), 1);
        release.store(true, Ordering::Release);
        exit.recv_timeout(Duration::from_secs(2)).unwrap();
        // Disconnection proves the worker dropped the callback and exited, rather than merely
        // observing the counter before it had a chance to take the next case.
        assert_eq!(exit.recv_timeout(Duration::from_secs(2)), Err(mpsc::RecvTimeoutError::Disconnected));
        assert_eq!(starts.load(Ordering::SeqCst), 1);
    }

    struct LaterFirst {
        most: Threads,
        completions: std::sync::RwLock<Vec<usize>>,
    }

    impl Parallel for LaterFirst {
        fn for_each_index(&self, n: usize, job: &(dyn Fn(usize) + Sync)) {
            if n == 0 {
                return;
            }
            // All later jobs finish before index zero is allowed to enter the evaluator.
            let (tx, rx) = mpsc::channel();
            std::thread::scope(|scope| {
                scope.spawn(move || {
                    rx.recv().unwrap();
                    job(0);
                    self.completions.write().unwrap().push(0);
                });
                self.most.for_each_index(n.saturating_sub(1), &|i| {
                    job(i + 1);
                    self.completions.write().unwrap().push(i + 1);
                });
                tx.send(()).unwrap();
            });
        }
    }

    #[test]
    fn later_completion_first_keeps_admission_order_and_three_slots_fill() {
        let pack = pack().unwrap();
        let authority = Authority::without_files(Caller::Ui);
        let prepare = || {
            let mut s = session(&pack).unwrap();
            for i in 0..3 {
                let start = StrokeStart {
                    target: StrokeTarget::New { kind: PaintedKind::MarkGroup, core: CoreKind::WorldLand, layer: None },
                    brush: BrushRef { id: fantasymapcraft_brush_model::BrushId::new("solid-rough").unwrap(), version: 1 },
                    mode: Mode::Add,
                    device: fantasymapcraft_brush_model::Device::Mouse,
                    seed: None,
                    roughness: None,
                };
                let mut stroke = StrokeSession::begin(&mut s, start, &authority).unwrap();
                let gesture = canon_gesture(Mode::Add, 4 + i, |t| [100.0 + t * (30.0 + i as f64 * 20.0), 100.0 + i as f64 * 100.0]);
                stroke.push(&mut s, &gesture.samples).unwrap();
                stroke.seal(&mut s).unwrap();
            }
            s
        };
        let mut one = prepare();
        let mut inverted = prepare();
        let threads = Threads::new(3);
        let executor = LaterFirst { most: Threads::new(3), completions: std::sync::RwLock::new(vec![]) };
        one.work(&Threads::new(1), FRAME).unwrap();
        inverted.work(&executor, FRAME).unwrap();
        let finished = executor.completions.write().unwrap();
        assert_eq!(finished.len(), 3, "three independently eligible sealed jobs");
        assert_eq!(finished.last(), Some(&0), "the earlier job finished last");
        drop(finished);
        let single = one.commit_ready();
        let many = inverted.commit_ready();
        assert_eq!(single.len(), 3);
        assert!(single.iter().all(|r| matches!(r, Settled::Committed(_))));
        assert_eq!(hash_of(&single), hash_of(&many), "published transactions must stay in admission order");
        assert_eq!(one.map().unwrap().semantic_hash(), inverted.map().unwrap().semantic_hash());
        let mut three = prepare();
        three.work(&threads, FRAME).unwrap();
        eprintln!("three eligible sealed jobs: maximum jobs/threads = {:?}", threads.most());
        assert_eq!(threads.most(), (3, 3));
    }

    #[test]
    fn floats_are_hashed_by_their_bits_and_a_nan_is_refused() {
        // Equal `Debug` text pieces written apart are one float; its bits are what is hashed.
        let mut split = Digest::new();
        let _ = split.write_str("(1");
        let _ = split.write_str(".5, -0");
        let _ = split.write_str(".0)\u{1e}");
        assert_eq!(split.finish(), hash_of(&(1.5f64, -0.0f64)));
        assert_ne!(hash_of(&0.0f64), hash_of(&-0.0f64));
        assert_eq!(hash_of(&1.0f64), hash_of(&1.0f32), "a float is its value's bits, however it was typed");
        assert_ne!(hash_of(&1u8), hash_of(&1.0f64), "an integer is not a float");
        assert!(hash_of(&(0.5, f64::NAN)).is_err(), "a NaN cannot be compared");
    }
}
