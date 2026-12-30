//! R5's budgets (the R5 plan's §5, BU1): a program, not a test (AGENTS rule 28). It makes the workload's World
//! map with the commands an agent has, works on it, and prints §5's protocol header and Markdown tables with a
//! verdict per budget.
//!
//! **The map**: 16,384 × 12,288 map units; land of `--coast` stored vertices (`testkit::land`'s generated tiles,
//! one polygon entry each) and 200 land strokes across it; 20,000 symbols by three `scatter.fill`s of three mixes;
//! 100 rivers and 50 routes; 40 realms, split from 8; 300 labels, 200 at points and 100 on curves; the paper at
//! its default. `--share` makes a smaller map of the same kind, to try the program.
//!
//! **The editing session**: `--edits` commands drawn in proportion to the map's content ([`Editor::next`]), each
//! timed, the scheduler then run until it rests (not timed: on the canvas it works beside the hand). Every step
//! must stay in History, its account within 512 MiB; undoing them all must give the map the session began with,
//! and redoing them the one it ended with. **The cap-pressure session**: a history cap of 64 MiB, then 300 land
//! strokes and 200 other edits: as many steps are announced dropped as left, by the names of the oldest in order,
//! and the steps kept are the newest, each by its command (steps of one name read the same in an announcement);
//! undoing what is kept (short of memory, undoing may drop more) gives the map at the step last dropped.
//!
//! Then SVG, PNG at 8,192 × 8,192 pixels (the map's middle: it is wider than tall), and
//! a PNG past the limit. Peak memory is the process's (`VmHWM`), reset where a part begins. Frames are not
//! measured here: `ui-egui`'s `canvas_budgets` does.
//!
//! **Where it departs from §5's protocol**: an edit's times are one session's, its first 20 left out (§5: three
//! runs of 200), refused commands counted apart; saving, opening and PNG are run three times after one left out;
//! and the 200 strokes are `testkit::land::window`'s, which cross this coast, not the conformance corpus's, which
//! are drawn for small scenes of their own. The report says so too.
//!
//! ```text
//! cargo run --release -p fantasymapcraft-testkit --example r5_budgets
//! cargo run --release -p fantasymapcraft-testkit --example r5_budgets -- --share 0.05 --edits 50
//! ```
//!
//! Options: `--share 1`, `--coast 256000` (before the strokes, which take some away; 250,000 must be left), `--edits 1000`, `--workers N`, `--seed 5`, `--parts session,cap,export`
//! (and `file`, by itself, under `CARGO_PROFILE_RELEASE_DEBUG_ASSERTIONS=true`: while the format is a draft, a release build refuses it), `--out target/r5-budgets` (where the exports are written), `--commit SHA`.
//! `--parts speed` measures admission and commitment of moving 1 and 100 hand-placed symbols,
//! on World maps with 1,000 and 10,000 symbols, without building the mixed workload. Run it three
//! times with `--profile release-checked` (optimised, without LTO) and `--workers 4`.
//! `--parts history` uses the same profile to measure deletion, undo, redo and diff checks of
//! frozen woods of exactly 1,000 and 5,000 trees among 10,000 symbols.
//! `--parts roads` measures a road moved beside 1 and 60 adapting woods, with hand-placed
//! padding keeping the total at exactly 10,000 symbols; it checks exact undo and redo bytes.
//! `--parts fixtures --out target/speed-fixtures` exports those exact own generated maps and
//! symbol selections for canvas_budgets' `--scenarios edits --fixtures target/speed-fixtures`.

#[path = "../../engine/tests/memory/protocol.rs"]
mod protocol;

#[path = "r5_budgets/fixtures.rs"]
mod fixtures;
#[path = "r5_budgets/roads.rs"]
mod roads;
#[path = "r5_budgets/speed.rs"]
mod speed;

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

use fantasymapcraft_base::io::{Authority as _, PathRequest};
use fantasymapcraft_base::{CommandId, Explain, Limits, MapId, Mu, ObjectId, Seed};
use fantasymapcraft_derive::{CancelToken, NoProgress};
use fantasymapcraft_doc::{Bookkeeping, CoreKind, Map, MapKind, MapMeta, ObjectContent, PaintedKind, Payload};
use fantasymapcraft_engine::{Authority, Caller, MemoryLimits, Outcome, Registry, Session, WorkBudget};
use fantasymapcraft_format::{BundleLimits, Stamp};
use fantasymapcraft_geom::{GridPoint, GridRect};
use fantasymapcraft_platform::authority::UserAuthority;
use fantasymapcraft_testkit::determinism::Threads;
use fantasymapcraft_testkit::kill::Rng;
use fantasymapcraft_testkit::land::{self, Fixture, LARGE, LandParams, Place, World};
use serde_json::{Value, json};

const MIB: f64 = 1024.0 * 1024.0;
/// The stored coast vertices §5's map must have.
const COAST: f64 = 250_000.0;
/// The first operations of a measurement, left out of its times.
const WARM_UP: usize = 20;
/// Half the map, in map units.
const HALF: [f64; 2] = [8192.0, 6144.0];

