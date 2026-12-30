//! `gate [--auto | --durability] [--remote [--sequential]]`: the local merge gate (decision D32), run on a Linux
//! machine in place of GitHub-hosted CI.
//!
//! It runs every step even after one fails, so one run shows everything that is wrong, and writes
//! `target/gate/report.md`: the commit, the toolchains, each step with its result and duration and
//! what ran beside it, every test skipped under Wine and what was not run. It fails when any
//! step that ran failed, except a Wine test step made advisory by the Windows box (D107, below). Each
//! run also has a folder of its own, `target/gate/runs/<run id>/`, for its logs and a copy of its
//! report (the newest [`KEEP_RUNS`] are kept).
//!
//! Every step tests one commit: the gate refuses a dirty tree, and fails when at its end `HEAD` moved
//! or a tracked file was written to, even if the edit was taken back ([`Stamps`]).
//!
//! - Linux: the `ci` checks (including host-only packaging regressions), and xtask's own tests.
//! - Release tests: the few tests whose path only a release build reaches (such as format 0's
//!   refusal), named in [`RELEASE_TESTS`], built with `cargo test --release` (LTO off, 16 codegen
//!   units, debug assertions and overflow checks off: [`RELEASE_ENV`], checked against cargo's
//!   report) and run by name; each entry must name exactly one listed test, and an empty list fails.
//! - Windows and macOS: clippy for `x86_64-pc-windows-msvc` and `aarch64-apple-darwin`, with zig as the C compiler of crates that build C
//!   ([`crate::cross`]).
//! - Windows tests: the workspace's tests built for `x86_64-pc-windows-gnullvm`, linked by `zig cc`
//!   (through this xtask, see [`link`]) and run under Wine. No Microsoft CRT or SDK is needed: zig
//!   brings mingw-w64 with the UCRT, which is the C runtime that target expects. A test Wine cannot
//!   run faithfully is skipped by name: every test whose last `::` component starts with `gpu_` (it
//!   needs a GPU adapter; [`is_gpu_test`]), found in each binary's listing, and the few others in
//!   [`WINE_SKIPS`], each with the reason in the report; the tests themselves are unchanged and still
//!   run on Linux. The report counts the skips per binary against the previous gate's report.
//! - `--durability`: the durability tests (selected by [`is_durability_test`]) at the nightly seed
//!   counts, on Linux and under Wine (with `--remote`, under Wine only as the Windows box's stand-in).
//!   Without it they run at their default seeds in the test steps.
//! - `--auto`: the steps are chosen from the diff against `origin/main` ([`crate::select`]): Markdown
//!   only runs the lightweight steps, code the full gate, and a durability path, a shared crate, a
//!   manifest or any unknown path the full gate with `--durability`. A comparison that can't be
//!   trusted fails. Every step selected or omitted is in the report with its reason.
//!
//! - `--remote`: also the tests on the Windows and macOS test boxes that answer (see
//!   [`crate::remote`]), both boxes at once, each with a deadline after which it is cancelled; a
//!   box that does not answer or is cancelled is reported as skipped or failed, never as a pass.
//!   Everything that must be built or packed for them comes before the Linux tests, and the boxes run
//!   beside those and the local steps after them ([`scheduled`]); with `--sequential`, or with too
//!   little memory free ([`resources::room`]), after all local steps.
//!   The Wine test steps (tests and durability tests) then wait for the Windows box's result and run
//!   only as its stand-in (decision D119, [`wine_fallback`]): when the box passed at the run's commit
//!   (with its durability tests, when the run has them) they are reported skipped ("the Windows box
//!   passed", never a pass); when it was skipped, cancelled, failed, did not answer, or lacked the
//!   durability tests, they run after it and block. The Wine toolchain and skip steps still run before
//!   the boxes: the skip step does the gnullvm cross-build, which the Windows box needs anyway (it
//!   uploads those executables), and checks `WINE_SKIPS` against their listing. Should Wine fail
//!   after a box that passed, the failure is advisory (D107, [`verdict`]).
//!
//! Without `--remote`, macOS tests cannot run here, and Wine runs on Linux file systems, not NTFS:
//! the report says so.

pub(crate) mod resources;

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::{OsStr, OsString};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use craft_xtask::runner;

use crate::cross::{self, CTools, Zig};
use crate::metadata::{self, array, str_of};
use crate::select::{self, Class, Selection};
use crate::{Check, assets, remote, testrun};

/// The Rust target the Wine steps (and the Windows test box) build: mingw-w64 with the UCRT and LLVM's libunwind, as zig provides.
pub const WINE_TARGET: &str = "x86_64-pc-windows-gnullvm";
/// The same target as `zig cc` names it.
const ZIG_TARGET: &str = "x86_64-windows-gnu";
/// Cross-clippy targets: the two other desktop systems' standard libraries.
pub const CLIPPY_TARGETS: &[(&str, &str)] = &[("windows", "x86_64-pc-windows-msvc"), ("macos", "aarch64-apple-darwin")];

/// Set on cargo for the Wine steps: cargo runs this xtask as the linker, which then hands the link to
/// the `zig` this names (see [`link`]).
pub const LINK_ZIG_ENV: &str = "FMC_GATE_LINK_ZIG";
/// The compiled [`SHIM_C`] object the linker adds to every link.
const LINK_SHIM_ENV: &str = "FMC_GATE_LINK_SHIM";

/// The nightly seed counts and deadline of the durability job (formerly `durability.yml`).
pub const DURABILITY_ENV: &[(&str, &str)] = &[("FMC_KILL_SEEDS", "1000"), ("FMC_KILL_PROCESS_SEEDS", "25"), ("FMC_KILL_TIMEOUT_SECS", "600")];

/// Module names whose tests are durability tests, wherever they sit in a test's path.
const DURABILITY_MODULES: &[&str] = &[
    // sorted
    "durability",
    "kill",
];
/// Test-name prefixes of the durability tests (architecture §10.1 P0b): the kill tests, invariants A-D,
/// the in-doubt outcome and the close barrier. A crate's durability tests reuse these names or live
/// in a `durability` module.
const DURABILITY_NAMES: &[&str] = &[
    // sorted
    "close_barrier",
    "in_doubt_outcome",
    "invariant_",
    "kill_test",
];

/// A test that Wine cannot run faithfully, other than the `gpu_` ones ([`is_gpu_test`]), which are
/// skipped by their name and need no entry. The gate passes it to libtest as `--skip <test> --exact`,
/// checks that it names exactly one test of the workspace, and lists it in the report.
pub struct WineSkip {
    pub package: &'static str,
    /// The test target (`it`), or `lib` for unit tests.
    pub target: &'static str,
    pub test: &'static str,
    pub why: &'static str,
}

pub const WINE_SKIPS: &[WineSkip] = &[
    // sorted
    WineSkip {
        package: "fantasymapcraft-platform",
        target: "it",
        test: "fs::files_are_created_once_appended_to_and_removed",
        why: "Wine keeps a removed file's name listed while a handle to it is open (delete pending), as Windows did \
          before POSIX delete semantics; Windows 10 1903 and later on NTFS remove the name at once, and the test lists \
          the folder while its append handle is still open",
    },
];

/// A test whose path only a release build reaches (debug assertions off): format 0 is refused
/// there, for one. The gate's [`RELEASE_STEP`] builds its binary with `cargo test --release` and runs
/// it by name; [`release_selection`] checks that it names exactly one listed test.
pub struct ReleaseTest {
    pub package: &'static str,
    /// The test target (`it`), or `lib` for unit tests.
    pub target: &'static str,
    pub test: &'static str,
}

/// The release-only tests (#242). Keep it short: each binary it names is built in release.
pub const RELEASE_TESTS: &[ReleaseTest] = &[
    // sorted
    ReleaseTest { package: "fantasymapcraft-engine", target: "memory", test: "a_deep_edit_done_again_after_undo_is_reserved_from_its_checkpoint" },
    ReleaseTest { package: "fantasymapcraft-engine", target: "memory", test: "under_the_default_limits_the_scheduler_runs_a_deep_edit_on_a_250k_coast" },
    ReleaseTest { package: "fantasymapcraft-format", target: "it", test: "bundle::this_build_reads_format_0_only_if_it_is_a_development_build" },
    ReleaseTest { package: "fantasymapcraft-format", target: "it", test: "bundle::this_build_reads_the_former_type_only_if_it_is_a_development_build" },
    ReleaseTest { package: "fantasymapcraft-tools", target: "it", test: "object::an_unattached_session_deletes_in_a_release_build_too" },
    ReleaseTest { package: "fantasymapcraft-ui-egui", target: "it", test: "start::release_builds_say_they_cannot_save" },
];

/// The release profile as [`RELEASE_STEP`] builds it: debug assertions and overflow checks off, set
/// here so an inherited `CARGO_PROFILE_RELEASE_*` cannot turn the release path back into the debug
/// one (the tests' probes read `cfg!(debug_assertions)`); only LTO and the codegen units are the
/// cheaper ones, to keep the step to minutes. Cargo's report of the built test is checked too
/// ([`release_artifact`]).
pub const RELEASE_ENV: &[(&str, &str)] = &[
    ("CARGO_PROFILE_RELEASE_CODEGEN_UNITS", "16"),
    ("CARGO_PROFILE_RELEASE_DEBUG_ASSERTIONS", "false"),
    ("CARGO_PROFILE_RELEASE_LTO", "off"),
    ("CARGO_PROFILE_RELEASE_OVERFLOW_CHECKS", "false"),
];

/// The gate step that runs [`RELEASE_TESTS`].
const RELEASE_STEP: &str = "release tests";

/// Why the `gpu_…` tests are skipped under Wine: they need a GPU adapter, and Wine's would be the
/// host's Vulkan driver behind winevulkan, not a Windows driver, so a pass or failure would say
/// nothing about Windows; they run on Linux against llvmpipe.
const GPU_UNDER_WINE: &str = "needs a GPU adapter; under Wine that is the Linux host's Vulkan driver through winevulkan, not a \
                              Windows driver, so the result says nothing about Windows (the test runs on Linux on llvmpipe)";

/// Additions to the link: symbols that Rust's `x86_64-pc-windows-gnullvm` code expects from the C
/// runtime and that zig's mingw-w64 lacks. LLVM merges `sin` and `cos` of one value into `sincos`;
/// zig's own C library refers to `truncl` and `roundl` without defining them for this target.
const SHIM_C: &str = r#"/* Original code written for FantasyMapCraft (not adapted from any C library); written out by
   `cargo xtask gate` (xtask/src/gate.rs) for every link with zig: the Wine tests and the Windows packages. */
#include <math.h>
void sincos(double x, double *s, double *c) { *s = sin(x); *c = cos(x); }
void sincosf(float x, float *s, float *c) { *s = sinf(x); *c = cosf(x); }
long double truncl(long double x) {
    if (!(__builtin_fabsl(x) < 0x1p63L)) return x;
    return __builtin_copysignl((long double)(long long)x, x);
}
long double roundl(long double x) {
    if (!(__builtin_fabsl(x) < 0x1p63L)) return x;
    long double t = (long double)(long long)x;
    if (__builtin_fabsl(x - t) >= 0.5L) t += x > 0 ? 1.0L : -1.0L;
    return __builtin_copysignl(t, x);
}
"#;

/// The linker mode: cargo runs this xtask as the linker of the Wine steps, with [`LINK_ZIG_ENV`] set.
///
/// rustc calls the linker as it would call a mingw `clang`; `zig cc` takes the same arguments but for
/// three, which [`zig_link_args`] rewrites.
pub fn link(zig: &OsStr) -> ExitCode {
    let shim = std::env::var_os(LINK_SHIM_ENV).unwrap_or_default();
    let args = zig_link_args(std::env::args_os().skip(1), &shim);
    match Command::new(zig).args(["cc", "-target", ZIG_TARGET]).args(&args).status() {
        Ok(s) if s.success() => ExitCode::SUCCESS,
        Ok(s) => ExitCode::from(s.code().and_then(|c| u8::try_from(c).ok()).filter(|&c| c != 0).unwrap_or(1)),
        Err(e) => {
            eprintln!("xtask link: can't run {}: {e}", zig.to_string_lossy());
            ExitCode::FAILURE
        }
    }
}

/// rustc's linker arguments as `zig cc` needs them:
///
/// - `-lmsvcrt` is dropped: on this target it names the UCRT (as in llvm-mingw), which zig links itself.
/// - `-lsynchronization` (`WaitOnAddress` and its kin) becomes the API set zig ships an import library for.
/// - `--unwindlib=libunwind` is dropped, and `-lunwind` added: zig builds LLVM's libunwind on request.
/// - `-lwindows.<version>` (the import libraries `windows-targets` ships, as `libwindows.<version>.a`
///   in a folder it passes with `-L`) is given as that file's path: zig resolves `-l` names in
///   `-Bdynamic` mode to `.dll`s only, and does not find a mingw-style `lib<name>.a` there.
/// - The shim object is added (see [`SHIM_C`]).
pub fn zig_link_args(args: impl IntoIterator<Item = OsString>, shim: &OsStr) -> Vec<OsString> {
    let args: Vec<OsString> = args.into_iter().collect();
    let mut dirs: Vec<PathBuf> = Vec::new();
    let mut next_is_dir = false;
    for a in &args {
        if next_is_dir {
            dirs.push(PathBuf::from(a));
            next_is_dir = false;
        } else if a == "-L" {
            next_is_dir = true;
        } else if let Some(d) = a.to_str().and_then(|s| s.strip_prefix("-L")) {
            dirs.push(PathBuf::from(d));
        }
    }
    let mut out = Vec::new();
    for a in args {
        match a.to_str() {
            Some("-lmsvcrt") => {}
            Some(s) if s.starts_with("--unwindlib=") => {}
            Some("-lsynchronization") => out.push("-lapi-ms-win-core-synch-l1-2-0".into()),
            Some(s) if s.starts_with("-lwindows.") => {
                let file = format!("lib{}.a", &s[2..]);
                match dirs.iter().map(|d| d.join(&file)).find(|p| p.is_file()) {
                    Some(path) => out.push(path.into_os_string()),
                    None => out.push(a),
                }
            }
            _ => out.push(a),
        }
    }
    out.push("-lunwind".into());
    if !shim.is_empty() {
        out.push(shim.to_os_string());
    }
    out
}

/// Whether the test at `path` (`module::…::name`, as libtest lists it) is a durability test.
pub fn is_durability_test(path: &str) -> bool {
    let mut segments: Vec<&str> = path.split("::").collect();
    let Some(name) = segments.pop() else { return false };
    segments.iter().any(|s| DURABILITY_MODULES.contains(s)) || DURABILITY_NAMES.iter().any(|p| name.starts_with(p))
}

/// Whether the test at `path` needs a GPU adapter by its name: its last `::` component starts with
/// `gpu_` (`compositor::gpu_static_runs` does; `gpu::static_runs` does not). The name is the only
/// evidence: whether such a test really needs an adapter can't be checked statically, so a test
/// misnamed `gpu_…` is skipped where the rule applies and shows in the report's skip list.
pub fn is_gpu_test(path: &str) -> bool {
    path.rsplit("::").next().is_some_and(|n| n.starts_with("gpu_"))
}

