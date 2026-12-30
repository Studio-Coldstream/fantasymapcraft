//! R6's street-edit budget (the roadmap's R6 exit: a capital-size map, 5,000 buildings and 1,500 street pieces, takes a
//! street edit in 100 ms typically and 250 ms at worst, and pans at 16 ms a frame): a program, not a test (AGENTS rule
//! 28). It makes the capital with the commands an agent has, edits it, and prints what each part took.
//!
//! **The map**: a City map; `--lines` streets each way, `--spacing` map units apart, each cut into pieces a block long
//! (three steps: its ends and its middle), so 2 · lines · (lines − 1) pieces; one quarter over all of them at full
//! density, which fills the blocks with houses, back buildings and trees; a river across the town.
//!
//! **The edits**: `--edits` commands, each moving the middle step of a street piece drawn at random by up to 20 map units
//! (`route.edit`), each timed whole: the command with the houses laid out again about it (`tools`' adapter) and its
//! step committed in History. An edit whose houses were not laid out (switched off, for a budget or otherwise) is counted
//! apart, and its time too.
//!
//! **Panning** is not timed here (it needs the canvas, on a GPU: `ui-egui`'s `canvas_budgets` example times frames on a
//! World map). What a pan waits for on this map is timed instead: the display list of a tile, derived cold (no cache),
//! for `--tiles` tiles of `--tile` map units at random over the town, and of a 1,920 × 1,080 map-unit view at its
//! middle. The canvas derives tiles off the frame, on workers, and draws those it has, so a tile's time is how long a
//! newly shown tile stays blank, not a frame's. Then, at four zooms (½, 1, 2 and 4 pixels a map unit), the tiles the
//! canvas shows there (256 pixels square, so 512 to 64 map units) of one column of a 1,920 × 1,080 window at the town's
//! middle: what a pan that uncovers a column waits for, on one thread (the canvas shares it among its workers). Drawing
//! the tiles' pixels is not timed.
//!
//! ```text
//! cargo run --release -p fantasymapcraft-testkit --example r6_street_edits
//! cargo run --release -p fantasymapcraft-testkit --example r6_street_edits -- --lines 12 --edits 20
//! ```
//!
//! Options: `--lines 28`, `--spacing 100`, `--edits 50`, `--tiles 40`, `--tile 512`, `--seed 6`.

use std::time::Instant;

use fantasymapcraft_derive::{Budget, CancelToken, InOrder, Lod, NoProgress, Partition, View, ViewId, Work, build_display_list};
use fantasymapcraft_doc::{MapKind, Payload};
use fantasymapcraft_engine::{Authority, Caller, Outcome, Registry, Session};
use fantasymapcraft_geom::{GridPoint, GridRect};
use fantasymapcraft_testkit::kill::Rng;
use serde_json::{Value, json};

fn main() {
    if let Err(e) = run() {
        eprintln!("r6_street_edits: {e}");
        std::process::exit(1);
    }
}

struct Options {
    lines: i64,
    spacing: i64,
    edits: usize,
    tiles: usize,
    tile: i64,
    seed: u64,
}

fn options() -> Result<Options, String> {
    let mut o = Options { lines: 28, spacing: 100, edits: 50, tiles: 40, tile: 512, seed: 6 };
    let args: Vec<String> = std::env::args().skip(1).collect();
    for pair in args.chunks(2) {
        let [name, value] = pair else { return Err(format!("{} wants a value", pair[0])) };
        let number = || value.parse::<u64>().map_err(|e| format!("{name}: {e}"));
        match name.as_str() {
            "--lines" => o.lines = number()?.clamp(2, 200) as i64,
            "--spacing" => o.spacing = number()?.clamp(20, 1000) as i64,
            "--edits" => o.edits = number()?.clamp(1, 10_000) as usize,
            "--tiles" => o.tiles = number()?.clamp(1, 10_000) as usize,
            "--tile" => o.tile = number()?.clamp(16, 8192) as i64,
            "--seed" => o.seed = number()?,
            other => return Err(format!("unknown option {other}")),
        }
    }
    Ok(o)
}

struct Host {
    s: Session,
    registry: Registry,
    authority: Authority,
}

impl Host {
    fn run(&mut self, tool: &str, args: Value) -> Result<Outcome, String> {
        self.registry.invoke(&mut self.s, tool, args, &self.authority, &CancelToken::new(), &NoProgress).map_err(|e| format!("{tool}: {e:?}"))
    }
}

/// Milliseconds since `t`.
fn ms(t: Instant) -> f64 {
    t.elapsed().as_secs_f64() * 1000.0
}

/// The median and the slowest of `times`, which it sorts.
fn spread(times: &mut [f64]) -> (f64, f64) {
    times.sort_by(f64::total_cmp);
    (times.get(times.len() / 2).copied().unwrap_or(0.0), times.last().copied().unwrap_or(0.0))
}

