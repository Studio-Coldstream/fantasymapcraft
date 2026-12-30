//! What the paper's edge costs (#166): everything on a map is cut to its sheet's trimmed outline, thousands of points where it is rough and burnt.
//! The same World and City map with `clip_to_paper` and without: a tile of the canvas, and its frames; see the program's docs.

use std::sync::Arc;

use fantasymapcraft_base::Clock;
use fantasymapcraft_base::io::{Name, ReplaceTarget};
use fantasymapcraft_brush_model::Mode;
use fantasymapcraft_derive::{
    Backend, Budget, CancelToken, GivenCoasts, InOrder, LeaveOut, Lod, NoProgress, Partition, Target, View, Work, build_display_list_given_leaving_out,
};
use fantasymapcraft_doc::{Map, MapSettings};
use fantasymapcraft_engine::{Authority, Caller, MemoryLimits, Session};
use fantasymapcraft_geom::{GridPoint, GridRect};
use fantasymapcraft_platform::SystemClock;
use fantasymapcraft_testkit::golden;
use fantasymapcraft_testkit::memfs::MemFs;
use serde_json::{Value, json};

use super::{Args, Bench, Event, Modifiers, PointerButton, Run, Zoom, ms, open_rotating, spread};

/// A tile of the canvas, in pixels.
const TILE: u32 = 256;
/// The zooms, in pixels a map unit: 100 %, and most of a map on the screen.
const ZOOMS: [(&str, f64); 2] = [("100 %", 1.0), ("35 %", 0.35)];
/// The papers: a smooth edge, a rough one, a rough one that is burnt.
const PAPERS: [(&str, f64, f64, f64); 3] = [("smooth", 0.0, 0.0, 0.0), ("rough", 1.0, 1.0, 0.0), ("rough and burnt", 1.0, 1.0, 1.0)];
/// How often a tile is made, of which the least time is told.
const TIMES: usize = 25;

fn said(e: impl std::fmt::Debug) -> String {
    format!("{e:?}")
}

/// The reference map `name` on a sheet of its own, whole on it and with no frame.
fn map(name: &str, (jagged, wear, burn): (f64, f64, f64)) -> Result<Session, String> {
    let commands = golden::sessions()?.remove(name).ok_or("no such map")?;
    let commands: Vec<Value> = commands.into_iter().filter(|c| c["tool"].as_str().is_some_and(|t| t != "finish.frame" && !t.starts_with("paper."))).collect();
    let mut s = golden::made(&commands)?;
    let r = fantasymapcraft_tools::registry().map_err(said)?;
    for (tool, params) in [
        ("paper.set", json!({ "pack": "basics", "preset": "aged", "seed": 9 })),
        ("paper.adjust", json!({ "edge_jaggedness": jagged, "edge_wear": wear, "burn": burn })),
    ] {
        r.invoke(&mut s, tool, params, &Authority::without_files(Caller::Mcp), &CancelToken::new(), &NoProgress).map_err(said)?;
    }
    Ok(s)
}

/// `map`, cut to its paper or not.
fn cut(map: &Map, clip_to_paper: bool) -> Result<Map, String> {
    map.with_settings(MapSettings { clip_to_paper, ..map.settings().clone() }).map_err(said)
}

/// What a tile takes: its list, its picture, in ms, and the points of the outline it is cut to.
#[derive(Clone, Copy)]
struct Tile {
    list: f64,
    drawn: f64,
    points: usize,
}

/// What a tile about `at` takes at `zoom` of each of `maps`, by turns, the paper kept once it is made as the canvas keeps it: the least of [`TIMES`],
/// which is what else the computer does left out.
fn tiles(s: &Session, maps: &[Map; 2], at: [f64; 2], zoom: f64) -> Result<[Tile; 2], String> {
    let (clock, cancel) = (SystemClock::new(), CancelToken::new());
    let q = |v: f64| (v * fantasymapcraft_base::QUANTA_PER_MU as f64) as i64;
    let half = f64::from(TILE) / zoom / 2.0;
    let area = GridRect::new(GridPoint::new(q(at[0] - half), q(at[1] - half)), GridPoint::new(q(at[0] + half), q(at[1] + half)));
    let mut least = [Tile { list: f64::INFINITY, drawn: f64::INFINITY, points: 0 }; 2];
    let given = GivenCoasts::new().with_sheets(Arc::default());
    for _ in 0..TIMES {
        for (map, least) in maps.iter().zip(&mut least) {
            let view = View { id: s.view().1, map, packs: s.packs(), fonts: s.fonts().map_err(said)?, workers: &InOrder };
            let look = s.look().ok_or("no look")?;
            let start = clock.now();
            let mut work = Work::new(Budget::default(), &cancel, &NoProgress);
            let built = build_display_list_given_leaving_out(view, look, (&given, &LeaveOut::default()), Lod::FULL, area, &Partition::none(), &mut work);
            let built = built.map_err(said)?;
            least.list = least.list.min(ms(clock.now().saturating_sub(start)));
            let target = Target::raster(area, TILE, TILE).map_err(said)?;
            let start = clock.now();
            fantasymapcraft_render::CpuBackend.render(&built.list, target, &cancel, &NoProgress).map_err(said)?;
            least.drawn = least.drawn.min(ms(clock.now().saturating_sub(start)));
            least.points = built.content_clip.and_then(|c| built.list.defs().clip(c)).map_or(0, |r| r.rings().map(|r| r.points().len()).sum());
        }
    }
    Ok(least)
}

