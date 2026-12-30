//! Newer versions of the program (D352, D353): what the host finds of them and does about them ([`Updates`]), when the editor has it look, and what it
//! says. The window is `panels::update`'s. The editor asks nobody anything itself: a host that gives no [`Updates`] (a browser, tests) has no
//! Update Software.
//!
//! **When it looks.** When asked, and by itself at most once a day where the host's build does so ([`Updates::looks_by_itself`]) and the setting
//! `updates.at_start` is on: not in the first minute after a start, and not at the first start of all, which only says that it will and where that
//! is turned off. What it finds by itself goes into the status line, never over the work, and what it does not find is not said.

use std::sync::Arc;
use std::time::Duration;

use super::Editor;
use crate::i18n::{tr, trf};

/// A newer version, as the host found it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewVersion {
    pub version: String,
    /// What is new in it, in the words of who gave it out (Markdown).
    pub notes: String,
    /// The page it can be got from.
    pub page: String,
    /// How this copy can become it.
    pub way: Way,
}

/// How a copy of the program becomes a newer one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Way {
    /// It replaces itself; whether the system asks for a password first, and how many bytes are fetched (0: not known).
    Itself {
        password: bool,
        bytes: u64,
    },
    ByHand(ByHand),
}

/// Why a person has to get the newer version from its page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ByHand {
    /// Copies on this system do not replace themselves yet.
    System,
    /// This copy cannot: it lies where the person may not write, belongs to another package manager, or was built by hand.
    Copy,
    /// The release has no file of the kind this copy came from.
    NoFile,
    /// There is something in the program's folder that did not come with it, and nothing of a person's is moved.
    Others,
    /// This program knows no key a release could be signed with, or the release has no signature.
    Unsigned,
    /// The map files of this program are drafts, which a release does not read: who installs it must know that first.
    Draft,
}

/// Whether this program's map files are drafts yet ([`ByHand::Draft`]).
pub const MAPS_ARE_DRAFTS: bool = fantasymapcraft_format::bundle::DRAFT;

/// Why nothing is known of newer versions.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LookFailed {
    /// No version was given out there, or the place is not there or not public.
    Nothing,
    /// Too many asked from this internet address; it goes again within an hour.
    Limited,
    /// Nobody answered: no network, or a proxy that does not let it through. In the network's words.
    Network(String),
    /// The proxy that is set is of a kind this program cannot ask.
    Socks,
    /// The answer was no answer.
    Answer(String),
}

/// Why the newer version is not installed. Nothing of the program was changed, but for [`NotInstalled::Halfway`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NotInstalled {
    /// The person stopped it.
    Stopped,
    /// The connection was lost and did not come back; what has arrived is kept for the next time.
    Connection,
    /// The system's question for a password was refused, or could not be asked.
    Permission,
    /// The signature is missing, wrong, or by a key this program does not know, or the file is not the one it is for.
    NotVouched,
    /// Another window is at it.
    Elsewhere,
    /// The disk has too little room for it.
    NoRoom,
    /// There is something in the program's folder that did not come with it.
    Others,
    /// The system would have to change other programs' packages too, or refuses this one.
    OtherPackages,
    /// The system began to install it and did not come to the end, in its words.
    Halfway(String),
    /// In the words of what failed.
    Other(String),
}

/// What the host is about.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum UpdateState {
    #[default]
    Idle,
    Looking,
    Newest,
    NotLooked(LookFailed),
    Found(Arc<NewVersion>),
    /// `done` of `total` bytes are here (`total` 0: not known); `again` while a lost connection is tried again.
    Fetching {
        done: u64,
        total: u64,
        again: bool,
    },
    /// The file is compared with what the signed list says of it.
    Checking,
    /// The system asks for the password, and looks at what it is given: nothing is changed yet, and it can be given up.
    Asking,
    /// The program's files are being replaced, which nothing stops any more.
    Installing,
    /// The new files are in place: the next start is of this version.
    Ready(String),
    NotInstalled(NotInstalled),
}

impl UpdateState {
    /// Whether a new version is on its way: fetched, checked, asked for or installed.
    pub fn is_under_way(&self) -> bool {
        matches!(self, UpdateState::Fetching { .. } | UpdateState::Checking | UpdateState::Asking | UpdateState::Installing)
    }
}

