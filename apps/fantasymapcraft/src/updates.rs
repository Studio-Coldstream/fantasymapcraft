//! Newer versions of the program: found, fetched, checked and put in place, for the editor's Update Software ([`fantasymapcraft_ui_egui::Updates`]).
//! craft-libs' `craft-update` looks and fetches; nothing else of ours knows that library.
//!
//! **Its engine without its window.** Its `Updater` opens a card of its own as soon as it finds something, and shows neither what is new nor how far
//! it is, so the window is ours. And the installing is ours: why, and what replaces it, is in `updates/linux/mod.rs`. Of the library this relies on, as read at craft-libs
//! 2d9d096 (`crates/update`):
//!
//! - `Http::get_api`, `get_text`, `get_bytes`: https alone, by the system's certificates and proxy, with nothing in the request but the address and
//!   [`AGENT`], and no more read than their limit;
//! - `Http::download`: no more than the length it is given, taken up where it stopped, and only a file with the SHA-256 it is given gets its name;
//! - `release::parse_github_release_list`: drafts and pre-releases left out, only files of our repository and that release;
//! - `self_update::current`: how this copy came here, and `None` where it cannot replace itself.
//!
//! **What is trusted** (D353). A file is installed only when `SHA256SUMS.txt.sig` signs `SHA256SUMS.txt` with a key in `update-keys.txt` and that list has
//! the file's name with its SHA-256. Without a key in the program nothing is installed.
//!
//! **Where it writes**: `updates/` in the app's data folder, which automation clients cannot reach and all windows share (`updates/shared.rs`), and beside the
//! folder of an unpacked copy.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

use craft_update::http::Fetched;
use craft_update::release::{Release, parse_github_release_list};
use craft_update::{App, Http, Stop, version};
use fantasymapcraft_platform::about;
use fantasymapcraft_ui_egui::{Kept, LookFailed, NewVersion, NotInstalled, UpdateState, Updates};

#[cfg(not(target_os = "linux"))]
#[path = "updates/elsewhere.rs"]
mod machine;
#[cfg(target_os = "linux")]
#[path = "updates/linux/mod.rs"]
mod machine;
pub mod shared;
#[cfg(test)]
mod tests;

pub use machine::*;

const VERSION: &str = env!("CARGO_PKG_VERSION");
/// What a request says of who asks: the program and its version, and nothing of the person.
pub const AGENT: &str = concat!("FantasyMapCraft/", env!("CARGO_PKG_VERSION"));
const REPOSITORY: &str = about::PROJECT;
/// `release` or `trial`, as the packaging scripts say when they build; nothing in a build by hand.
const PACKAGE: Option<&str> = option_env!("FANTASYMAPCRAFT_PACKAGE");
/// How long the program waits as it ends for what is under way to be given up.
const GIVEN_UP: Duration = Duration::from_secs(3);

/// This program has shown its first pictures: the version before it, if one is kept, can go.
pub fn first_pictures() {
    if let Some(data) = crate::data_folder() {
        shown(folder(&data));
    }
}

/// `updates/` in the app's data folder.
pub fn folder(data: &Path) -> PathBuf {
    data.join("updates")
}

/// The program as the library knows it. Its own words ("by ArtCraft", its page) are never shown; they are set or empty all the same.
static APP: App = App {
    developer: "The FantasyMapCraft contributors",
    bundle_id_override: Some(crate::APP_ID),
    ..App::new("fantasymapcraft", "FantasyMapCraft", "Paint maps of worlds, cities and battles", repository(REPOSITORY))
};

/// `owner/name` of the address `https://github.com/owner/name`.
const fn repository(address: &'static str) -> &'static str {
    let (host, repository) = address.as_bytes().split_at(HOST.len());
    let mut i = 0;
    while i < host.len() {
        assert!(host[i] == HOST.as_bytes()[i], "the repository is looked up on GitHub");
        i += 1;
    }
    match std::str::from_utf8(repository) {
        Ok(repository) => repository,
        Err(_) => "",
    }
}
const HOST: &str = "https://github.com/";

/// Where releases are asked for and fetched from: GitHub, or for a try a copy of it on this computer.
#[derive(Clone, Debug)]
struct Source {
    api: String,
    /// Stands for `https://github.com/` in the links of the files.
    files: Option<String>,
}

impl Source {
    /// GitHub. A program built with the feature `local-mirror`, which no package is, asks the address in `FANTASYMAPCRAFT_UPDATE_MIRROR` instead.
    fn usual() -> Source {
        #[cfg(feature = "local-mirror")]
        if let Ok(mirror) = std::env::var("FANTASYMAPCRAFT_UPDATE_MIRROR") {
            return Source { api: mirror.clone(), files: Some(format!("{mirror}/")) };
        }
        Source { api: "https://api.github.com".to_owned(), files: None }
    }
}

/// What the thread beside the window tells.
enum Told {
    State(UpdateState),
    Found(Release, Arc<NewVersion>),
    Ready(Restart, String),
}

type Wake = Arc<dyn Fn() + Send + Sync>;

/// The desktop app's [`Updates`].
pub struct SelfUpdate {
    /// `updates/` in the app's data folder; without one the program looks and tells, and installs nothing.
    dir: Option<PathBuf>,
    kept: Kept,
    from: Source,
    machine: Machine,
    state: UpdateState,
    found: Option<(Release, Arc<NewVersion>)>,
    told: Option<Receiver<Told>>,
    stop: Arc<Stop>,
    restart: Option<Restart>,
}

/// What an update left for this start.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct After {
    /// The version it put in place, which is this one.
    pub updated: Option<String>,
    /// The map that was open.
    pub map: Option<String>,
}

