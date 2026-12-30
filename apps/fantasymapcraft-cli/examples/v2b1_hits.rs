//! R5 V2b1's measurements of the hit index (the V2 brief §3), and with `--within` R5 V2b2's of
//! containment (§3's lasso, ruling 10): a timing program, not a test (AGENTS rule 28). It prints
//! the protocol header and a Markdown table per coast size.
//!
//! **The workload**, seeded: a World map of 16k × 12k map units whose land is one coast of 15k,
//! 60k or 250k stored vertices (a waving, jittered ring round an ellipse, a polygon fill applied by the stack
//! rule), 20k placed symbols over the land (one `symbol.place`, then copies at seeded places,
//! inserted at once), 150 lines (100 rivers, 50 roads, by `river.draw` and `route.draw`) and 40
//! realms (`realm.draw`, an 8 × 5 grid over the land); the development look and packs.
//!
//! **The measurements**, each in release, with the session's look and packs as the canvas has
//! them (`Inputs::of_session`):
//!
//! - **cold build, view**: `HitIndex::build` for a 1920 × 1080 view at one map unit a pixel, at the
//!   map's centre (a new key each time: nothing is reused);
//! - **cold build, whole map**: the same for the map's extent;
//! - **pick**: `HitIndex::pick` on a built view index at seeded points in the view, with the
//!   canvas's 4 points at that scale (4 map units);
//! - **commit, rebuild, pick**: 20 commits in a row (`object.transform` moving a seeded symbol in
//!   the view by a map unit), each followed by the view's index built again (its `ViewId` changed)
//!   and a pick; the commit, the rebuild and the pick timed apart, and their sum;
//! - the view index's bytes (`HitIndex::bytes`, what the caches count).
//!
//! **With `--within`** (R5 V2b2), on the same workload with, added before the symbols, two islands
//! 300 map units wide at the map's east and west ends (x = ±7,600), a realm on both (one intent of
//! two rings), and a river from the east island round the north of the coast to the west one
//! (amplitude 200 map units), each timed `HitIndex::within` alone, on an index already built:
//!
//! - **lasso round 20k symbols**: a lasso of 1,000 points round the land at 0.95 of the ellipse,
//!   holding every symbol, asked of the terrain layer only, on the whole map's index;
//! - **lasso round the east island**: a lasso of 400 points round it, every layer, on a
//!   1920 × 1080 view's index there: the realm and the river are drawn inside it there, so both are
//!   checked against one more list built over their whole reach (the whole map's width), and
//!   found outside; its time, and the peak resident memory it adds (Linux's peak RSS, reset
//!   before each through `/proc/self/clear_refs`: the allocator's reuse of freed memory can hide
//!   some of the peak, so it is a lower bound);
//! - **lasso round the whole coast**: a lasso of 1,000 points at 1.08 of the ellipse, every layer,
//!   on the whole map's index: the coast, every symbol, line and realm checked, the lines and
//!   realms against one more list.
//!
//! **Protocol** (r5-plan §5): nearest-rank percentiles over 3 runs pooled, each run on a fresh
//! workload. Picks: 20 warm-up discarded, then 200 timed per run. Builds (the tile's list, the view,
//! the whole map) and commits are timed fewer times (`--build-warm`, `--build-timed`, `--rounds`): at
//! 250k one build takes seconds, so §5's count would take hours. Per run: 2 builds of each discarded,
//! then 20 timed; 2 commits discarded, then `--rounds` (1) rounds of 20 commits in a row.
//!
//! **With `--save 2`** (R5 V3c, C4; `--save 1` before V3c2), on V2b1's workload: the editor's frame block of a save, the
//! continuous save's write of the file, `Session::save_to` (the format 0 bundle of the committed
//! map, its durable write through a `ReplaceTarget` into the maps folder of a fresh data folder in
//! the system's temporary folder, and the `Saved` mark in the journal), on a session attached to
//! its recovery folder there, each save after one commit (`object.transform`, not timed), as the
//! idle write follows edits. Timed `--build-warm` and `--build-timed` times per run; the file's size
//! is printed. A p95 over 50 ms at any size calls for V3c2 (saves on a worker).
//!
//! **With `--save 1`, since R5 V3c2** the save runs as the editor now runs it: on the frame,
//! `Session::save_snapshot` and the worker thread's start, then, once the thread has written the
//! file (`SaveSnapshot::write`: the bundle, its durable write, the folder's sync), `Session::mark_saved`.
//! The frame block is the two frame parts' sum; the worker's time is printed beside it. `--save 2`
//! measures V3c's whole `save_to` on the frame, for comparison on the same machine.
//!
//! ```text
//! cargo run --release -p fantasymapcraft-cli --example v2b1_hits
//! cargo run --release -p fantasymapcraft-cli --example v2b1_hits -- --save 1
//! cargo run --release -p fantasymapcraft-cli --example v2b1_hits -- --coasts 15000 --warm 2 --timed 10 --runs 1
//! ```
//!
//! Options: `--coasts 15000,60000,250000`, `--rivers 100`, `--roads 50`, `--realms 1` (0: none),
//! `--instances 20000` (to find what a build spends its time on), `--warm 20`, `--timed 200`, `--runs 3`,
//! `--build-warm 2`, `--build-timed 20`, `--rounds 1`, `--seed 0x2B1`, `--commit SHA`, `--tile-only 1` (the tile's list alone, #337), `--tile-at X,Y` (the tile's least corner in map units, `0,0`; `coast`: centred on the coast's first vertex); `--within 1`
//! for V2b2's, its lassos timed `--build-warm` and `--build-timed` times per run (`--warm` and
//! `--timed` for the lasso round the symbols); `--save 1` for V3c2's saves, `--save 2` for V3c's.

