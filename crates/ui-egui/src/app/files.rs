//! Maps and files: new, open, recover, save and close, each through the session's own APIs.
//!
//! Successful file opens and durable saves also update the desktop's recent-map list (D179,
//! `recent`). Exports and recovery-only maps do not. Your maps merges those remembered paths
//! with `Maps::listed`'s other maps-folder files; all opens still use this module's checks.
//!
//! **Explicit saving (D170).** Every commit is durable in the recovery folder (journal) before it
//! shows as done, and never touches any `.fmap` file. A new or recovered map claims no file; its
//! first Ctrl S asks for a name (defaulting to the title, in your maps folder). Ctrl S writes the
//! map's file; Save as… writes a new file and continues in it, never writing the earlier file
//! again. The editor keeps `written`, the committed revision the file holds, so the title bar says
//! "Saved" only while the file holds the committed map and no edits are pending, and "Edited, not
//! saved" otherwise (with a tooltip saying edits are kept for recovery). Close, New, Open and Quit
//! with unsaved edits ask Save, Don't save, or Cancel; Don't save and clean closes clear the
//! recovery folder without writing any `.fmap` file, leaving nothing to recover.
//!
//! **On a worker (R5 V3c2, C4).** Ctrl S and Retry on a map that already has a file take a
//! snapshot of the committed map on the frame (`Session::save_snapshot`: O(1), the map shares its
//! parts), tagged with its committed revision, its map's id and session, the file and a
//! generation; the bundle, its encoding, the durable write and the folder's sync run on a
//! [`Worker`]. One such write is in flight at a time; Ctrl S or Retry meanwhile queue the next,
//! which runs once it ends, whether it succeeded or failed. Its result is taken on a later frame:
//! a write of a map or file since replaced is dropped; a finished write sets `written` to its own
//! revision only, and never back past a newer write's; the session's `Saved` mark is recorded only
//! then, after the file is durable; a failure goes to the one failure state. Until then the title
//! says "Saving…". Save as and close wait for the write in flight, at most [`WRITE_WAIT_MS`], and
//! refuse, saying why, when it has not ended (a close then keeps the map open and its recovery
//! folder). So no write outlives its session, and the frame never waits on a worker past the
//! bound. Every write's replace also goes through one [`Publication`], which refuses a write older
//! than the newest published, so an older snapshot never lands after a newer one. A quit waits
//! the same way; past the bound it closes the map without writing its file, keeping every edit in
//! the recovery folder for the next start, and says so.
//!
//! **What is written over** is looked at first (`engine`'s [`destination`]): only a map file nobody else has open, and only as
//! long as it is what was looked at. The map's own file is looked at too, on the worker: another map or no map there is left
//! as it is, a failure like any other. This map there, but changed by another program or computer, is asked about
//! ([`super::changed`]), and so is a file an older version of the program can open and could not any more ([`super::older`]).

use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::{Arc, PoisonError, RwLock};
use std::time::Duration;

use fantasymapcraft_base::io::{
    Access, Authority as Files, DirCap, Entry, FileId, FileStamp, IoRefusal, LockGuard, Name, OwnedDir, PathRequest, RefusalKind, ReplaceTarget, Sink, Source,
    TempName,
};
use fantasymapcraft_base::{Explain, MapId, Message};
use fantasymapcraft_derive::{CancelToken, NoProgress, ViewId};
use fantasymapcraft_doc::MapKind;
use fantasymapcraft_engine::destination::{self, Claim, May, Raise, Unclaimed, claim};
use fantasymapcraft_engine::{Call, Readied, Recovery, SaveState, Session, ToolError, Written};
use fantasymapcraft_format::{BundleLimits, bundle};

use super::held::Renamed;
use super::{After, Choice, CloseChoice, Editor, Focus, Prompt, RecoverEntry, RecoveryFolders, Replacing};
use crate::i18n::{message, tr, trf};
use crate::jobs::Worker;

/// The longest stem a title gives for a suggested file name, in bytes.
const MAX_STEM: usize = 120;
/// Fallback stem when a map's title has no characters usable in a file name.
const UNTITLED_FILE: &str = "Untitled map";
/// How long a write on the frame (Save as, close) or a quit waits for the write of the map's file
/// in flight, in milliseconds, before it is refused (a quit: before it keeps the map for recovery
/// instead).
pub const WRITE_WAIT_MS: u64 = 10_000;

/// The order the writes of the editor's map files are published in (C4's serialized publication):
/// the newest generation whose replace succeeded. A write older than it is refused at its replace
/// and its temporary file removed, so an older snapshot never lands after a newer one. The lock is
/// held only across the check and the replace itself (a `RwLock` always taken for writing:
/// `std::sync::Mutex` is banned here and `platform::sync::Mutex` does not exist yet).
#[derive(Default)]
pub(crate) struct Publication(RwLock<u64>);

/// The writes of the map's file (R5 V3c2; see the [module](self) docs).
#[derive(Default)]
pub(crate) struct Writes {
    /// The write in flight on a worker: one at a time. A close waits for it first, so it never
    /// outlives its session (whose memory ledger counts its snapshot).
    flight: Option<Writing>,
    /// The last generation handed to a write.
    generation: u64,
    /// The generation of the write `written` came from: an older write never moves it.
    written: u64,
    /// The generation at the last failure: only a newer write's success clears it.
    failed: u64,
    /// The open map, counted: a write taken of an earlier one is dropped.
    epoch: u64,
    publication: Arc<Publication>,
    /// Ctrl S or Retry while a write was in flight (and whether its success is said): the next
    /// write starts once that one ends, succeeded or failed.
    queued: Option<bool>,
    /// How long a write on the frame or a quit waits for the write in flight; `None`:
    /// [`WRITE_WAIT_MS`].
    wait: Option<Duration>,
    /// How many times a write on the frame or a quit began to wait for the write in flight.
    waits: Arc<std::sync::atomic::AtomicU64>,
}

/// A write of the map's file on a worker: its snapshot's revision and map, the file, its
/// generation, the open map it was taken of, and whether its success is said ("Saved to …").
pub(crate) struct Writing {
    worker: Worker<Result<Written, Unsaved>>,
    /// The map's lock, when the session has none of its own to hold it by.
    _lock: Option<Box<dyn LockGuard>>,
    watch: Arc<Watch>,
    view: ViewId,
    id: MapId,
    path: String,
    title: String,
    generation: u64,
    epoch: u64,
    announce: bool,
}

/// Your maps folder, opened: where Open and Save dialogs start and where Your maps lists `.fmap`
/// files.
#[derive(Clone)]
pub(crate) struct Maps {
    dir: Arc<OwnedDir>,
    shown: String,
}

impl Maps {
    /// The app's maps folder, or why it could not be opened.
    pub(crate) fn open(app: &dyn RecoveryFolders) -> Result<Maps, String> {
        app.maps().map(|m| Maps { dir: Arc::new(m.dir), shown: m.shown }).map_err(|e| plain(e.kind()))
    }

    /// Where `name` is in this folder, as the user sees it.
    fn shown(&self, name: &Name) -> String {
        std::path::Path::new(&self.shown).join(name.as_str()).display().to_string()
    }

    /// The map files in this folder, `.fmap` in any case (the start screen's Your maps, R5 V8b,
    /// O3 (a)), by name (letters before case), each with where it is as Open takes it; why not,
    /// when the folder cannot be read.
    pub(crate) fn listed(&self) -> Result<Vec<(String, String)>, String> {
        let entries = self.dir.dir().list().map_err(|e| trf("Your maps folder could not be read: {why}", &[("why", e.detail())]))?;
        let mut maps: Vec<(String, String)> = entries
            .iter()
            .filter(|e| e.kind == fantasymapcraft_base::io::EntryKind::File && e.name.as_str().to_ascii_lowercase().ends_with(".fmap"))
            .map(|e| (e.name.as_str().to_owned(), self.shown(&e.name)))
            .collect();
        maps.sort_by(|a, b| a.0.to_lowercase().cmp(&b.0.to_lowercase()).then_with(|| a.0.cmp(&b.0)));
        Ok(maps)
    }
}

/// The open map's file: where it is, as the user chose it (and how the title bar's tooltip shows
/// it).
#[derive(Clone, Debug)]
pub(crate) struct MapFile {
    pub shown: String,
    /// What this editor last read from it or wrote there.
    last: Option<destination::Known>,
}

/// Why the map's file was not written.
enum Unsaved {
    /// What is there is not this map's file any more.
    Left(Unclaimed),
    Failed(ToolError),
}

/// What one write of a map's file came to, as its folder and file saw it (`save_to` reports every
/// failure alike): whether the write began, the first refusal's kind, and whether the new file is
/// in place and durable (replaced, then the folder synced).
#[derive(Default)]
struct Watch {
    began: AtomicBool,
    /// The first refusal's kind, as its place in [`KINDS`] plus one (0: none).
    failed: AtomicU8,
    replaced: AtomicBool,
    durable: AtomicBool,
    /// Refused at its replace: a newer write was published first ([`Publication`]).
    superseded: AtomicBool,
    /// The new name was claimed with an empty file, which a write that fails leaves.
    claimed: AtomicBool,
}

impl Watch {
    fn note<T>(&self, r: Result<T, IoRefusal>) -> Result<T, IoRefusal> {
        if let Err(e) = &r {
            let code = KINDS.iter().position(|k| *k == e.kind()).map_or(u8::MAX, |i| u8::try_from(i + 1).unwrap_or(u8::MAX));
            let _ = self.failed.compare_exchange(0, code, Ordering::SeqCst, Ordering::SeqCst);
        }
        r
    }

    /// Whether a file was at a name that was to be new.
    fn taken(&self) -> bool {
        KINDS.get(usize::from(self.failed.load(Ordering::SeqCst)).wrapping_sub(1)) == Some(&RefusalKind::AlreadyExists)
    }

    /// Why the write failed, in plain words, when the folder or file said.
    fn why(&self) -> Option<String> {
        if self.replaced.load(Ordering::SeqCst) && !self.durable.load(Ordering::SeqCst) {
            return Some(tr("the file was written, but the disk could not confirm it is safe").to_owned());
        }
        match self.failed.load(Ordering::SeqCst) {
            0 => None,
            code => {
                let why = plain(KINDS.get(usize::from(code) - 1).copied().unwrap_or(RefusalKind::Io));
                let left = self.claimed.load(Ordering::SeqCst) && !self.taken();
                Some(if left { trf("{why}, and an empty file of that name is left there", &[("why", &why)]) } else { why })
            }
        }
    }
}

/// The refusals [`plain`] tells apart; any other is said as a write that failed.
const KINDS: [RefusalKind; 7] = [
    RefusalKind::StorageFull,
    RefusalKind::Denied,
    RefusalKind::NotFound,
    RefusalKind::InvalidName,
    RefusalKind::Locked,
    RefusalKind::DurabilityUnknown,
    RefusalKind::AlreadyExists,
];

/// What a refusal of the disk means for a map's file, in plain words (no step names; rule 15).
pub(super) fn plain(kind: RefusalKind) -> String {
    match kind {
        RefusalKind::StorageFull => tr("the disk is full"),
        RefusalKind::Denied => tr("the system refused to let the editor write the file"),
        RefusalKind::NotFound => tr("its folder could not be found"),
        RefusalKind::InvalidName => tr("the file's name cannot be used"),
        RefusalKind::Locked => tr("another program holds the file"),
        RefusalKind::DurabilityUnknown => tr("the file was written, but the disk could not confirm it is safe"),
        RefusalKind::AlreadyExists => tr("a file was put there meanwhile, so it was left as it is"),
        _ => tr("the file could not be written"),
    }
    .to_owned()
}

/// A write's folder, watched ([`Watch`]), publishing in the order of its generation.
struct Watched {
    inner: Box<dyn DirCap>,
    watch: Arc<Watch>,
    order: (u64, Arc<Publication>),
}

/// A watched write's temporary file.
struct WatchedSink {
    inner: Box<dyn Sink>,
    watch: Arc<Watch>,
}

impl Sink for WatchedSink {
    fn write_all(&mut self, bytes: &[u8]) -> Result<(), IoRefusal> {
        self.watch.note(self.inner.write_all(bytes))
    }

    fn sync_data(&mut self) -> Result<(), IoRefusal> {
        self.watch.note(self.inner.sync_data())
    }

    fn sync_all(&mut self) -> Result<(), IoRefusal> {
        self.watch.note(self.inner.sync_all())
    }
}

impl Watched {
    /// Runs `put`, which puts this write's file in place (`true`), unless a newer write was published first. A second one
    /// takes it back out ([`DirCap::exchange`]).
    fn publish(&self, put: impl FnOnce(&dyn DirCap) -> Result<bool, IoRefusal>) -> Result<bool, IoRefusal> {
        let (generation, publication) = &self.order;
        let mut newest = publication.0.write().unwrap_or_else(PoisonError::into_inner);
        if *newest > *generation {
            self.watch.superseded.store(true, Ordering::SeqCst);
            return Err(IoRefusal::new(RefusalKind::Io, "a newer write of the map's file was published first"));
        }
        let done = put(self.inner.as_ref())?;
        if done {
            *newest = *generation;
            self.watch.replaced.fetch_xor(true, Ordering::SeqCst);
        }
        Ok(done)
    }
}

impl DirCap for Watched {
    fn list(&self) -> Result<Vec<Entry>, IoRefusal> {
        self.inner.list()
    }

    fn open_read(&self, name: &Name) -> Result<Box<dyn Source>, IoRefusal> {
        self.inner.open_read(name)
    }

    fn create_new(&self, name: &Name) -> Result<Box<dyn Sink>, IoRefusal> {
        let sink = self.watch.note(self.inner.create_new(name))?;
        self.watch.claimed.store(true, Ordering::SeqCst);
        Ok(sink)
    }

    fn create_temporary(&self, temp: &TempName) -> Result<Box<dyn Sink>, IoRefusal> {
        self.watch.began.store(true, Ordering::SeqCst);
        let sink = self.watch.note(self.inner.create_temporary(temp))?;
        Ok(Box::new(WatchedSink { inner: sink, watch: self.watch.clone() }))
    }

    fn admit(&self, temp: &TempName, name: &Name) -> Access {
        self.inner.admit(temp, name)
    }

    fn open_append(&self, name: &Name) -> Result<Box<dyn Sink>, IoRefusal> {
        self.inner.open_append(name)
    }

    fn replace(&self, temp: &Name, name: &Name) -> Result<(), IoRefusal> {
        self.publish(|dir| self.watch.note(dir.replace(temp, name)).map(|()| true)).map(drop)
    }

