//! The kill test with a real process on the native file system (`platform::fs::NativeDir`).
//!
//! The test binary runs itself again as a child ([`child`], selected by [`CHILD_SEED`] and the
//! other `FMC_KILL_CHILD_*` variables), which takes the script's actions ([`super::script`]) on a
//! recovery folder and a user's folder in a temporary folder, reports that it started (recovered
//! and began its session) and then every commit and close on its standard output right after it
//! happens. The parent ([`run`]) kills it with [`std::process::Child::kill`] (`SIGKILL` on Unix,
//! `TerminateProcess` on Windows): a quarter of the time early, while it recovers and starts, and
//! otherwise at a random moment after it reported starting, while it edits,
//! then recovers the folder itself and checks it ([`super::toy::Model::check`]) against a replay:
//! the same script, from the same files copied into the in-memory file system before the child
//! started, stopped right before the first event the child did not report. The next child starts
//! on the folder the last one left, so the start after a kill runs on the real file system too, and
//! can be killed itself.
//!
//! **What it proves.** After a process dies anywhere (inside a group commit, a rollover, a
//! rotation and its retirement, a save, a close, an open, a start), on the real file system of the
//! system it runs on: nothing the process reported acknowledged is lost; what is recovered is a
//! prefix of what was submitted, whole, with the unacknowledged rest listed as unconfirmed; the
//! document equals the uninterrupted session at that prefix; the books keep invariant C; and the
//! next process starts on what the dead one left (its files, half-written temporaries, the names
//! it was renaming). The replay also checks that the script is deterministic, so the check is
//! against the right session.
//!
//! **What it does not prove.** The operating system keeps everything a killed process wrote, synced
//! or not, so this says nothing about whether a sync reaches the disk: power loss is the
//! in-memory harness's ([`super::memory`]), under the durability model `memfs` assumes. Kill
//! moments are random in time, not reproducible; a failure names the seed of the child's script and
//! the round.
//!
//! Re-running the test binary as its own child, selected by `--exact` and an environment variable,
//! and failing when the child ends without reporting that it ran, follows craft-libs' tests
//! (`ipc/tests/discovery.rs`, `media-testkit/tests/hostile.rs`); the idea only, no code.

use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::sync::{Arc, PoisonError, RwLock, RwLockWriteGuard};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use fantasymapcraft_base::io::{DirCap, OwnedDir};
use fantasymapcraft_journal::{Seq, open};
use fantasymapcraft_platform::fs::NativeDir;

use super::doc::Doc;
use super::script::{Action, Event, EventKind, Observer, Session};
use super::toy::{Folders, UserFile};
use super::{Error, Rng};
use crate::memfs::MemFs;

/// The child's script seed; its presence makes the child test run.
pub const CHILD_SEED: &str = "FMC_KILL_CHILD_SEED";
/// The child's recovery folder and user's folder, and how many actions it takes at most.
pub const CHILD_RECOVERY: &str = "FMC_KILL_CHILD_RECOVERY";
pub const CHILD_USER: &str = "FMC_KILL_CHILD_USER";
pub const CHILD_ACTIONS: &str = "FMC_KILL_CHILD_ACTIONS";

/// The prefix of the child's report lines.
const PREFIX: &str = "FMC-KILL";

/// The segment size at which the child's commits roll over.
const SEGMENT_LIMIT: u64 = 96 * 1024;

/// A map in two native folders.
struct NativeFolders {
    recovery: NativeDir,
    user: NativeDir,
}

impl Folders for NativeFolders {
    fn recovery(&self) -> OwnedDir {
        OwnedDir::new(Box::new(self.recovery.clone()))
    }

    fn user(&self) -> OwnedDir {
        OwnedDir::new(Box::new(self.user.clone()))
    }
}

/// The child's observer: prints each event, at once, before the child goes on.
struct Reporter;

fn line(text: &str) {
    let mut out = std::io::stdout().lock();
    let _ = writeln!(out, "{PREFIX} {text}");
    let _ = out.flush();
}

