//! `fantasymapcraft-feelrig`: the brush feel rig's window, and its headless `replay` and `report`
//! (see the library's docs and `README.md`).

#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::unimplemented, clippy::todo, clippy::unreachable)]

mod app;
mod files;

use std::path::PathBuf;
use std::process::ExitCode;

use fantasymapcraft_gpu::{AdapterChoice, Gpu};
use feelrig::land::LandWet;
use feelrig::present::PresentChoice;
use feelrig::record::Recording;
use feelrig::replay::{Batch, ReplayOptions, check_batching, replay_with};
use feelrig::trace::Spread;
use feelrig::{Side, development_recipes};

const HELP: &str = "fantasymapcraft-feelrig: the brush feel rig (unshipped; first touch).

  fantasymapcraft-feelrig [WINDOW FLAGS]
      --present-mode auto-no-vsync|mailbox|fifo|immediate
                            default: fifo on native Wayland, auto-no-vsync elsewhere; a mode the
                            window's surface does not offer is refused with the modes it offers
      --frame-latency 1|2   frames the presentation engine may queue (default 1)
      --frame-cap-hz N|none repaints per second while drawing (default: none under fifo, 240
                            otherwise)
      --trace               write the per-frame trace from the start (F6 toggles it)
      --no-record           start with recording off (F5 toggles it)
      --out-dir DIR         where settings, recordings, traces and PNGs go (default target/feelrig)

  fantasymapcraft-feelrig replay FILE [--batch frames|N|random:SEED] [--png OUT]
                                      [--check-batching SEED] [--adapter software|any]
                                      [--recipe ID] [--paced]
                                      [--land-wet joined|worker|displaced|A|B]
      draws a recording again without a window; prints each stroke's knot and dry-body hashes;
      --check-batching replays it at 8 seeded splits and fails if any hash differs;
      --recipe paints every stroke with another recipe (land-rough: land); --paced feeds frames
      at their recorded times; for land strokes the worker tail's lag (frames, ms) is printed;
      --land-wet draws land wet as land edge v2 (joined: displaced near the pen, validated
      behind it; the default), the worker tail behind a smooth tip (worker) or the displaced
      edge alone (displaced); A or B, with the edge the window called that while recording;
      the replay prints which edge was A and which B

  fantasymapcraft-feelrig report TRACE
      p50, p95 and max of sample -> submit and of each stage, per stroke and overall

  -h, --help                this text";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "-h" || a == "--help") {
        println!("{HELP}");
        return ExitCode::SUCCESS;
    }
    let result = match args.first().map(String::as_str) {
        Some("replay") => run_replay(args.get(1..).unwrap_or_default()),
        Some("report") => run_report(args.get(1..).unwrap_or_default()),
        _ => window(&args),
    };
    match result {
        Ok(code) => code,
        Err(e) => {
            eprintln!("fantasymapcraft-feelrig: {e}");
            ExitCode::from(2)
        }
    }
}

/// The value after flag `name`.
fn value<'a>(it: &mut impl Iterator<Item = &'a String>, name: &str) -> Result<&'a str, String> {
    it.next().map(String::as_str).ok_or_else(|| format!("{name} needs a value (see --help)"))
}

fn window(args: &[String]) -> Result<ExitCode, String> {
    let wayland = std::env::var_os("WAYLAND_DISPLAY").is_some_and(|v| !v.is_empty()) && std::env::var("WINIT_UNIX_BACKEND").as_deref() != Ok("x11");
    let mut opts = app::Options {
        present: PresentChoice::default_for(wayland),
        present_given: false,
        frame_latency: 1,
        frame_cap_hz: None,
        cap_given: false,
        trace: false,
        record: true,
        out_dir: PathBuf::from("target/feelrig"),
        wayland,
    };
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--present-mode" => {
                opts.present = PresentChoice::parse(value(&mut it, a)?)?;
                opts.present_given = true;
            }
            "--frame-latency" => {
                opts.frame_latency = match value(&mut it, a)? {
                    "1" => 1,
                    "2" => 2,
                    v => return Err(format!("--frame-latency {v} is not 1 or 2")),
                }
            }
            "--frame-cap-hz" => {
                let v = value(&mut it, a)?;
                opts.frame_cap_hz = match v {
                    "none" => None,
                    n => Some(
                        n.parse::<f64>()
                            .ok()
                            .filter(|h| h.is_finite() && *h >= 1.0)
                            .ok_or(format!("--frame-cap-hz {n} is not a rate of 1 or more, or none"))?,
                    ),
                };
                opts.cap_given = true;
            }
            "--trace" => opts.trace = true,
            "--no-record" => opts.record = false,
            "--out-dir" => opts.out_dir = PathBuf::from(value(&mut it, a)?),
            other => return Err(format!("{other} is not a flag of the rig (see --help)")),
        }
    }
    if !opts.cap_given && !opts.present.vsynced() {
        opts.frame_cap_hz = Some(240.0);
    }
    Ok(app::run(opts))
}