    fn publish_new(&self, temp: &Name, name: &Name) -> Result<bool, IoRefusal> {
        // No new version, but a file that was there: it has its name back, or one beside, whatever was published since.
        if !temp.is_reserved() {
            return self.inner.publish_new(temp, name);
        }
        self.publish(|dir| self.watch.note(dir.publish_new(temp, name)))
    }

    /// Not noted: a file that is gone is one that changed, which the write says itself.
    fn exchange(&self, temp: &Name, name: &Name) -> Result<bool, IoRefusal> {
        self.publish(|dir| dir.exchange(temp, name))
    }

    /// Not published by it, nor noted: what is there goes back if it is another's, or the new file takes its place.
    fn take_aside(&self, name: &Name, aside: &Name) -> Result<bool, IoRefusal> {
        self.inner.take_aside(name, aside)
    }

    fn mark(&self, name: &Name) -> Result<Option<(FileId, FileStamp)>, IoRefusal> {
        self.inner.mark(name)
    }

    fn remove(&self, name: &Name) -> Result<(), IoRefusal> {
        self.inner.remove(name)
    }

    fn sync(&self) -> Result<(), IoRefusal> {
        self.watch.note(self.inner.sync())?;
        if self.watch.replaced.load(Ordering::SeqCst) {
            self.watch.durable.store(true, Ordering::SeqCst);
        }
        Ok(())
    }

    fn try_lock(&self, name: &Name) -> Result<Box<dyn LockGuard>, IoRefusal> {
        self.inner.try_lock(name)
    }
}

/// Why a write of a map's file failed, in plain words: what its folder and file said, else the
/// engine's own sentence (a map too large for the format, say).
fn write_why(watch: &Watch, e: &ToolError) -> FileError {
    if let ToolError::FileInDoubt { detail } = e {
        return FileError { why: message(detail), doubt: true };
    }
    let why = watch.why().unwrap_or_else(|| match e {
        ToolError::NotSaved { .. } => tr("the file could not be written").to_owned(),
        other => message(&other.message()).trim_end_matches('.').to_owned(),
    });
    why.into()
}

/// The file name stem a title gives: characters a file name cannot hold become `-`, the spaces
/// round it go, and it keeps at most [`MAX_STEM`] bytes, whole characters; nothing left gives
/// [`UNTITLED_FILE`].
pub(crate) fn file_stem(text: &str) -> String {
    let mapped: String =
        text.trim().chars().map(|c| if c.is_control() || matches!(c, '/' | '\\' | ':' | '<' | '>' | '"' | '|' | '?' | '*') { '-' } else { c }).collect();
    let mut stem = String::new();
    for c in mapped.chars() {
        if stem.len() + c.len_utf8() > MAX_STEM {
            break;
        }
        stem.push(c);
    }
    let stem = stem.trim_end_matches(['.', ' ']).trim();
    if stem.is_empty() { UNTITLED_FILE.to_owned() } else { stem.to_owned() }
}

/// What an attached map says about its recovery folder.
fn attached_sentence(app: Option<&dyn RecoveryFolders>) -> String {
    if app.is_some_and(|app| app.stopped().is_some()) {
        return tr("Edits are kept in this page only until you save.").to_owned();
    }
    if super::IN_A_PAGE {
        return tr("Your browser keeps your edits too, in case this page closes. Save to have the map as a file.").to_owned();
    }
    tr("Unsaved work can be recovered.").to_owned()
}

/// Why a recovery folder was not given to a map.
enum Attach {
    /// Another session, in this window or another, holds its lock: the map is open there.
    Locked,
    /// It holds the edits of a session that ended without closing the map.
    Left,
    Failed(String),
}

/// Why the last write of the map's file failed, in plain words.
#[derive(Clone, Debug)]
pub(crate) struct FileError {
    why: String,
    /// The file is not as it was either: `why` says, in whole sentences, what is where (rule 15).
    doubt: bool,
}

impl From<String> for FileError {
    fn from(why: String) -> Self {
        FileError { why, doubt: false }
    }
}

impl FileError {
    /// What is said of a write to `path`.
    fn sentence(&self, path: &str) -> String {
        let of = [("path", path), ("why", self.why.as_str())];
        if self.doubt { trf("Saving to {path} went wrong. {why}", &of) } else { trf("Not saved to {path}: {why}.", &of) }
    }
}

/// [`Editor::hold_own`]'s.
type OwnHold = (Option<destination::Known>, Option<MapId>, Option<Box<dyn LockGuard>>);

/// What saving before closing came to ([`Editor::save_before_close`]).
enum SaveOutcome {
    Saved,
    /// Nothing written: whether to replace a file is asked first ([`Prompt::Replace`], [`Prompt::Changed`], [`Prompt::Older`]).
    Asked,
    Cancelled,
    Failed,
}

/// What the claim of the map's own file goes by.
struct Own<'a> {
    may: May,
    known: Option<destination::Known>,
    in_doubt: &'a [[u8; 32]],
    holds: Option<MapId>,
    raise: Raise<'a>,
    /// A save is a download, which writes over nothing.
    download: bool,
}

/// Claims the map's own file, `known` as this editor last read or wrote it, or as a write `in_doubt` had it: one that the disk
/// did not confirm may be there all the same, and it is ours.
fn claim_own(target: &ReplaceTarget, own: &Own<'_>) -> Result<Claim, Unclaimed> {
    let as_known = |known, raise| match (claim(target, own.may, known, own.holds, None, raise), known) {
        (Err(Unclaimed::NotAsKnown(there)), Some((id, _))) if own.in_doubt.contains(&there) => {
            claim(target, own.may, Some((id, there)), own.holds, None, raise)
        }
        (claimed, _) => claimed,
    };
    match as_known(own.known, own.raise) {
        Err(Unclaimed::Older(there)) if own.download => as_known(own.known, Raise { agreed: Some(there), ..own.raise }),
        claimed => claimed,
    }
}

/// Why a file was left as it is instead of saved over, in plain words.
fn unclaimed(why: &Unclaimed) -> String {
    match why {
        Unclaimed::Taken => tr("a file is there already; choose another name").to_owned(),
        Unclaimed::NotAsKnown(_) => tr("it was changed by another program or computer").to_owned(),
        Unclaimed::NotAMap => tr("it is not a map file this editor can read, so it was left as it is").to_owned(),
        Unclaimed::Newer(why) => message(why).trim_end_matches('.').to_owned(),
        Unclaimed::Older(_) => tr("it was made with an older version, so it was left as it is").to_owned(),
        Unclaimed::Open => tr("that file is open in another FantasyMapCraft window").to_owned(),
        Unclaimed::NoLocks => tr("it holds another map, and an editor with no data folder cannot tell whether another window has that map open").to_owned(),
        Unclaimed::Lock(e) => trf("whether another window has that map open could not be checked ({why})", &[("why", &plain(e.kind()))]),
        Unclaimed::Changed => tr("the file changed while it was being saved").to_owned(),
        Unclaimed::File(e) => plain(e.kind()),
    }
}

/// That the file at `path`, which `start` begins, was not opened, by its name: a newer program made it, or else `why`.
pub(crate) fn not_opened(path: &str, start: &[u8], why: &Message) -> String {
    let name = super::changed::stem(path);
    match bundle::needs_newer(start).and_then(|e| e.newer(name)) {
        Some(newer) => format!("{} {}", message(&newer), tr("Update the program to open it. The file has not been changed.")),
        None => trf("“{name}” was not opened. {why}", &[("name", name), ("why", &message(why))]),
    }
}

/// [`unclaimed`] of the map's own file, by an editor that has `locks` to ask, or none.
fn left(why: &Unclaimed, locks: bool) -> String {
    match why {
        Unclaimed::NoLocks if locks => tr("another map was saved in this file, so it was left as it is; save this one under another name").to_owned(),
        Unclaimed::NoLocks => tr("the file was changed since this editor last read or saved it, so it was left as it is; save under another name").to_owned(),
        Unclaimed::Lock(e) => trf(
            "whether another window has this map open could not be checked ({why}), so the file was left as it is; save under another name",
            &[("why", &plain(e.kind()))],
        ),
        why => unclaimed(why),
    }
}

/// An action the title bar offers beside what it says about saving.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TitleAction {
    /// Writes the map's file again (row 3).
    Retry,
    /// Retry while the journal fails (row 1): decides the edit in doubt and lifts the fence
    /// ([`Editor::resolve_journal`]).
    Resolve,
    /// Save as… under the name the failure rows give it (row 3).
    SaveElsewhere,
    SaveAs,
}

/// What the title bar says about saving (D170, first match wins): the words, whether it is a
/// failure, the tooltip, and the actions offered.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct TitleState {
    pub text: String,
    pub bad: bool,
    pub tip: Option<String>,
    pub actions: Vec<TitleAction>,
}

impl Editor {
    // ---- maps and files ---------------------------------------------------------------------

    /// Start with the start screen's current choices (R5 V8b): the recipe they resolve to,
    /// through [`Editor::start_map`].
    pub fn new_map(&mut self) {
        let recipe = self.screen.recipe();
        self.start_map(recipe);
    }

    /// File › Close (D170, N115): closes the open map (asking Save, Don't save, or Cancel if it
    /// has unsaved edits) and returns to the start screen with no map open.
    pub fn close(&mut self) {
        if self.session.map().is_none() {
            return;
        }
        self.replace_map(After::Close);
    }

    /// Runs the depth warning's action: `painted.settle` as the engine offered it.
    pub(crate) fn take_settle_offer(&mut self) {
        if let Some(offer) = self.settle_offer.take() {
            let command = offer.command.clone();
            self.run(&command, offer.params);
        }
    }

    /// The depth warning's action now offered, by its label (tests and hosts).
    pub fn settle_offer(&self) -> Option<&str> {
        self.settle_offer.as_ref().map(|o| o.label.as_str())
    }

    /// Whether the open map is an untouched blank new map (no committed or pending changes since
    /// `map.new`, R7): it closes without asking and its title says "Not saved" rather than
    /// "Edited, not saved". A Start-made map with setup commits (paper, generated land) has moved
    /// past `self.created` and counts as edited.
    pub(crate) fn is_untouched_blank(&self) -> bool {
        self.session.map().is_some()
            && self.file.is_none()
            && self.created == Some(self.session.committed_revision())
            && self.pending.is_empty()
            && self.session.pending().next().is_none()
            && !self.painting.is_open()
            && self.session.recovered_strokes().is_empty()
            && self.session.undurable_decisions().is_empty()
    }

    /// Whether the open map has changes not yet written to its file: committed edits since its
    /// last save (or a non-blank new/recovered map with no file yet), pending edits (including an
    /// open stroke), unresolved recovered strokes awaiting Restore/Discard, or undurable stroke
    /// decisions. An untouched blank new map returns `false`.
    pub fn has_unsaved_edits(&self) -> bool {
        if self.session.map().is_none() || self.is_untouched_blank() {
            return false;
        }
        self.file.is_none()
            || self.written != Some(self.session.committed_revision())
            || !self.pending.is_empty()
            || self.session.pending().next().is_some()
            || self.painting.is_open()
            || !self.session.recovered_strokes().is_empty()
            || !self.session.undurable_decisions().is_empty()
    }

    /// Closes the open map, then does `then`. A map with unsaved edits asks Save, Don't save, or
    /// Cancel before closing (D170).
    pub(crate) fn replace_map(&mut self, then: After) {
        // A Start's setup ends before anything replaces its map (R5 V8a, ruling 7).
        if self.setting() {
            return self.refuse_while_setting();
        }
        // Any other replacement supersedes a Start not yet made (ruling 1).
        if !matches!(then, After::Start(_)) {
            self.starting = None;
        }
        self.settle_offer = None;
        self.kept_said = None;
        if let After::Open(ref path) = then
            && self.session.map().is_some()
            && self.is_own_file(path)
        {
            if self.screen.over.is_some() {
                self.back();
            } else {
                self.say(tr("That map is already open here."));
            }
            return;
        }
        if self.session.map().is_some() {
            // What is typed and does not fit is asked about too: it would be lost.
            self.finish_shown.unfit = self.settle_leaving(false);
            // Take any write in flight first (bounded): a finished write updates `written` so we
            // don't ask unnecessarily, and a hung write refuses the replacement immediately.
            if let Some(why) = self.settle_flight() {
                let text = trf("The map was not closed: {why}. Your edits are kept for recovery; close again in a moment.", &[("why", &why)]);
                self.warn(text);
                return;
            }
            if self.finish_shown.unfit.is_some() || self.has_unsaved_edits() {
                self.prompt = Some(Prompt::CloseUnsaved { then });
                return;
            }
            // A recovery folder that has the only copy left is not cleared.
            if !self.file_holds_it(&then) {
                return;
            }
            if !then.lets_go_itself() && !self.close_map_clean() {
                return;
            }
        }
        self.proceed(then, false);
    }

    /// Every way of leaving the map comes through here before anything is closed, written or kept: placed points, the typed name and what
    /// Properties and the finishing panels still show or have typed (#651) become edits of the map. What does not fit, in words
    /// ([`Editor::settle_finishing`]).
    pub(super) fn settle_leaving(&mut self, leaving: bool) -> Option<String> {
        self.leave_steps();
        if !self.leave_label_tool() {
            return self.said.as_ref().map(|(text, _)| text.clone());
        }
        // Scales being changed are never kept but by their own release (D217).
        self.drop_scaling();
        self.settle_drafts();
        self.settle_finishing(leaving)
    }

    fn proceed(&mut self, then: After, discard: bool) {
        // Another replacement going ahead clears a Start (ruling 1): its follow-ups never run.
        if !matches!(then, After::Start(_)) {
            self.starting = None;
        }
        match then {
            After::Quit => self.closed = true,
            After::Close => self.return_to_start_screen(),
            After::Start(id) => self.make_map(id),
            After::Open(path) => self.open_now(&path, discard),
            After::Recover(id) => self.recover_now(&id, discard),
        }
    }

    /// Returns to the start screen with no map open (File › Close, D170).
    fn return_to_start_screen(&mut self) {
        self.screen = crate::panels::start::Screen::new(self.start_recipe(MapKind::World), None);
        self.sheet = None;
        self.focus = None;
        if !self.said.as_ref().is_some_and(|(_, bad)| *bad) {
            self.say(tr("Closed the map."));
        }
    }