/// What the host remembers between two starts.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Kept {
    /// The person knows that the program looks for newer versions and where to turn it off: they let the note of it go, or had a day to read it.
    pub told: bool,
    /// When that note was first there, by the wall clock.
    pub noted_ms: Option<i64>,
    /// When it last looked, by the wall clock. It never goes back.
    pub looked_ms: Option<i64>,
    /// When the last look was found to lie ahead, by a clock that was set back since. A day after that by the same clock it is time again: a clock that was
    /// years ahead once does not end all looking.
    pub ahead_ms: Option<i64>,
}

/// What finds newer versions and puts them in place: the desktop app's. Everything that waits runs beside the window; `wake` draws a frame.
pub trait Updates {
    /// Whether this build may look without being asked: one given out as a version, no trial and none built by hand.
    fn looks_by_itself(&self) -> bool;
    fn kept(&self) -> Kept;
    /// Changes what is kept as it is by now, for every window of the person reads and writes the same; [`Updates::kept`] is what came of it. Whether it could be.
    fn keep(&mut self, change: &mut dyn FnMut(Kept) -> Kept) -> bool;
    /// Asks whether there is a newer version. Nothing while something is under way.
    fn look(&mut self, wake: Arc<dyn Fn() + Send + Sync>);
    fn state(&mut self) -> UpdateState;
    /// The newer version found last, also while it is fetched and after that failed.
    fn found(&self) -> Option<Arc<NewVersion>>;
    /// Fetches, checks and installs what was found.
    fn install(&mut self, wake: Arc<dyn Fn() + Send + Sync>);
    /// Whether the files may be replaced now; what was fetched waits until they may.
    fn may_install(&mut self, may: bool);
    /// The program is about to end, or (`closing` false) goes on after all: whether it may. It may not while its files are being replaced, but for the
    /// system's own installer that takes long, which needs the program no more. Once it may, nothing begins to be replaced until it goes on.
    fn closing(&mut self, closing: bool) -> bool;
    /// Stops fetching. What is being installed goes on.
    fn stop(&mut self);
    /// The program ends now: what is fetched, checked or asked for is given up, which is waited for a moment.
    fn leave(&mut self);
    /// The program is ending: the new one starts once it has, with the map at `map`.
    fn restart(&mut self, map: Option<&str>);
}

/// The least between two looks nobody asked for, by the wall clock.
const DAY_MS: i64 = 24 * 3600 * 1000;
/// How long after a start the program looks by itself at the soonest.
const FIRST_MINUTE: Duration = Duration::from_secs(60);

/// How long an installation is waited for where the program has to end.
const INSTALLING: Duration = Duration::from_secs(60);

/// The editor's side of [`Updates`].
#[derive(Default)]
pub(crate) struct Updating {
    host: Option<Box<dyn Updates>>,
    /// When the editor first drew, on the host's clock.
    since: Option<Duration>,
    /// The note that it looks was there at this start, so it looks from the next one on.
    first: bool,
    /// It looks because nobody asked: what comes of it is said only when there is something.
    quiet: bool,
    /// What this start has to say of an update, and whether it is bad news ([`Editor::was_updated`], [`Editor::was_put_back`]).
    begins: Option<(String, bool)>,
    /// The person asked, and it has not begun to look.
    wanted: bool,
    /// The state seen last.
    seen: UpdateState,
    /// "Update and restart" was pressed, and what came of it is not known yet.
    installs: bool,
    /// The close that has to wait for the files being replaced comes again after that.
    ends_after: bool,
    /// The window is asked to close so that the newer version starts; `asked` until that close came.
    restart: Option<Restart>,
}

struct Restart {
    asked: bool,
    /// The file of the map that is open, the last it had.
    map: Option<String>,
}

impl Editor {
    /// Gives the editor what finds and installs newer versions. Without it there is no Update Software.
    pub fn set_updates(&mut self, host: Box<dyn Updates>) {
        self.updating.host = Some(host);
    }

    pub(crate) fn may_update(&self) -> bool {
        self.updating.host.is_some()
    }

    /// This is the first start of `version`, which put itself in place: said once the map it opens is open, with what was said of that.
    pub fn was_updated(&mut self, version: String) {
        self.updating.begins = Some((trf("FantasyMapCraft was updated to {version}.", &[("version", &version)]), false));
    }

    /// The newer `version` did not start, and this one, which was kept, has its place again: said as [`Editor::was_updated`] is.
    pub fn was_put_back(&mut self, version: &str) {
        let back = trf("FantasyMapCraft {version} did not start on this computer, so the version you had is back.", &[("version", version)]);
        self.updating.begins = Some((back, true));
    }