impl SelfUpdate {
    /// `data`: the app's data folder.
    pub fn new(data: Option<&Path>) -> SelfUpdate {
        let dir = data.map(folder);
        let kept = dir.as_deref().map(shared::kept).unwrap_or_default();
        SelfUpdate {
            dir,
            kept,
            from: Source::usual(),
            machine: Machine::default(),
            state: UpdateState::Idle,
            found: None,
            told: None,
            stop: Arc::default(),
            restart: None,
        }
    }

    /// What the last update left for this start; once.
    pub fn after(&self) -> After {
        let Some(dir) = &self.dir else { return After::default() };
        let updated = shared::take_installed(dir).filter(|version| version.trim() == VERSION);
        let map = shared::take(dir, shared::REOPEN).filter(|map| Path::new(map).is_file());
        After { updated, map }
    }

    /// Starts `work` on a thread of its own, which tells what it comes to.
    fn beside(&mut self, wake: Wake, work: impl FnOnce(&dyn Fn(Told)) + Send + 'static) {
        let (tx, rx): (Sender<Told>, _) = channel();
        self.told = Some(rx);
        let run = move || {
            let tell = |told| {
                // Nobody listens once the window is gone.
                let _ = tx.send(told);
                wake();
            };
            work(&tell);
        };
        if let Err(e) = std::thread::Builder::new().name("update".into()).spawn(run) {
            self.told = None;
            self.state = UpdateState::NotLooked(LookFailed::Answer(e.to_string()));
        }
    }

    fn busy(&self) -> bool {
        self.told.is_some()
    }

    fn hear(&mut self, told: Told) {
        self.state = match told {
            Told::State(state) => state,
            Told::Found(release, new) => {
                self.found = Some((release, Arc::clone(&new)));
                UpdateState::Found(new)
            }
            Told::Ready(restart, version) => {
                self.restart = Some(restart);
                UpdateState::Ready(version)
            }
        };
    }
}

impl Updates for SelfUpdate {
    fn looks_by_itself(&self) -> bool {
        // Without a data folder it could not remember that it did, and would at every start.
        self.dir.is_some() && PACKAGE == Some("release") && version::parse(VERSION).is_some_and(|v| version::is_stable(&v))
    }

    fn kept(&self) -> Kept {
        self.kept
    }

    fn keep(&mut self, change: &mut dyn FnMut(Kept) -> Kept) -> bool {
        let Some(dir) = &self.dir else { return false };
        match shared::change(dir, change) {
            Ok(kept) => {
                self.kept = kept;
                true
            }
            Err(e) => {
                log::warn!("what is kept of updates was not written: {e}");
                false
            }
        }
    }

    fn look(&mut self, wake: Wake) {
        // What is in place already is the newest there was; a restart starts it.
        if self.busy() || matches!(self.state, UpdateState::Ready(_)) {
            return;
        }
        self.state = UpdateState::Looking;
        let (from, way) = (self.from.clone(), self.machine.way(self.dir.clone()));
        self.beside(wake, move |tell| {
            tell(match look(&from, VERSION) {
                Ok(Some(release)) => {
                    let (way, there) = way(&release);
                    if let Some((restart, version)) = there {
                        return tell(Told::Ready(restart, version));
                    }
                    let new = NewVersion { version: release.version_label(), notes: release.notes.clone(), page: page(&release), way };
                    Told::Found(release, Arc::new(new))
                }
                Ok(None) => Told::State(UpdateState::Newest),
                Err(why) => Told::State(UpdateState::NotLooked(why)),
            });
        });
    }

