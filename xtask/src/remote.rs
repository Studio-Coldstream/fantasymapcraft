//! `remote <win|mac> [--durability]`: the workspace's tests on the Windows and macOS test boxes, over
//! SSH (plan: test boxes; closes the D43 deferral).
//!
//! The boxes carry as little as possible: the operating system's SSH server and a standard user
//! `fmcrunner`, reached by the aliases [`BoxKind::alias`] in `~/.ssh/config`, whose key is
//! `restrict`ed (no pty, no forwarding), so every call here is one plain non-interactive command.
//!
//! - Every run starts with a probe (`ssh -o BatchMode=yes -o ConnectTimeout=5 <alias>`); a box that
//!   does not answer is **skipped (not on network)**, never a pass.
//! - Runs are of `HEAD` on a clean tree only, the commit fixed when the run starts and checked again
//!   on the box, and write their own section into `target/gate/report.md` (commit, box, OS version,
//!   counts, wall time, failures). Under `gate --remote` both boxes run at once, each on a thread of
//!   its own; the gate alone writes the report, once both have ended. Every remote command has a
//!   time limit, and a run can be cancelled ([`Job::cancel`]): a cancelled or timed-out run fails.
//! - Each run has an id ([`gate::Run`]) that names its local folder (`target/gate/runs/<id>/`, for
//!   logs and staging) and its files on the boxes, all below `fmcrunner`'s home folder.
//! - Windows has no Rust: the test executables are cross-built here as the gate's Wine step builds
//!   them ([`gate::Cross`]), copied (debug info stripped by `llvm-strip` when there is one) with the
//!   commit's tracked files, which hold the fixtures the tests read, to `%USERPROFILE%\fmc\<run id>\`
//!   as one `.tgz` that Windows' own `tar` unpacks, and run there with libtest's `--exact`. Paths that
//!   cargo compiles into the tests (`CARGO_TARGET_TMPDIR`, `CARGO_BIN_EXE_*`, `CARGO_MANIFEST_DIR`)
//!   are absolute Linux paths, which Windows reads as rooted on the current drive; so the upload
//!   mirrors them below the commit folder, and the run maps that folder to a drive letter of its own
//!   (`subst`, per logon session, no administrator; each SSH login is a session of its own) and runs
//!   from it. The Wine skips do not apply: they exist because Wine is not Windows. With
//!   `--durability`, the tests and the durability tests run at once on the one upload
//!   ([`win_runs`]): each through an SSH call of its own, so each has its own logon session and
//!   drive mapping, under its own PowerShell supervisor with its own deadlines and log; the
//!   durability supervisor starts its test binaries at once too. The run ends when both have ended. A
//!   run removes its folder when it ends, and before its upload removes run folders older than
//!   [`WIN_STALE`] (left by a run that was killed) and the commit-named folders of the xtask before
//!   run ids; a concurrent run's folder is left alone.
//! - macOS builds natively: a `git bundle` of the commit (uploaded as `~/fmc/<run id>.bundle`) is
//!   fetched into the persistent clone `~/fmc/src` and checked out detached; its `target/` is kept
//!   between runs, so a run need not build cold, but bounded (#521: it once reached 62 GB on a 16 GB
//!   laptop shared with its owner): the tests are built with `CARGO_INCREMENTAL=0` (no incremental
//!   data, which was nearly half a build) and `CARGO_PROFILE_DEV_DEBUG=line-tables-only`, and before
//!   the build, under the lock and after the commit check, a `target/` over [`MAC_TARGET_CAP_KB`] is
//!   removed, which the run says ([`mac_bound_target`]). The box's section ends with its free disk and
//!   `target/` size, warning below [`MAC_FREE_FLOOR_KB`] ([`mac_disk_after`]). Built with
//!   [`MAC_JOBS`] jobs, under `caffeinate -i`. The clone is the run's alone while it holds the box's
//!   run lock ([`MacLock`]), and the test commands check that it is still at the run's commit; a
//!   checkout per run would build cold each time (about 8 min), and the box cannot build twice at once
//!   anyway (16 GB is not enough for two), so a run waits for the lock and for any other cargo build.
//!   The tests are listed first, and those the box cannot run (the `gpu_` ones: macOS gives an SSH
//!   login no Metal device) are skipped by name, as under Wine ([`gate::is_gpu_test`]). After the
//!   listing builds every binary, ordinary and durability tests run together ([`mac_runs`]).
//! - `--durability`: the durability tests the gate's `--durability` selects
//!   ([`gate::is_durability_test`]), at the nightly seed counts, on the box's own file system.
//! - `cargo xtask determinism --on <win|mac>` ([`determinism`]): the determinism replay
//!   (`fmc-determinism`) instead of the tests, the same way: on Windows the cross-built executable
//!   with the corpus it reads, on macOS `cargo run` in the clone; its file is fetched into
//!   `target/determinism/` and removed from the box.

use std::ffi::OsString;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use craft_xtask::runner;

use crate::gate::{self, DURABILITY_ENV, WINE_TARGET};
use crate::testrun::{self, Tally};

/// Options on every `ssh` and `scp` call: never prompt, give up on an absent box quickly, and keep the
/// client's warnings (such as the one about the Windows server's key exchange) out of the logs.
/// A connection that stops answering is dropped after about a minute (`ServerAlive…`).
const SSH_OPTS: &[&str] =
    &["-o", "BatchMode=yes", "-o", "ConnectTimeout=5", "-o", "ServerAliveInterval=15", "-o", "ServerAliveCountMax=4", "-o", "LogLevel=ERROR"];
/// Parallel build jobs on the macOS box (a laptop with 16 GB, shared with its owner).
const MAC_JOBS: &str = "2";
/// The most the macOS clone's `target/` may hold, in KiB (`du -sk`), before a run removes it and
/// builds cold (about 8 min). One clean build of main measured 6.7 GB, 3.0 GB of it incremental data
/// that `CARGO_INCREMENTAL=0` no longer writes: 12 GiB is one build with room for the stale
/// artifacts of a few earlier commits, and keeps our share of the owner's disk small (#521).
const MAC_TARGET_CAP_KB: u64 = 12 * 1024 * 1024;
/// Free disk on the macOS box, in KiB, below which its report section warns: the disk is the owner's,
/// so little room is theirs to act on, not a failure of the run (#521).
const MAC_FREE_FLOOR_KB: u64 = 20 * 1024 * 1024;
/// The clone's `target/` size in KiB, run from `~/fmc`: `0` when there is none. BSD `du` exits 1 when
/// a file under it can't be read but still prints the total, so its status is ignored (else one such
/// file would leave `target/` unmeasured, and so never removed); the size may then undercount those
/// files. A `du` that prints nothing reads as unmeasured ([`du_kb`]).
const MAC_TARGET_DU: &str = "if [ -e src/target ]; then du -sk src/target 2>/dev/null || true; else echo 0; fi";
/// How long a macOS run waits for another run's lock ([`MacLock::take`]) and then for another cargo
/// build on the box to end, and how often it looks. Sized to a typical run (a cold build and tests
/// 8 min, durability 11 min), not to another run's worst-case hold (with [`TESTS`] on its listing
/// and its tests, or [`DURABILITY`], hours): a run that waits this long fails, saying the box was
/// busy, rather than holding the gate for a box that is hung or far slower than usual.
const MAC_WAIT: Duration = Duration::from_secs(60 * 60);
const MAC_POLL: Duration = Duration::from_secs(60);
/// Length of the commit prefix that named the Windows run folders before run ids, and that names the
/// macOS lock's owner.
const COMMIT_DIR_LEN: usize = 12;
/// A Windows run folder older than this was left by a run that was killed: no run lasts this long.
const WIN_STALE: Duration = Duration::from_secs(24 * 60 * 60);
/// What one short remote command (a listing, a cleanup, a checkout) may take.
const QUICK: Duration = Duration::from_secs(10 * 60);
/// What an upload may take.
const UPLOAD: Duration = Duration::from_secs(30 * 60);
/// What a cleanup command, the macOS lock's release or one heartbeat may take.
const CLEANUP: Duration = Duration::from_secs(2 * 60);
/// What the local build of the Windows tests may take before the box's own limits start.
const LOCAL_BUILD: Duration = Duration::from_secs(60 * 60);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BoxKind {
    Win,
    Mac,
}

impl BoxKind {
    pub const ALL: [BoxKind; 2] = [BoxKind::Win, BoxKind::Mac];

    /// The `~/.ssh/config` alias.
    pub fn alias(self) -> &'static str {
        match self {
            BoxKind::Win => "fmc-win",
            BoxKind::Mac => "fmc-mac",
        }
    }

    pub fn os(self) -> &'static str {
        match self {
            BoxKind::Win => "windows",
            BoxKind::Mac => "macos",
        }
    }

    fn arg(self) -> &'static str {
        match self {
            BoxKind::Win => "win",
            BoxKind::Mac => "mac",
        }
    }
}

/// `<win|mac> [--durability]`.
pub fn parse_args(args: &[&str]) -> Result<(BoxKind, bool), String> {
    let mut kind = None;
    let mut durability = false;
    for a in args {
        match *a {
            "win" | "windows" if kind.is_none() => kind = Some(BoxKind::Win),
            "mac" | "macos" if kind.is_none() => kind = Some(BoxKind::Mac),
            "--durability" if !durability => durability = true,
            other => return Err(format!("unexpected argument {other}")),
        }
    }
    kind.map(|k| (k, durability)).ok_or_else(|| "name the box: win or mac".into())
}