fn kind_name(kind: EventKind) -> &'static str {
    match kind {
        EventKind::Commit => "commit",
        EventKind::Closed => "closed",
    }
}

impl Observer for Reporter {
    fn before(&mut self, _: EventKind) -> Result<(), Error> {
        Ok(())
    }

    fn after(&mut self, event: Event) {
        line(&format!("event {} {} {}", kind_name(event.kind), event.durable.get(), event.hash));
    }
}

/// How long the parent waits for a child to report that it started before it kills it anyway.
const START_TIMEOUT: Duration = Duration::from_secs(30);

/// The script both the child and the replay run: begins on the folders, calls `started`, then
/// takes up to `actions` actions from `seed`, stopping where the session's observer stops it.
fn script(session: &mut Session, seed: u64, actions: u64, started: impl FnOnce()) -> Result<(), Error> {
    session.begin()?;
    started();
    let mut rng = Rng(seed);
    for _ in 0..actions {
        let action = Action::choose(&mut rng);
        session.act(&mut rng, action)?;
    }
    Ok(())
}

/// The child's side: runs when [`CHILD_SEED`] is set (`Ok(false)` when it is not), reporting each
/// event on standard output, then `done`.
pub fn child() -> Result<bool, String> {
    let Ok(seed) = std::env::var(CHILD_SEED) else {
        return Ok(false);
    };
    let var = |name: &str| std::env::var(name).map_err(|e| format!("{name}: {e}"));
    let seed: u64 = seed.parse().map_err(|e| format!("{CHILD_SEED}: {e}"))?;
    let actions: u64 = var(CHILD_ACTIONS)?.parse().map_err(|e| format!("{CHILD_ACTIONS}: {e}"))?;
    let native = |name: &str| var(name).and_then(|p| NativeDir::open(p).map_err(|e| e.to_string()));
    let folders = NativeFolders { recovery: native(CHILD_RECOVERY)?, user: native(CHILD_USER)? };
    let mut session = Session::new(Arc::new(folders), SEGMENT_LIMIT);
    session.observer = Some(Box::new(Reporter));
    line("begin");
    match script(&mut session, seed, actions, || line("started")) {
        Ok(()) => {
            line("done");
            Ok(true)
        }
        Err(e) => {
            line(&format!("error {e}"));
            Err(e.to_string())
        }
    }
}

/// The parent's replay of a child: allows the events the child reported, in order, checking each
/// against the report, and stops before the next one.
struct Replay {
    reported: Vec<(EventKind, u64, u64)>,
    seen: usize,
    /// The first difference from the report, shared with the parent.
    diverged: Arc<RwLock<Option<String>>>,
}

impl Observer for Replay {
    fn before(&mut self, _: EventKind) -> Result<(), Error> {
        if self.seen < self.reported.len() { Ok(()) } else { Err(Error::Stopped) }
    }

    fn after(&mut self, event: Event) {
        let got = (event.kind, event.durable.get(), event.hash);
        if self.reported.get(self.seen) != Some(&got) {
            let mut diverged = self.diverged.write().unwrap_or_else(PoisonError::into_inner);
            if diverged.is_none() {
                *diverged = Some(format!("event {}: the child reported {:?}, the replay made {got:?}", self.seen, self.reported.get(self.seen)));
            }
        }
        self.seen += 1;
    }
}

/// The process kill test's size and child.
#[derive(Clone, Debug)]
pub struct Config {
    /// Children started and killed, one after the other, on one folder.
    pub rounds: usize,
    /// The most actions a child takes before it ends by itself.
    pub actions: u64,
    /// The longest a child runs before it is killed.
    pub max_delay: Duration,
    /// The test that runs [`child`], by its exact name in the test binary.
    pub child_test: String,
}

/// What a run did.
#[derive(Clone, Debug, Default)]
pub struct Report {
    pub rounds: usize,
    /// Children killed, and children that ended by themselves first.
    pub killed: usize,
    pub finished: usize,
    /// Children killed before they reported starting: in recovery and the start.
    pub killed_starting: usize,
    /// Children killed after they reported starting and an acknowledged commit or close: killed
    /// while editing.
    pub killed_editing: usize,
    /// Events the children reported in all.
    pub events: usize,
    /// Recovered groups the dead child never reported acknowledged.
    pub unconfirmed: usize,
    /// Kills that left the map closed (no `HEAD`).
    pub closed: usize,
}