/// The tests in libtest's `--list --format terse` output.
pub fn parse_list(stdout: &str) -> Vec<String> {
    stdout.lines().filter_map(|l| l.strip_suffix(": test")).map(str::to_string).collect()
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Outcome {
    Pass,
    Fail,
    Skipped,
}

struct StepResult {
    name: String,
    outcome: Outcome,
    duration: Option<Duration>,
    started: Option<Instant>,
    command: String,
    /// The failure, or why the step did not run.
    note: String,
    /// What a passing step found, such as its test counts.
    detail: String,
}

/// The Windows test box's part in this run, as decision D107 reads it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum WinBox {
    /// Not in this run: no `--remote`, or `--auto` left the boxes out.
    #[default]
    NotRun,
    /// It did not run: the box did not answer.
    Skipped,
    /// It ended without passing: a test or a durability test failed, a limit or the gate's deadline was
    /// reached, or the run was not of this run's commit.
    Failed,
    /// Its tests passed at this run's commit, and when `durability` is set its durability tests ran and
    /// passed too.
    Passed { durability: bool },
}

impl WinBox {
    /// What the box's run shows: a pass only when it passed, at `commit`, without being cancelled.
    fn of(run: &remote::RemoteRun, commit: &str, cancelled: bool) -> WinBox {
        match &run.status {
            remote::Status::Skipped(_) => WinBox::Skipped,
            remote::Status::Passed if run.commit == commit && !cancelled => WinBox::Passed { durability: run.durability && run.durability_tests.is_some() },
            remote::Status::Passed | remote::Status::Failed(_) => WinBox::Failed,
        }
    }

    /// Whether the box answers for Windows in a run that has the durability tests or not
    /// (`durability`): it passed, with its durability tests too when the run has them. Then Wine, its
    /// stand-in, is not run (D119) and, had it run, would be advisory (D107).
    fn answers_for_windows(self, durability: bool) -> bool {
        matches!(self, WinBox::Passed { durability: d } if d || !durability)
    }
}

/// The step that runs the workspace tests under Wine.
const WINE_TESTS: &str = "test (windows, wine)";
/// The step that runs the durability tests at nightly seeds under Wine.
const WINE_DURABILITY: &str = "durability (windows, wine)";

/// Why a Wine test step did not run in a gate with the boxes whose Windows box passed.
const WINE_NOT_NEEDED: &str = "the Windows box passed at this commit, so Wine, its stand-in, was not run (D119)";

/// A Wine test step ([`WINE_TESTS`] or [`WINE_DURABILITY`]) as `run` runs it, given the Windows box's
/// part: `None` when this gate has no boxes, and Wine runs as it always has. With the boxes, the step
/// comes after the box's result is known and runs only as its stand-in, when the box did not answer
/// for Windows ([`WinBox::answers_for_windows`]: skipped, cancelled, failed, unreachable, or without
/// the durability tests this run has); otherwise it is skipped, never passed (D119).
fn wine_fallback(name: &str, win: Option<WinBox>, durability: bool, run: impl FnOnce() -> StepResult) -> StepResult {
    match win {
        Some(w) if w.answers_for_windows(durability) => skipped(name, &wine_label(name), WINE_NOT_NEEDED),
        _ => run(),
    }
}

/// The Wine test steps a run has: the tests, and with `durability` the durability tests too.
fn wine_test_steps(durability: bool) -> &'static [&'static str] {
    if durability { &[WINE_TESTS, WINE_DURABILITY] } else { &[WINE_TESTS] }
}

/// The command a Wine test step reports.
fn wine_label(name: &str) -> String {
    if name == WINE_DURABILITY {
        DURABILITY_LABEL.to_string()
    } else {
        format!("cargo test --workspace --exclude xtask --locked --all-targets --no-fail-fast --target {WINE_TARGET} (wine)")
    }
}

/// The command the durability steps report.
const DURABILITY_LABEL: &str = "<test binary> --exact --nocapture <durability tests> (FMC_KILL_SEEDS=1000 FMC_KILL_PROCESS_SEEDS=25)";

/// The steps that run the tests under Wine, which D107 makes advisory when the Windows box passed, with
/// what the report calls each. The Wine toolchain and skip steps are not among them: the skip step
/// cross-builds the very executables the Windows box runs and checks `WINE_SKIPS` against their
/// listing, so its failure is the code's, and the toolchain step fails only on this machine's set-up.
const WINE_ADVISORY: &[(&str, &str)] = &[(WINE_TESTS, "tests under Wine"), (WINE_DURABILITY, "durability tests under Wine")];

/// The gate's verdict: the failed steps that fail it, and the Wine failures that do not (D107).
struct Verdict<'a> {
    failed: Vec<&'a StepResult>,
    /// Failed steps under Wine, shown in the report but not failing the gate, because the Windows box
    /// passed in the same run.
    advisory: Vec<&'a StepResult>,
}

/// Every failed step fails the gate, except a step of [`WINE_ADVISORY`] when the Windows box passed in
/// this run, with its durability tests too when this run has them (`durability`): then the box answers
/// for Windows, and Wine, its stand-in, is advisory (D107). Otherwise Wine blocks as before. Since
/// D119 the gate does not run Wine at all after such a box ([`wine_fallback`]); this keeps the verdict
/// right on its own, whatever ran.
fn verdict(results: &[StepResult], win: WinBox, durability: bool) -> Verdict<'_> {
    let box_passed = win.answers_for_windows(durability);
    let (advisory, failed) = results.iter().filter(|r| r.outcome == Outcome::Fail).partition(|r| box_passed && WINE_ADVISORY.iter().any(|(n, _)| *n == r.name));
    Verdict { failed, advisory }
}

impl Verdict<'_> {
    /// PASS, or FAIL with how many steps failed.
    fn word(&self) -> String {
        if self.failed.is_empty() { "PASS".to_string() } else { format!("FAIL ({} step(s) failed)", self.failed.len()) }
    }

    /// What follows the word: the Wine failures that did not fail the gate, if any.
    fn advisory_note(&self) -> String {
        if self.advisory.is_empty() {
            return String::new();
        }
        let what: Vec<&str> = self.advisory.iter().filter_map(|s| WINE_ADVISORY.iter().find(|(n, _)| *n == s.name).map(|(_, said)| *said)).collect();
        format!(", Wine advisory: {} failed (see the step's log); the Windows box passed (D107)", what.join(" and "))
    }

    /// The result as the terminal summary states it; the report's first line says the same.
    fn line(&self) -> String {
        self.word() + &self.advisory_note()
    }

    fn is_advisory(&self, step: &StepResult) -> bool {
        self.advisory.iter().any(|s| std::ptr::eq(*s, step))
    }
}

/// One test binary of the workspace and the tests it lists.
#[derive(Clone)]
pub struct Binary {
    pub package: String,
    /// `lib` or the test or bin target's name.
    pub target: String,
    /// Whether `cargo test --all-targets` runs it as a libtest harness: a library's, a bin's or an
    /// integration test's (not a bench's or an example's).
    harness: bool,
    pub executable: PathBuf,
    /// The package's folder, where cargo runs its tests.
    pub dir: PathBuf,
    pub tests: Vec<String>,
}

impl Binary {
    /// The test binary as cargo's runner would start it: directly, or under Wine.
    fn command(&self, wine: Option<&Wine>) -> Command {
        let mut c = match wine {
            Some(w) => {
                let mut c = Command::new(&w.wine);
                c.arg(&self.executable);
                w.apply(&mut c);
                c
            }
            None => Command::new(&self.executable),
        };
        c.current_dir(&self.dir).stdin(Stdio::null());
        c
    }
}

/// What a Windows cross-build of the tests needs: zig, the shim object, zig's C compiler and this xtask as the linker.
pub struct Cross {
    zig: PathBuf,
    shim: PathBuf,
    c: CTools,
    linker: PathBuf,
}

impl Cross {
    /// Checks zig and the target's standard library and builds the shim in `dir`.
    pub fn setup(root: &Path, dir: &Path) -> Result<Cross, String> {
        let zig = Zig::find()?;
        target_installed(WINE_TARGET)?;
        let linker = std::env::current_exe().map_err(|e| format!("can't find the running xtask to use as the linker: {e}"))?;
        let tools = dir.join("wine");
        std::fs::create_dir_all(&tools).map_err(|e| format!("{}: {e}", tools.display()))?;
        let source = tools.join("shim.c");
        let shim = tools.join("shim.o");
        std::fs::write(&source, SHIM_C).map_err(|e| format!("{}: {e}", source.display()))?;
        let mut cc = Command::new(&zig.path);
        cc.args(["cc", "-target", ZIG_TARGET, "-c", "-O2", "-fno-sanitize=all", "-o"]).arg(&shim).arg(&source);
        runner::run(cc, &format!("zig cc -target {ZIG_TARGET} -c {}", source.display()))?;
        let c = CTools::setup(root, &zig)?;
        Ok(Cross { zig: zig.path, shim, c, linker })
    }

    /// Points `cmd` (a cargo command) at the linker and the C compiler of [`WINE_TARGET`].
    pub fn apply(&self, cmd: &mut Command) {
        let upper = WINE_TARGET.to_uppercase().replace('-', "_");
        cmd.env(format!("CARGO_TARGET_{upper}_LINKER"), &self.linker).env(LINK_ZIG_ENV, &self.zig).env(LINK_SHIM_ENV, &self.shim);
        self.c.apply(cmd, WINE_TARGET);
    }
}

/// `cargo xtask windows`: runs cargo with `args` for [`WINE_TARGET`], linked by zig.
pub fn windows(root: &Path, args: &[&str]) -> Result<(), String> {
    let cross = Cross::setup(root, &root.join("target/windows-cross"))?;
    let (command, rest) = args.split_first().ok_or("name a cargo command, such as `build --release -p fantasymapcraft`")?;
    let mut cargo = Command::new(std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into()));
    cargo.arg(command).args(["--target", WINE_TARGET]).args(rest).current_dir(root);
    cross.apply(&mut cargo);
    runner::run(cargo, &format!("cargo {command} --target {WINE_TARGET} {}", rest.join(" ")))
}

/// What the Wine steps need: the cross-build, Wine, the prefix and the environment for cargo.
pub struct Wine {
    wine: OsString,
    cross: Cross,
    prefix: PathBuf,
}

impl Wine {
    /// The shim goes in the run's folder; the prefix, which Wine fills on first use, is shared by runs.
    pub fn setup(root: &Path, gate_dir: &Path, run_dir: &Path) -> Result<Wine, String> {
        let wine = std::env::var_os("FMC_GATE_WINE").unwrap_or_else(|| "wine".into());
        version(&wine, &["--version"]).ok_or_else(|| format!("can't run {} (set FMC_GATE_WINE to the wine binary)", wine.to_string_lossy()))?;
        let cross = Cross::setup(root, run_dir)?;
        Ok(Wine { wine, cross, prefix: gate_dir.join("wineprefix") })
    }

    /// Points `cmd` (a cargo command) at the Wine target: linker, runner, prefix, and no display, so
    /// that Wine never waits on a dialog.
    pub fn apply(&self, cmd: &mut Command) {
        let upper = WINE_TARGET.to_uppercase().replace('-', "_");
        self.cross.apply(cmd);
        cmd.env(format!("CARGO_TARGET_{upper}_RUNNER"), &self.wine)
            .env("WINEPREFIX", &self.prefix)
            .env("WINEDEBUG", "-all")
            .env("WINEDLLOVERRIDES", "mscoree,mshtml=")
            .env_remove("DISPLAY")
            .env_remove("WAYLAND_DISPLAY");
    }
}

/// How many run folders `target/gate/runs/` keeps, the newest first.
pub const KEEP_RUNS: usize = 10;

/// One run of the gate (or of `cargo xtask remote`): its id and its folder.
pub struct Run {
    /// `r<seconds since 1970>-<first 12 digits of the commit>-<process id>`: unique on this machine,
    /// and safe in a file name, a Windows command line and a POSIX shell word.
    pub id: String,
    pub dir: PathBuf,
}

impl Run {
    /// Makes the run's folder, after removing all but the newest [`KEEP_RUNS`] − 1 earlier ones.
    pub fn new(root: &Path, commit: &str) -> Result<Run, String> {
        let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
        let short = if commit.len() == 40 && commit.bytes().all(|b| b.is_ascii_hexdigit()) { &commit[..12] } else { "000000000000" };
        let id = format!("r{now}-{short}-{}", std::process::id());
        let runs = root.join("target/gate/runs");
        if let Ok(entries) = std::fs::read_dir(&runs) {
            let mut old: Vec<(u64, String)> =
                entries.filter_map(|e| e.ok()?.file_name().into_string().ok()).filter_map(|n| run_id_secs(&n).map(|s| (s, n))).collect();
            old.sort();
            let excess = old.len().saturating_sub(KEEP_RUNS - 1);
            for (_, name) in old.into_iter().take(excess) {
                let _ = std::fs::remove_dir_all(runs.join(name));
            }
        }
        let dir = runs.join(&id);
        std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        Ok(Run { id, dir })
    }

    pub fn logs(&self) -> PathBuf {
        self.dir.join("logs")
    }
}

/// The seconds in a run id ([`Run::id`]), or `None` when `name` is not one.
pub fn run_id_secs(name: &str) -> Option<u64> {
    let mut parts = name.strip_prefix('r')?.split('-');
    let (secs, commit, pid) = (parts.next()?, parts.next()?, parts.next()?);
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    let ok = parts.next().is_none() && digits(secs) && digits(pid) && commit.len() == 12 && commit.bytes().all(|b| b.is_ascii_hexdigit());
    if ok { secs.parse().ok() } else { None }
}

/// How the gate was asked to run.
#[derive(Clone, Copy, Default)]
pub struct Options {
    pub durability: bool,
    pub remote: bool,
    pub auto: bool,
    pub sequential: bool,
}

/// Which steps run: the flags, or what `--auto` selected.
struct Plan {
    selection: Option<Selection>,
    durability: bool,
    remote: bool,
    /// `--remote` was given.
    remote_asked: bool,
}

impl Plan {
    fn new(opts: Options, selection: Option<Selection>) -> Plan {
        let class = selection.as_ref().map(|s| s.class);
        Plan {
            durability: opts.durability || class == Some(Class::Full),
            remote: opts.remote && class != Some(Class::Docs),
            remote_asked: opts.remote,
            selection,
        }
    }

    /// Why `--auto` leaves out a step that the flags alone would run, if it does.
    fn omitted(&self, step: &str) -> Option<String> {
        let s = self.selection.as_ref()?;
        (s.class == Class::Docs && !select::DOCS_STEPS.contains(&step)).then(|| format!("omitted by --auto: {}", s.reason()))
    }

    /// Why `--auto` leaves out the remote runs `--remote` asked for, if it does.
    fn remote_omitted(&self) -> Option<String> {
        (self.remote_asked && !self.remote).then(|| self.omitted("remote")).flatten()
    }

    /// Why `--auto` leaves out the durability steps, if it chose to.
    fn durability_omitted(&self) -> Option<String> {
        let s = self.selection.as_ref()?;
        (!self.durability).then(|| format!("omitted by --auto: no path selects durability ({})", s.reason()))
    }
}

/// Fails unless `HEAD` is `commit` and the tree is clean.
fn verify_source(root: &Path, commit: &str) -> Result<(), String> {
    match git(root, &["rev-parse", "HEAD"]) {
        Some(now) if now == commit => {}
        now => {
            return Err(format!("HEAD moved during the run, from {commit} to {}: the results are not of one commit", now.unwrap_or_else(|| "unknown".into())));
        }
    }
    match git(root, select::STATUS) {
        Some(status) if status.is_empty() => Ok(()),
        Some(status) => Err(format!(
            "the tree is not clean ({}): the results would not be this commit's; commit or stash first",
            status.lines().next().unwrap_or("").trim()
        )),
        None => Err("git status failed".into()),
    }
}