    fn say_what_was_before(&mut self) {
        if self.starts_with_a_map() {
            return;
        }
        let begins = self.updating.begins.take();
        let ended = self.last_end.take();
        if begins.is_none() && ended.is_none() {
            return;
        }
        let (before, bad) = self.said.clone().unwrap_or_default();
        let (begins, worse) = begins.unzip();
        let all = [ended.map(str::to_owned), begins, Some(before).filter(|said| !said.is_empty())];
        self.set_said(all.into_iter().flatten().collect::<Vec<_>>().join(" "), bad || ended.is_some() || worse.unwrap_or_default());
    }

    /// Whether this build looks without being asked, so that there is something to turn off.
    pub(crate) fn updates_itself(&self) -> bool {
        self.updating.host.as_ref().is_some_and(|h| h.looks_by_itself())
    }

    pub(crate) fn update_state(&self) -> &UpdateState {
        &self.updating.seen
    }

    pub(crate) fn update_found(&self) -> Option<Arc<NewVersion>> {
        self.updating.host.as_ref().and_then(|h| h.found())
    }

    /// Looks for a newer version because the person asks, unless one is being fetched or is in place; at this frame's end or the next one's start.
    pub(crate) fn look_for_update(&mut self) {
        self.updating.quiet = false;
        // Nor is what mends a broken installation looked away: the window has it for as long as the program runs.
        let stays = matches!(self.updating.seen, UpdateState::Ready(_) | UpdateState::NotInstalled(NotInstalled::Halfway(_)));
        self.updating.wanted = !self.updating.seen.is_under_way() && !stays;
    }

    fn look(&mut self, ctx: &egui::Context) {
        let now = self.host.clock.unix_ms();
        let Some(host) = &mut self.updating.host else { return };
        // Where it cannot be kept, the person who asked is answered all the same.
        host.keep(&mut |kept| looked(kept, now));
        host.look(waker(ctx));
    }

    pub(crate) fn install_update(&mut self, ctx: &egui::Context) {
        self.updating.installs = true;
        if let Some(host) = &mut self.updating.host {
            host.install(waker(ctx));
        }
    }

    pub(crate) fn stop_update(&mut self) {
        if let Some(host) = &mut self.updating.host {
            host.stop();
        }
    }

    /// Closes the window as the person would, which asks about unsaved work; once it has closed the newer version starts.
    pub(crate) fn restart_to_update(&mut self, ctx: &egui::Context) {
        self.prompt = None;
        self.say(told(&self.updating.seen, self.host.version).0);
        self.updating.restart = Some(Restart { asked: true, map: self.path().map(str::to_owned) });
        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
    }

    /// The version that starts once this map is closed, where the window closes for that.
    pub(crate) fn restarts_as(&self) -> Option<&str> {
        let UpdateState::Ready(version) = &self.updating.seen else { return None };
        self.updating.restart.as_ref().map(|_| version.as_str())
    }