impl Report {
    pub fn add(&mut self, other: &Report) {
        self.rounds += other.rounds;
        self.killed += other.killed;
        self.finished += other.finished;
        self.killed_starting += other.killed_starting;
        self.killed_editing += other.killed_editing;
        self.events += other.events;
        self.unconfirmed += other.unconfirmed;
        self.closed += other.closed;
    }
}

fn temp(seed: u64) -> Result<TempFolder, String> {
    temp_folder("kill", seed, &["recovery", "user"])
}

/// Copies the files of native folder `from` into in-memory folder `to` of `fs`.
pub fn snapshot(from: &Path, fs: &MemFs, to: &str) -> Result<(), String> {
    let dir = NativeDir::open(from).map_err(|e| e.to_string())?;
    for entry in dir.list().map_err(|e| e.to_string())? {
        let mut bytes = Vec::new();
        dir.open_read(&entry.name).and_then(|mut s| s.read_to_end(&mut bytes)).map_err(|e| format!("{}: {e}", entry.name))?;
        fs.plant(to, &entry.name, &bytes);
    }
    fs.dir(to);
    Ok(())
}

/// This process's child starts against the native locks it holds itself: [`spawn`] reads it,
/// [`no_child_starts`] writes it.
static STARTS: RwLock<()> = RwLock::new(());

/// Starts `command`, but not while a [`no_child_starts`] guard is held.
fn spawn(command: &mut Command) -> std::io::Result<Child> {
    let _starts = STARTS.read().unwrap_or_else(PoisonError::into_inner);
    command.spawn()
}

/// While held, this module starts no child process ([`no_child_starts`]).
pub struct NoChildStarts {
    _starts: RwLockWriteGuard<'static, ()>,
}

/// Excludes this module's child starts (waiting for any start under way, but not for a child's
/// run) until the guard drops as defence in depth against Unix fork/exec descriptor inheritance
/// (#191); `platform`'s lock guards no longer need it because they unlock before close (#375),
/// Windows file handles are not inherited, and native-library child starts remain outside it.
pub fn no_child_starts() -> NoChildStarts {
    NoChildStarts { _starts: STARTS.write().unwrap_or_else(PoisonError::into_inner) }
}

/// A child test process that ran, and was killed or ended by itself ([`kill_child`]).
#[derive(Clone, Debug)]
pub struct ChildRun {
    /// Its report lines ([`report`]), without the prefix, in order.
    pub lines: Vec<String>,
    /// Its standard error.
    pub errors: String,
    /// Whether it ended by itself before the kill.
    pub ended: bool,
    /// Whether it ended by itself successfully, having reported `done`.
    pub finished: bool,
}

/// Writes a report line for the parent: what [`ChildRun::lines`] collects.
pub fn report(text: &str) {
    line(text);
}

