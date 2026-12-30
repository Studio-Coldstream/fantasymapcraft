//! P1b's memory table (plan P1b §5, "Memory: snapshot undo against the ledger"; M0's, run again by
//! M1b on the final storage): §5's five sessions, per step the ledger's accounts, the newest step's retained bytes
//! by category against §5's model, the walk's visits against `max_visits` and the ledger's
//! measurement time, the steps History keeps under its 512 MiB cap and the steps it dropped.
//!
//! (a) land strokes appended, 70 % `Add` and 30 % `Remove`, on each coast of `--coasts`; (b)
//! restyles and reshapes of a stroke under `--later` later ones; (c) deleting a stroke under
//! `--later` later ones; (d) `--settle` strokes as (a)'s, all settled (`painted.settle`), then
//! `--settle-more` and those settled; (e) `dry` mark strokes with every fourth an eraser; (f) a
//! curved label, a realm, a river and a compass added, the label reworded and the realm drawn
//! again, then each deleted. (b), (c), (d), (e) and (f) run on `--coast`; (g), P1b-O5b's deep-edit
//! figures, on each of `--coasts`: `--later` strokes in §5's window, then the stroke each of
//! `--depths` entries down restyled, reshaped and deleted through T3's commands, each undone
//! (`m0::Run::deep_figures`): its admission and its time `Sealed` timed apart, each against
//! 250 ms, and the replay steps its progress reported. (f)'s annotations
//! use the harness command of `tests/memory/m0.rs`. H14: the land's vertices per map unit of coast
//! length at the start and after 200 and 1,000 steps (`h14_table`).
//!
//! Prints the protocol header (commit, CPU, cores, RAM, OS, kernel, seeds) and Markdown tables, and
//! writes one CSV per session and coast to `--out` (`target/p1b-m0`, which must exist). `--out`
//! must be a folder beneath the workspace's `target/`: the CSV is written through an authority
//! confined to it, which refuses a `..` and a symbolic link that leads out of it.
//!
//! ```text
//! mkdir -p target/p1b-m0
//! cargo run --release -p fantasymapcraft-engine --example undo_memory
//! cargo run --release -p fantasymapcraft-engine --example undo_memory -- --coasts 15000 --coast 15000 --strokes 20 --later 10 --edits 4 --marks 20
//! ```
//!
//! Options: `--sessions a,b,c,d,e,f` (and `g`), `--depths 10,100,256`, `--coasts 15000,60000,250000`, `--coast 60000`, `--strokes 1000`,
//! `--later 200`, `--edits 100`, `--settle 300`, `--settle-more 200`, `--marks 500`, `--seed 0x0E12`, `--no-looks` (no looks derived after
//! each step: the `derived` account stays near 0), `--window` ((a)'s strokes in §5's fixed-footprint
//! window on the first tooth instead of anywhere), `--undo` (after (a), undo every kept step and say
//! whether the map is back at the start bit for bit), `--out DIR` (beneath `target/`), `--commit SHA`.

#[path = "../tests/memory/m0.rs"]
mod m0;
#[path = "../tests/memory/protocol.rs"]
mod protocol;

use std::path::PathBuf;

use fantasymapcraft_base::io::{Authority as _, PathRequest, write_durable};
use fantasymapcraft_platform::SystemClock;
use fantasymapcraft_platform::authority::ConfinedAuthority;

struct Args {
    sessions: Vec<char>,
    coasts: Vec<usize>,
    coast: usize,
    strokes: usize,
    later: usize,
    edits: usize,
    settle: usize,
    settle_more: usize,
    marks: usize,
    depths: Vec<usize>,
    seed: u64,
    looks: bool,
    window: bool,
    undo: bool,
    out: PathBuf,
    commit: Option<String>,
}

fn number(v: &str) -> Result<u64, String> {
    let v = v.replace('_', "");
    match v.strip_prefix("0x") {
        Some(hex) => u64::from_str_radix(hex, 16),
        None => v.parse(),
    }
    .map_err(|e| format!("{v}: {e}"))
}

