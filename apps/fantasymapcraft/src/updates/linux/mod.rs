//! How a copy on Linux becomes the newer version. Of the library only what looks and fetches is used, and how this copy came here. Its installing is not: it gives
//! root the path of a file in the person's folder and lets apt go back to an older version, and it renames an unpacked copy's files one by one with no
//! way back (read at craft-libs 2d9d096, `install.rs` and `self_update.rs`).
//!
//! In this order, and each step only if the one before held:
//!
//! 1. one update at a time over all windows of a person ([`shared::updating`]), and for an unpacked copy the lock of its folder;
//! 2. what is installed **now** is older than what is to come, whatever version this window is ([`Place::installed`]);
//! 3. the release's list of checksums, signed by a key the program knows ([`crate::signed`]), before anything large: it names the file, by the version
//!    and the system it is for;
//! 4. the file is no larger than any version of ours, and leaves the disk room ([`LIMITS`]);
//! 5. the file, summed through the handle it is then read by;
//! 6. what can be given up yet: for an unpacked copy the new folder, whole; for a package the password, and all that root looks at;
//! 7. the [`gate`], which the end of the program and the writing of a map are shut out by, and through it the installation ([`package`], [`unpacked`]).

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use craft_update::http::{Transfer, clean_downloads};
use craft_update::release::{Asset, Release};
use craft_update::self_update::{self, Install};
use craft_update::version::{Version, is_newer};
use craft_update::{Http, PackageKind, Paths, Stop, process};
use fantasymapcraft_ui_egui::{ByHand, NotInstalled, UpdateState, UpdateWay as Way};

use super::{AGENT, APP, shared};
use crate::signed::{self, Limits, Sums, Unfetched, Unsigned};
use gate::Gate;
use package::{Ended, Package};
use unpacked::{Folder, Not, Step};

pub mod gate;
pub mod package;
pub mod unpacked;

/// No version of ours is nearly as large; and the maps are left room.
const LIMITS: Limits = Limits { largest: 512 << 20, left: 256 << 20 };
/// How long a file stays that was fetched and not installed.
const KEEP_FETCHED: Duration = Duration::from_secs(7 * 24 * 3600);

/// The program's own file as it was at the start. Afterwards another version may have that name, and this one another or none.
static PROGRAM: OnceLock<Option<PathBuf>> = OnceLock::new();

fn running_from() -> Option<PathBuf> {
    std::env::current_exe().and_then(|exe| exe.canonicalize()).ok()
}

/// Where this program lay when it started.
pub fn program() -> Option<&'static Path> {
    PROGRAM.get_or_init(running_from).as_deref()
}

/// Where a copy is that can be replaced, and how.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Place {
    /// The system's package, with its program.
    Package(PathBuf),
    /// Unpacked in a folder. Whether that may be exchanged is another question ([`Folder::may_be_exchanged`]).
    Unpacked(Folder),
}

impl Place {
    fn here() -> Option<Place> {
        let exe = program()?;
        if running_from().as_deref() != Some(exe) {
            // Replaced since it started: by its place, as the library would look at where it lies now.
            return if exe == Path::new("/usr/bin/fantasymapcraft") { Some(Place::Package(exe.to_owned())) } else { Folder::of(exe).map(Place::Unpacked) };
        }
        // An AppImage is one only when the program runs out of it, and none is replaced: the variable that names it is inherited, so a program started
        // from a terminal that is one would be taken for that.
        match self_update::current(&APP)? {
            Install::Package(PackageKind::Deb, exe) => Path::new(package::PKEXEC).is_file().then_some(Place::Package(exe)),
            Install::Standalone(_) => Folder::of(exe).map(Place::Unpacked),
            _ => None,
        }
    }