    /// Makes the map of the Start `id` (R5 V8a), only while it is the current Start: `map.new`
    /// with the recipe's seed and extent on a fresh session, adopted (the adoption number moves)
    /// and attached at once, so every setup commit is durable in its recovery folder. No `.fmap`
    /// file is claimed or written (D170). A failed `map.new` clears the Start.
    fn make_map(&mut self, id: u64) {
        // A superseded or cleared Start makes nothing.
        let Some(recipe) = self.asked_recipe(id) else { return };
        let mut s = match self.empty_session() {
            Ok(s) => s,
            Err(e) => {
                self.starting = None;
                return self.warn(e);
            }
        };
        let authority = self.authority();
        let cancel = CancelToken::new();
        let call = Call { invocation: None, authority: &authority, cancel: &cancel, progress: &NoProgress };
        match self.registry.submit(&mut s, "map.new", recipe.map_params(), &call) {
            Ok(_) => {
                self.adopt(s, None);
                self.created = Some(self.session.committed_revision());
                let title = self.session.map().map(|m| m.meta().title.clone()).unwrap_or_default();
                let kind = self.kind().map(|k| k.english()).unwrap_or_default();
                let head = trf("Made a new {kind}: {title}.", &[("kind", tr(kind)), ("title", &title)]);
                let tail = self.attach();
                let tail = self.after_close(tail);
                if self.begin_setup(id, &tail) {
                    return;
                }
                let tools = self.session.map().map(|m| super::start::tools_below(m.kind(), crate::app::on_grass(m))).unwrap_or_default().to_owned();
                let text = [head, tools, tail].into_iter().filter(|t| !t.is_empty()).collect::<Vec<_>>().join(" ");
                self.say(text);
                self.sheet = None;
                self.focus = Some(Focus::Tab(self.layer));
            }
            Err(r) => {
                self.starting = None;
                self.warn(message(&r.message()))
            }
        }
    }

    /// The map of `session` becomes the open one: its host look, the first layer, the canvas
    /// fitted to it.
    fn adopt(&mut self, session: Session, file: Option<MapFile>) {
        // What programs asked for until now was for the map before, or for none.
        self.hear_agents();
        self.session = session;
        self.session.set_not_offered(self.packages.not_shown().clone());
        // A newly adopted engine session has no export to repeat, and its crop fields
        // start unfilled for the new map: its first Crop takes the new map's view (#629).
        self.export.last = None;
        self.export.result = None;
        self.export.failed = None;
        self.export.request = None;
        self.export.crop_seeded = false;
        self.finish = Default::default();
        self.title = Default::default();
        self.travel_grid = Default::default();
        self.worked = Default::default();
        // Its fills have the ids another map's may have, and its steps the numbers.
        self.mix = Default::default();
        self.told_steps = Default::default();
        self.listed = Default::default();
        self.left_fills.clear();
        self.fills_said = None;
        self.arranging = None;
        self.agents.forget_locked();
        self.forget_land_area();
        self.reference = Default::default();
        // Every replacement moves the adoption number: a Start's setup runs only on its own map.
        self.adoptions += 1;
        // A save or close said to wait for the engine was the replaced map's.
        self.engine.after_wait = None;
        self.disk.forget();
        // The limits were checked when the editor started, so this cannot refuse (a refusal would
        // leave the session as it was).
        if self.host.memory.validate().is_ok() {
            let session = std::mem::replace(&mut self.session, Session::new().with_fonts(self.host.fonts));
            self.session = session.with_memory_limits(self.host.memory).unwrap_or_else(|_| Session::new().with_fonts(self.host.fonts));
        }
        if let Some(kind) = self.kind() {
            match fantasymapcraft_tools::packs::host_look(kind) {
                Ok(look) => self.session = std::mem::replace(&mut self.session, Session::new().with_fonts(self.host.fonts)).with_look(look),
                Err(e) => self.warn(message(&e.message())),
            }
        }
        self.file = file;
        self.watch = Default::default();
        self.older_agreed = None;
        self.written = None;
        self.created = None;
        self.file_error = None;
        self.writes.retire();
        self.pending.clear();
        self.steps.deactivate();
        self.steps.clear_fill_slots();
        // Suggested landmarks were the old map's.
        self.steps.landmarks = None;
        self.placing = None;
        // The old map's Label tool went at its close, a typed name added then (`close_map_inner`);
        // a name typed on another map is never added to this one. A warning that the old map
        // dropped a refused name stays, so it is still heard beside what the new map says.
        self.labeling = None;
        if !self.label_note.as_ref().is_some_and(|(_, bad)| *bad) {
            self.label_note = None;
        }
        // A new map: default map-unit sizes are taken once at its opening Fit view.
        let river_size = self.painting.river_size;
        self.painting = crate::canvas::brush::Painting::default();
        self.painting.river_size = river_size;
        self.layer = self.kind().map_or(0, super::start::first_layer);
        self.reset_canvas();
    }

    /// Whether the open map's edits are kept for recovery.
    pub(crate) fn recovery_keeps(&self) -> bool {
        self.session.is_durable() && self.host.app.as_ref().is_some_and(|app| app.stopped().is_none())
    }

    /// Reads which maps the question to recover offers, beside the frames: a large one takes a while.
    fn poll_left(&mut self, ctx: &egui::Context) {
        if let Some(read) = self.left.as_ref().and_then(Worker::poll) {
            self.left = None;
            if let (Ok(read), Some(Prompt::Recover(entries))) = (read, &mut self.prompt) {
                for (id, about) in read {
                    entries.iter_mut().filter(|e| e.id == id).for_each(|e| e.about = Some(about.clone()));
                }
            }
        }
        let (None, Some(app), Some(Prompt::Recover(entries))) = (&self.left, &self.host.app, &mut self.prompt) else { return };
        let mut folders = Vec::new();
        for entry in entries.iter_mut().filter(|e| !e.asked) {
            entry.asked = true;
            if let Ok(folder) = Name::new(&entry.id).and_then(|n| app.folder(&n)) {
                folders.push((entry.id.clone(), folder));
            }
        }
        if !folders.is_empty() {
            let read = move |cancel: &CancelToken| {
                let about = |folder| Session::left_in(folder, &BundleLimits::default()).ok().flatten();
                folders.iter().take_while(|_| !cancel.is_cancelled()).filter_map(|(id, folder)| Some((id.clone(), about(folder)?))).collect()
            };
            // Without it the question names the maps by their ids.
            self.left = Worker::start_waking("maps to recover", ctx.clone(), read).ok();
        }
    }

    /// Says, once, that the recovery folders stopped keeping edits.
    pub(crate) fn poll_recovery(&mut self, ctx: &egui::Context) {
        self.poll_left_files(ctx);
        self.drop_readied();
        self.poll_left(ctx);
        if self.stop_said {
            return;
        }
        if let Some(why) = self.host.app.as_ref().and_then(|app| app.stopped()) {
            self.stop_said = true;
            let why = if why.kind() == RefusalKind::StorageFull { tr("your browser's storage is full") } else { tr("your browser refused to store them") };
            let mut said = trf("Your edits are no longer kept for recovery: {why}. Save the map to have them in a file.", &[("why", why)]);
            if self.arrangements.changed {
                said = format!("{said} {}", tr("Arrangements kept or removed just now may be as before when the page is opened again."));
            }
            self.warn(said);
        }
    }

    /// Gives the open map its recovery folder; what that means, in a sentence.
    fn attach(&mut self) -> String {
        if super::IN_A_PAGE && self.host.app.is_none() {
            return tr("Edits are kept in this page only until you save.").to_owned();
        }
        if self.host.app.is_none() {
            return tr("This editor has no recovery folder: edits are kept in memory only until you save.").to_owned();
        }
        let mut session = std::mem::replace(&mut self.session, Session::new().with_fonts(self.host.fonts));
        let attached = self.attach_session(&mut session);
        self.session = session;
        match attached {
            Ok(()) => attached_sentence(self.host.app.as_deref()),
            Err(Attach::Locked) => {
                trf("The map could not be given a recovery folder, so edits are not saved: {why}", &[("why", &message(&ToolError::Locked.message()))])
            }
            Err(Attach::Left) => {
                trf("The map could not be given a recovery folder, so edits are not saved: {why}", &[("why", tr("it holds edits from before"))])
            }
            Err(Attach::Failed(e)) => trf("The map could not be given a recovery folder, so edits are not saved: {why}", &[("why", &e)]),
        }
    }

    /// Lets an attached candidate go unused, because the file changed after it was read: nothing
    /// is adopted and no file of the user's is written. Its recovery folder held no map before the
    /// attach (an attach is refused otherwise), and holds only the stale read now, which the file
    /// no longer holds: so `close_discard` clears the folder and releases its lock without writing
    /// any file. Should clearing be refused before `HEAD` goes, the folder keeps what was read,
    /// offered at the next start. Should it stop after `HEAD` is gone, the folder could not be
    /// fully cleared and nothing in it is offered again (the offer needs `HEAD`): said as that,
    /// with no promise of recovery. Files left behind are retired by the journal the next time
    /// this map is attached (`retire` after its new `HEAD`); until then they stay unlisted.
    fn discard_candidate(&self, mut candidate: Session) -> Result<(), String> {
        match candidate.close_discard() {
            Ok(closed) if closed.recovery == Recovery::Cleared => Ok(()),
            Ok(closed) if closed.recovery == Recovery::Kept => Err(tr("what was read is kept in its recovery folder and offered at the next start").to_owned()),
            Ok(_) => Err(tr("its recovery folder could not be fully cleared, so what was read is not offered at the next start").to_owned()),
            Err(e) => {
                let why = message(&e.message());
                // `HEAD` is still there: `close_discard` refused before touching the folder, and
                // `close` with no file never clears it while the map is present (and a failed
                // `close` leaves the candidate to be dropped with `HEAD` intact), so what was
                // read is offered at the next start either way.
                if let Ok(stamp) = self.stamp() {
                    let _ = candidate.close(None, &stamp);
                }
                Err(trf("what was read is kept in its recovery folder and offered at the next start ({why})", &[("why", why.trim_end_matches('.'))]))
            }
        }
    }

    /// Gives `session`'s map its recovery folder, which takes that folder's lock: the map's
    /// ownership (R5 V3 §2). Refused while another session holds it, or when the folder holds a
    /// map a session left; nothing is changed then.
    fn attach_session(&self, session: &mut Session) -> Result<(), Attach> {
        let Some(app) = self.host.app.as_ref() else { return Err(Attach::Failed(tr("this editor has no recovery folders").to_owned())) };
        let Some(id) = session.map().map(|m| m.meta().id.to_string()) else { return Ok(()) };
        let options = self.durable_options().map_err(Attach::Failed)?;
        let folder = Name::new(&id).and_then(|n| app.folder(&n)).map_err(|e| Attach::Failed(e.detail().to_owned()))?;
        match session.attach(folder, options) {
            Ok(_) => Ok(()),
            Err(ToolError::Locked) => Err(Attach::Locked),
            Err(_) if app.recoverable().is_ok_and(|left| left.iter().any(|n| n.as_str() == id)) => Err(Attach::Left),
            Err(e) => Err(Attach::Failed(message(&e.message()).trim_end_matches('.').to_owned())),
        }
    }

    /// Opens a map file the user chooses.
    pub fn open(&mut self) {
        let start = self.maps_shown();
        match self.host.dialogs.open_map(start.as_deref()) {
            Choice::Chosen(path) => self.open_path(&path),
            Choice::Cancelled | Choice::Later => {}
            Choice::Failed(why) => self.warn(trf("Nothing was opened: {why}", &[("why", &why)])),
        }
    }

    /// A host that answers [`super::Choice::Later`]: the chosen file could not be read.
    pub fn could_not_open(&mut self, why: &str) {
        self.warn(trf("Nothing was opened: {why}", &[("why", why)]));
    }

    /// Opens the map file at `path` (asking Save, Don't save, or Cancel if the open map has
    /// unsaved edits).
    pub fn open_path(&mut self, path: &str) {
        self.replace_map(After::Open(path.to_owned()));
    }

    /// Opens the map file the app was started with, as a file manager does: once what the editor asks at its start (a map to
    /// recover) is answered.
    pub fn start_with(&mut self, path: String) {
        self.started_with = Some(path);
    }

    /// Opens the map file at `path`, which was open before the program started again by itself: at once, and what the start asks (another map to
    /// recover) is asked over it.
    pub fn start_again_with(&mut self, path: String) {
        self.started_again = true;
        self.start_with(path);
    }

    /// Whether that file is still to be opened.
    pub(super) fn starts_with_a_map(&self) -> bool {
        self.started_with.is_some()
    }

    pub(crate) fn open_started_with(&mut self) {
        if (self.prompt.is_none() || self.started_again)
            && let Some(path) = self.started_with.take()
        {
            self.open_path(&path);
        }
    }

    /// Opens the map file at `path` in the order of R5 V3 §2 "Open" (ruling 1): when opening
    /// another map (a different `MapId`), the candidate is read and attached, taking its lock,
    /// **before** the open map is closed, so two windows opening one map never both edit it. When
    /// reopening a different file that shares the open map's `MapId` (e.g. reopening A after Save
    /// as B, D170), this window already holds that map's lock, so the open map is closed first
    /// after validating `path`, releasing the lock for the candidate. Opening the exact file
    /// already open here does nothing and says so (or returns from the start screen).
    ///
    /// **What is adopted is what the lock covers** (PR #364 ruling 1). Between the first read and
    /// the attach, another window may have saved another map over the file (holding that map's
    /// lock, not this one's), or edited and closed this map: so, with the lock held, the file is
    /// read again and must be the same bytes. If it is not, the candidate is let go unused
    /// ([`Editor::discard_candidate`]: nothing adopted, no file written) and the open starts once
    /// more from the read; changed again, it is refused and said. When the open map's close fails
    /// after the attach, the candidate is closed with no target: its recovery folder is kept and
    /// offered at the next start, its lock let go, no file written, and the editor says so.
    fn open_failed(&mut self, closed_open: bool, previous_file: Option<&str>, why: String) {
        if !closed_open {
            // In the start screen's main area too, where the person looks.
            self.screen.refuse(&why);
            return self.warn(why);
        }
        let tail = match previous_file {
            Some(prev) => trf("The previously open map was closed; {prev} is unchanged.", &[("prev", prev)]),
            None => tr("The previously open map was closed.").to_owned(),
        };
        self.warn(format!("{why} {tail}"));
    }

    /// Opens the map's own file at `path` once more in place of the open map, whose edits go: they were kept elsewhere. Whether
    /// its edits are backed up from now on, as every map's are.
    pub(super) fn open_again(&mut self, path: &str) -> bool {
        (self.starting, self.settle_offer) = (None, None);
        self.open_from(path, true, true);
        self.recovery_keeps()
    }

