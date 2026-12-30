//! Running tests so that a pass means the tests ran.
//!
//! Cargo's exit status alone does not prove that: a runner override such as
//! `CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUNNER=/bin/true` makes `cargo test` succeed without starting
//! a test. So the test steps reject the environment overrides that change what is built or run
//! ([`check_env`]), and read libtest's own summaries from the output ([`tally`]): every test binary
//! started must report a result, and at least one test must have passed. A runner set in a cargo
//! configuration file cannot be cleared from here; the summaries catch it.

use std::ffi::OsString;
use std::fmt;
use std::fs::OpenOptions;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// Exact environment variables the test steps refuse to run under. `FMC_GPU_TESTS_MAY_SKIP` lets the
/// `gpu_…` tests return early without an adapter, which libtest counts as a pass.
pub const REJECTED: &[&str] = &[
    // sorted
    "CARGO_BUILD_RUSTC_WORKSPACE_WRAPPER",
    "CARGO_BUILD_RUSTC_WRAPPER",
    "CARGO_BUILD_RUSTFLAGS",
    "CARGO_BUILD_TARGET",
    "CARGO_ENCODED_RUSTFLAGS",
    "FMCRAFT_BLESS",
    "FMC_GPU_TESTS_MAY_SKIP",
    "FMC_KILL_SEED",
    "RUSTC_WORKSPACE_WRAPPER",
    "RUSTC_WRAPPER",
    "RUSTFLAGS",
];
/// Suffixes of `CARGO_TARGET_<triple>_*` variables the test steps refuse to run under.
const REJECTED_TARGET_SUFFIXES: &[&str] = &[
    // sorted
    "_LINKER",
    "_RUNNER",
    "_RUSTFLAGS",
];

/// The variables of `vars` that would change what the tests build or how they run.
pub fn overrides(vars: impl IntoIterator<Item = (OsString, OsString)>) -> Vec<String> {
    let mut found: Vec<String> = vars
        .into_iter()
        .filter_map(|(k, _)| k.into_string().ok())
        .filter(|k| REJECTED.contains(&k.as_str()) || (k.starts_with("CARGO_TARGET_") && REJECTED_TARGET_SUFFIXES.iter().any(|s| k.ends_with(s))))
        .collect();
    found.sort();
    found
}

/// Fails, naming them, when the environment holds any of the [`overrides`].
pub fn check_env() -> Result<String, String> {
    let found = overrides(std::env::vars_os());
    if found.is_empty() {
        Ok("no runner, linker, rustflags, target or rustc-wrapper override".into())
    } else {
        Err(format!("unset {} first: these change what the tests build or how they run, so a pass would not mean the tests ran", found.join(", ")))
    }
}

/// What libtest's summaries in one command's output add up to.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Tally {
    pub binaries: usize,
    pub passed: u64,
    pub failed: u64,
    pub ignored: u64,
}

impl fmt::Display for Tally {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} passed, {} failed, {} ignored in {} test binaries", self.passed, self.failed, self.ignored, self.binaries)
    }
}

/// Adds up the `test result:` lines of `output`.
///
/// `binaries` is how many test binaries ran: `None` counts cargo's `Running` lines, for a `cargo test`
/// command; a test binary run directly is `Some(1)`. Fails when a binary reported no result, when no
/// binary ran, or when no test passed.
pub fn tally(output: &str, binaries: Option<usize>) -> Result<Tally, String> {
    let started = binaries.unwrap_or_else(|| output.lines().filter(|l| l.trim_start().starts_with("Running ")).count());
    let t = count(output)?;
    if started == 0 {
        return Err("no test binary ran".into());
    }
    if t.binaries != started {
        return Err(format!("{started} test binaries ran but {} reported a result: the tests did not all run", t.binaries));
    }
    if t.passed == 0 {
        return Err(format!("no test passed ({t})"));
    }
    Ok(t)
}

/// Adds up the `test result:` lines of `output` without judging them: what a run that stopped early
/// had counted so far.
pub fn count(output: &str) -> Result<Tally, String> {
    let mut t = Tally::default();
    for line in output.lines() {
        let Some(rest) = line.trim_start().strip_prefix("test result: ") else { continue };
        t.binaries += 1;
        for part in rest.split(';') {
            let mut words = part.split_whitespace().skip_while(|w| w.ends_with('.'));
            let (Some(n), Some(what)) = (words.next(), words.next()) else { continue };
            let count = match what {
                "passed" => &mut t.passed,
                "failed" => &mut t.failed,
                "ignored" => &mut t.ignored,
                _ => continue,
            };
            let unreadable = || format!("unreadable test count in `{}`", line.trim());
            let n: u64 = n.parse().map_err(|_| unreadable())?;
            *count = count.checked_add(n).ok_or_else(unreadable)?;
        }
    }
    Ok(t)
}