    fn ending(&self) -> &'static str {
        match self {
            Place::Package(_) => "deb",
            Place::Unpacked(_) => "tar.gz",
        }
    }

    /// The file of `release` this copy is replaced by: the one with the very name that version has for it, so an old file under a new release is none.
    fn file<'a>(&self, release: &'a Release) -> Option<&'a Asset> {
        let version = release.version.as_ref()?;
        let name = format!("fantasymapcraft-{version}-linux-{}.{}", std::env::consts::ARCH, self.ending());
        release.assets.iter().find(|asset| asset.name == name)
    }

    /// The version that is installed now.
    fn installed(&self) -> Option<Version> {
        match self {
            Place::Package(_) => package::installed(),
            Place::Unpacked(folder) => folder.installed(),
        }
    }

    /// The start of what is installed, and its version, where that is `new` or newer.
    fn has(&self, new: &Version, updates: &Path) -> Option<(Restart, String)> {
        self.installed().filter(|installed| !is_newer(new, installed)).map(|installed| (self.restart(updates), installed.to_string()))
    }

    /// Starts what is installed once this program has ended.
    pub fn restart(&self, updates: &Path) -> Restart {
        match self {
            Place::Package(exe) => Restart { exe: exe.clone(), before: None },
            Place::Unpacked(folder) => Restart { exe: folder.program(), before: folder.before(updates) },
        }
    }
}

/// The start of the new version, once this one has ended.
#[derive(Debug)]
pub struct Restart {
    exe: PathBuf,
    /// The program that can take the new one's place again, for as long as it is there.
    before: Option<PathBuf>,
}

/// `$1`: the process that ends first, `$2`: the new program, `$3`: the one before, if that is kept. It is there until the new one has drawn its first
/// frames, so a failure while it is there is one of the start.
pub const RESTART: &str = r#"i=0
while kill -0 "$1" 2>/dev/null && [ "$i" -lt 600 ]; do sleep 0.1; i=$((i + 1)); done
"$2" && exit 0
[ -n "$3" ] && [ -x "$3" ] && exec "$3" --put-back"#;

impl Restart {
    pub fn command(&self, ends: u32) -> Command {
        let mut starts = process::command("/bin/sh");
        starts.args(["-c", RESTART, "sh", &ends.to_string()]).arg(&self.exe).arg(self.before.as_deref().unwrap_or(Path::new("")));
        starts
    }

    /// Call it when this program's end is certain.
    pub fn start(self) -> Result<(), String> {
        process::spawn_detached(self.command(std::process::id()))
    }
}

/// What a window knows of installing.
pub struct Machine {
    pub keys: Vec<Vec<u8>>,
    gate: Arc<Gate>,
    /// Where this copy is, given in tests, and what is done at each step.
    #[cfg(test)]
    pub place: Option<Place>,
    #[cfg(test)]
    pub at: fn(Step),
    #[cfg(test)]
    pub limits: Limits,
}

impl Default for Machine {
    fn default() -> Machine {
        Machine {
            keys: crate::keys::keys(crate::keys::KEYS),
            gate: Arc::default(),
            #[cfg(test)]
            place: None,
            #[cfg(test)]
            at: |_| {},
            #[cfg(test)]
            limits: LIMITS,
        }
    }
}

/// What one update is made with.
struct Work {
    release: Release,
    place: Option<Place>,
    dir: PathBuf,
    keys: Vec<Vec<u8>>,
    stop: Arc<Stop>,
    gate: Arc<Gate>,
    at: fn(Step),
    limits: Limits,
}

impl Machine {
    fn given(&self) -> (Option<Place>, fn(Step), Limits) {
        #[cfg(test)]
        return (self.place.clone(), self.at, self.limits);
        #[cfg(not(test))]
        (None, |_| {}, LIMITS)
    }