    fn open_now(&mut self, path: &str, discard: bool) {
        self.open_from(path, discard, false);
    }

    /// `again`: the open map's own file is opened as any other of its map.
    fn open_from(&mut self, path: &str, discard: bool, again: bool) {
        self.finish_left_files();
        // Without a data folder there is no lock to take: the open goes on as before, in memory.
        let attached = self.host.app.is_some();
        let mut tries = 0;
        let mut closed_open = false;
        let mut previous_file: Option<String> = None;
        let (mut candidate, read) = loop {
            tries += 1;
            let bytes = match read_file(self.host.files.as_ref(), path) {
                Ok(b) => b,
                Err(e) => return self.open_failed(closed_open, previous_file.as_deref(), e),
            };
            let candidate = match Session::from_bundle(&bytes, None, &BundleLimits::default()) {
                Ok(s) => s,
                Err(e) => return self.open_failed(closed_open, previous_file.as_deref(), not_opened(path, &bytes, &e.message())),
            };
            let same_id = self.session.map().is_some() && candidate.map().map(|m| m.meta().id) == self.session.map().map(|m| m.meta().id);
            if same_id && !again && self.is_own_file(path) {
                self.remember_map();
                if self.screen.over.is_some() {
                    self.back();
                } else {
                    self.say(tr("That map is already open here."));
                }
                return;
            }
            match self.is_renamed(path, &bytes) {
                Renamed::Another => {}
                Renamed::Same | Renamed::Asked => return,
            }
            let mut candidate = candidate.with_packs(self.loaded_packs()).with_fonts(self.host.fonts).with_nonce((self.host.nonce)());
            // The pen is lifted first, as a close does.
            self.lift_pen();
            self.leave_steps();
            // A different file with the same MapId (e.g. Save as B, then reopen A): this window
            // owns that recovery folder's lock, so close the open map first (already clean or
            // answered by the user) to release the lock for the candidate.
            if same_id {
                previous_file = self.path().map(str::to_owned);
                let closed = if discard { self.close_map_discard() } else { self.close_map_clean() };
                if !closed {
                    return;
                }
                closed_open = true;
            }
            if !attached {
                break (candidate, fantasymapcraft_base::blake3::hash(&bytes));
            }
            match self.attach_session(&mut candidate) {
                Ok(()) => {}
                Err(Attach::Locked) => {
                    return self.open_failed(
                        closed_open,
                        previous_file.as_deref(),
                        trf("{path} was not opened: that map is open in another FantasyMapCraft window.", &[("path", path)]),
                    );
                }
                Err(Attach::Left) => {
                    self.open_failed(
                        closed_open,
                        previous_file.as_deref(),
                        trf("{path} was not opened: that map has edits kept from when it was last open. Recover them first.", &[("path", path)]),
                    );
                    let id = candidate.map().map(|m| m.meta().id.to_string()).unwrap_or_default();
                    match &mut self.prompt {
                        Some(Prompt::Recover(entries)) if entries.iter().any(|e| e.id == id) => {}
                        Some(Prompt::Recover(entries)) => entries.push(RecoverEntry::new(id)),
                        _ => self.prompt = Some(Prompt::Recover(vec![RecoverEntry::new(id)])),
                    }
                    return;
                }
                Err(Attach::Failed(why)) => {
                    return self.open_failed(closed_open, previous_file.as_deref(), trf("{path} was not opened: {why}.", &[("path", path), ("why", &why)]));
                }
            }
            // The lock is held: the file must still be what was read.
            if read_file(self.host.files.as_ref(), path).is_ok_and(|again| again == bytes) {
                break (candidate, fantasymapcraft_base::blake3::hash(&bytes));
            }
            if let Err(why) = self.discard_candidate(candidate) {
                return self.open_failed(
                    closed_open,
                    previous_file.as_deref(),
                    trf("{path} was not opened: it changed while it was being opened, and {why}", &[("path", path), ("why", &why)]),
                );
            }
            if tries >= 2 {
                return self.open_failed(
                    closed_open,
                    previous_file.as_deref(),
                    trf("{path} was not opened: it changed while it was being opened. Try again.", &[("path", path)]),
                );
            }
        };
        if self.session.map().is_some() && !(if discard { self.close_map_discard() } else { self.close_map_clean() }) {
            // The open map stays; the candidate goes, its folder kept, its lock let go, no file
            // written. What the close said comes first.
            let before = self.said().unwrap_or_default().to_owned();
            let kept = if attached {
                match self.stamp().and_then(|stamp| candidate.close(None, &stamp).map_err(|e| message(&e.message()))) {
                    Ok(_) => trf("{path} was not opened; what was read is kept in its recovery folder and offered at the next start.", &[("path", path)]),
                    Err(why) => trf("{path} was not opened; its recovery folder could not be closed: {why}", &[("path", path), ("why", &why)]),
                }
            } else {
                trf("{path} was not opened.", &[("path", path)])
            };
            drop(candidate);
            return self.warn([before, kept].into_iter().filter(|t| !t.is_empty()).collect::<Vec<_>>().join(" "));
        }
        let last = candidate.map().map(|m| (m.meta().id, read));
        self.adopt(candidate, Some(MapFile { shown: path.to_owned(), last }));
        let tail = if attached { attached_sentence(self.host.app.as_deref()) } else { self.attach() };
        // The file holds the map as it was read.
        self.written = Some(self.session.committed_revision());
        self.writes.written = self.writes.generation;
        self.remember_map();
        let opened = [trf("Opened {path}.", &[("path", path)]), tail].into_iter().chain(self.regrouped()).collect::<Vec<_>>().join(" ");
        let said = self.after_close(opened);
        self.say(said);
        self.focus = Some(Focus::Tab(self.layer));
    }

    /// The open map's file is at `path` now, and holds the map as it is open: it was given another name.
    pub(super) fn goes_by(&mut self, path: &str) {
        let last = self.file.as_ref().and_then(|f| f.last);
        self.file = Some(MapFile { shown: path.to_owned(), last });
        self.watch = Default::default();
        self.file_error = None;
        self.remember_map();
        if self.screen.over.is_some() {
            self.back();
        }
        self.say(trf("Opened {path}.", &[("path", path)]));
        self.focus = Some(Focus::Tab(self.layer));
    }

    /// What is told of the open map's groups that were put together as it was opened.
    fn regrouped(&self) -> Option<String> {
        self.session.regrouped().map(message)
    }

    /// Recovers the map the recovery folder `id` holds and goes on editing it (no file yet, never
    /// writing any earlier `.fmap` until the user saves: D170). On failure the recovery prompt
    /// stays, with the reason beside that map.
    pub fn recover(&mut self, id: &str) {
        if self.setting() {
            return self.refuse_while_setting();
        }
        let entries = match self.prompt.take() {
            Some(Prompt::Recover(entries)) => entries,
            other => {
                self.prompt = other;
                Vec::new()
            }
        };
        // The open map is let go only for one that was read whole and is held, through what is asked about the open one.
        let failed = if self.session.map().is_none() {
            self.recover_inner(id, false)
        } else {
            match self.ready_left(id) {
                Ok(readied) => {
                    self.readied = Some((id.to_owned(), readied));
                    self.replace_map(After::Recover(id.to_owned()));
                    return self.drop_readied();
                }
                Err(why) => Err(why),
            }
        };
        if let Err(why) = failed {
            self.warn(trf("The map {id} could not be recovered: {why}", &[("id", id), ("why", &why)]));
            if !entries.is_empty() {
                let entries = entries.into_iter().map(|e| if e.id == id { RecoverEntry { failed: Some(why.clone()), ..e } } else { e }).collect();
                self.prompt = Some(Prompt::Recover(entries));
            }
        }
    }

    /// Leaves the map `id` in its recovery folder for now: the prompt offers the others.
    pub fn skip_recovery(&mut self, id: &str) {
        let mut declined = false;
        if let Some(Prompt::Recover(entries)) = &mut self.prompt {
            declined = entries.iter().any(|e| e.id == id && e.file.is_some());
            entries.retain(|e| e.id != id);
            if entries.is_empty() {
                self.prompt = None;
            }
        }
        if declined {
            self.decline_left(id);
        }
    }

    /// The map the recovery folder `id` holds, read whole, its folder's lock held and nothing written; or why not.
    fn ready_left(&mut self, id: &str) -> Result<Readied, String> {
        self.finish_left_files();
        let options = self.durable_options()?;
        let Some(app) = self.host.app.as_ref() else { return Err(tr("This editor has no recovery folders.").to_owned()) };
        let folder = Name::new(id).and_then(|n| app.folder(&n)).map_err(|e| e.detail().to_owned())?;
        Session::ready(folder, None, options).map_err(|e| message(&e.message()))
    }

    /// Lets go of a map held to be recovered once nothing is asked about the open one any more: it stays in its folder as it was.
    pub(crate) fn drop_readied(&mut self) {
        if self.prompt.is_none() {
            self.readied = None;
        }
    }

    fn recover_now(&mut self, id: &str, discard: bool) {
        if let Err(why) = self.recover_inner(id, discard) {
            self.warn(trf("The map {id} could not be recovered: {why}", &[("id", id), ("why", &why)]));
        }
    }

    /// Recovers the map `id` and lets the open one go for it, once the recovered one goes on in its folder: `discard`ed or closed clean.
    fn recover_inner(&mut self, id: &str, discard: bool) -> Result<(), String> {
        let readied = match self.readied.take() {
            Some((of, readied)) if of == id => readied,
            _ => self.ready_left(id)?,
        };
        let packs = self.loaded_packs();
        match readied.go_on() {
            Ok((mut s, recovered)) => {
                if self.session.map().is_some() && !(if discard { self.close_map_discard() } else { self.close_map_clean() }) {
                    // The open map stays, and says why; the other goes back to its folder.
                    let before = self.said().unwrap_or_default().to_owned();
                    let kept = match self.stamp().and_then(|stamp| s.close(None, &stamp).map_err(|e| message(&e.message()))) {
                        Ok(_) => trf("The map {id} was not recovered; it is offered again at the next start.", &[("id", id)]),
                        Err(why) => trf("The map {id} was not recovered; its recovery folder could not be closed: {why}", &[("id", id), ("why", &why)]),
                    };
                    self.warn([before, kept].into_iter().filter(|t| !t.is_empty()).collect::<Vec<_>>().join(" "));
                    return Ok(());
                }
                self.adopt(s.with_packs(packs).with_fonts(self.host.fonts).with_nonce((self.host.nonce)()), None);
                let mut text = tr("Recovered the map with the edits that were kept.").to_owned();
                if recovered.torn_tail {
                    text.push(' ');
                    text.push_str(tr("The last write before the crash was cut short and never confirmed; it was dropped."));
                }
                text.push(' ');
                text.push_str(tr("The earlier file, if any, was left as it was; press Save to write a map file."));
                let text = [text].into_iter().chain(self.regrouped()).collect::<Vec<_>>().join(" ");
                let text = self.after_close(text);
                self.say(text);
                self.focus = Some(Focus::Tab(self.layer));
                Ok(())
            }
            Err(e) => Err(message(&e.message())),
        }
    }

    /// Saves to the map's file now (Ctrl S), or asks for one; `as_new` asks always (Save as…).
    /// A new or recovered map has no file yet, so its first Ctrl S asks for a name (defaulting to
    /// the title, in the maps folder: D170).
    pub fn save(&mut self, as_new: bool) {
        self.save_or_put_off(as_new);
        self.end_agreement();
    }

    fn save_or_put_off(&mut self, as_new: bool) {
        if self.session.map().is_none() {
            return;
        }
        // The first save waits until a Start's setup ends (R5 V8a, ruling 7).
        if self.setting() {
            return self.refuse_while_setting();
        }
        if crate::app::CANNOT_SAVE {
            return self.warn(crate::app::cannot_save());
        }
        let name = self.labeling.as_ref().is_some_and(|l| l.draft.is_some());
        if name || self.has_drafts() || self.has_finishing() {
            // The engine's batches an edit waits for first, said on a frame of its own.
            if !self.engine_wait_said(super::engine::AfterWait::Save { as_new }) {
                return;
            }
            // Finish the field through the usual label.add path, keeping Label in hand.
            // Admission alone is not a commit: the snapshot must include the settled name.
            if name && !self.commit_label_draft() || !self.settle_drafts() || self.settle_finishing(false).is_some() {
                return;
            }
            let drained = self.drain();
            let (failed, behind) = (drained.failure().is_some(), drained.behind);
            self.outcomes(drained.settled);
            if failed {
                return;
            }
            if let Some(behind) = behind {
                return self.warn(behind.not_saved());
            }
            if self.painting.is_open() || self.session.pending().next().is_some() {
                return self.warn(tr("The map was not saved: pending edits could not be finished."));
            }
        }
        self.drain_shortly();
        if !as_new && self.file.is_some() {
            // On a worker; once it is written, "Saved to …" is said.
            if let Err(why) = self.write_file(true) {
                self.file_failed(&why.into());
            }
            return;
        }
        match self.ask_map_file() {
            Ok(Some(named)) => self.save_file(named.path, named.completed.then_some(Replacing::Map)),
            Ok(None) => {}
            Err(why) => self.warn(trf("Nothing was saved: {why}", &[("why", &why)])),
        }
    }

    /// Your maps folder as the user sees it, when the editor has one: where the dialogs start.
    pub(super) fn maps_shown(&self) -> Option<String> {
        match &self.maps {
            Some(Ok(m)) => Some(m.shown.clone()),
            _ => None,
        }
    }

