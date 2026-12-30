//! The canvas budgets program (#328 plan §3, the measurement definition; PR 2 builds it and PRs
//! 3–5 extend it). It drives the real [`Editor`], its `settle` included, through egui_kittest's
//! harness, as a window would, and prints markdown tables to standard output. It asserts nothing
//! (AGENTS.md rule 28): the bars of §3 are judged by the owner from its numbers.
//!
//! Run it optimised with debug assertions (`release-checked`): a release build refuses a map
//! format that is a draft, so the map could not be opened there.
//!
//! ```text
//! cargo run -p fantasymapcraft-ui-egui --example canvas_budgets --profile release-checked -- \
//!     [--sizes 60000,250000] [--styles untipped,beach,rocky,ragged,mixed] [--zooms drawing,fit] \
//!     [--scenarios cold,steady,rapid,pressure,finals,cost] [--warm 3] [--timed 30] [--rapid 20] [--first 5] \
//!     [--trace 250000] [--pen-down-pins on|off] [--recovery none|memory|folder:PATH] [--rotate-records 4]
//! ```
//!
//! With `--trace SIZE`, every frame of the coast of that size is also written to standard error as
//! `trace,<coast> <style> <zoom> <scenario>,<frame>,<ms>` (the frame-time trace of a look sheet).
//!
//! **Conditions** (§3): frames paced at 60 Hz (each step lasts 16.7 ms of wall time; the program
//! sleeps the rest); a viewport of 1920 × 1080 logical pixels at scale 1; the hardware adapter
//! (`AdapterChoice::Any`; the device is printed); the coast `testkit::land::LARGE` at each size,
//! untipped, Beach, Rocky, Ragged, and Beach and Rocky in turn every 64 source segments (mixed);
//! the zooms drawing (1.2 map units per pixel, centred on tile 0, where the strokes fall) and fit;
//! the strokes `testkit::land::window` (`land-rough` by mouse, 200 to 600 map units across the
//! coast, 70 % Add, seed 0xe14), those that lie inside the canvas at that zoom, Add with the Land
//! brush and Remove with the land's Eraser, each recorded sample delivered as a pointer event in the
//! frame its recorded time falls in. Percentiles are nearest rank, pooled over the strokes of a
//! row, with n given.
//!
//! **What is timed.** *Frame* is the wall time of `Editor::ui` (the editor's whole frame on its
//! thread: `settle`, the canvas, uploads and compositing), not egui_kittest's own layout passes.
//! *Seal to drawn* runs from the start of the pen-up frame to the end of the first frame after it
//! in which `Editor::canvas_drawn` holds (every tile on screen at the current generation and
//! uploaded, no worker holding work, no upload waiting, no stroke wet). The frame's engine time
//! (finishing and taking the lanes' batches, #328 PR 3a; before it, `Session::work`) and
//! `commit_ready` are timed apart inside `settle` (`Editor::take_settle_times`).
//!
//! **Scenarios**, each reported apart: *cold* (the map opened, to the first drawn view at fit, and
//! then the drawing zoom's view drawn); *steady* (`--warm` strokes discarded, then `--timed`
//! strokes, each 1 s after the last one's pen-up; a stroke not drawn by then is waited for and
//! counted late); *rapid* (`--warm` strokes 1 s apart, then `--rapid` strokes 100 ms apart, timed
//! from the first's pen-down until the last is drawn); *pressure* (the session's memory budget at a
//! quarter of the ledger's high-water in steady: what the ledger reaches and how many strokes are
//! refused). The process's peak is not measured here (no allocator can be counted without
//! `unsafe`); take it from the outside, one scenario per run:
//! `/usr/bin/time -v target/release-checked/examples/canvas_budgets --sizes 250000 --styles rocky --zooms fit --scenarios cold`
//! ("Maximum resident set size").
//!
//! **Finals** (#328 PR 3b1, plan §2.3's 3b1 measurements), not in the default scenarios: each kind
//! of stroke with wet tails off (3a, the editor's override) and on: *warm* (steady's strokes, the
//! first `--warm` discarded), *short* (`--timed` strokes, every sample and the pen-up in one
//! frame), *cold look* (`--timed` strokes, the target's look evicted before each,
//! `Editor::evict_look`) and, on an untipped coast, *first rough* (`--first` times, a map opened
//! afresh and one stroke painted). Per stroke: pen-up (the start of the pen-up frame) to the end
//! of the frame its final is published in; whether it was late (over 100 ms or never published),
//! unmade (Room or Lost), refused (edge budget, other) or not published before its stroke
//! committed; pen-up to the end of the frame its stored result is in; and each engine batch's run
//! on the tail lane's thread (`Editor::time_engine_lanes`), per batch and per frame. With wet tails on, a second table (#328 PR
//! 3b2a) gives per kind the finals unmade for room by why (`UnmadeWhy`, first tries; retries apart),
//! the finals' waits for the bulk lane's batch and the open revisions skipped for it (per stroke),
//! the time from a final's first wait to its end, the finals a commit dropped due, and the pinned
//! bytes after each frame from pen-up (`Session::pins_now`) beside the derived cap; a third lists
//! each unmade record (`Editor::take_unmade_records`): the stroke it was drained in, whether it is
//! that stroke's own final and that stroke's pauses, its target's look at the take
//! (`UnmadeRecord::look`, #592), whether its land had a worker, its need, free room, allowance,
//! mandatory and pinned bytes. A fourth (#592) gives per kind the finals unmade for room by their
//! target's look at the take (first tries), the open land's pauses per stroke (`WorkTrace::paused`,
//! from pen-down to the next stroke) and how many unmade strokes paused, the target's look at
//! pen-down (`Session::look_state`; why a look is refused, or has no water line, is listed apart,
//! #609), the pins read
//! after each pen-down frame's editor step, inside its 16.7 ms pacing (bytes, pinned strokes, the
//! open edge, and what reading them took; `--pen-down-pins off` leaves them unread), and each
//! stroke in order. These are read only in the finals scenarios with wet tails on. A fifth (#592 step
//! 2), wet tails off and on, gives the looks taken on their own after a commit
//! (`Session::take_warm_look`), those that did not fit beside a final about to commit, and the
//! editor's time per frame from pen-down until drawn, the pen-up frames apart.
//!
//! **The recovery folder** (#328 3c-1, plan §2.10 step 1): every scenario runs with none (`--recovery
//! none`, the default: each commit is in memory), with one in memory (`memory`, `testkit`'s `MemFs`:
//! what encoding costs, no disk), or with a real one (`folder:PATH`: a new folder made in PATH, on
//! the disk to be measured, each editor's own in it, all removed when the program ends; one that is
//! killed leaves it).
//!
//! **Cost** (#328 3c-1; [`cost`]), not in the default scenarios: what each part of a frame takes
//! (`Editor::record_frame_parts`), with wet tails off and on: *steady* and *rapid* as above, *rapid
//! short* (strokes 100 ms apart, every sample and the pen-up in one frame) and, with a recovery
//! folder, *rotations* (steady's strokes, the journal rotated every `--rotate-records` records
//! instead of every 2,000, so that rotations fall among the timed strokes; their frames apart).

//!
//! **Battle** (R7's exit; [`battle`]), not in the default scenarios, and with no coast made when it is asked for alone: a
//! dungeon of 60 × 60 cells with about 300 walls, 80 openings and 2,000 props, made with the commands an agent has.
//! How long joining, cutting and splitting its rooms take, each command whole with its step committed in History, and
//! from the command to the first frame that draws it; and the frames while it is panned at three zooms:
//! `--scenarios battle --timed 100`.
//!
//! **Edits**: generate exact World fixtures with `r5_budgets --parts fixtures --out target/speed-fixtures`,
//! then run `--scenarios edits --fixtures target/speed-fixtures`, three separate processes. Each case
//! runs once per process: wood deletion/undo/redo (1,000/5,000 among 10,000), road moves (1/60 woods),
//! real pointer drags (1/100 among 10,000), release frames, commit parts and time to the complete picture.
//! Preview/document and undo byte checks guard each drag; setup is excluded.
//!
//! **Symbols**: `--scenarios symbols --timed 30` measures idle frames and moving/first-paused/second-paused
//! frames on World maps with 1,000 and 10,000 hand-placed symbols, at 0.75 pixels per map unit.
//! These camera pans do not measure symbol pointer drags or editing frames.
//!
//! **Ground** (D338; [`ground`]), apart like Battle: a Battle map of 60 × 40 cells, half of it painted bog and grass, with soft edges and
//! with hard ones: its display list, the CPU's picture and the PDF of it, and the editor's frames on both of its canvases:
//! `--scenarios ground --timed 20`.
//!
//! **Sheet** (#166; [`sheet`]), apart like Battle: the reference World and City map on paper with a smooth, a rough and a burnt edge, cut to it and
//! not: a tile over the edge and one in the middle, the frames of a view that moves and of a wet stroke, on both canvases: `--scenarios sheet --timed 10`.

#[path = "canvas_budgets/battle.rs"]
mod battle;
#[path = "canvas_budgets/cost.rs"]
mod cost;
#[path = "canvas_budgets/edits.rs"]
mod edits;
#[path = "canvas_budgets/ground.rs"]
mod ground;
#[path = "canvas_budgets/sheet.rs"]
mod sheet;
#[path = "canvas_budgets/symbols.rs"]
mod symbols;

