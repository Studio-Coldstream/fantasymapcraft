//! The editor's state and what it does: the session over `engine`, the transactions it admitted
//! and has not committed yet, the open map's file and recovery folder, sheets and announcements.
//! Every change to the map's content goes through a registered command (AGENTS.md rule 14). The
//! file lifecycle (new session, open, attach, save, recover, close) calls the session's own APIs,
//! as the CLI does for the same steps (`new --out`, `run --map`, `recover`); the panels in
//! [`crate::panels`] only call the methods here.
//!
//! Settling (commits, their journal writes) runs on the frame, synchronously: small for P0c maps.
//! The scheduler's work (strokes' tails and stored results, looks) runs on the engine's lanes,
//! threads of their own ([`engine`], #328 PR 3a): the frame only takes and finishes its batches. An edit shown as pending in History is not
//! saved until it commits, a frame later. Edits go only to the recovery folder; the map's `.fmap`
//! file is written only when the user saves (D170; Ctrl S and Retry on a worker from a snapshot
//! taken on the frame: `files`).

use std::collections::BTreeMap;
use std::sync::Arc;

use fantasymapcraft_base::io::{Authority as Files, IoRefusal, LockGuard, Name, OwnedDir};
use fantasymapcraft_base::{Clock, Explain, Message, WallClock};
use fantasymapcraft_derive::{CancelToken, NoProgress};
use fantasymapcraft_doc::{CoreKind, MapKind};
use fantasymapcraft_engine::LeftMap;
use fantasymapcraft_engine::settings::AppSettings;
use fantasymapcraft_engine::tools::history::{REDO_TO, UNDO_TO};
use fantasymapcraft_engine::{
    Admission, Authority, Call, Caller, DurableOptions, Lane, MemoryLimits, Outcome, Refusal, Registry, Session, Settled, Step, TxState, WorkBudget, looks,
};
use fantasymapcraft_format::Stamp;
#[cfg(any(unix, windows))]
use fantasymapcraft_platform::authority::{AppPrivate, SPENT_CLEARED, SPENT_SETTLED};
use fantasymapcraft_platform::settings::{LoadReport, SettingsStore};

/// Where maps are kept while they are edited (app-private storage, §4.2): one folder per map,
/// named by its id, and your maps folder beside them.
pub trait RecoveryFolders {
    /// The folder for the map named `name`, created if missing.
    fn folder(&self, name: &Name) -> Result<OwnedDir, IoRefusal>;
    /// The folders that hold a map a session left.
    fn recoverable(&self) -> Result<Vec<Name>, IoRefusal>;
    /// The folders that hold a map a session left, and those that cannot be looked into, for a host that can tell them apart.
    fn recovery_scan(&self) -> Result<fantasymapcraft_platform::RecoveryScan, IoRefusal> {
        self.recoverable().map(|maps| fantasymapcraft_platform::RecoveryScan { maps, unavailable: Vec::new() })
    }
    /// Removes folders that keep nothing any more at `now_ms` by the wall clock, a number at a time.
    fn clear_spent(&self, _now_ms: i64) {}
    /// Your maps folder, created if missing: where the Open and Save dialogs start and what the
    /// start screen's Your maps lists (D170).
    fn maps(&self) -> Result<MapsFolder, IoRefusal>;
    /// Desktop recent-list storage; absent for hosts without a start-screen history.
    fn recent_maps(&self) -> Result<Option<fantasymapcraft_platform::maps::RecentMaps>, IoRefusal> {
        Ok(None)
    }
    /// The app's settings, with what was wrong in their file; without one they hold while the app runs.
    fn settings(&self) -> (SettingsStore<AppSettings>, LoadReport) {
        settings::without_a_folder()
    }
    /// The folder of the arrangements a person keeps; `None` for a host that keeps none.
    fn arrangements(&self) -> Result<Option<OwnedDir>, IoRefusal> {
        Ok(None)
    }
    /// The folder of the packages a person added (`tools::shelf`); `None` for a host that keeps none.
    fn packs(&self) -> Result<Option<OwnedDir>, IoRefusal> {
        Ok(None)
    }
    /// Resolve local map paths in the platform, never through UI filesystem access.
    fn canonical_map_path(&self, path: &str) -> Result<String, IoRefusal> {
        fantasymapcraft_platform::maps::canonical_map_path(path)
    }
    /// Why edits are no longer kept for recovery, though the folders go on: a browser whose storage is full.
    fn stopped(&self) -> Option<IoRefusal> {
        None
    }
    /// Takes the lock of the recovery folder `name` without waiting, held until the guard is
    /// dropped: the lock is the ownership of that map and its file (R5 V3 §2). Refused with
    /// [`fantasymapcraft_base::io::RefusalKind::Locked`] while a session, in this window or
    /// another, holds it.
    fn lock(&self, name: &Name) -> Result<Box<dyn LockGuard>, IoRefusal> {
        self.folder(name)?.dir().try_lock(&Name::new(fantasymapcraft_engine::LOCK_NAME)?)
    }
}

/// Your maps folder: the folder, and where it is as the user sees it (the dialogs' start and Your
/// maps tooltips).
pub struct MapsFolder {
    pub dir: OwnedDir,
    pub shown: String,
}

#[cfg(any(unix, windows))]
impl RecoveryFolders for AppPrivate {
    fn arrangements(&self) -> Result<Option<OwnedDir>, IoRefusal> {
        AppPrivate::arrangements(self).map(Some)
    }

    fn packs(&self) -> Result<Option<OwnedDir>, IoRefusal> {
        AppPrivate::packs(self).map(Some)
    }

    fn recent_maps(&self) -> Result<Option<fantasymapcraft_platform::maps::RecentMaps>, IoRefusal> {
        AppPrivate::recent_maps(self).map(Some)
    }

    fn settings(&self) -> (SettingsStore<AppSettings>, LoadReport) {
        AppPrivate::settings(self)
    }

    fn folder(&self, name: &Name) -> Result<OwnedDir, IoRefusal> {
        self.recovery(name)
    }

    fn recoverable(&self) -> Result<Vec<Name>, IoRefusal> {
        AppPrivate::recoverable(self)
    }

    fn recovery_scan(&self) -> Result<fantasymapcraft_platform::RecoveryScan, IoRefusal> {
        AppPrivate::recovery_scan(self)
    }

    fn clear_spent(&self, now_ms: i64) {
        // Tidying only: what cannot be removed now is tried again at the next start.
        if let Ok(lock) = Name::new(fantasymapcraft_engine::LOCK_NAME) {
            let _ = AppPrivate::clear_spent(self, &lock, &|dir| fantasymapcraft_engine::folder_is_spent(dir, now_ms), SPENT_SETTLED, SPENT_CLEARED);
        }
    }

    fn maps(&self) -> Result<MapsFolder, IoRefusal> {
        // `AppPrivate::maps` makes the folder `maps` in the data folder.
        Ok(MapsFolder { dir: AppPrivate::maps(self)?, shown: self.path().join("maps").display().to_string() })
    }
}

/// A page in a browser keeps its recovery folders in the browser's storage; the maps themselves are downloads.
impl RecoveryFolders for fantasymapcraft_platform::kept::PageFolders {
    /// Beside the recovery folders: no map's id is this word. None once the browser stores nothing more: what is kept
    /// would be gone with the page.
    fn arrangements(&self) -> Result<Option<OwnedDir>, IoRefusal> {
        if let Some(why) = Self::stopped(self) {
            return Err(why);
        }
        Ok(Some(Self::folder(self, &Name::new("arrangements")?)))
    }

    fn folder(&self, name: &Name) -> Result<OwnedDir, IoRefusal> {
        Ok(Self::folder(self, name))
    }

    fn recoverable(&self) -> Result<Vec<Name>, IoRefusal> {
        Ok(Self::recoverable(self))
    }

    fn clear_spent(&self, now_ms: i64) {
        if let Ok(lock) = Name::new(fantasymapcraft_engine::LOCK_NAME) {
            Self::clear_spent(self, &lock, &|dir| fantasymapcraft_engine::folder_is_spent(dir, now_ms));
        }
    }

    fn stopped(&self) -> Option<IoRefusal> {
        Self::stopped(self)
    }

    fn maps(&self) -> Result<MapsFolder, IoRefusal> {
        Err(IoRefusal::new(fantasymapcraft_base::io::RefusalKind::NotFound, "a page has no folder of maps"))
    }
}
use serde_json::{Value, json};

use crate::canvas::Canvas;
use crate::canvas::brush::{Brush, Painting};
use crate::canvas::steps::{RoadClass, Steps, StepsKind};
use crate::i18n::{message, tr, trf, trn};
use crate::jobs::Job;
use crate::keys::Keys;
use fills::switched_off;

pub(crate) mod actions;
pub(crate) mod agents;
pub(crate) mod arrangements;
pub(crate) mod battle;
pub(crate) mod beside;
mod changed;
mod copy_out;
pub(crate) mod crop;
pub(crate) mod disk;
pub(crate) mod downloads;
pub(crate) mod draft;
mod engine;
mod export;
mod files;
mod fills;
mod held;
pub mod houses;
pub(crate) mod label;
mod measure;
mod names;
mod older;
pub(crate) mod packages;
pub(crate) mod parts;
pub(crate) mod preview;
pub(crate) mod propose;
mod recent;
mod settings;
pub(crate) mod shown;
pub(crate) mod size_samples;
pub(crate) mod sizes;
mod start;
pub(crate) mod step_told;
pub(crate) mod to_layer;
pub(crate) mod updates;
pub(crate) mod worked;

/// What a layer is called until it is given a name.
pub(crate) const NEW_LAYER: &str = "New layer";
mod zone;

pub use crate::panels::help::{Browser, HelpPage};
pub(crate) use actions::{Clipboard, Field, Lead, PropsForm, cores_of, holders};
pub use agents::Automation;
pub use copy_out::ClipboardWatch;
pub use downloads::{Downloads, FetchState, Listing, LookState, NoListing, NotFetched, Offer, Place, Wanted};
pub(crate) use files::TitleAction;
pub use files::largest_opened;
#[doc(hidden)]
pub use parts::{FramePart, FrameTimes};
pub use preview::PictureFacts;
pub(crate) use recent::ListedMap;
pub use settings::SystemTheme;
pub(crate) use start::{GroundColours, next_seed};
pub use start::{StartGenerated, StartLand, StartLook, StartPaper, StartRecipe};
pub use updates::{ByHand, Kept, LookFailed, MAPS_ARE_DRAFTS, NewVersion, NotInstalled, UpdateState, Updates, Way as UpdateWay};

/// Whether the editor runs in a page of a browser: no folder of maps, no window to close.
pub(crate) const IN_A_PAGE: bool = cfg!(target_arch = "wasm32");

/// What the editor needs from the window around it: the user's files, the app's recovery folders,
/// a clock and the file dialogs.
pub struct Host {
    /// The user's file authority: what the dialogs return is opened through it.
    pub files: Arc<dyn Files>,
    /// The app-private recovery folders; `None` edits in memory only, and the editor says so.
    pub app: Option<Box<dyn RecoveryFolders>>,
    pub clock: Arc<dyn WallClock>,
    /// The monotonic clock that stamps brush samples (input stage A); tests step it by hand.
    pub monotonic: Arc<dyn Clock>,
    /// 16 bytes that differ at every call, which new maps' ids and seeds are made of: the app's are
    /// `fantasymapcraft_platform::maps::session_nonce`; tests repeat a map by giving the same.
    pub nonce: Arc<dyn Fn() -> [u8; 16]>,
    /// The app's version, written into saved files.
    pub version: &'static str,
    pub dialogs: Box<dyn Dialogs>,
    /// The working-memory limits every map's session gets (§3.3).
    pub memory: MemoryLimits,
    /// The window's GPU, for the GPU canvas; `None` draws the canvas on the CPU and says so
    /// (OpenGL, or no adapter: D135).
    pub gpu: Option<crate::canvas::gpu::GpuHost>,
    /// The label faces every map's session gets, loaded once per process: the app's are
    /// `fantasymapcraft_tools::host_fonts()`; tests give stand-in faces. The canvas draws and hits
    /// labels in them.
    pub fonts: &'static fantasymapcraft_derive::Fonts,
}

/// What a file dialog came to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Choice {
    Chosen(String),
    Cancelled,
    /// The dialog failed, or what was chosen cannot be used (a path that is not Unicode): said
    /// to the user, never dropped in silence.
    Failed(String),
    /// The host cannot wait for the answer (a browser): it gives the file when the person has chosen one, by
    /// [`Editor::open_path`] or [`Editor::place_picture`].
    Later,
}

/// The file dialogs. `start` is the folder a map dialog opens in, your maps folder when the
/// editor has one.
pub trait Dialogs {
    fn open_map(&mut self, start: Option<&str>) -> Choice;
    fn save_map(&mut self, suggested: &str, start: Option<&str>) -> Choice;
    fn export_to(&mut self, format: ExportFormat, suggested: &str) -> Choice;
    /// A picture to lay on the map, a PNG or JPEG.
    fn open_picture(&mut self) -> Choice;
    /// A package of symbols, papers and looks to add (`.fmpack`); a host whose editor keeps none has no such dialog.
    fn open_package(&mut self) -> Choice {
        Choice::Cancelled
    }
    /// A folder of packages, to be looked at for what is in it; as [`Dialogs::open_package`].
    fn open_package_folder(&mut self) -> Choice {
        Choice::Cancelled
    }
    /// Whether a file written without an error is there. Not so in a browser, which takes a download and never tells whether
    /// the person kept it: then a save is said as what it is, and a map is not closed on the strength of one alone.
    fn written_is_kept(&self) -> bool {
        true
    }
}

/// The export formats the editor offers (JPG is not offered for now, decision D30).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExportFormat {
    Png,
    Svg,
    Pdf,
    /// The map on its sheet of paper as a 3D model (D99).
    Glb,
    /// A Battle map with its walls and doors for a virtual tabletop (R7 B9).
    Vtt,
}

impl ExportFormat {
    pub fn extension(self) -> &'static str {
        match self {
            ExportFormat::Png => "png",
            ExportFormat::Svg => "svg",
            ExportFormat::Pdf => "pdf",
            ExportFormat::Glb => "glb",
            ExportFormat::Vtt => "uvtt",
        }
    }

    /// Whether it can be made to a screen's or a sheet of paper's size: a 3D model has its map's, a tabletop's its grid's.
    pub(crate) fn takes_preset(self) -> bool {
        !matches!(self, ExportFormat::Glb | ExportFormat::Vtt)
    }

    pub(crate) fn tool(self) -> &'static str {
        match self {
            ExportFormat::Png => "export.png",
            ExportFormat::Svg => "export.svg",
            ExportFormat::Pdf => "export.pdf",
            ExportFormat::Glb => "export.glb",
            ExportFormat::Vtt => "export.vtt",
        }
    }
}

/// Whether a commit's notice describes the session, not an object or an edit: each commit brings
/// it again (the map not saved to disk), so a settlement says it once (#490).
fn session_notice(notice: &Message) -> bool {
    notice.key() == fantasymapcraft_engine::session::NOT_SAVED
}

/// Whether `tool` moves through History instead of adding to it.
pub(crate) fn moves_history(tool: &str) -> bool {
    matches!(tool, "history.undo" | "history.redo" | UNDO_TO | REDO_TO)
}

/// Whether two steps are parts of one: made for one request of an automation client, or in one run.
pub(crate) fn together(a: &Step, b: &Step) -> bool {
    match (&a.origin.request, a.origin.run) {
        (Some(request), _) => b.origin.request.as_ref() == Some(request),
        (None, Some(run)) => b.origin.run == Some(run),
        (None, None) => false,
    }
}

/// A transaction the editor admitted that has not settled yet: shown in History as pending.
#[derive(Clone, Debug)]
pub struct PendingEntry {
    pub tx: fantasymapcraft_base::TxId,
    pub tool: &'static str,
    pub title: &'static str,
    pub caller: Caller,
    /// The run it belongs to ([`Authority::for_run`]).
    pub(crate) run: Option<u64>,
    /// Frames it has been shown for: it commits on the frame after it was first shown, so the
    /// editor never blocks a frame on a commit and History always shows it pending once.
    pub(crate) shown: u8,
    /// What the editor said when it admitted the edit ([`Editor::say_edit`], [`Editor::warn_edit`])
    /// and whether as a warning: notices its commit brings are said after it, in the same
    /// message, instead of replacing it (#454, #490).
    pub(crate) said: Option<(String, bool)>,
}

/// The right sheet that is open (one at a time; it pushes the map).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Sheet {
    History,
    /// The looks the map can be drawn in (R4 K3).
    Look,
    Paper,
    /// The colours the map is drawn in, its own over the look's (#787).
    Palette,
    /// What the map measures, its scale bar and its frame (R5 EX3).
    Finish,
    /// The map's title on a panel (N-W-22).
    Title,
    /// Hexes or squares over a World map, to count a journey by (N-W-16).
    TravelGrid,
    /// The picture laid on the map to trace (R5 RI).
    Reference,
    /// The Generate tool's settings (R5 V8d).
    Generate,
    /// The Dress tool's settings (N-W-24).
    Dress,
    Export,
    /// The argument sheet of a command, generated from its schema.
    Command(&'static str),
    /// Every registered command.
    Commands,
    /// The selection's properties, or the tool's settings with nothing selected (U3, R5 V2f).
    Properties,
    /// The map's layer tree (R5 V3e, 03b §13).
    Layers,
    /// Loaded symbols by slot, to arm and place on the canvas (D166 J3, V5).
    Symbols,
    /// The keys there are, and what they do.
    Shortcuts,
    /// Groups of things kept to place again (N-B-08).
    Arrangements,
}

/// What to do once the open map is closed.
#[derive(Clone, Debug, PartialEq)]
pub enum After {
    Quit,
    /// Close the open map and return to the start screen (D170, N115).
    Close,
    /// Make the map of the Start with this id, then its setup (R5 V8a, ruling 1): only while that
    /// Start is the current one.
    Start(u64),
    Open(String),
    Recover(String),
}

impl After {
    /// Whether what follows lets the open map go itself, once it has the map that takes its place: read, and its lock held (R5 V3d).
    fn lets_go_itself(&self) -> bool {
        matches!(self, After::Open(_) | After::Recover(_))
    }
}

/// A map in the recovery folders, as the recovery prompt offers it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecoverEntry {
    pub id: String,
    /// Which map it is, once that was read; it never is of a folder that is damaged.
    pub about: Option<LeftMap>,
    /// That it is read, or was.
    asked: bool,
    /// Why recovering it failed, when it did: the entry stays, so the others can still be chosen.
    pub failed: Option<String>,
    /// All of it was saved in this file, which does not hold it now ([`held`]).
    pub file: Option<(String, Out)>,
}

impl RecoverEntry {
    fn new(id: String) -> RecoverEntry {
        RecoverEntry { id, about: None, asked: false, failed: None, file: None }
    }
}

pub use changed::ChangedChoice;
pub(crate) use changed::{Way, file_name, stem};
pub use held::Out;
pub use older::{NewerFile, OlderChoice, OlderFile};

/// How the user answered the close prompt (D170).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CloseChoice {
    Save,
    DontSave,
    Cancel,
}

/// What the armed symbol's ghost was made for: its slot, variant seed, target layer and view.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct GhostKey {
    slot: String,
    seed: u64,
    core: CoreKind,
    /// The layer of it that it goes into.
    layer: Option<fantasymapcraft_doc::LayerId>,
    view: fantasymapcraft_derive::ViewId,
    /// Where it is led, when it turns to face the street there.
    facing: Option<fantasymapcraft_geom::GridPoint>,
    /// Its size, as a stored scale.
    scale: u32,
}

/// A widget to give keyboard focus to on the next frame (rule 21: keyboard moves egui's focus).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Focus {
    Canvas,
    /// The context bar's first control (Select's shape switch, V2d).
    ContextBar,
    Tab(usize),
    /// A Battle map's Grid checkbox beside the tabs (Alt+0).
    Grid,
    FirstTool,
    SheetStart,
    /// Properties' name of the one object chosen, all of it selected (F2).
    Name,
    /// The menu bar's first menu (F10).
    Menus,
}

/// What asks the user before it goes on.
#[derive(Clone, Debug, PartialEq)]
pub enum Prompt {
    /// Maps a closed-too-soon session left in the recovery folders, each to recover or skip.
    Recover(Vec<RecoverEntry>),
    /// Closing a map that has unsaved edits, before `then` (D170), or whose file does not hold it any more ([`held`]).
    CloseUnsaved { then: After },
    /// The map was written for `then`, which lets go of it, by a host that cannot tell whether the file was kept
    /// ([`Dialogs::written_is_kept`]).
    Kept { then: After },
    /// A second quit while the disk still does not answer: whether to leave without it (#328).
    QuitAnyway,
    /// A name typed without its ending was completed to `path`, where a file already is (#667).
    Replace { path: String, then: Replacing },
    /// Nothing was saved: the map's file at `path` was changed by another program or computer and has `there` in it, by its
    /// hash ([`changed`]). `then` is what a close was asked for; the keyboard goes back to `back`. `mine` and `theirs` are what
    /// the files that keep the edits made here, or the version there, are to be called; `saved` is when that version was saved.
    Changed { path: String, there: [u8; 32], then: Option<After>, back: Focus, mine: String, theirs: String, saved: Option<i64> },
    /// Nothing was saved: the file it would go to is one an older version of the program can open, and could not any more
    /// ([`older`]).
    Older(OlderFile),
    /// Nothing was saved: the file it would go to is a newer program's ([`older`]).
    Newer(NewerFile),
    /// Whether what lies outside the map is to go ([`crop`]).
    Crop(crop::Cropping),
    /// The system's clipboard did not take this: it is shown, to be selected and copied by hand ([`copy_out`]).
    NotCopied(String),
    /// Update Software ([`updates`]).
    Update,
    /// A window of the Help menu.
    Help(HelpPage),
    /// Asset packages ([`crate::panels::packages`]).
    Packages,
}

/// What goes on when the file a completed name names may be replaced ([`Prompt::Replace`]).
#[derive(Clone, Debug, PartialEq)]
pub enum Replacing {
    /// Saves the map there.
    Map,
    /// Saves the map there, closes it, then does this.
    Closing(After),
    /// Runs this export command, whose parameters name the file.
    Export { tool: &'static str, params: Value },
}

/// The export sheet's choices for a virtual tabletop; a secret door is wall and the map stays plain until asked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VttForm {
    pub notes: bool,
    pub grid: bool,
    pub secret_doors: bool,
    pub show: bool,
}