    /// Writes the committed map to `path` (Save as, or first Save, or Save before close),
    /// atomically; on success the map's file is there from now on, and any earlier file is never
    /// written again (D170). The destination's ownership is checked first and held until the write
    /// is published (R5 V3 §2 "Save as…", verify ruling 1; [`Editor::claim_destination`]): another
    /// window's open map is refused, and so is a file whose ownership cannot be established.
    ///
    /// `ask` is given for a name completed with its ending (#667): a file already there is then left
    /// as it is and asked about first, going on with `ask`. The claim on the name tells, so a file
    /// made there meanwhile is not replaced unasked either.
    pub(super) fn save_file(&mut self, path: String, ask: Option<Replacing>) {
        // Whatever comes of this save, what was agreed to was for it.
        let agreed = self.take_agreement(&path);
        let stamp = match self.stamp() {
            Ok(s) => s,
            Err(e) => return self.warn(e),
        };
        // The write in flight ends first, so the frame never waits on its publication (C4).
        if let Some(why) = self.settle_flight() {
            return self.warn(trf("Not saved to {path}: {why}. Try again in a moment.", &[("path", &path), ("why", &why)]));
        }
        // Save as onto the map's own file is a write of that file: a failure is its failure state.
        // Only a different destination leaves the map's file as it was. "Own" is the file's
        // identity, not its spelling (#360).
        let own = self.is_own_file(&path);
        if let Some(then) = ask.clone().filter(|_| own && self.there(&path) != Ok(false)) {
            return self.ask_replace(path, then);
        }
        let target = match PathRequest::new(&path).and_then(|r| self.host.files.replace_target(&r)) {
            Ok(t) => t,
            Err(e) => return self.save_as_failed(own, &path, plain(e.kind()).into()),
        };
        let Some(to) = self.session.file_format() else { return };
        // Looked at now, and held until the write is published over that and nothing else.
        let claim = if own {
            let locks = self.host.app.is_some();
            let (known, holds, lock) = match self.hold_own() {
                Ok(held) => held,
                Err(why) => return self.save_as_failed(own, &path, why.into()),
            };
            let in_doubt = self.session.writes_in_doubt();
            let raise = Raise { to: &to, agreed };
            match claim_own(&target, &Own { may: self.own_may(), known, in_doubt: &in_doubt, holds, raise, download: self.downloads() }) {
                Ok(claim) => (claim, lock),
                Err(Unclaimed::NotAsKnown(there)) => return self.ask_changed(there, None),
                Err(Unclaimed::Older(there)) => return self.ask_older(&path, there, None),
                Err(Unclaimed::Newer(why)) => return self.ask_newer(&path, &why, None),
                Err(why) => return self.save_as_failed(own, &path, left(&why, locks).into()),
            }
        } else {
            match (self.claim_destination(&target, ask.is_some(), Raise { to: &to, agreed }), ask) {
                (Err(Unclaimed::Taken), Some(then)) => return self.ask_replace(path, then),
                (Err(Unclaimed::Older(there)), _) => return self.ask_older(&path, there, None),
                (Err(Unclaimed::Newer(why)), _) => return self.ask_newer(&path, &why, None),
                (Ok(c), _) => (c, None),
                (Err(why), _) => return self.warn(trf("Not saved to {path}: {why}.", &[("path", &path), ("why", &unclaimed(&why))])),
            }
        };
        // On the frame, superseding the write in flight (its publication is older).
        let watch = Arc::new(Watch::default());
        let generation = self.next_generation();
        let order = (generation, self.writes.publication.clone());
        let target = ReplaceTarget { dir: Box::new(Watched { inner: target.dir, watch: watch.clone(), order }), name: target.name };
        let view = self.session.committed_revision();
        let saved = self.session.save_over(&target, &stamp, claim.0.found());
        // Published (or not): the destination's lock goes.
        drop(claim);
        match saved {
            Ok(saved) => {
                let last = self.session.map().map(|m| (m.meta().id, saved.digest));
                self.file = Some(MapFile { shown: path.clone(), last });
                self.remember_map();
                self.wrote(view, generation);
                let notices: Vec<String> = saved.notices.iter().map(message).filter(|n| n != fantasymapcraft_engine::session::NOT_SAVED).collect();
                // The file holds the committed map: an edit still in doubt is not in it (ruling 6).
                let head = if self.session.in_doubt().is_some() {
                    trf("Saved the map as it was before the edit in doubt to {path}.", &[("path", &path)])
                } else {
                    self.older_stays.take().map_or_else(|| self.saved_to(&path), |old| old.said(&path))
                };
                self.say_saved(Some(head), notices);
            }
            Err(_) if !own && watch.taken() => {
                let name = super::changed::stem(&path).to_owned();
                self.ask_newer(&path, &Message::new("Another program put a file at “{name}” at the same moment.").with("name", name), None);
            }
            Err(e) => self.save_as_failed(own, &path, write_why(&watch, &e)),
        }
    }

    /// Whether `path` names the map's own file: by the file's identity through the user's
    /// authority, so a symbolic link or another letter case is the same file (#360); by its
    /// spelling only where the identity cannot be told (a file not there yet).
    pub(super) fn is_own_file(&self, path: &str) -> bool {
        let Some(own) = self.path() else { return false };
        let id = |p: &str| PathRequest::new(p).and_then(|r| self.host.files.identify(&r)).ok();
        match (id(own), id(path)) {
            (Some(a), Some(b)) => a == b,
            _ => own == path,
        }
    }

    /// The hold on Save as's destination, another file than the map's own (R5 V3 §2 "Save as…", steps 1–4; verify ruling 1;
    /// [`destination`]). With `new_only`, a file already there is [`Unclaimed::Taken`], unread.
    fn claim_destination(&self, target: &ReplaceTarget, new_only: bool, raise: Raise<'_>) -> Result<Claim, Unclaimed> {
        let app = self.host.app.as_ref();
        let lock = |id: &Name| app.map_or_else(|| Err(IoRefusal::new(RefusalKind::Denied, "no data folder")), |app| app.lock(id));
        let claim_with = |raise| {
            let may = if new_only { May::New } else { May::Any };
            claim(target, may, None, self.session.holds(), app.is_some().then_some(&lock), raise)
        };
        match claim_with(raise) {
            Err(Unclaimed::Older(there)) if self.downloads() => claim_with(Raise { agreed: Some(there), ..raise }),
            claimed => claimed,
        }
    }

    /// Whether a save is a download, which writes over nothing: in a browser.
    pub(super) fn downloads(&self) -> bool {
        !self.host.dialogs.written_is_kept()
    }

    /// What of the map's own file is written over: the map while it is as this editor last read or wrote it. In a browser a save
    /// is a download and writes over nothing.
    fn own_may(&self) -> May {
        if self.downloads() { May::Any } else { May::Unchanged }
    }

    /// The hash of the map's file as this editor last read or wrote it.
    pub(super) fn last_known(&self) -> Option<[u8; 32]> {
        self.file.as_ref().and_then(|f| f.last).map(|(_, digest)| digest)
    }

    /// The person agreed to `there`, the map's file as it is now: it is written over as if this editor had read it.
    pub(super) fn knows_file(&mut self, there: [u8; 32]) {
        let id = self.session.map().map(|m| m.meta().id);
        if let (Some(file), Some(id)) = (&mut self.file, id) {
            file.last = Some((id, there));
        }
    }

    /// Whether a write of the map's file is out or waits to go.
    pub(super) fn saving_file(&self) -> bool {
        self.writes.flight.is_some() || self.writes.queued.is_some()
    }

    /// What the claim of the map's own file goes by: what this editor last read or wrote there; the map, if this session holds its
    /// lock; and that lock when it is taken only now, since the session has no recovery folder. Refused when it cannot be
    /// taken, for whatever reason: another window may have it. An editor with no data folder has no lock to take and holds
    /// nothing, so it writes over the file only while that is what it last read or wrote there; but in a browser the files are
    /// the page's own copies, which nobody else writes.
    fn hold_own(&self) -> Result<OwnHold, String> {
        let known = self.file.as_ref().and_then(|f| f.last);
        let Some(id) = self.session.map().map(|m| m.meta().id) else { return Ok((known, None, None)) };
        if self.session.holds() == Some(id) {
            return Ok((known, Some(id), None));
        }
        let Some(app) = &self.host.app else {
            let alone = !self.host.dialogs.written_is_kept();
            return Ok((known, alone.then_some(id), None));
        };
        match Name::new(&id.to_string()).and_then(|name| app.lock(&name)) {
            Ok(lock) => Ok((known, Some(id), Some(lock))),
            Err(e) if e.kind() == RefusalKind::Locked => Err(unclaimed(&Unclaimed::Open)),
            Err(e) => Err(left(&Unclaimed::Lock(e), true)),
        }
    }

    /// Save as to `path` failed: onto the map's own file (`own`), the file's failure state; to
    /// another destination, said, and the map's own file, if it has one, keeps its state.
    fn save_as_failed(&mut self, own: bool, path: &str, why: FileError) {
        if own {
            self.file_write_failed(why.clone());
            return self.file_failed(&why);
        }
        self.warn(why.sentence(path));
    }

    /// A successful, durable write of the committed view `view` to the map's file, by the write of
    /// `generation`: `written` moves to it only when no newer write has moved it already, and the
    /// failure state goes only when the write is newer than the last failure.
    fn wrote(&mut self, view: ViewId, generation: u64) {
        if generation >= self.writes.written {
            self.written = Some(view);
            self.writes.written = generation;
        }
        if generation > self.writes.failed {
            self.file_error = None;
        }
    }

    /// The next write's generation (C4's serialized publication).
    fn next_generation(&mut self) -> u64 {
        self.writes.generation += 1;
        self.writes.generation
    }

    /// The destination of a write of the map's file, watched and publishing as `generation`; or
    /// why there is none, in plain words.
    fn target(&self, path: &str, generation: u64) -> Result<(ReplaceTarget, Arc<Watch>), String> {
        let watch = Arc::new(Watch::default());
        let t = PathRequest::new(path).and_then(|r| self.host.files.replace_target(&r)).map_err(|e| plain(e.kind()))?;
        let order = (generation, self.writes.publication.clone());
        Ok((ReplaceTarget { dir: Box::new(Watched { inner: t.dir, watch: watch.clone(), order }), name: t.name }, watch))
    }

    /// Starts a write of the committed map to the map's file on a worker (C4): a snapshot taken
    /// now, written off the frame; its result is taken on a later frame ([`Editor::poll_writes`]).
    /// While a write is in flight none starts: the next is queued, to start once it ends.
    /// `announce`: its success is said ("Saved to …"). Says nothing itself; a write that cannot
    /// start is the file's failure state, and its reason is returned.
    fn write_file(&mut self, announce: bool) -> Result<(), String> {
        if self.writes.flight.is_some() {
            self.writes.queued = Some(self.writes.queued.unwrap_or(false) || announce);
            return Ok(());
        }
        let started = self.start_write(announce);
        if let Err(why) = &started {
            self.file_write_failed(why.clone().into());
        }
        started
    }

    fn start_write(&mut self, announce: bool) -> Result<(), String> {
        let Some(path) = self.path().map(str::to_owned) else { return Err(tr("the map has no file").to_owned()) };
        let stamp = self.stamp()?;
        let generation = self.next_generation();
        let (target, watch) = self.target(&path, generation)?;
        let snapshot = self.session.save_snapshot().map_err(|e| message(&e.message()).trim_end_matches('.').to_owned())?;
        let (view, id) = (self.session.committed_revision(), snapshot.map_id());
        let title = self.session.map().map(|m| m.meta().title.clone()).unwrap_or_default();
        let ((known, holds, lock), may) = (self.hold_own()?, self.own_may());
        let (in_doubt, agreed, download) = (self.session.writes_in_doubt(), self.take_agreement(&path), self.downloads());
        let write = move |_: &_| {
            let raise = Raise { to: &snapshot.file_format(), agreed };
            let claim = claim_own(&target, &Own { may, known, in_doubt: &in_doubt, holds, raise, download }).map_err(Unsaved::Left)?;
            snapshot.write_over(&target, &stamp, claim.found()).map_err(Unsaved::Failed)
        };
        let worker = Worker::start("map file", write).map_err(|e| e.trim_end_matches('.').to_owned())?;
        self.writes.flight = Some(Writing { worker, _lock: lock, watch, view, id, path, title, generation, epoch: self.writes.epoch, announce });
        Ok(())
    }

    /// Takes the result of the write in flight once it has ended ([`Editor::finished`]).
    pub(crate) fn poll_writes(&mut self) {
        if let Some(result) = self.writes.flight.as_ref().and_then(|w| w.worker.poll())
            && let Some(w) = self.writes.flight.take()
        {
            self.finished(w, result);
        }
    }

    /// Waits at most `within` for the write of the map's file in flight, if any, and takes its
    /// result: whether none is in flight now.
    fn wait_for_flight(&mut self, within: Duration) -> bool {
        let Some(result) = self.writes.flight.as_ref().map(|w| w.worker.wait(within)) else { return true };
        match (result, self.writes.flight.take()) {
            (Some(result), Some(w)) => {
                self.finished(w, result);
                true
            }
            (_, w) => {
                self.writes.flight = w;
                false
            }
        }
    }

    /// A write on a worker ended (C4): dropped when its map or file has been replaced since, or
    /// when a newer write was published first; otherwise, written durably, the session's `Saved`
    /// mark is recorded and `written` moves to its own revision (never back past a newer write's);
    /// failed, the file's one failure state, said, unless a newer write has succeeded since.
    fn finished(&mut self, w: Writing, result: Result<Result<Written, Unsaved>, String>) {
        if w.watch.superseded.load(Ordering::SeqCst)
            && let Ok(Err(Unsaved::Failed(e @ ToolError::FileInDoubt { .. }))) = &result
        {
            // The newer write is in the file; what it does not tell is that another program's file lies beside it.
            self.warn(write_why(&w.watch, e).sentence(&w.path));
        }
        if matches!(&result, Ok(Ok(_))) && !w.watch.superseded.load(Ordering::SeqCst) {
            self.remember_written_map(&w.path, &w.title);
        }
        let current =
            w.epoch == self.writes.epoch && self.file.as_ref().is_some_and(|f| f.shown == w.path) && self.session.map().is_some_and(|m| m.meta().id == w.id);
        if !current || w.watch.superseded.load(Ordering::SeqCst) {
            return;
        }
        let why = match result {
            Ok(Ok(written)) => {
                // Only now, the file durable, is the save marked.
                let Ok(saved) = self.session.mark_saved(written) else { return };
                if let Some(file) = &mut self.file {
                    file.last = Some((w.id, saved.digest));
                }
                self.wrote(w.view, w.generation);
                let notices: Vec<String> = saved.notices.iter().map(message).filter(|n| n != fantasymapcraft_engine::session::NOT_SAVED).collect();
                let head = (w.announce && self.file_error.is_none()).then(|| self.saved_to(self.path().unwrap_or_default()));
                self.say_saved(head, notices);
                return;
            }
            // Nothing was written, and nothing failed: it is asked.
            Ok(Err(Unsaved::Left(Unclaimed::NotAsKnown(there)))) => {
                // The question answers a save asked for meanwhile as well.
                self.writes.queued = None;
                return self.ask_changed(there, None);
            }
            Ok(Err(Unsaved::Left(Unclaimed::Older(there)))) => {
                self.writes.queued = None;
                return self.ask_older(&w.path, there, None);
            }
            Ok(Err(Unsaved::Left(Unclaimed::Newer(why)))) => {
                self.writes.queued = None;
                return self.ask_newer(&w.path, &why, None);
            }
            Ok(Err(Unsaved::Left(why))) => left(&why, self.host.app.is_some()).into(),
            Ok(Err(Unsaved::Failed(e))) => write_why(&w.watch, &e),
            Err(_) => tr("the file could not be written").to_owned().into(),
        };
        if w.generation < self.writes.written {
            // A newer write is in the file, durable: this one's failure changes nothing.
            return;
        }
        self.file_write_failed_at(why.clone(), w.generation);
        self.file_failed(&why);
    }