fn args() -> Result<Args, String> {
    let mut a = Args {
        sessions: vec!['a', 'b', 'c', 'd', 'e', 'f'],
        coasts: vec![15_000, 60_000, 250_000],
        coast: 60_000,
        strokes: 1000,
        later: 200,
        edits: 100,
        settle: 300,
        settle_more: 200,
        marks: 500,
        depths: vec![10, 100, 256],
        seed: 0x0E12,
        looks: true,
        window: false,
        undo: false,
        // Relative: beneath the workspace's `target/` (see `main`).
        out: PathBuf::from("p1b-m0"),
        commit: None,
    };
    let mut it = std::env::args().skip(1);
    while let Some(flag) = it.next() {
        match flag.as_str() {
            "--no-looks" => a.looks = false,
            "--window" => a.window = true,
            "--undo" => a.undo = true,
            _ => {}
        }
        if ["--no-looks", "--window", "--undo"].contains(&flag.as_str()) {
            continue;
        }
        let value = it.next().ok_or_else(|| format!("{flag} needs a value"))?;
        let size = |v: &str| number(v).map(|n| n as usize);
        match flag.as_str() {
            "--sessions" => a.sessions = value.split(',').filter_map(|s| s.trim().chars().next()).collect(),
            "--coasts" => a.coasts = value.split(',').map(size).collect::<Result<_, _>>()?,
            "--coast" => a.coast = size(&value)?,
            "--strokes" => a.strokes = size(&value)?,
            "--later" => a.later = size(&value)?,
            "--edits" => a.edits = size(&value)?,
            "--settle" => a.settle = size(&value)?,
            "--settle-more" => a.settle_more = size(&value)?,
            "--marks" => a.marks = size(&value)?,
            "--depths" => a.depths = value.split(',').map(size).collect::<Result<_, _>>()?,
            "--seed" => a.seed = number(&value)?,
            "--out" => a.out = std::path::absolute(&value).map_err(|e| format!("--out {value}: {e}"))?,
            "--commit" => a.commit = Some(value),
            other => return Err(format!("unknown option {other}")),
        }
    }
    Ok(a)
}

/// §5's protocol header.
fn header(a: &Args) -> String {
    format!(
        "# P1b: retained history (§5's memory sessions)\n\n{}- seed: {:#x} (coast generator: geom's locality comb, fixed; strokes and marks: SplitMix64 from the seed, per session)\n- sessions: {:?}; coasts (a): {:?}; coast (b, c, d, e): {}; strokes {}, later {}, edits {}, settle {} then {}, marks {}; looks derived after each step: {}\n- limits: History cap {} MiB, {} steps, {} visits per measurement; the model's outline chunk: {} vertices\n",
        protocol::machine(a.commit.clone()),
        a.seed,
        a.sessions,
        a.coasts,
        a.coast,
        a.strokes,
        a.later,
        a.edits,
        a.settle,
        a.settle_more,
        a.marks,
        a.looks,
        fantasymapcraft_engine::memory::DEFAULT_HISTORY_CAP >> 20,
        fantasymapcraft_engine::memory::DEFAULT_MAX_STEPS,
        fantasymapcraft_engine::memory::DEFAULT_MAX_VISITS,
        m0::CHUNK,
    )
}

