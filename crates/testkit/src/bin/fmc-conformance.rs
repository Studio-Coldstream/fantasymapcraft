//! `cargo xtask conformance`: the conformance corpus replayed headless, the wet frame against the
//! dry one at every handoff (`fantasymapcraft_testkit::conformance`), the report written to
//! `target/conformance/report.md` and `report.json`, and E13's two reports beside it: new coverage
//! (`coverage.md`, `.json`: the cases of `testdata/conformance/cases/`) and regression
//! (`regression.md`, `.json`: the corpus against the baseline, P1-X + D80, and its waivers).
//!
//! ```text
//! fmc-conformance [--adapter any|software] [--out DIR] [--commit SHA]
//!                 [--only recorded|scripted|cases] [--brush ID] [--zoom N] [--filter TEXT] [--limit N]
//!                 [--pictures] [--probe RECIPE.toml]...
//!                 [--land-wet joined|worker|displaced] [--tail-lag N] [--recording FILE]...
//! ```
//!
//! `--adapter any` (the default) runs on the hardware adapter, `software` on Mesa's llvmpipe (a
//! regression run, not parity evidence). `--limit N` keeps the first N strokes of each recording.
//! `--pictures` writes each failing case's worst handoff (the frame before, the frame after and
//! their difference) as PNGs into `pictures/` beside the report. `--probe` adds a mark brush from a
//! recipe file (a tuning to measure beside the development pack's brushes, e.g.
//! `crates/testkit/testdata/conformance/probes/dry-variant.toml`); its verdict is reported, not judged.
//! `--land-wet` chooses how land is drawn wet: `joined` (the default, land edge v2: rough to the
//! pen, the frame's outline displaced on the GPU near it and the worker's validated rough edge by
//! exact area behind it), `worker` (P1-C2: the worker's validated rough edge behind a smooth tip),
//! both with the worker simulated at the compute times measured in this run, or `--tail-lag N`
//! frames behind, or `displaced` (P1-G2b's displacement on the GPU before validation, as P1-G4
//! measured it). The report's latency table is this build's: run it
//! with `--release` for figures to quote.
//! `--recording FILE` replays feel rig recordings in place of the corpus's owner recordings (an
//! owner's A/B, say).
//! Exits with a failure when a brush fails C5 at a zoom, or B.3a or B.3 item 4 (their own verdicts),
//! or when a case cannot be measured; and when a corpus case regresses against its baseline or a
//! new-coverage case does not pass (one whose stack is not built yet included). A run on an adapter
//! no baseline was recorded on is compared against the hardware one and reported incomparable: its
//! cases that passed there and fail here are leads, not regressions, and do not fail it.

use std::path::PathBuf;
use std::process::ExitCode;

use fantasymapcraft_gpu::{AdapterChoice, Gpu};
use fantasymapcraft_testkit::conformance::{self, corpus, coverage, regression, report};

struct Args {
    adapter: AdapterChoice,
    out: PathBuf,
    commit: Option<String>,
    only: Option<String>,
    brush: Option<String>,
    zoom: Option<u32>,
    filter: Option<String>,
    limit: Option<usize>,
    pictures: bool,
    probes: Vec<PathBuf>,
    land: conformance::run::LandWet,
    /// Feel rig recordings replayed in place of the corpus's owner recordings.
    recordings: Vec<PathBuf>,
}