    /// Waits at most `within` for the write of the map's file in flight, if any, and takes its
    /// result: whether none is in flight now (tests; the editor waits [`Editor::write_wait`]).
    pub fn wait_for_file(&mut self, within: Duration) -> bool {
        self.wait_for_flight(within)
    }

    /// How long a write on the frame (Save as, close) or a quit waits for the write in flight
    /// before it is refused: [`WRITE_WAIT_MS`] unless the host set it.
    pub fn write_wait(&self) -> Duration {
        self.writes.wait.unwrap_or(Duration::from_millis(WRITE_WAIT_MS))
    }

    /// How many times a write on the frame (Save as, close) or a quit has begun to wait for the
    /// write in flight, counted as it begins: what another thread (a test) sees to know the frame
    /// is waiting.
    pub fn write_waits(&self) -> Arc<std::sync::atomic::AtomicU64> {
        self.writes.waits.clone()
    }

    /// Sets [`Editor::write_wait`] (a host on a slow disk; tests).
    pub fn set_write_wait(&mut self, within: Duration) {
        self.writes.wait = Some(within);
    }

    /// Before a write on the frame or a close: waits for the write in flight, at most
    /// [`Editor::write_wait`], so the frame never waits on its publication. `None` when none is in
    /// flight now; otherwise why the frame's operation is refused, in plain words.
    fn settle_flight(&mut self) -> Option<String> {
        if self.writes.flight.is_some() {
            self.writes.waits.fetch_add(1, Ordering::SeqCst);
        }
        if self.wait_for_flight(self.write_wait()) {
            return None;
        }
        let shown = self.path().unwrap_or(tr("the map's file")).to_owned();
        Some(trf("an earlier write of {path} has not finished", &[("path", &shown)]))
    }

    /// The one failure state of the map's file, whatever wrote it (Ctrl S, Retry, Save as onto
    /// own file): kept for the title bar, with Retry and Save elsewhere…, until a durable write
    /// succeeds.
    fn file_write_failed(&mut self, why: FileError) {
        let generation = self.writes.generation;
        self.file_write_failed_at(why, generation);
    }

    fn file_write_failed_at(&mut self, why: FileError, generation: u64) {
        self.file_error = Some(why);
        self.writes.failed = self.writes.failed.max(generation);
    }

    /// The whole sentence for a failure of the map's file: what the title's tooltip, the status
    /// line and the announcement say.
    fn failure_sentence(&self, why: &FileError) -> String {
        let head = match self.path() {
            Some(path) => why.sentence(path),
            None => trf("Not saved to a file: {why}.", &[("why", &why.why)]),
        };
        if self.recovery_keeps() { format!("{head} {}", tr("Your edits are kept for recovery.")) } else { head }
    }

    /// A write of the map's file failed: said now, and in the title bar until a write succeeds.
    fn file_failed(&mut self, why: &FileError) {
        let text = self.failure_sentence(why);
        self.warn(text);
    }

    /// Retry while the journal fails (row 1; R5 V3 §2 "Errors and Retry", ruling 6):
    /// `Session::resolve` reads the journal back, and each settlement it returns goes through the
    /// editor's normal handling ([`Editor::outcomes`]): an edit in doubt found whole commits after
    /// all, so the committed view moves; one not found fails, and is said. Editing resumes only
    /// once the journal saves again and no decision waits to be recorded; otherwise the title
    /// keeps row 1, with the reason said.
    pub(crate) fn resolve_journal(&mut self) {
        match self.session.resolve() {
            Ok(settled) => {
                self.said = None;
                self.outcomes(settled);
                let paused = matches!(self.session.save_state(), SaveState::NotSaved(_)) || !self.session.undurable_decisions().is_empty();
                let (before, bad) = self.said.take().unwrap_or_default();
                let tail = if paused {
                    let why = match self.session.save_state() {
                        SaveState::NotSaved(m) => message(&m),
                        _ => tr("the disk refused to record that a stroke was cancelled or failed.").to_owned(),
                    };
                    trf("Editing is still paused: {why}", &[("why", &why)])
                } else {
                    tr("Saving works again: editing goes on.").to_owned()
                };
                let text = [before, tail].into_iter().filter(|t| !t.is_empty()).collect::<Vec<_>>().join(" ");
                if bad || paused { self.warn(text) } else { self.say(text) }
            }
            Err(e) => self.warn(trf("Editing is still paused: {why}", &[("why", &message(&e.message()))])),
        }
    }

    /// Retry (row 3): writes the map's file again now, or asks for a file when it has none.
    pub(crate) fn retry_file(&mut self) {
        if self.setting() {
            return self.refuse_while_setting();
        }
        if self.file.is_none() {
            self.save(true);
            return;
        }
        // On a worker; "Saved to …" is said once it is written.
        if let Err(why) = self.write_file(true) {
            self.file_failed(&why.into());
        }
    }

    /// Polls any explicit file write in flight, starts a queued Ctrl S / Retry write once it ends,
    /// and keeps the window's title in sync. Never writes the `.fmap` automatically after commits
    /// (D170).
    pub(crate) fn poll_file_writes(&mut self, ctx: &egui::Context) {
        self.window_title(ctx);
        self.poll_writes();
        self.watch_file(ctx);
        self.follow_zone(ctx);
        if self.writes.flight.is_some() {
            // A worker does not wake the frame: it is looked at again shortly.
            ctx.request_repaint_after(Duration::from_millis(50));
            return;
        }
        if self.file.is_none() || self.session.map().is_none() {
            return;
        }
        if let Some(announce) = self.writes.queued.take() {
            // Ctrl S or Retry asked while a write was in flight: it runs now, whatever that write
            // came to.
            if let Err(why) = self.write_file(announce) {
                self.file_failed(&why.into());
            }
        }
    }