/// §5's two decision rules over (a)'s rows, per coast: a typical appended stroke (p50 of what the
/// newest step retains: the maps' bytes the walk charges it, plus the storage the step owns beside
/// them, `m0::step_own`, an upper bound) against 0.5 MiB, and the walk's visits against
/// `max_visits` (a walk that reached it is incomplete).
fn rules(rows: &[m0::Row]) -> String {
    let mut out = String::from(
        "| coast | steps | typical stroke retains (KiB): maps, + the step's own storage | of it, the step's own (p50 / max, B) | above 0.5 MiB (512 KiB) | walk visits max / limit | walk reached the limit |\n|---|---|---|---|---|---|---|\n",
    );
    let mut coasts: Vec<usize> = rows.iter().filter(|r| r.session == "a").map(|r| r.coast).collect();
    coasts.dedup();
    for coast in coasts {
        let of: Vec<&m0::Row> = rows.iter().filter(|r| r.session == "a" && r.coast == coast).collect();
        let made: Vec<u64> = of.iter().filter(|r| r.refused.is_none()).map(|r| r.newest.total()).collect();
        let whole: Vec<u64> = of.iter().filter(|r| r.refused.is_none()).map(|r| r.newest.total().saturating_add(r.step_own)).collect();
        let own: Vec<u64> = of.iter().filter(|r| r.refused.is_none()).map(|r| r.step_own).collect();
        let typical = m0::percentile(&whole, 0.5);
        let visits = of.iter().map(|r| r.visits).max().unwrap_or(0);
        let limit = of.last().map_or(0, |r| r.max_visits);
        let reached = of.iter().any(|r| r.visits >= r.max_visits || !r.complete);
        out.push_str(&format!(
            "| {coast} | {} | {:.1}, {:.1} | {} / {} | {} | {visits} / {limit} | {} |\n",
            of.len(),
            m0::percentile(&made, 0.5) as f64 / 1024.0,
            typical as f64 / 1024.0,
            m0::percentile(&own, 0.5),
            m0::percentile(&own, 1.0),
            if typical > 512 << 10 { "**yes**" } else { "no" },
            if reached { "**yes**" } else { "no" }
        ));
    }
    out
}

/// H14 (recorded only): the land's stored vertices per map unit of coast length at the start and
/// after `at` steps of each land session and coast, and their growth since the start.
fn h14_table(run: &m0::Run<'_>, at: &[usize]) -> String {
    let mut out =
        String::from("| session | coast | steps | vertices | coast length (MU) | vertices per MU | growth since the start |\n|---|---|---|---|---|---|---|\n");
    for &(session, coast, (v0, l0)) in &run.starts {
        let per0 = v0 as f64 / l0.max(1.0);
        out.push_str(&format!("| {session} | {coast} | 0 | {v0} | {l0:.0} | {per0:.4} | — |\n"));
        for &n in at {
            let Some(r) = run.rows.iter().find(|r| r.session == session && r.coast == coast && r.step == n) else { continue };
            let per = r.vertices as f64 / r.length.max(1.0);
            out.push_str(&format!(
                "| {session} | {coast} | {n} | {} | {:.0} | {per:.4} | {:+.1} % |\n",
                r.vertices,
                r.length,
                100.0 * (per / per0.max(f64::MIN_POSITIVE) - 1.0)
            ));
        }
    }
    out
}