fn run_replay(args: &[String]) -> Result<ExitCode, String> {
    let mut it = args.iter();
    let file = it.next().ok_or("replay needs a recording file (see --help)")?;
    let (mut batch, mut png, mut check, mut adapter) = (Batch::Frames, None, None, AdapterChoice::Any);
    let mut options = ReplayOptions::default();
    let mut label = None;
    while let Some(a) = it.next() {
        match a.as_str() {
            "--batch" => batch = Batch::parse(value(&mut it, a)?)?,
            "--png" => png = Some(PathBuf::from(value(&mut it, a)?)),
            "--check-batching" => {
                let v = value(&mut it, a)?;
                check = Some(v.parse::<u64>().map_err(|_| format!("--check-batching {v}: the seed is not a whole number"))?);
            }
            "--recipe" => options.recipe = Some(value(&mut it, a)?.to_owned()),
            "--paced" => options.paced = true,
            "--land-wet" => match value(&mut it, a)? {
                "joined" => options.land_wet = LandWet::Joined,
                "worker" => options.land_wet = LandWet::Worker,
                "displaced" => options.land_wet = LandWet::Displaced,
                v @ ("A" | "a" | "B" | "b") => label = Some(v),
                v => return Err(format!("--land-wet {v} is not joined, worker, displaced, A or B")),
            },
            "--adapter" => {
                adapter = match value(&mut it, a)? {
                    "software" => AdapterChoice::Software,
                    "any" => AdapterChoice::Any,
                    v => return Err(format!("--adapter {v} is not software or any")),
                }
            }
            other => return Err(format!("{other} is not a flag of replay (see --help)")),
        }
    }
    let recipes = development_recipes()?;
    let bytes = files::read_bounded(&PathBuf::from(file), feelrig::record::MAX_BYTES)?;
    let rec = Recording::read(&bytes, &recipes)?;
    if let Some(l) = label {
        options.land_wet = rec.land_variant(l).map_err(|e| format!("--land-wet {l}: {e}"))?;
    }
    match rec.land_ab {
        Some([a, b]) => println!("land wet edges: A was {}, B was {}", a.name(), b.name()),
        None => println!("land wet edges: not recorded (a recording made before the A/B mapping was)"),
    }
    let gpu = Gpu::headless(adapter).map_err(|e| format!("no GPU device for the replay: {e}"))?;
    let out = replay_with(gpu.clone(), &rec, batch, &options)?;
    for s in &out.strokes {
        println!(
            "stroke {:>4}  {:<6} {:<11} {:<9} knots {}  body {}",
            s.number,
            s.side.name(),
            s.recipe,
            format!("{:?}", s.end).to_lowercase(),
            s.knots.as_deref().unwrap_or("-"),
            s.body.as_deref().unwrap_or("-")
        );
    }
    println!("raster canvas {}", out.raster);
    if !out.tail.is_empty() {
        let line = |name: &str, v: Vec<f64>| {
            if let Some(s) = Spread::of(v) {
                println!("land tail {name:<11} p50 {:>8.2}  p95 {:>8.2}  max {:>8.2}  (n {})", s.p50, s.p95, s.max, s.n);
            }
        };
        line("lag frames", out.tail.iter().map(|l| l.frames as f64).collect());
        line("lag ms", out.tail.iter().map(|l| l.ms).collect());
        line("compute ms", out.tail.iter().filter_map(|l| l.compute_ms).collect());
        if !options.paced {
            println!("land tail: not paced (--paced feeds frames at their recorded times), so the lag is not the live one");
        }
    }
    if let Some(path) = png {
        let side = rec.strokes.iter().rev().find(|s| s.end != feelrig::record::StrokeEnd::Cancelled).map_or(Side::Vector, |s| s.side);
        let mut rig = out.rig;
        let picture = rig.picture(side)?;
        files::write_png(&path, &picture)?;
        println!("wrote the {} canvas to {}", side.name(), path.display());
    }
    if let Some(seed) = check {
        let diffs = check_batching(&gpu, &rec, seed, 8)?;
        if diffs.is_empty() {
            println!("batching: the same knots, dry bodies and raster canvas at the recorded frames and 8 seeded splits");
        } else {
            for d in &diffs {
                println!("batching: {d}");
            }
            return Ok(ExitCode::from(1));
        }
    }
    Ok(ExitCode::SUCCESS)
}

fn run_report(args: &[String]) -> Result<ExitCode, String> {
    let [file] = args else { return Err("report needs one trace file (see --help)".into()) };
    let bytes = files::read_bounded(&PathBuf::from(file), 1 << 30)?;
    let text = String::from_utf8(bytes).map_err(|_| "the trace is not UTF-8 text".to_owned())?;
    print!("{}", feelrig::trace::report(&text)?.text());
    Ok(ExitCode::SUCCESS)
}