use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use egui::{Event, Modifiers, PointerButton, Pos2, Vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use fantasymapcraft_base::TxId;
use fantasymapcraft_base::io::{Authority as Files, AuthorityKind, DirCap, FileId, IoRefusal, Name, OwnedDir, PathRequest, ReplaceTarget, Source};
use fantasymapcraft_base::{Clock, Limits, MapId, Mu, Seed};
use fantasymapcraft_brush_model::{BrushId, BrushRef, Mode, Painted};
use fantasymapcraft_doc::{Bookkeeping, CoreKind, Map, MapKind, MapMeta, ObjectContent, PaintedKind, Payload};
use fantasymapcraft_engine::{Drawing, FinalRefused, FinalState, FinalUnmade, Lane, LookAtTake, LookState, MemoryLimits, Session, UnmadeRecord, UnmadeWhy};
use fantasymapcraft_geom::{GridPoint, GridRect};
use fantasymapcraft_gpu::{AdapterChoice, Gpu};
use fantasymapcraft_platform::authority::AppPrivate;
use fantasymapcraft_platform::{SystemClock, SystemWallClock};
use fantasymapcraft_testkit::kill::process::{TempFolder, temp_folder_in};
use fantasymapcraft_testkit::land::{self, LARGE, Place, Tipping, World};
use fantasymapcraft_testkit::memfs::{MemDir, MemFs};
use fantasymapcraft_ui_egui::canvas::gpu::GpuHost;
use fantasymapcraft_ui_egui::{Choice, Dialogs, Editor, ExportFormat, FrameTimes, Host, MapsFolder, RecoveryFolders};

/// One frame at 60 Hz, in milliseconds.
const FRAME_MS: f64 = 1000.0 / 60.0;
/// The drawing zoom: map units per screen pixel (`land-rough` 40 px across is 48 map units).
const DRAWING_MU_PER_PX: f64 = 1.2;
/// The longest any wait for the canvas may take before the row is given up, in seconds; under
/// pressure, [`PRESSURE_WAIT_S`].
const WAIT_S: f64 = 240.0;
const PRESSURE_WAIT_S: f64 = 30.0;
/// The gap between strokes in steady, and in rapid, in milliseconds.
const STEADY_GAP_MS: f64 = 1000.0;
const RAPID_GAP_MS: f64 = 100.0;
/// The viewport, in logical pixels.
const VIEWPORT: Vec2 = Vec2::new(1920.0, 1080.0);

// ---- arguments ------------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Style {
    Untipped,
    Beach,
    Rocky,
    Ragged,
    Mixed,
}

impl Style {
    fn parse(s: &str) -> Result<Style, String> {
        Ok(match s {
            "untipped" => Style::Untipped,
            "beach" => Style::Beach,
            "rocky" => Style::Rocky,
            "ragged" => Style::Ragged,
            "mixed" => Style::Mixed,
            other => return Err(format!("unknown style {other}")),
        })
    }

    fn name(self) -> &'static str {
        match self {
            Style::Untipped => "untipped",
            Style::Beach => "Beach",
            Style::Rocky => "Rocky",
            Style::Ragged => "Ragged",
            Style::Mixed => "mixed (Beach, Rocky every 64)",
        }
    }

    fn tipping(self) -> Result<Option<Tipping>, String> {
        let tip = |id: &str| -> Result<BrushRef, String> { Ok(BrushRef { id: BrushId::new(id).map_err(|e| format!("{e:?}"))?, version: 1 }) };
        Ok(match self {
            Style::Untipped => None,
            Style::Beach => Some(Tipping::whole(tip("land-beach")?)),
            Style::Rocky => Some(Tipping::whole(tip("land-rocky")?)),
            Style::Ragged => Some(Tipping::whole(tip("land-ragged")?)),
            Style::Mixed => Some(Tipping { first: tip("land-beach")?, second: tip("land-rocky")?, run_segments: 64, draw_scale: land::LAND_SCALE }),
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Zoom {
    Drawing,
    Fit,
}

impl Zoom {
    fn name(self) -> &'static str {
        match self {
            Zoom::Drawing => "drawing",
            Zoom::Fit => "fit",
        }
    }
}

struct Args {
    sizes: Vec<usize>,
    styles: Vec<Style>,
    zooms: Vec<Zoom>,
    cold: bool,
    steady: bool,
    rapid: bool,
    pressure: bool,
    finals: bool,
    /// First rough strokes measured, each on a map opened afresh (`--first`).
    first: usize,
    warm: usize,
    timed: usize,
    rapid_count: usize,
    /// The coast size whose frames are traced (`--trace`).
    trace: Option<usize>,
    /// Whether the pins are read after each pen-down frame of the finals scenarios with wet tails
    /// on (`--pen-down-pins on|off`, on by default; #592).
    pen_down_pins: bool,
    /// What each part of a frame takes (#328 3c-1).
    cost: bool,
    /// The large dungeon (R7's exit).
    battle: bool,
    ground: bool,
    symbols: bool,
    edits: bool,
    fixtures: String,
    sheet: bool,
    /// Where the editors keep their recovery folders (`--recovery`).
    recovery: Recovery,
    /// The records between rotations in cost's rotations scenario (`--rotate-records`).
    rotate_records: u64,
}

/// Where the editors keep their recovery folders.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Recovery {
    None,
    Memory,
    /// In a new folder of this one.
    Folder(String),
}

impl Recovery {
    fn parse(s: &str) -> Result<Recovery, String> {
        match (s, s.strip_prefix("folder:")) {
            ("none", _) => Ok(Recovery::None),
            ("memory", _) => Ok(Recovery::Memory),
            (_, Some(path)) if !path.is_empty() => Ok(Recovery::Folder(path.to_owned())),
            _ => Err(format!("--recovery {s}: none, memory or folder:PATH")),
        }
    }

    fn name(&self) -> String {
        match self {
            Recovery::None => "no recovery folder".to_owned(),
            Recovery::Memory => "a recovery folder in memory".to_owned(),
            Recovery::Folder(path) => format!("a real recovery folder, in {path}"),
        }
    }
}

fn args() -> Result<Args, String> {
    let mut a = Args {
        sizes: vec![60_000, 250_000],
        styles: vec![Style::Untipped, Style::Beach, Style::Rocky, Style::Ragged, Style::Mixed],
        zooms: vec![Zoom::Drawing, Zoom::Fit],
        cold: true,
        steady: true,
        rapid: true,
        pressure: true,
        finals: false,
        first: 5,
        warm: 3,
        timed: 30,
        rapid_count: 20,
        trace: None,
        pen_down_pins: true,
        cost: false,
        battle: false,
        ground: false,
        symbols: false,
        edits: false,
        fixtures: "target/speed-fixtures".into(),
        sheet: false,
        recovery: Recovery::None,
        rotate_records: 4,
    };
    let mut it = std::env::args().skip(1);
    while let Some(flag) = it.next() {
        let value = it.next().ok_or_else(|| format!("{flag} needs a value"))?;
        let list = || value.split(',').map(str::trim).filter(|s| !s.is_empty());
        let number = |v: &str| v.parse::<usize>().map_err(|e| format!("{flag} {v}: {e}"));
        match flag.as_str() {
            "--fixtures" => a.fixtures = value,
            "--sizes" => a.sizes = list().map(number).collect::<Result<_, _>>()?,
            "--styles" => a.styles = list().map(Style::parse).collect::<Result<_, _>>()?,
            "--zooms" => {
                a.zooms = list()
                    .map(|z| match z {
                        "drawing" => Ok(Zoom::Drawing),
                        "fit" => Ok(Zoom::Fit),
                        other => Err(format!("unknown zoom {other}")),
                    })
                    .collect::<Result<_, _>>()?;
            }
            "--scenarios" => {
                let s: Vec<&str> = list().collect();
                for name in &s {
                    if !["cold", "steady", "rapid", "pressure", "finals", "cost", "battle", "ground", "sheet", "symbols", "edits"].contains(name) {
                        return Err(format!("unknown scenario {name}"));
                    }
                }
                (a.cold, a.steady, a.rapid, a.pressure) = (s.contains(&"cold"), s.contains(&"steady"), s.contains(&"rapid"), s.contains(&"pressure"));
                a.sheet = s.contains(&"sheet");
                (a.finals, a.cost, a.battle, a.ground) = (s.contains(&"finals"), s.contains(&"cost"), s.contains(&"battle"), s.contains(&"ground"));
                a.symbols = s.contains(&"symbols");
                a.edits = s.contains(&"edits");
            }
            "--warm" => a.warm = number(&value)?,
            "--timed" => a.timed = number(&value)?,
            "--rapid" => a.rapid_count = number(&value)?,
            "--first" => a.first = number(&value)?,
            "--recovery" => a.recovery = Recovery::parse(&value)?,
            "--rotate-records" => a.rotate_records = value.parse::<u64>().ok().filter(|&n| n > 0).ok_or_else(|| format!("{flag} {value}: at least 1"))?,
            "--trace" => a.trace = Some(number(&value)?),
            "--pen-down-pins" => {
                a.pen_down_pins = match value.as_str() {
                    "on" => true,
                    "off" => false,
                    other => return Err(format!("--pen-down-pins {other}: on or off")),
                }
            }
            other => return Err(format!("unknown flag {other}")),
        }
    }
    Ok(a)
}

// ---- the host ---------------------------------------------------------------------------------

/// The user's files: one in-memory folder, a request a file name in it.
struct UserFolder(MemFs);

impl UserFolder {
    fn dir(&self) -> MemDir {
        self.0.dir("user")
    }
}

impl Files for UserFolder {
    fn describe(&self) -> AuthorityKind {
        AuthorityKind::User
    }

    fn open_read(&self, req: &PathRequest) -> Result<Box<dyn Source>, IoRefusal> {
        self.dir().open_read(&Name::new(req.as_str())?)
    }

    fn identify(&self, req: &PathRequest) -> Result<FileId, IoRefusal> {
        self.open_read(req)?;
        // One file per name: its bytes, folded.
        let id = req.as_str().bytes().fold(0u128, |h, b| h.wrapping_mul(131).wrapping_add(u128::from(b)));
        Ok(FileId::new(0, id))
    }

    fn replace_target(&self, req: &PathRequest) -> Result<ReplaceTarget, IoRefusal> {
        Ok(ReplaceTarget { dir: Box::new(self.dir()), name: Name::new(req.as_str())? })
    }
}

/// No dialog is ever answered.
struct NoDialogs;

impl Dialogs for NoDialogs {
    fn open_map(&mut self, _: Option<&str>) -> Choice {
        Choice::Cancelled
    }
    fn save_map(&mut self, _: &str, _: Option<&str>) -> Choice {
        Choice::Cancelled
    }
    fn export_to(&mut self, _: ExportFormat, _: &str) -> Choice {
        Choice::Cancelled
    }
    fn open_picture(&mut self) -> Choice {
        Choice::Cancelled
    }
}

/// What every editor of a run shares: the device, and where their recovery folders go.
struct Bench {
    gpu: Gpu,
    /// Whether the editors have it: else they draw their canvas on the CPU.
    on_gpu: bool,
    recovery: Recovery,
    /// The real folder the editors' own are made in, removed at the end ([`main`]).
    root: Option<TempFolder>,
    /// The editors made so far: each has recovery folders of its own, so none finds another's map.
    editors: Cell<usize>,
}

impl Bench {
    fn new(gpu: Gpu, recovery: Recovery) -> Result<Bench, String> {
        let root = match &recovery {
            Recovery::Folder(path) => Some(temp_folder_in(std::path::Path::new(path), "canvas-budgets", 0, &["editors"])?),
            Recovery::None | Recovery::Memory => None,
        };
        Ok(Bench { gpu, on_gpu: true, recovery, root, editors: Cell::new(0) })
    }

    /// A new editor's app storage.
    fn app(&self) -> Result<Option<Box<dyn RecoveryFolders>>, String> {
        let n = self.editors.replace(self.editors.get() + 1);
        Ok(match (&self.recovery, &self.root) {
            (Recovery::None, _) => None,
            (Recovery::Folder(_), Some(root)) => {
                let app = AppPrivate::at(root.0.join("editors").join(n.to_string())).map_err(|e| e.detail().to_owned())?;
                Some(Box::new(AppFolders(Storage::Real(app))))
            }
            _ => Some(Box::new(AppFolders(Storage::Memory(MemFs::new())))),
        })
    }
}

/// An editor's app storage, in memory or real. The user's files stay in memory either way.
struct AppFolders(Storage);

enum Storage {
    Memory(MemFs),
    Real(AppPrivate),
}

impl RecoveryFolders for AppFolders {
    fn folder(&self, name: &Name) -> Result<OwnedDir, IoRefusal> {
        match &self.0 {
            Storage::Memory(fs) => Ok(OwnedDir::new(Box::new(fs.dir(&format!("recovery-{}", name.as_str()))))),
            Storage::Real(app) => app.recovery(name),
        }
    }

    /// None: the storage is the editor's own, new with it.
    fn recoverable(&self) -> Result<Vec<Name>, IoRefusal> {
        Ok(Vec::new())
    }

    fn maps(&self) -> Result<MapsFolder, IoRefusal> {
        let dir = match &self.0 {
            Storage::Memory(fs) => OwnedDir::new(Box::new(fs.dir("maps"))),
            Storage::Real(app) => app.maps()?,
        };
        Ok(MapsFolder { dir, shown: "maps".into() })
    }

    /// The user's files are in memory: a name is its own path.
    fn canonical_map_path(&self, path: &str) -> Result<String, IoRefusal> {
        Ok(path.to_owned())
    }
}

/// The wall time of `Editor::ui` in the step under way, summed over egui's passes.
#[derive(Clone, Default)]
struct FrameTime(Rc<Cell<f64>>);

/// An editor of 1920 × 1080 logical pixels on the hardware adapter, with `memory`, over `fs`.
fn editor(fs: &MemFs, bench: &Bench, memory: MemoryLimits, clock: Arc<SystemClock>, frame: FrameTime) -> Result<Harness<'static, Editor>, String> {
    let host = Host {
        files: Arc::new(UserFolder(fs.clone())),
        app: bench.app()?,
        clock: Arc::new(SystemWallClock),
        monotonic: clock.clone(),
        nonce: Arc::new(fantasymapcraft_platform::maps::session_nonce),
        version: "0.0.0-budgets",
        dialogs: Box::new(NoDialogs),
        memory,
        gpu: bench.on_gpu.then(|| GpuHost { gpu: bench.gpu.clone(), present: None }),
        fonts: fantasymapcraft_tools::host_fonts(),
    };
    let e = Editor::new(host).map_err(|e| format!("{e:?}"))?;
    let timer = clock;
    let h = Harness::builder().with_size(VIEWPORT).with_pixels_per_point(1.0).build_ui_state(
        move |ui, e: &mut Editor| {
            let start = timer.now();
            e.ui(ui);
            frame.0.set(frame.0.get() + ms(timer.now().saturating_sub(start)));
        },
        e,
    );
    Ok(h)
}