#[path = "../../../crates/engine/tests/memory/protocol.rs"]
mod protocol;

use std::process::ExitCode;
use std::time::{Duration, Instant};

use fantasymapcraft_base::{Limits, MapId, Mu, Quanta, Seed};
use fantasymapcraft_brush_model::{BrushId, BrushRef, Entry, Mode, Outline, Painted, PolygonEntry};
use fantasymapcraft_derive::{Budget, CancelToken, NoProgress, Work};
use fantasymapcraft_doc::{Bookkeeping, CoreKind, Map, MapKind, MapMeta, ObjectContent, PaintedKind, Payload};
use fantasymapcraft_engine::{Authority, Caller, Registry, Session};
use fantasymapcraft_geom::{BooleanBudget, GridPoint, GridRect, MultiPolygon};
use fantasymapcraft_tools::interact::select::{Extents, HitIndex, Inputs};
use fantasymapcraft_tools::interact::shape::Shape;
use serde_json::{Value, json};

const MU: i64 = 1024;
/// The map's half extent: 16k × 12k map units.
const HALF: (i64, i64) = (8_000, 6_000);
/// The coast's ellipse.
const RADII: (f64, f64) = (7_000.0, 5_000.0);
const INSTANCES: usize = 20_000;
const RIVERS: usize = 100;
const ROADS: usize = 50;
const REALMS: (i64, i64) = (8, 5);
/// The view: 1920 × 1080 map units, at one map unit a pixel.
const VIEW: (i64, i64) = (1920, 1080);
/// The canvas's 4 points at one map unit a pixel.
const TOLERANCE_MU: i64 = 4;
const COMMITS: usize = 20;

/// SplitMix64, so every run draws the same workload.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    fn unit(&mut self) -> f64 {
        (self.next() >> 11) as f64 / (1u64 << 53) as f64
    }

    /// A point inside the ellipse scaled by `within` (0 to 1), in map units.
    fn inside(&mut self, within: f64) -> (f64, f64) {
        loop {
            let (x, y) = (2.0 * self.unit() - 1.0, 2.0 * self.unit() - 1.0);
            if x * x + y * y <= 1.0 {
                return (x * RADII.0 * within, y * RADII.1 * within);
            }
        }
    }
}

struct Options {
    coasts: Vec<usize>,
    warm: usize,
    timed: usize,
    runs: usize,
    build_warm: usize,
    build_timed: usize,
    rounds: usize,
    seed: u64,
    commit: Option<String>,
    /// The workload's counts, for finding what a build spends its time on.
    rivers: usize,
    roads: usize,
    realms: bool,
    instances: usize,
    /// V2b2's containment measurements instead of V2b1's.
    within: bool,
    /// The save measurements instead of V2b1's: 1 V3c2's (a snapshot on the frame, the write on a
    /// thread), 2 V3c's (`save_to` on the frame); 0 none.
    save: u8,
    /// Only the tile's list (#337's before and after).
    tile_only: bool,
    /// The tile's least corner, in map units; `None`: centred on the coast's first vertex.
    tile_at: Option<(i64, i64)>,
}

fn options() -> Result<Options, String> {
    let mut o = Options {
        coasts: vec![15_000, 60_000, 250_000],
        warm: 20,
        timed: 200,
        runs: 3,
        build_warm: 2,
        build_timed: 20,
        rounds: 1,
        seed: 0x2B1,
        commit: None,
        rivers: RIVERS,
        roads: ROADS,
        realms: true,
        instances: INSTANCES,
        within: false,
        save: 0,
        tile_only: false,
        tile_at: Some((0, 0)),
    };
    let mut args = std::env::args().skip(1);
    while let Some(flag) = args.next() {
        let value = args.next().ok_or(format!("{flag} needs a value"))?;
        let num = |v: &str| -> Result<usize, String> { v.parse().map_err(|_| format!("{flag}: not a number: {v}")) };
        match flag.as_str() {
            "--coasts" => o.coasts = value.split(',').map(num).collect::<Result<_, _>>()?,
            "--warm" => o.warm = num(&value)?,
            "--timed" => o.timed = num(&value)?,
            "--runs" => o.runs = num(&value)?,
            "--build-warm" => o.build_warm = num(&value)?,
            "--build-timed" => o.build_timed = num(&value)?,
            "--rounds" => o.rounds = num(&value)?,
            "--seed" => o.seed = u64::from_str_radix(value.trim_start_matches("0x"), 16).map_err(|_| format!("--seed: not hex: {value}"))?,
            "--commit" => o.commit = Some(value),
            "--rivers" => o.rivers = num(&value)?,
            "--roads" => o.roads = num(&value)?,
            "--realms" => o.realms = value != "0",
            "--instances" => o.instances = num(&value)?.max(1),
            "--within" => o.within = value != "0",
            "--save" => o.save = u8::try_from(num(&value)?.min(2)).unwrap_or(0),
            "--tile-only" => o.tile_only = value != "0",
            "--tile-at" if value == "coast" => o.tile_at = None,
            "--tile-at" => {
                let at: Vec<i64> = value.split(',').map(|v| v.trim().parse().map_err(|_| format!("--tile-at: not a number: {v}"))).collect::<Result<_, _>>()?;
                let [x, y] = at[..] else { return Err("--tile-at takes X,Y".to_owned()) };
                o.tile_at = Some((x, y));
            }
            other => return Err(format!("unknown option {other}")),
        }
    }
    Ok(o)
}