fn parse() -> Result<Args, String> {
    let mut a = Args {
        adapter: AdapterChoice::Any,
        out: PathBuf::from("target/conformance"),
        commit: None,
        only: None,
        brush: None,
        zoom: None,
        filter: None,
        limit: None,
        pictures: false,
        probes: Vec::new(),
        land: conformance::run::LandWet::default(),
        recordings: Vec::new(),
    };
    let mut tail_lag = None;
    let mut it = std::env::args().skip(1);
    while let Some(flag) = it.next() {
        let mut value = || it.next().ok_or_else(|| format!("{flag} needs a value"));
        match flag.as_str() {
            "--adapter" => {
                a.adapter = match value()?.as_str() {
                    "any" => AdapterChoice::Any,
                    "software" => AdapterChoice::Software,
                    other => return Err(format!("--adapter {other}: any or software")),
                }
            }
            "--out" => a.out = PathBuf::from(value()?),
            "--commit" => a.commit = Some(value()?),
            "--only" => {
                a.only = Some(value()?).filter(|v| v == "recorded" || v == "scripted" || v == "cases").map(Some).ok_or("--only recorded, scripted or cases")?
            }
            "--brush" => a.brush = Some(value()?),
            "--zoom" => a.zoom = Some(value()?.parse().map_err(|_| "--zoom: a whole number")?),
            "--filter" => a.filter = Some(value()?),
            "--pictures" => a.pictures = true,
            "--probe" => a.probes.push(PathBuf::from(value()?)),
            "--recording" => a.recordings.push(PathBuf::from(value()?)),
            "--limit" => a.limit = Some(value()?.parse().map_err(|_| "--limit: a whole number")?),
            "--land-wet" => {
                a.land = match value()?.as_str() {
                    "joined" => conformance::run::LandWet::Joined { lag: None },
                    "worker" => conformance::run::LandWet::WorkerTail { lag: None },
                    "displaced" => conformance::run::LandWet::Displaced,
                    other => return Err(format!("--land-wet {other}: joined, worker or displaced")),
                }
            }
            "--tail-lag" => tail_lag = Some(value()?.parse::<u32>().map_err(|_| "--tail-lag: a whole number of frames")?),
            other => return Err(format!("unknown argument {other}")),
        }
    }
    if let Some(lag) = tail_lag {
        match a.land {
            conformance::run::LandWet::Joined { .. } => a.land = conformance::run::LandWet::Joined { lag: Some(lag) },
            conformance::run::LandWet::WorkerTail { .. } => a.land = conformance::run::LandWet::WorkerTail { lag: Some(lag) },
            conformance::run::LandWet::Displaced => return Err("--tail-lag is for --land-wet joined or worker".into()),
        }
    }
    Ok(a)
}