fn write_csv(files: &ConfinedAuthority, out: &std::path::Path, name: &str, rows: &[&m0::Row]) -> Result<(), String> {
    let mut text = m0::csv_header();
    text.push('\n');
    for r in rows {
        text.push_str(&r.csv());
        text.push('\n');
    }
    let path = out.join(name);
    let target =
        files.replace_target(&PathRequest::new(path.to_str().ok_or("a path that is not UTF-8")?).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    write_durable(target.dir.as_ref(), &target.name, text.as_bytes()).map(drop).map_err(|e| format!("{}: {e}", path.display()))
}

fn main() -> Result<(), String> {
    let a = args()?;
    let out = a.out.to_str().ok_or("--out is not UTF-8")?;
    // The CSV goes only beneath the workspace's `target/`, which must exist.
    let crate_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let target = crate_dir.parent().and_then(std::path::Path::parent).ok_or("the engine crate is not two folders below the workspace")?.join("target");
    let files = ConfinedAuthority::new(std::slice::from_ref(&target), std::slice::from_ref(&target), &[])
        .map_err(|e| format!("the workspace's target folder {}: {e}", target.display()))?;
    if let Err(e) = files.replace_target(&PathRequest::new(&format!("{out}/probe")).map_err(|e| e.to_string())?) {
        return Err(format!("--out {out}: {e} (it must be an existing folder beneath {}: mkdir -p it first)", target.display()));
    }
    println!("{}", header(&a));
    let r = m0::registry();
    let clock = SystemClock::new();
    let mut run = m0::Run::new(&clock, a.looks, fantasymapcraft_engine::memory::MemoryLimits::default());
    let mut undo_notes: Vec<String> = Vec::new();
    let mut deep = Vec::new();
    for &session in &a.sessions {
        let seed = a.seed ^ u64::from(session);
        match session {
            'a' => {
                for &coast in &a.coasts {
                    eprintln!("(a) {} strokes on {coast}", a.strokes);
                    let place = a.window.then_some(m0::Place::Window);
                    let mut s = run.appended(&r, coast, a.strokes, seed, place);
                    if a.undo {
                        let start = m0::world(coast).0.map().map(|m| m.semantic_hash());
                        let steps = s.history().undo_steps().count();
                        let undone = (0..steps).take_while(|_| m0::undo(&r, &mut s).is_ok()).count();
                        let back = s.map().map(|m| m.semantic_hash()) == start;
                        undo_notes.push(format!("| a | {coast} | undid {undone} of {steps} kept steps; back at the start bit for bit: {back} |"));
                    }
                }
            }
            'b' => {
                eprintln!("(b) {} deep edits under {} on {}", a.edits, a.later, a.coast);
                run.deep_edits(&r, a.coast, a.later, a.edits, seed);
            }
            'c' => {
                eprintln!("(c) a delete under {} on {}", a.later, a.coast);
                run.deep_delete(&r, a.coast, a.later, seed);
            }
            'd' => {
                eprintln!("(d) {} strokes settled, then {} more settled, on {}", a.settle, a.settle_more, a.coast);
                run.settling(&r, a.coast, a.settle, a.settle_more, seed);
            }
            'e' => {
                eprintln!("(e) {} marks on {}", a.marks, a.coast);
                run.marks(&r, a.coast, a.marks, seed);
            }
            'f' => {
                eprintln!("(f) labels and realms on {}", a.coast);
                run.annotations(&r, a.coast);
            }
            'g' => {
                for &coast in &a.coasts {
                    eprintln!("(g) deep edits at depths {:?} under {} on {coast}", a.depths, a.later);
                    deep.extend(run.deep_figures(&r, coast, a.later, &a.depths, &["restyle", "reshape", "delete"], seed)?);
                }
            }
            other => return Err(format!("no session {other}")),
        }
    }
    println!("{}", m0::table(&run.rows));
    println!("\n## H14: vertices per unit of coast length (recorded only)\n\n{}", h14_table(&run, &[200, 1000]));
    println!("\n## §5's decision rules\n\n{}", rules(&run.rows));
    if !deep.is_empty() {
        println!("\n## (g) deep edits (P1b-O5b): recorded, not flat (D124)\n\n{}", m0::deep_table(&deep));
    }
    if !undo_notes.is_empty() {
        println!("| session | coast | note |\n|---|---|---|");
        for n in undo_notes {
            println!("{n}");
        }
    }
    let mut keys: Vec<(&str, usize)> = run.rows.iter().map(|r| (r.session, r.coast)).collect();
    keys.dedup();
    for (session, coast) in keys {
        let rows: Vec<&m0::Row> = run.rows.iter().filter(|r| r.session == session && r.coast == coast).collect();
        write_csv(&files, &a.out, &format!("{session}-{coast}.csv"), &rows)?;
    }
    let shown = if a.out.is_absolute() { a.out.clone() } else { target.join(&a.out) };
    println!("\nCSV: {}/<session>-<coast>.csv", shown.display());
    Ok(())
}