fn call(r: &Registry, s: &mut Session, name: &str, params: Value) -> Result<Value, String> {
    r.invoke(s, name, params, &Authority::without_files(Caller::Cli), &CancelToken::new(), &NoProgress).map(|o| o.value).map_err(|e| format!("{name}: {e:?}"))
}

/// The coast: `n` vertices round the ellipse, its radius waving at six seeded scales (about 4 %
/// in all, the finest a wave every hundred map units or so) and each vertex jittered by up to
/// 0.05 map units, so it is jagged at every size without spikes.
fn coast(n: usize, rng: &mut Rng) -> Vec<GridPoint> {
    let waves: Vec<(f64, f64, f64)> =
        [(5.0, 0.015), (13.0, 0.01), (31.0, 0.007), (71.0, 0.004), (151.0, 0.0025), (331.0, 0.0015)].iter().map(|&(f, a)| (f, a, rng.unit())).collect();
    (0..n)
        .map(|i| {
            let t = i as f64 / n as f64;
            let (s, c) = fantasymapcraft_base::canon::canon_sin_cos(t);
            let k = 1.0 + waves.iter().map(|&(f, a, phase)| a * fantasymapcraft_base::canon::canon_sin_cos(f * t + phase).0).sum::<f64>();
            let jitter = |rng: &mut Rng| (rng.unit() - 0.5) * 0.1;
            GridPoint::new(((RADII.0 * k * c + jitter(rng)) * MU as f64).round() as i64, ((RADII.1 * k * s + jitter(rng)) * MU as f64).round() as i64)
        })
        .collect()
}

/// A session on the workload's map with `vertices` coast vertices.
fn workload(r: &Registry, o: &Options, vertices: usize, seed: u64) -> Result<Session, String> {
    let mut rng = Rng(seed);
    let mut bk = Bookkeeping::default();
    let meta = MapMeta {
        id: MapId::from_bytes([0x2B; 16]),
        kind: MapKind::World,
        title: "V2b1".into(),
        extent: GridRect::new(GridPoint::new(-HALF.0 * MU, -HALF.1 * MU), GridPoint::new(HALF.0 * MU, HALF.1 * MU)),
        seed: Seed(seed),
        grid: None,
        min_feature_mu: 0.5,
        limits: Limits::default(),
    };
    let map = Map::new(meta, &mut bk).map_err(|e| format!("{e:?}"))?;
    let limits = map.meta().limits;
    let body = MultiPolygon::from_loops(&[coast(vertices, &mut rng)], &limits, &BooleanBudget::default()).map_err(|e| format!("{e:?}"))?;
    let brush = BrushRef { id: BrushId::new("land.fill").map_err(|e| format!("{e:?}"))?, version: 1 };
    let ids = bk.ids.allocate().map_err(|e| format!("{e:?}"))?;
    let fill = Entry::polygon(PolygonEntry { id: ids, brush, seed: Seed(3), mode: Mode::Add, body, tips: None }).map_err(|e| format!("{e:?}"))?;
    let outline = fantasymapcraft_engine::apply_entry(&Outline::empty(), &fill, None, Mu(0.5), &limits).map_err(|e| format!("{e:?}"))?.outline;
    let content = ObjectContent::new("Coast", Payload::Painted { kind: PaintedKind::Region, painted: Painted { base: None, entries: vec![fill], outline } });
    let (map, _) = map.with_new_object(CoreKind::WorldLand, None, content, &mut bk).map_err(|e| format!("{e:?}"))?;
    let look = fantasymapcraft_engine::looks::development(MapKind::World).map_err(|e| format!("{e:?}"))?;
    let packs = fantasymapcraft_tools::packs::development_packs().map_err(|e| format!("{e:?}"))?;
    let mut s = Session::with_map(map, Some(look.clone())).map_err(|e| format!("{e:?}"))?.with_packs(packs.clone());
    let p = |(x, y): (f64, f64)| json!([x, y]);
    for i in 0..o.rivers {
        let (x, y) = rng.inside(0.8);
        let steps: Vec<Value> = (0..4).map(|k| p((x + 60.0 * f64::from(k), y + 25.0 * f64::from(k % 2)))).collect();
        call(r, &mut s, "river.draw", json!({ "steps": steps, "seed": i }))?;
    }
    for _ in 0..o.roads {
        let (x, y) = rng.inside(0.8);
        call(r, &mut s, "route.draw", json!({ "class": "road", "steps": [p((x, y)), p((x + 150.0, y + 40.0)), p((x + 300.0, y))] }))?;
    }
    if o.within {
        distant(r, &mut s)?;
    }
    let (w, h) = (2.0 * RADII.0 / REALMS.0 as f64, 2.0 * RADII.1 / REALMS.1 as f64);
    for i in (0..REALMS.0).filter(|_| o.realms) {
        for j in 0..REALMS.1 {
            let (x0, y0) = (-RADII.0 + w * i as f64, -RADII.1 + h * j as f64);
            let rings = json!([[[x0, y0], [x0 + w, y0], [x0 + w, y0 + h], [x0, y0 + h]]]);
            call(r, &mut s, "realm.draw", json!({ "name": format!("Realm {i}-{j}"), "colour": format!("realm_{}", 1 + (i + j) % 8), "rings": rings }))?;
        }
    }
    // One symbol placed by the command, then copies of it at seeded places, inserted at once.
    call(r, &mut s, "symbol.place", json!({ "slot": "forest.tree", "x": 0, "y": 0, "seed": 1 }))?;
    let map = s.map().ok_or("no map")?.clone();
    let first = map.objects().iter().find(|o| matches!(o.payload(), Payload::Instance { .. })).ok_or("no symbol")?.content().clone();
    let mut copies = Vec::with_capacity(o.instances - 1);
    for _ in 1..o.instances {
        let mut c = first.clone();
        let (x, y) = rng.inside(0.9);
        if let Payload::Instance { xform, .. } = &mut c.payload {
            xform.x = (x * MU as f64).round() as i64;
            xform.y = (y * MU as f64).round() as i64;
        }
        copies.push(c);
    }
    let mut bk = Bookkeeping::default();
    bk.ids.raise_floor(map.max_id().map_or(1, |m| m.raw() + 1));
    let (map, _) = map.with_new_objects(CoreKind::WorldTerrain, None, copies, &mut bk).map_err(|e| format!("{e:?}"))?;
    Ok(Session::with_map(map, Some(look)).map_err(|e| format!("{e:?}"))?.with_packs(packs))
}