/// The next command of a session, given how many it has run; none when it has run out.
type NextEdit<'a> = dyn FnMut(&mut Editor, usize) -> Option<(&'static str, Value)> + 'a;

struct Args {
    share: f64,
    coast: usize,
    edits: usize,
    workers: usize,
    seed: u64,
    parts: BTreeSet<String>,
    out: PathBuf,
    commit: Option<String>,
}

fn args() -> Result<Args, String> {
    let mut a = Args {
        share: 1.0,
        coast: 256_000,
        edits: 1000,
        workers: std::thread::available_parallelism().map_or(4, |n| n.get().saturating_sub(1).clamp(1, 16)),
        seed: 5,
        parts: ["session", "cap", "export"].map(str::to_owned).into(),
        out: PathBuf::from("target/r5-budgets"),
        commit: None,
    };
    let mut it = std::env::args().skip(1);
    while let Some(flag) = it.next() {
        let v = it.next().ok_or_else(|| format!("{flag} needs a value"))?;
        let number = || v.parse::<usize>().ok().filter(|n| *n > 0).ok_or_else(|| format!("{flag}: a whole number above 0"));
        match flag.as_str() {
            "--share" => a.share = v.parse().ok().filter(|s| *s > 0.0 && *s <= 1.0).ok_or("--share: above 0, at most 1")?,
            "--coast" => a.coast = number()?,
            "--edits" => a.edits = number()?,
            "--workers" => a.workers = number()?,
            "--seed" => a.seed = number()? as u64,
            "--parts" => a.parts = v.split(',').map(str::to_owned).collect(),
            "--out" => a.out = v.into(),
            "--commit" => a.commit = Some(v),
            _ => return Err(format!("unknown option {flag}")),
        }
    }
    Ok(a)
}

fn say(e: &dyn Explain) -> String {
    e.message().english()
}

/// The process's peak resident memory since [`reset_peak`], in bytes (Linux).
fn peak() -> f64 {
    let status = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
    let kb = status.lines().find_map(|l| l.strip_prefix("VmHWM:")).and_then(|l| l.trim().strip_suffix(" kB")?.parse::<f64>().ok());
    kb.map_or(f64::NAN, |kb| kb * 1024.0)
}

/// Starts the peak again from what is resident now.
fn reset_peak() -> Result<(), String> {
    std::fs::write("/proc/self/clear_refs", "5").map_err(|e| format!("the peak could not be reset: {e}"))
}

fn pct(v: &[f64], p: f64) -> f64 {
    let mut v = v.to_vec();
    v.sort_by(f64::total_cmp);
    let i = ((p * v.len() as f64).ceil() as usize).clamp(1, v.len().max(1)) - 1;
    v.get(i).copied().unwrap_or(f64::NAN)
}

/// A session and what its commands need, and their times.
struct Host {
    s: Session,
    registry: Registry,
    authority: Authority,
    threads: Threads,
    /// Milliseconds of each command that was done, by its id, and of all of them in order.
    times: BTreeMap<String, Vec<f64>>,
    all: Vec<f64>,
    /// Milliseconds of those refused.
    refused: Vec<f64>,
}

impl Host {
    fn new(map: Map, workers: usize) -> Result<Host, String> {
        let look = fantasymapcraft_tools::packs::host_look(MapKind::World).map_err(|e| say(&e))?;
        let packs = fantasymapcraft_tools::packs::host_packs().map_err(|e| say(&e))?;
        let s = Session::with_map(map, Some(look)).map_err(|e| format!("{e:?}"))?.with_packs(packs).with_fonts(fantasymapcraft_tools::host_fonts());
        let registry = fantasymapcraft_tools::registry().map_err(|e| format!("{e:?}"))?;
        // The person at this machine runs it: the exports go where they said.
        let authority = Authority::with_files(Caller::Ui, Arc::new(UserAuthority));
        Ok(Host { s, registry, authority, threads: Threads::new(workers), times: BTreeMap::new(), all: Vec::new(), refused: Vec::new() })
    }

    /// One command, timed; a refusal is an answer.
    fn run(&mut self, tool: &str, args: Value) -> Result<Outcome, String> {
        let start = Instant::now();
        let out = self.registry.invoke(&mut self.s, tool, args, &self.authority, &CancelToken::new(), &NoProgress);
        let ms = start.elapsed().as_secs_f64() * 1000.0;
        if out.is_ok() {
            self.times.entry(tool.to_owned()).or_default().push(ms);
            self.all.push(ms);
        } else {
            self.refused.push(ms);
        }
        out.map_err(|e| format!("{tool}: {}", say(&e)))
    }

    /// The scheduler, until it rests.
    fn rest(&mut self) -> Result<(), String> {
        loop {
            let r = self.s.work(&self.threads, WorkBudget { max_jobs: 8, backlog: 1024 }).map_err(|e| say(&e))?;
            if r.backlog == 0 && r.ran == [0, 0, 0] {
                return Ok(());
            }
        }
    }