fn ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1000.0
}

// ---- the maps -------------------------------------------------------------------------------

/// The World map holding `world`'s land as one painted region in `style` (none when `world` is
/// `None`: a map without land), its extent the tiles' grid with a margin; saved to `name` in `fs`
/// as the editor's own save writes it.
fn plant_map(fs: &MemFs, name: &str, world: Option<&World>, style: Style) -> Result<(), String> {
    let q = |mu: f64| (mu * fantasymapcraft_base::QUANTA_PER_MU as f64).round() as i64;
    let (cols, rows) = match world {
        Some(w) => {
            let n = w.tiles.len().max(1);
            (n.min(LARGE.columns), n.div_ceil(LARGE.columns))
        }
        None => (1, 1),
    };
    let margin = 2048.0;
    let max_x = (cols as f64 - 1.0) * LARGE.pitch_mu + LARGE.tile.width.0 + margin;
    let max_y = (rows as f64 - 1.0) * LARGE.pitch_mu + LARGE.tile.height.0 + margin;
    let mut bk = Bookkeeping::default();
    let meta = MapMeta {
        id: MapId::from_bytes([0x32; 16]),
        kind: MapKind::World,
        title: "Canvas budgets".into(),
        extent: GridRect::new(GridPoint::new(q(-margin), q(-margin)), GridPoint::new(q(max_x), q(max_y))),
        seed: Seed(0x0328),
        grid: None,
        min_feature_mu: 0.5,
        limits: Limits::default(),
    };
    let mut map = Map::new(meta, &mut bk).map_err(|e| format!("{e:?}"))?;
    if let Some(world) = world {
        let limits = map.meta().limits;
        let painted: Painted = world.painted_tipped(&mut bk, &limits, Mu(0.5), style.tipping()?.as_ref())?;
        let content = ObjectContent::new("Coast", Payload::Painted { kind: PaintedKind::Region, painted });
        map = map.with_new_object(CoreKind::WorldLand, None, content, &mut bk).map_err(|e| format!("{e:?}"))?.0;
    }
    let look = fantasymapcraft_tools::packs::host_look(MapKind::World).map_err(|e| format!("{e:?}"))?;
    let mut session = Session::with_map(map, Some(look)).map_err(|e| format!("{e:?}"))?;
    let target = ReplaceTarget { dir: Box::new(fs.dir("user")), name: Name::new(name).map_err(|e| format!("{e:?}"))? };
    let stamp = fantasymapcraft_format::bundle::Stamp::new("budgets", 0, 0).map_err(|e| format!("{e:?}"))?;
    session.save_to(&target, &stamp).map_err(|e| format!("{e:?}"))?;
    Ok(())
}

// ---- driving the editor ---------------------------------------------------------------------

/// The editor, its clock and its frame times, and what the frames recorded.
struct Run {
    h: Harness<'static, Editor>,
    clock: Arc<SystemClock>,
    frame: FrameTime,
    /// The ledger's high-water, in bytes.
    high: u64,
    /// What the frames are traced as (`--trace`), and how many were.
    trace: Option<(String, usize)>,
    /// #592, in the finals scenarios with wet tails on only, so that the other rows' sample
    /// delivery is as it was: whether the target's look is read at pen-down (`diag`); whether the
    /// pins are read after each pen-down frame (`down_pins`, unless `--pen-down-pins off`), and
    /// whether they are now (`sampling`), each with what the reading took, in milliseconds.
    diag: bool,
    down_pins: bool,
    sampling: bool,
    pin_samples: Vec<((u64, usize, bool), f64)>,
    /// #328 3c-1: each frame's parts, while the cost scenarios record them; and whether the frames
    /// now are at rest (a stroke drawn, the next not due).
    cost: Option<Vec<cost::Frame>>,
    resting: bool,
}

impl Run {
    fn now(&self) -> f64 {
        ms(self.clock.now())
    }

    /// Queues a pointer event for the next step. The harness runs a pass of the editor for each event
    /// queued with it, and a step's time is all of them; the app is given every event of a frame in
    /// one pass, so the cost scenarios hand them over together. The others stay as their published
    /// measurements were taken.
    fn pen(&mut self, event: Event) {
        if self.cost.is_some() {
            self.h.input_mut().events.push(event);
        } else {
            self.h.event(event);
        }
    }

    /// One frame, paced to 60 Hz: the editor's own time on its thread, in milliseconds.
    fn step(&mut self) -> f64 {
        let start = self.now();
        self.frame.0.set(0.0);
        self.h.step();
        let took = self.frame.0.get();
        if let Some((label, n)) = &mut self.trace {
            eprintln!("trace,{label},{n},{took:.3}");
            *n += 1;
        }
        if let Some(frames) = &mut self.cost {
            let passes = self.h.state_mut().take_frame_parts();
            frames.push(cost::Frame::new(took, &passes, self.resting));
        }
        self.high = self.high.max(self.h.state().session().memory().total());
        // Inside the frame's 16.7 ms, before the rest is slept (#592): the samples due before the
        // next frame are as they would be without it, unless the frame overran.
        if self.sampling {
            let at = self.now();
            let pins = self.h.state().session().pins_now();
            self.pin_samples.push(((pins.bytes, pins.strokes.len(), pins.open_edge), self.now() - at));
        }
        let rest = FRAME_MS - (self.now() - start);
        if rest > 0.0 {
            std::thread::sleep(Duration::from_secs_f64(rest / 1000.0));
        }
        took
    }

    /// Frames until the canvas is drawn; their times, and the time from `from` (the program's
    /// clock) to the end of the frame it held in. `Err` past [`WAIT_S`].
    fn until_drawn(&mut self, from: f64, frames: &mut Vec<f64>, uploads: &mut Vec<usize>) -> Result<f64, String> {
        loop {
            frames.push(self.step());
            uploads.push(self.h.state().canvas_uploads().last);
            if self.h.state().canvas_drawn().is_ok() {
                return Ok(self.now() - from);
            }
            if self.now() - from > WAIT_S * 1000.0 {
                return Err(format!("not drawn within {WAIT_S} s: {:?}", self.h.state().canvas_drawn()));
            }
        }
    }