/// When each tracked file was last changed, as the file system keeps it. A clean tree at both ends of
/// a run does not show an edit that was taken back in between, which a build may have read; the
/// change time does, and no program can set it back.
struct Stamps(BTreeMap<String, Option<(i64, i64)>>);

impl Stamps {
    fn of(root: &Path) -> Result<Stamps, String> {
        let files = git(root, &["ls-files", "-z"]).filter(|f| !f.is_empty()).ok_or("git ls-files failed")?;
        Ok(Stamps(files.split('\0').filter(|f| !f.is_empty()).map(|f| (f.to_string(), changed_at(&root.join(f)))).collect()))
    }

    /// Fails, naming the first, when a file was written, replaced, added or removed since.
    fn verify(&self, root: &Path) -> Result<(), String> {
        let now = Stamps::of(root)?;
        let differ: BTreeSet<&String> = self.0.keys().chain(now.0.keys()).filter(|f| self.0.get(*f) != now.0.get(*f)).collect();
        match differ.first() {
            None => Ok(()),
            Some(f) => Err(format!("{} file(s) were written to during the run ({f}), so a step may have tested something else than the commit", differ.len())),
        }
    }
}

#[cfg(unix)]
fn changed_at(file: &Path) -> Option<(i64, i64)> {
    use std::os::unix::fs::MetadataExt;
    std::fs::symlink_metadata(file).ok().map(|m| (m.ctime(), m.ctime_nsec()))
}

/// Where the change time cannot be read, the time of the last write.
#[cfg(not(unix))]
fn changed_at(file: &Path) -> Option<(i64, i64)> {
    let written = std::fs::symlink_metadata(file).ok()?.modified().ok()?.duration_since(UNIX_EPOCH).ok()?;
    Some((written.as_secs() as i64, i64::from(written.subsec_nanos())))
}

/// The gate. `make_checks` builds the `ci` checks with their logs in the folder it is given and
/// `assets`' rule 1 against the base it is given: `--auto`'s base (origin/main fetched in this
/// run), or origin/main fetched through the same bounded path without `--auto`.
pub fn run<'a>(root: &'a Path, opts: Options, make_checks: impl FnOnce(PathBuf, assets::Base) -> Vec<Check<'a>>) -> bool {
    let started = Instant::now();
    let dir = root.join("target/gate");
    // The earlier reports, for the skip counts; then the last one goes, so that a run that stops early
    // does not leave an older run's report to be mistaken for its own.
    let previous = previous_reports(&dir);
    let _ = std::fs::remove_file(dir.join("report.md"));
    // What would let the tests build something else, skip or bless what they find: refused before any step runs.
    if let Err(why) = testrun::check_env() {
        eprintln!("gate: {why}");
        return false;
    }
    // The commit every part of this run tests, remote ones included; it must not move during the run,
    // and no file of it may be written to. The stamps are taken first, so nothing falls between.
    let commit = git(root, &["rev-parse", "HEAD"]).unwrap_or_else(|| "unknown".into());
    // `--auto` refuses a dirty tree in its selection, which its report then says.
    let stamps = match Stamps::of(root).and_then(|s| if opts.auto { Ok(s) } else { verify_source(root, &commit).map(|()| s) }) {
        Ok(stamps) => stamps,
        Err(why) => {
            eprintln!("gate: {why}");
            return false;
        }
    };
    let run = match Run::new(root, &commit) {
        Ok(r) => r,
        Err(e) => {
            eprintln!("gate: can't make the run's folder: {e}");
            return false;
        }
    };
    let logs = run.logs();
    let mut results = Vec::new();

    let selection = if opts.auto {
        eprintln!("\n=== gate: selection (--auto) ===");
        match select::from_git(root) {
            Ok(s) if s.head == commit => Some(s),
            Ok(s) => fail_selection(&mut results, format!("HEAD moved while the selection was made ({commit} became {})", s.head)),
            Err(e) => fail_selection(&mut results, e),
        }
    } else {
        None
    };
    let selection_failed = opts.auto && selection.is_none();
    let plan = Plan::new(opts, selection);
    let mut found = Found::default();

    // A selection that failed runs nothing: the gate fails on it alone.
    if !selection_failed {
        let base = match &plan.selection {
            Some(s) => assets::Base::Given(s.base.clone()),
            None => origin_main(root),
        };
        let mut checks = make_checks(logs.clone(), base).into_iter().peekable();
        let mut ctx = Rest { root, gate_dir: &dir, run: &run, plan: &plan, commit: &commit, results: &mut results, found: &mut found };
        while checks.peek().is_some_and(|check| check.name != "test") {
            if let Some(check) = checks.next() {
                run_check(&mut ctx, check);
            }
        }
        run_rest(ctx, checks.collect(), opts.sequential);
        let label = if plan.selection.is_some() { "git fetch origin main; " } else { "" };
        let label = format!("{label}git rev-parse HEAD; git status; when each tracked file was last changed");
        results.push(step("commit unchanged", &label, || {
            let said = match &plan.selection {
                // Main first (its fetch can take minutes), then HEAD and the tree (select::verify_end).
                Some(s) => select::verify_end_in(root, s)?,
                None => verify_source(root, &commit).map(|()| format!("HEAD is still {}", &commit[..commit.len().min(12)]))?,
            };
            stamps.verify(root)?;
            Ok(format!("{said}; no tracked file was written to"))
        }));
    }

    let verdict = verdict(&results, found.win_box, plan.durability);
    let failed = !verdict.failed.is_empty();
    let input =
        ReportInput { run: &run, opts, plan: &plan, results: &results, verdict: &verdict, found: &found, previous: &previous, total: started.elapsed() };
    let mut report = report(root, &input);
    for s in &found.remote_sections {
        report.push('\n');
        report.push_str(s);
    }
    print_summary(&results, &verdict);
    let _ = std::fs::write(run.dir.join("report.md"), &report);
    let path = dir.join("report.md");
    let written = std::fs::create_dir_all(&dir).and_then(|()| std::fs::write(&path, report));
    match written {
        Ok(()) => println!("gate: report written to {} (run {}, logs in {})", path.display(), run.id, logs.display()),
        Err(e) => {
            eprintln!("gate: can't write {}: {e}", path.display());
            return false;
        }
    }
    !failed
}

/// The earlier gates' reports, newest first: `target/gate/report.md`, then each run folder's copy.
fn previous_reports(dir: &Path) -> Vec<String> {
    let mut found: Vec<String> = std::fs::read_to_string(dir.join("report.md")).into_iter().collect();
    let mut runs: Vec<(u64, PathBuf)> = std::fs::read_dir(dir.join("runs"))
        .into_iter()
        .flatten()
        .filter_map(|e| {
            let e = e.ok()?;
            Some((run_id_secs(e.file_name().to_str()?)?, e.path().join("report.md")))
        })
        .collect();
    runs.sort();
    found.extend(runs.iter().rev().filter_map(|(_, p)| std::fs::read_to_string(p).ok()));
    found
}

/// Resolve a revision for assets' self-comparison wording.
pub(crate) fn asset_commit(root: &Path, rev: &str) -> Option<String> {
    git(root, &["rev-parse", "--verify", &format!("{rev}^{{commit}}")])
}

/// Fetch through the same bounded path as automatic selection, then require ancestry.
fn origin_main(root: &Path) -> assets::Base {
    match select::fetch_base(root) {
        Ok(base) if git(root, &["merge-base", &base, "HEAD"]).as_ref() == Some(&base) => assets::Base::Given(base),
        Ok(_) => assets::Base::Missing("fetched origin/main is not an ancestor of HEAD".into()),
        Err(e) => assets::Base::Missing(e),
    }
}

/// Records a failed selection as the gate's one failed step.
fn fail_selection(results: &mut Vec<StepResult>, why: String) -> Option<Selection> {
    eprintln!("gate: --auto: {why}");
    results.push(StepResult {
        name: "selection".into(),
        outcome: Outcome::Fail,
        duration: None,
        started: None,
        command: "git fetch origin main; git diff --raw -M origin/main HEAD".into(),
        note: format!("{why}; nothing else ran"),
        detail: String::new(),
    });
    None
}

/// What the steps after the `ci` checks found, for the report.
#[derive(Default)]
struct Found {
    /// The tests skipped under Wine; `None` when the Wine listing did not run.
    skips: Option<Vec<Skip>>,
    /// Test binaries listed under Wine, by package and target.
    binaries: Vec<(String, String)>,
    /// Wine listings retried, with the first attempt failure.
    listing_retries: Vec<String>,
    /// The durability tests run, by platform.
    selections: Vec<(&'static str, Vec<String>)>,
    /// Each box's section of the report.
    remote_sections: Vec<String>,
    /// Whether the boxes ran beside the local steps, or why not.
    order: String,
    /// The Windows box's part, for the verdict (D107).
    win_box: WinBox,
}

/// One test skipped under Wine.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Skip {
    pub package: String,
    pub target: String,
    pub test: String,
    pub why: &'static str,
    /// Skipped by the `gpu_` rule, not by an entry of [`WINE_SKIPS`].
    pub by_rule: bool,
}

/// What [`prepare_rest`] left for the steps after it.
struct Prepared {
    wine: Option<Wine>,
    listing: Option<Vec<Binary>>,
    built: Result<Arc<Built>, String>,
}

fn prepare_rest(root: &Path, gate_dir: &Path, run: &Run, plan: &Plan, results: &mut Vec<StepResult>, found: &mut Found) -> Prepared {
    let logs = run.logs();
    let planned = |results: &mut Vec<StepResult>, name: &str, command: &str, f: &mut dyn FnMut() -> Result<String, String>| match plan.omitted(name) {
        Some(why) => results.push(skipped(name, command, &why)),
        None => results.push(step(name, command, f)),
    };
    planned(results, "xtask tests", "cargo test -p xtask --locked", &mut || {
        let mut c = runner::cargo(root);
        c.args(["test", "-p", "xtask", "--locked"]);
        testrun::run(c, "cargo test -p xtask --locked", &logs.join("xtask.log"), None).map(|t| t.to_string())
    });
    planned(results, RELEASE_STEP, &release_label(), &mut || run_release_tests(root, &run.dir, &logs));
    for (os, target) in CLIPPY_TARGETS {
        let label = format!("cargo {}", cross::clippy_args(target, &["--workspace"]).join(" "));
        planned(results, &format!("clippy ({os})"), &label, &mut || {
            target_installed(target)?;
            cross::clippy(root, target, &["--workspace"]).map(|()| String::new())
        });
    }

    let mut wine = None;
    let toolchain_label = format!("zig cc -target {ZIG_TARGET}; wine; rustup target {WINE_TARGET}");
    planned(results, "wine toolchain", &toolchain_label, &mut || {
        wine = Some(Wine::setup(root, gate_dir, &run.dir)?);
        Ok(String::new())
    });
    let mut wine_listing = None;
    let mut prepared_build = None;
    let skips_label = format!("--skip <test> --exact for each `gpu_` test listed and each of {} entries of WINE_SKIPS", WINE_SKIPS.len());
    match (&wine, plan.omitted("wine skips")) {
        (_, Some(why)) => results.push(skipped("wine skips", &skips_label, &why)),
        (Some(w), None) => results.push(step("wine skips", &skips_label, || {
            let built = build_tests(root, Some(WINE_TARGET), &|c| w.apply(c))?;
            prepared_build = Some(Arc::new(built));
            let listing = list_built(prepared_build.as_ref().ok_or("Windows inventory missing")?, Some(w), &run.dir, &mut found.listing_retries)?;
            found.binaries = listing.iter().map(|b| (b.package.clone(), b.target.clone())).collect();
            let skips = wine_skips(&listing)?;
            let tests: usize = listing.iter().map(|b| b.tests.len()).sum();
            let by_rule = skips.iter().filter(|s| s.by_rule).count();
            let detail = format!(
                "{tests} tests listed in {} binaries; {} skipped, {by_rule} by the gpu_ rule and {} from WINE_SKIPS, each naming exactly the tests listed",
                listing.len(),
                skips.len(),
                skips.len() - by_rule
            );
            found.skips = Some(skips);
            wine_listing = Some(listing);
            Ok(detail)
        })),
        (None, None) => results.push(skipped("wine skips", &skips_label, "the Wine toolchain failed")),
    }
    let built = match prepared_build {
        Some(built) => Ok(built),
        None if plan.remote => {
            let mut answer = Err("Windows preparation did not run".into());
            results.push(step("remote preparation (windows)", "cross-build Windows test artifacts", || {
                let cross = Cross::setup(root, &run.dir)?;
                answer = build_tests(root, Some(WINE_TARGET), &|c| cross.apply(c)).map(Arc::new);
                answer.as_ref().map(|b| format!("{} test binaries", b.tests.len())).map_err(Clone::clone)
            }));
            answer
        }
        None => Err("no remote run".into()),
    };
    Prepared { wine, listing: wine_listing, built }
}

struct Rest<'a> {
    root: &'a Path,
    gate_dir: &'a Path,
    run: &'a Run,
    plan: &'a Plan,
    commit: &'a str,
    results: &'a mut Vec<StepResult>,
    found: &'a mut Found,
}
/// Execute the two sides independently; a local failure does not discard the remote result.
fn alongside<R: Send>(remote: impl FnOnce() -> R + Send, local: impl FnOnce()) -> std::thread::Result<R> {
    std::thread::scope(|scope| {
        let remote = scope.spawn(remote);
        local();
        remote.join()
    })
}

fn run_check(ctx: &mut Rest<'_>, mut check: Check<'_>) {
    let command = check.command.clone();
    let result = match ctx.plan.omitted(&check.name) {
        Some(why) => skipped(&check.name, &command, &why),
        None => {
            let mut result = step(&check.name, &command, || (check.run)());
            if check.name == "assets" {
                result.detail.push_str("; base source: origin/main (fetch in this run and ancestry of HEAD required)");
            }
            result
        }
    };
    ctx.results.push(result);
}

fn prepare_uploads(ctx: &mut Rest<'_>, built: &Result<Arc<Built>, String>) -> Arc<remote::Uploads> {
    let job = |kind| remote::Job::new(kind, ctx.plan.durability, ctx.commit.into(), ctx.run, Arc::new(AtomicBool::new(false)));
    let mut win = Err("Windows upload preparation failed".into());
    ctx.results.push(step("prepare upload (windows)", "reuse Windows artifacts; strip copies and compress upload", || {
        win = built.as_ref().map_err(Clone::clone).and_then(|built| remote::prepare_win(ctx.root, &job(remote::BoxKind::Win), built));
        win.as_ref().map(|_| "upload ready; no stripping or compression in the remote worker".into()).map_err(Clone::clone)
    }));
    let mut mac = Err("macOS bundle preparation failed".into());
    ctx.results.push(step("prepare upload (macos)", "git bundle create (local preparation)", || {
        mac = remote::prepare_mac(ctx.root, &job(remote::BoxKind::Mac));
        mac.as_ref().map(|_| "bundle ready; no git packing in the remote worker".into()).map_err(Clone::clone)
    }));
    Arc::new(remote::Uploads { win, mac, dir: ctx.run.dir.clone() })
}