    fn map(&self) -> Result<&Map, String> {
        self.s.map().ok_or_else(|| "no map".into())
    }

    fn hash(&self) -> Result<String, String> {
        Ok(self.map()?.semantic_hash().to_string())
    }
}

fn unit(rng: &mut Rng) -> f64 {
    (rng.next_u64() >> 11) as f64 / (1u64 << 53) as f64
}

fn between(rng: &mut Rng, lo: f64, hi: f64) -> f64 {
    lo + unit(rng) * (hi - lo)
}

fn object(out: &Outcome) -> Result<u64, String> {
    out.value["ids"]["object"].as_u64().ok_or_else(|| format!("no object in {}", out.value))
}

/// The map's land by itself, and the tiles it was made from.
fn coast(a: &Args) -> Result<(Map, u64, World), String> {
    let mut bk = Bookkeeping::default();
    let q = |mu: f64| (mu * fantasymapcraft_base::QUANTA_PER_MU as f64) as i64;
    let half = GridPoint::new(q(HALF[0]), q(HALF[1]));
    let meta = MapMeta {
        id: MapId::from_bytes([5; 16]),
        kind: MapKind::World,
        title: "Budgets".into(),
        extent: GridRect::new(GridPoint::new(-half.x, -half.y), half),
        seed: Seed(a.seed),
        grid: None,
        min_feature_mu: 0.5,
        limits: Limits::default(),
    };
    let map = Map::new(meta, &mut bk).map_err(|e| say(&e))?;
    // The large World's tiles at half their size, eight across and as many down as the coast needs.
    let tile = LandParams { width: Mu(2000.0), height: Mu(1400.0), ..LARGE.tile };
    let limits = Limits::default();
    let coast = (a.coast as f64 * a.share) as usize;
    let mut world = Fixture { tile, pitch_mu: 2048.0, columns: 8, ..LARGE }.world(coast, &limits)?;
    // From the first tile's corner to the map's.
    let least = world.tiles.iter().map(|t| t.origin).fold(GridPoint::new(i64::MAX, i64::MAX), |m, o| GridPoint::new(m.x.min(o.x), m.y.min(o.y)));
    let by = GridPoint::new(-half.x - least.x, -half.y - least.y);
    for t in &mut world.tiles {
        t.origin = GridPoint::new(t.origin.x + by.x, t.origin.y + by.y);
        t.land = t.land.clone().moved(by, &limits).map_err(|e| say(&e))?;
    }
    let painted = world.painted(&mut bk, &limits, Mu(0.5))?;
    let content = ObjectContent::new("Land", Payload::Painted { kind: PaintedKind::Region, painted });
    let (map, id) = map.with_new_object(CoreKind::WorldLand, None, content, &mut bk).map_err(|e| say(&e))?;
    Ok((map, id.raw(), world))
}

/// A stroke of `land::window`'s workload as `brush.stroke` takes it.
fn stroke(land: u64, s: &land::Stroke) -> Value {
    let samples: Vec<Value> = s.gesture.samples.iter().map(|p| json!({ "t_ms": p.t_ms, "x": p.x, "y": p.y, "scale": p.scale })).collect();
    let mode = if s.gesture.mode == fantasymapcraft_brush_model::Mode::Add { "add" } else { "remove" };
    json!({ "target": land, "brush": { "id": "land-rocky", "version": 1 }, "mode": mode, "input": { "device": "mouse", "samples": samples } })
}

/// What the session can edit, and the draws.
struct Editor {
    rng: Rng,
    land: u64,
    strokes: VecDeque<land::Stroke>,
    rivers: Vec<u64>,
    routes: Vec<u64>,
    realms: Vec<u64>,
    labels: Vec<u64>,
    fills: Vec<u64>,
    symbols: Vec<u64>,
}

impl Editor {
    fn pick(rng: &mut Rng, from: &[u64]) -> Option<u64> {
        from.get(usize::try_from(rng.below(from.len().max(1) as u64)).ok()?).copied()
    }

    fn point(&mut self) -> [f64; 2] {
        [between(&mut self.rng, -0.9, 0.9) * HALF[0], between(&mut self.rng, -0.9, 0.9) * HALF[1]]
    }

    /// A path of `n` points from a random place, some `step` map units apart.
    fn path(&mut self, n: usize, step: f64) -> Vec<[f64; 2]> {
        let (mut at, right) = (self.point(), unit(&mut self.rng) < 0.5);
        (0..n)
            .map(|_| {
                let here = at;
                at[0] += if right { step } else { -step } * between(&mut self.rng, 0.6, 1.0);
                at[1] += step * between(&mut self.rng, -0.6, 0.6);
                [here[0].clamp(-HALF[0], HALF[0]), here[1].clamp(-HALF[1], HALF[1])]
            })
            .collect()
    }

