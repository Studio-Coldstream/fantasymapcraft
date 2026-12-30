//! The large dungeon of R7's exit check: 60 × 60 cells, about 300 walls, 80 openings and 2,000 props. How long its edits
//! take and how its frames go while it is panned; see the program's docs.

use fantasymapcraft_base::Clock;
use fantasymapcraft_base::io::{Name, ReplaceTarget};
use fantasymapcraft_derive::{CancelToken, NoProgress};
use fantasymapcraft_doc::{MapKind, Payload};
use fantasymapcraft_engine::{Authority, Caller, MemoryLimits, Registry, Session};
use fantasymapcraft_platform::SystemClock;
use fantasymapcraft_testkit::memfs::MemFs;
use serde_json::{Value, json};

use super::{Args, Bench, Run, Zoom, ms, open_rotating, pct, spread};

/// Rooms each way, and a room's side in map units: five cells of 64.
const ROOMS: i64 = 12;
const ROOM: i64 = 5 * 64;
/// The zooms panned at, in screen pixels a cell, and how far the view moves each frame, in screen pixels: about a
/// thousand a second.
const ZOOMS: [f64; 3] = [17.0, 35.0, 70.0];
const PAN: f64 = 16.0;

struct Made {
    registry: Registry,
    s: Session,
}

impl Made {
    fn run(&mut self, tool: &str, params: Value) -> Result<Value, String> {
        let authority = Authority::without_files(Caller::Mcp);
        let out = self.registry.invoke(&mut self.s, tool, params, &authority, &CancelToken::new(), &NoProgress);
        Ok(out.map_err(|e| format!("{tool}: {e:?}"))?.value)
    }
}

/// The dungeon: rooms side by side, all sharing their walls, a door in every third wall between two, furniture in rows
/// and rubble scattered over each floor.
fn dungeon() -> Result<Made, String> {
    let said = |e: &dyn std::fmt::Debug| format!("{e:?}");
    let look = fantasymapcraft_tools::packs::host_look(MapKind::Battle).map_err(|e| said(&e))?;
    let packs = fantasymapcraft_tools::packs::host_packs().map_err(|e| said(&e))?;
    let s = Session::new().with_look(look).with_packs(packs).with_fonts(fantasymapcraft_tools::host_fonts());
    let mut made = Made { registry: fantasymapcraft_tools::registry().map_err(|e| said(&e))?, s };
    made.run("map.new", json!({"kind": "battle", "seed": 7, "cells": [60, 60], "title": "Sixty by sixty"}))?;
    let floors = ["flagstone", "planks", "dirt"];
    let corner = |i: i64| (i - ROOMS / 2) * ROOM;
    for (n, (x, y)) in (0..ROOMS * ROOMS).map(|n| (corner(n % ROOMS), corner(n / ROOMS))).enumerate() {
        let ring = [[x, y], [x + ROOM, y], [x + ROOM, y + ROOM], [x, y + ROOM]];
        made.run("battle.room", json!({"corners": ring, "floor": floors[n % 3]}))?;
    }
    let told = made.run("battle.describe", json!({}))?;
    let shared = told["walls"].as_array().ok_or("no walls")?.iter().filter(|w| w["rooms"].as_array().is_some_and(|r| r.len() == 2));
    let kinds = ["door", "double_door", "window", "arch", "portcullis"];
    for (n, w) in shared.step_by(3).take(80).enumerate() {
        made.run("battle.opening", json!({"wall": w["wall"], "at": 128, "kind": kinds[n % kinds.len()]}))?;
    }
    let slots = ["prop.barrel", "prop.crate", "prop.chair", "prop.chest"];
    for (n, (x, y)) in (0..ROOMS * ROOMS).map(|n| (corner(n % ROOMS), corner(n / ROOMS))).enumerate() {
        for k in 0..6 {
            let at = [x + 64 + k % 3 * 80, y + 48 + k / 3 * 220];
            made.run("symbol.place", json!({"slot": slots[(n + k as usize) % slots.len()], "x": at[0], "y": at[1]}))?;
        }
        let (a, b) = ([x + 40, y + 80], [x + ROOM - 40, y + ROOM - 80]);
        let floor = [[a, [b[0], a[1]], b, [a[0], b[1]]]];
        made.run("scatter.fill", json!({"polygon": floor, "mix": [{"slot": "prop.rubble", "weight": 1}], "density": 1, "size": [0.4, 0.6], "seed": n}))?;
    }
    Ok(made)
}