    /// The window was opened again after its graphics device was lost, on `ctx`: a close for the newer version that the old one did not come to is asked
    /// for once more.
    pub(crate) fn restart_in_the_next_window(&self, ctx: &egui::Context) {
        if self.updating.restart.as_ref().is_some_and(|r| r.asked) {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }

    /// No window is left and the program is to end: waits, bounded, while its files are being replaced, and starts nothing.
    pub(crate) fn leave_updating(&mut self) {
        self.updating.restart = None;
        self.wait_installed();
    }

    /// Waits, bounded, until no file of the program is being replaced; from then on none is.
    fn wait_installed(&mut self) {
        let begun = self.host.monotonic.now();
        while let Some(host) = &mut self.updating.host {
            if host.closing(true) || self.host.monotonic.now().saturating_sub(begun) >= INSTALLING {
                return host.leave();
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    /// Whether the program may end now, as its files are not being replaced; from then on they are not. Where they are, that is said, and the window closes
    /// by itself once they are not.
    pub(super) fn may_end(&mut self) -> bool {
        let may = self.updating.host.as_mut().is_none_or(|host| host.closing(true));
        if !may {
            self.updating.ends_after = true;
            self.say(tr("The system is installing the new version. The editor closes once that is done."));
        }
        may
    }

    /// The program does not end after all.
    pub(super) fn goes_on(&mut self) {
        if let Some(host) = &mut self.updating.host {
            host.closing(false);
        }
    }

    /// The window was asked to close. By the person after a restart was called off: nothing starts again then.
    pub(super) fn close_was_asked(&mut self) {
        self.updating.restart = self.updating.restart.take().filter(|r| r.asked).map(|r| Restart { asked: false, ..r });
    }

    /// The map's file is at `path` now.
    pub(super) fn restart_opens(&mut self, path: &str) {
        if let Some(restart) = &mut self.updating.restart {
            restart.map = Some(path.to_owned());
        }
    }

    /// The window is closed and the program ends: the newer version starts, where that was asked for. The host calls it once no window is left, and
    /// not when one closes for its lost graphics device, after which another opens.
    pub fn ends(&mut self) {
        self.wait_installed();
        // What was put in place in this last moment counts too.
        if let Some(host) = &mut self.updating.host {
            self.updating.seen = host.state();
        }
        if let (Some(restart), Some(host)) = (self.updating.restart.take(), &mut self.updating.host) {
            host.restart(restart.map.as_deref());
        }
    }

    /// A close waits for the installation: once that takes long and goes on without this program, the person may close it all the same.
    fn offer_the_end(&mut self, ctx: &egui::Context) {
        let Some(host) = &mut self.updating.host else { return };
        if host.closing(true) {
            host.closing(false);
            self.updating.ends_after = false;
            self.say(tr("The system has been installing the new version for some minutes, and goes on by itself. You can close the editor now."));
        } else {
            ctx.request_repaint_after(Duration::from_secs(1));
        }
    }

    /// Hears what the host has come to, and has it look when it is time. Every frame.
    pub(crate) fn poll_updates(&mut self, ctx: &egui::Context) {
        self.say_what_was_before();
        if self.updating.host.is_none() {
            return;
        }
        if std::mem::take(&mut self.updating.wanted) {
            self.look(ctx);
        }
        let still = !self.saving_file();
        let state = self.updating.host.as_mut().map(|host| {
            host.may_install(still);
            host.state()
        });
        if self.updating.ends_after && self.updating.seen == UpdateState::Installing {
            self.offer_the_end(ctx);
        }
        if !still {
            // What waits for the write is told as it ends.
            ctx.request_repaint_after(Duration::from_millis(100));
        }
        if let Some(state) = state.filter(|s| *s != self.updating.seen) {
            let before = std::mem::replace(&mut self.updating.seen, state);
            let ends = !matches!(self.updating.seen, UpdateState::Installing) && std::mem::take(&mut self.updating.ends_after);
            // One that another window put in place, found by looking, waits for the person to say so.
            let asked = before.is_under_way() || self.updating.installs;
            self.updating.installs &= self.updating.seen.is_under_way();
            if ends {
                // The person closed the window meanwhile, and asked for no restart.
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            } else if asked && matches!((&self.updating.seen, &self.prompt), (UpdateState::Ready(_), Some(super::Prompt::Update))) {
                // "Update and restart", and the person waited for it.
                self.restart_to_update(ctx);
            }
            self.tell_update();
        }
        self.look_by_itself(ctx);
    }

    /// Says what has become of an update whose window is not open: what the person should know of it.
    fn tell_update(&mut self) {
        let window = matches!(self.prompt, Some(super::Prompt::Update)) || self.updating.restart.is_some();
        let now = self.updating.seen.clone();
        let quiet = std::mem::take(&mut self.updating.quiet) && !window;
        if let (true, UpdateState::Found(new)) = (quiet, &now) {
            if self.registry.settings().get().updates.skipped.as_deref() != Some(new.version.as_str()) {
                self.say(trf("FantasyMapCraft {version} is available: Help, Update Software shows what is new.", &[("version", &new.version)]));
            }
            return;
        }
        if quiet && matches!(now, UpdateState::Looking) {
            self.updating.quiet = true;
            return;
        }
        // The window says it itself.
        if !window && (matches!(now, UpdateState::Ready(_)) || !quiet && matches!(now, UpdateState::NotInstalled(_))) {
            let (mut said, bad) = told(&now, self.host.version);
            if matches!(now, UpdateState::NotInstalled(NotInstalled::Halfway(_))) {
                said = format!("{said} {}", tr("Help, Update Software shows how."));
            }
            if bad { self.warn(said) } else { self.say(said) }
        }
    }

    fn look_by_itself(&mut self, ctx: &egui::Context) {
        let Some(host) = &mut self.updating.host else { return };
        let (kept, wants, on) = (host.kept(), host.looks_by_itself(), self.registry.settings().get().updates.at_start);
        let now = self.host.monotonic.now();
        let since = *self.updating.since.get_or_insert(now);
        if wants && !kept.told {
            // Nothing is asked before the person could know of it, and turn it off.
            self.updating.first = true;
            let at = self.host.clock.unix_ms();
            let seen = |kept: Kept| match kept.noted_ms.map(|noted| at.saturating_sub(noted)) {
                None if on => Kept { noted_ms: Some(at), ..kept },
                // Who turned it off knows of it.
                Some(past) if past >= DAY_MS || !on => Kept { told: true, ..kept },
                // By a clock that was set back since: the day begins now.
                Some(..0) => Kept { noted_ms: Some(at), ..kept },
                _ => kept,
            };
            if seen(kept) != kept {
                host.keep(&mut |kept| seen(kept));
            }
        }
        if !wants || !on || self.updating.first || self.updating.seen != UpdateState::Idle {
            return;
        }
        let clock = self.host.clock.unix_ms();
        if ahead(kept, clock) == kept && !due(kept, clock) {
            return;
        }
        let at = since.saturating_add(FIRST_MINUTE);
        if now < at {
            return ctx.request_repaint_after(at.saturating_sub(now));
        }
        // Another window may have looked since this one read when.
        let mut now = false;
        let kept = host.keep(&mut |kept| {
            now = due(kept, clock);
            if now { looked(kept, clock) } else { ahead(kept, clock) }
        });
        // What cannot be remembered is not done by itself, or it would be at every start.
        self.updating.first |= !kept;
        if kept && now {
            self.updating.quiet = true;
            host.look(waker(ctx));
        }
    }
}

/// A look at `now` is kept: the last one never goes back, whatever became of the clock.
fn looked(kept: Kept, now: i64) -> Kept {
    ahead(Kept { looked_ms: Some(kept.looked_ms.map_or(now, |last| last.max(now))), ahead_ms: None, ..kept }, now)
}

/// Remembers when the last look was first found to lie ahead of `now`, and forgets that once it does not.
fn ahead(kept: Kept, now: i64) -> Kept {
    let lies_ahead = kept.looked_ms.is_some_and(|last| last > now);
    // Set back once more, the day begins anew.
    let since = kept.ahead_ms.filter(|since| *since <= now).unwrap_or(now);
    Kept { ahead_ms: lies_ahead.then_some(since), ..kept }
}

/// Whether a day has passed since the last look, or by a clock that was set back since, a day of that clock.
fn due(kept: Kept, now: i64) -> bool {
    let day = |since: Option<i64>| since.is_some_and(|since| (DAY_MS..).contains(&now.saturating_sub(since)));
    kept.looked_ms.is_none_or(|last| if last > now { day(kept.ahead_ms) } else { day(Some(last)) })
}

fn waker(ctx: &egui::Context) -> Arc<dyn Fn() + Send + Sync> {
    let ctx = ctx.clone();
    Arc::new(move || ctx.request_repaint())
}

/// What there is to say of `state`, and whether it is bad news; `running` is this program's version.
pub(crate) fn told(state: &UpdateState, running: &str) -> (String, bool) {
    let said = match state {
        UpdateState::Idle => String::new(),
        UpdateState::Looking => tr("Looking for a newer version…").to_owned(),
        UpdateState::Newest => trf("You have the newest version ({version}).", &[("version", running)]),
        UpdateState::NotLooked(why) => return (why.told(), true),
        UpdateState::Found(new) => trf("FantasyMapCraft {version} is available. You have {running}.", &[("version", &new.version), ("running", running)]),
        UpdateState::Fetching { again: true, .. } => tr("The connection was lost. Trying again…").to_owned(),
        UpdateState::Fetching { .. } => tr("Fetching the new version…").to_owned(),
        UpdateState::Checking => tr("Checking that the file is the one that was given out…").to_owned(),
        UpdateState::Asking => tr("Waiting for the system's permission…").to_owned(),
        UpdateState::Installing => tr("Installing the new version…").to_owned(),
        UpdateState::Ready(version) => trf("FantasyMapCraft {version} is installed. It is there when the program starts again.", &[("version", version)]),
        // What the person did, or may well have, is no fault.
        UpdateState::NotInstalled(why) => return (why.told(), !matches!(why, NotInstalled::Stopped | NotInstalled::Permission)),
    };
    (said, false)
}

impl Editor {
    /// Whether the note that the program looks by itself is there: until the person lets it go, or for a day.
    pub(crate) fn update_note(&self) -> bool {
        self.updates_itself() && self.registry.settings().get().updates.at_start && self.updating.host.as_ref().is_some_and(|h| !h.kept().told)
    }

    pub(crate) fn let_update_note_go(&mut self) {
        if let Some(host) = &mut self.updating.host {
            host.keep(&mut |kept| Kept { told: true, ..kept });
        }
    }
}

impl LookFailed {
    pub(crate) fn told(&self) -> String {
        match self {
            LookFailed::Nothing => tr("No version was found on the program's page.").to_owned(),
            LookFailed::Limited => tr("GitHub has been asked too often from this internet address. Try again in an hour.").to_owned(),
            LookFailed::Network(_) => tr("GitHub could not be reached. Is this computer on the internet?").to_owned(),
            LookFailed::Socks => {
                tr("This computer goes online through a SOCKS proxy, which FantasyMapCraft cannot use. Look for new versions with your browser.").to_owned()
            }
            LookFailed::Answer(_) => tr("GitHub gave no answer that could be read.").to_owned(),
        }
    }

    /// In the words of what failed, which are English.
    pub(crate) fn detail(&self) -> Option<&str> {
        match self {
            LookFailed::Network(why) | LookFailed::Answer(why) => Some(why),
            LookFailed::Nothing | LookFailed::Limited | LookFailed::Socks => None,
        }
    }
}

impl NotInstalled {
    pub(crate) fn told(&self) -> String {
        match self {
            NotInstalled::Stopped => tr("Stopped. Nothing was changed.").to_owned(),
            NotInstalled::Connection => tr("The connection was lost, so nothing was installed. What has arrived is kept: try again to go on from there.").to_owned(),
            NotInstalled::Permission => {
                tr("Nothing was installed: the system gave no permission. Try again, and type this computer's password in the window the system opens. If you do not have it, ask whoever looks after this computer.")
                    .to_owned()
            }
            NotInstalled::NotVouched => {
                tr("Nothing was installed: the program and your maps are as they were. The file that was fetched could not be confirmed as coming from FantasyMapCraft's makers, so do not install it by hand either. Try again later, and if it happens again, report it.")
                    .to_owned()
            }
            NotInstalled::Elsewhere => tr("Another window of FantasyMapCraft is installing a new version. Nothing was changed from here.").to_owned(),
            NotInstalled::NoRoom => tr("Nothing was installed: there is too little room on the disk. Make some room, and try again.").to_owned(),
            NotInstalled::Others => {
                tr("Nothing was installed: there is something in the program's folder that did not come with it, and nothing of yours is moved. Get the new version from its page, and unpack it into a folder of its own.")
                    .to_owned()
            }
            NotInstalled::OtherPackages => {
                tr("Nothing was installed: the system does not take the new version as it is now, or would have to change other programs too. Get the new version from its page.").to_owned()
            }
            NotInstalled::Halfway(_) => {
                tr("The system did not finish installing the new version. It may be half installed, and the program may not start again until that is put right.")
                    .to_owned()
            }
            NotInstalled::Other(_) => tr("Nothing was installed, and nothing of the program was changed.").to_owned(),
        }
    }

    /// In the words of what failed, which are English.
    pub(crate) fn detail(&self) -> Option<&str> {
        if let NotInstalled::Other(why) | NotInstalled::Halfway(why) = self { Some(why) } else { None }
    }
}

impl ByHand {
    pub(crate) fn told(self) -> &'static str {
        match self {
            ByHand::System => tr("On this system the program does not update itself yet. Get the new version from its page and install it over this one."),
            ByHand::Copy => tr("This copy cannot replace itself. Get the new version from its page, or the way you got this one."),
            ByHand::Others => tr(
                "There is something in the program's folder that did not come with it, so the program does not replace that folder. Get the new version from its page, and unpack it into a folder of its own.",
            ),
            ByHand::NoFile => tr("The new version has no file of the kind this copy came from. Its page shows what there is."),
            ByHand::Draft => tr(
                "This is a trial, and the new version may not open the maps you saved with it. Keep this copy, and export what you need as a picture, before you get the new one from its page.",
            ),
            ByHand::Unsigned => tr("The new version is not signed in a way this copy can check, so it does not install it. Get it from its page."),
        }
    }
}