    /// An edit: a land stroke (30 %), a symbol placed, moved, turned or deleted (35 %), a label worded, moved or
    /// restyled (15 %), a river or a road drawn on or reseeded (12 %), a realm recut (4 %), a fill thinned (4 %).
    fn next(&mut self) -> Option<(&'static str, Value)> {
        let (p, kind) = (self.rng.below(100), self.rng.below(4));
        let (x, y) = (between(&mut self.rng, -40.0, 40.0), between(&mut self.rng, -40.0, 40.0));
        let near = self.point();
        let seed = self.rng.below(1 << 30);
        let rng = &mut self.rng;
        Some(match p {
            0..30 => ("brush.stroke", stroke(self.land, &self.strokes.pop_front()?)),
            30..65 => match kind {
                0 => ("symbol.place", json!({ "slot": "tree.conifer", "x": near[0], "y": near[1], "seed": seed })),
                1 => ("object.move", json!({ "ids": [Self::pick(rng, &self.symbols)?], "offset": [x, y] })),
                2 => ("object.transform", json!({ "ids": [Self::pick(rng, &self.symbols)?], "scale_by": 1.0 + x / 200.0, "flip": "toggle" })),
                _ => {
                    let i = usize::try_from(rng.below(self.symbols.len() as u64)).ok()?;
                    ("object.delete", json!({ "ids": [self.symbols.swap_remove(i)] }))
                }
            },
            65..80 => {
                let id = Self::pick(rng, &self.labels)?;
                match kind {
                    0 | 1 => ("label.edit", json!({ "id": id, "text": format!("Name {seed}") })),
                    2 => ("object.move", json!({ "ids": [id], "offset": [x, y] })),
                    _ => ("label.restyle", json!({ "id": id, "style": if seed.is_multiple_of(2) { "names.small" } else { "names.default" } })),
                }
            }
            80..92 => match kind {
                0 | 1 => ("river.edit", json!({ "id": Self::pick(rng, &self.rivers)?, "preset": { "amplitude": between(rng, 5.0, 40.0) } })),
                2 => ("river.reseed", json!({ "ids": [Self::pick(rng, &self.rivers)?], "seed": seed })),
                _ => ("object.move", json!({ "ids": [Self::pick(rng, &self.routes)?], "offset": [x, y] })),
            },
            92..96 => ("object.move", json!({ "ids": [Self::pick(rng, &self.realms)?], "offset": [x, y] })),
            _ => ("scatter.update", json!({ "fill": Self::pick(rng, &self.fills)?, "density": between(rng, 0.9, 1.0) })),
        })
    }
}