/// The east and west islands' centres' x, in map units.
const ISLANDS: f64 = 7_600.0;

/// V2b2's additions: two islands at the map's east and west ends, a realm on both, and a river
/// from the east one round the north of the coast to the west one.
fn distant(r: &Registry, s: &mut Session) -> Result<(), String> {
    let square = |x: f64, half: f64| json!([[x - half, -half], [x + half, -half], [x + half, half], [x - half, half]]);
    for x in [ISLANDS, -ISLANDS] {
        call(r, s, "land.fill_polygon", json!({ "rings": [square(x, 150.0)] }))?;
    }
    call(r, s, "realm.draw", json!({ "name": "Two Shores", "colour": "realm_3", "rings": [square(ISLANDS, 200.0), square(-ISLANDS, 200.0)] }))?;
    let preset = json!({ "amplitude": 200, "wavelength": 900, "mouth_width": 12, "taper": 0.5, "jaggedness": 0.2 });
    let steps = json!([[ISLANDS, 0], [ISLANDS, 5_600], [-ISLANDS, 5_600], [-ISLANDS, 0]]);
    call(r, s, "river.draw", json!({ "steps": steps, "preset": preset, "seed": 7 }))?;
    Ok(())
}

/// A jagged ring of `n` points round (`cx`, `cy`) with radii `rx`, `ry` (map units), each point
/// moved in or out by up to 1 %.
fn lasso(n: usize, (cx, cy): (f64, f64), (rx, ry): (f64, f64), rng: &mut Rng) -> Vec<GridPoint> {
    (0..n)
        .map(|i| {
            let (sin, cos) = fantasymapcraft_base::canon::canon_sin_cos(i as f64 / n as f64);
            let k = 1.0 + 0.02 * (rng.unit() - 0.5);
            GridPoint::new(((cx + rx * k * cos) * MU as f64).round() as i64, ((cy + ry * k * sin) * MU as f64).round() as i64)
        })
        .collect()
}

/// The process's resident memory and its peak since the last reset, in bytes (Linux).
fn resident() -> Option<(u64, u64)> {
    let status = std::fs::read_to_string("/proc/self/status").ok()?;
    let kib = |key: &str| status.lines().find_map(|l| l.strip_prefix(key)?.trim().strip_suffix("kB")?.trim().parse::<u64>().ok());
    Some((kib("VmRSS:")? * 1024, kib("VmHWM:")? * 1024))
}

/// Resets the peak resident memory to what is resident now (Linux).
fn reset_peak() -> bool {
    std::fs::write("/proc/self/clear_refs", "5").is_ok()
}

#[derive(Default)]
struct Contained {
    symbols: Vec<Duration>,
    island: Vec<Duration>,
    coast: Vec<Duration>,
    /// The most peak resident memory a lasso round the island added, when measured.
    island_peak: Option<u64>,
    /// What each lasso selected, and left out unchecked, the last time.
    selected: [(usize, usize); 3],
    /// Why the first left out unchecked was, by lasso, the last time.
    why: [Option<String>; 3],
}

/// `HitIndex::within` of `shape` on `index`, timed; what it selected and left unchecked, and the
/// first one's why.
type Timed = (Duration, usize, usize, Option<String>);
fn timed_within(s: &Session, index: &HitIndex, shape: &Shape, layers: Option<&[fantasymapcraft_doc::LayerId]>) -> Result<Timed, String> {
    let inputs = Inputs::of_session(s).map_err(|e| format!("{e:?}"))?;
    let cancel = CancelToken::new();
    let mut work = Work::new(Budget::default(), &cancel, &NoProgress);
    let start = Instant::now();
    let found = index.within(&inputs, shape, layers, &mut Extents::new(), &mut work).map_err(|e| format!("{e:?}"))?.ok_or("outside the index")?;
    let took = start.elapsed();
    Ok((took, found.inside.len(), found.unchecked.len(), found.unchecked.first().map(|(_, why)| why.english())))
}

