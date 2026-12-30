//! `cargo xtask determinism`: the conformance corpus replayed through the engine with batch splits
//! and one and many workers (`fantasymapcraft_testkit::determinism`), the hashes written to
//! `target/determinism/<target>.json`; and the comparison of two such files.
//!
//! ```text
//! fmc-determinism [--out FILE] [--target TRIPLE] [--commit SHA] [--dirty]
//!                 [--workers N] [--jobs N] [--only recorded|scripted|commands] [--filter TEXT] [--zoom N]
//!                 [--limit N] [--split recorded|every:N|random:SEED]... [--deadline SECS] [--inject TEXT]
//!                 [--no-lanes] [--no-wet-tails]
//! fmc-determinism compare FIRST.json SECOND.json
//! ```
//!
//! `--workers N` is the many workers' count (2 to 16, default 4; one worker always runs too).
//! `--deadline SECS` is how long one case may take (default 600). `--jobs N`
//! runs that many cases at once (default: the machine's parallelism). `--limit N` keeps the first
//! N strokes of each recording. `--inject TEXT` is the test hook: the cases whose name holds TEXT
//! get a nondeterminism on many workers, which the run must catch. Every split also runs through
//! the scheduler's lanes (`Config::lanes`); `--no-lanes` leaves those runs out. Every split also
//! runs with wet tails on (`Config::wet_tails`, #328 PR 3b1); `--no-wet-tails` leaves those runs
//! out. Exits with a failure when any
//! case's runs differ or a run cannot finish; `compare` when the two files differ.

use std::path::PathBuf;
use std::process::ExitCode;

use fantasymapcraft_testkit::conformance::{self, corpus};
use fantasymapcraft_testkit::determinism::{self, Config, Split, file};

/// The most cases run at once.
const MAX_JOBS: usize = 64;

struct Args {
    out: PathBuf,
    target: String,
    commit: String,
    dirty: bool,
    config: Config,
    jobs: usize,
    only: Option<String>,
    filter: Option<String>,
    zoom: Option<u32>,
    limit: Option<usize>,
}

fn parse(args: &[String]) -> Result<Args, String> {
    let mut a = Args {
        out: PathBuf::from("target/determinism/unknown.json"),
        target: "unknown".into(),
        commit: "unknown".into(),
        dirty: false,
        config: Config { lanes: true, wet_tails: true, ..Config::default() },
        jobs: std::thread::available_parallelism().map_or(4, |n| n.get()).min(MAX_JOBS),
        only: None,
        filter: None,
        zoom: None,
        limit: None,
    };
    let mut splits = Vec::new();
    let mut it = args.iter();
    while let Some(flag) = it.next() {
        let mut value = || it.next().cloned().ok_or_else(|| format!("{flag} needs a value"));
        let number = |v: String| v.parse::<usize>().ok().filter(|n| *n > 0).ok_or_else(|| format!("{flag}: a whole number above 0"));
        match flag.as_str() {
            "--out" => a.out = PathBuf::from(value()?),
            "--target" => a.target = value()?,
            "--commit" => a.commit = value()?,
            "--dirty" => a.dirty = true,
            "--workers" => {
                a.config.workers = number(value()?)?;
                if !(2..=determinism::MAX_WORKERS).contains(&a.config.workers) {
                    return Err(format!("--workers: 2 to {}", determinism::MAX_WORKERS));
                }
            }
            "--deadline" => a.config.deadline = std::time::Duration::from_secs(number(value()?)? as u64),
            "--jobs" => a.jobs = number(value()?)?.min(MAX_JOBS),
            "--only" => {
                a.only = Some(value()?)
                    .filter(|v| matches!(v.as_str(), "recorded" | "scripted" | "commands"))
                    .map(Some)
                    .ok_or("--only recorded, scripted or commands")?
            }
            "--filter" => a.filter = Some(value()?),
            "--zoom" => a.zoom = Some(value()?.parse().map_err(|_| "--zoom: a whole number")?),
            "--limit" => a.limit = Some(number(value()?)?),
            "--inject" => a.config.inject = Some(value()?),
            "--no-lanes" => a.config.lanes = false,
            "--no-wet-tails" => a.config.wet_tails = false,
            "--split" => splits.push(split(&value()?)?),
            other => return Err(format!("unknown argument {other}")),
        }
    }
    if !splits.is_empty() {
        a.config.splits = splits;
    }
    Ok(a)
}

/// `recorded`, `every:N` or `random:SEED`.
fn split(v: &str) -> Result<Split, String> {
    let bad = || format!("--split {v}: recorded, every:N (N above 0) or random:SEED");
    match v.split_once(':') {
        None if v == "recorded" => Ok(Split::Recorded),
        Some(("every", n)) => n.parse().ok().filter(|n| *n > 0).map(Split::Every).ok_or_else(bad),
        Some(("random", seed)) => seed.parse().map(Split::Random).map_err(|_| bad()),
        _ => Err(bad()),
    }
}