    /// Takes the brush for `mode`, entering the Land layer first.
    fn take_brush(&mut self, mode: Mode) {
        let label = if mode == Mode::Add { "Land brush, tool" } else { "Eraser, tool" };
        if self.h.query_by_label_contains(label).is_none() {
            if let Some(tab) = self.h.query_by_label_contains("Land, layer ") {
                tab.click();
            }
            self.step();
            self.step();
        }
        if let Some(b) = self.h.query_by_label_contains(label) {
            b.click();
        }
        self.step();
        self.step();
    }
}

/// What one stroke gave.
#[derive(Default)]
struct Stroke {
    /// Frames from pen-down to drawn, but the pen-up frame; the pen-up frame.
    frames: Vec<f64>,
    pen_up: f64,
    /// From the pen-up frame's start to drawn; `None` when the next stroke came first.
    drawn: Option<f64>,
    uploads: Vec<usize>,
    refused: bool,
    /// Not drawn within the wait: what was outstanding.
    stuck: Option<String>,
    /// How the stroke's final ended (`None`: it had none), and pen-up to its publication.
    end: Option<FinalEnd>,
    to_final: Option<f64>,
    /// Pen-up to the end of the frame its stored result was in.
    to_stored: Option<f64>,
    /// Unmade for room or lost at least once on the way.
    unmade: [bool; 2],
    /// Whether its final was seen at all.
    seen: bool,
    /// The tail lane's batches handed back from pen-down to the next stroke, each its run in
    /// milliseconds, and the frames they span.
    tail_batches: Vec<f64>,
    all_frames: usize,
    /// #328 PR 3b2a: the pinned bytes after each frame from pen-up; the finals' waits and the
    /// open revisions skipped for the bulk hold, from pen-down to the next stroke; the finals
    /// dropped due by a commit; and pen-up to the first wait, and that to the final's end.
    pinned: Vec<u64>,
    waits: u64,
    skips: u64,
    dropped: u64,
    waited_at: Option<f64>,
    waited: Option<f64>,
    /// The finals unmade for room meanwhile, as the engine recorded them.
    records: Vec<UnmadeRecord>,
    /// #592: its transaction; the times its open land paused for room (`WorkTrace::paused`, from
    /// pen-down to the next stroke); its target's look as the pen went down; and after each frame
    /// from pen-down to pen-up, the pinned bytes, the pinned strokes and whether the open edge
    /// was pinned.
    tx: Option<TxId>,
    pauses: u64,
    down_look: Option<LookState>,
    down_pins: Vec<(u64, usize, bool)>,
    /// What reading each pen-down frame's pins took, in milliseconds.
    pin_ms: Vec<f64>,
    /// Whether its target's look at pen-down was a refused derivation (`look_state` says Ready
    /// for it), and the reasons of the refused looks, and of the water lines left out of looks
    /// that have their edge (#609), seen at pen-down and at the pen-up frame, each once.
    down_refused: bool,
    refusals: Vec<String>,
    /// #592 step 2: the looks taken on their own after a commit meanwhile, and those that did not
    /// fit beside a final about to commit (`LaneCounts`).
    warm_looks: u64,
    unfit_beside_finals: u64,
}

/// How a stroke's final ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum FinalEnd {
    Published,
    Unmade(FinalUnmade),
    Refused(FinalRefused),
    /// Its stroke committed (or went) before it was published.
    Gone,
}

/// Notes stroke `tx`'s final and stored result after a frame, `since` its pen-up.
fn note_final(r: &Run, tx: TxId, since: f64, out: &mut Stroke) {
    let s = r.h.state().session();
    let pending = s.pending().any(|(t, _)| t == tx);
    out.pinned.push(s.pins_now().bytes);
    if out.waited_at.is_none() && s.lane_counts().final_waits > out.waits {
        out.waited_at = Some(r.now());
    }
    match s.final_state(tx) {
        Some(state) => {
            out.seen = true;
            match state {
                FinalState::Published if out.to_final.is_none() => {
                    out.to_final = Some(r.now() - since);
                    out.end = Some(FinalEnd::Published);
                }
                FinalState::Unmade(u) => {
                    out.unmade[usize::from(u == FinalUnmade::Lost)] = true;
                    out.end = Some(FinalEnd::Unmade(u));
                }
                FinalState::Refused(why) => out.end = Some(FinalEnd::Refused(why)),
                _ => {}
            }
        }
        // Dropped unpublished: its stroke committed (or went) first.
        None if out.seen && out.end.is_none() => out.end = Some(FinalEnd::Gone),
        None => {}
    }
    if let (Some(at), None, Some(_)) = (out.waited_at, out.waited, out.end) {
        out.waited = Some(r.now() - at);
    }
    if out.to_stored.is_none() && (!pending || !s.is_evaluating(tx)) {
        out.to_stored = Some(r.now() - since);
    }
}

/// Paints `gesture` (map units) by pointer, every sample due by the wall time since pen-down
/// before each frame (with `short`, every sample and the pen-up in one frame), and lifts the pen;
/// then waits `gap_ms` (from pen-up) or, with `until_drawn`, until drawn past it.
fn paint(
    r: &mut Run,
    gesture: &fantasymapcraft_testkit::conformance::corpus::Gesture,
    gap_ms: f64,
    wait: bool,
    limit_s: f64,
    short: bool,
) -> Result<Stroke, String> {
    if r.h.state().brush().is_none_or(|b| (b == fantasymapcraft_ui_egui::canvas::brush::Brush::Land) != (gesture.mode == Mode::Add)) {
        r.take_brush(gesture.mode);
    }
    let committed = r.h.state().session().committed_view();
    // The last of them: only so many are kept.
    let record = r.h.state().stroke_records().last().cloned();
    let screen: Vec<(f64, Pos2)> = gesture.samples.iter().map(|s| (s.t_ms, r.h.state().screen_of([s.x, s.y]))).collect();
    let Some(&(t0, first)) = screen.first() else { return Ok(Stroke::default()) };
    let mut out = Stroke::default();
    let before: Vec<TxId> = r.h.state().session().pending().map(|(t, _)| t).collect();
    let _ = r.h.state_mut().take_lane_times();
    let _ = r.h.state_mut().take_unmade_records();
    let counts = r.h.state().session().lane_counts();
    // The wait counter as it stands: `note_final` marks the first frame it rises.
    out.waits = counts.final_waits;
    let paused = r.h.state().session().work_trace().paused;
    let target = r.h.state().session().map().and_then(|m| fantasymapcraft_ui_egui::canvas::brush::land_target(m, None)).filter(|_| r.diag);
    out.down_look = target.and_then(|id| r.h.state().session().look_state(id));
    let look_of = |r: &Run| target.and_then(|id| r.h.state().session().look_of(id)).cloned();
    let refused = |r: &Run| {
        let look = look_of(r)?;
        match look.drawing {
            Drawing::Refused { reason } => Some(reason),
            _ => look.water_left_out.map(|w| w.why.english()),
        }
    };
    out.down_refused = look_of(r).is_some_and(|l| matches!(l.drawing, Drawing::Refused { .. }));
    out.refusals.extend(refused(r));
    r.sampling = r.down_pins;
    r.pen(Event::PointerMoved(first));
    r.pen(Event::PointerButton { pos: first, button: PointerButton::Primary, pressed: true, modifiers: Modifiers::NONE });
    // Before each frame, every sample due by the wall time since pen-down: a slow frame gets the
    // samples that came meanwhile, as a hand's would, and the gesture lasts as long as it did.
    let down = r.now();
    let mut next = 1;
    let mut last = first;
    if short {
        for &(_, p) in &screen[1..] {
            r.pen(Event::PointerMoved(p));
            last = p;
        }
        next = screen.len();
    }
    if !short {
        loop {
            let due = r.now() - down;
            while let Some(&(_, p)) = screen.get(next).filter(|(t, _)| t - t0 <= due) {
                r.pen(Event::PointerMoved(p));
                last = p;
                next += 1;
            }
            out.frames.push(r.step());
            out.uploads.push(r.h.state().canvas_uploads().last);
            if next >= screen.len() {
                break;
            }
        }
    }
    r.sampling = false;
    (out.down_pins, out.pin_ms) = r.pin_samples.drain(..).unzip();
    r.pen(Event::PointerButton { pos: last, button: PointerButton::Primary, pressed: false, modifiers: Modifiers::NONE });
    let up = r.now();
    out.pen_up = r.step();
    out.uploads.push(r.h.state().canvas_uploads().last);
    if let Some(why) = refused(r).filter(|why| !out.refusals.contains(why)) {
        out.refusals.push(why);
    }
    let tx = r.h.state().session().pending().map(|(t, _)| t).filter(|t| !before.contains(t)).max();
    let mut steps = out.frames.len() + 1;
    if let Some(tx) = tx {
        note_final(r, tx, up, &mut out);
    }
    loop {
        if r.h.state().canvas_drawn().is_ok() && r.h.state().pending().is_empty() {
            out.drawn = Some(r.now() - up);
            break;
        }
        let waited = r.now() - up;
        if waited >= gap_ms && !wait {
            break;
        }
        if waited > limit_s * 1000.0 {
            out.stuck = Some(format!("not drawn within {limit_s} s: {}", r.h.state().canvas_drawn().err().unwrap_or_else(|| "edits pending".to_owned())));
            break;
        }
        out.frames.push(r.step());
        steps += 1;
        out.uploads.push(r.h.state().canvas_uploads().last);
        if let Some(tx) = tx {
            note_final(r, tx, up, &mut out);
        }
    }
    // The rest of the gap, at rest: past the hand-off, so not counted.
    r.resting = true;
    while r.now() - up < gap_ms {
        r.step();
        steps += 1;
        if let Some(tx) = tx {
            note_final(r, tx, up, &mut out);
        }
    }
    r.resting = false;
    out.all_frames = steps;
    out.tail_batches = r.h.state_mut().take_lane_times().into_iter().filter(|(l, _)| *l == Lane::Tail).map(|(_, ms)| ms).collect();
    out.records = r.h.state_mut().take_unmade_records();
    let now = r.h.state().session().lane_counts();
    out.waits = now.final_waits - counts.final_waits;
    out.skips = now.tail_skips - counts.tail_skips;
    out.dropped = now.finals_dropped_due - counts.finals_dropped_due;
    out.warm_looks = now.warm_looks - counts.warm_looks;
    out.unfit_beside_finals = now.looks_unfit_beside_finals - counts.looks_unfit_beside_finals;
    out.pauses = r.h.state().session().work_trace().paused - paused;
    out.tx = tx;
    out.refused = r.h.state().stroke_records().last() == record.as_ref() || (out.drawn.is_some() && r.h.state().session().committed_view() == committed);
    Ok(out)
}

