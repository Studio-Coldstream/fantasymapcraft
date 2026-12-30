//! The ground outdoors on Battle maps (D338): a page of 60 × 40 cells, half of it painted bog and grass, with soft edges and the
//! same page with hard ones. What its drawing takes to make and to write, and its frames; see the program's docs.

use fantasymapcraft_base::Clock;
use fantasymapcraft_base::io::{Name, ReplaceTarget};
use fantasymapcraft_derive::{Backend, Budget, CancelToken, InOrder, Item, Lod, NoProgress, Partition, Target, View, Work, build_display_list};
use fantasymapcraft_doc::MapKind;
use fantasymapcraft_engine::{Authority, Caller, MemoryLimits, Registry, Session};
use fantasymapcraft_geom::{GridPoint, GridRect, MultiPolygon};
use fantasymapcraft_platform::SystemClock;
use fantasymapcraft_testkit::memfs::MemFs;
use serde_json::{Value, json};

use super::{Args, Bench, Zoom, ms, open_rotating, pct, spread};

/// The page in cells, and a cell in map units.
const PAGE: [i64; 2] = [60, 40];
const CELL: f64 = 64.0;
/// Patches of ground each way, each a stroke of a brush [`RADIUS`] cells wide.
const PATCHES: [i64; 2] = [6, 4];
const RADIUS: f64 = 3.0;

fn said(e: impl std::fmt::Debug) -> String {
    format!("{e:?}")
}

fn run(r: &Registry, s: &mut Session, tool: &str, params: Value) -> Result<Value, String> {
    let out = r.invoke(s, tool, params, &Authority::without_files(Caller::Mcp), &CancelToken::new(), &NoProgress);
    Ok(out.map_err(|e| format!("{tool}: {e:?}"))?.value)
}

/// Patch `n` of the page, bog and grass by turns, its edge fading over `softness` cells.
fn patch(n: i64, softness: f64) -> Value {
    let (column, row) = (n % PATCHES[0], n / PATCHES[0]);
    let middle = |i: i64, of: i64, page: i64| ((i as f64 + 0.5) / of as f64 - 0.5) * page as f64 * CELL;
    let (x, y) = (middle(column, PATCHES[0], PAGE[0]), middle(row, PATCHES[1], PAGE[1]));
    let samples: Vec<Value> = [(-2.0, 0.6), (-0.7, -0.7), (0.7, 0.7), (2.0, -0.6)]
        .iter()
        .enumerate()
        .map(|(i, (dx, dy))| json!({"t_ms": i * 50, "x": x + dx * CELL, "y": y + dy * CELL, "scale": 1.0}))
        .collect();
    let kind = if (column + row) % 2 == 0 { "bog" } else { "grass" };
    json!({"kind": kind, "radius": RADIUS * CELL, "softness": softness * CELL, "roughness": 0.5, "device": "synthetic", "samples": samples})
}

fn page(r: &Registry, softness: f64) -> Result<Session, String> {
    let look = fantasymapcraft_tools::packs::host_look(MapKind::Battle).map_err(said)?;
    let packs = fantasymapcraft_tools::packs::host_packs().map_err(said)?;
    let mut s = Session::new().with_look(look).with_packs(packs).with_fonts(fantasymapcraft_tools::host_fonts());
    run(r, &mut s, "map.new", json!({"kind": "battle", "seed": 7, "cells": PAGE, "title": "Ground"}))?;
    for n in 0..PATCHES[0] * PATCHES[1] {
        run(r, &mut s, "surface.paint", patch(n, softness))?;
    }
    Ok(s)
}

fn points(m: &MultiPolygon) -> usize {
    m.rings().map(|r| r.points().len()).sum()
}

/// The paths and points of `items`.
fn size(items: &[Item]) -> (usize, usize) {
    items.iter().fold((0, 0), |(paths, all), item| {
        let (p, q) = match item {
            Item::Path { geom, .. } => (1, points(geom)),
            Item::Group { items, .. } => size(items),
            _ => (0, 0),
        };
        (paths + p, all + q)
    })
}

/// How long `f` takes, the middle of five times.
fn timed<T>(mut f: impl FnMut() -> Result<T, String>) -> Result<(T, f64), String> {
    let clock = SystemClock::new();
    let (mut last, mut all) = (None, Vec::new());
    for _ in 0..5 {
        let start = clock.now();
        last = Some(f()?);
        all.push(ms(clock.now().saturating_sub(start)));
    }
    Ok((last.ok_or("nothing timed")?, pct(&all, 0.5)))
}

/// What the list of `area` of the session's map takes, drawn `px` pixels a cell.
fn row(name: &str, s: &Session, area: GridRect, px: f64) -> Result<(), String> {
    let (map, cancel) = (s.map().ok_or("no map")?, CancelToken::new());
    let look = s.look().ok_or("no look")?;
    let view = || Ok::<_, String>(View { id: s.view().1, map, packs: s.packs(), fonts: s.fonts().map_err(said)?, workers: &InOrder });
    let ((built, spent), made) = timed(|| {
        let mut work = Work::new(Budget::default(), &cancel, &NoProgress);
        let built = build_display_list(view()?, look, Lod::FULL, area, &Partition::none(), &mut work).map_err(said)?;
        Ok((built, work.spent()))
    })?;
    let list = &built.list;
    let quanta = CELL * fantasymapcraft_base::QUANTA_PER_MU as f64;
    let side = |a: i64, b: i64| ((b - a) as f64 / quanta * px).round() as u32;
    let (w, h) = (side(area.min().x, area.max().x), side(area.min().y, area.max().y));
    let target = Target::raster(area, w, h).map_err(said)?;
    let (_, raster) = timed(|| fantasymapcraft_render::CpuBackend.render(list, target, &cancel, &NoProgress).map_err(said))?;
    let (pdf, pdf_ms) = timed(|| fantasymapcraft_render::pdf::to_bytes(list, area, None, None, &cancel, &NoProgress).map_err(said))?;
    let need = fantasymapcraft_render::pdf::required_bytes(list, &cancel).map_err(said)?;
    let ((paths, points), kib) = (size(list.items()), |b: u64| b as f64 / 1024.0);
    println!(
        "| {name} | {made:.1} | {spent} | {paths} | {points} | {:.0} | {w} × {h}: {raster:.0} | {pdf_ms:.0} | {:.0} | {:.1} |",
        kib(list.retained_bytes().unwrap_or(u64::MAX)),
        kib(pdf.len() as u64),
        kib(need) / 1024.0,
    );
    Ok(())
}