/// The command line a run stands for, for the report.
pub fn command_label(kind: BoxKind, durability: bool) -> String {
    format!("cargo xtask remote {}{}", kind.arg(), if durability { " --durability" } else { "" })
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Status {
    Passed,
    Failed(String),
    /// Not run, and why: the box did not answer.
    Skipped(String),
}

/// One box's run, as its report section shows it.
#[derive(Debug, Clone)]
pub struct RemoteRun {
    pub kind: BoxKind,
    pub durability: bool,
    pub commit: String,
    pub status: Status,
    pub os: Option<String>,
    pub tests: Option<Tally>,
    /// The durability tests selected and what their run added up to.
    pub durability_tests: Option<(usize, Option<Tally>)>,
    pub failures: Vec<String>,
    /// Tests skipped by name on this box, as (binary, test), with why; never counted as passed.
    pub skips: Vec<(String, String, &'static str)>,
    /// How the run was done (upload size, build jobs).
    pub notes: Vec<String>,
    /// The box's disk: what happened to `target/` before the build, free disk and `target/` at the end.
    pub disk: Vec<String>,
    /// When the tests and the durability tests ran at the same time, how long each took.
    pub at_once: Option<AtOnce>,
    pub wall: Duration,
    pub started: Instant,
}

/// The wall times of the two runs started together, each in its own SSH session.
/// On Windows the durability time includes its listing; macOS builds and lists before both runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AtOnce {
    pub tests: Duration,
    pub durability: Duration,
    /// From their start until both had ended.
    pub both: Duration,
}

impl RemoteRun {
    fn new(kind: BoxKind, durability: bool, commit: &str) -> RemoteRun {
        RemoteRun {
            kind,
            durability,
            commit: commit.into(),
            status: Status::Passed,
            os: None,
            tests: None,
            durability_tests: None,
            failures: Vec::new(),
            skips: Vec::new(),
            notes: Vec::new(),
            disk: Vec::new(),
            at_once: None,
            wall: Duration::ZERO,
            started: Instant::now(),
        }
    }

    /// A run that gave no result of its own, failed for `why`.
    pub fn failed(kind: BoxKind, durability: bool, commit: &str, why: String, wall: Duration) -> RemoteRun {
        RemoteRun {
            status: Status::Failed(why),
            wall,
            started: Instant::now().checked_sub(wall).unwrap_or_else(Instant::now),
            ..RemoteRun::new(kind, durability, commit)
        }
    }
}

/// How long the SSH calls of a run may take. Every call has a limit; tests shorten them.
#[derive(Clone, Copy, Debug)]
pub struct Bounds {
    /// A short remote command: a probe, a listing, a checkout, taking the macOS lock.
    pub quick: Duration,
    /// An upload.
    pub upload: Duration,
    /// Cleanup on the box, the lock's release and one heartbeat: these run on a limit of their own,
    /// after a cancel too.
    pub cleanup: Duration,
    /// How often the macOS lock's heartbeat runs.
    pub heartbeat: Duration,
}

/// The limits of a real run.
pub const BOUNDS: Bounds = Bounds { quick: QUICK, upload: UPLOAD, cleanup: CLEANUP, heartbeat: MAC_HEARTBEAT };

/// What a run on a box is given: the commit, the run's id and folder, and the flag that cancels it.
pub struct Job {
    pub kind: BoxKind,
    pub durability: bool,
    pub uploads: Option<Arc<Uploads>>,
    /// The commit under test, fixed when the gate started.
    pub commit: String,
    /// The gate run's id ([`gate::Run::id`]), which names the run's files on the box.
    pub run_id: String,
    /// The gate run's folder.
    pub dir: PathBuf,
    /// Set to stop the run: each remote command is killed, and the run fails.
    pub cancel: Arc<AtomicBool>,
    /// The `ssh` and `scp` programs (stand-ins in tests).
    ssh: OsString,
    scp: OsString,
    bounds: Bounds,
}

/// Names the files commands run through.
static QUICK_FILES: AtomicUsize = AtomicUsize::new(0);

/// Runs `cmd`, killing it after `limit` or once `cancel` is set, and returns its standard output;
/// fails with its error output when it fails. Both go through files in `tmp`, not pipes, so the wait
/// never depends on a pipe being drained, nor on a connection that stalls after it was made.
pub fn bounded(mut cmd: Command, label: &str, limit: Duration, cancel: Option<&AtomicBool>, tmp: &Path) -> Result<String, String> {
    let cancelled = || cancel.is_some_and(|c| c.load(Ordering::Relaxed));
    let n = QUICK_FILES.fetch_add(1, Ordering::Relaxed);
    create_dir(tmp)?;
    let (out_path, err_path) = (tmp.join(format!("cmd-{}-{n}.out", std::process::id())), tmp.join(format!("cmd-{}-{n}.err", std::process::id())));
    let out = std::fs::File::create(&out_path).map_err(|e| format!("{}: {e}", out_path.display()))?;
    let err = std::fs::File::create(&err_path).map_err(|e| format!("{}: {e}", err_path.display()))?;
    let mut child = cmd.stdin(Stdio::null()).stdout(out).stderr(err).spawn().map_err(|e| format!("{label}: {e}"))?;
    let started = Instant::now();
    let status = loop {
        match child.try_wait().map_err(|e| format!("{label}: {e}"))? {
            Some(status) => break Ok(status),
            None if cancelled() || started.elapsed() >= limit => {
                testrun::stop_child(&mut child);
                break Err(if cancelled() { format!("{label}: cancelled") } else { format!("{label}: timed out after {} s", limit.as_secs_f64()) });
            }
            None => std::thread::sleep(Duration::from_millis(50)),
        }
    };
    // How the command ended is said first; output too long to read is a failure of its own only when
    // the command succeeded, and its file is kept.
    let answer = match status {
        Err(e) => Err(e),
        Ok(s) if s.success() => gate::resources::read_output(&out_path).map_err(|e| format!("{label}: {e}")),
        Ok(s) => Err(format!("{label}: {s} {}", gate::resources::read_output(&err_path).unwrap_or_else(|e| e).trim())),
    };
    for path in [&out_path, &err_path] {
        if std::fs::metadata(path).is_ok_and(|m| m.len() <= gate::resources::OUTPUT_BYTES) {
            let _ = std::fs::remove_file(path);
        }
    }
    answer
}

impl Job {
    pub fn new(kind: BoxKind, durability: bool, commit: String, run: &gate::Run, cancel: Arc<AtomicBool>) -> Job {
        Job {
            kind,
            durability,
            uploads: None,
            commit,
            run_id: run.id.clone(),
            dir: run.dir.clone(),
            cancel,
            ssh: "ssh".into(),
            scp: "scp".into(),
            bounds: BOUNDS,
        }
    }

    fn cancelled(&self) -> bool {
        self.cancel.load(Ordering::Relaxed)
    }

    /// Fails once the run is cancelled; called between the run's phases.
    fn check(&self) -> Result<(), String> {
        if self.cancelled() { Err("cancelled: the gate's deadline for this box passed".into()) } else { Ok(()) }
    }

    fn logs(&self) -> PathBuf {
        self.dir.join("logs")
    }

    fn tmp(&self) -> PathBuf {
        self.dir.join("tmp")
    }

    /// `ssh` to the box with the options every call has, the remote command still to add.
    fn ssh_command(&self) -> Command {
        let mut c = Command::new(&self.ssh);
        c.args(SSH_OPTS).arg(self.kind.alias()).stdin(Stdio::null());
        c
    }

    /// Runs `cmd` within `limit`, unless the run is cancelled (see [`bounded`]).
    fn exec(&self, cmd: Command, label: &str, limit: Duration) -> Result<String, String> {
        self.check()?;
        bounded(cmd, label, limit, Some(&self.cancel), &self.tmp())
    }

    /// A short remote command's standard output.
    fn ssh(&self, command: &str) -> Result<String, String> {
        let mut c = self.ssh_command();
        c.arg(command);
        self.exec(c, &format!("ssh {} {command}", self.kind.alias()), self.bounds.quick)
    }

    /// A cleanup command on the box: it runs after a cancel too, within its own limit.
    fn cleanup(&self, command: &str) -> Result<String, String> {
        let mut c = self.ssh_command();
        c.arg(command);
        bounded(c, &format!("ssh {} {command}", self.kind.alias()), self.bounds.cleanup, None, &self.tmp())
    }

    fn scp(&self, from: &Path, to: &str) -> Result<(), String> {
        let alias = self.kind.alias();
        let mut c = Command::new(&self.scp);
        c.args(SSH_OPTS).arg("-q").arg(from).arg(format!("{alias}:{to}"));
        self.exec(c, &format!("scp {} {alias}:{to}", from.display()), self.bounds.upload).map(|_| ())
    }

    /// Downloads `from` (relative to the box's home folder) to `to`.
    fn fetch(&self, from: &str, to: &Path) -> Result<(), String> {
        let alias = self.kind.alias();
        let mut c = Command::new(&self.scp);
        c.args(SSH_OPTS).arg("-q").arg(format!("{alias}:{from}")).arg(to);
        self.exec(c, &format!("scp {alias}:{from} {}", to.display()), self.bounds.upload).map(|_| ())
    }

    /// Sleeps for `d`, or less when the run is cancelled.
    fn sleep(&self, d: Duration) -> Result<(), String> {
        let until = Instant::now() + d;
        while Instant::now() < until {
            self.check()?;
            std::thread::sleep(Duration::from_secs(1).min(until.saturating_duration_since(Instant::now())));
        }
        Ok(())
    }
}

/// How long the gate gives a box's whole run before it cancels it: the sum of every limit the run
/// works within, so that a box is cancelled only when something stopped answering.
pub fn deadline(kind: BoxKind, durability: bool) -> Duration {
    // Short commands (on macOS: probe, OS, lock, idle check, checkout, and the three disk commands of
    // `mac_bound_target` and `mac_disk_after`), an upload, and the cleanup, lock release and last
    // heartbeat.
    let quick = QUICK * 8 + UPLOAD + CLEANUP * 3 + LOCAL_MARGIN * 4;
    let tests = match kind {
        BoxKind::Win => LOCAL_BUILD + TESTS.remote,
        // The lock, other builds, then the listing (which builds) and the tests.
        BoxKind::Mac => MAC_WAIT * 2 + TESTS.remote * 2,
    };
    // On both boxes the durability run goes beside the tests; its limits are still added,
    // which overstates the longest path but keeps the deadline above every limit.
    let durable = if durability { LISTING.remote + DURABILITY.remote } else { Duration::ZERO };
    quick + tests + durable
}

/// `cargo xtask remote`: runs one box and writes its section into the report. Fails unless the tests
/// ran and passed; a box that does not answer fails the command too, saying it was skipped.
pub fn run(root: &Path, kind: BoxKind, durability: bool) -> bool {
    let commit = gate::git(root, &["rev-parse", "HEAD"]).unwrap_or_else(|| "unknown".into());
    let gate_run = match gate::Run::new(root, &commit) {
        Ok(r) => r,
        Err(e) => {
            eprintln!("remote: can't make the run's folder: {e}");
            return false;
        }
    };
    let job = Job::new(kind, durability, commit, &gate_run, Arc::new(AtomicBool::new(false)));
    let run = run_box(root, &job);
    let path = root.join("target/gate/report.md");
    let old = std::fs::read_to_string(&path).unwrap_or_default();
    let text = merge_section(&old, &run.commit, kind, &section(&run));
    let written = std::fs::create_dir_all(root.join("target/gate")).and_then(|()| std::fs::write(&path, text));
    let verdict = match &run.status {
        Status::Passed => "pass".to_string(),
        Status::Failed(e) => format!("FAIL: {e}"),
        Status::Skipped(why) => format!("skipped ({why})"),
    };
    println!("\nremote {}: {verdict}", kind.arg());
    match written {
        Ok(()) => println!("remote: section written to {} (run {})", path.display(), gate_run.id),
        Err(e) => {
            eprintln!("remote: can't write {}: {e}", path.display());
            return false;
        }
    }
    run.status == Status::Passed
}

/// Runs the tests on one box, at the job's commit, which must be `HEAD` of a clean tree. A cancelled
/// run fails, whatever it had found.
pub fn run_box(root: &Path, job: &Job) -> RemoteRun {
    let started = Instant::now();
    let mut run = RemoteRun::new(job.kind, job.durability, &job.commit);
    run.status = match prepare(root, job, &mut run) {
        Err(e) => Status::Failed(e),
        Ok(false) => Status::Skipped("not on network".into()),
        Ok(true) => {
            let result = match job.kind {
                BoxKind::Win => run_win(root, job, &mut run),
                BoxKind::Mac => run_mac(root, job, &mut run),
            };
            match result {
                Ok(()) => Status::Passed,
                Err(e) => Status::Failed(e),
            }
        }
    };
    if job.cancelled() && run.status == Status::Passed {
        run.status = Status::Failed("cancelled: the gate's deadline for this box passed".into());
    }
    run.started = started;
    run.wall = started.elapsed();
    run
}

/// Refuses a dirty tree or a `HEAD` other than the job's commit, probes the box and reads its OS
/// version. `Ok(false)`: the box did not answer.
fn prepare(root: &Path, job: &Job, run: &mut RemoteRun) -> Result<bool, String> {
    match gate::git(root, crate::select::STATUS) {
        Some(s) if s.is_empty() => {}
        Some(_) => return Err("the tree is dirty: commit or stash first, so the run is of the commit it reports".into()),
        None => return Err("git status failed".into()),
    }
    if run.commit.len() != 40 || !is_hex(&run.commit) {
        return Err(format!("can't read HEAD's commit (got {})", run.commit));
    }
    if gate::git(root, &["rev-parse", "HEAD"]).as_deref() != Some(run.commit.as_str()) {
        return Err(format!("HEAD is no longer {}, the commit this run was started for", run.commit));
    }
    if gate::run_id_secs(&job.run_id).is_none() {
        return Err(format!("{} is not a run id", job.run_id));
    }
    let alias = job.kind.alias();
    // `true` is not a Windows command; `exit 0` is not one in a POSIX shell's sense either, but works in both.
    match job.ssh("exit 0") {
        Ok(_) => {}
        Err(e) if job.cancelled() => return Err(e),
        Err(e) => {
            eprintln!("remote: {alias} did not answer: {e}");
            return Ok(false);
        }
    }
    let os_cmd = match job.kind {
        BoxKind::Win => "ver",
        BoxKind::Mac => "echo \"macOS $(sw_vers -productVersion) ($(sw_vers -buildVersion)), $(uname -m)\"",
    };
    run.os = job.ssh(os_cmd).ok().map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
    Ok(true)
}

fn is_hex(s: &str) -> bool {
    s.bytes().all(|b| b.is_ascii_hexdigit())
}

/// What one remote test command may take, on the box and here. The box enforces `remote` itself (a
/// killed `ssh` does not stop the remote command); this side gives up `LOCAL_MARGIN` later.
#[derive(Clone, Copy)]
struct Limits {
    /// The whole command, on the box.
    remote: Duration,
    /// One test binary (Windows only, where each binary is started on its own).
    binary: Duration,
    /// The binaries given more than `binary`, by label (`<package> <target>`), each with its reason.
    longer: &'static [(&'static str, Duration)],
}

impl Limits {
    /// The limit of the binary labelled `label`.
    fn of(self, label: &str) -> Duration {
        self.longer.iter().find(|(l, _)| *l == label).map_or(self.binary, |&(_, d)| d)
    }
}

/// Sized from the first runs (2026-11-21): Windows tests 71 s, Windows durability 654 s, a cold macOS
/// build and test 478 s, macOS durability 662 s; each limit is many times that. The whole-run budget
/// (`remote`, #494) is a hang catcher rather than the binding limit on a 3–4× slower box:
/// per-binary limits catch an individual hung binary, while the run leaves enough room for
/// [`ENGINE_MEMORY`], [`EDITOR`] and the other binaries slowed by that much.
const TESTS: Limits = Limits {
    remote: Duration::from_secs(130 * 60),
    binary: Duration::from_secs(20 * 60),
    longer: &[("fantasymapcraft-engine memory", ENGINE_MEMORY), ("fantasymapcraft-ui-egui it", EDITOR)],
};
/// The engine's `memory` binary on the Windows box (#303), whose `a_thousand_strokes…` test takes
/// most of its time: 470–577 s in its seven logged passes (gate trains 9–13, 2026-11-29 and 30), and
/// past the general 20 min twice (trains 5 and 8). 30 min is three times its slowest pass. Every
/// other binary keeps the general limit, the one that catches a hung test.
const ENGINE_MEMORY: Duration = Duration::from_secs(30 * 60);
/// The editor's integration tests on the Windows box, which grow with the editor: 781, 928, 893 and
/// 1,037 s in their four passes of 2026-12-22 (650 to 670 tests), and past the general 20 min with
/// 683 of 685 passed. 40 min is more than twice their slowest pass.
const EDITOR: Duration = Duration::from_secs(40 * 60);
// The tests' whole run must still hold both with the other binaries, which took 530–870 s together
// in trains 5–13, with room for a 3–4× slower box (#494).
const _: () = assert!(ENGINE_MEMORY.as_secs() + EDITOR.as_secs() + 60 * 60 <= TESTS.remote.as_secs());
const LISTING: Limits = Limits { remote: Duration::from_secs(20 * 60), binary: Duration::from_secs(5 * 60), longer: &[] };
const DURABILITY: Limits = Limits { remote: Duration::from_secs(3 * 60 * 60), binary: Duration::from_secs(90 * 60), longer: &[] };
const LOCAL_MARGIN: Duration = Duration::from_secs(5 * 60);

/// Runs a remote command with its output in `log`, giving up [`LOCAL_MARGIN`] after the box's own
/// deadline, or when the job is cancelled.
fn ssh_logged(job: &Job, command: &str, log: &Path, limits: Limits) -> Result<testrun::Captured, String> {
    job.check()?;
    let alias = job.kind.alias();
    let mut c = job.ssh_command();
    c.arg(command);
    testrun::capture(c, &format!("ssh {alias} {command}"), log, Some(limits.remote + LOCAL_MARGIN), Some(&job.cancel))
}

/// Whether a supervisor's `fmc: ` line reports a timeout or run-budget cut-off (not a normal
/// non-zero exit from a failing test).
fn is_cutoff_line(line: &str) -> bool {
    line.starts_with("fmc: ") && (line.contains("timed out") || line.contains("was stopped after "))
}

/// Why a remote command's output is not a complete run: it was cancelled, or it timed out (here or on
/// the box).
fn stopped(out: &testrun::Captured, limits: Limits) -> Option<String> {
    let line = out.output.lines().find(|l| is_cutoff_line(l));
    match (out.cancelled, out.timed_out, line) {
        (true, ..) => Some("cancelled: the gate's deadline for this box passed".into()),
        (false, true, _) => Some(format!("timed out: no answer within {} min", (limits.remote + LOCAL_MARGIN).as_secs() / 60)),
        // The box's own words: its supervisor knows which limit stopped the binary.
        (false, false, Some(l)) => Some(l.trim_start_matches("fmc: ").to_string()),
        (false, false, None) => None,
    }
}

/// Reads a test run's output into `run`: the counts (partial ones when it stopped early) and the
/// failures. Fails when a test failed, the run timed out, or the output does not show that every
/// binary ran (as the gate's test steps do).
fn record(run: &mut RemoteRun, out: &testrun::Captured, limits: Limits, log: &Path) -> Result<Tally, String> {
    run.failures.extend(testrun::failures(&out.output));
    let tally = testrun::tally(&out.output, None);
    run.tests = tally.as_ref().ok().copied().or_else(|| testrun::count(&out.output).ok());
    if let Some(why) = stopped(out, limits) {
        let so_far = run.tests.map(|t| format!("; so far {t}")).unwrap_or_default();
        return Err(format!("{why}{so_far} (output: {})", log.display()));
    }
    match tally {
        Ok(t) if out.success && t.failed == 0 => Ok(t),
        Ok(t) => Err(format!("{t} (output: {})", log.display())),
        Err(e) => Err(format!("{e} (output: {})", log.display())),
    }
}

/// The durability tests of a grouped listing, by binary.
fn durability_selection(groups: &[(String, Vec<String>)]) -> Vec<(String, Vec<String>)> {
    groups
        .iter()
        .map(|(b, tests)| (b.clone(), tests.iter().filter(|t| gate::is_durability_test(t)).cloned().collect::<Vec<_>>()))
        .filter(|(_, tests)| !tests.is_empty())
        .collect()
}

/// Checks a durability run as the gate does: some test was selected, and each selected test passed.
fn record_durability(run: &mut RemoteRun, selected: usize, out: &testrun::Captured, log: &Path) -> Result<(), String> {
    run.failures.extend(testrun::failures(&out.output).into_iter().map(|f| format!("durability: {f}")));
    let tally = testrun::tally(&out.output, None).ok();
    run.durability_tests = Some((selected, tally.or_else(|| testrun::count(&out.output).ok())));
    if let Some(why) = stopped(out, DURABILITY) {
        return Err(format!("durability: {why} (output: {})", log.display()));
    }
    match tally {
        Some(t) if out.success && t.passed == selected as u64 && t.failed == 0 => Ok(()),
        Some(t) => Err(format!("durability: {selected} tests selected but {t} (output: {})", log.display())),
        None => Err(format!("durability: the run's output does not show every binary's result (output: {})", log.display())),
    }
}

/// A listing run's tests by binary, or why there are none.
fn listing(out: &testrun::Captured, limits: Limits, log: &Path) -> Result<Vec<(String, Vec<String>)>, String> {
    if let Some(why) = stopped(out, limits) {
        return Err(format!("listing the tests: {why} (output: {})", log.display()));
    }
    if !out.success {
        return Err(format!("listing the tests failed (output: {})", log.display()));
    }
    let groups = testrun::grouped_list(&out.output);
    if groups.iter().all(|(_, tests)| tests.is_empty()) {
        return Err(format!("listing the tests found none (output: {})", log.display()));
    }
    Ok(groups)
}

/// Fails unless every name can be passed to the box's shell as it is.
fn shell_safe<'a>(names: impl IntoIterator<Item = &'a String>) -> Result<(), String> {
    match names.into_iter().find(|t| !t.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == ':')) {
        Some(t) => Err(format!("test name {t} can't be passed to the box's shell")),
        None => Ok(()),
    }
}

/// The durability tests of a listing, by binary; none is an error, as in the gate.
fn durability_tests(groups: &[(String, Vec<String>)]) -> Result<Vec<(String, Vec<String>)>, String> {
    let selection = durability_selection(groups);
    if selection.is_empty() {
        return Err("no durability test was selected".into());
    }
    shell_safe(selection.iter().flat_map(|(_, t)| t))?;
    Ok(selection)
}