/// Same scheduling policy for real work and stand-ins: preparation precedes overlap;
/// sequential mode completes local work before preparing and executing the boxes.
fn scheduled<C, P: Send, R: Send>(
    ctx: &mut C,
    parallel: bool,
    prepare: impl FnOnce(&mut C) -> P,
    local: impl FnOnce(&mut C),
    remote: impl FnOnce(P) -> R + Send,
) -> (std::thread::Result<R>, Option<u64>) {
    if parallel {
        let prepared = prepare(ctx);
        resources::observe(|| alongside(|| remote(prepared), || local(ctx)))
    } else {
        local(ctx);
        (Ok(remote(prepare(ctx))), None)
    }
}

fn run_rest(ctx: Rest<'_>, checks: Vec<Check<'_>>, sequential: bool) {
    // Too little memory for both at once is no failure: the boxes then wait for the local work.
    let room = if !ctx.plan.remote {
        Err("no test boxes in this run".to_string())
    } else if sequential {
        Err("--sequential".into())
    } else {
        resources::available()
    };
    let parallel = room.is_ok();
    if let (true, Err(why)) = (ctx.plan.remote, &room) {
        eprintln!("gate: the test boxes wait for the local work: {why}");
    }
    let (root, run, commit, durability, remotes) = (ctx.root, ctx.run, ctx.commit, ctx.plan.durability, ctx.plan.remote);
    let mut state = (ctx, None, checks);
    let prepare = |state: &mut (Rest<'_>, Option<Prepared>, Vec<Check<'_>>)| {
        let (ctx, ready, _) = state;
        let ready = ready.get_or_insert_with(|| prepare_rest(ctx.root, ctx.gate_dir, ctx.run, ctx.plan, ctx.results, ctx.found));
        remotes.then(|| prepare_uploads(ctx, &ready.built))
    };
    let local = |state: &mut (Rest<'_>, Option<Prepared>, Vec<Check<'_>>)| {
        let (ctx, ready, checks) = state;
        for check in checks.drain(..) {
            run_check(ctx, check);
        }
        let ready = ready.get_or_insert_with(|| prepare_rest(ctx.root, ctx.gate_dir, ctx.run, ctx.plan, ctx.results, ctx.found));
        finish_local(ctx, ready);
    };
    let remote = |uploads: Option<Arc<remote::Uploads>>| uploads.map_or_else(Vec::new, |uploads| remote_parallel(root, run, commit, durability, uploads));
    let (remote, peak) = scheduled(&mut state, parallel, prepare, local, remote);
    let (mut ctx, ready, _) = state;
    ctx.found.order = match room {
        Ok(memory) => format!(
            "what the boxes need was built and packed first, then they ran beside the Linux tests, the checks after them and the Linux durability tests; {memory}; \
             the gate and its tests used at most {} during that time (looked at every {} s, memory shared between processes counted once for each)",
            peak.map_or_else(|| "an unknown amount of memory".into(), resources::gib),
            resources::LOOK.as_secs()
        ),
        Err(why) => format!("one after the other ({why})"),
    };
    let remote = remote.unwrap_or_else(|_| {
        remote::BoxKind::ALL
            .into_iter()
            .map(|kind| (remote::RemoteRun::failed(kind, durability, commit, "remote supervisor panicked".into(), Duration::ZERO), true))
            .collect()
    });
    if let Some(ready) = ready {
        finish_remote(&mut ctx, &ready, remote);
    }
}

fn finish_local(ctx: &mut Rest<'_>, ready: &Prepared) {
    let (root, run, plan, results, found) = (ctx.root, ctx.run, ctx.plan, &mut *ctx.results, &mut *ctx.found);
    let wine_ran = WineRan { wine: ready.wine.as_ref(), listing: ready.listing.as_deref() };
    let logs = run.logs();
    // Without the boxes, Wine runs here as it always has. With them, it waits for the Windows box's
    // result and runs only as its stand-in (D119, below).
    if !plan.remote {
        results.push(wine_fallback(WINE_TESTS, None, plan.durability, || wine_step(WINE_TESTS, root, plan, &wine_ran, found, &logs)));
    }

    if plan.durability {
        let name = "durability (linux)";
        match plan.omitted(name) {
            Some(why) => results.push(skipped(name, DURABILITY_LABEL, &why)),
            None => results.push(step(name, DURABILITY_LABEL, || {
                let listing = list_tests(root, None, &run.dir, &mut Vec::new())?;
                let n = run_durability(&listing, None, &[], &logs)?;
                let detail = format!("{} tests passed", n.len());
                found.selections.push(("linux", n));
                Ok(detail)
            })),
        }
        if !plan.remote {
            results.push(wine_fallback(WINE_DURABILITY, None, true, || wine_step(WINE_DURABILITY, root, plan, &wine_ran, found, &logs)));
        }
    } else if let Some(why) = plan.durability_omitted() {
        results.push(skipped("durability (linux)", DURABILITY_LABEL, &why));
        results.push(skipped(WINE_DURABILITY, DURABILITY_LABEL, &why));
    }
}

fn finish_remote(ctx: &mut Rest<'_>, ready: &Prepared, remote_runs: Vec<(remote::RemoteRun, bool)>) {
    let (root, run, plan, commit, results, found) = (ctx.root, ctx.run, ctx.plan, ctx.commit, &mut *ctx.results, &mut *ctx.found);
    let wine_ran = WineRan { wine: ready.wine.as_ref(), listing: ready.listing.as_deref() };
    let logs = run.logs();
    if plan.remote {
        for (box_run, cancelled) in remote_runs {
            let kind = box_run.kind;
            if kind == remote::BoxKind::Win {
                found.win_box = WinBox::of(&box_run, commit, cancelled);
            }
            results.push(StepResult {
                name: remote::step_name(kind),
                outcome: match &box_run.status {
                    remote::Status::Passed => Outcome::Pass,
                    remote::Status::Failed(_) => Outcome::Fail,
                    remote::Status::Skipped(_) => Outcome::Skipped,
                },
                duration: Some(box_run.wall),
                started: Some(box_run.started),
                command: remote::command_label(kind, plan.durability) + if cancelled { " (cancelled at its deadline)" } else { "" },
                note: match &box_run.status {
                    remote::Status::Passed => String::new(),
                    remote::Status::Failed(e) | remote::Status::Skipped(e) => e.clone(),
                },
                detail: box_run.tests.map(|t| t.to_string()).unwrap_or_default(),
            });
            found.remote_sections.push(remote::section(&box_run));
        }
        // The Windows box's result is known: Wine runs only if the box did not answer for Windows.
        let win = Some(found.win_box);
        for name in wine_test_steps(plan.durability) {
            results.push(wine_fallback(name, win, plan.durability, || wine_step(name, root, plan, &wine_ran, found, &logs)));
        }
    } else if let Some(why) = plan.remote_omitted() {
        for kind in remote::BoxKind::ALL {
            results.push(skipped(&remote::step_name(kind), &remote::command_label(kind, false), &why));
        }
    }
}

/// What the Wine test steps run with: the toolchain and the listing, when their steps passed.
struct WineRan<'a> {
    wine: Option<&'a Wine>,
    listing: Option<&'a [Binary]>,
}

/// Runs one Wine test step ([`WINE_TESTS`] or [`WINE_DURABILITY`]), or skips it when `--auto` left it
/// out or the Wine toolchain or skip check failed.
fn wine_step(name: &str, root: &Path, plan: &Plan, ran: &WineRan<'_>, found: &mut Found, logs: &Path) -> StepResult {
    let label = wine_label(name);
    if let Some(why) = plan.omitted(name) {
        return skipped(name, &label, &why);
    }
    let (Some(w), Some(skips)) = (ran.wine, found.skips.clone()) else {
        return skipped(name, &label, "the Wine toolchain or skip check failed");
    };
    if name == WINE_DURABILITY {
        let Some(listing) = ran.listing else { return skipped(name, &label, "the Wine toolchain or skip check failed") };
        return step(name, &label, || {
            let n = run_durability(listing, Some(w), &skips, logs)?;
            let detail = format!("{} tests passed", n.len());
            found.selections.push(("windows, wine", n));
            Ok(detail)
        });
    }
    step(name, &label, || {
        let mut c = runner::cargo(root);
        c.args(["test", "--workspace", "--exclude", "xtask", "--locked", "--all-targets", "--no-fail-fast", "--target", WINE_TARGET, "--"]);
        c.args(skip_args(&skips, None));
        w.apply(&mut c);
        testrun::run(c, &label, &logs.join("test-wine.log"), None).map(|t| t.to_string())
    })
}

/// The release tests' command, for the report.
fn release_label() -> String {
    let env: Vec<String> = RELEASE_ENV.iter().map(|(k, v)| format!("{k}={v}")).collect();
    let binaries: BTreeSet<String> = RELEASE_TESTS.iter().map(|t| release_target_args(t).join(" ")).collect();
    let binaries: Vec<String> = binaries.into_iter().collect();
    format!("{} cargo test --release --locked {} -- --exact <{} tests>", env.join(" "), binaries.join("; "), RELEASE_TESTS.len())
}

/// The cargo arguments that select `t`'s test binary.
fn release_target_args(t: &ReleaseTest) -> Vec<&'static str> {
    if t.target == "lib" { vec!["-p", t.package, "--lib"] } else { vec!["-p", t.package, "--test", t.target] }
}

/// Builds each binary [`RELEASE_TESTS`] names with `cargo test --release` ([`RELEASE_ENV`]), lists
/// it, checks the entries against the listing ([`release_selection`]) and runs them by name. A pass
/// means each selected test reported passing.
fn run_release_tests(root: &Path, run_dir: &Path, logs: &Path) -> Result<String, String> {
    let mut listing = Vec::new();
    for t in release_binaries(RELEASE_TESTS)? {
        listing.push(build_release(root, t, run_dir)?);
    }
    let selected = release_selection(RELEASE_TESTS, &listing)?;
    let mut ran = 0;
    for (b, tests) in listing.iter().zip(&selected) {
        let mut c = b.command(None);
        c.arg("--exact").args(tests);
        let label = format!("{} ({} {}, release) --exact <{} tests>", b.executable.display(), b.package, b.target, tests.len());
        let log = logs.join(format!("release-{}-{}.log", b.package, b.target));
        let t = testrun::run(c, &label, &log, Some(1))?;
        if t.passed != tests.len() as u64 {
            return Err(format!("{label}: {} tests selected but {t} (output: {})", tests.len(), log.display()));
        }
        ran += tests.len();
    }
    Ok(format!("{ran} tests passed in {} release binaries", listing.len()))
}

/// One entry of `entries` per test binary to build, in (package, target) order. An empty list fails
/// before anything is built: a pass must mean tests ran.
fn release_binaries(entries: &[ReleaseTest]) -> Result<Vec<&ReleaseTest>, String> {
    if entries.is_empty() {
        return Err("RELEASE_TESTS is empty: nothing would run, so the step cannot pass".into());
    }
    let mut groups: BTreeMap<(&str, &str), &ReleaseTest> = BTreeMap::new();
    for t in entries {
        groups.entry((t.package, t.target)).or_insert(t);
    }
    Ok(groups.into_values().collect())
}

/// The cargo command that builds `t`'s test binary in release, with [`RELEASE_ENV`].
fn release_build_command(root: &Path, t: &ReleaseTest) -> Command {
    let mut c = runner::cargo(root);
    c.args(["test", "--release", "--locked"]).args(release_target_args(t)).args(["--no-run", "--message-format", "json"]).envs(RELEASE_ENV.iter().copied());
    c
}

/// The one test binary in cargo's JSON messages `stdout` (its executable and package folder), which
/// cargo must report built with debug assertions and overflow checks off.
fn release_artifact(stdout: &str, root: &Path) -> Result<(PathBuf, PathBuf), String> {
    let mut found = Vec::new();
    for line in stdout.lines() {
        let Ok(msg) = serde_json::from_str::<serde_json::Value>(line) else { continue };
        let Some(executable) = msg["executable"].as_str() else { continue };
        if str_of(&msg, "reason") == "compiler-artifact" && msg["profile"]["test"] == true {
            for key in ["debug_assertions", "overflow_checks"] {
                if msg["profile"][key] != false {
                    return Err(format!("{executable} was built with {key} = {}, not false: it would not test the release path", msg["profile"][key]));
                }
            }
            let dir = Path::new(str_of(&msg, "manifest_path")).parent().unwrap_or(root).to_path_buf();
            found.push((PathBuf::from(executable), dir));
        }
    }
    <[_; 1]>::try_from(found).map(|[one]| one).map_err(|f| format!("{} test binaries built, not one", f.len()))
}

/// Builds `t`'s test binary in release and lists its tests.
fn build_release(root: &Path, t: &ReleaseTest, run_dir: &Path) -> Result<Binary, String> {
    let label = format!("cargo test --release --locked {} --no-run", release_target_args(t).join(" "));
    let mut c = release_build_command(root, t);
    eprintln!("$ {label}");
    let out = c.stderr(Stdio::inherit()).output().map_err(|e| format!("{label}: {e}"))?;
    if !out.status.success() {
        return Err(format!("{label}: exited with {}", out.status));
    }
    let (executable, dir) = release_artifact(&String::from_utf8_lossy(&out.stdout), root).map_err(|e| format!("{label}: {e}"))?;
    let mut b = Binary { package: t.package.into(), target: t.target.into(), harness: true, executable, dir, tests: Vec::new() };
    b.tests = parse_list(&list_one(&b, None, run_dir, 1)?);
    Ok(b)
}

/// The tests of `entries` to run in each binary of `listing`, in its order. Each entry must name
/// exactly one test that its binary lists (once, so `--exact` runs that test alone), and be named
/// once; otherwise the step fails, naming every entry that does not.
pub fn release_selection(entries: &[ReleaseTest], listing: &[Binary]) -> Result<Vec<Vec<String>>, String> {
    let mut selected: Vec<Vec<String>> = vec![Vec::new(); listing.len()];
    let mut problems = Vec::new();
    for e in entries {
        let named = format!("{} ({} {})", e.test, e.package, e.target);
        let at = listing.iter().position(|b| b.package == e.package && b.target == e.target);
        let matches = at.and_then(|i| listing.get(i)).map_or(0, |b| b.tests.iter().filter(|t| *t == e.test).count());
        match at.and_then(|i| selected.get_mut(i)) {
            Some(tests) if matches == 1 && !tests.iter().any(|t| t == e.test) => tests.push(e.test.into()),
            Some(_) if matches == 1 => problems.push(format!("release test {named} is listed twice in RELEASE_TESTS")),
            _ => problems.push(format!("release test {named} matches {matches} listed tests; it must match exactly one")),
        }
    }
    if problems.is_empty() { Ok(selected) } else { Err(problems.join("; ")) }
}

/// How long the gate waits for a box that was cancelled to stop before it reports it without its result.
const CANCEL_GRACE: Duration = Duration::from_secs(120);