fn replay(args: Args) -> Result<bool, String> {
    let pack = determinism::pack()?;
    let recipes = conformance::recipes(&pack)?;
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("testdata/conformance");
    let mut scenes = Vec::new();
    let only = |what: &str| args.only.as_deref().is_none_or(|o| o == what);
    if only("recorded") {
        for (file, _) in corpus::OWNER_RECORDINGS {
            let bytes = std::fs::read(dir.join(file)).map_err(|e| format!("{file}: {e}"))?;
            let mut s = corpus::recording(file, &bytes, &recipes)?;
            if let Some(n) = args.limit {
                s.retain(|sc| matches!(sc.source, corpus::Source::Recorded { stroke, .. } if stroke <= n));
            }
            scenes.extend(s);
        }
    }
    if only("scripted") {
        scenes.extend(corpus::scripted(&recipes[0]));
    }
    let zooms: Vec<u32> = args.zoom.map_or_else(|| conformance::ZOOMS.to_vec(), |z| vec![z]);
    let mut cases = determinism::cases(&scenes, &recipes, &zooms);
    if only("commands") {
        cases.push(determinism::reference_map()?);
        cases.push(determinism::reference_town()?);
        cases.push(determinism::reference_dungeon()?);
    }
    if let Some(f) = &args.filter {
        cases.retain(|c| c.name.contains(f.as_str()));
    }
    if cases.is_empty() {
        return Err("no case to run: the corpus, filter and zoom select nothing".into());
    }
    let splits: Vec<String> = args.config.splits.iter().map(|s| s.name()).collect();
    println!("determinism: {} cases, each split at {} on 1 and {} workers, {} at once", cases.len(), splits.join(", "), args.config.workers, args.jobs);
    let start = std::time::Instant::now();
    let total = cases.len();
    let mut n = 0;
    let results = determinism::run_all(&cases, &pack, &args.config, args.jobs, |r| {
        n += 1;
        let verdict = match (&r.error, &r.difference) {
            (Some(e), _) => format!("could not run: {e}"),
            (None, Some(d)) => format!("DIFFERS: {} against {}, first at {}", d.run, d.against, d.output),
            (None, None) => format!(
                "equal ({} runs, {} outputs, up to {} jobs a call on {} threads, {:.0} s)",
                r.runs,
                r.outputs.len(),
                r.jobs_per_call,
                r.threads,
                r.seconds
            ),
        };
        println!("[{n}/{total}] {}: {verdict}", r.name);
    });
    let header =
        file::Header { target: args.target, commit: args.commit, dirty: args.dirty, profile: if cfg!(debug_assertions) { "debug" } else { "release" }.into() };
    let json = serde_json::to_vec_pretty(&file::json(&header, &args.config, &results)).map_err(|e| e.to_string())?;
    if let Some(parent) = args.out.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
    }
    std::fs::write(&args.out, json).map_err(|e| format!("{}: {e}", args.out.display()))?;
    let failed: Vec<_> = results.iter().filter(|r| !r.passes()).collect();
    let jobs = results.iter().map(|r| r.jobs_per_call).max().unwrap_or(0);
    let threads = results.iter().map(|r| r.threads).max().unwrap_or(0);
    let bursts = results.iter().filter(|r| r.name.contains("burst")).count();
    println!("determinism: on {} workers, up to {jobs} jobs in one scheduler call on {threads} threads ({bursts} burst cases)", args.config.workers);
    println!(
        "determinism: {} of {total} cases equal in every run, in {:.0} s; written to {}",
        total - failed.len(),
        start.elapsed().as_secs_f64(),
        args.out.display()
    );
    if let Some(r) = failed.first() {
        match (&r.error, &r.difference) {
            (Some(e), _) => eprintln!("determinism: first failing case: {}: could not run: {e}", r.name),
            (None, Some(d)) => eprintln!("determinism: first failing case: {}: {} differs from {} first at {}", r.name, d.run, d.against, d.output),
            (None, None) => {}
        }
        eprintln!("determinism: {} case(s) failed", failed.len());
    }
    Ok(failed.is_empty())
}

fn compare(paths: &[String]) -> Result<bool, String> {
    let [a, b] = paths else { return Err("compare needs two files: compare FIRST.json SECOND.json".into()) };
    let load = |p: &String| -> Result<serde_json::Value, String> {
        let bytes = std::fs::read(p).map_err(|e| format!("{p}: {e}"))?;
        serde_json::from_slice(&bytes).map_err(|e| format!("{p}: not JSON: {e}"))
    };
    let c = file::compare(&load(a)?, &load(b)?)?;
    println!("determinism compare: {}\n                  against {}", c.sides[0], c.sides[1]);
    for note in &c.notes {
        println!("note: {note}");
    }
    for problem in &c.problems {
        eprintln!("determinism compare: {problem}");
    }
    match &c.first {
        None if c.equal() => {
            println!("determinism compare: equal ({} cases)", c.compared);
            Ok(true)
        }
        first => {
            if let Some(f) = first {
                eprintln!("determinism compare: first difference: {f}");
            }
            eprintln!(
                "determinism compare: {} case(s) differ of {} compared; {} problem(s) make the files no evidence",
                c.differing.len(),
                c.compared,
                c.problems.len()
            );
            Ok(false)
        }
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let result = match args.first().map(String::as_str) {
        Some("compare") => compare(&args[1..]),
        _ => parse(&args).and_then(replay),
    };
    match result {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(e) => {
            eprintln!("determinism: {e}");
            ExitCode::FAILURE
        }
    }
}
