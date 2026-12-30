//! The editor, headless (egui_kittest): driven by pointer and keyboard through its accessibility
//! tree, over an in-memory file system (`testkit::memfs`) for the user's files and the recovery
//! folders, so a power loss can be simulated and recovered from.
//!
//! The helpers here are `pub(crate)` for the test modules beside this file (`saving`).
//!
//! The editor has no GPU here unless a test gives it one: the `gpu_…` tests give it a headless
//! device (Mesa's llvmpipe on Linux; `FMC_GPU_ADAPTER=any` for the hardware one) and read its
//! canvas back. Without an adapter they fail, unless `FMC_GPU_TESTS_MAY_SKIP=1`, which skips each
//! and says so on standard error (never in the merge gate).

use std::cell::RefCell;
use std::collections::BTreeSet;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, RwLock};
use std::thread::Thread;
use std::time::Duration;

use egui::{Event, Key, Modifiers, PointerButton, Pos2, Vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use fantasymapcraft_base::WallClock;
use fantasymapcraft_base::io::{
    Access, Authority as Files, AuthorityKind, DirCap, Entry, FileId, FileStamp, IoRefusal, LockGuard, Name, OwnedDir, PathRequest, RefusalKind, ReplaceTarget,
    Sink, Source, TempName,
};
use fantasymapcraft_gpu::{AdapterChoice, Gpu, GpuError};
use fantasymapcraft_testkit::memfs::{MemDir, MemFs};
use fantasymapcraft_ui_egui::canvas::gpu::{CpuWhy, GpuHost, Present, Route};
use fantasymapcraft_ui_egui::{Choice, Dialogs, Editor, ExportFormat, Host, MapsFolder, RecoveryFolders};

mod agents;
mod arrangements;
mod battle;
mod battle_rooms;
mod brush_size;
mod by_hand;
mod city;
mod city_brush;
mod export;
mod keyboard_canvas;
mod manual_words;
mod many;
mod map_scale;
mod roll;
mod saving;
mod sea;
mod start;

/// The test process's one device, shared by every `gpu_…` test (as `gpu`'s tests do, #53).
fn shared() -> &'static Result<Gpu, GpuError> {
    static GPU: std::sync::OnceLock<Result<Gpu, GpuError>> = std::sync::OnceLock::new();
    GPU.get_or_init(|| {
        let choice = if std::env::var("FMC_GPU_ADAPTER").as_deref() == Ok("any") { AdapterChoice::Any } else { AdapterChoice::Software };
        Gpu::headless(choice)
    })
}

/// The device for a `gpu_…` test, or `None` (reported) when there is no adapter and skipping is
/// allowed with `FMC_GPU_TESTS_MAY_SKIP=1` exactly.
fn gpu(test: &str) -> Option<Gpu> {
    // On Windows too, unlike `gpu`'s own tests: none of these has been seen to end the program there, and one at a time they take more than twice as long.
    turns::shared();
    match shared() {
        Ok(gpu) => Some(gpu.clone()),
        Err(e @ GpuError::NoAdapter { .. }) if std::env::var("FMC_GPU_TESTS_MAY_SKIP").as_deref() == Ok("1") => {
            eprintln!("SKIPPED {test}: no GPU adapter ({e})");
            None
        }
        Err(e @ GpuError::NoAdapter { .. }) => panic!(
            "{test}: no GPU adapter ({e}). Install Mesa's software Vulkan driver (lavapipe), or set FMC_GPU_TESTS_MAY_SKIP=1 to skip the gpu_ tests, reported (never in the merge gate)"
        ),
        Err(e) => panic!("{test}: the GPU adapter could not be opened: {e}"),
    }
}

/// The user's files: one in-memory folder, a request is a file name in it, or `maps/<name>` for a
/// file in the maps folder (as the editor shows those, so a dialog can answer with one; the fourth
/// field is that folder's disk), or `link/<name>`, a second path to that same file (as a symbolic
/// link is: one file, two spellings, one identity). While
/// `refuse` (the second field) is set, nothing can be written there; while `hold` (the third) is
/// set, a write waits (an export's worker stays at its destination, holding its reservation).
struct UserFolder(MemFs, Arc<AtomicBool>, Arc<AtomicBool>, Disk, Arc<AtomicU64>, Arc<AtomicBool>, Arc<Gate>, Arc<AtomicU64>, Arc<OnRead>);

type Then = Box<dyn FnOnce() + Send + Sync>;

/// What happens to a read of one of the user's files, by its name, on whatever thread.
#[derive(Default)]
pub(crate) struct OnRead {
    /// This one's reads do not end while it is named here, as on a drive that does not answer.
    pub hangs: RwLock<Option<String>>,
    /// What is done once this one was read to its end for the first time.
    pub ended: RwLock<Option<(String, Then)>>,
}

impl UserFolder {
    fn dir(&self) -> MemDir {
        self.0.dir("user")
    }

    /// The name in the maps folder a request names, by either of its spellings.
    fn local(req: &PathRequest) -> &str {
        req.as_str().strip_prefix("/virtual/").or_else(|| req.as_str().strip_prefix("C:/virtual/")).unwrap_or(req.as_str())
    }
    fn in_maps(req: &PathRequest) -> Option<&str> {
        ["maps/", "maps\\", "link/", "link\\"].iter().find_map(|p| Self::local(req).strip_prefix(p))
    }
}

impl Files for UserFolder {
    fn describe(&self) -> AuthorityKind {
        AuthorityKind::User
    }

    fn open_read(&self, req: &PathRequest) -> Result<Box<dyn Source>, IoRefusal> {
        self.6.pass(false)?;
        self.4.fetch_add(1, Ordering::SeqCst);
        if self.5.load(Ordering::SeqCst) {
            return Err(IoRefusal::new(RefusalKind::Denied, "read permission denied"));
        }
        let source = match Self::in_maps(req) {
            Some(name) => self.0.dir("maps").open_read(&Name::new(name)?)?,
            None => self.dir().open_read(&Name::new(Self::local(req))?)?,
        };
        let hangs = || self.8.hangs.read().unwrap().as_deref().is_some_and(|name| req.as_str().ends_with(name));
        // Bounded, so that a test that fails ends.
        for _ in 0..12_000 {
            if !hangs() {
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        Ok(Box::new(Hooked(source, req.as_str().to_owned(), self.8.clone())))
    }

    /// The file's folder and name, whatever the spelling: `maps/x` and `link/x` are one file.
    fn identify(&self, req: &PathRequest) -> Result<FileId, IoRefusal> {
        let (volume, name) = match Self::in_maps(req) {
            Some(name) => (1, name),
            None => (0, Self::local(req)),
        };
        self.open_read(req)?;
        let mut h = std::hash::DefaultHasher::new();
        std::hash::Hash::hash(name, &mut h);
        Ok(FileId::new(volume, u128::from(std::hash::Hasher::finish(&h))))
    }

    /// The time is a count of its own ([`Machine::touched`]): a file written again may have another time and the same content.
    fn stat(&self, req: &PathRequest) -> Result<FileStamp, IoRefusal> {
        let len = self.open_read(req)?.file_len()?;
        Ok(FileStamp { len, written: i128::from(self.7.load(Ordering::SeqCst)) })
    }

    fn replace_target(&self, req: &PathRequest) -> Result<ReplaceTarget, IoRefusal> {
        if self.1.load(Ordering::SeqCst) {
            return Err(IoRefusal::new(RefusalKind::Io, "the disk refused the write"));
        }
        for _ in 0..2000 {
            if !self.2.load(Ordering::SeqCst) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        if let Some(name) = Self::in_maps(req) {
            return Ok(ReplaceTarget { dir: Box::new(self.3.clone()), name: Name::new(name)? });
        }
        Ok(ReplaceTarget { dir: Box::new(self.dir()), name: Name::new(Self::local(req))? })
    }
}

pub(crate) fn read(fs: &MemFs, name: &str) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    fs.dir("user").open_read(&Name::new(name).ok()?).ok()?.read_to_end(&mut out).ok()?;
    Some(out)
}

/// The recovery folders, one in-memory folder per map, and the maps folder (`maps`, a [`Disk`]).
struct Folders {
    fs: MemFs,
    made: RefCell<BTreeSet<String>>,
    disk: Disk,
    /// No recovery folder can be opened, as where the data folder is read-only.
    shut: Arc<AtomicBool>,
    unread: Rc<RefCell<BTreeSet<String>>>,
}

impl Folders {
    /// Refuses the folder `name` while it is one that cannot be read.
    fn readable(&self, name: &str) -> Result<(), IoRefusal> {
        let shut = self.unread.borrow().contains(name);
        if shut { Err(IoRefusal::new(RefusalKind::Denied, format!("list recovery-{name}: permission denied"))) } else { Ok(()) }
    }
}

/// The maps folder's disk: the in-memory folder `maps`, which can be made full (a write or a
/// create refused with `StorageFull`) or made to fail its folder syncs (a replace whose durability
/// is unknown), counts the files it replaced (one a write of a map's file), and can hold a write
/// at its start ([`Gate`]).
#[derive(Clone)]
pub(crate) struct Disk {
    pub dir: MemDir,
    pub full: Arc<AtomicBool>,
    pub unsure: Arc<AtomicBool>,
    /// It has only the rename that replaces, as FAT on some systems.
    pub bare: Arc<AtomicBool>,
    pub replaced: Arc<AtomicU64>,
    pub gate: Arc<Gate>,
}

/// Holds one write of the maps folder at its start, or inside its replace (the rename), until the
/// test releases it (R5 V3c2): armed, the next write to get there waits. The two sides wake each other (`Thread::unpark`); so that a
/// frame that waited for that write could not hang the test, the hold also ends after about
/// [`Gate::DEADLINE`] parks, and says so ([`Gate::overran`]).
#[derive(Default)]
pub(crate) struct Gate {
    armed: AtomicBool,
    /// Armed inside the replace, not at the start.
    at_replace: AtomicBool,
    held: AtomicBool,
    released: AtomicBool,
    /// The write held is refused when released (the disk full).
    refuse: AtomicBool,
    overran: AtomicBool,
    /// The thread of the write held, and the test's thread waiting for it to be held.
    writer: RwLock<Option<Thread>>,
    waiter: RwLock<Option<Thread>>,
}

thread_local! {
    /// What runs when the next write of the maps folder begins on this thread ([`Gate::on_next_write`]).
    static HOOK: RefCell<Option<Box<dyn FnOnce()>>> = RefCell::new(None);
    /// What runs when the next read of a user's file ends on this thread ([`after_next_read`]).
    static READ_HOOK: RefCell<Option<Box<dyn FnOnce()>>> = RefCell::new(None);
}

/// Runs `f` on this thread once the next read of a file through the user's authority on it has
/// reached the file's end (Open's first read: before its attach, R5 V3d): another window acts
/// between a read and what follows it, deterministically. A read that stops early (an identity
/// check) never runs it.
pub(crate) fn after_next_read(f: impl FnOnce() + 'static) {
    READ_HOOK.with(|h| *h.borrow_mut() = Some(Box::new(f)));
}

/// A user's file read through [`UserFolder`]: at its end, runs [`after_next_read`]'s hook.
struct Hooked(Box<dyn Source>, String, Arc<OnRead>);

impl Source for Hooked {
    fn file_len(&self) -> Result<u64, IoRefusal> {
        self.0.file_len()
    }

    fn read(&mut self, buf: &mut [u8]) -> Result<usize, IoRefusal> {
        let n = self.0.read(buf)?;
        if n == 0
            && let Some(f) = READ_HOOK.with(|h| h.borrow_mut().take())
        {
            f();
        }
        if n == 0
            && let Some((_, f)) = self.2.ended.write().unwrap().take_if(|(name, _)| self.1.ends_with(name.as_str()))
        {
            f();
        }
        Ok(n)
    }
}

impl Gate {
    /// Runs `f` on this thread when the next write of the maps folder on it begins (a write on
    /// the frame: Save as, the close barrier), before it writes anything: another window acts
    /// between a check and the write that follows it, deterministically (R5 V3d). A write on a
    /// worker's thread never runs it.
    pub(crate) fn on_next_write(&self, f: impl FnOnce() + 'static) {
        HOOK.with(|h| *h.borrow_mut() = Some(Box::new(f)));
    }

    /// The most parks of [`Gate::PARK`] a held write waits for its release: about [`DRAWN_WITHIN`], as long as the test's side
    /// waits for the hold, as what a test does meanwhile takes long on a busy machine.
    const DEADLINE: u32 = 12_000;
    const PARK: Duration = Duration::from_millis(10);

    /// The next write to begin waits at its start until [`Gate::release`].
    pub(crate) fn arm(&self) {
        self.arm_at(false);
    }

    /// The next write to replace its file waits inside the replace (a rename that hangs) until
    /// [`Gate::release`].
    pub(crate) fn arm_replace(&self) {
        self.arm_at(true);
    }

    fn arm_at(&self, replace: bool) {
        self.released.store(false, Ordering::SeqCst);
        self.refuse.store(false, Ordering::SeqCst);
        self.at_replace.store(replace, Ordering::SeqCst);
        self.armed.store(true, Ordering::SeqCst);
    }

    /// Lets the write held go on.
    pub(crate) fn release(&self) {
        self.released.store(true, Ordering::SeqCst);
        if let Some(t) = self.writer.read().unwrap().as_ref() {
            t.unpark();
        }
    }

    /// Lets the write held go on, refused as if the disk were full: that write alone.
    pub(crate) fn release_refused(&self) {
        self.refuse.store(true, Ordering::SeqCst);
        self.release();
    }

    /// Waits until a write is held, at most [`DRAWN_WITHIN`] (the write may come at the end of a
    /// long job, such as a large PDF on a busy machine; #577): whether one is.
    pub(crate) fn wait_held(&self) -> bool {
        *self.waiter.write().unwrap() = Some(std::thread::current());
        let clock = fantasymapcraft_platform::SystemClock::new();
        let start = fantasymapcraft_base::Clock::now(&clock);
        while fantasymapcraft_base::Clock::now(&clock).saturating_sub(start) < DRAWN_WITHIN {
            if self.held.load(Ordering::SeqCst) {
                return true;
            }
            std::thread::park_timeout(Self::PARK);
        }
        self.held.load(Ordering::SeqCst)
    }

    /// Whether a write was held until the deadline, not released by the test.
    pub(crate) fn overran(&self) -> bool {
        self.overran.load(Ordering::SeqCst)
    }

    fn pass(&self, replace: bool) -> Result<(), IoRefusal> {
        if self.at_replace.load(Ordering::SeqCst) != replace || !self.armed.swap(false, Ordering::SeqCst) {
            return Ok(());
        }
        *self.writer.write().unwrap() = Some(std::thread::current());
        self.held.store(true, Ordering::SeqCst);
        if let Some(t) = self.waiter.read().unwrap().as_ref() {
            t.unpark();
        }
        let mut parks = 0;
        while !self.released.load(Ordering::SeqCst) && parks < Self::DEADLINE {
            std::thread::park_timeout(Self::PARK);
            parks += 1;
        }
        self.overran.fetch_or(!self.released.load(Ordering::SeqCst), Ordering::SeqCst);
        self.held.store(false, Ordering::SeqCst);
        if self.refuse.load(Ordering::SeqCst) {
            return Err(IoRefusal::new(RefusalKind::StorageFull, "create: the disk is full"));
        }
        Ok(())
    }
}

impl Disk {
    fn full(&self, what: &str) -> Result<(), IoRefusal> {
        if self.full.load(Ordering::SeqCst) {
            return Err(IoRefusal::new(RefusalKind::StorageFull, format!("{what}: the disk is full")));
        }
        Ok(())
    }

    /// The `.fmap` files in the maps folder, by name.
    pub(crate) fn maps(&self) -> Vec<String> {
        let mut names: Vec<String> = self.dir.list().unwrap().into_iter().map(|e| e.name.as_str().to_owned()).filter(|n| n.ends_with(".fmap")).collect();
        names.sort();
        names
    }

    /// The bytes of `name` in the maps folder.
    pub(crate) fn read(&self, name: &str) -> Option<Vec<u8>> {
        let mut out = Vec::new();
        self.dir.open_read(&Name::new(name).ok()?).ok()?.read_to_end(&mut out).ok()?;
        Some(out)
    }
}

impl DirCap for Disk {
    fn list(&self) -> Result<Vec<Entry>, IoRefusal> {
        self.dir.list()
    }

    fn open_read(&self, name: &Name) -> Result<Box<dyn Source>, IoRefusal> {
        self.dir.open_read(name)
    }

    fn create_new(&self, name: &Name) -> Result<Box<dyn Sink>, IoRefusal> {
        self.full("create")?;
        self.dir.create_new(name)
    }

    fn create_temporary(&self, temp: &TempName) -> Result<Box<dyn Sink>, IoRefusal> {
        if let Some(f) = HOOK.with(|h| h.borrow_mut().take()) {
            f();
        }
        self.gate.pass(false)?;
        self.full("create")?;
        self.dir.create_temporary(temp)
    }

    fn admit(&self, temp: &TempName, name: &Name) -> Access {
        self.dir.admit(temp, name)
    }

    fn open_append(&self, name: &Name) -> Result<Box<dyn Sink>, IoRefusal> {
        self.full("write")?;
        self.dir.open_append(name)
    }

    fn replace(&self, temp: &Name, name: &Name) -> Result<(), IoRefusal> {
        self.gate.pass(true)?;
        self.dir.replace(temp, name)?;
        self.replaced.fetch_add(1, Ordering::SeqCst);
        Ok(())
    }

    fn publish_new(&self, temp: &Name, name: &Name) -> Result<bool, IoRefusal> {
        if self.bare.load(Ordering::SeqCst) {
            return Ok(false);
        }
        self.gate.pass(true)?;
        let done = self.dir.publish_new(temp, name)?;
        self.replaced.fetch_add(1, Ordering::SeqCst);
        Ok(done)
    }

    fn exchange(&self, temp: &Name, name: &Name) -> Result<bool, IoRefusal> {
        self.gate.pass(true)?;
        let done = self.dir.exchange(temp, name)?;
        self.replaced.fetch_add(1, Ordering::SeqCst);
        Ok(done)
    }

    fn remove(&self, name: &Name) -> Result<(), IoRefusal> {
        self.dir.remove(name)
    }

    fn sync(&self) -> Result<(), IoRefusal> {
        if self.unsure.load(Ordering::SeqCst) {
            return Err(IoRefusal::new(RefusalKind::Io, "the folder sync failed"));
        }
        self.dir.sync()
    }

    fn try_lock(&self, name: &Name) -> Result<Box<dyn LockGuard>, IoRefusal> {
        self.dir.try_lock(name)
    }
}

impl RecoveryFolders for Folders {
    fn folder(&self, name: &Name) -> Result<OwnedDir, IoRefusal> {
        if self.shut.load(Ordering::SeqCst) {
            return Err(IoRefusal::new(RefusalKind::Denied, "a read-only data folder"));
        }
        self.readable(name.as_str())?;
        self.made.borrow_mut().insert(name.as_str().to_owned());
        Ok(OwnedDir::new(Box::new(self.fs.dir(&format!("recovery-{}", name.as_str())))))
    }

    fn recoverable(&self) -> Result<Vec<Name>, IoRefusal> {
        self.recovery_scan().map(|scan| scan.maps)
    }

    fn recovery_scan(&self) -> Result<fantasymapcraft_platform::RecoveryScan, IoRefusal> {
        self.readable("*")?;
        let mut scan = fantasymapcraft_platform::RecoveryScan::default();
        for name in self.made.borrow().iter() {
            if let Err(why) = self.readable(name) {
                scan.unavailable.push((Name::new(name)?, why));
            } else if self.fs.dir(&format!("recovery-{name}")).list()?.iter().any(|e| e.name.as_str() == "HEAD") {
                scan.maps.push(Name::new(name)?);
            }
        }
        Ok(scan)
    }

    fn maps(&self) -> Result<MapsFolder, IoRefusal> {
        Ok(MapsFolder { dir: OwnedDir::new(Box::new(self.disk.clone())), shown: "maps".into() })
    }
}

/// Releases a held worker during unwinding as well as on success.
struct ReleaseWorker(Arc<AtomicBool>);
impl Drop for ReleaseWorker {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

struct Clock(i64, Arc<AtomicBool>);

impl WallClock for Clock {
    fn unix_ms(&self) -> i64 {
        self.0
    }

    /// An hour ahead, once it is found.
    fn find_zone(&self) -> Option<fantasymapcraft_base::Zone> {
        // At least a minute, then the test has gone without letting this thread go.
        let mut looks = 0..12_000;
        while self.1.load(Ordering::SeqCst) {
            assert!(looks.next().is_some(), "the test never let the search for the time zone end");
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        Some(Arc::new(|_| Some(3_600)))
    }
}

/// A monotonic clock stepped by hand: each reading is one 60 Hz frame after the last, so the
/// samples a gesture is stamped with do not depend on how fast the test runs, plus the time the
/// machine let pass ([`Machine::idle`], the second field, in microseconds).
#[derive(Default)]
struct Frames(AtomicU64, Arc<AtomicU64>);

impl fantasymapcraft_base::Clock for Frames {
    fn now(&self) -> std::time::Duration {
        let n = self.0.fetch_add(1, Ordering::SeqCst);
        std::time::Duration::from_micros(16_667 * n + self.1.load(Ordering::SeqCst))
    }
}

#[derive(Default)]
struct AnswersState {
    queued: Vec<String>,
    asked: usize,
    last_save: Option<(String, Option<String>)>,
    last_export: Option<String>,
    untold: bool,
}

/// Dialogs that answer with the next queued path; each map dialog asked is counted, and the last
/// Save dialog's `(suggested, start)` is kept so tests can check it.
#[derive(Clone, Default)]
pub(crate) struct Answers(Rc<RefCell<AnswersState>>);

impl Answers {
    pub(crate) fn push(&self, path: &str) {
        self.0.borrow_mut().queued.push(path.to_owned());
    }

    fn next(&self) -> Option<String> {
        let mut s = self.0.borrow_mut();
        (!s.queued.is_empty()).then(|| s.queued.remove(0))
    }

    /// From now on the host cannot tell whether a written file was kept, as a browser cannot.
    pub(crate) fn cannot_tell(&self) {
        self.0.borrow_mut().untold = true;
    }

    /// How many map dialogs (Open, Save as) were asked.
    pub(crate) fn asked(&self) -> usize {
        self.0.borrow().asked
    }

    /// The `(suggested, start)` of the last Save dialog asked.
    pub(crate) fn last_save(&self) -> Option<(String, Option<String>)> {
        self.0.borrow().last_save.clone()
    }

    /// The name the last Export dialog suggested.
    pub(crate) fn last_export(&self) -> Option<String> {
        self.0.borrow().last_export.clone()
    }
}

fn choice(path: Option<String>) -> Choice {
    path.map_or(Choice::Cancelled, Choice::Chosen)
}

impl Dialogs for Answers {
    fn open_map(&mut self, _: Option<&str>) -> Choice {
        self.0.borrow_mut().asked += 1;
        choice(self.next())
    }

    fn save_map(&mut self, suggested: &str, start: Option<&str>) -> Choice {
        let mut s = self.0.borrow_mut();
        s.asked += 1;
        s.last_save = Some((suggested.to_owned(), start.map(str::to_owned)));
        let next = (!s.queued.is_empty()).then(|| s.queued.remove(0));
        choice(next)
    }

    fn export_to(&mut self, _: ExportFormat, suggested: &str) -> Choice {
        self.0.borrow_mut().last_export = Some(suggested.to_owned());
        choice(self.next())
    }

    fn open_picture(&mut self) -> Choice {
        choice(self.next())
    }

    fn open_package(&mut self) -> Choice {
        choice(self.next())
    }

    fn open_package_folder(&mut self) -> Choice {
        choice(self.next())
    }

    fn written_is_kept(&self) -> bool {
        !self.0.borrow().untold
    }
}

/// One machine: its disk survives the editor (and a power loss).
pub(crate) struct Machine {
    pub fs: MemFs,
    pub made: Rc<RefCell<BTreeSet<String>>>,
    pub answers: Answers,
    pub refuse_writes: Arc<AtomicBool>,
    pub reads: Arc<AtomicU64>,
    pub refuse_reads: Arc<AtomicBool>,
    pub read_gate: Arc<Gate>,
    /// When the user's files were last written, as their authority tells it.
    pub touched: Arc<AtomicU64>,
    pub on_read: Arc<OnRead>,
    pub canonical_calls: Arc<AtomicU64>,
    pub hold_writes: Arc<AtomicBool>,
    /// No recovery folder of this machine can be opened.
    pub shut: Arc<AtomicBool>,
    /// The recovery folders that cannot be read, by name, as after a restored backup; `*`: nor can they be listed.
    pub unread: Rc<RefCell<BTreeSet<String>>>,
    /// The maps folder (D161) every editor of this machine gets.
    pub disk: Disk,
    /// The recovery folders are those a browser keeps for a page.
    pub page: Option<fantasymapcraft_platform::kept::PageFolders>,
    /// The time on the wall: eight in the morning of 15 January 2027 UTC.
    pub now_ms: i64,
    /// While set, a search for the time zone does not end.
    pub no_zone: Arc<AtomicBool>,
    /// Time let pass on the editors' monotonic clocks, in microseconds ([`Machine::idle`]).
    pub later: Arc<AtomicU64>,
    recent: bool,
    /// The app's data folder on the disk, for what is kept between this machine's editors (its settings).
    data: Option<Arc<fantasymapcraft_platform::authority::AppPrivate>>,
    memory: fantasymapcraft_engine::MemoryLimits,
    /// The window's GPU (none: the canvas draws on the CPU), and where it shows the canvas (none:
    /// the canvas is drawn and read back, not shown).
    gpu: Option<Gpu>,
    present: Option<Present>,
    pixels_per_point: f32,
    /// The window's size, in points.
    size: Vec2,
    /// The label faces every editor of this machine gives its sessions ([`stand_in_fonts`]).
    pub fonts: &'static fantasymapcraft_derive::Fonts,
    seed: MachineSeed,
}

/// What the ids and seeds of this machine's maps are made of, so that a test that fails on one map in many says which it was:
/// told when the test fails, and taken from `FMC_TEST_SEED` instead, which makes the same maps again.
struct MachineSeed(u64, Arc<AtomicU64>);

impl MachineSeed {
    fn new() -> MachineSeed {
        let given = std::env::var("FMC_TEST_SEED").ok().map(|s| s.trim().parse().expect("FMC_TEST_SEED is a whole number"));
        let [a, b, c, d, e, f, g, h, ..] = fantasymapcraft_platform::maps::session_nonce();
        MachineSeed(given.unwrap_or(u64::from_le_bytes([a, b, c, d, e, f, g, h])), Arc::default())
    }

    /// The machine's next 16 bytes.
    fn nonce(&self) -> Arc<dyn Fn() -> [u8; 16]> {
        let (seed, calls) = (self.0, self.1.clone());
        Arc::new(move || {
            let call = calls.fetch_add(1, Ordering::SeqCst);
            let hash = fantasymapcraft_base::blake3::hash(&[seed.to_le_bytes(), call.to_le_bytes()].concat());
            std::array::from_fn(|i| hash[i])
        })
    }
}

impl Drop for MachineSeed {
    fn drop(&mut self) {
        if std::thread::panicking() {
            eprintln!("its maps again: FMC_TEST_SEED={}", self.0);
        }
    }
}

/// The scene `canvas::draw` draws for session `s`'s `map` at `view`: its look, packs and faces.
pub(crate) fn scene_of<'a>(
    s: &'a fantasymapcraft_engine::Session,
    map: &'a fantasymapcraft_doc::Map,
    view: fantasymapcraft_derive::ViewId,
) -> fantasymapcraft_ui_egui::canvas::Scene<'a> {
    fantasymapcraft_ui_egui::canvas::Scene { map, view, look: s.look().unwrap(), packs: s.packs(), fonts: s.fonts().unwrap(), gpu: None }
}

/// Stand-in label faces for the tests: the unmodified OFL faces the development names style names,
/// compiled in from craft-fonts (rule 25), as a build with `CRAFT_FONTS_DIR` gives the app.
pub(crate) fn stand_in_fonts() -> &'static fantasymapcraft_derive::Fonts {
    static FONTS: std::sync::OnceLock<fantasymapcraft_derive::Fonts> = std::sync::OnceLock::new();
    FONTS.get_or_init(|| {
        let mut fonts = fantasymapcraft_derive::Fonts::new();
        for family in ["Source Serif 4", "Noto Sans Hebrew", "Noto Sans Arabic", "Noto Sans Devanagari"] {
            let face = craft_fonts::LATIN_FONTS.iter().chain(craft_fonts::FONTS).find(|f| f.family == family && f.style == "Regular").unwrap();
            let version = fantasymapcraft_pack::ItemId::new(format!("sha256.{}", &face.sha256[..32])).unwrap();
            fonts.add_static(&format!("{family} Regular"), version, craft_fonts::embedded(face).unwrap()).unwrap();
        }
        fonts
    })
}

impl Machine {
    pub(crate) fn new() -> Machine {
        let fs = MemFs::new();
        Machine {
            fs: fs.clone(),
            made: Rc::default(),
            answers: Answers::default(),
            refuse_writes: Arc::default(),
            reads: Arc::default(),
            refuse_reads: Arc::default(),
            read_gate: Arc::default(),
            touched: Arc::default(),
            on_read: Arc::default(),
            canonical_calls: Arc::default(),
            hold_writes: Arc::default(),
            shut: Arc::default(),
            unread: Rc::default(),
            disk: Disk {
                dir: fs.dir("maps"),
                full: Arc::default(),
                unsure: Arc::default(),
                bare: Arc::default(),
                replaced: Arc::default(),
                gate: Arc::default(),
            },
            page: None,
            now_ms: 1_800_000_000_000,
            no_zone: Arc::default(),
            later: Arc::default(),
            recent: false,
            data: None,
            memory: fantasymapcraft_engine::MemoryLimits::default(),
            gpu: None,
            present: None,
            pixels_per_point: 1.0,
            size: Vec2::new(1280.0, 820.0),
            fonts: stand_in_fonts(),
            seed: MachineSeed::new(),
        }
    }

    /// One whose maps are those of `FMC_TEST_SEED={seed}`.
    pub(crate) fn of_seed(seed: u64) -> Machine {
        Machine { seed: MachineSeed(seed, Arc::default()), ..Machine::new() }
    }

    /// One whose window is higher by the bar's second row, so the canvas and the sheets have the room they have beside a bar of one.
    pub(crate) fn higher() -> Machine {
        let mut m = Machine::new();
        m.size.y += 47.0;
        m
    }

    pub(crate) fn editor(&self) -> Harness<'static, Editor> {
        self.editor_with(true)
    }

    /// An editor whose app has no recovery folders (its data folder could not be opened).
    pub(crate) fn editor_with(&self, recovery: bool) -> Harness<'static, Editor> {
        self.editor_then(recovery, |_| {})
    }

    /// An editor with `before` done to it before its first frame (the start screen's picture held
    /// from launch, say).
    pub(crate) fn editor_then(&self, recovery: bool, before: impl FnOnce(&mut Editor)) -> Harness<'static, Editor> {
        let folders = Folders {
            fs: self.fs.clone(),
            made: RefCell::new(self.made.borrow().clone()),
            disk: self.disk.clone(),
            shut: self.shut.clone(),
            unread: self.unread.clone(),
        };
        let app: Option<Box<dyn RecoveryFolders>> = recovery.then(|| {
            if let Some(page) = &self.page {
                return Box::new(page.clone()) as Box<dyn RecoveryFolders>;
            }
            Box::new(SharedFolders(folders, self.made.clone(), self.recent, self.canonical_calls.clone(), self.data.clone())) as Box<dyn RecoveryFolders>
        });
        let host = Host {
            files: Arc::new(UserFolder(
                self.fs.clone(),
                self.refuse_writes.clone(),
                self.hold_writes.clone(),
                self.disk.clone(),
                self.reads.clone(),
                self.refuse_reads.clone(),
                self.read_gate.clone(),
                self.touched.clone(),
                self.on_read.clone(),
            )),
            app,
            clock: Arc::new(Clock(self.now_ms, self.no_zone.clone())),
            monotonic: Arc::new(Frames(AtomicU64::new(0), self.later.clone())),
            nonce: self.seed.nonce(),
            version: "0.0.0-test",
            dialogs: Box::new(self.answers.clone()),
            memory: self.memory,
            gpu: self.gpu.clone().map(|gpu| GpuHost { gpu, present: self.present.clone() }),
            fonts: self.fonts,
        };
        let mut editor = Editor::new(host).unwrap();
        // A quick disk, the same on every machine: each write is back by the next frame.
        editor.pace_disk_lane(true);
        if !self.no_zone.load(Ordering::SeqCst) {
            assert!(editor.wait_for_zone(std::time::Duration::from_secs(60)));
        }
        before(&mut editor);
        let mut h = Harness::builder().with_size(self.size).with_pixels_per_point(self.pixels_per_point).build_ui_state(|ui, e: &mut Editor| e.ui(ui), editor);
        h.run_steps(2);
        h
    }
}

/// [`Folders`] that also tell the machine which folders exist, so the next editor finds them.
struct SharedFolders(Folders, Rc<RefCell<BTreeSet<String>>>, bool, Arc<AtomicU64>, Option<Arc<fantasymapcraft_platform::authority::AppPrivate>>);

impl RecoveryFolders for SharedFolders {
    fn packs(&self) -> Result<Option<OwnedDir>, IoRefusal> {
        Ok(Some(OwnedDir::new(Box::new(self.0.fs.dir("packs")))))
    }

    fn arrangements(&self) -> Result<Option<OwnedDir>, IoRefusal> {
        Ok(Some(OwnedDir::new(Box::new(self.0.fs.dir("arrangements")))))
    }
    fn recent_maps(&self) -> Result<Option<fantasymapcraft_platform::authority::RecentMaps>, IoRefusal> {
        Ok(self.2.then(|| fantasymapcraft_platform::authority::RecentMaps::new(OwnedDir::new(Box::new(self.0.fs.dir("data"))))))
    }
    fn settings(
        &self,
    ) -> (fantasymapcraft_platform::settings::SettingsStore<fantasymapcraft_engine::settings::AppSettings>, fantasymapcraft_platform::settings::LoadReport)
    {
        use fantasymapcraft_platform::settings::{Location, SettingsStore};
        self.4.as_ref().map_or_else(|| SettingsStore::open(Location::Memory), |data| data.settings())
    }
    fn canonical_map_path(&self, path: &str) -> Result<String, IoRefusal> {
        self.3.fetch_add(1, Ordering::SeqCst);
        let prefix = if cfg!(windows) { "C:/virtual/" } else { "/virtual/" };
        // As the real canonicalisation does, one spelling for either separator: on Windows the
        // maps folder's rows are joined with `\` (`maps\x.fmap`) and a save may say `maps/x.fmap`.
        let path = if cfg!(windows) { path.replace('\\', "/") } else { path.to_owned() };
        let path = path.strip_prefix(prefix).unwrap_or(&path);
        let path = path.strip_prefix("link/").map(|p| format!("maps/{p}")).unwrap_or_else(|| path.into());
        Ok(format!("{prefix}{path}"))
    }

    fn folder(&self, name: &Name) -> Result<OwnedDir, IoRefusal> {
        self.1.borrow_mut().insert(name.as_str().to_owned());
        self.0.folder(name)
    }

    fn recoverable(&self) -> Result<Vec<Name>, IoRefusal> {
        self.0.recoverable()
    }

    fn recovery_scan(&self) -> Result<fantasymapcraft_platform::RecoveryScan, IoRefusal> {
        self.0.recovery_scan()
    }

    fn maps(&self) -> Result<MapsFolder, IoRefusal> {
        self.0.maps()
    }
}

/// Points at the control called `label`, then clicks it, as a person does (a press where the
/// pointer has not been yet can land on what was under it a frame before).
pub(crate) fn click(h: &mut Harness<'_, Editor>, label: &str) {
    h.get_by_label(label).hover();
    h.step();
    h.get_by_label(label).click();
    h.run_steps(2);
}

/// Enters the core layer called `name` by its tab.
pub(crate) fn tab(h: &mut Harness<'_, Editor>, name: &str) {
    h.get_by_label_contains(&format!("{name}, layer ")).click();
    h.run_steps(2);
}

/// A primary click at a screen point.
pub(crate) fn click_at(h: &mut Harness<'_, Editor>, pos: Pos2) {
    h.event(Event::PointerMoved(pos));
    h.event(Event::PointerButton { pos, button: PointerButton::Primary, pressed: true, modifiers: Modifiers::NONE });
    h.step();
    h.event(Event::PointerButton { pos, button: PointerButton::Primary, pressed: false, modifiers: Modifiers::NONE });
    h.run_steps(2);
}

pub(crate) fn press(h: &mut Harness<'_, Editor>, modifiers: Modifiers, key: Key) {
    h.key_press_modifiers(modifiers, key);
    h.run_steps(2);
}

/// Counts announcements of one text, by polling after each step: `Editor::said_seq` rises on
/// every announcement, so even a repeated identical announcement is noticed, whatever address
/// its string lands at (a freed string's address can be reused by the next one). The count is
/// how many times the text was announced, which the final status text alone cannot show.
pub(crate) struct Announcements {
    text: String,
    shown: u64,
    count: usize,
}

impl Announcements {
    pub(crate) fn new(h: &Harness<'_, Editor>, text: &str) -> Self {
        Self { text: text.to_owned(), shown: h.state().said_seq(), count: 0 }
    }

    /// The count after noticing whatever the last step announced.
    pub(crate) fn poll(&mut self, h: &Harness<'_, Editor>) -> usize {
        let now = h.state().said_seq();
        if now != self.shown {
            self.shown = now;
            if h.state().said().is_some_and(|s| s == self.text) {
                self.count += 1;
            }
        }
        self.count
    }

    /// How many times the text was announced so far.
    pub(crate) fn count(&self) -> usize {
        self.count
    }
}

/// The command modifier as egui reports a press of it on this platform: ⌘ (`mac_cmd`) on macOS,
/// where Ctrl is a key of its own, and Ctrl elsewhere; `command` with either. The editor's chords
/// are written with Cmd and bound to this platform's key, so a test that pressed Ctrl on macOS
/// would press Cmd+Ctrl, which nothing binds.
pub(crate) const CMD: Modifiers = Modifiers { alt: false, ctrl: !cfg!(target_os = "macos"), shift: false, mac_cmd: cfg!(target_os = "macos"), command: true };

pub(crate) fn land_objects(e: &Editor) -> usize {
    let map = e.session().map().unwrap();
    map.layer(fantasymapcraft_doc::CoreKind::WorldLand).unwrap().nodes.iter().map(|n| n.objects().len()).sum()
}

/// A budget with `bytes` for the map, its history and the canvas, beside the packs every session has loaded and counts.
pub(crate) fn beside_packs(bytes: u64) -> u64 {
    fantasymapcraft_tools::packs::host_packs_bytes() + bytes
}

/// A new World map on Empty sea (R5 V8b, ruling 8): the start screen's paper, no land. Its
/// setup (the paper) has ended, its first write is waited for, and so is the probe of the recent
/// maps the start screen began, whose bound is counted with the caches until it ends.
pub(crate) fn new_world(h: &mut Harness<'_, Editor>) {
    start_empty(h);
    assert!(h.state().session().map().is_some(), "{:?}", h.state().said());
    written(h);
    until_probed(h);
}

/// Steps until no probe of the recent maps is under way (#328 PR 3a fix round 4): one still
/// running is counted with the caches (512 KiB), so a test measuring them must not take one
/// measurement with it and another without it. On a loaded machine it outlasts a few frames.
pub(crate) fn until_probed(h: &mut Harness<'_, Editor>) {
    let clock = fantasymapcraft_platform::SystemClock::new();
    let start = fantasymapcraft_base::Clock::now(&clock);
    while h.state().recent_probe_running() {
        assert!(fantasymapcraft_base::Clock::now(&clock).saturating_sub(start) < DRAWN_WITHIN, "the recent maps' probe did not end within {DRAWN_WITHIN:?}");
        std::thread::sleep(Duration::from_millis(1));
        h.step();
    }
}

/// The start screen (Ctrl N over an open map), Empty sea chosen there by click, then Start; frames
/// are drawn until a setup it began has ended (a Start that asked first or was refused has none).
pub(crate) fn start_empty(h: &mut Harness<'_, Editor>) {
    if h.query_by_label("Start").is_none() {
        press(h, CMD, Key::N);
    }
    click(h, "Empty sea");
    // By the keyboard: in a low window Start is below the screen's fold, where a click at its
    // place would miss.
    h.get_by_label("Start").focus();
    h.run_steps(2);
    press(h, Modifiers::NONE, Key::Enter);
    set_up(h);
}

/// Draws frames until a Start's setup has ended (at most 60): a Start waiting for its picture
/// (R5 V8c, ruling 4) has the picture's worker waited for first.
pub(crate) fn set_up(h: &mut Harness<'_, Editor>) {
    let mut waited = false;
    for _ in 0..60 {
        if h.state().start_waiting() {
            assert!(h.state_mut().wait_for_picture(Duration::from_secs(120)), "the picture's worker ended");
            h.step();
            waited = true;
            continue;
        }
        if !h.state().setting() {
            // A Start that went on after its wait drew one frame: what it asked is drawn now.
            if waited {
                h.step();
            }
            return;
        }
        // Its steps run on the engine's lanes: their results are waited for, not a count of frames.
        assert!(h.state_mut().wait_for_engine(DRAWN_WITHIN), "the engine's work did not come back");
        h.step();
    }
    panic!("the setup did not end: {:?}", h.state().said());
}

/// A desktop editor (one with recovery folders) whose new World map on Empty sea could not be
/// given its recovery folder (the disk was full when its journal was made): its edits are kept in
/// memory only, and each commit brings the engine's notice saying so (#490).
pub(crate) fn kept_in_memory(m: &Machine) -> Harness<'static, Editor> {
    let mut h = m.editor();
    m.fs.inject(m.fs.ops(), fantasymapcraft_testkit::memfs::Fault::DiskFull);
    start_empty(&mut h);
    assert!(h.state().session().map().is_some() && !h.state().session().is_durable(), "{:?}", h.state().said());
    h
}

/// As [`start_empty`], by keyboard alone (rule 21): Ctrl N gives Start the keyboard, Shift Tab
/// reaches the start's choice, the right arrow takes Empty sea, Tab goes back to Start and Enter
/// presses it.
pub(crate) fn start_empty_by_keyboard(h: &mut Harness<'_, Editor>) {
    press(h, CMD, Key::N);
    for _ in 0..40 {
        if focused_label(h).as_deref() == Some("Generated land") {
            break;
        }
        press(h, Modifiers::SHIFT, Key::Tab);
    }
    assert_eq!(focused_label(h).as_deref(), Some("Generated land"), "Shift Tab reaches the start's choice");
    press(h, Modifiers::NONE, Key::ArrowRight);
    for _ in 0..40 {
        if focused_label(h).as_deref() == Some("Start") {
            break;
        }
        press(h, Modifiers::NONE, Key::Tab);
    }
    assert_eq!(focused_label(h).as_deref(), Some("Start"), "Tab reaches Start");
    press(h, Modifiers::NONE, Key::Enter);
    set_up(h);
}

/// Takes the start's paper back (Ctrl Z, R5 V8b) and hides the Paper core layer (D166: a World map
/// without paper still draws the sea in Paper): a transparent ground, for a test that reads the
/// land layer's own alpha (with paper or sea under it every pixel is opaque).
pub(crate) fn paperless(h: &mut Harness<'_, Editor>) {
    assert!(h.state().session().map().is_some_and(|m| m.paper().is_some()), "the start's paper");
    press(h, CMD, Key::Z);
    until_committed(h);
    assert!(h.state().session().map().is_some_and(|m| m.paper().is_none()), "the paper taken back: {:?}", h.state().said());
    h.state_mut().run("layer.set_visible", serde_json::json!({ "core": "world.paper", "on": false }));
    until_committed(h);
}

/// Waits for the writes of the map's file on their worker (R5 V3c2) and takes their results, then
/// draws a frame.
pub(crate) fn written(h: &mut Harness<'_, Editor>) {
    assert!(h.state_mut().wait_for_file(Duration::from_secs(30)), "the map's file was written");
    h.step();
}

/// Places a triangle on the canvas by clicks and fills it.
pub(crate) fn fill_triangle_by_clicks(h: &mut Harness<'_, Editor>) {
    tab(h, "Land");
    h.get_by_label_contains("Land by points, tool").click();
    h.run_steps(2);
    for p in [[-300.0, -300.0], [300.0, -300.0], [0.0, 300.0]] {
        let at = h.state().screen_of(p);
        click_at(h, at);
    }
    click(h, "Fill");
}

#[test]
fn a_world_map_gets_paper_and_land_by_clicks_then_undo_and_redo_move_it() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    assert!(h.state().session().is_durable(), "a new map is kept in its recovery folder");

    // The start's paper is the first preset (R5 V8b): another is chosen, and the map's changes.
    let preset = |h: &Harness<'_, Editor>| h.state().session().map().unwrap().paper().map(|p| p.preset.id.as_str().to_owned());
    let start = preset(&h);
    assert!(start.is_some() && start.as_deref() != Some("plain"), "{start:?}");
    tab(&mut h, "Paper");
    h.get_by_label_contains("Set paper, tool").click();
    h.run_steps(2);
    click(&mut h, "Plain sheet, paper");
    until_committed(&mut h);
    assert_eq!(preset(&h).as_deref(), Some("plain"), "{:?}", h.state().said());

    fill_triangle_by_clicks(&mut h);
    until_committed(&mut h);
    assert_eq!(land_objects(h.state()), 1, "{:?}", h.state().said());

    click(&mut h, "Undo");
    until_committed(&mut h);
    assert_eq!(land_objects(h.state()), 0, "{:?}", h.state().said());
    click(&mut h, "Redo");
    until_committed(&mut h);
    assert_eq!(land_objects(h.state()), 1);
}

#[test]
fn history_shows_an_edit_pending_until_it_commits() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    press(&mut h, CMD, Key::H);
    tab(&mut h, "Land");
    h.get_by_label_contains("Land by points, tool").click();
    h.run_steps(2);
    for p in [[-300.0, -300.0], [300.0, -300.0], [0.0, 300.0]] {
        let at = h.state().screen_of(p);
        click_at(&mut h, at);
    }
    // The frame that admits the edit, then the frame that shows it pending.
    h.get_by_label("Fill").click();
    h.step();
    assert_eq!(h.state().pending().len(), 1);
    assert!(h.query_by_label_contains("pending, not saved yet").is_some(), "History lists the pending transaction");
    until_committed(&mut h);
    assert!(h.state().pending().is_empty());
    assert!(h.query_by_label_contains("pending").is_none());
    assert!(h.query_by_label_contains("Draw land by points · You, committed").is_some(), "History lists the committed step");
}

/// Steps until the export job has finished (it runs on its own thread).
fn wait_for_job(h: &mut Harness<'_, Editor>) {
    assert!(step_until(h, |h| !h.state().job_running()), "the export did not finish within {DRAWN_WITHIN:?}");
    h.run_steps(2);
}

/// Steps the editor, 5 ms apart, until `done` holds or [`DRAWN_WITHIN`] has passed (#577: a job off
/// the frame takes as long as the machine makes it, not a count of frames): whether it held.
pub(crate) fn step_until(h: &mut Harness<'_, Editor>, mut done: impl FnMut(&mut Harness<'_, Editor>) -> bool) -> bool {
    let clock = fantasymapcraft_platform::SystemClock::new();
    let start = fantasymapcraft_base::Clock::now(&clock);
    loop {
        h.step();
        if done(h) {
            return true;
        }
        if fantasymapcraft_base::Clock::now(&clock).saturating_sub(start) >= DRAWN_WITHIN {
            return false;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn png_width(bytes: &[u8]) -> u32 {
    png::Decoder::new(std::io::Cursor::new(bytes)).read_info().unwrap().info().width
}

#[test]
fn an_exported_png_decodes() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    fill_triangle_by_clicks(&mut h);
    h.run_steps(3);
    click(&mut h, "Export");
    let width = h.get_by_role(egui::accesskit::Role::TextInput);
    width.focus();
    h.run_steps(1);
    h.key_press_modifiers(CMD, Key::A);
    h.get_by_role(egui::accesskit::Role::TextInput).type_text("320");
    h.run_steps(2);
    m.answers.push("map.png");
    click(&mut h, "Export to a file…");
    wait_for_job(&mut h);
    let bytes = read(&m.fs, "map.png").unwrap_or_else(|| panic!("no file: {:?}", h.state().said()));
    assert_eq!(png_width(&bytes), 320);
}

/// Every tool the tray offers, on every layer, is a registered command, and a command that is not
/// finished says so.
#[test]
fn every_tray_entry_maps_to_a_registered_command() {
    // The registry the editor builds its tray from: the engine's tools and the tools crate's.
    let registry = fantasymapcraft_tools::registry().unwrap();
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    let mut seen = 0;
    let tabs = h.state().session().map().unwrap().layers().len();
    for i in 0..tabs {
        press(&mut h, Modifiers::ALT, [Key::Num1, Key::Num2, Key::Num3, Key::Num4, Key::Num5, Key::Num6, Key::Num7, Key::Num8][i]);
        // Select and Pan, the editor's own, run no command: they name what they do instead.
        for own in ["Select, selects objects on the map", "Pan, moves the view"] {
            assert!(h.query_by_label(own).is_some(), "tab {i} has {own}");
        }
        for node in h.query_all_by_label_contains(", tool") {
            let label = node.accesskit_node().label().unwrap_or_default();
            // It is described by what it does; the command it runs is its author's id, which is not read out.
            let command = node.accesskit_node().data().author_id().unwrap_or_default().to_owned();
            let spec = registry.all().find(|s| s.id == command).unwrap_or_else(|| panic!("{label}: {command:?} is not a registered command"));
            assert!(!node.accesskit_node().description().unwrap_or_default().is_empty(), "{label} says what it does");
            assert_eq!(!spec.status.is_ready(), label.contains("not finished"), "{label}");
            seen += 1;
        }
    }
    assert!(seen >= 2, "the paper and land tools at least");
}

/// R5 E1.1.
#[test]
fn a_world_map_is_made_painted_labelled_and_exported_by_keyboard_alone() {
    let m = Machine::new();
    let mut h = m.editor();
    // The start screen's defaults (ruling 8): Ctrl N gives Start the keyboard, Enter makes a
    // World with generated land on paper.
    press(&mut h, CMD, Key::N);
    press(&mut h, Modifiers::NONE, Key::Enter);
    set_up(&mut h);
    assert!(h.state().session().map().is_some_and(|m| m.paper().is_some()), "paper from the start: {:?}", h.state().said());
    let start = land_objects(h.state());
    assert!(start > 0, "generated land from the start: {:?}", h.state().said());

    // Paper: enter the layer (the tray takes focus), open the picker (its first paper, the start's,
    // has the keyboard), Tab to the next paper and choose it: the map's paper changes (R5 V8b).
    let preset = |h: &Harness<'_, Editor>| h.state().session().map().unwrap().paper().map(|p| p.preset.id.as_str().to_owned());
    let first = preset(&h);
    press(&mut h, Modifiers::ALT, Key::Num1);
    press(&mut h, Modifiers::NONE, Key::Enter);
    press(&mut h, Modifiers::NONE, Key::Tab);
    press(&mut h, Modifiers::NONE, Key::Enter);
    until_committed(&mut h);
    let chosen = preset(&h);
    assert!(chosen.is_some() && chosen != first, "another paper by keyboard: {first:?} then {chosen:?}, {:?}", h.state().said());

    // Land: past the three brushes to the polygon tool, which takes the canvas; the cursor places
    // a triangle's points.
    press(&mut h, Modifiers::ALT, Key::Num2);
    for _ in 0..3 {
        press(&mut h, Modifiers::NONE, Key::Tab);
    }
    assert!(h.get_by_label_contains("Land by points, tool").accesskit_node().is_focused());
    press(&mut h, Modifiers::NONE, Key::Enter);
    // The plain arrows move the cursor and keep the keyboard on the canvas; Escape ends the tool
    // there (U7), and the tray takes it up again.
    let canvas_focused = |h: &Harness<'_, Editor>| h.get_all_by_role(egui::accesskit::Role::Canvas).any(|n| n.accesskit_node().is_focused());
    for key in [Key::ArrowUp, Key::ArrowDown, Key::ArrowLeft, Key::ArrowRight] {
        press(&mut h, Modifiers::NONE, key);
        assert!(canvas_focused(&h), "{key:?} keeps the keyboard on the canvas");
    }
    press(&mut h, Modifiers::NONE, Key::Escape);
    assert_eq!(h.state().said(), Some("Land by points ended."));
    assert!(canvas_focused(&h));
    press(&mut h, Modifiers::ALT, Key::Num2);
    for _ in 0..3 {
        press(&mut h, Modifiers::NONE, Key::Tab);
    }
    press(&mut h, Modifiers::NONE, Key::Enter);
    press(&mut h, Modifiers::NONE, Key::Space);
    for _ in 0..6 {
        press(&mut h, Modifiers::SHIFT, Key::ArrowRight);
    }
    press(&mut h, Modifiers::NONE, Key::Space);
    for _ in 0..6 {
        press(&mut h, Modifiers::SHIFT, Key::ArrowDown);
    }
    press(&mut h, Modifiers::NONE, Key::Space);
    press(&mut h, Modifiers::NONE, Key::Enter);
    until_committed(&mut h);
    assert_eq!(land_objects(h.state()), start + 1, "the polygon beside the starting land: {:?}", h.state().said());

    // Select by Tab, rename by F2 (E1.1, R5 V2e, V2f): Select (V), Tab from the canvas to the
    // land's node (its name starts with its label), Space selects it; F2 gives Properties' name
    // field the keyboard, and Enter renames.
    press(&mut h, Modifiers::NONE, Key::V);
    let land = h.state().session().map().unwrap().max_id().unwrap();
    let name = h.state().session().map().unwrap().object(land).map(|o| o.name().to_owned()).unwrap_or_default();
    // The generated landmasses' nodes come first or among it (R5 V8b): Tab and Space walk the
    // land's nodes until the polygon's is the one selected.
    for _ in 0..start + 1 {
        tab_to_object(&mut h, if name.is_empty() { "land " } else { &name });
        press(&mut h, Modifiers::NONE, Key::Space);
        if h.state().selection() == vec![land] {
            break;
        }
        press(&mut h, Modifiers::NONE, Key::Tab);
    }
    assert_eq!(h.state().selection(), vec![land], "{:?}", h.state().said());
    press(&mut h, Modifiers::NONE, Key::F2);
    h.event(Event::Text("Hollin".into()));
    press(&mut h, Modifiers::NONE, Key::Enter);
    until_committed(&mut h);
    let named = h.state().session().map().unwrap().object(land).map(|o| o.name().to_owned());
    assert_eq!(named.as_deref(), Some("Hollin"), "{:?}", h.state().said());

    // A name on the map: the Names layer's Label tool, Space at the cursor, the text, Enter.
    press(&mut h, Modifiers::NONE, Key::Escape);
    press(&mut h, Modifiers::ALT, Key::Num7);
    let on_tool = |h: &Harness<'_, Editor>| h.get_by_label_contains("Name, tool").accesskit_node().is_focused();
    for _ in 0..8 {
        if on_tool(&h) {
            break;
        }
        press(&mut h, Modifiers::NONE, Key::Tab);
    }
    assert!(on_tool(&h), "the tray's Label tool is reached");
    press(&mut h, Modifiers::NONE, Key::Enter);
    press(&mut h, Modifiers::NONE, Key::Space);
    h.event(Event::Text("Hollin Isle".into()));
    press(&mut h, Modifiers::NONE, Key::Enter);
    until_committed(&mut h);
    assert!(labels::labels(&h).iter().any(|(_, text)| text == "Hollin Isle"), "{:?}", h.state().said());
    press(&mut h, Modifiers::NONE, Key::Escape);

    // Export: the sheet's first control has focus.
    press(&mut h, CMD, Key::E);
    m.answers.push("keys.png");
    press(&mut h, Modifiers::NONE, Key::Enter);
    wait_for_job(&mut h);
    assert!(read(&m.fs, "keys.png").is_some_and(|b| png_width(&b) > 0), "{:?}", h.state().said());
}

/// The GUI half of "killed and recovered": the editor dies without closing (no close barrier),
/// the machine loses power, and the next editor offers the map and recovers every edit it had
/// shown as done. The real-process kill is the CLI's test (same engine and recovery folder); the
/// desktop process needs a display, which the test machines do not have.
#[test]
fn a_map_lost_with_its_editor_is_offered_and_recovered_with_its_edits() {
    let m = Machine::new();
    {
        let mut h = m.editor();
        new_world(&mut h);
        fill_triangle_by_clicks(&mut h);
        until_committed(&mut h);
        assert_eq!(land_objects(h.state()), 1);
        // Dropped with the map open: nothing is closed or saved to a file.
    }
    m.fs.reboot();
    let mut h = m.editor();
    assert!(asked(&h, "Recover a map?"), "the next start offers the map");
    // By its name, once that is read.
    let clock = fantasymapcraft_platform::SystemClock::new();
    while h.query_by_label_contains("Recover, map Untitled (world)").is_none() {
        assert!(fantasymapcraft_base::Clock::now(&clock) < DRAWN_WITHIN, "the question does not name the map");
        std::thread::sleep(Duration::from_millis(1));
        h.step();
    }
    h.get_by_label_contains("Recover, map").click();
    h.run_steps(2);
    assert_eq!(land_objects(h.state()), 1, "{:?}", h.state().said());
    // And it goes on: the recovered map is edited and saved to a file.
    m.answers.push("recovered.fmap");
    press(&mut h, CMD | Modifiers::SHIFT, Key::S);
    written(&mut h);
    assert!(read(&m.fs, "recovered.fmap").is_some(), "{:?}", h.state().said());
}

/// A map named when the app starts (a double click in a file manager) opens, after the question about a map to recover.
#[test]
fn a_map_the_app_is_started_with_opens_once_the_start_has_nothing_to_ask() {
    let m = Machine::new();
    {
        let mut h = m.editor();
        new_world(&mut h);
        fill_triangle_by_clicks(&mut h);
        until_committed(&mut h);
        m.answers.push("kept.fmap");
        press(&mut h, CMD | Modifiers::SHIFT, Key::S);
        written(&mut h);
        h.state_mut().start_with("kept.fmap".to_owned());
        h.run_steps(2);
        assert!(h.state().said().is_some_and(|s| s.contains("already open here")), "{:?}", h.state().said());
        // Another map, lost with its editor.
        new_world(&mut h);
        until_committed(&mut h);
    }
    m.fs.reboot();
    let mut h = m.editor();
    h.state_mut().start_with("kept.fmap".to_owned());
    h.run_steps(3);
    assert!(asked(&h, "Recover a map?"), "{:?}", h.state().said());
    assert_eq!(h.state().path(), None, "nothing is opened behind the question");
    h.get_by_label("Later").click();
    h.run_steps(3);
    assert_eq!(h.state().path(), Some("kept.fmap"), "{:?}", h.state().said());
    assert_eq!(land_objects(h.state()), 1);
}

/// Without a recovery folder, closing a map with no file never offers to "keep" it (which would
/// lose it): making a new map or quitting asks to save or to discard it, and Cancel keeps it.
#[test]
fn a_map_without_a_recovery_folder_is_only_closed_by_saving_or_discarding_it() {
    let m = Machine::new();
    let mut h = m.editor_with(false);
    new_world(&mut h);
    assert!(!h.state().session().is_durable());
    fill_triangle_by_clicks(&mut h);
    h.run_steps(3);
    start_empty(&mut h);
    assert!(h.query_by_label("Keep for recovery").is_none(), "nothing to keep it in");
    assert!(h.query_by_label("Don't save").is_some());
    click(&mut h, "Cancel");
    assert_eq!(land_objects(h.state()), 1, "Cancel keeps the map as it was");

    assert!(!h.state_mut().request_quit(), "quitting asks first");
    h.run_steps(2);
    assert!(h.query_by_label("Keep for recovery").is_none());
    click(&mut h, "Don't save");
    assert!(h.state().is_closed());
}

/// Panning across the map at one zoom keeps the canvas's tiles within their limit, and the
/// session's memory ledger counts what they hold.
#[test]
fn panning_at_one_zoom_keeps_the_canvas_tiles_bounded_and_counted() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    for _ in 0..8 {
        press(&mut h, CMD, Key::Equals);
    }
    let mut most = 0;
    for _ in 0..30 {
        // From the canvas's centre each time (the map's origin leaves the screen after the first
        // pan): the zooms' tiles are no longer drawn on the way, only the pans' are.
        let from = h.state().canvas_rect().center();
        let to = from - Vec2::new(900.0, 0.0);
        h.event(Event::PointerMoved(from));
        h.event(Event::PointerButton { pos: from, button: PointerButton::Middle, pressed: true, modifiers: Modifiers::NONE });
        h.step();
        h.event(Event::PointerMoved(to));
        h.step();
        h.event(Event::PointerButton { pos: to, button: PointerButton::Middle, pressed: false, modifiers: Modifiers::NONE });
        // The tiles are drawn off the frame: each pan's are waited for.
        until_drawn(&mut h);
        most = most.max(h.state().canvas_tiles());
    }
    assert!(most <= fantasymapcraft_ui_egui::canvas::MAX_TILES, "{most} tiles kept");
    assert!(most >= fantasymapcraft_ui_egui::canvas::MAX_TILES / 2, "the pan drew enough tiles to reach the limit: {most}");
    let tiles = u64::try_from(h.state().canvas_tiles()).unwrap() * fantasymapcraft_ui_egui::canvas::TILE_BYTES;
    assert!(h.state().session().memory().caches >= tiles, "the ledger counts the tiles");
}

/// A map whose file cannot be written says so in the title until a write succeeds, even though
/// every edit is safe in the recovery folder.
#[test]
fn a_failed_write_of_the_file_shows_until_a_write_succeeds() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    m.answers.push("map.fmap");
    press(&mut h, CMD | Modifiers::SHIFT, Key::S);
    assert_eq!(h.state().save_text(), ("Saved".to_owned(), false));
    m.refuse_writes.store(true, Ordering::SeqCst);
    fill_triangle_by_clicks(&mut h);
    h.run_steps(3);
    // Explicit Ctrl S attempts to write the file, and that write fails.
    press(&mut h, CMD, Key::S);
    written(&mut h);
    let (text, bad) = h.state().save_text();
    assert!(bad && text.starts_with("Not saved"), "{text}");
    h.run_steps(3);
    assert!(h.state().save_text().1, "it stays until a write succeeds");
    m.refuse_writes.store(false, Ordering::SeqCst);
    press(&mut h, CMD, Key::S);
    written(&mut h);
    assert_eq!(h.state().save_text(), ("Saved".to_owned(), false));
}

/// A recovery folder that cannot be recovered does not hide the others: it stays listed with
/// its reason, and the next one can be recovered.
#[test]
fn a_damaged_recovery_folder_leaves_the_others_reachable() {
    let m = Machine::new();
    {
        let mut h = m.editor();
        new_world(&mut h);
        fill_triangle_by_clicks(&mut h);
        until_committed(&mut h);
    }
    m.fs.reboot();
    m.fs.plant("recovery-0-damaged", &Name::new("HEAD").unwrap(), b"not a journal head");
    m.made.borrow_mut().insert("0-damaged".into());
    let mut h = m.editor();
    let recovers = h.query_all_by_label_contains("Recover, map").count();
    assert_eq!(recovers, 2, "both folders are offered");
    click(&mut h, "Recover, map 0-damaged");
    assert!(h.state().session().map().is_none());
    assert!(h.query_by_label_contains("Could not be recovered").is_some(), "the reason is shown beside it");
    click(&mut h, "Skip, map 0-damaged");
    let label = h.get_by_label_contains("Recover, map").accesskit_node().label().unwrap_or_default();
    click(&mut h, &label);
    assert_eq!(land_objects(h.state()), 1, "{:?}", h.state().said());
}

/// A command's argument sheet sends a required checkbox left alone as off: `layer.set_visible`
/// with only its layer named hides it.
#[test]
fn an_argument_sheet_sends_an_untouched_required_checkbox_as_off() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    press(&mut h, CMD, Key::K);
    // The list of all commands is longer than the sheet: scroll to the command as a person would.
    palette_entry(&mut h, "Show or hide layer");
    let core = h.get_all_by_role(egui::accesskit::Role::TextInput).next().unwrap();
    core.focus();
    h.run_steps(1);
    h.get_all_by_role(egui::accesskit::Role::TextInput).next().unwrap().type_text("world.land");
    h.run_steps(2);
    click(&mut h, "Run");
    until_committed(&mut h);
    let land = h.state().session().map().unwrap().layer(fantasymapcraft_doc::CoreKind::WorldLand).unwrap().visible;
    assert!(!land, "{:?}", h.state().said());
}

/// Opens the All commands sheet from the open Ctrl K search popup. "All commands" is the popup's
/// last result, below the fold of its list when the map has many tools: scrolled to as a person would.
pub(crate) fn all_commands(h: &mut Harness<'_, Editor>) {
    h.get_by_label("All commands, Commands").scroll_to_me();
    h.run_steps(2);
    click(h, "All commands, Commands");
}

/// Opens the All commands sheet from the Ctrl K search popup, then scrolls to `title` and clicks it.
fn palette_entry(h: &mut Harness<'_, Editor>, title: &str) {
    all_commands(h);
    h.get_by_label(title).scroll_to_me();
    h.run_steps(2);
    click(h, title);
}

/// The argument sheet's JSON field (a list or an object) for parameter `name`: a multi-line text input.
fn json_field<'a>(h: &'a Harness<'_, Editor>, name: &str) -> egui_kittest::Node<'a> {
    h.get_all_by_role(egui::accesskit::Role::MultilineTextInput).find(|n| n.accesskit_node().label().is_some_and(|l| l.starts_with(name))).unwrap()
}

/// The argument sheet's text field for parameter `name`.
fn sheet_field<'a>(h: &'a Harness<'_, Editor>, name: &str) -> egui_kittest::Node<'a> {
    h.get_all_by_role(egui::accesskit::Role::TextInput).find(|n| n.accesskit_node().label().is_some_and(|l| l.starts_with(name))).unwrap()
}

/// `layer.set_opacity` from the list of all commands (R5 LO1): a value past 0–100 is refused,
/// naming the field and its bound, and an in-range one sets the layer's opacity. (The sheet's own
/// check of the schema's bounds is `schema_form`'s unit test.)
#[test]
fn the_opacity_sheet_refuses_past_its_bounds_and_sets_a_layers_opacity() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    let opacity = |h: &Harness<'_, Editor>| {
        let map = h.state().session().map().unwrap();
        let core = map.layer(fantasymapcraft_doc::CoreKind::WorldLand).unwrap();
        core.node(core.insert_into).unwrap().opacity
    };
    let layer = h.state().session().map().unwrap().layer(fantasymapcraft_doc::CoreKind::WorldLand).unwrap().insert_into.0.raw();
    press(&mut h, CMD, Key::K);
    palette_entry(&mut h, "Set layer opacity");
    for (name, text) in [("layer", layer.to_string()), ("opacity", "150".to_owned())] {
        sheet_field(&h, name).focus();
        h.run_steps(1);
        sheet_field(&h, name).type_text(&text);
        h.run_steps(2);
    }
    click(&mut h, "Run");
    assert_eq!(opacity(&h), 100, "150 is not sent");
    let said = h.state().said().unwrap_or_default().to_owned();
    assert!(said.contains("opacity") && said.contains("100"), "the refusal names the field and its bound: {said}");
    sheet_field(&h, "opacity").focus();
    h.run_steps(1);
    for _ in 0..3 {
        press(&mut h, Modifiers::NONE, Key::Backspace);
    }
    sheet_field(&h, "opacity").type_text("40");
    h.run_steps(2);
    click(&mut h, "Run");
    until_committed(&mut h);
    assert_eq!(opacity(&h), 40, "{:?}", h.state().said());
}

/// The road network's commands (R5 LI5a) run from the list of all commands like any other: two
/// roads drawn by `route.draw`'s sheet, then joined where they cross by `junction.join`'s.
#[test]
fn two_roads_drawn_and_joined_from_the_list_of_all_commands() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    let fill = |h: &mut Harness<'_, Editor>, fields: &[(&str, &str)]| {
        for (name, text) in fields {
            json_field(h, name).focus();
            h.run_steps(1);
            press(h, CMD, Key::A);
            json_field(h, name).type_text(text);
            h.run_steps(2);
        }
        h.get_by_label("Run").scroll_to_me();
        h.run_steps(2);
        click(h, "Run");
        until_committed(h);
    };
    press(&mut h, CMD, Key::K);
    palette_entry(&mut h, "Draw route");
    assert_eq!(focused_label(&h).as_deref(), Some("class *"), "the form starts at its first field, in sight");
    // The class is a list of choices: opened, then the road picked.
    h.get_by_role_and_label(egui::accesskit::Role::ComboBox, "class *").hover();
    h.step();
    h.get_by_role_and_label(egui::accesskit::Role::ComboBox, "class *").click();
    h.run_steps(3);
    click(&mut h, "road");
    fill(&mut h, &[("steps", "[[0, 0], [20, 20]]")]);
    fill(&mut h, &[("steps", "[[0, 20], [20, 0]]")]);
    let roads: Vec<u64> = {
        let map = h.state().session().map().unwrap();
        map.objects().iter().filter(|o| matches!(o.payload(), fantasymapcraft_doc::Payload::Line(_))).map(|o| o.id().raw()).collect()
    };
    assert_eq!(roads.len(), 2, "{:?}", h.state().said());
    press(&mut h, CMD, Key::K);
    palette_entry(&mut h, "Join roads");
    fill(&mut h, &[("routes", &format!("[{}, {}]", roads[0], roads[1])), ("at", "[10, 10]")]);
    let map = h.state().session().map().unwrap();
    let junctions = map.objects().iter().filter(|o| matches!(o.payload(), fantasymapcraft_doc::Payload::Junction(_))).count();
    assert_eq!(junctions, 1, "{:?}", h.state().said());
    assert!(map.check_network().is_ok());
}

/// An export that reserves what the budget had left takes it from the canvas at once, with the
/// camera still: the tiles are dropped to within what is left, and drawn again once it is done.
#[test]
fn an_export_holding_the_memory_left_trims_the_canvas_tiles_at_once() {
    let mut m = Machine::new();
    let budget = 64 << 20;
    m.memory = fantasymapcraft_engine::MemoryLimits { budget, history_cap: 8 << 20, ..Default::default() };
    let mut h = m.editor();
    new_world(&mut h);
    for _ in 0..3 {
        press(&mut h, CMD, Key::Equals);
    }
    until_drawn(&mut h);
    let before = h.state().canvas_tiles();
    assert!(before > 4, "the canvas has tiles: {before}");

    m.hold_writes.store(true, Ordering::SeqCst);
    press(&mut h, CMD, Key::E);
    m.answers.push("held.png");
    press(&mut h, Modifiers::NONE, Key::Enter);
    h.run_steps(3);
    assert!(h.state().job_running());
    let a = h.state_mut().memory_now();
    assert!(a.reserved > 0);
    assert!(a.caches <= budget.saturating_sub(a.held()), "the tiles fit what the job leaves: {a:?}");
    let during = h.state().canvas_tiles();
    assert!(during < before, "tiles were dropped with the camera still");

    m.hold_writes.store(false, Ordering::SeqCst);
    wait_for_job(&mut h);
    until_drawn(&mut h);
    assert!(h.state().canvas_tiles() > during, "the tiles on screen are drawn again once the job is done");
}

/// The navigator's image is made after the first frame's tiles; the tiles drawn after it still
/// leave it its share. The allowance holds eight tiles, or seven and the image: the first frame
/// draws six, the image comes next, and the following frames stop at seven.
#[test]
fn the_navigator_made_after_the_first_tiles_keeps_its_share_of_the_allowance() {
    let mut m = Machine::new();
    let tiles = fantasymapcraft_ui_egui::canvas::TILE_BYTES;
    let budget = beside_packs(8 * tiles + 60_000);
    m.memory = fantasymapcraft_engine::MemoryLimits { budget, history_cap: 64 << 10, ..Default::default() };
    let mut h = m.editor();
    new_world(&mut h);
    for _ in 0..3 {
        press(&mut h, CMD, Key::Equals);
    }
    // The tiles are drawn off the frame: every frame until the canvas is drawn is checked.
    for i in 0.. {
        h.step();
        let a = h.state_mut().memory_now();
        assert!(a.caches <= budget.saturating_sub(a.held()), "tiles and navigator within the allowance: {a:?}");
        // The tiles past the allowance have no room (said): the canvas has done all it can.
        if i >= 12 && h.state().canvas_settled().is_ok() {
            break;
        }
        assert!(i < 100_000, "the canvas settled: {:?}", h.state().canvas_settled());
        std::thread::sleep(Duration::from_millis(1));
    }
    assert!(h.state().canvas_tiles() > 0, "tiles are still drawn within it");
}

/// The hit index may not fill the canvas's allowance (#804): where it would leave less than the
/// navigator's picture and a tile take, selecting pauses, said, and the map is drawn within it.
#[test]
fn a_hit_index_near_the_whole_allowance_gives_way_and_the_map_is_drawn() {
    let editor = |budget: Option<u64>| {
        let mut m = Machine::new();
        let roomy = fantasymapcraft_engine::MemoryLimits { history_cap: 64 << 10, ..Default::default() };
        m.memory = fantasymapcraft_engine::MemoryLimits { budget: budget.unwrap_or(roomy.budget), ..roomy };
        let mut h = m.editor();
        new_world(&mut h);
        // Letters are outlines, so names fill an index quickly.
        let [x, y] = labels::centre(&h);
        for i in 0..24 {
            let anchor = serde_json::json!({ "point": [x, y + f64::from(i - 12) * 12.0] });
            h.state_mut().run("label.add", serde_json::json!({ "text": "The Kingdom of Many Long Names", "style": "names.default", "anchor": anchor }));
            until_committed(&mut h);
        }
        press(&mut h, Modifiers::NONE, Key::V);
        (m, h)
    };
    let (_m, mut h) = editor(None);
    until_index(&mut h);
    let index = h.state().canvas_select_bytes();
    let a = h.state().session().memory();
    assert!(index > 2 * fantasymapcraft_ui_egui::canvas::TILE_BYTES, "an index worth tiles: {index}");
    drop(h);

    let budget = a.held() + index + 20_000;
    let (_m, mut h) = editor(Some(budget));
    for i in 0.. {
        h.step();
        let a = h.state_mut().memory_now();
        assert!(a.caches <= budget.saturating_sub(a.held()), "within the allowance: {a:?}");
        let paused = h.state().selecting_status().is_some_and(|s| s.contains("paused"));
        if i >= 12 && h.state().canvas_settled().is_ok() && paused {
            break;
        }
        assert!(i < 100_000, "selecting pauses, said: {:?} {:?}", h.state().canvas_settled(), h.state().selecting_status());
        std::thread::sleep(Duration::from_millis(1));
    }
    assert!(h.state().canvas_tiles() > 0, "the map is drawn");
}

fn terrain_symbols(e: &Editor) -> usize {
    let map = e.session().map().unwrap();
    map.layer(fantasymapcraft_doc::CoreKind::WorldTerrain).unwrap().nodes.iter().map(|n| n.objects().len()).sum()
}

/// Places a development world symbol through the editor's own command path.
fn place_symbol(h: &mut Harness<'_, Editor>) {
    h.state_mut().run("symbol.place", serde_json::json!({"slot":"terrain.mountain","x":1,"y":1}));
    until_committed(h);
}

/// The editor's sessions, new, opened and recovered, load the development world symbols, so
/// `symbol.place` from its tool tray places one instead of refusing every slot.
#[test]
fn every_editor_session_places_the_development_world_symbols() {
    let m = Machine::new();
    {
        let mut h = m.editor();
        new_world(&mut h);
        place_symbol(&mut h);
        assert_eq!(terrain_symbols(h.state()), 1, "a new map: {:?}", h.state().said());
        m.answers.push("symbols.fmap");
        press(&mut h, CMD | Modifiers::SHIFT, Key::S);
        written(&mut h);
        assert!(read(&m.fs, "symbols.fmap").is_some(), "{:?}", h.state().said());
        h.state_mut().open_path("symbols.fmap");
        h.run_steps(3);
        assert_eq!(h.state().path(), Some("symbols.fmap"), "{:?}", h.state().said());
        place_symbol(&mut h);
        assert_eq!(terrain_symbols(h.state()), 2, "an opened map: {:?}", h.state().said());
        // Dropped with the map open: its recovery folder is offered next time.
    }
    m.fs.reboot();
    let mut h = m.editor();
    h.get_by_label_contains("Recover, map").click();
    h.run_steps(2);
    let recovered = terrain_symbols(h.state());
    place_symbol(&mut h);
    assert_eq!(terrain_symbols(h.state()), recovered + 1, "a recovered map: {:?}", h.state().said());
}

/// The canvas says what its tiles do not draw as asked over every tile on screen, not only the
/// last one drawn: a placeholder in the map's top-left corner stays listed though the tiles drawn
/// after its own do not hold it.
#[test]
fn the_canvas_lists_a_placeholder_whatever_tile_was_drawn_last() {
    use fantasymapcraft_format::{Build, BundleLimits, bundle};
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    let (x0, y0) = h.state().session().map().unwrap().meta().extent.min().to_mu();
    h.state_mut().run("symbol.place", serde_json::json!({"slot":"settlement.town","core":"world.terrain","x":x0.0 + 3.0,"y":y0.0 + 3.0}));
    until_committed(&mut h);
    m.answers.push("placed.fmap");
    press(&mut h, CMD | Modifiers::SHIFT, Key::S);
    written(&mut h);
    // The same map with the town made a slot no pack has.
    let mut bk = fantasymapcraft_doc::Bookkeeping::default();
    let opened = bundle::read(&read(&m.fs, "placed.fmap").unwrap(), &BundleLimits::default(), Build::CURRENT, &mut bk).unwrap();
    let terrain = opened.map.layer(fantasymapcraft_doc::CoreKind::WorldTerrain).unwrap();
    let id = terrain.nodes.iter().flat_map(|n| n.objects().to_vec()).next().unwrap();
    let mut content = opened.map.object(id).unwrap().content().clone();
    if let fantasymapcraft_doc::Payload::Instance { choice, .. } = &mut content.payload {
        *choice = fantasymapcraft_doc::SymbolChoice::Slot {
            slot: fantasymapcraft_doc::RefId::new("terrain.volcano").unwrap(),
            variant_seed: fantasymapcraft_base::Seed(1),
        };
    }
    let map = opened.map.with_object(id, content, &mut bk).unwrap();
    let bytes = bundle::write(&map, &bk, opened.floors.seq_high_water, &opened.stamp, &BundleLimits::default(), Build::CURRENT).unwrap();
    m.fs.plant("user", &Name::new("missing.fmap").unwrap(), &bytes);
    // The open map is saved as placed.fmap, so missing.fmap (a different file of the same map)
    // opens directly.
    h.state_mut().open_path("missing.fmap");
    until_drawn(&mut h);
    assert!(h.state().canvas_tiles() > 1, "the map is drawn in one tile");
    let notices = h.state().canvas_notices();
    assert!(notices.iter().any(|n| n.contains("terrain.volcano") && n.contains("placeholder")), "{notices:?}");
}

/// The depth warning (CONCEPT §2.11, P1b-T4) in the editor: past 256 strokes on one land object,
/// the status line says so and offers its one action, a button named "Settle all but the latest
/// 64", reached by Tab; pressed by Enter, it runs `painted.settle` as the engine offered it, and
/// the object keeps its latest 64 strokes, the offer gone.
#[test]
fn past_the_depth_warning_the_status_line_offers_settling_all_but_the_latest_64() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    let stroke = |target: Option<u64>| {
        let samples: Vec<serde_json::Value> =
            (0..12).map(|i| serde_json::json!({ "t_ms": 8.0 * i as f64, "x": 10.0 + i as f64, "y": 10.0, "scale": 0.5 })).collect();
        let mut p = serde_json::json!({ "brush": { "id": "land-rocky", "version": 1 }, "mode": "add", "input": { "device": "mouse", "samples": samples } });
        match target {
            Some(id) => p["target"] = serde_json::json!(id),
            None => p["new"] = serde_json::json!({ "kind": "region", "core": "world.land" }),
        }
        p
    };
    h.state_mut().run("brush.stroke", stroke(None));
    until_committed(&mut h);
    let land = |e: &Editor| {
        let map = e.session().map().unwrap();
        let id = map.layer(fantasymapcraft_doc::CoreKind::WorldLand).unwrap().nodes[0].objects()[0];
        match map.object(id).unwrap().payload() {
            fantasymapcraft_doc::Payload::Painted { painted, .. } => (id.raw(), painted.entries.len()),
            _ => panic!("not land"),
        }
    };
    let (id, _) = land(h.state());
    for _ in 1..255 {
        h.state_mut().run("brush.stroke", stroke(Some(id)));
    }
    until_committed(&mut h);
    assert_eq!(land(h.state()).1, 255);
    assert!(h.state().settle_offer().is_none(), "no offer below 256");
    h.state_mut().run("brush.stroke", stroke(Some(id)));
    until_committed(&mut h);
    assert_eq!(h.state().settle_offer(), Some("Settle all but the latest 64"), "{:?}", h.state().said());
    assert!(h.state().said().is_some_and(|s| s.contains("many strokes")), "the warning is said: {:?}", h.state().said());
    let label = "Settle all but the latest 64";
    // Over the start screen (R5 V8b) the offer is not there to press: it would settle the map
    // behind the screen. Back from it, the offer is there again.
    press(&mut h, CMD, Key::N);
    assert!(h.query_by_label("Start").is_some() && h.query_by_label(label).is_none(), "no offer over the start screen");
    press(&mut h, Modifiers::NONE, Key::Escape);
    assert!(h.query_by_label(label).is_some(), "the offer is back with the map");
    assert_eq!(land(h.state()).1, 256, "nothing was settled meanwhile");
    // By keyboard: Tab reaches it (egui's focus, rule 21), Enter presses it.
    let mut tabs = 0;
    while !h.get_by_label(label).accesskit_node().is_focused() {
        assert!(tabs < 200, "Tab never reached the offer");
        press(&mut h, Modifiers::NONE, Key::Tab);
        tabs += 1;
    }
    press(&mut h, Modifiers::NONE, Key::Enter);
    // The settle is a deep edit: computed on the engine's bulk lane (#328 PR 3a).
    until_committed(&mut h);
    assert_eq!(land(h.state()).1, 64, "{:?}", h.state().said());
    assert!(h.state().settle_offer().is_none() && h.query_by_label("Settle all but the latest 64").is_none(), "the offer is gone");
}

/// A primary drag on the canvas through the map points `path`, one pointer move per frame, two
/// in the frames where `pair` says so (egui hands a frame's moves over together).
pub(crate) fn drag(h: &mut Harness<'_, Editor>, path: &[[f64; 2]], pair: impl Fn(usize) -> bool) {
    let screen: Vec<Pos2> = path.iter().map(|p| h.state().screen_of(*p)).collect();
    h.event(Event::PointerMoved(screen[0]));
    h.step();
    h.event(Event::PointerButton { pos: screen[0], button: PointerButton::Primary, pressed: true, modifiers: Modifiers::NONE });
    h.step();
    let mut i = 1;
    while i < screen.len() {
        h.event(Event::PointerMoved(screen[i]));
        if pair(i) && i + 1 < screen.len() {
            i += 1;
            h.event(Event::PointerMoved(screen[i]));
        }
        h.step();
        i += 1;
    }
    let end = *screen.last().unwrap();
    h.event(Event::PointerButton { pos: end, button: PointerButton::Primary, pressed: false, modifiers: Modifiers::NONE });
    h.step();
}

/// Steps until nothing the editor admitted is pending: one edit a frame is stored, and at most 256
/// wait.
pub(crate) fn until_committed(h: &mut Harness<'_, Editor>) {
    for _ in 0..600 {
        h.step();
        if h.state().pending().is_empty() && h.state().session().pending().next().is_none() {
            h.run_steps(2);
            return;
        }
        // The scheduler's work runs on the engine's lanes (#328 PR 3a): its results are waited
        // for here, and finished by the next frame.
        assert!(h.state_mut().wait_for_engine(DRAWN_WITHIN), "the engine's work did not come back");
    }
    panic!("still pending: {:?}", h.state().said());
}

/// The size of the brush in hand as its slider on the bar tells it: "120 map units".
pub(crate) fn told_size(h: &Harness<'_, Editor>) -> String {
    use egui::accesskit::Role;
    let node = h.query_all_by_role(Role::Slider).find(|n| n.accesskit_node().label().is_some_and(|l| l == "Brush size" || l == "River width"));
    node.and_then(|n| n.accesskit_node().value()).unwrap_or_default()
}

/// Opens the section of Properties headed `title`, if it is folded.
pub(crate) fn unfold(h: &mut Harness<'_, Editor>, title: &str) {
    use egui::accesskit::Role;
    let heading = h.get_by_role_and_label(Role::Button, title);
    if heading.accesskit_node().data().is_expanded() == Some(false) {
        heading.focus();
        h.run_steps(1);
        press(h, Modifiers::NONE, Key::Enter);
    }
}

/// A wavy line of `n` map points from `a` to `b`.
pub(crate) fn wave(a: [f64; 2], b: [f64; 2], n: usize, amp: f64) -> Vec<[f64; 2]> {
    (0..=n)
        .map(|i| {
            let f = i as f64 / n as f64;
            let off = amp * fantasymapcraft_base::canon::canon_sin_cos(2.0 * f).0;
            [a[0] + (b[0] - a[0]) * f, a[1] + (b[1] - a[1]) * f + off]
        })
        .collect()
}

fn land_outline(map: &fantasymapcraft_doc::Map) -> fantasymapcraft_geom::MultiPolygon {
    let land = map.layer(fantasymapcraft_doc::CoreKind::WorldLand).unwrap();
    let id = land.nodes.iter().flat_map(|n| n.objects().iter()).copied().next().unwrap();
    match map.object(id).unwrap().payload() {
        fantasymapcraft_doc::Payload::Painted { painted, .. } => painted.outline.to_region(),
        _ => panic!("not land"),
    }
}

/// E2.1: a Land and a Sea stroke drawn by pointer in the editor, and the samples the editor fed
/// (its stroke record, decision C7) sent through `brush.stroke` as MCP sends them (the registry
/// invoked with the JSON, `mcp`'s route) on a fresh session of the same map, give the same map:
/// the same semantic hash and the same land outline.
#[test]
fn a_land_stroke_in_the_editor_equals_the_same_samples_through_mcp() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    let meta = h.state().session().map().unwrap().meta().clone();
    // The start's paper (R5 V8b), its inputs as Start sent them, so MCP makes the same start.
    let paper = h.state().session().map().unwrap().paper().map(|p| (p.preset.pack.as_str().to_owned(), p.preset.id.as_str().to_owned(), p.seed.0)).unwrap();
    let look = h.state().session().look().cloned().unwrap();

    press(&mut h, Modifiers::NONE, Key::B);
    assert_eq!(h.state().brush(), Some(fantasymapcraft_ui_egui::canvas::brush::Brush::Land), "{:?}", h.state().said());
    drag(&mut h, &wave([-320.0, -40.0], [320.0, 40.0], 40, 60.0), |i| i % 3 == 0);
    until_committed(&mut h);
    let land_only = land_outline(h.state().session().map().unwrap()).twice_area();
    h.get_by_label_contains("Eraser, tool").click();
    h.run_steps(2);
    drag(&mut h, &wave([-120.0, 0.0], [120.0, 10.0], 24, 15.0), |i| i % 4 == 1);
    until_committed(&mut h);
    assert_eq!(land_objects(h.state()), 1, "{:?}", h.state().said());
    let after_sea = land_outline(h.state().session().map().unwrap()).twice_area();
    assert!(after_sea < land_only, "the Sea brush takes land away: {after_sea} of {land_only}");

    let records = h.state().stroke_records();
    assert_eq!(records.len(), 2);
    assert!(records.iter().all(|r| r.samples.len() > 20 && r.samples.windows(2).all(|w| w[0].t_ms < w[1].t_ms)), "stamped in order");
    assert!(records[0].target.is_none() && records[1].target == records[0].object, "the sea is painted into the land the first stroke made");

    // A fresh session making the same map (its seed and title) as MCP would, then the records.
    let r = fantasymapcraft_tools::registry().unwrap();
    let authority = fantasymapcraft_engine::Authority::without_files(fantasymapcraft_engine::Caller::Mcp);
    let mcp_call = |s: &mut fantasymapcraft_engine::Session, tool: &str, p: serde_json::Value| {
        r.invoke(s, tool, p, &authority, &fantasymapcraft_derive::CancelToken::new(), &fantasymapcraft_derive::NoProgress).unwrap()
    };
    let mut s = fantasymapcraft_engine::Session::new().with_packs(fantasymapcraft_tools::packs::host_packs().unwrap()).with_look(look);
    mcp_call(&mut s, "map.new", serde_json::json!({ "kind": "world", "title": meta.title, "seed": meta.seed.0 }));
    mcp_call(&mut s, "paper.set", serde_json::json!({ "pack": paper.0, "preset": paper.1, "seed": paper.2 }));
    for rec in &records {
        mcp_call(&mut s, "brush.stroke", rec.params());
    }
    let (editor, mcp) = (h.state().session().map().unwrap(), s.map().unwrap());
    assert_eq!(land_outline(editor), land_outline(mcp), "the same land");
    assert_eq!(editor.semantic_hash(), mcp.semantic_hash(), "the same map");
}

/// A stationary gesture paints the displayed circle, survives a bundle and undoes once.
#[test]
fn a_stationary_land_and_sea_gesture_paints_a_circle() {
    for keyboard in [false, true] {
        let m = Machine::new();
        let mut h = m.editor();
        new_world(&mut h);
        press(&mut h, Modifiers::NONE, Key::B);
        type_brush_size(&mut h, 100.0);
        for sea in [false, true] {
            if sea {
                h.get_by_label_contains("Eraser, tool").click();
                h.run_steps(2);
                type_brush_size(&mut h, 50.0);
            }
            let before = h.state().session().map().unwrap().semantic_hash();
            if keyboard {
                press(&mut h, Modifiers::NONE, Key::Space);
                press(&mut h, Modifiers::NONE, Key::Space);
            } else {
                let pos = h.state().screen_of([0.0, 0.0]);
                h.event(Event::PointerMoved(pos));
                h.event(Event::PointerButton { pos, button: PointerButton::Primary, pressed: true, modifiers: Modifiers::NONE });
                h.event(Event::PointerButton { pos, button: PointerButton::Primary, pressed: false, modifiers: Modifiers::NONE });
                h.step();
            }
            until_committed(&mut h);
            let map = h.state().session().map().unwrap();
            assert_ne!(map.semantic_hash(), before, "stationary gesture changes land: {:?}", h.state().said());
            let area = land_outline(map).twice_area() as f64 / (2.0 * 1024.0 * 1024.0);
            let expected = std::f64::consts::PI * if sea { (50.0 * 50.0) - (25.0 * 25.0) } else { 50.0 * 50.0 };
            assert!((area - expected).abs() < expected * 0.05, "circle area {area}, expected {expected}");
            m.answers.push("circle.fmap");
            press(&mut h, CMD | Modifiers::SHIFT, Key::S);
            written(&mut h);
            let bytes = read(&m.fs, "circle.fmap").unwrap();
            let reopened = fantasymapcraft_engine::Session::from_bundle(&bytes, None, &fantasymapcraft_format::BundleLimits::default()).unwrap();
            assert_eq!(land_outline(reopened.map().unwrap()), land_outline(h.state().session().map().unwrap()));
            // Undo then redo must restore this entire gesture in one step.
            let after = h.state().session().map().unwrap().semantic_hash();
            press(&mut h, CMD, Key::Z);
            until_committed(&mut h);
            assert_eq!(h.state().session().map().unwrap().semantic_hash(), before);
            press(&mut h, Modifiers { shift: true, ..CMD }, Key::Z);
            until_committed(&mut h);
            assert_eq!(h.state().session().map().unwrap().semantic_hash(), after);
        }
    }
}

/// Set a scenario's map-unit brush width explicitly, independently of its view (D213).
pub(crate) fn type_brush_size(h: &mut Harness<'_, Editor>, width: f64) {
    use egui::accesskit::Role;
    press(h, Modifiers::SHIFT, Key::F10);
    h.get_by_role_and_label(Role::TextInput, "Size").focus();
    h.run_steps(2);
    press(h, CMD, Key::A);
    h.event(Event::Text(width.to_string()));
    h.run_steps(2);
    press(h, Modifiers::NONE, Key::Enter);
    press(h, Modifiers::NONE, Key::Escape);
}

/// Rule 21: `]` and `[` change the brush size, the readout says it, the live region announces it
/// and the strokes are painted at it; the brush paints by keyboard alone (Space down at the
/// cursor, the four arrows with the canvas keeping the keyboard, Space up); the status line says
/// what the CPU canvas does not show (rule 15).
#[test]
fn the_brush_size_changes_by_brackets_and_is_announced() {
    use fantasymapcraft_ui_egui::canvas::brush::units;
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    press(&mut h, Modifiers::NONE, Key::B);
    let first = h.state().brush_width().unwrap();
    assert_eq!(told_size(&h), format!("{} map units", units(first)));
    assert!(
        h.query_by_label("Drawn without a graphics device: what you paint shows a moment later.").is_some(),
        "the status line says strokes show when they dry, not wet (no graphics device here)"
    );
    // The canvas's name says how strokes show once (review round 1, finding 5).
    let name = h.get_by_role(egui::accesskit::Role::Canvas).accesskit_node().label().unwrap_or_default();
    assert!(
        name.matches("what you paint shows a moment later").count() == 1 && !name.contains("strokes show when"),
        "the canvas's name says how strokes show once: {name}"
    );

    // A stroke at size 1 by keyboard alone, with every arrow: the canvas keeps the keyboard.
    let canvas_focused = |h: &Harness<'_, Editor>| h.get_all_by_role(egui::accesskit::Role::Canvas).any(|n| n.accesskit_node().is_focused());
    assert!(canvas_focused(&h));
    press(&mut h, Modifiers::NONE, Key::Space);
    for key in [Key::ArrowRight, Key::ArrowUp, Key::ArrowRight, Key::ArrowDown, Key::ArrowDown, Key::ArrowLeft] {
        press(&mut h, Modifiers::NONE, key);
        assert!(canvas_focused(&h), "{key:?} keeps the keyboard on the canvas");
    }
    press(&mut h, Modifiers::NONE, Key::Space);
    until_committed(&mut h);
    assert_eq!(land_objects(h.state()), 1, "{:?}", h.state().said());
    assert!(h.state().stroke_records()[0].samples.len() >= 7, "every arrow painted");

    press(&mut h, Modifiers::NONE, Key::CloseBracket);
    let bigger = h.state().brush_width().unwrap();
    assert!(bigger > first, "{bigger} after {first}");
    assert!(h.state().said().is_some_and(|s| s.contains(&units(bigger))), "announced: {:?}", h.state().said());
    assert_eq!(told_size(&h), format!("{} map units", units(bigger)), "the slider follows");
    assert!(
        h.get_all_by_role(egui::accesskit::Role::Canvas).any(|n| n.accesskit_node().label().unwrap_or_default().contains(&units(bigger))),
        "the canvas's name says the size"
    );
    // The next stroke is painted at it.
    press(&mut h, Modifiers::NONE, Key::Space);
    for _ in 0..3 {
        press(&mut h, Modifiers::NONE, Key::ArrowUp);
    }
    press(&mut h, Modifiers::NONE, Key::Space);
    until_committed(&mut h);
    let records = h.state().stroke_records();
    assert_eq!(records.len(), 2, "{:?}", h.state().said());
    assert!(records[1].samples[0].scale > records[0].samples[0].scale, "the second stroke is painted bigger");

    press(&mut h, Modifiers::NONE, Key::OpenBracket);
    press(&mut h, Modifiers::NONE, Key::OpenBracket);
    let smaller = h.state().brush_width().unwrap();
    assert!(smaller < first, "{smaller} after {first}");
    assert!(h.state().said().is_some_and(|s| s.contains(&units(smaller))), "announced: {:?}", h.state().said());
}

/// Rule 21, U7: Escape cancels the stroke being drawn, by keyboard (the canvas keeps the keyboard)
/// and mid-drag, says so and commits nothing; `B` mid-stroke lifts the pen, and the next Space
/// starts a new stroke.
#[test]
fn escape_cancels_a_stroke_by_keyboard_or_mid_drag() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    press(&mut h, Modifiers::NONE, Key::B);
    press(&mut h, Modifiers::NONE, Key::Space);
    press(&mut h, Modifiers::NONE, Key::ArrowUp);
    press(&mut h, Modifiers::NONE, Key::ArrowDown);
    press(&mut h, Modifiers::NONE, Key::ArrowRight);
    press(&mut h, Modifiers::NONE, Key::Escape);
    assert_eq!(h.state().said(), Some("Stroke cancelled."));
    assert!(h.get_all_by_role(egui::accesskit::Role::Canvas).any(|n| n.accesskit_node().is_focused()), "Escape keeps the keyboard on the canvas");
    until_committed(&mut h);
    assert!(h.state().stroke_records().is_empty() && land_objects(h.state()) == 0, "nothing painted");

    // Mid-drag, with the keyboard elsewhere (F6 to the tabs): Escape, then the drag goes on and
    // is released; nothing is painted.
    press(&mut h, Modifiers::NONE, Key::F6);
    assert!(!h.get_all_by_role(egui::accesskit::Role::Canvas).any(|n| n.accesskit_node().is_focused()));
    let path: Vec<Pos2> = wave([-200.0, 0.0], [200.0, 0.0], 12, 20.0).iter().map(|p| h.state().screen_of(*p)).collect();
    h.event(Event::PointerMoved(path[0]));
    h.step();
    h.event(Event::PointerButton { pos: path[0], button: PointerButton::Primary, pressed: true, modifiers: Modifiers::NONE });
    h.step();
    for (i, p) in path.iter().enumerate().skip(1) {
        if i == 6 {
            h.key_press(Key::Escape);
        }
        h.event(Event::PointerMoved(*p));
        h.step();
    }
    h.event(Event::PointerButton { pos: path[12], button: PointerButton::Primary, pressed: false, modifiers: Modifiers::NONE });
    h.step();
    assert_eq!(h.state().said(), Some("Stroke cancelled."));
    until_committed(&mut h);
    assert!(h.state().stroke_records().is_empty() && land_objects(h.state()) == 0, "nothing painted");

    // `B` mid-stroke lifts the pen; the next Space puts it down again.
    press(&mut h, Modifiers::NONE, Key::B);
    press(&mut h, Modifiers::NONE, Key::Space);
    press(&mut h, Modifiers::NONE, Key::ArrowRight);
    press(&mut h, Modifiers::NONE, Key::B);
    press(&mut h, Modifiers::NONE, Key::Space);
    press(&mut h, Modifiers::NONE, Key::ArrowRight);
    press(&mut h, Modifiers::NONE, Key::Space);
    until_committed(&mut h);
    assert_eq!(h.state().stroke_records().len(), 2, "{:?}", h.state().said());
}

/// A drag with `button` from `from` by `by`, in four moves.
fn drag_with(h: &mut Harness<'_, Editor>, button: PointerButton, from: Pos2, by: Vec2) {
    h.event(Event::PointerMoved(from));
    h.step();
    h.event(Event::PointerButton { pos: from, button, pressed: true, modifiers: Modifiers::NONE });
    h.step();
    for k in 1..=4 {
        h.event(Event::PointerMoved(from + by * (k as f32 / 4.0)));
        h.step();
    }
    h.event(Event::PointerButton { pos: from + by, button, pressed: false, modifiers: Modifiers::NONE });
    h.run_steps(2);
}

/// Whether the editor asks the question called `title`: an alert dialog of that name.
pub(crate) fn asked(h: &Harness<'_, Editor>, title: &str) -> bool {
    h.query_all_by_role(egui::accesskit::Role::AlertDialog).any(|n| n.accesskit_node().label().as_deref() == Some(title))
}

pub(crate) fn canvas_focused(h: &Harness<'_, Editor>) -> bool {
    h.get_all_by_role(egui::accesskit::Role::Canvas).any(|n| n.accesskit_node().is_focused())
}

/// One wheel step at `at` (a line up zooms in).
pub(crate) fn wheel(h: &mut Harness<'_, Editor>, at: Pos2, lines: f32) {
    h.event(Event::PointerMoved(at));
    h.step();
    h.event(Event::MouseWheel {
        unit: egui::MouseWheelUnit::Line,
        delta: Vec2::new(0.0, lines),
        phase: egui::TouchPhase::Move,
        modifiers: Modifiers::NONE,
        source: egui::MouseWheelSource::Unknown,
    });
    h.run_steps(6);
}

/// The canvas's place on screen.
fn canvas_rect(h: &Harness<'_, Editor>) -> egui::Rect {
    h.get_by_role(egui::accesskit::Role::Canvas).rect()
}

/// D19 gives the right button to the brush picker, so the canvas pans by the middle button's drag
/// and by a drag with Space held. With a brush in hand and the canvas keeping the keyboard, a
/// Space drag paints nothing and is not a Space tap, and the view stays where the pan put it, a
/// wheel zoom after it too (the keyboard cursor follows the view instead, so the next Space tap
/// paints in view); a right-drag neither pans nor opens the picker.
#[test]
fn the_canvas_pans_by_middle_and_space_drags_and_not_by_a_right_drag() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    // Zoomed in once about the map's centre, so the pans below keep part of the map in view: the
    // map is now fitted to the canvas below the bars (R5 V8b), where it was fitted to a taller one.
    press(&mut h, CMD, Key::Equals);
    press(&mut h, Modifiers::NONE, Key::B);
    assert!(canvas_focused(&h));
    let origin = |h: &Harness<'_, Editor>| h.state().screen_of([0.0, 0.0]);
    let start = origin(&h);
    let dialog = |h: &Harness<'_, Editor>| h.query_by_role_and_label(egui::accesskit::Role::Dialog, "Land brushes").is_some();

    drag_with(&mut h, PointerButton::Secondary, start, Vec2::new(-300.0, 0.0));
    assert_eq!(origin(&h), start, "a right-drag does not pan");
    assert!(!dialog(&h), "a right-drag is no right-click");

    // Far enough to take the map's centre, where the keyboard cursor was, out of view.
    drag_with(&mut h, PointerButton::Middle, start, Vec2::new(-800.0, 0.0));
    h.run_steps(4);
    assert!(start.x - 800.0 < 0.0, "the cursor's old place is out of view");
    let moved = origin(&h) - start;
    assert!(moved.x < -750.0 && moved.y.abs() < 1.0, "a middle drag pans, and the view stays there: {moved:?}");
    assert!(canvas_focused(&h), "the canvas keeps the keyboard");
    // A wheel zoom there keeps the map point under the pointer under it (no jump back).
    let (o, k) = (origin(&h), h.state().screen_of([1000.0, 0.0]).x - origin(&h).x);
    let point = [f64::from((start.x - o.x) / k) * 1000.0, 0.0];
    let at = h.state().screen_of(point);
    wheel(&mut h, at, 1.0);
    let after = h.state().screen_of(point);
    assert!((after - at).length() < 2.0, "a wheel zoom after a pan zooms where the pointer is: {after:?}, {at:?}");

    let before = origin(&h);
    h.key_down(Key::Space);
    h.step();
    drag_with(&mut h, PointerButton::Primary, start + Vec2::new(0.0, 100.0), Vec2::new(0.0, -300.0));
    h.key_up(Key::Space);
    h.run_steps(4);
    let moved = origin(&h) - before;
    assert!(moved.y < -250.0 && moved.x.abs() < 1.0, "a Space drag pans: {moved:?}");
    until_committed(&mut h);
    assert!(h.state().stroke_records().is_empty() && land_objects(h.state()) == 0, "a Space drag paints nothing: {:?}", h.state().said());

    // The Space drag's release was no tap: the next tap puts the pen down, the one after lifts it
    // (a dab, so no key moves the view to the cursor), in view.
    press(&mut h, Modifiers::NONE, Key::Space);
    press(&mut h, Modifiers::NONE, Key::Space);
    until_committed(&mut h);
    let records = h.state().stroke_records();
    assert_eq!(records.len(), 1, "{:?}", h.state().said());
    let s = &records[0].samples[0];
    let at = h.state().screen_of([s.x, s.y]);
    assert!(canvas_rect(&h).contains(at), "the keyboard stroke is painted in view: {at:?}");
}

/// Rule 21: Cmd+= and Cmd+- zoom about the keyboard cursor while the canvas has the keyboard and
/// the cursor is in view, so the cursor keeps its place on screen and on the map: a dab after
/// each zoom lands where the first did, and the picker opens at the same screen point.
#[test]
fn a_keyboard_zoom_keeps_the_keyboard_cursor_where_it_is() {
    use egui::accesskit::Role;
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    press(&mut h, Modifiers::NONE, Key::B);
    // The cursor off the view's centre, in the outer part of the view.
    press(&mut h, Modifiers::SHIFT, Key::ArrowRight);
    press(&mut h, Modifiers::SHIFT, Key::ArrowRight);
    press(&mut h, Modifiers::SHIFT, Key::ArrowDown);
    let picker_at = |h: &mut Harness<'_, Editor>| {
        press(h, Modifiers::SHIFT, Key::F10);
        let at = h.get_by_role_and_label(Role::Button, "Land brush, Paints land.").rect().min;
        press(h, Modifiers::NONE, Key::Escape);
        at
    };
    let dab = |h: &mut Harness<'_, Editor>| {
        press(h, Modifiers::NONE, Key::Space);
        press(h, Modifiers::NONE, Key::Space);
        until_committed(h);
        let s = h.state().stroke_records().last().unwrap().samples[0];
        [s.x, s.y]
    };
    let (first, screen) = (dab(&mut h), picker_at(&mut h));
    let centre = canvas_rect(&h).center();
    assert!((screen - centre).length() > 150.0, "the cursor is off the centre: {screen:?}");
    for (key, what) in [(Key::Equals, "zoomed in"), (Key::Minus, "zoomed out again")] {
        press(&mut h, CMD, key);
        let (at, on_screen) = (dab(&mut h), picker_at(&mut h));
        assert!((at[0] - first[0]).abs() < 1.0 && (at[1] - first[1]).abs() < 1.0, "{what}: the cursor keeps its map point: {at:?}, {first:?}");
        assert!((on_screen - screen).length() < 2.0, "{what}: the cursor keeps its screen point: {on_screen:?}, {screen:?}");
    }
}

/// A Space tap is Space pressed and released with no pointer between: Space held over a click
/// (a drag too short to pan), or Space going down while a pointer stroke is painted, is no tap,
/// so no keyboard pen is left down unseen and the next drag paints.
#[test]
fn a_space_press_with_the_pointer_is_no_tap() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    press(&mut h, Modifiers::NONE, Key::B);
    let at = h.state().screen_of([100.0, 100.0]);
    h.key_down(Key::Space);
    h.step();
    click_at(&mut h, at);
    h.key_up(Key::Space);
    h.run_steps(3);
    until_committed(&mut h);
    assert!(h.state().stroke_records().is_empty(), "a Space-held click paints nothing: {:?}", h.state().said());
    drag_with(&mut h, PointerButton::Primary, at, Vec2::new(80.0, 0.0));
    until_committed(&mut h);
    assert_eq!(h.state().stroke_records().len(), 1, "the next drag paints: {:?}", h.state().said());

    // Space down mid-stroke, the mouse released, then Space.
    h.event(Event::PointerMoved(at));
    h.step();
    h.event(Event::PointerButton { pos: at, button: PointerButton::Primary, pressed: true, modifiers: Modifiers::NONE });
    h.step();
    h.event(Event::PointerMoved(at + Vec2::new(30.0, 20.0)));
    h.step();
    h.key_down(Key::Space);
    h.step();
    h.event(Event::PointerMoved(at + Vec2::new(60.0, 20.0)));
    h.step();
    h.event(Event::PointerButton { pos: at + Vec2::new(60.0, 20.0), button: PointerButton::Primary, pressed: false, modifiers: Modifiers::NONE });
    h.run_steps(2);
    h.key_up(Key::Space);
    h.run_steps(3);
    until_committed(&mut h);
    assert_eq!(h.state().stroke_records().len(), 2, "only the pointer stroke: {:?}", h.state().said());
    drag_with(&mut h, PointerButton::Primary, at, Vec2::new(0.0, 80.0));
    until_committed(&mut h);
    assert_eq!(h.state().stroke_records().len(), 3, "no keyboard pen was left down: the next drag paints");
}

/// Rule 21, D19, C11: the brush picker opens by a right-click at the pointer and by Shift F10 or
/// the context-menu key; the brush in hand is selected and has the keyboard; a brush is taken by
/// pointer or by Enter and the canvas gets the keyboard; a typed size is the brush's and is said;
/// Escape closes it and gives the keyboard back to what had it (the canvas, a tray button).
#[test]
fn the_brush_picker_opens_by_right_click_and_by_keyboard_and_returns_focus() {
    use egui::accesskit::Role;
    use fantasymapcraft_ui_egui::canvas::brush::{Brush, units};
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    press(&mut h, Modifiers::NONE, Key::B);
    assert!(canvas_focused(&h));
    let open = |h: &Harness<'_, Editor>| h.query_by_role_and_label(Role::Dialog, "Land brushes").is_some();
    let land = "Land brush, Paints land.";
    let sea = "Eraser, Takes land away: sea, bays and lakes.";
    let biome = "Ground colour brush, Colours the land with a soft edge: grassland, desert, marsh and so on.";
    let focused = |h: &Harness<'_, Editor>, name: &str| h.get_by_role_and_label(Role::Button, name).accesskit_node().is_focused();

    // A right-click opens it at the pointer, without panning or painting.
    let origin = h.state().screen_of([0.0, 0.0]);
    let at = h.state().screen_of([150.0, 80.0]);
    h.event(Event::PointerMoved(at));
    h.step();
    h.event(Event::PointerButton { pos: at, button: PointerButton::Secondary, pressed: true, modifiers: Modifiers::NONE });
    h.step();
    h.event(Event::PointerButton { pos: at, button: PointerButton::Secondary, pressed: false, modifiers: Modifiers::NONE });
    h.run_steps(2);
    // Once it is known that nothing is there, which is looked up beside the frames.
    assert!(step_until(&mut h, |h| open(h)), "a right-click opens the picker: {:?}", h.state().said());
    // Its first button just inside its corner, which is at the pointer.
    let first = h.get_by_role_and_label(Role::Button, land).rect().min - at;
    assert!((0.0..24.0).contains(&first.x) && (0.0..60.0).contains(&first.y), "at the pointer: {first:?}");
    assert_eq!(h.state().screen_of([0.0, 0.0]), origin, "a right-click does not pan");
    assert!(h.state().said().is_some_and(|s| s.starts_with("Brush picker: Land brushes.")), "announced: {:?}", h.state().said());
    assert!(focused(&h, land), "the brush in hand has the keyboard");
    assert_eq!(h.get_by_role_and_label(Role::Button, land).accesskit_node().toggled(), Some(egui::accesskit::Toggled::True), "the brush in hand is marked");
    assert!(h.query_by_role_and_label(Role::TextInput, "Size").is_some(), "the size can be typed");
    // The arrows stay inside: round the brushes, and down their rows to the size and up again.
    let size_focused = |h: &Harness<'_, Editor>| h.get_by_role_and_label(Role::TextInput, "Size").accesskit_node().is_focused();
    for (key, on) in
        [(Key::ArrowLeft, sea), (Key::ArrowLeft, biome), (Key::ArrowLeft, land), (Key::ArrowRight, biome), (Key::ArrowUp, land), (Key::ArrowUp, land)]
    {
        press(&mut h, Modifiers::NONE, key);
        assert!(open(&h) && focused(&h, on), "{key:?} to {on}");
    }
    for _ in 0..3 {
        press(&mut h, Modifiers::NONE, Key::ArrowDown);
    }
    assert!(open(&h) && size_focused(&h), "ArrowDown past the last row to the size");
    press(&mut h, Modifiers::NONE, Key::ArrowUp);
    assert!(open(&h) && focused(&h, sea), "ArrowUp to the last row");
    // Held arrows (a press, then repeats, a frame each) stay inside too.
    let held = |h: &mut Harness<'_, Editor>, key: Key| {
        for repeat in [false, true, true, true, true] {
            h.event(Event::Key { key, pressed: true, repeat, modifiers: Modifiers::NONE, physical_key: None });
            h.step();
        }
        h.event(Event::Key { key, pressed: false, repeat: false, modifiers: Modifiers::NONE, physical_key: None });
        h.run_steps(2);
    };
    let in_picker = |h: &Harness<'_, Editor>| focused(h, land) || focused(h, sea) || focused(h, biome) || size_focused(h);
    for key in [Key::ArrowLeft, Key::ArrowRight, Key::ArrowDown, Key::ArrowUp] {
        held(&mut h, key);
        assert!(open(&h) && in_picker(&h), "{key:?} held stays in the picker");
    }
    assert!(focused(&h, land) || focused(&h, biome) || focused(&h, sea), "ArrowUp held ends on a brush");

    // Taken by pointer: the canvas gets the keyboard.
    let b = h.get_by_role_and_label(Role::Button, sea);
    b.hover();
    h.step();
    h.get_by_role_and_label(Role::Button, sea).click();
    h.run_steps(3);
    assert_eq!(h.state().brush(), Some(Brush::Sea));
    assert!(!open(&h) && canvas_focused(&h), "picking closes it and gives the canvas the keyboard");
    assert!(h.state().stroke_records().is_empty(), "nothing painted");

    // Shift F10 opens it from the canvas, Escape gives the canvas the keyboard back.
    press(&mut h, Modifiers::SHIFT, Key::F10);
    assert!(open(&h) && focused(&h, sea), "Shift F10 opens it, the brush in hand focused");
    press(&mut h, Modifiers::NONE, Key::Escape);
    assert!(!open(&h) && canvas_focused(&h), "Escape gives the keyboard back to the canvas");
    assert_eq!(h.state().said(), Some("Brush picker closed."));
    assert_eq!(h.state().brush(), Some(Brush::Sea));

    // A click on the canvas closes it, says so and gives the canvas the keyboard, painting nothing.
    press(&mut h, Modifiers::SHIFT, Key::F10);
    assert!(open(&h));
    let at = h.state().screen_of([-300.0, -200.0]);
    click_at(&mut h, at);
    assert!(!open(&h) && canvas_focused(&h), "a click on the canvas closes it and gives the canvas the keyboard");
    assert_eq!(h.state().said(), Some("Brush picker closed."));
    until_committed(&mut h);
    assert!(h.state().stroke_records().is_empty(), "the click painted nothing");
    // The keyboard leaving it closes it, said.
    press(&mut h, Modifiers::SHIFT, Key::F10);
    for _ in 0..3 {
        press(&mut h, Modifiers::NONE, Key::Tab);
    }
    assert!(!open(&h), "Tab past it closes it");
    assert_eq!(h.state().said(), Some("Brush picker closed."));

    // The context-menu key opens it from the tray; a size typed there is the brush's, said, and
    // the field keeps the keyboard; Escape gives the keyboard back to the tray's button.
    press(&mut h, Modifiers::NONE, Key::F6);
    press(&mut h, Modifiers::NONE, Key::F6);
    let tray = "Land brush, tool";
    assert!(h.get_by_label(tray).accesskit_node().is_focused(), "F6 to the tray");
    press(&mut h, Modifiers::NONE, Key::Menu);
    // Once it is known that nothing is at the cursor, which is looked up beside the frames.
    assert!(step_until(&mut h, |h| open(h)) && focused(&h, sea), "the context-menu key opens it: {:?}", h.state().said());
    let first = h.state().brush_width().unwrap();
    press(&mut h, Modifiers::NONE, Key::Tab);
    assert!(h.get_by_role_and_label(Role::TextInput, "Size").accesskit_node().is_focused(), "Tab to the size");
    h.key_press_modifiers(CMD, Key::A);
    h.get_by_role_and_label(Role::TextInput, "Size").type_text(&units(first * 2.0));
    h.run_steps(1);
    press(&mut h, Modifiers::NONE, Key::Enter);
    let typed = h.state().brush_width().unwrap();
    assert!((typed - first * 2.0).abs() < 1.0, "the typed size is the brush's: {typed} after {first}");
    assert!(h.state().said().is_some_and(|s| s.contains(&units(typed))), "said: {:?}", h.state().said());
    assert!(open(&h) && h.get_by_role_and_label(Role::TextInput, "Size").accesskit_node().is_focused(), "Enter keeps the keyboard in the field");
    // A right-click opens it again at the pointer, and Escape still gives the keyboard back to
    // the tray's button.
    let at = h.state().screen_of([-200.0, 150.0]);
    h.event(Event::PointerMoved(at));
    h.step();
    h.event(Event::PointerButton { pos: at, button: PointerButton::Secondary, pressed: true, modifiers: Modifiers::NONE });
    h.step();
    h.event(Event::PointerButton { pos: at, button: PointerButton::Secondary, pressed: false, modifiers: Modifiers::NONE });
    h.run_steps(2);
    assert!(open(&h) && (h.get_by_role_and_label(Role::Button, land).rect().min - at).length() < 60.0, "opened again at the pointer");
    press(&mut h, Modifiers::NONE, Key::Escape);
    assert!(!open(&h) && h.get_by_label(tray).accesskit_node().is_focused(), "Escape gives the keyboard back to the tray");

    // Taken by keyboard: Shift Tab past the Biome brush to the Land brush, Enter; the canvas gets the keyboard.
    press(&mut h, Modifiers::NONE, Key::Menu);
    press(&mut h, Modifiers::SHIFT, Key::Tab);
    press(&mut h, Modifiers::SHIFT, Key::Tab);
    assert!(focused(&h, land));
    press(&mut h, Modifiers::NONE, Key::Enter);
    h.run_steps(2);
    assert_eq!(h.state().brush(), Some(Brush::Land));
    assert!(!open(&h) && canvas_focused(&h), "Enter takes it and gives the canvas the keyboard");
}

/// A Battle map's tabs each offer its pack's pieces to place (R7 B0), Props its scatter too, Floors and Walls their rooms, Walls the
/// walls and doors as well. What is done with a room there is is on its Properties and its menu (D334), and the grid is a switch.
#[test]
fn every_battle_tab_has_a_tray() {
    let m = Machine::new();
    let mut h = m.editor();
    press(&mut h, CMD, Key::N);
    click(&mut h, "Battle");
    click(&mut h, "Start");
    set_up(&mut h);
    for (layer, tools) in [
        ("Ground", vec!["battle.cave", "surface.draw", "symbol.place"]),
        ("Water", vec!["surface.draw"]),
        ("Terrain", vec!["scatter.fill", "symbol.place"]),
        ("Floors", vec!["battle.room", "surface.draw", "symbol.place"]),
        ("Walls", vec!["battle.room", "battle.wall", "battle.opening", "symbol.place"]),
        ("Props", vec!["symbol.table_set", "scatter.fill", "symbol.place"]),
        ("Trees", vec!["scatter.fill", "symbol.place"]),
        ("Notes", vec!["label.add", "battle.number_rooms", "symbol.place"]),
    ] {
        tab(&mut h, layer);
        assert_eq!(h.state().tray_tools(), tools, "{layer}");
    }

    // Props' fill, by keyboard alone, fills Props (review of #879: it once aimed at a World layer): Alt and its number enter
    // Props, Tab reaches Fill with symbols, Enter opens Symbols, arrows and Enter choose a prop, Shift+F6 gives the
    // canvas the keyboard, arrows and Space place four corners and Enter fills.
    let before = h.state().session().map().unwrap().semantic_hash();
    let props = tab_key(&h, "Props");
    press(&mut h, Modifiers::ALT, props);
    tab_to(&mut h, "Fill with symbols, tool");
    press(&mut h, Modifiers::NONE, Key::Enter);
    press(&mut h, Modifiers::NONE, Key::ArrowRight);
    let chosen = focused_label(&h).unwrap_or_default();
    press(&mut h, Modifiers::NONE, Key::Enter);
    assert!(
        matches!(&h.state().fill_slots()[..], [slot] if slot.starts_with("prop.") && chosen.starts_with(&fantasymapcraft_tools::object::slot_label(slot))),
        "arrows reached a prop, {chosen}: {:?}",
        h.state().fill_slots()
    );
    press(&mut h, Modifiers::SHIFT, Key::F6);
    assert!(canvas_focused(&h), "Shift+F6 gave the canvas the keyboard: {:?}", focused_label(&h));
    for (key, steps) in [(Key::ArrowLeft, 0), (Key::ArrowRight, 6), (Key::ArrowDown, 6), (Key::ArrowLeft, 6)] {
        for _ in 0..steps {
            press(&mut h, Modifiers::NONE, key);
        }
        press(&mut h, Modifiers::NONE, Key::Space);
    }
    assert_eq!(h.state().steps_points().len(), 4);
    press(&mut h, Modifiers::NONE, Key::Enter);
    until_committed(&mut h);
    let map = h.state().session().map().unwrap();
    let in_props = |kind| {
        let layer = map.layer(kind).into_iter().flat_map(|l| l.nodes.iter().flat_map(|n| n.objects().iter()));
        layer.filter(|&&id| map.object(id).is_some_and(|o| matches!(o.payload(), fantasymapcraft_doc::Payload::Instance { area: Some(_), .. }))).count()
    };
    assert!(in_props(fantasymapcraft_doc::CoreKind::BattleProps) > 0, "the fill placed props in Props: {:?}", h.state().said());
    assert_ne!(map.semantic_hash(), before);
    press(&mut h, CMD, Key::Z);
    until_committed(&mut h);
    assert_eq!(h.state().session().map().unwrap().semantic_hash(), before, "one undo takes the fill back");
}

#[test]
fn f6_cycles_through_the_tray_of_every_battle_tab() {
    let m = Machine::new();
    let mut h = m.editor();
    press(&mut h, CMD, Key::N);
    click(&mut h, "Battle");
    click(&mut h, "Start");
    set_up(&mut h);
    for (layer, first) in [("Ground", "Ground brush, tool"), ("Floors", "Room, tool"), ("Walls", "Room, tool"), ("Notes", "Note, tool")] {
        tab(&mut h, layer);
        click(&mut h, "Pan, moves the view"); // Pan has no context-bar stop.
        to_canvas(&mut h);
        let named = format!("{layer}, layer ");
        let on_tab = |h: &Harness<'_, Editor>| h.get_by_label_contains(&named).accesskit_node().is_focused();
        press(&mut h, Modifiers::NONE, Key::F6);
        assert!(on_tab(&h), "{layer}: F6 to the layer tab, {:?}", focused_label(&h));
        press(&mut h, Modifiers::NONE, Key::F6);
        assert_eq!(focused_label(&h).as_deref(), Some(first), "{layer}: F6 to the tray's first tool");
        press(&mut h, Modifiers::NONE, Key::F6);
        assert!(canvas_focused(&h), "{layer}: F6 from the tray gives the canvas real focus");
        press(&mut h, Modifiers::SHIFT, Key::F6);
        assert_eq!(focused_label(&h).as_deref(), Some(first), "{layer}: Shift F6 returns to the tray's first tool");
        press(&mut h, Modifiers::SHIFT, Key::F6);
        assert!(on_tab(&h), "{layer}: Shift F6 returns to the layer tab");
    }
}

/// Gives the map the "Aged sheet" paper by its tool.
fn set_paper(h: &mut Harness<'_, Editor>) {
    tab(h, "Paper");
    h.get_by_label_contains("Set paper, tool").click();
    h.run_steps(2);
    click(h, "Aged sheet, paper");
}

/// How long [`until_drawn`] waits for the canvas at most.
pub(crate) const DRAWN_WITHIN: Duration = Duration::from_secs(120);

/// Steps until the canvas is drawn (`Editor::canvas_drawn`: every tile on screen of the view
/// drawn at its generation and uploaded, no worker holding work for it, no upload waiting, no
/// stroke wet), the canvas's coast treatments worked out meanwhile (its worker, which no frame
/// waits for: R5 CO1b B2 step 5a-ii); after [`DRAWN_WITHIN`] it fails, naming what is still
/// outstanding (#531: a count of frames says nothing once tiles are drawn off the frame).
pub(crate) fn until_drawn(h: &mut Harness<'_, Editor>) {
    let clock = fantasymapcraft_platform::SystemClock::new();
    let start = fantasymapcraft_base::Clock::now(&clock);
    for i in 0u64.. {
        if i % 32 == 0 {
            assert!(h.state_mut().wait_for_coasts(DRAWN_WITHIN), "the canvas's coast treatments were worked out");
        }
        h.run_steps(2);
        match h.state().canvas_drawn() {
            Ok(()) => return,
            Err(outstanding) => {
                let waited = fantasymapcraft_base::Clock::now(&clock).saturating_sub(start);
                assert!(waited < DRAWN_WITHIN, "the canvas was not drawn within {DRAWN_WITHIN:?}: {outstanding}");
                std::thread::sleep(Duration::from_millis(1));
            }
        }
    }
}

/// Steps as [`until_drawn`] until the canvas has done all it can (`Editor::canvas_settled`): drawn,
/// or nothing left but tiles on screen that could not be drawn or had no room, said and not asked
/// again. What is left so is given back (`None` when drawn), for tests that leave the canvas short
/// of memory or atlas slots, or make it fail.
pub(crate) fn until_settled(h: &mut Harness<'_, Editor>) -> Option<String> {
    let clock = fantasymapcraft_platform::SystemClock::new();
    let start = fantasymapcraft_base::Clock::now(&clock);
    for i in 0u64.. {
        if i % 32 == 0 {
            assert!(h.state_mut().wait_for_coasts(DRAWN_WITHIN), "the canvas's coast treatments were worked out");
        }
        h.run_steps(2);
        match h.state().canvas_settled() {
            Ok(left) => return left,
            Err(outstanding) => {
                let waited = fantasymapcraft_base::Clock::now(&clock).saturating_sub(start);
                assert!(waited < DRAWN_WITHIN, "the canvas did not settle within {DRAWN_WITHIN:?}: {outstanding}");
                std::thread::sleep(Duration::from_millis(1));
            }
        }
    }
    None
}

/// Steps until the canvas's tiles on screen are done (`Editor::canvas_tiles_settled`): drawn, or
/// only tiles that failed or had no room left, wet strokes, coast treatments and the live coast
/// not waited for; for tests that hold a stroke down or a treatment back. Fails after
/// [`DRAWN_WITHIN`], naming what is under way.
pub(crate) fn until_tiles_settled(h: &mut Harness<'_, Editor>) {
    let clock = fantasymapcraft_platform::SystemClock::new();
    let start = fantasymapcraft_base::Clock::now(&clock);
    loop {
        h.run_steps(2);
        match h.state().canvas_tiles_settled() {
            Ok(_) => return,
            Err(outstanding) => {
                let waited = fantasymapcraft_base::Clock::now(&clock).saturating_sub(start);
                assert!(waited < DRAWN_WITHIN, "the canvas's tiles did not settle within {DRAWN_WITHIN:?}: {outstanding}");
                std::thread::sleep(Duration::from_millis(1));
            }
        }
    }
}

/// Draws lands smooth from now on, as a land past the edge's budget is: for tests that compare a wet
/// stroke, whose tip is smooth (D196), with its dry land pixel for pixel. What changes between the
/// two with rough coasts is in `edges.rs`.
pub(crate) fn smooth_coasts(h: &mut Harness<'_, Editor>) {
    h.state_mut().set_rough_canvas(false);
    h.run_steps(2);
}

/// Goes on with the open map from a file made before maps named their look, so it is drawn in the editor's
/// ([`Editor::use_look`]).
pub(crate) fn naming_no_look(m: &Machine, h: &mut Harness<'_, Editor>) {
    until_committed(h);
    let map = h.state().session().map().unwrap().with_look(fantasymapcraft_doc::MapLook::default(), Vec::new()).unwrap();
    open_map(m, h, map, "no-look.fmap");
}

/// Opens `map` from a file `name` by keyboard, what was open left unsaved.
pub(crate) fn open_map(m: &Machine, h: &mut Harness<'_, Editor>, map: fantasymapcraft_doc::Map, name: &str) {
    use fantasymapcraft_base::io::{Name, ReplaceTarget};
    let path = format!("maps/{name}");
    let stamp = fantasymapcraft_format::Stamp::new("test", 0, 0).unwrap();
    let target = ReplaceTarget { dir: Box::new(m.disk.clone()), name: Name::new(name).unwrap() };
    fantasymapcraft_engine::Session::with_map(map, None).unwrap().save_copy_to(&target, &stamp).unwrap();
    m.answers.push(&path);
    press(h, CMD, Key::O);
    h.run_steps(2);
    if h.query_by_label("Don't save").is_some() {
        click(h, "Don't save");
        h.run_steps(2);
    }
    assert_eq!(h.state().path(), Some(path.as_str()), "{:?}", h.state().said());
}

/// Draws the open map in its look without a coast table from now on (R5 CO1b B2 step 5a-ii): for
/// tests of land, whose ripples would otherwise appear at pen-up or be refused for a small budget's
/// room; the coast's own cases are in `coasts.rs`.
pub(crate) fn without_coast_table(m: &Machine, h: &mut Harness<'_, Editor>) {
    naming_no_look(m, h);
    let mut look = h.state().session().look().expect("a look").clone();
    for style in look.styles.values_mut() {
        style.coast = None;
    }
    h.state_mut().use_look(look);
    h.run_steps(2);
}

/// E1.7's fallback (mockup 25, D135): with no adapter the map is drawn as CPU tiles, and the
/// status line and the canvas's accessible name say there is no graphics canvas and that strokes
/// show when their part of the map is drawn.
#[test]
fn without_an_adapter_the_canvas_draws_cpu_tiles_and_says_so() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    fill_triangle_by_clicks(&mut h);
    until_committed(&mut h);
    until_drawn(&mut h);
    assert_eq!(h.state().canvas_route(), &Route::Cpu(CpuWhy::NoAdapter));
    assert!(h.state().canvas_tiles() > 0, "the map is drawn as CPU tiles");
    assert_eq!(h.state().session().memory().surfaces, 0, "no GPU texture is made or counted");
    let said = "Drawn without a graphics device: what you paint shows a moment later.";
    assert!(h.query_by_label(said).is_some(), "the status line says so");
    let canvas = h.get_by_role(egui::accesskit::Role::Canvas);
    let name = canvas.accesskit_node().label().unwrap_or_default();
    assert!(name.starts_with("Map canvas") && name.contains(said), "the canvas's name says so: {name}");
}

/// The GPU canvas at rest (R5 V4b, E1.7): the target read back equals `render`'s drawing of the
/// area it shows, tile by tile as the canvas draws it ([`against_render`]), within 1 per channel,
/// at a fractional pixel scale and after a zoom and a pan (tiles at the screen's pixels, placed
/// texel for texel); the status line names the device, and the atlas and target are on the
/// session's ledger as its surfaces.
#[test]
fn gpu_the_canvas_at_rest_draws_the_cpu_tiles() {
    let Some(device) = gpu("gpu_the_canvas_at_rest_draws_the_cpu_tiles") else { return };
    let mut m = Machine::new();
    m.gpu = Some(device);
    m.pixels_per_point = 1.25;
    // A window near square, so the map fitted to the canvas below the bars covers most of it
    // (R5 V8b: it was fitted to a taller canvas before).
    m.size = Vec2::new(900.0, 900.0);
    let mut h = m.editor();
    new_world(&mut h);
    // A paper (the sheet, opaque, across every tile border) and land on it.
    set_paper(&mut h);
    fill_triangle_by_clicks(&mut h);
    until_committed(&mut h);
    until_drawn(&mut h);
    assert!(h.state().canvas_route().is_gpu(), "{:?}", h.state().canvas_route());
    let said = h.state().canvas_route().sentence(false);
    assert!(said.starts_with("Drawn with the graphics device (") && h.query_by_label(&said).is_some(), "the status line names the device: {said}");
    // The device is the status line's, not read at each focus of the canvas (review round 1).
    let name = h.get_by_role(egui::accesskit::Role::Canvas).accesskit_node().label().unwrap_or_default();
    assert!(name.starts_with("Map canvas") && !name.contains("graphics device ("), "the canvas's name: {name}");
    let check = |h: &Harness<'_, Editor>, when: &str| {
        let p = h.state().canvas_picture().expect("the GPU canvas shows a picture").unwrap();
        assert!(p.warp.is_none() && p.complete, "{when}: shown texel for texel, whole");
        let (off, inked) = against_render(h, &p);
        let (area, shown) = (p.area, p.pixels);
        let s = h.state().session();
        assert!(inked > shown.rgba().len() / 8, "{when}: the area shows the map ({inked} pixels inked)");
        assert_eq!(off, 0, "{when}: {off} pixels differ by more than 1 from the CPU drawing of {area:?}, tile by tile");
        // What egui draws over the canvas (the footprint, the polygon, the cursor) lies on the same
        // pixels: the area's corners fall on whole screen pixels, its width apart.
        let mu = |p: fantasymapcraft_geom::GridPoint| {
            let (x, y) = p.to_mu();
            [x.0, y.0]
        };
        let (a, b) = (h.state().screen_of(mu(area.min())) * 1.25, h.state().screen_of(mu(area.max())) * 1.25);
        for v in [a.x, a.y, b.x, b.y] {
            assert!((v - v.round()).abs() < 0.01, "{when}: the map's pixel grid is the screen's ({a:?}, {b:?})");
        }
        assert!(((b.x - a.x) - shown.width() as f32).abs() < 0.01 && ((b.y - a.y) - shown.height() as f32).abs() < 0.01, "{when}: at the zoom drawn");
        let memory = s.memory();
        let held = u64::from(shown.width()) * u64::from(shown.height()) * 4
            + u64::try_from(h.state().canvas_atlas_slots()).unwrap() * fantasymapcraft_ui_egui::canvas::TILE_BYTES;
        assert!(h.state().canvas_atlas_slots() > 0 && memory.surfaces >= held, "{when}: the atlas and target are counted: {memory:?}");
    };
    check(&h, "fitted");
    press(&mut h, CMD, Key::Equals);
    let from = h.state().screen_of([0.0, 0.0]);
    h.event(Event::PointerMoved(from));
    h.event(Event::PointerButton { pos: from, button: PointerButton::Middle, pressed: true, modifiers: Modifiers::NONE });
    h.step();
    h.event(Event::PointerMoved(from + Vec2::new(-137.3, 41.7)));
    h.step();
    h.event(Event::PointerButton { pos: from + Vec2::new(-137.3, 41.7), button: PointerButton::Middle, pressed: false, modifiers: Modifiers::NONE });
    until_drawn(&mut h);
    check(&h, "zoomed and panned");
}

/// A hill across the edge of a biome, one of them in a colour of its own, is on the GPU canvas what the whole map drawn at that
/// size is, tile border or not: its foot, its outline and its lines.
#[test]
fn gpu_a_foot_melting_into_the_ground_is_on_the_canvas_what_an_export_draws() {
    let Some(device) = gpu("gpu_a_foot_melting_into_the_ground_is_on_the_canvas_what_an_export_draws") else { return };
    let mut m = Machine::new();
    m.gpu = Some(device);
    m.size = Vec2::new(900.0, 900.0);
    let mut h = m.editor();
    new_world(&mut h);
    let mut run = |tool: &str, params: serde_json::Value| {
        h.state_mut().run(tool, params);
        until_committed(&mut h);
    };
    run("land.fill_polygon", serde_json::json!({"rings":[[[-900,-900],[900,-900],[900,900],[-900,900]]]}));
    let down = serde_json::json!([{"x":-60,"y":-800},{"x":-60,"y":800}]);
    let biome = serde_json::json!({"colour":"biome_grass","radius":150,"softness":30,"device":"synthetic","default_scale":1.0,"samples":down});
    run("biome.paint", biome);
    for (x, y, colour) in [(-210, -500, None), (90, -500, Some("#b05a4a")), (-210, 100, Some("#b05a4a")), (90, 100, None)] {
        for (dy, slot) in [(0, "terrain.hill"), (300, "terrain.mountain")] {
            run("symbol.place", serde_json::json!({"slot":slot,"x":x,"y":y + dy,"scale":3.0,"seed":4,"colour":colour}));
        }
    }
    until_drawn(&mut h);
    let p = h.state().canvas_picture().expect("the GPU canvas shows a picture").unwrap();
    assert!(p.warp.is_none() && p.complete, "shown texel for texel, whole");
    let (off, inked) = against_render(&h, &p);
    assert!(inked > p.pixels.rgba().len() / 8 && off == 0, "{off} pixels differ from the tiles' drawing");
    // And from the whole's one list, which has every symbol the tiles' lists have a few of, drawn on the same pixels: the same bytes.
    let of_whole = tiled_drawing(&h, &p, |scene, part| {
        let side = fantasymapcraft_ui_egui::canvas::TILE;
        fantasymapcraft_ui_egui::canvas::draw_part(scene, h.state().rough_canvas(), p.area, part, side, side).unwrap()
    });
    let unlike = p.pixels.rgba().chunks(4).zip(of_whole.chunks(4)).filter(|(a, b)| a != b).count();
    assert_eq!(unlike, 0, "pixels that follow from where a tile's list ends");
    // And from the whole drawn at once, as an export draws it: on the land to two levels. In the sea and on the paper many layers lie on
    // each other and round apart from tile to tile (`render`'s `layers_that_share_an_edge_add_up_their_rounding`): a few pixels there may
    // be further off, by at most a level for each layer with an edge in them.
    let s = h.state().session();
    let (Some(map), view) = s.view() else { panic!("no map") };
    let (scene, rough) = (scene_of(s, map, view), h.state().rough_canvas());
    let (w, q) = (p.pixels.width() as usize, (p.area.max().x - p.area.min().x) / i64::from(p.pixels.width()));
    let whole = fantasymapcraft_ui_egui::canvas::draw(scene, rough, p.area, p.pixels.width(), p.pixels.height()).unwrap().0;
    let list = fantasymapcraft_ui_egui::canvas::list_of(scene, rough, p.area, fantasymapcraft_base::Quanta(q)).unwrap();
    let corner = |i: usize| fantasymapcraft_geom::GridPoint::new(p.area.min().x + (i % w) as i64 * q, p.area.min().y + (i / w) as i64 * q);
    let on_land = |i: usize| [corner(i).x, corner(i).y].iter().all(|c| c.abs() < 890 * 1024);
    let wrong = |shown: &[u8]| -> Vec<String> {
        let off = |(a, b): (&[u8], &[u8])| a.iter().zip(b).map(|(x, y)| usize::from(x.abs_diff(*y))).max().unwrap_or(0);
        let far: Vec<_> = shown.chunks(4).zip(whole.rgba().chunks(4)).map(off).enumerate().filter(|(_, off)| *off > 2).collect();
        let mut wrong: Vec<String> = far.iter().filter(|(i, _)| on_land(*i)).map(|(i, off)| format!("{off} levels on the land at {:?}", corner(*i))).collect();
        let rounded: Vec<_> = far.iter().filter(|(i, _)| !on_land(*i)).collect();
        if rounded.len() > ROUNDED_APART {
            wrong.push(format!("{} pixels off in the sea and on the paper", rounded.len()));
        }
        for (i, off) in rounded.iter().take(ROUNDED_APART) {
            let layers = layers_with_an_edge(&list, corner(*i), q);
            if *off > layers {
                wrong.push(format!("{off} levels at {:?}, where {layers} layers have an edge", corner(*i)));
            }
        }
        wrong
    };
    assert_eq!(wrong(p.pixels.rgba()), Vec::<String>::new());
    // One pixel off by a level more than may be rounding is told: in the sea, on the paper at its worn edge, and on the land.
    let opaque = |i: usize| whole.rgba().get(i * 4 + 3) == Some(&255);
    let sea =
        |i: usize| !on_land(i) && opaque(i) && corner(i).x.abs() < 940 * 1024 && corner(i).y.abs() < 800 * 1024 && layers_with_an_edge(&list, corner(i), q) < 3;
    let worn = |i: usize| i > w && opaque(i) && !opaque(i - w) && !on_land(i);
    let ground = |i: usize| on_land(i) && layers_with_an_edge(&list, corner(i), q) == 0;
    let find = |is: &dyn Fn(usize) -> bool| (0..whole.rgba().len() / 4).find(|i| is(*i)).unwrap();
    for (on, i) in [("sea", find(&sea)), ("paper", find(&worn)), ("land", find(&ground))] {
        let by = if on_land(i) { 3 } else { layers_with_an_edge(&list, corner(i), q).max(2) as u8 + 1 };
        let mut planted = p.pixels.rgba().to_vec();
        planted[i * 4] = whole.rgba()[i * 4].checked_sub(by).unwrap();
        assert_eq!(wrong(&planted).len(), 1, "{by} levels on the {on} at {:?}: {:?}", corner(i), wrong(&planted));
    }
}

/// The most pixels of a picture that may be further off than two levels where many layers lie on each other: one is, three levels off, on
/// about one map in fifteen.
const ROUNDED_APART: usize = 5;

/// How many of what `list` draws in the pixel `side` quanta wide at `corner` have an edge there, their own or that of a clip round them:
/// what may round otherwise where the picture begins at another column, by a level each. A symbol counts for each of its parts.
fn layers_with_an_edge(list: &fantasymapcraft_derive::DisplayList, corner: fantasymapcraft_geom::GridPoint, side: i64) -> usize {
    use fantasymapcraft_derive::{Item, PathStyle, SymbolDef};
    use fantasymapcraft_geom::{GridPoint, MultiPolygon};
    let (lo, hi) = ([corner.x as f64, corner.y as f64], [(corner.x + side) as f64, (corner.y + side) as f64]);
    // How far segment `a` to `b` stays from the pixel's middle.
    let mid = [(lo[0] + hi[0]) / 2.0, (lo[1] + hi[1]) / 2.0];
    let away = |a: GridPoint, b: GridPoint| {
        let (d, o) = ([(b.x - a.x) as f64, (b.y - a.y) as f64], [mid[0] - a.x as f64, mid[1] - a.y as f64]);
        let long = d[0] * d[0] + d[1] * d[1];
        let t = if long > 0.0 { ((o[0] * d[0] + o[1] * d[1]) / long).clamp(0.0, 1.0) } else { 0.0 };
        let off = [o[0] - t * d[0], o[1] - t * d[1]];
        (off[0] * off[0] + off[1] * off[1]).sqrt()
    };
    let half_across = side as f64 * std::f64::consts::FRAC_1_SQRT_2;
    let nearest = |g: &MultiPolygon| g.rings().flat_map(|r| r.edges()).map(|(a, b)| away(a, b)).fold(f64::INFINITY, f64::min);
    // Whether an area has an edge in the pixel, and whether it covers any of it.
    let area = |g: &MultiPolygon| {
        let mut winding = 0;
        for (a, b) in g.rings().flat_map(|r| r.edges()) {
            if (a.y as f64 > mid[1]) != (b.y as f64 > mid[1]) {
                let x = a.x as f64 + (mid[1] - a.y as f64) / (b.y - a.y) as f64 * (b.x - a.x) as f64;
                winding += if x > mid[0] { if b.y > a.y { 1 } else { -1 } } else { 0 };
            }
        }
        let edge = nearest(g) <= half_across;
        (edge, edge || winding != 0)
    };
    let mut layers = 0;
    let mut stack: Vec<(&[Item], bool)> = vec![(list.items(), false)];
    while let Some((items, clipped)) = stack.pop() {
        for item in items {
            let (edge, covers, parts) = match item {
                Item::Group { clip, items, .. } => {
                    let (edge, covers) = clip.and_then(|c| list.defs().clip(c)).map_or((false, true), |c| area(c));
                    if covers {
                        stack.push((items, clipped || edge));
                    }
                    continue;
                }
                Item::Path { geom, style: PathStyle::Fill, .. } => {
                    let (edge, covers) = area(geom);
                    (edge, covers, 1)
                }
                Item::Path { geom, style: PathStyle::Stroke { width }, .. } => {
                    let from = nearest(geom) - width.0 as f64 / 2.0;
                    (from.abs() <= half_across, from <= half_across, 1)
                }
                Item::Path { geom, .. } => (true, nearest(geom) <= 2.0 * side as f64, 1),
                Item::Glyphs { run } => {
                    let (edge, covers) = area(run.ink());
                    (edge, covers, 1)
                }
                Item::Instance { symbol, xform, .. } => {
                    let Some(def) = list.defs().symbol(*symbol) else { continue };
                    let size = def.size();
                    let at = [(0, 0), (size.x, 0), (size.x, size.y), (0, size.y)].map(|(x, y)| xform.apply(x as f64, y as f64));
                    let within = |k: usize| {
                        let of = |p: &[f64; 2]| p[k];
                        at.iter().map(of).fold(f64::INFINITY, f64::min) <= hi[k] && at.iter().map(of).fold(f64::NEG_INFINITY, f64::max) >= lo[k]
                    };
                    let parts = if let SymbolDef::Art(s) = def { s.parts().len() } else { 1 };
                    (true, within(0) && within(1), parts)
                }
            };
            if covers && (edge || clipped) {
                layers += parts;
            }
        }
    }
    layers
}

/// D135, §4 of the V4 brief: the atlas has only the slots the memory left holds; a tile on screen
/// it cannot take is left empty (never another tile's pixels), and the status line says the canvas
/// reached its memory limit.
#[test]
fn gpu_a_tile_the_atlas_cannot_take_is_left_empty_and_said() {
    let Some(device) = gpu("gpu_a_tile_the_atlas_cannot_take_is_left_empty_and_said") else { return };
    let mut m = Machine::new();
    m.gpu = Some(device);
    // Room for the map, the target (1280 × 794 points, five bytes a pixel with the mask) and a few
    // tiles, fewer than the screen shows.
    m.memory = fantasymapcraft_engine::MemoryLimits { budget: beside_packs(6 << 20), history_cap: 1 << 20, ..Default::default() };
    let mut h = m.editor();
    new_world(&mut h);
    // Land without its coast treatment, which so small a budget has no room for.
    without_coast_table(&m, &mut h);
    set_paper(&mut h);
    fill_triangle_by_clicks(&mut h);
    until_committed(&mut h);
    for _ in 0..2 {
        press(&mut h, CMD, Key::Equals);
    }
    // A tile with no room is never counted as drawn (#531): the canvas settles short of it.
    let left = until_settled(&mut h);
    assert!(left.as_deref().is_some_and(|l| l.contains("no room")), "the tiles left out are said: {left:?}");
    assert!(h.state().canvas_drawn().is_err(), "a canvas with tiles left out is not drawn");
    assert!(h.state().canvas_route().is_gpu(), "{:?}", h.state().canvas_route());
    let slots = h.state().canvas_atlas_slots();
    assert!(slots > 0, "the atlas is sized from what the budget leaves: {slots} slots");
    assert_eq!(h.state().canvas_tiles(), slots, "every slot is taken");
    assert!(h.query_by_label_contains("Part of the map is not drawn").is_some(), "the status line says so");
    // Held to its tiles' own drawings, as the canvas draws them (see `against_render`).
    let p = h.state().canvas_picture().unwrap().unwrap();
    let want = tiled_drawing(&h, &p, |scene, area| {
        let side = fantasymapcraft_ui_egui::canvas::TILE;
        fantasymapcraft_ui_egui::canvas::draw(scene, h.state().rough_canvas(), area, side, side).unwrap().0
    });
    let (mut empty, mut wrong) = (0, 0);
    for (a, b) in p.pixels.rgba().chunks(4).zip(want.chunks(4)) {
        if a == [0, 0, 0, 0] {
            empty += usize::from(b[3] > 0);
        } else if a.iter().zip(b).any(|(x, y)| x.abs_diff(*y) > 1) {
            wrong += 1;
        }
    }
    assert!(empty > 0, "a tile the atlas could not take is left empty");
    assert_eq!(wrong, 0, "what is drawn is the map where it lies");
    let memory = h.state().session().memory();
    assert!(memory.held() <= m.memory.budget, "the atlas and target stay within the budget: {memory:?}");
    // Every frame of a resize too, the window dragged a frame at a time: the target and paper mask
    // of the size before, let go then, are not held beside the new ones (on the Windows box's
    // adapter the compositor's old masks stayed charged as retired, past the budget).
    for frame in 0..8 {
        h.set_size(if frame % 2 == 0 { Vec2::new(1400.0, 900.0) } else { Vec2::new(1280.0, 820.0) });
        h.step();
        let memory = h.state().session().memory();
        assert!(memory.held() <= m.memory.budget, "frame {frame} of a resize stays within the budget: {memory:?}");
    }
    assert!(h.state().canvas_route().is_gpu(), "{:?}", h.state().canvas_route());
}

/// `render`'s drawing of what a GPU canvas picture holds, and how many of its pixels differ by
/// more than 1 per channel and how many are inked. The drawing is made as the canvas makes its
/// tiles: each [`TILE`](fantasymapcraft_ui_egui::canvas::TILE)-pixel square of the picture's pixel
/// grid (corners at multiples of `TILE · q` quanta, `q` quanta a pixel) drawn on its own and put at
/// its pixel. Two areas drawn on the same pixel grid are not the same bytes where they overlap:
/// each clips its geometry to its own guard box, and vello_cpu sums coverage along a row from its
/// own left edge (`render`'s raster docs), so an anti-aliased edge can round a step apart, and up
/// to 2 per channel where the sheet's layers stack (#326). So the picture is held to its tiles'
/// own drawings, which it shows texel for texel.
fn against_render(h: &Harness<'_, Editor>, p: &fantasymapcraft_ui_egui::canvas::Shown) -> (usize, usize) {
    against_drawing(h, p, |scene, area| {
        fantasymapcraft_ui_egui::canvas::draw(
            scene,
            h.state().rough_canvas(),
            area,
            fantasymapcraft_ui_egui::canvas::TILE,
            fantasymapcraft_ui_egui::canvas::TILE,
        )
        .unwrap()
        .0
    })
}

/// [`against_render`] with each tile drawn by `draw` (a scene and the tile's area).
fn against_drawing(
    h: &Harness<'_, Editor>,
    p: &fantasymapcraft_ui_egui::canvas::Shown,
    draw: impl Fn(fantasymapcraft_ui_egui::canvas::Scene<'_>, fantasymapcraft_geom::GridRect) -> fantasymapcraft_derive::Pixels,
) -> (usize, usize) {
    let want = tiled_drawing(h, p, draw);
    let (mut off, mut inked) = (0, 0);
    for (a, b) in p.pixels.rgba().chunks(4).zip(want.chunks(4)) {
        off += usize::from(a.iter().zip(b).any(|(x, y)| x.abs_diff(*y) > 1));
        inked += usize::from(b[3] > 0);
    }
    (off, inked)
}

/// The pixels of `p` that `counts` and that differ from `want` by more than 1 in a channel: where each is in its tile,
/// what is shown and what was wanted. So that one that comes now and then says which it was (#532, #583).
fn unlike(p: &fantasymapcraft_ui_egui::canvas::Shown, want: &[u8], counts: impl Fn(&[u8]) -> bool) -> Vec<String> {
    use fantasymapcraft_ui_egui::canvas::TILE;
    let w = p.pixels.width() as usize;
    let q = (p.area.max().x - p.area.min().x) / i64::from(p.pixels.width());
    let (ox, oy) = (p.area.min().x / q, p.area.min().y / q);
    let side = i64::from(TILE);
    let pairs = p.pixels.rgba().chunks(4).zip(want.chunks(4)).enumerate();
    let wrong = pairs.filter(|(_, (a, b))| counts(a) && a.iter().zip(*b).any(|(x, y)| x.abs_diff(*y) > 1));
    let said = wrong.map(|(i, (a, b))| {
        let (x, y) = (ox + (i % w) as i64, oy + (i / w) as i64);
        let (tile, at) = ([x.div_euclid(side), y.div_euclid(side)], [x.rem_euclid(side), y.rem_euclid(side)]);
        format!("tile {tile:?} at {at:?}: {a:?}, not {b:?}")
    });
    said.collect()
}

/// What a GPU canvas picture should hold, drawn as the canvas draws its tiles (see
/// [`against_render`]): its RGBA bytes, each tile drawn by `draw`.
fn tiled_drawing(
    h: &Harness<'_, Editor>,
    p: &fantasymapcraft_ui_egui::canvas::Shown,
    draw: impl Fn(fantasymapcraft_ui_egui::canvas::Scene<'_>, fantasymapcraft_geom::GridRect) -> fantasymapcraft_derive::Pixels,
) -> Vec<u8> {
    use fantasymapcraft_geom::{GridPoint, GridRect};
    use fantasymapcraft_ui_egui::canvas::TILE;
    let s = h.state().session();
    let (Some(map), view) = s.view() else { panic!("no map") };
    let (w, ht) = (i64::from(p.pixels.width()), i64::from(p.pixels.height()));
    let (min, max) = (p.area.min(), p.area.max());
    let q = (max.x - min.x) / w;
    let (ox, oy) = (min.x / q, min.y / q);
    assert!(q > 0 && [ox * q, oy * q, (ox + w) * q, (oy + ht) * q] == [min.x, min.y, max.x, max.y], "the picture's area is on its pixel grid");
    let side = i64::from(TILE);
    let mut want = vec![0u8; p.pixels.rgba().len()];
    for ty in oy.div_euclid(side)..=(oy + ht - 1).div_euclid(side) {
        for tx in ox.div_euclid(side)..=(ox + w - 1).div_euclid(side) {
            let corner = |c: i64| c * side * q;
            let area = GridRect::new(GridPoint::new(corner(tx), corner(ty)), GridPoint::new(corner(tx + 1), corner(ty + 1)));
            let tile = draw(scene_of(s, map, view), area);
            // The tile's columns inside the picture, and its rows.
            let (x0, x1) = ((ox - tx * side).max(0), (ox + w - tx * side).min(side));
            for (y, row) in (0..side).zip(tile.rgba().chunks(TILE as usize * 4)) {
                let py = ty * side + y - oy;
                if (0..ht).contains(&py) {
                    let at = ((py * w + tx * side + x0 - ox) * 4) as usize;
                    want[at..at + ((x1 - x0) * 4) as usize].copy_from_slice(&row[(x0 * 4) as usize..(x1 * 4) as usize]);
                }
            }
        }
    }
    want
}

/// Review round 1, finding 1: a wheel or touchpad zoom changes the GPU canvas's grid every frame
/// (a ×1.1 step changes the quanta per pixel), so no tile of the new grid is held at first. The
/// canvas keeps its last complete picture, warped to the view, until the new grid's tiles are all
/// drawn, as the CPU path keeps a stale tile on screen until its replacement is ready: no frame
/// shows a hole where the map is, and the warp puts every map point where egui's overlays do.
/// Then the new grid is shown texel for texel.
#[test]
fn gpu_a_wheel_zoom_keeps_the_last_picture_on_screen_until_the_new_one_is_drawn() {
    let Some(device) = gpu("gpu_a_wheel_zoom_keeps_the_last_picture_on_screen_until_the_new_one_is_drawn") else { return };
    let mut m = Machine::new();
    m.gpu = Some(device);
    m.pixels_per_point = 1.25;
    let mut h = m.editor();
    new_world(&mut h);
    set_paper(&mut h);
    fill_triangle_by_clicks(&mut h);
    until_committed(&mut h);
    until_drawn(&mut h);
    let at = h.state().screen_of([100.0, 50.0]);
    h.event(Event::PointerMoved(at));
    h.step();
    let mut warped = 0;
    for frame in 0..8 {
        if frame < 6 {
            let delta = Vec2::new(0.0, if frame % 2 == 0 { 1.0 } else { 2.0 });
            h.event(Event::MouseWheel {
                unit: egui::MouseWheelUnit::Line,
                delta,
                phase: egui::TouchPhase::Move,
                modifiers: Modifiers::NONE,
                source: egui::MouseWheelSource::Unknown,
            });
        }
        h.step();
        let p = h.state().canvas_picture().expect("the GPU canvas shows a picture").unwrap();
        assert!(p.complete, "frame {frame}: a picture with every tile of its view is shown");
        let (off, inked) = against_render(&h, &p);
        assert!(off == 0 && inked > 0, "frame {frame}: the picture shown is the map, whole ({off} pixels off)");
        if let Some([s, x, y]) = p.warp {
            warped += 1;
            // Where egui puts a map point, the warp shows the picture's texel of that point.
            let q = (p.area.max().x - p.area.min().x) as f64 / f64::from(p.pixels.width());
            let corner = [(p.corner.x * 1.25).round(), (p.corner.y * 1.25).round()];
            for point in [[0.0, 0.0], [-250.0, 120.0], [300.0, -200.0]] {
                let screen = h.state().screen_of(point) * 1.25;
                let quanta = [point[0] * 1024.0, point[1] * 1024.0];
                let want = [(quanta[0] - p.area.min().x as f64) / q, (quanta[1] - p.area.min().y as f64) / q];
                let got = [f64::from((screen.x - corner[0]) * s + x) + 0.5, f64::from((screen.y - corner[1]) * s + y) + 0.5];
                assert!(
                    (got[0] - want[0]).abs() < 0.05 && (got[1] - want[1]).abs() < 0.05,
                    "frame {frame}: the warp shows {point:?} at {got:?}, the picture holds it at {want:?}"
                );
            }
        }
    }
    assert!(warped > 0, "the wheel zoom showed the last picture warped while the new tiles were drawn");
    until_drawn(&mut h);
    let p = h.state().canvas_picture().unwrap().unwrap();
    assert!(p.warp.is_none() && p.complete, "once drawn, the new grid is shown texel for texel");
    assert_eq!(against_render(&h, &p).0, 0, "and it is the map");
}

/// Review round 1, finding 1: the paint callback shows a picture texel for texel without a warp,
/// and with one, the target texel `rel · s + shift` at each canvas pixel centre `rel`, bilinear
/// between texels, nothing outside the target.
#[test]
fn gpu_the_paint_callback_warps_an_older_picture_to_the_view() {
    use egui_wgpu::{CallbackResources, CallbackTrait, ScreenDescriptor};
    use fantasymapcraft_ui_egui::canvas::present::{CanvasCallback, Presenter};
    let Some(gpu) = gpu("gpu_the_paint_callback_warps_an_older_picture_to_the_view") else { return };
    // A 64 × 48 target with a gradient: red = 4·x, green = 4·y.
    let (tw, th) = (64_u32, 48_u32);
    let texture = gpu.device().create_texture(&wgpu::TextureDescriptor {
        label: None,
        size: wgpu::Extent3d { width: tw, height: th, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    let bytes: Vec<u8> = (0..th).flat_map(|y| (0..tw).flat_map(move |x| [(4 * x) as u8, (4 * y) as u8, 0, 255])).collect();
    gpu.queue().write_texture(
        wgpu::TexelCopyTextureInfo { texture: &texture, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
        &bytes,
        wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(tw * 4), rows_per_image: Some(th) },
        wgpu::Extent3d { width: tw, height: th, depth_or_array_layers: 1 },
    );
    let target = fantasymapcraft_gpu::CanvasTarget::new(texture).unwrap();
    let (sw, sh) = (96_u32, 80_u32);
    let rect = egui::Rect::from_min_size(egui::pos2(5.0, 7.0), egui::vec2(80.0, 60.0));
    let draw = |warp: Option<[f32; 3]>| {
        let screen = fantasymapcraft_gpu::target_texture(&gpu, sw, sh, wgpu::TextureFormat::Rgba8Unorm).unwrap();
        let mut resources = CallbackResources::default();
        let mut presenter = Presenter::new(gpu.device(), wgpu::TextureFormat::Rgba8Unorm);
        presenter.show(gpu.device(), &target);
        resources.insert(presenter);
        let callback = CanvasCallback { rect, warp };
        let mut encoder = gpu.device().create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        callback.prepare(gpu.device(), gpu.queue(), &ScreenDescriptor { size_in_pixels: [sw, sh], pixels_per_point: 1.0 }, &mut encoder, &mut resources);
        let view = screen.texture().create_view(&wgpu::TextureViewDescriptor::default());
        let mut pass = encoder
            .begin_render_pass(&wgpu::RenderPassDescriptor {
                label: None,
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color { r: 0.0, g: 0.0, b: 1.0, a: 1.0 }), store: wgpu::StoreOp::Store },
                })],
                ..Default::default()
            })
            .forget_lifetime();
        callback.paint(egui::PaintCallbackInfo { viewport: rect, clip_rect: rect, pixels_per_point: 1.0, screen_size_px: [sw, sh] }, &mut pass, &resources);
        drop(pass);
        gpu.queue().submit([encoder.finish()]);
        fantasymapcraft_gpu::read_back(&gpu, screen.texture()).unwrap()
    };
    let px = |p: &fantasymapcraft_derive::Pixels, x: u32, y: u32| -> [u8; 4] { p.rgba()[((y * sw + x) * 4) as usize..][..4].try_into().unwrap() };
    let plain = draw(None);
    assert_eq!(px(&plain, 5 + 10, 7 + 20), [40, 80, 0, 255], "texel for texel");
    // Zoomed in twice, the picture's texel 30.25 at the canvas's left edge, so its right part lies
    // past the picture.
    let (s, shift) = (0.5_f32, [30.0_f32, 4.0_f32]);
    let warped = draw(Some([s, shift[0], shift[1]]));
    let (mut checked, mut outside) = (0, 0);
    for y in 7..67 {
        for x in 5..85 {
            let t = [(x - 5) as f32 + 0.5, (y - 7) as f32 + 0.5].map(|r| r * s);
            let t = [t[0] + shift[0], t[1] + shift[1]];
            let got = px(&warped, x, y);
            if t[0] >= 0.0 && t[1] >= 0.0 && t[0] <= (tw - 1) as f32 && t[1] <= (th - 1) as f32 {
                let want = [4.0 * t[0], 4.0 * t[1]];
                assert!((f32::from(got[0]) - want[0]).abs() <= 1.0 && (f32::from(got[1]) - want[1]).abs() <= 1.0, "({x}, {y}): {got:?} for texel {t:?}");
                checked += 1;
            } else if t[0] >= tw as f32 || t[1] >= th as f32 {
                assert_eq!(got, [0, 0, 255, 255], "({x}, {y}) lies past the picture and is left as it was");
                outside += 1;
            }
        }
    }
    assert!(checked > 2000 && outside > 0, "{checked} pixels checked, {outside} outside");
}

/// Review round 1, finding 2: when the canvas falls back to the CPU (here, a window wider than the
/// device draws), the paint callback lets go of the target, so it is freed, and the ledger no longer
/// counts it.
#[test]
fn gpu_falling_back_to_the_cpu_frees_the_target_the_paint_callback_held() {
    use fantasymapcraft_ui_egui::canvas::present::Presenter;
    let Some(device) = gpu("gpu_falling_back_to_the_cpu_frees_the_target_the_paint_callback_held") else { return };
    let renderer =
        Arc::new(egui::mutex::RwLock::new(egui_wgpu::Renderer::new(device.device(), wgpu::TextureFormat::Rgba8Unorm, egui_wgpu::RendererOptions::default())));
    let max = device.caps().max_texture_side();
    let mut m = Machine::new();
    m.gpu = Some(device);
    m.present = Some(Present { renderer: Arc::clone(&renderer), format: wgpu::TextureFormat::Rgba8Unorm });
    let mut h = m.editor();
    new_world(&mut h);
    until_drawn(&mut h);
    assert!(h.state().canvas_route().is_gpu());
    let shown = renderer.read().callback_resources.get::<Presenter>().and_then(Presenter::shown).expect("the paint callback shows the target");
    let target = u64::from(shown[0]) * u64::from(shown[1]) * 4;
    assert!(h.state().session().memory().surfaces >= target);

    h.set_size(Vec2::new(max as f32 + 400.0, 820.0));
    h.run_steps(4);
    assert!(matches!(h.state().canvas_route(), Route::Cpu(CpuWhy::TooLarge { .. })), "{:?}", h.state().canvas_route());
    assert_eq!(renderer.read().callback_resources.get::<Presenter>().and_then(Presenter::shown), None, "the paint callback let go of the target");
    let surfaces = h.state().session().memory().surfaces;
    assert!(surfaces < target, "the target is no longer counted: {surfaces} bytes of surfaces");
}

/// A window larger than the device's textures is drawn smaller than it is (egui-wgpu's `surface_fit`), so the map goes by egui's
/// points, as all that is drawn over it, though the canvas itself would fit (#323).
#[test]
fn gpu_a_map_in_a_window_too_large_for_the_device_lies_where_its_frame_does() {
    let Some(device) = gpu("gpu_a_map_in_a_window_too_large_for_the_device_lies_where_its_frame_does") else { return };
    let max = device.caps().max_texture_side();
    let mut m = Machine::new();
    m.gpu = Some(device);
    let mut h = m.editor();
    new_world(&mut h);
    assert!(h.state().canvas_route().is_gpu());
    h.set_size(Vec2::new(1280.0, max as f32 + 40.0));
    h.run_steps(4);
    assert!(canvas_rect(&h).height() < max as f32, "the canvas alone is not too large");
    assert!(matches!(h.state().canvas_route(), Route::Cpu(CpuWhy::WindowTooLarge { .. })), "{:?}", h.state().canvas_route());
    let name = h.get_by_role(egui::accesskit::Role::Canvas).accesskit_node().label().unwrap_or_default();
    assert!(name.contains("the window is 1280 × "), "and it is said: {name}");
    h.set_size(Vec2::new(1280.0, 820.0));
    h.run_steps(4);
    assert!(h.state().canvas_route().is_gpu(), "{:?}", h.state().canvas_route());
}

/// The owner's mouse recording (the conformance corpus, `testkit`): its land scenes' gestures, in
/// order (each the samples of one stroke and how they were drained per frame).
fn owner_gestures() -> Vec<fantasymapcraft_testkit::conformance::corpus::Gesture> {
    use fantasymapcraft_testkit::conformance::{self, corpus};
    let pack = fantasymapcraft_engine::looks::development_pack().unwrap();
    let recipes = conformance::recipes(&pack).unwrap();
    let bytes = include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/../testkit/testdata/conformance/owner-mouse-1.json"));
    let scenes = corpus::recording("owner-mouse-1.json", bytes, &recipes).unwrap();
    scenes.into_iter().filter(|s| s.targets == [corpus::Target::Land]).map(|s| s.gesture).collect()
}

/// What a step's checked frames give: the last one's picture and pixel grid origin, the most wet
/// contributions a frame had, and each frame's grid (quanta per pixel) and contributions.
type Checked = (fantasymapcraft_derive::Pixels, [i64; 2], usize, Vec<(u32, usize)>);

/// One frame of the GPU canvas as the harness measures it (B.3, `testkit::conformance::measure`):
/// its colour as drawn, over an opaque white page (the harness measures colour over the paper; this
/// map has none), and the land's coverage read from it, the land's fill over what lies beneath it
/// (`below`, the CPU's drawing of what is under the land layer in that frame's view), in the
/// channel where they differ most.
fn picture_of(rgba: &[u8], below: &[u8], land: [u8; 4], width: u32, height: u32) -> fantasymapcraft_testkit::conformance::measure::Picture {
    let mut measurable = 0;
    let coverage: Vec<u8> = rgba
        .chunks(4)
        .zip(below.chunks(4))
        .map(|(c, b)| {
            let k = (0..3).max_by_key(|&k| land[k].abs_diff(b[k])).unwrap_or(0);
            let span = f64::from(land[k]) - f64::from(b[k]);
            if span.abs() < 16.0 {
                return 0;
            }
            measurable += 1;
            ((f64::from(c[k]) - f64::from(b[k])) / span * 255.0).round().clamp(0.0, 255.0) as u8
        })
        .collect();
    // This checks the setup (the look's land against what is below it), not what was drawn: a
    // minority of pixels too close to measure is fine, but with a majority the comparison would
    // read zero coverage there whatever the strokes drew.
    assert!(!coverage.is_empty() && measurable >= coverage.len().div_ceil(2), "land and the colour below are too close to measure: use a paperless look");
    let over_page = rgba.chunks(4).flat_map(|c| [c[0], c[1], c[2]].map(|v| v.saturating_add(255 - c[3])).into_iter().chain([255])).collect();
    fantasymapcraft_testkit::conformance::measure::Picture { width, height, rgba: over_page, levels: vec![coverage] }
}

/// No adapter: a majority of pixels 12 units from land must refuse measurement.
#[test]
#[should_panic(expected = "land and the colour below are too close to measure: use a paperless look")]
fn picture_of_refuses_mostly_indistinguishable_land() {
    picture_of(&[112, 112, 112, 255].repeat(3), &[100, 100, 100, 255, 100, 100, 100, 255, 0, 0, 0, 255], [112, 112, 112, 255], 3, 1);
}

/// No adapter: measurable land retains coverage, even with an indistinguishable minority.
#[test]
fn picture_of_measures_contrasting_land() {
    let picture = picture_of(&[112, 112, 112, 255].repeat(3), &[0, 0, 0, 255, 0, 0, 0, 255, 100, 100, 100, 255], [112, 112, 112, 255], 3, 1);
    assert!(picture.levels[0][..2].iter().all(|&coverage| coverage > 0));
}

/// `wet` with the pixels where what lies beneath the land differs between its view and the dry one
/// (`below_wet`, `below`: the water line, a consequence that forms only once the stroke is dry,
/// B.3a) taken from `dry`: so they are not measured, and every other pixel is, as drawn.
fn without_the_water_line(
    mut wet: fantasymapcraft_testkit::conformance::measure::Picture,
    dry: &fantasymapcraft_testkit::conformance::measure::Picture,
    below_wet: &[u8],
    below: &[u8],
) -> fantasymapcraft_testkit::conformance::measure::Picture {
    for (i, (a, b)) in below_wet.chunks(4).zip(below.chunks(4)).enumerate() {
        if a != b {
            wet.rgba[i * 4..i * 4 + 4].copy_from_slice(&dry.rgba[i * 4..i * 4 + 4]);
            for (l, d) in wet.levels.iter_mut().zip(&dry.levels) {
                l[i] = d[i];
            }
        }
    }
    wet
}

/// Counts checked frames and wet frames while asserting each composited frame matches
/// `gpu::reference` within 1 per channel (32 on a wet outline) and is never simplified.
struct FrameChecks {
    frames: usize,
    wet_frames: usize,
}

impl FrameChecks {
    fn new() -> Self {
        Self { frames: 0, wet_frames: 0 }
    }

    /// Every frame composited since the last call (egui may run a frame in passes) checked against
    /// the reference of its frame: the last one's picture and origin, the most contributions a
    /// frame had, and each frame's grid and contributions.
    fn check(&mut self, h: &mut Harness<'_, Editor>, when: &str) -> Option<Checked> {
        assert_eq!(h.state().canvas_simplified(), None, "{when}: not simplified");
        let mut last = None;
        let mut each = Vec::new();
        for c in h.state_mut().canvas_frame_checks() {
            let c = c.unwrap();
            self.frames += 1;
            let wet = c.frame.runs().iter().map(|r| if let fantasymapcraft_gpu::Run::Target(t) = r { t.wet().len() } else { 0 }).sum::<usize>();
            self.wet_frames += usize::from(wet > 0);
            let (w, got, want) = (c.got.width() as usize, c.got.rgba(), c.reference.rgba());
            for (i, (g, r)) in got.chunks(4).zip(want.chunks(4)).enumerate() {
                // On a wet outline the GPU's `f32` depth may flip one of a pixel's eight samples.
                let slack = if c.crossed((i % w) as i64, (i / w) as i64) { 32 } else { 1 };
                assert!(g.iter().zip(r).all(|(x, y)| x.abs_diff(*y) <= slack), "{when}: pixel ({}, {}) is {g:?}, the reference's {r:?}", i % w, i / w);
            }
            let most = last.as_ref().map_or(0, |(_, _, m): &(_, _, usize)| *m).max(wet);
            each.push((c.q, wet));
            last = Some((c.got, c.origin, most));
        }
        last.map(|(p, o, m)| (p, o, m, each))
    }
}

/// How [`replay_owner_strokes`] checks painting frames and handles drying views.
struct ReplayConfig {
    /// Check pen-down, every eighth painting frame, and the last painting frame against
    /// `gpu::reference` (drying frames are always checked).
    check_while_painting: bool,
    /// Pan the view by a fractional amount while the second stroke dries (a view-change handoff).
    pan_while_drying: bool,
    /// The live coast on, its ink allowed for in the boundary bound ([`live_boundary_px`]).
    live_ink: bool,
    /// Each stored result handed to the frame this many frames after the one that took it
    /// (`Editor::set_engine_bulk_pace`); `None`: one frame, the deterministic default.
    bulk_pace: Option<u64>,
}

/// The most coverage, of 255, the live coast's ripple ink may read in open water on this
/// recording ([`ripple_ink`]) at a drying frame that differs from the dry one. It reads 6 or 7
/// there (the default World look's ripples, faint by design, over the paperless black ground);
/// 12, about one level in twenty, leaves room for the GPU's rounding of a faint ink from run to
/// run, and caps what [`live_boundary_px`] allows at about 0.604 px, under the 0.636 px of the
/// Sea stroke whose boundary is exempt. Ink that reads darker, or new ink drawn alike in open
/// water in both frames, is a change of the look or of what the canvas draws, to be looked at
/// here, not absorbed by a bound that rises with it.
const LIVE_INK_MAX: u8 = 12;

/// The largest coverage `picture_of` reads at a pixel the wet and dry frames draw alike, more than
/// two pixels from land at half coverage in either: a ripple in open water, not a land edge's
/// anti-aliasing. Ripples are drawn inside the land layer, and `picture_of` reads coverage over
/// what lies beneath that layer, so a ripple reads as faint land.
fn ripple_ink(wet: &fantasymapcraft_testkit::conformance::measure::Picture, dry: &fantasymapcraft_testkit::conformance::measure::Picture) -> u8 {
    let (w, h) = (wet.width as usize, wet.height as usize);
    let land = |x: usize, y: usize| wet.levels[0][y * w + x] >= 128 || dry.levels[0][y * w + x] >= 128;
    let mut ink = 0;
    for y in 0..h {
        for x in 0..w {
            let i = y * w + x;
            let (c, d) = (wet.levels[0][i], dry.levels[0][i]);
            if c == 0 || c != d || wet.rgba[i * 4..i * 4 + 4] != dry.rgba[i * 4..i * 4 + 4] {
                continue;
            }
            let near = (y.saturating_sub(2)..(y + 3).min(h)).any(|ny| (x.saturating_sub(2)..(x + 3).min(w)).any(|nx| land(nx, ny)));
            if !near {
                ink = ink.max(c);
            }
        }
    }
    ink
}

/// The boundary bound of a wet frame drawn over the live coast (R5 CO1b B2 step 5b), against the
/// dry frame, with the ripple ink's coverage `ink` (of 255, at most [`LIVE_INK_MAX`]):
/// [`BOUNDARY_PX`] and `δ / (1/2 − δ)` px, δ = `ink / 255` (about 0.058 px at 7, 0.104 at 12).
///
/// The live coast draws the new shore's ripples in the land layer beneath the wet stroke, as the
/// dry frame does, so ripple ink beneath a pixel of the wet capsule's anti-aliased edge reads as
/// up to δ more land there. The silhouette's half crossing on a cell edge lies at
/// `t = (v₀ − ½) / (v₀ − v₁)` between two pixel centres (v₀ ≥ ½ > v₁); raising v₁ by δ moves it by
/// `(v₀ − ½) δ / ((v₀ − v₁)(v₀ − v₁ − δ))`, at most `δ / (v₀ − v₁ − δ)`. The assumption: the
/// edge's anti-aliasing ramp spans no more than one pixel along that cell edge (coverage is the
/// pixel's area inside a straight edge, falling from 1 to 0 over a pixel), so two centres a pixel
/// apart on either side of the half crossing differ by at least ½, and the move is at most
/// `δ / (½ − δ)`. On a diagonal edge the ramp along an axis is wider (up to two pixels at 45°) and
/// the move could be up to about twice that; the frames here move 0.026 px against the 0.058
/// allowed. Raising v₀ moves the crossing the other way. The dry frame's own edge has the same
/// ink beneath it and is read the same way, so this allows for the reading, not for a capsule
/// placed differently.
///
/// [`BOUNDARY_PX`]: fantasymapcraft_testkit::conformance::measure::BOUNDARY_PX
fn live_boundary_px(ink: u8) -> f64 {
    let d = f64::from(ink) / 255.0;
    fantasymapcraft_testkit::conformance::measure::BOUNDARY_PX + d / (0.5 - d)
}

/// The editor state and counts left after [`replay_owner_strokes`] finishes the first three
/// recorded gestures (two Land strokes, then a Sea stroke).
struct Replayed {
    h: Harness<'static, Editor>,
    gestures: Vec<fantasymapcraft_testkit::conformance::corpus::Gesture>,
    checks: FrameChecks,
    measured: usize,
    /// Each stroke's drying.
    dried: Vec<Dried>,
}

/// How a replayed stroke dried: its drying steps that composited a frame, the drying frame (from
/// 0, the pan's press counted) after which it was committed, and the pan's release frame.
#[derive(Debug, Default)]
struct Dried {
    steps: Vec<DryingStep>,
    committed: Option<usize>,
    released: Option<usize>,
}

/// One drying step of a replayed stroke that composited a frame: whether its last frame was
/// measured against the dry frame (a handoff in the final view), and whether, measured, it differed
/// from the dry frame (the stroke still drawn wet there).
#[derive(Clone, Copy, Debug)]
struct DryingStep {
    step: usize,
    measured: bool,
    differs: bool,
}

/// One drying frame of a replayed stroke: the frame drawn, and `frame` noted in `dried` as the one
/// it was committed after if it is the first with nothing left pending.
fn drying_frame(h: &mut Harness<'_, Editor>, dried: &mut Dried, frame: &mut usize) {
    h.step();
    if dried.committed.is_none() && h.state().pending().is_empty() && h.state().session().pending().next().is_none() {
        dried.committed = Some(*frame);
    }
    *frame += 1;
}

/// Shared replay-and-measure loop for the GPU wet/dry pen-up recording tests: opens a World map,
/// runs `setup_background` (paper removed or hidden), draws a starting land triangle, replays the
/// first three gestures of [`owner_gestures`] (two Land strokes and one Sea stroke) by pointer on
/// the GPU canvas, checks every selected frame against `gpu::reference`, asserts the dry frame
/// equals CPU `render`, and measures every drying handoff against the dry frame with B.3.
fn replay_owner_strokes(device: Gpu, setup_background: impl FnOnce(&mut Harness<'_, Editor>), config: ReplayConfig) -> Replayed {
    use fantasymapcraft_testkit::conformance::measure::{self, BOUNDARY_PX, Rect, Tiles};
    let mut m = Machine::new();
    m.gpu = Some(device);
    m.size = Vec2::new(900.0, 640.0);
    let mut h = m.editor();
    new_world(&mut h);
    smooth_coasts(&mut h);
    setup_background(&mut h);
    fill_triangle_by_clicks(&mut h);
    until_committed(&mut h);
    // A stored result cannot race the pen-up frame (or its wet/dry measurement).
    // The paced lane waits for its due result even on a loaded machine.
    h.state_mut().set_engine_bulk_pace(Some(config.bulk_pace.unwrap_or(1)));
    h.state_mut().record_canvas_frames(true);
    until_drawn(&mut h);
    let look = h.state().session().look().cloned().unwrap();
    let fill = look.styles.get(&fantasymapcraft_pack::StyleKey::new("world.land").unwrap()).and_then(|s| s.fill).unwrap().0;
    let a = f64::from(fill[3]) / 255.0;
    let land = [0, 1, 2].map(|k| (f64::from(fill[k]) * a).round() as u8);
    let land = [land[0], land[1], land[2], fill[3]];

    let gestures = owner_gestures();
    let mut checks = FrameChecks::new();
    let mut measured = 0;
    let mut dried = Vec::new();

    for (n, (g, sea)) in gestures.iter().take(3).zip([false, false, true]).enumerate() {
        if sea {
            h.get_by_label_contains("Eraser, tool").click();
            h.run_steps(2);
        } else if h.state().brush().is_none() {
            press(&mut h, Modifiers::NONE, Key::B);
        }
        // The same hand movement on screen as recorded: positions over the recording's scale,
        // across the land's coast, so the Land strokes reach into the sea and the Sea stroke
        // takes land away.
        let b = g.bounds();
        let centre = h.state().screen_of([[-120.0, -300.0], [120.0, -300.0], [0.0, -300.0]][n]);
        let at = |s: &fantasymapcraft_base::Sample| {
            centre + Vec2::new(((s.x - (b[0] + b[2]) / 2.0) / s.scale) as f32, ((s.y - (b[1] + b[3]) / 2.0) / s.scale) as f32)
        };
        let first = at(&g.samples[0]);
        h.event(Event::PointerMoved(first));
        h.step();
        // The map beneath the stroke: what the wet frames draw under the land layer.
        let before = h.state().session().view().0.cloned().unwrap();
        h.state_mut().check_canvas_frames(config.check_while_painting);
        h.event(Event::PointerButton { pos: first, button: PointerButton::Primary, pressed: true, modifiers: Modifiers::NONE });
        h.step();
        if config.check_while_painting {
            checks.check(&mut h, &format!("stroke {n}, pen-down"));
        }
        // While painting, every eighth frame and the last (a check is slow on llvmpipe) when
        // painting checks are enabled; from pen-up on, every frame.
        let mut i = 1;
        for (k, &f) in g.frames.iter().enumerate() {
            for _ in 0..f {
                if let Some(s) = g.samples.get(i) {
                    h.event(Event::PointerMoved(at(s)));
                }
                i += 1;
            }
            if config.check_while_painting {
                h.state_mut().check_canvas_frames(k % 8 == 0 || k + 1 == g.frames.len());
            }
            h.step();
            if config.check_while_painting {
                checks.check(&mut h, &format!("stroke {n}, painting, frame {k}"));
            }
        }
        if !config.check_while_painting {
            let _ = h.state_mut().canvas_frame_checks();
        }
        h.state_mut().check_canvas_frames(true);
        let last = at(g.samples.last().unwrap());
        h.event(Event::PointerButton { pos: last, button: PointerButton::Primary, pressed: false, modifiers: Modifiers::NONE });
        // Drying: every frame until the stroke is committed and no tile shows it wet; when
        // `pan_while_drying` is set, the second stroke's view is moved by a fractional pan while
        // it dries (a view change).
        let mut drying: Vec<(fantasymapcraft_derive::Pixels, [i64; 2])> = Vec::new();
        let mut dried_now = Dried::default();
        let mut frame = 0;
        let clock = fantasymapcraft_platform::SystemClock::new();
        let deadline = fantasymapcraft_base::Clock::now(&clock) + DRAWN_WITHIN;
        for step in 0.. {
            assert!(fantasymapcraft_base::Clock::now(&clock) < deadline, "stroke {n}: still drying: {:?}", h.state().said());
            if config.pan_while_drying && n == 1 && step == 1 {
                let from = h.state().screen_of([300.0, 200.0]);
                h.event(Event::PointerMoved(from));
                h.event(Event::PointerButton { pos: from, button: PointerButton::Middle, pressed: true, modifiers: Modifiers::NONE });
                drying_frame(&mut h, &mut dried_now, &mut frame);
                h.event(Event::PointerMoved(from + Vec2::new(-23.3, 11.7)));
                h.event(Event::PointerButton { pos: from + Vec2::new(-23.3, 11.7), button: PointerButton::Middle, pressed: false, modifiers: Modifiers::NONE });
                dried_now.released = Some(frame);
            }
            drying_frame(&mut h, &mut dried_now, &mut frame);
            if let Some((p, origin, _, _)) = checks.check(&mut h, &format!("stroke {n}, drying, frame {step}")) {
                drying.push((p, origin));
                dried_now.steps.push(DryingStep { step, measured: false, differs: false });
            }
            if h.state().canvas_wet_strokes() == 0 && h.state().pending().is_empty() && h.state().session().pending().next().is_none() {
                break;
            }
        }
        until_drawn(&mut h);
        checks.check(&mut h, &format!("stroke {n}, drawn"));
        assert_eq!(h.state().canvas_wet_strokes(), 0, "stroke {n}: no stroke is left wet");
        assert_eq!(h.state().canvas_split_tiles(), 0, "stroke {n}: its tiles are whole again, without a view change");
        let p = h.state().canvas_picture().unwrap().unwrap();
        assert!(p.complete && p.warp.is_none());
        let (off, inked) = against_render(&h, &p);
        assert!(off == 0 && inked > 0, "stroke {n}: the final frame is the committed map's CPU drawing ({off} pixels off)");
        // B.3 against the dry frame, at each handoff while the stroke dried.
        let s = h.state().session();
        let (Some(map), view) = s.view() else { panic!("no map") };
        let (w, hgt) = (p.pixels.width(), p.pixels.height());
        let below_of = |map: &fantasymapcraft_doc::Map| {
            let layer = fantasymapcraft_ui_egui::canvas::LandLayer::of(map, None).unwrap();
            let (split, _) = fantasymapcraft_ui_egui::canvas::draw_split(scene_of(s, map, view), p.area, [w, hgt], &layer).unwrap();
            split.below.map(|b| b.rgba().to_vec()).unwrap_or_else(|| vec![0; (w * hgt * 4) as usize])
        };
        let (below, below_wet) = (below_of(map), below_of(&before));
        let dry = picture_of(p.pixels.rgba(), &below, land, w, hgt);
        assert!(dry.levels[0].iter().any(|&c| c > 0), "stroke {n}: land coverage is visible over the background");
        let q = (p.area.max().x - p.area.min().x) / i64::from(w);
        let tiles = Tiles { anchor: [p.area.min().x / q, p.area.min().y / q] };
        let mut last: Option<&[u8]> = None;
        for (k, (wet, origin)) in drying.iter().enumerate() {
            // Each picture of the final view that changed (a handoff) against the dry frame.
            if (wet.width(), wet.height()) != (w, hgt) || *origin != tiles.anchor || last == Some(wet.rgba()) {
                continue;
            }
            last = Some(wet.rgba());
            // The frame as drawn, but where the water line differs between the map beneath the stroke
            // and the map after it. A frame with the stroke wet is read over the map beneath it.
            let beneath = if k == 0 { &below_wet } else { &below };
            let picture = without_the_water_line(picture_of(wet.rgba(), beneath, land, w, hgt), &dry, &below_wet, &below);
            let m = measure::measure(&picture, &dry, Rect::whole(w, hgt), tiles);
            // A frame drawn as the dry one needs no allowance (and reads the dry frame's ink only).
            let differs = picture.rgba != dry.rgba || picture.levels != dry.levels;
            let bound = if config.live_ink && differs {
                let ink = ripple_ink(&picture, &dry);
                assert!(ink <= LIVE_INK_MAX, "stroke {n}, drying frame {k}: the ripple ink reads {ink}/255 in open water, past {LIVE_INK_MAX}");
                live_boundary_px(ink)
            } else {
                BOUNDARY_PX
            };
            measured += 1;
            if let Some(s) = dried_now.steps.get_mut(k) {
                (s.measured, s.differs) = (true, differs);
            }
            // A Sea stroke's capsules erase a little more than its dry body, which is flattened
            // inside them by the stroke's tolerance: on this recording its boundary is 0.81 px
            // from the dry one, past P1-G4's half pixel (the PR's finding); every other clause holds,
            // and the boundary within a pixel.
            let failures: Vec<_> = m.failures(bound).into_iter().filter(|f| !sea || *f != measure::Criterion::Boundary).collect();
            assert!(
                failures.is_empty() && m.boundary() < 1.0,
                "stroke {n}, drying frame {k}: B.3 fails against the dry frame (boundary bound {bound:.3} px): {failures:?} ({m:?})"
            );
        }
        dried.push(dried_now);
    }

    Replayed { h, gestures, checks, measured, dried }
}

/// E1.7, as the V4 brief's §7 words it (decision C5): strokes of the owner's mouse recording
/// replayed through the editor by pointer on a stepped clock (two Land strokes, then a Sea stroke
/// over them), on the GPU canvas, without paper (so the land's coverage is the picture's alpha, and
/// a stroke missing or doubled shows plainly):
///
/// - every frame composited, from pen-down through drying to the commit (each handoff the harness
///   names: a tile drying, the seal, the commit, a view change), the target read back equals
///   `gpu::reference` of the frame the editor built within 1 per channel (32, one of a pixel's
///   eight samples, on a pixel a wet stroke's outline crosses, for the GPU's `f32` depth), and no
///   frame is simplified;
/// - each frame after the pen is lifted, until the stroke is dry and committed, passes B.3's
///   measures at P1-G4's numbers against the dry frame (the committed map, drawn on the CPU): a
///   stroke drawn wet and dry at once, missing for a frame, or a contribution lost or doubled would
///   show there. A wet frame drawn over the live coast's ripples is read with their ink's
///   allowance ([`live_boundary_px`], the ink at most [`LIVE_INK_MAX`]), as in
///   `gpu_pen_up_wet_frame_matches_the_dry_frame_without_paper` (D202, #552): a stored result a
///   frame late leaves the second stroke wet on the pan's frame, over that ink;
/// - the final frame equals the committed map's CPU tiles within 1 per channel, and no stroke is
///   left wet.
///
/// Short strokes: hold the lanes before stroke 1 seals through stroke 2's press in the same
/// frame: its stored result must still be absent, so both contribute wet ink. At stroke 2's
/// lift, release and pace bulk results: stroke 1 must finish and stroke 2's batch be taken
/// before stroke 3 opens on the next step. Keep stroke 3 open until stroke 2's result arrives
/// and commits while its tiles still draw wet ink beside stroke 3. Hold stroke 3's
/// result through its lift-and-zoom frame so a wet contribution really crosses the grid change.
#[test]
fn gpu_a_replayed_recording_composes_the_frames_the_harness_composes() {
    let Some(device) = gpu("gpu_a_replayed_recording_composes_the_frames_the_harness_composes") else { return };
    let Replayed { mut h, gestures, mut checks, measured, .. } =
        replay_owner_strokes(device, paperless, ReplayConfig { check_while_painting: true, pan_while_drying: true, live_ink: true, bulk_pace: None });

    // Then three short Land strokes, with the result handoffs controlled: the second pressed in the
    // frame that lifts the first (both wet at once, the first still evaluating), the third the frame
    // after the second is lifted (the second commits while the third is open), and the view zoomed
    // while the third dries. Every frame composited is checked against its reference.
    if h.state().brush() != Some(fantasymapcraft_ui_egui::canvas::brush::Brush::Land) {
        press(&mut h, Modifiers::NONE, Key::B);
    }
    // The keyboard elsewhere (F6 to the tabs), so Cmd+= zooms about the view's centre, where the
    // strokes are, not about the keyboard cursor (V4d); the strokes are painted by pointer.
    if canvas_focused(&h) {
        press(&mut h, Modifiers::NONE, Key::F6);
    }
    assert!(!canvas_focused(&h));
    // Zoomed in, every tile on screen shows the map: a commit makes more of them stale than a
    // frame draws, so a committed stroke stays wet for a few frames.
    press(&mut h, CMD, Key::Equals);
    until_drawn(&mut h);
    checks.check(&mut h, "zoomed in");
    // No paced batch may wait on a lane we deliberately hold.
    h.state_mut().set_engine_bulk_pace(None);
    let hold = h.state().engine_lane_hold();
    hold.store(true, Ordering::SeqCst);
    let (mut two_wet, mut committed_while_open, mut warped) = (false, false, false);
    let mut grid = 0;
    let mut observe = |h: &mut Harness<'_, Editor>, when: &str, third_open: bool| {
        let (contributions, each) = checks.check(h, when).map_or((0, Vec::new()), |(_, _, most, each)| (most, each));
        // A frame of a new grid (the zoom) with a stroke still wet: it dried through the zoom.
        warped |= each.iter().any(|(q, wet)| grid != 0 && *q != grid && *wet > 0);
        if let Some((q, _)) = each.last().filter(|_| grid == 0 || !when.contains("zoom")) {
            grid = *q;
        }
        let pending: Vec<_> = h.state().session().pending().map(|(_, s)| s).collect();
        two_wet |= contributions >= 2;
        // A frame with two strokes wet, and only the open one pending after it: the other
        // committed while the open one was drawn (a stroke cannot be cancelled here).
        committed_while_open |= third_open && contributions >= 2 && pending == [fantasymapcraft_engine::TxState::Open];
        committed_while_open
    };
    let screen = |h: &Harness<'_, Editor>, g: &fantasymapcraft_testkit::conformance::corpus::Gesture, centre: [f64; 2]| -> Vec<Pos2> {
        let b = g.bounds();
        let c = h.state().screen_of(centre);
        g.samples.iter().map(|s| c + Vec2::new(((s.x - (b[0] + b[2]) / 2.0) / s.scale) as f32, ((s.y - (b[1] + b[3]) / 2.0) / s.scale) as f32)).collect()
    };
    let up = |h: &mut Harness<'_, Editor>, at: Pos2| {
        h.event(Event::PointerButton { pos: at, button: PointerButton::Primary, pressed: false, modifiers: Modifiers::NONE })
    };
    let down = |h: &mut Harness<'_, Editor>, at: Pos2| {
        h.event(Event::PointerMoved(at));
        h.event(Event::PointerButton { pos: at, button: PointerButton::Primary, pressed: true, modifiers: Modifiers::NONE });
    };
    let only_open = |h: &Harness<'_, Editor>| h.state().session().pending().map(|(_, s)| s).collect::<Vec<_>>() == [fantasymapcraft_engine::TxState::Open];
    let mut lifted: Option<Pos2> = None;
    for (n, (g, centre)) in gestures[3..6].iter().zip([[-120.0, -320.0], [120.0, -320.0], [0.0, -360.0]]).enumerate() {
        let pts = screen(&h, g, centre);
        // Twelve frames of each gesture, its samples drained as recorded.
        let mut frames_of = g.frames.iter().take(12).scan(1usize, |i, &f| {
            let from = *i;
            *i += f as usize;
            Some(from..*i)
        });
        if n == 2 {
            // Let the pen-up gap dispatch stored work; its paced result waits for the worker.
            hold.store(false, Ordering::SeqCst);
            h.state_mut().set_engine_bulk_pace(Some(1));
            h.step();
            observe(&mut h, "after the second stroke", false);
        }
        if let Some(at) = lifted.take() {
            up(&mut h, at);
        }
        down(&mut h, pts[0]);
        h.step();
        observe(&mut h, &format!("short stroke {n}, pen-down"), n == 2);
        if n == 2 {
            assert!(!only_open(&h), "the second stroke has not committed before the third opens");
            hold.store(false, Ordering::SeqCst);
            let clock = fantasymapcraft_platform::SystemClock::new();
            let deadline = fantasymapcraft_base::Clock::now(&clock) + DRAWN_WITHIN;
            let mut observed = false;
            while !only_open(&h) || !observed {
                let left = deadline.saturating_sub(fantasymapcraft_base::Clock::now(&clock));
                assert!(!left.is_zero(), "stroke {n}: no checked wet frame with the preceding stroke committed and this one open");
                assert!(h.state_mut().wait_for_engine(left), "stroke {n}: engine batches did not return");
                // Keep replaying samples while the third is open, checking these painting
                // frames too: an unchanged canvas need not composite another GPU frame.
                if let Some(range) = frames_of.next() {
                    for p in pts.get(range).unwrap_or_default() {
                        h.event(Event::PointerMoved(*p));
                    }
                }
                h.step();
                observed = observe(&mut h, &format!("short stroke {n}, preceding stroke committing"), true);
            }
            h.state_mut().set_engine_bulk_pace(None);
        }
        // While painting, only the frames of the handoffs are checked (llvmpipe's time).
        for range in frames_of.by_ref() {
            for p in pts.get(range).unwrap_or_default() {
                h.event(Event::PointerMoved(*p));
            }
            h.state_mut().check_canvas_frames(false);
            h.step();
            observe(&mut h, &format!("short stroke {n}, painting"), n == 2);
        }
        h.state_mut().check_canvas_frames(true);
        let end = pts.get(g.frames.iter().take(12).map(|&f| f as usize).sum::<usize>()).copied().unwrap_or(pts[pts.len() - 1]);
        // Sealing happens only after the next step; hold before it can dispatch a stored result.
        hold.store(true, Ordering::SeqCst);
        if n == 1 {
            up(&mut h, end);
        } else {
            lifted = Some(end);
        }
    }
    // The third lifted and the view zoomed in the same frame: it dries through the zoom.
    if let Some(at) = lifted {
        up(&mut h, at);
    }
    h.event(Event::Key { key: Key::Equals, physical_key: None, pressed: true, repeat: false, modifiers: CMD });
    h.event(Event::Key { key: Key::Equals, physical_key: None, pressed: false, repeat: false, modifiers: CMD });
    h.step();
    observe(&mut h, "the third lifted, zoomed", false);
    hold.store(false, Ordering::SeqCst);
    let clock = fantasymapcraft_platform::SystemClock::new();
    let deadline = fantasymapcraft_base::Clock::now(&clock) + DRAWN_WITHIN;
    for step in 0.. {
        let left = deadline.saturating_sub(fantasymapcraft_base::Clock::now(&clock));
        assert!(!left.is_zero(), "short strokes still drying: {:?}", h.state().said());
        assert!(h.state_mut().wait_for_engine(left), "short strokes: engine batches did not return");
        h.step();
        observe(&mut h, &format!("drying through a zoom, frame {step}"), false);
        if h.state().canvas_wet_strokes() == 0 && h.state().session().pending().next().is_none() {
            break;
        }
    }
    until_drawn(&mut h);
    assert!(two_wet && committed_while_open, "two strokes wet at once ({two_wet}), one committed while another was open ({committed_while_open})");
    assert!(warped, "a stroke still wet in the zoomed grid's first frames: it dried through the zoom");
    assert_eq!((h.state().canvas_wet_strokes(), h.state().canvas_split_tiles()), (0, 0), "no stroke left wet, every tile whole again");
    let p = h.state().canvas_picture().unwrap().unwrap();
    assert!(p.complete && p.warp.is_none());
    let (off, inked) = against_render(&h, &p);
    assert!(off == 0 && inked > 0, "the final frame is the committed map's CPU drawing ({off} pixels off)");
    assert!(checks.wet_frames > 20 && measured > 3, "{} frames checked, {} with wet strokes, {measured} handoffs measured", checks.frames, checks.wet_frames);
}

/// #552: the first three strokes of
/// `gpu_a_replayed_recording_composes_the_frames_the_harness_composes`, each stroke's stored result
/// handed to the frame one frame late (`Editor::set_engine_bulk_pace`), as on a loaded machine,
/// against the same replay with every result on time. A frame late, the second stroke commits
/// on the step of the pan's release (on time a frame sooner, which can be the same step: the step
/// of a drag draws more than one frame), and is still drawn wet there, in
/// the panned grid, over tiles of the map beneath it, and that frame is measured. (On time it is
/// drawn dry there on an idle machine; under load the canvas's own tiles can keep it wet a frame
/// longer, so that is not asserted.) The wet frame
/// reads about 0.515 px (0.514–0.516 between runs) from the dry frame with the live coast on
/// (0.493 with it off), as
/// `gpu_pen_up_wet_frame_matches_the_dry_frame_without_paper` reads the same stroke (0.515,
/// 0.489): within the ripple ink's allowance ([`live_boundary_px`], about 0.549 px at the 6/255
/// read here), the ink itself at most [`LIVE_INK_MAX`] (D202).
#[test]
fn gpu_a_stored_result_a_frame_late_dries_as_the_harness_composes() {
    let Some(device) = gpu("gpu_a_stored_result_a_frame_late_dries_as_the_harness_composes") else { return };
    let config = |pace| ReplayConfig { check_while_painting: false, pan_while_drying: true, live_ink: true, bulk_pace: Some(pace) };
    let on_time = replay_owner_strokes(device.clone(), paperless, config(1));
    let late = replay_owner_strokes(device, paperless, config(2));
    let [on_frames, late_frames] = [&on_time, &late].map(|r| r.h.state().bulk_held_frames().to_vec());
    assert!(
        on_frames.iter().max().zip(late_frames.iter().min()).is_some_and(|(on, late)| on < late),
        "every result a frame late came later than any on time ({on_frames:?}, {late_frames:?})"
    );
    // The second stroke, which dries through the pan (`pan_while_drying`).
    let (Some(on), Some(off)) = (on_time.dried.get(1), late.dried.get(1)) else { panic!("three strokes were replayed") };
    assert!(
        on.committed.is_some() && off.committed >= on.committed,
        "a frame late, the second stroke commits no sooner than on time (late {off:?}, on time {on:?})"
    );
    assert!(off.released.is_some() && off.committed == off.released, "a frame late, it commits on the pan's release ({off:?})");
    // Its frame there, the second drying step's (the pan's press is drawn within the first).
    let release = off.steps.iter().find(|d| d.step == 1);
    assert!(release.is_some_and(|d| d.measured && d.differs), "a frame late, it is drawn wet on the pan's release, and that frame is measured ({off:?})");
    assert!(late.measured >= 3, "every stroke's drying handoffs were measured ({})", late.measured);
}

/// Pen-up flushes the Hand into the wet chain before the last wet frame is drawn (found by J1,
/// #376; #309): with `world.paper` hidden so the land contrasts with the background (above
/// `picture_of`'s 16-per-channel cut), the replayed recording's drying frames from pen-up to
/// commit pass the same B.3 relation against the dry frame as
/// `gpu_a_replayed_recording_composes_the_frames_the_harness_composes`. It runs twice: with the
/// live coast off (5b's guard set to nothing, as on a coast past it, 5a-ii's path), at P1-G4's
/// half pixel; and with it on (5b), where the new shore's ripples are drawn beneath the wet stroke
/// before the commit, at the half pixel and an allowance for the ripple ink's coverage
/// ([`live_boundary_px`]: about 0.55 px on this recording), the ink asserted at most
/// [`LIVE_INK_MAX`] so the allowance cannot grow past about 0.604 px unnoticed. There the second stroke (stroke 1, counting from 0) reads
/// 0.515 px at its drying frames 0 and 2, against 0.489 with the live coast off: the ripple ink
/// beneath the wet capsules' anti-aliased edge reads as a little more land. Its worst colour
/// difference, 0.576, is the same either way and within B.3's.
#[test]
fn gpu_pen_up_wet_frame_matches_the_dry_frame_without_paper() {
    let Some(device) = gpu("gpu_pen_up_wet_frame_matches_the_dry_frame_without_paper") else { return };
    for live in [false, true] {
        let Replayed { measured, .. } = replay_owner_strokes(
            device.clone(),
            |h| {
                if !live {
                    h.state_mut().set_live_max_vertices(0);
                }
                h.state_mut().run("layer.set_visible", serde_json::json!({ "core": "world.paper", "on": false }));
                until_committed(h);
            },
            ReplayConfig { check_while_painting: false, pan_while_drying: false, live_ink: live, bulk_pace: None },
        );
        assert!(measured >= 3, "every stroke's drying handoffs were measured, live coast {live} ({measured})");
    }
}

/// Paints a Land stroke along `path` (map units) by pointer, one point a frame; `before_up` runs
/// on the last frame the pen is down. The pen-up frame's first check, when frames are checked.
fn paint_land(
    h: &mut Harness<'_, Editor>,
    path: &[[f64; 2]],
    mut before_up: impl FnMut(&mut Harness<'_, Editor>),
) -> Option<fantasymapcraft_ui_egui::canvas::gpu::FrameCheck> {
    if h.state().brush().is_none() {
        press(h, Modifiers::NONE, Key::B);
    }
    let screen: Vec<Pos2> = path.iter().map(|p| h.state().screen_of(*p)).collect();
    h.event(Event::PointerMoved(screen[0]));
    h.step();
    h.event(Event::PointerButton { pos: screen[0], button: PointerButton::Primary, pressed: true, modifiers: Modifiers::NONE });
    h.step();
    for p in &screen[1..] {
        h.event(Event::PointerMoved(*p));
        h.step();
    }
    before_up(h);
    let _ = h.state_mut().canvas_frame_checks();
    let end = *screen.last().unwrap();
    h.event(Event::PointerButton { pos: end, button: PointerButton::Primary, pressed: false, modifiers: Modifiers::NONE });
    h.step();
    // The pen-up frame's first pass: the stroke sealed and wet (egui may run more passes, in which
    // its result can come in).
    h.state_mut().canvas_frame_checks().into_iter().next().map(Result::unwrap)
}

/// UT3 (N114): a Land stroke on a map of many tiles. Pen-down draws nothing again (an open stroke
/// stages nothing, so the view drawn stays the one beneath it), and the tiles of the view its
/// result makes are drawn from one build of that view, not one build per tile: on a generated
/// World map every build works out the whole coast's water line, and a build per tile at pen-down
/// and again at pen-up froze the editor for about two seconds each.
#[test]
fn a_stroke_redraws_no_tile_at_pen_down_and_builds_its_view_once() {
    let m = Machine::higher();
    let mut h = m.editor();
    new_world(&mut h);
    fill_triangle_by_clicks(&mut h);
    until_committed(&mut h);
    until_drawn(&mut h);
    press(&mut h, Modifiers::NONE, Key::B);
    until_drawn(&mut h);
    let (tiles, at_rest) = (h.state().canvas_tiles(), h.state().canvas_builds());
    let mut down = None;
    paint_land(&mut h, &wave([-100.0, -250.0], [150.0, -420.0], 12, 20.0), |h| down = Some(h.state().canvas_builds()));
    assert_eq!(down, Some(at_rest), "nothing was built again while the pen was down");
    until_committed(&mut h);
    until_drawn(&mut h);
    let built = h.state().canvas_builds() - at_rest;
    assert!(tiles > 4, "the map is drawn in {tiles} tiles");
    // One build for the tiles, and one for the navigator when the tiles do not cover the map.
    assert!((1..=2).contains(&built), "the stroke's view was built {built} times for {tiles} tiles");
}

/// UT3, review of #371 (F1): the list the tiles are drawn from is kept only beside the tiles on
/// screen, never in their place. With an allowance that holds every tile on screen and the
/// navigator but not the list as well, every tile is still drawn and the canvas does not say it
/// reached its memory limit.
#[test]
fn the_shared_list_leaves_room_for_every_tile_on_screen() {
    let roomy = Machine::new();
    let mut h = roomy.editor();
    new_world(&mut h);
    fill_triangle_by_clicks(&mut h);
    until_committed(&mut h);
    until_drawn(&mut h);
    let (tiles, listed, a) = (h.state().canvas_tiles(), h.state().canvas_listed_bytes(), h.state().session().memory());
    assert!(listed > 0, "with room the canvas keeps the list of its tiles on screen");
    // Everything the roomy canvas held but half its list.
    let budget = a.held() + a.caches - listed / 2;
    let mut m = Machine::new();
    m.memory = fantasymapcraft_engine::MemoryLimits { budget, history_cap: 64 << 10, ..Default::default() };
    let mut h = m.editor();
    new_world(&mut h);
    fill_triangle_by_clicks(&mut h);
    until_committed(&mut h);
    until_drawn(&mut h);
    assert!(h.state().canvas_tiles() >= tiles, "every tile on screen is drawn: {} of {tiles}", h.state().canvas_tiles());
    assert!(h.query_by_label_contains("Part of the map is not drawn").is_none(), "the canvas did not reach its limit");
    let a = h.state_mut().memory_now();
    assert!(a.caches <= budget.saturating_sub(a.held()), "the caches stay within the allowance: {a:?}");
}

/// UT3, review of #371 (F4): on the GPU path the navigator is drawn before the tiles; with the
/// whole map on screen it builds the list the tiles then share, so a stroke's view is built once
/// for the tiles and the navigator together.
#[test]
fn gpu_the_whole_map_on_screen_builds_a_view_once() {
    let Some(device) = gpu("gpu_the_whole_map_on_screen_builds_a_view_once") else { return };
    let mut m = Machine::new();
    m.gpu = Some(device);
    let mut h = m.editor();
    new_world(&mut h);
    fill_triangle_by_clicks(&mut h);
    until_committed(&mut h);
    press(&mut h, Modifiers::NONE, Key::B);
    until_drawn(&mut h);
    assert!(h.state().canvas_route().is_gpu(), "{:?}", h.state().canvas_route());
    let at_rest = h.state().canvas_builds();
    paint_land(&mut h, &wave([-100.0, -250.0], [150.0, -420.0], 12, 20.0), |_| {});
    until_committed(&mut h);
    until_drawn(&mut h);
    let built = h.state().canvas_builds() - at_rest;
    assert_eq!(built, 1, "the stroke's view was built {built} times for its tiles and the navigator");
}

/// UT3, review of #371 (F2): on the GPU path, whose tiles are bounded by the atlas, the list they
/// share is still a cache the allowance holds: when a job takes the memory left, it goes with the
/// other caches instead of staying charged past the allowance.
#[test]
fn gpu_the_shared_list_gives_way_to_a_job() {
    let Some(device) = gpu("gpu_the_shared_list_gives_way_to_a_job") else { return };
    let mut m = Machine::new();
    m.gpu = Some(device);
    let mut roomy = m.editor();
    new_world(&mut roomy);
    // No paper: its export would be admitted for the sheet too, past the small margin here (#780).
    paperless(&mut roomy);
    fill_triangle_by_clicks(&mut roomy);
    until_committed(&mut roomy);
    until_drawn(&mut roomy);
    let a = roomy.state().session().memory();
    let listed = roomy.state().canvas_listed_bytes();
    assert!(listed > 0, "with room the canvas keeps the list of its tiles");
    // Leave the measured atlas and caches room, including a list-sized margin.
    let budget = a.held() + a.caches + listed;
    // The test needs any job's reservation (at least the deferred allowance) to take more than
    // the margin left beside what is held, or the list would rightly stay.
    assert!(a.caches + listed < fantasymapcraft_engine::DEFERRED_JOB_ALLOWANCE, "the margin outgrew a job's reservation: {a:?}, list {listed}");
    drop(roomy);
    m.memory = fantasymapcraft_engine::MemoryLimits { budget, history_cap: 64 << 10, ..Default::default() };
    let mut h = m.editor();
    // The dropped editor left its map for recovery, offered at launch: leave it (Later), so the
    // new world below is made fresh under the tight budget, as this test means to measure.
    if h.query_by_label("Later").is_some() {
        click(&mut h, "Later");
    }
    new_world(&mut h);
    paperless(&mut h);
    fill_triangle_by_clicks(&mut h);
    until_committed(&mut h);
    until_drawn(&mut h);
    assert!(h.state().canvas_route().is_gpu(), "{:?}", h.state().canvas_route());
    assert!(h.state().canvas_listed_bytes() > 0, "with room the canvas keeps the list of its tiles");
    m.hold_writes.store(true, Ordering::SeqCst);
    press(&mut h, CMD, Key::E);
    m.answers.push("held.png");
    press(&mut h, Modifiers::NONE, Key::Enter);
    h.run_steps(3);
    assert!(h.state().job_running());
    let a = h.state().session().memory();
    let kept = h.state().canvas_listed_bytes();
    assert!(h.state().canvas_route().is_gpu(), "{:?}", h.state().canvas_route());
    assert!(h.state().canvas_tiles() > 0, "the GPU tiles are kept while the job runs");
    assert!(budget.saturating_sub(a.held()) < listed, "the job leaves less room than the list needs: {a:?}");
    assert_eq!(kept, 0, "the list gives way to the job");
    m.hold_writes.store(false, Ordering::SeqCst);
    wait_for_job(&mut h);
}

/// Decision C9 and D135 (R5 V4c): in a land layer at half opacity, a wet Land stroke is drawn as
/// its tiles draw it dry (the layer composed whole, then at its opacity), so the frame as the pen
/// lifts is the dry frame but at the stroke's edge: nothing jumps at commit. While it is pending
/// its overlay is on the ledger's surfaces, and once it is dry it is not.
#[test]
fn gpu_a_wet_stroke_in_a_translucent_land_layer_is_its_dry_picture_and_is_counted() {
    let Some(device) = gpu("gpu_a_wet_stroke_in_a_translucent_land_layer_is_its_dry_picture_and_is_counted") else { return };
    let mut m = Machine::new();
    m.gpu = Some(device);
    m.size = Vec2::new(900.0, 640.0);
    let mut h = m.editor();
    new_world(&mut h);
    paperless(&mut h);
    fill_triangle_by_clicks(&mut h);
    until_committed(&mut h);
    let layer = h.state().session().map().unwrap().layer(fantasymapcraft_doc::CoreKind::WorldLand).unwrap().insert_into.0.raw();
    h.state_mut().run("layer.set_opacity", serde_json::json!({ "layer": layer, "opacity": 50 }));
    until_committed(&mut h);
    h.state_mut().record_canvas_frames(true);
    until_drawn(&mut h);
    let rest = h.state().session().memory().surfaces;
    h.state_mut().check_canvas_frames(true);
    // From inside the land out into the sea.
    let path = wave([-100.0, -250.0], [150.0, -420.0], 24, 20.0);
    let mut pending = 0;
    let wet = paint_land(&mut h, &path, |h| pending = h.state().session().memory().surfaces).expect("the pen-up frame is composited");
    let (w, hgt) = (wet.got.width(), wet.got.height());
    let overlay = u64::from(w) * u64::from(hgt) * 20;
    assert!(pending >= rest + overlay, "the wet stroke's overlay is counted: {pending} bytes against {rest} at rest");
    assert!(wet.frame.runs().iter().any(|r| matches!(r, fantasymapcraft_gpu::Run::Target(t) if t.opacity() < 1.0 && !t.wet().is_empty())));
    h.state_mut().check_canvas_frames(false);
    until_committed(&mut h);
    until_drawn(&mut h);
    assert_eq!(h.state().canvas_wet_strokes(), 0);
    let dry = h.state().canvas_picture().unwrap().unwrap();
    assert!(dry.pixels.width() == w && dry.area.min().x / i64::from(wet.q) == wet.origin[0], "the same view");
    // The layer is at half opacity: inside the land, alpha is half; at an edge it is between.
    let half = |a: u8| a.abs_diff(128) <= 1;
    let (mut inside, mut off) = (0, 0);
    for (a, b) in wet.got.rgba().chunks(4).zip(dry.pixels.rgba().chunks(4)) {
        if half(b[3]) && (half(a[3]) || a[3] == 255) {
            inside += 1;
            off += usize::from(a.iter().zip(b).any(|(x, y)| x.abs_diff(*y) > 2));
        }
    }
    assert!(inside > 1000 && off == 0, "{off} of {inside} pixels inside the land differ between the wet and the dry frame");
    let settled = h.state().session().memory().surfaces;
    assert!(settled < rest + overlay, "the overlay is let go once the stroke is dry: {settled} bytes");

    // A new island far from the land (review round 1, finding 2a): no tile it crosses holds the
    // layer's land, and still it is drawn at the layer's opacity, wet as dry.
    // Zoomed in and moved right, so that tiles are smaller than the land and the island's lie past
    // it: no item of the layer is in them, not even by its bounds (the land ends at x = 300 map
    // units).
    for _ in 0..2 {
        press(&mut h, CMD, Key::Equals);
    }
    // The keyboard cursor moved right: the view follows it.
    let shift = Modifiers { shift: true, ..Modifiers::NONE };
    for _ in 0..4 {
        press(&mut h, shift, Key::ArrowRight);
    }
    until_drawn(&mut h);
    let shown = h.state().canvas_picture().unwrap().unwrap();
    let mu = |v: i64| v as f64 / 1024.0;
    let side = mu(shown.area.max().x - shown.area.min().x) / f64::from(shown.pixels.width()) * 256.0;
    let x0 = (300.0 / side).ceil() * side + 0.1 * side;
    let (left, right, top, bottom) = (mu(shown.area.min().x), mu(shown.area.max().x), mu(shown.area.min().y), mu(shown.area.max().y));
    assert!(x0 > left + 20.0 && x0 + 0.6 * side < right - 20.0 && top < 0.2 * side && bottom > 0.6 * side, "the island is on screen: {x0} in {left}..{right}");
    // D213: zoom no longer narrows the brush; retain this scenario's small island explicitly.
    let width = h.state().brush_width().unwrap() / 4.0;
    type_brush_size(&mut h, width);
    h.state_mut().check_canvas_frames(true);
    let path = wave([x0, 0.3 * side], [x0 + 0.5 * side, 0.5 * side], 16, 10.0);
    // A frame with the pen still down: the island only wet (the pen-up frame's passes may already
    // hold it dry).
    let mut during = None;
    paint_land(&mut h, &path, |h| during = h.state_mut().canvas_frame_checks().pop().map(Result::unwrap));
    let wet = during.expect("a frame with the pen down is composited");
    assert!(
        wet.frame.runs().iter().any(|r| matches!(r, fantasymapcraft_gpu::Run::Target(t) if t.own().is_empty() && t.opacity() < 1.0)),
        "no tile the island crosses holds an item of the layer, and the run is at the layer's opacity"
    );
    h.state_mut().check_canvas_frames(false);
    until_committed(&mut h);
    until_drawn(&mut h);
    let dry = h.state().canvas_picture().unwrap().unwrap();
    let (mut island, mut off) = (0, 0);
    for (a, b) in wet.got.rgba().chunks(4).zip(dry.pixels.rgba().chunks(4)) {
        if half(b[3]) && (half(a[3]) || a[3] == 255) {
            island += 1;
            off += usize::from(a.iter().zip(b).any(|(x, y)| x.abs_diff(*y) > 2));
        }
    }
    assert!(island > 1000 && off == 0, "{off} of {island} pixels inside the land, the new island's included, differ between the wet and the dry frame");
}

/// Decision C9 with two user layers in the land core layer (review round 1, finding 2b): one at
/// 50 % holding the land strokes paint into, one opaque holding other land beside it. While a
/// stroke is wet over tiles holding both, each layer is drawn at its own opacity, as dry.
#[test]
fn gpu_wet_strokes_keep_each_land_layers_own_opacity() {
    let Some(device) = gpu("gpu_wet_strokes_keep_each_land_layers_own_opacity") else { return };
    let mut m = Machine::new();
    m.gpu = Some(device);
    m.size = Vec2::new(900.0, 640.0);
    let mut h = m.editor();
    new_world(&mut h);
    paperless(&mut h);
    fill_triangle_by_clicks(&mut h);
    until_committed(&mut h);
    let core = || fantasymapcraft_doc::CoreKind::WorldLand;
    let first = h.state().session().map().unwrap().layer(core()).unwrap().insert_into.0.raw();
    h.state_mut().run("layer.add", serde_json::json!({ "core": "world.land", "name": "Opaque land" }));
    until_committed(&mut h);
    let second = h.state().session().map().unwrap().layer(core()).unwrap().nodes.iter().map(|n| n.id.0.raw()).find(|id| *id != first && *id != 0).unwrap();
    // Land in the opaque layer beside the triangle, in the tiles the stroke will cross.
    h.state_mut()
        .run("land.fill_polygon", serde_json::json!({ "rings": [[[150.0, -420.0], [380.0, -420.0], [380.0, -200.0], [150.0, -200.0]]], "layer": second }));
    h.state_mut().run("layer.set_opacity", serde_json::json!({ "layer": first, "opacity": 50 }));
    until_committed(&mut h);
    h.state_mut().record_canvas_frames(true);
    until_drawn(&mut h);
    h.state_mut().check_canvas_frames(true);
    let path = wave([-100.0, -250.0], [120.0, -330.0], 20, 15.0);
    let wet = paint_land(&mut h, &path, |_| {}).expect("the pen-up frame is composited");
    assert!(wet.frame.runs().iter().any(|r| matches!(r, fantasymapcraft_gpu::Run::Target(t) if !t.wet().is_empty() && !t.own().is_empty())));
    h.state_mut().check_canvas_frames(false);
    until_committed(&mut h);
    until_drawn(&mut h);
    let dry = h.state().canvas_picture().unwrap().unwrap();
    // Inside each layer's land: the opaque layer's alpha full, the other's half.
    let (mut opaque, mut half, mut off) = (0, 0, 0);
    for (a, b) in wet.got.rgba().chunks(4).zip(dry.pixels.rgba().chunks(4)) {
        let interior = |v: u8| v == 255 || v.abs_diff(128) <= 1;
        if interior(a[3]) && interior(b[3]) {
            opaque += usize::from(b[3] == 255);
            half += usize::from(b[3] != 255);
            off += usize::from(a.iter().zip(b).any(|(x, y)| x.abs_diff(*y) > 2));
        }
    }
    assert!(opaque > 1000 && half > 1000 && off == 0, "{off} pixels differ between the wet and the dry frame ({opaque} opaque, {half} at half)");
}

/// D291: a stroke painted out past a frame that ends the map is seen only inside it, while it is wet as once it is dry.
#[test]
fn gpu_a_wet_stroke_past_a_frame_that_ends_the_map_is_hidden_there() {
    let Some(device) = gpu("gpu_a_wet_stroke_past_a_frame_that_ends_the_map_is_hidden_there") else { return };
    let mut m = Machine::new();
    m.gpu = Some(device);
    m.size = Vec2::new(900.0, 640.0);
    let mut h = m.editor();
    new_world(&mut h);
    fill_triangle_by_clicks(&mut h);
    until_committed(&mut h);
    h.state_mut().run("finish.frame", serde_json::json!({ "inset": 300 }));
    until_committed(&mut h);
    h.state_mut().record_canvas_frames(true);
    until_drawn(&mut h);
    let rest = h.state().canvas_picture().unwrap().unwrap().pixels;
    h.state_mut().check_canvas_frames(true);
    let end = fantasymapcraft_derive::map_end(h.state().session().map().unwrap()).expect("a new frame ends the map");
    let left = h.state().session().map().unwrap().meta().extent.min().to_mu().0.0;
    let mut during = None;
    paint_land(&mut h, &wave([-100.0, -250.0], [left + 20.0, -250.0], 30, 10.0), |h| during = h.state_mut().canvas_frame_check().map(Result::unwrap));
    let during = during.expect("a frame with the pen down is composited");
    let (q, width) = (i64::from(during.q), during.got.width() as usize);
    let (mut inside, mut outside) = (0, 0);
    for (i, (a, b)) in during.got.rgba().chunks(4).zip(rest.rgba().chunks(4)).enumerate() {
        // The pixel's place on the map, from how far it lies past the cut's left side.
        let x = (during.origin[0] + (i % width) as i64) * q;
        if a != b {
            inside += usize::from(x >= end.min().x - q);
            // But for the pixel the cut runs through.
            outside += usize::from(x < end.min().x - 2 * q);
        }
    }
    assert!(inside > 200 && outside == 0, "{inside} pixels painted inside the frame, {outside} outside");
}

/// The wet stroke is masked by the paper's sheet (D17a): past the sheet's ragged edge it is not
/// drawn, as its dry ink is clipped there, and inside the sheet it is.
#[test]
fn gpu_a_wet_stroke_past_the_sheet_is_hidden_there_as_its_dry_ink_is() {
    let Some(device) = gpu("gpu_a_wet_stroke_past_the_sheet_is_hidden_there_as_its_dry_ink_is") else { return };
    let mut m = Machine::new();
    m.gpu = Some(device);
    m.size = Vec2::new(900.0, 640.0);
    let mut h = m.editor();
    new_world(&mut h);
    set_paper(&mut h);
    fill_triangle_by_clicks(&mut h);
    until_committed(&mut h);
    h.state_mut().record_canvas_frames(true);
    until_drawn(&mut h);
    let rest = h.state().canvas_picture().unwrap().unwrap().pixels;
    h.state_mut().check_canvas_frames(true);
    // From the land out past the sheet's left edge.
    let extent = h.state().session().map().unwrap().meta().extent;
    let left = extent.min().to_mu().0.0;
    let path = wave([-100.0, -250.0], [left - 300.0, -250.0], 30, 10.0);
    let mut during = None;
    paint_land(&mut h, &path, |h| during = h.state_mut().canvas_frame_check().map(Result::unwrap));
    let during = during.expect("a frame with the pen down is composited");
    assert!(during.frame.mask().is_some(), "the frame has the sheet's mask");
    let (mut outside, mut drawn) = (0, 0);
    for (a, b) in during.got.rgba().chunks(4).zip(rest.rgba().chunks(4)) {
        if b[3] == 0 {
            outside += 1;
            assert_eq!(a[3], 0, "nothing is drawn past the sheet");
        } else if a != b {
            drawn += 1;
        }
    }
    assert!(outside > 1000 && drawn > 200, "{outside} pixels past the sheet, {drawn} changed on it");

    // Once dry, its tiles are whole again and the canvas is the map, without a view change (review
    // round 1, finding 4).
    until_committed(&mut h);
    until_drawn(&mut h);
    assert_eq!(h.state().canvas_split_tiles(), 0, "every tile whole again");
    let p = h.state().canvas_picture().unwrap().unwrap();
    assert_eq!(against_render(&h, &p).0, 0, "the dry frame is the map's CPU drawing within 1");

    // Land drawn smooth from here on, as the wet stroke is.
    smooth_coasts(&mut h);
    until_drawn(&mut h);
    // Land now reaches the sheet's ragged edge. A second stroke near it, not touching it: while it
    // is wet, the land at the edge is clipped once, by the sheet's mask, as dry (finding 1).
    let path = wave([left + 260.0, -230.0], [left + 300.0, -480.0], 12, 8.0);
    let wet = paint_land(&mut h, &path, |_| {}).expect("the pen-up frame is composited");
    assert!(wet.frame.mask().is_some() && wet.frame.runs().iter().any(|r| matches!(r, fantasymapcraft_gpu::Run::Target(t) if !t.own().is_empty())));
    until_committed(&mut h);
    until_drawn(&mut h);
    let dry = h.state().canvas_picture().unwrap().unwrap();
    assert!(dry.pixels.width() == wet.got.width() && dry.area.min().x / i64::from(wet.q) == wet.origin[0], "the same view");
    // The sheet's ragged edge: where the paper's coverage is partial. Within 2: there the wet frame
    // composes two 8-bit layers (below, and the land part masked) where the CPU drew one.
    let (mut edge, mut off, mut worst) = (0, 0, 0);
    for ((a, b), r) in wet.got.rgba().chunks(4).zip(dry.pixels.rgba().chunks(4)).zip(rest.rgba().chunks(4)) {
        if (1..=254).contains(&r[3]) && a != r {
            edge += 1;
            let d = a.iter().zip(b).map(|(x, y)| x.abs_diff(*y)).max().unwrap_or(0);
            off += usize::from(d > 2);
            worst = worst.max(d);
        }
    }
    assert!(edge > 20 && off == 0, "{off} of {edge} pixels of land at the sheet's edge differ from the dry frame by more than 2 (worst {worst})");
}

/// #327: surface residency must not leave a sealed Land stroke pending forever.
#[test]
fn gpu_a_land_stroke_commits_under_tight_memory_budgets() {
    let Some(device) = gpu("gpu_a_land_stroke_commits_under_tight_memory_budgets") else { return };
    for budget in [
        6 << 20,
        8 << 20,
        5 << 20,
        4 << 20,
        2 << 20,
        1 << 20,
        512 << 10,
        256 << 10,
        128 << 10,
        64 << 10,
        0,
        fantasymapcraft_engine::MemoryLimits::default().budget,
    ] {
        // Room beside the packs, but for the two ends: no budget at all, which does not hold even them, and the default.
        let whole = budget == 0 || budget == fantasymapcraft_engine::MemoryLimits::default().budget;
        let room = budget;
        let budget = if whole { room } else { beside_packs(room) };
        let mut m = Machine::new();
        m.gpu = Some(device.clone());
        m.memory = fantasymapcraft_engine::MemoryLimits { budget, history_cap: 0, ..Default::default() };
        let mut h = m.editor();
        if room < 1 << 20 {
            // Below a working budget, including the accepted minimum of zero: finish or refuse.
            start_empty(&mut h);
            let before = h.state().session().map().unwrap().semantic_hash();
            let mut stroke = None;
            paint_land(&mut h, &wave([-100.0, -250.0], [150.0, -420.0], 16, 20.0), |h| {
                stroke = h.state().session().pending().find(|(_, state)| *state == fantasymapcraft_engine::TxState::Open).map(|(tx, _)| tx);
            });
            until_committed(&mut h);
            let after = h.state().session().map().unwrap().semantic_hash();
            if before == after {
                assert!(h.state().said().is_some_and(|s| s.contains("memory") || s.contains("budget")), "{budget} bytes: {:?}", h.state().said());
            } else {
                // D135 permits commitment even at zero: verify this stroke's actual outcome.
                let tx = stroke.expect("the committed stroke was open before pen-up");
                assert_eq!(h.state().session().state(tx), Some(fantasymapcraft_engine::TxState::Committed), "{budget} bytes");
                assert!(land_objects(h.state()) > 0, "{budget} bytes: the stroke committed land");
            }
            continue;
        }
        new_world(&mut h);
        without_coast_table(&m, &mut h);
        fill_triangle_by_clicks(&mut h);
        until_committed(&mut h);
        until_settled(&mut h);
        if room >= 4 << 20 {
            assert!(h.state().canvas_route().is_gpu(), "{budget} bytes: {:?}", h.state().canvas_route());
        }
        let slots = h.state().canvas_atlas_slots();
        let before = h.state().session().map().unwrap().semantic_hash();
        paint_land(&mut h, &wave([-100.0, -250.0], [150.0, -420.0], 16, 20.0), |_| {});
        until_committed(&mut h);
        assert_ne!(before, h.state().session().map().unwrap().semantic_hash(), "{budget} bytes: {:?}", h.state().said());
        assert!(land_objects(h.state()) > 0, "{budget} bytes: the stroke committed land");
        if budget == fantasymapcraft_engine::MemoryLimits::default().budget {
            assert_eq!(slots, h.state().canvas_atlas_slots(), "the default atlas does not shrink");
        }
    }
}

/// §5.3's combined run (R5 V4c, rule 15): when what the ledger leaves cannot hold a stroke's
/// overlay, the frame is drawn simplified, never blank: the newest view's tiles, the stroke showing
/// as it dries, and the status line says so.
#[test]
fn gpu_past_the_memory_left_the_wet_strokes_are_drawn_simplified_and_said() {
    let Some(device) = gpu("gpu_past_the_memory_left_the_wet_strokes_are_drawn_simplified_and_said") else { return };
    let mut m = Machine::new();
    m.gpu = Some(device);
    // Room for the map, the target and an atlas that takes what is left: none for an overlay.
    m.memory = fantasymapcraft_engine::MemoryLimits { budget: beside_packs(6 << 20), history_cap: 1 << 20, ..Default::default() };
    let mut h = m.editor();
    new_world(&mut h);
    // Land without its coast treatment, which so small a budget has no room for.
    without_coast_table(&m, &mut h);
    fill_triangle_by_clicks(&mut h);
    until_committed(&mut h);
    until_settled(&mut h);
    assert!(h.state().canvas_route().is_gpu(), "{:?}", h.state().canvas_route());
    let path = wave([-100.0, -250.0], [150.0, -420.0], 16, 20.0);
    let mut seen = None;
    paint_land(&mut h, &path, |h| {
        seen = h.state().canvas_simplified().map(str::to_owned);
        // The tiles drawn (the atlas holds fewer than the screen shows: the others are empty and
        // said), each the map where it lies: held to its tiles' own drawings (see `against_render`).
        let p = h.state().canvas_picture().unwrap().unwrap();
        let want = tiled_drawing(h, &p, |scene, area| {
            let side = fantasymapcraft_ui_egui::canvas::TILE;
            fantasymapcraft_ui_egui::canvas::draw(scene, h.state().rough_canvas(), area, side, side).unwrap().0
        });
        let drawn = p.pixels.rgba().chunks(4).filter(|a| *a != [0, 0, 0, 0]).count();
        let wrong = unlike(&p, &want, |a| a != [0, 0, 0, 0]);
        assert!(drawn > 1000 && wrong.is_empty(), "the simplified frame is the map's tiles, never blank ({drawn} drawn, wrong: {wrong:?})");
    });
    let why = seen.expect("the frame is simplified");
    assert!(why.contains("memory"), "{why}");
    let said: Vec<String> = h.query_all_by_label_contains("Simplified: ").map(|n| n.accesskit_node().label().unwrap_or_default()).collect();
    assert!(said.len() == 2 && said.iter().any(|l| l.starts_with("Map canvas")), "the status line and the canvas's name say so: {said:?}");
    let memory = h.state().session().memory();
    assert!(memory.held() <= m.memory.budget, "within the budget: {memory:?}");
}

/// Review round 1, finding 3: a stroke over more tiles than a small atlas can hold split (with the
/// sheet, a split tile takes three slots) draws the frame simplified, said, and never lets a tile on
/// screen go to make room: every tile is still drawn, the map where it lies.
#[test]
fn gpu_splits_past_the_atlas_simplify_the_frame_and_keep_every_tile_on_screen() {
    let Some(device) = gpu("gpu_splits_past_the_atlas_simplify_the_frame_and_keep_every_tile_on_screen") else { return };
    let mut m = Machine::new();
    m.gpu = Some(device);
    m.size = Vec2::new(900.0, 640.0);
    let mut h = m.editor();
    new_world(&mut h);
    // Land, wet to dry: without its coast treatment, whose ripples appear at pen-up.
    without_coast_table(&m, &mut h);
    set_paper(&mut h);
    fill_triangle_by_clicks(&mut h);
    until_committed(&mut h);
    until_drawn(&mut h);
    // One slot more than the tiles on screen.
    let tiles = h.state().canvas_tiles();
    h.state_mut().cap_canvas_atlas_slots(Some(u32::try_from(tiles).unwrap() + 1));
    until_drawn(&mut h);
    assert!(h.state().canvas_route().is_gpu() && h.state().canvas_atlas_slots() == tiles + 1, "{:?}", h.state().canvas_route());
    // Across the land and its coast, over more than one tile.
    let path = wave([-280.0, -320.0], [260.0, 120.0], 30, 25.0);
    let mut seen = None;
    paint_land(&mut h, &path, |h| {
        // The picture against its tiles' own drawings (see `against_render`): pixels left empty
        // where the map is, and pixels unlike it.
        let compare = |h: &Harness<'_, Editor>| {
            let p = h.state().canvas_picture().unwrap().unwrap();
            assert!(p.complete, "every tile on screen is held");
            let want = tiled_drawing(h, &p, |scene, area| {
                let side = fantasymapcraft_ui_egui::canvas::TILE;
                fantasymapcraft_ui_egui::canvas::draw(scene, h.state().rough_canvas(), area, side, side).unwrap().0
            });
            let empty = p.pixels.rgba().chunks(4).zip(want.chunks(4)).filter(|(a, b)| a[3] == 0 && b[3] > 0).count();
            (empty, unlike(&p, &want, |a| a[3] > 0))
        };
        // While a split is drawn off the frame, its tile is shown whole with the wet ink over it, as
        // on any stroke (#799, N167): never blank, but not yet the map alone.
        let (empty, _) = compare(h);
        assert_eq!(empty, 0, "never blank while the splits are drawn");
        // The pen held, until every tile under the stroke is split or kept whole for want of room.
        assert!(step_until(h, |h| h.state().canvas_tiles_settled().is_ok()), "the tiles under the stroke settled");
        h.step();
        seen = h.state().canvas_simplified().map(str::to_owned);
        assert!(seen.is_some(), "with no room to split, the frame is simplified");
        let (empty, wrong) = compare(h);
        assert!(empty == 0 && wrong.is_empty(), "the simplified frame is the map, every tile drawn ({empty} empty, wrong: {wrong:?})");
    });
    let why = seen.expect("the frame is simplified");
    assert!(why.contains("tiles"), "{why}");
    assert!(h.query_all_by_label_contains("Simplified: ").count() == 2, "and said, in the status line and the canvas's name");
    assert_eq!(h.state().canvas_tiles(), tiles, "no tile on screen was let go");

    // Past pen-up (verify, V1): the tiles that could not be split are drawn whole from the newest
    // view, so the stroke shows as it dries and is let go; then nothing is simplified, the frame is
    // the committed map, and the canvas asks for no more frames. No tile is without room meanwhile: one split for the
    // drying stroke took the slots of others, which were then not asked for again (#532).
    let done = step_until(&mut h, |h| {
        let drawn = h.state().canvas_drawn();
        assert!(!drawn.as_ref().is_err_and(|why| why.contains("no room")), "every tile on screen has room: {drawn:?}");
        assert!(h.state_mut().wait_for_engine(DRAWN_WITHIN), "the engine's work did not come back");
        h.state().pending().is_empty() && h.state().session().pending().next().is_none() && drawn.is_ok()
    });
    assert!(done, "{:?}", h.state().canvas_drawn());
    until_committed(&mut h);
    until_drawn(&mut h);
    assert_eq!(h.state().canvas_wet_strokes(), 0, "the stroke is let go once dry");
    assert_eq!(h.state().canvas_simplified(), None, "nothing is simplified once nothing is wet");
    let p = h.state().canvas_picture().unwrap().unwrap();
    assert!(p.complete && p.warp.is_none());
    assert_eq!(against_render(&h, &p).0, 0, "the frame is the committed map's CPU drawing within 1");
    assert!(!h.state().canvas_wants_frame(), "no more frames are asked for");
}

/// Verify, V4: a stroke's wet ink is drawn in the run of the user layer it paints into. When the
/// layer strokes paint into changes while it is wet (it is taken away by another program, so the tab's
/// first is worked in again), its ink is not drawn into the other layer's run: the frame is
/// simplified, said, until it is dry, and then the canvas is the map. In this harness a stroke
/// dries in its pen-up frame, so the change is made with the pen still down.
#[test]
fn gpu_a_change_of_the_layer_painted_while_a_stroke_is_wet_does_not_move_its_ink() {
    let Some(device) = gpu("gpu_a_change_of_the_layer_painted_while_a_stroke_is_wet_does_not_move_its_ink") else { return };
    let mut m = Machine::new();
    m.gpu = Some(device);
    m.size = Vec2::new(900.0, 640.0);
    let mut h = m.editor();
    new_world(&mut h);
    let core = fantasymapcraft_doc::CoreKind::WorldLand;
    let first = h.state().session().map().unwrap().layer(core).unwrap().insert_into.0.raw();
    h.state_mut().run("layer.add", serde_json::json!({ "core": "world.land", "name": "Other land" }));
    until_committed(&mut h);
    let second = h.state().session().map().unwrap().layer(core).unwrap().nodes.iter().map(|n| n.id.0.raw()).find(|id| *id != first && *id != 0).unwrap();
    // Land only in the first layer, and the second, which is empty, worked in: strokes paint into that.
    h.state_mut().run("land.fill_polygon", serde_json::json!({ "rings": [[[-300.0, -300.0], [300.0, -300.0], [0.0, 300.0]]] }));
    until_committed(&mut h);
    click(&mut h, "Layers ›");
    worked::click_row(&mut h, "Land, main layer");
    press(&mut h, Modifiers::NONE, Key::ArrowRight);
    worked::click_row(&mut h, "Other land, layer, ");
    click(&mut h, "Layers ›");
    until_drawn(&mut h);
    let path = wave([-100.0, -250.0], [150.0, -420.0], 16, 15.0);
    let mut said = None;
    paint_land(&mut h, &path, |h| {
        h.state_mut().run("layer.remove", serde_json::json!({ "layer": second }));
        h.step();
        said = h.state().canvas_simplified().map(str::to_owned);
        assert_eq!(h.state().canvas_wet_strokes(), 1, "the stroke is still wet");
    });
    let why = said.expect("the frame is simplified while the layer painted differs from the wet stroke's");
    assert!(why.contains("layer"), "{why}");
    until_committed(&mut h);
    until_drawn(&mut h);
    assert_eq!((h.state().canvas_wet_strokes(), h.state().canvas_simplified()), (0, None), "dry, and whole again");
    let p = h.state().canvas_picture().unwrap().unwrap();
    assert_eq!(against_render(&h, &p).0, 0, "the frame is the committed map's CPU drawing within 1");
}

// ---- selecting on the canvas (R5 V2c) ------------------------------------------------------

/// Places a development mountain at `(x, y)` map units named `name`, through the editor's command
/// path; its id.
fn place_at(h: &mut Harness<'_, Editor>, x: f64, y: f64, name: &str) -> fantasymapcraft_base::ObjectId {
    h.state_mut().run("symbol.place", serde_json::json!({"slot":"terrain.mountain","x":x,"y":y}));
    until_committed(h);
    let id = h.state().session().map().unwrap().max_id().unwrap();
    h.state_mut().run("object.rename", serde_json::json!({"id":id.raw(),"name":name}));
    until_committed(h);
    id
}

/// Runs frames until the canvas's hit index serves the view (its worker finished).
pub(crate) fn until_index(h: &mut Harness<'_, Editor>) {
    let built = step_until(h, |h| {
        // Two frames more: the index just built may already be out of date.
        h.state().selecting_status().is_none() && {
            h.run_steps(2);
            h.state().selecting_status().is_none()
        }
    });
    assert!(built, "the hit index was not built within {DRAWN_WITHIN:?}: {:?}", h.state().selecting_status());
}

/// A primary click at the map point `p` with `modifiers` held across it.
fn click_map(h: &mut Harness<'_, Editor>, p: [f64; 2], modifiers: Modifiers) {
    let pos = h.state().screen_of(p);
    h.event(Event::ModifiersChanged(modifiers));
    h.event(Event::PointerMoved(pos));
    h.step();
    h.event(Event::PointerButton { pos, button: PointerButton::Primary, pressed: true, modifiers });
    h.step();
    h.event(Event::PointerButton { pos, button: PointerButton::Primary, pressed: false, modifiers });
    h.step();
    h.event(Event::ModifiersChanged(Modifiers::NONE));
    h.run_steps(2);
}

/// The pointer over the map point `p`.
fn hover_map(h: &mut Harness<'_, Editor>, p: [f64; 2]) {
    let pos = h.state().screen_of(p);
    h.event(Event::PointerMoved(pos));
    h.run_steps(2);
}

fn said(h: &Harness<'_, Editor>) -> String {
    h.state().said().unwrap_or_default().to_owned()
}

fn selected(h: &Harness<'_, Editor>) -> Vec<fantasymapcraft_base::ObjectId> {
    h.state().selection()
}

/// The hover names, in the status line, the object a click there selects: the topmost one, and nothing over empty map; it is never
/// announced. A locked symbol over another stops both, and is named with where it is unlocked (D365). Fails if the hover picks another object
/// than the click, or a locked one.
#[test]
fn hover_names_the_object_a_click_would_select() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    let at = [200.0, -400.0];
    let lower = place_at(&mut h, at[0], at[1], "Low Fell");
    let upper = place_at(&mut h, at[0], at[1], "High Fell");
    until_index(&mut h);
    hover_map(&mut h, at);
    let named = h.state().canvas_hover().map(str::to_owned).expect("the pointer is over the symbols");
    assert_eq!(named, "High Fell, symbol · Terrain", "the topmost, with its layer");
    assert!(h.query_by_label_contains("Pointer over:").is_some(), "shown in the status line");
    assert!(!said(&h).contains("Pointer over"), "never announced");
    click_map(&mut h, at, Modifiers::NONE);
    assert_eq!(selected(&h), vec![upper], "the click selects what the hover named: {}", said(&h));

    h.state_mut().run("object.set_locked", serde_json::json!({"ids":[upper.raw()],"locked":true}));
    until_committed(&mut h);
    until_index(&mut h);
    hover_map(&mut h, [at[0] + 300.0, at[1]]);
    assert_eq!(h.state().canvas_hover(), None, "nothing over empty map");
    hover_map(&mut h, at);
    let named = h.state().canvas_hover().map(str::to_owned).expect("the pointer is over the locked symbol");
    assert!(named.starts_with("High Fell, symbol is locked") && named.contains("Unlock it in Layers"), "it is seen there, so it stops the click: {named}");
    click_map(&mut h, at, Modifiers::NONE);
    assert!(selected(&h).is_empty(), "nor is {lower:?} under it taken: {}", said(&h));
    assert!(said(&h).starts_with(&named), "the click says what the hover does: {}", said(&h));
}

/// D157: a click selects, Shift-click adds and removes, a click on empty map clears, Escape on
/// the canvas clears; each change is announced through the status line's live region.
#[test]
fn click_shift_click_and_escape_change_the_selection_and_are_announced() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    // Land under the symbols, short of the map's south-west: the ground a box can start on.
    h.state_mut().run("land.fill_polygon", serde_json::json!({"rings": [[[-450, -650], [450, -650], [450, -150], [-450, -150]]]}));
    until_committed(&mut h);
    let (pa, pb) = ([-200.0, -400.0], [200.0, -400.0]);
    let a = place_at(&mut h, pa[0], pa[1], "Ash Fell");
    let b = place_at(&mut h, pb[0], pb[1], "Birk Fell");
    until_index(&mut h);
    tab(&mut h, "Terrain");

    click_map(&mut h, pa, Modifiers::NONE);
    assert_eq!(selected(&h), vec![a]);
    assert_eq!(said(&h), "Selected Ash Fell, symbol.");
    click_map(&mut h, pb, Modifiers::SHIFT);
    assert_eq!(selected(&h), vec![a, b]);
    assert_eq!(said(&h), "Added Birk Fell, symbol: 2 selected.");
    click_map(&mut h, pa, Modifiers::SHIFT);
    assert_eq!(selected(&h), vec![b]);
    assert_eq!(said(&h), "Removed Ash Fell, symbol: 1 selected.");
    click_map(&mut h, [0.0, -800.0], Modifiers::NONE);
    assert!(selected(&h).is_empty());
    assert_eq!(said(&h), "Selection cleared.");

    click_map(&mut h, pb, Modifiers::NONE);
    assert_eq!(selected(&h), vec![b]);
    assert!(canvas_focused(&h), "a click gives the canvas the keyboard");
    press(&mut h, Modifiers::NONE, Key::Escape);
    assert!(selected(&h).is_empty(), "Escape clears");
    assert_eq!(said(&h), "Selection cleared.");
    let live = h.get_by_label("Selection cleared.");
    assert_eq!(live.accesskit_node().live(), egui::accesskit::Live::Polite, "said in the live region");

    // A drag from the ground (the land) draws a box (D157): it selects what is wholly inside (not
    // the land it started on), and pans nothing.
    let (from, to) = (h.state().screen_of([-400.0, -600.0]), h.state().screen_of([400.0, -250.0]));
    let origin = h.state().screen_of([0.0, 0.0]);
    drag_with(&mut h, PointerButton::Primary, from, to - from);
    until_index(&mut h);
    assert_eq!(h.state().screen_of([0.0, 0.0]), origin, "the box pans nothing");
    assert_eq!(selected(&h), vec![a, b], "{}", said(&h));
    assert_eq!(said(&h), "Selected 2 objects.");
}

/// E1.2, D21: a click on an object in another core layer selects it and enters that layer, said
/// after the selection; a Shift-click in a third layer keeps the tab where the selection started,
/// and the tabs holding selected objects carry a dot, named in their state.
#[test]
fn selecting_an_object_on_another_layer_enters_that_layer() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    press(&mut h, Modifiers::NONE, Key::V);
    let symbol = place_at(&mut h, 0.0, -500.0, "Kell");
    h.state_mut().run("symbol.place", serde_json::json!({"slot":"settlement.town","x":300,"y":-300,"scale":8,"seed":1,"core":"world.places"}));
    until_committed(&mut h);
    let town = h.state().session().map().unwrap().max_id().unwrap();
    tab(&mut h, "Paper");
    until_index(&mut h);

    click_map(&mut h, [0.0, -500.0], Modifiers::NONE);
    assert_eq!(selected(&h), vec![symbol]);
    assert_eq!(said(&h), "Selected Kell, symbol. Entered Terrain.");
    let active = |h: &Harness<'_, Editor>, name: &str| {
        h.get_by_label_contains(&format!("{name}, layer ")).accesskit_node().toggled() == Some(egui::accesskit::Toggled::True)
    };
    assert!(active(&h, "Terrain") && !active(&h, "Paper"), "the Terrain tab is entered");

    click_map(&mut h, [300.0, -300.0], Modifiers::SHIFT);
    assert_eq!(selected(&h), vec![symbol, town], "{}", said(&h));
    assert!(active(&h, "Terrain") && !active(&h, "Places"), "a Shift-click keeps the tab where the selection started");
    for name in ["Terrain", "Places"] {
        let tab = h.get_by_label_contains(&format!("{name}, layer ")).accesskit_node().label().unwrap_or_default();
        assert!(tab.contains("holds selected objects"), "{tab}");
    }
    let paper = h.get_by_label_contains("Paper, layer ").accesskit_node().label().unwrap_or_default();
    assert!(!paper.contains("holds selected objects"), "{paper}");
}

/// C6, ruling 7: undoing an object's insertion and redoing its deletion each take it out of the
/// selection, saying which and why.
#[test]
fn the_selection_is_pruned_after_undoing_an_insertion_or_redoing_a_deletion_and_says_so() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    let p = [100.0, -400.0];
    let a = place_at(&mut h, p[0], p[1], "Scar");
    until_index(&mut h);
    click_map(&mut h, p, Modifiers::NONE);
    assert_eq!(selected(&h), vec![a]);
    // The rename is an undo step of its own (V2a): the first undo keeps it selected.
    press(&mut h, CMD, Key::Z);
    until_committed(&mut h);
    assert_eq!(selected(&h), vec![a], "undoing its rename keeps it");
    press(&mut h, CMD, Key::Z);
    until_committed(&mut h);
    assert!(selected(&h).is_empty(), "undoing its insertion prunes it");
    // Named as last seen: its rename was undone first.
    assert_eq!(said(&h), "Undone: Place Mountain. Mountain, symbol left the selection: it is no longer on the map.");

    for _ in 0..2 {
        press(&mut h, CMD | Modifiers::SHIFT, Key::Z);
        until_committed(&mut h);
    }
    until_index(&mut h);
    click_map(&mut h, p, Modifiers::NONE);
    assert_eq!(selected(&h), vec![a], "{}", said(&h));
    h.state_mut().run("object.delete", serde_json::json!({"ids":[a.raw()]}));
    until_committed(&mut h);
    assert!(selected(&h).is_empty(), "deleting it prunes it");
    press(&mut h, CMD, Key::Z);
    until_committed(&mut h);
    until_index(&mut h);
    click_map(&mut h, p, Modifiers::NONE);
    assert_eq!(selected(&h), vec![a], "undoing the deletion brings it back: {}", said(&h));
    press(&mut h, CMD | Modifiers::SHIFT, Key::Z);
    until_committed(&mut h);
    assert!(selected(&h).is_empty(), "redoing the deletion prunes it");
    assert_eq!(said(&h), "Redone: Delete Scar, mountain. Scar, symbol left the selection: it is no longer on the map.");
}

/// C6, ruling 7: a pan prunes nothing; a command locking or hiding an ancestor of the selected
/// objects (their core layer) prunes them and says why.
#[test]
fn an_agent_locking_or_hiding_an_ancestor_prunes_the_selection_and_says_so() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    let (pa, pb) = ([-200.0, -400.0], [200.0, -400.0]);
    let a = place_at(&mut h, pa[0], pa[1], "Ash Fell");
    let b = place_at(&mut h, pb[0], pb[1], "Birk Fell");
    until_index(&mut h);
    click_map(&mut h, pa, Modifiers::NONE);
    click_map(&mut h, pb, Modifiers::SHIFT);
    assert_eq!(selected(&h), vec![a, b]);

    let start = h.state().screen_of([0.0, 0.0]);
    drag_with(&mut h, PointerButton::Middle, start, Vec2::new(-200.0, 120.0));
    assert!(h.state().screen_of([0.0, 0.0]) != start, "the view moved");
    assert_eq!(selected(&h), vec![a, b], "a pan prunes nothing");
    assert!(!said(&h).contains("left the selection"), "{}", said(&h));

    h.state_mut().run("layer.set_locked", serde_json::json!({"core":"world.terrain","on":true}));
    until_committed(&mut h);
    assert!(selected(&h).is_empty(), "locking their layer prunes them");
    assert_eq!(said(&h), "Ash Fell, symbol left the selection: its layer was locked. Birk Fell, symbol left the selection: its layer was locked.");

    h.state_mut().run("layer.set_locked", serde_json::json!({"core":"world.terrain","on":false}));
    until_committed(&mut h);
    until_index(&mut h);
    click_map(&mut h, pa, Modifiers::NONE);
    assert_eq!(selected(&h), vec![a]);
    h.state_mut().run("layer.set_visible", serde_json::json!({"core":"world.terrain","on":false}));
    until_committed(&mut h);
    assert!(selected(&h).is_empty(), "hiding their layer prunes them");
    assert_eq!(said(&h), "Ash Fell, symbol left the selection: its layer was hidden.");
}

/// On a busy computer the index's build waits for earlier ones to end before it starts: Escape stops that wait as it stops a build,
/// and a click has it built.
#[test]
fn escape_stops_an_index_that_has_not_begun() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    h.state_mut().hold_index_builds(true);
    // Each edit asks for another; those before are held at their start, and only so many go at once.
    let placed: Vec<_> = (0..6).map(|i| place_at(&mut h, 60.0 * f64::from(i), 0.0, "Fell")).collect();
    h.run_steps(4);
    press(&mut h, Modifiers::NONE, Key::V);
    press(&mut h, Modifiers::NONE, Key::Escape);
    assert!(said(&h).starts_with("Finding objects stopped"), "{}", said(&h));
    h.state_mut().hold_index_builds(false);
    for _ in 0..20 {
        std::thread::sleep(std::time::Duration::from_millis(5));
        h.run_steps(1);
    }
    assert!(h.state().selecting_status().is_some_and(|s| s.starts_with("Finding objects stopped")), "it stays stopped");
    click_map(&mut h, [0.0, 0.0], Modifiers::NONE);
    until_index(&mut h);
    assert_eq!(selected(&h), vec![placed[0]], "{}", said(&h));
}

/// The V2 brief §3's pending path: while the index for the view is being built (held here on its
/// worker), hover shows nothing, a click or Space at the cursor selects nothing and says why, and
/// the status line says "Finding objects on the map…", frames going on meanwhile; Escape stops the
/// build and a click starts it again; once built, that click selects, with no other.
#[test]
fn while_the_index_is_pending_pointer_selection_pauses_and_says_so() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    h.state_mut().hold_index_builds(true);
    let a = place_at(&mut h, 0.0, 0.0, "Fell");
    h.run_steps(4);
    let finding = "Finding objects on the map…";
    assert_eq!(h.state().selecting_status().as_deref(), Some(finding));
    assert!(h.query_by_label_contains(finding).is_some(), "said in the status line");

    hover_map(&mut h, [0.0, 0.0]);
    assert_eq!(h.state().canvas_hover(), None, "hover shows nothing while pending");
    click_map(&mut h, [0.0, 0.0], Modifiers::NONE);
    assert!(selected(&h).is_empty(), "a click selects nothing");
    assert!(said(&h).contains(finding), "and says why: {}", said(&h));
    press(&mut h, Modifiers::NONE, Key::V);
    press(&mut h, Modifiers::NONE, Key::Space);
    assert!(selected(&h).is_empty(), "nor does Space at the cursor");
    assert!(said(&h).contains(finding), "{}", said(&h));

    press(&mut h, Modifiers::NONE, Key::Escape);
    assert!(said(&h).starts_with("Finding objects stopped"), "Escape stops the build: {}", said(&h));
    assert!(h.state().selecting_status().is_some_and(|s| s.starts_with("Finding objects stopped")));
    click_map(&mut h, [0.0, 0.0], Modifiers::NONE);
    assert_eq!(h.state().selecting_status().as_deref(), Some(finding), "a click starts it again");

    h.state_mut().hold_index_builds(false);
    until_index(&mut h);
    assert_eq!(selected(&h), vec![a], "{}", said(&h));

    // Zoomed in (a zoom in keeps the index), an edit builds one for the zoomed view only; a pan
    // past its area pauses pointer selection again until the next one is built.
    for _ in 0..4 {
        press(&mut h, CMD, Key::Equals);
    }
    place_at(&mut h, 20.0, 20.0, "Knott");
    until_index(&mut h);
    h.state_mut().hold_index_builds(true);
    let from = canvas_rect(&h).center();
    for _ in 0..3 {
        drag_with(&mut h, PointerButton::Middle, from, Vec2::new(-500.0, 0.0));
    }
    assert_eq!(h.state().selecting_status().as_deref(), Some(finding), "a pan past the index's area");
    h.state_mut().hold_index_builds(false);
    until_index(&mut h);
}

/// Clicks made while the hit index is built again after an edit are made in order once it is
/// ready, a Shift-click adding to the click before it, another edit meanwhile dropping none; a
/// click without Shift starts anew, and Escape drops what waits.
#[test]
fn clicks_made_while_the_index_rebuilds_select_once_it_is_ready() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    let a = place_at(&mut h, 0.0, 0.0, "Fell");
    let b = place_at(&mut h, 300.0, 0.0, "Tarn");
    let c = place_at(&mut h, -300.0, 0.0, "Scar");
    press(&mut h, Modifiers::NONE, Key::V);
    until_index(&mut h);
    let (pa, pb, pc) = ([0.0, 0.0], [300.0, 0.0], [-300.0, 0.0]);

    h.state_mut().hold_index_builds(true);
    place_at(&mut h, 0.0, 400.0, "Knott");
    click_map(&mut h, pc, Modifiers::NONE);
    click_map(&mut h, pa, Modifiers::NONE);
    click_map(&mut h, pb, Modifiers::SHIFT);
    place_at(&mut h, 0.0, -400.0, "Rigg");
    assert!(selected(&h).is_empty(), "nothing is selected before the index is ready");
    h.state_mut().hold_index_builds(false);
    until_index(&mut h);
    let mut both = selected(&h);
    both.sort_unstable();
    assert_eq!(both, vec![a, b], "the last plain click and the Shift-click after it: {}", said(&h));
    assert!(said(&h).contains("Tarn"), "and says what the last one did: {}", said(&h));

    h.state_mut().hold_index_builds(true);
    place_at(&mut h, 400.0, 400.0, "Pike");
    click_map(&mut h, pc, Modifiers::NONE);
    press(&mut h, Modifiers::NONE, Key::Escape);
    h.state_mut().hold_index_builds(false);
    click_map(&mut h, pa, Modifiers::SHIFT);
    until_index(&mut h);
    assert!(!selected(&h).contains(&c), "Escape dropped the click that waited");
}

/// Runs frames until no worker of the canvas runs (a build, a box's check, one stopped and not yet
/// exited).
fn until_idle(h: &mut Harness<'_, Editor>) {
    let idle = step_until(h, |h| !h.state().canvas_working());
    assert!(idle, "a canvas worker still runs: {:?}, {:?}", h.state().selecting_status(), h.state().said());
    h.run_steps(2);
}

/// Draws a box from `a` to `b` (map units) with the primary button, from empty paper.
fn box_map(h: &mut Harness<'_, Editor>, a: [f64; 2], b: [f64; 2]) {
    let (from, to) = (h.state().screen_of(a), h.state().screen_of(b));
    drag_with(h, PointerButton::Primary, from, to - from);
}

/// Review round 1 (finding 1): an edit while a box is checked (its worker held) stops the box and
/// says so; what the worker holds, the index it reads and the map pinned in the session's ledger,
/// stays counted until it exits, though a newer view replaced that index; then it is let go.
#[test]
fn an_edit_while_a_box_is_checked_keeps_what_it_holds_counted_until_it_exits() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    place_at(&mut h, -200.0, -400.0, "Ash Fell");
    place_at(&mut h, 200.0, -400.0, "Birk Fell");
    until_index(&mut h);
    let index = h.state().canvas_select_bytes();
    assert!(index > 0, "the index is counted");
    h.state_mut().hold_index_builds(true);
    box_map(&mut h, [-400.0, -600.0], [400.0, -250.0]);
    assert_eq!(h.state().selecting_status().as_deref(), Some("Finding what the box holds…"));

    h.state_mut().run("symbol.place", serde_json::json!({"slot":"terrain.mountain","x":0,"y":-800}));
    until_committed(&mut h);
    assert!(said(&h).contains("The map changed while the box was checked"), "{}", said(&h));
    let memory = h.state().session().memory();
    assert!(memory.pinned > 0, "the box's map stays pinned while its worker runs: {memory:?}");
    let held = h.state().canvas_select_bytes();
    assert!(held >= index, "the stopped box's index stays counted: {held} of {index}");
    assert!(h.state().session().memory().caches >= held, "as caches");

    // Pan in hand, so no index is built after: once the worker exits, what it held goes.
    h.get_by_label_contains("Pan, moves").click();
    h.run_steps(2);
    h.state_mut().hold_index_builds(false);
    until_idle(&mut h);
    assert!(h.state().canvas_select_bytes() < index, "let go once the worker exits: {}", h.state().canvas_select_bytes());
    assert!(selected(&h).is_empty(), "the stopped box selected nothing");
}

/// Review round 1 (finding 2): a click while a box is checked (its worker held) supersedes the box:
/// once the worker is let go, its result does not overwrite the newer selection.
#[test]
fn a_newer_click_while_a_box_is_checked_is_not_overwritten_by_it() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    let a = place_at(&mut h, -200.0, -400.0, "Ash Fell");
    place_at(&mut h, 200.0, -400.0, "Birk Fell");
    until_index(&mut h);
    h.state_mut().hold_index_builds(true);
    box_map(&mut h, [-400.0, -600.0], [400.0, -250.0]);
    assert_eq!(h.state().selecting_status().as_deref(), Some("Finding what the box holds…"));
    click_map(&mut h, [-200.0, -400.0], Modifiers::NONE);
    assert_eq!(selected(&h), vec![a]);
    h.state_mut().hold_index_builds(false);
    until_idle(&mut h);
    assert_eq!(selected(&h), vec![a], "the older box does not overwrite the click: {}", said(&h));
    assert_eq!(said(&h), "Selected Ash Fell, symbol. Entered Terrain.", "and says nothing over it");
}

/// Review round 2 (ruling 5): a box released while an edit is pending waits, and says so, until
/// the view is the committed one, so the snapshot its worker reads is the map the session pins.
/// After an undo it starts there and selects.
#[test]
fn a_box_over_a_pending_edit_waits_for_the_committed_view() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    let a = place_at(&mut h, -200.0, -400.0, "Ash Fell");
    let b = place_at(&mut h, 200.0, -400.0, "Birk Fell");
    until_index(&mut h);
    let (from, to) = (h.state().screen_of([-400.0, -600.0]), h.state().screen_of([400.0, -250.0]));
    h.event(Event::PointerMoved(from));
    h.step();
    h.event(Event::PointerButton { pos: from, button: PointerButton::Primary, pressed: true, modifiers: Modifiers::NONE });
    h.step();
    for k in 1..=4 {
        h.event(Event::PointerMoved(from + (to - from) * (k as f32 / 4.0)));
        h.step();
    }
    // An edit admitted just before the release: it is pending on the release's frame.
    h.state_mut().run("symbol.place", serde_json::json!({"slot":"terrain.mountain","x":0,"y":-800}));
    h.event(Event::PointerButton { pos: to, button: PointerButton::Primary, pressed: false, modifiers: Modifiers::NONE });
    h.step();
    assert_eq!(h.state().selecting_status().as_deref(), Some("The box waits for the edits under way to be applied…"));
    assert!(selected(&h).is_empty());
    // Undone while still pending (withdrawn): the view is the committed one again.
    h.state_mut().undo();
    until_idle(&mut h);
    assert_eq!(selected(&h), vec![a, b], "{}", said(&h));
    assert_eq!(said(&h), "Selected 2 objects.");
}

/// Review round 2 (ruling 6): the map replaced while a box is checked (its worker held): the editor
/// keeps the worker, and counts what it holds with the new map's caches, until it exits.
#[test]
fn replacing_the_map_while_a_box_is_checked_keeps_what_it_holds_counted() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    place_at(&mut h, -200.0, -400.0, "Ash Fell");
    place_at(&mut h, 200.0, -400.0, "Birk Fell");
    until_index(&mut h);
    let index = h.state().canvas_select_bytes();
    h.state_mut().hold_index_builds(true);
    box_map(&mut h, [-400.0, -600.0], [400.0, -250.0]);
    assert_eq!(h.state().selecting_status().as_deref(), Some("Finding what the box holds…"));

    h.state_mut().run("map.new", serde_json::json!({"kind":"world"}));
    h.state_mut().answer_close(fantasymapcraft_ui_egui::CloseChoice::DontSave);
    h.run_steps(3);
    let held = h.state().canvas_select_bytes();
    assert!(held >= index, "the old canvas's box worker stays counted: {held} of {index}");
    // The new map's caches, with every tile on screen drawn: they hold it now, and not once it exits.
    let drawn = |h: &mut Harness<'_, Editor>| {
        assert!(step_until(h, |h| !h.state().canvas_wants_frame()), "the new map's tiles were drawn");
        h.state().session().memory().caches
    };
    h.get_by_label_contains("Pan, moves").click();
    h.run_steps(2);
    let during = drawn(&mut h);
    h.state_mut().hold_index_builds(false);
    until_idle(&mut h);
    let after = drawn(&mut h);
    assert!(during.saturating_sub(after) >= index, "the new map's caches count it until it exits: {during} then {after}");
    assert!(h.state().canvas_select_bytes() < index, "let go once it exits: {}", h.state().canvas_select_bytes());
}

/// Review round 2 (ruling 7): a first box holding a realm and a river checks them whole, which
/// fills the payload extents while its worker runs; what is counted meanwhile covers what the
/// extents hold once it is done.
#[test]
fn a_first_box_holding_a_realm_and_a_river_counts_its_extents_while_it_runs() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    for (tool, params) in [
        ("land.fill_polygon", serde_json::json!({"rings": [[[-900, -900], [900, -900], [900, 900], [-900, 900]]]})),
        ("realm.draw", serde_json::json!({"name": "Hollin", "colour": "realm_2", "rings": [[[-300, -300], [-120, -300], [-120, -120], [-300, -120]]]})),
        ("river.draw", serde_json::json!({"steps": [[100, -300], [180, -250], [260, -200]], "seed": 3})),
    ] {
        h.state_mut().run(tool, params);
        until_committed(&mut h);
    }
    until_index(&mut h);
    // What marks each of them is made as it is first selected, and is no part of the box's work.
    for layer in ["Water", "Realms"] {
        tab(&mut h, layer);
        press(&mut h, CMD, Key::A);
        h.run_steps(3);
        assert_eq!(selected(&h).len(), 1, "{layer}: {}", said(&h));
        press(&mut h, Modifiers::NONE, Key::Escape);
    }
    tab(&mut h, "Land");
    let before = h.state().canvas_select_bytes();
    h.state_mut().hold_index_builds(true);
    box_map(&mut h, [-500.0, -500.0], [500.0, 0.0]);
    assert_eq!(h.state().selecting_status().as_deref(), Some("Finding what the box holds…"));
    let charged = h.state().canvas_select_bytes();
    h.state_mut().hold_index_builds(false);
    until_idle(&mut h);
    let after = h.state().canvas_select_bytes();
    assert!(!selected(&h).is_empty(), "{}", said(&h));
    assert!(after > before, "the realm and river were checked whole, filling the extents: {after} of {before}");
    assert!(charged >= after, "counted while it ran: {charged}, after: {after}");
}

/// Review round 2 (ruling 8): while four stopped boxes' workers still run (held), a new box waits
/// and says so; once they exit it starts and selects.
#[test]
fn while_stopped_boxes_still_run_a_new_box_waits_and_says_so() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    let a = place_at(&mut h, -200.0, -400.0, "Ash Fell");
    let b = place_at(&mut h, 200.0, -400.0, "Birk Fell");
    until_index(&mut h);
    h.state_mut().hold_index_builds(true);
    for _ in 0..4 {
        box_map(&mut h, [-400.0, -600.0], [400.0, -250.0]);
        assert_eq!(h.state().selecting_status().as_deref(), Some("Finding what the box holds…"));
        press(&mut h, Modifiers::NONE, Key::Escape);
        assert_eq!(said(&h), "Box selection cancelled; the selection is as it was.");
    }
    box_map(&mut h, [-400.0, -600.0], [400.0, -250.0]);
    assert_eq!(h.state().selecting_status().as_deref(), Some("The box waits for earlier boxes to stop…"));
    h.state_mut().hold_index_builds(false);
    until_idle(&mut h);
    assert_eq!(selected(&h), vec![a, b], "{}", said(&h));
}

/// D159 (review ruling 9): a realm drawn over a town. With Places active, a click on the town
/// selects the town though the realm is drawn above it; where only the realm is under the pointer,
/// the click selects the realm and enters Realms. The hover names what the click then selects.
#[test]
fn a_click_prefers_the_active_layer_and_the_hover_agrees() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    let run = |h: &mut Harness<'_, Editor>, tool: &str, params: serde_json::Value| {
        h.state_mut().run(tool, params);
        until_committed(h);
        h.state().session().map().unwrap().max_id().unwrap()
    };
    run(&mut h, "land.fill_polygon", serde_json::json!({"rings": [[[-900, -900], [900, -900], [900, 900], [-900, 900]]]}));
    let town = run(&mut h, "symbol.place", serde_json::json!({"slot":"settlement.town","x":0,"y":-300,"scale":8,"seed":1,"core":"world.places"}));
    run(&mut h, "object.rename", serde_json::json!({"id": town.raw(), "name": "Vey"}));
    let realm =
        run(&mut h, "realm.draw", serde_json::json!({"name": "Hollin", "colour": "realm_2", "rings": [[[-400, -600], [400, -600], [400, 0], [-400, 0]]]}));
    until_index(&mut h);
    tab(&mut h, "Places");

    hover_map(&mut h, [0.0, -300.0]);
    assert_eq!(h.state().canvas_hover(), Some("Vey, symbol · Places"), "the active layer's town, under the realm");
    click_map(&mut h, [0.0, -300.0], Modifiers::NONE);
    assert_eq!(selected(&h), vec![town]);
    assert_eq!(said(&h), "Selected Vey, symbol.");

    hover_map(&mut h, [250.0, -100.0]);
    assert_eq!(h.state().canvas_hover(), Some("Hollin, realm · Realms"), "nothing of Places there: the realm");
    click_map(&mut h, [250.0, -100.0], Modifiers::NONE);
    assert_eq!(selected(&h), vec![realm]);
    assert_eq!(said(&h), "Selected Hollin, realm. Entered Realms.");
}

// ---- selection shapes on the canvas (R5 V2d) -----------------------------------------------

/// What `object.within` gives for `ring` (map units) on the editor's map, asked as an agent asks
/// it (a session of its own over a copy of the map, look and packs): the ids it selects, and the
/// locked ones it leaves out.
fn within(
    h: &Harness<'_, Editor>,
    ring: &[[f64; 2]],
    layers: Option<Vec<u64>>,
) -> (BTreeSet<fantasymapcraft_base::ObjectId>, BTreeSet<fantasymapcraft_base::ObjectId>) {
    let (map, look) = (h.state().session().map().unwrap().clone(), h.state().session().look().cloned());
    let mut s = fantasymapcraft_engine::Session::with_map(map, look).unwrap().with_packs(fantasymapcraft_tools::packs::development_packs().unwrap());
    let mut params = serde_json::json!({ "ring": ring });
    if let Some(layers) = layers {
        params["layers"] = serde_json::json!(layers);
    }
    let authority = fantasymapcraft_engine::Authority::without_files(fantasymapcraft_engine::Caller::Mcp);
    let out = fantasymapcraft_tools::registry()
        .unwrap()
        .invoke(&mut s, "object.within", params, &authority, &fantasymapcraft_derive::CancelToken::new(), &fantasymapcraft_derive::NoProgress)
        .unwrap();
    let ids =
        |key: &str| out.value[key].as_array().unwrap().iter().map(|o| fantasymapcraft_base::ObjectId::from_raw(o["id"].as_u64().unwrap()).unwrap()).collect();
    (ids("objects"), ids("locked"))
}

/// A primary drag through the map points `path`, one move a frame, with `modifiers` held.
pub(crate) fn drag_map(h: &mut Harness<'_, Editor>, path: &[[f64; 2]], modifiers: Modifiers) {
    let at: Vec<Pos2> = path.iter().map(|p| h.state().screen_of(*p)).collect();
    h.event(Event::ModifiersChanged(modifiers));
    h.event(Event::PointerMoved(at[0]));
    h.step();
    h.event(Event::PointerButton { pos: at[0], button: PointerButton::Primary, pressed: true, modifiers });
    h.step();
    for p in &at[1..] {
        h.event(Event::PointerMoved(*p));
        h.step();
    }
    h.event(Event::PointerButton { pos: at[at.len() - 1], button: PointerButton::Primary, pressed: false, modifiers });
    h.step();
    h.event(Event::ModifiersChanged(Modifiers::NONE));
    h.run_steps(2);
}

/// A primary double-click at the map point `p`. The harness runs each queued event as a frame of
/// 0.25 s, so egui's double-click delay is widened for it (and put back after).
pub(crate) fn double_click_map(h: &mut Harness<'_, Editor>, p: [f64; 2]) {
    let pos = h.state().screen_of(p);
    let delay = h.ctx.options(|o| o.input_options.max_double_click_delay);
    h.ctx.options_mut(|o| o.input_options.max_double_click_delay = 1.0);
    h.event(Event::PointerMoved(pos));
    h.step();
    for pressed in [true, false, true, false] {
        h.event(Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE });
    }
    h.step();
    h.run_steps(2);
    h.ctx.options_mut(|o| o.input_options.max_double_click_delay = delay);
}

/// Whether the left-out card shows (its group and its title share the name).
fn card_shown(h: &Harness<'_, Editor>) -> bool {
    h.query_all_by_label("Left out of the selection").next().is_some()
}

fn selected_set(h: &Harness<'_, Editor>) -> BTreeSet<fantasymapcraft_base::ObjectId> {
    selected(h).into_iter().collect()
}

/// The user-layer ids of the core layer `kind`, as `object.within` takes them.
fn layer_ids(h: &Harness<'_, Editor>, kind: fantasymapcraft_doc::CoreKind) -> Vec<u64> {
    h.state().session().map().unwrap().layer(kind).unwrap().nodes.iter().map(|n| n.id.0.raw()).collect()
}

/// Land over most of the map, so a shape can start anywhere on it (the ground).
fn ground(h: &mut Harness<'_, Editor>) {
    h.state_mut().run("land.fill_polygon", serde_json::json!({"rings": [[[-900, -900], [900, -900], [900, 900], [-900, 900]]]}));
    until_committed(h);
}

/// E1.2, Q2, C3–C4: a lasso, a lasso with Alt and a polygon of clicks each select what
/// `object.within` selects for the same ring (with the active layer's ids for Alt). The lasso is a
/// U: the symbol in its notch lies inside its bounds but not inside it, and is not selected.
#[test]
fn a_shape_drawn_by_pointer_selects_what_object_within_selects() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    small_symbol_scene(&mut h);
    ground(&mut h);
    let a = place_at(&mut h, -400.0, -400.0, "Ash Fell");
    let b = place_at(&mut h, 400.0, -400.0, "Birk Fell");
    place_at(&mut h, 0.0, -350.0, "Notch Fell");
    place_at(&mut h, 780.0, 0.0, "Far Fell");
    h.state_mut().run("symbol.place", serde_json::json!({"slot":"settlement.town","x":0,"y":400,"seed":1,"core":"world.places"}));
    until_committed(&mut h);
    let town = h.state().session().map().unwrap().max_id().unwrap();
    until_index(&mut h);
    tab(&mut h, "Terrain");

    click(&mut h, "Lasso, selection shape");
    assert_eq!(said(&h), "Lasso: Drag round what to select.");
    let u = [[-600.0, -650.0], [-200.0, -650.0], [-200.0, 100.0], [200.0, 100.0], [200.0, -650.0], [600.0, -650.0], [600.0, 650.0], [-600.0, 650.0]];
    drag_map(&mut h, &u, Modifiers::NONE);
    until_idle(&mut h);
    let (agent, _) = within(&h, &u, None);
    assert_eq!(selected_set(&h), agent, "{}", said(&h));
    assert_eq!(agent, BTreeSet::from([a, b, town]), "the arms and the base; not the notch, not past it");
    assert_eq!(said(&h), "Selected 3 objects.");

    // Alt keeps the lasso to the active layer, as `object.within` with that layer's ids.
    drag_map(&mut h, &u, Modifiers::ALT);
    until_idle(&mut h);
    let (agent, _) = within(&h, &u, Some(layer_ids(&h, fantasymapcraft_doc::CoreKind::WorldTerrain)));
    assert_eq!(selected_set(&h), agent, "{}", said(&h));
    assert_eq!(agent, BTreeSet::from([a, b]), "the town in Places is not Terrain's");
    assert_eq!(said(&h), "Selected 2 objects. Searched in “Terrain” only.", "the limit is said");

    // A polygon placed by clicks on the ground, closed by a double-click on its first point: its
    // first click closes it, and the second begins nothing (review round 1).
    click(&mut h, "Polygon, selection shape");
    let square = [[250.0, -550.0], [550.0, -550.0], [550.0, -250.0], [250.0, -250.0]];
    for p in square {
        click_map(&mut h, p, Modifiers::NONE);
    }
    assert_eq!(said(&h), "Point 4 placed.");
    double_click_map(&mut h, square[0]);
    until_idle(&mut h);
    assert!(h.state().canvas_selection_polygon().is_empty(), "no new polygon begun");
    let (agent, _) = within(&h, &square, None);
    assert_eq!(selected_set(&h), agent, "{}", said(&h));
    assert_eq!(agent, BTreeSet::from([b]));
    assert_eq!(said(&h), "Selected Birk Fell, symbol.");

    // In Polygon mode with no polygon begun, a left-drag draws a box (D157).
    box_map(&mut h, [-550.0, -650.0], [-250.0, -150.0]);
    until_idle(&mut h);
    assert_eq!(selected_set(&h), BTreeSet::from([a]), "{}", said(&h));
}

/// E1.2, Q5: a box round a symbol, a locked symbol and a town in the locked Places layer selects
/// the first only; the other two are left out as `object.within` leaves them, named with what locks
/// each on a card (reached by Tab, closed by Enter, the canvas keeping the keyboard after) and in
/// the announcement. Ctrl A leaves the locked symbol out of the layer's objects the same way.
#[test]
fn locked_objects_inside_a_shape_are_left_out_named_and_announced() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    ground(&mut h);
    let a = place_at(&mut h, -300.0, -400.0, "Ash Fell");
    let b = place_at(&mut h, 0.0, -400.0, "Birk Fell");
    h.state_mut().run("object.set_locked", serde_json::json!({"ids":[b.raw()],"locked":true}));
    until_committed(&mut h);
    h.state_mut().run("symbol.place", serde_json::json!({"slot":"settlement.town","x":300,"y":-400,"seed":1,"core":"world.places"}));
    until_committed(&mut h);
    let town = h.state().session().map().unwrap().max_id().unwrap();
    h.state_mut().run("object.rename", serde_json::json!({"id":town.raw(),"name":"Vey"}));
    until_committed(&mut h);
    h.state_mut().run("layer.set_locked", serde_json::json!({"core":"world.places","on":true}));
    until_committed(&mut h);
    until_index(&mut h);
    tab(&mut h, "Terrain");

    let corners = [[-550.0, -650.0], [550.0, -650.0], [550.0, -150.0], [-550.0, -150.0]];
    box_map(&mut h, corners[0], corners[2]);
    until_idle(&mut h);
    let (agent, locked) = within(&h, &corners, None);
    assert_eq!(selected_set(&h), agent, "{}", said(&h));
    assert_eq!(agent, BTreeSet::from([a]));
    assert_eq!(locked, BTreeSet::from([b, town]), "object.within leaves the same two out");
    let announced = said(&h);
    assert!(announced.starts_with("Selected Ash Fell, symbol. Left out, locked: "), "{announced}");
    assert!(announced.contains("Birk Fell, symbol") && announced.contains("Vey, symbol"), "both named: {announced}");
    assert!(card_shown(&h), "the card");
    assert!(h.query_by_label("Birk Fell, symbol: it is locked").is_some(), "its own lock");
    assert!(h.query_by_label("Vey, symbol: Places is locked").is_some(), "its layer's lock");

    // The card by keyboard: Tab from the canvas reaches its Close; Enter closes it, and the canvas
    // has the keyboard back.
    assert!(canvas_focused(&h));
    let close = "Close, the list of what was left out";
    for _ in 0..4 {
        if h.get_by_label(close).accesskit_node().is_focused() {
            break;
        }
        press(&mut h, Modifiers::NONE, Key::Tab);
    }
    assert!(h.get_by_label(close).accesskit_node().is_focused(), "Tab reaches the card");
    press(&mut h, Modifiers::NONE, Key::Enter);
    assert!(!card_shown(&h), "closed");
    assert!(canvas_focused(&h), "the canvas has the keyboard back");
    assert_eq!(selected_set(&h), BTreeSet::from([a]), "closing the card keeps the selection");

    // Ctrl A: Terrain's unlocked objects, the locked one left out, named on the card and said.
    press(&mut h, CMD, Key::A);
    assert_eq!(selected_set(&h), BTreeSet::from([a]), "{}", said(&h));
    assert_eq!(said(&h), "Selected the one object in “Terrain”. Left out, locked: Birk Fell, symbol.");
    assert!(h.query_by_label("Birk Fell, symbol: it is locked").is_some(), "on the card");
    // The next gesture puts the card away.
    press(&mut h, Modifiers::NONE, Key::Escape);
    assert!(!card_shown(&h));
}

/// Rule 21, 03b §12: the shape switch is reached by F6 and moved by the arrows; with the canvas
/// keeping the keyboard, Enter places polygon points at the keyboard cursor (the canvas's name
/// counts them), Backspace takes one back, Escape cancels, and Ctrl Enter closes the polygon and
/// selects what is inside, said.
#[test]
fn a_polygon_selection_is_made_by_keyboard_alone() {
    let m = Machine::new();
    let mut h = m.editor();
    start_empty_by_keyboard(&mut h);
    ground(&mut h);
    let a = place_at(&mut h, -200.0, -400.0, "Ash Fell");
    let b = place_at(&mut h, 200.0, -400.0, "Birk Fell");
    place_at(&mut h, 0.0, 300.0, "Cold Fell");
    until_index(&mut h);
    press(&mut h, Modifiers::NONE, Key::V);
    assert!(canvas_focused(&h), "V gives the canvas the keyboard");

    // Shift F6 from the canvas: the context bar, on the chosen mode; the arrow moves the choice.
    press(&mut h, Modifiers::SHIFT, Key::F6);
    let radio = |h: &Harness<'_, Editor>, name: &str| {
        let label = format!("{name}, selection shape");
        let n = h.get_by_label(&label);
        let node = n.accesskit_node();
        (node.is_focused(), node.toggled() == Some(egui::accesskit::Toggled::True))
    };
    assert_eq!(radio(&h, "Box"), (true, true), "F6 lands on the chosen mode");
    press(&mut h, Modifiers::NONE, Key::ArrowRight);
    assert_eq!(radio(&h, "Polygon"), (true, true), "the arrow moves focus and choice together");
    assert!(said(&h).starts_with("Polygon: "), "{}", said(&h));
    press(&mut h, Modifiers::NONE, Key::F6);
    assert!(canvas_focused(&h), "F6 on to the canvas");

    // The cursor starts at the map's centre; the arrows move it 16 points a press.
    let per = f64::from(h.state().screen_of([100.0, 0.0]).x - h.state().screen_of([0.0, 0.0]).x) / 100.0;
    let mut cursor = [0.0, 0.0];
    let mut go = |h: &mut Harness<'_, Editor>, to: [f64; 2]| {
        for (axis, less, more) in [(0, Key::ArrowLeft, Key::ArrowRight), (1, Key::ArrowUp, Key::ArrowDown)] {
            let presses = ((to[axis] - cursor[axis]) * per / 16.0).round() as i64;
            for _ in 0..presses.unsigned_abs() {
                press(h, Modifiers::NONE, if presses < 0 { less } else { more });
            }
            cursor[axis] += presses as f64 * 16.0 / per;
        }
    };
    // Escape cancels a polygon begun.
    go(&mut h, [-450.0, -650.0]);
    press(&mut h, Modifiers::NONE, Key::Enter);
    assert!(said(&h).starts_with("Polygon: first point placed."), "{}", said(&h));
    press(&mut h, Modifiers::NONE, Key::Escape);
    assert_eq!(said(&h), "Polygon cancelled.");
    assert!(selected(&h).is_empty());

    for (i, p) in [[-450.0, -650.0], [450.0, -650.0], [450.0, -150.0], [0.0, 0.0], [-450.0, -150.0]].into_iter().enumerate() {
        go(&mut h, p);
        press(&mut h, Modifiers::NONE, Key::Enter);
        if i == 3 {
            // One too many: taken back.
            press(&mut h, Modifiers::NONE, Key::Backspace);
            assert_eq!(said(&h), "Point removed: 3 left.");
        }
    }
    let name = h.get_by_role(egui::accesskit::Role::Canvas).accesskit_node().label().unwrap_or_default();
    assert!(name.contains("selection polygon of 4 points"), "{name}");
    press(&mut h, CMD, Key::Enter);
    until_idle(&mut h);
    assert_eq!(selected_set(&h), BTreeSet::from([a, b]), "{}", said(&h));
    assert_eq!(said(&h), "Selected 2 objects.");
    assert!(canvas_focused(&h), "the canvas keeps the keyboard");
}

/// Review round 1 (P1): a polygon whose points lie past the area the index searches (placed at one
/// zoom, closed at another) is clipped to that area, not clamped point by point. The reviewer's
/// triangle: its part in the area is the small corner triangle, which holds the near town; the far
/// town lies only inside what clamping its points would hold, and is not selected. The result is
/// `object.within`'s for the clipped ring, and the cut is said.
#[test]
fn a_polygon_reaching_past_the_area_searched_is_clipped_to_it() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    small_symbol_scene(&mut h);
    // A marker far off; renaming it is an edit, which builds the index for the view in hand (a
    // zoom in alone keeps the wider index, whose area still holds the view).
    let marker = place_at(&mut h, -1500.0, 1500.0, "Far Fell");
    let rebuild = |h: &mut Harness<'_, Editor>, name: &str| {
        h.state_mut().run("object.rename", serde_json::json!({"id": marker.raw(), "name": name}));
        until_committed(h);
        until_index(h);
    };
    // Four steps in: an area searched well inside the sheet.
    let zoom = |h: &mut Harness<'_, Editor>, key: Key| {
        for _ in 0..4 {
            press(h, CMD, key);
        }
        until_index(h);
    };
    zoom(&mut h, Key::Equals);
    rebuild(&mut h, "Fell 1");
    let area = h.state().canvas_index_area().expect("an index serves the view");
    let mu = |q: i64| q as f64 / 1024.0;
    let (x0, y0) = (mu(area.min().x), mu(area.min().y));
    let a = mu((area.max().x - area.min().x).min(area.max().y - area.min().y)) / 4.0;
    let town = |h: &mut Harness<'_, Editor>, x: f64, y: f64| {
        h.state_mut().run("symbol.place", serde_json::json!({"slot":"settlement.town","x":x,"y":y,"seed":1,"core":"world.places"}));
        until_committed(h);
        h.state().session().map().unwrap().max_id().unwrap()
    };
    let near = town(&mut h, x0 + 0.2 * a, y0 + 0.2 * a);
    town(&mut h, x0 + 0.6 * a, y0 + 0.6 * a);

    // The points placed at a wider view, where they are on screen; the polygon closed zoomed in.
    zoom(&mut h, Key::Minus);
    click(&mut h, "Polygon, selection shape");
    let triangle = [[x0 - 2.0 * a, y0 - 2.0 * a], [x0 - 2.0 * a, y0 + 3.0 * a], [x0 + 3.0 * a, y0 - 2.0 * a]];
    for p in triangle {
        click_map(&mut h, p, Modifiers::NONE);
    }
    assert_eq!(said(&h), "Point 3 placed.");
    zoom(&mut h, Key::Equals);
    rebuild(&mut h, "Fell 2");
    assert_eq!(h.state().canvas_index_area(), Some(area), "the same area searched");
    assert!(
        triangle
            .iter()
            .all(|p| !area
                .contains(fantasymapcraft_geom::GridPoint::from_mu(fantasymapcraft_base::units::Mu(p[0]), fantasymapcraft_base::units::Mu(p[1])).unwrap())),
        "every point past it"
    );
    assert!(canvas_focused(&h));
    press(&mut h, CMD, Key::Enter);
    until_idle(&mut h);
    let clipped = [[x0, y0], [x0 + a, y0], [x0, y0 + a]];
    let (agent, _) = within(&h, &clipped, None);
    assert_eq!(agent, BTreeSet::from([near]), "object.within on the clipped ring");
    assert_eq!(selected_set(&h), agent, "the far town is not selected: {}", said(&h));
    assert!(said(&h).ends_with("Only the part of the shape in view was searched."), "{}", said(&h));
}

// ---- Properties and the selection's actions (R5 V2f) -----------------------------------------

/// The name of the control that has the keyboard.
pub(crate) fn focused_label(h: &Harness<'_, Editor>) -> Option<String> {
    h.query_by(|n| n.is_focused()).map(|n| n.accesskit_node().label().unwrap_or_default().to_owned())
}

/// Presses Tab past the Terrain tray's four spray brushes (R5 V5b1), which come before its other
/// tools.
pub(crate) fn tab_past_spray_brushes(h: &mut Harness<'_, Editor>) {
    // The four and the eraser.
    for _ in 0..5 {
        press(h, Modifiers::NONE, Key::Tab);
    }
}

/// The key that takes the tab `layer`, with Alt: by its place in the row.
pub(crate) fn tab_key(h: &Harness<'_, Editor>, layer: &str) -> Key {
    let named = h.get_by_label_contains(&format!("{layer}, layer ")).accesskit_node().label().unwrap_or_default();
    let nth: usize = named.split(", layer ").nth(1).and_then(|s| s.split(' ').next()).unwrap().parse().unwrap();
    [Key::Num1, Key::Num2, Key::Num3, Key::Num4, Key::Num5, Key::Num6, Key::Num7, Key::Num8][nth - 1]
}

/// Presses Tab until the control whose name starts with `prefix` has the keyboard.
pub(crate) fn tab_to(h: &mut Harness<'_, Editor>, prefix: &str) {
    for _ in 0..80 {
        if focused_label(h).is_some_and(|l| l.starts_with(prefix)) {
            return;
        }
        press(h, Modifiers::NONE, Key::Tab);
    }
    panic!("Tab never reached {prefix}: {:?}", focused_label(h));
}

/// Whether Properties shows `text`, a heading, a label or a line.
fn shows(h: &Harness<'_, Editor>, text: &str) -> bool {
    h.query_all_by_label(text).next().is_some()
}

/// Places a development symbol at `(x, y)` in the core layer `core`, named `name`; its id.
fn place_in(h: &mut Harness<'_, Editor>, x: f64, y: f64, name: &str, core: &str) -> fantasymapcraft_base::ObjectId {
    h.state_mut().run("symbol.place", serde_json::json!({"slot":"terrain.mountain","x":x,"y":y,"core":core}));
    until_committed(h);
    let id = h.state().session().map().unwrap().max_id().unwrap();
    h.state_mut().run("object.rename", serde_json::json!({"id":id.raw(),"name":name}));
    until_committed(h);
    id
}

/// The layer node holding object `id`.
fn node_of(e: &Editor, id: fantasymapcraft_base::ObjectId) -> Option<fantasymapcraft_doc::LayerId> {
    let map = e.session().map()?;
    map.layers().iter().flat_map(|c| &c.nodes).find(|n| n.objects().contains(&id)).map(|n| n.id)
}

/// A symbol's anchor, in quanta.
fn anchor(e: &Editor, id: fantasymapcraft_base::ObjectId) -> (i64, i64) {
    match e.session().map().unwrap().object(id).unwrap().payload() {
        fantasymapcraft_doc::Payload::Instance { xform, .. } => (xform.x, xform.y),
        other => panic!("not a symbol: {other:?}"),
    }
}

/// U3, C11: with nothing selected Properties shows the tool's settings (Select has none yet, a
/// brush its size); with one object its name to type, its kind and layer, a symbol's position; with
/// several, what they share and "Mixed" where they differ.
#[test]
fn properties_show_tool_settings_one_object_or_several_with_mixed_values() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    h.state_mut().run("land.fill_polygon", serde_json::json!({"rings": [[[-450, -650], [450, -650], [450, -150], [-450, -150]]]}));
    until_committed(&mut h);
    let (pa, pb) = ([-200.0, -400.0], [200.0, -400.0]);
    place_at(&mut h, pa[0], pa[1], "Ash Fell");
    place_at(&mut h, pb[0], pb[1], "Birk Fell");

    click(&mut h, "Properties ›");
    assert!(!shows(&h, "Settings for what it makes next"), "Select makes nothing");
    let reads = |h: &Harness<'_, Editor>, text: &str| h.query_all_by_value(text).next().is_some();
    assert!(reads(&h, "Shape: Box") && reads(&h, "Only the active layer (Alt): off"), "Select's shape and tick, as on the context bar");
    click(&mut h, "Lasso, selection shape");
    assert!(reads(&h, "Shape: Lasso"), "they follow the context bar's switch");
    click(&mut h, "Box, selection shape");
    // "Properties ›" is on the context bar: F6 moves on from the bar's stop, to the canvas.
    h.get_by_label("Properties ›").focus();
    h.run_steps(2);
    press(&mut h, Modifiers::NONE, Key::F6);
    assert!(canvas_focused(&h), "F6 from Properties › goes on past the context bar: {:?}", focused_label(&h));
    // It stays open as a tool is taken, and is the tool's then.
    press(&mut h, Modifiers::NONE, Key::B);
    assert!(shows(&h, "Settings for what it makes next"));
    assert_eq!(h.query_all_by_role_and_label(egui::accesskit::Role::Slider, "Brush size").count(), 2, "a brush's size, in the sheet as on the context bar");

    press(&mut h, Modifiers::NONE, Key::V);
    until_index(&mut h);
    tab(&mut h, "Terrain");
    click_map(&mut h, pa, Modifiers::NONE);
    let name = sheet_field(&h, "Name").accesskit_node().value().unwrap_or_default().to_owned();
    assert_eq!(name, "Ash Fell", "one object: its name, to type");
    assert!(shows(&h, "symbol · Terrain layer"));
    let x = sheet_field(&h, "X (map units)").accesskit_node().value().unwrap_or_default().to_owned();
    assert_eq!(x, "-200", "a symbol's position, to type");

    click_map(&mut h, pb, Modifiers::SHIFT);
    assert!(shows(&h, "2 objects"));
    assert!(reads(&h, "X (map units): mixed") && shows(&h, "X (map units): mixed"), "what differs is mixed");
    assert!(shows(&h, "2 mountains · Terrain layer") && reads(&h, "Y (map units): -400"), "what they share is shown");
    unfold(&mut h, "Whole layer: Terrain");
    h.get_by_role_and_label(egui::accesskit::Role::TextInput, "Size of all, Terrain");
    assert!(
        h.query_all_by_role(egui::accesskit::Role::TextInput)
            .filter(|n| !n
                .accesskit_node()
                .description()
                .is_some_and(|d| d.contains("gives what is selected this colour") || d.contains("gives them this colour")))
            .all(|n| matches!(n.accesskit_node().label().as_deref(), Some("Map scale" | "Size of all, Terrain" | "Size"))),
        "only map, layer and relative sizes and the symbols' colours are typed for several; name and positions remain read-only"
    );

    tab(&mut h, "Land");
    click_map(&mut h, [0.0, -600.0], Modifiers::SHIFT);
    assert!(shows(&h, "3 objects"), "{}", said(&h));
    let about = h.get_by_label_contains("in 2 layers").accesskit_node();
    assert!(about.value().is_some_and(|l| l.starts_with("2 mountains · ")) && about.description().is_some_and(|d| d.contains("2 mountains · Terrain")));
    assert!(h.query_by_label_contains("X (map units)").is_none(), "no position once the land is in it");
}

/// N-S-10, C9–C11, rule 21: F2 opens Properties at the name, Enter renames; Duplicate and Lock are
/// reached by Tab and pressed by Enter; Ctrl D duplicates and Delete deletes. Each is one command,
/// said in the live region.
#[test]
fn rename_lock_duplicate_and_delete_run_from_properties_by_keyboard() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    let (pa, pb) = ([-200.0, -400.0], [200.0, -400.0]);
    let a = place_at(&mut h, pa[0], pa[1], "Ash Fell");
    let b = place_at(&mut h, pb[0], pb[1], "Birk Fell");
    until_index(&mut h);
    tab(&mut h, "Terrain");
    click_map(&mut h, pa, Modifiers::NONE);
    assert_eq!(selected(&h), vec![a]);

    press(&mut h, Modifiers::NONE, Key::F2);
    assert!(focused_label(&h).is_some_and(|l| l.starts_with("Name")), "F2 gives the name the keyboard: {:?}", focused_label(&h));
    h.event(Event::Text("Mirewood {where}".into()));
    h.run_steps(2);
    // While the name has the keyboard, the selection's keys are the field's: nothing on the map
    // changes, nothing is copied, and the field keeps the keyboard and its text.
    let said_before = said(&h);
    for (modifiers, key) in [(CMD, Key::D), (Modifiers::NONE, Key::Delete), (CMD, Key::C), (CMD, Key::V), (Modifiers::NONE, Key::F2)] {
        press(&mut h, modifiers, key);
        until_committed(&mut h);
        assert_eq!(terrain_symbols(h.state()), 2, "{key:?} in the name field: {}", said(&h));
        assert_eq!(selected(&h), vec![a], "{key:?} in the name field");
        assert!(focused_label(&h).is_some_and(|l| l.starts_with("Name")), "{key:?} keeps the keyboard in the field");
    }
    assert_eq!(said(&h), said_before, "and nothing is said");
    press(&mut h, Modifiers::NONE, Key::Enter);
    until_committed(&mut h);
    let name = |h: &Harness<'_, Editor>, id| h.state().session().map().unwrap().object(id).map(|o| o.name().to_owned());
    assert_eq!(name(&h, a).as_deref(), Some("Mirewood {where}"), "typing replaces the whole name: {}", said(&h));
    assert_eq!(said(&h), "Renamed “Ash Fell, symbol” to “Mirewood {where}”.");
    assert!(focused_label(&h).is_some_and(|l| l.starts_with("Name")), "the keyboard stays on the name");

    tab_to(&mut h, "Duplicate");
    press(&mut h, Modifiers::NONE, Key::Enter);
    until_committed(&mut h);
    assert_eq!(terrain_symbols(h.state()), 3, "{}", said(&h));
    let copy = h.state().session().map().unwrap().max_id().unwrap();
    assert_eq!(node_of(h.state(), copy), node_of(h.state(), a), "the copy is in its original's layer");
    assert!(anchor(h.state(), copy) != anchor(h.state(), a), "and beside it");
    assert_eq!(said(&h), "Duplicated “Mirewood {where}, symbol” beside the original, in the same layer. The copy is selected.");
    assert_eq!(selected(&h), vec![copy], "the copy is selected");
    press(&mut h, CMD, Key::D);
    until_committed(&mut h);
    assert_eq!(terrain_symbols(h.state()), 4, "Ctrl D: {}", said(&h));
    let second = h.state().session().map().unwrap().max_id().unwrap();
    assert_eq!(selected(&h), vec![second], "Ctrl D selects its copy too");

    click(&mut h, "Properties ›");
    click(&mut h, "Properties ›");
    tab_to(&mut h, "Lock");
    press(&mut h, Modifiers::NONE, Key::Enter);
    until_committed(&mut h);
    let locked = |h: &Harness<'_, Editor>, id| h.state().session().map().unwrap().object(id).is_some_and(|o| o.locked());
    assert!(locked(&h, second) && !locked(&h, a), "Lock locks the selection: {}", said(&h));
    assert!(said(&h).starts_with("Locked ") && said(&h).ends_with(": locked objects are not selected."), "{}", said(&h));
    assert!(selected(&h).is_empty(), "locked objects leave the selection");

    // A name typed and left by a click that takes its field away (the selection cleared) is
    // committed, as Tab or Enter would.
    until_index(&mut h);
    click_map(&mut h, pb, Modifiers::NONE);
    assert_eq!(selected(&h), vec![b]);
    press(&mut h, Modifiers::NONE, Key::F2);
    h.event(Event::Text("Birkhow".into()));
    h.run_steps(2);
    click_map(&mut h, [0.0, -800.0], Modifiers::NONE);
    until_committed(&mut h);
    assert_eq!(name(&h, b).as_deref(), Some("Birkhow"), "{}", said(&h));

    until_index(&mut h);
    click_map(&mut h, pb, Modifiers::NONE);
    assert_eq!(selected(&h), vec![b]);
    press(&mut h, Modifiers::NONE, Key::Delete);
    until_committed(&mut h);
    assert!(h.state().session().map().unwrap().object(b).is_none(), "Delete deletes: {}", said(&h));
    assert_eq!(said(&h), "Deleted “Birkhow, symbol”.");
    assert!(selected(&h).is_empty());
    let live = h.get_by_label("Deleted “Birkhow, symbol”.");
    assert_eq!(live.accesskit_node().live(), egui::accesskit::Live::Polite, "said in the live region");
}

/// A selection crossing layers keeps selection order in its bounded announcement, for Copy and
/// Delete alike, while Copy still writes every object's name to the system clipboard, including
/// those it does not say.
#[test]
fn many_objects_across_layers_are_said_by_their_first_names_and_copy_writes_every_name() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    let names = ["Alder", "Birch", "Cedar", "Dogwood", "Elm"];
    let mut ids = Vec::new();
    for (i, name) in names.iter().enumerate() {
        let core = if i % 2 == 0 { "world.places" } else { "world.terrain" };
        ids.push(place_in(&mut h, -400.0 + i as f64 * 200.0, -400.0, name, core));
    }
    until_index(&mut h);
    tab(&mut h, "Terrain");
    for i in [4, 1, 3, 0, 2] {
        click_map(&mut h, [-400.0 + i as f64 * 200.0, -400.0], if i == 4 { Modifiers::NONE } else { Modifiers::SHIFT });
    }
    let ordered = selected(&h);
    assert_eq!(ordered.len(), ids.len());
    let labels: Vec<_> = ordered.iter().map(|id| format!("{}, symbol", names[ids.iter().position(|i| i == id).unwrap()])).collect();
    h.event(Event::Key { key: Key::C, physical_key: None, pressed: true, repeat: false, modifiers: CMD });
    h.step();
    assert!(
        h.output().platform_output.commands.iter().any(|c| matches!(c, egui::OutputCommand::CopyText(text) if text == &labels.join("\n"))),
        "Copy writes every name in selection order"
    );
    h.event(Event::Key { key: Key::C, physical_key: None, pressed: false, repeat: false, modifiers: CMD });
    h.step();
    assert_eq!(said(&h), format!("Copied “{}”, “{}”, “{}” and 2 more.", labels[0], labels[1], labels[2]));
    // Delete names the selection through the bounded path the other selection actions share.
    press(&mut h, Modifiers::NONE, Key::Delete);
    until_committed(&mut h);
    assert!(ids.iter().all(|id| h.state().session().map().unwrap().object(*id).is_none()), "Delete deletes all: {}", said(&h));
    assert_eq!(said(&h), format!("Deleted “{}”, “{}”, “{}” and 2 more.", labels[0], labels[1], labels[2]));
}

/// C8: Ctrl V duplicates what Ctrl C copied, as it is now, each into its own layer, and selects the
/// copies; one deleted since is skipped and named.
#[test]
fn a_paste_duplicates_into_the_same_layer_and_selects_the_copies() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    let (pa, pb) = ([-200.0, -400.0], [200.0, -400.0]);
    let a = place_in(&mut h, pa[0], pa[1], "Ash Fell", "world.terrain");
    let b = place_in(&mut h, pb[0], pb[1], "Kell", "world.places");
    until_index(&mut h);
    tab(&mut h, "Terrain");
    click_map(&mut h, pa, Modifiers::NONE);
    click_map(&mut h, pb, Modifiers::SHIFT);
    assert_eq!(selected(&h), vec![a, b]);
    press(&mut h, CMD, Key::C);
    assert_eq!(said(&h), "Copied “Ash Fell, symbol” and “Kell, symbol”.");

    let before = h.state().session().map().unwrap().max_id().unwrap();
    press(&mut h, CMD, Key::V);
    until_committed(&mut h);
    let map = h.state().session().map().unwrap();
    let copies: Vec<_> = map.layers().iter().flat_map(|c| &c.nodes).flat_map(|n| n.objects().iter().copied()).filter(|id| *id > before).collect();
    assert_eq!(copies.len(), 2, "{}", said(&h));
    for (original, copy) in [(a, copies[0]), (b, copies[1])] {
        assert_eq!(node_of(h.state(), copy), node_of(h.state(), original), "each copy in its original's layer");
        assert!(anchor(h.state(), copy) != anchor(h.state(), original), "beside it");
    }
    let mut held = selected(&h);
    held.sort();
    assert_eq!(held, copies, "the copies are selected: {}", said(&h));
    assert_eq!(said(&h), "Pasted copies of “Ash Fell, symbol” and “Kell, symbol”, each beside its original, in the same layer. The copies are selected.");

    h.state_mut().run("object.delete", serde_json::json!({"ids":[b.raw()]}));
    until_committed(&mut h);
    let before = h.state().session().map().unwrap().max_id().unwrap();
    press(&mut h, CMD, Key::V);
    until_committed(&mut h);
    let map = h.state().session().map().unwrap();
    let again: Vec<_> = map.layers().iter().flat_map(|c| &c.nodes).flat_map(|n| n.objects().iter().copied()).filter(|id| *id > before).collect();
    assert_eq!(again.len(), 1, "only what is still on the map: {}", said(&h));
    assert_eq!(node_of(h.state(), again[0]), node_of(h.state(), a));
    assert!(said(&h).contains("Skipped “Kell, symbol”: deleted since the copy."), "{}", said(&h));

    // Locked since the copy: skipped and named as a deleted one is, not a refusal of the paste.
    h.state_mut().run("object.set_locked", serde_json::json!({"ids":[a.raw()],"locked":true}));
    until_committed(&mut h);
    let before = h.state().session().map().unwrap().max_id().unwrap();
    press(&mut h, CMD, Key::V);
    until_committed(&mut h);
    assert_eq!(h.state().session().map().unwrap().max_id().unwrap(), before, "nothing pasted: {}", said(&h));
    assert!(said(&h).contains("Skipped “Ash Fell, symbol”: locked since the copy."), "{}", said(&h));
}

/// N-S-35: what was copied from one map is pasted into another, in the middle of its view, each paste beside the last, and
/// the copies are selected.
#[test]
fn a_paste_into_another_map_places_what_was_copied() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    let p = [-200.0, -400.0];
    let a = place_at(&mut h, p[0], p[1], "Ash Fell");
    until_index(&mut h);
    click_map(&mut h, p, Modifiers::NONE);
    assert_eq!(selected(&h), vec![a]);
    press(&mut h, CMD, Key::C);
    let first = h.state().session().map().unwrap().meta().id;

    // The first map has unsaved edits (D170), so replacing it asks first.
    start_empty(&mut h);
    click(&mut h, "Don't save");
    set_up(&mut h);
    h.run_steps(2);
    assert!(h.state().session().map().is_some_and(|m| m.meta().id != first), "another map: {}", said(&h));
    let objects = |h: &Harness<'_, Editor>| h.state().session().map().unwrap().layers().iter().flat_map(|c| &c.nodes).map(|n| n.objects().len()).sum::<usize>();
    let before = objects(&h);
    press(&mut h, CMD, Key::V);
    until_committed(&mut h);
    assert_eq!(objects(&h), before + 1, "{}", said(&h));
    let [first] = selected(&h)[..] else { panic!("the copy is selected: {}", said(&h)) };
    assert!(said(&h).starts_with("Pasted “Ash Fell, symbol” in the middle of the view."), "{}", said(&h));
    // A new map is shown whole, its middle in the view's.
    let (x, y) = anchor(h.state(), first);
    let (x, y) = fantasymapcraft_geom::GridPoint::new(x, y).to_mu();
    let (at, middle) = (h.state().screen_of([x.0, y.0]), h.state().screen_of([0.0, 0.0]));
    assert!((at - middle).length() < 2.0, "{at:?} is in the middle, {middle:?}");
    press(&mut h, CMD, Key::V);
    until_committed(&mut h);
    assert_eq!(objects(&h), before + 2, "{}", said(&h));
    let [second] = selected(&h)[..] else { panic!("the copy is selected: {}", said(&h)) };
    assert!(second != first && anchor(h.state(), second) != anchor(h.state(), first), "beside the first");
}

// ---- object nodes (R5 V2e) --------------------------------------------------------------------

/// Opens the Symbols sheet's Sizes, unless they are open.
fn open_sizes(h: &mut Harness<'_, Editor>) {
    if h.query_by_role_and_label(egui::accesskit::Role::SpinButton, "Symbol scale").is_none() {
        h.get_by_label_contains("Sizes: ").click();
        h.run_steps(20);
    }
}

/// Gives the canvas the keyboard by Shift F6 (from a layer's tab, the region before it).
fn to_canvas(h: &mut Harness<'_, Editor>) {
    for _ in 0..8 {
        if canvas_focused(h) {
            return;
        }
        press(h, Modifiers::SHIFT, Key::F6);
    }
    panic!("Shift F6 never reached the canvas: {:?}", focused_label(h));
}

/// The object node with the keyboard: its name, and whether it is selected.
fn focused_object(h: &Harness<'_, Editor>) -> Option<(String, Option<bool>)> {
    let n = h.query_by(|n| n.is_focused())?;
    let n = n.accesskit_node();
    (n.role() == egui::accesskit::Role::ListBoxOption).then(|| (n.label().unwrap_or_default().to_owned(), n.is_selected()))
}

/// Presses Tab until the object node whose name starts with `prefix` has the keyboard.
fn tab_to_object(h: &mut Harness<'_, Editor>, prefix: &str) {
    for _ in 0..40 {
        if focused_object(h).is_some_and(|(name, _)| name.starts_with(prefix)) {
            return;
        }
        press(h, Modifiers::NONE, Key::Tab);
    }
    panic!("Tab never reached the node of {prefix}: {:?}", focused_label(h));
}

/// Every object node's name, in the tree's order (Tab's).
fn object_nodes(h: &Harness<'_, Editor>) -> Vec<String> {
    h.get_all_by_role(egui::accesskit::Role::ListBoxOption).map(|n| n.accesskit_node().label().unwrap_or_default().to_owned()).collect()
}

/// The map's centre, in map units.
fn map_centre(h: &Harness<'_, Editor>) -> [f64; 2] {
    let r = h.state().session().map().unwrap().meta().extent;
    let ((x0, y0), (x1, y1)) = (r.min().to_mu(), r.max().to_mu());
    [(x0.0 + x1.0) / 2.0, (y0.0 + y1.0) / 2.0]
}

/// A large fill is one stop on the way through the map, told with how many symbols it has; Enter opens it to them, each told apart by its
/// number and the part of the page it is in, and Escape goes back to the fill and closes it.
#[test]
fn a_fill_is_one_item_that_opens_to_its_symbols() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    h.state_mut().run("land.fill_polygon", serde_json::json!({"rings":[[[-900,-900],[900,-900],[900,900],[-900,900]]]}));
    until_committed(&mut h);
    let area = serde_json::json!([[[-300, -300], [300, -300], [300, 300], [-300, 300]]]);
    h.state_mut().run("scatter.fill", serde_json::json!({"polygon":area,"mix":[{"slot":"tree.broadleaf"}],"spacing":2,"seed":3}));
    until_committed(&mut h);
    let map = h.state().session().map().unwrap();
    let trees = map.objects().iter().filter(|o| matches!(o.payload(), fantasymapcraft_doc::Payload::Instance { .. })).count();
    for (x, y) in [(-800, -800), (800, 800)] {
        h.state_mut().run("symbol.place", serde_json::json!({"slot":"tree.broadleaf","x":x,"y":y,"seed":1}));
        until_committed(&mut h);
    }
    tab(&mut h, "Terrain");
    h.run_steps(4);
    let nodes = object_nodes(&h);
    assert_eq!(nodes.len(), 3, "the fill and the two placed: {nodes:?}");
    assert!(nodes[0].starts_with("Broadleaf, 1 of 2, north-west") && nodes[2].starts_with("Broadleaf, 2 of 2, south-east"), "{nodes:?}");
    assert!(nodes[1].contains(&format!("{trees} symbols")), "{nodes:?}");

    to_canvas(&mut h);
    tab_to_object(&mut h, &nodes[1]);
    let expanded = |h: &Harness<'_, Editor>| h.query_by(|n| n.is_focused()).and_then(|n| n.accesskit_node().data().is_expanded());
    assert_eq!(expanded(&h), Some(false));
    press(&mut h, Modifiers::NONE, Key::Enter);
    h.run_steps(4);
    assert_eq!((expanded(&h), object_nodes(&h).len()), (Some(true), 3 + trees));
    press(&mut h, Modifiers::NONE, Key::Tab);
    let (first, _) = focused_object(&h).unwrap();
    assert!(first.starts_with(&format!("Broadleaf, 1 of {trees}, ")), "{first}");
    press(&mut h, Modifiers::NONE, Key::Escape);
    h.run_steps(4);
    assert_eq!((focused_object(&h).map(|f| f.0), object_nodes(&h).len()), (Some(nodes[1].clone()), 3), "{}", said(&h));
}

/// C7, rule 21: Tab from the canvas walks the active layer's objects in view with egui's own
/// focus, row by row and left to right in a row, whatever order they were placed in; Tab past the
/// last leaves the canvas, and Shift Tab comes back to the last. Fails if the nodes take no focus,
/// are walked in another order, or keep the keyboard past the last.
#[test]
fn tab_walks_the_objects_with_real_focus_and_leaves_after_the_last() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    let [x, y] = map_centre(&h);
    place_at(&mut h, x + 300.0, y - 400.0, "Cole Fell");
    place_at(&mut h, x - 300.0, y - 400.0, "Ash Fell");
    place_at(&mut h, x, y + 400.0, "Dun Fell");
    place_at(&mut h, x, y - 400.0, "Birk Fell");
    tab(&mut h, "Terrain");
    to_canvas(&mut h);

    // Past the canvas's own controls (the navigator), to the first object.
    for _ in 0..4 {
        if focused_object(&h).is_some() {
            break;
        }
        press(&mut h, Modifiers::NONE, Key::Tab);
    }
    let mut walked = Vec::new();
    while let Some((name, _)) = focused_object(&h) {
        assert!(walked.len() < 4, "Tab stays among four objects: {walked:?}");
        assert!(!canvas_focused(&h), "the node has the keyboard, not the canvas");
        walked.push(name);
        press(&mut h, Modifiers::NONE, Key::Tab);
    }
    let firsts: Vec<&str> = walked.iter().map(|n| n.split(',').next().unwrap_or_default()).collect();
    assert_eq!(firsts, ["Ash Fell", "Birk Fell", "Cole Fell", "Dun Fell"], "by row, then left to right");
    assert!(!canvas_focused(&h) && focused_label(&h).is_some(), "Tab past the last leaves the canvas for another control: {:?}", focused_label(&h));
    press(&mut h, Modifiers::SHIFT, Key::Tab);
    assert!(focused_object(&h).is_some_and(|(name, _)| name.starts_with("Dun Fell")), "Shift Tab comes back to the last: {:?}", focused_label(&h));
}

/// C7, 03b §12, #353: with one object selected, Shift Space or Ctrl Space on another's node adds it, and again removes
/// it, the first staying selected; on a locked one it selects nothing and says why; Space alone
/// selects only the focused object. The node's state follows. Fails if Ctrl Space selects only the
/// focused object, toggles another, or selects a locked one.
#[test]
fn shift_or_ctrl_space_toggles_only_the_focused_object() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    let [x, y] = map_centre(&h);
    let a = place_at(&mut h, x - 300.0, y - 400.0, "Ash Fell");
    let b = place_at(&mut h, x, y - 400.0, "Birk Fell");
    let c = place_at(&mut h, x + 300.0, y - 400.0, "Cole Fell");
    h.state_mut().run("object.set_locked", serde_json::json!({"ids":[c.raw()],"locked":true}));
    until_committed(&mut h);
    until_index(&mut h);
    click_map(&mut h, [x - 300.0, y - 400.0], Modifiers::NONE);
    assert_eq!(selected_set(&h), BTreeSet::from([a]), "{}", said(&h));

    tab_to_object(&mut h, "Birk Fell");
    assert_eq!(focused_object(&h).and_then(|(_, s)| s), Some(false));
    for with in [Modifiers::CTRL, Modifiers::SHIFT] {
        press(&mut h, with, Key::Space);
        assert_eq!(selected_set(&h), BTreeSet::from([a, b]), "added, the first kept");
        assert_eq!(focused_object(&h).and_then(|(_, s)| s), Some(true), "the node says it is selected");
        press(&mut h, with, Key::Space);
        assert_eq!(selected_set(&h), BTreeSet::from([a]), "removed again, the first kept");
        assert_eq!(focused_object(&h).and_then(|(_, s)| s), Some(false));
    }

    tab_to_object(&mut h, "Cole Fell");
    press(&mut h, Modifiers::CTRL, Key::Space);
    assert_eq!(selected_set(&h), BTreeSet::from([a]), "a locked object is not selected");
    assert_eq!(said(&h), "Cole Fell, symbol is locked, so it is not selected.");

    press(&mut h, Modifiers::SHIFT, Key::Tab);
    press(&mut h, Modifiers::NONE, Key::Space);
    assert_eq!(selected_set(&h), BTreeSet::from([b]), "Space selects only the focused object");
    assert_eq!(said(&h), "Selected Birk Fell, symbol.", "Ash leaving the selection is said, as a click says it");
    assert!(focused_object(&h).is_some_and(|(name, s)| name.starts_with("Birk Fell") && s == Some(true)), "the keyboard stays on it");

    // A screen reader's default action (Click) on a node acts as Space there.
    h.get_by_role_and_label(egui::accesskit::Role::ListBoxOption, "Ash Fell, symbol, Terrain").click_accesskit();
    h.run_steps(2);
    assert_eq!(selected_set(&h), BTreeSet::from([a]), "{}", said(&h));
    assert!(focused_object(&h).is_some_and(|(name, _)| name.starts_with("Ash Fell")), "the keyboard goes to it");
}

/// C7: membership is frozen while focus is among the nodes. Zoomed in on two objects with a far one
/// selected, the nodes are all three; the far one with the keyboard is brought into
/// view, and Tab goes on to the next and back to it, and the nodes and their order stay as they were, though the view then
/// holds other objects. Fails if the view does not follow the focus or the nodes are taken again
/// from the view the focus moved.
#[test]
fn the_object_order_stays_put_while_the_view_follows_focus() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    let [x, y] = map_centre(&h);
    let far_at = [x - 800.0, y - 800.0];
    place_at(&mut h, x - 30.0, y, "Ash Fell");
    place_at(&mut h, x + 30.0, y, "Birk Fell");
    let far = place_at(&mut h, far_at[0], far_at[1], "Far Fell");
    until_index(&mut h);
    click_map(&mut h, far_at, Modifiers::NONE);
    assert_eq!(selected_set(&h), BTreeSet::from([far]), "{}", said(&h));
    // Zoomed in about the keyboard cursor, at the map's centre: the far one leaves the view.
    to_canvas(&mut h);
    for _ in 0..3 {
        press(&mut h, CMD, Key::Equals);
    }
    h.run_steps(2);
    let shown = |h: &Harness<'_, Editor>, p: [f64; 2]| canvas_rect(h).contains(h.state().screen_of(p));
    assert!(!shown(&h, far_at) && shown(&h, [x - 30.0, y]), "zoomed in on the two");

    let before = object_nodes(&h);
    let firsts: Vec<&str> = before.iter().map(|n| n.split(',').next().unwrap_or_default()).collect();
    assert_eq!(firsts, ["Far Fell", "Ash Fell", "Birk Fell"], "row by row over the whole map, in view or not");

    tab_to_object(&mut h, "Far Fell");
    assert!(shown(&h, far_at), "the view follows the focus");
    assert!(!shown(&h, [x - 30.0, y]), "the other two are out of view now");
    assert_eq!(object_nodes(&h), before, "the nodes and their order stay put");
    press(&mut h, Modifiers::NONE, Key::Tab);
    assert!(focused_object(&h).is_some_and(|(name, _)| name.starts_with("Ash Fell")), "{:?}", focused_label(&h));
    assert!(shown(&h, [x - 30.0, y]), "and back");
    assert_eq!(object_nodes(&h), before);
}

/// C7, architecture §7.7: an object's node is named by its label, kind and layer, then "locked" or
/// "hidden"; selected is its state. The nodes are options of a list per core layer under the
/// canvas's node, the selection kept from another layer in its own. A hidden object is not
/// selected by its node, and that is said. Fails if a node leaves its layer or a state out of its
/// name, or hangs outside the canvas.
#[test]
fn each_object_node_is_named_by_its_label_kind_layer_and_state() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    let [x, y] = map_centre(&h);
    let a = place_at(&mut h, x - 300.0, y - 400.0, "Ash Fell");
    let b = place_at(&mut h, x, y - 400.0, "Birk Fell");
    h.state_mut().run("object.set_locked", serde_json::json!({"ids":[b.raw()],"locked":true}));
    until_committed(&mut h);
    place_in(&mut h, x + 300.0, y - 400.0, "Cole Fell", "world.places");
    h.state_mut().run("layer.set_visible", serde_json::json!({"core":"world.places","on":false}));
    until_committed(&mut h);
    tab(&mut h, "Terrain");
    press(&mut h, CMD, Key::A);
    assert_eq!(selected_set(&h), BTreeSet::from([a]), "{}", said(&h));
    to_canvas(&mut h);

    let node = |h: &Harness<'_, Editor>, name: &str| {
        let n = h.get_by_role_and_label(egui::accesskit::Role::ListBoxOption, name);
        let list = n.accesskit_node().parent().expect("in a list");
        let canvas = list.parent().expect("the list under the canvas");
        (n.accesskit_node().is_selected(), list.role(), list.label().unwrap_or_default().to_owned(), canvas.role())
    };
    use egui::accesskit::Role;
    assert_eq!(node(&h, "Ash Fell, symbol, Terrain"), (Some(true), Role::ListBox, "Objects in “Terrain”".to_owned(), Role::Canvas));
    assert_eq!(node(&h, "Birk Fell, symbol, Terrain, locked"), (Some(false), Role::ListBox, "Objects in “Terrain”".to_owned(), Role::Canvas));
    let place = |h: &Harness<'_, Editor>, name: &str| {
        let n = h.get_by_role_and_label(Role::ListBoxOption, name);
        (n.accesskit_node().position_in_set(), n.accesskit_node().size_of_set())
    };
    assert_eq!(place(&h, "Ash Fell, symbol, Terrain"), (Some(1), Some(2)), "its place in its list, n of N");
    assert_eq!(place(&h, "Birk Fell, symbol, Terrain, locked"), (Some(2), Some(2)));

    tab(&mut h, "Places");
    to_canvas(&mut h);
    assert_eq!(node(&h, "Cole Fell, symbol, Places, hidden"), (Some(false), Role::ListBox, "Objects in “Places”".to_owned(), Role::Canvas));
    assert_eq!(node(&h, "Ash Fell, symbol, Terrain").2, "Objects in “Terrain”", "the selection elsewhere keeps its own layer's list");
    tab_to_object(&mut h, "Cole Fell");
    press(&mut h, Modifiers::NONE, Key::Space);
    assert_eq!(selected_set(&h), BTreeSet::from([a]));
    assert_eq!(said(&h), "Cole Fell, symbol is hidden, so it is not selected.");

    // Space on the node of an object in another layer selects it as a click would, entering that
    // layer (D21, D159); the node keeps the keyboard.
    tab_to_object(&mut h, "Ash Fell");
    press(&mut h, Modifiers::NONE, Key::Space);
    assert_eq!(said(&h), "Selected Ash Fell, symbol. Entered Terrain.");
    assert!(focused_object(&h).is_some_and(|(name, _)| name.starts_with("Ash Fell")), "{:?}", focused_label(&h));
}

/// One tree has one name, whatever is in view and however wide the window: those out of view are listed too, and one that takes the
/// keyboard is brought into view.
#[test]
fn an_object_keeps_its_name_whatever_the_view() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    for (x, y) in [(-800, -800), (800, -300), (-700, 850)] {
        h.state_mut().run("symbol.place", serde_json::json!({"slot":"tree.broadleaf","x":x,"y":y,"seed":1}));
        until_committed(&mut h);
    }
    tab(&mut h, "Terrain");
    h.run_steps(4);
    let whole = object_nodes(&h);
    let wanted = ["Broadleaf, 1 of 3, north-west, Terrain", "Broadleaf, 2 of 3, east, Terrain", "Broadleaf, 3 of 3, south-west, Terrain"];
    assert_eq!(whole, wanted);
    h.set_size(Vec2::new(900.0, 700.0));
    h.run_steps(4);
    to_canvas(&mut h);
    for _ in 0..3 {
        press(&mut h, CMD, Key::Equals);
    }
    h.run_steps(4);
    assert_eq!(object_nodes(&h), wanted);
    let shown = |h: &Harness<'_, Editor>, at: [f64; 2]| h.get_by_role(egui::accesskit::Role::Canvas).rect().contains(h.state().screen_of(at));
    assert!(!shown(&h, [-700.0, 850.0]));
    tab_to_object(&mut h, wanted[2]);
    h.run_steps(3);
    assert!(shown(&h, [-700.0, 850.0]), "it is brought into view");
}

/// Objects are counted together when they are announced alike, whether the name comes from the symbol or was given by hand.
#[test]
fn a_symbol_named_by_hand_is_counted_with_those_that_read_the_same() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    for (x, slot) in [(-800, "tree.broadleaf"), (800, "terrain.mountain")] {
        h.state_mut().run("symbol.place", serde_json::json!({"slot":slot,"x":x,"y":0,"seed":1}));
        until_committed(&mut h);
    }
    tab(&mut h, "Terrain");
    h.run_steps(4);
    assert_eq!(object_nodes(&h).iter().filter(|n| n.contains(" of 2")).count(), 0);
    let mountain = h.state().session().map().unwrap().objects().iter().find(|o| o.name() == "terrain.mountain").unwrap().id();
    h.state_mut().run("object.rename", serde_json::json!({"id":mountain.raw(),"name":"Broadleaf"}));
    until_committed(&mut h);
    h.run_steps(4);
    assert_eq!(object_nodes(&h), ["Broadleaf, 1 of 2, west, Terrain", "Broadleaf, 2 of 2, east, Terrain"]);
}

/// What the frame cuts away is neither numbered with what is seen nor listed, though no index knows it yet: a name put inside and raised
/// past the frame, and a symbol outside it. One put outside and brought in by its letters is. All are again once the map goes on, and one
/// that is cut away while it is selected stays, and says where it is.
#[test]
fn what_the_frame_cuts_away_is_neither_numbered_nor_listed() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    let top = h.state().session().map().unwrap().meta().extent.min().to_mu().1.0;
    h.state_mut().run("finish.frame", serde_json::json!({ "inset": 300 }));
    until_committed(&mut h);
    // A view of the middle alone, and an edit, so that the index made for it knows nothing near the frame.
    to_canvas(&mut h);
    for _ in 0..14 {
        press(&mut h, CMD, Key::Equals);
    }
    let name = |h: &mut Harness<'_, Editor>, x: f64, y: f64, raised: f64| {
        let label =
            serde_json::json!({ "text": "Twin", "style": "names.default", "size": 30, "anchor": { "point": [x, y] }, "overrides": { "offset_mu": raised } });
        h.state_mut().run("label.add", label);
        until_committed(h);
    };
    name(&mut h, 0.0, 40.0, 0.0);
    name(&mut h, 200.0, top + 312.0, 120.0);
    name(&mut h, -200.0, top + 250.0, -120.0);
    tab(&mut h, "Names");
    let twins = |h: &mut Harness<'_, Editor>| {
        h.run_steps(4);
        object_nodes(h)
    };
    // As soon as it is listed at all, before what is hit is worked out for the view.
    let both = ["Twin, name, 1 of 2, north, Names", "Twin, name, 2 of 2, in the middle, Names"];
    assert_eq!(twins(&mut h), both);
    until_index(&mut h);
    assert_eq!(twins(&mut h), both);
    // Symbols the same.
    for (x, y) in [(0.0, 0.0), (0.0, top + 100.0)] {
        h.state_mut().run("symbol.place", serde_json::json!({ "slot": "tree.broadleaf", "x": x, "y": y, "seed": 1 }));
        until_committed(&mut h);
    }
    tab(&mut h, "Terrain");
    assert_eq!(twins(&mut h), ["Broadleaf, symbol, Terrain"]);
    h.state_mut().run("finish.frame", serde_json::json!({ "outside": "map" }));
    until_committed(&mut h);
    assert_eq!(twins(&mut h).len(), 2);
    tab(&mut h, "Names");
    assert!(twins(&mut h).iter().filter(|n| n.contains(" of 3")).count() == 3, "{:?}", twins(&mut h));
    // Selected, one stays as the frame cuts it away.
    press(&mut h, Modifiers::NONE, Key::V);
    until_index(&mut h);
    press(&mut h, CMD, Key::A);
    h.state_mut().run("finish.frame", serde_json::json!({ "outside": "paper" }));
    until_committed(&mut h);
    let now = twins(&mut h);
    assert!(now.len() == 3 && now.iter().filter(|n| n.ends_with("outside the frame")).count() == 1, "{now:?}");
}

/// A name is where its letters are, however far that is off the point it is placed by: in the way through the map and the place told,
/// in the view the keyboard brings, and in the view a search brings from elsewhere. The point is left as it is.
#[test]
fn a_name_is_listed_and_brought_into_view_where_its_letters_are() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    let mut add = |anchor: serde_json::Value, overrides: serde_json::Value| {
        let label = serde_json::json!({ "text": "Fen", "style": "names.default", "size": 24, "anchor": anchor, "overrides": overrides });
        h.state_mut().run("label.add", label);
        until_committed(&mut h);
    };
    // Raised from the south to the north; along a line from the west, far before the letters; and turned about its point.
    add(serde_json::json!({ "point": [350, 400] }), serde_json::json!({ "offset_mu": 800 }));
    add(serde_json::json!({ "curve": [[-480, 420], [0, 470], [480, 420]] }), serde_json::json!({}));
    add(serde_json::json!({ "point": [0, 0] }), serde_json::json!({ "offset_mu": 400 }));
    let turned = h.state().session().map().unwrap().objects().iter().map(|o| o.id().raw()).max().unwrap();
    h.state_mut().run("object.transform", serde_json::json!({ "ids": [turned], "rotate_to": 90 }));
    until_committed(&mut h);
    tab(&mut h, "Names");
    h.run_steps(6);
    let nodes = object_nodes(&h);
    let told = |n: usize, at: &str| nodes.iter().any(|l| l.starts_with(&format!("Fen, name, {n} of 3, {at},")));
    assert!(told(1, "north-east") && told(2, "east") && told(3, "south"), "{nodes:?}");
    let anchors = |h: &Harness<'_, Editor>| {
        let of = |o: &fantasymapcraft_doc::Object| if let fantasymapcraft_doc::Payload::Label(l) = o.payload() { Some(l.anchor.clone()) } else { None };
        h.state().session().map().unwrap().objects().iter().filter_map(|o| of(o)).collect::<Vec<_>>()
    };
    let before = anchors(&h);
    let canvas = h.get_by_role(egui::accesskit::Role::Canvas).rect();
    let away = |h: &mut Harness<'_, Editor>| {
        to_canvas(h);
        press(h, CMD, Key::Num0);
        for _ in 0..4 {
            press(h, CMD, Key::Equals);
        }
        h.run_steps(4);
    };
    for (name, letters, point) in [
        ("Fen, name, 1 of 3", [350.0, -400.0], [350.0, 400.0]),
        ("Fen, name, 2 of 3", [400.0, 0.0], [0.0, 0.0]),
        ("Fen, name, 3 of 3", [0.0, 470.0], [-480.0, 420.0]),
    ] {
        away(&mut h);
        assert!(!canvas.contains(h.state().screen_of(letters)), "{name} is out of view to begin with");
        tab_to_object(&mut h, name);
        h.run_steps(3);
        let (letters, point) = (h.state().screen_of(letters), h.state().screen_of(point));
        assert!(canvas.contains(letters) && !canvas.contains(point), "{name}, by keyboard: {letters:?}, {point:?} in {canvas:?}");
    }
    // Found by a name of its own: three of one name are one result, which selects them all.
    let first = h.state().session().map().unwrap().objects().iter().map(|o| o.id().raw()).filter(|id| *id != turned).min().unwrap();
    h.state_mut().run("object.rename", serde_json::json!({ "id": first, "name": "Fenmark" }));
    until_committed(&mut h);
    away(&mut h);
    press(&mut h, CMD, Key::K);
    h.run_steps(2);
    h.event(Event::Text("Fenmark".to_owned()));
    h.run_steps(3);
    press(&mut h, Modifiers::NONE, Key::Enter);
    h.run_steps(3);
    // The first made.
    assert_eq!(h.state().selection().len(), 1, "{:?}", h.state().said());
    let first = h.state().screen_of([350.0, -400.0]);
    assert!(canvas.contains(first) && !canvas.contains(h.state().screen_of([350.0, 400.0])), "by search: {first:?} in {canvas:?}");
    assert_eq!(anchors(&h), before, "the points they are placed by are as they were");
}

/// A name whose letters the frame cuts away is outside the frame, also where its pointer line reaches in: that line is picked, and what
/// is said of it is that its name is outside; it is listed only while it is selected.
#[test]
fn a_pointer_line_leads_to_a_name_told_as_outside_the_frame() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    let edge = h.state().session().map().unwrap().meta().extent.min().to_mu().0.0;
    h.state_mut().run("symbol.place", serde_json::json!({ "slot": "tree.broadleaf", "x": 0, "y": 0, "seed": 1 }));
    until_committed(&mut h);
    let tree = h.state().session().map().unwrap().objects().iter().find(|o| matches!(o.payload(), fantasymapcraft_doc::Payload::Instance { .. }));
    let tree = tree.map(|o| o.id().raw()).unwrap();
    h.state_mut().run("finish.frame", serde_json::json!({ "inset": 300 }));
    until_committed(&mut h);
    h.state_mut().run("label.add", serde_json::json!({ "text": "Farmark", "size": 24, "anchor": { "point": [edge + 90.0, 0] }, "leader": tree }));
    until_committed(&mut h);
    tab(&mut h, "Names");
    press(&mut h, Modifiers::NONE, Key::V);
    until_index(&mut h);
    h.run_steps(4);
    assert_eq!(h.query_all_by_role(egui::accesskit::Role::ListBoxOption).count(), 0, "its letters are seen nowhere");
    click_map(&mut h, [edge + 450.0, 0.0], Modifiers::NONE);
    let said = h.state().said().unwrap_or_default().to_owned();
    assert!(said.contains("Farmark") && said.contains("outside the frame") && h.state().selection().len() == 1, "{said}");
    h.run_steps(4);
    let nodes = object_nodes(&h);
    assert!(nodes.len() == 1 && nodes[0].starts_with("Farmark") && nodes[0].ends_with("outside the frame"), "{nodes:?}");
}

/// An open fill's symbols have a room of their own: with as many other objects before it as are listed, Enter still opens onto them.
#[test]
fn a_fill_among_many_objects_opens_to_its_symbols() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    h.state_mut().run("land.fill_polygon", serde_json::json!({"rings":[[[-1000,-1000],[1000,-1000],[1000,1000],[-1000,1000]]]}));
    until_committed(&mut h);
    let at = |i: i32| serde_json::json!({"slot":"terrain.mountain","x":-900 + (i % 20) * 90,"y":-900 + (i / 20) * 60});
    let mut first = at(0);
    first["more"] = (1..199).map(|i| serde_json::json!({"x":at(i)["x"],"y":at(i)["y"]})).collect();
    h.state_mut().run("symbol.place", first);
    until_committed(&mut h);
    let area = serde_json::json!([[[-300, 500], [300, 500], [300, 900], [-300, 900]]]);
    h.state_mut().run("scatter.fill", serde_json::json!({"polygon":area,"mix":[{"slot":"tree.broadleaf"}],"spacing":2,"seed":3}));
    until_committed(&mut h);
    let trees = h
        .state()
        .session()
        .map()
        .unwrap()
        .objects()
        .iter()
        .filter(|o| matches!(o.payload(), fantasymapcraft_doc::Payload::Instance { area: Some(_), .. }))
        .count();
    assert!(trees > 3, "{trees}");
    tab(&mut h, "Terrain");
    h.run_steps(4);
    let nodes = object_nodes(&h);
    assert_eq!(nodes.len(), 200, "the mountains and the fill, the last: {}", nodes.last().unwrap());
    let fill = h.get_all_by_role(egui::accesskit::Role::ListBoxOption).last().unwrap();
    fill.focus();
    h.run_steps(3);
    press(&mut h, Modifiers::NONE, Key::Enter);
    h.run_steps(4);
    assert_eq!(object_nodes(&h).len(), 200 + trees, "{}", said(&h));
    press(&mut h, Modifiers::NONE, Key::Tab);
    assert!(focused_object(&h).is_some_and(|(name, _)| name.starts_with("Broadleaf, 1 of ")), "{:?}", focused_label(&h));
}

/// C7's bound, so a big map builds no more nodes than a small one: with more than 200 objects of
/// the active layer in view, 200 of them get nodes, and the canvas's description says how many
/// are here and how to reach the rest. Fails if every object in view gets a node.
#[test]
fn past_200_objects_in_view_the_nodes_stop_and_the_canvas_says_how_many() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    let [x, y] = map_centre(&h);
    for i in 0..205 {
        let (col, row) = (f64::from(i % 15), f64::from(i / 15));
        h.state_mut().run("symbol.place", serde_json::json!({"slot":"terrain.mountain","x":x - 420.0 + col * 60.0,"y":y - 420.0 + row * 60.0}));
    }
    until_committed(&mut h);
    tab(&mut h, "Terrain");
    to_canvas(&mut h);
    assert_eq!(object_nodes(&h).len(), 200, "the first 200 only");
    let described = h.get_by_role(egui::accesskit::Role::Canvas).accesskit_node().description().unwrap_or_default().to_owned();
    assert_eq!(described, "200 of this layer's 205 objects are listed, the nearest first; move the view or search for the rest");
}

/// Review round 1, finding 1: a fill's tree deleted from its node turns tombstone. It leaves the
/// selection and the nodes, the keyboard passes to the node now in its place, and a second Delete
/// deletes nothing (it would clear the tombstone, and the fill would grow the tree back). Fails if
/// a tombstone keeps its node or stays selected.
#[test]
fn a_tree_deleted_from_its_node_leaves_the_selection_and_the_nodes() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    small_symbol_scene(&mut h);
    ground(&mut h);
    let [x, y] = map_centre(&h);
    let ring = serde_json::json!([[[x - 30.0, y - 30.0], [x + 30.0, y - 30.0], [x + 30.0, y + 30.0], [x - 30.0, y + 30.0]]]);
    h.state_mut()
        .run("scatter.fill", serde_json::json!({"polygon": ring, "mix": [{"slot":"terrain.mountain"}], "spacing": 12, "keep_on_land": true, "seed": 3}));
    until_committed(&mut h);
    let trees = |h: &Harness<'_, Editor>| {
        let map = h.state().session().map().unwrap();
        let terrain = map.layer(fantasymapcraft_doc::CoreKind::WorldTerrain).unwrap();
        terrain.nodes.iter().flat_map(|n| n.objects()).filter(|id| map.object(**id).is_some_and(|o| !fantasymapcraft_tools::object::is_tombstone(o))).count()
    };
    let planted = trees(&h);
    assert!(planted > 2, "the fill placed trees: {planted}");
    tab(&mut h, "Terrain");
    to_canvas(&mut h);
    // The fill's symbols are found through it.
    tab_to_object(&mut h, "");
    press(&mut h, Modifiers::NONE, Key::Enter);
    h.run_steps(3);
    let nodes = object_nodes(&h).len();
    press(&mut h, Modifiers::NONE, Key::Tab);
    press(&mut h, Modifiers::NONE, Key::Space);
    assert_eq!(selected(&h).len(), 1, "{}", said(&h));

    press(&mut h, Modifiers::NONE, Key::Delete);
    until_committed(&mut h);
    h.run_steps(3);
    assert_eq!(trees(&h), planted - 1, "{}", said(&h));
    assert!(selected(&h).is_empty(), "the tombstone left the selection: {}", said(&h));
    assert_eq!(object_nodes(&h).len(), nodes - 1, "and the nodes");
    assert!(focused_object(&h).is_some(), "the keyboard passed to the node in its place: {:?}", focused_label(&h));

    press(&mut h, Modifiers::NONE, Key::Delete);
    until_committed(&mut h);
    assert_eq!(said(&h), "Nothing selected to delete.");
    assert_eq!(trees(&h), planted - 1, "the tree did not grow back");
}

/// Review round 1, finding 2: Space on a node acts on a tap, as Space on the canvas does. Held for a
/// Space drag, it pans and selects nothing; Ctrl Space held with the key repeating toggles once.
/// Fails if a node acts on Space's press or on a repeat.
#[test]
fn a_space_drag_from_a_node_pans_and_keeps_the_selection() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    let [x, y] = map_centre(&h);
    let a = place_at(&mut h, x - 300.0, y - 400.0, "Ash Fell");
    let b = place_at(&mut h, x, y - 400.0, "Birk Fell");
    until_index(&mut h);
    click_map(&mut h, [x - 300.0, y - 400.0], Modifiers::NONE);
    assert_eq!(selected_set(&h), BTreeSet::from([a]));
    tab_to_object(&mut h, "Birk Fell");

    let space = |h: &mut Harness<'_, Editor>, pressed: bool, repeat: bool, modifiers: Modifiers| {
        h.event(Event::Key { key: Key::Space, physical_key: None, pressed, repeat, modifiers });
        h.step();
    };
    let before = h.state().screen_of([x, y]);
    space(&mut h, true, false, Modifiers::NONE);
    space(&mut h, true, true, Modifiers::NONE);
    let from = h.state().screen_of([x + 200.0, y + 200.0]);
    h.event(Event::PointerMoved(from));
    h.event(Event::PointerButton { pos: from, button: PointerButton::Primary, pressed: true, modifiers: Modifiers::NONE });
    h.step();
    for k in 1..=5 {
        h.event(Event::PointerMoved(from + Vec2::new(30.0 * k as f32, 0.0)));
        h.step();
    }
    h.event(Event::PointerButton { pos: from + Vec2::new(150.0, 0.0), button: PointerButton::Primary, pressed: false, modifiers: Modifiers::NONE });
    h.step();
    space(&mut h, false, false, Modifiers::NONE);
    h.run_steps(2);
    assert!(h.state().screen_of([x, y]).x - before.x > 100.0, "the Space drag panned");
    assert_eq!(selected_set(&h), BTreeSet::from([a]), "and selected nothing: {}", said(&h));

    tab_to_object(&mut h, "Birk Fell");
    h.event(Event::ModifiersChanged(Modifiers::CTRL));
    space(&mut h, true, false, Modifiers::CTRL);
    for _ in 0..3 {
        space(&mut h, true, true, Modifiers::CTRL);
    }
    space(&mut h, false, false, Modifiers::CTRL);
    h.event(Event::ModifiersChanged(Modifiers::NONE));
    h.run_steps(2);
    assert_eq!(selected_set(&h), BTreeSet::from([a, b]), "held Ctrl Space toggles once");

    // Shift let go of before Space: still a toggle, never the whole selection replaced.
    h.event(Event::ModifiersChanged(Modifiers::SHIFT));
    space(&mut h, true, false, Modifiers::SHIFT);
    h.event(Event::ModifiersChanged(Modifiers::NONE));
    space(&mut h, false, false, Modifiers::NONE);
    h.run_steps(2);
    assert_eq!(selected_set(&h), BTreeSet::from([a]), "Shift released first toggles it out, the first kept");

    // What comes in one frame is read in its order (`event` gives each event a frame of its own).
    let key = |pressed, modifiers| Event::Key { key: Key::Space, physical_key: None, pressed, repeat: false, modifiers };
    // Space let go of and Shift Space pressed: the first was Space alone.
    space(&mut h, true, false, Modifiers::NONE);
    h.input_mut().events.extend([key(false, Modifiers::NONE), key(true, Modifiers::SHIFT)]);
    h.step();
    assert_eq!(selected_set(&h), BTreeSet::from([b]), "Space alone selects only it");
    space(&mut h, false, false, Modifiers::SHIFT);
    h.run_steps(2);
    assert!(selected_set(&h).is_empty(), "and Shift Space takes it out");
}

/// D166 J2: a new World map in the editor uses World Parchment's Colour look and symbols (with a
/// City map keeping the development look), and exporting it to PNG through the editor's export
/// path matches exporting the same saved file through a CLI-style host session byte for byte.
#[test]
fn world_maps_use_world_parchment_and_match_cli_png_export() {
    use fantasymapcraft_doc::MapKind;
    use fantasymapcraft_engine::{Authority, Caller, Session, looks};
    use fantasymapcraft_pack::StyleKey;
    use fantasymapcraft_tools::packs::{WORLD_PARCHMENT, development_packs, host_look, host_packs};

    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);

    let look = h.state().session().look().expect("editor world map has a look").clone();
    let expected = host_look(MapKind::World).unwrap();
    let dev = looks::development(MapKind::World).unwrap();
    assert_eq!(look, expected);
    assert_ne!(look, dev);
    let paper = StyleKey::new("world.paper").unwrap();
    assert_ne!(look.styles.get(&paper).and_then(|s| s.fill), dev.styles.get(&paper).and_then(|s| s.fill));

    let run = |h: &mut Harness<'_, Editor>, tool: &str, params: serde_json::Value| {
        h.state_mut().run(tool, params);
        until_committed(h);
    };
    run(&mut h, "land.fill_polygon", serde_json::json!({ "rings": [[[-200, -200], [200, -200], [200, 200], [-200, 200]]] }));
    run(&mut h, "symbol.place", serde_json::json!({ "slot": "terrain.mountain", "x": 30, "y": 30, "seed": 1 }));
    run(&mut h, "symbol.place", serde_json::json!({ "item": "castle.2", "pack": WORLD_PARCHMENT, "x": -40, "y": 30 }));
    run(&mut h, "symbol.place", serde_json::json!({ "item": "castle.1", "pack": WORLD_PARCHMENT, "x": -40, "y": -40 }));
    run(&mut h, "route.draw", serde_json::json!({ "class": "road", "steps": [[-120, 0], [120, 0]] }));
    run(&mut h, "realm.draw", serde_json::json!({ "name": "Valoria", "rings": [[[-120, -120], [120, -120], [120, 120], [-120, 120]]], "colour": "realm_1" }));

    // Save the map, then export PNG through the editor's own export sheet (default width 2048).
    m.answers.push("parchment.fmap");
    press(&mut h, CMD | Modifiers::SHIFT, Key::S);
    let saved = read(&m.fs, "parchment.fmap").expect("saved map bundle");

    press(&mut h, CMD, Key::E);
    m.answers.push("editor.png");
    press(&mut h, Modifiers::NONE, Key::Enter);
    wait_for_job(&mut h);
    let notice = said(&h).to_owned();
    assert!(!notice.contains("placeholder"), "every symbol resolved: {notice}");
    assert!(!notice.contains("stand-in") && !notice.contains("no fill") && !notice.contains("no ink"), "no missing colour: {notice}");
    let editor_png = read(&m.fs, "editor.png").expect("editor exported PNG");
    assert_eq!(png_width(&editor_png), 2048);

    // Export the exact same saved `.fmap` through the CLI's session setup (`host_look`, `host_packs`).
    let export_bundle = |look: fantasymapcraft_pack::Look, packs: Vec<std::sync::Arc<fantasymapcraft_pack::Pack>>, out: &str| {
        let mut s = Session::from_bundle(&saved, None, &fantasymapcraft_format::BundleLimits::default()).unwrap().with_look(look).with_packs(packs);
        let r = fantasymapcraft_tools::registry().unwrap();
        let authority = Authority::with_files(
            Caller::Cli,
            Arc::new(UserFolder(
                m.fs.clone(),
                Arc::new(AtomicBool::new(false)),
                Arc::new(AtomicBool::new(false)),
                m.disk.clone(),
                m.reads.clone(),
                m.refuse_reads.clone(),
                m.read_gate.clone(),
                m.touched.clone(),
                m.on_read.clone(),
            )),
        );
        r.invoke(
            &mut s,
            "export.png",
            serde_json::json!({ "out": out, "width": 2048 }),
            &authority,
            &fantasymapcraft_derive::CancelToken::new(),
            &fantasymapcraft_derive::NoProgress,
        )
        .unwrap();
        read(&m.fs, out).unwrap()
    };
    let cli_png = export_bundle(host_look(MapKind::World).unwrap(), host_packs().unwrap().into(), "cli-like.png");
    assert_eq!(editor_png, cli_png, "editor PNG export matches the host/CLI export byte for byte");
    let dev_png = export_bundle(looks::development(MapKind::World).unwrap(), development_packs().unwrap().map(std::sync::Arc::new).into(), "dev.png");
    assert_ne!(editor_png, dev_png, "World Parchment export differs from the development look and symbols");

    // A City map in the editor gets its host look too, Market Town's.
    press(&mut h, CMD, Key::N);
    click(&mut h, "City");
    click(&mut h, "Start");
    set_up(&mut h);
    assert_eq!(h.state().session().look(), Some(&host_look(MapKind::City).unwrap()));
}

mod beside;
mod biome;
mod coasts;
mod colours;
mod context_bar;
mod controls;
mod crop;
mod downloads;
mod dress;
mod edges;
mod fill;
mod finish;
mod generate;
mod help;
mod keyboard;
mod labels;
mod language;
mod large_text;
mod layers;
mod line_width;
mod live;
mod look;
mod lost;
mod measure;
mod next_size;
mod only_active;
mod outdoors;
mod outline;
mod packages;
mod palette;
mod paper;
mod parts;
mod points;
mod reading;
mod reference;
mod search;
mod settings_panel;
mod sheet_width;
mod slow_disk;
mod spray;
mod steps;
mod symbols;
mod tiles;
mod transform;
#[path = "../../../gpu/tests/it/turns.rs"]
mod turns;
mod typing;
mod undo;
mod updates;
mod words;
mod worked;

/// The established regional fixtures use small symbols; keep that geometric premise explicit.
fn small_symbol_scene(h: &mut Harness<'_, Editor>) {
    h.state_mut().run("map.set_content_scale", serde_json::json!({"scale":1}));
    until_committed(h);
}