/// Runs the test `test` of the test binary `exe` again as a child with `env`, and kills it
/// ([`std::process::Child::kill`]): a quarter of the time early (within 15 ms), otherwise at a
/// random moment up to `max_delay` after it reported `started`. Collects its report lines. The
/// generic half of [`run`], for kill tests of other documents (the engine's). Does not start
/// the child while a [`no_child_starts`] guard is held.
pub fn kill_child(exe: &Path, test: &str, env: &[(&str, String)], rng: &mut Rng, max_delay: Duration) -> Result<ChildRun, String> {
    let mut command = Command::new(exe);
    command.args(["--exact", test, "--nocapture", "--test-threads=1"]).stdout(Stdio::piped()).stderr(Stdio::piped());
    for (name, value) in env {
        command.env(name, value);
    }
    let mut child = spawn(&mut command).map_err(|e| format!("spawning the child: {e}"))?;
    let stdout = child.stdout.take().ok_or_else(|| "the child's output".to_string())?;
    let stderr = child.stderr.take().ok_or_else(|| "the child's errors".to_string())?;
    let (send, started) = mpsc::channel();
    let lines = std::thread::spawn(move || {
        let mut lines = Vec::new();
        for l in BufReader::new(stdout).lines().map_while(Result::ok) {
            if l.strip_prefix(PREFIX).map(str::trim) == Some("started") {
                let _ = send.send(());
            }
            lines.push(l);
        }
        lines
    });
    let errors = std::thread::spawn(move || BufReader::new(stderr).lines().map_while(Result::ok).collect::<Vec<String>>());
    // A quarter of the kills come early, while the child recovers and starts; the others at a
    // random moment after it reported starting, while it edits.
    let max = u64::try_from(max_delay.as_millis()).unwrap_or(u64::MAX).max(1);
    let delay = if rng.below(4) == 0 {
        rng.below(max.min(15))
    } else {
        // A child that ends or fails before it starts is caught by the caller.
        let _ = started.recv_timeout(START_TIMEOUT);
        rng.below(max)
    };
    std::thread::sleep(Duration::from_millis(delay));
    let ended = child.try_wait().map_err(|e| format!("waiting for the child: {e}"))?.is_some();
    if !ended {
        child.kill().map_err(|e| format!("killing the child: {e}"))?;
    }
    let status = child.wait().map_err(|e| format!("waiting for the child: {e}"))?;
    let lines = lines.join().map_err(|_| "reading the child's output".to_string())?;
    let errors = errors.join().map_err(|_| "reading the child's errors".to_string())?.join("\n");
    let lines: Vec<String> = lines.iter().filter_map(|l| l.strip_prefix(PREFIX)).map(|l| l.trim().to_owned()).collect();
    let finished = ended && status.success() && lines.iter().any(|l| l == "done");
    Ok(ChildRun { lines, errors, ended, finished })
}

/// A temporary folder with sub-folders `subs`, removed with them when dropped.
pub struct TempFolder(pub PathBuf);

impl TempFolder {
    /// Removes the folder now and says why when it cannot (dropping it says nothing).
    pub fn remove(mut self) -> Result<(), String> {
        let path = std::mem::take(&mut self.0);
        std::fs::remove_dir_all(&path).map_err(|e| format!("{}: {e}", path.display()))
    }
}