/// The workload's map, in a host whose history is its making, and what may be edited.
fn workload(a: &Args) -> Result<(Host, Editor), String> {
    eprintln!("making the coast");
    let (map, land, world) = coast(a)?;
    let mut h = Host::new(map, a.workers)?;
    let of = |n: usize| ((n as f64 * a.share).ceil() as usize).max(1);
    let strokes = land::window(&world, Place::Anywhere, of(200) + a.edits + 600, a.seed);
    let mut ed = Editor {
        rng: Rng(a.seed),
        land,
        strokes: strokes.into(),
        rivers: Vec::new(),
        routes: Vec::new(),
        realms: Vec::new(),
        labels: Vec::new(),
        fills: Vec::new(),
        symbols: Vec::new(),
    };
    eprintln!("strokes");
    for _ in 0..of(200) {
        let s = ed.strokes.pop_front().ok_or("too few strokes could be drawn")?;
        h.run("brush.stroke", stroke(land, &s))?;
    }
    eprintln!("lines");
    for i in 0..of(100) {
        let steps = ed.path(6, 220.0);
        ed.rivers.push(object(&h.run("river.draw", json!({ "name": format!("River {i}"), "steps": steps, "seed": i }))?)?);
    }
    for i in 0..of(50) {
        let (steps, class) = (ed.path(6, 300.0), if i % 3 == 0 { "trail" } else { "road" });
        ed.routes.push(object(&h.run("route.draw", json!({ "class": class, "name": format!("Way {i}"), "steps": steps }))?)?);
    }
    eprintln!("realms");
    let wide = HALF[0] / 4.0;
    for i in 0..8 {
        let (left, top) = (-HALF[0] + (i % 4) as f64 * 2.0 * wide, if i < 4 { -HALF[1] } else { 0.0 });
        let ring = [[left, top], [left + 2.0 * wide, top], [left + 2.0 * wide, top + HALF[1]], [left, top + HALF[1]]];
        let colour = format!("realm_{}", i + 1);
        let id = object(&h.run("realm.draw", json!({ "name": format!("Realm {i}"), "colour": colour, "rings": [ring] }))?)?;
        ed.realms.push(id);
        // Cut from the right, so the larger part, which keeps the realm, is the one cut next.
        for cut in 1..of(5) {
            let x = left + 2.0 * wide * (1.0 - 0.18 * cut as f64);
            let line = [[x, top], [x + 60.0, top + HALF[1] * 0.4], [x - 60.0, top + HALF[1] * 0.7], [x, top + HALF[1]]];
            let out = h.run("realm.split", json!({ "id": id, "cut": line, "name": format!("March {i}.{cut}") }))?;
            ed.realms.push(object(&out)?);
        }
    }
    eprintln!("symbols");
    let mixes = [
        json!([{ "slot": "tree.conifer", "weight": 3 }, { "slot": "tree.broadleaf" }]),
        json!([{ "slot": "tree.broadleaf", "weight": 2 }, { "slot": "terrain.hill" }]),
        json!([{ "slot": "terrain.mountain" }, { "slot": "terrain.hill" }]),
    ];
    let wanted = 20_000.0 * a.share / 3.0;
    // Three bands across the land.
    let bounds = world.tiles.iter().filter_map(|t| t.land.bounds()).reduce(GridRect::union).ok_or("no land")?;
    let mu = |p: GridPoint| [p.x, p.y].map(|v| v as f64 / fantasymapcraft_base::QUANTA_PER_MU as f64);
    let (low, high) = (mu(bounds.min()), mu(bounds.max()));
    for (i, mix) in mixes.iter().enumerate() {
        let down = (high[1] - low[1]) / 3.0;
        let (top, bottom) = (low[1] + i as f64 * down, low[1] + (i + 1) as f64 * down);
        let area = [[[low[0], top], [high[0], top], [high[0], bottom], [low[0], bottom]]];
        // The spacing that gives the symbols wanted, found by previews.
        let mut spacing = 4.0;
        let mut fill = json!({ "name": format!("Fill {i}"), "polygon": area, "mix": mix, "seed": i, "flip": true, "keep_on_land": true });
        for _ in 0..10 {
            fill["spacing"] = spacing.into();
            let seen = h.run("scatter.preview", json!({ "fill": fill }));
            let placed = seen.as_ref().ok().and_then(|o| o.value["placed"].as_u64().or(o.value["counts"]["placed"].as_u64()));
            match placed {
                Some(n) if (n as f64 - wanted).abs() < wanted * 0.03 => break,
                Some(n) => spacing *= (n.max(1) as f64 / wanted).sqrt(),
                None => {
                    if let Ok(o) = &seen {
                        return Err(format!("no count in {}", o.value));
                    }
                    spacing *= 1.5;
                }
            }
        }
        ed.fills.push(object(&h.run("scatter.fill", fill)?)?);
    }
    eprintln!("names");
    for i in 0..of(200) {
        let at = ed.point();
        let style = if i % 4 == 0 { "names.default" } else { "names.small" };
        ed.labels.push(object(&h.run("label.add", json!({ "text": format!("Place {i}"), "style": style, "anchor": { "point": at } }))?)?);
    }
    for i in 0..of(100) {
        let curve = ed.path(4, 200.0);
        let args = json!({ "text": format!("The Long Reach {i}"), "style": "names.region", "anchor": { "curve": curve } });
        ed.labels.push(object(&h.run("label.add", args)?)?);
    }
    ed.symbols = of_kind(h.map()?, |p| matches!(p, Payload::Instance { .. }));
    Ok((h, ed))
}

fn of_kind(map: &Map, is: impl Fn(&Payload) -> bool) -> Vec<u64> {
    CoreKind::ALL
        .iter()
        .filter_map(|k| map.layer(*k))
        .flat_map(|l| l.nodes.iter())
        .flat_map(|n| n.objects().to_vec())
        .filter(|id: &ObjectId| map.object(*id).is_some_and(|o| is(o.payload())))
        .map(ObjectId::raw)
        .collect()
}

/// What one session of edits showed.
#[derive(Default)]
struct Seen {
    /// Edits done and edits refused, with the first refusal.
    done: usize,
    refused: Vec<String>,
    /// The most History held by the ledger, in bytes, and everything the session held.
    history: u64,
    held: u64,
    unknown: usize,
    dropped: usize,
    /// Milliseconds of the edits done, in order.
    ms: Vec<f64>,
    /// Steps kept at the end, and how many of them were undone and redone.
    kept: usize,
    undone: usize,
    redone: usize,
    /// What is wrong, in words.
    faults: Vec<String>,
}

/// The steps History should hold, oldest first: each step's command and name, and the map's hash before it.
type Model = VecDeque<(CommandId, String, String)>;

impl Seen {
    /// Takes the steps `out` announces dropped out of `model`, of whose steps the last `undone` are undone: the oldest
    /// that can be undone goes first, then the furthest to redo.
    fn drop_announced(&mut self, out: &Outcome, model: &mut Model, undone: usize) {
        for n in out.notices.iter().map(|n| n.english()).filter(|n| n.starts_with("Dropped the oldest step")) {
            self.dropped += 1;
            let step = if model.len() > undone { model.pop_front() } else { model.pop_back() };
            match step {
                Some((_, name, _)) if n.contains(&name) => {}
                Some((_, name, _)) => self.faults.push(format!("the oldest step was {name}, the announcement said: {n}")),
                None => self.faults.push(format!("announced with no step left: {n}")),
            }
        }
    }

    /// Whether the session ran to its end: every edit asked for, every step kept undone and redone.
    fn whole(&self, edits: usize) -> bool {
        self.done == edits && self.kept > 0 && self.undone == self.kept && self.redone == self.kept
    }
}