fn within_run(r: &Registry, o: &Options, vertices: usize, seed: u64, all: &mut Contained) -> Result<(), String> {
    let s = workload(r, o, vertices, seed)?;
    let map = s.map().ok_or("no map")?;
    let limits = map.meta().limits;
    let terrain = map.layers().iter().find(|c| c.kind == CoreKind::WorldTerrain).and_then(|c| c.nodes.first()).map(|n| n.id).ok_or("no terrain layer")?;
    let mut rng = Rng(seed ^ 0xB2B2);
    let shape = |points: Vec<GridPoint>| Shape::ring(&points, &limits).map_err(|e| format!("{e:?}"));
    let (whole, _) = build(&s, map.meta().extent)?;
    let symbols = shape(lasso(1_000, (0.0, 0.0), (RADII.0 * 0.95, RADII.1 * 0.95), &mut rng))?;
    for i in 0..o.warm + o.timed {
        let (t, n, unchecked, why) = timed_within(&s, &whole, &symbols, Some(&[terrain]))?;
        (all.selected[0], all.why[0]) = ((n, unchecked), why);
        if i >= o.warm {
            all.symbols.push(t);
        }
    }
    let view = GridRect::new(
        GridPoint::new(((ISLANDS - VIEW.0 as f64 / 2.0) as i64) * MU, -VIEW.1 / 2 * MU),
        GridPoint::new(((ISLANDS + VIEW.0 as f64 / 2.0) as i64) * MU, VIEW.1 / 2 * MU),
    );
    let (east, _) = build(&s, view)?;
    let island = shape(lasso(400, (ISLANDS, 0.0), (250.0, 250.0), &mut rng))?;
    for i in 0..o.build_warm + o.build_timed {
        let before = resident().filter(|_| reset_peak());
        let (t, n, unchecked, why) = timed_within(&s, &east, &island, None)?;
        let added = before.and_then(|(rss, _)| Some(resident()?.1.saturating_sub(rss)));
        (all.selected[1], all.why[1]) = ((n, unchecked), why);
        if i >= o.build_warm {
            all.island.push(t);
            if let Some(a) = added {
                all.island_peak = Some(all.island_peak.unwrap_or(0).max(a));
            }
        }
    }
    let coast = shape(lasso(1_000, (0.0, 0.0), (RADII.0 * 1.08, RADII.1 * 1.08), &mut rng))?;
    for i in 0..o.build_warm + o.build_timed {
        let (t, n, unchecked, why) = timed_within(&s, &whole, &coast, None)?;
        (all.selected[2], all.why[2]) = ((n, unchecked), why);
        if i >= o.build_warm {
            all.coast.push(t);
        }
    }
    Ok(())
}

fn within_report(o: &Options, vertices: usize, all: &mut Contained) {
    let realms = if o.realms { REALMS.0 * REALMS.1 } else { 0 };
    println!(
        "## Containment: coast of {vertices} vertices, {} symbols, {} rivers, {} roads, {realms} realms, and the distant realm and river\n",
        o.instances,
        o.rivers + 1,
        o.roads
    );
    println!("| Measurement | samples | p50 ms | p95 ms | max ms | selected | unchecked |\n|---|---|---|---|---|---|---|");
    for (name, samples, (selected, unchecked)) in [
        ("lasso round 20k symbols (terrain layer, whole map's index)", &mut all.symbols, all.selected[0]),
        ("lasso round the east island (every layer, view's index; the realm and river built whole)", &mut all.island, all.selected[1]),
        ("lasso round the whole coast (every layer, whole map's index)", &mut all.coast, all.selected[2]),
    ] {
        let n = samples.len();
        let (p50, p95, max) = (percentile(samples, 50.0), percentile(samples, 95.0), percentile(samples, 100.0));
        println!("| {name} | {n} | {} | {} | {} | {selected} | {unchecked} |", ms(p50), ms(p95), ms(max));
    }
    let peak = all.island_peak.map_or("not measured (no /proc)".to_owned(), |b| format!("{:.1} MiB", b as f64 / f64::from(1 << 20)));
    println!("\nThe lasso round the east island added at most {peak} of peak resident memory.\n");
    for (name, why) in ["round the symbols", "round the east island", "round the whole coast"].iter().zip(&all.why) {
        if let Some(why) = why {
            println!("The lasso {name} left the first it could not check out because: {why}\n");
        }
    }
}

/// Nearest-rank percentile of `samples` (sorted here).
fn percentile(samples: &mut [Duration], p: f64) -> Duration {
    samples.sort();
    let rank = ((p / 100.0) * samples.len() as f64).ceil().max(1.0) as usize;
    samples.get(rank - 1).copied().unwrap_or_default()
}

fn ms(d: Duration) -> String {
    format!("{:.3}", d.as_secs_f64() * 1000.0)
}