/// The export sheet's choices.
#[derive(Clone, Debug)]
pub struct ExportForm {
    pub format: ExportFormat,
    pub width: String,
    pub preset: Option<fantasymapcraft_engine::tools::export::Preset>,
    pub dpi: String,
    /// On a Battle map, sized in pixels a cell of its grid (`px_per_cell`) instead of by width or preset: what it starts
    /// as, so the picture lines up in a virtual tabletop.
    pub by_cell: bool,
    pub px_per_cell: String,
    pub crop: bool,
    pub area: [String; 4],
    /// Whether the crop fields were filled for the map now open: an adopted map starts
    /// unseeded, so its first Crop takes its own view (#629).
    pub crop_seeded: bool,
    pub text: bool,
    pub decorations: bool,
    /// For a virtual tabletop: what its picture shows and how secret doors are written, and whether the map shows what
    /// it will see.
    pub vtt: VttForm,
    pub last: Option<(String, String)>,
    pub result: Option<String>,
    /// Why the last export failed and what to do, kept until the next one starts or the sheet
    /// is closed; `failed_fresh` until the sheet has shown it once.
    pub failed: Option<String>,
    pub failed_fresh: bool,
    pub request: Option<(&'static str, Value)>,
    pub job_adoption: u64,
}

/// The editor: see the [module](self) docs. `ui` draws it into any egui `Ui`, so the desktop app
/// and the headless tests run the same code.
pub struct Editor {
    pub(crate) host: Host,
    pub(crate) registry: Arc<Registry>,
    pub(crate) session: Session,
    /// The map's file, once it has one (opened or saved; D170).
    pub(crate) file: Option<files::MapFile>,
    /// The committed revision the map's file holds: what its last successful write wrote, or
    /// what it was read from. The file is current only while this is the session's committed
    /// revision (`Session::committed_revision`, which other packs leave as it is, unlike the view); a failed write leaves it where it was (R5 V3 §2, ruling 4).
    pub(crate) written: Option<fantasymapcraft_derive::ViewId>,
    /// The committed revision right after `map.new` for a newly created map (R7): while the map still
    /// has no file and sits at this view with nothing pending, it is an untouched blank map.
    pub(crate) created: Option<fantasymapcraft_derive::ViewId>,
    /// The writes of the map's file: the one in flight on a worker, and their order (R5 V3c2).
    pub(crate) writes: files::Writes,
    /// Your maps folder: `None` without a data folder, the reason when it could not be opened.
    pub(crate) maps: Option<Result<files::Maps, String>>,
    pub(crate) recent: recent::Recent,
    /// The window title last asked for ("*title* — FantasyMapCraft").
    pub(crate) window_title: String,
    pub(crate) pending: Vec<PendingEntry>,
    /// The last run of arrow moves ([`Editor::move_objects`]).
    pub(crate) nudge_run: u64,
    /// The active core layer, by its place in the map's stack.
    pub(crate) layer: usize,
    pub(crate) sheet: Option<Sheet>,
    /// What a virtual tabletop will see, kept while its export is offered ([`Editor::sighted`]).
    pub(crate) sight: Option<Arc<crate::canvas::sight::Seen>>,
    /// How wide the right sheet was last made (#652); `None`: its least width.
    pub(crate) sheet_width: Option<f32>,
    /// The layers one works in ([`worked`]).
    pub(crate) worked: worked::Worked,
    /// The Layers panel's tree and "Switch layer when I select something" (R5 V3e).
    pub(crate) layers: crate::panels::layers::Layers,
    pub(crate) focus: Option<Focus>,
    /// An undo withdrew a pending edit since the last frame ended, and said so.
    pub(crate) withdrew: bool,
    pub(crate) prompt: Option<Prompt>,
    /// The interactive point-by-point canvas tool (D166 J5: land polygon, road, river, realm).
    pub(crate) steps: Steps,
    /// The armed symbol slot to place on the canvas (D166 J3, V5).
    pub(crate) placing: Option<String>,
    /// How many placements the canvas made (R5 V5a): the next one's variant seed comes from it.
    pub(crate) place_seq: u64,
    /// The armed symbol's ghost for the slot, seed, layer and view it was made for, if it draws.
    pub(crate) ghost: Option<(GhostKey, Option<crate::canvas::overlay::PlaceGhost>)>,
    /// Where the ghost stands beside the street it faces, instead of where it is led.
    pub(crate) ghost_to: Option<[f64; 2]>,
    /// A building of a City map turns to face the nearest street as it is placed (R6 C3).
    pub(crate) face_street: bool,
    /// The colours symbols placed or sprayed next are painted in (#787, D251 3a), each with the brush it was chosen for.
    pub(crate) next_colours: sizes::NextColours,
    /// How large the next symbols and names are ([`sizes`]).
    pub(crate) next_sizes: sizes::NextSizes,
    /// The Label tool, while it is in hand, and the label being typed (D166 J7b, V7).
    pub(crate) labeling: Option<label::Labeling>,
    /// "Follow streets" turned off: a name put on a street stays level at the point.
    pub(crate) names_level: bool,
    /// How the next name is set, from the Label tool put away to when it is taken again.
    pub(crate) labeled: Option<label::Labeling>,
    /// What adding a typed name said when the Label tool was let go, said at the frame's end.
    pub(crate) label_note: Option<(String, bool)>,
    /// The Symbols sheet's state, search query and cached thumbnail worker.
    pub(crate) library: crate::panels::library::Library,
    /// The packages of symbols, papers and looks there are ([`packages`]), and their window.
    pub(crate) packages: packages::Packages,
    /// Packages to download, and where from.
    pub(crate) downloads: downloads::Downloading,
    pub(crate) packages_window: crate::panels::packages::Window,
    pub(crate) look_pictures: crate::panels::look::LookPictures,
    pub(crate) corner_pictures: crate::panels::corners::CornerPictures,
    pub(crate) kind_pictures: crate::panels::kind_pictures::KindPictures,
    pub(crate) palette: crate::panels::palette::PaletteSheet,
    /// The floating Ctrl K command search popup (R5 V2g), kept only while open.
    pub(crate) search: Option<crate::panels::search::Search>,
    /// The title bar Search button's last screen rectangle, under which the popup opens.
    pub(crate) search_anchor: Option<egui::Rect>,
    /// The Land and Sea brushes: the brush in hand, its size, the stroke being drawn, the records.
    pub(crate) painting: Painting,
    pub(crate) canvas: Canvas,
    /// Box workers a canvas reset handed over, kept and counted with the caches until each exits
    /// (review round 2).
    pub(crate) retired: Vec<crate::canvas::select::Boxing>,
    /// What the canvas works out beside the frames ([`beside`]).
    pub(crate) beside: beside::Beside,
    pub(crate) keys: Keys,
    pub(crate) job: Option<Job>,
    /// The last announcement (a live region reads it out) and whether it was an error.
    pub(crate) said: Option<(String, bool)>,
    /// What to say of the last session, which ended without its window ([`crate::lost::NoWindow`]).
    pub(crate) last_end: Option<&'static str>,
    /// What was changed by hand of what Decorate and Generate made last, by their commands, on the map of that view.
    pub(crate) made_by_hand: BTreeMap<&'static str, (fantasymapcraft_derive::ViewId, fantasymapcraft_tools::dress::ByHand)>,
    /// What to say of a graphics device lost ([`crate::lost`]), once the first frame after it is drawn.
    pub(crate) graphics_told: Option<&'static str>,
    /// The device let go ([`Editor::graphics_gone`]) was a graphics card's, until the next window is told of.
    pub(crate) had_card: bool,
    /// How many announcements have been said, raised by every path that sets `said`
    /// ([`Editor::set_said`]): a repeated announcement of the same words raises it, so it can
    /// be told from the announcement already shown (tests count announcements by it).
    pub(crate) said_seq: u64,
    /// The words the status line shows for the announcement numbered so ([`Editor::said_seq`]), where the whole of it is
    /// too long for it ([`Editor::say_hint`]).
    pub(crate) said_short: (u64, String),
    /// The announcement numbered so ([`Editor::said_seq`]) is cut short on the status line.
    pub(crate) said_cut: Option<u64>,
    /// The map file the app was started with, until it is opened.
    pub(crate) started_with: Option<String>,
    /// That file was open as the program ended to start again: it is opened before anything is asked ([`Editor::start_again_with`]).
    started_again: bool,
    /// The start screen's choices, and the map it is shown over (R5 V8b).
    pub(crate) screen: crate::panels::start::Screen,
    pub(crate) export: ExportForm,
    /// The argument sheet's text per command.
    pub(crate) forms: BTreeMap<&'static str, BTreeMap<String, String>>,
    /// The built-in paper presets: id and name.
    pub(crate) papers: Vec<(String, String)>,
    /// The looks a new map can be given, by kind of map ([`start::start_looks`]).
    pub(crate) start_looks: start::StartLooks,
    /// What the small pictures of a new Battle map's ground are drawn in.
    pub(crate) start_ground: GroundColours,
    /// A Wear or Roll slider held on the Paper sheet: the paper sheet's id, the parameter and the
    /// value shown, sent as one `paper.adjust` or `paper.roll` step when it is let go; dropped,
    /// never sent later, when the sheet closes or the map's paper is another.
    pub(crate) paper_held: Option<(fantasymapcraft_base::ObjectId, &'static str, i16)>,
    /// A Wear slider's hold that outlived its paper: ignored until the pointer and the arrow keys
    /// let go.
    pub(crate) paper_stale: bool,
    pub(crate) panels_hidden: bool,
    /// Set when the window may close: the map is closed.
    pub(crate) closed: bool,
    /// Why the last write of the map's file failed (or why it could not be given one), until a
    /// write succeeds: shown in the title bar through later commits (verify ruling 3).
    pub(crate) file_error: Option<files::FileError>,
    /// Where focus goes back to when the open sheet closes.
    pub(crate) sheet_return: Option<Focus>,
    /// The depth warning's action (CONCEPT §2.11, P1b-T4), offered beside the status line while
    /// the last commit that wrote that land object warned: its label and `painted.settle`'s call.
    pub(crate) settle_offer: Option<SettleOffer>,
    /// The most frames a second the editor asks for while it draws strokes (decision C6); `None`
    /// when the window's present mode paces frames itself (vsync). See [`Editor::set_frame_cap`].
    pub(crate) frame_cap_hz: Option<f64>,
    /// When the frame being drawn began, on the host's monotonic clock, in milliseconds (read only
    /// with a frame cap).
    pub(crate) frame_start_ms: f64,
    /// Each settle past its gate (something pending, every pending edit shown): the time the frame
    /// spent finishing and taking the lanes' batches (`Session::finish_work`,
    /// `Session::take_work`) and `commit_ready`'s, in milliseconds on the host's monotonic clock
    /// (the budgets program).
    pub(crate) settle_times: Vec<[f64; 2]>,
    /// What each part of a frame took (the budgets program and its tests); `None`, in the app:
    /// nothing is timed or kept ([`Editor::record_frame_parts`]).
    pub(crate) parts: Option<Arc<parts::FrameParts>>,
    /// How many records the journals of maps attached from now on take before a rotation (the
    /// budgets program and tests); `None`, in the app: the engine's default.
    pub(crate) rotate_records: Option<u64>,
    /// Wet tails on or off (the budgets program and the tests that ask for them); `None`, off:
    /// the editor keeps them off on every route (with them on, the replay test's short strokes
    /// fail: one no longer commits while the next is open; ui-egui STATUS, #552).
    pub(crate) wet_tails_override: Option<bool>,
    /// The engine's lanes: the scheduler's batches out on threads of their own (#328 PR 3a).
    pub(crate) engine: engine::EngineLanes,
    /// The journal write out ([`disk`]).
    pub(crate) disk: disk::DiskLane,
    going_on: Option<GoingOn>,
    /// That the recovery folders stopped was said ([`RecoveryFolders::stopped`]).
    stop_said: bool,
    /// The map that is to be recovered in place of the open one, by its folder's name, while that is asked about.
    readied: Option<(String, fantasymapcraft_engine::Readied)>,
    /// The map's file could not be read as the close began: the close keeps the map in its recovery folder ([`held`]).
    keep_beside: Option<fantasymapcraft_engine::InFile>,
    /// The map's file is out of its place, and the file about to be opened held the map when the close looked ([`held`]).
    renamed: Option<(fantasymapcraft_engine::InFile, Out)>,
    /// What is wrong with the map's file, which the close asks about ([`held`]).
    out_of_file: Option<(fantasymapcraft_engine::InFile, Out)>,
    /// What was said of the last close, for what is said of what followed it.
    kept_said: Option<String>,
    left_files: held::LeftFiles,
    /// Which maps the recovery folders on offer hold, being read.
    left: Option<crate::jobs::Worker<Vec<(String, LeftMap)>>>,
    /// What Ctrl C copied (C8); replacing the map drops the ids, and what was copied stays.
    pub(crate) clipboard: Option<Clipboard>,
    /// The arrangements a person keeps.
    pub(crate) arrangements: arrangements::Arrangements,
    /// The Properties sheet's typed text.
    pub(crate) props: PropsForm,
    /// The "Scale bar and frame" sheet's fields as typed.
    pub(crate) finish: crate::panels::finish::FinishForm,
    /// The Title box sheet's fields.
    pub(crate) title: crate::panels::title::TitleForm,
    pub(crate) own_colours_open: crate::panels::own_colour::OwnColours,
    /// The Travel grid sheet's fields.
    pub(crate) travel_grid: crate::panels::travel_grid::TravelGridForm,
    /// What Measure, and a realm's Properties, measured last.
    measured: measure::Measured,
    /// The menu bar's menus.
    pub(crate) menu_bar: crate::panels::menu_bar::Menus,
    /// A mix's rows: the colours open, and a fill's changes in Properties that are not applied yet.
    pub(crate) mix: crate::panels::mix::MixRows,
    /// Whether the map's file was changed elsewhere.
    pub(crate) watch: changed::FileWatch,
    /// The older version's file that the next save may write over ([`older`]).
    older_agreed: Option<older::Agreed>,
    /// The older file that stays beside the one being saved to, told once that is.
    older_stays: Option<older::Stays>,
    zone: zone::FoundZone,
    /// The steps of History in words, and its list.
    pub(crate) told_steps: step_told::Steps,
    /// The fills that were switched off by an edit that had no room to arrange them again, what was said of them last, and those that wait to be
    /// arranged now, one a frame.
    left_fills: std::collections::BTreeSet<fantasymapcraft_base::ObjectId>,
    fills_said: Option<String>,
    arranging: Option<fills::Arranging>,
    pub(crate) copying: copy_out::CopyOut,
    updating: updates::Updating,
    pub(crate) help: crate::panels::help::Help,
    pub(crate) listed: crate::panels::history::Listed,
    /// A town's places, kept between frames ([`crate::panels::finish::PlacesCache`]).
    pub(crate) places: crate::panels::finish::PlacesCache,
    pub(crate) reference: crate::panels::reference::ReferenceForm,
    /// The Start under way, asked for or setting up its map (R5 V8a); `None` when none is.
    pub(crate) starting: Option<start::Starting>,
    /// The last Start's id.
    pub(crate) starts: u64,
    /// The adoption number: how many maps the editor has adopted (new, opened, recovered). A
    /// Start's setup runs only while it is still the one its map was adopted at (ruling 1).
    pub(crate) adoptions: u64,
    /// How often the map was changed by an undo, a redo, another program or an edit that failed ([`shown::Moment`]).
    pub(crate) turns: u64,
    /// A quit asked during a setup: it goes on once the setup has ended.
    pub(crate) quit_waits: bool,
    /// Automation clients in the open editor, and what they asked for.
    pub(crate) agents: agents::Agents,
    /// The start screen's live picture: one worker at a time, one pending recipe (R5 V8c).
    pub(crate) picture: preview::Slot,
    /// Outline to land's settings, once it was taken (R5 V8e).
    pub(crate) outline: Option<crate::panels::outline::Outlined>,
    /// Whether the outline tool can make lakes ([`crate::panels::outline::LAKE_TOOL`]).
    pub(crate) lake_tool: bool,
    /// The Generate tool's settings, once it was taken, and the land proposed on the map (R5 V8d).
    pub(crate) generate: Option<crate::panels::generate::Generate>,
    /// The Dress tool's settings, once it was taken.
    pub(crate) dress: Option<crate::panels::dress::Dressing>,
    /// What lies outside the map, being looked at, and whether that is still to begin ([`crop`]).
    pub(crate) cropping: Option<crate::jobs::Worker<Result<crop::Cropping, String>>>,
    pub(crate) crop_asked: bool,
    /// The map, and its view, that is looked at.
    pub(crate) crop_of: Option<(u64, fantasymapcraft_derive::ViewId)>,
    /// It was found on this frame.
    pub(crate) crop_found: bool,
    /// The map of which it was told that what lies outside is kept.
    told_outside: Option<u64>,
    pub(crate) proposals: propose::Slot,
    /// The height the context bar's rows took when no stroke or drag held it still (#674).
    /// Where the open sheet's title and Close go, and what may be drawn on there.
    pub(crate) sheet_head: (egui::Rect, egui::Rect),
    /// The sheet shown last frame: another opens at its top.
    pub(crate) sheet_seen: Option<Sheet>,
    /// The settings of what finishes the map that are on screen.
    pub(crate) finish_shown: crate::panels::finish::PartsShown,
    /// The tool in hand last frame ([`Editor::note_tool`]).
    pub(crate) tool_was: (Option<Brush>, Option<StepsKind>, Option<String>, bool, Option<Sheet>),
    /// Whether the sheet open was opened by the tool in hand for its own choices, and goes with it; one the person opened stays
    /// whatever tool is taken.
    pub(crate) sheet_of_tool: bool,
    /// A sheet closed by going elsewhere: drawn once more, so what was typed in it is kept.
    pub(crate) sheet_left: Option<Sheet>,
    /// What the status line's list of notices is doing.
    pub(crate) notice_list: crate::panels::NoticeList,
    pub(crate) context_bar_height: f32,
    /// The height the tool tray's rows took, and the layer whose tools they were.
    pub(crate) tray_height: f32,
    /// The active tab last scrolled to on the strip of layers.
    pub(crate) tab_shown: Option<CoreKind>,
    /// The app's settings' file.
    kept: settings::Kept,
    pub(crate) tray_of: Option<CoreKind>,
}

/// "Settle all but the latest 64" for one land object: the label the engine gave, the command and
/// its parameters, run as given (rule 14).
#[derive(Clone, Debug)]
pub(crate) struct SettleOffer {
    pub label: String,
    pub command: String,
    pub params: Value,
}

impl SettleOffer {
    /// The offer a committed outcome's `settle_advice` makes, if any.
    fn of(value: &Value) -> Option<SettleOffer> {
        let action = value.get("settle_advice")?.get("action")?;
        Some(SettleOffer {
            label: action.get("label")?.as_str()?.to_owned(),
            command: action.get("command")?.as_str()?.to_owned(),
            params: action.get("params")?.clone(),
        })
    }
}

/// The longest save and close wait for the engine's batches out ([`Editor::drain_engine`]), all of
/// them together: it bounds a batch that never comes back, after which the save or close is
/// refused, its edits kept (Don't save does not wait).
pub(crate) const ENGINE_DRAIN_WITHIN: std::time::Duration = std::time::Duration::from_secs(30);

/// The most parts a message goes on with, commit after commit ([`Editor::outcomes`]).
const MAX_GOING_ON: usize = 16;

/// What the last commits said while more edits waited: the next commit's message goes on from it,
/// since the live region holds one message (#490).
pub(crate) struct GoingOn {
    text: String,
    parts: Vec<(String, bool)>,
    bad: bool,
}

/// Whether this build cannot save or recover maps: a release build neither writes nor reads a map format that is a draft
/// (architecture §6.0, D164), so no map is attached, written or recovered.
pub(crate) const CANNOT_SAVE: bool = !fantasymapcraft_format::bundle::SAVES;

/// What [`CANNOT_SAVE`] means, in plain words, with the build that saves: said at launch and shown
/// on the start screen.
pub(crate) fn cannot_save() -> String {
    trf(
        "This build cannot open, save or recover maps: it is a release build, and the map file format is not final yet. A map made here is lost when you close it. To save maps, run {command}.",
        &[("command", "cargo run --profile release-checked -p fantasymapcraft")],
    )
}

/// How a symbol in hand is placed, a translation key, for the status line and the context bar.
pub(crate) const PLACE_HINT: &str = "Click or press Space to place. Escape ends.";

/// The core layer whose tab `core` is worked on; none for a Battle map's grid.
pub(crate) fn tab_of(core: CoreKind) -> Option<CoreKind> {
    match core {
        CoreKind::BattleOpenings => Some(CoreKind::BattleWalls),
        CoreKind::BattleGrid => None,
        core => Some(core),
    }
}

/// Whether a Battle map lies on grass, outdoors (D338).
pub(crate) fn on_grass(map: &fantasymapcraft_doc::Map) -> bool {
    map.kind() == MapKind::Battle && map.settings().ground == Some(fantasymapcraft_doc::GroundCover::Grass)
}

/// What the question to recover offers at the start: the maps left, then the folders that cannot be looked into, each with its reason.
/// And why there is none, where the folders cannot be listed at all: files are still opened. A map that was kept because its file
/// could not be read goes to `kept`, to be offered once its file was looked at.
fn recover_entries(app: Option<&dyn RecoveryFolders>, kept: &mut held::LeftFiles) -> (Vec<RecoverEntry>, Option<String>) {
    let Some(app) = app else { return (Vec::new(), None) };
    let scan = match app.recovery_scan() {
        Ok(scan) => scan,
        Err(why) => {
            let why = trf("The folder of maps kept for recovery could not be read, so none is offered: {why}", &[("why", why.detail())]);
            return (Vec::new(), Some(why));
        }
    };
    // A map open in another window holds its folder's lock: it is left out (R5 V3d). The filter is advisory only (the lock is let
    // go at once); recovering takes the real lock.
    let open = |n: &Name| matches!(app.lock(n), Err(e) if e.kind() == fantasymapcraft_base::io::RefusalKind::Locked);
    let mut kept = |n: &Name| app.folder(n).is_ok_and(|folder| kept.take(n.as_str(), folder));
    let maps = scan.maps.iter().filter(|n| !open(n) && !kept(n)).map(|n| RecoverEntry::new(n.as_str().to_owned()));
    let shut = scan.unavailable.iter().map(|(name, why)| RecoverEntry {
        asked: true,
        failed: Some(trf("its folder could not be read ({why})", &[("why", why.detail())])),
        ..RecoverEntry::new(name.as_str().to_owned())
    });
    (maps.chain(shut).collect(), None)
}

impl Editor {
    /// A new editor with no map. When the recovery folders hold maps a session left, it asks
    /// first whether to recover one.
    pub fn new(host: Host) -> Result<Editor, String> {
        host.memory.validate().map_err(|e| message(&e.message()))?;
        let registry = Arc::new(fantasymapcraft_tools::registry().map_err(|e| e.message().english())?);
        let packs = fantasymapcraft_tools::packs::host_packs().map_err(|e| e.message().english())?;
        let papers = packages::papers_of(fantasymapcraft_engine::Loaded::all(&packs), &[]);
        let start_looks = start::start_looks(fantasymapcraft_engine::Loaded::all(&packs)).map_err(|e| message(&e.message()))?;
        let start_ground = start::ground_colours().map_err(|e| message(&e.message()))?;
        let recent = recent::Recent::load(host.app.as_deref());
        let (kept, wrong) = settings::Kept::load(host.app.as_deref(), &registry);
        let maps = host.app.as_ref().filter(|_| !IN_A_PAGE).map(|app| files::Maps::open(app.as_ref()));
        if let Some(app) = &host.app {
            app.clear_spent(host.clock.unix_ms());
        }
        let mut left_files = held::LeftFiles::default();
        let (recoverable, unlisted) = recover_entries(host.app.as_deref(), &mut left_files);
        let fonts = host.fonts;
        let mut e = Editor {
            frame_cap_hz: None,
            frame_start_ms: 0.0,
            settle_times: Vec::new(),
            parts: None,
            rotate_records: None,
            wet_tails_override: None,
            engine: engine::EngineLanes::default(),
            disk: disk::DiskLane::default(),
            going_on: None,
            stop_said: false,
            readied: None,
            keep_beside: None,
            renamed: None,
            out_of_file: None,
            kept_said: None,
            left_files,
            left: None,
            host,
            registry,
            session: Session::new().with_fonts(fonts),
            file: None,
            written: None,
            created: None,
            writes: files::Writes::default(),
            maps,
            recent,
            window_title: String::new(),
            pending: Vec::new(),
            nudge_run: 0,
            layer: 0,
            sheet: None,
            sight: None,
            sheet_width: None,
            worked: Default::default(),
            layers: Default::default(),
            focus: None,
            withdrew: false,
            prompt: None,
            steps: Steps::default(),
            placing: None,
            place_seq: 0,
            ghost: None,
            ghost_to: None,
            face_street: true,
            next_colours: sizes::NextColours::default(),
            next_sizes: sizes::NextSizes::default(),
            labeling: None,
            names_level: false,
            labeled: None,
            label_note: None,
            library: crate::panels::library::Library::default(),
            packages: Default::default(),
            downloads: Default::default(),
            packages_window: Default::default(),
            look_pictures: Default::default(),
            corner_pictures: Default::default(),
            kind_pictures: Default::default(),
            palette: Default::default(),
            search: None,
            search_anchor: None,
            painting: Painting::default(),
            canvas: Canvas::default(),
            retired: Vec::new(),
            beside: Default::default(),
            keys: Keys::new(craft_keymap::Platform::current()),
            job: None,
            said: None,
            graphics_told: None,
            had_card: false,
            last_end: None,
            made_by_hand: BTreeMap::new(),
            said_seq: 0,
            said_short: (0, String::new()),
            said_cut: None,
            started_with: None,
            started_again: false,
            screen: crate::panels::start::Screen::new(start::StartRecipe::empty(MapKind::World, None), None),
            export: ExportForm {
                format: ExportFormat::Png,
                width: "2048".into(),
                preset: None,
                dpi: fantasymapcraft_engine::tools::export::DEFAULT_DPI.to_string(),
                by_cell: true,
                px_per_cell: "100".into(),
                crop: false,
                area: ["0".into(), "0".into(), "100".into(), "100".into()],
                crop_seeded: false,
                text: true,
                decorations: true,
                vtt: VttForm { notes: false, grid: false, secret_doors: false, show: true },
                last: None,
                result: None,
                failed: None,
                failed_fresh: false,
                request: None,
                job_adoption: 0,
            },
            forms: BTreeMap::new(),
            papers,
            start_looks,
            start_ground,
            paper_held: None,
            paper_stale: false,
            panels_hidden: false,
            closed: false,
            file_error: None,
            sheet_return: None,
            settle_offer: None,
            clipboard: None,
            arrangements: Default::default(),
            props: PropsForm::default(),
            finish: Default::default(),
            title: Default::default(),
            own_colours_open: Default::default(),
            travel_grid: Default::default(),
            measured: Default::default(),
            menu_bar: Default::default(),
            mix: Default::default(),
            watch: Default::default(),
            older_agreed: None,
            older_stays: None,
            zone: Default::default(),
            told_steps: Default::default(),
            left_fills: Default::default(),
            fills_said: None,
            arranging: None,
            copying: Default::default(),
            updating: Default::default(),
            help: Default::default(),
            listed: Default::default(),
            places: Default::default(),
            reference: Default::default(),
            starting: None,
            starts: 0,
            adoptions: 0,
            turns: 0,
            quit_waits: false,
            agents: agents::Agents::default(),
            picture: preview::Slot::default(),
            generate: None,
            dress: None,
            cropping: None,
            crop_asked: false,
            crop_of: None,
            crop_found: false,
            told_outside: None,
            outline: None,
            lake_tool: crate::panels::outline::LAKE_TOOL,
            proposals: propose::Slot::default(),
            sheet_head: (egui::Rect::NOTHING, egui::Rect::NOTHING),
            sheet_seen: None,
            finish_shown: Default::default(),
            tool_was: Default::default(),
            sheet_of_tool: false,
            sheet_left: None,
            notice_list: crate::panels::NoticeList::default(),
            context_bar_height: 0.0,
            tray_height: 0.0,
            tab_shown: None,
            kept,
            tray_of: None,
        };
        e.session = e.empty_session()?;
        // The start screen at launch: the World defaults, fresh seeds, Start with the keyboard.
        e.screen = crate::panels::start::Screen::new(e.start_recipe(MapKind::World), None);
        // A release build cannot recover a map (D164): the folders stay for a build that can.
        if !recoverable.is_empty() && !CANNOT_SAVE {
            e.prompt = Some(Prompt::Recover(recoverable));
        }
        // D164, rule 15: a release build cannot save or recover a map; said once, at launch.
        let said: Vec<String> = CANNOT_SAVE.then(cannot_save).into_iter().chain(unlisted).chain(wrong).collect();
        if !said.is_empty() {
            e.warn(said.join(" "));
        }
        e.begin_packages();
        e.zone.search(&e.host.clock);
        Ok(e)
    }