/// `edits` commands on `h`'s map; with `hashes`, the map's hash is kept at every step, so what is undone can be
/// told after steps were dropped.
fn edit(h: &mut Host, ed: &mut Editor, edits: usize, next: &mut NextEdit<'_>, hashes: bool) -> Result<Seen, String> {
    let mut seen = Seen::default();
    let mut model = Model::new();
    let start = h.hash()?;
    let mut before = start.clone();
    let began = h.s.history().undo_steps().count();
    if began != 0 {
        return Err("the session did not begin with an empty History".into());
    }
    while seen.done < edits {
        let (tool, args) = next(ed, seen.done).ok_or("nothing left to edit")?;
        let out = match h.run(tool, args) {
            Ok(out) => out,
            Err(e) => {
                seen.refused.push(e);
                if seen.refused.len() > edits {
                    return Err(format!("more refusals than edits: {}", seen.refused[0]));
                }
                continue;
            }
        };
        seen.done += 1;
        seen.ms.extend(h.all.last());
        h.rest()?;
        if tool == "symbol.place" {
            ed.symbols.push(object(&out)?);
        }
        let (command, name) = h.s.history().undo_steps().next_back().map(|s| (s.command, s.name.to_owned())).ok_or("an edit left no step")?;
        model.push_back((command, name, std::mem::take(&mut before)));
        if hashes {
            before = h.hash()?;
        }
        seen.drop_announced(&out, &mut model, 0);
        if !h.s.history().undo_steps().map(|s| s.command).eq(model.iter().map(|m| m.0)) {
            let kept = h.s.history().undo_steps().count();
            seen.faults.push(format!("after edit {}, {tool}: {kept} steps kept are not the {} the announcements leave", seen.done, model.len()));
            return Ok(seen);
        }
        let report = h.s.measure_memory();
        let accounts = h.s.memory();
        seen.unknown += usize::from(!h.s.memory_known());
        seen.faults.extend(report.notices().iter().map(|n| n.english()));
        (seen.history, seen.held) = (seen.history.max(accounts.history), seen.held.max(accounts.held()));
        if accounts.history > h.s.memory_limits().history_cap {
            seen.faults.push(format!("after edit {}, History holds {:.0} MiB, past its cap", seen.done, accounts.history as f64 / MIB));
        }
        if seen.done % 100 == 0 {
            eprintln!("  {} edits, history {:.0} MiB, peak {:.0} MiB", seen.done, accounts.history as f64 / MIB, peak() / MIB);
        }
    }
    let end = h.hash()?;
    // Undoing moves what History holds, so short of memory it may drop more steps, announced as ever: what is then
    // kept is undone.
    while seen.undone < model.len() {
        let out = h.run("history.undo", json!({}))?;
        seen.undone += 1;
        seen.drop_announced(&out, &mut model, seen.undone);
    }
    seen.kept = model.len();
    let oldest = if hashes { model.front().map_or(end.clone(), |(_, _, b)| b.clone()) } else { start };
    if h.hash()? != oldest {
        seen.faults.push("undoing every step kept did not give back the map before the oldest".into());
    }
    if h.run("history.undo", json!({})).is_ok() {
        seen.faults.push("one more step could be undone".into());
    }
    while h.s.history().redo_steps().next().is_some() {
        let left = h.s.history().redo_steps().count();
        let out = h.run("history.redo", json!({}))?;
        seen.redone += 1;
        seen.drop_announced(&out, &mut model, left - 1);
    }
    if h.hash()? != end {
        seen.faults.push("redoing every step did not give back the last map".into());
    }
    Ok(seen)
}

/// The most milliseconds saving `map` at `path` took, and opening it, of three after one left out; what is opened
/// must be what was saved.
fn save_and_open(map: &Map, path: &str) -> Result<(f64, f64), String> {
    let mut s = Session::with_map(map.clone(), None).map_err(|e| format!("{e:?}"))?;
    let stamp = Stamp::new("r5-budgets", 0, 0).map_err(|e| say(&e))?;
    let request = PathRequest::new(path).map_err(|e| format!("{e:?}"))?;
    let (mut save, mut open) = (Vec::new(), Vec::new());
    for _ in 0..4 {
        let start = Instant::now();
        let target = UserAuthority.replace_target(&request).map_err(|e| format!("{e:?}"))?;
        s.save_to(&target, &stamp).map_err(|e| say(&e))?;
        save.push(start.elapsed().as_secs_f64() * 1000.0);
        let start = Instant::now();
        let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
        let opened = Session::from_bundle(&bytes, None, &BundleLimits::default()).map_err(|e| say(&e))?;
        open.push(start.elapsed().as_secs_f64() * 1000.0);
        if opened.map().map(Map::semantic_hash) != Some(map.semantic_hash()) {
            return Err("the map opened is not the one saved".into());
        }
    }
    Ok((pct(&save[1..], 1.0), pct(&open[1..], 1.0)))
}