/// Runs both boxes at once, each on its own thread with its own deadline
/// ([`remote::deadline`]); a box past it is cancelled. Returns each box's run in [`remote::BoxKind::ALL`]
/// order, with whether it was cancelled. A box that gives no result is a failure, never a pass.
fn remote_parallel(root: &Path, run: &Run, commit: &str, durability: bool, uploads: Arc<remote::Uploads>) -> Vec<(remote::RemoteRun, bool)> {
    struct Pending {
        kind: remote::BoxKind,
        cancel: Arc<AtomicBool>,
        deadline: Instant,
        cancelled: bool,
        started: Instant,
    }
    let (tx, rx) = mpsc::channel();
    let mut pending = Vec::new();
    for kind in remote::BoxKind::ALL {
        eprintln!("\n=== gate: remote ({}) === started", kind.os());
        let cancel = Arc::new(AtomicBool::new(false));
        let mut job = remote::Job::new(kind, durability, commit.to_string(), run, cancel.clone());
        job.uploads = Some(uploads.clone());
        let (tx, root) = (tx.clone(), root.to_path_buf());
        std::thread::spawn(move || {
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| remote::run_box(&root, &job)));
            let run = result.unwrap_or_else(|_| remote::RemoteRun::failed(kind, durability, &job.commit, "the box's run panicked".into(), Duration::ZERO));
            let _ = tx.send(run);
        });
        let started = Instant::now();
        pending.push(Pending { kind, cancel, deadline: started + remote::deadline(kind, durability), cancelled: false, started });
    }
    drop(tx);
    let mut done: Vec<(remote::RemoteRun, bool)> = Vec::new();
    while !pending.is_empty() {
        let next = pending.iter().map(|p| p.deadline).min().unwrap_or_else(Instant::now);
        match rx.recv_timeout(next.saturating_duration_since(Instant::now())) {
            Ok(r) => {
                if let Some(i) = pending.iter().position(|p| p.kind == r.kind) {
                    let p = pending.remove(i);
                    done.push((r, p.cancelled));
                }
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {
                let now = Instant::now();
                let mut i = 0;
                while i < pending.len() {
                    let p = &mut pending[i];
                    if p.deadline > now {
                        i += 1;
                    } else if !p.cancelled {
                        eprintln!("gate: remote ({}) passed its deadline; cancelling it", p.kind.os());
                        p.cancel.store(true, Ordering::Relaxed);
                        p.cancelled = true;
                        p.deadline = now + CANCEL_GRACE;
                        i += 1;
                    } else {
                        let p = pending.remove(i);
                        let why = format!("cancelled at its deadline and did not stop within {} s; no result", CANCEL_GRACE.as_secs());
                        done.push((remote::RemoteRun::failed(p.kind, durability, commit, why, p.started.elapsed()), true));
                    }
                }
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                for p in pending.drain(..) {
                    let why = "the box's run ended without a result".to_string();
                    done.push((remote::RemoteRun::failed(p.kind, durability, commit, why, p.started.elapsed()), p.cancelled));
                }
            }
        }
    }
    done.sort_by_key(|(r, _)| remote::BoxKind::ALL.iter().position(|k| *k == r.kind));
    done
}

fn step(name: &str, command: &str, run: impl FnOnce() -> Result<String, String>) -> StepResult {
    eprintln!("\n=== gate: {name} ===");
    let started = Instant::now();
    let result = run();
    let duration = Some(started.elapsed());
    match result {
        Ok(detail) => {
            StepResult { name: name.into(), outcome: Outcome::Pass, duration, started: Some(started), command: command.into(), note: String::new(), detail }
        }
        Err(e) => {
            eprintln!("gate: {name}: {e}");
            StepResult { name: name.into(), outcome: Outcome::Fail, duration, started: Some(started), command: command.into(), note: e, detail: String::new() }
        }
    }
}

fn skipped(name: &str, command: &str, why: &str) -> StepResult {
    eprintln!("\n=== gate: {name} === skipped: {why}");
    StepResult { name: name.into(), outcome: Outcome::Skipped, duration: None, started: None, command: command.into(), note: why.into(), detail: String::new() }
}

/// `--exact` and one `--skip` per name in `skips` (of one binary, or all). A name given once skips it
/// in every binary that lists it: [`wine_skips`] makes sure each of those is a listed skip.
fn skip_args(skips: &[Skip], binary: Option<&Binary>) -> Vec<String> {
    let names: BTreeSet<&str> =
        skips.iter().filter(|s| binary.is_none_or(|b| b.package == s.package && b.target == s.target)).map(|s| s.test.as_str()).collect();
    let mut args = vec!["--exact".to_string()];
    for n in names {
        args.extend(["--skip".to_string(), n.to_string()]);
    }
    args
}

/// The tests skipped under Wine, from the listing: every `gpu_` test of every binary, and each entry
/// of [`WINE_SKIPS`], which must name exactly one listed test, in the binary it says, and not a `gpu_`
/// one (the rule covers those). `--skip` applies to every binary, so a hand entry's name found in
/// another binary too would skip more than the report lists; a `gpu_` name found in several binaries
/// is skipped, and listed, in each.
pub fn wine_skips(listing: &[Binary]) -> Result<Vec<Skip>, String> {
    let mut skips = Vec::new();
    for b in listing {
        for t in b.tests.iter().filter(|t| is_gpu_test(t)) {
            skips.push(Skip { package: b.package.clone(), target: b.target.clone(), test: t.clone(), why: GPU_UNDER_WINE, by_rule: true });
        }
    }
    let mut problems = Vec::new();
    for s in WINE_SKIPS {
        if is_gpu_test(s.test) {
            problems.push(format!("Wine skip {} ({} {}) is a gpu_ test, which the rule skips; remove it from WINE_SKIPS", s.test, s.package, s.target));
            continue;
        }
        let found: Vec<String> = listing.iter().filter(|b| b.tests.iter().any(|t| t == s.test)).map(|b| format!("{} {}", b.package, b.target)).collect();
        if found != [format!("{} {}", s.package, s.target)] {
            problems.push(format!("Wine skip {} ({} {}) matches [{}]; it must match exactly that test", s.test, s.package, s.target, found.join(", ")));
            continue;
        }
        skips.push(Skip { package: s.package.into(), target: s.target.into(), test: s.test.into(), why: s.why, by_rule: false });
    }
    if problems.is_empty() { Ok(skips) } else { Err(problems.join("; ")) }
}

/// The test binaries of `cargo test --workspace --exclude xtask --all-targets` (the same build as the
/// test steps, so nothing is rebuilt) and the tests each lists, on Linux or under Wine: every libtest
/// harness cargo runs (benches and examples hold no tests it runs).
fn list_tests(root: &Path, wine: Option<&Wine>, run_dir: &Path, retries: &mut Vec<String>) -> Result<Vec<Binary>, String> {
    let apply = |c: &mut Command| {
        if let Some(w) = wine {
            w.apply(c);
        }
    };
    let built = build_tests(root, wine.map(|_| WINE_TARGET), &apply)?;
    list_built(&built, wine, run_dir, retries)
}

fn list_built(built: &Built, wine: Option<&Wine>, run_dir: &Path, retries: &mut Vec<String>) -> Result<Vec<Binary>, String> {
    let mut binaries = Vec::new();
    for mut b in built.tests.iter().filter(|b| b.harness).cloned() {
        b.tests = list_with_retry(&format!("{} --list", b.executable.display()), wine.is_some(), retries, |attempt| list_one(&b, wine, run_dir, attempt))?;
        binaries.push(b);
    }
    if binaries.is_empty() {
        return Err("cargo test --workspace --exclude xtask --locked --all-targets --no-run: no test binary found".into());
    }
    Ok(binaries)
}

/// What `cargo test --workspace --exclude xtask --all-targets --no-run` built.
pub struct Built {
    /// Every test harness, the tests not yet listed: what `cargo test` would run.
    pub tests: Vec<Binary>,
    /// The workspace's other executables (bins), which integration tests start by path.
    pub executables: Vec<PathBuf>,
}

/// Builds the workspace's tests, for the host or for `target`, with `apply` adding to cargo's environment.
pub fn build_tests(root: &Path, target: Option<&str>, apply: &dyn Fn(&mut Command)) -> Result<Built, String> {
    let meta = metadata::load(root, &["--no-deps"])?;
    let members: Vec<(&str, &str, &Path)> = metadata::members(&meta)
        .into_iter()
        .map(|p| (str_of(p, "id"), str_of(p, "name"), Path::new(str_of(p, "manifest_path")).parent().unwrap_or(root)))
        .collect();
    let mut c = runner::cargo(root);
    c.args(["test", "--workspace", "--exclude", "xtask", "--locked", "--all-targets", "--no-run", "--message-format", "json"]);
    if let Some(t) = target {
        c.args(["--target", t]);
    }
    apply(&mut c);
    let label = "cargo test --workspace --exclude xtask --locked --all-targets --no-run";
    eprintln!("$ {label}{}", target.map(|t| format!(" --target {t}")).unwrap_or_default());
    let out = c.stderr(Stdio::inherit()).output().map_err(|e| format!("{label}: {e}"))?;
    if !out.status.success() {
        return Err(format!("{label}: exited with {}", out.status));
    }
    let mut built = Built { tests: Vec::new(), executables: Vec::new() };
    for line in String::from_utf8_lossy(&out.stdout).lines() {
        let Ok(msg) = serde_json::from_str::<serde_json::Value>(line) else { continue };
        let Some(executable) = msg["executable"].as_str() else { continue };
        if str_of(&msg, "reason") != "compiler-artifact" {
            continue;
        }
        let Some((_, package, dir)) = members.iter().find(|(id, _, _)| *id == str_of(&msg, "package_id")) else { continue };
        if msg["profile"]["test"] != true {
            built.executables.push(executable.into());
            continue;
        }
        let kinds: Vec<&str> = array(&msg["target"], "kind").filter_map(serde_json::Value::as_str).collect();
        let lib = kinds.iter().any(|k| matches!(*k, "lib" | "rlib"));
        let b = Binary {
            package: (*package).into(),
            target: if lib { "lib".into() } else { str_of(&msg["target"], "name").into() },
            harness: lib || kinds.contains(&"test") || kinds.contains(&"bin"),
            executable: executable.into(),
            dir: dir.to_path_buf(),
            tests: Vec::new(),
        };
        built.tests.push(b);
    }
    if built.tests.is_empty() {
        return Err(format!("{label}: no test binary found"));
    }
    Ok(built)
}

/// One binary's `--list --format terse` output. It goes through a file, not a pipe: Wine's helper
/// processes (the server, `services.exe`) inherit the output handles and can outlive the test, and
/// reading a pipe to its end would wait for them.
fn list_one(b: &Binary, wine: Option<&Wine>, dir: &Path, attempt: usize) -> Result<String, String> {
    let label = format!("{} --list", b.executable.display());
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let path = dir.join(format!("list-{}-{}-{attempt}.txt", b.package, b.target));
    let file = std::fs::File::create(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    let status = b.command(wine).args(["--list", "--format", "terse"]).stdout(file).status().map_err(|e| format!("{label}: {e}"))?;
    if !status.success() {
        return Err(format!("{label}: exited with {status}"));
    }
    std::fs::read_to_string(&path).map_err(|e| format!("{label}: exited with {status}; {}: {e}", path.display()))
}

/// A Wine listing that fails (Wine's start-up crash under load, #157) is run once more; only
/// listings retry, test execution never goes through this seam. Output is not judged here:
/// [`parse_list`] already keeps only test lines, so Wine's noise is not a failure.
fn list_with_retry(
    label: &str,
    retry: bool,
    retries: &mut Vec<String>,
    mut attempt: impl FnMut(usize) -> Result<String, String>,
) -> Result<Vec<String>, String> {
    match attempt(1) {
        Ok(output) => Ok(parse_list(&output)),
        Err(first) if retry => {
            retries.push(format!("{label}: listing retried once; first attempt: {first}"));
            attempt(2).map(|output| parse_list(&output)).map_err(|second| format!("first attempt: {first}; second attempt: {second}"))
        }
        Err(error) => Err(error),
    }
}

/// Runs the durability tests of `listing` at the nightly seeds, leaving out `skips`, and returns the
/// tests run, by binary. Selecting none fails, and so does a binary that does not report each selected
/// test as passed: a pass must mean the tests ran.
fn run_durability(listing: &[Binary], wine: Option<&Wine>, skips: &[Skip], logs: &Path) -> Result<Vec<String>, String> {
    let mut ran = Vec::new();
    let mut failures = Vec::new();
    for b in listing {
        let skipped: Vec<&str> = skips.iter().filter(|s| s.package == b.package && s.target == b.target).map(|s| s.test.as_str()).collect();
        let tests: Vec<&String> = b.tests.iter().filter(|t| is_durability_test(t) && !skipped.contains(&t.as_str())).collect();
        if tests.is_empty() {
            continue;
        }
        let mut c = b.command(wine);
        testrun::sanitize(&mut c);
        c.envs(DURABILITY_ENV.iter().copied()).args(["--exact", "--nocapture"]).args(&tests);
        let runner_word = if wine.is_some() { "wine " } else { "" };
        let label = format!("{runner_word}{} ({} {}) --exact --nocapture <{} tests>", b.executable.display(), b.package, b.target, tests.len());
        let log = logs.join(format!("durability-{}-{}-{}.log", if wine.is_some() { "wine" } else { "linux" }, b.package, b.target));
        match testrun::run(c, &label, &log, Some(1)) {
            Ok(t) if t.passed == tests.len() as u64 => {}
            Ok(t) => failures.push(format!("{label}: {} tests selected but {t} (output: {})", tests.len(), log.display())),
            Err(e) => failures.push(e),
        }
        ran.extend(tests.iter().map(|t| format!("{} {}: {t}", b.package, b.target)));
    }
    if ran.is_empty() {
        return Err("no durability test was selected (a module `durability` or `kill`, or a name starting with one of: kill_test, invariant_, in_doubt_outcome, close_barrier)".into());
    }
    if failures.is_empty() { Ok(ran) } else { Err(failures.join("; ")) }
}

pub fn target_installed(target: &str) -> Result<(), String> {
    let rustc = std::env::var_os("RUSTC").unwrap_or_else(|| "rustc".into());
    let out = Command::new(rustc).args(["--print", "sysroot"]).output().map_err(|e| format!("can't run rustc: {e}"))?;
    let sysroot = PathBuf::from(String::from_utf8_lossy(&out.stdout).trim());
    if sysroot.join("lib/rustlib").join(target).is_dir() {
        Ok(())
    } else {
        Err(format!("the {target} standard library is not installed; run `rustup target add {target}`"))
    }
}

/// The first line a tool prints for `args`, or `None` when it can't be run.
pub fn version(program: impl AsRef<OsStr>, args: &[&str]) -> Option<String> {
    let out = Command::new(program).args(args).stdin(Stdio::null()).output().ok().filter(|o| o.status.success())?;
    let text = String::from_utf8_lossy(&out.stdout);
    text.lines().next().map(|l| l.trim().to_string())
}

pub fn git(root: &Path, args: &[&str]) -> Option<String> {
    let out = Command::new("git").args(args).current_dir(root).output().ok().filter(|o| o.status.success())?;
    Some(String::from_utf8_lossy(&out.stdout).trim_end().to_string())
}

fn print_summary(results: &[StepResult], verdict: &Verdict<'_>) {
    println!("\nGATE summary:");
    for r in results {
        let word = match r.outcome {
            Outcome::Pass => "ok   ",
            Outcome::Fail => "FAIL ",
            Outcome::Skipped => "skip ",
        };
        let advisory = if verdict.is_advisory(r) { " (advisory, D107: the Windows box passed)" } else { "" };
        let note = if r.note.is_empty() { String::new() } else { format!(": {}", first_line(&r.note)) };
        println!("  {word} {}{advisory}{note}", r.name);
    }
    println!("  Result: {}", verdict.line());
}

fn first_line(s: &str) -> &str {
    s.lines().next().unwrap_or("")
}

fn secs(d: Option<Duration>) -> String {
    d.map_or_else(|| "-".into(), |d| format!("{:.1} s", d.as_secs_f64()))
}

/// What the gate's report says, from what ran and what it found.
struct ReportInput<'a> {
    run: &'a Run,
    opts: Options,
    plan: &'a Plan,
    results: &'a [StepResult],
    verdict: &'a Verdict<'a>,
    found: &'a Found,
    /// Earlier gates' reports, newest first, for the skip counts.
    previous: &'a [String],
    total: Duration,
}