    fn state(&mut self) -> UpdateState {
        while let Some(rx) = &self.told {
            match rx.try_recv() {
                Ok(told) => self.hear(told),
                Err(std::sync::mpsc::TryRecvError::Empty) => break,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    self.told = None;
                    // The thread always ends with what it came to, but for one that broke off.
                    let broke = || "it stopped unexpectedly".to_owned();
                    match self.state {
                        UpdateState::Looking => self.state = UpdateState::NotLooked(LookFailed::Answer(broke())),
                        UpdateState::Fetching { .. } | UpdateState::Checking | UpdateState::Asking | UpdateState::Installing => {
                            self.state = UpdateState::NotInstalled(NotInstalled::Other(broke()));
                        }
                        _ => {}
                    }
                }
            }
        }
        self.state.clone()
    }

    fn found(&self) -> Option<Arc<NewVersion>> {
        self.found.as_ref().map(|(_, new)| Arc::clone(new))
    }

    fn install(&mut self, wake: Wake) {
        if self.busy() {
            return;
        }
        let Some((release, dir)) = self.found.as_ref().map(|(release, _)| release.clone()).zip(self.dir.clone()) else { return };
        self.state = UpdateState::Fetching { done: 0, total: 0, again: false };
        self.stop = Arc::default();
        let work = self.machine.install(release, &dir, Arc::clone(&self.stop));
        self.beside(wake, move |tell| {
            let came = work(&|state| tell(Told::State(state)));
            tell(match came {
                Ok((restart, version)) => Told::Ready(restart, version),
                Err(why) => Told::State(UpdateState::NotInstalled(why)),
            });
        });
    }

    fn may_install(&mut self, may: bool) {
        self.machine.may(may);
    }

    fn closing(&mut self, closing: bool) -> bool {
        self.machine.close(closing)
    }

    fn stop(&mut self) {
        self.stop.cancel();
    }

    fn leave(&mut self) {
        self.stop.cancel();
        let until = Instant::now() + GIVEN_UP;
        // What is told meanwhile counts: something may have been put in place in this last moment.
        while self.state.is_under_way() && Instant::now() < until {
            let _ = self.state();
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    fn restart(&mut self, map: Option<&str>) {
        let Some(restart) = self.restart.take() else { return };
        if let (Some(dir), Some(map)) = (&self.dir, map)
            && let Err(e) = craft_update::paths::write_atomic(&dir.join(shared::REOPEN), map.as_bytes())
        {
            log::warn!("the map to open again was not written down: {e}");
        }
        if let Err(e) = restart.start() {
            // The new version is in place all the same, and starts when the person starts it.
            eprintln!("FantasyMapCraft could not be started again: {e}");
        }
    }
}

/// Whether `proxy` is of the kind that what we fetch with cannot ask: it breaks off where one is set.
pub fn is_socks(proxy: &ureq::Proxy) -> bool {
    !matches!(proxy.protocol(), ureq::ProxyProtocol::Http | ureq::ProxyProtocol::Https)
}

/// The newest version given out at `from`, where it is newer than `running`. Drafts and pre-releases are none.
fn look(from: &Source, running: &str) -> Result<Option<Release>, LookFailed> {
    if craft_update::proxy::pick().as_ref().is_some_and(is_socks) {
        return Err(LookFailed::Socks);
    }
    let http = Http::new(AGENT).map_err(LookFailed::Answer)?;
    let url = format!("{}/repos/{}/releases?per_page=30", from.api, APP.repo);
    let text = match http.get_api(&url, None) {
        Ok(Fetched::Body { text, .. }) => text,
        // A repository that is private or not there answers the same.
        Ok(Fetched::NotFound) => return Err(LookFailed::Nothing),
        Ok(Fetched::RateLimited { .. }) => return Err(LookFailed::Limited),
        Ok(Fetched::NotModified) => return Err(LookFailed::Answer("no answer to a first question".to_owned())),
        Err(why) if why.starts_with("couldn't reach") => return Err(LookFailed::Network(why)),
        Err(why) => return Err(LookFailed::Answer(why)),
    };
    let mut release = parse_github_release_list(&text, APP.repo, false).map_err(LookFailed::Answer)?.ok_or(LookFailed::Nothing)?;
    if let Some(files) = &from.files {
        for asset in &mut release.assets {
            asset.url = asset.url.replacen(HOST, files, 1);
        }
    }
    let running = version::parse(running);
    let newer = release.version.as_ref().zip(running.as_ref()).is_some_and(|(new, running)| version::offers_update(new, running));
    Ok(newer.then_some(release))
}

/// The page of `release`, as the browser may be given it.
fn page(release: &Release) -> String {
    if about::is_ours(&release.html_url) { release.html_url.clone() } else { about::RELEASES.to_owned() }
}