fn run() -> Result<bool, String> {
    let args = parse()?;
    let gpu = Gpu::headless(args.adapter).map_err(|e| format!("no GPU adapter: {e}"))?;
    let caps = gpu.caps();
    let adapter = format!("{} ({})", caps.device_name(), caps.backend());
    let software = caps.is_software();
    println!("conformance: adapter {adapter}{}", if software { ", software" } else { "" });
    let pack = std::sync::Arc::new(fantasymapcraft_engine::looks::development_pack().map_err(|e| format!("the development pack: {e}"))?);
    let recipes = conformance::recipes(&pack)?;
    let mut probes = Vec::new();
    for path in &args.probes {
        let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
        probes.push(conformance::probe(&path.display().to_string(), &bytes)?);
    }
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("testdata/conformance");
    let mut scenes = Vec::new();
    let mut corpus_names = Vec::new();
    if args.only.is_none() || args.only.as_deref() == Some("recorded") {
        let files: Vec<(String, PathBuf)> = if args.recordings.is_empty() {
            corpus::OWNER_RECORDINGS.iter().map(|(file, _)| ((*file).to_owned(), dir.join(file))).collect()
        } else {
            args.recordings.iter().map(|p| (p.file_name().map_or_else(|| p.display().to_string(), |n| n.to_string_lossy().into_owned()), p.clone())).collect()
        };
        for (file, path) in &files {
            let file = file.as_str();
            let bytes = std::fs::read(path).map_err(|e| format!("{file}: {e}"))?;
            let mut s = corpus::recording(file, &bytes, &recipes)?;
            if let Some(n) = args.limit {
                s.retain(|sc| matches!(sc.source, corpus::Source::Recorded { stroke, .. } if stroke <= n));
            }
            corpus_names.push(format!("{file} ({} strokes, mouse)", s.len() / 2));
            scenes.extend(s);
        }
    }
    if args.only.is_none() || args.only.as_deref() == Some("scripted") {
        let s = corpus::scripted(&recipes[0]);
        corpus_names.push(format!("{} scripted gestures", s.len()));
        scenes.extend(s);
    }
    // New coverage (E13): one file per case, in name order; no list names them.
    let mut coverage = Vec::new();
    let cases_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(coverage::CASES_DIR);
    if (args.only.is_none() || args.only.as_deref() == Some("cases")) && cases_dir.is_dir() {
        let mut files: Vec<PathBuf> = std::fs::read_dir(&cases_dir)
            .map_err(|e| format!("{}: {e}", cases_dir.display()))?
            .map(|e| e.map(|e| e.path()).map_err(|e| format!("{}: {e}", cases_dir.display())))
            .collect::<Result<_, _>>()?;
        files.retain(|p| p.extension().is_some_and(|x| x == "json"));
        files.sort();
        for path in &files {
            let file = path.file_name().map_or_else(String::new, |n| n.to_string_lossy().into_owned());
            let bytes = std::fs::read(path).map_err(|e| format!("{file}: {e}"))?;
            coverage.push(coverage::read(&file, &bytes, &recipes[0])?);
        }
        // The coast cases (R5 CO1b B2) are there, each wired to its coast table.
        coverage::coast_cases(&coverage)?;
        corpus_names.push(format!("{} new-coverage cases", coverage.len()));
        scenes.extend(coverage.iter().map(|c| c.scene.clone()));
    }
    if let Some(f) = &args.filter {
        scenes.retain(|s| s.name.contains(f.as_str()));
    }
    let zooms: Vec<u32> = args.zoom.map_or_else(|| conformance::ZOOMS.to_vec(), |z| vec![z]);
    let mut cases = conformance::cases(&scenes, &pack, &recipes, &zooms);
    let mut probe_ids = Vec::new();
    for (probe_pack, recipe) in &probes {
        probe_ids.push(recipe.id.as_str().to_owned());
        cases.extend(conformance::cases(&scenes, probe_pack, std::slice::from_ref(recipe), &zooms));
    }
    if let Some(b) = &args.brush {
        cases.retain(|c| c.recipe.id.as_str() == b);
    }
    if cases.is_empty() {
        return Err("no case to run: the corpus, filter, brush and zoom select nothing".into());
    }
    println!("conformance: {} cases", cases.len());
    let total = cases.len();
    let mut n = 0;
    let results = conformance::run_all_with(gpu, &cases, args.pictures, args.land, |r| {
        n += 1;
        let not_yet = r.stack.as_ref().map(|s| s.not_yet()).unwrap_or_default();
        let verdict = match &r.error {
            Some(e) => format!("not measured: {e}"),
            None if !not_yet.is_empty() => format!("not yet: {}", not_yet.join("; ")),
            None if r.passes() => "pass".to_owned(),
            None => {
                let failing = r.handoffs.iter().filter(|h| !h.failures.is_empty()).count();
                format!("fail ({failing} of {} handoffs)", r.handoffs.len())
            }
        };
        println!("[{n}/{total}] {} · {} · {}×: {verdict}", r.scene, r.brush, r.zoom);
    })?;
    let land = match args.land {
        conformance::run::LandWet::Joined { lag: None } => {
            "rough to the pen, validated behind it (land edge v2), the worker simulated at this run's compute times".to_owned()
        }
        conformance::run::LandWet::Joined { lag: Some(n) } => {
            format!("rough to the pen, validated behind it (land edge v2), the result shown {n} frames behind")
        }
        conformance::run::LandWet::WorkerTail { lag: None } => {
            "the worker's rough edge behind a smooth tip (P1-C2), the worker simulated at this run's compute times".to_owned()
        }
        conformance::run::LandWet::WorkerTail { lag: Some(n) } => format!("the worker's rough edge behind a smooth tip (P1-C2), shown {n} frames behind"),
        conformance::run::LandWet::Displaced => "displaced on the GPU before validation (P1-G2b, as P1-G4 measured it)".to_owned(),
    };
    let profile = if cfg!(debug_assertions) { "debug" } else { "release" };
    let header = report::Header { adapter, software, commit: args.commit, corpus: corpus_names, land: format!("{land}; built {profile}") };
    std::fs::create_dir_all(&args.out).map_err(|e| format!("{}: {e}", args.out.display()))?;
    // The corpus's results make the main report and the regression report; new coverage its own.
    let (new, results): (Vec<_>, Vec<_>) = cases.iter().zip(results).partition(|(c, _)| matches!(c.scene.source, corpus::Source::Case { .. }));
    let new: Vec<_> = new.into_iter().map(|(_, r)| r).collect();
    let results: Vec<_> = results.into_iter().map(|(_, r)| r).collect();
    let baseline = regression::baseline_for(&header.adapter, header.software)?;
    let comparison = regression::compare(&baseline, &header, &results);
    let write = |name: &str, text: &[u8]| std::fs::write(args.out.join(name), text).map_err(|e| format!("{name}: {e}"));
    write("regression.md", regression::markdown(&header, &baseline, &comparison).as_bytes())?;
    write("regression.json", &serde_json::to_vec_pretty(&regression::json(&header, &baseline, &comparison)).map_err(|e| e.to_string())?)?;
    write("coverage.md", coverage::markdown(&header, &coverage, &new).as_bytes())?;
    write("coverage.json", &serde_json::to_vec_pretty(&coverage::json(&header, &coverage, &new)).map_err(|e| e.to_string())?)?;
    let md = report::markdown(&header, &results);
    std::fs::write(args.out.join("report.md"), &md).map_err(|e| format!("report.md: {e}"))?;
    let json = serde_json::to_vec_pretty(&report::json(&header, &results)).map_err(|e| e.to_string())?;
    std::fs::write(args.out.join("report.json"), json).map_err(|e| format!("report.json: {e}"))?;
    if args.pictures {
        let dir = args.out.join("pictures");
        std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        // The corpus's cases by number, new coverage's by name.
        let numbered = results.iter().enumerate().map(|(n, r)| (format!("{:03}", n + 1), r));
        for (name, r) in numbered.chain(new.iter().map(|r| (r.scene.clone(), r))) {
            if let Some(e) = &r.evidence {
                let stem = format!("{name}-{}-{}x-{}", r.brush, r.zoom, e.event.name().replace(['→', ' '], "-"));
                write_png(&dir.join(format!("{stem}-before.png")), e.before.width, e.before.height, &e.before.rgba)?;
                write_png(&dir.join(format!("{stem}-after.png")), e.after.width, e.after.height, &e.after.rgba)?;
                let diff: Vec<u8> = e
                    .before
                    .rgba
                    .chunks(4)
                    .zip(e.after.rgba.chunks(4))
                    .flat_map(|(a, b)| {
                        let d: u32 = a.iter().zip(b).take(3).map(|(x, y)| u32::from(x.abs_diff(*y))).sum();
                        let v = (d * 2).min(255) as u8;
                        [255, 255 - v, 255 - v, 255]
                    })
                    .collect();
                write_png(&dir.join(format!("{stem}-diff.png")), e.before.width, e.before.height, &diff)?;
            }
        }
    }
    println!("conformance: report in {}", args.out.join("report.md").display());
    let regressions = comparison.regressions().count();
    let incomparable = comparison.incomparables().count();
    println!(
        "  regression against {} (regression.md): {}",
        baseline.name,
        if regressions > 0 {
            format!("FAIL, {regressions} cases")
        } else if let Some(why) = &comparison.incomparable {
            format!("incomparable, not judged ({why}): {incomparable} cases passing there fail here, leads to review")
        } else {
            "no regression".to_owned()
        }
    );
    let mut all = regressions == 0;
    for r in &new {
        let v = coverage::verdict(r);
        println!("  new coverage {} · {} · {}× (coverage.md): {}", r.scene, r.brush, r.zoom, if v == coverage::Verdict::Pass { "pass" } else { v.word() });
    }
    if new.is_empty() {
        println!("  new coverage (coverage.md): no case ran");
    }
    all &= coverage::passes(&new);
    for ((brush, zoom), pass) in report::verdicts(&results) {
        let probe = probe_ids.contains(&brush);
        println!("  {brush} at {zoom}×: {}{}", if pass { "pass" } else { "FAIL" }, if probe { " (a probe: not judged)" } else { "" });
        all &= pass || probe;
    }
    for ((brush, zoom), pass) in report::mechanical_verdicts(&results) {
        let probe = probe_ids.contains(&brush);
        println!("  {brush} at {zoom}× (B.3a, B.3 item 4): {}{}", if pass { "pass" } else { "FAIL" }, if probe { " (a probe: not judged)" } else { "" });
        all &= pass || probe;
    }
    Ok(all)
}

/// An RGBA8 picture as a PNG file (premultiplied over opaque paper, so as it is).
fn write_png(path: &std::path::Path, w: u32, h: u32, rgba: &[u8]) -> Result<(), String> {
    let mut out = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut out, w.max(1), h.max(1));
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().map_err(|e| e.to_string())?;
        writer.write_image_data(rgba).map_err(|e| e.to_string())?;
    }
    std::fs::write(path, out).map_err(|e| format!("{}: {e}", path.display()))
}

fn main() -> ExitCode {
    match run() {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(e) => {
            eprintln!("conformance: {e}");
            ExitCode::FAILURE
        }
    }
}