fn report(root: &Path, input: &ReportInput<'_>) -> String {
    let ReportInput { run, opts, plan, results, verdict, found, previous, total } = *input;
    let mut r = String::new();
    let sha = git(root, &["rev-parse", "HEAD"]).unwrap_or_else(|| "unknown".into());
    let branch = git(root, &["rev-parse", "--abbrev-ref", "HEAD"]).unwrap_or_else(|| "unknown".into());
    let tree = match git(root, select::STATUS) {
        Some(s) if s.is_empty() => "clean".to_string(),
        Some(s) => format!("**dirty** ({} changed or untracked paths: the results are for the working tree, not this commit)", s.lines().count()),
        None => "unknown (git status failed)".into(),
    };
    let date = version("date", &["-u", "+%Y-%m-%d %H:%M:%S UTC"]).unwrap_or_else(|| "unknown".into());
    let command = format!(
        "cargo xtask gate{}{}{}{}",
        if opts.auto { " --auto" } else { "" },
        if opts.durability { " --durability" } else { "" },
        if opts.remote { " --remote" } else { "" },
        if opts.sequential { " --sequential" } else { "" }
    );
    let _ = writeln!(r, "# Local gate report\n");
    let _ = writeln!(r, "- Result: **{}**{}", verdict.word(), verdict.advisory_note());
    let _ = writeln!(r, "- Commit: `{sha}` on `{branch}`, tree {tree}");
    let _ = writeln!(r, "- Date: {date}; total {}", secs(Some(total)));
    let _ = writeln!(r, "- Command: `{command}` (decision D32: the merge gate is local; GitHub-hosted CI is not run)");
    let _ = writeln!(r, "- Order: {}", if found.order.is_empty() { "nothing ran" } else { &found.order });
    let _ = writeln!(r, "- Run: `{}` (logs in `{}`)\n", run.id, run.logs().strip_prefix(root).unwrap_or(&run.logs()).display());

    if opts.auto {
        selection_section(&mut r, plan, results);
    }

    timeline_section(&mut r, results);
    let _ = writeln!(r, "## Toolchains\n");
    let rustc = std::env::var_os("RUSTC").unwrap_or_else(|| "rustc".into());
    let cargo = |args: &[&str]| {
        let out = runner::cargo(root).args(args).output().ok().filter(|o| o.status.success())?;
        String::from_utf8_lossy(&out.stdout).lines().next().map(str::to_string)
    };
    let wine = std::env::var_os("FMC_GATE_WINE").unwrap_or_else(|| "wine".into());
    let wine_ran = passed(results, "wine toolchain");
    let tools = [
        ("rustc", version(&rustc, &["-V"])),
        ("cargo", cargo(&["-V"])),
        ("clippy", cargo(&["clippy", "-V"])),
        ("cargo-deny", cargo(&["deny", "--version"])),
        ("zig", if wine_ran { Zig::find().ok().map(|z| z.version) } else { None }),
        ("wine", if wine_ran { version(&wine, &["--version"]) } else { None }),
    ];
    for (name, v) in tools {
        let _ = writeln!(r, "- {name}: {}", v.unwrap_or_else(|| "not available".into()));
    }

    let _ = writeln!(r, "\n## Steps\n");
    let _ = writeln!(r, "| Step | Result | Time | Command |");
    let _ = writeln!(r, "|---|---|---|---|");
    for s in results {
        let word = match s.outcome {
            Outcome::Pass if s.detail.is_empty() => "pass".to_string(),
            Outcome::Pass => format!("pass ({})", s.detail.replace('|', "\\|")),
            Outcome::Fail if verdict.is_advisory(s) => {
                format!("**FAIL** (advisory, D107: the Windows box passed): {}", first_line(&s.note).replace('|', "\\|"))
            }
            Outcome::Fail => format!("**FAIL**: {}", first_line(&s.note).replace('|', "\\|")),
            Outcome::Skipped => format!("skipped: {}", s.note.replace('|', "\\|")),
        };
        let _ = writeln!(r, "| {} | {word} | {} | `{}` |", s.name, secs(s.duration), s.command.replace('|', "\\|"));
    }

    approvals_section(&mut r, root, results);

    wine_skips_section(&mut r, found, previous);

    if plan.durability {
        let _ = writeln!(r, "\n## Durability tests at nightly seeds\n");
        let env: Vec<String> = DURABILITY_ENV.iter().map(|(k, v)| format!("{k}={v}")).collect();
        let _ = writeln!(r, "Environment: `{}`.\n", env.join(" "));
        for (platform, tests) in &found.selections {
            let _ = writeln!(r, "- {platform}: {} tests: {}", tests.len(), tests.join("; "));
        }
    }

    let _ = writeln!(r, "\n## Coverage\n");
    let _ = writeln!(r, "From the steps' outcomes above.\n");
    for line in coverage(results, plan.durability) {
        let _ = writeln!(r, "- {line}");
    }
    r
}

/// The receipts approved since the base (R4 plan §3.5 rule 7), from the `assets` step's report
/// when that step ran in this run (it removes the old report first).
fn approvals_section(r: &mut String, root: &Path, results: &[StepResult]) {
    let ran = results.iter().find(|s| s.name == "assets").is_some_and(|s| s.outcome != Outcome::Skipped);
    let section = if ran { std::fs::read_to_string(root.join(assets::REPORT)).ok() } else { None };
    match section.as_deref().and_then(assets::new_approvals_section) {
        Some(text) => {
            let _ = writeln!(r, "\n{text}\n\nFrom `{}`, which has every rule's verdict.", assets::REPORT);
        }
        None => {
            let why = if ran { "the assets step wrote no report (it could not run)" } else { "the assets step did not run" };
            let _ = writeln!(r, "\n{}\n\n- Not listed: {why}.", assets::NEW_APPROVALS);
        }
    }
}

/// How many changed paths the selection section lists one by one.
const LISTED_PATHS: usize = 200;

/// `--auto`'s choice: the base and head compared, the class and why, every changed path with its rule,
/// and every step, selected or omitted, with its reason.
fn selection_section(r: &mut String, plan: &Plan, results: &[StepResult]) {
    let _ = writeln!(r, "## Selection (`--auto`)\n");
    let Some(s) = &plan.selection else {
        let why = results.iter().find(|s| s.name == "selection").map_or("unknown", |s| s.note.as_str());
        let _ = writeln!(r, "- **No selection**: {why}. The gate fails: a comparison that can't be trusted never selects fewer steps.\n");
        return;
    };
    let _ = writeln!(r, "- Base: `{}` (`{}`, fetched in this run)", s.base, select::BASE_REF);
    let _ = writeln!(r, "- Head: `{}` (`HEAD` of a clean tree)", s.head);
    let _ = writeln!(r, "- Selected: **{}**", s.reason());
    let _ = writeln!(r, "- Rules: `xtask/src/select.rs` (`FULL_PATHS`, `FULL_FILE_NAMES`, `FULL_DIR_NAMES`, `DOCS_STEPS`); the most conservative class wins");
    let _ = writeln!(r, "- Changed paths ({}; a rename or copy by both names):", s.paths.len());
    for p in s.paths.iter().take(LISTED_PATHS) {
        let _ = writeln!(r, "  - `{}` `{}`: {} ({})", p.status, p.path, p.class.describe(), p.rule);
    }
    if s.paths.len() > LISTED_PATHS {
        let _ = writeln!(r, "  - … and {} more", s.paths.len() - LISTED_PATHS);
    }
    let _ = writeln!(r, "- Steps:");
    for step in results {
        match step.outcome {
            Outcome::Skipped if step.note.starts_with("omitted by --auto") => {
                let _ = writeln!(r, "  - {}: omitted ({})", step.name, step.note.trim_start_matches("omitted by --auto: "));
            }
            _ => {
                let _ = writeln!(r, "  - {}: selected ({})", step.name, s.class.describe());
            }
        }
    }
    let _ = writeln!(r);
}

/// A skipped test as (package, target, test).
type SkipName = (String, String, String);

/// The commit of an earlier report and the skips of its `## Wine skips` section.
fn previous_skips(report: &str) -> Option<(String, BTreeSet<SkipName>)> {
    let commit = report.lines().find_map(|l| l.strip_prefix("- Commit: `")).and_then(|l| l.split('`').next()).unwrap_or("unknown").to_string();
    let start = report.find("\n## Wine skips")?;
    let section = &report[start + 1..];
    let section = section[1..].find("\n## ").map_or(section, |i| &section[..i + 1]);
    let mut skips = BTreeSet::new();
    for line in section.lines() {
        let Some(rest) = line.strip_prefix("- `") else { continue };
        let fields: Vec<&str> = rest.splitn(6, '`').collect();
        // "- `package` `target` `test`: why"
        if fields.len() == 6 && fields[1] == " " && fields[3] == " " && fields[5].starts_with(':') {
            skips.insert((fields[0].to_string(), fields[2].to_string(), fields[4].to_string()));
        }
    }
    Some((commit, skips))
}

/// The Wine skips: why, the counts per binary against the previous gate, and each skip.
fn wine_skips_section(r: &mut String, found: &Found, previous: &[String]) {
    let _ = writeln!(r, "\n## Wine skips\n");
    let _ = writeln!(
        r,
        "Skipped by name under Wine only (`--skip <test> --exact`): every test whose last `::` component starts with `gpu_`, found in \
         each binary's listing (the rule), and the entries of `WINE_SKIPS` in `xtask/src/gate.rs`. Each still runs on Linux, and the \
         test code is unchanged. Whether a `gpu_` test really needs an adapter can't be checked statically: a test misnamed `gpu_` is \
         skipped here, and the counts below are where a review sees it.\n"
    );
    for retry in &found.listing_retries {
        let _ = writeln!(r, "- Listing retry: {retry}");
    }
    if !found.listing_retries.is_empty() {
        let _ = writeln!(r);
    }
    let Some(skips) = &found.skips else {
        let _ = writeln!(r, "Not listed: the Wine listing did not run, so nothing was skipped and the Wine tests did not run. `WINE_SKIPS`:\n");
        for s in WINE_SKIPS {
            let _ = writeln!(r, "- `{}` `{}` `{}` (not applied): {}", s.package, s.target, s.test, s.why);
        }
        return;
    };
    // The newest earlier report that skipped anything under Wine.
    let prev = previous.iter().filter_map(|p| previous_skips(p)).find(|(_, skips)| !skips.is_empty());
    let mut counts: BTreeMap<(&str, &str), (usize, usize, usize)> = BTreeMap::new();
    for (p, t) in &found.binaries {
        counts.entry((p, t)).or_default();
    }
    for s in skips {
        let c = counts.entry((&s.package, &s.target)).or_default();
        if s.by_rule { c.0 += 1 } else { c.1 += 1 }
    }
    if let Some((_, old)) = &prev {
        for (p, t, _) in old {
            if let Some(c) = counts.get_mut(&(p.as_str(), t.as_str())) {
                c.2 += 1;
            }
        }
    }
    match &prev {
        Some((commit, _)) => {
            let _ = writeln!(r, "Per binary, against the previous gate's report here (commit `{commit}`):\n");
        }
        None => {
            let _ = writeln!(r, "Per binary (no previous gate report with Wine skips to compare with):\n");
        }
    }
    let _ = writeln!(r, "| Package | Target | `gpu_` rule | `WINE_SKIPS` | Previous gate | Change |");
    let _ = writeln!(r, "|---|---|---|---|---|---|");
    for ((p, t), (rule, hand, before)) in counts.iter().filter(|(_, c)| c.0 + c.1 + c.2 > 0) {
        let (was, change) = match &prev {
            Some(_) => (before.to_string(), format!("{:+}", (rule + hand) as i64 - *before as i64)),
            None => ("-".into(), "-".into()),
        };
        let _ = writeln!(r, "| `{p}` | `{t}` | {rule} | {hand} | {was} | {change} |");
    }
    if let Some((_, old)) = &prev {
        let now: BTreeSet<SkipName> = skips.iter().map(|s| (s.package.clone(), s.target.clone(), s.test.clone())).collect();
        let added: Vec<String> = now.difference(old).map(|(p, t, n)| format!("`{p}` `{t}` `{n}`")).collect();
        let dropped: Vec<String> = old.difference(&now).map(|(p, t, n)| format!("`{p}` `{t}` `{n}`")).collect();
        let _ = writeln!(r, "\nSkipped now but not by the previous gate: {}.", if added.is_empty() { "none".into() } else { added.join(", ") });
        let _ = writeln!(r, "Skipped by the previous gate but not now: {}.", if dropped.is_empty() { "none".into() } else { dropped.join(", ") });
    }
    let _ = writeln!(r, "\nThe `gpu_` rule's reason: {GPU_UNDER_WINE}.\n");
    for s in skips {
        let why = if s.by_rule { "the `gpu_` rule" } else { s.why };
        let _ = writeln!(r, "- `{}` `{}` `{}`: {why}", s.package, s.target, s.test);
    }
}

/// When each step ran, and which others ran at the same time.
fn timeline_section(out: &mut String, results: &[StepResult]) {
    let Some(origin) = results.iter().filter_map(|s| s.started).min() else { return };
    let _ = writeln!(out, "## When each step ran\n\nIn seconds since the first step began.\n");
    let _ = writeln!(out, "| Step | From | To | Beside it |\n|---|---:|---:|---|");
    for step in results {
        let (Some(start), Some(duration)) = (step.started, step.duration) else { continue };
        let end = start + duration;
        let beside: Vec<_> = results
            .iter()
            .filter(|other| !std::ptr::eq(*other, step))
            .filter_map(|other| {
                let other_start = other.started?;
                let other_end = other_start + other.duration?;
                (start < other_end && other_start < end).then_some(other.name.as_str())
            })
            .collect();
        let _ = writeln!(
            out,
            "| {} | {:.2} | {:.2} | {} |",
            step.name,
            start.duration_since(origin).as_secs_f64(),
            end.duration_since(origin).as_secs_f64(),
            beside.join(", ")
        );
    }
    out.push('\n');
}

/// What a step's outcome says was covered: passed (with what it found), failed, or not run and why.
fn outcome_of(results: &[StepResult], name: &str) -> String {
    match results.iter().find(|s| s.name == name) {
        Some(s) => match s.outcome {
            Outcome::Pass if s.detail.is_empty() => "passed".into(),
            Outcome::Pass => format!("passed ({})", s.detail),
            Outcome::Fail => format!("**FAILED** ({})", first_line(&s.note)),
            Outcome::Skipped => format!("not run ({})", s.note),
        },
        None => "not run (not in this gate run)".into(),
    }
}

fn passed(results: &[StepResult], name: &str) -> bool {
    results.iter().any(|s| s.name == name && s.outcome == Outcome::Pass)
}