    /// Says that the host has no data folder, and why: there is no recovery of what is not saved.
    pub fn no_data_folder(&mut self, why: &str) {
        self.warn(trf("Edits are not kept for recovery, only in memory until you save: the program's data folder could not be used ({why}).", &[("why", why)]));
    }

    fn empty_session(&self) -> Result<Session, String> {
        Ok(Session::new()
            .with_packs(self.loaded_packs())
            .with_fonts(self.host.fonts)
            .with_nonce((self.host.nonce)())
            .with_coast_treatments(crate::canvas::ENGINE_COAST_TREATMENTS))
    }

    pub(crate) fn say(&mut self, text: impl Into<String>) {
        self.set_said(text.into(), false);
    }

    /// As [`Editor::say`], for how a tool just taken is used: the status line shows `short`, which says first how to
    /// finish, and has the whole `text` on hover; a screen reader is told the whole.
    pub(crate) fn say_hint(&mut self, short: String, text: impl Into<String>) {
        self.say(text);
        self.said_short = (self.said_seq, short);
    }

    /// Sets the last announcement and raises [`Editor::said_seq`], so every announcement is
    /// told from the one shown before it, even a repeat of the same words.
    pub(crate) fn set_said(&mut self, text: String, bad: bool) {
        self.said_seq = self.said_seq.wrapping_add(1);
        self.said = Some((text, bad));
    }

    /// Says what the edit just admitted (the newest pending entry) did. The live region holds one
    /// message, so when its commit brings notices (fills held because they are locked, the map
    /// not saved to disk) they are said after this text, in one message, instead of replacing it
    /// (#454, #490). Every edit whose admission says what it did says it through here.
    pub(crate) fn say_edit(&mut self, text: impl Into<String>) {
        self.said_edit(text.into(), false);
    }

    /// As [`Editor::say_edit`], as a warning: the message its commit's notices join stays one.
    pub(crate) fn warn_edit(&mut self, text: impl Into<String>) {
        self.said_edit(text.into(), true);
    }

    fn said_edit(&mut self, text: String, bad: bool) {
        if let Some(p) = self.pending.last_mut() {
            p.said = Some((text.clone(), bad));
        }
        self.set_said(text, bad);
    }

    /// What an undo or redo that committed with `outcome` did, by the step's name in History
    /// (#669); `None` for any other commit.
    fn moved_text(&mut self, outcome: &Value) -> Option<String> {
        let (undone, redone) = (outcome.get("undone"), outcome.get("redone"));
        let name = undone.or(redone)?.as_str()?;
        let of = outcome.get("of").and_then(Value::as_u64);
        let now = self.time_now();
        // The step itself gives its name as History has it; it is gone from there only when
        // this commit's memory made History drop it.
        let history = self.session.history();
        let steps = outcome.get("steps").and_then(Value::as_u64).unwrap_or(1);
        // The steps it moved are now the next ones the other way.
        let n = usize::try_from(steps).unwrap_or(usize::MAX);
        let mut moved: Vec<&Step> = if undone.is_some() { history.redo_steps().take(n).collect() } else { history.undo_steps().rev().take(n).collect() };
        if undone.is_none() {
            moved.reverse();
        }
        let there = moved.iter().any(|s| Some(s.command.get()) == of);
        let one = moved.first().filter(|first| moved.iter().all(|s| together(first, s)));
        let words = if !there {
            if steps > 1 { message(&Message::plural("{n} step", "{n} steps", steps)) } else { crate::i18n::tr_text(name) }
        } else if steps == 1 {
            self.told_steps.told(&moved).words.clone()
        } else if let Some(request) = one.and_then(|s| s.origin.request.as_ref()) {
            let title = self.told_steps.request_name(request, &now);
            // All of it that is undone now, one by one before too: as History has it, and as Redo brings it back.
            let same = |s: &&Step| s.origin.request.as_ref() == Some(request);
            return Some(if undone.is_some() {
                let all = history.redo_steps().take_while(same).count() as u64;
                message(
                    &Message::plural("Undone: {n} step of “{request}”. Redo brings it back.", "Undone: {n} steps of “{request}”. Redo brings them back.", all)
                        .with("request", title),
                )
            } else {
                message(&Message::plural("Redone: {n} step of “{request}”.", "Redone: {n} steps of “{request}”.", steps).with("request", title))
            });
        } else if one.is_some() {
            // A run is one step to the person who made it.
            self.told_steps.told(&moved).words.clone()
        } else {
            message(&Message::plural("{n} step", "{n} steps", steps))
        };
        Some(if undone.is_some() { trf("Undone: {step}.", &[("step", &words)]) } else { trf("Redone: {step}.", &[("step", &words)]) })
    }

    /// Says what the canvas said this frame. The canvas says what an undo or redo took from the
    /// selection on the frame it was asked for; that is said once, after the step's name: with it
    /// when the undo commits ([`Editor::outcomes`]; not at all should it fail or be withdrawn,
    /// since the object is then back on the map and selected again), or at once when an edit still
    /// pending was withdrawn, whose warning stays one.
    pub(crate) fn say_from_canvas(&mut self, said: String) {
        if let Some(p) = self.pending.iter_mut().find(|p| p.shown == 0 && moves_history(p.tool)) {
            p.said = Some((said, false));
            return;
        }
        match self.said.take().filter(|_| self.withdrew) {
            Some((undone, bad)) => self.set_said(format!("{undone} {said}"), bad),
            None => self.say(said),
        }
    }

    /// Says, after what was said last, that something shown before was not done as the map changed ([`shown`]).
    pub(crate) fn say_called_off(&mut self, text: &str) {
        let before = self.said.as_ref().map(|(said, _)| said.as_str()).filter(|said| !said.is_empty() && !said.contains(text));
        let said = before.map_or_else(|| text.to_owned(), |before| format!("{before} {text}"));
        self.say_from_canvas(said);
    }

    pub(crate) fn warn(&mut self, text: impl Into<String>) {
        self.set_said(text.into(), true);
    }

    /// The session (tests and the host read the map through it).
    pub fn session(&self) -> &Session {
        &self.session
    }

    /// Draws the open map with `packs` from now on (`Session::set_packs`, which refuses them between pen-down and the commit): the
    /// session's new view has the canvas, the hit index and the lists drawn from it made again, and the pictures of kinds and
    /// looks go by the packs themselves. Nothing of the map is edited or saved. For the host to call; no command does yet.
    pub fn set_packs(&mut self, packs: impl IntoIterator<Item = Arc<fantasymapcraft_pack::Pack>>) -> Result<(), fantasymapcraft_engine::ToolError> {
        self.session.set_packs(packs)
    }

    /// The transactions admitted and not settled yet, in admission order.
    pub fn pending(&self) -> &[PendingEntry] {
        &self.pending
    }

    /// The map's file, if it has one, as the title bar's tooltip shows it.
    pub fn path(&self) -> Option<&str> {
        self.file.as_ref().map(|f| f.shown.as_str())
    }

    /// The last announcement.
    pub fn said(&self) -> Option<&str> {
        self.said.as_ref().map(|s| s.0.as_str())
    }

    /// How many announcements have been said (tests): raised by every announcement, so a
    /// repeat of the same words is told from the one shown before it.
    #[doc(hidden)]
    pub fn said_seq(&self) -> u64 {
        self.said_seq
    }

    /// Whether the map is closed and the window may go.
    pub fn is_closed(&self) -> bool {
        self.closed
    }

    /// A steps tool's name on the open map, as its button in the tray has it: on a City map the Road tool draws streets, and
    /// in the Water layer the outline tool is Lake, where there is one ([`Editor::outlines_lakes`]).
    pub(crate) fn steps_name(&self, tool: StepsKind) -> &'static str {
        match tool {
            StepsKind::Road if self.kind() == Some(MapKind::City) => tr("Street"),
            StepsKind::Outline if self.outlines_lakes(self.active_core()) => tr("Lake"),
            StepsKind::Area if self.active_core() == Some(CoreKind::BattleWater) => tr("Pool"),
            _ => tr(tool.name()),
        }
    }

    /// What the Area tool draws on the open map.
    pub(crate) fn area_kind(&self) -> fantasymapcraft_doc::SurfaceKind {
        self.steps.area_on(self.kind().unwrap_or(MapKind::City))
    }

    /// The layer the Area tool draws into: a town's by its kind; a Battle map's Floors on its Floors tab, else Ground, or Water for water
    /// (where the command puts one inside a room on its floor).
    pub(crate) fn area_core(&self) -> CoreKind {
        match (self.kind(), self.active_core()) {
            (Some(MapKind::Battle), Some(core @ (CoreKind::BattleFloors | CoreKind::BattleWater))) => core,
            (Some(MapKind::Battle), _) if self.area_kind() == fantasymapcraft_doc::SurfaceKind::Water => CoreKind::BattleWater,
            (Some(MapKind::Battle), _) => CoreKind::BattleGround,
            _ => fantasymapcraft_doc::surface::home(self.area_kind(), MapKind::City),
        }
    }

    /// The layer tool `kind` draws into on a map of `map`: on a Battle map Fill with symbols fills the tab its symbols go to by a click.
    pub(crate) fn drawn_core(&self, kind: StepsKind, map: MapKind) -> CoreKind {
        match self.active_core() {
            Some(core @ (CoreKind::BattleTrees | CoreKind::BattleTerrain | CoreKind::BattleProps)) if kind == StepsKind::Fill => {
                self.mix_core(&self.steps.fill_slots(), core)
            }
            _ => kind.target_core(map, self.area_core()),
        }
    }

    pub(crate) fn kind(&self) -> Option<MapKind> {
        self.session.view().0.map(|m| m.kind())
    }

    /// The core layers that have a tab, whether the map has them yet or not: one that comes with the edit that first needs it
    /// (`CoreKind::is_later`) is as empty as any other. A Battle map's doors and windows are on the Walls tab ([`tab_of`]), and its grid is a
    /// switch beside Snap to grid.
    pub(crate) fn cores(&self) -> Vec<CoreKind> {
        let all = self.kind().map(|k| k.core_kinds()).unwrap_or_default();
        all.iter().copied().filter(|c| tab_of(*c) == Some(*c)).collect()
    }

    /// The tab core layer `core` is on, if it is on one.
    pub(crate) fn tab_with(&self, core: CoreKind) -> Option<usize> {
        let tab = tab_of(core)?;
        self.cores().iter().position(|c| *c == tab)
    }

    pub(crate) fn active_core(&self) -> Option<CoreKind> {
        self.cores().get(self.layer).copied()
    }

    /// "Dim other layers" (R5 V3h) on or off, said.
    fn toggle_dim(&mut self) {
        self.layers.dim = !self.layers.dim;
        self.say(if self.layers.dim { tr("Other layers dimmed.") } else { tr("Other layers drawn in full.") });
    }

    /// Whether the map runs into the rolls of its paper, so there is something to look under: a map that lies whole between them
    /// (D330) has nothing there.
    pub(crate) fn paper_hides(&self) -> bool {
        self.session.view().0.and_then(|m| m.paper()?.surface.as_ref()).is_some_and(|s| !s.whole_map)
    }

    /// Whether the canvas shows the flat sheet under a rolled paper (D239 RP2e).
    pub(crate) fn peeks(&self) -> bool {
        self.canvas.peeks()
    }

    /// "Look under the rolled paper" (D26) on or off, said.
    fn toggle_peek(&mut self) {
        if !self.paper_hides() {
            let rolled = self.session.view().0.and_then(|m| m.paper()).is_some_and(|p| p.surface.is_some());
            let why = if rolled { tr("The rolls hide nothing of this map.") } else { tr("The paper is not rolled: there is nothing to look under.") };
            return self.say(why);
        }
        let on = !self.canvas.peeks();
        self.canvas.set_peek(on);
        self.say(if on { tr("The rolled paper is laid flat to look under it.") } else { tr("The paper is shown rolled.") });
    }

    /// The canvas's other layers stepped back, when "Dim other layers" is on and the panels are
    /// shown (design 03-editor §4: off in the Hide panels view): all but the active layer.
    pub(crate) fn dim(&self) -> Option<crate::canvas::Dim> {
        let active = self.active_core().filter(|_| self.layers.dim && !self.panels_hidden)?;
        Some(crate::canvas::Dim { active, percent: self.layers.dim_percent })
    }

    fn stamp(&self) -> Result<Stamp, String> {
        let now = self.host.clock.unix_ms();
        Stamp::new(format!("fantasymapcraft/{}", self.host.version), now, now).map_err(|e| e.message().english())
    }

    fn durable_options(&self) -> Result<DurableOptions, String> {
        let options = DurableOptions::new(self.stamp()?, self.host.clock.clone());
        Ok(DurableOptions { rotate_records: self.rotate_records.unwrap_or(options.rotate_records), ..options })
    }

    pub(crate) fn authority(&self) -> Authority {
        Authority::with_files(Caller::Ui, self.host.files.clone())
    }

    // ---- commands -------------------------------------------------------------------------

    /// Runs the registered command `tool`: an edit is admitted and stays pending (History shows
    /// it) until it commits on a following frame; a query's or job's result is announced. What
    /// is refused is announced with its reason and, for a partial command, what is missing.
    pub fn run(&mut self, tool: &str, params: Value) {
        self.edit(tool, params);
    }

    /// What the engine says, to the person at the map: things by their names ([`crate::i18n::message_about`]).
    pub(crate) fn told(&self, m: &Message) -> String {
        self.newest().map_or_else(|| message(m), |map| crate::i18n::message_about(m, &map))
    }

    /// As [`Editor::run`]; an edit admitted gives its speculative result (the new ids a duplicate
    /// made), anything else `None`.
    pub(crate) fn edit(&mut self, tool: &str, params: Value) -> Option<Value> {
        self.edit_as(&self.authority(), tool, params)
    }

    /// [`Editor::edit`] under `authority`.
    pub(crate) fn edit_as(&mut self, authority: &Authority, tool: &str, params: Value) -> Option<Value> {
        if tool == "map.new" {
            match start::StartRecipe::of_map_new(params) {
                Ok(recipe) => self.start_map(recipe),
                Err(why) => self.warn(why),
            }
            return None;
        }
        // While a Start sets up its map, nothing else edits it (ruling 7).
        if self.setting() {
            self.refuse_while_setting();
            return None;
        }
        if let Some(spec) = self.registry.get(tool).copied()
            && spec.effects.contains(fantasymapcraft_engine::Effects::LONG_JOB)
        {
            self.start_job(spec.id, params);
            return None;
        }
        match self.admit_as(authority, tool, params) {
            Ok(Admission::Pending { admitted, .. }) => return Some(admitted.value),
            Ok(Admission::Done(outcome)) => {
                let mut said: Vec<String> = outcome.notices.iter().map(|n| self.told(n)).collect();
                if let Some(note) = outcome.status.note() {
                    said.push(trf("Not finished: {what}", &[("what", &message(&note))]));
                }
                let withdrawn = self.withdrawn(&outcome);
                let name = self.registry.get(tool).map_or("Command", |s| s.title);
                let head = withdrawn.map_or_else(|| trf("{command}: done.", &[("command", tr(name))]), |step| trf("Undone: {step}.", &[("step", tr(step))]));
                // A withdrawal not recorded in the recovery folder, which a crash would then undo,
                // is a warning (#647); without such a folder nothing is, which is no failure.
                // One that only waits for its turn on the disk is refused by nobody (#328).
                let refused = matches!(self.session.save_state(), fantasymapcraft_engine::SaveState::NotSaved(_));
                let unsaved = withdrawn.is_some() && self.session.is_durable() && refused && outcome.value.get("saved") == Some(&Value::Bool(false));
                self.set_said(std::iter::once(head).chain(said).collect::<Vec<_>>().join(" "), unsaved);
            }
            Err(r) if matches!(tool, "history.undo" | UNDO_TO) && r.error == fantasymapcraft_engine::ToolError::StillSaving => self.warn(Self::undo_waits()),
            Err(r) => {
                let mut text = self.told(&r.message());
                if let Some(note) = r.status.and_then(|s| s.note()) {
                    text = format!("{text} {}", trf("Not finished: {what}", &[("what", &message(&note))]));
                }
                self.warn(text);
            }
        }
        None
    }

    /// Admits `tool` under `authority`; an edit is pending in History from here. Says nothing.
    pub(crate) fn admit_as(&mut self, authority: &Authority, tool: &str, params: Value) -> Result<Admission, Refusal> {
        let cancel = CancelToken::new();
        let call = Call { invocation: None, authority, cancel: &cancel, progress: &NoProgress };
        let registry = self.registry.clone();
        let admit = |editor: &mut Editor, params: Value| {
            let theirs = if authority.caller() == Caller::Mcp { editor.takes_the_persons(tool, &params) } else { None };
            theirs.map_or_else(|| registry.admit(&mut editor.session, tool, params, &call), |error| Err(Refusal { error, status: None }))
        };
        let mut admission = admit(self, params.clone());
        // The last edit is being written: an undo or redo waits for it a moment, then is asked again.
        if let Err(r) = &admission
            && self.wait_for_last_edit(tool, &r.error)
        {
            admission = admit(self, params);
        }
        // An undo admitted ends a live coast before its hand-off (the map it was drawn over is no
        // longer the one shown), whatever the history's lengths do.
        if matches!(tool, "history.undo" | UNDO_TO) && admission.is_ok() {
            self.canvas.live_undone();
            // Nor does the next arrow press go on with a run it took part of.
            self.nudge_run = self.nudge_run.saturating_add(1);
        }
        // What waits for what was seen before it is called off ([`shown`]).
        let edits = matches!(&admission, Ok(Admission::Pending { .. }));
        if admission.is_ok() && moves_history(tool) || edits && authority.caller() != Caller::Ui {
            self.turns += 1;
        }
        if let Ok(Admission::Pending { admitted, spec }) = &admission {
            let title = registry.get(spec).map_or(*spec, |s| s.title);
            self.pending.push(PendingEntry { tx: admitted.tx, tool: spec, title, caller: authority.caller(), run: authority.run(), shown: 0, said: None });
        }
        admission
    }