fn verdict(pass: bool) -> &'static str {
    if pass { "pass" } else { "**miss**" }
}

fn times(h: &Host) -> String {
    let mut t = String::from("| Command | Runs | p50 ms | p95 ms | Most ms |\n|---|---|---|---|---|\n");
    for (tool, v) in &h.times {
        t += &format!("| {tool} | {} | {:.1} | {:.1} | {:.1} |\n", v.len(), pct(v, 0.5), pct(v, 0.95), pct(v, 1.0));
    }
    t
}

fn report_session(title: &str, h: &Host, seen: &Seen) {
    println!("\n## {title}\n");
    println!(
        "{} edits, {} refused (most {:.1} ms); {} steps kept, {} undone, {} redone; History at most {:.0} MiB; everything held at most {:.0} MiB; {} steps dropped; {} measurements incomplete.\n",
        seen.done,
        seen.refused.len(),
        h.refused.iter().copied().fold(0.0, f64::max),
        seen.kept,
        seen.undone,
        seen.redone,
        seen.history as f64 / MIB,
        seen.held as f64 / MIB,
        seen.dropped,
        seen.unknown
    );
    for f in seen.faults.iter().take(10) {
        println!("- Fault: {f}");
    }
    let refusals: BTreeSet<&String> = seen.refused.iter().collect();
    for r in refusals.iter().take(10) {
        println!("- Refused: {r}");
    }
    println!("\n{}", times(h));
}