/// The coverage statements of the report, each derived from the outcome of the step that gives it.
fn coverage(results: &[StepResult], durability: bool) -> Vec<String> {
    let mut lines = vec![
        format!("Linux tests (`cargo test --workspace`): {}.", outcome_of(results, "test")),
        format!("xtask tests: {}.", outcome_of(results, "xtask tests")),
        format!("Release-only tests (`cargo test --release`, the {} in `RELEASE_TESTS`): {}.", RELEASE_TESTS.len(), outcome_of(results, RELEASE_STEP)),
        format!("Windows build and lints (`x86_64-pc-windows-msvc` clippy): {}.", outcome_of(results, "clippy (windows)")),
        format!("macOS build and lints (`aarch64-apple-darwin` clippy): {}.", outcome_of(results, "clippy (macos)")),
    ];
    lines.push(match results.iter().find(|s| s.name == "remote (macos)") {
        Some(_) => format!("{}: {}.", remote::coverage_label(remote::BoxKind::Mac), outcome_of(results, "remote (macos)")),
        None => "macOS tests: not run (no `--remote`; there is no macOS machine here).".to_string(),
    });
    lines.push(match results.iter().find(|s| s.name == "remote (windows)") {
        Some(_) => format!("{}: {}.", remote::coverage_label(remote::BoxKind::Win), outcome_of(results, "remote (windows)")),
        None => "Windows tests on real Windows and NTFS: not run (no `--remote`).".to_string(),
    });
    let wine = outcome_of(results, "test (windows, wine)");
    lines.push(if passed(results, "test (windows, wine)") {
        format!(
            "Windows tests: {wine}, under Wine on a Linux file system, with the Wine skips above. Real Windows and NTFS (file locking, \
             rename, sync and delete semantics) not covered."
        )
    } else {
        format!("Windows tests: {wine}.")
    });
    // Wine left out after the box passed (D119): the box's tests held them.
    let windows = match results.iter().find(|s| s.name == WINE_TESTS) {
        Some(s) if s.outcome == Outcome::Skipped && s.note == WINE_NOT_NEEDED => "passed, on the Windows box",
        _ => word(results, WINE_TESTS),
    };
    lines.push(format!("Durability tests at their default seeds: part of the Linux tests ({}) and the Windows tests ({windows}).", word(results, "test")));
    if durability || results.iter().any(|s| s.name == "durability (linux)") {
        lines.push(format!("Durability tests at nightly seeds, Linux: {}.", outcome_of(results, "durability (linux)")));
        lines.push(format!("Durability tests at nightly seeds, Windows under Wine: {}.", outcome_of(results, "durability (windows, wine)")));
    } else {
        lines.push("Durability tests at nightly seeds: not run (this run had no `--durability`).".into());
    }
    lines
}

/// One word for a step's outcome.
fn word(results: &[StepResult], name: &str) -> &'static str {
    match results.iter().find(|s| s.name == name).map(|s| s.outcome) {
        Some(Outcome::Pass) => "passed",
        Some(Outcome::Fail) => "FAILED",
        Some(Outcome::Skipped) | None => "not run",
    }
}

#[cfg(test)]
mod tests {

    // Our synthetic failing scripts exercise dispatch and diagnostics without building packages.
    #[cfg(target_os = "linux")]
    #[test]
    fn packaging_failures_reach_ci_and_full_auto_gates() {
        let root = std::env::temp_dir().join(format!("fmc-packaging-dispatch-{}", std::process::id()));
        std::fs::create_dir_all(root.join("packaging/macos")).unwrap();
        std::fs::write(root.join("packaging/tests.sh"), "echo shell-fixture-failed >&2\nexit 1\n").unwrap();
        std::fs::write(
            root.join("packaging/macos/test_failure.py"),
            "import unittest\nclass Broken(unittest.TestCase):\n    def test_failure(self):\n        self.fail('macos-fixture-failed')\n",
        )
        .unwrap();
        let mut checks = crate::checks(&root, root.join("logs"), assets::Base::NotGiven);
        let check = checks.iter_mut().find(|c| c.name == "packaging").expect("ci must run packaging");
        for path in ["packaging/tests.sh", "crates/gpu/src/lib.rs"] {
            let change = select::Change { modes: ["100644".into(), "100644".into()], status: 'M', paths: vec![path.into()] };
            let selection = select::select(&"1".repeat(40), &"2".repeat(40), true, false, &[change]).unwrap();
            assert_ne!(selection.class, Class::Docs);
            let plan = Plan::new(Options { auto: true, durability: false, remote: false, sequential: false }, Some(selection));
            assert!(plan.omitted(&check.name).is_none(), "{path}");
        }
        let error = (check.run)().unwrap_err();
        assert!(error.contains("shell-fixture-failed"), "{error}");
        assert!(error.contains("macos-fixture-failed"), "{error}");
        assert!(!root.join("packaging/macos/__pycache__").exists());
        std::fs::remove_dir_all(&root).unwrap();
    }
    use super::*;

    #[test]
    fn scheduling_prepares_before_overlap_and_sequential_restores_local_first() {
        for parallel in [false, true] {
            let (trace, traced) = mpsc::channel();
            let (entered, waiting) = mpsc::channel();
            let (release, released) = mpsc::channel();
            let (prep_trace, local_trace, remote_trace) = (trace.clone(), trace.clone(), trace);
            let remote = scheduled(
                &mut (),
                parallel,
                move |_| {
                    prep_trace.send("prepare").unwrap();
                    Err::<(), _>("Windows preparation failed")
                },
                move |_| {
                    if parallel {
                        waiting.recv_timeout(Duration::from_secs(60)).unwrap();
                    }
                    local_trace.send("local failed").unwrap();
                    release.send(()).unwrap();
                },
                move |prepared| {
                    remote_trace.send("remote").unwrap();
                    if parallel {
                        entered.send(()).unwrap();
                    }
                    released.recv_timeout(Duration::from_secs(60)).unwrap();
                    prepared
                },
            )
            .0
            .unwrap();
            assert!(remote.is_err(), "preparation failure is reported independently");
            let trace: Vec<&str> = traced.iter().collect();
            let at = |name| trace.iter().position(|v| *v == name).unwrap();
            assert!(at("prepare") < at("remote"));
            assert_eq!(at("prepare") < at("local failed"), parallel);
            assert_eq!(at("remote") < at("local failed"), parallel);
        }
    }

    #[test]
    fn the_timeline_reports_real_intersections() {
        let start = Instant::now();
        let local = StepResult { started: Some(start), duration: Some(Duration::from_secs(10)), ..result("test", Outcome::Fail) };
        let win =
            StepResult { started: Some(start + Duration::from_secs(3)), duration: Some(Duration::from_secs(8)), ..result("remote (windows)", Outcome::Pass) };
        let wine =
            StepResult { started: Some(start + Duration::from_secs(11)), duration: Some(Duration::from_secs(1)), ..result("Wine stand-in", Outcome::Pass) };
        let mut report = String::new();
        timeline_section(&mut report, &[local, win, wine]);
        let local_row = report.lines().find(|line| line.starts_with("| test |")).unwrap();
        assert!(local_row.contains("remote (windows)") && !local_row.contains("Wine stand-in"));
    }

    #[test]
    fn remote_and_local_results_survive_failure_on_either_side() {
        for local_fails in [false, true] {
            let (started, running) = mpsc::channel();
            let (release, released) = mpsc::channel();
            let local_result = std::cell::Cell::new(None);
            let remote = alongside(
                move || {
                    started.send(()).unwrap();
                    released.recv_timeout(Duration::from_secs(60)).unwrap();
                    if local_fails { Ok("remote passed") } else { Err("remote failed") }
                },
                || {
                    running.recv_timeout(Duration::from_secs(60)).unwrap();
                    local_result.set(Some(!local_fails));
                    release.send(()).unwrap();
                },
            )
            .unwrap();
            assert_eq!(local_result.get(), Some(!local_fails));
            assert_eq!(remote.is_err(), !local_fails);
        }
    }