/// What is measured.
pub fn measure(a: &Args, bench: &mut Bench) -> Result<(), String> {
    let registry = fantasymapcraft_tools::registry().map_err(said)?;
    println!(
        "# The ground outdoors (D338)\n\n{} × {} cells, {} patches of bog and grass over about half of them.\n",
        PAGE[0],
        PAGE[1],
        PATCHES[0] * PATCHES[1]
    );
    println!(
        "| page | list ms | steps | paths | points | list KiB | drawn on the CPU, ms | PDF ms | PDF KiB | PDF may hold MiB |\n|---|---|---|---|---|---|---|---|---|---|"
    );
    let pages = [("hard edges", 0.0), ("soft, half a cell", 0.5), ("soft, a cell", 1.0)];
    let fs = MemFs::new();
    let q = |cells: i64| cells * (CELL as i64) * fantasymapcraft_base::QUANTA_PER_MU;
    let whole = GridRect::new(GridPoint::new(q(-PAGE[0] / 2), q(-PAGE[1] / 2)), GridPoint::new(q(PAGE[0] / 2), q(PAGE[1] / 2)));
    // About a tile of the canvas at that zoom.
    let part = GridRect::new(GridPoint::new(q(-14), q(-14)), GridPoint::new(q(1), q(1)));
    for (n, (name, softness)) in pages.iter().enumerate() {
        let mut s = page(&registry, *softness)?;
        row(&format!("{name}, whole at 70 pixels a cell"), &s, whole, 70.0)?;
        row(&format!("{name}, 15 cells at 35"), &s, part, 35.0)?;
        let target = ReplaceTarget { dir: Box::new(fs.dir("user")), name: Name::new(&format!("ground{n}.fmap")).map_err(said)? };
        s.save_to(&target, &fantasymapcraft_format::bundle::Stamp::new("budgets", 0, 0).map_err(said)?).map_err(said)?;
    }
    println!(
        "\n| page, canvas | opened and drawn to fit ms | pan at 35 pixels a cell, frame ms p50 / p95 / max (n) | whole after the pan ms | a stroke of the brush, all drawn after ms p50 / p95 / max (n) | caches MiB |\n|---|---|---|---|---|---|"
    );
    let mut routes = Vec::new();
    for on_gpu in [true, false] {
        bench.on_gpu = on_gpu;
        for (n, (name, softness)) in pages.iter().enumerate() {
            let (mut r, opened, _, _) = open_rotating(&fs, bench, MemoryLimits::default(), &format!("ground{n}.fmap"), (Zoom::Fit, None), None)?;
            let scale = 35.0 / CELL;
            let reach = [PAGE[0] as f64 * CELL * 0.32, PAGE[1] as f64 * CELL * 0.3];
            let (mut frames, mut at) = (Vec::new(), [-reach[0], -reach[1]]);
            r.h.state_mut().canvas_look_at(Some((at, scale)));
            let from = r.now();
            r.step();
            r.until_drawn(from, &mut Vec::new(), &mut Vec::new())?;
            for east in [true, false, true] {
                while if east { at[0] < reach[0] } else { at[0] > -reach[0] } {
                    at[0] += if east { 16.0 } else { -16.0 } / scale;
                    r.h.state_mut().canvas_look_at(Some((at, scale)));
                    frames.push(r.step());
                }
                at[1] += reach[1];
            }
            let from = r.now();
            let after = r.until_drawn(from, &mut Vec::new(), &mut Vec::new())?;
            let mut strokes = Vec::new();
            for k in 0..a.timed.min(20) {
                let from = r.now();
                // Over the edge of a patch in view, the other kind: both change.
                let mut over = patch((k as i64 * 7 + 1) % (PATCHES[0] * PATCHES[1]), *softness);
                over["radius"] = json!(CELL);
                over["softness"] = json!(softness * CELL);
                over["kind"] = json!(if over["kind"] == "bog" { "grass" } else { "bog" });
                r.h.state_mut().run("surface.paint", over);
                r.step();
                strokes.push(r.until_drawn(from, &mut Vec::new(), &mut Vec::new())?);
                r.h.state_mut().run("history.undo", json!({}));
                r.step();
                let from = r.now();
                r.until_drawn(from, &mut Vec::new(), &mut Vec::new())?;
            }
            let caches = r.h.state().session().memory().caches as f64 / f64::from(1 << 20);
            let canvas = if on_gpu { "GPU" } else { "CPU" };
            println!("| {name}, {canvas} | {opened:.0} | {} | {after:.0} | {} | {caches:.1} |", spread(&frames), spread(&strokes));
            routes.push(r.h.state().canvas_route().sentence(false));
        }
    }
    routes.dedup();
    println!("\n{}", routes.join("\n"));
    Ok(())
}