fn run() -> Result<(), String> {
    let o = options()?;
    let look = fantasymapcraft_tools::packs::host_look(MapKind::City).map_err(|e| format!("{e:?}"))?;
    let packs = fantasymapcraft_tools::packs::host_packs().map_err(|e| format!("{e:?}"))?;
    let s = Session::new().with_look(look).with_packs(packs).with_fonts(fantasymapcraft_tools::host_fonts());
    let registry = fantasymapcraft_tools::registry().map_err(|e| format!("{e:?}"))?;
    let mut host = Host { s, registry, authority: Authority::without_files(Caller::Mcp) };
    host.run("map.new", json!({"kind":"city","seed":o.seed}))?;

    let t = Instant::now();
    let half = (o.lines - 1) * o.spacing / 2;
    let mut pieces: Vec<(u64, [i64; 2])> = Vec::new();
    for i in 0..o.lines {
        let at = -half + i * o.spacing;
        for j in 0..o.lines - 1 {
            let (from, to) = (-half + j * o.spacing, -half + (j + 1) * o.spacing);
            let mid = (from + to) / 2;
            for [a, m, b] in [[[from, at], [mid, at], [to, at]], [[at, from], [at, mid], [at, to]]] {
                let out = host.run("route.draw", json!({"class":"street","curve":"straight","steps":[a, m, b]}))?;
                let id = out.value["ids"]["object"].as_u64().ok_or("a street has no id")?;
                pieces.push((id, m));
            }
        }
    }
    let streets_ms = ms(t);
    let edge = half + 10;
    let t = Instant::now();
    host.run("houses.quarter", json!({"outline":[[-edge,-edge],[edge,-edge],[edge,edge],[-edge,edge]],"density":1,"seed":3}))?;
    let quarter_ms = ms(t);
    let t = Instant::now();
    let w = o.spacing / 3;
    host.run("river.draw", json!({"steps":[[-edge - w, -half / 3], [-half / 2, -half / 4 + w], [half / 2, -half / 3], [edge + w, -half / 5]],"seed":4}))?;
    let river_ms = ms(t);
    let map = host.s.map().ok_or("no map")?;
    let symbols = map.objects().iter().filter(|o| matches!(o.payload(), Payload::Instance { placement, .. } if !placement.tombstone)).count();
    println!("# R6 street edits\n");
    println!(
        "A capital: {} street pieces ({} lines each way, {} map units apart), {symbols} buildings and trees; drawn in {:.0} ms, filled in {:.0} ms, the river laid in {:.0} ms.\n",
        pieces.len(),
        o.lines,
        o.spacing,
        streets_ms,
        quarter_ms,
        river_ms
    );

    let mut rng = Rng(o.seed);
    let (mut laid, mut off) = (Vec::new(), Vec::new());
    for _ in 0..o.edits {
        let (id, [x, y]) = pieces[(rng.next_u64() % pieces.len() as u64) as usize];
        let by = |r: &mut Rng| (r.next_u64() % 41) as i64 - 20;
        let (x, y) = (x + by(&mut rng), y + by(&mut rng));
        let t = Instant::now();
        let out = host.run("route.edit", json!({"id":id,"steps":[{"move":{"index":1,"x":x,"y":y}}]}))?;
        let took = ms(t);
        let frozen = out.value["not_adapted"].as_array().is_some_and(|n| !n.is_empty());
        if frozen { off.push(took) } else { laid.push(took) }
    }
    let (median, worst) = spread(&mut laid);
    println!("| Street edits | n | median ms | slowest ms |\n|---|---|---|---|");
    println!("| houses laid out again | {} | {median:.1} | {worst:.1} |", laid.len());
    if !off.is_empty() {
        let (median, worst) = spread(&mut off);
        println!("| houses not laid out (switched off) | {} | {median:.1} | {worst:.1} |", off.len());
    }
    println!();

    let map = host.s.map().ok_or("no map")?;
    let look = host.s.look().ok_or("no look")?;
    let fonts = host.s.fonts().map_err(|e| format!("{e:?}"))?;
    let q = fantasymapcraft_base::QUANTA_PER_MU;
    let cancel = CancelToken::new();
    let list = |id: u64, region: GridRect| -> Result<f64, String> {
        let view = View { id: ViewId(id), map, packs: host.s.packs(), fonts, workers: &InOrder };
        let mut work = Work::new(Budget::default(), &cancel, &NoProgress);
        let t = Instant::now();
        build_display_list(view, look, Lod::FULL, region, &Partition::none(), &mut work).map_err(|e| format!("{e:?}"))?;
        Ok(ms(t))
    };
    let mut tiles = Vec::new();
    for i in 0..o.tiles {
        let span = (2 * half - o.tile).max(1) as u64;
        let (x, y) = (-half + (rng.next_u64() % span) as i64, -half + (rng.next_u64() % span) as i64);
        let region = GridRect::new(GridPoint::new(x * q, y * q), GridPoint::new((x + o.tile) * q, (y + o.tile) * q));
        tiles.push(list(i as u64 + 10, region)?);
    }
    let (median, worst) = spread(&mut tiles);
    let view_ms = list(1, GridRect::new(GridPoint::new(-960 * q, -540 * q), GridPoint::new(960 * q, 540 * q)))?;
    println!("| Display list, cold | n | median ms | slowest ms |\n|---|---|---|---|");
    println!("| tile of {0} × {0} map units | {1} | {median:.1} | {worst:.1} |", o.tile, tiles.len());
    println!("| view of 1,920 × 1,080 map units | 1 | {view_ms:.1} | {view_ms:.1} |");
    println!();
    println!("| Zoom (pixels a map unit) | tile (map units) | tiles in a column | median ms a tile | slowest ms | the column, ms |\n|---|---|---|---|---|---|");
    for (zoom, label) in [(0.5, "½"), (1.0, "1"), (2.0, "2"), (4.0, "4")] {
        let side = (256.0 / zoom) as i64;
        // 1,080 pixels take five tiles of 256, and a sixth where the column does not start on a tile.
        let down: i64 = 6;
        let mut column = Vec::new();
        for k in 0..down {
            let (x, y) = (-side / 2, -(540.0 / zoom) as i64 + k * side);
            let region = GridRect::new(GridPoint::new(x * q, y * q), GridPoint::new((x + side) * q, (y + side) * q));
            column.push(list(100 + k as u64, region)?);
        }
        let total: f64 = column.iter().sum();
        let (median, worst) = spread(&mut column);
        println!("| {label} | {side} | {down} | {median:.1} | {worst:.1} | {total:.1} |");
    }
    Ok(())
}