fn build(s: &Session, area: GridRect) -> Result<(HitIndex, Duration), String> {
    let inputs = Inputs::of_session(s).map_err(|e| format!("{e:?}"))?;
    let cancel = CancelToken::new();
    let mut work = Work::new(Budget::default(), &cancel, &NoProgress);
    let start = Instant::now();
    let index = HitIndex::build(&inputs, area, &mut work).map_err(|e| format!("{e:?}"))?;
    Ok((index, start.elapsed()))
}

/// `derive`'s list alone for `area`, as a canvas tile builds it: what the index's build adds to.
fn list(s: &Session, area: GridRect) -> Result<(Duration, Vec<String>), String> {
    let inputs = Inputs::of_session(s).map_err(|e| format!("{e:?}"))?;
    let cancel = CancelToken::new();
    let mut work = Work::new(Budget::default(), &cancel, &NoProgress);
    let view = fantasymapcraft_derive::View {
        id: inputs.view,
        map: inputs.map,
        packs: inputs.packs,
        fonts: fantasymapcraft_derive::Fonts::none(),
        workers: &fantasymapcraft_derive::InOrder,
    };
    let start = Instant::now();
    let built = fantasymapcraft_derive::build_display_list(
        view,
        inputs.look(),
        fantasymapcraft_derive::Lod::FULL,
        area,
        &fantasymapcraft_derive::Partition::none(),
        &mut work,
    )
    .map_err(|e| format!("{e:?}"))?;
    let took = start.elapsed();
    use fantasymapcraft_base::Explain;
    Ok((took, built.notices.iter().map(|n| n.message().english()).collect()))
}

#[derive(Default)]
struct Samples {
    tile: Vec<Duration>,
    view: Vec<Duration>,
    whole: Vec<Duration>,
    pick: Vec<Duration>,
    commit: Vec<Duration>,
    rebuild: Vec<Duration>,
    repick: Vec<Duration>,
    round: Vec<Duration>,
    bytes: u64,
    hits: usize,
    /// What the tile's list says it does not draw as asked (its notices), once.
    notices: Vec<String>,
}

fn run(r: &Registry, o: &Options, vertices: usize, seed: u64, all: &mut Samples) -> Result<(), String> {
    let mut s = workload(r, o, vertices, seed)?;
    let view = GridRect::new(GridPoint::new(-VIEW.0 / 2 * MU, -VIEW.1 / 2 * MU), GridPoint::new(VIEW.0 / 2 * MU, VIEW.1 / 2 * MU));
    let extent = s.map().ok_or("no map")?.meta().extent;
    let mut rng = Rng(seed ^ 0xF00D);
    let point = |rng: &mut Rng| GridPoint::new(((rng.unit() - 0.5) * (VIEW.0 * MU) as f64) as i64, ((rng.unit() - 0.5) * (VIEW.1 * MU) as f64) as i64);
    // A tile of the canvas at one map unit a pixel: 256 map units at the view's centre, or at
    // `--tile-at`.
    let corner = match o.tile_at {
        Some((x, y)) => GridPoint::new(x * MU, y * MU),
        None => {
            let map = s.map().ok_or("no map")?;
            let coast = map.objects().iter().find_map(|ob| match ob.payload() {
                Payload::Painted { kind: PaintedKind::Region, painted } => painted.outline.polygons().next().and_then(|p| p.outer().points().next()),
                _ => None,
            });
            let c = coast.ok_or("no coast")?;
            GridPoint::new(c.x - 128 * MU, c.y - 128 * MU)
        }
    };
    let tile = GridRect::new(corner, GridPoint::new(corner.x + 256 * MU, corner.y + 256 * MU));
    for i in 0..o.build_warm + o.build_timed {
        let (t, notices) = list(&s, tile)?;
        all.notices = notices;
        if i >= o.build_warm {
            all.tile.push(t);
        }
    }
    if o.tile_only {
        return Ok(());
    }
    for i in 0..o.build_warm + o.build_timed {
        let (_, t) = build(&s, view)?;
        if i >= o.build_warm {
            all.view.push(t);
        }
    }
    for i in 0..o.build_warm + o.build_timed {
        let (_, t) = build(&s, extent)?;
        if i >= o.build_warm {
            all.whole.push(t);
        }
    }
    let (index, _) = build(&s, view)?;
    all.bytes = all.bytes.max(index.bytes().unwrap_or(u64::MAX));
    for i in 0..o.warm + o.timed {
        let at = point(&mut rng);
        let start = Instant::now();
        let picked = index.pick(at, Quanta(TOLERANCE_MU * MU), None).ok_or("outside")?;
        let t = start.elapsed();
        all.hits += picked.hits.len();
        if i >= o.warm {
            all.pick.push(t);
        }
    }
    // Symbols in the view, to move.
    let movable: Vec<u64> = {
        let map = s.map().ok_or("no map")?;
        map.objects()
            .iter()
            .filter(|ob| matches!(ob.payload(), Payload::Instance { xform, .. } if view.contains(xform.point())))
            .map(|ob| ob.id().raw())
            .collect()
    };
    // Warm-up commits, then `rounds` runs of 20 in a row.
    for n in 0..o.build_warm + o.rounds * COMMITS {
        let id = movable.get((rng.next() % movable.len().max(1) as u64) as usize).copied().ok_or("no symbol in view")?;
        let start = Instant::now();
        call(r, &mut s, "object.transform", json!({ "ids": [id], "move_by": [1, 0] }))?;
        let commit = start.elapsed();
        let (index, rebuild) = build(&s, view)?;
        let start = Instant::now();
        index.pick(point(&mut rng), Quanta(TOLERANCE_MU * MU), None).ok_or("outside")?;
        let pick = start.elapsed();
        if n >= o.build_warm {
            all.commit.push(commit);
            all.rebuild.push(rebuild);
            all.repick.push(pick);
            all.round.push(commit + rebuild + pick);
        }
    }
    Ok(())
}