fn main() -> Result<(), String> {
    let a = args()?;
    println!("# R5 budgets\n\n{}- seed {}, share {}, {} workers\n", protocol::machine(a.commit.clone()), a.seed, a.share, a.workers);
    if a.parts.contains("fixtures") {
        return fixtures::write(&a);
    }
    if a.parts.contains("roads") {
        return roads::measure(&a);
    }
    if a.parts.contains("speed") || a.parts.contains("history") {
        return speed::measure(&a);
    }
    let started = Instant::now();
    let (mut made, mut ed) = workload(&a)?;
    made.rest()?;
    let map = made.map()?.clone();
    let coast = of_kind(&map, |p| matches!(p, Payload::Painted { .. }))
        .iter()
        .filter_map(|id| map.object(ObjectId::from_raw(*id)?))
        .map(|o| if let Payload::Painted { painted, .. } = o.payload() { painted.outline.vertex_count() } else { 0 })
        .sum::<usize>();
    println!(
        "## The map\n\n{coast} coast vertices, {} symbols, {} lines, {} realms, {} labels; made in {:.0} s; peak {:.0} MiB.\n\n{}",
        ed.symbols.len(),
        ed.rivers.len() + ed.routes.len(),
        ed.realms.len(),
        ed.labels.len(),
        started.elapsed().as_secs_f64(),
        peak() / MIB,
        times(&made)
    );
    drop(made);
    println!(
        "Departures from the plan's protocol: an edit's times are one session's without its first {WARM_UP}; saving, opening and PNG are run three times after one left out; the strokes are `land::window`'s, not the conformance corpus's."
    );
    let mut rows: Vec<(String, String, bool)> = Vec::new();
    rows.push(("The map has the coast asked for".into(), format!("{coast} of {:.0} vertices", COAST * a.share), coast as f64 >= COAST * a.share));
    if a.parts.contains("session") {
        eprintln!("the editing session");
        let mut h = Host::new(map.clone(), a.workers)?;
        reset_peak()?;
        let seen = edit(&mut h, &mut ed, a.edits, &mut |ed, _| ed.next(), false)?;
        report_session("The editing session", &h, &seen);
        let peak = peak();
        let whole = seen.whole(a.edits);
        rows.push(("Working memory ≤ 2 GiB through the session (blocking)".into(), format!("{:.0} MiB peak", peak / MIB), whole && peak <= 2048.0 * MIB));
        rows.push((
            "Full history: ≤ 512 MiB, nothing dropped, undo and redo exact (blocking)".into(),
            format!(
                "{:.0} MiB, {} dropped, {} undone and {} redone, {} faults",
                seen.history as f64 / MIB,
                seen.dropped,
                seen.undone,
                seen.redone,
                seen.faults.len()
            ),
            whole && seen.kept == a.edits && seen.history <= 512 << 20 && seen.dropped == 0 && seen.faults.is_empty() && seen.unknown == 0,
        ));
        let edits = seen.ms.get(WARM_UP..).unwrap_or(&[]);
        let (p50, p95, most) = (pct(edits, 0.5), pct(edits, 0.95), pct(edits, 1.0));
        rows.push((
            "An edit: p50 ≤ 100 ms, at most 250 ms (recorded)".into(),
            format!("p50 {p50:.0} ms, p95 {p95:.0} ms, most {most:.0} ms over {} edits", edits.len()),
            p50 <= 100.0 && most <= 250.0,
        ));
    }
    if a.parts.contains("cap") {
        eprintln!("the cap-pressure session");
        let mut h = Host::new(map.clone(), a.workers)?;
        let cap = ((64 << 20) as f64 * a.share.max(0.05)) as u64;
        h.s.set_memory_limits(MemoryLimits { history_cap: cap, ..h.s.memory_limits() }).map_err(|e| say(&e))?;
        // The edited map's symbols may be gone from this one.
        ed.symbols = of_kind(&map, |p| matches!(p, Payload::Instance { .. }));
        let strokes = a.edits * 3 / 10;
        let mut next = |ed: &mut Editor, done: usize| {
            if done < strokes {
                return Some(("brush.stroke", stroke(ed.land, &ed.strokes.pop_front()?)));
            }
            loop {
                let edit = ed.next()?;
                if edit.0 != "brush.stroke" {
                    return Some(edit);
                }
            }
        };
        let seen = edit(&mut h, &mut ed, a.edits / 2, &mut next, true)?;
        report_session(&format!("The cap-pressure session ({:.0} MiB)", cap as f64 / MIB), &h, &seen);
        rows.push((
            "Cap pressure: each dropped step announced, the newest kept, undo exact at what is kept (blocking)".into(),
            format!(
                "{:.0} MiB, {} dropped, {} undone and {} redone, {} faults",
                seen.history as f64 / MIB,
                seen.dropped,
                seen.undone,
                seen.redone,
                seen.faults.len()
            ),
            seen.whole(a.edits / 2) && seen.dropped > 0 && seen.faults.is_empty(),
        ));
    }
    std::fs::create_dir_all(&a.out).map_err(|e| e.to_string())?;
    let out = std::path::absolute(&a.out).map_err(|e| e.to_string())?;
    let path = |n: &str| out.join(n).to_string_lossy().into_owned();
    if a.parts.contains("file") {
        eprintln!("saving and opening");
        if !fantasymapcraft_format::bundle::SAVES {
            return Err("--parts file needs CARGO_PROFILE_RELEASE_DEBUG_ASSERTIONS=true: a draft format is refused in a release build".into());
        }
        let (save, open) = save_and_open(&map, &path("workload.fmap"))?;
        rows.push(("Saving ≤ 2 s (recorded)".into(), format!("most {save:.0} ms of three"), save <= 2000.0));
        rows.push(("Opening ≤ 2 s (recorded)".into(), format!("most {open:.0} ms of three"), open <= 2000.0));
    }
    if a.parts.contains("export") {
        eprintln!("exports");
        let placed = of_kind(&map, |p| matches!(p, Payload::Instance { .. })).len();
        let mut h = Host::new(map, a.workers)?;
        h.rest()?;
        reset_peak()?;
        let svg = path("workload.svg");
        let made = h.run("export.svg", json!({ "out": svg }))?;
        let said: Vec<String> = made.notices.iter().map(|n| n.english()).collect();
        let text = std::fs::read_to_string(&svg).map_err(|e| e.to_string())?;
        // Each definition's drawing without its id: two alike are one symbol defined twice. Each symbol placed is a
        // use of one.
        let drawings: Vec<&str> = text.split("<symbol id=\"").skip(1).filter_map(|t| t.split_once('>')?.1.split("</symbol>").next()).collect();
        let distinct = drawings.iter().collect::<BTreeSet<_>>().len();
        let uses = text.matches("<use xlink:href=\"#sym").count();
        let size = text.len() as f64 / 1e6;
        rows.push((
            "SVG ≤ 50 MB, each symbol defined once (blocking)".into(),
            format!("{size:.1} MB, {} definitions, {distinct} distinct, {uses} uses for {placed} symbols placed", drawings.len()),
            size <= 50.0 && distinct == drawings.len() && uses >= placed,
        ));
        let square = json!({ "x0": -HALF[1], "y0": -HALF[1], "x1": HALF[1], "y1": HALF[1] });
        for _ in 0..4 {
            let out = h.run("export.png", json!({ "out": path("workload.png"), "width": 8192, "area": square }))?;
            if [&out.value["width"], &out.value["height"]] != [8192, 8192] {
                return Err(format!("the picture is not 8,192 × 8,192: {}", out.value));
            }
        }
        let png = pct(h.times["export.png"].get(1..).unwrap_or(&[]), 1.0) / 1000.0;
        rows.push(("PNG at 8,192 × 8,192 px ≤ 15 s (recorded)".into(), format!("most {png:.1} s of three"), png <= 15.0));
        let refused = h.run("export.png", json!({ "out": path("too-large.png"), "width": 16_385 }));
        rows.push(("A PNG past 16,384 px is refused (blocking)".into(), refused.as_ref().err().cloned().unwrap_or("it was made".into()), refused.is_err()));
        println!(
            "\n## Exports\n\n{}\nPeak after them: {:.0} MiB. The SVG's export said: {}.",
            times(&h),
            peak() / MIB,
            if said.is_empty() { "nothing".into() } else { said.join("; ") }
        );
    }
    println!("\n## Verdicts\n\n| Budget | Measured | Verdict |\n|---|---|---|");
    for (budget, measured, pass) in rows {
        println!("| {budget} | {measured} | {} |", verdict(pass));
    }
    Ok(())
}