/// The tests that failed, as `<binary>: <test>` with the binary's `Running` line, and each binary
/// that reported no result. Read from libtest's closing `failures:` lists, which name each failed test
/// on a line of its own, indented by four spaces.
pub fn failures(output: &str) -> Vec<String> {
    let mut found = Vec::new();
    let mut binary: Option<&str> = None;
    let mut reported = true;
    let mut in_list = false;
    for line in output.lines() {
        let trimmed = line.trim();
        if let Some(label) = line.trim_start().strip_prefix("Running ") {
            if !reported && let Some(b) = binary {
                found.push(format!("{b}: no result (the binary crashed or did not start)"));
            }
            binary = Some(label.trim());
            reported = false;
            in_list = false;
        } else if trimmed.starts_with("test result: ") {
            reported = true;
            in_list = false;
        } else if line == "failures:" {
            in_list = true;
        } else if in_list {
            match line.strip_prefix("    ") {
                Some(test) if !test.trim().is_empty() && !test.starts_with(' ') => {
                    found.push(format!("{}: {}", binary.unwrap_or("?"), test.trim()));
                }
                _ => in_list = false,
            }
        }
    }
    if !reported && let Some(b) = binary {
        found.push(format!("{b}: no result (the binary crashed or did not start)"));
    }
    found
}

/// The tests of a `--list --format terse` run of several binaries, each under the `Running <binary>`
/// line printed before it.
pub fn grouped_list(output: &str) -> Vec<(String, Vec<String>)> {
    let mut groups: Vec<(String, Vec<String>)> = Vec::new();
    for line in output.lines() {
        if let Some(label) = line.trim_start().strip_prefix("Running ") {
            groups.push((label.trim().to_string(), Vec::new()));
        } else if let (Some(test), Some((_, tests))) = (line.strip_suffix(": test"), groups.last_mut()) {
            tests.push(test.to_string());
        }
    }
    groups
}

/// How a [`capture`]d command ended.
pub struct Captured {
    pub success: bool,
    /// It ran past its deadline and was killed.
    pub timed_out: bool,
    /// It was cancelled and killed.
    pub cancelled: bool,
    pub output: String,
}

/// Takes away what would let the durability tests run one seed only, or a test bless what it finds.
pub fn sanitize(cmd: &mut Command) {
    cmd.env_remove("FMC_KILL_SEED").env_remove("FMCRAFT_BLESS");
}