/// V3c's measurement (C4): `Session::save_to` into the maps folder of a fresh data folder, on a
/// session attached to its recovery folder, each save after one untimed commit. The samples, and
/// the file's size.
fn save_run(r: &Registry, o: &Options, vertices: usize, seed: u64, all: &mut Vec<Duration>, worker: &mut Vec<Duration>) -> Result<u64, String> {
    use fantasymapcraft_base::io::{Authority as _, Name, PathRequest};
    use fantasymapcraft_platform::authority::{AppPrivate, UserAuthority};
    let mut s = workload(r, o, vertices, seed)?;
    let root = std::env::temp_dir().join(format!("fmc-v3c-save-{}-{seed:x}", std::process::id()));
    let e = |e: fantasymapcraft_base::io::IoRefusal| e.detail().to_owned();
    let app = AppPrivate::at(&root).map_err(e)?;
    let id = s.map().ok_or("no map")?.meta().id.to_string();
    let folder = app.recovery(&Name::new(&id).map_err(e)?).map_err(e)?;
    let stamp = fantasymapcraft_format::Stamp::new("fantasymapcraft/v3c-save", 1_800_000_000_000, 1_800_000_000_000).map_err(|e| format!("{e:?}"))?;
    let options = fantasymapcraft_engine::DurableOptions::new(stamp.clone(), std::sync::Arc::new(fantasymapcraft_platform::SystemWallClock));
    let attached = s.attach(folder, options);
    app.maps().map_err(e)?;
    let path = app.path().join("maps").join("Untitled map.fmap");
    let target = UserAuthority.replace_target(&PathRequest::new(path.to_str().ok_or("not a Unicode path")?).map_err(e)?).map_err(e)?;
    let movable: Vec<u64> =
        s.map().ok_or("no map")?.objects().iter().filter(|ob| matches!(ob.payload(), Payload::Instance { .. })).map(|ob| ob.id().raw()).collect();
    if let Err(why) = attached {
        // Said, with whether the map can be saved at all without its recovery folder.
        let alone = s.save_to(&target, &stamp).map_err(|e| format!("{e:?}")).err().unwrap_or_else(|| "it can".to_owned());
        std::fs::remove_dir_all(&root).map_err(|e| e.to_string())?;
        return Err(format!("not attached: {why:?}; saved without a recovery folder: {alone}"));
    }
    let mut rng = Rng(seed ^ 0x5A7E);
    for n in 0..o.build_warm + o.build_timed {
        let id = movable.get((rng.next() % movable.len().max(1) as u64) as usize).copied().ok_or("no symbol")?;
        call(r, &mut s, "object.transform", json!({ "ids": [id], "move_by": [1, 0] }))?;
        let (t, off) = if o.save == 2 {
            let start = Instant::now();
            let saved = s.save_to(&target, &stamp).map_err(|e| format!("save: {e:?}"))?;
            let t = start.elapsed();
            if !saved.notices.is_empty() {
                return Err(format!("the save said: {:?}", saved.notices));
            }
            (t, Duration::ZERO)
        } else {
            // On the frame: the snapshot and the thread's start.
            let start = Instant::now();
            let snapshot = s.save_snapshot().map_err(|e| format!("snapshot: {e:?}"))?;
            let thread_target = UserAuthority.replace_target(&PathRequest::new(path.to_str().ok_or("not a Unicode path")?).map_err(e)?).map_err(e)?;
            let thread_stamp = stamp.clone();
            let thread = std::thread::spawn(move || {
                let began = Instant::now();
                let written = snapshot.write(&thread_target, &thread_stamp);
                (written, began.elapsed())
            });
            let before = start.elapsed();
            // Off the frame: the bundle, the durable write, the folder's sync.
            let (written, off) = thread.join().map_err(|_| "the write's thread panicked")?;
            let written = written.map_err(|e| format!("write: {e:?}"))?;
            // On the frame again: the mark, once the file is durable.
            let start = Instant::now();
            let saved = s.mark_saved(written).map_err(|e| format!("mark: {e:?}"))?;
            let after = start.elapsed();
            if !saved.notices.is_empty() {
                return Err(format!("the save said: {:?}", saved.notices));
            }
            (before + after, off)
        };
        if n >= o.build_warm {
            all.push(t);
            worker.push(off);
        }
    }
    let size = std::fs::metadata(&path).map_err(|e| e.to_string())?.len();
    drop(s);
    std::fs::remove_dir_all(&root).map_err(|e| e.to_string())?;
    Ok(size)
}