    /// How this copy becomes a release; and what starts if that, or a newer one, is in place by now: another window put it there. `updates`: the folder of
    /// that name.
    pub fn way(&self, updates: Option<PathBuf>) -> impl FnOnce(&Release) -> (Way, Option<(Restart, String)>) + Send + 'static {
        let (signed, given) = (!self.keys.is_empty(), self.given().0);
        move |release| {
            let by_hand = |why| (Way::ByHand(why), None);
            // Without a data folder there is nowhere to fetch it to.
            let here = given.or_else(Place::here).zip(updates);
            if let Some(there) = here.as_ref().zip(release.version.as_ref()).and_then(|((place, updates), new)| place.has(new, updates)) {
                return (Way::ByHand(ByHand::Copy), Some(there));
            }
            // However this copy would get it. The tests make their releases beside a program whose maps may be drafts.
            if fantasymapcraft_ui_egui::MAPS_ARE_DRAFTS && !cfg!(test) {
                return by_hand(ByHand::Draft);
            }
            let Some((place, _)) = here else { return by_hand(ByHand::Copy) };
            let Some(file) = place.file(release) else { return by_hand(ByHand::NoFile) };
            if !signed || !release.assets.iter().any(|a| a.name == signed::SIGNATURE) {
                return by_hand(ByHand::Unsigned);
            }
            match &place {
                Place::Package(_) => (Way::Itself { password: true, bytes: file.size }, None),
                Place::Unpacked(folder) => match folder.may_be_exchanged() {
                    Ok(_) => (Way::Itself { password: false, bytes: file.size }, None),
                    Err(Not::Ours(what)) => {
                        log::warn!("{what} is not of this version");
                        by_hand(ByHand::Others)
                    }
                    Err(_) => by_hand(ByHand::Copy),
                },
            }
        }
    }

    /// Puts `release` in place, in a thread beside the window; `dir` is `updates/`. With the version that is there then.
    pub fn install(
        &self,
        release: Release,
        dir: &Path,
        stop: Arc<Stop>,
    ) -> impl FnOnce(&dyn Fn(UpdateState)) -> Result<(Restart, String), NotInstalled> + Send + 'static {
        let (place, at, limits) = self.given();
        let work = Work { release, place, dir: dir.to_owned(), keys: self.keys.clone(), stop, gate: Arc::clone(&self.gate), at, limits };
        move |tell| work.done(tell)
    }

    pub fn may(&self, may: bool) {
        self.gate.may(may);
    }

    pub fn close(&self, closing: bool) -> bool {
        self.gate.close(closing)
    }
}