// ---- statistics -----------------------------------------------------------------------------

/// The `p` quantile of `v` by nearest rank (0 when empty).
fn pct(v: &[f64], p: f64) -> f64 {
    let mut v = v.to_vec();
    v.sort_by(f64::total_cmp);
    if v.is_empty() {
        return 0.0;
    }
    let rank = ((p * v.len() as f64).ceil() as usize).clamp(1, v.len());
    v[rank - 1]
}

/// "p50 / p95 / max (n)".
fn spread(v: &[f64]) -> String {
    if v.is_empty() {
        return "n 0".to_owned();
    }
    format!("{:.1} / {:.1} / {:.1} (n {})", pct(v, 0.5), pct(v, 0.95), pct(v, 1.0), v.len())
}

fn mib(b: u64) -> String {
    format!("{:.0}", b as f64 / f64::from(1 << 20))
}

/// What a scenario's strokes gave together.
#[derive(Default)]
struct Pooled {
    frames: Vec<f64>,
    pen_up: Vec<f64>,
    drawn: Vec<f64>,
    work: Vec<f64>,
    commit: Vec<f64>,
    uploads: Vec<f64>,
    refused: usize,
    late: usize,
    strokes: usize,
    /// Why the scenario stopped early, if it did.
    stopped: Option<String>,
}

impl Pooled {
    fn add(&mut self, s: &Stroke, settles: &[[f64; 2]]) {
        self.strokes += 1;
        if let Some(why) = &s.stuck {
            self.stopped.get_or_insert_with(|| format!("stopped after {} strokes: {why}", self.strokes));
        }
        self.frames.extend(&s.frames);
        self.pen_up.push(s.pen_up);
        match s.drawn {
            Some(d) => self.drawn.push(d),
            None => self.late += 1,
        }
        self.refused += usize::from(s.refused);
        self.uploads.extend(s.uploads.iter().map(|&u| u as f64));
        for [w, c] in settles {
            self.work.push(*w);
            self.commit.push(*c);
        }
    }

    fn row(&self, scenario: &str, size: usize, vertices: usize, style: Style, zoom: Zoom, brush: f64) -> String {
        format!(
            "| {scenario} | {size} ({vertices} v) | {} | {} ({brush:.0} mu brush) | {} | {} | {} | {} | {} | {} | {} | {} | {} |\n",
            style.name(),
            zoom.name(),
            self.strokes,
            self.refused,
            spread(&self.frames),
            spread(&self.pen_up),
            spread(&self.drawn),
            self.late,
            spread(&self.work),
            spread(&self.commit),
            spread(&self.uploads),
        ) + &self.stopped.as_ref().map(|w| format!("| ↳ {w} |\n")).unwrap_or_default()
    }
}

const STROKE_HEAD: &str = "| scenario | coast | style | zoom | strokes | refused | frame ms p50 / p95 / max (n), pen-up frames apart | pen-up frame ms | seal to drawn ms | not drawn before the next stroke | engine work on the frame in settle ms (finish and take) | `commit_ready` ms | tile parts uploaded per frame |\n|---|---|---|---|---|---|---|---|---|---|---|---|---|\n";

/// What a kind of stroke gave for its finals.
#[derive(Default)]
struct FinalRow {
    strokes: usize,
    /// Pen-up to final published, of those published.
    to_final: Vec<f64>,
    /// Over 100 ms or never published.
    late: usize,
    /// Unmade at least once, for room and lost; refused for the edge budget and other; not
    /// published before its stroke committed; no final seen.
    unmade: [usize; 2],
    refused: [usize; 2],
    gone: usize,
    none: usize,
    stored: Vec<f64>,
    tail: Vec<f64>,
    frames: usize,
    stopped: Option<String>,
    /// #328 PR 3b2a: unmade for room by why (first tries; retries apart), waits and skips per
    /// stroke, the wait times, the finals dropped due, the pinned bytes per frame after pen-up,
    /// and each unmade record.
    why: [usize; UnmadeWhy::COUNT],
    retries: usize,
    waits: Vec<f64>,
    skips: Vec<f64>,
    waited: Vec<f64>,
    dropped: u64,
    pinned: Vec<f64>,
    /// Each unmade record, with the stroke it was drained in (1 the row's first), whether it is
    /// that stroke's own final, and that stroke's pauses.
    records: Vec<(usize, bool, u64, UnmadeRecord)>,
    /// #592: unmade for room by the target's look at the take (first tries), in [`LOOKS`]'s
    /// order; the open land's pauses per stroke; the strokes unmade for room with a pause and
    /// without; the target's look at pen-down, in [`DOWN_LOOKS`]'s order; the pinned KiB and
    /// pinned strokes after each pen-down frame, and the frames with the open edge pinned; and
    /// each stroke in order: how its final ended, its pauses and its look at pen-down.
    looks: [usize; LOOKS.len()],
    pauses: Vec<f64>,
    unmade_paused: [usize; 2],
    down_looks: [usize; DOWN_LOOKS.len()],
    down_pinned: Vec<f64>,
    down_strokes: Vec<f64>,
    down_edge: usize,
    pin_ms: Vec<f64>,
    sequence: Vec<String>,
    /// The reasons of the refused target looks and water lines its strokes met, and how often.
    refusals: std::collections::BTreeMap<String, usize>,
    /// #592 step 2: warm looks taken, looks that did not fit beside a final, and the frames'
    /// times from pen-down until drawn, the pen-up frames apart.
    warm_looks: u64,
    unfit_beside_finals: u64,
    frame_ms: Vec<f64>,
    pen_up_ms: Vec<f64>,
}

/// The target's look at a take (#592), in the order of the look table's columns.
const LOOKS: [LookAtTake; 10] = [
    LookAtTake::Handed,
    LookAtTake::NoObject,
    LookAtTake::Missing,
    LookAtTake::Evicted,
    LookAtTake::OtherRevision,
    LookAtTake::OtherBrushes,
    LookAtTake::Smooth,
    LookAtTake::OtherLod,
    LookAtTake::Refused,
    LookAtTake::Other,
];

/// The target's look at pen-down (`Session::look_state`; `None`: no target), in the order of the
/// look table's columns, with the letter each stroke's entry uses.
const DOWN_LOOKS: [(Option<LookState>, char); 6] = [
    (Some(LookState::Ready), 'r'),
    (Some(LookState::WithoutWaterLine), 'w'),
    (Some(LookState::Stale), 's'),
    (Some(LookState::Pending), 'p'),
    (Some(LookState::Evicted), 'e'),
    (None, 'n'),
];

impl FinalRow {
    fn add(&mut self, s: &Stroke) {
        self.strokes += 1;
        if let Some(why) = &s.stuck {
            self.stopped.get_or_insert_with(|| format!("stopped after {} strokes: {why}", self.strokes));
        }
        if let Some(t) = s.to_final {
            self.to_final.push(t);
        }
        self.late += usize::from(s.seen && s.to_final.is_none_or(|t| t > 100.0));
        for k in 0..2 {
            self.unmade[k] += usize::from(s.unmade[k]);
        }
        match s.end {
            Some(FinalEnd::Refused(FinalRefused::EdgeBudget)) => self.refused[0] += 1,
            Some(FinalEnd::Refused(_)) => self.refused[1] += 1,
            Some(FinalEnd::Gone) => self.gone += 1,
            None => self.none += 1,
            _ => {}
        }
        if let Some(t) = s.to_stored {
            self.stored.push(t);
        }
        self.tail.extend(&s.tail_batches);
        self.warm_looks += s.warm_looks;
        self.unfit_beside_finals += s.unfit_beside_finals;
        self.frame_ms.extend(&s.frames);
        self.pen_up_ms.push(s.pen_up);
        self.frames += s.all_frames;
        for rec in &s.records {
            if rec.retry {
                self.retries += 1;
            } else {
                self.why[rec.why.index()] += 1;
            }
        }
        let ordinal = self.strokes;
        self.records.extend(s.records.iter().map(|r| (ordinal, Some(r.tx) == s.tx, s.pauses, *r)));
        for rec in s.records.iter().filter(|r| !r.retry) {
            if let Some(k) = LOOKS.iter().position(|l| *l == rec.look) {
                self.looks[k] += 1;
            }
        }
        self.pauses.push(s.pauses as f64);
        if s.unmade[0] {
            self.unmade_paused[usize::from(s.pauses == 0)] += 1;
        }
        let down = DOWN_LOOKS.iter().position(|(l, _)| *l == s.down_look).unwrap_or(DOWN_LOOKS.len() - 1);
        self.down_looks[down] += 1;
        for &(bytes, strokes, edge) in &s.down_pins {
            self.down_pinned.push(bytes as f64 / 1024.0);
            self.down_strokes.push(strokes as f64);
            self.down_edge += usize::from(edge);
        }
        let end = match s.end {
            Some(FinalEnd::Published) => 'P',
            Some(FinalEnd::Unmade(FinalUnmade::Room)) => 'R',
            Some(FinalEnd::Unmade(FinalUnmade::Lost)) => 'L',
            Some(FinalEnd::Refused(_)) => 'F',
            Some(FinalEnd::Gone) => 'G',
            None => '-',
        };
        self.pin_ms.extend(&s.pin_ms);
        let letter = if s.down_refused { 'x' } else { DOWN_LOOKS[down].1 };
        // Unmade for room on the way to another end.
        let was = if s.unmade[0] && s.end != Some(FinalEnd::Unmade(FinalUnmade::Room)) { "*" } else { "" };
        self.sequence.push(format!("{end}{was}{}{letter}", s.pauses));
        for why in &s.refusals {
            *self.refusals.entry(why.clone()).or_default() += 1;
        }
        self.waits.push(s.waits as f64);
        self.skips.push(s.skips as f64);
        self.waited.extend(s.waited);
        self.dropped += s.dropped;
        self.pinned.extend(s.pinned.iter().map(|&b| b as f64 / 1024.0));
    }