impl Drop for TempFolder {
    fn drop(&mut self) {
        // Empty once `remove` took it.
        if !self.0.as_os_str().is_empty() {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
}

/// The first of `names` that does not exist in `parent`, created: never a folder that was there,
/// which dropping this would remove.
fn create_new(parent: &Path, names: impl IntoIterator<Item = String>) -> Result<TempFolder, String> {
    for name in names {
        let path = parent.join(name);
        match std::fs::create_dir(&path) {
            Ok(()) => return Ok(TempFolder(path)),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(format!("{}: {e}", path.display())),
        }
    }
    Err(format!("{}: every name tried for a new folder is taken", parent.display()))
}

/// A new [`TempFolder`] for test `tag` and `seed`, with `subs` in it.
pub fn temp_folder(tag: &str, seed: u64, subs: &[&str]) -> Result<TempFolder, String> {
    let parent = std::env::temp_dir();
    std::fs::create_dir_all(&parent).map_err(|e| format!("{}: {e}", parent.display()))?;
    temp_folder_in(&parent, tag, seed, subs)
}

/// [`temp_folder`] in `parent`, a folder that exists (a measurement on a disk the caller chose).
pub fn temp_folder_in(parent: &Path, tag: &str, seed: u64, subs: &[&str]) -> Result<TempFolder, String> {
    let nanos = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_nanos());
    let folder = create_new(parent, (0..100).map(|n| format!("fmc-{tag}-{}-{seed}-{nanos}-{n}", std::process::id())))?;
    for sub in subs {
        std::fs::create_dir_all(folder.0.join(sub)).map_err(|e| format!("{}: {e}", folder.0.display()))?;
    }
    Ok(folder)
}

/// Runs the process kill test with `seed`: `config.rounds` children, each killed at a random
/// moment (or ending by itself), each kill recovered and checked.
pub fn run(seed: u64, config: &Config) -> Result<Report, String> {
    let exe = std::env::current_exe().map_err(|e| format!("the test binary: {e}"))?;
    let root = temp(seed)?;
    let (recovery, user) = (root.0.join("recovery"), root.0.join("user"));
    let mut rng = Rng(seed);
    let mut report = Report::default();
    for round in 0..config.rounds {
        let child_seed = rng.next_u64();
        let fail = |what: String| format!("seed {seed}, round {round} (child seed {child_seed}): {what} (reproduce with FMC_KILL_SEED={seed})");
        let fs = MemFs::new();
        snapshot(&recovery, &fs, "recovery").map_err(fail)?;
        snapshot(&user, &fs, "user").map_err(fail)?;

        let envs = [
            (CHILD_SEED, child_seed.to_string()),
            (CHILD_RECOVERY, recovery.display().to_string()),
            (CHILD_USER, user.display().to_string()),
            (CHILD_ACTIONS, config.actions.to_string()),
        ];
        let ChildRun { lines: ours, errors, ended, finished } = kill_child(&exe, &config.child_test, &envs, &mut rng, config.max_delay).map_err(fail)?;
        if let Some(error) = ours.iter().find(|l| l.starts_with("error")) {
            return Err(fail(format!("the child failed: {error}\n{errors}")));
        }
        let began = ours.iter().any(|l| l == "started");
        if ended {
            if !finished {
                return Err(fail(format!("the child ended by itself without finishing; did --exact {} match its test?\n{errors}", config.child_test)));
            }
            report.finished += 1;
        } else {
            report.killed += 1;
        }
        let mut reported = Vec::new();
        for l in ours.iter().filter_map(|l| l.strip_prefix("event ")) {
            let words: Vec<&str> = l.split(' ').collect();
            let (Some(kind), Some(durable), Some(hash)) = (words.first(), words.get(1).and_then(|w| w.parse().ok()), words.get(2).and_then(|w| w.parse().ok()))
            else {
                return Err(fail(format!("a malformed report: {l}")));
            };
            let kind = match *kind {
                "commit" => EventKind::Commit,
                "closed" => EventKind::Closed,
                other => return Err(fail(format!("an unknown event {other}"))),
            };
            reported.push((kind, durable, hash));
        }
        report.events += reported.len();
        if !ended {
            if !began {
                report.killed_starting += 1;
            } else if !reported.is_empty() {
                report.killed_editing += 1;
            }
        }

        // The replay: the same script on the files the child started from.
        let mut session = Session::new(Arc::new(fs.dir("recovery")), SEGMENT_LIMIT);
        let diverged = Arc::new(RwLock::new(None));
        session.observer = Some(Box::new(Replay { reported, seen: 0, diverged: diverged.clone() }));
        match script(&mut session, child_seed, config.actions, || {}) {
            Ok(()) | Err(Error::Stopped) => {}
            Err(e) => return Err(fail(format!("the replay failed: {e}"))),
        }
        session.drop_toy();
        if let Some(diverged) = diverged.read().unwrap_or_else(PoisonError::into_inner).clone() {
            return Err(fail(format!("the replay diverged from the child: {diverged}")));
        }

        // The check: the folder the child left, recovered by this process.
        let folders = NativeFolders {
            recovery: NativeDir::open(&recovery).map_err(|e| fail(e.to_string()))?,
            user: NativeDir::open(&user).map_err(|e| fail(e.to_string()))?,
        };
        let model = &mut session.model;
        match open(&folders.recovery()).map_err(|e| fail(format!("the killed child left a folder that does not open: {e}")))? {
            Some(opened) => report.unconfirmed += model.check(&opened).map_err(|v| fail(v.to_string()))?.unconfirmed,
            None => match UserFile::read(&folders).map_err(|e| fail(e.to_string()))? {
                Some(file) => {
                    model.check_closed(&file).map_err(|v| fail(v.to_string()))?;
                    report.closed += 1;
                }
                None if model.durable == Seq::ZERO && model.doc == Doc::default() => {}
                None => return Err(fail("no map is left, but one was acknowledged".into())),
            },
        }
        report.rounds += 1;
    }
    Ok(report)
}

/// Runs the test `test` of this test binary again, alone, in a process of its own, with the
/// environment variable `marker` set (so the test knows it is the child), to completion: its exit
/// code (`None` when a signal ended it, as an abort does on Unix; Windows reports an abort as a
/// failing code) and what it printed. For tests whose case must have a process to itself (the
/// memory tests, whose allocation counts would otherwise mix). The test binary keeps the standard
/// harness, so it lists and summarises its tests as any other. Does not start the child while a
/// [`no_child_starts`] guard is held.
pub fn run_test_alone(test: &str, marker: &str) -> Result<(Option<i32>, String, String), String> {
    run_test_alone_with(test, &[(marker, "1".to_owned())])
}

/// [`run_test_alone`] with the variables `env` set in the child (its marker among them), for a
/// parent that tells the child what to check.
pub fn run_test_alone_with(test: &str, env: &[(&str, String)]) -> Result<(Option<i32>, String, String), String> {
    let exe = std::env::current_exe().map_err(|e| format!("the test binary: {e}"))?;
    let mut command = Command::new(&exe);
    command.args(["--exact", test, "--nocapture", "--test-threads=1"]).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    for (k, v) in env {
        command.env(k, v);
    }
    isolated_output(&mut command, Duration::from_secs(30 * 60))
}

/// File-backed output cannot deadlock on full pipes or inherited handles; kill and reap at the watchdog.
fn isolated_output(command: &mut Command, within: Duration) -> Result<(Option<i32>, String, String), String> {
    let folder = temp_folder("isolated-output", 0, &[])?;
    let stdout = folder.0.join("stdout");
    let stderr = folder.0.join("stderr");
    command.stdout(std::fs::File::create(&stdout).map_err(|e| e.to_string())?).stderr(std::fs::File::create(&stderr).map_err(|e| e.to_string())?);
    let mut child = spawn(command).map_err(|e| format!("start isolated test: {e}"))?;
    let started = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Ok(status),
            Ok(None) if started.elapsed() < within => std::thread::sleep(Duration::from_millis(20)),
            other => {
                let _ = child.kill();
                let _ = child.wait();
                break Err(match other {
                    Err(e) => format!("wait for isolated test: {e}"),
                    _ => format!("isolated test timed out after {} s", within.as_secs_f64()),
                });
            }
        }
    };
    let stdout = String::from_utf8_lossy(&std::fs::read(stdout).map_err(|e| e.to_string())?).into_owned();
    let stderr = String::from_utf8_lossy(&std::fs::read(stderr).map_err(|e| e.to_string())?).into_owned();
    match status {
        Ok(status) => Ok((status.code(), stdout, stderr)),
        Err(why) => Err(format!("{why}\nstdout:\n{stdout}\nstderr:\n{stderr}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stalled_isolated_test_is_killed_and_reaped() {
        const MARKER: &str = "FMC_TEST_ISOLATED_WATCHDOG";
        if std::env::var_os(MARKER).is_some() {
            loop {
                std::thread::park();
            }
        }
        let mut cmd = Command::new(std::env::current_exe().unwrap());
        cmd.env(MARKER, "1").args(["--exact", "kill::process::tests::a_stalled_isolated_test_is_killed_and_reaped"]);
        let why = isolated_output(&mut cmd, Duration::from_millis(100)).unwrap_err();
        assert!(why.contains("timed out") && why.contains("stdout:") && why.contains("stderr:"), "{why}");
    }

    #[test]
    fn a_folder_that_was_there_is_neither_taken_nor_removed() {
        let parent = temp_folder("own", 0, &["taken/inside"]).unwrap();
        let made = create_new(&parent.0, ["taken", "free"].map(String::from)).unwrap();
        assert!(made.0.ends_with("free"));
        made.remove().unwrap();
        assert!(!parent.0.join("free").exists() && parent.0.join("taken/inside").exists());
    }
}