impl Work {
    fn done(self, tell: &dyn Fn(UpdateState)) -> Result<(Restart, String), NotInstalled> {
        let other = NotInstalled::Other;
        let place = self.place.clone().or_else(Place::here).ok_or_else(|| other("this copy cannot be replaced any more".to_owned()))?;
        let _one = shared::updating(&self.dir).map_err(other)?.ok_or(NotInstalled::Elsewhere)?;
        let _folder = match &place {
            Place::Unpacked(folder) => Some(folder.lock().map_err(other)?.ok_or(NotInstalled::Elsewhere)?),
            Place::Package(_) => None,
        };
        let new = self.release.version.clone().ok_or_else(|| other("the release has no version".to_owned()))?;
        if let Some(there) = place.has(&new, &self.dir) {
            return Ok(there);
        }
        if let Place::Unpacked(folder) = &place {
            folder.tidy(&self.dir).map_err(other)?;
            if folder.before(&self.dir).is_some() && folder.installed().is_some_and(|installed| installed.to_string() != super::VERSION) {
                // A version that is in place and has not shown yet that it starts comes first: there is one way back, and it is for that.
                return place
                    .installed()
                    .map(|installed| (place.restart(&self.dir), installed.to_string()))
                    .ok_or_else(|| other("no version is there".to_owned()));
            }
        }
        let file = place.file(&self.release).ok_or_else(|| other("the release has no file for this copy".to_owned()))?;
        let version = new.to_string();

        let http = Http::new(AGENT).map_err(other)?;
        let not_vouched = |why: &str| {
            log::warn!("{} is not installed: {why}", file.name);
            NotInstalled::NotVouched
        };
        let sums = Sums::of(&http, &self.release, &self.keys).map_err(|why| match why {
            Unsigned::Unreached(why) => {
                log::warn!("the signed list: {why}");
                NotInstalled::Connection
            }
            Unsigned::NotVouched(why) => not_vouched(&why),
        })?;
        let sum = sums.file(&file.name).ok_or_else(|| not_vouched("the signed list does not have it"))?;
        let downloads = downloads(&self.dir);
        only(&downloads, &file.name);
        let mut progress = |transfer: Transfer| {
            tell(match transfer {
                Transfer::Bytes { done, total } => UpdateState::Fetching { done, total, again: false },
                Transfer::Reconnecting { done, total } => UpdateState::Fetching { done, total, again: true },
            });
        };
        let stopped = |why: String| if self.stop.check().is_err() { NotInstalled::Stopped } else { other(why) };
        let package = signed::fetch(&http, file, sum, &downloads, self.limits, &self.stop, &mut progress).map_err(|why| match why {
            Unfetched::NotVouched(why) => not_vouched(&why),
            Unfetched::NoRoom => NotInstalled::NoRoom,
            Unfetched::Stopped => NotInstalled::Stopped,
            Unfetched::Connection => NotInstalled::Connection,
            Unfetched::Other(why) => other(why),
        })?;
        tell(UpdateState::Checking);
        let fetched = downloads.join(&file.name);

        let ended = match &place {
            Place::Package(_) => {
                tell(UpdateState::Asking);
                let package = Package { file: package, length: file.size, sum, version: &version };
                package::install(package::PKEXEC, package::SCRIPT, package, &self.gate, &self.stop, &|| tell(UpdateState::Installing))
            }
            Place::Unpacked(folder) => {
                let not = |why: Not| match why {
                    Not::Ours(what) => {
                        log::warn!("{what} is not of this version");
                        NotInstalled::Others
                    }
                    Not::NoRoom => NotInstalled::NoRoom,
                    Not::Other(why) => stopped(why),
                };
                let made = folder.stage(&self.dir, package, &version, self.limits.left, &self.stop, &self.at).map_err(not)?;
                let switched = self.gate.enter(&self.stop, None).map_err(Not::Other).and_then(|_installing| {
                    tell(UpdateState::Installing);
                    made.switch(&self.at)
                });
                made.drop_it();
                switched.map_err(not)?;
                (self.at)(Step::Switched);
                Ended::Installed
            }
        };
        match ended {
            Ended::Installed => {
                let _ = std::fs::remove_file(&fetched);
                shared::installed(&self.dir, &version);
                Ok((place.restart(&self.dir), version))
            }
            Ended::There => place.has(&new, &self.dir).ok_or_else(|| other("another version is installed".to_owned())),
            Ended::Refused => Err(NotInstalled::Permission),
            Ended::Stopped => Err(NotInstalled::Stopped),
            Ended::Another => {
                let _ = std::fs::remove_file(&fetched);
                Err(not_vouched("root got another file than was signed"))
            }
            Ended::NoRoom => Err(NotInstalled::NoRoom),
            Ended::Elsewhere => Err(NotInstalled::Elsewhere),
            Ended::Others => Err(NotInstalled::OtherPackages),
            Ended::Failed(why) => Err(other(why)),
            Ended::Halfway(why) => Err(NotInstalled::Halfway(why)),
        }
    }
}

/// Where packages are fetched to, in `updates/`.
pub fn downloads(dir: &Path) -> PathBuf {
    Paths::under(dir).downloads()
}

/// Takes from `downloads` what was fetched of other versions, and what is old.
fn only(downloads: &Path, name: &str) {
    clean_downloads(downloads, KEEP_FETCHED, KEEP_FETCHED);
    let Ok(all) = std::fs::read_dir(downloads) else { return };
    for file in all.flatten().filter(|file| !file.file_name().to_string_lossy().starts_with(name)) {
        // Another try is made with the next update.
        let _ = std::fs::remove_file(file.path());
    }
}

/// This program has shown its first pictures; `updates`: the folder of that name.
pub fn shown(updates: PathBuf) {
    let Some(exe) = program() else { return };
    let tidies = std::thread::Builder::new()
        .name("the version before".into())
        .spawn(move || unpacked::shown(&updates, exe, Path::new("/proc/self/exe"), super::VERSION));
    if let Err(e) = tidies {
        log::warn!("the version before is not removed: {e}");
    }
}

/// `--put-back`: the newer version ended as it started, and this one, kept beside it, takes its place again. The version that failed.
pub fn put_back(updates: &Path) -> Result<String, String> {
    let exe = running_from().ok_or("this program does not know where it lies")?;
    let (folder, failed) = unpacked::put_back(updates, &exe)?;
    // From now on it is where it was; asked for before this, it would be where it was kept.
    PROGRAM.set(Some(folder.program())).map_err(|_| "it is asked for too late")?;
    Ok(failed)
}