/// Why the `gpu_…` tests are skipped on the macOS box.
const GPU_ON_MAC_OVER_SSH: &str = "needs a GPU adapter, and macOS gives an SSH login no Metal device (wgpu: \"metal had no fallback \
                                   adapters\"), so on the box these cannot run; they run on Linux (llvmpipe) and on the Windows box";

/// The tests of a listing the macOS box cannot run, by the gate's `gpu_` rule ([`gate::is_gpu_test`]),
/// as (binary, test): skipped there by name (`--skip <test> --exact`) and listed in its report
/// section. A name given once skips it in every binary that lists it, and each of those is listed.
/// The Windows box skips nothing: the Wine skips exist because Wine is not Windows.
fn gpu_skips(groups: &[(String, Vec<String>)]) -> Vec<(String, String, &'static str)> {
    groups.iter().flat_map(|(b, tests)| tests.iter().filter(|t| gate::is_gpu_test(t)).map(|t| (b.clone(), t.clone(), GPU_ON_MAC_OVER_SSH))).collect()
}

// ---- Windows ----

/// A test binary as the Windows run starts it.
struct WinBinary {
    label: String,
    /// The executable and the package folder, as Windows paths rooted at the mapped drive.
    exe: String,
    dir: String,
}

pub struct Uploads {
    pub win: Result<WinPayload, String>,
    pub mac: Result<PathBuf, String>,
    pub dir: PathBuf,
}
impl Drop for Uploads {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(self.dir.join("remote-win"));
        let _ = std::fs::remove_dir_all(self.dir.join("remote-mac"));
    }
}

pub struct WinPayload {
    path: PathBuf,
    binaries: Vec<WinBinary>,
    note: String,
}

/// Local-only preparation: no probe, upload, lock or other SSH operation.
pub fn prepare_win(root: &Path, job: &Job, built: &gate::Built) -> Result<WinPayload, String> {
    let id = job.run_id.as_str();
    let stage_root = job.dir.join("remote-win");
    let _ = std::fs::remove_dir_all(&stage_root);
    let stage = stage_root.join("payload");
    // The commit's tracked files, at the path the tests were built from.
    let src = stage.join(rel(root)?);
    create_dir(&src)?;
    let tar = stage_root.join("src.tar");
    let mut c = Command::new("git");
    c.current_dir(root).args(["archive", "--format=tar", "-o"]).arg(&tar).arg(&job.commit);
    runner::run(c, "git archive --format=tar <commit>")?;
    let mut c = Command::new("tar");
    c.arg("-xf").arg(&tar).arg("-C").arg(&src);
    runner::run(c, "tar -xf src.tar")?;
    let _ = std::fs::remove_file(&tar);

    let strip = std::env::var_os("FMC_LLVM_STRIP").unwrap_or_else(|| "llvm-strip".into());
    let strip = gate::version(&strip, &["--version"]).map(|_| strip);
    let mut binaries = Vec::new();
    for b in &built.tests {
        mirror(&stage, &b.executable, strip.as_deref())?;
        binaries.push(WinBinary { label: format!("{} {}", b.package, b.target), exe: win_path(&b.executable)?, dir: win_path(&b.dir)? });
    }
    for exe in &built.executables {
        mirror(&stage, exe, strip.as_deref())?;
    }
    // The folder `CARGO_TARGET_TMPDIR` names, which integration tests write below.
    create_dir(&stage.join(rel(&root.join("target/tmp"))?))?;
    let all: Vec<(&WinBinary, Vec<String>)> = binaries.iter().map(|b| (b, vec!["--exact".to_string()])).collect();
    write(&stage.join("run.ps1"), &win_script(&all, &[], TESTS, false))?;
    if job.durability {
        let list: Vec<(&WinBinary, Vec<String>)> = binaries.iter().map(|b| (b, ["--list", "--format", "terse"].map(String::from).to_vec())).collect();
        write(&stage.join("list.ps1"), &win_script(&list, &[], LISTING, false))?;
    }
    let payload = stage_root.join(format!("{id}.tgz"));
    let mut c = Command::new("tar");
    c.arg("-czf").arg(&payload).arg("-C").arg(&stage).arg(".");
    runner::run(c, &format!("tar -czf {id}.tgz"))?;
    let size = std::fs::metadata(&payload).map(|m| m.len()).unwrap_or(0);
    let note = format!(
        "{} test executables and {} other executables cross-built for `{WINE_TARGET}` ({}), with the commit's tracked files, prepared for upload as a {:.0} MB `.tgz` to the run's own folder `%USERPROFILE%\\fmc\\{id}`; each run with `--exact` from a `subst` drive mapped to the upload, by a PowerShell supervisor with deadlines; no Wine skips",
        built.tests.len(),
        built.executables.len(),
        if strip.is_some() { "debug info stripped" } else { "not stripped: no llvm-strip" },
        size as f64 / 1e6
    );

    Ok(WinPayload { path: payload, binaries, note })
}

fn run_win(root: &Path, job: &Job, run: &mut RemoteRun) -> Result<(), String> {
    let owned;
    let payload = match &job.uploads {
        Some(uploads) => uploads.win.as_ref().map_err(Clone::clone)?,
        None => {
            let cross = gate::Cross::setup(root, &job.dir)?;
            job.check()?;
            let built = gate::build_tests(root, Some(WINE_TARGET), &|c| cross.apply(c))?;
            owned = prepare_win(root, job, &built)?;
            &owned
        }
    };
    job.check()?;
    run.notes.push(payload.note.clone());
    let id = job.run_id.as_str();
    win_remove_stale(job)?;
    let uploaded = job.scp(&payload.path, &format!("fmc/{id}.tgz"));
    let _ = std::fs::remove_dir_all(job.dir.join("remote-win"));
    let result = uploaded.and_then(|()| win_tests(job, run, &payload.binaries));
    if let Err(e) = win_remove_run(job) {
        run.notes.push(e);
    }
    result
}