    /// The 3b2a row: unmade for room by why, the waits, skips, pins and drops.
    fn why_row(&self, kind: &str, size: usize, vertices: usize, style: Style, zoom: Zoom, cap: u64) -> String {
        let why = self.why.iter().map(usize::to_string).collect::<Vec<_>>().join(" / ");
        let max = |v: &[f64]| v.iter().copied().fold(0.0, f64::max);
        format!(
            "| {kind} | {size} ({vertices} v) | {} | {} | {} | {why} | {} | {:.0} / {:.0} | {} | {:.0} / {:.0} | {} | {} | {:.0} / {:.0} / {} |\n",
            style.name(),
            zoom.name(),
            self.strokes,
            self.retries,
            self.waits.iter().sum::<f64>(),
            max(&self.waits),
            spread(&self.waited),
            self.skips.iter().sum::<f64>(),
            max(&self.skips),
            self.dropped,
            spread(&self.pinned),
            pct(&self.pinned, 0.95),
            max(&self.pinned),
            cap / 1024,
        )
    }

    /// Each unmade record of the row, one line each.
    fn record_rows(&self, kind: &str, size: usize, style: Style) -> String {
        self.records
            .iter()
            .map(|(stroke, own, pauses, r)| {
                format!(
                    "| {kind} | {size} | {} | {stroke} | {own} | {pauses} | {:?} | {:?} | {} | {} | {} | {} | {} | {} | {} |\n",
                    style.name(),
                    r.look,
                    r.why,
                    r.retry,
                    r.had_worker,
                    r.need / 1024,
                    r.free / 1024,
                    r.allowance / 1024,
                    r.mandatory / 1024,
                    r.pinned / 1024,
                )
            })
            .collect()
    }

    /// The #592 step 2 row: the warm looks, and what the strokes' frames took.
    fn warm_row(&self, kind: &str, wet: bool, size: usize, style: Style, zoom: Zoom) -> String {
        format!(
            "| {kind} | {} | {size} | {} | {} | {} | {} | {} | {} | {} |\n",
            if wet { "on" } else { "off (3a)" },
            style.name(),
            zoom.name(),
            self.strokes,
            self.unfit_beside_finals,
            self.warm_looks,
            spread(&self.frame_ms),
            spread(&self.pen_up_ms),
        )
    }

    /// The #592 row: unmade for room by the target's look at the take, the open land's pauses,
    /// the look at pen-down, the pins during pen-down frames, and each stroke in order.
    /// The reasons of the refused looks and water lines the row's strokes met, one line each.
    fn refusal_rows(&self, kind: &str, size: usize, style: Style) -> String {
        self.refusals.iter().map(|(why, n)| format!("| {kind} | {size} | {} | {n} | {} |\n", style.name(), why.replace('|', "/"))).collect()
    }

    fn look_row(&self, kind: &str, size: usize, vertices: usize, style: Style, zoom: Zoom) -> String {
        let join = |v: &[usize]| v.iter().map(usize::to_string).collect::<Vec<_>>().join(" / ");
        let max = |v: &[f64]| v.iter().copied().fold(0.0, f64::max);
        format!(
            "| {kind} | {size} ({vertices} v) | {} | {} | {} | {} | {:.0} / {:.0} / {} | {} / {} | {} | {} | {:.0} / {:.0} | {} / {} | {} | {} |\n",
            style.name(),
            zoom.name(),
            self.strokes,
            join(&self.looks),
            self.pauses.iter().sum::<f64>(),
            max(&self.pauses),
            self.pauses.iter().filter(|&&p| p > 0.0).count(),
            self.unmade_paused[0],
            self.unmade_paused[1],
            join(&self.down_looks),
            spread(&self.down_pinned),
            pct(&self.down_strokes, 0.5),
            max(&self.down_strokes),
            self.down_edge,
            self.down_pinned.len(),
            spread(&self.pin_ms),
            self.sequence.join(" "),
        )
    }

    fn row(&self, kind: &str, wet: bool, size: usize, vertices: usize, style: Style, zoom: Zoom) -> String {
        let busy = self.tail.iter().fold(0.0, |t, ms| t + ms);
        format!(
            "| {kind} | {} | {size} ({vertices} v) | {} | {} | {} | {} | {} | {} | {} / {} | {} / {} | {} | {} | {} | {} | {:.2} |\n",
            if wet { "on" } else { "off (3a)" },
            style.name(),
            zoom.name(),
            self.strokes,
            self.to_final.len(),
            spread(&self.to_final),
            self.late,
            self.unmade[0],
            self.unmade[1],
            self.refused[0],
            self.refused[1],
            self.gone,
            self.none,
            spread(&self.stored),
            spread(&self.tail),
            if self.frames == 0 { 0.0 } else { busy / self.frames as f64 },
        ) + &self.stopped.as_ref().map(|w| format!("| ↳ {w} |\n")).unwrap_or_default()
    }
}

const WHY_HEAD: &str = "| kind | coast | style | zoom | strokes | unmade room by why (whole next / no worker, no handed edge / worker, no edge / edge not applicable / local did not fit / edge evicted / built not local) | retries unmade again | final waits (sum / max per stroke) | wait to end ms p50 / p95 / max (n) | open revisions skipped (sum / max per stroke) | finals dropped due | pinned KiB per frame after pen-up p50 / p95 / max (n) | pinned KiB p95 / max / derived cap KiB |\n|---|---|---|---|---|---|---|---|---|---|---|---|---|\n";

const RECORD_HEAD: &str = "| kind | coast | style | stroke drained in | that stroke's own final | that stroke's pauses | target look at take | why | retry | had worker | need KiB | free KiB | allowance KiB | mandatory KiB | pinned KiB |\n|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|\n";

const LOOK_HEAD: &str = "| kind | coast | style | zoom | strokes | unmade room by target look at take, first tries (handed / no object / missing / evicted / other revision / other brushes / smooth / other LOD / refused / other) | open-land pauses (sum / max per stroke / strokes with any) | strokes unmade for room with a pause / without | target look at pen-down (ready / without its water line / stale / pending / evicted / none) | pinned KiB per pen-down frame p50 / p95 / max (n), read after each pen-down frame's editor step inside its 16.7 ms pacing (`--pen-down-pins`) | pinned strokes per pen-down frame p50 / max | pen-down frames with the open edge pinned / all | reading the pins ms per pen-down frame p50 / p95 / max (n) | each stroke in order: how its final ended (P published, R unmade room, L lost, F refused, G committed first, - none; * unmade for room before that end), its open-land pauses, its target's look at pen-down (r ready, x ready but refused, w without its water line, s stale, p pending, e evicted, n none) |\n|---|---|---|---|---|---|---|---|---|---|---|---|---|---|\n";

const WARM_HEAD: &str = "| kind | wet tails | coast | style | zoom | strokes | looks that did not fit beside a final about to commit | warm looks taken | frame ms p50 / p95 / max (n), pen-up frames apart | pen-up frame ms |\n|---|---|---|---|---|---|---|---|---|---|\n";

const FINALS_HEAD: &str = "| kind | wet tails | coast | style | zoom | strokes | finals published | pen-up to final ms p50 / p95 / max (n) | late (over 100 ms or never) | unmade room / lost | refused edge budget / other | committed before its final | no final seen | pen-up to stored result ms | tail lane batch ms | tail lane ms per frame |\n|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|\n";

// ---- the scenarios --------------------------------------------------------------------------

struct Tables {
    cold: String,
    strokes: String,
    pressure: String,
    finals: String,
    /// #328 PR 3b2a: the finals' reasons, waits and pins (wet tails on), and each unmade record.
    why: String,
    records: String,
    /// #592: the unmade finals by look state, the pauses and the pen-down pins (wet tails on).
    looks: String,
    refusals: String,
    /// #592 step 2: the warm looks and the strokes' frames, wet tails off and on.
    warm: String,
    /// #328 3c-1: what each part of a frame takes.
    cost: cost::Sheet,
    device: String,
}

/// Paints `list` with wet tails `wet` (each `short`, or each on an evicted look with `cold`), the
/// first `warm` discarded; their finals.
fn final_strokes(
    r: &mut Run,
    list: &[fantasymapcraft_testkit::conformance::corpus::Gesture],
    warm: usize,
    short: bool,
    cold: bool,
) -> Result<FinalRow, String> {
    let mut row = FinalRow::default();
    for (i, g) in list.iter().enumerate() {
        if cold {
            let target = r.h.state().session().map().and_then(|m| fantasymapcraft_ui_egui::canvas::brush::land_target(m, None));
            if let Some(id) = target {
                r.h.state_mut().evict_look(id);
            }
        }
        let s = paint(r, g, STEADY_GAP_MS, true, WAIT_S, short)?;
        if i >= warm || s.stuck.is_some() {
            row.add(&s);
        }
        if s.stuck.is_some() {
            break;
        }
    }
    Ok(row)
}