    /// The window's title: "*title* (*file*) — FantasyMapCraft" (§2), asked for when it changes.
    fn window_title(&mut self, ctx: &egui::Context) {
        let title = match self.shown_title() {
            Some(title) => match self.file_beside_title() {
                Some(file) => format!("{title} ({file}) — FantasyMapCraft"),
                None => format!("{title} — FantasyMapCraft"),
            },
            None => "FantasyMapCraft".to_owned(),
        };
        if title != self.window_title {
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(title.clone()));
            self.window_title = title;
        }
    }

    /// What the title bar says about saving (D170, first match wins): journal failure, storage
    /// unavailable, file-write failure, setup, explicit save in flight, "Saved", then "Edited, not
    /// saved" with a tooltip saying edits are kept for recovery. `None` with no map.
    pub(crate) fn title_state(&self) -> Option<TitleState> {
        self.session.map()?;
        let state = |text: String, bad: bool, tip: Option<String>, actions: Vec<TitleAction>| Some(TitleState { text, bad, tip, actions });
        let save_state = self.session.save_state();
        let current = self.file.is_some()
            && self.written == Some(self.session.committed_revision())
            && self.pending.is_empty()
            && save_state != SaveState::Saving
            && self.session.recovered_strokes().is_empty();
        // 1. The journal fenced, in doubt, or a decision not recorded: editing is paused.
        if self.session.is_durable() {
            let why = match &save_state {
                SaveState::NotSaved(m) => Some(message(m)),
                _ if !self.session.undurable_decisions().is_empty() => {
                    Some(tr("Not saved: the disk refused to record that a stroke was cancelled or failed.").to_owned())
                }
                _ => None,
            };
            if let Some(why) = why {
                let why = if why.starts_with(tr("Not saved")) { why } else { trf("Not saved: {why}", &[("why", &why)]) };
                // Retry decides the edit in doubt (`Session::resolve`); Save elsewhere… writes the
                // committed map (R5 V3d, ruling 6).
                let tip =
                    tr("Retry checks the disk again and decides any edit in doubt; Save elsewhere… saves the map as it was before that edit to another file.");
                return state(
                    format!("{why} {}", tr("Editing is paused.")),
                    true,
                    Some(tip.to_owned()),
                    vec![TitleAction::Resolve, TitleAction::SaveElsewhere],
                );
            }
        }
        // The disk takes long over a write (#328): nothing stops, but the last edits are not kept yet.
        if self.disk.slow {
            let tip = tr("Go on drawing: they are saved as soon as the disk answers. If the editor stops before that, they are lost.").to_owned();
            return state(super::disk::slow_text(), true, Some(tip), Vec::new());
        }
        // 2. Storage unavailable: no data folder (or no recovery folder), and the file is not
        // current, so the edits since are in memory only.
        if !self.recovery_keeps() && !current {
            // A release build cannot save at all (D164): no reason that blames a folder, no action.
            if crate::app::CANNOT_SAVE {
                return state(tr("Not saved: this build cannot save maps.").to_owned(), true, Some(crate::app::cannot_save()), Vec::new());
            }
            let text = match self.host.app {
                _ if super::IN_A_PAGE => tr("Not saved yet"),
                None => tr("Not saved: this editor has no data folder."),
                Some(_) => tr("Not saved: this map has no recovery folder."),
            };
            let tip = tr("Edits are kept in memory only until the map is saved to a file.").to_owned();
            return state(text.to_owned(), true, Some(tip), vec![TitleAction::SaveAs]);
        }
        let shown = self.path().map(str::to_owned);
        // 3. The file's last write failed, until a write succeeds: the short state in the title, the
        // whole sentence in its tooltip (and said when it happened).
        if let Some(why) = &self.file_error {
            let text = if why.doubt { tr("Saving went wrong: look at the file").to_owned() } else { trf("Not saved: {why}", &[("why", &why.why)]) };
            return state(text, true, Some(self.failure_sentence(why)), vec![TitleAction::Retry, TitleAction::SaveElsewhere]);
        }
        // 4. A Start's setup (R5 V8a, ruling 7): after the failure rows, until its last step settles.
        if self.setting() {
            return state(tr("Making your map…").to_owned(), false, Some(tr("Editing starts once the map is made.").to_owned()), Vec::new());
        }
        // 5. An explicit save in flight on its worker.
        if self.writes.flight.is_some() {
            let tip = shown.as_deref().map(|p| trf("Saving to {path}…", &[("path", p)]));
            return state(tr("Saving…").to_owned(), false, tip, Vec::new());
        }
        // 6. The file holds the committed map and nothing is pending.
        if current && !self.host.dialogs.written_is_kept() {
            let tip = tr("The map was given to your browser, which does not tell whether the file was kept.").to_owned();
            return state(tr("Downloaded").to_owned(), false, Some(tip), Vec::new());
        }
        if current {
            return state(tr("Saved").to_owned(), false, shown, Vec::new());
        }
        // 7. Untouched blank new map ("Not saved"), or new/recovered/edited since the last save
        // ("Edited, not saved"): edits are kept in the recovery folder.
        if self.is_untouched_blank() {
            let tip = tr("This map has not been saved to a file yet. Save asks where to write the map's file.").to_owned();
            return state(tr("Not saved").to_owned(), false, Some(tip), Vec::new());
        }
        let tip = if !self.session.recovered_strokes().is_empty() {
            tr("Strokes caught before a crash still wait to be restored or discarded; the recovery folder keeps them.").to_owned()
        } else {
            match shown {
                Some(path) => trf("Your edits are kept for recovery. Save writes {path}.", &[("path", &path)]),
                None => tr("Your edits are kept for recovery. Save asks where to write the map's file.").to_owned(),
            }
        };
        state(tr("Edited, not saved").to_owned(), false, Some(tip), Vec::new())
    }

    /// Closes the open map without writing its `.fmap` file and clears its recovery folder (D170):
    /// for a clean close of an already-saved or untouched blank map. Refuses while edits are
    /// pending, open, failed, in doubt, or while recovered strokes await Restore/Discard
    /// (`Session::close_discard`). Waits for any write in flight first (bounded).
    pub(crate) fn close_map_clean(&mut self) -> bool {
        self.close_map_inner(false)
    }

    /// Explicit "Don't save" close (D170): abandons any pending edits, open strokes, in-doubt
    /// edits, unrecorded decisions and waiting recovered strokes (`Session::close_discard_anyway`),
    /// clearing the recovery folder without writing any file.
    pub(crate) fn close_map_discard(&mut self) -> bool {
        self.close_map_inner(true)
    }

    fn close_map_inner(&mut self, discard_all: bool) -> bool {
        if self.session.map().is_none() {
            return true;
        }
        // A save said to wait for the engine goes with the map it was asked on.
        self.engine.after_wait = None;
        if let Some(job) = &self.job {
            job.cancel();
        }
        self.hear_agents();
        self.agents.cancel_job();
        self.lift_pen();
        // A name being typed is added before the close settles, never dropped (D166 J7b). What does not fit was asked about.
        self.settle_leaving(true);
        if let Some(why) = self.settle_flight() {
            let text = trf("The map was not closed: {why}. Your edits are kept for recovery; close again in a moment.", &[("why", &why)]);
            self.warn(text);
            return false;
        }
        // Every edit is written first; discarding drops them, so it waits only for the write out.
        let drained = if discard_all {
            match self.drain_write_out() {
                Ok(settled) => super::disk::Drained { settled, behind: None },
                Err(behind) => super::disk::Drained { settled: Vec::new(), behind: Some(behind) },
            }
        } else {
            self.drain()
        };
        self.disk.quit_refused = drained.behind.is_some();
        if let Some(behind) = drained.behind {
            self.outcomes(drained.settled);
            self.warn(behind.not_closed());
            return false;
        }
        if !discard_all {
            let failure = drained.failure();
            self.outcomes(drained.settled);
            if let Some(why) = failure {
                self.warn(trf("The map was not closed: {why}", &[("why", &why)]));
                return false;
            }
        }
        // Only for the file as the close found it: a map edited and saved since is another matter.
        let keep = self.keep_beside.take().filter(|f| !discard_all && self.path() == Some(&f.path) && self.last_known() == Some(f.digest));
        let result = match &keep {
            _ if discard_all => self.session.close_discard_anyway(),
            Some(file) => match self.stamp() {
                Ok(stamp) => self.session.close_keeping(file, &stamp),
                Err(why) => {
                    self.warn(trf("The map was not closed: {why}", &[("why", &why)]));
                    return false;
                }
            },
            None => self.session.close_discard(),
        };
        match result {
            Ok(closed) => {
                self.export.last = None;
                self.export.result = None;
                self.export.failed = None;
                self.export.request = None;
                self.export.crop_seeded = false;
                self.finish = Default::default();
                self.title = Default::default();
                self.travel_grid = Default::default();
                self.reference = Default::default();
                let text: Vec<String> = closed.notices.iter().map(message).filter(|n| n != fantasymapcraft_engine::session::NOT_SAVED).collect();
                self.pending.clear();
                self.steps.deactivate();
                self.steps.clear_fill_slots();
                self.placing = None;
                // Let go before the close settled, a typed name added (above).
                self.labeling = None;
                self.reset_canvas();
                self.file = None;
                self.written = None;
                self.created = None;
                self.file_error = None;
                self.writes.retire();
                self.drop_replace_question();
                self.sheet = None;
                if closed.recovery != Recovery::Cleared && !text.is_empty() {
                    self.warn(text.join(" "));
                } else if !text.is_empty() {
                    self.say(text.join(" "));
                }
                if let Some(file) = &keep {
                    self.say_kept_beside(file);
                }
                true
            }
            Err(e) => {
                let msg = e.message();
                let why = message(&msg);
                if msg.key().starts_with("The map was not closed:") {
                    self.warn(why);
                } else {
                    self.warn(trf("The map was not closed: {why}", &[("why", &why)]));
                }
                false
            }
        }
    }

    /// Finishes every edit admitted, as the close barrier does (`Session::settle`), before the map is saved and closed: whether
    /// all are, what failed, is in doubt or waits said if not.
    pub(super) fn finish_edits(&mut self) -> bool {
        self.lift_pen();
        self.leave_steps();
        let drained = self.drain();
        let (failure, behind) = (drained.failure(), drained.behind);
        self.outcomes(drained.settled);
        self.disk.quit_refused = behind.is_some();
        if let (None, Some(behind)) = (&failure, behind) {
            self.warn(behind.not_closed());
            return false;
        }
        if failure.is_some() || self.painting.is_open() || self.session.pending().next().is_some() || !self.session.undurable_decisions().is_empty() {
            match failure {
                Some(why) => self.warn(trf("The map was not saved or closed: {why}", &[("why", &why)])),
                None => self.warn(tr("The map was not saved or closed: pending edits could not be finished.")),
            }
            return false;
        }
        true
    }

    /// Saves the open map synchronously before closing it (the "Save" choice of the close prompt), refused if an edit cannot be
    /// finished ([`Editor::finish_edits`]). `to` is the file the user agreed to replace for a map with no file yet, or with `new`
    /// one that may not be there yet, and `then` what follows the close.
    fn save_before_close(&mut self, then: &After, to: Option<String>, new: bool) -> SaveOutcome {
        if !self.finish_edits() {
            return SaveOutcome::Failed;
        }
        let (path, ask) = match to.or_else(|| self.path().map(str::to_owned)) {
            Some(p) => (p, new.then(|| Replacing::Closing(then.clone()))),
            None => match self.ask_map_file() {
                Ok(Some(named)) => (named.path, named.completed.then(|| Replacing::Closing(then.clone()))),
                Ok(None) => return SaveOutcome::Cancelled,
                Err(why) => {
                    self.warn(trf("Nothing was saved: {why}", &[("why", &why)]));
                    return SaveOutcome::Failed;
                }
            },
        };
        self.save_file(path, ask);
        if let Some(
            Prompt::Changed { then: after, .. }
            | Prompt::Older(super::older::OlderFile { then: after, .. })
            | Prompt::Newer(super::older::NewerFile { then: after, .. }),
        ) = &mut self.prompt
        {
            *after = Some(then.clone());
        }
        if self.prompt.is_some() {
            return SaveOutcome::Asked;
        }
        if self.file.is_some()
            && self.file_error.is_none()
            && self.written == Some(self.session.committed_revision())
            && self.session.pending().next().is_none()
        {
            SaveOutcome::Saved
        } else {
            SaveOutcome::Failed
        }
    }

    /// The window asks to close: closes the map (asking first when it has unsaved edits). Whether
    /// the window may close now.
    pub fn request_quit(&mut self) -> bool {
        // Before anything else, so that no file of the program is replaced from here to its end.
        if !self.may_end() {
            return false;
        }
        if !self.closed {
            self.quit_now();
        }
        if !self.closed {
            // It asks first, or waits: meanwhile the program goes on.
            self.goes_on();
        }
        self.closed
    }

    fn quit_now(&mut self) {
        self.close_was_asked();
        // What is only shown is no question: it goes with the window.
        self.prompt.take_if(|p| matches!(p, Prompt::Help(_) | Prompt::Update | Prompt::NotCopied(_)));
        // A quit during a Start's setup waits for it to end (a few frames), then goes on.
        if self.setting() {
            self.quit_waits = true;
            self.say(tr("Making your map… The editor quits once it is made."));
            return;
        }
        if self.prompt.is_none() {
            // Refused once because the disk, or a result, did not come; still so, it asks (#328).
            if self.disk.quit_refused && (self.session.write_out() || self.engine.busy()) {
                self.prompt = Some(Prompt::QuitAnyway);
                return;
            }
            // A write of the map's file still running is waited for, bounded; past the bound the
            // map is kept for recovery instead of written.
            if let Some(why) = self.settle_flight() {
                self.quit_keeping_recovery(&why);
                return;
            }
            self.replace_map(After::Quit);
        }
    }

    /// A quit whose write in flight has not ended (`why`): the map is closed without writing its
    /// file (the frame never waits on that write's publication), so every edit stays in its
    /// recovery folder and is offered at the next start. Without a recovery folder the quit is
    /// refused instead, since the file would be all there is.
    pub(crate) fn quit_keeping_recovery(&mut self, why: &str) {
        if !self.recovery_keeps() {
            return self.warn(trf("The editor did not quit: {why}, and this map has no recovery folder. Try again in a moment.", &[("why", why)]));
        }
        self.lift_pen();
        let lost = self.settle_leaving(true);
        if self.label_draft().is_some() {
            return;
        }
        let drained = self.drain();
        self.outcomes(drained.settled);
        self.disk.quit_refused = drained.behind.is_some();
        if let Some(behind) = drained.behind {
            return self.warn(behind.not_closed());
        }
        let stamp = match self.stamp() {
            Ok(s) => s,
            Err(e) => return self.warn(e),
        };
        match self.session.close(None, &stamp) {
            Ok(_) => {
                let quit = trf(
                    "Quit without writing the map's file: {why}. Every edit is kept in the recovery folder and offered when the editor starts.",
                    &[("why", why)],
                );
                self.warn(lost.map_or_else(|| quit.clone(), |lost| format!("{quit} {}", not_kept(&lost))));
                self.closed = true;
            }
            Err(e) => self.warn(trf("The editor did not quit: {why}", &[("why", &message(&e.message()))])),
        }
    }

    /// Answers [`Prompt::QuitAnyway`]: leaves without touching the recovery folder, which the write
    /// out may still reach, so what it holds is offered at the next start; or stays.
    pub fn answer_quit_anyway(&mut self, quit: bool) {
        if self.prompt.take_if(|p| *p == Prompt::QuitAnyway).is_some() && quit {
            self.closed = true;
        }
    }

    /// Answers the close prompt (D170): Save saves and proceeds; Don't save discards the recovery
    /// folder without writing any file and proceeds; Cancel stays on the open map.
    pub fn answer_close(&mut self, choice: CloseChoice) {
        let Some(Prompt::CloseUnsaved { then }) = self.prompt.take() else { return };
        let start = matches!(then, After::Start(_));
        match choice {
            CloseChoice::Cancel => self.stay(start),
            // What does not fit cannot be saved: the question does not offer it.
            // All of it is saved, in a file that does not hold it any more: it goes to another.
            CloseChoice::Save if self.out_of_file().is_some() => self.save_elsewhere_and_go(then),
            CloseChoice::Save if self.finish_shown.unfit.is_some() => self.prompt = Some(Prompt::CloseUnsaved { then }),
            CloseChoice::Save => {
                if crate::app::CANNOT_SAVE {
                    self.prompt = Some(Prompt::CloseUnsaved { then });
                    return;
                }
                // The pen lifted and the engine's batches an edit waits for said first, on a
                // frame of its own; the prompt stays until then (fix round 2).
                self.lift_pen();
                self.leave_steps();
                if !self.engine_wait_said(super::engine::AfterWait::CloseSave) {
                    self.prompt = Some(Prompt::CloseUnsaved { then });
                    return;
                }
                self.save_and_go(then, None);
            }
            CloseChoice::DontSave => {
                self.engine.after_wait = None;
                if then.lets_go_itself() || self.close_map_discard() {
                    self.proceed(then, true);
                } else if start {
                    self.starting = None;
                }
            }
        }
    }

    /// The open map stays, and a `start` asked for goes with the question (ruling 1).
    fn stay(&mut self, start: bool) {
        self.engine.after_wait = None;
        if start {
            self.starting = None;
            self.say(tr("No new map was made."));
        }
    }

    /// Answers [`Prompt::Kept`]: the file is there and the map is let go, or the map stays.
    pub fn answer_kept(&mut self, kept: bool) {
        let Some(Prompt::Kept { then }) = self.prompt.take_if(|p| matches!(p, Prompt::Kept { .. })) else { return };
        if kept { self.let_go(then) } else { self.stay(matches!(then, After::Start(_))) }
    }

    /// Closes the open map, which is saved, and does `then`.
    fn let_go(&mut self, then: After) {
        if then.lets_go_itself() || self.close_map_clean() {
            self.proceed(then, false);
        } else if matches!(then, After::Start(_)) {
            self.starting = None;
        }
    }

    /// What is said of a save to `path` that went well.
    fn saved_to(&self, path: &str) -> String {
        if self.host.dialogs.written_is_kept() {
            trf("Saved to {path}.", &[("path", path)])
        } else {
            trf("Given to your browser as a download: {path}.", &[("path", path)])
        }
    }

    /// Saves the open map (to `to`, a file the user agreed to replace, or its own file, or one
    /// asked for), closes it and does `then`.
    pub(super) fn save_and_go(&mut self, then: After, to: Option<String>) {
        self.save_to_and_go(then, to, false);
    }

    /// [`Editor::save_and_go`] to the new file `to`: one that came there meanwhile is asked about.
    pub(super) fn save_new_and_go(&mut self, then: After, to: String) {
        self.save_to_and_go(then, Some(to), true);
    }

    fn save_to_and_go(&mut self, then: After, to: Option<String>, new: bool) {
        let start = matches!(then, After::Start(_));
        match self.save_before_close(&then, to, new) {
            SaveOutcome::Saved if self.host.dialogs.written_is_kept() => self.let_go(then),
            SaveOutcome::Saved => self.prompt = Some(Prompt::Kept { then }),
            SaveOutcome::Asked => {}
            SaveOutcome::Cancelled => {
                self.prompt = Some(Prompt::CloseUnsaved { then });
            }
            SaveOutcome::Failed => {
                if start {
                    self.starting = None;
                }
            }
        }
    }

    /// What the title bar says about saving (D170), and whether it is a failure.
    pub fn save_text(&self) -> (String, bool) {
        self.title_state().map(|s| (s.text, s.bad)).unwrap_or_default()
    }

    /// The actions the title bar offers beside it, by their labels (tests and hosts).
    pub fn save_actions(&self) -> Vec<&'static str> {
        self.title_state().map(|s| s.actions.iter().map(|a| a.label()).collect()).unwrap_or_default()
    }
}

/// Says that what was typed and does not fit, `what`, went with the map it was typed on.
pub(super) fn not_kept(what: &str) -> String {
    trf("Not kept, as it does not fit: {what}.", &[("what", what)])
}

impl Writes {
    /// The open map is replaced or closed: a write taken from now on is of the next map, and one
    /// still in flight (never, after a close, which waits for it) has its result dropped.
    fn retire(&mut self) {
        self.queued = None;
        self.epoch += 1;
    }
}

impl TitleAction {
    /// The button's label, as it is shown.
    pub(crate) fn label(self) -> &'static str {
        match self {
            TitleAction::Retry | TitleAction::Resolve => tr("Retry"),
            TitleAction::SaveElsewhere => tr("Save elsewhere…"),
            TitleAction::SaveAs => tr("Save as…"),
        }
    }
}

/// The most bytes of a file the editor opens: for a host that has to hold it whole.
pub fn largest_opened() -> u64 {
    BundleLimits::default().max_archive_bytes()
}

/// Reads the file at `path` through `files`, at most the bundle reader's file cap.
pub(crate) fn read_file(files: &dyn Files, path: &str) -> Result<Vec<u8>, String> {
    read_file_limited(files, path, BundleLimits::default().max_archive_bytes())
}

/// The length of the file at `path` through `files`, for admitting a read of it (#435): the
/// length through the file capability, or the bundle reader's file cap when the authority
/// cannot tell it, so an unknown length admits (and reads at most) exactly as before. A file past that cap that only a
/// later version can read is refused for that, which its start tells: the inner refusal.
pub(crate) fn file_len(files: &dyn Files, path: &str) -> Result<Result<u64, String>, String> {
    let detail = |e: IoRefusal| e.detail().to_owned();
    let mut source = files.open_read(&PathRequest::new(path).map_err(detail)?).map_err(detail)?;
    let cap = BundleLimits::default().max_archive_bytes();
    let len = source.file_len().unwrap_or(cap);
    if len > cap {
        let mut head = vec![0u8; usize::try_from(bundle::HEAD_BYTES).unwrap_or(0)];
        let mut read = 0;
        while let Some(rest) = head.get_mut(read..).filter(|r| !r.is_empty()) {
            match source.read(rest).map_err(detail)? {
                0 => break,
                n => read += n,
            }
        }
        if let Some(newer) = bundle::needs_newer(head.get(..read).unwrap_or_default()) {
            return Ok(Err(not_opened(path, &head, &newer.message())));
        }
    }
    Ok(Ok(len))
}

/// Reads the file at `path` through `files`, at most `limit` bytes and at most the bundle
/// reader's file cap (the hard cap stays whatever the limit): a file that grew past `limit`
/// since it was admitted is refused, saying that it changed, never read past it.
pub(crate) fn read_file_limited(files: &dyn Files, path: &str, limit: u64) -> Result<Vec<u8>, String> {
    let detail = |e: IoRefusal| e.detail().to_owned();
    let source = files.open_read(&PathRequest::new(path).map_err(detail)?).map_err(detail)?;
    read_source(source, path, limit.min(BundleLimits::default().max_archive_bytes()))
}