    #[test]
    fn source_changes_without_a_head_change_invalidate_a_phase() {
        let root = std::env::temp_dir().join(format!("gate-source-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("target")).unwrap();
        let call = |args: &[&str]| {
            let out = Command::new("git").current_dir(&root).args(args).output().unwrap();
            assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        };
        call(&["init", "-q"]);
        std::fs::write(root.join("source"), "original").unwrap();
        std::fs::write(root.join(".gitignore"), "/target/\n").unwrap();
        call(&["add", "source", ".gitignore"]);
        call(&["-c", "user.name=Gate test", "-c", "user.email=gate@example.invalid", "commit", "-qm", "fixture"]);
        let head = git(&root, &["rev-parse", "HEAD"]).unwrap();
        let stamps = Stamps::of(&root).unwrap();
        std::fs::write(root.join("target/built"), "a build writes here").unwrap();
        assert_eq!((verify_source(&root, &head), stamps.verify(&root)), (Ok(()), Ok(())));

        std::fs::write(root.join("source"), "edited").unwrap();
        assert!(verify_source(&root, &head).unwrap_err().contains("source"));
        // Taken back, with its old time too: git finds nothing, but a build may have read the edit.
        std::fs::write(root.join("source"), "original").unwrap();
        #[cfg(unix)]
        std::fs::File::options().write(true).open(root.join("source")).unwrap().set_modified(UNIX_EPOCH).unwrap();
        assert_eq!(verify_source(&root, &head), Ok(()));
        assert!(stamps.verify(&root).unwrap_err().contains("source"));

        std::fs::write(root.join("new"), "untracked").unwrap();
        assert!(verify_source(&root, &head).is_err());
        assert!(verify_source(&root, &"0".repeat(40)).unwrap_err().contains("HEAD moved"));
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn durability_tests_are_found_by_module_or_name_and_lookalikes_are_not() {
        for t in [
            "kill::kill_test",
            "kill::kill_test_real_process_child",
            "invariants::invariant_a_ack_after_registration",
            "books::invariant_c_exactly_once",
            "books::in_doubt_outcome",
            "publication::in_doubt_outcome_survives_a_fault_at_every_step_of_the_resolution",
            "close::close_barrier_terminates",
            "durability::lock_refuses_a_second_writer",
        ] {
            assert!(is_durability_test(t), "{t}");
        }
        for t in ["durable_write::a_save_never_touches_files_it_did_not_create", "fs::killer_feature", "invariants::helper_is_fine", "durability"] {
            assert!(!is_durability_test(t), "{t}");
        }
    }

    #[test]
    fn an_empty_release_list_fails_before_anything_is_built() {
        assert!(release_binaries(&[]).is_err());
        let entry = |package: &'static str, target: &'static str, test: &'static str| ReleaseTest { package, target, test };
        let two = [entry("p", "it", "a"), entry("p", "it", "b"), entry("q", "lib", "c")];
        assert_eq!(release_binaries(&two).unwrap().len(), 2, "one build per binary");
    }

    #[test]
    fn the_release_build_turns_assertions_off_whatever_is_inherited_and_checks_cargo_says_so() {
        let t = ReleaseTest { package: "p", target: "it", test: "a" };
        let c = release_build_command(Path::new("."), &t);
        let env: BTreeMap<&OsStr, Option<&OsStr>> = c.get_envs().collect();
        for key in ["CARGO_PROFILE_RELEASE_DEBUG_ASSERTIONS", "CARGO_PROFILE_RELEASE_OVERFLOW_CHECKS"] {
            assert_eq!(env.get(OsStr::new(key)).copied().flatten(), Some(OsStr::new("false")), "{key} is not set off");
        }
        let artifact = |debug: bool, overflow: bool| {
            format!(
                r#"{{"reason":"compiler-artifact","manifest_path":"/x/p/Cargo.toml","executable":"/x/t/it","profile":{{"test":true,"debug_assertions":{debug},"overflow_checks":{overflow}}}}}"#
            )
        };
        assert_eq!(release_artifact(&artifact(false, false), Path::new("/")).unwrap(), (PathBuf::from("/x/t/it"), PathBuf::from("/x/p")));
        assert!(release_artifact(&artifact(true, false), Path::new("/")).is_err(), "debug assertions on pass");
        assert!(release_artifact(&artifact(false, true), Path::new("/")).is_err(), "overflow checks on pass");
    }

    #[test]
    fn a_release_test_must_name_exactly_one_listed_test_of_its_binary() {
        let listing = [binary("p", "it", &["a::one", "a::one_more"]), binary("q", "lib", &["b::two"])];
        let entry = |package: &'static str, target: &'static str, test: &'static str| ReleaseTest { package, target, test };
        let ok = [entry("p", "it", "a::one"), entry("q", "lib", "b::two")];
        assert_eq!(
            release_selection(&ok, &listing).unwrap(),
            [vec!["a::one".to_string()], vec!["b::two".to_string()]],
            "a prefix of another test is still one"
        );
        for (what, bad) in [
            ("a test not listed", entry("p", "it", "a::none")),
            ("a module, not a test", entry("p", "it", "a")),
            ("another binary's test", entry("p", "it", "b::two")),
            ("a binary not built", entry("r", "it", "a::one")),
        ] {
            assert!(release_selection(&[bad], &listing).is_err(), "{what} is accepted");
        }
        assert!(release_selection(&[entry("p", "it", "a::one"), entry("p", "it", "a::one")], &listing).is_err(), "an entry twice is accepted");
    }

    fn result(name: &str, outcome: Outcome) -> StepResult {
        let note = if outcome == Outcome::Pass { String::new() } else { "the Wine toolchain failed".into() };
        StepResult { name: name.into(), outcome, duration: None, started: None, command: String::new(), note, detail: String::new() }
    }

    #[test]
    fn a_wine_failure_fails_the_gate_unless_the_windows_box_passed_every_part_of_this_run() {
        let blocks = |v: &Verdict<'_>, step: &str| v.failed.iter().any(|s| s.name == step) && v.advisory.is_empty();
        for durability in [false, true] {
            for wine in ["test (windows, wine)", "durability (windows, wine)"] {
                let results = [result("test", Outcome::Pass), result(wine, Outcome::Fail), result("remote (windows)", Outcome::Pass)];
                // The box did not stand in for Wine: Wine blocks as it always has.
                for win in [WinBox::NotRun, WinBox::Skipped, WinBox::Failed] {
                    assert!(blocks(&verdict(&results, win, durability), wine), "{wine}, {win:?}, durability {durability}");
                }
                // The box passed everything this run asked of it: the failure is shown, and does not fail the gate.
                let v = verdict(&results, WinBox::Passed { durability: true }, durability);
                assert!(v.failed.is_empty() && v.advisory.iter().any(|s| s.name == wine), "{wine}, durability {durability}");
                assert!(v.line().starts_with("PASS") && v.line().contains("Wine advisory") && v.line().contains("D107"), "{}", v.line());
                // A box whose run lacked the durability tests this run has (partial) does not stand in for Wine.
                let partial = verdict(&results, WinBox::Passed { durability: false }, durability);
                assert_eq!(blocks(&partial, wine), durability, "{wine}, durability {durability}");
            }
        }
    }

    #[test]
    fn only_the_wine_test_steps_are_ever_advisory_and_a_wine_pass_changes_nothing() {
        let win = WinBox::Passed { durability: true };
        for other in ["test", "wine toolchain", "wine skips", "commit unchanged", "remote (macos)"] {
            let results = [result(other, Outcome::Fail), result("test (windows, wine)", Outcome::Fail)];
            let v = verdict(&results, win, true);
            assert!(v.failed.iter().any(|s| s.name == other) && !v.advisory.iter().any(|s| s.name == other), "{other}");
            assert!(
                v.line().starts_with("FAIL") && v.line().contains("Wine advisory"),
                "the other failure still fails, and the Wine one is still named: {}",
                v.line()
            );
        }
        let passing = [result("test", Outcome::Pass), result("test (windows, wine)", Outcome::Pass), result("durability (windows, wine)", Outcome::Pass)];
        for w in [WinBox::NotRun, WinBox::Failed, win] {
            let v = verdict(&passing, w, true);
            assert!(v.failed.is_empty() && v.advisory.is_empty() && !v.line().contains("advisory"), "{w:?}: {}", v.line());
        }
    }

    #[test]
    fn the_windows_box_counts_as_passed_only_when_it_passed_at_this_commit_uncancelled() {
        let commit = "c".repeat(40);
        let failed = remote::RemoteRun::failed(remote::BoxKind::Win, true, &commit, "durability: 1 failed".into(), Duration::ZERO);
        let tally = Some(testrun::Tally { binaries: 1, passed: 3, failed: 0, ignored: 0 });
        let passed = remote::RemoteRun { status: remote::Status::Passed, tests: tally, durability_tests: Some((1, tally)), ..failed.clone() };
        assert_eq!(WinBox::of(&passed, &commit, false), WinBox::Passed { durability: true });
        // Its tests passed but its durability tests failed: the box's run failed.
        assert_eq!(WinBox::of(&remote::RemoteRun { tests: tally, ..failed.clone() }, &commit, false), WinBox::Failed);
        assert_eq!(WinBox::of(&passed, &"d".repeat(40), false), WinBox::Failed, "another commit");
        assert_eq!(WinBox::of(&passed, &commit, true), WinBox::Failed, "cancelled");
        let skipped = remote::RemoteRun { status: remote::Status::Skipped("not on network".into()), ..failed.clone() };
        assert_eq!(WinBox::of(&skipped, &commit, false), WinBox::Skipped);
        let no_durability = remote::RemoteRun { durability_tests: None, ..passed };
        assert_eq!(WinBox::of(&no_durability, &commit, false), WinBox::Passed { durability: false });
    }

    /// Runs a Wine test step through [`wine_fallback`] with a Wine that fails, and the gate's verdict on
    /// it beside the Windows box's step; also whether Wine was started.
    fn fallback(name: &str, win: Option<WinBox>, durability: bool) -> (bool, Outcome, String, bool) {
        let mut started = false;
        let step = wine_fallback(name, win, durability, || {
            started = true;
            result(name, Outcome::Fail)
        });
        let box_outcome = if matches!(win, Some(WinBox::Passed { .. })) { Outcome::Pass } else { Outcome::Fail };
        let results = [result("test", Outcome::Pass), result("remote (windows)", box_outcome), step];
        let v = verdict(&results, win.unwrap_or_default(), durability);
        let blocks = v.failed.iter().any(|s| s.name == name);
        (started, results[2].outcome, results[2].note.clone(), blocks)
    }

    #[test]
    fn with_the_boxes_wine_does_not_run_after_a_windows_box_that_passed_and_is_never_a_pass() {
        for durability in [false, true] {
            for name in wine_test_steps(durability) {
                // A box that ran no durability tests answers for a run that has none (the common case).
                let passed: &[WinBox] = if durability {
                    &[WinBox::Passed { durability: true }]
                } else {
                    &[WinBox::Passed { durability: true }, WinBox::Passed { durability: false }]
                };
                for &win in passed {
                    let (started, outcome, note, blocks) = fallback(name, Some(win), durability);
                    assert!(!started, "{name}: Wine started although the box passed ({win:?}, durability {durability})");
                    assert!(outcome == Outcome::Skipped && !blocks, "{name}: a step that did not run neither passes nor fails ({win:?})");
                    assert!(note.contains("D119"), "{name}: {note}");
                }
                // A box that passed without the durability tests this run has does not answer for them.
                if durability {
                    let (started, outcome, _, blocks) = fallback(name, Some(WinBox::Passed { durability: false }), durability);
                    assert!(started && outcome == Outcome::Fail && blocks, "{name}: a box without its durability part leaves Wine to stand in, and block");
                }
            }
        }
    }

    #[test]
    fn with_the_boxes_wine_stands_in_and_blocks_when_the_windows_box_did_not_pass() {
        for durability in [false, true] {
            for name in [WINE_TESTS, WINE_DURABILITY] {
                for win in [WinBox::NotRun, WinBox::Skipped, WinBox::Failed] {
                    let (started, outcome, _, blocks) = fallback(name, Some(win), durability);
                    assert!(started && outcome == Outcome::Fail && blocks, "{name}, {win:?}, durability {durability}");
                }
            }
        }
    }

    #[test]
    fn without_the_boxes_wine_runs_and_blocks_as_before() {
        for durability in [false, true] {
            for name in [WINE_TESTS, WINE_DURABILITY] {
                let (started, outcome, note, blocks) = fallback(name, None, durability);
                // What Wine returned is the step, unchanged, and its failure fails the gate.
                assert!(started && outcome == Outcome::Fail && blocks && !note.contains("D119"), "{name}, durability {durability}");
            }
        }
    }

    #[test]
    fn the_steps_after_the_boxes_are_every_wine_test_step_the_run_has() {
        let with = wine_test_steps(true);
        assert!(WINE_ADVISORY.iter().all(|(n, _)| with.contains(n)), "with durability, both Wine steps stand in: {with:?}");
        let without = wine_test_steps(false);
        assert!(without.contains(&WINE_TESTS) && !without.contains(&WINE_DURABILITY), "{without:?}");
    }

    #[test]
    fn coverage_claims_only_what_the_steps_did() {
        let ran = |wine: Outcome| coverage(&[result("test", Outcome::Pass), result("test (windows, wine)", wine)], false).join("\n");
        assert!(ran(Outcome::Pass).contains("under Wine"));
        for outcome in [Outcome::Skipped, Outcome::Fail] {
            let text = ran(outcome);
            assert!(!text.contains("under Wine on a Linux"), "{text}");
            assert!(text.contains("Windows tests: not run") || text.contains("Windows tests: **FAILED**"), "{text}");
            assert!(!text.contains("Windows tests (passed"), "{text}");
        }
        // Only a Wine step skipped because the box passed (D119) credits the box with the Windows tests.
        let skip = |note: &str| {
            let step = StepResult { note: note.into(), ..result(WINE_TESTS, Outcome::Skipped) };
            coverage(&[result("test", Outcome::Pass), result("remote (windows)", Outcome::Pass), step], false).join("\n")
        };
        assert!(skip(WINE_NOT_NEEDED).contains("Windows tests (passed, on the Windows box)"), "{}", skip(WINE_NOT_NEEDED));
        let other = skip("the Wine toolchain or skip check failed");
        assert!(!other.contains("Windows tests (passed") && other.contains("Windows tests (not run)"), "{other}");
        let none = coverage(&[], true).join("\n");
        assert!(!none.contains("passed"), "nothing ran, so nothing passed: {none}");
    }

    fn binary(package: &str, target: &str, tests: &[&str]) -> Binary {
        Binary {
            package: package.into(),
            target: target.into(),
            harness: true,
            executable: PathBuf::new(),
            dir: PathBuf::new(),
            tests: tests.iter().map(|t| t.to_string()).collect(),
        }
    }

    const PLATFORM_SKIP: &str = "fs::files_are_created_once_appended_to_and_removed";

    #[test]
    fn under_wine_every_listed_gpu_test_is_skipped_by_its_last_component_and_nothing_else() {
        let listing = [
            binary("fantasymapcraft-gpu", "it", &["compositor::gpu_static_runs", "gpu::reads_back", "wet::gpu_shared"]),
            binary("fantasymapcraft-testkit", "it", &["parity::gpu_parity", "wet::gpu_shared", "parity::delta"]),
            binary("fantasymapcraft-platform", "it", &[PLATFORM_SKIP, "fs::other"]),
        ];
        let skips = wine_skips(&listing).unwrap();
        let names: Vec<(&str, &str, bool)> = skips.iter().map(|s| (s.package.as_str(), s.test.as_str(), s.by_rule)).collect();
        assert_eq!(
            names,
            [
                ("fantasymapcraft-gpu", "compositor::gpu_static_runs", true),
                ("fantasymapcraft-gpu", "wet::gpu_shared", true),
                ("fantasymapcraft-testkit", "parity::gpu_parity", true),
                ("fantasymapcraft-testkit", "wet::gpu_shared", true),
                ("fantasymapcraft-platform", PLATFORM_SKIP, false),
            ]
        );
        // A name skips it in every binary that lists it, so it is passed once.
        let args = skip_args(&skips, None);
        assert_eq!(args.iter().filter(|a| *a == "wet::gpu_shared").count(), 1, "{args:?}");
        assert!(!args.iter().any(|a| a == "gpu::reads_back" || a == "parity::delta"), "{args:?}");
    }

    #[test]
    fn a_hand_skip_must_name_exactly_one_listed_test() {
        let missing = [binary("fantasymapcraft-platform", "it", &["fs::other"])];
        assert!(wine_skips(&missing).is_err());
        let twice = [binary("fantasymapcraft-platform", "it", &[PLATFORM_SKIP]), binary("fantasymapcraft-journal", "it", &[PLATFORM_SKIP])];
        assert!(wine_skips(&twice).unwrap_err().contains("fantasymapcraft-journal"), "a name found elsewhere would skip more than is listed");
    }

    #[test]
    fn skip_counts_per_binary_are_compared_with_the_previous_gates_report() {
        let previous = "# Local gate report\n\n- Result: **PASS**\n- Commit: `abc` on `main`, tree clean\n\n## Wine skips\n\nWhy.\n\n\
            - `fantasymapcraft-gpu` `it` `a::gpu_one`: needs a GPU\n- `fantasymapcraft-gpu` `it` `a::gpu_gone`: needs a GPU\n\
            - `fantasymapcraft-platform` `it` `fs::x`: Wine\n\n## Coverage\n\n- `fantasymapcraft-gpu` `it` `a::gpu_not_a_skip`: other section\n";
        let skip = |package: &str, test: &str, by_rule: bool| Skip { package: package.into(), target: "it".into(), test: test.into(), why: "w", by_rule };
        let found = Found {
            skips: Some(vec![
                skip("fantasymapcraft-gpu", "a::gpu_one", true),
                skip("fantasymapcraft-gpu", "a::gpu_new", true),
                skip("fantasymapcraft-gpu", "a::gpu_newer", true),
                skip("fantasymapcraft-platform", "fs::x", false),
            ]),
            binaries: vec![("fantasymapcraft-gpu".into(), "it".into()), ("fantasymapcraft-platform".into(), "it".into())],
            ..Found::default()
        };
        let mut text = String::new();
        let empty = "# Local gate report\n\n- Commit: `xyz`\n\n## Wine skips\n\nNot listed.\n".to_string();
        wine_skips_section(&mut text, &found, &[empty, previous.to_string()]);
        let row = |p: &str| text.lines().find(|l| l.starts_with(&format!("| `{p}`"))).unwrap_or_default().to_string();
        assert!(row("fantasymapcraft-gpu").ends_with("| 3 | 0 | 2 | +1 |"), "{text}");
        assert!(row("fantasymapcraft-platform").ends_with("| 0 | 1 | 1 | +0 |"), "{text}");
        assert!(text.contains("commit `abc`"), "{text}");
        let added = text.lines().find(|l| l.starts_with("Skipped now but not")).unwrap();
        assert!(added.contains("a::gpu_new") && added.contains("a::gpu_newer") && !added.contains("a::gpu_one"), "{added}");
        let dropped = text.lines().find(|l| l.starts_with("Skipped by the previous gate")).unwrap();
        assert!(dropped.contains("a::gpu_gone") && !dropped.contains("gpu_not_a_skip"), "{dropped}");
        // This report reads back as the next gate's previous report, with the same skips.
        let (_, again) = previous_skips(&format!("# Local gate report\n\n- Commit: `def`\n{text}")).unwrap();
        assert_eq!(again.len(), 4);
    }

    #[test]
    fn wine_listing_retries_once_and_reports_the_first_failure() {
        let mut found = Found::default();
        let result = step("wine skips", "fake --list", || {
            let tests = list_with_retry("fake.exe --list", true, &mut found.listing_retries, |attempt| {
                if attempt == 1 { Err("exited with exit status: 1".into()) } else { Ok("a::gpu_test: test\n".into()) }
            })?;
            assert_eq!(tests, ["a::gpu_test"]);
            Ok(String::new())
        });
        assert!(result.outcome == Outcome::Pass);
        let mut report = String::new();
        wine_skips_section(&mut report, &found, &[]);
        assert!(report.contains("fake.exe --list") && report.contains("first attempt: exited with exit status: 1"), "{report}");
    }

    #[test]
    fn a_native_listing_is_not_retried() {
        let (mut retries, mut calls) = (Vec::new(), 0);
        assert!(
            list_with_retry("native --list", false, &mut retries, |_| {
                calls += 1;
                Err("failed".into())
            })
            .is_err()
        );
        assert_eq!(calls, 1);
        assert!(retries.is_empty());
    }

    #[test]
    fn wine_listing_stops_after_two_failures_and_names_both() {
        let mut retries = Vec::new();
        let mut calls = Vec::new();
        let result = step("wine skips", "fake --list", || {
            list_with_retry("fake.exe --list", true, &mut retries, |attempt| {
                calls.push(attempt);
                Err(format!("fake.exe --list: exited with exit status: {attempt}"))
            })?;
            Ok(String::new())
        });
        assert!(result.outcome == Outcome::Fail);
        assert_eq!(calls, [1, 2]);
        assert!(result.note.contains("first attempt: fake.exe --list: exited with exit status: 1"), "{}", result.note);
        assert!(result.note.contains("second attempt: fake.exe --list: exited with exit status: 2"), "{}", result.note);
    }

    #[test]
    fn the_listing_keeps_tests_and_drops_benchmarks_and_noise() {
        let out = "a::b: test\nc: benchmark\nnot a test line\n\n2 tests, 1 benchmark\nd::e_test: test\n";
        assert_eq!(parse_list(out), ["a::b", "d::e_test"]);
    }

    #[test]
    fn zig_gets_the_ucrt_and_libunwind_in_place_of_mingw_names() {
        let args = ["--unwindlib=libunwind", "-lkernel32", "-lsynchronization", "-lmsvcrt", "-o", "x.exe"].map(OsString::from);
        let out = zig_link_args(args, OsStr::new("shim.o"));
        let out: Vec<&str> = out.iter().filter_map(|a| a.to_str()).collect();
        assert!(!out.iter().any(|a| *a == "-lmsvcrt" || a.starts_with("--unwindlib") || *a == "-lsynchronization"));
        for kept in ["-lkernel32", "-o", "x.exe", "-lapi-ms-win-core-synch-l1-2-0", "-lunwind", "shim.o"] {
            assert!(out.contains(&kept), "{kept} in {out:?}");
        }
    }

    #[test]
    fn windows_targets_import_libraries_are_passed_by_path() {
        let dir = std::env::temp_dir().join(format!("xtask-zig-args-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("libwindows.0.53.0.a"), b"").unwrap();
        let args = [OsString::from("-L"), dir.clone().into_os_string(), "-lwindows.0.53.0".into(), "-lwindows.9.9.9".into(), "-lkernel32".into()];
        let out = zig_link_args(args, OsStr::new(""));
        let _ = std::fs::remove_dir_all(&dir);
        assert!(out.contains(&dir.join("libwindows.0.53.0.a").into_os_string()), "{out:?}");
        assert!(!out.iter().any(|a| a == "-lwindows.0.53.0"));
        assert!(out.iter().any(|a| a == "-lwindows.9.9.9"), "a library not found is left as it was");
        assert!(out.iter().any(|a| a == "-lkernel32"));
    }
}