/// Finals: each kind of stroke with wet tails off (3a) and on (see the [module](self) docs).
fn finals(a: &Args, bench: &Bench, t: &mut Tables, fs: &MemFs, size: usize, world: &World, (style, zoom): (Style, Zoom)) -> Result<(), String> {
    let vertices = world.vertices();
    let name = &format!("coast-{size}.fmap");
    for wet in [false, true] {
        eprintln!("{size} {} {}: finals, wet tails {wet}", style.name(), zoom.name());
        let (mut r, ..) = open(fs, bench, MemoryLimits::default(), name, zoom, world)?;
        r.h.state_mut().set_wet_tails_override(Some(wet));
        r.h.state_mut().time_engine_lanes();
        (r.diag, r.down_pins) = (wet, wet && a.pen_down_pins);
        let list = strokes_in_view(&r, world, a.warm + 3 * a.timed);
        let n = (a.warm + a.timed).min(list.len());
        let (warm, rest) = list.split_at(n);
        let (short, rest) = rest.split_at(a.timed.min(rest.len()));
        let cold = &rest[..a.timed.min(rest.len())];
        let cap = MemoryLimits::default().derived_cap;
        for (kind, list, warm, short, cold) in [("warm", warm, a.warm, false, false), ("short", short, 0, true, false), ("cold look", cold, 0, false, true)] {
            let row = final_strokes(&mut r, list, warm, short, cold)?;
            t.finals.push_str(&row.row(kind, wet, size, vertices, style, zoom));
            t.warm.push_str(&row.warm_row(kind, wet, size, style, zoom));
            if wet {
                t.why.push_str(&row.why_row(kind, size, vertices, style, zoom, cap));
                t.records.push_str(&row.record_rows(kind, size, style));
                t.looks.push_str(&row.look_row(kind, size, vertices, style, zoom));
                t.refusals.push_str(&row.refusal_rows(kind, size, style));
            }
        }
    }
    if style == Style::Untipped {
        for wet in [false, true] {
            eprintln!("{size} {} {}: first rough strokes, wet tails {wet}", style.name(), zoom.name());
            let mut row = FinalRow::default();
            for k in 0..a.first {
                let (mut r, ..) = open(fs, bench, MemoryLimits::default(), name, zoom, world)?;
                r.h.state_mut().set_wet_tails_override(Some(wet));
                r.h.state_mut().time_engine_lanes();
                (r.diag, r.down_pins) = (wet, wet && a.pen_down_pins);
                let list = strokes_in_view(&r, world, k + 1);
                let Some(g) = list.get(k) else { break };
                let s = paint(&mut r, g, STEADY_GAP_MS, true, WAIT_S, false)?;
                row.add(&s);
                if s.stuck.is_some() {
                    break;
                }
            }
            t.finals.push_str(&row.row("first rough", wet, size, vertices, style, zoom));
            t.warm.push_str(&row.warm_row("first rough", wet, size, style, zoom));
            if wet {
                t.why.push_str(&row.why_row("first rough", size, vertices, style, zoom, MemoryLimits::default().derived_cap));
                t.records.push_str(&row.record_rows("first rough", size, style));
                t.looks.push_str(&row.look_row("first rough", size, vertices, style, zoom));
                t.refusals.push_str(&row.refusal_rows("first rough", size, style));
            }
        }
    }
    Ok(())
}

/// The strokes of `world` that lie inside the canvas as `r` shows it now (30 px in, clear of the
/// navigator), in the window's order: at most `count`.
fn strokes_in_view(r: &Run, world: &World, count: usize) -> Vec<fantasymapcraft_testkit::conformance::corpus::Gesture> {
    let rect = r.h.state().canvas_rect().shrink(30.0);
    let nav = 160.0 + 40.0;
    let inside = |p: Pos2| rect.contains(p) && !(p.x > rect.max.x - nav && p.y > rect.max.y - nav);
    land::window(world, Place::Window, count * 40 + 40, 0xe14)
        .into_iter()
        .map(|s| s.gesture)
        .filter(|g| g.samples.iter().all(|s| inside(r.h.state().screen_of([s.x, s.y]))))
        .take(count)
        .collect()
}

/// Opens `name` in a new editor, to the first drawn view (fit), then at `zoom`: the editor and the
/// times taken (open to drawn, zoom to drawn), with the frames of the open.
fn open(fs: &MemFs, bench: &Bench, memory: MemoryLimits, name: &str, zoom: Zoom, world: &World) -> Result<(Run, f64, Option<f64>, Vec<f64>), String> {
    open_rotating(fs, bench, memory, name, (zoom, Some(world)), None)
}

/// [`open`], the map's journal rotated every `rotate` records (`None`: as in the app).
fn open_rotating(
    fs: &MemFs,
    bench: &Bench,
    memory: MemoryLimits,
    name: &str,
    (zoom, world): (Zoom, Option<&World>),
    rotate: Option<u64>,
) -> Result<(Run, f64, Option<f64>, Vec<f64>), String> {
    let clock = Arc::new(SystemClock::new());
    let frame = FrameTime::default();
    let h = editor(fs, bench, memory, clock.clone(), frame.clone())?;
    let mut r =
        Run { h, clock, frame, high: 0, trace: None, diag: false, down_pins: false, sampling: false, pin_samples: Vec::new(), cost: None, resting: false };
    r.h.state_mut().set_rotate_records(rotate);
    r.step();
    let start = r.now();
    r.h.state_mut().open_path(name);
    let mut frames = Vec::new();
    let mut uploads = Vec::new();
    loop {
        frames.push(r.step());
        if r.h.state().session().map().is_some() && r.h.state().canvas_drawn().is_ok() && r.h.state().canvas_tiles() > 0 {
            break;
        }
        if r.now() - start > WAIT_S * 1000.0 {
            return Err(format!("the map was not opened and drawn within {WAIT_S} s: {:?} {:?}", r.h.state().said(), r.h.state().canvas_drawn()));
        }
    }
    let opened = r.now() - start;
    if r.h.state().session().is_durable() != (bench.recovery != Recovery::None) {
        return Err(format!("the map did not get its recovery folder: {:?}", r.h.state().said()));
    }
    let zoomed = match zoom {
        Zoom::Fit => None,
        Zoom::Drawing => {
            let t = world.and_then(|w| w.tiles.first()).ok_or("no tile")?;
            let centre = [
                t.origin.x as f64 / fantasymapcraft_base::QUANTA_PER_MU as f64 + LARGE.tile.width.0 / 2.0,
                t.origin.y as f64 / fantasymapcraft_base::QUANTA_PER_MU as f64 + LARGE.tile.height.0 / 2.0,
            ];
            let start = r.now();
            r.h.state_mut().canvas_look_at(Some((centre, 1.0 / DRAWING_MU_PER_PX)));
            r.step();
            Some(r.until_drawn(start, &mut Vec::new(), &mut uploads)?)
        }
    };
    let _ = r.h.state_mut().take_settle_times();
    Ok((r, opened, zoomed, frames))
}

/// Paints `strokes` `gap_ms` apart, the first `warm` discarded; what the timed ones gave.
fn strokes(
    r: &mut Run,
    strokes: &[fantasymapcraft_testkit::conformance::corpus::Gesture],
    warm: usize,
    gap_ms: f64,
    wait: bool,
    limit_s: f64,
) -> Result<Pooled, String> {
    let mut pooled = Pooled::default();
    for (i, g) in strokes.iter().enumerate() {
        let gap = if i < warm { STEADY_GAP_MS } else { gap_ms };
        let s = paint(r, g, gap, wait || i < warm, limit_s, false)?;
        let settles = r.h.state_mut().take_settle_times();
        if i >= warm || s.stuck.is_some() {
            pooled.add(&s, &settles);
        }
        if s.stuck.is_some() {
            break;
        }
    }
    Ok(pooled)
}

/// Rapid: after the warm strokes, every stroke 100 ms after the last one's pen-up; then frames
/// until drawn, timed from the first rapid stroke's pen-down.
fn rapid(r: &mut Run, list: &[fantasymapcraft_testkit::conformance::corpus::Gesture], warm: usize) -> Result<(Pooled, f64), String> {
    let (warmers, fast) = list.split_at(warm.min(list.len()));
    let warmed = strokes(r, warmers, warmers.len(), STEADY_GAP_MS, true, WAIT_S)?;
    if warmed.stopped.is_some() {
        return Ok((warmed, f64::NAN));
    }
    let start = r.now();
    let mut pooled = strokes(r, fast, 0, RAPID_GAP_MS, false, WAIT_S)?;
    let mut frames = Vec::new();
    let mut uploads = Vec::new();
    let all = match r.until_drawn(start, &mut frames, &mut uploads) {
        Ok(t) => t,
        Err(why) => {
            pooled.stopped.get_or_insert(why);
            f64::NAN
        }
    };
    pooled.frames.extend(frames);
    pooled.uploads.extend(uploads.iter().map(|&u| u as f64));
    for [w, c] in r.h.state_mut().take_settle_times() {
        pooled.work.push(w);
        pooled.commit.push(c);
    }
    Ok((pooled, all))
}