fn main() -> ExitCode {
    let o = match options() {
        Ok(o) => o,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::FAILURE;
        }
    };
    let r = match fantasymapcraft_tools::registry() {
        Ok(r) => r,
        Err(e) => {
            eprintln!("{e:?}");
            return ExitCode::FAILURE;
        }
    };
    println!(
        "{}",
        if o.save == 1 {
            "# R5 V3c2: a save's frame block, the write on a worker\n"
        } else if o.save == 2 {
            "# R5 V3c: a save on the frame\n"
        } else if o.within {
            "# R5 V2b2: containment\n"
        } else {
            "# R5 V2b1: the hit index\n"
        }
    );
    print!("{}", protocol::machine(o.commit.clone()));
    if o.save > 0 {
        println!(
            "- protocol: {} runs pooled, each on a fresh workload and data folder; per run, {} saves warm-up and {} timed, each after one untimed commit; nearest-rank percentiles; seed {:#x}\n",
            o.runs, o.build_warm, o.build_timed, o.seed
        );
        println!(
            "| Coast vertices | symbols | file MiB | samples | frame p50 ms | frame p95 ms | frame max ms | worker p50 ms | worker p95 ms |\n|---|---|---|---|---|---|---|---|---|"
        );
        for &vertices in &o.coasts {
            let (mut all, mut worker) = (Vec::new(), Vec::new());
            let mut size = 0;
            for run_no in 0..o.runs {
                match save_run(&r, &o, vertices, o.seed.wrapping_add(run_no as u64), &mut all, &mut worker) {
                    Ok(s) => size = s,
                    Err(e) => {
                        println!("| {vertices} | {} | — | 0 | not measured: {e} | | |", o.instances);
                        break;
                    }
                }
            }
            if all.is_empty() {
                continue;
            }
            let n = all.len();
            let (p50, p95, max) = (percentile(&mut all, 50.0), percentile(&mut all, 95.0), percentile(&mut all, 100.0));
            let (w50, w95) = (percentile(&mut worker, 50.0), percentile(&mut worker, 95.0));
            println!(
                "| {vertices} | {} | {:.1} | {n} | {} | {} | {} | {} | {} |",
                o.instances,
                size as f64 / f64::from(1 << 20),
                ms(p50),
                ms(p95),
                ms(max),
                ms(w50),
                ms(w95)
            );
        }
        return ExitCode::SUCCESS;
    }
    if o.within {
        println!(
            "- protocol: {} runs pooled, each on a fresh workload; per run, the lasso round the symbols {} warm-up and {} timed, the other lassos {} warm-up and {} timed, each on an index built once; nearest-rank percentiles; seed {:#x}\n",
            o.runs, o.warm, o.timed, o.build_warm, o.build_timed, o.seed
        );
    } else {
        println!(
            "- protocol: {} runs pooled, each on a fresh workload; per run, picks {} warm-up and {} timed, builds {} warm-up and {} timed, {} warm-up commits then {} rounds of {COMMITS}; nearest-rank percentiles; seed {:#x}\n",
            o.runs, o.warm, o.timed, o.build_warm, o.build_timed, o.build_warm, o.rounds, o.seed
        );
    }
    for &vertices in o.coasts.iter().filter(|_| o.within) {
        let mut all = Contained::default();
        for run_no in 0..o.runs {
            if let Err(e) = within_run(&r, &o, vertices, o.seed.wrapping_add(run_no as u64), &mut all) {
                eprintln!("{vertices}: {e}");
                return ExitCode::FAILURE;
            }
        }
        within_report(&o, vertices, &mut all);
    }
    for &vertices in o.coasts.iter().filter(|_| !o.within) {
        let mut all = Samples::default();
        for run_no in 0..o.runs {
            if let Err(e) = run(&r, &o, vertices, o.seed.wrapping_add(run_no as u64), &mut all) {
                eprintln!("{vertices}: {e}");
                return ExitCode::FAILURE;
            }
        }
        let realms = if o.realms { REALMS.0 * REALMS.1 } else { 0 };
        println!("## Coast of {vertices} vertices, {} symbols, {} rivers, {} roads, {realms} realms\n", o.instances, o.rivers, o.roads);
        println!("| Measurement | samples | p50 ms | p95 ms | max ms |\n|---|---|---|---|---|");
        for (name, samples) in [
            ("a canvas tile's list (256 map units, `derive` alone), for comparison", &mut all.tile),
            ("cold build, 1920 × 1080 view", &mut all.view),
            ("cold build, whole map", &mut all.whole),
            ("pick on a built view index (4 map units)", &mut all.pick),
            ("commit (`object.transform`)", &mut all.commit),
            ("rebuild after the commit", &mut all.rebuild),
            ("pick after the rebuild", &mut all.repick),
            ("commit + rebuild + pick", &mut all.round),
        ] {
            let n = samples.len();
            let (p50, p95, max) = (percentile(samples, 50.0), percentile(samples, 95.0), percentile(samples, 100.0));
            println!("| {name} | {n} | {} | {} | {} |", ms(p50), ms(p95), ms(max));
        }
        println!(
            "\nThe view index holds {:.1} MiB (`HitIndex::bytes`, the largest seen); the timed picks found {} hits.\n",
            all.bytes as f64 / f64::from(1 << 20),
            all.hits
        );
        println!("The tile's list says: {}\n", if all.notices.is_empty() { "nothing".to_owned() } else { all.notices.join(" ") });
    }
    ExitCode::SUCCESS
}