/// The frames of a view that is drawn, moved to and fro over the paper's right edge, and those of a stroke of the Land brush over it while it is wet.
fn frames(r: &mut Run, edge: f64, zoom: f64, strokes: usize) -> Result<[Vec<f64>; 2], String> {
    let look = |r: &mut Run, x: f64| r.h.state_mut().canvas_look_at(Some(([x, 0.0], zoom)));
    let settle = |r: &mut Run| {
        let from = r.now();
        r.until_drawn(from, &mut Vec::new(), &mut Vec::new())
    };
    let (mut pan, mut wet) = (Vec::new(), Vec::new());
    look(r, edge);
    r.step();
    settle(r)?;
    for n in 0..240 {
        // Back and forth over a hundred pixels, whose tiles are all there after the first time.
        let off = (n % 50 - 25_i32).abs() - 12;
        look(r, edge + f64::from(off) * 4.0 / zoom);
        let took = r.step();
        if n >= 60 {
            pan.push(took);
        }
    }
    look(r, edge);
    r.step();
    settle(r)?;
    if strokes == 0 {
        return Ok([pan, wet]);
    }
    r.take_brush(Mode::Add);
    for n in 0..strokes {
        let to = |r: &Run, k: usize| r.h.state().screen_of([edge + (k as f64 * 3.0 - 90.0) / zoom, (n as f64 * 9.0 - 40.0) / zoom]);
        let press = |pos, pressed| Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
        let first = to(r, 0);
        r.pen(Event::PointerMoved(first));
        r.pen(press(first, true));
        r.step();
        for k in 1..60 {
            let p = to(r, k);
            r.pen(Event::PointerMoved(p));
            wet.push(r.step());
        }
        let last = to(r, 59);
        r.pen(press(last, false));
        r.step();
        settle(r)?;
        r.h.state_mut().run("history.undo", json!({}));
        r.step();
        settle(r)?;
    }
    Ok([pan, wet])
}

/// What is measured.
pub fn measure(a: &Args, bench: &mut Bench) -> Result<(), String> {
    println!(
        "# What cutting to the paper costs (#166)\n\nEach pair: cut to the paper / not cut. A tile is {TILE} pixels square; the list and the picture of it are made on a worker, not in a frame.\n"
    );
    println!("| map, paper, zoom | points of the edge | tile | list ms | drawn ms | more for the cut, ms |\n|---|---|---|---|---|---|");
    let fs = MemFs::new();
    let mut files = Vec::new();
    for name in ["world", "city"] {
        for (paper, jagged, wear, burn) in PAPERS {
            let s = map(name, (jagged, wear, burn))?;
            let whole = s.map().ok_or("no map")?.clone();
            let edge = whole.meta().extent.max().x as f64 / fantasymapcraft_base::QUANTA_PER_MU as f64;
            let maps = [cut(&whole, true)?, cut(&whole, false)?];
            for (named, zoom) in ZOOMS {
                for (place, at) in [("over the edge", [edge, 0.0]), ("in the middle", [0.0, 0.0])] {
                    let [cut, not] = tiles(&s, &maps, at, zoom)?;
                    println!(
                        "| {name}, {paper}, {named} | {} | {place} | {:.1} / {:.1} | {:.1} / {:.1} | {:+.1} |",
                        cut.points,
                        cut.list,
                        not.list,
                        cut.drawn,
                        not.drawn,
                        cut.list + cut.drawn - not.list - not.drawn
                    );
                }
            }
            for (map, cut) in maps.into_iter().zip([true, false]) {
                let file = format!("{name}-{}-{cut}.fmap", files.len());
                let target = ReplaceTarget { dir: Box::new(fs.dir("user")), name: Name::new(&file).map_err(said)? };
                let stamp = fantasymapcraft_format::bundle::Stamp::new("budgets", 0, 0).map_err(said)?;
                Session::with_map(map, None).map_err(said)?.save_to(&target, &stamp).map_err(said)?;
                files.push((format!("{name}, {paper}, {}", if cut { "cut" } else { "not cut" }), file, edge, name == "world"));
            }
        }
    }
    println!(
        "\n| map, paper, zoom, canvas | a view that moves, frame ms p50 / p95 / max (n) | a wet stroke over the edge, frame ms p50 / p95 / max (n) |\n|---|---|---|"
    );
    for on_gpu in [true, false] {
        bench.on_gpu = on_gpu;
        for (what, file, edge, land) in &files {
            for (named, zoom) in ZOOMS {
                let (mut r, ..) = open_rotating(&fs, bench, MemoryLimits::default(), file, (Zoom::Fit, None), None)?;
                let [pan, wet] = frames(&mut r, *edge, zoom, if *land { a.timed.min(10) } else { 0 })?;
                println!("| {what}, {named}, {} | {} | {} |", if on_gpu { "GPU" } else { "CPU" }, spread(&pan), spread(&wet));
            }
        }
    }
    Ok(())
}