/// Reads `source` (the file at `path`), at most `cap` bytes.
fn read_source(mut source: Box<dyn Source>, path: &str, cap: u64) -> Result<Vec<u8>, String> {
    let detail = |e: IoRefusal| e.detail().to_owned();
    let mut bytes = Vec::new();
    let mut chunk = vec![0u8; 64 << 10];
    loop {
        let n = source.read(&mut chunk).map_err(detail)?;
        if n == 0 {
            return Ok(bytes);
        }
        let read = chunk.get(..n).ok_or_else(|| "a read reported more bytes than its buffer holds".to_owned())?;
        if u64::try_from(bytes.len().saturating_add(n)).unwrap_or(u64::MAX) > cap {
            return Err(if let Some(newer) = bundle::needs_newer(&bytes) {
                message(&newer.message())
            } else if cap < BundleLimits::default().max_archive_bytes() {
                trf("{path} changed while it was being read. Select it again.", &[("path", path)])
            } else {
                trf("{path} is larger than a map file can be.", &[("path", path)])
            });
        }
        bytes.extend_from_slice(read);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::{Dialogs, ExportFormat, Host, StartRecipe};
    use crate::canvas::brush::{Brush, Pen};
    use fantasymapcraft_base::io::{AuthorityKind, DirCap, FileId, ReplaceTarget};
    use fantasymapcraft_doc::MapKind;
    use fantasymapcraft_platform::{SystemClock, SystemWallClock};
    use fantasymapcraft_testkit::memfs::{Fault, MemFs};

    struct MemoryFiles(MemFs);
    impl Files for MemoryFiles {
        fn describe(&self) -> AuthorityKind {
            AuthorityKind::User
        }
        fn open_read(&self, req: &PathRequest) -> Result<Box<dyn Source>, IoRefusal> {
            self.0.dir("maps").open_read(&Name::new(req.as_str())?)
        }
        fn replace_target(&self, req: &PathRequest) -> Result<ReplaceTarget, IoRefusal> {
            Ok(ReplaceTarget { dir: Box::new(self.0.dir("maps")), name: Name::new(req.as_str())? })
        }
        fn identify(&self, req: &PathRequest) -> Result<FileId, IoRefusal> {
            self.open_read(req)?;
            Ok(FileId::new(0, 1))
        }
    }

    struct Dialog;
    impl Dialogs for Dialog {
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

    #[test]
    fn a_frame_gives_surfaces_back_before_fallback_and_then_commits_on_the_lane() {
        let mut editor = Editor::new(Host {
            files: Arc::new(MemoryFiles(MemFs::new())),
            app: None,
            clock: Arc::new(SystemWallClock),
            monotonic: Arc::new(SystemClock::new()),
            nonce: Arc::new(fantasymapcraft_platform::maps::session_nonce),
            version: "test",
            dialogs: Box::new(Dialog),
            memory: Default::default(),
            gpu: None,
            fonts: fantasymapcraft_derive::Fonts::none(),
        })
        .unwrap();
        let mut session = editor.empty_session().unwrap();
        editor
            .registry
            .invoke(
                &mut session,
                "map.new",
                StartRecipe::empty(MapKind::World, None).map_params(),
                &fantasymapcraft_engine::Authority::without_files(fantasymapcraft_engine::Caller::Ui),
                &fantasymapcraft_derive::CancelToken::new(),
                &fantasymapcraft_derive::NoProgress,
            )
            .unwrap();
        editor.adopt(session, None);
        editor.choose_brush(Brush::Land);
        editor.paint(&[Pen::Down([0.0, 0.0]), Pen::Move([80.0, 0.0]), Pen::Up(Some([80.0, 0.0]))]);
        let tx = editor.pending.last().expect("sealed stroke").tx;
        for p in &mut editor.pending {
            p.shown = 1;
        }
        editor.session.set_surface_bytes(editor.session.memory_limits().budget);
        let inline = editor.session.work_trace().inline;
        editor.settle();
        assert_eq!(editor.session.work_trace().inline, inline, "no inline run before canvas paint");
        assert!(editor.session.is_evaluating(tx));
        let ctx = egui::Context::default();
        let frame = |editor: &mut Editor| {
            ctx.run_ui(egui::RawInput::default(), |ui| editor.ui(ui)).textures_delta.clear();
        };
        frame(&mut editor);
        assert_eq!(editor.session.memory().surfaces, 0, "CPU canvas returned the old surfaces");
        assert_eq!(editor.session.work_trace().inline, inline);
        frame(&mut editor);
        assert!(editor.wait_for_engine(std::time::Duration::from_secs(10)));
        frame(&mut editor);
        assert_eq!(editor.session.state(tx), Some(fantasymapcraft_engine::TxState::Committed));
        assert_eq!(editor.session.work_trace().inline, inline, "the returned room fits on the lane");
    }

    /// Automation whose calls the test sends.
    struct Calls(Option<std::sync::mpsc::Receiver<fantasymapcraft_engine::AgentCall>>);
    impl crate::app::Automation for Calls {
        fn start(&mut self, _: Arc<dyn Fn() + Send + Sync>) -> Result<std::sync::mpsc::Receiver<fantasymapcraft_engine::AgentCall>, String> {
            self.0.take().ok_or_else(|| "started twice".to_owned())
        }
        fn stop(&mut self) {}
        fn clients(&self) -> Vec<fantasymapcraft_engine::AgentClient> {
            Vec::new()
        }
    }

    /// What a program asked for was for the map open then, or for none: with another open, or none any more, it is refused and says why, whether it
    /// waited for fills or the editor had not heard it yet.
    #[test]
    fn what_a_program_asked_of_one_map_is_never_done_on_another() {
        use fantasymapcraft_engine::{AgentCall, Authority, Caller};
        for (first, heard, another) in [(true, true, true), (true, false, true), (true, true, false), (true, false, false), (false, false, true)] {
            let mut editor = Editor::new(Host {
                files: Arc::new(MemoryFiles(MemFs::new())),
                app: None,
                clock: Arc::new(SystemWallClock),
                monotonic: Arc::new(SystemClock::new()),
                nonce: Arc::new(fantasymapcraft_platform::maps::session_nonce),
                version: "test",
                dialogs: Box::new(Dialog),
                memory: Default::default(),
                gpu: None,
                fonts: fantasymapcraft_derive::Fonts::none(),
            })
            .unwrap();
            let open = |editor: &mut Editor| {
                let mut session = editor.empty_session().unwrap();
                let person = Authority::without_files(Caller::Ui);
                let how = (&fantasymapcraft_derive::CancelToken::new(), &fantasymapcraft_derive::NoProgress);
                let world = StartRecipe::empty(MapKind::World, None).map_params();
                editor.registry.invoke(&mut session, "map.new", world, &person, how.0, how.1).unwrap();
                editor.adopt(session, None);
            };
            if first {
                open(&mut editor);
            }
            let (send, calls) = std::sync::mpsc::channel();
            editor.set_automation(Box::new(Calls(Some(calls))));
            editor.start_automation(&egui::Context::default());
            editor.arranging = Some(crate::app::fills::Arranging::going());
            let (done, answer) = std::sync::mpsc::channel();
            let title = serde_json::json!({ "title": "Skerries" });
            send.send(AgentCall::new("map.set_title", title, Authority::without_files(Caller::Mcp), move |r| done.send(r).unwrap())).unwrap();
            if heard {
                editor.poll_agents();
                assert!(answer.try_recv().is_err(), "it waits");
            }
            if another {
                open(&mut editor);
            } else {
                assert!(editor.close_map_discard());
            }
            editor.poll_agents();
            let said = answer.try_recv().expect("it is answered").unwrap_err().message().english();
            assert!(said.contains(if first { "closed the map" } else { "opened a map" }), "{first} {heard} {another}: {said}");
            assert!(editor.pending.is_empty());
        }
    }

    #[test]
    fn a_draft_behind_an_open_stroke_refuses_save_and_keeps_the_file_and_name() {
        let files = Arc::new(MemoryFiles(MemFs::new()));
        let path_text = "names.fmap".to_owned();
        let mut editor = Editor::new(Host {
            files: files.clone(),
            app: None,
            clock: Arc::new(SystemWallClock),
            monotonic: Arc::new(SystemClock::new()),
            nonce: Arc::new(fantasymapcraft_platform::maps::session_nonce),
            version: "test",
            dialogs: Box::new(Dialog),
            memory: Default::default(),
            gpu: None,
            fonts: fantasymapcraft_derive::Fonts::none(),
        })
        .unwrap();
        let recipe = StartRecipe::empty(MapKind::World, None);
        editor.session = fantasymapcraft_engine::Session::new()
            .with_packs(fantasymapcraft_tools::packs::host_packs().unwrap())
            .with_look(fantasymapcraft_tools::packs::host_look(MapKind::World).unwrap());
        editor
            .registry
            .invoke(
                &mut editor.session,
                "map.new",
                recipe.map_params(),
                &fantasymapcraft_engine::Authority::without_files(fantasymapcraft_engine::Caller::Ui),
                &fantasymapcraft_derive::CancelToken::new(),
                &fantasymapcraft_derive::NoProgress,
            )
            .unwrap();
        editor.save_file(path_text.clone(), None);
        let before = read_file(files.as_ref(), &path_text).unwrap();
        editor.choose_brush(Brush::Land);
        editor.paint(&[Pen::Down([0.0, 0.0])]);
        assert!(editor.painting.is_open());
        // Exercise the state under review directly: a draft admitted behind an open transaction.
        editor.labeling = Some(Default::default());
        editor.open_label_draft([0.0, 0.0]);
        editor.labeling.as_mut().unwrap().draft.as_mut().unwrap().text = "Brightwater".into();
        editor.save(false);
        assert!(editor.session.pending().next().is_some());
        assert!(editor.said().is_some_and(|s| s.contains("not saved") && s.contains("pending")), "{:?}", editor.said());
        editor.wait_for_file(Duration::from_secs(5));
        assert_eq!(read_file(files.as_ref(), &path_text).unwrap(), before);
        assert!(
            editor.session.view().0.unwrap().objects().iter().any(|o| matches!(o.payload(), fantasymapcraft_doc::Payload::Label(l) if l.text == "Brightwater")),
            "the admitted name stays on the map"
        );
    }

    /// #365: `discard_candidate` promises the next start only what the next start offers. Sweeping
    /// a crash and a failing sync over an attached candidate's clearing, the promise holds
    /// exactly while its recovery folder still has `HEAD`, an incomplete clearing is said as
    /// "could not be fully cleared" with no promise, and after a reboot whatever was promised is
    /// recoverable and the durably incomplete folders are not. Before the fix both failures
    /// promised the next start, including the ones whose `HEAD` was already gone.
    #[test]
    fn a_discarded_candidate_is_said_to_be_offered_only_while_its_head_is_there() {
        let fs = MemFs::new();
        let files = Arc::new(MemoryFiles(fs.clone()));
        let mut editor = Editor::new(Host {
            files: files.clone(),
            app: None,
            clock: Arc::new(SystemWallClock),
            monotonic: Arc::new(SystemClock::new()),
            nonce: Arc::new(fantasymapcraft_platform::maps::session_nonce),
            version: "test",
            dialogs: Box::new(Dialog),
            memory: Default::default(),
            gpu: None,
            fonts: fantasymapcraft_derive::Fonts::none(),
        })
        .unwrap();
        let bytes = {
            let recipe = StartRecipe::empty(MapKind::World, None);
            editor.session = Session::new()
                .with_packs(fantasymapcraft_tools::packs::host_packs().unwrap())
                .with_look(fantasymapcraft_tools::packs::host_look(MapKind::World).unwrap());
            editor
                .registry
                .invoke(
                    &mut editor.session,
                    "map.new",
                    recipe.map_params(),
                    &fantasymapcraft_engine::Authority::without_files(fantasymapcraft_engine::Caller::Ui),
                    &fantasymapcraft_derive::CancelToken::new(),
                    &fantasymapcraft_derive::NoProgress,
                )
                .unwrap();
            let stamp = fantasymapcraft_format::Stamp::new("test", 0, 0).unwrap();
            let target = files.replace_target(&PathRequest::new("cand.fmap").unwrap()).unwrap();
            editor.session.save_snapshot().unwrap().write(&target, &stamp).unwrap();
            read_file(files.as_ref(), "cand.fmap").unwrap()
        };
        let options = || fantasymapcraft_engine::DurableOptions::new(fantasymapcraft_format::Stamp::new("test", 0, 0).unwrap(), Arc::new(SystemWallClock));
        let mut saw_promised_offered = false;
        let mut saw_incomplete_not_offered = false;
        let mut n = 0u64;
        for fault in [Fault::Crash, Fault::SyncFails] {
            for step in 0..16u64 {
                n += 1;
                let dir = fs.dir(&format!("rec-{n}"));
                let mut candidate = Session::from_bundle(&bytes, None, &BundleLimits::default()).unwrap();
                candidate.attach(OwnedDir::new(Box::new(dir.clone())), options()).unwrap();
                let fired = fs.fired().len();
                fs.inject(fs.ops() + step, fault.clone());
                let back = editor.discard_candidate(candidate);
                let promised = matches!(&back, Err(why) if why.contains("kept in its recovery folder and offered"));
                // Only a fault that fired during the discard may be classified live: one armed
                // past its last operation would fire on the listing itself (rebooting disarms it).
                if fs.fired().len() > fired && !fs.is_crashed() {
                    let head = dir.list().unwrap().iter().any(|e| e.name.as_str() == "HEAD");
                    assert_eq!(promised, head, "step {step} fault {fault:?}: recovery promised exactly while HEAD is there: {back:?}");
                }
                fs.reboot();
                let offered = Session::recover(OwnedDir::new(Box::new(dir.clone())), None, options()).is_ok();
                if promised {
                    assert!(offered, "step {step} fault {fault:?}: what was promised offered is offered: {back:?}");
                    saw_promised_offered = true;
                }
                if let Err(why) = &back
                    && why.contains("could not be fully cleared")
                    && !offered
                {
                    saw_incomplete_not_offered = true;
                }
            }
        }
        assert!(saw_promised_offered, "a failure before HEAD is gone promises and offers the map");
        assert!(saw_incomplete_not_offered, "a failure after HEAD is gone promises no recovery and offers none");
    }
}