    /// The title of the pending edit an undo that did `outcome` withdrew here and now (#669): it
    /// leaves History, and the undo itself, when that is what was withdrawn, gives back what it
    /// took out of the selection.
    pub(crate) fn withdrawn(&mut self, outcome: &Outcome) -> Option<&'static str> {
        let tx = outcome.value.get("withdrawn").and_then(Value::as_u64);
        let withdrawn = self.pending.iter().find(|p| Some(p.tx.get()) == tx).map(|p| p.title);
        self.withdrew = withdrawn.is_some();
        if let Some(map) = self.session.view().0 {
            for p in self.pending.iter().filter(|p| Some(p.tx.get()) == tx) {
                self.canvas.select.give_back(map, p.tx);
            }
        }
        self.pending.retain(|p| self.session.state(p.tx).is_some_and(|s| matches!(s, TxState::Open | TxState::Sealed | TxState::Committing)));
        withdrawn
    }

    /// Runs the engine's lanes and commits what was admitted and shown at least once, in
    /// admission order; announces failures and notices (edits go to the recovery folder only;
    /// `.fmap` files are written only when the user saves: D170). The scheduler's work runs on the
    /// engine's lanes ([`engine`]); a blocked oldest result can use the commit's inline path
    /// after canvas paint reports surfaces and feeds this frame's pen. This frame finishes
    /// the batches that came back
    /// (their results published: a sealed stroke's stored result changes the view, so its tiles
    /// are drawn again) and takes the next. The tail lane computes the open land stroke's tail
    /// while the pen is down, and, with wet tails on (off in the editor), each sealed
    /// land stroke's final revision after pen-up (#328 PR 3b1); the bulk lane computes sealed strokes' stored results (and deep
    /// edits') and looks while anything waits, the pen is up and every pending edit was shown.
    /// Then what is ready commits, and the bulk lane takes the look of the land the last stroke
    /// painted, if the engine asks for it (wet tails on, #592): that one job also while the pen is
    /// down, so a stroke begun before it is done gets its edge.
    /// With a recovery folder the commits' disk wait is off the frame ([`disk`]): an edit commits
    /// when the write that held it comes back, first of all here, and the frame's end sends the next.
    pub(crate) fn settle(&mut self) {
        let written = self.adopt_write_on_frame();
        let written = self.setup_settled(written);
        self.outcomes(written);
        let waiting = self.session.pending().any(|(_, s)| s != TxState::Open);
        let gated = (self.pending.is_empty() && !waiting) || self.pending.iter().any(|p| p.shown == 0);
        // The clock is read only when the gate is open, as it always was: a test's clock steps a
        // frame at each reading.
        let now = |e: &Editor| e.host.monotonic.now().as_secs_f64() * 1000.0;
        let began = if gated { 0.0 } else { now(self) };
        self.engine.next_frame();
        // The frame's own finish: the only one that waits, and only for a paced bulk batch due now
        // (tests, #552), within the deadline a save would wait; with no pace set it never blocks.
        let done = self.engine.arrived(self.engine.wait_within.unwrap_or(ENGINE_DRAIN_WITHIN));
        self.finish_engine_results(done);
        // Sealed land strokes get no final revision in the editor (#328 PR 3b1): wet tails stay off
        // on every route (see `wet_tails_override`), unless a test or the budgets program turns
        // them on. Set at every settle, so an adopted session follows too.
        let wet = self.wet_tails_override.unwrap_or(false);
        if self.session.wet_tails() != wet {
            self.session.set_wet_tails(wet);
        }
        // After a thread could not be started, a few frames pass before the next take.
        let backing_off = self.engine.backoff > 0;
        self.engine.backoff = self.engine.backoff.saturating_sub(1);
        // The tail lane: the open stroke's tail while the pen is down, then its final after pen-up.
        if (self.painting.is_open() || self.session.finals_due()) && !backing_off {
            self.take_engine_work(Lane::Tail);
        }
        // Asked for at an earlier commit, and not taken then.
        self.take_warm_look();
        if gated {
            return;
        }
        if waiting && !self.painting.is_open() && !backing_off {
            self.take_engine_work(Lane::Bulk);
        }
        let worked = now(self);
        // With a recovery folder this takes the next write, and the commit comes back with it.
        let settled = self.commit_or_send();
        // The land a stroke just committed to: its look, now that the stroke's final has gone.
        self.take_warm_look();
        let committed = now(self);
        // Bounded: read by the budgets program, never by the app.
        if self.settle_times.len() < 4096 {
            self.settle_times.push([worked - began, committed - worked]);
        }
        // A Start's setup takes its own step's settlement and moves on (R5 V8a, ruling 7).
        let settled = self.setup_settled(settled);
        self.outcomes(settled);
    }

    /// Finishes the batches the engine's lanes handed back so far, never waiting (a paced bulk
    /// batch, in tests, is held until its frame), recovers those lost, and says once when work
    /// lost again and again was given up (AGENTS.md rule 15).
    fn finish_engine_work(&mut self) {
        let done = self.engine.polled();
        self.finish_engine_results(done);
    }

    /// Finishes `done`, the batches handed back, as [`Editor::finish_engine_work`] says.
    fn finish_engine_results(&mut self, done: Vec<fantasymapcraft_engine::WorkDone>) {
        for done in done {
            // Refused only when taken from a session this one replaced: nothing of it is used.
            let _ = self.session.finish_work(done);
        }
        self.session.finish_abandoned();
        let given_up = self.session.lane_counts().given_up;
        if given_up > self.engine.given_up_said {
            self.engine.given_up_said = given_up;
            self.warn(tr("Some of the map's work stopped unexpectedly three times in a row and was given up: a land may be left undrawn, the stroke being drawn may not be shown until it is lifted, and an edit it was making was not kept."));
        }
    }

    /// Save and close: waits for every engine batch out, then finishes it, so a commit never
    /// computes inline what a batch is computing (`Session::settle` stops before such an edit).
    /// The frame blocks here, and only here, when an edit waits for a batch out: at most
    /// [`ENGINE_DRAIN_WITHIN`] for all of them; an edit whose batch is still out then stays
    /// pending, and the save or close says so. Said first ([`Editor::engine_wait_said`]).
    pub(crate) fn drain_engine(&mut self) {
        self.finish_engine_work();
        if !self.session.awaits_work_out() {
            return;
        }
        self.say_engine_wait();
        self.engine.wait(self.engine.wait_within.unwrap_or(ENGINE_DRAIN_WITHIN));
        self.finish_engine_work();
    }

    fn say_engine_wait(&mut self) {
        self.say(tr("Finishing the map's work before saving or closing…"));
    }

    /// Before a save or close that settles everything (fix round 2): whether it goes on now. It
    /// does when no edit waits for an engine batch out, or when the wait was said on an earlier
    /// frame; otherwise the wait is said and the save or close goes on `then` on the frame after
    /// the next, once a frame saying it is drawn, where [`Editor::drain_engine`] waits.
    pub(crate) fn engine_wait_said(&mut self, then: engine::AfterWait) -> bool {
        self.finish_engine_work();
        if !self.session.awaits_work_out() {
            self.engine.after_wait = None;
            return true;
        }
        match self.engine.after_wait {
            Some(d) if d.then == then && d.adoption == self.adoptions && d.frames == 0 => {
                self.engine.after_wait = None;
                true
            }
            _ => {
                self.say_engine_wait();
                self.engine.after_wait = Some(engine::Deferred { then, adoption: self.adoptions, frames: 1 });
                false
            }
        }
    }

    /// The save or close said to wait for the engine's batches, once its frame was drawn: dropped
    /// when another map was adopted since, and a save whose label draft is gone since (it was
    /// asked to add the name first: a plain save was not asked for this way).
    pub(crate) fn go_on_after_wait(&mut self) {
        let Some(d) = self.engine.after_wait else { return };
        if d.adoption != self.adoptions {
            self.engine.after_wait = None;
            return;
        }
        if d.frames > 0 {
            self.engine.after_wait = Some(engine::Deferred { frames: d.frames - 1, ..d });
            return;
        }
        match d.then {
            engine::AfterWait::Save { .. } if !self.labeling.as_ref().is_some_and(|l| l.draft.is_some()) => {}
            engine::AfterWait::Save { as_new } => self.save(as_new),
            engine::AfterWait::CloseSave => self.answer_close(CloseChoice::Save),
        }
        // Only the wait dispatched: one said again meanwhile stays.
        if self.engine.after_wait == Some(d) {
            self.engine.after_wait = None;
        }
        self.end_agreement();
    }

    /// Takes `lane`'s next batch, if any is due and none is out, and starts it on a thread of its
    /// own. A thread that cannot be started runs nothing: its batch goes back to the session
    /// unstarted, its work due again (never counted as lost), and is taken again after a few
    /// frames, twice as many after each failure in a row; said once, until one starts again.
    fn take_engine_work(&mut self, lane: Lane) {
        if self.engine.backoff > 0 {
            return;
        }
        match self.session.take_work(lane, WorkBudget::default()) {
            Ok(Some(batch)) => self.start_engine_batch(batch),
            Ok(None) => {}
            Err(e) => self.warn(message(&e.message())),
        }
    }

    /// Takes the look the engine asks for after a land stroke's commit (`Session::take_warm_look`,
    /// #592), if it is due and the bulk lane is free.
    fn take_warm_look(&mut self) {
        if self.engine.backoff == 0
            && let Some(batch) = self.session.take_warm_look()
        {
            self.start_engine_batch(batch);
        }
    }

    /// Starts `batch` on a thread of its own ([`Editor::take_engine_work`]).
    fn start_engine_batch(&mut self, batch: fantasymapcraft_engine::WorkBatch) {
        match self.engine.start(batch) {
            Ok(()) => {
                self.engine.start_failed = false;
                self.engine.backoff_next = 0;
            }
            Err((why, batch)) => {
                // Refused only for a batch of another session, which this one cannot be.
                let _ = self.session.finish_work(batch.unstarted());
                self.engine.backoff_next = (self.engine.backoff_next.saturating_mul(2)).clamp(1, engine::MAX_BACKOFF);
                self.engine.backoff = self.engine.backoff_next;
                if !std::mem::replace(&mut self.engine.start_failed, true) {
                    self.warn(trf("The map's work could not be started: {why}. It is tried again in a moment; nothing is lost.", &[("why", &why)]));
                }
            }
        }
    }

    /// What settled, through the editor's normal handling: History's pending entries, the depth
    /// warning's offer, notices and failures said (a commit moves the committed view, so the
    /// selection is pruned and the file is behind until its next write). Settling and Retry's
    /// `Session::resolve` (R5 V3d) both come here.
    pub(crate) fn outcomes(&mut self, settled: Vec<Settled>) {
        self.answer_agents(&settled);
        let mut admitted_said: Vec<(fantasymapcraft_base::TxId, (String, bool))> = self.pending.iter().filter_map(|p| Some((p.tx, p.said.clone()?))).collect();
        self.pending.retain(|p| self.session.state(p.tx).is_some_and(|s| matches!(s, TxState::Open | TxState::Sealed | TxState::Committing)));
        // Everything this settlement says, in one message: the live region holds one, so a later
        // commit or failure never replaces what an earlier one said (#490).
        // Each part with whether it describes the session rather than an object or an edit.
        // Edits made together commit a frame apart (#328): while nothing else was said, the next
        // one's message goes on from the last one's.
        let going_on = self.going_on.take().filter(|g| self.said.as_ref().is_some_and(|(text, _)| *text == g.text));
        let unchanged = going_on.as_ref().map_or(0, |g| g.parts.len());
        let (mut parts, mut bad) = going_on.map(|g| (g.parts, g.bad)).unwrap_or_default();
        for s in settled {
            match s {
                Settled::Committed(c) => {
                    self.canvas.select.let_go(c.tx);
                    // The depth warning's offer follows the last commit: a settle, or a stroke
                    // that leaves its stack shallower, takes it away.
                    if let Some(offer) = SettleOffer::of(&c.outcome.value) {
                        self.settle_offer = Some(offer);
                    } else if c.outcome.value.get("settle_advice").is_none() && c.outcome.value.get("settled").is_some() {
                        self.settle_offer = None;
                    }
                    let left = self.left_fills_told(&c.outcome.value);
                    if left.is_some() {
                        // One line for all of them, which takes the place of the one before.
                        parts.retain(|(text, _)| self.fills_said.as_ref() != Some(text));
                    }
                    let notices: Vec<(String, bool)> = c
                        .outcome
                        .notices
                        .iter()
                        .filter(|n| left.is_none() || !switched_off(n))
                        .map(|n| (crate::panels::finish::told(n, &c.outcome.value, self.session.map()), session_notice(n)))
                        .filter(|(n, _)| n != fantasymapcraft_engine::session::NOT_SAVED || self.host.app.is_some())
                        .chain(left.clone().map(|text| (text, true)))
                        .collect();
                    if left.is_some() {
                        self.fills_said = left;
                    }
                    let moved = self.moved_text(&c.outcome.value);
                    // An undo or a redo says what it moved.
                    let outside = if moved.is_none() { self.outside_told(&c.outcome.value, &c.patches) } else { None };
                    if !notices.is_empty() || moved.is_some() || outside.is_some() {
                        parts.extend(moved.map(|text| (text, false)));
                        // What was said at admission leads, so a notice never replaces it (#454);
                        // but an edit that changed nothing ("already has that name") did not do
                        // what its text says, so its notices alone are said. A warning stays.
                        let head = admitted_said.iter().position(|(tx, _)| *tx == c.tx).map(|i| admitted_said.swap_remove(i).1);
                        if let Some((text, warned)) = head.filter(|(_, warned)| *warned || !c.patches.is_empty()) {
                            parts.push((text, false));
                            bad |= warned;
                        }
                        parts.extend(notices);
                        parts.extend(outside.map(|text| (text, false)));
                    }
                }
                Settled::Failed { tx, error } => {
                    // What it did is taken back.
                    self.turns += 1;
                    parts.push((self.told(&error.message()), false));
                    bad = true;
                    if let Some(map) = self.session.view().0 {
                        self.canvas.select.give_back(map, tx);
                    }
                }
                Settled::InDoubt { tx, error, .. } => {
                    self.turns += 1;
                    parts.push((self.told(&error.message()), false));
                    bad = true;
                    // The map shown stays the one after the undo until Retry decides it, so what
                    // that took out of the selection is out of it: said, without saying "Undone".
                    if self.canvas.select.holds(tx)
                        && let Some(i) = admitted_said.iter().position(|(t, _)| *t == tx)
                    {
                        parts.push((admitted_said.swap_remove(i).1.0, false));
                    }
                }
            }
        }
        // A notice about the session that several commits bring (not saved to disk, each time) is
        // said once, last; every other part is said as often as it came, since two equal texts
        // can be about two objects or two edits.
        let said: Vec<&str> = parts
            .iter()
            .enumerate()
            .filter(|(i, (part, session))| !*session || !parts.iter().skip(i + 1).any(|(p, _)| p == part))
            .map(|(_, (p, _))| p.as_str())
            .collect();
        let text = said.join(" ");
        if parts.len() > unchanged && !text.is_empty() {
            if bad { self.warn(text.clone()) } else { self.say(text.clone()) }
        }
        if !text.is_empty() && !self.pending.is_empty() && parts.len() <= MAX_GOING_ON {
            self.going_on = Some(GoingOn { text, parts, bad });
        }
    }

    /// Marks every pending entry as shown (the end of a frame).
    pub(crate) fn shown(&mut self) {
        for p in &mut self.pending {
            p.shown = p.shown.saturating_add(1);
        }
    }

    /// Undoes the last edit; a change Properties shows on the map and has not sent (#651) is the
    /// last, and is put back instead.
    pub fn undo(&mut self) {
        self.arranging = None;
        if self.drop_drafts() {
            return self.say(tr("The change shown on the map was put back."));
        }
        if let Some(run) = self.last_run().filter(|_| !self.pending.is_empty()) {
            return self.undo_run(run);
        }
        // An automation client's request is taken back as a whole (UX concept §7), and so is a run.
        match self.next_group(|h| h.undo_steps().collect::<Vec<_>>().into_iter().rev().collect()) {
            Some(first) => self.run(UNDO_TO, json!({ "command": first })),
            None => self.run("history.undo", Value::Null),
        }
    }

    /// The run the last edit made belongs to, pending or not; `None` after an undo.
    pub(crate) fn last_run(&self) -> Option<u64> {
        let history = self.session.history();
        match self.pending.last() {
            Some(p) => p.run,
            None if history.redo_steps().next().is_some() => None,
            None => history.undo_steps().next_back()?.origin.run,
        }
    }

    /// Undoes run `run`, whose last edits are pending: those not being written yet are withdrawn,
    /// then the rest goes in one step.
    fn undo_run(&mut self, run: u64) {
        while let Some(p) = self.pending.last().filter(|p| p.run == Some(run)) {
            let tx = p.tx;
            if self.session.state(tx) != Some(TxState::Sealed) {
                break;
            }
            self.run("history.undo", Value::Null);
            if self.pending.last().is_some_and(|p| p.tx == tx) {
                return;
            }
        }
        let first = self.session.history().undo_steps().rev().take_while(|s| s.origin.run == Some(run)).last().map(|s| s.command.get());
        // The last one is being written, or none is left pending: an undo waits for a write, then
        // takes it too.
        if self.last_run() == Some(run) {
            match first {
                Some(first) => self.run(UNDO_TO, json!({ "command": first })),
                None => self.run("history.undo", Value::Null),
            }
        }
    }

    /// The furthest step of the request or run whose steps come next, in the order `steps` gives;
    /// `None` when the next step is of neither or stands alone, or an edit is pending.
    fn next_group(&self, steps: impl Fn(&fantasymapcraft_engine::History) -> Vec<&Step>) -> Option<u64> {
        if !self.pending.is_empty() {
            return None;
        }
        let steps = steps(self.session.history());
        let first = steps.first()?;
        steps.iter().take_while(|s| together(first, s)).skip(1).last().map(|s| s.command.get())
    }

    pub fn redo(&mut self) {
        match self.next_group(|h| h.redo_steps().collect()) {
            Some(last) => self.run(REDO_TO, json!({ "command": last })),
            None => self.run("history.redo", Value::Null),
        }
    }

    /// Sets the paper to the one called `key` in the lists: a built-in preset's id, or another package's ([`packages::paper_key`]).
    pub fn set_paper(&mut self, key: &str) {
        let (pack, preset) = packages::paper_of(key);
        if pack != looks::BASICS_PACK {
            self.run("paper.set", json!({ "pack": pack, "preset": preset }));
            return;
        }
        // A map from before `basics` keeps to the pack it took its papers from, which has the same ones.
        let new = self.session.view().0.is_some_and(|m| m.packs().iter().any(|r| r.id.as_str() == looks::BASICS_PACK));
        let pack = if new { looks::BASICS_PACK } else { looks::DEVELOPMENT_PACK };
        self.run("paper.set", json!({ "pack": pack, "preset": preset }));
    }

    /// Fills the polygon placed on the canvas as land (`land.fill_polygon`), or warns if fewer
    /// than 3 points are placed.
    pub fn fill_polygon(&mut self) {
        if self.steps.active == Some(StepsKind::LandPolygon) {
            self.finish_steps();
        } else {
            self.warn(tr(StepsKind::LandPolygon.too_few_message()));
        }
    }

    /// Activates a point-by-point canvas tool (`land.fill_polygon`, `route.draw`, `river.draw`,
    /// `realm.draw`, `scatter.fill`, `surface.draw`), putting other tools away, giving focus and announcing it.
    pub(crate) fn activate_steps(&mut self, kind: StepsKind) {
        self.leave_steps();
        self.drop_brush();
        self.placing = None;
        if !self.leave_label_tool() {
            return;
        }
        self.canvas.pan = false;
        self.canvas.points.cancel();
        self.canvas.points.clear_handles();
        self.steps.activate(kind);
        if kind == StepsKind::Area {
            self.steps.area_for(self.active_core());
        }
        if kind == StepsKind::Outline && self.outline.is_none() {
            let seed = next_seed(self.session.view().0.map_or(0, |m| m.meta().seed.0));
            self.outline = Some(crate::panels::outline::Outlined::new(seed));
        }
        // Taken in the Water layer, it makes a lake; in the Land layer, land.
        if kind == StepsKind::Outline {
            let water = self.outlines_lakes(self.active_core());
            if let Some(o) = &mut self.outline {
                o.for_water(water);
            }
        }
        let kept_history = kind == StepsKind::Fill && self.sheet == Some(Sheet::History);
        if kind == StepsKind::Fill {
            // History stays open beside the canvas, as with every other steps tool; otherwise open
            // the Symbols sheet in multi-select mode so slots can be chosen immediately.
            if self.sheet == Some(Sheet::History) {
                self.focus = Some(Focus::Canvas);
            } else {
                self.tool_opens_symbols();
                self.focus = Some(if self.steps.mix.is_empty() { Focus::SheetStart } else { Focus::Canvas });
            }
        } else {
            self.leave_sheet_tool();
            self.focus = Some(Focus::Canvas);
        }
        let hint = if kept_history {
            StepsKind::fill_activation_hint_without_sheet()
        } else if kind == StepsKind::Outline && self.outline_is_lake() {
            "Lake: drag a shape, or click or Space to place points; the map shows the lake it makes. Enter keeps it, Escape discards it; its bank and wander are on the context bar (F6), the seed in Properties."
        } else if kind == StepsKind::Road && self.kind() == Some(MapKind::City) {
            "Street: choose how wide on the context bar (F6); drag to draw and release to finish; or click or Space to place points, then Enter or double-click to finish. A drag adds to placed points; Escape cancels."
        } else if self.draws_pool() {
            "Pool: drag round it and release to finish; or click or Space to place points, then Enter or double-click to finish. Shallow or deep is on the context bar (F6). Escape cancels."
        } else if kind == StepsKind::Area && self.kind() == Some(MapKind::Battle) {
            "Area: choose flagstone, planks, earth, grass, water, a pit, or on Ground bog or stone, on the context bar (F6), then drag from corner to corner, or place two corners by click or Space; or choose Corners there to go corner by corner or drag round it. On Ground it lies under the rooms, but inside a room on its floor; on Floors always on the floors. Escape cancels."
        } else if kind == StepsKind::Room {
            "Room: drag from corner to corner, with Shift for a square; or place two corners by click or Space. Its floor and walls are on the context bar (F6), and Corners there goes corner by corner. Escape cancels."
        } else {
            kind.activation_hint()
        };
        self.say_hint(format!("{}: {}", self.steps_name(kind), tr(self.steps_hint(kind))), tr(hint));
    }