fn config(a: &Args, bench: &Bench, t: &mut Tables, size: usize, world: &World, style: Style) -> Result<(), String> {
    let fs = MemFs::new();
    let name = format!("coast-{size}.fmap");
    eprintln!("{size} {}: saving the map", style.name());
    plant_map(&fs, &name, Some(world), style)?;
    let vertices = world.vertices();
    for &zoom in &a.zooms {
        eprintln!("{size} {} {}: cold start", style.name(), zoom.name());
        let (mut r, opened, zoomed, frames) = open(&fs, bench, MemoryLimits::default(), &name, zoom, world)?;
        if t.device.is_empty() {
            t.device = r.h.state().canvas_route().sentence(false);
        }
        if a.cold {
            t.cold.push_str(&format!(
                "| {size} ({vertices} v) | {} | {} | {opened:.0} | {} | {} | {} | {} |\n",
                style.name(),
                zoom.name(),
                frames.len(),
                spread(&frames),
                zoomed.map_or("–".to_owned(), |z| format!("{z:.0}")),
                mib(r.high),
            ));
        }
        let brush = r.h.state().brush_width().unwrap_or(0.0);
        let total = a.warm + a.timed.max(a.rapid_count);
        let list = strokes_in_view(&r, world, total);
        if list.len() < total {
            eprintln!("only {} of {total} strokes lie inside the canvas at {} zoom", list.len(), zoom.name());
        }
        let mut need = 0;
        if a.steady || a.pressure {
            eprintln!("{size} {} {}: steady", style.name(), zoom.name());
            let n = (a.warm + a.timed).min(list.len());
            r.trace = (a.trace == Some(size)).then(|| (format!("{size} {} {} steady", style.name(), zoom.name()), 0));
            let pooled = strokes(&mut r, &list[..n], a.warm, STEADY_GAP_MS, true, WAIT_S)?;
            r.trace = None;
            let brush = r.h.state().brush_width().unwrap_or(brush);
            need = r.high;
            if a.steady {
                t.strokes.push_str(&pooled.row("steady", size, vertices, style, zoom, brush));
            }
        }
        drop(r);
        if a.finals {
            finals(a, bench, t, &fs, size, world, (style, zoom))?;
        }
        if a.cost {
            cost::run(a, bench, &mut t.cost, &fs, (&name, size, world), (style, zoom))?;
        }
        if a.rapid {
            eprintln!("{size} {} {}: rapid", style.name(), zoom.name());
            let (mut r, ..) = open(&fs, bench, MemoryLimits::default(), &name, zoom, world)?;
            let n = (a.warm + a.rapid_count).min(list.len());
            r.trace = (a.trace == Some(size)).then(|| (format!("{size} {} {} rapid", style.name(), zoom.name()), 0));
            let (pooled, all) = rapid(&mut r, &list[..n], a.warm)?;
            let brush = r.h.state().brush_width().unwrap_or(brush);
            let mut row = pooled.row("rapid", size, vertices, style, zoom, brush);
            row.insert_str(row.len() - 1, &format!(" first pen-down to all drawn {all:.0} ms |"));
            t.strokes.push_str(&row);
        }
        if a.pressure {
            eprintln!("{size} {} {}: pressure", style.name(), zoom.name());
            let budget = (need / 4).max(1);
            let d = MemoryLimits::default();
            let memory = MemoryLimits { budget, history_cap: d.history_cap.min(budget), derived_cap: d.derived_cap.min(budget), ..d };
            match open(&fs, bench, memory, &name, zoom, world) {
                Ok((mut r, ..)) => {
                    let n = (a.warm + a.timed).min(list.len());
                    let pooled = strokes(&mut r, &list[..n], a.warm, STEADY_GAP_MS, true, PRESSURE_WAIT_S)?;
                    t.pressure.push_str(&format!(
                        "| {size} ({vertices} v) | {} | {} | {} | {} | {} | {} of {} | {} | {} |\n",
                        style.name(),
                        zoom.name(),
                        mib(need),
                        mib(budget),
                        mib(r.high),
                        pooled.refused,
                        pooled.strokes,
                        spread(&pooled.frames),
                        spread(&pooled.drawn),
                    ));
                    if let Some(why) = &pooled.stopped {
                        t.pressure.push_str(&format!("| ↳ {why} |\n"));
                    }
                }
                Err(e) => t.pressure.push_str(&format!(
                    "| {size} ({vertices} v) | {} | {} | {} | {} | – | not opened: {e} | | |\n",
                    style.name(),
                    zoom.name(),
                    mib(need),
                    mib(budget)
                )),
            }
        }
    }
    Ok(())
}

/// The stroke that makes a new object: the first Land stroke on a map without land (on a map with
/// land every Land stroke paints into its newest region, `canvas::brush::land_target`).
fn new_object(bench: &Bench, world: &World) -> Result<String, String> {
    let fs = MemFs::new();
    plant_map(&fs, "empty.fmap", None, Style::Untipped)?;
    let (mut r, ..) = open(&fs, bench, MemoryLimits::default(), "empty.fmap", Zoom::Drawing, world)?;
    let list = strokes_in_view(&r, world, 4);
    let g = list.iter().find(|g| g.mode == Mode::Add).ok_or("no Add stroke in view")?;
    let s = paint(&mut r, g, STEADY_GAP_MS, true, WAIT_S, false)?;
    let settles = r.h.state_mut().take_settle_times();
    let commit: Vec<f64> = settles.iter().map(|[_, c]| *c).collect();
    let work: Vec<f64> = settles.iter().map(|[w, _]| *w).collect();
    Ok(format!(
        "| a Land stroke that makes a new object (empty map) | {} | {} | {} | {} |\n",
        spread(&commit),
        spread(&work),
        s.drawn.map_or("–".to_owned(), |d| format!("{d:.0}")),
        r.h.state().session().map().map_or(0, |m| m.layer(CoreKind::WorldLand).map_or(0, |l| l.nodes.iter().map(|n| n.objects().len()).sum::<usize>())),
    ))
}

fn main() -> Result<(), String> {
    let a = args()?;
    let mut bench = Bench::new(Gpu::headless(AdapterChoice::Any).map_err(|e| format!("no GPU adapter: {e}"))?, a.recovery.clone())?;
    let measured = measure(&a, &mut bench);
    // Whatever the measuring came to; what stays behind is said beside the sheet too.
    let removed = bench.root.take().map_or(Ok(()), TempFolder::remove).map_err(|why| format!("the recovery folders were not removed: {why}"));
    if let Err(why) = &removed {
        println!("\n**Left behind:** {why}");
    }
    measured.and(removed)
}

/// Every scenario asked for, and the sheet.
fn measure(a: &Args, bench: &mut Bench) -> Result<(), String> {
    if a.edits {
        edits::measure(a, bench)?;
        if !(a.symbols || a.sheet || a.ground || a.battle || a.cold || a.steady || a.rapid || a.pressure || a.finals || a.cost) {
            return Ok(());
        }
    }
    if a.symbols {
        symbols::measure(a, bench)?;
        if !(a.sheet || a.ground || a.battle || a.cold || a.steady || a.rapid || a.pressure || a.finals || a.cost) {
            return Ok(());
        }
    }
    if a.sheet {
        sheet::measure(a, bench)?;
        bench.on_gpu = true;
        if !(a.ground || a.battle || a.cold || a.steady || a.rapid || a.pressure || a.finals || a.cost) {
            return Ok(());
        }
    }
    if a.ground {
        ground::measure(a, bench)?;
        bench.on_gpu = true;
        if !(a.battle || a.cold || a.steady || a.rapid || a.pressure || a.finals || a.cost) {
            return Ok(());
        }
    }
    if a.battle {
        battle::measure(a, bench)?;
        if !(a.cold || a.steady || a.rapid || a.pressure || a.finals || a.cost) {
            return Ok(());
        }
    }
    let mut t = Tables {
        cold: String::new(),
        strokes: String::new(),
        pressure: String::new(),
        finals: String::new(),
        why: String::new(),
        records: String::new(),
        looks: String::new(),
        refusals: String::new(),
        warm: String::new(),
        cost: cost::Sheet::default(),
        device: String::new(),
    };
    let mut first_world = None;
    for &size in &a.sizes {
        eprintln!("generating the large World at {size} vertices");
        let world = LARGE.world(size, &Limits::default())?;
        for &style in &a.styles {
            config(a, bench, &mut t, size, &world, style)?;
        }
        first_world.get_or_insert(world);
    }
    let new_object = match (&first_world, a.steady) {
        (Some(w), true) => new_object(bench, w)?,
        _ => String::new(),
    };
    println!("# Canvas budgets (#328 plan §3)\n");
    println!(
        "{}; viewport {}×{} logical px at scale 1; frames paced at 60 Hz; profile release-checked; {}.\n",
        t.device,
        VIEWPORT.x,
        VIEWPORT.y,
        a.recovery.name()
    );
    if a.cost {
        println!("{}", t.cost.page(a.rotate_records));
    }
    if a.cold {
        println!(
            "## Cold start\n\n| coast | style | zoom | open to first drawn view ms (fit) | frames | frame ms p50 / p95 / max (n) | drawing zoom: look-at to drawn ms | ledger high-water MiB |\n|---|---|---|---|---|---|---|---|\n{}",
            t.cold
        );
    }
    if a.steady || a.rapid {
        println!("## Steady and rapid\n\n{STROKE_HEAD}{}", t.strokes);
        if !new_object.is_empty() {
            println!(
                "| stroke | `commit_ready` ms | engine work on the frame ms | seal to drawn ms | land objects after |\n|---|---|---|---|---|\n{new_object}"
            );
        }
        println!(
            "| not measured yet | until |\n|---|---|\n| tail lag (newest fed revision minus displayed) | PR 3 (engine work off the frame) and PR 5 (the wet land) |\n| edge and set publication after commit | PR 4 (edge and consequence lanes) |\n"
        );
    }
    if a.finals {
        println!("## Finals (#328 PR 3b1)\n\n{FINALS_HEAD}{}", t.finals);
        println!("## Finals unmade, waiting and pinned (#328 PR 3b2a; wet tails on)\n\n{WHY_HEAD}{}", t.why);
        println!("## Looks warmed after a commit, and the strokes' frames (#592 step 2)\n\n{WARM_HEAD}{}", t.warm);
        println!("## Why finals are unmade: the target's look, pauses and pen-down pins (#592; wet tails on)\n\n{LOOK_HEAD}{}", t.looks);
        println!(
            "### Target looks refused, or without their water line, met at pen-down or the pen-up frame (#609)\n\n| kind | coast | style | strokes | reason |\n|---|---|---|---|---|\n{}",
            t.refusals
        );
        println!("### Each final unmade for room\n\n{RECORD_HEAD}{}", t.records);
    }
    if a.pressure {
        println!(
            "## Pressure (budget a quarter of steady's ledger high-water)\n\n| coast | style | zoom | steady high-water MiB | budget MiB | ledger high-water MiB | strokes refused | frame ms p50 / p95 / max (n) | seal to drawn ms |\n|---|---|---|---|---|---|---|---|---|\n{}",
            t.pressure
        );
        println!(
            "| not measured yet | until |\n|---|---|\n| derivations per key against visits (the churn rule) | PR 4 (the ledger's lanes) |\n| process peak | taken outside with `/usr/bin/time -v`, one scenario a run |\n"
        );
    }
    Ok(())
}