/// What is measured.
pub fn measure(a: &Args, bench: &Bench) -> Result<(), String> {
    eprintln!("making the dungeon");
    let mut made = dungeon()?;
    let told = made.run("battle.describe", json!({}))?;
    let count = |of: &str| told[of].as_array().map_or(0, Vec::len);
    let map = made.s.map().ok_or("no map")?;
    let props = map.objects().iter().filter(|o| matches!(o.payload(), Payload::Instance { placement, .. } if !placement.tombstone)).count();
    println!("# Battle budgets (R7's exit)\n");
    println!("60 × 60 cells, {} rooms, {} walls, {} openings, {props} props.\n", count("rooms"), count("walls"), count("openings"));
    let fs = MemFs::new();
    let target = ReplaceTarget { dir: Box::new(fs.dir("user")), name: Name::new("dungeon.fmap").map_err(|e| format!("{e:?}"))? };
    let stamp = fantasymapcraft_format::bundle::Stamp::new("budgets", 0, 0).map_err(|e| format!("{e:?}"))?;
    made.s.save_to(&target, &stamp).map_err(|e| format!("{e:?}"))?;

    // The edits, each undone before the next: what each asks for, from the rooms as they are.
    let pairs: Vec<(u64, u64)> =
        told["walls"].as_array().into_iter().flatten().filter_map(|w| Some((w["rooms"][0].as_u64()?, w["rooms"][1].as_u64()?))).collect();
    let rooms = told["rooms"].as_array().ok_or("no rooms")?;
    let edit = |kind: usize, n: usize| -> (&'static str, Value) {
        let room = &rooms[n * 37 % rooms.len()];
        let at = |i: usize, k: usize| room["bounds"][i][k].as_f64().unwrap_or_default();
        let (x0, y0, x1, y1) = (at(0, 0), at(0, 1), at(1, 0), at(1, 1));
        match kind {
            0 => {
                let (one, other) = pairs[n * 41 % pairs.len()];
                ("battle.merge", json!({"room": one, "with": other}))
            }
            1 => (
                "battle.cut",
                json!({"room": room["room"], "outline": [[x1 - 96.0, y1 - 96.0], [x1 + 8.0, y1 - 96.0], [x1 + 8.0, y1 + 8.0], [x1 - 96.0, y1 + 8.0]]}),
            ),
            _ => ("battle.split", json!({"room": room["room"], "line": [[x0 - 16.0, y0 + 160.0], [x1 + 16.0, y0 + 160.0]]})),
        }
    };
    let clock = SystemClock::new();
    let names = ["join two rooms", "cut a corner", "split a room"];
    println!("| edit | command and commit ms p50 / p95 / max (n) | undo ms |\n|---|---|---|");
    for (kind, name) in names.iter().enumerate() {
        let (mut took, mut undone) = (Vec::new(), Vec::new());
        for n in 0..a.timed {
            let (tool, params) = edit(kind, n);
            let start = clock.now();
            made.run(tool, params)?;
            took.push(ms(clock.now().saturating_sub(start)));
            let start = clock.now();
            made.run("history.undo", json!({}))?;
            undone.push(ms(clock.now().saturating_sub(start)));
        }
        println!("| {name} | {} | {} |", spread(&took), spread(&undone));
    }

    let (mut r, opened, _, _) = open_rotating(&fs, bench, MemoryLimits::default(), "dungeon.fmap", (Zoom::Fit, None), None)?;
    println!("\nOpened and drawn to fit in {opened:.0} ms.\n");
    let px = |cell: f64| cell / 64.0;
    r.h.state_mut().canvas_look_at(Some(([0.0, 0.0], px(35.0))));
    let from = r.now();
    r.step();
    r.until_drawn(from, &mut Vec::new(), &mut Vec::new())?;
    println!(
        "| edit in the editor, 35 pixels a cell | its frame ms p50 / p95 / max (n) | the view current after ms | all drawn, the navigator too, after ms |\n|---|---|---|---|"
    );
    for (kind, name) in names.iter().enumerate() {
        let (mut frames, mut seen, mut done) = (Vec::new(), Vec::new(), Vec::new());
        for n in 0..a.timed.min(30) {
            let (tool, params) = edit(kind, n);
            for (tool, params, counted) in [(tool, params, true), ("history.undo", json!({}), false)] {
                let from = r.now();
                r.h.state_mut().run(tool, params);
                let ran = r.now() - from;
                let mut all = vec![r.step()];
                while !r.h.state().canvas_view_current() && r.now() - from < 10_000.0 {
                    all.push(r.step());
                }
                let current = r.now() - from;
                let drawn = r.until_drawn(from, &mut all, &mut Vec::new())?;
                if counted {
                    frames.push(ran + all.first().copied().unwrap_or_default());
                    frames.extend(all.into_iter().skip(1));
                    seen.push(current);
                    done.push(drawn);
                }
            }
        }
        println!("| {name} | {} | {} | {} |", spread(&frames), spread(&seen), spread(&done));
    }
    println!("\n| pan, pixels a cell | frame ms p50 / p95 / max (n) | p99 | frames over 16 ms | view whole after the pan ms |\n|---|---|---|---|---|");
    for cell in ZOOMS {
        let (frames, after) = pan(&mut r, px(cell))?;
        println!("| {cell} | {} | {:.1} | {} | {after:.0} |", spread(&frames), pct(&frames, 0.99), frames.iter().filter(|&&f| f > 16.0).count());
    }
    println!("\n{}", r.h.state().canvas_route().sentence(false));
    Ok(())
}

/// Pans across the dungeon and back down it at `scale` screen pixels a map unit, [`PAN`] pixels a frame, over tiles not
/// drawn before: the frames' times, and how long after the last the view was whole.
fn pan(r: &mut Run, scale: f64) -> Result<(Vec<f64>, f64), String> {
    let reach = (ROOMS * ROOM / 2) as f64 * 0.8;
    let by = PAN / scale;
    let mut frames = Vec::new();
    let mut at = [-reach, -reach];
    r.h.state_mut().canvas_look_at(Some((at, scale)));
    let from = r.now();
    r.step();
    r.until_drawn(from, &mut Vec::new(), &mut Vec::new())?;
    let mut east = true;
    while at[1] < reach && frames.len() < 900 {
        let next = at[0] + if east { by } else { -by };
        if next.abs() > reach {
            east = !east;
            at[1] += ROOM as f64;
        } else {
            at[0] = next;
        }
        r.h.state_mut().canvas_look_at(Some((at, scale)));
        frames.push(r.step());
    }
    let from = r.now();
    let after = r.until_drawn(from, &mut Vec::new(), &mut Vec::new())?;
    Ok((frames, after))
}
