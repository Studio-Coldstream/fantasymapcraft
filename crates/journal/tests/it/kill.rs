//! The kill tests (architecture §3.5, the restated HP-11 acceptance test 1; §10.1 P0b), driven by
//! `testkit`'s harness: on the in-memory file system (power loss, every procedure, exactly
//! reproducible from a seed) and with a real process on the native file system (process crashes).
//!
//! Budget and seeds: by default a few seeds run, fast enough for every pull request. Set
//! `FMC_KILL_SEEDS=<n>` to run seeds `0..n` of the in-memory test and `FMC_KILL_PROCESS_SEEDS=<n>`
//! those of the process test (the dedicated CI job), or `FMC_KILL_SEED=<seed>` to run one seed of
//! either again: a failure prints its seed, kill point and step. Each seed's run is bounded by a
//! deadline, `FMC_KILL_TIMEOUT_SECS` (whole seconds) to change it.

use std::time::Duration;

use craft_testkit::deadline::{DeadlineLimit, with_deadline};
use fantasymapcraft_testkit::kill::memory::{self, Config, Procedure, Report};
use fantasymapcraft_testkit::kill::process;

/// How many seeds run, from 0, in each test; one seed alone.
const SEEDS: &str = "FMC_KILL_SEEDS";
const PROCESS_SEEDS: &str = "FMC_KILL_PROCESS_SEEDS";
const SEED: &str = "FMC_KILL_SEED";
/// The limit of one seed's run, in seconds.
const TIMEOUT: &str = "FMC_KILL_TIMEOUT_SECS";

/// The seeds to run, and whether they are the default set or more (so coverage is asserted).
fn seeds(count: &str, default: u64) -> (Vec<u64>, bool) {
    let var = |name: &str| std::env::var(name).ok().map(|v| v.parse::<u64>().unwrap_or_else(|e| panic!("{name}={v}: {e}")));
    match (var(SEED), var(count)) {
        (Some(seed), _) => (vec![seed], false),
        (None, Some(n)) => ((0..n).collect(), n >= default),
        (None, None) => ((0..default).collect(), true),
    }
}

fn limit(secs: u64) -> DeadlineLimit<'static> {
    DeadlineLimit::new(Duration::from_secs(secs)).with_variable(TIMEOUT)
}

/// `kill_test`: the restated HP-11 test on the toy document. Each seed runs 2,000 mixed commands
/// (invocations, retries of the same ids, strokes sealed, committed, withdrawn and failed), with
/// group commits, rollovers, rotations, saves and closes, and 50 kill points inside every procedure
/// with injected faults (kills, torn writes, failed syncs and renames, a full disk), under both
/// reboot models. At every recovery: acknowledged ⊆ recovered ⊆ submitted; recovered is a gap-free
/// prefix, whole; every recovered, unacknowledged transaction is of the last group commit and
/// listed as unconfirmed; retrying any recovered invocation returns its original result; no
/// withdrawn input is offered; the semantic hash equals the uninterrupted session's at that prefix.
/// Across the default seeds, faults fire in every procedure and in commits of every kind of group.
#[test]
fn kill_test() {
    let (seeds, coverage) = seeds(SEEDS, 16);
    let mut total = Report::default();
    for seed in seeds {
        let report = with_deadline(limit(120), &format!("kill test, seed {seed}"), move || memory::run(seed, Config::HP11));
        let report = report.unwrap_or_else(|failure| panic!("kill test: {failure}"));
        assert!(report.kills >= Config::HP11.kills, "seed {seed}: every kill point cut the power: {report:?}");
        total.add(&report);
    }
    eprintln!("kill test: {total:?}");
    if coverage {
        for procedure in Procedure::ALL {
            assert!(total.faults.contains_key(&procedure), "a fault fired in every procedure, but not in {procedure:?}: {:?}", total.faults);
        }
        for kind in ["invoke", "stroke commit", "seal", "withdraw", "fail"] {
            assert!(total.in_commit.contains(kind), "a fault fired in a commit of a {kind}: {:?}", total.in_commit);
        }
        assert!(total.unconfirmed > 0, "some recoveries kept groups that were never acknowledged");
        assert!(total.resolved_committed > 0 && total.resolved_lost > 0, "restarts resolved groups in doubt both ways");
        assert!(total.compacted > 0 && total.retried > total.compacted, "retries came back committed from checkpoints and from segments");
    }
}

/// The child of [`kill_test_real_process`]: runs only when the parent starts this test binary
/// again with `FMC_KILL_CHILD_SEED` set.
#[test]
fn kill_test_real_process_child() {
    process::child().unwrap_or_else(|e| panic!("the kill test's child: {e}"));
}

/// The restated HP-11 test with a real process on this system's file system: a child process
/// edits the toy document on a temporary folder and is killed at a random moment, most often
/// after it reported starting (so some children die while editing, not only while starting); this process
/// recovers the folder and checks it against what the child reported acknowledged (the same
/// relations as [`kill_test`]); the next child starts on what the dead one left. It shows process
/// crashes lose nothing acknowledged on Linux, Windows and macOS; power loss is [`kill_test`]'s.
#[test]
fn kill_test_real_process() {
    let (seeds, coverage) = seeds(PROCESS_SEEDS, 2);
    let mut total = process::Report::default();
    for seed in seeds {
        let config = process::Config {
            rounds: 8,
            actions: 4000,
            max_delay: Duration::from_millis(250),
            child_test: format!("{}::kill_test_real_process_child", module_path!().split_once("::").map_or("", |(_, m)| m)),
        };
        let report = with_deadline(limit(180), &format!("process kill test, seed {seed}"), move || process::run(seed, &config));
        total.add(&report.unwrap_or_else(|failure| panic!("process kill test: {failure}")));
    }
    eprintln!("process kill test: {total:?}");
    if coverage {
        assert!(total.killed_editing > 0, "children were killed while editing: after they started and acknowledged work: {total:?}");
        assert!(total.events > 0, "the children acknowledged commits: {total:?}");
    }
}