/// Cargo is only the leader: stop its test processes too, then kill and reap the leader.
/// No separate process group is used, so terminal Ctrl-C still reaches supervised children.
pub fn stop_child(child: &mut Child) {
    #[cfg(unix)]
    {
        let pids: Vec<String> = crate::gate::resources::child_pids(child.id()).into_iter().map(|pid| pid.to_string()).collect();
        let _ = Command::new("kill").args(["-KILL", "--"]).args(&pids).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status();
    }
    #[cfg(windows)]
    {
        let _ = Command::new("taskkill")
            .args(["/T", "/F", "/PID", &child.id().to_string()])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
    let _ = child.kill();
    let _ = child.wait();
}

/// Runs `cmd` with its output in `log` and then on stdout, killing it after `deadline` or once `cancel`
/// is set, and returns how it ended and the output.
///
/// The output goes through a file, not a pipe: under Wine, helper processes inherit the output
/// handles and can outlive the test, and reading a pipe to its end would wait for them.
pub fn capture(mut cmd: Command, label: &str, log: &Path, deadline: Option<Duration>, cancel: Option<&AtomicBool>) -> Result<Captured, String> {
    sanitize(&mut cmd);
    eprintln!("$ {label}\n  (output: {})", log.display());
    if let Some(dir) = log.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    let file = OpenOptions::new().create(true).write(true).truncate(true).open(log).map_err(|e| format!("{}: {e}", log.display()))?;
    let err = file.try_clone().map_err(|e| format!("{}: {e}", log.display()))?;
    let mut child = cmd.stdin(Stdio::null()).stdout(file).stderr(err).spawn().map_err(|e| format!("{label}: {e}"))?;
    let started = Instant::now();
    let (success, timed_out, cancelled) = loop {
        let status = match child.try_wait() {
            Ok(status) => status,
            Err(e) => {
                stop_child(&mut child);
                return Err(format!("{label}: {e} (output: {})", log.display()));
            }
        };
        match status {
            Some(status) => break (status.success(), false, false),
            None => {
                let timed_out = deadline.is_some_and(|d| started.elapsed() >= d);
                let cancelled = cancel.is_some_and(|c| c.load(Ordering::Relaxed));
                if timed_out || cancelled {
                    stop_child(&mut child);
                    break (false, timed_out, cancelled);
                }
                std::thread::sleep(Duration::from_millis(250));
            }
        }
    };
    let output = std::fs::read_to_string(log).map_err(|e| format!("{}: {e}", log.display()))?;
    print!("{output}");
    Ok(Captured { success, timed_out, cancelled, output })
}

/// What one command of tests may take, its build included: more than three times the longest on record
/// (4148 s, on a busy machine), so that only a test that hangs meets it.
const LIMIT: Duration = Duration::from_secs(4 * 60 * 60);

/// Runs `cmd` as [`capture`] does, within [`LIMIT`], and checks its output as [`tally`] does.
pub fn run(cmd: Command, label: &str, log: &Path, binaries: Option<usize>) -> Result<Tally, String> {
    let Captured { success, timed_out, cancelled, output } = capture(cmd, label, log, Some(LIMIT), None)?;
    if !success {
        let why = if timed_out {
            format!("stopped after {} hours without an end", LIMIT.as_secs() / 3600)
        } else if cancelled {
            "cancelled".into()
        } else {
            "failed".to_string()
        };
        return Err(format!("{label}: {why} (output: {})", log.display()));
    }
    tally(&output, binaries).map_err(|e| format!("{label}: {e} (output: {})", log.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    const RAN: &str = "   Compiling x v0.1.0\n     Running unittests src/lib.rs (target/debug/deps/x-1)\n\nrunning 0 tests\n\n\
        test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s\n\n\
        \x20    Running tests/it/main.rs (target/debug/deps/it-2)\n\nrunning 3 tests\ntest a ... ok\n\n\
        test result: ok. 2 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.01s\n";

    #[test]
    #[cfg(target_os = "linux")]
    fn cancelling_the_cargo_leader_also_stops_its_test_process() {
        let dir = std::env::temp_dir().join(format!("gate-process-tree-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let pid_file = dir.join("pid");
        let cancel = AtomicBool::new(false);
        std::thread::scope(|scope| {
            let cancel_ref = &cancel;
            let run_dir = &dir;
            let result = scope.spawn(move || {
                let mut cmd = Command::new("sh");
                cmd.current_dir(run_dir).args(["-c", "sleep 600 & echo $! > pid; wait"]);
                capture(cmd, "cargo/test stand-in", &run_dir.join("out"), Some(Duration::from_secs(60)), Some(cancel_ref)).unwrap()
            });
            let dog = Instant::now();
            let pid = loop {
                if let Some(pid) = std::fs::read_to_string(&pid_file).ok().and_then(|s| s.trim().parse::<u32>().ok()) {
                    break pid;
                }
                assert!(dog.elapsed() < Duration::from_secs(60), "stand-in did not start");
                std::thread::sleep(Duration::from_millis(10));
            };
            cancel.store(true, Ordering::Relaxed);
            let result = result.join().unwrap();
            assert!(result.cancelled && !result.success);
            let dog = Instant::now();
            loop {
                let state = std::fs::read_to_string(format!("/proc/{pid}/status")).unwrap_or_default();
                if state.is_empty() || state.lines().any(|line| line.starts_with("State:") && (line.contains("Z (zombie)") || line.contains("X (dead)"))) {
                    break;
                }
                assert!(dog.elapsed() < Duration::from_secs(60), "test process still runs after cancellation");
                std::thread::sleep(Duration::from_millis(10));
            }
        });
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_stalled_test_is_killed_and_reported() {
        const MARKER: &str = "FMC_TEST_CAPTURE_WATCHDOG";
        if std::env::var_os(MARKER).is_some() {
            loop {
                std::thread::park();
            }
        }
        let mut cmd = Command::new(std::env::current_exe().unwrap());
        cmd.env(MARKER, "1").args(["--exact", "testrun::tests::a_stalled_test_is_killed_and_reported"]);
        let log = std::env::temp_dir().join(format!("gate-capture-watchdog-{}.log", std::process::id()));
        let result = capture(cmd, "stalled test stand-in", &log, Some(Duration::from_millis(100)), None).unwrap();
        assert!(result.timed_out && !result.success);
        std::fs::remove_file(log).unwrap();
    }

    #[test]
    fn a_run_whose_binaries_all_report_counts_their_tests() {
        let t = tally(RAN, None).unwrap();
        assert_eq!((t.binaries, t.passed, t.ignored), (2, 2, 1));
    }

    #[test]
    fn a_runner_that_starts_no_test_is_not_a_pass() {
        // What `cargo test` prints with CARGO_TARGET_<host>_RUNNER=/bin/true: it exits 0, and every
        // binary is "Running" but none reports a result.
        let neutered: String =
            RAN.lines().filter(|l| !l.starts_with("test result") && !l.starts_with("running") && !l.starts_with("test ")).collect::<Vec<_>>().join("\n");
        assert!(tally(&neutered, None).is_err());
        assert!(tally("", None).is_err(), "nothing ran at all");
        assert!(tally("test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 3 filtered out; finished in 0.00s\n", Some(1)).is_err(), "all filtered out");
    }

    #[test]
    fn counts_too_large_to_add_or_read_are_an_error_not_a_panic() {
        let line = |n: &str| format!("     Running a\ntest result: ok. {n} passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s\n");
        let max = u64::MAX.to_string();
        assert!(tally(&line(&max), None).is_ok());
        assert!(tally(&format!("{}{}", line(&max), line("1")), None).is_err(), "the sum overflows");
        assert!(tally(&line("18446744073709551616"), None).is_err(), "the count itself overflows");
        assert!(tally(&line("many"), None).is_err());
    }

    #[test]
    fn failed_tests_and_silent_binaries_are_named_with_their_binary() {
        let out = "     Running unittests src/lib.rs (deps/a-1)\nrunning 2 tests\ntest x::ok ... ok\ntest x::bad ... FAILED\n\n\
            failures:\n\n---- x::bad stdout ----\nthread panicked at src/lib.rs:3:5:\n    assertion failed\n\n\
            failures:\n    x::bad\n\ntest result: FAILED. 1 passed; 1 failed; 0 ignored; 0 measured; 0 filtered out\n\
            \x20    Running tests/it/main.rs (deps/it-2)\nrunning 1 test\n\
            \x20    Running tests/it/main.rs (deps/it-3)\nrunning 0 tests\n\ntest result: ok. 0 passed; 0 failed\n";
        let f = failures(out);
        assert!(f.iter().any(|l| l.contains("deps/a-1") && l.ends_with("x::bad")), "{f:?}");
        assert!(f.iter().any(|l| l.contains("deps/it-2") && l.contains("no result")), "{f:?}");
        assert!(!f.iter().any(|l| l.contains("x::ok") || l.contains("deps/it-3") || l.contains("assertion")), "{f:?}");
        assert!(failures(RAN).is_empty());
    }

    #[test]
    fn a_listing_of_several_binaries_keeps_each_test_under_its_binary() {
        let out = "warning: noise: test\nRunning a\nx::one: test\nb: benchmark\n\n1 test\n     Running b\n     Running c\ny::two: test\n";
        let groups = grouped_list(out);
        let names: Vec<&str> = groups.iter().map(|(b, _)| b.as_str()).collect();
        assert_eq!(names, ["a", "b", "c"]);
        assert_eq!(groups[0].1, ["x::one"]);
        assert!(groups[1].1.is_empty());
        assert_eq!(groups[2].1, ["y::two"]);
    }

    #[test]
    fn certification_cannot_inherit_seed_or_blessing() {
        let vars = ["FMC_KILL_SEED", "FMCRAFT_BLESS"].map(|k| (k.into(), "1".into()));
        assert_eq!(overrides(vars), ["FMCRAFT_BLESS", "FMC_KILL_SEED"]);
        let mut cmd = Command::new("unused");
        cmd.env("FMC_KILL_SEED", "7").env("FMCRAFT_BLESS", "1");
        sanitize(&mut cmd);
        for key in ["FMC_KILL_SEED", "FMCRAFT_BLESS"] {
            assert!(cmd.get_envs().any(|(k, v)| k == key && v.is_none()));
        }
    }

    #[test]
    fn runner_rustflags_and_wrapper_overrides_are_named() {
        let vars = [
            ("CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUNNER", "/bin/true"),
            ("RUSTFLAGS", "--cfg x"),
            ("RUSTC_WRAPPER", "sccache"),
            ("CARGO_TARGET_DIR", "/tmp/t"),
            ("PATH", "/usr/bin"),
        ]
        .map(|(k, v)| (OsString::from(k), OsString::from(v)));
        assert_eq!(overrides(vars), ["CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUNNER", "RUSTC_WRAPPER", "RUSTFLAGS"]);
    }
}