    /// How to use the tool `kind`, in few words: with a rectangle to draw, how that is done.
    pub(crate) fn steps_hint(&self, kind: StepsKind) -> &'static str {
        if self.draws_rect() { "Drag from corner to corner; Shift makes a square. Escape cancels." } else { kind.short_hint() }
    }

    /// Adds a point (map units) to the active steps tool and announces the count in the live region.
    pub(crate) fn add_steps_point(&mut self, p: [f64; 2]) {
        if !self.steps.is_active() || self.steps_refused() {
            return;
        }
        match self.steps.active {
            Some(StepsKind::Houses) => return self.build_houses(p, None),
            Some(StepsKind::Opening) => return self.put_opening(p),
            Some(StepsKind::Erase) => return self.erase_at(p),
            Some(StepsKind::Join) => return self.join_at(p),
            Some(StepsKind::Restyle) => return self.restyle_at(p),
            Some(StepsKind::Table) => return self.put_table(p),
            _ => {}
        }
        let p = self.on_lattice(p);
        if self.draws_rect() {
            return self.rect_corner(p);
        }
        self.keep_awaited_now();
        if std::mem::take(&mut self.steps.measured) {
            self.steps.points.clear();
        }
        self.steps.points.push(p);
        let n = self.steps.points.len().to_string();
        let placed = trf("Point {n} placed.", &[("n", &n)]);
        let so_far = self.measuring().map(|m| format!("{placed} {m}"));
        self.say(so_far.unwrap_or(placed));
    }

    /// Moves the active steps tool's point `i` to `p` (map units).
    pub(crate) fn move_steps_point(&mut self, i: usize, p: [f64; 2]) {
        let p = self.on_lattice(p);
        if let Some(at) = self.steps.points.get_mut(i)
            && *at != p
        {
            *at = p;
            // A point moved after Enter is worked on again: the next one goes on from it.
            self.steps.measured = false;
            if let Some(said) = self.measuring() {
                self.say(said);
            }
        }
    }

    /// Removes the active steps tool's point `i` and announces what remains.
    pub(crate) fn remove_steps_point_at(&mut self, i: usize) {
        if i < self.steps.points.len() {
            self.steps.points.remove(i);
            self.steps.measured = false;
            self.say(trf("Removed point {i}: {n} left.", &[("i", &(i + 1).to_string()), ("n", &self.steps.points.len().to_string())]));
        }
    }

    /// Removes the last placed point from the active steps tool and announces what remains.
    pub(crate) fn remove_steps_point(&mut self) {
        if self.steps.points.pop().is_some() {
            self.steps.measured = false;
            let n = self.steps.points.len().to_string();
            self.say(trf("Point removed: {n} left.", &[("n", &n)]));
        }
    }

    /// Commits the active steps tool through its registered command (one undo step), or refuses
    /// with a warning message if fewer than the required points have been placed.
    pub(crate) fn finish_steps(&mut self) {
        // Each click of the Houses tool is done at once: there is nothing to finish.
        let Some(kind) = self.steps.active.filter(|k| !k.acts_at_once()) else { return };
        if self.steps_refused() {
            return;
        }
        let enough = self.steps.points.len() >= self.steps.least_points();
        if enough && self.steps.closing() && crate::canvas::steps::in_line(&self.steps.points) {
            self.warn(tr("The points lie on one line, so they enclose nothing. Place one beside it."));
            return;
        }
        if kind == StepsKind::Fill {
            let pts = self.steps.points.clone();
            self.submit_fill(None, Some(pts));
            return;
        }
        if self.steps.points.len() < self.steps.least_points() {
            if self.draws_rect() {
                return self.warn(tr("Drag from corner to corner, or place one corner and then the one across from it."));
            }
            self.warn(if kind == StepsKind::Outline && self.outline_is_lake() {
                tr("Draw a shape, or place at least 3 points, to make a lake of it.")
            } else {
                tr(kind.too_few_message())
            });
            return;
        }
        if kind == StepsKind::Outline {
            return self.keep_outline();
        }
        if kind == StepsKind::LandArea {
            return self.area_for_land_drawn();
        }
        if kind == StepsKind::Measure {
            if let Some(said) = self.measuring() {
                self.steps.measured = true;
                self.say(said);
            }
            return;
        }
        let pts: Vec<Value> = self.steps.points.iter().map(|p| json!([p[0], p[1]])).collect();
        let mut params = match kind {
            StepsKind::LandPolygon => json!({ "rings": [pts] }),
            StepsKind::Outline => return,
            StepsKind::Road => {
                let reach = self.canvas.snap_reach_mu();
                let snap = json!({ "snap": { "reach": reach } });
                let class = self.road_class().as_param();
                let mut params = json!({ "class": class, "steps": pts, "ends": { "first": snap, "last": snap } });
                if let Some(width) =
                    self.session.view().0.and_then(|m| self.steps.widths.of_road(fantasymapcraft_tools::route::usual_width(m, self.road_class().stored())))
                {
                    params["width"] = json!(width);
                }
                params
            }
            StepsKind::River => {
                let usual = self.session.view().0.map_or(0.0, fantasymapcraft_tools::river::usual_width);
                // An end let go beside a river or a lake joins it, as a road's end joins a road.
                let snap = json!({ "snap": { "reach": self.canvas.snap_reach_mu() } });
                json!({ "steps": pts, "preset": self.steps.widths.of_river(usual), "ends": { "first": snap, "last": snap } })
            }
            StepsKind::Realm => json!({
                // Document data, not translated UI text; `realm.draw` requires a non-empty name.
                "name": "Realm",
                "colour": self.steps.realm_role().as_str(),
                "rings": [pts],
            }),
            StepsKind::Fill | StepsKind::Houses => return,
            StepsKind::Wall => json!({ "steps": pts, "closed": !self.steps.wall_open }),
            StepsKind::Area => {
                let mut params = json!({
                    "kind": self.area_kind(),
                    "outline": pts,
                    "curve": if self.steps.area_smooth && !self.draws_rect() { "smooth" } else { "straight" },
                });
                // On a Battle map's Floors tab it goes on the floors; on Ground the command says by the rooms.
                if self.area_core() == CoreKind::BattleFloors {
                    params["core"] = json!(CoreKind::BattleFloors.id());
                } else if self.draws_pool() {
                    // As the Water brush lays it, its edge and its bank.
                    params["roughness"] = json!(self.painting.biome.wash(Brush::Water).roughness);
                }
                params
            }
            StepsKind::Pier => self.steps.pier.params(pts),
            StepsKind::Room | StepsKind::BattleWall | StepsKind::Cut | StepsKind::Split => match self.plan_params(kind, pts) {
                Some(params) => params,
                None => return,
            },
            StepsKind::Cave | StepsKind::Tunnel => self.cave_params(kind, pts),
            StepsKind::Opening | StepsKind::Erase | StepsKind::Join | StepsKind::Restyle | StepsKind::Table | StepsKind::Measure | StepsKind::LandArea => {
                return;
            }
        };
        if let Some(core) = self.steps_into(kind) {
            self.name_worked(&mut params, core);
            // What it is drawn over gives way, as to a brush, whichever layer it goes into.
            if kind == StepsKind::Area && params.get("layer").is_some() && self.kind() == Some(MapKind::Battle) {
                params["cuts"] = json!(true);
            }
        }
        let size = self.rect_size();
        if let Some(value) = self.edit(kind.tool_id(), params) {
            self.steps.points.clear();
            let msg = match kind {
                StepsKind::LandPolygon => tr("Drew land.").to_owned(),
                StepsKind::Outline => return,
                StepsKind::Road => {
                    let class = tr(self.road_class().label());
                    match value.get("junctions").and_then(Value::as_u64).unwrap_or(0) {
                        0 => trf("Drew {class}.", &[("class", class)]),
                        1 => trf("Drew {class}, joined at 1 junction.", &[("class", class)]),
                        n => trf("Drew {class}, joined at {n} junctions.", &[("class", class), ("n", &n.to_string())]),
                    }
                }
                StepsKind::River => {
                    let joined = self.river_joins(&value, [None; 2]);
                    [Some(tr("Drew river.").to_owned()), Some(Self::river_flows(&value, self.steps.widths.even)), joined]
                        .into_iter()
                        .flatten()
                        .collect::<Vec<_>>()
                        .join(" ")
                }
                StepsKind::Realm => trf("Drew realm in colour {n}.", &[("n", &(self.steps.realm_colour + 1).to_string())]),
                StepsKind::Fill | StepsKind::Houses => return,
                // Its towers and gates, or why they did not come, are the command's own notices.
                StepsKind::Wall if self.steps.wall_open => tr("Drew a town wall.").to_owned(),
                StepsKind::Wall => tr("Drew a town wall round the town.").to_owned(),
                StepsKind::Area => {
                    let kind = tr(fantasymapcraft_tools::surface::kind_name(self.area_kind()));
                    let floors = value.get("core").and_then(Value::as_str) == Some(CoreKind::BattleFloors.id());
                    let deep = self.area_kind() == fantasymapcraft_doc::SurfaceKind::DeepWater;
                    let drew = match (size, floors) {
                        (_, false) if self.draws_pool() => tr(if deep { "Drew a deep pool." } else { "Drew a shallow pool." }).to_owned(),
                        (Some(size), true) => trf("Drew {kind}, {size}, on the floors.", &[("kind", kind), ("size", &size)]),
                        (Some(size), false) => trf("Drew {kind}, {size}.", &[("kind", kind), ("size", &size)]),
                        (None, true) => trf("Drew {kind}, on the floors.", &[("kind", kind)]),
                        (None, false) => trf("Drew {kind}.", &[("kind", kind)]),
                    };
                    match crate::canvas::biome::over_water(self.area_kind(), &value) {
                        Some(more) => format!("{drew} {more}"),
                        None => drew,
                    }
                }
                StepsKind::Pier => {
                    let out = value.get("out_m").and_then(Value::as_f64).unwrap_or(0.0);
                    trf("Built a pier {n} metres out into the water.", &[("n", &format!("{out:.0}"))])
                }
                StepsKind::Room | StepsKind::BattleWall => self.plan_drawn(kind, size.as_deref()),
                StepsKind::Cut | StepsKind::Split => self.plan_cut(kind, &value),
                StepsKind::Cave | StepsKind::Tunnel => self.cave_dug(kind, &value),
                StepsKind::Opening | StepsKind::Erase | StepsKind::Join | StepsKind::Restyle | StepsKind::Table | StepsKind::Measure | StepsKind::LandArea => {
                    return;
                }
            };
            self.say_edit(msg);
        }
    }

    /// The core layer what the points placed with `kind` make goes into, where it may have a layer of a person's own; an area drawn within a
    /// Battle map's rooms goes on their floors.
    pub(crate) fn steps_into(&self, kind: StepsKind) -> Option<CoreKind> {
        let map = self.session.view().0?;
        match kind {
            StepsKind::Room | StepsKind::BattleWall | StepsKind::Cut | StepsKind::Split | StepsKind::Houses => None,
            StepsKind::Area if self.area_core() != CoreKind::BattleFloors => {
                let curve = (self.steps.area_smooth && !self.draws_rect()).then_some(fantasymapcraft_tools::route::Curve::Smooth);
                fantasymapcraft_tools::surface::drawn_into(map, &self.steps.points, curve, self.area_kind()).ok()
            }
            _ => Some(self.drawn_core(kind, map.kind())),
        }
    }

    /// The tab's layers the tool in hand draws into as its points are placed ([`Editor::steps_into`] for them all, once they are).
    fn steps_core(&self) -> Option<CoreKind> {
        let kind = self.steps.active.filter(|kind| kind.draws())?;
        match kind {
            StepsKind::Room | StepsKind::BattleWall | StepsKind::Opening | StepsKind::Cut | StepsKind::Split | StepsKind::Restyle | StepsKind::Houses => None,
            StepsKind::Outline if self.outlining_lake() => Some(CoreKind::WorldWater),
            _ => Some(self.drawn_core(kind, self.kind()?)),
        }
    }

    /// Why the tool in hand places no point: its layer is locked or hidden.
    pub(crate) fn steps_blocked(&self) -> Option<String> {
        self.worked_blocked(self.steps_core()?, false)
    }

    /// Whether that is so, said.
    fn steps_refused(&mut self) -> bool {
        self.steps_core().is_some_and(|core| self.refused_there(core, false))
    }

    /// Finishes a freehand path, or appends it to clicked points; Fill uses its preview lane.
    pub(crate) fn finish_fill_lasso(&mut self, points: Vec<[f64; 2]>) {
        if self.steps_refused() {
            return;
        }
        if self.steps.is_fill() {
            self.submit_fill(Some(points), None);
        } else if self.steps.active == Some(StepsKind::Houses) {
            if let (Some(&from), Some(&to)) = (points.first(), points.last()) {
                self.build_houses(from, Some(to));
            }
        } else if self.steps.active.is_some_and(StepsKind::accepts_lasso) {
            self.keep_awaited_now();
            if std::mem::take(&mut self.steps.measured) {
                self.steps.points.clear();
            }
            let extending = !self.steps.points.is_empty();
            let tolerance = 1.5 * self.canvas.snap_reach_mu() / crate::canvas::steps::SNAP_PT;
            let reach = 1200.0 / self.canvas.zoom_percent();
            let start = self.steps.points.last().map_or(0, |last| {
                points
                    .iter()
                    .take_while(|p| {
                        let dx = p[0] - last[0];
                        let dy = p[1] - last[1];
                        dx * dx + dy * dy <= reach * reach
                    })
                    .count()
            });
            let mut points = points[start..].to_vec();
            let round = self.steps.closing() && self.steps.active != Some(StepsKind::Fill);
            if !extending && round {
                crate::canvas::steps::trim_closing_overshoot(&mut points, reach);
            }
            let mut points = crate::canvas::steps::thin_path(&points, tolerance);
            if self.steps.active == Some(StepsKind::Measure) {
                // As its clicked points, on a Battle map's lattice.
                points = points.into_iter().map(|p| self.on_lattice(p)).collect();
                points.dedup();
            }
            self.steps.points.extend(points);
            if self.steps.active == Some(StepsKind::Outline) {
                // Shown as land, not kept: Enter keeps it.
                self.say(trn("Shape drawn: {n} point.", "Shape drawn: {n} points.", self.steps.points.len() as u64));
            } else if extending {
                self.say(tr("Added the drag to the placed points. Press Enter or double-click to finish; Escape cancels."));
            } else {
                self.finish_steps();
                if !self.steps.points.is_empty() && !self.steps.measured {
                    self.steps.points.clear();
                    let reason = self.said.as_ref().map(|(s, _)| s.clone()).unwrap_or_default();
                    self.warn(format!("{reason} {}", tr("The shape's points were dropped.")));
                }
            }
        }
    }

    /// Validates and commits a symbol fill (`scatter.fill`) for a `lasso` or `polygon` area.
    /// Checks with the read-only `scatter.preview` command first so an area too small or masked
    /// for the chosen symbols is refused without mutating the document (AGENTS.md rules 14, 15).
    fn submit_fill(&mut self, lasso: Option<Vec<[f64; 2]>>, polygon: Option<Vec<[f64; 2]>>) {
        if self.steps.mix.is_empty() {
            self.warn(tr("Choose at least one symbol before filling."));
            return;
        }
        if let Some(pts) = &lasso
            && pts.len() < 3
        {
            self.warn(tr("The lasso is too small: drag round the area to fill."));
            return;
        }
        if let Some(pts) = &polygon
            && pts.len() < StepsKind::Fill.min_points()
        {
            self.warn(tr(StepsKind::Fill.too_few_message()));
            return;
        }
        if self.setting() {
            self.refuse_while_setting();
            return;
        }
        let kind = self.kind().unwrap_or(MapKind::World);
        let core = self.drawn_core(StepsKind::Fill, kind);
        let mix = self.steps.fill_mix();
        let map_seed = self.session.view().0.map_or(0, |m| m.meta().seed.0);
        self.steps.fill_seq = self.steps.fill_seq.wrapping_add(1);
        let seed = next_seed(map_seed ^ self.steps.fill_seq.wrapping_mul(0x9e37_79b9_7f4a_7c15));
        let mut params = json!({
            "mix": mix,
            "core": core.id(),
            "seed": seed,
        });
        if let Some(size) = self.next_factor(&sizes::Of::Fill) {
            params["size"] = json!([size, size]);
        }
        if let Some(density) = self.steps.fill_density {
            params["density"] = json!(density);
        }
        self.name_worked(&mut params, core);
        if let Some(pts) = lasso {
            let coords: Vec<Value> = pts.iter().map(|p| json!([p[0], p[1]])).collect();
            params["lasso"] = Value::Array(coords);
        } else if let Some(pts) = polygon {
            let coords: Vec<Value> = pts.iter().map(|p| json!([p[0], p[1]])).collect();
            params["polygon"] = json!([coords]);
        } else {
            return;
        }
        // Dry-run via registered `scatter.preview` so degenerate, locked, off-land or too-small
        // areas refuse cleanly without committing an empty FillArea object; pass the preview's
        // stamp to `scatter.fill` so the commit is tied to what the preview checked.
        let authority = self.authority();
        let cancel = CancelToken::new();
        let call = Call { invocation: None, authority: &authority, cancel: &cancel, progress: &NoProgress };
        let registry = self.registry.clone();
        let stamp = match registry.admit(&mut self.session, "scatter.preview", json!({ "fill": params }), &call) {
            Ok(Admission::Done(outcome)) => {
                let placed = outcome.value.get("placed").and_then(Value::as_u64).unwrap_or(0);
                if placed == 0 {
                    let masked = outcome.value.get("report").and_then(|r| r.get("masked")).and_then(Value::as_u64).unwrap_or(0);
                    let msg = if masked > 0 && kind == MapKind::City {
                        tr("No symbols fit in that area: streets, water or other filled areas take it.")
                    } else if masked > 0 && kind == MapKind::Battle {
                        tr("No symbols fit in that area: rooms, laid floors, water, rock, walls or what stands there take it.")
                    } else if masked > 0 {
                        tr("No symbols fit in that area: it lies off land, or water, roads, places or names take it.")
                    } else {
                        tr("The area is too small for the chosen symbols.")
                    };
                    self.warn(msg);
                    return;
                }
                if let Some(s) = outcome.value.get("seed").and_then(Value::as_u64) {
                    params["seed"] = json!(s);
                }
                outcome.value.get("stamp").filter(|s| !s.is_null()).cloned()
            }
            // `scatter.preview` is read-only, so it is answered at once; were it ever left to run
            // later, the commit would go unchecked and unstamped: nothing is placed and the
            // points stay for another try (#443).
            Ok(Admission::Pending { .. }) => {
                self.warn(tr("The area could not be checked, so nothing was filled. Try again."));
                return;
            }
            Err(r) => {
                let mut text = self.told(&r.message());
                if let Some(note) = r.status.and_then(|s| s.note()) {
                    text = format!("{text} {}", trf("Not finished: {what}", &[("what", &message(&note))]));
                }
                self.warn(text);
                return;
            }
        };
        if let Some(stamp) = stamp {
            params["stamp"] = stamp;
        }
        if let Some(value) = self.edit(StepsKind::Fill.tool_id(), params) {
            self.steps.points.clear();
            let placed = value.get("placed").and_then(Value::as_u64).unwrap_or(0);
            let count = message(&Message::plural("{n} symbol", "{n} symbols", placed));
            self.say_edit(self.placed_where(core, trf("Filled area with {count}.", &[("count", &count)])));
        }
    }

    /// Whether the Symbols sheet chooses a mix (Fill with symbols, the Scatter brush) rather than a
    /// symbol to place.
    pub(crate) fn mixing(&self) -> bool {
        self.steps.is_fill() || self.painting.brush == Some(Brush::Scatter)
    }

    /// Toggles `slot` in the mix (Fill with symbols' and the Scatter brush's) and announces the
    /// updated count.
    pub(crate) fn toggle_fill_slot(&mut self, slot: String) {
        let label = crate::panels::library::slot_label(&slot);
        let scatter = self.painting.brush == Some(Brush::Scatter);
        if self.steps.has_fill_slot(&slot) {
            let mix = &self.steps.mix;
            self.mix.rows_go(|i| mix.get(i).is_some_and(|r| r.slot() == Some(slot.as_str())));
        }
        match self.steps.toggle_fill_slot(&slot, (self.session.view().0, self.session.loaded())) {
            Some(added) => {
                let n = self.steps.fill_slots().len().to_string();
                let text = match (added, scatter) {
                    (true, false) => "Added {symbol} to fill mix ({n} selected).",
                    (false, false) => "Removed {symbol} from fill mix ({n} selected).",
                    (true, true) => "Added {symbol} to the scatter mix ({n} selected).",
                    (false, true) => "Removed {symbol} from the scatter mix ({n} selected).",
                };
                self.say(trf(text, &[("symbol", &label), ("n", &n)]));
            }
            None => {
                let max = fantasymapcraft_doc::object::MAX_MIX.to_string();
                self.warn(trf("A fill holds at most {n} symbols.", &[("n", &max)]));
            }
        }
    }

    /// Clears all slots chosen for Fill with symbols and announces it.
    pub(crate) fn clear_fill_slots(&mut self) {
        if !self.steps.mix.is_empty() {
            self.mix.rows_go(|_| true);
            self.steps.clear_fill_slots();
            self.say(tr("Cleared fill mix."));
        }
    }

    /// Finish an interrupted placement through the same command before changing context.
    pub(crate) fn leave_steps(&mut self) {
        let Some(kind) = self.steps.active else { return };
        if !matches!(kind, StepsKind::Road | StepsKind::River | StepsKind::Realm | StepsKind::Area | StepsKind::Cave | StepsKind::Tunnel) {
            if kind == StepsKind::Outline && !self.steps.points.is_empty() {
                let note = if self.outline_is_lake() { tr("The lake was not kept.") } else { tr("The outline was not kept.") };
                self.steps.leave_note = Some((note.to_owned(), false));
            }
            if kind == StepsKind::LandArea && !self.steps.points.is_empty() {
                self.steps.leave_note = Some((tr("The area for land was not finished; its points were dropped.").to_owned(), true));
            }
            self.steps.deactivate();
            return;
        }
        if let Some(points) = self.canvas.take_steps_drag() {
            self.finish_fill_lasso(points);
            if self.steps.points.is_empty() {
                self.steps.leave_note = self.said.clone();
            }
        }
        if !self.steps.points.is_empty() {
            if self.steps.points.len() >= self.steps.least_points() {
                self.finish_steps();
                // A refusal is retained in the announcement; never silently claim a finish.
                self.steps.leave_note = self.said.clone();
                if !self.steps.points.is_empty() {
                    let reason = self.said.as_ref().map(|(s, _)| s.as_str()).unwrap_or_default();
                    self.steps.leave_note = Some((format!("{reason} {}", tr("The shape could not be finished; its points were dropped.")), true));
                }
            } else {
                self.steps.leave_note = Some((tr("Too few points to finish: the points were dropped.").to_owned(), true));
            }
        }
        self.steps.deactivate();
    }

    pub(crate) fn say_steps_note(&mut self) {
        let Some((note, bad)) = self.steps.leave_note.take() else { return };
        let (text, bad) = match self.said.take() {
            Some((said, worse)) if said != note => (format!("{note} {said}"), bad || worse),
            _ => (note, bad),
        };
        self.set_said(text, bad);
    }

    /// Cancels the active steps tool (Escape, Put away), discarding any unplaced points with no change
    /// to the map and returning to Select.
    pub(crate) fn cancel_steps(&mut self) {
        let Some(kind) = self.steps.active else { return };
        let had_points = !self.steps.points.is_empty() && !self.steps.measured;
        if kind == StepsKind::Outline && had_points {
            self.steps.points.clear();
            return self.say_outline(&trf("Discarded: the map is as it was. {tool} is still in hand.", &[("tool", self.steps_name(kind))]));
        }
        self.steps.deactivate();
        if kind == StepsKind::LandArea {
            return self.back_to_generate(tr("No area drawn. Generate is in hand again."));
        }
        if kind == StepsKind::Fill && self.sheet_of_tool {
            self.leave_sheet_tool();
            self.focus = Some(Focus::Canvas);
        }
        let tool = self.steps_name(kind);
        let msg = if had_points { trf("{tool} cancelled.", &[("tool", tool)]) } else { trf("{tool} ended.", &[("tool", tool)]) };
        self.say(msg);
    }

    /// Symbol slots currently chosen for Fill with symbols (tests).
    pub fn fill_slots(&self) -> Vec<String> {
        self.steps.fill_slots()
    }

    /// Points currently placed in the active steps tool, in map units (tests).
    pub fn steps_points(&self) -> &[[f64; 2]] {
        &self.steps.points
    }

    /// Snap reach in map units at the canvas's current zoom (for `route.draw` ends; tests).
    pub fn snap_reach_mu(&self) -> f64 {
        self.canvas.snap_reach_mu()
    }

    /// The route class chosen on the Road tool's context bar (tests).
    pub fn road_class(&self) -> RoadClass {
        self.steps.class_on(self.kind().unwrap_or(MapKind::World))
    }

    /// The realm colour role chosen on the Realm tool's context bar (`realm_1` to `realm_8`; tests).
    pub fn realm_colour(&self) -> &'static str {
        self.steps.realm_role().as_str()
    }

    /// Arms `slot` for placing on the canvas (D166 J3): puts other tools away, gives the canvas
    /// the keyboard and announces the symbol and target layer in the live region.
    pub(crate) fn arm_symbol(&mut self, slot: String) {
        self.drop_brush();
        self.leave_steps();
        if !self.leave_label_tool() {
            return;
        }
        self.leave_sheet_tool();
        self.canvas.pan = false;
        self.canvas.points.cancel();
        self.canvas.points.clear_handles();
        let label = crate::panels::library::slot_label(&slot);
        let layer = self.kind().map(|k| self.worked_name(self.symbol_core(&slot, k))).unwrap_or_default();
        self.placing = Some(slot);
        self.focus = Some(Focus::Canvas);
        let armed = trf("Placing {symbol} in {layer}: click or press Space on the map to place it; Escape ends.", &[("symbol", &label), ("layer", &layer)]);
        match self.place_blocked() {
            Some(why) => self.say(format!("{armed} {why}")),
            None => {
                let short = trf("Placing {symbol} in {layer}: {how}", &[("symbol", &label), ("layer", &layer), ("how", tr(PLACE_HINT))]);
                self.say_hint(short, armed);
            }
        }
    }

    /// Disarms the armed symbol (Escape, Put away) and announces the return to Select.
    pub(crate) fn disarm_symbol(&mut self) {
        if let Some(slot) = self.placing.take() {
            let label = crate::panels::library::slot_label(&slot);
            self.say(trf("{symbol} put away: Select is in hand.", &[("symbol", &label)]));
        }
    }

    /// The variant seed the canvas's next placement gives `symbol.place` (R5 V5a), so the ghost
    /// shows the variant a click places: from the map's seed, how many objects the newest view
    /// holds (so a map opened again does not repeat the last session's variants) and this
    /// session's placements (so a placement that leaves the count as it was still moves on).
    pub(crate) fn place_seed(&self) -> u64 {
        let map = self.session.view().0;
        let map_seed = map.map_or(0, |m| m.meta().seed.0);
        let objects = map.map_or(0, |m| m.objects().len() as u64);
        let mixed = start::next_seed(map_seed ^ 0x5bd1_e995_7f4a_7c15 ^ objects.wrapping_mul(0xc2b2_ae3d_27d4_eb4f));
        start::next_seed(mixed ^ self.place_seq.wrapping_mul(0x9e37_79b9_7f4a_7c15))
    }

    /// Why the armed symbol cannot be placed where a click would put it, said instead of drawing
    /// its ghost (rule 15): the layer it goes into is locked, which `symbol.place` refuses. Read
    /// from the newest view, as the ghost is ([`Self::update_ghost`]) and as a click's
    /// `symbol.place` runs, so the two agree while a lock or unlock is pending.
    pub(crate) fn place_blocked(&self) -> Option<String> {
        let (slot, kind) = (self.placing.as_ref()?, self.kind()?);
        let core = self.symbol_core(slot, kind);
        let one = || {
            self.worked_locked(core)
                .then(|| trf("The {layer} layer is locked: a click places nothing there. Unlock it in Layers.", &[("layer", &self.worked_name(core))]))
        };
        self.worked_blocked(core, false).or_else(one)
    }

    /// Makes the armed symbol's ghost (R5 V5a) when its slot, seed, layer or the view changed:
    /// `derive::instance_list` (the function the map's drawing of a placed symbol goes through) for
    /// what [`Editor::place_armed_symbol`] would place, with the layer's size, anchored at the
    /// map's origin. Drawn only, never committed; no command runs for it.
    pub(crate) fn update_ghost(&mut self) {
        let (Some(slot), Some(kind)) = (self.placing.clone(), self.kind()) else {
            self.ghost = None;
            return;
        };
        let seed = self.place_seed();
        let core = self.symbol_core(&slot, kind);
        let (map, view) = self.session.view();
        let facing = self
            .canvas
            .lead()
            .filter(|_| self.faces_street())
            .and_then(|[x, y]| fantasymapcraft_geom::GridPoint::from_mu(fantasymapcraft_base::Mu(x), fantasymapcraft_base::Mu(y)).ok());
        let scale = self.next_factor(&sizes::Of::Place(crate::panels::library::group_of(&slot))).unwrap_or(1.0);
        let scale = (f64::from(fantasymapcraft_doc::object::SCALE_ONE) * scale).round() as u32;
        // On a Battle map it is shown where the click puts it.
        let stepped = self.snapper().filter(|s| s.lattice.is_some()).zip(self.canvas.lead()).map(|(s, at)| s.at(at));
        let own = map.and_then(|m| self.worked_on(m, core));
        let key = GhostKey { slot, seed, core, layer: own, view, facing, scale };
        if self.ghost.as_ref().is_some_and(|(k, _)| *k == key) {
            if kind == MapKind::Battle {
                self.ghost_to = stepped;
            }
            return;
        }
        let mut ghost_to = stepped;
        let blocked = self.worked_blocked(core, false).is_some();
        let made = (|| {
            // Into a layer the map does not have yet it goes as into an empty one.
            let with = map.filter(|m| m.lacks_core(core)).and_then(|m| m.with_core(core, next_layer(m)?).ok());
            let map = with.as_ref().or(map)?;
            let layer = own.or(map.layer(core).map(|l| l.insert_into))?;
            // No ghost over a locked layer: the click would place nothing ([`Self::place_blocked`]).
            if blocked || map.layer(core).is_some_and(|l| l.is_locked(layer)) {
                return None;
            }
            let look = self.session.look()?;
            let seed = fantasymapcraft_base::Seed(seed);
            let choice = match crate::panels::library::slot_and_pack(&key.slot) {
                (slot, Some(pack)) => {
                    crate::panels::library::one_of((Some(map), self.session.loaded()), pack, slot, crate::panels::library::mode_of(kind), seed)?
                }
                (slot, None) => {
                    let slot = fantasymapcraft_pack::SlotId::new(slot).ok()?;
                    fantasymapcraft_doc::SymbolChoice::Slot { slot: fantasymapcraft_tools::symbol::slot_ref(&slot).ok()?, variant_seed: seed }
                }
            };
            let mut placement = fantasymapcraft_doc::Xform { scale, ..fantasymapcraft_doc::Xform::at(fantasymapcraft_geom::GridPoint::new(0, 0)) };
            // As `symbol.place` turns and moves it; what it refuses, the click says.
            if let Some(at) = facing
                && let Ok(Some((to, _))) = fantasymapcraft_tools::facing::beside_street(
                    map,
                    self.session.packs(),
                    Some(look),
                    layer,
                    &choice,
                    fantasymapcraft_doc::Xform { scale, ..fantasymapcraft_doc::Xform::at(at) },
                )
            {
                let (x, y) = to.point().to_mu();
                ghost_to = Some([x.0, y.0]);
                placement.rotation = to.rotation;
            }
            let cancel = CancelToken::new();
            let mut work = fantasymapcraft_derive::Work::new(fantasymapcraft_derive::Budget::default(), &cancel, &NoProgress);
            Some(fantasymapcraft_derive::instance_list(
                self.session.packs(),
                look,
                Some(map),
                &choice,
                &placement,
                map.effective_scale(layer, false),
                &mut work,
            ))
        })();
        let ghost = match made {
            Some(Ok(Some((list, covers)))) => Some(crate::canvas::overlay::PlaceGhost { list, covers }),
            Some(Err(e)) => {
                self.warn(trf("The symbol's preview could not be made: {why}", &[("why", &message(&e.message()))]));
                None
            }
            _ => None,
        };
        self.ghost = Some((key, ghost));
        self.ghost_to = ghost_to;
    }

    /// Whether the armed symbol can turn to face a street: a building of a City map.
    pub(crate) fn can_face_street(&self) -> bool {
        self.kind() == Some(MapKind::City) && self.placing.as_deref().is_some_and(crate::panels::library::is_building)
    }

    /// Whether the armed symbol turns to face the nearest street when it is placed.
    pub(crate) fn faces_street(&self) -> bool {
        self.face_street && self.can_face_street()
    }

    /// The armed symbol's ghost, anchored at the map's origin, if it draws (tests).
    pub fn symbol_ghost(&self) -> Option<&crate::canvas::overlay::PlaceGhost> {
        self.ghost.as_ref().and_then(|(_, g)| g.as_ref())
    }

    /// Where the canvas drew the armed symbol's ghost last frame: its anchor, in map units (tests).
    pub fn canvas_ghost_at(&self) -> Option<[f64; 2]> {
        self.canvas.ghost_at()
    }

    /// Places the armed symbol at `at` (map units) via the registered `symbol.place` command
    /// (rule 14), into the active layer when it accepts symbols else the slot's natural layer,
    /// with the variant seed its ghost showed.
    pub(crate) fn place_armed_symbol(&mut self, at: [f64; 2]) {
        let (Some(slot), Some(kind)) = (self.placing.clone(), self.kind()) else { return };
        let core = self.symbol_core(&slot, kind);
        if self.refused_there(core, false) {
            return;
        }
        let label = crate::panels::library::slot_label(&slot);
        let seed = self.place_seed();
        let (kind_of_thing, pack) = crate::panels::library::slot_and_pack(&slot);
        let mut params = json!({ "slot": kind_of_thing, "x": at[0], "y": at[1], "core": core.id(), "seed": seed, "face_street": self.faces_street() });
        if let Some(pack) = pack {
            params["pack"] = json!(pack);
        }
        let of = sizes::Of::Place(crate::panels::library::group_of(params["slot"].as_str().unwrap_or_default()));
        if let Some((_, c)) = self.next_colour(&of) {
            params["colour"] = json!(crate::panels::colours::hex(*c));
        }
        if let Some(size) = self.next_factor(&of) {
            params["scale"] = json!(size);
        }
        // On a Battle map a prop goes by Snap to grid (D263 1a, D339).
        if kind == MapKind::Battle {
            params["snap"] = json!(self.steps.battle.snap());
        }
        self.name_worked(&mut params, core);
        if let Some(value) = self.edit("symbol.place", params) {
            self.place_seq = self.place_seq.wrapping_add(1);
            let street = value.get("faces").and_then(Value::as_u64).and_then(fantasymapcraft_base::ObjectId::from_raw);
            let street = street.and_then(|id| self.session.map()?.object(id)).map(|o| o.content().name.clone());
            let (hidden, layer) = (self.worked_hidden(core), self.worked_name(core));
            self.say_edit(match street {
                _ if hidden => trf("Placed {symbol} in {layer}, but the layer is hidden.", &[("symbol", &label), ("layer", &layer)]),
                Some(street) => trf("Placed {symbol} in {layer}, facing {street}.", &[("symbol", &label), ("layer", &layer), ("street", &street)]),
                None => trf("Placed {symbol} in {layer}.", &[("symbol", &label), ("layer", &layer)]),
            });
        }
    }

    /// The symbol slot currently armed for placing on the canvas, if any (tests).
    pub fn armed_symbol(&self) -> Option<&str> {
        self.placing.as_deref()
    }

    /// How many times the Symbols sheet started a thumbnail render batch (tests).
    pub fn symbol_thumbnail_builds(&self) -> u64 {
        self.library.builds()
    }

    /// How many symbol thumbnails are cached and ready to draw (tests).
    pub fn symbol_thumbnails_ready(&self) -> usize {
        self.library.ready_count()
    }

    /// The worker thread id that built the cached symbol thumbnails, once finished (tests).
    pub fn symbol_thumbnails_worker_thread(&self) -> Option<std::thread::ThreadId> {
        self.library.worker_thread()
    }

    /// Waits at most `within` for the symbol thumbnail worker to finish (tests).
    pub fn wait_for_symbol_thumbnails(&mut self, within: std::time::Duration) -> bool {
        self.library.wait(within)
    }

    /// Where the map point `p` (map units) was on screen last frame: for driving the canvas by
    /// pointer in tests and tools.
    pub fn screen_of(&self, p: [f64; 2]) -> egui::Pos2 {
        self.canvas.screen_of(p)
    }

    /// The frame cap (decision C6): with a present mode that does not wait for the display
    /// (`AutoNoVsync`), the most frames a second the editor asks for while it draws strokes (work
    /// that draws none asks for at most 60); `None` with vsync, which paces frames itself.
    pub fn set_frame_cap(&mut self, hz: Option<f64>) {
        self.frame_cap_hz = hz.filter(|h| h.is_finite() && *h >= 1.0);
    }

    /// Keeps (or stops keeping) what [`Editor::canvas_frame_check`] needs: a copy of every
    /// canvas tile (drawn again now). For tests.
    pub fn record_canvas_frames(&mut self, on: bool) {
        self.canvas.record_frames(on);
    }

    /// While recording, whether each frame the GPU canvas composites from now on is checked (a
    /// read-back and a reference: slow on a software renderer). For tests.
    pub fn check_canvas_frames(&mut self, on: bool) {
        self.canvas.check_frames(on);
    }

    /// The GPU canvas's last frame, checked: the target read back, `gpu::reference` of the frame
    /// it built from the same tiles and overlays, and the frame (E1.7). `None` off the GPU path,
    /// when not recording, or when nothing was composited since the last check. For tests.
    pub fn canvas_frame_check(&mut self) -> Option<Result<crate::canvas::gpu::FrameCheck, String>> {
        self.canvas.check_frame()
    }

    /// Caps the GPU canvas's atlas slots (a small atlas without a small budget). For tests.
    pub fn cap_canvas_atlas_slots(&mut self, cap: Option<u32>) {
        self.canvas.cap_atlas_slots(cap);
    }

    /// How many of the GPU canvas's tiles are held split at the land layer. For tests.
    pub fn canvas_split_tiles(&self) -> usize {
        self.canvas.split_tiles()
    }

    /// Every frame the GPU canvas composited and checked since the last call (egui may run a frame
    /// in more than one pass). For tests.
    pub fn canvas_frame_checks(&mut self) -> Vec<Result<crate::canvas::gpu::FrameCheck, String>> {
        self.canvas.frame_checks()
    }

    /// Whether the canvas asked for another frame last frame (a tile to draw, a stroke drying).
    pub fn canvas_wants_frame(&self) -> bool {
        self.canvas.wants_frame
    }

    /// How many times the canvas built a view's display list (its tiles' and the navigator's).
    /// For tests.
    pub fn canvas_builds(&self) -> u64 {
        self.canvas.builds()
    }

    /// What the display list the canvas keeps for its tiles holds, in bytes (0 when none is kept).
    /// For tests.
    pub fn canvas_listed_bytes(&self) -> u64 {
        self.canvas.listed_bytes()
    }

    /// How many strokes the GPU canvas draws wet.
    pub fn canvas_wet_strokes(&self) -> usize {
        self.canvas.wet_count()
    }

    /// Why the canvas's last frame was simplified (wet strokes not drawn), if it was.
    pub fn canvas_simplified(&self) -> Option<&str> {
        self.canvas.simplified.as_deref()
    }

    /// How many canvas tiles are kept.
    pub fn canvas_tiles(&self) -> usize {
        self.canvas.tile_count()
    }

    /// Tests: a digest of core layer `core`'s tab picture (R5 V3g), if it has one.
    pub fn layer_picture_digest(&self, core: fantasymapcraft_doc::CoreKind) -> Option<[u8; 32]> {
        self.canvas.layer_picture_digest(core)
    }

    /// How the canvas draws, and why on the CPU.
    pub fn canvas_route(&self) -> &crate::canvas::gpu::Route {
        self.canvas.route()
    }

    /// The GPU canvas's atlas slots (0 on the CPU path).
    pub fn canvas_atlas_slots(&self) -> usize {
        self.canvas.atlas_slots()
    }

    /// What the GPU canvas shows: the map area its target holds, its pixels read back (waits for
    /// the device) and how it is shown; `None` on the CPU path. For tests and tools.
    pub fn canvas_picture(&self) -> Option<Result<crate::canvas::Shown, String>> {
        self.canvas.picture()
    }

    /// Tests: keeps a copy of each CPU tile's pixels as it is drawn (every tile is drawn again),
    /// for [`Editor::canvas_tile_at`].
    pub fn keep_canvas_tile_copies(&mut self, on: bool) {
        self.canvas.keep_tile_copies(on);
    }

    /// Tests: the finest CPU tile on screen last frame, drawn from the session's newest view (or
    /// the scale candidate drawn in its place, D217), whose area holds map point `p` (map units): its area and a copy of its pixels, while
    /// [`Editor::keep_canvas_tile_copies`] is on.
    pub fn canvas_tile_at(&self, p: [f64; 2]) -> Option<(fantasymapcraft_geom::GridRect, fantasymapcraft_derive::Pixels)> {
        self.canvas.tile_copy_at(self.canvas_view(self.session.view().1), p)
    }

    /// The view the canvas's tiles are drawn from for the session's `view`: a scale candidate's
    /// while one is of it (D217, [`draft::Candidate`]), else `view` itself.
    fn canvas_view(&self, view: fantasymapcraft_derive::ViewId) -> fantasymapcraft_derive::ViewId {
        self.canvas.candidate.as_ref().filter(|c| c.of == view).map_or(view, |c| c.view)
    }

    /// Tests: the open map's session and every later one draw and hit labels in `fonts` from now
    /// on, as if the host had given them; the map and its views are kept.
    pub fn use_fonts(&mut self, fonts: &'static fantasymapcraft_derive::Fonts) {
        self.host.fonts = fonts;
        let session = std::mem::replace(&mut self.session, Session::new());
        self.session = session.with_fonts(fonts);
    }

    /// The text of the label being typed with the Label tool, if one is (tests).
    pub fn label_draft(&self) -> Option<&str> {
        self.labeling.as_ref().and_then(|l| l.draft.as_ref()).map(|d| d.text.as_str())
    }

    /// Tests: the rolled paper's picture on the canvas ([`Canvas::rolled_picture`]).
    #[doc(hidden)]
    pub fn rolled_picture(&self) -> Option<(fantasymapcraft_geom::GridRect, &fantasymapcraft_derive::Pixels, u64)> {
        self.canvas.rolled_picture()
    }

    /// Tests: the bytes the canvas holds for the rolled paper.
    #[doc(hidden)]
    pub fn rolled_bytes(&self) -> u64 {
        self.canvas.rolled_bytes()
    }

    /// What the canvas says its drawing does not show as asked, over the tiles on screen.
    pub fn canvas_notices(&self) -> Vec<String> {
        self.canvas.notices.iter().map(|t| t.text.clone()).collect()
    }

    // ---- editor commands (menus and keys) -------------------------------------------------

    /// Runs an editor command by its keymap id.
    pub(crate) fn command(&mut self, id: &str) {
        // While a Start sets up its map, only the view and the regions' focus (R5 V8a).
        if self.refused_while_setting(id) {
            return self.refuse_while_setting();
        }
        // The start screen over a map holds the editor's commands back: New map, Open, the menus and Help only.
        if !matches!(id, "file.new" | "file.open" | "file.packages" | "focus.menus" | "view.shortcuts") && !id.starts_with("help.") && self.screen_shown() {
            return self.refuse_on_screen();
        }
        // What Properties shows on the map and has not sent (#651) is kept before anything but a look
        // around; undo, a save and a close see to it themselves.
        // Scales being changed are kept only by their own release (D217): another map, or none,
        // drops them instead.
        if matches!(id, "file.new" | "file.open" | "file.close") {
            self.drop_scaling();
        }
        if !matches!(id, "edit.undo" | "file.save" | "file.save_as" | "file.close") && !id.starts_with("view.") {
            self.settle_drafts();
        }
        if self.menu_has(id) || self.waits_for_click(id) || self.shows_selection_first(id) {
            return;
        }
        // What is chosen now is chosen after a click that still waits, which must not undo it when it is answered.
        if id.starts_with("edit.") && !matches!(id, "edit.undo" | "edit.redo") {
            self.canvas.select.drop_clicks();
        }
        match id {
            "file.new" => self.open_screen(),
            "file.open" => {
                self.stop_waiting();
                self.open();
            }
            "file.close" if self.session.map().is_some() => self.close(),
            "file.save" => self.save(false),
            "file.save_as" => self.save(true),
            "file.export" if self.session.map().is_some() => self.open_sheet(Sheet::Export),
            "file.packages" => self.open_packages(),
            "edit.undo" if self.session.map().is_some() => self.undo(),
            "edit.redo" if self.session.map().is_some() => self.redo(),
            "edit.commands" => self.open_search(),
            "edit.all_commands" => self.open_sheet(Sheet::Commands),
            "layer.0" => {
                if self.on_battle_map() {
                    self.focus = Some(Focus::Grid);
                }
            }
            "edit.copy" if self.session.map().is_some() => self.copy_selection(),
            "edit.paste" if self.session.map().is_some() => self.paste(),
            "edit.arrangements" if self.session.map().is_some() => self.toggle_arrangements(),
            "edit.duplicate" if self.session.map().is_some() => self.duplicate_selection(),
            "edit.group" if self.session.map().is_some() => self.group_selection(),
            // Delete on a focused point handle removes that point (D166 J6, R5 V6b).
            "edit.delete" if self.point_has_keyboard() => self.delete_focused_point(),
            // F2 and Delete on a row of the tree of Layers are the row's (R5 V3e).
            "edit.delete" if self.tree_has_keyboard() => self.delete_row(),
            "edit.rename" if self.tree_has_keyboard() => self.rename_row(),
            "layers.move_up" | "layers.move_down" if self.tree_has_keyboard() => self.move_row(id == "layers.move_up"),
            "edit.delete" if self.session.map().is_some() => self.delete_selection(),
            "edit.rename" if self.session.map().is_some() => self.rename_selection(),
            "edit.points" if self.session.map().is_some() => self.enter_point_editing(),
            "view.history" => self.toggle_sheet(Sheet::History),
            // The start screen has no side panel to show them in.
            "view.shortcuts" if self.screen_shown() || self.session.map().is_none() => self.open_help(HelpPage::Shortcuts),
            "view.shortcuts" => self.toggle_sheet(Sheet::Shortcuts),
            "help.update" => self.open_update(),
            _ if self.help_command(id) => {}
            "view.zoom_in" => self.canvas.zoom_by_key(2.0),
            "view.zoom_out" => self.canvas.zoom_by_key(0.5),
            "view.fit" => self.canvas.refit(),
            "view.hide_panels" => self.panels_hidden = !self.panels_hidden,
            "view.dim_layers" => self.toggle_dim(),
            "view.peek_roll" => self.toggle_peek(),
            "view.snap" => self.toggle_snap(),
            "layer.next" => self.enter_layer(self.layer.saturating_add(1), Focus::FirstTool),
            "layer.previous" => self.enter_layer(self.layer.saturating_sub(1), Focus::FirstTool),
            "focus.next_region" | "focus.previous_region" => self.cycle_region(id == "focus.next_region"),
            "focus.menus" => self.focus = Some(Focus::Menus),
            "tool.select" if self.session.map().is_some() => self.choose_select(),
            "edit.select_all" if self.session.map().is_some() => self.select_all(),
            "edit.select_like" if self.session.map().is_some() => self.select_like(),
            "edit.select_none" if self.session.map().is_some() => self.select_none(),
            "edit.crop" => self.ask_crop(),
            "tool.generate" if self.session.map().is_some() => self.take_generate_tool(),
            "tool.outline" if self.session.map().is_some() => self.activate_tool("land.outline"),
            "tool.eraser" if self.session.map().is_some() => self.toggle_eraser(),
            "tool.land_brush" if self.session.map().is_some() => self.choose_brush(Brush::Land),
            "brush.smaller" | "brush.bigger" => self.resize_brush(id == "brush.bigger"),
            // With a brush in hand it is the brushes; else what the context-menu key opens, for a keyboard that has none.
            "brush.picker" if !self.has_brushes() || self.painting.brush.is_none() => self.ask_menu(None),
            "brush.picker" => self.open_picker(None),
            other => {
                if let Some(n) = other.strip_prefix("layer.").and_then(|n| n.parse::<usize>().ok()) {
                    self.enter_layer(n.saturating_sub(1), Focus::FirstTool);
                }
            }
        }
    }

    pub(crate) fn open_sheet(&mut self, sheet: Sheet) {
        if self.sheet.is_none() {
            self.sheet_return = self.canvas.region_focus.or(Some(Focus::Tab(self.layer)));
        }
        self.sheet = Some(sheet);
        self.sheet_of_tool = false;
        self.focus = Some(Focus::SheetStart);
    }

    /// Closes the open sheet; focus goes back to where it was when the sheet opened.
    pub(crate) fn close_sheet(&mut self) {
        if matches!(self.sheet, Some(Sheet::Dress | Sheet::Generate)) {
            self.release_proposal();
        }
        if self.sheet == Some(Sheet::Export) {
            self.export.failed = None;
        }
        if self.sheet.take().is_some() {
            // Of the tabs the one entered since.
            let back = self.sheet_return.take().map(|back| if matches!(back, Focus::Tab(_)) { Focus::Tab(self.layer) } else { back });
            self.focus = back.or(Some(Focus::Tab(self.layer)));
        }
    }

    fn toggle_sheet(&mut self, sheet: Sheet) {
        if self.sheet.as_ref() == Some(&sheet) {
            self.close_sheet();
        } else {
            self.open_sheet(sheet);
        }
    }

    /// Enters core layer `i` (03-editor §5): its tools appear in the tray and `focus` takes the
    /// keyboard (the tray from a shortcut, the tab itself from the tab list's arrows);
    /// announced, since the change may come from a shortcut. Switching tabs drops any point handles
    /// and live drag.
    pub(crate) fn enter_layer(&mut self, i: usize, focus: Focus) {
        self.enter_layer_inner(i, focus, true);
    }

    /// Enters core layer `i` because the user selected an object there (D21): keeps that newly
    /// selected object's point handles alive while dropping any earlier drag.
    pub(crate) fn enter_layer_for_selection(&mut self, i: usize, focus: Focus) {
        self.enter_layer_inner(i, focus, false);
    }

    fn enter_layer_inner(&mut self, i: usize, focus: Focus, dismiss_points: bool) {
        let cores = self.cores();
        let Some(core) = cores.get(i) else { return };
        if self.layer != i {
            // The Paper sheet is about that layer alone.
            if self.sheet == Some(Sheet::Paper) {
                self.sheet = None;
                self.sheet_left = Some(Sheet::Paper);
            }
            self.placing = None;
            // What was looked for on the tab before hides nothing on this one.
            self.library.forget_search();
            if !self.leave_label_tool() {
                return;
            }
            self.leave_steps();
            // The brushes belong to the land layer.
            self.drop_brush();
            self.leave_sheet_tool();
            if dismiss_points {
                self.canvas.points.dismiss(&self.canvas.select);
            } else {
                self.canvas.points.cancel();
            }
        }
        self.layer = i;
        let (core, entered) = (*core, trf("Entered {layer}.", &[("layer", tr(core.english_name()))]));
        // Not as a thing there is selected, which is what is spoken of then.
        if core == CoreKind::WorldWater && dismiss_points && !self.lake_tool {
            self.say(format!("{entered} {}", tr("To make a lake, choose Land, then its Eraser, and rub out some land.")));
        } else {
            self.say(entered);
        }
        self.focus = Some(focus);
    }

    /// Takes Select (`V`, the tray; D157): puts the brush, steps tool or armed symbol away, gives
    /// the canvas the keyboard and says how to select.
    pub(crate) fn choose_select(&mut self) {
        self.drop_brush();
        self.leave_steps();
        self.placing = None;
        if !self.leave_label_tool() {
            return;
        }
        self.leave_sheet_tool();
        self.canvas.pan = false;
        self.canvas.points.cancel();
        self.focus = Some(Focus::Canvas);
        let mode = self.canvas.select.settings.mode;
        let whole = format!(
            "{} {}",
            tr("Select: click an object, or press Space at the cursor, to select it; Shift adds or removes; Escape clears."),
            trf("{mode}: {hint}", &[("mode", mode.name()), ("hint", &mode.hint(&self.canvas.select.finish_chord))])
        );
        self.say_hint(format!("{}: {}", tr("Select"), mode.hint(&self.canvas.select.finish_chord)), whole);
    }

    /// Whether Select is the tool in hand on an open map: the context bar then holds its switch,
    /// an F6 stop (V2d).
    pub(crate) fn select_in_hand(&self) -> bool {
        self.session.map().is_some()
            && self.painting.brush.is_none()
            && !self.steps.is_active()
            && self.placing.is_none()
            && self.labeling.is_none()
            && !self.canvas.pan
            && !self.tracing()
            && !self.proposing()
    }

    /// Whether a tool that draws is in hand: what is selected is set aside meanwhile, its marks hidden and Properties the tool's.
    pub(crate) fn sets_selection_aside(&self) -> bool {
        self.session.map().is_some() && !self.canvas.pan && !self.select_in_hand() && !self.canvas.select.chosen_now
    }

    /// Once a frame: with another tool in hand than before, what was selected is an old selection.
    pub(crate) fn note_tool(&mut self) {
        let sheet = self.sheet.clone().filter(|_| self.tracing() || self.proposing());
        let now = (self.painting.brush, self.steps.active, self.placing.clone(), self.labeling.is_some(), sheet);
        if self.tool_was != now {
            self.tool_was = now;
            self.canvas.select.chosen_now = false;
        }
    }

    /// Whether `id`, which changes what is selected, is held back because that is set aside: Select takes the tool's place, so
    /// it is seen what a second press goes for.
    fn shows_selection_first(&mut self, id: &str) -> bool {
        // A row of Layers and a point's handle that have the keyboard are what Delete is for, not the selection.
        if id == "edit.delete" && (self.tree_has_keyboard() || self.point_has_keyboard()) {
            return false;
        }
        // A door or window selected alone is one too.
        let n = self.canvas.select.len() + usize::from(self.canvas.select.opening().is_some());
        if !matches!(id, "edit.delete" | "edit.duplicate" | "edit.group") || n == 0 || !self.sets_selection_aside() {
            return false;
        }
        self.choose_select();
        self.say(if n == 1 {
            tr("Select is in hand again and shows what was selected before: the same key once more goes for that.").to_owned()
        } else {
            trf("Select is in hand again and shows the {n} objects selected before: the same key once more goes for them.", &[("n", &n.to_string())])
        });
        true
    }

    /// Ctrl A (V2d): takes Select in hand (its card and outlines show only there), then every
    /// unlocked, shown object of the active layer, said with what was left out.
    pub(crate) fn select_all(&mut self) {
        self.drop_brush();
        self.leave_steps();
        self.placing = None;
        if !self.leave_label_tool() {
            return;
        }
        self.leave_sheet_tool();
        self.canvas.pan = false;
        let said = match self.session.view() {
            (Some(map), _) => self.canvas.select.all(map),
            (None, _) => return,
        };
        self.say(said);
    }

    /// Lets go of everything selected, whatever tool is in hand, which stays; the map is as it was.
    pub(crate) fn select_none(&mut self) {
        let Some(map) = self.session.view().0 else { return };
        let said = if self.canvas.select.none(map) { tr("Selection cleared.") } else { tr("Nothing is selected.") };
        self.say(said);
    }

    /// What selecting them is called ([`crate::canvas::select::Select::like_words`]).
    pub(crate) fn like_words(&self) -> String {
        self.session.view().0.map_or_else(|| tr("Select all like this").to_owned(), |map| self.canvas.select.like_words(map))
    }

    /// Selects every object like those selected ([`crate::canvas::select::Select::like`]).
    pub(crate) fn select_like(&mut self) {
        let Some(map) = self.session.view().0 else { return };
        let said = self.canvas.select.like(map);
        self.say(said);
    }

    /// Takes Pan (the tray): a drag on the map moves the view.
    pub(crate) fn choose_pan(&mut self) {
        self.drop_brush();
        self.leave_steps();
        self.placing = None;
        if !self.leave_label_tool() {
            return;
        }
        self.leave_sheet_tool();
        self.canvas.pan = true;
        self.canvas.points.cancel();
        self.canvas.points.clear_handles();
        self.focus = Some(Focus::Canvas);
        self.say(tr("Pan: drag the map to move the view; V selects again."));
    }

    /// Point handles currently shown on screen for the selected road or river (tests).
    pub fn point_handles(&self) -> &[crate::canvas::points::HandleInfo] {
        self.canvas.points.handles()
    }

    /// The corners on screen of the reference picture drawn last frame, clockwise from its top left
    /// (R5 RI; tests).
    pub fn reference_shown(&self) -> Option<[egui::Pos2; 4]> {
        self.canvas.reference.drawn()
    }

    /// The transform box's handles drawn last frame (R5 V5b2; tests).
    pub fn transform_handles(&self) -> &[crate::canvas::transform::HandleInfo] {
        self.canvas.transform.handles()
    }

    /// The transform box's readout drawn last frame, while a change is under way (tests).
    pub fn transform_readout(&self) -> Option<&str> {
        self.canvas.transform.readout()
    }

    /// What the transform box's preview drawn last frame stores for each symbol (tests).
    pub fn transform_preview(&self) -> &[(fantasymapcraft_base::ObjectId, fantasymapcraft_doc::Xform)] {
        self.canvas.transform.preview()
    }

    /// What the transform box's preview drawn last frame stores for each name (#659; tests).
    pub fn transform_name_preview(&self) -> &[(fantasymapcraft_base::ObjectId, fantasymapcraft_doc::Label)] {
        self.canvas.transform.name_preview()
    }

    /// What marks the selected and the hovered objects on the map (tests).
    pub fn selection_marks(&self) -> &[fantasymapcraft_tools::interact::overlay::Outline] {
        self.canvas.select.marks()
    }

    /// The outlines, letters, boxes and curves the transform box's preview drew moved last frame
    /// (#659; tests).
    pub fn transform_preview_shapes(&self) -> &[fantasymapcraft_tools::interact::overlay::Shape] {
        self.canvas.transform.preview_shapes()
    }

    /// The objects a drag or the arrow keys show moving now (tests).
    pub fn canvas_moving(&self) -> Option<Vec<fantasymapcraft_base::ObjectId>> {
        self.canvas.select.moving_by().map(|(what, _)| what.ids)
    }

    /// Why the selection has no transform box, when it says so (tests).
    pub fn transform_note(&self) -> Option<&str> {
        self.canvas.transform.note()
    }

    /// The point handle that currently holds keyboard focus, if any (tests).
    pub fn focused_point(&self) -> Option<(fantasymapcraft_base::ObjectId, u32)> {
        self.canvas.points.focused_point()
    }

    /// Whether a point handle is currently being dragged by pointer (tests).
    pub fn dragging_point(&self) -> bool {
        self.canvas.points.is_dragging()
    }

    /// The selected objects, by id (tests and tools).
    pub fn selection(&self) -> Vec<fantasymapcraft_base::ObjectId> {
        self.canvas.select.ids()
    }

    /// The opening of a Battle plan selected alone, if one is: its plan's id and its own (tests and tools).
    pub fn selected_opening(&self) -> Option<(fantasymapcraft_base::ObjectId, u64)> {
        self.canvas.select.opening()
    }

    /// The rooms of a Battle plan selected, and the wall of it selected alone, by their ids in the plan (tests and tools).
    pub fn selected_rooms(&self) -> (Vec<u64>, Option<u64>) {
        (self.canvas.select.rooms(), self.canvas.select.wall().map(|(_, wall)| wall))
    }

    /// Why the rooms being moved cannot go where they are shown, beside them (tests).
    pub fn room_refused(&self) -> Option<&str> {
        self.canvas.select.refused()
    }

    /// How far rooms being moved are drawn from where they were, in map units, while a picture of them is there (tests).
    pub fn rooms_lifted(&self) -> Option<[f64; 2]> {
        self.canvas.lift.as_ref().filter(|l| l.drawn()).map(|l| l.by)
    }

    /// Where the handles of the one room selected are on screen, clockwise from the upper left, and what the drag of one says (tests).
    pub fn room_handles(&self) -> (Vec<egui::Pos2>, Option<&str>) {
        (self.canvas.room_box.handles(), self.canvas.room_box.readout())
    }

    /// The selection polygon's points placed so far, in map units (tests).
    pub fn canvas_selection_polygon(&self) -> Vec<[f64; 2]> {
        self.canvas.select.polygon().to_vec()
    }

    /// The area the canvas's hit index searches, when one serves the view (tests).
    pub fn canvas_index_area(&self) -> Option<fantasymapcraft_geom::GridRect> {
        self.canvas.select.index_area()
    }

    /// What the pointer is over on the canvas, as the status line names it.
    pub fn canvas_hover(&self) -> Option<&str> {
        self.canvas.select.hover_text()
    }

    /// What the status line says of selecting by pointer (the index pending, stopped or refused;
    /// a box being checked), if anything.
    pub fn selecting_status(&self) -> Option<String> {
        self.canvas.select.status()
    }

    /// Holds the canvas's workers (hit index builds, a box's check, a stroke's rough edge) until released, so the pending
    /// path can be seen (tests). Development builds only: a release build compiles no wait, so this
    /// does nothing there.
    pub fn hold_index_builds(&mut self, on: bool) {
        self.canvas.select.hold.store(on, std::sync::atomic::Ordering::Relaxed);
    }

    /// Polls only the hit-index worker, without replaying input (tests for completion-frame cancellation).
    #[doc(hidden)]
    pub fn poll_selection_index(&mut self) -> bool {
        self.canvas.select.take_build();
        self.canvas.select.index_area().is_some()
    }

    /// Calls Select's Escape without running a frame (tests for a held press cancelled in the
    /// frame that starts it, before the next frame takes its queued waiting notice).
    #[doc(hidden)]
    pub fn escape_selection(&mut self) -> Option<String> {
        let map = self.session.map()?.clone();
        self.canvas.select.escape(&map)
    }

    /// Sets the hit index's memory room, at most this from now on (tests for an unsuccessful completed build).
    #[doc(hidden)]
    pub fn set_selection_index_room(&mut self, bytes: u64) {
        self.canvas.select.room_cap = Some(bytes);
        self.canvas.select.set_room(bytes);
    }

    /// The switch that holds the canvas's coast treatment worker before it starts while set, so a
    /// treatment still being worked out can be seen (tests; development builds only, as
    /// [`Editor::hold_index_builds`]). It outlives a new canvas.
    #[doc(hidden)]
    pub fn coast_treatment_hold(&self) -> Arc<std::sync::atomic::AtomicBool> {
        Arc::clone(&self.canvas.coasts.hold)
    }

    /// The working memory the coast treatment under way was allowed, and a cancelled one's until it
    /// has ended (tests, #673).
    #[doc(hidden)]
    pub fn canvas_coast_working(&self) -> u64 {
        self.canvas.coasts.working_bytes()
    }

    /// The switch that holds the live coast's update before it starts while set (R5 CO1b B2
    /// step 5b; tests, development builds only, as [`Editor::coast_treatment_hold`]). It
    /// outlives a new canvas.
    #[doc(hidden)]
    pub fn live_coast_hold(&self) -> Arc<std::sync::atomic::AtomicBool> {
        Arc::clone(&self.canvas.live.hold)
    }

    /// Hold tile uploads and observe worker completion independently of frame polling (tests).
    #[doc(hidden)]
    pub fn hold_live_uploads(&mut self, held: bool) -> Arc<std::sync::atomic::AtomicU64> {
        self.canvas.live.upload_hold = held;
        Arc::clone(&self.canvas.live.completed)
    }

    /// The live coast's guard, in vertices of the stored outline, from the next stroke on (tests;
    /// [`crate::canvas::LIVE_MAX_VERTICES`] otherwise).
    #[doc(hidden)]
    pub fn set_live_max_vertices(&mut self, vertices: usize) {
        self.canvas.live.max_vertices = vertices;
    }

    /// What the live coast did (tests).
    #[doc(hidden)]
    pub fn live_counts(&self) -> crate::canvas::LiveCounts {
        self.canvas.live_counts()
    }

    /// Whether the live coast is shown as whole as it can be: no update in flight or going into the
    /// atlas, and every cell its run draws in shown drawn out (but those drawn mixed); or the frame
    /// simplified, where nothing is drawn out (tests).
    #[doc(hidden)]
    pub fn live_settled(&self) -> bool {
        let live = &self.canvas.live;
        !live.working() && (live.wanted.iter().all(|c| live.shown.contains(c)) || self.canvas_simplified().is_some())
    }

    /// The grid cells (columns, rows) the last GPU frame drew the live coast's run in (tests).
    #[doc(hidden)]
    pub fn live_cells(&self) -> Vec<(i64, i64)> {
        self.canvas.live.shown.clone()
    }

    /// The GPU canvas's atlas slots its tiles and the live coast take (tests).
    #[doc(hidden)]
    pub fn canvas_atlas_used(&self) -> usize {
        self.canvas.slots_used()
    }

    /// The most steps a coast treatment may take on the canvas's worker, from the next one
    /// (tests; [`crate::canvas::COAST_STEPS`] otherwise).
    #[doc(hidden)]
    pub fn set_coast_steps(&mut self, steps: u64) {
        self.canvas.coasts.steps = steps;
    }

    /// Works out every coast treatment and rough edge the view drawn still lacks, waiting at most
    /// `within` for each (tests: the frame never waits for them); whether none is left.
    #[doc(hidden)]
    pub fn wait_for_coasts(&mut self, within: std::time::Duration) -> bool {
        let (Some(map), view) = self.session.drawn_view() else { return true };
        let Some(look) = self.session.look_for(Some(map)).cloned() else { return true };
        // The map the tiles are drawn from: a candidate's while one is of this view.
        let (map, view) = self.canvas.candidate.as_ref().filter(|c| c.of == view).map_or_else(|| (map.clone(), view), |c| (c.map.clone(), c.view));
        let packs = self.session.packs().to_vec();
        self.canvas.wait_for_coasts(&map, view, &look, within) && self.canvas.wait_for_edges(&map, view, &look, &packs, within)
    }

    /// Whether the canvas draws lands rough (tests).
    #[doc(hidden)]
    pub fn rough_canvas(&self) -> bool {
        self.canvas.rough()
    }

    /// Tests: whether the canvas draws lands rough from now on (`canvas::ROUGH_CANVAS`).
    #[doc(hidden)]
    pub fn set_rough_canvas(&mut self, on: bool) {
        self.canvas.set_rough(on);
    }

    /// Tests: the canvas's state of land `id`'s rough edge: drawn rough (`Some(true)`), flat for
    /// good (`Some(false)`), or flat while it is worked out (`None`).
    #[doc(hidden)]
    pub fn canvas_edge_state(&self, id: fantasymapcraft_base::ObjectId) -> Option<bool> {
        self.canvas.edge_state(id)
    }

    /// Tests: the canvas's edge worker waits before it starts while `on` (development builds).
    #[doc(hidden)]
    pub fn hold_canvas_edges(&mut self, on: bool) {
        self.canvas.edges.hold.store(on, std::sync::atomic::Ordering::Relaxed);
    }

    /// Tests: the edge budget the canvas draws lands with from now on.
    #[doc(hidden)]
    pub fn set_canvas_edge_budget(&mut self, budget: fantasymapcraft_region::EdgeBudget) {
        self.canvas.set_edge_budget(budget);
    }

    /// Draws the open map, one that names no look, in `look` from now on (tests: a look without a coast table, for tests
    /// of land that would otherwise see ripples appear at pen-up). The session keeps its map,
    /// history and pending edits; the canvas draws every tile again.
    #[doc(hidden)]
    pub fn use_look(&mut self, look: fantasymapcraft_pack::Look) {
        let session = std::mem::replace(&mut self.session, Session::new().with_fonts(self.host.fonts));
        self.session = session.with_look(look);
        self.canvas.allowance_for = None;
        self.canvas.redraw();
    }

    /// Takes the canvas's coast worker's result, waiting at most `within`, starting nothing
    /// (tests).
    #[doc(hidden)]
    pub fn wait_for_coast_worker(&mut self, within: std::time::Duration) -> bool {
        self.canvas.wait_for_coast_worker(within)
    }

    /// The canvas's coast redraw count and the lands whose treatment it keeps (tests).
    #[doc(hidden)]
    pub fn canvas_coast_state(&self) -> (u64, Vec<fantasymapcraft_base::ObjectId>) {
        self.canvas.coast_state()
    }

    /// Whether the canvas is drawn ([`crate::canvas::Canvas::drawn`]): `Ok`, or what is
    /// outstanding (tests and the budgets program; #531).
    #[doc(hidden)]
    pub fn canvas_drawn(&self) -> Result<(), String> {
        self.engine_settled()?;
        self.canvas_newest()?;
        self.canvas.drawn()
    }

    /// Whether the engine's lanes have nothing out and nothing due that the editor would take now
    /// (a sealed edit's stored result with the pen up), and no edit waits for the disk: the view may
    /// change until they have.
    fn engine_settled(&self) -> Result<(), String> {
        if self.disk.busy() {
            return Err("a write to the recovery folder is out".to_owned());
        }
        if self.engine.busy() {
            return Err("the map's work is under way on the engine's lanes".to_owned());
        }
        if !self.painting.is_open() && self.session.pending().any(|(tx, s)| s == TxState::Sealed && self.session.is_evaluating(tx)) {
            return Err("a sealed edit's stored result is not computed yet".to_owned());
        }
        Ok(())
    }

    /// Tests: waits at most `within` for every engine batch out to hand its results back, all of
    /// them within it together, which the next frame finishes; whether none is still out.
    #[doc(hidden)]
    pub fn wait_for_engine(&mut self, within: std::time::Duration) -> bool {
        self.engine.wait(within)
    }

    /// Whether a probe of the recent maps is under way or waits to start: its bound is counted
    /// with the caches until a frame takes its answer (tests).
    #[doc(hidden)]
    pub fn recent_probe_running(&self) -> bool {
        self.recent_probe_bytes() > 0
    }

    /// How many probes of the recent maps have started (tests).
    #[doc(hidden)]
    pub fn recent_probes_started(&self) -> u64 {
        self.recent.probes_started
    }

    /// The scheduler's batches out (tests).
    #[doc(hidden)]
    pub fn engine_busy(&self) -> bool {
        self.engine.busy()
    }

    /// The switch that holds each engine lane's thread before it runs its batch while set (tests;
    /// development builds only, as [`Editor::coast_treatment_hold`]).
    #[doc(hidden)]
    pub fn engine_lane_hold(&self) -> Arc<std::sync::atomic::AtomicBool> {
        Arc::clone(&self.engine.hold)
    }

    /// How many of the next engine batches' threads end as a panic ends them, before they hand
    /// anything back (tests; development builds only).
    #[doc(hidden)]
    pub fn engine_lane_panics(&self) -> Arc<std::sync::atomic::AtomicU32> {
        Arc::clone(&self.engine.panics)
    }

    /// How many of the next engine batches' threads fail to start, as a thread the system cannot
    /// make fails (tests; development builds only).
    #[doc(hidden)]
    pub fn engine_lane_spawn_fails(&self) -> Arc<std::sync::atomic::AtomicU32> {
        Arc::clone(&self.engine.spawn_fails)
    }

    /// How many of the next engine batches' threads end before they receive their batch (tests;
    /// development builds only).
    #[doc(hidden)]
    pub fn engine_lane_ends_early(&self) -> Arc<std::sync::atomic::AtomicU32> {
        Arc::clone(&self.engine.ends_early)
    }

    /// The slices the editor has waited for the engine's batches out ([`Editor::engine_wait_slice`]
    /// each), counted as it waits: another thread sees the frame waiting (tests).
    #[doc(hidden)]
    pub fn engine_waited(&self) -> Arc<std::sync::atomic::AtomicU64> {
        Arc::clone(&self.engine.waited)
    }

    /// The slice a wait for the engine's batches is counted in (tests).
    #[doc(hidden)]
    pub fn engine_wait_slice(&self) -> std::time::Duration {
        engine::WAIT_SLICE
    }

    /// Lets go of `held`, the lane's hold, when the editor next begins to wait for the write (tests).
    #[doc(hidden)]
    pub fn release_disk_on_wait(&mut self, held: Arc<std::sync::atomic::AtomicBool>) {
        self.disk.release_on_wait = Some(held);
    }

    /// The journal's write lane (tests): the switch that holds each write's thread before it
    /// writes, and how many of the next threads end before they write, end after the sync without
    /// a word, or cannot be started (development builds only).
    #[doc(hidden)]
    pub fn disk_lane_hooks(&self) -> (Arc<std::sync::atomic::AtomicBool>, [Arc<std::sync::atomic::AtomicU32>; 3]) {
        let d = &self.disk;
        (Arc::clone(&d.hold), [Arc::clone(&d.panics), Arc::clone(&d.panics_after), Arc::clone(&d.spawn_fails)])
    }

    /// Whether each journal write is waited for by the frame after the one that sent it, as a
    /// quick disk's is back by then (tests); off: taken when it is back, as in the app.
    #[doc(hidden)]
    pub fn pace_disk_lane(&mut self, on: bool) {
        self.disk.paced = on;
    }

    /// Waits at most `within` for the journal write out to be on the disk; a later frame takes it
    /// back (tests). Whether none is out.
    #[doc(hidden)]
    pub fn wait_for_disk(&mut self, within: std::time::Duration) -> bool {
        self.disk.wait(within)
    }

    /// Whether a journal write is out, how many ran on their threads and how many on a frame (tests).
    #[doc(hidden)]
    pub fn disk_lane(&self) -> (bool, u64, u64) {
        (self.disk.busy(), self.disk.sent, self.disk.on_frame)
    }

    /// How many frames after it was taken each paced bulk batch handed its results over (tests).
    #[doc(hidden)]
    pub fn bulk_held_frames(&self) -> &[u64] {
        &self.engine.held_frames
    }

    /// How many engine batches are out on their threads (tests).
    #[doc(hidden)]
    pub fn engine_batches_out(&self) -> usize {
        self.engine.out()
    }

    /// What the tile lane's lists take while they are made, and the drawings of batches let go; and what the tiles under way will take,
    /// which the caches do not count yet (tests).
    #[doc(hidden)]
    pub fn canvas_making_bytes(&self) -> (u64, u64) {
        (self.canvas.making_bytes(), self.canvas.tiles_under_way())
    }

    /// The canvas's cache allowance as measured with no engine batch out: the allowance is that
    /// less what the batches out reserve (tests).
    #[doc(hidden)]
    pub fn canvas_allowance_base(&self) -> u64 {
        self.canvas.allowance_base.0
    }

    /// Sets how long a save or close waits for the engine's batches out, at most (tests; else
    /// [`ENGINE_DRAIN_WITHIN`]).
    #[doc(hidden)]
    pub fn set_engine_wait(&mut self, within: std::time::Duration) {
        self.engine.wait_within = Some(within);
    }

    /// What became of the session's engine batches (tests).
    #[doc(hidden)]
    pub fn engine_lane_counts(&self) -> fantasymapcraft_engine::LaneCounts {
        self.session.lane_counts()
    }

    /// Whether the canvas has done all it can ([`crate::canvas::Canvas::settled`]): `Ok(None)` when
    /// drawn, `Ok(Some(what))` when only tiles that failed or had no room are left (tests).
    #[doc(hidden)]
    pub fn canvas_settled(&self) -> Result<Option<String>, String> {
        self.canvas_newest()?;
        self.canvas.settled()
    }

    /// Whether the canvas's tiles on screen are done, strokes, coast treatments and the live coast
    /// aside: `Ok(None)` when all are drawn, `Ok(Some(what))` when only tiles that failed or had
    /// no room are left (tests that hold a stroke or a treatment).
    #[doc(hidden)]
    pub fn canvas_tiles_settled(&self) -> Result<Option<String>, String> {
        self.canvas_newest()?;
        self.canvas.tiles_settled()
    }

    /// Whether the tiles on screen show the session's newest view, the navigator's picture aside (tests and the budgets
    /// program).
    #[doc(hidden)]
    pub fn canvas_view_current(&self) -> bool {
        self.canvas_newest().is_ok() && self.canvas.view_current()
    }

    /// Whether the canvas's last frame drew the session's newest view.
    fn canvas_newest(&self) -> Result<(), String> {
        let (map, view) = self.session.drawn_view();
        if map.is_some() && self.canvas.shown_view() != Some(self.canvas_view(view)) {
            return Err("the canvas has not drawn the newest view yet".to_owned());
        }
        Ok(())
    }

    /// Tests: makes the canvas's tile lane stop before each tile, as a panic in a drawing would
    /// (`on`), or lets it run again.
    #[doc(hidden)]
    pub fn break_canvas_tile_lane(&mut self, on: bool) {
        self.canvas.break_tile_lane(on);
    }

    /// Tests: fails each tile drawn from now on that reaches east of `x` map units; `None` ends it.
    #[doc(hidden)]
    pub fn fail_canvas_tiles_east_of(&mut self, x: Option<f64>) {
        self.canvas.fail_tiles_east_of(x);
    }

    /// Tests: the map areas, in map units, of the tiles a symbol whose change is over is drawn over
    /// alone, until they have it; `None` while it is drawn whole or not at all.
    #[doc(hidden)]
    pub fn draft_lacking(&self, object: fantasymapcraft_base::ObjectId) -> Option<Vec<[f64; 4]>> {
        let mu = |p: fantasymapcraft_geom::GridPoint| p.to_mu();
        let areas = self.canvas.changed.lacking(object)?;
        Some(
            areas
                .iter()
                .map(|a| {
                    let ((x0, y0), (x1, y1)) = (mu(a.min()), mu(a.max()));
                    [x0.0, y0.0, x1.0, y1.0]
                })
                .collect(),
        )
    }

    /// Tests: makes the canvas's tile lane wait `ms` before each drawing (development builds), as
    /// a slow or busy machine's would; 0 lets it run at its pace.
    #[doc(hidden)]
    pub fn slow_canvas_tile_lane(&mut self, ms: u64) {
        self.canvas.slow_tile_lane(ms);
    }

    /// Whether the GPU canvas's picture is marked complete (`None` with none; tests).
    #[doc(hidden)]
    pub fn canvas_picture_complete(&self) -> Option<bool> {
        self.canvas.picture_complete()
    }

    /// Tests: the tile lane waits before it makes a list while `on` (development builds).
    #[doc(hidden)]
    pub fn hold_canvas_lists(&mut self, on: bool) {
        self.canvas.hold_lists(on);
    }

    /// Tests: holds (or lets go) each tile the canvas's tile lane draws before it is handed over.
    #[doc(hidden)]
    pub fn hold_canvas_tiles(&mut self, on: bool) {
        self.canvas.hold_tiles(on);
    }

    /// Tests: waits at most `within` for the canvas's tile lane to end the work under way, taking
    /// what it drew without uploading it; whether it ended.
    #[doc(hidden)]
    pub fn wait_for_canvas_tiles(&mut self, within: std::time::Duration) -> bool {
        let (Some(map), view) = self.session.drawn_view() else { return true };
        let Some(look) = self.session.look_for(Some(map)).cloned() else { return true };
        let map = map.clone();
        let packs = self.session.packs().to_vec();
        let fonts = self.session.fonts().unwrap_or_else(|_| fantasymapcraft_derive::Fonts::none());
        let scene = crate::canvas::Scene { map: &map, view, look: &look, packs: &packs, fonts, gpu: None };
        self.canvas.wait_for_tiles(within, scene)
    }

    /// Tests: waits at most `within` until the canvas's tile lane holds a drawing (while
    /// [`Editor::hold_canvas_tiles`] is on); whether it does.
    #[doc(hidden)]
    pub fn wait_until_canvas_tile_held(&self, within: std::time::Duration) -> bool {
        self.canvas.wait_until_held(within)
    }

    /// The generations of the canvas tiles on screen last frame, each once, and the current one
    /// (tests).
    #[doc(hidden)]
    pub fn canvas_generations(&self) -> (Vec<u64>, u64) {
        (self.canvas.shown_generations().to_vec(), self.canvas.generation())
    }

    /// What the canvas uploaded, frame by frame (tests and the budgets program).
    #[doc(hidden)]
    pub fn canvas_uploads(&self) -> crate::canvas::Uploads {
        self.canvas.uploads().clone()
    }

    /// The budgets program: each settle since the last call, the frame's time taking and finishing
    /// the engine's batches and `commit_ready`'s, in milliseconds.
    #[doc(hidden)]
    pub fn take_settle_times(&mut self) -> Vec<[f64; 2]> {
        std::mem::take(&mut self.settle_times)
    }

    /// The budgets program and tests: from the next frame on, each frame's parts timed on the
    /// host's monotonic clock and kept ([`Editor::take_frame_parts`]), or no more (the app's state:
    /// no clock read, nothing kept).
    #[doc(hidden)]
    pub fn record_frame_parts(&mut self, on: bool) {
        self.parts = on.then(|| Arc::new(parts::FrameParts::new(Arc::clone(&self.host.monotonic))));
        if !on {
            self.session.watch_phases(None);
        }
    }

    /// The budgets program and tests: the frames recorded since the last call, in order, one a pass
    /// of `Editor::ui`; none while nothing is recorded.
    #[doc(hidden)]
    pub fn take_frame_parts(&mut self) -> Vec<FrameTimes> {
        self.parts.as_ref().map_or_else(Vec::new, |p| p.take())
    }

    /// The budgets program and tests: the maps opened or made from now on rotate their journals
    /// after `records` records (`DurableOptions::rotate_records`), or after the engine's default.
    #[doc(hidden)]
    pub fn set_rotate_records(&mut self, records: Option<u64>) {
        self.rotate_records = records;
    }

    /// The budgets program and tests: wet tails on or off (`None`: off, the editor's default).
    #[doc(hidden)]
    pub fn set_wet_tails_override(&mut self, wet: Option<bool>) {
        self.wet_tails_override = wet;
    }

    /// Tests (#552): each bulk batch taken from now on has its results handed to the frame
    /// exactly `frames` frames after the one that took it, the frame waiting for them then (1: on
    /// time; 2: a frame late, as on a loaded machine); `None`: whenever they are back, as in the
    /// app. Accepted: 1 to `engine::MAX_BULK_PACE` (8) frames; 0 is taken as 1, more as the
    /// most. That frame waits for every batch due at most as long as a save waits
    /// (`ENGINE_DRAIN_WITHIN`, or the host's), then polls it on later frames; save and close never
    /// wait for the pace, only within their own deadline.
    #[doc(hidden)]
    pub fn set_engine_bulk_pace(&mut self, frames: Option<u64>) {
        self.engine.set_bulk_pace(frames);
    }

    /// The budgets program: each engine batch's run on its lane's thread timed from now on, on
    /// the host's monotonic clock (not in tests: their clock steps at each reading).
    #[doc(hidden)]
    pub fn time_engine_lanes(&mut self) {
        self.engine.timer = Some(Arc::clone(&self.host.monotonic));
    }

    /// The budgets program: the timed batches handed back since the last call, each its lane and
    /// run time in milliseconds.
    #[doc(hidden)]
    pub fn take_lane_times(&mut self) -> Vec<(Lane, f64)> {
        std::mem::take(&mut self.engine.times)
    }

    /// The budgets program: the finals left unmade for room since the last call, each with why
    /// and the room it met (#328 PR 3b2a).
    #[doc(hidden)]
    pub fn take_unmade_records(&mut self) -> Vec<fantasymapcraft_engine::UnmadeRecord> {
        self.session.take_unmade_records()
    }

    /// The budgets program: object `id`'s look evicted, as the room rule would (a cold look).
    #[doc(hidden)]
    pub fn evict_look(&mut self, id: fantasymapcraft_base::ObjectId) -> bool {
        self.session.evict_look(id)
    }

    /// The budgets program: the canvas centred on `centre` (map units) at `points_per_mu` screen
    /// points per map unit from the next frame; `None` fits the map again.
    #[doc(hidden)]
    pub fn canvas_look_at(&mut self, at: Option<([f64; 2], f64)>) {
        self.canvas.look_at(at);
    }

    /// How many tiles of the map the canvas had on screen last frame (tests).
    #[doc(hidden)]
    pub fn canvas_tiles_on_screen(&self) -> usize {
        self.canvas.on_screen_count()
    }

    /// What the session holds, measured now, nothing dropped (tests): [`Session::memory`] is as last measured, and work beside the
    /// frames may have ended since, or begun.
    #[doc(hidden)]
    pub fn memory_now(&mut self) -> fantasymapcraft_engine::Accounts {
        self.session.cache_allowance();
        self.session.memory()
    }

    /// The canvas's cache allowance, in bytes (tests).
    #[doc(hidden)]
    pub fn canvas_allowance(&self) -> u64 {
        self.canvas.allowance()
    }

    /// The canvas's place on screen, in points (tests).
    #[doc(hidden)]
    pub fn canvas_rect(&self) -> egui::Rect {
        self.canvas.screen_rect()
    }

    /// What the canvas's coast treatments keep, in bytes (tests): not the working memory a worker
    /// is allowed, which the canvas's caches count beside it until the worker has ended.
    #[doc(hidden)]
    pub fn canvas_coast_bytes(&self) -> u64 {
        self.canvas.coast_bytes()
    }

    /// What the canvas's selecting holds for the caches: the index, the extents, and what box
    /// workers hold until they exit, an earlier canvas's included (tests).
    pub fn canvas_select_bytes(&self) -> u64 {
        self.retired.iter().map(crate::canvas::select::Boxing::bytes).fold(self.canvas.select.bytes(), u64::saturating_add)
    }

    /// Whether a worker of the canvas is still running (a build, a box's check, one stopped and not
    /// yet exited).
    pub fn canvas_working(&self) -> bool {
        self.canvas.select.working() || !self.retired.is_empty() || self.beside.running()
    }

    /// A new canvas (a map replaced or closed): the box workers still alive are kept here, and
    /// counted, until they exit.
    pub(crate) fn reset_canvas(&mut self) {
        self.search = None;
        // A session numbers its views from one, so what was kept for a view of the map replaced would pass for the next map's.
        self.library.forget_map();
        self.proposals.forget_map();
        self.made_by_hand.clear();
        (self.sight, self.ghost) = (None, None);
        self.reset_layer_ordering();
        // The copied ids belong to the map replaced (C8); what was copied is pasted by its contents from here.
        if let Some(clip) = &mut self.clipboard {
            clip.forget();
        }
        self.props.sizing = None;
        self.props.widening = None;
        (self.props.left, self.props.size_bad, self.props.size_dropped, self.props.width_dropped) = (false, false, false, false);
        self.canvas.changed = Default::default();
        // A colour picked or a field to focus in the map replaced is not this map's (SC5), nor
        // are scales being changed (D217: never kept but by their own release).
        (self.props.colouring, self.props.rows) = (None, None);
        self.props.scaling = None;
        self.props.focus_colour = None;
        self.retired.extend(self.canvas.select.retire());
        // The tests' hold on the workers outlives the canvas, as the workers do.
        let hold = Arc::clone(&self.canvas.select.hold);
        let settings = self.canvas.select.settings;
        let (coast_hold, coast_steps) = (Arc::clone(&self.canvas.coasts.hold), self.canvas.coasts.steps);
        let (live_hold, live_max) = (Arc::clone(&self.canvas.live.hold), self.canvas.live.max_vertices);
        let tiles_hold = self.canvas.tiles_hold();
        let reading = self.canvas.reference.retire();
        let old = std::mem::take(&mut self.canvas);
        self.canvas.succeed(old);
        self.canvas.reference = reading;
        self.canvas.set_tiles_hold(tiles_hold);
        self.canvas.select.hold = hold;
        self.canvas.select.settings = settings;
        (self.canvas.coasts.hold, self.canvas.coasts.steps) = (coast_hold, coast_steps);
        (self.canvas.live.hold, self.canvas.live.max_vertices) = (live_hold, live_max);
    }

    /// What a tool draws over the map besides the selection (V5's handles and ghosts; fixtures).
    pub fn set_canvas_overlay(&mut self, overlay: fantasymapcraft_tools::interact::overlay::Overlay) {
        self.canvas.set_overlay(overlay);
    }

    /// F6: title bar → canvas → open sheet → layer tabs → tool tray (03-editor §7), here as the
    /// canvas, the sheet, the tabs and the tray.
    fn cycle_region(&mut self, forward: bool) {
        let mut order = vec![Focus::Canvas];
        if self.sheet.is_some() {
            order.push(Focus::SheetStart);
        }
        order.extend([Focus::Tab(self.layer), Focus::FirstTool]);
        // The context bar when it holds Select's switch, a steps tool's controls or Label's (03b §2).
        if self.select_in_hand() || self.steps.is_active() || self.labeling.is_some() || self.painting.brush.is_some() || self.proposing() {
            order.push(Focus::ContextBar);
        }
        let now = self.canvas.region_focus.and_then(|f| order.iter().position(|o| *o == f)).unwrap_or(0);
        let n = order.len();
        let next = if forward { (now + 1) % n } else { (now + n - 1) % n };
        self.focus = order.get(next).copied();
    }

    /// Activates a tray tool: steps tools take the canvas; any other command opens its sheet (the
    /// paper picker for `paper.set`, the Symbols sheet for `symbol.place`, the argument sheet for
    /// the rest).
    pub(crate) fn activate_tool(&mut self, tool: &'static str) {
        if let Some(kind) = StepsKind::of_tool(tool) {
            self.activate_steps(kind);
            return;
        }
        match tool {
            "paper.set" | "paper.adjust" | "paper.place_marks" | "paper.roll" => self.open_sheet(Sheet::Paper),
            "look.recolour" => self.open_sheet(Sheet::Palette),
            "finish.scale_bar" | "finish.frame" | "finish.place_key" => self.open_sheet(Sheet::Finish),
            "finish.title" => self.open_sheet(Sheet::Title),
            "finish.travel_grid" => self.open_sheet(Sheet::TravelGrid),
            "look.apply" => self.open_sheet(Sheet::Look),
            "paper.place_reference" | "paper.adjust_reference" | "paper.remove_reference" => self.take_reference_tool(),
            "label.add" => self.take_label_tool(),
            "label.arrange" => self.find_room(),
            "battle.number_rooms" => self.number_rooms(),
            "world.generate" => self.take_generate_tool(),
            "world.dress" => self.take_dress_tool(),
            "map.crop" => self.ask_crop(),
            "symbol.place" => {
                // Symbols arms a symbol to place: the Scatter brush, whose mix the sheet holds, goes.
                if self.painting.brush == Some(Brush::Scatter) {
                    self.drop_brush();
                }
                if self.steps.is_fill() {
                    let had_points = !self.steps.points.is_empty();
                    self.steps.deactivate();
                    let msg = if had_points {
                        trf("{tool} cancelled.", &[("tool", tr(StepsKind::Fill.name()))])
                    } else {
                        trf("{tool} ended.", &[("tool", tr(StepsKind::Fill.name()))])
                    };
                    self.say(msg);
                }
                self.open_sheet(Sheet::Symbols);
            }
            other => self.open_sheet(Sheet::Command(other)),
        }
    }
}

/// An id for a layer `map` does not have, past every one in use, for what is only drawn.
pub(crate) fn next_layer(map: &fantasymapcraft_doc::Map) -> Option<fantasymapcraft_doc::LayerId> {
    fantasymapcraft_base::ObjectId::from_raw(map.max_id().map_or(1, |id| id.raw().saturating_add(1))).map(fantasymapcraft_doc::LayerId)
}

/// The English of a message, for the panels.
pub(crate) fn english(m: &Message) -> String {
    message(m)
}