/// Removes what runs that were killed left behind, never a concurrent run's folder.
fn win_remove_stale(job: &Job) -> Result<(), String> {
    let listed = job.ssh(r#"(if not exist "%USERPROFILE%\fmc" mkdir "%USERPROFILE%\fmc") & dir /b "%USERPROFILE%\fmc" 2>nul & exit 0"#)?;
    let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let (old_dirs, old_files) = stale_entries(&listed, now);
    let mut rm: Vec<String> = old_dirs.iter().map(|d| format!(r#"rmdir /s /q "%USERPROFILE%\fmc\{d}""#)).collect();
    rm.extend(old_files.iter().map(|f| format!(r#"del /q "%USERPROFILE%\fmc\{f}""#)));
    if !rm.is_empty() {
        job.ssh(&rm.join(" & "))?;
    }
    Ok(())
}

/// Removes the run's folder (and its upload, if unpacking failed), whatever happened, cancelled or not.
/// A file can stay locked for a moment after its process ended (an executable being scanned), which
/// leaves the folders: so a second try after 5 s, and a folder still there is reported.
fn win_remove_run(job: &Job) -> Result<(), String> {
    let id = job.run_id.as_str();
    let clean = format!(
        r#"cd /d "%USERPROFILE%\fmc" & (if exist {id} rmdir /s /q {id}) & (if exist {id} (ping -n 6 127.0.0.1 >nul & rmdir /s /q {id})) & (if exist {id}.tgz del /q {id}.tgz) & (if exist {id} (echo fmc: {id} is still there & exit 1) else (exit 0))"#
    );
    job.cleanup(&clean).map(|_| ()).map_err(|e| format!("the run's folder on the box was not removed: {e}"))
}

/// Unpacks the upload into the run's folder and runs the tests there, and the durability tests when
/// asked, both at once ([`win_runs`]).
fn win_tests(job: &Job, run: &mut RemoteRun, binaries: &[WinBinary]) -> Result<(), String> {
    let id = job.run_id.as_str();
    job.ssh(&format!(r#"cd /d "%USERPROFILE%\fmc" && mkdir {id} && tar -xzf {id}.tgz -C {id} && del /q {id}.tgz"#))?;
    win_runs(job, run, binaries)
}

/// The command that runs one of the run's supervisor scripts on the box.
fn win_supervisor(id: &str, name: &str) -> String {
    format!(r#"powershell -NoProfile -NonInteractive -ExecutionPolicy Bypass -File "%USERPROFILE%\fmc\{id}\{name}""#)
}

/// Runs the tests and, when the run has them, the durability tests on the unpacked upload, started
/// together, each through an SSH call of its own (so each is its own logon session, with its own
/// `subst` drive) and under its own supervisor, deadlines and log; returns once both have ended. A
/// failure or timeout in either fails the run, and the other still runs to its end; a cancel kills
/// both calls.
fn win_runs(job: &Job, run: &mut RemoteRun, binaries: &[WinBinary]) -> Result<(), String> {
    let logs = job.logs();
    let log = logs.join("remote-win.log");
    let dur_log = logs.join("remote-win-durability.log");
    let started = Instant::now();
    let ((tests, tests_wall), durable) = std::thread::scope(|s| {
        let durable = run.durability.then(|| {
            s.spawn(|| {
                let t = Instant::now();
                (win_durability(job, binaries, &dur_log), t.elapsed())
            })
        });
        let t = Instant::now();
        let tests = ssh_logged(job, &win_supervisor(&job.run_id, "run.ps1"), &log, TESTS);
        let tests = (tests, t.elapsed());
        let durable = durable.map(|h| h.join().unwrap_or_else(|_| (Err("durability: the run's thread panicked".into()), Duration::ZERO)));
        (tests, durable)
    });
    let tests = tests.and_then(|out| record(run, &out, TESTS, &log));
    let durable = match durable {
        None => Ok(()),
        Some((result, wall)) => {
            run.at_once = Some(AtOnce { tests: tests_wall, durability: wall, both: started.elapsed() });
            result.and_then(|(selected, out)| record_durability(run, selected, &out, &dur_log))
        }
    };
    match (tests, durable) {
        (Ok(_), Ok(())) => Ok(()),
        (Err(e), Ok(())) | (Ok(_), Err(e)) => Err(e),
        (Err(a), Err(b)) => Err(format!("{a}; and {b}")),
    }
}

/// The durability run on the box: lists the tests, writes and uploads the supervisor of those it
/// selects, and runs it; returns how many were selected and the run's output. Its binaries run at
/// once ([`win_script`]).
fn win_durability(job: &Job, binaries: &[WinBinary], log: &Path) -> Result<(usize, testrun::Captured), String> {
    let id = job.run_id.as_str();
    let list_log = job.logs().join("remote-win-list.log");
    let groups = listing(&ssh_logged(job, &win_supervisor(id, "list.ps1"), &list_log, LISTING)?, LISTING, &list_log)?;
    let selection = durability_tests(&groups)?;
    let selected: usize = selection.iter().map(|(_, t)| t.len()).sum();
    let mut picked = Vec::new();
    for (label, tests) in &selection {
        if let Some(binary) = binaries.iter().find(|b| &b.label == label) {
            picked.extend(win_durability_chunks(binary, tests)?.into_iter().map(|args| (binary, args)));
        }
    }
    // Not the upload's staging folder, which the tests' side of the run removed after the upload.
    let stage = job.dir.join("remote-win-durability");
    create_dir(&stage)?;
    let path = stage.join("durability.ps1");
    write(&path, &win_script(&picked, DURABILITY_ENV, DURABILITY, true))?;
    let uploaded = job.scp(&path, &format!("fmc/{id}/durability.ps1"));
    let _ = std::fs::remove_dir_all(&stage);
    uploaded?;
    Ok((selected, ssh_logged(job, &win_supervisor(id, "durability.ps1"), log, DURABILITY)?))
}

/// The longest cmd command a durability run builds; cmd.exe's own limit is 8191 characters.
const WIN_CMD_BUDGET: usize = 7500;

/// Splits a binary's selected tests into commands below [`WIN_CMD_BUDGET`] characters, reserving 2048 for cmd's switches,
/// quotes, drive, and both redirected output paths (under the remote run folder).
/// Paths and test names are ASCII, so byte lengths also count cmd characters.
fn win_durability_chunks(binary: &WinBinary, tests: &[String]) -> Result<Vec<Vec<String>>, String> {
    let base = 2048 + binary.exe.len() + "--exact --nocapture".len();
    let mut chunks = Vec::new();
    let mut args = vec!["--exact".to_string(), "--nocapture".to_string()];
    let mut length = base;
    for test in tests {
        let added = 1 + test.len();
        if base + added > WIN_CMD_BUDGET {
            return Err(format!("durability: command for {} test {test} exceeds the cmd budget", binary.label));
        }
        if length + added > WIN_CMD_BUDGET {
            chunks.push(args);
            args = vec!["--exact".to_string(), "--nocapture".to_string()];
            length = base;
        }
        args.push(test.clone());
        length += added;
    }
    if args.len() > 2 {
        chunks.push(args);
    }
    Ok(chunks)
}

/// The entries of `dir /b` that runs no longer need: the folders of runs older than [`WIN_STALE`] by
/// their id, those named by a commit (the xtask before run ids kept one), and the uploads of either
/// (`<name>.tgz`). Anything else in the folder, a concurrent run's included, is left alone.
fn stale_entries(listing: &str, now: u64) -> (Vec<String>, Vec<String>) {
    let stale = |s: &str| {
        let by_commit = s.len() == COMMIT_DIR_LEN && is_hex(s);
        let old_run = gate::run_id_secs(s).is_some_and(|t| t.saturating_add(WIN_STALE.as_secs()) < now);
        by_commit || old_run
    };
    let names: Vec<&str> = listing.lines().map(str::trim).collect();
    let dirs = names.iter().filter(|n| stale(n)).map(|n| n.to_string()).collect();
    let files = names.iter().filter(|n| n.strip_suffix(".tgz").is_some_and(stale)).map(|n| n.to_string()).collect();
    (dirs, files)
}

/// `path` relative to the file system root.
fn rel(path: &Path) -> Result<&Path, String> {
    path.strip_prefix("/").map_err(|_| format!("{}: not an absolute path", path.display()))
}

/// `path` as Windows reads it on the mapped drive: rooted, with backslashes. Printable ASCII only, so
/// that PowerShell's single quotes (which also match typographic quotes) hold it, and no `"` or `%`,
/// which would end its quoted form in the supervisor's `cmd /c` or be expanded there.
fn win_path(path: &Path) -> Result<String, String> {
    let s = path.to_str().ok_or_else(|| format!("{}: not UTF-8", path.display()))?;
    if !s.starts_with('/') || s.chars().any(|c| !(' '..='~').contains(&c) || matches!(c, '\\' | '"' | '%')) {
        return Err(format!("{s}: can't be passed to the Windows box (not an absolute path of printable ASCII without `\\`, `\"` or `%`)"));
    }
    Ok(s.replace('/', "\\"))
}

/// A PowerShell single-quoted string.
fn ps_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "''"))
}

/// Copies `file` to its mirrored place below `stage`, and strips the copy's debug info with `strip`.
fn mirror(stage: &Path, file: &Path, strip: Option<&std::ffi::OsStr>) -> Result<(), String> {
    let to = stage.join(rel(file)?);
    if let Some(dir) = to.parent() {
        create_dir(dir)?;
    }
    std::fs::copy(file, &to).map_err(|e| format!("{} -> {}: {e}", file.display(), to.display()))?;
    if let Some(strip) = strip {
        let mut c = Command::new(strip);
        c.arg("--strip-debug").arg(&to);
        runner::run(c, &format!("llvm-strip --strip-debug {}", to.display()))?;
    }
    Ok(())
}

fn create_dir(dir: &Path) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))
}

fn write(path: &Path, text: &str) -> Result<(), String> {
    std::fs::write(path, text).map_err(|e| format!("{}: {e}", path.display()))
}

/// The supervisor's start: map the script's folder to the first free drive letter, so that the Linux
/// paths compiled into the tests resolve inside it, and define how binaries run: one after another
/// (`Run-Binary`, its `Running` line first, so the log shows which one is under way), or at once
/// (`Start-AtOnce` for each, then `Wait-AtOnce`, each binary's `Running` line and output together
/// as it ends). Each binary's output goes to files named by the script and the binary's number, so
/// two supervisors on one upload don't share them. A letter is taken only when `subst` succeeded,
/// and allocation stops there; `subst` drives are per logon session, and each SSH login is one.
const WIN_PROLOGUE: &str = r#"$ErrorActionPreference = 'Stop'
# What a binary prints is UTF-8 (Rust's, to a file); read and passed on as UTF-8, not the console's code page.
[Console]::OutputEncoding = New-Object System.Text.UTF8Encoding $false
$root = Split-Path -Parent $MyInvocation.MyCommand.Path
$self = [IO.Path]::GetFileNameWithoutExtension($MyInvocation.MyCommand.Path)
$started = Get-Date
$script:fail = $false
$script:n = 0
$script:pending = New-Object System.Collections.ArrayList
$drive = $null
function Say([string]$line) { [Console]::Out.WriteLine($line); [Console]::Out.Flush() }
# Starts a binary from its package folder within its own limit and what is left of the run's time;
# $null when it can't.
function Start-Binary([string]$label, [string]$exe, [string]$dir, [double]$own, [string[]]$arguments, [bool]$announce) {
    $script:n += 1
    if ($announce) { Say "     Running $label" }
    $left = $overall - ((Get-Date) - $started).TotalSeconds
    if ($left -le 0) {
        if (-not $announce) { Say "     Running $label" }
        Say "fmc: $label timed out: the run's $overall s were used up before it started"
        $script:fail = $true
        return $null
    }
    $limit = [Math]::Min($own, $left)
    $b = @{ Label = $label; Announced = $announce; Own = [int]$own; Limit = $limit; ByRun = ([int]$limit -lt [int]$own); Until = (Get-Date).AddSeconds($limit);
            Out = (Join-Path $root "$self-$($script:n).out"); Err = (Join-Path $root "$self-$($script:n).err"); P = $null }
    # Through `cmd /c`, which redirects the binary's output to its files (handles a helper process
    # may inherit and outlive it with, unlike pipes) and exits with its code; started by .NET, which
    # holds the process handle from the start. `Start-Process -PassThru` does not: a binary that
    # ended before its handle was taken (a listing, on a busy box) gave no exit code, and failed.
    $psi = New-Object System.Diagnostics.ProcessStartInfo
    $psi.FileName = $env:ComSpec
    $psi.Arguments = '/d /v:off /s /c ""' + $drive + $exe + '" ' + ($arguments -join ' ') + ' >"' + $b.Out + '" 2>"' + $b.Err + '""'
    $psi.WorkingDirectory = $drive + $dir
    $psi.UseShellExecute = $false
    try {
        if (-not (Test-Path -LiteralPath ($drive + $exe) -PathType Leaf)) { throw "$($drive + $exe) is not there" }
        $b.P = [System.Diagnostics.Process]::Start($psi)
    } catch {
        if (-not $announce) { Say "     Running $label" }
        Say "fmc: $label could not start in its package folder: $_"
        $script:fail = $true
        return $null
    }
    return $b
}
# Passes on an ended binary's output, killing it first when it ran out of time.
function End-Binary($b, [bool]$timedOut) {
    if ($timedOut) {
        # The whole tree: a test's helper processes must not outlive the run or its drive mapping.
        # Best effort (known limitation, #54): a helper whose parent already exited is not in
        # the tree taskkill walks; a Job Object from startup would contain it.
        & cmd.exe /c "taskkill /T /F /PID $($b.P.Id) >nul 2>&1"
        Stop-Process -Id $b.P.Id -Force -ErrorAction SilentlyContinue
        $null = $b.P.WaitForExit(30000)
    }
    if (-not $b.Announced) { Say "     Running $($b.Label)" }
    Get-Content -LiteralPath $b.Out -Encoding UTF8 -ErrorAction SilentlyContinue | ForEach-Object { Say $_ }
    Get-Content -LiteralPath $b.Err -Encoding UTF8 -ErrorAction SilentlyContinue | ForEach-Object { Say $_ }
    if ($timedOut) {
        if ($b.ByRun) {
            Say "fmc: $($b.Label) was stopped after $([int]$b.Limit) s when the run's $overall s ran out (its own limit is $($b.Own) s)"
        } else {
            Say "fmc: $($b.Label) timed out after $([int]$b.Limit) s"
        }
        $script:fail = $true
    } elseif ($b.P.ExitCode -ne 0) {
        Say "fmc: $($b.Label) exited with code $($b.P.ExitCode)"
        $script:fail = $true
    }
}
function Run-Binary([string]$label, [string]$exe, [string]$dir, [double]$own, [string[]]$arguments) {
    $b = Start-Binary $label $exe $dir $own $arguments $true
    if ($null -eq $b) { return }
    $ms = [Math]::Max(0, [int](($b.Until - (Get-Date)).TotalMilliseconds))
    End-Binary $b (-not $b.P.WaitForExit($ms))
}
function Start-AtOnce([string]$label, [string]$exe, [string]$dir, [double]$own, [string[]]$arguments) {
    $b = Start-Binary $label $exe $dir $own $arguments $false
    if ($null -ne $b) { $null = $script:pending.Add($b) }
}
# Waits for the binaries started at once, each within its own limit, passing each on as it ends.
function Wait-AtOnce {
    while ($script:pending.Count -gt 0) {
        foreach ($b in @($script:pending)) {
            $exited = $b.P.WaitForExit(0)
            if ($exited -or (Get-Date) -ge $b.Until) {
                End-Binary $b (-not $exited)
                $script:pending.Remove($b)
            }
        }
        if ($script:pending.Count -gt 0) { Start-Sleep -Milliseconds 500 }
    }
}
try {
    foreach ($letter in 'WVUTSRQPONMLKJ'.ToCharArray()) {
        if (Test-Path -LiteralPath "${letter}:\") { continue }
        & cmd.exe /c "subst ${letter}: `"$root`" >nul 2>&1"
        if ($LASTEXITCODE -eq 0) {
            $drive = "${letter}:"
            break
        }
    }
    if ($null -eq $drive) {
        Say 'fmc: no free drive letter to map the upload to'
        $script:fail = $true
    } else {
"#;

/// The supervisor's end: the mapping is released whatever happened above.
const WIN_EPILOGUE: &str = r#"    }
} finally {
    if ($null -ne $drive) { & cmd.exe /c "subst $drive /d >nul 2>&1" }
}
if ($script:fail) { exit 1 } else { exit 0 }
"#;

/// A supervisor script that runs each binary with its arguments from its package folder, after a
/// `Running <binary>` line as cargo prints, so the output reads as one `cargo test`; with `env` set,
/// and within `limits` (each binary within its own, [`Limits::of`]). With `at_once`, the binaries
/// are all started first and each is passed on as it ends: the run takes as long as its longest
/// binary, not their sum.
fn win_script(runs: &[(&WinBinary, Vec<String>)], env: &[(&str, &str)], limits: Limits, at_once: bool) -> String {
    let mut s = format!("$overall = {}\n", limits.remote.as_secs());
    // What the gate refuses to run under (such as `FMC_GPU_TESTS_MAY_SKIP`) is cleared on the box.
    for k in testrun::REJECTED {
        let _ = writeln!(s, "Remove-Item -LiteralPath Env:{k} -ErrorAction SilentlyContinue");
    }
    for (k, v) in env {
        let _ = writeln!(s, "$env:{k} = {}", ps_quote(v));
    }
    // An SSH session says the workgroup where a person's login says the account's domain, so
    // `icacls` would not find the user by name.
    s.push_str("$env:USERDOMAIN = [System.Security.Principal.WindowsIdentity]::GetCurrent().Name.Split('\\')[0]\n");
    s.push_str(WIN_PROLOGUE);
    let call = if at_once { "Start-AtOnce" } else { "Run-Binary" };
    for (b, args) in runs {
        let args: Vec<String> = args.iter().map(|a| ps_quote(a)).collect();
        let own = limits.of(&b.label).as_secs();
        let _ = writeln!(s, "        {call} {} {} {} {own} @({})", ps_quote(&b.label), ps_quote(&b.exe), ps_quote(&b.dir), args.join(", "));
    }
    if at_once {
        s.push_str("        Wait-AtOnce\n");
    }
    s.push_str(WIN_EPILOGUE);
    s
}

// ---- macOS ----

/// The cargo test command on the macOS box, before `--`.
const MAC_CARGO: &str = "cargo test --workspace --exclude xtask --locked --all-targets --no-fail-fast";
/// A run lock whose heartbeat is older than this was left by a run that stopped.
const MAC_STALE_LOCK_SECS: u64 = 15 * 60;
/// How often a run refreshes its lock's heartbeat.
const MAC_HEARTBEAT: Duration = Duration::from_secs(5 * 60);

/// The box's run lock, `~/fmc/.lock` (made by `mkdir`, which is atomic), held from before the
/// checkout until the run's end. A thread here refreshes its heartbeat (`.lock/beat`), so a lock whose
/// heartbeat stopped is reclaimed after [`MAC_STALE_LOCK_SECS`] however long runs take. Reclaiming is
/// serialised by a second `mkdir` (`~/fmc/.lock.reclaim`), under which the staleness is checked
/// again, so two waiters cannot both take it. Every remote command of the run first checks that the
/// lock is still its own ([`MacLock::guard`]). Released when dropped, if it is still ours. Each beat
/// and the release have the cleanup limit ([`Bounds::cleanup`]), and dropping the lock stops a beat
/// that is under way, so a box that stops answering can't hold the run.
struct MacLock {
    token: String,
    stop: Arc<AtomicBool>,
    heartbeat: Option<std::thread::JoinHandle<()>>,
    /// Runs the release.
    release: Command,
    label: String,
    limit: Duration,
    tmp: PathBuf,
}

impl MacLock {
    /// Takes the lock for the job's run, waiting up to [`MAC_WAIT`] for another run's.
    fn take(job: &Job) -> Result<MacLock, String> {
        let alias = job.kind.alias();
        let token = job.run_id.clone();
        let started = Instant::now();
        loop {
            let answer = job.ssh(&lock_take_command(&token))?;
            if answer.trim_start().starts_with("TAKEN") {
                if answer.contains("stale") {
                    eprintln!("remote: reclaimed a stale run lock on {alias}");
                }
                return Ok(MacLock::held(job, token));
            }
            if started.elapsed() >= MAC_WAIT {
                return Err(format!("another run held the box's lock for {} min ({})", MAC_WAIT.as_secs() / 60, answer.trim()));
            }
            eprintln!("remote: another run holds {alias}'s lock ({}); waiting", answer.trim());
            job.sleep(MAC_POLL)?;
        }
    }

    /// The lock, held by `token`: starts its heartbeat.
    fn held(job: &Job, token: String) -> MacLock {
        let stop = Arc::new(AtomicBool::new(false));
        let beat = format!("{}touch .lock/beat", lock_guard(&token));
        let (flag, every, limit, tmp) = (stop.clone(), job.bounds.heartbeat, job.bounds.cleanup, job.tmp());
        let mut beat_command = job.ssh_command();
        beat_command.arg(&beat);
        let label = format!("ssh {} {beat}", job.kind.alias());
        let heartbeat = std::thread::spawn(move || {
            let mut last = Instant::now();
            while !flag.load(Ordering::Relaxed) {
                std::thread::sleep(every.min(Duration::from_secs(1)));
                if last.elapsed() >= every && !flag.load(Ordering::Relaxed) {
                    let mut c = Command::new(beat_command.get_program());
                    c.args(beat_command.get_args());
                    // Stopping the lock kills a beat under way.
                    let _ = bounded(c, &label, limit, Some(&flag), &tmp);
                    last = Instant::now();
                }
            }
        });
        let release_text = format!("cd ~/fmc && [ \"$(cat .lock/owner 2>/dev/null)\" = {token} ] && rm -rf .lock; exit 0");
        let mut release = job.ssh_command();
        release.arg(&release_text);
        let label = format!("ssh {} {release_text}", job.kind.alias());
        MacLock { token, stop, heartbeat: Some(heartbeat), release, label, limit, tmp: job.tmp() }
    }

    /// A prefix for a remote command: it stops unless the lock is still this run's.
    fn guard(&self) -> String {
        lock_guard(&self.token)
    }
}

/// Moves to `~/fmc` and stops unless the lock's owner is `token`. Its own `;`-ended list, so that
/// what follows is not drawn into an `&&` list (which `&` would send to the background whole).
fn lock_guard(token: &str) -> String {
    format!("cd ~/fmc || exit 3; [ \"$(cat .lock/owner 2>/dev/null)\" = {token} ] || {{ echo 'fmc: this run no longer holds the box lock'; exit 3; }}; ")
}

/// Takes the lock for `token`, or reclaims a stale one; prints `TAKEN` (with `stale` when reclaimed) or
/// `BUSY <owner>`.
fn lock_take_command(token: &str) -> String {
    let stale = MAC_STALE_LOCK_SECS;
    format!(
        "mkdir -p ~/fmc && cd ~/fmc && beat() {{ stat -f %m .lock/beat 2>/dev/null || stat -f %m .lock 2>/dev/null || date +%s; }}; \
         take() {{ mkdir .lock 2>/dev/null && echo {token} > .lock/owner && touch .lock/beat; }}; \
         if take; then echo TAKEN; \
         elif [ $(( $(date +%s) - $(beat) )) -gt {stale} ]; then \
           if [ -d .lock.reclaim ] && [ $(( $(date +%s) - $(stat -f %m .lock.reclaim) )) -gt 600 ]; then rmdir .lock.reclaim 2>/dev/null; fi; \
           if mkdir .lock.reclaim 2>/dev/null; then \
             if [ $(( $(date +%s) - $(beat) )) -gt {stale} ]; then rm -rf .lock; fi; \
             if take; then r='TAKEN stale'; else r=\"BUSY $(cat .lock/owner 2>/dev/null)\"; fi; rmdir .lock.reclaim; echo \"$r\"; \
           else echo 'BUSY another run is reclaiming the lock'; fi; \
         else echo BUSY $(cat .lock/owner 2>/dev/null); fi"
    )
}

// Known limitation (#54): ownership checks and the operations they guard are separate steps. A
// releaser paused for over 15 min between its check and `rm` could delete a lock another run has
// since reclaimed, and an expired `.lock.reclaim` lets a paused reclaimer overlap another; a
// crash-safe lock around acquire, reclaim, heartbeat and release would close both.
impl Drop for MacLock {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(h) = self.heartbeat.take() {
            let _ = h.join();
        }
        let mut c = Command::new(self.release.get_program());
        c.args(self.release.get_args());
        if let Err(e) = bounded(c, &self.label, self.limit, None, &self.tmp) {
            eprintln!("remote: can't release the run lock: {e}");
        }
    }
}

/// A command that runs `inner` in a process group of its own, with its error output merged into its
/// output, and a watchdog (one process, so that killing it ends it) that ends the group after
/// `limit` by itself (TERM, 30 s grace, KILL), so a leader that ignores TERM cannot hold `wait`: a
/// killed `ssh` would leave the run going. Once the leader has ended, by itself or killed, the shell
/// ends whatever is left of its group the same way before it stops the watchdog.
///
/// The deadline is for the whole run: `cargo test` starts the test binaries itself, one after
/// another, and gives no hook for a deadline per binary.
fn mac_deadline(inner: &str, limit: Duration) -> String {
    let secs = limit.as_secs();
    format!(
        "perl -e 'setpgrp(0, 0); exec @ARGV or die' /bin/sh -c '{inner}' 2>&1 & pid=$!; \
         perl -e '$| = 1; $g = $ARGV[1]; sleep $ARGV[0]; print \"fmc: the run timed out after $ARGV[0] s\\n\"; kill \"TERM\", -$g; sleep 30; kill \"KILL\", -$g' {secs} $pid & dog=$!; \
         wait $pid; rc=$?; \
         if kill -0 -- -$pid 2>/dev/null; then kill -TERM -- -$pid 2>/dev/null; i=0; \
         while [ $i -lt 30 ] && kill -0 -- -$pid 2>/dev/null; do sleep 1; i=$((i+1)); done; kill -KILL -- -$pid 2>/dev/null; fi; \
         kill $dog 2>/dev/null; exit $rc"
    )
}

fn run_mac(root: &Path, job: &Job, run: &mut RemoteRun) -> Result<(), String> {
    let lock = MacLock::take(job)?;
    wait_until_idle(job)?;
    let size = mac_checkout(root, job, &lock)?;
    run.disk.push(mac_bound_target(job, &lock));
    run.notes.push(format!(
        "git bundle ({:.1} MB) checked out detached in `~/fmc/src` under the box's run lock, `target/` kept up to {}, the commit checked before each command; `CARGO_INCREMENTAL=0 CARGO_PROFILE_DEV_DEBUG=line-tables-only caffeinate -i {MAC_CARGO} -j {MAC_JOBS} -- --exact`, within a deadline",
        size as f64 / 1e6,
        gib(MAC_TARGET_CAP_KB)
    ));
    let result = mac_tests(job, run, &lock);
    run.disk.push(mac_disk_after(job));
    result
}

/// Where the fonts of this run are on this computer (`CRAFT_FONTS_DIR`), below its home folder; empty where that is not set or elsewhere.
fn fonts_here() -> String {
    let home = std::env::var("HOME").unwrap_or_default();
    let dir = std::env::var("CRAFT_FONTS_DIR").unwrap_or_default();
    dir.strip_prefix(&home).filter(|_| !home.is_empty()).map(|d| d.trim_start_matches('/').to_owned()).unwrap_or_default()
}

/// The shell's words that give the box the same fonts from the same place below its own home folder, where cargo checks them out: the build makes
/// them part of the tests, and without them each test with letters fails. Where the box lacks them the run ends with that word.
fn mac_fonts(below_home: &str) -> String {
    if below_home.is_empty() || !below_home.chars().all(|c| c.is_ascii_alphanumeric() || "/._-".contains(c)) {
        return String::new();
    }
    format!(
        "export CRAFT_FONTS_REQUIRED=1 CRAFT_FONTS_DIR=\"$HOME/{below_home}\" && {{ test -d \"$CRAFT_FONTS_DIR\" || {{ echo \"fmc: the fonts are not on this box: $CRAFT_FONTS_DIR\"; exit 4; }}; }} && "
    )
}

/// The listing, then the tests and the durability tests, in the clone `lock` holds.
fn mac_tests(job: &Job, run: &mut RemoteRun, lock: &MacLock) -> Result<(), String> {
    let logs = job.logs();
    let sha = run.commit.clone();

    // The inner command goes in single quotes: it holds none, and test names are checked. What the gate
    // refuses to run under (such as `FMC_GPU_TESTS_MAY_SKIP`) is cleared on the box.
    let unset = testrun::REJECTED.join(" ");
    let fonts = mac_fonts(&fonts_here());
    let cargo = |tail: &str, env: &str, limits: Limits| {
        lock.guard()
            + &mac_deadline(
                &format!(
                    "unset {unset}; cd ~/fmc/src && test \"$(git rev-parse HEAD)\" = {sha} && export PATH=\"$HOME/.cargo/bin:$PATH\" CARGO_INCREMENTAL=0 CARGO_PROFILE_DEV_DEBUG=line-tables-only {env}&& {fonts} \
                 caffeinate -i {MAC_CARGO} -j {MAC_JOBS} -- {tail}"
                ),
                limits.remote,
            )
    };
    // The listing builds the tests, so it has the tests' limits.
    let list_log = logs.join("remote-mac-list.log");
    let groups = listing(&ssh_logged(job, &cargo("--list --format terse", "", TESTS), &list_log, TESTS)?, TESTS, &list_log)?;
    run.skips = gpu_skips(&groups);
    let skipped: std::collections::BTreeSet<&String> = run.skips.iter().map(|(_, t, _)| t).collect();
    shell_safe(skipped.iter().copied())?;
    let mut tail = String::from("--exact");
    for test in &skipped {
        tail.push_str(&format!(" --skip {test}"));
    }
    let durable = if run.durability {
        let selection = durability_tests(&groups)?;
        let mut names: Vec<&str> = selection.iter().flat_map(|(_, t)| t.iter().map(String::as_str)).collect();
        // Each name runs in every binary that has it, so a pair is counted per binary.
        let selected = names.len();
        names.sort_unstable();
        names.dedup();
        let env: String = DURABILITY_ENV.iter().map(|(k, v)| format!("{k}={v} ")).collect();
        Some((selected, cargo(&format!("--exact --nocapture {}", names.join(" ")), &format!("&& export {env}"), DURABILITY)))
    } else {
        None
    };
    mac_runs(job, run, &cargo(&tail, "", TESTS), durable)
}

/// The listing has built every binary. Run both cargo commands on that target together, each with
/// its own commit guard, deadline and log. Await and record both even if either fails.
fn mac_runs(job: &Job, run: &mut RemoteRun, command: &str, durable: Option<(usize, String)>) -> Result<(), String> {
    let log = job.logs().join("remote-mac.log");
    let dur_log = job.logs().join("remote-mac-durability.log");
    let started = Instant::now();
    let ((tests, tests_wall), durable) = std::thread::scope(|s| {
        let durable = durable.map(|(selected, command)| {
            let dur_log = &dur_log;
            s.spawn(move || {
                let t = Instant::now();
                (selected, ssh_logged(job, &command, dur_log, DURABILITY), t.elapsed())
            })
        });
        let t = Instant::now();
        let tests = ssh_logged(job, command, &log, TESTS);
        let tests = (tests, t.elapsed());
        let durable = durable.map(|h| h.join().unwrap_or_else(|_| (0, Err("durability: the run's thread panicked".into()), Duration::ZERO)));
        (tests, durable)
    });
    let tests = tests.and_then(|out| record(run, &out, TESTS, &log));
    let durable = match durable {
        None => Ok(()),
        Some((selected, result, wall)) => {
            run.at_once = Some(AtOnce { tests: tests_wall, durability: wall, both: started.elapsed() });
            result.and_then(|out| record_durability(run, selected, &out, &dur_log))
        }
    };
    match (tests, durable) {
        (Ok(_), Ok(())) => Ok(()),
        (Err(e), Ok(())) | (Ok(_), Err(e)) => Err(e),
        (Err(a), Err(b)) => Err(format!("{a}; and {b}")),
    }
}

/// Uploads a `git bundle` of `HEAD` and checks it out detached in `~/fmc/src`, under `lock`; returns
/// the bundle's size.
pub fn prepare_mac(root: &Path, job: &Job) -> Result<PathBuf, String> {
    let stage = job.dir.join("remote-mac");
    create_dir(&stage)?;
    let bundle = stage.join("fmc.bundle");
    let mut c = Command::new("git");
    c.current_dir(root).args(["bundle", "create", "-q"]).arg(&bundle).arg("HEAD");
    runner::run(c, "git bundle create fmc.bundle HEAD")?;
    Ok(bundle)
}

fn mac_checkout(root: &Path, job: &Job, lock: &MacLock) -> Result<u64, String> {
    let bundle = match &job.uploads {
        Some(uploads) => uploads.mac.as_ref().map_err(Clone::clone)?.clone(),
        None => prepare_mac(root, job)?,
    };
    let size = std::fs::metadata(&bundle).map(|m| m.len()).unwrap_or(0);
    let remote_bundle = format!("{}.bundle", job.run_id);
    let uploaded = job.scp(&bundle, &format!("fmc/{remote_bundle}"));
    let _ = std::fs::remove_dir_all(job.dir.join("remote-mac"));
    let sha = &job.commit;
    // The bundle holds HEAD, which `prepare` checked is the run's commit; the checkout checks it again.
    let checkout = format!(
        "{}set -e; cd ~/fmc; [ -d src/.git ] || git init -q src; cd src; git fetch -q ../{remote_bundle} HEAD; git checkout -q --detach FETCH_HEAD; \
         test \"$(git rev-parse HEAD)\" = {sha}; git clean -ffdxq -e /target; rm -f ../{remote_bundle}",
        lock.guard()
    );
    let checked_out = uploaded.and_then(|()| job.ssh(&checkout));
    if checked_out.is_err() {
        let _ = job.cleanup(&format!("rm -f ~/fmc/{remote_bundle}"));
    }
    checked_out.map(|_| size)
}

/// Waits while cargo or rustc runs on the box outside this module's lock (a run by hand), up to
/// [`MAC_WAIT`].
fn wait_until_idle(job: &Job) -> Result<(), String> {
    let alias = job.kind.alias();
    let started = Instant::now();
    loop {
        let busy = job.ssh("pgrep -x cargo; pgrep -x rustc; exit 0")?;
        if busy.trim().is_empty() {
            return Ok(());
        }
        if started.elapsed() >= MAC_WAIT {
            return Err(format!("another cargo build kept the box busy for {} min", MAC_WAIT.as_secs() / 60));
        }
        eprintln!("remote: cargo is running on {alias}; waiting for it to finish");
        job.sleep(MAC_POLL)?;
    }
}

/// What to do with the clone's `target/` before a build, from its measured size in KiB.
#[derive(Debug, PartialEq, Eq)]
enum TargetPlan {
    Keep(u64),
    Remove(u64),
    /// The size could not be read (why): kept, since removing it on a guess costs a cold build.
    Unmeasured(String),
}

fn target_plan(measured: Result<u64, String>) -> TargetPlan {
    match measured {
        Ok(kb) if kb > MAC_TARGET_CAP_KB => TargetPlan::Remove(kb),
        Ok(kb) => TargetPlan::Keep(kb),
        Err(e) => TargetPlan::Unmeasured(e),
    }
}

/// What the run says about `plan`; `removal` is the removal's result when the plan was to remove.
fn target_note(plan: &TargetPlan, removal: Option<Result<String, String>>) -> String {
    let cap = gib(MAC_TARGET_CAP_KB);
    match (plan, removal) {
        (TargetPlan::Keep(kb), _) => format!("`target/` was {} before the build, within the {cap} cap: kept", gib(*kb)),
        (TargetPlan::Remove(kb), Some(Ok(_))) => format!("`target/` was {}, over the {cap} cap: removed before the build, which built cold", gib(*kb)),
        (TargetPlan::Remove(kb), Some(Err(e))) => format!("`target/` was {}, over the {cap} cap, and could not be removed: {e}", gib(*kb)),
        (TargetPlan::Remove(kb), None) => format!("`target/` was {}, over the {cap} cap: not removed", gib(*kb)),
        (TargetPlan::Unmeasured(e), _) => format!("`target/` could not be measured before the build, so it was kept: {e}"),
    }
}

/// Before the build, under `lock` and after the checkout's commit check: removes the clone's
/// `target/` when it is over [`MAC_TARGET_CAP_KB`]. Says what it did on standard error and returns
/// it for the report; a failed measurement or removal is said, and the run goes on.
fn mac_bound_target(job: &Job, lock: &MacLock) -> String {
    let plan = target_plan(du_kb(&job.ssh(&format!("{}{MAC_TARGET_DU}", lock.guard()))));
    let removal = matches!(plan, TargetPlan::Remove(_)).then(|| job.ssh(&format!("{}rm -rf src/target", lock.guard())));
    let note = target_note(&plan, removal);
    eprintln!("remote: {}: {note}", job.kind.alias());
    note
}

/// Separates the two answers of [`mac_disk_after`]'s one command.
const DF_MARK: &str = "fmc: df";

/// The box's free disk and `target/` size at the end of a run, best effort: a measurement that fails
/// says so, and free disk below [`MAC_FREE_FLOOR_KB`] is a warning. Said on standard error too.
fn mac_disk_after(job: &Job) -> String {
    let answer = job.ssh(&format!("cd ~/fmc || exit 3; ({MAC_TARGET_DU}) 2>&1; echo '{DF_MARK}'; df -Pk . 2>&1; exit 0"));
    let (du, df) = match answer {
        Err(e) => (Err(e.clone()), Err(e)),
        Ok(text) => match text.split_once(DF_MARK) {
            Some((du, df)) => (Ok(du.to_string()), Ok(df.to_string())),
            None => (Ok(text), Err("no answer from df".to_string())),
        },
    };
    let line = disk_line(df_free_kb(&df), du_kb(&du));
    eprintln!("remote: {}: {line}", job.kind.alias());
    line
}

/// The end-of-run line from the free disk and `target/` size, each in KiB or why it is unknown.
fn disk_line(free: Result<u64, String>, target: Result<u64, String>) -> String {
    let free = match free {
        Ok(kb) if kb < MAC_FREE_FLOOR_KB => format!("{} free, **warning**: below the {} floor", gib(kb), gib(MAC_FREE_FLOOR_KB)),
        Ok(kb) => format!("{} free", gib(kb)),
        Err(e) => format!("free disk not measured ({e})"),
    };
    let target = match target {
        Ok(kb) => format!("`target/` {}", gib(kb)),
        Err(e) => format!("`target/` not measured ({e})"),
    };
    format!("at the end of the run, {free}; {target}")
}

/// KiB from the box's `du -sk` answer: the first field of its last line, the total (`0` for no `target/`).
fn du_kb(answer: &Result<String, String>) -> Result<u64, String> {
    let text = answer.as_ref().map_err(|e| format!("du failed: {e}"))?;
    text.lines()
        .rev()
        .find(|l| !l.trim().is_empty())
        .and_then(|l| l.split_whitespace().next())
        .and_then(|n| n.parse().ok())
        .ok_or_else(|| format!("du gave no size: {:?}", text.trim()))
}

/// Available KiB from the box's `df -Pk` (or `df -k`) answer: the third of the first run of three
/// numbers and a percentage, so a file system or mount point with spaces in its name still reads.
fn df_free_kb(answer: &Result<String, String>) -> Result<u64, String> {
    let text = answer.as_ref().map_err(|e| format!("df failed: {e}"))?;
    let num = |s: &str| s.parse::<u64>().ok();
    let percent = |s: &str| s.strip_suffix('%').and_then(num).is_some();
    text.lines()
        .find_map(|l| {
            let fields: Vec<&str> = l.split_whitespace().collect();
            fields.windows(4).find_map(|w| match (num(w[0]), num(w[1]), num(w[2])) {
                (Some(_), Some(_), Some(free)) if percent(w[3]) => Some(free),
                _ => None,
            })
        })
        .ok_or_else(|| format!("df gave no free space: {:?}", text.trim()))
}

/// KiB as GiB, for the report.
fn gib(kb: u64) -> String {
    format!("{:.1} GiB", kb as f64 / (1024.0 * 1024.0))
}

// ---- determinism ----

/// What the determinism replay may take on a box: the replay is one process. Sized from the first
/// runs (2026-11-24): 210 s on the Windows box, 9 min on the macOS box with its build; the limit is
/// many times that.
const REPLAY: Limits = Limits { remote: Duration::from_secs(2 * 60 * 60), binary: Duration::from_secs(2 * 60 * 60), longer: &[] };

/// `cargo xtask determinism --on <win|mac> [ARGS]`: the determinism replay on a test box, at `HEAD` of
/// a clean tree, with ARGS for `fmc-determinism`; its file is fetched to
/// `target/determinism/<the box's target>.json`. A box that does not answer fails, never passes.
/// The run's files on the box go when it ends, as the tests' do.
pub fn determinism(root: &Path, kind: BoxKind, args: &[&str]) -> Result<(), String> {
    if let Some(a) = args.iter().find(|a| a.is_empty() || !a.chars().all(|c| c.is_ascii_alphanumeric() || "_.:-".contains(c))) {
        return Err(format!("argument {a:?} can't be passed to the box"));
    }
    let commit = gate::git(root, &["rev-parse", "HEAD"]).unwrap_or_else(|| "unknown".into());
    let gate_run = gate::Run::new(root, &commit)?;
    let job = Job::new(kind, false, commit, &gate_run, Arc::new(AtomicBool::new(false)));
    let mut run = RemoteRun::new(kind, false, &job.commit);
    if !prepare(root, &job, &mut run)? {
        return Err(format!("{} did not answer: skipped (not on network)", kind.alias()));
    }
    println!("determinism: on {} ({}), run {}", kind.alias(), run.os.as_deref().unwrap_or("OS unknown"), job.run_id);
    let dir = root.join("target/determinism");
    create_dir(&dir)?;
    match kind {
        BoxKind::Win => determinism_win(root, &job, args, &dir),
        BoxKind::Mac => determinism_mac(root, &job, args, &dir),
    }
}

/// The replay's output as `record` reads a test run's: why it did not finish, or whether it passed.
fn replay_result(out: &testrun::Captured, log: &Path) -> Result<(), String> {
    match stopped(out, REPLAY) {
        Some(why) => Err(format!("{why} (output: {})", log.display())),
        None if out.success => Ok(()),
        None => Err(format!("the replay failed (output: {})", log.display())),
    }
}

/// Windows: `fmc-determinism` cross-built as the tests are, uploaded with the corpus at the path it
/// was built with, run from the mapped drive by the tests' supervisor; the file is fetched even when
/// the replay failed, since it says which case.
fn determinism_win(root: &Path, job: &Job, args: &[&str], dir: &Path) -> Result<(), String> {
    let id = job.run_id.as_str();
    let cross = gate::Cross::setup(root, &job.dir)?;
    let exe = crate::determinism::build_replay(root, Some(WINE_TARGET), &|c| cross.apply(c))?;
    let stage_root = job.dir.join("determinism-win");
    let _ = std::fs::remove_dir_all(&stage_root);
    let stage = stage_root.join("payload");
    let src = stage.join(rel(root)?);
    create_dir(&src)?;
    let tar = stage_root.join("corpus.tar");
    let mut c = Command::new("git");
    c.current_dir(root).args(["archive", "--format=tar", "-o"]).arg(&tar).arg(&job.commit).args(["--", CORPUS]);
    runner::run(c, &format!("git archive --format=tar <commit> -- {CORPUS}"))?;
    let mut c = Command::new("tar");
    c.arg("-xf").arg(&tar).arg("-C").arg(&src);
    runner::run(c, "tar -xf corpus.tar")?;
    let strip = std::env::var_os("FMC_LLVM_STRIP").unwrap_or_else(|| "llvm-strip".into());
    let strip = gate::version(&strip, &["--version"]).map(|_| strip);
    mirror(&stage, &exe, strip.as_deref())?;
    let binary = WinBinary { label: "fmc-determinism".into(), exe: win_path(&exe)?, dir: win_path(&root.join(TESTKIT))? };
    // `\determinism.json` is rooted on the mapped drive: the run's folder.
    let mut replay_args: Vec<String> = ["--target", WINE_TARGET, "--commit", &job.commit, "--out", r"\determinism.json"].map(String::from).to_vec();
    replay_args.extend(args.iter().map(|a| a.to_string()));
    write(&stage.join("run.ps1"), &win_script(&[(&binary, replay_args)], &[], REPLAY, false))?;
    let payload = stage_root.join(format!("{id}.tgz"));
    let mut c = Command::new("tar");
    c.arg("-czf").arg(&payload).arg("-C").arg(&stage).arg(".");
    runner::run(c, &format!("tar -czf {id}.tgz"))?;

    win_remove_stale(job)?;
    let uploaded = job.scp(&payload, &format!("fmc/{id}.tgz"));
    let _ = std::fs::remove_dir_all(&stage_root);
    let out = dir.join(format!("{WINE_TARGET}.json"));
    let result = uploaded.and_then(|()| {
        job.ssh(&format!(r#"cd /d "%USERPROFILE%\fmc" && mkdir {id} && tar -xzf {id}.tgz -C {id} && del /q {id}.tgz"#))?;
        let log = job.logs().join("determinism-win.log");
        let ran = replay_result(&ssh_logged(job, &win_supervisor(id, "run.ps1"), &log, REPLAY)?, &log);
        let _ = std::fs::remove_file(&out);
        let fetched = job.fetch(&format!("fmc/{id}/determinism.json"), &out);
        ran.and(fetched)
    });
    let removed = win_remove_run(job);
    result.and(removed)?;
    println!("determinism: written to {}", out.display());
    Ok(())
}

/// macOS: `cargo run` of `fmc-determinism` in the clone, as the tests are built there, writing to
/// `~/fmc/<run id>-determinism.json`, fetched and removed.
fn determinism_mac(root: &Path, job: &Job, args: &[&str], dir: &Path) -> Result<(), String> {
    let id = job.run_id.as_str();
    let lock = MacLock::take(job)?;
    wait_until_idle(job)?;
    mac_checkout(root, job, &lock)?;
    mac_bound_target(job, &lock);
    let host = job.ssh("export PATH=\"$HOME/.cargo/bin:$PATH\"; rustc -vV")?;
    let target = host.lines().find_map(|l| l.strip_prefix("host: ")).map(str::trim).ok_or("the box's rustc -vV names no host")?.to_owned();
    if !target.chars().all(|c| c.is_ascii_alphanumeric() || "_-".contains(c)) {
        return Err(format!("the box's host triple {target:?} can't be passed to its shell"));
    }
    let sha = &job.commit;
    let unset = testrun::REJECTED.join(" ");
    let remote_out = format!("{id}-determinism.json");
    let fonts = mac_fonts(&fonts_here());
    let inner = format!(
        "unset {unset}; cd ~/fmc/src && test \"$(git rev-parse HEAD)\" = {sha} && export PATH=\"$HOME/.cargo/bin:$PATH\" CARGO_INCREMENTAL=0 CARGO_PROFILE_DEV_DEBUG=line-tables-only && {fonts} \
         caffeinate -i cargo run --locked -j {MAC_JOBS} -p fantasymapcraft-testkit --bin fmc-determinism -- --target {target} --commit {sha} --out \"$HOME/fmc/{remote_out}\" {}",
        args.join(" ")
    );
    let log = job.logs().join("determinism-mac.log");
    let out = dir.join(format!("{target}.json"));
    let ran = ssh_logged(job, &(lock.guard() + &mac_deadline(&inner, REPLAY.remote)), &log, REPLAY).and_then(|o| replay_result(&o, &log));
    let _ = std::fs::remove_file(&out);
    let fetched = job.fetch(&format!("fmc/{remote_out}"), &out);
    let removed = job.cleanup(&format!("rm -f ~/fmc/{remote_out}")).map(|_| ()).map_err(|e| format!("the replay's file on the box was not removed: {e}"));
    mac_disk_after(job);
    drop(lock);
    ran.and(fetched).and(removed)?;
    println!("determinism: written to {}", out.display());
    Ok(())
}

/// The package `fmc-determinism` is in, and the corpus it reads, relative to the workspace root.
const TESTKIT: &str = "crates/testkit";
const CORPUS: &str = "crates/testkit/testdata/conformance";

// ---- report ----

fn heading(kind: BoxKind) -> String {
    format!("## Remote tests: {} (`{}`)", kind.os(), kind.alias())
}

/// The run's section of the report.
pub fn section(run: &RemoteRun) -> String {
    let mut r = String::new();
    let _ = writeln!(r, "{}\n", heading(run.kind));
    let result = match &run.status {
        Status::Passed => "**PASS**".to_string(),
        Status::Failed(e) => format!("**FAIL**: {e}"),
        Status::Skipped(why) => format!("skipped ({why}); no test ran on this box"),
    };
    let _ = writeln!(r, "- Result: {result}");
    let _ = writeln!(r, "- Commit: `{}`", run.commit);
    let _ = writeln!(r, "- Command: `{}`", command_label(run.kind, run.durability));
    if !matches!(run.status, Status::Skipped(_)) {
        let _ = writeln!(r, "- Box: `{}`, {}", run.kind.alias(), run.os.as_deref().unwrap_or("OS version unknown"));
        let _ = writeln!(r, "- Tests: {}", run.tests.map_or_else(|| "no count (the run did not complete)".to_string(), |t| t.to_string()));
        if run.durability {
            let env: Vec<String> = DURABILITY_ENV.iter().map(|(k, v)| format!("{k}={v}")).collect();
            let line = match run.durability_tests {
                Some((n, Some(t))) => format!("{n} selected; {t}"),
                Some((n, None)) => format!("{n} selected; no complete result"),
                None => "not run".into(),
            };
            let _ = writeln!(r, "- Durability tests at nightly seeds (`{}`): {line}", env.join(" "));
        }
        for n in &run.notes {
            let _ = writeln!(r, "- How: {n}");
        }
        for d in &run.disk {
            let _ = writeln!(r, "- Disk: {d}");
        }
        if !run.skips.is_empty() {
            let mut per_binary: Vec<(&str, usize)> = Vec::new();
            for (binary, _, _) in &run.skips {
                match per_binary.iter_mut().find(|(b, _)| b == binary) {
                    Some((_, n)) => *n += 1,
                    None => per_binary.push((binary, 1)),
                }
            }
            let counts: Vec<String> = per_binary.iter().map(|(b, n)| format!("{n} in `{b}`")).collect();
            let _ = writeln!(r, "- Skipped by name on this box, not counted as passed: {} tests ({})", run.skips.len(), counts.join(", "));
            for (binary, test, why) in &run.skips {
                let _ = writeln!(r, "  - `{binary}` `{test}`: {why}");
            }
        }
    }
    if let Some(a) = run.at_once {
        let _ = writeln!(
            r,
            "- At once: the tests and the durability tests ran at the same time on the box, each in its own SSH session with a deadline: tests {:.1} s, durability tests {:.1} s, {:.1} s until both had ended",
            a.tests.as_secs_f64(),
            a.durability.as_secs_f64(),
            a.both.as_secs_f64()
        );
    }
    let _ = writeln!(r, "- Wall time: {:.1} s", run.wall.as_secs_f64());
    if !run.failures.is_empty() {
        let _ = writeln!(r, "- Failures:");
        for f in &run.failures {
            let _ = writeln!(r, "  - `{f}`");
        }
    }
    r
}

/// The gate's step for a box (`gate --remote`).
pub fn step_name(kind: BoxKind) -> String {
    format!("remote ({})", kind.os())
}

/// What the gate's coverage line for a box starts with.
pub fn coverage_label(kind: BoxKind) -> &'static str {
    match kind {
        BoxKind::Win => "Windows tests on real Windows and NTFS (test box)",
        BoxKind::Mac => "macOS tests (test box, native build)",
    }
}

/// The report with `section` in place of the box's earlier section, or added. A report of another
/// commit is replaced, so no section stands beside results of a different commit.
///
/// When the report is a gate's that ran this box (`gate --remote`), its verdict, the box's step row
/// and coverage line came from the section being replaced, so they no longer stand: each is marked
/// superseded, and the verdict says to run the gate again.
pub fn merge_section(old: &str, commit: &str, kind: BoxKind, section: &str) -> String {
    let mut text = if !commit.is_empty() && old.contains(commit) { old.to_string() } else { format!("# Remote test report\n\n- Commit: `{commit}`\n") };
    let head = heading(kind);
    if let Some(start) = text.find(&head) {
        let after = start + head.len();
        let end = text[after..].find("\n## ").map_or(text.len(), |i| after + i + 1);
        text.replace_range(start..end, "");
    }
    let row = format!("| {} |", step_name(kind));
    if text.starts_with("# Local gate report") && text.lines().any(|l| l.starts_with(&row)) {
        let coverage = format!("- {}", coverage_label(kind));
        let later = format!("superseded by a later `{}` run: see its section below", command_label(kind, false).trim_end());
        let mut in_header = true;
        let lines: Vec<String> = text
            .lines()
            .map(|l| {
                in_header &= !l.starts_with("## ");
                if l.starts_with(&row) {
                    format!("{row} {later} | - | - |")
                } else if l.starts_with(&coverage) {
                    format!("{coverage}: {later}.")
                } else if let Some(verdict) = l.strip_prefix("- Result: ").filter(|v| in_header && !v.starts_with("**SUPERSEDED**")) {
                    format!("- Result: **SUPERSEDED** (the gate said {verdict}; a later `cargo xtask remote` run replaced the {} section, so this report no longer holds one gate run's verdict: run the gate again)", kind.os())
                } else {
                    l.to_string()
                }
            })
            .collect();
        text = lines.join("\n") + "\n";
    }
    if !text.ends_with("\n\n") {
        text.push('\n');
    }
    text.push_str(section);
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_mac_gets_the_fonts_below_its_own_home_and_nothing_a_shell_would_run() {
        let words = mac_fonts(".cargo/git/checkouts/craft-fonts-1/2");
        assert!(
            words.contains("\"$HOME/.cargo/git/checkouts/craft-fonts-1/2\"") && words.contains("CRAFT_FONTS_REQUIRED=1") && words.ends_with("&& "),
            "{words}"
        );
        assert!(!words.contains('\''), "it goes in single quotes: {words}");
        for no in ["", "a b", "a;b", "$(b)", "a'b"] {
            assert_eq!(mac_fonts(no), "", "{no}");
        }
    }

    #[test]
    fn arguments_name_one_box_and_maybe_durability() {
        assert_eq!(parse_args(&["win"]), Ok((BoxKind::Win, false)));
        assert_eq!(parse_args(&["--durability", "mac"]), Ok((BoxKind::Mac, true)));
        for bad in [&[][..], &["linux"], &["win", "mac"], &["win", "--durability", "--durability"], &["win", "--remote"]] {
            assert!(parse_args(bad).is_err(), "{bad:?}");
        }
    }

    fn sample(status: Status) -> RemoteRun {
        RemoteRun {
            status,
            os: Some("Microsoft Windows [Version 10.0.26200]".into()),
            tests: Some(Tally { binaries: 3, passed: 10, failed: 1, ignored: 0 }),
            failures: vec!["deps/it-2: x::bad".into()],
            wall: Duration::from_secs(5),
            ..RemoteRun::new(BoxKind::Win, false, &"a".repeat(40))
        }
    }

    #[test]
    fn a_box_that_did_not_answer_is_skipped_and_never_reads_as_a_pass() {
        let mut run = sample(Status::Skipped("not on network".into()));
        run.tests = None;
        run.failures.clear();
        let s = section(&run);
        assert!(s.contains("skipped (not on network)"), "{s}");
        assert!(!s.contains("PASS") && !s.contains("passed"), "{s}");
    }

    #[test]
    fn a_failed_run_lists_its_failures_and_counts() {
        let s = section(&sample(Status::Failed("1 failed".into())));
        assert!(s.contains("**FAIL**") && !s.contains("**PASS**"), "{s}");
        assert!(s.contains("x::bad") && s.contains("10 passed") && s.contains("10.0.26200"), "{s}");
    }

    #[test]
    fn a_section_replaces_its_box_only_and_a_stale_report_is_dropped() {
        let commit = "b".repeat(40);
        let win = |word: &str| format!("{}\n\n- Result: {word}\n", heading(BoxKind::Win));
        let mac = format!("{}\n\n- Result: mac\n", heading(BoxKind::Mac));
        let gate_report = format!("# Local gate report\n\n- Commit: `{commit}`\n\n## Steps\n\nrows\n");
        let once = merge_section(&gate_report, &commit, BoxKind::Win, &win("first"));
        let twice = merge_section(&merge_section(&once, &commit, BoxKind::Mac, &mac), &commit, BoxKind::Win, &win("second"));
        assert!(twice.contains("rows") && twice.contains("- Result: mac") && twice.contains("- Result: second"), "{twice}");
        assert!(!twice.contains("first"), "{twice}");
        assert_eq!(twice.matches(&heading(BoxKind::Win)).count(), 1, "{twice}");

        let other = merge_section(&twice, &"c".repeat(40), BoxKind::Win, &win("new"));
        assert!(!other.contains("rows") && !other.contains("- Result: mac") && other.contains("- Result: new"), "{other}");
    }

    /// A gate report of `commit` in which `gate --remote` passed both boxes.
    fn passing_gate_report(commit: &str) -> String {
        let mut r = format!(
            "# Local gate report\n\n- Result: **PASS**\n- Commit: `{commit}` on `b`, tree clean\n\n## Steps\n\n| Step | Result | Time | Command |\n|---|---|---|---|\n"
        );
        for kind in BoxKind::ALL {
            r.push_str(&format!("| {} | pass (402 passed) | 70.0 s | `{}` |\n", step_name(kind), command_label(kind, false)));
        }
        r.push_str("\n## Coverage\n\n");
        for kind in BoxKind::ALL {
            r.push_str(&format!("- {}: passed (402 passed).\n", coverage_label(kind)));
        }
        for kind in BoxKind::ALL {
            let mut run = sample(Status::Passed);
            run.kind = kind;
            run.commit = commit.into();
            r.push('\n');
            r.push_str(&section(&run));
        }
        r
    }

    #[test]
    fn a_later_run_on_one_box_retracts_the_gates_pass_for_that_box_only() {
        let commit = "d".repeat(40);
        for status in [Status::Failed("1 failed".into()), Status::Skipped("not on network".into())] {
            let mut run = sample(status);
            run.commit = commit.clone();
            let text = merge_section(&passing_gate_report(&commit), &commit, BoxKind::Win, &section(&run));
            let verdict = text.lines().find(|l| l.starts_with("- Result: ")).unwrap();
            assert!(verdict.starts_with("- Result: **SUPERSEDED**"), "the gate's verdict stands beside a later result:\n{text}");
            let mac = &text[text.find(&heading(BoxKind::Mac)).unwrap()..];
            assert!(mac.contains("- Result: **PASS**"), "the other box's section is unchanged:\n{text}");
            let win_row = text.lines().find(|l| l.starts_with(&format!("| {} |", step_name(BoxKind::Win)))).unwrap();
            let mac_row = text.lines().find(|l| l.starts_with(&format!("| {} |", step_name(BoxKind::Mac)))).unwrap();
            assert!(!win_row.contains("pass") && win_row.contains("superseded"), "{win_row}");
            assert!(mac_row.contains("pass"), "the other box's row is unchanged: {mac_row}");
            let win_cov = text.lines().find(|l| l.starts_with(&format!("- {}", coverage_label(BoxKind::Win)))).unwrap();
            assert!(!win_cov.contains("passed"), "{win_cov}");
            assert_eq!(text.matches(&heading(BoxKind::Win)).count(), 1, "{text}");
        }
    }

    #[test]
    fn a_gate_that_did_not_run_the_box_keeps_its_verdict() {
        let commit = "e".repeat(40);
        let gate = format!("# Local gate report\n\n- Result: **PASS**\n- Commit: `{commit}`\n\n## Steps\n\n| test | pass | 1.0 s | `cargo test` |\n");
        let mut run = sample(Status::Failed("1 failed".into()));
        run.commit = commit.clone();
        let text = merge_section(&gate, &commit, BoxKind::Win, &section(&run));
        assert!(text.contains("- Result: **PASS**") && text.contains("**FAIL**"), "{text}");
    }

    #[test]
    fn the_windows_supervisor_quotes_paths_with_spaces_parentheses_and_quotes() {
        let b = WinBinary {
            label: "fantasymapcraft-base lib".into(),
            exe: win_path(Path::new("/home/a b/Fantasy (Map)/it's/target/t-1.exe")).unwrap(),
            dir: win_path(Path::new("/home/a b/Fantasy (Map)/it's/crates/base")).unwrap(),
        };
        let script = win_script(&[(&b, vec!["--exact".into(), "x::y".into()])], &[("FMC_KILL_SEEDS", "1000")], TESTS, false);
        assert!(script.contains(r"'\home\a b\Fantasy (Map)\it''s\target\t-1.exe'"), "{script}");
        assert!(script.contains(r"'\home\a b\Fantasy (Map)\it''s\crates\base'"), "{script}");
        assert!(script.contains("@('--exact', 'x::y')"), "{script}");
        assert!(script.contains("$env:FMC_KILL_SEEDS = '1000'"), "{script}");
        // The mapping is released in a `finally`, after every binary, whatever happened.
        let finally = script.find("} finally {").unwrap();
        assert!(script.rfind("Run-Binary '").unwrap() < finally && script[finally..].contains("/d"), "{script}");
    }

    #[test]
    fn a_timed_out_run_fails_with_the_counts_it_had() {
        let out = testrun::Captured {
            success: false,
            timed_out: false,
            cancelled: false,
            output: "     Running a\ntest result: ok. 7 passed; 0 failed; 0 ignored\n     Running b\nfmc: b timed out after 1200 s\n".into(),
        };
        let mut run = sample(Status::Passed);
        run.tests = None;
        let e = record(&mut run, &out, TESTS, Path::new("log")).unwrap_err();
        assert!(e.contains("timed out") && e.contains("7 passed"), "{e}");
        assert!(run.tests.is_some_and(|t| t.passed == 7));
        let killed_here = testrun::Captured { success: false, timed_out: true, cancelled: false, output: String::new() };
        assert!(record(&mut run, &killed_here, TESTS, Path::new("log")).unwrap_err().contains("timed out"));
    }

    #[test]
    fn a_binarys_cut_off_is_reported_as_the_box_said_and_the_supervisor_names_the_run_budget() {
        let overall = TESTS.remote.as_secs();
        let label = "fantasymapcraft-engine memory";
        let own = TESTS.of(label).as_secs();
        let captured = |output: String| testrun::Captured { success: false, timed_out: false, cancelled: false, output };
        let mut run = sample(Status::Passed);

        // A run-budget cut-off fails the run, and its line is reported ahead of the binaries after it.
        let by_run = format!(
            "     Running a\ntest result: ok. 3 passed; 0 failed; 0 ignored\n     Running {label}\n\
             fmc: {label} was stopped after 600 s when the run's {overall} s ran out (its own limit is {own} s)\n\
             Running later\nfmc: later timed out: the run's {overall} s were used up before it started\n"
        );
        let err = record(&mut run, &captured(by_run.clone()), TESTS, Path::new("log")).unwrap_err();
        let line = by_run.lines().find(|l| l.contains("was stopped")).unwrap().trim_start_matches("fmc: ");
        assert!(err.starts_with(line) && !err.contains("later"), "{err}");

        // The box's own-limit line is kept, even one short of the binary's own limit: the host does
        // not guess which limit stopped it.
        let own_line = format!("{label} timed out after {} s", own - 1);
        let err = record(&mut run, &captured(format!("     Running {label}\nfmc: {own_line}\n")), TESTS, Path::new("log")).unwrap_err();
        assert!(err.starts_with(&own_line), "{err}");

        // The supervisor decides by the limit it set and the binary's own, as printed (whole seconds),
        // and only that branch names the run's budget. No PowerShell runs here, so this pins the
        // exact comparison and branch rather than executing them.
        let b = WinBinary { label: label.into(), exe: r"\t\memory.exe".into(), dir: r"\t".into() };
        let script = win_script(&[(&b, vec!["--exact".into()])], &[], TESTS, false);
        assert!(script.contains("$limit = [Math]::Min($own, $left)"), "{script}");
        assert!(script.contains("ByRun = ([int]$limit -lt [int]$own)"), "{script}");
        assert!(
            script.contains(
                "if ($b.ByRun) {\n            Say \"fmc: $($b.Label) was stopped after $([int]$b.Limit) s when the run's $overall s ran out (its own limit is $($b.Own) s)\"\n        } else {\n            Say \"fmc: $($b.Label) timed out after $([int]$b.Limit) s\""
            ),
            "{script}"
        );
    }

    #[test]
    fn the_mac_skips_each_listed_gpu_test_by_its_last_component_and_lists_it_unpassed() {
        let groups = vec![
            ("deps/gpu-it".to_string(), vec!["compositor::gpu_static_runs".to_string(), "gpu::reads_config".to_string()]),
            ("deps/testkit-it".to_string(), vec!["parity::gpu_parity_wet_stroke".to_string(), "parity::cie_delta".to_string()]),
            ("deps/brush-lib".to_string(), vec!["chain::grows".to_string()]),
        ];
        let skips = gpu_skips(&groups);
        let named: Vec<(&str, &str)> = skips.iter().map(|(b, t, _)| (b.as_str(), t.as_str())).collect();
        assert_eq!(named, [("deps/gpu-it", "compositor::gpu_static_runs"), ("deps/testkit-it", "parity::gpu_parity_wet_stroke")]);
        let mut run = sample(Status::Passed);
        run.kind = BoxKind::Mac;
        run.skips = skips.clone();
        let text = section(&run);
        assert!(text.contains("not counted as passed") && named.iter().all(|(_, t)| text.contains(t)), "{text}");
        assert!(text.contains("1 in `deps/gpu-it`") && text.contains("1 in `deps/testkit-it`"), "{text}");
    }

    #[test]
    fn only_stale_or_commit_named_folders_are_cleaned_up_on_the_box() {
        let now = 1_800_000_000;
        let fresh = format!("r{}-0123456789ab-42", now - 60);
        let stale = format!("r{}-0123456789ab-43", now - WIN_STALE.as_secs() - 60);
        let listing = format!("0123456789ab\r\ntrial\r\nABCDEF012345.tgz\r\n0123456789abc\r\n{fresh}\r\n{fresh}.tgz\r\n{stale}\r\n{stale}.tgz\r\nr1-xyz-1\r\n");
        let (dirs, files) = stale_entries(&listing, now);
        assert_eq!(dirs, ["0123456789ab".to_string(), stale.clone()]);
        assert_eq!(files, ["ABCDEF012345.tgz".to_string(), format!("{stale}.tgz")]);
    }

    /// A job in a folder of its own, within `bounds`, whose `ssh` is a stand-in that stalls on the
    /// calls whose arguments hold `stall_on` (all, when it is empty) and answers the others at once.
    #[cfg(unix)]
    fn stand_in_job(name: &str, stall_on: &str, bounds: Bounds) -> Job {
        // A stalling call writes its pid (the `sleep` it becomes) first, so a test can wait for it and
        // check that it was killed.
        stand_in(name, bounds, |d| format!("*'{stall_on}'*) {} ;;", stall_as(d, "pid")))
    }

    /// The arm of a stand-in that writes its pid to `<dir>/<name>` and stalls.
    #[cfg(unix)]
    fn stall_as(dir: &str, name: &str) -> String {
        format!("echo $$ > '{dir}/{name}.tmp' && mv '{dir}/{name}.tmp' '{dir}/{name}'; echo connected; exec sleep 600")
    }

    /// A job in a folder of its own, within `bounds`, whose `ssh` and `scp` are a stand-in shell
    /// script: `arms(dir)` gives the arms of a `case "$*"` over its arguments, and any other call
    /// answers at once.
    #[cfg(unix)]
    fn stand_in(name: &str, bounds: Bounds, arms: impl Fn(&str) -> String) -> Job {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("xtask-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("stand-in-ssh");
        let arms = arms(&dir.display().to_string());
        let script = format!("#!/bin/sh\n[ \"$1\" = probe ] && exit 0\ncase \"$*\" in\n{arms}\nesac\nexit 0\n");
        std::fs::write(&path, script).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        // A process another test thread forks while the file is open for writing keeps it busy
        // ("text file busy") until it execs: wait until the script runs.
        let runs = (0..200).any(|_| {
            let ok = Command::new(&path).arg("probe").status().is_ok_and(|s| s.success());
            if !ok {
                std::thread::sleep(Duration::from_millis(10));
            }
            ok
        });
        assert!(runs, "the stand-in ssh {} can't be run (is the temporary folder mounted noexec?)", path.display());
        Job {
            kind: BoxKind::Mac,
            uploads: None,
            durability: false,
            commit: "a".repeat(40),
            run_id: "r1-0123456789ab-1".into(),
            dir,
            cancel: Arc::new(AtomicBool::new(false)),
            scp: path.clone().into_os_string(),
            ssh: path.into_os_string(),
            bounds,
        }
    }

    /// The pid a stalling call of the stand-in wrote, once it has, within 20 s.
    #[cfg(unix)]
    fn stalled_pid(job: &Job) -> String {
        stalled(job, "pid")
    }

    /// The pid a stalling call wrote to `name` in the job's folder ([`stall_as`]), once it has.
    #[cfg(unix)]
    fn stalled(job: &Job, name: &str) -> String {
        let path = job.dir.join(name);
        for _ in 0..400 {
            if let Ok(pid) = std::fs::read_to_string(&path) {
                return pid.trim().to_string();
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        panic!("the stand-in ssh never started its stalling call (no {name} file in {} after 20 s)", job.dir.display());
    }

    #[cfg(unix)]
    fn alive(pid: &str) -> bool {
        Command::new("kill").args(["-0", pid]).stderr(Stdio::null()).status().is_ok_and(|s| s.success())
    }

    #[cfg(unix)]
    const SHORT: Bounds = Bounds {
        quick: Duration::from_millis(500),
        upload: Duration::from_millis(500),
        cleanup: Duration::from_millis(500),
        heartbeat: Duration::from_millis(50),
    };

    #[cfg(unix)]
    #[test]
    fn a_box_past_its_deadline_is_cancelled_mid_command_and_its_process_ends() {
        let job = stand_in_job("cancel", "", BOUNDS);
        let (flag, dir) = (job.cancel.clone(), job.dir.clone());
        let returned = Arc::new(AtomicBool::new(false));
        let ended = returned.clone();
        // Cancels once the stand-in has stalled, or after 10 s; stops waiting once the call returned.
        let canceller = std::thread::spawn(move || {
            let until = Instant::now() + Duration::from_secs(10);
            while !dir.join("pid").exists() && !ended.load(Ordering::Relaxed) && Instant::now() < until {
                std::thread::sleep(Duration::from_millis(20));
            }
            flag.store(true, Ordering::Relaxed);
        });
        let result = job.ssh("exit 0");
        returned.store(true, Ordering::Relaxed);
        canceller.join().unwrap();
        let e = result.unwrap_err();
        assert!(e.contains("cancelled"), "the stand-in ssh did not start and stall, so nothing was cancelled: {e}");
        let pid = stalled_pid(&job);
        assert!(!alive(&pid), "the cancelled command's process {pid} is still running");
        assert!(job.check().is_err() && job.sleep(Duration::from_secs(30)).is_err(), "a cancelled job runs nothing more");
        let _ = std::fs::remove_dir_all(&job.dir);
    }

    #[cfg(unix)]
    #[test]
    fn a_connection_that_stalls_after_connecting_is_given_up_and_cleanup_still_runs_after_a_cancel() {
        let job = stand_in_job("stall", "", SHORT);
        let e = job.ssh("exit 0").unwrap_err();
        assert!(e.contains("timed out"), "{e}");
        let pid = stalled_pid(&job);
        assert!(!alive(&pid), "the timed-out command's process {pid} is still running");
        std::fs::remove_file(job.dir.join("pid")).unwrap();

        job.cancel.store(true, Ordering::Relaxed);
        assert!(job.ssh("exit 0").unwrap_err().contains("cancelled"), "nothing new starts after a cancel");
        assert!(!job.dir.join("pid").exists(), "a command started after the cancel");
        // Cleanup runs after the cancel, on its own limit: it is tried, and given up.
        let e = job.cleanup("rmdir x").unwrap_err();
        assert!(e.contains("timed out"), "{e}");
        let pid = stalled_pid(&job);
        assert!(!alive(&pid), "the cleanup's process {pid} is still running");
        let _ = std::fs::remove_dir_all(&job.dir);
    }

    #[cfg(unix)]
    #[test]
    fn dropping_the_mac_lock_stops_a_stalled_heartbeat_at_once() {
        // The heartbeat stalls; the release answers. A beat left to its own limit would hold the drop
        // for 5 s; stopped, the drop takes well under the 2 s allowed.
        let bounds = Bounds { cleanup: Duration::from_secs(5), heartbeat: Duration::from_millis(50), ..SHORT };
        let job = stand_in_job("lock", "touch .lock/beat", bounds);
        let lock = MacLock::held(&job, job.run_id.clone());
        let pid = stalled_pid(&job);
        assert!(alive(&pid), "the heartbeat is under way");
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            drop(lock);
            let _ = tx.send(());
        });
        assert!(rx.recv_timeout(Duration::from_secs(2)).is_ok(), "dropping the lock waited for a stalled heartbeat");
        assert!(!alive(&pid), "the stalled heartbeat's process {pid} is still running");
        let _ = std::fs::remove_dir_all(&job.dir);
    }

    /// What the Windows stand-in's calls print: a listing of two binaries, each with a durability
    /// test, and libtest's summaries.
    #[cfg(unix)]
    const WIN_LISTING: &str = "     Running journal it\nkill::kill_test: test\nbooks::plain: test\n     Running engine it\ndurability::invariant_a: test\n";
    #[cfg(unix)]
    fn passed(label: &str) -> String {
        format!("     Running {label}\n\ntest result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s\n")
    }
    #[cfg(unix)]
    fn failed(label: &str) -> String {
        format!(
            "     Running {label}\n\nfailures:\n    x::bad\n\ntest result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s\n"
        )
    }

    /// A Windows job with `--durability` whose stand-in box answers the tests' supervisor with
    /// `tests` and the durability supervisor with `durability` (each a shell command, given the job's
    /// folder), after each has marked that it started and waited up to 10 s for the other to start:
    /// two runs one after the other never meet, and each then says so and fails.
    #[cfg(unix)]
    fn win_stand_in(name: &str, tests: impl Fn(&str) -> String, durability: impl Fn(&str) -> String) -> Job {
        let meet = |d: &str, me: &str, other: &str| {
            format!(
                "touch '{d}/{me}.started'; i=0; while [ ! -e '{d}/{other}.started' ] && [ $i -lt 200 ]; do sleep 0.05; i=$((i+1)); done; \
                 [ -e '{d}/{other}.started' ] || {{ echo 'fmc: {me} ran alone: the other run had not started'; exit 1; }}"
            )
        };
        let listing = WIN_LISTING.replace('\n', "\\n");
        let mut job = stand_in(name, SHORT, |d| {
            format!(
                "*powershell*durability.ps1*) {}; {} ;;\n*powershell*list.ps1*) printf '{listing}' ;;\n*powershell*run.ps1*) {}; {} ;;",
                meet(d, "durability", "tests"),
                durability(d),
                meet(d, "tests", "durability"),
                tests(d)
            )
        });
        job.kind = BoxKind::Win;
        job.durability = true;
        job
    }

    #[cfg(unix)]
    fn win_binaries() -> Vec<WinBinary> {
        ["journal it", "engine it"].map(|l| WinBinary { label: l.into(), exe: format!(r"\t\{l}.exe"), dir: r"\t".into() }).into()
    }

    /// Runs `job`'s tests and durability tests as the real run does after the upload.
    #[cfg(unix)]
    fn win_run(job: &Job) -> (RemoteRun, Result<(), String>) {
        let mut run = RemoteRun::new(BoxKind::Win, true, &job.commit);
        let result = win_runs(job, &mut run, &win_binaries());
        (run, result)
    }

    #[cfg(unix)]
    #[test]
    fn the_windows_tests_and_durability_tests_start_together_and_both_are_awaited() {
        let both = format!("printf '{}{}'", passed("journal it").replace('\n', "\\n"), passed("engine it").replace('\n', "\\n"));
        let job = win_stand_in("win-at-once", |_| both.clone(), |_| both.clone());
        let (run, result) = win_run(&job);
        assert_eq!(result, Ok(()), "{run:?}");
        assert!(run.tests.is_some_and(|t| t.passed == 2), "the tests' result was not awaited: {run:?}");
        assert!(matches!(run.durability_tests, Some((2, Some(t))) if t.passed == 2), "the durability tests' result was not awaited: {run:?}");
        let a = run.at_once.expect("the run says the two ran at once");
        assert!(a.tests <= a.both && a.durability <= a.both, "{a:?}");
        assert!(section(&run).contains("ran at the same time"), "{}", section(&run));
        let _ = std::fs::remove_dir_all(&job.dir);
    }

    #[cfg(unix)]
    #[test]
    fn a_failure_or_timeout_in_either_windows_run_fails_the_run_and_the_other_still_reports() {
        let ok = format!("printf '{}{}'", passed("journal it").replace('\n', "\\n"), passed("engine it").replace('\n', "\\n"));
        let bad = format!("printf '{}{}'; exit 1", passed("journal it").replace('\n', "\\n"), failed("engine it").replace('\n', "\\n"));
        // The box's supervisor ran out of time on a binary: its line, no summary, a failed exit.
        let late = format!("printf '{}     Running engine it\\nfmc: engine it timed out after 5400 s\\n'; exit 1", passed("journal it").replace('\n', "\\n"));
        for (case, tests, durability, tests_ok, says) in [
            ("tests fail", &bad, &ok, false, "1 failed"),
            ("durability fails", &ok, &bad, true, "1 failed"),
            ("durability times out", &ok, &late, true, "timed out"),
            ("tests time out", &late, &ok, false, "timed out"),
        ] {
            let job = win_stand_in("win-fail", |_| tests.clone(), |_| durability.clone());
            let (run, result) = win_run(&job);
            let e = result.expect_err(case);
            assert!(e.contains(says), "{case}: {e}");
            // The run that passed was awaited and counted all the same.
            if tests_ok {
                assert!(run.tests.is_some_and(|t| t.passed == 2 && t.failed == 0), "{case}: {run:?}");
            } else {
                assert!(matches!(run.durability_tests, Some((2, Some(t))) if t.passed == 2), "{case}: {run:?}");
            }
            let _ = std::fs::remove_dir_all(&job.dir);
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_cancel_stops_both_windows_runs() {
        // Both supervisors stall once they have met.
        let job = win_stand_in("win-cancel", |d| stall_as(d, "tests.pid"), |d| stall_as(d, "durability.pid"));
        let (flag, dir) = (job.cancel.clone(), job.dir.clone());
        let canceller = std::thread::spawn(move || {
            let until = Instant::now() + Duration::from_secs(20);
            while !(dir.join("tests.pid").exists() && dir.join("durability.pid").exists()) && Instant::now() < until {
                std::thread::sleep(Duration::from_millis(20));
            }
            flag.store(true, Ordering::Relaxed);
        });
        let (_, result) = win_run(&job);
        canceller.join().unwrap();
        let e = result.unwrap_err();
        assert!(e.matches("cancelled").count() >= 2, "both runs end cancelled: {e}");
        for name in ["tests.pid", "durability.pid"] {
            let pid = stalled(&job, name);
            assert!(!alive(&pid), "the cancelled run's process {pid} ({name}) is still running");
        }
        let _ = std::fs::remove_dir_all(&job.dir);
    }

    #[cfg(unix)]
    fn mac_stand_in(name: &str, tests: impl Fn(&str) -> String, durability: impl Fn(&str) -> String) -> Job {
        // Reuse the rendezvous transport: it refuses sequential execution.
        let mut job = win_stand_in(name, tests, durability);
        job.kind = BoxKind::Mac;
        job
    }

    #[cfg(unix)]
    fn mac_run(job: &Job) -> (RemoteRun, Result<(), String>) {
        let mut run = RemoteRun::new(BoxKind::Mac, true, &job.commit);
        let result = mac_runs(job, &mut run, "powershell run.ps1", Some((2, "powershell durability.ps1".into())));
        (run, result)
    }

    #[cfg(unix)]
    #[test]
    fn the_mac_tests_and_durability_tests_start_together_and_both_are_awaited() {
        let both = format!("printf '{}{}'", passed("journal it").replace('\n', "\\n"), passed("engine it").replace('\n', "\\n"));
        let job = mac_stand_in("mac-at-once", |_| both.clone(), |_| both.clone());
        let (run, result) = mac_run(&job);
        assert_eq!(result, Ok(()), "{run:?}");
        assert!(run.tests.is_some_and(|t| t.passed == 2), "the tests' result was not awaited: {run:?}");
        assert!(matches!(run.durability_tests, Some((2, Some(t))) if t.passed == 2), "the durability tests' result was not awaited: {run:?}");
        let a = run.at_once.expect("the run says the two ran at once");
        assert!(a.tests <= a.both && a.durability <= a.both, "{a:?}");
        assert!(section(&run).contains("ran at the same time"), "{}", section(&run));
        let _ = std::fs::remove_dir_all(&job.dir);
    }

    #[cfg(unix)]
    #[test]
    fn a_failure_or_timeout_in_either_mac_run_fails_the_run_and_the_other_still_reports() {
        let ok = format!("printf '{}{}'", passed("journal it").replace('\n', "\\n"), passed("engine it").replace('\n', "\\n"));
        let bad = format!("printf '{}{}'; exit 1", passed("journal it").replace('\n', "\\n"), failed("engine it").replace('\n', "\\n"));
        // The box's supervisor ran out of time on a binary: its line, no summary, a failed exit.
        let late = format!("printf '{}     Running engine it\\nfmc: engine it timed out after 5400 s\\n'; exit 1", passed("journal it").replace('\n', "\\n"));
        for (case, tests, durability, tests_ok, says) in [
            ("tests fail", &bad, &ok, false, "1 failed"),
            ("durability fails", &ok, &bad, true, "1 failed"),
            ("durability times out", &ok, &late, true, "timed out"),
            ("tests time out", &late, &ok, false, "timed out"),
        ] {
            let job = mac_stand_in("mac-fail", |_| tests.clone(), |_| durability.clone());
            let (run, result) = mac_run(&job);
            let e = result.expect_err(case);
            assert!(e.contains(says), "{case}: {e}");
            // The run that passed was awaited and counted all the same.
            if tests_ok {
                assert!(run.tests.is_some_and(|t| t.passed == 2 && t.failed == 0), "{case}: {run:?}");
            } else {
                assert!(matches!(run.durability_tests, Some((2, Some(t))) if t.passed == 2), "{case}: {run:?}");
            }
            let _ = std::fs::remove_dir_all(&job.dir);
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_cancel_stops_both_mac_runs() {
        // Both supervisors stall once they have met.
        let job = mac_stand_in("mac-cancel", |d| stall_as(d, "tests.pid"), |d| stall_as(d, "durability.pid"));
        let (flag, dir) = (job.cancel.clone(), job.dir.clone());
        let canceller = std::thread::spawn(move || {
            let until = Instant::now() + Duration::from_secs(20);
            while !(dir.join("tests.pid").exists() && dir.join("durability.pid").exists()) && Instant::now() < until {
                std::thread::sleep(Duration::from_millis(20));
            }
            flag.store(true, Ordering::Relaxed);
        });
        let (_, result) = mac_run(&job);
        canceller.join().unwrap();
        let e = result.unwrap_err();
        assert!(e.matches("cancelled").count() >= 2, "both runs end cancelled: {e}");
        for name in ["tests.pid", "durability.pid"] {
            let pid = stalled(&job, name);
            assert!(!alive(&pid), "the cancelled run's process {pid} ({name}) is still running");
        }
        let _ = std::fs::remove_dir_all(&job.dir);
    }

    #[test]
    fn the_durability_supervisor_starts_its_binaries_before_it_waits_for_any() {
        let b = |l: &str| WinBinary { label: l.into(), exe: format!(r"\t\{l}.exe"), dir: r"\t".into() };
        let (journal, engine) = (b("journal"), b("engine"));
        let runs = [(&journal, vec!["--exact".to_string()]), (&engine, vec!["--exact".to_string()])];
        let at_once = win_script(&runs, DURABILITY_ENV, DURABILITY, true);
        assert!(at_once.contains("$psi.Arguments = '/d /v:off /s /c"), "{at_once}");
        let wait = at_once.find("        Wait-AtOnce").expect("the binaries are awaited");
        assert!(at_once.matches("        Start-AtOnce '").count() == 2 && at_once.rfind("        Start-AtOnce '").unwrap() < wait, "{at_once}");
        assert!(!at_once.contains("        Run-Binary '"), "{at_once}");
        let one_by_one = win_script(&runs, &[], TESTS, false);
        assert!(one_by_one.matches("        Run-Binary '").count() == 2 && !one_by_one.contains("        Wait-AtOnce"), "{one_by_one}");
    }

    #[test]
    fn long_windows_durability_selections_are_split_without_losing_or_repeating_tests() {
        let binary = WinBinary { label: "engine it".into(), exe: format!(r"\{}\engine.exe", "long-path".repeat(40)), dir: r"\t".into() };
        let tests: Vec<String> = (0..300).map(|n| format!("durability::{}::test_{n}", "long_module_name".repeat(4))).collect();
        let chunks = win_durability_chunks(&binary, &tests).unwrap();
        assert!(chunks.len() > 1);
        for chunk in &chunks {
            assert_eq!(&chunk[..2], ["--exact", "--nocapture"]);
            assert!(2048 + binary.exe.len() + chunk.join(" ").len() <= WIN_CMD_BUDGET);
            assert!(chunk.len() > 2);
        }
        let selected: Vec<_> = chunks.iter().flat_map(|chunk| &chunk[2..]).collect();
        assert_eq!(selected, tests.iter().collect::<Vec<_>>());
    }

    #[test]
    fn windows_paths_are_rooted_printable_ascii() {
        assert_eq!(win_path(Path::new("/home/a/.wt/x/target/deps/t-1.exe")).as_deref(), Ok(r"\home\a\.wt\x\target\deps\t-1.exe"));
        // `"` and `%` would end the binary's quoted path in `cmd /c` or be expanded there.
        for bad in ["relative/t.exe", "/home/a\u{2019}b/t.exe", "/home/a\tb/t.exe", "/home/a\\b/t.exe", "/home/a\"b/t.exe", "/home/a%x%/t.exe"] {
            assert!(win_path(Path::new(bad)).is_err(), "{bad}");
        }
    }

    #[test]
    fn the_boxs_du_and_df_answers_read_as_sizes_and_anything_else_as_unknown() {
        let ok = |s: &str| Ok::<String, String>(s.to_string());
        assert_eq!(du_kb(&ok("6543210\tsrc/target\n")), Ok(6543210));
        assert_eq!(du_kb(&ok("0\n")), Ok(0), "no target/ reads as empty");
        // Errors before the total (from `2>&1`) leave the total readable.
        assert_eq!(du_kb(&ok("du: src/target/x: Permission denied\n123\tsrc/target\n")), Ok(123));
        let df =
            "Filesystem   1024-blocks      Used Available Capacity  Mounted on\n/dev/disk3s5   482797652 312345678 150000000    68%    /System/Volumes/Data\n";
        assert_eq!(df_free_kb(&ok(df)), Ok(150000000));
        // BSD `df -k` without `-P` adds inode columns; names may hold spaces.
        let wide = "Filesystem 1024-blocks Used Available Capacity iused ifree %iused Mounted on\nmap auto home 100 40 60 40% 7 9 44% /Volumes/My Disk\n";
        assert_eq!(df_free_kb(&ok(wide)), Ok(60));
        for junk in ["", "\n\n", "du: src/target: No such file or directory", "12abc\tsrc/target", "-5\tsrc/target"] {
            assert!(du_kb(&ok(junk)).is_err(), "du {junk:?}");
        }
        for junk in ["", "df: .: No such file or directory", "Filesystem 1024-blocks Used Available Capacity Mounted on\n", "/dev/x 10 20 abc 5% /"] {
            assert!(df_free_kb(&ok(junk)).is_err(), "df {junk:?}");
        }
        let failed = Err::<String, String>("ssh fmc-mac: exit status: 255 Connection refused".into());
        for e in [du_kb(&failed), df_free_kb(&failed)] {
            assert!(e.is_err_and(|e| e.contains("Connection refused")), "a failed command keeps its reason");
        }
    }

    #[test]
    fn target_is_removed_only_over_the_cap_and_an_unknown_size_keeps_it_and_says_so() {
        assert!(matches!(target_plan(Ok(MAC_TARGET_CAP_KB + 1)), TargetPlan::Remove(_)));
        assert!(matches!(target_plan(Ok(MAC_TARGET_CAP_KB)), TargetPlan::Keep(_)));
        assert!(matches!(target_plan(Ok(0)), TargetPlan::Keep(_)));
        let unknown = target_plan(du_kb(&Ok("garbage".into())));
        assert!(matches!(unknown, TargetPlan::Unmeasured(_)), "{unknown:?}");
        let note = target_note(&unknown, None);
        assert!(note.contains("could not be measured") && note.contains("garbage"), "{note}");
        // A removal that failed is said, not reported as done.
        let failed = target_note(&TargetPlan::Remove(MAC_TARGET_CAP_KB + 1), Some(Err("rm: busy".into())));
        assert!(failed.contains("rm: busy") && !failed.contains("removed before"), "{failed}");
        // Free disk below the floor warns; above it, or unmeasured, it does not.
        assert!(disk_line(Ok(MAC_FREE_FLOOR_KB - 1), Ok(0)).contains("warning"));
        assert!(!disk_line(Ok(MAC_FREE_FLOOR_KB), Ok(0)).contains("warning"));
        let unmeasured = disk_line(Err("df failed: timed out".into()), Err("du failed: timed out".into()));
        assert!(!unmeasured.contains("warning") && unmeasured.matches("not measured").count() == 2, "{unmeasured}");
    }
}
